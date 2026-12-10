//! Raspberry Pi Camera Module 3 Wide NoIR as an ideal equidistant fisheye.
//!
//! Brief (reference/datasheets/raspberrypi/camera-module-3-product-brief.txt) [DS]:
//! Sony IMX708, 4608 × 2592 px, 1.4 µm pixels, F2.2, focal length 2.75 mm,
//! field of view 120° diagonal / 102° horizontal / 67° vertical, no IR-cut
//! filter on NoIR variants.
//!
//! Model:
//! - Rendered at 1152 × 648, i.e. 4 × 4 binning to a 5.6 µm effective pixel [D].
//! - Mapping r = f·θ (equidistant) with f chosen so the horizontal edge is at
//!   102°/2 [D]. The lens's real distortion curve is not published
//!   [DS pending]. The brief's three angles do not fit one equidistant f:
//!   with f matched to 102° H this model gives ≈57° V and ≈117° D (brief: 67°,
//!   120°), and f·pitch ≈ 3.6 mm rather than 2.75 mm.
//! - Principal point at the image centre; pixel (i, j) spans [i, i+1) × [j, j+1),
//!   so its centre is (i + ½, j + ½). No roll: image x is horizontal.
//! - The real-video plan's installation spread (RV-A,
//!   docs/results/perception_realvideo_preregistration.md) draws other units:
//!   `Fisheye::installed` blends this mapping with a Kannala–Brandt one fitted
//!   to 102° H and 67° V (`kb3_through`), scales the focal length and rolls the
//!   image (`LensSpread`). Its nominal values give this camera bit for bit.

use crate::geometry::V3;

/// IMX708 native pixel pitch, m [DS].
pub const NATIVE_PITCH_M: f64 = 1.4e-6;
/// IMX708 active array, pixels [DS].
pub const NATIVE_SIZE_PX: [u32; 2] = [4608, 2592];
/// Binning factor per axis for the rendered image [D].
pub const BINNING: u32 = 4;
/// Lens f-number [DS].
pub const F_NUMBER: f64 = 2.2;
/// Stated focal length, m [DS] (reported; the mapping uses the FOV instead).
pub const FOCAL_LENGTH_M: f64 = 2.75e-3;
/// Stated full fields of view [horizontal, vertical, diagonal], degrees [DS].
pub const FOV_DEG: [f64; 3] = [102.0, 67.0, 120.0];

/// How the image-plane irradiance falls off with the field angle θ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelIllum {
    /// cos⁴θ, the thin-lens rectilinear law [D] (the brief's choice).
    Cos4,
    /// cos θ · sin θ / θ: an ideal equidistant lens with a fixed circular
    /// pupil (solid angle per pixel ∝ sin θ/θ, pupil foreshortening cos θ).
    /// Offered for comparison; the real curve is [DS pending].
    EquidistantPupil,
}

impl RelIllum {
    pub fn factor(self, theta: f64) -> f64 {
        match self {
            RelIllum::Cos4 => theta.cos().powi(4),
            RelIllum::EquidistantPupil if theta < 1e-9 => 1.0,
            RelIllum::EquidistantPupil => theta.cos() * theta.sin() / theta,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            RelIllum::Cos4 => "cos4",
            RelIllum::EquidistantPupil => "equidistant-pupil",
        }
    }
}

/// One unit's lens and image roll in the real-video plan's installation
/// spread (RV-A, "The lens"): r(θ) = s·[(1 − w)·r_eq(θ) + w·r_kb(θ)], with
/// r_eq the renderer's equidistant mapping (`Fisheye::matching_hfov`), r_kb
/// the Kannala–Brandt mapping through the brief's 102° H and 67° V
/// (`kb3_through`) and s the focal length's scale; then the image rolled
/// about the optical axis. The plan draws w, s and the roll (vigil-perception-lab
/// sampler `draw_spread`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LensSpread {
    /// w: the weight on r_kb (0: the equidistant lens; 1: the brief-matched one).
    pub kb_weight: f64,
    /// s: the focal length's scale (1: nominal).
    pub focal_scale: f64,
    /// The image's roll about the optical axis, rad: image right turned
    /// towards image down by this (0: image right horizontal).
    pub roll_rad: f64,
}

