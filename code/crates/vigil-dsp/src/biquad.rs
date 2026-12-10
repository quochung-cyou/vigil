//! Second-order IIR sections (Direct Form I), designed with the bilinear
//! transform as in R. Bristow-Johnson's "Audio EQ Cookbook".
//! Q = 1/sqrt(2) gives a 2nd-order Butterworth response.

#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

pub const BUTTERWORTH_Q: f64 = core::f64::consts::FRAC_1_SQRT_2;

impl Biquad {
    fn from_coeffs(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Biquad {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    /// Low-pass with cutoff `f0` (Hz) at sample rate `fs` (Hz).
    pub fn lowpass(f0: f64, fs: f64, q: f64) -> Self {
        let w0 = 2.0 * core::f64::consts::PI * f0 / fs;
        let (s, c) = w0.sin_cos();
        let alpha = s / (2.0 * q);
        Self::from_coeffs(
            (1.0 - c) / 2.0,
            1.0 - c,
            (1.0 - c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        )
    }

    /// High-pass with cutoff `f0` (Hz) at sample rate `fs` (Hz).
    pub fn highpass(f0: f64, fs: f64, q: f64) -> Self {
        let w0 = 2.0 * core::f64::consts::PI * f0 / fs;
        let (s, c) = w0.sin_cos();
        let alpha = s / (2.0 * q);
        Self::from_coeffs(
            (1.0 + c) / 2.0,
            -(1.0 + c),
            (1.0 + c) / 2.0,
            1.0 + alpha,
            -2.0 * c,
            1.0 - alpha,
        )
    }

    pub fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }

    pub fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }

    /// Magnitude of the frequency response at `f` (Hz) for sample rate `fs`.
    pub fn magnitude_at(&self, f: f64, fs: f64) -> f64 {
        let w = 2.0 * core::f64::consts::PI * f / fs;
        // H(e^{jw}) = (b0 + b1 e^{-jw} + b2 e^{-2jw}) / (1 + a1 e^{-jw} + a2 e^{-2jw})
        let (c1, s1) = (w.cos(), -w.sin());
        let (c2, s2) = ((2.0 * w).cos(), -(2.0 * w).sin());
        let nr = self.b0 + self.b1 * c1 + self.b2 * c2;
        let ni = self.b1 * s1 + self.b2 * s2;
        let dr = 1.0 + self.a1 * c1 + self.a2 * c2;
        let di = self.a1 * s1 + self.a2 * s2;
        ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt()
    }
}

/// High-pass followed by low-pass: a band-pass for slow physiological signals.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct BandPass {
    hp: Biquad,
    lp: Biquad,
}

impl BandPass {
    pub fn new(f_low: f64, f_high: f64, fs: f64) -> Self {
        BandPass {
            hp: Biquad::highpass(f_low, fs, BUTTERWORTH_Q),
            lp: Biquad::lowpass(f_high, fs, BUTTERWORTH_Q),
        }
    }

    pub fn process(&mut self, x: f64) -> f64 {
        self.lp.process(self.hp.process(x))
    }

    pub fn reset(&mut self) {
        self.hp.reset();
        self.lp.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn butterworth_is_minus_3db_at_cutoff() {
        let fs = 20.0;
        let lp = Biquad::lowpass(1.0, fs, BUTTERWORTH_Q);
        let hp = Biquad::highpass(0.1, fs, BUTTERWORTH_Q);
        let half_power = core::f64::consts::FRAC_1_SQRT_2;
        assert!((lp.magnitude_at(1.0, fs) - half_power).abs() < 1e-6);
        assert!((hp.magnitude_at(0.1, fs) - half_power).abs() < 1e-6);
        assert!((lp.magnitude_at(0.0, fs) - 1.0).abs() < 1e-9);
        assert!(hp.magnitude_at(1e-6, fs) < 1e-6);
    }

    #[test]
    fn bandpass_passes_in_band_sine() {
        let fs = 20.0;
        let mut bp = BandPass::new(0.1, 1.0, fs);
        let f = 0.3;
        let mut peak: f64 = 0.0;
        for n in 0..4000 {
            let t = n as f64 / fs;
            let y = bp.process((2.0 * core::f64::consts::PI * f * t).sin());
            if n > 2000 {
                peak = peak.max(y.abs());
            }
        }
        // 0.3 Hz sits between the 0.1 Hz and 1.0 Hz corners: close to unity gain.
        assert!(peak > 0.85 && peak < 1.05, "in-band gain {peak}");
    }
}
