//! Resident 1's robot over the day.
//!
//! 02:10-02:17 are the episode's simulated modes (vigil-robot missions on
//! vigil-world physics). The rest is a schedule [D], not simulated motion:
//! docked and charging, two companion rounds in the day, night mode from
//! 21:00. On a companion round the robot drives to its waiting place (its
//! mission's first, `wait_point`) and waits there; it does not go to the
//! resident's seat or bedside. Drive times are planned path lengths
//! (vigil-nav A*) at the robot's room speed limit plus a manoeuvring
//! allowance.

use crate::episode::Episode;
use crate::grid_search::{first_path, ladder};
use crate::places::{robot_clearances_m, FloorPlan, Place};
use crate::timeline::{at, hm, Span, DAY_S};
use vigil_contract::{RobotActivity, RobotMode};
use vigil_core::state::PersonState;
use vigil_nav::geom::path_length;
use vigil_world::apartment::Apartment;

/// A companion round: earliest start, time at the robot's waiting place,
/// note [D].
struct Round {
    earliest_s: u32,
    wait_s: u32,
    note: &'static str,
}

const ROUNDS: [Round; 2] = [
    Round {
        earliest_s: hm(10, 30),
        wait_s: 3 * 60,
        note: "Companion round: reminder: drink water",
    },
    Round {
        earliest_s: hm(15, 30),
        wait_s: 20 * 60,
        note: "Companion round: video call with family",
    },
];
/// Turning, undocking and docking allowance per drive, seconds [D].
const MANOEUVRE_S: f32 = 10.0;
/// Search step for a time when the resident is seated, seconds.
const SLOT_STEP_S: u32 = 60;

/// The labels of the modes in the episode's recording. FetchingAid and
/// AtBedside are recorded-only values (vigil-core `RobotMode`): nothing
/// produces them since walker delivery was descoped on 2026-11-15
/// (docs/results/walker_delivery_descoped.md), and their arms label a night
/// recorded before then (REC-01 allows them only as match arms).
fn note_for_episode(mode: RobotMode) -> &'static str {
    match mode {
        RobotMode::Docked => "Docked, night watch",
        RobotMode::FetchingAid => "Night: bringing the walker to the bedside (it was out of reach)",
        RobotMode::AtBedside => "Walker at the bedside, amber path light on",
        RobotMode::Navigating => "Moving aside to the wait point",
        RobotMode::Waiting => "Waiting by the wall, path light on",
        RobotMode::Responding => "Fall response: head-radar breathing check",
        RobotMode::Returning => "Staff with the resident; returning to the dock",
    }
}

struct Cursor {
    now: f64,
    out: Vec<RobotActivity>,
    resident_id: String,
}

impl Cursor {
    fn push(&mut self, mode: RobotMode, end_s: f64, note: &str) {
        if end_s > self.now {
            self.out.push(RobotActivity {
                start_s: self.now as f32,
                end_s: end_s as f32,
                mode,
                resident_id: self.resident_id.clone(),
                note: note.into(),
            });
            self.now = end_s;
        }
    }
}

/// Where the robot waits on a companion round in apartment `apartment_id`
/// (`apt`, as the World builds it for the resident): the robot's first waiting
/// place there, its mission's own (vigil-world `world::first_waiting_place`,
/// set up and commissioned as the World does it: the apartment's reply from
/// the committed file, in the site frame its confirmed floor plan places it
/// in, `site_frame::placement_from_reply`). Err when the apartment's
/// placement cannot be taken from its floor plan, or when the mission finds
/// no waiting place clear of the resident's routes and seen whole by the
/// room camera: the day refuses rather than put the robot anywhere else.
pub fn wait_point(apt: &Apartment, apartment_id: &str) -> Result<[f32; 2], String> {
    let reply = vigil_world::world::commissioning_reply(&vigil_world::WorldConfig::default(), apartment_id);
    let site = vigil_world::site_frame::SiteFrame::new(vigil_world::site_frame::placement_from_reply(&apt.layout, apartment_id, &reply)?)?;
    refuse_none(apartment_id, vigil_world::world::first_waiting_place(apt, &site, &reply))
}

