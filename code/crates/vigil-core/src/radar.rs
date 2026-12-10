//! A121-class 60 GHz pulsed coherent radar: configuration, frame format and
//! the datasheet constants that both the simulator and the product use.
//!
//! Sources (official Acconeer material, saved under reference/datasheets/acconeer):
//! - A121 datasheet v1.8 (2025-02-03), Table 8 (RF), Table 10 (radial resolution),
//!   Table 11 (base radar loop gain, HWAAS = 1).
//! - Acconeer docs (github.com/acconeer/acconeer-python-exploration, docs/):
//!   carrier 60.5 GHz; distance point spacing "~ 2.5 mm";
//!   SNR = RLG * sigma * gamma / d^4; RLG and SNR scale linearly with HWAAS.

use crate::iq::Iq;
use crate::time::Nanos;
use serde::{Deserialize, Serialize};

/// Carrier frequency of every Acconeer wavelet (docs: pcr_tech/overview.rst).
pub const CARRIER_HZ: f64 = 60.5e9;

/// Free-space wavelength at the carrier, metres.
pub fn wavelength_m() -> f64 {
    crate::SPEED_OF_LIGHT / CARRIER_HZ
}

/// Distance between neighbouring range points ("~ 2.5 mm", docs:
/// radar_data_and_control/common/measurement_range.rst).
pub const POINT_SPACING_M: f64 = 2.5e-3;

/// The fastest chest-surface breathing speed of an AWAKE person, m/s
/// [D, physiological]: the respiration model's maximum, rounded up to
/// 0.1 mm/s, over a 768-case sweep. The sweep covers 12 population profiles,
/// each at its own excursion and at the wing's (5 mm; 6 mm at 22 /min); the
/// rates 12, 16, 20 and 22 /min; awake and asleep; and the four lying
/// positions. Coughs, body movements and speech are excluded as motion. The
/// surface speed is sampled every millisecond, finer than any radar frame, so
/// the constant holds for every frame rate (a frame-to-frame speed can only
/// be lower). The maximum is 49.80 mm/s (0.0499 is it rounded up), at
/// 22 /min (a population profile, supine; vigil-world
/// tests/head_radar_gate.rs derives and holds it); the awake p99 is 37.0 mm/s.
///
/// It covers awake breathing only. Asleep the model breathes faster (arousal
/// and recovery breaths): p99 110.6 mm/s, max 156.6 mm/s at the same sampling
/// (74.1 and 107.4 mm/s frame to frame at 20 Hz). A radar sees its
/// projection on the beam, so a sensor's motion limit must clear this times
/// the beam's share of the chest's motion. The head radar's phase limit at
/// its 20 Hz (`head_radar_config`; λ/4 per frame, 24.8 mm/s, 19.8 mm/s with
/// `RADIAL_SPEED_MARGIN`) does not clear it for a square view, a stated
/// limit; 80 Hz would (79.3 mm/s), and was validated and not adopted
/// (docs/results/head_radar_vitals.md).
pub const BREATHING_PEAK_SURFACE_SPEED_M_S: f64 = 0.0499;

/// Sensor profile: sets the transmitted pulse length and therefore the radial
/// resolution and the loop gain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Profile {
    P1,
    P2,
    P3,
    P4,
    P5,
}

impl Profile {
    /// Radial resolution, FWHM of power, typical mean at 25 °C, metres
    /// (datasheet Table 10).
    pub fn radial_resolution_fwhm_m(self) -> f64 {
        match self {
            Profile::P1 => 0.030,
            Profile::P2 => 0.055,
            Profile::P3 => 0.089,
            Profile::P4 => 0.129,
            Profile::P5 => 0.222,
        }
    }

    /// Base radar loop gain (HWAAS = 1), typical mean at 25 °C, dB
    /// (datasheet Table 11).
    pub fn base_rlg_db_25c(self) -> f64 {
        match self {
            Profile::P1 => 11.0,
            Profile::P2 => 13.0,
            Profile::P3 => 19.0,
            Profile::P4 => 20.0,
            Profile::P5 => 22.0,
        }
    }

