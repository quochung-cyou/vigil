//! Intel RealSense D435 active IR stereo depth camera, simulated from the
//! shared scene.
//!
//! Sources: RealSense D400 Series Datasheet, Mar 2026 (realsenseai.com;
//! `reference/datasheets/realsense/`) [DS], and the RealSense developer doc
//! "Tuning depth cameras for best performance" (dev.realsenseai.com) [DS].
//!
//! # Geometry
//! - Two global-shutter OV9282 imagers 50 mm apart (Table 3-49); the depth
//!   image is in the **left** imager's rectified frame (section 4.5), the
//!   right imager sits 50 mm along image right.
//! - Depth FOV, HD 16:9: H 87° at 2 m (Table 3-49). The rectified image's
//!   horizontal field H is solved from the datasheet's depth-FOV formula
//!   (section 4.4), FOV(Z) = H/2 + atan(tan(H/2) − B/Z), so that FOV(2 m) =
//!   87°; square pixels give the vertical field (≈ 57°; datasheet 58 ± 3°).
//! - Modes (Table 4-2) and Min-Z (Table 4-12): 1280 × 720 (280 mm),
//!   848 × 480 (195 mm, the dev doc's optimal D435 resolution), 424 × 240
//!   (105 mm).
//! - Depth is Z along the optical axis, 16-bit, 1 mm units; 0 = no depth
//!   (Table 4-2; dev doc "depth unit of 1000um").
//!
//! # What makes a pixel valid
//! One primary ray per pixel from the left imager. Its surface point gets
//! depth only if all hold:
//! 1. Z ≥ Min-Z of the mode [DS].
//! 2. The right imager sees it: inside its image and not occluded. This is
//!    the stereo occlusion and, at the image's left edge, the datasheet's
//!    invalid depth band B·F/Z (section 4.5; tested below).
//! 3. The projector lights it: inside the 90° × 63° field of projection
//!    and not in its shadow. The simulation is of the room at night, where
//!    the projected pattern is the only texture [D].
//! 4. The pattern's return ρ·E_proj is at least `RETURN_FRACTION` of the
//!    return of the datasheet's depth-KPI target (white, texture-less, 2 m,
//!    default 150 mW; Table 4-15 note 4) [D]: no OV9282 sensitivity data is
//!    published there, so the matcher's limit is anchored to the condition
//!    the datasheet guarantees (≥ 99 % fill) with a margin. With ρ = 0.80
//!    (`Material::WhiteWall`) a white wall facing the camera stays valid to
//!    4 m, dark furniture (ρ = 0.15) to 1.7 m.
//! 5. The surface is seen at less than `MAX_INCIDENCE_DEG` from its normal
//!    [D]: beyond it the pattern smears across the matching window.
//!
//! # Noise
//! Stereo depth z = f·B/d, so a disparity error σ_d gives
//! σ_z = z²·σ_d/(f·B) [P]. σ_d = 0.08 px, the value of the dev doc's D435
//! RMS-error curves ("Both are for subpixel=0.08") [DS]. Gaussian, one
//! independent draw per pixel and frame (seeded ChaCha8); the D4's spatial
//! filtering and its correlated matching errors are not modelled.
//!
//! The left imager's 8-bit output (`ir`) is the projector's return relative
//! to twice the KPI target's, gamma 2.2: a display of what the matcher had
//! to work with, not a radiometric camera model.

use crate::geometry::{Ray, V3};
use crate::lens::{CameraPose, Lens, Pinhole};
use crate::projector::{IrProjector, D435_DEFAULT_POWER_W};
use crate::render::{MAX_RANGE_M, SHADOW_OFFSET_M};
use crate::scene::{Class, Material, Scene};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use rand_distr::StandardNormal;
use rayon::prelude::*;

/// Stereo baseline, m [DS: Table 3-49].
pub const BASELINE_M: f64 = 0.050;
/// Depth FOV of the HD (16:9) modes at 2 m, H, degrees [DS: Table 3-49].
pub const DEPTH_HFOV_AT_2M_DEG: f64 = 87.0;
/// Distance at which the depth FOV is specified, m [DS: Table 3-49 note 2].
pub const DEPTH_FOV_DISTANCE_M: f64 = 2.0;
/// Subpixel (disparity) RMS error, px [DS: dev doc].
pub const SUBPIXEL_RMS_PX: f64 = 0.08;
/// OV9282 imager: 1280 px across a 90° field with a 1.93 mm lens [DS:
/// Table 3-13], so the pixel pitch is 1.93 mm · tan 45° / 640 = 3.02 µm [P].
pub const IMAGER_PIXEL_PITCH_M: f64 = 1.93e-3 / 640.0;
/// Depth-KPI target distance, m [DS: Table 4-15, D43x "<= 2 Meters"].
pub const KPI_DISTANCE_M: f64 = 2.0;
/// Fraction of the KPI target's return below which matching fails [D].
pub const RETURN_FRACTION: f64 = 0.25;
/// Surfaces seen more obliquely than this from their normal get no depth, degrees [D].
pub const MAX_INCIDENCE_DEG: f64 = 80.0;

