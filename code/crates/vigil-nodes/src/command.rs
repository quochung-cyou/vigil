//! Staff commands on the room node: what the cloud signs, the node checks
//! before anything reaches the care rules (docs/CLOUD.md "Command key",
//! docs/devices/SECURITY.md).
//!
//! A command comes down from the cloud through the gateway and the site link.
//! Neither may forge, redirect or replay one, so the node checks, in order:
//! - the signature: Ed25519 over `node_command_signing_bytes(body)` by one of the
//!   keys built into the image (build.rs, keys/cloud-command-keys.pub). A command
//!   that fails is dropped unanswered: it did not come from the cloud;
//! - the target: this node's serial. A command for another node is dropped (the
//!   gateway misrouted it; answering for that node would be wrong);
//! - the id: `valid_command_id`, else `Rejected { "command id" }`;
//! - the claim generation: a higher one is adopted and the sequence starts again
//!   at 1; a lower one is a command from an earlier owner of the device:
//!   `Rejected`, even if unexpired;
//! - the sequence, per claim, from 1, in the order staff acted:
//!   - the next one is taken;
//!   - the cloud lists every command it has no answer for, lowest first, so a
//!     list whose lowest is past the next expected means those were answered
//!     (by this node, before its state was lost): the sequence goes on there;
//!   - a gap inside the list waits (only a gateway leaving one out makes it);
//!   - an earlier one was answered already, and is answered again from the kept
//!     outcome, at most once a minute (its answer may still be on its way up);
//!   - an earlier owner's numbers never move this sequence;
//! - the expiry, against the cloud's own clock as the gateway passes it down (an
//!   RCU has no battery-backed clock that could be trusted): without a fresh cloud
//!   time the command waits, since its expiry cannot be checked (the time comes
//!   with every list, so it waits only while the gateway is cut off from the
//!   cloud); past `expires_at_ms`, `Stale`.
//!
//! What passes is applied through the care rules (vigil_care::episode, which
//! may still refuse it), and its outcome is kept. The claim, the next sequence
//! and the recent answers live in a state file written atomically, so a restart
//! neither forgets the sequence nor answers a repeat differently.

use crate::bus::ProductBus;
use crate::msg::{CareReq, CommandOutcome, MonoS, StaffActionMsg};
use crate::runtime::Uplink;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use ring::signature::{UnparsedPublicKey, ED25519};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use vigil_contract::{node_command_signing_bytes, valid_command_id, NodeCommand, NodeCommandBody};

include!(concat!(env!("OUT_DIR"), "/command_keys.rs"));

/// Answers kept for repeats [D]: a few nights of staff actions on one room node.
pub const KEPT_ANSWERS: usize = 512;
/// A repeat is answered again at most this often [D]: the cloud lists a command until
/// it has the answer, so while the first answer is on its way up the gateway's
/// next poll brings the command again.
pub const REANSWER_EVERY: Duration = Duration::from_secs(60);

pub const EXPIRED: &str = "the command expired before it reached the room node";
pub const EARLIER_OWNER: &str = "a command from an earlier owner of the device (lower claim generation)";
pub const BAD_ID: &str = "command id";
pub const ANSWERED_EARLIER: &str = "answered earlier; the answer is no longer kept";

/// One answer for the cloud: `UplinkBody::CommandResult`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    pub id: String,
    pub seq: u64,
    pub outcome: CommandOutcome,
}

/// What to do next with the commands the gateway holds for this node.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Apply it through the care rules (`staff_action`), then `applied`.
    Apply(NodeCommandBody),
    /// Send this answer up; nothing reaches the care rules.
    Answer(Answer),
    /// Nothing to do now.
    Idle,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct State {
    claim: u64,
    next_seq: u64,
    answers: VecDeque<Answer>,
}

pub struct CommandGate {
    serial: String,
    keys: Vec<[u8; 32]>,
    path: PathBuf,
    state: State,
    /// When each answer was last sent (the first time, or a repeat).
    last_answered: HashMap<String, Instant>,
    reanswer_every: Duration,
    /// Commands dropped (bad signature, another node's): for the log and status.
    pub dropped: u64,
    /// The next command waits for the cloud's clock (the last `step` had none).
    pub waiting_for_clock: bool,
    /// The sequence was taken up at this number (its state was behind the cloud's
    /// list); for the log, which clears it.
    pub took_up_at: Option<u64>,
}

