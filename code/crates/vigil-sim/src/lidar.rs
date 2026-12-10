//! Slamtec RPLIDAR C1-class 2D laser scanner, simulated by ray casting.
//!
//! Physics level: geometric optics (ray casting) in the horizontal scan
//! plane. Valid because every room feature the scan meets (walls, furniture,
//! legs, at least centimetres) is far larger than the 905 nm wavelength, so
//! diffraction is negligible and light travels in straight lines.
//!
//! - Scan: `360° / 0.72° = 500` rays at 10 Hz (datasheet: 5 kHz sample rate,
//!   10 Hz typical, 0.72° typical), taken as one instantaneous sweep.
//! - Geometry: obstacles are footprints (oriented boxes, vertical cylinders)
//!   with a vertical extent; a ray meets only those whose extent contains the
//!   scan height. The nearest surface along the ray decides the return.
//! - Detection: maximum range by reflectivity, `R_max(ρ) = a·ρ^b`, the power
//!   law through the two datasheet points (70 % → 12 m, 10 % → 6 m), which
//!   gives `b = ln 2 / ln 7 ≈ 0.356`, `a ≈ 13.62 m`. Matte surfaces are taken
//!   as Lambertian [P approx], so a hit at incidence θ counts as reflectivity
//!   `ρ·cos θ`. No return beyond `R_max` or inside the 0.05 m blind range.
//! - Range noise: Gaussian, σ = 10 mm: the datasheet ±30 mm accuracy read as
//!   a 3σ bound [D, until measured]. Seeded, reproducible.
//!
//! Not modelled at this level: beam divergence (mixed pixels at edges),
//! specular and transparent surfaces (mirrors, glass), multipath, scan-plane
//! tilt (datasheet flatness 0-1.5°), ambient light, and the 15 mm range
//! resolution step. Motion during the 0.1 s rotation is modelled by
//! `LidarSim::scan_from_poses` (one sensor pose per ray; vigil-world
//! `robot_sensors::moving_scan`).
//!
//! Source: Slamtec RPLIDAR C1 datasheet rev 1.2, Figure 2-1
//! (reference/datasheets/slamtec/rplidar-c1-datasheet.txt).

use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use rand_distr::{Distribution, Normal};

/// Angular resolution at the typical 10 Hz scan rate, degrees (datasheet).
pub const ANGLE_STEP_DEG: f64 = 0.72;
/// Typical scan (rotation) rate, Hz (datasheet: 8-12 Hz, 10 Hz typical).
pub const SCAN_RATE_HZ: f64 = 10.0;
/// Ranging sample rate, Hz (datasheet).
pub const SAMPLE_RATE_HZ: f64 = 5000.0;
/// Blind range: nearer surfaces give no return, metres (datasheet).
pub const BLIND_RANGE_M: f64 = 0.05;
/// Datasheet accuracy, ± metres (25 °C, 10-90 % reflectivity).
pub const ACCURACY_M: f64 = 0.030;
/// How many standard deviations the datasheet accuracy is taken to span [D].
pub const ACCURACY_SIGMAS: f64 = 3.0;

/// One datasheet range specification: a target reflectivity and its range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RangePoint {
    /// Diffuse reflectivity of the target, 0..1.
    pub reflectivity: f64,
    pub range_m: f64,
}

/// Datasheet "white object: 0.05-12 meters (under 70% reflection)".
pub const WHITE_TARGET: RangePoint = RangePoint {
    reflectivity: 0.70,
    range_m: 12.0,
};
/// Datasheet "black object: 0.05-6 meters (under 10% reflection)".
pub const BLACK_TARGET: RangePoint = RangePoint {
    reflectivity: 0.10,
    range_m: 6.0,
};

/// Number of rays in one scan (500 for the C1).
pub fn rays_per_scan() -> usize {
    (360.0 / ANGLE_STEP_DEG).round() as usize
}

