//! Which recording a stream belongs to.
//!
//! Clips are rendered from a run's plain recording; stream.json carries that
//! file's sha256 (`recordingSha256`). The site serves reduced copies instead
//! (an apartment's keyframes, gzipped; vigil-wing output::site_recording),
//! which keep the episodes, the meta and the first and last frame but not
//! every frame. A published stream is checked against its site copy through
//! the copy's folder manifest (vigil_contract::SiteFileEntry): the copy must
//! be the file the manifest describes (`sha256` of its JSON), and the stream's
//! recording must be the one the copy was reduced from (`sourceSha256`).

use sha2::{Digest, Sha256};
use std::path::Path;
use vigil_contract::SiteFileEntry;

/// A recording file's JSON text: plain, or gzip (told by its magic bytes;
/// the one reader, vigil_contract::fixtures::read_json_bytes).
pub fn read_text(path: &Path) -> Result<String, String> {
    let bytes = vigil_contract::fixtures::read_json_bytes(path).map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The sha256 of the plain recording a site copy was reduced from, from the
/// copy's folder manifest (`site_files`, `files[<file name>]`), after
/// checking that `text` is the copy the manifest describes.
pub fn site_source_sha256(site_files: &Path, recording: &Path, text: &str) -> Result<String, String> {
    let doc: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(site_files).map_err(|e| format!("{}: {e}", site_files.display()))?,
    )
    .map_err(|e| format!("{}: {e}", site_files.display()))?;
    let name = recording.file_name().and_then(|n| n.to_str()).ok_or("recording path has no file name")?;
    let entry = doc
        .get("files")
        .and_then(|f| f.get(name))
        .ok_or_else(|| format!("{}: no files[{name:?}] entry", site_files.display()))?;
    let entry: SiteFileEntry =
        serde_json::from_value(entry.clone()).map_err(|e| format!("{}: files[{name:?}]: {e}", site_files.display()))?;
    let sha = hex(text.as_bytes());
    if sha != entry.sha256 {
        return Err(format!("{name}: its JSON's sha256 {sha} is not the one {} records ({})", site_files.display(), entry.sha256));
    }
    entry
        .source_sha256
        .ok_or_else(|| format!("{}: files[{name:?}] is not a reduced copy (no sourceSha256)", site_files.display()))
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// An input of a stream folder's provenance record (`write_provenance`).
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// A file of this repository, by its sha256.
    File(std::path::PathBuf),
    /// One record of a per-file manifest (`files[name]`, vigil_contract::SiteFileEntry), keyed
    /// `<manifest path>#<name>`, by that record's own `sha256`: a stream depends on its own
    /// recording's entry of recordings/manifest.json, and records other generators add beside
    /// it (day.json's) leave its record valid (B-23; tools/provenance checks both kinds).
    Entry { manifest: std::path::PathBuf, name: String },
}

/// The `sha256` that the per-file manifest `text` records for `name` (`files[name].sha256`).
pub fn entry_sha256(text: &str, name: &str) -> Result<String, String> {
    let doc: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    doc.get("files")
        .and_then(|f| f.get(name))
        .and_then(|e| e.get("sha256"))
        .and_then(|s| s.as_str())
        .map(str::to_string)
        .ok_or_else(|| format!("no files[{name:?}].sha256"))
}

/// The commit a stream's clips were rendered at, for a record of `outputs` written at `head`:
/// while the outputs are those of the `previous` record, its own `renderCommit` (or, for a
/// record from before that field, its `commit`: tools/optics/home_clips.py writes a record right
/// after rendering, in the tree that rendered); for new outputs, `head` (the same rule makes the
/// tree that rendered them the one that records them). So re-recording a folder later, as
/// `--check --write-provenance` does, never re-dates its clips.
pub fn render_commit(
    previous: Option<&serde_json::Value>,
    outputs: &std::collections::BTreeMap<String, String>,
    head: &str,
) -> String {
    let same = previous
        .and_then(|p| p.get("outputs"))
        .and_then(|o| serde_json::from_value::<std::collections::BTreeMap<String, String>>(o.clone()).ok())
        .is_some_and(|o| &o == outputs);
    let kept = previous.and_then(|p| p.get("renderCommit").or_else(|| p.get("commit"))).and_then(|c| c.as_str());
    match (same, kept) {
        (true, Some(c)) => c.to_string(),
        _ => head.to_string(),
    }
}

