//! Mission state machine.
//!
//! Fall response: go to the person (two-way audio is planned, vigil-audio),
//! check breathing with the head radar, stay until staff have the resident
//! back in bed. A fall is the only alert the robot acts on.
//!
//! The robot does not fetch or deliver walking aids (descoped 2026-11-15,
//! docs/results/walker_delivery_descoped.md): a walker out of reach is the
//! room node's alert to staff (vigil-care AidOutOfReach). The walker is an
//! obstacle like any other: the planner keeps clear of it and nothing hides
//! it from the speed and separation rule (crate::separation has no exclusion).
//!
//! The depth camera (crate::depth) adds what the LiDAR plane misses to the
//! speed limit, stops the robot short of a person lying in its way, and on
//! the way to a reported fall judges from several frames whether the person
//! is on the floor (`MissionOutput::depth_check`, for the care rules). Every
//! opening and closing of the head camera's privacy shutter is an event.
//!
//! While the safety controller has the robot stopped (crate::safety_status:
//! a bumper or cliff stop, the e-stop, ...), the mission asks for no motion
//! and says so once a stop; its phase and deadline go on.

use crate::body::BodyTargets;
use crate::depth::{self, DepthCheck, DepthConfig, DepthImage, DepthMount, DepthScene, FallView};
use crate::navigator::{Navigator, Obstacle};
use crate::safety_status::SafetyStatus;
use crate::separation;
use crate::view::WorldView;
use vigil_care::Alert;
use vigil_core::care::{EventKind, Severity};
use vigil_core::robot::RobotMode;
use vigil_core::state::{BreathingEstimate, PersonState};
use vigil_nav::geom::{dist, wrap};
use vigil_nav::{Grid, Pose2, VelocityCommand};

/// Fixed places in the apartment the missions use.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct MissionPlaces {
    pub dock: Pose2,
    /// Where the robot waits, clear of the resident's route.
    pub wait_point: [f32; 2],
    /// Stand-off from a person on the floor.
    pub standoff_m: f32,
    /// Footprint of the walking aid [x, y] in its own frame, metres: the
    /// planner keeps clear of it and the fall check leaves it out.
    pub aid_size: [f32; 2],
    /// The aid's heading at its parking place in the site map, rad. The
    /// room node sees where the aid is, not which way it faces, so the
    /// planner takes this heading for the walker obstacle.
    pub aid_parked_yaw: f32,
    /// Where the resident stands up at the bed (pelvis), metres: their
    /// routes from the bed start there (`resident_routes`), and the robot
    /// waits clear of it.
    pub stand_up: [f32; 2],
    /// Where the resident's routes from the bed lead, from the site map's
    /// care zones (each zone's centre): the bathroom door (None where the
    /// map has no such zone) and every one of the apartment's exits. The
    /// robot waits clear of the routes there (`resident_routes`,
    /// `ROUTE_CLEARANCE_M`).
    pub bathroom_door: Option<[f32; 2]>,
    pub apartment_exits: Vec<[f32; 2]>,
}

/// `MissionPlaces::aid_parked_yaw` where the site map parks no walking aid,
/// rad [D]. It only orients the box the planner keeps around the walking
/// aid where the room node reports one (the room node sees where an aid is,
/// not which way it faces); with no walking aid mapped there is no parked
/// aid for it to describe. A home without a walking aid is commissioned with
/// it: the robot does not fetch aids, so a map without one is no reason to
/// hold the robot.
pub const UNMAPPED_AID_PARKED_YAW: f32 = 0.0;

/// How far the robot's footprint (`separation::SHELL_RADIUS_M`) keeps off
/// where the resident stands up and off their routes while it waits, m [D]:
/// with the shell's 0.23 m, 0.70 m from the robot's centre, the onboarding
/// wait-point rule's distance from the routes (vigil-mapping zones.rs); that
/// is the walking aid's half width (0.275 m) and 0.195 m for a walk that
/// strays from the planned line.
pub const ROUTE_CLEARANCE_M: f32 = 0.47;

/// The resident's routes from where they stand up at the bed to the
/// bathroom door and to each of the apartment's exits (`MissionPlaces`), in
/// that order, planned on the site map as a person walks it: the map
/// inflated by the walking aid's half width, the shortest path, smoothed.
/// Where the map has no route, the straight line (the onboarding wait-point
/// rule's).
pub fn resident_routes(map: &Grid, places: &MissionPlaces) -> Vec<Vec<[f32; 2]>> {
    let grid = map.inflated(places.aid_size[1] / 2.0);
    let from = grid.nearest_free(places.stand_up).unwrap_or(places.stand_up);
    places
        .bathroom_door
        .into_iter()
        .chain(places.apartment_exits.iter().copied())
        .map(|to| {
            let goal = grid.nearest_free(to).unwrap_or(to);
            let mut path = vigil_nav::plan(&grid, from, goal).map(|raw| vigil_nav::smooth(&grid, &raw)).unwrap_or_else(|| vec![from, goal]);
            path[0] = places.stand_up;
            path
        })
        .collect()
}

/// The robot centred at `at` is clear of where the resident stands up and
/// of their `routes`: its footprint plus `ROUTE_CLEARANCE_M` off each.
pub fn clear_of_routes(at: [f32; 2], places: &MissionPlaces, routes: &[Vec<[f32; 2]>]) -> bool {
    clear_of_routes_by(at, places, routes, 0.0)
}

/// `clear_of_routes` with `extra` more, m.
fn clear_of_routes_by(at: [f32; 2], places: &MissionPlaces, routes: &[Vec<[f32; 2]>], extra: f32) -> bool {
    let need = separation::SHELL_RADIUS_M + ROUTE_CLEARANCE_M + extra;
    dist(at, places.stand_up) >= need && routes.iter().all(|r| r.windows(2).all(|s| seg_dist(at, s[0], s[1]) >= need))
}

/// Distance from `p` to the segment `a`–`b`, m.
fn seg_dist(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    dist(p, [a[0] + t * dx, a[1] + t * dy])
}

/// How far inside the room camera's image edge the robot's whole outline
/// stays where it waits, pixels of the room node's 320×180 IR image [D: two
/// cells of its network's stride-4 output, so no output cell the robot's
/// outline falls in lies on the image border]. #79's night 79b, apt-1: the
/// robot waiting at (3.47, 0.64) reached the image's bottom edge (its box
/// to y 178 of 180); perception started a person track at its foot and gave
/// it the resident's role, and the resident's fall went unraised.
pub const ROOM_VIEW_MARGIN_PX: f64 = 8.0;

/// The robot as the room camera sees it, for where it waits: an upright
/// cylinder of the shell's radius (vigil-hw `base_radius`), up to its height
/// with the neck raised all the way (`overall_height(neck_max)`, whatever
/// the neck does while it waits), m.
pub fn robot_extent() -> (f64, f64) {
    let d = vigil_hw::RobotDesign::DEFAULT;
    (d.base_radius, d.overall_height(d.neck_max))
}

/// The room camera sees the robot whole (`room_view`: the commissioned
/// grid, free where it does, vigil-nodes `RobotSetupMsg::room_view`) wherever it may stop
/// on arriving at `at`: at `at` and `arrive` from it all round. Without a
/// view (a Setup without one) every place counts as seen.
fn seen_whole(view: Option<&Grid>, at: [f32; 2], arrive: f32) -> bool {
    view.is_none_or(|g| {
        (0..=8).all(|k| {
            let (r, a) = if k == 0 { (0.0, 0.0) } else { (arrive, k as f32 * std::f32::consts::FRAC_PI_4) };
            g.free_at([at[0] + r * a.cos(), at[1] + r * a.sin()])
        })
    })
}

/// Where the robot may wait, in order: the provisioned waiting place, then
/// the places the robot fits on the site map, nearest it first and a robot
/// radius apart; each clear of the resident's `routes` (`clear_of_routes`)
/// and seen whole by the room camera (`room_view`, `seen_whole`), both by
/// the navigator's goal tolerance more, so that wherever it stops on
/// arriving is too. With none, the robot waits at its dock (`wait_clear`).
fn clear_places(nav: &Navigator, places: &MissionPlaces, routes: &[Vec<[f32; 2]>], view: Option<&Grid>) -> Vec<[f32; 2]> {
    let fits = nav.map().inflated(nav.robot_radius());
    let arrive = nav.goal_tolerance();
    let ok = |p: [f32; 2]| clear_of_routes_by(p, places, routes, arrive) && seen_whole(view, p, arrive);
    let mut cells: Vec<[f32; 2]> = (0..fits.h)
        .flat_map(|y| (0..fits.w).map(move |x| (x, y)))
        .filter(|&c| !fits.occupied(c))
        .map(|c| fits.centre_of(c))
        .filter(|&p| ok(p))
        .collect();
    cells.sort_by(|a, b| dist(*a, places.wait_point).total_cmp(&dist(*b, places.wait_point)));
    let mut out: Vec<[f32; 2]> = Vec::new();
    if ok(places.wait_point) {
        out.push(places.wait_point);
    }
    for p in cells {
        if out.iter().all(|q| dist(*q, p) >= nav.robot_radius()) {
            out.push(p);
        }
    }
    out
}

/// At most this many places are tried for a route to a clear one in one go [D: bounds the planning per tick].
const CLEAR_PLACE_TRIES: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
enum Phase {
    Docked,
    Waiting,
    ToFallen,
    FaceResident,
    Responding,
    /// Too near the reported position for the D435 to see the floor there:
    /// drive out to the look distance before judging.
    BackOff,
    Returning,
    AlignToDock,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct MissionOutput {
    pub cmd: VelocityCommand,
    pub mode: RobotMode,
    pub body: BodyTargets,
    pub path: Vec<[f32; 2]>,
    pub events: Vec<(EventKind, Severity, String)>,
    /// Point the head radar should look at, when measuring breathing.
    pub radar_target: Option<[f32; 2]>,
    /// The depth camera's verdict on the reported fall, once per response.
    pub depth_check: Option<DepthCheck>,
    /// The errand leg the mission started this tick, with the planned path
    /// its time bound was set from (the night check holds the errand to the
    /// same bound).
    pub leg_started: Option<LegStart>,
}

impl MissionOutput {
    /// A robot with no mission (it has no map it may use): still, on its dock.
    pub fn docked(events: Vec<(EventKind, Severity, String)>) -> Self {
        MissionOutput {
            cmd: VelocityCommand::default(),
            mode: RobotMode::Docked,
            body: BodyTargets::night_watch(),
            path: Vec::new(),
            events,
            radar_target: None,
            depth_check: None,
            leg_started: None,
        }
    }
}

/// An errand's leg, with its own time bound. The fall response is the
/// robot's only errand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum ErrandLeg {
    /// A fall response: to the resident, up to RobotArrived (`fall_leg_bound_s`).
    Fall,
}

/// A leg the mission started: which, and the length of the path it planned
/// then, m (what the leg's deadline was set from).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct LegStart {
    pub leg: ErrandLeg,
    pub planned_m: f32,
}

impl LegStart {
    /// The leg's time bound, s (the mission's deadline is its start plus this).
    pub fn bound_s(&self) -> f32 {
        match self.leg {
            ErrandLeg::Fall => fall_leg_bound_s(self.planned_m),
        }
    }
}

/// Fall views are taken when the reported position is this far from the
/// depth camera, m [D]: nearer, the camera's view (Min-Z 105 mm from 0.2 m ahead
/// of the base centre) misses the body; an upright person close up is cut off
/// by the image top and stays undecided, never wrong (`FallView::on_floor`);
/// beyond, the 424 × 240 stereo noise passes 9 cm (σ = z²·0.08/(f·B)).
pub const FALL_VIEW_RANGE_M: (f32, f32) = (0.4, 3.5);
/// ... and at least this far beyond where the floor enters the bottom of the
/// view (`DepthScene::floor_in_view_from_m`; 0.92 m for the D435 at 0.275 m, tilted 12°
/// up at 424 × 240), m [D]: nearer, a person on the floor at the reported
/// position is out of view and would count as "no one there".
pub const FALL_VIEW_FLOOR_MARGIN_M: f32 = 0.25;
/// Depth points within this of a wall or fixed furniture of the site map are
/// not the person, m [D]. Measured on the e893b08 night (apt-1): the room
/// node reported the fall 0.58 m from the truth, 0.35 m from the bedroom's
/// east wall; the wall became the person, and the verdict read "upright,
/// 1.25 m".
pub const FALL_VIEW_MAP_MARGIN_M: f32 = 0.05;
/// ... and within this angle of the camera axis, degrees [D] (the depth
/// field is ±43.9°; the margin keeps a body around the position in view).
pub const FALL_VIEW_HALF_ANGLE_DEG: f32 = 35.0;
/// Decisive frames for a verdict [D].
pub const FALL_VIEW_VOTES: usize = 3;
/// Blocked this long within `STOP_SHORT_RADIUS_M` of the resident, the
/// robot stops where it is instead of reaching its stand-off point, s / m [D].
pub const STOP_SHORT_S: f32 = 0.5;
pub const STOP_SHORT_RADIUS_M: f32 = 1.5;
/// On the way to a reported fall, the robot pauses this near (base centre to
/// the reported position) to take its depth fall views, for at most
/// `LOOK_HOLD_S` or until the verdict is given, s / m [D].
pub const LOOK_RANGE_M: f32 = 1.8;
pub const LOOK_HOLD_S: f32 = 1.2;
/// The planner keeps clear of the walking aid where the room node puts it
/// by the bound the room node stated with that estimate
/// (`WorldView::walker_bound_m`), at least this, m [D]. Where the full
/// margin leaves no route (a small room), the planner keeps this margin
/// instead; the separation rule still stops the robot before the aid itself.
pub const AID_ROUTE_MARGIN_MIN_M: f32 = 0.05;
/// How far a seated older adult's legs reach forward, m: the 99th
/// percentile buttock–knee length of US adults 65–74, both sexes (658 mm;
/// NHES 1960–62, Stoudt et al. 1965, Vital Health Stat 11(8), Table 9, p. 34)
/// plus the 97.5th percentile foot length of Japanese adults 60+ (258.8 mm,
/// men; AIST Anthropometric Database 1991–92, item M19), rounded up. Taken
/// from the back of the buttocks, so from the hips (where the room node puts
/// a seated person) it is an upper bound.
pub const SEATED_REACH_M: f32 = 0.92;
/// How wide a seated older adult's legs are, m: the 99th percentile seat
/// breadth of US adults 65–79 (462 mm, women 65–74; NHES 1960–62, Table 12,
/// p. 37), rounded up; knees together are narrower (AIST J3, knee to knee
/// sitting, 97.5th percentile 243 mm). Feet set wider apart than the hips
/// are not covered [D].
pub const SEATED_BREADTH_M: f32 = 0.47;
/// The event the mission emits when it leaves a dispatch it did not finish,
/// the reason in its message (what scoring reads; the simulator never emits it).
pub const STOOD_DOWN_EVENT: EventKind = EventKind::RobotStoodDown;
/// The event the mission emits when it sends the robot on an errand, and for
/// notes within one (no standoff, the head radar's view); the message says
/// which (what scoring reads; the simulator never emits it).
pub const DISPATCHED_EVENT: EventKind = EventKind::RobotDispatched;
/// The event the mission emits, once a stop, when the safety controller has
/// stopped the robot while it wanted to move ("Robot stopped by its safety
/// controller: <reason>", an Alert). The mission does not know whether an
/// alarm episode is open: the room node's care records it on the open
/// episode as its response, and with none open raises it as one staff
/// notice (vigil-care `technical_notice`), never a resident alarm.
pub const SAFETY_STOP_EVENT: EventKind = EventKind::RobotSafetyStop;
/// The event the mission emits when the robot has reached a resident who fell
/// (what scoring reads; the simulator never emits it).
pub const ARRIVED_EVENT: EventKind = EventKind::RobotArrived;
/// The DISPATCHED_EVENT message that starts an errand: going to a resident
/// who fell. Every other one is a note within it.
pub const FALL_ERRAND_START: &str = "Robot going to the resident";
/// What the robot says (a STOOD_DOWN_EVENT, Alert) when the only thing between
/// it and a resident who fell is a keep-out zone: staff must go themselves.
pub const KEEP_OUT_NO_ROUTE: &str = "Robot cannot reach the resident: every route to them crosses a keep-out zone";
/// What the robot says (a DISPATCHED_EVENT, Alert), once a response, when no
/// standoff point beside a resident who fell is clear and reachable
/// (`plan_fall_standoff`): it does not set off, and plans again.
pub const NO_STANDOFF: &str = "Robot cannot reach the resident: no route to a place beside them clear of the walking aid and the furniture with a view for its head radar";
/// How the note starts (a DISPATCHED_EVENT, Info), said once a response after
/// setting off, that the planned standoff is one from which the head radar
/// may not follow awake breathing (`max_radial_share`); the share, the limit
/// and the frame rate follow.
pub const RADAR_SHARE_NOTE: &str = "Robot checks breathing where its head radar may not follow awake breathing";
/// What the robot says (a STOOD_DOWN_EVENT, Alert) when its footprint is over
/// a keep-out zone: it stops there and does not move on its own again.
pub const KEEP_OUT_STOP: &str = "Robot stopped at a keep-out zone: it stays where it is until staff move it";
/// The start of what the robot says to an alert while it holds on its dock
/// (`Clearance::Hold`), the reason after it.
pub const HOLD_PREFIX: &str = "Robot stays on its dock: ";

/// Whether the robot may leave its dock for an errand.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum Clearance {
    Cleared,
    /// It stays on the dock, and answers each alert once with the reason.
    Hold(String),
}

/// How long a fall response may take to reach the resident (dispatch to
/// RobotArrived), s [D]: `path_m` to the stand-off point at half the
/// navigator's cruise (slowing near furniture and people), plus the approach: the turn to the
/// reported position and the look (`LOOK_HOLD_S`) from `LOOK_RANGE_M`, a
/// drive out to that range and back if the robot starts nearer (a half
/// turn and the distance twice), and the turn to face the resident.
pub fn fall_leg_bound_s(path_m: f32) -> f32 {
    let back_off = 2.0 * LOOK_RANGE_M / (0.5 * CRUISE_M_S) + HALF_TURN_S;
    path_m / (0.5 * CRUISE_M_S) + HALF_TURN_S + LOOK_HOLD_S + back_off + HALF_TURN_S
}

/// The navigator's cruise speed (vigil-nav `PursuitConfig` default), m/s.
const CRUISE_M_S: f32 = 0.6;
/// A half turn on the spot at `turn_toward`'s 1.2 rad/s cap, with its settling, s.
const HALF_TURN_S: f32 = 3.4;

