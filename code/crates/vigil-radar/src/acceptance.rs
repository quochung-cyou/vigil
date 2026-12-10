//! The day's acceptance test of a radar's breathing estimates against its
//! validated limit, in one place. vigil-day's check runs it on a recorded day
//! (vigil_day::check::breathing_verdicts), and the ceiling gate's selection
//! runs it on the validation estimates a candidate gate reports
//! (vigil-vitals-lab gate, constraint (b) of
//! docs/results/breathing_gate_preregistration.md section 3).
//!
//! The rule (docs/results/day_breathing_check/day-check-rule.txt, sha256 9b86dc3c…): per
//! radar source, k of n estimates are more than its limit from truth; the
//! source fails when P(Binomial(n, OUTSIDE_LOA_SHARE) ≥ k) is below
//! BREATHING_ALPHA split over the radar sources (Bonferroni).

use crate::breathing::{HEAD_VALIDATED_LOA_BPM, VALIDATED_LOA_BPM};

/// The share of estimates a 95 % limit of agreement leaves outside it, by its definition.
pub const OUTSIDE_LOA_SHARE: f64 = 0.05;
/// The breathing check's chance of failing a pipeline that performs exactly
/// at its validated limits, split over the radar sources (Bonferroni) [D].
/// The rule: docs/results/day_breathing_check/day-check-rule.txt (sha256 9b86dc3c…).
pub const BREATHING_ALPHA: f64 = 0.05;

/// The radars whose breathing estimates have a validated limit: the sources
/// the day's check splits BREATHING_ALPHA over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadarSource {
    /// The ceiling radar above the bed (`VALIDATED_LOA_BPM`).
    Ceiling,
    /// The robot's head radar (`HEAD_VALIDATED_LOA_BPM`).
    Head,
}

impl RadarSource {
    /// Every radar with a validated limit.
    pub const ALL: [RadarSource; 2] = [RadarSource::Ceiling, RadarSource::Head];

    /// Its validated limit, bpm.
    pub fn validated_loa_bpm(self) -> f32 {
        match self {
            RadarSource::Ceiling => VALIDATED_LOA_BPM,
            RadarSource::Head => HEAD_VALIDATED_LOA_BPM,
        }
    }
}

/// P(Binomial(n, p) >= x), summed exactly from x up (in log space, so a
/// small tail keeps its precision), in O(n): ln C(n, x) as the sum it always
/// was, then ln C(n, i + 1) = ln C(n, i) + ln((n − i) / (i + 1)) for each
/// later term, summed in the same order. (Until the breath-pause selection,
/// each term's ln C(n, i) was summed afresh, O(n²); the tests keep that as
/// their oracle, and the two agree within 1e-11, above that code's own error
/// floor against a compensated reference.)
pub fn binomial_upper_tail(n: usize, x: usize, p: f64) -> f64 {
    if x == 0 {
        return 1.0;
    }
    if x > n {
        return 0.0;
    }
    let (lp, lq) = (p.ln(), (1.0 - p).ln());
    let mut ln_choose = (1..=x).map(|j| ((n - x + j) as f64 / j as f64).ln()).sum::<f64>();
    let mut sum = 0.0;
    for i in x..=n {
        if i > x {
            ln_choose += ((n - i + 1) as f64 / i as f64).ln();
        }
        sum += (ln_choose + i as f64 * lp + (n - i) as f64 * lq).exp();
    }
    sum.min(1.0)
}

/// The smallest x with P(Binomial(n, p) >= x) < `threshold`, or None if no
/// x up to n has one: `(0..=n).find(...)` over [`binomial_upper_tail`], by
/// bisection on the tail, which falls as x grows (O(n log n)), with a local
/// guard ([`guarded`]).
fn first_tail_below(n: usize, p: f64, threshold: f64) -> Option<usize> {
    let below = |x: usize| binomial_upper_tail(n, x, p) < threshold;
    guarded(n, &below, bisect(n, &below))
}

