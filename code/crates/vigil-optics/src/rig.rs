//! Where the robot's cameras are, from its pose: the mounts of
//! hardware/robot/vigil_robot.urdf, taken from the same `vigil_hw::RobotDesign`
//! the URDF is generated from (so the two cannot disagree; tested below).
//!
//! URDF chain (x forward, y left, z up; base_link on the floor under the
//! base centre):
//! - depth_camera_link: fixed on base_link at (base radius − 0.03, 0,
//!   depth-camera height) = (0.20, 0, 0.275) m, looking forward and tilted up
//!   by the design's `depth_camera_tilt_deg` (12°; URDF rpy pitch = −tilt).
//!   The link is taken as the D435's left imager, the depth origin [D] (the
//!   camera's own housing offset of the left imager is not modelled).
//! - neck_joint: prismatic along z at (0, 0, base height); extension = the
//!   frame's `neckM`.
//! - head_pitch_joint: revolute about y at the neck top. URDF angle
//!   a = −`headPitchRad` (contract: negative looks down; a positive URDF
//!   rotation about +y tips the face down).
//! - head_camera_link: fixed on head_link at (head radius, 0, head height / 2)
//!   = (0.09, 0, 0.09) m, looking along the head's x axis.

use crate::camera::Fisheye;
use crate::geometry::V3;
use crate::lens::CameraPose;
use vigil_contract::RobotState;
use vigil_hw::RobotDesign;

/// Mount offsets of the robot's cameras, from the design.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mounts {
    /// depth_camera_link in base_link, m.
    pub depth_camera: [f64; 3],
    /// The D435's upward tilt about the base's y axis, degrees.
    pub depth_camera_tilt_deg: f64,
    /// neck_joint origin in base_link, m.
    pub neck_origin: [f64; 3],
    /// head_camera_link in head_link, m.
    pub head_camera: [f64; 3],
    /// head_radar_link in head_link, m (looking along the head's x axis).
    pub head_radar: [f64; 3],
}

impl Mounts {
    pub fn of(d: &RobotDesign) -> Self {
        Mounts {
            depth_camera: d.depth_camera_mount(),
            depth_camera_tilt_deg: d.depth_camera_tilt_deg,
            neck_origin: [0.0, 0.0, d.base_height],
            head_camera: [d.head_radius, 0.0, d.head_height / 2.0],
            head_radar: [d.head_radius, 0.0, d.head_height * 0.3],
        }
    }
}

impl Default for Mounts {
    fn default() -> Self {
        Mounts::of(&RobotDesign::default())
    }
}

/// The robot base frame in the world: origin, forward, left.
fn base(s: &RobotState) -> (V3, V3, V3) {
    let yaw = s.yaw_rad as f64;
    (
        V3::new(s.position[0] as f64, s.position[1] as f64, 0.0),
        V3::new(yaw.cos(), yaw.sin(), 0.0),
        V3::new(-yaw.sin(), yaw.cos(), 0.0),
    )
}

/// The D435 (its left imager) in the world, tilted up by the mount's tilt.
pub fn depth_camera_pose(m: &Mounts, s: &RobotState) -> CameraPose {
    let (o, fwd, left) = base(s);
    let p = o + fwd * m.depth_camera[0] + left * m.depth_camera[1] + V3::Z * m.depth_camera[2];
    let t = m.depth_camera_tilt_deg.to_radians();
    CameraPose::looking(p, fwd * t.cos() + V3::Z * t.sin())
}

/// A link fixed on the pitched head (offset in head_link), looking along the head's x axis.
fn on_head(m: &Mounts, s: &RobotState, offset: [f64; 3]) -> CameraPose {
    let (o, fwd, left) = base(s);
    let neck_top = o + fwd * m.neck_origin[0] + left * m.neck_origin[1] + V3::Z * (m.neck_origin[2] + s.neck_m as f64);
    let pitch = s.head_pitch_rad as f64;
    // Head axes after the pitch: x_h looks forward-and-down for pitch < 0, z_h tips forward.
    let x_h = fwd * pitch.cos() + V3::Z * pitch.sin();
    let z_h = V3::Z * pitch.cos() - fwd * pitch.sin();
    let p = neck_top + x_h * offset[0] + left * offset[1] + z_h * offset[2];
    CameraPose::looking(p, x_h)
}

/// The head camera in the world.
pub fn head_camera_pose(m: &Mounts, s: &RobotState) -> CameraPose {
    on_head(m, s, m.head_camera)
}

/// The head radar (its boresight is `axis`) in the world.
pub fn head_radar_pose(m: &Mounts, s: &RobotState) -> CameraPose {
    on_head(m, s, m.head_radar)
}