/// `wait_point`'s refusal: `place`, or an error naming the apartment.
fn refuse_none(apartment_id: &str, place: Option<[f32; 2]>) -> Result<[f32; 2], String> {
    place.ok_or_else(|| {
        format!(
            "{apartment_id}: the robot's mission found no waiting place clear of the resident's routes and seen whole by the room camera, so the scripted day has nowhere for its companion rounds"
        )
    })
}

/// One-way drive time from the dock to the robot's waiting place `wait`,
/// seconds, on the floor plan's robot clearances (`robot_clearances_m`);
/// None if the robot cannot get there.
fn wait_drive_s(apt: &Apartment, fp: &FloorPlan, wait: [f32; 2], speed_m_s: f32) -> Option<f64> {
    let maps = ladder(&apt.map, &robot_clearances_m());
    let (path, _) = first_path(&maps, fp.spot(Place::RobotDock), wait)?;
    Some((path_length(&path) / speed_m_s + MANOEUVRE_S).round() as f64)
}

/// First start >= `from` when the resident sits awake in a chair, in one
/// room, for the whole time the robot waits at its waiting place: from
/// `drive_s` after the start, `wait_s` long.
fn find_slot(spans: &[Span], from: u32, wait_s: u32, drive_s: f64) -> Option<f64> {
    (from..DAY_S).step_by(SLOT_STEP_S as usize).find_map(|t| {
        let room = at(spans, t as f64).act.room;
        let (a, b) = (t as f64 + drive_s, t as f64 + drive_s + wait_s as f64);
        let ok = spans
            .iter()
            .filter(|s| s.end_s > a && s.start_s < b)
            .all(|s| s.act.state == PersonState::SittingInChair && !s.act.asleep && s.act.room == room);
        ok.then_some(t as f64)
    })
}

/// The companion rounds: for each, docked until its start, the drive to the
/// waiting place (`wait_point`), the wait there (Waiting, with the round's
/// note) and the drive back. `drive_s`: one way (`wait_drive_s`).
fn companion_rounds(c: &mut Cursor, spans: &[Span], drive_s: f64) {
    let mut earliest = 0;
    for r in &ROUNDS {
        let from = r.earliest_s.max(earliest);
        let Some(start) = find_slot(spans, from, r.wait_s, drive_s) else {
            continue;
        };
        c.push(RobotMode::Docked, start, "Docked, charging");
        c.push(RobotMode::Navigating, start + drive_s, "Driving to its waiting place");
        c.push(RobotMode::Waiting, c.now + r.wait_s as f64, r.note);
        c.push(RobotMode::Returning, c.now + drive_s, "Back to the dock");
        earliest = c.now.ceil() as u32;
    }
}

