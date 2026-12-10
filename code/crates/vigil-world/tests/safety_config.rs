//! The safety controller's numbers are the design's, everywhere they are written out.
//!
//! vigil-safety is no_std and cannot depend on vigil-hw, so its own tests and its
//! bring-up tool (`vigil-safety-link --check`) run on `config::DESIGN_DEFAULT`, the
//! default design's configuration written out. vigil-world builds the configuration
//! from the design (`robot_body::safety_config`), and vigil-robot's separation
//! monitor writes out the braking and reaction numbers of its stopping distance.
//! These tests hold both to vigil-hw `RobotDesign::DEFAULT`.

use vigil_hw::RobotDesign;
use vigil_world::robot_body::safety_config;

#[test]
fn vigil_safetys_written_out_config_is_the_designs() {
    assert_eq!(vigil_safety::config::DESIGN_DEFAULT, safety_config(&RobotDesign::DEFAULT));
}

#[test]
fn the_separation_monitors_stopping_numbers_are_the_designs() {
    let d = RobotDesign::DEFAULT;
    assert_eq!(vigil_robot::separation::BRAKE_DECEL_M_S2, d.max_brake as f32);
    assert_eq!(vigil_robot::separation::REACTION_S, d.reaction_time as f32);
}
