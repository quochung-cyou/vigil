//! Scores each room node against what truly happened.
//!
//! The reference is the product's own care rules (vigil-care, provisioned
//! with the apartment's care plan exactly as its room node is) run on the
//! simulator's truth: the resident's true state and the true walking-aid
//! distance, at the room node's care rate. Its alerts are what a perfect
//! camera would make the room node raise, so a difference is a perception
//! error, not a rule. The reference is scoring only and never reaches the
//! product. A true state shorter than the rules' own debounce raises no
//! reference alert: it is not observable by design, by any detector.
//!
//! Each reference alert is detected if the room node raised the same kind
//! within the latency window; every node alert that matches none is a
//! false alert.

use vigil_care::{CareEngine, MonoS, Observation};
use vigil_contract::{CareEvent, DetectionScore, Zone};
use vigil_core::care::{EventKind, Severity};
use vigil_core::state::PersonState;
use vigil_nodes::msg::CarePlanMsg;

/// A node event may precede the true transition by this much (frame timing), seconds.
const EARLY_S: f32 = 1.0;
/// A dwell at the apartment door fires a fixed time after its onset, so it
/// inherits the node's onset timing: the camera loses a resident at a doorway
/// before the truth puts them through it. Such an alert may precede the
/// reference by this much, s [D]. (A long bathroom stay is scored by its true
/// stay instead: `on_time`.)
const ONSET_EARLY_S: f32 = 3.0;
/// A node event later than this after the true event is a miss, seconds [D].
pub const MAX_LATENCY_S: f32 = 20.0;

/// How early a node alert of `kind` may be and still match the reference.
fn early_s(kind: EventKind) -> f32 {
    match kind {
        EventKind::LongBathroomStay | EventKind::AtApartmentDoor => ONSET_EARLY_S,
        _ => EARLY_S,
    }
}

/// Whether node alert time `t` detects the reference `r`: no later than
/// `MAX_LATENCY_S` after it, and no earlier than its kind allows. A long
/// bathroom stay counts as on time when it is raised inside the true stay it
/// is about, however early (and is reported early beyond E-F's 5 s:
/// `early_by`), as Part E2's registered long-stay outcome counts it (docs/results/perception_part_e2_preregistration.md, E-F's bars: "the
/// deadline: the true entry + `long_bathroom_s`", and early "Reported only,
/// never a bar"; vigil-perception-lab `e2::long_stay_outcome`: the first
/// LongBathroomStay raised inside the stay [true entry, true exit]). Ledger
/// N-61. A reference without its stay (a reference from before the stay was
/// recorded) keeps the onset window.
/// E-F's reported-only measure, kept by the night scorer: a long bathroom
/// stay detected more than `e2::EF_EARLY_BEFORE_S` before the reference (its
/// deadline: the true entry + the stay time) is early by this much, s. It
/// counts as detected; the report and the scores say it was early (N-61).
fn early_by(kind: EventKind, reference_t: f32, detected_t: f32) -> Option<f32> {
    let lead = reference_t - detected_t;
    (kind == EventKind::LongBathroomStay && lead > vigil_perception_lab::e2::EF_EARLY_BEFORE_S).then_some(lead)
}

fn on_time(r: &RefAlert, t: f32) -> bool {
    if t > r.t + MAX_LATENCY_S {
        return false;
    }
    match (r.kind, r.stay) {
        (EventKind::LongBathroomStay, Some([entry, exit])) => t >= entry && t <= exit,
        _ => t >= r.t - early_s(r.kind),
    }
}

/// One of the apartment's exits as its installed devices cover it.
#[derive(Clone, Debug, PartialEq)]
pub struct ExitCoverage {
    /// The exit zone's id: its door's (vigil_perception::exit_zones).
    pub id: String,
    /// The exit zone, in the frame of the reference it scores: in the wing's
    /// run the site frame, the confirmed map's, which the reference's door
    /// rule ran on (`World::exits_seen`).
    pub zone: Vec<[f32; 2]>,
    /// An installed room node sees the zone (`World::exits_seen`).
    pub seen: bool,
}

/// What the apartment's installed devices can observe, for the alerts that
/// need more than the bedroom: each of its exits, seen or not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Coverage {
    pub exits: Vec<ExitCoverage>,
}

