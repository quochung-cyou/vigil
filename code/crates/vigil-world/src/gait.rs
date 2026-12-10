//! How the residents walk (#145, N-05): the walking rates and their
//! sources, the footprints a walk is checked with, and the state-lattice
//! planner (vigil-nav `lattice`) set up for people over a layout. A
//! resident with their walker is planned as their body's disc and the
//! walker's box (`Stepper`, the rollator's moves); without it, as the disc
//! (`Holonomic2D`). Every move of a plan, turns on the spot included, is
//! swept-checked against the layout's walls between their doors and its
//! furniture (`footprint::lattice_obstacles`), and the robot's disc or a
//! parked walker where they stand.
//!
//! Plans are made at the reference rates (`REFERENCE`), once per pair of
//! poses; each resident walks the same geometry at their own rates
//! (`Rates::segment_s`). So vigil-day times a walk from the same
//! segments vigil-wing walks (`walk::PoseWalk`), and the two agree.
//!
//! # The rollator gait's sources (design #145 §1)
//!
//! | Number | Value | Source |
//! |---|---|---|
//! | Walking speed with a rollator | the roster's 0.30–0.45 m/s | within Costamagna 2019 (PLoS One, PMC6353162: 10 rehab rollator users, 0.27–0.76 m/s) and Kuys 2014 (JAMDA, PubMed 24388775: care-home usual pace 0.475 m/s, 95 % CI 0.396–0.554) |
//! | Step | 0.35 m | Werner 2020 (Sensors, PMC7506931): "Step length [cm] \| 38.0 ± 9.1 \| 35.1 ± 8.9", 58 acute geriatric inpatients with a rollator |
//! | Turn rate (planning, walking) | 0.60 rad/s high fall risk, 0.64 otherwise | Dierick 2022 (Sensors, PMC8950330): 180° turn "Tturn−1 (s) \| 5.2±2.2 \| 4.9±2.5" (fallers, non-fallers), π / 5.2 s and π / 4.9 s (derived) |
//! | Turn rate cap | 1.6 rad/s (`walk::TURN_RATE_RAD_S`) | Dierick 2022, peak "ωV1max (° s−1) \| 82.0±19.0 \| 92.9±23.4", 1.62 rad/s for non-fallers |
//! | Backward speed | 0.43 × forward | Kapan 2025 (Phys Ther, PMC12206445): frail residents 3 m back in 11.81 s, 0.25 m/s, against forward (derived); "allowed to use their usual walking aids" |
//! | Unaided speed of a walker user | 0.85 × with the walker | Schülein 2017 (JNER, PMC5327552): "Both velocity and stride length increased by 1.18 fold" with the walker, 1 / 1.18 (derived) |
//! | Sitting down | back up until the seat touches the legs | MedlinePlus 000342: "Back up to your chair, bed, or toilet until the seat touches the back of your legs." |
//!
//! No source gives the rest; each is [D] where it is defined: the short
//! step, the back- and side-steps, the side-step's speed, the seat's
//! back-up, where turning-in-place moves are allowed, the lattice cell and
//! the step windows, the direction-switch penalty, the start escape, and
//! the walker's grip offset and its box (vigil-hw `walkers::WALKER`, all [D]).

use crate::footprint::lattice_obstacles;
use crate::world::{AID_AT_M, AID_AT_RAD, AID_SIZE, GRIP_OFFSET_M};
use vigil_contract::{Furniture, Layout};
use vigil_nav::footprint::{Footprint, Part};
use vigil_nav::lattice::{Goal, Plan, PlanError, Planner, SearchConfig, SegKind, Segment, StartEscape, Suffix};
use vigil_nav::models::{Gate, Holonomic2D, Holonomic2DParams, Step, Stepper, StepperParams};
use vigil_nav::obstacles::LatticeGrid;
use vigil_nav::shape::{Disc, Shape};
use vigil_nav::Pose2;

