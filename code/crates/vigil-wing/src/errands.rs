//! The robot's errands, held to their time bounds (scoring only): every
//! errand ends. The fall response is the robot's only errand: walker
//! delivery was descoped on 2026-11-15 (docs/results/walker_delivery_descoped.md).
//!
//! An errand starts at "Robot going to the resident" ([`ERRAND_START`]);
//! every other RobotDispatched is a note within it (no standoff, the head
//! radar's view). The same start again while it is open (the mission
//! retrying for a route) continues it. It ends at RobotArrived (completed),
//! or at RobotStoodDown with its reason.
//!
//! An errand's legs (vigil-robot `LegStart`, the night log's `robotLegs`)
//! each have the mission's own time bound. One still open when the run ends
//! is in progress while its latest leg is within its bound, and stuck (it
//! fails) past it. The mission starts a leg as every errand sets off, so an
//! errand with no leg recorded fails: its time cannot be held to anything.
//! A night log recorded before the descope may hold the aid errand's fetch
//! and push legs (contract `RobotLegKind::Fetch`, `Push`): the check scores
//! runs of the mission as it is, so such a leg fails the night.

use vigil_contract::{CareEvent, RobotLeg, RobotLegKind};
use vigil_robot::mission::{fall_leg_bound_s, ARRIVED_EVENT, DISPATCHED_EVENT, FALL_ERRAND_START, STOOD_DOWN_EVENT};

/// The dispatch message that starts an errand (vigil-robot's mission emits it).
pub const ERRAND_START: &str = FALL_ERRAND_START;

/// A robot event or a leg its mission started, as an errand sees it.
#[derive(Clone, Debug, PartialEq)]
pub enum RobotStep {
    Start,
    /// Any other RobotDispatched: a note within the open errand.
    Note(String),
    Leg(RobotLeg),
    Arrived,
    /// The mission ended the errand without completing it; the reason it gave.
    StoodDown(String),
}

