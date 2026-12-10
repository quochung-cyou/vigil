//! The room node's perception over a window of a wing night, frame by frame,
//! beside the truth; and, over many nights, how it reads a fallen resident
//! with a carer beside them. Scoring and development only: the product never
//! sees the truth.
//!
//! Trace (renders):
//!
//!   vigil_perception_trace --recording DIR/wing_night_apt-N.json --from S --to S
//!       [--start S] [--model PATH] [--wing-seed N] [--night DIR/wing_night_apt-N_perception.json]
//!       [--out-before FILE] [--out-after FILE] [--detail-to S] [--quiet]
//!       [--floor-guard [--out-g0 FILE] [--out-g1 FILE]]
//!
//! Every camera frame from `--start` (default 0) to `--to` is rendered as the
//! night rendered it (vigil-world `CeilingCamera`: the recording's layout,
//! sensors and robot, the apartment's camera seed `WingConfig::apartment_seed
//! + 3`, the camera frame index) and run once through the network; the
//! outputs go through two room-node perceivers side by side: "before" (the
//! perceiver as it was before the floor-exit rule, `StateConfig::floor_exit`
//! off: its identity gate, floor hold and state rule)
//! and "after" (the defaults). From `--from` on, each frame is printed: the
//! truth (each person's state, floor position and visible pixels), then per
//! perceiver its state and every person it reports (track, role, posture
//! with the region's posture shares, floor position, aid) with whose pixels
//! its region holds. Who owns a pixel: each person is rendered alone, and a
//! person pixel of the full render is theirs where the ranges agree.
//! `--night` compares "before" with the night's own perception file (the
//! reproduction check); `--out-*` write each perceiver's frames as a
//! `PerceptionRecording` for `--scan`. `--floor-guard` (off by default; the
//! G plan's check T, its Amendment 1, A1.1) adds two more perceivers after
//! those: "g0" and "g1", "after" with G0 and with G1
//! (`IdentityConfig::floor_guard`), and with each of their states the rule
//! that left the identity where it is (`Perceiver::identity_rule`) and what
//! G did (`Perceiver::floor_guard_acts`).
//!
//! Scan (no rendering):
//!
//!   vigil_perception_trace --scan REC PERC [REC PERC ...]
//!
//! For each recording and a perception file of it, the episodes in which the
//! truly fallen resident (lying, sitting or kneeling on the floor) has a
//! carer within `NEAR_M`, and in them how the room node read the resident:
//! frames on the floor, frames off it (by state), changes off the floor, and
//! frames with the resident's identity on a figure nearer the carer.
//! Over every frame it also lists the runs whose perceived state is on the
//! floor while the truth is not, or the other way round.
//!
//! A candidate floor rule, measured (no rendering, not in the product):
//!
//!   vigil_perception_trace --floor-rule REC PERC [REC PERC ...]
//!
//! The rule: any track whose posture is LyingOnFloor for the care engine's
//! debounce (`CareConfig::debounce_s`, debounced per track as the engine
//! does it) raises a Fall alarm once no upright carer (a Staff track
//! standing or walking) is in view, whoever perception takes the track for.
//! Per recording: each alarm it would raise against the truth (someone truly
//! down or no one), each true fall against today's Fall alarms (the
//! recording's events) and the candidate's, and a SUMMARY line.
//!
//! The robot waiting in view, measured (renders):
//!
//!   vigil_perception_trace --robot-wait --model NAME=PATH [--model ...]
//!       --expect NAME=ONNX_SHA256,SIDECAR_SHA256 [--expect ...]
//!       --at NAME=X,Y|docked|wait-point [--at ...] [--compare NEW,OLD] [--control NAME]
//!       [--frames N] [--headings N] [--noise-seed-base S] [--model-compare NEW,OLD] [--out FILE]
//!       [--config NAME] [--control-certified 79b=SHA --certificate FILE] REC [REC ...]
//!
//! (`--at NAME=docked` keeps the scene frame's own docked robot, N-54's
//! geometry, one scene per recording and condition; `--at NAME=wait-point`
//! waits at the mission's first waiting place in each recording's apartment,
//! vigil-day `robot::wait_point`. `--noise-seed-base S` seeds apartment n's
//! camera noise S + n − 1 instead of the night's: a diagnosis on noise no
//! scoring run draws. `--model-compare NEW,OLD` judges model NEW against
//! model OLD at every place on the same scenes, by `wait_verdict` with OLD in
//! the old place's role and OLD's count at `--control` as the control, and
//! exits 3 unless every place passes.)
//!
//! Whether the room node reads a robot waiting at a place as a person, as
//! it did #79's night 79b (vigil-robot mission.rs `ROOM_VIEW_MARGIN_PX`).
//! Per wing apartment recording REC, its first camera frame with the
//! resident in bed is the scene, in two conditions: the resident alone in
//! bed, and the room empty. The robot is put at each place `--at`
//! (apartment frame, m) as the Waiting phase leaves it (`waiting_robot`),
//! at `--headings` headings evenly from 0 (default 8: the phase sets no
//! heading), and each scene is rendered once on the CPU renderer and
//! exposed `--frames` times (default 50) with the night's own camera noise
//! (the apartment's camera seed `WingConfig::apartment_seed + 3`, the frame
//! indices from the scene frame's own). Every exposure goes once through
//! each model and a fresh perceiver per scene, under `--config NAME` (the
//! real-video plan's names, RV.3: `vigil_perception_lab::configs`), else
//! `PerceptionConfig::default()` (the tool's old "P0", as `trace`'s "after"
//! one); the output records the name and the configuration's Debug string.
//! A model runs only at the sha256s `--expect` pins for it and its `.json`
//! sidecar. The tool refuses to start if `--out` already exists, so an older
//! output is never read as the run's.
//!
//! Counted, at two levels: the decode's person regions (raw) and the
//! perceiver's people (tracks), each false one whose box shares area with
//! the robot's true box (its rendered pixels'). False: in the empty room,
//! every one; in bed, a raw region whose centroid lies outside the
//! resident's true pixel box, and a track not paired with the resident's
//! floor position by Part E's rule (`door_leaf::frame_pairs`). Printed and
//! written (`--out`, JSON): the counts per place, model, condition and
//! level, per heading and apartment, the counted tracks, and the margins:
//! the least gap from the robot's box to a person, the least person-logit
//! margin over its cells and the largest person-cell group touching it
//! (against `decode::MIN_PERSON_CELLS`), and its least distance to the
//! image edge. `--compare NEW,OLD`, per model (`wait_verdict`): a breach
//! where NEW's count exceeds OLD's at either level, in either condition or
//! in total; else uninformative at each level where the `--control` place
//! (one known to draw a false person) counts none, in both conditions
//! together, and at every level without a control; else a pass. Any
//! uninformative level keeps the model from passing. Exits 3 unless every
//! model passes.
//!
//! `--control-certified 79b=SHA --certificate FILE` (the real-video plan's
//! dock-ghost row, RV.3 S-1, with `--model-compare`): the control is 79b,
//! and its counts are M1's there in FILE, an earlier `--robot-wait` output,
//! in place of OLD's. The tool hashes FILE and refuses it unless it is SHA.
//! Inside FILE it finds M1 by its model's and sidecar's sha256s, not by its
//! label, and refuses FILE unless its 79b place is 3.47,0.64, its eight
//! recordings are Part W's eight (phase C's apartment nights of 2026-11-11),
//! and its configuration is this run's (a FILE that records none is Part
//! W's Amendment 2 diagnosis, under the cell). It reads M1's counts at 79b,
//! both conditions together, and judges every place as usual: a level where
//! they are 0 is uninformative, a fail. Exit 0: every place passes; 3: a
//! place fails; 1: an error, nothing to read.
//!
//!   vigil_perception_trace --check
//!
//! runs the tool's own checks (pixel ownership, region shares, episodes,
//! the robot-wait rules).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use vigil_contract::{fixtures, PerceivedPerson, PerceivedPosture, PerceptionFrame, PerceptionRecording, RobotState, WorldFrame};
use vigil_core::robot::RobotMode;
use vigil_core::state::{PersonState, Role};
use vigil_optics::render::Image;
use vigil_optics::scene::Class;
use vigil_perception::decode::{self, Region};
use vigil_perception::model::Outputs;
use vigil_perception::spec::{CAMERA_H, CAMERA_W, GRID_W, PAD_TOP, SEG_PERSON, STRIDE};
use vigil_perception::{FloorGuard, IdentityConfig, ModelInfo, PerceptionConfig, Perceiver, RoomContext};
use vigil_wing::sim::WingConfig;
use vigil_world::camera_node::{CeilingCamera, Variation};

/// A carer this close to the fallen resident's pelvis is beside them, m [D]:
/// half a lying body's length (0.85 m of a 1.70 m stature) plus an arm's
/// reach (0.65 m).
const NEAR_M: f32 = 1.5;
/// Frames of an episode this close in time are one episode, s [D].
const EPISODE_GAP_S: f32 = 1.0;
/// A full-render person pixel is a person's own where the person rendered
/// alone has a surface within this range of it, m [D: well under a body's
/// thickness, well over the f32 range noise].
const SAME_SURFACE_M: f32 = 0.02;

/// Who owns each camera pixel: person `k` of the frame, or one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Owner {
    Person(usize),
    Robot,
    Walker,
    Other,
}

/// The owner of every pixel of the full render, from the full render and
/// one render of each person alone.
fn owners(full: &Image, alone: &[Image]) -> Vec<Owner> {
    (0..full.px.len())
        .map(|i| {
            let p = full.px[i];
            if p.class == Class::Robot as u8 {
                Owner::Robot
            } else if p.class == Class::Walker as u8 {
                Owner::Walker
            } else if p.class == Class::Person as u8 {
                alone
                    .iter()
                    .position(|a| a.px[i].class == Class::Person as u8 && (a.px[i].range_m - p.range_m).abs() <= SAME_SURFACE_M)
                    .map_or(Owner::Other, Owner::Person)
            } else {
                Owner::Other
            }
        })
        .collect()
}

/// The camera pixels of a network cell (stride 4 on the padded input).
fn cell_pixels(cell: usize) -> impl Iterator<Item = usize> {
    let (cx, cy) = (cell % GRID_W, cell / GRID_W);
    (0..STRIDE).flat_map(move |dy| {
        (0..STRIDE).filter_map(move |dx| {
            let (x, y) = (cx * STRIDE + dx, (cy * STRIDE + dy) as i64 - PAD_TOP as i64);
            (x < CAMERA_W && y >= 0 && (y as usize) < CAMERA_H).then(|| y as usize * CAMERA_W + x)
        })
    })
}

/// Share of a region's camera pixels each owner holds, largest first.
fn region_shares(region: &Region, owner: &[Owner]) -> Vec<(Owner, f32)> {
    let mut count: BTreeMap<Owner, usize> = BTreeMap::new();
    let mut n = 0usize;
    for &c in &region.cells {
        for i in cell_pixels(c) {
            *count.entry(owner[i]).or_default() += 1;
            n += 1;
        }
    }
    let mut v: Vec<(Owner, f32)> = count.into_iter().map(|(o, k)| (o, k as f32 / n.max(1) as f32)).collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v
}

fn on_floor(s: PersonState) -> bool {
    matches!(s, PersonState::LyingOnFloor | PersonState::SittingOnFloor | PersonState::Kneeling)
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// One carer-beside-a-fallen-resident episode of a night, as perceived.
#[derive(Clone, Debug, Default, PartialEq)]
struct Episode {
    t0: f32,
    t1: f32,
    frames: usize,
    /// Frames the perceived state was on the floor.
    on_floor: usize,
    /// Frames off the floor, by perceived state.
    off: BTreeMap<String, usize>,
    /// Changes of the perceived state from the floor to off it.
    exits: usize,
    /// Frames whose Resident figure is nearer a true carer than the true resident.
    identity_on_carer: usize,
}

/// The truth of one recorded frame: each person's role, state and pelvis.
/// Only what the scan needs is read, so recordings of older contract
/// versions read too.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
struct Truth {
    t: f32,
    people: Vec<TruthPerson>,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct TruthPerson {
    role: Role,
    truth_state: PersonState,
    position: [f32; 2],
}

#[derive(serde::Deserialize)]
struct TruthFile {
    frames: Vec<Truth>,
}

/// What the room node reported in one frame: its state for the resident
/// and the people it reported (role, floor position).
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Read {
    t: f32,
    resident_state: PersonState,
    people: Vec<ReadPerson>,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
struct ReadPerson {
    role: Role,
    position: Option<[f32; 2]>,
}

#[derive(serde::Deserialize)]
struct ReadFile {
    frames: Vec<Read>,
}

fn read_slim<T: serde::de::DeserializeOwned>(path: &str) -> T {
    let bytes = fixtures::read_json_bytes(Path::new(path)).unwrap_or_else(|e| fail(e.to_string()));
    serde_json::from_slice(&bytes).unwrap_or_else(|e| fail(format!("{path}: {e}")))
}

/// The truth recorded at a perception frame's time `t` (the nearest frame,
/// if within 0.06 s, under half a camera frame), searching on from `j`: both
/// files are in time order, so one pass serves a whole perception file.
fn truth_at<'a>(truth: &'a [Truth], t: f32, j: &mut usize) -> Option<&'a Truth> {
    while *j + 1 < truth.len() && (truth[*j + 1].t - t).abs() <= (truth[*j].t - t).abs() {
        *j += 1;
    }
    truth.get(*j).filter(|f| (f.t - t).abs() < 0.06)
}

/// The episodes of one night: perception frames whose truth (the recorded
/// frame at the same time) has the resident on the floor with a carer
/// within NEAR_M.
fn episodes(truth: &[Truth], perc: &[Read]) -> Vec<Episode> {
    let mut out: Vec<Episode> = Vec::new();
    let mut prev_on_floor: Option<bool> = None;
    let mut j = 0usize;
    for pf in perc {
        let Some(f) = truth_at(truth, pf.t, &mut j) else { continue };
        let resident = f.people.iter().find(|p| p.role == Role::Resident);
        let carers: Vec<[f32; 2]> = f.people.iter().filter(|p| p.role == Role::Staff).map(|p| p.position).collect();
        let fallen_with_carer =
            resident.is_some_and(|r| on_floor(r.truth_state) && carers.iter().any(|c| dist(*c, r.position) <= NEAR_M));
        if !fallen_with_carer {
            prev_on_floor = None;
            continue;
        }
        let r = resident.unwrap().position;
        if out.last().is_none_or(|e| pf.t - e.t1 > EPISODE_GAP_S) {
            out.push(Episode { t0: pf.t, t1: pf.t, ..Default::default() });
            prev_on_floor = None;
        }
        let e = out.last_mut().unwrap();
        e.t1 = pf.t;
        e.frames += 1;
        let floor_now = on_floor(pf.resident_state);
        if floor_now {
            e.on_floor += 1;
        } else {
            *e.off.entry(format!("{:?}", pf.resident_state)).or_default() += 1;
            if prev_on_floor == Some(true) {
                e.exits += 1;
            }
        }
        prev_on_floor = Some(floor_now);
        let wrong = pf.people.iter().filter(|p| p.role == Role::Resident).filter_map(|p| p.position).any(|q| {
            let to_carer = carers.iter().map(|c| dist(*c, q)).fold(f32::INFINITY, f32::min);
            to_carer < dist(r, q)
        });
        if wrong {
            e.identity_on_carer += 1;
        }
    }
    out
}

fn posture_code(i: usize) -> &'static str {
    ["LB", "SB", "BE", "St", "Wa", "SC", "LF", "SF"][i]
}

fn owner_name(o: Owner, f: &WorldFrame) -> String {
    match o {
        Owner::Person(k) => f.people[k].id.clone(),
        Owner::Robot => "robot".into(),
        Owner::Walker => "walker".into(),
        Owner::Other => "other".into(),
    }
}

fn person_line(p: &PerceivedPerson, dec: &decode::Decoded, out: &vigil_perception::model::Outputs, owner: &[Owner], f: &WorldFrame) -> String {
    let region = dec.people.iter().find(|d| d.region.bbox_px == p.bbox_px && d.region.area_px() == p.area_px).map(|d| &d.region);
    let scores = region.map_or(String::new(), |r| {
        let s = decode::posture_shares(out, r);
        let mut idx: Vec<usize> = (0..s.len()).collect();
        idx.sort_by(|a, b| s[*b].total_cmp(&s[*a]));
        idx.iter().take(3).map(|&i| format!("{} {:.2}", posture_code(i), s[i])).collect::<Vec<_>>().join(" ")
    });
    let shares = region.map_or(String::new(), |r| {
        region_shares(r, owner)
            .iter()
            .filter(|(_, s)| *s >= 0.05)
            .map(|(o, s)| format!("{} {:.0}%", owner_name(*o, f), s * 100.0))
            .collect::<Vec<_>>()
            .join(", ")
    });
    let pos = p.position.map_or("-".into(), |q| format!("({:.2},{:.2})", q[0], q[1]));
    format!(
        "#{} {:?} {:?} [{scores}] box {:.0},{:.0}-{:.0},{:.0} at {pos}{} = {shares}",
        p.track_id,
        p.role,
        p.posture,
        p.bbox_px[0],
        p.bbox_px[1],
        p.bbox_px[2],
        p.bbox_px[3],
        if p.with_aid { " aid" } else { "" }
    )
}

