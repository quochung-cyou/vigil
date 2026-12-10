//! Check a home run's written files the way the website and the tools read them.
//!
//!   vigil_apartment --check DIR [--site SITE_DIR] [--run wing_night]
//!
//! DIR is `vigil_wing_record --out-dir`. For every apartment the wing names:
//! - its recording file exists, and its site copy (the keyframed reduction,
//!   `output::site_recording`) is the file the wing names (sha256) and replays
//!   every full frame within the keyframe tolerances;
//! - it is that apartment of that run (`meta.apartment`), with its resident;
//! - its frames run at the recording's rate from 0 to the end, without gaps;
//! - its events are exactly the wing's events for the apartment, but the state
//!   changes the wing leaves out (`sim::wing_carries`);
//! - its perception file belongs to it (same recording id, 5 Hz camera), and
//!   its perception timing file holds one entry per perception frame.
//!
//! With --site, every gzip copy on the site must inflate to exactly that
//! JSON: the recording's keyframed copy, every other file itself.
//! Exits 1 on any failure.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use vigil_contract::{PerceptionRecording, PerceptionTiming, Recording, WingRecording};
use vigil_wing::output::{self, read_json_bytes, sha256_hex};
use vigil_wing::recorder::r3;
use vigil_wing::sim::{wing_carries, RUN_ID};
use vigil_day::keyframes::{self, Tolerances};

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

fn parse<T: serde::de::DeserializeOwned>(bytes: &[u8], what: &str) -> Result<T, String> {
    serde_json::from_slice(bytes).map_err(|e| format!("{what}: {e}"))
}

/// The same JSON on the site, gzipped.
fn site_matches(site: &Path, file: &str, json: &[u8]) -> Result<(), String> {
    let gz = site.join(format!("{file}.gz"));
    let inflated = read_json_bytes(&gz)?;
    if inflated != json {
        return Err(format!("{} does not inflate to {file}", gz.display()));
    }
    Ok(())
}

