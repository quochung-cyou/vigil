//! A resident's routine night, 19:00 to 07:00: the same seeded behaviour
//! model as the website's day (vigil-day's schedule: the evening in front of
//! the TV, the evening medication and a doze, bedtime with the bathroom and
//! undressing, falling asleep, brief awakenings and toilet trips, the
//! morning wake-up), executed kinematically in the home by `Follower`: walks
//! planned on the state lattice (`walks`) at the resident's own rates,
//! posture switches at the apartment's bed, bathroom and seats, and the true
//! sleep state. No body physics.
//!
//! Night `n` of a home run with day seed `D` is the evening of day `D + n`
//! and the morning of day `D + n + 1`, each planned exactly as
//! `vigil_day::simulate(D + n, …)` plans that resident's day, so night 0's
//! evening is the published day's evening. Different nights differ as the
//! days do (bedtime, sleep latency, how many awakenings and toilet trips and
//! when, the wake-up time), and the same seed gives the same night.
//!
//! The plan is what the resident means to do; the follower records what
//! they actually did (the truth): a walk that takes longer, or waiting on
//! the bed edge for the walking aid, delays the rest of the night.

use crate::aid::{self, Hands};
use crate::give_way::GiveWay;
use crate::placement::Placement;
use crate::resident::ResidentCtx;
use crate::walks::{PeopleNav, Walker, Walking};
use vigil_contract::{Layout, Posture};
use vigil_core::state::PersonState;
use vigil_day::places::{Approach, FloorPlan, Margins, Place};
use vigil_day::residents::{AidParking, Profile};
use vigil_day::timeline::{hm, Span, DAY_S};
use vigil_nav::Pose2;
use vigil_world::apartment::Places;
use vigil_world::gait::Rates;

/// Wall clock of a routine night's t = 0, seconds after midnight.
pub const NIGHT_START_S: u32 = hm(19, 0);
/// Length of a routine night, seconds (19:00 to 07:00).
pub const NIGHT_S: u32 = 12 * 3600;
/// Seat height of the apartment's chairs and sofa, metres [D: a standard
/// seat height of 0.43-0.48 m; the armchair and sofa boxes in the layout
/// include their backs, so their box height is not the seat].
pub const SEAT_HEIGHT_M: f32 = 0.45;
/// Pelvis behind the front edge when seated: on the seat's centre line,
/// this far forward of the furniture centre, metres [D].
const SEAT_PELVIS_FORWARD_M: f32 = 0.05;

/// The plan of one routine night, on the night clock (t = 0 at 19:00).
#[derive(Clone, Debug)]
pub struct RoutineNight {
    /// Gap-free planned activities over [0, NIGHT_S).
    pub spans: Vec<Span>,
    /// Where the resident is at 19:00, then each planned arrival (t, place).
    pub arrivals: Vec<(f64, Place)>,
}

impl RoutineNight {
    /// Where the resident is at the start.
    pub fn start_place(&self) -> Place {
        self.arrivals.first().map(|a| a.1).unwrap_or(Place::Bed)
    }

    /// The place a walk planned at night time `t` is heading for.
    pub fn destination_after(&self, t: f64) -> Option<Place> {
        self.arrivals.iter().find(|(at, _)| *at > t).map(|a| a.1)
    }
}

/// Night `night` of resident `p` (day seed `day_seed` is night 0's evening):
/// 19:00 on day `night` to 07:00 the next morning.
pub fn routine_night(p: &Profile, fp: &FloorPlan, day_seed: u64, night: u32) -> RoutineNight {
    routine_window(p, fp, day_seed, night as i64, NIGHT_START_S, NIGHT_S)
}

/// Resident `p`'s routine over any window: from `start_clock_s` (seconds
/// after midnight) on day `first_day` for `duration_s`, across as many
/// midnights as it spans. Day `d` is planned exactly as
/// `vigil_day::simulate(day_seed + d, …)` plans it; consecutive days join at
/// midnight asleep in bed. t = 0 is the window's start.
pub fn routine_window(p: &Profile, fp: &FloorPlan, day_seed: u64, first_day: i64, start_clock_s: u32, duration_s: u32) -> RoutineNight {
    let start = start_clock_s as f64;
    let end = start + duration_s as f64;
    let days = (end / DAY_S as f64).ceil().max(1.0) as i64;
    let mut spans: Vec<Span> = Vec::new();
    let mut arrivals: Vec<(f64, Place)> = Vec::new();
    let mut at_start = Place::Bed;
    for k in 0..days {
        let seed = vigil_day::schedule_seed(day_seed.wrapping_add_signed(first_day + k), p.number);
        let day = vigil_day::schedule::build(p, fp, None, seed);
        // This day's midnight on the window's clock (seconds from the first day's midnight).
        let midnight = (k * DAY_S as i64) as f64;
        for s in &day.spans {
            let (a, b) = (midnight + s.start_s, midnight + s.end_s);
            if b > start && a < end {
                spans.push(Span { start_s: a.max(start) - start, end_s: b.min(end) - start, act: s.act });
            }
        }
        for &(t, place) in &day.arrivals {
            let at = midnight + t as f64;
            if at <= start {
                at_start = place;
            } else if at < end && !(t == 0 && k > 0) {
                arrivals.push((at - start, place));
            }
        }
    }
    arrivals.insert(0, (0.0, at_start));
    RoutineNight { spans, arrivals }
}

/// A seat in wing coordinates: where the pelvis rests and which way the person faces.
#[derive(Clone, Copy, Debug)]
pub struct Seat {
    pub pelvis: [f32; 2],
    pub yaw: f32,
}

/// The apartment's places for a resident, in wing coordinates.
#[derive(Clone, Debug)]
pub struct RoutinePlaces {
    pub bed: Places,
    pub armchair: Seat,
    pub sofa: Seat,
    pub dining: Seat,
    pub dock: [f32; 2],
    pub placement: Placement,
    /// How each place is walked to (vigil-day `FloorPlan::approach`), in the wing's frame.
    approaches: Vec<(Place, Approach)>,
    /// The seats with no clear approach, and why (vigil-day `FloorPlan::unreachable_seats`).
    unreachable: Vec<Margins>,
}

impl RoutinePlaces {
    /// The standard apartment's places (its layout and floor plan) placed in the wing.
    pub fn new(layout: &Layout, fp: &FloorPlan, bed: Places, pl: &Placement) -> RoutinePlaces {
        let seat = |id: &str| {
            let f = layout.furniture.iter().find(|f| f.id == id).unwrap_or_else(|| panic!("layout has no {id}"));
            let face = f.seat_facing_rad();
            let local = [f.position[0] + SEAT_PELVIS_FORWARD_M * face.cos(), f.position[1] + SEAT_PELVIS_FORWARD_M * face.sin()];
            Seat { pelvis: pl.to_wing(local), yaw: pl.yaw_to_wing(face) }
        };
        let unreachable = fp.unreachable_seats().to_vec();
        let approaches = Place::PEOPLE
            .iter()
            .filter(|&&p| !unreachable.iter().any(|m| m.place == p))
            .map(|&p| {
                let a = fp.approach(p);
                (p, Approach { stand: pl.pose_to_wing(a.stand), walker: pl.pose_to_wing(a.walker), back_up: a.back_up })
            })
            .collect();
        RoutinePlaces {
            armchair: seat("armchair"),
            sofa: seat("sofa"),
            dining: seat("dining-chair"),
            dock: pl.to_wing(fp.spot(Place::RobotDock)),
            placement: *pl,
            approaches,
            unreachable,
            bed,
        }
    }