/// A standing or walking person's body on the floor: a disc about the
/// pelvis, m (the people map's inflation, vigil-wing `give_way`, and the
/// standing footprint of `pose_check`) [D].
pub const BODY_RADIUS_M: f32 = 0.22;
/// The lattice's cell, m [D: 5 cm, a few percent of a step; Dolgov 2008
/// planned at 0.5 m for a car].
pub const CELL_M: f32 = 0.05;
/// Heading bins: 5° (Dolgov 2008, "5◦ resolution for the heading θ").
pub const HEADINGS: usize = 72;
/// The rollator step, m (Werner 2020, 35.1 ± 8.9 cm).
pub const STEP_M: f32 = 0.35;
/// A short step for placing the feet, m [D: no source gives one; under
/// half a step].
pub const SHORT_STEP_M: f32 = 0.15;
/// A back-step, m [D: no source gives its length; the short step's].
pub const BACK_STEP_M: f32 = 0.15;
/// A side-step, m [D: no source gives its length].
pub const SIDE_STEP_M: f32 = 0.10;
/// Walking backward, the fraction of the forward speed (Kapan 2025, derived).
pub const BACK_RATIO: f32 = 0.43;
/// Stepping sideways, the fraction of the forward speed [D: no source; the
/// backward ratio].
pub const SIDE_RATIO: f32 = 0.43;
/// A walker user walking without it, the fraction of their speed with it
/// (Schülein 2017, 1 / 1.18, derived).
pub const UNAIDED_RATIO: f32 = 0.85;
/// Turning while walking, rad/s (Dierick 2022, derived from the mean 180°
/// turn): residents at high fall risk (fallers), and the others.
pub const TURN_HIGH_RISK_RAD_S: f32 = core::f32::consts::PI / 5.2;
pub const TURN_RAD_S: f32 = core::f32::consts::PI / 4.9;
/// Back- and side-steps and shuffles only within this of the goal, m, or
/// where the footprint's clearance is under `GATE_CLEARANCE_M` [D: design
/// Q5; a person steps about near where they mean to stop or in a tight spot].
pub const GATE_RADIUS_M: f32 = 1.0;
pub const GATE_CLEARANCE_M: f32 = 0.15;
/// A backward or sideways move made in one piece (an analytic expansion, a
/// shortcut) is at most this long, m [D: the seat's back-up and one
/// back-step more; a resident steps about near a seat or in a tight spot,
/// they do not walk backwards or sideways across a room].
pub const GATED_MAX_M: f32 = SEAT_BACK_UP_M + BACK_STEP_M;
/// Changing between walking forward, back and sideways costs this, s [D:
/// Dolgov 2008's direction-switch penalty, its value the design's].
pub const SWITCH_PENALTY_S: f32 = 0.5;
/// The last of the walk to a seat is stepped straight back into it, m [D:
/// design Q5; MedlinePlus: back up until the seat touches the legs].
pub const SEAT_BACK_UP_M: f32 = 0.30;
/// Every part of a planned person keeps at least this from everything, m
/// [D: 1 µm, so touching is allowed and f32 rounding is not contact].
pub const MARGIN_M: f32 = 1e-6;
/// A walk that starts in contact (a walker against a robot that stopped
/// beside it, or drove into it) leaves it by widen-only moves [D: at most
/// two back-steps' travel and a few turn bins over 400 poses, never more
/// than 1 µm under the start's slack, so a walk out of contact never
/// deepens it beyond f32 rounding].
pub const START_ESCAPE: StartEscape = StartEscape { max_travel_m: 0.30, max_turn_rad: 0.6, tol_m: 1e-6, max_nodes: 400 };
/// The search's budget in steps [D: about four times the slowest plan the
/// apartment benchmark measured (vigil-nav lib.rs); a plan that needs more
/// fails loudly].
pub const MAX_STEPS: u32 = 4_000_000;

/// The rates the walks' geometry is planned at: the middle of the roster's
/// walker users' speeds (0.30–0.45 m/s) and of the two turn rates [D: the
/// design's reference rates]. Each resident walks it at their own.
pub const REFERENCE: Rates = Rates { forward_m_s: 0.375, back_m_s: BACK_RATIO * 0.375, side_m_s: SIDE_RATIO * 0.375, turn_rad_s: 0.62 };

/// A person's walking rates: forward, backward and sideways, m/s, and turning, rad/s.
#[derive(Clone, Copy, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Rates {
    pub forward_m_s: f32,
    pub back_m_s: f32,
    pub side_m_s: f32,
    pub turn_rad_s: f32,
}