/// A depth stream mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct D435Mode {
    pub width: u32,
    pub height: u32,
    /// Frame rates the mode offers, fps [DS: Table 4-2].
    pub fps: &'static [u32],
    /// Minimum depth, m [DS: Table 4-12].
    pub min_z_m: f64,
}

impl D435Mode {
    pub const HD: D435Mode = D435Mode {
        width: 1280,
        height: 720,
        fps: &[6, 15, 30],
        min_z_m: 0.280,
    };
    /// The D435's optimal depth resolution (dev doc).
    pub const OPTIMAL: D435Mode = D435Mode {
        width: 848,
        height: 480,
        fps: &[6, 15, 30, 60, 90],
        min_z_m: 0.195,
    };
    pub const LOW: D435Mode = D435Mode {
        width: 424,
        height: 240,
        fps: &[6, 15, 30, 60, 90],
        min_z_m: 0.105,
    };
}

/// Pinhole intrinsics of a depth image, pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Intrinsics {
    pub width: u32,
    pub height: u32,
    pub fx: f64,
    pub fy: f64,
    pub cx: f64,
    pub cy: f64,
}

impl Intrinsics {
    /// Camera-frame point (x right, y down, z forward) at pixel centre (i, j) and depth z.
    pub fn unproject(&self, i: u32, j: u32, z: f64) -> [f64; 3] {
        let (u, v) = (i as f64 + 0.5, j as f64 + 0.5);
        [(u - self.cx) / self.fx * z, (v - self.cy) / self.fy * z, z]
    }
}

