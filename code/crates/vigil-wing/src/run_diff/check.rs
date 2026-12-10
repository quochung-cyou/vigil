//! `vigil_run_diff --check`: the comparison's own cases, each on a pair of
//! synthetic run folders. Each run is written as `output::write_run` writes
//! a run (the run folder, the site folder and both manifests) from contract
//! values made here: two apartments, 3 s of frames, events, breathing and
//! perception. No home is built (no `WingSim`, no vigil-world `World`), so it
//! runs in phase B, where every home fails `World::new` until the place
//! bounds are measured again (PB22). Each case runs the command line itself
//! (`super::cli`) and checks its exit code and, from its JSON report or its
//! text, what it found.

use super::{cli as run_diff, MANIFEST, RESUMED_FROM, TEXT_CAP};
use crate::output;
use crate::sim::{apartment_recording_id, CostReport, HomeRun};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use vigil_contract::{
    ApartmentNightLog, ApartmentRef, BreathingSample, CareEvent, EventKind, FrameTiming, HomeNightLog, Layout, NightTruth,
    PerceptionFrame, PerceptionRecording, PerceptionSpec, PerceptionTiming, Recording, RecordingMeta, ResidentInfo, RobotModeChange,
    RobotSpec, RobotState, Severity, SiteFileEntry, StateChange, WingApartment, WingEvent, WingFrame, WingMeta, WingRecording,
    WorldFrame, CONTRACT_VERSION,
};
use vigil_core::robot::{LightMode, RobotMode};
use vigil_core::state::PersonState;

/// The synthetic run's id (`WingMeta.id`), so its files are `check_night*.json`.
const RUN: &str = "check_night";
const APARTMENTS: [&str; 2] = ["apt-1", "apt-2"];
const START_CLOCK_S: f32 = 7200.0;
const DURATION_S: f32 = 3.0;
/// Apartment frames at 10 Hz, perception frames at 5 Hz, breathing estimates at 10 Hz.
const FRAMES: usize = 30;
const PERCEPTION_FRAMES: usize = 15;
const BREATHING: usize = 25;
/// Each apartment's events: (t, kind, message).
const EVENTS: [(f32, EventKind, &str); 4] = [
    (0.5, EventKind::StateChanged, "lying in bed"),
    (1.2, EventKind::SittingOnBedEdge, "sitting on the bed edge"),
    (2.0, EventKind::BedExit, "out of bed"),
    (2.6, EventKind::StateChanged, "standing"),
];
const GENERATOR: &str = "vigil_run_diff --check (synthetic)";
const COMMAND: &str = "vigil_wing_record --synthetic";

/// What run B changes against run A (the base run).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Variant {
    Base,
    /// Every perception timing: other latencies.
    Timing,
    /// apt-2's recording: event #1's message.
    Event,
    /// Every breathing estimate in the night's log: another rate.
    Breathing,
}

fn layout() -> Layout {
    let name = "synthetic".into();
    Layout { name, ceiling_height_m: 2.5, rooms: Vec::new(), walls: Vec::new(), openings: Vec::new(), furniture: Vec::new(), zones: Vec::new() }
}

fn robot() -> RobotSpec {
    RobotSpec {
        name: "synthetic".into(),
        base_diameter_m: 0.4,
        base_height_m: 0.3,
        neck_min_m: 0.3,
        neck_max_m: 0.9,
        head_diameter_m: 0.2,
        head_height_m: 0.15,
        wheel_diameter_m: 0.1,
        max_speed_room_m_s: 0.4,
        max_speed_corridor_m_s: 0.8,
        mass_kg: 12.0,
        compute: Vec::new(),
    }
}

fn resident(slot: usize) -> ResidentInfo {
    let n = slot + 1;
    ResidentInfo { id: format!("r-{n}"), display_name: format!("Resident {n}"), room: "bedroom".into(), uses_walking_aid: false, fall_risk: "low".into() }
}

