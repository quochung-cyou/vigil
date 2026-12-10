//! One resident's night, in wing coordinates, walking lattice plans at
//! their own rates (`walks`). Two kinds of night, one body:
//! - scripted (the showcase night): the phases of their plan (plan.rs), a
//!   behaviour model [D] with the episode script's timings;
//! - routine (12-hour nights): their seeded daily routine from vigil-day,
//!   carried out by `routine::Follower`.
//!
//! Reactions depend on the world (the walking aid in reach, staff helping,
//! checking or escorting). The truth (state changes, asleep or awake) is
//! kept for scoring only.

use crate::aid::{self, Hands, Take};
use crate::give_way::GiveWay;
use crate::placement::Placement;
use crate::plan::{NightKind, NightPlan};
use crate::routine::{Body, Follower};
use crate::transfer::Transfer;
use crate::walks::{PeopleNav, Walker, Walking};
use core::f32::consts::{FRAC_PI_2, PI};
use std::collections::VecDeque;
use vigil_contract::Posture;
use vigil_core::state::PersonState;
use vigil_day::places::Place;
use vigil_day::residents::AidParking;
use vigil_nav::Pose2;
use vigil_world::apartment::Places;
use vigil_world::breathing::BreathingState;
use vigil_world::gait::WalkGoal;
use vigil_world::resident::body_points::{self, TorsoPoints};
use vigil_world::resident::script::Script;

/// What the resident reacts to.
#[derive(Clone, Copy, Debug)]
pub struct ResidentCtx {
    /// Their walking aid where it truly is (wing frame), as they see it (#79;
    /// reach is theirs to judge, `aid::within_reach`, the World's own rule). None:
    /// no walker, as in a test's context; the home's is always there
    /// (`Apt::walker_seen`).
    pub walker: Option<Pose2>,
    /// The apartment's robot's base centre (wing frame), which they give way to.
    pub robot: Option<[f32; 2]>,
    /// Staff are with them on the floor, ready to help them up.
    pub staff_helping: bool,
    /// Staff have come to the bathroom door.
    pub staff_at_bathroom: bool,
    /// Staff have reached them and will walk them back.
    pub staff_escorting: bool,
    /// Their apartment's bathroom door's angle now (door.rs): they come out
    /// of the bathroom only once it is open.
    pub bath_door_rad: f32,
}

impl Default for ResidentCtx {
    /// Nothing around them, and the bathroom door as every run starts: open.
    fn default() -> Self {
        ResidentCtx {
            walker: None,
            robot: None,
            staff_helping: false,
            staff_at_bathroom: false,
            staff_escorting: false,
            bath_door_rad: vigil_contract::door::DOOR_OPEN_RAD,
        }
    }
}

#[derive(Clone, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
enum Phase {
    Asleep,
    SittingUp { until: f32 },
    SittingInBed { until: f32 },
    ToEdge { until: f32 },
    OnEdge { since: f32 },
    LyingBack { until: f32 },
    StandingUp { until: f32 },
    WalkToBathroom(Walking),
    /// At the toilet's standing pose, facing away from it (the walk's end):
    /// letting go and sitting on it once the walker is on its grip pose.
    ToToilet { until: Option<f32> },
    /// Seated on the toilet until `until` (None: until a carer comes for
    /// the long stay).
    OnToilet { until: Option<f32> },
    /// Standing up from the toilet, back in front of it. `back`: then the
    /// night's walk back (`WalkBack`), else the walk to bed with a carer.
    OffToilet { back: bool },
    /// Without a walker: across to the basin, then washing there.
    ToBasin { walk: Walking, back: bool },
    AtBasin { until: f32, back: bool },
    WalkBack(Walking),
    Falling { until: f32 },
    OnFloor,
    SittingOnFloor { until: f32 },
    StandingFromFloor { until: f32 },
    Wandering(Walking),
    WaitingInLounge,
    WalkToBed(Walking),
    /// Back at the bed's standing point, facing away from the bed (the
    /// walk's end): letting go and sitting once the walker is on its grip pose.
    AtBed,
    EdgeAgain { until: f32 },
    /// Standing, about to walk: taking hold of the walker first (#79).
    TakeHold { since: f32, then: Then },
    BackAsleep,
}

/// Where a walk that waits on taking hold of the walker goes.
#[derive(Clone, Copy, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
enum Then {
    Bathroom,
    Lounge,
    Bed,
    /// From the bathroom, the night's walk back to bed (`WalkBack`).
    BackFromBathroom,
}

/// Sitting on the bed edge before standing up, at least, seconds [D].
const EDGE_DWELL_S: f32 = 3.0;
/// The wanderer stops in the lounge facing this way, wing frame, rad [D:
/// south; a walk ends turned to its goal's heading, and nothing in the
/// lounge sets one].
const LOUNGE_FACING_RAD: f32 = -FRAC_PI_2;
/// Breadcrumb spacing for the escort trail, metres.
const TRAIL_STEP_M: f32 = 0.05;
const TRAIL_LEN: usize = 400;
/// A settled place this close to where the pelvis is (or is heading) is the
/// same place, metres: closer than any two of the bed's places.
const SAME_PLACE_M: f32 = 1e-3;

/// The state a pelvis transfer is timed by (`Transfer`): in the bathroom,
/// seated on the toilet is a seat, standing (at the basin, in front of the
/// toilet) is standing.
fn transfer_state(state: PersonState, posture: Posture) -> PersonState {
    match (state, posture) {
        (PersonState::InBathroom, Posture::Sitting) => PersonState::SittingInChair,
        (PersonState::InBathroom, _) => PersonState::Standing,
        (s, _) => s,
    }
}

/// Helped to sit up from lying on the floor (the post-fall checks done): seated where they lay, turned a right
/// angle clockwise from their lying yaw (pelvis to head), so their legs lie toward the side the `LyingOnFloor`
/// clip's arms and bent knees are on (unchanged here; #254 names it). The posture, the state and the yaw; a
/// kneeling carer in the way of it stands aside first (staff.rs `make_room`, `posture::sat_up_pose`).
pub fn sat_up_from_floor(lying_yaw: f32) -> (Posture, PersonState, f32) {
    (Posture::Sitting, PersonState::SittingOnFloor, lying_yaw - FRAC_PI_2)
}

pub struct WingResident {
    pub id: String,
    /// Index of their apartment slot.
    pub slot: usize,
    pub plan: NightPlan,
    pub pos: [f32; 2],
    pub yaw: f32,
    pub posture: Posture,
    pub state: PersonState,
    pub support_m: f32,
    /// What their hands do with the walking aid (#79).
    pub hands: Hands,
    pub breathing: BreathingState,
    pub torso: TorsoPoints,
    /// Every change of true state: (t, state), for scoring.
    pub transitions: Vec<(f32, PersonState)>,
    /// Truly asleep now (scoring only).
    pub asleep: bool,
    /// Every change of `asleep`: (t, asleep), sleep onset and waking.
    pub sleep_changes: Vec<(f32, bool)>,
    /// Recent positions, newest last, spaced TRAIL_STEP_M apart (staff follow it).
    pub trail: VecDeque<[f32; 2]>,
    /// The angle they set their bathroom door to this step, if they touched
    /// it (the apartment's door follows, door.rs): their habit once inside,
    /// fully open to come out.
    pub bath_door_set: Option<f32>,
    /// This visit's habit is done (set once in, until they are out again).
    door_habit_done: bool,
    /// About to come out of the bathroom this step (their door wanted open).
    leaving_bathroom: bool,
    phase: Phase,
    /// Since when a walk has waited on its walker not being on the grips (#79).
    held_since: Option<f32>,
    /// Giving way to the robot on their walks (#79).
    give_way: GiveWay,
    /// The pelvis on its way between two settled places (#79: never a jump).
    transfer: Option<Transfer>,
    /// A routine night (vigil-day's schedule) instead of the scripted phases.
    routine: Option<Follower>,
    script: Script,
    places: Places,
    placement: Placement,
    lounge: [f32; 2],
}

/// Everything a `WingResident` has become, for the simulator's checkpoint
/// (crate::checkpoint). Their id, slot, night plan, script, places, placement
/// and lounge are what the home built them with.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct WingResidentState {
    pos: [f32; 2],
    yaw: f32,
    posture: Posture,
    state: PersonState,
    support_m: f32,
    hands: Hands,
    breathing: BreathingState,
    torso: TorsoPoints,
    transitions: Vec<(f32, PersonState)>,
    asleep: bool,
    sleep_changes: Vec<(f32, bool)>,
    trail: VecDeque<[f32; 2]>,
    bath_door_set: Option<f32>,
    door_habit_done: bool,
    leaving_bathroom: bool,
    phase: Phase,
    held_since: Option<f32>,
    give_way: GiveWay,
    transfer: Option<Transfer>,
    routine: Option<crate::routine::FollowerState>,
}