    fn seat(&self, p: Place) -> Option<Seat> {
        match p {
            Place::Armchair => Some(self.armchair),
            Place::Sofa => Some(self.sofa),
            Place::DiningChair => Some(self.dining),
            _ => None,
        }
    }

    /// How a walk to `p` ends (any place but the robot's dock). A seat with
    /// no clear approach panics with its margins.
    pub fn approach(&self, p: Place) -> Approach {
        vigil_day::places::refuse_unreachable(&self.unreachable, p);
        self.approaches.iter().find(|a| a.0 == p).map(|a| a.1).unwrap_or_else(|| panic!("nobody walks to {p:?}"))
    }

    /// How a seat is stood at (design #145 §4, `SeatApproach`): the
    /// standing pose S by the bed, in front of a chair or the toilet, beside
    /// the dining chair, facing away from the seat, and the walker in front
    /// of it there; at the basin, in front of it, facing it. A walker
    /// user's walker is there in front of them as they sit down and let it
    /// go, and is slid back there before they stand up (`Follower::seat_hold`).
    pub fn seat_approach(&self, state: PersonState, at: Place) -> Option<Approach> {
        match (state, at) {
            (PersonState::SittingOnBedEdge, _) => Some(self.approach(Place::Bed)),
            (PersonState::SittingInChair, seat) if self.seat(seat).is_some() => Some(self.approach(seat)),
            (PersonState::InBathroom, Place::Bathroom | Place::Basin) => Some(self.approach(at)),
            _ => None,
        }
    }

    /// Where a walk to `p` ends (the robot's dock: the robot's docking pose).
    pub fn walk_target(&self, p: Place) -> [f32; 2] {
        match p {
            Place::RobotDock => self.dock,
            p => {
                let s = self.approach(p).stand;
                [s.x, s.y]
            }
        }
    }
}

/// The body for a settled activity at `place`: (posture, position, yaw, support height).
pub fn settled_pose(
    state: PersonState,
    place: Place,
    places: &RoutinePlaces,
    bed_yaw: f32,
    edge_yaw: f32,
    up_yaw: f32,
    here: ([f32; 2], f32),
) -> (Posture, [f32; 2], f32, f32) {
    let b = &places.bed;
    match state {
        PersonState::LyingInBed => (Posture::Lying, b.in_bed, bed_yaw, b.mattress_m),
        PersonState::SittingInBed => (Posture::Sitting, b.sitting_in_bed, up_yaw, b.mattress_m),
        PersonState::SittingOnBedEdge => (Posture::Sitting, b.bed_edge, edge_yaw, b.mattress_m),
        // In the bathroom: seated on the toilet, or standing at the basin.
        PersonState::InBathroom => match place {
            Place::Basin => (Posture::Standing, b.basin_front, b.basin_yaw, 0.0),
            _ => (Posture::Sitting, b.toilet_seat, b.toilet_yaw, vigil_world::apartment::TOILET_SEAT_M),
        },
        PersonState::SittingInChair => match places.seat(place) {
            Some(s) => (Posture::Sitting, s.pelvis, s.yaw, SEAT_HEIGHT_M),
            None => (Posture::Standing, here.0, here.1, 0.0),
        },
        _ => (Posture::Standing, here.0, here.1, 0.0),
    }
}

fn is_walking(s: PersonState) -> bool {
    matches!(s, PersonState::Walking | PersonState::WalkingWithAid)
}

/// What the follower makes of one step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub posture: Posture,
    pub state: PersonState,
    pub pos: [f32; 2],
    pub yaw: f32,
    pub support_m: f32,
    pub asleep: bool,
    /// What their hands do with the walking aid (`aid`).
    pub hands: Hands,
}

/// Seated for the span: on the bed edge, in a chair, or in the bathroom at
/// the toilet (on it).
pub fn is_seated_at(s: PersonState, at: Place) -> bool {
    matches!(s, PersonState::SittingOnBedEdge | PersonState::SittingInChair) || (s == PersonState::InBathroom && at == Place::Bathroom)
}

/// Carries out a routine night, step by step.
#[derive(Clone, Debug)]
pub struct Follower {
    pub night: RoutineNight,
    places: RoutinePlaces,
    /// Planned-time lag behind the night clock: waiting and slow walks add to it.
    delay_s: f64,
    idx: usize,
    walk: Option<Walking>,
    /// Where the resident is (or last settled).
    at: Place,
    uses_aid: bool,
    /// How they walk (with their walker, if they use one).
    rates: Rates,
    max_wait_for_aid_s: f32,
    waited_s: f32,
    bed_yaw: f32,
    edge_yaw: f32,
    up_yaw: f32,
    /// Where a standing span stands, fixed when it begins: the standing
    /// point by the bed when getting up from it, the spot in front of a
    /// seat when getting up from that, else where they are (#79: the pelvis
    /// moves there over the stand-up, `transfer::Transfer`).
    stand_at: Option<[f32; 2]>,
    /// Where they leave the walker at the bed (walker users) [D].
    parking: Option<AidParking>,
    /// How long a walk has waited on its walker not being on the grips (#79).
    held_s: f32,
    /// Giving way to the robot on their walks (#79).
    give_way: GiveWay,
    /// Onto a place's standing pose before settling there, when they are
    /// not on it (a night that starts standing there, facing elsewhere).
    settle: Option<Walking>,
    /// This step, about to walk out of the bathroom: the door wanted open (door.rs).
    opening_door: bool,
}

/// Everything a `Follower` has become, for the simulator's checkpoint: where
/// it is in the night's schedule and on its walk. The night and its places
/// are what the home planned.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct FollowerState {
    delay_s: f64,
    idx: usize,
    walk: Option<Walking>,
    at: Place,
    uses_aid: bool,
    rates: Rates,
    max_wait_for_aid_s: f32,
    waited_s: f32,
    bed_yaw: f32,
    edge_yaw: f32,
    up_yaw: f32,
    stand_at: Option<[f32; 2]>,
    parking: Option<AidParking>,
    held_s: f32,
    give_way: GiveWay,
    settle: Option<Walking>,
    opening_door: bool,
}

impl Follower {
    pub fn export_state(&self) -> FollowerState {
        let Follower {
            night: _,
            places: _,
            delay_s,
            idx,
            walk,
            at,
            uses_aid,
            rates,
            max_wait_for_aid_s,
            waited_s,
            bed_yaw,
            edge_yaw,
            up_yaw,
            stand_at,
            parking,
            held_s,
            give_way,
            settle,
            opening_door,
        } = self;
        FollowerState {
            delay_s: *delay_s,
            idx: *idx,
            walk: walk.clone(),
            at: *at,
            uses_aid: *uses_aid,
            rates: *rates,
            max_wait_for_aid_s: *max_wait_for_aid_s,
            waited_s: *waited_s,
            bed_yaw: *bed_yaw,
            edge_yaw: *edge_yaw,
            up_yaw: *up_yaw,
            stand_at: *stand_at,
            parking: *parking,
            held_s: *held_s,
            give_way: give_way.clone(),
            settle: settle.clone(),
            opening_door: *opening_door,
        }
    }

