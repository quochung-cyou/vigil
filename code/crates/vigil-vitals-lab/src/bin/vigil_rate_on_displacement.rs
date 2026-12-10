//! The product's breathing-rate stage on displacement from any radar.
//!
//!   vigil_rate_on_displacement --fs 10 --disp DIR --out records.jsonl [--rate psd|count|countadv]
//!   vigil_rate_on_displacement --check
//!
//! For each DIR/<name>.f64le (little-endian f64 chest displacement, m, at
//! --fs Hz; written by an adapter such as tools/vitals/parralejo.py or
//! tools/vitals/leecho.py), runs vigil_radar::breathing::RateEstimator with
//! the product's default configuration (its rate method unless --rate says
//! otherwise) from the file's first sample, and writes one JSON line per
//! estimate: {"recording": name, "t": end of the window in s, "rateBpm",
//! "quality"} (the shape of vigil_breathing_real's records, without the
//! Schellenberger reference fields). A name containing "__seg" is a segment
//! of a longer recording that starts afresh (the adapter cut it); its
//! "t0" field, after "__seg", is the segment's start in s and `t` is counted
//! from the recording's start. Beside the records, `<out>.provenance.json`
//! names the command, the build tree's commit, the rate method, the rate and
//! every input file's sha256.

use std::path::{Path, PathBuf};
use vigil_radar::breathing::{BreathingConfig, RateEstimator, RateMethod};
use vigil_vitals_lab::provenance::{sha256_hex, InputFile, Provenance};

/// One estimate.
#[derive(Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    recording: String,
    t: f64,
    rate_bpm: f64,
    quality: f64,
}

fn f64le(b: &[u8], path: &Path) -> Vec<f64> {
    assert!(b.len() % 8 == 0, "{}: not a whole number of f64", path.display());
    b.chunks_exact(8).map(|c| f64::from_le_bytes(c.try_into().unwrap())).collect()
}

/// "<recording>__seg<t0>" -> (recording, t0); otherwise (name, 0).
fn split_name(name: &str) -> (String, f64) {
    match name.split_once("__seg") {
        Some((r, t0)) => (r.to_string(), t0.parse().unwrap_or_else(|_| panic!("segment start in {name}"))),
        None => (name.to_string(), 0.0),
    }
}

fn run(name: &str, x: &[f64], fs: f64, cfg: &BreathingConfig) -> Vec<Record> {
    let (recording, t0) = split_name(name);
    let mut est = RateEstimator::new(1, fs, cfg);
    let mut out = Vec::new();
    for (k, v) in x.iter().enumerate() {
        if let Some(o) = est.push(&[*v]) {
            out.push(Record { recording: recording.clone(), t: t0 + (k + 1) as f64 / fs, rate_bpm: o.rate_bpm, quality: o.quality });
        }
    }
    out
}

fn check() {
    // A 12 /min sine at 10 Hz: estimates every 10 s from 25 s, near 12.
    let fs = 10.0;
    let x: Vec<f64> = (0..900).map(|k| 0.003 * (2.0 * core::f64::consts::PI * 0.2 * k as f64 / fs).sin()).collect();
    for method in [RateMethod::PsdPeak, RateMethod::Count, RateMethod::CountAdv] {
        let cfg = BreathingConfig { rate_method: method, ..BreathingConfig::default() };
        let r = run("P001_Lying_Rest", &x, fs, &cfg);
        assert_eq!(r.iter().map(|e| e.t).collect::<Vec<_>>(), vec![25.0, 35.0, 45.0, 55.0, 65.0, 75.0, 85.0], "{r:?}");
        assert!(r.iter().all(|e| (e.rate_bpm - 12.0).abs() < 0.3), "{method:?}: {r:?}");
    }
    let seg = run("night1__seg300", &x, fs, &BreathingConfig::default());
    assert_eq!((seg[0].recording.as_str(), seg[0].t), ("night1", 325.0));
    println!("check: OK");
}

fn main() {
    let v: Vec<String> = std::env::args().skip(1).collect();
    if v.iter().any(|a| a == "--check") {
        return check();
    }
    let arg = |k: &str| v.iter().position(|a| a == k).map(|i| v[i + 1].clone());
    let fs: f64 = arg("--fs").expect("--fs").parse().unwrap();
    let dir = PathBuf::from(arg("--disp").expect("--disp DIR"));
    let out = PathBuf::from(arg("--out").expect("--out records.jsonl"));
    let mut cfg = BreathingConfig::default();
    if let Some(m) = arg("--rate") {
        cfg.rate_method = match m.as_str() {
            "psd" => RateMethod::PsdPeak,
            "count" => RateMethod::Count,
            "countadv" => RateMethod::CountAdv,
            o => panic!("--rate psd|count|countadv, not {o}"),
        };
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "f64le")).collect();
    files.sort();
    assert!(!files.is_empty(), "no .f64le under {}", dir.display());
    let mut lines = String::new();
    let mut n = 0;
    let mut inputs = Vec::new();
    for f in &files {
        let name = f.file_stem().unwrap().to_string_lossy().to_string();
        let bytes = std::fs::read(f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        inputs.push(InputFile { path: f.display().to_string(), sha256: sha256_hex(&bytes) });
        for r in run(&name, &f64le(&bytes, f), fs, &cfg) {
            lines.push_str(&serde_json::to_string(&r).unwrap());
            lines.push('\n');
            n += 1;
        }
    }
    std::fs::write(&out, &lines).unwrap();
    let prov = serde_json::json!({
        "provenance": Provenance::here("vigil-vitals-lab vigil_rate_on_displacement", inputs),
        "rateMethod": format!("{:?}", cfg.rate_method),
        "minQuality": cfg.min_quality,
        "fsHz": fs,
        "estimates": n,
        "recordsSha256": sha256_hex(lines.as_bytes()),
    });
    let prov_path = PathBuf::from(format!("{}.provenance.json", out.display()));
    std::fs::write(&prov_path, serde_json::to_string_pretty(&prov).unwrap() + "\n").unwrap();
    println!("{n} estimates from {} files ({:?}) -> {} (+ {})", files.len(), cfg.rate_method, out.display(), prov_path.display());
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_check_holds() {
        super::check();
    }
}
