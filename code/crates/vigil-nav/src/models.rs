//! Motion models for the lattice planner: which moves a body makes from
//! each heading, at which rates. The models are generic and hold no numbers
//! of any body: every rate, step length, tolerance and gate is a parameter
//! (the rollator's come from vigil-world).
//!
//! - `Stepper`: a person on foot with a walker. Forward steps (a step and a
//!   short step) snapped to the lattice point nearest the heading,
//!   step-turns, turns in place, and, gated near the goal or at low
//!   clearance, back-steps, side-steps and 8-neighbour shuffles.
//! - `Holonomic2D`: a disc (a person without a walker): 8-neighbour moves,
//!   heading not part of the state.

use crate::geom::wrap;
use crate::lattice::SegKind;
use core::f32::consts::{FRAC_PI_4, PI};

/// One move from heading bin k: to the state (ix + d[0], iy + d[1], k + dk).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Primitive {
    pub d: [i32; 2],
    pub dk: i32,
    pub kind: SegKind,
    pub duration_s: f32,
    /// Only near the goal or at low clearance (`Gate`).
    pub gated: bool,
}

/// Where gated moves are allowed: within `radius_m` of the goal, or where
/// the footprint's slack is under `clearance_m`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gate {
    pub radius_m: f32,
    pub clearance_m: f32,
}

/// A motion model: the lattice planner's view of a body's moves.
pub trait Model {
    /// The lattice cell its primitives are built for, m.
    fn cell_m(&self) -> f32;
    /// Each heading bin's yaw, rad, in (−π, π].
    fn headings(&self) -> &[f32];
    /// The moves from heading bin `k`.
    fn primitives(&self, k: usize) -> &[Primitive];
    /// No move translates faster than this, m/s (the free-space heuristic).
    fn max_speed_m_s(&self) -> f32;
    /// No move turns faster than this, rad/s.
    fn max_turn_rate_rad_s(&self) -> f32;
    /// A straight translation by `d` (world frame) while facing `yaw`, if
    /// the model makes it (`gate_open`: gated moves allowed): its kind and
    /// duration. Analytic expansions, shortcuts and goal suffixes use it.
    fn translation(&self, yaw: f32, d: [f32; 2], gate_open: bool) -> Option<(SegKind, f32)>;
    /// The duration of a turn in place by `angle_rad`.
    fn rotation_s(&self, angle_rad: f32) -> f32;
    /// Where its gated moves are allowed.
    fn gate(&self) -> Gate;
    /// Heading is not part of the state (a rotation-invariant footprint).
    fn yaw_free(&self) -> bool {
        false
    }
    /// Heading-free models only: turn in place at each corner to face the
    /// way ahead (else the heading is kept and only the final turn is made).
    fn turn_at_corners(&self) -> bool {
        false
    }
}

/// Why a model was refused.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModelError {
    /// A rate, length or count is not positive and finite, or the turn
    /// rate exceeds its cap.
    BadParam(&'static str),
    /// Heading bin `heading` has no lattice point for step `which` within
    /// its length window and direction tolerance.
    NoStep { heading: usize, which: &'static str },
}

/// A step: its nominal length, the window its lattice point may fall in,
/// and how far off the wanted direction that point may lie.
///
/// The window and the direction tolerance shape the paths, not their
/// safety: the swept check runs on the primitive actually made (the snapped
/// lattice displacement, the footprint facing the heading bin), so a wider
/// tolerance only lets a step crab further off the heading. At 0.05 m cells
/// a 0.35 m step snaps within 2.13° of every 5° bin (points up to 0.403 m),
/// a 0.15 m step needs 5° (points up to 0.21 m) and a 0.10 m side-step 8.4°:
/// there are too few lattice points that near the origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub length_m: f32,
    pub min_m: f32,
    pub max_m: f32,
    pub dir_tol_rad: f32,
}