/// Whether one of `keys` signed `cmd`.
pub fn signed_by_any(cmd: &NodeCommand, keys: &[[u8; 32]]) -> bool {
    let Ok(sig) = URL_SAFE_NO_PAD.decode(cmd.sig.as_bytes()) else { return false };
    let msg = node_command_signing_bytes(&cmd.body);
    keys.iter().any(|k| UnparsedPublicKey::new(&ED25519, k).verify(&msg, &sig).is_ok())
}

/// The care rules' form of a command that passed, at care time `t`.
pub fn staff_action(body: &NodeCommandBody, t: MonoS) -> StaffActionMsg {
    StaffActionMsg {
        t,
        episode: body.episode,
        action: body.action,
        post_fall: body.post_fall.clone(),
        by: Some(body.actor.clone()),
        command_id: Some(body.id.clone()),
    }
}

impl CommandGate {
    /// The gate of the room node `serial`, with the image's keys, its state in `path`
    /// (none yet: a new node). A state file that does not parse is an error: starting
    /// over would forget the claim and the sequence.
    pub fn open(serial: &str, path: &Path) -> io::Result<CommandGate> {
        CommandGate::with_keys(serial, path, COMMAND_KEYS.to_vec())
    }

    /// As `open`, with other keys (the tests sign with the contract's published test key).
    pub fn with_keys(serial: &str, path: &Path, keys: Vec<[u8; 32]>) -> io::Result<CommandGate> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let state = match std::fs::read(path) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display())))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => State::default(),
            Err(e) => return Err(e),
        };
        Ok(CommandGate {
            serial: serial.to_string(),
            keys,
            path: path.to_path_buf(),
            state,
            last_answered: HashMap::new(),
            reanswer_every: REANSWER_EVERY,
            dropped: 0,
            waiting_for_clock: false,
            took_up_at: None,
        })
    }

    /// How often a repeat may be answered again (default `REANSWER_EVERY`).
    pub fn reanswer_every(mut self, every: Duration) -> CommandGate {
        self.reanswer_every = every;
        self
    }

    pub fn claim(&self) -> u64 {
        self.state.claim
    }

    fn save(&self) -> io::Result<()> {
        let tmp = self.path.with_extension("tmp");
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&serde_json::to_vec(&self.state).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?)?;
        f.sync_all()?;
        std::fs::rename(&tmp, &self.path)?;
        if let Some(dir) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::File::open(dir)?.sync_all()?;
        }
        Ok(())
    }

    fn kept(&self, id: &str) -> Option<&Answer> {
        self.state.answers.iter().find(|a| a.id == id)
    }

    /// Answer `body` with `outcome` without the care rules, and keep it.
    fn answer(&mut self, body: &NodeCommandBody, outcome: CommandOutcome) -> io::Result<Step> {
        let a = Answer { id: body.id.clone(), seq: body.seq, outcome };
        self.keep(a.clone(), body.claim == self.state.claim)?;
        Ok(Step::Answer(a))
    }

    /// Keep an answer; one of the current claim's moves its sequence on (an earlier
    /// owner's numbers belong to that owner's sequence, not this one).
    fn keep(&mut self, a: Answer, current_claim: bool) -> io::Result<()> {
        if current_claim && self.state.next_seq <= a.seq {
            self.state.next_seq = a.seq + 1;
        }
        self.last_answered.insert(a.id.clone(), Instant::now());
        self.state.answers.retain(|k| k.id != a.id);
        self.state.answers.push_back(a);
        while self.state.answers.len() > KEPT_ANSWERS {
            self.state.answers.pop_front();
        }
        self.save()
    }

    /// The next thing to do with `pending` (the commands the gateway holds for this
    /// node, in any order), with the cloud's time now (`None`: no fresh cloud time).
    pub fn step(&mut self, pending: &[NodeCommand], cloud_now_ms: Option<i64>) -> io::Result<Step> {
        // Only commands the cloud signed for this node count at all.
        let mut ours: Vec<&NodeCommand> = Vec::new();
        for c in pending {
            if !signed_by_any(c, &self.keys) || c.body.target != self.serial {
                self.dropped += 1;
                continue;
            }
            ours.push(c);
        }
        // A higher claim generation: a new owner. Its sequence starts again.
        if let Some(top) = ours.iter().map(|c| c.body.claim).max() {
            if top > self.state.claim {
                self.state.claim = top;
                self.state.next_seq = 1;
                self.save()?;
            }
        }
        ours.sort_by_key(|c| (c.body.claim, c.body.seq));
        // The cloud lists every command of this node it has no answer for, lowest first
        // (vigil_cloud::episodes::pending; an answer takes one off), so when the lowest
        // listed for this claim is past the next expected, those before it were answered,
        // by this node before its state was lost. The sequence is taken up there:
        // waiting for them would wait forever.
        if let Some(low) = ours.iter().filter(|c| c.body.claim == self.state.claim).map(|c| c.body.seq).min() {
            if low > self.state.next_seq.max(1) {
                self.state.next_seq = low;
                self.took_up_at = Some(low);
                self.save()?;
            }
        }
        // An earlier owner's command, not yet answered: refused once.
        if let Some(c) = ours.iter().find(|c| c.body.claim < self.state.claim && self.kept(&c.body.id).is_none()) {
            let b = c.body.clone();
            return self.answer(&b, CommandOutcome::Rejected { reason: EARLIER_OWNER.into() });
        }
        // New work first: the next in the sequence. A gap inside the list waits: only a
        // gateway leaving one out makes it, and the cloud lists it again.
        let next = self.state.next_seq.max(1);
        self.waiting_for_clock = false;
        if let Some(c) = ours.iter().find(|c| c.body.claim == self.state.claim && c.body.seq == next) {
            let b = c.body.clone();
            if !valid_command_id(&b.id) {
                return self.answer(&b, CommandOutcome::Rejected { reason: BAD_ID.into() });
            }
            match cloud_now_ms {
                // Without the cloud's clock the expiry cannot be checked: the command
                // waits (the time comes with every list), never applied on a guess.
                None => self.waiting_for_clock = true,
                Some(now) if now > b.expires_at_ms => return self.answer(&b, CommandOutcome::Stale { reason: EXPIRED.into() }),
                Some(_) => return Ok(Step::Apply(b)),
            }
        }
        // Then repeats of what was answered, from the kept outcome, at most once per
        // `reanswer_every` since it was last sent.
        for c in ours.iter().filter(|c| c.body.claim <= self.state.claim && (c.body.claim < self.state.claim || c.body.seq < next)) {
            let b = &c.body;
            let due = self.last_answered.get(&b.id).map_or(true, |t| t.elapsed() >= self.reanswer_every);
            if !due {
                continue;
            }
            self.last_answered.insert(b.id.clone(), Instant::now());
            let outcome = match self.kept(&b.id) {
                Some(k) => k.outcome.clone(),
                None => CommandOutcome::Stale { reason: ANSWERED_EARLIER.into() },
            };
            return Ok(Step::Answer(Answer { id: b.id.clone(), seq: b.seq, outcome }));
        }
        Ok(Step::Idle)
    }

    /// The care rules' outcome for a command `step` handed out; kept, then sent up.
    pub fn applied(&mut self, body: &NodeCommandBody, outcome: CommandOutcome) -> io::Result<Answer> {
        let a = Answer { id: body.id.clone(), seq: body.seq, outcome };
        self.keep(a.clone(), body.claim == self.state.claim)?;
        Ok(a)
    }
}

