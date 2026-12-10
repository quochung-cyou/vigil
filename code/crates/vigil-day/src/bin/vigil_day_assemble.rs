//! Write the website's day file from one routine-window run of the home engine.
//!
//! Usage (from code/):
//!   vigil_day_assemble --run-dir DIR --run RUN_ID --out-dir OUT [--site-dir SITE]
//!   vigil_day_assemble --run-dir DIR --run RUN_ID --check OUT [--site-dir SITE]
//!
//! The run is `vigil_wing_record --date <evening> --routine-window 18:00
//! 108000 --day D-1 --detail full --out-dir DIR` (from the evening before day
//! D to its end). OUT and SITE get `day.json`. The day's 3D is each
//! apartment's one site recording of the run, written by vigil-wing (its
//! keyframed copy, listed in the run's manifest.json): the day file names it
//! with the sha256 the wing pins and the stated tolerances, and writes no
//! copy of its own (its replay check is vigil-wing's `vigil_apartment
//! --check`). `--check OUT` assembles again and checks: day.json the same
//! bytes, every resident's day gap-free over 00:00-24:00, and with
//! `--site-dir` every site recording the day names exactly the pinned one.
//! Exit status 1 on any failed check.

use flate2::read::GzDecoder;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use vigil_contract::DayRecording;
use vigil_day::assemble::{self, sha256_hex, DAY_S};

struct Args {
    run_dir: PathBuf,
    run: String,
    out_dir: Option<PathBuf>,
    site_dir: Option<PathBuf>,
    check: Option<PathBuf>,
}

const USAGE: &str =
    "usage: vigil_day_assemble --run-dir DIR --run RUN_ID (--out-dir OUT | --check OUT) [--site-dir SITE]";

fn args() -> Result<Args, String> {
    let v: Vec<String> = std::env::args().skip(1).collect();
    let get = |name: &str| v.iter().position(|a| a == name).and_then(|i| v.get(i + 1)).cloned();
    let need = |name: &str| get(name).ok_or_else(|| format!("{name} is required\n{USAGE}"));
    let a = Args {
        run_dir: need("--run-dir")?.into(),
        run: need("--run")?,
        out_dir: get("--out-dir").map(PathBuf::from),
        site_dir: get("--site-dir").map(PathBuf::from),
        check: get("--check").map(PathBuf::from),
    };
    if a.out_dir.is_none() == a.check.is_none() {
        return Err(format!("give exactly one of --out-dir and --check\n{USAGE}"));
    }
    Ok(a)
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// sha256 of the JSON in a site file (gzip on the site, so the sha names the content).
fn site_json_sha(path: &Path) -> Result<String, String> {
    let gz = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut json = Vec::new();
    GzDecoder::new(gz.as_slice()).read_to_end(&mut json).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(sha256_hex(&json))
}

/// The checks `--check` runs on a freshly assembled day against the files in `dir`.
fn check(day: &DayRecording, dir: &Path, site: Option<&Path>) -> Vec<String> {
    let mut fails = Vec::new();
    let json = serde_json::to_vec(day).unwrap_or_default();
    match std::fs::read(dir.join("day.json")) {
        Ok(b) if b == json => {}
        Ok(_) => fails.push("day.json differs from a fresh assembly".into()),
        Err(e) => fails.push(format!("day.json: {e}")),
    }
    for r in &day.residents {
        let mut t = 0.0f32;
        for s in &r.timeline {
            if (s.start_s - t).abs() > 1e-3 {
                fails.push(format!("{}: gap or overlap at {} s", r.info.id, s.start_s));
            }
            t = s.end_s;
        }
        if (t - DAY_S as f32).abs() > 1e-3 {
            fails.push(format!("{}: day ends at {t} s", r.info.id));
        }
    }
    if let Some(site) = site {
        for f in &day.frames {
            // The site folder is the recordings folder the day's paths start with.
            let name = f.file.rsplit('/').next().unwrap_or(&f.file);
            match site_json_sha(&site.join(name)) {
                Ok(sha) if sha == f.sha256 => {}
                Ok(sha) => fails.push(format!("{}: the site has {sha}, the day names {}", f.file, f.sha256)),
                Err(e) => fails.push(e),
            }
        }
    }
    fails
}

fn main() -> ExitCode {
    let a = match args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let command: String = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let day = match assemble::read_head(&a.run_dir, &a.run).and_then(|head| assemble::assemble(&head, &command)) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("vigil_day_assemble: {e}");
            return ExitCode::FAILURE;
        }
    };
    for f in &day.frames {
        println!("{}: {} ({} keyframes of {} frames)", f.apartment_id, f.file, f.kept_frames, f.source_frames);
    }
    if let Some(dir) = &a.check {
        let fails = check(&day, dir, a.site_dir.as_deref());
        for f in &fails {
            eprintln!("FAIL {f}");
        }
        if fails.is_empty() {
            println!("check: OK");
            return ExitCode::SUCCESS;
        }
        return ExitCode::FAILURE;
    }
    let out = a.out_dir.as_ref().expect("checked in args");
    let json = match serde_json::to_vec::<DayRecording>(&day) {
        Ok(j) => j,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let mut result = std::fs::create_dir_all(out).map_err(|e| e.to_string()).and_then(|_| write(&out.join("day.json"), &json));
    if let Some(site) = &a.site_dir {
        result = result.and_then(|_| write(&site.join("day.json"), &json));
    }
    match result {
        Ok(()) => {
            println!("wrote {} ({} residents)", out.join("day.json").display(), day.residents.len());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("vigil_day_assemble: {e}");
            ExitCode::FAILURE
        }
    }
}