impl Rates {
    /// A resident walking at `speed_m_s` (their profile's speed with the
    /// walker, or their own without one): forward at it, back and sideways
    /// at their fractions of it, turning at the rate for their fall risk.
    pub fn new(speed_m_s: f32, high_fall_risk: bool) -> Rates {
        let turn_rad_s = if high_fall_risk { TURN_HIGH_RISK_RAD_S } else { TURN_RAD_S };
        Rates { forward_m_s: speed_m_s, back_m_s: BACK_RATIO * speed_m_s, side_m_s: SIDE_RATIO * speed_m_s, turn_rad_s }
    }

    /// The same person without their walker (`UNAIDED_RATIO`).
    pub fn unaided(self) -> Rates {
        Rates { forward_m_s: UNAIDED_RATIO * self.forward_m_s, back_m_s: UNAIDED_RATIO * self.back_m_s, side_m_s: UNAIDED_RATIO * self.side_m_s, ..self }
    }

    /// How long `seg` takes at these rates, s: its travel at its kind's
    /// speed, a turn on the spot at the turn rate, a step-turn the slower of the two.
    pub fn segment_s(&self, seg: &Segment) -> f32 {
        let travel = seg.travel_m();
        let turn = seg.turn_rad.abs() / self.turn_rad_s;
        match seg.kind {
            SegKind::Rotate => turn,
            SegKind::Forward => travel / self.forward_m_s,
            SegKind::Back => travel / self.back_m_s,
            SegKind::Side => travel / self.side_m_s,
            SegKind::StepTurn => (travel / self.forward_m_s).max(turn),
        }
    }

    /// The whole of `segs` at these rates, s.
    pub fn duration_s(&self, segs: &[Segment]) -> f32 {
        segs.iter().map(|s| self.segment_s(s)).sum()
    }
}

/// A resident with their walker: the body's disc and the walker's box
/// (`AID_SIZE`) centred `GRIP_OFFSET_M` ahead, the box the World, the
/// render's site map item and the night check use.
pub fn with_walker() -> Footprint {
    Footprint::new(vec![Part::disc([0.0, 0.0], BODY_RADIUS_M, 0.0), Part::rect([GRIP_OFFSET_M, 0.0], 0.0, [AID_SIZE[0] / 2.0, AID_SIZE[1] / 2.0], 0.0)])
        .expect("the walker user's footprint")
}

/// A resident without one: the body's disc.
pub fn body() -> Footprint {
    Footprint::new(vec![Part::disc([0.0, 0.0], BODY_RADIUS_M, 0.0)]).expect("the body's footprint")
}

/// The rollator's moves at the reference rates (design §2): a step and a
/// short step along each 5° heading, each also turning one bin, turns on
/// the spot by one bin; and, gated (`GATE_RADIUS_M`, `GATE_CLEARANCE_M`), a
/// back-step, side-steps and shuffles. Each step snaps to the lattice point
/// nearest its direction within its window [D: the 0.35 m step within half
/// a bin, 2.5°; the short steps cannot meet that at 5 cm cells, so within
/// 6° (back, short) and 8.5° (side), vigil-nav `models::Step`]. The turn
/// rate's cap is `walk::TURN_RATE_RAD_S`.
pub fn rollator() -> Stepper {
    let r = REFERENCE;
    let deg = |d: f32| d.to_radians();
    let short = Step { length_m: SHORT_STEP_M, min_m: 0.10, max_m: 0.21, dir_tol_rad: deg(6.0) };
    Stepper::new(StepperParams {
        cell_m: CELL_M,
        headings: HEADINGS,
        forward_m_s: r.forward_m_s,
        back_m_s: r.back_m_s,
        side_m_s: r.side_m_s,
        turn_rate_rad_s: r.turn_rad_s,
        turn_rate_max_rad_s: crate::walk::TURN_RATE_RAD_S,
        steps: vec![Step { length_m: STEP_M, min_m: 0.30, max_m: 0.42, dir_tol_rad: deg(2.5) }, short],
        step_turn: true,
        turn_in_place: true,
        back: Some(Step { length_m: BACK_STEP_M, ..short }),
        side: Some(Step { length_m: SIDE_STEP_M, min_m: 0.05, max_m: 0.16, dir_tol_rad: deg(8.5) }),
        shuffle: true,
        gate: Gate { radius_m: GATE_RADIUS_M, clearance_m: GATE_CLEARANCE_M },
        straight_tol_rad: AID_AT_RAD,
        gated_max_m: GATED_MAX_M,
    })
    .expect("the rollator model")
}

