//! The perception lab's jump test (#257, vigil-perception-lab `jumps`) holds a fall to the night check's bound
//! (motion.rs): the lab cannot depend on this crate, so it states the two numbers itself, and this holds them equal.

#[test]
fn the_lab_jump_test_holds_a_fall_to_the_night_checks_bound() {
    assert_eq!(vigil_perception_lab::jumps::FALL_PELVIS_SPEED_M_S, vigil_wing::motion::FALL_PELVIS_SPEED_M_S);
    assert_eq!(vigil_perception_lab::jumps::FALL_WINDOW_S, vigil_wing::motion::FALL_WINDOW_S);
}
