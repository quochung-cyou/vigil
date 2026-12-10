//! Fixtures for the lattice tests and benchmark: the care apartment as
//! plain rectangles (copied from vigil-world's apartment.rs: its walls,
//! 0.12 m thick, between their door openings, and its furniture but the
//! walker and the dock), and a resident with and without a walker, with
//! test parameters taken from the planner design's sources (vigil-world
//! will own the real ones).
#![allow(dead_code)]

use core::f32::consts::{FRAC_PI_2, PI};
use vigil_nav::footprint::{Footprint, Part};
use vigil_nav::lattice::{Plan, SearchConfig, Segment};
use vigil_nav::models::{Gate, Holonomic2D, Holonomic2DParams, Step, Stepper, StepperParams};
use vigil_nav::obstacles::{LatticeGrid, Obstacles};
use vigil_nav::shape::{Rect, Shape};
use vigil_nav::Pose2;

pub const CELL: f32 = 0.05;
const WALL_T: f32 = 0.12;

fn deg(d: f32) -> f32 {
    d.to_radians()
}

/// A wall from `a` to `b` with door openings [offset, offset + width] along it.
fn wall(a: [f32; 2], b: [f32; 2], doors: &[(f32, f32)], out: &mut Vec<Shape>) {
    let len = (b[0] - a[0]).hypot(b[1] - a[1]);
    let at = |s: f32| [a[0] + (b[0] - a[0]) * s / len, a[1] + (b[1] - a[1]) * s / len];
    let mut s = 0.0;
    for &(o, w) in doors.iter().chain([(len, 0.0)].iter()) {
        if o > s {
            out.push(Shape::Rect(Rect::segment(at(s), at(o), WALL_T)));
        }
        s = o + w;
    }
}

fn item(c: [f32; 2], yaw: f32, size: [f32; 2]) -> Shape {
    Shape::Rect(Rect { c, yaw, half: [size[0] / 2.0, size[1] / 2.0] })
}

/// The apartment's obstacles (vigil-world apartment.rs, `build`).
pub fn apartment_shapes() -> Vec<Shape> {
    let mut s = Vec::new();
    wall([0.0, 0.0], [8.5, 0.0], &[], &mut s);
    wall([8.5, 0.0], [8.5, 2.2], &[(0.6, 1.0)], &mut s);
    wall([8.5, 2.2], [6.7, 2.2], &[], &mut s);
    wall([6.7, 2.2], [6.7, 4.0], &[], &mut s);
    wall([6.7, 4.0], [0.0, 4.0], &[], &mut s);
    wall([0.0, 4.0], [0.0, 0.0], &[], &mut s);
    wall([4.5, 0.0], [4.5, 4.0], &[(0.5, 0.9), (2.6, 0.85)], &mut s);
    wall([4.5, 2.2], [6.7, 2.2], &[], &mut s);
    s.extend([
        item([1.15, 2.75], 0.0, [2.05, 0.95]),  // bed
        item([0.32, 3.55], 0.0, [0.45, 0.4]),   // nightstand
        item([2.2, 0.55], PI, [0.8, 0.8]),      // armchair
        item([3.3, 3.72], 0.0, [1.0, 0.55]),    // wardrobe
        item([0.35, 0.35], 0.0, [0.3, 0.3]),    // floor lamp
        item([4.2, 0.3], 0.0, [0.35, 0.35]),    // plant
        item([6.35, 3.55], PI, [0.4, 0.65]),    // toilet
        item([5.2, 3.78], 0.0, [0.55, 0.42]),   // sink
        item([5.8, 1.78], 0.0, [1.6, 0.8]),     // sofa
        item([7.6, 1.6], 0.0, [0.8, 0.8]),      // table
        item([6.95, 1.6], FRAC_PI_2, [0.45, 0.45]), // dining chair
        item([8.25, 1.95], 0.0, [0.35, 0.35]),  // plant (living)
    ]);
    s
}

/// The apartment's lattice: 176 x 86 points at 0.05 m.
pub fn apartment_grid() -> LatticeGrid {
    LatticeGrid::covering([-0.15, -0.15], [8.6, 4.1], CELL)
}

pub fn apartment() -> Obstacles {
    Obstacles::new(apartment_grid(), apartment_shapes(), 0.5, 1.5)
}

/// A resident with a walker: the body's 0.22 m disc and the walker's
/// 0.6 x 0.55 m box centred 0.40 m ahead.
pub fn person() -> Footprint {
    Footprint::new(vec![Part::disc([0.0, 0.0], 0.22, 0.0), Part::rect([0.40, 0.0], 0.0, [0.30, 0.275], 0.0)]).unwrap()
}

/// A resident without one: the disc.
pub fn body() -> Footprint {
    Footprint::new(vec![Part::disc([0.0, 0.0], 0.22, 0.0)]).unwrap()
}