/// The lattice displacement for a step in direction `dir`: within the
/// length window and direction tolerance, the least off the direction, then
/// the nearest the nominal length, then the smallest (x, y).
pub fn snap_step(dir: f32, s: &Step, cell_m: f32) -> Option<[i32; 2]> {
    let n = (s.max_m / cell_m).ceil() as i32 + 1;
    let mut best: Option<(f32, f32, [i32; 2])> = None;
    for a in -n..=n {
        for b in -n..=n {
            let len = (a as f32).hypot(b as f32) * cell_m;
            if len < s.min_m || len > s.max_m || (a, b) == (0, 0) {
                continue;
            }
            let err = wrap((b as f32).atan2(a as f32) - dir).abs();
            if err > s.dir_tol_rad {
                continue;
            }
            let key = (err, (len - s.length_m).abs(), [a, b]);
            if best.is_none_or(|k| (key.0, key.1, key.2) < (k.0, k.1, k.2)) {
                best = Some(key);
            }
        }
    }
    best.map(|k| k.2)
}

fn positive(v: f32) -> bool {
    v > 0.0 && v.is_finite()
}

/// A walking person's parameters (a resident with a rollator).
#[derive(Clone, Debug, PartialEq)]
pub struct StepperParams {
    pub cell_m: f32,
    /// Uniform heading bins.
    pub headings: usize,
    pub forward_m_s: f32,
    pub back_m_s: f32,
    pub side_m_s: f32,
    /// The rate turns are planned and executed at.
    pub turn_rate_rad_s: f32,
    /// Its cap (the peak): the turn rate may not exceed it.
    pub turn_rate_max_rad_s: f32,
    /// The forward steps (a step, a short step), each along the heading.
    pub steps: Vec<Step>,
    /// Each forward step also with a turn of one bin either way.
    pub step_turn: bool,
    /// Turns in place by one bin.
    pub turn_in_place: bool,
    /// Gated: a back-step, a side-step (each side), 8-neighbour shuffles.
    pub back: Option<Step>,
    pub side: Option<Step>,
    pub shuffle: bool,
    pub gate: Gate,
    /// A translation within this of the heading is a forward walk (analytic
    /// expansions and shortcuts); others are gated back, side or shuffle moves.
    pub straight_tol_rad: f32,
    /// A gated translation (back, side, shuffle) made in one piece (an
    /// analytic expansion, a shortcut, a goal's suffix) is at most this
    /// long, m: the gate opens where a step about is wanted, not a walk
    /// backwards or sideways from there (`f32::INFINITY`: no bound).
    pub gated_max_m: f32,
}

/// The generic stepping model.
#[derive(Clone, Debug, PartialEq)]
pub struct Stepper {
    p: StepperParams,
    yaws: Vec<f32>,
    prims: Vec<Vec<Primitive>>,
}