/// Same perception, ignoring track ids and timing: the state, and each
/// person's role, posture and box.
fn same_frame(a: &PerceptionFrame, b: &PerceptionFrame) -> bool {
    let key = |f: &PerceptionFrame| {
        let mut v: Vec<(String, [i32; 4])> = f
            .people
            .iter()
            .map(|p| (format!("{:?} {:?}", p.role, p.posture), p.bbox_px.map(|x| x.round() as i32)))
            .collect();
        v.sort_by(|x, y| x.1.cmp(&y.1).then(x.0.cmp(&y.0)));
        v
    };
    a.resident_state == b.resident_state && key(a) == key(b)
}

fn fail(e: String) -> ! {
    eprintln!("vigil_perception_trace: {e}");
    std::process::exit(1)
}

fn read_perception(path: &Path) -> PerceptionRecording {
    let bytes = fixtures::read_json_bytes(path).unwrap_or_else(|e| fail(e.to_string()));
    serde_json::from_slice(&bytes).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())))
}

/// A run of frames whose perceived state is on the floor while the truth
/// is not, or the other way round.
#[derive(Clone, Debug, PartialEq)]
struct FloorError {
    t0: f32,
    t1: f32,
    frames: usize,
    truly_on_floor: bool,
    /// The perceived state at the run's start.
    perceived: PersonState,
}

/// Every frame of `perc` whose perceived on-the-floor differs from the
/// truth's (the resident in the recorded frame at the same time), as runs.
fn floor_errors(truth: &[Truth], perc: &[Read]) -> Vec<FloorError> {
    let mut out: Vec<FloorError> = Vec::new();
    let mut j = 0usize;
    let mut prev_t = f32::NEG_INFINITY;
    for pf in perc {
        let Some(f) = truth_at(truth, pf.t, &mut j) else { continue };
        let truly = f.people.iter().find(|p| p.role == Role::Resident).is_some_and(|r| on_floor(r.truth_state));
        if truly == on_floor(pf.resident_state) {
            prev_t = f32::NEG_INFINITY;
            continue;
        }
        match out.last_mut() {
            Some(e) if e.truly_on_floor == truly && pf.t - prev_t <= EPISODE_GAP_S => {
                e.t1 = pf.t;
                e.frames += 1;
            }
            _ => out.push(FloorError { t0: pf.t, t1: pf.t, frames: 1, truly_on_floor: truly, perceived: pf.resident_state }),
        }
        prev_t = pf.t;
    }
    out
}

fn scan(pairs: &[String]) {
    if pairs.is_empty() || pairs.len() % 2 != 0 {
        fail("--scan REC PERC [REC PERC ...]: pairs of a recording and a perception file of it".into());
    }
    let mut total = Episode::default();
    let mut n_episodes = 0usize;
    for pair in pairs.chunks(2) {
        let truth: TruthFile = read_slim(&pair[0]);
        let perc: ReadFile = read_slim(&pair[1]);
        let eps = episodes(&truth.frames, &perc.frames);
        println!("{} ({} perception frames, {}): {} episode(s)", pair[0], perc.frames.len(), pair[1], eps.len());
        for e in &eps {
            println!(
                "  {:.1}-{:.1} s: {} frames, on the floor {} ({:.0}%), off {:?}, {} change(s) off the floor, resident identity on a carer in {} frame(s)",
                e.t0,
                e.t1,
                e.frames,
                e.on_floor,
                100.0 * e.on_floor as f32 / e.frames.max(1) as f32,
                e.off,
                e.exits,
                e.identity_on_carer
            );
            total.frames += e.frames;
            total.on_floor += e.on_floor;
            total.exits += e.exits;
            total.identity_on_carer += e.identity_on_carer;
            for (k, v) in &e.off {
                *total.off.entry(k.clone()).or_default() += v;
            }
        }
        n_episodes += eps.len();
        let errs = floor_errors(&truth.frames, &perc.frames);
        let runs: Vec<String> = errs
            .iter()
            .map(|e| {
                let what = if e.truly_on_floor { "on the floor, read" } else { "not on the floor, read" };
                format!("{:.1}-{:.1} s {what} {:?} ({} frames)", e.t0, e.t1, e.perceived, e.frames)
            })
            .collect();
        println!(
            "  floor state wrong in {} of {} frames: {}",
            errs.iter().map(|e| e.frames).sum::<usize>(),
            perc.frames.len(),
            if runs.is_empty() { "none".into() } else { runs.join("; ") }
        );
    }
    println!(
        "total: {n_episodes} episode(s), {} frames, on the floor {} ({:.1}%), off {:?}, {} change(s) off the floor, resident identity on a carer in {} frame(s)",
        total.frames,
        total.on_floor,
        100.0 * total.on_floor as f32 / total.frames.max(1) as f32,
        total.off,
        total.exits,
        total.identity_on_carer
    );
}

// ---- The candidate floor rule, measured (not in the product) ----
//
// "Any tracked person LyingOnFloor, past the debounce, with no upright carer
// in view, raises a Fall alarm, whoever perception takes them for." Today
// only the room node's state for the resident raises a Fall. This measures
// what the candidate would add before anyone decides on it: its alarms when
// no one is truly down, and the true falls it would raise that today's rule
// did not.

/// One person the room node reported, as the candidate rule reads it.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrackRead {
    track_id: u32,
    role: Role,
    posture: PerceivedPosture,
    position: Option<[f32; 2]>,
}

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
struct TrackFrame {
    t: f32,
    people: Vec<TrackRead>,
}

#[derive(serde::Deserialize)]
struct TrackFile {
    frames: Vec<TrackFrame>,
}

/// One true person of a recorded frame, with who they are.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WhoTruth {
    id: String,
    role: Role,
    truth_state: PersonState,
    position: [f32; 2],
}

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
struct WhoFrame {
    t: f32,
    people: Vec<WhoTruth>,
}

/// An event the night recorded (today's alarms among them). The kind is
/// read as text so recordings with kinds this build lacks still read.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
struct NodeEvent {
    t: f32,
    kind: String,
}

#[derive(serde::Deserialize)]
struct WhoFile {
    frames: Vec<WhoFrame>,
    #[serde(default)]
    events: Vec<NodeEvent>,
}

/// Truly down: lying or sitting on the floor, or a resident kneeling (the
/// get-up from a fall). A carer kneeling beside someone is at work, not down.
fn truly_down(p: &WhoTruth) -> bool {
    matches!(p.truth_state, PersonState::LyingOnFloor | PersonState::SittingOnFloor)
        || (p.role == Role::Resident && p.truth_state == PersonState::Kneeling)
}

/// An upright carer in view, as the room node sees it: a Staff track
/// standing or walking. Every track that is not the resident's is Staff, so
/// a ghost track counts too: the rule can only use what perception reports.
fn upright_carer(p: &TrackRead) -> bool {
    p.role == Role::Staff && matches!(p.posture, PerceivedPosture::Standing | PerceivedPosture::Walking)
}

/// One time down of a track and the Fall alarm the candidate rule raises
/// for it, or holds back.
#[derive(Clone, Debug, PartialEq)]
struct Firing {
    track_id: u32,
    /// The track's role when the rule raises (held back: when it fell due).
    role: Role,
    /// The first frame of the debounced posture read as down.
    since: f32,
    /// When the rule raises: the posture confirmed, no upright carer in
    /// view. Held back: when the alarm fell due (the posture confirmed).
    t: f32,
    /// The last frame the track's confirmed posture was read as down (the
    /// last frame the track was seen, if it left view down).
    until: f32,
    position: Option<[f32; 2]>,
    /// Frames with the posture confirmed but an upright carer in view.
    held_back: usize,
    /// False: an upright carer was in view for the whole time down, so the
    /// rule never raised it.
    raised: bool,
}

/// One track as the care engine would debounce it (vigil-care
/// engine.rs observe_state: a new posture counts once it has held for
/// `debounce_s`, a different reading restarts it).
#[derive(Default)]
struct TrackState {
    confirmed: Option<PerceivedPosture>,
    candidate: Option<(PerceivedPosture, f32)>,
    /// The current time down's alarm is due, not yet raised (an upright
    /// carer in view so far).
    due: bool,
    /// Index into the firings of this track's current time down.
    firing: Option<usize>,
}

/// Which readings the candidate rule takes for a person down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Down {
    /// As the candidate is stated: LyingOnFloor.
    Lying,
    /// The care rules' floor states (vigil-care rules.rs): LyingOnFloor or
    /// SittingOnFloor; measured beside it, a fallen person often sits up.
    OnFloor,
}

impl Down {
    fn counts(self, p: PerceivedPosture) -> bool {
        match self {
            Down::Lying => p == PerceivedPosture::LyingOnFloor,
            Down::OnFloor => p.on_floor(),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Down::Lying => "LyingOnFloor (as stated)",
            Down::OnFloor => "Lying or SittingOnFloor (variant)",
        }
    }
}

/// Every Fall alarm the candidate rule would raise over a perception file,
/// and every one it held back for a whole time down (`raised` false).
fn floor_rule_firings(perc: &[TrackFrame], debounce_s: f32, down: Down) -> Vec<Firing> {
    let mut out: Vec<Firing> = Vec::new();
    let mut tracks: BTreeMap<u32, TrackState> = BTreeMap::new();
    for f in perc {
        let carer_in_view = f.people.iter().any(upright_carer);
        for p in &f.people {
            let s = tracks.entry(p.track_id).or_default();
            let mut newly = None;
            if Some(p.posture) == s.confirmed {
                s.candidate = None;
            } else {
                match s.candidate {
                    Some((c, since)) if c == p.posture => {
                        if f.t - since >= debounce_s {
                            newly = Some((s.confirmed, since));
                            s.confirmed = Some(p.posture);
                            s.candidate = None;
                        }
                    }
                    _ => s.candidate = Some((p.posture, f.t)),
                }
            }
            // A time down is a stretch of the confirmed posture read as down
            // (`down`); the alarm is due as it starts. As stated (lying only),
            // sitting up on the floor ends it and lying again starts another:
            // the count can only be high, never hide an alarm.
            if let Some((before, since)) = newly {
                let was_down = before.is_some_and(|b| down.counts(b));
                if down.counts(p.posture) && !was_down {
                    s.due = true;
                    s.firing = Some(out.len());
                    out.push(Firing {
                        track_id: p.track_id,
                        role: p.role,
                        since,
                        t: f.t,
                        until: f.t,
                        position: p.position,
                        held_back: 0,
                        raised: false,
                    });
                } else if !down.counts(p.posture) {
                    s.due = false;
                    s.firing = None;
                }
            }
            if let Some(i) = s.firing {
                out[i].until = f.t;
                if s.due {
                    if carer_in_view {
                        out[i].held_back += 1;
                    } else {
                        s.due = false;
                        let e = &mut out[i];
                        (e.raised, e.t, e.role, e.position) = (true, f.t, p.role, p.position);
                    }
                }
            }
        }
    }
    out
}

/// The recorded frames within `[t0, t1]` (both inclusive, 0.06 s slack at
/// either end: under half a camera frame).
fn truth_between(truth: &[WhoFrame], t0: f32, t1: f32) -> impl Iterator<Item = &WhoFrame> {
    let a = truth.partition_point(|f| f.t < t0 - 0.06);
    truth[a..].iter().take_while(move |f| f.t <= t1 + 0.06)
}

/// One stretch of a true person on the floor (merged over gaps of at most
/// `EPISODE_GAP_S`).
#[derive(Clone, Debug, PartialEq)]
struct TrueFall {
    id: String,
    role: Role,
    t0: f32,
    t1: f32,
}

fn true_falls(truth: &[WhoFrame]) -> Vec<TrueFall> {
    let mut open: BTreeMap<String, TrueFall> = BTreeMap::new();
    let mut out = Vec::new();
    for f in truth {
        for p in f.people.iter().filter(|p| truly_down(p)) {
            match open.get_mut(&p.id) {
                Some(e) if f.t - e.t1 <= EPISODE_GAP_S => e.t1 = f.t,
                _ => {
                    if let Some(e) = open.insert(p.id.clone(), TrueFall { id: p.id.clone(), role: p.role, t0: f.t, t1: f.t }) {
                        out.push(e);
                    }
                }
            }
        }
    }
    out.extend(open.into_values());
    out.sort_by(|a, b| a.t0.total_cmp(&b.t0));
    out
}

/// How a candidate alarm stands against the truth.
#[derive(Clone, Debug, PartialEq)]
struct Judged {
    firing: Firing,
    /// Someone was truly down at some recorded frame from `since` to `t`
    /// (held back: to `until`, the whole time down).
    someone_down: bool,
    /// Distance from the track to the nearest truly-down person at `t`, m.
    to_down_m: Option<f32>,
    /// Today's rule raised a Fall from `since` to `until`.
    today_too: bool,
    /// A true carer was standing or walking at `t`: whether the gate (an
    /// upright carer in view) rested on a real person or only on a track.
    carer_truly_up: bool,
}

/// A true carer standing or walking.
fn truly_upright_carer(p: &WhoTruth) -> bool {
    p.role == Role::Staff && matches!(p.truth_state, PersonState::Standing | PersonState::Walking | PersonState::WalkingWithAid)
}

/// One true fall against both rules.
#[derive(Clone, Debug, PartialEq)]
struct FallVerdict {
    fall: TrueFall,
    /// Today's first Fall alarm during it.
    today: Option<f32>,
    /// The candidate's first alarm during it (any track), with the track and role.
    candidate: Option<(f32, u32, Role)>,
}

/// A run of one track's raw readings taken for down (consecutive frames, no
/// debounce) with no one truly down at any of its frames: how near the rule
/// came to a false alarm.
#[derive(Clone, Copy, Debug, PartialEq)]
struct QuietRun {
    track_id: u32,
    role: Role,
    t0: f32,
    t1: f32,
}

fn quiet_runs(truth: &WhoFile, perc: &[TrackFrame], down: Down) -> Vec<QuietRun> {
    // Per track: its run, the last frame index of it, and whether someone was truly down during it.
    let mut open: BTreeMap<u32, (QuietRun, usize, bool)> = BTreeMap::new();
    let mut out = Vec::new();
    let close = |r: (QuietRun, usize, bool), out: &mut Vec<QuietRun>| {
        if !r.2 {
            out.push(r.0);
        }
    };
    for (i, f) in perc.iter().enumerate() {
        let someone = truth_between(&truth.frames, f.t, f.t).any(|w| w.people.iter().any(truly_down));
        for p in f.people.iter().filter(|p| down.counts(p.posture)) {
            match open.get_mut(&p.track_id) {
                Some(r) if r.1 + 1 == i => {
                    r.0.t1 = f.t;
                    r.1 = i;
                    r.2 |= someone;
                }
                _ => {
                    let run = QuietRun { track_id: p.track_id, role: p.role, t0: f.t, t1: f.t };
                    if let Some(r) = open.insert(p.track_id, (run, i, someone)) {
                        close(r, &mut out);
                    }
                }
            }
        }
        let ended: Vec<u32> = open.iter().filter(|(_, r)| r.1 != i).map(|(k, _)| *k).collect();
        for k in ended {
            if let Some(r) = open.remove(&k) {
                close(r, &mut out);
            }
        }
    }
    for r in open.into_values() {
        close(r, &mut out);
    }
    out.sort_by(|a, b| a.t0.total_cmp(&b.t0));
    out
}

#[derive(Clone, Debug, PartialEq)]
struct FloorRuleReport {
    judged: Vec<Judged>,
    falls: Vec<FallVerdict>,
    /// Today's Fall alarms, and how many came with no one truly down.
    today: Vec<f32>,
    today_false: usize,
    quiet: Vec<QuietRun>,
}

fn floor_rule_report(truth: &WhoFile, perc: &[TrackFrame], debounce_s: f32, down: Down) -> FloorRuleReport {
    let today: Vec<f32> = truth.events.iter().filter(|e| e.kind == "Fall").map(|e| e.t).collect();
    let down_near = |t: f32| truth_between(&truth.frames, t, t).any(|f| f.people.iter().any(truly_down));
    let today_false = today.iter().filter(|&&t| !down_near(t)).count();
    let quiet = quiet_runs(truth, perc, down);
    let judged = floor_rule_firings(perc, debounce_s, down)
        .into_iter()
        .map(|firing| {
            let to = if firing.raised { firing.t } else { firing.until };
            let someone_down = truth_between(&truth.frames, firing.since, to).any(|f| f.people.iter().any(truly_down));
            let to_down_m = firing.position.and_then(|q| {
                truth_between(&truth.frames, firing.t, firing.t)
                    .flat_map(|f| f.people.iter().filter(|p| truly_down(p)).map(|p| dist(p.position, q)))
                    .min_by(f32::total_cmp)
            });
            let today_too = today.iter().any(|&t| t >= firing.since - 0.06 && t <= firing.until + 0.06);
            let carer_truly_up = truth_between(&truth.frames, firing.t, firing.t).any(|f| f.people.iter().any(truly_upright_carer));
            Judged { firing, someone_down, to_down_m, today_too, carer_truly_up }
        })
        .collect::<Vec<_>>();
    let falls = true_falls(&truth.frames)
        .into_iter()
        .map(|fall| {
            let within = |t: f32| t >= fall.t0 - 0.06 && t <= fall.t1 + 0.06;
            let today_t = today.iter().copied().filter(|&t| within(t)).min_by(f32::total_cmp);
            let candidate = judged
                .iter()
                .filter(|j| j.firing.raised && within(j.firing.t))
                .min_by(|a, b| a.firing.t.total_cmp(&b.firing.t))
                .map(|j| (j.firing.t, j.firing.track_id, j.firing.role));
            FallVerdict { fall, today: today_t, candidate }
        })
        .collect();
    FloorRuleReport { judged, falls, today, today_false, quiet }
}