    /// Distance accuracy, typical std over units at 25 °C, metres
    /// (datasheet Table 9).
    pub fn distance_accuracy_std_m(self) -> f64 {
        match self {
            Profile::P1 => 2.67e-3,
            Profile::P2 => 3.45e-3,
            Profile::P3 => 2.83e-3,
            Profile::P4 => 3.38e-3,
            Profile::P5 => 5.05e-3,
        }
    }
}

/// TX half-power beam widths, typical, degrees (datasheet Table 8,
/// "based on simulation").
pub const HPBW_E_PLANE_DEG: f64 = 53.0;
pub const HPBW_H_PLANE_DEG: f64 = 65.0;

/// The robot's head radar's measuring range, start and end, m: the breathing
/// reference application's start 0.3 m, its end extended to 2.0 m as Acconeer
/// does for the 2 m test (`RadarConfig::breathing_default`) [DS; D for 2.0].
/// What the World configures the head radar with, and where the mission
/// stops the robot to measure from.
pub const HEAD_RADAR_RANGE_M: (f64, f64) = (0.3, 2.0);

/// The robot's head radar's configuration: the breathing defaults over
/// `HEAD_RADAR_RANGE_M`. The World configures the head radar with it, and the
/// mission reads its frame rate (`radial_speed_limit_m_s`).
///
/// 20 Hz frames follow 19.8 mm/s along the beam (with `RADIAL_SPEED_MARGIN`),
/// under the awake breathing peak square on (`BREATHING_PEAK_SURFACE_SPEED_M_S`):
/// a stated limit. 80 Hz frames of 8 sweeps at 800 Hz follow it, and were
/// validated against these in the vitals lab's head-radar validation
/// (docs/results/head_radar_vitals.md): better for the fastest breathers and
/// as accurate once gated, but their rate estimates came out biased low
/// before any gate (cause not found; their phase slips per second are the
/// same), so their validation chose a stricter gate that reports less often,
/// and they were not adopted.
///
/// Its sweep (992 µs by `RadarConfig::a121_timing`) fills 99 % of the 1 kHz
/// sweep period, on a model Acconeer calls approximate. Bench item: on a real
/// A121 at this configuration, read the session's Metadata.max_sweep_rate
/// and the achieved frame rate; it passes when 20 Hz frames of 16 sweeps at
/// 1 kHz are held.
pub fn head_radar_config() -> RadarConfig {
    RadarConfig::breathing_default(HEAD_RADAR_RANGE_M.0, HEAD_RADAR_RANGE_M.1)
}

/// The ceiling radar's measuring range, start and end, m: the breathing
/// reference application's start 0.3 m, its end extended to cover a bed
/// under a 2.4 m ceiling [D].
pub const CEILING_RADAR_RANGE_M: (f64, f64) = (0.3, 2.6);

/// The ceiling radar's sweep rate, Hz (ledger D-29; the rule fixed before any
/// run in docs/results/ceiling_radar_config_preregistration.md, candidate A1):
/// the breathing defaults' 39-point HWAAS-32 sweep takes 1333.5 µs by
/// `RadarConfig::a121_timing`, which overran the defaults' 1 kHz sweep
/// period; at 650 Hz it fills 86.7 % of its 1538.5 µs period, under that
/// rule's 90 % margin on a model Acconeer calls approximate. The highest
/// 50 Hz step under the margin; nothing else changes, so the SNR per sweep,
/// per frame and over the analysis window stay as they were.
pub const CEILING_SWEEP_RATE_HZ: f64 = 650.0;

/// The ceiling radar's configuration: the breathing defaults over
/// `CEILING_RADAR_RANGE_M` at `CEILING_SWEEP_RATE_HZ`. The World, vigil-day,
/// the vitals lab, the published radar config and xm125d configure the
/// ceiling radar with it.
///
/// Bench item (open: no hardware): on a real XM125 at this configuration,
/// read the session's Metadata.max_sweep_rate (pass: ≥ 650 Hz) and
/// high_speed_mode (pass: 1), and the achieved frame rate (pass: 20 Hz held).
pub fn ceiling_radar_config() -> RadarConfig {
    RadarConfig { sweep_rate_hz: CEILING_SWEEP_RATE_HZ, ..RadarConfig::breathing_default(CEILING_RADAR_RANGE_M.0, CEILING_RADAR_RANGE_M.1) }
}

