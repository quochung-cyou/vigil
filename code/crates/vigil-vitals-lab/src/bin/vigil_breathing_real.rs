//! The product's breathing-rate stage on real radar data (vigil_vitals_lab::real).
//!
//!   vigil_breathing_real --data ../code/target-vitals/out/real/extract [--out ../code/target-vitals/out/real]
//!       [--all-scenarios] [--dump-displacement DIR] [--references WINDOWS.jsonl]
//!       [--rate psd|count|countadv]   (the ceiling radar's method by default: countadv)
//!   vigil_breathing_real --var-digests FILE.mat
//!   vigil_breathing_real --check
//!
//! Reads every GDN*/GDN*_*_Resting.mat and *_Apnea.mat under --data
//! (tools/vitals/fetch_radar_dataset.py downloads and extracts them, checking
//! figshare's md5). Resting windows score the rate (Bland–Altman against the
//! impedance reference); Apnea windows that contain a breath hold check that
//! the product's peak-quality gate refuses them.
//!
//! For the diagnosis of docs/results/vitals_real_preregistration.md:
//! `--all-scenarios` also runs the Valsalva, TiltUp and TiltDown recordings
//! (their windows go to records_real.jsonl only; the scores stay Resting and
//! Apnea), and `--dump-displacement DIR` writes the displacement the rate
//! stage is fed (real::product_displacement) as DIR/<recording>.f64le, for
//! tools/vitals/real_rate_methods.py to run other methods on the same input.
//! `--references WINDOWS.jsonl` (that tool's `windows` output for the same
//! recordings) scores the Resting estimates against its references as well,
//! the primary one first (docs/results/vitals_real_preregistration.md,
//! section 5), into real.json `references`.
//!
//! A recording the lab cannot read stops the run (it is never skipped);
//! what was unusual about reading one (vigil_vitals_lab::matv5::MatFile::notes)
//! is printed and written to real.json `readNotes`. `--var-digests` prints the
//! sha256 of every double array the lab reads from one file (little-endian
//! f64, column-major), for `tools/vitals/real_rate_methods.py matcheck` to
//! compare with SciPy's reading of the same file.

use std::path::{Path, PathBuf};
use vigil_radar::breathing::{BreathingConfig, RateMethod};
use vigil_vitals_lab::bland_altman::agreement;
use vigil_vitals_lab::provenance::{sha256_file, sha256_hex, InputFile, Provenance};
use vigil_vitals_lab::matv5;
use vigil_vitals_lab::real::{counted_reference_gap, load, pairs_against, product_displacement, run, RealEstimate, WindowReferences, WINDOW_REFERENCES};

/// The recordings scored: Resting and Apnea, and with `all` also the
/// dataset's other scenarios (Valsalva, TiltUp, TiltDown).
fn wanted(file_name: &str, all: bool) -> bool {
    let scored = file_name.contains("_Resting") || file_name.contains("_Apnea");
    let other = file_name.contains("_Valsalva") || file_name.contains("_TiltUp") || file_name.contains("_TiltDown");
    file_name.ends_with(".mat") && (scored || (all && other))
}

fn mats(dir: &Path, all: bool) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                v.extend(mats(&p, all));
            } else if wanted(&p.file_name().unwrap().to_string_lossy(), all) {
                v.push(p);
            }
        }
    }
    v.sort();
    v
}

/// : {"variables": {name: {"n", "sha256"}}, "notes": [..]} of one MAT file.
fn var_digests(bytes: &[u8]) -> Result<serde_json::Value, matv5::MatError> {
    let f = matv5::read(bytes)?;
    let vars: serde_json::Map<String, serde_json::Value> = f
        .doubles
        .iter()
        .map(|(k, v)| {
            let b: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
            (k.clone(), serde_json::json!({ "n": v.len(), "sha256": sha256_hex(&b) }))
        })
        .collect();
    Ok(serde_json::json!({ "variables": vars, "notes": f.notes }))
}

