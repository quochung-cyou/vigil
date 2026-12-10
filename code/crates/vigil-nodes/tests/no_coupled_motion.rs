//! No mission or care-rule path can start coupled motion (driving with a
//! walker on the hitch): walker delivery was descoped on 2026-11-15
//! (docs/results/walker_delivery_descoped.md).
//!
//! Every alert the room node's care rules can raise on a confirmed state
//! transition (vigil-care `rules::alerts_for`, over every transition, night
//! and day, every aid distance case, with and without a walking aid), and
//! every event kind there is at every severity, goes to a freshly commissioned
//! robot node, docked, through its product request (`RobotReq::Alert`).
//! The room node puts the walking aid just in front of the dock. Only a fall
//! moves the robot, and then only as a fall response (its own start message,
//! mode Responding, a fall leg). Every other alert leaves it docked, still,
//! silent and with no leg. Nothing in the robot's requests or replies can
//! read or report a walker on its hitch (vigil-nodes `RobotReq`, `TickRep`).

use vigil_care::rules::{alerts_for, Transition};
use vigil_care::CareConfig;
use vigil_core::care::{EventKind, Severity};
use vigil_core::robot::RobotMode;
use vigil_core::state::PersonState as S;
use vigil_nodes::msg::{AlertMsg, ErrandLegMsg, MonoS, RobotRep, RobotReq, TickRep, ViewMsg};
use vigil_nodes::node::Node;
use vigil_nodes::robot::RobotNode;
use vigil_robot::mission::{DISPATCHED_EVENT, FALL_ERRAND_START};

mod common;

const RESIDENT: [f32; 2] = [4.0, 2.0];
/// The walking aid as the room node puts it: just in front of the dock,
/// its front towards the robot [D: the worst place for a capture].
const WALKER: [f32; 2] = [1.6, 2.0];

/// Every person state. A new one fails to compile in `listed`.
const STATES: [S; 14] = [
    S::LyingInBed,
    S::SittingInBed,
    S::SittingOnBedEdge,
    S::SittingInChair,
    S::SittingInWheelchair,
    S::Standing,
    S::WalkingWithAid,
    S::Walking,
    S::Kneeling,
    S::SittingOnFloor,
    S::LyingOnFloor,
    S::OutOfView,
    S::InBathroom,
    S::InCommonArea,
];

fn listed(s: S) -> bool {
    match s {
        S::LyingInBed
        | S::SittingInBed
        | S::SittingOnBedEdge
        | S::SittingInChair
        | S::SittingInWheelchair
        | S::Standing
        | S::WalkingWithAid
        | S::Walking
        | S::Kneeling
        | S::SittingOnFloor
        | S::LyingOnFloor
        | S::OutOfView
        | S::InBathroom
        | S::InCommonArea => STATES.contains(&s),
    }
}

/// Every event kind. A new one fails to compile in `kind_listed`.
const KINDS: [EventKind; 30] = [
    EventKind::StateChanged,
    EventKind::SittingOnBedEdge,
    EventKind::BedExit,
    EventKind::WalkingWithoutAid,
    EventKind::AidOutOfReach,
    EventKind::Fall,
    EventKind::LongBathroomStay,
    EventKind::RobotDispatched,
    EventKind::RobotArrived,
    EventKind::RobotBroughtAid,
    EventKind::RobotBreathingCheck,
    EventKind::StaffAcknowledged,
    EventKind::StaffArrived,
    EventKind::Resolved,
    EventKind::RobotDepthCheck,
    EventKind::RobotCameraOpened,
    EventKind::RobotCameraClosed,
    EventKind::AtApartmentDoor,
    EventKind::LeftApartment,
    EventKind::ECall,
    EventKind::ECallCancelled,
    EventKind::PendantNotHeard,
    EventKind::PendantHeardAgain,
    EventKind::PendantLowBattery,
    EventKind::AudioCallOpened,
    EventKind::AudioCallClosed,
    EventKind::RobotStoodDown,
    EventKind::RobotSafetyStop,
    EventKind::CareNotProvisioned,
    EventKind::CareProvisioned,
];

fn kind_listed(k: EventKind) -> bool {
    use EventKind as K;
    match k {
        K::StateChanged
        | K::SittingOnBedEdge
        | K::BedExit
        | K::WalkingWithoutAid
        | K::AidOutOfReach
        | K::Fall
        | K::LongBathroomStay
        | K::RobotDispatched
        | K::RobotArrived
        | K::RobotBroughtAid
        | K::RobotBreathingCheck
        | K::StaffAcknowledged
        | K::StaffArrived
        | K::Resolved
        | K::RobotDepthCheck
        | K::RobotCameraOpened
        | K::RobotCameraClosed
        | K::AtApartmentDoor
        | K::LeftApartment
        | K::ECall
        | K::ECallCancelled
        | K::PendantNotHeard
        | K::PendantHeardAgain
        | K::PendantLowBattery
        | K::AudioCallOpened
        | K::AudioCallClosed
        | K::RobotStoodDown
        | K::RobotSafetyStop
        | K::CareNotProvisioned
        | K::CareProvisioned => KINDS.contains(&k),
    }
}