fn events(slot: usize) -> Vec<CareEvent> {
    EVENTS
        .iter()
        .map(|&(t, kind, message)| CareEvent {
            t,
            kind,
            severity: Severity::Info,
            resident_id: resident(slot).id,
            source: "care".into(),
            message: message.into(),
            state: None,
        })
        .collect()
}

fn breathing(slot: usize, rate_shift: f32) -> Vec<BreathingSample> {
    (0..BREATHING)
        .map(|k| BreathingSample {
            t: 0.1 * k as f32,
            resident_id: resident(slot).id,
            source: "ceiling-radar".into(),
            rate_bpm: 14.0 + 0.1 * k as f32 + rate_shift,
            truth_bpm: 14.0,
            quality: 0.8,
            distance_m: 2.2,
            snr_db: 12.0,
        })
        .collect()
}

fn frame(k: usize) -> WorldFrame {
    let robot = RobotState {
        position: [1.0 + 0.01 * k as f32, 2.0],
        yaw_rad: 0.0,
        linear_speed_m_s: 0.1,
        neck_m: 0.4,
        head_pitch_rad: 0.0,
        mode: RobotMode::Docked,
        light: LightMode::Off,
        path: Vec::new(),
        battery_pct: 90.0,
        towing: None,
        shutter_open: false,
        lidar: Vec::new(),
    };
    WorldFrame { t: 0.1 * k as f32, people: Vec::new(), robot, objects: Vec::new(), room_light: 0.05, doors: Vec::new() }
}

fn recording(slot: usize, v: Variant) -> Recording {
    let apt = APARTMENTS[slot];
    let mut events = events(slot);
    if v == Variant::Event && apt == "apt-2" {
        events[1].message = "the changed message".into();
    }
    let apartment = ApartmentRef {
        home_id: RUN.into(),
        id: apt.into(),
        number: slot as u32 + 1,
        name: format!("Apartment {}", slot + 1),
        long_bathroom_s: 1200.0,
        wander_risk: false,
        world_seed: Some(100 + slot as u64),
    };
    let meta = RecordingMeta {
        contract_version: CONTRACT_VERSION,
        id: apartment_recording_id(RUN, apt),
        title: format!("{apt}, synthetic"),
        description: GENERATOR.into(),
        start_clock_s: START_CLOCK_S,
        calendar: None,
        duration_s: DURATION_S,
        frame_rate_hz: 10.0,
        generator: GENERATOR.into(),
        physics_notes: Vec::new(),
        apartment: Some(apartment),
    };
    Recording {
        meta,
        layout: layout(),
        residents: vec![resident(slot)],
        robot: robot(),
        devices: Vec::new(),
        sensors: Vec::new(),
        frames: (0..FRAMES).map(frame).collect(),
        events,
        breathing: breathing(slot, 0.0),
        lidar_spec: None,
        nav_map: None,
        radar_traces: Vec::new(),
        episodes: Vec::new(),
    }
}

fn perception(slot: usize) -> PerceptionRecording {
    let spec = PerceptionSpec {
        model: "synthetic".into(),
        input_size: [320, 180],
        rate_hz: 5.0,
        int8: true,
        params: 0,
        macs: 0,
        classes: Vec::new(),
        keypoints: Vec::new(),
        runtime: "none".into(),
        model_sha256: None,
    };
    let frames = (0..PERCEPTION_FRAMES)
        .map(|k| PerceptionFrame {
            t: 0.2 * k as f32,
            people: Vec::new(),
            walker: None,
            robot: None,
            resident_state: PersonState::LyingInBed,
            resident_confidence: 0.9,
            truth_state: Some(PersonState::LyingInBed),
        })
        .collect();
    PerceptionRecording { recording: apartment_recording_id(RUN, APARTMENTS[slot]), spec, frames }
}