/// Rollator test rates: 0.375 m/s and 0.62 rad/s (the design's reference
/// rates), back and side at 0.43 of forward (Kapan 2025), the 1.62 rad/s
/// peak (Dierick 2022) as the turn cap; steps 0.35 and 0.15 m (Werner 2020),
/// back 0.15 m and side 0.10 m [D]; gated within 1.0 m or under 0.15 m [D].
/// At 0.05 m cells the 0.35 m step meets the design's half-bin (2.5°) rule
/// with points up to 0.42 m; the short steps cannot: 0.15 m needs 6° and
/// up to 0.21 m, 0.10 m sideways 8.5° (the lattice has too few points that
/// near the origin).
pub fn rollator_params() -> StepperParams {
    StepperParams {
        cell_m: CELL,
        headings: 72,
        forward_m_s: 0.375,
        back_m_s: 0.43 * 0.375,
        side_m_s: 0.43 * 0.375,
        turn_rate_rad_s: 0.62,
        turn_rate_max_rad_s: 1.62,
        steps: vec![
            Step { length_m: 0.35, min_m: 0.30, max_m: 0.42, dir_tol_rad: deg(2.5) },
            Step { length_m: 0.15, min_m: 0.10, max_m: 0.21, dir_tol_rad: deg(6.0) },
        ],
        step_turn: true,
        turn_in_place: true,
        back: Some(Step { length_m: 0.15, min_m: 0.10, max_m: 0.21, dir_tol_rad: deg(6.0) }),
        side: Some(Step { length_m: 0.10, min_m: 0.05, max_m: 0.16, dir_tol_rad: deg(8.5) }),
        shuffle: true,
        gate: Gate { radius_m: 1.0, clearance_m: 0.15 },
        straight_tol_rad: 1e-3,
        gated_max_m: f32::INFINITY,
    }
}

pub fn rollator() -> Stepper {
    Stepper::new(rollator_params()).unwrap()
}

pub fn disc_model() -> Holonomic2D {
    Holonomic2D::new(Holonomic2DParams { cell_m: CELL, speed_m_s: 0.85 * 0.375, turn_rate_rad_s: 0.62, turn_rate_max_rad_s: 1.62, turn_at_corners: false }).unwrap()
}

pub fn people_cfg() -> SearchConfig {
    SearchConfig {
        margin_m: 1e-6,
        sweep_resolution_m: 0.002,
        max_steps: 4_000_000,
        analytic_max_interval: 40,
        analytic_h_unit_s: 0.5,
        rotation_weight: 1.0,
        rotation_penalty_s: 0.0,
        switch_penalty_s: 0.5,
        smooth: true,
        smooth_max_pairs: 400,
    }
}

/// The plan's segments join end to end from `start`.
pub fn assert_continuous(plan: &Plan, start: Pose2) {
    let mut at = start;
    for (i, s) in plan.segments.iter().enumerate() {
        assert_eq!(s.from, at, "segment {i} does not begin where the last ended");
        at = s.to;
    }
}

/// The exact slack of the footprint against every shape at `pose`.
pub fn exact_slack(fp: &Footprint, obs: &Obstacles, pose: Pose2) -> f32 {
    obs.statics().iter().chain(obs.dynamic()).map(|o| fp.slack_to(pose, o)).fold(f32::INFINITY, f32::min)
}

/// The least exact slack along the plan, sampled every 5 mm and 0.2°.
pub fn min_slack_along(fp: &Footprint, obs: &Obstacles, segs: &[Segment]) -> f32 {
    let mut best = f32::INFINITY;
    for s in segs {
        let n = ((s.travel_m() / 0.005).max(s.turn_rad.abs() / deg(0.2))).ceil().max(1.0) as usize;
        for i in 0..=n {
            best = best.min(exact_slack(fp, obs, s.pose_at(i as f32 / n as f32)));
        }
    }
    best
}

/// Every number of a plan, as bits, and its expansions and shots (not its
/// steps, which count the 2D heuristic only when it was not cached).
pub fn bits(plan: &Plan) -> Vec<u32> {
    let mut v = vec![plan.cost.to_bits(), plan.duration_s.to_bits(), plan.stats.expansions, plan.stats.generated, plan.stats.shots];
    for s in &plan.segments {
        v.extend([s.kind as u32, s.from.x.to_bits(), s.from.y.to_bits(), s.from.yaw.to_bits(), s.to.x.to_bits(), s.to.y.to_bits(), s.to.yaw.to_bits()]);
        v.extend([s.turn_rad.to_bits(), s.duration_s.to_bits()]);
    }
    v
}

/// A seeded generator (splitmix64).
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * ((self.next_u64() >> 40) as f32 / (1u64 << 24) as f32)
    }
}

/// Random poses in the apartment's three rooms whose slack is at least `min_slack`.
pub fn clear_poses<M: vigil_nav::models::Model>(pl: &mut vigil_nav::lattice::Planner<M>, g: &mut Rng, n: usize, min_slack: f32) -> Vec<Pose2> {
    let rooms = [[0.1, 0.1, 4.4, 3.9], [4.6, 2.3, 6.6, 3.9], [4.6, 0.1, 8.4, 2.1]];
    let mut out = Vec::new();
    while out.len() < n {
        let r = rooms[(g.next_u64() % 3) as usize];
        let p = Pose2 { x: g.range(r[0], r[2]), y: g.range(r[1], r[3]), yaw: g.range(-PI, PI) };
        if pl.slack(p) >= min_slack {
            out.push(p);
        }
    }
    out
}

/// Seat approaches in the apartment (design §4): the standing pose S,
/// facing away from the seat, reached by backing up 0.30 m. The design puts
/// the armchair's, sofa's and dining chair's S with the body disc tangent
/// to the seat (gap 0), which a 1e-6 m margin refuses; here they stand 1 mm off.
pub fn seats() -> Vec<(&'static str, Pose2)> {
    vec![
        ("bed edge", Pose2 { x: 1.30, y: 1.95, yaw: -FRAC_PI_2 }),
        ("armchair", Pose2 { x: 2.20, y: 1.171, yaw: FRAC_PI_2 }),
        ("sofa", Pose2 { x: 5.80, y: 1.159, yaw: -FRAC_PI_2 }),
        ("dining chair", Pose2 { x: 6.95, y: 1.154, yaw: -FRAC_PI_2 }),
    ]
}