impl WingResident {
    pub fn export_state(&self) -> WingResidentState {
        let WingResident {
            id: _,
            slot: _,
            plan: _,
            pos,
            yaw,
            posture,
            state,
            support_m,
            hands,
            breathing,
            torso,
            transitions,
            asleep,
            sleep_changes,
            trail,
            bath_door_set,
            door_habit_done,
            leaving_bathroom,
            phase,
            held_since,
            give_way,
            transfer,
            routine,
            script: _,
            places: _,
            placement: _,
            lounge: _,
        } = self;
        WingResidentState {
            pos: *pos,
            yaw: *yaw,
            posture: *posture,
            state: *state,
            support_m: *support_m,
            hands: *hands,
            breathing: breathing.clone(),
            torso: *torso,
            transitions: transitions.clone(),
            asleep: *asleep,
            sleep_changes: sleep_changes.clone(),
            trail: trail.clone(),
            bath_door_set: *bath_door_set,
            door_habit_done: *door_habit_done,
            leaving_bathroom: *leaving_bathroom,
            phase: phase.clone(),
            held_since: *held_since,
            give_way: give_way.clone(),
            transfer: transfer.clone(),
            routine: routine.as_ref().map(Follower::export_state),
        }
    }

    /// Continue from `s` (`export_state` of a resident built as this one was).
    pub fn import_state(&mut self, s: WingResidentState) -> Result<(), String> {
        let WingResidentState {
            pos,
            yaw,
            posture,
            state,
            support_m,
            hands,
            breathing,
            torso,
            transitions,
            asleep,
            sleep_changes,
            trail,
            bath_door_set,
            door_habit_done,
            leaving_bathroom,
            phase,
            held_since,
            give_way,
            transfer,
            routine,
        } = s;
        match (self.routine.as_mut(), routine) {
            (Some(f), Some(r)) => f.import_state(r),
            (None, None) => {}
            _ => return Err(format!("{}: a routine night here and not in the checkpoint, or the other way", self.id)),
        }
        self.pos = pos;
        self.yaw = yaw;
        self.posture = posture;
        self.state = state;
        self.support_m = support_m;
        self.hands = hands;
        self.breathing = breathing;
        self.torso = torso;
        self.transitions = transitions;
        self.asleep = asleep;
        self.sleep_changes = sleep_changes;
        self.trail = trail;
        self.bath_door_set = bath_door_set;
        self.door_habit_done = door_habit_done;
        self.leaving_bathroom = leaving_bathroom;
        self.phase = phase;
        self.held_since = held_since;
        self.give_way = give_way;
        self.transfer = transfer;
        Ok(())
    }

    pub fn new(
        id: &str,
        slot: usize,
        plan: NightPlan,
        places: Places,
        placement: Placement,
        lounge: [f32; 2],
    ) -> Self {
        let yaw = placement.yaw_to_wing(PI);
        let rate = 12.0 + 0.4 * plan.profile.number as f64;
        let script = Script {
            walk_speed_m_s: plan.profile.walk_speed_m_s,
            ..Script::default()
        };
        WingResident {
            id: id.into(),
            slot,
            pos: places.in_bed,
            yaw,
            posture: Posture::Lying,
            state: PersonState::LyingInBed,
            support_m: places.mattress_m,
            hands: Hands::Off,
            breathing: BreathingState::new(rate, 0.005),
            torso: body_points::torso(places.in_bed, yaw, Posture::Lying, places.mattress_m),
            transitions: vec![(0.0, PersonState::LyingInBed)],
            asleep: true,
            sleep_changes: vec![(0.0, true)],
            trail: VecDeque::from([places.in_bed]),
            bath_door_set: None,
            door_habit_done: false,
            leaving_bathroom: false,
            phase: Phase::Asleep,
            transfer: None,
            held_since: None,
            give_way: GiveWay::default(),
            routine: None,
            script,
            places,
            placement,
            lounge,
            plan,
        }
    }

    /// A resident who follows their routine night (`routine::Follower`),
    /// starting where its plan starts.
    pub fn with_routine(
        id: &str,
        slot: usize,
        plan: NightPlan,
        places: Places,
        placement: Placement,
        lounge: [f32; 2],
        follower: Follower,
    ) -> Self {
        let mut r = WingResident::new(id, slot, plan, places, placement, lounge);
        let b = follower.start_body();
        r.posture = b.posture;
        r.state = b.state;
        r.pos = b.pos;
        r.yaw = b.yaw;
        r.support_m = b.support_m;
        r.asleep = b.asleep;
        r.transitions = vec![(0.0, b.state)];
        r.sleep_changes = vec![(0.0, b.asleep)];
        r.torso = body_points::torso(b.pos, b.yaw, b.posture, b.support_m);
        r.trail = VecDeque::from([b.pos]);
        r.breathing.rate_bpm = r.routine_rate_bpm(b.state, b.asleep);
        r.routine = Some(follower);
        r
    }

    /// The routine being followed, if any.
    pub fn routine(&self) -> Option<&Follower> {
        self.routine.as_ref()
    }

    /// Resting breathing rate while asleep, per minute [D: 12-15 for older
    /// adults at rest, spread over the roster].
    fn sleeping_rate_bpm(&self) -> f64 {
        12.0 + 0.4 * self.plan.profile.number as f64
    }

    /// Breathing rate for a routine activity [D: awake in bed +3, up and
    /// about +6 per minute over the sleeping rate].
    fn routine_rate_bpm(&self, state: PersonState, asleep: bool) -> f64 {
        let base = self.sleeping_rate_bpm();
        if asleep {
            base
        } else if matches!(
            state,
            PersonState::Standing | PersonState::Walking | PersonState::WalkingWithAid | PersonState::InBathroom
        ) {
            base + 6.0
        } else {
            base + 3.0
        }
    }

    fn set_asleep(&mut self, asleep: bool, t: f32) {
        if asleep != self.asleep {
            self.sleep_changes.push((t, asleep));
            self.asleep = asleep;
        }
    }

    fn step_routine(&mut self, f: &mut Follower, t: f32, dt: f32, ctx: ResidentCtx, nav: &mut PeopleNav) {
        let now = Body { posture: self.posture, state: self.state, pos: self.pos, yaw: self.yaw, support_m: self.support_m, asleep: self.asleep, hands: self.hands };
        let b = f.step(t, dt, now, ctx, nav, &self.id);
        if b.state != self.state || b.asleep != self.asleep {
            self.breathing.rate_bpm = self.routine_rate_bpm(b.state, b.asleep);
        }
        self.set(b.posture, b.state, b.pos, b.yaw, b.support_m, t);
        self.hands = b.hands;
        self.set_asleep(b.asleep, t);
    }

    /// The pelvis is moving between two settled places (standing up, sitting
    /// down: `Transfer`), not walking.
    pub fn in_transfer(&self) -> bool {
        self.transfer.is_some()
    }

    /// Their walking speed, m/s (the plan's profile): what bounds their carrying the aid.
    pub fn walk_speed_m_s(&self) -> f32 {
        self.script.walk_speed_m_s
    }

    /// Hands on the walker's grips.
    pub fn holds_aid(&self) -> bool {
        self.hands == Hands::Grip
    }

    /// A walker user's walker for the night: where it is to be at the bed
    /// (`aid::bed_place`) for their habit; None without a walker.
    pub fn bed_place(&self) -> Option<Pose2> {
        let parking = self.plan.profile.aid_parking?;
        let p = &self.places;
        Some(aid::bed_place(parking, p.standing_at_bed, self.local_yaw(-FRAC_PI_2), p.aid_bedside, vigil_world::world::aid_bedside_yaw(p)))
    }

    /// The walker in front of the bed edge: where it is slid before standing up.
    fn in_front_of_bed(&self) -> Pose2 {
        aid::grip_pose(self.places.standing_at_bed, self.local_yaw(-FRAC_PI_2))
    }

    /// The pelvis has come to rest at `p`.
    fn at_rest_at(&self, p: [f32; 2]) -> bool {
        self.transfer.is_none() && vigil_nav::geom::dist(p, self.pos) <= vigil_world::world::AID_AT_M
    }

    /// One step of taking hold of the walker standing, at most the walk's
    /// turn rate: true once holding it, or once there is none to take (no
    /// walker, or out of reach for longer than `max_wait_for_aid_s`).
    fn take_hold(&mut self, ctx: &ResidentCtx, waited_s: f32, t: f32, dt: f32) -> bool {
        if !self.plan.profile.uses_walking_aid || self.hands == Hands::Grip {
            return true;
        }
        match aid::take_hold(self.pos, self.yaw, ctx.walker, vigil_world::walk::TURN_RATE_RAD_S * dt) {
            Take::Hold => {
                self.hands = Hands::Grip;
                true
            }
            Take::Step { pos, yaw } => {
                self.set(Posture::Standing, PersonState::Standing, pos, yaw, 0.0, t);
                false
            }
            Take::OutOfReach => waited_s > self.script.max_wait_for_aid_s,
        }
    }

