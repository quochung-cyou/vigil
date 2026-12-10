//! Which A121 configurations can carry the breathing measurement: the
//! ceiling radar over 0.3–2.6 m (ledger D-29: the breathing defaults
//! overran their 1 ms sweep period by Acconeer's timing model; the product
//! now runs `ceiling_radar_config`, candidate A1) and the head radar over
//! 0.3–2.0 m (`head_radar_config` fills 99.2 % of its sweep period).
//!
//!   vigil_a121_feasible [--radar ceiling|head] [--max-sweep-fill 0.9] [--max-frame-fill 0.9]
//!                       [--max-link-load 0.8] [--max-samples 2047] [--baud 921600] [--out DIR]
//!   vigil_a121_feasible --check
//!
//! For a fixed list of candidate configurations (`candidates`, each with why it
//! is on the list) it prints, from the code base's own functions:
//! - timing by Acconeer's model (vigil-core `RadarConfig::a121_timing`): sweep and
//!   frame duration against their periods, samples against the buffer;
//! - the serial link's load (vigil-core `RadarConfig::uart_link_load`, the
//!   formula vigil-xm125's session uses, with the 160 B result header of its test);
//! - the highest frame rate the configuration's sweeps allow (timing, the
//!   f_f <= f_s / N_s rule, the link) and the phase method's radial speed limit
//!   there (vigil-core `radial_speed_limit_m_s`);
//! - SNR relative to today's configuration by the radar equation as the
//!   simulator applies it (vigil-sim `RadarSim::snr_linear`: base RLG of the
//!   profile × HWAAS), then coherently over the frame's sweeps (`mean_sweep`),
//!   over the product's variance block (vigil-radar `FrameCounts::block`) and
//!   over its 20 s analysis window (`FrameCounts::series`); white noise from
//!   sweep to sweep is the simulator's model [D], not measured on an A121;
//! - the worst power loss of a chest halfway between two range points under
//!   the simulator's Gaussian envelope (vigil-sim radar.rs `frame`).
//!
//! The eligibility margins are arguments so the pre-registered rule can fix them.
//! Sources beyond the code base, read 2026-11-14:
//! - docs.acconeer.com radar_data_and_control/a121/timing (Eq. 6–11, Tables 4–7):
//!   "approximate, not guaranteed, and may change over RSS releases"; "If the
//!   sweep rate is not set, the sweep period will be equal to the sweep duration".
//! - Exploration Tool API (a121 SensorConfig): sweep_rate None "is interpreted as
//!   max sweep rate"; inter_sweep_idle_state default READY, inter_frame_idle_state
//!   default DEEP_SLEEP; prf default 15.6 MHz.
//! - acconeer-python-exploration src/acconeer/exptool/a121/algo/breathing/_ref_app.py
//!   (`_determine_step_length`: half the envelope FWHM, snapped to [1, 2, 4, 6, 8,
//!   12, 24] below 24, else down to a multiple of 24; sets no sweep_rate and no
//!   idle states) and algo/_utils.py `ENVELOPE_FWHM_M`.
//! - acconeer-python-exploration algo/distance/_translation.py
//!   `_MIN_LEAKAGE_FREE_DIST_M` (the distance detector's leakage-free start per profile).

use std::path::PathBuf;
use vigil_core::radar::{
    ceiling_radar_config, head_radar_config, radial_speed_limit_m_s, wavelength_m, Profile, RadarConfig, BREATHING_PEAK_SURFACE_SPEED_M_S, CEILING_RADAR_RANGE_M,
    HEAD_RADAR_RANGE_M, POINT_SPACING_M, RADIAL_SPEED_MARGIN,
};
use vigil_radar::breathing::BreathingConfig;
use vigil_vitals_lab::provenance::Provenance;

/// Which radar the table is for: its range and its candidate list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Radar {
    /// The ceiling breathing radar (ledger D-29), `CEILING_RADAR_RANGE_M`.
    Ceiling,
    /// The robot's head radar (its 99.2 % sweep fill), `HEAD_RADAR_RANGE_M`.
    Head,
}

