//! Camera poses and the lens models a renderer can trace through: the
//! ceiling and head cameras' equidistant fisheye (`camera::Fisheye`) and
//! the rectified pinhole of a stereo depth camera (`Pinhole`, the D435).

use crate::camera::Fisheye;
use crate::geometry::V3;

/// A camera's pose in the world: optical centre and an orthonormal basis
/// (optical axis, image right, image down).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraPose {
    pub position: V3,
    pub axis: V3,
    pub right: V3,
    pub down: V3,
}

impl CameraPose {
    /// Looking along `axis` with no roll: image right is horizontal (a
    /// camera looking straight down uses east), as `Fisheye::matching_hfov`.
    pub fn looking(position: V3, axis: V3) -> Self {
        let axis = axis.normalized();
        let r = axis.cross(V3::Z);
        let right = if r.norm() < 1e-9 {
            V3::new(1.0, 0.0, 0.0)
        } else {
            r.normalized()
        };
        CameraPose {
            position,
            axis,
            right,
            down: axis.cross(right),
        }
    }

    /// The same orientation moved by `d` metres along image right.
    pub fn shifted_right(&self, d: f64) -> Self {
        CameraPose {
            position: self.position + self.right * d,
            ..*self
        }
    }

    /// World point `p` in this camera's frame: (right, down, along the axis).
    pub fn to_camera(&self, p: V3) -> V3 {
        let d = p - self.position;
        V3::new(d.dot(self.right), d.dot(self.down), d.dot(self.axis))
    }

    /// Camera-frame point (right, down, along the axis) in the world.
    pub fn to_world(&self, c: V3) -> V3 {
        self.position + self.right * c.x + self.down * c.y + self.axis * c.z
    }
}

/// What a renderer needs from a camera.
pub trait Lens: Sync {
    fn size(&self) -> (u32, u32);
    fn position(&self) -> V3;
    fn axis(&self) -> V3;
    /// Unit ray direction through image point (u, v), pixels.
    fn ray_dir(&self, u: f64, v: f64) -> V3;
    /// Image point of a direction, or `None` outside what the lens can image.
    fn project(&self, dir: V3) -> Option<(f64, f64)>;
    /// Effective pixel pitch on the sensor, m (for the camera equation).
    fn pixel_pitch_m(&self) -> f64;
    /// Angle between a direction and the optical axis, radians.
    fn field_angle(&self, dir: V3) -> f64 {
        dir.normalized().dot(self.axis()).clamp(-1.0, 1.0).acos()
    }
}

impl Lens for Fisheye {
    fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    fn position(&self) -> V3 {
        self.position
    }
    fn axis(&self) -> V3 {
        self.axis
    }
    fn ray_dir(&self, u: f64, v: f64) -> V3 {
        Fisheye::ray_dir(self, u, v)
    }
    fn project(&self, dir: V3) -> Option<(f64, f64)> {
        Fisheye::project(self, dir)
    }
    fn pixel_pitch_m(&self) -> f64 {
        Fisheye::pixel_pitch_m(self)
    }
    fn field_angle(&self, dir: V3) -> f64 {
        Fisheye::field_angle(self, dir)
    }
}

/// A rectified pinhole camera: u = cx + fx·x/z, v = cy + fy·y/z in the
/// camera frame. Pixel (i, j) spans [i, i+1) × [j, j+1); its centre is
/// (i + ½, j + ½).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pinhole {
    pub width: u32,
    pub height: u32,
    pub fx: f64,
    pub fy: f64,
    pub cx: f64,
    pub cy: f64,
    pub pose: CameraPose,
    /// Effective pixel pitch, m.
    pub pitch_m: f64,
}

impl Pinhole {
    /// Square pixels, principal point at the centre, horizontal edges at ±`hfov_deg`/2.
    pub fn with_hfov(width: u32, height: u32, hfov_deg: f64, pose: CameraPose, pitch_m: f64) -> Self {
        let f = (width as f64 / 2.0) / (hfov_deg.to_radians() / 2.0).tan();
        Pinhole {
            width,
            height,
            fx: f,
            fy: f,
            cx: width as f64 / 2.0,
            cy: height as f64 / 2.0,
            pose,
            pitch_m,
        }
    }

