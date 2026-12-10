//! Where each layout item's mesh goes: which way it faces, which catalogue
//! asset it takes, and how that asset is fitted to its footprint.
//!
//! The front of an item (the layout gives a footprint and a yaw, not a front):
//! - seats (armchair, sofa, dining chair, wheelchair) face local -y: the
//!   contract rule (`Furniture::seat_facing_rad`), which vigil-day seats
//!   people by;
//! - the walker's frame is its heading frame (x forward), as it moves;
//! - the bed's head end is the end of its long axis nearer a wall: the rule
//!   the radar commissioning measures the bed by (vigil-world radar_link
//!   `bed_footprint`) and the website used;
//! - toilet, sink, wardrobe, nightstand and robot dock stand with their back
//!   to the nearest wall (front along the long or short axis as their kind
//!   has it; facing the room's centre when no side is within AGAINST_WALL_M),
//!   the website's rule, now here only;
//! - tables, plants and floor lamps have no front: they take the quarter turn
//!   that fits best.
//!
//! The fit (manifest `fit`): the asset, turned so its canonical front
//! (-y) is the item's front, is scaled per axis so its footprint and height
//! equal the item's sizeM; among the assets of the kind, the one needing the
//! least scaling (max |ln s|) is taken, and it must lie within the bounds.

use crate::manifest::{Asset, Fit, FitRule};
use crate::Bounds;
use std::f64::consts::{FRAC_PI_2, PI};
use vigil_contract::{Furniture, FurnitureKind, Layout};

/// A side this close to a wall face (m) counts as against it [D] (the website's value).
pub const AGAINST_WALL_M: f64 = 0.35;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrontRule {
    /// Faces local -y.
    Contract,
    /// The asset frame is the item's heading frame.
    Heading,
    /// Head end (asset -x) at the end of the long axis nearer a wall.
    HeadToWall,
    /// Back to the nearest wall; front along the long axis, the short axis, or either.
    WallLong,
    WallShort,
    WallAny,
    /// No front: the best-fitting quarter turn.
    None,
}

pub fn front_rule(kind: FurnitureKind) -> FrontRule {
    use FurnitureKind::*;
    match kind {
        Armchair | Sofa | DiningChair | Wheelchair => FrontRule::Contract,
        Walker => FrontRule::Heading,
        Bed => FrontRule::HeadToWall,
        Toilet => FrontRule::WallLong,
        Sink | Wardrobe | RobotDock => FrontRule::WallShort,
        Nightstand => FrontRule::WallAny,
        Table | Plant | FloorLamp => FrontRule::None,
    }
}

/// An item's mesh placement.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub item: String,
    pub asset: String,
    /// Rotation of the canonical asset into the item's local frame (a multiple of pi/2).
    pub turn_rad: f64,
    /// Scale along the canonical asset axes.
    pub scale: [f64; 3],
    /// The canonical point that lands on the item's position (footprint centre, floor).
    pub origin: [f64; 3],
}

impl Placement {
    /// max |ln s| over the axes.
    pub fn stretch(&self) -> f64 {
        self.scale.iter().map(|s| s.ln().abs()).fold(0.0, f64::max)
    }

    /// A canonical asset point in the world at the item pose (position, yaw).
    pub fn to_world(&self, p: [f64; 3], position: [f64; 2], yaw: f64) -> [f64; 3] {
        let q = [
            (p[0] - self.origin[0]) * self.scale[0],
            (p[1] - self.origin[1]) * self.scale[1],
            (p[2] - self.origin[2]) * self.scale[2],
        ];
        let (s, c) = (yaw + self.turn_rad).sin_cos();
        [position[0] + c * q[0] - s * q[1], position[1] + s * q[0] + c * q[1], q[2]]
    }