impl Radar {
    pub fn range_m(self) -> (f64, f64) {
        match self {
            Radar::Ceiling => CEILING_RADAR_RANGE_M,
            Radar::Head => HEAD_RADAR_RANGE_M,
        }
    }
}
/// Result header bytes per frame on the link (vigil-xm125 lib.rs test `breathing_session_matches_the_radar_config`).
pub const LINK_HEADER_BYTES: f64 = 160.0;
/// The step lengths below 24 that the breathing reference app snaps to (_ref_app.py `VALID_STEP_LENGTHS`).
const VALID_STEP_LENGTHS: [u16; 7] = [1, 2, 4, 6, 8, 12, 24];

/// Acconeer Exploration Tool `ENVELOPE_FWHM_M` (algo/_utils.py), m, per profile 1..5.
pub fn exptool_envelope_fwhm_m(p: Profile) -> f64 {
    match p {
        Profile::P1 => 0.04,
        Profile::P2 => 0.07,
        Profile::P3 => 0.14,
        Profile::P4 => 0.19,
        Profile::P5 => 0.32,
    }
}

/// Acconeer distance detector `_MIN_LEAKAGE_FREE_DIST_M` (algo/distance/_translation.py), m.
pub fn leakage_free_from_m(p: Profile) -> f64 {
    match p {
        Profile::P1 => 0.12,
        Profile::P2 => 0.28,
        Profile::P3 => 0.56,
        Profile::P4 => 0.76,
        Profile::P5 => 1.28,
    }
}

/// The breathing reference app's step length (`_determine_step_length`): the
/// target is half the envelope FWHM in base steps.
pub fn reference_app_step_length(p: Profile) -> u16 {
    let target = (exptool_envelope_fwhm_m(p) / POINT_SPACING_M / 2.0) as u16;
    if target < 24 {
        *VALID_STEP_LENGTHS.iter().filter(|&&s| s <= target).max().unwrap()
    } else {
        target / 24 * 24
    }
}

/// Points spanning `range` at `step`, as `RadarConfig::breathing_default` counts them.
pub fn points_for(step: u16, range: (f64, f64)) -> (i32, u16) {
    let start_point = (range.0 / POINT_SPACING_M).round() as i32;
    let span = ((range.1 - range.0) / POINT_SPACING_M).round() as i32;
    (start_point, (span / step as i32 + 1).max(1) as u16)
}

/// One candidate: the configuration, whether its sweep rate is left unset
/// (the sensor's maximum, T_s = τ_s), and why it is on the list.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub id: &'static str,
    pub why: &'static str,
    pub cfg: RadarConfig,
    pub sweep_rate_unset: bool,
}

#[allow(clippy::too_many_arguments)]
fn cand(range: (f64, f64), id: &'static str, why: &'static str, profile: Profile, step: u16, hwaas: u16, sweeps: u16, sweep_rate_hz: Option<f64>, frame_rate_hz: f64) -> Candidate {
    let (start_point, num_points) = points_for(step, range);
    let mut cfg = RadarConfig { profile, hwaas, start_point, num_points, step_length: step, sweeps_per_frame: sweeps, sweep_rate_hz: 1000.0, frame_rate_hz };
    if let Some(r) = sweep_rate_hz {
        cfg.sweep_rate_hz = r;
    } else {
        // τ_s does not depend on the sweep rate: unset means T_s = τ_s.
        cfg.sweep_rate_hz = 1.0 / cfg.a121_timing().sweep_s;
    }
    Candidate { id, why, cfg, sweep_rate_unset: sweep_rate_hz.is_none() }
}

