//! IMX708 pixel model: camera equation, noise, 10-bit ADC and auto-exposure.
//!
//! Camera equation (docs/PLAN.md §4.3), per native pixel, for a Lambertian
//! surface of NIR reflectance ρ under irradiance E:
//!
//!   electrons = ρ·E · T·RI(θ)/(4N²) · A_pix · t_exp · QE(λ) · λ/(hc)
//!
//! with E = I(φ)·cos α / d² for the LED (`sources`). The binned 5.6 µm pixel
//! sums its 16 native pixels (one ray sample each). It is then treated as
//! one effective pixel [D]: full well 16× native, read noise 4× native
//! (16 reads in quadrature), one 10-bit conversion.
//!
//! Noise: shot noise (Poisson on signal + dark charge), Gaussian read noise,
//! clipping at the full well, then gain and 10-bit quantisation. The gain
//! is set by an ideal, converged auto-exposure: the 99th percentile of the
//! metered pixels lands at 80% of full scale [D]. The product meters only
//! surfaces ≥ 0.8 m from the camera (`Metering::PRODUCT`) [D], so the walls
//! beside the corner mount clip instead of darkening the room; whole-frame
//! metering is kept for comparison. Exposure is fixed at 10 ms because
//! the LEDs are strobed only during it [D] (docs/PLAN.md §4.3).
//!
//! The brief does not give QE, read noise, full well or dark current; the
//! values below are [DS pending] assumptions with the reason stated, to be
//! replaced by EMVA 1288 measurements [M].

use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use rand_distr::{Distribution, Poisson, StandardNormal};
use rayon::prelude::*;

/// Planck constant, J·s, and speed of light, m/s (SI exact values).
pub const PLANCK_J_S: f64 = 6.626_070_15e-34;
pub const LIGHT_M_S: f64 = 299_792_458.0;

/// Sensor and lens parameters for the camera equation and the noise model.
#[derive(Clone, Copy, Debug)]
pub struct SensorParams {
    /// Lens transmission at 850 nm [D].
    pub lens_transmission: f64,
    /// f-number [DS].
    pub f_number: f64,
    /// Native pixel pitch, m [DS].
    pub native_pitch_m: f64,
    /// Native pixels summed per output pixel (4 × 4 = 16) [D].
    pub pixels_binned: u32,
    /// Exposure (= LED pulse), s [D].
    pub exposure_s: f64,
    /// Wavelength for QE and photon energy, m [DS: LED centroid].
    pub wavelength_m: f64,
    /// Quantum efficiency at 850 nm [DS pending].
    pub qe: f64,
    /// Read noise per native pixel, e⁻ rms [DS pending].
    pub read_noise_e: f64,
    /// Full-well capacity per native pixel, e⁻ [DS pending].
    pub full_well_e: f64,
    /// Dark current per native pixel at the assumed die temperature, e⁻/s [DS pending].
    pub dark_e_per_s: f64,
    /// ADC resolution, bits [DS: RAW10 output].
    pub adc_bits: u32,
    /// Auto-exposure: percentile metered [D] and where it lands, fraction of full scale [D].
    pub ae_percentile: f64,
    pub ae_target: f64,
}

impl SensorParams {
    /// Camera Module 3 Wide NoIR at the night settings.
    pub fn imx708_night() -> Self {
        SensorParams {
            // Multi-element plastic/glass lens with AR coating, broadband NIR [D].
            lens_transmission: 0.9,
            f_number: crate::camera::F_NUMBER,
            native_pitch_m: crate::camera::NATIVE_PITCH_M,
            pixels_binned: crate::camera::BINNING * crate::camera::BINNING,
            exposure_s: 10e-3,
            wavelength_m: crate::sources::SFH4715AS_CENTROID_M,
            // Front-illuminated small pixels reach ~0.1–0.2 at 850 nm; BSI
            // stacked pixels without NIR-enhancing structures typically
            // 0.2–0.35. The Bayer dyes are nearly transparent at 850 nm, so
            // all four sites see about the same QE. Mid-low choice: 0.25.
            qe: 0.25,
            // Modern BSI CMOS at high analogue gain: 1–3 e⁻ rms. Choice: 2.0.
            read_noise_e: 2.0,
            // ~3000 e⁻/µm² typical well density for BSI pixels × 1.96 µm².
            full_well_e: 6000.0,
            // Small BSI pixels: a few e⁻/s at 25 °C, doubling every ~6–7 K;
            // ceiling enclosure ~40 °C assumed. Choice: 10 e⁻/s (0.1 e⁻ per 10 ms).
            dark_e_per_s: 10.0,
            adc_bits: 10,
            ae_percentile: 0.99,
            ae_target: 0.8,
        }
    }

    /// Photon energy hc/λ, J.
    pub fn photon_energy_j(&self) -> f64 {
        PLANCK_J_S * LIGHT_M_S / self.wavelength_m
    }

