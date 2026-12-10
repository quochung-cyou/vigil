//! The state-lattice motion planner: one search core and one exact
//! collision checker for any footprint (`footprint`) and motion model
//! (`models`), after Nav2 Smac's lattice planner (Apache-2.0; the algorithm
//! is ported, no code), with Hybrid-A*'s two heuristics and analytic
//! expansion (Dolgov, Thrun, Montemerlo & Diebel 2008) on a lattice that
//! is resolution complete (Pivtoraiko & Kelly 2005).
//!
//! - States are integers (ix, iy, k) on the obstacles' `LatticeGrid` and
//!   the model's heading bins. Cost is time (plus optional rotation and
//!   direction-switch penalties); ties break on (f, h, state index), so the
//!   search is deterministic. No wall time is read: budgets count steps.
//! - Heuristic: the max of a 2D Dijkstra over lattice points where the
//!   footprint's inscribed disc could be clear (admissible and consistent,
//!   see `search.rs`) and the free-space bound max(distance / v_max,
//!   heading change / ω_max).
//! - Analytic expansion every N expansions (N falling with h): rotate,
//!   translate, rotate (forward or back), or turn then step, or step then
//!   turn, swept-checked, ending exactly on the goal.
//! - Every motion, turns in place included, is checked exactly by Lipschitz
//!   subdivision (`sweep.rs`): a "clear" is a proof that no point of the
//!   footprint comes nearer any obstacle than its margin.
//! - The path is smoothed by merging runs of the same move, then greedy
//!   farthest-first shortcuts, each swept-checked and cheaper.

mod search;
mod sweep;

pub use search::{Planner, Stats};
pub use sweep::Checker;

use crate::geom::{wrap, Pose2};

/// What a segment of a plan is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum SegKind {
    /// Turning in place.
    Rotate,
    /// Walking or driving ahead (a step, a forward shuffle).
    Forward,
    /// Stepping or driving backwards.
    Back,
    /// Stepping sideways.
    Side,
    /// A step with a turn.
    StepTurn,
}

impl SegKind {
    /// The walking direction class (forward 1, back 2, side 3), 0 for turning in place.
    pub(crate) fn class(self) -> u8 {
        match self {
            SegKind::Rotate => 0,
            SegKind::Forward | SegKind::StepTurn => 1,
            SegKind::Back => 2,
            SegKind::Side => 3,
        }
    }
}

/// One motion of a plan: x, y and yaw move linearly from `from` to `to`
/// (yaw by `turn_rad`, signed) over `duration_s`. This is the motion the
/// swept check proved clear, so a follower must execute exactly it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Segment {
    pub kind: SegKind,
    pub from: Pose2,
    pub to: Pose2,
    pub turn_rad: f32,
    pub duration_s: f32,
}

impl Segment {
    /// The pose a fraction `s` of the way (0 → `from`, 1 → `to`, exactly).
    pub fn pose_at(&self, s: f32) -> Pose2 {
        if s <= 0.0 {
            return self.from;
        }
        if s >= 1.0 {
            return self.to;
        }
        Pose2 { x: self.from.x + s * (self.to.x - self.from.x), y: self.from.y + s * (self.to.y - self.from.y), yaw: wrap(self.from.yaw + s * self.turn_rad) }
    }

    /// How far its origin travels, m.
    pub fn travel_m(&self) -> f32 {
        (self.to.x - self.from.x).hypot(self.to.y - self.from.y)
    }
}

/// What follows the search's end pose to reach the goal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Suffix {
    None,
    /// Back up the last `b` m into the goal (a seat: plan to the pose `b`
    /// ahead of it, facing the same way, then step straight back).
    BackUp(f32),
}

/// A goal pose, the tolerances within which a lattice state reaches it
/// (analytic expansion reaches it exactly), and a suffix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goal {
    pub pose: Pose2,
    pub pos_tol_m: f32,
    pub yaw_tol_rad: f32,
    pub suffix: Suffix,
}

impl Goal {
    /// The pose, to within `pos_tol_m` and `yaw_tol_rad`.
    pub fn new(pose: Pose2, pos_tol_m: f32, yaw_tol_rad: f32) -> Goal {
        Goal { pose, pos_tol_m, yaw_tol_rad, suffix: Suffix::None }
    }

    pub fn with_suffix(self, suffix: Suffix) -> Goal {
        Goal { suffix, ..self }
    }

    /// The suffix's travel along the goal's heading, m (negative backwards).
    pub fn suffix_along_m(&self) -> f32 {
        match self.suffix {
            Suffix::None => 0.0,
            Suffix::BackUp(b) => -b,
        }
    }

