//! When to send, what to do on failure, and the device credential.
//!
//! Policy [D] (docs/devices/UPLINK.md):
//! - An alert or alarm is sent at once. PLAN section 4.5 budgets 2 s p95 from a
//!   transition to the staff phone, so an alarm never waits for a batch.
//! - Everything else waits until the oldest pending message is 5 s old, or until
//!   a batch is full (500 messages or 256 KiB, far below the cloud's 10,000-message
//!   bound and Vercel's 4.5 MB request body limit).
//! - A failed send backs off exponentially, from 1 s to a 60 s cap, with jitter
//!   between 50 % and 100 % of the delay, so a whole site does not retry in step.
//! - 401/403: the credential was revoked or replaced, so it is dropped and
//!   bootstrap runs again.
//! - The cloud stores what it can of a batch and lists the messages it refused
//!   (`UplinkAck::rejected`, each with a code and a reason). The answer must
//!   account for every message once: accepted + duplicates + refused = the
//!   batch, every refusal naming a message of the batch. Anything else is a
//!   malformed answer: the batch backs off and is resent as it is.
//! - A refused message is never retried: an unknown source, a kind its device
//!   does not send, or a failed validation stays refused however often it is
//!   sent. It moves to `deadletter.jsonl` (kept, not lost) with its code and
//!   reason, and the rest of the batch is acknowledged, so one bad message
//!   cannot block every later alarm. The counts per code are the gateway's
//!   status (`DeadLetters`).
//! - Any other 4xx (the whole batch refused): the batch is split down to
//!   single messages, and a single message answered 4xx is dead-lettered the
//!   same way.
//! - Once it has a credential the gateway reports itself: a heartbeat at once
//!   and then every `vigil_contract::HEARTBEAT_S`, but never a second one while
//!   one is still waiting, so an outage holds one heartbeat, not one a minute.
//! - A robot's SiteMap (`maps`) goes to `POST /device/v1/maps` when no alert
//!   or alarm is waiting, ahead of the other messages; a refused one is kept
//!   in `maps/rejected/` with the reason.

use crate::client::{CallError, CloudClient};
use crate::commands::CommandBox;
use crate::maps::{MapSlot, PendingMap};
use crate::outbox::{Class, Outbox};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use vigil_contract::{BootstrapStatus, RejectionCode, Uplink, UplinkAck, UplinkBatch, UplinkRejection};