    /// A canonical asset normal in the world (non-uniform scale: inverse transpose).
    pub fn normal_to_world(&self, n: [f64; 3], yaw: f64) -> [f64; 3] {
        let q = [n[0] / self.scale[0], n[1] / self.scale[1], n[2] / self.scale[2]];
        let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]).sqrt();
        let q = [q[0] / l, q[1] / l, q[2] / l];
        let (s, c) = (yaw + self.turn_rad).sin_cos();
        [c * q[0] - s * q[1], s * q[0] + c * q[1], q[2]]
    }
}

fn rotate(v: [f64; 2], a: f64) -> [f64; 2] {
    let (s, c) = a.sin_cos();
    [c * v[0] - s * v[1], s * v[0] + c * v[1]]
}

fn seg_distance(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let u = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    ((p[0] - a[0] - u * dx).powi(2) + (p[1] - a[1] - u * dy).powi(2)).sqrt()
}

fn p2(v: [f32; 2]) -> [f64; 2] {
    [v[0] as f64, v[1] as f64]
}

/// Gap from a point to the nearest wall face, m.
fn wall_gap(layout: &Layout, p: [f64; 2]) -> f64 {
    layout
        .walls
        .iter()
        .map(|w| seg_distance(p, p2(w.a), p2(w.b)) - w.thickness_m as f64 / 2.0)
        .fold(f64::INFINITY, f64::min)
}


/// Area centroid of a simple polygon.
pub fn centroid(poly: &[[f64; 2]]) -> [f64; 2] {
    let (mut a, mut cx, mut cy) = (0.0, 0.0, 0.0);
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        let cr = p[0] * q[1] - q[0] * p[1];
        a += cr;
        cx += (p[0] + q[0]) * cr;
        cy += (p[1] + q[1]) * cr;
    }
    if a.abs() < 1e-12 {
        let n = poly.len() as f64;
        return [poly.iter().map(|p| p[0]).sum::<f64>() / n, poly.iter().map(|p| p[1]).sum::<f64>() / n];
    }
    [cx / (3.0 * a), cy / (3.0 * a)]
}

const AXES: [[f64; 2]; 4] = [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]];

/// The item's front in its local frame (one of the four axes), for the wall rules.
fn wall_front(item: &Furniture, layout: &Layout, rule: FrontRule) -> [f64; 2] {
    let (sx, sy) = (item.size_m[0] as f64, item.size_m[1] as f64);
    let along_x = |a: &[f64; 2]| a[1] == 0.0;
    let options: Vec<[f64; 2]> = match rule {
        FrontRule::WallAny => AXES.to_vec(),
        _ if sx == sy => AXES.to_vec(),
        FrontRule::WallLong => AXES.iter().copied().filter(|a| along_x(a) == (sx > sy)).collect(),
        _ => AXES.iter().copied().filter(|a| along_x(a) != (sx > sy)).collect(),
    };
    let pos = p2(item.position);
    let yaw = item.yaw_rad as f64;
    let back_gap = |a: &[f64; 2]| {
        let w = rotate(*a, yaw);
        let half = if along_x(a) { sx } else { sy } / 2.0;
        wall_gap(layout, [pos[0] - w[0] * half, pos[1] - w[1] * half])
    };
    let best = options
        .iter()
        .copied()
        .min_by(|a, b| back_gap(a).total_cmp(&back_gap(b)))
        .expect("four axes");
    if back_gap(&best) < AGAINST_WALL_M {
        return best;
    }
    // Free-standing: face the room's centre.
    let centre = layout
        .rooms
        .iter()
        .find(|r| r.contains(item.position))
        .map(|r| centroid(&r.polygon.iter().map(|v| p2(*v)).collect::<Vec<_>>()))
        .unwrap_or(pos);
    let d = [centre[0] - pos[0], centre[1] - pos[1]];
    options
        .iter()
        .copied()
        .max_by(|a, b| {
            let (wa, wb) = (rotate(*a, yaw), rotate(*b, yaw));
            (wa[0] * d[0] + wa[1] * d[1]).total_cmp(&(wb[0] * d[0] + wb[1] * d[1]))
        })
        .expect("four axes")
}