/// The robot's day. `spans` is resident 1's merged timeline; `apt` and `fp`
/// the apartment and its floor plan.
pub fn day(ep: &Episode, spans: &[Span], apt: &Apartment, fp: &FloorPlan, resident_id: &str) -> Vec<RobotActivity> {
    let speed = vigil_world::devices::robot_spec().max_speed_room_m_s;
    // The resident's night window as their room node is provisioned.
    let resident = crate::residents::roster().into_iter().find(|p| p.id() == resident_id).expect("the robot's resident is on the roster");
    let night_mode_s = crate::care::config(&resident).night_start_s as f64;
    // The waiting place in the resident's apartment as the World builds it (vigil-world `World::new`).
    let own = vigil_world::apartment::build_for(resident.uses_walking_aid);
    let wait = wait_point(&own, &format!("apt-{}", resident.number)).unwrap_or_else(|e| panic!("{e}"));
    let drive = wait_drive_s(apt, fp, wait, speed)
        .unwrap_or_else(|| panic!("the robot cannot drive from its dock to its waiting place {wait:?}"));
    let mut c = Cursor {
        now: 0.0,
        out: Vec::new(),
        resident_id: resident_id.into(),
    };
    c.push(
        RobotMode::Docked,
        ep.start_s,
        "Docked and charging, night watch",
    );
    for m in &ep.robot {
        c.now = m.start_s;
        c.push(m.mode, m.end_s, note_for_episode(m.mode));
    }
    companion_rounds(&mut c, spans, drive);
    c.push(RobotMode::Docked, night_mode_s, "Docked, charging");
    c.push(RobotMode::Docked, DAY_S as f64, "Docked, night mode");
    c.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::{Act, Room};

    /// The waiting place is the mission's first, and the robot reaches it
    /// from its dock in the standard apartment.
    #[test]
    fn the_robot_drives_from_its_dock_to_its_first_waiting_place() {
        let apt = vigil_world::apartment::build_for(true);
        let wait = wait_point(&apt, "apt-1").expect("apt-1's mission has a waiting place");
        // apt-1 is placed at the site's origin, unturned (its confirmed floor plan says so).
        let reply = vigil_world::world::commissioning_reply(&vigil_world::WorldConfig::default(), "apt-1");
        let site = vigil_world::site_frame::SiteFrame::new(vigil_world::site_frame::Placement::identity()).unwrap();
        assert_eq!(Some(wait), vigil_world::world::first_waiting_place(&apt, &site, &reply));
        let fp = FloorPlan::new(&vigil_world::apartment::build());
        let speed = vigil_world::devices::robot_spec().max_speed_room_m_s;
        let drive = wait_drive_s(&apt, &fp, wait, speed).expect("the dock reaches the waiting place");
        assert!(drive > MANOEUVRE_S as f64, "{drive} s");
    }

    /// No waiting place from the mission: the day refuses, naming the
    /// apartment, and never falls back to another point.
    #[test]
    fn no_waiting_place_refuses_the_day_by_name() {
        let e = refuse_none("apt-1", None).expect_err("no fallback");
        assert!(e.starts_with("apt-1: ") && e.contains("found no waiting place"), "{e}");
        assert_eq!(refuse_none("apt-1", Some([3.76, 2.08])), Ok([3.76, 2.08]));
    }

    /// A companion round waits at the waiting place (Waiting, with its note)
    /// while the resident sits awake in a chair; its modes are exactly
    /// these (no bedside mode) and tile the time.
    #[test]
    fn a_companion_round_waits_at_the_waiting_place_and_never_at_the_bedside() {
        let sit = |start_s: f64, end_s: f64| Span { start_s, end_s, act: Act::awake(PersonState::SittingInChair, Room::Living) };
        let spans = vec![
            Span { start_s: 0.0, end_s: hm(10, 0) as f64, act: Act::asleep(PersonState::LyingInBed, Room::Bedroom) },
            sit(hm(10, 0) as f64, DAY_S as f64),
        ];
        let mut c = Cursor { now: 0.0, out: Vec::new(), resident_id: "resident-1".into() };
        let drive = 40.0;
        companion_rounds(&mut c, &spans, drive);
        let modes: Vec<RobotMode> = c.out.iter().map(|a| a.mode).collect();
        assert_eq!(
            modes,
            [
                RobotMode::Docked,
                RobotMode::Navigating,
                RobotMode::Waiting,
                RobotMode::Returning,
                RobotMode::Docked,
                RobotMode::Navigating,
                RobotMode::Waiting,
                RobotMode::Returning
            ]
        );
        let waits: Vec<&RobotActivity> = c.out.iter().filter(|a| a.mode == RobotMode::Waiting).collect();
        assert_eq!(waits.iter().map(|a| a.note.as_str()).collect::<Vec<_>>(), ROUNDS.map(|r| r.note));
        for (w, r) in waits.iter().zip(&ROUNDS) {
            assert_eq!(w.end_s - w.start_s, r.wait_s as f32);
            assert!(w.start_s as f64 >= r.earliest_s as f64 + drive, "{w:?}");
        }
        assert!(c.out.windows(2).all(|p| p[0].end_s == p[1].start_s), "the modes tile the time");
    }

    /// No round while the resident is not seated awake for the whole wait.
    #[test]
    fn no_round_while_the_resident_is_not_seated_awake() {
        let spans = vec![Span { start_s: 0.0, end_s: DAY_S as f64, act: Act::awake(PersonState::Walking, Room::Living) }];
        let mut c = Cursor { now: 0.0, out: Vec::new(), resident_id: "resident-1".into() };
        companion_rounds(&mut c, &spans, 40.0);
        assert!(c.out.is_empty(), "{:?}", c.out);
    }
}