fn timing(slot: usize, v: Variant) -> PerceptionTiming {
    let base = if v == Variant::Timing { 20.0 } else { 11.0 };
    let frames = (0..PERCEPTION_FRAMES).map(|k| FrameTiming { t: 0.2 * k as f32, latency_ms: base + k as f32 }).collect();
    PerceptionTiming { recording: apartment_recording_id(RUN, APARTMENTS[slot]), frames }
}

fn night_log(slot: usize, v: Variant) -> ApartmentNightLog {
    let in_bed = StateChange { t: 0.0, state: PersonState::LyingInBed };
    let truth = NightTruth {
        states: vec![in_bed],
        asleep: Vec::new(),
        in_apartment: Vec::new(),
        reference_alerts: Vec::new(),
        aid_deliveries: Vec::new(),
        pendant_presses: Vec::new(),
    };
    ApartmentNightLog {
        apartment_id: APARTMENTS[slot].into(),
        resident_id: resident(slot).id,
        events: events(slot),
        perceived: vec![StateChange { t: 0.5, state: PersonState::LyingInBed }],
        breathing: breathing(slot, if v == Variant::Breathing { 0.5 } else { 0.0 }),
        robot: vec![RobotModeChange { t: 0.0, mode: RobotMode::Docked, note: "docked".into() }],
        robot_legs: Vec::new(),
        insights: None,
        episodes: Vec::new(),
        truth,
    }
}

fn wing() -> WingRecording {
    let meta = WingMeta {
        contract_version: CONTRACT_VERSION,
        id: RUN.into(),
        title: "synthetic".into(),
        description: GENERATOR.into(),
        start_clock_s: START_CLOCK_S,
        calendar: None,
        duration_s: DURATION_S,
        frame_rate_hz: 10.0,
        generator: GENERATOR.into(),
        posture_source: "synthetic".into(),
        physics_notes: Vec::new(),
        sources: Vec::new(),
        acceptance: None,
    };
    let apartments = (0..APARTMENTS.len())
        .map(|slot| {
            let x = 5.0 * slot as f32;
            WingApartment {
                id: APARTMENTS[slot].into(),
                number: slot as u32 + 1,
                name: format!("Apartment {}", slot + 1),
                resident_id: resident(slot).id,
                robot_id: format!("robot-{}", slot + 1),
                ceiling_node_id: format!("ceiling-{}", slot + 1),
                origin: [x, 0.0],
                yaw_rad: 0.0,
                door: [x + 2.0, 0.0],
                bed: [x + 1.0, 3.0],
                dock: [x + 0.5, 1.0],
                places: None,
                recording: None,
                recording_sha256: None,
            }
        })
        .collect();
    let events = (0..APARTMENTS.len())
        .flat_map(|slot| events(slot).into_iter().map(move |event| WingEvent { apartment_id: Some(APARTMENTS[slot].into()), event }))
        .collect();
    let frames = (0..FRAMES).map(|k| WingFrame { t: 0.1 * k as f32, people: Vec::new(), robots: Vec::new(), objects: Vec::new(), doors: Vec::new() }).collect();
    WingRecording {
        meta,
        layout: layout(),
        spaces: Vec::new(),
        apartments,
        residents: (0..APARTMENTS.len()).map(resident).collect(),
        staff: Vec::new(),
        robot: robot(),
        frames,
        events,
        breathing: Vec::new(),
        visits: Vec::new(),
        summaries: Vec::new(),
        episodes: Vec::new(),
        episode_updates: Vec::new(),
        staff_commands: Vec::new(),
    }
}

