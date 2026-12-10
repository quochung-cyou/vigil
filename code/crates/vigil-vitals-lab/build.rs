//! The code a vitals-lab binary is built from, for the provenance every
//! output carries (src/provenance.rs): the commit of the source tree and, if
//! the tree had uncommitted changes, git's object id of `git diff HEAD
//! --binary` (computed by `git hash-object`). Read at build time in the
//! crate's own directory, so an output names the tree its binary came from,
//! not the checkout it happens to be run from.
//!
//! Rebuilt when the workspace's crates, its lock file or the tree's git HEAD
//! or index change. Without git (or outside a checkout) both are empty and
//! the provenance says the commit is unknown.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn git(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let o = Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
    o.status.success().then_some(o.stdout)
}

fn text(b: Vec<u8>) -> String {
    String::from_utf8_lossy(&b).trim().to_string()
}

fn object_id(dir: &Path, data: &[u8]) -> Option<String> {
    let mut c = Command::new("git").arg("-C").arg(dir).args(["hash-object", "--stdin"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().ok()?;
    c.stdin.take()?.write_all(data).ok()?;
    let o = c.wait_with_output().ok()?;
    o.status.success().then(|| text(o.stdout))
}

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let dir = Path::new(&dir);
    let workspace = dir.join("../..");
    println!("cargo:rerun-if-changed={}", workspace.join("crates").display());
    println!("cargo:rerun-if-changed={}", workspace.join("Cargo.lock").display());
    if let Some(g) = git(dir, &["rev-parse", "--absolute-git-dir"]).map(text) {
        println!("cargo:rerun-if-changed={g}/HEAD");
        println!("cargo:rerun-if-changed={g}/index");
    }
    let commit = git(dir, &["rev-parse", "HEAD"]).map(text).unwrap_or_default();
    let diff = match git(dir, &["diff", "HEAD", "--binary"]) {
        Some(d) if !d.is_empty() => object_id(dir, &d).unwrap_or_else(|| "unknown".into()),
        Some(_) => String::new(),
        None if commit.is_empty() => String::new(),
        None => "unknown".into(),
    };
    println!("cargo:rustc-env=VIGIL_BUILD_COMMIT={commit}");
    println!("cargo:rustc-env=VIGIL_BUILD_DIFF={diff}");
}