impl LensSpread {
    /// Today's lens: equidistant, the nominal focal length, no roll.
    pub const NOMINAL: LensSpread = LensSpread { kb_weight: 0.0, focal_scale: 1.0, roll_rad: 0.0 };
}

/// (f, k) of the one-coefficient Kannala–Brandt mapping r = f·(θ + k·θ³)
/// (Kannala and Brandt, IEEE TPAMI 28(8), 2006) whose horizontal and vertical
/// image edges sit at half of `hfov_deg` and `vfov_deg`: the closed form of
/// tools/perception/realgap/lens.py `fit_kb3`. At 320 × 180 through the
/// brief's 102° and 67° it is f 134.33 px, k 0.4267 (lens.py; a test pins them).
pub fn kb3_through(width: u32, height: u32, hfov_deg: f64, vfov_deg: f64) -> (f64, f64) {
    let (th, tv) = ((hfov_deg / 2.0).to_radians(), (vfov_deg / 2.0).to_radians());
    let (rh, rv) = (width as f64 / 2.0, height as f64 / 2.0);
    let k = (rh * tv - rv * th) / (rv * th.powi(3) - rh * tv.powi(3));
    (rh / (th + k * th.powi(3)), k)
}

/// Newton steps at most when a mapping with a cubic term is inverted
/// (`Fisheye::field_angle_at`) [D: it converges quadratically, in about six].
const NEWTON_STEPS: usize = 50;

/// A fisheye camera with its pose: equidistant (`matching_hfov`), or with a
/// cubic term (`installed`).
#[derive(Clone, Copy, Debug)]
pub struct Fisheye {
    pub width: u32,
    pub height: u32,
    /// Focal length in pixels: r = f·(θ + k3·θ³), so r = f·θ when k3 is 0.
    pub f_px: f64,
    /// The mapping's cubic term, ≥ 0 (0: the equidistant lens).
    pub k3: f64,
    pub cx: f64,
    pub cy: f64,
    pub position: V3,
    /// Optical axis (unit), image right and image down (unit, orthogonal).
    pub axis: V3,
    pub right: V3,
    pub down: V3,
}

impl Fisheye {
    /// A `width` × `height` equidistant camera whose horizontal edges sit at
    /// ±`hfov_deg`/2, with no roll.
    pub fn matching_hfov(width: u32, height: u32, hfov_deg: f64, position: V3, axis: V3) -> Self {
        let axis = axis.normalized();
        // Image right is horizontal; a camera looking straight down uses east.
        let r = axis.cross(V3::Z);
        let right = if r.norm() < 1e-9 {
            V3::new(1.0, 0.0, 0.0)
        } else {
            r.normalized()
        };
        let down = axis.cross(right);
        Fisheye {
            width,
            height,
            f_px: (width as f64 / 2.0) / (hfov_deg.to_radians() / 2.0),
            k3: 0.0,
            cx: width as f64 / 2.0,
            cy: height as f64 / 2.0,
            position,
            axis,
            right,
            down,
        }
    }

    /// `matching_hfov(width, height, fov_deg[0], ..)`'s camera with `lens`'s
    /// mapping and roll (RV-A): f_px and k3 such that f_px·(θ + k3·θ³) =
    /// s·[(1 − w)·f_eq·θ + w·f_kb·(θ + k·θ³)], with f_eq `matching_hfov`'s
    /// focal length and (f_kb, k) `kb3_through(width, height, fov_deg[0],
    /// fov_deg[1])`; then image right turned towards image down by the roll.
    /// `LensSpread::NOMINAL` gives `matching_hfov`'s camera bit for bit.
    pub fn installed(width: u32, height: u32, fov_deg: [f64; 2], position: V3, axis: V3, lens: &LensSpread) -> Self {
        let mut cam = Fisheye::matching_hfov(width, height, fov_deg[0], position, axis);
        let (f_kb, k) = kb3_through(width, height, fov_deg[0], fov_deg[1]);
        let w = lens.kb_weight;
        let linear = (1.0 - w) * cam.f_px + w * f_kb;
        cam.f_px = lens.focal_scale * linear;
        cam.k3 = w * f_kb * k / linear;
        // No roll leaves the basis untouched (a rotation by 0 could flip a zero's sign).
        if lens.roll_rad != 0.0 {
            let (s, c) = lens.roll_rad.sin_cos();
            let (right, down) = (cam.right, cam.down);
            cam.right = right * c + down * s;
            cam.down = down * c - right * s;
        }
        cam
    }