fn floor_rule(pairs: &[String]) {
    if pairs.is_empty() || !pairs.len().is_multiple_of(2) {
        fail("--floor-rule REC PERC [REC PERC ...]: pairs of a recording and a perception file of it".into());
    }
    let debounce_s = vigil_care::CareConfig::part_e_registered().debounce_s;
    println!(
        "candidate floor rule: a track read down for the care debounce ({debounce_s} s), no Staff track standing or walking in view, raises a Fall; two readings of down: {}, {}",
        Down::Lying.name(),
        Down::OnFloor.name()
    );
    let mut sum = [FloorRuleSum::default(); 2];
    for pair in pairs.chunks(2) {
        let truth: WhoFile = read_slim(&pair[0]);
        let perc: TrackFile = read_slim(&pair[1]);
        println!("{} ({} perception frames)", pair[0], perc.frames.len());
        for (k, down) in [Down::Lying, Down::OnFloor].into_iter().enumerate() {
            let r = floor_rule_report(&truth, &perc.frames, debounce_s, down);
            if k == 0 {
                println!(
                    "  today's Fall alarms: {} ({} with no one truly down) at {:?}",
                    r.today.len(),
                    r.today_false,
                    r.today.iter().map(|t| (t * 10.0).round() / 10.0).collect::<Vec<_>>()
                );
            }
            let row = print_floor_rule(down, &r);
            sum[k].add(&row);
        }
    }
    for (down, s) in [Down::Lying, Down::OnFloor].into_iter().zip(&sum) {
        println!("total, {}: {}", down.name(), s.line());
    }
}

/// One recording's (or a whole set's) counts for one reading of down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct FloorRuleSum {
    true_falls: usize,
    today_missed: usize,
    /// Of those today missed, the ones the candidate raises.
    gained: usize,
    /// Candidate alarms with no one truly down, Staff-labelled tracks.
    staff_false: usize,
    /// Candidate alarms with no one truly down, Resident-labelled tracks,
    /// where today's rule raised no Fall either.
    resident_false_new: usize,
    today: usize,
    today_false: usize,
    /// Raw runs read down with no one truly down, and the longest, s.
    quiet: usize,
    quiet_longest_s: f32,
    /// Times down past the debounce with no one truly down that the gate
    /// held back the whole time (false alarms but for an upright carer in
    /// view), and of those, the ones with no true carer upright: the gate
    /// rested only on a perception track.
    held_quiet: usize,
    held_quiet_no_true_carer: usize,
}

impl FloorRuleSum {
    fn add(&mut self, o: &FloorRuleSum) {
        self.true_falls += o.true_falls;
        self.today_missed += o.today_missed;
        self.gained += o.gained;
        self.staff_false += o.staff_false;
        self.resident_false_new += o.resident_false_new;
        self.today += o.today;
        self.today_false += o.today_false;
        self.quiet += o.quiet;
        self.quiet_longest_s = self.quiet_longest_s.max(o.quiet_longest_s);
        self.held_quiet += o.held_quiet;
        self.held_quiet_no_true_carer += o.held_quiet_no_true_carer;
    }

    fn line(&self) -> String {
        format!(
            "true falls {} | today missed {} | candidate raises of those {} | added false alarms: Staff-labelled {}, Resident-labelled new {} | today's Fall alarms {} ({} false) | read down with no one down: {} run(s), longest {:.1} s | held back by the gate with no one down: {} ({} with no true carer upright)",
            self.true_falls,
            self.today_missed,
            self.gained,
            self.staff_false,
            self.resident_false_new,
            self.today,
            self.today_false,
            self.quiet,
            self.quiet_longest_s,
            self.held_quiet,
            self.held_quiet_no_true_carer
        )
    }
}

fn floor_rule_sum(r: &FloorRuleReport) -> FloorRuleSum {
    let staff = |j: &&Judged| j.firing.role != Role::Resident;
    FloorRuleSum {
        true_falls: r.falls.len(),
        today_missed: r.falls.iter().filter(|v| v.today.is_none()).count(),
        gained: r.falls.iter().filter(|v| v.today.is_none() && v.candidate.is_some()).count(),
        staff_false: r.judged.iter().filter(|j| j.firing.raised).filter(staff).filter(|j| !j.someone_down).count(),
        resident_false_new: r.judged.iter().filter(|j| j.firing.raised && !staff(j) && !j.someone_down && !j.today_too).count(),
        held_quiet: r.judged.iter().filter(|j| !j.firing.raised && !j.someone_down).count(),
        held_quiet_no_true_carer: r.judged.iter().filter(|j| !j.firing.raised && !j.someone_down && !j.carer_truly_up).count(),
        today: r.today.len(),
        today_false: r.today_false,
        quiet: r.quiet.len(),
        quiet_longest_s: r.quiet.iter().map(|q| q.t1 - q.t0).fold(0.0, f32::max),
    }
}

fn print_floor_rule(down: Down, r: &FloorRuleReport) -> FloorRuleSum {
    println!("  {}:", down.name());
    for v in &r.falls {
        let today = v.today.map_or("today's rule: none".into(), |t| format!("today's rule at {t:.1} s"));
        let cand = v.candidate.map_or("candidate: none".into(), |(t, id, role)| {
            format!("candidate at {t:.1} s ({:.1} s in), track {id} ({role:?})", t - v.fall.t0)
        });
        println!("    true fall: {} ({:?}) down {:.1}-{:.1} s; {today}; {cand}", v.fall.id, v.fall.role, v.fall.t0, v.fall.t1);
    }
    for j in &r.judged {
        let f = &j.firing;
        let truth = if j.someone_down {
            format!("someone truly down (nearest {})", j.to_down_m.map_or("-".into(), |d| format!("{d:.2} m")))
        } else {
            "no one truly down: FALSE".into()
        };
        let what = if f.raised { "candidate alarm at" } else { "HELD BACK for the whole time down (due at" };
        let close = if f.raised { "" } else { ")" };
        let carer = if j.carer_truly_up { "a true carer upright" } else { "no true carer upright" };
        println!(
            "    {what} {:.1} s{close}: track {} ({:?}) down since {:.1} s, down to {:.1} s, held back {} frame(s) by a carer in view ({carer}), at {:?}; {truth}; today's rule {}",
            f.t,
            f.track_id,
            f.role,
            f.since,
            f.until,
            f.held_back,
            f.position.map(|p| [(p[0] * 100.0).round() / 100.0, (p[1] * 100.0).round() / 100.0]),
            if j.today_too { "raised a Fall too" } else { "raised none" }
        );
    }
    for q in &r.quiet {
        println!("    read down, no one truly down: track {} ({:?}) {:.1}-{:.1} s ({:.1} s)", q.track_id, q.role, q.t0, q.t1, q.t1 - q.t0);
    }
    let s = floor_rule_sum(r);
    println!("    SUMMARY {}", s.line());
    s
}

/// The perceiver as it was before the floor-exit rule (StateConfig::floor_exit).
fn before_config() -> PerceptionConfig {
    let mut c = PerceptionConfig::default();
    c.state.floor_exit = false;
    c
}

/// The trace's perceivers, by name: "before" and "after", and with
/// `floor_guard` (`--floor-guard`) "g0" and "g1", "after" with G at G0 and
/// at G1 and nothing else changed.
fn trace_configs(floor_guard: bool) -> Vec<(&'static str, PerceptionConfig)> {
    let after = PerceptionConfig::default();
    let g = |floor_guard: FloorGuard| PerceptionConfig { identity: IdentityConfig { floor_guard, ..after.identity }, ..after };
    let mut configs = vec![("before", before_config()), ("after", after)];
    if floor_guard {
        configs.extend([("g0", g(FloorGuard::G0)), ("g1", g(FloorGuard::G1))]);
    }
    configs
}

fn trace(args: &[String]) {
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let secs = |flag: &str, d: f32| value(flag).map_or(d, |v| v.parse::<f32>().unwrap_or_else(|_| fail(format!("{flag}: seconds"))));
    let recording = PathBuf::from(value("--recording").unwrap_or_else(|| fail("--recording is required (see the header)".into())));
    let (start, from, to) = (secs("--start", 0.0), secs("--from", 0.0), secs("--to", f32::INFINITY));
    let quiet = args.iter().any(|a| a == "--quiet");
    // Per-frame detail (and the per-person renders it needs) up to here; state changes to `--to`.
    let detail_to = secs("--detail-to", f32::INFINITY);
    let mut cfg = WingConfig::default();
    if let Some(s) = value("--wing-seed") {
        cfg.seed = s.parse().unwrap_or_else(|_| fail("--wing-seed: an integer".into()));
    }
    let model = value("--model").map(PathBuf::from).unwrap_or_else(|| cfg.perception_model.clone());
    let rec = fixtures::read_recording(&recording).unwrap_or_else(|e| fail(e.to_string()));
    let apt = rec.meta.apartment.as_ref().unwrap_or_else(|| fail("not a wing apartment recording: no meta.apartment".into()));
    let seed = cfg.apartment_seed(apt.number as usize - 1) + 3;
    let camera = CeilingCamera::new(&rec.layout, &rec.robot, &rec.sensors, seed, Variation::default()).unwrap_or_else(|e| fail(e));
    let places = vigil_world::apartment::build().places;
    let room = RoomContext::from_layout(&rec.layout, places.standing_at_bed, places.mattress_m);
    let net = vigil_perception::Model::load(&model).unwrap_or_else(|e| fail(e));
    let info = ModelInfo::for_model(&model).unwrap_or_else(|e| fail(e));
    let configs = trace_configs(args.iter().any(|a| a == "--floor-guard"));
    let mut nodes: Vec<Perceiver> = configs
        .iter()
        .map(|(_, c)| {
            let mut p = in_the_recordings_frame(Perceiver::with_config(net.clone(), info.clone(), camera.calibration(), room.clone(), *c));
            p.set_exits(vigil_perception::room_exits(&rec.layout, places.standing_at_bed));
            p
        })
        .collect();
    let night = value("--night").map(|p| read_perception(Path::new(&p)));
    let every = (cfg.camera_dt / cfg.apt_frame_dt).round().max(1.0) as usize;
    let mut frames: Vec<Vec<PerceptionFrame>> = vec![Vec::new(); nodes.len()];
    let (mut compared, mut reproduced) = (0usize, 0usize);
    let t0 = std::time::Instant::now();
    for (index, f) in rec.frames.iter().step_by(every).enumerate() {
        if f.t + 1e-3 < start || f.t > to {
            continue;
        }
        let cap = camera.capture(f, index as u32);
        let out = nodes[0].model().run(&cap.pixels).unwrap_or_else(|e| fail(format!("t = {:.1} s: {e}", f.t)));
        let pfs: Vec<PerceptionFrame> = nodes.iter_mut().map(|n| n.perceive_outputs(f.t, &out)).collect();
        if f.t + 1e-3 >= from {
            if let Some(n) = night.as_ref().and_then(|n| n.frames.iter().find(|g| (g.t - f.t).abs() < 1e-3)) {
                compared += 1;
                if same_frame(&pfs[0], n) {
                    reproduced += 1;
                } else if !quiet {
                    println!("  (not reproduced at {:.1} s: the night read {:?} with {} people)", f.t, n.resident_state, n.people.len());
                }
            }
            if !quiet && f.t <= detail_to + 1e-3 {
                let alone: Vec<Image> = (0..f.people.len())
                    .map(|k| {
                        let mut g = f.clone();
                        g.people = vec![f.people[k].clone()];
                        camera.capture(&g, index as u32).image
                    })
                    .collect();
                let owner = owners(&cap.image, &alone);
                let dec = decode::decode_with(&out, &nodes[0].config().decode);
                let truth: Vec<String> = f
                    .people
                    .iter()
                    .enumerate()
                    .map(|(k, p)| {
                        let seen = owner.iter().filter(|o| **o == Owner::Person(k)).count();
                        let whole = alone[k].px.iter().filter(|q| q.class == Class::Person as u8).count();
                        format!("{} {:?} ({:.2},{:.2}) {seen}/{whole} px", p.id, p.truth_state, p.position[0], p.position[1])
                    })
                    .collect();
                println!("t {:.1} | truth: {}", f.t, truth.join("; "));
                for (((name, c), pf), node) in configs.iter().zip(&pfs).zip(&nodes) {
                    if c.identity.floor_guard.on() {
                        let a = node.floor_guard_acts();
                        let acts: Vec<&str> = [(a.refused, "refused"), (a.held, "held"), (a.proxy, "proxy")].iter().filter(|x| x.0).map(|x| x.1).collect();
                        let acts = if acts.is_empty() { "none".to_string() } else { acts.join("+") };
                        println!("  {name}: {:?} (rule {:?}, G {acts})", pf.resident_state, node.identity_rule());
                    } else {
                        println!("  {name}: {:?}", pf.resident_state);
                    }
                    for p in &pf.people {
                        println!("    {}", person_line(p, &dec, &out, &owner, f));
                    }
                }
            }
        }
        for (k, pf) in pfs.into_iter().enumerate() {
            frames[k].push(pf);
        }
        if frames[0].len() % 50 == 0 {
            eprintln!("t {:.1} s: {} frames in {:.0} s", f.t, frames[0].len(), t0.elapsed().as_secs_f64());
        }
    }
    let n = frames[0].len();
    for ((name, _), fr) in configs.iter().zip(&frames) {
        let changes: Vec<String> = fr
            .windows(2)
            .filter(|w| w[0].resident_state != w[1].resident_state && w[1].t + 1e-3 >= from)
            .map(|w| format!("{:.1} {:?}", w[1].t, w[1].resident_state))
            .collect();
        println!("{name}: state changes from {from:.1} s: {}", if changes.is_empty() { "none".into() } else { changes.join(", ") });
    }
    if night.is_some() {
        println!("reproduction: \"before\" matches the night's perception in {reproduced}/{compared} frames from {from:.1} s (state, roles, postures, boxes)");
    }
    for ((name, _), fr) in configs.iter().zip(frames) {
        if let Some(path) = value(&format!("--out-{name}")) {
            let perc = PerceptionRecording { recording: rec.meta.id.clone(), spec: nodes[0].spec(), frames: fr };
            std::fs::write(&path, serde_json::to_vec(&perc).unwrap_or_else(|e| fail(e.to_string()))).unwrap_or_else(|e| fail(format!("{path}: {e}")));
            println!("wrote {path}");
        }
    }
    println!("{}: {n} camera frames {start:.1}-{to:.1} s, camera seed {seed}, in {:.1} s", recording.display(), t0.elapsed().as_secs_f64());
}

/// The robot-wait check's conditions: the night's resident alone in bed, and the room empty.
const WAIT_CONDITIONS: [&str; 2] = ["in-bed", "empty"];
/// Its perceiver outputs: the decode's person regions, and the perceiver's people.
const WAIT_LEVELS: [&str; 2] = ["raw", "tracks"];
/// Exposures of each scene's one render, the night's camera noise [D: 10 s
/// at the camera's 5 Hz, so a count is not one frame's noise and the
/// perceiver's tracks can form].
const WAIT_FRAMES: usize = 50;
/// Robot headings per place, evenly from 0 [D: every 45°; the Waiting phase
/// stops where the robot arrives and sets no heading (vigil-robot mission.rs
/// `go_wait`, `waiting`)].
const WAIT_HEADINGS: usize = 8;
/// What the check measures and what it does not, written with its results.
const WAIT_SCOPE: &str = "the robot static, settled at the Waiting phase's body targets (no approach: a track born while it drives in is not measured); headings sampled evenly (--headings); the edge distance from the render's robot pixels (not the outline projection of fall_response_detail's image_margin); one perceiver configuration, named with its Debug string under \"config\"; a comparison informs only at a level where the control place counts a false person";