/// Range noise standard deviation, metres (10 mm).
pub fn range_sigma_m() -> f64 {
    ACCURACY_M / ACCURACY_SIGMAS
}

/// Maximum detection range as a power law of reflectivity: `R_max = a·ρ^b`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RangeLaw {
    /// Range at reflectivity 1, metres.
    pub a_m: f64,
    pub b: f64,
}

impl RangeLaw {
    /// The power law through two (reflectivity, range) points.
    pub fn through(p: RangePoint, q: RangePoint) -> Self {
        let b = (p.range_m / q.range_m).ln() / (p.reflectivity / q.reflectivity).ln();
        RangeLaw {
            a_m: p.range_m / p.reflectivity.powf(b),
            b,
        }
    }

    /// Fitted through the two datasheet points.
    pub fn datasheet() -> Self {
        Self::through(WHITE_TARGET, BLACK_TARGET)
    }

    pub fn max_range_m(&self, reflectivity: f64) -> f64 {
        self.a_m * reflectivity.max(0.0).powf(self.b)
    }
}

/// Surface classes in the apartment at 905 nm. Reflectivities are
/// diffuse reflectance values [M, to be measured].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    /// White wall paint, white ceramic.
    White,
    /// Upholstery, bedding, clothing.
    Fabric,
    /// Dark wood, dark plastic, painted metal frames.
    DarkFurniture,
}

impl Material {
    pub fn reflectivity(self) -> f64 {
        match self {
            Material::White => 0.8,
            Material::Fabric => 0.4,
            Material::DarkFurniture => 0.15,
        }
    }
}

/// Floor-plan footprint of an obstacle, metres, world frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Footprint {
    /// Rectangle centred at `centre`, `size` = [along local x, along local y],
    /// local x rotated by `yaw` radians from world x.
    Box {
        centre: [f64; 2],
        size: [f64; 2],
        yaw: f64,
    },
    /// Vertical cylinder.
    Circle { centre: [f64; 2], radius: f64 },
}

/// Something the scan can hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obstacle {
    pub footprint: Footprint,
    /// Vertical extent [bottom, top] above the floor, metres.
    pub z_m: [f64; 2],
    /// Diffuse reflectivity at 905 nm, 0..1.
    pub reflectivity: f64,
}

impl Obstacle {
    /// The obstacle crosses a horizontal plane at height `z` (metres).
    pub fn crosses(&self, z: f64) -> bool {
        self.z_m[0] <= z && z <= self.z_m[1]
    }
}

/// First surface along a ray.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub range_m: f64,
    /// Cosine of the angle between the ray and the surface normal.
    pub cos_incidence: f64,
    pub reflectivity: f64,
}

/// Distance along the unit ray `o + t·d` to the outside of `f`, and the
/// cosine of incidence. `None` if missed, behind, or `o` is inside.
fn intersect(f: &Footprint, o: [f64; 2], d: [f64; 2]) -> Option<(f64, f64)> {
    match *f {
        Footprint::Box { centre, size, yaw } => {
            let (s, c) = yaw.sin_cos();
            let (dx, dy) = (o[0] - centre[0], o[1] - centre[1]);
            let lo = [c * dx + s * dy, -s * dx + c * dy];
            let ld = [c * d[0] + s * d[1], -s * d[0] + c * d[1]];
            let half = [size[0] / 2.0, size[1] / 2.0];
            let (mut t_in, mut t_out, mut axis) = (f64::NEG_INFINITY, f64::INFINITY, 0);
            for i in 0..2 {
                if ld[i] == 0.0 {
                    if lo[i].abs() > half[i] {
                        return None;
                    }
                    continue;
                }
                let (t1, t2) = ((-half[i] - lo[i]) / ld[i], (half[i] - lo[i]) / ld[i]);
                let (a, b) = (t1.min(t2), t1.max(t2));
                if a > t_in {
                    t_in = a;
                    axis = i;
                }
                t_out = t_out.min(b);
            }
            (t_in <= t_out && t_in >= 0.0).then(|| (t_in, ld[axis].abs()))
        }
        Footprint::Circle { centre, radius } => {
            let oc = [o[0] - centre[0], o[1] - centre[1]];
            let b = oc[0] * d[0] + oc[1] * d[1];
            let cc = oc[0] * oc[0] + oc[1] * oc[1] - radius * radius;
            let disc = b * b - cc;
            if cc < 0.0 || disc < 0.0 {
                return None;
            }
            let t = -b - disc.sqrt();
            if t < 0.0 {
                return None;
            }
            let n = [(oc[0] + t * d[0]) / radius, (oc[1] + t * d[1]) / radius];
            Some((t, (n[0] * d[0] + n[1] * d[1]).abs()))
        }
    }
}