/// A person on foot without a walker, at the reference rates: the disc's
/// grid moves, turning on the spot at each corner to face the way ahead
/// (design §3).
pub fn on_foot() -> Holonomic2D {
    Holonomic2D::new(Holonomic2DParams {
        cell_m: CELL_M,
        speed_m_s: REFERENCE.forward_m_s,
        turn_rate_rad_s: REFERENCE.turn_rad_s,
        turn_rate_max_rad_s: crate::walk::TURN_RATE_RAD_S,
        turn_at_corners: true,
    })
    .expect("the on-foot model")
}

/// The people's search parameters (design §2): 1 µm margin, swept to 2 mm,
/// an analytic expansion at least every 40 expansions, smoothed.
pub fn search_config() -> SearchConfig {
    SearchConfig {
        margin_m: MARGIN_M,
        sweep_resolution_m: 0.002,
        max_steps: MAX_STEPS,
        analytic_max_interval: 40,
        analytic_h_unit_s: 0.5,
        rotation_weight: 1.0,
        rotation_penalty_s: 0.0,
        switch_penalty_s: SWITCH_PENALTY_S,
        smooth: true,
        smooth_max_pairs: 400,
    }
}

/// The lattice over `layout`'s walls, and 0.15 m beyond them.
pub fn lattice_grid(layout: &Layout) -> LatticeGrid {
    let (lo, hi) = crate::apartment::walls_extent(layout);
    LatticeGrid::covering([lo[0] - 0.15, lo[1] - 0.15], [hi[0] + 0.15, hi[1] + 0.15], CELL_M)
}

/// The robot's base where it stands, as an obstacle for people (vigil-hw base radius).
pub fn robot_disc(at: [f32; 2]) -> Shape {
    Shape::Disc(Disc { c: at, r: vigil_hw::RobotDesign::DEFAULT.base_radius as f32 })
}

/// A walker standing at `w`, as an obstacle for someone without it.
pub fn walker_box(w: Pose2) -> Shape {
    Shape::Rect(crate::footprint::aid_rect(w))
}

/// Where a walk goes: a pose, and whether its end is a seat backed into
/// (the walker user's last `SEAT_BACK_UP_M`, straight back).
#[derive(Clone, Copy, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct WalkGoal {
    pub pose: Pose2,
    pub back_up: bool,
}

impl WalkGoal {
    /// The planner's goal: the pose to within `AID_AT_M` and `AID_AT_RAD`;
    /// with the walker, a seat's last `SEAT_BACK_UP_M` straight back.
    fn lattice(&self, with_walker: bool) -> Goal {
        let g = Goal::new(self.pose, AID_AT_M, AID_AT_RAD);
        if with_walker && self.back_up {
            g.with_suffix(Suffix::BackUp(SEAT_BACK_UP_M))
        } else {
            g
        }
    }

    /// Where a walker user's back-up into the seat starts (vigil-nav
    /// `Goal::target`, the pose the search aims for): `SEAT_BACK_UP_M`
    /// ahead of the pose, facing its way. None without a back-up.
    pub fn back_up_start(&self) -> Option<Pose2> {
        self.back_up.then(|| self.lattice(true).target())
    }
}

/// Why a walk could not be planned: the planner's reason, and the walk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkError {
    pub error: PlanError,
    pub start: Pose2,
    pub goal: WalkGoal,
    pub with_walker: bool,
}

impl std::fmt::Display for WalkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (s, g) = (self.start, self.goal.pose);
        write!(
            f,
            "no walk {} from ({:.3}, {:.3}, {:.3}) to ({:.3}, {:.3}, {:.3}){}: {:?}",
            if self.with_walker { "with the walker" } else { "on foot" },
            s.x,
            s.y,
            s.yaw,
            g.x,
            g.y,
            g.yaw,
            if self.goal.back_up { " backing up" } else { "" },
            self.error
        )
    }
}