fn check_apartment(
    dir: &Path,
    site: Option<&Path>,
    wing: &WingRecording,
    index: usize,
) -> Result<String, String> {
    let info = &wing.apartments[index];
    let file = output::apartment_file(&wing.meta.id, &info.id);
    let bytes = read_json_bytes(&dir.join(&file))?;
    if info.recording.as_deref() != Some(output::site_path(&file).as_str()) {
        return Err(format!("{}: the wing names {:?}, not {}", info.id, info.recording, output::site_path(&file)));
    }
    let rec: Recording = parse(&bytes, &file)?;
    // The site copy is the keyframed reduction of this full recording: made
    // again here, it must be the file the wing names (sha256) and replay every
    // full frame within the tolerances.
    let tol = Tolerances::default();
    let site_rec = output::site_recording(&rec, tol);
    let site_json = output::to_json(&site_rec)?;
    let sha = sha256_hex(&site_json);
    if info.recording_sha256.as_deref() != Some(sha.as_str()) {
        return Err(format!("{file}: its site copy's sha256 {sha} is not the wing's {:?}", info.recording_sha256));
    }
    let worst = keyframes::worst_violation(&rec.frames, &site_rec.frames, &tol);
    if worst > 1.0 {
        return Err(format!("{file}: the site copy replays a frame at {worst:.2} × its tolerance"));
    }
    let apt = rec.meta.apartment.as_ref().ok_or(format!("{file}: no meta.apartment"))?;
    if apt.id != info.id || apt.home_id != wing.meta.id || apt.number != info.number {
        return Err(format!("{file}: meta.apartment {apt:?} is not {} of {}", info.id, wing.meta.id));
    }
    if rec.residents.iter().map(|r| r.id.as_str()).collect::<Vec<_>>() != [info.resident_id.as_str()] {
        return Err(format!("{file}: residents are not [{}]", info.resident_id));
    }
    // Frame i is the home's tick i·n (WingSim::run: a frame every n ticks), stamped
    // with that tick's f32 time `tick as f32 * dt`. So it is checked on that
    // clock, bit for bit: a decimal grid drifts a whole f32 spacing off past 16384 s.
    let dt = vigil_wing::sim::WingConfig::default().dt;
    let period = 1.0 / rec.meta.frame_rate_hz;
    let n = (period / dt).round().max(1.0) as usize;
    for (i, f) in rec.frames.iter().enumerate() {
        let want = (i * n) as f32 * dt;
        if f.t.to_bits() != want.to_bits() {
            return Err(format!("{file}: frame {i} at t = {} s, expected tick {} at {want} s", f.t, i * n));
        }
    }
    let expected = (rec.meta.duration_s / period).round() as usize;
    if rec.frames.len() != expected {
        return Err(format!("{file}: {} frames, expected {expected}", rec.frames.len()));
    }
    // The wing's copy of an event is the apartment's, its time rounded once by
    // the wing's own r3 (sim.rs). So round the apartment's once the same way
    // and compare the f32s bit for bit (r3 is not idempotent past 8192 s).
    let key = |t: f32, k: &dyn std::fmt::Debug, s: &str| format!("{:08x} {k:?} {s}", t.to_bits());
    let own: Vec<String> = rec.events.iter().filter(|e| wing_carries(e)).map(|e| key(r3(e.t), &e.kind, &e.source)).collect();
    let mut wing_side: Vec<String> = wing
        .events
        .iter()
        .filter(|e| e.apartment_id.as_deref() == Some(info.id.as_str()))
        .map(|e| key(e.event.t, &e.event.kind, &e.event.source))
        .collect();
    let mut own_sorted = own.clone();
    own_sorted.sort();
    wing_side.sort();
    if own_sorted != wing_side {
        return Err(format!("{file}: {} events, the wing has {} for {}", own.len(), wing_side.len(), info.id));
    }
    let pfile = output::perception_file(&rec.meta.id);
    let pbytes = read_json_bytes(&dir.join(&pfile))?;
    let perception: PerceptionRecording = parse(&pbytes, &pfile)?;
    if perception.recording != rec.meta.id {
        return Err(format!("{pfile}: belongs to {}, not {}", perception.recording, rec.meta.id));
    }
    // Its measured timing, beside it: one entry per perception frame, at the frame's time.
    let tfile = output::perception_timing_file(&rec.meta.id);
    let tbytes = read_json_bytes(&dir.join(&tfile))?;
    let timing: PerceptionTiming = parse(&tbytes, &tfile)?;
    let same_frames = timing.frames.len() == perception.frames.len() && timing.frames.iter().zip(&perception.frames).all(|(a, b)| a.t == b.t);
    if timing.recording != rec.meta.id || !same_frames {
        return Err(format!(
            "{tfile}: {} timings of {}, not one per frame of {pfile} ({} frames)",
            timing.frames.len(),
            timing.recording,
            perception.frames.len()
        ));
    }
    // The perception site copy is its quantised reduction.
    let site_pjson = output::to_json(&output::site_perception(&perception))?;
    if let Some(s) = site {
        site_matches(s, &file, &site_json)?;
        site_matches(s, &pfile, &site_pjson)?;
        site_matches(s, &tfile, &tbytes)?;
    }
    // What the two site files weigh on the deploy (their gzip bytes).
    let kb = |json: &[u8]| -> Result<f64, String> { Ok(output::gzip(json)?.len() as f64 / 1000.0) };
    Ok(format!(
        "{:<6} {:<26} {:>6} frames ({:>5} on the site, worst {:.2} × tolerance) {:>4} events {:>5} camera frames  site {:>7.1} kB + perception {:>7.1} kB (gzip)  site sha256 {}",
        info.id,
        file,
        rec.frames.len(),
        site_rec.frames.len(),
        worst,
        rec.events.len(),
        perception.frames.len(),
        kb(&site_json)?,
        kb(&site_pjson)?,
        &sha[..16]
    ))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(dir) = arg(&args, "--check").map(PathBuf::from) else {
        eprintln!("usage: vigil_apartment --check DIR [--site SITE_DIR] [--run {RUN_ID}]");
        return ExitCode::from(2);
    };
    let site = arg(&args, "--site").map(PathBuf::from);
    let run = arg(&args, "--run").unwrap_or(RUN_ID);
    let wing_file = output::wing_file(run);
    let result = read_json_bytes(&dir.join(&wing_file)).and_then(|bytes| {
        if let Some(s) = &site {
            site_matches(s, &wing_file, &bytes)?;
        }
        parse::<WingRecording>(&bytes, &wing_file)
    });
    let wing = match result {
        Ok(w) => w,
        Err(e) => {
            eprintln!("FAIL {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut failed = 0;
    for i in 0..wing.apartments.len() {
        match check_apartment(&dir, site.as_deref(), &wing, i) {
            Ok(line) => println!("ok   {line}"),
            Err(e) => {
                failed += 1;
                println!("FAIL {e}");
            }
        }
    }
    if failed > 0 {
        println!("check: {failed} of {} apartments FAILED", wing.apartments.len());
        return ExitCode::FAILURE;
    }
    println!("check: {} apartments of {} consistent with the wing{}", wing.apartments.len(), wing.meta.id, if site.is_some() { " and the site copies" } else { "" });
    ExitCode::SUCCESS
}