impl Stepper {
    pub fn new(p: StepperParams) -> Result<Stepper, ModelError> {
        let rates = [p.cell_m, p.forward_m_s, p.back_m_s, p.side_m_s, p.turn_rate_rad_s, p.turn_rate_max_rad_s];
        if !rates.iter().all(|v| positive(*v)) || p.headings < 3 || p.gate.radius_m < 0.0 || p.gate.clearance_m < 0.0 || p.straight_tol_rad < 0.0 || !(p.gated_max_m > 0.0) {
            return Err(ModelError::BadParam("rates, cell, headings, gate, tolerance and gated length must be positive"));
        }
        if p.turn_rate_rad_s > p.turn_rate_max_rad_s {
            return Err(ModelError::BadParam("turn rate above its cap"));
        }
        let bin = core::f32::consts::TAU / p.headings as f32;
        let yaws: Vec<f32> = (0..p.headings).map(|k| wrap(k as f32 * bin)).collect();
        let mut prims = Vec::with_capacity(p.headings);
        for (k, &yaw) in yaws.iter().enumerate() {
            let mut out: Vec<Primitive> = Vec::new();
            let mut add = |q: Primitive| {
                if !out.iter().any(|o| o.d == q.d && o.dk == q.dk) {
                    out.push(q);
                }
            };
            for (i, s) in p.steps.iter().enumerate() {
                let which = if i == 0 { "forward" } else { "short forward" };
                let d = snap_step(yaw, s, p.cell_m).ok_or(ModelError::NoStep { heading: k, which })?;
                let len = (d[0] as f32).hypot(d[1] as f32) * p.cell_m;
                add(Primitive { d, dk: 0, kind: SegKind::Forward, duration_s: len / p.forward_m_s, gated: false });
                if p.step_turn {
                    let t = (len / p.forward_m_s).max(bin / p.turn_rate_rad_s);
                    for dk in [1, -1] {
                        add(Primitive { d, dk, kind: SegKind::StepTurn, duration_s: t, gated: false });
                    }
                }
            }
            if p.turn_in_place {
                for dk in [1, -1] {
                    add(Primitive { d: [0, 0], dk, kind: SegKind::Rotate, duration_s: bin / p.turn_rate_rad_s, gated: false });
                }
            }
            if let Some(s) = &p.back {
                let d = snap_step(wrap(yaw + PI), s, p.cell_m).ok_or(ModelError::NoStep { heading: k, which: "back" })?;
                let len = (d[0] as f32).hypot(d[1] as f32) * p.cell_m;
                add(Primitive { d, dk: 0, kind: SegKind::Back, duration_s: len / p.back_m_s, gated: true });
            }
            if let Some(s) = &p.side {
                for side in [FRAC_PI_4 * 2.0, -FRAC_PI_4 * 2.0] {
                    let d = snap_step(wrap(yaw + side), s, p.cell_m).ok_or(ModelError::NoStep { heading: k, which: "side" })?;
                    let len = (d[0] as f32).hypot(d[1] as f32) * p.cell_m;
                    add(Primitive { d, dk: 0, kind: SegKind::Side, duration_s: len / p.side_m_s, gated: true });
                }
            }
            if p.shuffle {
                for d in [[1, 0], [1, 1], [0, 1], [-1, 1], [-1, 0], [-1, -1], [0, -1], [1, -1]] {
                    let v = [d[0] as f32 * p.cell_m, d[1] as f32 * p.cell_m];
                    let (kind, t) = classify(&p, yaw, v);
                    add(Primitive { d, dk: 0, kind, duration_s: t, gated: true });
                }
            }
            prims.push(out);
        }
        Ok(Stepper { p, yaws, prims })
    }

    pub fn params(&self) -> &StepperParams {
        &self.p
    }
}

/// A gated translation's kind and time by its direction relative to the
/// heading: within 45° of ahead a forward shuffle, within 45° of behind a
/// back-step, else a side-step.
fn classify(p: &StepperParams, yaw: f32, d: [f32; 2]) -> (SegKind, f32) {
    let len = d[0].hypot(d[1]);
    let rel = wrap(d[1].atan2(d[0]) - yaw).abs();
    if rel <= FRAC_PI_4 + 1e-6 {
        (SegKind::Forward, len / p.forward_m_s)
    } else if rel >= 3.0 * FRAC_PI_4 - 1e-6 {
        (SegKind::Back, len / p.back_m_s)
    } else {
        (SegKind::Side, len / p.side_m_s)
    }
}