/// Nearest surface along the ray from `o` at heading `angle_rad` among
/// obstacles already known to cross the scan plane.
pub fn first_hit(o: [f64; 2], angle_rad: f64, obstacles: &[&Obstacle]) -> Option<Hit> {
    let d = [angle_rad.cos(), angle_rad.sin()];
    obstacles
        .iter()
        .filter_map(|ob| {
            intersect(&ob.footprint, o, d).map(|(range_m, cos_incidence)| Hit {
                range_m,
                cos_incidence,
                reflectivity: ob.reflectivity,
            })
        })
        .min_by(|a, b| a.range_m.total_cmp(&b.range_m))
}

/// The simulated scanner.
pub struct LidarSim {
    pub law: RangeLaw,
    rng: ChaCha8Rng,
    noise: Normal<f64>,
}

impl LidarSim {
    /// Where its noise stream stands, for the simulator's checkpoint (the range law is
    /// what it was built with).
    pub fn state(&self) -> crate::rng_state::RngState {
        let LidarSim { law: _, rng, noise: _ } = self;
        crate::rng_state::RngState::of(rng)
    }

    pub fn set_state(&mut self, s: crate::rng_state::RngState) {
        self.rng = s.rng();
    }

    pub fn new(seed: u64) -> Self {
        LidarSim {
            law: RangeLaw::datasheet(),
            rng: ChaCha8Rng::seed_from_u64(seed),
            noise: Normal::new(0.0, range_sigma_m()).unwrap(),
        }
    }

    /// The hit is bright and near enough to be detected (noise-free).
    pub fn detects(&self, h: &Hit) -> bool {
        h.range_m >= BLIND_RANGE_M
            && h.range_m <= self.law.max_range_m(h.reflectivity * h.cos_incidence)
    }

    /// One full scan from `origin` (metres) with the scan plane at
    /// `height_m`. Ray `i` points at `yaw_rad + i·ANGLE_STEP_DEG`, counter-
    /// clockwise. Ranges are metres with noise; `None` is no return.
    pub fn scan(
        &mut self,
        origin: [f64; 2],
        yaw_rad: f64,
        height_m: f64,
        obstacles: &[Obstacle],
    ) -> Vec<Option<f64>> {
        let in_plane: Vec<&Obstacle> = obstacles.iter().filter(|o| o.crosses(height_m)).collect();
        let step = ANGLE_STEP_DEG.to_radians();
        (0..rays_per_scan())
            .map(|i| {
                let hit = first_hit(origin, yaw_rad + i as f64 * step, &in_plane)?;
                self.detects(&hit)
                    .then(|| hit.range_m + self.noise.sample(&mut self.rng))
            })
            .collect()
    }

    /// One scan taken while the sensor moves: ray `i` leaves `poses[i]`
    /// (origin, heading of the sensor's forward axis) at angle
    /// `heading + i·ANGLE_STEP_DEG`. `poses` has one entry per ray.
    pub fn scan_from_poses(&mut self, poses: &[([f64; 2], f64)], height_m: f64, obstacles: &[Obstacle]) -> Vec<Option<f64>> {
        let in_plane: Vec<&Obstacle> = obstacles.iter().filter(|o| o.crosses(height_m)).collect();
        let step = ANGLE_STEP_DEG.to_radians();
        poses
            .iter()
            .enumerate()
            .map(|(i, (origin, yaw))| {
                let hit = first_hit(*origin, yaw + i as f64 * step, &in_plane)?;
                self.detects(&hit).then(|| hit.range_m + self.noise.sample(&mut self.rng))
            })
            .collect()
    }