/// The dock-ghost certificate (RV.3, S-1): M1, the comparator's stand-in,
/// found in the certificate by its INT8's and sidecar's sha256s (Part W's
/// amendment2-rule-r2.md, 3; the leaf retrain registration's models table).
const M1_SHA256: &str = "e8cda22388b7288ede382bae5f04183c5dd62d419ce51d35f354e8db8caee9fc";
const M1_SIDECAR_SHA256: &str = "b95c5b18367cc1659449fb21eb8f4637caac3697d255c131968c38dda90b0c9d";
/// The certified control place and where it is: #79's night 79b waiting
/// place (Part W's Amendment 2, candidate (c)), apartment frame, m.
const CERTIFIED_PLACE: &str = "79b";
const CERTIFIED_AT: [f32; 2] = [3.47, 0.64];
/// The certificate's recordings: Part W's eight, phase C's apartment nights
/// of 2026-11-11 (code/target-percw/data-dock), by apartment and sha256 (RV.3).
const DOCK_RECORDINGS: [(u64, &str); 8] = [
    (1, "fee65d0fa581abc1135aeb6d5dbbce363822b552f5040d72a47a76a7b2403021"),
    (2, "c1e2734ddbfe6b7ff7219776555c3a05f997d9990bfd02a27ec61087ce27788c"),
    (3, "150591aa661d87a5b5ab35de00daeeff5f8f6d7a3441a63243f7cbc544e0bbc4"),
    (4, "d894a2fe1188cd05d40ac81880cd15aa29b33a16241ceff374e8cf5a15a663af"),
    (5, "1ddb47ca3bb31f23084fe1b1a6e3fcc8a5f0ecf3886a2dc9cd5433a341086b21"),
    (6, "08766c201b503e1d421af5530ba88626f7d78b6c7848fe7c11ceca64a32367ff"),
    (7, "2fa9b2b4b6c5491d9de82b17724b17ba59bfc97b3f60c5b49f7a582492dac682"),
    (8, "23d2b82745314abe60e70e71eed3dc3331cd46dad254c8dc4874272db264d1b8"),
];

/// One model's verdict (`wait_verdict`).
struct WaitVerdict {
    /// "breach", "uninformative" or "pass".
    status: &'static str,
    breaches: Vec<String>,
    /// The levels whose control counts none (every level without a control).
    uninformative: Vec<&'static str>,
}

/// One model's verdict from NEW's and OLD's counts per level and condition
/// (`[level][condition]`, `WAIT_LEVELS` × `WAIT_CONDITIONS`) and the control
/// place's per level, both conditions together (None: no control). A breach
/// where NEW exceeds OLD at a level, in a condition or in total; else
/// uninformative where any level's control counts 0; else a pass.
fn wait_verdict(new: [[u64; 2]; 2], old: [[u64; 2]; 2], control: Option<[u64; 2]>) -> WaitVerdict {
    let mut breaches = Vec::new();
    for (li, lname) in WAIT_LEVELS.iter().enumerate() {
        for (ci, cname) in WAIT_CONDITIONS.iter().enumerate() {
            let (n, o) = (new[li][ci], old[li][ci]);
            if n > o {
                breaches.push(format!("{lname} {cname}: {n} > {o}"));
            }
        }
        let (tn, to) = (new[li].iter().sum::<u64>(), old[li].iter().sum::<u64>());
        if tn > to {
            breaches.push(format!("{lname} in total: {tn} > {to}"));
        }
    }
    let uninformative: Vec<&'static str> =
        WAIT_LEVELS.iter().enumerate().filter(|&(li, _)| control.map_or(true, |k| k[li] == 0)).map(|(_, &l)| l).collect();
    let status = if !breaches.is_empty() {
        "breach"
    } else if !uninformative.is_empty() {
        "uninformative"
    } else {
        "pass"
    };
    WaitVerdict { status, breaches, uninformative }
}

/// `--model-compare`'s verdict at each place: NEW's counts against OLD's on
/// the same scenes (`wait_verdict`, `count(place, model, condition, level)`),
/// the control OLD's counts at the control place, both conditions together,
/// or `certified`'s in their place (RV.3, S-1). The control counts used,
/// and each place's verdict.
fn model_verdicts(count: &dyn Fn(usize, usize, usize, usize) -> u64, places: usize, (mn, mo): (usize, usize), control: Option<usize>, certified: Option<[u64; 2]>) -> (Option<[u64; 2]>, Vec<WaitVerdict>) {
    let control_counts = certified.or_else(|| control.map(|c| [0, 1].map(|li| count(c, mo, 0, li) + count(c, mo, 1, li))));
    let counts = |p: usize, m: usize| [0, 1].map(|li| [0, 1].map(|ci| count(p, m, ci, li)));
    (control_counts, (0..places).map(|p| wait_verdict(counts(p, mn), counts(p, mo), control_counts)).collect())
}

/// The run's exit code beyond 0: 3 when a comparison was asked for and a
/// verdict does not pass. Errors exit 1 (`fail`), before any verdict.
fn wait_exit(compared: bool, all_pass: bool) -> Option<i32> {
    (compared && !all_pass).then_some(3)
}

/// The control's counts at the certified place, from the certificate's
/// bytes (RV.3, S-1). Refused unless the bytes hash to `sha256`, the file is
/// a `--robot-wait` output, M1 is in it once by its model's and sidecar's
/// sha256s (whatever its label), its 79b place is at `CERTIFIED_AT`, its
/// recordings are `DOCK_RECORDINGS`, and its configuration is `config`
/// (the Debug string it records; a file that records none is Part W's
/// Amendment 2 diagnosis, whose "P0" is the cell, RV.3). Returns M1's
/// counts there at raw and at tracks, each over both conditions. A level
/// at 0 is returned as it is: the verdict is then uninformative, a fail.
fn certified_counts(bytes: &[u8], sha256: &str, config: &PerceptionConfig) -> Result<[u64; 2], String> {
    use serde_json::Value;
    let got = vigil_perception_lab::cloud_file::sha256_hex(bytes);
    if got != sha256 {
        return Err(format!("the certificate's sha256 is {got}, not {sha256}"));
    }
    let doc: Value = serde_json::from_slice(bytes).map_err(|e| format!("the certificate: {e}"))?;
    if doc["tool"] != "vigil_perception_trace --robot-wait" {
        return Err("the certificate is not a --robot-wait output".into());
    }
    let list = |k: &str| doc[k].as_array().ok_or(format!("the certificate has no {k}"));
    let m1: Vec<&Value> = list("models")?.iter().filter(|m| m["sha256"] == M1_SHA256 && m["sidecar_sha256"] == M1_SIDECAR_SHA256).collect();
    let [m1] = m1[..] else {
        return Err(format!("the certificate holds {} models at M1's sha256s {M1_SHA256} and {M1_SIDECAR_SHA256}, not one", m1.len()));
    };
    let m1 = m1["name"].as_str().ok_or("the certificate's M1 has no name")?;
    let xy = |v: &Value| v.as_array().and_then(|p| match &p[..] { [x, y] => Some([x.as_f64()? as f32, y.as_f64()? as f32]), _ => None });
    let at: Vec<Option<[f32; 2]>> = list("places")?.iter().filter(|p| p["name"] == CERTIFIED_PLACE).map(|p| xy(&p["at"])).collect();
    if at != [Some(CERTIFIED_AT)] {
        return Err(format!("the certificate's {CERTIFIED_PLACE} is {at:?}, not one place at {},{}", CERTIFIED_AT[0], CERTIFIED_AT[1]));
    }
    let mut recs: Vec<(u64, String)> = list("recordings")?.iter().map(|r| Some((r["apartment"].as_u64()?, r["sha256"].as_str()?.to_string()))).collect::<Option<_>>().ok_or("a certificate recording without its apartment or sha256")?;
    recs.sort();
    if recs != DOCK_RECORDINGS.map(|(n, s)| (n, s.to_string())) {
        return Err(format!("the certificate's recordings {recs:?} are not Part W's eight (RV.3)"));
    }
    let debug = format!("{config:?}");
    match doc.get("config") {
        Some(c) if c["debug"] != debug.as_str() => return Err(format!("the certificate's configuration {} is not this run's {debug}", c["debug"])),
        None if vigil_perception_lab::configs::by_name("cell").as_ref() != Some(config) => {
            return Err("the certificate records no configuration: it is Amendment 2's diagnosis, under the cell, and this run is not under the cell (RV.3)".into())
        }
        _ => {}
    }
    let (mut counts, mut seen) = ([0u64; 2], [[false; 2]; 2]);
    for t in list("totals")?.iter().filter(|t| t["place"] == CERTIFIED_PLACE && t["model"] == m1) {
        let li = WAIT_LEVELS.iter().position(|l| t["level"] == *l).ok_or(format!("a certificate total at level {}", t["level"]))?;
        let ci = WAIT_CONDITIONS.iter().position(|c| t["condition"] == *c).ok_or(format!("a certificate total in condition {}", t["condition"]))?;
        if std::mem::replace(&mut seen[li][ci], true) {
            return Err(format!("the certificate counts M1 at {CERTIFIED_PLACE} {} {} twice", WAIT_CONDITIONS[ci], WAIT_LEVELS[li]));
        }
        counts[li] += t["count"].as_u64().ok_or("a certificate total without its count")?;
    }
    if seen != [[true; 2]; 2] {
        return Err(format!("the certificate lacks M1's counts at {CERTIFIED_PLACE} in a condition or at a level"));
    }
    Ok(counts)
}

/// A camera-image box [x0, y0, x1, y1], pixel edges: pixel (x, y) spans x..x+1.
type PxBox = [f32; 4];

/// The box around every pixel of `class` in a render; None: no such pixel.
fn class_box(image: &Image, class: Class) -> Option<PxBox> {
    let mut b: Option<PxBox> = None;
    for (i, p) in image.px.iter().enumerate() {
        if p.class != class as u8 {
            continue;
        }
        let (x, y) = ((i % image.width) as f32, (i / image.width) as f32);
        b = Some(match b {
            None => [x, y, x + 1.0, y + 1.0],
            Some(q) => [q[0].min(x), q[1].min(y), q[2].max(x + 1.0), q[3].max(y + 1.0)],
        });
    }
    b
}

fn box_area(b: PxBox) -> f32 {
    (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0)
}

/// The area two boxes share, px²: 0 where they only touch.
fn shared_area(a: PxBox, b: PxBox) -> f32 {
    box_area([a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])])
}

fn iou(a: PxBox, b: PxBox) -> f32 {
    let s = shared_area(a, b);
    let u = box_area(a) + box_area(b) - s;
    if u > 0.0 {
        s / u
    } else {
        0.0
    }
}

/// The gap between two boxes, px: 0 where they touch or overlap, else the
/// least distance between them.
fn box_gap(a: PxBox, b: PxBox) -> f32 {
    let dx = (a[0].max(b[0]) - a[2].min(b[2])).max(0.0);
    let dy = (a[1].max(b[1]) - a[3].min(b[3])).max(0.0);
    dx.hypot(dy)
}

fn inside(p: [f32; 2], b: PxBox) -> bool {
    p[0] >= b[0] && p[0] < b[2] && p[1] >= b[1] && p[1] < b[3]
}

/// The share of a box's pixels inside the image whose class is `class`.
fn class_share(image: &Image, class: Class, b: PxBox) -> f32 {
    let (x0, y0) = (b[0].max(0.0) as usize, b[1].max(0.0) as usize);
    let (x1, y1) = ((b[2].max(0.0) as usize).min(image.width), (b[3].max(0.0) as usize).min(image.height));
    let (mut n, mut k) = (0usize, 0usize);
    for y in y0..y1 {
        for x in x0..x1 {
            n += 1;
            if image.px[y * image.width + x].class == class as u8 {
                k += 1;
            }
        }
    }
    if n == 0 {
        0.0
    } else {
        k as f32 / n as f32
    }
}

/// How near a class's pixels come to the image's edge, px: the least, over
/// its pixels, of the whole pixels between it and the nearest border (0 on
/// the border). None: no such pixel.
fn edge_distance(image: &Image, class: Class) -> Option<usize> {
    image
        .px
        .iter()
        .enumerate()
        .filter(|(_, p)| p.class == class as u8)
        .map(|(i, _)| {
            let (x, y) = (i % image.width, i / image.width);
            x.min(y).min(image.width - 1 - x).min(image.height - 1 - y)
        })
        .min()
}

/// The raw rule: a decoded person region is not the resident's where its
/// centroid lies outside the resident's true pixel box; with no resident in
/// view (the empty room), every region is false.
fn raw_is_false(centroid_px: [f32; 2], resident_box: Option<PxBox>) -> bool {
    resident_box.map_or(true, |b| !inside(centroid_px, b))
}

/// The tracks rule, Part E's false people (`door_leaf::frame_pairs`): each
/// perceived person not paired, one to one within `SAME_PERSON_M` and the
/// nearest pair first, with a true person's floor position. A person
/// without a floor position pairs with no one.
fn tracks_false(truth: &[[f32; 2]], seen: &[Option<[f32; 2]>]) -> Vec<bool> {
    let pairs = vigil_perception_lab::door_leaf::frame_pairs(truth, seen);
    (0..seen.len()).map(|j| !pairs.iter().any(|&(_, s)| s == j)).collect()
}

/// Counted: a false person whose box shares area with the robot's true box.
fn on_robot(bbox: PxBox, robot: Option<PxBox>, is_false: bool) -> bool {
    is_false && robot.is_some_and(|r| shared_area(bbox, r) > 0.0)
}

/// A network cell's camera-pixel box (`Region`'s mapping: stride 4, the
/// padding rows removed).
fn cell_box(cell: usize) -> PxBox {
    let (x, y) = ((cell % GRID_W) as f32, (cell / GRID_W) as f32);
    let (s, pad) = (STRIDE as f32, PAD_TOP as f32);
    [x * s, y * s - pad, (x + 1.0) * s, (y + 1.0) * s - pad]
}

