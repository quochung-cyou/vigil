//! Stateful engine: debounces observations and applies the rules.
//!
//! A fall stays latched until the camera sees the person off the floor
//! again (`rules::seen_off_floor`). Losing sight of a fallen person (out of
//! view, or placed in the bathroom by where she was last seen) and then
//! seeing her on the floor again is the same fall: it re-confirms the state
//! (the StateChanged info event) but never raises a second alarm. A fall
//! after she was seen up is a new incident and raises a new alarm. There is
//! no time constant.
//!
//! A bathroom visit lasts from the state InBathroom until the resident is
//! seen outside the bathroom: OutOfView after it (the room node lost sight
//! of the resident without seeing them come out) continues the visit, so the
//! long-stay alarm comes when it would have come had the room node kept
//! InBathroom, and says the resident has not been seen since.

use crate::config::CareConfig;
use crate::door::DoorWatch;
use crate::rules::{alerts_for, seen_off_floor, Transition};
use vigil_core::care::{EventKind, Severity};
use vigil_core::state::PersonState;
use vigil_core::time::MonoS;

/// One perception output for one resident.
#[derive(Clone, Copy, Debug)]
pub struct Observation {
    /// On the node's monotonic clock.
    pub t: MonoS,
    /// Wall-clock seconds after midnight.
    pub clock_s: f32,
    pub state: PersonState,
    /// Distance from the walking aid to the bed, if the aid is seen.
    pub aid_distance_m: Option<f32>,
    /// The distance's error bound, m (the perceived walker position's), if known.
    pub aid_distance_bound_m: Option<f32>,
}

/// The robot's depth-camera check of a fall the rules raised (vigil-robot
/// `DepthCheck`, sent on by the robot node).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RobotDepthObservation {
    pub t: MonoS,
    /// On the floor, upright, or `None`: no one at the reported position.
    pub on_floor: Option<bool>,
    /// Top of the person above the floor, m (for upright: at least this).
    pub top_m: f32,
    pub range_m: f32,
    pub frames: u32,
    /// A carer was with the resident: then only "on the floor" is a verdict,
    /// anything else is not decisive (vigil-robot `DepthCheck::decisive`).
    pub staff_present: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Alert {
    pub t: MonoS,
    pub kind: EventKind,
    pub severity: Severity,
    pub message: String,
    pub state: Option<PersonState>,
}

/// The care rules' running timers (`CareEngine::open_timers`).
#[cfg(feature = "sim-checkpoint")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenTimers {
    /// A state change waits out the debounce.
    pub debounce_candidate: bool,
    /// The resident is in the bathroom and the long-stay alert is still ahead.
    pub bathroom_timer: bool,
    /// A fall alarm is open until the person is seen off the floor.
    pub fall_latch: bool,
    /// The resident is at the apartment door and the dwell is running.
    pub door_dwell: bool,
}

#[cfg_attr(feature = "sim-checkpoint", derive(Clone, serde::Serialize, serde::Deserialize))]
pub struct CareEngine {
    cfg: CareConfig,
    confirmed: Option<PersonState>,
    candidate: Option<(PersonState, MonoS)>,
    bathroom_since: Option<MonoS>,
    long_bathroom_raised: bool,
    /// A fall alarm was raised and the person has not been seen off the floor since.
    fall_latched: bool,
    /// The apartment's doors out at night, when the care plan has its exit zones.
    door: Option<DoorWatch>,
}

impl CareEngine {
    pub fn new(cfg: CareConfig) -> Self {
        CareEngine {
            door: cfg.door.clone().map(DoorWatch::new),
            cfg,
            confirmed: None,
            candidate: None,
            bathroom_since: None,
            long_bathroom_raised: false,
            fall_latched: false,
        }
    }

    pub fn confirmed_state(&self) -> Option<PersonState> {
        self.confirmed
    }

    /// The resident's settings the rules run with.
    pub fn config(&self) -> &CareConfig {
        &self.cfg
    }

    /// A fall alarm is open: raised, and the person not seen off the floor since.
    pub fn fall_latched(&self) -> bool {
        self.fall_latched
    }