    /// Image radius of field angle `theta`, pixels: f_px·(θ + k3·θ³).
    pub fn radius(&self, theta: f64) -> f64 {
        self.f_px * (theta + self.k3 * theta * theta * theta)
    }

    /// Field angle at image radius `r`, radians: the inverse of `radius`;
    /// r / f_px for the equidistant lens. With k3 > 0, g(θ) = θ + k3·θ³ − r/f
    /// rises and is convex, so Newton's method from θ = r/f (where g ≥ 0)
    /// descends to the root without overshooting.
    pub fn field_angle_at(&self, r: f64) -> f64 {
        let t0 = r / self.f_px;
        if self.k3 == 0.0 {
            return t0;
        }
        let mut t = t0;
        for _ in 0..NEWTON_STEPS {
            let step = (t + self.k3 * t * t * t - t0) / (1.0 + 3.0 * self.k3 * t * t);
            t -= step;
            if step.abs() <= 1e-15 * t.max(1.0) {
                break;
            }
        }
        t
    }

    /// Effective pixel pitch for this resolution, m (the sensor width spread over `width`).
    pub fn pixel_pitch_m(&self) -> f64 {
        NATIVE_PITCH_M * NATIVE_SIZE_PX[0] as f64 / self.width as f64
    }

    /// Unit ray direction through image point (u, v), pixels.
    pub fn ray_dir(&self, u: f64, v: f64) -> V3 {
        let (dx, dy) = (u - self.cx, v - self.cy);
        let r = (dx * dx + dy * dy).sqrt();
        let theta = self.field_angle_at(r);
        if r < 1e-12 {
            return self.axis;
        }
        let (s, c) = theta.sin_cos();
        self.axis * c + (self.right * (dx / r) + self.down * (dy / r)) * s
    }

    /// Image point of a direction, or `None` behind the 180° image circle.
    pub fn project(&self, dir: V3) -> Option<(f64, f64)> {
        let d = dir.normalized();
        let theta = d.dot(self.axis).clamp(-1.0, 1.0).acos();
        if theta >= std::f64::consts::PI {
            return None;
        }
        let (x, y) = (d.dot(self.right), d.dot(self.down));
        let rho = (x * x + y * y).sqrt();
        if rho < 1e-15 {
            return Some((self.cx, self.cy));
        }
        let r = self.radius(theta);
        Some((self.cx + r * x / rho, self.cy + r * y / rho))
    }

    /// Angle between a direction and the optical axis, radians.
    pub fn field_angle(&self, dir: V3) -> f64 {
        dir.dot(self.axis).clamp(-1.0, 1.0).acos()
    }

