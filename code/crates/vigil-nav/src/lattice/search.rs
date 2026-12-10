//! The lattice search: A* over (ix, iy, k), within a budget of steps.
//!
//! **The 2D heuristic is admissible and consistent.** Let R = the
//! footprint's block reach + margin: wherever the footprint is clear, the
//! clearance field at its origin is at least R (its inscribed disc is
//! clear). The Dijkstra runs over the 8-connected lattice points whose field
//! is at least R − (½ + ½√2)·cell, seeded with 0 at the points within
//! max(pos_tol, cell/√2) of the target. A lattice move from A to B moves the
//! origin straight from A to B; the 8-connected digital line from A to B
//! stays within cell/2 of that segment, so it uses only such points, and its
//! length is the octile distance, at most |AB| / cos(π/8). An analytic
//! expansion moves the origin straight to the target; the digital line to
//! the lattice point nearest the target stays within (½ + ½√2)·cell of it
//! and is at most cell/√2 longer. So L2 = max(0, D·cos(π/8) − cell/√2) (D
//! the Dijkstra distance) never exceeds the length the origin travels in
//! any completion, and L2(A) ≤ |AB| + L2(B) along every lattice move; so
//! does the free-space Lf = max(0, |p − g| − pos_tol). The time bound: let
//! c be the most any translating primitive turns per metre (one heading bin
//! over the shortest step; 0 if none turns). Every move lasts at
//! least φ(travel, |turn|) = travel / v_max + max(0, |turn| − c·travel) /
//! ω_max (checked when the planner is built: translating moves last at
//! least travel / v_max, turns in place |turn| / ω_max), and so does every
//! analytic expansion. φ is subadditive, and so is ψ(L, Θ) = min over L' ≥ L
//! of φ(L', Θ), which is monotone in both. A completion travels at least
//! L = max(L2, Lf) and turns at least Θ = max(0, |Δθ| − yaw_tol), so h =
//! ψ(L, Θ) never exceeds its time, and h(A) ≤ ψ(|AB| + L(B), |turn| + Θ(B))
//! ≤ cost(A→B) + h(B): admissible and consistent. Rotation weights ≥ 1 and
//! penalties ≥ 0 only add cost. (The penalties depend on the previous move,
//! which the state does not hold: as in Dolgov 2008 and Nav2, the search is
//! then not strictly optimal, but it stays complete and deterministic.)

use super::sweep::Checker;
use super::{path_cost, seg_cost, Ctx, Goal, GoalPose, Plan, PlanError, SearchConfig, SegKind, Segment, StartEscape};
use crate::footprint::Footprint;
use crate::geom::{dist, wrap, Pose2};
use crate::models::Model;
use crate::obstacles::Obstacles;
use crate::shape::Shape;
use core::f32::consts::{FRAC_1_SQRT_2, PI, SQRT_2};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

const PRIM_MASK: u16 = 0xFF;
const CLOSED: u16 = 1 << 8;
const LAST_ROT: u16 = 1 << 9;
const CLASS_SHIFT: u16 = 10;
const SEED: u16 = 1 << 12;
/// cos(π/8): the octile distance times this never exceeds the Euclidean.
const COS_PI_8: f32 = 0.923_879_5;

/// A primitive with what the search derives from it.
#[derive(Clone, Copy, Debug)]
struct Prim {
    d: [i32; 2],
    to_k: u32,
    kind: SegKind,
    duration: f32,
    turn: f32,
    travel: f32,
    lip: f32,
    gated: bool,
}

/// What a search did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// Steps used (the budget's unit): one per node taken off either open
    /// list, per seeding, per shortcut pair tried.
    pub steps: u32,
    /// Lattice states expanded.
    pub expansions: u32,
    /// Lattice points settled by the 2D heuristic (0 when it was cached).
    pub heuristic_cells: u32,
    /// Successors that passed their swept checks.
    pub generated: u32,
    pub slack_evals: u64,
    /// Analytic and shortcut connections swept-checked.
    pub shots: u32,
    pub smooth_pairs: u32,
    /// The plan's first this many segments are a start escape
    /// (`Planner::set_start_escape`), and the escape explored this many poses.
    pub escape_segments: u32,
    pub escape_nodes: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Heuristic,
    Seed,
    Search,
    Smooth,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct H2dKey {
    x: u32,
    y: u32,
    tol: u32,
    epoch: u64,
}

#[derive(Clone, Debug)]
struct Run {
    /// The start and target as the search sees them (heading 0 when the
    /// model is heading-free), and as given.
    start: Pose2,
    start_given: Pose2,
    start_slack: f32,
    target: Pose2,
    goal: Goal,
    /// Per heading bin, the turn left to the target's heading beyond the
    /// tolerance, rad (0 when heading-free).
    turn_left: Vec<f32>,
    suffix: Option<Segment>,
    phase: Phase,
    seeds: Vec<Vec<Segment>>,
    since_shot: u32,
    stats: Stats,
    evals_at_start: u64,
    h2d_key: H2dKey,
    path: Vec<Segment>,
    sm_i: usize,
    sm_j: usize,
    sm_gate: Option<bool>,
    /// The start escape's segments, before the search's start.
    escape: Vec<Segment>,
}

enum Expand {
    Found(Vec<Segment>),
    Continue,
    Exhausted,
}

/// The planner: a model, a footprint and the obstacles it owns, and the
/// memory of one search over its lattice, reused from search to search.
pub struct Planner<M: Model> {
    model: M,
    fp: Footprint,
    obs: Obstacles,
    cfg: SearchConfig,
    nk: usize,
    table: Vec<Vec<Prim>>,
    /// The most any translating primitive turns per metre (c).
    turn_per_m: f32,
    query: f32,
    pass_min: Option<f32>,
    stamp: Vec<u32>,
    g: Vec<f32>,
    parent: Vec<u32>,
    info: Vec<u16>,
    slack: Vec<f32>,
    slack_epoch: Option<u64>,
    gen: u32,
    heap: BinaryHeap<Reverse<(u32, u32, u32)>>,
    h2d: Vec<f32>,
    h2d_done: Vec<bool>,
    /// Per lattice point, the travel bound L = max(L2, Lf) to the target
    /// the 2D heuristic was built for (∞ where the Dijkstra did not reach).
    travel: Vec<f32>,
    heap2d: BinaryHeap<Reverse<(u32, u32)>>,
    h2d_key: Option<H2dKey>,
    checker: Checker,
    run: Option<Run>,
    escape: Option<StartEscape>,
}

