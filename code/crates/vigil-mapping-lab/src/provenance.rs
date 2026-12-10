//! Which code produced an output: the commit, and the sha256 of any
//! uncommitted diff on top of it (so an output never claims a commit it was
//! not built from).

/// (commit, inputs): the short commit (with "+diff" when the tree has
/// uncommitted changes) and, then, an input naming the diff's sha256.
pub fn code_state() -> (String, Vec<[String; 2]>) {
    let git = |a: &[&str]| std::process::Command::new("git").args(a).output().ok().filter(|o| o.status.success()).map(|o| o.stdout);
    let mut commit = git(&["rev-parse", "--short", "HEAD"]).map(|o| String::from_utf8_lossy(&o).trim().to_string()).unwrap_or_default();
    let mut inputs = Vec::new();
    match git(&["diff", "HEAD", "--binary"]) {
        Some(diff) if !diff.is_empty() => {
            inputs.push([format!("uncommitted code on top of {commit}: sha256 of `git diff HEAD --binary`"), crate::replay::sha256_hex(&diff)]);
            commit.push_str("+diff");
        }
        Some(_) => {}
        None => commit = "unknown (not run from a git checkout)".into(),
    }
    (commit, inputs)
}
