//! Each apartment's en-suite bathroom door: its leaf (vigil-world
//! apartment.rs, on the north jamb, swinging into the bedroom) at an
//! opening angle, which every frame of the apartment carries
//! (`WorldFrame::doors`, from `Apt::now`): the room camera draws the leaf
//! and the robot's LiDAR and depth camera meet it.
//!
//! Who moves it: the resident, to their habit once inside the bathroom
//! (vigil-day `BathDoorHabit`) and fully open to come out, waiting until it
//! is (resident.rs, routine.rs); a carer answering a long bathroom stay,
//! fully open on arriving at the door (staff.rs `opens_bath_door`). Nobody's
//! hand on the door is drawn [D]. It turns toward the angle last set at
//! most `DOOR_RATE_RAD_S`, so it never jumps, and every run starts with it
//! open. docs/RESIDENTS.md "The bathroom door".
//!
//! The doors with a closer (`PassDoor`): each apartment's entry door, a
//! self-closing fire door (a free-swing one, left open, for a walking-aid
//! user), and the corridor's two fire doors, held open by day and closed at
//! night. Anyone passing a door (`PassDoor::passing`: in its doorway, or
//! within a step of it on either side and facing it) has it open, fully;
//! it stays open while anyone stands in the floor its leaf sweeps, and with
//! nobody there it turns back to its rest (vigil-contract `door::rest_rad`;
//! the corridor doors' by the home's night programme). Carers coming in and
//! going out and the wanderer leaving their apartment open their entry door
//! so, while walking along the corridor past it does not. Nobody's hand is
//! drawn [D], and the release of any closer device on the fire alarm is not
//! modelled. docs/RESIDENTS.md "Fire doors".

use vigil_contract::door::{leaf_frame, LeafFrame, DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
use vigil_contract::{DoorCloser, DoorFrame, Layout};
use vigil_world::apartment::BATH_DOOR_ID;

/// How far from a door's face a person about to pass it opens it, m [D:
/// one short step, about where a hand reaches the handle].
pub const APPROACH_M: f32 = 0.5;
/// Facing a door: their heading within this of square to its wall, toward
/// it, rad [D: 60°, so a walk turning into the doorway counts and one along
/// the wall does not].
pub const FACING_RAD: f32 = core::f32::consts::FRAC_PI_3;

/// A person a door may be in the way of: id, position, heading (rad), in the
/// coordinates the door hangs in.
pub type Passer<'a> = (&'a str, [f32; 2], f32);

/// A door leaf with a closer, which people open by passing (module docs).
#[derive(Clone, Debug)]
pub struct PassDoor {
    /// Its id in the frames it is drawn in (`door-entry` in its apartment's).
    id: String,
    /// Where it hangs, in the coordinates people move in (the wing's).
    leaf: LeafFrame,
    closer: DoorCloser,
    open_rad: f32,
    target_rad: f32,
}

/// Where a `PassDoor` stands, for the simulator's checkpoint: its leaf's
/// angle and target. Its id, leaf and closer are what the layout made it
/// with.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct PassDoorState {
    open_rad: f32,
    target_rad: f32,
}

impl PassDoor {
    pub fn state(&self) -> PassDoorState {
        let PassDoor { id: _, leaf: _, closer: _, open_rad, target_rad } = self;
        PassDoorState { open_rad: *open_rad, target_rad: *target_rad }
    }

    pub fn set_state(&mut self, s: PassDoorState) {
        let PassDoorState { open_rad, target_rad } = s;
        self.open_rad = open_rad;
        self.target_rad = target_rad;
    }

    /// Opening `opening_id` of `layout` (people's coordinates), drawn as
    /// `frame_id`, at rest at the run's start, `clock_s` seconds after
    /// midnight. Panics if it has no leaf or its leaf has no closer.
    pub fn new(layout: &Layout, opening_id: &str, frame_id: &str, clock_s: f32) -> Self {
        let o = layout.openings.iter().find(|o| o.id == opening_id).unwrap_or_else(|| panic!("no opening {opening_id}"));
        let closer = o.leaf.as_ref().map(|l| l.closer).unwrap_or_else(|| panic!("{opening_id} has no leaf"));
        assert!(closer.rest_rad(false).is_some(), "{opening_id}: a door people pass has a closer");
        let leaf = leaf_frame(layout, opening_id).expect("its leaf");
        let mut d = PassDoor { id: frame_id.into(), leaf, closer, open_rad: 0.0, target_rad: 0.0 };
        d.open_rad = d.rest_at(clock_s);
        d.target_rad = d.open_rad;
        d
    }

