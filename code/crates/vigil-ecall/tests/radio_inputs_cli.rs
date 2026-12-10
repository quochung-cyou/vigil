//! vigil_radio_inputs end to end: the record it writes is the library's, its
//! sha256 is the layout fingerprint, and --check refuses a hand-edited file.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use vigil_ecall::radio_inputs::{fingerprints_path, record_from_wing, InteriorDoors, RadioInputs};

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vigil-radio-inputs-cli-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vigil_radio_inputs")).args(args).output().unwrap()
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// A one-apartment wing, just its layout and apartments (a whole recording, its other
/// fields unread, is reads_the_sites_gzip_wing_recording).
fn wing() -> Value {
    let solid = json!({"material": "Concrete", "layers": 1, "layerThicknessM": 0.12});
    let stud = json!({"material": "Plasterboard", "layers": 2, "layerThicknessM": 0.0125});
    let wall = |id: &str, a: [f64; 2], b: [f64; 2], c: &Value| json!({"id": id, "a": a, "b": b, "thicknessM": 0.12, "heightM": 2.4, "construction": c});
    json!({
        "layout": {
            "name": "test", "ceilingHeightM": 2.4, "rooms": [], "zones": [],
            "walls": [wall("apt-1/w-south", [0.0, 0.0], [8.5, 0.0], &solid), wall("apt-1/w-bed-east", [4.5, 0.0], [4.5, 4.0], &stud),
                      wall("s-south", [0.0, -6.0], [19.4, -6.0], &solid)],
            "openings": [
                {"id": "apt-1/door-bath", "wallId": "apt-1/w-bed-east", "kind": "Door", "offsetM": 2.6, "widthM": 0.85, "sillM": 0.0, "heightM": 2.05},
                {"id": "door-main", "wallId": "s-south", "kind": "Door", "offsetM": 8.8, "widthM": 1.8, "sillM": 0.0, "heightM": 2.05}
            ],
            "furniture": [{"id": "apt-1/bed", "kind": "Bed", "position": [1.15, 2.75], "yawRad": 0.0, "sizeM": [2.05, 0.95, 0.55], "movable": false}]
        },
        "apartments": [{"id": "apt-1", "number": 1, "name": "Room 1", "residentId": "r1", "robotId": "b1", "ceilingNodeId": "c1",
                        "origin": [0.0, 0.0], "yawRad": 0.0, "door": [8.35, 1.1], "bed": [1.15, 2.75], "dock": [0.45, 1.7]}]
    })
}

fn sha256(path: &Path) -> String {
    format!("{:x}", Sha256::digest(std::fs::read(path).unwrap()))
}

fn fingerprints(record: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(fingerprints_path(record)).unwrap()).unwrap()
}

#[test]
fn writes_the_librarys_record_and_its_fingerprints() {
    let d = scratch("write");
    let src = d.join("wing.json");
    std::fs::write(&src, serde_json::to_vec(&wing()).unwrap()).unwrap();
    for doors in ["open", "closed"] {
        let out = d.join(format!("inputs-{doors}.json"));
        let o = run(&["--wing", src.to_str().unwrap(), "--interior-doors", doors, "--out", out.to_str().unwrap()]);
        assert!(o.status.success(), "{}", text(&o));
        let w = wing();
        let layout = serde_json::from_value(w["layout"].clone()).unwrap();
        let apts: Vec<vigil_contract::WingApartment> = serde_json::from_value(w["apartments"].clone()).unwrap();
        let lib = RadioInputs::from_layout(&layout, &apts, InteriorDoors::parse(doors).unwrap());
        assert_eq!(std::fs::read(&out).unwrap(), lib.canonical_bytes());
        let fp = fingerprints(&out);
        assert_eq!(fp["layoutFingerprint"], sha256(&out));
        assert_eq!(fp["interiorDoors"], doors);
        assert_eq!(fp["apartmentFingerprints"]["apt-1"], lib.apartment_fingerprints()["apt-1"]);
        // The source: a wing outside the repository is named by its absolute path, with its bytes' sha256.
        let src_abs = std::fs::canonicalize(&src).unwrap();
        assert_eq!(fp["source"]["recording"], src_abs.display().to_string());
        assert_eq!(fp["source"]["sha256"], sha256(&src));
        assert!(fp["source"]["command"].as_str().unwrap().ends_with(&format!("--interior-doors {doors} --out inputs-{doors}.json")));
        assert!(text(&o).contains(&sha256(&out)));
        let c = run(&["--check", out.to_str().unwrap()]);
        assert!(c.status.success(), "{}", text(&c));
    }
    assert_ne!(sha256(&d.join("inputs-open.json")), sha256(&d.join("inputs-closed.json")));
}