    pub fn import_state(&mut self, s: FollowerState) {
        let FollowerState {
            delay_s,
            idx,
            walk,
            at,
            uses_aid,
            rates,
            max_wait_for_aid_s,
            waited_s,
            bed_yaw,
            edge_yaw,
            up_yaw,
            stand_at,
            parking,
            held_s,
            give_way,
            settle,
            opening_door,
        } = s;
        self.delay_s = delay_s;
        self.idx = idx;
        self.walk = walk;
        self.at = at;
        self.uses_aid = uses_aid;
        self.rates = rates;
        self.max_wait_for_aid_s = max_wait_for_aid_s;
        self.waited_s = waited_s;
        self.bed_yaw = bed_yaw;
        self.edge_yaw = edge_yaw;
        self.up_yaw = up_yaw;
        self.stand_at = stand_at;
        self.parking = parking;
        self.held_s = held_s;
        self.give_way = give_way;
        self.settle = settle;
        self.opening_door = opening_door;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        night: RoutineNight,
        places: RoutinePlaces,
        parking: Option<AidParking>,
        rates: Rates,
        max_wait_for_aid_s: f32,
        bed_yaw: f32,
        edge_yaw: f32,
        up_yaw: f32,
    ) -> Follower {
        let at = night.start_place();
        Follower {
            night,
            places,
            delay_s: 0.0,
            idx: 0,
            walk: None,
            at,
            uses_aid: parking.is_some(),
            rates,
            max_wait_for_aid_s,
            waited_s: 0.0,
            bed_yaw,
            edge_yaw,
            up_yaw,
            stand_at: None,
            parking,
            held_s: 0.0,
            give_way: GiveWay::default(),
            settle: None,
            opening_door: false,
        }
    }

    /// About to walk out of the bathroom this step: they want its door fully
    /// open, and wait until it is (`step`).
    pub fn opening_door(&self) -> bool {
        self.opening_door
    }

    /// The walking span `span` leaves the bathroom: from the toilet or the
    /// basin to anywhere else.
    fn leaving_bathroom(&self, span: Span) -> bool {
        let inside = |p: Place| matches!(p, Place::Bathroom | Place::Basin);
        inside(self.at) && !self.night.destination_after(span.start_s).is_some_and(inside)
    }

    /// How a seat is stood at: `RoutinePlaces::seat_approach`.
    fn seat_approach(&self, state: PersonState, at: Place) -> Option<Approach> {
        self.places.seat_approach(state, at)
    }

    /// Where the walker stands at the start (wing frame): where this
    /// resident leaves it where the night starts. In bed, at their habit
    /// place; at a seat, in front of its standing pose (`seat_approach`).
    pub fn walker_start(&self) -> Option<Pose2> {
        let b = self.start_body();
        let parking = self.parking?;
        let bed = &self.places.bed;
        Some(match b.state {
            PersonState::LyingInBed | PersonState::SittingInBed | PersonState::SittingOnBedEdge => {
                aid::bed_place(parking, bed.standing_at_bed, self.edge_yaw, bed.aid_bedside, vigil_world::world::aid_bedside_yaw(bed))
            }
            state => match self.seat_approach(state, self.at) {
                Some(a) => a.walker,
                None => aid::grip_pose(b.pos, b.yaw),
            },
        })
    }

    /// Where the pelvis rests on a seat.
    fn seat_pelvis(&self, state: PersonState, at: Place) -> Option<[f32; 2]> {
        match (state, at) {
            (PersonState::SittingOnBedEdge, _) => Some(self.places.bed.bed_edge),
            (PersonState::SittingInChair, _) => self.places.seat(at).map(|s| s.pelvis),
            (PersonState::InBathroom, Place::Bathroom) => Some(self.places.bed.toilet_seat),
            _ => None,
        }
    }

    /// While seated at the end of a seated span: what the hands must do
    /// before the next span may begin (None: nothing), and whether that is
    /// waiting for an out-of-reach walker. Getting up, the walker is slid in
    /// front first, or waited for while out of reach; going to bed with the
    /// bedside habit, it is slid to its bedside place. Either waits until the
    /// pelvis has come to rest on the seat.
    fn seat_hold(&self, now: &Body, next: PersonState, ctx: &ResidentCtx) -> Option<(Hands, bool)> {
        let span = self.night.spans[self.idx].act.state;
        if !self.uses_aid || !is_seated_at(span, self.at) || now.state != span || now.posture != Posture::Sitting {
            return None;
        }
        let seated = self.seat_pelvis(span, self.at).is_none_or(|p| vigil_nav::geom::dist(p, now.pos) <= vigil_world::world::AID_AT_M);
        let getting_up = next == PersonState::Standing || is_walking(next);
        let target = if getting_up {
            self.seat_approach(span, self.at).map(|a| a.walker)
        } else if span == PersonState::SittingOnBedEdge && self.parking == Some(AidParking::Bedside) {
            let bed = &self.places.bed;
            Some(aid::bed_place(AidParking::Bedside, bed.standing_at_bed, self.edge_yaw, bed.aid_bedside, vigil_world::world::aid_bedside_yaw(bed)))
        } else {
            None
        }?;
        match ctx.walker.filter(|w| aid::within_reach(*w, now.pos)) {
            Some(w) if aid::at(w, target) => None,
            Some(_) if !seated => Some((Hands::Off, false)),
            Some(_) => Some((Hands::Slide(target), false)),
            // Out of reach getting up: wait for it, at most max_wait_for_aid_s.
            None if getting_up && self.waited_s < self.max_wait_for_aid_s => Some((Hands::Off, true)),
            None => None,
        }
    }

    /// How far the night runs behind its plan, seconds.
    pub fn delay_s(&self) -> f64 {
        self.delay_s
    }

    /// The first body of the night (settled where the plan starts).
    pub fn start_body(&self) -> Body {
        let s = self.night.spans[0];
        let here = (self.places.walk_target(self.at), self.up_yaw);
        let (posture, pos, yaw, support_m) =
            settled_pose(s.act.state, self.at, &self.places, self.bed_yaw, self.edge_yaw, self.up_yaw, here);
        Body {
            posture,
            state: s.act.state,
            pos,
            yaw,
            support_m,
            asleep: s.act.asleep,
            hands: Hands::Off,
        }
    }

    /// Walking to the bed now (staff escorting a resident follow this).
    pub fn walking_to_bed(&self) -> bool {
        self.walk.is_some() && self.night.destination_after(self.night.spans[self.idx].start_s) == Some(Place::Bed)
    }