/// The turns of the canonical asset into the item's local frame this item allows.
pub fn turns(item: &Furniture, layout: &Layout) -> Vec<f64> {
    match front_rule(item.kind) {
        FrontRule::Contract | FrontRule::Heading => vec![0.0],
        FrontRule::None => vec![0.0, FRAC_PI_2],
        FrontRule::HeadToWall => {
            let (sx, sy) = (item.size_m[0] as f64, item.size_m[1] as f64);
            let axis = if sx >= sy { [1.0, 0.0] } else { [0.0, 1.0] };
            let half = sx.max(sy) / 2.0;
            let pos = p2(item.position);
            let end = |s: f64| {
                let w = rotate([s * axis[0], s * axis[1]], item.yaw_rad as f64);
                [pos[0] + w[0] * half, pos[1] + w[1] * half]
            };
            let head = if wall_gap(layout, end(-1.0)) <= wall_gap(layout, end(1.0)) { -1.0 } else { 1.0 };
            // The asset's head is canonical -x: turn so it points at `head * axis`.
            let d = [head * axis[0], head * axis[1]];
            vec![norm_angle(d[1].atan2(d[0]) - PI)]
        }
        rule => {
            let f = wall_front(item, layout, rule);
            vec![norm_angle(f[1].atan2(f[0]) + FRAC_PI_2)]
        }
    }
}

fn norm_angle(a: f64) -> f64 {
    let mut a = a % (2.0 * PI);
    if a > PI + 1e-9 {
        a -= 2.0 * PI;
    }
    if a <= -PI + 1e-9 {
        a += 2.0 * PI;
    }
    // Snap to the exact quarter turn.
    (a / FRAC_PI_2).round() * FRAC_PI_2 + 0.0
}

/// What fitting needs of an asset: its footprint and fit height in the
/// canonical frame (from the decoded geometry, not the manifest's numbers).
#[derive(Clone, Debug)]
pub struct FitShape {
    pub footprint: Bounds,
    pub height_top: f64,
    pub floor: f64,
}

pub fn fit(
    item: &Furniture,
    turn: f64,
    asset: &Asset,
    shape: &FitShape,
    rule: &FitRule,
) -> Result<Placement, String> {
    let quarter = (turn / FRAC_PI_2).round().rem_euclid(2.0) == 1.0;
    let [sx, sy, sz] = item.size_m.map(|v| v as f64);
    let (lx, ly) = if quarter { (sy, sx) } else { (sx, sy) };
    let fw = shape.footprint.max[0] - shape.footprint.min[0];
    let fd = shape.footprint.max[1] - shape.footprint.min[1];
    let fh = shape.height_top - shape.floor;
    let mut scale = [lx / fw, ly / fd, sz / fh];
    let origin = [
        (shape.footprint.min[0] + shape.footprint.max[0]) / 2.0,
        (shape.footprint.min[1] + shape.footprint.max[1]) / 2.0,
        shape.floor,
    ];
    match asset.fit {
        Fit::Exact => {
            let err = [(lx - fw).abs(), (ly - fd).abs(), (sz - fh).abs()];
            if err.iter().any(|e| *e > rule.tolerance_m) {
                return Err(format!(
                    "{} ({:?} {:?}): asset {} is fit = exact but measures {:.4} x {:.4} x {:.4} m",
                    item.id, item.kind, item.size_m, asset.id, fw, fd, fh
                ));
            }
            scale = [1.0; 3];
        }
        Fit::Scale => {}
    }
    Ok(Placement { item: item.id.clone(), asset: asset.id.clone(), turn_rad: turn, scale, origin })
}

/// The bounds an asset's scale must lie within.
pub fn bounds_of(asset: &Asset, rule: &FitRule) -> (f64, f64) {
    match &asset.scale_bounds {
        Some(b) => (b.min, b.max),
        None => (rule.min_scale, rule.max_scale),
    }
}
