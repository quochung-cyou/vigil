//! The safety controller's own sensors, simulated: the bumper band against
//! walls, furniture and people's feet, and the cliff ToF sensors (ST
//! VL53L4CD) against the floor, including floor drops and dark floors.
//!
//! Bumper: a segment's switch closes when the band is pressed inward by
//! more than its pre-travel (design `bumper_pretravel`) at that segment's
//! angle. Obstacles are the walls with door openings cut out, the fixed
//! furniture footprints (solid to the floor [D]), and what the world adds per
//! frame where it is then: the walking aid's parts at bumper height (circles
//! and boxes, vigil-world `World::walker_bumper_parts`; the robot never
//! couples to it, walker delivery was descoped 2026-11-15). Other movable
//! furniture (a wheelchair) and people's feet are not added.
//!
//! Cliff: each sensor's beam leaves its mount (design `cliff_*`), tilted
//! outward. It meets a flat floor at the slant range h / cos θ, or the floor
//! of a drop below it. Noise and detection follow DS13812 for a gray (17 %)
//! target at the 33 ms timing budget:
//! - 90 % of values within ±6 mm (≤ 100 mm), ±8 mm (≤ 200 mm), ±4 % beyond
//!   (Table 17), so σ = bound / 1.645;
//! - ranging valid up to the 90 %-detection range 450 mm, scaled for the
//!   floor's reflectance and incidence by the inverse-square signal law:
//!   R_max = 0.45 m · sqrt(ρ·cos θ / 0.17) (Table 16 [P]).

use vigil_contract::{Layout, OpeningKind};
use vigil_nav::Pose2;

/// VL53L4CD timing budget used by the datasheet's tables, seconds.
pub const CLIFF_PERIOD_S: f32 = 0.033;

#[derive(Clone, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct ObstacleBox {
    pub centre: [f32; 2],
    pub yaw: f32,
    pub half: [f32; 2],
}

/// A floor area lower than the surrounding floor (a step down, a stair).
#[derive(Clone, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct FloorDrop {
    pub polygon: Vec<[f32; 2]>,
    pub depth_m: f32,
}

#[derive(Clone, Debug, Default)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Surroundings {
    /// Solid wall pieces at bumper height: end points and half thickness.
    pub walls: Vec<([[f32; 2]; 2], f32)>,
    pub boxes: Vec<ObstacleBox>,
    /// Dynamic round obstacles (centre, radius), replaced every frame.
    pub circles: Vec<([f32; 2], f32)>,
    /// Dynamic boxes, replaced every frame.
    pub moving: Vec<ObstacleBox>,
    pub drops: Vec<FloorDrop>,
}

fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn closest_on_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    let ab = sub(b, a);
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if l2 > 0.0 { ((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / l2 } else { 0.0 };
    let t = t.clamp(0.0, 1.0);
    [a[0] + t * ab[0], a[1] + t * ab[1]]
}

fn point_in_polygon(p: [f32; 2], poly: &[[f32; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            inside = !inside;
        }
    }
    inside
}

impl Surroundings {
    /// Static obstacles of an apartment: walls minus door openings, and
    /// furniture footprints.
    pub fn from_layout(l: &Layout) -> Self {
        let mut walls = Vec::new();
        for w in &l.walls {
            let len = ((w.b[0] - w.a[0]).powi(2) + (w.b[1] - w.a[1]).powi(2)).sqrt();
            if len <= 0.0 {
                continue;
            }
            let dir = [(w.b[0] - w.a[0]) / len, (w.b[1] - w.a[1]) / len];
            // Gaps at floor level: doors (sill at the floor).
            let mut gaps: Vec<(f32, f32)> = l
                .openings
                .iter()
                .filter(|o| o.wall_id == w.id && o.kind == OpeningKind::Door && o.sill_m < 0.05)
                .map(|o| (o.offset_m, o.offset_m + o.width_m))
                .collect();
            gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut s = 0.0f32;
            let at = |d: f32| [w.a[0] + dir[0] * d, w.a[1] + dir[1] * d];
            for (g0, g1) in gaps {
                if g0 > s {
                    walls.push(([at(s), at(g0)], w.thickness_m / 2.0));
                }
                s = s.max(g1);
            }
            if s < len {
                walls.push(([at(s), at(len)], w.thickness_m / 2.0));
            }
        }
        let boxes = l
            .furniture
            .iter()
            .filter(|f| !f.movable)
            .map(|f| ObstacleBox { centre: f.position, yaw: f.yaw_rad, half: [f.size_m[0] / 2.0, f.size_m[1] / 2.0] })
            .collect();
        Surroundings { walls, boxes, circles: Vec::new(), moving: Vec::new(), drops: Vec::new() }
    }

    /// Distance from `p` to every obstacle surface, with the closest point.
    fn surfaces(&self, p: [f32; 2], mut f: impl FnMut(f32, [f32; 2])) {
        for (seg, half) in &self.walls {
            let c = closest_on_segment(p, seg[0], seg[1]);
            let d = (p[0] - c[0]).hypot(p[1] - c[1]);
            f(d - half, c);
        }
        for b in self.boxes.iter().chain(&self.moving) {
            let (s, co) = b.yaw.sin_cos();
            let r = sub(p, b.centre);
            let local = [r[0] * co + r[1] * s, -r[0] * s + r[1] * co];
            let q = [local[0].clamp(-b.half[0], b.half[0]), local[1].clamp(-b.half[1], b.half[1])];
            let world = [b.centre[0] + q[0] * co - q[1] * s, b.centre[1] + q[0] * s + q[1] * co];
            let inside = local[0].abs() <= b.half[0] && local[1].abs() <= b.half[1];
            let d = (p[0] - world[0]).hypot(p[1] - world[1]);
            f(if inside { -d } else { d }, world);
        }
        for (c, r) in &self.circles {
            let d = (p[0] - c[0]).hypot(p[1] - c[1]);
            f(d - r, *c);
        }
    }

    /// Bumper segments pressed past `pretravel`, and the deepest compression.
    pub fn bumper(&self, pose: &Pose2, radius: f32, pretravel: f32, segments: usize) -> ([bool; 4], f32) {
        let mut pressed = [false; 4];
        let mut deepest = 0.0f32;
        self.surfaces([pose.x, pose.y], |d, c| {
            let compression = radius - d;
            if compression > pretravel {
                let a = (c[1] - pose.y).atan2(c[0] - pose.x) - pose.yaw;
                let n = segments as f32;
                let k = ((a.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * n).floor() as usize).min(segments - 1);
                if k < 4 {
                    pressed[k] = true;
                }
            }
            deepest = deepest.max(compression);
        });
        (pressed, deepest)
    }

    /// How deep a round post of `radius` at `p` would reach into the nearest
    /// obstacle (0 when clear): the walker's leading feet use this.
    pub fn penetration(&self, p: [f32; 2], radius: f32) -> f32 {
        let mut deepest = 0.0f32;
        self.surfaces(p, |d, _| deepest = deepest.max(radius - d));
        deepest
    }

    /// Depth of the floor below `p` (0 on the normal floor).
    pub fn floor_drop(&self, p: [f32; 2]) -> f32 {
        self.drops.iter().filter(|d| point_in_polygon(p, &d.polygon)).map(|d| d.depth_m).fold(0.0, f32::max)
    }
}

/// One cliff sensor's simulated ranging.
#[derive(Clone, Copy, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct CliffSensorModel {
    /// Mount in the robot frame, metres.
    pub mount: [f32; 2],
    pub azimuth: f32,
    pub height: f32,
    pub tilt: f32,
}

/// 90 % accuracy bound of DS13812 Table 17 (gray target, indoor).
pub fn cliff_accuracy_90(range_m: f32) -> f32 {
    if range_m <= 0.1 {
        0.006
    } else if range_m <= 0.2 {
        0.008
    } else {
        0.04 * range_m
    }
}

/// Range up to which ranging is valid at ≥ 90 % detection for a floor of
/// reflectance `rho` met at incidence `incidence` (radians from normal).
pub fn cliff_max_range(rho: f32, incidence: f32) -> f32 {
    0.45 * ((rho * incidence.cos()).max(0.0) / 0.17).sqrt()
}