/// The candidates, fixed before any study is run (the ceiling's in
/// docs/results/ceiling_radar_config_preregistration.md, the head radar's in
/// its Amendment 1). The first is the radar's configuration before the
/// change, the reference.
pub fn candidates(radar: Radar) -> Vec<Candidate> {
    use Profile::*;
    let s3 = reference_app_step_length(P3);
    let s5 = reference_app_step_length(P5);
    let range = radar.range_m();
    let cand = |id, why, profile, step, hwaas, sweeps, sweep_rate_hz, frame_rate_hz| cand(range, id, why, profile, step, hwaas, sweeps, sweep_rate_hz, frame_rate_hz);
    if radar == Radar::Head {
        return vec![
            cand("H0", "today: head_radar_config() (sweep fill 99.2 %)", P3, s3, 32, 16, Some(1000.0), 20.0),
            cand("H1", "lower the sweep rate only, to 900 Hz (the highest 50 Hz step under 90 % sweep fill)", P3, s3, 32, 16, Some(900.0), 20.0),
            cand("H1b", "lower the sweep rate only, to 950 Hz (fill over 90 %)", P3, s3, 32, 16, Some(950.0), 20.0),
            cand("H2", "sweep rate unset, as Acconeer's breathing reference app", P3, s3, 32, 16, None, 20.0),
            cand("H3", "HWAAS 28 at 1 kHz: the largest HWAAS under 90 % sweep fill", P3, s3, 28, 16, Some(1000.0), 20.0),
            cand("H4", "the validated 80 Hz alternative, 8 sweeps at 800 Hz (head_radar_vitals.md; changes the frame rate)", P3, s3, 32, 8, Some(800.0), 80.0),
        ];
    }
    vec![
        cand("A0", "today: breathing_default(0.3, 2.6) (the reference; overruns)", P3, s3, 32, 16, Some(1000.0), 20.0),
        cand("A1", "lower the sweep rate only, to 650 Hz (any rate up to 674 Hz keeps the sweep fill under 90 %)", P3, s3, 32, 16, Some(650.0), 20.0),
        cand("A1b", "lower the sweep rate only, to 700 Hz (fill over 90 %)", P3, s3, 32, 16, Some(700.0), 20.0),
        cand("A2", "sweep rate unset, as Acconeer's breathing reference app", P3, s3, 32, 16, None, 20.0),
        cand("A3", "HWAAS 16 traded for 32 sweeps (same HWAAS x sweeps)", P3, s3, 16, 32, Some(1000.0), 20.0),
        cand("A4", "HWAAS 21 x 22 sweeps at 1 kHz: the largest HWAAS under 90 % sweep fill, the most sweeps under 80 % link", P3, s3, 21, 22, Some(1000.0), 20.0),
        cand("A5", "HWAAS 23 at 1 kHz (largest HWAAS that fits at all)", P3, s3, 23, 16, Some(1000.0), 20.0),
        cand("A6", "HWAAS 16 at 1 kHz", P3, s3, 16, 16, Some(1000.0), 20.0),
        cand("B1", "profile 4 at the reference app's step, sweep rate 650 Hz", P4, reference_app_step_length(P4), 32, 16, Some(650.0), 20.0),
        cand("C1", "profile 5 at the reference app's step (48)", P5, s5, 32, 16, Some(1000.0), 20.0),
        cand("C2", "profile 5, HWAAS 42: the largest under 90 % sweep fill", P5, s5, 42, 16, Some(1000.0), 20.0),
        cand("D1", "63 Hz: the awake peak square on with 1.25 headroom; 6 sweeps at 650 Hz", P3, s3, 32, 6, Some(650.0), 63.0),
        cand("D2", "40 Hz, 8 sweeps at 650 Hz", P3, s3, 32, 8, Some(650.0), 40.0),
        cand("D3", "112 Hz: the asleep p99 surface speed square on; 3 sweeps at 650 Hz", P3, s3, 32, 3, Some(650.0), 112.0),
        cand("E1", "profile 2 at the reference app's step (12): why P1/P2 are out", P2, reference_app_step_length(P2), 32, 16, Some(1000.0), 20.0),
    ]
}

/// Eligibility margins (the pre-registered rule fixes them).
#[derive(Clone, Copy, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Margins {
    pub max_sweep_fill: f64,
    pub max_frame_fill: f64,
    pub max_link_load: f64,
    pub max_samples: usize,
    pub baud: u32,
}

