//! Fixed sensors and the devices they belong to.

use crate::{ChipSpec, P3};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum SensorKind {
    CeilingCamera,
    Radar60GHz,
    Lidar,
    DepthCamera,
    MicArray,
    /// A camera on the robot (its head camera, behind the privacy shutter).
    RobotCamera,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SensorSpec {
    pub id: String,
    pub kind: SensorKind,
    /// Device the sensor belongs to ("ceiling-node-1", "robot").
    pub device: String,
    pub part: String,
    /// Mount position (world frame) for fixed sensors; robot sensors are
    /// relative to the robot base centre at floor level.
    pub mount: P3,
    /// Unit vector of the optical/antenna axis (same frame as `mount`).
    pub axis: P3,
    /// Full field of view [horizontal, vertical], degrees.
    pub fov_deg: [f32; 2],
    pub range_m: f32,
    /// Verified facts with their source.
    pub facts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DeviceSpec {
    pub id: String,
    pub name: String,
    /// What the device is (vigil-hw devices), so readers need not parse its
    /// id; absent in recordings made before devices carried it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kind: Option<crate::cloud::DeviceKind>,
    pub chips: Vec<ChipSpec>,
    /// QNX processes the device runs (name, purpose).
    pub processes: Vec<[String; 2]>,
}