/// Acconeer's A121 timing model (docs.acconeer.com,
/// radar_data_and_control/a121/timing; "approximate, not guaranteed, and may
/// change over RSS releases"), at PRF 15.6 MHz, the default and what Vigil
/// runs (vigil-xm125 `PRF_15_6_MHZ`), µs per profile 1..5:
/// τ_sample (Table 4) and τ_point overhead (Table 5).
const A121_SAMPLE_US_PRF_15_6: [f64; 5] = [1.795, 1.344, 1.026, 1.026, 1.026];
const A121_POINT_OVERHEAD_US_PRF_15_6: [f64; 5] = [2.102, 1.612, 1.282, 1.282, 1.282];
/// Fixed overheads in high speed mode, µs (Table 7: C_subsweep, C_s, C_f).
/// High speed mode holds for one subsweep, continuous sweep mode off, READY
/// between sweeps and profiles 3–5 (the exptool API's defaults).
const A121_HSM_OVERHEAD_US: (f64, f64, f64) = (0.0, 0.0, 36.0);
/// Normal-mode fixed overheads, µs (Table 7), for profiles 1–2.
const A121_NORMAL_OVERHEAD_US: (f64, f64, f64) = (22.0, 10.0, 4.0);
/// Transition from the inter-frame idle state DEEP_SLEEP (the exptool
/// default) to READY, the inter-sweep idle state, µs (Table 6).
const A121_DEEP_SLEEP_TO_READY_US: f64 = 670.0;
/// The sensor's sample buffer: points × sweeps per frame at most this many
/// complex samples (radar_data_and_control/a121/sweeps_and_frames).
pub const A121_BUFFER_SAMPLES: usize = 4095;

/// How a configuration fits the A121's timing (`RadarConfig::a121_timing`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct A121Timing {
    /// τ_s, one sweep's duration, s (Eq. 7 and 8).
    pub sweep_s: f64,
    /// T_s, the sweep period at the configured sweep rate, s (Eq. 9).
    pub sweep_period_s: f64,
    /// τ_f, one frame's duration, s (Eq. 10).
    pub frame_s: f64,
    /// T_f, the frame period at the configured frame rate, s (Eq. 11).
    pub frame_period_s: f64,
    /// Complex samples per frame against `A121_BUFFER_SAMPLES`.
    pub samples: usize,
}

impl A121Timing {
    /// The sweep fits its period, the frame its period, and the frame the buffer.
    pub fn fits(&self) -> bool {
        self.sweep_s <= self.sweep_period_s && self.frame_s <= self.frame_period_s && self.samples <= A121_BUFFER_SAMPLES
    }
}

/// Share of the phase method's limit a measured surface may use, the rest
/// being noise headroom [D].
pub const RADIAL_SPEED_MARGIN: f64 = 0.8;

/// The fastest radial motion the phase method follows at `cfg`'s frame rate,
/// with its margin, m/s: a quarter wavelength per frame (the phase advances
/// 4π d / λ, so a step past λ/4 aliases), × `RADIAL_SPEED_MARGIN`.
pub fn radial_speed_limit_m_s(cfg: &RadarConfig) -> f64 {
    wavelength_m() / 4.0 * cfg.frame_rate_hz * RADIAL_SPEED_MARGIN
}

/// Configuration of a sparse-IQ measurement, following the Acconeer
/// SensorConfig / SubsweepConfig fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RadarConfig {
    pub profile: Profile,
    /// Hardware accelerated average samples (1..=511).
    pub hwaas: u16,
    /// First range point, in units of POINT_SPACING_M.
    pub start_point: i32,
    pub num_points: u16,
    /// Spacing between measured points, in units of POINT_SPACING_M.
    pub step_length: u16,
    pub sweeps_per_frame: u16,
    /// Rate of sweeps inside one frame, Hz.
    pub sweep_rate_hz: f64,
    pub frame_rate_hz: f64,
}

