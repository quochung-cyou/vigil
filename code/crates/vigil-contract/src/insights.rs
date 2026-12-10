//! Sleep, behaviour and fall-risk insights (vigil-insights): what the room
//! node and the cloud compute from the product's own outputs (camera
//! perception, the ceiling radar's breathing pipeline, the care rules), for
//! the dashboard's status cards, night summaries, sleep timelines and
//! care-plan suggestions.
//!
//! Night clock: a night is named by the date of its evening (`night`,
//! "YYYY-MM-DD"). Its times are seconds after local midnight at the start of
//! that date, so 22:00 is 79 200 and 02:00 the next morning is 93 600.
//!
//! Nothing here is a diagnosis. Suggestions are decision support: staff
//! accept or reject each one, and the decision is kept.

use crate::MobilitySummary;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The care plan's fall-risk level, set by staff.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum FallRisk {
    Low,
    Medium,
    High,
}

/// Where a number comes from. Every insight output carries one, and every
/// constant it used is listed with its own (`DesignValue`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum ProvenanceKind {
    /// Computed by product code from product outputs in the simulated world.
    MeasuredInSim,
    /// A design choice [D] (a threshold, a window, a definition).
    Design,
    /// Follows from a scripted behaviour model or timetable, not measured.
    Scripted,
    /// The simulator's ground truth (scoring only).
    Truth,
}

/// A file or model an output was computed from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InputDigest {
    pub name: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Provenance {
    pub kind: ProvenanceKind,
    /// The code that produced the values, with its version.
    pub method: String,
    pub inputs: Vec<InputDigest>,
    /// What the inputs themselves rest on (e.g. simulated carers' timings).
    pub notes: Vec<String>,
}

/// A constant the computation used, with where it comes from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DesignValue {
    pub name: String,
    pub value: f32,
    pub unit: String,
    pub kind: ProvenanceKind,
    pub note: String,
}

/// What the resident is doing, as the product sees it (status cards and the
/// sleep timeline share it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum ResidentActivity {
    /// In bed and scored asleep.
    Asleep,
    /// In bed (lying or sitting up) and scored awake.
    AwakeInBed,
    /// In bed, sleep not scored (no fitted sleep model on the node).
    InBed,
    /// Sitting on the bed edge.
    OnBedEdge,
    /// Out of bed in the apartment (standing, walking, in a chair).
    UpInRoom,
    InBathroom,
    /// Not in the apartment (left through a door out of it).
    OutOfRoom,
    /// On the floor (kneeling, sitting or lying on it).
    OnFloor,
    /// Outside the room node's camera view, neither in the bathroom nor
    /// through a door out of the apartment (e.g. in the living room, which has no
    /// room node yet). Not observed, never a guessed place.
    NotObserved,
    /// The room node produced no usable output.
    NoData,
}

/// Where the resident was during a 30 s epoch, from the room node's
/// perceived states (the majority over the epoch's camera frames).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum EpochPlace {
    /// Lying or sitting up in bed.
    InBed,
    OnBedEdge,
    UpInRoom,
    OnFloor,
    InBathroom,
    /// Left through a door out of the apartment.
    OutOfRoom,
    /// Out of the camera's view elsewhere (not via a door zone).
    Unseen,
    /// No camera frames in the epoch.
    NoData,
}

/// The room node's per-epoch output (30 s), the input of the night and day
/// analyses. Sums over epochs give any window's totals.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ActivityEpoch {
    /// Night clock at the start of the epoch, s.
    pub start_s: f32,
    pub place: EpochPlace,
    /// Camera frames in the epoch.
    pub frames: u16,
    /// Consecutive-frame pairs in which the resident's body moved.
    pub movement: u16,
    /// Staff perceived in the apartment during the epoch.
    pub carer: bool,
    /// Ceiling-radar estimates in the epoch that its report gate flagged for
    /// body motion (vigil-core `BreathingFlag::Motion`).
    pub radar_motion: u16,
    /// Median of the ceiling radar's reportable breathing estimates in the epoch.
    pub breathing_bpm: Option<f32>,
    /// Scored asleep by the room node's sleep model; None when the node has
    /// no fitted model (sleep is then not reported).
    pub asleep: Option<bool>,
    /// Distance along the resident's perceived floor track while walking, m.
    pub walked_m: f32,
    /// Time perceived walking (with or without the aid), s.
    pub walking_s: f32,
    /// Of which with the walking aid, s.
    pub aid_walking_s: f32,
    /// Perceived transitions from seated to standing or walking.
    pub sit_to_stand: u16,
}

/// A live status card: the resident's activity and how long it has lasted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ResidentStatusCard {
    pub resident_id: String,
    pub apartment_id: String,
    /// Night the clock refers to (date of its evening).
    pub night: String,
    pub activity: ResidentActivity,
    /// When the current activity began (night clock, s).
    pub since_clock_s: f32,
    /// Staff are with the resident (perceived in the apartment now).
    pub carer_present: bool,
    /// Latest breathing estimate of the ceiling radar, if recent.
    pub breathing_bpm: Option<f32>,
    pub breathing_clock_s: Option<f32>,
    /// Time of the last product output the card was computed from.
    pub updated_clock_s: f32,
    pub provenance: Provenance,
}

/// A run of one activity in a night's sleep timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TimelineSegment {
    pub start_s: f32,
    pub end_s: f32,
    pub activity: ResidentActivity,
}

/// One night's timeline over the analysis window, gap-free and in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SleepTimeline {
    pub resident_id: String,
    pub night: String,
    pub window_start_s: f32,
    pub window_end_s: f32,
    pub segments: Vec<TimelineSegment>,
    pub provenance: Provenance,
}

