//! The day file from the home engine: day D, 00:00 to 24:00, of one
//! routine-window run of the whole care home
//! (`vigil_wing_record --routine-window 18:00 108000 --day D-1 --detail full`,
//! 18:00 the evening before to midnight after), read from its output folder.
//!
//! Every resident's day is what the product produced for that apartment:
//! - the timeline is the room node's perceived state at every change, split
//!   where the room node's own sleep scoring changes (its insights report,
//!   `ApartmentNightLog.insights`: vigil-insights on the node, live), and
//!   placed in the room holding the perceived resident position;
//! - events, breathing estimates and robot modes are the product's, on the
//!   day clock;
//! - visits are the staff app's records;
//! - alarm episodes are the room node's own records (vigil_care::episode,
//!   `ApartmentNightLog.episodes`), shifted to the day clock, never
//!   re-derived;
//! - last night's summary is the node's report; the day's mobility is
//!   vigil-insights' `night::mobility` on the node's epochs;
//! - the 3D is each apartment's one site recording of the run, the engine's
//!   keyframed copy (vigil-wing `site_recording` with `keyframes`), named
//!   with the sha256 the wing pins and the tolerances its manifest states
//!   (`frames_entry`): the day never writes a second copy.
//!
//! The simulator's truth is read only where the file says so (nowhere in
//! the timeline, events or summaries). The run starts the evening before,
//! so a state already lasting at midnight has its true duration
//! (`carried_in_s`), and last night's summary covers the whole night.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use vigil_contract::{
    ActivityEpoch, AlarmEpisode, ApartmentNightLog, BreathingSample, CareEvent, DayFrames, DayMeta, DayRecording,
    EpisodeRaise, EpisodeResponse, HomeNightLog, InputDigest, Layout, MobilitySummary, MonoS, PerceptionRecording, Provenance,
    ProvenanceKind, Recording, RefusedAction, ResidentDay, RobotActivity, RobotMode, RoomNodeInsights, SiteFileEntry,
    SleepSummary, StaffVisitRecord, StateSpan, Visit, VisitKind, WardRoom, WingApartment, WingRecording,
    CONTRACT_VERSION, STAFF_APP,
};
use vigil_contract::calendar;
use vigil_core::state::{PersonState, Role};

/// Seconds in a day.
pub const DAY_S: f64 = 86_400.0;

/// One file read, with the sha256 of its JSON.
#[derive(Clone, Debug)]
pub struct Read<T> {
    pub value: T,
    pub name: String,
    pub sha256: String,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn read_json<T: serde::de::DeserializeOwned>(dir: &Path, name: &str) -> Result<Read<T>, String> {
    let path = dir.join(name);
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let value = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Read { value, name: name.to_string(), sha256: sha256_hex(&bytes) })
}

/// The file names of a home run (vigil-wing `output`): the wing, the logs,
/// each apartment's recording and its perception.
pub fn wing_file(run_id: &str) -> String {
    format!("{run_id}.json")
}
pub fn log_file(run_id: &str) -> String {
    format!("{run_id}_log.json")
}
pub fn perception_file(recording_id: &str) -> String {
    format!("{recording_id}_perception.json")
}

/// The apartment recording's plain file name from the wing's site path
/// ("recordings/wing_routine_…_apt-3.json.gz" → "wing_routine_…_apt-3.json").
fn plain_name(site_path: &str) -> String {
    let base = site_path.rsplit('/').next().unwrap_or(site_path);
    base.strip_suffix(".gz").unwrap_or(base).to_string()
}

/// The run's head: the wing and the logs (the apartments are read one at a time).
pub struct RunHead {
    pub dir: PathBuf,
    pub run_id: String,
    pub wing: Read<WingRecording>,
    pub log: Read<HomeNightLog>,
    /// Run time of day D's midnight.
    pub midnight_t: f64,
    /// Day D, "YYYY-MM-DD": the date after the evening the run starts on.
    pub day: String,
}

pub fn read_head(dir: &Path, run_id: &str) -> Result<RunHead, String> {
    let wing: Read<WingRecording> = read_json(dir, &wing_file(run_id))?;
    let log: Read<HomeNightLog> = read_json(dir, &log_file(run_id))?;
    // The date comes from the run's calendar (vigil_wing_record --date: the
    // evening it starts on), never from file or run names.
    let calendar = log.value.calendar.as_ref().ok_or_else(|| {
        format!("{run_id}: the run's log has no calendar (record it with vigil_wing_record --date)")
    })?;
    let day = calendar::add_days(&calendar.date, 1)?;
    let start = log.value.start_clock_s as f64;
    let duration = log.value.duration_s as f64;
    // The contract's one rule: the run starts on the evening of its date at
    // night clock `night_clock(start)`, so D's midnight is where that clock
    // passes 24:00. A run starting after midnight cannot cover D's start.
    let night_start = calendar::night_clock(start);
    if !(start >= 0.0 && night_start < DAY_S) {
        return Err(format!(
            "{run_id}: the run must start on the evening before the day (start clock {start} s is after midnight)"
        ));
    }
    let midnight_t = DAY_S - night_start;
    if duration + 1e-3 < midnight_t + DAY_S {
        return Err(format!(
            "{run_id}: {duration} s run ends before the day's end ({} s needed from {start} s)",
            midnight_t + DAY_S
        ));
    }
    Ok(RunHead { dir: dir.to_path_buf(), run_id: run_id.to_string(), wing, log, midnight_t, day })
}

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];