/// The rectified horizontal field (degrees) whose depth FOV at `z` is `fov_deg`:
/// solves FOV(Z) = H/2 + atan(tan(H/2) − B/Z) (datasheet section 4.4) by bisection.
pub fn rectified_hfov_deg(fov_deg: f64, z: f64) -> f64 {
    let fov = |h: f64| {
        let half = h.to_radians() / 2.0;
        (half + (half.tan() - BASELINE_M / z).atan()).to_degrees()
    };
    let (mut lo, mut hi) = (fov_deg, fov_deg + 10.0);
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        if fov(mid) < fov_deg {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// One depth frame.
#[derive(Clone, Debug)]
pub struct DepthFrame {
    pub intrinsics: Intrinsics,
    /// The left imager at capture, world frame (simulation truth: the
    /// product uses its own mount calibration and robot pose instead).
    pub pose: CameraPose,
    /// Row-major Z, mm; 0 = no depth.
    pub depth_mm: Vec<u16>,
    /// Left imager, 8-bit: the projector's return (see the module notes).
    pub ir: Vec<u8>,
    /// `Class` per pixel: labels for scoring only, never for the product.
    pub truth_class: Vec<u8>,
}

impl DepthFrame {
    pub fn len(&self) -> usize {
        self.depth_mm.len()
    }
    pub fn is_empty(&self) -> bool {
        self.depth_mm.is_empty()
    }

    /// Fraction of pixels with depth.
    pub fn fill_rate(&self) -> f64 {
        self.depth_mm.iter().filter(|&&d| d > 0).count() as f64 / self.len().max(1) as f64
    }

    /// Valid pixels as camera-frame points (x right, y down, z forward), m.
    pub fn points_sensor(&self) -> Vec<[f32; 3]> {
        let k = self.intrinsics;
        let mut out = Vec::new();
        for j in 0..k.height {
            for i in 0..k.width {
                let d = self.depth_mm[(j * k.width + i) as usize];
                if d > 0 {
                    let p = k.unproject(i, j, d as f64 / 1000.0);
                    out.push([p[0] as f32, p[1] as f32, p[2] as f32]);
                }
            }
        }
        out
    }

    /// Valid pixels as world points, m.
    pub fn points(&self) -> Vec<[f32; 3]> {
        self.points_sensor()
            .into_iter()
            .map(|c| {
                let w = self.pose.to_world(V3::new(c[0] as f64, c[1] as f64, c[2] as f64));
                [w.x as f32, w.y as f32, w.z as f32]
            })
            .collect()
    }

    /// The RealSense decimation filter: each k × k block becomes one pixel
    /// holding the median of its valid depths (0 if none); IR is the block
    /// mean, the class that of the median pixel. Intrinsics scale by 1/k.
    pub fn decimated(&self, k: u32) -> DepthFrame {
        let k = k.max(1);
        let s = self.intrinsics;
        let (w, h) = (s.width / k, s.height / k);
        let mut depth = vec![0u16; (w * h) as usize];
        let mut ir = vec![0u8; (w * h) as usize];
        let mut class = vec![0u8; (w * h) as usize];
        let mut block: Vec<(u16, u8)> = Vec::with_capacity((k * k) as usize);
        for j in 0..h {
            for i in 0..w {
                block.clear();
                let mut ir_sum = 0u32;
                for b in 0..k {
                    for a in 0..k {
                        let idx = ((j * k + b) * s.width + i * k + a) as usize;
                        ir_sum += self.ir[idx] as u32;
                        if self.depth_mm[idx] > 0 {
                            block.push((self.depth_mm[idx], self.truth_class[idx]));
                        }
                    }
                }
                let o = (j * w + i) as usize;
                ir[o] = (ir_sum / (k * k)) as u8;
                if !block.is_empty() {
                    block.sort_unstable();
                    // The median; for an even count the mean of the two middle values
                    // (taking either one alone biases the depth by ~0.3 σ).
                    let n = block.len();
                    let (lo, hi) = (block[(n - 1) / 2], block[n / 2]);
                    depth[o] = ((lo.0 as u32 + hi.0 as u32 + 1) / 2) as u16;
                    class[o] = lo.1;
                }
            }
        }
        DepthFrame {
            intrinsics: Intrinsics {
                width: w,
                height: h,
                fx: s.fx / k as f64,
                fy: s.fy / k as f64,
                cx: s.cx / k as f64,
                cy: s.cy / k as f64,
            },
            pose: self.pose,
            depth_mm: depth,
            ir,
            truth_class: class,
        }
    }
}

/// Why a pixel has no depth (for tests and diagnostics).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    NoSurface,
    BelowMinZ,
    NotSeenByRightImager,
    NotLitByProjector,
    WeakReturn,
    Oblique,
}

/// The simulated camera.
#[derive(Clone, Copy, Debug)]
pub struct D435 {
    pub mode: D435Mode,
    /// Laser power, W (default 150 mW [DS]).
    pub laser_power_w: f64,
    pub subpixel_rms_px: f64,
    pub seed: u64,
}

impl D435 {
    pub fn new(mode: D435Mode, seed: u64) -> Self {
        D435 {
            mode,
            laser_power_w: D435_DEFAULT_POWER_W,
            subpixel_rms_px: SUBPIXEL_RMS_PX,
            seed,
        }
    }

    /// The rectified left imager of this mode at `pose`.
    pub fn left(&self, pose: &CameraPose) -> Pinhole {
        let h = rectified_hfov_deg(DEPTH_HFOV_AT_2M_DEG, DEPTH_FOV_DISTANCE_M);
        // The OV9282's 1280 px span the 90° field; other modes scale the pitch.
        let pitch = IMAGER_PIXEL_PITCH_M * 1280.0 / self.mode.width as f64;
        Pinhole::with_hfov(self.mode.width, self.mode.height, h, *pose, pitch)
    }

    pub fn intrinsics(&self) -> Intrinsics {
        let p = self.left(&CameraPose::looking(V3::ZERO, V3::new(1.0, 0.0, 0.0)));
        Intrinsics {
            width: p.width,
            height: p.height,
            fx: p.fx,
            fy: p.fy,
            cx: p.cx,
            cy: p.cy,
        }
    }

    /// The right imager: 50 mm along image right of the left one.
    pub fn right(&self, pose: &CameraPose) -> Pinhole {
        Pinhole {
            pose: pose.shifted_right(BASELINE_M),
            ..self.left(pose)
        }
    }

    /// The projector, midway between the imagers (datasheet layout: right
    /// imager, projector, left imager) [D], aimed along the optical axis.
    pub fn projector(&self, pose: &CameraPose) -> IrProjector {
        let mut p = IrProjector::d435(pose.shifted_right(BASELINE_M / 2.0));
        p.intensity_w_sr *= self.laser_power_w / p.power_w;
        p.power_w = self.laser_power_w;
        p
    }

    /// Projector return ρ·E of the KPI target (white, 2 m, on axis, default power), W/m².
    pub fn kpi_return(&self) -> f64 {
        let reference = IrProjector::d435(CameraPose::looking(V3::ZERO, V3::new(1.0, 0.0, 0.0)));
        Material::WhiteWall.reflectance() * reference.intensity_w_sr / (KPI_DISTANCE_M * KPI_DISTANCE_M)
    }

    /// σ_z at depth `z`, m.
    pub fn depth_sigma_m(&self, z: f64) -> f64 {
        z * z * self.subpixel_rms_px / (self.intrinsics().fx * BASELINE_M)
    }

    /// Depth (m), IR return and truth class of one pixel, or why it has none.
    fn pixel(
        &self,
        scene: &Scene,
        left: &Pinhole,
        right: &Pinhole,
        proj: &IrProjector,
        i: u32,
        j: u32,
    ) -> Result<(f64, f64, Class), (Invalid, Class)> {
        let ray = Ray {
            o: left.pose.position,
            d: Lens::ray_dir(left, i as f64 + 0.5, j as f64 + 0.5),
        };
        let Some(hit) = scene.intersect(&ray, MAX_RANGE_M) else {
            return Err((Invalid::NoSurface, Class::None));
        };
        let class = hit.class;
        let z = left.pose.to_camera(hit.p).z;
        if z < self.mode.min_z_m {
            return Err((Invalid::BelowMinZ, class));
        }
        let origin = hit.p - ray.d * SHADOW_OFFSET_M;
        let blocked = |to: V3| {
            let d = to - origin;
            let dist = d.norm();
            scene.occluded(
                &Ray {
                    o: origin,
                    d: d * (1.0 / dist),
                },
                dist - SHADOW_OFFSET_M,
            )
        };
        match right.project_point(hit.p) {
            Some((u, v, _)) if right.inside(u, v) && !blocked(right.pose.position) => {}
            _ => return Err((Invalid::NotSeenByRightImager, class)),
        }
        if !proj.covers(hit.p) || blocked(proj.pose.position) {
            return Err((Invalid::NotLitByProjector, class));
        }
        let ret = hit.rho * proj.irradiance(hit.p, hit.n);
        if ret < RETURN_FRACTION * self.kpi_return() {
            return Err((Invalid::WeakReturn, class));
        }
        if (-ray.d).dot(hit.n) < MAX_INCIDENCE_DEG.to_radians().cos() {
            return Err((Invalid::Oblique, class));
        }
        Ok((z, ret, class))
    }

    /// Why each pixel has no depth (`None` where it has), noise-free.
    pub fn diagnose(&self, scene: &Scene, pose: &CameraPose) -> Vec<Option<Invalid>> {
        let (left, right, proj) = (self.left(pose), self.right(pose), self.projector(pose));
        let (w, h) = (self.mode.width, self.mode.height);
        (0..w * h)
            .into_par_iter()
            .map(|k| self.pixel(scene, &left, &right, &proj, k % w, k / w).err().map(|e| e.0))
            .collect()
    }

    /// Capture frame `index` of `scene` with the left imager at `pose`.
    pub fn capture(&self, scene: &Scene, pose: &CameraPose, index: u32) -> DepthFrame {
        let (left, right, proj) = (self.left(pose), self.right(pose), self.projector(pose));
        let (w, h) = (self.mode.width as usize, self.mode.height as usize);
        let ir_full = 2.0 * self.kpi_return();
        let fb = left.fx * BASELINE_M;
        let mut depth = vec![0u16; w * h];
        let mut ir = vec![0u8; w * h];
        let mut class = vec![0u8; w * h];
        depth
            .par_chunks_mut(w)
            .zip(ir.par_chunks_mut(w))
            .zip(class.par_chunks_mut(w))
            .enumerate()
            .for_each(|(j, ((drow, irow), crow))| {
                let mut rng = ChaCha8Rng::seed_from_u64(self.seed);
                rng.set_stream(((index as u64) << 32) | j as u64);
                for i in 0..w {
                    match self.pixel(scene, &left, &right, &proj, i as u32, j as u32) {
                        Ok((z, ret, c)) => {
                            let n: f64 = rng.sample(StandardNormal);
                            let zn = z + n * z * z * self.subpixel_rms_px / fb;
                            drow[i] = (zn * 1000.0).round().clamp(1.0, u16::MAX as f64) as u16;
                            irow[i] = (255.0 * (ret / ir_full).clamp(0.0, 1.0).powf(1.0 / 2.2)).round() as u8;
                            crow[i] = c as u8;
                        }
                        Err((_, c)) => crow[i] = c as u8,
                    }
                }
            });
        DepthFrame {
            intrinsics: Intrinsics {
                width: left.width,
                height: left.height,
                fx: left.fx,
                fy: left.fy,
                cx: left.cx,
                cy: left.cy,
            },
            pose: *pose,
            depth_mm: depth,
            ir,
            truth_class: class,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Shape;
    use crate::scene::{Object, Prim};

    /// A large wall facing the camera at distance `z` (camera at the origin looking +x).
    fn wall(z: f64, material: Material) -> Scene {
        Scene {
            objects: vec![Object::new(
                Class::Wall,
                vec![Prim::new(
                    Shape::Box {
                        c: V3::new(z + 0.05, 0.0, 0.0),
                        half: V3::new(0.05, 50.0, 50.0),
                        yaw: 0.0,
                    },
                    material,
                )],
            )],
        }
    }

    fn pose() -> CameraPose {
        CameraPose::looking(V3::ZERO, V3::new(1.0, 0.0, 0.0))
    }

    #[test]
    fn rectified_field_reproduces_the_datasheet_depth_fov() {
        let h = rectified_hfov_deg(87.0, 2.0);
        let half = h.to_radians() / 2.0;
        let fov = (half + (half.tan() - BASELINE_M / 2.0).atan()).to_degrees();
        assert!((fov - 87.0).abs() < 1e-9, "{h} -> {fov}");
        assert!(h > 87.0 && h < 90.0, "between the depth FOV and the imager's 90°: {h}");
        let cam = D435::new(D435Mode::HD, 1);
        let [_, v] = cam.left(&pose()).fov_deg();
        assert!((v - 58.0).abs() < 3.0, "vertical {v}° within the datasheet's 58 ± 3°");
    }

    /// Datasheet Table 4-15 (D43x, HD, ≤ 2 m, 80 % ROI, white texture-less
    /// target, 150 mW): fill rate ≥ 99 %, RMS error (spatial noise) ≤ 2 %,
    /// Z accuracy within ± 2 %.
    #[test]
    fn white_wall_at_two_metres_meets_the_depth_kpis() {
        let cam = D435::new(D435Mode::HD, 11);
        let f = cam.capture(&wall(2.0, Material::WhiteWall), &pose(), 0);
        let k = f.intrinsics;
        let (x0, x1) = ((k.width as f64 * 0.1) as u32, (k.width as f64 * 0.9) as u32);
        let (y0, y1) = ((k.height as f64 * 0.1) as u32, (k.height as f64 * 0.9) as u32);
        let mut z = Vec::new();
        for j in y0..y1 {
            for i in x0..x1 {
                z.push(f.depth_mm[(j * k.width + i) as usize]);
            }
        }
        let valid: Vec<f64> = z.iter().filter(|&&d| d > 0).map(|&d| d as f64 / 1000.0).collect();
        let fill = valid.len() as f64 / z.len() as f64;
        let mean = valid.iter().sum::<f64>() / valid.len() as f64;
        let rms = (valid.iter().map(|d| (d - 2.0).powi(2)).sum::<f64>() / valid.len() as f64).sqrt();
        assert!(fill >= 0.99, "fill {fill}");
        assert!((mean - 2.0).abs() / 2.0 <= 0.02, "accuracy {mean}");
        assert!(rms / 2.0 <= 0.02, "rms {rms}");
        // And the noise is the stereo law's: σ = z²·σd/(f·B) ≈ 9.6 mm at 2 m.
        let sigma = cam.depth_sigma_m(2.0);
        assert!((rms / sigma - 1.0).abs() < 0.05, "rms {rms} vs σ {sigma}");
    }

    /// Section 4.5: the left band without depth is B·F/Z pixels wide.
    #[test]
    fn left_invalid_band_matches_the_datasheet_formula() {
        let cam = D435::new(D435Mode::HD, 3);
        for z in [0.6, 1.0, 2.0] {
            let why = cam.diagnose(&wall(z, Material::WhiteWall), &pose());
            let k = cam.intrinsics();
            let row = k.height / 2;
            let band = (0..k.width)
                .take_while(|&i| why[(row * k.width + i) as usize] == Some(Invalid::NotSeenByRightImager))
                .count() as f64;
            let expect = BASELINE_M * k.fx / z;
            assert!((band - expect).abs() <= 1.0, "z {z}: band {band} px, formula {expect:.1}");
        }
    }

    #[test]
    fn min_z_dark_surfaces_and_stereo_shadows() {
        let cam = D435::new(D435Mode::OPTIMAL, 5);
        let centre = |s: &Scene| {
            let why = cam.diagnose(s, &pose());
            let k = cam.intrinsics();
            why[((k.height / 2) * k.width + k.width / 2) as usize]
        };
        assert_eq!(centre(&wall(0.15, Material::WhiteWall)), Some(Invalid::BelowMinZ));
        assert_eq!(centre(&wall(0.25, Material::WhiteWall)), None);
        // White to 4 m (= 2 m · √(1/0.25)), dark furniture to 1.73 m.
        assert_eq!(centre(&wall(3.9, Material::WhiteWall)), None);
        assert_eq!(centre(&wall(4.1, Material::WhiteWall)), Some(Invalid::WeakReturn));
        assert_eq!(centre(&wall(1.6, Material::DarkFurniture)), None);
        assert_eq!(centre(&wall(1.9, Material::DarkFurniture)), Some(Invalid::WeakReturn));
        // A post in front of the wall hides a strip of wall from the right
        // imager: that strip, just left of the post in the image, has no depth.
        let mut s = wall(2.0, Material::WhiteWall);
        s.objects.push(Object::new(
            Class::Furniture,
            vec![Prim::new(
                Shape::Box {
                    c: V3::new(1.0, 0.0, 0.0),
                    half: V3::new(0.05, 0.05, 5.0),
                    yaw: 0.0,
                },
                Material::WhiteWall,
            )],
        ));
        let why = cam.diagnose(&s, &pose());
        let k = cam.intrinsics();
        let row = &why[((k.height / 2) * k.width) as usize..((k.height / 2 + 1) * k.width) as usize];
        let shadowed = row.iter().filter(|w| **w == Some(Invalid::NotSeenByRightImager)).count();
        // Beyond the left band, the post's stereo shadow: B·f·(1/z_post − 1/z_wall) ≈ 11 px at f ≈ 442.
        let band = (BASELINE_M * k.fx / 2.0).round() as usize;
        let expect = BASELINE_M * k.fx * (1.0 / 0.95 - 1.0 / 2.0);
        assert!(
            ((shadowed - band) as f64 - expect).abs() <= 2.0,
            "shadow {} px, expected {expect:.1}",
            shadowed - band
        );
    }

    #[test]
    fn points_lie_on_the_wall_and_decimation_keeps_geometry() {
        let cam = D435::new(D435Mode::OPTIMAL, 9);
        let p = CameraPose::looking(V3::new(1.0, 2.0, 0.28), V3::new(0.0, 1.0, 0.0));
        let mut s = wall(0.0, Material::WhiteWall);
        // Rotate the setup: a wall at y = 4.5 facing −y.
        s.objects[0] = Object::new(
            Class::Wall,
            vec![Prim::new(
                Shape::Box {
                    c: V3::new(0.0, 4.55, 0.0),
                    half: V3::new(50.0, 0.05, 50.0),
                    yaw: 0.0,
                },
                Material::WhiteWall,
            )],
        );
        let f = cam.capture(&s, &p, 0);
        let pts = f.points();
        assert!(!pts.is_empty());
        let worst = pts.iter().map(|q| (q[1] - 4.5).abs()).fold(0.0f32, f32::max);
        // Within 5 σ of the stereo noise at 2.5 m (σ ≈ 22.6 mm) plus the 1 mm step.
        assert!(worst < 5.0 * cam.depth_sigma_m(2.5) as f32 + 0.001, "worst {worst}");
        let d = f.decimated(2);
        assert_eq!((d.intrinsics.width, d.intrinsics.height), (424, 240));
        let mean = |v: &[[f32; 3]]| v.iter().map(|q| q[1] as f64).sum::<f64>() / v.len() as f64;
        let (mf, md) = (mean(&pts), mean(&d.points()));
        assert!((md - 4.5).abs() < 0.005 && (mf - 4.5).abs() < 0.005, "mean {mf} / decimated {md}");
        // A block has depth if any of its pixels has: decimation never loses coverage.
        assert!(d.fill_rate() >= f.fill_rate(), "fill {} -> {}", f.fill_rate(), d.fill_rate());
    }
}
