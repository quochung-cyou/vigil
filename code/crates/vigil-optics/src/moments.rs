//! The moments of an episode recording that tell its story: vigil_render's
//! default stills and the frames the parity and recording tests render.
//! Each is found in the recording's own care events and true states, never
//! typed as a time, so a re-recorded night moves them with it.

use vigil_contract::{EventKind, PersonFrame, Recording, RobotMode, WorldFrame};
use vigil_core::state::{PersonState, Role};

/// A moment: what it shows and the time of its recorded frame, s (the
/// frame's f32 time as its shortest decimal, 63.4 rather than 63.399998,
/// so stills are named and listed as the recording has them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub name: &'static str,
    pub t: f64,
}

/// The middle frame of the resident's first stretch lying in bed, before
/// the first care event that is not a state change.
pub const ASLEEP: &str = "asleep in bed";
/// The first frame, from the first SittingOnBedEdge event on, with the
/// resident truly on the bed edge and the robot out of its dock.
pub const BED_EDGE: &str = "on the bed edge, the robot leaving its dock";
/// The middle frame of the robot's first tow (`RobotState::towing`).
pub const ROBOT_BRINGS_AID: &str = "the robot bringing the walking aid";
/// The middle frame of the resident's first walk with the aid from the
/// first BedExit event on.
pub const WALKING_WITH_AID: &str = "walking with the aid";
/// The frame halfway from the first Fall event to the robot's arrival
/// after it (RobotArrived).
pub const FALLEN: &str = "on the floor, the robot on its way";
/// The frame halfway from that arrival to the robot's breathing result
/// (RobotBreathingCheck).
pub const BREATHING_CHECK: &str = "the robot's breathing check";
/// The frame halfway from the first StaffArrived event to the Resolved
/// after it.
pub const STAFF: &str = "staff with the resident";
/// The first frame from that Resolved on with the resident lying in bed
/// and no staff in the frame.
pub const BACK_IN_BED: &str = "back in bed, staff gone";

