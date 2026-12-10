//! The 60 GHz breathing pipeline (vigil-radar, unchanged) as a node service.
//!
//! One radar frame in, the pipeline's step out: the estimate when one is
//! due, plus what a recorder needs to log the pipeline's own internal signal
//! (its newest band-passed sample, the range it analyses and, with each
//! estimate, the breathing-band spectrum). The room node's radar runs on the
//! ceiling node, the robot's head radar on the robot node; both use this.

use serde::{Deserialize, Serialize};
use vigil_core::radar::{RadarConfig, RadarFrame};
use vigil_core::state::BreathingEstimate;
use vigil_radar::breathing::{BandPsd, BreathingConfig, BreathingProcessor};

/// vigil_radar::breathing::BandPsd on the wire.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BandPsdMsg {
    pub f0_hz: f64,
    pub df_hz: f64,
    pub psd: Vec<f64>,
}

impl From<&BandPsd> for BandPsdMsg {
    fn from(b: &BandPsd) -> Self {
        BandPsdMsg { f0_hz: b.f0_hz, df_hz: b.df_hz, psd: b.psd.clone() }
    }
}

impl From<BandPsdMsg> for BandPsd {
    fn from(b: BandPsdMsg) -> Self {
        BandPsd { f0_hz: b.f0_hz, df_hz: b.df_hz, psd: b.psd }
    }
}

/// One pipeline step.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RadarDspOut {
    pub estimate: Option<BreathingEstimate>,
    /// Newest sample of the band-passed displacement series, m (None before the series starts).
    pub series_last: Option<f64>,
    /// Range of the centre analysed point, m (0 before one is chosen).
    pub centre_distance_m: f64,
    /// Breathing-band spectrum of the estimate, when there is one.
    pub psd: Option<BandPsdMsg>,
}

/// The pipeline, (re)started by `configure` with the sensor's RadarConfig
/// and the product's BreathingConfig defaults (the ceiling radar), or by
/// `configure_with` and another BreathingConfig (the robot's head radar).
#[derive(Default)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct RadarDsp {
    state: Option<(BreathingProcessor, RadarConfig)>,
}

impl RadarDsp {
    pub fn configure(&mut self, cfg: RadarConfig) {
        self.configure_with(cfg, BreathingConfig::default());
    }

    /// (Re)start the pipeline with `breathing` in place of the defaults.
    pub fn configure_with(&mut self, cfg: RadarConfig, breathing: BreathingConfig) {
        self.state = Some((BreathingProcessor::new(cfg.clone(), breathing), cfg));
    }

    pub fn is_configured(&self) -> bool {
        self.state.is_some()
    }

    /// The pipeline's current band-passed displacement series, m (diagnostics, tests).
    pub fn last_series(&self) -> Option<&[f64]> {
        self.state.as_ref().and_then(|(p, _)| p.last_series())
    }

    /// One frame through the pipeline (an unconfigured pipeline outputs nothing).
    pub fn push(&mut self, frame: &RadarFrame) -> RadarDspOut {
        let Some((proc, cfg)) = self.state.as_mut() else {
            return RadarDspOut::default();
        };
        let estimate = proc.push(frame);
        let series_last = proc.last_series().and_then(|s| s.last()).copied();
        let pts = proc.analysed_points();
        let centre_distance_m = pts.get(pts.len() / 2).map_or(0.0, |&k| cfg.point_distance_m(k));
        let psd = estimate.and(proc.last_psd()).map(BandPsdMsg::from);
        RadarDspOut { estimate, series_last, centre_distance_m, psd }
    }
}
