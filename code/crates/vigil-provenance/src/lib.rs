//! The commit a generated file is stamped with, its inputs by content and the command that made
//! it (ledger N-29).
//!
//! A stamp never asks git. Run from a copy of the tree (a git-archive scratch under the ignored
//! code/target-*/), git finds the enclosing repository, so its HEAD and its dirty state were
//! recorded for code that is not theirs, and a HEAD that moved during a run mixed commits in one
//! output. The commit comes from the run instead, `--commit SHA` or [`ENV`], exported once by the
//! entry point (`tools/provenance/stamp.sh from-checkout`, the one place that asks git, and only
//! of a clean checkout of its own), so every step of a run records the same one.
//!
//! One rule set for Rust, Python (tools/provenance/stamp.py) and shell (tools/provenance/stamp.sh),
//! written once in tools/provenance/stamp_vectors.json, which each language's tests run:
//! - a commit is a full id, 40 lower-case hex digits; "+wip", "-dirty", short, upper-case, empty
//!   and differing (`--commit` against [`ENV`]) values are refused;
//! - a run that publishes nothing says so (`--draft`) and records `"draft": true` and no commit;
//!   a run with neither is refused, so no run becomes a draft by forgetting;
//! - inputs are recorded by content, `{tree-relative path: sha256}`, from the tree this code was
//!   built from; a symlink or a path outside that tree is refused (data from outside is pinned by
//!   an in-tree sums file, as tools/radio/SHA256SUMS pins the FDTD channel set);
//! - the command keeps the program's file name, tree-relative paths, and only the last component
//!   of a path outside the tree, so no machine's directories reach published data and a rerun
//!   records the same bytes.
//!
//! Whether the inputs are committed with those bytes at the stamped commit is the gate's check on
//! a real checkout (tools/provenance/data_checks.py), not this crate's.

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

/// The environment variable a run's commit comes from when `--commit` is not given.
pub const ENV: &str = "VIGIL_COMMIT";

/// What a run is stamped with: the commit its code is at, or nothing because it publishes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stamp {
    Commit(String),
    Draft,
}

impl Stamp {
    /// The commit, for a stamped run.
    pub fn commit(&self) -> Option<&str> {
        match self {
            Stamp::Commit(c) => Some(c),
            Stamp::Draft => None,
        }
    }

    /// The stamp as a record's JSON fields: `{"commit": sha}` or `{"draft": true}`.
    pub fn fields(&self) -> serde_json::Map<String, serde_json::Value> {
        let mut m = serde_json::Map::new();
        match self {
            Stamp::Commit(c) => m.insert("commit".into(), c.clone().into()),
            Stamp::Draft => m.insert("draft".into(), true.into()),
        };
        m
    }
}

/// A full commit id: 40 lower-case hex digits.
pub fn is_commit_id(v: &str) -> bool {
    v.len() == 40 && v.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn checked(value: &str, source: &str) -> Result<String, String> {
    if value.is_empty() {
        return Err(format!("{source} is set but empty (a failed $(...)?)"));
    }
    if !is_commit_id(value) {
        return Err(format!(
            "{source}={value:?} is not a full commit id (40 lower-case hex digits; \"+wip\", \"-dirty\" and short ids are refused)"
        ));
    }
    Ok(value.to_string())
}

/// This run's stamp from its `--commit` argument (if given), `--draft` flag and [`ENV`].
pub fn stamp(commit_arg: Option<&str>, draft: bool) -> Result<Stamp, String> {
    if draft {
        return stamp_from(commit_arg, None, true);
    }
    let env = match std::env::var_os(ENV) {
        None => None,
        Some(v) => Some(
            v.into_string()
                .map_err(|v| format!("{ENV}={v:?} is not a full commit id (not UTF-8)"))?,
        ),
    };
    stamp_from(commit_arg, env.as_deref(), false)
}

/// [`stamp`] with the environment's value given (`None`: unset), for tests and callers that
/// already read it.
pub fn stamp_from(
    commit_arg: Option<&str>,
    env: Option<&str>,
    draft: bool,
) -> Result<Stamp, String> {
    if draft {
        return match commit_arg {
            Some(_) => Err(
                "--draft records no commit: give --commit for a stamped run, or --draft, not both"
                    .into(),
            ),
            None => Ok(Stamp::Draft),
        };
    }
    let arg = commit_arg.map(|c| checked(c, "--commit")).transpose()?;
    let env = env.map(|c| checked(c, ENV)).transpose()?;
    match (arg, env) {
        (Some(a), Some(e)) if a != e => Err(format!(
            "--commit {a} and {ENV}={e} differ: one run, one commit"
        )),
        (Some(c), _) | (None, Some(c)) => Ok(Stamp::Commit(c)),
        (None, None) => Err(format!(
            "no commit: give --commit SHA or set {ENV} to the full commit id this run's code is at \
             (tools/provenance/stamp.sh from-checkout), or --draft for a run that publishes nothing"
        )),
    }
}

/// The tree this code was built from: three levels above this crate's manifest
/// (code/crates/vigil-provenance), never asked of git. A binary built in one tree refuses
/// another tree's files as inputs, because the code that ran is the first tree's.
pub fn tree_root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .expect("code/crates/vigil-provenance sits three levels under the tree");
        root.canonicalize().unwrap_or_else(|_| root.to_path_buf())
    })
}