/// The people's planner over one layout, in its frame: the rollator's
/// (`new`; an apartment) and the on-foot model's, each with the layout's
/// obstacles, their memory reused from plan to plan. A plan depends only on
/// its start, goal and the shapes where they stand (the search is
/// deterministic and caches nothing that changes its answer).
pub struct WalkPlanner {
    walker: Option<Planner<Stepper>>,
    foot: Planner<Holonomic2D>,
    walker_dynamic: Vec<Shape>,
    foot_dynamic: Vec<Shape>,
}

impl WalkPlanner {
    /// Over `layout`'s walls between their doors and its furniture, with
    /// the walker and on foot (about 20 MB for an apartment).
    pub fn new(layout: &Layout) -> WalkPlanner {
        WalkPlanner::build(layout, true)
    }

    /// On foot only (a wing: its corridors and shared rooms).
    pub fn on_foot(layout: &Layout) -> WalkPlanner {
        WalkPlanner::build(layout, false)
    }

    fn build(layout: &Layout, walker: bool) -> WalkPlanner {
        let obs = lattice_obstacles(layout, lattice_grid(layout));
        let walker = walker.then(|| {
            let mut p = Planner::new(rollator(), with_walker(), obs.clone(), search_config()).expect("the walker planner");
            p.set_start_escape(Some(START_ESCAPE));
            p
        });
        let mut foot = Planner::new(on_foot(), body(), obs, search_config()).expect("the on-foot planner");
        foot.set_start_escape(Some(START_ESCAPE));
        WalkPlanner { walker, foot, walker_dynamic: Vec::new(), foot_dynamic: Vec::new() }
    }

    fn walker_planner(&mut self) -> &mut Planner<Stepper> {
        self.walker.as_mut().expect("a walk with the walker on an on-foot planner (WalkPlanner::on_foot)")
    }

    /// Plan and measure among `dynamic` from now on (the planner's caches
    /// stay while they are the same shapes).
    fn among(&mut self, with_walker: bool, dynamic: &[Shape]) {
        if with_walker && self.walker_dynamic != dynamic {
            self.walker_dynamic = dynamic.to_vec();
            self.walker_planner().set_dynamic(dynamic.to_vec());
        } else if !with_walker && self.foot_dynamic != dynamic {
            self.foot_dynamic = dynamic.to_vec();
            self.foot.set_dynamic(dynamic.to_vec());
        }
    }

    /// The walk from `start` to `goal`, with the walker on the grips or
    /// without, around `dynamic` (the robot's disc, a parked walker).
    pub fn plan(&mut self, start: Pose2, goal: WalkGoal, with_walker: bool, dynamic: &[Shape]) -> Result<Plan, WalkError> {
        self.among(with_walker, dynamic);
        let g = goal.lattice(with_walker);
        let r = if with_walker {
            self.walker_planner().plan(start, g)
        } else {
            self.foot.plan(start, g)
        };
        r.map_err(|error| WalkError { error, start, goal, with_walker })
    }

    /// The footprint's slack at `pose` (the walker user's with it, or the
    /// body's) among `dynamic`, m.
    pub fn slack_among(&mut self, pose: Pose2, with_walker: bool, dynamic: &[Shape]) -> f32 {
        self.among(with_walker, dynamic);
        if with_walker {
            self.walker_planner().slack(pose)
        } else {
            self.foot.slack(pose)
        }
    }
}

/// Between the body's disc and the seat it stands with its back to, m [D:
/// 1 mm, as near touching as the planner's margin allows (vigil-nav's
/// seat fixtures stand 1 mm off for the same reason)].
pub const SEAT_GAP_M: f32 = 1e-3;

/// The standing pose S for sitting down on `seat`, in its layout's frame
/// (design §4): back to the seat, the body's disc `SEAT_GAP_M` off the
/// seat's front edge, facing away from it.
pub fn seat_front_pose(seat: &Furniture) -> Pose2 {
    let face = seat.seat_facing_rad();
    let out = seat.size_m[1] / 2.0 + BODY_RADIUS_M + SEAT_GAP_M;
    Pose2 { x: seat.position[0] + out * face.cos(), y: seat.position[1] + out * face.sin(), yaw: vigil_nav::geom::wrap(face) }
}