    /// The pose the search aims for: the goal, less the suffix.
    pub fn target(&self) -> Pose2 {
        let a = self.suffix_along_m();
        let (s, c) = self.pose.yaw.sin_cos();
        if a == 0.0 {
            self.pose
        } else {
            Pose2 { x: self.pose.x - a * c, y: self.pose.y - a * s, yaw: self.pose.yaw }
        }
    }
}

/// The search's parameters (all from the caller).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SearchConfig {
    /// Every part's slack (its gap less its own margin) must be at least
    /// this, m (people: 1e-6).
    pub margin_m: f32,
    /// The swept check bisects until no footprint point moves more than
    /// this within an interval, m; an interval still unproven there is contact.
    pub sweep_resolution_m: f32,
    /// The whole search's budget, in steps (`Stats::steps`).
    pub max_steps: u32,
    /// Analytic expansion every N expansions, N = clamp(⌊h / analytic_h_unit_s⌋, 1, analytic_max_interval).
    pub analytic_max_interval: u32,
    pub analytic_h_unit_s: f32,
    /// A turn in place costs its time × this (≥ 1): above 1, smaller turns.
    pub rotation_weight: f32,
    /// Added once per run of turns in place, s (as Nav2's rotation_penalty): fewer turns.
    pub rotation_penalty_s: f32,
    /// Added when the walking direction changes (forward, back, side), s.
    pub switch_penalty_s: f32,
    /// Merge runs of the same move, then shortcut.
    pub smooth: bool,
    /// At most this many shortcut pairs tried.
    pub smooth_max_pairs: u32,
}

/// Which pose of a goal (`PlanError::GoalInCollision`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalPose {
    /// The goal pose, when it has no suffix.
    Goal,
    /// The suffix's start: the pose the search aims for (the pose a seat's
    /// back-up starts from).
    SuffixStart,
    /// The suffix's end: the goal pose, when it has a suffix.
    SuffixEnd,
}

/// How a start in contact may be left (`Planner::set_start_escape`): a
/// chain of the model's own moves, made from the start pose in its own
/// frame, each one swept so that no point of it has a slack more than
/// `tol_m` under the slack it began at, and each ending wider, until the
/// slack reaches the margin. All bounds are the caller's [D].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StartEscape {
    /// At most this much travel of the body's origin over the chain, m.
    pub max_travel_m: f32,
    /// At most this much turning over the chain, rad.
    pub max_turn_rad: f32,
    /// How far under its starting slack a move may dip, m (also the
    /// resolution its sweep is checked to).
    pub tol_m: f32,
    /// At most this many chain poses explored.
    pub max_nodes: u32,
}

/// Why no plan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlanError {
    /// A parameter is out of range or the inputs disagree (footprint,
    /// model, obstacles), with what.
    BadInput(&'static str),
    StartOutside,
    GoalOutside,
    /// The start pose is in contact (its slack `slack_m` below the margin),
    /// and no escape cleared it: `best_m` is the best slack an escape
    /// reached (`slack_m` when there was none to try).
    StartInCollision { slack_m: f32, best_m: f32 },
    /// A pose of the goal is in contact: which one, and its slack.
    GoalInCollision { slack_m: f32, at: GoalPose },
    /// The model cannot make the suffix's move.
    SuffixNotAllowed,
    /// The suffix's straight move is not clear.
    SuffixBlocked,
    /// Every reachable state was expanded: there is no path at this resolution.
    NoPath { expansions: u32 },
    /// The search ran out of steps before deciding.
    BudgetExhausted { steps: u32 },
}

/// A plan: segments end to end from the start to the goal.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub segments: Vec<Segment>,
    /// Time plus penalties (what the search minimised).
    pub cost: f32,
    pub duration_s: f32,
    pub stats: Stats,
}

/// The cost context a move is priced in: whether the last move turned in
/// place, and the last walking direction class.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Ctx {
    pub last_rot: bool,
    pub class: u8,
}

/// A move's cost after `ctx`, and `ctx` moved past it.
pub(crate) fn seg_cost(cfg: &SearchConfig, ctx: &mut Ctx, kind: SegKind, duration_s: f32) -> f32 {
    let rot = kind == SegKind::Rotate;
    let mut c = if rot { duration_s * cfg.rotation_weight } else { duration_s };
    if rot && !ctx.last_rot {
        c += cfg.rotation_penalty_s;
    }
    if !rot {
        let cl = kind.class();
        if ctx.class != 0 && cl != ctx.class {
            c += cfg.switch_penalty_s;
        }
        ctx.class = cl;
    }
    ctx.last_rot = rot;
    c
}

/// The cost of `segs` from `ctx`.
pub(crate) fn path_cost(cfg: &SearchConfig, ctx: &mut Ctx, segs: &[Segment]) -> f32 {
    segs.iter().map(|s| seg_cost(cfg, ctx, s.kind, s.duration_s)).sum()
}
