//! A whole care-home wing at night: resident apartments along a corridor,
//! the shared rooms, the night staff and one robot per apartment. Written by
//! `vigil_wing_record` (crate vigil-wing) to
//! `web/public/recordings/wing_night.json`. Additive: the single-apartment
//! `Recording` is unchanged.
//!
//! Coordinates are wing coordinates (metres, x east, y north). Each
//! apartment is the standard apartment layout placed by `origin` and
//! `yawRad` (a rigid transform; see `WingApartment`).

use crate::{
    AlarmEpisode, BreathingSample, CareEvent, CommandOutcome, DoorFrame, EpisodeKey, EpisodeUpdate, Layout, PostFallChecks, Posture,
    ResidentInfo, RobotSpec, StaffActionKind, P2,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vigil_core::care::EventKind;
use vigil_core::robot::{LightMode, RobotMode};
use vigil_core::state::{PersonState, Role};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WingRecording {
    pub meta: WingMeta,
    /// The whole wing; apartment ids prefix their rooms, walls and furniture ("apt-1/bedroom").
    pub layout: Layout,
    /// What each room of `layout` is for.
    pub spaces: Vec<WingSpace>,
    pub apartments: Vec<WingApartment>,
    pub residents: Vec<ResidentInfo>,
    pub staff: Vec<StaffInfo>,
    /// The same robot model lives in every apartment.
    pub robot: RobotSpec,
    pub frames: Vec<WingFrame>,
    pub events: Vec<WingEvent>,
    pub breathing: Vec<BreathingSample>,
    pub visits: Vec<StaffVisitRecord>,
    pub summaries: Vec<ApartmentSummary>,
    /// Every apartment's alarm episodes, as their room nodes recorded them.
    #[serde(default)]
    #[ts(optional, as = "Option<Vec<AlarmEpisode>>")]
    pub episodes: Vec<AlarmEpisode>,
    /// Every record the room nodes uplinked: the whole episode after each
    /// change, at the node time it changed, in time order. Replayed in order
    /// they end as `episodes` (`EpisodeUpdate::replay`).
    #[serde(default)]
    #[ts(optional, as = "Option<Vec<EpisodeUpdate>>")]
    pub episode_updates: Vec<EpisodeUpdate>,
    /// Every command the night staff sent from the staff app, with the room
    /// node's answer, in time order.
    #[serde(default)]
    #[ts(optional, as = "Option<Vec<WingStaffCommand>>")]
    pub staff_commands: Vec<WingStaffCommand>,
}

/// A staff-app command one of the night staff sent, as the staff app sent
/// it and the room node answered it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WingStaffCommand {
    pub t: f32,
    pub apartment_id: String,
    /// The episode it names (its key on the apartment's room node).
    pub episode: EpisodeKey,
    pub action: StaffActionKind,
    /// The carer's staff id.
    pub by: String,
    /// With a fall's resolution: the post-fall checks.
    pub post_fall: Option<PostFallChecks>,
    pub command_id: String,
    /// The staff app's note (the resolution note); the room node does not need it.
    pub note: String,
    pub outcome: CommandOutcome,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WingMeta {
    pub contract_version: u32,
    pub id: String,
    pub title: String,
    pub description: String,
    pub start_clock_s: f32,
    /// The evening the run started on and the site's timezone (as `RecordingMeta.calendar`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub calendar: Option<crate::RunCalendar>,
    pub duration_s: f32,
    pub frame_rate_hz: f32,
    pub generator: String,
    /// What fed each room node's care engine: the camera perception model,
    /// or (marked as such) the simulator's ground truth used as scaffolding.
    pub posture_source: String,
    pub physics_notes: Vec<String>,
    /// Sources of the layout dimensions and staffing figures.
    pub sources: Vec<String>,
    /// The run's acceptance check and its outcome, recorded with the data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub acceptance: Option<Acceptance>,
}

/// Whether a run is valid, by a stated rule, and how well the room nodes did.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Acceptance {
    /// The rule the run was checked against, in words.
    pub rule: String,
    pub passed: bool,
    /// What failed the rule (empty when passed).
    pub failures: Vec<String>,
    /// Reference alerts (the product's rules on the truth) and how many the room nodes raised.
    pub reference_alerts: u32,
    pub detected: u32,
    /// Room-node alerts that match no reference alert.
    pub false_alerts: u32,
    /// Of `reference_alerts`, how many no installed device can detect
    /// (`DetectionScore.not_detectable`): not counted as misses.
    #[serde(default)]
    pub not_detectable: u32,
    /// Story failures decided not to block the run, each with its cause and
    /// owner (vigil-wing `story::KNOWN_FINDINGS`); `failures` holds the rest.
    #[serde(default)]
    pub findings: Vec<AcceptanceFinding>,
}

