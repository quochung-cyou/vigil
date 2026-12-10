//! Regression: simulated person + radar physics -> product breathing estimator.
//!
//! Target [D, PLAN §3]: |estimate - truth| <= 1 breath/min, where truth is the
//! exact mean simulated rate over the same 20 s window. Body and material
//! values are the mid-range defaults of `BedsideBreathing` [M].

use vigil_bench::breathing::run;
use vigil_core::radar::RadarConfig;
use vigil_radar::breathing::{AppState, BreathingConfig, BreathingProcessor};
use vigil_sim::radar::{RadarPose, RadarSim, Scatterer, StaticAndPeople};
use vigil_sim::scenario::BedsideBreathing;
use vigil_sim::vec3::V3;

#[test]
fn nominal_bedside_robot_one_metre() {
    let r = run(
        &BedsideBreathing::default(),
        &BreathingConfig::default(),
        90.0,
    );
    assert!(
        r.stats.estimates >= 6,
        "only {} estimates",
        r.stats.estimates
    );
    assert!(
        r.worst_error_bpm <= 1.0,
        "worst error {:.2} bpm",
        r.worst_error_bpm
    );
    assert!(
        r.worst_distance_error_m < 0.12,
        "distance error {:.3} m",
        r.worst_distance_error_m
    );
}

/// The robot's bedside working range (PLAN §5.4: 0.5-1.5 m), bare chip, all rates 6-40 bpm.
#[test]
fn robot_working_range_all_rates() {
    let mut failures = Vec::new();
    for &rate in &[6.0, 9.0, 12.0, 18.0, 24.0, 30.0, 40.0] {
        for &dist in &[0.5, 1.0, 1.5] {
            let sc = BedsideBreathing {
                rate_bpm: rate,
                distance_m: dist,
                seed: (rate * 10.0 + dist * 100.0) as u64,
                ..Default::default()
            };
            let r = run(&sc, &BreathingConfig::default(), 80.0);
            if r.stats.estimates == 0 || r.worst_error_bpm > 1.0 {
                failures.push(format!(
                    "rate {rate} bpm at {dist} m: SNR {:.1} dB, {} estimates, worst {:.2} bpm, {} restarts",
                    r.chest_snr_db, r.stats.estimates, r.worst_error_bpm, r.stats.large_motion_restarts
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn empty_room_reports_no_presence() {
    let cfg = RadarConfig::breathing_default(0.3, 2.0);
    let pose = RadarPose::looking_at(V3::new(0.0, 0.0, 2.4), V3::new(0.0, 0.0, 0.0));
    let floor = Scatterer {
        pos: V3::new(0.0, 0.0, 0.0),
        rcs_m2: 0.5,
        reflectivity: 0.3,
        path_loss: 1.0,
    };
    let scene = StaticAndPeople {
        fixed: vec![floor],
        people: vec![],
        cover_loss: 1.0,
    };
    let mut sim = RadarSim::new(cfg.clone(), pose, 3);
    let mut proc = BreathingProcessor::new(cfg.clone(), BreathingConfig::default());
    let mut estimates = 0;
    for f in 0..(30.0 * cfg.frame_rate_hz) as usize {
        if proc
            .push(&sim.frame(f as f64 / cfg.frame_rate_hz, &scene))
            .is_some()
        {
            estimates += 1;
        }
    }
    assert_eq!(estimates, 0);
    assert_eq!(proc.state(), AppState::NoPresence);
}