fn print_var_digests(path: &Path) {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let v = var_digests(&bytes).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    println!("{}", serde_json::to_string_pretty(&v).unwrap());
}

/// `--references`: the Resting estimates against every reference of the
/// windows file (real::WINDOW_REFERENCES, the first the primary one), the
/// lab's counted reference beside them, and the subjects where the counted
/// reference reads more than 2 /min above the primary one.
fn score_references(path: &Path, resting: &[RealEstimate], min_quality: f64) -> serde_json::Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let refs = WindowReferences::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut rows = Vec::new();
    for (key, name, what) in WINDOW_REFERENCES {
        let (all, gated, unmatched) = pairs_against(resting, &refs, key, min_quality);
        assert_eq!(unmatched, 0, "{}: {unmatched} Resting estimates have no window in the references file", path.display());
        rows.push(serde_json::json!({ "key": name, "what": what, "all": agreement(&all), "qualityGated": agreement(&gated) }));
    }
    let gap = counted_reference_gap(resting, &refs);
    // In those subjects, where each other reference reads against the zero crossings.
    let others: Vec<(&str, std::collections::BTreeMap<String, (usize, f64)>)> =
        WINDOW_REFERENCES[1..].iter().map(|(key, name, _)| (*name, vigil_vitals_lab::real::reference_gap(resting, &refs, key))).collect();
    let over: Vec<serde_json::Value> = gap
        .iter()
        .filter(|(_, (_, m))| *m > 2.0)
        .map(|(s, (n, m))| {
            let o: serde_json::Map<String, serde_json::Value> = others
                .iter()
                .map(|(name, g)| (name.to_string(), g.get(s).map(|(k, d)| serde_json::json!({ "windows": k, "meanDiff": d })).unwrap_or(serde_json::Value::Null)))
                .collect();
            serde_json::json!({ "subject": s, "windows": n, "meanExcess": m, "others": o })
        })
        .collect();
    let within = gap.values().filter(|(_, m)| m.abs() <= 0.5).count();
    serde_json::json!({
        "file": { "path": path.display().to_string(), "sha256": sha256_file(path).unwrap() },
        "primary": WINDOW_REFERENCES[0].1,
        "rows": rows,
        "countedReference": { "subjects": gap.len(), "subjectsOver2": over, "subjectsWithin0.5": within },
    })
}

fn resting_and_apnea(files: &[PathBuf]) -> usize {
    files.iter().filter(|f| wanted(&f.file_name().unwrap().to_string_lossy(), false)).count()
}

/// Little-endian f64 samples, the format tools/vitals/real_rate_methods.py reads.
fn write_f64le(path: &Path, x: &[f64]) -> std::io::Result<()> {
    let mut b = Vec::with_capacity(x.len() * 8);
    for v in x {
        b.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, b)
}

