//! The apartment's doors out at night, from the room node's perceived
//! positions.
//!
//! The care plan carries the apartment's exit zones, one for every door out
//! of it (the site map's `ApartmentExit` zones, apartment frame). The same
//! rule watches every exit; "at the door" is inside any of the zones. Within
//! the night window:
//! - the perceived resident at a door for `exit_dwell_s` raises the Alert
//!   "At a door out of the apartment";
//! - the resident's track lost at a door raises "Left the apartment". That
//!   means last seen inside an exit zone, then confirmed out of view. It is
//!   an Alarm for a resident with a wander risk and an Alert otherwise.
//!
//! Each raises once per visit to a door, whichever door it is. Seeing the
//! resident away from every door re-arms both. Staff are never the resident
//! here: perception's identity rules give the resident's position only.

use crate::engine::Alert;
use vigil_core::care::{EventKind, Severity};
use vigil_core::state::PersonState;
use vigil_core::time::MonoS;

/// The door rule's part of a care plan.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct DoorPlan {
    /// The apartment's exit zones, one per exit: floor polygons in the
    /// apartment frame, m.
    pub zones: Vec<Vec<[f32; 2]>>,
    /// At the door this long raises the alert, s [D].
    pub dwell_s: f32,
    /// Leaving is an Alarm (else an Alert).
    pub wander_risk: bool,
}

/// At the door this long raises "At a door out of the apartment", s [D]
/// (the product's defaults table, crate::defaults).
pub use crate::defaults::DEFAULT_EXIT_DWELL_S;

/// Even-odd point in polygon (vertices in order, closed implicitly).
pub fn inside(p: [f32; 2], poly: &[[f32; 2]]) -> bool {
    let mut odd = false;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            odd = !odd;
        }
        j = i;
    }
    odd
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct DoorWatch {
    plan: DoorPlan,
    at_since: Option<MonoS>,
    at_raised: bool,
    last_seen_at_door: bool,
    left_raised: bool,
}

impl DoorWatch {
    /// The resident is at the door and the dwell has not raised yet.
    #[cfg(feature = "sim-checkpoint")]
    pub fn dwell_running(&self) -> bool {
        self.at_since.is_some() && !self.at_raised
    }

    pub fn new(plan: DoorPlan) -> Self {
        DoorWatch { plan, at_since: None, at_raised: false, last_seen_at_door: false, left_raised: false }
    }