/// The outbox as a step reaches it: held by the caller (`step`), or the service's
/// shared one (`step_shared`), locked for each use and never across a cloud call.
enum OutboxRef<'a> {
    Held(&'a mut Outbox),
    Shared(&'a Mutex<Outbox>),
}

impl OutboxRef<'_> {
    fn with<R>(&mut self, f: impl FnOnce(&mut Outbox) -> R) -> R {
        match self {
            OutboxRef::Held(o) => f(o),
            OutboxRef::Shared(m) => f(&mut m.lock().unwrap_or_else(|p| p.into_inner())),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Policy {
    pub flush_after_ms: i64,
    pub max_batch_messages: usize,
    pub max_batch_bytes: u64,
    pub backoff_base_ms: i64,
    pub backoff_cap_ms: i64,
    /// Bootstrap poll period while the device is not yet claimed.
    pub unclaimed_poll_ms: i64,
    /// The gateway's own heartbeat period; `None` sends none.
    pub heartbeat_ms: Option<i64>,
    /// With nothing to send, an empty batch at this period asks the cloud for the
    /// staff commands of the site's room nodes (`UplinkAck.commands`); `None`: never.
    pub command_poll_ms: Option<i64>,
}

/// [D] 5 s: a carer's acknowledgement reaches the room node within about this plus
/// the site link's own 1 s poll (vigil-sitelink). At one request per 5 s a site makes
/// 17,280 requests a day to the cloud.
pub const COMMAND_POLL_MS: i64 = 5_000;

impl Default for Policy {
    fn default() -> Self {
        Policy {
            flush_after_ms: 5_000,
            max_batch_messages: 500,
            max_batch_bytes: 256 << 10,
            backoff_base_ms: 1_000,
            backoff_cap_ms: 60_000,
            unclaimed_poll_ms: 30_000,
            heartbeat_ms: Some(vigil_contract::HEARTBEAT_S * 1000),
            command_poll_ms: Some(COMMAND_POLL_MS),
        }
    }
}

/// The factory identity the device was built with.
#[derive(Clone, Debug)]
pub struct Identity {
    pub serial: String,
    pub factory_secret: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Idle,
    Unclaimed,
    Claimed { site_id: Option<String> },
    Retired,
    /// The batch is settled: stored, already stored, or refused and dead-lettered.
    Sent { messages: usize, duplicates: u32, refused: Vec<UplinkRejection> },
    /// An empty batch asked the cloud for the staff commands of the site's room nodes:
    /// it holds `commands` of them for the site link.
    Polled { commands: usize },
    DeadLettered { seq: u64, source: String },
    Failed { error: String, retry_in_ms: i64 },
    /// A robot's map is stored in the cloud as `version` of its apartment's map.
    MapSent { source: String, version: u32 },
    /// The cloud refused a robot's map; it is kept in `maps/rejected/`.
    MapRejected { source: String, reason: String },
}

/// What `deadletter.jsonl` holds, by why it is there: the gateway's status.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadLetters {
    /// Not a device of the gateway's site in the cloud: an install fault staff must see.
    pub unknown_source: u64,
    /// A kind of message its device does not send: a product fault.
    pub wrong_kind: u64,
    /// Failed the cloud's validation: a product fault.
    pub invalid: u64,
    /// A single message answered with an HTTP 4xx.
    pub http: u64,
    /// Lines that do not parse (a write cut short by a power loss).
    pub unreadable: u64,
}

impl DeadLetters {
    /// Count an existing dead-letter file (the file is the record; this is its tally).
    fn count(path: &Path) -> io::Result<DeadLetters> {
        let mut d = DeadLetters::default();
        let f = match fs::File::open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(d),
            Err(e) => return Err(e),
        };
        for line in io::BufReader::new(f).lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<serde_json::Value>(&line) {
                Ok(v) => match v.get("code").cloned().map(serde_json::from_value::<RejectionCode>) {
                    Some(Ok(code)) => d.add(code),
                    Some(Err(_)) => d.unreadable += 1,
                    None if v.get("status").is_some() => d.http += 1,
                    None => d.unreadable += 1,
                },
                Err(_) => d.unreadable += 1,
            }
        }
        Ok(d)
    }

    fn add(&mut self, code: RejectionCode) {
        match code {
            RejectionCode::UnknownSource => self.unknown_source += 1,
            RejectionCode::WrongKind => self.wrong_kind += 1,
            RejectionCode::Invalid => self.invalid += 1,
        }
    }
}

/// The cloud's answer must account for every message of the batch exactly
/// once: accepted + duplicates + refused = the batch, and every refusal names
/// a message of the batch. Refusals are matched as a multiset: the outbox
/// never repeats a (source, seq) in a batch, but the check does not rely on it.
pub fn check_ack(batch: &[Uplink], ack: &UplinkAck) -> Result<(), String> {
    let n = batch.len();
    let total = ack.accepted as usize + ack.duplicates as usize + ack.rejected.len();
    if total != n {
        return Err(format!(
            "cloud acknowledged {} + {} duplicates + {} refused of {n}",
            ack.accepted,
            ack.duplicates,
            ack.rejected.len()
        ));
    }
    let mut left: HashMap<(&str, u64), usize> = HashMap::new();
    for m in batch {
        *left.entry((m.source.as_str(), m.seq)).or_default() += 1;
    }
    for r in &ack.rejected {
        match left.get_mut(&(r.source.as_str(), r.seq)) {
            Some(c) if *c > 0 => *c -= 1,
            _ => return Err(format!("cloud refused {} seq {}, which is not in the batch", r.source, r.seq)),
        }
    }
    Ok(())
}

pub struct Uplinker {
    client: CloudClient,
    identity: Identity,
    policy: Policy,
    dir: PathBuf,
    credential: Option<String>,
    failures: u32,
    next_attempt_ms: i64,
    /// Current batch size limit (halved on a 4xx, restored after a success).
    batch_limit: usize,
    rng: u64,
    maps: MapSlot,
    /// The first step's time (the heartbeat's uptime counts from it).
    started_ms: Option<i64>,
    last_heartbeat_ms: Option<i64>,
    dead_letters: DeadLetters,
    /// The staff commands and the cloud's clock from the last answer, for the site link.
    commands: CommandBox,
    /// When the cloud last answered an uplink (the command poll counts from it).
    last_answer_ms: Option<i64>,
}