#[test]
fn check_refuses_a_hand_edited_record() {
    let d = scratch("check");
    let src = d.join("wing.json");
    std::fs::write(&src, serde_json::to_vec(&wing()).unwrap()).unwrap();
    let out = d.join("inputs.json");
    assert!(run(&["--wing", src.to_str().unwrap(), "--interior-doors", "open", "--out", out.to_str().unwrap()]).status.success());
    let good = std::fs::read(&out).unwrap();
    let side = std::fs::read(fingerprints_path(&out)).unwrap();
    // Re-formatted: the same record, not its canonical bytes.
    let pretty = serde_json::to_vec_pretty(&serde_json::from_slice::<RadioInputs>(&good).unwrap()).unwrap();
    let edited = String::from_utf8(good.clone()).unwrap().replace(r#""ceilingMm":2400"#, r#""ceilingMm":2450"#);
    assert_ne!(edited.as_bytes(), &good[..]);
    for (name, bytes, want) in [("pretty", pretty, "canonical"), ("edited", edited.into_bytes(), "does not match")] {
        let f = d.join(format!("{name}.json"));
        std::fs::write(&f, &bytes).unwrap();
        std::fs::write(fingerprints_path(&f), &side).unwrap();
        let c = run(&["--check", f.to_str().unwrap()]);
        assert_eq!(c.status.code(), Some(1), "{name}: {}", text(&c));
        assert!(text(&c).contains(want), "{name}: {}", text(&c));
    }
    // No fingerprints file beside it.
    let lone = d.join("lone.json");
    std::fs::write(&lone, &good).unwrap();
    assert_eq!(run(&["--check", lone.to_str().unwrap()]).status.code(), Some(1));
    // Usage errors.
    assert_eq!(run(&["--wing", src.to_str().unwrap(), "--interior-doors", "ajar", "--out", out.to_str().unwrap()]).status.code(), Some(2));
    assert_eq!(run(&["--check"]).status.code(), Some(2));
}

/// A layout whose leaves the two sets cannot place (two without a rest angle in one apartment:
/// vigil-contract's door::check_leaves) is refused before any record is written.
#[test]
fn refuses_two_varied_leaves_in_one_apartment() {
    let d = scratch("doors");
    let mut w = wing();
    w["layout"]["openings"][0]["id"] = "apt-1/door-living".into();
    w["layout"]["openings"][1]["id"] = "apt-1/door-entry".into();
    let leaf = json!({"hinge": "Start", "swingsInto": "apt-1/bedroom", "thicknessM": 0.04, "closer": {"type": "none"}});
    w["layout"]["openings"][0]["leaf"] = leaf.clone();
    w["layout"]["openings"][1]["leaf"] = leaf;
    let src = d.join("wing.json");
    std::fs::write(&src, serde_json::to_vec(&w).unwrap()).unwrap();
    let out = d.join("inputs.json");
    let o = run(&["--wing", src.to_str().unwrap(), "--interior-doors", "closed", "--out", out.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("has 2 leaves without a rest angle"), "{}", text(&o));
    assert!(!out.exists());
}

/// The decided layout's committed fixture (fixtures/wing/layout.json: the layout and
/// apartments only, plain JSON): read as it is, named by its path from the root, the whole
/// wing in the record (107 walls, 67 openings of which 26 with a leaf, 8 receivers).
#[test]
fn reads_the_decided_layouts_fixture() {
    let wing = vigil_contract::fixtures::path(env!("CARGO_MANIFEST_DIR"), "fixtures/wing/layout.json");
    let d = scratch("fixture");
    for doors in ["open", "closed"] {
        let out = d.join(format!("radio_inputs.{doors}.json"));
        let o = run(&["--wing", wing.to_str().unwrap(), "--interior-doors", doors, "--out", out.to_str().unwrap()]);
        assert!(o.status.success(), "{}", text(&o));
        let r = RadioInputs::from_canonical(&std::fs::read(&out).unwrap()).unwrap();
        let leaves = r.openings.iter().filter(|o| o.leaf.is_some()).count();
        assert_eq!((r.walls.len(), r.openings.len(), leaves, r.apartments.len()), (107, 67, 26, 8));
        for a in &r.apartments {
            assert_eq!(a.receiver_mm[2], 2200, "{}", a.id);
            assert!(r.beds.iter().any(|b| b.id == format!("{}/bed", a.id)), "{} has no bed", a.id);
        }
        let source = &fingerprints(&out)["source"];
        assert_eq!(source["recording"], "fixtures/wing/layout.json");
        assert_eq!(source["sha256"], sha256(&wing));
        assert_eq!(
            source["command"],
            format!("vigil_radio_inputs --wing fixtures/wing/layout.json --interior-doors {doors} --out radio_inputs.{doors}.json")
        );
        assert!(run(&["--check", out.to_str().unwrap()]).status.success());
    }
}

/// The site's wing recording (gzip, a whole WingRecording) is recorded from the layout record
/// (fixtures/wing/layout.json, an input of its run in web/public/recordings/manifest.json), so its
/// walls state their construction: it reads, and gives the layout record's own record, byte for
/// byte, and its layout fingerprint. (A wall without a construction is still refused:
/// radio_inputs.rs's test of `apt-1/w-bed-east states no construction`.)
#[test]
fn reads_the_sites_recording_made_from_the_layout_record() {
    let wing = vigil_contract::fixtures::path(env!("CARGO_MANIFEST_DIR"), "web/public/recordings/wing_night.json.gz");
    let layout = vigil_contract::fixtures::path(env!("CARGO_MANIFEST_DIR"), "fixtures/wing/layout.json");
    let d = scratch("site");
    let (site, record) = (d.join("site.json"), d.join("record.json"));
    for (src, out) in [(&wing, &site), (&layout, &record)] {
        let o = run(&["--wing", src.to_str().unwrap(), "--interior-doors", "closed", "--out", out.to_str().unwrap()]);
        assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    }
    assert_eq!(std::fs::read(&site).unwrap(), std::fs::read(&record).unwrap());
    assert_eq!(fingerprints(&site)["layoutFingerprint"], fingerprints(&record)["layoutFingerprint"]);
}

/// A committed wing is named by its path from the repository root, so the chain repeats from
/// git: the solver's example wing gives exactly its committed record and fingerprints file.
#[test]
fn names_a_committed_wing_by_its_path_from_the_root() {
    let example = vigil_contract::fixtures::path(env!("CARGO_MANIFEST_DIR"), "tools/radio/example");
    let wing = example.join("wing.json");
    let d = scratch("committed");
    let out = d.join("inputs-closed.json");
    let o = run(&["--wing", wing.to_str().unwrap(), "--interior-doors", "closed", "--out", out.to_str().unwrap()]);
    assert!(o.status.success(), "{}", text(&o));
    let source = &fingerprints(&out)["source"];
    assert_eq!(source["recording"], "tools/radio/example/wing.json");
    assert_eq!(source["sha256"], sha256(&wing));
    assert_eq!(source["command"], "vigil_radio_inputs --wing tools/radio/example/wing.json --interior-doors closed --out inputs-closed.json");
    assert_eq!(std::fs::read(&out).unwrap(), std::fs::read(example.join("inputs-closed.json")).unwrap());
    assert_eq!(std::fs::read(fingerprints_path(&out)).unwrap(), std::fs::read(fingerprints_path(&example.join("inputs-closed.json"))).unwrap());
    assert!(run(&["--check", out.to_str().unwrap()]).status.success());
}

/// `--check-manifest`: the decided wing's fixture against the manifest of a run from its closed
/// record is taken; the same wing with one wall's end 1 mm off is refused, both fingerprints named.
#[test]
fn checks_a_wing_against_a_runs_manifest() {
    let wing = vigil_contract::fixtures::path(env!("CARGO_MANIFEST_DIR"), "fixtures/wing/layout.json");
    let bytes = std::fs::read(&wing).unwrap();
    let r = record_from_wing(&bytes, InteriorDoors::Closed).unwrap();
    let d = scratch("manifest");
    let manifest = d.join("manifest.json");
    let m = json!({"dxM": 0.025, "heightsM": [0.6], "frequencyHz": 869.225e6, "receivers": [],
                   "radioInputs": {"layoutFingerprint": r.fingerprint(), "interiorDoors": "closed"}});
    std::fs::write(&manifest, serde_json::to_vec(&m).unwrap()).unwrap();
    let o = run(&["--wing", wing.to_str().unwrap(), "--check-manifest", manifest.to_str().unwrap()]);
    assert!(o.status.success() && text(&o).contains("were solved for this wing"), "{}", text(&o));
    let mut v: Value = serde_json::from_slice(&bytes).unwrap();
    let x = v["layout"]["walls"][0]["a"][0].as_f64().unwrap();
    v["layout"]["walls"][0]["a"][0] = (x + 0.001).into();
    let moved = d.join("moved.json");
    std::fs::write(&moved, serde_json::to_vec(&v).unwrap()).unwrap();
    let other = record_from_wing(&std::fs::read(&moved).unwrap(), InteriorDoors::Closed).unwrap().fingerprint();
    let o = run(&["--wing", moved.to_str().unwrap(), "--check-manifest", manifest.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains(&other) && text(&o).contains(&r.fingerprint()), "{}", text(&o));
}
