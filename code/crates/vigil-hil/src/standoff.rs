//! The fall response's standoff on recorded nights, before and after the room
//! node's body axis reaches the robot (`ViewMsg::resident_head_pos`): how
//! often the robot would say that its head radar may not follow awake
//! breathing (vigil-robot `RADAR_SHARE_NOTE`).
//!
//! At every sampled camera frame in which the recorded resident is truly on
//! the floor (the perception file's truth picks the frames: scoring only, the
//! product never sees it), a fresh robot node, set up and commissioned as
//! `World::new` does it, gets a fall alert and one control tick from its dock
//! with what the room node perceived of the person there (`person_at`,
//! whatever role it gave them), and the walking aid where the room node last
//! put it. Its reply is read (`Dispatch`): whether it set off, said the
//! share note or that it cannot reach them, and the share of the chest's
//! motion along the head radar's line from the standoff it planned.
//!
//! The tick's head, one run per `HeadSource`:
//! - `None`: no head, the robot as before the field;
//! - `RoomNode`: the room node's (`vigil_perception::lying_head_position` of
//!   the person as perceived: only when perceived lying on the floor);
//! - `AsIfLying`: the same head, as if the person had been perceived lying on
//!   the floor whatever posture they were given (a diagnostic of that posture
//!   gate, not a product path);
//! - `TrueAxis`: the true body axis (the recording's yaw, pelvis to head) from
//!   the perceived position, on frames of the resident truly lying (a
//!   diagnostic, not a product path).
//!
//! Also counted, as recorded: the robot's own fall dispatches and share notes
//! in the recording's events. Open loop and from the dock: the node's
//! commands move nothing, and each frame is a dispatch of its own. Only
//! apartment 1's commissioning is wired (`resim::apartment_1`, the site's
//! origin); another apartment's floor frames are counted, not evaluated. The
//! recording's floor plan must be that apartment's, and the head's
//! calibration (the room camera's, from the recording's sensors) must put the
//! hips of every person seen on the floor where the room node did.

use crate::resim;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use vigil_contract::{CareEvent, DeviceMapReply, PerceivedPerson, PerceivedPosture, PerceptionFrame, PerceptionRecording, Recording, SensorKind, STAFF_APP};
use vigil_core::care::{EventKind, Severity};
use vigil_core::state::PersonState;
use vigil_nodes::msg::{AlertMsg, CommissionState, CommissionedMsg, MonoS, RobotRep, RobotReq, ViewMsg};
use vigil_nodes::node::Node;
use vigil_nodes::robot::RobotNode;
use vigil_perception::{Calibration, RoomContext};
use vigil_robot::mission::{body_axis, chest_radial_share, lying_chest, CHEST_FROM_PELVIS_M, DISPATCHED_EVENT, FALL_ERRAND_START, KEEP_OUT_NO_ROUTE, NO_STANDOFF, RADAR_SHARE_NOTE};
use vigil_world::apartment::Apartment;
use vigil_world::site_frame::SiteFrame;

/// The person the room node saw at the fallen resident is the one it placed
/// nearest their true position, within this, m [D: twice the room node's
/// largest error placing a person on the floor in docs/ROBOT_SENSORS.md's
/// table (p99 0.46 m), and under the 1.38 m from her at which apt-1's carer
/// knelt on the home night phase C committed in bd407d7f (that commit's
/// fixtures/recordings/wing_night_apt-1: in 620 of the 660 recorded frames
/// she was on the floor the carer was within 1.4 m of her; within 1.0 m in
/// 8, the last 8 (t 398.3 to 399.0 s), when the carer had come back to
/// 0.80 m of her just before she stood up;
/// `vigil_hil carer-distance --within 1.4 1.0`)].
pub const SEEN_WITHIN_M: f32 = 1.0;

/// The head the `TrueAxis` run sends, along the true axis from the perceived
/// position, m: any length from `MIN_BODY_AXIS_M` on gives the same axis.
const TRUE_AXIS_HEAD_M: f32 = 0.7;

/// Where a replayed tick's `resident_head_pos` comes from (see the module).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeadSource {
    None,
    RoomNode,
    AsIfLying,
    TrueAxis,
}

pub const HEAD_SOURCES: [HeadSource; 4] = [HeadSource::None, HeadSource::RoomNode, HeadSource::AsIfLying, HeadSource::TrueAxis];

