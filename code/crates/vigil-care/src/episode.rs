//! Alarm episodes: the lifecycle of what staff are asked to deal with. The
//! one rule set for every consumer (the room node records it; the cloud,
//! the staff app, the insights and the website read what it recorded).
//!
//! An episode opens with a resident's first raising alert (Alert or Alarm
//! severity) and collects every further raising alert until it closes:
//! - **acknowledged** when a carer takes it in the staff app;
//! - **arrived** when the carer checks in with the resident (implies acknowledged);
//! - **resolved** by the carer in the staff app: the only way an episode
//!   with an Alarm closes. An episode that raised a Fall resolves only with
//!   complete post-fall checks (NICE QS86 statements 4–6,
//!   `PostFallChecks::problems`); otherwise the node refuses and records
//!   the refusal, and the episode stays open;
//! - **auto-resolved** [D], an episode of Alerts only, when the room node
//!   has confirmed the resident lying in bed for `auto_resolve_s` with no new
//!   raising alert (a bed exit that ended back in bed needs no visit);
//! - **called** when a raising alert calls staff under the home's
//!   commissioned dispatch policy (crate::dispatch: every Alarm, the kinds
//!   the home listed, a flagged resident's bed exit at night): the episode
//!   records when, for which alert, and the policy's assignment;
//! - **escalated** when its call is not acknowledged within the policy's
//!   `escalate_after_s` (the staff app then calls the next carer).
//!
//! Headline: the highest rank wins (`headline_rank`: the severity, and within
//! Alarm a Fall above every other kind, ledger N-62); among equal rank the
//! latest raising alert, until the episode is acknowledged; after that it
//! changes only for a higher rank (the carer's task does not change under
//! them, but a resident on the floor is always what the call is about).
//!
//! The robot's responses (dispatched, arrived, checked
//! breathing or depth, opened or closed its camera) are recorded on the
//! open episode; they never raise and never change the headline.
//!
//! Keys: a staff command names the episode it acts on by its key, the
//! node's boot and the episode's id in that boot. A boot is one start of the
//! care rules from power-on state (vigil_nodes::care::BootStore): a counter
//! persisted by the node, for order, and a random nonce drawn at the start,
//! for uniqueness that does not depend on the counter's storage surviving
//! (a replaced filesystem, a restored backup, a cloned image). With the
//! node's serial a key is never reused. An episode lost in a power cycle
//! answers commands `Stale`, never a new episode with the same id.

use crate::dispatch::{calls_staff, Assignment, DispatchPolicy, ResidentAt};
use crate::engine::Alert;
use vigil_core::care::{EventKind, PostFallChecks, Severity, StaffActionKind};
use vigil_core::state::PersonState;
use vigil_core::time::MonoS;

pub use crate::defaults::AUTO_RESOLVE_S;

/// The lifecycle's settings: the home's commissioned dispatch policy and the
/// resident's part of it (from the care plan the node is provisioned with, or
/// before that the product's default plan, crate::defaults), and the
/// auto-resolve time [D].
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct EpisodeConfig {
    /// Confirmed in bed this long, with no new alert, closes an Alert-only episode, s [D: `AUTO_RESOLVE_S`].
    pub auto_resolve_s: f32,
    /// Which raising alerts call staff, who is called, and when an
    /// unacknowledged call escalates.
    pub dispatch: DispatchPolicy,
    /// The resident's care plan calls staff to their bed exit at night.
    pub bed_exit_call_at_night: bool,
}

impl EpisodeConfig {
    /// The commissioned policy and the resident's flag, with `AUTO_RESOLVE_S`.
    pub fn new(dispatch: DispatchPolicy, bed_exit_call_at_night: bool) -> Self {
        EpisodeConfig { auto_resolve_s: AUTO_RESOLVE_S, dispatch, bed_exit_call_at_night }
    }

    /// The product's default care plan's settings (crate::defaults): what a
    /// room node's episodes run on from boot until it is provisioned.
    pub fn product_defaults() -> Self {
        use crate::defaults as d;
        let dispatch = DispatchPolicy {
            call_staff_for: d::DEFAULT_CALL_STAFF_FOR.to_vec(),
            assignment: d::DEFAULT_ASSIGNMENT,
            escalate_after_s: d::DEFAULT_ESCALATE_AFTER_S,
        };
        EpisodeConfig::new(dispatch, d::DEFAULT_BED_EXIT_CALL_AT_NIGHT)
    }
}

/// An episode called staff (crate::dispatch).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Call {
    /// When: the first raising alert of the episode that calls staff.
    pub t: MonoS,
    /// That alert's kind.
    pub kind: EventKind,
    /// Who is called (the policy's assignment).
    pub assignment: Assignment,
}

/// A command for an episode that is already closed.
pub const ALREADY_RESOLVED: &str = "the episode is already resolved";
/// A command for an episode that is not one of this boot's (`Outcome::Stale`).
pub const NOT_THIS_BOOT: &str = "no episode with that key on the room node's current boot";

/// One raising alert of an episode.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Raised {
    pub t: MonoS,
    pub kind: EventKind,
    pub severity: Severity,
}

/// A raise's place in the headline order: its severity, and within Alarm a
/// Fall above every other kind (ledger N-62: a resident who falls during a
/// call staff have already acknowledged, say for walking without the aid,
/// is on the floor, and the call's headline says so). An E-Call too: a press
/// may or may not mean a fall, while a detected Fall is the specific
/// emergency.
pub fn headline_rank(r: &Raised) -> (Severity, bool) {
    (r.severity, r.severity == Severity::Alarm && r.kind == EventKind::Fall)
}

