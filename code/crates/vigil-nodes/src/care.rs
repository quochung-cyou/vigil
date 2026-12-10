//! Care rules over the room node's observations (vigil-care), and the alarm
//! episodes they open (vigil_care::episode): acknowledged, arrived and
//! resolved by the staff app's commands, escalated and auto-resolved by the
//! rules, with the robot's responses recorded on them.
//!
//! The node runs the resident's care plan and the home's dispatch policy,
//! both commissioned (msg.rs `CarePlanMsg::commissioned`), once it is
//! provisioned with them (`CareReq::Provision`). From boot until then it runs
//! every care rule on the product's default care plan
//! (`CarePlanMsg::product_defaults`, vigil_care::defaults) and tells staff so
//! once, in its first reply (`EventKind::CareNotProvisioned`, a silent
//! notice; the defaults call staff more often than a commissioned plan, and
//! have no door rule). A Provision replaces the defaults; if staff were told,
//! its reply says so (`EventKind::CareProvisioned`). A plan the rules cannot
//! run (`CarePlanMsg::problem`) is refused: the node keeps the plan it had and
//! tells staff why. A node provisioned before anything else asks it tells
//! staff nothing.
//!
//! Episode keys survive power cycles. Every time the care rules start from
//! power-on state (the process starting, a Provision) is a boot
//! (`BootStore::advance`): a counter, persisted before use (on the product,
//! a file in the node's state directory), for order, and a nonce from the
//! OS random source, for uniqueness that does not depend on that file
//! surviving (a replaced filesystem, a restored backup, a cloned image).

use crate::msg::{CarePlanMsg, CareRep, CareReq, MonoS};
use crate::node::Node;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use vigil_care::{Alert, Boot, CareEngine, Episodes};

/// Where the care node's boots come from.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum BootStore {
    /// The product: the counter in a file (`FILE_NAME` in the node's state
    /// directory; /data/vigil, the image's data partition, on the device),
    /// the nonce from the OS random source.
    File(PathBuf),
    /// A simulated node: its counter in its own memory for as long as it
    /// exists, its nonce from a seeded generator (its simulated random
    /// source, so runs reproduce).
    Memory { last: u32, rng: u64 },
}

impl BootStore {
    /// The counter's file name in the node's state directory.
    pub const FILE_NAME: &'static str = "care-node.boot";

    /// A factory-new simulated node whose random source is seeded with `seed`.
    pub fn simulated(seed: u64) -> Self {
        BootStore::Memory { last: 0, rng: seed }
    }

    /// The next boot, its counter persisted before it is returned. A
    /// factory-new node (no counter yet) boots as 1. The file holds the last
    /// boot's counter in decimal.
    pub fn advance(&mut self) -> io::Result<Boot> {
        let path = match self {
            BootStore::Memory { last, rng } => {
                *last += 1;
                return Ok(Boot { counter: *last, nonce: splitmix64(rng) });
            }
            BootStore::File(path) => path,
        };
        let nonce = getrandom::u64().map_err(|e| io::Error::other(format!("care node: OS random source: {e}")))?;
        let last = match fs::read_to_string(&*path) {
            Ok(s) => s
                .trim()
                .parse::<u32>()
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", path.display())))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
            Err(e) => return Err(e),
        };
        let next = last
            .checked_add(1)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("{}: counter exhausted", path.display())))?;
        // Written and synced beside it, then renamed over it: a power cut
        // leaves the old count or the new one, never a torn file.
        let tmp = path.with_extension("boot.tmp");
        let mut f = fs::File::create(&tmp)?;
        writeln!(f, "{next}")?;
        f.sync_all()?;
        fs::rename(&tmp, &*path)?;
        Ok(Boot { counter: next, nonce })
    }
}

/// SplitMix64 (Steele, Lea and Flood, OOPSLA 2014): a simulated node's random source.
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// What staff have been told about the node's care plan.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
enum Told {
    /// Booted on the product's defaults: the first reply tells them.
    Due,
    /// Told it is not running a commissioned plan (`CareNotProvisioned`):
    /// the next applied Provision tells them it is.
    NotProvisioned,
    /// Nothing to tell: provisioned before anything else was asked, or told
    /// of the Provision.
    Nothing,
}

