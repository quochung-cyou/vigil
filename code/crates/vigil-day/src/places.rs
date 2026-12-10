//! Places in the apartment and the routes between them, from the floor plan.
//!
//! People's walks (#145, N-05) are planned on vigil-nav's state lattice
//! (vigil-world `gait::WalkPlanner`), as vigil-wing walks them: a walker
//! user with their walker as their body's disc and the walker's box, the
//! rollator's moves; anyone on foot as the disc. Each walk ends at its
//! place's standing pose (`Approach`), a walker user backing the last
//! 0.30 m into a seat, and goes round the robot docked at its dock. The
//! geometry is planned once per pair of places at the reference rates
//! (`gait::REFERENCE`); each resident walks it at their own rates
//! (`Profile::rates`), so the day's timing and the home's walks agree. A
//! walk that cannot be planned fails building the floor plan.
//!
//! The robot's routes are planned with the product planner (vigil-nav A* +
//! smoothing) on the apartment's occupancy grid inflated by its planning
//! radius, down to its physical radius where it needs to; it drives to the
//! seats' spots in front of them (`spot`).
//!
//! Each route is split into legs by room ("bedroom", then "bathroom").

use crate::grid_search::{first_path, inside, ladder, nearest_reachable};
use crate::timeline::Room;
use std::collections::HashMap;
use vigil_contract::Layout;
use vigil_nav::geom::{dist, path_length};
use vigil_nav::lattice::Segment;
use vigil_nav::shape::{Disc, Rect, Shape};
use vigil_nav::Pose2;
use vigil_world::apartment::{Apartment, SEAT_FRONT_M};
use vigil_world::footprint::{aid_rect, leaf_clearances, named_obstacles, LEAF_SWEEP_TOL_M};
use vigil_world::gait::{self, Rates, WalkGoal, WalkPlanner};

/// Clearances tried for the seat spots the robot drives to, metres: a
/// person's body radius first (vigil-world `gait::BODY_RADIUS_M`), then
/// tighter, standing for a person turning sideways through a gap [D].
pub const PERSON_CLEARANCES_M: [f32; 6] = [0.22, 0.20, 0.18, 0.16, 0.14, 0.12];
/// Step between the robot clearances tried, metres.
const ROBOT_CLEARANCE_STEP_M: f32 = 0.02;
/// Step used to split a route by room, metres.
const ROOM_SPLIT_STEP_M: f32 = 0.02;
/// Gap between a seat's side and a person standing beside it, metres [D]
/// (about a body half-width).
const SEAT_SIDE_GAP_M: f32 = 0.3;
/// Seat spots moved further than this from every approach point are reported,
/// metres (one grid cell is 0.04 m).
const SEAT_MOVED_REPORT_M: f32 = 0.1;
/// Beside a seat tucked under its table, the standing pose slides back
/// along the seat's side in these steps until the walker held in front is
/// clear, m [D: 1 cm].
const SIDE_SLIDE_STEP_M: f32 = 0.01;

/// Where a resident can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum Place {
    /// Standing beside the bed (the episode's `standing_at_bed`).
    Bed,
    /// In the bathroom on the toilet: the walk ends in front of it, and the
    /// stay is seated on it.
    Bathroom,
    /// At the bathroom's basin, standing to wash (`basin_front`).
    Basin,
    /// The bedroom armchair.
    Armchair,
    /// The living-room sofa (TV).
    Sofa,
    /// The dining chair at the living-room table.
    DiningChair,
    /// The robot's dock in the bedroom.
    RobotDock,
}

impl Place {
    pub const ALL: [Place; 7] = [
        Place::Bed,
        Place::Bathroom,
        Place::Basin,
        Place::Armchair,
        Place::Sofa,
        Place::DiningChair,
        Place::RobotDock,
    ];
    /// The places a resident walks to: all but the robot's dock.
    pub const PEOPLE: [Place; 6] = [Place::Bed, Place::Bathroom, Place::Basin, Place::Armchair, Place::Sofa, Place::DiningChair];
    /// The places a walker user walks to with it: not the basin (the planner
    /// keeps them at the toilet, `schedule::Planner::bathroom_visit`).
    pub const WITH_WALKER: [Place; 5] = [Place::Bed, Place::Bathroom, Place::Armchair, Place::Sofa, Place::DiningChair];

    /// The room this place is in.
    pub fn room(self) -> Room {
        match self {
            Place::Bed | Place::Armchair | Place::RobotDock => Room::Bedroom,
            Place::Bathroom | Place::Basin => Room::Bathroom,
            Place::Sofa | Place::DiningChair => Room::Living,
        }
    }
}

/// A part of a robot route inside one room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leg {
    pub room: Room,
    pub length_m: f32,
}

/// A planned robot route.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub legs: Vec<Leg>,
    pub length_m: f32,
    /// Clearance radius the route needed, metres.
    pub clearance_m: f32,
}

/// How a walk to a place ends (design #145 §4): where they stand, facing
/// the way they then sit or stand (S); whether a walker user backs into it
/// (a seat: its last `gait::SEAT_BACK_UP_M` straight back); and where the
/// walker stays while they are there (in front of them, its grip pose at S).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Approach {
    pub stand: Pose2,
    pub back_up: bool,
    pub walker: Pose2,
}

impl Approach {
    /// The walk's goal: with the walker a seat is backed into; on foot one
    /// turns to face the way at S.
    pub fn goal(&self, with_walker: bool) -> WalkGoal {
        WalkGoal { pose: self.stand, back_up: with_walker && self.back_up }
    }
}

/// One room's part of a walk: its segments `segments` (indices into the
/// walk's), and what they do there.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkLeg {
    pub room: Room,
    pub segments: std::ops::Range<usize>,
    pub forward_m: f32,
    pub back_m: f32,
    pub side_m: f32,
    pub turn_rad: f32,
}

/// A walk between two places: its motion (the lattice plan's segments, in
/// the apartment's frame, split where it passes from room to room), by room.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkRoute {
    pub segments: Vec<Segment>,
    pub legs: Vec<WalkLeg>,
    pub with_walker: bool,
    /// The pelvis's travel, m.
    pub length_m: f32,
}