    /// Which of the rules' timers are running (the simulator's checkpoint
    /// test checks a snapshot point holds the state it is there for).
    #[cfg(feature = "sim-checkpoint")]
    pub fn open_timers(&self) -> OpenTimers {
        OpenTimers {
            debounce_candidate: self.candidate.is_some(),
            bathroom_timer: self.bathroom_since.is_some() && !self.long_bathroom_raised,
            fall_latch: self.fall_latched,
            door_dwell: self.door.as_ref().is_some_and(|d| d.dwell_running()),
        }
    }

    /// One observation without a position (the door rule never arms).
    pub fn observe(&mut self, o: &Observation) -> Vec<Alert> {
        self.observe_at(o, None)
    }

    /// One observation with the resident's perceived position now (None: not
    /// seen), which the door rule needs.
    pub fn observe_at(&mut self, o: &Observation, resident_pos: Option<[f32; 2]>) -> Vec<Alert> {
        let mut out = self.observe_state(o);
        let night = self.cfg.is_night(o.clock_s);
        if let Some(door) = self.door.as_mut() {
            out.extend(door.observe(o.t, night, resident_pos, self.confirmed));
        }
        out
    }

    fn observe_state(&mut self, o: &Observation) -> Vec<Alert> {
        let mut out = Vec::new();
        if Some(o.state) == self.confirmed {
            self.candidate = None;
        } else {
            match self.candidate {
                Some((s, since)) if s == o.state => {
                    if o.t - since >= self.cfg.debounce_s as f64 {
                        out.extend(self.confirm(o));
                    }
                }
                _ => self.candidate = Some((o.state, o.t)),
            }
        }
        if let Some(since) = self.bathroom_since {
            if !self.long_bathroom_raised && o.t - since > self.cfg.long_bathroom_s as f64 {
                self.long_bathroom_raised = true;
                let min = (o.t - since) / 60.0;
                out.push(Alert {
                    t: o.t,
                    kind: EventKind::LongBathroomStay,
                    severity: Severity::Alert,
                    message: if self.confirmed == Some(PersonState::OutOfView) {
                        format!("Not seen since going into the bathroom {min:.0} min ago")
                    } else {
                        format!("In the bathroom for {min:.0} min")
                    },
                    state: self.confirmed,
                });
            }
        }
        out
    }

    /// The robot's second opinion on the open fall. It adds what the robot
    /// saw to the episode and never closes the alarm: a fall alarm ends only
    /// when the room node sees the person off the floor (or staff resolve it),
    /// so a robot that sees someone upright, or no one, only says so. Ignored
    /// when no fall is open.
    pub fn observe_robot_depth(&mut self, o: &RobotDepthObservation) -> Vec<Alert> {
        if !self.fall_latched {
            return Vec::new();
        }
        let message = match (o.on_floor, o.staff_present) {
            (Some(true), _) => format!(
                "Robot's depth camera: person on the floor, {:.2} m high, seen from {:.1} m ({} frames)",
                o.top_m, o.range_m, o.frames
            ),
            // A carer beside the person joins the person's points [D].
            (_, true) => "Robot's depth camera: staff with the resident: depth check not decisive; the fall alarm stays with staff".into(),
            (Some(false), false) => format!(
                "Robot's depth camera: person upright (at least {:.2} m high) at {:.1} m; the fall alarm stays open for staff",
                o.top_m, o.range_m
            ),
            (None, false) => format!(
                "Robot's depth camera: no one at the reported position ({} frames); the fall alarm stays open for staff",
                o.frames
            ),
        };
        vec![Alert {
            t: o.t,
            kind: EventKind::RobotDepthCheck,
            severity: Severity::Alert,
            message,
            // Depth alone does not tell lying from sitting on the floor.
            state: None,
        }]
    }

