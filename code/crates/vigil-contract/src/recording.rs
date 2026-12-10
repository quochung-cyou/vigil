//! A complete recorded scenario: everything the website needs, in one file.

use crate::{
    AlarmEpisode, BreathingSample, CareEvent, DeviceSpec, Layout, LidarSpec, NavMap, RadarTrace, RobotSpec,
    SensorSpec, WorldFrame,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Version of this contract. Bump on any breaking change.
pub const CONTRACT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ResidentInfo {
    pub id: String,
    pub display_name: String,
    pub room: String,
    pub uses_walking_aid: bool,
    pub fall_risk: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RecordingMeta {
    pub contract_version: u32,
    pub id: String,
    pub title: String,
    pub description: String,
    /// Wall-clock time of t = 0, seconds after local midnight (for display).
    pub start_clock_s: f32,
    /// The evening the run started on and the site's timezone
    /// (`calendar::wall_time` gives any frame's local date and time); absent
    /// in recordings made before runs were dated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub calendar: Option<crate::RunCalendar>,
    pub duration_s: f32,
    pub frame_rate_hz: f32,
    pub generator: String,
    /// What each simulated part actually solves (shown in the physics view).
    pub physics_notes: Vec<String>,
    /// The care-home apartment this recording is, when it is one apartment of
    /// a home run (`WingRecording`); absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub apartment: Option<ApartmentRef>,
}

/// Where an apartment recording sits in its care home.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ApartmentRef {
    /// The home run's recording id (`WingMeta.id`).
    pub home_id: String,
    /// Apartment id in the home (`WingApartment.id`, "apt-3").
    pub id: String,
    pub number: u32,
    pub name: String,
    /// The room node's care plan for the resident: bathroom stays longer
    /// than this raise an alert, seconds (the walking-aid rules follow
    /// `ResidentInfo.usesWalkingAid`).
    pub long_bathroom_s: f32,
    /// The care plan's wander risk (leaving the apartment at night is an Alarm).
    #[serde(default)]
    pub wander_risk: bool,
    /// The apartment World's seed (vigil-world `World::with_bus`; its ceiling
    /// camera's is this + 3): what re-rendering the night's frames needs.
    /// Absent in recordings made before it was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, as = "Option<f64>")]
    pub world_seed: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Recording {
    pub meta: RecordingMeta,
    pub layout: Layout,
    pub residents: Vec<ResidentInfo>,
    pub robot: RobotSpec,
    pub devices: Vec<DeviceSpec>,
    pub sensors: Vec<SensorSpec>,
    pub frames: Vec<WorldFrame>,
    pub events: Vec<CareEvent>,
    pub breathing: Vec<BreathingSample>,
    /// Geometry of the scans in `RobotState.lidar`.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub lidar_spec: Option<LidarSpec>,
    /// The robot's planning map (inflated occupancy grid).
    #[serde(default)]
    #[ts(optional = nullable)]
    pub nav_map: Option<NavMap>,
    /// Internal signals of each radar's breathing pipeline.
    #[serde(default)]
    #[ts(optional, as = "Option<Vec<RadarTrace>>")]
    pub radar_traces: Vec<RadarTrace>,
    /// The room node's alarm episodes (vigil_care::episode), as it recorded them.
    #[serde(default)]
    #[ts(optional, as = "Option<Vec<AlarmEpisode>>")]
    pub episodes: Vec<AlarmEpisode>,
}