/// What one dispatch from the dock did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Dispatch {
    pub set_off: bool,
    /// It said its head radar may not follow awake breathing (`RADAR_SHARE_NOTE`).
    pub share_note: bool,
    /// It said it cannot reach the resident (`NO_STANDOFF`, `KEEP_OUT_NO_ROUTE`).
    pub cannot_reach: bool,
    /// The chest's share along the head radar's line from the planned
    /// standoff, the chest taken as the mission takes it (`lying_chest`).
    pub share: Option<f32>,
    /// The mission had a body axis (`body_axis` of the tick's head).
    pub axis: bool,
    /// The planned standoff (the route's last point, site frame) and its
    /// distance on the floor plan from the chest as the mission takes it, m.
    pub goal: Option<[f32; 2]>,
    pub chest_m: Option<f32>,
    /// Its distance from the resident's true chest (`CHEST_FROM_PELVIS_M`
    /// along the recording's yaw from their position), when the recording
    /// has them lying on the floor (`night`; scoring only), m.
    pub true_chest_m: Option<f32>,
}

/// A fresh robot node, set up and commissioned as `World::new` does it
/// (`robot_setup` in `site`, then `reply`), gets a fall alert and the control
/// tick `view` from its commissioned dock; what it did.
pub fn dispatch_from_dock(apt: &Apartment, site: &SiteFrame, reply: &DeviceMapReply, view: ViewMsg) -> io::Result<Dispatch> {
    let mut node = RobotNode::default();
    match node.handle(RobotReq::Setup(vigil_world::world::robot_setup(apt, site))) {
        RobotRep::Configured => {}
        other => return Err(io::Error::other(format!("robot setup: {other:?}"))),
    }
    match node.handle(RobotReq::Commissioned(CommissionedMsg::from_reply(reply))) {
        RobotRep::Commissioned(CommissionState::Applied { .. }) => {}
        other => return Err(io::Error::other(format!("robot commissioned: {other:?}"))),
    }
    let fall = AlertMsg { t: MonoS::from_f32(view.t), kind: EventKind::Fall, severity: Severity::Alarm, message: "On the floor: possible fall".into(), state: Some(PersonState::LyingOnFloor) };
    match node.handle(RobotReq::Alert(fall)) {
        RobotRep::Ack => {}
        other => return Err(io::Error::other(format!("robot alert: {other:?}"))),
    }
    let tick = match node.handle(RobotReq::Tick(view)) {
        RobotRep::Tick(t) => t,
        other => return Err(io::Error::other(format!("robot tick: {other:?}"))),
    };
    let said = |prefix: &str| tick.events.iter().any(|e| e.2.starts_with(prefix));
    let set_off = tick.events.iter().any(|e| e.0 == DISPATCHED_EVENT && e.2 == FALL_ERRAND_START);
    let axis = body_axis(view.resident_pos, view.resident_head_pos);
    let neck = vigil_robot::BodyTargets::responding().neck_m;
    let goal = tick.path.last().copied().filter(|_| set_off);
    let chest = lying_chest(view.resident_pos, axis);
    let share = goal.map(|g| chest_radial_share(g, chest, neck));
    let chest_m = goal.map(|g| (g[0] - chest[0]).hypot(g[1] - chest[1]));
    Ok(Dispatch { set_off, share_note: said(RADAR_SHARE_NOTE), cannot_reach: said(NO_STANDOFF) || said(KEEP_OUT_NO_ROUTE), share, axis: axis.is_some(), goal, chest_m, true_chest_m: None })
}

/// Least, median and most of `xs` (None when empty).
pub fn spread(mut xs: Vec<f32>) -> Option<[f32; 3]> {
    xs.sort_by(f32::total_cmp);
    Some([*xs.first()?, xs[xs.len() / 2], *xs.last()?])
}

/// The person the room node saw at `truth` in `frame`: of those it placed,
/// the nearest to it within `SEEN_WITHIN_M`, whatever role it gave them.
pub fn person_at(frame: &PerceptionFrame, truth: [f32; 2]) -> Option<&PerceivedPerson> {
    let d = |p: &PerceivedPerson| p.position.map(|q| (q[0] - truth[0]).hypot(q[1] - truth[1]));
    frame.people.iter().filter(|p| d(p).is_some_and(|d| d <= SEEN_WITHIN_M)).min_by(|a, b| d(a).unwrap_or(f32::INFINITY).total_cmp(&d(b).unwrap_or(f32::INFINITY)))
}