    /// Where it rests at wall clock `clock_s` (seconds after midnight): its
    /// closer's rest by day or during the home's night programme
    /// (`night_programme`, 19:00 to 07:00), the contract's one rule
    /// (vigil-contract `DoorCloser::rest_rad`: a hold-open door rests closed
    /// at night), which the radio solve's inputs are to read too (rows B32
    /// and B33, #154; row B31e retired into them).
    pub fn rest_at(&self, clock_s: f32) -> f32 {
        self.closer.rest_rad(night_programme(clock_s)).expect("a closer with a rest")
    }

    /// Where `p` is from the door: along the opening from the hinge jamb,
    /// and out from the hinge's wall face into the swing side (the far face
    /// at minus the wall's thickness).
    fn local(&self, p: [f32; 2]) -> (f32, f32) {
        let d = [p[0] - self.leaf.hinge[0], p[1] - self.leaf.hinge[1]];
        (d[0] * self.leaf.to_latch[0] + d[1] * self.leaf.to_latch[1], d[0] * self.leaf.into_room[0] + d[1] * self.leaf.into_room[1])
    }

    /// Whether a person at `p` heading `yaw` (their body `body_m` in radius)
    /// is passing the door: within the doorway's width and their body either
    /// side of it, and either in the doorway (between its two faces) or
    /// within `APPROACH_M` of either face and facing it (`FACING_RAD`).
    pub fn passing(&self, p: [f32; 2], yaw: f32, body_m: f32) -> bool {
        let (along, out) = self.local(p);
        let wall = 2.0 * self.leaf.half_wall_m;
        if !(-body_m..=self.leaf.width_m + body_m).contains(&along) {
            return false;
        }
        let toward_swing = yaw.cos() * self.leaf.into_room[0] + yaw.sin() * self.leaf.into_room[1];
        let facing = FACING_RAD.cos();
        (-wall..=0.0).contains(&out)
            || ((-wall - APPROACH_M..-wall).contains(&out) && toward_swing >= facing)
            || ((0.0..=APPROACH_M).contains(&out) && -toward_swing >= facing)
    }

    /// Whether a person at `p` stands where the leaf sweeps (on its swing
    /// side, within its sweep and their body of the hinge, beside the
    /// doorway): an open door does not close on them.
    pub fn in_sweep(&self, p: [f32; 2], body_m: f32) -> bool {
        let (along, out) = self.local(p);
        out >= 0.0 && along >= -body_m && along.hypot(out) <= self.leaf.sweep_radius_m() + body_m
    }

    /// One step of `dt` at run time `t` and wall clock `clock_s`: open
    /// fully while anyone of `people` is passing it, and once opened, fully
    /// while anyone stands in its sweep, else back to its rest, turning at most
    /// `DOOR_RATE_RAD_S · dt`.
    pub fn step(&mut self, people: &[Passer], body_m: f32, clock_s: f32, dt: f32) {
        let rest = self.rest_at(clock_s);
        let passed = people.iter().any(|(_, p, yaw)| self.passing(*p, *yaw, body_m));
        let held = people.iter().any(|(_, p, _)| self.in_sweep(*p, body_m));
        // Opened, it opens fully and stays so while anyone stands in its
        // sweep; at rest, someone in its sweep who is not passing leaves it be.
        let away = (self.open_rad - rest).abs() > 1e-6;
        self.target_rad = if passed || (held && away) { DOOR_OPEN_RAD } else { rest };
        let (d, max) = (self.target_rad - self.open_rad, DOOR_RATE_RAD_S * dt);
        self.open_rad = if d.abs() <= max { self.target_rad } else { self.open_rad + max.copysign(d) };
    }

    /// Its opening angle now: 0 closed, π/2 open (the tests' view; the
    /// product reads `frame`).
    #[cfg(test)]
    pub fn open_rad(&self) -> f32 {
        self.open_rad
    }

    /// The door in a frame (its `frame_id`).
    pub fn frame(&self) -> DoorFrame {
        DoorFrame { id: self.id.clone(), open_rad: self.open_rad }
    }
}

