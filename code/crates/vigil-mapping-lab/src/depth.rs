//! The robot's D435 during mapping (simulation side).
//!
//! The apartment as the depth camera sees it, built with vigil-optics: the
//! room shell, every piece of furniture where the layout puts it, and the
//! closed doors out (the leaves the LiDAR sees, site.rs). Frames
//! are captured from the robot's true pose (physics). The product side gets
//! only what the driver hands over, the image and its intrinsics; it fuses
//! them at its own SLAM pose through the camera's URDF mount (run.rs).
//!
//! Mode: the product's depth mode, 424 × 240 (`D435Mode::LOW`, as vigil_robot::depth
//! documents it; Min-Z 105 mm; ROBOT-SENSORS' D435 model, datasheet values).

use crate::site::Site;
use vigil_contract::RobotState;
use vigil_mapping::Se2;
use vigil_optics::depth::{D435Mode, D435};
use vigil_optics::rig::{self, Mounts};
use vigil_optics::scene::Scene;

/// One depth image as the camera driver delivers it (no pose: the robot
/// knows its own).
#[derive(Clone, Debug)]
pub struct DepthCapture {
    pub t: f32,
    pub width: u32,
    pub height: u32,
    pub fx: f64,
    pub fy: f64,
    pub cx: f64,
    pub cy: f64,
    pub depth_mm: Vec<u16>,
}

pub struct DepthSim {
    scene: Scene,
    cam: D435,
    mounts: Mounts,
    index: u32,
}

/// The static apartment for the depth camera.
pub fn depth_scene(site: &Site) -> Scene {
    let mut scene = Scene::shell(&site.layout);
    scene
        .objects
        .extend(site.layout.furniture.iter().map(|f| vigil_optics::furniture::furniture(f, f.position, f.yaw_rad)));
    // The closed doors out, the LiDAR's (site.rs `closed_doors`): the
    // layout's leaves in the scene manifest's door_wood.
    for d in site.closed_doors() {
        if let Some(b) = vigil_contract::door::leaf_box(&site.layout, &d.id, d.open_rad) {
            scene.objects.push(vigil_optics::scene::door_leaf(&b));
        }
    }
    scene
}

impl DepthSim {
    pub fn new(site: &Site, seed: u64) -> DepthSim {
        DepthSim {
            scene: depth_scene(site),
            cam: D435::new(D435Mode::LOW, seed),
            mounts: Mounts::default(),
            index: 0,
        }
    }

    /// Capture at the robot's true base pose.
    pub fn capture(&mut self, t: f32, truth: Se2) -> DepthCapture {
        let state = RobotState {
            position: [truth.x as f32, truth.y as f32],
            yaw_rad: truth.th as f32,
            linear_speed_m_s: 0.0,
            neck_m: 0.0,
            head_pitch_rad: 0.0,
            mode: vigil_contract::RobotMode::Docked,
            light: vigil_contract::LightMode::Off,
            path: Vec::new(),
            battery_pct: 100.0,
            towing: None,
            shutter_open: false,
            lidar: Vec::new(),
        };
        let pose = rig::depth_camera_pose(&self.mounts, &state);
        let f = self.cam.capture(&self.scene, &pose, self.index);
        self.index += 1;
        let k = f.intrinsics;
        DepthCapture { t, width: k.width, height: k.height, fx: k.fx, fy: k.fy, cx: k.cx, cy: k.cy, depth_mm: f.depth_mm }
    }
}
