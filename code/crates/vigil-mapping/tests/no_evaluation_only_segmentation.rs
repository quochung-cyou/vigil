//! The engineering review's placement rule for the room step (the recon
//! evaluation, Amendment 10 and the 2026-11-15 hold of the morphological
//! step): the room segmentations that were evaluated and not shipped live in
//! vigil-mapping-lab only, and no product crate depends on that crate. This
//! crate's sources must not name them, and its manifest must not name the lab
//! crate. The names are spelled in pieces here, so a plain search of this
//! crate's directory finds nothing either. Today's step's own doc may
//! say "morphological segmentation" (its erosion of free floor), so the held
//! module is matched by its paths and types, not by the word.

use std::path::{Path, PathBuf};

/// Lower-case needles: the graph-based method's name anywhere, and the held
/// morphological module's paths and types.
fn needles() -> Vec<String> {
    vec![
        concat!("voro", "noi").to_string(),
        concat!("morpholog", "ical::").to_string(),
        concat!("mod morpholog", "ical").to_string(),
        concat!("morpholog", "icalconfig").to_string(),
        concat!("region", "area::").to_string(),
    ]
}

/// The lab crate's name, as a manifest would write it.
fn lab_crate() -> String {
    concat!("vigil-mapping", "-lab").to_string()
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())).flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

/// Every (file, line number, needle) where a source under `src` names one.
fn named_in(src: &Path) -> Vec<(PathBuf, usize, String)> {
    let mut files = Vec::new();
    walk(src, &mut files);
    files.sort();
    let mut hits = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        for (i, l) in text.lines().enumerate() {
            let l = l.to_lowercase();
            for n in needles() {
                if l.contains(&n) {
                    hits.push((f.clone(), i + 1, n));
                }
            }
        }
    }
    hits
}

#[test]
fn no_product_source_names_an_evaluation_only_segmentation() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let hits = named_in(&root.join("src"));
    assert!(hits.is_empty(), "vigil-mapping names an evaluation-only room segmentation (it belongs in vigil-mapping-lab): {hits:?}");
    // The matcher is not vacuous: the lab crate's own sources, where the two
    // modules live, are found naming both.
    let lab = named_in(&root.join("..").join(lab_crate()).join("src"));
    for n in [concat!("voro", "noi"), concat!("morpholog", "icalconfig")] {
        assert!(lab.iter().any(|(_, _, m)| m == n), "the scan found no {n} in vigil-mapping-lab: {lab:?}");
    }
}

#[test]
fn the_product_manifest_does_not_depend_on_the_lab_crate() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).expect("Cargo.toml");
    let lab = lab_crate();
    let named: Vec<&str> = manifest.lines().filter(|l| l.contains(&lab)).collect();
    assert!(named.is_empty(), "vigil-mapping's Cargo.toml names {lab}: {named:?}");
    // The lab crate's manifest does name this one (the dependency runs the other way).
    let lab_manifest = std::fs::read_to_string(root.join("..").join(&lab).join("Cargo.toml")).expect("the lab crate's Cargo.toml");
    assert!(lab_manifest.lines().any(|l| l.starts_with("vigil-mapping ") || l.starts_with("vigil-mapping=")), "the scan did not find the lab crate's dependency on vigil-mapping");
}