/// Whether wall clock `clock_s` (seconds after midnight, any day) is in the
/// home's night programme for its corridor fire doors [D: the routine night,
/// 19:00 to 07:00; the fire safety risk assessment guide asks for "a
/// pre-determined programme" and gives no hours].
pub fn night_programme(clock_s: f32) -> bool {
    let day = vigil_day::timeline::DAY_S as f32;
    let c = clock_s.rem_euclid(day);
    let start = crate::routine::NIGHT_START_S as f32;
    let end = (start + crate::routine::NIGHT_S as f32).rem_euclid(day);
    c >= start || c < end
}

/// How fast the door turns (vigil-contract `door::DOOR_RATE_RAD_S`, [D]).
pub use vigil_contract::door::DOOR_RATE_RAD_S;

/// The bathroom door's angle and the angle it is turning to.
#[derive(Clone, Copy, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct BathDoor {
    open_rad: f32,
    target_rad: f32,
}

impl Default for BathDoor {
    fn default() -> Self {
        Self::new()
    }
}

impl BathDoor {
    /// As every run starts: open, square to the wall [D].
    pub fn new() -> Self {
        BathDoor { open_rad: DOOR_OPEN_RAD, target_rad: DOOR_OPEN_RAD }
    }

    /// Its opening angle now: 0 closed, π/2 open (vigil_contract::DoorFrame).
    pub fn open_rad(&self) -> f32 {
        self.open_rad
    }

    /// Fully open, so a person can pass.
    pub fn is_open(&self) -> bool {
        self.open_rad >= DOOR_OPEN_RAD
    }

    /// One step of `dt`: the resident's hand sets it this step (their
    /// `bath_door_set`), then a carer arriving for a long stay opens it
    /// (`carer_opens`); it turns toward the angle last set by at most
    /// `DOOR_RATE_RAD_S · dt`, landing on it once within a step.
    pub fn step(&mut self, resident: Option<f32>, carer_opens: bool, dt: f32) {
        if let Some(a) = resident {
            assert!((DOOR_CLOSED_RAD..=DOOR_OPEN_RAD).contains(&a), "a door angle of {a} rad");
            self.target_rad = a;
        }
        if carer_opens {
            self.target_rad = DOOR_OPEN_RAD;
        }
        let (d, max) = (self.target_rad - self.open_rad, DOOR_RATE_RAD_S * dt);
        self.open_rad = if d.abs() <= max { self.target_rad } else { self.open_rad + max.copysign(d) };
    }