impl Model for Stepper {
    fn cell_m(&self) -> f32 {
        self.p.cell_m
    }
    fn headings(&self) -> &[f32] {
        &self.yaws
    }
    fn primitives(&self, k: usize) -> &[Primitive] {
        &self.prims[k]
    }
    fn max_speed_m_s(&self) -> f32 {
        self.p.forward_m_s.max(self.p.back_m_s).max(self.p.side_m_s)
    }
    fn max_turn_rate_rad_s(&self) -> f32 {
        self.p.turn_rate_rad_s
    }
    fn translation(&self, yaw: f32, d: [f32; 2], gate_open: bool) -> Option<(SegKind, f32)> {
        let len = d[0].hypot(d[1]);
        if wrap(d[1].atan2(d[0]) - yaw).abs() <= self.p.straight_tol_rad {
            return Some((SegKind::Forward, len / self.p.forward_m_s));
        }
        if !gate_open || len > self.p.gated_max_m {
            return None;
        }
        let (kind, t) = classify(&self.p, yaw, d);
        let allowed = self.p.shuffle
            || match kind {
                SegKind::Back => self.p.back.is_some(),
                SegKind::Side => self.p.side.is_some(),
                _ => false,
            };
        allowed.then_some((kind, t))
    }
    fn rotation_s(&self, angle_rad: f32) -> f32 {
        angle_rad.abs() / self.p.turn_rate_rad_s
    }
    fn gate(&self) -> Gate {
        self.p.gate
    }
}

/// A disc's parameters (a person without a walker).
#[derive(Clone, Debug, PartialEq)]
pub struct Holonomic2DParams {
    pub cell_m: f32,
    pub speed_m_s: f32,
    /// The rate of the final turn (and the corner turns).
    pub turn_rate_rad_s: f32,
    pub turn_rate_max_rad_s: f32,
    /// Turn in place at each corner to face the way ahead; else keep the
    /// start heading and turn once at the goal.
    pub turn_at_corners: bool,
}

/// The disc model: grid moves, heading free.
#[derive(Clone, Debug, PartialEq)]
pub struct Holonomic2D {
    p: Holonomic2DParams,
    yaws: Vec<f32>,
    prims: Vec<Primitive>,
}

impl Holonomic2D {
    pub fn new(p: Holonomic2DParams) -> Result<Holonomic2D, ModelError> {
        if ![p.cell_m, p.speed_m_s, p.turn_rate_rad_s, p.turn_rate_max_rad_s].iter().all(|v| positive(*v)) {
            return Err(ModelError::BadParam("rates and cell must be positive"));
        }
        if p.turn_rate_rad_s > p.turn_rate_max_rad_s {
            return Err(ModelError::BadParam("turn rate above its cap"));
        }
        let prims = [[1, 0], [1, 1], [0, 1], [-1, 1], [-1, 0], [-1, -1], [0, -1], [1, -1]]
            .into_iter()
            .map(|d: [i32; 2]| Primitive { d, dk: 0, kind: SegKind::Forward, duration_s: (d[0] as f32).hypot(d[1] as f32) * p.cell_m / p.speed_m_s, gated: false })
            .collect();
        Ok(Holonomic2D { p, yaws: vec![0.0], prims })
    }
}

impl Model for Holonomic2D {
    fn cell_m(&self) -> f32 {
        self.p.cell_m
    }
    fn headings(&self) -> &[f32] {
        &self.yaws
    }
    fn primitives(&self, _k: usize) -> &[Primitive] {
        &self.prims
    }
    fn max_speed_m_s(&self) -> f32 {
        self.p.speed_m_s
    }
    fn max_turn_rate_rad_s(&self) -> f32 {
        self.p.turn_rate_rad_s
    }
    fn translation(&self, _yaw: f32, d: [f32; 2], _gate_open: bool) -> Option<(SegKind, f32)> {
        Some((SegKind::Forward, d[0].hypot(d[1]) / self.p.speed_m_s))
    }
    fn rotation_s(&self, angle_rad: f32) -> f32 {
        angle_rad.abs() / self.p.turn_rate_rad_s
    }
    fn gate(&self) -> Gate {
        Gate { radius_m: 0.0, clearance_m: 0.0 }
    }
    fn yaw_free(&self) -> bool {
        true
    }
    fn turn_at_corners(&self) -> bool {
        self.p.turn_at_corners
    }
}
