//! A run's written files are byte-reproducible. The showcase night's first
//! 4 s (the shortest span the crate's tests run with perception: every room
//! node's camera through the INT8 model, 20 frames per apartment, the
//! resident in bed and in view), run twice with the same seeds, writes the
//! same files with the same bytes into the run folder and the site folder,
//! but for each apartment's perception timing (`*_perception_timing.json`,
//! `.json.gz` on the site): the room node's inference times, the host's wall
//! clock. Those must be there, one per perception frame at the frame's time.
//! Nothing is masked: every other file is compared whole. The folder
//! manifests name every file's sha256, so their entries for the timing files
//! may differ; every other entry must be equal (`vigil_wing::run_diff`,
//! vigil_run_diff's comparison).

mod common;

use common::{scratch, write};
use vigil_contract::{PerceptionRecording, PerceptionTiming};
use vigil_wing::run_diff::{self, is_timing, Folder, Run};
use vigil_wing::{output, WingConfig, WingSim};

/// Simulated seconds of the showcase night each run covers.
const WINDOW_S: f32 = 4.0;

fn run_once(dir: &std::path::Path) -> Run {
    write(WingSim::new(WingConfig { duration_s: WINDOW_S, ..WingConfig::default() }).run(), dir)
}

/// The run folder's perception timing: one entry per perception frame, at its time, measured.
fn check_timing(out: &Folder) -> usize {
    let mut apartments = 0;
    for (name, bytes) in out.iter().filter(|(n, _)| n.ends_with("_perception.json")) {
        let perception: PerceptionRecording = serde_json::from_slice(bytes).unwrap();
        assert!(!String::from_utf8_lossy(bytes).contains("latencyMs"), "{name}: carries a measured time");
        let tname = output::perception_timing_file(&perception.recording);
        let timing: PerceptionTiming = serde_json::from_slice(out.get(&tname).unwrap_or_else(|| panic!("no {tname} beside {name}"))).unwrap();
        assert_eq!(timing.recording, perception.recording, "{tname}");
        assert_eq!(timing.frames.len(), perception.frames.len(), "{tname}: one per perception frame");
        assert!(!timing.frames.is_empty(), "{name}: no perception frame in {WINDOW_S} s");
        for (t, f) in timing.frames.iter().zip(&perception.frames) {
            assert_eq!(t.t, f.t, "{tname}: at the frame's time");
            assert!(t.latency_ms.is_finite() && t.latency_ms > 0.0, "{tname}: {} ms at t = {}", t.latency_ms, t.t);
        }
        apartments += 1;
    }
    apartments
}

#[test]
fn two_runs_of_the_same_window_write_the_same_bytes_but_for_the_perception_timing() {
    let base = scratch("reproducible-outputs");
    let a = run_once(&base.join("a"));
    let b = run_once(&base.join("b"));

    let diff = run_diff::compare(&a, &b, None).unwrap_or_else(|e| panic!("{e}"));
    assert!(diff.identical, "two runs of the same {WINDOW_S} s differ:\n  {}", diff.lines().join("\n  "));

    // What was compared: every apartment's recording and perception, the logs, the
    // wing, in both folders; the timing beside each perception, in both.
    let (out_a, site_a, out_b) = (&a.out, a.site.as_ref().unwrap(), &b.out);
    assert_eq!(check_timing(out_a), 8);
    assert_eq!(check_timing(out_b), 8);
    assert_eq!(out_a.keys().filter(|n| is_timing(n)).count(), 8);
    assert_eq!(site_a.keys().filter(|n| is_timing(n)).count(), 8);
    assert!(out_a.contains_key("wing_night.json") && out_a.contains_key("wing_night_log.json"));
    assert_eq!(out_a.keys().filter(|n| !is_timing(n) && n.as_str() != "manifest.json").count(), 2 * 8 + 2);
    assert_eq!(site_a.len(), out_a.len());
    for (name, bytes) in site_a.iter().filter(|(n, _)| is_timing(n)) {
        let plain = name.strip_suffix(".gz").unwrap();
        assert_eq!(output::gunzip(bytes).unwrap(), out_a[plain], "{name}: the site copy is the run file");
    }
}
