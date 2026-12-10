//! Camera calibration of the room node: an equidistant fisheye (r = f·θ)
//! with its mounting pose. On a real installation these numbers come from
//! the factory intrinsics and a mounting survey; here from the sensor spec
//! (mount, axis, horizontal FOV), with the same model the IR simulator uses.

use vigil_contract::SensorSpec;

pub type V = [f64; 3];

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn scale(a: V, k: f64) -> V {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn norm(a: V) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: V) -> V {
    scale(a, 1.0 / norm(a).max(1e-15))
}

/// Equidistant fisheye camera, image of `width` × `height` pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calibration {
    pub width: u32,
    pub height: u32,
    /// Focal length, pixels (r = f·θ).
    pub f_px: f64,
    pub cx: f64,
    pub cy: f64,
    /// Lens position, world frame, m.
    pub position: V,
    /// Optical axis, image right and image down (unit, orthogonal).
    pub axis: V,
    pub right: V,
    pub down: V,
}

impl Calibration {
    /// A `width` × `height` image whose horizontal edges sit at ±hfov/2,
    /// image right horizontal (east for a camera looking straight down).
    pub fn from_hfov(width: u32, height: u32, hfov_deg: f64, position: V, axis: V) -> Self {
        let axis = unit(axis);
        let r = cross(axis, [0.0, 0.0, 1.0]);
        let right = if norm(r) < 1e-9 {
            [1.0, 0.0, 0.0]
        } else {
            unit(r)
        };
        let down = cross(axis, right);
        Calibration {
            width,
            height,
            f_px: (width as f64 / 2.0) / (hfov_deg.to_radians() / 2.0),
            cx: width as f64 / 2.0,
            cy: height as f64 / 2.0,
            position,
            axis,
            right,
            down,
        }
    }

    /// The calibration of a ceiling camera for images of `width` × `height`.
    pub fn from_sensor(spec: &SensorSpec, width: u32, height: u32) -> Self {
        let p = spec.mount.map(f64::from);
        let a = spec.axis.map(f64::from);
        Self::from_hfov(width, height, spec.fov_deg[0] as f64, p, a)
    }

    /// Unit ray through image point (u, v), pixels.
    pub fn ray(&self, u: f64, v: f64) -> V {
        let (dx, dy) = (u - self.cx, v - self.cy);
        let r = (dx * dx + dy * dy).sqrt();
        if r < 1e-12 {
            return self.axis;
        }
        let (s, c) = (r / self.f_px).sin_cos();
        add(
            scale(self.axis, c),
            scale(add(scale(self.right, dx / r), scale(self.down, dy / r)), s),
        )
    }

    /// Image point of a world point, or `None` behind the image circle.
    pub fn project(&self, p: V) -> Option<(f64, f64)> {
        let d = unit(sub(p, self.position));
        let theta = dot(d, self.axis).clamp(-1.0, 1.0).acos();
        if theta >= std::f64::consts::PI {
            return None;
        }
        let (x, y) = (dot(d, self.right), dot(d, self.down));
        let rho = (x * x + y * y).sqrt();
        if rho < 1e-15 {
            return Some((self.cx, self.cy));
        }
        let r = self.f_px * theta;
        Some((self.cx + r * x / rho, self.cy + r * y / rho))
    }

    /// An upright cylinder standing on the floor at `at` (radius and height,
    /// m) is in the image whole, every point of it at least `margin_px` from
    /// each edge: its rim sampled every 15° at five heights from the floor
    /// to its top (the fisheye bends its outline, so the sides are sampled
    /// too, not only its two ends).
    pub fn sees_upright(&self, at: [f32; 2], radius_m: f64, height_m: f64, margin_px: f64) -> bool {
        let (w, h) = (self.width as f64, self.height as f64);
        (0..24).all(|k| {
            let a = k as f64 * std::f64::consts::TAU / 24.0;
            (0..=4).all(|j| {
                let p = [at[0] as f64 + radius_m * a.cos(), at[1] as f64 + radius_m * a.sin(), height_m * j as f64 / 4.0];
                self.project(p).is_some_and(|(u, v)| u >= margin_px && u <= w - margin_px && v >= margin_px && v <= h - margin_px)
            })
        })
    }