#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct CareNode {
    pub(crate) engine: CareEngine,
    episodes: Episodes,
    /// The last observation was inside the resident's night window (what an
    /// alert without a clock of its own, a device's, is raised in).
    night: bool,
    /// Running a commissioned plan (a Provision applied), not the product's defaults.
    provisioned: bool,
    told: Told,
    /// The latest node time a request carried (0 at boot): what a notice in
    /// the reply to a request without a time of its own is stamped with.
    last_t: MonoS,
    boots: BootStore,
}

impl CareNode {
    /// A node starting from power-on state (a boot), its counter in `boots`,
    /// on the product's default care plan until it is provisioned.
    pub fn new(mut boots: BootStore) -> io::Result<Self> {
        let boot = boots.advance()?;
        let plan = CarePlanMsg::product_defaults();
        Ok(CareNode {
            engine: CareEngine::new(plan.config()),
            episodes: Episodes::new(plan.episodes(), boot),
            night: false,
            provisioned: false,
            told: Told::Due,
            last_t: MonoS::new(0.0),
            boots,
        })
    }

    /// The care rules start from power-on state with `plan`: a new boot.
    fn provision(&mut self, plan: &CarePlanMsg) {
        // A node that cannot persist its boot counter, or draw its nonce,
        // stops here (its supervisor restarts it) rather than run unkeyed.
        let boot = self.boots.advance().expect("care node: cannot start a boot (counter or random source)");
        self.engine = CareEngine::new(plan.config());
        self.episodes = Episodes::new(plan.episodes(), boot);
        self.night = false;
        self.provisioned = true;
    }

    /// The boot the node is in.
    pub fn boot(&self) -> Boot {
        self.episodes.boot()
    }

    /// Provisioned with a commissioned care plan (else on the product's defaults).
    pub fn provisioned(&self) -> bool {
        self.provisioned
    }

    /// What the reply tells staff about the care plan, for a request that is
    /// not a Provision: on the defaults, once.
    fn notice(&mut self) -> Option<Alert> {
        (self.told == Told::Due).then(|| {
            self.told = Told::NotProvisioned;
            vigil_care::care_not_provisioned(self.last_t)
        })
    }

    /// A Provision: applied (and staff told, if they were told it was not),
    /// or refused with why, the node keeping the plan it had.
    fn provision_or_refuse(&mut self, plan: &CarePlanMsg) -> Option<Alert> {
        match plan.problem() {
            Some(why) => {
                self.told = Told::NotProvisioned;
                Some(vigil_care::care_plan_refused(self.last_t, &why, !self.provisioned))
            }
            None => {
                self.provision(plan);
                let told = std::mem::replace(&mut self.told, Told::Nothing);
                (told == Told::NotProvisioned).then(|| vigil_care::care_provisioned(self.last_t))
            }
        }
    }
}

/// A simulated node's random seed when nothing else sets it [D]: runs reproduce.
pub const SIMULATED_SEED: u64 = 0x5eed_ca4e_0000_0001;

impl Default for CareNode {
    /// A simulated node, factory-new (BootStore::simulated).
    fn default() -> Self {
        CareNode::new(BootStore::simulated(SIMULATED_SEED)).expect("a simulated boot store does not fail")
    }
}

impl Node for CareNode {
    type Req = CareReq;
    type Rep = CareRep;