fn main() {
    let v: Vec<String> = std::env::args().skip(1).collect();
    let mut data = PathBuf::from("target-vitals/out/real/extract");
    let mut out = PathBuf::from("target-vitals/out/real");
    let mut check = false;
    let mut all_scenarios = false;
    let mut dump: Option<PathBuf> = None;
    let mut references: Option<PathBuf> = None;
    // The ceiling radar's rate method by default; --rate psd|count|countadv to compare.
    let mut rate_method = BreathingConfig::default().rate_method;
    let mut i = 0;
    while i < v.len() {
        match v[i].as_str() {
            "--data" => { data = PathBuf::from(&v[i + 1]); i += 1; }
            "--out" => { out = PathBuf::from(&v[i + 1]); i += 1; }
            "--all-scenarios" => all_scenarios = true,
            "--dump-displacement" => { dump = Some(PathBuf::from(&v[i + 1])); i += 1; }
            "--references" => { references = Some(PathBuf::from(&v[i + 1])); i += 1; }
            "--rate" => {
                rate_method = match v[i + 1].as_str() {
                    "psd" => RateMethod::PsdPeak,
                    "count" => RateMethod::Count,
                    "countadv" => RateMethod::CountAdv,
                    o => panic!("--rate psd|count|countadv, not {o}"),
                };
                i += 1;
            }
            "--var-digests" => {
                print_var_digests(Path::new(&v[i + 1]));
                return;
            }
            "--check" => check = true,
            other => panic!("unknown argument {other}"),
        }
        i += 1;
    }
    if check {
        // The unit tests cover the synthetic path; here: the data directory is readable.
        let files = mats(&data, all_scenarios);
        println!("check: OK ({} recordings under {})", files.len(), data.display());
        return;
    }
    let cfg = BreathingConfig { rate_method, ..BreathingConfig::default() };
    let files = mats(&data, all_scenarios);
    assert!(!files.is_empty(), "no recordings under {}", data.display());
    if let Some(d) = &dump {
        std::fs::create_dir_all(d).unwrap();
    }
    let mut inputs = Vec::new();
    let mut resting: Vec<RealEstimate> = Vec::new();
    let mut apnea: Vec<RealEstimate> = Vec::new();
    let mut other: Vec<RealEstimate> = Vec::new();
    let mut read_notes = serde_json::Map::new();
    for f in &files {
        // A recording that cannot be read stops the run: a skipped file would
        // silently change what the scores cover.
        let rec = load(f).unwrap_or_else(|e| panic!("cannot read {}: {e}", f.display()));
        for n in &rec.notes {
            eprintln!("{}: {n}", rec.name);
        }
        if !rec.notes.is_empty() {
            read_notes.insert(rec.name.clone(), serde_json::json!(rec.notes));
        }
        inputs.push(InputFile { path: f.strip_prefix(&data).unwrap_or(f).display().to_string(), sha256: sha256_file(f).unwrap() });
        if let Some(d) = &dump {
            write_f64le(&d.join(format!("{}.f64le", rec.name)), &product_displacement(&rec).0).unwrap();
        }
        let e = run(&rec, &cfg);
        eprintln!("{}: {} estimates", rec.name, e.len());
        if rec.name.contains("_Resting") {
            resting.extend(e);
        } else if rec.name.contains("_Apnea") {
            apnea.extend(e);
        } else {
            other.extend(e);
        }
    }
    let all_pairs: Vec<(f64, f64)> = resting.iter().filter(|e| e.reference_bpm > 0.0).map(|e| (e.rate_bpm, e.reference_bpm)).collect();
    let gated: Vec<(f64, f64)> = resting.iter().filter(|e| e.reference_bpm > 0.0 && e.quality >= cfg.min_quality).map(|e| (e.rate_bpm, e.reference_bpm)).collect();
    let a_all = agreement(&all_pairs);
    let a_gated = agreement(&gated);
    // Reference detector check (not a filter): counted breaths vs the impedance's dominant frequency.
    let mut ref_gap: Vec<f64> = resting
        .iter()
        .filter(|e| e.reference_bpm > 0.0)
        .filter_map(|e| e.reference_dominant_bpm.map(|d| (e.reference_bpm - d).abs()))
        .collect();
    ref_gap.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let ref_gap_median = ref_gap.get(ref_gap.len() / 2).copied().unwrap_or(f64::NAN);
    let ref_within_2 = ref_gap.iter().filter(|&&g| g <= 2.0).count() as f64 / ref_gap.len().max(1) as f64;
    // Breath holds: windows whose reference shows fewer than two breaths.
    let holds: Vec<&RealEstimate> = apnea.iter().filter(|e| e.reference_bpm == 0.0).collect();
    let holds_refused = holds.iter().filter(|e| e.quality < cfg.min_quality).count();
    let breathing_in_apnea: Vec<&RealEstimate> = apnea.iter().filter(|e| e.reference_bpm > 0.0).collect();
    let prov = Provenance::here("vigil-vitals-lab vigil_breathing_real", inputs);
    std::fs::create_dir_all(&out).unwrap();
    let mut json = serde_json::json!({
        "provenance": prov,
        "dataset": "Schellenberger et al., Sci Data 2020;7:291 (PMID 32901032), figshare 10.6084/m9.figshare.12186516.v2, CC BY 4.0",
        "radar": "24 GHz six-port CW at ~40 cm, healthy adults lying on a tilt table (not the A121 pulsed radar at 1.6 m)",
        "reference": "thoracic impedance Z0 (Task Force Monitor); breaths as prominent peaks after a 0.05 Hz high-pass and a 4th-order 40 /min low-pass (vigil_vitals_lab::real::reference_breaths)",
        "referenceCheck": { "medianAbsGapToDominantBpm": ref_gap_median, "shareWithin2Bpm": ref_within_2 },
        "rateMethod": format!("{:?}", cfg.rate_method),
        "minQuality": cfg.min_quality,
        "resting": { "recordings": files.iter().filter(|f| f.to_string_lossy().contains("_Resting")).count(), "all": a_all, "qualityGated": a_gated, "reportedShare": gated.len() as f64 / all_pairs.len().max(1) as f64 },
        "apnea": { "holdWindows": holds.len(), "holdWindowsRefused": holds_refused, "breathingWindows": breathing_in_apnea.len() },
        "readNotes": read_notes,
    });
    if all_scenarios {
        // Only their windows are recorded (records_real.jsonl); the scores above stay Resting and Apnea.
        json["otherScenarios"] = serde_json::json!({ "recordings": files.len() - resting_and_apnea(&files), "windows": other.len() });
    }
    if let Some(p) = &references {
        json["references"] = score_references(p, &resting, cfg.min_quality);
    }
    std::fs::write(out.join("real.json"), serde_json::to_string_pretty(&json).unwrap()).unwrap();
    let mut rec = String::new();
    for e in resting.iter().chain(apnea.iter()).chain(other.iter()) {
        rec.push_str(&serde_json::to_string(e).unwrap());
        rec.push('\n');
    }
    std::fs::write(out.join("records_real.jsonl"), rec).unwrap();
    println!(
        "resting: {} windows, all: bias {:+.2} LoA {:+.2} to {:+.2} MAE {:.2}; gated ({} kept): bias {:+.2} LoA {:+.2} to {:+.2} MAE {:.2}; apnea holds refused {} of {}; reference check: median gap {:.2}, within 2 /min {:.0} %",
        a_all.n, a_all.bias, a_all.loa_low, a_all.loa_high, a_all.mae, a_gated.n, a_gated.bias, a_gated.loa_low, a_gated.loa_high, a_gated.mae, holds_refused, holds.len(), ref_gap_median, 100.0 * ref_within_2
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_run_scores_resting_and_apnea_and_all_adds_the_other_scenarios() {
        for n in ["GDN0001_1_Resting.mat", "GDN0004_3_Apnea.mat"] {
            assert!(wanted(n, false) && wanted(n, true), "{n}");
        }
        for n in ["GDN0001_2_Valsalva.mat", "GDN0001_3_TiltUp.mat", "GDN0001_4_TiltDown.mat"] {
            assert!(!wanted(n, false) && wanted(n, true), "{n}");
        }
        assert!(!wanted("GDN0001_1_Resting.txt", true) && !wanted("SHA256SUMS", true));
    }

    #[test]
    fn displacement_dumps_are_little_endian_f64() {
        let dir = std::env::temp_dir().join(format!("vigil-real-dump-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("x.f64le");
        write_f64le(&p, &[1.5, -2.0e-3]).unwrap();
        let b = std::fs::read(&p).unwrap();
        assert_eq!(b.len(), 16);
        assert_eq!(f64::from_le_bytes(b[..8].try_into().unwrap()), 1.5);
        assert_eq!(f64::from_le_bytes(b[8..].try_into().unwrap()), -2.0e-3);
    }
}
