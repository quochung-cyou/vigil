//! The radio solver's input record for a wing (vigil_ecall::radio_inputs).
//!
//! usage: vigil_radio_inputs --wing RECORDING --interior-doors open|closed --out FILE
//!        vigil_radio_inputs --check FILE
//!        vigil_radio_inputs --wing RECORDING --check-manifest MANIFEST
//!        vigil_radio_inputs --example DIR
//!
//! --wing reads a wing file, plain or gzip JSON with the wing's layout and
//! apartments: just those two, or a whole WingRecording (its other fields are
//! not read; radio_inputs::record_from_wing, the one parser). It refuses a layout that fails radio_inputs::check_layout
//! (a wall without a construction that fits it, leaves the two sets cannot
//! place, a material the solver has no coefficients for), and writes FILE, the
//! record's canonical bytes, so sha256(FILE) is the layout fingerprint, and
//! FILE.fingerprints.json ({layoutFingerprint, apartmentFingerprints,
//! interiorDoors, materialRules, source}): source names the wing file by its path
//! from the repository root, its sha256 and this command, so the chain from a
//! committed layout to the maps repeats from git. tools/radio/fdtd869.py --inputs FILE solves
//! from these two files.
//!
//! --check re-reads FILE and FILE.fingerprints.json and refuses them unless
//! they are exactly what --wing writes: a hand-edited record (not canonical,
//! or no longer matching its fingerprints) fails, and so does one written
//! with other modelling numbers or rules than this build's.
//!
//! --check-manifest asks whether channel maps were solved for this wing: it
//! runs link.rs `Manifest::check_layout` on MANIFEST (a run's manifest.json,
//! or a committed copy) with the wing file's bytes, and exits 1 on a refusal.
//! A run from a record is held to the record's layout fingerprint, rebuilt
//! from the wing for the run's interior doors; an older run to its layout
//! input's sha256.
//!
//! --example writes the solver's own test wing and its records into DIR
//! (tools/radio/example; fdtd869.py and compare_build.py --check read them).

use std::path::Path;
use std::process::exit;
use vigil_ecall::link::Manifest;
use vigil_ecall::radio_inputs::{check_record, example_files, fingerprints_path, record_from_wing, record_source, InteriorDoors};

const USAGE: &str = "usage: vigil_radio_inputs --wing RECORDING --interior-doors open|closed --out FILE | --check FILE \
| --wing RECORDING --check-manifest MANIFEST | --example DIR";

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// A path from the repository root (this build's checkout), or the absolute path when it lies outside.
fn from_repository_root(p: &Path) -> String {
    let root = std::fs::canonicalize(vigil_contract::fixtures::repo_root(env!("CARGO_MANIFEST_DIR")));
    match (root, std::fs::canonicalize(p)) {
        (Ok(root), Ok(full)) => full.strip_prefix(&root).map(|rel| rel.display().to_string()).unwrap_or_else(|_| full.display().to_string()),
        _ => p.display().to_string(),
    }
}

fn record(wing: &Path, doors: InteriorDoors, out: &Path) -> Result<(), String> {
    let bytes = read(wing)?;
    let r = record_from_wing(&bytes, doors).map_err(|e| format!("{}: {e}", wing.display()))?;
    write(out, &r.canonical_bytes())?;
    let fp = fingerprints_path(out);
    let out_name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut side = r.fingerprints_json();
    side["source"] = record_source(&from_repository_root(wing), &bytes, doors, &out_name);
    let mut side = serde_json::to_vec_pretty(&side).expect("the fingerprints serialise");
    side.push(b'\n');
    write(&fp, &side)?;
    let leaves = r.openings.iter().filter(|o| o.leaf.is_some()).count();
    println!(
        "wrote {} ({} walls, {} openings of which {leaves} with a leaf, {} beds, {} apartments; interior doors {}) and {}",
        out.display(),
        r.walls.len(),
        r.openings.len(),
        r.beds.len(),
        r.apartments.len(),
        doors.as_str(),
        fp.display()
    );
    println!("layout fingerprint {}", r.fingerprint());
    for (id, f) in r.apartment_fingerprints() {
        println!("  {id} {f}");
    }
    Ok(())
}

fn check(file: &Path) -> Result<(), String> {
    let fp = fingerprints_path(file);
    let r = check_record(&read(file)?, &read(&fp)?).map_err(|e| format!("{}: {e}", file.display()))?;
    println!("{}: canonical, layout fingerprint {} (interior doors {}), matches {}", file.display(), r.fingerprint(), r.interior_doors.as_str(), fp.display());
    Ok(())
}

fn check_manifest(wing: &Path, manifest: &Path) -> Result<(), String> {
    let m: Manifest = serde_json::from_slice(&read(manifest)?).map_err(|e| format!("{}: {e}", manifest.display()))?;
    m.check_layout(&read(wing)?).map_err(|e| format!("{} against {}: {e}", wing.display(), manifest.display()))?;
    println!("{}: the maps of {} were solved for this wing", wing.display(), manifest.display());
    Ok(())
}

fn example(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (name, bytes) in example_files() {
        write(&dir.join(&name), &bytes)?;
        println!("wrote {}", dir.join(&name).display());
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(Path::new);
    let result = match (flag("--check"), flag("--example"), flag("--wing"), flag("--interior-doors"), flag("--out")) {
        (Some(file), None, None, None, None) if args.len() == 2 => check(file),
        (None, Some(dir), None, None, None) if args.len() == 2 => example(dir),
        (None, None, Some(wing), None, None) if args.len() == 4 && flag("--check-manifest").is_some() => {
            check_manifest(wing, flag("--check-manifest").unwrap())
        }
        (None, None, Some(wing), Some(doors), Some(out)) if args.len() == 6 => {
            let Some(doors) = doors.to_str().and_then(InteriorDoors::parse) else {
                eprintln!("--interior-doors is open or closed\n{USAGE}");
                exit(2)
            };
            record(wing, doors, out)
        }
        _ => {
            eprintln!("{USAGE}");
            exit(2)
        }
    };
    if let Err(e) = result {
        eprintln!("vigil_radio_inputs: {e}");
        exit(1);
    }
}