/// What the gateway's heartbeat says it runs.
fn firmware() -> String {
    format!("vigil-uplink {}", env!("CARGO_PKG_VERSION"))
}

fn os() -> String {
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}

fn credential_path(dir: &Path) -> PathBuf {
    dir.join("credential")
}

fn write_secret(path: &Path, value: &str) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut o = OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let mut f = o.open(&tmp)?;
        f.write_all(value.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(tmp, path)
}

impl Uplinker {
    pub fn new(client: CloudClient, identity: Identity, policy: Policy, dir: &Path) -> io::Result<Uplinker> {
        fs::create_dir_all(dir)?;
        let credential = match fs::read_to_string(credential_path(dir)) {
            Ok(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
            Ok(_) => None,
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        // Jitter seed from the serial: different devices retry at different times.
        let rng = identity.serial.bytes().fold(0x9E37_79B9_7F4A_7C15u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3));
        let maps = MapSlot::open(dir)?;
        let dead_letters = DeadLetters::count(&dir.join("deadletter.jsonl"))?;
        Ok(Uplinker {
            client,
            identity,
            policy,
            dir: dir.to_path_buf(),
            credential,
            failures: 0,
            next_attempt_ms: 0,
            batch_limit: policy.max_batch_messages,
            rng: rng | 1,
            maps,
            started_ms: None,
            last_heartbeat_ms: None,
            dead_letters,
            commands: CommandBox::new(),
            last_answer_ms: None,
        })
    }

    pub fn has_credential(&self) -> bool {
        self.credential.is_some()
    }

    /// What this gateway has dead-lettered, by reason (`deadletter.jsonl`).
    pub fn dead_letters(&self) -> DeadLetters {
        self.dead_letters
    }

    /// Append one line to `deadletter.jsonl` and put it on storage before the
    /// message leaves the outbox. A power loss between the two resends it, and
    /// the cloud refuses it again: dead-lettered at least once, never lost.
    fn dead_letter(&mut self, line: serde_json::Value) -> io::Result<()> {
        let mut f = OpenOptions::new().create(true).append(true).open(self.dir.join("deadletter.jsonl"))?;
        let mut bytes = serde_json::to_vec(&line).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        bytes.push(b'\n');
        f.write_all(&bytes)?;
        f.sync_data()
    }

    /// The robots' maps this uplink sends (the service puts them there).
    pub fn map_slot(&self) -> MapSlot {
        self.maps.clone()
    }

    /// Queue the gateway's own heartbeat when its period is up, unless one is still waiting.
    fn heartbeat(&mut self, outbox: &mut Outbox, now_ms: i64) -> io::Result<()> {
        let Some(period) = self.policy.heartbeat_ms else { return Ok(()) };
        if self.last_heartbeat_ms.is_some_and(|t| now_ms - t < period) {
            return Ok(());
        }
        self.last_heartbeat_ms = Some(now_ms);
        let serial = self.identity.serial.clone();
        if outbox.has_pending(&serial, Class::Heartbeat) {
            return Ok(());
        }
        let uptime_s = (now_ms - self.started_ms.unwrap_or(now_ms)).max(0) as f64 / 1000.0;
        let body = vigil_contract::UplinkBody::Heartbeat { firmware: firmware(), uptime_s, os: os() };
        match outbox.enqueue(&serial, vigil_contract::MonoS::new(uptime_s), now_ms, body) {
            Ok(_) | Err(crate::outbox::EnqueueError::Full) => Ok(()),
            Err(crate::outbox::EnqueueError::Io(e)) => Err(e),
        }
    }

    fn send_map(&mut self, credential: &str, map: PendingMap, now_ms: i64) -> io::Result<Step> {
        let up = vigil_contract::MapUpload { source: map.source.clone(), document: map.document.clone() };
        match self.client.upload_map(credential, &up) {
            Ok(view) => {
                self.maps.done(&map)?;
                self.failures = 0;
                Ok(Step::MapSent { source: map.source, version: view.version })
            }
            Err(CallError::Unauthorized(m)) => {
                self.credential = None;
                let _ = fs::remove_file(credential_path(&self.dir));
                let retry = self.back_off(now_ms);
                Ok(Step::Failed { error: format!("credential refused ({m}); bootstrapping again"), retry_in_ms: retry })
            }
            Err(CallError::Rejected(code, m)) => {
                let reason = format!("{code}: {m}");
                self.maps.reject(&map, &reason)?;
                Ok(Step::MapRejected { source: map.source, reason })
            }
            Err(CallError::Transient(m)) => {
                let retry = self.back_off(now_ms);
                Ok(Step::Failed { error: format!("map: {m}"), retry_in_ms: retry })
            }
        }
    }

    fn jitter(&mut self) -> f64 {
        // xorshift64*: only spreads retry times, no security role.
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        let x = self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D);
        0.5 + 0.5 * ((x >> 11) as f64 / (1u64 << 53) as f64)
    }

