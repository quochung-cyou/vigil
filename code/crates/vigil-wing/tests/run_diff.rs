//! vigil_run_diff's own cases (`vigil_wing::run_diff::check`) on synthetic
//! run folders under the tests' target directory: through the library, each
//! case's exit code and report, and through the binary itself, its exit
//! codes and streams. No home is built, so this runs in phase B.

use std::path::PathBuf;
use std::process::Command;
use vigil_wing::run_diff::check;

fn scratch(what: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{what}-{}-{stamp}", std::process::id()))
}

#[test]
fn every_case_of_the_check_gives_its_exit_code_and_its_report() {
    let dir = scratch("run-diff-check");
    let cases = check::self_check(&dir).unwrap();
    let (code, text) = check::report(&dir, &cases);
    println!("{text}");
    assert_eq!(code, 0, "{text}");
    // Exit 0, 1 and 2 are each a case: identical, a difference, a usage error or an unreadable input.
    for exit in [0, 1, 2] {
        assert!(cases.iter().any(|c| c.expected == exit), "no case exits {exit}");
    }
}

#[test]
fn the_binary_runs_the_check_and_refuses_a_usage_error() {
    let bin = env!("CARGO_BIN_EXE_vigil_run_diff");
    let tmp = scratch("run-diff-bin");
    std::fs::create_dir_all(&tmp).unwrap();
    let out = Command::new(bin).arg("--check").env("TMPDIR", &tmp).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}{}", String::from_utf8_lossy(&out.stderr));
    assert!(stdout.contains("every one as expected (exit 0)") && stdout.contains(&tmp.display().to_string()), "{stdout}");
    let out = Command::new(bin).arg("only-one-folder").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: vigil_run_diff A_DIR B_DIR"));
}
