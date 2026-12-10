//! The navigator's turn and speed limits are the robot design's. The product's robot node
//! (vigil-nodes `robot.rs`) drives with `PursuitConfig::default()`, and the drive checks
//! (hardware/tools/mjcf_check.py's turn cases) take vigil-hw's `RobotDesign.max_omega` and
//! `max_speed_room` as what that navigator commands: the tightest arc at the room speed is
//! max_omega at max_speed_room. The two crates hold the numbers apart; this ties them.

use vigil_hw::RobotDesign;
use vigil_nav::PursuitConfig;

#[test]
fn the_navigators_turn_and_speed_limits_are_the_designs() {
    let (nav, design) = (PursuitConfig::default(), RobotDesign::default());
    assert_eq!(nav.max_turn_rad_s, design.max_omega as f32, "the navigator's yaw-rate cap against RobotDesign.max_omega");
    assert_eq!(nav.max_speed_m_s, design.max_speed_room as f32, "the navigator's top speed against RobotDesign.max_speed_room");
}