    fn back_off(&mut self, now_ms: i64) -> i64 {
        self.failures = self.failures.saturating_add(1);
        let exp = self.policy.backoff_base_ms.saturating_mul(1i64 << self.failures.min(20).saturating_sub(1));
        let delay = (exp.min(self.policy.backoff_cap_ms) as f64 * self.jitter()) as i64;
        self.next_attempt_ms = now_ms + delay;
        delay
    }

    /// The staff commands and cloud clock this uplink fills, for the site link to serve.
    pub fn command_box(&self) -> CommandBox {
        self.commands.clone()
    }

    /// Whether the outbox should be sent now (an empty outbox: whether a command poll is due).
    pub fn due(&self, outbox: &Outbox, now_ms: i64) -> bool {
        if now_ms < self.next_attempt_ms {
            return false;
        }
        match outbox.urgency() {
            // A wall clock stepped back (NTP) never holds the poll back.
            None => self.policy.command_poll_ms.is_some_and(|p| self.last_answer_ms.is_none_or(|t| now_ms - t >= p || now_ms < t)),
            Some((class, oldest)) => {
                class == Class::Urgent
                    || now_ms - oldest >= self.policy.flush_after_ms
                    || outbox.pending_len() >= self.policy.max_batch_messages
            }
        }
    }

    /// One unit of work: bootstrap if there is no credential, otherwise send a due batch.
    pub fn step(&mut self, outbox: &mut Outbox, now_ms: i64) -> io::Result<Step> {
        self.step_with(OutboxRef::Held(outbox), now_ms)
    }

    /// As `step`, with the service's shared outbox. Its lock is taken for each use
    /// and never held across a call to the cloud, so the site link can store a
    /// device's alarm while a poll or a batch is on its way.
    pub fn step_shared(&mut self, outbox: &Mutex<Outbox>, now_ms: i64) -> io::Result<Step> {
        self.step_with(OutboxRef::Shared(outbox), now_ms)
    }