/// The robot's steps in an apartment's recorded events and legs, in time
/// order (at the same time, events before the leg their tick started). It
/// only reads what the robot recorded, by the mission's own event kinds.
/// Events and legs must be on one clock, the night log's (the World's tick
/// time as recorded, unrounded): a leg is placed by its time alone.
pub fn steps(events: &[&CareEvent], legs: &[RobotLeg]) -> Vec<(f32, RobotStep)> {
    let mut out: Vec<(f32, RobotStep)> = events
        .iter()
        .filter(|e| e.source.starts_with("robot"))
        .filter_map(|e| {
            let step = match e.kind {
                DISPATCHED_EVENT if e.message == ERRAND_START => RobotStep::Start,
                DISPATCHED_EVENT => RobotStep::Note(e.message.clone()),
                ARRIVED_EVENT => RobotStep::Arrived,
                STOOD_DOWN_EVENT => RobotStep::StoodDown(e.message.strip_prefix("Robot stood down: ").unwrap_or(&e.message).to_string()),
                _ => return None,
            };
            Some((e.t, step))
        })
        .collect();
    out.extend(legs.iter().map(|l| (l.t, RobotStep::Leg(*l))));
    // Stable: events keep their order, and a leg follows the events of its tick.
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// A recorded leg of the aid errand, recorded before the 2026-11-15 descope
/// (nothing produces one now).
fn recorded_aid_leg(leg: &RobotLeg) -> bool {
    matches!(leg.leg, RobotLegKind::Fetch | RobotLegKind::Push)
}

/// A leg's time bound, s: the mission's own (vigil-robot). A recorded aid
/// errand leg (`RobotLegKind::Fetch`, `Push`) has none any more: 0 s, so it
/// is never within its bound (and the errand holding it fails, `Errand::fails`).
pub fn leg_bound_s(leg: &RobotLeg) -> f32 {
    match leg.leg {
        RobotLegKind::Fall => fall_leg_bound_s(leg.planned_m),
        RobotLegKind::Fetch | RobotLegKind::Push => 0.0,
    }
}

/// How an errand ended.
#[derive(Clone, Debug, PartialEq)]
pub enum ErrandEnd {
    /// The robot arrived at `at`.
    Completed { at: f32 },
    /// The mission stood it down at `at`, with its reason.
    StoodDown { at: f32, reason: String },
    /// Still under way at the end of the run, its latest leg `age_s` old,
    /// within that leg's bound.
    InProgress { age_s: f32, bound_s: f32 },
    /// Still open at the end of the run and past its latest leg's bound
    /// (None: no leg was recorded to bound it).
    Stuck { age_s: f32, bound_s: Option<f32> },
}

/// One errand: when it was first dispatched, how many times it was started
/// again while open, its legs, its notes, and how it ended.
#[derive(Clone, Debug, PartialEq)]
pub struct Errand {
    pub dispatched: f32,
    pub restarts: usize,
    pub legs: Vec<RobotLeg>,
    pub notes: Vec<(f32, String)>,
    pub end: ErrandEnd,
}

impl Errand {
    /// Its legs' bounds together, s (None: no leg).
    pub fn bound_s(&self, bound: impl Fn(&RobotLeg) -> f32) -> Option<f32> {
        (!self.legs.is_empty()).then(|| self.legs.iter().map(bound).sum())
    }

    /// Stuck, an errand whose mission started no leg (its time cannot be
    /// held to anything), or one holding a recorded aid errand leg fails the
    /// night; every other ending holds.
    pub fn fails(&self) -> bool {
        matches!(self.end, ErrandEnd::Stuck { .. }) || self.legs.is_empty() || self.legs.iter().any(recorded_aid_leg)
    }

    /// Completed or stood down later than its legs' bounds together:
    /// reported, so a slow errand is visible even when it ends.
    pub fn slow(&self, bound: impl Fn(&RobotLeg) -> f32) -> bool {
        match (&self.end, self.bound_s(bound)) {
            (ErrandEnd::Completed { at } | ErrandEnd::StoodDown { at, .. }, Some(b)) => at - self.dispatched > b,
            _ => false,
        }
    }

    /// "(+15.8 s, within its legs' bound 62 s)" for an ending at `at`.
    fn timing(&self, at: f32, bound: impl Fn(&RobotLeg) -> f32) -> String {
        let took = at - self.dispatched;
        match self.bound_s(bound) {
            Some(b) if took <= b => format!("+{took:.1} s, within its legs' bound {b:.0} s"),
            Some(b) => format!("+{took:.1} s, SLOW: {:.0} s over its legs' bound {b:.0} s", took - b),
            None => format!("+{took:.1} s; FAILS: its mission started no leg"),
        }
    }

    /// The night check's line for it.
    pub fn line(&self, bound: impl Fn(&RobotLeg) -> f32 + Copy) -> String {
        let re = if self.restarts > 0 { format!(", started again {}×", self.restarts) } else { String::new() };
        let legs: Vec<String> = self
            .legs
            .iter()
            .map(|l| {
                let kind = match l.leg {
                    RobotLegKind::Fall => "to the resident",
                    RobotLegKind::Fetch => "FAILS: an aid errand's fetch, recorded before the 2026-11-15 descope;",
                    RobotLegKind::Push => "FAILS: an aid errand's push, recorded before the 2026-11-15 descope;",
                };
                format!("{kind} {:.1} s over {:.2} m planned, bound {:.0} s", l.t, l.planned_m, bound(l))
            })
            .collect();
        let legs = if legs.is_empty() { String::new() } else { format!(" [legs: {}]", legs.join("; ")) };
        let notes: Vec<String> = self.notes.iter().map(|(t, n)| format!("{t:.1} s {n}")).collect();
        let notes = if notes.is_empty() { String::new() } else { format!(" [notes: {}]", notes.join("; ")) };
        let head = format!("fall response dispatched {:.1} s{re}", self.dispatched);
        let end = match &self.end {
            ErrandEnd::Completed { at } => format!("arrived at {at:.1} s ({})", self.timing(*at, bound)),
            ErrandEnd::StoodDown { at, reason } => format!("stood down at {at:.1} s ({}): {reason}", self.timing(*at, bound)),
            ErrandEnd::InProgress { age_s, bound_s } => format!("in progress at the end (latest leg {age_s:.0} s under way, its bound {bound_s:.0} s)"),
            ErrandEnd::Stuck { age_s, bound_s: Some(b) } => format!("FAILS: never ended ({age_s:.0} s into its latest leg, past its bound {b:.0} s)"),
            ErrandEnd::Stuck { age_s, bound_s: None } => format!("FAILS: never ended ({age_s:.0} s; no leg to bound it)"),
        };
        format!("{head}: {end}{legs}{notes}")
    }
}

/// The errands in `steps` (time order, [`steps`]). `run_end_s`: when the
/// run ended; `bound`: a leg's time bound ([`leg_bound_s`]).
pub fn errands(steps: &[(f32, RobotStep)], run_end_s: f32, bound: impl Fn(&RobotLeg) -> f32) -> Vec<Errand> {
    let mut out = Vec::new();
    let mut open: Option<Errand> = None;
    let start = |t: f32| Errand { dispatched: t, restarts: 0, legs: Vec::new(), notes: Vec::new(), end: ErrandEnd::Stuck { age_s: 0.0, bound_s: None } };
    for (t, step) in steps {
        let Some(e) = open.as_mut() else {
            // Nothing open: only a start counts (an ending belongs to no errand).
            if *step == RobotStep::Start {
                open = Some(start(*t));
            }
            continue;
        };
        let end = match step {
            RobotStep::Start => {
                e.restarts += 1;
                None
            }
            RobotStep::Note(n) => {
                e.notes.push((*t, n.clone()));
                None
            }
            RobotStep::Leg(l) => {
                e.legs.push(*l);
                None
            }
            RobotStep::Arrived => Some(ErrandEnd::Completed { at: *t }),
            RobotStep::StoodDown(reason) => Some(ErrandEnd::StoodDown { at: *t, reason: reason.clone() }),
        };
        if let Some(end) = end {
            let mut done = open.take().expect("open");
            done.end = end;
            out.push(done);
        }
    }
    if let Some(mut e) = open {
        e.end = match e.legs.last() {
            Some(l) if run_end_s - l.t <= bound(l) => ErrandEnd::InProgress { age_s: run_end_s - l.t, bound_s: bound(l) },
            Some(l) => ErrandEnd::Stuck { age_s: run_end_s - l.t, bound_s: Some(bound(l)) },
            None => ErrandEnd::Stuck { age_s: run_end_s - e.dispatched, bound_s: None },
        };
        out.push(e);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use RobotStep::*;

    /// 1 s per planned metre plus 10 s (the tests' own bound, not the mission's).
    fn bound(l: &RobotLeg) -> f32 {
        l.planned_m + 10.0
    }

    fn to_resident(t: f32, planned_m: f32) -> RobotStep {
        Leg(RobotLeg { t, leg: RobotLegKind::Fall, planned_m })
    }

    #[test]
    fn a_completed_fall_response_holds() {
        // To the resident 6 m (bound 16 s), arrived in 14.8 s.
        let steps = [(169.1, Start), (169.1, to_resident(169.1, 6.0)), (183.9, Arrived)];
        let e = errands(&steps, 1080.0, bound);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].end, ErrandEnd::Completed { at: 183.9 });
        assert!(!e[0].fails() && !e[0].slow(bound), "{}", e[0].line(bound));
        assert!(e[0].line(bound).contains("within its legs' bound 16 s"), "{}", e[0].line(bound));
        // A slow one (30 s on the same leg) completes, holds, and is reported as slow.
        let steps = [(169.1, Start), (169.1, to_resident(169.1, 6.0)), (199.1, Arrived)];
        let e = errands(&steps, 1080.0, bound);
        assert!(!e[0].fails() && e[0].slow(bound));
        assert!(e[0].line(bound).contains("SLOW: 14 s over its legs' bound 16 s"), "{}", e[0].line(bound));
    }

    #[test]
    fn notes_and_a_second_start_stay_within_the_errand() {
        let note = "Robot cannot reach the resident: no route to a place beside them clear of the walking aid and the furniture with a view for its head radar";
        let steps = [(10.0, Note(note.into())), (10.5, Start), (10.5, to_resident(10.5, 4.0)), (11.0, Note(note.into())), (12.0, Start), (12.0, to_resident(12.0, 4.0)), (25.0, Arrived)];
        let e = errands(&steps, 1080.0, bound);
        // The note before the start belongs to no errand.
        assert_eq!((e.len(), e[0].dispatched, e[0].restarts, e[0].notes.len(), e[0].legs.len()), (1, 10.5, 1, 1, 2));
        assert!(!e[0].fails());
        assert!(e[0].line(bound).contains(note), "{}", e[0].line(bound));
    }

    #[test]
    fn a_stand_down_with_its_reason_holds() {
        for reason in ["staff took over", "the resident could not be reached in time"] {
            let steps = [(100.0, Start), (100.0, to_resident(100.0, 5.0)), (110.0, StoodDown(reason.into()))];
            let e = errands(&steps, 1080.0, bound);
            assert_eq!(e[0].end, ErrandEnd::StoodDown { at: 110.0, reason: reason.into() });
            assert!(!e[0].fails());
            assert!(e[0].line(bound).contains(reason), "{}", e[0].line(bound));
        }
    }

    #[test]
    fn an_errand_under_way_at_the_end_holds_only_within_its_latest_legs_bound() {
        // Under way at the end, within its leg's bound (6 m: 16 s): in progress.
        let steps = [(1070.0, Start), (1070.0, to_resident(1070.0, 6.0))];
        let e = errands(&steps, 1080.0, bound);
        assert_eq!(e[0].end, ErrandEnd::InProgress { age_s: 10.0, bound_s: 16.0 });
        assert!(!e[0].fails());
        assert!(e[0].line(bound).contains("in progress at the end"), "{}", e[0].line(bound));
        // Past it with no word: stuck.
        let e = errands(&steps, 1100.0, bound);
        assert_eq!(e[0].end, ErrandEnd::Stuck { age_s: 30.0, bound_s: Some(16.0) });
        assert!(e[0].fails());
    }

    #[test]
    fn an_errand_with_no_leg_fails() {
        // The mission starts a leg as every errand sets off.
        let e = errands(&[(500.0, Start), (515.0, Arrived)], 1080.0, bound);
        assert!(e[0].fails() && e[0].line(bound).contains("its mission started no leg"), "{}", e[0].line(bound));
        let e = errands(&[(68.5, Start)], 70.0, bound);
        assert_eq!(e[0].end, ErrandEnd::Stuck { age_s: 1.5, bound_s: None });
        assert!(e[0].fails());
    }

    /// A night log recorded before the 2026-11-15 descope holds the aid
    /// errand's fetch and push legs: they have no bound any more and fail
    /// the night, never pass as a fall response's.
    #[test]
    fn a_recorded_aid_errand_leg_fails() {
        for leg in [RobotLegKind::Fetch, RobotLegKind::Push] {
            let l = RobotLeg { t: 68.5, leg, planned_m: 4.0 };
            assert_eq!(leg_bound_s(&l), 0.0);
            let steps = [(60.0, Start), (60.0, to_resident(60.0, 4.0)), (68.5, Leg(l)), (70.0, Arrived)];
            let e = errands(&steps, 1080.0, leg_bound_s);
            assert!(e[0].fails() && e[0].line(leg_bound_s).contains("recorded before the 2026-11-15 descope"), "{}", e[0].line(leg_bound_s));
        }
    }
}