fn posix(rel: &Path) -> Result<String, String> {
    let parts = rel
        .components()
        .map(|c| match c {
            Component::Normal(s) => s
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{} is not UTF-8", rel.display())),
            _ => Err(format!("{} is not a plain relative path", rel.display())),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    })
}

/// sha256 of a file's bytes, lower-case hex.
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// `paths` by content in the tree this code was built from ([`tree_root`]).
pub fn inputs<P: AsRef<Path>>(paths: &[P]) -> Result<BTreeMap<String, String>, String> {
    inputs_in(tree_root(), paths)
}

/// `paths` by content in the tree `root`: each file by its tree-relative path and sha256, a
/// directory by every regular file under it. A symlink, a path outside `root` or a path that does
/// not exist is refused.
pub fn inputs_in<P: AsRef<Path>>(
    root: &Path,
    paths: &[P],
) -> Result<BTreeMap<String, String>, String> {
    let root = root
        .canonicalize()
        .map_err(|e| format!("tree root {}: {e}", root.display()))?;
    let mut out = BTreeMap::new();
    for p in paths {
        add_input(&root, p.as_ref(), &mut out)?;
    }
    Ok(out)
}

fn add_input(root: &Path, p: &Path, out: &mut BTreeMap<String, String>) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(p).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("input {}: does not exist", p.display()),
        _ => format!("input {}: {e}", p.display()),
    })?;
    if meta.file_type().is_symlink() {
        return Err(format!(
            "input {}: is a symlink; give the file it names",
            p.display()
        ));
    }
    let real = p
        .canonicalize()
        .map_err(|e| format!("input {}: {e}", p.display()))?;
    let rel = real.strip_prefix(root).map_err(|_| {
        format!(
            "input {}: is outside the tree {} (pin data from outside the tree by an in-tree sums file, as tools/radio/SHA256SUMS does)",
            p.display(),
            root.display()
        )
    })?;
    if meta.is_dir() {
        let mut children = std::fs::read_dir(&real)
            .and_then(|d| {
                d.map(|e| e.map(|e| e.path()))
                    .collect::<Result<Vec<_>, _>>()
            })
            .map_err(|e| format!("input {}: {e}", p.display()))?;
        children.sort();
        for c in children {
            add_input(root, &c, out)?;
        }
    } else if meta.is_file() {
        out.insert(posix(rel)?, sha256_file(&real)?);
    } else {
        return Err(format!(
            "input {}: is not a regular file or directory",
            p.display()
        ));
    }
    Ok(())
}

/// This process's command line as a record keeps it, from the working directory, in the tree
/// this code was built from.
pub fn recorded_command<I: IntoIterator<Item = String>>(argv: I) -> String {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    recorded_command_in(tree_root(), &cwd, argv)
}

/// One path as a record or a printout keeps it, from the working directory, in the tree this code
/// was built from: the rule of every word of [`recorded_command`] after the program's.
pub fn recorded_path(word: &str) -> String {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    recorded_word(tree_root(), &cwd, word)
}