/// The synthetic home run, as `WingSim::finish_run` would hand it to `write_run`.
fn home(v: Variant) -> HomeRun {
    let slots = 0..APARTMENTS.len();
    let logs = HomeNightLog {
        contract_version: CONTRACT_VERSION,
        run_id: RUN.into(),
        night: 0,
        day_seed: None,
        start_clock_s: START_CLOCK_S,
        calendar: None,
        duration_s: DURATION_S,
        generator: GENERATOR.into(),
        apartments: slots.clone().map(|s| night_log(s, v)).collect(),
        visits: Vec::new(),
    };
    HomeRun {
        wing: wing(),
        apartments: slots.clone().map(|s| (recording(s, v), perception(s))).collect(),
        perception_timing: slots.map(|s| timing(s, v)).collect(),
        logs,
        cost: CostReport { camera_backend: "cpu", ..CostReport::default() },
        localisation: Vec::new(),
        robot_depth: Vec::new(),
        uncalibrated_aid_places: Vec::new(),
        kneels: Vec::new(),
    }
}

/// A manifest entry for `w`: the fields every entry has had, read as the
/// contract's `SiteFileEntry` (so a field added to it later, with a default,
/// changes nothing here), merged by the one manifest writer.
fn entry(w: &output::Written, gz: bool, command: &str) -> Result<(String, SiteFileEntry), String> {
    let (name, sha256, json_bytes) = match (&w.site, gz) {
        (Some(s), true) => (format!("{}.gz", w.file), s.sha256.clone(), s.json_bytes),
        (None, true) => (format!("{}.gz", w.file), w.sha256.clone(), w.json_bytes),
        (_, false) => (w.file.clone(), w.sha256.clone(), w.json_bytes),
    };
    let fields = json!({ "sha256": sha256, "jsonBytes": json_bytes, "generator": GENERATOR, "command": command, "commit": "synthetic", "inputs": {}, "renderBackend": "cpu" });
    let e = serde_json::from_value(fields).map_err(|e| format!("{name}: {e}"))?;
    Ok((name, e))
}

/// One synthetic run's folders.
struct Folders {
    out: PathBuf,
    site: PathBuf,
}

/// Run `v` written into `dir` (its `out` and `site` folders), every manifest
/// entry recording `command`.
fn write(v: Variant, dir: &Path, command: &str) -> Result<Folders, String> {
    let (out, site) = (dir.join("out"), dir.join("site"));
    let written = output::write_run(&mut home(v), &out, Some(&site))?;
    for (folder, gz) in [(&out, false), (&site, true)] {
        let entries = written.iter().map(|w| entry(w, gz, command)).collect::<Result<Vec<_>, String>>()?;
        vigil_day::provenance::update_manifest(folder, &entries)?;
    }
    Ok(Folders { out, site })
}

fn put(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Every manifest entry of both folders gets a `resumedFrom`, as a resumed
/// run's would (row A1b's field; its value here is a stand-in).
fn mark_resumed(f: &Folders) -> Result<(), String> {
    for folder in [&f.out, &f.site] {
        let path = folder.join(MANIFEST);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut doc: Value = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        let files = doc["files"].as_object_mut().ok_or(format!("{}: no files object", path.display()))?;
        for e in files.values_mut().filter_map(Value::as_object_mut) {
            e.insert(RESUMED_FROM.into(), json!([{ "checkpointSha256": "0".repeat(64), "tick": 150 }]));
        }
        put(&path, serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?.as_bytes())?;
    }
    Ok(())
}

/// One case of the check: the exit it must give, the one it gave, and what
/// its report lacked, if anything.
#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    pub name: String,
    pub expected: u8,
    pub exit: u8,
    pub problem: Option<String>,
}

impl Case {
    pub fn ok(&self) -> bool {
        self.exit == self.expected && self.problem.is_none()
    }
}

/// A pair of runs in its own folder: A the base run, B a variant.
struct Pair {
    dir: PathBuf,
    a: Folders,
    b: Folders,
}

fn path(p: &Path) -> String {
    p.display().to_string()
}