/// Whether a carer is with the resident at `t` as the staff app has told the
/// product (the World's `staff_present`): their last applied arrival or
/// resolution at or before `t` is an arrival.
pub fn staff_present(events: &[CareEvent], t: f32) -> bool {
    events
        .iter()
        .filter(|e| e.source == STAFF_APP && e.t <= t && matches!(e.kind, EventKind::StaffArrived | EventKind::Resolved))
        .last()
        .is_some_and(|e| e.kind == EventKind::StaffArrived)
}

/// The head a replayed tick sends for `person`, seen at the resident whose
/// truth is `(truth state, yaw)` (see `HeadSource`).
pub fn head_of(source: HeadSource, calib: &Calibration, person: &PerceivedPerson, truth: (PersonState, f32)) -> Option<[f32; 2]> {
    match source {
        HeadSource::None => None,
        HeadSource::RoomNode => vigil_perception::lying_head_position(calib, person),
        HeadSource::AsIfLying => vigil_perception::lying_head_position(calib, &PerceivedPerson { posture: PerceivedPosture::LyingOnFloor, ..person.clone() }),
        HeadSource::TrueAxis => {
            let p = person.position?;
            (truth.0 == PersonState::LyingOnFloor).then(|| [p[0] + TRUE_AXIS_HEAD_M * truth.1.cos(), p[1] + TRUE_AXIS_HEAD_M * truth.1.sin()])
        }
    }
}

/// One `HeadSource`'s dispatches over a night.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VariantTally {
    pub head: HeadSource,
    pub dispatches: usize,
    /// Of them: the mission had a body axis; it set off; it said the share note; it said it cannot reach them.
    pub with_axis: usize,
    pub set_off: usize,
    pub share_notes: usize,
    pub cannot_reach: usize,
    /// The planned shares of those that set off: least, median, most.
    pub share_min: Option<f32>,
    pub share_median: Option<f32>,
    pub share_max: Option<f32>,
    /// The planned standoffs' distances from the chest as the mission takes
    /// it, and from the true chest (`Dispatch`): least, median, most, m.
    pub chest_m: Option<[f32; 3]>,
    pub true_chest_m: Option<[f32; 3]>,
}

impl VariantTally {
    fn of(head: HeadSource, ds: &[Dispatch]) -> Self {
        let shares = spread(ds.iter().filter_map(|d| d.share).collect());
        VariantTally {
            head,
            dispatches: ds.len(),
            with_axis: ds.iter().filter(|d| d.axis).count(),
            set_off: ds.iter().filter(|d| d.set_off).count(),
            share_notes: ds.iter().filter(|d| d.share_note).count(),
            cannot_reach: ds.iter().filter(|d| d.cannot_reach).count(),
            share_min: shares.map(|s| s[0]),
            share_median: shares.map(|s| s[1]),
            share_max: shares.map(|s| s[2]),
            chest_m: spread(ds.iter().filter_map(|d| d.chest_m).collect()),
            true_chest_m: spread(ds.iter().filter_map(|d| d.true_chest_m).collect()),
        }
    }
}

/// One apartment recording's replay.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NightStandoff {
    pub recording: String,
    pub apartment: String,
    /// In the recording's events: the robot's fall dispatches and its share notes.
    pub recorded_set_off: usize,
    pub recorded_share_notes: usize,
    /// Perception frames with the resident truly on the floor (lying or sitting).
    pub floor_frames: usize,
    /// Apartment 1's commissioning is wired for this recording's apartment.
    pub wired: bool,
    /// Floor frames sampled (every `every`-th), with a person the room node
    /// placed there (`person_at`), and with a walking-aid estimate so far:
    /// the dispatches each run made.
    pub sampled: usize,
    pub seen: usize,
    pub dispatches: usize,
    /// How the room node saw the person there: "role posture", frames.
    pub seen_as: Vec<(String, usize)>,
    /// Seen people on the floor with both hips sure whose position the
    /// replay's calibration reproduced, and the largest difference, m.
    pub calibration_checked: usize,
    pub calibration_max_m: f32,
    pub variants: Vec<VariantTally>,
}

