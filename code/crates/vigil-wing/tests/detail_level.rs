//! What a run keeps must not change what happens in it: the detail level
//! decides only what is saved (#83b). The scripted night's first 260 s
//! (apt-1's fall response with the depth check and the head radar's
//! breathing check), run once at full detail and
//! once at log detail, must give the same night log for every apartment,
//! field by field, and the same robot depth verdicts and localisation.
//!
//! It also measures what the robot's D435 costs at log detail, where it
//! renders only while a robot is out of its dock (the cost report's "robot
//! D435 render" line), per second a robot is out.
//!
//! Two 260 s nights with the camera pipelines on the CPU backend (about 30 min
//! of wall each on an idle host), so it runs on request:
//! `VIGIL_OPTICS_BACKEND=cpu cargo test --release -p vigil-wing --test detail_level -- --ignored --nocapture`.

use vigil_contract::RobotMode;
use vigil_wing::sim::{HomeRun, WingConfig, WingSim};
use vigil_world::world::Detail;

/// The window, s [D]: past the end of apt-1's breathing check (216.95 s on
/// the showcase night). It also covered apt-3's walking-aid delivery
/// (254.75 s on the landing night) until walker delivery was descoped
/// (2026-11-15); CAREHOME's rewrite of the scripted night may move it.
const WINDOW_S: f32 = 260.0;

/// Seconds the robots were out of their docks, over all apartments.
fn undocked_s(run: &HomeRun) -> f64 {
    let end = run.logs.duration_s;
    run.logs
        .apartments
        .iter()
        .map(|a| {
            let m = &a.robot;
            (0..m.len())
                .filter(|&k| m[k].mode != RobotMode::Docked)
                .map(|k| (m.get(k + 1).map_or(end, |n| n.t) - m[k].t) as f64)
                .sum::<f64>()
        })
        .sum()
}

#[test]
#[ignore = "two 260 s scripted nights on the camera pipelines, about an hour; run with --ignored"]
fn the_scripted_night_at_log_detail_is_the_night_at_full_detail() {
    let night = |detail| WingSim::new(WingConfig { duration_s: WINDOW_S, detail, ..WingConfig::default() }).run();
    let full = night(Detail::Full);
    let log = night(Detail::Log);
    assert!(log.apartments.iter().all(|(r, p)| r.frames.is_empty() && p.frames.is_empty()), "log detail keeps no frames");
    for (f, l) in full.logs.apartments.iter().zip(&log.logs.apartments) {
        let id = &f.apartment_id;
        assert_eq!(l.events, f.events, "{id}: events");
        assert_eq!(l.perceived, f.perceived, "{id}: perceived states");
        assert_eq!(l.breathing, f.breathing, "{id}: breathing estimates");
        assert_eq!(l.robot, f.robot, "{id}: robot modes");
        assert_eq!(l.robot_legs, f.robot_legs, "{id}: errand legs");
        assert_eq!(l.episodes, f.episodes, "{id}: episodes");
        assert_eq!(l.insights, f.insights, "{id}: insights");
        assert_eq!(l.truth, f.truth, "{id}: truth");
    }
    assert_eq!(log.logs.apartments, full.logs.apartments);
    assert_eq!(log.logs.visits, full.logs.visits);
    assert_eq!(log.robot_depth, full.robot_depth, "depth verdicts");
    assert_eq!(log.localisation, full.localisation, "localisation");
    // The night did what it is here for: a depth verdict.
    assert!(full.robot_depth.iter().any(|(_, v)| !v.is_empty()), "no depth verdict in {WINDOW_S} s");
    let out = undocked_s(&log);
    let d435 = log.cost.apartments.depth_render.as_secs_f64();
    for (name, run) in [("full", &full), ("log", &log)] {
        eprintln!("{name} detail:");
        for line in run.cost.lines() {
            eprintln!("  {line}");
        }
    }
    eprintln!(
        "log detail: robot D435 render {d435:.1} thread-s over {out:.1} robot-s out of the dock ({:.3} thread-s per robot-second out; {:.2} % of the run's apartment cost)",
        d435 / out.max(1e-9),
        100.0 * d435 / log.cost.apartments.total().as_secs_f64()
    );
    assert!(d435 > 0.0 && out > 0.0);
}