/// How far the cells under `r` are from reading as a person: over the
/// cells whose centre lies in `r`, the least of (the best other class's
/// segmentation logit − the person logit). Below 0, the person leads in
/// that cell. None: no cell centre in `r`.
fn person_logit_margin(out: &Outputs, r: PxBox) -> Option<f32> {
    let n = out.n_seg();
    (0..Outputs::cells())
        .filter(|&c| {
            let b = cell_box(c);
            inside([(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0], r)
        })
        .map(|c| {
            let (x, y) = (c % GRID_W, c / GRID_W);
            let person = Outputs::at(&out.seg, SEG_PERSON, x, y);
            let other = (0..n).filter(|&k| k != SEG_PERSON).map(|k| Outputs::at(&out.seg, k, x, y)).fold(f32::NEG_INFINITY, f32::max);
            other - person
        })
        .reduce(f32::min)
}

/// The largest 4-connected group of person-labelled cells (the decode's
/// argmax, `decode::labels`) with a cell sharing area with `r`, cells; 0:
/// none. From `decode::MIN_PERSON_CELLS` cells a group is a detection.
fn largest_person_group(labels: &[u8], r: PxBox) -> usize {
    decode::regions(labels, SEG_PERSON, 1)
        .iter()
        .filter(|g| g.cells.iter().any(|&c| shared_area(cell_box(c), r) > 0.0))
        .map(|g| g.cells.len())
        .max()
        .unwrap_or(0)
}

/// The robot as it waits at `at` facing `yaw`: still, its body settled at
/// the Waiting phase's targets (vigil-robot `BodyTargets::path_light`,
/// mission.rs `waiting`); the rest of `base` (battery, lidar) unchanged.
fn waiting_robot(base: &RobotState, at: [f32; 2], yaw: f32) -> RobotState {
    let body = vigil_robot::BodyTargets::path_light();
    RobotState {
        position: at,
        yaw_rad: yaw,
        linear_speed_m_s: 0.0,
        neck_m: body.neck_m,
        head_pitch_rad: body.head_pitch_rad,
        mode: RobotMode::Waiting,
        light: body.light,
        path: Vec::new(),
        towing: None,
        shutter_open: body.shutter_open,
        ..base.clone()
    }
}

fn least(a: Option<f32>, b: f32) -> Option<f32> {
    Some(a.map_or(b, |a| a.min(b)))
}

fn px_text(v: Option<f32>) -> String {
    v.map_or("none".into(), |v| format!("{v:.1} px"))
}

/// One (place, model, condition, level)'s count over the run.
struct WaitTally {
    count: u64,
    per_heading: Vec<u64>,
    per_apartment: BTreeMap<u32, u64>,
    /// (apartment, heading, track id) of every counted track: each scene's
    /// perceiver is its own, so these are the distinct tracks.
    tracks: BTreeSet<(u32, usize, u32)>,
    /// The least gap from the robot's box to a false person, px.
    gap_false: Option<f32>,
    /// The least gap to any person, the resident's included, px.
    gap_any: Option<f32>,
    max_iou: f32,
    max_robot_share: f32,
}

impl WaitTally {
    fn new(headings: usize) -> Self {
        WaitTally {
            count: 0,
            per_heading: vec![0; headings],
            per_apartment: BTreeMap::new(),
            tracks: BTreeSet::new(),
            gap_false: None,
            gap_any: None,
            max_iou: 0.0,
            max_robot_share: 0.0,
        }
    }

    /// One frame's people at one level ((box, false, track id)); how many are counted.
    fn add(&mut self, people: &[(PxBox, bool, Option<u32>)], robot: Option<PxBox>, apartment: u32, heading: usize, image: &Image) -> u64 {
        let mut n = 0;
        for &(b, is_false, track) in people {
            let Some(r) = robot else { continue };
            let g = box_gap(b, r);
            self.gap_any = least(self.gap_any, g);
            if is_false {
                self.gap_false = least(self.gap_false, g);
            }
            if on_robot(b, robot, is_false) {
                n += 1;
                self.per_heading[heading] += 1;
                *self.per_apartment.entry(apartment).or_default() += 1;
                if let Some(id) = track {
                    self.tracks.insert((apartment, heading, id));
                }
                self.max_iou = self.max_iou.max(iou(b, r));
                self.max_robot_share = self.max_robot_share.max(class_share(image, Class::Robot, b));
            }
        }
        self.count += n;
        n
    }
}

/// The robot's cells against a person reading, over a scene or the run.
#[derive(Clone, Default)]
struct WaitMargin {
    logit_margin: Option<f32>,
    group: usize,
}

impl WaitMargin {
    fn note(&mut self, margin: Option<f32>, group: usize) {
        if let Some(m) = margin {
            self.logit_margin = least(self.logit_margin, m);
        }
        self.group = self.group.max(group);
    }
}

/// A model the check runs, at the sha256s pinned for it.
struct WaitModel {
    name: String,
    path: PathBuf,
    net: vigil_perception::Model,
    info: ModelInfo,
    sha256: String,
    sidecar_sha256: String,
}

fn file_sha256(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(format!("{:x}", Sha256::digest(&bytes)))
}

/// Model `name` at `path`, refused unless the .onnx and its .json sidecar
/// (perception/export.py's, `ModelInfo::for_model`) have the pinned sha256s.
fn wait_model(name: &str, path: &Path, expect: Option<&(String, String)>) -> Result<WaitModel, String> {
    let Some((onnx, side)) = expect else {
        return Err(format!("--expect {name}=ONNX_SHA256,SIDECAR_SHA256 is required: a model runs only at the sha256s its records pin"));
    };
    let sha256 = file_sha256(path)?;
    let sidecar = path.with_extension("json");
    let sidecar_sha256 = file_sha256(&sidecar)?;
    if &sha256 != onnx {
        return Err(format!("{name}: {} has sha256 {sha256}, not the pinned {onnx}", path.display()));
    }
    if &sidecar_sha256 != side {
        return Err(format!("{name}: {} has sha256 {sidecar_sha256}, not the pinned {side}", sidecar.display()));
    }
    let net = vigil_perception::Model::load(path)?;
    let info = ModelInfo::for_model(path)?;
    if info.sha256 != sha256 {
        return Err(format!("{name}: {} changed while loading (sha256 {}, then {})", path.display(), sha256, info.sha256));
    }
    Ok(WaitModel { name: name.into(), path: path.into(), net, info, sha256, sidecar_sha256 })
}

/// Where a robot-wait place puts the robot (`--at NAME=...`).
#[derive(Clone, Copy, Debug, PartialEq)]
enum WaitAt {
    /// X,Y in the apartment's frame, waiting there (`waiting_robot`).
    Xy([f32; 2]),
    /// `docked`: the night's own robot as the scene frame has it, docked
    /// (N-54's geometry: the false person whose box met the docked robot's).
    /// One scene per recording and condition: a docked robot has its dock's
    /// heading, so `--headings` does not apply.
    Docked,
    /// `wait-point`: the mission's first waiting place in that recording's
    /// apartment (vigil-day `robot::wait_point`, the product's own), waiting there.
    WaitPoint,
}

impl WaitAt {
    fn parse(v: &str) -> Option<WaitAt> {
        match v {
            "docked" => Some(WaitAt::Docked),
            "wait-point" => Some(WaitAt::WaitPoint),
            _ => {
                let (x, y) = v.split_once(',')?;
                Some(WaitAt::Xy([x.trim().parse().ok()?, y.trim().parse().ok()?]))
            }
        }
    }

    fn json(&self) -> serde_json::Value {
        match self {
            WaitAt::Xy(p) => serde_json::json!(p),
            WaitAt::Docked => serde_json::json!("docked"),
            WaitAt::WaitPoint => serde_json::json!("wait-point"),
        }
    }
}

struct WaitArgs {
    models: Vec<(String, PathBuf)>,
    expect: BTreeMap<String, (String, String)>,
    places: Vec<(String, WaitAt)>,
    /// `--noise-seed-base S`: each apartment's camera noise seeded S + (number − 1)
    /// in place of the night's (`WingConfig::apartment_seed + 3`): a diagnosis on
    /// noise no scoring run draws (the M2 registration's Amendment 2).
    noise_seed_base: Option<u64>,
    /// `--model-compare NEW,OLD` (model names): at every place, NEW's counts
    /// against OLD's on the same scenes (`wait_verdict`, OLD in the old place's
    /// role), the control being OLD's counts at `--control`.
    model_compare: Option<(String, String)>,
    compare: Option<(String, String)>,
    control: Option<String>,
    frames: usize,
    headings: usize,
    out: Option<PathBuf>,
    recordings: Vec<PathBuf>,
    /// `--config NAME`: the room node's configuration and its name (RV.3's
    /// names); without it, `PerceptionConfig::default()` under its name.
    config: (String, PerceptionConfig),
    /// `--control-certified 79b=SHA --certificate FILE` (RV.3, S-1).
    certified: Option<Certified>,
}

/// The dock-ghost certificate: the control place, the certificate's sha256
/// as the amendment records it, and the file.
struct Certified {
    place: String,
    sha256: String,
    file: PathBuf,
}

/// The configuration a run without `--config` uses, under the name RV.3 gives it.
fn default_config() -> (String, PerceptionConfig) {
    (vigil_perception_lab::configs::default_name().unwrap_or("PerceptionConfig::default()").to_string(), PerceptionConfig::default())
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn take<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i).map(|s| s.as_str()).ok_or_else(|| format!("{flag}: a value is required"))
}

fn named<'a>(v: &'a str, flag: &str) -> Result<(&'a str, &'a str), String> {
    v.split_once('=').ok_or_else(|| format!("{flag} {v}: NAME=VALUE"))
}

fn wait_args(args: &[String]) -> Result<WaitArgs, String> {
    let mut a = WaitArgs {
        models: Vec::new(),
        expect: BTreeMap::new(),
        places: Vec::new(),
        noise_seed_base: None,
        model_compare: None,
        compare: None,
        control: None,
        frames: WAIT_FRAMES,
        headings: WAIT_HEADINGS,
        out: None,
        recordings: Vec::new(),
        config: default_config(),
        certified: None,
    };
    let (mut certified, mut certificate) = (None, None);
    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--robot-wait" => {}
            "--model" => {
                let (n, p) = named(take(args, &mut i, flag)?, flag)?;
                a.models.push((n.into(), PathBuf::from(p)));
            }
            "--expect" => {
                let (n, v) = named(take(args, &mut i, flag)?, flag)?;
                let (onnx, side) = v.split_once(',').ok_or_else(|| format!("--expect {n}=ONNX_SHA256,SIDECAR_SHA256"))?;
                a.expect.insert(n.into(), (onnx.into(), side.into()));
            }
            "--at" => {
                let (n, v) = named(take(args, &mut i, flag)?, flag)?;
                let at = WaitAt::parse(v).ok_or_else(|| format!("--at {n}={v}: X,Y in metres, docked or wait-point"))?;
                if a.places.iter().any(|(q, _)| q == n) {
                    return Err(format!("--at {n}: named twice"));
                }
                a.places.push((n.into(), at));
            }
            "--noise-seed-base" => a.noise_seed_base = Some(take(args, &mut i, flag)?.parse().map_err(|_| "--noise-seed-base: a seed".to_string())?),
            "--model-compare" => {
                let v = take(args, &mut i, flag)?;
                let (new, old) = v.split_once(',').ok_or_else(|| "--model-compare NEW,OLD (model names)".to_string())?;
                a.model_compare = Some((new.into(), old.into()));
            }
            "--compare" => {
                let v = take(args, &mut i, flag)?;
                let (new, old) = v.split_once(',').ok_or_else(|| "--compare NEW,OLD".to_string())?;
                a.compare = Some((new.into(), old.into()));
            }
            "--control" => a.control = Some(take(args, &mut i, flag)?.into()),
            "--frames" => a.frames = take(args, &mut i, flag)?.parse().map_err(|_| "--frames: a count".to_string())?,
            "--headings" => a.headings = take(args, &mut i, flag)?.parse().map_err(|_| "--headings: a count".to_string())?,
            "--out" => a.out = Some(PathBuf::from(take(args, &mut i, flag)?)),
            "--config" => {
                let n = take(args, &mut i, flag)?;
                a.config = (n.to_string(), vigil_perception_lab::configs::parse(n)?);
            }
            "--control-certified" => {
                let (n, sha) = named(take(args, &mut i, flag)?, flag)?;
                certified = Some((n.to_string(), sha.to_string()));
            }
            "--certificate" => certificate = Some(PathBuf::from(take(args, &mut i, flag)?)),
            f if f.starts_with("--") => return Err(format!("{f}: not a --robot-wait option (see the header)")),
            rec => a.recordings.push(PathBuf::from(rec)),
        }
        i += 1;
    }
    if a.models.is_empty() || a.places.is_empty() || a.recordings.is_empty() || a.frames == 0 || a.headings == 0 {
        return Err("--robot-wait needs at least one --model, one --at and one recording, and --frames and --headings above 0".into());
    }
    if let Some(out) = a.out.as_ref().filter(|o| o.exists()) {
        return Err(format!("--out {}: exists; the tool never writes over an earlier output, so it is never read as this run's", out.display()));
    }
    match (certified, certificate) {
        (None, None) => {}
        (Some((place, sha256)), Some(file)) => {
            if place != CERTIFIED_PLACE {
                return Err(format!("--control-certified {place}=…: only {CERTIFIED_PLACE} is certified (RV.3, S-1)"));
            }
            if !is_sha256(&sha256) {
                return Err(format!("--control-certified {place}={sha256}: the certificate's sha256, 64 lowercase hex digits"));
            }
            if a.model_compare.is_none() || a.compare.is_some() {
                return Err("--control-certified stands in for the comparator's counts: it needs --model-compare NEW,OLD, and no --compare".into());
            }
            if a.control.as_ref().is_some_and(|c| *c != place) {
                return Err(format!("--control {} and --control-certified {place}: one control", a.control.as_deref().unwrap_or_default()));
            }
            if !a.places.iter().any(|(q, at)| *q == place && *at == WaitAt::Xy(CERTIFIED_AT)) {
                return Err(format!("--control-certified {place}: the run's own --at {place}={},{} is the place certified", CERTIFIED_AT[0], CERTIFIED_AT[1]));
            }
            a.control = Some(place.clone());
            a.certified = Some(Certified { place, sha256, file });
        }
        _ => return Err("--control-certified 79b=SHA and --certificate FILE go together".into()),
    }
    let known = |n: &str| a.places.iter().any(|(q, _)| q == n);
    for n in a.compare.iter().flat_map(|(x, y)| [x, y]).chain(a.control.iter()) {
        if !known(n) {
            return Err(format!("{n}: not a place given by --at"));
        }
    }
    for n in a.model_compare.iter().flat_map(|(x, y)| [x, y]) {
        if !a.models.iter().any(|(m, _)| m == n) {
            return Err(format!("--model-compare {n}: not a model given by --model"));
        }
    }
    Ok(a)
}

