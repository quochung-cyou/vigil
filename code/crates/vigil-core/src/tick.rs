//! One simulator tick, read from two records.
//!
//! The World stamps its records with its tick time, `i as f32 * dt` (raw
//! f32). Some copies of a time are on another clock:
//! - the home recording rounds it to the millisecond (vigil-wing `recorder::r3`);
//! - a frame grid is the exact decimal `t0 + i / fps`.
//!
//! So one tick can read a hair apart either way. Tick 16910 at dt = 0.01 s
//! is 169.0999908 s raw and 169.1000061 s rounded.
//!
//! The rule:
//! - Join records on one clock wherever both carry it.
//! - Where a comparison has to cross clocks, two times within
//!   [`cross_clock_slack_s`] are the same tick.

/// The f32 spacing at `t` s: the gap from `t` as an f32 to the next f32
/// away from zero.
fn f32_spacing_s(t: f64) -> f64 {
    let x = (t as f32).abs();
    (f32::from_bits(x.to_bits() + 1) - x) as f64
}

/// How far apart two records of one tick can read, s, when one is the World's
/// f32 and the other is rounded to the millisecond or is a grid's decimal.
///
/// It is half a millisecond (the rounding) plus two f32 spacings at `t`:
/// - one spacing for the f32 arithmetic. The tick sits within 0.88 of a
///   spacing of its decimal, and r3's own f32 steps can land a whole spacing
///   off past 8192 s.
/// - one more for a time on the far side of a power of two, where the spacing doubles.
///
/// Values: 0.74 ms at 1080 s (the showcase night) and 16 ms at 104 400 s
/// (the 29 h routine window). Both are well under half a 10 fps frame. The
/// sweep over every tick of that window is in vigil-wing's tests (r3 lives there).
///
/// From 65 536 s (18.2 h) the slack (16.1 ms) is wider than one 10 ms tick. So
/// there, two times within it are the same frame of a grid up to 31 fps, not
/// necessarily the same tick.
pub fn cross_clock_slack_s(t: f64) -> f64 {
    0.5e-3 + 2.0 * f32_spacing_s(t)
}

/// How far a period's tick count may read from a whole number, relative to
/// it, and still be one [D]. A period and a step reach here as f32 decimals
/// (0.2 s, 0.01 s), each within 2^-24 (6e-8) of its decimal, so a whole
/// ratio reads within about 1.2e-7 of its integer. 1e-6 allows that, and
/// refuses a period off a whole tick count by a millionth or more.
const WHOLE_TICKS_REL: f64 = 1e-6;

/// `period_s` as a whole number of ticks of `dt_s`, for a schedule kept on the
/// tick count (due when `tick % n == 0`) rather than on an f32 time. A period
/// that is not a whole number of ticks, or is shorter than one, is refused:
/// no tick count keeps it.
///
/// A rule on the f32 time cannot keep such a schedule over a night. At 12 h
/// the f32 spacing is 3.9 ms, so a tick's time and a multiple of the period
/// read several ms apart, and a fixed time tolerance either misses due ticks
/// or takes neighbours (vigil-world `robot_sensors`).
pub fn period_ticks(period_s: f64, dt_s: f64) -> Result<u64, String> {
    if !(period_s.is_finite() && dt_s.is_finite() && dt_s > 0.0) {
        return Err(format!("a period of {period_s} s in ticks of {dt_s} s"));
    }
    let ratio = period_s / dt_s;
    let n = ratio.round();
    if n < 1.0 || (ratio - n).abs() > WHOLE_TICKS_REL * n {
        return Err(format!(
            "a period of {period_s} s is {ratio} ticks of {dt_s} s, not a whole number of them"
        ));
    }
    Ok(n as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spacing_is_the_f32_ulp() {
        assert_eq!(f32_spacing_s(1.0), f32::EPSILON as f64);
        assert_eq!(f32_spacing_s(169.1), 2f64.powi(-16));
        assert_eq!(f32_spacing_s(1080.0), 2f64.powi(-13));
        assert_eq!(f32_spacing_s(-1080.0), 2f64.powi(-13));
        assert_eq!(f32_spacing_s(104_400.0), 2f64.powi(-7));
    }

    #[test]
    fn every_tick_of_a_29_hour_window_is_within_the_slack_of_its_decimal() {
        // The home's ticks, `i as f32 * 0.01` (vigil-wing sim.rs, WingSim::run),
        // against the exact decimal i / 100 a frame grid holds.
        for i in 0..10_440_000u32 {
            let raw = (i as f32 * 0.01) as f64;
            let decimal = i as f64 / 100.0;
            assert!((raw - decimal).abs() <= cross_clock_slack_s(decimal), "tick {i}: {raw} vs {decimal}");
        }
        // The two the stage-1 night check tripped on.
        assert!(16910f32 * 0.01 < 169.1f32 && 24030f32 * 0.01 < 240.3f32);
    }

    #[test]
    fn a_period_is_a_whole_number_of_ticks_or_refused() {
        // The robot's schedules at the World's step, from their f32 constants.
        let dt = 0.01f32 as f64;
        assert_eq!(period_ticks(0.2f32 as f64, dt), Ok(20));
        assert_eq!(period_ticks(1.0 / 10.0f32 as f64, dt), Ok(10));
        assert_eq!(period_ticks(0.05f32 as f64, dt), Ok(5));
        assert_eq!(period_ticks(0.01f32 as f64, dt), Ok(1));
        // Not whole, shorter than a tick, or not a period at all.
        assert!(period_ticks(0.015, dt).is_err());
        assert!(period_ticks(1.0 / 30.0, dt).is_err());
        assert!(period_ticks(0.004, dt).is_err());
        assert!(period_ticks(0.0, dt).is_err());
        assert!(period_ticks(0.2, 0.0).is_err());
        assert!(period_ticks(f64::NAN, dt).is_err());
        // A millionth off a whole count is refused.
        assert!(period_ticks(0.2 * (1.0 + 2e-6), 0.01).is_err());
    }
}
