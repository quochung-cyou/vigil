//! The home recording rounds the World's tick times to the millisecond
//! (recorder::r3). A comparison that has to cross from those copies to a raw
//! record allows vigil_core::tick::cross_clock_slack_s. This checks that the
//! slack covers every tick a home run can have.

use vigil_core::tick::cross_clock_slack_s;
use vigil_wing::recorder::r3;
use vigil_wing::sim::WingConfig;

#[test]
fn every_rounded_tick_of_a_29_hour_window_is_within_the_cross_clock_slack() {
    let dt = WingConfig::default().dt;
    let mut worst = (0.0f64, 0u32);
    for i in 0..10_440_000u32 {
        let raw = i as f32 * dt;
        let rounded = r3(raw);
        let gap = (rounded as f64 - raw as f64).abs();
        // From either side: a comparison may hold the raw time or the rounded one.
        assert!(
            gap <= cross_clock_slack_s(raw as f64) && gap <= cross_clock_slack_s(rounded as f64),
            "tick {i}: raw {raw}, rounded {rounded}"
        );
        if gap > worst.0 {
            worst = (gap, i);
        }
    }
    // The audit's measure: one f32 spacing (7.8 ms) past 65536 s.
    assert!(worst.0 >= 7.0e-3 && worst.0 <= 7.9e-3, "worst {worst:?}");
}

#[test]
fn the_slack_is_half_a_millisecond_and_change_on_the_showcase_night() {
    // An 18 min night: under 0.75 ms anywhere, far under its 0.1 s frames.
    assert!(cross_clock_slack_s(1080.0) < 0.75e-3);
    // The two fall responses of the stage-1 night: raw and rounded copies of one tick.
    for i in [16_910u32, 24_030] {
        let raw = i as f32 * WingConfig::default().dt;
        assert!(r3(raw) > raw && (r3(raw) - raw) as f64 <= cross_clock_slack_s(raw as f64));
    }
}