/// A story failure that is known and owned: published with the run, not hidden.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AcceptanceFinding {
    /// The apartment and the check, e.g. `apt-7/breathing`.
    pub key: String,
    /// The failure as the check reported it.
    pub failure: String,
    pub cause: String,
    pub owner: String,
    /// Who decided it does not block, and when.
    pub decided: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum SpaceRole {
    ApartmentBedroom,
    ApartmentBathroom,
    ApartmentLiving,
    Corridor,
    Lounge,
    Dining,
    NurseStation,
    StaffRoom,
    Utility,
    Entrance,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WingSpace {
    pub room_id: String,
    pub role: SpaceRole,
    pub apartment_id: Option<String>,
}

/// One resident apartment: the standard layout moved to `origin` and turned
/// by `yawRad` (0 or π): wing = origin + R(yaw) · local.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WingApartment {
    pub id: String,
    pub number: u32,
    pub name: String,
    pub resident_id: String,
    pub robot_id: String,
    pub ceiling_node_id: String,
    pub origin: P2,
    pub yaw_rad: f32,
    /// Entry door centre, bed (pelvis lying) and robot dock, in wing coordinates.
    pub door: P2,
    pub bed: P2,
    pub dock: P2,
    /// The apartment's care places, as its installer enters them at
    /// commissioning. Only the wing's layout record carries them (vigil-wing
    /// `vigil_wing_record --layout-only`, fixtures/wing/layout.json); a run's
    /// recording does not, so a run never feeds the commissioning it ran on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub places: Option<ApartmentPlaces>,
    /// Site path of this apartment's own recording (the Twin contract,
    /// `Recording`, in the apartment's frame) from the same run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub recording: Option<String>,
    /// sha256 of that recording's JSON (before compression).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub recording_sha256: Option<String>,
}