/// No head-radar breathing estimate this long into a response to a person
/// on the floor: the check has failed and staff are told, s [D].
pub const BREATHING_CHECK_TIMEOUT_S: f32 = 60.0;
/// Height the head radar aims at for a person on the floor, m [D: the chest
/// of an adult lying on the floor].
pub const FLOOR_CHEST_HEIGHT_M: f32 = 0.15;
/// The head radar is aimed at the room node's reported position averaged over
/// this long, s [D: the reported position of a person on the floor jitters
/// frame to frame (p95 0.20–0.27 m from the pelvis on apt-1's falls); 2 s
/// of 10 Hz frames averages it].
pub const AIM_SMOOTH_S: f32 = 2.0;
/// The head joint's pitch range, either way, rad [D: the head's joint limit].
pub const HEAD_PITCH_LIMIT_RAD: f32 = 0.8;
/// Steps of bearing around a fallen person in which the robot looks for its
/// standoff point, degrees [D: 0.10 m of arc at the 0.6 m standoff].
pub const STANDOFF_BEARING_STEP_DEG: f32 = 10.0;
/// The head radar's line to a fallen person must be clear up to this far from
/// where the room node reports them, m [D: half a lying adult's width; the
/// line ends at their body].
pub const RADAR_VIEW_BODY_M: f32 = 0.2;
/// How often a fall response with no standoff point is planned again, s [D].
pub const STANDOFF_RECHECK_S: f32 = 0.5;

/// The head radar `d` m from a person on the floor (robot centre to their
/// reported position): its range to their chest (`FLOOR_CHEST_HEIGHT_M` up)
/// and the pitch that points its axis there, before the joint's limit (URDF
/// head_radar_link: the head radius ahead, 0.3 of the head height up).
pub fn head_radar_view(d: f32, neck_m: f32) -> (f32, f32) {
    let (head_radius, drop) = head_radar_over_chest(neck_m);
    let ahead = (d - head_radius).max(0.05);
    (ahead.hypot(drop), -drop.atan2(ahead))
}

/// How far the head radar is ahead of the robot's centre (the head radius)
/// and above the chest of a person on the floor (`FLOOR_CHEST_HEIGHT_M`), m.
fn head_radar_over_chest(neck_m: f32) -> (f32, f32) {
    let hw = vigil_hw::RobotDesign::default();
    let radar_h = hw.base_height as f32 + neck_m + 0.3 * hw.head_height as f32;
    (hw.head_radius as f32, radar_h - FLOOR_CHEST_HEIGHT_M)
}

/// Whether the head radar measures the chest of a person on the floor from
/// `d` m: its range to the chest within the head radar's (vigil-core
/// `HEAD_RADAR_RANGE_M`), and the chest within its vertical half-power beam
/// (half the A121's E-plane width, vigil-core `HPBW_E_PLANE_DEG`; vigil-hw
/// `head_radar_beam`) at the pitch the head reaches (`HEAD_PITCH_LIMIT_RAD`).
pub fn head_radar_measures_from(d: f32, neck_m: f32) -> bool {
    let (range, pitch) = head_radar_view(d, neck_m);
    let (near, far) = vigil_core::radar::HEAD_RADAR_RANGE_M;
    let off_axis = (pitch - pitch.clamp(-HEAD_PITCH_LIMIT_RAD, HEAD_PITCH_LIMIT_RAD)).abs();
    (near as f32..=far as f32).contains(&range) && off_axis <= (vigil_core::radar::HPBW_E_PLANE_DEG as f32 / 2.0).to_radians()
}

/// The share of a lying person's breathing motion along the head radar's
/// line to their chest at `chest`, from a robot at `p` facing it: the radial
/// projection the phase method measures. The chest moves straight up, as a
/// person lying on their back (vigil-world's lying torso): the share is the
/// sine of the line's depression.
pub fn chest_radial_share(p: [f32; 2], chest: [f32; 2], neck_m: f32) -> f32 {
    (-head_radar_view(dist(p, chest), neck_m).1).sin()
}

/// The largest radial share at which the head radar's phase method still
/// follows awake breathing: its radial speed limit at the configured frame
/// rate (vigil-core `radial_speed_limit_m_s` of `head_radar_config`) over
/// the breathing model's awake peak surface speed (vigil-core
/// `BREATHING_PEAK_SURFACE_SPEED_M_S`). Asleep breaths (an arousal and its
/// recovery) are faster: this limit covers awake breathing only.
pub fn max_radial_share(cfg: &vigil_core::radar::RadarConfig) -> f32 {
    (vigil_core::radar::radial_speed_limit_m_s(cfg) / vigil_core::radar::BREATHING_PEAK_SURFACE_SPEED_M_S) as f32
}

/// `points` (in the order they are preferred) reordered by the head radar's
/// view: first those whose radial share `share(p)` is at most `max_share`,
/// in their order; then the rest by share, the lowest first (shares within
/// 1e-3 keep their order).
pub fn measurable_first(points: &[[f32; 2]], share: impl Fn([f32; 2]) -> f32, max_share: f32) -> Vec<[f32; 2]> {
    let (mut under, mut over): (Vec<_>, Vec<_>) = points.iter().map(|&p| (p, share(p))).partition(|(_, s)| *s <= max_share);
    over.sort_by_key(|(_, s)| (s * 1000.0).round() as i64);
    under.append(&mut over);
    under.into_iter().map(|(p, _)| p).collect()
}

/// Where the chest of a person lying on the floor is from where the room
/// node reports them, along their body towards the head, m [D: a reference
/// adult's chest 0.35 m from the hips, which the room node places a person on
/// the floor by (vigil-perception `Perceiver::position`); vigil-world's lying
/// torso puts it there too]. Placed only along a body axis the room node
/// reported (`body_axis`); without one the chest is taken at the reported
/// position.
pub const CHEST_FROM_PELVIS_M: f32 = 0.35;

/// The shortest distance on the floor plan between the reported position of
/// a person on the floor and their reported head that the mission takes as
/// their body axis, m [D: well under the 0.80–0.84 m from a lying adult's
/// hips to the top of their head (NASA RP-1024's mean statures less their
/// trochanteric heights, vigil-perception `UPRIGHT_SHARE_OF_STATURE`), and
/// above the reported position's frame-to-frame jitter (p95 0.20–0.27 m,
/// `AIM_SMOOTH_S`): nearer, its direction is noise].
pub const MIN_BODY_AXIS_M: f32 = 0.3;

/// The body axis of a person on the floor reported at `at` with their head at
/// `head` (`WorldView::resident_head_pos`): the unit vector from `at` towards
/// the head, when the head is at least `MIN_BODY_AXIS_M` from it.
pub fn body_axis(at: [f32; 2], head: Option<[f32; 2]>) -> Option<[f32; 2]> {
    let head = head?;
    (dist(at, head) >= MIN_BODY_AXIS_M).then(|| unit(at, head))
}

/// Where the mission takes the chest of a person on the floor reported at
/// `at`: `CHEST_FROM_PELVIS_M` along their body axis, or `at` itself without one.
pub fn lying_chest(at: [f32; 2], axis: Option<[f32; 2]>) -> [f32; 2] {
    axis.map_or(at, |u| [at[0] + CHEST_FROM_PELVIS_M * u[0], at[1] + CHEST_FROM_PELVIS_M * u[1]])
}

/// The shortest distance from the robot's centre to the chest of a person on
/// the floor at which the head radar's line meets at most `max_share` of the
/// chest's motion (`chest_radial_share`), m: the head radius plus the radar's
/// height over the chest times √(1/max_share² − 1). 0 for a share of 1 or
/// more (any distance). At 20 Hz it is 1.0 m, which no point of the 0.6 m
/// standoff reaches; the fall response does not step out to it, because the
/// head radar's estimates are worse from there than from the standoff
/// (docs/results/head_radar_standoff_sweep.md, validation scenes).
pub fn chest_distance_for_share(max_share: f32, neck_m: f32) -> f32 {
    if max_share >= 1.0 {
        return 0.0;
    }
    if max_share <= 0.0 {
        return f32::INFINITY;
    }
    let (head_radius, drop) = head_radar_over_chest(neck_m);
    head_radius + drop * (1.0 / (max_share * max_share) - 1.0).sqrt()
}

/// Whether a robot centred at `p` keeps its shell off the body of a person
/// lying along `axis` through `at`: its centre at least the shell's radius
/// (`separation::SHELL_RADIUS_M`) plus half a lying adult's width
/// (`RADAR_VIEW_BODY_M`) from the line of their body, on either side.
pub fn clear_of_the_body(p: [f32; 2], at: [f32; 2], axis: [f32; 2]) -> bool {
    let (dx, dy) = (p[0] - at[0], p[1] - at[1]);
    (dx * axis[1] - dy * axis[0]).abs() >= separation::SHELL_RADIUS_M + RADAR_VIEW_BODY_M
}

/// The fall response's standoff points, in the order they are preferred
/// (`plan_fall_standoff` takes the first that is clear and reachable): the
/// circle of `r` (`MissionPlaces::standoff_m`) around `at`, the reported
/// position, at the bearings nearest `own`, the robot's bearing from it (rad),
/// in `STANDOFF_BEARING_STEP_DEG` steps, alternately either way, up to a half
/// turn.
/// - Without a body axis: those with a share at most `max_share` first
///   (`measurable_first`; every share is the same there); none if the head
///   radar cannot measure from `r`.
/// - With one (the chest `CHEST_FROM_PELVIS_M` along it, `lying_chest`): its
///   points clear of the body (`clear_of_the_body`) first, then those over
///   it, each the lowest share at the chest first; only those with the chest
///   within the head radar's range and beam (`head_radar_measures_from`).
/// The circle is kept with the axis too: points out where the share is under
/// the limit (`chest_distance_for_share`) cost the head radar's estimates more
/// than the share gains (docs/results/head_radar_standoff_sweep.md).
pub fn standoff_candidates(at: [f32; 2], own: f32, axis: Option<[f32; 2]>, r: f32, neck_m: f32, max_share: f32) -> Vec<[f32; 2]> {
    let half_turn = (180.0 / STANDOFF_BEARING_STEP_DEG).round() as i32;
    let bearings: Vec<[f32; 2]> = (0..=half_turn)
        .flat_map(|k| if k == 0 || k == half_turn { vec![k] } else { vec![k, -k] })
        .map(|k| {
            let b = own + (k as f32 * STANDOFF_BEARING_STEP_DEG).to_radians();
            [b.cos(), b.sin()]
        })
        .collect();
    let out = |e: [f32; 2], d: f32| [at[0] + d * e[0], at[1] + d * e[1]];
    let chest = lying_chest(at, axis);
    let share = |p: [f32; 2]| chest_radial_share(p, chest, neck_m);
    let Some(u) = axis else {
        if !head_radar_measures_from(r, neck_m) {
            return Vec::new();
        }
        let circle: Vec<[f32; 2]> = bearings.iter().map(|&e| out(e, r)).collect();
        return measurable_first(&circle, share, max_share);
    };
    let mut circle: Vec<([f32; 2], bool, i64)> = bearings
        .iter()
        .map(|&e| out(e, r))
        .filter(|&p| head_radar_measures_from(dist(p, chest), neck_m))
        .map(|p| (p, !clear_of_the_body(p, at, u), (share(p) * 1000.0).round() as i64))
        .collect();
    // Stable: points of the same share keep the bearing order.
    circle.sort_by_key(|&(_, over_body, s)| (over_body, s));
    circle.into_iter().map(|(p, _, _)| p).collect()
}

#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct MissionManager {
    nav: Navigator,
    places: MissionPlaces,
    phase: Phase,
    fall_pending: bool,
    events: Vec<(EventKind, Severity, String)>,
    /// Latest LiDAR scan (metres per ray, None = no return) and its ray step.
    scan: Vec<Option<f32>>,
    scan_step_deg: f32,
    depth_mount: DepthMount,
    depth_cfg: DepthConfig,
    /// Latest depth frame, analysed, with its time; `depth_new` until a tick used it.
    depth: Option<(f32, DepthScene)>,
    depth_new: bool,
    /// The current response's decisive fall views, frames with no one at
    /// the reported position, and whether the verdict was given.
    fall_views: Vec<FallView>,
    unseen_views: u32,
    depth_checked: bool,
    /// The staff app said a carer was with the resident during this check.
    staff_during_check: bool,
    blocked_since: Option<f32>,
    /// When the robot paused to look at the reported fall (depth check), if it did.
    look_since: Option<f32>,
    /// Forward speed commanded at the last tick, m/s.
    last_v: f32,
    shutter_open: bool,
    /// The head radar's breathing check of the current response: when it
    /// started, whether a reading was reported, or the check failed.
    responding_since: Option<f32>,
    breathing_reported: bool,
    breathing_failed: bool,
    /// The head radar's aim during a response (`responding`): the room
    /// node's reported positions over the last `AIM_SMOOTH_S`, the pitch held,
    /// and from when the head radar may measure (once the head has settled).
    aim_window: std::collections::VecDeque<(f32, [f32; 2])>,
    held_pitch: Option<f32>,
    radar_from: f32,
    /// The head pitch commanded on the last tick, rad.
    last_head_pitch: f32,
    /// When the fall response last looked for a standoff point and found
    /// none (`plan_fall_standoff`), and whether the robot has said so.
    standoff_failed_at: Option<f32>,
    said_no_standoff: bool,
    /// The planned standoff's radial share and the limit (`plan_fall_standoff`),
    /// and whether this response has said it is above the limit.
    standoff_share: Option<(f32, f32)>,
    said_radar_share: bool,
    /// The resident on the floor per the confirmed state of the last tick.
    last_on_floor: bool,
    /// A dispatch (to a fall) the robot has not finished.
    dispatch_open: bool,
    /// The safety controller's latest status (`observe_safety`), and whether
    /// the mission has said that the controller stopped it, this stop.
    safety: SafetyStatus,
    said_safety_stop: bool,
    /// A fall response's deadline (`fall_leg_bound_s` of the planned path), s; cleared on arrival.
    fall_deadline: Option<f32>,
    /// The leg started this tick (`MissionOutput::leg_started`).
    leg_started: Option<LegStart>,
    /// This response has already driven out to look once.
    backed_off: bool,
    /// Video policy (docs/PLAN.md §1a #7): the resident's prior consent to
    /// video in an emergency, from their care plan; and a call they started.
    consent_emergency_video: bool,
    call: Option<String>,
    /// The resident's routes from the bed (`resident_routes`), and the
    /// places clear of them the robot waits at (`clear_places`), in order.
    routes: Vec<Vec<[f32; 2]>>,
    clear_places: Vec<[f32; 2]>,
    /// Where the room camera sees the robot whole (`with_room_view`), and
    /// whether it has said it waits at its dock for want of a waiting place.
    room_view: Option<Grid>,
    said_no_waiting_place: bool,
    /// Whether it may leave the dock (`set_clearance`).
    clearance: Clearance,
    /// Its footprint went over a keep-out zone: it stopped there for good.
    keep_out_stopped: bool,
}

/// What one phase handler returns: motion, body targets, mode, and the
/// point the head radar should measure (if any).
type PhaseStep = (VelocityCommand, BodyTargets, RobotMode, Option<[f32; 2]>);

fn turn_toward(pose: Pose2, yaw: f32) -> (VelocityCommand, bool) {
    let err = wrap(yaw - pose.yaw);
    if err.abs() < 0.05 {
        return (VelocityCommand::default(), true);
    }
    (
        VelocityCommand {
            v: 0.0,
            omega: (2.0 * err).clamp(-1.2, 1.2),
        },
        false,
    )
}

fn heading(from: [f32; 2], to: [f32; 2]) -> f32 {
    (to[1] - from[1]).atan2(to[0] - from[0])
}

fn unit(from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    let d = dist(from, to).max(1e-6);
    [(to[0] - from[0]) / d, (to[1] - from[1]) / d]
}

/// Is `p` inside obstacle `o` grown by `grow` on every side?
/// Whether the head radar of a robot standing at `p` and facing a person on
/// the floor at `at` has a clear line to them: from the radar (the head
/// radius ahead of the robot's centre) to their body (`RADAR_VIEW_BODY_M`
/// short of `at`), every 2 cm free of the walking aid's footprint `aid` and
/// of `map`'s walls and furniture.
fn radar_view_clear(map: &Grid, aid: &Obstacle, p: [f32; 2], at: [f32; 2]) -> bool {
    let head_ahead = vigil_hw::RobotDesign::default().head_radius as f32;
    let u = unit(p, at);
    let from = [p[0] + u[0] * head_ahead, p[1] + u[1] * head_ahead];
    let len = dist(from, at) - RADAR_VIEW_BODY_M;
    let n = (len / 0.02).ceil().max(1.0) as usize;
    (0..=n).all(|i| {
        let s = len * i as f32 / n as f32;
        let q = [from[0] + u[0] * s, from[1] + u[1] * s];
        !contains(aid, q, 0.0) && map.cell_of(q).is_some_and(|c| !map.occupied(c))
    })
}

/// How far the routes keep clear of the walking aid where the room node puts
/// it, m: the bound it stated with that estimate, at least `AID_ROUTE_MARGIN_MIN_M`.
fn route_margin(v: &WorldView) -> f32 {
    v.walker_bound_m.max(AID_ROUTE_MARGIN_MIN_M)
}

fn contains(o: &Obstacle, p: [f32; 2], grow: f32) -> bool {
    let (s, c) = o.yaw.sin_cos();
    let (dx, dy) = (p[0] - o.centre[0], p[1] - o.centre[1]);
    (c * dx + s * dy).abs() < o.size[0] / 2.0 + grow && (-s * dx + c * dy).abs() < o.size[1] / 2.0 + grow
}

impl MissionManager {
    pub fn new(nav: Navigator, places: MissionPlaces) -> Self {
        let routes = resident_routes(nav.map(), &places);
        let clear_places = clear_places(&nav, &places, &routes, None);
        MissionManager {
            routes,
            clear_places,
            room_view: None,
            said_no_waiting_place: false,
            nav,
            places,
            phase: Phase::Docked,
            fall_pending: false,
            events: Vec::new(),
            scan: Vec::new(),
            scan_step_deg: 0.72,
            depth_mount: DepthMount::default(),
            depth_cfg: DepthConfig::default(),
            depth: None,
            depth_new: false,
            fall_views: Vec::new(),
            unseen_views: 0,
            depth_checked: false,
            staff_during_check: false,
            blocked_since: None,
            look_since: None,
            last_v: 0.0,
            shutter_open: false,
            responding_since: None,
            breathing_reported: false,
            breathing_failed: false,
            aim_window: std::collections::VecDeque::new(),
            held_pitch: None,
            radar_from: 0.0,
            last_head_pitch: 0.0,
            standoff_failed_at: None,
            said_no_standoff: false,
            standoff_share: None,
            said_radar_share: false,
            last_on_floor: false,
            dispatch_open: false,
            safety: SafetyStatus::default(),
            said_safety_stop: false,
            fall_deadline: None,
            leg_started: None,
            backed_off: false,
            consent_emergency_video: false,
            call: None,
            clearance: Clearance::Cleared,
            keep_out_stopped: false,
        }
    }

    /// Whether the robot may leave its dock. On `Hold` it stays docked and
    /// answers each fall alert once with the reason; a response under way
    /// is not cut short (a hold is set on the dock, where a new map is
    /// applied, `set_map`).
    pub fn set_clearance(&mut self, c: Clearance) {
        self.clearance = c;
    }

    pub fn clearance(&self) -> &Clearance {
        &self.clearance
    }

    /// The robot is on its dock with no errand: where a new map may be applied.
    pub fn is_docked(&self) -> bool {
        self.phase == Phase::Docked && !self.keep_out_stopped
    }