/// The standing pose S beside `seat` (one tucked under its table, sat on
/// sideways): back to the seat's `side` (+1 its left, −1 its right, seen
/// sitting on it), the body's disc `SEAT_GAP_M` off that side, its centre
/// `along_m` from the side's middle toward the seat's front.
pub fn seat_side_pose(seat: &Furniture, side: f32, along_m: f32) -> Pose2 {
    let face = seat.seat_facing_rad();
    let left = face + side * core::f32::consts::FRAC_PI_2;
    let out = seat.size_m[0] / 2.0 + BODY_RADIUS_M + SEAT_GAP_M;
    let (x, y) = (seat.position[0] + out * left.cos() + along_m * face.cos(), seat.position[1] + out * left.sin() + along_m * face.sin());
    Pose2 { x, y, yaw: vigil_nav::geom::wrap(left) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every heading has its moves within their limits, and none is faster
    /// than the reference rates; the turn rates and ratios are the sources'.
    #[test]
    fn the_rollator_has_every_move_at_every_heading_within_its_rates() {
        use vigil_nav::models::Model;
        let m = rollator();
        assert_eq!(m.headings().len(), 72);
        for k in 0..72 {
            let p = m.primitives(k);
            assert!(p.iter().any(|q| q.kind == SegKind::Back) && p.iter().filter(|q| q.kind == SegKind::Side && q.gated).count() >= 2, "heading {k}");
            for q in p {
                let len = (q.d[0] as f32).hypot(q.d[1] as f32) * CELL_M;
                assert!(q.duration_s * REFERENCE.forward_m_s >= len - 1e-6, "heading {k}: {q:?}");
            }
        }
        assert!((TURN_HIGH_RISK_RAD_S - 0.604).abs() < 1e-3 && (TURN_RAD_S - 0.641).abs() < 1e-3);
        assert!(TURN_RAD_S < crate::walk::TURN_RATE_RAD_S);
        let r = Rates::new(0.4, true);
        let seg = |kind, d: f32, turn: f32| Segment { kind, from: Pose2::default(), to: Pose2 { x: d, y: 0.0, yaw: turn }, turn_rad: turn, duration_s: 0.0 };
        assert!((r.segment_s(&seg(SegKind::Forward, 0.4, 0.0)) - 1.0).abs() < 1e-6);
        assert!((r.segment_s(&seg(SegKind::Back, 0.172, 0.0)) - 1.0).abs() < 1e-5);
        assert!((r.segment_s(&seg(SegKind::Rotate, 0.0, -TURN_HIGH_RISK_RAD_S)) - 1.0).abs() < 1e-6);
        assert!((r.unaided().segment_s(&seg(SegKind::Forward, 0.34, 0.0)) - 1.0).abs() < 1e-5);
    }

    /// Every number of a plan, as bits.
    fn bits(plan: &Plan) -> Vec<u32> {
        let mut v = vec![plan.cost.to_bits(), plan.duration_s.to_bits(), plan.stats.expansions];
        for s in &plan.segments {
            v.extend([s.kind as u32, s.from.x.to_bits(), s.from.y.to_bits(), s.from.yaw.to_bits(), s.to.x.to_bits(), s.to.y.to_bits(), s.to.yaw.to_bits(), s.turn_rad.to_bits()]);
        }
        v
    }

    /// The walk from the bed to the toilet with the walker, round the docked
    /// robot: it begins at the bed's standing pose, ends backing 0.30 m
    /// straight onto the toilet's standing pose, and no point of the body or
    /// the walker comes into anything (every 5 mm and 0.2°). The same walk
    /// after other plans on the same planner, and on a fresh one, is the
    /// same plan bit for bit. On foot, the same: it ends turned to face the
    /// way, and a walker parked in its way is walked round.
    #[test]
    fn a_walk_to_the_toilet_backs_onto_it_clear_and_repeats_bit_for_bit() {
        use vigil_nav::geom::wrap;
        let apt = crate::apartment::build();
        let p = apt.places;
        let toilet = apt.layout.furniture.iter().find(|f| f.id == "toilet").unwrap();
        let (bed, s) = (Pose2 { x: p.standing_at_bed[0], y: p.standing_at_bed[1], yaw: -core::f32::consts::FRAC_PI_2 }, seat_front_pose(toilet));
        let robot = [robot_disc([p.robot_dock.x, p.robot_dock.y])];
        let obs: Vec<Shape> = crate::footprint::obstacles(&apt.layout).into_iter().map(Shape::Rect).chain(robot).collect();
        let least = |fp: &Footprint, plan: &Plan, obs: &[Shape]| {
            let mut m = f32::INFINITY;
            for seg in &plan.segments {
                let n = ((seg.travel_m() / 0.005).max(seg.turn_rad.abs() / 0.2f32.to_radians())).ceil().max(1.0) as usize;
                for i in 0..=n {
                    let q = seg.pose_at(i as f32 / n as f32);
                    m = obs.iter().map(|o| fp.slack_to(q, o)).fold(m, f32::min);
                }
            }
            m
        };
        let mut pl = WalkPlanner::new(&apt.layout);
        let goal = WalkGoal { pose: s, back_up: true };
        let first = pl.plan(bed, goal, true, &robot).unwrap();
        assert_eq!(first.segments[0].from, bed);
        let last = first.segments.last().unwrap();
        assert!(last.kind == SegKind::Back && (last.travel_m() - SEAT_BACK_UP_M).abs() < 1e-4 && last.turn_rad == 0.0);
        assert!((last.to.x - s.x).hypot(last.to.y - s.y) <= AID_AT_M && wrap(last.to.yaw - s.yaw).abs() <= AID_AT_RAD);
        let walk_least = least(&with_walker(), &first, &obs);
        assert!(walk_least >= 0.0, "{walk_least}");
        let _ = pl.plan(s, WalkGoal { pose: bed, back_up: true }, true, &robot).unwrap();
        let _ = pl.plan(bed, goal, false, &robot).unwrap();
        let again = pl.plan(bed, goal, true, &robot).unwrap();
        let fresh = WalkPlanner::new(&apt.layout).plan(bed, goal, true, &robot).unwrap();
        assert_eq!(bits(&first), bits(&again));
        assert_eq!(bits(&first), bits(&fresh));
        // On foot: turned to face the way at the end, round a walker parked on the way.
        let walker = walker_box(Pose2 { x: 3.0, y: 2.0, yaw: 0.3 });
        let on_foot = pl.plan(bed, WalkGoal { pose: s, back_up: false }, false, &[robot[0], walker]).unwrap();
        let end = on_foot.segments.last().unwrap();
        assert_eq!((end.kind, end.to.yaw), (SegKind::Rotate, s.yaw));
        let mut with_it = obs.clone();
        with_it.push(walker);
        let body_least = least(&body(), &on_foot, &with_it);
        assert!(body_least >= 0.0, "{body_least}");
        println!("bed -> toilet with the walker: {} segments, {:.1} s, {} expansions; on foot {} segments, {:.1} s", first.segments.len(), first.duration_s, first.stats.expansions, on_foot.segments.len(), on_foot.duration_s);
    }

    /// The seat poses: the body's disc touches the seat's front (or side) and
    /// faces away from it.
    #[test]
    fn a_seats_standing_pose_touches_its_front_facing_away() {
        let apt = crate::apartment::build();
        for id in ["armchair", "sofa", "toilet"] {
            let f = apt.layout.furniture.iter().find(|f| f.id == id).unwrap();
            let s = seat_front_pose(f);
            let gap = crate::footprint::furniture_rect(f).disc_gap([s.x, s.y], BODY_RADIUS_M);
            assert!((gap - SEAT_GAP_M).abs() < 1e-5, "{id}: {gap}");
            assert!(vigil_nav::geom::wrap(s.yaw - f.seat_facing_rad()).abs() < 1e-6);
        }
        let chair = apt.layout.furniture.iter().find(|f| f.id == "dining-chair").unwrap();
        for side in [1.0, -1.0] {
            let s = seat_side_pose(chair, side, 0.0);
            assert!((crate::footprint::furniture_rect(chair).disc_gap([s.x, s.y], BODY_RADIUS_M) - SEAT_GAP_M).abs() < 1e-5);
        }
    }
}
