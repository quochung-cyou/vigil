//! Provenance every generated file carries: the command, the commit of the
//! source tree the binary was built from (and whether that tree was dirty,
//! with git's object id of its uncommitted diff), and the sha256 of every
//! input file. The commit and the diff are read when the crate is built
//! (build.rs), not from the directory the binary is run in.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::Path;

/// The commit of the tree this crate was built from (build.rs), empty if unknown.
pub const BUILD_COMMIT: &str = env!("VIGIL_BUILD_COMMIT");
/// git's object id of `git diff HEAD --binary` in that tree at build time,
/// empty when the tree had no uncommitted changes, "unknown" if git failed.
pub const BUILD_DIFF: &str = env!("VIGIL_BUILD_DIFF");

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Provenance {
    pub generator: String,
    pub command: String,
    pub commit: Option<String>,
    pub dirty: Option<bool>,
    /// git's object id of the uncommitted diff the binary was built with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_diff: Option<String>,
    pub inputs: Vec<InputFile>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputFile {
    pub path: String,
    pub sha256: String,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_file(p: &Path) -> std::io::Result<String> {
    Ok(sha256_hex(&std::fs::read(p)?))
}

/// (commit, dirty, diff id) from the build-time values.
fn code_state(commit: &str, diff: &str) -> (Option<String>, Option<bool>, Option<String>) {
    if commit.is_empty() {
        return (None, None, None);
    }
    (Some(commit.to_string()), Some(!diff.is_empty()), (!diff.is_empty()).then(|| diff.to_string()))
}

impl Provenance {
    pub fn here(generator: &str, inputs: Vec<InputFile>) -> Self {
        // The command as a record keeps it: the program's file name, tree-relative paths, the last
        // component of a path outside the tree (vigil-provenance), never a machine's folders.
        let command = vigil_provenance::recorded_command(std::env::args());
        let (commit, dirty, build_diff) = code_state(BUILD_COMMIT, BUILD_DIFF);
        Provenance { generator: generator.into(), command, commit, dirty, build_diff, inputs }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_commit_is_the_build_trees_not_the_working_directorys() {
        // Nothing is read at run time, so the directory a binary runs in
        // cannot change it (the old code asked the working directory's git).
        let p = Provenance::here("test", vec![]);
        if BUILD_COMMIT.is_empty() {
            // Built outside a git checkout: the commit is unknown, not guessed.
            assert!(p.commit.is_none() && p.dirty.is_none());
            return;
        }
        assert_eq!(BUILD_COMMIT.len(), 40, "{BUILD_COMMIT:?}");
        assert!(BUILD_COMMIT.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(p.commit.as_deref(), Some(BUILD_COMMIT));
        assert_eq!(p.dirty, Some(!BUILD_DIFF.is_empty()));
    }

    #[test]
    fn clean_dirty_and_unknown_states() {
        assert_eq!(code_state("", ""), (None, None, None));
        assert_eq!(code_state("abc", ""), (Some("abc".into()), Some(false), None));
        assert_eq!(code_state("abc", "d1"), (Some("abc".into()), Some(true), Some("d1".into())));
        assert_eq!(code_state("abc", "unknown"), (Some("abc".into()), Some(true), Some("unknown".into())));
    }
}