impl Default for Margins {
    fn default() -> Self {
        Margins { max_sweep_fill: 0.9, max_frame_fill: 0.9, max_link_load: 0.8, max_samples: 2047, baud: 921_600 }
    }
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub why: String,
    pub config: RadarConfig,
    pub sweep_rate_unset: bool,
    pub last_point_m: f64,
    pub sweep_us: f64,
    pub sweep_period_us: f64,
    pub sweep_fill: f64,
    pub frame_ms: f64,
    pub frame_period_ms: f64,
    pub frame_fill: f64,
    pub samples: usize,
    pub fits: bool,
    pub link_load: f64,
    pub ratio_rule_ok: bool,
    pub max_frame_rate_timing_hz: f64,
    pub max_frame_rate_ratio_hz: f64,
    pub max_frame_rate_link_hz: f64,
    pub phase_limit_mm_s: f64,
    pub phase_limit_at_max_rate_mm_s: f64,
    pub frame_rate_for_awake_peak_hz: f64,
    pub d_snr_sweep_db: f64,
    pub d_snr_frame_db: f64,
    pub block_frames: usize,
    pub d_snr_block_db: f64,
    pub d_snr_window_db: f64,
    pub straddle_loss_db: f64,
    /// Coherent loss of the frame mean while the surface moves at the awake
    /// peak square on: |Σ e^{jkδ}| / N_s with δ = 4π v T_s / λ.
    pub smear_loss_at_peak_db: f64,
    pub radial_resolution_fwhm_m: f64,
    pub leakage_free_from_m: f64,
    pub eligible: bool,
    pub fails: Vec<String>,
}

fn db(x: f64) -> f64 {
    10.0 * x.log10()
}

/// Per-sweep loop gain relative factor: base RLG (datasheet Table 11) × HWAAS.
fn sweep_gain(c: &RadarConfig) -> f64 {
    10f64.powf(c.profile.base_rlg_db_25c() / 10.0) * c.hwaas as f64
}

pub fn row(c: &Candidate, reference: &RadarConfig, m: &Margins, range: (f64, f64)) -> Row {
    let cfg = &c.cfg;
    let t = cfg.a121_timing();
    let bc = BreathingConfig::default();
    let counts = bc.frame_counts(cfg.frame_rate_hz);
    let ref_counts = bc.frame_counts(reference.frame_rate_hz);
    // vigil-core's one link-load formula (vigil-xm125's session uses it too).
    let link_load = cfg.uart_link_load(m.baud, LINK_HEADER_BYTES);
    let load_per_hz = RadarConfig { frame_rate_hz: 1.0, ..cfg.clone() }.uart_link_load(m.baud, LINK_HEADER_BYTES);
    let max_timing = 1.0 / t.frame_s;
    let max_ratio = cfg.sweep_rate_hz / cfg.sweeps_per_frame as f64;
    let max_link = m.max_link_load / load_per_hz;
    let max_rate = max_timing.min(max_ratio).min(max_link);
    let at = |f: f64| radial_speed_limit_m_s(&RadarConfig { frame_rate_hz: f, ..cfg.clone() });
    let per_hz = at(1.0);
    let g = sweep_gain(cfg) / sweep_gain(reference);
    let frame = g * cfg.sweeps_per_frame as f64 / reference.sweeps_per_frame as f64;
    let block = frame * counts.block as f64 / ref_counts.block as f64;
    let window = frame * counts.series as f64 / ref_counts.series as f64;
    let fwhm = cfg.profile.radial_resolution_fwhm_m();
    let s_env = fwhm / (2.0 * core::f64::consts::LN_2.sqrt());
    let half_step = cfg.step_length as f64 * POINT_SPACING_M / 2.0;
    let last = cfg.point_distance_m(cfg.num_points as usize - 1);
    let sweep_fill = t.sweep_s / t.sweep_period_s;
    let frame_fill = t.frame_s / t.frame_period_s;
    let mut fails = Vec::new();
    if !t.fits() {
        fails.push("does not fit the timing model".to_string());
    }
    if !c.sweep_rate_unset && sweep_fill > m.max_sweep_fill {
        fails.push(format!("sweep fill {:.1} % > {:.0} %", 100.0 * sweep_fill, 100.0 * m.max_sweep_fill));
    }
    if frame_fill > m.max_frame_fill {
        fails.push(format!("frame fill {:.1} % > {:.0} %", 100.0 * frame_fill, 100.0 * m.max_frame_fill));
    }
    if t.samples > m.max_samples {
        fails.push(format!("{} samples > {}", t.samples, m.max_samples));
    }
    if link_load > m.max_link_load {
        fails.push(format!("link {:.0} % > {:.0} %", 100.0 * link_load, 100.0 * m.max_link_load));
    }
    if cfg.frame_rate_hz > max_ratio {
        fails.push("frame rate above sweep rate / sweeps per frame".to_string());
    }
    if cfg.sweeps_per_frame < 2 {
        fails.push("fewer than 2 sweeps: no sweep-difference noise floor (vigil-radar sweep_noise_power)".to_string());
    }
    if last < range.1 - half_step - 1e-9 {
        fails.push(format!("last point {last:.3} m short of {} m by more than half a step", range.1));
    }
    Row {
        id: c.id.into(),
        why: c.why.into(),
        config: cfg.clone(),
        sweep_rate_unset: c.sweep_rate_unset,
        last_point_m: last,
        sweep_us: t.sweep_s * 1e6,
        sweep_period_us: t.sweep_period_s * 1e6,
        sweep_fill,
        frame_ms: t.frame_s * 1e3,
        frame_period_ms: t.frame_period_s * 1e3,
        frame_fill,
        samples: t.samples,
        fits: t.fits(),
        link_load,
        ratio_rule_ok: cfg.frame_rate_hz <= max_ratio,
        max_frame_rate_timing_hz: max_timing,
        max_frame_rate_ratio_hz: max_ratio,
        max_frame_rate_link_hz: max_link,
        phase_limit_mm_s: 1e3 * at(cfg.frame_rate_hz),
        phase_limit_at_max_rate_mm_s: 1e3 * at(max_rate),
        frame_rate_for_awake_peak_hz: 1.25 * BREATHING_PEAK_SURFACE_SPEED_M_S / per_hz,
        d_snr_sweep_db: db(g),
        d_snr_frame_db: db(frame),
        block_frames: counts.block,
        d_snr_block_db: db(block),
        d_snr_window_db: db(window),
        straddle_loss_db: db((-(half_step / s_env).powi(2)).exp()),
        smear_loss_at_peak_db: {
            let n = cfg.sweeps_per_frame as f64;
            let d = 4.0 * core::f64::consts::PI * BREATHING_PEAK_SURFACE_SPEED_M_S * t.sweep_period_s / wavelength_m();
            let a = if d.abs() < 1e-12 { 1.0 } else { ((n * d / 2.0).sin() / (n * (d / 2.0).sin())).abs() };
            20.0 * a.max(1e-12).log10()
        },
        radial_resolution_fwhm_m: fwhm,
        leakage_free_from_m: leakage_free_from_m(cfg.profile),
        eligible: fails.is_empty(),
        fails,
    }
}