    /// Floor-plan point where the ray through (u, v) meets the horizontal
    /// plane at height `z`, or `None` if the ray does not reach it.
    pub fn plane_point(&self, u: f64, v: f64, z: f64) -> Option<[f32; 2]> {
        let d = self.ray(u, v);
        if d[2].abs() < 1e-9 {
            return None;
        }
        let s = (z - self.position[2]) / d[2];
        if s <= 0.0 {
            return None;
        }
        let p = add(self.position, scale(d, s));
        Some([p[0] as f32, p[1] as f32])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_optics::camera::Fisheye;
    use vigil_optics::geometry::V3;

    #[test]
    fn matches_the_simulator_camera_model() {
        let (pos, axis) = ([0.2, 0.3, 2.4], [0.55, 0.45, -0.7]);
        let cal = Calibration::from_hfov(320, 192, 102.0, pos, axis);
        let sim = Fisheye::matching_hfov(
            320,
            192,
            102.0,
            V3::new(pos[0], pos[1], pos[2]),
            V3::new(axis[0], axis[1], axis[2]),
        );
        for (u, v) in [(10.0, 20.0), (160.0, 96.0), (300.0, 180.0)] {
            let a = cal.ray(u, v);
            let b = sim.ray_dir(u, v);
            assert!(
                (a[0] - b.x).abs() < 1e-12
                    && (a[1] - b.y).abs() < 1e-12
                    && (a[2] - b.z).abs() < 1e-12
            );
        }
        let p = [1.5, 2.0, 0.4];
        let (u, v) = cal.project(p).unwrap();
        let (su, sv) = sim
            .project(V3::new(p[0] - pos[0], p[1] - pos[1], p[2] - pos[2]))
            .unwrap();
        assert!((u - su).abs() < 1e-9 && (v - sv).abs() < 1e-9);
    }

    #[test]
    fn back_projection_inverts_projection() {
        let cal = Calibration::from_hfov(320, 192, 102.0, [0.2, 0.3, 2.4], [0.55, 0.45, -0.7]);
        let p = [2.1, 1.7, 0.6];
        let (u, v) = cal.project(p).unwrap();
        let q = cal.plane_point(u, v, 0.6).unwrap();
        assert!((q[0] as f64 - p[0]).abs() < 1e-5 && (q[1] as f64 - p[1]).abs() < 1e-5);
    }

    /// A camera 2.4 m up looking straight down: a 0.23 m × 1.22 m upright
    /// cylinder under it is seen whole with any modest margin; walked out
    /// along the image's long axis it is seen whole until its rim nears the
    /// edge, and the margin moves that point inward; past the image it is not.
    #[test]
    fn an_upright_cylinder_is_seen_whole_only_inside_the_image_margin() {
        let cal = Calibration::from_hfov(320, 180, 102.0, [0.0, 0.0, 2.4], [0.0, 0.0, -1.0]);
        let (r, h) = (0.23, 1.22);
        assert!(cal.sees_upright([0.0, 0.0], r, h, 8.0));
        // The farthest point east seen whole, for each margin, in 1 cm steps.
        let reach = |margin: f64| (0..400).map(|k| k as f32 * 0.01).take_while(|&x| cal.sees_upright([x, 0.0], r, h, margin)).last().unwrap();
        let (none, eight, sixteen) = (reach(0.0), reach(8.0), reach(16.0));
        assert!(none > eight && eight > sixteen && sixteen > 0.0, "{none} {eight} {sixteen}");
        // Just past it, its top or rim is outside the margin.
        assert!(!cal.sees_upright([eight + 0.02, 0.0], r, h, 8.0));
        assert!(!cal.sees_upright([5.0, 0.0], r, h, 0.0));
    }
}
