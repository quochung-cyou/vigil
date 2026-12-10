//! How well each apartment's robot knows where it is during the care-home
//! night (D-22): the robot node localises on wheel odometry and its LiDAR
//! scans and drives on that estimate; this runs the wing's scripted night
//! and compares the estimate with the true pose every physics step.
//!
//! Usage:
//!   vigil_localisation_report [--duration S] [--out FILE.json]
//!
//! Prints one line per apartment and, with --out, writes the numbers as JSON
//! with the command and the model checksum (provenance). Exit 1 if any
//! apartment's robot drifted past 0.25 m [D: the planning margin beyond the
//! base radius is 0.04 m (0.27 − 0.23); 0.25 m is the "lost" alarm line].

use std::process::ExitCode;
use vigil_wing::sim::{WingConfig, WingSim};
use vigil_world::Detail;

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let mut cfg = WingConfig { detail: Detail::Log, ..WingConfig::default() };
    if let Some(d) = arg(&args, "--duration").and_then(|s| s.parse().ok()) {
        cfg.duration_s = d;
    }
    if !cfg.perception_model.exists() {
        eprintln!("perception model not found at {} (perception/README.md)", cfg.perception_model.display());
        return ExitCode::FAILURE;
    }
    let model_sha = vigil_wing::output::sha256_hex(&std::fs::read(&cfg.perception_model).unwrap_or_default());
    let run = WingSim::new(cfg.clone()).run();
    let mut ok = true;
    let mut rows = Vec::new();
    for (id, s) in &run.localisation {
        println!(
            "{id}: {} steps ({} moving): RMSE {:.3} m (moving {:.3} m), max {:.3} m, heading RMSE {:.2}°; scans matched {}, odometry only {}, relocalisations {}",
            s.steps, s.moving_steps, s.rmse_m, s.moving_rmse_m, s.max_m, s.heading_rmse_deg, s.scans_matched, s.scans_odometry_only, s.relocalisations
        );
        for p in &s.parked {
            let bias = p.mean_error[0].hypot(p.mean_error[1]);
            println!(
                "  parked {:.1}-{:.1} s at ({:.2}, {:.2}, {:.0}°): bias {:.3} m ({:+.3}, {:+.3}), heading {:+.2}°, spread {:.3} m; scans matched {}",
                p.t0, p.t1, p.pose[0], p.pose[1], p.pose[2].to_degrees(), bias, p.mean_error[0], p.mean_error[1], p.mean_error[2], p.spread_m, p.scans_matched
            );
        }
        if s.max_m > 0.25 {
            ok = false;
        }
        let robot_events: Vec<String> = run
            .apartments
            .iter()
            .find(|(r, _)| r.meta.apartment.as_ref().is_some_and(|a| a.id == *id))
            .map(|(r, _)| r.events.iter().filter(|e| e.source.contains("robot")).map(|e| format!("{:.1} s {:?}", e.t, e.kind)).collect())
            .unwrap_or_default();
        rows.push(serde_json::json!({
            "apartment": id,
            "steps": s.steps,
            "movingSteps": s.moving_steps,
            "rmseM": s.rmse_m,
            "movingRmseM": s.moving_rmse_m,
            "maxM": s.max_m,
            "headingRmseDeg": s.heading_rmse_deg,
            "scansMatched": s.scans_matched,
            "scansOdometryOnly": s.scans_odometry_only,
            "relocalisations": s.relocalisations,
            "robotEvents": robot_events,
            "parked": s.parked.iter().map(|p| serde_json::json!({
                "t0": p.t0, "t1": p.t1, "pose": p.pose, "steps": p.steps,
                "meanErrorXyM": [p.mean_error[0], p.mean_error[1]], "meanHeadingErrorDeg": p.mean_error[2],
                "biasM": p.mean_error[0].hypot(p.mean_error[1]), "spreadM": p.spread_m, "scansMatched": p.scans_matched,
            })).collect::<Vec<_>>(),
        }));
    }
    if let Some(out) = arg(&args, "--out") {
        let doc = serde_json::json!({
            "what": "robot localisation error per apartment, care-home scripted night (vigil-world::localisation)",
            "tags": {"error": "measured (simulation: estimate vs true pose)", "slipModel": "design (vigil-world::wheel_encoders)"},
            "command": args.join(" "),
            "durationS": cfg.duration_s,
            "seed": cfg.seed,
            "perceptionModelSha256": model_sha,
            "apartments": rows,
        });
        if let Err(e) = std::fs::write(out, serde_json::to_string_pretty(&doc).expect("json")) {
            eprintln!("writing {out}: {e}");
            return ExitCode::FAILURE;
        }
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        eprintln!("a robot drifted past 0.25 m");
        ExitCode::FAILURE
    }
}