    fn handle(&mut self, req: CareReq) -> CareRep {
        let t = match &req {
            CareReq::Observe(o) => Some(o.t),
            CareReq::Staff(s) => Some(s.t),
            CareReq::Response(r) => Some(r.t),
            CareReq::Device(e) => Some(e.t()),
            CareReq::RobotDepth(c) => Some(MonoS::from_f32(c.t)),
            CareReq::Provision(_) | CareReq::Episodes => None,
        };
        self.last_t = t.unwrap_or(self.last_t);
        // The care plan's notice (vigil_care::notices) leads the reply: never
        // an episode, never a call.
        let notice = match &req {
            CareReq::Provision(plan) => self.provision_or_refuse(plan),
            _ => self.notice(),
        };
        let mut episodes = Vec::new();
        let mut command = None;
        let alerts = match req {
            CareReq::Observe(obs) => {
                let (t, pos) = (obs.t, obs.resident_pos);
                self.night = self.engine.config().is_night(obs.clock_s);
                let alerts = self.engine.observe_at(&obs.into(), pos);
                for a in &alerts {
                    self.episodes.on_alert(a, self.night);
                }
                self.episodes.tick(t, self.engine.confirmed_state());
                alerts
            }
            CareReq::Provision(_) => Vec::new(),
            CareReq::Staff(s) => {
                command = Some(crate::msg::command_outcome(self.episodes.on_staff(&s.into())));
                Vec::new()
            }
            // A robot response belongs to the open episode it serves. With none
            // open, one that needs staff (a safety stop) is a technical notice: an
            // Alert uplinked as the node's event, and no episode (vigil_care::notices).
            CareReq::Response(r) => {
                if self.episodes.on_response(r.t, r.kind, &r.source) {
                    Vec::new()
                } else {
                    vigil_care::technical_notice(r.t, r.kind, &r.source).into_iter().collect()
                }
            }
            CareReq::Episodes => {
                episodes = self.episodes.all().iter().map(Into::into).collect();
                Vec::new()
            }
            // The robot's second opinion on an open fall is a response (as the
            // staff app's are): it is logged, and it neither raises nor changes
            // the episode's headline (the host forwards it as a Response too).
            CareReq::RobotDepth(check) => self.engine.observe_robot_depth(&check.into()),
            CareReq::Device(event) => {
                // An E-Call press opens (or raises) the same episode a fall
                // would; Info device events (a cancel, an audio call) are logged.
                let alert = event.alert();
                self.episodes.on_alert(&alert, self.night);
                vec![alert]
            }
        };
        CareRep {
            alerts: notice.into_iter().chain(alerts).map(Into::into).collect(),
            confirmed: self.engine.confirmed_state(),
            episodes,
            open_episode: self.episodes.open().map(|e| e.key()),
            command,
            changed_episodes: self.episodes.take_changed().iter().map(Into::into).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::msg::{
        Assignment, CommandOutcome, DepthCheckMsg, DispatchPolicyValue, EpisodeKeyMsg, EpisodeResponseMsg, MonoS, ObservationMsg,
        StaffActionMsg,
    };
    use std::sync::atomic::{AtomicU32, Ordering};
    use vigil_core::care::{EventKind, StaffActionKind};
    use vigil_core::state::PersonState;

    fn state_dir() -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("vigil-care-boot-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Observations from `t0` for `secs`: `state` throughout.
    fn observe(node: &mut CareNode, t0: f32, secs: f32, state: PersonState) -> Option<EpisodeKeyMsg> {
        let mut open = None;
        for k in 0..(secs * 10.0) as u32 {
            let t = t0 + k as f32 * 0.1;
            let obs = ObservationMsg { t: MonoS::from_f32(t), clock_s: 7200.0 + t, state, aid_distance_m: Some(0.4), aid_distance_bound_m: None, resident_pos: None };
            open = node.handle(CareReq::Observe(obs)).open_episode;
        }
        open
    }

    fn staff(t: MonoS, episode: EpisodeKeyMsg, action: StaffActionKind) -> StaffActionMsg {
        StaffActionMsg {
            t,
            episode,
            action,
            post_fall: None,
            by: Some("staff-1".into()),
            command_id: Some(StaffActionMsg::command_id("apt-1", episode.id, action, t)),
        }
    }

    /// A commissioned plan (msg.rs fixtures): the home calls staff for long
    /// bathroom stays (after 5 min here), escalating after `escalate_after_s`.
    fn plan_escalating_after(escalate_after_s: f32) -> CarePlanMsg {
        crate::msg::fixtures::care_plan(escalate_after_s)
    }

    fn plan() -> CarePlanMsg {
        plan_escalating_after(120.0)
    }

    /// Every request kind once, as a node meets them, at node times 0 to 4 s.
    fn one_of_each(key: EpisodeKeyMsg) -> Vec<CareReq> {
        let obs = ObservationMsg { t: MonoS::new(0.0), clock_s: 7200.0, state: PersonState::LyingInBed, aid_distance_m: None, aid_distance_bound_m: None, resident_pos: None };
        let check = DepthCheckMsg { t: 1.0, on_floor: Some(true), top_m: 0.3, length_m: 1.6, range_m: 1.2, frames: 5, staff_present: false };
        let response = EpisodeResponseMsg { t: MonoS::new(1.0), kind: EventKind::RobotArrived, source: "robot-1".into() };
        let press = vigil_care::DeviceEvent::ECallPressed { t: MonoS::new(2.0), pendant: 7, rssi_dbm: -60.0 };
        vec![
            CareReq::Observe(obs),
            CareReq::Episodes,
            CareReq::RobotDepth(check),
            CareReq::Response(response),
            CareReq::Device(press),
            CareReq::Staff(staff(MonoS::new(4.0), key, StaffActionKind::Acknowledge)),
        ]
    }

    /// The care plan notices in a reply (vigil_care::notices).
    fn notices(rep: &CareRep) -> Vec<(EventKind, String)> {
        let plan_notice = [EventKind::CareNotProvisioned, EventKind::CareProvisioned];
        rep.alerts.iter().filter(|a| plan_notice.contains(&a.kind)).map(|a| (a.kind, a.message.clone())).collect()
    }

    /// Ruling 1, test (1): a node with no Provision runs every care rule on
    /// the product's defaults (a fall is an Alarm that calls staff), and tells
    /// staff exactly once, in its first reply, as a silent notice with no episode.
    #[test]
    fn a_node_with_no_provision_raises_a_fall_alarm_and_tells_staff_once_it_runs_on_product_defaults() {
        use vigil_core::care::Severity;
        let mut node = CareNode::default();
        assert!(!node.provisioned());
        let key = EpisodeKeyMsg { boot: node.boot().counter, nonce: node.boot().nonce, id: 1 };
        let mut told = Vec::new();
        for (i, req) in one_of_each(key).into_iter().enumerate() {
            let rep = node.handle(req);
            if i == 0 {
                let n = rep.alerts.iter().find(|a| a.kind == EventKind::CareNotProvisioned).expect("the first reply tells staff");
                assert_eq!((n.severity, n.t), (Severity::Alert, MonoS::new(0.0)), "silent, at the request's time");
                assert!(n.message.starts_with("care not provisioned: running on product defaults"), "{}", n.message);
                assert!(n.message.contains("door alerts are off until the node is provisioned"), "{}", n.message);
                assert!(rep.changed_episodes.is_empty() && rep.open_episode.is_none(), "a notice opens no episode: {rep:?}");
            }
            told.extend(notices(&rep));
        }
        assert_eq!(told.len(), 1, "exactly once: {told:?}");
        // Every care rule runs: the press opened an episode (an Alarm, so it called staff);
        // the carer's command was applied, not refused.
        let eps = node.handle(CareReq::Episodes).episodes;
        assert_eq!(eps.len(), 1);
        assert_eq!(eps[0].headlines[0].kind, EventKind::ECall);
        assert!(eps[0].call.is_some_and(|c| c.kind == EventKind::ECall && c.assignment == Assignment::NotifyAll), "{:?}", eps[0].call);
        assert_eq!(eps[0].applied_commands.len(), 1);
        // A fall on the defaults: the Fall Alarm, its call, and still no second notice.
        let mut node = CareNode::default();
        observe(&mut node, 10.0, 3.0, PersonState::Standing);
        let mut raised = Vec::new();
        for k in 0..30u32 {
            let t = 13.0 + k as f32 * 0.1;
            let obs = ObservationMsg { t: MonoS::from_f32(t), clock_s: 7200.0 + t, state: PersonState::LyingOnFloor, aid_distance_m: Some(0.4), aid_distance_bound_m: None, resident_pos: None };
            let rep = node.handle(CareReq::Observe(obs));
            assert!(notices(&rep).is_empty(), "told once, in the first reply");
            raised.extend(rep.alerts.into_iter().map(|a| (a.kind, a.severity)));
        }
        assert!(raised.contains(&(EventKind::Fall, Severity::Alarm)), "{raised:?}");
        let fall = &node.handle(CareReq::Episodes).episodes[0];
        assert_eq!(fall.call.map(|c| c.kind), Some(EventKind::Fall), "an Alarm calls staff on the defaults");
    }

    /// Ruling 1, test (2): a Provision replaces the defaults, its reply clears
    /// the notice (CareProvisioned, only because staff had been told), and its
    /// values win: the plan's 5-min bathroom check, not the defaults' 10 min.
    /// A node provisioned before anything else tells staff nothing, then or after.
    #[test]
    fn a_provision_clears_the_notice_and_its_values_win_and_a_node_provisioned_at_start_tells_staff_nothing() {
        use vigil_core::care::Severity;
        let long_stay_after = |node: &mut CareNode| {
            let mut first = None;
            for k in 0..(11.0 * 60.0 * 10.0) as u32 {
                let t = 100.0 + k as f32 * 0.1;
                let obs = ObservationMsg { t: MonoS::from_f32(t), clock_s: 7200.0 + t, state: PersonState::InBathroom, aid_distance_m: None, aid_distance_bound_m: None, resident_pos: None };
                let rep = node.handle(CareReq::Observe(obs));
                assert!(notices(&rep).is_empty(), "{rep:?}");
                if rep.alerts.iter().any(|a| a.kind == EventKind::LongBathroomStay) {
                    first = first.or(Some(t - 100.0));
                }
            }
            first.expect("a long bathroom stay")
        };
        let mut node = CareNode::default();
        assert_eq!(notices(&node.handle(CareReq::Episodes)).len(), 1, "told: on the defaults");
        let rep = node.handle(CareReq::Provision(plan()));
        assert_eq!(rep.alerts.len(), 1, "{rep:?}");
        assert_eq!((rep.alerts[0].kind, rep.alerts[0].severity), (EventKind::CareProvisioned, Severity::Info));
        assert!(node.provisioned());
        let after = long_stay_after(&mut node);
        assert!((300.0..301.0).contains(&after), "the plan's 5 min wins over the defaults' 10: {after} s");
        // The same stay on the defaults: 10 min.
        let mut defaults = CareNode::default();
        defaults.handle(CareReq::Episodes);
        let on_defaults = long_stay_after(&mut defaults);
        assert!((600.0..601.0).contains(&on_defaults), "{on_defaults} s");
        // Provisioned before anything else: neither notice, ever.
        let mut at_start = CareNode::default();
        assert!(at_start.handle(CareReq::Provision(plan())).alerts.is_empty(), "a node provisioned at start emits neither");
        for req in one_of_each(EpisodeKeyMsg { boot: at_start.boot().counter, nonce: at_start.boot().nonce, id: 1 }) {
            assert!(notices(&at_start.handle(req)).is_empty());
        }
        assert!(at_start.handle(CareReq::Provision(plan())).alerts.is_empty(), "nor on a later Provision");
    }

    /// Ruling 1, test (3): a care plan the rules cannot run is refused with
    /// why; the node keeps the plan it had (the defaults, or the commissioned
    /// plan) and its alerts still fire; staff are told which plan it kept.
    #[test]
    fn a_refused_provision_keeps_the_plan_it_had_and_the_alerts_still_fire() {
        use vigil_core::care::Severity;
        let bad = CarePlanMsg { dispatch: DispatchPolicyValue { escalate_after_s: 0.0, ..plan().dispatch }, ..plan() };
        // On the defaults: refused, the defaults kept, a fall still an Alarm.
        let mut node = CareNode::default();
        let boot = node.boot();
        let told = notices(&node.handle(CareReq::Provision(bad.clone())));
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].0, EventKind::CareNotProvisioned);
        assert!(told[0].1.starts_with("care plan refused: ") && told[0].1.contains("escalate_after_s"), "{}", told[0].1);
        assert!(told[0].1.contains("; keeping the product defaults"), "{}", told[0].1);
        assert!(!node.provisioned() && node.boot() == boot, "the defaults kept, no new boot");
        observe(&mut node, 0.0, 3.0, PersonState::Standing);
        let fell: Vec<_> = (0..30u32)
            .flat_map(|k| {
                let t = 3.0 + k as f32 * 0.1;
                let obs = ObservationMsg { t: MonoS::from_f32(t), clock_s: 7200.0 + t, state: PersonState::LyingOnFloor, aid_distance_m: Some(0.4), aid_distance_bound_m: None, resident_pos: None };
                node.handle(CareReq::Observe(obs)).alerts
            })
            .map(|a| (a.kind, a.severity))
            .collect();
        assert!(fell.contains(&(EventKind::Fall, Severity::Alarm)), "{fell:?}");
        // On a commissioned plan: refused, the plan kept (its 5-min bathroom check fires).
        let mut node = CareNode::default();
        node.handle(CareReq::Provision(plan()));
        let boot = node.boot();
        let told = notices(&node.handle(CareReq::Provision(bad)));
        assert!(told.len() == 1 && told[0].1.contains("; keeping the care plan the room node was provisioned with"), "{told:?}");
        assert!(node.provisioned() && node.boot() == boot);
        let mut long = None;
        for k in 0..(6.0 * 60.0 * 10.0) as u32 {
            let t = k as f32 * 0.1;
            let obs = ObservationMsg { t: MonoS::from_f32(t), clock_s: 7200.0 + t, state: PersonState::InBathroom, aid_distance_m: None, aid_distance_bound_m: None, resident_pos: None };
            if node.handle(CareReq::Observe(obs)).alerts.iter().any(|a| a.kind == EventKind::LongBathroomStay) {
                long = long.or(Some(t));
            }
        }
        assert!(long.is_some_and(|t| (300.0..301.0).contains(&t)), "the kept plan's 5 min: {long:?}");
        // A good plan after the refusal: staff are told it is provisioned.
        let rep = node.handle(CareReq::Provision(plan()));
        assert_eq!(notices(&rep).iter().map(|n| n.0).collect::<Vec<_>>(), [EventKind::CareProvisioned]);
    }

    #[test]
    fn an_unacknowledged_call_escalates_at_the_commissioned_time() {
        let mut node = CareNode::default();
        node.handle(CareReq::Provision(plan_escalating_after(30.0)));
        observe(&mut node, 0.0, 2.0, PersonState::Standing);
        // In the bathroom past the plan's 5 min: the long stay calls staff (the home listed it).
        let mut called = None;
        let mut escalated = None;
        for k in 0..((5.0 * 60.0 + 60.0) * 10.0) as u32 {
            let t = 2.0 + k as f32 * 0.1;
            let obs = ObservationMsg { t: MonoS::from_f32(t), clock_s: 7200.0 + t, state: PersonState::InBathroom, aid_distance_m: None, aid_distance_bound_m: None, resident_pos: None };
            for e in node.handle(CareReq::Observe(obs)).changed_episodes {
                called = called.or(e.call);
                escalated = escalated.or(e.escalated_t);
            }
        }
        let call = called.expect("the long stay called staff");
        assert_eq!((call.kind, call.assignment), (EventKind::LongBathroomStay, Assignment::NotifyAll));
        let escalated = escalated.expect("unacknowledged for 30 s");
        assert!((escalated - call.t - 30.0).abs() < 0.11, "escalated at {escalated} s, called at {} s", call.t);
    }

    #[test]
    fn the_boot_counter_persists_across_restarts_and_every_start_from_power_on_is_a_boot() {
        let path = state_dir().join(BootStore::FILE_NAME);
        let mut node = CareNode::new(BootStore::File(path.clone())).unwrap();
        let first = node.boot();
        assert_eq!(first.counter, 1, "factory-new");
        node.handle(CareReq::Provision(plan()));
        assert_eq!(node.boot().counter, 2);
        drop(node);
        let node = CareNode::new(BootStore::File(path.clone())).unwrap();
        assert_eq!(node.boot().counter, 3);
        assert_eq!(fs::read_to_string(&path).unwrap().trim(), "3");
        // The counter file lost (a replaced filesystem): the counter starts
        // again, the nonce does not repeat.
        fs::remove_file(&path).unwrap();
        let again = CareNode::new(BootStore::File(path.clone())).unwrap().boot();
        assert_eq!(again.counter, first.counter);
        assert_ne!(again.nonce, first.nonce, "the OS random source draws a new nonce every boot");
        let mut torn = BootStore::File(path.clone());
        fs::write(&path, "not a number").unwrap();
        assert!(torn.advance().is_err(), "an unreadable counter stops the node");
    }

    #[test]
    fn a_simulated_node_boots_reproducibly() {
        let boots = |seed| {
            let mut s = BootStore::simulated(seed);
            (0..3).map(|_| s.advance().unwrap()).collect::<Vec<_>>()
        };
        assert_eq!(boots(7), boots(7), "the same seed, the same boots");
        let b = boots(7);
        assert_eq!(b.iter().map(|b| b.counter).collect::<Vec<_>>(), [1, 2, 3]);
        assert!(b[0].nonce != b[1].nonce && b[1].nonce != b[2].nonce);
        assert_ne!(boots(8)[0].nonce, b[0].nonce);
    }

    #[test]
    fn a_node_restarted_mid_episode_answers_the_lost_episode_stale_never_the_new_one_with_the_same_id() {
        let path = state_dir().join(BootStore::FILE_NAME);
        let mut node = CareNode::new(BootStore::File(path.clone())).unwrap();
        node.handle(CareReq::Provision(plan()));
        observe(&mut node, 0.0, 3.0, PersonState::Standing);
        let lost = observe(&mut node, 3.0, 12.0, PersonState::LyingOnFloor).expect("the fall opens an episode");
        let rep = node.handle(CareReq::Staff(staff(MonoS::new(15.0), lost, StaffActionKind::Arrive)));
        assert_eq!(rep.command, Some(CommandOutcome::Applied));

        // Power cycle mid-episode: the process starts again and is provisioned.
        drop(node);
        let mut node = CareNode::new(BootStore::File(path)).unwrap();
        node.handle(CareReq::Provision(plan()));
        observe(&mut node, 0.0, 3.0, PersonState::Standing);
        let new = observe(&mut node, 3.0, 12.0, PersonState::LyingOnFloor).expect("a new fall, a new episode");
        assert_eq!(new.id, lost.id, "the same id in its boot ...");
        assert!(new.boot > lost.boot && new.nonce != lost.nonce, "... a later boot: {new:?} after {lost:?}");

        // The carer's app still holds the lost episode: its commands are stale.
        let rep = node.handle(CareReq::Staff(staff(MonoS::new(20.0), lost, StaffActionKind::Resolve)));
        assert!(matches!(rep.command, Some(CommandOutcome::Stale { .. })), "{:?}", rep.command);
        let eps = node.handle(CareReq::Episodes).episodes;
        assert_eq!(eps.len(), 1);
        assert!(eps[0].refused.is_empty() && eps[0].applied_commands.is_empty() && eps[0].arrived_t.is_none());
        assert_eq!(eps[0].headlines.last().unwrap().kind, EventKind::Fall);
        // Its own key works.
        let rep = node.handle(CareReq::Staff(staff(MonoS::new(21.0), new, StaffActionKind::Arrive)));
        assert_eq!(rep.command, Some(CommandOutcome::Applied));
    }

    /// One scripted night starting `t0` seconds after the node's boot, on the
    /// product's defaults as it boots: every alert the care rules raise (kind,
    /// seconds after t0) and the episode's times after t0 (opened, escalated,
    /// acknowledged).
    fn night_from(t0: f64) -> (Vec<(EventKind, f64)>, Vec<Option<f64>>) {
        let mut node = CareNode::new(BootStore::simulated(7)).unwrap();
        let start = MonoS::new(t0);
        let mut alerts = Vec::new();
        let mut run = |node: &mut CareNode, from: f64, secs: f64, state: PersonState| {
            for k in 0..(secs * 10.0).round() as u32 {
                let rel = from + k as f64 * 0.1;
                let obs = ObservationMsg { t: start + rel, clock_s: (7200.0 + rel) as f32, state, aid_distance_m: Some(0.4), aid_distance_bound_m: None, resident_pos: None };
                alerts.extend(node.handle(CareReq::Observe(obs)).alerts.into_iter().map(|a| (a.kind, a.t - start)));
            }
        };
        run(&mut node, 0.0, 3.0, PersonState::Standing);
        run(&mut node, 3.0, 140.0, PersonState::LyingOnFloor);
        let key = node.handle(CareReq::Episodes).open_episode.expect("the fall is open");
        node.handle(CareReq::Staff(staff(start + 150.0, key, StaffActionKind::Acknowledge)));
        run(&mut node, 150.0, 5.0, PersonState::Standing);
        run(&mut node, 155.0, 21.0 * 60.0, PersonState::InBathroom);
        let e = &node.handle(CareReq::Episodes).episodes[0];
        let rel = |t: Option<MonoS>| t.map(|t| t - start);
        (alerts, vec![rel(Some(e.opened_t)), rel(e.escalated_t), rel(e.acknowledged_t)])
    }

    #[test]
    fn the_care_rules_decide_the_same_at_100_days_of_uptime_as_at_boot() {
        let (boot_alerts, boot_times) = night_from(0.0);
        let (late_alerts, late_times) = night_from(100.0 * 86_400.0);
        let kinds = |a: &[(EventKind, f64)]| a.iter().map(|x| x.0).collect::<Vec<_>>();
        assert_eq!(kinds(&late_alerts), kinds(&boot_alerts), "the same decisions");
        for ((_, a), (_, b)) in boot_alerts.iter().zip(&late_alerts) {
            assert!((a - b).abs() < 1e-3, "an alert at {a} s after boot is at {b} s after 100 days");
        }
        for (a, b) in boot_times.iter().zip(&late_times) {
            assert!(match (a, b) { (Some(a), Some(b)) => (a - b).abs() < 1e-3, (None, None) => true, _ => false }, "episode times {boot_times:?} at boot, {late_times:?} after 100 days");
        }
    }

    /// N-30 (#79's notice path): a robot its safety controller stops with no
    /// alarm open is a technical notice to staff (one Alert from the node,
    /// uplinked as its event), not an alarm about the resident (no episode).
    /// During an alarm, the stop is that episode's response, as every robot
    /// response is, and no notice.
    #[test]
    fn a_safety_stop_outside_an_episode_is_one_staff_notice_and_no_resident_alarm() {
        use crate::msg::EpisodeResponseMsg;
        use vigil_core::care::Severity;
        let stopped = |t: f32| CareReq::Response(EpisodeResponseMsg { t: MonoS::from_f32(t), kind: EventKind::RobotSafetyStop, source: "robot-3".into() });
        let mut node = CareNode::default();
        observe(&mut node, 0.0, 3.0, PersonState::LyingInBed);
        let rep = node.handle(stopped(4.0));
        assert_eq!(rep.alerts.len(), 1, "one notice: {:?}", rep.alerts);
        assert_eq!((rep.alerts[0].kind, rep.alerts[0].severity), (EventKind::RobotSafetyStop, Severity::Alert));
        assert_eq!(rep.open_episode, None, "no resident alarm");
        assert!(rep.changed_episodes.is_empty());
        let up = rep.uplinks("VRN-3");
        assert_eq!(up.len(), 1, "staff are told: {up:?}");
        assert!(node.handle(CareReq::Episodes).episodes.is_empty());

        // During a fall's episode the stop is recorded on it, with no notice.
        observe(&mut node, 4.0, 6.0, PersonState::Standing);
        let fall = observe(&mut node, 6.0, 15.0, PersonState::LyingOnFloor).expect("the fall opens an episode");
        let rep = node.handle(stopped(16.0));
        assert!(rep.alerts.is_empty(), "{:?}", rep.alerts);
        let eps = node.handle(CareReq::Episodes).episodes;
        assert_eq!(eps.len(), 1);
        assert_eq!((eps[0].id, eps[0].responses.last().map(|r| r.kind)), (fall.id, Some(EventKind::RobotSafetyStop)));
    }

    /// Every exit zone of the care plan reaches the door rule: provisioned
    /// over the bus with the entry door's zone and a patio door's, the node
    /// raises the same alerts for a resident leaving by either at night.
    #[test]
    fn every_exit_zone_of_the_care_plan_is_watched() {
        use crate::msg::fixtures::{dispatch, thresholds};
        use crate::msg::AlarmThresholdsValue;
        use vigil_core::care::Severity;
        let entry = vec![[8.0, 0.6], [8.5, 0.6], [8.5, 1.6], [8.0, 1.6]];
        let patio = vec![[0.0, 1.30], [0.0, 0.40], [0.5, 0.40], [0.5, 1.30]];
        // A wander risk, the door alert at the product's dwell (10 s), bathroom after 20 min.
        let t = AlarmThresholdsValue { long_bathroom_min: 20.0, wander_risk: true, apartment_door_alert: true, exit_dwell_s: None, ..thresholds() };
        let plan = CarePlanMsg::commissioned(&t, &dispatch(), false, vec![entry, patio]).unwrap();
        let leave_by = |at: [f32; 2]| {
            let mut node = CareNode::default();
            node.handle(CareReq::Provision(plan.clone()));
            let mut raised = Vec::new();
            // 12 s standing at the door, then out of view.
            for k in 0..140u32 {
                let t = k as f32 * 0.1;
                let (state, resident_pos) = if k < 120 { (PersonState::Standing, Some(at)) } else { (PersonState::OutOfView, None) };
                let obs = ObservationMsg { t: MonoS::from_f32(t), clock_s: 7200.0 + t, state, aid_distance_m: None, aid_distance_bound_m: None, resident_pos };
                let alerts = node.handle(CareReq::Observe(obs)).alerts;
                raised.extend(alerts.into_iter().filter(|a| a.kind != EventKind::StateChanged).map(|a| (a.kind, a.severity, a.message, a.t)));
            }
            raised
        };
        let by_patio = leave_by([0.25, 0.85]);
        assert_eq!(by_patio, leave_by([8.2, 1.1]), "the patio door raises what the entry door does");
        let kinds: Vec<_> = by_patio.iter().map(|a| (a.0, a.1)).collect();
        assert_eq!(kinds, [(EventKind::AtApartmentDoor, Severity::Alert), (EventKind::LeftApartment, Severity::Alarm)]);
    }
}
