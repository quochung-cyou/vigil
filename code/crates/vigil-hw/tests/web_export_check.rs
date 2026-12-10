//! `vigil_robot_files --check --web-out`, the deploy gate's robot-files-web step: the web export
//! (robot.json, assembly.json and the outputs its manifest records) against a fresh write.
//!
//! The real binary writes an export into this test's own directory, then checks it: a fresh one
//! passes, and one whose robot.json, assembly.json and manifest outputs drifted fails with one line
//! for each. These are the lines tools/verify_patch.sh's robot-files-web step compares with HEAD's
//! (`FAIL ...` lines, then `check: OK` or `check: FAILED`); its self-test's stand-in line is the
//! robot.json one here.
//!
//! The export reads the committed safety report and a copy of the committed MuJoCo report that names
//! the current MJCF, so the test does not depend on the committed reports being current (the gate's
//! mjcf and robot-files-web steps hold those). The binary's git (status, rev-parse, ls-files, for
//! the manifest's stamps alone) only reads; GIT_OPTIONAL_LOCKS=0 keeps `git status` from refreshing
//! the checkout's index.

use std::path::Path;
use std::process::Command;
use vigil_hw::export::sha256_hex;
use vigil_hw::{mjcf, RobotDesign};

#[test]
fn the_web_export_check_passes_a_fresh_write_and_fails_each_drift() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap();
    let d = std::env::temp_dir().join(format!("vigil-hw-web-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let web = d.join("hardware");
    std::fs::create_dir_all(&web).unwrap();
    let mut report: serde_json::Value = serde_json::from_slice(&std::fs::read(repo.join("hardware/robot/mujoco_checks.json")).unwrap()).unwrap();
    report["modelSha256"] = sha256_hex(mjcf::write(&RobotDesign::default()).as_bytes()).into();
    let mujoco = d.join("mujoco_checks.json");
    std::fs::write(&mujoco, serde_json::to_string(&report).unwrap()).unwrap();
    let safety = repo.join("hardware/robot/safety_checks.json");
    // The binary on this export (`--check` first when `check`): whether it succeeded, its stdout's lines.
    let run = |check: bool| -> (bool, Vec<String>) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_vigil_robot_files"));
        if check {
            c.arg("--check");
        }
        c.arg("--web-out").arg(&web).arg("--mujoco").arg(&mujoco).arg("--safety").arg(&safety).arg("--repo").arg(&repo);
        let out = c.env("GIT_OPTIONAL_LOCKS", "0").output().unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect())
    };
    let fails = |lines: &[String]| -> Vec<String> { lines.iter().filter(|l| l.starts_with("FAIL ")).cloned().collect() };

    let (ok, lines) = run(false);
    assert!(ok, "the export was not written: {lines:?}");
    let (ok, lines) = run(true);
    assert!(ok && fails(&lines).is_empty() && lines.last().map(String::as_str) == Some("check: OK"), "a fresh write did not pass: {lines:?}");

    // Drift in each: robot.json's and assembly.json's bytes, and the manifest's record of robot.json.
    for name in ["robot.json", "assembly.json"] {
        let mut body = std::fs::read(web.join(name)).unwrap();
        body.push(b'\n');
        std::fs::write(web.join(name), body).unwrap();
    }
    let mut man: serde_json::Value = serde_json::from_slice(&std::fs::read(web.join("manifest.json")).unwrap()).unwrap();
    man["outputs"]["robot.json"] = "0".repeat(64).into();
    std::fs::write(web.join("manifest.json"), serde_json::to_string_pretty(&man).unwrap()).unwrap();
    let (ok, lines) = run(true);
    let w = web.display();
    assert_eq!(
        fails(&lines),
        [
            format!("FAIL {w}/robot.json differs from a fresh write: rerun vigil_robot_files --web-out"),
            format!("FAIL {w}/manifest.json: outputs[\"robot.json\"] is not the sha256 of a fresh write"),
            format!("FAIL {w}/assembly.json differs from a fresh write: rerun vigil_robot_files --web-out"),
        ],
        "{lines:?}"
    );
    assert!(!ok && lines.last().map(String::as_str) == Some("check: FAILED"), "{lines:?}");
    std::fs::remove_dir_all(&d).unwrap();
}
