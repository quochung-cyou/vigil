//! Breathing: simulated person + radar physics -> product estimator -> score.

use vigil_radar::breathing::{BreathingConfig, BreathingProcessor, BreathingStats};
use vigil_sim::scenario::BedsideBreathing;

/// Result of one simulated run.
#[derive(Clone, Debug)]
pub struct BreathingRun {
    pub chest_snr_db: f64,
    /// Largest |estimate - truth| over all estimates, breaths per minute.
    pub worst_error_bpm: f64,
    pub mean_abs_error_bpm: f64,
    pub worst_distance_error_m: f64,
    pub stats: BreathingStats,
}

/// One estimate with its ground truth, for diagnostics.
#[derive(Clone, Copy, Debug)]
pub struct ScoredEstimate {
    pub t: f64,
    pub rate_bpm: f64,
    pub truth_bpm: f64,
    pub quality: f64,
    pub distance_m: f64,
}

/// Run `duration_s` of simulated time, calling `on_estimate` for each estimate.
/// Truth for an estimate at time t is the exact mean breathing rate over the
/// same window [t - series length, t].
pub fn run_with(
    sc: &BedsideBreathing,
    cfg: &BreathingConfig,
    duration_s: f64,
    mut on_estimate: impl FnMut(ScoredEstimate),
) -> BreathingRun {
    let (mut radar, scene) = sc.build();
    let rcfg = radar.cfg.clone();
    let person = scene.people[0].clone();
    let mut proc = BreathingProcessor::new(rcfg.clone(), cfg.clone());
    let frames = (duration_s * rcfg.frame_rate_hz) as usize;
    let (mut worst, mut sum, mut worst_d) = (0.0f64, 0.0f64, 0.0f64);
    for f in 0..frames {
        let t = f as f64 / rcfg.frame_rate_hz;
        let frame = radar.frame(t, &scene);
        if let Some(est) = proc.push(&frame) {
            let truth = person
                .breathing
                .mean_rate_bpm(t - cfg.time_series_length_s, t);
            let e = (est.rate_bpm as f64 - truth).abs();
            worst = worst.max(e);
            sum += e;
            worst_d = worst_d.max((est.distance_m as f64 - sc.distance_m).abs());
            on_estimate(ScoredEstimate {
                t,
                rate_bpm: est.rate_bpm as f64,
                truth_bpm: truth,
                quality: est.quality as f64,
                distance_m: est.distance_m as f64,
            });
        }
    }
    let stats = proc.stats();
    BreathingRun {
        chest_snr_db: 10.0 * sc.chest_snr().log10(),
        worst_error_bpm: worst,
        mean_abs_error_bpm: if stats.estimates > 0 {
            sum / stats.estimates as f64
        } else {
            f64::NAN
        },
        worst_distance_error_m: worst_d,
        stats,
    }
}

/// `run_with` without a per-estimate callback.
pub fn run(sc: &BedsideBreathing, cfg: &BreathingConfig, duration_s: f64) -> BreathingRun {
    run_with(sc, cfg, duration_s, |_| {})
}