/// "12 November 2026" of "2026-11-12".
pub fn day_label(date: &str) -> Result<String, String> {
    let (y, m, d) = calendar::parse_date(date)?;
    Ok(format!("{d} {} {y}", MONTHS[(m - 1) as usize]))
}

/// Run time ↔ day clock: day D's midnight and the run's end, in run time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayClock {
    pub midnight_t: f64,
    pub end_t: f64,
}

impl DayClock {
    /// Day-clock time of a run time.
    pub fn clock(&self, t: f64) -> f64 {
        t - self.midnight_t
    }

    pub fn in_day(&self, t: f64) -> bool {
        (0.0..DAY_S).contains(&self.clock(t))
    }
}

impl RunHead {
    pub fn day_clock(&self) -> DayClock {
        DayClock { midnight_t: self.midnight_t, end_t: self.log.value.duration_s as f64 }
    }
}

/// The room of the layout holding `p`, if any.
fn room_at(layout: &Layout, p: [f32; 2]) -> Option<String> {
    layout.rooms.iter().find(|r| r.contains(p)).map(|r| r.id.clone())
}

fn in_bed_or_chair(s: PersonState) -> bool {
    matches!(
        s,
        PersonState::LyingInBed | PersonState::SittingInBed | PersonState::SittingInChair | PersonState::SittingInWheelchair
    )
}

/// The room node's own insights report, as the run logged it (the node's
/// InsightsFinish reply). It is never recomputed here: the node scored its
/// epochs live, from its radar estimates with their flags.
fn node_insights<'a>(head: &RunHead, apt: &WingApartment, log: &'a ApartmentNightLog) -> Result<&'a RoomNodeInsights, String> {
    log.insights.as_ref().ok_or_else(|| {
        format!(
            "{}: {}'s room node logged no insights report (the run must configure its insights with InsightsConfigure and finish them with InsightsFinish)",
            head.run_id, apt.id
        )
    })
}

/// The ceiling radar's estimates carry the room node's device id (ENGINE_API.md,
/// "Device and resident ids"); the head radar's carry the robot's.
fn is_ceiling(apt: &WingApartment, b: &BreathingSample) -> bool {
    b.source == apt.ceiling_node_id
}

/// Every breathing sample comes from the apartment's room node or robot, and
/// every event from those or the staff app (`STAFF_APP`; device ids only,
/// never sensor ids): anything else is a run this assembler cannot read
/// correctly.
pub fn check_sources<'a>(
    apartment_id: &str,
    ceiling_node_id: &str,
    robot_id: &str,
    breathing: impl IntoIterator<Item = &'a str>,
    events: impl IntoIterator<Item = &'a str>,
) -> Result<(), String> {
    for s in breathing {
        if s != ceiling_node_id && s != robot_id {
            return Err(format!(
                "{apartment_id}: breathing source {s:?} is neither {ceiling_node_id:?} nor {robot_id:?}"
            ));
        }
    }
    for s in events {
        if s != ceiling_node_id && s != robot_id && s != STAFF_APP {
            return Err(format!(
                "{apartment_id}: event source {s:?} is none of {ceiling_node_id:?}, {robot_id:?}, {STAFF_APP:?}"
            ));
        }
    }
    Ok(())
}

/// Product timeline over the run: perceived state, split at sleep-scoring
/// changes, with the room of the perceived position. Run times.
struct RunSpan {
    start: f64,
    end: f64,
    state: PersonState,
    asleep: bool,
    room: String,
}

fn run_timeline(
    head: &RunHead,
    rec: &Recording,
    perception: &PerceptionRecording,
    log: &ApartmentNightLog,
    epochs: &[ActivityEpoch],
) -> Vec<RunSpan> {
    let start_clock = head.log.value.start_clock_s as f64;
    let end = head.log.value.duration_s as f64;
    // Boundaries: every perceived change and every epoch start.
    let mut cuts: Vec<f64> = log.perceived.iter().map(|c| MonoS::from_f32(c.t).secs()).collect();
    cuts.extend(epochs.iter().map(|e| e.start_s as f64 - start_clock));
    cuts.push(0.0);
    cuts.retain(|t| (0.0..end).contains(t));
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    let state_at = |t: f64| {
        log.perceived.iter().take_while(|c| MonoS::from_f32(c.t).secs() <= t).last().map(|c| c.state).unwrap_or(PersonState::OutOfView)
    };
    let asleep_at = |t: f64| {
        let c = t + start_clock;
        epochs
            .iter()
            .take_while(|e| e.start_s as f64 <= c)
            .last()
            .and_then(|e| e.asleep)
            .unwrap_or(false)
    };
    // The perceived resident position nearest after each cut (perception frames ascending).
    let mut fi = 0usize;
    let mut last_room = String::from("unseen");
    let mut out: Vec<RunSpan> = Vec::new();
    for (i, &t0) in cuts.iter().enumerate() {
        let t1 = cuts.get(i + 1).copied().unwrap_or(end);
        let state = state_at(t0);
        let asleep = in_bed_or_chair(state) && asleep_at(t0);
        while fi < perception.frames.len() && (MonoS::from_f32(perception.frames[fi].t).secs()) < t0 {
            fi += 1;
        }
        let pos = perception.frames[fi.min(perception.frames.len().saturating_sub(1))..]
            .iter()
            .take_while(|f| (MonoS::from_f32(f.t).secs()) < t1)
            .find_map(|f| f.people.iter().find(|p| p.role == Role::Resident).and_then(|p| p.position));
        let room = match state {
            PersonState::InBathroom => "bathroom".to_string(),
            PersonState::OutOfView => "unseen".to_string(),
            _ => pos.and_then(|p| room_at(&rec.layout, p)).unwrap_or_else(|| last_room.clone()),
        };
        last_room = room.clone();
        match out.last_mut() {
            Some(prev) if prev.state == state && prev.asleep == asleep && prev.room == room => prev.end = t1,
            _ => out.push(RunSpan { start: t0, end: t1, state, asleep, room }),
        }
    }
    let _ = head;
    out
}