/// A key that orders f32 values (negative ones too) as their unsigned bits.
fn order_key(v: f32) -> u32 {
    let b = v.to_bits();
    if b >> 31 == 1 {
        !b
    } else {
        b | 1 << 31
    }
}

fn finite(v: &[f32]) -> bool {
    v.iter().all(|x| x.is_finite())
}

impl<M: Model> Planner<M> {
    /// A planner for `model` and `fp` over `obs` (whose lattice grid the
    /// search uses; its cell must be the model's).
    pub fn new(model: M, fp: Footprint, obs: Obstacles, cfg: SearchConfig) -> Result<Planner<M>, PlanError> {
        let c = &cfg;
        if !(finite(&[c.margin_m, c.sweep_resolution_m, c.analytic_h_unit_s, c.rotation_weight, c.rotation_penalty_s, c.switch_penalty_s])
            && c.margin_m >= 0.0
            && c.sweep_resolution_m > 0.0
            && c.max_steps > 0
            && c.rotation_weight >= 1.0
            && c.rotation_penalty_s >= 0.0
            && c.switch_penalty_s >= 0.0)
        {
            return Err(PlanError::BadInput("search config out of range (margin >= 0, resolution > 0, weights >= 1, penalties >= 0)"));
        }
        let grid = *obs.grid();
        let cell = grid.cell_m;
        if (model.cell_m() - cell).abs() > 1e-6 * cell || grid.is_empty() {
            return Err(PlanError::BadInput("the model's cell is not the obstacles' lattice cell"));
        }
        let yaws = model.headings();
        let nk = yaws.len();
        if nk == 0 || (model.yaw_free() && (nk != 1 || !fp.rotation_invariant())) {
            return Err(PlanError::BadInput("a heading-free model needs one heading and a rotation-invariant footprint"));
        }
        let n = grid.len() * nk;
        if n >= u32::MAX as usize {
            return Err(PlanError::BadInput("too many lattice states"));
        }
        let (vmax, wmax) = (model.max_speed_m_s(), model.max_turn_rate_rad_s());
        if !(vmax > 0.0 && wmax > 0.0 && vmax.is_finite() && wmax.is_finite()) {
            return Err(PlanError::BadInput("the model's max rates must be positive"));
        }
        let mut table = Vec::with_capacity(nk);
        let mut d_max = 0.0f32;
        let mut turn_per_m = 0.0f32;
        for (k, yaw) in yaws.iter().enumerate() {
            let prims = model.primitives(k);
            if prims.len() > PRIM_MASK as usize {
                return Err(PlanError::BadInput("more than 255 primitives for one heading"));
            }
            let mut row = Vec::with_capacity(prims.len());
            for p in prims {
                let to_k = (k as i64 + p.dk as i64).rem_euclid(nk as i64) as u32;
                let turn = if p.dk == 0 { 0.0 } else { wrap(yaws[to_k as usize] - yaw) };
                let travel = (p.d[0] as f32).hypot(p.d[1] as f32) * cell;
                // Every move lasts at least its travel at v_max and its turn at ω_max (the heuristics rely on it).
                if !(p.duration_s.is_finite() && p.duration_s * (1.0 + 1e-5) >= travel / vmax && p.duration_s * (1.0 + 1e-5) >= turn.abs() / wmax) {
                    return Err(PlanError::BadInput("a primitive is faster than the model's max rates"));
                }
                let lip = travel + fp.rot_reach() * turn.abs();
                d_max = d_max.max(lip);
                if travel > 0.0 {
                    turn_per_m = turn_per_m.max(turn.abs() / travel);
                }
                row.push(Prim { d: p.d, to_k, kind: p.kind, duration: p.duration_s, turn, travel, lip, gated: p.gated });
            }
            table.push(row);
        }
        let gate = model.gate().clearance_m;
        let query = cfg.margin_m + gate + 0.5 * d_max + cfg.sweep_resolution_m;
        let pass_min = fp.block_reach().map(|b| b + cfg.margin_m - (0.5 + FRAC_1_SQRT_2) * cell - 1e-5);
        let cells = grid.len();
        Ok(Planner {
            checker: Checker::new(cfg.margin_m, cfg.sweep_resolution_m),
            model,
            fp,
            obs,
            cfg,
            nk,
            table,
            turn_per_m,
            query,
            pass_min,
            stamp: vec![0; n],
            g: vec![0.0; n],
            parent: vec![0; n],
            info: vec![0; n],
            slack: vec![f32::NAN; n],
            slack_epoch: None,
            gen: 0,
            heap: BinaryHeap::new(),
            h2d: vec![f32::INFINITY; cells],
            h2d_done: vec![false; cells],
            travel: vec![f32::INFINITY; cells],
            heap2d: BinaryHeap::new(),
            h2d_key: None,
            run: None,
            escape: None,
        })
    }

    /// Let a search whose start is in contact leave it by a widen-only
    /// chain of the model's own moves (`StartEscape`), or not (`None`, the
    /// default: such a start fails with `StartInCollision`).
    pub fn set_start_escape(&mut self, escape: Option<StartEscape>) {
        self.escape = escape;
        self.run = None;
    }

    pub fn model(&self) -> &M {
        &self.model
    }

    pub fn footprint(&self) -> &Footprint {
        &self.fp
    }

    pub fn obstacles(&self) -> &Obstacles {
        &self.obs
    }

    pub fn config(&self) -> &SearchConfig {
        &self.cfg
    }

    /// Replace the dynamic obstacles.
    pub fn set_dynamic(&mut self, shapes: Vec<Shape>) {
        self.obs.set_dynamic(shapes);
        self.run = None;
    }