    /// Full field of view this mapping actually covers [H, V, D], degrees.
    pub fn covered_fov_deg(&self) -> [f64; 3] {
        let (w, h) = (self.width as f64 / 2.0, self.height as f64 / 2.0);
        let deg = |r: f64| 2.0 * self.field_angle_at(r).to_degrees();
        [deg(w), deg(h), deg((w * w + h * h).sqrt())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam() -> Fisheye {
        Fisheye::matching_hfov(
            1152,
            648,
            FOV_DEG[0],
            V3::new(4.38, 0.12, 2.36),
            V3::new(-0.62, 0.55, -0.56),
        )
    }

    #[test]
    fn fisheye_round_trip() {
        let c = cam();
        for &(u, v) in &[
            (0.5, 0.5),
            (576.0, 324.0),
            (1151.5, 647.5),
            (100.25, 600.75),
            (900.0, 30.0),
        ] {
            let d = c.ray_dir(u, v);
            assert!((d.norm() - 1.0).abs() < 1e-12);
            let (pu, pv) = c.project(d).unwrap();
            assert!(
                (pu - u).abs() < 1e-9 && (pv - v).abs() < 1e-9,
                "({u},{v}) -> ({pu},{pv})"
            );
        }
    }

    #[test]
    fn horizontal_edge_is_at_half_the_stated_fov() {
        let c = cam();
        let edge = c.ray_dir(0.0, c.cy);
        assert!((c.field_angle(edge).to_degrees() - 51.0).abs() < 1e-9);
        let [h, v, d] = c.covered_fov_deg();
        assert!((h - 102.0).abs() < 1e-9);
        assert!(
            (v - 57.4).abs() < 0.1 && (d - 117.0).abs() < 0.1,
            "v {v} d {d}"
        );
        // No roll: the image's right vector is horizontal.
        assert!(c.right.z.abs() < 1e-12);
    }

    /// The product camera's size and pose (vigil-perception spec 320 × 180; vigil-hw room.rs INSTALL).
    fn product(lens: &LensSpread) -> Fisheye {
        Fisheye::installed(320, 180, [FOV_DEG[0], FOV_DEG[1]], V3::new(4.38, 0.12, 2.36), V3::new(-0.62, 0.55, -0.56), lens)
    }

    fn bits(c: &Fisheye) -> Vec<u64> {
        let v = |p: V3| [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()];
        let mut b = vec![c.width as u64, c.height as u64, c.f_px.to_bits(), c.k3.to_bits(), c.cx.to_bits(), c.cy.to_bits()];
        for p in [c.position, c.axis, c.right, c.down] {
            b.extend(v(p));
        }
        b
    }

    /// RV-A: "With w = 0, focal scale 1 and roll 0, vigil-optics' mapping is
    /// today's equidistant lens". The nominal lens spread is
    /// `matching_hfov`'s camera bit for bit, and its rays and projections are
    /// today's formulas (θ = r / f, r = f·θ, as they stood) bit for bit.
    #[test]
    fn the_nominal_lens_spread_is_todays_equidistant_lens_bit_for_bit() {
        let (pos, axis) = (V3::new(4.38, 0.12, 2.36), V3::new(-0.62, 0.55, -0.56));
        let today = Fisheye::matching_hfov(320, 180, FOV_DEG[0], pos, axis);
        assert_eq!(today.k3.to_bits(), 0.0f64.to_bits());
        let nominal = product(&LensSpread::NOMINAL);
        assert_eq!(bits(&nominal), bits(&today));
        let ray = |u: f64, v: f64| {
            let (dx, dy) = (u - today.cx, v - today.cy);
            let r = (dx * dx + dy * dy).sqrt();
            let (s, c) = (r / today.f_px).sin_cos();
            today.axis * c + (today.right * (dx / r) + today.down * (dy / r)) * s
        };
        for j in 0..18 {
            for i in 0..32 {
                let (u, v) = (i as f64 * 10.0 + 0.5, j as f64 * 10.0 + 0.25);
                let (a, b) = (nominal.ray_dir(u, v), ray(u, v));
                assert_eq!([a.x, a.y, a.z].map(f64::to_bits), [b.x, b.y, b.z].map(f64::to_bits), "ray at ({u}, {v})");
                let d = b.normalized();
                let theta = d.dot(today.axis).clamp(-1.0, 1.0).acos();
                let (x, y) = (d.dot(today.right), d.dot(today.down));
                let rho = (x * x + y * y).sqrt();
                let r = today.f_px * theta;
                let (pu, pv) = nominal.project(b).unwrap();
                assert_eq!([pu, pv].map(f64::to_bits), [today.cx + r * x / rho, today.cy + r * y / rho].map(f64::to_bits));
            }
        }
        assert_eq!(nominal.covered_fov_deg().map(f64::to_bits), today.covered_fov_deg().map(f64::to_bits));
    }

    /// The two mappings RV-A blends are lens.py's (`python -I lens.py`, at
    /// 320 × 180 through 102° H and 67° V): the renderer's equidistant
    /// "f_px 179.7515" and the Kannala–Brandt "f_px 134.3318, k 0.4267", to
    /// the digits it prints (the plan's f 179.75 px, 134.33 px, k 0.4267).
    #[test]
    fn the_blended_mappings_are_lens_pys() {
        let (f_kb, k) = kb3_through(320, 180, FOV_DEG[0], FOV_DEG[1]);
        let f_eq = product(&LensSpread::NOMINAL).f_px;
        for (got, want) in [(f_eq, 179.7515), (f_kb, 134.3318), (k, 0.4267)] {
            assert!((got - want).abs() <= 5e-5, "{got} against lens.py's {want}");
        }
    }

    /// At w = 1 the lens meets the brief's 102° H and 67° V (RV-A, and lens.py's
    /// kb3 line: "hfov 102.0000, vfov 67.0000, dfov 111.5224"); at w = 0 it
    /// sees today's 57.375° V and 117.03° D; in between, in between.
    #[test]
    fn the_brief_matched_lens_reaches_67_degrees_vertical() {
        let at = |w: f64| product(&LensSpread { kb_weight: w, ..LensSpread::NOMINAL }).covered_fov_deg();
        let [h, v, d] = at(1.0);
        assert!((h - 102.0).abs() < 1e-9 && (v - 67.0).abs() < 1e-9 && (d - 111.5224).abs() < 5e-5, "{h} {v} {d}");
        let [h0, v0, d0] = at(0.0);
        assert!((h0 - 102.0).abs() < 1e-9 && (v0 - 57.375).abs() < 5e-5 && (d0 - 117.0294).abs() < 5e-5, "{h0} {v0} {d0}");
        let [hm, vm, _] = at(0.5);
        assert!((hm - 102.0).abs() < 1e-9 && vm > v0 && vm < v, "{vm}");
    }

    /// A spread unit's rays and projections invert each other, its basis
    /// stays orthonormal, the roll turns image right out of the horizontal
    /// by the roll, and the focal scale scales every radius.
    #[test]
    fn a_spread_lens_round_trips_rolls_and_scales() {
        let roll = 1.5f64.to_radians();
        let lens = LensSpread { kb_weight: 0.37, focal_scale: 1.02, roll_rad: roll };
        let c = product(&lens);
        assert!(c.k3 > 0.0);
        for &(u, v) in &[(0.5, 0.5), (160.0, 90.0), (319.5, 179.5), (20.25, 150.75), (290.0, 10.0)] {
            let d = c.ray_dir(u, v);
            assert!((d.norm() - 1.0).abs() < 1e-12);
            let (pu, pv) = c.project(d).unwrap();
            assert!((pu - u).abs() < 1e-9 && (pv - v).abs() < 1e-9, "({u},{v}) -> ({pu},{pv})");
        }
        for (a, b) in [(c.axis, c.right), (c.axis, c.down), (c.right, c.down)] {
            assert!(a.dot(b).abs() < 1e-12);
        }
        assert!((c.right.norm() - 1.0).abs() < 1e-12 && (c.down.norm() - 1.0).abs() < 1e-12);
        let flat = product(&LensSpread { roll_rad: 0.0, ..lens });
        assert!((c.right.dot(flat.right) - roll.cos()).abs() < 1e-12 && (c.right.dot(flat.down) - roll.sin()).abs() < 1e-12);
        assert!(flat.right.z.abs() < 1e-12 && c.right.z.abs() > 1e-3);
        let unscaled = product(&LensSpread { focal_scale: 1.0, ..lens });
        for t in [0.1, 0.5, 0.9] {
            assert!((c.radius(t) - 1.02 * unscaled.radius(t)).abs() < 1e-9);
        }
    }

    #[test]
    fn relative_illumination_laws() {
        assert_eq!(RelIllum::Cos4.factor(0.0), 1.0);
        assert!((RelIllum::Cos4.factor(60f64.to_radians()) - 0.0625).abs() < 1e-12);
        assert_eq!(RelIllum::EquidistantPupil.factor(0.0), 1.0);
        let t = 51f64.to_radians();
        assert!(RelIllum::EquidistantPupil.factor(t) > 3.0 * RelIllum::Cos4.factor(t));
    }
}
