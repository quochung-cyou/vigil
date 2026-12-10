//! The fastest breath the respiration model makes, at the chest surface:
//! vigil_core::radar::BREATHING_PEAK_SURFACE_SPEED_M_S is derived here and
//! held to it. It bounds what the robot's head radar must follow along its
//! beam (at most the whole surface speed): the mission keeps the beam's share
//! of it under the radar's phase limit.
//!
//! What counts as breathing: tidal breaths, sighs, hypopnoeas and obstructive
//! effort, at every rate the wing asks for (12, 16, 20 and 22 /min, vigil-wing
//! resident.rs), awake and asleep, in the four lying positions. The profiles
//! come from the population (`BreathingState::sampled`), each also at the
//! wing's own excursion (5 mm; 6 mm at 22 /min, after a fall). What is motion,
//! and so excluded: coughs, body movements and speech (`RespEventKind::{Cough,
//! Movement, Speech}`, `Respiration::moving_at`). The speed is the surface's
//! own, sampled at `SAMPLE_HZ` through `BreathingState::step` and `chest_m` as
//! the World drives them: finer than any frame rate a radar measures it at
//! (vigil-core `head_radar_config`, 80 Hz), whose frame-to-frame speed can
//! only be lower. The constant so holds for every radar configuration; each
//! compares it with its own per-frame limit (`radial_speed_limit_m_s`).

use vigil_core::radar::{head_radar_config, BREATHING_PEAK_SURFACE_SPEED_M_S};
use vigil_sim::respiration::{BodyPosition, RespEventKind};
use vigil_world::breathing::BreathingState;

/// How finely the surface speed is sampled, Hz: a millisecond, ten times
/// finer than the head radar's frames at least (asserted).
const SAMPLE_HZ: f64 = 1000.0;

/// Each run's length after a minute's settling, s.
const RUN_S: f64 = 300.0;

/// One case of the sweep.
struct Case {
    label: String,
    asleep: bool,
    peak_m_s: f64,
}

/// The fastest chest-surface speed of breathing, sample to sample at
/// `SAMPLE_HZ`, m/s, for one resident in one context.
fn peak_breath_speed(mut b: BreathingState, rate_bpm: f64, asleep: bool, position: BodyPosition) -> f64 {
    b.rate_bpm = rate_bpm;
    b.asleep = asleep;
    b.position = position;
    let dt = 1.0 / SAMPLE_HZ;
    let n = ((60.0 + RUN_S) * SAMPLE_HZ) as usize;
    let mut prev = f64::NAN;
    let mut peak = 0.0f64;
    for i in 1..=n {
        let t = i as f64 * dt;
        b.step(t, dt);
        let c = b.chest_m(0.0);
        let r = b.respiration();
        let motion = r.moving_at(t)
            || r.moving_at(t - dt)
            || r.events_in(t - dt, t).any(|e| matches!(e.kind, RespEventKind::Cough | RespEventKind::Movement | RespEventKind::Speech));
        if t > 60.0 && prev.is_finite() && !motion {
            peak = peak.max(((c - prev) / dt).abs());
        }
        prev = c;
    }
    peak
}

/// One case: a population profile, at its own excursion or the wing's.
fn case(seed: u64, rate: f64, asleep: bool, pos: BodyPosition, wing: bool) -> Case {
    let mut b = BreathingState::sampled(seed, None);
    if wing {
        b.amplitude_m = if rate >= 22.0 { 0.006 } else { 0.005 };
    }
    let who = if wing { "wing" } else { "population" };
    Case { label: format!("{who} seed {seed}, {rate} /min, asleep {asleep}, {pos:?}"), asleep, peak_m_s: peak_breath_speed(b, rate, asleep, pos) }
}

/// The 768-case sweep: 12 population profiles × (their own excursion, the
/// wing's) × 4 rates × awake/asleep × 4 lying positions, in the order listed
/// (the cases run on several threads; each is deterministic).
fn sweep() -> Vec<Case> {
    let positions = [BodyPosition::Supine, BodyPosition::LeftLateral, BodyPosition::RightLateral, BodyPosition::Prone];
    let mut params = Vec::new();
    for seed in 0..12u64 {
        for rate in [12.0, 16.0, 20.0, 22.0] {
            for asleep in [false, true] {
                for &pos in &positions {
                    for wing in [false, true] {
                        params.push((seed, rate, asleep, pos, wing));
                    }
                }
            }
        }
    }
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let mut out: Vec<(usize, Case)> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|k| {
                let params = &params;
                s.spawn(move || params.iter().enumerate().skip(k).step_by(threads).map(|(i, &(seed, rate, asleep, pos, wing))| (i, case(seed, rate, asleep, pos, wing))).collect::<Vec<_>>())
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().expect("sweep thread")).collect()
    });
    out.sort_by_key(|c| c.0);
    out.into_iter().map(|c| c.1).collect()
}

/// The `q` quantile (nearest rank) of sorted values.
fn quantile(sorted: &[f64], q: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * q).round() as usize]
}

#[test]
fn the_breath_peak_constant_is_the_models_awake_maximum() {
    assert!(SAMPLE_HZ >= 10.0 * head_radar_config().frame_rate_hz);
    let cases = sweep();
    assert_eq!(cases.len(), 768);
    let mut awake: Vec<&Case> = cases.iter().filter(|c| !c.asleep).collect();
    awake.sort_by(|a, b| a.peak_m_s.total_cmp(&b.peak_m_s));
    let top = awake.last().unwrap();
    let mut asleep: Vec<f64> = cases.iter().filter(|c| c.asleep).map(|c| c.peak_m_s).collect();
    asleep.sort_by(|a, b| a.total_cmp(b));
    let awake_sorted: Vec<f64> = awake.iter().map(|c| c.peak_m_s).collect();
    println!(
        "awake p99 {:.6}, max {:.6} m/s ({}); asleep p99 {:.6}, max {:.6} m/s",
        quantile(&awake_sorted, 0.99),
        top.peak_m_s,
        top.label,
        quantile(&asleep, 0.99),
        asleep[asleep.len() - 1]
    );
    // The constant is the awake maximum rounded up to 0.1 mm/s: never below
    // a breath the model makes awake, and no looser than the rounding.
    assert!(top.peak_m_s <= BREATHING_PEAK_SURFACE_SPEED_M_S, "{} m/s ({})", top.peak_m_s, top.label);
    assert!(BREATHING_PEAK_SURFACE_SPEED_M_S - top.peak_m_s < 1e-4, "{} m/s ({})", top.peak_m_s, top.label);
    // Asleep breathing is faster (arousal and recovery breaths): the constant's
    // doc states these, and does not cover it.
    assert!((quantile(&asleep, 0.99) - 0.1106).abs() < 1e-4 && (asleep[asleep.len() - 1] - 0.1566).abs() < 1e-4);
}