    fn step_with(&mut self, mut ob: OutboxRef<'_>, now_ms: i64) -> io::Result<Step> {
        self.started_ms.get_or_insert(now_ms);
        if self.credential.is_some() {
            ob.with(|o| self.heartbeat(o, now_ms))?;
        }
        if now_ms < self.next_attempt_ms {
            return Ok(Step::Idle);
        }
        let Some(credential) = self.credential.clone() else {
            return self.bootstrap(now_ms);
        };
        let urgent_waiting = matches!(ob.with(|o| o.urgency()), Some((Class::Urgent, _)));
        if !urgent_waiting {
            if let Some(map) = self.maps.next()? {
                return self.send_map(&credential, map, now_ms);
            }
        }
        let (limit, bytes) = (self.batch_limit, self.policy.max_batch_bytes);
        let Some(batch) = ob.with(|o| self.due(o, now_ms).then(|| o.batch(limit, bytes))) else {
            return Ok(Step::Idle);
        };
        let body = UplinkBatch { messages: batch };
        match self.client.uplink_dated(&credential, &body) {
            Ok((ack, cloud_ms)) => {
                let n = body.messages.len();
                if let Err(error) = check_ack(&body.messages, &ack) {
                    let retry = self.back_off(now_ms);
                    return Ok(Step::Failed { error, retry_in_ms: retry });
                }
                self.commands.update(&ack.commands, cloud_ms);
                self.last_answer_ms = Some(now_ms);
                for r in &ack.rejected {
                    let msg = body.messages.iter().find(|m| m.source == r.source && m.seq == r.seq).expect("check_ack matched it");
                    self.dead_letter(serde_json::json!({ "code": r.code, "reason": r.reason, "message": msg }))?;
                    self.dead_letters.add(r.code);
                }
                ob.with(|o| o.ack(&body.messages))?;
                self.failures = 0;
                self.batch_limit = self.policy.max_batch_messages;
                if n == 0 {
                    return Ok(Step::Polled { commands: ack.commands.len() });
                }
                Ok(Step::Sent { messages: n, duplicates: ack.duplicates, refused: ack.rejected })
            }
            Err(CallError::Unauthorized(m)) => {
                self.credential = None;
                let _ = fs::remove_file(credential_path(&self.dir));
                let retry = self.back_off(now_ms);
                Ok(Step::Failed { error: format!("credential refused ({m}); bootstrapping again"), retry_in_ms: retry })
            }
            Err(CallError::Rejected(code, m)) => match &body.messages[..] {
                // A poll refused (a proxy or a deploy answering 4xx): nothing to split or
                // dead-letter; it backs off like any failed call.
                [] => {
                    let retry = self.back_off(now_ms);
                    Ok(Step::Failed { error: format!("{code}: {m} (a poll)"), retry_in_ms: retry })
                }
                [msg] => {
                    self.dead_letter(serde_json::json!({ "status": code, "reason": m, "message": msg }))?;
                    self.dead_letters.http += 1;
                    ob.with(|o| o.ack(&body.messages))?;
                    Ok(Step::DeadLettered { seq: msg.seq, source: msg.source.clone() })
                }
                _ => {
                    self.batch_limit = (body.messages.len() / 2).max(1);
                    Ok(Step::Failed { error: format!("{code}: {m}; splitting the batch"), retry_in_ms: 0 })
                }
            },
            Err(CallError::Transient(m)) => {
                let retry = self.back_off(now_ms);
                Ok(Step::Failed { error: m, retry_in_ms: retry })
            }
        }
    }

