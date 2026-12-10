//! One validation night: the resident's respiration and lying positions,
//! the commissioned ceiling radar, and the product's breathing pipeline,
//! frame by frame. Every estimate is kept with the gate measures the
//! product computed from the IQ, and the truth the simulator knows.

use crate::scene::{ceiling_radar, context_at, fixed_scatterers, positions, torso_now, Antenna, FrameScene, NightSetup};
use serde::{Deserialize, Serialize};
use vigil_radar::breathing::{BreathingConfig, BreathingProcessor};
use vigil_sim::radar::Scatterer;
use vigil_sim::respiration::{Respiration, RespEventKind, SleepStage};

/// vigil_breathing_validate's default first seeds: validation nights are
/// seeded from 1000, test nights from 9000 (never mixed), as every ceiling
/// run before the breath-pause selection's.
pub const VALIDATION_SEED_BASE: u64 = 1000;
pub const TEST_SEED_BASE: u64 = 9000;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EstimateRecord {
    pub night_seed: u64,
    pub t: f64,
    pub rate_bpm: f64,
    /// Breaths in the estimate's window, per minute (the simulator's truth).
    pub truth_bpm: f64,
    pub quality: f64,
    pub motion_snr_db: f64,
    pub echo_snr_db: f64,
    pub fast_share: f64,
    /// The flag under the product's frozen thresholds.
    pub flag: String,
    pub distance_m: f64,
    /// Chest SNR from the radar equation at the true chest (simulator truth), dB.
    pub truth_chest_snr_db: f64,
    pub position: String,
    pub stage: Option<String>,
    /// Event kinds that overlap the window.
    pub events: Vec<String>,
    /// A position shift overlapped the window.
    pub shift_in_window: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NightStats {
    pub night_seed: u64,
    pub in_bed_s: f64,
    pub estimates: usize,
    pub large_motion_restarts: u32,
    pub presence_lost: u32,
    pub no_presence: u32,
    pub ahi_per_h: f64,
}

pub fn stage_name(s: SleepStage) -> &'static str {
    match s {
        SleepStage::N1 => "N1",
        SleepStage::N2 => "N2",
        SleepStage::N3 => "N3",
        SleepStage::Rem => "REM",
    }
}

pub fn event_name(k: RespEventKind) -> &'static str {
    match k {
        RespEventKind::ObstructiveApnoea => "obstructiveApnoea",
        RespEventKind::CentralApnoea => "centralApnoea",
        RespEventKind::ObstructiveHypopnoea => "obstructiveHypopnoea",
        RespEventKind::CentralHypopnoea => "centralHypopnoea",
        RespEventKind::Sigh => "sigh",
        RespEventKind::PostSighPause => "postSighPause",
        RespEventKind::Cough => "cough",
        RespEventKind::Movement => "movement",
        RespEventKind::Speech => "speech",
    }
}

/// Run one night; returns its estimates and counters.
pub fn run_night(setup: &NightSetup, antenna: Antenna, cfg: &BreathingConfig) -> (Vec<EstimateRecord>, NightStats) {
    night_loop(setup, antenna, cfg, |_, _, _| {})
}

/// One night, frame by frame, as [`run_night`]; `on_estimate` is shown each
/// estimate's record, with the processor and the respiration right after the
/// frame that produced it (read-only: the records are the same with any hook;
/// the breath-pause selection's measures read the window there).
pub fn night_loop(setup: &NightSetup, antenna: Antenna, cfg: &BreathingConfig, mut on_estimate: impl FnMut(&EstimateRecord, &BreathingProcessor, &Respiration)) -> (Vec<EstimateRecord>, NightStats) {
    let (mut radar, _mount) = ceiling_radar(antenna, &setup.materials, setup.seed);
    let fs = radar.cfg.frame_rate_hz;
    let mut proc = BreathingProcessor::new(radar.cfg.clone(), cfg.clone());
    let mut resp = Respiration::new(setup.profile.clone(), setup.seed);
    let mut pos = positions(setup);
    let fixed = fixed_scatterers();
    let total = setup.awake_s + setup.asleep_s;
    let frames = (total * fs) as usize;
    let window_s = cfg.time_series_length_s;
    let mut shifts: Vec<(f64, f64)> = Vec::new();
    let mut shift_start: Option<f64> = None;
    let mut out = Vec::new();
    for f in 0..frames {
        let t = f as f64 / fs;
        let now = pos.at(t);
        match (now.shifting, shift_start) {
            (Some(_), None) => shift_start = Some(t),
            (None, Some(t0)) => {
                shifts.push((t0, t));
                shift_start = None;
            }
            _ => {}
        }
        let ctx = context_at(setup, t, &now.pose);
        if resp.context() != ctx {
            resp.set_context(t, ctx);
        }
        resp.advance_to(t + 0.1);
        let torso = torso_now(&now);
        let scene = FrameScene { torso, resp: &resp, fixed: &fixed, mat: setup.materials, covered: true };
        let frame = radar.frame(t, &scene);
        if let Some(e) = proc.push(&frame) {
            let t0 = t - window_s;
            let truth = resp.true_rate_bpm(t0, t);
            let chest = Scatterer { pos: torso.chest, rcs_m2: setup.materials.patch_rcs_m2, reflectivity: setup.materials.reflectivity, path_loss: setup.materials.duvet_two_way };
            let mut events: Vec<String> = resp.events_in(t0, t).map(|e| event_name(e.kind).to_string()).collect();
            events.sort();
            events.dedup();
            let shift_in_window = shifts.iter().any(|&(a, b)| b >= t0 && a <= t) || shift_start.is_some();
            out.push(EstimateRecord {
                night_seed: setup.seed,
                t,
                rate_bpm: e.rate_bpm as f64,
                truth_bpm: truth,
                quality: e.quality as f64,
                motion_snr_db: e.motion_snr_db as f64,
                echo_snr_db: e.echo_snr_db as f64,
                fast_share: proc.window_fast_share(),
                flag: e.flag.name().into(),
                distance_m: e.distance_m as f64,
                truth_chest_snr_db: 10.0 * radar.snr_linear(&chest).max(1e-12).log10(),
                position: format!("{:?}", now.pose.position),
                stage: resp.stage(t).map(|s| stage_name(s).to_string()),
                events,
                shift_in_window,
            });
            on_estimate(out.last().expect("just pushed"), &proc, &resp);
        }
    }
    let st = proc.stats();
    let stats = NightStats {
        night_seed: setup.seed,
        in_bed_s: total,
        estimates: out.len(),
        large_motion_restarts: st.large_motion_restarts,
        presence_lost: st.presence_lost,
        no_presence: st.no_presence,
        ahi_per_h: setup.profile.ahi_per_h,
    };
    (out, stats)
}
