//! Store-and-forward outbox on the gateway's storage.
//!
//! Every product output bound for the cloud is appended to a log before it is
//! sent, with its per-source sequence number (the cloud ignores repeats of a
//! (source, seq) pair, so a resend after a crash or a lost reply is harmless).
//! The acknowledged watermark per source is stored separately. A message is
//! pending until the cloud has acknowledged a batch that contains it.
//!
//! Files in the outbox directory:
//! - `outbox.jsonl`: one `Uplink` per line, appended and fsynced;
//! - `state.json`: next sequence number and acknowledged watermark per source,
//!   written to a temporary file and renamed (atomic on POSIX).
//!
//! Capacity [D]: a soft byte limit and a hard byte limit. Above the soft limit
//! the least important pending messages are dropped, in this order: heartbeats,
//! breathing estimates, robot status changes (oldest first). Care events are
//! never dropped. Above the hard limit a new care event is still refused with an
//! error, so the caller can raise the local alarm path (the RCU's nurse-call
//! relay, PLAN section 5.2) instead of losing it silently.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use vigil_contract::{MonoS, Severity, Uplink, UplinkBody};

/// What a pending message is, for the drop order and the flush policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// Dropped first.
    Heartbeat,
    /// The room node's live status card: the next one supersedes it.
    Status,
    Breathing,
    Robot,
    /// Info care event (state changes, robot mission steps) or a finished night's
    /// report: never dropped.
    Event,
    /// Alert or alarm care event: never dropped, and it triggers an immediate send.
    Urgent,
}

pub fn class_of(body: &UplinkBody) -> Class {
    match body {
        UplinkBody::Heartbeat { .. } => Class::Heartbeat,
        UplinkBody::Breathing { .. } => Class::Breathing,
        UplinkBody::Robot { .. } => Class::Robot,
        UplinkBody::StatusCard { .. } => Class::Status,
        UplinkBody::NightReport { .. } => Class::Event,
        UplinkBody::Event { severity, .. } => match severity {
            Severity::Info => Class::Event,
            Severity::Alert | Severity::Alarm => Class::Urgent,
        },
        // Staff are waiting on both: an alarm episode's record, and the room
        // node's answer to a carer's command.
        UplinkBody::Episode { .. } | UplinkBody::CommandResult { .. } => Class::Urgent,
    }
}

/// Byte limits of the outbox [D]. The defaults hold weeks of a room's outputs
/// (a care event is about 200 bytes of JSON) on the RCU's storage.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub soft_bytes: u64,
    pub hard_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { soft_bytes: 64 << 20, hard_bytes: 256 << 20 }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct State {
    next_seq: BTreeMap<String, u64>,
    acked: BTreeMap<String, u64>,
    dropped: u64,
}

#[derive(Clone, Debug)]
struct Entry {
    msg: Uplink,
    bytes: u64,
    class: Class,
}

#[derive(Debug)]
pub enum EnqueueError {
    /// The outbox is above its hard limit even after dropping everything droppable.
    Full,
    Io(io::Error),
}

impl std::fmt::Display for EnqueueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EnqueueError::Full => write!(f, "outbox full (hard limit reached with only care events pending)"),
            EnqueueError::Io(e) => write!(f, "outbox i/o: {e}"),
        }
    }
}

impl std::error::Error for EnqueueError {}

impl From<io::Error> for EnqueueError {
    fn from(e: io::Error) -> Self {
        EnqueueError::Io(e)
    }
}

pub struct Outbox {
    dir: PathBuf,
    limits: Limits,
    state: State,
    /// Pending messages in enqueue order.
    pending: Vec<Entry>,
    pending_bytes: u64,
    log: File,
    /// Lines in the log file, pending or not (compaction trigger).
    log_lines: u64,
}

fn line_of(msg: &Uplink) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(msg).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    line.push(b'\n');
    Ok(line)
}