pub fn table(m: &Margins, radar: Radar) -> Vec<Row> {
    let list = candidates(radar);
    let reference = list[0].cfg.clone();
    list.iter().map(|c| row(c, &reference, m, radar.range_m())).collect()
}

fn markdown(rows: &[Row], m: &Margins) -> String {
    let mut s = format!(
        "Margins: sweep fill <= {:.0} % (unless the sweep rate is unset), frame fill <= {:.0} %, samples <= {}, link <= {:.0} % of {} baud. Phase limit = λ/4 per frame × {RADIAL_SPEED_MARGIN} (vigil-core); the awake peak is {:.1} mm/s.\n\n",
        100.0 * m.max_sweep_fill,
        100.0 * m.max_frame_fill,
        m.max_samples,
        100.0 * m.max_link_load,
        m.baud,
        1e3 * BREATHING_PEAK_SURFACE_SPEED_M_S
    );
    s.push_str("| id | profile | step | points | last m | HWAAS | sweeps | sweep rate Hz | frame Hz | sweep µs / period | fill | frame ms / period | samples | link | max frame Hz (timing / ratio / link) | phase limit mm/s (at max) | ΔSNR sweep / frame / block / window dB | straddle dB | smear at awake peak dB | FWHM m | leak-free from m | eligible |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n");
    for r in rows {
        let c = &r.config;
        s.push_str(&format!(
            "| {} | {:?} | {} | {} | {:.3} | {} | {} | {}{:.1} | {:.0} | {:.1} / {:.1} | {:.1} % | {:.2} / {:.2} | {} | {:.0} % | {:.1} / {:.1} / {:.1} | {:.1} ({:.1}) | {:+.2} / {:+.2} / {:+.2} / {:+.2} | {:.2} | {:.2} | {:.3} | {:.2} | {} |\n",
            r.id,
            c.profile,
            c.step_length,
            c.num_points,
            r.last_point_m,
            c.hwaas,
            c.sweeps_per_frame,
            if r.sweep_rate_unset { "unset = " } else { "" },
            c.sweep_rate_hz,
            c.frame_rate_hz,
            r.sweep_us,
            r.sweep_period_us,
            100.0 * r.sweep_fill,
            r.frame_ms,
            r.frame_period_ms,
            r.samples,
            100.0 * r.link_load,
            r.max_frame_rate_timing_hz,
            r.max_frame_rate_ratio_hz,
            r.max_frame_rate_link_hz,
            r.phase_limit_mm_s,
            r.phase_limit_at_max_rate_mm_s,
            r.d_snr_sweep_db,
            r.d_snr_frame_db,
            r.d_snr_block_db,
            r.d_snr_window_db,
            r.straddle_loss_db,
            r.smear_loss_at_peak_db,
            r.radial_resolution_fwhm_m,
            r.leakage_free_from_m,
            if r.eligible { "yes".to_string() } else { format!("no: {}", r.fails.join("; ")) }
        ));
    }
    s.push_str("\nWhy each candidate is listed:\n\n");
    for r in rows {
        s.push_str(&format!("- {}: {}\n", r.id, r.why));
    }
    s
}