impl WalkRoute {
    /// A leg's time at `rates`, s.
    pub fn leg_s(&self, leg: &WalkLeg, rates: &Rates) -> f32 {
        rates.duration_s(&self.segments[leg.segments.clone()])
    }

    /// The whole walk's time at `rates`, s.
    pub fn duration_s(&self, rates: &Rates) -> f32 {
        rates.duration_s(&self.segments)
    }
}

/// Named spots, how each place is walked to, and all walking and robot
/// routes between them.
pub struct FloorPlan {
    rooms: Vec<(Room, Vec<[f32; 2]>)>,
    spots: HashMap<Place, [f32; 2]>,
    /// How far each seat's spot is from the approach point it was taken for,
    /// metres (over `SEAT_MOVED_REPORT_M` when furniture blocks every one of
    /// them in the seat's room).
    seat_moved: Vec<(Place, &'static str, f32)>,
    approaches: HashMap<Place, Approach>,
    /// The seats with no clear approach, and why (`approaches`).
    unreachable: Vec<Margins>,
    walker_walks: HashMap<(Place, Place), WalkRoute>,
    foot_walks: HashMap<(Place, Place), WalkRoute>,
    /// None where the robot cannot get through at its physical radius.
    drives: HashMap<(Place, Place), Option<Route>>,
}

/// Where a person can stand to sit down, in order of preference: in front of
/// the seat (its facing from the layout yaw), then beside it on its left and
/// right, as for a dining chair tucked under its table [D].
fn approach_points(layout: &Layout, furniture_id: &str) -> [[f32; 2]; 3] {
    let f = layout
        .furniture
        .iter()
        .find(|f| f.id == furniture_id)
        .unwrap_or_else(|| panic!("layout has no furniture {furniture_id:?}"));
    let face = f.seat_facing_rad();
    let side = f.size_m[0] / 2.0 + SEAT_SIDE_GAP_M;
    let at = |d: f32, a: f32| [f.position[0] + d * a.cos(), f.position[1] + d * a.sin()];
    let quarter = core::f32::consts::FRAC_PI_2;
    [
        at(SEAT_FRONT_M, face),
        at(side, face + quarter),
        at(side, face - quarter),
    ]
}

/// Whether floor point `p` lies in room `room` of `rooms` (`grid_search::inside`,
/// half-open: on a wall line two rooms share, a point lies in the room whose
/// west or south edge the line is, never in both).
fn in_room(rooms: &[(Room, Vec<[f32; 2]>)], room: Room, p: [f32; 2]) -> bool {
    rooms.iter().any(|(r, poly)| *r == room && inside(poly, p))
}

/// Clearances tried for the robot, metres: the Navigator's planning radius
/// first, then down to the base's physical radius. Never tighter: the robot
/// cannot squeeze through.
pub fn robot_clearances_m() -> Vec<f32> {
    let nominal = vigil_world::nav_map::ROBOT_PLANNING_RADIUS_M;
    let body = vigil_world::devices::robot_spec().base_diameter_m / 2.0;
    let steps = ((nominal - body) / ROBOT_CLEARANCE_STEP_M).floor().max(0.0) as usize;
    let mut v: Vec<f32> = (0..=steps)
        .map(|i| nominal - i as f32 * ROBOT_CLEARANCE_STEP_M)
        .collect();
    if v.last().is_some_and(|&r| r > body + 1e-4) {
        v.push(body);
    }
    v
}

/// The grip pose of standing at `s`: the walker held `GRIP_OFFSET_M` ahead.
fn grip_pose(s: Pose2) -> Pose2 {
    let g = vigil_world::world::GRIP_OFFSET_M;
    Pose2 { x: s.x + g * s.yaw.cos(), y: s.y + g * s.yaw.sin(), yaw: s.yaw }
}

/// The walker let go at its grip pose in front of standing pose `s`, against
/// every door leaf of `layout` swung through its opening: each leaf's least
/// gap to it, m, where it is within the leaf's reach (vigil-world
/// `footprint::leaf_clearances`).
fn walker_leaf_gaps(layout: &Layout, s: Pose2) -> Vec<(String, f32)> {
    leaf_clearances(layout, &[(String::from("let go"), grip_pose(s))])
        .into_iter()
        .filter(|c| c.what == "the walker let go")
        .map(|c| (c.door, c.gap_m))
        .collect()
}

/// Where the walk backing a walker user onto standing pose `s` starts its
/// back-up (`gait::WalkGoal::back_up_start`).
fn back_up_start(s: Pose2) -> Pose2 {
    WalkGoal { pose: s, back_up: true }.back_up_start().expect("a walk with a back-up")
}

/// The walker check at one standing pose, the walker held in front of it:
/// the nearest wall between its doors and the nearest item of furniture
/// (`footprint::named_obstacles`, by id) and the docked robot, each with its
/// least gap, m, whichever of the body's disc and the walker's box is nearer
/// (negative: that deep into it); and the walker's gap to each door leaf
/// within reach (`walker_leaf_gaps`).
#[derive(Clone, Debug, PartialEq)]
pub struct PoseMargins {
    pub pose: Pose2,
    pub wall: (String, f32),
    pub item: (String, f32),
    pub robot_m: f32,
    pub leaves: Vec<(String, f32)>,
}

impl PoseMargins {
    /// The check at `s` in `layout`, among its `named` obstacles
    /// (`footprint::named_obstacles(layout)`) and `robot`.
    pub fn at(layout: &Layout, named: &[(String, Rect)], robot: &[Shape], s: Pose2) -> PoseMargins {
        let walker = aid_rect(grip_pose(s));
        let gap = |r: &Rect| r.disc_gap([s.x, s.y], gait::BODY_RADIUS_M).min(walker.gap(r));
        let is_wall = |id: &str| layout.walls.iter().any(|w| w.id == id);
        let nearest = |walls: bool| named.iter().filter(|(id, _)| is_wall(id) == walls).map(|(id, r)| (id.clone(), gap(r))).fold((String::from("none"), f32::INFINITY), |m, g| if g.1 < m.1 { g } else { m });
        let body = Shape::Disc(Disc { c: [s.x, s.y], r: gait::BODY_RADIUS_M });
        let robot_m = robot.iter().map(|o| body.gap(o).min(Shape::Rect(walker).gap(o))).fold(f32::INFINITY, f32::min);
        PoseMargins { pose: s, wall: nearest(true), item: nearest(false), robot_m, leaves: walker_leaf_gaps(layout, s) }
    }

