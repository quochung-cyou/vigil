//! The night check reads the robot's errands from its recorded events: a
//! synthetic event list (a test fixture, outside the simulator's src/), read
//! by vigil_wing::errands::steps with the mission's own event kinds, and an
//! apartment's night log read by vigil_wing::story::log_errands.

use vigil_contract::{ApartmentNightLog, CareEvent, NightTruth, RobotLeg, RobotLegKind};
use vigil_core::care::{EventKind, Severity};
use vigil_robot::mission::{ARRIVED_EVENT, DISPATCHED_EVENT, FALL_ERRAND_START, STOOD_DOWN_EVENT};
use vigil_wing::errands::{leg_bound_s, steps, RobotStep};
use vigil_wing::recorder::r3;
use vigil_wing::sim::WingConfig;
use vigil_wing::story::log_errands;

fn event(t: f32, kind: EventKind, source: &str, message: &str) -> CareEvent {
    CareEvent {
        t,
        kind,
        severity: Severity::Info,
        resident_id: "r-1".into(),
        source: source.into(),
        message: message.into(),
        state: None,
    }
}

#[test]
fn steps_come_from_the_robots_events_and_legs() {
    let note = "Robot cannot reach the resident: no route to a place beside them clear of the walking aid and the furniture with a view for its head radar";
    let events = [
        event(10.0, EventKind::RobotDispatched, "robot-1", FALL_ERRAND_START),
        event(11.0, EventKind::SittingOnBedEdge, "ceiling-node-1", "Sitting on the bed edge"),
        event(12.0, EventKind::RobotDispatched, "robot-1", note),
        event(20.0, STOOD_DOWN_EVENT, "robot-1", "Robot stood down: staff took over"),
    ];
    let legs = [RobotLeg { t: 10.0, leg: RobotLegKind::Fall, planned_m: 3.0 }];
    let refs: Vec<&CareEvent> = events.iter().collect();
    assert_eq!(
        steps(&refs, &legs),
        vec![
            (10.0, RobotStep::Start),
            (10.0, RobotStep::Leg(legs[0])),
            (12.0, RobotStep::Note(note.into())),
            (20.0, RobotStep::StoodDown("staff took over".into())),
        ],
        "only the robot's events count, and a leg follows the events of its tick"
    );
}

/// An apartment's night log with only the robot's events and legs in it.
fn night_log(events: Vec<CareEvent>, robot_legs: Vec<RobotLeg>) -> ApartmentNightLog {
    ApartmentNightLog {
        apartment_id: "apt-1".into(),
        resident_id: "r-1".into(),
        events,
        perceived: Vec::new(),
        breathing: Vec::new(),
        robot: Vec::new(),
        robot_legs,
        insights: None,
        episodes: Vec::new(),
        truth: NightTruth {
            states: Vec::new(),
            asleep: Vec::new(),
            in_apartment: Vec::new(),
            reference_alerts: Vec::new(),
            aid_deliveries: Vec::new(),
            pendant_presses: Vec::new(),
        },
    }
}

#[test]
fn a_fall_response_keeps_its_leg_when_its_tick_time_rounds_up() {
    // The home run's ticks are `i as f32 * dt` (vigil-wing sim). The stage-1
    // night's fall responses were dispatched at 169.1 s and 240.3 s: both
    // ticks are just under the millisecond in f32, so the home recording's
    // rounded copies of their events are later than the legs they started.
    let dt = WingConfig::default().dt;
    for (i, arrived) in [(16910, 18390), (24030, 25770)] {
        let t = i as f32 * dt;
        assert!(r3(t) > t, "tick {i}: {t} rounds to {}", r3(t));
        let log = night_log(
            vec![
                event(t, DISPATCHED_EVENT, "robot-1", FALL_ERRAND_START),
                event(arrived as f32 * dt, ARRIVED_EVENT, "robot-1", "Robot reached the resident"),
            ],
            vec![RobotLeg { t, leg: RobotLegKind::Fall, planned_m: 3.0 }],
        );
        let e = log_errands(&log, 1080.0);
        assert_eq!(e.len(), 1);
        let line = e[0].line(leg_bound_s);
        assert_eq!(e[0].legs.len(), 1, "{line}");
        assert!(!e[0].fails(), "{line}");
    }
}
