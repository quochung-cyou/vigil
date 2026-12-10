//! The units' reference errors: the physics the calibration answers, for the
//! 200 000-pair draw (vigil_ecall_coverage) and the tests.
//!
//! Each CC1312R runs from an Epson TG2016SMN 48 MHz TCXO. Its datasheet terms
//! (`vigil_hw::radio::terms(&TCXO)`, Epson spec ver. 2.0: reflow ±1.5, temperature
//! ±0.5, load ±0.1, supply ±0.1 ppm, first-year ageing ±1.5 ppm) are drawn per unit,
//! each uniform within its limit [D: the datasheet gives limits, not distributions],
//! by the World's own generator (`draw_units`, vigil-world `pendant::draw_units`:
//! ChaCha8 seeded with seed + 20, the key first, then the pendant's terms and the
//! receiver's in `terms` order), so the draw here is the same pairs as the World's.
//!
//! Ageing beyond the first year [D]: each unit keeps the share of the datasheet's
//! limit its first-year draw gave it (a unit at +1.2 of ±1.5 ppm is at +0.8 of the
//! limit) along the limit's own curve, linear between the datasheet's points (0, 0),
//! (1, ±1.5), (3, ±2.5), (5, ±3), (10, ±5 ppm). The datasheet's points are limits
//! "estimated from reliability tests"; the curve between them is not given.
//!
//! Calibrated pairs go through the product's own code (calibration.rs): the factory
//! record, the dock's `DockCalibration` over DEMMAFC0 readings, then
//! `OffsetTracker` and `apply_correction` on every check-in. The loop is fed the
//! static terms (reflow, ageing) only; the temperature, load and supply terms are
//! taken as varying about the level the loop has absorbed by at most their datasheet
//! limits, so they stay whole in what the filter sees [D: the TCXO's frequency over
//! the room's 15-40 °C is not in the datasheet; a bench item].

use crate::calibration::{
    apply_correction, correction_for_ppm, demmafc0_reading, ppm_hz, steps_hz, DockCalibration, OffsetTracker, DEMMAFC0_NOISE_LSB,
    DISCIPLINE_RESIDUAL_PPM, DOCK_FRAMES, FACTORY_ACCURACY_PPM,
};
use crate::radio::inside_filter;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use vigil_hw::radio::{terms, TCXO};

/// The World's unit seed offset (vigil-world `pendant::UNIT_SEED`).
pub const UNIT_SEED: u64 = 20;
/// The seed offset of each pair's calibration draws (factory, discipline, noise) [D],
/// a stream of its own, so the units are the World's whatever the calibration draws.
pub const CALIBRATION_SEED: u64 = 0x4E30_3800;
pub const YEAR_S: f64 = 365.25 * 86400.0;

/// One unit's TCXO terms, ppm, in `vigil_hw::radio::terms` order.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct UnitTerms {
    pub reflow_ppm: f64,
    pub temperature_ppm: f64,
    pub load_ppm: f64,
    pub supply_ppm: f64,
    pub ageing_year1_ppm: f64,
}

/// The datasheet's ageing limit at `years`, ± ppm, linear between its points [D].
pub fn ageing_limit_ppm(years: f64) -> f64 {
    let mut prev = (0.0, 0.0);
    for &(y, a) in TCXO.ageing_ppm {
        if years <= y {
            return prev.1 + (a - prev.1) * (years - prev.0) / (y - prev.0);
        }
        prev = (y, a);
    }
    // Past the last point, the last segment's slope [D].
    let n = TCXO.ageing_ppm.len();
    let ((y0, a0), (y1, a1)) = (TCXO.ageing_ppm[n - 2], TCXO.ageing_ppm[n - 1]);
    a1 + (a1 - a0) / (y1 - y0) * (years - y1)
}

/// That limit's slope at `years` (the segment it lies on; at a point, the one before), ppm a year.
pub fn ageing_limit_rate_ppm_per_year(years: f64) -> f64 {
    let h = 1e-6;
    (ageing_limit_ppm(years) - ageing_limit_ppm(years - h)) / h
}

impl UnitTerms {
    /// Each term uniform within its ± limit, in `terms` order, as the World draws them.
    pub fn draw(rng: &mut impl Rng) -> UnitTerms {
        let mut x = [0.0; 5];
        let ts = terms(&TCXO);
        assert_eq!(ts.len(), 5, "vigil_hw::radio::terms: reflow, temperature, load, supply, first-year ageing");
        for (v, term) in x.iter_mut().zip(&ts) {
            *v = rng.gen_range(-term.ppm..=term.ppm);
        }
        UnitTerms { reflow_ppm: x[0], temperature_ppm: x[1], load_ppm: x[2], supply_ppm: x[3], ageing_year1_ppm: x[4] }
    }