/// How an episode closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum Resolution {
    /// A carer resolved it in the staff app.
    Staff,
    /// Alerts only, and the resident was confirmed back in bed.
    Auto,
}

/// One start of the node's care rules from power-on state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Boot {
    /// The persisted boot counter (for order and reading).
    pub counter: u32,
    /// Drawn at random at the start (for uniqueness).
    pub nonce: u64,
}

/// An episode's key on its room node (with the node's serial: for good).
pub use vigil_core::care::EpisodeKey;

/// The robot's response to an episode, as the robot reported it.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Response {
    pub t: MonoS,
    pub kind: EventKind,
    /// Who reported it (the robot).
    pub source: String,
}

/// A staff command the node refused, with why (shown to the carer as it is).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Refusal {
    pub t: MonoS,
    pub action: StaffActionKind,
    pub by: Option<String>,
    pub command_id: Option<String>,
    pub reason: String,
}

/// A carer's command from the staff app.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct StaffCommand {
    pub t: MonoS,
    /// The episode the carer acted on.
    pub episode: EpisodeKey,
    pub action: StaffActionKind,
    /// With Resolve: the post-fall checks (read with Resolve only).
    pub post_fall: Option<PostFallChecks>,
    /// The carer (staff pseudonym).
    pub by: Option<String>,
    /// The staff app's id for this command; the node echoes applied ones.
    pub command_id: Option<String>,
}

/// What the node did with a staff command.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Applied (a repeated command id: applied before, nothing changes).
    Applied(Vec<EpisodeChange>),
    /// Refused, with the reason; recorded on the episode.
    Refused(String),
    /// The episode is not one of this boot's: lost in a power cycle.
    Stale,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Episode {
    pub id: u32,
    /// The node's boot counter when it opened.
    pub boot: u32,
    /// That boot's nonce.
    pub boot_nonce: u64,
    pub opened_t: MonoS,
    /// Every raising alert, in order.
    pub raised: Vec<Raised>,
    /// The headline at every change, in order (the first is the opening alert).
    pub headlines: Vec<Raised>,
    /// Whether, when and how it called staff (None: none of its alerts did).
    pub call: Option<Call>,
    pub acknowledged_t: Option<MonoS>,
    pub acknowledged_by: Option<String>,
    pub arrived_t: Option<MonoS>,
    pub arrived_by: Option<String>,
    pub escalated_t: Option<MonoS>,
    pub resolved_t: Option<MonoS>,
    pub resolved_by: Option<String>,
    pub resolution: Option<Resolution>,
    /// The robot's responses, in order.
    pub responses: Vec<Response>,
    /// Staff commands refused, in order.
    pub refused: Vec<Refusal>,
    /// The post-fall checks it was resolved with.
    pub post_fall: Option<PostFallChecks>,
    /// The id of every staff command applied, in order.
    pub applied_commands: Vec<String>,
}

impl Episode {
    pub fn key(&self) -> EpisodeKey {
        EpisodeKey { boot: self.boot, nonce: self.boot_nonce, id: self.id }
    }

    /// The headline now.
    pub fn headline(&self) -> Raised {
        *self.headlines.last().expect("an episode opens with a headline")
    }

    /// The highest severity raised.
    pub fn severity(&self) -> Severity {
        self.raised.iter().map(|r| r.severity).max().unwrap_or(Severity::Alert)
    }

    pub fn is_open(&self) -> bool {
        self.resolved_t.is_none()
    }

    /// The episode raised a fall (its resolution needs the post-fall checks).
    pub fn fell(&self) -> bool {
        self.raised.iter().any(|r| r.kind == EventKind::Fall)
    }

    /// The command was seen before: applied (Some(None)) or refused (Some(Some(reason))).
    fn seen(&self, command_id: Option<&String>) -> Option<Option<String>> {
        let id = command_id?;
        if self.applied_commands.contains(id) {
            return Some(None);
        }
        self.refused.iter().find(|r| r.command_id.as_ref() == Some(id)).map(|r| Some(r.reason.clone()))
    }

    fn refuse(&mut self, cmd: &StaffCommand, reason: String) -> Outcome {
        self.refused.push(Refusal {
            t: cmd.t,
            action: cmd.action,
            by: cmd.by.clone(),
            command_id: cmd.command_id.clone(),
            reason: reason.clone(),
        });
        Outcome::Refused(reason)
    }
}

/// Why resolving an episode is refused, if it is: one that raised a fall
/// needs complete post-fall checks (NICE QS86 statements 4–6), with every
/// unmet statement in the reason.
pub fn resolve_refusal(fell: bool, post_fall: Option<&PostFallChecks>) -> Option<String> {
    if !fell {
        return None;
    }
    match post_fall {
        None => Some(PostFallChecks::MISSING.into()),
        Some(c) => {
            let p = c.problems();
            (!p.is_empty()).then(|| p.join("; "))
        }
    }
}

/// The robot's responses to an episode (recorded on it, never raising).
pub fn is_response(kind: EventKind) -> bool {
    use EventKind as K;
    matches!(
        kind,
        K::RobotDispatched
            | K::RobotArrived
            | K::RobotBreathingCheck
            | K::RobotDepthCheck
            | K::RobotCameraOpened
            | K::RobotCameraClosed
            | K::RobotStoodDown
            | K::RobotSafetyStop
    )
}