impl CliffSensorModel {
    /// Where the beam meets the floor level, world frame.
    pub fn spot(&self, pose: &Pose2) -> [f32; 2] {
        let (s, c) = pose.yaw.sin_cos();
        let m = [pose.x + self.mount[0] * c - self.mount[1] * s, pose.y + self.mount[0] * s + self.mount[1] * c];
        let reach = self.height * self.tilt.tan();
        let a = pose.yaw + self.azimuth;
        [m[0] + reach * a.cos(), m[1] + reach * a.sin()]
    }

    /// True slant range to the floor surface under the beam.
    pub fn true_range(&self, pose: &Pose2, env: &Surroundings) -> f32 {
        let drop = env.floor_drop(self.spot(pose));
        (self.height + drop) / self.tilt.cos()
    }

    /// One measurement in mm, or None (invalid status) when the return is too weak.
    pub fn measure(&self, pose: &Pose2, env: &Surroundings, floor_rho: f32, gauss: f32) -> Option<u16> {
        self.reading(self.true_range(pose, env), floor_rho, gauss)
    }

    /// The measurement of a true slant range `r` (m), with `draw` in units of σ = the 90 % bound / 1.645 (a standard
    /// normal for the product path; the noise replay passes its offset and tail variants): the one cliff noise model.
    pub fn reading(&self, r: f32, floor_rho: f32, draw: f32) -> Option<u16> {
        if r > cliff_max_range(floor_rho, self.tilt) || r > 1.2 {
            return None;
        }
        let sigma = cliff_accuracy_90(r) / 1.645;
        let mm = ((r + sigma * draw) * 1000.0).round();
        Some(mm.clamp(0.0, u16::MAX as f32) as u16)
    }
}

/// Small deterministic normal generator (xorshift64* + Box-Muller), so the
/// sensor noise is reproducible from a seed.
#[derive(Clone, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Noise {
    state: u64,
    spare: Option<f32>,
}

impl Noise {
    pub fn new(seed: u64) -> Self {
        Noise { state: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1, spare: None }
    }
    fn uniform(&mut self) -> f32 {
        self.state ^= self.state >> 12;
        self.state ^= self.state << 25;
        self.state ^= self.state >> 27;
        let x = self.state.wrapping_mul(0x2545_F491_4F6C_DD1D);
        ((x >> 40) as f32 + 0.5) / (1u64 << 24) as f32
    }
    pub fn gauss(&mut self) -> f32 {
        if let Some(s) = self.spare.take() {
            return s;
        }
        let (u, v) = (self.uniform(), self.uniform());
        let r = (-2.0 * u.ln()).sqrt();
        let (s, c) = (std::f32::consts::TAU * v).sin_cos();
        self.spare = Some(r * s);
        r * c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_range_reproduces_the_datasheet_point() {
        assert!((cliff_max_range(0.17, 0.0) - 0.45).abs() < 1e-6);
    }

    #[test]
    fn wall_pressed_only_past_pretravel() {
        let env = Surroundings { walls: vec![([[1.0, -2.0], [1.0, 2.0]], 0.05)], ..Default::default() };
        let pose = Pose2 { x: 0.95 - 0.24, y: 0.0, yaw: 0.0 };
        let (p, _) = env.bumper(&pose, 0.24, 0.002, 4);
        assert!(!p.iter().any(|&b| b), "just touching");
        let pose = Pose2 { x: 0.95 - 0.235, y: 0.0, yaw: 0.0 };
        let (p, depth) = env.bumper(&pose, 0.24, 0.002, 4);
        assert!(p[0] || p[3], "front segment: {p:?}");
        assert!((depth - 0.005).abs() < 1e-5);
    }

    #[test]
    fn noise_is_unit_normal() {
        let mut n = Noise::new(7);
        let xs: Vec<f32> = (0..20000).map(|_| n.gauss()).collect();
        let mean = xs.iter().sum::<f32>() / xs.len() as f32;
        let var = xs.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / xs.len() as f32;
        assert!(mean.abs() < 0.03 && (var - 1.0).abs() < 0.05, "{mean} {var}");
    }
}