    /// Ageing at `years`: the first-year draw's share of the limit, along the limit [D].
    pub fn ageing_ppm(&self, years: f64) -> f64 {
        self.ageing_year1_ppm * (ageing_limit_ppm(years) / ageing_limit_ppm(1.0))
    }

    pub fn ageing_rate_ppm_per_year(&self, years: f64) -> f64 {
        self.ageing_year1_ppm * (ageing_limit_rate_ppm_per_year(years) / ageing_limit_ppm(1.0))
    }

    /// The terms a per-unit calibration removes: reflow and ageing.
    pub fn static_ppm(&self, years: f64) -> f64 {
        self.reflow_ppm + self.ageing_ppm(years)
    }

    /// Temperature, load and supply: what stays (vigil_hw::radio::budget's calibrated_ppm).
    pub fn drift_ppm(&self) -> f64 {
        self.temperature_ppm + self.load_ppm + self.supply_ppm
    }

    /// The uncalibrated error at `years`.
    pub fn error_ppm(&self, years: f64) -> f64 {
        self.static_ppm(years) + self.drift_ppm()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Units {
    pub pendant: UnitTerms,
    pub receiver: UnitTerms,
}

impl Units {
    /// Pendant carrier minus receiver's without calibration, at `years`, Hz.
    pub fn uncalibrated_offset_hz(&self, years: f64) -> f64 {
        ppm_hz(self.pendant.error_ppm(years) - self.receiver.error_ppm(years))
    }
}

/// Seed `seed`'s pairing key and its two units: the World's draw.
pub fn draw_units(seed: u64) -> ([u8; 16], Units) {
    let mut rng = ChaCha8Rng::seed_from_u64(seed.wrapping_add(UNIT_SEED));
    let mut key = [0u8; 16];
    rng.fill(&mut key);
    let pendant = UnitTerms::draw(&mut rng);
    let receiver = UnitTerms::draw(&mut rng);
    (key, Units { pendant, receiver })
}

/// A standard normal deviate (Box-Muller).
pub fn normal(rng: &mut impl Rng) -> f64 {
    let (a, b): (f64, f64) = (rng.gen_range(f64::MIN_POSITIVE..1.0), rng.gen());
    (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
}

/// One calibrated pair at `years`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CalibratedPair {
    /// The loop's residual: the pendant's static carrier minus the receiver's after the
    /// factory record, the dock and the tracking, Hz.
    pub residual_hz: f64,
    /// What the filter sees: the residual plus the two units' temperature, load and supply terms.
    pub offset_hz: f64,
    /// Each unit's carrier against the nominal, Hz (EN 300 220-3-1 §4.2.6.2: ±2.5 kHz).
    pub pendant_tx_error_hz: f64,
    pub receiver_tx_error_hz: f64,
    /// The receiver's own residual after its discipline, ppm.
    pub receiver_residual_ppm: f64,
    /// The pendant's total correction at the end, fractFreq steps.
    pub pendant_steps: i32,
    pub dock_rounds: u32,
    pub corrections: u32,
    /// The largest |offset| over the run's last day of check-ins, Hz.
    pub worst_last_day_hz: f64,
    /// Check-ins of the run not heard (outside the filter).
    pub unheard: u32,
}

/// Calibrate `units` and track them for `track_days` up to `years`, with check-ins
/// every 10 min: the factory record (±`FACTORY_ACCURACY_PPM`), the receiver's discipline
/// (its residual uniform within ±`DISCIPLINE_RESIDUAL_PPM`, which the discipline's own
/// test holds), the dock `track_days` before `years`, then the receiver's tracker.
pub fn calibrated_pair(units: &Units, years: f64, track_days: f64, rng: &mut impl Rng) -> CalibratedPair {
    let (p, r) = (&units.pendant, &units.receiver);
    let eps_r = rng.gen_range(-DISCIPLINE_RESIDUAL_PPM..=DISCIPLINE_RESIDUAL_PPM);
    let factory_err = rng.gen_range(-FACTORY_ACCURACY_PPM..=FACTORY_ACCURACY_PPM);
    let mut steps = correction_for_ppm(p.reflow_ppm + factory_err);
    let dock_y = (years - track_days * 86400.0 / YEAR_S).max(0.0);
    let rel_hz = |steps: i32, y: f64| ppm_hz(p.static_ppm(y) - eps_r) + steps_hz(steps);
    let drift_hz = ppm_hz(p.drift_ppm() - r.drift_ppm());
    let mut dock_rounds = 0;
    for _ in 0..3 {
        dock_rounds += 1;
        let mut d = DockCalibration::new(0, steps);
        for _ in 0..DOCK_FRAMES {
            d.observe(demmafc0_reading(rel_hz(steps, dock_y), DEMMAFC0_NOISE_LSB * normal(rng)));
        }
        let res = d.result().expect("DOCK_FRAMES frames");
        steps = res.correction_steps;
        if !res.saturated {
            break;
        }
    }
    let mut tr = OffsetTracker::default();
    let n = (track_days * 144.0).round() as u32;
    let (mut worst, mut unheard) = (0.0f64, 0u32);
    for k in 0..n {
        let t = k as f64 * 600.0;
        let rel = rel_hz(steps, dock_y + t / YEAR_S);
        if inside_filter(rel + drift_hz) {
            let step = tr.observe(k + 1, true, Some(demmafc0_reading(rel, DEMMAFC0_NOISE_LSB * normal(rng))), t);
            steps = apply_correction(steps, step);
        } else {
            unheard += 1;
        }
        if k + 144 >= n {
            worst = worst.max((rel + drift_hz).abs());
        }
    }
    let residual_hz = rel_hz(steps, years);
    CalibratedPair {
        residual_hz,
        offset_hz: residual_hz + drift_hz,
        pendant_tx_error_hz: ppm_hz(p.static_ppm(years) + p.drift_ppm()) + steps_hz(steps),
        receiver_tx_error_hz: ppm_hz(eps_r + r.drift_ppm()),
        receiver_residual_ppm: eps_r,
        pendant_steps: steps,
        dock_rounds,
        corrections: tr.corrections,
        worst_last_day_hz: worst,
        unheard,
    }
}

/// The calibration stream of pair `seed`.
pub fn calibration_rng(seed: u64) -> ChaCha8Rng {
    ChaCha8Rng::seed_from_u64(seed ^ CALIBRATION_SEED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radio::offset_limit_hz;

    #[test]
    fn the_ageing_limit_is_the_datasheets_at_its_points() {
        for &(y, a) in TCXO.ageing_ppm {
            assert!((ageing_limit_ppm(y) - a).abs() < 1e-12, "{y} years");
        }
        assert_eq!(ageing_limit_ppm(0.0), 0.0);
        assert!((ageing_limit_rate_ppm_per_year(1.0) - 1.5).abs() < 1e-6);
        assert!((ageing_limit_rate_ppm_per_year(10.0) - 0.4).abs() < 1e-6);
        let u = UnitTerms { reflow_ppm: 0.0, temperature_ppm: 0.0, load_ppm: 0.0, supply_ppm: 0.0, ageing_year1_ppm: -1.2 };
        assert_eq!(u.ageing_ppm(1.0), -1.2);
        assert!((u.ageing_ppm(10.0) + 4.0).abs() < 1e-12);
    }

    #[test]
    fn the_draw_is_the_worlds_and_without_calibration_four_pairs_in_ten_are_never_heard() {
        // The first 20 000 of the 200 000 pairs (the coverage tool runs them all).
        let n = 20_000u64;
        let inside = (0..n).filter(|&s| inside_filter(draw_units(s).1.uncalibrated_offset_hz(1.0))).count() as f64 / n as f64;
        assert!((0.58..0.62).contains(&inside), "{inside}");
        // Every term within its datasheet limit.
        for s in 0..1000 {
            let (_, u) = draw_units(s);
            for t in [u.pendant, u.receiver] {
                assert!(t.reflow_ppm.abs() <= 1.5 && t.temperature_ppm.abs() <= 0.5 && t.load_ppm.abs() <= 0.1);
                assert!(t.supply_ppm.abs() <= 0.1 && t.ageing_year1_ppm.abs() <= 1.5);
            }
        }
        assert_eq!(draw_units(7), draw_units(7));
    }

    #[test]
    fn calibrated_pairs_fit_the_filter_at_year_1_and_year_10() {
        for years in [1.0, 10.0] {
            let mut worst: f64 = 0.0;
            for s in 0..300u64 {
                let (_, u) = draw_units(s);
                let c = calibrated_pair(&u, years, 20.0, &mut calibration_rng(s));
                assert!(inside_filter(c.offset_hz), "seed {s} at {years} y: {c:?}");
                assert!(c.unheard == 0, "seed {s}: {c:?}");
                worst = worst.max(c.residual_hz.abs());
            }
            assert!(worst < offset_limit_hz() - ppm_hz(1.4), "the loop leaves {worst} Hz at {years} y");
        }
    }
}
