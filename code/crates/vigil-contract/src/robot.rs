//! The care robot: static description and per-frame state.

use crate::P2;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Robot geometry (docs/PLAN.md §5.4), used to draw it to scale.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RobotSpec {
    pub name: String,
    pub base_diameter_m: f32,
    pub base_height_m: f32,
    pub neck_min_m: f32,
    pub neck_max_m: f32,
    pub head_diameter_m: f32,
    pub head_height_m: f32,
    pub wheel_diameter_m: f32,
    pub max_speed_room_m_s: f32,
    pub max_speed_corridor_m_s: f32,
    pub mass_kg: f32,
    /// Compute and safety hardware shown in the device view.
    pub compute: Vec<ChipSpec>,
}

/// One chip on a device, for the device/architecture view.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChipSpec {
    pub role: String,
    pub part: String,
    pub vendor: String,
    pub os: String,
    /// Short verified facts with their source, e.g. "8 TOPS (ti.com/product/TDA4VM)".
    pub facts: Vec<String>,
}

pub use vigil_core::robot::{LightMode, RobotMode};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RobotState {
    pub position: P2,
    pub yaw_rad: f32,
    pub linear_speed_m_s: f32,
    /// Neck extension above the base, metres.
    pub neck_m: f32,
    /// Head pitch, radians (negative looks down).
    pub head_pitch_rad: f32,
    pub mode: RobotMode,
    pub light: LightMode,
    /// Remaining planned path, if navigating.
    pub path: Vec<P2>,
    pub battery_pct: f32,
    /// Id of the object being towed (e.g. the walker), if any. Deprecated and
    /// unused since walker delivery was descoped (2026-11-15): the robot tows
    /// nothing and the World writes None. Kept, never dropped (ledger N-41),
    /// so recordings made before still read.
    pub towing: Option<String>,
    /// Camera privacy shutter state (closed unless responding).
    pub shutter_open: bool,
    /// One LiDAR scan: range per ray in millimetres, 0 = no return (geometry
    /// in `Recording.lidarSpec`). Only on frames that carry a scan (every
    /// `scanIntervalS`); absent from the JSON otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<u16>>")]
    pub lidar: Vec<u16>,
}

/// How to read `RobotState.lidar` (Slamtec RPLIDAR C1 on the robot base).
///
/// Ray `i` leaves the scanner, `lidarMountXM` ahead of the robot position on
/// its forward axis, at heading `yawRad + i·lidarAngleStepDeg`
/// (counter-clockwise from the robot's forward axis, the world-frame angle
/// convention; the C1 itself counts clockwise and the driver converts), in a
/// horizontal plane `lidarMountHeightM` above the floor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LidarSpec {
    /// Rays per scan (360° / step).
    pub rays: u32,
    pub lidar_angle_step_deg: f32,
    pub lidar_mount_height_m: f32,
    /// The scanner's distance ahead of the robot centre, metres (0 in
    /// recordings made before the C1 moved forward, whose rays left the centre).
    #[serde(default)]
    #[ts(optional, as = "Option<f32>")]
    pub lidar_mount_x_m: f32,
    /// Blind range: no returns nearer than this, metres.
    pub min_range_m: f32,
    /// Range noise standard deviation, millimetres [D: datasheet ±30 mm as 3σ].
    pub range_sigma_mm: f32,
    /// Time between recorded scans, seconds (the sensor itself scans at 10 Hz).
    pub scan_interval_s: f32,
}