fn check() {
    let rows = table(&Margins::default(), Radar::Ceiling);
    let by = |id: &str| rows.iter().find(|r| r.id == id).unwrap();
    // The ceiling before D-29: 39 × (32 × 1.026 + 1.282) + 3 × 1.026 = 1333.524 µs against 1000 µs.
    let a0 = by("A0");
    assert_eq!(a0.config, RadarConfig::breathing_default(CEILING_RADAR_RANGE_M.0, CEILING_RADAR_RANGE_M.1), "A0 is the breathing defaults");
    assert!((a0.sweep_us - 1333.524).abs() < 1e-6 && !a0.fits && !a0.eligible, "{a0:?}");
    assert!(a0.d_snr_sweep_db.abs() < 1e-12 && a0.d_snr_window_db.abs() < 1e-12);
    // The link formula mirrors vigil-xm125's, whose test holds today's load in 55–60 %.
    assert!((0.55..0.60).contains(&a0.link_load), "{}", a0.link_load);
    // Acconeer's step rule (_determine_step_length) on exptool's ENVELOPE_FWHM_M.
    let steps: Vec<u16> = [Profile::P1, Profile::P2, Profile::P3, Profile::P4, Profile::P5].iter().map(|&p| reference_app_step_length(p)).collect();
    assert_eq!(steps, vec![8, 12, 24, 24, 48]);
    // Lowering the sweep rate keeps every SNR term and fits.
    let a1 = by("A1");
    assert!(a1.fits && a1.eligible && a1.d_snr_frame_db.abs() < 1e-12, "{a1:?}");
    assert_eq!(a1.config, ceiling_radar_config(), "the rule's choice is what the product runs");
    // 700 Hz fits the model but fills 93 % of the period: over the 90 % margin.
    let a1b = by("A1b");
    assert!(a1b.fits && !a1b.eligible && (0.93..0.94).contains(&a1b.sweep_fill), "{a1b:?}");
    // Longer sweep periods smear the frame mean more at the awake peak (today: −1.5 dB).
    assert!((-1.6..-1.4).contains(&a0.smear_loss_at_peak_db) && a1.smear_loss_at_peak_db < a0.smear_loss_at_peak_db, "{} {}", a0.smear_loss_at_peak_db, a1.smear_loss_at_peak_db);
    // Unset: the sweep period is the sweep duration.
    let a2 = by("A2");
    assert!((a2.sweep_fill - 1.0).abs() < 1e-12 && a2.eligible, "{a2:?}");
    // 32 sweeps at 20 Hz overload the 921600 baud line.
    assert!(by("A3").link_load > 1.0 && !by("A3").eligible);
    // Profile 5 gains 3 dB of base RLG (Table 11) and needs half the points.
    let c1 = by("C1");
    assert!((c1.d_snr_sweep_db - 3.0).abs() < 1e-9 && c1.config.num_points == 20 && c1.eligible, "{c1:?}");
    // 63 Hz follows the awake peak with the 1.25 headroom (vigil-core head-radar test: 62–64 Hz).
    let d1 = by("D1");
    assert!(d1.phase_limit_mm_s >= 1.25 * 1e3 * BREATHING_PEAK_SURFACE_SPEED_M_S && d1.eligible, "{d1:?}");
    assert!((62.0..64.0).contains(&d1.frame_rate_for_awake_peak_hz));
    // The head radar's own sweep, re-derived through the same function: 992.384 µs.
    let head = vigil_core::radar::head_radar_config().a121_timing();
    assert!((head.sweep_s * 1e6 - 992.384).abs() < 1e-6);
    // Every eligible row covers the range to within half a step.
    assert!(rows.iter().filter(|r| r.eligible).all(|r| r.last_point_m >= CEILING_RADAR_RANGE_M.1 - r.config.step_length as f64 * POINT_SPACING_M / 2.0 - 1e-9));
    // The head radar: today 99.2 % of its sweep period, over the 90 % margin; 900 Hz is under it.
    let head_rows = table(&Margins::default(), Radar::Head);
    let hb = |id: &str| head_rows.iter().find(|r| r.id == id).unwrap();
    assert_eq!(hb("H0").config, head_radar_config());
    assert!(hb("H0").fits && !hb("H0").eligible && (0.992..0.993).contains(&hb("H0").sweep_fill), "{:?}", hb("H0"));
    assert!(hb("H1").eligible && (0.89..0.90).contains(&hb("H1").sweep_fill) && hb("H1").d_snr_window_db.abs() < 1e-12, "{:?}", hb("H1"));
    assert!(!hb("H1b").eligible && hb("H3").eligible && hb("H3").d_snr_sweep_db < 0.0);
    println!(
        "check: OK ({} ceiling and {} head candidates, {} and {} eligible at the default margins)",
        rows.len(),
        head_rows.len(),
        rows.iter().filter(|r| r.eligible).count(),
        head_rows.iter().filter(|r| r.eligible).count()
    );
}