/// The day's spans (day clock, gap-free over [0, 86 400)) and how long the
/// first had lasted at midnight.
fn day_timeline(dc: DayClock, spans: &[RunSpan]) -> (Vec<StateSpan>, Option<f32>) {
    let m = dc.midnight_t;
    let mut out = Vec::new();
    let mut carried = None;
    for s in spans {
        let (a, b) = (dc.clock(s.start).max(0.0), dc.clock(s.end).min(DAY_S));
        if b <= a {
            continue;
        }
        if out.is_empty() {
            carried = Some((m - s.start).max(0.0) as f32);
        }
        out.push(StateSpan { start_s: a as f32, end_s: b as f32, state: s.state, asleep: s.asleep, room: s.room.clone() });
    }
    (out, carried)
}

fn shift_event(dc: DayClock, e: &CareEvent) -> CareEvent {
    CareEvent { t: dc.clock(MonoS::from_f32(e.t).secs()) as f32, ..e.clone() }
}

fn shift_breathing(dc: DayClock, b: &BreathingSample) -> BreathingSample {
    BreathingSample { t: dc.clock(MonoS::from_f32(b.t).secs()) as f32, ..b.clone() }
}

/// The room node's recorded alarm episodes that are open at some time of
/// the day, as recorded (vigil_care::episode; never re-derived here), with
/// every time on the day clock. One still open at midnight opens before 0;
/// one opened before the run's end and never resolved stays unresolved.
pub fn day_episodes(dc: DayClock, recorded: &[AlarmEpisode]) -> Vec<AlarmEpisode> {
    let day_end_t = dc.midnight_t + DAY_S;
    let at = |t: MonoS| MonoS::new(dc.clock(t.secs()));
    let at_opt = |t: Option<MonoS>| t.map(at);
    let raise = |r: &EpisodeRaise| EpisodeRaise { t: at(r.t), ..*r };
    recorded
        .iter()
        .filter(|e| e.opened_t.secs() < day_end_t && e.resolved_t.is_none_or(|t| t.secs() >= dc.midnight_t))
        .map(|e| AlarmEpisode {
            opened_t: at(e.opened_t),
            raised: e.raised.iter().map(raise).collect(),
            headlines: e.headlines.iter().map(raise).collect(),
            acknowledged_t: at_opt(e.acknowledged_t),
            arrived_t: at_opt(e.arrived_t),
            escalated_t: at_opt(e.escalated_t),
            resolved_t: at_opt(e.resolved_t),
            responses: e.responses.iter().map(|r| EpisodeResponse { t: at(r.t), ..r.clone() }).collect(),
            refused: e.refused.iter().map(|r| RefusedAction { t: at(r.t), ..r.clone() }).collect(),
            ..e.clone()
        })
        .collect()
}

/// Visits of the staff app's records whose carer arrived during the day.
fn visits_of(dc: DayClock, records: &[StaffVisitRecord], resident_of: &dyn Fn(&str) -> Option<String>) -> Vec<Visit> {
    records
        .iter()
        .filter_map(|v| {
            let arrived = v.arrived_t? as f64;
            if !dc.in_day(arrived) {
                return None;
            }
            let left = v.left_t.map(|t| MonoS::from_f32(t).secs()).unwrap_or(arrived);
            Some(Visit {
                start_s: dc.clock(arrived) as f32,
                end_s: dc.clock(left).min(DAY_S) as f32,
                resident_id: resident_of(&v.apartment_id)?,
                kind: VisitKind::AlarmResponse,
                who: v.staff_id.clone(),
            })
        })
        .collect()
}

/// The robot's activity over the day from the mode log (each mode until the next).
fn robot_day(dc: DayClock, changes: &[vigil_contract::RobotModeChange], resident_id: &str) -> Vec<RobotActivity> {
    let mut out = Vec::new();
    for (i, c) in changes.iter().enumerate() {
        let t1 = changes.get(i + 1).map(|n| MonoS::from_f32(n.t).secs()).unwrap_or(dc.end_t);
        let (a, b) = (dc.clock(MonoS::from_f32(c.t).secs()).max(0.0), dc.clock(t1).min(DAY_S));
        if b > a {
            out.push(RobotActivity {
                start_s: a as f32,
                end_s: b as f32,
                mode: c.mode,
                resident_id: resident_id.to_string(),
                note: c.note.clone(),
            });
        }
    }
    out
}