/// `argv` as a record keeps it: the program by its file name; each word that names a path (it
/// has a `/`, or exists from `cwd`), also as a flag's `=value`, by its path in `root` when it
/// resolves there, and by its last component when it lies outside; every other word as given, so
/// the recorded command reads as it ran.
pub fn recorded_command_in<I: IntoIterator<Item = String>>(
    root: &Path,
    cwd: &Path,
    argv: I,
) -> String {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    argv.into_iter()
        .enumerate()
        .map(|(i, a)| {
            if i == 0 {
                last_component(&a)
            } else {
                recorded_arg(&root, cwd, &a)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn last_component(a: &str) -> String {
    Path::new(a)
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned)
        .unwrap_or_else(|| a.to_string())
}

fn recorded_arg(root: &Path, cwd: &Path, a: &str) -> String {
    if a.starts_with('-') {
        return match a.split_once('=') {
            Some((flag, value)) => format!("{flag}={}", recorded_word(root, cwd, value)),
            None => a.to_string(),
        };
    }
    recorded_word(root, cwd, a)
}

fn recorded_word(root: &Path, cwd: &Path, a: &str) -> String {
    if a.is_empty() {
        return String::new();
    }
    let given = Path::new(a);
    let abs = if given.is_absolute() {
        given.to_path_buf()
    } else {
        cwd.join(given)
    };
    if !(a.contains('/') || abs.exists()) {
        return a.to_string();
    }
    // A word holding `//` (a URL's) is not taken for directories not made yet.
    match resolved(&abs, !a.contains("//")) {
        Some(r) => match r.strip_prefix(root) {
            Ok(rel) => posix(rel).unwrap_or_else(|_| last_component(a)),
            Err(_) => last_component(a),
        },
        None if given.is_absolute() => match given.strip_prefix(root) {
            Ok(rel) if rel.components().all(|c| matches!(c, Component::Normal(_))) => {
                posix(rel).unwrap_or_else(|_| last_component(a))
            }
            _ => last_component(a),
        },
        None => a.to_string(),
    }
}

/// `abs` resolved; a path that does not exist yet (an output) through its parent, and with `deep`
/// one several directories down through its nearest existing ancestor, the missing components
/// appended as given. None when a missing component is not a plain name (a `..` under a directory
/// that does not exist), or without `deep` when the parent does not exist either.
fn resolved(abs: &Path, deep: bool) -> Option<PathBuf> {
    let mut missing = Vec::new();
    let mut at = abs;
    loop {
        if let Ok(r) = at.canonicalize() {
            return Some(missing.iter().rev().fold(r, |p, c| p.join(c)));
        }
        if !deep && !missing.is_empty() {
            return None;
        }
        match at.components().next_back()? {
            Component::Normal(c) => missing.push(c),
            _ => return None,
        }
        at = at.parent()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commit_id_is_exactly_forty_lower_case_hex_digits() {
        assert!(is_commit_id(&"a".repeat(40)));
        assert!(!is_commit_id(&"a".repeat(39)));
        assert!(!is_commit_id(&"A".repeat(40)));
        assert!(!is_commit_id(&format!("{}\n", "a".repeat(39))));
    }

    #[test]
    fn the_fields_are_a_commit_or_a_draft_never_both() {
        let c = Stamp::Commit("a".repeat(40)).fields();
        assert_eq!(c.len(), 1);
        assert_eq!(c["commit"], "a".repeat(40));
        let d = Stamp::Draft.fields();
        assert_eq!(d.len(), 1);
        assert_eq!(d["draft"], true);
        assert_eq!(Stamp::Draft.commit(), None);
    }

    /// An output several directories down that does not exist yet is recorded by its tree path,
    /// relative or absolute, from the working directory or below it; a path that exists, or whose
    /// parent does, resolves as it did through its parent alone.
    #[test]
    fn a_path_not_made_yet_resolves_through_its_nearest_existing_ancestor() {
        let base = std::env::temp_dir().join(format!("vigil-provenance-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("tree/code/src")).unwrap();
        std::fs::write(base.join("tree/code/src/a.rs"), "").unwrap();
        std::os::unix::fs::symlink("a.rs", base.join("tree/code/src/link")).unwrap();
        std::os::unix::fs::symlink("gone", base.join("tree/code/src/dangling")).unwrap();
        let root = base.join("tree").canonicalize().unwrap();
        let code = root.join("code");
        let word = |cwd: &Path, a: &str| recorded_word(&root, cwd, a);
        // phase C's case: from code/, with code/target not made yet.
        assert_eq!(word(&code, "target/regen/home"), "code/target/regen/home");
        assert_eq!(word(&code, "./target/regen/home"), "code/target/regen/home");
        assert_eq!(word(&code.join("src"), "../target/regen/home/x.json"), "code/target/regen/home/x.json");
        assert_eq!(word(&code, &format!("{}/web/public/r/x.json", root.display())), "web/public/r/x.json");
        assert_eq!(word(&code, "../../out/new/deep"), "deep");
        // An absolute path through a `..` that exists, several levels down (before: its last
        // component only, as the path held a `..`).
        let roundabout = format!("{}/code/../web/a/b", root.display());
        assert_eq!(word(&code, &roundabout), "web/a/b");
        // A `..` under a directory not made yet resolves nothing; a URL stays as given.
        assert_eq!(resolved(&code.join("new/../x/y"), true), None);
        assert_eq!(word(&code, "https://example.org/a/b"), "https://example.org/a/b");
        // The rule before: the path itself, else its parent and its file name. Without `deep` it
        // is that rule; with it, it differs only where that rule resolved nothing.
        let before = |abs: &Path| abs.canonicalize().ok().or_else(|| Some(abs.parent()?.canonicalize().ok()?.join(abs.file_name()?)));
        for rel in ["", "code", "code/src", "code/src/a.rs", "code/src/link", "code/src/dangling", "code/src/new.rs", "code/new", "code/src/a.rs/x", "code/..", "code/src/../src/a.rs", "code/new/deeper", "new/../x"] {
            let abs = root.join(rel);
            assert_eq!(resolved(&abs, false), before(&abs), "{rel}");
            if before(&abs).is_some() {
                assert_eq!(resolved(&abs, true), before(&abs), "{rel}");
            }
        }
        assert_eq!(resolved(&root.join("code/new/deeper"), true), Some(code.join("new/deeper")));
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// One path by the command's rule, in the tree this code was built from: a path in the tree
    /// by its tree-relative path, one outside by its last component, a plain word as given.
    #[test]
    fn a_printed_path_names_no_machine_folder() {
        let manifest = tree_root().join("code/crates/vigil-provenance/Cargo.toml");
        assert_eq!(recorded_path(manifest.to_str().unwrap()), "code/crates/vigil-provenance/Cargo.toml");
        assert_eq!(recorded_path("/vigil-provenance-no-such-folder/runs/x.json"), "x.json");
        assert_eq!(recorded_path("pooled"), "pooled");
    }
}