/// Where the commands come from: on the device, the site link (`SiteLink::commands`),
/// which asks the gateway for them.
pub trait CommandSource: Send {
    /// The commands the gateway holds for this node, and the cloud's clock now
    /// (`None`: no fresh cloud time).
    fn commands(&mut self) -> io::Result<(Vec<NodeCommand>, Option<i64>)>;
}

/// What the command path did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Served {
    /// Commands that reached the care rules (which applied or refused each).
    pub applied: u64,
    /// Answers without the care rules: refused at the gate, or a repeat.
    pub answered: u64,
}

/// One pass over `pending`: every step the gate allows, until it has nothing more
/// (at most one step per listed command and one more, so no list keeps a pass going).
/// A command that passes goes to the care rules at care time `t`. Then, in order:
/// 1. the episode's record goes to `up` (`Uplink::care`);
/// 2. the answer is kept;
/// 3. the answer goes to `up`.
/// A pass that fails before 2 applies the command again on the next pass: the care
/// rules know its id and change nothing, so the record is fetched from them and
/// sent again. A pass that fails after 2 sends the kept answer as a repeat.
pub fn serve(
    gate: &mut CommandGate,
    pending: &[NodeCommand],
    cloud_now_ms: Option<i64>,
    t: MonoS,
    care: &mut dyn ProductBus,
    up: &mut dyn Uplink,
) -> io::Result<Served> {
    let mut served = Served::default();
    for _ in 0..=pending.len() {
        match gate.step(pending, cloud_now_ms)? {
            Step::Idle => break,
            Step::Answer(a) => {
                up.answer(t, &a)?;
                served.answered += 1;
            }
            Step::Apply(body) => {
                let mut rep = care.care(CareReq::Staff(staff_action(&body, t)))?.rep;
                let outcome = rep
                    .command
                    .clone()
                    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "the care node gave no outcome for a staff command"))?;
                let key = body.episode;
                let mine = |e: &crate::msg::EpisodeMsg| (e.boot, e.boot_nonce, e.id) == (key.boot, key.nonce, key.id);
                if !matches!(outcome, CommandOutcome::Stale { .. }) && !rep.changed_episodes.iter().any(mine) {
                    // Applied before (the care rules know the id): the record as it is now.
                    let all = care.care(CareReq::Episodes)?.rep;
                    rep.changed_episodes.extend(all.changed_episodes);
                    if !rep.changed_episodes.iter().any(mine) {
                        rep.changed_episodes.extend(all.episodes.into_iter().filter(|e| mine(e)));
                    }
                }
                up.care(t, &rep)?;
                let a = gate.applied(&body, outcome)?;
                up.answer(t, &a)?;
                served.applied += 1;
            }
        }
    }
    Ok(served)
}