    fn bootstrap(&mut self, now_ms: i64) -> io::Result<Step> {
        match self.client.bootstrap(&self.identity.serial, &self.identity.factory_secret) {
            Ok(reply) => match reply.status {
                BootstrapStatus::Claimed => {
                    let Some(cred) = reply.credential else {
                        let retry = self.back_off(now_ms);
                        return Ok(Step::Failed { error: "claimed but no credential in the reply".into(), retry_in_ms: retry });
                    };
                    write_secret(&credential_path(&self.dir), &cred)?;
                    self.credential = Some(cred);
                    self.failures = 0;
                    self.next_attempt_ms = 0;
                    Ok(Step::Claimed { site_id: reply.site_id })
                }
                BootstrapStatus::Unclaimed => {
                    self.failures = 0;
                    self.next_attempt_ms = now_ms + self.policy.unclaimed_poll_ms;
                    Ok(Step::Unclaimed)
                }
                BootstrapStatus::Retired => {
                    self.next_attempt_ms = i64::MAX;
                    Ok(Step::Retired)
                }
            },
            Err(e) => {
                let retry = self.back_off(now_ms);
                Ok(Step::Failed { error: format!("bootstrap: {e}"), retry_in_ms: retry })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::UplinkBody;

    fn msg(source: &str, seq: u64) -> Uplink {
        Uplink {
            seq,
            source: source.into(),
            device_t: vigil_contract::MonoS::new(1.0),
            at_unix_ms: 1_700_000_000_000,
            body: UplinkBody::Heartbeat { firmware: "f".into(), uptime_s: 1.0, os: "o".into() },
        }
    }

    fn refusal(source: &str, seq: u64, code: RejectionCode) -> UplinkRejection {
        UplinkRejection { source: source.into(), seq, code, reason: "why".into() }
    }

    fn ack(accepted: u32, duplicates: u32, rejected: Vec<UplinkRejection>) -> UplinkAck {
        UplinkAck { accepted, duplicates, rejected, commands: vec![] }
    }

    #[test]
    fn an_ack_accounts_for_every_message_once() {
        let batch = [msg("a", 1), msg("a", 2), msg("b", 7)];
        assert!(check_ack(&batch, &ack(3, 0, vec![])).is_ok());
        assert!(check_ack(&batch, &ack(1, 1, vec![refusal("b", 7, RejectionCode::UnknownSource)])).is_ok());
        // Today's cloud (no `rejected`) refusing nothing still settles a full batch.
        assert!(check_ack(&batch, &ack(2, 1, vec![])).is_ok());
        // Too few or too many.
        assert!(check_ack(&batch, &ack(2, 0, vec![])).is_err());
        assert!(check_ack(&batch, &ack(3, 0, vec![refusal("a", 1, RejectionCode::Invalid)])).is_err());
        // A refusal of a message that was not sent.
        assert!(check_ack(&batch, &ack(2, 0, vec![refusal("b", 8, RejectionCode::Invalid)])).is_err());
        // The same message refused twice, though the batch held it once.
        let twice = vec![refusal("a", 1, RejectionCode::Invalid), refusal("a", 1, RejectionCode::Invalid)];
        assert!(check_ack(&batch, &ack(1, 0, twice.clone())).is_err());
        // ... which is right when the batch did hold it twice (a multiset).
        assert!(check_ack(&[msg("a", 1), msg("a", 1)], &ack(0, 0, twice)).is_ok());
    }

    #[test]
    fn the_dead_letter_tally_is_read_back_from_the_file() {
        let dir = std::env::temp_dir().join(format!("vigil-uplink-deadletters-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("deadletter.jsonl");
        let lines = [
            r#"{"code":"UnknownSource","reason":"r","message":{}}"#,
            r#"{"code":"WrongKind","reason":"r","message":{}}"#,
            r#"{"code":"Invalid","reason":"r","message":{}}"#,
            r#"{"code":"Invalid","reason":"r","message":{}}"#,
            r#"{"status":400,"reason":"r","message":{}}"#,
            r#"{"code":"Nonsense"}"#,
            r#"{"code":"Unkn"#,
        ];
        fs::write(&path, lines.join("\n")).unwrap();
        let d = DeadLetters::count(&path).unwrap();
        assert_eq!(d, DeadLetters { unknown_source: 1, wrong_kind: 1, invalid: 2, http: 1, unreadable: 2 });
        assert_eq!(DeadLetters::count(&dir.join("absent.jsonl")).unwrap(), DeadLetters::default());
    }

    #[test]
    fn a_refused_poll_backs_off_and_the_outbox_stays_usable() {
        // Something between the gateway and the cloud answers every request 404 (a proxy,
        // a deploy in progress).
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for s in listener.incoming() {
                let Ok(mut s) = s else { continue };
                let mut buf = [0u8; 4096];
                let _ = std::io::Read::read(&mut s, &mut buf);
                let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 9\r\nconnection: close\r\n\r\nnot found");
            }
        });
        let dir = std::env::temp_dir().join(format!("vigil-refused-poll-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(credential_path(&dir), "a-credential").unwrap();
        let identity = Identity { serial: "VGW-T0001".into(), factory_secret: "s".into() };
        let policy = Policy { heartbeat_ms: None, ..Policy::default() };
        let mut up = Uplinker::new(CloudClient::new(&base).unwrap(), identity, policy, &dir).unwrap();
        let outbox = Mutex::new(Outbox::open(&dir.join("outbox"), crate::Limits::default()).unwrap());
        // The outbox is empty, so the step is a command poll; its refusal backs off.
        let Step::Failed { error, retry_in_ms } = up.step_shared(&outbox, 1_000).unwrap() else { panic!("not a failure") };
        assert!(error.contains("404") && error.contains("poll") && retry_in_ms > 0, "{error}");
        // The lock was never held across the call, and nothing poisoned it.
        assert!(!outbox.is_poisoned());
        assert_eq!(outbox.lock().unwrap().pending_len(), 0);
    }
}