/// The head camera (Camera Module 3 Wide NoIR, the ceiling node's model) at
/// `width` × `height`, fisheye mapped to the module's 102° horizontal field.
pub fn head_camera(m: &Mounts, s: &RobotState, width: u32, height: u32) -> Fisheye {
    let p = head_camera_pose(m, s);
    Fisheye::matching_hfov(width, height, crate::camera::FOV_DEG[0], p.position, p.axis)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_core::robot::{LightMode, RobotMode};

    fn state(yaw: f32, neck: f32, pitch: f32) -> RobotState {
        RobotState {
            position: [2.0, 1.0],
            yaw_rad: yaw,
            linear_speed_m_s: 0.0,
            neck_m: neck,
            head_pitch_rad: pitch,
            mode: RobotMode::Docked,
            light: LightMode::Off,
            path: vec![],
            battery_pct: 100.0,
            towing: None,
            shutter_open: false,
            lidar: vec![],
        }
    }

    /// The URDF the build team gets says the same as the mounts here.
    #[test]
    fn mounts_match_the_generated_urdf() {
        let urdf = include_str!("../../../../hardware/robot/vigil_robot.urdf");
        let origin_of = |joint: &str| -> [f64; 3] {
            let at = urdf.find(&format!("<joint name=\"{joint}\"")).unwrap_or_else(|| panic!("{joint} not in URDF"));
            let rest = &urdf[at..];
            let o = rest.find("<origin xyz=\"").unwrap() + "<origin xyz=\"".len();
            let xyz: Vec<f64> = rest[o..rest[o..].find('"').unwrap() + o]
                .split_whitespace()
                .map(|v| v.parse().unwrap())
                .collect();
            [xyz[0], xyz[1], xyz[2]]
        };
        let rpy_of = |joint: &str| -> [f64; 3] {
            let at = urdf.find(&format!("<joint name=\"{joint}\"")).unwrap_or_else(|| panic!("{joint} not in URDF"));
            let rest = &urdf[at..urdf[at..].find("</joint>").unwrap() + at];
            let Some(o) = rest.find("rpy=\"") else { return [0.0; 3] };
            let o = o + "rpy=\"".len();
            let v: Vec<f64> = rest[o..rest[o..].find('"').unwrap() + o]
                .split_whitespace()
                .map(|v| v.parse().unwrap())
                .collect();
            [v[0], v[1], v[2]]
        };
        let m = Mounts::default();
        let close = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-6);
        assert!(close(origin_of("depth_camera_link_joint"), m.depth_camera));
        // Tilted up: a negative pitch about y raises +x (the URDF's rpy is rounded to 1e-6 rad).
        let pitch = -m.depth_camera_tilt_deg.to_radians();
        assert!(close(rpy_of("depth_camera_link_joint"), [0.0, pitch, 0.0]), "{:?}", rpy_of("depth_camera_link_joint"));
        assert!(m.depth_camera_tilt_deg > 0.0);
        assert!(close(origin_of("neck_joint"), m.neck_origin));
        assert!(close(origin_of("head_camera_link_joint"), m.head_camera));
        assert!(close(origin_of("head_radar_link_joint"), m.head_radar));
    }

    #[test]
    fn poses_follow_yaw_neck_and_pitch() {
        let m = Mounts::default();
        let d = depth_camera_pose(&m, &state(std::f32::consts::FRAC_PI_2, 0.3, 0.0));
        // Facing north: 0.20 m ahead is +y, the axis tilted up by the mount's tilt.
        assert!((d.position - V3::new(2.0, 1.2, RobotDesign::default().depth_camera_height)).norm() < 1e-6, "{:?}", d.position);
        let t = m.depth_camera_tilt_deg.to_radians();
        assert!((d.axis - V3::new(0.0, t.cos(), t.sin())).norm() < 1e-6, "{:?}", d.axis);
        // Its image rows stay level: right is horizontal, down points below the horizon.
        assert!(d.right.z.abs() < 1e-9 && d.down.z < 0.0);
        // Level head: camera at 0.34 + neck + 0.09, 0.09 ahead.
        let h = head_camera_pose(&m, &state(0.0, 0.30, 0.0));
        assert!((h.position - V3::new(2.09, 1.0, 0.73)).norm() < 1e-6, "{:?}", h.position);
        // Looking down 0.6 rad: the axis dips and the camera moves forward and down from level.
        let hd = head_camera_pose(&m, &state(0.0, 0.15, -0.6));
        assert!((hd.axis.z - (-0.6f64).sin()).abs() < 1e-6 && hd.axis.x > 0.0);
        let level = head_camera_pose(&m, &state(0.0, 0.15, 0.0));
        assert!(hd.position.z < level.position.z + 0.09 && hd.right.z.abs() < 1e-9);
    }
}