/// The recording's moments in time order (`ASLEEP` … `BACK_IN_BED`), those
/// it has: a night without a fall or without staff has fewer, a recording
/// without frames none.
pub fn episode_moments(rec: &Recording) -> Vec<Moment> {
    let frames = &rec.frames;
    let event = |kind: EventKind, from: f64| {
        rec.events
            .iter()
            .find(|e| e.kind == kind && e.t as f64 >= from)
            .map(|e| e.t as f64)
    };
    let halfway = |a: f64, b: f64| crate::frame_at(rec, 0.5 * (a + b)).map(|(i, _)| i);
    let mut found: Vec<(&'static str, Option<usize>)> = Vec::new();

    let first_alert = rec
        .events
        .iter()
        .find(|e| e.kind != EventKind::StateChanged)
        .map_or(f64::INFINITY, |e| e.t as f64);
    let asleep = first_run(frames, 0.0, |f| {
        (f.t as f64) < first_alert && resident_is(f, PersonState::LyingInBed)
    });
    found.push((ASLEEP, asleep.map(middle)));
    if let Some(edge) = event(EventKind::SittingOnBedEdge, 0.0) {
        let leaving = first_run(frames, edge, |f| {
            resident_is(f, PersonState::SittingOnBedEdge) && f.robot.mode != RobotMode::Docked
        });
        found.push((BED_EDGE, leaving.map(|r| r.0)));
    }
    found.push((ROBOT_BRINGS_AID, first_run(frames, 0.0, |f| f.robot.towing.is_some()).map(middle)));
    if let Some(exit) = event(EventKind::BedExit, 0.0) {
        let walk = first_run(frames, exit, |f| resident_is(f, PersonState::WalkingWithAid));
        found.push((WALKING_WITH_AID, walk.map(middle)));
    }
    if let Some(fall) = event(EventKind::Fall, 0.0) {
        if let Some(arrived) = event(EventKind::RobotArrived, fall) {
            found.push((FALLEN, halfway(fall, arrived)));
            if let Some(check) = event(EventKind::RobotBreathingCheck, arrived) {
                found.push((BREATHING_CHECK, halfway(arrived, check)));
            }
        }
    }
    if let Some(staff) = event(EventKind::StaffArrived, 0.0) {
        if let Some(resolved) = event(EventKind::Resolved, staff) {
            found.push((STAFF, halfway(staff, resolved)));
            let back = first_run(frames, resolved, |f| {
                resident_is(f, PersonState::LyingInBed) && !staff_present(f)
            });
            found.push((BACK_IN_BED, back.map(|r| r.0)));
        }
    }
    let mut out: Vec<Moment> = found
        .into_iter()
        .filter_map(|(name, i)| i.map(|i| Moment { name, t: decimal(frames[i].t) }))
        .collect();
    out.sort_by(|a, b| a.t.total_cmp(&b.t));
    out
}

/// The resident as the frame has them, when in it.
fn resident(f: &WorldFrame) -> Option<&PersonFrame> {
    f.people.iter().find(|p| p.role == Role::Resident)
}

fn resident_is(f: &WorldFrame, s: PersonState) -> bool {
    resident(f).is_some_and(|p| p.truth_state == s)
}

fn staff_present(f: &WorldFrame) -> bool {
    f.people.iter().any(|p| p.role == Role::Staff)
}

/// The first run of consecutive frames at or after `from` s for which
/// `keep` holds: (first, last) index.
fn first_run(frames: &[WorldFrame], from: f64, keep: impl Fn(&WorldFrame) -> bool) -> Option<(usize, usize)> {
    let start = frames.iter().position(|f| f.t as f64 >= from && keep(f))?;
    let len = frames[start..].iter().take_while(|f| keep(f)).count();
    Some((start, start + len - 1))
}

fn middle((first, last): (usize, usize)) -> usize {
    first + (last - first) / 2
}

/// An f32 time as the f64 of its shortest decimal (Display round-trips f32).
fn decimal(t: f32) -> f64 {
    t.to_string().parse().unwrap_or(t as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::fixtures;

    fn on_floor(s: PersonState) -> bool {
        matches!(s, PersonState::LyingOnFloor | PersonState::SittingOnFloor)
    }

    /// On apartment 1's night the moments it has are there, in story order,
    /// and each frame shows what it is named for. The night (the fixture,
    /// recorded at phase C's data commit) has six: the robot no longer brings
    /// the walker (walker delivery descoped on 2026-11-15), so no tow; the
    /// carer arrives (243.2 s, called by the 191.1 s WalkingWithoutAid alert)
    /// before the fall (334.3 s), so the staff moment, halfway to the Resolved
    /// at 422.4 s, comes first; with the carer there the robot's breathing
    /// check gives no result event; and the robot leaves its dock only for the
    /// fall response, so the bed-edge moment and the walk with the aid are
    /// the way back to bed.
    #[test]
    fn the_apartment_night_has_every_moment_showing_its_name() {
        let path = fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::APARTMENT_NIGHT);
        let rec = fixtures::read_recording(&path).unwrap();
        let moments = episode_moments(&rec);
        let names: Vec<_> = moments.iter().map(|m| m.name).collect();
        assert_eq!(names, [ASLEEP, STAFF, FALLEN, WALKING_WITH_AID, BED_EDGE, BACK_IN_BED], "{moments:?}");
        for m in &moments {
            let (_, f) = crate::frame_at(&rec, m.t).unwrap();
            assert_eq!(f.t, m.t as f32, "a moment is a recorded frame");
            let state = resident(f).map(|p| p.truth_state);
            let staff = staff_present(f);
            eprintln!("{}: {:>6.1} s {}", rec.meta.id, m.t, m.name);
            let ok = match m.name {
                ASLEEP => state == Some(PersonState::LyingInBed) && f.robot.mode == RobotMode::Docked,
                BED_EDGE => state == Some(PersonState::SittingOnBedEdge) && f.robot.mode != RobotMode::Docked,
                ROBOT_BRINGS_AID => f.robot.towing.is_some(),
                WALKING_WITH_AID => state == Some(PersonState::WalkingWithAid),
                FALLEN | BREATHING_CHECK => state.is_some_and(on_floor) && f.robot.mode == RobotMode::Responding,
                STAFF => staff,
                BACK_IN_BED => state == Some(PersonState::LyingInBed) && !staff,
                _ => false,
            };
            assert!(ok, "{} at {:.1} s: resident {state:?}, robot {:?}, staff present {staff}", m.name, m.t, f.robot.mode);
        }
    }
}