    pub fn on_floor(&self) -> bool {
        matches!(
            self.state,
            PersonState::LyingOnFloor | PersonState::SittingOnFloor
        )
    }

    /// Lying in bed, asleep or not.
    pub fn in_bed(&self) -> bool {
        self.state == PersonState::LyingInBed
    }

    pub fn walking_back_to_bed(&self) -> bool {
        match &self.routine {
            Some(f) => f.walking_to_bed(),
            None => matches!(self.phase, Phase::WalkToBed(_)),
        }
    }

    pub fn waiting_in_lounge(&self) -> bool {
        self.routine.is_none() && matches!(self.phase, Phase::WaitingInLounge | Phase::Wandering(_))
    }

    pub fn in_bathroom_waiting(&self) -> bool {
        self.routine.is_none() && matches!(self.phase, Phase::ToToilet { until: None } | Phase::OnToilet { until: None })
    }

    fn local_yaw(&self, yaw: f32) -> f32 {
        self.placement.yaw_to_wing(yaw)
    }

    fn set(
        &mut self,
        posture: Posture,
        state: PersonState,
        pos: [f32; 2],
        yaw: f32,
        support: f32,
        t: f32,
    ) {
        if state != self.state {
            self.transitions.push((t, state));
        }
        if posture == Posture::Walking {
            // A walk's own steps are continuous; a walk ends any transfer.
            self.transfer = None;
            self.pos = pos;
        } else {
            self.move_to(pos, state, posture, t);
        }
        self.posture = posture;
        self.state = state;
        self.yaw = yaw;
        self.support_m = support;
    }

    /// Head for the settled place `to` (as `to_state`): from where the pelvis
    /// is, over the posture change's time (`Transfer`), unless it is already
    /// there or on its way there. "Stay where you are" (`to` = here) leaves a
    /// transfer under way running.
    fn move_to(&mut self, to: [f32; 2], to_state: PersonState, to_posture: Posture, t: f32) {
        let heading = self.transfer.as_ref().map_or(self.pos, |tr| tr.to());
        let d = |a: [f32; 2], b: [f32; 2]| vigil_nav::geom::dist(a, b);
        if d(to, self.pos) > SAME_PLACE_M && d(to, heading) > SAME_PLACE_M {
            let walk = self.plan.profile.walk_speed_m_s;
            let (from_as, to_as) = (transfer_state(self.state, self.posture), transfer_state(to_state, to_posture));
            self.transfer = Some(Transfer::new(t, self.pos, from_as, to, to_as, &self.places, &self.script, walk));
        }
        if let Some(tr) = &self.transfer {
            self.pos = tr.at(t);
        }
    }