    /// A range of the sensor's own noise model at `range_m` (a return off a part of the host).
    pub fn noisy(&mut self, range_m: f64) -> f64 {
        range_m + self.noise.sample(&mut self.rng)
    }
}

/// Ranges in whole millimetres (the C1's output unit, datasheet Figure 1-4);
/// 0 means no return, so a detected range is never below 1 mm.
pub fn to_mm(ranges: &[Option<f64>]) -> Vec<u16> {
    ranges
        .iter()
        .map(|r| match r {
            Some(m) => (m * 1000.0).round().clamp(1.0, u16::MAX as f64) as u16,
            None => 0,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCAN_Z: f64 = 0.3;

    fn wall(x_face: f64, y0: f64, y1: f64, reflectivity: f64) -> Obstacle {
        let t = 0.12;
        Obstacle {
            footprint: Footprint::Box {
                centre: [x_face + t / 2.0, (y0 + y1) / 2.0],
                size: [t, y1 - y0],
                yaw: 0.0,
            },
            z_m: [0.0, 2.4],
            reflectivity,
        }
    }

    fn white() -> f64 {
        Material::White.reflectivity()
    }

    #[test]
    fn scan_has_the_datasheet_ray_count() {
        assert_eq!(rays_per_scan(), 500);
        assert_eq!(
            (SAMPLE_RATE_HZ / SCAN_RATE_HZ).round() as usize,
            rays_per_scan()
        );
        assert!((range_sigma_m() - 0.010).abs() < 1e-12);
    }

    #[test]
    fn fitted_law_reproduces_both_datasheet_points() {
        let law = RangeLaw::datasheet();
        assert!((law.max_range_m(0.70) - 12.0).abs() < 1e-9);
        assert!((law.max_range_m(0.10) - 6.0).abs() < 1e-9);
        assert!((law.b - 2f64.ln() / 7f64.ln()).abs() < 1e-12);
        assert!((law.a_m - 13.62).abs() < 0.01, "a = {}", law.a_m);
    }

    #[test]
    fn wall_at_known_distance_returns_within_noise() {
        let mut lidar = LidarSim::new(1);
        let scene = [wall(3.0, -2.0, 2.0, white())];
        let n = 400;
        let r: Vec<f64> = (0..n)
            .map(|_| lidar.scan([0.0, 0.0], 0.0, SCAN_Z, &scene)[0].expect("wall must return"))
            .collect();
        let sigma = range_sigma_m();
        assert!(r.iter().all(|x| (x - 3.0).abs() < 5.0 * sigma));
        let mean = r.iter().sum::<f64>() / n as f64;
        let sd = (r.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1) as f64).sqrt();
        assert!(
            (mean - 3.0).abs() < 4.0 * sigma / (n as f64).sqrt(),
            "mean {mean}"
        );
        assert!((sd / sigma - 1.0).abs() < 0.15, "sd {sd}");
        // Off-axis ray: the same plane at 3 / cos(angle).
        let lidar = LidarSim::new(2);
        let a = 20.0 * ANGLE_STEP_DEG.to_radians();
        let refs: Vec<&Obstacle> = scene.iter().collect();
        let h = first_hit([0.0, 0.0], a, &refs).unwrap();
        assert!((h.range_m - 3.0 / a.cos()).abs() < 1e-9);
        assert!(lidar.detects(&h));
    }

    #[test]
    fn door_gap_passes_through() {
        let mut lidar = LidarSim::new(3);
        // Wall at x = 2 with a 0.9 m door centred on the x axis; back wall at x = 5.
        let scene = [
            wall(2.0, -2.0, -0.45, white()),
            wall(2.0, 0.45, 2.0, white()),
            wall(5.0, -3.0, 3.0, white()),
        ];
        let scan = lidar.scan([0.0, 0.0], 0.0, SCAN_Z, &scene);
        let through = scan[0].expect("back wall through the door");
        assert!((through - 5.0).abs() < 5.0 * range_sigma_m(), "{through}");
        // 25 rays (18°) to the left the ray hits the door jamb wall instead.
        let a = 25.0 * ANGLE_STEP_DEG.to_radians();
        let jamb = scan[25].expect("wall beside the door");
        assert!(
            (jamb - 2.0 / a.cos()).abs() < 5.0 * range_sigma_m(),
            "{jamb}"
        );
    }

    #[test]
    fn black_far_target_beyond_6m_gives_no_return() {
        let mut lidar = LidarSim::new(4);
        let black = BLACK_TARGET.reflectivity;
        assert!(lidar.scan([0.0, 0.0], 0.0, SCAN_Z, &[wall(6.5, -1.0, 1.0, black)])[0].is_none());
        assert!(lidar.scan([0.0, 0.0], 0.0, SCAN_Z, &[wall(5.5, -1.0, 1.0, black)])[0].is_some());
        // The same distance on a white wall still returns.
        assert!(lidar.scan([0.0, 0.0], 0.0, SCAN_Z, &[wall(6.5, -1.0, 1.0, white())])[0].is_some());
    }

    #[test]
    fn nothing_inside_the_blind_range() {
        let mut lidar = LidarSim::new(5);
        assert!(
            lidar.scan([0.0, 0.0], 0.0, SCAN_Z, &[wall(0.04, -1.0, 1.0, white())])[0].is_none()
        );
    }

    #[test]
    fn obstacles_below_or_above_the_scan_plane_are_not_seen() {
        let mut lidar = LidarSim::new(6);
        let mut low = wall(1.0, -1.0, 1.0, white());
        low.z_m = [0.0, 0.12];
        let mut high = wall(1.5, -1.0, 1.0, white());
        high.z_m = [2.05, 2.4];
        assert!(lidar.scan([0.0, 0.0], 0.0, SCAN_Z, &[low, high])[0].is_none());
    }

    #[test]
    fn cylinder_returns_its_near_surface() {
        let person = Obstacle {
            footprint: Footprint::Circle {
                centre: [2.0, 0.0],
                radius: 0.15,
            },
            z_m: [0.0, 1.7],
            reflectivity: Material::Fabric.reflectivity(),
        };
        let h = first_hit([0.0, 0.0], 0.0, &[&person]).unwrap();
        assert!((h.range_m - 1.85).abs() < 1e-9);
        assert!((h.cos_incidence - 1.0).abs() < 1e-9);
    }

    /// Lambertian falloff: a dark wall seen almost edge-on drops out first.
    #[test]
    fn grazing_incidence_on_a_dark_surface_drops_out() {
        let lidar = LidarSim::new(7);
        let dark = [wall(
            1.0,
            -40.0,
            40.0,
            Material::DarkFurniture.reflectivity(),
        )];
        let refs: Vec<&Obstacle> = dark.iter().collect();
        let normal = first_hit([0.0, 0.0], 0.0, &refs).unwrap();
        assert!(lidar.detects(&normal));
        let grazing = first_hit([0.0, 0.0], 80f64.to_radians(), &refs).unwrap();
        assert!((grazing.range_m - 1.0 / 80f64.to_radians().cos()).abs() < 1e-9);
        assert!(!lidar.detects(&grazing), "{grazing:?}");
    }

    #[test]
    fn millimetre_output_marks_no_return_as_zero() {
        assert_eq!(to_mm(&[Some(3.0004), None, Some(-0.001)]), vec![3000, 0, 1]);
    }
}