/// What changed, for the caller's log.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EpisodeChange {
    Opened { id: u32 },
    Raised { id: u32 },
    Headline { id: u32 },
    /// A raising alert called staff (the episode's first call).
    Called { id: u32 },
    Acknowledged { id: u32 },
    Arrived { id: u32 },
    Escalated { id: u32 },
    Resolved { id: u32, resolution: Resolution },
}

/// One resident's episodes in one boot of the node.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Episodes {
    cfg: EpisodeConfig,
    boot: Boot,
    open: Option<Episode>,
    closed: Vec<Episode>,
    next_id: u32,
    /// Since when the resident has been confirmed in bed with no new alert.
    settled_since: Option<MonoS>,
    /// Episodes changed since `take_changed` (ids; repeats removed there).
    changed: Vec<u32>,
}

impl Episodes {
    /// `boot`: this start of the node's care rules (vigil_nodes::care::BootStore).
    pub fn new(cfg: EpisodeConfig, boot: Boot) -> Self {
        Episodes { cfg, boot, open: None, closed: Vec::new(), next_id: 1, settled_since: None, changed: Vec::new() }
    }

    /// Every episode whose record changed since the last call, as it is now,
    /// in id order: what the room node uplinks after each request (the
    /// whole record, so readers never rebuild an episode from its changes).
    pub fn take_changed(&mut self) -> Vec<Episode> {
        let mut ids = std::mem::take(&mut self.changed);
        ids.sort_unstable();
        ids.dedup();
        ids.iter()
            .filter_map(|id| self.closed.iter().chain(self.open.iter()).find(|e| e.id == *id).cloned())
            .collect()
    }

    pub fn boot(&self) -> Boot {
        self.boot
    }

    /// The episode open now, if any.
    pub fn open(&self) -> Option<&Episode> {
        self.open.as_ref()
    }

    /// Every episode so far, closed ones first.
    pub fn all(&self) -> Vec<Episode> {
        self.closed.iter().cloned().chain(self.open.iter().cloned()).collect()
    }

    /// The policy that applies (its assignment and escalation).
    pub fn config(&self) -> &EpisodeConfig {
        &self.cfg
    }

    /// A care rule raised `a` (Info alerts and state changes are not
    /// episodes); `night`: inside the resident's night window when it was
    /// raised (what a bed exit's call depends on, crate::dispatch).
    pub fn on_alert(&mut self, a: &Alert, night: bool) -> Vec<EpisodeChange> {
        if a.severity == Severity::Info || a.kind == EventKind::StateChanged {
            return Vec::new();
        }
        let r = Raised { t: a.t, kind: a.kind, severity: a.severity };
        let resident = ResidentAt { bed_exit_call_at_night: self.cfg.bed_exit_call_at_night, night };
        let call = calls_staff(&self.cfg.dispatch, a.kind, a.severity, resident)
            .then_some(Call { t: a.t, kind: a.kind, assignment: self.cfg.dispatch.assignment });
        self.settled_since = None;
        match &mut self.open {
            None => {
                let id = self.next_id;
                self.next_id += 1;
                self.open = Some(Episode {
                    id,
                    boot: self.boot.counter,
                    boot_nonce: self.boot.nonce,
                    opened_t: r.t,
                    raised: vec![r],
                    headlines: vec![r],
                    call,
                    acknowledged_t: None,
                    acknowledged_by: None,
                    arrived_t: None,
                    arrived_by: None,
                    escalated_t: None,
                    resolved_t: None,
                    resolved_by: None,
                    resolution: None,
                    responses: Vec::new(),
                    refused: Vec::new(),
                    post_fall: None,
                    applied_commands: Vec::new(),
                });
                self.changed.push(id);
                let mut out = vec![EpisodeChange::Opened { id }];
                if call.is_some() {
                    out.push(EpisodeChange::Called { id });
                }
                out
            }
            Some(e) => {
                self.changed.push(e.id);
                e.raised.push(r);
                let head = e.headline();
                let takes_over = if e.acknowledged_t.is_some() {
                    headline_rank(&r) > headline_rank(&head)
                } else {
                    headline_rank(&r) >= headline_rank(&head)
                };
                let mut out = vec![EpisodeChange::Raised { id: e.id }];
                if takes_over {
                    e.headlines.push(r);
                    out.push(EpisodeChange::Headline { id: e.id });
                }
                // The first alert that calls staff calls them; later ones join that call.
                if e.call.is_none() && call.is_some() {
                    e.call = call;
                    out.push(EpisodeChange::Called { id: e.id });
                }
                out
            }
        }
    }

    /// The robot responded (`is_response` kinds): recorded on the open
    /// episode, if there is one. Returns whether it was recorded.
    pub fn on_response(&mut self, t: MonoS, kind: EventKind, source: &str) -> bool {
        match self.open.as_mut() {
            Some(e) if is_response(kind) => {
                e.responses.push(Response { t, kind, source: source.to_string() });
                self.changed.push(e.id);
                true
            }
            _ => false,
        }
    }