    /// Signal electrons per watt of ρ·E·RI·A_pix (reflected irradiance times
    /// pixel area): T/(4N²) · t_exp · QE · λ/(hc), e⁻/W.
    pub fn responsivity_e_per_w(&self) -> f64 {
        self.lens_transmission / (4.0 * self.f_number * self.f_number) * self.exposure_s * self.qe
            / self.photon_energy_j()
    }

    /// Native pixel area, m².
    pub fn native_pixel_area_m2(&self) -> f64 {
        self.native_pitch_m * self.native_pitch_m
    }

    /// Full well of the binned pixel, e⁻.
    pub fn binned_full_well_e(&self) -> f64 {
        self.full_well_e * self.pixels_binned as f64
    }
    /// Read noise of the binned pixel, e⁻ rms (independent reads add in quadrature).
    pub fn binned_read_noise_e(&self) -> f64 {
        self.read_noise_e * (self.pixels_binned as f64).sqrt()
    }
    /// Mean dark charge of the binned pixel during one exposure, e⁻.
    pub fn binned_dark_e(&self) -> f64 {
        self.dark_e_per_s * self.exposure_s * self.pixels_binned as f64
    }
    /// Largest code of the ADC.
    pub fn full_scale_dn(&self) -> f64 {
        ((1u32 << self.adc_bits) - 1) as f64
    }
    /// Gain that maps the binned full well onto full scale ("1×"), DN/e⁻.
    pub fn unity_gain_dn_per_e(&self) -> f64 {
        self.full_scale_dn() / self.binned_full_well_e()
    }
}

/// A digitised frame.
#[derive(Clone, Debug)]
pub struct Exposure {
    /// Raw codes, 0 ..= 2^bits − 1, row-major.
    pub dn: Vec<u16>,
    /// Applied gain, DN/e⁻, and as a multiple of the 1× gain.
    pub gain_dn_per_e: f64,
    pub gain_x: f64,
    /// The metered percentile of the noisy, clipped electron image, e⁻.
    pub metered_e: f64,
}

/// Nearest surface the product's auto-exposure meters, m [D]. Walls within
/// reach of a corner mount are lit at grazing incidence by the co-located
/// LEDs (E ∝ 1/d³ there) and would otherwise set the exposure.
pub const ROI_MIN_RANGE_M: f64 = 0.8;

/// Which pixels the auto-exposure meters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Metering {
    /// Every pixel.
    Full,
    /// Only pixels whose surface is at least `min_range_m` from the camera
    /// (pixels with no surface have range 0 and are excluded).
    Roi { min_range_m: f64 },
}

impl Metering {
    /// The product default [D].
    pub const PRODUCT: Metering = Metering::Roi {
        min_range_m: ROI_MIN_RANGE_M,
    };

    /// Per-pixel metering mask from the range image, m.
    pub fn mask(self, range_m: &[f32]) -> Vec<bool> {
        match self {
            Metering::Full => vec![true; range_m.len()],
            Metering::Roi { min_range_m } => {
                range_m.iter().map(|&r| r as f64 >= min_range_m).collect()
            }
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Metering::Full => "full",
            Metering::Roi { .. } => "roi",
        }
    }
}

/// Turn mean signal electrons per binned pixel into a noisy 10-bit frame,
/// metering the auto-exposure on the pixels where `meter` is true.
pub fn expose(
    p: &SensorParams,
    signal_e: &[f32],
    width: usize,
    seed: u64,
    stream: u32,
    meter: &[bool],
) -> Exposure {
    digitise(p, &noisy_electrons(p, signal_e, width, seed, stream), meter)
}

/// Collected electrons per binned pixel: shot noise on signal + dark charge,
/// read noise, clipped at the full well. Deterministic for a given (`seed`,
/// `stream`): each row draws from its own ChaCha8 stream, so the result does
/// not depend on thread scheduling.
pub fn noisy_electrons(
    p: &SensorParams,
    signal_e: &[f32],
    width: usize,
    seed: u64,
    stream: u32,
) -> Vec<f32> {
    let fw = p.binned_full_well_e();
    let read = p.binned_read_noise_e();
    let dark = p.binned_dark_e();
    let mut electrons = vec![0f32; signal_e.len()];
    electrons
        .par_chunks_mut(width)
        .zip(signal_e.par_chunks(width))
        .enumerate()
        .for_each(|(row, (out, sig))| {
            let mut rng = ChaCha8Rng::seed_from_u64(seed);
            rng.set_stream(((stream as u64) << 32) | row as u64);
            for (o, &s) in out.iter_mut().zip(sig) {
                let mean = s as f64 + dark;
                let shot = if mean > 0.0 {
                    Poisson::new(mean)
                        .map(|d| d.sample(&mut rng))
                        .unwrap_or(0.0)
                } else {
                    0.0
                };
                let n: f64 = rng.sample(StandardNormal);
                *o = (shot + read * n).clamp(f64::MIN, fw) as f32;
            }
        });
    electrons
}

