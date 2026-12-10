//! vigil_wing_record's provenance (ledger N-29 (3)): a run that writes its run folder is stamped
//! with the commit from `--commit` or VIGIL_COMMIT, or `--draft`, never from git
//! (vigil-provenance `stamp`), before anything is simulated or written. The runs here have no git
//! to call: PATH is an empty directory, GIT_DIR names none, and no other GIT_* variable is
//! inherited (ruling R5). The dirty-tree refusal is stamp.sh's export in a clean checkout (ruling
//! R2 E1), run here as the recorder's doc writes it. The inputs are the one list
//! (vigil_world::inputs) by content. No home is built.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER: &str = "89abcdef0123456789abcdef0123456789abcdef";

fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("vigil-wing-run-provenance-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The tree this crate is in.
fn tree() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

/// `c` without VIGIL_COMMIT or any inherited GIT_* variable.
fn without_stamp_or_git_env(c: &mut Command) -> &mut Command {
    for (k, _) in std::env::vars_os() {
        if k == "VIGIL_COMMIT" || k.to_string_lossy().starts_with("GIT_") {
            c.env_remove(&k);
        }
    }
    c
}

/// The recorder with no git to call: PATH an empty directory, GIT_DIR none, and of the stamp's
/// environment only `env`.
fn recorder(args: &[&str], env: &[(&str, &str)]) -> Output {
    let no_programs = scratch("no-programs");
    let mut c = Command::new(env!("CARGO_BIN_EXE_vigil_wing_record"));
    without_stamp_or_git_env(&mut c).env("PATH", &no_programs).env("GIT_DIR", "/nonexistent");
    c.envs(env.iter().copied()).args(args).output().unwrap()
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// A run that writes its run folder and is refused its stamp exits 2 before it simulates or writes
/// anything: no commit and no --draft; "+wip", "-dirty", a short id and an empty VIGIL_COMMIT (a
/// failed `$(...)`, what the export leaves when stamp.sh refuses a checkout), by --commit or by
/// VIGIL_COMMIT; --commit and VIGIL_COMMIT that differ; --draft with --commit; --draft with
/// --site-dir. The full rule set is vigil-provenance's vectors (tools/provenance/stamp_vectors.json).
#[test]
fn a_writing_run_without_a_good_stamp_is_refused_before_it_runs() {
    let d = scratch("refused");
    let (wip, dirty, short) = (format!("{SHA}+wip"), format!("{SHA}-dirty"), &SHA[..7]);
    let cases: Vec<(&str, Vec<&str>, Vec<(&str, &str)>, String)> = vec![
        (
            "no commit and no --draft",
            vec![],
            vec![],
            "no commit: give --commit SHA or set VIGIL_COMMIT to the full commit id this run's code is at \
             (tools/provenance/stamp.sh from-checkout), or --draft for a run that publishes nothing"
                .into(),
        ),
        ("+wip by --commit", vec!["--commit", wip.as_str()], vec![], format!("--commit={wip:?} is not a full commit id")),
        (
            "-dirty by VIGIL_COMMIT",
            vec![],
            vec![("VIGIL_COMMIT", dirty.as_str())],
            format!("VIGIL_COMMIT={dirty:?} is not a full commit id"),
        ),
        ("a short id by --commit", vec!["--commit", short], vec![], format!("--commit={short:?} is not a full commit id")),
        ("a short id by VIGIL_COMMIT", vec![], vec![("VIGIL_COMMIT", short)], format!("VIGIL_COMMIT={short:?} is not a full commit id")),
        ("an empty VIGIL_COMMIT", vec![], vec![("VIGIL_COMMIT", "")], "VIGIL_COMMIT is set but empty (a failed $(...)?)".into()),
        (
            "--commit and VIGIL_COMMIT differ",
            vec!["--commit", SHA],
            vec![("VIGIL_COMMIT", OTHER)],
            format!("--commit {SHA} and VIGIL_COMMIT={OTHER} differ: one run, one commit"),
        ),
        (
            "--draft with --commit",
            vec!["--draft", "--commit", SHA],
            vec![],
            "--draft records no commit: give --commit for a stamped run, or --draft, not both".into(),
        ),
        ("--draft with --site-dir", vec!["--draft", "--site-dir", "SITE"], vec![], "--draft: a draft run is never published; drop --site-dir".into()),
    ];
    for (i, (name, extra, env, why)) in cases.into_iter().enumerate() {
        let (out, site) = (d.join(format!("out-{i}")), d.join(format!("site-{i}")));
        let mut args = vec!["--date", "2026-11-11", "--out-dir", out.to_str().unwrap()];
        args.extend(extra.iter().map(|&a| if a == "SITE" { site.to_str().unwrap() } else { a }));
        let o = recorder(&args, &env);
        assert_eq!(o.status.code(), Some(2), "{name}: {}", text(&o));
        assert!(String::from_utf8_lossy(&o.stderr).contains(&why), "{name}: wanted {why:?}, got {}", text(&o));
        assert!(o.stdout.is_empty(), "{name}: the run started: {}", text(&o));
        assert!(!out.exists() && !site.exists(), "{name}: the refusal wrote");
    }
}

/// A run that writes no run folder takes no stamp, whatever VIGIL_COMMIT holds: --plan-only (also
/// with --out-dir, where it writes nothing) and --layout-only exit 0 with no commit and no git,
/// and say nothing of a stamp they were not given; the layout record is the library's.
#[test]
fn a_run_that_writes_no_run_folder_takes_no_stamp() {
    let d = scratch("no-stamp");
    let layout = vigil_wing::output::layout_record_json(&vigil_wing::layout::build()).unwrap();
    for (i, env) in [vec![], vec![("VIGIL_COMMIT", "+wip")]].into_iter().enumerate() {
        let o = recorder(&["--date", "2026-11-11", "--plan-only"], &env);
        assert!(o.status.success() && o.stderr.is_empty(), "{}", text(&o));
        assert!(String::from_utf8_lossy(&o.stdout).contains("apt-1 (seed "), "{}", text(&o));
        let out = d.join(format!("plan-out-{i}"));
        let o = recorder(&["--date", "2026-11-11", "--plan-only", "--out-dir", out.to_str().unwrap()], &env);
        assert!(o.status.success() && o.stderr.is_empty() && !out.exists(), "{}", text(&o));
        let file = d.join(format!("layout-{i}.json"));
        let o = recorder(&["--layout-only", "--out", file.to_str().unwrap()], &env);
        assert!(o.status.success() && o.stderr.is_empty(), "{}", text(&o));
        assert_eq!(std::fs::read(&file).unwrap(), layout);
    }
}

/// `--commit` with `--draft` is refused on every run, writing or not: exit 2 with one message,
/// the shared rule's for the pair, and nothing written. On a run that writes no run folder
/// (--plan-only, also with --out-dir, and --layout-only) either flag alone is not dropped
/// silently: one stderr line says it is ignored, and the run goes on.
#[test]
fn the_stamps_flags_together_are_refused_on_every_run_and_alone_ignored_where_nothing_is_written() {
    let d = scratch("flags");
    let (out, file) = (d.join("out"), d.join("layout.json"));
    let (o, f) = (out.to_str().unwrap(), file.to_str().unwrap());
    let pair = "--draft records no commit: give --commit for a stamped run, or --draft, not both\n";
    let together: [&[&str]; 6] = [
        &["--date", "2026-11-11", "--out-dir", o, "--draft", "--commit", SHA],
        &["--date", "2026-11-11", "--out-dir", o, "--site-dir", f, "--commit", SHA, "--draft"],
        &["--check", "--commit", SHA, "--draft"],
        &["--date", "2026-11-11", "--plan-only", "--draft", "--commit", SHA],
        &["--plan-only", "--out-dir", o, "--commit", SHA, "--draft"],
        &["--layout-only", "--out", f, "--draft", "--commit", SHA],
    ];
    for argv in together {
        let r = recorder(argv, &[("VIGIL_COMMIT", SHA)]);
        assert_eq!(r.status.code(), Some(2), "{argv:?}: {}", text(&r));
        assert_eq!(String::from_utf8_lossy(&r.stderr), pair, "{argv:?}");
        assert!(r.stdout.is_empty() && !out.exists() && !file.exists(), "{argv:?}: {}", text(&r));
    }
    let ignored = "ignored: this run writes no run folder\n";
    let alone: [&[&str]; 5] = [
        &["--date", "2026-11-11", "--plan-only", "--commit", SHA],
        &["--date", "2026-11-11", "--plan-only", "--draft"],
        &["--date", "2026-11-11", "--plan-only", "--out-dir", o, "--draft"],
        &["--layout-only", "--out", f, "--commit", SHA],
        &["--layout-only", "--draft", "--out", f],
    ];
    for argv in alone {
        let r = recorder(argv, &[]);
        assert!(r.status.success(), "{argv:?}: {}", text(&r));
        assert_eq!(String::from_utf8_lossy(&r.stderr), ignored, "{argv:?}");
        assert!(!out.exists(), "{argv:?}");
    }
    assert!(file.exists(), "--layout-only wrote its record");
}

/// git for a test checkout: no inherited GIT_* variable, no user or system configuration (hooks,
/// signing, templates), a fixed author (tools/provenance/test_stamp.py's environment).
fn git(repo: &Path, args: &[&str]) -> String {
    let mut c = Command::new("git");
    without_stamp_or_git_env(&mut c)
        .envs([
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_AUTHOR_NAME", "stamp test"),
            ("GIT_AUTHOR_EMAIL", "stamp@test.invalid"),
            ("GIT_COMMITTER_NAME", "stamp test"),
            ("GIT_COMMITTER_EMAIL", "stamp@test.invalid"),
        ])
        .current_dir(repo);
    let o = c.args(args).output().expect("git is needed to make the test checkout");
    assert!(o.status.success(), "git {args:?}: {}", text(&o));
    String::from_utf8(o.stdout).unwrap().trim().to_string()
}

/// The data step's entry, as the recorder's doc writes it, under `set -euo pipefail`: export the
/// stamp of checkout $2 with stamp.sh ($1), then run the recorder ($4 …) with PATH $3 (no
/// programs) and no git directory.
const EXPORT_THEN_RUN: &str = r#"set -euo pipefail
export VIGIL_COMMIT=$("$1" from-checkout "$2")
printf 'VIGIL_COMMIT=%s\n' "$VIGIL_COMMIT"
exec env PATH="$3" GIT_DIR=/nonexistent "${@:4}""#;

/// The dirty-tree refusal is the documented export (tools/provenance/stamp.sh from-checkout, the
/// one place a stamp asks git), run as written. From a clean checkout it exports the checkout's
/// HEAD, which the run takes: it goes on, to find its model missing. From a checkout with an
/// untracked file stamp.sh refuses; the export succeeds all the same (even under `set -e`) and
/// leaves VIGIL_COMMIT empty, which the run refuses: exit 2, nothing written.
#[test]
fn the_documented_export_stamps_a_clean_checkout_and_a_dirty_one_is_refused() {
    let d = scratch("export");
    let repo = d.join("checkout");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("f.txt"), "one\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let stamp_sh = tree().join("tools/provenance/stamp.sh");
    let no_programs = scratch("no-programs");
    let missing = d.join("no-such-model.onnx");
    let run = |out: &Path| {
        let mut c = Command::new("bash");
        without_stamp_or_git_env(&mut c).envs([("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1")]);
        c.arg("-c").arg(EXPORT_THEN_RUN).arg("bash").arg(&stamp_sh).arg(&repo).arg(&no_programs);
        c.arg(env!("CARGO_BIN_EXE_vigil_wing_record")).args(["--date", "2026-11-11", "--out-dir"]).arg(out);
        c.arg("--model").arg(&missing).output().unwrap()
    };

    let out = d.join("out-clean");
    let o = run(&out);
    let (stdout, stderr) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(stdout.starts_with(&format!("VIGIL_COMMIT={head}\n")), "{}", text(&o));
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(stderr.starts_with("perception model not found at ") && stderr.contains("no-such-model.onnx"), "the stamp was refused: {}", text(&o));
    assert!(!out.exists());

    std::fs::write(repo.join("u.txt"), "untracked\n").unwrap();
    let out = d.join("out-dirty");
    let o = run(&out);
    let (stdout, stderr) = (String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(stdout.starts_with("VIGIL_COMMIT=\n"), "{}", text(&o));
    assert!(stderr.contains("has uncommitted or untracked changes"), "stamp.sh's refusal: {}", text(&o));
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(stderr.contains("VIGIL_COMMIT is set but empty (a failed $(...)?)"), "{}", text(&o));
    assert!(!out.exists());
}

/// One stamped writing run, with no git to call (ruling R5): the showcase night's first 4 s (the
/// shortest span the crate's tests run with perception, tests/reproducible_outputs.rs) at log
/// detail, `--force` (so short a night fails its story check). Every manifest entry records the
/// run's commit and no draft field, the one list of inputs by content (vigil_world::inputs), the
/// command as run and the renderer. It builds the home.
#[test]
fn a_stamped_writing_run_records_its_commit_inputs_and_command_without_git() {
    let d = scratch("stamped-run");
    let out = d.join("run");
    let args = ["--commit", SHA, "--date", "2026-11-11", "--duration", "4", "--detail", "log", "--out-dir", out.to_str().unwrap(), "--force"];
    let o = recorder(&args, &[]);
    let manifest = out.join("manifest.json");
    let stderr = String::from_utf8_lossy(&o.stderr);
    let said: Vec<&str> = stderr.lines().filter(|l| !l.is_empty() && !l.starts_with("note: run with")).collect();
    let tail = said[said.len().saturating_sub(3)..].join(" | ");
    assert!(manifest.exists(), "the stamped run wrote no manifest (exit {:?}): {tail}", o.status.code());
    let files = vigil_contract::read_site_manifest(&std::fs::read(&manifest).unwrap()).unwrap();
    let listed: std::collections::BTreeSet<String> = vigil_provenance::inputs(&vigil_world::inputs::files(&vigil_wing::WingConfig::default().world()).unwrap())
        .unwrap()
        .into_keys()
        .collect();
    assert_eq!(files.len(), 2, "the logs and the wing's overview at log detail: {:?}", files.keys());
    for (name, e) in &files {
        assert_eq!((e.commit.as_deref(), e.draft), (Some(SHA), false), "{name}");
        assert_eq!(e.inputs.keys().cloned().collect::<std::collections::BTreeSet<_>>(), listed, "{name}");
        assert!(e.command.starts_with("vigil_wing_record --commit ") && e.command.contains(" --date 2026-11-11 --duration 4"), "{name}: {}", e.command);
        assert!(e.render_backend.is_some() && e.publish_refusal().is_none(), "{name}");
    }
}

/// The showcase's inputs by content (vigil-provenance `inputs_in`, keyed by tree-relative path)
/// from the one list (vigil_world::inputs) the run reads. In a copy holding only the listed files
/// the record is the tree's; one byte changed in one listed file changes that key's sha256 alone;
/// a file beside them that no run reads (a LOD2 figure, a scene asset's LOD) changes nothing;
/// dropping a file from the list drops its key.
#[test]
fn a_changed_input_changes_its_own_hash_and_an_unread_file_changes_nothing() {
    let files = vigil_world::inputs::files(&vigil_wing::WingConfig::default().world()).unwrap();
    let root = tree();
    let rel = |f: &Path| f.canonicalize().unwrap().strip_prefix(&root).unwrap().to_path_buf();
    let copy = scratch("hash");
    let listed: Vec<PathBuf> = files
        .iter()
        .map(|f| {
            let to = copy.join(rel(f));
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(f, &to).unwrap();
            to
        })
        .collect();
    let record = |paths: &[PathBuf]| vigil_provenance::inputs_in(&copy, paths).unwrap();
    let before = record(&listed);
    assert_eq!(before, vigil_provenance::inputs(&files).unwrap(), "the copy's record is the tree's");
    assert_eq!(before.len(), files.len());

    let changed = |after: &BTreeMap<String, String>| -> Vec<String> {
        after.iter().filter(|(k, v)| before.get(*k) != Some(*v)).map(|(k, _)| k.clone()).collect()
    };
    let figure = copy.join("assets/humans/caregiver.glb");
    let good = std::fs::read(&figure).unwrap();
    let mut bad = good.clone();
    *bad.last_mut().unwrap() ^= 1;
    std::fs::write(&figure, &bad).unwrap();
    assert_eq!(changed(&record(&listed)), ["assets/humans/caregiver.glb"]);
    std::fs::write(&figure, &good).unwrap();

    for unread in ["assets/humans/caregiver_lod2.glb", "assets/scene/plant_lod1.glb"] {
        assert!(!before.contains_key(unread), "{unread} is listed");
        std::fs::copy(root.join(unread), copy.join(unread)).unwrap();
        assert_eq!(record(&listed), before, "{unread} beside the listed files");
    }

    let dropped = record(&listed[1..]);
    assert_eq!(before.keys().filter(|k| !dropped.contains_key(*k)).collect::<Vec<_>>(), ["perception/models/vigilnet_int8.onnx"]);
}
