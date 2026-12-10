//! What the byte-for-byte run tests share (tests/reproducible_outputs.rs,
//! tests/checkpoint_resume.rs): a run written as `vigil_wing_record` writes
//! it. Two such runs are compared by `vigil_wing::run_diff::compare`, the
//! comparison `vigil_run_diff` makes: file by file, whole. Only each
//! apartment's perception timing (`*_perception_timing.json`, `.json.gz` on
//! the site), the host's wall clock, may differ, and with it the manifest
//! entries that name those files.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use vigil_wing::run_diff::{read_folder, Run};
use vigil_wing::{output, HomeRun};

/// A fresh folder of its own under the tests' target directory.
pub fn scratch(what: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{what}-{}-{stamp}", std::process::id()))
}

/// `run` written as `vigil_wing_record` writes it (the run folder, the site
/// folder, both manifests) into `dir`; the two folders' files.
pub fn write(mut run: HomeRun, dir: &Path) -> Run {
    let (out, site) = (dir.join("out"), dir.join("site"));
    let written = output::write_run(&mut run, &out, Some(&site)).unwrap();
    let prov = output::Provenance {
        command: "vigil-wing run test".into(),
        stamp: output::Stamp::Commit("test".into()),
        inputs: Default::default(),
        uncalibrated_aid_places: Vec::new(),
        render_backend: Some(run.cost.camera_backend.into()),
    };
    output::update_manifest(&out, false, &written, &prov).unwrap();
    output::update_manifest(&site, true, &written, &prov).unwrap();
    let read = |dir: &Path| read_folder(dir).unwrap_or_else(|e| panic!("{e}"));
    Run { out: read(&out), site: Some(read(&site)) }
}

// ---- the A1 amendment's rule (tests/checkpoint_resume.rs header, Amendment 5) ----
// The Log window and its points by rule, not by value. Shared so every test
// that asserts against the rule (checkpoint_resume.rs; B45's scripted-night
// test) reads the same code.

/// The Log points' offsets from apt-1's fall latch, steps: what the twin's
/// points had from the latch they were set on (its step 16611), 17377 − 16611
/// and 20500 − 16611 (7.66 s and 38.89 s at dt 0.01 s).
pub const LOG_POINT_OFFSETS: [usize; 2] = [17377 - 16611, 20500 - 16611];

/// The tail the original rule gave the Log window's later point, s: both
/// numbers pre-registered on 2026-11-15, before the first run
/// (tests/checkpoint_resume.rs header): the Log window, 240 s, and its later
/// point, step 20500 at 205.0 s. Not a new number; nothing chosen after a run.
pub const LOG_TAIL_S: f32 = 240.0 - 205.0;

/// The night the latch step is read on: the showcase night at log detail,
/// its whole scripted length (`WingConfig::default`).
pub fn latch_night() -> vigil_wing::WingConfig {
    vigil_wing::WingConfig { detail: vigil_world::world::Detail::Log, ..vigil_wing::WingConfig::default() }
}

/// The latch step: the first step at which apt-1's fall latch
/// (`Liveness::fall_latch`) is true on `latch_night`, read step by step from
/// step 0 as the liveness diagnostic reads it. None: never before the night's
/// end (C1 stops: Amendment 4 (d)). The run is deterministic, so every run of
/// this rule gives the step its first run on the stack gave.
pub fn latch_step() -> Option<usize> {
    latch_search(&mut vigil_wing::WingSim::new(latch_night()))
}

/// The latch search itself, on a run the caller keeps: `sim` is built from
/// `latch_night` and not yet started. It is read step by step from step 0
/// and left at the latch step it returns (None: the latch never came before
/// the night's end), so one run both finds the step and shows the run there
/// (B45's scripted-night test). `latch_step` is this search on a run of its own.
pub fn latch_search(sim: &mut vigil_wing::WingSim) -> Option<usize> {
    assert_eq!(sim.tick(), 0, "the latch search starts at step 0");
    let apt_1 = sim.apts.iter().position(|a| a.id == "apt-1").expect("the wing has apt-1");
    (0..sim.steps()).find(|&step| {
        sim.advance_to(step, vigil_wing::sim::PROGRESS_EVERY_S, &mut |_| {});
        sim.liveness().unwrap()[apt_1].fall_latch
    })
}

/// The Log points' steps from the latch step: `latch` plus each offset.
pub fn log_point_steps(latch: usize) -> [usize; 2] {
    LOG_POINT_OFFSETS.map(|o| latch + o)
}

/// The Log window from the latch step: the showcase night at log detail from
/// t = 0 to the later point plus `LOG_TAIL_S`.
pub fn log_window(latch: usize) -> vigil_wing::WingConfig {
    let night = latch_night();
    let duration_s = log_point_steps(latch)[1] as f32 * night.dt + LOG_TAIL_S;
    vigil_wing::WingConfig { duration_s, ..night }
}