    /// The footprint's slack at `pose` (exact where under the planner's
    /// narrow-phase reach), m.
    pub fn slack(&mut self, pose: Pose2) -> f32 {
        self.checker.slack(&self.fp, &self.obs, pose, self.query)
    }

    /// The motion of `seg` is clear (the planner's own swept check).
    fn segment_clear(&mut self, seg: &Segment) -> bool {
        self.checker.segment_clear(&self.fp, &self.obs, seg)
    }

    /// One search, start to end.
    pub fn plan(&mut self, start: Pose2, goal: Goal) -> Result<Plan, PlanError> {
        self.start(start, goal)?;
        self.search()
    }

    /// Begin a search from `start` to `goal`. It fails at once if either
    /// end is outside the lattice or in contact, or the suffix cannot be made.
    fn start(&mut self, start: Pose2, goal: Goal) -> Result<(), PlanError> {
        self.run = None;
        let p = goal.pose;
        if !finite(&[start.x, start.y, start.yaw, p.x, p.y, p.yaw]) || !(goal.pos_tol_m >= 0.0 && goal.yaw_tol_rad >= 0.0) || !goal.suffix_along_m().is_finite() {
            return Err(PlanError::BadInput("start and goal must be finite, tolerances >= 0"));
        }
        let grid = *self.obs.grid();
        if !grid.contains([start.x, start.y]) {
            return Err(PlanError::StartOutside);
        }
        let yf = self.model.yaw_free();
        let along = goal.suffix_along_m();
        if yf && along != 0.0 {
            return Err(PlanError::SuffixNotAllowed);
        }
        let target = goal.target();
        // Whether the model makes the suffix's move at all, before any geometry.
        let suffix_move = if along != 0.0 { Some(self.model.translation(p.yaw, [p.x - target.x, p.y - target.y], true).ok_or(PlanError::SuffixNotAllowed)?) } else { None };
        if !grid.contains([p.x, p.y]) || !grid.contains([target.x, target.y]) {
            return Err(PlanError::GoalOutside);
        }
        if self.slack_epoch != Some(self.obs.epoch()) {
            self.slack.fill(f32::NAN);
            self.slack_epoch = Some(self.obs.epoch());
        }
        let internal = |q: Pose2| if yf { Pose2 { yaw: 0.0, ..q } } else { q };
        let (istart, itarget) = (internal(start), internal(target));
        let ls = self.slack(istart);
        if ls < self.cfg.margin_m && self.escape.is_none() {
            return Err(PlanError::StartInCollision { slack_m: ls, best_m: ls });
        }
        let ends = if along != 0.0 { vec![(internal(p), GoalPose::SuffixEnd), (itarget, GoalPose::SuffixStart)] } else { vec![(internal(p), GoalPose::Goal)] };
        for (q, at) in ends {
            let lg = self.slack(q);
            if lg < self.cfg.margin_m {
                return Err(PlanError::GoalInCollision { slack_m: lg, at });
            }
        }
        // A start in contact, with an escape allowed: the search starts where it ends.
        let (escape, istart, ls, escape_nodes) = if ls < self.cfg.margin_m {
            let e = self.escape.expect("checked above");
            match self.escape_from(istart, ls, e) {
                Ok((segs, nodes)) => {
                    let end = segs.last().map_or(istart, |s| s.to);
                    let l = self.slack(end);
                    (segs, end, l, nodes)
                }
                Err(best_m) => return Err(PlanError::StartInCollision { slack_m: ls, best_m }),
            }
        } else {
            (Vec::new(), istart, ls, 0)
        };
        let suffix = match suffix_move {
            Some((kind, t)) => {
                let seg = Segment { kind, from: target, to: p, turn_rad: 0.0, duration_s: t };
                if !self.segment_clear(&seg) {
                    return Err(PlanError::SuffixBlocked);
                }
                Some(seg)
            }
            None => None,
        };
        if self.gen == u32::MAX {
            self.stamp.fill(0);
            self.gen = 0;
        }
        self.gen += 1;
        self.heap.clear();
        let key = H2dKey { x: itarget.x.to_bits(), y: itarget.y.to_bits(), tol: goal.pos_tol_m.to_bits(), epoch: self.obs.epoch() };
        let phase = if self.h2d_key == Some(key) {
            Phase::Seed
        } else {
            self.h2d_key = None;
            self.h2d_init(itarget, goal.pos_tol_m);
            Phase::Heuristic
        };
        self.run = Some(Run {
            start: istart,
            start_given: start,
            start_slack: ls,
            target: itarget,
            goal,
            suffix,
            phase,
            seeds: Vec::new(),
            since_shot: 0,
            stats: Stats { escape_segments: escape.len() as u32, escape_nodes, ..Stats::default() },
            evals_at_start: self.checker.slack_evals,
            turn_left: self.model.headings().iter().map(|y| if yf { 0.0 } else { (wrap(y - itarget.yaw).abs() - goal.yaw_tol_rad).max(0.0) }).collect(),
            h2d_key: key,
            path: Vec::new(),
            sm_i: 0,
            sm_j: 0,
            sm_gate: None,
            escape,
        });
        Ok(())
    }