    /// Who walks: this resident in their apartment, seeing `ctx`.
    fn walker<'a>(&self, who: &'a str, ctx: &ResidentCtx) -> Walker<'a> {
        Walker { who, placement: self.places.placement, dock: self.places.dock, uses_aid: self.uses_aid, rates: self.rates, robot: ctx.robot, walker: ctx.walker }
    }

    /// The walk from `now` to place `dest`'s standing pose (`walks::Walking`):
    /// with the walker if it is on their grips.
    fn walk_to(&self, nav: &mut PeopleNav, who: &str, now: &Body, dest: Place, ctx: &ResidentCtx) -> Walking {
        let with_walker = now.hands == Hands::Grip;
        let start = Pose2 { x: now.pos[0], y: now.pos[1], yaw: now.yaw };
        let goal = self.places.approach(dest).goal(with_walker);
        Walking::start(nav, &self.walker(who, ctx), start, goal, Some((self.at, dest)), with_walker)
    }

    /// One step at night time `t` from the body `now`; `nav` plans the walks
    /// (`who` names the resident when one cannot be planned).
    pub fn step(&mut self, t: f32, dt: f32, now: Body, ctx: ResidentCtx, nav: &mut PeopleNav, who: &str) -> Body {
        self.opening_door = false;
        let last = self.night.spans.len() - 1;
        let mut pt = t as f64 - self.delay_s;
        // A carer at the bathroom door for a long stay (staff.rs ctx_for):
        // the resident comes out now, as the scripted resident does
        // (resident.rs InBathroom), and the rest of the night follows from
        // here rather than from the planned end of the stay.
        let here = self.night.spans[self.idx];
        if ctx.staff_at_bathroom && self.idx < last && here.act.state == PersonState::InBathroom && here.end_s > pt {
            self.delay_s -= here.end_s - pt;
            pt = here.end_s;
        }
        // The seated span's end waits for the hands (#79): the walker slid in
        // front before getting up, or to its bedside place before lying down.
        if self.idx < last && self.night.spans[self.idx].end_s <= pt {
            if let Some((hands, waiting_for_aid)) = self.seat_hold(&now, self.night.spans[self.idx + 1].act.state, &ctx) {
                if waiting_for_aid {
                    self.waited_s += dt;
                }
                self.delay_s += dt as f64;
                return Body { hands, ..now };
            }
        }
        while self.idx < last && self.night.spans[self.idx].end_s <= pt {
            let walking_now = is_walking(self.night.spans[self.idx].act.state);
            let next_walking = is_walking(self.night.spans[self.idx + 1].act.state);
            // The walk's last leg ends only when the body has arrived.
            if walking_now && !next_walking && self.walk.as_ref().is_some_and(|w| !w.walk.done()) {
                break;
            }
            if walking_now && !next_walking {
                if let Some(dest) = self.night.destination_after(self.night.spans[self.idx].start_s) {
                    self.at = dest;
                }
                self.walk = None;
            }
            self.idx += 1;
        }
        let span = self.night.spans[self.idx];
        let next_walking = self.night.spans.get(self.idx + 1).is_some_and(|s| is_walking(s.act.state));
        // Before a walk, a walker user takes hold of it standing: they step to
        // it if it is within reach but not on their grips, and wait for it
        // while it is out of reach, at most `max_wait_for_aid_s` (#79).
        let about_to_walk = span.act.state == PersonState::Standing && next_walking && self.walk.is_none();
        let starting_walk = is_walking(span.act.state) && self.walk.is_none();
        let stood_up = self.stand_at.is_none_or(|s| vigil_nav::geom::dist(s, now.pos) <= vigil_world::world::AID_AT_M);
        if self.uses_aid && now.hands != Hands::Grip && (starting_walk || (about_to_walk && stood_up)) && now.posture != Posture::Sitting {
            match aid::take_hold(now.pos, now.yaw, ctx.walker, vigil_world::walk::TURN_RATE_RAD_S * dt) {
                aid::Take::Hold => {
                    if starting_walk {
                        self.delay_s += dt as f64;
                    }
                    return Body { posture: Posture::Standing, state: PersonState::Standing, hands: Hands::Grip, asleep: false, ..now };
                }
                aid::Take::Step { pos, yaw } => {
                    self.delay_s += dt as f64;
                    return Body { posture: Posture::Standing, state: PersonState::Standing, pos, yaw, support_m: 0.0, hands: Hands::Off, asleep: false, ..now };
                }
                aid::Take::OutOfReach if self.waited_s < self.max_wait_for_aid_s => {
                    self.waited_s += dt;
                    self.delay_s += dt as f64;
                    return Body { asleep: false, hands: Hands::Off, ..now };
                }
                aid::Take::OutOfReach => {}
            }
        }
        // Out of the bathroom only through its open door: as the walk out
        // starts they open it fully and wait for it (door.rs).
        if is_walking(span.act.state) && self.walk.is_none() && self.leaving_bathroom(span) {
            self.opening_door = true;
            if ctx.bath_door_rad < vigil_contract::door::DOOR_OPEN_RAD {
                self.delay_s += dt as f64;
                return Body { asleep: false, ..now };
            }
        }
        if is_walking(span.act.state) {
            self.stand_at = None;
            let mut w = match self.walk.take() {
                Some(w) => w,
                None => {
                    self.waited_s = 0.0;
                    let dest = self.night.destination_after(span.start_s).unwrap_or(Place::Bed);
                    self.walk_to(nav, who, &now, dest, &ctx)
                }
            };
            // A walk started without the walker stays without it: nobody picks
            // it up on the move.
            let mut hands = if now.hands == Hands::Grip { Hands::Grip } else { Hands::Off };
            // Walking with it, it must be on their grips: else they stand and
            // wait for it, at most max_wait_for_aid_s, then walk on without (#79).
            let held_back = hands == Hands::Grip && !ctx.walker.is_some_and(|w| aid::at(w, aid::grip_pose(now.pos, now.yaw)));
            if held_back && self.held_s <= self.max_wait_for_aid_s {
                self.held_s += dt;
                self.delay_s += dt as f64;
            } else {
                if held_back {
                    hands = Hands::Off;
                }
                self.held_s = 0.0;
                let walker = self.walker(who, &ctx);
                w.step(&mut self.give_way, nav, &walker, hands == Hands::Grip, t, dt);
                if self.give_way.stopped() {
                    self.delay_s += dt as f64;
                }
            }
            let (pos, yaw, done) = (w.walk.pos, w.walk.yaw, w.walk.done());
            let body = if done {
                // Arrived before the plan's walking time is up: stand there.
                Body { posture: Posture::Standing, state: PersonState::Standing, pos, yaw, support_m: 0.0, asleep: false, hands }
            } else {
                let state = if hands == Hands::Grip { PersonState::WalkingWithAid } else { PersonState::Walking };
                Body { posture: Posture::Walking, state, pos, yaw, support_m: 0.0, asleep: false, hands }
            };
            // Still walking at the end of the planned last leg: the rest of the night waits.
            if !done && !next_walking && pt + dt as f64 >= span.end_s {
                self.delay_s += dt as f64;
            }
            self.walk = Some(w);
            return body;
        }
        // Arrived at a seat standing (the toilet is one) or at the basin: at
        // its standing pose, facing its way (the walk's end), they let go and
        // sit down (the walker stays in front of the seat) or stand there.
        // Not yet there (a night that starts standing at the place, facing
        // elsewhere), they walk onto it first (`settle`); with the walker
        // not yet on its grip pose they wait for it.
        let into_bathroom = span.act.state == PersonState::InBathroom && now.state != PersonState::InBathroom;
        let at_basin = span.act.state == PersonState::InBathroom && self.at == Place::Basin;
        if ((is_seated_at(span.act.state, self.at) || at_basin) && now.posture != Posture::Sitting) || into_bathroom {
            if let Some(a) = self.seat_approach(span.act.state, self.at) {
                let s = a.stand;
                let there = vigil_nav::geom::dist([s.x, s.y], now.pos) <= vigil_world::world::AID_AT_M && vigil_nav::geom::wrap(s.yaw - now.yaw).abs() <= vigil_world::world::AID_AT_RAD;
                let standing = Body { posture: Posture::Standing, state: PersonState::Standing, support_m: 0.0, asleep: false, ..now };
                if !there || self.settle.is_some() {
                    self.delay_s += dt as f64;
                    let mut w = self.settle.take().unwrap_or_else(|| self.walk_to(nav, who, &now, self.at, &ctx));
                    let walker = self.walker(who, &ctx);
                    w.step(&mut self.give_way, nav, &walker, now.hands == Hands::Grip, t, dt);
                    let (pos, yaw) = (w.walk.pos, w.walk.yaw);
                    self.settle = (!w.walk.done()).then_some(w);
                    let state = if now.hands == Hands::Grip { PersonState::WalkingWithAid } else { PersonState::Walking };
                    return Body { posture: Posture::Walking, state, pos, yaw, ..standing };
                }
                // With it on the grips, it must be on its grip pose (the
                // robot may still have it): at most max_wait_for_aid_s.
                let walker_in_hand = now.hands != Hands::Grip || ctx.walker.is_some_and(|w| aid::at(w, aid::grip_pose(now.pos, now.yaw)));
                if !walker_in_hand && self.held_s <= self.max_wait_for_aid_s {
                    self.held_s += dt;
                    self.delay_s += dt as f64;
                    return standing;
                }
                self.held_s = 0.0;
            }
        }
        let stand = if span.act.state == PersonState::Standing {
            let spot = match now.state {
                PersonState::SittingOnBedEdge | PersonState::SittingInBed | PersonState::LyingInBed => self.places.walk_target(Place::Bed),
                PersonState::SittingInChair if self.places.seat(self.at).is_some() => self.places.walk_target(self.at),
                PersonState::InBathroom if self.at == Place::Bathroom => self.places.walk_target(Place::Bathroom),
                _ => now.pos,
            };
            *self.stand_at.get_or_insert(spot)
        } else {
            self.stand_at = None;
            now.pos
        };
        let here = (stand, now.yaw);
        let (posture, pos, yaw, support_m) =
            settled_pose(span.act.state, self.at, &self.places, self.bed_yaw, self.edge_yaw, self.up_yaw, here);
        Body {
            posture,
            state: span.act.state,
            pos,
            yaw,
            support_m,
            asleep: span.act.asleep,
            // Sitting, lying or in the bathroom, the aid is let go where it is.
            hands: if now.hands == Hands::Grip && span.act.state == PersonState::Standing { Hands::Grip } else { Hands::Off },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aid::TestWalker;
    use crate::layout;
    use crate::plan::NightPlan;
    use crate::resident::WingResident;
    use core::f32::consts::{FRAC_PI_2, PI};
    use vigil_day::residents::roster;
    use vigil_day::timeline::Act;

    /// What a resident settled at `p` does (vigil-day's planner, `settled`).
    fn settled_state(p: Place) -> PersonState {
        match p {
            Place::Bed => PersonState::SittingOnBedEdge,
            Place::Bathroom | Place::Basin => PersonState::InBathroom,
            Place::Armchair | Place::Sofa | Place::DiningChair => PersonState::SittingInChair,
            Place::RobotDock => PersonState::Standing,
        }
    }

    /// The wing and its residents' walk planning (`walks`), built once.
    struct Home {
        wing: layout::Wing,
        nav: std::cell::RefCell<PeopleNav>,
    }

    fn home() -> Home {
        let wing = layout::build();
        let nav = std::cell::RefCell::new(PeopleNav::of(&wing));
        Home { wing, nav }
    }

    /// Resident `number`'s routine in apartment slot `slot` (wing frame),
    /// one walk as vigil-day plans it: settled at `from`, up (from a seat,
    /// the toilet one of them since B19), the walk with the walker for the
    /// floor plan's time at their rates,
    /// settled at `to`; the robot docked at its dock (`robot_docked`). Steps
    /// until settled at `to` with the pelvis at rest there, or `until_s`;
    /// `each` sees every step: (t, resident, walker, robot). The walk's
    /// planned arrival, and the settling time or None.
    fn walk_between(
        home: &Home,
        (slot, number): (usize, u32),
        (from, to): (Place, Place),
        robot_docked: bool,
        until_s: f32,
        mut each: impl FnMut(f32, &WingResident, Pose2, Option<[f32; 2]>),
    ) -> (f64, Option<f32>) {
        let Home { wing, nav } = home;
        let mut nav = nav.borrow_mut();
        let profile = roster().into_iter().find(|p| p.number == number).unwrap();
        let s = &wing.slots[slot];
        let pl = &s.placement;
        let mut spans: Vec<Span> = Vec::new();
        let push = |spans: &mut Vec<Span>, state: PersonState, room, secs: f64| {
            let at = spans.last().map_or(0.0, |s| s.end_s);
            spans.push(Span { start_s: at, end_s: at + secs, act: Act::awake(state, room) });
        };
        push(&mut spans, settled_state(from), from.room(), 2.0);
        push(&mut spans, PersonState::Standing, from.room(), 3.0);
        let route = nav.floor_plan.walk(true, from, to).expect("a planned walk");
        let walk_s = route.legs.iter().map(|l| route.leg_s(l, &profile.rates()).round().max(1.0) as f64).sum();
        push(&mut spans, PersonState::WalkingWithAid, from.room(), walk_s);
        let arrive = spans.last().map_or(0.0, |s| s.end_s);
        push(&mut spans, settled_state(to), to.room(), until_s as f64 + 3600.0);
        let night = RoutineNight { spans, arrivals: vec![(0.0, from), (arrive, to)] };
        let places = RoutinePlaces::new(&wing.apartment.layout, &nav.floor_plan, s.places, pl);
        let robot = robot_docked.then_some(places.dock);
        let script = vigil_world::resident::script::Script::default();
        let f = Follower::new(
            night,
            places.clone(),
            profile.aid_parking,
            profile.rates(),
            script.max_wait_for_aid_s,
            pl.yaw_to_wing(PI),
            pl.yaw_to_wing(-FRAC_PI_2),
            pl.yaw_to_wing(0.0),
        );
        let mut walker = TestWalker::at(f.walker_start().expect("a walker user"));
        let mut r = WingResident::with_routine("r", slot, NightPlan::routine(profile), s.places, s.placement, wing.lounge, f);
        let rest = match to {
            Place::Bed => s.places.bed_edge,
            // In the bathroom they sit on the toilet (or stand at the basin).
            Place::Bathroom => s.places.toilet_seat,
            Place::Basin => s.places.basin_front,
            seat => places.seat(seat).expect("a seat").pelvis,
        };
        let dt = 0.01;
        for k in 0..(until_s / dt) as usize {
            let t = k as f32 * dt;
            let ctx = ResidentCtx { walker: Some(walker.w), robot, ..Default::default() };
            r.step(t, dt, ctx, &mut nav);
            walker.step(r.hands, r.pos, r.yaw, r.walk_speed_m_s(), dt);
            each(t, &r, walker.w, robot);
            if t > arrive as f32 && r.state == settled_state(to) && vigil_nav::geom::dist(r.pos, rest) <= vigil_world::world::AID_AT_M {
                return (arrive, Some(t));
            }
        }
        (arrive, None)
    }

    /// The walks of the matrix (#79, N-05): in every apartment of the wing
    /// (both rows' placements) a walker user (their speeds, 0.30 to 0.45
    /// m/s, spread over the apartments) walks to every place they go to
    /// (the bed's edge from its standing point, the armchair, the sofa, the
    /// dining chair, the toilet) from every other, with the robot docked.
    /// `each` sees every step: (the walk, t, resident, walker, robot). Each
    /// walk, its planned arrival and when it settled.
    fn walk_matrix(home: &Home, mut each: impl FnMut(&str, f32, &WingResident, Pose2, Option<[f32; 2]>)) -> Vec<(String, f64, Option<f32>)> {
        let walker_users: Vec<u32> = roster().iter().filter(|p| p.uses_walking_aid).map(|p| p.number).collect();
        let mut out = Vec::new();
        for slot in 0..home.wing.slots.len() {
            let number = walker_users[slot % walker_users.len()];
            for &to in &Place::WITH_WALKER {
                for &from in Place::WITH_WALKER.iter().filter(|&&f| f != to) {
                    let label = format!("apt-{} resident {number} {from:?} -> {to:?}", slot + 1);
                    let (arrive, sat) = walk_between(home, (slot, number), (from, to), true, 400.0, |t, r, w, robot| each(&label, t, r, w, robot));
                    out.push((label, arrive, sat));
                }
            }
        }
        out
    }

    /// The defect (#79, the routine window of day 8 at 03:13): resident 7,
    /// a walker user, walks from the bathroom to the bed in apartment 7 with
    /// the robot docked (then 0.89 m from the bed's standing point, side-on;
    /// now at N-06's docking pose, backed on, 0.95 m). They arrive and sit
    /// on the bed edge (they used to freeze beside the robot, walking, for
    /// the rest of the night).
    #[test]
    fn resident_7_walks_from_the_bathroom_to_the_bed_past_the_docked_robot_and_sits() {
        let mut last = None;
        let (_, sat) = walk_between(&home(), (6, 7), (Place::Bathroom, Place::Bed), true, 300.0, |t, r, _, _| last = Some((t, r.state, r.pos)));
        assert!(sat.is_some(), "never sat on the bed edge: {last:?}");
    }

    /// #79 over the matrix (`walk_matrix`): every walk arrives and sits (or
    /// goes in) within `SETTLE_S` of its planned arrival [D: the sit-down
    /// and the planned time's rounding to the second, leg by leg]; no step
    /// moves the pelvis farther than the night check's bound
    /// (`motion::step_bound_m`), or, while they are up, turns it faster
    /// than the walk's turn rate cap. (Sitting down sideways on the dining
    /// chair, the body turns to face the table at once: a known gap, design
    /// §4.)
    #[test]
    fn walker_users_reach_every_seat_past_the_docked_robot_in_every_apartment() {
        const SETTLE_S: f32 = 15.0;
        let home = home();
        let dt = 0.01;
        let up = |s: PersonState| matches!(s, PersonState::Standing | PersonState::Walking | PersonState::WalkingWithAid);
        let mut faults: std::collections::BTreeMap<String, String> = Default::default();
        let mut prev: Option<([f32; 2], f32, PersonState)> = None;
        let walks = walk_matrix(&home, |label, t, r, _, _| {
            if t == 0.0 {
                prev = None;
            }
            if let Some((p, y, s)) = prev.replace((r.pos, r.yaw, r.state)) {
                let (moved, turned) = (vigil_nav::geom::dist(p, r.pos), vigil_nav::geom::wrap(r.yaw - y).abs());
                if moved > crate::motion::step_bound_m(r.walk_speed_m_s(), dt) {
                    faults.entry(label.to_string()).or_insert(format!("{t:.2} s: the pelvis moved {moved:.4} m ({:?})", r.state));
                } else if up(s) && up(r.state) && turned > vigil_world::walk::TURN_RATE_RAD_S * dt + 1e-6 {
                    faults.entry(label.to_string()).or_insert(format!("{t:.2} s: turned {turned:.4} rad ({:?})", r.state));
                }
            }
        });
        let mut latest = f32::NEG_INFINITY;
        let mut failures = Vec::new();
        for (label, arrive, sat) in &walks {
            match (sat, faults.get(label)) {
                (Some(t), None) if t - *arrive as f32 <= SETTLE_S => latest = latest.max(t - *arrive as f32),
                (sat, fault) => failures.push(format!("{label}: planned to arrive at {arrive:.1} s, settled {sat:?}, {fault:?}")),
            }
        }
        assert!(failures.is_empty(), "{} of {} walks: {failures:#?}", failures.len(), walks.len());
        assert_eq!(walks.len(), 160);
        eprintln!("{} walks, all settled at most {latest:.1} s after their planned arrival", walks.len());
    }

    /// [N-05, the pass rule] Walker users' walks keep the walker and the
    /// body out of the wing's walls and furniture (design #145 §6). It was
    /// the ratchet of walks planned for the pelvis only (the people map,
    /// 0.22 m), with the walker reaching 0.70 m ahead and 0.275 m to each
    /// side: over the 160 walks on 2026-11-14 the walker went over 1 mm into
    /// something in every walk, walking steps over 1 cm, 5 cm and 10 cm in
    /// 74 861, 43 004 and 9 822; with the N-07 en-suite (2026-11-17, before
    /// the lattice) the walker went 0.464 m into the basin at the toilet's
    /// approach. Now each walk is a lattice plan of the walker user's
    /// footprint (`walks`), and over the matrix (`walk_matrix`), at every
    /// 0.01 s step, the walker's box and the body's disc go at most
    /// `pass_rule::DEPTH_M` into anything, the walker let go at its rest
    /// pose included, and the walker never comes into the docked robot
    /// (`pass_rule::ROBOT_GAP_M`). The name is the ratchet's (the landing
    /// ledger's entry names it).
    #[test]
    fn n_05_walker_user_paths_are_planned_for_the_pelvis_only() {
        use crate::walks::pass_rule::Audit;
        let home = home();
        let mut audits: Vec<Audit> = (0..home.wing.slots.len()).map(|_| Audit::of(&home.wing.layout)).collect();
        let walks = walk_matrix(&home, |label, t, r, w, robot| audits[r.slot].step(&|| format!("{label} at {t:.2} s"), r, Some(w), robot));
        let unsettled: Vec<&String> = walks.iter().filter(|w| w.2.is_none()).map(|w| &w.0).collect();
        assert!(unsettled.is_empty(), "never settled: {unsettled:?}");
        let mut faults = Vec::new();
        for (slot, a) in audits.iter().enumerate() {
            eprintln!("apt-{}: {}", slot + 1, a.line());
            faults.extend(a.faults());
        }
        assert!(faults.is_empty(), "N-05: {faults:#?}");
    }

    /// The walk off the toilet (B31d r3): resident 1 in apt-1, settled on
    /// the toilet, stands up (the pelvis's transfer to the toilet's standing
    /// pose S, `WingResident::in_transfer`), and only then walks to the bed,
    /// from S. Whenever the body's disc is over the toilet's box the pelvis is
    /// seated or in that transfer, where the pass rule does not judge the body
    /// (`walks::pass_rule`); at the first walking step it is on S, the disc
    /// `gait::SEAT_GAP_M` off the toilet. (The pelvis-only walks set off
    /// walking from the seat itself, the body 0.42 m into the toilet.) Prints
    /// the pose and the margin at 2.00 s and at the first walking step.
    #[test]
    fn a_walk_off_the_toilet_starts_on_its_standing_pose_clear_of_it() {
        use crate::give_way::BODY_RADIUS_M;
        let home = home();
        let s = &home.wing.slots[0];
        let pl = s.placement;
        let toilet = home.wing.layout.furniture.iter().find(|f| f.id == format!("{}/toilet", s.id)).map(vigil_world::footprint::furniture_rect).expect("the toilet");
        let stand = home.nav.borrow().floor_plan.approach(Place::Bathroom).stand;
        let (mut first_walk, mut judged_over) = (None, Vec::new());
        let (_, sat) = walk_between(&home, (0, 1), (Place::Bathroom, Place::Bed), true, 400.0, |t, r, _, _| {
            let gap = toilet.disc_gap(r.pos, BODY_RADIUS_M);
            let judged = r.posture == Posture::Walking || (r.posture == Posture::Standing && !r.in_transfer());
            let at = format!("{t:.2} s: {:?} {:?}, in a transfer {}, the pelvis at {:?} (apartment frame) facing {:.3} rad, the body {gap:+.4} m from the toilet's box", r.state, r.posture, r.in_transfer(), pl.to_local(r.pos), pl.yaw_to_local(r.yaw));
            if (t - 2.0).abs() < 1e-3 {
                println!("{at}");
            }
            if judged && gap < 0.0 {
                judged_over.push(at.clone());
            }
            if first_walk.is_none() && r.posture == Posture::Walking {
                println!("the first walking step, {at}");
                first_walk = Some((pl.to_local(r.pos), gap));
            }
        });
        assert!(sat.is_some(), "never sat on the bed edge");
        assert!(judged_over.is_empty(), "{judged_over:#?}");
        let (p, gap) = first_walk.expect("a walk");
        assert!(vigil_nav::geom::dist(p, [stand.x, stand.y]) <= vigil_world::world::AID_AT_M && gap >= 0.0, "{p:?}, {gap}");
    }

    #[test]
    fn a_routine_night_covers_19_to_07_without_gaps_and_varies_by_night() {
        let apt = vigil_world::apartment::build();
        let fp = FloorPlan::new(&apt);
        let p = &roster()[1];
        let a = routine_night(p, &fp, vigil_day::DEFAULT_SEED, 0);
        assert_eq!(a.spans.first().map(|s| s.start_s), Some(0.0));
        assert_eq!(a.spans.last().map(|s| s.end_s), Some(NIGHT_S as f64));
        for w in a.spans.windows(2) {
            assert_eq!(w[0].end_s, w[1].start_s, "gap or overlap at {}", w[0].end_s);
        }
        assert!(a.spans.iter().any(|s| s.act.asleep), "asleep at some point");
        assert!(a.arrivals.iter().any(|(_, p)| *p == Place::Bed), "goes to bed");
        let b = routine_night(p, &fp, vigil_day::DEFAULT_SEED, 1);
        assert_ne!(a.spans, b.spans, "two nights are not the same night");
        let again = routine_night(p, &fp, vigil_day::DEFAULT_SEED, 1);
        assert_eq!(b.spans, again.spans, "the same seed gives the same night");
    }

    /// Bathroom work item 0: a carer at the bathroom door for a long stay
    /// brings the routine resident out now, as the scripted resident comes
    /// out (resident.rs InBathroom); with no carer the stay runs to its
    /// planned end.
    #[test]
    fn a_carer_at_the_bathroom_door_brings_the_routine_resident_out_now() {
        use core::f32::consts::{FRAC_PI_2, PI};
        use vigil_day::timeline::{Act, Room};
        let wing = crate::layout::build();
        let s = &wing.slots[0];
        let pl = &s.placement;
        let mut nav = PeopleNav::of(&wing);
        let places = RoutinePlaces::new(&wing.apartment.layout, &nav.floor_plan, s.places, pl);
        let night = RoutineNight {
            spans: vec![
                Span { start_s: 0.0, end_s: 600.0, act: Act::awake(PersonState::InBathroom, Room::Bathroom) },
                // Up from the toilet, as the day's planner has it (`stand_up`), then the walk.
                Span { start_s: 600.0, end_s: 605.0, act: Act::awake(PersonState::Standing, Room::Bathroom) },
                Span { start_s: 605.0, end_s: 700.0, act: Act::awake(PersonState::Walking, Room::Bedroom) },
                Span { start_s: 700.0, end_s: NIGHT_S as f64, act: Act::awake(PersonState::Standing, Room::Bedroom) },
            ],
            arrivals: vec![(0.0, Place::Bathroom), (700.0, Place::Bed)],
        };
        let dt = 0.01;
        // The state at 120 s, and whether they are on (or done with) the walk back to bed.
        let mut run = |carer_from: Option<f32>| {
            let mut f = Follower::new(night.clone(), places.clone(), None, Rates::new(0.6, false), 30.0, pl.yaw_to_wing(PI), pl.yaw_to_wing(-FRAC_PI_2), pl.yaw_to_wing(0.0));
            let mut b = f.start_body();
            let mut t = 0.0f32;
            while t < 120.0 {
                let ctx = ResidentCtx { staff_at_bathroom: carer_from.is_some_and(|c| t >= c), ..Default::default() };
                b = f.step(t, dt, b, ctx, &mut nav, "r");
                t += dt;
            }
            (b.state, f.walking_to_bed())
        };
        let (alone, _) = run(None);
        assert_eq!(alone, PersonState::InBathroom, "no carer: the planned 600 s stay runs on");
        let (with_carer, back_to_bed) = run(Some(60.0));
        assert_ne!(with_carer, PersonState::InBathroom, "a carer at the door from 60 s: out by 120 s");
        assert!(back_to_bed, "on the walk back to bed");
    }

    /// The night the toilet-visit tests drive the routine with: from the bed
    /// to the toilet, then (without a walker) to the basin, and back to the
    /// bed to stand there until the night ends.
    fn toilet_visit_night(walker_user: bool) -> RoutineNight {
        use vigil_day::timeline::{Act, Room};
        let span = |a: f64, z: f64, state: PersonState, room: Room| Span { start_s: a, end_s: z, act: Act::awake(state, room) };
        let mut spans = vec![
            span(0.0, 60.0, PersonState::Walking, Room::Bathroom),
            span(60.0, 200.0, PersonState::InBathroom, Room::Bathroom),
            span(200.0, 205.0, PersonState::Standing, Room::Bathroom),
        ];
        let mut arrivals = vec![(0.0, Place::Bed), (60.0, Place::Bathroom)];
        let back_at = if walker_user {
            260.0
        } else {
            spans.push(span(205.0, 215.0, PersonState::Walking, Room::Bathroom));
            spans.push(span(215.0, 245.0, PersonState::InBathroom, Room::Bathroom));
            arrivals.push((215.0, Place::Basin));
            300.0
        };
        let from = spans.last().unwrap().end_s;
        spans.push(span(from, back_at, PersonState::Walking, Room::Bedroom));
        spans.push(span(back_at, NIGHT_S as f64, PersonState::Standing, Room::Bedroom));
        arrivals.push((back_at, Place::Bed));
        RoutineNight { spans, arrivals }
    }

    /// Bathroom work item 1: a toilet visit as the planner plans it
    /// (`Planner::bathroom_visit`). Resident 1 (walker) and resident 2 (no
    /// walker) sit on the toilet, at its seat and height, facing its way;
    /// the walker stays within reach while she sits. Resident 2 then stands
    /// at the basin facing it; resident 1 never goes there. The pelvis never
    /// moves faster than they walk (the night check's bound), and both
    /// leave the bathroom.
    #[test]
    fn a_toilet_visit_sits_on_the_toilet_and_washes_at_the_basin_without_a_walker() {
        use crate::aid::TestWalker;
        use crate::plan::NightPlan;
        use crate::resident::WingResident;
        use core::f32::consts::{FRAC_PI_2, PI};
        let wing = crate::layout::build();
        let s = &wing.slots[0];
        let pl = &s.placement;
        let b = &s.places;
        let mut nav = PeopleNav::of(&wing);
        for profile in roster().into_iter().take(2) {
            let walker_user = profile.uses_walking_aid;
            let places = RoutinePlaces::new(&wing.apartment.layout, &nav.floor_plan, s.places, pl);
            let follower = Follower::new(toilet_visit_night(walker_user), places, profile.aid_parking, profile.rates(), 30.0, pl.yaw_to_wing(PI), pl.yaw_to_wing(-FRAC_PI_2), pl.yaw_to_wing(0.0));
            let mut walker = follower.walker_start().map(TestWalker::at);
            let speed = profile.walk_speed_m_s;
            let mut r = WingResident::with_routine(&profile.id(), 0, NightPlan::routine(profile.clone()), s.places, s.placement, wing.lounge, follower);
            let (dt, mut t) = (0.01f32, 0.0f32);
            let (mut seated, mut at_basin) = (false, false);
            while t < 600.0 {
                let before = r.pos;
                let ctx = crate::resident::ResidentCtx { walker: walker.as_ref().map(|w| w.w), ..Default::default() };
                r.step(t, dt, ctx, &mut nav);
                if let Some(w) = walker.as_mut() {
                    w.step(r.hands, r.pos, r.yaw, speed, dt);
                }
                let moved = (r.pos[0] - before[0]).hypot(r.pos[1] - before[1]);
                assert!(moved <= speed * dt + 1e-3, "{t:.2} s: the pelvis moved {moved:.4} m in a step");
                let near = |q: [f32; 2]| (r.pos[0] - q[0]).hypot(r.pos[1] - q[1]) < 1e-3;
                if r.state == PersonState::InBathroom && r.posture == Posture::Sitting && near(b.toilet_seat) {
                    seated = true;
                    assert!((r.support_m - vigil_world::apartment::TOILET_SEAT_M).abs() < 1e-6, "on the seat's height: {}", r.support_m);
                    assert!(vigil_nav::geom::wrap(r.yaw - b.toilet_yaw).abs() < 1e-4, "facing the toilet's way");
                    if let Some(w) = &walker {
                        assert!(aid::within_reach(w.w, r.pos), "{t:.2} s: the walker out of reach on the toilet");
                    }
                }
                if r.state == PersonState::InBathroom && r.posture == Posture::Standing && near(b.basin_front) {
                    at_basin = true;
                    assert!(!walker_user, "a walker user at the basin");
                }
                t += dt;
            }
            assert!(seated, "resident {}: never seated on the toilet", profile.number);
            assert_eq!(at_basin, !walker_user, "resident {}: at the basin {at_basin}", profile.number);
            assert_ne!(r.state, PersonState::InBathroom, "resident {} still in the bathroom", profile.number);
        }
    }

    /// The bathroom door on a routine toilet visit (door.rs): resident 2
    /// (habit: closed) closes it once in, after the walk in, opens it fully
    /// to come out and comes near the doorway only once it is open; resident
    /// 1 (walker, habit: open) leaves it open throughout. The door never
    /// turns faster than `DOOR_RATE_RAD_S` and is left open behind them.
    #[test]
    fn on_a_toilet_visit_resident_2_closes_the_door_and_opens_it_to_leave_and_resident_1_leaves_it_open() {
        use crate::aid::TestWalker;
        use crate::door::{BathDoor, DOOR_RATE_RAD_S};
        use crate::plan::NightPlan;
        use crate::resident::WingResident;
        use core::f32::consts::{FRAC_PI_2, PI};
        use vigil_contract::door::{DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
        use vigil_day::residents::BathDoorHabit;
        let wing = crate::layout::build();
        let s = &wing.slots[0];
        let pl = &s.placement;
        let mut nav = PeopleNav::of(&wing);
        let bathroom = wing.layout.rooms.iter().find(|r| r.id == format!("{}/bathroom", s.id)).unwrap();
        for profile in roster().into_iter().take(2) {
            let places = RoutinePlaces::new(&wing.apartment.layout, &nav.floor_plan, s.places, pl);
            let follower = Follower::new(toilet_visit_night(profile.uses_walking_aid), places, profile.aid_parking, profile.rates(), 30.0, pl.yaw_to_wing(PI), pl.yaw_to_wing(-FRAC_PI_2), pl.yaw_to_wing(0.0));
            let mut walker = follower.walker_start().map(TestWalker::at);
            let (number, habit, speed) = (profile.number, profile.bath_door, profile.walk_speed_m_s);
            let mut r = WingResident::with_routine(&profile.id(), 0, NightPlan::routine(profile.clone()), s.places, s.placement, wing.lounge, follower);
            let mut door = BathDoor::new();
            let (dt, mut t) = (0.01f32, 0.0f32);
            let (mut habit_set, mut closed_inside, mut came_out, mut was_inside, mut lowest) = (false, false, false, false, DOOR_OPEN_RAD);
            while t < 600.0 {
                let ctx = ResidentCtx { walker: walker.as_ref().map(|w| w.w), bath_door_rad: door.open_rad(), ..Default::default() };
                r.step(t, dt, ctx, &mut nav);
                if let Some(w) = walker.as_mut() {
                    w.step(r.hands, r.pos, r.yaw, speed, dt);
                }
                if r.bath_door_set == Some(habit.open_rad()) && !habit_set && habit != BathDoorHabit::Open {
                    habit_set = true;
                    assert!(bathroom.contains(r.pos) && r.posture != Posture::Walking, "{t:.2} s: the habit before the walk in was done, at {:?}", r.pos);
                }
                let before = door.open_rad();
                door.step(r.bath_door_set, false, dt);
                assert!((door.open_rad() - before).abs() <= DOOR_RATE_RAD_S * dt + 1e-6, "{t:.2} s: the door turned {} rad", door.open_rad() - before);
                lowest = lowest.min(door.open_rad());
                let inside = r.in_bathroom();
                closed_inside |= inside && door.open_rad() == DOOR_CLOSED_RAD;
                if !door.is_open() {
                    // Not through a door that is not open: away from the doorway (x 4.44–4.56).
                    let x = pl.to_local(r.pos)[0];
                    assert!(inside && x > 4.9, "resident {number} at {t:.2} s by the doorway (x {x:.2}) with the door at {} rad", door.open_rad());
                }
                if was_inside && !inside {
                    came_out = true;
                }
                was_inside = inside;
                t += dt;
            }
            assert!(came_out, "resident {number} came out of the bathroom");
            assert!(door.is_open(), "resident {number}: left open behind them");
            match habit {
                BathDoorHabit::Closed => assert!(habit_set && closed_inside, "resident {number}: closed it while inside"),
                BathDoorHabit::Open => assert_eq!(lowest, DOOR_OPEN_RAD, "resident {number}: left it open"),
                BathDoorHabit::Ajar => unreachable!("residents 1 and 2"),
            }
        }
    }

    #[test]
    fn a_29_hour_window_joins_two_midnights_and_matches_the_nights_inside_it() {
        let apt = vigil_world::apartment::build();
        let fp = FloorPlan::new(&apt);
        let p = &roster()[2];
        // 19:00 on day 0 to 24:00 on day 1.
        let w = routine_window(p, &fp, vigil_day::DEFAULT_SEED, 0, NIGHT_START_S, 29 * 3600);
        assert_eq!(w.spans.last().map(|s| s.end_s), Some(29.0 * 3600.0));
        for s in w.spans.windows(2) {
            assert_eq!(s[0].end_s, s[1].start_s, "gap at {}", s[0].end_s);
        }
        // Its first 12 hours are night 0.
        let n0 = routine_night(p, &fp, vigil_day::DEFAULT_SEED, 0);
        let twelve: Vec<_> = w.spans.iter().filter(|s| s.start_s < NIGHT_S as f64).cloned().collect();
        let last = twelve.len() - 1;
        assert_eq!(&twelve[..last], &n0.spans[..last]);
    }
}