/// Largest difference between the room node's position of a person on the
/// floor and their sure hips back-projected through the replay's calibration
/// onto the posture's torso plane, m, before the replay refuses [D: a
/// centimetre: the same function on the same pixels differs only by rounding].
const CALIBRATION_TOLERANCE_M: f32 = 0.01;

/// Replay `rec` (an apartment's night, its own frame) with its perception
/// file, at every `every`-th floor frame (see the module).
pub fn night(rec: &Recording, perception: &PerceptionRecording, every: usize) -> io::Result<NightStandoff> {
    let apartment = rec.meta.apartment.as_ref().map_or(resim::APARTMENT.to_string(), |a| a.id.clone());
    let robot = |e: &&CareEvent| e.source.starts_with("robot");
    let mut out = NightStandoff {
        recording: rec.meta.id.clone(),
        apartment: apartment.clone(),
        recorded_set_off: rec.events.iter().filter(robot).filter(|e| e.message == FALL_ERRAND_START).count(),
        recorded_share_notes: rec.events.iter().filter(robot).filter(|e| e.message.starts_with(RADAR_SHARE_NOTE)).count(),
        ..NightStandoff::default()
    };
    let on_floor = |f: &&PerceptionFrame| matches!(f.truth_state, Some(PersonState::LyingOnFloor | PersonState::SittingOnFloor));
    let floor: Vec<usize> = (0..perception.frames.len()).filter(|&k| on_floor(&&perception.frames[k])).collect();
    out.floor_frames = floor.len();
    out.wired = apartment == resim::APARTMENT;
    if !out.wired || floor.is_empty() {
        return Ok(out);
    }
    let (apt, site, reply) = resim::apartment_1();
    if rec.layout != apt.layout {
        return Err(io::Error::other(format!("{}: its floor plan is not apartment 1's as this build makes it", rec.meta.id)));
    }
    vigil_world::world::check_floor_plan(&site, &apt.layout, &apartment, &reply).map_err(io::Error::other)?;
    let spec = rec.sensors.iter().find(|s| s.kind == SensorKind::CeilingCamera).ok_or_else(|| io::Error::other(format!("{}: no ceiling camera", rec.meta.id)))?;
    let calib = vigil_world::camera_node::calibration_of(spec);
    // The room from the recording's floor plan; only the torso planes of the floor postures are
    // read from it (their heights do not depend on the bed).
    let room = RoomContext::from_layout(&rec.layout, apt.places.standing_at_bed, apt.places.mattress_m);
    let rid = rec.residents.first().map_or(resim::RESIDENT, |r| r.id.as_str());
    let mut runs: Vec<Vec<Dispatch>> = vec![Vec::new(); HEAD_SOURCES.len()];
    let mut seen_as: Vec<(String, usize)> = Vec::new();
    let mut walker: Option<([f32; 2], f32)> = None;
    let mut next = 0;
    for (n, &k) in floor.iter().enumerate() {
        // The aid where the room node last put it, with its bound (unbounded when none was stated, as the World takes it).
        for f in &perception.frames[next..=k] {
            if let Some(w) = f.walker.as_ref().and_then(|w| w.position.map(|p| (p, w.position_error_m.unwrap_or(f32::INFINITY)))) {
                walker = Some(w);
            }
        }
        next = k + 1;
        if n % every.max(1) != 0 {
            continue;
        }
        out.sampled += 1;
        let frame = &perception.frames[k];
        let Some(truth) = rec.frames.iter().min_by(|a, b| (a.t - frame.t).abs().total_cmp(&(b.t - frame.t).abs())).and_then(|f| f.people.iter().find(|p| p.id == rid)) else { continue };
        let Some(person) = person_at(frame, truth.position) else { continue };
        let Some(pos) = person.position else { continue };
        out.seen += 1;
        let label = format!("{:?} {:?}", person.role, person.posture);
        match seen_as.iter_mut().find(|s| s.0 == label) {
            Some(s) => s.1 += 1,
            None => seen_as.push((label, 1)),
        }
        let hip = |k: usize| person.keypoints.get(k).copied().unwrap_or([0.0; 3]);
        let (lh, rh) = (hip(8), hip(9));
        if person.posture.on_floor() && lh[2] > 0.5 && rh[2] > 0.5 {
            let z = room.torso_height_m(person.posture);
            let q = calib.plane_point(((lh[0] + rh[0]) / 2.0) as f64, ((lh[1] + rh[1]) / 2.0) as f64, z).ok_or_else(|| io::Error::other("hips off the floor's side of the lens"))?;
            let e = (q[0] - pos[0]).hypot(q[1] - pos[1]);
            if e > CALIBRATION_TOLERANCE_M {
                return Err(io::Error::other(format!("{} t {:.1}: the calibration puts the hips {e:.3} m from the room node's position", rec.meta.id, frame.t)));
            }
            out.calibration_checked += 1;
            out.calibration_max_m = out.calibration_max_m.max(e);
        }
        let Some((walker_pos, walker_bound_m)) = walker else { continue };
        out.dispatches += 1;
        // The true chest, scoring only: the recording's resident lying on the floor, their chest along their yaw.
        let true_chest = (truth.truth_state == PersonState::LyingOnFloor).then(|| site.to_site([truth.position[0] + CHEST_FROM_PELVIS_M * truth.yaw_rad.cos(), truth.position[1] + CHEST_FROM_PELVIS_M * truth.yaw_rad.sin()]));
        for (run, &source) in runs.iter_mut().zip(HEAD_SOURCES.iter()) {
            let view = ViewMsg {
                t: frame.t,
                resident_pos: site.to_site(pos),
                resident_state: Some(truth.truth_state),
                walker_pos: site.to_site(walker_pos),
                walker_bound_m,
                staff_present: staff_present(&rec.events, frame.t),
                resident_head_pos: head_of(source, &calib, person, (truth.truth_state, truth.yaw_rad)).map(|h| site.to_site(h)),
            };
            let mut d = dispatch_from_dock(&apt, &site, &reply, view)?;
            d.true_chest_m = d.goal.zip(true_chest).map(|(g, c)| (g[0] - c[0]).hypot(g[1] - c[1]));
            run.push(d);
        }
    }
    out.seen_as = seen_as;
    out.variants = HEAD_SOURCES.iter().zip(&runs).map(|(&h, ds)| VariantTally::of(h, ds)).collect();
    Ok(out)
}