impl RadarConfig {
    /// Breathing reference application defaults (Acconeer docs, applications/a121/breathing):
    /// start 0.3 m, end 1.5 m, HWAAS 32, profile 3, 20 Hz frames, 16 sweeps per frame.
    /// Step length is our choice [D]: 24 points = 60 mm, below the 89 mm FWHM of profile 3.
    /// `end_m` lets the caller extend the range, as Acconeer does for the 2 m test.
    pub fn breathing_default(start_m: f64, end_m: f64) -> Self {
        let step_length = 24u16;
        let start_point = (start_m / POINT_SPACING_M).round() as i32;
        let span_points = ((end_m - start_m) / POINT_SPACING_M).round() as i32;
        let num_points = (span_points / step_length as i32 + 1).max(1) as u16;
        RadarConfig {
            profile: Profile::P3,
            hwaas: 32,
            start_point,
            num_points,
            step_length,
            sweeps_per_frame: 16,
            sweep_rate_hz: 1000.0,
            frame_rate_hz: 20.0,
        }
    }

    /// Range of point `k`, metres.
    pub fn point_distance_m(&self, k: usize) -> f64 {
        (self.start_point as f64 + (k as f64) * self.step_length as f64) * POINT_SPACING_M
    }

    pub fn frame_period(&self) -> Nanos {
        Nanos::from_secs_f64(1.0 / self.frame_rate_hz)
    }

    /// The configuration against Acconeer's A121 timing model (one subsweep,
    /// PRF 15.6 MHz, DEEP_SLEEP between frames, READY between sweeps): Eq. 6
    /// τ_point = HWAAS·τ_sample + τ_point overhead; Eq. 7 τ_subsweep =
    /// points·τ_point + 3·τ_sample + C_subsweep; Eq. 8 τ_s = τ_subsweep + C_s
    /// (READY to READY takes no time); Eq. 10 τ_f = τ_F→S + (N_s − 1)·T_s +
    /// τ_s + C_f.
    pub fn a121_timing(&self) -> A121Timing {
        let p = match self.profile {
            Profile::P1 => 0,
            Profile::P2 => 1,
            Profile::P3 => 2,
            Profile::P4 => 3,
            Profile::P5 => 4,
        };
        let (c_subsweep, c_s, c_f) = if p >= 2 { A121_HSM_OVERHEAD_US } else { A121_NORMAL_OVERHEAD_US };
        let sample = A121_SAMPLE_US_PRF_15_6[p];
        let point = self.hwaas as f64 * sample + A121_POINT_OVERHEAD_US_PRF_15_6[p];
        let sweep_us = self.num_points as f64 * point + 3.0 * sample + c_subsweep + c_s;
        let sweep_period_us = 1e6 / self.sweep_rate_hz;
        let frame_us = A121_DEEP_SLEEP_TO_READY_US + (self.sweeps_per_frame as f64 - 1.0) * sweep_period_us + sweep_us + c_f;
        A121Timing {
            sweep_s: sweep_us * 1e-6,
            sweep_period_s: sweep_period_us * 1e-6,
            frame_s: frame_us * 1e-6,
            frame_period_s: 1.0 / self.frame_rate_hz,
            samples: self.num_points as usize * self.sweeps_per_frame as usize,
        }
    }

    /// Share of an 8N1 serial line (the XM125's UART) the frame stream takes
    /// at `baud`, with `header_bytes` per result header: 4 bytes per complex
    /// sample (two i16), 10 bits on the line per byte. The one formula
    /// vigil-xm125's session and the vitals lab's feasibility table use.
    pub fn uart_link_load(&self, baud: u32, header_bytes: f64) -> f64 {
        uart_link_load(self.num_points as usize * self.sweeps_per_frame as usize, self.frame_rate_hz, baud, header_bytes)
    }
}