    /// The door in a frame of its apartment (the standard apartment's opening id).
    pub fn frame(&self) -> DoorFrame {
        DoorFrame { id: BATH_DOOR_ID.into(), open_rad: self.open_rad }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Open at the start; set closed, it turns at the rate and lands closed
    /// in 1.5 s; a carer's opening wins over the resident's hand in one step.
    #[test]
    fn the_door_turns_at_its_rate_toward_the_angle_last_set() {
        let dt = 0.01;
        let mut d = BathDoor::new();
        assert!(d.is_open() && d.frame().id == BATH_DOOR_ID);
        d.step(Some(DOOR_CLOSED_RAD), false, dt);
        assert!((d.open_rad() - (DOOR_OPEN_RAD - DOOR_RATE_RAD_S * dt)).abs() < 1e-6);
        let mut steps = 1;
        while d.open_rad() > DOOR_CLOSED_RAD {
            let before = d.open_rad();
            d.step(None, false, dt);
            assert!(before - d.open_rad() <= DOOR_RATE_RAD_S * dt + 1e-6);
            steps += 1;
        }
        assert!((steps as f32 * dt - 1.5).abs() <= dt + 1e-4, "closed in {} s", steps as f32 * dt);
        d.step(Some(DOOR_CLOSED_RAD), true, dt);
        assert!(d.open_rad() > DOOR_CLOSED_RAD, "the carer opens it");
    }

    /// The apartment's entry door (apartment frame: w-east at x 8.5, y
    /// 0.6–1.6, swinging into the living room), with `closer`.
    fn entry(closer: DoorCloser) -> Layout {
        let mut l = vigil_world::apartment::build().layout;
        vigil_world::apartment::set_entry_closer(&mut l, "door-entry", closer);
        l
    }

    /// One opening of a door away from its rest, seen from outside: who was
    /// passing it as it left its rest, when, and when it was back at rest.
    #[derive(Debug)]
    struct Opening {
        by: String,
        t: f32,
        rest_t: Option<f32>,
    }

    /// One step of `d` (`PassDoor::step`) at run time `t`, noting in `seen`
    /// its leaving its rest (with the first of `people` then passing it) and
    /// its return to rest.
    fn step_seen(d: &mut PassDoor, seen: &mut Vec<Opening>, people: &[Passer], body_m: f32, t: f32, clock_s: f32, dt: f32) {
        let rest = d.rest_at(clock_s);
        let was_at_rest = (d.open_rad() - rest).abs() < 1e-6;
        d.step(people, body_m, clock_s, dt);
        let at_rest = (d.open_rad() - rest).abs() < 1e-6;
        if was_at_rest && !at_rest {
            let by = people.iter().find(|(_, p, yaw)| d.passing(*p, *yaw, body_m)).map(|(id, _, _)| id.to_string());
            seen.push(Opening { by: by.expect("it left its rest with nobody passing it"), t, rest_t: None });
        } else if !was_at_rest && at_rest {
            if let Some(o) = seen.last_mut().filter(|o| o.rest_t.is_none()) {
                o.rest_t = Some(t + dt);
            }
        }
    }

    /// Walks `who` from `a` to `b` at 0.5 m/s, then stands at `b` for 5 s,
    /// stepping the door at 10 Hz; returns its angles and its openings.
    fn walk_through(d: &mut PassDoor, a: [f32; 2], b: [f32; 2], clock_s: f32) -> (Vec<f32>, Vec<Opening>) {
        let dt = 0.1;
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let n = (len / (0.5 * dt)).ceil() as usize;
        let (mut angles, mut seen) = (Vec::new(), Vec::new());
        for k in 0..n + 50 {
            let s = (k as f32 / n as f32).min(1.0);
            let p = [a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s];
            let before = d.open_rad();
            step_seen(d, &mut seen, &[("carer-1", p, (b[1] - a[1]).atan2(b[0] - a[0]))], 0.22, k as f32 * dt, clock_s, dt);
            assert!((d.open_rad() - before).abs() <= DOOR_RATE_RAD_S * dt + 1e-6, "the door turned faster than its rate");
            angles.push(d.open_rad());
        }
        (angles, seen)
    }

    /// A self-closing entry door: closed at rest; a carer coming in from the
    /// corridor opens it fully, and once they are past its swing it closes
    /// behind them: one opening, by them, with its return to rest.
    /// A carer walking along the corridor's centre line passes it shut.
    #[test]
    fn a_self_closing_door_opens_for_whoever_passes_and_closes_behind_them() {
        let mut d = PassDoor::new(&entry(DoorCloser::SelfClosing), "door-entry", "door-entry", 2.0 * 3600.0);
        assert_eq!(d.open_rad(), DOOR_CLOSED_RAD);
        let (angles, o) = walk_through(&mut d, [9.7, 1.1], [6.5, 1.1], 2.0 * 3600.0);
        assert!(angles.iter().any(|a| *a == DOOR_OPEN_RAD), "it opened fully");
        assert_eq!(*angles.last().unwrap(), DOOR_CLOSED_RAD, "it closed behind them");
        assert_eq!(o.len(), 1, "{o:?}");
        assert_eq!(o[0].by, "carer-1");
        assert!(o[0].rest_t.is_some_and(|r| r > o[0].t), "{o:?}");
        assert_eq!(d.frame(), DoorFrame { id: "door-entry".into(), open_rad: DOOR_CLOSED_RAD });
        let mut past = PassDoor::new(&entry(DoorCloser::SelfClosing), "door-entry", "door-entry", 0.0);
        let (angles, seen) = walk_through(&mut past, [9.7, -3.0], [9.7, 5.0], 0.0);
        assert!(angles.iter().all(|a| *a == DOOR_CLOSED_RAD) && seen.is_empty(), "the corridor's walk opened it");
    }

    /// A walking-aid user's free-swing entry door stays where it was left,
    /// open: a carer passing moves it not, so it never leaves its rest.
    #[test]
    fn a_free_swing_door_left_open_stays_open() {
        let closer = DoorCloser::FreeSwing { left_rad: DOOR_OPEN_RAD };
        let mut d = PassDoor::new(&entry(closer), "door-entry", "door-entry", 0.0);
        let (angles, seen) = walk_through(&mut d, [9.7, 1.1], [6.5, 1.1], 0.0);
        assert!(angles.iter().all(|a| *a == DOOR_OPEN_RAD) && seen.is_empty());
    }

    /// The corridor's fire doors, with hold-open devices: held open by day,
    /// closed at night (the home's programme, 19:00 to 07:00), when someone
    /// passing opens it and it closes behind them.
    #[test]
    fn a_held_open_door_is_closed_at_night_and_opens_for_whoever_passes() {
        let hm = |h: f32| h * 3600.0;
        assert!(night_programme(hm(19.0)) && night_programme(hm(2.0)) && night_programme(hm(6.99)) && night_programme(hm(26.0)));
        assert!(!night_programme(hm(7.0)) && !night_programme(hm(12.0)) && !night_programme(hm(18.99)));
        let closer = DoorCloser::HoldOpenRelease { open_rad: DOOR_OPEN_RAD };
        let day = PassDoor::new(&entry(closer), "door-entry", "door-entry", hm(12.0));
        assert_eq!(day.open_rad(), DOOR_OPEN_RAD);
        let mut night = PassDoor::new(&entry(closer), "door-entry", "door-entry", hm(2.0));
        assert_eq!(night.open_rad(), DOOR_CLOSED_RAD);
        let (angles, seen) = walk_through(&mut night, [9.7, 1.1], [6.5, 1.1], hm(2.0));
        assert!(angles.iter().any(|a| *a == DOOR_OPEN_RAD) && *angles.last().unwrap() == DOOR_CLOSED_RAD);
        assert_eq!(seen.len(), 1, "{seen:?}");
    }

    /// Every hold-open door of the wing (the corridor's fire doors), nobody
    /// near: at 23:00 and 06:59 it rests exactly at the contract's night rest
    /// (`door::rest_rad(leaf, true)`), at 12:00 at its day rest
    /// (`rest_rad(leaf, false)`); held open at 18:59:59, its first step past
    /// 19:00 turns it toward the night rest, and it reaches it.
    #[test]
    fn a_hold_open_door_rests_where_the_contract_says_by_day_and_at_night() {
        use vigil_contract::door::rest_rad;
        let w = crate::layout::build();
        let held: Vec<_> = w.layout.openings.iter().filter(|o| matches!(o.leaf.as_ref().map(|l| l.closer), Some(DoorCloser::HoldOpenRelease { .. }))).collect();
        assert_eq!(held.len(), 2, "the corridor's two fire doors");
        let hm = |h: f32, m: f32, s: f32| h * 3600.0 + m * 60.0 + s;
        for o in held {
            let leaf = o.leaf.as_ref().unwrap();
            let (day, night) = (rest_rad(leaf, false).unwrap(), rest_rad(leaf, true).unwrap());
            assert_eq!((day, night), (DOOR_OPEN_RAD, DOOR_CLOSED_RAD), "{}", o.id);
            for (clock, want) in [(hm(23.0, 0.0, 0.0), night), (hm(6.0, 59.0, 0.0), night), (hm(12.0, 0.0, 0.0), day)] {
                let mut d = PassDoor::new(&w.layout, &o.id, &o.id, clock);
                assert_eq!(d.open_rad(), want, "{} at {clock} s", o.id);
                d.step(&[], 0.22, clock, 0.1);
                assert_eq!(d.open_rad(), want, "{} at {clock} s, a step later", o.id);
            }
            let start = hm(18.0, 59.0, 59.0);
            let mut d = PassDoor::new(&w.layout, &o.id, &o.id, start);
            assert_eq!(d.open_rad(), day);
            let (dt, mut seen) = (0.1, Vec::new());
            step_seen(&mut d, &mut seen, &[], 0.22, 0.0, start + 1.05, dt);
            assert!(d.open_rad() < day, "{}: past 19:00 it turns toward the night rest", o.id);
            for k in 1..=20 {
                step_seen(&mut d, &mut seen, &[], 0.22, k as f32 * dt, start + 1.05 + k as f32 * dt, dt);
            }
            assert_eq!(d.open_rad(), night, "{}: at its night rest", o.id);
            assert!(seen.is_empty(), "{}: the programme's closing is no opening: {seen:?}", o.id);
        }
    }

    /// In the wing at 02:00: a carer walking from the nurse station to apt-3's
    /// bed and back, on the people's map (sim.rs), opens the corridor's
    /// north fire door and apt-3's entry door (a walking-aid user's
    /// free-swing door, left open: it never leaves its rest), and apt-2's
    /// self-closing door for its resident's walk out and in, and no other
    /// door; every one is back at rest after.
    #[test]
    fn the_walks_in_the_wing_open_the_doors_on_their_way_and_no_other() {
        let w = crate::layout::build();
        let map = w.map.inflated(crate::give_way::BODY_RADIUS_M);
        let clock = 2.0 * 3600.0;
        let mut doors: Vec<PassDoor> = w.slots.iter().map(|s| PassDoor::new(&w.layout, &format!("{}/door-entry", s.id), &format!("{}/door-entry", s.id), clock)).collect();
        doors.extend(crate::layout::CORRIDOR_DOOR_IDS.iter().map(|id| PassDoor::new(&w.layout, id, id, clock)));
        let rest: Vec<f32> = doors.iter().map(|d| d.open_rad()).collect();
        let mut seen: Vec<Vec<Opening>> = doors.iter().map(|_| Vec::new()).collect();
        let walk = |who: &str, from: [f32; 2], to: [f32; 2], doors: &mut Vec<PassDoor>, seen: &mut Vec<Vec<Opening>>, t0: f32| -> f32 {
            let path = vigil_nav::plan(&map, map.nearest_free(from).unwrap(), map.nearest_free(to).unwrap()).expect("a route");
            let (dt, mut t) = (0.1f32, t0);
            let mut points: Vec<([f32; 2], f32)> = Vec::new();
            for seg in path.windows(2) {
                let len = (seg[1][0] - seg[0][0]).hypot(seg[1][1] - seg[0][1]);
                let n = (len / (0.5 * dt)).ceil().max(1.0) as usize;
                let yaw = (seg[1][1] - seg[0][1]).atan2(seg[1][0] - seg[0][0]);
                points.extend((0..n).map(|k| ([seg[0][0] + (seg[1][0] - seg[0][0]) * k as f32 / n as f32, seg[0][1] + (seg[1][1] - seg[0][1]) * k as f32 / n as f32], yaw)));
            }
            let last = points.last().copied().expect("a walk");
            points.extend(std::iter::repeat_n(last, 50));
            for p in points {
                for (d, seen) in doors.iter_mut().zip(seen.iter_mut()) {
                    step_seen(d, seen, &[(who, p.0, p.1)], crate::give_way::BODY_RADIUS_M, t, clock + t, dt);
                }
                t += dt;
            }
            t
        };
        let s3 = &w.slots[2];
        let t = walk("carer-1", w.nurse_station, s3.places.standing_at_bed, &mut doors, &mut seen, 0.0);
        let t = walk("carer-1", s3.places.standing_at_bed, w.nurse_station, &mut doors, &mut seen, t);
        let s2 = &w.slots[1];
        let t = walk("resident-2", s2.places.standing_at_bed, w.lounge, &mut doors, &mut seen, t);
        walk("resident-2", w.lounge, s2.places.standing_at_bed, &mut doors, &mut seen, t);
        for ((d, r), o) in doors.iter().zip(&rest).zip(&seen) {
            assert_eq!(d.open_rad(), *r, "{} is not back at rest", d.id);
            let by: Vec<&str> = o.iter().map(|o| o.by.as_str()).collect();
            let want: &[&str] = match d.id.as_str() {
                "door-corridor-north" => &["carer-1", "carer-1", "resident-2", "resident-2"],
                "apt-2/door-entry" => &["resident-2", "resident-2"],
                _ => &[],
            };
            assert_eq!(by, want, "{}: {o:?}", d.id);
            assert!(o.iter().all(|o| o.rest_t.is_some()), "{}", d.id);
        }
        let apt3 = doors.iter().find(|d| d.id == "apt-3/door-entry").unwrap();
        assert_eq!(apt3.open_rad(), DOOR_OPEN_RAD, "apt-3's free-swing door is left open");
    }
}