/// Whether `name` is an apartment's world recording (`<id>_apt-<n>.json`,
/// plain or gzip), not its perception or timing file.
pub fn is_apartment_recording(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".json.gz").or_else(|| name.strip_suffix(".json")) else { return false };
    stem.rsplit_once("_apt-").is_some_and(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// The apartment recordings in `dir`, by name.
pub fn apartment_recordings(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(is_apartment_recording))
        .collect();
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::PerceivedObject;
    use vigil_core::state::Role;
    use vigil_robot::mission::max_radial_share;

    fn person(role: Role, at: Option<[f32; 2]>) -> PerceivedPerson {
        PerceivedPerson {
            track_id: 1,
            role,
            bbox_px: [0.0; 4],
            area_px: 0,
            keypoints: vec![[0.0, 0.0, 0.0]; 14],
            posture: PerceivedPosture::SittingOnFloor,
            posture_confidence: 0.9,
            position: at,
            with_aid: false,
        }
    }

    /// The person nearest the truth within `SEEN_WITHIN_M` is the one, the
    /// carer included; nobody that near, or nobody placed: none.
    #[test]
    fn the_person_seen_at_the_fallen_resident_is_the_nearest_whatever_their_role() {
        let frame = PerceptionFrame {
            t: 340.0,
            people: vec![person(Role::Resident, Some([4.12, 2.14])), person(Role::Staff, Some([4.0, 4.06])), person(Role::Staff, None)],
            walker: Some(PerceivedObject { bbox_px: [0.0; 4], area_px: 0, position: Some([3.0, 1.0]), position_error_m: None }),
            robot: None,
            resident_state: PersonState::Walking,
            resident_confidence: 0.9,
            truth_state: Some(PersonState::LyingOnFloor),
        };
        assert_eq!(person_at(&frame, [4.33, 3.83]).and_then(|p| p.position), Some([4.0, 4.06]));
        assert_eq!(person_at(&frame, [1.0, 1.0]), None);
    }

    /// The staff app's last applied arrival or resolution says whether a carer is there.
    #[test]
    fn a_carer_is_there_from_their_arrival_to_the_resolution() {
        let ev = |t: f32, kind: EventKind, source: &str| CareEvent { t, kind, severity: Severity::Info, resident_id: "resident-1".into(), source: source.into(), message: String::new(), state: None };
        let events = vec![ev(209.0, EventKind::StaffAcknowledged, STAFF_APP), ev(243.0, EventKind::StaffArrived, STAFF_APP), ev(300.0, EventKind::StaffArrived, "ceiling-node-1"), ev(421.0, EventKind::Resolved, STAFF_APP)];
        assert!(!staff_present(&events, 242.0) && staff_present(&events, 243.0) && staff_present(&events, 420.0) && !staff_present(&events, 421.0));
    }

    #[test]
    fn apartment_recordings_are_told_from_their_perception_and_timing_files() {
        for name in ["wing_night_apt-1.json", "wing_routine_d05_0220_600s_apt-8.json.gz"] {
            assert!(is_apartment_recording(name), "{name}");
        }
        for name in ["wing_night.json", "wing_night_apt-1_perception.json", "wing_night_apt-1_perception_timing.json", "manifest.json", "wing_night_apt-.json"] {
            assert!(!is_apartment_recording(name), "{name}");
        }
    }

    /// Apartment 1 commissioned as the World does it, a resident lying where
    /// its resident fell on the showcase night (vigil-wing
    /// tests/fall_response_detail.rs `FELL_AT`): without a head the robot sets
    /// off for the 0.6 m circle and says the reported position's share; with
    /// the true body axis it sets off for the circle too, off the body's line,
    /// with the chest's lower share, short of the limit's distance, and says
    /// that share. Each dispatch names its planned standoff and the chest's
    /// distance from it.
    #[test]
    fn apartment_1s_robot_plans_its_standoff_by_the_body_axis_when_it_has_one() {
        let (apt, site, reply) = resim::apartment_1();
        let (at, yaw) = ([3.613f32, 2.560], -1.212f32);
        let view = |head: Option<[f32; 2]>| ViewMsg {
            t: 10.0,
            resident_pos: site.to_site(at),
            resident_state: Some(PersonState::LyingOnFloor),
            walker_pos: site.to_site(apt.places.walker_start),
            walker_bound_m: 0.334,
            staff_present: false,
            resident_head_pos: head.map(|h| site.to_site(h)),
        };
        let before = dispatch_from_dock(&apt, &site, &reply, view(None)).unwrap();
        assert!(before.set_off && before.share_note && !before.axis, "{before:?}");
        assert!(before.share.is_some_and(|s| (s - 0.61).abs() < 0.01), "{before:?}");
        let to = |d: &Dispatch, p: [f32; 2]| d.goal.map(|g| (g[0] - p[0]).hypot(g[1] - p[1]));
        assert!(before.chest_m.is_some_and(|c| (c - 0.6).abs() < 1e-3) && before.chest_m == to(&before, site.to_site(at)), "{before:?}");
        let head = [at[0] + 0.7 * yaw.cos(), at[1] + 0.7 * yaw.sin()];
        let after = dispatch_from_dock(&apt, &site, &reply, view(Some(head))).unwrap();
        let max = max_radial_share(&vigil_core::radar::head_radar_config());
        assert!(after.set_off && after.share_note && after.axis && after.share.is_some_and(|s| s > max && s < 0.6), "{after:?}");
        let goal = after.goal.expect("a planned standoff");
        let (ra, ax) = (site.to_site(at), vigil_robot::mission::body_axis(site.to_site(at), Some(site.to_site(head))).expect("an axis"));
        assert!(((goal[0] - ra[0]).hypot(goal[1] - ra[1]) - 0.6).abs() < 1e-3 && vigil_robot::mission::clear_of_the_body(goal, ra, ax), "{after:?}");
        let neck = vigil_robot::BodyTargets::responding().neck_m;
        let chest = site.to_site([at[0] + CHEST_FROM_PELVIS_M * yaw.cos(), at[1] + CHEST_FROM_PELVIS_M * yaw.sin()]);
        let c = after.chest_m.expect("a planned standoff");
        assert!(c < vigil_robot::mission::chest_distance_for_share(max, neck) && (c - to(&after, chest).unwrap()).abs() < 1e-3, "{after:?}");
        assert_eq!((before.true_chest_m, after.true_chest_m), (None, None), "only `night` knows the truth");
    }
}
