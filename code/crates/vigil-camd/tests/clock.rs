//! camd's frame times across a camd restart.
//!
//! What this proves: the stamp CaptureCamera puts on every frame
//! (`vigil_nodes::sources::device_clock_s`, MonoS: f64 seconds), read in two
//! separate processes started one after the other (camd, then camd restarted),
//! lies on the E-Call bridge's clock (vigil_ecall::serial::monotonic_s, read
//! here before and after) and moves on by the time between the two starts. A
//! stamp from camd's own start (what camd had before) is near 0 in each
//! process and fails both checks.
//! What it does not prove: that the QNX build's CaptureCamera calls it (it
//! only builds for QNX: src/lib.rs, `mod capture`), or that CLOCK_MONOTONIC on
//! QNX counts from boot (the QNX C library's clock_gettime; Linux's does too).

use std::process::Command;
use std::thread::sleep;
use std::time::Duration;
use vigil_ecall::serial::monotonic_s;

/// Set in the child: stamp one frame time and exit.
const CHILD: &str = "VIGIL_CAMD_CLOCK_CHILD";
const STAMP: &str = "VIGIL-CAMD-STAMP ";

/// The child's body: a fresh process that stamps once, as camd does for its first frame.
#[test]
fn camd_process_stamps_one_frame() {
    if std::env::var_os(CHILD).is_some() {
        // stderr: the test harness writes its own lines to stdout. `{}` of an f64
        // is its shortest round-trip decimal, so the parent reads the same value.
        eprintln!("{STAMP}{}", vigil_nodes::sources::device_clock_s().secs());
    }
}

/// Start a fresh "camd" (this test binary, running only the test above) and read its stamp.
fn start_camd() -> f64 {
    let exe = std::env::current_exe().expect("the test binary's path");
    let out = Command::new(exe)
        .args(["--exact", "camd_process_stamps_one_frame", "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .output()
        .expect("starting the child process");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "the child failed: {}{stderr}", String::from_utf8_lossy(&out.stdout));
    let line = stderr.lines().find_map(|l| l.strip_prefix(STAMP)).unwrap_or_else(|| panic!("no stamp in: {stderr}"));
    line.trim().parse().expect("the stamp is a number")
}

#[test]
fn a_camd_restart_keeps_its_frame_times_on_the_bridges_clock() {
    const GAP: f64 = 0.5;
    let before = monotonic_s();
    let first = start_camd();
    sleep(Duration::from_secs_f64(GAP));
    let restarted = start_camd();
    let after = monotonic_s();

    // The stamps are the bridge's clock itself, so they lie between its readings.
    assert!(
        before <= first && first <= restarted && restarted <= after,
        "bridge {before} s, camd {first} s, camd restarted {restarted} s, bridge {after} s"
    );
    // The restart did not take the time back: it moved on by the gap between the starts.
    assert!(restarted - first >= GAP, "camd restarted {GAP} s later, but its stamps moved {} s", restarted - first);
}