/// The connections a pass needs; opened again after a failure.
pub struct Links {
    pub source: Box<dyn CommandSource>,
    pub care: Box<dyn ProductBus + Send>,
    pub up: Box<dyn Uplink>,
}

/// How often the command path asks the site link [D]: as often as the site link asks
/// the gateway (vigil_sitelink::forwarder::COMMAND_POLL_MS, 1 s).
pub const POLL_EVERY: Duration = Duration::from_secs(1);
/// Dropped commands are logged at most this often [D]: the cloud lists an unanswered
/// command on every poll, so one forged command would otherwise log every second.
pub const DROPPED_LOG_EVERY: Duration = Duration::from_secs(60);

fn pass(
    gate: &mut CommandGate,
    links: &mut Option<Links>,
    open: &mut impl FnMut() -> io::Result<Links>,
    clock: &impl Fn() -> MonoS,
) -> io::Result<Served> {
    if links.is_none() {
        *links = Some(open()?);
    }
    let l = links.as_mut().expect("opened above");
    let (pending, cloud_now_ms) = l.source.commands()?;
    serve(gate, &pending, cloud_now_ms, clock(), l.care.as_mut(), l.up.as_mut())
}

/// The command path until `stop`: a pass every `every`, at care time `clock()`.
/// A pass that fails (the site link or the care node restarting under the
/// supervisor) is logged, and the next one opens new connections with `open`;
/// the camera and radar loops never wait for it.
pub fn serve_forever(
    gate: &mut CommandGate,
    mut open: impl FnMut() -> io::Result<Links>,
    clock: impl Fn() -> MonoS,
    every: Duration,
    stop: &AtomicBool,
) -> Served {
    let mut total = Served::default();
    let mut links: Option<Links> = None;
    let mut failing: Option<String> = None;
    let (mut dropped_logged, mut dropped_at) = (0u64, None::<Instant>);
    let mut waiting = false;
    while !stop.load(Ordering::Relaxed) {
        match pass(gate, &mut links, &mut open, &clock) {
            Ok(s) => {
                total.applied += s.applied;
                total.answered += s.answered;
                if failing.take().is_some() {
                    eprintln!("room-node: staff commands: connected again");
                }
            }
            Err(e) => {
                links = None;
                let m = e.to_string();
                if failing.as_deref() != Some(m.as_str()) {
                    eprintln!("room-node: staff commands: {m}; trying again every {} ms", every.as_millis());
                }
                failing = Some(m);
            }
        }
        if gate.dropped > dropped_logged && dropped_at.is_none_or(|t| t.elapsed() >= DROPPED_LOG_EVERY) {
            eprintln!(
                "room-node: staff commands: {} dropped so far: not signed by a key this image accepts, or not for this node",
                gate.dropped
            );
            (dropped_logged, dropped_at) = (gate.dropped, Some(Instant::now()));
        }
        if let Some(seq) = gate.took_up_at.take() {
            eprintln!("room-node: staff commands: the gate's state was behind the cloud's list; the sequence goes on at {seq}");
        }
        if gate.waiting_for_clock != waiting {
            waiting = gate.waiting_for_clock;
            if waiting {
                eprintln!("room-node: staff commands wait for the cloud's clock (the site link has no fresh time from the gateway)");
            } else {
                eprintln!("room-node: staff commands: the cloud's clock is back");
            }
        }
        std::thread::sleep(every);
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::msg::StaffActionKind;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use vigil_contract::node_command_vector as v;
    use vigil_contract::UplinkBody;

    fn hex32(s: &str) -> [u8; 32] {
        let b: Vec<u8> = (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect();
        b.try_into().unwrap()
    }

    fn signer() -> Ed25519KeyPair {
        Ed25519KeyPair::from_seed_unchecked(&hex32(v::SEED_HEX)).unwrap()
    }

    fn public() -> [u8; 32] {
        signer().public_key().as_ref().try_into().unwrap()
    }

    fn sign(body: NodeCommandBody) -> NodeCommand {
        let sig = URL_SAFE_NO_PAD.encode(signer().sign(&node_command_signing_bytes(&body)).as_ref());
        NodeCommand { body, sig }
    }

    fn gate(name: &str) -> CommandGate {
        let dir = std::env::temp_dir().join(format!("vigil-command-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("commands.json");
        let _ = std::fs::remove_file(&path);
        CommandGate::with_keys(&v::body().target, &path, vec![public()]).unwrap()
    }

    fn cmd(claim: u64, seq: u64, id: &str) -> NodeCommand {
        let mut b = v::body();
        b.claim = claim;
        b.seq = seq;
        b.id = id.into();
        sign(b)
    }

    #[test]
    fn the_contracts_pinned_command_verifies_and_any_change_does_not() {
        // The cloud's signer and this verifier agree on the published vector.
        let sig = v::SIG_B64.to_string();
        let good = NodeCommand { body: v::body(), sig: sig.clone() };
        assert!(signed_by_any(&good, &[public()]));
        let mut moved = v::body();
        moved.target = "VRN-OTHER".into();
        assert!(!signed_by_any(&NodeCommand { body: moved, sig: sig.clone() }, &[public()]));
        let mut replayed = v::body();
        replayed.seq += 1;
        assert!(!signed_by_any(&NodeCommand { body: replayed, sig }, &[public()]));
        // The image's own keys are not the published test key.
        assert!(!COMMAND_KEYS.contains(&public()), "the test key must never be accepted by a real node");
        assert!(!COMMAND_KEYS.is_empty());
    }

    #[test]
    fn the_sequence_is_taken_in_order_gaps_wait_and_repeats_keep_their_answer() {
        let mut g = gate("seq");
        let (c1, c2, c3) = (cmd(2, 1, "a"), cmd(2, 2, "b"), cmd(2, 3, "c"));
        let now = Some(v::body().issued_at_ms + 1000);
        // In any order, 1 is applied first.
        let Step::Apply(b1) = g.step(&[c3.clone(), c1.clone(), c2.clone()], now).unwrap() else { panic!() };
        assert_eq!(b1.seq, 1);
        g.applied(&b1, CommandOutcome::Applied).unwrap();
        // A gap inside the list (a gateway left 2 out) waits, and 3 with it.
        assert_eq!(g.step(&[c1.clone(), c3.clone()], now).unwrap(), Step::Idle);
        assert_eq!(g.took_up_at, None, "nothing was skipped");
        let Step::Apply(b2) = g.step(&[c2.clone(), c3.clone()], now).unwrap() else { panic!() };
        assert_eq!(b2.seq, 2);
        g.applied(&b2, CommandOutcome::Rejected { reason: "post-fall checks".into() }).unwrap();
        // 1 and 2 come again (their answers still on the way up): new work first, and the
        // repeats wait a minute from their answer.
        let all = vec![c1.clone(), c2.clone(), c3.clone()];
        let Step::Apply(b3) = g.step(&all, now).unwrap() else { panic!("3 waits behind repeats") };
        assert_eq!(b3.seq, 3);
        g.applied(&b3, CommandOutcome::Applied).unwrap();
        assert_eq!(g.step(&all, now).unwrap(), Step::Idle, "nothing new; the repeats are not due yet");
        // Once due, each repeat is answered from its kept outcome, and then not again
        // until it is due again (here 0.2 s, by default a minute).
        let mut g = g.reanswer_every(Duration::from_millis(200));
        std::thread::sleep(Duration::from_millis(250));
        let Step::Answer(a) = g.step(&all, now).unwrap() else { panic!() };
        assert_eq!((a.id.as_str(), &a.outcome), ("a", &CommandOutcome::Applied));
        let Step::Answer(a) = g.step(&all, now).unwrap() else { panic!() };
        assert_eq!((a.id.as_str(), &a.outcome), ("b", &CommandOutcome::Rejected { reason: "post-fall checks".into() }));
        let Step::Answer(a) = g.step(&all, now).unwrap() else { panic!() };
        assert_eq!((a.id.as_str(), &a.outcome), ("c", &CommandOutcome::Applied));
        assert_eq!(g.step(&all, now).unwrap(), Step::Idle, "each repeat once per period");
    }

    #[test]
    fn forged_foreign_old_owner_bad_id_unsynchronised_and_expired_commands() {
        let mut g = gate("refuse");
        let now = Some(v::body().issued_at_ms + 1000);
        // Forged: signed by another key. Dropped, never answered.
        let other = Ed25519KeyPair::from_seed_unchecked(&[7u8; 32]).unwrap();
        let mut forged = v::body();
        forged.claim = 2;
        forged.seq = 1;
        let sig = URL_SAFE_NO_PAD.encode(other.sign(&node_command_signing_bytes(&forged)).as_ref());
        assert_eq!(g.step(&[NodeCommand { body: forged, sig }], now).unwrap(), Step::Idle);
        // Another node's, properly signed: dropped too.
        let mut foreign = v::body();
        foreign.target = "VRN-OTHER".into();
        foreign.seq = 1;
        assert_eq!(g.step(&[sign(foreign)], now).unwrap(), Step::Idle);
        assert_eq!(g.dropped, 2);
        // A bad id: rejected, and the sequence moves on.
        let Step::Answer(a) = g.step(&[cmd(2, 1, "bad\nid")], now).unwrap() else { panic!() };
        assert_eq!(a.outcome, CommandOutcome::Rejected { reason: BAD_ID.into() });
        // No cloud time: it waits, never applied on a guess, and is taken once the time is back.
        assert_eq!(g.step(&[cmd(2, 2, "x")], None).unwrap(), Step::Idle);
        assert!(g.waiting_for_clock);
        let Step::Apply(b) = g.step(&[cmd(2, 2, "x")], now).unwrap() else { panic!("the time is back") };
        assert!(!g.waiting_for_clock);
        g.applied(&b, CommandOutcome::Applied).unwrap();
        // Expired.
        let late = Some(v::body().expires_at_ms + 1);
        let Step::Answer(a) = g.step(&[cmd(2, 3, "y")], late).unwrap() else { panic!() };
        assert_eq!(a.outcome, CommandOutcome::Stale { reason: EXPIRED.into() });
        // A new owner (claim 3) restarts the sequence; the old owner's next command is refused.
        let Step::Apply(b) = g.step(&[cmd(3, 1, "new")], now).unwrap() else { panic!() };
        assert_eq!((b.claim, b.seq), (3, 1));
        g.applied(&b, CommandOutcome::Applied).unwrap();
        let Step::Answer(a) = g.step(&[cmd(2, 4, "old")], now).unwrap() else { panic!() };
        assert_eq!(a.outcome, CommandOutcome::Rejected { reason: EARLIER_OWNER.into() });
        // ... and moves nothing in the new owner's sequence, however high its number:
        // the new owner's 2 is applied, not taken for an answered one.
        let Step::Answer(a) = g.step(&[cmd(2, 40, "old-40")], now).unwrap() else { panic!() };
        assert_eq!(a.outcome, CommandOutcome::Rejected { reason: EARLIER_OWNER.into() });
        let Step::Apply(b) = g.step(&[cmd(3, 2, "new-2")], now).unwrap() else { panic!("the earlier owner's 40 moved the sequence") };
        assert_eq!((b.claim, b.seq), (3, 2));
    }

    #[test]
    fn a_node_whose_state_is_lost_takes_up_the_sequence_at_the_clouds_lowest() {
        // The cloud lists only what has no answer: 1..36 were answered before the state went.
        let mut g = gate("lost");
        let now = Some(v::body().issued_at_ms + 1000);
        let Step::Apply(b) = g.step(&[cmd(2, 38, "b"), cmd(2, 37, "a")], now).unwrap() else { panic!("waits on a gap that never closes") };
        assert_eq!((b.seq, g.took_up_at), (37, Some(37)));
        g.applied(&b, CommandOutcome::Applied).unwrap();
        let Step::Apply(b) = g.step(&[cmd(2, 38, "b")], now).unwrap() else { panic!() };
        assert_eq!(b.seq, 38);
    }

    /// What `serve` handed to the uplink, as the site link would get it.
    #[derive(Default)]
    struct Sent(Vec<UplinkBody>);

    impl Uplink for Sent {
        fn care(&mut self, _t: MonoS, rep: &crate::msg::CareRep) -> io::Result<()> {
            self.0.extend(rep.uplinks(&v::body().target));
            Ok(())
        }
        fn breathing(&mut self, _t: MonoS, _out: &crate::radar_dsp::RadarDspOut) -> io::Result<()> {
            unreachable!("the command path sends no breathing")
        }
        fn answer(&mut self, _t: MonoS, a: &Answer) -> io::Result<()> {
            self.0.push(UplinkBody::CommandResult { id: a.id.clone(), seq: a.seq, outcome: a.outcome.clone() });
            Ok(())
        }
    }

    #[test]
    fn a_command_that_passes_reaches_the_care_rules_and_its_record_and_answer_go_up() {
        // The care rules open an episode for a press, under this boot's key.
        let mut care = crate::bus::LocalBus::default();
        care.care(CareReq::Provision(crate::msg::fixtures::care_plan(120.0))).unwrap();
        let press = vigil_care::DeviceEvent::ECallPressed { t: MonoS::new(10.0), pendant: 7, rssi_dbm: -70.0 };
        let key = care.care(CareReq::Device(press)).unwrap().rep.open_episode.expect("the press opened an episode");
        // A carer acknowledges it in the staff app; the cloud signs the command.
        let mut b = v::body();
        (b.claim, b.seq, b.id, b.episode, b.action, b.post_fall) = (2, 1, "apt-1/1/ack/12000".into(), key, StaffActionKind::Acknowledge, None);
        let ack = sign(b);
        let mut g = gate("serve");
        let mut up = Sent::default();
        let now = Some(v::body().issued_at_ms + 1000);
        assert_eq!(serve(&mut g, &[ack.clone()], now, MonoS::new(12.0), &mut care, &mut up).unwrap(), Served { applied: 1, answered: 0 });
        // Up go the episode's record, acknowledged by that carer at that care time, then the answer.
        let [UplinkBody::Episode { episode }, UplinkBody::CommandResult { id, seq, outcome }] = &up.0[..] else { panic!("{:?}", up.0) };
        assert_eq!((episode.acknowledged_t, episode.acknowledged_by.as_deref()), (Some(MonoS::new(12.0)), Some(v::body().actor.as_str())));
        assert_eq!((id.as_str(), *seq, outcome), ("apt-1/1/ack/12000", 1, &CommandOutcome::Applied));
        // The gateway lists it again while the answer is on its way: never applied twice.
        assert_eq!(serve(&mut g, &[ack], now, MonoS::new(13.0), &mut care, &mut up).unwrap(), Served::default());
        assert_eq!(up.0.len(), 2);
        // The care rules' own answer goes up as it is: an episode of an earlier boot of the
        // care rules is Stale, and no record changes.
        let mut b = v::body();
        let earlier = vigil_contract::EpisodeKey { nonce: key.nonce ^ 1, ..key };
        (b.claim, b.seq, b.id, b.episode, b.action, b.post_fall) = (2, 2, "apt-1/1/ack/14000".into(), earlier, StaffActionKind::Acknowledge, None);
        assert_eq!(serve(&mut g, &[sign(b)], now, MonoS::new(14.0), &mut care, &mut up).unwrap(), Served { applied: 1, answered: 0 });
        assert_eq!(
            &up.0[2..],
            [UplinkBody::CommandResult {
                id: "apt-1/1/ack/14000".into(),
                seq: 2,
                outcome: CommandOutcome::Stale { reason: vigil_care::episode::NOT_THIS_BOOT.into() }
            }]
        );
    }

    /// An uplink whose site link fails the first record it is given.
    #[derive(Default)]
    struct FailsOnce(Sent, bool);

    impl Uplink for FailsOnce {
        fn care(&mut self, t: MonoS, rep: &crate::msg::CareRep) -> io::Result<()> {
            if !self.1 {
                self.1 = true;
                return Err(io::Error::other("the site link restarted"));
            }
            self.0.care(t, rep)
        }
        fn breathing(&mut self, t: MonoS, out: &crate::radar_dsp::RadarDspOut) -> io::Result<()> {
            self.0.breathing(t, out)
        }
        fn answer(&mut self, t: MonoS, a: &Answer) -> io::Result<()> {
            self.0.answer(t, a)
        }
    }

    #[test]
    fn a_pass_that_fails_after_the_care_rules_applied_still_sends_the_record_and_the_answer() {
        let mut care = crate::bus::LocalBus::default();
        care.care(CareReq::Provision(crate::msg::fixtures::care_plan(120.0))).unwrap();
        let press = vigil_care::DeviceEvent::ECallPressed { t: MonoS::new(10.0), pendant: 7, rssi_dbm: -70.0 };
        let key = care.care(CareReq::Device(press)).unwrap().rep.open_episode.unwrap();
        let mut b = v::body();
        (b.claim, b.seq, b.id, b.episode, b.action, b.post_fall) = (2, 1, "apt-1/1/ack/12000".into(), key, StaffActionKind::Acknowledge, None);
        let ack = sign(b);
        let mut g = gate("fails-once");
        let mut up = FailsOnce::default();
        let now = Some(v::body().issued_at_ms + 1000);
        // The care rules apply it; the record cannot go up: the pass fails, nothing is kept.
        assert!(serve(&mut g, &[ack.clone()], now, MonoS::new(12.0), &mut care, &mut up).is_err());
        assert!(up.0 .0.is_empty());
        // The next pass applies it again: the care rules change nothing (they know the id),
        // and the record as it stands goes up, then the answer.
        assert_eq!(serve(&mut g, &[ack], now, MonoS::new(13.0), &mut care, &mut up).unwrap(), Served { applied: 1, answered: 0 });
        let [UplinkBody::Episode { episode }, UplinkBody::CommandResult { outcome, .. }] = &up.0 .0[..] else { panic!("{:?}", up.0 .0) };
        assert_eq!(episode.acknowledged_t, Some(MonoS::new(12.0)), "acknowledged once, at the first pass");
        assert_eq!(outcome, &CommandOutcome::Applied);
    }

    #[test]
    fn the_claim_and_the_sequence_survive_a_restart() {
        let mut g = gate("restart");
        let now = Some(v::body().issued_at_ms + 1000);
        let Step::Apply(b) = g.step(&[cmd(2, 1, "a")], now).unwrap() else { panic!() };
        g.applied(&b, CommandOutcome::Applied).unwrap();
        let path = g.path.clone();
        drop(g);
        let mut g = CommandGate::with_keys(&v::body().target, &path, vec![public()]).unwrap();
        assert_eq!(g.claim(), 2);
        // After the restart the repeat keeps its answer (due at once: no send this run),
        // and the next one is taken, never the old one again.
        let Step::Answer(a) = g.step(&[cmd(2, 1, "a")], now).unwrap() else { panic!() };
        assert_eq!(a.outcome, CommandOutcome::Applied);
        let Step::Apply(b) = g.step(&[cmd(2, 1, "a"), cmd(2, 2, "b")], now).unwrap() else { panic!() };
        assert_eq!(b.seq, 2);
        std::fs::write(&path, b"{not json").unwrap();
        assert!(CommandGate::with_keys(&v::body().target, &path, vec![public()]).is_err(), "a damaged state is not a fresh start");
    }
}
