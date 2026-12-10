//! Body-surface motion of a resting person: breathing and heartbeat.
//!
//! Physics level: kinematic surface model. The chest and abdomen are rigid
//! patches that move along their surface normal. Breathing amplitude, rate,
//! inhale fraction and heartbeat amplitude are inputs to be measured [M]
//! (respiratory belt, mock-up recordings). Tests sweep them over a range
//! instead of assuming one value.

use crate::vec3::V3;

/// Breathing pattern with slow rate variability.
#[derive(Clone, Debug)]
pub struct Breathing {
    /// Mean breathing rate, breaths per minute.
    pub rate_bpm: f64,
    /// Peak-to-peak chest excursion along the surface normal, metres.
    pub amplitude_m: f64,
    /// Fraction of each cycle spent inhaling (0..1).
    pub inhale_fraction: f64,
    /// Relative rate modulation depth (e.g. 0.05 = ±5 %).
    pub rate_variability: f64,
    /// Period of the rate modulation, seconds.
    pub variability_period_s: f64,
}

impl Breathing {
    /// Instantaneous rate, breaths per minute.
    pub fn rate_bpm_at(&self, t: f64) -> f64 {
        let w = 2.0 * core::f64::consts::PI / self.variability_period_s;
        self.rate_bpm * (1.0 + self.rate_variability * (w * t).sin())
    }

    /// Mean rate over [t0, t1], breaths per minute (exact integral of rate_bpm_at).
    pub fn mean_rate_bpm(&self, t0: f64, t1: f64) -> f64 {
        (self.cycles(t1) - self.cycles(t0)) / (t1 - t0) * 60.0
    }

    /// Number of breathing cycles completed at time t (integral of rate/60).
    pub fn cycles(&self, t: f64) -> f64 {
        let f0 = self.rate_bpm / 60.0;
        let w = 2.0 * core::f64::consts::PI / self.variability_period_s;
        f0 * (t + self.rate_variability * (1.0 - (w * t).cos()) / w)
    }

    /// Displacement along the surface normal at time t, metres, in [0, amplitude].
    /// Raised-cosine inhale then raised-cosine exhale: continuous position and velocity.
    pub fn displacement_m(&self, t: f64) -> f64 {
        self.amplitude_m * breath_waveform(self.cycles(t), self.inhale_fraction)
    }
}

/// Normalised breathing waveform in [0, 1] for a cycle count `cycles`
/// (fractional part = phase): raised-cosine inhale over `inhale_fraction` of
/// the cycle, raised-cosine exhale over the rest. Continuous position and velocity.
pub fn breath_waveform(cycles: f64, inhale_fraction: f64) -> f64 {
    let phase = cycles.rem_euclid(1.0);
    let p = inhale_fraction.clamp(0.05, 0.95);
    if phase < p {
        0.5 * (1.0 - (core::f64::consts::PI * phase / p).cos())
    } else {
        0.5 * (1.0 + (core::f64::consts::PI * (phase - p) / (1.0 - p)).cos())
    }
}

#[derive(Clone, Debug)]
pub struct Heartbeat {
    pub rate_bpm: f64,
    /// Peak-to-peak chest-wall excursion from the heartbeat, metres [M].
    pub amplitude_m: f64,
}

impl Heartbeat {
    pub fn displacement_m(&self, t: f64) -> f64 {
        0.5 * self.amplitude_m
            * (1.0 - (2.0 * core::f64::consts::PI * self.rate_bpm / 60.0 * t).cos())
    }
}

/// A resting person seen by a radar: chest and abdomen patches.
#[derive(Clone, Debug)]
pub struct RestingPerson {
    pub chest_rest: V3,
    pub abdomen_rest: V3,
    /// Unit vector of outward surface motion (up for a supine person).
    pub surface_normal: V3,
    pub breathing: Breathing,
    pub heartbeat: Heartbeat,
    /// Abdomen motion relative to chest motion (amplitude ratio, phase lag in cycles).
    pub abdomen_ratio: f64,
    pub abdomen_lag_cycles: f64,
    /// Radar cross section of each patch at 60 GHz, m^2 [M].
    pub chest_rcs_m2: f64,
    pub abdomen_rcs_m2: f64,
    /// Reflectivity factor gamma of skin/clothing (Acconeer SNR formula) [M].
    pub reflectivity: f64,
}

impl RestingPerson {
    pub fn chest_at(&self, t: f64) -> V3 {
        let d = self.breathing.displacement_m(t) + self.heartbeat.displacement_m(t);
        self.chest_rest + self.surface_normal * d
    }

    pub fn abdomen_at(&self, t: f64) -> V3 {
        let lag_s = self.abdomen_lag_cycles * 60.0 / self.breathing.rate_bpm;
        let d = self.abdomen_ratio * self.breathing.displacement_m(t - lag_s);
        self.abdomen_rest + self.surface_normal * d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(rate: f64) -> Breathing {
        Breathing {
            rate_bpm: rate,
            amplitude_m: 0.005,
            inhale_fraction: 0.4,
            rate_variability: 0.05,
            variability_period_s: 60.0,
        }
    }

    #[test]
    fn mean_rate_matches_numeric_integral() {
        let br = b(15.0);
        let (t0, t1) = (10.0, 30.0);
        let n = 200_000;
        let dt = (t1 - t0) / n as f64;
        let integral: f64 = (0..n)
            .map(|i| br.rate_bpm_at(t0 + (i as f64 + 0.5) * dt) * dt)
            .sum();
        let numeric = integral / (t1 - t0);
        assert!((br.mean_rate_bpm(t0, t1) - numeric).abs() < 1e-6);
    }

    #[test]
    fn displacement_is_bounded_and_continuous() {
        let br = b(12.0);
        let mut prev = br.displacement_m(0.0);
        for i in 1..20_000 {
            let d = br.displacement_m(i as f64 * 1e-3);
            assert!((0.0..=br.amplitude_m + 1e-12).contains(&d));
            assert!((d - prev).abs() < 1e-4, "jump at sample {i}");
            prev = d;
        }
    }
}