/// The x where `below` turns true, by bisection, for a `below` that stays
/// true once it is (a tail that falls as x grows); None if `below(n)` is false.
fn bisect(n: usize, below: &dyn Fn(usize) -> bool) -> Option<usize> {
    if !below(n) {
        return None;
    }
    if below(0) {
        return Some(0);
    }
    // Invariant: below(hi), and !below(lo).
    let (mut lo, mut hi) = (0usize, n);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if below(mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    Some(hi)
}

/// The guard on a found x: it stands only if it is where the tail crosses
/// the threshold, evaluated afresh: below(x), and x = 0 or not below(x − 1).
/// Otherwise the linear scan `(0..=n).find(below)` answers, so the rounding
/// of a computed tail can never return an x that is not its crossing.
fn guarded(n: usize, below: &dyn Fn(usize) -> bool, found: Option<usize>) -> Option<usize> {
    match found {
        Some(x) if below(x) && (x == 0 || !below(x - 1)) => Some(x),
        None => None,
        Some(_) => (0..=n).find(|&x| below(x)),
    }
}

/// An estimate more than `loa_bpm` from truth: the one comparison the test
/// counts, in f32 as a recorded sample holds its rate and truth
/// (vigil-contract BreathingSample). A difference that is not a number is
/// not counted, as before.
pub fn outside_limit(rate_bpm: f32, truth_bpm: f32, loa_bpm: f32) -> bool {
    (rate_bpm - truth_bpm).abs() > loa_bpm
}

/// The (rate, truth) pairs and how many of them are outside `loa_bpm`: (n, k).
pub fn count_outside(pairs: impl IntoIterator<Item = (f32, f32)>, loa_bpm: f32) -> (usize, usize) {
    pairs.into_iter().fold((0, 0), |(n, k), (rate, truth)| (n + 1, k + usize::from(outside_limit(rate, truth, loa_bpm))))
}

/// The chance that a pipeline exactly at its limits leaves at least
/// `outside` of `n` estimates outside them: P(Binomial(n, OUTSIDE_LOA_SHARE) >= outside).
pub fn p_value(n: usize, outside: usize) -> f64 {
    binomial_upper_tail(n, outside, OUTSIDE_LOA_SHARE)
}

/// The p-value below which a source fails when `sources` radar sources are
/// judged together: BREATHING_ALPHA split over them (one at least).
pub fn threshold(sources: usize) -> f64 {
    BREATHING_ALPHA / sources.max(1) as f64
}

/// One source's estimates against a limit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LimitTest {
    pub n: usize,
    /// Estimates more than the limit from truth.
    pub outside: usize,
    /// P(Binomial(n, OUTSIDE_LOA_SHARE) >= outside).
    pub p_value: f64,
}

impl LimitTest {
    /// Passes at `threshold` (`threshold(sources)`).
    pub fn passes(&self, threshold: f64) -> bool {
        self.p_value >= threshold
    }
}

/// The test on (rate, truth) pairs against `loa_bpm`.
pub fn limit_test(pairs: impl IntoIterator<Item = (f32, f32)>, loa_bpm: f32) -> LimitTest {
    let (n, outside) = count_outside(pairs, loa_bpm);
    LimitTest { n, outside, p_value: p_value(n, outside) }
}

// The test's power, moved here from vigil-day check.rs with its bodies
// unchanged, so the day check (which prints it beside each source's P) and
// the breath-pause selection (docs/results/breathing_pause_preregistration.md
// section 5 (e)) share one implementation.

/// The power line (information only, not gating): the chance the check
/// fails a source whose errors are normal with this multiple of the spread
/// a 95 % limit implies (sigma = multiple x limit / 1.959964) [D: amendment 1].
pub const POWER_AT_LOA_MULTIPLE: f64 = 1.5;
/// Below this power the check says it does not test that source [D: the
/// conventional 80 % power].
pub const WEAK_POWER: f64 = 0.8;
/// z of a two-sided 95 % interval.
pub const Z_95: f64 = 1.959964;

/// erfc(x), fractional error below 1.2e-7 (Numerical Recipes in C, 2nd
/// ed., §6.2, erfcc: Chebyshev fitting).
pub fn erfc(x: f64) -> f64 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.5 * z);
    let poly = -1.26551223
        + t * (1.00002368 + t * (0.37409196 + t * (0.09678418 + t * (-0.18628806 + t * (0.27886807 + t * (-1.13520398 + t * (1.48851587 + t * (-0.82215223 + t * 0.17087277))))))));
    let r = t * (-z * z + poly).exp();
    if x >= 0.0 {
        r
    } else {
        2.0 - r
    }
}