/// Every alert the care rules raise on some confirmed transition: (kind,
/// severity, the transition's new state), each once.
fn care_rule_alerts() -> Vec<(EventKind, Severity, S)> {
    let mut out: Vec<(EventKind, Severity, S)> = Vec::new();
    let froms = std::iter::once(None).chain(STATES.iter().copied().map(Some));
    for from in froms {
        for to in STATES {
            for night in [false, true] {
                for aid_distance_m in [None, Some(0.3), Some(1.6)] {
                    for aid_distance_bound_m in [None, Some(0.4)] {
                        for uses_walking_aid in [false, true] {
                            // The node's boot plan (B38: no default care plan, a named source).
                            let mut cfg = CareConfig::product_defaults();
                            cfg.uses_walking_aid = uses_walking_aid;
                            let tr = Transition { from, to, night, aid_distance_m, aid_distance_bound_m };
                            for (kind, severity, _) in alerts_for(&cfg, &tr) {
                                if !out.iter().any(|a| a.0 == kind && a.1 == severity) {
                                    out.push((kind, severity, to));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// A docked robot node in an open 6 × 4 m room, commissioned from its
/// confirmed floor plan (tests/common room.rs): the reference walker's
/// footprint (vigil-hw `walkers::WALKER`, as vigil-world `AID_SIZE`), its
/// front (+x) towards the dock (the parked heading π).
fn docked_node() -> RobotNode {
    common::room::commissioned_node(&common::room::reply([1.0, 0.8], [0.5, 3.2], std::f32::consts::PI))
}

/// The robot's replies over `seconds` after the alert, at the mission's
/// 0.05 s tick, open loop at the dock (the robot's commands do not move it,
/// so a command to move is what the test sees).
fn replies(kind: EventKind, severity: Severity, state: S, seconds: f32) -> Vec<TickRep> {
    let mut node = docked_node();
    let alert = AlertMsg { t: MonoS::new(1.0), kind, severity, message: format!("{kind:?}"), state: Some(state) };
    assert!(matches!(node.handle(RobotReq::Alert(alert)), RobotRep::Ack));
    (0..(seconds / 0.05) as usize)
        .map(|i| {
            let view = ViewMsg {
                t: 1.0 + i as f32 * 0.05,
                resident_pos: RESIDENT,
                resident_state: Some(state),
                walker_pos: WALKER,
                walker_bound_m: 0.334,
                staff_present: false,
                resident_head_pos: None,
            };
            match node.handle(RobotReq::Tick(view)) {
                RobotRep::Tick(t) => t,
                other => panic!("{kind:?}: {other:?}"),
            }
        })
        .collect()
}

/// Every reply of a robot that stayed docked: no command, no event, no leg.
fn stayed_docked(kind: EventKind, severity: Severity, state: S) -> Result<(), String> {
    for (i, r) in replies(kind, severity, state, 30.0).iter().enumerate() {
        if r.v_m_s != 0.0 || r.omega_rad_s != 0.0 || r.mode != RobotMode::Docked || !r.events.is_empty() || r.leg_started.is_some() {
            return Err(format!("{kind:?} ({severity:?}, resident {state:?}), tick {i}: {r:?}"));
        }
    }
    Ok(())
}

#[test]
fn the_lists_hold_every_state_and_kind() {
    assert!(STATES.iter().all(|s| listed(*s)) && KINDS.iter().all(|k| kind_listed(*k)));
}

/// The care rules' alerts, each to a docked robot: only the fall moves it.
#[test]
fn no_care_rule_alert_but_a_fall_moves_the_robot() {
    let alerts = care_rule_alerts();
    // The walking-aid alert is among them: it is for staff now.
    assert!(alerts.iter().any(|a| a.0 == EventKind::AidOutOfReach), "{alerts:?}");
    let mut moved = Vec::new();
    for &(kind, severity, state) in &alerts {
        if kind == EventKind::Fall {
            continue;
        }
        if let Err(e) = stayed_docked(kind, severity, state) {
            moved.push(e);
        }
    }
    assert!(moved.is_empty(), "{moved:#?}");
}

/// Every event kind at every severity, as an alert: only a fall moves the
/// robot, and then only as a fall response.
#[test]
fn every_alert_but_a_fall_leaves_the_robot_docked() {
    let mut moved = Vec::new();
    for kind in KINDS {
        for severity in [Severity::Info, Severity::Alert, Severity::Alarm] {
            if kind == EventKind::Fall {
                let reps = replies(kind, severity, S::LyingOnFloor, 5.0);
                let starts: Vec<_> = reps.iter().flat_map(|r| &r.events).filter(|e| e.0 == DISPATCHED_EVENT && e.2 == FALL_ERRAND_START).collect();
                let legs: Vec<_> = reps.iter().filter_map(|r| r.leg_started).collect();
                assert_eq!(starts.len(), 1, "{severity:?}: {reps:?}");
                assert!(legs.len() == 1 && legs[0].leg == ErrandLegMsg::Fall, "{severity:?}: {legs:?}");
                assert!(reps.iter().all(|r| r.mode == RobotMode::Docked || r.mode == RobotMode::Responding), "{severity:?}");
                // Open loop, the robot stays at the dock: it turns towards its route.
                assert!(reps.iter().any(|r| r.v_m_s != 0.0 || r.omega_rad_s != 0.0), "{severity:?}: the fall response did not set off");
            } else if let Err(e) = stayed_docked(kind, severity, S::LyingInBed) {
                moved.push(e);
            }
        }
    }
    assert!(moved.is_empty(), "{moved:#?}");
}