/// The stream folder's provenance record, `<out>/manifest.json` (the
/// format tools/provenance checks: generator, command, the commit it was
/// written at, the commit the clips were rendered at (`render_commit`),
/// inputs with their sha256 by repository path or manifest entry (`Input`),
/// outputs with their sha256 by path in the folder): stream.json and every
/// video it lists. The inputs are of this repository: the recording, or its
/// site copy and that copy's entry of its folder manifest.
pub fn write_provenance(
    out: &Path,
    m: &super::manifest::StreamManifest,
    inputs: &[Input],
    command: &str,
) -> Result<std::path::PathBuf, String> {
    let root = std::path::PathBuf::from(git(out, &["rev-parse", "--show-toplevel"])?);
    let commit = git(out, &["rev-parse", "HEAD"])?;
    let rel = |p: &Path| -> Result<(std::path::PathBuf, String), String> {
        let abs = p.canonicalize().map_err(|e| format!("{}: {e}", p.display()))?;
        let rel = abs
            .strip_prefix(&root)
            .map_err(|_| format!("{}: provenance inputs must be files of this repository ({})", p.display(), root.display()))?
            .to_string_lossy()
            .into_owned();
        Ok((abs, rel))
    };
    let mut ins = std::collections::BTreeMap::new();
    for input in inputs {
        match input {
            Input::File(p) => {
                let (abs, rel) = rel(p)?;
                let bytes = std::fs::read(&abs).map_err(|e| format!("{}: {e}", abs.display()))?;
                ins.insert(rel, hex(&bytes));
            }
            Input::Entry { manifest, name } => {
                let (abs, rel) = rel(manifest)?;
                let text = std::fs::read_to_string(&abs).map_err(|e| format!("{}: {e}", abs.display()))?;
                let sha = entry_sha256(&text, name).map_err(|e| format!("{}: {e}", abs.display()))?;
                ins.insert(format!("{rel}#{name}"), sha);
            }
        }
    }
    let mut outs = std::collections::BTreeMap::new();
    let stream_json = out.join("stream.json");
    let bytes = std::fs::read(&stream_json).map_err(|e| format!("{}: {e}", stream_json.display()))?;
    outs.insert("stream.json".to_string(), hex(&bytes));
    for v in m.clips.iter().flat_map(|c| c.channels.values()) {
        outs.insert(v.file.clone(), v.sha256.clone());
    }
    let path = out.join("manifest.json");
    let previous: Option<serde_json::Value> =
        std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok());
    let doc = serde_json::json!({
        "generator": m.generator,
        "command": command,
        "commit": commit,
        "renderCommit": render_commit(previous.as_ref(), &outs, &commit),
        "inputs": ins,
        "outputs": outs,
    });
    std::fs::write(&path, serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())? + "\n")
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// Problems with `<out>/manifest.json` against the published stream: it
/// must list stream.json and every video with their sha256, and nothing else.
pub fn provenance_problems(out: &Path, m: &super::manifest::StreamManifest) -> Vec<String> {
    let path = out.join("manifest.json");
    let doc: serde_json::Value = match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
        Ok(d) => d,
        Err(e) => return vec![format!("{}: {e} (vigil_render --check --write-provenance writes it)", path.display())],
    };
    let mut p = Vec::new();
    for f in ["generator", "command", "commit", "renderCommit", "inputs", "outputs"] {
        if doc.get(f).is_none() {
            p.push(format!("{}: no {f:?}", path.display()));
        }
    }
    let mut want = std::collections::BTreeMap::new();
    match std::fs::read(out.join("stream.json")) {
        Ok(b) => {
            want.insert("stream.json".to_string(), hex(&b));
        }
        Err(e) => p.push(format!("stream.json: {e}")),
    }
    for v in m.clips.iter().flat_map(|c| c.channels.values()) {
        want.insert(v.file.clone(), v.sha256.clone());
    }
    let got: std::collections::BTreeMap<String, String> = doc
        .get("outputs")
        .and_then(|o| serde_json::from_value(o.clone()).ok())
        .unwrap_or_default();
    if got != want {
        p.push(format!("{}: outputs are not stream.json and its videos with their sha256 (rewrite it: --check --write-provenance)", path.display()));
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn dir() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("vigil-stream-source-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_gzipped_site_copy_reads_as_its_json_and_names_its_source() {
        let d = dir();
        let json = r#"{"meta":{"id":"wing_night_apt-1"}}"#;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(json.as_bytes()).unwrap();
        let copy = d.join("wing_night_apt-1.json.gz");
        std::fs::write(&copy, gz.finish().unwrap()).unwrap();
        assert_eq!(read_text(&copy).unwrap(), json);
        let entry = |sha: &str, source: Option<&str>| {
            serde_json::json!({"files": {"wing_night_apt-1.json.gz": {
                "sha256": sha, "jsonBytes": json.len(), "sourceSha256": source,
                "generator": "test", "command": "test", "commit": "abc", "inputs": {}
            }}})
        };
        let manifest = d.join("manifest.json");
        std::fs::write(&manifest, entry(&hex(json.as_bytes()), Some("feed")).to_string()).unwrap();
        assert_eq!(site_source_sha256(&manifest, &copy, json).unwrap(), "feed");
        // Another copy than the one recorded, or a file that is no reduction, is refused.
        std::fs::write(&manifest, entry("00", Some("feed")).to_string()).unwrap();
        assert!(site_source_sha256(&manifest, &copy, json).unwrap_err().contains("is not the one"));
        std::fs::write(&manifest, entry(&hex(json.as_bytes()), None).to_string()).unwrap();
        assert!(site_source_sha256(&manifest, &copy, json).unwrap_err().contains("not a reduced copy"));
    }

    #[test]
    fn an_entry_input_is_its_records_own_sha256() {
        let text = r#"{"files": {"wing_night_apt-1.json.gz": {"sha256": "aa", "sourceSha256": "bb"}, "day.json": {"sha256": "cc"}}}"#;
        assert_eq!(entry_sha256(text, "wing_night_apt-1.json.gz").unwrap(), "aa");
        assert_eq!(entry_sha256(text, "day.json").unwrap(), "cc");
        assert!(entry_sha256(text, "wing_night_apt-2.json.gz").unwrap_err().contains("no files"));
        assert!(entry_sha256(r#"{"files": {"a": {}}}"#, "a").is_err());
    }

    #[test]
    fn a_re_record_keeps_the_render_commit_while_the_outputs_are_the_same() {
        let outs: std::collections::BTreeMap<String, String> =
            [("stream.json", "s1"), ("hero/ir.mp4", "v1")].map(|(k, v)| (k.to_string(), v.to_string())).into();
        let record = |commit: &str, render: Option<&str>, outputs: &std::collections::BTreeMap<String, String>| {
            let mut r = serde_json::json!({"commit": commit, "outputs": outputs});
            if let Some(c) = render {
                r["renderCommit"] = c.into();
            }
            r
        };
        // First record of new outputs: the commit it is written at (the render's own tree).
        assert_eq!(render_commit(None, &outs, "head"), "head");
        // Re-recorded later, outputs unchanged: the clips keep their render commit.
        let first = record("0a8e3c2", Some("0a8e3c2"), &outs);
        assert_eq!(render_commit(Some(&first), &outs, "6f16dde"), "0a8e3c2");
        let rerecorded = record("6f16dde", Some("0a8e3c2"), &outs);
        assert_eq!(render_commit(Some(&rerecorded), &outs, "later"), "0a8e3c2");
        // A record from before the field: its own commit (written right after rendering).
        assert_eq!(render_commit(Some(&record("0a8e3c2", None, &outs)), &outs, "6f16dde"), "0a8e3c2");
        // New outputs (a re-render, or one video changed): the commit recording them.
        let mut changed = outs.clone();
        changed.insert("hero/ir.mp4".into(), "v2".into());
        assert_eq!(render_commit(Some(&first), &changed, "regen2"), "regen2");
        let mut more = outs.clone();
        more.insert("episode/ir.mp4".into(), "v3".into());
        assert_eq!(render_commit(Some(&first), &more, "regen2"), "regen2");
        // An unreadable previous record has no outputs to compare: new.
        assert_eq!(render_commit(Some(&serde_json::json!({"commit": "x"})), &outs, "head"), "head");
    }
}