    /// Clear at this pose by the walker rule, in exact geometry: the walls,
    /// the items and the docked robot each at least `gait::MARGIN_M` from the
    /// body's disc and the walker's box, and every door leaf's swing at least
    /// `LEAF_SWEEP_TOL_M` from the walker. A seat's standing pose is clear
    /// when this holds at S and at its back-up's start (`Margins`; the floor
    /// plan decides it with the planner's slack, `approaches`).
    pub fn clear(&self) -> bool {
        self.wall.1.min(self.item.1).min(self.robot_m) >= gait::MARGIN_M && self.leaves.iter().all(|g| g.1 >= LEAF_SWEEP_TOL_M)
    }

    /// Its least gap, m, and what it is to: the nearest wall, the nearest
    /// item, the docked robot or a door leaf.
    pub fn least(&self) -> (&str, f32) {
        let mut all: Vec<(&str, f32)> = vec![(self.wall.0.as_str(), self.wall.1), (self.item.0.as_str(), self.item.1), ("the docked robot", self.robot_m)];
        all.extend(self.leaves.iter().map(|(door, g)| (door.as_str(), *g)));
        all.into_iter().fold(("none", f32::INFINITY), |m, g| if g.1 < m.1 { g } else { m })
    }
}

impl std::fmt::Display for PoseMargins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let p = self.pose;
        let leaves: Vec<String> = self.leaves.iter().map(|(door, g)| format!("{door} {g:+.4}")).collect();
        write!(
            f,
            "({:.3}, {:.3}, {:.3}): walls {:+.4} ({}), furniture {:+.4} ({}), the docked robot {:+.4}, the walker to the leaves [{}]",
            p.x,
            p.y,
            p.yaw,
            self.wall.1,
            self.wall.0,
            self.item.1,
            self.item.0,
            self.robot_m,
            leaves.join(", ")
        )
    }
}

/// Why a seat has no approach (B31d r3, the engineering review's ruling (C)): every
/// standing pose tried for it, in `approaches`' order, none clear at S and at
/// its back-up's start; each with its walker check at both (`PoseMargins`).
#[derive(Clone, Debug, PartialEq)]
pub struct Margins {
    pub place: Place,
    /// Which pose, and its check at S and at its back-up's start.
    pub tried: Vec<(String, PoseMargins, PoseMargins)>,
}

impl Margins {
    /// The nearest failure: the pose tried that came nearest to clear (its
    /// least gap, at S or at its back-up's start, the greatest; the first of
    /// equals). (The pose, "S" or "its back-up's start", what, the gap, m.)
    pub fn nearest(&self) -> Option<(&str, &str, &str, f32)> {
        self.tried
            .iter()
            .map(|(what, s, b)| {
                let ((si, sg), (bi, bg)) = (s.least(), b.least());
                if sg <= bg {
                    (what.as_str(), "S", si, sg)
                } else {
                    (what.as_str(), "its back-up's start", bi, bg)
                }
            })
            .fold(None, |m: Option<(&str, &str, &str, f32)>, t| match m {
                Some(x) if x.3 >= t.3 => Some(x),
                _ => Some(t),
            })
    }

    fn of(layout: &Layout, robot: &[Shape], place: Place, tried: &[(String, Pose2)]) -> Margins {
        let named = named_obstacles(layout);
        let at = |s: Pose2| PoseMargins::at(layout, &named, robot, s);
        Margins { place, tried: tried.iter().map(|(what, s)| (what.clone(), at(*s), at(back_up_start(*s)))).collect() }
    }
}

impl std::fmt::Display for Margins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: no standing pose with the walker held in front, there and at its back-up's start, clear of the walls, the furniture, the docked robot and every door leaf:", self.place)?;
        for (what, s, b) in &self.tried {
            write!(f, "\n  {what}: S {s}; its back-up's start {b}")?;
        }
        Ok(())
    }
}

/// Panics with `p`'s margins if `p` is one of `unreachable`
/// (`FloorPlan::unreachable_seats`): a walk to or from a seat with no clear
/// approach, with the walker or on foot, is refused when it is asked for.
pub fn refuse_unreachable(unreachable: &[Margins], p: Place) {
    if let Some(m) = unreachable.iter().find(|m| m.place == p) {
        panic!("{m}");
    }
}

