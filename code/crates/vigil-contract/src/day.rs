//! A whole day for a ward: compact timelines, summaries and links to the
//! detailed 10 Hz episode recordings.

use crate::{AlarmEpisode, BreathingSample, CareEvent, DesignValue, Layout, Provenance, ResidentInfo, RobotMode};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vigil_core::state::PersonState;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DayMeta {
    pub contract_version: u32,
    pub id: String,
    pub title: String,
    /// Human label of the day: its date ("12 November 2026") for a day
    /// assembled from a home run; "Simulated day 1" in older files.
    pub day_label: String,
    /// The day's local date, "YYYY-MM-DD": the date after the evening the run
    /// starts on (the run's `RunCalendar`). Absent in files from before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub date: Option<String>,
    /// Seconds after local midnight covered: [start, end).
    pub start_clock_s: f32,
    pub end_clock_s: f32,
    pub generator: String,
    /// The commit of the checkout that wrote the file (`git rev-parse HEAD`,
    /// with "-dirty" when tracked files differed from it), audit A-22.
    /// Absent in files from before and in an assembled day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub commit: Option<String>,
    pub physics_notes: Vec<String>,
    /// How the file was made: the command, the code version and the sha256
    /// of every input it read (audit A-22). Absent in files from before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub provenance: Option<Provenance>,
}

/// One apartment's day as replayable frames: a `Recording` file whose
/// frames are change-gated keyframes of the engine's 10 Hz frames
/// (vigil-day `keyframes`): blending consecutive frames as the website does
/// reproduces every source frame within `tolerances`, and every discrete
/// value (posture, state, robot mode, who is present) exactly.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DayFrames {
    pub apartment_id: String,
    pub resident_ids: Vec<String>,
    /// The frames file's own `RecordingMeta.id` (what the website's feed
    /// reports once it plays this file).
    pub recording_id: String,
    /// Path relative to the site root, e.g. "recordings/day_apt-1.json.gz".
    pub file: String,
    /// sha256 of the file's JSON (before compression).
    pub sha256: String,
    /// Day clock of the file's t = 0, seconds after midnight (negative when
    /// the file starts the evening before).
    pub start_clock_s: f32,
    /// Engine frames the keyframes stand for, and how many were kept.
    pub source_frames: u32,
    pub kept_frames: u32,
    /// Replay tolerances [D] (vigil-day `keyframes::Tolerances`).
    pub tolerances: Vec<DesignValue>,
}

/// A run of one state. Times are seconds after local midnight.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StateSpan {
    pub start_s: f32,
    pub end_s: f32,
    pub state: PersonState,
    /// Asleep (only meaningful in bed or chair).
    pub asleep: bool,
    /// Room id from the layout ("bedroom", "bathroom", "living", "dining").
    pub room: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SleepSummary {
    /// Night window the summary covers, seconds after midnight (may wrap).
    pub window_start_s: f32,
    pub window_end_s: f32,
    pub time_in_bed_s: f32,
    pub time_asleep_s: f32,
    pub wake_ups: u32,
    pub bed_exits: u32,
    /// time asleep / time in bed.
    pub efficiency: f32,
    pub mean_breathing_bpm: f32,
    /// Staff visits (visit records whose carer arrived in the window) and
    /// the robot's help (FetchingAid / Responding activities that started
    /// in it), counted over the whole window even where it lies before the
    /// day's start (the evening before). Absent in files whose day stands
    /// for a repeating day: count over the wrapped window instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub staff_visits: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub robot_helps: Option<u32>,
    /// Lowest and highest ceiling-radar estimate while scored asleep in the window, per minute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub asleep_breathing_range_bpm: Option<[f32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MobilitySummary {
    pub walking_s: f32,
    pub walking_distance_m: f32,
    pub mean_walking_speed_m_s: f32,
    pub sit_to_stand_count: u32,
    pub uses_aid_fraction: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ResidentDay {
    pub info: ResidentInfo,
    pub timeline: Vec<StateSpan>,
    /// How long the first span's state had already lasted when the day
    /// began (the run before `startClockS`), seconds. Absent when the
    /// generator did not simulate the time before the day: then a duration
    /// at the day's start is "since before" it, never counted from 00:00.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub carried_in_s: Option<f32>,
    pub breathing: Vec<BreathingSample>,
    pub events: Vec<CareEvent>,
    pub sleep: SleepSummary,
    pub mobility: MobilitySummary,
    /// How the timeline and the summaries were computed (vigil-insights on
    /// the room node's own outputs: measured in sim, design, scripted or
    /// truth) and the constants they used. Absent in files from before: the
    /// page then shows the numbers as untagged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub provenance: Option<Provenance>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<DesignValue>>")]
    pub parameters: Vec<DesignValue>,
    /// The day's alarm episodes as the room node recorded them
    /// (vigil_care::episode: raised, acknowledged and arrived in the staff
    /// app, escalated, resolved), on the day clock: every episode open at
    /// some time of the day, so one carried in from last night opens before 0.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<AlarmEpisode>>")]
    pub episodes: Vec<AlarmEpisode>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum VisitKind {
    Routine,
    Medication,
    Meal,
    Hygiene,
    AlarmResponse,
    Family,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Visit {
    pub start_s: f32,
    pub end_s: f32,
    pub resident_id: String,
    pub kind: VisitKind,
    /// Staff member or visitor id.
    pub who: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RobotActivity {
    pub start_s: f32,
    pub end_s: f32,
    pub mode: RobotMode,
    pub resident_id: String,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WardRoom {
    pub id: String,
    pub name: String,
    pub resident_ids: Vec<String>,
}

/// A detailed 10 Hz recording inside the day (a `Recording` file).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EpisodeRef {
    pub id: String,
    pub title: String,
    pub resident_id: String,
    pub start_clock_s: f32,
    pub duration_s: f32,
    /// Path relative to the site root, e.g. "recordings/wing_night_apt-1.json.gz".
    pub file: String,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DayRecording {
    pub meta: DayMeta,
    /// The apartment shown in 3D (all rooms share this design).
    pub layout: Layout,
    pub ward_name: String,
    pub rooms: Vec<WardRoom>,
    pub residents: Vec<ResidentDay>,
    pub visits: Vec<Visit>,
    /// What resident 1's robot did over the day.
    pub robot: Vec<RobotActivity>,
    pub episodes: Vec<EpisodeRef>,
    /// Each apartment's frames over the day, for the 3D (people, robot,
    /// walking aid where they were). Absent in files that have none: the
    /// Day page then draws no people rather than placing them by state.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<DayFrames>>")]
    pub frames: Vec<DayFrames>,
}