/// `--robot-wait` (the header).
fn robot_wait(args: &[String]) {
    use serde_json::json;
    use vigil_optics::backend::{self, Backend};
    backend::set(Backend::Cpu);
    let a = wait_args(args).unwrap_or_else(|e| fail(e));
    // The configuration, and the certificate read and checked before anything is rendered.
    let (config_name, config_debug) = vigil_perception_lab::configs::record(&a.config.0, &a.config.1);
    println!("configuration {config_name}: {config_debug}");
    let certified = a.certified.as_ref().map(|c| {
        let bytes = std::fs::read(&c.file).unwrap_or_else(|e| fail(format!("{}: {e}", c.file.display())));
        let counts = certified_counts(&bytes, &c.sha256, &a.config.1).unwrap_or_else(|e| fail(format!("{}: {e}", c.file.display())));
        println!("control {} certified by M1's counts in {} (sha256 {}): raw {}, tracks {}", c.place, c.file.display(), c.sha256, counts[0], counts[1]);
        counts
    });
    let backend_name = backend::get().name();
    let env_backend = std::env::var("VIGIL_OPTICS_BACKEND").ok();
    println!("renderer backend: {backend_name} (VIGIL_OPTICS_BACKEND {env_backend:?}); rayon threads {}", rayon::current_num_threads());
    let models: Vec<WaitModel> = a.models.iter().map(|(n, p)| wait_model(n, p, a.expect.get(n)).unwrap_or_else(|e| fail(e))).collect();
    for m in &models {
        println!("model {}: {} sha256 {}; sidecar sha256 {}", m.name, m.path.display(), m.sha256, m.sidecar_sha256);
    }
    let place = |n: &str| a.places.iter().position(|(q, _)| q == n).expect("checked by wait_args");
    let compare = a.compare.as_ref().map(|(n, o)| (place(n), place(o)));
    let control = a.control.as_deref().map(place);
    let cfg = WingConfig::default();
    let every = (cfg.camera_dt / cfg.apt_frame_dt).round().max(1.0) as usize;
    let places = vigil_world::apartment::build().places;
    // The room node's configuration: `--config`'s, else the shipped one.
    let node_cfg = a.config.1;
    let mut totals: BTreeMap<(usize, usize, usize, usize), WaitTally> = BTreeMap::new();
    let mut margins: BTreeMap<(usize, usize, usize), WaitMargin> = BTreeMap::new();
    // (place, condition): the robot's least distance to the image edge, px, and scenes without it in view.
    let mut edges: BTreeMap<(usize, usize), (Option<usize>, u64)> = BTreeMap::new();
    for pi in 0..a.places.len() {
        for ci in 0..WAIT_CONDITIONS.len() {
            edges.insert((pi, ci), (None, 0));
            for mi in 0..models.len() {
                margins.insert((pi, mi, ci), WaitMargin::default());
                for li in 0..WAIT_LEVELS.len() {
                    totals.insert((pi, mi, ci, li), WaitTally::new(a.headings));
                }
            }
        }
    }
    let mut recs = Vec::new();
    let mut scenes = Vec::new();
    let t0 = std::time::Instant::now();
    for path in &a.recordings {
        let t_apt = std::time::Instant::now();
        let rec_sha256 = file_sha256(path).unwrap_or_else(|e| fail(e));
        let rec = fixtures::read_recording(path).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())));
        let apt = rec.meta.apartment.as_ref().unwrap_or_else(|| fail(format!("{}: not a wing apartment recording: no meta.apartment", path.display())));
        let number = apt.number;
        let seed = a.noise_seed_base.map_or(cfg.apartment_seed(number as usize - 1) + 3, |s| s + (number as u64 - 1));
        let camera = CeilingCamera::new(&rec.layout, &rec.robot, &rec.sensors, seed, Variation::default()).unwrap_or_else(|e| fail(e));
        let (i0, base) = rec
            .frames
            .iter()
            .step_by(every)
            .enumerate()
            .find(|(_, f)| f.people.iter().any(|p| p.role == Role::Resident && p.truth_state == PersonState::LyingInBed))
            .unwrap_or_else(|| fail(format!("{}: no camera frame with the resident in bed", path.display())));
        let resident: Vec<_> = base.people.iter().filter(|p| p.role == Role::Resident).cloned().collect();
        let room = RoomContext::from_layout(&rec.layout, places.standing_at_bed, places.mattress_m);
        let exits = vigil_perception::room_exits(&rec.layout, places.standing_at_bed);
        println!("apt-{number}: {} (sha256 {rec_sha256}), camera seed {seed}, scene frame {i0} at {:.1} s", path.display(), base.t);
        recs.push(json!({ "path": path.display().to_string(), "sha256": rec_sha256, "apartment": number, "camera_seed": seed, "scene_frame": i0, "scene_t": base.t }));
        // The mission's first waiting place in this apartment (`wait-point`), its resident's own build.
        let wait_point = a.places.iter().any(|(_, at)| *at == WaitAt::WaitPoint).then(|| {
            let uses_aid = vigil_day::residents::roster().get(number as usize - 1).is_some_and(|p| p.uses_walking_aid);
            vigil_day::robot::wait_point(&vigil_world::apartment::build_for(uses_aid), &apt.id).unwrap_or_else(|e| fail(e))
        });
        if let Some(w) = wait_point {
            println!("apt-{number}: the mission's first waiting place ({:.3}, {:.3})", w[0], w[1]);
        }
        recs.last_mut().expect("pushed above")["wait_point"] = json!(wait_point);
        for (pi, (pname, at)) in a.places.iter().enumerate() {
            if *at == WaitAt::Docked && base.robot.mode != RobotMode::Docked {
                fail(format!("{}: the scene frame's robot is {:?}, not docked", path.display(), base.robot.mode));
            }
            let headings = if *at == WaitAt::Docked { 1 } else { a.headings };
            for (ci, cname) in WAIT_CONDITIONS.iter().enumerate() {
                for k in 0..headings {
                    let yaw = k as f32 * std::f32::consts::TAU / a.headings as f32;
                    let mut f = base.clone();
                    f.people = if ci == 0 { resident.clone() } else { Vec::new() };
                    f.robot = match at {
                        WaitAt::Xy(p) => waiting_robot(&base.robot, *p, yaw),
                        WaitAt::WaitPoint => waiting_robot(&base.robot, wait_point.expect("computed above"), yaw),
                        WaitAt::Docked => base.robot.clone(),
                    };
                    let scene = camera.frame_scene(&f);
                    let image = vigil_optics::render::render_many(&[camera.render_job(&scene)]).pop().unwrap_or_else(|| fail("the renderer returned no image".into()));
                    if (image.width, image.height) != (CAMERA_W, CAMERA_H) {
                        fail(format!("a {}×{} render, not the camera's {CAMERA_W}×{CAMERA_H}", image.width, image.height));
                    }
                    let robot = class_box(&image, Class::Robot);
                    let resident_box = if ci == 0 { class_box(&image, Class::Person) } else { None };
                    let edge = edge_distance(&image, Class::Robot);
                    let e = edges.get_mut(&(pi, ci)).expect("every place and condition");
                    match edge {
                        Some(d) => e.0 = Some(e.0.map_or(d, |q| q.min(d))),
                        None => e.1 += 1,
                    }
                    let truth: Vec<[f32; 2]> = f.people.iter().map(|p| p.position).collect();
                    let mut nodes: Vec<Perceiver> = models
                        .iter()
                        .map(|m| {
                            let mut p = in_the_recordings_frame(Perceiver::with_config(m.net.clone(), m.info.clone(), camera.calibration(), room.clone(), node_cfg));
                            p.set_exits(exits.clone());
                            p
                        })
                        .collect();
                    let mut counted = vec![[0u64; 2]; models.len()];
                    let mut scene_margin = vec![WaitMargin::default(); models.len()];
                    for j in 0..a.frames {
                        let cap = camera.expose(image.clone(), (i0 + j) as u32);
                        for (mi, m) in models.iter().enumerate() {
                            let out = m.net.run(&cap.pixels).unwrap_or_else(|err| fail(format!("{} frame {j}: {err}", m.name)));
                            let raw = decode::decode_with(&out, &node_cfg.decode);
                            let pf = nodes[mi].perceive_outputs(j as f32 * cfg.camera_dt, &out);
                            let raw_people: Vec<(PxBox, bool, Option<u32>)> =
                                raw.people.iter().map(|d| (d.region.bbox_px, raw_is_false(d.region.centroid_px, resident_box), None)).collect();
                            let seen: Vec<Option<[f32; 2]>> = pf.people.iter().map(|p| p.position).collect();
                            let track_people: Vec<(PxBox, bool, Option<u32>)> =
                                pf.people.iter().zip(tracks_false(&truth, &seen)).map(|(p, x)| (p.bbox_px, x, Some(p.track_id))).collect();
                            for (li, people) in [raw_people, track_people].iter().enumerate() {
                                let t = totals.get_mut(&(pi, mi, ci, li)).expect("every key");
                                counted[mi][li] += t.add(people, robot, number, k, &image);
                            }
                            if let Some(r) = robot {
                                scene_margin[mi].note(person_logit_margin(&out, r), largest_person_group(&decode::labels(&out), r));
                            }
                        }
                    }
                    let mut per_model = Vec::new();
                    for (mi, m) in models.iter().enumerate() {
                        let s = &scene_margin[mi];
                        margins.get_mut(&(pi, mi, ci)).expect("every key").note(s.logit_margin, s.group);
                        per_model.push(json!({ "model": m.name, "raw": counted[mi][0], "tracks": counted[mi][1], "logit_margin": s.logit_margin, "person_group": s.group }));
                    }
                    scenes.push(json!({
                        "apartment": number, "place": pname, "condition": cname, "heading_deg": yaw.to_degrees(),
                        "robot_box": robot, "robot_edge_px": edge, "resident_box": resident_box, "models": per_model,
                    }));
                }
            }
        }
        let s = t_apt.elapsed().as_secs_f64();
        let rate = t0.elapsed().as_secs_f64() / (recs.len() as f64);
        println!(
            "apt-{number}: {} scenes, {} exposures each, {} models, in {s:.0} s; at this rate the {} recordings take {:.0} s",
            a.places.iter().map(|(_, at)| if *at == WaitAt::Docked { 1 } else { a.headings }).sum::<usize>() * WAIT_CONDITIONS.len(),
            a.frames,
            models.len(),
            a.recordings.len(),
            rate * a.recordings.len() as f64
        );
    }
    let mut total_rows = Vec::new();
    for (pi, (pname, _)) in a.places.iter().enumerate() {
        for (mi, m) in models.iter().enumerate() {
            for (ci, cname) in WAIT_CONDITIONS.iter().enumerate() {
                for (li, lname) in WAIT_LEVELS.iter().enumerate() {
                    let t = &totals[&(pi, mi, ci, li)];
                    println!(
                        "{pname} {} {cname} {lname}: {} counted (per heading {:?}; per apartment {:?}; {} distinct tracks); least gap to a false person {}, to any person {}; max IoU {:.3}, max robot share {:.3}",
                        m.name,
                        t.count,
                        t.per_heading,
                        t.per_apartment,
                        t.tracks.len(),
                        px_text(t.gap_false),
                        px_text(t.gap_any),
                        t.max_iou,
                        t.max_robot_share
                    );
                    total_rows.push(json!({
                        "place": pname, "model": m.name, "condition": cname, "level": lname, "count": t.count,
                        "per_heading": t.per_heading, "per_apartment": t.per_apartment, "distinct_tracks": t.tracks.len(),
                        "tracks": t.tracks.iter().map(|&(ap, h, id)| json!({ "apartment": ap, "heading": h, "track": id })).collect::<Vec<_>>(),
                        "gap_false_px": t.gap_false, "gap_any_px": t.gap_any, "max_iou": t.max_iou, "max_robot_share": t.max_robot_share,
                    }));
                }
                let mg = &margins[&(pi, mi, ci)];
                println!(
                    "{pname} {} {cname}: least person-logit margin over the robot's cells {}; largest person-cell group touching it {} cells (a detection from {})",
                    m.name,
                    mg.logit_margin.map_or("none".into(), |v| format!("{v:.3}")),
                    mg.group,
                    decode::MIN_PERSON_CELLS
                );
            }
        }
        for (ci, cname) in WAIT_CONDITIONS.iter().enumerate() {
            let (d, missing) = edges[&(pi, ci)];
            println!("{pname} {cname}: the robot's pixels come within {} px of the image edge; {missing} scenes without the robot in view", d.map_or("-".into(), |d| d.to_string()));
        }
    }
    let margin_rows: Vec<_> = margins
        .iter()
        .map(|(&(pi, mi, ci), mg)| {
            let (d, missing) = edges[&(pi, ci)];
            json!({
                "place": a.places[pi].0, "model": models[mi].name, "condition": WAIT_CONDITIONS[ci],
                "logit_margin": mg.logit_margin, "person_group": mg.group, "min_person_cells": decode::MIN_PERSON_CELLS,
                "robot_edge_px": d, "scenes_without_robot": missing,
            })
        })
        .collect();
    let count = |p: usize, m: usize, c: usize, l: usize| totals[&(p, m, c, l)].count;
    let mut verdicts = Vec::new();
    let mut all_pass = true;
    if let Some((new, old)) = compare {
        for (mi, m) in models.iter().enumerate() {
            // [level][condition], as wait_verdict takes them.
            let counts = |p: usize| [0, 1].map(|li| [0, 1].map(|ci| count(p, mi, ci, li)));
            let control_counts: Option<[u64; 2]> = control.map(|c| [0, 1].map(|li| count(c, mi, 0, li) + count(c, mi, 1, li)));
            let v = wait_verdict(counts(new), counts(old), control_counts);
            all_pass &= v.status == "pass";
            println!(
                "VERDICT {}: {} ({} at most {} at raw and tracks, each condition and in total{}; control {}{})",
                m.name,
                v.status,
                a.places[new].0,
                a.places[old].0,
                if v.breaches.is_empty() { String::new() } else { format!(": {}", v.breaches.join("; ")) },
                match (&a.control, &control_counts) {
                    (Some(c), Some(k)) => format!("{c} counted raw {}, tracks {}", k[0], k[1]),
                    _ => "none given".into(),
                },
                if v.uninformative.is_empty() { String::new() } else { format!("; uninformative at {}", v.uninformative.join(", ")) }
            );
            verdicts.push(json!({
                "model": m.name, "status": v.status, "breaches": v.breaches,
                "uninformative_levels": v.uninformative, "control_counts": control_counts,
            }));
        }
    }
    // A model against another at every place, on the same scenes (the M2 registration's Amendment 2).
    if let Some((new, old)) = &a.model_compare {
        let mi = |n: &str| models.iter().position(|m| m.name == n).expect("checked by wait_args");
        let (mn, mo) = (mi(new), mi(old));
        let (control_counts, place_verdicts) = model_verdicts(&count, a.places.len(), (mn, mo), control, certified);
        let counted_by = if certified.is_some() { "M1 in the certificate".to_string() } else { old.clone() };
        for ((pname, _), v) in a.places.iter().zip(place_verdicts) {
            all_pass &= v.status == "pass";
            println!(
                "MODEL VERDICT {pname}: {} ({new} at most {old} at raw and tracks, each condition and in total{}; control {}{})",
                v.status,
                if v.breaches.is_empty() { String::new() } else { format!(": {}", v.breaches.join("; ")) },
                match (&a.control, &control_counts) {
                    (Some(c), Some(k)) => format!("{c} counted by {counted_by}: raw {}, tracks {}", k[0], k[1]),
                    _ => "none given".into(),
                },
                if v.uninformative.is_empty() { String::new() } else { format!("; uninformative at {}", v.uninformative.join(", ")) }
            );
            verdicts.push(json!({
                "place": pname, "new_model": new, "old_model": old, "status": v.status, "breaches": v.breaches,
                "uninformative_levels": v.uninformative, "control_counts": control_counts, "control_counted_by": counted_by,
            }));
        }
    }
    if let Some(out) = &a.out {
        let doc = json!({
            "tool": "vigil_perception_trace --robot-wait",
            "args": args,
            "backend": backend_name,
            "scope": WAIT_SCOPE,
            "config": { "name": config_name, "debug": config_debug },
            "certificate": a.certified.as_ref().map(|c| json!({ "place": c.place, "file": c.file.display().to_string(), "sha256": c.sha256, "m1_counts": certified })),
            "frames": a.frames,
            "headings": a.headings,
            "models": models.iter().map(|m| json!({ "name": m.name, "path": m.path.display().to_string(), "sha256": m.sha256, "sidecar_sha256": m.sidecar_sha256 })).collect::<Vec<_>>(),
            "places": a.places.iter().map(|(n, p)| json!({ "name": n, "at": p.json() })).collect::<Vec<_>>(),
            "noise_seed_base": a.noise_seed_base,
            "recordings": recs,
            "totals": total_rows,
            "margins": margin_rows,
            "verdicts": verdicts,
            "scenes": scenes,
        });
        // A new file only: an output that appeared during the run is not written over.
        let bytes = serde_json::to_vec_pretty(&doc).unwrap_or_else(|e| fail(e.to_string()));
        let write = std::fs::OpenOptions::new().write(true).create_new(true).open(out).and_then(|mut f| std::io::Write::write_all(&mut f, &bytes));
        write.unwrap_or_else(|e| fail(format!("{}: {e}", out.display())));
        println!("wrote {}", out.display());
    }
    println!("scope: {WAIT_SCOPE}");
    println!("in {:.0} s", t0.elapsed().as_secs_f64());
    if let Some(code) = wait_exit(compare.is_some() || a.model_compare.is_some(), all_pass) {
        std::process::exit(code);
    }
}

/// The robot-wait check's own rules (`--robot-wait`): the true boxes and
/// edge distance, the box overlap and gap, the raw and tracks false rules,
/// what is counted and tallied, the person-logit margin and the touching
/// group, the waiting robot, and the verdict with its control per level.
fn robot_wait_check() {
    use vigil_optics::render::Pixel;
    let px = |class: Class| Pixel { signal_e: 0.0, moon_e: 0.0, range_m: 1.0, class: class as u8 };
    // A 6 × 4 render: the robot's pixels (2..4, 1..3), a person's pixel at (5, 3).
    let (w, h) = (6usize, 4usize);
    let mut v = vec![px(Class::Floor); w * h];
    for (x, y) in [(2, 1), (3, 1), (2, 2), (3, 2)] {
        v[y * w + x] = px(Class::Robot);
    }
    v[3 * w + 5] = px(Class::Person);
    let image = Image { width: w, height: h, px: v };
    let r = [2.0, 1.0, 4.0, 3.0];
    assert_eq!(class_box(&image, Class::Robot), Some(r), "the robot's box, pixel edges");
    assert_eq!(class_box(&image, Class::Walker), None);
    assert_eq!(edge_distance(&image, Class::Robot), Some(1));
    assert_eq!(edge_distance(&image, Class::Person), Some(0), "on the border");
    assert_eq!(edge_distance(&image, Class::Walker), None);
    assert!((class_share(&image, Class::Robot, [2.0, 1.0, 6.0, 3.0]) - 0.5).abs() < 1e-6);
    assert!((class_share(&image, Class::Robot, [-4.0, -4.0, 3.0, 2.0]) - 1.0 / 6.0).abs() < 1e-6, "clipped to the image");
    // Overlap: a shared area above 0; boxes that only touch share none.
    assert_eq!(shared_area([3.0, 2.0, 8.0, 8.0], r), 1.0);
    assert_eq!(shared_area([4.0, 1.0, 6.0, 3.0], r), 0.0, "touching is not overlapping");
    assert!((iou([3.0, 2.0, 8.0, 8.0], r) - 1.0 / 33.0).abs() < 1e-6);
    assert_eq!(iou(r, r), 1.0);
    // The gap: 0 where the boxes touch or overlap, else their least distance.
    assert_eq!(box_gap([4.0, 1.0, 6.0, 3.0], r), 0.0);
    assert_eq!(box_gap([3.0, 2.0, 8.0, 8.0], r), 0.0);
    assert_eq!(box_gap([7.0, 1.0, 9.0, 3.0], r), 3.0);
    assert_eq!(box_gap([7.0, 7.0, 9.0, 9.0], r), 5.0, "from the corner");
    // The raw rule: the resident's region by its centroid in their true box.
    let resident = Some([10.0, 10.0, 20.0, 30.0]);
    assert!(!raw_is_false([15.0, 20.0], resident));
    assert!(raw_is_false([25.0, 20.0], resident));
    assert!(raw_is_false([20.0, 20.0], resident), "the far edge is outside");
    assert!(raw_is_false([15.0, 20.0], None), "no resident in view: every region is false");
    // The tracks rule (Part E's pairing): one to one within SAME_PERSON_M, the nearest first.
    let bed = [1.15, 2.75];
    assert_eq!(tracks_false(&[bed], &[Some([1.3, 2.7]), Some([3.9, 2.0]), None]), vec![false, true, true]);
    assert_eq!(tracks_false(&[bed], &[Some([1.3, 2.7]), Some([1.2, 2.8])]), vec![true, false], "one pairs: the nearer");
    assert_eq!(tracks_false(&[bed], &[Some([1.15 + vigil_perception_lab::metrics::SAME_PERSON_M + 0.01, 2.75])]), vec![true], "beyond the pairing distance");
    assert_eq!(tracks_false(&[], &[Some(bed)]), vec![true], "the empty room: every person is false");
    // Counted: false and sharing area with the robot's box.
    assert!(on_robot([3.0, 2.0, 8.0, 8.0], Some(r), true));
    assert!(!on_robot([3.0, 2.0, 8.0, 8.0], Some(r), false), "the resident's");
    assert!(!on_robot([4.0, 1.0, 6.0, 3.0], Some(r), true), "touching only");
    assert!(!on_robot([3.0, 2.0, 8.0, 8.0], None, true), "no robot in view");
    // The tally: the counted per heading and apartment, the tracks, the gaps.
    let mut t = WaitTally::new(2);
    let people = [([3.0, 2.0, 8.0, 8.0], true, Some(7u32)), ([3.0, 2.0, 8.0, 8.0], false, Some(8)), ([7.0, 1.0, 9.0, 3.0], true, Some(9))];
    assert_eq!(t.add(&people, Some(r), 3, 1, &image), 1);
    assert_eq!(t.add(&people, Some(r), 3, 1, &image), 1, "the same track again");
    assert_eq!((t.count, t.per_heading.clone(), t.per_apartment.get(&3).copied()), (2, vec![0, 2], Some(2)));
    assert_eq!(t.tracks.iter().copied().collect::<Vec<_>>(), vec![(3, 1, 7)], "distinct tracks");
    assert_eq!((t.gap_false, t.gap_any), (Some(0.0), Some(0.0)));
    assert!((t.max_iou - 1.0 / 33.0).abs() < 1e-6);
    let mut apart = WaitTally::new(1);
    assert_eq!(apart.add(&[([7.0, 1.0, 9.0, 3.0], true, None), ([4.0, 1.0, 6.0, 3.0], false, None)], Some(r), 1, 0, &image), 0);
    assert_eq!((apart.gap_false, apart.gap_any), (Some(3.0), Some(0.0)), "the false person's gap, and the nearest anyone's");
    assert_eq!(apart.add(&people, None, 1, 0, &image), 0, "no robot in view: nothing counted or measured");
    assert_eq!(apart.gap_false, Some(3.0));
    // The robot's cells on network outputs: background leads everywhere but
    // two person cells side by side, and one lone person cell far off.
    let mut seg = vec![0.0f32; 6 * Outputs::cells()];
    let cell = |x: usize, y: usize| y * GRID_W + x;
    for c in 0..Outputs::cells() {
        seg[c] = 1.0;
    }
    for c in [cell(10, 5), cell(11, 5), cell(30, 20)] {
        seg[SEG_PERSON * Outputs::cells() + c] = 2.0;
    }
    let out = Outputs { seg, posture: Vec::new(), heat: Vec::new(), depth: None };
    assert_eq!(cell_box(cell(10, 5)), [40.0, 20.0 - PAD_TOP as f32, 44.0, 24.0 - PAD_TOP as f32], "Region's mapping");
    let over = [40.0, 20.0 - PAD_TOP as f32, 48.0, 24.0 - PAD_TOP as f32];
    assert_eq!(person_logit_margin(&out, over), Some(-1.0), "the person leads by 1");
    let quiet = cell_box(cell(20, 5));
    assert_eq!(person_logit_margin(&out, quiet), Some(1.0), "the background leads by 1");
    assert_eq!(person_logit_margin(&out, [40.5, 15.0, 41.0, 15.5]), None, "no cell centre inside");
    let labels = decode::labels(&out);
    assert_eq!(largest_person_group(&labels, over), 2);
    assert_eq!(largest_person_group(&labels, [41.0, 15.0, 42.0, 16.0]), 2, "touching one of its cells");
    assert_eq!(largest_person_group(&labels, quiet), 0);
    // The robot as it waits: still, at its place and heading, the Waiting phase's body.
    let base = vigil_world::world::robot_at_rest(vigil_nav::Pose2 { x: 0.5, y: 0.5, yaw: 1.0 });
    let wait = waiting_robot(&base, [3.9, 2.0], 0.25);
    let body = vigil_robot::BodyTargets::path_light();
    assert_eq!((wait.position, wait.yaw_rad, wait.linear_speed_m_s, wait.mode), ([3.9, 2.0], 0.25, 0.0, RobotMode::Waiting));
    assert_eq!((wait.neck_m, wait.head_pitch_rad, wait.light, wait.shutter_open), (body.neck_m, body.head_pitch_rad, body.light, body.shutter_open));
    assert_eq!((wait.battery_pct, wait.path.len(), wait.towing.clone()), (base.battery_pct, 0, None));
    // The verdict, counts [level][condition] (raw, tracks × in bed, empty),
    // the control per level: a pass needs no breach and a control at both levels.
    let v = wait_verdict([[0, 0], [0, 0]], [[1, 0], [0, 0]], Some([4, 2]));
    assert_eq!((v.status, v.breaches.len(), v.uninformative.len()), ("pass", 0, 0));
    let v = wait_verdict([[0, 1], [0, 0]], [[1, 0], [0, 0]], Some([4, 2]));
    assert_eq!((v.status, v.breaches.clone()), ("breach", vec!["raw empty: 1 > 0".to_string()]), "one condition breaches, though the total holds");
    let v = wait_verdict([[0, 0], [2, 0]], [[0, 0], [1, 0]], Some([0, 0]));
    assert_eq!((v.status, v.breaches.len()), ("breach", 2), "in bed and in total; a breach before uninformative");
    let v = wait_verdict([[0, 0], [0, 0]], [[0, 0], [0, 0]], Some([3, 0]));
    assert_eq!((v.status, v.uninformative.clone()), ("uninformative", vec!["tracks"]), "a raw-only control: uninformative at tracks, so no pass");
    let v = wait_verdict([[0, 0], [0, 0]], [[0, 0], [0, 0]], Some([0, 3]));
    assert_eq!((v.status, v.uninformative.clone()), ("uninformative", vec!["raw"]), "a tracks-only control: uninformative at raw");
    let v = wait_verdict([[0, 0], [0, 0]], [[0, 0], [0, 0]], None);
    assert_eq!((v.status, v.uninformative.clone()), ("uninformative", vec!["raw", "tracks"]), "no control: no level informs");
}

