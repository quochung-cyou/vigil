//! Simulate a whole day for the Rosewood wing and write the website's DayRecording.
//!
//! Usage (from code/):
//!   vigil_day --out ../web/public/recordings/day.json [--seed N] [--night PATH]
//!   vigil_day --check [--seed N] [--verbose] [--night PATH] [--episode PATH]
//!
//! Both run the full day and the checks; `--out` writes the file only if
//! every check passes, and its record in the folder's manifest.json. Exit
//! status 1 on any failed check.
//!
//! Resident 1's night is apartment 1's recording of the home run
//! (`vigil_wing_record`), plain or gzip JSON: `--night PATH`, else the
//! site's file. The day must match the website's copy of that recording:
//! the file compared is `--episode PATH`, else the one beside `--out`, else
//! the site's standard location; a missing copy fails the check.
//!
//! The file says where it came from (audit A-22): `meta.commit` is the
//! checkout's commit ("-dirty" with uncommitted changes to tracked files
//! other than the files it reads, which the record pins by sha256, and the
//! files it writes: `provenance::stamp_commit`), `meta.provenance` the
//! command and the sha256 of each file read, and the folder's manifest.json
//! lists it with the same (vigil_day::provenance, the writer vigil-wing's
//! runs use too). Run it from a checkout whose code is clean.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;
use vigil_contract::EventKind;
use vigil_day::provenance::{self, Provenance};
use vigil_day::timeline::clock;
use vigil_day::{check, episode, recorder, simulate, DEFAULT_SEED};

/// The same file, by its resolved path.
fn same_file(a: &str, b: &str) -> bool {
    matches!((Path::new(a).canonicalize(), Path::new(b).canonicalize()), (Ok(x), Ok(y)) if x == y)
}

/// A file's text, inflating gzip (by its magic bytes).
fn read_text(path: &str) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut out = String::new();
        std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&bytes[..]), &mut out).ok()?;
        Some(out)
    } else {
        String::from_utf8(bytes).ok()
    }
}

/// The site's recordings folder relative to code/.
const SITE_RECORDINGS: &str = "../web/public/recordings";

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(|s| s.as_str())
}