/// One night, summarised on the room node (only this leaves the device).
/// Times are night-clock seconds; durations seconds. Fields are None when the
/// night has no main sleep period (e.g. the resident never went to bed).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NightSummary {
    pub resident_id: String,
    pub apartment_id: String,
    pub night: String,
    pub window_start_s: f32,
    pub window_end_s: f32,
    /// Fraction of the window covered by product output (0-1).
    pub coverage: f32,
    /// Into bed for the night: start of the main sleep period.
    pub bedtime_s: Option<f32>,
    pub sleep_onset_s: Option<f32>,
    /// End of the last sleep epoch of the main sleep period.
    pub final_wake_s: Option<f32>,
    /// Out of bed for the morning: end of the main sleep period.
    pub rise_s: Option<f32>,
    pub sleep_onset_latency_s: Option<f32>,
    /// Bedtime to rise.
    pub sleep_period_s: f32,
    /// In bed within the sleep period.
    pub time_in_bed_s: f32,
    pub total_sleep_s: f32,
    /// Wake after sleep onset, up to the final wake (in or out of bed).
    pub waso_s: f32,
    /// Total sleep / sleep period.
    pub efficiency: Option<f32>,
    /// Wake bouts between sleep onset and the final wake.
    pub wake_ups: u32,
    /// From in bed to out of bed within the sleep period (the morning rise
    /// is not counted).
    pub bed_exits: u32,
    pub bathroom_visits: u32,
    pub bathroom_s: f32,
    pub out_of_room_visits: u32,
    pub out_of_room_s: f32,
    /// Ceiling-radar breathing estimates taken while asleep.
    pub breathing_samples: u32,
    pub breathing_median_bpm: Option<f32>,
    pub breathing_p10_bpm: Option<f32>,
    pub breathing_p90_bpm: Option<f32>,
    /// Epochs with body movement per hour asleep.
    pub movement_per_hour: Option<f32>,
    /// Time in the window the resident was outside the camera's view
    /// (`ResidentActivity::NotObserved`), s.
    pub not_observed_s: f32,
    /// Walking over the whole window, from the perceived track. (Alarm
    /// episodes and how staff answered them are the room node's own
    /// records, `AlarmEpisode` (vigil_care::episode), logged beside this
    /// summary; the insights do not keep a second copy.)
    pub mobility: MobilitySummary,
    pub provenance: Provenance,
    /// Every constant the summary used.
    pub parameters: Vec<DesignValue>,
}

/// A quantity tracked across nights.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum InsightMetric {
    BedtimeS,
    SleepOnsetLatencyS,
    FinalWakeS,
    TotalSleepS,
    Efficiency,
    WasoS,
    WakeUps,
    BedExits,
    BathroomVisits,
    OutOfRoomS,
    BreathingMedianBpm,
    MovementPerHour,
}

/// Mean, spread and range of a metric over nights.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MetricStat {
    pub metric: InsightMetric,
    pub nights: u32,
    pub mean: f32,
    pub sd: f32,
    pub median: f32,
    pub min: f32,
    pub max: f32,
}

/// A metric whose recent nights differ from the resident's own baseline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BehaviourChange {
    pub metric: InsightMetric,
    pub recent_nights: u32,
    pub recent_mean: f32,
    pub baseline_nights: u32,
    pub baseline_median: f32,
    /// Robust spread of the baseline (1.4826 x median absolute deviation).
    pub baseline_spread: f32,
    /// (recent mean - baseline median) / spread.
    pub z: f32,
    pub rising: bool,
}

/// Common behaviours over the last nights, with changes from the baseline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BehaviourSummary {
    pub resident_id: String,
    pub nights: u32,
    pub first_night: String,
    pub last_night: String,
    /// One entry per metric that had a value on at least one night.
    pub stats: Vec<MetricStat>,
    pub changes: Vec<BehaviourChange>,
    pub provenance: Provenance,
    pub parameters: Vec<DesignValue>,
}

/// A published finding a suggestion rests on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EvidenceRef {
    pub id: String,
    pub citation: String,
    pub finding: String,
}

/// Why a suggestion was made: an observed value against its threshold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SuggestionReason {
    pub metric: InsightMetric,
    /// Mean over the recent nights.
    pub value: f32,
    pub nights: u32,
    pub baseline: Option<f32>,
    pub threshold: f32,
    /// Plain-language explanation for staff.
    pub text: String,
    pub evidence: Vec<EvidenceRef>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum SuggestionStatus {
    Pending,
    Accepted,
    Rejected,
    /// Replaced by a newer suggestion before anyone decided.
    Superseded,
}

/// A suggested change to the care plan's fall-risk level, for staff to
/// accept or reject. Not a prediction (NICE NG249 1.1.1 advises against
/// falls-risk prediction tools): it reports observed changes and points to
/// the parts of the comprehensive falls assessment they bear on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RiskSuggestion {
    pub id: String,
    pub resident_id: String,
    /// Night whose summary triggered it.
    pub created_night: String,
    pub current: FallRisk,
    pub proposed: FallRisk,
    pub reasons: Vec<SuggestionReason>,
    /// Comprehensive falls assessment items to review (NICE NG249 1.2.2).
    pub review_items: Vec<String>,
    pub status: SuggestionStatus,
    pub decided_by: Option<String>,
    /// ISO 8601 time of the decision.
    pub decided_at: Option<String>,
    pub note: Option<String>,
    pub provenance: Provenance,
    pub parameters: Vec<DesignValue>,
}

/// Staff's decision on a suggestion (dashboard to cloud).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SuggestionDecision {
    pub suggestion_id: String,
    pub accept: bool,
    pub by: String,
    /// ISO 8601.
    pub at: String,
    pub note: Option<String>,
}
