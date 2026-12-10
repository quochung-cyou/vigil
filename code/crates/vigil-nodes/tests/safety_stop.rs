//! A stop by the robot's safety controller reaches the mission through the
//! robot node's product request (`RobotReq::Safety`, the controller's status
//! frame) and holds it. In a fall response under way, a bumper stop and a
//! cliff stop each make the mission ask for no motion and say why, once
//! (`EventKind::RobotSafetyStop`, an Alert; ledger N-30); when the
//! controller is ready again the response goes on. The robot node's
//! awareness of a safety stop is a safety function of its own, kept when
//! walker delivery was descoped (2026-11-15): it fails if the path is cut.

mod common;

use vigil_core::care::{EventKind, Severity};
use vigil_core::state::PersonState;
use vigil_nodes::msg::{AlertMsg, MonoS, RobotRep, RobotReq, SafetyStatusMsg, TickRep, ViewMsg};
use vigil_nodes::node::Node;
use vigil_nodes::robot::RobotNode;
use vigil_robot::mission::SAFETY_STOP_EVENT;
use vigil_safety::{SafetyState, StopReason};

/// The controller's status frame: `state`, and a stop `reason` with its
/// sensor mask (bumper segment 0 or cliff sensor 0 closed).
fn status(state: SafetyState) -> SafetyStatusMsg {
    let reason = state.reason();
    SafetyStatusMsg {
        seq: 1,
        state: state.code(),
        reason: reason.map_or(0, StopReason::code),
        faults: 0,
        torque: state == SafetyState::Ready,
        motor_power: true,
        estop_pressed: false,
        brake_released: state == SafetyState::Ready,
        v_m_s: 0.0,
        omega_rad_s: 0.0,
        bumper: u8::from(reason == Some(StopReason::Bumper)),
        cliff: u8::from(reason == Some(StopReason::Cliff)),
        crc_errors: 0,
    }
}

/// A robot node at its dock in an open 6 × 4 m room (commissioned from its
/// confirmed floor plan, tests/common room.rs), sent to a fall 3.4 m away
/// (open loop: the node's commands do not move it).
fn on_a_fall_response() -> RobotNode {
    let mut node = common::room::commissioned_node(&common::room::reply([1.0, 0.8], [0.5, 3.2], 0.0));
    assert!(matches!(node.handle(RobotReq::Safety(status(SafetyState::Ready))), RobotRep::Ack));
    let fall = AlertMsg { t: MonoS::new(1.0), kind: EventKind::Fall, severity: Severity::Alarm, message: "On the floor: possible fall".into(), state: Some(PersonState::LyingOnFloor) };
    assert!(matches!(node.handle(RobotReq::Alert(fall)), RobotRep::Ack));
    node
}

fn tick(node: &mut RobotNode, t: f32) -> TickRep {
    let view = ViewMsg {
        t,
        resident_pos: [4.0, 2.0],
        resident_state: Some(PersonState::LyingOnFloor),
        walker_pos: [5.3, 3.4],
        walker_bound_m: 0.334,
        staff_present: false,
        resident_head_pos: None,
    };
    match node.handle(RobotReq::Tick(view)) {
        RobotRep::Tick(r) => r,
        other => panic!("{other:?}"),
    }
}

fn moves(r: &TickRep) -> bool {
    r.v_m_s != 0.0 || r.omega_rad_s != 0.0
}

#[test]
fn a_bumper_or_cliff_stop_reaches_the_mission_and_holds_its_fall_response() {
    for (cause, said) in [(StopReason::Bumper, "bumper contact"), (StopReason::Cliff, "cliff (floor drop or no floor return)")] {
        let mut node = on_a_fall_response();
        // Under way: the response asks for motion.
        let before: Vec<TickRep> = (0..20).map(|i| tick(&mut node, 1.0 + i as f32 * 0.05)).collect();
        assert!(before.iter().any(moves), "{cause:?}: the fall response did not set off");
        // The controller stops the robot, then removes torque: no motion asked, said once.
        let mut held = Vec::new();
        for (k, state) in [SafetyState::Stopping(cause), SafetyState::TorqueOff(cause)].into_iter().enumerate() {
            assert!(matches!(node.handle(RobotReq::Safety(status(state))), RobotRep::Ack));
            held.extend((0..20).map(|i| tick(&mut node, 2.0 + k as f32 + i as f32 * 0.05)));
        }
        assert!(held.iter().all(|r| !moves(r)), "{cause:?}: the mission asked for motion while the controller had the robot stopped");
        let notes: Vec<(Severity, &String)> = held.iter().flat_map(|r| &r.events).filter(|e| e.0 == SAFETY_STOP_EVENT).map(|e| (e.1, &e.2)).collect();
        assert_eq!(SAFETY_STOP_EVENT, EventKind::RobotSafetyStop);
        assert_eq!(notes, [(Severity::Alert, &format!("Robot stopped by its safety controller: {said}"))], "{cause:?}");
        // Ready again: the response goes on.
        assert!(matches!(node.handle(RobotReq::Safety(status(SafetyState::Ready))), RobotRep::Ack));
        let after: Vec<TickRep> = (0..20).map(|i| tick(&mut node, 4.0 + i as f32 * 0.05)).collect();
        assert!(after.iter().any(moves), "{cause:?}: the fall response did not go on after the reset");
    }
}