    /// The start escape: best-first (widest slack first, then the earliest
    /// found) over chains of the model's moves from `s0`, each made in the
    /// current pose's own frame (a primitive of the nearest heading bin,
    /// turned to the actual heading), each sweeping no lower than `tol_m`
    /// under the slack it began at and ending wider, within the travel and
    /// turn bounds. The chain to the first pose at the margin, and the
    /// poses explored; or the best slack reached.
    fn escape_from(&mut self, s0: Pose2, l0: f32, e: StartEscape) -> Result<(Vec<Segment>, u32), f32> {
        struct Node {
            pose: Pose2,
            slack: f32,
            travel: f32,
            turn: f32,
            parent: usize,
            seg: Option<Segment>,
        }
        let margin = self.cfg.margin_m;
        let cell = self.obs.grid().cell_m;
        let mut nodes = vec![Node { pose: s0, slack: l0, travel: 0.0, turn: 0.0, parent: usize::MAX, seg: None }];
        let mut open: BinaryHeap<(u32, Reverse<u32>)> = BinaryHeap::from([(order_key(l0), Reverse(0))]);
        let (mut best, mut explored) = (l0, 0u32);
        while let Some((_, Reverse(i))) = open.pop() {
            if explored >= e.max_nodes {
                break;
            }
            explored += 1;
            let i = i as usize;
            if nodes[i].slack >= margin {
                let mut chain = Vec::new();
                let mut j = i;
                while let Some(s) = nodes[j].seg {
                    chain.push(s);
                    j = nodes[j].parent;
                }
                chain.reverse();
                return Ok((chain, explored));
            }
            let (pose, l, travel, turned) = (nodes[i].pose, nodes[i].slack, nodes[i].travel, nodes[i].turn);
            let yaws = self.model.headings();
            let k = (0..yaws.len()).min_by(|&a, &b| wrap(yaws[a] - pose.yaw).abs().total_cmp(&wrap(yaws[b] - pose.yaw).abs()).then(a.cmp(&b))).unwrap_or(0);
            let (sk, ck) = yaws[k].sin_cos();
            let (sp, cp) = pose.yaw.sin_cos();
            for pi in 0..self.table[k].len() {
                let p = self.table[k][pi];
                // The primitive's displacement in the bin's own frame, made in the pose's.
                let w = [p.d[0] as f32 * cell, p.d[1] as f32 * cell];
                let body = [ck * w[0] + sk * w[1], -sk * w[0] + ck * w[1]];
                let d = [cp * body[0] - sp * body[1], sp * body[0] + cp * body[1]];
                if travel + p.travel > e.max_travel_m || turned + p.turn.abs() > e.max_turn_rad {
                    continue;
                }
                let to = Pose2 { x: pose.x + d[0], y: pose.y + d[1], yaw: wrap(pose.yaw + p.turn) };
                if !self.obs.grid().contains([to.x, to.y]) {
                    continue;
                }
                let lt = self.slack(to);
                if lt <= l {
                    continue;
                }
                let seg = Segment { kind: p.kind, from: pose, to, turn_rad: p.turn, duration_s: p.duration };
                if !self.checker.bisect_to(&self.fp, &self.obs, &seg, [l, lt], l - e.tol_m, e.tol_m) {
                    continue;
                }
                best = best.max(lt);
                nodes.push(Node { pose: to, slack: lt, travel: travel + p.travel, turn: turned + p.turn.abs(), parent: i, seg: Some(seg) });
                open.push((order_key(lt), Reverse(nodes.len() as u32 - 1)));
            }
        }
        Err(best)
    }

    /// Run the search `start` began to its end, at most `max_steps` steps.
    fn search(&mut self) -> Result<Plan, PlanError> {
        let mut run = self.run.take().expect("a search begun by `start`");
        loop {
            if run.stats.steps >= self.cfg.max_steps {
                return Err(PlanError::BudgetExhausted { steps: run.stats.steps });
            }
            run.stats.steps += 1;
            match run.phase {
                Phase::Heuristic => {
                    if !self.h2d_step(&mut run) {
                        self.h2d_finish(&run);
                        self.h2d_key = Some(run.h2d_key);
                        run.phase = Phase::Seed;
                    }
                }
                Phase::Seed => match self.seed(&mut run) {
                    Some(path) => self.found(&mut run, path),
                    None => run.phase = Phase::Search,
                },
                Phase::Search => match self.expand(&mut run) {
                    Expand::Found(path) => self.found(&mut run, path),
                    Expand::Continue => {}
                    Expand::Exhausted => return Err(PlanError::NoPath { expansions: run.stats.expansions }),
                },
                Phase::Smooth => {
                    if !self.smooth_step(&mut run) {
                        return self.finish(run);
                    }
                }
            }
        }
    }

    // ---- the lattice ------------------------------------------------------

    fn index(&self, ix: u32, iy: u32, k: u32) -> usize {
        (iy as usize * self.obs.grid().w as usize + ix as usize) * self.nk + k as usize
    }

    fn decode(&self, i: usize) -> (u32, u32, u32) {
        let k = (i % self.nk) as u32;
        let c = i / self.nk;
        let w = self.obs.grid().w as usize;
        ((c % w) as u32, (c / w) as u32, k)
    }

    fn pose(&self, ix: u32, iy: u32, k: u32) -> Pose2 {
        let p = self.obs.grid().point(ix, iy);
        Pose2 { x: p[0], y: p[1], yaw: self.model.headings()[k as usize] }
    }

    fn ctx(&self, i: usize) -> Ctx {
        let inf = self.info[i];
        Ctx { last_rot: inf & LAST_ROT != 0, class: ((inf >> CLASS_SHIFT) & 3) as u8 }
    }

    fn ctx_bits(c: Ctx) -> u16 {
        (if c.last_rot { LAST_ROT } else { 0 }) | ((c.class as u16) << CLASS_SHIFT)
    }

    /// The slack at lattice state `i`, cached for these obstacles (−∞ where
    /// the broad phase alone puts it in contact).
    fn state_slack(&mut self, i: usize) -> f32 {
        let v = self.slack[i];
        if !v.is_nan() {
            return v;
        }
        let (ix, iy, k) = self.decode(i);
        let c = self.obs.clearance(ix, iy);
        let blocked = self.fp.block_reach().is_some_and(|b| c < b + self.cfg.margin_m);
        let v = if blocked { f32::NEG_INFINITY } else { self.checker.slack(&self.fp, &self.obs, self.pose(ix, iy, k), self.query) };
        self.slack[i] = v;
        v
    }

    fn heuristic(&self, ix: u32, iy: u32, k: u32, run: &Run) -> f32 {
        let l = self.travel[iy as usize * self.obs.grid().w as usize + ix as usize];
        if !l.is_finite() {
            return f32::INFINITY;
        }
        self.time_bound(l, run.turn_left[k as usize]) + 0.0
    }