/// An apartment's care places in site (wing) coordinates: metres, radians.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ApartmentPlaces {
    /// The robot's docking pose: x, y and heading, its centre backed onto its dock.
    pub dock: [f32; 3],
    /// Where the robot waits, clear of the resident's routes.
    pub wait_point: P2,
    /// Where the walking aid is delivered, within reach of the bed edge.
    pub aid_bedside: P2,
    /// Where the resident stands up at the bed (pelvis): the aid is
    /// delivered with its grips towards it.
    pub stand_up: P2,
    /// The walking aid's heading at its parking place in the site map.
    pub aid_parked_yaw: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StaffInfo {
    pub id: String,
    pub display_name: String,
    pub role_title: String,
    /// Where they wait between calls.
    pub station: P2,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WingFrame {
    pub t: f32,
    pub people: Vec<WingPerson>,
    pub robots: Vec<WingRobot>,
    /// Walking aids.
    pub objects: Vec<WingObject>,
    /// Every apartment's door leaf angles, by the wing layout's opening ids
    /// (`apt-N/door-bath`): the same doors as each apartment's own frames
    /// (`WorldFrame::doors`). Absent in wing recordings written before door
    /// leaves (they read and write unchanged); a door without an entry is an
    /// empty gap.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<DoorFrame>>")]
    pub doors: Vec<DoorFrame>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WingPerson {
    pub id: String,
    pub role: Role,
    /// Apartment the person is in now, if any (corridor and shared rooms: none).
    pub apartment_id: Option<String>,
    pub position: P2,
    pub yaw_rad: f32,
    pub posture: Posture,
    pub support_height_m: f32,
    /// Simulator ground truth (for display and scoring only).
    pub truth_state: PersonState,
    /// What the room node perceived (residents in their apartment), if anything.
    pub perceived_state: Option<PersonState>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WingRobot {
    pub id: String,
    pub apartment_id: String,
    pub position: P2,
    pub yaw_rad: f32,
    pub linear_speed_m_s: f32,
    pub neck_m: f32,
    pub mode: RobotMode,
    pub light: LightMode,
    /// Deprecated and unused since walker delivery was descoped
    /// (2026-11-15): the robot tows nothing, so it is false. Kept, never
    /// dropped (ledger N-41), so recordings made before still read.
    pub towing: bool,
    pub battery_pct: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WingObject {
    pub id: String,
    pub apartment_id: String,
    pub position: P2,
    pub yaw_rad: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WingEvent {
    /// Apartment the event belongs to (none for wing-wide events).
    pub apartment_id: Option<String>,
    pub event: CareEvent,
}

/// One staff call: from the alert to leaving the apartment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StaffVisitRecord {
    pub staff_id: String,
    pub apartment_id: String,
    pub reason: EventKind,
    pub alerted_t: f32,
    pub acknowledged_t: Option<f32>,
    pub arrived_t: Option<f32>,
    pub left_t: Option<f32>,
    /// Walking distance from where the call found them to the resident, metres.
    pub walk_m: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ApartmentSummary {
    pub apartment_id: String,
    pub resident_id: String,
    /// What happened (scenario, one line).
    pub night: String,
    pub alerts: u32,
    pub alarms: u32,
    /// From the alert that called staff to staff with the resident, seconds.
    pub staff_response_s: Option<f32>,
    pub breathing_estimates: u32,
    /// Mean |estimate - truth| of the room node's breathing rate, bpm.
    pub breathing_mean_abs_error_bpm: Option<f32>,
    /// Scoring of the room node's events against the true story.
    pub detection: Vec<DetectionScore>,
    /// Room-node alerts with no matching true event (false alerts).
    pub false_alerts: u32,
}

/// One true event of the night and whether (and how fast) the room node raised it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DetectionScore {
    pub kind: EventKind,
    /// When it truly happened.
    pub true_t: f32,
    /// When the room node raised it, if it did.
    pub detected_t: Option<f32>,
    /// `detectedT − trueT`, signed: negative when the node raised it slightly
    /// before the reference (frame timing).
    pub time_to_detect_s: Option<f32>,
    /// Why no device installed in the apartment can detect it, when none can
    /// (e.g. the door rule at an exit no node sees): then it
    /// is not a miss of the room node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub not_detectable: Option<String>,
    /// A long bathroom stay the node raised inside the true stay but more
    /// than E-F's reported-only early bound (vigil-perception-lab
    /// `e2::EF_EARLY_BEFORE_S`, 5 s) before the reference: how much before,
    /// s. It counts as detected and is reported as early (ledger N-61).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub early_by_s: Option<f32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apartment(places: Option<ApartmentPlaces>) -> WingApartment {
        WingApartment {
            id: "apt-5".into(),
            number: 5,
            name: "Room 5".into(),
            resident_id: "r5".into(),
            robot_id: "robot-5".into(),
            ceiling_node_id: "ceiling-node-5".into(),
            origin: [19.4, 4.72],
            yaw_rad: core::f32::consts::PI,
            door: [11.05, 3.62],
            bed: [18.25, 1.97],
            dock: [15.8, 3.5],
            places,
            recording: None,
            recording_sha256: None,
        }
    }

    /// An apartment with its care places and one without both read back as
    /// written; the places are camelCase, and without them the key is absent
    /// (a run's recording), as in every wing written before them.
    #[test]
    fn an_apartment_round_trips_with_and_without_its_care_places() {
        let places = ApartmentPlaces {
            dock: [15.9, 3.25, -1.5707964],
            wait_point: [15.8, 3.52],
            aid_bedside: [17.55, 2.82],
            stand_up: [18.1, 2.77],
            aid_parked_yaw: core::f32::consts::PI,
        };
        let with = apartment(Some(places.clone()));
        let v = serde_json::to_value(&with).unwrap();
        let mut keys: Vec<&str> = v["places"].as_object().expect("the places").keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["aidBedside", "aidParkedYaw", "dock", "standUp", "waitPoint"]);
        assert_eq!(v["places"]["dock"].as_array().map(Vec::len), Some(3));
        let back: WingApartment = serde_json::from_value(v).unwrap();
        assert_eq!(back, with);
        assert_eq!(back.places, Some(places));

        let without = apartment(None);
        let v = serde_json::to_value(&without).unwrap();
        assert!(v.get("places").is_none(), "{v}");
        let back: WingApartment = serde_json::from_value(v).unwrap();
        assert_eq!(back, without);
    }
}