impl Coverage {
    /// From the World's exits and whether a node sees each (`World::exits_seen`).
    pub fn of(exits: Vec<(Zone, bool)>) -> Self {
        Coverage { exits: exits.into_iter().map(|(z, seen)| ExitCoverage { id: z.id, zone: z.polygon, seen }).collect() }
    }
}

/// Why no installed device can raise `kind` with this coverage, if none
/// can. A door alert (`AtApartmentDoor`, `LeftApartment`) is the exit's
/// whose zone holds where the resident was last seen (`at`): not
/// detectable when no installed room node sees that exit's zone, and the
/// reason names the exit. Every other alert is the bedroom node's. A door
/// alert at none of the exits is a reference that does not match the
/// apartment's coverage: refused loudly.
pub fn not_detectable(kind: EventKind, at: Option<[f32; 2]>, coverage: &Coverage) -> Option<String> {
    if !matches!(kind, EventKind::AtApartmentDoor | EventKind::LeftApartment) {
        return None;
    }
    let exit = at.and_then(|p| coverage.exits.iter().find(|e| vigil_care::door::inside(p, &e.zone))).unwrap_or_else(|| {
        let ids: Vec<&str> = coverage.exits.iter().map(|e| e.id.as_str()).collect();
        panic!("a reference {kind:?} with the resident last at {at:?} is at none of the apartment's exits {ids:?}")
    });
    (!exit.seen).then(|| {
        format!(
            "no installed room node sees the exit zone of {} (the bedroom node does not see the entry door's: \
             vigil-world camera_node coverage test); the door rule there needs a room node that sees it (N-01)",
            exit.id
        )
    })
}

/// An alert the product's rules raised on the truth.
#[derive(Clone, Copy, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct RefAlert {
    pub kind: EventKind,
    pub t: f32,
    /// Where the resident was last in the apartment when it was raised, in
    /// its plan's exit zones' frame (at a door alert, inside the zone of the
    /// exit it is about); None: not in it yet.
    pub at: Option<[f32; 2]>,
    /// For a LongBathroomStay: the true stay it is about, [true entry, true
    /// exit], the exit `f32::MAX` while the resident is still inside (the
    /// first tick out of the bathroom ends it, as e2::long_stay_outcome
    /// counts it). None for every other kind.
    #[serde(default)]
    pub stay: Option<[f32; 2]>,
}

/// The product's care rules on the truth, for one apartment (scoring only).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Reference {
    engine: CareEngine,
    /// The resident's last true position in the apartment, in its plan's
    /// exit zones' frame: the site frame in the wing's run (`WingSim`), the
    /// apartment's in the scoring-only replays.
    last_pos: Option<[f32; 2]>,
    /// When the resident's current true bathroom stay began (None: not in
    /// the bathroom).
    #[serde(default)]
    stay_since: Option<f32>,
    /// Every alert the rules raised on the truth.
    pub alerts: Vec<RefAlert>,
}

impl Reference {
    /// Provisioned with the room node's own care plan (`World::provisioned_plan`).
    pub fn new(plan: &CarePlanMsg) -> Self {
        Reference { engine: CareEngine::new(plan.config()), last_pos: None, stay_since: None, alerts: Vec::new() }
    }

    /// One care tick on the true state, the true aid distance and the
    /// resident's true position in the apartment (None: not in it).
    pub fn observe(&mut self, t: f32, clock_s: f32, state: PersonState, aid_distance_m: f32, pos: Option<[f32; 2]>) {
        // The engine's clock is the simulated time (f32 here, exact in MonoS and back).
        let obs = Observation { t: MonoS::from_f32(t), clock_s, state, aid_distance_m: Some(aid_distance_m), aid_distance_bound_m: None };
        if pos.is_some() {
            self.last_pos = pos;
        }
        match (state == PersonState::InBathroom, self.stay_since) {
            (true, None) => self.stay_since = Some(t),
            (false, Some(_)) => {
                // The first tick out ends the stay, for every long-stay reference raised in it.
                self.stay_since = None;
                for stay in self.alerts.iter_mut().filter_map(|a| a.stay.as_mut()) {
                    if stay[1] == f32::MAX {
                        stay[1] = t;
                    }
                }
            }
            _ => {}
        }
        for a in self.engine.observe_at(&obs, pos) {
            if a.severity != Severity::Info && a.kind != EventKind::StateChanged {
                let stay = (a.kind == EventKind::LongBathroomStay).then(|| [self.stay_since.unwrap_or(t), f32::MAX]);
                self.alerts.push(RefAlert { kind: a.kind, t: a.t.secs() as f32, at: self.last_pos, stay });
            }
        }
    }
}