    /// A carer's command from the staff app on the episode it names.
    pub fn on_staff(&mut self, cmd: &StaffCommand) -> Outcome {
        if (cmd.episode.boot, cmd.episode.nonce) != (self.boot.counter, self.boot.nonce) {
            return Outcome::Stale;
        }
        let id = cmd.episode.id;
        if let Some(e) = self.closed.iter_mut().find(|e| e.id == id) {
            return match e.seen(cmd.command_id.as_ref()) {
                Some(None) => Outcome::Applied(Vec::new()),
                Some(Some(reason)) => Outcome::Refused(reason),
                None => {
                    self.changed.push(id);
                    e.refuse(cmd, ALREADY_RESOLVED.into())
                }
            };
        }
        let Some(e) = self.open.as_mut().filter(|e| e.id == id) else {
            return Outcome::Stale;
        };
        match e.seen(cmd.command_id.as_ref()) {
            Some(None) => return Outcome::Applied(Vec::new()),
            Some(Some(reason)) => return Outcome::Refused(reason),
            None => {}
        }
        if cmd.action == StaffActionKind::Resolve {
            if let Some(reason) = resolve_refusal(e.fell(), cmd.post_fall.as_ref()) {
                self.changed.push(id);
                return e.refuse(cmd, reason);
            }
        }
        let (t, by) = (cmd.t, cmd.by.clone());
        let mut out = Vec::new();
        if e.acknowledged_t.is_none() {
            e.acknowledged_t = Some(t);
            e.acknowledged_by = by.clone();
            out.push(EpisodeChange::Acknowledged { id });
        }
        e.applied_commands.extend(cmd.command_id.iter().cloned());
        if cmd.command_id.is_some() || !out.is_empty() {
            self.changed.push(id);
        }
        match cmd.action {
            StaffActionKind::Acknowledge => {}
            StaffActionKind::Arrive => {
                if e.arrived_t.is_none() {
                    e.arrived_t = Some(t);
                    e.arrived_by = by;
                    self.changed.push(id);
                    out.push(EpisodeChange::Arrived { id });
                }
            }
            StaffActionKind::Resolve => {
                e.resolved_by = by;
                e.post_fall = cmd.post_fall.clone();
                out.push(self.close(t, Resolution::Staff));
            }
        }
        Outcome::Applied(out)
    }

    /// Every care tick: escalation and auto-resolve on the confirmed state.
    pub fn tick(&mut self, t: MonoS, confirmed: Option<PersonState>) -> Vec<EpisodeChange> {
        let Some(e) = self.open.as_mut() else {
            self.settled_since = None;
            return Vec::new();
        };
        let mut out = Vec::new();
        if e.acknowledged_t.is_none() && e.escalated_t.is_none() {
            if e.call.is_some_and(|c| t - c.t >= self.cfg.dispatch.escalate_after_s as f64) {
                e.escalated_t = Some(t);
                self.changed.push(e.id);
                out.push(EpisodeChange::Escalated { id: e.id });
            }
        }
        let alerts_only = e.severity() < Severity::Alarm;
        if alerts_only && confirmed == Some(PersonState::LyingInBed) {
            let since = *self.settled_since.get_or_insert(t);
            if t - since >= self.cfg.auto_resolve_s as f64 {
                out.push(self.close(t, Resolution::Auto));
            }
        } else {
            self.settled_since = None;
        }
        out
    }