/// How each place is walked to in `apt` (design §4), around `robot` (the
/// docked robot's disc): the bed's standing point facing away from it; the
/// armchair, the sofa and the toilet backed into from in front; the dining
/// chair, tucked under its table, backed into from beside it, slid back
/// along it: the first of the seat-spot model's poses (`approach_points`:
/// beside it on its left, then its right, each slid back, then in front of
/// it) where the walker held in front is clear; the basin faced from in
/// front of it. Clear, at S and at its back-up's start (`back_up_start`):
/// the body and the walker clear of the walls, the furniture and the docked
/// robot (`WalkPlanner::slack_among`), and the walker there clear of every
/// door leaf's swing by `LEAF_SWEEP_TOL_M` (`walker_leaf_gaps`; B31c2's
/// rule, held by vigil-wing's layout tests: a free-swing door must close on
/// the fire alarm). A seat with no clear pose gets no approach and no
/// walks: its `Margins` are returned, and a walk to or from it is refused
/// when it is asked for (`refuse_unreachable`). No layout of the N-07 record
/// needs the walker parked away from a seat, and none is modelled (the
/// design's toilet park rule was for a bathroom the walker did not fit).
fn approaches(apt: &Apartment, planner: &mut WalkPlanner, robot: &[Shape]) -> (HashMap<Place, Approach>, Vec<Margins>) {
    use core::f32::consts::FRAC_PI_2;
    let layout = &apt.layout;
    let item = |id: &str| layout.furniture.iter().find(|f| f.id == id).unwrap_or_else(|| panic!("the layout has no {id}"));
    let p = apt.places;
    let mut clear_at = |s: Pose2| planner.slack_among(s, true, robot) >= gait::MARGIN_M && walker_leaf_gaps(layout, s).iter().all(|g| g.1 >= LEAF_SWEEP_TOL_M);
    let mut clear = |s: Pose2| clear_at(s) && clear_at(back_up_start(s));
    let front = |id: &str| vec![(String::from("its front"), gait::seat_front_pose(item(id)))];
    let chair = item("dining-chair");
    let half = chair.size_m[1] / 2.0;
    let mut beside: Vec<(String, Pose2)> = Vec::new();
    for (side, name) in [(1.0, "left"), (-1.0, "right")] {
        for k in 0..=(half / SIDE_SLIDE_STEP_M).round() as i32 {
            let back = k as f32 * SIDE_SLIDE_STEP_M;
            beside.push((format!("its {name} side, {back:.2} m back"), gait::seat_side_pose(chair, side, -back)));
        }
    }
    beside.push((String::from("its front"), gait::seat_front_pose(chair)));
    let bed = Pose2 { x: p.standing_at_bed[0], y: p.standing_at_bed[1], yaw: -FRAC_PI_2 };
    let seats = [
        (Place::Bed, vec![(String::from("its standing point"), bed)]),
        (Place::Armchair, front("armchair")),
        (Place::Sofa, front("sofa")),
        (Place::DiningChair, beside),
        (Place::Bathroom, front("toilet")),
    ];
    let (mut out, mut unreachable) = (HashMap::new(), Vec::new());
    for (place, tried) in seats {
        match tried.iter().map(|t| t.1).find(|s| clear(*s)) {
            Some(stand) => {
                out.insert(place, Approach { stand, back_up: true, walker: grip_pose(stand) });
            }
            None => unreachable.push(Margins::of(layout, robot, place, &tried)),
        }
    }
    let basin = Pose2 { x: p.basin_front[0], y: p.basin_front[1], yaw: p.basin_yaw };
    out.insert(Place::Basin, Approach { stand: basin, back_up: false, walker: grip_pose(basin) });
    (out, unreachable)
}

impl FloorPlan {
    pub fn new(apt: &Apartment) -> FloorPlan {
        let people = ladder(&apt.map, &PERSON_CLEARANCES_M);
        let robot = ladder(&apt.map, &robot_clearances_m());
        let tightest = &people[people.len() - 1].1;
        let p = apt.places;
        let rooms: Vec<(Room, Vec<[f32; 2]>)> = apt
            .layout
            .rooms
            .iter()
            .filter_map(|r| Room::from_id(&r.id).map(|id| (id, r.polygon.clone())))
            .collect();
        let mut seat_moved = Vec::new();
        let mut seat = |place: Place, id| {
            // Only the approach points in the seat's own room count: beside or in
            // front of a seat against a wall the point lies through it, in the
            // next room. The first of them whose nearest reachable spot is within
            // SEAT_MOVED_REPORT_M and in that room too; otherwise the first one's
            // nearest reachable spot, reported by tight_spots(). A seat with no
            // approach point in its own room, or whose spot is not in it, is refused.
            let room = place.room();
            let reach = |c: [f32; 2]| {
                let s = nearest_reachable(tightest, p.standing_at_bed, c)
                    .unwrap_or_else(|| panic!("nothing reachable from the bed"));
                (s, dist(s, c))
            };
            let points = approach_points(&apt.layout, id);
            let own: Vec<[f32; 2]> = points.iter().copied().filter(|&c| in_room(&rooms, room, c)).collect();
            let Some(&first) = own.first() else {
                panic!("{place:?} ({id}): no approach point in its own room, {room:?}: in front {:?}, on its left {:?}, on its right {:?}", points[0], points[1], points[2]);
            };
            let (spot, moved) = own
                .iter()
                .map(|&c| reach(c))
                .find(|&(s, d)| d <= SEAT_MOVED_REPORT_M && in_room(&rooms, room, s))
                .unwrap_or_else(|| reach(first));
            assert!(
                in_room(&rooms, room, spot),
                "{place:?} ({id}): its spot ({:.3}, {:.3}), the nearest reachable to its approach point ({:.3}, {:.3}), is not in its own room, {room:?}",
                spot[0],
                spot[1],
                first[0],
                first[1]
            );
            seat_moved.push((place, id, moved));
            (place, spot)
        };
        let seats = [
            seat(Place::Armchair, "armchair"),
            seat(Place::Sofa, "sofa"),
            seat(Place::DiningChair, "dining-chair"),
        ];
        let spots: HashMap<Place, [f32; 2]> = [
            (Place::Bed, p.standing_at_bed),
            (Place::Bathroom, p.bathroom_inside),
            (Place::Basin, p.basin_front),
            (Place::RobotDock, [p.robot_dock.x, p.robot_dock.y]),
        ]
        .into_iter()
        .chain(seats)
        .collect();
        // People walk round the robot at its dock (design Q4).
        let mut planner = WalkPlanner::new(&apt.layout);
        let docked = [gait::robot_disc([p.robot_dock.x, p.robot_dock.y])];
        let (approaches, unreachable) = approaches(apt, &mut planner, &docked);
        let mut fp = FloorPlan {
            rooms,
            spots,
            seat_moved,
            approaches,
            unreachable,
            walker_walks: HashMap::new(),
            foot_walks: HashMap::new(),
            drives: HashMap::new(),
        };
        // A seat with no clear approach has no walks (`unreachable_seats`).
        let reached = |p: Place| !fp.unreachable.iter().any(|m| m.place == p);
        let pairs: Vec<(bool, Place, Place)> = walk_pairs().into_iter().filter(|&(_, a, b)| reached(a) && reached(b)).collect();
        for (with_walker, a, b) in pairs {
            let (from, goal) = (fp.approach(a).stand, fp.approach(b).goal(with_walker));
            let plan = planner.plan(from, goal, with_walker, &docked).unwrap_or_else(|e| panic!("{a:?} -> {b:?}: {e}"));
            let walk = fp.walk_route(plan.segments, with_walker, a.room());
            if with_walker {
                fp.walker_walks.insert((a, b), walk);
            } else {
                fp.foot_walks.insert((a, b), walk);
            }
        }
        for a in Place::ALL {
            for b in Place::ALL.into_iter().filter(|&b| b != a) {
                let drive = first_path(&robot, fp.spot(a), fp.spot(b))
                    .map(|(path, r)| fp.route(&path, a.room(), r));
                fp.drives.insert((a, b), drive);
            }
        }
        fp
    }