/// The dock-ghost certificate's rules (RV.3, S-1), on a certificate built as
/// Part W's diagnosis output is: the file must be its sha256; M1 is found
/// by its sha256s, not its label; its 79b place, its eight recordings and
/// its configuration are checked; its M1 counts at 79b stand in for the
/// comparator's control; and the exit stays 0 or 3.
fn certificate_check() {
    use serde_json::{json, Value};
    use vigil_perception_lab::cloud_file::sha256_hex;
    let cell = vigil_perception_lab::configs::by_name("cell").expect("the cell");
    let companion = vigil_perception_lab::configs::by_name("companion").expect("C1");
    // M1 labelled "shipped", and another model labelled "M1" at another sha256.
    let mut totals = Vec::new();
    for model in ["M1", "shipped"] {
        for place in ["dock", CERTIFIED_PLACE] {
            for (ci, c) in WAIT_CONDITIONS.iter().enumerate() {
                for (li, l) in WAIT_LEVELS.iter().enumerate() {
                    let n = if model == "shipped" && place == CERTIFIED_PLACE { [[3776, 3683], [3826, 3729]][ci][li] } else { 0 };
                    totals.push(json!({ "place": place, "model": model, "condition": c, "level": l, "count": n }));
                }
            }
        }
    }
    let base = json!({
        "tool": "vigil_perception_trace --robot-wait",
        "models": [
            { "name": "M1", "sha256": "0".repeat(64), "sidecar_sha256": M1_SIDECAR_SHA256 },
            { "name": "shipped", "sha256": M1_SHA256, "sidecar_sha256": M1_SIDECAR_SHA256 },
        ],
        // The place as the tool writes an f32 pair (diag-m1.json: 3.4700000286102295, 0.6399999856948853).
        "places": [{ "name": "dock", "at": "docked" }, { "name": CERTIFIED_PLACE, "at": [3.47f32 as f64, 0.64f32 as f64] }],
        "recordings": DOCK_RECORDINGS.iter().rev().map(|(n, s)| json!({ "apartment": n, "sha256": s })).collect::<Vec<_>>(),
        "totals": totals,
    });
    let file = |edit: &dyn Fn(&mut Value)| {
        let mut d = base.clone();
        edit(&mut d);
        serde_json::to_vec(&d).expect("JSON")
    };
    let read = |bytes: Vec<u8>, config: &PerceptionConfig| certified_counts(&bytes, &sha256_hex(&bytes), config);
    // M1's counts at 79b over both conditions, the model labelled "shipped": found by its sha256s.
    assert_eq!(read(file(&|_| {}), &cell), Ok([3776 + 3826, 3683 + 3729]));
    // A file that is not SHA is refused.
    let ok = file(&|_| {});
    assert!(certified_counts(&ok, &"0".repeat(64), &cell).unwrap_err().contains("not 0000"));
    let refused = |edit: &dyn Fn(&mut Value), config: &PerceptionConfig, why: &str| {
        let e = read(file(edit), config).unwrap_err();
        assert!(e.contains(why), "{e}: not {why}");
    };
    // No model at M1's sha256s (the label "M1" does not count), or two.
    refused(&|d| d["models"][1]["sha256"] = json!("1".repeat(64)), &cell, "0 models at M1's sha256s");
    refused(&|d| d["models"][0]["sha256"] = json!(M1_SHA256), &cell, "2 models at M1's sha256s");
    refused(&|d| d["models"][1]["sidecar_sha256"] = json!("1".repeat(64)), &cell, "0 models");
    // A wrong 79b place, or none.
    refused(&|d| d["places"][1]["at"] = json!([3.47, 0.65]), &cell, "the certificate's 79b");
    refused(&|d| d["places"][1]["at"] = json!("docked"), &cell, "the certificate's 79b");
    refused(&|d| d["places"][1]["name"] = json!("79c"), &cell, "the certificate's 79b");
    // Other recordings: one missing, one changed, one apartment's under another's number.
    refused(&|d| drop(d["recordings"].as_array_mut().expect("a list").pop()), &cell, "Part W's eight");
    refused(&|d| d["recordings"][2]["sha256"] = json!("1".repeat(64)), &cell, "Part W's eight");
    refused(&|d| d["recordings"][0]["apartment"] = json!(1), &cell, "Part W's eight");
    // The configuration: a file recording none is the cell's (Amendment 2's diagnosis); a recorded one must be this run's.
    refused(&|_| {}, &companion, "under the cell");
    let under = |c: &PerceptionConfig| json!({ "name": "x", "debug": format!("{c:?}") });
    assert_eq!(read(file(&|d| d["config"] = under(&companion)), &companion), Ok([7602, 7412]));
    refused(&|d| d["config"] = under(&cell), &companion, "not this run's");
    // Not a --robot-wait output; M1's counts missing in a condition, or given twice.
    refused(&|d| d["tool"] = json!("vigil_reperceive"), &cell, "not a --robot-wait output");
    refused(&|d| drop(d["totals"].as_array_mut().expect("a list").remove(12)), &cell, "lacks M1's counts");
    refused(&|d| d["totals"][15] = d["totals"][14].clone(), &cell, "twice");
    // The certificate's counts in place of the comparator's: a comparator
    // that counts no false person anywhere leaves every place uninformative;
    // with the certificate, M1's counts at 79b make each place informative.
    let zero = |_: usize, _: usize, _: usize, _: usize| 0u64;
    let (k, v) = model_verdicts(&zero, 3, (1, 0), Some(2), None);
    assert_eq!(k, Some([0, 0]));
    assert!(v.iter().all(|x| x.status == "uninformative"));
    let (k, v) = model_verdicts(&zero, 3, (1, 0), Some(2), Some([7602, 7412]));
    assert_eq!(k, Some([7602, 7412]));
    assert!(v.iter().all(|x| x.status == "pass"));
    // Every place is judged as usual: a breach is still a breach.
    let one = |p: usize, m: usize, c: usize, l: usize| u64::from(p == 0 && m == 1 && c == 0 && l == 0);
    let (_, v) = model_verdicts(&one, 3, (1, 0), Some(2), Some([7602, 7412]));
    assert_eq!(v.iter().map(|x| x.status).collect::<Vec<_>>(), ["breach", "pass", "pass"]);
    // M1's counts at 0 on a level: uninformative there, a fail.
    let (_, v) = model_verdicts(&zero, 1, (1, 0), Some(0), Some([5, 0]));
    assert_eq!((v[0].status, v[0].uninformative.clone()), ("uninformative", vec!["tracks"]));
    // The exit stays 0 or 3: 3 when a comparison does not pass, else 0 (errors exit 1 through `fail`).
    assert_eq!((wait_exit(true, false), wait_exit(true, true), wait_exit(false, false)), (Some(3), None, None));
}

fn check() {
    use vigil_optics::render::Pixel;
    // Robot-wait places: X,Y, the night's docked robot, or the mission's first waiting place; a noise seed base.
    assert_eq!(WaitAt::parse("3.9, 2.04"), Some(WaitAt::Xy([3.9, 2.04])));
    assert_eq!((WaitAt::parse("docked"), WaitAt::parse("wait-point")), (Some(WaitAt::Docked), Some(WaitAt::WaitPoint)));
    assert_eq!((WaitAt::parse("dock"), WaitAt::parse("1.0")), (None, None));
    let wa = wait_args(&["--robot-wait", "--model", "M1=m.onnx", "--at", "dock=docked", "--at", "wait=wait-point", "--control", "dock", "--noise-seed-base", "26000", "r.json"].map(String::from)).unwrap();
    assert_eq!((wa.places.len(), wa.noise_seed_base, wa.control.as_deref()), (2, Some(26000), Some("dock")));
    assert!(wait_args(&["--robot-wait", "--model", "M1=m.onnx", "--at", "x=docked", "--at", "x=1,2", "r.json"].map(String::from)).is_err(), "a place named twice");
    let mc = wait_args(&["--robot-wait", "--model", "M2=a.onnx", "--model", "M1=b.onnx", "--at", "dock=docked", "--model-compare", "M2,M1", "r.json"].map(String::from)).unwrap();
    assert_eq!(mc.model_compare, Some(("M2".to_string(), "M1".to_string())));
    assert!(wait_args(&["--robot-wait", "--model", "M1=b.onnx", "--at", "dock=docked", "--model-compare", "M2,M1", "r.json"].map(String::from)).is_err(), "an unknown model");
    let px = |class: Class, range_m: f32| Pixel { signal_e: 0.0, moon_e: 0.0, range_m, class: class as u8 };
    let image = |v: Vec<Pixel>| Image { width: v.len(), height: 1, px: v };
    // Pixel ownership: the nearer of two people where they overlap, the robot and walker by class.
    let full = image(vec![px(Class::Person, 2.0), px(Class::Person, 2.5), px(Class::Robot, 2.0), px(Class::Walker, 2.0), px(Class::Floor, 3.0), px(Class::Person, 1.0)]);
    let a = image(vec![px(Class::Person, 2.0), px(Class::Person, 3.0), px(Class::Floor, 3.0), px(Class::Floor, 3.0), px(Class::Floor, 3.0), px(Class::Floor, 3.0)]);
    let b = image(vec![px(Class::Floor, 3.0), px(Class::Person, 2.5), px(Class::Floor, 3.0), px(Class::Floor, 3.0), px(Class::Floor, 3.0), px(Class::Floor, 3.0)]);
    let o = owners(&full, &[a, b]);
    assert_eq!(o, vec![Owner::Person(0), Owner::Person(1), Owner::Robot, Owner::Walker, Owner::Other, Owner::Other], "ownership");
    // A cell's pixels: 16 inside the image, none in the padding rows.
    assert_eq!(cell_pixels(GRID_W * 2 + 3).count(), 16);
    assert_eq!((cell_pixels(0).count(), cell_pixels(GRID_W).count()), (0, STRIDE * (2 * STRIDE - PAD_TOP)), "padding rows");
    let first = cell_pixels(GRID_W * 2 + 3).next().unwrap();
    assert_eq!(first, (2 * STRIDE - PAD_TOP) * CAMERA_W + 3 * STRIDE, "cell to pixel");
    // Region shares: a two-cell region, one cell person 0's, one the robot's.
    let mut owner = vec![Owner::Other; CAMERA_W * CAMERA_H];
    let (c0, c1) = (GRID_W * 5 + 10, GRID_W * 5 + 11);
    for i in cell_pixels(c0) {
        owner[i] = Owner::Person(0);
    }
    for i in cell_pixels(c1) {
        owner[i] = Owner::Robot;
    }
    let region = Region { cells: vec![c0, c1], bbox_px: [0.0; 4], centroid_px: [0.0; 2] };
    let s = region_shares(&region, &owner);
    assert_eq!(s.len(), 2);
    assert!(s.iter().all(|(_, v)| (*v - 0.5).abs() < 1e-6), "{s:?}");
    // Episodes: a resident on the floor with a carer arriving, perceived on
    // the floor, then walking with the carer's figure taken for the resident.
    let resident = TruthPerson { role: Role::Resident, truth_state: PersonState::LyingOnFloor, position: [3.6, 2.6] };
    let carer = TruthPerson { role: Role::Staff, truth_state: PersonState::Kneeling, position: [4.0, 1.7] };
    let mut frames = Vec::new();
    let mut perc = Vec::new();
    for i in 0..20 {
        let t = i as f32 * 0.2;
        let mut people = vec![resident];
        if i >= 5 {
            people.push(carer);
        }
        frames.push(Truth { t, people });
        let walking = i >= 12;
        let who = if walking { [4.05, 1.65] } else { [3.55, 2.6] };
        perc.push(Read {
            t,
            resident_state: if walking { PersonState::WalkingWithAid } else { PersonState::LyingOnFloor },
            people: vec![ReadPerson { role: Role::Resident, position: Some(who) }],
        });
    }
    let eps = episodes(&frames, &perc);
    assert_eq!(eps.len(), 1, "{eps:?}");
    let e = &eps[0];
    assert_eq!((e.frames, e.on_floor, e.exits, e.identity_on_carer), (15, 7, 1, 8), "{e:?}");
    assert_eq!(e.off.get("WalkingWithAid"), Some(&8));
    assert!((e.t0 - 1.0).abs() < 1e-4 && (e.t1 - 3.8).abs() < 1e-4, "{e:?}");
    // The carer farther than NEAR_M: no episode.
    for f in frames.iter_mut() {
        for p in f.people.iter_mut().filter(|p| p.role == Role::Staff) {
            p.position = [3.6 + NEAR_M + 0.1, 2.6];
        }
    }
    assert!(episodes(&frames, &perc).is_empty());
    // Floor errors: the 8 walking frames, one run, the resident truly on the floor.
    let errs = floor_errors(&frames, &perc);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!((errs[0].frames, errs[0].truly_on_floor, errs[0].perceived), (8, true, PersonState::WalkingWithAid));
    assert!((errs[0].t0 - 2.4).abs() < 1e-4 && (errs[0].t1 - 3.8).abs() < 1e-4, "{errs:?}");
    floor_rule_check();
    robot_wait_check();
    certificate_check();
    println!("vigil_perception_trace --check: ownership, cell pixels, region shares, episodes, the floor rule, the robot-wait rules and the dock-ghost certificate OK");
}