    /// The travel bound per lattice point, once the 2D Dijkstra is done:
    /// L = max(L2, Lf) (see the module notes).
    fn h2d_finish(&mut self, run: &Run) {
        let grid = *self.obs.grid();
        let k = grid.cell_m * FRAC_1_SQRT_2;
        for iy in 0..grid.h {
            for ix in 0..grid.w {
                let c = (iy * grid.w + ix) as usize;
                let d2 = self.h2d[c];
                self.travel[c] = if d2.is_finite() {
                    let lf = (dist(grid.point(ix, iy), [run.target.x, run.target.y]) - run.goal.pos_tol_m).max(0.0);
                    (d2 * COS_PI_8 - k).max(0.0).max(lf)
                } else {
                    f32::INFINITY
                };
            }
        }
    }

    /// ψ(L, Θ): the least time to travel at least `l` and turn `th`, when
    /// translating moves turn at most c per metre (see the module notes).
    fn time_bound(&self, l: f32, th: f32) -> f32 {
        let (v, w, c) = (self.model.max_speed_m_s(), self.model.max_turn_rate_rad_s(), self.turn_per_m);
        // Past Θ / c of travel no turning is left to do; below it, more
        // travel saves turning time only if turning is the slower (c·v > ω).
        let l = if c * v > w && c > 0.0 { l.max(th / c) } else { l };
        l / v + (th - c * l).max(0.0) / w
    }

    fn at_goal(&self, pose: Pose2, run: &Run) -> bool {
        dist([pose.x, pose.y], [run.target.x, run.target.y]) <= run.goal.pos_tol_m
            && (self.model.yaw_free() || wrap(pose.yaw - run.target.yaw).abs() <= run.goal.yaw_tol_rad)
    }

    fn gate_open(&mut self, pose: Pose2, slack: Option<f32>, run: &Run) -> bool {
        let gate = self.model.gate();
        if dist([pose.x, pose.y], [run.target.x, run.target.y]) <= gate.radius_m {
            return true;
        }
        let s = match slack {
            Some(s) => s,
            None => self.slack(pose),
        };
        s < gate.clearance_m
    }

    fn shot_interval(&self, h: f32) -> u32 {
        if self.cfg.analytic_h_unit_s <= 0.0 {
            return 1;
        }
        ((h / self.cfg.analytic_h_unit_s).floor() as u32).clamp(1, self.cfg.analytic_max_interval.max(1))
    }

    // ---- the 2D heuristic ---------------------------------------------

    fn h2d_init(&mut self, target: Pose2, pos_tol: f32) {
        self.h2d.fill(f32::INFINITY);
        self.h2d_done.fill(false);
        self.heap2d.clear();
        let grid = *self.obs.grid();
        let rho = pos_tol.max(grid.cell_m * FRAC_1_SQRT_2) + 1e-4 * grid.cell_m;
        let lo = grid.nearest([target.x - rho, target.y - rho]);
        let hi = grid.nearest([target.x + rho, target.y + rho]);
        for iy in lo.1..=hi.1 {
            for ix in lo.0..=hi.0 {
                if dist(grid.point(ix, iy), [target.x, target.y]) <= rho {
                    let c = iy * grid.w + ix;
                    self.h2d[c as usize] = 0.0;
                    self.heap2d.push(Reverse((0, c)));
                }
            }
        }
    }