    /// Where the robot drives to for a place (a seat's spot in front of it).
    pub fn spot(&self, p: Place) -> [f32; 2] {
        self.spots[&p]
    }

    /// Each seat's place and furniture id, and how far its spot is from the
    /// approach point it was taken for, metres (`tight_spots` reports those
    /// over `SEAT_MOVED_REPORT_M`).
    pub fn seat_moved(&self) -> &[(Place, &'static str, f32)] {
        &self.seat_moved
    }

    /// How a walk to `p` ends (every place but the robot's dock). A seat with
    /// no clear approach panics with its margins (`unreachable_seats`).
    pub fn approach(&self, p: Place) -> &Approach {
        refuse_unreachable(&self.unreachable, p);
        self.approaches.get(&p).unwrap_or_else(|| panic!("nobody walks to {p:?}"))
    }

    /// The seats with no clear approach (none in any layout of the N-07
    /// record), each with every standing pose tried and its walker check's
    /// margins: for commissioning, before any walk. A walk to or from one,
    /// with the walker or on foot, panics with them.
    pub fn unreachable_seats(&self) -> &[Margins] {
        &self.unreachable
    }

    /// The room containing a floor point, if any.
    pub fn room_of(&self, p: [f32; 2]) -> Option<Room> {
        self.rooms
            .iter()
            .find(|(_, poly)| inside(poly, p))
            .map(|(r, _)| *r)
    }

    /// Split a path into per-room legs. Points outside every room (wall
    /// thickness, door frames) count towards the room before them.
    fn route(&self, path: &[[f32; 2]], first: Room, clearance_m: f32) -> Route {
        let mut legs: Vec<Leg> = Vec::new();
        let mut room = first;
        for w in path.windows(2) {
            let (a, b) = (w[0], w[1]);
            let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
            let n = (len / ROOM_SPLIT_STEP_M).ceil().max(1.0) as usize;
            for i in 0..n {
                let t = (i as f32 + 0.5) / n as f32;
                let mid = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                room = self.room_of(mid).unwrap_or(room);
                match legs.last_mut() {
                    Some(l) if l.room == room => l.length_m += len / n as f32,
                    _ => legs.push(Leg {
                        room,
                        length_m: len / n as f32,
                    }),
                }
            }
        }
        Route {
            legs,
            length_m: path_length(path),
            clearance_m,
        }
    }

    /// A plan's segments, split where they pass from room to room (judged
    /// every `ROOM_SPLIT_STEP_M` of travel; points outside every room count
    /// towards the room before them), by room.
    fn walk_route(&self, plan: Vec<Segment>, with_walker: bool, first: Room) -> WalkRoute {
        let mut segments: Vec<Segment> = Vec::with_capacity(plan.len());
        let mut legs: Vec<WalkLeg> = Vec::new();
        let mut room = first;
        for s in plan {
            let n = (s.travel_m() / ROOM_SPLIT_STEP_M).ceil().max(1.0) as usize;
            let mut cut = 0.0f32;
            for i in 0..n {
                let here = self.room_of({
                    let q = s.pose_at((i as f32 + 0.5) / n as f32);
                    [q.x, q.y]
                });
                let next = here.unwrap_or(room);
                if next != room && i > 0 {
                    let at = i as f32 / n as f32;
                    segments.push(part(&s, cut, at));
                    push_leg(&mut legs, room, &segments);
                    cut = at;
                }
                room = next;
            }
            segments.push(part(&s, cut, 1.0));
            push_leg(&mut legs, room, &segments);
        }
        let length_m = segments.iter().map(|s| s.travel_m()).sum();
        WalkRoute { segments, legs, with_walker, length_m }
    }

    /// The walk from one place to another, with the walker or on foot (a
    /// place to itself, or a pair nobody walks: none). A walk to or from a
    /// seat with no clear approach panics with its margins (`unreachable_seats`).
    pub fn walk(&self, with_walker: bool, from: Place, to: Place) -> Option<&WalkRoute> {
        refuse_unreachable(&self.unreachable, from);
        refuse_unreachable(&self.unreachable, to);
        if with_walker {
            self.walker_walks.get(&(from, to))
        } else {
            self.foot_walks.get(&(from, to))
        }
    }

    pub fn walk_length_m(&self, with_walker: bool, from: Place, to: Place) -> f32 {
        self.walk(with_walker, from, to).map_or(0.0, |r| r.length_m)
    }

    /// Robot route, if the robot fits through at its physical radius.
    pub fn drive(&self, from: Place, to: Place) -> Option<&Route> {
        self.drives.get(&(from, to)).and_then(|d| d.as_ref())
    }

    /// Where the floor plan is tighter than the world's clearances, as text
    /// (reported by the checks): blocked seat fronts and places the robot
    /// cannot drive to from its dock.
    pub fn tight_spots(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .seat_moved
            .iter()
            .filter(|(_, _, d)| *d > SEAT_MOVED_REPORT_M)
            .map(|(place, id, d)| {
                format!("{place:?}: no clear spot in front of or beside {id:?}; the nearest reachable one is {d:.2} m from its front")
            })
            .collect();
        let clearances = robot_clearances_m();
        let unreachable: Vec<String> = Place::ALL
            .into_iter()
            .filter(|&b| b != Place::RobotDock && self.drive(Place::RobotDock, b).is_none())
            .map(|b| format!("{b:?}"))
            .collect();
        if !unreachable.is_empty() {
            v.push(format!(
                "robot cannot drive from its dock to {} (no path even at its {:.2} m body radius)",
                unreachable.join(", "),
                clearances[clearances.len() - 1]
            ));
        }
        v
    }

    /// Spots and routes as text (for `vigil_day --verbose`). A seat with no
    /// clear approach is listed with its nearest failure (`Margins::nearest`)
    /// in its standing pose's place, and its walks are left out, said so on
    /// that line; a walk to or from it is still refused (`walk`).
    pub fn describe(&self) -> Vec<String> {
        let mut v: Vec<String> = Place::ALL
            .iter()
            .map(|&p| {
                let s = self.spot(p);
                format!(
                    "{p:?} at ({:.2}, {:.2}) in {:?}",
                    s[0],
                    s[1],
                    self.room_of(s)
                )
            })
            .collect();
        let unreachable = |p: Place| self.unreachable.iter().find(|m| m.place == p);
        for p in Place::PEOPLE {
            if let Some(m) = unreachable(p) {
                let (what, at, item, gap) = m.nearest().expect("a pose tried");
                v.push(format!(
                    "unreachable: {p:?}, {item} {gap:+.4} m at {at} of {what}, the nearest of its {} poses to clear; its walks not planned (`unreachable_seats`)",
                    m.tried.len()
                ));
                continue;
            }
            let s = self.approach(p).stand;
            v.push(format!("walk to {p:?}: stand at ({:.3}, {:.3}) facing {:.3} rad", s.x, s.y, s.yaw));
        }
        for (with_walker, a, b) in walk_pairs() {
            if unreachable(a).or(unreachable(b)).is_some() {
                continue;
            }
            let Some(w) = self.walk(with_walker, a, b) else { continue };
            let legs: Vec<String> = w
                .legs
                .iter()
                .map(|l| format!("{} {:.2} m ahead, {:.2} back, {:.2} sideways, {:.2} rad turned", l.room.id(), l.forward_m, l.back_m, l.side_m, l.turn_rad))
                .collect();
            v.push(format!(
                "walk {a:?} -> {b:?} {}: {:.2} m, {:.1} s at the reference rates ({})",
                if with_walker { "with the walker" } else { "on foot" },
                w.length_m,
                w.duration_s(&gait::REFERENCE),
                legs.join(", ")
            ));
        }
        for a in Place::ALL {
            for b in Place::ALL.into_iter().filter(|&b| b != a) {
                let robot = self.drive(a, b).map_or("no robot route".to_string(), |d| {
                    format!("robot {:.2} m at {:.2} m", d.length_m, d.clearance_m)
                });
                v.push(format!("drive {a:?} -> {b:?}: {robot}"));
            }
        }
        v
    }
}

/// Every walk a resident makes between two places, in order: with the
/// walker between the places walker users take it to, on foot between all
/// the places people walk to. (with the walker, from, to).
pub fn walk_pairs() -> Vec<(bool, Place, Place)> {
    let pairs = |with_walker: bool, places: &[Place]| -> Vec<(bool, Place, Place)> {
        places.iter().flat_map(|&a| places.iter().filter(move |&&b| b != a).map(move |&b| (with_walker, a, b))).collect()
    };
    let mut v = pairs(true, &Place::WITH_WALKER);
    v.extend(pairs(false, &Place::PEOPLE));
    v
}

/// The part of `s` from fraction `a` to `b` of the way (exactly its ends at 0 and 1).
fn part(s: &Segment, a: f32, b: f32) -> Segment {
    Segment { kind: s.kind, from: s.pose_at(a), to: s.pose_at(b), turn_rad: s.turn_rad * (b - a), duration_s: s.duration_s * (b - a) }
}

/// The last segment of `segments` into the leg for `room` (a new one when
/// the room changes).
fn push_leg(legs: &mut Vec<WalkLeg>, room: Room, segments: &[Segment]) {
    use vigil_nav::lattice::SegKind;
    let i = segments.len() - 1;
    let s = &segments[i];
    if !legs.last().is_some_and(|l| l.room == room) {
        legs.push(WalkLeg { room, segments: i..i, forward_m: 0.0, back_m: 0.0, side_m: 0.0, turn_rad: 0.0 });
    }
    let l = legs.last_mut().expect("a leg");
    l.segments.end = i + 1;
    let d = s.travel_m();
    match s.kind {
        SegKind::Forward | SegKind::StepTurn => l.forward_m += d,
        SegKind::Back => l.back_m += d,
        SegKind::Side => l.side_m += d,
        SegKind::Rotate => {}
    }
    l.turn_rad += s.turn_rad.abs();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_follow_the_floor_plan() {
        let fp = FloorPlan::new(&vigil_world::apartment::build());
        for line in fp.describe().into_iter().chain(fp.tight_spots()) {
            println!("{line}");
        }
        // Bed to bathroom leaves the bedroom and ends in the bathroom, with
        // the walker and on foot.
        for with_walker in [true, false] {
            let w = fp.walk(with_walker, Place::Bed, Place::Bathroom).unwrap();
            assert_eq!(w.legs.first().map(|l| l.room), Some(Room::Bedroom));
            assert_eq!(w.legs.last().map(|l| l.room), Some(Room::Bathroom));
        }
        let mut about = 0.0f32;
        for (with_walker, a, b) in walk_pairs() {
            let w = fp.walk(with_walker, a, b).unwrap();
            let (pa, pb) = (fp.approach(a).stand, fp.approach(b).stand);
            let straight = (pa.x - pb.x).hypot(pa.y - pb.y);
            // The legs hold every segment once, in order, end to end
            // from the place's standing pose to the other's.
            let mut next = 0;
            for l in &w.legs {
                assert_eq!(l.segments.start, next, "{a:?}->{b:?}");
                next = l.segments.end;
            }
            assert_eq!(next, w.segments.len());
            assert_eq!(w.segments[0].from, pa, "{a:?}->{b:?}");
            let end = w.segments.last().unwrap().to;
            assert!((end.x - pb.x).hypot(end.y - pb.y) <= 1e-3 && vigil_nav::geom::wrap(end.yaw - pb.yaw).abs() <= 1e-3, "{a:?}->{b:?} ends at {end:?}");
            let legs: f32 = w.legs.iter().map(|l| l.forward_m + l.back_m + l.side_m).sum();
            assert!((legs - w.length_m).abs() < 1e-3);
            let total: f32 = w.legs.iter().map(|l| w.leg_s(l, &gait::REFERENCE)).sum();
            assert!((total - w.duration_s(&gait::REFERENCE)).abs() < 1e-3);
            assert!(w.length_m + 0.1 >= straight && w.length_m < 20.0, "{a:?}->{b:?}");
            assert_eq!(fp.room_of([pb.x, pb.y]), Some(b.room()), "{b:?} stand");
            // A walk is walked ahead: backing and side-stepping are steps
            // about, near the seat or in a tight spot (`gait::GATED_MAX_M`).
            let stepped: f32 = w.legs.iter().map(|l| l.back_m + l.side_m).sum();
            about = about.max(stepped);
        }
        println!("at most {about:.2} m stepped back or sideways in one walk");
        assert!(about <= 1.5, "{about} m stepped back or sideways in one walk");
        // There is no door between the bathroom and the living room: the walk
        // must go through the bedroom.
        let w = fp.walk(false, Place::Bathroom, Place::Sofa).unwrap();
        assert!(w.legs.iter().any(|l| l.room == Room::Bedroom), "{w:?}");
        // Nobody walks to the robot's dock, and walker users do not take it to the basin.
        assert!(fp.walk(false, Place::Bed, Place::RobotDock).is_none() && fp.walk(true, Place::Bed, Place::Basin).is_none());
    }

    /// The walks' plan times (design #145 §7: p99 at most 50 ms per plan on
    /// the host): the floor plan's walks planned again one by one on one
    /// planner, round the docked robot, each plan's on-CPU time and its
    /// expansions (machine-independent). Ignored by default (it times; the
    /// host's load shifts it): `cargo test --release -p vigil-day --lib --
    /// --ignored walk_plan_times --nocapture`.
    #[test]
    #[ignore]
    fn walk_plan_times() {
        let apt = vigil_world::apartment::build();
        let fp = FloorPlan::new(&apt);
        let mut planner = WalkPlanner::new(&apt.layout);
        let docked = [gait::robot_disc([apt.places.robot_dock.x, apt.places.robot_dock.y])];
        for kind in [true, false] {
            let mut rows: Vec<(f64, u32, String)> = Vec::new();
            for (with_walker, a, b) in walk_pairs().into_iter().filter(|p| p.0 == kind) {
                let t0 = vigil_world::thread_cpu_time();
                let plan = planner.plan(fp.approach(a).stand, fp.approach(b).goal(with_walker), with_walker, &docked).unwrap();
                let ms = (vigil_world::thread_cpu_time() - t0).as_secs_f64() * 1e3;
                rows.push((ms, plan.stats.expansions, format!("{a:?} -> {b:?}")));
            }
            let with_walker = kind;
            rows.sort_by(|x, y| x.0.total_cmp(&y.0));
            let at = |p: f64| &rows[((rows.len() - 1) as f64 * p).round() as usize];
            let (p50, p99, max) = (at(0.5), at(0.99), at(1.0));
            println!(
                "{}: {} plans, on-CPU ms p50 {:.1} p99 {:.1} max {:.1} ({}, {} expansions)",
                if with_walker { "with the walker" } else { "on foot" },
                rows.len(),
                p50.0,
                p99.0,
                max.0,
                max.2,
                max.1
            );
        }
    }

    /// The standard apartment (`apartment::build`) with seat `id` set at
    /// `at`, `yaw` and the items `without` taken out, its occupancy grid
    /// rasterised again: a synthetic layout for the seat-spot rule.
    fn with_seat(id: &str, at: [f32; 2], yaw: f32, without: &[&str]) -> vigil_world::apartment::Apartment {
        let mut apt = vigil_world::apartment::build();
        apt.layout.furniture.retain(|f| !without.contains(&f.id.as_str()));
        let f = apt.layout.furniture.iter_mut().find(|f| f.id == id).unwrap_or_else(|| panic!("no {id}"));
        (f.position, f.yaw_rad) = (at, yaw);
        apt.map = vigil_world::apartment::rasterise(&apt.layout);
        apt
    }

    /// A seat whose first approach point lies through a wall, in the next
    /// room, gets its spot in its own room. The dining chair, the table taken
    /// out, faces the living room's north wall at x 6.7: the point in front
    /// of it is in the en-suite, 0.25 m past the wall's face and reachable
    /// from the bed; the one on its left is in the sofa; the one on its right
    /// is free floor in the living room, and is the spot.
    #[test]
    fn a_seats_spot_is_in_its_own_room_when_its_front_lies_through_a_wall() {
        let apt = with_seat("dining-chair", [6.7, 1.915], core::f32::consts::PI, &["table"]);
        let fp = FloorPlan::new(&apt);
        let points = approach_points(&apt.layout, "dining-chair");
        assert_eq!(fp.room_of(points[0]), Some(Room::Bathroom), "the front, {:?}, is through the wall", points[0]);
        let s = fp.spot(Place::DiningChair);
        assert_eq!(fp.room_of(s), Some(Room::Living), "the dining chair's spot {s:?}");
        assert!(dist(s, points[2]) <= SEAT_MOVED_REPORT_M, "the spot {s:?} is not the right side's {:?}", points[2]);
    }

    /// The rule's boundary is `grid_search::inside`'s: a point exactly on a
    /// wall line two rooms share lies in one of them only, the room whose
    /// west or south edge the line is. On the bedroom's east wall line (x
    /// 4.5) in its doorway to the living room, the living room; on the
    /// living room's north wall line (y 2.2), the en-suite; on the bedroom's
    /// east wall line beside the en-suite (y 3.0), the en-suite. So a seat's
    /// approach point on such a line is not in the room on its other side.
    #[test]
    fn a_point_on_a_wall_line_two_rooms_share_lies_in_one_of_them() {
        let apt = vigil_world::apartment::build();
        let fp = FloorPlan::new(&apt);
        let poly = |id: &str| apt.layout.rooms.iter().find(|r| r.id == id).map(|r| r.polygon.clone()).unwrap();
        for (p, room, other) in [([4.5, 0.95], "living", "bedroom"), ([5.0, 2.2], "bathroom", "living"), ([4.5, 3.0], "bathroom", "bedroom")] {
            assert!(inside(&poly(room), p) && !inside(&poly(other), p), "{p:?}: in {room}, not in {other}");
            assert_eq!(fp.room_of(p).map(Room::id), Some(room), "{p:?}");
        }
    }

    /// A seat with no approach point in its own room is refused, naming the
    /// seat, its room and the points: the dining chair (the living room's)
    /// set in the bedroom.
    #[test]
    #[should_panic(expected = "DiningChair (dining-chair): no approach point in its own room, Living")]
    fn a_seat_with_no_approach_point_in_its_own_room_is_refused() {
        FloorPlan::new(&with_seat("dining-chair", [3.3, 2.0], 0.0, &[]));
    }

    /// DINING-2a's synthetic layout of test (a): the dining chair facing the
    /// living room's north wall at x 6.7, the table taken out, the plant kept.
    fn dining_chair_facing_the_north_wall() -> vigil_world::apartment::Apartment {
        with_seat("dining-chair", [6.7, 1.915], core::f32::consts::PI, &["table"])
    }

    /// On the standard apartment (every apartment of the wing is it, placed)
    /// no seat is unreachable, and every walk backing a walker user into a
    /// seat starts its back-up clear (B31d r3): at each place's back-up start
    /// (`back_up_start` of its standing pose), the body's disc and the
    /// walker's box held in front clear every wall between its doors, every
    /// item and the docked robot by `gait::MARGIN_M`, and the walker clears
    /// every door leaf's swing by `LEAF_SWEEP_TOL_M` (`PoseMargins`). Prints
    /// each start and its nearest wall and item.
    #[test]
    fn no_seat_is_unreachable_and_every_back_up_starts_clear_of_every_item() {
        let apt = vigil_world::apartment::build();
        let fp = FloorPlan::new(&apt);
        assert!(fp.unreachable_seats().is_empty(), "{:#?}", fp.unreachable_seats());
        let robot = [gait::robot_disc([apt.places.robot_dock.x, apt.places.robot_dock.y])];
        let named = named_obstacles(&apt.layout);
        for p in Place::WITH_WALKER {
            let Some(s) = fp.approach(p).goal(true).back_up_start() else { continue };
            let m = PoseMargins::at(&apt.layout, &named, &robot, s);
            println!("{p:?}: the back-up starts at {m}");
            assert!(m.clear(), "{p:?}: the back-up's start is not clear: {m}");
        }
    }

    /// A seat with no clear approach is accepted at construction and listed
    /// with its margins (the engineering review's ruling (C)): on DINING-2a's
    /// synthetic layout no pose of the dining chair is clear at S and at its
    /// back-up's start. The walk backing into its right side starts with the
    /// walker 0.0610 m into the plant at every pose slid back along it (on
    /// B31d's first stack this was `FloorPlan::new`'s GoalInCollision); its
    /// left side puts the walker in the sofa, its front the body in the wall.
    #[test]
    fn a_seat_with_no_clear_approach_is_listed_with_its_margins() {
        let fp = FloorPlan::new(&dining_chair_facing_the_north_wall());
        let seats: Vec<Place> = fp.unreachable_seats().iter().map(|m| m.place).collect();
        assert_eq!(seats, vec![Place::DiningChair]);
        let m = &fp.unreachable_seats()[0];
        println!("{m}");
        assert_eq!(m.tried.len(), 49);
        let right: Vec<&PoseMargins> = m.tried.iter().filter(|t| t.0.starts_with("its right side")).map(|t| &t.2).collect();
        assert_eq!(right.len(), 24);
        assert!(right.iter().all(|b| b.item.0 == "plant-living" && (b.item.1 + 0.061).abs() < 1e-4), "{m}");
        assert!(m.tried.iter().all(|t| !(t.1.clear() && t.2.clear())), "{m}");
    }

    /// `describe` on DINING-2a's synthetic layout lists the dining chair as
    /// unreachable with its nearest failure, the walker 0.0610 m into the
    /// plant at its back-up's start, says that its walks are not planned,
    /// and lists no walk to or from it. The other walks and the robot's
    /// drives (to the chair's spot too) are listed.
    #[test]
    fn describe_lists_an_unreachable_seat_and_none_of_its_walks() {
        let lines = FloorPlan::new(&dining_chair_facing_the_north_wall()).describe();
        let listed: Vec<&String> = lines.iter().filter(|l| l.starts_with("unreachable: ")).collect();
        println!("{listed:#?}");
        assert_eq!(listed.len(), 1, "{listed:#?}");
        assert!(listed[0].starts_with("unreachable: DiningChair, plant-living -0.0610 m at its back-up's start of its right side") && listed[0].ends_with("its walks not planned (`unreachable_seats`)"), "{}", listed[0]);
        let walks: Vec<&String> = lines.iter().filter(|l| l.starts_with("walk") && l.contains("DiningChair")).collect();
        assert!(walks.is_empty(), "{walks:#?}");
        assert!(lines.iter().any(|l| l.starts_with("walk Bed -> Sofa with the walker")) && lines.iter().any(|l| l.starts_with("drive Bed -> DiningChair")), "the other walks and the drives");
    }

    /// A walk to a seat with no clear approach panics with its margins.
    #[test]
    #[should_panic(expected = "furniture -0.0610 (plant-living)")]
    fn a_walk_to_a_seat_with_no_clear_approach_panics_with_its_margins() {
        let _ = FloorPlan::new(&dining_chair_facing_the_north_wall()).walk(true, Place::Bed, Place::DiningChair);
    }

    /// So does a walk from it on foot.
    #[test]
    #[should_panic(expected = "DiningChair: no standing pose with the walker held in front")]
    fn a_walk_on_foot_from_a_seat_with_no_clear_approach_panics_too() {
        let _ = FloorPlan::new(&dining_chair_facing_the_north_wall()).walk(false, Place::DiningChair, Place::Sofa);
    }
}
