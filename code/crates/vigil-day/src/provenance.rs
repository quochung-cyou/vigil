//! Where a generated file came from: the command, the commit and the sha256
//! of every input, and the folder's `manifest.json` that records it. One
//! writer for the site's recordings folder: vigil-wing's home runs and
//! vigil-day's day file both go through `update_manifest` (it lived in
//! vigil-wing's output.rs, which re-exports it; vigil-wing depends on this
//! crate, so the day could not call it there).

use crate::assemble::sha256_hex;
use std::path::{Path, PathBuf};
use vigil_contract::SiteFileEntry;

/// Where a run's files came from: the command, the code and the inputs.
#[derive(Clone, Debug)]
pub struct Provenance {
    pub command: String,
    /// `git rev-parse HEAD`, with "-dirty" when a tracked file other than the
    /// run's recorded inputs and outputs had uncommitted changes (`stamp_commit`).
    pub commit: String,
    /// Input file → sha256 (the perception model and its sidecar).
    pub inputs: Vec<(String, String)>,
    /// A commissioning run's aid places without their calibration, per
    /// apartment (`HomeRun::uncalibrated_aid_places`); empty for any other
    /// run. Every manifest entry of the run lists them.
    pub uncalibrated_aid_places: Vec<vigil_contract::UncalibratedAidPlace>,
    /// The renderer that made the run's camera images ("cpu" or "gpu",
    /// vigil-optics' backend: vigil-wing `HomeRun::cost.camera_backend`);
    /// None for a writer that renders nothing. Every manifest entry of the
    /// run names it (`SiteFileEntry::render_backend`).
    pub render_backend: Option<String>,
}