    /// Who walks: this resident in their apartment, seeing `ctx`.
    fn walker(&self, ctx: &ResidentCtx) -> Walker<'_> {
        let dock = [self.places.robot_dock.x, self.places.robot_dock.y];
        let p = &self.plan.profile;
        Walker { who: &self.id, placement: self.placement, dock, uses_aid: p.uses_walking_aid, rates: p.rates(), robot: ctx.robot, walker: ctx.walker }
    }

    /// The walk from where they stand to `to`'s standing pose (`walks`),
    /// with the walker if it is on their grips: from `from`'s standing pose,
    /// the floor plan's walk.
    fn walk_to(&self, nav: &mut PeopleNav, (from, to): (Place, Place), ctx: &ResidentCtx) -> Walking {
        let with_walker = self.hands == Hands::Grip;
        let goal = nav.approach(&self.placement, to).goal(with_walker);
        self.walk_to_goal(nav, goal, Some((from, to)), ctx)
    }

    fn walk_to_goal(&self, nav: &mut PeopleNav, goal: WalkGoal, places: Option<(Place, Place)>, ctx: &ResidentCtx) -> Walking {
        let start = Pose2 { x: self.pos[0], y: self.pos[1], yaw: self.yaw };
        Walking::start(nav, &self.walker(ctx), start, goal, places, self.hands == Hands::Grip)
    }

    /// One step of walk `w`: unless held back waiting for the walker, the
    /// step, giving way to the robot; then the pelvis there, walking.
    fn walk_step(&mut self, w: &mut Walking, nav: &mut PeopleNav, ctx: &ResidentCtx, t: f32, dt: f32) {
        if !self.held_back(ctx, t) {
            let holding = self.hands == Hands::Grip;
            let p = &self.plan.profile;
            let dock = [self.places.robot_dock.x, self.places.robot_dock.y];
            let walker = Walker { who: &self.id, placement: self.placement, dock, uses_aid: p.uses_walking_aid, rates: p.rates(), robot: ctx.robot, walker: ctx.walker };
            w.step(&mut self.give_way, nav, &walker, holding, t, dt);
        }
        let st = self.walking_state();
        self.set(Posture::Walking, st, w.walk.pos, w.walk.yaw, 0.0, t);
    }

    fn walking_state(&self) -> PersonState {
        if self.hands == Hands::Grip {
            PersonState::WalkingWithAid
        } else {
            PersonState::Walking
        }
    }

    /// Walking with the walker, it is not on their grip pose (it is held
    /// back): they stand still and wait for it. True while they must; after
    /// `max_wait_for_aid_s` they let go and walk on without.
    fn held_back(&mut self, ctx: &ResidentCtx, t: f32) -> bool {
        if self.hands != Hands::Grip || ctx.walker.is_some_and(|w| aid::at(w, aid::grip_pose(self.pos, self.yaw))) {
            self.held_since = None;
            return false;
        }
        let since = *self.held_since.get_or_insert(t);
        if t - since > self.script.max_wait_for_aid_s {
            self.hands = Hands::Off;
            self.held_since = None;
            return false;
        }
        true
    }

    fn lie_down(&mut self, t: f32) {
        let p = self.places;
        let yaw = self.local_yaw(PI);
        self.set(
            Posture::Lying,
            PersonState::LyingInBed,
            p.in_bed,
            yaw,
            p.mattress_m,
            t,
        );
        self.breathing.rate_bpm = 12.0 + 0.4 * self.plan.profile.number as f64 + 1.0;
        self.breathing.amplitude_m = 0.005;
    }

    /// `nav`: the residents' walk planning (`walks`).
    pub fn step(&mut self, t: f32, dt: f32, ctx: ResidentCtx, nav: &mut PeopleNav) {
        (self.bath_door_set, self.leaving_bathroom) = (None, false);
        if let Some(mut f) = self.routine.take() {
            self.step_routine(&mut f, t, dt, ctx, nav);
            self.leaving_bathroom = f.opening_door();
            self.routine = Some(f);
            self.after_step(t, dt);
            self.door_hand();
            return;
        }
        self.step_scripted(t, dt, ctx, nav);
        // Scripted nights: asleep until the night's event wakes them; lying
        // awake after it (vigil-day: 15-25 min awake after the episode).
        let asleep = matches!(self.phase, Phase::Asleep);
        self.set_asleep(asleep, t);
        self.after_step(t, dt);
        self.door_hand();
    }

    /// In their apartment's bathroom: the pelvis on its floor (vigil-world
    /// `apartment::bathroom_rect`, the en-suite's room, in the apartment's frame).
    pub fn in_bathroom(&self) -> bool {
        let [x, y] = self.placement.to_local(self.pos);
        let [x0, y0, x1, y1] = vigil_world::apartment::bathroom_rect();
        x > x0 && x < x1 && y > y0 && y < y1
    }

    /// About to walk out of the bathroom (scripted phases): they want the
    /// door fully open (`door_hand`) and wait until it is. True once it is,
    /// or when they are not in the bathroom.
    fn door_lets_out(&mut self, ctx: &ResidentCtx) -> bool {
        if !self.in_bathroom() {
            return true;
        }
        self.leaving_bathroom = true;
        ctx.bath_door_rad >= vigil_contract::door::DOOR_OPEN_RAD
    }

    /// Their hand on the bathroom door this step (`bath_door_set`, door.rs):
    /// fully open to come out; else, in the bathroom and no longer walking
    /// (the walk in done), their habit, once a visit.
    fn door_hand(&mut self) {
        if !self.in_bathroom() {
            self.door_habit_done = false;
            return;
        }
        if self.leaving_bathroom {
            self.bath_door_set = Some(vigil_contract::door::DOOR_OPEN_RAD);
            self.door_habit_done = true;
        } else if !self.door_habit_done && self.posture != Posture::Walking {
            self.bath_door_set = Some(self.plan.profile.bath_door.open_rad());
            self.door_habit_done = true;
        }
    }

    /// The pelvis along its transfer, breathing, the torso the radar sees,
    /// and the escort trail.
    fn after_step(&mut self, t: f32, dt: f32) {
        if let Some(tr) = &self.transfer {
            self.pos = tr.at(t);
            if t >= tr.end_t() {
                self.transfer = None;
            }
        }
        // Sleep changes depth, rate, variability and brings the night's apnoeas
        // (vigil_sim::respiration).
        self.breathing.asleep = self.asleep;
        self.breathing.step(t as f64, dt as f64);
        let speed = if matches!(self.phase, Phase::Falling { .. }) {
            2.0
        } else {
            0.4
        };
        let target = body_points::torso(self.pos, self.yaw, self.posture, self.support_m);
        self.torso.follow(&target, speed, dt as f64);
        if self
            .trail
            .back()
            .is_none_or(|b| vigil_nav::geom::dist(*b, self.pos) >= TRAIL_STEP_M)
        {
            self.trail.push_back(self.pos);
            if self.trail.len() > TRAIL_LEN {
                self.trail.pop_front();
            }
        }
    }

    fn step_scripted(&mut self, t: f32, dt: f32, ctx: ResidentCtx, nav: &mut PeopleNav) {
        let s = self.script.clone();
        let p = self.places;
        let edge_yaw = self.local_yaw(-FRAC_PI_2);
        let mut phase = std::mem::replace(&mut self.phase, Phase::BackAsleep);
        let next: Option<Phase> = match &mut phase {
            Phase::Asleep => (self.plan.kind != NightKind::SleepsThrough && t >= self.plan.wake_s)
                .then_some(Phase::SittingUp {
                    until: t + s.sit_up_s,
                }),
            Phase::SittingUp { until } => {
                let yaw = self.local_yaw(0.0);
                self.set(
                    Posture::Sitting,
                    PersonState::SittingInBed,
                    p.sitting_in_bed,
                    yaw,
                    p.mattress_m,
                    t,
                );
                self.breathing.rate_bpm = 16.0;
                (t >= *until).then(|| match self.plan.kind {
                    NightKind::SitsUpInBed { sit_s } => Phase::SittingInBed { until: t + sit_s },
                    _ => {
                        // Moving to the edge takes the phase: on the edge at its end.
                        self.move_to(p.bed_edge, PersonState::SittingOnBedEdge, Posture::Sitting, t);
                        Phase::ToEdge {
                            until: t + s.to_edge_s,
                        }
                    }
                })
            }
            Phase::SittingInBed { until } => (t >= *until).then(|| {
                self.move_to(p.in_bed, PersonState::LyingInBed, Posture::Lying, t);
                Phase::LyingBack {
                    until: t + s.to_edge_s,
                }
            }),
            Phase::ToEdge { until } => (t >= *until).then(|| {
                self.set(
                    Posture::Sitting,
                    PersonState::SittingOnBedEdge,
                    p.bed_edge,
                    edge_yaw,
                    p.mattress_m,
                    t,
                );
                Phase::OnEdge { since: t }
            }),
            Phase::OnEdge { since } => match self.plan.kind {
                NightKind::EdgeAndBack { edge_s } => (t - *since >= edge_s).then(|| {
                    self.move_to(p.in_bed, PersonState::LyingInBed, Posture::Lying, t);
                    Phase::LyingBack {
                        until: t + s.to_edge_s,
                    }
                }),
                _ => {
                    let sat = t - *since >= EDGE_DWELL_S && self.at_rest_at(p.bed_edge);
                    // A walker user slides it in front of them first, still
                    // seated, or waits for it while it is out of reach (#79).
                    let mut ready = sat;
                    if sat && self.plan.profile.uses_walking_aid {
                        let front = self.in_front_of_bed();
                        match ctx.walker.filter(|w| aid::within_reach(*w, self.pos)) {
                            Some(w) if aid::at(w, front) => self.hands = Hands::Off,
                            Some(_) => {
                                self.hands = Hands::Slide(front);
                                ready = false;
                            }
                            None => {
                                self.hands = Hands::Off;
                                ready = t - *since > s.max_wait_for_aid_s;
                            }
                        }
                    }
                    ready.then(|| {
                        self.set(
                            Posture::Standing,
                            PersonState::Standing,
                            p.standing_at_bed,
                            edge_yaw,
                            0.0,
                            t,
                        );
                        Phase::StandingUp {
                            until: t + s.stand_up_s,
                        }
                    })
                }
            },
            Phase::LyingBack { until } => (t >= *until).then(|| {
                self.lie_down(t);
                Phase::BackAsleep
            }),
            // Up from the bed without pulling on the walker; hands on it once standing.
            Phase::StandingUp { until } => (t >= *until && self.at_rest_at(p.standing_at_bed)).then(|| Phase::TakeHold {
                since: t,
                then: match self.plan.kind {
                    NightKind::Wanders => Then::Lounge,
                    _ => Then::Bathroom,
                },
            }),
            // Holding the walker, out of the bathroom only through the open door.
            Phase::TakeHold { since, then } => {
                let (since, then) = (*since, *then);
                (self.take_hold(&ctx, t - since, t, dt) && self.door_lets_out(&ctx)).then(|| match then {
                    Then::Bathroom => Phase::WalkToBathroom(self.walk_to(nav, (Place::Bed, Place::Bathroom), &ctx)),
                    Then::Lounge => {
                        let goal = WalkGoal { pose: Pose2 { x: self.lounge[0], y: self.lounge[1], yaw: LOUNGE_FACING_RAD }, back_up: false };
                        Phase::Wandering(self.walk_to_goal(nav, goal, None, &ctx))
                    }
                    Then::Bed => Phase::WalkToBed(self.walk_to(nav, (Place::Bathroom, Place::Bed), &ctx)),
                    Then::BackFromBathroom => Phase::WalkBack(self.walk_to(nav, (Place::Bathroom, Place::Bed), &ctx)),
                })
            }
            Phase::WalkToBathroom(w) => {
                self.walk_step(w, nav, &ctx, t, dt);
                w.walk.done().then(|| {
                    self.set(Posture::Standing, PersonState::InBathroom, w.walk.pos, w.walk.yaw, 0.0, t);
                    let until = match self.plan.kind {
                        NightKind::Bathroom { stay_s, .. } => Some(t + stay_s),
                        _ => None,
                    };
                    Phase::ToToilet { until }
                })
            }
            // At the toilet's standing pose, facing away from it (the walk's
            // end): let go and sit on it once the walker is on its grip pose
            // (it stays in front of them, within reach).
            Phase::ToToilet { until } => {
                let until = *until;
                let in_hand = self.hands != Hands::Grip || ctx.walker.is_some_and(|w| aid::at(w, aid::grip_pose(self.pos, self.yaw)));
                in_hand.then(|| {
                    self.hands = Hands::Off;
                    self.set(Posture::Sitting, PersonState::InBathroom, p.toilet_seat, p.toilet_yaw, vigil_world::apartment::TOILET_SEAT_M, t);
                    Phase::OnToilet { until }
                })
            }
            Phase::OnToilet { until } => {
                let leave = match until {
                    Some(u) => t >= *u,
                    None => ctx.staff_at_bathroom,
                };
                let back = until.is_some();
                leave.then(|| {
                    let up = nav.approach(&self.placement, Place::Bathroom).stand;
                    self.set(Posture::Standing, PersonState::InBathroom, [up.x, up.y], up.yaw, 0.0, t);
                    Phase::OffToilet { back }
                })
            }
            // Up from the toilet, at its standing pose: a walker user takes
            // hold of the walker and walks out; anyone else washes at the basin first.
            Phase::OffToilet { back } => {
                let back = *back;
                let up = nav.approach(&self.placement, Place::Bathroom).stand;
                self.set(Posture::Standing, PersonState::InBathroom, [up.x, up.y], up.yaw, 0.0, t);
                self.at_rest_at([up.x, up.y]).then(|| {
                    if self.plan.profile.uses_walking_aid {
                        let then = if back { Then::BackFromBathroom } else { Then::Bed };
                        Phase::TakeHold { since: t, then }
                    } else {
                        let walk = self.walk_to(nav, (Place::Bathroom, Place::Basin), &ctx);
                        Phase::ToBasin { walk, back }
                    }
                })
            }
            Phase::ToBasin { walk, back } => {
                let back = *back;
                self.walk_step(walk, nav, &ctx, t, dt);
                walk.walk.done().then(|| Phase::AtBasin { until: t + s.basin_s, back })
            }
            // At the basin: at its standing pose, facing it (the walk's end),
            // washing; then out through the door once it is open.
            Phase::AtBasin { until, back } => {
                let (until, back) = (*until, *back);
                let (pos, yaw) = (self.pos, self.yaw);
                self.set(Posture::Standing, PersonState::InBathroom, pos, yaw, 0.0, t);
                (t >= until && self.door_lets_out(&ctx)).then(|| {
                    let w = self.walk_to(nav, (Place::Basin, Place::Bed), &ctx);
                    if back {
                        Phase::WalkBack(w)
                    } else {
                        Phase::WalkToBed(w)
                    }
                })
            }
            Phase::WalkBack(w) => {
                self.walk_step(w, nav, &ctx, t, dt);
                let (pos, yaw, travelled, done) = (w.walk.pos, w.walk.yaw, w.walk.travelled, w.walk.done());
                let fall = match self.plan.kind {
                    NightKind::Bathroom {
                        fall_after_m: Some(m),
                        ..
                    } => travelled >= m,
                    _ => false,
                };
                if fall {
                    // Dropped in the fall: it stays where it was let go.
                    self.hands = Hands::Off;
                    self.set(
                        Posture::OnFloor,
                        PersonState::LyingOnFloor,
                        pos,
                        yaw + FRAC_PI_2,
                        0.0,
                        t,
                    );
                    self.breathing.rate_bpm = 22.0;
                    self.breathing.amplitude_m = 0.006;
                    Some(Phase::Falling {
                        until: t + s.fall_duration_s,
                    })
                } else {
                    done.then_some(Phase::AtBed)
                }
            }
            Phase::Falling { until } => (t >= *until).then_some(Phase::OnFloor),
            Phase::OnFloor => ctx.staff_helping.then(|| {
                let pos = self.pos;
                let (posture, state, yaw) = sat_up_from_floor(self.yaw);
                self.set(posture, state, pos, yaw, 0.0, t);
                Phase::SittingOnFloor {
                    until: t + s.sit_on_floor_s,
                }
            }),
            // Up from the floor only with the walker within reach: a carer
            // brings it if it is not (staff.rs), at most max_wait_for_aid_s.
            Phase::SittingOnFloor { until } => {
                let waiting = self.plan.profile.uses_walking_aid
                    && !ctx.walker.is_some_and(|w| aid::within_reach(w, self.pos))
                    && t < *until + s.max_wait_for_aid_s;
                (t >= *until && !waiting).then(|| {
                    let (pos, yaw) = (self.pos, self.yaw);
                    self.set(Posture::Standing, PersonState::Standing, pos, yaw, 0.0, t);
                    Phase::StandingFromFloor {
                        until: t + s.stand_from_floor_s,
                    }
                })
            }
            Phase::StandingFromFloor { until } => (t >= *until).then_some(Phase::TakeHold { since: t, then: Then::Bed }),
            Phase::Wandering(w) => {
                self.walk_step(w, nav, &ctx, t, dt);
                let (pos, yaw, done) = (w.walk.pos, w.walk.yaw, w.walk.done());
                if ctx.staff_escorting {
                    let goal = nav.approach(&self.placement, Place::Bed).goal(false);
                    Some(Phase::WalkToBed(self.walk_to_goal(nav, goal, None, &ctx)))
                } else {
                    done.then(|| {
                        self.set(Posture::Standing, PersonState::Standing, pos, yaw, 0.0, t);
                        Phase::WaitingInLounge
                    })
                }
            }
            Phase::WaitingInLounge => ctx.staff_escorting.then(|| {
                let goal = nav.approach(&self.placement, Place::Bed).goal(self.hands == Hands::Grip);
                Phase::WalkToBed(self.walk_to_goal(nav, goal, None, &ctx))
            }),
            Phase::WalkToBed(w) => {
                self.walk_step(w, nav, &ctx, t, dt);
                w.walk.done().then(|| {
                    self.breathing.rate_bpm = 18.0;
                    Phase::AtBed
                })
            }
            // Back at the bed's standing point, facing away from the bed (the
            // walk's end): let go and sit once the walker is on its grip pose.
            Phase::AtBed => {
                let (pos, yaw) = (self.pos, self.yaw);
                self.set(Posture::Standing, PersonState::Standing, pos, yaw, 0.0, t);
                let in_hand = self.hands != Hands::Grip || ctx.walker.is_some_and(|w| aid::at(w, aid::grip_pose(self.pos, self.yaw)));
                in_hand.then(|| {
                    self.hands = Hands::Off;
                    self.set(Posture::Sitting, PersonState::SittingOnBedEdge, p.bed_edge, edge_yaw, p.mattress_m, t);
                    Phase::EdgeAgain {
                        until: t + s.edge_again_s,
                    }
                })
            }
            // Seated on the edge: with the bedside habit, the walker slid to
            // its place beside the bed before lying down.
            Phase::EdgeAgain { until } => {
                let mut parked = true;
                let bedside = self.bed_place().filter(|_| self.plan.profile.aid_parking == Some(AidParking::Bedside));
                if let (Some(target), Some(w)) = (bedside, ctx.walker.filter(|w| aid::within_reach(*w, self.pos))) {
                    parked = aid::at(w, target);
                    self.hands = if !parked && self.at_rest_at(p.bed_edge) { Hands::Slide(target) } else { Hands::Off };
                }
                (t >= *until && parked).then(|| {
                    self.hands = Hands::Off;
                    self.lie_down(t);
                    Phase::BackAsleep
                })
            }
            Phase::BackAsleep => None,
        };
        self.phase = next.unwrap_or(phase);
    }

    /// The point `behind_m` back along the trail (for an escort), or None if
    /// the trail is not that long yet.
    pub fn trail_point(&self, behind_m: f32) -> Option<[f32; 2]> {
        let mut left = behind_m;
        let mut prev = self.pos;
        for p in self.trail.iter().rev() {
            let d = vigil_nav::geom::dist(prev, *p);
            if d >= left && d > 0.0 {
                let k = left / d;
                return Some([
                    prev[0] + (p[0] - prev[0]) * k,
                    prev[1] + (p[1] - prev[1]) * k,
                ]);
            }
            left -= d;
            prev = *p;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout;
    use crate::plan::tonight;

    /// Resident `number`'s scripted night, the walker (walker users) starting
    /// at `walker` (None: at their habit place by the bed, within reach);
    /// `each` sees the resident and the walker after every step.
    fn run_with(
        number: u32,
        until: f32,
        walker: Option<Pose2>,
        ctx: impl Fn(f32, &WingResident) -> ResidentCtx,
        mut each: impl FnMut(f32, &WingResident, &Pose2),
    ) -> WingResident {
        let wing = layout::build();
        let mut nav = PeopleNav::of(&wing);
        let plan = tonight().into_iter().find(|p| p.profile.number == number).unwrap();
        let i = number as usize - 1;
        let s = &wing.slots[i];
        let mut r = WingResident::new("r", i, plan, s.places, s.placement, wing.lounge);
        let start = walker.or(r.bed_place()).unwrap_or(Pose2 { x: -100.0, y: -100.0, yaw: 0.0 });
        let mut aid = aid::TestWalker::at(start);
        let dt = 0.01;
        for k in 0..(until / dt) as usize {
            let t = k as f32 * dt;
            let c = ResidentCtx { walker: Some(aid.w), ..ctx(t, &r) };
            r.step(t, dt, c, &mut nav);
            aid.step(r.hands, r.pos, r.yaw, r.walk_speed_m_s(), dt);
            each(t, &r, &aid.w);
        }
        r
    }

    fn run(number: u32, until: f32, ctx: impl Fn(&WingResident) -> ResidentCtx) -> WingResident {
        run_with(number, until, None, |_, r| ctx(r), |_, _, _| {})
    }

    /// The context a night's staff give: help up from the floor, the
    /// bathroom check, the escort back (staff.rs does this in the home).
    fn helped(r: &WingResident) -> ResidentCtx {
        ResidentCtx {
            walker: None,
            robot: None,
            staff_helping: r.on_floor(),
            staff_at_bathroom: r.in_bathroom_waiting(),
            staff_escorting: r.waiting_in_lounge() || r.walking_back_to_bed(),
            ..Default::default()
        }
    }

    /// Bathroom work item 1, the scripted nights: resident 1 (walker) sits on
    /// the toilet at its seat and height, the walker within reach, and never
    /// goes to the basin; resident 4 (no walker, the long stay) sits until a
    /// carer comes (here 30 s after she is in the bathroom), then washes at
    /// the basin before going back to bed.
    #[test]
    fn the_scripted_bathroom_visit_sits_on_the_toilet_and_washes_without_a_walker() {
        let wing = layout::build();
        for (number, walker_user) in [(1u32, true), (4, false)] {
            let places = wing.slots[number as usize - 1].places;
            let (mut seated, mut at_basin) = (false, false);
            let carer_after = |t: f32, r: &WingResident| {
                let entered = r.transitions.iter().rev().find(|x| x.1 == PersonState::InBathroom).map(|x| x.0);
                ResidentCtx { staff_at_bathroom: r.in_bathroom_waiting() && entered.is_some_and(|e| t - e > 30.0), ..helped(r) }
            };
            run_with(number, 900.0, None, carer_after, |t, r, w| {
                let near = |q: [f32; 2]| (r.pos[0] - q[0]).hypot(r.pos[1] - q[1]) < 1e-3;
                if r.state == PersonState::InBathroom && r.posture == Posture::Sitting && near(places.toilet_seat) {
                    seated = true;
                    assert!((r.support_m - vigil_world::apartment::TOILET_SEAT_M).abs() < 1e-6, "{t:.2} s: on the seat's height");
                    if walker_user {
                        assert!(aid::within_reach(*w, r.pos), "{t:.2} s: the walker out of reach on the toilet");
                    }
                }
                if r.state == PersonState::InBathroom && r.posture == Posture::Standing && near(places.basin_front) {
                    at_basin = true;
                }
            });
            assert!(seated, "resident {number}: never seated on the toilet");
            assert_eq!(at_basin, !walker_user, "resident {number}: at the basin {at_basin}");
        }
    }

    /// #79 at the bed, resident 3 (habit: beside the bed). Getting up, the
    /// walker is slid in front while seated and taken hold of only standing;
    /// back at the bed it is let go in front, standing, and slid to its
    /// place beside the bed before lying down. The hands slide it only
    /// seated, grip it only up, and it never moves while let go.
    #[test]
    fn a_walker_user_slides_it_in_front_stands_grips_and_parks_it_by_habit() {
        let p = layout::build().slots[2].places;
        let edge_yaw = layout::build().slots[2].placement.yaw_to_wing(-FRAC_PI_2);
        let front = aid::grip_pose(p.standing_at_bed, edge_yaw);
        let (mut slid_in_front, mut walked_with_it, mut last) = (false, false, None::<Pose2>);
        let r = run_with(3, 900.0, None, |_, r| helped(r), |t, r, w| {
            match r.hands {
                Hands::Slide(_) => assert_eq!(r.state, PersonState::SittingOnBedEdge, "{t:.2} s: a slide while {:?}", r.state),
                Hands::Grip => assert!(matches!(r.state, PersonState::Standing | PersonState::WalkingWithAid | PersonState::InBathroom), "{t:.2} s: a grip while {:?}", r.state),
                Hands::Off => {
                    if let Some(l) = last {
                        assert_eq!((l.x, l.y), (w.x, w.y), "{t:.2} s: let go, it moved");
                    }
                }
            }
            if r.state == PersonState::Standing && !walked_with_it && aid::at(*w, front) {
                slid_in_front = true;
            }
            walked_with_it |= r.state == PersonState::WalkingWithAid;
            last = Some(*w);
        });
        assert!(slid_in_front && walked_with_it, "got up with it in front and walked with it");
        assert!(r.in_bed(), "{:?}", r.state);
        let bedside = r.bed_place().unwrap();
        assert!(aid::at(last.unwrap(), bedside), "parked beside the bed: {:?} vs {bedside:?}", last.unwrap());
    }

    /// #79, the joint night's apt-1: the robot standing on the route to the
    /// bathroom after a delivery (where it stood, (2.53, 1.83)). Resident 3
    /// gives way: neither they nor the walker in their hands come into it
    /// (the exact gap, `give_way::gap_m`), and once it has gone (here after
    /// 280 s, while they are up) the night ends in bed.
    #[test]
    fn a_resident_gives_way_to_a_robot_on_their_route() {
        use crate::give_way::{body_gap_m, walker_gap_m};
        let wing = layout::build();
        let robot = wing.slots[2].placement.to_wing([2.53, 1.83]);
        let mut near = f32::INFINITY;
        let r = run_with(
            3,
            900.0,
            None,
            |t, r| ResidentCtx { robot: Some(robot).filter(|_| t < 280.0), ..helped(r) },
            |t, r, w| {
                if t < 280.0 && r.hands == Hands::Grip {
                    near = near.min(walker_gap_m(*w, robot));
                } else if t < 280.0 && matches!(r.state, PersonState::Walking | PersonState::Standing) {
                    near = near.min(body_gap_m(r.pos, robot));
                }
            },
        );
        assert!(near >= -1e-5, "came {:.4} m into the robot", -near);
        assert!(r.in_bed(), "{:?} at {:?}", r.state, r.pos);
    }

    /// #79, the scripted night's walker users who walk back to bed (resident
    /// 1, helped up after the fall; resident 3, after the bathroom), in every
    /// apartment of the wing with the robot docked (N-06's docking pose,
    /// 0.95 m from the bed's standing point; 0.89 m before it): back at the
    /// bed they step onto it, turn and sit, and
    /// the night ends in bed. The walker's footprint never comes into the
    /// robot's base (the exact gap), no step moves the pelvis past the night
    /// check's bound, and none turns faster than the walk's rate while up.
    #[test]
    fn scripted_walker_users_get_back_to_bed_past_the_docked_robot_in_every_apartment() {
        use crate::give_way::walker_gap_m;
        use crate::motion::{step_bound_m, FALL_PELVIS_SPEED_M_S, FALL_WINDOW_S};
        let wing = layout::build();
        let mut nav = PeopleNav::of(&wing);
        let up = |s: PersonState| matches!(s, PersonState::Standing | PersonState::Walking | PersonState::WalkingWithAid);
        let dt = 0.01;
        let mut failures = Vec::new();
        for number in [1, 3] {
            for (i, s) in wing.slots.iter().enumerate() {
                let plan = tonight().into_iter().find(|p| p.profile.number == number).unwrap();
                let speed = plan.profile.walk_speed_m_s;
                let mut r = WingResident::new("r", i, plan, s.places, s.placement, wing.lounge);
                let robot = [s.places.robot_dock.x, s.places.robot_dock.y];
                let mut walker = aid::TestWalker::at(r.bed_place().unwrap());
                let (mut prev, mut prev_state, mut fall_t0, mut fault) = ((r.pos, r.yaw), r.state, None::<f32>, None);
                let mut sat_back = false;
                for k in 0..(900.0 / dt) as usize {
                    let t = k as f32 * dt;
                    r.step(t, dt, ResidentCtx { walker: Some(walker.w), robot: Some(robot), ..helped(&r) }, &mut nav);
                    walker.step(r.hands, r.pos, r.yaw, r.walk_speed_m_s(), dt);
                    if r.state == PersonState::LyingOnFloor && !matches!(prev_state, PersonState::LyingOnFloor | PersonState::SittingOnFloor) {
                        fall_t0 = Some(t);
                    }
                    let falling = fall_t0.is_some_and(|t0| t - t0 <= FALL_WINDOW_S);
                    let (moved, turned) = (vigil_nav::geom::dist(prev.0, r.pos), vigil_nav::geom::wrap(r.yaw - prev.1).abs());
                    let gap = walker_gap_m(walker.w, robot);
                    if fault.is_none() && gap < -1e-5 {
                        fault = Some(format!("{t:.2} s: the walker {:.4} m into the robot ({:?})", -gap, r.state));
                    } else if fault.is_none() && moved > step_bound_m(if falling { FALL_PELVIS_SPEED_M_S } else { speed }, dt) {
                        fault = Some(format!("{t:.2} s: the pelvis moved {moved:.4} m ({:?})", r.state));
                    } else if fault.is_none() && up(prev_state) && up(r.state) && turned > vigil_world::walk::TURN_RATE_RAD_S * dt + 1e-6 {
                        fault = Some(format!("{t:.2} s: turned {turned:.4} rad ({:?})", r.state));
                    }
                    sat_back |= r.state == PersonState::SittingOnBedEdge && r.transitions.iter().any(|(_, s)| *s == PersonState::WalkingWithAid);
                    (prev, prev_state) = ((r.pos, r.yaw), r.state);
                }
                if fault.is_some() || !sat_back || !r.in_bed() {
                    failures.push(format!("resident {number} in apt-{}: {fault:?}, sat back {sat_back}, ends {:?} at {:?}", i + 1, r.state, r.pos));
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    /// [N-05, the pass rule, the scripted night] Every resident's scripted
    /// night (`tonight`) in every apartment of the wing, the robot docked
    /// and the night's staff helping (`helped`): at every 0.01 s step the
    /// walker's box and the body's disc go at most `pass_rule::DEPTH_M` into
    /// the wing's walls and furniture (the walker let go included), and the
    /// walker never comes into the robot (`walks::pass_rule`). Every night
    /// that wakes them up ends back in bed (the wanderer escorted back).
    #[test]
    fn n_05_every_scripted_night_keeps_the_walker_and_the_body_out_of_everything() {
        use crate::walks::pass_rule::Audit;
        let wing = layout::build();
        let mut nav = PeopleNav::of(&wing);
        let dt = 0.01;
        let mut faults = Vec::new();
        let (mut steps, mut deepest) = (0, (0.0f32, 0.0f32, f32::INFINITY));
        for plan in tonight() {
            for (i, s) in wing.slots.iter().enumerate() {
                let number = plan.profile.number;
                let mut audit = Audit::of(&wing.layout);
                let mut r = WingResident::new("r", i, plan.clone(), s.places, s.placement, wing.lounge);
                let robot = [s.places.robot_dock.x, s.places.robot_dock.y];
                let mut walker = r.bed_place().map(aid::TestWalker::at);
                for k in 0..(900.0 / dt) as usize {
                    let t = k as f32 * dt;
                    let ctx = ResidentCtx { walker: walker.as_ref().map(|w| w.w), robot: Some(robot), ..helped(&r) };
                    r.step(t, dt, ctx, &mut nav);
                    if let Some(w) = walker.as_mut() {
                        w.step(r.hands, r.pos, r.yaw, r.walk_speed_m_s(), dt);
                    }
                    audit.step(&|| format!("resident {number} in apt-{} at {t:.2} s", i + 1), &r, walker.as_ref().map(|w| w.w), Some(robot));
                }
                faults.extend(audit.faults());
                let woke = !matches!(plan.kind, NightKind::SleepsThrough);
                if woke && !r.in_bed() {
                    faults.push(format!("resident {number} in apt-{}: ends {:?} at {:?}", i + 1, r.state, r.pos));
                }
                steps += audit.steps;
                deepest = (deepest.0.max(audit.walker.depth_m), deepest.1.max(audit.body.depth_m), deepest.2.min(audit.robot_gap_m));
            }
        }
        let mut cpu = nav.plan_cpu_s.clone();
        cpu.sort_by(|a, b| a.total_cmp(b));
        let p99 = cpu.get(((cpu.len().max(1) - 1) as f64 * 0.99).round() as usize).map_or(0.0, |s| s * 1e3);
        eprintln!("{steps} steps of 64 scripted nights: the walker at most {:.4} m and the body {:.4} m into anything, the walker at least {:.4} m from the robot; {} walks planned on the way, on-CPU p99 {p99:.1} ms, max {:.1} ms", deepest.0, deepest.1, deepest.2, cpu.len(), cpu.last().map_or(0.0, |s| s * 1e3));
        assert!(faults.is_empty(), "N-05: {faults:#?}");
    }

    /// Resident 5 (habit: in front) sits on the edge and lies back without
    /// walking: the walker stays at its place in front of the bed edge.
    #[test]
    fn a_walker_user_who_only_sits_on_the_edge_leaves_it_where_it_was() {
        let mut last = None;
        let r = run_with(5, 600.0, None, |_, r| helped(r), |_, _, w| last = Some(*w));
        assert!(r.in_bed());
        assert_eq!(last, r.bed_place(), "untouched");
    }

    /// Out of reach on the bed edge, they wait, and stand up without it
    /// only after `max_wait_for_aid_s` (no robot in this test).
    #[test]
    fn out_of_reach_they_wait_on_the_edge_then_walk_without_it() {
        let far = Pose2 { x: -50.0, y: -50.0, yaw: 0.0 };
        let r = run_with(3, 420.0, Some(far), |_, r| helped(r), |_, r, _| assert_ne!(r.hands, Hands::Grip));
        let edge = r.transitions.iter().find(|(_, s)| *s == PersonState::SittingOnBedEdge).map(|(t, _)| *t).unwrap();
        let up = r.transitions.iter().find(|(_, s)| *s == PersonState::Standing).map(|(t, _)| *t).unwrap();
        assert!(up - edge >= Script::default().max_wait_for_aid_s, "waited {:.1} s", up - edge);
        assert!(r.transitions.iter().any(|(_, s)| *s == PersonState::Walking), "walked without it");
    }

    /// Up from the floor with the walker out of their reach, they wait for
    /// it (a carer brings it in the home, staff.rs); here none comes, so only
    /// `max_wait_for_aid_s` after the sit-up do they stand.
    #[test]
    fn up_from_the_floor_only_with_the_walker_in_reach_or_after_the_wait() {
        let far = Pose2 { x: -50.0, y: -50.0, yaw: 0.0 };
        let r = run_with(1, 900.0, Some(far), |_, r| ResidentCtx { staff_helping: r.on_floor(), ..helped(r) }, |_, _, _| {});
        let sat = r.transitions.iter().find(|(_, s)| *s == PersonState::SittingOnFloor).map(|(t, _)| *t);
        let stood = r.transitions.iter().skip_while(|(_, s)| *s != PersonState::SittingOnFloor).find(|(_, s)| *s == PersonState::Standing).map(|(t, _)| *t);
        let s = Script::default();
        let (sat, stood) = (sat.expect("sat up on the floor"), stood.expect("stood up after the wait"));
        assert!(stood - sat >= s.sit_on_floor_s + s.max_wait_for_aid_s - 0.02, "sat {sat:.1}, stood {stood:.1}");
    }

    /// #79: the pelvis never moves faster than the resident walks on any
    /// scripted night, getting up, sitting down and lying back included,
    /// or than a fall within a fall's duration of one: every 0.01 s step
    /// within the night check's bound (`motion`).
    #[test]
    fn the_pelvis_never_outpaces_walking_on_any_scripted_night() {
        use crate::motion::{step_bound_m, FALL_PELVIS_SPEED_M_S, FALL_WINDOW_S};
        let wing = layout::build();
        let mut nav = PeopleNav::of(&wing);
        for plan in tonight() {
            let (number, speed) = (plan.profile.number, plan.profile.walk_speed_m_s);
            let i = number as usize - 1;
            let s = &wing.slots[i];
            let mut r = WingResident::new("r", i, plan, s.places, s.placement, wing.lounge);
            let mut walker = r.bed_place().map(aid::TestWalker::at);
            let dt = 0.01;
            let (mut prev, mut prev_state, mut fall_t0) = (r.pos, r.state, None::<f32>);
            for k in 0..(900.0 / dt) as usize {
                let t = k as f32 * dt;
                r.step(t, dt, ResidentCtx { walker: walker.as_ref().map(|w| w.w), ..helped(&r) }, &mut nav);
                if let Some(w) = walker.as_mut() {
                    w.step(r.hands, r.pos, r.yaw, r.walk_speed_m_s(), dt);
                }
                if r.state == PersonState::LyingOnFloor && !matches!(prev_state, PersonState::LyingOnFloor | PersonState::SittingOnFloor) {
                    fall_t0 = Some(t);
                }
                let falling = fall_t0.is_some_and(|t0| t - t0 <= FALL_WINDOW_S);
                let bound = step_bound_m(if falling { FALL_PELVIS_SPEED_M_S } else { speed }, dt);
                let d = vigil_nav::geom::dist(prev, r.pos);
                assert!(d <= bound, "resident {number} at {t:.2} s: the pelvis moves {d:.4} m in one step ({:?})", r.state);
                (prev, prev_state) = (r.pos, r.state);
            }
        }
    }

    /// Today's fall moves the pelvis nowhere on the plan: the fall keeps the
    /// walk's position (a realism gap, docs/RESIDENTS.md; BODY-B's falls).
    /// When falls move it, this test goes, and the fall bound above holds them.
    #[test]
    fn todays_fall_has_no_plan_move() {
        let wing = layout::build();
        let mut nav = PeopleNav::of(&wing);
        let plan = tonight().into_iter().find(|p| p.profile.number == 1).unwrap();
        let s = &wing.slots[0];
        let mut r = WingResident::new("r", 0, plan, s.places, s.placement, wing.lounge);
        let dt = 0.01;
        let mut before = None;
        for k in 0..(400.0 / dt) as usize {
            let p = r.pos;
            let was_up = !r.on_floor();
            r.step(k as f32 * dt, dt, ResidentCtx::default(), &mut nav);
            if was_up && r.state == PersonState::LyingOnFloor {
                before = Some(p);
            }
        }
        let p = before.expect("resident 1's night falls");
        assert!(vigil_nav::geom::dist(p, r.pos) < 0.01, "fell at {p:?}, lies at {:?}", r.pos);
    }

    #[test]
    fn standing_up_from_the_bed_edge_takes_the_stand_up_time() {
        let r = run(3, 400.0, helped);
        let up = r.transitions.iter().find(|(_, s)| *s == PersonState::Standing).map(|(t, _)| *t).expect("stands up");
        let walk = r.transitions.iter().find(|(_, s)| *s == PersonState::WalkingWithAid).map(|(t, _)| *t).expect("walks");
        assert!(walk - up >= Script::default().stand_up_s - 0.02, "stood at {up}, walked at {walk}");
    }

    #[test]
    fn a_sleeper_stays_in_bed() {
        let r = run(2, 300.0, |_| ResidentCtx::default());
        assert_eq!(r.state, PersonState::LyingInBed);
        assert_eq!(r.transitions.len(), 1);
    }

    #[test]
    fn the_fall_plan_ends_on_the_floor_without_help() {
        let r = run(1, 400.0, |_| ResidentCtx {
            walker: None,
            ..Default::default()
        });
        assert!(r.on_floor(), "{:?}", r.state);
        assert!(r
            .transitions
            .iter()
            .any(|(_, s)| *s == PersonState::InBathroom));
    }

    /// A resident gets up from the floor only with a carer there
    /// (`staff_helping`, staff.rs after the post-fall checks). There is no
    /// unassisted get-up, so nobody takes a walker from the floor without a
    /// carer to hand it over when it is out of reach (#79).
    #[test]
    fn nobody_gets_up_from_the_floor_without_a_carer() {
        let r = run(1, 3600.0, |_| ResidentCtx {
            walker: None,
            ..Default::default()
        });
        assert!(r.on_floor(), "{:?}", r.state);
        let after_fall = r.transitions.iter().skip_while(|(_, s)| *s != PersonState::LyingOnFloor);
        assert!(after_fall.clone().count() > 0, "the fall plan falls");
        assert!(after_fall.into_iter().all(|(_, s)| matches!(s, PersonState::LyingOnFloor | PersonState::SittingOnFloor)));
    }

    #[test]
    fn helped_up_they_walk_back_to_bed() {
        let r = run(1, 600.0, |r| ResidentCtx {
            walker: None,
            staff_helping: r.on_floor(),
            ..Default::default()
        });
        assert!(r.in_bed(), "{:?}", r.state);
    }

    #[test]
    fn the_wanderer_reaches_the_lounge_and_is_walked_back() {
        let wing = layout::build();
        let left = run(6, 600.0, |_| ResidentCtx::default());
        assert_eq!(
            wing.slot_at(left.pos),
            None,
            "still in the apartment at {:?}",
            left.pos
        );
        assert!(
            vigil_nav::geom::dist(left.pos, wing.lounge) < 1.0,
            "{:?}",
            left.pos
        );
        let back = run(6, 900.0, |r| ResidentCtx {
            staff_escorting: r.waiting_in_lounge() || r.walking_back_to_bed(),
            ..Default::default()
        });
        assert!(back.in_bed(), "{:?} at {:?}", back.state, back.pos);
    }

    /// Every resident's door alerts on the truth over tonight's scripted
    /// night (the reference the wing scores against, `scoring::Reference`,
    /// fed as the wing feeds it: every 0.1 s, the position in the
    /// apartment's frame while in its slot, from 02:00; staff help as a
    /// night's do, and walk the wanderer back from the lounge) are the same
    /// with the exit zone of the rule
    /// (vigil-perception `exits`: the doorway's reveal from the wall's outer
    /// face, and 0.5 m in from its inner face) as with the zone before it
    /// (0.5 m in from the wall's centre line): the same kinds at the same
    /// times, the wanderer's leaving included. The lists are printed
    /// (`--nocapture`). The wanderer is last seen in the apartment in the
    /// door's reveal, between its inner face and its centre line (x 8.46):
    /// a zone that starts at the inner face loses that leaving.
    #[test]
    fn every_residents_door_alerts_are_those_of_the_zone_before_the_reveal() {
        use crate::scoring::{RefAlert, Reference};
        use vigil_core::care::EventKind;
        let wing = layout::build();
        let layout = &wing.apartment.layout;
        let exits = vigil_perception::exits(layout).expect("the apartment's exits");
        let rule: Vec<Vec<[f32; 2]>> = exits.iter().map(|e| e.zone.polygon.clone()).collect();
        // The zone before: its door-side corners on the wall's centre line,
        // its room-side corners 0.5 m in from there.
        let before: Vec<Vec<[f32; 2]>> = exits
            .iter()
            .map(|e| {
                let door = layout.openings.iter().find(|o| o.id == e.zone.id).expect("the exit's door");
                let half = layout.walls.iter().find(|w| w.id == door.wall_id).expect("its wall").thickness_m / 2.0;
                let p = &e.zone.polygon;
                let by = |q: [f32; 2], d: f32| [q[0] + e.inward[0] * d, q[1] + e.inward[1] * d];
                vec![by(p[0], half), by(p[1], half), by(p[2], -half), by(p[3], -half)]
            })
            .collect();
        let duration_s = crate::sim::WingConfig::default().duration_s;
        let door = |a: &RefAlert| matches!(a.kind, EventKind::AtApartmentDoor | EventKind::LeftApartment);
        let (mut by_rule, mut by_before) = (Vec::new(), Vec::new());
        for plan in tonight() {
            let number = plan.profile.number;
            let i = number as usize - 1;
            let reference = |zones: &[Vec<[f32; 2]>]| Reference::new(&plan.care_plan(zones.to_vec()));
            let (mut r_rule, mut r_before) = (reference(&rule), reference(&before));
            let s = &wing.slots[i];
            // When the resident leaves or comes back into the apartment, and from where.
            let (mut crossings, mut last): (Vec<(f32, bool, [f32; 2])>, Option<(bool, [f32; 2])>) = (Vec::new(), None);
            // Staff help as a night's do (`helped`), but walk the wanderer back
            // only once in the lounge (in the wing they come when called; in
            // `helped` they meet them as soon as they set off).
            let night = |_: f32, r: &WingResident| ResidentCtx {
                staff_escorting: matches!(r.phase, Phase::WaitingInLounge) || r.walking_back_to_bed(),
                ..helped(r)
            };
            run_with(number, duration_s, None, night, |t, r, _| {
                if (t * 100.0).round() as u32 % 10 != 0 {
                    return;
                }
                let home = wing.slot_at(r.pos) == Some(i);
                let truth = if home { r.state } else { PersonState::OutOfView };
                let pos = home.then(|| s.placement.to_local(r.pos));
                let here = s.placement.to_local(r.pos);
                if let Some((was, at)) = last {
                    if was != home {
                        crossings.push((t, home, if home { here } else { at }));
                    }
                }
                last = Some((home, here));
                for reference in [&mut r_rule, &mut r_before] {
                    reference.observe(t, 7200.0 + t, truth, 0.3, pos);
                }
            });
            if !crossings.is_empty() {
                println!("resident {number} (time, in the apartment after, last place inside): {crossings:?}");
            }
            by_rule.extend(r_rule.alerts.iter().filter(|a| door(a)).map(|a| (number, a.kind, a.t, a.at)));
            by_before.extend(r_before.alerts.iter().filter(|a| door(a)).map(|a| (number, a.kind, a.t, a.at)));
        }
        println!("door alerts over {duration_s} s of every resident's night, with the rule's zone: {by_rule:?}");
        println!("with the zone before (from the wall's centre line): {by_before:?}");
        let kinds = |v: &[(u32, EventKind, f32, Option<[f32; 2]>)]| v.iter().map(|a| (a.0, a.1, a.2)).collect::<Vec<_>>();
        assert_eq!(kinds(&by_rule), kinds(&by_before), "(resident, kind, time, where) with the rule's zone {by_rule:?}, with the zone before {by_before:?}");
        println!("{} door alerts compared, identical", by_rule.len());
        let wanderer = tonight().into_iter().find(|p| p.wander_risk()).expect("a wanderer tonight").profile.number;
        assert!(
            by_rule.iter().any(|a| a.0 == wanderer && a.1 == EventKind::LeftApartment && (a.2 - 328.7).abs() < 0.05),
            "the wanderer's leaving at 328.7 s: {by_rule:?}"
        );
    }

    #[test]
    fn the_long_bathroom_stay_lasts_until_checked() {
        let r = run(4, 900.0, |_| ResidentCtx::default());
        assert_eq!(r.state, PersonState::InBathroom);
        let r = run(4, 900.0, |r| ResidentCtx {
            staff_at_bathroom: r.in_bathroom_waiting(),
            ..Default::default()
        });
        assert!(r.in_bed());
    }

    #[test]
    fn the_trail_gives_a_point_behind() {
        let r = run(6, 400.0, |_| ResidentCtx::default());
        let p = r.trail_point(0.9).unwrap();
        let d = vigil_nav::geom::dist(p, r.pos);
        assert!(d <= 0.9 + 1e-3 && d > 0.3, "{d}");
    }
}
