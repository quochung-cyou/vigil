//! Internal signals of the on-device radar breathing pipeline (vigil-radar),
//! recorded so the website can show what the radar sees.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One radar's pipeline signals over the recording.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RadarTrace {
    /// Radar source, as in `BreathingSample.source` ("ceiling-node-1", "robot").
    pub source: String,
    /// Sample period of every segment, seconds (the recording frame period).
    pub dt: f32,
    /// Runs in which the pipeline was estimating, in time order. Gaps between
    /// runs are times it was not: finding the distance, paused after large
    /// motion, or switched off.
    pub segments: Vec<TraceSegment>,
    /// The spectrum behind each breathing estimate, in time order.
    pub spectra: Vec<BreathingSpectrum>,
}

/// A run of the band-passed chest displacement without gaps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TraceSegment {
    /// Time of the first sample, seconds since the start of the recording.
    pub t0: f32,
    /// Range of the centre analysed point, metres.
    pub distance_m: f32,
    /// Band-passed (6-60 bpm) chest displacement at the centre analysed
    /// point, millimetres; sample `i` is at `t0 + i·dt`. These are the
    /// pipeline's own values, decimated from the radar frame rate.
    pub displacement_mm: Vec<f32>,
}

/// The power spectrum one breathing estimate was read from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BreathingSpectrum {
    /// Time of the estimate, seconds; equals the matching `BreathingSample.t`.
    pub t: f32,
    /// Frequency of `psd[0]`, Hz.
    pub freq_hz0: f32,
    /// Bin spacing, Hz.
    pub df_hz: f32,
    /// Over the breathing band (6-60 bpm): unnormalised periodogram (Hann
    /// window, zero-padded FFT) summed over the analysed points, mm² per bin.
    /// The rate is the interpolated peak of this curve.
    pub psd: Vec<f32>,
    /// The estimate read from this spectrum, with what the product measured
    /// about its own signal from the IQ and whether it reported it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub estimate: Option<SpectrumEstimate>,
}

/// One breathing estimate as the product produced it (vigil-radar), including
/// estimates its gate refused (never shown as a breathing rate).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SpectrumEstimate {
    pub rate_bpm: f32,
    /// Spectral peak over the mean power in the breathing band.
    pub quality: f32,
    /// Single-sweep echo SNR at the analysed range, measured from the IQ
    /// (noise floor from sweep-to-sweep differences), dB.
    pub echo_snr_db: f32,
    /// Breathing-modulation SNR measured from the IQ over the window, dB.
    pub motion_snr_db: f32,
    /// "ok" (reported), or why the gate refused it, in its order: "motion",
    /// "lowSignal", "pause" (the ceiling radar only) or "irregular"
    /// (vigil-core `BreathingFlag::name`).
    pub flag: String,
}
