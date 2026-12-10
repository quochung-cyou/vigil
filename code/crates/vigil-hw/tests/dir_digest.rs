//! `export::dir_digest` in a git repository of the test's own: a directory's digest follows its
//! files' content (#125, corrected in d1a67de5), and the test's git never follows an inherited
//! GIT_DIR (#205).
//!
//! The test's git runs through `repo_git`, which removes the five variables that send git to another
//! repository, work tree, index or object store than the one `-C` names: tools/provenance/git_env.py's
//! REDIRECTS, which `the_redirects_are_git_env_py_s` holds this list to. (On 2026-11-19 a run with a
//! forced GIT_DIR made a test's `git init` write core.worktree into the shared repository's config.)
//! The list is this file's own: vigil-hw is one of the crates tools/cloud/stage_function.py stages for
//! Vigil Cloud's function, which holds vigil-cloud's path dependencies and nothing else, so a path
//! dev-dependency on a crate outside them would not resolve there.

use std::path::Path;
use std::process::Command;
use vigil_hw::export::{digest_lines, dir_digest, sha256_hex};

/// The variables that send git to another repository, work tree, index or object store.
const GIT_REDIRECTS: [&str; 5] = ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY"];

/// `git -C repo ARGS` in a test repository of its own: none of [`GIT_REDIRECTS`] inherited. A
/// failure fails the test.
fn repo_git(repo: &Path, args: &[&str]) {
    let mut git = Command::new("git");
    for name in GIT_REDIRECTS {
        git.env_remove(name);
    }
    let out = git.arg("-C").arg(repo).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A directory's digest follows content: an edit that keeps every file
/// name moves it (the names-only rule before it did not), a newly tracked
/// file moves it, an untracked one does not.
#[test]
fn a_content_only_change_moves_a_directory_digest() {
    let repo = std::env::temp_dir().join(format!("vigil-hw-dir-digest-{}", std::process::id()));
    let crate_dir = repo.join("code/crates/x/src");
    std::fs::create_dir_all(&crate_dir).unwrap();
    std::fs::write(crate_dir.join("lib.rs"), "pub fn f() -> u32 { 1 }\n").unwrap();
    let git = |args: &[&str]| repo_git(&repo, args);
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    let before = dir_digest(&repo, "code/crates/x").expect("a tracked file");
    std::fs::write(crate_dir.join("lib.rs"), "pub fn f() -> u32 { 2 }\n").unwrap();
    let edited = dir_digest(&repo, "code/crates/x").unwrap();
    assert_ne!(edited, before, "an edit inside, with the same file names, moves the digest");
    std::fs::write(crate_dir.join("notes.txt"), "untracked\n").unwrap();
    assert_eq!(dir_digest(&repo, "code/crates/x").unwrap(), edited, "an untracked file does not count");
    git(&["add", "code/crates/x/src/notes.txt"]);
    assert_ne!(dir_digest(&repo, "code/crates/x").unwrap(), edited, "a newly tracked file counts");
    assert_eq!(dir_digest(&repo, "code/crates/none"), None, "nothing tracked there");
}

/// repo_git with every one of [`GIT_REDIRECTS`] planted in its process's environment, at paths in
/// this test's own directory: this test binary, run again for this test alone with them set, makes
/// a repository and tracks a file in it through repo_git, as the digest test does. The file is
/// tracked in the test's repository, and nothing is at the planted paths.
#[test]
fn repo_git_keeps_planted_git_redirects_out() {
    const CHILD: &str = "VIGIL_HW_PLANTED_GIT_REPO";
    if let Some(repo) = std::env::var_os(CHILD) {
        let repo = Path::new(&repo);
        std::fs::write(repo.join("tracked.txt"), "tracked\n").unwrap();
        repo_git(repo, &["init", "-q"]);
        repo_git(repo, &["add", "tracked.txt"]);
        return;
    }
    let d = std::env::temp_dir().join(format!("vigil-hw-planted-git-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let (repo, planted) = (d.join("repo"), d.join("planted"));
    for dir in [&repo, &planted] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let plant = GIT_REDIRECTS.map(|name| (name, planted.join(name.to_lowercase())));
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["repo_git_keeps_planted_git_redirects_out", "--exact", "--test-threads=1"])
        .env(CHILD, &repo)
        .envs(plant)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success() && said.contains(" 1 passed"), "{said}{}", String::from_utf8_lossy(&child.stderr));
    let tracked = digest_lines(vec![("tracked.txt".into(), sha256_hex(b"tracked\n"))]);
    assert_eq!(dir_digest(&repo, "tracked.txt"), Some(tracked), "the file is not tracked in the test's repository");
    assert_eq!(std::fs::read_dir(&planted).unwrap().count(), 0, "something was written at the planted paths");
    std::fs::remove_dir_all(&d).unwrap();
}

/// The list is git_env.py's (and so git_env.sh's, which tools/provenance/test_git_env.py holds to it).
#[test]
fn the_redirects_are_git_env_py_s() {
    let py = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/provenance/git_env.py")).unwrap();
    let want = format!("REDIRECTS = ({})", GIT_REDIRECTS.map(|name| format!("\"{name}\"")).join(", "));
    assert!(py.lines().any(|line| line == want), "tools/provenance/git_env.py has no line {want:?}");
}