    /// Settle one lattice point of the 2D Dijkstra; false when it is done.
    fn h2d_step(&mut self, run: &mut Run) -> bool {
        let Some(Reverse((_, c))) = self.heap2d.pop() else {
            return false;
        };
        let c = c as usize;
        if self.h2d_done[c] {
            return true;
        }
        self.h2d_done[c] = true;
        run.stats.heuristic_cells += 1;
        let grid = *self.obs.grid();
        let (w, h) = (grid.w as i64, grid.h as i64);
        let (x, y) = ((c as i64) % w, (c as i64) / w);
        let d0 = self.h2d[c];
        for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)] {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= w || ny >= h {
                continue;
            }
            let n = (ny * w + nx) as usize;
            if self.h2d_done[n] || self.pass_min.is_some_and(|m| self.obs.clearance(nx as u32, ny as u32) < m) {
                continue;
            }
            let nd = d0 + if dx != 0 && dy != 0 { SQRT_2 * grid.cell_m } else { grid.cell_m };
            if nd < self.h2d[n] {
                self.h2d[n] = nd;
                self.heap2d.push(Reverse((nd.to_bits(), n as u32)));
            }
        }
        true
    }

    // ---- connections ------------------------------------------------------

    fn rot(&self, at: Pose2, to_yaw: f32, turn: f32) -> Segment {
        Segment { kind: SegKind::Rotate, from: at, to: Pose2 { x: at.x, y: at.y, yaw: to_yaw }, turn_rad: turn, duration_s: self.model.rotation_s(turn) }
    }

    /// The analytic connections from `a` to `b`, priced after `ctx`,
    /// cheapest first: rotate–translate–rotate forward and back, turn then
    /// step, step then turn (each only if the model makes its translation).
    /// Turns under 1e-6 rad are folded into the translation, so the last
    /// segment always ends exactly on `b`.
    fn candidates(&self, a: Pose2, b: Pose2, gate_open: bool, ctx: Ctx) -> Vec<(f32, Vec<Segment>)> {
        const TINY: f32 = 1e-6;
        let d = [b.x - a.x, b.y - a.y];
        let len = d[0].hypot(d[1]);
        let mut out: Vec<Vec<Segment>> = Vec::new();
        let straight = |from: Pose2, to: Pose2, kind: SegKind, t: f32| Segment { kind, from, to, turn_rad: wrap(to.yaw - from.yaw), duration_s: t };
        if self.model.yaw_free() {
            if len > TINY {
                if let Some((kind, t)) = self.model.translation(0.0, d, gate_open) {
                    out.push(vec![straight(a, b, kind, t)]);
                }
            } else {
                out.push(Vec::new());
            }
        } else if len <= TINY {
            let turn = wrap(b.yaw - a.yaw);
            if turn.abs() > TINY || a != b {
                out.push(vec![Segment { kind: SegKind::Rotate, from: a, to: b, turn_rad: turn, duration_s: self.model.rotation_s(turn) }]);
            } else {
                out.push(Vec::new());
            }
        } else {
            let bearing = d[1].atan2(d[0]);
            // Turn to `face`, translate, turn to b's heading.
            for face in [bearing, wrap(bearing + PI)] {
                if let Some((kind, t)) = self.model.translation(face, d, gate_open) {
                    let mut segs = Vec::with_capacity(3);
                    let r1 = wrap(face - a.yaw);
                    let p1 = if r1.abs() > TINY {
                        let p1 = Pose2 { x: a.x, y: a.y, yaw: face };
                        segs.push(self.rot(a, face, r1));
                        p1
                    } else {
                        a
                    };
                    let r2 = wrap(b.yaw - face);
                    if r2.abs() > TINY {
                        let p2 = Pose2 { x: b.x, y: b.y, yaw: face };
                        segs.push(straight(p1, p2, kind, t));
                        segs.push(Segment { to: b, ..self.rot(p2, b.yaw, r2) });
                    } else {
                        segs.push(straight(p1, b, kind, t));
                    }
                    out.push(segs);
                }
            }
            // Turn to b's heading, then step; step, then turn.
            if let Some((kind, t)) = self.model.translation(b.yaw, d, gate_open) {
                let r = wrap(b.yaw - a.yaw);
                if r.abs() > TINY {
                    let p1 = Pose2 { x: a.x, y: a.y, yaw: b.yaw };
                    out.push(vec![self.rot(a, b.yaw, r), straight(p1, b, kind, t)]);
                } else {
                    out.push(vec![straight(a, b, kind, t)]);
                }
            }
            if let Some((kind, t)) = self.model.translation(a.yaw, d, gate_open) {
                let r = wrap(b.yaw - a.yaw);
                if r.abs() > TINY {
                    let p1 = Pose2 { x: b.x, y: b.y, yaw: a.yaw };
                    out.push(vec![straight(a, p1, kind, t), Segment { to: b, ..self.rot(p1, b.yaw, r) }]);
                }
            }
        }
        let mut priced: Vec<(f32, Vec<Segment>)> = Vec::with_capacity(out.len());
        for segs in out {
            if priced.iter().any(|(_, s)| *s == segs) {
                continue;
            }
            let mut c = ctx;
            priced.push((path_cost(&self.cfg, &mut c, &segs), segs));
        }
        // A stable sort: equal costs keep the order above.
        priced.sort_by(|x, y| x.0.total_cmp(&y.0));
        priced
    }

    /// The connection `segs` is clear: first every pose where its segments
    /// meet (cheap, and where most fail), then each segment's sweep. `first`
    /// is the slack at its start, if known.
    fn all_clear(&mut self, segs: &[Segment], first: Option<f32>, stats: &mut Stats) -> bool {
        stats.shots += 1;
        let Some(s0) = segs.first() else {
            return true;
        };
        let m = self.cfg.margin_m;
        let mut ends = [0.0f32; 4];
        let mut l = match first {
            Some(l) => l,
            None => self.slack(s0.from),
        };
        if l < m || segs.len() > 3 {
            return l >= m && segs.iter().all(|s| self.checker.segment_clear(&self.fp, &self.obs, s));
        }
        ends[0] = l;
        for (i, s) in segs.iter().enumerate() {
            l = self.slack(s.to);
            if l < m {
                return false;
            }
            ends[i + 1] = l;
        }
        segs.iter().enumerate().all(|(i, s)| self.checker.bisect(&self.fp, &self.obs, s, ends[i], ends[i + 1]))
    }

    /// The cheapest clear analytic connection from `a` (slack `first`, if
    /// known) to `b`, with its cost.
    fn shoot(&mut self, a: Pose2, first: Option<f32>, b: Pose2, gate_open: bool, ctx: Ctx, stats: &mut Stats) -> Option<(f32, Vec<Segment>)> {
        for (cost, segs) in self.candidates(a, b, gate_open, ctx) {
            if self.all_clear(&segs, first, stats) {
                return Some((cost, segs));
            }
        }
        None
    }

    // ---- the search ---------------------------------------------------

    /// The start's connection: straight to the target if clear, else to the
    /// valid lattice states within `SEED_CELLS` cells and the
    /// `SEED_HEADINGS` nearest headings. These snaps to the lattice are a
    /// few centimetres, so they may use the model's gated moves (a shuffle)
    /// wherever they are.
    fn seed(&mut self, run: &mut Run) -> Option<Vec<Segment>> {
        const SEED_CELLS: f32 = 3.0;
        const SEED_HEADINGS: usize = 4;
        if self.at_goal(run.start, run) {
            return Some(Vec::new());
        }
        let gate = self.gate_open(run.start, None, run);
        if let Some((_, segs)) = self.shoot(run.start, Some(run.start_slack), run.target, gate, Ctx::default(), &mut run.stats) {
            return Some(segs);
        }
        let grid = *self.obs.grid();
        let f = [(run.start.x - grid.origin[0]) / grid.cell_m, (run.start.y - grid.origin[1]) / grid.cell_m];
        let r = SEED_CELLS as i64;
        let mut pts: Vec<(f32, u32, u32)> = Vec::new();
        for iy in (f[1].floor() as i64 - r)..=(f[1].ceil() as i64 + r) {
            for ix in (f[0].floor() as i64 - r)..=(f[0].ceil() as i64 + r) {
                if ix < 0 || iy < 0 || ix >= grid.w as i64 || iy >= grid.h as i64 {
                    continue;
                }
                let d = (ix as f32 - f[0]).hypot(iy as f32 - f[1]);
                if d <= SEED_CELLS {
                    pts.push((d, iy as u32, ix as u32));
                }
            }
        }
        pts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        let mut ks: Vec<(f32, u32)> = self.model.headings().iter().enumerate().map(|(k, y)| (wrap(y - run.start.yaw).abs(), k as u32)).collect();
        ks.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        ks.truncate(SEED_HEADINGS);
        let gate = true;
        for &(_, iy, ix) in &pts {
            for &(_, k) in &ks {
                let i = self.index(ix, iy, k);
                if self.stamp[i] == self.gen || self.state_slack(i) < self.cfg.margin_m || run.seeds.len() >= PRIM_MASK as usize {
                    continue;
                }
                let h = self.heuristic(ix, iy, k, run);
                if !h.is_finite() {
                    continue;
                }
                let to = self.pose(ix, iy, k);
                let Some((cost, segs)) = self.shoot(run.start, Some(run.start_slack), to, gate, Ctx::default(), &mut run.stats) else {
                    continue;
                };
                let mut ctx = Ctx::default();
                path_cost(&self.cfg, &mut ctx, &segs);
                let id = run.seeds.len() as u16;
                run.seeds.push(segs);
                self.stamp[i] = self.gen;
                self.g[i] = cost;
                self.parent[i] = u32::MAX;
                self.info[i] = SEED | id | Self::ctx_bits(ctx);
                self.heap.push(Reverse(((cost + h).to_bits(), h.to_bits(), i as u32)));
            }
        }
        None
    }

    fn expand(&mut self, run: &mut Run) -> Expand {
        let Some(Reverse((_, hb, i))) = self.heap.pop() else {
            return Expand::Exhausted;
        };
        let i = i as usize;
        if self.info[i] & CLOSED != 0 {
            return Expand::Continue;
        }
        self.info[i] |= CLOSED;
        run.stats.expansions += 1;
        let (ix, iy, k) = self.decode(i);
        let pose = self.pose(ix, iy, k);
        if self.at_goal(pose, run) {
            return Expand::Found(self.reconstruct(i, run, Vec::new()));
        }
        let l0 = self.state_slack(i);
        let gate = self.gate_open(pose, Some(l0), run);
        let ctx0 = self.ctx(i);
        run.since_shot += 1;
        if run.since_shot >= self.shot_interval(f32::from_bits(hb)) {
            run.since_shot = 0;
            if let Some((_, segs)) = self.shoot(pose, Some(l0), run.target, gate, ctx0, &mut run.stats) {
                return Expand::Found(self.reconstruct(i, run, segs));
            }
        }
        let g0 = self.g[i];
        let grid = *self.obs.grid();
        let margin = self.cfg.margin_m;
        for pi in 0..self.table[k as usize].len() {
            let p = self.table[k as usize][pi];
            if p.gated && !gate {
                continue;
            }
            let (nx, ny) = (ix as i64 + p.d[0] as i64, iy as i64 + p.d[1] as i64);
            if nx < 0 || ny < 0 || nx >= grid.w as i64 || ny >= grid.h as i64 {
                continue;
            }
            let (nx, ny) = (nx as u32, ny as u32);
            let ni = self.index(nx, ny, p.to_k);
            let seen = self.stamp[ni] == self.gen;
            if seen && self.info[ni] & CLOSED != 0 {
                continue;
            }
            let mut ctx = ctx0;
            let ng = g0 + seg_cost(&self.cfg, &mut ctx, p.kind, p.duration);
            if seen && ng >= self.g[ni] {
                continue;
            }
            let hn = self.heuristic(nx, ny, p.to_k, run);
            if !hn.is_finite() {
                continue;
            }
            let l1 = self.state_slack(ni);
            if l1 < margin {
                continue;
            }
            if !self.edge_clear(&p, pose, (nx, ny), l0, l1) {
                continue;
            }
            run.stats.generated += 1;
            self.stamp[ni] = self.gen;
            self.g[ni] = ng;
            self.parent[ni] = i as u32;
            self.info[ni] = pi as u16 | Self::ctx_bits(ctx);
            self.heap.push(Reverse(((ng + hn).to_bits(), hn.to_bits(), ni as u32)));
        }
        Expand::Continue
    }

    fn edge_clear(&mut self, p: &Prim, from: Pose2, to: (u32, u32), l0: f32, l1: f32) -> bool {
        let m = self.cfg.margin_m;
        if l0.min(l1) - 0.5 * p.lip >= m {
            return true;
        }
        let (fx, fy) = self.obs.grid().nearest([from.x, from.y]);
        let c = self.obs.clearance(fx, fy).min(self.obs.clearance(to.0, to.1));
        if c - 0.5 * p.travel - self.fp.clear_reach() >= m {
            return true;
        }
        let tp = self.obs.grid().point(to.0, to.1);
        let seg = Segment { kind: p.kind, from, to: Pose2 { x: tp[0], y: tp[1], yaw: self.model.headings()[p.to_k as usize] }, turn_rad: p.turn, duration_s: p.duration };
        self.checker.bisect(&self.fp, &self.obs, &seg, l0, l1)
    }

    /// The path to state `i`, then `tail`.
    fn reconstruct(&self, i: usize, run: &Run, tail: Vec<Segment>) -> Vec<Segment> {
        let mut segs = Vec::new();
        let mut j = i;
        let seed_empty = loop {
            let inf = self.info[j];
            if inf & SEED != 0 {
                let s = &run.seeds[(inf & PRIM_MASK) as usize];
                segs.extend(s.iter().rev().copied());
                break s.is_empty();
            }
            let pj = self.parent[j] as usize;
            let (px, py, pk) = self.decode(pj);
            let (cx, cy, ck) = self.decode(j);
            let p = self.table[pk as usize][(inf & PRIM_MASK) as usize];
            segs.push(Segment { kind: p.kind, from: self.pose(px, py, pk), to: self.pose(cx, cy, ck), turn_rad: p.turn, duration_s: p.duration });
            j = pj;
        };
        segs.reverse();
        if seed_empty {
            // The start was on the lattice state (within 1e-6): begin exactly at it.
            if let Some(f) = segs.first_mut() {
                f.from = run.start;
            }
        }
        segs.extend(tail);
        segs
    }

    // ---- smoothing and the result -------------------------------------

    fn found(&mut self, run: &mut Run, path: Vec<Segment>) {
        run.path = if self.cfg.smooth { self.merge(path) } else { path };
        run.phase = Phase::Smooth;
        run.sm_i = 0;
        run.sm_j = run.path.len();
        run.sm_gate = None;
    }

    /// Merge neighbouring segments of the same move (collinear translations
    /// at one heading; turns in place the same way), each merge re-checked.
    fn merge(&mut self, path: Vec<Segment>) -> Vec<Segment> {
        let mut out: Vec<Segment> = Vec::with_capacity(path.len());
        for s in path {
            if let Some(&last) = out.last() {
                if let Some(m) = merged(&last, &s) {
                    if self.checker.segment_clear(&self.fp, &self.obs, &m) {
                        *out.last_mut().unwrap() = m;
                        continue;
                    }
                }
            }
            out.push(s);
        }
        out
    }

    /// Try one shortcut pair; false when smoothing is done.
    fn smooth_step(&mut self, run: &mut Run) -> bool {
        if !self.cfg.smooth || run.stats.smooth_pairs >= self.cfg.smooth_max_pairs {
            return false;
        }
        let n = run.path.len();
        if run.sm_i + 2 > n {
            return false;
        }
        if run.sm_j < run.sm_i + 2 {
            run.sm_i += 1;
            run.sm_j = n;
            run.sm_gate = None;
            return true;
        }
        run.stats.smooth_pairs += 1;
        let (i, j) = (run.sm_i, run.sm_j);
        let a = run.path[i].from;
        let b = run.path[j - 1].to;
        let gate = match run.sm_gate {
            Some(g) => g,
            None => {
                let g = self.gate_open(a, None, run);
                run.sm_gate = Some(g);
                g
            }
        };
        let mut ctx = Ctx::default();
        let head = path_cost(&self.cfg, &mut ctx, &run.path[..i]);
        let mut rest = ctx;
        let old = head + path_cost(&self.cfg, &mut rest, &run.path[i..]);
        for (cost, segs) in self.candidates(a, b, gate, ctx) {
            let mut c = ctx;
            path_cost(&self.cfg, &mut c, &segs);
            let new = head + cost + path_cost(&self.cfg, &mut c, &run.path[j..]);
            if new < old - 1e-6 * old.max(1.0) && self.all_clear(&segs, None, &mut run.stats) {
                let len = segs.len();
                run.path.splice(i..j, segs);
                run.sm_i = i + len;
                run.sm_j = run.path.len();
                run.sm_gate = None;
                return true;
            }
        }
        run.sm_j -= 1;
        true
    }

    fn finish(&mut self, mut run: Run) -> Result<Plan, PlanError> {
        let mut segs = std::mem::take(&mut run.escape);
        segs.append(&mut run.path);
        if self.model.yaw_free() {
            segs = self.orient(segs, &run);
        }
        if let Some(sfx) = run.suffix {
            let end = segs.last().map_or(run.start, |s| s.to);
            let seg = if end == run.target {
                sfx
            } else {
                // Reached within tolerance: the same straight move from where the search ended.
                let a = run.goal.suffix_along_m();
                let (s, c) = end.yaw.sin_cos();
                let to = Pose2 { x: end.x + a * c, y: end.y + a * s, yaw: end.yaw };
                let seg = Segment { from: end, to, ..sfx };
                if !self.segment_clear(&seg) {
                    return Err(PlanError::SuffixBlocked);
                }
                seg
            };
            segs.push(seg);
        }
        run.stats.slack_evals = self.checker.slack_evals - run.evals_at_start;
        let mut ctx = Ctx::default();
        let cost = path_cost(&self.cfg, &mut ctx, &segs);
        let duration_s = segs.iter().map(|s| s.duration_s).sum();
        Ok(Plan { segments: segs, cost, duration_s, stats: run.stats })
    }

    /// A heading-free path's headings: the start's, turned at each corner
    /// to face the way ahead (if the model does), then turned to the goal's.
    fn orient(&self, segs: Vec<Segment>, run: &Run) -> Vec<Segment> {
        let mut out = Vec::with_capacity(segs.len() * 2 + 1);
        let mut yaw = run.start_given.yaw;
        let mut at = [run.start_given.x, run.start_given.y];
        for s in segs {
            let dir = (s.to.y - s.from.y).atan2(s.to.x - s.from.x);
            if self.model.turn_at_corners() {
                let t = wrap(dir - yaw);
                if t != 0.0 {
                    out.push(self.rot(Pose2 { x: at[0], y: at[1], yaw }, dir, t));
                    yaw = dir;
                }
            }
            out.push(Segment { kind: s.kind, from: Pose2 { x: s.from.x, y: s.from.y, yaw }, to: Pose2 { x: s.to.x, y: s.to.y, yaw }, turn_rad: 0.0, duration_s: s.duration_s });
            at = [s.to.x, s.to.y];
        }
        let goal_yaw = run.goal.pose.yaw;
        let t = wrap(goal_yaw - yaw);
        let here = Pose2 { x: at[0], y: at[1], yaw };
        if t != 0.0 || here.yaw != goal_yaw {
            out.push(self.rot(here, goal_yaw, t));
        }
        out
    }
}