    /// One observation: the resident's perceived position now (None: not
    /// seen) and the debounced state.
    pub fn observe(&mut self, t: MonoS, night: bool, resident_pos: Option<[f32; 2]>, confirmed: Option<PersonState>) -> Vec<Alert> {
        let mut out = Vec::new();
        match resident_pos {
            Some(p) => {
                let at_door = self.plan.zones.iter().any(|z| inside(p, z));
                self.last_seen_at_door = at_door;
                if !at_door {
                    // Seen away from the door: both rules re-arm.
                    self.at_since = None;
                    self.at_raised = false;
                    self.left_raised = false;
                    return out;
                }
                let since = *self.at_since.get_or_insert(t);
                if night && !self.at_raised && t - since >= self.plan.dwell_s as f64 {
                    self.at_raised = true;
                    out.push(Alert {
                        t,
                        kind: EventKind::AtApartmentDoor,
                        severity: Severity::Alert,
                        message: "At a door out of the apartment".into(),
                        state: confirmed,
                    });
                }
            }
            None => {
                self.at_since = None;
                if night && self.last_seen_at_door && !self.left_raised && confirmed == Some(PersonState::OutOfView) {
                    self.left_raised = true;
                    out.push(Alert {
                        t,
                        kind: EventKind::LeftApartment,
                        severity: if self.plan.wander_risk { Severity::Alarm } else { Severity::Alert },
                        message: "Left the apartment".into(),
                        state: Some(PersonState::OutOfView),
                    });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(wander_risk: bool) -> DoorPlan {
        DoorPlan { zones: vec![vec![[8.0, 0.6], [8.5, 0.6], [8.5, 1.6], [8.0, 1.6]]], dwell_s: DEFAULT_EXIT_DWELL_S, wander_risk }
    }

    /// The entry door's zone (`plan`) and a patio door's in the bedroom's
    /// west wall, y 0.40-1.30 (C1 as chosen, REPLAN's n13::c1).
    fn two_exits(wander_risk: bool) -> DoorPlan {
        let mut p = plan(wander_risk);
        p.zones.push(vec![[0.0, 1.30], [0.0, 0.40], [0.5, 0.40], [0.5, 1.30]]);
        p
    }

    /// The node time `t` seconds after boot.
    fn s(t: f32) -> MonoS {
        MonoS::from_f32(t)
    }

    #[test]
    fn the_polygon_test_is_even_odd() {
        let z = plan(false).zones[0].clone();
        assert!(inside([8.2, 1.0], &z));
        assert!(!inside([7.9, 1.0], &z) && !inside([8.2, 1.7], &z));
        let l = [[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [1.0, 1.0], [1.0, 2.0], [0.0, 2.0]];
        assert!(inside([0.5, 1.5], &l) && !inside([1.5, 1.5], &l));
    }

    #[test]
    fn ten_seconds_at_the_door_at_night_raise_one_alert_per_visit() {
        let mut w = DoorWatch::new(plan(false));
        let at = Some([8.2, 1.0]);
        let mut raised = Vec::new();
        for k in 0..=150 {
            raised.extend(w.observe(s(k as f32 * 0.1), true, at, Some(PersonState::Standing)));
        }
        assert_eq!(raised.len(), 1);
        assert_eq!((raised[0].kind, raised[0].severity, raised[0].t), (EventKind::AtApartmentDoor, Severity::Alert, s(10.0)));
        // Away and back: a new visit, a new alert after another 10 s.
        assert!(w.observe(s(16.0), true, Some([6.0, 1.0]), Some(PersonState::Walking)).is_empty());
        let again: Vec<_> = (0..=101).flat_map(|k| w.observe(s(20.0 + k as f32 * 0.1), true, at, Some(PersonState::Standing))).collect();
        assert_eq!(again.len(), 1);
    }

    #[test]
    fn by_day_the_door_raises_nothing() {
        let mut w = DoorWatch::new(plan(true));
        let day: Vec<_> = (0..300).flat_map(|k| w.observe(s(k as f32 * 0.1), false, Some([8.2, 1.0]), Some(PersonState::Standing))).collect();
        assert!(day.is_empty());
        assert!(w.observe(s(31.0), false, None, Some(PersonState::OutOfView)).is_empty());
    }

    #[test]
    fn leaving_through_the_door_is_an_alarm_only_with_a_wander_risk() {
        for (risk, severity) in [(true, Severity::Alarm), (false, Severity::Alert)] {
            let mut w = DoorWatch::new(plan(risk));
            w.observe(s(0.0), true, Some([8.2, 1.0]), Some(PersonState::Walking));
            // Lost but not yet confirmed out of view: nothing.
            assert!(w.observe(s(0.1), true, None, Some(PersonState::Walking)).is_empty());
            let out = w.observe(s(0.6), true, None, Some(PersonState::OutOfView));
            assert_eq!(out.len(), 1);
            assert_eq!((out[0].kind, out[0].severity), (EventKind::LeftApartment, severity));
            assert!(w.observe(s(5.0), true, None, Some(PersonState::OutOfView)).is_empty(), "once per leaving");
        }
    }

    #[test]
    fn lost_from_view_away_from_the_door_is_not_leaving() {
        let mut w = DoorWatch::new(plan(true));
        w.observe(s(0.0), true, Some([5.0, 1.0]), Some(PersonState::Walking));
        assert!(w.observe(s(1.0), true, None, Some(PersonState::OutOfView)).is_empty());
    }

    /// Seen away from the doors, then 11 s at `at`, then lost there at night.
    fn leave_by(plan: DoorPlan, at: [f32; 2]) -> Vec<Alert> {
        let mut w = DoorWatch::new(plan);
        let mut raised = w.observe(s(0.0), true, Some([3.0, 2.0]), Some(PersonState::Walking));
        for k in 0..=110 {
            raised.extend(w.observe(s(1.0 + k as f32 * 0.1), true, Some(at), Some(PersonState::Standing)));
        }
        raised.extend(w.observe(s(12.2), true, None, Some(PersonState::Walking)));
        raised.extend(w.observe(s(12.6), true, None, Some(PersonState::OutOfView)));
        raised
    }

    /// Leaving by the second exit is leaving: the same rule raises the same
    /// alerts (kind, severity, message, time) as by the entry door, with a
    /// wander risk and without.
    #[test]
    fn every_exit_raises_the_same_alerts() {
        let (entry, patio) = ([8.2, 1.0], [0.25, 0.85]);
        for (risk, left) in [(true, Severity::Alarm), (false, Severity::Alert)] {
            let by_patio = leave_by(two_exits(risk), patio);
            assert_eq!(by_patio, leave_by(two_exits(risk), entry), "the patio door raises what the entry door does");
            let got: Vec<_> = by_patio.iter().map(|a| (a.kind, a.severity, a.message.as_str(), a.t)).collect();
            assert_eq!(
                got,
                [
                    (EventKind::AtApartmentDoor, Severity::Alert, "At a door out of the apartment", s(11.0)),
                    (EventKind::LeftApartment, left, "Left the apartment", s(12.6))
                ]
            );
            // A plan that knows the entry door only never sees the patio door.
            assert!(leave_by(plan(risk), patio).is_empty());
        }
    }

    /// The door rule's dwell is a timer on the clock it started on. Restored
    /// mid-visit (at the door at night from 2.0 s, the dwell running, nothing
    /// raised) and fed what the original is fed, it raises the same alert at
    /// the same time, once, at the dwell's expiry, and its state bytes stay
    /// the original's every step. No equivalence window has a dwell running
    /// (vigil-wing tests/checkpoint_resume.rs), so this holds its restore.
    #[cfg(feature = "sim-checkpoint")]
    #[test]
    fn a_restored_door_rule_runs_its_dwell_on_its_own_clock() {
        const AT_DOOR_FROM_S: f32 = 2.0;
        let pos = |t: f32| Some(if t < AT_DOOR_FROM_S { [6.0, 1.0] } else { [8.2, 1.0] });
        let state = |t: f32| Some(if t < AT_DOOR_FROM_S { PersonState::Walking } else { PersonState::Standing });
        let mut a = DoorWatch::new(plan(false));
        for k in 0..60 {
            let t = k as f32 * 0.1;
            assert!(a.observe(s(t), true, pos(t), state(t)).is_empty(), "t = {t:.1} s");
        }
        assert!(a.dwell_running(), "the dwell runs at the checkpoint");
        let bytes = postcard::to_allocvec(&a).unwrap();
        let mut b: DoorWatch = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(postcard::to_allocvec(&b).unwrap(), bytes, "restore, then export: the same bytes");
        let mut raised = Vec::new();
        for k in 60..200 {
            let t = k as f32 * 0.1;
            let (ra, rb) = (a.observe(s(t), true, pos(t), state(t)), b.observe(s(t), true, pos(t), state(t)));
            assert_eq!(ra, rb, "t = {t:.1} s");
            raised.extend(ra);
            assert_eq!(postcard::to_allocvec(&a).unwrap(), postcard::to_allocvec(&b).unwrap(), "t = {t:.1} s");
        }
        let expiry = (AT_DOOR_FROM_S + DEFAULT_EXIT_DWELL_S) as f64;
        assert_eq!(raised.len(), 1, "one alert, the dwell's: {raised:?}");
        assert_eq!(raised[0].kind, EventKind::AtApartmentDoor);
        let at = raised[0].t.secs();
        assert!(at >= expiry && at < expiry + 0.15, "the dwell's alert at {at} s, its expiry {expiry} s");
    }
}
