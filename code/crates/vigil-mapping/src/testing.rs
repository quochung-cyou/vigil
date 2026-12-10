//! Test rooms for the localiser and SLAM tests: a 4 × 3 m box, its wall
//! points, and C1 revolutions cast in it (still, or while the base moves,
//! with the driver's ray timing).

use crate::geom::{wrap, Se2};
use crate::scan::{c1_ray_fraction, LaserScan};

/// The box's width and depth, metres (walls at x = 0, 4 and y = 0, 3).
pub const BOX_M: [f64; 2] = [4.0, 3.0];

/// The surface points of the box, 1 cm apart.
pub fn box_wall() -> Vec<[f64; 2]> {
    let mut wall = Vec::new();
    for i in 0..=400 {
        let t = i as f64 * 0.01;
        wall.extend([[t, 0.0], [t, BOX_M[1]], [0.0, t * 0.75], [BOX_M[0], t * 0.75]]);
    }
    wall
}

/// Distance from `p` to the nearest wall of the box, metres.
pub fn wall_distance(p: [f64; 2]) -> f64 {
    p[0].abs().min((BOX_M[0] - p[0]).abs()).min(p[1].abs()).min((BOX_M[1] - p[1]).abs())
}

/// Range along world angle `a` from `o` (inside the box) to its walls, metres.
fn box_range(o: [f64; 2], a: f64) -> f64 {
    let (c, s) = (a.cos(), a.sin());
    let mut best = f64::INFINITY;
    if c > 1e-9 {
        best = best.min((BOX_M[0] - o[0]) / c);
    }
    if c < -1e-9 {
        best = best.min(-o[0] / c);
    }
    if s > 1e-9 {
        best = best.min((BOX_M[1] - o[1]) / s);
    }
    if s < -1e-9 {
        best = best.min(-o[1] / s);
    }
    best
}

const RAYS: usize = 500;

fn step_rad() -> f64 {
    0.72f64.to_radians()
}

fn to_mm(r: f64) -> u16 {
    (r * 1000.0).round().min(65535.0) as u16
}

/// A C1 revolution of the box from the scanner at `mount` on the robot at
/// `p`, all rays at once, labelled with `origin_m`.
pub fn box_scan(p: Se2, mount: [f64; 2], origin_m: [f64; 2]) -> LaserScan {
    let o = p.apply(mount);
    let ranges_mm = (0..RAYS).map(|i| to_mm(box_range(o, p.th + i as f64 * step_rad()))).collect();
    LaserScan { ranges_mm, angle0_rad: 0.0, step_rad: step_rad(), origin_m }
}

/// A C1 revolution of the box while the base moves from `from` to `to`:
/// ray `i` is measured at the driver's instant for it (`c1_ray_fraction`),
/// from the base pose then.
pub fn box_scan_moving(from: Se2, to: Se2, mount: [f64; 2]) -> LaserScan {
    let dth = wrap(to.th - from.th);
    let ranges_mm = (0..RAYS)
        .map(|i| {
            let s = c1_ray_fraction(i, RAYS);
            let p = Se2::new(from.x + (to.x - from.x) * s, from.y + (to.y - from.y) * s, from.th + dth * s);
            to_mm(box_range(p.apply(mount), p.th + i as f64 * step_rad()))
        })
        .collect();
    LaserScan { ranges_mm, angle0_rad: 0.0, step_rad: step_rad(), origin_m: mount }
}