    /// The navigator the mission plans with (its map and keep-out zones).
    pub fn navigator(&self) -> &Navigator {
        &self.nav
    }

    /// A new map version (its navigator and places), applied only on the
    /// dock (`is_docked`). A new version may have a new frame, so what the
    /// mission derived from the old one is derived again (the resident's
    /// routes and the places clear of them) or dropped (the room camera's
    /// view, on the old map's cells: every place counts as seen until a
    /// view is given again, `set_room_view`). The rest of its state stays:
    /// the consent on file, the safety controller's status, the latest
    /// sensor data. Refused (and nothing changed) away from the dock.
    pub fn set_map(&mut self, nav: Navigator, places: MissionPlaces) -> Result<(), &'static str> {
        if !self.is_docked() {
            return Err("a new map is applied only on the dock");
        }
        self.routes = resident_routes(nav.map(), &places);
        self.room_view = None;
        self.clear_places = clear_places(&nav, &places, &self.routes, None);
        self.nav = nav;
        self.places = places;
        Ok(())
    }

    /// One tick while stopped over a keep-out zone (`KEEP_OUT_STOP`): no
    /// motion; each alert is answered once.
    fn stopped(&mut self) -> MissionOutput {
        if std::mem::take(&mut self.fall_pending) {
            self.emit(STOOD_DOWN_EVENT, Severity::Alert, KEEP_OUT_STOP);
        }
        MissionOutput {
            cmd: VelocityCommand::default(),
            mode: RobotMode::Waiting,
            body: BodyTargets::night_watch(),
            path: Vec::new(),
            events: std::mem::take(&mut self.events),
            radar_target: None,
            depth_check: None,
            leg_started: self.leg_started.take(),
        }
    }

    /// The resident's prior consent to video in an emergency (their care
    /// plan, provisioned from the cloud's consent record). Off until set.
    pub fn set_video_consent(&mut self, emergency_video: bool) {
        self.consent_emergency_video = emergency_video;
    }

    /// The resident started (`start`) or ended a video call with `with` at
    /// the robot's screen.
    pub fn on_call(&mut self, start: bool, with: &str) {
        self.call = start.then(|| with.to_string());
    }

    /// A breathing estimate from the head radar's pipeline (on the robot's
    /// computer). During a response to a person on the floor the first one
    /// is reported to staff (RobotBreathingCheck); otherwise it is not news.
    pub fn observe_breathing(&mut self, e: &BreathingEstimate) {
        // Only an estimate the pipeline marks reportable (vigil-core BreathingFlag).
        if e.reportable() && self.phase == Phase::Responding && self.last_on_floor && !self.breathing_reported {
            self.breathing_reported = true;
            self.emit(
                EventKind::RobotBreathingCheck,
                Severity::Alert,
                &format!("Breathing {:.0} per minute (head radar at {:.1} m)", e.rate_bpm, e.distance_m),
            );
        }
    }

    /// Head pitch that points the head radar at the chest of a person on the
    /// floor at `target` (`head_radar_view`), within the joint's limit.
    fn aim_pitch(&self, v: &WorldView, target: [f32; 2], neck_m: f32) -> f32 {
        head_radar_view(dist([v.robot.x, v.robot.y], target), neck_m).1.clamp(-HEAD_PITCH_LIMIT_RAD, HEAD_PITCH_LIMIT_RAD)
    }

    /// Feed the safety controller's latest status (from its status frame).
    pub fn observe_safety(&mut self, s: SafetyStatus) {
        self.safety = s;
    }

    /// Feed a depth frame taken at time `t` (from the depth camera's driver).
    pub fn observe_depth(&mut self, t: f32, img: &DepthImage) {
        self.depth = Some((t, depth::analyse(img, &self.depth_mount, &self.depth_cfg)));
        self.depth_new = true;
    }

    /// The latest analysed depth frame, with its time.
    pub fn depth_scene(&self) -> Option<&(f32, DepthScene)> {
        self.depth.as_ref()
    }

    /// One depth frame's look at the reported resident during a fall response;
    /// the verdict once enough frames agree on something.
    fn fall_view(&mut self, v: &WorldView) -> Option<DepthCheck> {
        if !self.depth_new || self.depth_checked || !self.handling_fall() {
            return None;
        }
        self.staff_during_check |= v.staff_present;
        // The walking aid where the room node sees it is not the person: a disc
        // of its half diagonal plus 5 cm (its heading is not perceived) [D].
        let (sa, ca) = v.robot.yaw.sin_cos();
        let (ax, ay) = (v.walker_pos[0] - v.robot.x, v.walker_pos[1] - v.robot.y);
        let aid = [ca * ax + sa * ay, -sa * ax + ca * ay];
        let aid_r = 0.5 * self.places.aid_size[0].hypot(self.places.aid_size[1]) + 0.05;
        let (t, scene) = self.depth.as_mut()?;
        let t = *t;
        // The reported position in the base frame.
        let (s, c) = v.robot.yaw.sin_cos();
        let (dx, dy) = (v.resident_pos[0] - v.robot.x, v.resident_pos[1] - v.robot.y);
        let target = [c * dx + s * dy, -s * dx + c * dy];
        let from_cam = [target[0] - self.depth_mount.position[0], target[1] - self.depth_mount.position[1]];
        let range = from_cam[0].hypot(from_cam[1]);
        let angle = from_cam[1].atan2(from_cam[0]).to_degrees().abs();
        let near = FALL_VIEW_RANGE_M.0.max(scene.floor_in_view_from_m + FALL_VIEW_FLOOR_MARGIN_M);
        if range < near || range > FALL_VIEW_RANGE_M.1 || angle > FALL_VIEW_HALF_ANGLE_DEG {
            return None;
        }
        // Nor is what the site map knows is there: walls and fixed furniture
        // beside the reported position, within `FALL_VIEW_MAP_MARGIN_M` or twice
        // the D435's depth noise at the point's range, whichever is more (σ is
        // 5 cm at 2.7 m in the 424 × 240 mode).
        let (rx, ry) = (v.robot.x, v.robot.y);
        let (nav, cfg, fx, cam) = (&self.nav, &self.depth_cfg, scene.fx, self.depth_mount.position);
        let on_map = |p: [f32; 2]| {
            let z = (p[0] - cam[0]).hypot(p[1] - cam[1]);
            let margin = FALL_VIEW_MAP_MARGIN_M.max(2.0 * cfg.depth_sigma_m(z, fx));
            nav.map_occupied_near([rx + ca * p[0] - sa * p[1], ry + sa * p[0] + ca * p[1]], margin)
        };
        let view = scene.fall_view(
            target,
            |p| (p[0] - aid[0]).hypot(p[1] - aid[1]) <= aid_r || on_map(p),
            &self.depth_mount,
            &self.depth_cfg,
        );
        if !view.person_seen {
            self.unseen_views += 1;
        } else if view.on_floor.is_some() {
            self.fall_views.push(view);
        }
        let median = |mut x: Vec<f32>| {
            x.sort_by(f32::total_cmp);
            x[x.len() / 2]
        };
        if self.fall_views.len() >= FALL_VIEW_VOTES {
            let floor = self.fall_views.iter().filter(|w| w.on_floor == Some(true)).count();
            // A tie keeps the alarm's side: on the floor.
            let on_floor = 2 * floor >= self.fall_views.len();
            let agree: Vec<FallView> = self
                .fall_views
                .iter()
                .copied()
                .filter(|w| w.on_floor == Some(on_floor))
                .collect();
            self.depth_checked = true;
            // With a carer there, "upright" may be the carer, who joins the
            // person's points (measured on the fourth robotsens-17 night): only
            // "on the floor" is a verdict, anything else is not decisive [D].
            let staff = self.staff_during_check;
            return Some(DepthCheck {
                t,
                on_floor: (on_floor || !staff).then_some(on_floor),
                top_m: median(agree.iter().map(|w| w.top_m).collect()),
                length_m: median(agree.iter().map(|w| w.length_m).collect()),
                range_m: median(agree.iter().map(|w| w.range_m).collect()),
                frames: agree.len() as u32,
                staff_present: staff,
            });
        }
        if self.fall_views.is_empty() && self.unseen_views as usize >= FALL_VIEW_VOTES {
            // No one at the reported position; with a carer there, not decisive.
            self.depth_checked = true;
            return Some(DepthCheck {
                t,
                on_floor: None,
                top_m: 0.0,
                length_m: 0.0,
                range_m: range,
                frames: self.unseen_views,
                staff_present: self.staff_during_check,
            });
        }
        None
    }

    /// Feed the robot's latest LiDAR scan (from its driver), used for speed
    /// and separation monitoring.
    pub fn observe_scan(&mut self, mut ranges_m: Vec<Option<f32>>, step_deg: f32) {
        // The robot's own window posts are not obstacles (crate::lidar).
        crate::lidar::self_filter(&mut ranges_m, step_deg);
        self.scan = ranges_m;
        self.scan_step_deg = step_deg;
    }

    /// Feed an alert from the room node. A fall is the only alert the robot
    /// acts on: every other alert is for staff (a walking aid out of reach
    /// among them). A fall for the incident the robot is already handling is
    /// merged into that response; only a new incident sets a pending dispatch.
    pub fn on_alert(&mut self, a: &Alert) {
        match a.kind {
            EventKind::Fall if self.handling_fall() => {}
            EventKind::Fall => {
                self.fall_pending = true;
                // A new fall: a standoff is looked for at once, and a failure said again.
                self.standoff_failed_at = None;
                self.said_no_standoff = false;
                self.said_radar_share = false;
            }
            _ => {}
        }
    }

    /// Going to, facing or attending the resident after a fall.
    fn handling_fall(&self) -> bool {
        matches!(
            self.phase,
            Phase::ToFallen | Phase::FaceResident | Phase::Responding | Phase::BackOff
        )
    }

    /// The reported position seen from the D435 on the base: (x, y) ahead and left, m.
    fn from_camera(&self, v: &WorldView) -> [f32; 2] {
        let (s, c) = v.robot.yaw.sin_cos();
        let (dx, dy) = (v.resident_pos[0] - v.robot.x, v.resident_pos[1] - v.robot.y);
        let target = [c * dx + s * dy, -s * dx + c * dy];
        [target[0] - self.depth_mount.position[0], target[1] - self.depth_mount.position[1]]
    }

    /// Horizontal distance from the D435 to the reported position, m.
    fn camera_range(&self, v: &WorldView) -> f32 {
        let p = self.from_camera(v);
        p[0].hypot(p[1])
    }

    /// Bearing of the reported position from the D435's axis, degrees.
    fn camera_bearing_deg(&self, v: &WorldView) -> f32 {
        let p = self.from_camera(v);
        p[1].atan2(p[0]).to_degrees()
    }

    /// Nearer than the D435 can see the floor at the reported position
    /// (`FALL_VIEW_FLOOR_MARGIN_M` beyond where the floor enters its view).
    fn too_near_to_look(&self, v: &WorldView) -> bool {
        let Some((_, scene)) = &self.depth else { return false };
        let near = FALL_VIEW_RANGE_M.0.max(scene.floor_in_view_from_m + FALL_VIEW_FLOOR_MARGIN_M);
        self.camera_range(v) < near
    }

    /// Drive out to the look distance from the reported position (once per
    /// response), facing away from it the way it came: forward, with the
    /// LiDAR and the D435 ahead, never reversing into the neck tube's blind
    /// rear sector.
    fn start_back_off(&mut self, v: &WorldView) {
        let robot = [v.robot.x, v.robot.y];
        let u = if dist(v.resident_pos, robot) > 1e-3 {
            unit(v.resident_pos, robot)
        } else {
            [-v.robot.yaw.cos(), -v.robot.yaw.sin()]
        };
        let look = [v.resident_pos[0] + u[0] * LOOK_RANGE_M, v.resident_pos[1] + u[1] * LOOK_RANGE_M];
        self.backed_off = true;
        if self.go_avoiding_aid(v, look) {
            self.phase = Phase::BackOff;
            self.look_since = None;
        }
    }

    fn back_off(&mut self, v: &WorldView) -> PhaseStep {
        if self.nav.arrived(v.robot) {
            self.nav.stop();
            // From the look distance, the approach again: its look pause takes
            // the views. With no standoff point it stays at the look distance
            // (and has said why).
            if self.plan_fall_standoff(v).is_some() {
                self.say_radar_share();
                self.phase = Phase::ToFallen;
            } else {
                self.phase = Phase::FaceResident;
            }
        }
        (
            self.nav.command(v.robot),
            BodyTargets::alert_driving(),
            RobotMode::Responding,
            None,
        )
    }

    fn emit(&mut self, kind: EventKind, sev: Severity, msg: &str) {
        self.events.push((kind, sev, msg.to_string()));
    }

    /// The robot leaves the dispatch it is on without finishing it (no
    /// RobotArrived): say so, once, with `reason`.
    fn stand_down(&mut self, reason: &str) {
        if std::mem::take(&mut self.dispatch_open) {
            self.emit(STOOD_DOWN_EVENT, Severity::Info, &format!("Robot stood down: {reason}"));
        }
    }

    pub fn tick(&mut self, v: &WorldView) -> MissionOutput {
        // The overlap guard: the robot's footprint over a keep-out zone means
        // the planner or the localiser has failed, and moving on could be the
        // fall. It stops there, says so once, and does not move on its own again.
        if !self.keep_out_stopped && self.nav.keep_out_overlaps([v.robot.x, v.robot.y], self.nav.robot_radius()) {
            self.keep_out_stopped = true;
            self.nav.stop();
            // No response is under way any more: a later alert is a new one,
            // and is answered (`stopped`).
            self.phase = Phase::Waiting;
            self.fall_pending = false;
            self.dispatch_open = false;
            self.emit(STOOD_DOWN_EVENT, Severity::Alert, KEEP_OUT_STOP);
        }
        if self.keep_out_stopped {
            return self.stopped();
        }
        // On hold, the robot stays on its dock: each alert is answered once
        // with the reason and does not stay pending (a clearance given later
        // must not send it to an old fall).
        if let Clearance::Hold(reason) = &self.clearance {
            if self.phase == Phase::Docked && self.fall_pending {
                let msg = format!("{HOLD_PREFIX}{reason}");
                self.fall_pending = false;
                self.emit(STOOD_DOWN_EVENT, Severity::Alert, &msg);
            }
        }
        let recheck = self.standoff_failed_at.is_none_or(|t| v.t - t >= STANDOFF_RECHECK_S);
        if self.fall_pending && !self.handling_fall() && recheck {
            if self.plan_fall_standoff(v).is_some() {
                // The response starts: the alert is now being handled. Until a
                // standoff point and a route to it exist it stays pending and
                // is planned again every `STANDOFF_RECHECK_S`.
                self.fall_pending = false;
                self.said_no_standoff = false;
                self.said_radar_share = false;
                self.emit(DISPATCHED_EVENT, Severity::Info, FALL_ERRAND_START);
                self.say_radar_share();
                self.dispatch_open = true;
                self.phase = Phase::ToFallen;
                // Its time bound, from the path just planned (`fall_leg_bound_s`).
                self.fall_deadline = self.start_leg(ErrandLeg::Fall, v);
                // A new response: its own depth and breathing checks.
                self.fall_views.clear();
                self.unseen_views = 0;
                self.depth_checked = false;
                self.staff_during_check = false;
                self.blocked_since = None;
                self.responding_since = None;
                self.aim_window.clear();
                self.held_pitch = None;
                self.look_since = None;
                self.backed_off = false;
                self.breathing_reported = false;
                self.breathing_failed = false;
            }
        }
        // Too near the reported position to see the floor there: out to look first.
        if self.handling_fall() && self.phase != Phase::BackOff && !self.depth_checked && !self.backed_off && self.too_near_to_look(v) {
            self.start_back_off(v);
        }
        // On the way to a fall, staff got there first and have the resident up:
        // the incident is theirs, and the robot waits clear of their route.
        let on_floor = matches!(v.resident_state, Some(PersonState::LyingOnFloor | PersonState::SittingOnFloor));
        if matches!(self.phase, Phase::ToFallen | Phase::BackOff) && v.staff_present && !on_floor {
            if let Some(next) = self.wait_clear(v) {
                self.stand_down("staff took over");
                self.fall_deadline = None;
                self.phase = next;
            }
        }
        // Not with the resident by the fall leg's bound: say so and wait clear
        // of the staff's route (or go home), rather than drive on without end.
        if self.handling_fall() && self.fall_deadline.is_some_and(|d| v.t > d) {
            self.stand_down("the resident could not be reached in time");
            self.fall_deadline = None;
            self.nav.stop();
            if let Some(next) = self.wait_clear(v) {
                self.phase = next;
            } else {
                self.go_home(v);
            }
        }
        let (mut cmd, mut body, mode, radar) = match self.phase {
            Phase::Docked => self.docked(),
            Phase::Waiting => self.waiting(v),
            Phase::ToFallen => self.drive_to_fallen(v),
            Phase::FaceResident => self.face_resident(v),
            Phase::Responding => self.responding(v),
            Phase::BackOff => self.back_off(v),
            Phase::Returning => self.returning(v),
            Phase::AlignToDock => self.align_to_dock(v),
        };
        // The safety controller has stopped the robot (bumper, cliff, e-stop,
        // ...): it brakes and holds whatever is asked, so the mission asks for
        // nothing until it is ready again, and says so once a stop when it
        // wanted to move (`SAFETY_STOP_EVENT`). The phase and its deadline go on.
        match self.safety.stopped {
            Some(reason) => {
                if (cmd.v != 0.0 || cmd.omega != 0.0) && !std::mem::replace(&mut self.said_safety_stop, true) {
                    self.emit(SAFETY_STOP_EVENT, Severity::Alert, &format!("Robot stopped by its safety controller: {reason}"));
                }
                cmd = VelocityCommand::default();
            }
            None => self.said_safety_stop = false,
        }
        // Speed and separation: never faster than lets the robot stop before the
        // nearest thing ahead (speed-dependent protective field). Every return
        // counts, the walking aid's too: nothing is excluded.
        self.last_on_floor = matches!(v.resident_state, Some(PersonState::LyingOnFloor | PersonState::SittingOnFloor));
        let depth_check = self.fall_view(v);
        self.depth_new = false;
        let mut blocked = false;
        if cmd.v > 0.0 {
            let mut c = if self.scan.is_empty() {
                f32::INFINITY
            } else {
                separation::forward_clearance(&self.scan, self.scan_step_deg, separation::FORWARD_HALF_ANGLE_DEG, crate::lidar::mount_xy())
            };
            if let Some((t, scene)) = &self.depth {
                let d = scene.clearance_ahead(separation::FORWARD_HALF_ANGLE_DEG);
                // The frame is up to one depth period old: count the distance driven since.
                c = c.min(d - self.last_v.max(0.0) * (v.t - t).max(0.0));
            }
            // What the site map says is ahead counts too (glass, dark surfaces, blind spots).
            c = c.min(self.nav.map_clearance(v.robot, separation::FORWARD_HALF_ANGLE_DEG, 3.0));
            // Stop before it, and near it no faster than a contact the bumper absorbs.
            let limit = separation::speed_limit(c);
            blocked = limit <= 0.0;
            cmd.v = cmd.v.min(limit);
        }
        // Stop short of the person instead of pushing on to the stand-off point.
        if self.phase == Phase::ToFallen && blocked && dist([v.robot.x, v.robot.y], v.resident_pos) <= STOP_SHORT_RADIUS_M {
            let since = *self.blocked_since.get_or_insert(v.t);
            if v.t - since >= STOP_SHORT_S {
                self.nav.stop();
                self.phase = Phase::FaceResident;
                self.blocked_since = None;
            }
        } else {
            self.blocked_since = None;
        }
        self.video_policy(mode, &mut body);
        self.last_v = cmd.v;
        self.last_head_pitch = body.head_pitch_rad;
        MissionOutput {
            cmd,
            mode,
            body,
            path: self.nav.path(v.robot),
            events: std::mem::take(&mut self.events),
            radar_target: radar,
            depth_check,
            leg_started: self.leg_started.take(),
        }
    }

    /// Video policy (docs/PLAN.md §1a #7): the depth silhouette and audio by
    /// default; the camera opens in an emergency only with the resident's
    /// prior consent, and for a call the resident started. An emergency ends
    /// a call. Every opening and closing is an event.
    fn video_policy(&mut self, mode: RobotMode, body: &mut BodyTargets) {
        if mode == RobotMode::Responding {
            self.call = None;
            body.shutter_open = self.consent_emergency_video;
        } else if self.call.is_some() {
            *body = BodyTargets::video_call();
        } else {
            body.shutter_open = false;
        }
        if body.shutter_open != self.shutter_open {
            self.shutter_open = body.shutter_open;
            if !body.shutter_open {
                self.emit(EventKind::RobotCameraClosed, Severity::Info, "Head camera shutter closed");
            } else if let Some(with) = self.call.clone() {
                self.emit(
                    EventKind::RobotCameraOpened,
                    Severity::Info,
                    &format!("Head camera open: video call the resident started with {with}"),
                );
            } else {
                self.emit(
                    EventKind::RobotCameraOpened,
                    Severity::Info,
                    "Head camera open: emergency video for the carer (prior consent on file)",
                );
            }
        }
    }

    /// Plan to the first place clear of the resident's routes
    /// (`clear_places`) it has a route to, around the walking aid and a
    /// seated resident's legs, trying at most `CLEAR_PLACE_TRIES`. The place, if any.
    fn go_wait(&mut self, v: &WorldView) -> Option<[f32; 2]> {
        let tries: Vec<[f32; 2]> = self.clear_places.iter().take(CLEAR_PLACE_TRIES).copied().collect();
        tries.into_iter().find(|&p| self.go_around(v, p, true))
    }

    /// Off to wait, by the priority: (1) a waiting place clear of where the
    /// resident stands up and of their routes, and seen whole by the room
    /// camera (`clear_places`); (2) with no such place on the map, the dock:
    /// the robot goes home, saying so once, rather than wait where the
    /// resident walks or where the room node cannot see it whole. The phase
    /// it set off in (Waiting, or Returning); None when there are waiting
    /// places but no route to one yet.
    fn wait_clear(&mut self, v: &WorldView) -> Option<Phase> {
        if self.clear_places.is_empty() {
            if !std::mem::replace(&mut self.said_no_waiting_place, true) {
                self.emit(EventKind::RobotDispatched, Severity::Info, "Robot going home: no waiting place clear of the resident's routes where the room camera sees it whole");
            }
            self.go_home(v);
            return (self.phase == Phase::Returning).then_some(Phase::Returning);
        }
        self.go_wait(v).map(|_| Phase::Waiting)
    }

    /// Where the room camera sees the robot whole: the commissioned grid,
    /// free where it does (vigil-nodes `RobotSetupMsg::room_view`). The
    /// waiting places are those clear of the resident's routes and seen whole.
    pub fn with_room_view(mut self, view: Option<Grid>) -> Self {
        self.set_room_view(view);
        self
    }

    /// `with_room_view` on a running mission: the room view given again,
    /// after a new map version dropped it (`set_map`), and the waiting places
    /// derived again with it.
    pub fn set_room_view(&mut self, view: Option<Grid>) {
        self.room_view = view;
        self.clear_places = clear_places(&self.nav, &self.places, &self.routes, self.room_view.as_ref());
    }

    /// The resident's routes the robot keeps clear of while it waits (`resident_routes`).
    pub fn routes(&self) -> &[Vec<[f32; 2]>] {
        &self.routes
    }

    /// The places clear of them it waits at, in the order it tries them.
    pub fn waiting_places(&self) -> &[[f32; 2]] {
        &self.clear_places
    }

    /// The places it was provisioned with.
    pub fn places(&self) -> &MissionPlaces {
        &self.places
    }

    /// Plan to `goal` keeping clear of the walking aid where the room node
    /// puts it, grown by the bound it stated with that estimate (at least
    /// `AID_ROUTE_MARGIN_MIN_M`); with no route so, grown by
    /// `AID_ROUTE_MARGIN_MIN_M` only.
    fn go_avoiding_aid(&mut self, v: &WorldView, goal: [f32; 2]) -> bool {
        self.go_around(v, goal, false)
    }

    /// `go_avoiding_aid`, and with `around_seated` clear of a seated
    /// resident's legs too (`seated_legs`): the fall response's waits
    /// (`go_wait`) plan so.
    fn go_around(&mut self, v: &WorldView, goal: [f32; 2], around_seated: bool) -> bool {
        let margin = route_margin(v);
        if self.go_around_by(v, goal, around_seated, margin) {
            return true;
        }
        margin > AID_ROUTE_MARGIN_MIN_M && self.go_around_by(v, goal, around_seated, AID_ROUTE_MARGIN_MIN_M)
    }

    /// The walking aid where the room node puts it, grown by `margin` on
    /// every side, turned as it is parked (its heading is not perceived).
    fn aid_obstacle(&self, v: &WorldView, margin: f32) -> Obstacle {
        Obstacle {
            centre: v.walker_pos,
            size: [self.places.aid_size[0] + 2.0 * margin, self.places.aid_size[1] + 2.0 * margin],
            yaw: self.places.aid_parked_yaw,
        }
    }

    /// `go_around` with the aid grown by `margin`, m.
    fn go_around_by(&mut self, v: &WorldView, goal: [f32; 2], around_seated: bool, margin: f32) -> bool {
        let mut obstacles = vec![self.aid_obstacle(v, margin)];
        let legs = if around_seated { self.seated_legs(v) } else { None };
        if let Some(legs) = legs {
            // A goal inside the resident's clearance has no route clear of
            // their legs (the planner would move it to beside them).
            if contains(&legs, goal, self.nav.robot_radius()) {
                return false;
            }
            obstacles.push(legs);
        }
        self.nav.set_obstacles(obstacles);
        self.nav.go_to(v.robot, goal)
    }

    /// Where a resident the room node reports seated has their legs, as a
    /// planner obstacle; None when not seated. On the bed edge their legs
    /// point to where they stand up (`MissionPlaces::stand_up`): a box from
    /// their reported position that way, `SEATED_REACH_M` long and
    /// `SEATED_BREADTH_M` wide. Seated elsewhere (a chair, a wheelchair) the
    /// way they face is not known: a square `SEATED_REACH_M` around them.
    /// Since the walker errand's descope (2026-11-15) the fall response's
    /// waits (`go_wait`) are its only caller.
    fn seated_legs(&self, v: &WorldView) -> Option<Obstacle> {
        let at = v.resident_pos;
        match v.resident_state? {
            PersonState::SittingOnBedEdge if dist(at, self.places.stand_up) > 0.05 => {
                let u = unit(at, self.places.stand_up);
                Some(Obstacle {
                    centre: [at[0] + u[0] * SEATED_REACH_M / 2.0, at[1] + u[1] * SEATED_REACH_M / 2.0],
                    size: [SEATED_REACH_M, SEATED_BREADTH_M],
                    yaw: u[1].atan2(u[0]),
                })
            }
            PersonState::SittingOnBedEdge | PersonState::SittingInChair | PersonState::SittingInWheelchair => {
                Some(Obstacle { centre: at, size: [2.0 * SEATED_REACH_M; 2], yaw: 0.0 })
            }
            _ => None,
        }
    }

    /// The planned path's length from the robot, m.
    fn planned_path_m(&self, v: &WorldView) -> f32 {
        let path = self.nav.path(v.robot);
        path.windows(2).map(|w| dist(w[0], w[1])).sum::<f32>() + path.first().map_or(0.0, |p| dist([v.robot.x, v.robot.y], *p))
    }

    /// An errand's leg starts now: its deadline (`LegStart::bound_s` of
    /// the planned path), and the leg reported in this tick's output.
    fn start_leg(&mut self, leg: ErrandLeg, v: &WorldView) -> Option<f32> {
        let start = LegStart { leg, planned_m: self.planned_path_m(v) };
        self.leg_started = Some(start);
        Some(v.t + start.bound_s())
    }

    /// Say, once a response, that the planned standoff is one from which the
    /// head radar may not follow awake breathing (its radial share above
    /// `max_radial_share`): no clear, reachable standoff had a share under it
    /// (`standoff_candidates`: at 20 Hz no point of the 0.6 m circle is
    /// `chest_distance_for_share` from the chest, with the room node's body
    /// axis or without).
    fn say_radar_share(&mut self) {
        let Some((s, max_share)) = self.standoff_share else { return };
        if s > max_share && !std::mem::replace(&mut self.said_radar_share, true) {
            let hz = vigil_core::radar::head_radar_config().frame_rate_hz;
            self.emit(
                DISPATCHED_EVENT,
                Severity::Info,
                &format!("{RADAR_SHARE_NOTE}: {s:.2} of the chest's motion along its line, above the {max_share:.2} its {hz:.0} Hz frames follow (asleep breaths are faster still)"),
            );
        }
    }

    /// Where a fall response stands, and the route there. The rule: of the
    /// standoff points around where the room node reports the person
    /// (`standoff_candidates`, nearest the robot's own bearing first), the
    /// first
    /// - that the robot can stand at with the walking aid grown by the route
    ///   margin (`route_margin`; with `AID_ROUTE_MARGIN_MIN_M` only when no
    ///   point is clear with the full one),
    /// - from which the head radar's line to the chest (`lying_chest`), up to
    ///   their body (`RADAR_VIEW_BODY_M` short of it), crosses neither the
    ///   believed walking aid nor the site map's walls and furniture,
    /// - and that a route reaches.
    /// The route goes to that point itself (`Navigator::go_to_first`), never
    /// to a substitute the planner picks. The points are the circle of
    /// `standoff_m`. Without the room node's body axis
    /// (`WorldView::resident_head_pos`, `body_axis`) the chest is taken at the
    /// reported position, and the head radar's range and beam are the same at
    /// every bearing: a standoff they rule out (`head_radar_measures_from`)
    /// has no point at all. With it, the points that keep off the body come
    /// first, the lowest share at the chest first. None: nothing is planned,
    /// and the robot says so, once a response.
    fn plan_fall_standoff(&mut self, v: &WorldView) -> Option<[f32; 2]> {
        let at = v.resident_pos;
        let robot = [v.robot.x, v.robot.y];
        let r = self.places.standoff_m;
        let neck = BodyTargets::responding().neck_m;
        // The chest along the room node's body axis; without one, where the
        // room node reports the person (every bearing's share is then the same).
        let axis = body_axis(at, v.resident_head_pos);
        let chest = lying_chest(at, axis);
        let share = |p: [f32; 2]| chest_radial_share(p, chest, neck);
        let max_share = max_radial_share(&vigil_core::radar::head_radar_config());
        let own = if dist(at, robot) > 1e-3 { (robot[1] - at[1]).atan2(robot[0] - at[0]) } else { v.robot.yaw + std::f32::consts::PI };
        // Where the phase method follows awake breathing first (`max_radial_share`), else the lowest
        // share; with the body axis, the points off the body first.
        let points = standoff_candidates(at, own, axis, r, neck, max_share);
        let mut keep_out_only = false;
        let found = if !points.is_empty() {
            let full = route_margin(v);
            let margins = if full > AID_ROUTE_MARGIN_MIN_M { vec![full, AID_ROUTE_MARGIN_MIN_M] } else { vec![full] };
            let aid = self.aid_obstacle(v, 0.0);
            let mut found = None;
            // The site map's walls and fixed furniture (the planner's raw map).
            let map = self.nav.map().clone();
            let accept = |p: [f32; 2]| radar_view_clear(&map, &aid, p, chest);
            for margin in margins {
                self.nav.set_obstacles(vec![self.aid_obstacle(v, margin)]);
                if let Some(p) = self.nav.go_to_first(v.robot, &points, accept) {
                    found = Some(p);
                    break;
                }
                // Would a route exist but for the keep-out zones? (Diagnostic: never driven.)
                keep_out_only |= self.nav.only_keep_out_blocks(v.robot, &points, accept);
            }
            found
        } else {
            None
        };
        match found {
            Some(p) => {
                self.standoff_failed_at = None;
                self.standoff_share = Some((share(p), max_share));
            }
            None => {
                self.standoff_failed_at = Some(v.t);
                if !std::mem::replace(&mut self.said_no_standoff, true) {
                    if keep_out_only {
                        // Only keep-out zones are in the way: the robot stays where
                        // it is, and staff must go themselves.
                        self.emit(STOOD_DOWN_EVENT, Severity::Alert, KEEP_OUT_NO_ROUTE);
                    } else {
                        self.emit(DISPATCHED_EVENT, Severity::Alert, NO_STANDOFF);
                    }
                }
            }
        }
        found
    }

    fn docked(&mut self) -> PhaseStep {
        // No head-radar breathing while docked [D]: from the dock the radar sees the
        // chest ~21° below horizontal, so only ~35% of the vertical chest motion, at
        // ~5 dB SNR; one estimate in the night scenario was 6 bpm off. The ceiling
        // radar above the bed measures in-bed breathing at ~23 dB SNR. The robot
        // measures only when it is close, during a response (0.8 m, ~19 dB).
        (
            VelocityCommand::default(),
            BodyTargets::night_watch(),
            RobotMode::Docked,
            None,
        )
    }

    fn waiting(&mut self, v: &WorldView) -> PhaseStep {
        if self.nav.arrived(v.robot) {
            self.nav.stop();
        }
        if v.resident_state == Some(PersonState::LyingInBed) {
            self.stand_down("resident back in bed");
            self.go_home(v);
        }
        let mode = if self.nav.active() {
            RobotMode::Navigating
        } else {
            RobotMode::Waiting
        };
        (
            self.nav.command(v.robot),
            BodyTargets::path_light(),
            mode,
            None,
        )
    }

    fn drive_to_fallen(&mut self, v: &WorldView) -> PhaseStep {
        // Pause to look: from about 1.8 m the D435, tilted 12° up, sees a
        // person seated on a chair whole (HARDWARE's mount decision); nearer,
        // its view cuts them off at the top and misses the floor at the bottom.
        let d = dist([v.robot.x, v.robot.y], v.resident_pos);
        if self.depth.is_some() && !self.depth_checked && d <= LOOK_RANGE_M {
            // The hold counts from when the reported position is in the fall-view
            // field; until then the robot turns towards it on the spot.
            let (turn, _) = turn_toward(v.robot, heading([v.robot.x, v.robot.y], v.resident_pos));
            let facing = self.camera_bearing_deg(v).abs() <= FALL_VIEW_HALF_ANGLE_DEG;
            let since = if facing { *self.look_since.get_or_insert(v.t) } else { self.look_since.unwrap_or(v.t) };
            if v.t - since < LOOK_HOLD_S {
                return (
                    VelocityCommand { v: 0.0, omega: turn.omega },
                    BodyTargets::alert_driving(),
                    RobotMode::Responding,
                    None,
                );
            }
        }
        if self.nav.arrived(v.robot) {
            self.nav.stop();
            self.phase = Phase::FaceResident;
        }
        (
            self.nav.command(v.robot),
            BodyTargets::alert_driving(),
            RobotMode::Responding,
            None,
        )
    }

    fn face_resident(&mut self, v: &WorldView) -> PhaseStep {
        let (cmd, done) = turn_toward(v.robot, heading([v.robot.x, v.robot.y], v.resident_pos));
        if done {
            self.emit(ARRIVED_EVENT, Severity::Info, "Robot with the resident");
            self.dispatch_open = false;
            self.fall_deadline = None;
            self.phase = Phase::Responding;
        }
        (
            cmd,
            BodyTargets::alert_driving(),
            RobotMode::Responding,
            None,
        )
    }

    fn responding(&mut self, v: &WorldView) -> PhaseStep {
        let on_floor = matches!(
            v.resident_state,
            Some(PersonState::LyingOnFloor | PersonState::SittingOnFloor)
        );
        let since = *self.responding_since.get_or_insert(v.t);
        // A breathing check that never got a reading is reported, once.
        if on_floor && !self.breathing_reported && !self.breathing_failed && v.t - since >= BREATHING_CHECK_TIMEOUT_S {
            self.breathing_failed = true;
            self.emit(
                EventKind::RobotBreathingCheck,
                Severity::Alert,
                &format!("Breathing check failed: no head-radar reading in {BREATHING_CHECK_TIMEOUT_S:.0} s"),
            );
        }
        if !on_floor && v.staff_present {
            // Staff have taken over: the incident is theirs. Wait clear of their
            // route; Waiting returns to the dock once the resident is back in bed.
            if let Some(next) = self.wait_clear(v) {
                self.fall_pending = false;
                self.phase = next;
            }
        }
        let mut body = BodyTargets::responding();
        let mut radar = None;
        if on_floor {
            let aim = self.head_radar_aim(v, body.neck_m);
            body.head_pitch_rad = aim.0;
            radar = aim.1;
        }
        (VelocityCommand::default(), body, RobotMode::Responding, radar)
    }

    /// The head's pitch during a response, and the head radar's target while
    /// it may measure. The head radar's phase moves with its own position, so
    /// the head holds still while it measures: it is aimed once, from where
    /// the room node reports the person on average over the last
    /// `AIM_SMOOTH_S` (the reported position jitters frame to frame), and
    /// held. It is aimed again only when that average's pitch leaves the
    /// head radar's vertical half-power beam around the held aim (half of
    /// vigil-core `HPBW_E_PLANE_DEG`). While the head turns to a new aim, at
    /// the head's rate (vigil-hw `head_rate`), the head radar does not
    /// measure: its breathing window starts again once the head is still.
    /// (The 1bb1546 night: the pitch was set every tick from the raw position
    /// and stepped every 0.1 s, and every frame the gate flagged as motion
    /// was a head-radar jump of 0.8–4.2 mm.)
    fn head_radar_aim(&mut self, v: &WorldView, neck_m: f32) -> (f32, Option<[f32; 2]>) {
        self.aim_window.push_back((v.t, v.resident_pos));
        while self.aim_window.front().is_some_and(|(t, _)| v.t - t > AIM_SMOOTH_S) {
            self.aim_window.pop_front();
        }
        let n = self.aim_window.len() as f32;
        let (sx, sy) = self.aim_window.iter().fold((0.0, 0.0), |(x, y), (_, p)| (x + p[0], y + p[1]));
        let at = [sx / n, sy / n];
        let need = self.aim_pitch(v, at, neck_m);
        let half_beam = (vigil_core::radar::HPBW_E_PLANE_DEG as f32 / 2.0).to_radians();
        let reaim = self.held_pitch.is_none_or(|h| (need - h).abs() > half_beam);
        if reaim {
            let turn = (need - self.last_head_pitch).abs();
            self.radar_from = v.t + turn / vigil_hw::RobotDesign::default().head_rate as f32;
            self.held_pitch = Some(need);
        }
        let pitch = self.held_pitch.unwrap_or(need);
        (pitch, (v.t >= self.radar_from).then_some(at))
    }

    fn go_home(&mut self, v: &WorldView) {
        let d = self.places.dock;
        if self.go_avoiding_aid(v, [d.x, d.y]) {
            self.phase = Phase::Returning;
        }
    }

    fn returning(&mut self, v: &WorldView) -> PhaseStep {
        if self.nav.arrived(v.robot) {
            self.nav.stop();
            self.phase = Phase::AlignToDock;
        }
        (
            self.nav.command(v.robot),
            BodyTargets::driving(),
            RobotMode::Returning,
            None,
        )
    }

    fn align_to_dock(&mut self, v: &WorldView) -> PhaseStep {
        let (cmd, done) = turn_toward(v.robot, self.places.dock.yaw);
        if done {
            self.phase = Phase::Docked;
        }
        (
            cmd,
            BodyTargets::driving(),
            RobotMode::Returning,
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_nav::{Grid, PursuitConfig};

    /// The bound the room node states with the walker estimate in these
    /// tests: the parking place's (0.334 m once corrected,
    /// perception/walker_place_bounds.json).
    const STATED_BOUND_M: f32 = 0.334;

    const RESIDENT: [f32; 2] = [4.0, 2.0];
    const DOCK: Pose2 = Pose2 {
        x: 0.6,
        y: 2.0,
        yaw: 0.0,
    };

    fn places(standoff_m: f32) -> MissionPlaces {
        MissionPlaces {
            dock: DOCK,
            wait_point: [1.0, 0.8],
            standoff_m,
            aid_size: [vigil_hw::walkers::WALKER.len_m as f32, vigil_hw::walkers::WALKER.wid_m as f32],
            aid_parked_yaw: 0.0,
            // Where the resident stands up at the bed.
            stand_up: [0.5, 3.2],
            // A bathroom door in the east wall and the exit in the south wall.
            bathroom_door: Some([6.0, 3.0]),
            apartment_exits: vec![[3.0, 0.0]],
        }
    }

    fn manager(map: &Grid, standoff_m: f32) -> MissionManager {
        let nav = Navigator::new(map, 0.27, PursuitConfig::default());
        MissionManager::new(nav, places(standoff_m))
    }

    fn open_room() -> Grid {
        Grid::new([0.0, 0.0], [6.0, 4.0], 0.04)
    }

    fn fall(t: f32) -> Alert {
        Alert {
            t: vigil_care::MonoS::from_f32(t),
            kind: EventKind::Fall,
            severity: Severity::Alarm,
            message: "On the floor: possible fall".into(),
            state: Some(PersonState::LyingOnFloor),
        }
    }

    fn view(t: f32, robot: Pose2, state: PersonState, staff: bool) -> WorldView {
        WorldView {
            t,
            robot,
            resident_pos: RESIDENT,
            resident_state: Some(state),
            walker_pos: [5.3, 3.4],
            walker_bound_m: STATED_BOUND_M,
            staff_present: staff,
            resident_head_pos: None,
        }
    }

    /// Errands started: a RobotDispatched with the errand's start message
    /// (vigil-wing `errands`; any other RobotDispatched is a note).
    fn dispatches(events: &[(EventKind, Severity, String)]) -> usize {
        events.iter().filter(|e| e.0 == EventKind::RobotDispatched && e.2 == FALL_ERRAND_START).count()
    }

    /// Dispatch to a fall and arrive; returns the robot's pose beside the resident.
    fn respond(m: &mut MissionManager, sent: &mut usize) -> Pose2 {
        m.on_alert(&fall(10.0));
        let out = m.tick(&view(10.0, DOCK, PersonState::LyingOnFloor, false));
        *sent += dispatches(&out.events);
        let goal = *out.path.last().expect("a route to the resident");
        let yaw = (RESIDENT[1] - goal[1]).atan2(RESIDENT[0] - goal[0]);
        let beside = Pose2 {
            x: goal[0],
            y: goal[1],
            yaw,
        };
        for i in 0..50 {
            let t = 11.0 + i as f32 * 0.05;
            let out = m.tick(&view(t, beside, PersonState::LyingOnFloor, false));
            *sent += dispatches(&out.events);
            if out.events.iter().any(|e| e.0 == EventKind::RobotArrived) {
                return beside;
            }
        }
        panic!("robot did not reach the resident");
    }

    #[test]
    fn a_repeat_fall_alert_during_the_response_does_not_redispatch_after_staff_take_over() {
        let mut m = manager(&open_room(), 0.8);
        let mut sent = 0;
        let beside = respond(&mut m, &mut sent);
        // The room node raises the fall again while the robot is with the resident.
        m.on_alert(&fall(15.0));
        // Staff arrive and get her off the floor; then she is back in bed.
        for i in 0..40 {
            let t = 20.0 + i as f32 * 0.05;
            let state = if i < 20 {
                PersonState::SittingOnBedEdge
            } else {
                PersonState::LyingInBed
            };
            let out = m.tick(&view(t, beside, state, true));
            sent += dispatches(&out.events);
        }
        assert_eq!(sent, 1, "the repeat alert re-dispatched the robot");
    }

    #[test]
    fn a_new_fall_after_the_incident_is_resolved_dispatches_again() {
        let mut m = manager(&open_room(), 0.8);
        let mut sent = 0;
        let beside = respond(&mut m, &mut sent);
        for i in 0..20 {
            let t = 20.0 + i as f32 * 0.05;
            let out = m.tick(&view(t, beside, PersonState::LyingInBed, true));
            sent += dispatches(&out.events);
        }
        assert_eq!(sent, 1);
        // Later, a new fall: the robot goes again.
        m.on_alert(&fall(60.0));
        let out = m.tick(&view(60.0, beside, PersonState::LyingOnFloor, false));
        sent += dispatches(&out.events);
        assert_eq!(sent, 2, "a new incident must dispatch the robot");
    }

    #[test]
    fn a_fall_alert_is_kept_until_a_route_exists() {
        // The resident is walled in: no route, so nothing can start.
        let mut walled = open_room();
        walled.fill_box([3.0, 2.0], [0.2, 4.0], 0.0);
        let mut m = manager(&walled, 0.5);
        m.on_alert(&fall(1.0));
        let out = m.tick(&view(1.0, DOCK, PersonState::LyingOnFloor, false));
        assert_eq!(dispatches(&out.events), 0);
        assert!(
            m.fall_pending,
            "the fall alert was dropped after a failed plan"
        );
    }

    fn opened(events: &[(EventKind, Severity, String)]) -> Vec<String> {
        events.iter().filter(|e| e.0 == EventKind::RobotCameraOpened).map(|e| e.2.clone()).collect()
    }

    /// Tick in place beside the resident for `n` control periods: all events, and the last output.
    fn stay(
        m: &mut MissionManager,
        at: Pose2,
        t0: f32,
        n: usize,
        state: PersonState,
        staff: bool,
    ) -> (Vec<(EventKind, Severity, String)>, MissionOutput) {
        let mut events = Vec::new();
        let mut last = None;
        for i in 0..n {
            let out = m.tick(&view(t0 + i as f32 * 0.05, at, state, staff));
            events.extend(out.events.clone());
            last = Some(out);
        }
        (events, last.expect("n > 0"))
    }

    /// docs/PLAN.md §1a #7: without prior consent the shutter stays shut in an
    /// emergency; with it, the camera opens for the response and closes after.
    #[test]
    fn the_camera_opens_in_an_emergency_only_with_prior_consent() {
        let mut sent = 0;
        let mut m = manager(&open_room(), 0.8);
        let beside = respond(&mut m, &mut sent);
        let (ev, out) = stay(&mut m, beside, 14.0, 10, PersonState::LyingOnFloor, false);
        assert!(!out.body.shutter_open && opened(&ev).is_empty(), "opened without consent");

        let mut m = manager(&open_room(), 0.8);
        m.set_video_consent(true);
        let beside = respond(&mut m, &mut sent);
        let (ev, out) = stay(&mut m, beside, 14.0, 10, PersonState::LyingOnFloor, false);
        assert!(out.body.shutter_open);
        assert!(opened(&ev).iter().all(|e| e.contains("prior consent")), "{:?}", opened(&ev));
        // Staff take over and she is back in bed: the shutter closes.
        let (ev, out) = stay(&mut m, beside, 20.0, 40, PersonState::LyingInBed, true);
        assert!(!out.body.shutter_open);
        assert!(ev.iter().any(|e| e.0 == EventKind::RobotCameraClosed));
    }

    #[test]
    fn a_call_the_resident_starts_opens_the_camera_until_it_ends() {
        let mut m = manager(&open_room(), 0.8);
        m.on_call(true, "her daughter");
        let out = m.tick(&view(1.0, DOCK, PersonState::SittingInChair, false));
        assert!(out.body.shutter_open);
        let o = opened(&out.events);
        assert!(o.len() == 1 && o[0].contains("call") && o[0].contains("her daughter"), "{o:?}");
        m.on_call(false, "");
        let out = m.tick(&view(2.0, DOCK, PersonState::SittingInChair, false));
        assert!(!out.body.shutter_open && out.events.iter().any(|e| e.0 == EventKind::RobotCameraClosed));
    }

    /// The breathing check is the robot's own head-radar reading, reported
    /// once per response to a person on the floor; none in time fails the check.
    #[test]
    fn the_breathing_check_comes_from_the_robot_s_own_reading() {
        let est = |rate| BreathingEstimate {
            t: vigil_core::time::Nanos(0),
            rate_bpm: rate,
            quality: 3.0,
            distance_m: 0.6,
            echo_snr_db: 20.0,
            motion_snr_db: 20.0,
            flag: vigil_core::state::BreathingFlag::Ok,
        };
        let checks = |ev: &[(EventKind, Severity, String)]| {
            ev.iter()
                .filter(|e| e.0 == EventKind::RobotBreathingCheck)
                .map(|e| e.2.clone())
                .collect::<Vec<_>>()
        };
        let mut m = manager(&open_room(), 0.8);
        m.observe_breathing(&est(15.0));
        assert!(checks(&m.tick(&view(1.0, DOCK, PersonState::LyingInBed, false)).events).is_empty());
        let mut sent = 0;
        let beside = respond(&mut m, &mut sent);
        let (_, out) = stay(&mut m, beside, 14.0, 2, PersonState::LyingOnFloor, false);
        // The head (and its radar) is pitched at where the room node sees her, within the joint.
        assert!(out.body.head_pitch_rad < -0.2 && out.body.head_pitch_rad >= -0.8, "{}", out.body.head_pitch_rad);
        m.observe_breathing(&est(15.0));
        m.observe_breathing(&est(16.0));
        let (ev, _) = stay(&mut m, beside, 14.2, 2, PersonState::LyingOnFloor, false);
        assert_eq!(checks(&ev), vec!["Breathing 15 per minute (head radar at 0.6 m)".to_string()]);
        // Another response with no reading: the check fails, once, after the timeout.
        let mut m = manager(&open_room(), 0.8);
        let beside = respond(&mut m, &mut sent);
        let n = (BREATHING_CHECK_TIMEOUT_S / 0.05) as usize + 4;
        let (ev, _) = stay(&mut m, beside, 14.0, n, PersonState::LyingOnFloor, false);
        let c = checks(&ev);
        assert!(c.len() == 1 && c[0].starts_with("Breathing check failed"), "{c:?}");
    }

    /// Reported positions of a person on the floor as the room node jitters
    /// them: `at` plus up to the measured p95 (0.27 m, apt-1's falls) either
    /// way on each axis, a different draw every tick.
    fn jittered(at: [f32; 2], i: usize) -> [f32; 2] {
        let u = |k: u64| ((k.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0;
        [at[0] + 0.27 * u(2 * i as u64 + 1), at[1] + 0.27 * u(2 * i as u64 + 2)]
    }

    /// One fall response from arrival: `ticks` of 0.05 s with the reported
    /// position `pos(i)`; per tick the head's commanded pitch and the head
    /// radar's target.
    fn responding_ticks(m: &mut MissionManager, beside: Pose2, ticks: usize, pos: impl Fn(usize) -> [f32; 2]) -> Vec<(f32, Option<[f32; 2]>)> {
        (0..ticks)
            .map(|i| {
                let t = 14.0 + i as f32 * 0.05;
                let out = m.tick(&WorldView { resident_pos: pos(i), ..view(t, beside, PersonState::LyingOnFloor, false) });
                (out.body.head_pitch_rad, out.radar_target)
            })
            .collect()
    }

    /// The 1bb1546 night: the head re-aimed at every tick's reported
    /// position, and every frame the head radar's gate flagged as motion was
    /// its own head moving. With the reported position jittering by the
    /// measured p95, the head now holds one pitch for 40 s from the moment
    /// the head radar starts measuring, and the head radar measures without
    /// a break.
    #[test]
    fn the_head_holds_still_while_the_head_radar_measures() {
        let mut m = manager(&open_room(), 0.6);
        let mut sent = 0;
        let beside = respond(&mut m, &mut sent);
        let ticks = responding_ticks(&mut m, beside, 800, |i| jittered(RESIDENT, i));
        let first = ticks.iter().position(|(_, r)| r.is_some()).expect("the head radar measures");
        let held = ticks[first].0;
        assert!(ticks[first..].iter().all(|(p, r)| *p == held && r.is_some()), "the head moved or the measurement stopped: {:?}", &ticks[first..first + 20]);
        assert!(first as f32 * 0.05 < 2.0, "the head radar started {:.2} s after arrival", first as f32 * 0.05);
    }

    /// The person is reported far enough away that the held aim's pitch
    /// leaves the head radar's half-power beam: the head aims again, once,
    /// and the head radar stops while the head turns, so its breathing
    /// window starts again with the head still (never a frame of the head
    /// moving inside a window).
    #[test]
    fn a_re_aim_restarts_the_head_radar_window() {
        let mut m = manager(&open_room(), 0.6);
        let mut sent = 0;
        let beside = respond(&mut m, &mut sent);
        let far = [beside.x + 2.5, beside.y + 1.9];
        let ticks = responding_ticks(&mut m, beside, 1200, |i| if i < 400 { jittered(RESIDENT, i) } else { jittered(far, i) });
        let changes: Vec<usize> = (1..ticks.len()).filter(|&i| ticks[i].0 != ticks[i - 1].0).collect();
        let first = ticks.iter().position(|(_, r)| r.is_some()).expect("measuring");
        let after_first: Vec<usize> = changes.iter().copied().filter(|&i| i > first).collect();
        assert_eq!(after_first.len(), 1, "re-aims after the first aim: {after_first:?}");
        let k = after_first[0];
        let turn_s = (ticks[k].0 - ticks[k - 1].0).abs() / vigil_hw::RobotDesign::default().head_rate as f32;
        let off = ticks[k..].iter().take_while(|(_, r)| r.is_none()).count();
        assert!(off as f32 * 0.05 >= turn_s - 0.05, "the head radar was off {:.2} s while the head turned for {turn_s:.2} s", off as f32 * 0.05);
        assert!(ticks[k + off..].iter().all(|(p, r)| *p == ticks[k].0 && r.is_some()), "after the re-aim the head moved or the measurement stopped");
    }

    /// A reportable head-radar estimate at `rate` per minute.
    fn ok_estimate(rate: f32) -> BreathingEstimate {
        BreathingEstimate {
            t: vigil_core::time::Nanos(0),
            rate_bpm: rate,
            quality: 3.0,
            distance_m: 0.6,
            echo_snr_db: 20.0,
            motion_snr_db: 20.0,
            flag: vigil_core::state::BreathingFlag::Ok,
        }
    }

    fn breathing_checks(ev: &[(EventKind, Severity, String)]) -> Vec<String> {
        ev.iter().filter(|e| e.0 == EventKind::RobotBreathingCheck).map(|e| e.2.clone()).collect()
    }

    /// Staff reaching the fallen resident before the head radar's first
    /// estimate delay the breathing check, they do not end it: with the
    /// resident still on the floor the robot keeps responding (it waits
    /// aside only once staff have the resident up), and the first reportable
    /// estimate, about 30 s after arrival, is reported (CAREHOME's reading of
    /// the headhold night: staff 0.18 s after the check is no cliff).
    #[test]
    fn staff_arriving_before_the_first_estimate_do_not_end_the_breathing_check() {
        let mut m = manager(&open_room(), 0.6);
        let mut sent = 0;
        let beside = respond(&mut m, &mut sent);
        let (before, _) = stay(&mut m, beside, 14.0, 500, PersonState::LyingOnFloor, false);
        let (with_staff, _) = stay(&mut m, beside, 39.0, 100, PersonState::LyingOnFloor, true);
        assert!(breathing_checks(&before).is_empty() && breathing_checks(&with_staff).is_empty());
        assert_eq!(m.phase, Phase::Responding, "staff arrived with the resident still down");
        m.observe_breathing(&ok_estimate(21.0));
        let (ev, _) = stay(&mut m, beside, 44.0, 2, PersonState::LyingOnFloor, true);
        assert_eq!(breathing_checks(&ev), vec!["Breathing 21 per minute (head radar at 0.6 m)".to_string()]);
        assert_eq!(m.phase, Phase::Responding);
    }

    /// The other way: once staff have the resident up (perceived off the
    /// floor with staff present) before the first estimate, the incident is
    /// theirs and the robot waits aside: a later estimate is not reported as
    /// a breathing check. So the check is delayed while the resident is down
    /// and lost only when they are up (as the 1bb1546 night's false
    /// "walking" at 218.6 s did).
    #[test]
    fn staff_with_the_resident_up_before_the_first_estimate_end_the_breathing_check() {
        let mut m = manager(&open_room(), 0.6);
        let mut sent = 0;
        let beside = respond(&mut m, &mut sent);
        stay(&mut m, beside, 14.0, 200, PersonState::LyingOnFloor, false);
        stay(&mut m, beside, 24.0, 20, PersonState::Standing, true);
        assert!(matches!(m.phase, Phase::Waiting | Phase::Returning), "{:?}", m.phase);
        m.observe_breathing(&ok_estimate(21.0));
        let (ev, _) = stay(&mut m, beside, 25.0, 2, PersonState::Standing, true);
        assert!(breathing_checks(&ev).is_empty(), "{ev:?}");
    }

    /// With a depth camera, the robot pauses about 1.8 m from the reported
    /// fall to look (the D435 sees a seated person whole only from there),
    /// then goes on; without one it does not pause.
    #[test]
    fn the_robot_pauses_to_look_before_the_last_approach() {
        let empty = DepthImage {
            width: 4,
            height: 2,
            fx: 2.0,
            fy: 2.0,
            cx: 2.0,
            cy: 1.0,
            depth_mm: vec![0; 8],
        };
        let near = Pose2 {
            x: RESIDENT[0] - 1.6,
            y: RESIDENT[1],
            yaw: 0.0,
        };
        for with_depth in [true, false] {
            let mut m = manager(&open_room(), 0.8);
            m.on_alert(&fall(10.0));
            m.tick(&view(10.0, DOCK, PersonState::LyingOnFloor, false));
            if with_depth {
                m.observe_depth(10.5, &empty);
            }
            let held = m.tick(&view(10.5, near, PersonState::LyingOnFloor, false));
            let later = m.tick(&view(10.5 + LOOK_HOLD_S + 0.1, near, PersonState::LyingOnFloor, false));
            if with_depth {
                assert_eq!(held.cmd.v, 0.0, "the robot must stop to look");
                assert!(later.cmd.v > 0.0, "and go on after the hold");
            } else {
                assert!(held.cmd.v > 0.0, "no depth camera: no pause");
            }
        }
    }

    /// The robot moved by its own command (unicycle).
    fn advance(p: Pose2, c: VelocityCommand, dt: f32) -> Pose2 {
        Pose2 {
            x: p.x + c.v * p.yaw.cos() * dt,
            y: p.y + c.v * p.yaw.sin() * dt,
            yaw: p.yaw + c.omega * dt,
        }
    }

    /// Where a resident sits up in these tests: on the bed edge beside the
    /// stand-up point, facing the room (south-east).
    const BED_EDGE: ([f32; 2], f32) = ([0.4, 3.3], -0.785);

    /// On the way to a fall, staff get there first and have the resident up:
    /// the robot stands down ("staff took over") once and waits clear; when
    /// the resident is back in bed it goes home without a second stand-down.
    #[test]
    fn staff_first_at_a_fall_stand_the_robot_down() {
        let mut m = manager(&open_room(), 0.8);
        m.on_alert(&fall(10.0));
        let mut events = Vec::new();
        events.extend(m.tick(&view(10.0, DOCK, PersonState::LyingOnFloor, false)).events);
        events.extend(m.tick(&view(10.2, DOCK, PersonState::SittingOnBedEdge, true)).events);
        for i in 0..20 {
            events.extend(m.tick(&view(10.4 + i as f32 * 0.05, DOCK, PersonState::LyingInBed, true)).events);
        }
        let downs: Vec<_> = events.iter().filter(|e| e.0 == STOOD_DOWN_EVENT).map(|e| e.2.as_str()).collect();
        assert_eq!(downs, ["Robot stood down: staff took over"], "{events:?}");
        assert!(!events.iter().any(|e| e.0 == EventKind::RobotArrived));
    }

    /// With no waiting place both clear of the resident's routes and seen
    /// whole by the room camera (here it sees the robot nowhere), the robot
    /// goes home when staff take over its fall response, saying why once,
    /// rather than wait where the resident walks or where the room node
    /// cannot see it whole.
    #[test]
    fn with_no_waiting_place_clear_and_in_view_the_robot_goes_home_when_staff_take_over() {
        let mut nowhere = open_room();
        for y in 0..nowhere.h {
            for x in 0..nowhere.w {
                nowhere.set((x, y), true);
            }
        }
        let mut m = manager(&open_room(), 0.8).with_room_view(Some(nowhere));
        assert!(m.waiting_places().is_empty(), "{:?}", m.waiting_places());
        m.on_alert(&fall(10.0));
        let mut events = m.tick(&view(10.0, DOCK, PersonState::LyingOnFloor, false)).events;
        assert_eq!(m.phase, Phase::ToFallen, "{events:?}");
        for i in 0..20 {
            events.extend(m.tick(&view(10.2 + i as f32 * 0.05, DOCK, PersonState::SittingOnBedEdge, true)).events);
        }
        assert!(matches!(m.phase, Phase::Returning | Phase::AlignToDock | Phase::Docked), "{:?}", m.phase);
        let said: Vec<&str> = events.iter().filter(|e| e.2.starts_with("Robot going home: no waiting place")).map(|e| e.2.as_str()).collect();
        assert_eq!(said.len(), 1, "{events:?}");
        let downs: Vec<_> = events.iter().filter(|e| e.0 == STOOD_DOWN_EVENT).map(|e| e.2.as_str()).collect();
        assert_eq!(downs, ["Robot stood down: staff took over"], "{events:?}");
    }

    /// An apartment with a second exit (here in the west wall): the
    /// resident has a route to each exit, after the bathroom's, and the
    /// robot keeps clear of every one of them where it waits.
    #[test]
    fn every_exit_has_a_route_the_robot_keeps_clear_of() {
        let map = open_room();
        let mut p = places(0.6);
        p.apartment_exits.push([0.0, 2.0]);
        let routes = resident_routes(&map, &p);
        assert_eq!(routes.len(), 3, "the bathroom door and two exits: {routes:?}");
        for (r, to) in routes.iter().zip([p.bathroom_door.unwrap(), p.apartment_exits[0], p.apartment_exits[1]]) {
            assert_eq!(r[0], p.stand_up);
            assert!(dist(*r.last().unwrap(), to) < 0.5, "the route ends at {to:?}: {r:?}");
        }
        let m = MissionManager::new(Navigator::new(&map, 0.27, PursuitConfig::default()), p.clone());
        assert_eq!(m.routes(), &routes[..]);
        assert!(!m.waiting_places().is_empty());
        for q in m.waiting_places() {
            assert!(clear_of_routes(*q, &p, &routes), "{q:?} is on a route");
        }
        // With the one exit there are the two routes as before.
        assert_eq!(resident_routes(&map, &places(0.6)).len(), 2);
    }

    /// The resident's routes from the stand-up point to the bathroom door and
    /// the exit are planned around the map's walls, and every place the
    /// robot waits at keeps its footprint plus `ROUTE_CLEARANCE_M` off each
    /// route's every segment and off the stand-up point; the provisioned
    /// waiting place comes first when it is clear, and is left out when not.
    #[test]
    fn the_waiting_places_keep_clear_of_where_the_resident_stands_up_and_walks() {
        // A wall across the room with a door gap at x 2.6–3.4: the route south goes through it.
        let mut map = open_room();
        map.fill_box([1.3, 1.6], [2.6, 0.1], 0.0);
        map.fill_box([4.7, 1.6], [2.6, 0.1], 0.0);
        let nav = Navigator::new(&map, 0.27, PursuitConfig::default());
        let m = MissionManager::new(nav, places(0.6));
        let p = places(0.6);
        assert_eq!(m.routes().len(), 2);
        let south = &m.routes()[1];
        assert!(south.iter().any(|q| (2.6..=3.4).contains(&q[0]) && (q[1] - 1.6).abs() < 0.3), "the route to the exit goes through the door: {south:?}");
        let need = separation::SHELL_RADIUS_M + ROUTE_CLEARANCE_M;
        assert!(!m.waiting_places().is_empty());
        for q in m.waiting_places() {
            assert!(dist(*q, p.stand_up) >= need, "{q:?} by the stand-up point");
            for r in m.routes() {
                for s in r.windows(2) {
                    // Sampled along the segment, independent of `seg_dist`.
                    let near = (0..=100).map(|k| k as f32 / 100.0).map(|f| dist(*q, [s[0][0] + f * (s[1][0] - s[0][0]), s[0][1] + f * (s[1][1] - s[0][1])])).fold(f32::INFINITY, f32::min);
                    assert!(near >= need - 0.01, "{q:?} is {near:.2} m from a route");
                }
            }
        }
        assert_eq!(m.waiting_places()[0], p.wait_point, "the provisioned waiting place first");
        // The room camera sees the robot whole only west of x = 3.0: every
        // waiting place lies there, by the goal tolerance more (the grid's
        // 0.04 m cells: a cell counts by its centre).
        let mut west = map.clone();
        for y in 0..west.h {
            for x in 0..west.w {
                let c = west.centre_of((x, y));
                west.set((x, y), c[0] > 3.0);
            }
        }
        let m = MissionManager::new(Navigator::new(&map, 0.27, PursuitConfig::default()), places(0.6)).with_room_view(Some(west));
        let tol = PursuitConfig::default().goal_tolerance_m;
        assert!(!m.waiting_places().is_empty() && m.waiting_places()[0] == p.wait_point);
        assert!(m.waiting_places().iter().all(|q| q[0] + tol <= 3.0 + 0.02 + 1e-4), "a waiting place the camera does not see whole: {:?}", m.waiting_places());
        // A waiting place on the bathroom route is not used.
        let on_route = MissionPlaces { wait_point: [3.0, 3.1], ..p };
        let m = MissionManager::new(Navigator::new(&map, 0.27, PursuitConfig::default()), on_route.clone());
        assert!(m.waiting_places().iter().all(|q| dist(*q, on_route.wait_point) > 0.05), "the waiting place on the route was kept");
    }

    /// On the bed edge the legs point to the stand-up point: the clearance is
    /// a box that way, `SEATED_REACH_M` by `SEATED_BREADTH_M`, not a square;
    /// a goal beside the resident is reachable, one at their feet is not.
    #[test]
    fn the_bed_edge_clearance_runs_from_the_resident_to_where_they_stand_up() {
        let m = manager(&open_room(), 0.6);
        let at = BED_EDGE.0;
        let v = WorldView { resident_pos: at, ..view(1.0, DOCK, PersonState::SittingOnBedEdge, false) };
        let legs = m.seated_legs(&v).expect("seated");
        let u = unit(at, m.places.stand_up);
        let feet = [at[0] + u[0] * (SEATED_REACH_M - 0.05), at[1] + u[1] * (SEATED_REACH_M - 0.05)];
        let side = [at[0] - u[1] * (SEATED_BREADTH_M / 2.0 + 0.05), at[1] + u[0] * (SEATED_BREADTH_M / 2.0 + 0.05)];
        assert!(contains(&legs, feet, 0.0) && !contains(&legs, side, 0.0), "{legs:?}");
        assert!(!contains(&legs, [at[0] - u[0] * 0.3, at[1] - u[1] * 0.3], 0.0), "behind them is the bed: {legs:?}");
        // In a chair the way they face is not known: the square.
        let chair = m.seated_legs(&WorldView { resident_state: Some(PersonState::SittingInChair), ..v }).expect("seated");
        assert!(contains(&chair, side, 0.0) && contains(&chair, [at[0] - u[0] * 0.8, at[1] - u[1] * 0.8], 0.0));
        assert!(m.seated_legs(&WorldView { resident_state: Some(PersonState::Standing), ..v }).is_none());
    }

    /// The fall response's waits (`go_wait`) plan clear of a seated
    /// resident's legs (`seated_legs`), as the planner keeps clear of any
    /// obstacle: every point of the route at least the robot radius the
    /// planner inflates by from the legs' box (less one grid cell, its
    /// rasterisation). On the bed edge the box runs toward the stand-up
    /// point; seated elsewhere it is the square. In both cases the straight
    /// way to the waiting place crosses the box, so a route that ignored the
    /// legs would run through them.
    #[test]
    fn the_fall_response_waits_never_route_through_a_seated_residents_legs() {
        // Distance from `q` to the box `o` (0 inside it), m.
        let to_box = |o: &Obstacle, q: [f32; 2]| {
            let (s, c) = o.yaw.sin_cos();
            let (dx, dy) = (q[0] - o.centre[0], q[1] - o.centre[1]);
            let (a, b) = ((c * dx + s * dy).abs() - o.size[0] / 2.0, (-s * dx + c * dy).abs() - o.size[1] / 2.0);
            a.max(0.0).hypot(b.max(0.0))
        };
        let p = places(0.6);
        for (state, resident, robot) in [
            (PersonState::SittingOnBedEdge, [2.0, 0.3], Pose2 { x: 3.0, y: 0.8, yaw: std::f32::consts::PI }),
            (PersonState::SittingInChair, [2.3, 1.6], Pose2 { x: 3.6, y: 0.8, yaw: std::f32::consts::PI }),
        ] {
            let mut m = manager(&open_room(), 0.6);
            assert_eq!(m.waiting_places().first(), Some(&p.wait_point), "the provisioned waiting place first");
            let v = WorldView { resident_pos: resident, ..view(1.0, robot, state, true) };
            let legs = m.seated_legs(&v).expect("seated");
            let keep = m.nav.robot_radius() - m.nav.map().res;
            let along = |a: [f32; 2], b: [f32; 2]| (0..=200).map(move |k| k as f32 / 200.0).map(move |f| [a[0] + f * (b[0] - a[0]), a[1] + f * (b[1] - a[1])]);
            assert!(along([robot.x, robot.y], p.wait_point).any(|q| contains(&legs, q, 0.0)), "{state:?}: the straight way does not cross the legs {legs:?}");
            assert_eq!(m.go_wait(&v), Some(p.wait_point), "{state:?}: no route to the waiting place");
            let path = m.nav.path(robot);
            assert!(path.len() >= 2, "{state:?}: {path:?}");
            for s in path.windows(2) {
                if let Some(q) = along(s[0], s[1]).find(|q| to_box(&legs, *q) < keep) {
                    panic!("{state:?}: the route passes ({:.2}, {:.2}), {:.2} m from the legs {legs:?}, under {keep:.2} m: {path:?}", q[0], q[1], to_box(&legs, q));
                }
            }
        }
    }

    /// A person lying beside a wall: the room node reported them 0.35 m from
    /// it (the e893b08 night, apt-1). The wall is the site map's, not the
    /// person: the verdict is "on the floor", not "upright".
    #[test]
    fn a_wall_beside_the_fall_is_not_the_person() {
        let mut map = open_room();
        // A wall along x = 4.45 m (3 cm thick), right beside the resident at x = 4.0.
        map.fill_box([4.45, 2.0], [0.03, 4.0], 0.0);
        let mut m = manager(&map, 0.6);
        m.on_alert(&fall(10.0));
        m.tick(&view(10.0, DOCK, PersonState::LyingOnFloor, false));
        let mount = DepthMount::default();
        let pose = Pose2 { x: RESIDENT[0] - 1.8, y: RESIDENT[1], yaw: 0.0 };
        let mut verdict = None;
        for i in 0..40 {
            let t = 10.2 + i as f32 * 0.2;
            // Base frame (yaw 0): the person 1.8 m ahead, the wall 2.25 m ahead, 2.4 m tall.
            let img = crate::depth::tests::image_from(
                &mount,
                &[([1.5, -0.3, 0.0], [2.1, 0.3, 0.25]), ([2.235, -2.0, 0.0], [2.265, 2.0, 2.4])],
            );
            m.observe_depth(t, &img);
            if let Some(c) = m.tick(&view(t, pose, PersonState::LyingOnFloor, false)).depth_check {
                verdict = Some(c);
                break;
            }
        }
        let c = verdict.expect("a verdict");
        assert_eq!(c.on_floor, Some(true), "{c:?}");
    }

    /// The fourth robotsens-17 night (apt-1): a carer was already with the
    /// resident when they fell, and knelt beside them. Her body joined the
    /// person's points, and the verdict read "upright". With the staff app
    /// saying a carer is there, the same frames give no upright verdict: the
    /// check is not decisive.
    #[test]
    fn a_kneeling_carer_beside_the_lying_resident_is_not_read_as_upright() {
        let check = |staff: bool| {
            let mut m = manager(&open_room(), 0.6);
            m.on_alert(&fall(10.0));
            m.tick(&view(10.0, DOCK, PersonState::LyingOnFloor, staff));
            let mount = DepthMount::default();
            let pose = Pose2 { x: RESIDENT[0] - 1.8, y: RESIDENT[1], yaw: 0.0 };
            for i in 0..40 {
                let t = 10.2 + i as f32 * 0.2;
                // Base frame (yaw 0): the resident lying 1.8 m ahead, 0.25 m high,
                // and the carer kneeling against their far side, 1.1 m high.
                let img = crate::depth::tests::image_from(
                    &mount,
                    &[([1.5, -0.3, 0.0], [2.1, 0.3, 0.25]), ([2.1, -0.2, 0.0], [2.45, 0.2, 1.1])],
                );
                m.observe_depth(t, &img);
                if let Some(c) = m.tick(&view(t, pose, PersonState::LyingOnFloor, staff)).depth_check {
                    return c;
                }
            }
            panic!("no depth check (staff present: {staff})");
        };
        // The hazard: without the staff app's word, the carer reads as the person standing.
        let alone = check(false);
        assert_eq!(alone.on_floor, Some(false), "{alone:?}");
        let with_staff = check(true);
        assert_ne!(with_staff.on_floor, Some(false), "{with_staff:?}");
        assert!(with_staff.staff_present && !with_staff.decisive(), "{with_staff:?}");
    }

    /// The fca9c53 night (apt-3): the robot was 0.47 m from where the room
    /// node reported the fall, nearer than the tilted D435 sees the floor. It
    /// drives out to look, turns back, and gives the verdict (a person lying
    /// there, 0.25 m high).
    #[test]
    fn a_robot_already_near_the_fall_backs_off_and_judges() {
        let mut m = manager(&open_room(), 0.6);
        m.on_alert(&fall(10.0));
        let mount = DepthMount::default();
        let (dt, mut pose) = (0.05f32, Pose2 { x: RESIDENT[0] - 0.47, y: RESIDENT[1], yaw: 0.0 });
        let mut verdict = None;
        let mut backed_off = false;
        for i in 0..1200 {
            let t = 10.0 + i as f32 * dt;
            if i % 4 == 0 {
                // A person lying at the reported position, in the base frame.
                let (s, c) = pose.yaw.sin_cos();
                let (dx, dy) = (RESIDENT[0] - pose.x, RESIDENT[1] - pose.y);
                let p = [c * dx + s * dy, -s * dx + c * dy];
                let img = crate::depth::tests::image_from(&mount, &[([p[0] - 0.3, p[1] - 0.3, 0.0], [p[0] + 0.3, p[1] + 0.3, 0.25])]);
                m.observe_depth(t, &img);
            }
            let out = m.tick(&view(t, pose, PersonState::LyingOnFloor, false));
            backed_off |= dist([pose.x, pose.y], RESIDENT) > 1.5;
            if let Some(c) = out.depth_check {
                verdict = Some(c);
                break;
            }
            pose = advance(pose, out.cmd, dt);
        }
        let c = verdict.expect("a depth verdict");
        assert!(backed_off, "the robot drove out to look");
        assert_eq!(c.on_floor, Some(true), "{c:?}");
        assert!((c.top_m - 0.25).abs() < 0.05 && c.range_m > 1.0, "{c:?}");
    }

    /// A fall response on the robot's own commands from the dock, its C1
    /// scanning `boxes` every 0.1 s (the person lying below its plane): the
    /// robot's events with their times, the fall leg the mission reported at
    /// dispatch, and its phase at the end.
    fn fall_response(map: &Grid, boxes: &[([f32; 2], [f32; 2], f32)], limit_s: f32) -> (Vec<(f32, EventKind, String)>, Option<LegStart>, Phase) {
        let r = fall_response_beside(map, boxes, view(0.0, DOCK, PersonState::LyingOnFloor, false).walker_pos, limit_s);
        (r.events, r.leg, r.phase)
    }

    /// What `fall_response_beside` saw: the events with their times, the fall
    /// leg reported at dispatch, the phase at the end, and the robot's pose
    /// when it said it was with the resident.
    struct FallRun {
        events: Vec<(f32, EventKind, String)>,
        leg: Option<LegStart>,
        phase: Phase,
        arrived_at: Option<Pose2>,
        moved_m: f32,
    }

    /// `fall_response` with the room node putting the walking aid at `walker`.
    fn fall_response_beside(map: &Grid, boxes: &[([f32; 2], [f32; 2], f32)], walker: [f32; 2], limit_s: f32) -> FallRun {
        fall_response_seen(map, boxes, walker, None, limit_s)
    }

    /// `fall_response_beside` with the room node reporting the resident's head at `head`.
    fn fall_response_seen(map: &Grid, boxes: &[([f32; 2], [f32; 2], f32)], walker: [f32; 2], head: Option<[f32; 2]>, limit_s: f32) -> FallRun {
        let mut m = manager(map, 0.6);
        m.on_alert(&fall(10.0));
        let mount = crate::lidar::mount_xy();
        let (dt, mut pose) = (0.05f32, DOCK);
        let mut run = FallRun { events: Vec::new(), leg: None, phase: Phase::Docked, arrived_at: None, moved_m: 0.0 };
        for i in 0..((limit_s / dt) as usize) {
            let t = 10.0 + i as f32 * dt;
            if i % 2 == 0 {
                let (s, c) = pose.yaw.sin_cos();
                let scanner = [pose.x + c * mount[0] - s * mount[1], pose.y + s * mount[0] + c * mount[1]];
                m.observe_scan(crate::lidar::testing::scan(scanner, pose.yaw, 0.72, boxes, &[], 10.0), 0.72);
            }
            let out = m.tick(&WorldView { walker_pos: walker, resident_head_pos: head, ..view(t, pose, PersonState::LyingOnFloor, false) });
            run.leg = run.leg.or(out.leg_started);
            let arrived = out.events.iter().any(|e| e.0 == EventKind::RobotArrived);
            let done = arrived || out.events.iter().any(|e| e.0 == STOOD_DOWN_EVENT);
            run.events.extend(out.events.into_iter().map(|e| (t, e.0, e.2)));
            if arrived {
                run.arrived_at = Some(pose);
            }
            if done {
                break;
            }
            let before = [pose.x, pose.y];
            pose = advance(pose, out.cmd, dt);
            run.moved_m += dist(before, [pose.x, pose.y]);
        }
        run.phase = m.phase;
        run
    }

    /// The bearing of `p` from the reported resident, degrees.
    fn bearing_deg(p: [f32; 2]) -> f32 {
        (p[1] - RESIDENT[1]).atan2(p[0] - RESIDENT[0]).to_degrees()
    }

    /// The point on the 0.6 m standoff circle at `deg` from the resident.
    fn on_circle(deg: f32) -> [f32; 2] {
        let b = deg.to_radians();
        [RESIDENT[0] + 0.6 * b.cos(), RESIDENT[1] + 0.6 * b.sin()]
    }

    /// Whether the mission's rule takes `q`: the robot can stand there on
    /// `map` with the walker at `walker` grown by `margin`, and its head
    /// radar has a clear line from there to the resident.
    fn usable(map: &Grid, walker: [f32; 2], margin: f32, q: [f32; 2]) -> bool {
        let m = manager(map, 0.6);
        let v = WorldView { walker_pos: walker, ..view(0.0, DOCK, PersonState::LyingOnFloor, false) };
        let mut nav = Navigator::new(map, 0.27, PursuitConfig::default());
        nav.set_obstacles(vec![m.aid_obstacle(&v, margin)]);
        nav.free_at(q) && radar_view_clear(map, &m.aid_obstacle(&v, 0.0), q, RESIDENT)
    }

    /// A fall response's stop: on the 0.6 m circle within the planner's goal
    /// tolerance, in the head radar's range and beam, at a bearing `off`
    /// degrees from the robot's own (west, the dock: 180°) such that the
    /// circle's point there is usable and every bearing nearer is not.
    /// Returns `off`.
    fn assert_nearest_usable(run: &FallRun, map: &Grid, walker: [f32; 2], margin: f32) -> f32 {
        let p = run.arrived_at.unwrap_or_else(|| panic!("never arrived: {:?}", run.events));
        let d = dist([p.x, p.y], RESIDENT);
        assert!((d - 0.6).abs() <= 0.07, "stopped {d:.3} m from the resident, standoff 0.6 m, at {p:?}");
        assert!(head_radar_measures_from(d, BodyTargets::responding().neck_m), "the head radar cannot measure from {d:.3} m");
        let chosen = bearing_deg([p.x, p.y]);
        let off = (chosen.abs() - 180.0).abs();
        let k = (off / STANDOFF_BEARING_STEP_DEG).round() as i32;
        let side = if chosen >= 0.0 { -1.0 } else { 1.0 };
        assert!(usable(map, walker, margin, on_circle(180.0 + side * k as f32 * STANDOFF_BEARING_STEP_DEG)), "stopped at {chosen:.0}°, a bearing the rule does not take");
        for j in 0..k {
            for s in [1.0f32, -1.0] {
                let b = 180.0 + s * j as f32 * STANDOFF_BEARING_STEP_DEG;
                assert!(!usable(map, walker, margin, on_circle(b)), "bearing {b:.0}° was usable, nearer than {chosen:.0}°");
            }
        }
        assert!(run.events.iter().all(|e| !e.2.starts_with("Robot cannot reach")), "{:?}", run.events);
        off
    }

    /// The 1bb1546 night (apt-1): the walker the room node reports 0.75 m
    /// from the fallen resident, on the robot's side. The point the robot came
    /// from lay inside the walker grown by the route margin, and the planner
    /// moved it 0.25 m to the side (the robot measured breathing from the
    /// south-east instead of the south). Now the robot stops on the standoff
    /// circle, clear of the grown walker, at the nearest bearing from which
    /// its head radar sees the resident past the walker.
    #[test]
    fn a_fall_beside_the_walker_is_measured_from_the_standoff_circle() {
        let walker = [RESIDENT[0] - 0.75, RESIDENT[1] + 0.05];
        let run = fall_response_beside(&open_room(), &[], walker, 120.0);
        let off = assert_nearest_usable(&run, &open_room(), walker, STATED_BOUND_M);
        assert!(off >= 20.0, "the robot's own bearing is behind the walker, yet it stopped {off:.0}° from it");
        let p = run.arrived_at.expect("arrived");
        let m = manager(&open_room(), 0.6);
        let grown = m.aid_obstacle(&WorldView { walker_pos: walker, ..view(0.0, DOCK, PersonState::LyingOnFloor, false) }, STATED_BOUND_M);
        assert!(!contains(&grown, [p.x, p.y], 0.0), "stopped inside the walker grown by its margin, at {p:?}");
    }

    /// Furniture of the site map on the robot's side of the fallen resident:
    /// the nearest bearings are blocked, and the robot stops at the first one
    /// in order (alternately either way from its own) the rule takes.
    #[test]
    fn the_next_clear_bearing_is_used_when_the_nearest_is_blocked() {
        let mut map = open_room();
        // A chest of drawers 0.9 m wide where the robot would stand coming from the west.
        map.fill_box([RESIDENT[0] - 0.75, RESIDENT[1]], [0.4, 0.9], 0.0);
        let walker = [5.3, 3.4];
        let run = fall_response_beside(&map, &[], walker, 120.0);
        let off = assert_nearest_usable(&run, &map, walker, STATED_BOUND_M);
        assert!(off > 5.0, "the nearest bearing is blocked, yet the robot stopped {off:.0}° from it");
    }

    /// Points the head radar would see at a radial share under the limit come
    /// first, in the order given (nearest bearing first); the rest follow by
    /// share, the lowest first; equal shares keep their order.
    #[test]
    fn standoffs_the_head_radar_can_follow_come_first_then_the_lowest_share() {
        let pts = [[0.0f32, 0.0], [1.0, 0.0], [2.0, 0.0], [3.0, 0.0], [4.0, 0.0], [5.0, 0.0]];
        let shares = [0.70f32, 0.30, 0.50, 0.20, 0.50, 0.45];
        let share = |p: [f32; 2]| shares[p[0] as usize];
        let order: Vec<f32> = measurable_first(&pts, share, 0.40).iter().map(|p| p[0]).collect();
        assert_eq!(order, vec![1.0, 3.0, 5.0, 2.0, 4.0, 0.0]);
    }

    /// The limit is the radar's own: λ/4 per frame at its configured frame
    /// rate, with the margin, over the awake breathing peak. At 20 Hz it is
    /// 0.40 of the chest's motion; at 40 Hz twice that.
    #[test]
    fn the_radial_share_limit_follows_the_head_radar_frame_rate() {
        let cfg = vigil_core::radar::head_radar_config();
        let at20 = max_radial_share(&cfg);
        assert!((cfg.frame_rate_hz - 20.0).abs() < 1e-9, "{}", cfg.frame_rate_hz);
        assert!((at20 - 0.397).abs() < 0.005, "{at20}");
        let faster = vigil_core::radar::RadarConfig { frame_rate_hz: 40.0, ..cfg };
        assert!((max_radial_share(&faster) - 2.0 * at20).abs() < 1e-5);
    }

    /// From the 0.6 m standoff the head radar looks down at the chest of a
    /// person lying on their back steeply: more of the breath's motion along
    /// its line than its 20 Hz frames follow, at every bearing (without the
    /// room node's body axis, which way the person lies is not known). The
    /// robot goes, and says so once, after setting off, with the share and
    /// the limit.
    #[test]
    fn a_standoff_above_the_head_radar_share_limit_is_said_once() {
        let run = fall_response_beside(&open_room(), &[], [5.3, 3.4], 120.0);
        assert!(run.arrived_at.is_some(), "{:?}", run.events);
        let said: Vec<_> = run.events.iter().filter(|e| e.2.starts_with("Robot checks breathing where its head radar may not follow")).collect();
        assert_eq!(said.len(), 1, "{:?}", run.events);
        let start = run.events.iter().position(|e| e.2 == FALL_ERRAND_START).expect("set off");
        let at = run.events.iter().position(|e| e.2 == said[0].2).expect("said");
        assert!(at > start, "said before setting off: {:?}", run.events);
        let p = run.arrived_at.expect("arrived");
        let s = chest_radial_share([p.x, p.y], RESIDENT, BodyTargets::responding().neck_m);
        let max = max_radial_share(&vigil_core::radar::head_radar_config());
        assert!(s > max, "share {s:.2}, limit {max:.2}");
        assert!(said[0].2.contains(&format!("{max:.2}")) && said[0].2.contains("20 Hz") && said[0].2.contains("asleep"), "{}", said[0].2);
    }

    /// The share limit's distance: there the share is the limit, nearer it is
    /// more, farther less; at 20 Hz it is 1.0 m from the chest, which no point
    /// of the 0.6 m circle around the hips reaches (the farthest, at the feet,
    /// is 0.95 m from a chest 0.35 m towards the head).
    #[test]
    fn the_head_radar_follows_awake_breathing_from_the_limit_distance_on() {
        let neck = BodyTargets::responding().neck_m;
        let max = max_radial_share(&vigil_core::radar::head_radar_config());
        let d = chest_distance_for_share(max, neck);
        assert!((d - 1.0).abs() < 0.01, "{d}");
        let at = |d: f32| chest_radial_share([d, 0.0], [0.0, 0.0], neck);
        assert!((at(d) - max).abs() < 1e-4 && at(d - 0.01) > max && at(d + 0.01) < max, "{} {} {}", at(d - 0.01), at(d), at(d + 0.01));
        assert_eq!(chest_distance_for_share(1.0, neck), 0.0);
        assert!(0.6 + CHEST_FROM_PELVIS_M < d);
    }

    /// The body axis is the reported head's direction from the reported
    /// position, from `MIN_BODY_AXIS_M` on; the chest lies `CHEST_FROM_PELVIS_M`
    /// along it, and at the reported position without one.
    #[test]
    fn the_body_axis_is_taken_from_a_head_far_enough_from_the_hips() {
        assert_eq!(body_axis(RESIDENT, None), None);
        assert_eq!(body_axis(RESIDENT, Some([RESIDENT[0] + 0.29, RESIDENT[1]])), None);
        let u = body_axis(RESIDENT, Some([RESIDENT[0], RESIDENT[1] - 0.7])).expect("an axis");
        assert!(u[0].abs() < 1e-6 && (u[1] + 1.0).abs() < 1e-6, "{u:?}");
        let c = lying_chest(RESIDENT, Some(u));
        assert!((c[0] - 4.0).abs() < 1e-6 && (c[1] - 1.65).abs() < 1e-6, "{c:?}");
        assert_eq!(lying_chest(RESIDENT, None), RESIDENT);
    }

    /// With a body axis the standoff points are the 0.6 m circle's: those off
    /// the body's line first, then those over it, each the lowest share at
    /// the chest (0.35 m along the axis) first; none is under the 20 Hz
    /// limit. Without an axis: the same circle, every point at the reported
    /// position's share.
    #[test]
    fn with_a_body_axis_the_circles_points_off_the_body_come_first_by_share() {
        let neck = BodyTargets::responding().neck_m;
        let max = max_radial_share(&vigil_core::radar::head_radar_config());
        let u = [0.6f32, 0.8];
        let chest = lying_chest(RESIDENT, Some(u));
        let pts = standoff_candidates(RESIDENT, 1.0, Some(u), 0.6, neck, max);
        assert!(pts.len() <= 36 && pts.iter().all(|&p| (dist(p, RESIDENT) - 0.6).abs() < 1e-4 && chest_radial_share(p, chest, neck) > max), "{pts:?}");
        let off = pts.iter().take_while(|&&p| clear_of_the_body(p, RESIDENT, u)).count();
        assert!(off >= 10 && off < pts.len(), "{off} of {}", pts.len());
        assert!(pts[off..].iter().all(|&p| !clear_of_the_body(p, RESIDENT, u)), "a point off the body after one over it");
        for group in [&pts[..off], &pts[off..]] {
            let shares: Vec<f32> = group.iter().map(|&p| chest_radial_share(p, chest, neck)).collect();
            assert!(shares.windows(2).all(|w| w[1] >= w[0] - 1e-3), "{shares:?}");
        }
        // The first is on the feet's side, about 0.87 m from the chest: short of the limit's 1.0 m.
        let first = dist(pts[0], chest);
        assert!(first > 0.8 && first < chest_distance_for_share(max, neck) && dist(pts[0], chest) > dist(pts[0], RESIDENT), "{:?} {first}", pts[0]);
        let none = standoff_candidates(RESIDENT, 1.0, None, 0.6, neck, max);
        assert_eq!(none.len(), 36);
        assert!(none.iter().all(|&p| (dist(p, RESIDENT) - 0.6).abs() < 1e-4 && (chest_radial_share(p, RESIDENT, neck) - 0.61).abs() < 0.005));
    }

    /// Without a body axis the standoff points are exactly the ones the
    /// mission planned before the axis (70dce620's `plan_fall_standoff`, its
    /// rule restated here): the circle of the standoff at the bearings
    /// nearest the robot's own, those under the share limit first by
    /// `measurable_first`, the chest at the reported position; none when the
    /// head radar cannot measure from the standoff. Point for point, bit for
    /// bit, at several bearings, standoffs, places and limits.
    #[test]
    fn without_a_body_axis_the_standoff_points_are_the_circle_as_before() {
        let neck = BodyTargets::responding().neck_m;
        let before = |at: [f32; 2], own: f32, r: f32, max_share: f32| -> Vec<[f32; 2]> {
            if !head_radar_measures_from(r, neck) {
                return Vec::new();
            }
            let half_turn = (180.0 / STANDOFF_BEARING_STEP_DEG).round() as i32;
            let nearest: Vec<[f32; 2]> = (0..=half_turn)
                .flat_map(|k| if k == 0 || k == half_turn { vec![k] } else { vec![k, -k] })
                .map(|k| {
                    let b = own + (k as f32 * STANDOFF_BEARING_STEP_DEG).to_radians();
                    [at[0] + r * b.cos(), at[1] + r * b.sin()]
                })
                .collect();
            measurable_first(&nearest, |p| chest_radial_share(p, at, neck), max_share)
        };
        let max = max_radial_share(&vigil_core::radar::head_radar_config());
        assert!(before(RESIDENT, 0.0, 3.0, max).is_empty(), "a standoff the head radar cannot measure from has no point");
        for at in [RESIDENT, [1.3, 4.7]] {
            for own in [0.0, 1.0, -2.5, std::f32::consts::PI] {
                for r in [0.6, 1.2, 3.0] {
                    for m in [max, 0.7, 1.0] {
                        assert_eq!(standoff_candidates(at, own, None, r, neck, m), before(at, own, r, m), "at {at:?} own {own} r {r} limit {m}");
                    }
                }
            }
        }
    }

    /// With the room node's body axis (the head 0.7 m east of the reported
    /// hips, the robot coming from the west, their feet's side) the robot
    /// stands on the 0.6 m circle off the body's line, where the chest's
    /// share is the lowest of those points: under the 0.61 it plans for
    /// without the axis, still over the 20 Hz limit, which it says once with
    /// the share it planned for.
    #[test]
    fn with_the_body_axis_the_robot_stands_off_the_body_at_the_circles_lowest_share() {
        let head = [RESIDENT[0] + 0.7, RESIDENT[1]];
        let run = fall_response_seen(&open_room(), &[], [5.3, 3.4], Some(head), 120.0);
        let p = run.arrived_at.unwrap_or_else(|| panic!("never arrived: {:?}", run.events));
        let (neck, axis) = (BodyTargets::responding().neck_m, body_axis(RESIDENT, Some(head)).expect("an axis"));
        let chest = lying_chest(RESIDENT, Some(axis));
        let max = max_radial_share(&vigil_core::radar::head_radar_config());
        // Where it stops is within the planner's goal tolerance of the point.
        let tol = 0.07;
        assert!((dist([p.x, p.y], RESIDENT) - 0.6).abs() < tol, "stopped at {p:?}, off the circle");
        let off_line = ((p.x - RESIDENT[0]) * axis[1] - (p.y - RESIDENT[1]) * axis[0]).abs();
        assert!(off_line >= separation::SHELL_RADIUS_M + RADAR_VIEW_BODY_M - tol, "stopped at {p:?}, {off_line:.2} m off the body's line");
        assert!(head_radar_measures_from(dist([p.x, p.y], chest), neck), "stopped at {p:?}");
        let said: Vec<_> = run.events.iter().filter(|e| e.2.starts_with(RADAR_SHARE_NOTE)).collect();
        assert_eq!(said.len(), 1, "{:?}", run.events);
        let planned: f32 = said[0].2.split(": ").nth(1).and_then(|s| s.split(' ').next()).and_then(|s| s.parse().ok()).expect("the planned share in the note");
        let lowest = standoff_candidates(RESIDENT, 0.0, Some(axis), 0.6, neck, max).iter().filter(|&&q| clear_of_the_body(q, RESIDENT, axis)).map(|&q| chest_radial_share(q, chest, neck)).fold(f32::INFINITY, f32::min);
        let without = chest_radial_share([RESIDENT[0] - 0.6, RESIDENT[1]], RESIDENT, neck);
        assert!(planned > max && planned < without - 0.1 && (planned - lowest).abs() < 0.03, "planned {planned}, lowest off the body {lowest}, without the axis {without}");
        assert_eq!(run.events.iter().filter(|e| e.2 == FALL_ERRAND_START).count(), 1, "{:?}", run.events);
        assert!(!run.events.iter().any(|e| e.2.starts_with("Robot cannot reach")), "{:?}", run.events);
    }

    /// The resident lies along a corridor too narrow to stand beside them
    /// (walls 0.5 m either side of their body's line): no point of the circle
    /// off the body is free. The robot takes its lowest share over the body,
    /// at their feet, and says it once: the chest's share from there, under
    /// the 0.61 of the reported position.
    #[test]
    fn with_the_body_axis_and_no_point_the_head_radar_follows_the_lowest_share_is_said() {
        let mut map = open_room();
        map.fill_box([3.0, 0.75], [6.0, 1.5], 0.0);
        map.fill_box([3.0, 3.25], [6.0, 1.5], 0.0);
        let head = [RESIDENT[0] + 0.7, RESIDENT[1]];
        let run = fall_response_seen(&map, &[], [5.3, 3.4], Some(head), 120.0);
        let p = run.arrived_at.unwrap_or_else(|| panic!("never arrived: {:?}", run.events));
        assert!((p.x - (RESIDENT[0] - 0.6)).abs() < 0.07 && (p.y - RESIDENT[1]).abs() < 0.07, "stopped at {p:?}, not at the feet");
        let said: Vec<_> = run.events.iter().filter(|e| e.2.starts_with("Robot checks breathing where its head radar may not follow")).collect();
        assert_eq!(said.len(), 1, "{:?}", run.events);
        let neck = BodyTargets::responding().neck_m;
        let planned = chest_radial_share([RESIDENT[0] - 0.6, RESIDENT[1]], lying_chest(RESIDENT, body_axis(RESIDENT, Some(head))), neck);
        assert!(planned < chest_radial_share([RESIDENT[0] - 0.6, RESIDENT[1]], RESIDENT, neck), "{planned}");
        assert!(said[0].2.contains(&format!("{planned:.2} of the chest's motion")), "{}", said[0].2);
    }

    /// Furniture all round the fallen resident at the standoff distance: no
    /// bearing has a place to stand. The robot says so, once, does not set
    /// off, and does not drive to a place the planner would pick instead.
    #[test]
    fn with_no_clear_bearing_the_robot_says_so_and_stays() {
        let mut map = open_room();
        for k in 0..24 {
            let b = (k as f32 * 15.0).to_radians();
            map.fill_box([RESIDENT[0] + 0.6 * b.cos(), RESIDENT[1] + 0.6 * b.sin()], [0.2, 0.2], b);
        }
        let run = fall_response_beside(&map, &[], [5.3, 3.4], 20.0);
        let said: Vec<_> = run.events.iter().filter(|e| e.2.starts_with("Robot cannot reach the resident")).collect();
        assert_eq!(said.len(), 1, "{:?}", run.events);
        assert_eq!(said[0].1, DISPATCHED_EVENT);
        assert!(!run.events.iter().any(|e| e.2 == FALL_ERRAND_START || e.1 == EventKind::RobotArrived), "{:?}", run.events);
        assert!(run.moved_m < 0.01, "the robot drove {:.2} m", run.moved_m);
        assert_eq!(run.phase, Phase::Docked);
    }

    /// In an open room the robot is with the fallen resident well within the
    /// fall leg's bound (`fall_leg_bound_s` of the path planned at dispatch).
    #[test]
    fn a_fall_response_arrives_within_its_bound() {
        let (events, leg, _) = fall_response(&open_room(), &[], 120.0);
        let leg = leg.expect("the fall leg reported at dispatch");
        assert_eq!(leg.leg, ErrandLeg::Fall);
        let arrived = events.iter().find(|e| e.1 == EventKind::RobotArrived).unwrap_or_else(|| panic!("never arrived: {events:?}"));
        assert!(arrived.0 - 10.0 <= leg.bound_s(), "arrived {:.1} s after dispatch, bound {:.1} s", arrived.0 - 10.0, leg.bound_s());
        assert!(!events.iter().any(|e| e.1 == STOOD_DOWN_EVENT), "{events:?}");
    }

    /// The way to the resident is shut by something the site map does not
    /// have (a closed door): held by the separation rule more than 1.5 m short
    /// of them, the robot never arrives. At the fall leg's bound it stands
    /// down and says why, once, and waits clear of the staff's route.
    #[test]
    fn a_fall_the_robot_cannot_reach_in_time_stands_down() {
        let door = [([2.0f32, 2.0f32], [0.05f32, 4.0f32], 0.0f32)];
        let (events, leg, phase) = fall_response(&open_room(), &door, 300.0);
        let bound = leg.expect("the fall leg reported at dispatch").bound_s();
        let downs: Vec<_> = events.iter().filter(|e| e.1 == STOOD_DOWN_EVENT).collect();
        assert_eq!(downs.len(), 1, "{events:?}");
        assert_eq!(downs[0].2, "Robot stood down: the resident could not be reached in time");
        assert!(downs[0].0 - 10.0 <= bound + 0.1, "stood down {:.1} s after dispatch, bound {bound:.1} s", downs[0].0 - 10.0);
        assert!(!events.iter().any(|e| e.1 == EventKind::RobotArrived), "{events:?}");
        assert!(matches!(phase, Phase::Waiting | Phase::Returning), "{phase:?}");
    }

    /// Nothing hides the walking aid from the speed and separation rule
    /// (until the 2026-11-15 descope the mission left its returns out while
    /// it docked to the aid and pushed it). A robot setting off for a fall
    /// with a leg of the aid straight ahead is held to the limit that leg's
    /// returns set, whether the room node puts the aid there or elsewhere,
    /// and at the standstill distance it asks for no speed at all.
    #[test]
    fn a_walking_aid_ahead_holds_a_fall_response_to_its_returns() {
        let r = vigil_hw::walkers::WALKER.tube_r_m as f32;
        let mount = crate::lidar::mount_xy();
        // A leg tube straight ahead of the robot at the dock (heading east),
        // its surface `d` from the robot's centre.
        let scan_with_leg = |d: Option<f32>| {
            let legs: Vec<([f32; 2], f32)> = d.map(|d| ([DOCK.x + d + r, DOCK.y], r)).into_iter().collect();
            crate::lidar::testing::scan([DOCK.x + mount[0], DOCK.y + mount[1]], DOCK.yaw, 0.72, &[], &legs, 0.0)
        };
        // Its command one tick after the dispatch, the leg `d` ahead, the
        // room node's estimate of the aid at `estimate`.
        let command = |d: Option<f32>, estimate: [f32; 2]| {
            let mut m = manager(&open_room(), 0.6);
            m.on_alert(&fall(10.0));
            let out = m.tick(&view(10.0, DOCK, PersonState::LyingOnFloor, false));
            assert_eq!(dispatches(&out.events), 1, "{:?}", out.events);
            m.observe_scan(scan_with_leg(d), 0.72);
            m.tick(&WorldView { walker_pos: estimate, ..view(10.05, DOCK, PersonState::LyingOnFloor, false) }).cmd.v
        };
        let elsewhere = view(0.0, DOCK, PersonState::LyingOnFloor, false).walker_pos;
        let stop = separation::SHELL_RADIUS_M + separation::MARGIN_M;
        let free = command(None, elsewhere);
        assert!(free > separation::contact_safe_speed_m_s(), "the robot set off at {free} m/s");
        for d in [0.35f32, stop] {
            let c = separation::forward_clearance(&scan_with_leg(Some(d)), 0.72, separation::FORWARD_HALF_ANGLE_DEG, mount);
            assert!((c - d).abs() < 0.01, "clearance {c} for a leg {d} m ahead");
            let limit = separation::speed_limit(c);
            assert!(limit < free, "{d} m: the limit {limit} does not bind");
            for estimate in [elsewhere, [DOCK.x + d + 0.3, DOCK.y]] {
                let v = command(Some(d), estimate);
                assert!(v <= limit + 1e-6, "leg {d} m ahead, aid estimated at {estimate:?}: {v} m/s, limit {limit}");
            }
        }
        assert_eq!(command(Some(stop), [DOCK.x + stop + 0.3, DOCK.y]), 0.0);
    }

    // ---- keep-out zones, the overlap guard, the dock hold (ledger N-32) ----

    /// A manager on `map` whose navigator has the keep-out zones `keep_out`.
    fn manager_with_keep_out(map: &Grid, keep_out: Vec<Vec<[f32; 2]>>) -> MissionManager {
        let mut nav = Navigator::new(map, 0.27, PursuitConfig::default());
        nav.set_keep_out(keep_out);
        MissionManager::new(nav, places(0.6))
    }

    /// A fall response driven by the mission's own commands (no scans, no
    /// depth) until it says it is with the resident or `limit_s` passes: its
    /// events and the poses it drove through.
    fn drive_fall(m: &mut MissionManager, limit_s: f32) -> (Vec<(EventKind, Severity, String)>, Vec<Pose2>) {
        m.on_alert(&fall(10.0));
        let (dt, mut pose) = (0.05f32, DOCK);
        let (mut events, mut poses) = (Vec::new(), vec![pose]);
        for i in 0..((limit_s / dt) as usize) {
            let out = m.tick(&view(10.0 + i as f32 * dt, pose, PersonState::LyingOnFloor, false));
            let arrived = out.events.iter().any(|e| e.0 == EventKind::RobotArrived);
            events.extend(out.events);
            if arrived {
                break;
            }
            pose = advance(pose, out.cmd, dt);
            poses.push(pose);
        }
        (events, poses)
    }

    fn said(events: &[(EventKind, Severity, String)], kind: EventKind, msg: &str) -> usize {
        events.iter().filter(|e| e.0 == kind && e.2 == msg).count()
    }

    /// T3: the direct route from the dock to the resident crosses a keep-out
    /// zone; the robot goes around it and reaches the resident, its
    /// footprint never over the zone.
    #[test]
    fn a_fall_response_whose_direct_route_crosses_a_keep_out_goes_around_it() {
        let strip = vec![[2.2, 0.0], [2.5, 0.0], [2.5, 3.0], [2.2, 3.0]];
        let mut m = manager_with_keep_out(&open_room(), vec![strip.clone()]);
        let (events, poses) = drive_fall(&mut m, 60.0);
        assert!(events.iter().any(|e| e.0 == EventKind::RobotArrived), "{events:?}");
        assert_eq!(said(&events, STOOD_DOWN_EVENT, KEEP_OUT_STOP), 0, "the guard never fired");
        let nearest = poses.iter().map(|p| vigil_nav::geom::polygon_distance(&strip, [p.x, p.y])).fold(f32::INFINITY, f32::min);
        assert!(nearest > 0.27, "the robot's centre came within {nearest} m of the keep-out");
        assert!(poses.iter().any(|p| p.y > 3.0), "it went around the strip's north end");
    }

    /// T3: every route to the resident crosses a keep-out zone: the robot
    /// says so once and stays on its dock.
    #[test]
    fn a_fall_response_cut_off_by_keep_outs_stays_docked_and_says_why() {
        let wall = vec![[2.2, 0.0], [2.5, 0.0], [2.5, 4.0], [2.2, 4.0]];
        let mut m = manager_with_keep_out(&open_room(), vec![wall]);
        let (events, poses) = drive_fall(&mut m, 3.0);
        assert_eq!(said(&events, STOOD_DOWN_EVENT, KEEP_OUT_NO_ROUTE), 1, "{events:?}");
        assert_eq!(dispatches(&events), 0);
        assert!(poses.iter().all(|p| *p == DOCK), "the robot moved");
        assert_eq!(m.phase, Phase::Docked);
        // The same room walled by the map itself is not the keep-outs' doing.
        let mut walled = open_room();
        walled.fill_box([2.35, 2.0], [0.3, 4.0], 0.0);
        let mut w = manager(&walled, 0.6);
        let (events, _) = drive_fall(&mut w, 1.0);
        assert_eq!(said(&events, STOOD_DOWN_EVENT, KEEP_OUT_NO_ROUTE), 0);
        assert!(events.iter().any(|e| e.2.starts_with("Robot cannot reach the resident: no route")), "{events:?}");
    }

    /// T4: on hold the robot never leaves the dock; each fall alert is
    /// answered once with the reason (a fall is the only alert the robot
    /// acts on, so another alert is not answered); cleared, it dispatches.
    #[test]
    fn on_hold_the_robot_stays_docked_and_answers_each_alert_once() {
        let mut m = manager(&open_room(), 0.6);
        m.set_clearance(Clearance::Hold("no confirmed map".into()));
        let held = format!("{HOLD_PREFIX}no confirmed map");
        let aid = Alert { kind: EventKind::AidOutOfReach, severity: Severity::Alert, message: "Walking aid out of reach".into(), ..fall(2.0) };
        let mut events = Vec::new();
        for (i, alert) in [fall(1.0), aid, fall(3.0)].into_iter().enumerate() {
            m.on_alert(&alert);
            for k in 0..20 {
                let out = m.tick(&view(1.0 + i as f32 + k as f32 * 0.05, DOCK, PersonState::LyingOnFloor, false));
                assert_eq!(out.cmd, VelocityCommand::default());
                assert_eq!(out.mode, RobotMode::Docked);
                events.extend(out.events);
            }
        }
        assert_eq!(said(&events, STOOD_DOWN_EVENT, &held), 2, "one answer per fall alert: {events:?}");
        assert_eq!(dispatches(&events), 0);
        assert!(m.is_docked() && !m.fall_pending, "nothing stays pending");
        m.set_clearance(Clearance::Cleared);
        m.on_alert(&fall(5.0));
        let out = m.tick(&view(5.0, DOCK, PersonState::LyingOnFloor, false));
        assert_eq!(dispatches(&out.events), 1);
    }

    /// The overlap guard: a footprint over a keep-out zone (the localiser off,
    /// say) stops the robot there for good, and each later alert is answered
    /// once.
    #[test]
    fn a_footprint_over_a_keep_out_stops_the_robot_for_good() {
        let zone = vec![[2.0, 1.8], [2.4, 1.8], [2.4, 2.2], [2.0, 2.2]];
        let mut m = manager_with_keep_out(&open_room(), vec![zone]);
        m.on_alert(&fall(1.0));
        let out = m.tick(&view(1.0, DOCK, PersonState::LyingOnFloor, false));
        assert_eq!(dispatches(&out.events), 1);
        let near = Pose2 { x: 1.85, y: 2.0, yaw: 0.0 };
        let out = m.tick(&view(1.05, near, PersonState::LyingOnFloor, false));
        assert_eq!(said(&out.events, STOOD_DOWN_EVENT, KEEP_OUT_STOP), 1);
        assert_eq!(out.cmd, VelocityCommand::default());
        for k in 0..20 {
            let out = m.tick(&view(1.1 + k as f32 * 0.05, near, PersonState::LyingOnFloor, false));
            assert_eq!(out.cmd, VelocityCommand::default());
            assert!(out.events.is_empty() && out.path.is_empty());
        }
        m.on_alert(&fall(3.0));
        let out = m.tick(&view(3.0, near, PersonState::LyingOnFloor, false));
        assert_eq!(said(&out.events, STOOD_DOWN_EVENT, KEEP_OUT_STOP), 1, "the new alert is answered");
        assert_eq!(dispatches(&out.events), 0);
        assert!(!m.is_docked());
    }

    /// A new map (navigator and places) is applied only on the dock.
    #[test]
    fn a_new_map_is_applied_only_on_the_dock() {
        let nav = |keep_out: Vec<Vec<[f32; 2]>>| {
            let mut n = Navigator::new(&open_room(), 0.27, PursuitConfig::default());
            n.set_keep_out(keep_out);
            n
        };
        let mut m = manager(&open_room(), 0.6);
        let zone = vec![[5.0, 0.2], [5.4, 0.2], [5.4, 0.6], [5.0, 0.6]];
        assert!(m.set_map(nav(vec![zone.clone()]), places(0.6)).is_ok());
        assert_eq!(m.navigator().keep_out(), &[zone][..]);
        m.on_alert(&fall(1.0));
        let out = m.tick(&view(1.0, DOCK, PersonState::LyingOnFloor, false));
        assert_eq!(dispatches(&out.events), 1);
        assert!(!m.is_docked());
        assert!(m.set_map(nav(Vec::new()), places(0.6)).is_err(), "away from the dock");
        assert_eq!(m.navigator().keep_out().len(), 1, "nothing changed");
    }

    /// The simulator's checkpoint (sim-checkpoint): a mission restored on its
    /// way to a fall it cannot reach in time keeps the leg's deadline on the
    /// clock it was set on. The original and the restored manager, given the
    /// same scans and views from the restore on, give the same output every
    /// tick, through the stand-down at the deadline and after it.
    #[cfg(feature = "sim-checkpoint")]
    #[test]
    fn a_restored_mission_keeps_its_leg_deadline_on_its_own_clock() {
        let door = [([2.0f32, 2.0f32], [0.05f32, 4.0f32], 0.0f32)];
        let mount = crate::lidar::mount_xy();
        let mut a = manager(&open_room(), 0.6);
        a.on_alert(&fall(10.0));
        let (dt, mut pose) = (0.05f32, DOCK);
        let mut b: Option<MissionManager> = None;
        let mut stood_down_at = None;
        let bytes = |m: &MissionManager| postcard::to_allocvec(m).unwrap();
        for i in 0..((300.0 / dt) as usize) {
            let t = 10.0 + i as f32 * dt;
            if i == 200 {
                // Restored 10 s into the leg, its deadline still ahead.
                assert!(a.fall_deadline.is_some() && a.fall_deadline.unwrap() > t, "{:?} at {t}", a.fall_deadline);
                let r: MissionManager = postcard::from_bytes(&bytes(&a)).unwrap();
                assert_eq!(bytes(&r), bytes(&a));
                b = Some(r);
            }
            if i % 2 == 0 {
                let (s, c) = pose.yaw.sin_cos();
                let scanner = [pose.x + c * mount[0] - s * mount[1], pose.y + s * mount[0] + c * mount[1]];
                let scan = crate::lidar::testing::scan(scanner, pose.yaw, 0.72, &door, &[], 10.0);
                if let Some(b) = b.as_mut() {
                    b.observe_scan(scan.clone(), 0.72);
                }
                a.observe_scan(scan, 0.72);
            }
            let v = view(t, pose, PersonState::LyingOnFloor, false);
            let out = a.tick(&v);
            if let Some(b) = b.as_mut() {
                let other = b.tick(&v);
                assert_eq!(postcard::to_allocvec(&out).unwrap(), postcard::to_allocvec(&other).unwrap(), "t = {t:.2} s");
                assert_eq!(bytes(&a), bytes(b), "t = {t:.2} s");
            }
            if stood_down_at.is_none() && out.events.iter().any(|e| e.0 == STOOD_DOWN_EVENT) {
                stood_down_at = Some(t);
            }
            pose = advance(pose, out.cmd, dt);
        }
        let at = stood_down_at.expect("the leg's deadline passed inside the run");
        assert!(at > 20.0, "stood down at {at} s, before the restore");
    }
}