fn main() {
    let v: Vec<String> = std::env::args().skip(1).collect();
    let mut m = Margins::default();
    let mut out: Option<PathBuf> = None;
    let mut radar = Radar::Ceiling;
    let mut i = 0;
    while i < v.len() {
        let next = |i: usize| v.get(i + 1).cloned().unwrap_or_else(|| panic!("{} needs a value", v[i]));
        match v[i].as_str() {
            "--check" => return check(),
            "--max-sweep-fill" => { m.max_sweep_fill = next(i).parse().unwrap(); i += 1; }
            "--max-frame-fill" => { m.max_frame_fill = next(i).parse().unwrap(); i += 1; }
            "--max-link-load" => { m.max_link_load = next(i).parse().unwrap(); i += 1; }
            "--max-samples" => { m.max_samples = next(i).parse().unwrap(); i += 1; }
            "--baud" => { m.baud = next(i).parse().unwrap(); i += 1; }
            "--out" => { out = Some(PathBuf::from(next(i))); i += 1; }
            "--radar" => {
                radar = match next(i).as_str() {
                    "ceiling" => Radar::Ceiling,
                    "head" => Radar::Head,
                    o => panic!("--radar ceiling|head, not {o}"),
                };
                i += 1;
            }
            other => panic!("unknown argument {other}"),
        }
        i += 1;
    }
    let rows = table(&m, radar);
    let md = markdown(&rows, &m);
    print!("{md}");
    if let Some(dir) = out {
        std::fs::create_dir_all(&dir).unwrap();
        let prov = Provenance::here("vigil-vitals-lab vigil_a121_feasible", vec![]);
        let range = radar.range_m();
        let json = serde_json::json!({ "provenance": prov, "radar": format!("{radar:?}"), "rangeM": [range.0, range.1], "margins": m, "rows": rows });
        let stem = if radar == Radar::Ceiling { "a121_feasible" } else { "a121_feasible_head" };
        std::fs::write(dir.join(format!("{stem}.json")), serde_json::to_string_pretty(&json).unwrap() + "\n").unwrap();
        std::fs::write(dir.join(format!("{stem}.md")), &md).unwrap();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_check_holds() {
        super::check();
    }
}
