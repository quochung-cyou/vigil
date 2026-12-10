//! Records a breathing pipeline's internal signals (`RadarTrace`) from what each
//! pipeline step reports (vigil_nodes::radar_dsp::RadarDspOut: its newest
//! band-passed sample, analysed range and, with estimates, the band PSD).
//!
//! Quantisation for the recording file: displacement to 1 µm, PSD to three
//! significant digits (both far below what the plots resolve).

use vigil_contract::{BreathingSpectrum, RadarTrace, SpectrumEstimate, TraceSegment};
use vigil_core::state::BreathingEstimate;
use vigil_radar::breathing::BandPsd;

/// Default trace sample period, seconds (10 Hz, the recording frame rate).
pub const TRACE_DT_S: f64 = 0.1;
const MM_PER_M: f64 = 1e3;
/// Displacement resolution in the file, millimetres (1 µm).
const DISPLACEMENT_STEP_MM: f64 = 1e-3;
const PSD_SIGNIFICANT_DIGITS: i32 = 3;

fn round_to(x: f64, step: f64) -> f32 {
    ((x / step).round() * step) as f32
}

fn round_significant(x: f64, digits: i32) -> f32 {
    if x == 0.0 || !x.is_finite() {
        return 0.0;
    }
    let step = 10f64.powi(x.abs().log10().floor() as i32 + 1 - digits);
    round_to(x, step)
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct TraceRecorder {
    source: String,
    /// Radar frames per trace sample.
    decimate: usize,
    frame_rate_hz: f64,
    // Contract types, which leave fields out by default: into a checkpoint as JSON.
    #[serde(with = "vigil_contract::checkpoint_json")]
    segments: Vec<TraceSegment>,
    /// Pipeline samples taken into the open segment; `None` = no open segment.
    open: Option<usize>,
    #[serde(with = "vigil_contract::checkpoint_json")]
    spectra: Vec<BreathingSpectrum>,
}

impl TraceRecorder {
    /// A trace segment is open: the radar runs and its samples go on into it.
    pub fn segment_open(&self) -> bool {
        self.open.is_some()
    }

    /// `dt_s` is the wanted sample period; it is rounded to whole radar frames.
    pub fn new(source: &str, frame_rate_hz: f64, dt_s: f64) -> Self {
        TraceRecorder {
            source: source.into(),
            decimate: (dt_s * frame_rate_hz).round().max(1.0) as usize,
            frame_rate_hz,
            segments: Vec::new(),
            open: None,
            spectra: Vec::new(),
        }
    }

    /// Sample period actually recorded, seconds.
    pub fn dt_s(&self) -> f64 {
        self.decimate as f64 / self.frame_rate_hz
    }

    /// Call after every pipeline step with that frame's start time (s), the
    /// newest band-passed sample (m, None before the series starts) and the
    /// range of the centre analysed point (m).
    pub fn after_push(&mut self, t_frame_s: f64, series_last: Option<f64>, distance_m: f64) {
        let Some(y) = series_last else {
            self.open = None;
            return;
        };
        let n = match self.open {
            Some(n) => n,
            None => {
                self.segments.push(TraceSegment {
                    t0: t_frame_s as f32,
                    distance_m: distance_m as f32,
                    displacement_mm: Vec::new(),
                });
                0
            }
        };
        if n % self.decimate == 0 {
            let seg = self.segments.last_mut().expect("segment opened above");
            seg.displacement_mm
                .push(round_to(y * MM_PER_M, DISPLACEMENT_STEP_MM));
        }
        self.open = Some(n + 1);
    }

    /// An estimate appeared at world time `t` (s) from this band PSD.
    pub fn on_estimate(&mut self, t: f32, psd: &BandPsd, estimate: Option<&BreathingEstimate>) {
        let mm2 = MM_PER_M * MM_PER_M;
        self.spectra.push(BreathingSpectrum {
            t,
            freq_hz0: psd.f0_hz as f32,
            df_hz: psd.df_hz as f32,
            psd: psd
                .psd
                .iter()
                .map(|p| round_significant(p * mm2, PSD_SIGNIFICANT_DIGITS))
                .collect(),
            estimate: estimate.map(|e| SpectrumEstimate {
                rate_bpm: e.rate_bpm,
                quality: round_significant(e.quality as f64, PSD_SIGNIFICANT_DIGITS),
                echo_snr_db: round_to(e.echo_snr_db as f64, 0.1),
                motion_snr_db: round_to(e.motion_snr_db as f64, 0.1),
                flag: e.flag.name().into(),
            }),
        });
    }

    /// Pipeline samples taken into the open segment (before decimation).
    pub fn open_samples(&self) -> Option<usize> {
        self.open
    }

    /// The pipeline stopped (switched off or restarted): end the open segment.
    pub fn close(&mut self) {
        self.open = None;
    }

    pub fn take(&mut self) -> RadarTrace {
        self.open = None;
        RadarTrace {
            source: self.source.clone(),
            dt: self.dt_s() as f32,
            segments: std::mem::take(&mut self.segments),
            spectra: std::mem::take(&mut self.spectra),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_keeps_the_stated_precision() {
        assert_eq!(round_to(1.23456, DISPLACEMENT_STEP_MM), 1.235);
        assert_eq!(round_significant(123456.0, 3), 123000.0);
        assert_eq!(round_significant(0.000123456, 3), 0.000123);
        assert_eq!(round_significant(0.0, 3), 0.0);
    }

    #[test]
    fn period_is_whole_radar_frames() {
        let r = TraceRecorder::new("x", 20.0, TRACE_DT_S);
        assert_eq!(r.decimate, 2);
        assert!((r.dt_s() - 0.1).abs() < 1e-12);
    }
}