/// The chance the breathing check fails one source of `n` estimates at
/// `threshold` when its errors are normal with `multiple` times the spread
/// its limit implies: each estimate is outside with q = P(|Z| > 1.96 /
/// multiple), and the check fails from the smallest count whose binomial
/// p-value is below the threshold.
pub fn breathing_power(n: usize, threshold: f64, multiple: f64) -> f64 {
    let q = erfc(Z_95 / multiple / std::f64::consts::SQRT_2);
    match first_tail_below(n, OUTSIDE_LOA_SHARE, threshold) {
        Some(x) => binomial_upper_tail(n, x, q),
        None => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// P(Binomial(n, p) >= x) by another route: the probabilities from
    /// P(0) = q^n by P(i + 1) = P(i) (n - i) / (i + 1) p / q, summed from x.
    fn tail_by_recurrence(n: usize, x: usize, p: f64) -> f64 {
        let q = 1.0 - p;
        let mut pmf = q.powi(n as i32);
        let mut tail = 0.0;
        for i in 0..=n {
            if i >= x {
                tail += pmf;
            }
            pmf *= (n - i) as f64 / (i + 1) as f64 * p / q;
        }
        tail
    }

    /// The tail as it was until the breath-pause selection, verbatim
    /// (O(n²): each term's ln C(n, i) summed afresh), kept as the oracle.
    fn tail_before(n: usize, x: usize, p: f64) -> f64 {
        if x == 0 {
            return 1.0;
        }
        if x > n {
            return 0.0;
        }
        let ln_choose = |k: usize| (1..=k).map(|j| ((n - k + j) as f64 / j as f64).ln()).sum::<f64>();
        let (lp, lq) = (p.ln(), (1.0 - p).ln());
        (x..=n).map(|i| (ln_choose(i) + i as f64 * lp + (n - i) as f64 * lq).exp()).sum::<f64>().min(1.0)
    }

    /// tail_before for every x of one n at once, in O(n²): its terms
    /// computed once each, as it computes them, and summed from x up in its
    /// order, so the values are its own bit for bit (the next test).
    fn tails_before(n: usize, p: f64) -> Vec<f64> {
        let ln_choose = |k: usize| (1..=k).map(|j| ((n - k + j) as f64 / j as f64).ln()).sum::<f64>();
        let (lp, lq) = (p.ln(), (1.0 - p).ln());
        let terms: Vec<f64> = (0..=n).map(|i| (ln_choose(i) + i as f64 * lp + (n - i) as f64 * lq).exp()).collect();
        (0..=n + 1)
            .map(|x| if x == 0 { 1.0 } else if x > n { 0.0 } else { terms[x..].iter().sum::<f64>().min(1.0) })
            .collect()
    }

    /// The power as it was until the breath-pause selection, on the oracle.
    fn power_before(n: usize, threshold: f64, multiple: f64) -> f64 {
        let q = erfc(Z_95 / multiple / std::f64::consts::SQRT_2);
        match (0..=n).find(|&x| tail_before(n, x, OUTSIDE_LOA_SHARE) < threshold) {
            Some(x) => tail_before(n, x, q),
            None => 0.0,
        }
    }

    #[test]
    fn the_all_x_oracle_is_the_old_tail_bit_for_bit() {
        let q = erfc(Z_95 / POWER_AT_LOA_MULTIPLE / std::f64::consts::SQRT_2);
        for n in [0usize, 1, 2, 7, 30, 267] {
            for p in [OUTSIDE_LOA_SHARE, q] {
                let all = tails_before(n, p);
                for (x, v) in all.iter().enumerate() {
                    assert_eq!(v.to_bits(), tail_before(n, x, p).to_bits(), "n {n} x {x} p {p}");
                }
            }
        }
    }

    /// The grid of n the tail is compared on.
    fn grid_ns() -> Vec<usize> {
        let mut ns: Vec<usize> = (0..=60).collect();
        ns.extend([100, 150, 200, 267, 300, 500, 750, 1000, 1500, 2000, 2500, 3000]);
        ns
    }

    /// Within 1e-11, relative (or 1e-300 absolute where both have
    /// underflowed): above the old code's own error floor, 6.17e-12 against
    /// a compensated reference (the next test), where 1e-12 was below it.
    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-11 * b.abs() || (a - b).abs() <= 1e-300
    }

    /// The O(n) tail and the bisected crossing are the old code's: over n up
    /// to 3000, every x, at p = 0.05 and at the power's q (1.5 x the limit),
    /// every tail within 1e-11 of the old one, the crossing at 0.025 and 0.05
    /// the same x everywhere, and so the power agrees too.
    #[test]
    fn the_fast_tail_crossing_and_power_are_the_old_code_s() {
        let q = erfc(Z_95 / POWER_AT_LOA_MULTIPLE / std::f64::consts::SQRT_2);
        let ns = grid_ns();
        let mut worst = 0.0f64;
        for &n in &ns {
            for p in [OUTSIDE_LOA_SHARE, q] {
                let old = tails_before(n, p);
                for (x, &b) in old.iter().enumerate() {
                    let a = binomial_upper_tail(n, x, p);
                    if b > 1e-300 {
                        worst = worst.max((a - b).abs() / b);
                    }
                    assert!(close(a, b), "n {n} x {x} p {p}: {a:e} against {b:e}");
                }
            }
            let old = tails_before(n, OUTSIDE_LOA_SHARE);
            for threshold in [threshold(RadarSource::ALL.len()), BREATHING_ALPHA] {
                let was = (0..=n).find(|&x| old[x] < threshold);
                assert_eq!(first_tail_below(n, OUTSIDE_LOA_SHARE, threshold), was, "n {n} at {threshold}");
                let now = breathing_power(n, threshold, POWER_AT_LOA_MULTIPLE);
                let before = was.map_or(0.0, |x| tails_before(n, q)[x]);
                assert!(close(now, before), "power at n {n}, {threshold}: {now:e} against {before:e}");
            }
        }
        eprintln!("largest relative difference from the old tail: {worst:e}");
        // The old power itself, on a few n (it is O(n³)).
        for n in [0usize, 7, 100, 267] {
            let two = threshold(RadarSource::ALL.len());
            assert!(close(breathing_power(n, two, POWER_AT_LOA_MULTIPLE), power_before(n, two, POWER_AT_LOA_MULTIPLE)), "n {n}");
        }
    }

    /// Every tail of the grid, new and old, against a compensated reference
    /// (Kahan sums of ln C(n, i) by the recurrence and of the tail): both
    /// within 1e-11 of it (measured: new 7.28e-12, old 6.17e-12, new against
    /// old 3.67e-12), and no crossing differs. About 5 s in a debug build,
    /// 2 s in release.
    #[test]
    fn the_tails_are_within_1e_11_of_a_compensated_reference() {
        let kahan = |xs: &mut dyn Iterator<Item = f64>| {
            let (mut s, mut c) = (0.0f64, 0.0f64);
            for x in xs {
                let y = x - c;
                let t = s + y;
                c = (t - s) - y;
                s = t;
            }
            s
        };
        let q = erfc(Z_95 / POWER_AT_LOA_MULTIPLE / std::f64::consts::SQRT_2);
        let (mut new_old, mut new_ref, mut old_ref, mut over, mut points, mut crossings_differ) = (0.0f64, 0.0f64, 0.0f64, 0usize, 0usize, 0usize);
        for n in grid_ns() {
            for p in [OUTSIDE_LOA_SHARE, q] {
                let (lp, lq) = (p.ln(), (1.0 - p).ln());
                let mut lc = vec![0.0f64; n + 1];
                let (mut s, mut c) = (0.0f64, 0.0f64);
                for i in 1..=n {
                    let y = ((n - i + 1) as f64 / i as f64).ln() - c;
                    let t = s + y;
                    c = (t - s) - y;
                    s = t;
                    lc[i] = s;
                }
                let terms: Vec<f64> = (0..=n).map(|i| (lc[i] + i as f64 * lp + (n - i) as f64 * lq).exp()).collect();
                let old = tails_before(n, p);
                for x in 1..=n {
                    let r = kahan(&mut terms[x..].iter().rev().copied()).min(1.0);
                    let (a, b) = (binomial_upper_tail(n, x, p), old[x]);
                    if r > 1e-300 {
                        points += 1;
                        let d = (a - b).abs() / r;
                        over += usize::from(d > 1e-12);
                        new_old = new_old.max(d);
                        new_ref = new_ref.max((a - r).abs() / r);
                        old_ref = old_ref.max((b - r).abs() / r);
                    }
                }
            }
            let old = tails_before(n, OUTSIDE_LOA_SHARE);
            for threshold in [threshold(RadarSource::ALL.len()), BREATHING_ALPHA] {
                crossings_differ += usize::from(first_tail_below(n, OUTSIDE_LOA_SHARE, threshold) != (0..=n).find(|&x| old[x] < threshold));
            }
        }
        eprintln!("tails compared: {points}; new against old, worst relative {new_old:e}, above 1e-12 at {over}; against the compensated reference: new worst {new_ref:e}, old worst {old_ref:e}; crossings that differ: {crossings_differ}");
        assert!(new_ref <= 1e-11 && old_ref <= 1e-11 && new_old <= 1e-11, "{new_ref:e} {old_ref:e} {new_old:e}");
        assert_eq!(crossings_differ, 0);
    }

    /// The bisection's guard: a found x stands only where the tail crosses
    /// the threshold; anywhere else the linear scan answers. Exercised with
    /// found values that are not the crossing, on a tail with a known one.
    #[test]
    fn the_crossing_guard_falls_back_to_the_scan_off_the_crossing() {
        let tails = [1.0, 0.9, 0.5, 0.2, 0.04, 0.01, 0.001, 0.0];
        let below = |x: usize| tails[x] < 0.05;
        let n = tails.len() - 1;
        assert_eq!(bisect(n, &below), Some(4));
        assert_eq!(guarded(n, &below, Some(4)), Some(4), "the crossing stands");
        for wrong in [Some(0), Some(2), Some(5), Some(7)] {
            assert_eq!(guarded(n, &below, wrong), Some(4), "{wrong:?} is not the crossing: the scan answers");
        }
        assert_eq!(guarded(n, &below, None), None);
        // x = 0: it stands when the tail starts below the threshold.
        let all_below = |_: usize| true;
        assert_eq!((bisect(3, &all_below), guarded(3, &all_below, Some(0))), (Some(0), Some(0)));
        // A tail that rises again (not one the binomial gives): the guard keeps a local crossing.
        let bumpy = [1.0, 0.01, 0.5, 0.01];
        let b = |x: usize| bumpy[x] < 0.05;
        let found = bisect(3, &b);
        assert!(found.is_some_and(|x| b(x) && (x == 0 || !b(x - 1))), "{found:?}");
        assert_eq!(guarded(3, &b, Some(3)), Some(3), "a local crossing stands");
        assert_eq!(guarded(3, &b, Some(2)), Some(1), "off any crossing: the scan's first");
    }

    /// At the breath-pause selection's sizes the power is cheap: n = 50,000
    /// in well under a second (the old code needed days).
    #[test]
    fn the_power_at_fifty_thousand_takes_well_under_a_second() {
        let two = threshold(RadarSource::ALL.len());
        let t = std::time::Instant::now();
        let power = breathing_power(50_000, two, POWER_AT_LOA_MULTIPLE);
        let p = p_value(50_000, 2_600);
        let s = t.elapsed().as_secs_f64();
        eprintln!("n = 50,000: power {power:.6}, P(>= 2600) {p:.4}, in {s:.3} s");
        assert!(s < 1.0, "{s} s");
        assert!(power > 0.999 && (0.0..=1.0).contains(&p), "{power} {p}");
    }

    #[test]
    fn the_tail_on_exact_values_and_ledger_n_36_s_own_figures() {
        // P(Bin(7, 0.05) >= 2) = 1 - 0.95^7 - 7 x 0.05 x 0.95^6.
        let want = 1.0 - 0.95f64.powi(7) - 7.0 * 0.05 * 0.95f64.powi(6);
        assert!((binomial_upper_tail(7, 2, 0.05) - want).abs() < 1e-12);
        assert_eq!((binomial_upper_tail(7, 0, 0.05), binomial_upper_tail(7, 8, 0.05)), (1.0, 0.0));
        for (n, x) in [(267, 25), (253, 19), (267, 13), (2_000, 120), (300, 0), (300, 300)] {
            let (a, b) = (binomial_upper_tail(n, x, OUTSIDE_LOA_SHARE), tail_by_recurrence(n, x, OUTSIDE_LOA_SHARE));
            assert!((a - b).abs() < 1e-12, "P(Bin({n}, 0.05) >= {x}): {a} against {b}");
        }
        // N-36: the day at e3142b04, 25 of 267 outside, printed P = 0.002, fails below 0.025;
        // fed70bf's day, 19 of 253, printed P = 0.052, passes.
        let two = threshold(RadarSource::ALL.len());
        let e3142b04 = LimitTest { n: 267, outside: 25, p_value: p_value(267, 25) };
        assert_eq!(format!("{:.3}", e3142b04.p_value), "0.002");
        assert!(!e3142b04.passes(two));
        let fed70bf = LimitTest { n: 253, outside: 19, p_value: p_value(253, 19) };
        assert_eq!(format!("{:.3}", fed70bf.p_value), "0.052");
        assert!(fed70bf.passes(two));
    }

    /// Either side of 0.025 at n = 267: the largest count that passes and the
    /// next one, which fails.
    #[test]
    fn a_count_either_side_of_the_threshold() {
        let two = threshold(RadarSource::ALL.len());
        let k = (0..=267).find(|&k| tail_by_recurrence(267, k, OUTSIDE_LOA_SHARE) < two).expect("a failing count");
        assert!(k > 13 && k < 25, "{k}");
        let pass = p_value(267, k - 1);
        let fail = p_value(267, k);
        assert!(pass >= two && fail < two, "k {k}: {pass} {fail}");
        let pairs = |outside: usize| (0..267).map(move |i| (if i < outside { 20.0f32 } else { 15.5 }, 15.0f32));
        assert!(limit_test(pairs(k - 1), 4.0).passes(two));
        assert!(!limit_test(pairs(k), 4.0).passes(two));
        assert_eq!(limit_test(pairs(k), 4.0), LimitTest { n: 267, outside: k, p_value: fail });
    }

    #[test]
    fn the_comparison_is_in_f32_and_strict() {
        assert!(!outside_limit(19.0, 15.0, 4.0), "exactly at the limit is within it");
        assert!(outside_limit(f32::from_bits(19.0f32.to_bits() + 1), 15.0, 4.0), "the next f32 above is outside");
        assert!(!outside_limit(f32::NAN, 15.0, 4.0), "a difference that is not a number is not counted");
        assert_eq!(count_outside([(19.0, 15.0), (10.9, 15.0), (11.0, 15.0)], 4.0), (3, 1));
    }

    /// The power line, moved here from vigil-day, gives the day check's own
    /// printed figures (the 90215ebe day: "ceiling nodes: power 1.00" at
    /// n = 267, "robot head radar: power 0.13" at n = 7), and its normal tail
    /// is two-sided 5 % at Z_95.
    #[test]
    fn the_power_line_gives_the_day_check_s_own_figures() {
        let two = threshold(RadarSource::ALL.len());
        assert_eq!(format!("{:.2}", breathing_power(267, two, POWER_AT_LOA_MULTIPLE)), "1.00");
        assert_eq!(format!("{:.2}", breathing_power(7, two, POWER_AT_LOA_MULTIPLE)), "0.13");
        assert!(breathing_power(7, two, POWER_AT_LOA_MULTIPLE) < WEAK_POWER);
        assert!((erfc(Z_95 / std::f64::consts::SQRT_2) - 0.05).abs() < 1e-6);
        assert_eq!(breathing_power(0, two, POWER_AT_LOA_MULTIPLE), 0.0, "no estimate: nothing can fail");
        // The same day's ceiling line, "23/267 outside 4.1 bpm … = 0.008, fails below 0.025", and its robot line (0/7, 1.000).
        let day = LimitTest { n: 267, outside: 23, p_value: p_value(267, 23) };
        assert_eq!(format!("{:.3}", day.p_value), "0.008");
        assert!(!day.passes(two));
        assert_eq!(format!("{:.3}", p_value(7, 0)), "1.000");
    }

    #[test]
    fn alpha_is_split_over_the_radars_with_a_validated_limit() {
        assert_eq!(RadarSource::ALL, [RadarSource::Ceiling, RadarSource::Head]);
        assert_eq!(threshold(RadarSource::ALL.len()), 0.025);
        assert_eq!(threshold(1), BREATHING_ALPHA);
        assert_eq!(threshold(0), BREATHING_ALPHA, "no source: the whole alpha");
        assert_eq!(RadarSource::Ceiling.validated_loa_bpm(), VALIDATED_LOA_BPM);
        assert_eq!(RadarSource::Head.validated_loa_bpm(), HEAD_VALIDATED_LOA_BPM);
    }
}