/// The candidate floor rule's own checks: the engine's debounce per track,
/// the carer gate, one alarm per time down, and the report against the truth.
fn floor_rule_check() {
    use PerceivedPosture as P;
    let d = vigil_care::CareConfig::part_e_registered().debounce_s;
    assert_eq!(d, 0.5, "the checks below are timed for a 0.5 s debounce");
    let track = |id: u32, role: Role, posture: P| TrackRead { track_id: id, role, posture, position: Some([1.0, 1.0]) };
    // 5 Hz frames from 0 s; `who(i)` lists frame i's tracks.
    let frames = |n: usize, who: &dyn Fn(usize) -> Vec<TrackRead>| -> Vec<TrackFrame> {
        (0..n).map(|i| TrackFrame { t: i as f32 * 0.2, people: who(i) }).collect()
    };
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    // A Staff track lying from 0 s, no one else: raised at 0.6 s, the first
    // frame 0.5 s on; on the floor to the last frame.
    let f = floor_rule_firings(&frames(6, &|_| vec![track(5, Role::Staff, P::LyingOnFloor)]), d, Down::Lying);
    assert_eq!(f.len(), 1, "{f:?}");
    assert!(near(f[0].since, 0.0) && near(f[0].t, 0.6) && near(f[0].until, 1.0) && f[0].held_back == 0 && f[0].raised, "{f:?}");
    // An upright carer in view the whole time: due at 0.6 s, held back three
    // frames, never raised.
    let held = frames(6, &|_| vec![track(5, Role::Staff, P::LyingOnFloor), track(6, Role::Staff, P::Walking)]);
    let f = floor_rule_firings(&held, d, Down::Lying);
    assert!(f.len() == 1 && !f[0].raised && near(f[0].t, 0.6) && near(f[0].until, 1.0) && f[0].held_back == 3, "{f:?}");
    // Against the truth (no one down): held back, not a false alarm; the gate
    // rested on a true carer only if one truly stood.
    let carer_truth = |state: PersonState| WhoFile {
        frames: (0..=10)
            .map(|i| WhoFrame {
                t: i as f32 * 0.1,
                people: vec![WhoTruth { id: "staff-1".into(), role: Role::Staff, truth_state: state, position: [2.0, 2.0] }],
            })
            .collect(),
        events: Vec::new(),
    };
    let s = floor_rule_sum(&floor_rule_report(&carer_truth(PersonState::Kneeling), &held, d, Down::Lying));
    assert_eq!((s.staff_false, s.held_quiet, s.held_quiet_no_true_carer), (0, 1, 1), "{s:?}");
    let s = floor_rule_sum(&floor_rule_report(&carer_truth(PersonState::Standing), &held, d, Down::Lying));
    assert_eq!((s.staff_false, s.held_quiet, s.held_quiet_no_true_carer), (0, 1, 0), "{s:?}");
    // An upright carer in view to 0.8 s holds it back two frames.
    let f = floor_rule_firings(
        &frames(6, &|i| {
            let mut v = vec![track(5, Role::Staff, P::LyingOnFloor)];
            if i <= 4 {
                v.push(track(6, Role::Staff, P::Standing));
            }
            v
        }),
        d,
        Down::Lying,
    );
    assert_eq!(f.len(), 1, "{f:?}");
    assert!(near(f[0].t, 1.0) && f[0].held_back == 2, "{f:?}");
    // A carer kneeling (read SittingOnFloor) is not upright: no hold. As
    // stated the rule takes only lying for down; the variant takes the
    // sitting track for a second person down.
    let two = frames(6, &|_| vec![track(5, Role::Staff, P::LyingOnFloor), track(6, Role::Staff, P::SittingOnFloor)]);
    let f = floor_rule_firings(&two, d, Down::Lying);
    assert!(f.len() == 1 && near(f[0].t, 0.6), "{f:?}");
    let f = floor_rule_firings(&two, d, Down::OnFloor);
    assert!(f.len() == 2 && f.iter().all(|f| near(f.t, 0.6)) && f[1].track_id == 6, "{f:?}");
    // A different reading before the debounce restarts it.
    let f = floor_rule_firings(&frames(9, &|i| vec![track(5, Role::Staff, if i == 3 { P::Standing } else { P::LyingOnFloor })]), d, Down::Lying);
    assert!(f.len() == 1 && near(f[0].since, 0.8) && near(f[0].t, 1.4), "{f:?}");
    // Lying, then sitting on the floor, then lying again, then up (confirmed
    // standing at 3.8 s) and down again. Read as on the floor: one time down
    // to 3.6 s, then a second. As stated (lying only): sitting up (confirmed
    // at 1.8 s) ends the first, lying again (confirmed at 2.8 s) is a second,
    // the last a third.
    let posture = |i: usize| match i {
        0..=5 => P::LyingOnFloor,
        6..=10 => P::SittingOnFloor,
        11..=15 => P::LyingOnFloor,
        16..=20 => P::Standing,
        _ => P::LyingOnFloor,
    };
    let seq = frames(27, &|i| vec![track(5, Role::Resident, posture(i))]);
    let f = floor_rule_firings(&seq, d, Down::OnFloor);
    assert_eq!(f.len(), 2, "{f:?}");
    assert!(near(f[0].t, 0.6) && near(f[0].until, 3.6) && near(f[1].since, 4.2) && near(f[1].t, 4.8), "{f:?}");
    let f = floor_rule_firings(&seq, d, Down::Lying);
    assert_eq!(f.len(), 3, "{f:?}");
    assert!(near(f[0].until, 1.6) && near(f[1].since, 2.2) && near(f[1].t, 2.8) && near(f[1].until, 3.6) && near(f[2].t, 4.8), "{f:?}");
    // The report: the resident truly down from 2 s; a Staff track lying at
    // 0-0.8 s (no one down: a false alarm) and another from 2 s (the true fall).
    let truth = WhoFile {
        frames: (0..=40)
            .map(|i| {
                let t = i as f32 * 0.1;
                let state = if t >= 2.0 - 1e-4 { PersonState::LyingOnFloor } else { PersonState::Walking };
                WhoFrame { t, people: vec![WhoTruth { id: "resident-1".into(), role: Role::Resident, truth_state: state, position: [1.0, 1.3] }] }
            })
            .collect(),
        events: Vec::new(),
    };
    let perc = frames(21, &|i| match i {
        0..=4 => vec![track(7, Role::Staff, P::LyingOnFloor)],
        5..=9 => vec![],
        _ => vec![track(8, Role::Staff, P::LyingOnFloor)],
    });
    let r = floor_rule_report(&truth, &perc, d, Down::Lying);
    assert_eq!(r.judged.len(), 2, "{r:?}");
    assert!(!r.judged[0].someone_down && r.judged[1].someone_down, "{r:?}");
    assert!(r.judged[1].to_down_m.is_some_and(|m| near(m, 0.3)), "{r:?}");
    assert_eq!(r.falls.len(), 1, "{r:?}");
    let v = &r.falls[0];
    assert!(near(v.fall.t0, 2.0) && near(v.fall.t1, 4.0) && v.today.is_none(), "{v:?}");
    assert!(v.candidate.is_some_and(|(t, id, role)| near(t, 2.6) && id == 8 && role == Role::Staff), "{v:?}");
    // Read down with no one down: track 7's run only (track 8's has the resident down).
    assert_eq!(r.quiet.len(), 1, "{r:?}");
    let q = r.quiet[0];
    assert!(q.track_id == 7 && q.role == Role::Staff && near(q.t0, 0.0) && near(q.t1, 0.8), "{q:?}");
    let s = floor_rule_sum(&r);
    assert_eq!((s.true_falls, s.today_missed, s.gained, s.staff_false, s.resident_false_new, s.quiet), (1, 1, 1, 1, 0, 1), "{s:?}");
    assert!(near(s.quiet_longest_s, 0.8), "{s:?}");
    // A gap of one frame splits a raw run.
    let split = frames(7, &|i| if i == 3 { vec![] } else { vec![track(7, Role::Staff, P::LyingOnFloor)] });
    let q = quiet_runs(&WhoFile { frames: Vec::new(), events: Vec::new() }, &split, Down::Lying);
    assert!(q.len() == 2 && near(q[0].t1, 0.4) && near(q[1].t0, 0.8), "{q:?}");
    // Today's Fall at 2.5 s covers the fall; one at 1.0 s is a false one of today's.
    let truth = WhoFile {
        events: vec![NodeEvent { t: 1.0, kind: "Fall".into() }, NodeEvent { t: 2.5, kind: "Fall".into() }, NodeEvent { t: 2.5, kind: "BedExit".into() }],
        ..truth
    };
    let r = floor_rule_report(&truth, &perc, d, Down::Lying);
    assert_eq!((r.today.len(), r.today_false), (2, 1), "{r:?}");
    assert!(r.falls[0].today.is_some_and(|t| near(t, 2.5)) && r.judged[1].today_too && !r.judged[0].today_too, "{r:?}");
    // A carer kneeling is not down; a resident kneeling is.
    let kneel = |role: Role| WhoTruth { id: "x".into(), role, truth_state: PersonState::Kneeling, position: [0.0, 0.0] };
    assert!(!truly_down(&kneel(Role::Staff)) && truly_down(&kneel(Role::Resident)));
}

/// `--robot-wait`'s own options, refused by every other mode (they would ignore them).
const WAIT_ONLY: [&str; 3] = ["--config", "--control-certified", "--certificate"];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_none_or(|a| a != "--robot-wait") {
        if let Some(f) = args.iter().find(|a| WAIT_ONLY.contains(&a.as_str())) {
            fail(format!("{f} is --robot-wait's option: this mode would ignore it"));
        }
    }
    if args.iter().any(|a| a == "--check") {
        check();
    } else if args.first().is_some_and(|a| a == "--floor-rule") {
        floor_rule(&args[1..]);
    } else if args.first().is_some_and(|a| a == "--scan") {
        scan(&args[1..]);
    } else if args.first().is_some_and(|a| a == "--robot-wait") {
        robot_wait(&args[1..]);
    } else {
        trace(&args);
    }
}

/// A perceiver for a recording's frames: the recording is in the
/// apartment's own frame, where its walker place bounds were measured, so
/// its room frame is the identity (vigil-perception `set_room_frame`, ledger
/// N-55).
fn in_the_recordings_frame(mut p: Perceiver) -> Perceiver {
    p.set_room_frame(vigil_perception::RoomFrame::IDENTITY);
    p
}

#[cfg(test)]
mod tests {
    /// The robot-wait check (`--robot-wait`): its true boxes, the overlap
    /// and the gap, the raw and tracks false rules, the tally, the margins
    /// and the verdict with its control per level (`robot_wait_check`,
    /// which `--check` also runs).
    #[test]
    fn the_robot_wait_checks_box_gap_and_false_rules_hold() {
        super::robot_wait_check();
    }

    /// The dock-ghost certificate (RV.3, S-1): a file that is not its SHA is
    /// refused; M1 is found by its sha256s, not by its label; a wrong 79b
    /// place, other recordings or another configuration are refused; M1's
    /// counts at 79b stand in for the comparator's; the exit stays 0 or 3
    /// (`certificate_check`, which `--check` also runs).
    #[test]
    fn the_dock_ghost_certificate_is_checked_and_its_m1_counts_stand_in_for_the_comparators() {
        super::certificate_check();
    }

    /// `--robot-wait`'s new options: `--config` takes RV.3's names, and the
    /// default's name gives the default, as no `--config` does; the
    /// certificate needs its file, a full sha256, 79b at 3.47,0.64 in the
    /// run and `--model-compare`, and is the one control; an `--out` that
    /// exists is refused before anything starts.
    #[test]
    fn the_robot_wait_options_take_rv3s_names_and_the_certificate_and_refuse_an_existing_out() {
        use super::*;
        let run = |v: &[&str]| wait_args(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let base = ["--robot-wait", "--model", "M3=a.onnx", "--model", "M1=b.onnx", "--at", "dock=docked", "--at", "79b=3.47,0.64", "--model-compare", "M3,M1", "r.json"];
        let with = |extra: &[&str]| run(&[&base[..], extra].concat());
        let name = vigil_perception_lab::configs::default_name().expect("the default has a name");
        assert_eq!(with(&["--config", name]).unwrap().config, (name.to_string(), PerceptionConfig::default()));
        assert_eq!(with(&[]).unwrap().config, (name.to_string(), PerceptionConfig::default()));
        assert_eq!(with(&["--config", "companion"]).unwrap().config.1, vigil_perception_lab::configs::by_name("companion").unwrap());
        assert!(with(&["--config", "p0"]).is_err_and(|e| e.contains("not a configuration name")));
        let sha = "ab".repeat(32);
        let cert = format!("79b={sha}");
        let c = with(&["--control-certified", &cert, "--certificate", "diag.json"]).unwrap();
        let got = c.certified.as_ref().map(|x| (x.place.as_str(), x.sha256.as_str(), x.file.clone()));
        assert_eq!((c.control.as_deref(), got), (Some("79b"), Some(("79b", sha.as_str(), PathBuf::from("diag.json")))));
        assert!(with(&["--control-certified", &cert, "--control", "79b", "--certificate", "f"]).is_ok(), "the same control named twice");
        for (extra, why) in [
            (vec!["--control-certified", cert.as_str()], "go together"),
            (vec!["--certificate", "f"], "go together"),
            (vec!["--control-certified", "79b=e8cda223", "--certificate", "f"], "64 lowercase hex"),
            (vec!["--control-certified", "dock=e8cda223", "--certificate", "f"], "only 79b"),
            (vec!["--control-certified", cert.as_str(), "--certificate", "f", "--control", "dock"], "one control"),
            (vec!["--control-certified", cert.as_str(), "--certificate", "f", "--compare", "79b,dock"], "--model-compare"),
        ] {
            assert!(with(&extra).is_err_and(|e| e.contains(why)), "{extra:?}: {why}");
        }
        let moved = [&base[..8], &["79b=3.47,0.65", "--model-compare", "M3,M1", "r.json", "--control-certified", cert.as_str(), "--certificate", "f"][..]].concat();
        assert!(run(&moved).is_err_and(|e| e.contains("is the place certified")), "the run's own 79b elsewhere");
        let alone = [&base[..9], &["r.json", "--control-certified", cert.as_str(), "--certificate", "f"][..]].concat();
        assert!(run(&alone).is_err_and(|e| e.contains("--model-compare")), "no model comparison");
        let existing = format!("{}/Cargo.toml", env!("CARGO_MANIFEST_DIR"));
        assert!(with(&["--out", &existing]).is_err_and(|e| e.contains("exists")));
        assert!(with(&["--out", "/nonexistent-dir/out.json"]).is_ok());
    }

    /// The certificate's pins are the registrations': Part W's eight
    /// recordings and the 79b place as the real-video plan lists them, M1's
    /// sha256s as the leaf retrain registration's models table has them.
    #[test]
    fn the_certificates_pins_are_the_registrations() {
        use super::*;
        let doc = |p: &str| std::fs::read_to_string(format!("{}/../../../docs/results/{p}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let rv = doc("perception_realvideo_preregistration.md");
        for (n, s) in DOCK_RECORDINGS {
            assert!(rv.contains(&format!("apt-{n} {s}")), "apt-{n}");
        }
        assert!(rv.contains(&format!("`--at {CERTIFIED_PLACE}={},{}`", CERTIFIED_AT[0], CERTIFIED_AT[1])));
        assert!(rv.contains(&format!("({}…, {}…)", &M1_SHA256[..8], &M1_SIDECAR_SHA256[..8])));
        let leaf = doc("perception_leaf_retrain_preregistration.md");
        assert!(leaf.contains(&format!("| vigilnet_int8.onnx (0.88 MB) | {M1_SHA256} |")) && leaf.contains(&format!("| vigilnet_int8.json | {M1_SIDECAR_SHA256} |")));
    }

    /// The trace's perceivers: "before" and "after" as without G; with
    /// `--floor-guard` also "g0" and "g1", "after" with G at G0 and at G1 and
    /// in nothing else (the G plan's check T, its Amendment 1, A1.1).
    #[test]
    fn the_trace_adds_g0_and_g1_to_after_only_with_floor_guard() {
        use super::*;
        let names = |c: &[(&'static str, PerceptionConfig)]| c.iter().map(|x| x.0).collect::<Vec<&'static str>>();
        let plain = trace_configs(false);
        assert_eq!(names(&plain), ["before", "after"]);
        assert_eq!((plain[0].1, plain[1].1), (before_config(), PerceptionConfig::default()));
        let g = trace_configs(true);
        assert_eq!(names(&g), ["before", "after", "g0", "g1"]);
        assert_eq!(g[..2], plain[..]);
        for (k, guard) in [(2, FloorGuard::G0), (3, FloorGuard::G1)] {
            assert_eq!(g[k].1.identity.floor_guard, guard);
            assert_eq!(PerceptionConfig { identity: IdentityConfig { floor_guard: FloorGuard::Off, ..g[k].1.identity }, ..g[k].1 }, PerceptionConfig::default());
        }
    }

    /// The tool's perceivers locate the walker in the recording's own frame,
    /// the apartment's (N-55): their room frame is the identity.
    #[test]
    fn the_perceiver_of_a_recording_is_in_the_apartments_own_frame() {
        let p = super::in_the_recordings_frame(vigil_wing::test_support::apartment_perceiver());
        assert_eq!(p.room_frame(), vigil_perception::RoomFrame::IDENTITY);
    }
}