/// Path of the website's episode file to compare against.
fn episode_path(args: &[String]) -> String {
    let name = Path::new(episode::FILE)
        .file_name()
        .map_or("wing_night_apt-1.json.gz".into(), |n| {
            n.to_string_lossy().into_owned()
        });
    if let Some(p) = arg(args, "--episode") {
        return p.into();
    }
    let dir = arg(args, "--out")
        .and_then(|o| Path::new(o).parent())
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new(SITE_RECORDINGS));
    dir.join(name).to_string_lossy().into_owned()
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let seed = arg(&args, "--seed")
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_SEED);
    let verbose = args.iter().any(|a| a == "--verbose");
    let night_path = arg(&args, "--night").map(String::from).unwrap_or_else(|| {
        Path::new(SITE_RECORDINGS)
            .join(Path::new(episode::FILE).file_name().unwrap_or_default())
            .to_string_lossy()
            .into_owned()
    });
    let night = match episode::read_recording(Path::new(&night_path)) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("resident 1's night: {e}\n(write it with vigil_wing_record --out-dir DIR --site-dir {SITE_RECORDINGS})");
            return ExitCode::from(2);
        }
    };
    println!("resident 1's night: {night_path} ({})", night.meta.id);
    // Where the file comes from, taken before anything is written: the
    // checkout's commit, the command, and the sha256 of resident 1's night and
    // of the site's copy compared with it when that is another file.
    let ep_path = episode_path(&args);
    let mut inputs = vec![PathBuf::from(&night_path)];
    if Path::new(&ep_path).is_file() && !same_file(&ep_path, &night_path) {
        inputs.push(PathBuf::from(&ep_path));
    }
    // The demo home's commissioned care values the residents' care rules run with (care.rs).
    inputs.push(vigil_world::demo_home::path());
    // What the run writes: --out and its folder's manifest.json, which the
    // day's record is merged into. A change to them, as to an input, leaves
    // the stamp clean; any other uncommitted change makes it "-dirty".
    let outputs: Vec<PathBuf> = arg(&args, "--out")
        .map(|o| {
            let out = Path::new(o);
            let dir = out.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
            vec![out.to_path_buf(), dir.join("manifest.json")]
        })
        .unwrap_or_default();
    let made = match Provenance::now(&inputs, &outputs) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    println!("provenance: commit {}, {} input(s), {}", made.commit, made.inputs.len(), made.command);
    if made.commit.ends_with("-dirty") {
        println!("  (uncommitted changes to tracked files other than its inputs and outputs: the gate refuses a manifest commit that is not a commit id)");
    }
    let t0 = Instant::now();
    let mut day = simulate(seed, night);
    recorder::stamp(&mut day.recording.meta, &made, seed);
    let rec = &day.recording;
    let json = match serde_json::to_string(rec) {
        Ok(j) => j,
        Err(e) => {
            eprintln!("serialise: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "simulated {} residents in {:.1} s (seed {seed}): {} spans, {} events, {} breathing samples, {} visits, {} robot spans",
        rec.residents.len(),
        t0.elapsed().as_secs_f64(),
        rec.residents.iter().map(|r| r.timeline.len()).sum::<usize>(),
        rec.residents.iter().map(|r| r.events.len()).sum::<usize>(),
        rec.residents.iter().map(|r| r.breathing.len()).sum::<usize>(),
        rec.visits.len(),
        rec.robot.len()
    );
    for line in check::resident_table(&day) {
        println!("  {line}");
    }
    if verbose {
        println!("floor plan:");
        for line in day.floor_plan.describe() {
            println!("  {line}");
        }
        for res in &rec.residents {
            println!("{} events:", res.info.id);
            for e in res
                .events
                .iter()
                .filter(|e| e.kind != EventKind::StateChanged)
            {
                println!(
                    "  {}  {:<18} {:<6} {:<15} {}",
                    clock(e.t as f64),
                    format!("{:?}", e.kind),
                    format!("{:?}", e.severity),
                    e.source,
                    e.message
                );
            }
        }
        println!("breathing samples:\n  clock       resident     source           est   truth  error  SNR dB  dist m  quality");
        for b in rec.residents.iter().flat_map(|r| r.breathing.iter()) {
            println!(
                "  {:<11} {:<12} {:<15} {:5.2}  {:5.2}  {:+5.2}  {:6.1}  {:6.2}  {:7.1}",
                clock(b.t as f64),
                b.resident_id,
                b.source,
                b.rate_bpm,
                b.truth_bpm,
                b.rate_bpm - b.truth_bpm,
                b.snr_db,
                b.distance_m,
                b.quality
            );
            // What shaped this sample's truth: the respiration events over its
            // truth window (events_in(t - 20 s, t)), for a day-window sample.
            match day.breathing_events.iter().find(|e| e.resident_id == b.resident_id && e.t == b.t) {
                Some(e) if e.events.is_empty() => println!("               respiration events in the truth window: none"),
                Some(e) => {
                    let list: Vec<String> = e.events.iter().map(|x| format!("{:?} {}-{}", x.kind, clock(x.t0), clock(x.t1))).collect();
                    println!("               respiration events in the truth window: {}", list.join(", "));
                }
                None => println!("               respiration events: not known (an episode sample: the recording carries no respiration model)"),
            }
        }
        println!("robot:");
        for a in &rec.robot {
            println!(
                "  {}-{}  {:<12} {}",
                clock(a.start_s as f64),
                clock(a.end_s as f64),
                format!("{:?}", a.mode),
                a.note
            );
        }
    }
    let ep_json = read_text(&ep_path);
    let report = check::run(
        &day,
        &json,
        ep_json.as_deref().map(|j| (ep_path.as_str(), j)),
    );
    println!("check:");
    for line in &report.lines {
        println!("  {line}");
    }
    if !report.passed() {
        eprintln!("CHECK FAILED: {}", report.failures.join("; "));
        return ExitCode::FAILURE;
    }
    if let Some(path) = arg(&args, "--out") {
        if let Err(e) = std::fs::write(path, &json) {
            eprintln!("cannot write {path}: {e}");
            return ExitCode::FAILURE;
        }
        println!("wrote {path} ({} bytes)", json.len());
        // Its record in the folder's manifest.json, beside vigil-wing's.
        let out = Path::new(path);
        let dir = out.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let name = out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match provenance::update_manifest(dir, &[(name, recorder::manifest_entry(json.as_bytes(), &made))]) {
            Ok(m) => println!("provenance: {}", m.display()),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}