    /// Full horizontal and vertical field of view, degrees.
    pub fn fov_deg(&self) -> [f64; 2] {
        [
            2.0 * (self.cx / self.fx).atan().to_degrees(),
            2.0 * (self.cy / self.fy).atan().to_degrees(),
        ]
    }

    /// Image point and depth (along the axis) of a world point, or `None` behind the camera.
    pub fn project_point(&self, p: V3) -> Option<(f64, f64, f64)> {
        let c = self.pose.to_camera(p);
        if c.z <= 1e-9 {
            return None;
        }
        Some((self.cx + self.fx * c.x / c.z, self.cy + self.fy * c.y / c.z, c.z))
    }

    /// Is image point (u, v) inside the image?
    pub fn inside(&self, u: f64, v: f64) -> bool {
        u >= 0.0 && v >= 0.0 && u < self.width as f64 && v < self.height as f64
    }

    /// The camera-frame point at pixel (u, v) and depth `z` along the axis.
    pub fn unproject(&self, u: f64, v: f64, z: f64) -> V3 {
        V3::new((u - self.cx) / self.fx * z, (v - self.cy) / self.fy * z, z)
    }
}

impl Lens for Pinhole {
    fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    fn position(&self) -> V3 {
        self.pose.position
    }
    fn axis(&self) -> V3 {
        self.pose.axis
    }
    fn ray_dir(&self, u: f64, v: f64) -> V3 {
        let p = self.pose;
        (p.axis + p.right * ((u - self.cx) / self.fx) + p.down * ((v - self.cy) / self.fy)).normalized()
    }
    fn project(&self, dir: V3) -> Option<(f64, f64)> {
        let p = self.pose;
        let z = dir.dot(p.axis);
        if z <= 1e-12 {
            return None;
        }
        Some((
            self.cx + self.fx * dir.dot(p.right) / z,
            self.cy + self.fy * dir.dot(p.down) / z,
        ))
    }
    fn pixel_pitch_m(&self) -> f64 {
        self.pitch_m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looking_forward_has_horizontal_right_and_down_below() {
        let p = CameraPose::looking(V3::new(1.0, 2.0, 0.28), V3::new(1.0, 0.0, 0.0));
        assert!((p.right - V3::new(0.0, -1.0, 0.0)).norm() < 1e-12);
        assert!((p.down - V3::new(0.0, 0.0, -1.0)).norm() < 1e-12);
        let w = V3::new(3.0, 1.5, 0.5);
        assert!((p.to_world(p.to_camera(w)) - w).norm() < 1e-12);
    }

    #[test]
    fn pinhole_round_trip_and_fov() {
        let pose = CameraPose::looking(V3::new(0.0, 0.0, 1.0), V3::new(0.6, 0.8, -0.2));
        let cam = Pinhole::with_hfov(848, 480, 87.0, pose, 3e-6);
        for &(u, v) in &[(0.5, 0.5), (424.0, 240.0), (847.5, 479.5), (100.25, 400.75)] {
            let d = Lens::ray_dir(&cam, u, v);
            let (pu, pv) = Lens::project(&cam, d).unwrap();
            assert!((pu - u).abs() < 1e-9 && (pv - v).abs() < 1e-9);
            let p = pose.position + d * 2.5;
            let (qu, qv, z) = cam.project_point(p).unwrap();
            assert!((qu - u).abs() < 1e-8 && (qv - v).abs() < 1e-8);
            assert!((pose.to_world(cam.unproject(qu, qv, z)) - p).norm() < 1e-9);
        }
        let [h, v] = cam.fov_deg();
        assert!((h - 87.0).abs() < 1e-9);
        // Square pixels at 16:9 (848 x 480 is 53:30): tan(v/2) = tan(h/2) · 480/848.
        let expect = 2.0 * ((43.5f64).to_radians().tan() * 480.0 / 848.0).atan().to_degrees();
        assert!((v - expect).abs() < 1e-9, "{v} vs {expect}");
    }
}
