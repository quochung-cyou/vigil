//! Resident 1's scripted fall is what A1's Log window rests on
//! (tests/checkpoint_resume.rs header, Amendment 5): apartment 1's fall
//! latch L, found by the rule's own search (tests/common `latch_search`, the
//! search `latch_step` runs), is her fall, and the window the rule gives from
//! L ends inside the scripted night.
//!
//! Since walker delivery was descoped (2026-11-15), her walker stays out of
//! reach: she waits for it, walks without it, and falls on the walk back
//! later than the twin's night did (CAREHOME's B45 scripted-night spec:
//! about 288 s or later). The Log points therefore follow from L by rule,
//! not by value.
//!
//! `#[ignore]`, as checkpoint_resume.rs's Log window is (engineering review,
//! 2026-11-20): it builds the home and runs the showcase night at log detail
//! to her fall, once (the rule's search, on a run it then reads at L). C1
//! runs it with --ignored after the place-bounds re-measure, and phase C's
//! must-pass list names it; no verify passes --ignored.

mod common;

use common::{latch_night, latch_search, log_window};
use vigil_wing::plan::NightKind;
use vigil_wing::WingSim;

#[test]
#[ignore = "builds the home and runs the showcase night at log detail to resident 1's fall; C1 runs it with --ignored after the place-bounds re-measure (Amendment 5), and phase C's must-pass list names it"]
fn apt_1_s_fall_latches_on_the_step_a1_registered() {
    let night = latch_night();
    let (dt, night_s) = (night.dt, night.duration_s);
    let mut sim = WingSim::new(night);
    let latch = latch_search(&mut sim).expect("apartment 1's fall latch is never true on the showcase night at log detail: C1 stops (Amendment 4 (d))");
    let window = log_window(latch);
    assert!(
        window.duration_s <= night_s,
        "the Log window by rule, {:.2} s from the latch at step {latch}, ends after the scripted night's {night_s:.0} s",
        window.duration_s
    );
    // The latch is resident 1's own fall: at step L she is on the floor in apartment 1.
    let apt_1 = sim.apts.iter().position(|a| a.id == "apt-1").expect("the wing has apt-1");
    let slot = sim.apts[apt_1].slot;
    let r = sim.residents.iter().find(|r| r.slot == slot).expect("apartment 1's resident");
    assert_eq!(r.plan.profile.number, 1, "apartment 1 is resident 1's");
    assert!(matches!(r.plan.kind, NightKind::Bathroom { fall_after_m: Some(_), .. }), "her plan has the fall");
    assert!(r.on_floor(), "apartment 1's fall latch at step {latch} ({:.2} s) with resident 1 not on the floor", latch as f32 * dt);
}