/// Last night's summary on the day clock, with its own counts over the whole night.
fn sleep_summary(
    head: &RunHead,
    report: &RoomNodeInsights,
    apt: &WingApartment,
    log: &ApartmentNightLog,
    records: &[StaffVisitRecord],
) -> SleepSummary {
    let s = &report.summary;
    let start_clock = head.log.value.start_clock_s as f64;
    // The main sleep period (bedtime to rise), else the analysis window; night clock.
    let (ws, we) = match (s.bedtime_s, s.rise_s) {
        (Some(a), Some(b)) => (a as f64, b as f64),
        _ => (s.window_start_s as f64, s.window_end_s as f64),
    };
    let run_t = |night_clock: f64| night_clock - start_clock;
    let inside = |t: f64| t >= run_t(ws) && t < run_t(we);
    let asleep_epoch = |t: f64| {
        let c = t + start_clock;
        report.epochs.iter().take_while(|e| e.start_s as f64 <= c).last().and_then(|e| e.asleep) == Some(true)
    };
    let rates: Vec<f32> = log
        .breathing
        .iter()
        .filter(|b| is_ceiling(apt, b) && inside(MonoS::from_f32(b.t).secs()) && asleep_epoch(MonoS::from_f32(b.t).secs()))
        .map(|b| b.rate_bpm)
        .collect();
    let staff_visits =
        records.iter().filter(|v| v.apartment_id == apt.id && v.arrived_t.is_some_and(|t| inside(MonoS::from_f32(t).secs()))).count();
    let robot_helps = log
        .robot
        .iter()
        .filter(|c| matches!(c.mode, RobotMode::FetchingAid | RobotMode::Responding) && inside(MonoS::from_f32(c.t).secs()))
        .count();
    let to_day_clock = |night_clock: f64| night_clock.rem_euclid(DAY_S) as f32;
    SleepSummary {
        window_start_s: to_day_clock(ws),
        window_end_s: to_day_clock(we),
        time_in_bed_s: s.time_in_bed_s,
        time_asleep_s: s.total_sleep_s,
        wake_ups: s.wake_ups,
        bed_exits: s.bed_exits,
        efficiency: s.efficiency.unwrap_or(0.0),
        mean_breathing_bpm: if rates.is_empty() { 0.0 } else { rates.iter().sum::<f32>() / rates.len() as f32 },
        staff_visits: Some(staff_visits as u32),
        robot_helps: Some(robot_helps as u32),
        asleep_breathing_range_bpm: (!rates.is_empty())
            .then(|| [rates.iter().copied().fold(f32::INFINITY, f32::min), rates.iter().copied().fold(0.0, f32::max)]),
    }
}

/// Mobility over the day from the node's epochs (perceived track).
fn day_mobility(head: &RunHead, epochs: &[ActivityEpoch]) -> MobilitySummary {
    let start_clock = head.log.value.start_clock_s as f64;
    let dc = head.day_clock();
    let day: Vec<ActivityEpoch> =
        epochs.iter().filter(|e| dc.in_day(e.start_s as f64 - start_clock)).cloned().collect();
    vigil_insights::night::mobility(&day)
}

/// The run folder's manifest (vigil-wing output.rs `update_manifest`, through
/// `crate::provenance::update_manifest`):
/// `{ about, files: { name: SiteFileEntry } }`. Only this run's apartment
/// entries are read, through the contract's type. A commissioning run's
/// entries are refused: the day file is published, and such a run never is
/// (`SiteFileEntry::publish_refusal`).
pub struct RunManifest {
    files: serde_json::Map<String, serde_json::Value>,
}

impl RunManifest {
    pub fn read(head: &RunHead) -> Result<Read<RunManifest>, String> {
        let r: Read<serde_json::Value> = read_json(&head.dir, "manifest.json")?;
        let files = r.value.get("files").and_then(|f| f.as_object()).cloned().ok_or("manifest.json: no files")?;
        Ok(Read { value: RunManifest { files }, name: r.name, sha256: r.sha256 })
    }

    pub fn entry(&self, file: &str) -> Result<Option<SiteFileEntry>, String> {
        let entry: Option<SiteFileEntry> = self
            .files
            .get(file)
            .map(|v| serde_json::from_value(v.clone()).map_err(|e| format!("manifest.json {file}: {e}")))
            .transpose()?;
        match entry.as_ref().and_then(SiteFileEntry::publish_refusal) {
            Some(why) => Err(format!("manifest.json {file}: {why}")),
            None => Ok(entry),
        }
    }
}

/// The apartment's frames as the day file names them: the one site file of
/// this apartment and run that the website plays (the engine's keyframed
/// copy, vigil-wing `site_recording`, written and listed once by vigil-wing),
/// never a second copy. The chain is checked: the run folder's manifest names
/// the full recording this assembler read (`full_sha256`) and that recording's
/// site copy, which must be the one the wing pins. The tolerances are the
/// reduction's own steps.
pub fn frames_entry(
    apt: &WingApartment,
    full_file: &str,
    full_sha256: &str,
    recording_id: &str,
    midnight_t: f64,
    entry: Option<&SiteFileEntry>,
) -> Result<DayFrames, String> {
    let entry = entry.ok_or_else(|| format!("{}: the run's manifest.json has no entry for {full_file}", apt.id))?;
    if entry.sha256 != full_sha256 {
        return Err(format!(
            "{}: manifest.json names {full_file} with sha256 {}, not the file read ({full_sha256})",
            apt.id, entry.sha256
        ));
    }
    let site_sha = entry
        .site_sha256
        .as_deref()
        .ok_or_else(|| format!("{}: {full_file} has no site copy in manifest.json", apt.id))?;
    let pinned = apt.recording_sha256.as_deref().ok_or_else(|| format!("{}: the wing pins no recording sha256", apt.id))?;
    if site_sha != pinned {
        return Err(format!("{}: the site copy is {site_sha}, the wing pins {pinned}", apt.id));
    }
    let file = apt.recording.clone().ok_or_else(|| format!("{}: the wing names no recording", apt.id))?;
    let reduction = entry
        .reduction
        .as_ref()
        .ok_or_else(|| format!("{}: {full_file}'s site copy states no reduction", apt.id))?;
    Ok(DayFrames {
        apartment_id: apt.id.clone(),
        resident_ids: vec![apt.resident_id.clone()],
        recording_id: recording_id.to_string(),
        file,
        sha256: pinned.to_string(),
        // The site copy covers the whole run: its t = 0 on the day clock.
        start_clock_s: -(midnight_t as f32),
        source_frames: reduction.source_frames,
        kept_frames: reduction.frames,
        tolerances: reduction.steps.clone(),
    })
}