/// Auto-exposure and 10-bit conversion: the gain puts the metered pixels'
/// `ae_percentile` at `ae_target` of full scale (never below 1×).
pub fn digitise(p: &SensorParams, electrons: &[f32], meter: &[bool]) -> Exposure {
    let metered: Vec<f32> = electrons
        .iter()
        .zip(meter)
        .filter_map(|(&e, &m)| m.then_some(e))
        .collect();
    let metered_e = percentile(&metered, p.ae_percentile) as f64;
    let unity = p.unity_gain_dn_per_e();
    let full = p.full_scale_dn();
    let gain = if metered_e > 0.0 {
        (p.ae_target * full / metered_e).max(unity)
    } else {
        unity
    };
    let dn = electrons
        .par_iter()
        .map(|&e| (gain * e as f64).round().clamp(0.0, full) as u16)
        .collect();
    Exposure {
        dn,
        gain_dn_per_e: gain,
        gain_x: gain / unity,
        metered_e,
    }
}

/// The `q`-quantile (0..1) of `v` (nearest rank).
pub fn percentile(v: &[f32], q: f64) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    let k = ((q * (s.len() - 1) as f64).round() as usize).min(s.len() - 1);
    let (_, x, _) = s.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
    *x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photon_energy_at_850_nm_matches_plan() {
        // docs/PLAN.md §4.3: 2.337e-19 J at 850 nm.
        let p = SensorParams::imx708_night();
        assert!((p.photon_energy_j() / 2.337e-19 - 1.0).abs() < 1e-3);
    }

    #[test]
    fn auto_exposure_puts_the_99th_percentile_at_80_percent() {
        let p = SensorParams::imx708_night();
        let w = 200;
        let sig: Vec<f32> = (0..w * 100).map(|i| (i % 1000) as f32 * 2.0).collect();
        let all = vec![true; sig.len()];
        let x = expose(&p, &sig, w, 7, 0, &all);
        let dn: Vec<f32> = x.dn.iter().map(|&d| d as f32).collect();
        let p99 = percentile(&dn, 0.99) as f64;
        assert!((p99 / (0.8 * 1023.0) - 1.0).abs() < 0.01, "p99 = {p99}");
        // Same seed and stream: identical frame.
        assert_eq!(expose(&p, &sig, w, 7, 0, &all).dn, x.dn);
        assert_ne!(expose(&p, &sig, w, 7, 1, &all).dn, x.dn);
    }

    /// Bright walls 0.3 m away fill half the frame; the room is at 3 m.
    /// Whole-frame metering exposes for the walls; the ROI ignores them and
    /// puts the room's 99th percentile at 80% of full scale.
    #[test]
    fn roi_metering_excludes_near_field_pixels() {
        let mask = Metering::PRODUCT.mask(&[0.0, 0.5, 0.79, 0.8, 3.0]);
        assert_eq!(mask, vec![false, false, false, true, true]);
        assert!(Metering::Full.mask(&[0.0, 0.5]).iter().all(|&m| m));

        let p = SensorParams::imx708_night();
        let w = 100;
        let near = |i: usize| i.is_multiple_of(2);
        let range: Vec<f32> = (0..w * 100)
            .map(|i| if near(i) { 0.3 } else { 3.0 })
            .collect();
        let sig: Vec<f32> = (0..w * 100)
            .map(|i| if near(i) { 50_000.0 } else { 500.0 })
            .collect();
        let e = noisy_electrons(&p, &sig, w, 11, 0);
        let full = digitise(&p, &e, &Metering::Full.mask(&range));
        let roi = digitise(&p, &e, &Metering::PRODUCT.mask(&range));
        assert!(full.metered_e > 40_000.0 && roi.metered_e < 600.0);
        let room_dn = |x: &Exposure| {
            let v: Vec<f32> =
                x.dn.iter()
                    .enumerate()
                    .filter(|(i, _)| !near(*i))
                    .map(|(_, &d)| d as f32)
                    .collect();
            percentile(&v, 0.99) as f64
        };
        assert!(
            (room_dn(&roi) / (0.8 * 1023.0) - 1.0).abs() < 0.01,
            "{}",
            room_dn(&roi)
        );
        assert!(room_dn(&full) < 20.0, "{}", room_dn(&full));
        // The near walls then clip at full scale.
        assert!(roi.dn.iter().step_by(2).all(|&d| d == 1023));
    }

    #[test]
    fn shot_noise_variance_equals_the_mean() {
        let mut p = SensorParams::imx708_night();
        p.read_noise_e = 0.0;
        p.dark_e_per_s = 0.0;
        let w = 500;
        let sig = vec![400f32; w * 200];
        let x = expose(&p, &sig, w, 3, 0, &vec![true; sig.len()]);
        let e: Vec<f64> = x.dn.iter().map(|&d| d as f64 / x.gain_dn_per_e).collect();
        let mean = e.iter().sum::<f64>() / e.len() as f64;
        let var = e.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / e.len() as f64;
        assert!((mean / 400.0 - 1.0).abs() < 0.01, "mean {mean}");
        assert!((var / 400.0 - 1.0).abs() < 0.05, "var {var}");
    }
}
