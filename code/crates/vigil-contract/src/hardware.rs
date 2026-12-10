//! The robot's hardware design as published to the website: dimensions,
//! mass budget, stability, MuJoCo contact checks, safety controller and its
//! scenario checks, power and battery, bill of materials, wiring, the
//! datasheet index and the design inventory. Written by `vigil_robot_files
//! --web-out` (crate vigil-hw) from the single design source; every number
//! carries where it comes from.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Where a published number comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum NumberTag {
    /// Read from a vendor datasheet or official documentation.
    Datasheet,
    /// A design decision.
    Design,
    /// A budget slot until the part is chosen or measured.
    Allocation,
    /// Computed from other tagged numbers.
    Computed,
    /// Measured in a simulation (MuJoCo, the safety scenarios).
    MeasuredSim,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HwNumber {
    pub label: String,
    pub value: f64,
    pub unit: String,
    pub tag: NumberTag,
    /// Datasheet index id, or a short note on how it was derived.
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RobotGeometry {
    pub base_radius_m: f64,
    pub base_height_m: f64,
    pub dome_rise_m: f64,
    pub shell_thickness_m: f64,
    pub wheel_radius_m: f64,
    pub wheel_width_m: f64,
    pub wheel_offset_m: f64,
    pub caster_radius_m: f64,
    /// Caster contact points, robot frame (x forward, y left), metres.
    pub casters: Vec<[f64; 2]>,
    pub neck_radius_m: f64,
    pub neck_max_m: f64,
    pub head_radius_m: f64,
    pub head_height_m: f64,
    pub lidar_height_m: f64,
    pub depth_camera_height_m: f64,
    pub bumper_radius_m: f64,
    pub bumper_z0_m: f64,
    pub bumper_z1_m: f64,
    pub bumper_segments: u32,
    /// Cliff sensors: mount points, robot frame, and where each beam meets the floor.
    pub cliff_sensors: Vec<[f64; 2]>,
    pub cliff_spots: Vec<[f64; 2]>,
    pub cliff_height_m: f64,
    pub cliff_tilt_deg: f64,
    /// Emergency stop button on the dome, robot frame.
    pub estop: [f64; 2],
    pub overall_height_m: [f64; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MassPart {
    pub name: String,
    pub body: String,
    pub mass_kg: f64,
    pub tag: NumberTag,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MassBudget {
    /// The mass target; the ballast plate is sized to reach it.
    pub target_kg: f64,
    pub ballast_kg: f64,
    pub parts: Vec<MassPart>,
}

/// A computed design check with its acceptance rule.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DesignCheck {
    pub name: String,
    pub value: HwNumber,
    pub rule: String,
    pub pass: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MujocoReport {
    pub mujoco_version: String,
    /// sha256 of the MJCF the run loaded.
    pub model_sha256: String,
    pub quantities: Vec<HwNumber>,
    pub rules: Vec<CheckRule>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CheckRule {
    pub rule: String,
    pub pass: bool,
}

/// One scripted hardware scenario run through the safety controller and the
/// robot body (vigil-world `vigil_safety_check`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SafetyScenario {
    pub name: String,
    pub description: String,
    /// What tripped the controller, as it reported it.
    pub trigger: String,
    pub results: Vec<HwNumber>,
    pub rules: Vec<CheckRule>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SafetyCheckReport {
    pub controller: String,
    pub tick_hz: f64,
    pub limits: Vec<HwNumber>,
    pub scenarios: Vec<SafetyScenario>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PowerLoad {
    pub load: String,
    pub docked_w: f64,
    pub awake_w: f64,
    pub tag: NumberTag,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PowerBudgetView {
    pub loads: Vec<PowerLoad>,
    pub totals: Vec<HwNumber>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BatteryView {
    pub cell: String,
    pub layout: String,
    pub numbers: Vec<HwNumber>,
    /// Dock charge current (A) against state of charge, for the charge curve.
    pub charge_curve: Vec<[f64; 2]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BomLineView {
    pub subsystem: String,
    pub prototype: String,
    pub product: String,
    pub key_spec: String,
    pub status: String,
    /// Datasheet index ids behind the key specification.
    pub datasheets: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WiringNodeView {
    pub id: String,
    pub label: String,
    pub part: String,
    /// "power", "compute", "safety", "sensor", "actuator", "external".
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WiringLinkView {
    pub from: String,
    pub to: String,
    /// "UART0 460800", "SPI0", "CAN 2.0B", "24 V motor power", ...
    pub bus: String,
    /// "data" or "power".
    pub kind: String,
    pub note: String,
    pub datasheets: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WiringView {
    pub nodes: Vec<WiringNodeView>,
    pub links: Vec<WiringLinkView>,
    pub rules: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DatasheetNumberView {
    pub quantity: String,
    pub value: String,
    pub location: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DatasheetView {
    pub id: String,
    pub vendor: String,
    pub title: String,
    pub document: String,
    pub file: Option<String>,
    pub sha256: Option<String>,
    pub url: Option<String>,
    pub numbers: Vec<DatasheetNumberView>,
}

/// Build state of one designed component, derived from the repository when
/// the export was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum BuildState {
    /// Product code exists and the component is simulated.
    Built,
    /// Simulated (or modelled) but no product code uses it yet.
    Simulated,
    /// In the design only.
    Planned,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InventoryItem {
    pub component: String,
    pub device: String,
    pub design_ref: String,
    pub state: BuildState,
    /// Repository paths that implement it (present at export time).
    pub evidence: Vec<String>,
}

/// Something the hardware design cannot yet verify, with the reason: one
/// short list, instead of a status on every BOM line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OpenItem {
    pub item: String,
    pub reason: String,
}

/// A chip a device runs on (vigil-hw devices): the product, or a planned
/// replacement that is not built or measured.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HwChip {
    pub role: String,
    pub part: String,
    pub vendor: String,
    pub os: String,
    /// Short facts, each with its official source.
    pub facts: Vec<String>,
    /// Why a planned chip is listed; null for the product.
    pub planned: Option<String>,
}

/// A device as a product: its registered model and its chips.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HwDevice {
    pub id: String,
    pub name: String,
    pub kind: crate::DeviceKind,
    pub model: String,
    pub chips: Vec<HwChip>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HardwareExport {
    pub robot_name: String,
    pub geometry: RobotGeometry,
    pub limits: Vec<HwNumber>,
    pub mass: MassBudget,
    pub stability: Vec<HwNumber>,
    pub checks: Vec<DesignCheck>,
    pub mujoco: MujocoReport,
    pub safety: SafetyCheckReport,
    pub power: PowerBudgetView,
    pub battery: BatteryView,
    pub bom: Vec<BomLineView>,
    pub wiring: WiringView,
    pub datasheets: Vec<DatasheetView>,
    pub inventory: Vec<InventoryItem>,
    /// What the design cannot yet verify, with the reason.
    pub open: Vec<OpenItem>,
    /// The devices as products (models and chips), from vigil-hw devices.
    pub devices: Vec<HwDevice>,
}