impl Outbox {
    pub fn open(dir: &Path, limits: Limits) -> io::Result<Outbox> {
        fs::create_dir_all(dir)?;
        let state_path = dir.join("state.json");
        let state: State = match fs::read(&state_path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => State::default(),
            Err(e) => return Err(e),
        };
        let log_path = dir.join("outbox.jsonl");
        let mut pending = Vec::new();
        let mut log_lines = 0;
        if log_path.exists() {
            for line in BufReader::new(File::open(&log_path)?).lines() {
                let line = line?;
                if line.trim().is_empty() {
                    continue;
                }
                log_lines += 1;
                // A torn last line (power cut during the append) is not a message.
                let Ok(msg) = serde_json::from_str::<Uplink>(&line) else { continue };
                let acked = state.acked.get(&msg.source).copied().unwrap_or(0);
                if msg.seq > acked {
                    let bytes = line.len() as u64 + 1;
                    let class = class_of(&msg.body);
                    pending.push(Entry { msg, bytes, class });
                }
            }
        }
        let log = OpenOptions::new().create(true).append(true).open(&log_path)?;
        let pending_bytes = pending.iter().map(|e| e.bytes).sum();
        let mut ob = Outbox { dir: dir.to_path_buf(), limits, state, pending, pending_bytes, log, log_lines };
        ob.drop_marked_in_log()?;
        Ok(ob)
    }