/// [`RadarConfig::uart_link_load`] from the complex samples per frame and the frame rate.
pub fn uart_link_load(samples_per_frame: usize, frame_rate_hz: f64, baud: u32, header_bytes: f64) -> f64 {
    (header_bytes + 4.0 * samples_per_frame as f64) * frame_rate_hz * 10.0 / baud as f64
}

/// One radar frame: `sweeps_per_frame` sweeps, each with `num_points` IQ samples.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RadarFrame {
    pub t: Nanos,
    pub seq: u64,
    pub num_points: u16,
    /// Row-major [sweep][point].
    pub iq: Vec<Iq>,
}

impl RadarFrame {
    pub fn sweeps(&self) -> usize {
        if self.num_points == 0 {
            0
        } else {
            self.iq.len() / self.num_points as usize
        }
    }

    pub fn sample(&self, sweep: usize, point: usize) -> Iq {
        self.iq[sweep * self.num_points as usize + point]
    }

    /// Coherent mean over the sweeps of the frame, per point.
    pub fn mean_sweep(&self) -> Vec<Iq> {
        let n = self.num_points as usize;
        let s = self.sweeps();
        let mut out = vec![Iq::ZERO; n];
        for sw in 0..s {
            for (k, o) in out.iter_mut().enumerate() {
                *o = *o + self.sample(sw, k);
            }
        }
        let inv = 1.0 / s.max(1) as f32;
        out.iter().map(|z| z.scale(inv)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wavelength_is_about_5mm() {
        let l = wavelength_m();
        assert!((l - 4.955e-3).abs() < 1e-5, "lambda = {l}");
    }

    #[test]
    fn breathing_default_covers_range() {
        let c = RadarConfig::breathing_default(0.3, 1.5);
        assert!((c.point_distance_m(0) - 0.3).abs() < 1e-9);
        let last = c.point_distance_m(c.num_points as usize - 1);
        assert!((1.44..=1.5 + 1e-9).contains(&last), "last point {last}");
    }

    /// Acconeer's timing model, worked by hand from its tables for the head
    /// radar (P3, HWAAS 32, 29 points, high speed mode): τ_point = 32 × 1.026 +
    /// 1.282 = 34.114 µs; τ_s = 29 × 34.114 + 3 × 1.026 = 992.384 µs, 99.2 % of
    /// the 1000 µs sweep period (a stated risk on an approximate model: the
    /// bench item at `head_radar_config`); τ_f = 670 + 15 × 1000 + 992.384 +
    /// 36 = 16 698.4 µs within the 50 ms frame period; 464 samples.
    #[test]
    fn the_head_radar_fits_the_a121_timing_model_with_its_sweep_at_99_percent() {
        let t = head_radar_config().a121_timing();
        assert!((t.sweep_s - 992.384e-6).abs() < 1e-9, "{t:?}");
        assert!((t.frame_s - 16_698.384e-6).abs() < 1e-9, "{t:?}");
        assert_eq!(t.samples, 464);
        assert!(t.fits(), "{t:?}");
        assert!(t.sweep_s / t.sweep_period_s > 0.99, "the stated risk is a 99 % fill: {t:?}");
    }

    /// The validated alternative (docs/results/head_radar_vitals.md): 8 sweeps
    /// at 800 Hz in 80 Hz frames, τ_f = 670 + 7 × 1250 + 992.384 + 36 =
    /// 10 448.4 µs of 12.5 ms. With 16 sweeps a frame takes 16.7 ms, so the
    /// A121 tops out near 60 Hz, short of the 63 Hz the awake peak needs.
    #[test]
    fn eighty_hz_needs_eight_sweeps_by_the_timing_model() {
        let fast = RadarConfig { sweeps_per_frame: 8, sweep_rate_hz: 800.0, frame_rate_hz: 80.0, ..head_radar_config() };
        let t = fast.a121_timing();
        assert!((t.frame_s - 10_448.384e-6).abs() < 1e-9 && t.fits(), "{t:?}");
        let sixteen = RadarConfig { sweeps_per_frame: 16, sweep_rate_hz: 1000.0, ..fast }.a121_timing();
        assert!(1.0 / sixteen.frame_s < 60.0, "{sixteen:?}");
    }

    /// The head radar's phase limit is under the awake breathing peak square
    /// on: a stated limit. Following the peak with the 1.25 headroom inside
    /// the margin needs 63 Hz; 80 Hz would.
    #[test]
    fn the_head_radar_phase_limit_is_under_the_awake_peak_square_on() {
        let head = head_radar_config();
        assert!((radial_speed_limit_m_s(&head) - 0.0198).abs() < 5e-5);
        assert!(radial_speed_limit_m_s(&head) < BREATHING_PEAK_SURFACE_SPEED_M_S);
        let need = 1.25 * BREATHING_PEAK_SURFACE_SPEED_M_S;
        let f_min = need / (wavelength_m() / 4.0 * RADIAL_SPEED_MARGIN);
        assert!((62.0..64.0).contains(&f_min) && f_min > head.frame_rate_hz, "{f_min}");
        assert!(radial_speed_limit_m_s(&RadarConfig { frame_rate_hz: 80.0, ..head }) >= need);
    }

    /// [D-29] The ceiling radar's configuration, as the World, vigil-day, the
    /// vitals lab, the published radar config and xm125d set it
    /// (`ceiling_radar_config`), runs on the A121 by Acconeer's timing model.
    /// It overran at the breathing defaults' 1 kHz sweep rate (1333.5 µs
    /// against 1000 µs); closed by the sweep rate the pre-registered rule
    /// chose (docs/results/ceiling_radar_config_preregistration.md, A1).
    #[test]
    fn audit_d_29_the_ceiling_configuration_runs_on_the_a121() {
        let t = ceiling_radar_config().a121_timing();
        assert!(t.fits(), "sweep {:.1} µs in a {:.1} µs period, frame {:.2} ms in {:.2} ms", t.sweep_s * 1e6, t.sweep_period_s * 1e6, t.frame_s * 1e3, t.frame_period_s * 1e3);
    }

    /// The pre-registration's A1, worked by hand from Acconeer's tables: the
    /// same 39-point HWAAS-32 profile-3 sweep, τ_s = 39 × 34.114 + 3 × 1.026
    /// = 1333.524 µs, in a 1538.46 µs period at 650 Hz (86.7 %, under the
    /// rule's 90 %); τ_f = 670 + 15 × 1538.46 + 1333.524 + 36 = 25 116.4 µs
    /// within the 50 ms frame period; 624 samples; 58 % of a 921 600 baud link
    /// with vigil-xm125's 160 B result header (the rule's limit is 80 %).
    /// Only the sweep rate differs from the breathing defaults.
    #[test]
    fn the_ceiling_configuration_is_the_breathing_defaults_at_650_hz() {
        let c = ceiling_radar_config();
        assert_eq!(c, RadarConfig { sweep_rate_hz: 650.0, ..RadarConfig::breathing_default(0.3, 2.6) });
        let t = c.a121_timing();
        assert!((t.sweep_s - 1333.524e-6).abs() < 1e-9, "{t:?}");
        assert!((t.sweep_s / t.sweep_period_s - 0.8668).abs() < 1e-4 && t.sweep_s / t.sweep_period_s <= 0.9, "{t:?}");
        let frame_us = 670.0 + 15.0 * 1e6 / 650.0 + 1333.524 + 36.0;
        assert!((t.frame_s - frame_us * 1e-6).abs() < 1e-9 && t.frame_s < 0.9 * t.frame_period_s, "{t:?}");
        assert_eq!(t.samples, 624);
        assert!((c.uart_link_load(921_600, 160.0) - (160.0 + 4.0 * 624.0) * 20.0 * 10.0 / 921_600.0).abs() < 1e-12);
        assert!(c.uart_link_load(921_600, 160.0) < 0.8);
        // The frame still takes its 16 sweeps faster than the frame period allows.
        assert!(c.sweep_rate_hz / c.sweeps_per_frame as f64 >= c.frame_rate_hz);
    }
}