impl Pair {
    /// The command line on this pair (with `--site` if `site`, a JSON report, then `extra`).
    fn run(&self, name: &str, expected: u8, site: bool, extra: &[&str], expect: impl Fn(&Value, &str) -> Option<String>) -> Case {
        let report = self.dir.join(format!("report-{}.json", name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-")));
        let mut argv = vec![path(&self.a.out), path(&self.b.out)];
        if site {
            argv.extend(["--site".into(), path(&self.a.site), path(&self.b.site)]);
        }
        argv.extend(["--json".into(), path(&report)]);
        argv.extend(extra.iter().map(|x| x.to_string()));
        let (exit, text) = run_diff(&argv);
        let read = std::fs::read(&report).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        let problem = match (exit, read) {
            (2, _) => expect(&Value::Null, &text),
            (_, Some(r)) => expect(&r, &text),
            (_, None) => Some(format!("no JSON report at {}", report.display())),
        };
        Case { name: name.into(), expected, exit, problem }
    }
}

/// The differences a case's JSON report lists.
fn listed(r: &Value) -> Vec<&Value> {
    r["differences"].as_array().map(|d| d.iter().collect()).unwrap_or_default()
}

/// The first problem of a case's checks, if any.
fn first(checks: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    checks.into_iter().flatten().next()
}

fn identical(r: &Value) -> Option<String> {
    let n = listed(r).len();
    (r["identical"] != true || n > 0).then(|| format!("{n} differences: {:?}", listed(r).first()))
}

/// A difference at folder/file, stream, record and field.
fn has(r: &Value, at: [&str; 5]) -> Option<String> {
    let keys = ["folder", "file", "stream", "record", "field"];
    let found = listed(r).iter().any(|d| keys.iter().zip(at).all(|(k, v)| d[*k] == v));
    (!found).then(|| format!("no difference at {at:?}"))
}

/// How many differences of `stream` (none: any) name `field`.
fn count(r: &Value, stream: Option<&str>, field: &str) -> usize {
    listed(r).iter().filter(|d| stream.is_none_or(|s| d["stream"] == s) && d["field"] == field).count()
}

/// The files of one outcome.
fn outcomes(r: &Value, outcome: &str) -> usize {
    r["files"].as_array().map_or(0, |f| f.iter().filter(|x| x["outcome"] == outcome).count())
}

fn says(text: &str, what: &str) -> Option<String> {
    (!text.contains(what)).then(|| format!("the output does not say {what:?}: {text}"))
}

/// Every case on synthetic folders under `dir` (created; nothing is removed).
pub fn self_check(dir: &Path) -> Result<Vec<Case>, String> {
    let mut n = 0;
    let mut pair = |v: Variant, command: &str| -> Result<Pair, String> {
        n += 1;
        let d = dir.join(format!("{n:02}"));
        Ok(Pair { a: write(Variant::Base, &d.join("a"), COMMAND)?, b: write(v, &d.join("b"), command)?, dir: d })
    };
    let mut cases = Vec::new();
    // Both folders of each run: 2 apartments × (recording, perception, timing), the log, the wing, the manifest.
    let p = pair(Variant::Base, COMMAND)?;
    cases.push(p.run("two writes of one run", 0, true, &[], |r, _| {
        let files = r["files"].as_array().map_or(0, Vec::len);
        first([identical(r), (files != 18).then(|| format!("{files} files, not 9 per folder")), (outcomes(r, "excluded") != 4).then(|| "not 4 timing files left out".into())])
    }));
    let p = pair(Variant::Timing, COMMAND)?;
    cases.push(p.run("the perception timing differs, nothing else", 0, true, &[], |r, _| {
        first([identical(r), (outcomes(r, "equalAfterExclusions") != 2).then(|| "the manifests are not equal after the exclusions".into())])
    }));
    let p = pair(Variant::Event, COMMAND)?;
    cases.push(p.run("a changed field: apt-2's event #1", 1, true, &[], |r, _| {
        let first_at = |apt: &str| r["firstDivergence"].as_array().and_then(|f| f.iter().find(|d| d["apartment"] == apt).cloned());
        let apt2 = first_at("apt-2");
        first([
            has(r, ["out", "check_night_apt-2.json", "events", "#1", "message"]),
            has(r, ["site", "check_night_apt-2.json.gz", "events", "#1", "message"]),
            (apt2.as_ref().and_then(|d| d["t"].as_f64()) != Some(1.2)).then(|| format!("apt-2's first divergence: {apt2:?}")),
            first_at("apt-1").map(|d| format!("apt-1 diverges: {d}")),
        ])
    }));
    let p = pair(Variant::Breathing, COMMAND)?;
    cases.push(p.run("every breathing rate of the logs changed", 1, false, &[], |r, text| {
        let n = count(r, None, "rateBpm");
        let total = listed(r).len();
        first([
            (n != 2 * BREATHING).then(|| format!("{n} breathing rates differ, not {}", 2 * BREATHING)),
            has(r, ["out", "check_night_log.json", "apt-2/breathing", "#24", "rateBpm"]),
            says(text, &format!("differences: {total}, the first {TEXT_CAP} listed (every one in --json)")),
        ])
    }));
    let p = pair(Variant::Base, "vigil_wing_record --another-command")?;
    cases.push(p.run("the recorded command differs", 1, false, &[], |r, _| {
        let n = count(r, Some("files"), "command");
        first([has(r, ["out", MANIFEST, "files", "check_night.json", "command"]), (n != 6).then(|| format!("{n} entries' command differ, not 6"))])
    }));
    let p = pair(Variant::Base, COMMAND)?;
    put(&p.b.out.join("check_extra.json"), b"{}")?;
    cases.push(p.run("a file in one run only", 1, false, &[], |r, _| {
        first([has(r, ["out", "check_extra.json", "(file)", "", ""]), (outcomes(r, "onlyInB") != 1).then(|| "not one file only in B".into())])
    }));
    let p = pair(Variant::Base, COMMAND)?;
    put(&p.b.out.join("check_night_apt-3_perception_timing.json"), b"{}")?;
    cases.push(p.run("a perception timing file in one run only", 1, false, &[], |r, _| {
        has(r, ["out", "check_night_apt-3_perception_timing.json", "(file)", "", ""])
    }));
    let p = pair(Variant::Base, COMMAND)?;
    mark_resumed(&p.b)?;
    cases.push(p.run("resumedFrom on the resumed run, --resumed b", 0, true, &["--resumed", "b"], |r, _| {
        first([identical(r), (r["resumedFromLeftOut"] != 12).then(|| format!("resumedFrom left out of {} entries, not 12", r["resumedFromLeftOut"]))])
    }));
    cases.push(p.run("resumedFrom on the other run, --resumed a", 1, true, &["--resumed", "a"], |r, _| {
        let absent = listed(r).iter().filter(|d| d["note"].as_str().is_some_and(|n| n.contains("resumed run (A)"))).count();
        first([(absent != 12).then(|| format!("{absent} of A's entries lack it, not 12")), (count(r, Some("files"), RESUMED_FROM) < 24).then(|| "B's resumedFrom not reported".into())])
    }));
    cases.push(p.run("resumedFrom without --resumed", 1, true, &[], |r, _| {
        let n = count(r, Some("files"), RESUMED_FROM);
        (n != 12).then(|| format!("{n} entries' resumedFrom reported, not 12"))
    }));
    let p = pair(Variant::Base, COMMAND)?;
    cases.push(p.run("--resumed b, B without resumedFrom", 1, false, &["--resumed", "b"], |r, _| {
        let absent = listed(r).iter().filter(|d| d["note"].as_str().is_some_and(|n| n.contains("resumed run (B)"))).count();
        (absent != 6).then(|| format!("{absent} of B's entries reported, not 6"))
    }));
    // Inputs that are not run folders: exit 2, the cause named.
    let p = pair(Variant::Base, COMMAND)?;
    let rec = p.b.out.join("check_night_apt-2.json");
    let bytes = std::fs::read(&rec).map_err(|e| format!("{}: {e}", rec.display()))?;
    put(&rec, &bytes[..100])?;
    cases.push(p.run("a recording cut short", 2, false, &[], |_, text| says(text, "check_night_apt-2.json: not a Recording")));
    let p = pair(Variant::Base, COMMAND)?;
    put(&p.b.out.join(MANIFEST), b"not json")?;
    cases.push(p.run("a manifest that is not JSON", 2, false, &[], |_, text| says(text, "manifest.json: not JSON")));
    let p = pair(Variant::Base, COMMAND)?;
    let sub = p.b.out.join("checkpoints");
    std::fs::create_dir_all(&sub).map_err(|e| format!("{}: {e}", sub.display()))?;
    cases.push(p.run("a folder inside a run folder", 2, false, &[], |_, text| says(text, "a folder inside a run folder")));
    let missing = path(&dir.join("no-such-folder"));
    let usage: [(&str, Vec<String>, &str); 10] = [
        ("a folder that does not exist", vec![missing.clone(), missing.clone()], "no-such-folder"),
        ("no arguments", Vec::new(), "give A_DIR and B_DIR (0 given)"),
        ("one folder", vec!["A".into()], "give A_DIR and B_DIR (1 given)"),
        ("three folders", vec!["A".into(), "B".into(), "C".into()], "give A_DIR and B_DIR (3 given)"),
        ("--site with one folder", vec!["A".into(), "B".into(), "--site".into(), "S".into()], "--site takes A_SITE and B_SITE"),
        ("--resumed c", vec!["A".into(), "B".into(), "--resumed".into(), "c".into()], "--resumed takes a or b"),
        ("--json without a file", vec!["A".into(), "B".into(), "--json".into()], "--json takes OUT"),
        ("--resumed twice", ["A", "B", "--resumed", "a", "--resumed", "b"].map(String::from).to_vec(), "unknown or repeated argument --resumed"),
        ("DS's obsolete --mask latency", ["A", "B", "--mask", "latency"].map(String::from).to_vec(), "unknown or repeated argument --mask"),
        ("--check with another argument", vec!["--check".into(), "A".into()], "--check takes no other argument"),
    ];
    for (name, argv, what) in usage {
        let (exit, text) = run_diff(&argv);
        cases.push(Case { name: name.into(), expected: 2, exit, problem: says(&text, what) });
    }
    Ok(cases)
}

/// The cases' report: one line each, then the verdict; exit 0 when every
/// case gave its exit and its report what it must, 1 otherwise.
pub fn report(dir: &Path, cases: &[Case]) -> (u8, String) {
    let mut text = format!("vigil_run_diff --check: synthetic run folders under {} (no home is built)\n", dir.display());
    for (i, c) in cases.iter().enumerate() {
        let verdict = if c.ok() { "ok".to_string() } else { format!("FAILED{}", c.problem.as_ref().map(|p| format!(": {p}")).unwrap_or_default()) };
        text += &format!("case {:>2} {}: exit {} (expected {}) {verdict}\n", i + 1, c.name, c.exit, c.expected);
    }
    let failed = cases.iter().filter(|c| !c.ok()).count();
    match failed {
        0 => (0, text + &format!("check: {} cases, every one as expected (exit 0)\n", cases.len())),
        _ => (1, text + &format!("check: FAILED: {failed} of {} cases (exit 1)\n", cases.len())),
    }
}

/// `vigil_run_diff --check`, in a fresh folder under the system's temporary
/// directory (`TMPDIR`); the folders are left there.
pub fn cli() -> (u8, String) {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("vigil_run_diff-check-{}-{stamp}", std::process::id()));
    match self_check(&dir) {
        Ok(cases) => report(&dir, &cases),
        Err(e) => (2, format!("vigil_run_diff --check: {e}\n")),
    }
}