fn git(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git").args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// `git -C dir ARGS`'s output as written (not trimmed: `-z` output ends in NUL).
fn git_in(dir: &Path, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The tracked paths `git status --porcelain=v1 -z` names, relative to the
/// repository root (both sides of a rename or copy).
fn changed_paths(z: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut entries = z.split('\0').filter(|e| !e.is_empty());
    while let Some(entry) = entries.next() {
        let Some((xy, path)) = entry.split_at_checked(3) else { continue };
        out.push(path.to_string());
        if xy.starts_with('R') || xy.starts_with('C') {
            out.extend(entries.next().map(str::to_string));
        }
    }
    out
}

/// The commit a run in the repository at `root` is stamped with: `git
/// rev-parse HEAD`, with "-dirty" when a tracked file other than the run's
/// `pinned` paths (repository-relative: its recorded inputs, each in the
/// record by its sha256, and the files it writes) has uncommitted changes.
/// A data input changed in place is named in the record by its content, so
/// it leaves the code's commit certain; any other change does not. (Phase C's
/// day ran with its night outside the tree for this reason, and recorded an
/// absolute path.)
pub fn stamp_commit(root: &Path, pinned: &[String]) -> Option<String> {
    let commit = git_in(root, &["rev-parse", "HEAD"])?.trim().to_string();
    let status = git_in(root, &["status", "--porcelain=v1", "-z", "--untracked-files=no"])?;
    let dirty = changed_paths(&status).iter().any(|p| !pinned.contains(p));
    Some(if dirty { format!("{commit}-dirty") } else { commit })
}

/// `path` relative to the repository root `root` (both resolved), when it
/// lies under it; otherwise as given. A path that does not exist yet (an
/// output directory) is resolved through its parent.
pub fn repo_relative(path: &Path, root: &Path) -> String {
    let resolved = path.canonicalize().ok().or_else(|| {
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        Some(parent.canonicalize().ok()?.join(path.file_name()?))
    });
    resolved
        .and_then(|p| p.strip_prefix(root).ok().map(|r| r.to_string_lossy().replace('\\', "/")))
        .unwrap_or_else(|| path.display().to_string())
}

/// A command-line argument as a run's provenance records it: a path (one
/// that exists, or has a directory part) relative to the repository root
/// `root`; a flag or any other value (a date, a number) as given, so the
/// recorded command runs again as it reads.
pub fn command_arg(a: &str, root: &Path) -> String {
    let p = Path::new(a);
    if a.starts_with('-') || !(a.contains('/') || p.exists()) {
        a.to_string()
    } else {
        repo_relative(p, root)
    }
}

impl Provenance {
    /// This process's command line, the repository's commit (`stamp_commit`:
    /// "-dirty" only for a change outside `inputs` and `outputs`, the files
    /// the run writes) and `inputs`' sha256s, with every path relative to the
    /// repository root and the program by its name, so the record reads the
    /// same from any checkout.
    pub fn now(inputs: &[PathBuf], outputs: &[PathBuf]) -> Result<Provenance, String> {
        let root = git(&["rev-parse", "--show-toplevel"])
            .and_then(|r| Path::new(&r).canonicalize().ok())
            .ok_or("provenance: not inside the repository (git rev-parse --show-toplevel)")?;
        let pinned: Vec<String> = inputs.iter().chain(outputs).map(|p| repo_relative(p, &root)).collect();
        let commit = stamp_commit(&root, &pinned).unwrap_or_else(|| "unknown".into());
        let inputs = inputs
            .iter()
            .map(|p| {
                let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
                Ok((repo_relative(p, &root), sha256_hex(&bytes)))
            })
            .collect::<Result<_, String>>()?;
        let mut args = std::env::args();
        let program = args
            .next()
            .map(|a| Path::new(&a).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or(a))
            .unwrap_or_default();
        let rest = args.map(|a| command_arg(&a, &root));
        Ok(Provenance {
            command: std::iter::once(program).chain(rest).collect::<Vec<_>>().join(" "),
            commit,
            inputs,
            uncalibrated_aid_places: Vec::new(),
            render_backend: None,
        })
    }
}

/// Merge `entries` (file name → its record) into `dir/manifest.json`: one
/// entry per file the directory holds, keyed by name; other generators'
/// entries are kept.
pub fn update_manifest(dir: &Path, entries: &[(String, SiteFileEntry)]) -> Result<PathBuf, String> {
    let path = dir.join("manifest.json");
    let mut doc: serde_json::Value = match std::fs::read(&path) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", path.display()))?,
        Err(_) => serde_json::json!({ "about": "Every generated file in this folder: what made it, from which code and inputs (sha256 of the JSON content; .gz files are its deterministic gzip).", "files": {} }),
    };
    let files = doc
        .get_mut("files")
        .and_then(|f| f.as_object_mut())
        .ok_or(format!("{}: no files object", path.display()))?;
    for (name, entry) in entries {
        files.insert(name.clone(), serde_json::to_value(entry).map_err(|e| e.to_string())?);
    }
    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    std::fs::write(&path, text.as_bytes()).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn provenance_paths_are_relative_to_the_repository_root() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap();
        let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../perception/models/../models");
        assert_eq!(repo_relative(&model, &root), "perception/models");
        // An output directory that does not exist yet, through its parent (the
        // crate's own directory: every checkout has it, unlike code/target).
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vigil-day/not-yet-made");
        assert!(!out.exists());
        assert_eq!(repo_relative(&out, &root), "code/crates/vigil-day/not-yet-made");
        // Outside the repository: as given.
        assert_eq!(repo_relative(Path::new("/nonexistent-root/x"), &root), "/nonexistent-root/x");
    }

    /// The recorded command runs again as it reads: only paths are rewritten
    /// (stage 1 at 45b6af6 recorded `--date code/2026-11-11`).
    #[test]
    fn a_recorded_command_keeps_its_values_and_rewrites_only_paths() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap();
        for value in ["--date", "2026-11-11", "1080", "--force"] {
            assert_eq!(command_arg(value, &root), value);
        }
        let out = format!("{}/../vigil-day/not-yet-made", env!("CARGO_MANIFEST_DIR"));
        assert_eq!(command_arg(&out, &root), "code/crates/vigil-day/not-yet-made");
        // A bare name that exists (tests run in the crate's directory) is a path too.
        assert_eq!(command_arg("Cargo.toml", &root), "code/crates/vigil-day/Cargo.toml");
    }

    /// The variables that send git to another repository, work tree or index than `-C`'s, the five
    /// tools/provenance/git_env.py removes. No test's own git inherits them (#205: on 2026-11-19 a
    /// run with a forced GIT_DIR made a test's `git init` write core.worktree into the shared
    /// repository's config).
    const GIT_REDIRECTS: [&str; 5] = ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY"];

    /// `git -C repo ARGS` in a test repository of its own: none of [`GIT_REDIRECTS`], a fixed
    /// author, no signing. Its stdout, trimmed; a failure fails the test.
    fn test_git(repo: &Path, args: &[&str]) -> String {
        let mut git = std::process::Command::new("git");
        for name in GIT_REDIRECTS {
            git.env_remove(name);
        }
        let out = git
            .arg("-C")
            .arg(repo)
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// [`GIT_REDIRECTS`] is git_env.py's list (and so git_env.sh's, which
    /// tools/provenance/test_git_env.py holds to it): one set of variables in every language.
    #[test]
    fn the_redirects_are_git_env_py_s() {
        let py = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/provenance/git_env.py")).unwrap();
        let want = format!("REDIRECTS = ({})", GIT_REDIRECTS.map(|name| format!("\"{name}\"")).join(", "));
        assert!(py.lines().any(|line| line == want), "tools/provenance/git_env.py has no line {want:?}");
    }

    /// test_git with GIT_DIR, GIT_WORK_TREE and GIT_INDEX_FILE planted in its process's environment,
    /// at paths in this test's own directory: this test binary, run again for this test alone with
    /// them set, makes a repository and a commit through test_git. Both are in the test's
    /// repository, and nothing is at the planted paths. (tools/provenance/test_git_env.py's control
    /// shows the same variables redirect a git that inherits them.)
    #[test]
    fn test_git_keeps_a_planted_git_dir_work_tree_and_index_out() {
        const CHILD: &str = "VIGIL_DAY_PLANTED_GIT_REPO";
        if let Some(repo) = std::env::var_os(CHILD) {
            test_git(Path::new(&repo), &["init", "-q"]);
            test_git(Path::new(&repo), &["commit", "-q", "--allow-empty", "-m", "planted"]);
            return;
        }
        let d = std::env::temp_dir().join(format!("vigil-day-planted-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (repo, planted) = (d.join("repo"), d.join("planted"));
        for dir in [&repo, &planted] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let plant = [("GIT_DIR", "git-dir"), ("GIT_WORK_TREE", "work-tree"), ("GIT_INDEX_FILE", "index")].map(|(k, p)| (k, planted.join(p)));
        let this = format!("{}::test_git_keeps_a_planted_git_dir_work_tree_and_index_out", module_path!().split_once("::").unwrap().1);
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([this.as_str(), "--exact", "--test-threads=1"])
            .env(CHILD, &repo)
            .envs(plant)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&child.stdout);
        assert!(child.status.success() && said.contains(" 1 passed"), "{said}{}", String::from_utf8_lossy(&child.stderr));
        assert_eq!(test_git(&repo, &["log", "--format=%s"]), "planted", "the commit is not in the test's repository");
        assert_eq!(std::fs::read_dir(&planted).unwrap().count(), 0, "something was written at the planted paths");
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// The stamp both ways, in a repository of its own. A recorded data
    /// input (or a file the run writes) changed in place leaves the commit
    /// clean; a changed code file, alone or beside it, makes it "-dirty".
    #[test]
    fn a_changed_data_input_leaves_the_stamp_clean_and_changed_code_makes_it_dirty() {
        let root = std::env::temp_dir().join(format!("vigil-day-stamp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("code")).unwrap();
        let git = |args: &[&str]| test_git(&root, args);
        git(&["init", "-q"]);
        std::fs::write(root.join("code/lib.rs"), "fn f() {}\n").unwrap();
        std::fs::write(root.join("night.json"), "{}\n").unwrap();
        std::fs::write(root.join("manifest.json"), "{}\n").unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "c"]);
        let head = git(&["rev-parse", "HEAD"]);
        let root = root.canonicalize().unwrap();
        let pinned = ["night.json".to_string(), "manifest.json".to_string()];
        assert_eq!(stamp_commit(&root, &pinned).unwrap(), head, "a clean tree");
        std::fs::write(root.join("night.json"), "{\"t\": 1}\n").unwrap();
        std::fs::write(root.join("manifest.json"), "{\"files\": {}}\n").unwrap();
        assert_eq!(stamp_commit(&root, &pinned).unwrap(), head, "a recorded input and an output changed: clean");
        assert_eq!(stamp_commit(&root, &[]).unwrap(), format!("{head}-dirty"), "the same change, not pinned");
        std::fs::write(root.join("code/lib.rs"), "fn f() { g() }\n").unwrap();
        assert_eq!(stamp_commit(&root, &pinned).unwrap(), format!("{head}-dirty"), "a code change beside them");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// `git status --porcelain=v1 -z` entries, a rename's two paths included.
    #[test]
    fn the_status_names_every_changed_path() {
        let z = " M code/lib.rs\0R  new.json\0old.json\0MM web/a b.json\0";
        assert_eq!(changed_paths(z), ["code/lib.rs", "new.json", "old.json", "web/a b.json"]);
        assert!(changed_paths("").is_empty());
    }

    fn entry(sha256: &str, generator: &str) -> SiteFileEntry {
        SiteFileEntry {
            sha256: sha256.into(),
            json_bytes: 2,
            bytes: None,
            source_sha256: None,
            site_sha256: None,
            reduction: None,
            generator: generator.into(),
            command: "test".into(),
            commit: Some("test".into()),
            draft: false,
            inputs: BTreeMap::new(),
            uncalibrated_aid_places: Vec::new(),
            render_backend: None,
        }
    }

    /// A folder's manifest keeps every other generator's records: a second
    /// writer adds or replaces only its own files.
    #[test]
    fn the_manifest_keeps_other_generators_records() {
        let dir = std::env::temp_dir().join(format!("vigil-day-manifest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = update_manifest(&dir, &[("a.json.gz".into(), entry("aa", "vigil-wing 0.1.0"))]).unwrap();
        update_manifest(&dir, &[("day.json".into(), entry("dd", "vigil-day 0.1.0"))]).unwrap();
        update_manifest(&dir, &[("day.json".into(), entry("ee", "vigil-day 0.1.0"))]).unwrap();
        let doc: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let files = doc["files"].as_object().unwrap();
        assert_eq!(files.keys().collect::<Vec<_>>(), ["a.json.gz", "day.json"]);
        assert_eq!(files["a.json.gz"]["generator"], "vigil-wing 0.1.0");
        assert_eq!(files["day.json"]["sha256"], "ee", "a file's own record is replaced");
        assert!(doc["about"].as_str().unwrap().starts_with("Every generated file in this folder"));
        // A manifest without a files object is refused, not overwritten.
        std::fs::write(&path, b"{\"about\": \"x\"}").unwrap();
        assert!(update_manifest(&dir, &[]).unwrap_err().contains("no files object"));
    }
}
