//! The RealSense D435's infrared projector as a light source.
//!
//! D400 Series Datasheet (Mar 2026), Table 3-17, Wide (D43x, D45x) Infrared
//! Projector [DS]: static pattern, VCSEL + optics, 850 nm ± 10 nm, Class 1
//! (IEC 60825-1), field of projection 90° ± 3° H × 63° ± 3° V, optical
//! power 360 mW average (the maximum). The depth-quality KPIs are measured
//! with the default laser power of 150 mW (Table 4-15, note 4) [DS], which
//! the simulation uses.
//!
//! Model [D]: the dot pattern's layout and dot count are not published, so
//! the projector is a point source of uniform radiant intensity over its
//! rectangular field of projection, I = P/Ω, with Ω the solid angle of the
//! rectangular pyramid, Ω = 4·asin(sin a · sin b) for half angles a, b.
//! A stereo matcher needs the pattern only as texture; a camera that sees
//! 850 nm (the head camera's NoIR sensor) sees its mean irradiance.

use crate::geometry::V3;
use crate::lens::CameraPose;

/// Field of projection [H, V], degrees [DS].
pub const D435_PROJECTION_FOV_DEG: [f64; 2] = [90.0, 63.0];
/// Default laser power, W [DS: Table 4-15 note 4].
pub const D435_DEFAULT_POWER_W: f64 = 0.150;
/// Maximum average optical power, W [DS: Table 3-17].
pub const D435_MAX_POWER_W: f64 = 0.360;
/// Wavelength, m [DS].
pub const D435_WAVELENGTH_M: f64 = 850e-9;

/// Solid angle of a rectangular pyramid with half angles `a`, `b` (radians), sr.
pub fn rect_solid_angle(a: f64, b: f64) -> f64 {
    4.0 * (a.sin() * b.sin()).asin()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IrProjector {
    /// Projector pose; the field of projection is centred on `pose.axis`.
    pub pose: CameraPose,
    /// tan of the half field of projection [H, V].
    pub half_tan: [f64; 2],
    pub power_w: f64,
    /// Radiant intensity inside the field, W/sr.
    pub intensity_w_sr: f64,
}

impl IrProjector {
    pub fn new(pose: CameraPose, fov_deg: [f64; 2], power_w: f64) -> Self {
        let (a, b) = (fov_deg[0].to_radians() / 2.0, fov_deg[1].to_radians() / 2.0);
        IrProjector {
            pose,
            half_tan: [a.tan(), b.tan()],
            power_w,
            intensity_w_sr: power_w / rect_solid_angle(a, b),
        }
    }

    /// The D435's projector at its default power.
    pub fn d435(pose: CameraPose) -> Self {
        Self::new(pose, D435_PROJECTION_FOV_DEG, D435_DEFAULT_POWER_W)
    }

    /// Radiant intensity towards `dir` (from the projector), W/sr.
    pub fn intensity(&self, dir: V3) -> f64 {
        let z = dir.dot(self.pose.axis);
        if z <= 0.0 {
            return 0.0;
        }
        let (x, y) = (dir.dot(self.pose.right) / z, dir.dot(self.pose.down) / z);
        if x.abs() <= self.half_tan[0] && y.abs() <= self.half_tan[1] {
            self.intensity_w_sr
        } else {
            0.0
        }
    }

    /// Is `p` inside the field of projection?
    pub fn covers(&self, p: V3) -> bool {
        self.intensity(p - self.pose.position) > 0.0
    }

    /// Irradiance on a surface at `p` with unit normal `n`, without
    /// occlusion: E = I·cos α / d², W/m².
    pub fn irradiance(&self, p: V3, n: V3) -> f64 {
        let to = p - self.pose.position;
        let d2 = to.dot(to);
        if d2 < 1e-12 {
            return 0.0;
        }
        let d = d2.sqrt();
        let cos_a = (-(to * (1.0 / d))).dot(n);
        if cos_a <= 0.0 {
            return 0.0;
        }
        self.intensity(to) * cos_a / d2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proj() -> IrProjector {
        IrProjector::d435(CameraPose::looking(V3::ZERO, V3::new(1.0, 0.0, 0.0)))
    }

    /// Integrating the intensity over the sphere gives back the power.
    #[test]
    fn intensity_integrates_to_the_optical_power() {
        let p = proj();
        let n = 1200;
        let mut flux = 0.0;
        for i in 0..n {
            let theta = (i as f64 + 0.5) / n as f64 * std::f64::consts::PI;
            for j in 0..2 * n {
                let phi = (j as f64 + 0.5) / (2 * n) as f64 * 2.0 * std::f64::consts::PI;
                let d = V3::new(theta.cos(), theta.sin() * phi.cos(), theta.sin() * phi.sin());
                let dw = theta.sin() * (std::f64::consts::PI / n as f64) * (std::f64::consts::PI / n as f64);
                flux += p.intensity(d) * dw;
            }
        }
        assert!((flux / D435_DEFAULT_POWER_W - 1.0).abs() < 2e-3, "flux {flux}");
        // 0.150 W over 1.514 sr.
        assert!((p.intensity_w_sr - 0.0991).abs() < 2e-4, "{}", p.intensity_w_sr);
    }

    #[test]
    fn field_edges_and_inverse_square() {
        let p = proj();
        // 44° off-axis horizontally is inside (half field 45°); 46° is outside.
        let inside = V3::new(44f64.to_radians().cos(), -(44f64.to_radians().sin()), 0.0);
        let outside = V3::new(46f64.to_radians().cos(), 46f64.to_radians().sin(), 0.0);
        assert!(p.intensity(inside) > 0.0 && p.intensity(outside) == 0.0);
        // A wall facing the projector: E(2 m) = E(1 m) / 4.
        let n = V3::new(-1.0, 0.0, 0.0);
        let e1 = p.irradiance(V3::new(1.0, 0.0, 0.0), n);
        let e2 = p.irradiance(V3::new(2.0, 0.0, 0.0), n);
        assert!((e1 / e2 - 4.0).abs() < 1e-12 && (e1 - p.intensity_w_sr).abs() < 1e-12);
        assert_eq!(p.irradiance(V3::new(1.0, 0.0, 0.0), -n), 0.0, "back face");
    }
}