/// What the day file says about how it was made.
fn notes(head: &RunHead) -> Vec<String> {
    let w = &head.wing.value.meta;
    vec![
        format!("Alarms: real product code. Each room node's care rules ran on its own camera perception ({}).", w.posture_source),
        "Daily routine: a seeded behaviour model (vigil-day schedule), executed kinematically by the home engine (vigil-wing): constant-speed walks on planned paths, posture switches at the apartment's furniture. Timings are design choices.".into(),
        "Timeline: the room node's perceived state, split where the room node's sleep scoring changes; the room is where the perceived resident position lies.".into(),
        "Sleep: each room node scores asleep or awake per 30 s epoch itself (vigil-insights on the node) when the run gives it a frozen sleep model; without one, sleep is not scored (the node's report lists its inputs).".into(),
        "Breathing: real product code (vigil-radar) on the radar signal physics of the home engine.".into(),
        "Staff: visit records of the staff app. The carers are simulated (their routes, walking speed and response times are design values).".into(),
        "Robot: the robot product's mission modes, logged by the engine.".into(),
        format!("Run: {} from {} s on the evening before; day D is run time {} s to {} s.", head.run_id, head.log.value.start_clock_s, head.midnight_t, head.midnight_t + DAY_S),
    ]
}

/// Read every apartment of the run and assemble day D.
pub fn assemble(head: &RunHead, command: &str) -> Result<DayRecording, String> {
    let wing = &head.wing.value;
    let log = &head.log.value;
    let manifest = RunManifest::read(head)?;
    let mut digests = vec![
        InputDigest { name: head.wing.name.clone(), sha256: head.wing.sha256.clone() },
        InputDigest { name: head.log.name.clone(), sha256: head.log.sha256.clone() },
        InputDigest { name: manifest.name.clone(), sha256: manifest.sha256.clone() },
    ];
    let resident_of = |apt_id: &str| wing.apartments.iter().find(|a| a.id == apt_id).map(|a| a.resident_id.clone());
    let mut residents = Vec::new();
    let mut robot = Vec::new();
    let mut frames = Vec::new();
    let mut layout: Option<Layout> = None;
    for apt in &wing.apartments {
        let alog = log
            .apartments
            .iter()
            .find(|a| a.apartment_id == apt.id)
            .ok_or_else(|| format!("{}: no log for {}", head.run_id, apt.id))?;
        check_sources(
            &apt.id,
            &apt.ceiling_node_id,
            &apt.robot_id,
            alog.breathing.iter().map(|b| b.source.as_str()),
            alog.events.iter().map(|e| e.source.as_str()),
        )?;
        // The run folder holds the full recording under the site file's plain name.
        let rec_name = plain_name(apt.recording.as_deref().ok_or_else(|| format!("{}: no recording", apt.id))?);
        let rec: Read<Recording> = read_json(&head.dir, &rec_name)?;
        let perc: Read<PerceptionRecording> = read_json(&head.dir, &perception_file(&rec.value.meta.id))?;
        digests.push(InputDigest { name: rec.name.clone(), sha256: rec.sha256.clone() });
        digests.push(InputDigest { name: perc.name.clone(), sha256: perc.sha256.clone() });
        let report = node_insights(head, apt, alog)?;
        let spans = run_timeline(head, &rec.value, &perc.value, alog, &report.epochs);
        let dc = head.day_clock();
        let (timeline, carried_in) = day_timeline(dc, &spans);
        let info = wing
            .residents
            .iter()
            .find(|r| r.id == apt.resident_id)
            .cloned()
            .ok_or_else(|| format!("{}: resident {} not in the wing", apt.id, apt.resident_id))?;
        let events: Vec<CareEvent> =
            alog.events.iter().filter(|e| dc.in_day(MonoS::from_f32(e.t).secs())).map(|e| shift_event(dc, e)).collect();
        let episodes = day_episodes(dc, &alog.episodes);
        residents.push(ResidentDay {
            info,
            timeline,
            carried_in_s: carried_in,
            breathing: alog.breathing.iter().filter(|b| dc.in_day(MonoS::from_f32(b.t).secs())).map(|b| shift_breathing(dc, b)).collect(),
            events,
            sleep: sleep_summary(head, report, apt, alog, &log.visits),
            mobility: day_mobility(head, &report.epochs),
            provenance: Some(report.summary.provenance.clone()),
            parameters: report.summary.parameters.clone(),
            episodes,
        });
        robot.extend(robot_day(dc, &alog.robot, &apt.resident_id));
        if layout.is_none() {
            layout = Some(rec.value.layout.clone());
        }
        frames.push(frames_entry(
            apt,
            &rec.name,
            &rec.sha256,
            &rec.value.meta.id,
            head.midnight_t,
            manifest.value.entry(&rec.name)?.as_ref(),
        )?);
    }
    let mut visits = visits_of(head.day_clock(), &log.visits, &resident_of);
    visits.sort_by(|a, b| a.start_s.total_cmp(&b.start_s));
    let rooms = wing
        .apartments
        .iter()
        .map(|a| WardRoom { id: a.id.clone(), name: a.name.clone(), resident_ids: vec![a.resident_id.clone()] })
        .collect();
    let day = DayRecording {
        meta: DayMeta {
            contract_version: CONTRACT_VERSION,
            id: format!("day_{}", head.run_id),
            title: "A day in the care home".into(),
            // Day D from the run's calendar (read_head): the date after its evening.
            day_label: day_label(&head.day)?,
            date: Some(head.day.clone()),
            start_clock_s: 0.0,
            end_clock_s: DAY_S as f32,
            generator: format!("vigil-day {} assemble", env!("CARGO_PKG_VERSION")),
            // Not recorded: `vigil_day_assemble --check` requires the same bytes as
            // a fresh assembly, which a commit in the file would break at every
            // later commit. Its inputs' sha256s are in `provenance`.
            commit: None,
            physics_notes: notes(head),
            provenance: Some(Provenance {
                kind: ProvenanceKind::MeasuredInSim,
                method: format!("vigil-day {} assemble: {command}", env!("CARGO_PKG_VERSION")),
                inputs: digests,
                notes: vec!["Behaviour and staffing are simulated; every timeline, event, summary and frame is the product's output in that simulation.".into()],
            }),
        },
        layout: layout.ok_or("the run has no apartments")?,
        ward_name: wing.layout.name.clone(),
        rooms,
        residents,
        visits,
        robot,
        episodes: Vec::new(),
        frames,
    };
    Ok(day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_names() {
        assert_eq!(plain_name("recordings/wing_routine_d00_1800_108000s_apt-3.json.gz"), "wing_routine_d00_1800_108000s_apt-3.json");
        assert_eq!(plain_name("x.json"), "x.json");
    }

    /// A run from 18:00 the evening before (midnight at run time 21 600 s), 30 h long.
    const DC: DayClock = DayClock { midnight_t: 21_600.0, end_t: 108_000.0 };

    fn span(start: f64, end: f64, state: PersonState, asleep: bool) -> RunSpan {
        RunSpan { start, end, state, asleep, room: "bedroom".into() }
    }

    #[test]
    fn the_day_is_clipped_to_midnights_and_knows_how_long_sleep_had_lasted() {
        // Up until 22:37 (run 16 620 s), asleep until 06:50 the next morning, up until the end.
        let spans = vec![
            span(0.0, 16_620.0, PersonState::SittingInChair, false),
            span(16_620.0, 46_200.0, PersonState::LyingInBed, true),
            span(46_200.0, 108_000.0, PersonState::SittingInChair, false),
        ];
        let (day, carried) = day_timeline(DC, &spans);
        assert_eq!(day.len(), 2);
        assert_eq!(day[0].start_s, 0.0);
        assert!(day[0].asleep);
        assert_eq!(day[0].end_s, (46_200.0 - 21_600.0) as f32);
        assert_eq!(day.last().unwrap().end_s, DAY_S as f32);
        // Asleep since 22:37: 1 h 23 min before midnight.
        assert_eq!(carried, Some((21_600.0 - 16_620.0) as f32));
    }

    #[test]
    fn robot_modes_and_visits_land_on_the_day_clock() {
        let changes = vec![
            vigil_contract::RobotModeChange { t: 0.0, mode: RobotMode::Docked, note: "Docked".into() },
            vigil_contract::RobotModeChange { t: 30_000.0, mode: RobotMode::FetchingAid, note: "Bringing the walker".into() },
            vigil_contract::RobotModeChange { t: 30_060.0, mode: RobotMode::Docked, note: "Docked".into() },
        ];
        let day = robot_day(DC, &changes, "resident-1");
        assert_eq!(day[0].start_s, 0.0);
        assert_eq!(day[1].start_s, (30_000.0 - 21_600.0) as f32);
        assert_eq!(day.last().unwrap().end_s, DAY_S as f32);
        let records = vec![
            // Before midnight: belongs to last night, not to the day.
            StaffVisitRecord { staff_id: "staff-1".into(), apartment_id: "apt-1".into(), reason: vigil_contract::EventKind::BedExit, alerted_t: 20_000.0, acknowledged_t: Some(20_018.0), arrived_t: Some(20_050.0), left_t: Some(20_200.0), walk_m: 20.0 },
            StaffVisitRecord { staff_id: "staff-2".into(), apartment_id: "apt-1".into(), reason: vigil_contract::EventKind::Fall, alerted_t: 30_000.0, acknowledged_t: Some(30_018.0), arrived_t: Some(30_040.0), left_t: Some(30_400.0), walk_m: 25.0 },
        ];
        let visits = visits_of(DC, &records, &|_| Some("resident-1".into()));
        assert_eq!(visits.len(), 1);
        assert_eq!(visits[0].who, "staff-2");
        assert_eq!(visits[0].start_s, (30_040.0 - 21_600.0) as f32);
    }

    fn episode(id: u32, opened_t: f64, acknowledged: f64, arrived: f64, resolved: Option<f64>) -> AlarmEpisode {
        use vigil_contract::{EpisodeResolution, EventKind, Severity};
        let raise = EpisodeRaise { t: MonoS::new(opened_t), kind: EventKind::BedExit, severity: Severity::Alert };
        AlarmEpisode {
            id,
            boot: 2,
            boot_nonce: 0x5eed_0000_0000_0002,
            apartment_id: "apt-1".into(),
            resident_id: "resident-1".into(),
            source: "ceiling-node-1".into(),
            opened_t: MonoS::new(opened_t),
            raised: vec![raise],
            headlines: vec![raise],
            acknowledged_t: Some(MonoS::new(acknowledged)),
            acknowledged_by: Some("staff-1".into()),
            arrived_t: Some(MonoS::new(arrived)),
            arrived_by: Some("staff-1".into()),
            escalated_t: None,
            resolved_t: resolved.map(MonoS::new),
            resolved_by: resolved.map(|_| "staff-1".into()),
            resolution: resolved.map(|_| EpisodeResolution::Staff),
            // The robot's response as the room node recorded it (read as a
            // record, the way day_episodes receives it).
            responses: vec![serde_json::from_value::<EpisodeResponse>(
                serde_json::json!({ "t": opened_t + 5.0, "kind": "RobotDispatched", "source": "robot-1" }),
            )
            .unwrap()],
            refused: vec![RefusedAction {
                t: MonoS::new(arrived + 5.0),
                action: vigil_contract::StaffActionKind::Resolve,
                by: Some("staff-1".into()),
                command_id: Some(format!("apt-1/{id}/resolve/{}", ((arrived + 5.0) * 1000.0) as u64)),
                reason: "the episode is already resolved".into(),
            }],
            post_fall: None,
            applied_commands: Vec::new(),
        }
    }

    #[test]
    fn the_room_nodes_episodes_open_during_the_day_are_kept_as_recorded_on_the_day_clock() {
        let recorded = vec![
            // Resolved before midnight: last night's.
            episode(1, 20_000.0, 20_018.0, 20_050.0, Some(20_200.0)),
            // Opened before midnight, resolved after it: carried in, opens before 0.
            episode(2, 21_500.0, 21_520.0, 21_560.0, Some(21_700.0)),
            // During the day.
            episode(3, 30_000.0, 30_018.0, 30_040.0, Some(30_400.0)),
            // Opened after the day (the run goes on to its end): not the day's.
            episode(4, 21_600.0 + 86_400.0, 108_010.0, 108_020.0, None),
        ];
        let day = day_episodes(DC, &recorded);
        assert_eq!(day.iter().map(|e| e.id).collect::<Vec<_>>(), [2, 3]);
        assert_eq!(day[0].opened_t, MonoS::new(-100.0));
        assert_eq!(day[0].resolved_t, Some(MonoS::new(100.0)));
        let e = &day[1];
        assert_eq!(e.opened_t, MonoS::new(8_400.0));
        assert_eq!(e.raised[0].t, MonoS::new(8_400.0));
        assert_eq!(e.headlines[0].t, MonoS::new(8_400.0));
        assert_eq!((e.acknowledged_t, e.arrived_t, e.resolved_t), (Some(MonoS::new(8_418.0)), Some(MonoS::new(8_440.0)), Some(MonoS::new(8_800.0))));
        // The robot's responses and the refused commands, on the day clock too.
        assert_eq!((e.responses[0].t, e.refused[0].t), (MonoS::new(8_405.0), MonoS::new(8_445.0)));
        // Everything else is the node's record, untouched.
        assert_eq!((e.source.as_str(), e.resolution), ("ceiling-node-1", recorded[2].resolution));
        assert_eq!((&e.refused[0].command_id, e.boot), (&recorded[2].refused[0].command_id, recorded[2].boot));
    }

    #[test]
    fn only_device_ids_are_accepted_as_sources() {
        let ok = check_sources(
            "apt-3",
            "ceiling-node-3",
            "robot-3",
            ["ceiling-node-3", "robot-3"],
            ["ceiling-node-3", "robot-3", STAFF_APP],
        );
        assert!(ok.is_ok());
        // A sensor id is not a source.
        let sensor = check_sources("apt-3", "ceiling-node-3", "robot-3", ["ceiling-radar"], []);
        assert!(sensor.unwrap_err().contains("ceiling-radar"));
        // Another apartment's node is not this one's.
        let other = check_sources("apt-3", "ceiling-node-3", "robot-3", ["ceiling-node-4"], []);
        assert!(other.is_err());
        let event = check_sources("apt-3", "ceiling-node-3", "robot-3", [], ["simulator"]);
        assert!(event.unwrap_err().contains("simulator"));
    }

    #[test]
    fn the_day_is_the_date_after_the_runs_evening_and_is_labelled_from_it() {
        // Day D is the contract's add_days(evening, 1); its label is the plain date.
        let d = calendar::add_days("2026-12-31", 1).unwrap();
        assert_eq!(d, "2027-01-01");
        assert_eq!(day_label(&d).unwrap(), "1 January 2027");
        assert_eq!(day_label("2026-11-12").unwrap(), "12 November 2026");
        assert!(day_label("2026-02-30").is_err());
        assert!(day_label("wing_routine_d02").is_err());
        // D's midnight in run time, by the night clock: 18:00 is 6 h before it; a
        // run starting at 02:00 has already passed it (the head rejects it).
        assert_eq!(DAY_S - calendar::night_clock(18.0 * 3600.0), 6.0 * 3600.0);
        assert!(calendar::night_clock(2.0 * 3600.0) >= DAY_S);
    }

    #[test]
    fn sha256_is_hex_of_the_bytes() {
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    /// A published wing's first apartment, pinned to a site copy.
    fn pinned_apartment() -> WingApartment {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../web/public/recordings/wing_night.json.gz");
        let file = std::fs::File::open(path).expect("the site's wing");
        let wing: WingRecording = serde_json::from_reader(flate2::read::GzDecoder::new(file)).expect("a wing");
        let mut apt = wing.apartments[0].clone();
        apt.recording = Some(format!("recordings/run_{}.json.gz", apt.id));
        apt.recording_sha256 = Some("site".into());
        apt
    }

    fn site_entry(full: &str, site: Option<&str>) -> SiteFileEntry {
        use vigil_contract::{DesignValue, Reduction};
        SiteFileEntry {
            sha256: full.into(),
            json_bytes: 100,
            bytes: None,
            source_sha256: None,
            site_sha256: site.map(String::from),
            reduction: Some(Reduction {
                method: "keyframes".into(),
                frames: 40,
                source_frames: 1080,
                steps: vec![DesignValue {
                    name: "position_m".into(),
                    value: 0.01,
                    unit: "m".into(),
                    kind: ProvenanceKind::Design,
                    note: "keyframe tolerance".into(),
                }],
            }),
            generator: "vigil-wing".into(),
            command: "vigil_wing_record".into(),
            commit: Some("abc".into()),
            draft: false,
            inputs: Default::default(),
            uncalibrated_aid_places: Vec::new(),
            render_backend: None,
        }
    }

    /// A commissioning run's manifest entries are refused (its aid places
    /// ran uncalibrated: not publishable), so no day file is made of it; a
    /// normal run's entry reads as written.
    #[test]
    fn a_commissioning_runs_manifest_is_refused() {
        let normal = site_entry("full", Some("site"));
        let mut commissioning = normal.clone();
        commissioning.uncalibrated_aid_places = vec![vigil_contract::UncalibratedAidPlace {
            apartment_id: "apt-1".into(),
            place: "the walker's parking place".into(),
            at: [2.95, 1.15],
            reason: vigil_contract::UncalibratedReason::NoRow,
        }];
        let files = [("a.json", &normal), ("b.json", &commissioning)]
            .into_iter()
            .map(|(name, e)| (name.to_string(), serde_json::to_value(e).unwrap()))
            .collect();
        let m = RunManifest { files };
        assert_eq!(m.entry("a.json").unwrap(), Some(normal));
        let err = m.entry("b.json").unwrap_err();
        assert!(err.starts_with("manifest.json b.json: commissioning run: uncalibrated aid places") && err.ends_with("not publishable"), "{err}");
        assert_eq!(m.entry("c.json").unwrap(), None);
    }

    #[test]
    fn the_day_names_the_engines_one_site_copy_with_its_stated_tolerances() {
        let apt = pinned_apartment();
        let file = format!("run_{}.json", apt.id);
        let entry = site_entry("full", Some("site"));
        let f = frames_entry(&apt, &file, "full", "run_apt", DC.midnight_t, Some(&entry)).unwrap();
        assert_eq!(f.file, format!("recordings/run_{}.json.gz", apt.id));
        assert_eq!(f.sha256, "site");
        assert_eq!(f.recording_id, "run_apt");
        assert_eq!(f.start_clock_s, -21_600.0);
        assert_eq!((f.kept_frames, f.source_frames), (40, 1080));
        assert_eq!(f.tolerances, entry.reduction.as_ref().unwrap().steps);
        assert_eq!(f.resident_ids, [apt.resident_id.clone()]);
    }

    #[test]
    fn every_broken_link_of_the_chain_is_an_error() {
        let apt = pinned_apartment();
        let file = format!("run_{}.json", apt.id);
        let m = DC.midnight_t;
        // No entry for the recording.
        assert!(frames_entry(&apt, &file, "full", "r", m, None).unwrap_err().contains("no entry"));
        // The manifest names another full recording than the one read.
        let other = site_entry("other", Some("site"));
        assert!(frames_entry(&apt, &file, "full", "r", m, Some(&other)).unwrap_err().contains("not the file read"));
        // The manifest's site copy is not the one the wing pins.
        let stale = site_entry("full", Some("old-site"));
        assert!(frames_entry(&apt, &file, "full", "r", m, Some(&stale)).unwrap_err().contains("the wing pins"));
        // No site copy, or no reduction stated.
        assert!(frames_entry(&apt, &file, "full", "r", m, Some(&site_entry("full", None))).is_err());
        let mut bare = site_entry("full", Some("site"));
        bare.reduction = None;
        assert!(frames_entry(&apt, &file, "full", "r", m, Some(&bare)).unwrap_err().contains("no reduction"));
        // A wing that pins nothing.
        let mut unpinned = apt.clone();
        unpinned.recording_sha256 = None;
        let entry = site_entry("full", Some("site"));
        assert!(frames_entry(&unpinned, &file, "full", "r", m, Some(&entry)).unwrap_err().contains("pins no"));
    }
}
