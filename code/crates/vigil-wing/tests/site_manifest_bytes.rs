//! Every committed manifest under web/public that holds site file records (a `{ about, files }`
//! manifest.json, the shape vigil-day `provenance::update_manifest` writes for vigil-wing's runs
//! and the day file) reads with the contract's `SiteFileEntry` (`read_site_manifest`), and the
//! writer writes it back from the struct byte for byte. So a change to the struct that would
//! change a published entry's bytes (a field written where it was absent, one dropped, a value's
//! form) fails here, before any file is regenerated. It reads web/public and writes only into
//! its own scratch folder.

use std::path::{Path, PathBuf};

fn web_public() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../web/public").canonicalize().unwrap()
}

/// Every .json file under `dir`, sorted.
fn json_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(json_files(&p));
        } else if p.extension().is_some_and(|x| x == "json") {
            out.push(p);
        }
    }
    out.sort();
    out
}

#[test]
fn every_committed_site_manifest_is_written_back_from_the_struct_byte_for_byte() {
    let public = web_public();
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("vigil-wing-site-manifest-bytes-{}", std::process::id()));
    let (mut manifests, mut entries, mut unread) = (Vec::new(), 0, Vec::new());
    for path in json_files(&public) {
        let rel = path.strip_prefix(&public).unwrap().to_path_buf();
        let bytes = std::fs::read(&path).unwrap();
        let Ok(doc) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
            unread.push(rel.display().to_string());
            continue;
        };
        if !doc.get("files").is_some_and(|f| f.is_object()) {
            continue;
        }
        assert_eq!(path.file_name().unwrap(), "manifest.json", "{}: a files object outside a folder manifest", rel.display());
        let typed = vigil_contract::read_site_manifest(&bytes).unwrap_or_else(|e| panic!("{}: {e}", rel.display()));
        assert_eq!(typed.len(), doc["files"].as_object().unwrap().len());
        // The writer merges every entry, as the struct serialises it, into a copy of the file.
        let dir = scratch.join(rel.parent().unwrap());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("manifest.json"), &bytes).unwrap();
        let typed: Vec<(String, vigil_contract::SiteFileEntry)> = typed.into_iter().collect();
        let written = vigil_day::provenance::update_manifest(&dir, &typed).unwrap();
        let again = std::fs::read(&written).unwrap();
        if again != bytes {
            let line = again.split(|b| *b == b'\n').zip(bytes.split(|b| *b == b'\n')).position(|(a, b)| a != b);
            panic!("{}: the writer's bytes from the struct differ (first at line {:?})", rel.display(), line.map(|l| l + 1));
        }
        entries += typed.len();
        manifests.push(rel.display().to_string());
    }
    assert!(!manifests.is_empty(), "no site manifest under {}", public.display());
    println!(
        "{} site manifest(s) ({}), {entries} entries, each written back byte for byte; JSON not read: {unread:?}",
        manifests.len(),
        manifests.join(", ")
    );
}

/// A draft run's entry, as vigil-wing writes it into its run folder, is a stamped run's with its
/// commit key replaced by exactly `"draft": true`; both read back as they were written.
#[test]
fn a_draft_entry_is_written_as_draft_true_and_no_commit() {
    use vigil_wing::output::{self, Provenance, Stamp, Written};
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("vigil-wing-site-manifest-bytes-{}-draft", std::process::id()));
    let w = Written { file: "wing_night_log.json".into(), sha256: "ab".repeat(32), json_bytes: 10, site_bytes: None, site: None };
    let stamped = Provenance {
        stamp: Stamp::Commit(sha.into()),
        command: "vigil_wing_record --date 2026-11-11 --out-dir X".into(),
        inputs: [("perception/models/vigilnet_int8.onnx".to_string(), "ef".repeat(32))].into(),
        uncalibrated_aid_places: Vec::new(),
        render_backend: Some("cpu".into()),
    };
    let draft = Provenance { stamp: Stamp::Draft, ..stamped.clone() };
    let mut entries = Vec::new();
    for (name, prov) in [("stamped", &stamped), ("draft", &draft)] {
        let run = dir.join(name);
        std::fs::create_dir_all(&run).unwrap();
        let bytes = std::fs::read(output::update_manifest(&run, false, std::slice::from_ref(&w), prov).unwrap()).unwrap();
        let doc: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let entry = doc["files"][&w.file].as_object().unwrap().clone();
        let read = vigil_contract::read_site_manifest(&bytes).unwrap();
        assert_eq!(read[&w.file], output::site_file_entry(&w, false, prov), "{name}: reads back as written");
        entries.push(entry);
    }
    let (s, d) = (&entries[0], &entries[1]);
    assert_eq!((s.get("commit"), s.get("draft")), (Some(&serde_json::json!(sha)), None));
    assert_eq!((d.get("commit"), d.get("draft")), (None, Some(&serde_json::Value::Bool(true))));
    let keys = |e: &serde_json::Map<String, serde_json::Value>, swap: (&str, &str)| -> Vec<String> {
        let mut k: Vec<String> = e.keys().map(|k| if k == swap.0 { swap.1.to_string() } else { k.clone() }).collect();
        k.sort();
        k
    };
    assert_eq!(keys(s, ("commit", "draft")), keys(d, ("", "")), "the draft's keys are the stamped entry's, commit for draft");
    assert!(s.iter().all(|(k, v)| k == "commit" || d[k] == *v), "every other field as the stamped entry's");
}