/// Score the node's events (`source` = the node id) against the reference
/// alerts, with what the apartment's devices cover. Returns the per-event
/// scores and the number of unmatched node alerts. A reference alert no
/// installed device can raise is scored as not detectable, with the reason.
pub fn score(
    truth: &[RefAlert],
    events: &[&CareEvent],
    node: &str,
    coverage: &Coverage,
) -> (Vec<DetectionScore>, u32) {
    let node_alerts: Vec<&&CareEvent> = events
        .iter()
        .filter(|e| e.source == node && e.severity != Severity::Info && e.kind != EventKind::StateChanged)
        .collect();
    let mut used = vec![false; node_alerts.len()];
    let mut scores = Vec::new();
    for r in truth {
        let &RefAlert { kind, t, at, .. } = r;
        let hit = node_alerts
            .iter()
            .enumerate()
            .find(|(i, e)| !used[*i] && e.kind == kind && on_time(r, e.t))
            .map(|(i, e)| (i, e.t));
        if let Some((i, _)) = hit {
            used[i] = true;
        }
        let detected_t = hit.map(|(_, d)| d);
        scores.push(DetectionScore {
            kind,
            true_t: t,
            detected_t,
            // Signed: a node alert slightly before the reference (frame or onset timing) is negative.
            time_to_detect_s: detected_t.map(|d| d - t),
            not_detectable: detected_t.is_none().then(|| not_detectable(kind, at, coverage)).flatten(),
            early_by_s: detected_t.and_then(|d| early_by(kind, t, d)),
        });
    }
    let false_alerts = used.iter().filter(|u| !**u).count() as u32;
    (scores, false_alerts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{tonight, NightPlan};

    /// 02:00, inside the rules' night window.
    const NIGHT_CLOCK_S: f32 = 7200.0;

    fn ev(t: f32, kind: EventKind, sev: Severity, source: &str) -> CareEvent {
        CareEvent { t, kind, severity: sev, resident_id: "r".into(), source: source.into(), message: String::new(), state: None }
    }

    /// Reference alerts `(kind, t)` with no position (not door alerts).
    fn truths(v: &[(EventKind, f32)]) -> Vec<RefAlert> {
        v.iter().map(|&(kind, t)| RefAlert { kind, t, at: None, stay: None }).collect()
    }

    /// The reference on a piecewise-constant truth `(t, state, aid distance)` at 10 Hz.
    fn reference_on(plan: &NightPlan, truth: &[(f32, PersonState, f32)], until: f32) -> Vec<(EventKind, f32)> {
        // The plan's care rules without the door (these nights stay in the bedroom).
        let mut r = Reference::new(&plan.care_plan(Vec::new()));
        let mut k = 0;
        for i in 0..=(until * 10.0).round() as usize {
            let t = i as f32 * 0.1;
            while k + 1 < truth.len() && truth[k + 1].0 <= t + 1e-4 {
                k += 1;
            }
            r.observe(t, NIGHT_CLOCK_S + t, truth[k].1, truth[k].2, None);
        }
        r.alerts.iter().map(|a| (a.kind, a.t)).collect()
    }

    #[test]
    fn a_fall_night_has_every_occurrence() {
        use PersonState as S;
        let plan = tonight().remove(0);
        let far = 2.4;
        let truth = vec![
            (0.0, S::LyingInBed, far),
            (64.0, S::SittingInBed, far),
            (67.0, S::SittingOnBedEdge, far),
            (73.0, S::SittingOnBedEdge, 0.3),
            (75.0, S::Standing, 0.3),
            (78.0, S::WalkingWithAid, 1.5),
            (90.0, S::InBathroom, 3.0),
            (130.0, S::WalkingWithAid, 2.0),
            (135.0, S::LyingOnFloor, 1.6),
            (180.0, S::SittingOnFloor, 1.6),
            (186.0, S::Standing, 1.6),
            (189.0, S::WalkingWithAid, 1.0),
            (199.0, S::SittingOnBedEdge, 0.3),
            (203.0, S::LyingInBed, 0.3),
        ];
        let kinds: Vec<EventKind> = reference_on(&plan, &truth, 210.0).into_iter().map(|e| e.0).collect();
        use EventKind as K;
        // Back on the bed edge after the walk is getting into bed, not up: no alert (A-17).
        assert_eq!(kinds, vec![K::SittingOnBedEdge, K::AidOutOfReach, K::BedExit, K::Fall]);
    }

    #[test]
    fn a_state_shorter_than_the_debounce_is_not_an_event() {
        use PersonState as S;
        let plan = tonight().remove(1);
        let truth = vec![(0.0, S::LyingInBed, 0.3), (10.0, S::SittingOnBedEdge, 0.3), (10.1, S::Standing, 0.3)];
        let kinds: Vec<EventKind> = reference_on(&plan, &truth, 15.0).into_iter().map(|e| e.0).collect();
        assert_eq!(kinds, vec![EventKind::BedExit]);
    }

    #[test]
    fn a_long_bathroom_stay_is_due_at_the_threshold() {
        use PersonState as S;
        let plan = tonight().into_iter().find(|p| p.profile.number == 4).unwrap();
        let truth = vec![(0.0, S::LyingInBed, 0.3), (120.0, S::InBathroom, 3.0), (900.0, S::Walking, 2.0)];
        let alerts = reference_on(&plan, &truth, 905.0);
        let due = 120.0 + plan.long_bathroom_s();
        assert!(
            alerts.iter().any(|&(k, t)| k == EventKind::LongBathroomStay && (t - due).abs() < 1.0),
            "{alerts:?}"
        );
    }

    #[test]
    fn scores_detections_misses_late_alerts_and_false_alerts() {
        let truth = truths(&[(EventKind::Fall, 100.0), (EventKind::BedExit, 50.0), (EventKind::SittingOnBedEdge, 10.0)]);
        let a = ev(100.6, EventKind::Fall, Severity::Alarm, "node");
        let b = ev(20.0, EventKind::SittingOnBedEdge, Severity::Alert, "node");
        let c = ev(101.0, EventKind::RobotArrived, Severity::Info, "robot");
        let late = ev(50.0 + MAX_LATENCY_S + 5.0, EventKind::BedExit, Severity::Alert, "node");
        let events = vec![&a, &b, &c, &late];
        let (s, false_alerts) = score(&truth, &events, "node", &Coverage::default());
        assert_eq!(s[0].detected_t, Some(100.6));
        assert!((s[0].time_to_detect_s.unwrap() - 0.6).abs() < 1e-4);
        assert_eq!(s[1].detected_t, None, "too late to count");
        assert_eq!(s[1].not_detectable, None, "a bed exit is the bedroom node's: a miss");
        assert_eq!(s[2].detected_t, Some(20.0));
        assert_eq!(false_alerts, 1);
    }

    #[test]
    fn a_duration_alert_inherits_its_onset_timing_and_the_door_rule_needs_a_node_that_sees_the_door() {
        // The node saw the bathroom entry 1.1 s early, so it raised the stay 1.2 s early: the same stay.
        let truth = vec![
            RefAlert { kind: EventKind::LongBathroomStay, t: 721.8, at: None, stay: Some([121.1, 900.0]) },
            RefAlert { kind: EventKind::LeftApartment, t: 326.6, at: Some(AT_ENTRY), stay: None },
        ];
        let stay = ev(720.6, EventKind::LongBathroomStay, Severity::Alert, "node");
        let (s, false_alerts) = score(&truth, &[&stay], "node", &entry_only(false));
        assert_eq!((s[0].detected_t, false_alerts), (Some(720.6), 0));
        // An early transition is still held to frame timing.
        let early_fall = ev(98.0, EventKind::Fall, Severity::Alarm, "node");
        let (f, _) = score(&truths(&[(EventKind::Fall, 100.0)]), &[&early_fall], "node", &entry_only(false));
        assert_eq!(f[0].detected_t, None);
        // No node sees the exit zone: leaving is not detectable, and says why.
        assert!(s[1].detected_t.is_none());
        assert!(s[1].not_detectable.as_deref().is_some_and(|r| r.contains("N-01")), "{:?}", s[1].not_detectable);
        // With a node that does, it is an ordinary miss.
        let (c, _) = score(&truth, &[&stay], "node", &entry_only(true));
        assert_eq!(c[1].not_detectable, None);
    }

    /// N-61: a long-stay alert raised inside the true stay it is about counts
    /// as on time however early, as Part E2's registered long-stay outcome
    /// counts it; raised outside the stay, or more than MAX_LATENCY_S after
    /// the reference, it does not. Apartment 4 of the showcase night at
    /// acd05665: the reference at 733.9 s, the room node's alert 7.9 s
    /// before it, at 726.0 s, while the resident was in the bathroom.
    #[test]
    fn a_long_stay_alert_inside_the_true_stay_is_on_time_however_early() {
        let reference = |stay| vec![RefAlert { kind: EventKind::LongBathroomStay, t: 733.9, at: None, stay }];
        let stay = ev(726.0, EventKind::LongBathroomStay, Severity::Alert, "node");
        let (s, false_alerts) = score(&reference(Some([133.9, 760.0])), &[&stay], "node", &Coverage::default());
        assert_eq!((s[0].detected_t, false_alerts), (Some(726.0), 0), "7.9 s early, inside the stay");
        assert!((s[0].time_to_detect_s.unwrap() + 7.9).abs() < 1e-3, "signed: early is negative");
        // Detected, and reported early with its lead, as E-F reports it (more than 5 s).
        assert!(s[0].early_by_s.is_some_and(|lead| (lead - 7.9).abs() < 1e-3), "{:?}", s[0].early_by_s);
        // The published night's apartment 4: 0.8 s before the reference, on time and not early.
        let near = vec![RefAlert { kind: EventKind::LongBathroomStay, t: 721.8, at: None, stay: Some([121.1, 900.0]) }];
        let on_time = ev(721.0, EventKind::LongBathroomStay, Severity::Alert, "node");
        let (s, _) = score(&near, &[&on_time], "node", &Coverage::default());
        assert_eq!((s[0].detected_t, s[0].early_by_s), (Some(721.0), None));
        // A reference without its stay keeps the onset window: then a miss and a false alert.
        let (s, false_alerts) = score(&reference(None), &[&stay], "node", &Coverage::default());
        assert_eq!((s[0].detected_t, false_alerts), (None, 1));
        // Before the true entry, or after the true exit (even within MAX_LATENCY_S): not this stay's.
        for t in [130.0, 745.0] {
            let other = ev(t, EventKind::LongBathroomStay, Severity::Alert, "node");
            let (s, false_alerts) = score(&reference(Some([133.9, 740.0])), &[&other], "node", &Coverage::default());
            assert_eq!((s[0].detected_t, false_alerts), (None, 1), "raised at {t} s");
        }
        // Inside a long stay but more than MAX_LATENCY_S after the reference: late, a miss.
        let late = ev(733.9 + MAX_LATENCY_S + 1.0, EventKind::LongBathroomStay, Severity::Alert, "node");
        let (s, _) = score(&reference(Some([133.9, 2000.0])), &[&late], "node", &Coverage::default());
        assert_eq!(s[0].detected_t, None);
        // The door dwell keeps its onset window.
        let door = vec![RefAlert { kind: EventKind::AtApartmentDoor, t: 500.0, at: Some(AT_ENTRY), stay: None }];
        let early_door = ev(500.0 - ONSET_EARLY_S - 1.0, EventKind::AtApartmentDoor, Severity::Alert, "node");
        let (s, _) = score(&door, &[&early_door], "node", &entry_only(true));
        assert_eq!(s[0].detected_t, None);
    }

    /// The reference records the true stay a long-stay alert is about: from
    /// the first tick in the bathroom to the first tick out.
    #[test]
    fn the_reference_records_the_true_stay_of_a_long_stay_alert() {
        use PersonState as S;
        let plan = tonight().remove(0);
        let mut r = Reference::new(&plan.care_plan(Vec::new()));
        for i in 0..=30_000 {
            let t = i as f32 * 0.1;
            let state = if (100.0..2_000.0).contains(&t) { S::InBathroom } else { S::LyingInBed };
            r.observe(t, NIGHT_CLOCK_S + t, state, 0.3, None);
        }
        let stays: Vec<_> = r.alerts.iter().filter(|a| a.kind == EventKind::LongBathroomStay).collect();
        assert_eq!(stays.len(), 1, "{:?}", r.alerts);
        let [entry, exit] = stays[0].stay.expect("a long stay records its stay");
        assert!((entry - 100.0).abs() < 0.05 && (exit - 2_000.0).abs() < 0.05, "{:?}", stays[0].stay);
        assert!(stays[0].t > entry && stays[0].t < exit);
        assert!(r.alerts.iter().filter(|a| a.kind != EventKind::LongBathroomStay).all(|a| a.stay.is_none()));
    }

    /// Inside the entry door's exit zone, and inside a patio door's.
    const AT_ENTRY: [f32; 2] = [8.2, 1.1];
    const AT_PATIO: [f32; 2] = [0.25, 0.85];

    fn exit(id: &str, zone: Vec<[f32; 2]>, seen: bool) -> ExitCoverage {
        ExitCoverage { id: id.into(), zone, seen }
    }

    fn entry_zone() -> Vec<[f32; 2]> {
        vec![[8.5, 0.6], [8.5, 1.6], [8.0, 1.6], [8.0, 0.6]]
    }

    fn entry_only(seen: bool) -> Coverage {
        Coverage { exits: vec![exit("door-entry", entry_zone(), seen)] }
    }

    /// Two exits, the entry door's unseen and a patio door's seen (the
    /// bedroom node with C1): a leave through each is scored by its own
    /// exit. Through the unseen entry door it is not detectable and the
    /// reason names that door, never a miss; through the seen patio door an
    /// unraised alert is a miss and a raised one is detected.
    #[test]
    fn a_door_alert_is_scored_by_the_exit_it_happened_at() {
        let coverage = Coverage {
            exits: vec![
                exit("door-entry", entry_zone(), false),
                exit("door-patio", vec![[0.0, 1.30], [0.0, 0.40], [0.5, 0.40], [0.5, 1.30]], true),
            ],
        };
        let left = |t: f32, at| RefAlert { kind: EventKind::LeftApartment, t, at: Some(at), stay: None };
        let at_door = RefAlert { kind: EventKind::AtApartmentDoor, t: 500.0, at: Some(AT_ENTRY), stay: None };
        let truth = vec![left(100.0, AT_PATIO), left(300.0, AT_ENTRY), at_door];
        let (s, _) = score(&truth, &[], "node", &coverage);
        assert_eq!(s[0].not_detectable, None, "the patio door is seen: an unraised leave there is a miss");
        for d in &s[1..] {
            let why = d.not_detectable.as_deref().unwrap_or_else(|| panic!("{:?} at the unseen entry door scored as a miss", d.kind));
            assert!(why.contains("door-entry") && !why.contains("door-patio"), "{why}");
        }
        let raised = ev(101.0, EventKind::LeftApartment, Severity::Alarm, "node");
        let (s, false_alerts) = score(&truth, &[&raised], "node", &coverage);
        assert_eq!((s[0].detected_t, false_alerts), (Some(101.0), 0));
        assert!(s[1].not_detectable.is_some());
        // The reference records where the resident was: the zone of the exit they left by.
        // A wander risk, both exits' zones, no walking aid: the demo home's plan otherwise.
        let home = vigil_world::demo_home::home();
        let t = vigil_contract::AlarmThresholdsValue { wander_risk: true, ..home.thresholds("resident-1").unwrap().clone() };
        let plan = CarePlanMsg::commissioned(&t, &home.dispatch_policy, false, coverage.exits.iter().map(|e| e.zone.clone()).collect()).unwrap();
        let mut r = Reference::new(&plan);
        for i in 0..140 {
            let t = i as f32 * 0.1;
            let (state, pos) = if i < 120 { (PersonState::Standing, Some(AT_PATIO)) } else { (PersonState::OutOfView, None) };
            r.observe(t, NIGHT_CLOCK_S + t, state, 2.0, pos);
        }
        let kinds: Vec<(EventKind, Option<[f32; 2]>)> = r.alerts.iter().map(|a| (a.kind, a.at)).collect();
        assert_eq!(kinds, [(EventKind::AtApartmentDoor, Some(AT_PATIO)), (EventKind::LeftApartment, Some(AT_PATIO))]);
        assert_eq!(not_detectable(EventKind::LeftApartment, r.alerts[1].at, &coverage), None);
    }

    /// A reference door alert outside every exit zone means the reference
    /// and the coverage are not the same apartment's: refused loudly.
    #[test]
    #[should_panic(expected = "none of the apartment's exits")]
    fn a_door_alert_at_no_exit_is_refused() {
        not_detectable(EventKind::LeftApartment, Some([4.0, 2.0]), &entry_only(false));
    }
}
