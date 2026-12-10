//! Health measurements produced by the product pipelines.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One breathing-rate estimate from the radar pipeline (vigil-radar), with the
/// simulator's exact mean rate over the same window for comparison.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BreathingSample {
    pub t: f32,
    pub resident_id: String,
    pub source: String,
    pub rate_bpm: f32,
    pub truth_bpm: f32,
    pub quality: f32,
    pub distance_m: f32,
    /// Single-sweep chest SNR from the radar equation, dB.
    pub snr_db: f32,
}