    fn close(&mut self, t: MonoS, resolution: Resolution) -> EpisodeChange {
        let mut e = self.open.take().expect("closing an open episode");
        e.resolved_t = Some(t);
        e.resolution = Some(resolution);
        let id = e.id;
        self.changed.push(id);
        self.closed.push(e);
        self.settled_since = None;
        EpisodeChange::Resolved { id, resolution }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_core::care::MoveMethod;

    const BOOT: Boot = Boot { counter: 3, nonce: 0x5eed_0000_0000_0003 };

    /// The node time `t` seconds after boot.
    fn s(t: f32) -> MonoS {
        MonoS::from_f32(t)
    }

    /// A policy that lists no kind (only Alarms call), escalation after 120 s; no flag.
    fn cfg() -> EpisodeConfig {
        EpisodeConfig::new(DispatchPolicy { call_staff_for: Vec::new(), assignment: Assignment::NearestFree, escalate_after_s: 120.0 }, false)
    }

    fn alert(t: f32, kind: EventKind, severity: Severity) -> Alert {
        Alert { t: s(t), kind, severity, message: String::new(), state: None }
    }

    /// The episodes under a policy listing `kinds`, escalating after `escalate_after_s`.
    fn under(kinds: Vec<EventKind>, escalate_after_s: f32, flagged: bool) -> Episodes {
        let p = DispatchPolicy { call_staff_for: kinds, assignment: Assignment::NotifyAll, escalate_after_s };
        Episodes::new(EpisodeConfig::new(p, flagged), BOOT)
    }

    #[test]
    fn a_listed_kind_calls_staff_an_unlisted_one_does_not_and_an_alarm_always_does() {
        let listed = vec![EventKind::LongBathroomStay];
        let mut e = under(listed.clone(), 120.0, false);
        let out = e.on_alert(&alert(5.0, EventKind::LongBathroomStay, Severity::Alert), true);
        assert_eq!(out, vec![EpisodeChange::Opened { id: 1 }, EpisodeChange::Called { id: 1 }]);
        let call = e.open().unwrap().call.expect("a listed kind calls staff");
        assert_eq!((call.t, call.kind, call.assignment), (s(5.0), EventKind::LongBathroomStay, Assignment::NotifyAll));

        let mut e = under(listed.clone(), 120.0, false);
        e.on_alert(&alert(1.0, EventKind::SittingOnBedEdge, Severity::Alert), true);
        e.on_alert(&alert(2.0, EventKind::AidOutOfReach, Severity::Alert), true);
        assert_eq!(e.open().unwrap().call, None, "unlisted kinds open an episode that calls no one");
        // The fall joins it and calls: the call is the fall's.
        let out = e.on_alert(&alert(9.0, EventKind::Fall, Severity::Alarm), true);
        assert!(out.contains(&EpisodeChange::Called { id: 1 }), "{out:?}");
        assert_eq!(e.open().unwrap().call.map(|c| (c.t, c.kind)), Some((s(9.0), EventKind::Fall)));
        // A later calling alert joins the call, it does not move it.
        e.on_alert(&alert(12.0, EventKind::WalkingWithoutAid, Severity::Alarm), true);
        assert_eq!(e.open().unwrap().call.map(|c| c.t), Some(s(9.0)));

        let mut none = under(Vec::new(), 120.0, false);
        none.on_alert(&alert(3.0, EventKind::ECall, Severity::Alarm), false);
        assert!(none.open().unwrap().call.is_some(), "an Alarm calls whatever the list");
    }

    #[test]
    fn an_unacknowledged_call_escalates_at_the_commissioned_time_and_one_that_calls_no_one_never_does() {
        let mut e = under(vec![EventKind::LongBathroomStay], 45.0, false);
        e.on_alert(&alert(10.0, EventKind::LongBathroomStay, Severity::Alert), true);
        assert!(e.tick(s(54.9), Some(PersonState::InBathroom)).is_empty(), "not yet 45 s");
        assert_eq!(e.tick(s(55.0), Some(PersonState::InBathroom)), vec![EpisodeChange::Escalated { id: 1 }]);
        assert_eq!(e.open().unwrap().escalated_t, Some(s(55.0)));
        assert!(e.tick(s(500.0), Some(PersonState::InBathroom)).is_empty(), "once");

        // Acknowledged in time: no escalation.
        let mut e = under(vec![EventKind::LongBathroomStay], 45.0, false);
        e.on_alert(&alert(10.0, EventKind::LongBathroomStay, Severity::Alert), true);
        applied(e.on_staff(&cmd(30.0, 1, StaffActionKind::Acknowledge)));
        assert!(e.tick(s(200.0), Some(PersonState::InBathroom)).is_empty());

        // An episode no alert of which calls staff never escalates.
        let mut e = under(vec![EventKind::LongBathroomStay], 45.0, false);
        e.on_alert(&alert(10.0, EventKind::SittingOnBedEdge, Severity::Alert), true);
        assert!(e.tick(s(1000.0), Some(PersonState::SittingOnBedEdge)).is_empty());
        assert_eq!(e.open().unwrap().escalated_t, None);
    }

    #[test]
    fn a_night_bed_exit_calls_only_for_a_flagged_resident_and_a_daytime_one_does_not() {
        let bed_exit = |flagged: bool, night: bool| {
            let mut e = under(vec![EventKind::LongBathroomStay], 120.0, flagged);
            e.on_alert(&alert(1.0, EventKind::BedExit, Severity::Alert), night);
            e.open().unwrap().call.is_some()
        };
        assert!(bed_exit(true, true), "flagged, at night: calls");
        assert!(!bed_exit(true, false), "flagged, by day: does not");
        assert!(!bed_exit(false, true), "not flagged, at night: does not");
        assert!(!bed_exit(false, false));
    }

    /// A command from carer `staff-1` on episode `id` of this boot.
    fn cmd(t: f32, id: u32, action: StaffActionKind) -> StaffCommand {
        StaffCommand {
            t: s(t),
            episode: EpisodeKey { boot: BOOT.counter, nonce: BOOT.nonce, id },
            action,
            post_fall: None,
            by: Some("staff-1".into()),
            command_id: Some(format!("apt-1/{id}/{}/{}", action.name(), (t * 1000.0).round() as u64)),
        }
    }

    fn checks(fracture: bool, moved: MoveMethod) -> PostFallChecks {
        PostFallChecks {
            fracture_signs: fracture,
            spinal_injury_signs: false,
            moved,
            medical_examination_by: "GP (morning visit)".into(),
            head_injury_suspected: false,
        }
    }

    fn applied(o: Outcome) -> Vec<EpisodeChange> {
        match o {
            Outcome::Applied(c) => c,
            other => panic!("not applied: {other:?}"),
        }
    }

    #[test]
    fn the_latest_equal_severity_leads_until_acknowledged_then_only_higher() {
        let mut e = Episodes::new(cfg(), BOOT);
        e.on_alert(&alert(1.0, EventKind::SittingOnBedEdge, Severity::Alert), true);
        e.on_alert(&alert(2.0, EventKind::AidOutOfReach, Severity::Alert), true);
        assert_eq!(e.open().unwrap().headline().kind, EventKind::AidOutOfReach, "latest of equal severity");
        applied(e.on_staff(&cmd(3.0, 1, StaffActionKind::Acknowledge)));
        e.on_alert(&alert(4.0, EventKind::BedExit, Severity::Alert), true);
        assert_eq!(e.open().unwrap().headline().kind, EventKind::AidOutOfReach, "unchanged after acknowledgement");
        e.on_alert(&alert(5.0, EventKind::Fall, Severity::Alarm), true);
        assert_eq!(e.open().unwrap().headline().kind, EventKind::Fall, "a higher severity always leads");
        e.on_alert(&alert(6.0, EventKind::BedExit, Severity::Alert), true);
        assert_eq!(e.open().unwrap().headline().kind, EventKind::Fall, "a lower one never does");
        assert_eq!(e.open().unwrap().headlines.len(), 3);
    }

    /// N-62: a Fall raised during an acknowledged episode takes the headline
    /// from an Alarm of another kind (the showcase night's apartment 1: a call
    /// for walking without the aid, acknowledged, then the resident falls), and
    /// a later Alarm of another kind does not take it back. In the reverse
    /// order the Fall keeps the headline, acknowledged or not.
    #[test]
    fn a_fall_takes_the_headline_of_an_acknowledged_alarm_and_keeps_it() {
        let mut e = Episodes::new(cfg(), BOOT);
        e.on_alert(&alert(1.0, EventKind::WalkingWithoutAid, Severity::Alarm), true);
        applied(e.on_staff(&cmd(2.0, 1, StaffActionKind::Acknowledge)));
        let changes = e.on_alert(&alert(3.0, EventKind::Fall, Severity::Alarm), true);
        assert!(changes.contains(&EpisodeChange::Headline { id: 1 }), "{changes:?}");
        let ep = e.open().unwrap();
        assert_eq!(ep.headline().kind, EventKind::Fall, "the fall takes the acknowledged call's headline");
        let kinds: Vec<_> = ep.headlines.iter().map(|h| h.kind).collect();
        assert_eq!(kinds, [EventKind::WalkingWithoutAid, EventKind::Fall]);
        e.on_alert(&alert(4.0, EventKind::WalkingWithoutAid, Severity::Alarm), true);
        assert_eq!(e.open().unwrap().headline().kind, EventKind::Fall, "a later alarm of another kind does not take it back");

        for acknowledged in [false, true] {
            let mut e = Episodes::new(cfg(), BOOT);
            e.on_alert(&alert(1.0, EventKind::Fall, Severity::Alarm), true);
            if acknowledged {
                applied(e.on_staff(&cmd(2.0, 1, StaffActionKind::Acknowledge)));
            }
            e.on_alert(&alert(3.0, EventKind::WalkingWithoutAid, Severity::Alarm), true);
            let ep = e.open().unwrap();
            assert_eq!(ep.headline().kind, EventKind::Fall, "the fall first, acknowledged: {acknowledged}");
            assert_eq!((ep.raised.len(), ep.headlines.len()), (2, 1), "acknowledged: {acknowledged}");
        }
    }

    /// N-62: a Fall ranks above an E-Call too. A press may or may not mean a
    /// fall, while a detected Fall is the specific emergency: a Fall during an
    /// acknowledged E-Call takes the headline, and once a Fall headlines a
    /// later E-Call does not take it back, acknowledged or not.
    #[test]
    fn a_fall_ranks_above_an_e_call_in_either_order() {
        let mut e = Episodes::new(cfg(), BOOT);
        e.on_alert(&alert(1.0, EventKind::ECall, Severity::Alarm), true);
        applied(e.on_staff(&cmd(2.0, 1, StaffActionKind::Acknowledge)));
        e.on_alert(&alert(3.0, EventKind::Fall, Severity::Alarm), true);
        let kinds: Vec<_> = e.open().unwrap().headlines.iter().map(|h| h.kind).collect();
        assert_eq!(kinds, [EventKind::ECall, EventKind::Fall], "a fall during an acknowledged E-Call takes the headline");

        for acknowledged in [false, true] {
            let mut e = Episodes::new(cfg(), BOOT);
            e.on_alert(&alert(1.0, EventKind::Fall, Severity::Alarm), true);
            if acknowledged {
                applied(e.on_staff(&cmd(2.0, 1, StaffActionKind::Acknowledge)));
            }
            e.on_alert(&alert(3.0, EventKind::ECall, Severity::Alarm), true);
            let ep = e.open().unwrap();
            assert_eq!(ep.headline().kind, EventKind::Fall, "a later E-Call does not take it back, acknowledged: {acknowledged}");
            assert_eq!((ep.raised.len(), ep.headlines.len()), (2, 1));
        }
    }

    #[test]
    fn an_alert_only_episode_closes_itself_once_the_resident_is_back_in_bed() {
        let cfg = cfg();
        let mut e = Episodes::new(cfg.clone(), BOOT);
        e.on_alert(&alert(0.0, EventKind::BedExit, Severity::Alert), true);
        assert!(e.tick(s(10.0), Some(PersonState::Walking)).is_empty());
        e.tick(s(20.0), Some(PersonState::LyingInBed));
        assert!(e.open().is_some(), "not yet {} s in bed", cfg.auto_resolve_s);
        let out = e.tick(s(20.0 + cfg.auto_resolve_s), Some(PersonState::LyingInBed));
        assert_eq!(out, vec![EpisodeChange::Resolved { id: 1, resolution: Resolution::Auto }]);
        assert!(e.open().is_none());
        // A new alert opens a new episode; a command for the closed one is refused and recorded.
        assert_eq!(e.on_alert(&alert(200.0, EventKind::BedExit, Severity::Alert), true), vec![EpisodeChange::Opened { id: 2 }]);
        assert_eq!(e.on_staff(&cmd(201.0, 1, StaffActionKind::Arrive)), Outcome::Refused(ALREADY_RESOLVED.into()));
        assert_eq!(e.all()[0].refused.len(), 1);
    }

    #[test]
    fn a_fall_never_closes_itself_escalates_unacknowledged_and_closes_on_staff_resolve_with_the_checks() {
        let cfg = cfg();
        let mut e = Episodes::new(cfg.clone(), BOOT);
        e.on_alert(&alert(10.0, EventKind::Fall, Severity::Alarm), true);
        let out = e.tick(s(10.0 + cfg.dispatch.escalate_after_s), Some(PersonState::LyingOnFloor));
        assert_eq!(out, vec![EpisodeChange::Escalated { id: 1 }]);
        assert!(e.tick(s(500.0), Some(PersonState::LyingInBed)).is_empty(), "an Alarm episode never auto-resolves");
        let out = applied(e.on_staff(&cmd(510.0, 1, StaffActionKind::Arrive)));
        assert_eq!(out, vec![EpisodeChange::Acknowledged { id: 1 }, EpisodeChange::Arrived { id: 1 }]);
        let resolve = StaffCommand { post_fall: Some(checks(false, MoveMethod::StaffAssisted)), ..cmd(600.0, 1, StaffActionKind::Resolve) };
        assert_eq!(applied(e.on_staff(&resolve)), vec![EpisodeChange::Resolved { id: 1, resolution: Resolution::Staff }]);
        let all = e.all();
        assert_eq!(all.len(), 1);
        let ep = &all[0];
        assert_eq!((ep.acknowledged_t, ep.arrived_t, ep.resolved_t), (Some(s(510.0)), Some(s(510.0)), Some(s(600.0))));
        let by = Some("staff-1".to_string());
        assert_eq!((&ep.acknowledged_by, &ep.arrived_by, &ep.resolved_by), (&by, &by, &by));
        assert_eq!(ep.post_fall, resolve.post_fall);
        assert_eq!(ep.applied_commands, vec!["apt-1/1/arrive/510000", "apt-1/1/resolve/600000"]);
    }

    #[test]
    fn a_fall_resolved_without_complete_checks_is_refused_recorded_and_stays_open() {
        let mut e = Episodes::new(cfg(), BOOT);
        e.on_alert(&alert(10.0, EventKind::Fall, Severity::Alarm), true);
        applied(e.on_staff(&cmd(40.0, 1, StaffActionKind::Arrive)));
        // The carer resolves before the checks.
        let early = cmd(45.0, 1, StaffActionKind::Resolve);
        assert_eq!(e.on_staff(&early), Outcome::Refused(PostFallChecks::MISSING.into()));
        // With signs of a fracture, helped up by staff and no examiner named: both statements.
        let wrong = StaffCommand {
            post_fall: Some(PostFallChecks { medical_examination_by: String::new(), ..checks(true, MoveMethod::StaffAssisted) }),
            ..cmd(50.0, 1, StaffActionKind::Resolve)
        };
        let both = format!("{}; {}", PostFallChecks::MOVED_WITH_SIGNS, PostFallChecks::NO_EXAMINER);
        assert_eq!(e.on_staff(&wrong), Outcome::Refused(both.clone()));
        // The same command again (a re-delivery): the same answer, recorded once.
        assert_eq!(e.on_staff(&wrong), Outcome::Refused(both));
        let open = e.open().expect("still open");
        assert_eq!(open.refused.len(), 2);
        assert_eq!(open.refused[0].reason, PostFallChecks::MISSING);
        assert_eq!(open.refused[0].command_id, early.command_id);
        assert_eq!(open.refused[0].by.as_deref(), Some("staff-1"));
        assert_eq!(open.applied_commands, vec!["apt-1/1/arrive/40000"], "refused commands are not applied");
        // Checks done: resolved.
        let ok = StaffCommand { post_fall: Some(checks(true, MoveMethod::LiftingEquipment)), ..cmd(300.0, 1, StaffActionKind::Resolve) };
        applied(e.on_staff(&ok));
        assert!(e.open().is_none());
        // A non-fall episode resolves without checks.
        e.on_alert(&alert(400.0, EventKind::LongBathroomStay, Severity::Alert), true);
        applied(e.on_staff(&cmd(420.0, 2, StaffActionKind::Resolve)));
        assert!(e.open().is_none());
    }

    #[test]
    fn a_repeated_command_id_is_applied_once() {
        let mut e = Episodes::new(cfg(), BOOT);
        e.on_alert(&alert(1.0, EventKind::BedExit, Severity::Alert), true);
        let ack = cmd(2.0, 1, StaffActionKind::Acknowledge);
        assert_eq!(applied(e.on_staff(&ack)), vec![EpisodeChange::Acknowledged { id: 1 }]);
        assert!(applied(e.on_staff(&ack)).is_empty());
        assert_eq!(e.open().unwrap().applied_commands.len(), 1);
    }

    #[test]
    fn a_command_naming_another_boot_or_an_unknown_id_is_stale_never_a_new_episode_with_the_same_id() {
        // Before the power cycle: episode 1 of boot 3 opens; the node goes down.
        let mut before = Episodes::new(cfg(), BOOT);
        before.on_alert(&alert(1.0, EventKind::Fall, Severity::Alarm), true);
        let lost = before.open().unwrap().key();
        // After it: boot 4, a new episode 1.
        let next = Boot { counter: BOOT.counter + 1, nonce: 0x0bad_cafe_0000_0004 };
        let mut after = Episodes::new(cfg(), next);
        after.on_alert(&alert(5.0, EventKind::BedExit, Severity::Alert), true);
        assert_eq!(after.open().unwrap().id, lost.id, "the same id ...");
        let old = StaffCommand { episode: lost, ..cmd(6.0, lost.id, StaffActionKind::Resolve) };
        assert_eq!(after.on_staff(&old), Outcome::Stale, "... is a different episode");
        let open = after.open().unwrap();
        assert!(open.refused.is_empty() && open.applied_commands.is_empty() && open.acknowledged_t.is_none());
        let unknown = EpisodeKey { boot: next.counter, nonce: next.nonce, id: 9 };
        assert_eq!(after.on_staff(&StaffCommand { episode: unknown, ..cmd(7.0, 9, StaffActionKind::Arrive) }), Outcome::Stale);
        // The counter's storage lost (a replaced filesystem, a cloned image):
        // the counter repeats, the nonce does not, and the old key stays stale.
        let mut cloned = Episodes::new(cfg(), Boot { counter: BOOT.counter, nonce: 0x0000_0000_dead_beef });
        cloned.on_alert(&alert(8.0, EventKind::Fall, Severity::Alarm), true);
        assert_eq!((cloned.open().unwrap().boot, cloned.open().unwrap().id), (lost.boot, lost.id));
        assert_eq!(cloned.on_staff(&old), Outcome::Stale);
    }

    #[test]
    fn responses_are_recorded_on_the_open_episode_and_never_raise_or_lead() {
        let mut e = Episodes::new(cfg(), BOOT);
        assert!(!e.on_response(s(0.5), EventKind::RobotDispatched, "robot-1"), "no episode open");
        e.on_alert(&alert(1.0, EventKind::Fall, Severity::Alarm), true);
        assert!(e.on_response(s(2.0), EventKind::RobotDispatched, "robot-1"));
        assert!(e.on_response(s(9.0), EventKind::RobotArrived, "robot-1"));
        assert!(e.on_response(s(12.0), EventKind::RobotDepthCheck, "robot-1"));
        assert!(!e.on_response(s(13.0), EventKind::BedExit, "robot-1"), "not a response kind");
        // The robot leaving a dispatch it did not finish is part of the record.
        assert!(e.on_response(s(14.0), EventKind::RobotStoodDown, "robot-1"));
        let ep = e.open().unwrap();
        assert_eq!(ep.responses.iter().map(|r| r.kind).collect::<Vec<_>>(), vec![
            EventKind::RobotDispatched,
            EventKind::RobotArrived,
            EventKind::RobotDepthCheck,
            EventKind::RobotStoodDown
        ]);
        assert_eq!((ep.raised.len(), ep.headlines.len()), (1, 1));
    }

    #[test]
    fn the_changed_records_replayed_in_order_end_as_the_final_episodes() {
        let mut e = Episodes::new(cfg(), BOOT);
        let mut last: std::collections::BTreeMap<u32, Episode> = Default::default();
        let mut updates = 0;
        let mut take = |e: &mut Episodes| {
            for ep in e.take_changed() {
                updates += 1;
                last.insert(ep.id, ep);
            }
        };
        e.on_alert(&alert(1.0, EventKind::BedExit, Severity::Alert), true);
        take(&mut e);
        e.on_alert(&alert(5.0, EventKind::Fall, Severity::Alarm), true);
        take(&mut e);
        e.on_response(s(9.0), EventKind::RobotArrived, "robot-1");
        take(&mut e);
        assert!(e.tick(s(10.0), Some(PersonState::LyingOnFloor)).is_empty());
        take(&mut e);
        e.tick(s(5.0 + cfg().dispatch.escalate_after_s), Some(PersonState::LyingOnFloor));
        take(&mut e);
        e.on_staff(&cmd(130.0, 1, StaffActionKind::Arrive));
        take(&mut e);
        e.on_staff(&cmd(131.0, 1, StaffActionKind::Resolve)); // refused: no checks
        take(&mut e);
        e.on_staff(&cmd(131.0, 1, StaffActionKind::Resolve)); // the same command again: no change
        take(&mut e);
        let ok = StaffCommand { post_fall: Some(checks(false, MoveMethod::StaffAssisted)), ..cmd(200.0, 1, StaffActionKind::Resolve) };
        e.on_staff(&ok);
        take(&mut e);
        e.on_alert(&alert(300.0, EventKind::BedExit, Severity::Alert), true);
        take(&mut e);
        for k in 0..70 {
            e.tick(s(301.0 + k as f32), Some(PersonState::LyingInBed));
            take(&mut e);
        }
        assert_eq!(last.into_values().collect::<Vec<_>>(), e.all(), "the last record of each episode is its final one");
        // Opened, raised, response, escalated, arrived, refused, resolved; opened, auto-resolved.
        assert_eq!(updates, 9);
        assert!(e.take_changed().is_empty());
    }

    #[test]
    fn info_and_state_changes_open_nothing_and_staff_without_an_episode_is_stale() {
        let mut e = Episodes::new(cfg(), BOOT);
        assert!(e.on_alert(&alert(1.0, EventKind::StateChanged, Severity::Info), true).is_empty());
        assert_eq!(e.on_staff(&cmd(2.0, 1, StaffActionKind::Resolve)), Outcome::Stale);
        assert!(e.all().is_empty());
    }
}