    /// Messages dropped for capacity since the outbox was created.
    pub fn dropped(&self) -> u64 {
        self.state.dropped
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn pending_bytes(&self) -> u64 {
        self.pending_bytes
    }

    /// The most urgent class pending, and the wall-clock time of the oldest pending message.
    /// Whether a message of `class` from `source` is still waiting (the
    /// gateway's heartbeat is not queued again while one is: an outage holds one).
    pub fn has_pending(&self, source: &str, class: Class) -> bool {
        self.pending.iter().any(|e| e.class == class && e.msg.source == source)
    }

    pub fn urgency(&self) -> Option<(Class, i64)> {
        let class = self.pending.iter().map(|e| e.class).max()?;
        let oldest = self.pending.iter().map(|e| e.msg.at_unix_ms).min()?;
        Some((class, oldest))
    }

    pub fn acked(&self, source: &str) -> u64 {
        self.state.acked.get(source).copied().unwrap_or(0)
    }

    /// Append a product output. Assigns the next sequence number of `source`.
    pub fn enqueue(&mut self, source: &str, device_t: MonoS, at_unix_ms: i64, body: UplinkBody) -> Result<u64, EnqueueError> {
        let seq = self.state.next_seq.get(source).copied().unwrap_or(0) + 1;
        self.store(Uplink { seq, source: source.to_string(), device_t, at_unix_ms, body })?;
        Ok(seq)
    }

    /// Append a site device's output under the sequence number the device gave
    /// it (the site link: the device owns its numbers). A number at or below
    /// the highest already stored for that source is a resend: `Ok(false)`,
    /// nothing stored. A source uses this or `enqueue`, never both.
    pub fn enqueue_as(&mut self, msg: Uplink) -> Result<bool, EnqueueError> {
        if msg.seq == 0 {
            return Err(EnqueueError::Io(io::Error::new(io::ErrorKind::InvalidInput, "seq starts at 1")));
        }
        let highest = self.state.next_seq.get(&msg.source).copied().unwrap_or(0);
        if msg.seq <= highest {
            return Ok(false);
        }
        self.store(msg)?;
        Ok(true)
    }

    fn store(&mut self, msg: Uplink) -> Result<(), EnqueueError> {
        let class = class_of(&msg.body);
        let (seq, source) = (msg.seq, msg.source.clone());
        let line = line_of(&msg)?;
        let bytes = line.len() as u64;
        self.make_room(bytes, class)?;
        self.log.write_all(&line)?;
        self.log.sync_data()?;
        self.log_lines += 1;
        self.state.next_seq.insert(source, seq);
        self.save_state()?;
        self.pending.push(Entry { msg, bytes, class });
        self.pending_bytes += bytes;
        Ok(())
    }

    fn make_room(&mut self, incoming: u64, class: Class) -> Result<(), EnqueueError> {
        let mut dropped_any = false;
        while self.pending_bytes + incoming > self.limits.soft_bytes {
            // Least important class first, oldest first within it; care events are never dropped.
            let victim = self
                .pending
                .iter()
                .enumerate()
                .filter(|(_, e)| e.class < Class::Event)
                .min_by_key(|(i, e)| (e.class, *i))
                .map(|(i, _)| i);
            let Some(i) = victim else { break };
            let e = self.pending.remove(i);
            self.pending_bytes -= e.bytes;
            self.state.dropped += 1;
            dropped_any = true;
        }
        if dropped_any {
            self.save_state()?;
            self.compact()?;
        }
        if self.pending_bytes + incoming > self.limits.hard_bytes && class >= Class::Event {
            return Err(EnqueueError::Full);
        }
        if self.pending_bytes + incoming > self.limits.soft_bytes && class < Class::Event {
            // No room without dropping care events: the new low-priority message is the one dropped.
            self.state.dropped += 1;
            self.save_state()?;
            return Err(EnqueueError::Full);
        }
        Ok(())
    }

    /// The next batch to send: pending messages in enqueue order, at most
    /// `max_messages` and about `max_bytes` (always at least one message).
    pub fn batch(&self, max_messages: usize, max_bytes: u64) -> Vec<Uplink> {
        let mut out = Vec::new();
        let mut bytes = 0;
        for e in &self.pending {
            if !out.is_empty() && (out.len() >= max_messages || bytes + e.bytes > max_bytes) {
                break;
            }
            bytes += e.bytes;
            out.push(e.msg.clone());
        }
        out
    }

    /// The cloud stored (or had already stored) every message of `batch`.
    pub fn ack(&mut self, batch: &[Uplink]) -> io::Result<()> {
        for m in batch {
            let w = self.state.acked.entry(m.source.clone()).or_insert(0);
            if m.seq > *w {
                *w = m.seq;
            }
        }
        let acked = &self.state.acked;
        let before = self.pending.len();
        self.pending.retain(|e| e.msg.seq > acked.get(&e.msg.source).copied().unwrap_or(0));
        if self.pending.len() != before {
            self.pending_bytes = self.pending.iter().map(|e| e.bytes).sum();
        }
        self.save_state()?;
        if self.log_lines > 4 * (self.pending.len() as u64).max(256) {
            self.compact()?;
        }
        Ok(())
    }

    fn save_state(&self) -> io::Result<()> {
        let tmp = self.dir.join("state.json.tmp");
        {
            let mut f = File::create(&tmp)?;
            f.write_all(&serde_json::to_vec(&self.state).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?)?;
            f.sync_all()?;
        }
        fs::rename(&tmp, self.dir.join("state.json"))?;
        Ok(())
    }

    /// Rewrite the log with only the pending messages.
    fn compact(&mut self) -> io::Result<()> {
        let tmp = self.dir.join("outbox.jsonl.tmp");
        {
            let mut f = File::create(&tmp)?;
            for e in &self.pending {
                f.write_all(&line_of(&e.msg)?)?;
            }
            f.sync_all()?;
        }
        fs::rename(&tmp, self.dir.join("outbox.jsonl"))?;
        self.log = OpenOptions::new().append(true).open(self.dir.join("outbox.jsonl"))?;
        self.log_lines = self.pending.len() as u64;
        Ok(())
    }

    /// After a restart, messages dropped before the crash may still be in the log; their
    /// sequence numbers are below the acked watermark only if they were sent. Dropped ones
    /// are kept (they are re-sent, which is harmless), so this only compacts a long log.
    fn drop_marked_in_log(&mut self) -> io::Result<()> {
        if self.log_lines > 4 * (self.pending.len() as u64).max(256) {
            self.compact()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::EventKind;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vigil-uplink-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn event(sev: Severity) -> UplinkBody {
        UplinkBody::Event { kind: EventKind::Fall, severity: sev, message: "Fall".into(), state: None }
    }

    fn heartbeat() -> UplinkBody {
        UplinkBody::Heartbeat { firmware: "1".into(), uptime_s: 1.0, os: "qnx".into() }
    }

    #[test]
    fn sequence_numbers_survive_a_restart_and_acked_messages_are_not_resent() {
        let d = tmp("restart");
        {
            let mut ob = Outbox::open(&d, Limits::default()).unwrap();
            assert_eq!(ob.enqueue("rn-1", MonoS::new(1.0), 1000, event(Severity::Alarm)).unwrap(), 1);
            assert_eq!(ob.enqueue("rn-1", MonoS::new(2.0), 2000, heartbeat()).unwrap(), 2);
            assert_eq!(ob.enqueue("rb-1", MonoS::new(2.0), 2000, heartbeat()).unwrap(), 1);
            let b = ob.batch(2, u64::MAX);
            assert_eq!(b.len(), 2);
            ob.ack(&b).unwrap();
            assert_eq!(ob.pending_len(), 1);
        }
        let mut ob = Outbox::open(&d, Limits::default()).unwrap();
        assert_eq!(ob.pending_len(), 1, "only the unacked message is pending after a restart");
        assert_eq!(ob.batch(10, u64::MAX)[0].source, "rb-1");
        assert_eq!(ob.enqueue("rn-1", MonoS::new(3.0), 3000, heartbeat()).unwrap(), 3, "seq continues after restart");
    }

    #[test]
    fn a_torn_last_line_is_ignored() {
        let d = tmp("torn");
        {
            let mut ob = Outbox::open(&d, Limits::default()).unwrap();
            ob.enqueue("rn-1", MonoS::new(1.0), 1000, event(Severity::Alert)).unwrap();
        }
        let mut f = OpenOptions::new().append(true).open(d.join("outbox.jsonl")).unwrap();
        f.write_all(b"{\"seq\":2,\"sour").unwrap();
        let ob = Outbox::open(&d, Limits::default()).unwrap();
        assert_eq!(ob.pending_len(), 1);
    }

    #[test]
    fn capacity_drops_heartbeats_first_and_never_care_events() {
        let d = tmp("cap");
        let hb_len = line_of(&Uplink { seq: 1, source: "rn-1".into(), device_t: MonoS::new(0.0), at_unix_ms: 0, body: heartbeat() }).unwrap().len() as u64;
        let ev_len = line_of(&Uplink { seq: 1, source: "rn-1".into(), device_t: MonoS::new(0.0), at_unix_ms: 0, body: event(Severity::Alarm) }).unwrap().len() as u64;
        // Three heartbeats and two alarms are one byte over the soft limit, so the second alarm forces a drop.
        let limits = Limits { soft_bytes: 3 * hb_len + 2 * ev_len - 1, hard_bytes: 3 * hb_len + 4 * ev_len };
        let mut ob = Outbox::open(&d, limits).unwrap();
        for i in 0..3 {
            ob.enqueue("rn-1", MonoS::new(i as f64), i, heartbeat()).unwrap(); // an integer, not an f32 time
        }
        ob.enqueue("rn-1", MonoS::new(4.0), 4, event(Severity::Alarm)).unwrap();
        ob.enqueue("rn-1", MonoS::new(5.0), 5, event(Severity::Alarm)).unwrap();
        assert!(ob.dropped() >= 1, "a heartbeat was dropped to make room");
        let classes: Vec<Class> = ob.pending.iter().map(|e| e.class).collect();
        assert_eq!(classes.iter().filter(|c| **c == Class::Urgent).count(), 2);
        // Fill with alarms up to the hard limit: heartbeats all go, alarms stay, then refusal.
        let mut refused = false;
        for i in 0..10 {
            match ob.enqueue("rn-1", MonoS::new(10.0 + i as f64), 10 + i, event(Severity::Alarm)) { // an integer, not an f32 time
                Ok(_) => {}
                Err(EnqueueError::Full) => {
                    refused = true;
                    break;
                }
                Err(e) => panic!("{e}"),
            }
        }
        assert!(refused, "the hard limit refuses a care event instead of dropping one");
        assert!(ob.pending.iter().all(|e| e.class == Class::Urgent));
    }

    #[test]
    fn batches_respect_message_and_byte_bounds_but_always_carry_one() {
        let d = tmp("batch");
        let mut ob = Outbox::open(&d, Limits::default()).unwrap();
        for i in 0..5 {
            ob.enqueue("rn-1", MonoS::new(i as f64), i, heartbeat()).unwrap(); // an integer, not an f32 time
        }
        assert_eq!(ob.batch(3, u64::MAX).len(), 3);
        assert_eq!(ob.batch(10, 1).len(), 1);
        let seqs: Vec<u64> = ob.batch(10, u64::MAX).iter().map(|m| m.seq).collect();
        assert_eq!(seqs, vec![1, 2, 3, 4, 5]);
    }
}