    fn confirm(&mut self, o: &Observation) -> Vec<Alert> {
        let tr = Transition {
            from: self.confirmed,
            to: o.state,
            night: self.cfg.is_night(o.clock_s),
            aid_distance_m: o.aid_distance_m,
            aid_distance_bound_m: o.aid_distance_bound_m,
        };
        self.confirmed = Some(o.state);
        self.candidate = None;
        match o.state {
            // A visit starts once; back to InBathroom from OutOfView is the same visit.
            PersonState::InBathroom if self.bathroom_since.is_none() => {
                self.bathroom_since = Some(o.t);
                self.long_bathroom_raised = false;
            }
            PersonState::InBathroom => {}
            // Not seen since the bathroom: the visit goes on.
            PersonState::OutOfView if self.bathroom_since.is_some() => {}
            _ => self.bathroom_since = None,
        }
        if seen_off_floor(o.state) {
            self.fall_latched = false;
        }
        let mut alerts = alerts_for(&self.cfg, &tr);
        if alerts.iter().any(|a| a.0 == EventKind::Fall) {
            if self.fall_latched {
                // The same fall, seen again after the person was lost from view.
                alerts.retain(|a| a.0 != EventKind::Fall);
            } else {
                self.fall_latched = true;
            }
        }
        alerts
            .into_iter()
            .map(|(kind, severity, message)| Alert {
                t: o.t,
                kind,
                severity,
                message,
                state: Some(o.state),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obs(t: f32, s: PersonState) -> Observation {
        Observation {
            t: MonoS::from_f32(t),
            clock_s: 2.0 * 3600.0 + t,
            state: s,
            aid_distance_m: Some(1.6),
            aid_distance_bound_m: None,
        }
    }

    #[test]
    fn single_frame_glitch_is_ignored() {
        let mut e = CareEngine::new(CareConfig::product_defaults());
        let mut all = Vec::new();
        for i in 0..20 {
            let t = i as f32 * 0.1;
            let s = if i == 10 {
                PersonState::LyingOnFloor
            } else {
                PersonState::LyingInBed
            };
            all.extend(e.observe(&obs(t, s)));
        }
        assert!(
            all.iter().all(|a| a.kind != EventKind::Fall),
            "a 0.1 s glitch must not raise a fall"
        );
    }

    #[test]
    fn held_bed_edge_raises_alerts_once() {
        let mut e = CareEngine::new(CareConfig::product_defaults());
        let mut all = Vec::new();
        for i in 0..10 {
            all.extend(e.observe(&obs(i as f32 * 0.1, PersonState::LyingInBed)));
        }
        for i in 10..40 {
            all.extend(e.observe(&obs(i as f32 * 0.1, PersonState::SittingOnBedEdge)));
        }
        let edge = all
            .iter()
            .filter(|a| a.kind == EventKind::SittingOnBedEdge)
            .count();
        assert_eq!(edge, 1);
        assert!(all.iter().any(|a| a.kind == EventKind::AidOutOfReach));
    }

    fn long_stays(all: &[Alert]) -> Vec<(f64, String)> {
        all.iter().filter(|a| a.kind == EventKind::LongBathroomStay).map(|a| (a.t.secs(), a.message.clone())).collect()
    }

    #[test]
    fn losing_sight_in_the_bathroom_does_not_delay_the_long_stay_alarm() {
        use PersonState as S;
        let long = CareConfig::product_defaults().long_bathroom_s;
        // The resident goes into the bathroom and never comes out ...
        let alone = run(&[(S::Walking, 5.0), (S::InBathroom, long + 30.0)]);
        // ... and 60 s later the room node loses the bathroom (someone it did
        // not see come out walks about) and reports OutOfView.
        let doubted = run(&[(S::Walking, 5.0), (S::InBathroom, 60.0), (S::OutOfView, long - 30.0)]);
        let (a, d) = (long_stays(&alone), long_stays(&doubted));
        assert_eq!(a.len(), 1, "{a:?}");
        assert_eq!(d.len(), 1, "{d:?}");
        assert!((a[0].0 - d[0].0).abs() < 1e-3, "{a:?} {d:?}");
        assert!(d[0].1.starts_with("Not seen since going into the bathroom"), "{d:?}");
        assert!(a[0].1.starts_with("In the bathroom for"), "{a:?}");
        // Back to InBathroom from OutOfView is the same visit: one alarm, at the same time.
        let back = run(&[(S::Walking, 5.0), (S::InBathroom, 60.0), (S::OutOfView, 60.0), (S::InBathroom, long - 60.0)]);
        let b = long_stays(&back);
        assert_eq!(b.len(), 1, "{b:?}");
        assert!((a[0].0 - b[0].0).abs() < 1e-3, "{a:?} {b:?}");
    }

    #[test]
    fn the_bathroom_visit_ends_when_the_resident_is_seen_outside_it() {
        use PersonState as S;
        let long = CareConfig::product_defaults().long_bathroom_s;
        let seen = run(&[(S::InBathroom, 60.0), (S::OutOfView, 60.0), (S::Walking, long)]);
        assert!(long_stays(&seen).is_empty());
        // OutOfView without a bathroom visit before it starts no timer.
        assert!(long_stays(&run(&[(S::Walking, 5.0), (S::OutOfView, long + 30.0)])).is_empty());
        // A new visit after being seen starts a new timer.
        let again = run(&[(S::InBathroom, 60.0), (S::Walking, 30.0), (S::InBathroom, long + 5.0)]);
        let a = long_stays(&again);
        assert_eq!(a.len(), 1, "{a:?}");
        assert!(a[0].0 > 90.0 + long as f64, "{a:?}");
    }

    /// Feed each (state, seconds) segment at 10 Hz; return every alert.
    fn run(segments: &[(PersonState, f32)]) -> Vec<Alert> {
        let mut e = CareEngine::new(CareConfig::product_defaults());
        let mut all = Vec::new();
        let mut t = 0.0f32;
        for &(s, dur) in segments {
            let end = t + dur;
            while t < end {
                all.extend(e.observe(&obs(t, s)));
                t += 0.1;
            }
        }
        all
    }

    fn falls(all: &[Alert]) -> usize {
        all.iter().filter(|a| a.kind == EventKind::Fall).count()
    }

    #[test]
    fn a_fall_seen_again_after_losing_sight_is_one_alarm() {
        use PersonState as S;
        // The night run: the robot's mask split the fallen resident, the tracker
        // lost her and placed her in the bathroom (last seen near its door), then
        // saw her on the floor again.
        for lost in [S::InBathroom, S::OutOfView, S::InCommonArea] {
            let all = run(&[
                (S::WalkingWithAid, 2.0),
                (S::LyingOnFloor, 3.0),
                (lost, 2.0),
                (S::LyingOnFloor, 3.0),
            ]);
            assert_eq!(falls(&all), 1, "lost as {lost:?}");
            // The re-confirmed floor state is still reported (the episode update).
            let floor_updates = all
                .iter()
                .filter(|a| a.kind == EventKind::StateChanged && a.state == Some(S::LyingOnFloor))
                .count();
            assert_eq!(floor_updates, 2, "lost as {lost:?}");
        }
    }

    #[test]
    fn a_fall_after_being_seen_up_is_a_new_alarm() {
        use PersonState as S;
        let all = run(&[
            (S::Standing, 2.0),
            (S::LyingOnFloor, 3.0),
            (S::Standing, 2.0),
            (S::LyingOnFloor, 3.0),
        ]);
        assert_eq!(falls(&all), 2);
        // Kneeling is still at floor level: it does not end the first fall.
        let all = run(&[
            (S::Standing, 2.0),
            (S::LyingOnFloor, 3.0),
            (S::Kneeling, 2.0),
            (S::LyingOnFloor, 3.0),
        ]);
        assert_eq!(falls(&all), 1);
    }

    #[test]
    fn a_fall_after_staff_put_her_back_to_bed_raises_again() {
        use PersonState as S;
        let all = run(&[
            (S::LyingInBed, 2.0),
            (S::SittingOnBedEdge, 2.0),
            (S::LyingOnFloor, 3.0),
            (S::LyingInBed, 5.0),
            (S::SittingOnBedEdge, 2.0),
            (S::LyingOnFloor, 3.0),
        ]);
        assert_eq!(falls(&all), 2);
    }

    #[test]
    fn escalation_from_a_bed_edge_alert_to_a_fall_still_goes_out() {
        use PersonState as S;
        let all = run(&[
            (S::LyingInBed, 2.0),
            (S::SittingOnBedEdge, 2.0),
            (S::LyingOnFloor, 3.0),
        ]);
        let kinds: Vec<_> = all
            .iter()
            .filter(|a| a.kind != EventKind::StateChanged)
            .map(|a| (a.kind, a.severity))
            .collect();
        assert!(kinds.contains(&(EventKind::SittingOnBedEdge, Severity::Alert)));
        assert!(kinds.contains(&(EventKind::Fall, Severity::Alarm)));
    }

    /// On any sequence: (a) between two fall alarms the person was confirmed off
    /// the floor in an observed posture; (b) the first confirmed floor state after
    /// each such posture (or the start) raises the alarm. So the latch only ever
    /// removes repeat alarms of the same fall: no first alarm is lost and none is added.
    #[test]
    fn the_latch_only_removes_repeats_of_the_same_fall() {
        use PersonState as S;
        let states = [
            S::LyingInBed,
            S::SittingOnBedEdge,
            S::Standing,
            S::WalkingWithAid,
            S::LyingOnFloor,
            S::SittingOnFloor,
            S::Kneeling,
            S::InBathroom,
            S::OutOfView,
        ];
        let mut seed: u64 = 0x5eed_c0de;
        let mut next = move |n: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        for _ in 0..200 {
            let segments: Vec<(S, f32)> = (0..12)
                .map(|_| {
                    (
                        states[next(states.len() as u64) as usize],
                        0.6 + next(30) as f32 * 0.1,
                    )
                })
                .collect();
            let all = run(&segments);
            let mut seen_up_since_alarm = true;
            let mut floor_confirmed_since_up = false;
            for a in &all {
                if a.kind == EventKind::StateChanged {
                    let s = a.state.expect("state changes carry the state");
                    if seen_off_floor(s) {
                        seen_up_since_alarm = true;
                        floor_confirmed_since_up = false;
                    } else if crate::rules::on_floor(s) && !floor_confirmed_since_up {
                        floor_confirmed_since_up = true;
                        // (b): this confirmation must have raised a fall (same timestamp).
                        assert!(
                            all.iter().any(|f| f.kind == EventKind::Fall && f.t == a.t)
                                || !seen_up_since_alarm,
                            "first floor state after being seen up raised no alarm: {segments:?}"
                        );
                    }
                }
                if a.kind == EventKind::Fall {
                    // (a)
                    assert!(
                        seen_up_since_alarm,
                        "repeat fall alarm without being seen up: {segments:?}"
                    );
                    seen_up_since_alarm = false;
                }
            }
        }
    }

    /// The robot's depth check joins an open fall and never closes it.
    #[test]
    fn robot_depth_check_adds_to_an_open_fall_only() {
        let mut e = CareEngine::new(CareConfig::product_defaults());
        let observed = |on_floor, staff_present| RobotDepthObservation {
            t: MonoS::new(30.0),
            on_floor,
            top_m: 0.31,
            range_m: 1.8,
            frames: 3,
            staff_present,
        };
        let depth = |on_floor| observed(on_floor, false);
        assert!(e.observe_robot_depth(&depth(Some(true))).is_empty(), "no fall open");
        for i in 0..20 {
            e.observe(&obs(i as f32 * 0.1, PersonState::Standing));
        }
        let mut all = Vec::new();
        for i in 20..60 {
            all.extend(e.observe(&obs(i as f32 * 0.1, PersonState::LyingOnFloor)));
        }
        assert_eq!(falls(&all), 1);
        for on_floor in [Some(true), Some(false), None] {
            let a = e.observe_robot_depth(&depth(on_floor));
            assert_eq!(a.len(), 1);
            assert_eq!((a[0].kind, a[0].severity), (EventKind::RobotDepthCheck, Severity::Alert));
            assert!(e.fall_latched(), "{on_floor:?} must not close the alarm");
        }
        assert!(e.observe_robot_depth(&depth(Some(true)))[0].message.contains("0.31 m high"));
        // With a carer there, only "on the floor" is a verdict.
        let not_decisive = &e.observe_robot_depth(&observed(None, true))[0].message;
        assert!(not_decisive.contains("staff with the resident: depth check not decisive"), "{not_decisive}");
        assert!(e.observe_robot_depth(&observed(Some(true), true))[0].message.contains("on the floor"));
        assert!(e.fall_latched());
    }

    /// With the care plan's exit zone, the engine's own debounced state
    /// decides "left": a resident standing at the door for 12 s, then out of
    /// view, gives the door alert and then the wander-risk alarm.
    #[test]
    fn the_door_rule_runs_on_the_debounced_state() {
        let door = crate::door::DoorPlan {
            zones: vec![vec![[8.0, 0.6], [8.5, 0.6], [8.5, 1.6], [8.0, 1.6]]],
            dwell_s: crate::door::DEFAULT_EXIT_DWELL_S,
            wander_risk: true,
        };
        let mut e = CareEngine::new(CareConfig { door: Some(door), ..CareConfig::product_defaults() });
        let mut all = Vec::new();
        for k in 0..120 {
            all.extend(e.observe_at(&obs(k as f32 * 0.1, PersonState::Standing), Some([8.2, 1.1])));
        }
        for k in 120..140 {
            all.extend(e.observe_at(&obs(k as f32 * 0.1, PersonState::OutOfView), None));
        }
        let kinds: Vec<(EventKind, Severity)> =
            all.iter().filter(|a| a.kind != EventKind::StateChanged).map(|a| (a.kind, a.severity)).collect();
        assert!(kinds.contains(&(EventKind::AtApartmentDoor, Severity::Alert)), "{kinds:?}");
        assert!(kinds.contains(&(EventKind::LeftApartment, Severity::Alarm)), "{kinds:?}");
        let left = all.iter().find(|a| a.kind == EventKind::LeftApartment).unwrap();
        assert!(left.t >= MonoS::new(12.5), "only once out of view is confirmed (debounce): {}", left.t);
        // Without a position the rule never arms (callers without perception positions).
        let mut blind = CareEngine::new(CareConfig { door: e.cfg.door.clone(), ..CareConfig::product_defaults() });
        let none: Vec<_> = (0..200).flat_map(|k| blind.observe(&obs(k as f32 * 0.1, PersonState::OutOfView))).collect();
        assert!(none.iter().all(|a| a.kind != EventKind::LeftApartment && a.kind != EventKind::AtApartmentDoor));
    }

    /// The simulator's checkpoint (sim-checkpoint): an engine restored in the
    /// middle of the long-bathroom timer keeps that timer on the clock it was
    /// started on. Restored half-way through a stay's `long_bathroom_s` (the
    /// product's default plan) and driven 100 s past it with the inputs the
    /// original gets, it raises the same alerts at the same times, and its
    /// state bytes stay equal to the original's every step.
    #[cfg(feature = "sim-checkpoint")]
    #[test]
    fn a_restored_engine_runs_its_open_timers_on_their_own_clock() {
        let cfg = CareConfig::product_defaults();
        let long_s = cfg.long_bathroom_s;
        let (restore_k, end_k) = ((long_s / 2.0 / 0.1) as usize, ((long_s + 100.0) / 0.1) as usize);
        let mut a = CareEngine::new(cfg);
        let at = |t: f32| obs(t, if t < 2.0 { PersonState::Walking } else { PersonState::InBathroom });
        for k in 0..restore_k {
            a.observe(&at(k as f32 * 0.1));
        }
        assert!(a.bathroom_since.is_some() && !a.long_bathroom_raised, "the timer is open at the checkpoint");
        let bytes = postcard::to_allocvec(&a).unwrap();
        let mut b: CareEngine = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(postcard::to_allocvec(&b).unwrap(), bytes, "restore, then export: the same bytes");
        let mut raised = Vec::new();
        for k in restore_k..end_k {
            let o = at(k as f32 * 0.1);
            let (ra, rb) = (a.observe(&o), b.observe(&o));
            assert_eq!(ra, rb, "t = {:.1} s", o.t.secs());
            raised.extend(ra);
            assert_eq!(postcard::to_allocvec(&a).unwrap(), postcard::to_allocvec(&b).unwrap(), "t = {:.1} s", o.t.secs());
        }
        let long: Vec<f64> = raised.iter().filter(|r| r.kind == EventKind::LongBathroomStay).map(|r| r.t.secs()).collect();
        assert_eq!(long.len(), 1, "{raised:?}");
        let l = long_s as f64;
        assert!(long[0] > l && long[0] < l + 10.0, "the stay's alert at {} s, the timer {l} s", long[0]);
    }
}