/// `a` then `b` as one segment, if they are the same move: collinear
/// translations the same way at one heading, or turns in place the same way.
fn merged(a: &Segment, b: &Segment) -> Option<Segment> {
    if a.kind != b.kind || a.to != b.from {
        return None;
    }
    let m = Segment { kind: a.kind, from: a.from, to: b.to, turn_rad: a.turn_rad + b.turn_rad, duration_s: a.duration_s + b.duration_s };
    match a.kind {
        SegKind::Rotate => (a.turn_rad.signum() == b.turn_rad.signum() && (a.turn_rad + b.turn_rad).abs() < PI).then_some(m),
        SegKind::Forward | SegKind::Back | SegKind::Side => {
            let da = [a.to.x - a.from.x, a.to.y - a.from.y];
            let db = [b.to.x - b.from.x, b.to.y - b.from.y];
            let cross = da[0] * db[1] - da[1] * db[0];
            let dot = da[0] * db[0] + da[1] * db[1];
            let same = a.turn_rad == 0.0 && b.turn_rad == 0.0 && a.from.yaw == b.from.yaw && dot > 0.0 && cross.abs() <= 1e-6 * dot;
            // The same speed, so the merged motion is the two in sequence.
            let speed = |s: &Segment| s.travel_m() / s.duration_s;
            (same && (speed(a) - speed(b)).abs() <= 1e-4 * speed(a)).then_some(m)
        }
        SegKind::StepTurn => None,
    }
}

#[cfg(test)]
mod tests;
