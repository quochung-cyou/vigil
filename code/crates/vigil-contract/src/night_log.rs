//! A home night as compact logs, one per apartment: what the product
//! raised and perceived, and the simulator's truth beside it (scoring only).
//! Written by `vigil_wing_record` for every run (the showcase night and the
//! 12-hour routine nights); the analytics read these, never the frames.
//!
//! Times are seconds since the night's start (`startClockS` is its wall
//! clock, seconds after midnight). Step functions list every change: the
//! value holds from `t` until the next entry.

use crate::{ActivityEpoch, AlarmEpisode, BreathingSample, CareEvent, NightSummary, SleepTimeline, StaffVisitRecord};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vigil_core::care::EventKind;
use vigil_core::state::PersonState;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HomeNightLog {
    pub contract_version: u32,
    /// The home run's id (`WingMeta.id` of the same run).
    pub run_id: String,
    /// Night index (0 for a single run; night n of a routine series).
    pub night: u32,
    /// The routine's day seed (night n is day seed + n), when the residents
    /// followed their routines; absent for a scripted night.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, as = "Option<f64>")]
    pub day_seed: Option<u64>,
    pub start_clock_s: f32,
    /// The evening the run started on and the site's timezone (as `RecordingMeta.calendar`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub calendar: Option<crate::RunCalendar>,
    pub duration_s: f32,
    pub generator: String,
    pub apartments: Vec<ApartmentNightLog>,
    pub visits: Vec<StaffVisitRecord>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ApartmentNightLog {
    pub apartment_id: String,
    pub resident_id: String,
    /// What the product raised: the room node's care rules, the robot, the staff app.
    pub events: Vec<CareEvent>,
    /// The room node's perceived resident state at every change.
    pub perceived: Vec<StateChange>,
    /// Breathing estimates of the room node's and the robot's radars.
    pub breathing: Vec<BreathingSample>,
    /// The robot's mode at every change, with the mission's message of that tick.
    #[serde(default)]
    pub robot: Vec<RobotModeChange>,
    /// Every leg of the robot's errands as its mission started it, with
    /// the path it planned then (what the leg's time bound is set from).
    #[serde(default)]
    pub robot_legs: Vec<RobotLeg>,
    /// The room node's own insights over the run (vigil-nodes InsightsFinish:
    /// what its sleep and behaviour analysis computed live from its radar
    /// estimates with their flags and its perception frames). Absent when the
    /// run did not configure the node's insights.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub insights: Option<RoomNodeInsights>,
    /// The room node's alarm episodes (vigil_care::episode); absent in logs
    /// written before the episodes were recorded.
    #[serde(default)]
    #[ts(optional, as = "Option<Vec<AlarmEpisode>>")]
    pub episodes: Vec<AlarmEpisode>,
    /// The simulator's truth (scoring only, never seen by the product).
    pub truth: NightTruth,
}

/// One room node's insights report: its 30 s epochs, the night summary and
/// the sleep timeline. The node's reply to InsightsFinish is this type
/// (vigil-nodes `InsightsReportMsg` is an alias).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RoomNodeInsights {
    pub epochs: Vec<ActivityEpoch>,
    pub summary: NightSummary,
    pub timeline: SleepTimeline,
}

/// A robot mode that holds from `t` until the next change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RobotModeChange {
    pub t: f32,
    pub mode: vigil_core::robot::RobotMode,
    /// The mission's message when the mode changed (or the mode's name).
    pub note: String,
}

/// One leg of an errand as the robot's mission started it
/// (vigil-robot `LegStart`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RobotLeg {
    pub t: f32,
    pub leg: RobotLegKind,
    /// Length of the path the robot planned when the leg started, m (its
    /// time bound is vigil-robot `fall_leg_bound_s` of it).
    pub planned_m: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum RobotLegKind {
    /// Recorded before the 2026-11-15 descope; nothing produces it. The aid
    /// errand's leg to the walking aid, up to its hitch reading seated: walker
    /// delivery is descoped (docs/results/walker_delivery_descoped.md); kept
    /// so night logs recorded before then still read.
    Fetch,
    /// Recorded before the 2026-11-15 descope; nothing produces it. The aid
    /// errand's leg with the aid on the hitch, to the bedside (as `Fetch`).
    Push,
    /// A fall response, to the resident (up to RobotArrived).
    Fall,
}

/// A state that holds from `t` until the next change.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StateChange {
    pub t: f32,
    pub state: PersonState,
}

/// A flag that holds from `t` until the next change.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FlagChange {
    pub t: f32,
    pub on: bool,
}

/// What truly happened to the resident.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NightTruth {
    /// The resident's true state at every change.
    pub states: Vec<StateChange>,
    /// Asleep (true) or awake, at every change: sleep onset and waking.
    pub asleep: Vec<FlagChange>,
    /// In their apartment (true) or out of it, at every change.
    pub in_apartment: Vec<FlagChange>,
    /// The alerts the product's own care rules raise on the true states and
    /// the true walking-aid distance (the reference a perfect camera would
    /// give): what each room node alert is scored against.
    pub reference_alerts: Vec<ReferenceAlert>,
    /// Where the walking aid truly stood each time the robot said it brought
    /// it: what the night check judged the deliveries on, at every detail
    /// level. Recorded before the 2026-11-15 descope; nothing produces it:
    /// walker delivery is descoped (docs/results/walker_delivery_descoped.md),
    /// kept so night logs recorded before then still read. Absent in logs
    /// written before it was recorded.
    #[serde(default)]
    #[ts(optional, as = "Option<Vec<AidPoseAt>>")]
    pub aid_deliveries: Vec<AidPoseAt>,
    /// Every press of the resident's E-Call pendant and how each of its
    /// transmissions fared on the radio link (vigil-world `pendant`): what the
    /// night check counts delivered and failed presses on. Absent when the
    /// resident pressed nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<PendantPress>>")]
    pub pendant_presses: Vec<PendantPress>,
}

/// One press of the resident's E-Call pendant (scoring only): its alarm frame's
/// transmissions, the first and the pendant's retries, and what came of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PendantPress {
    /// When the resident pressed, on the night log's clock (the World's tick time).
    pub t: f32,
    /// The alarm frame's counter: every retry carries it, and the receiver
    /// raises one alarm for all of them.
    pub counter: u32,
    /// The apartment's en-suite door when the resident pressed
    /// (docs/devices/ECALL.md, "In the World").
    pub ensuite_door: EnsuiteDoor,
    /// The channel set that door selects. Each transmission reads the door
    /// again when it goes out (its `channel_set`).
    pub channel_set: ChannelSet,
    pub attempts: Vec<PendantAttempt>,
    /// When the room's receiver first accepted the frame, so its alarm went to
    /// the care rules; absent if it never did (a failed press).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub heard_t: Option<f32>,
    /// When the pendant got the receiver's acknowledgement (two buzzes); absent if it never did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub acked_t: Option<f32>,
    /// When the pendant gave up, 10 min without an acknowledgement; absent if it did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub gave_up_t: Option<f32>,
}

/// One transmission of a press's frame, pendant to the room's receiver.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PendantAttempt {
    /// When it went on air.
    pub t: f32,
    /// The power it arrived with at the receiver, dBm (the CC1312R's
    /// sensitivity is -118 dBm); absent when there was no link to compute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rx_dbm: Option<f32>,
    /// The pendant's carrier minus the receiver's, Hz.
    pub offset_hz: f32,
    /// The channel set its path gain was read from, chosen by the en-suite
    /// door's state at this transmission. Absent when there was no link to
    /// compute, and in logs written before it was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub channel_set: Option<ChannelSet>,
    /// Why the receiver did not hear it; absent: heard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub lost: Option<PendantLoss>,
    /// The receiver's acknowledgement reached the pendant.
    pub acked: bool,
}

/// Why a pendant transmission was not heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum PendantLoss {
    /// The two units' carrier offset puts the signal outside the receiver's
    /// channel filter (TI SWRA682 eq. 2), whatever the power.
    FrequencyOffset,
    /// Bit errors at the power it arrived with broke its CRC.
    Power,
    /// The wearer was out of their apartment, where the World has no position
    /// for them and so no link: the frame is counted lost.
    OutOfApartment,
}

/// The pressing apartment's en-suite door, as the World models it: its
/// varied leaf's angle (vigil-world `pendant::ensuite_door_state`; simulator truth).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum EnsuiteDoor {
    /// The leaf open square to its wall, or a doorway without a leaf.
    Open,
    /// The leaf between closed and open.
    PartOpen,
    /// The leaf shut in its opening.
    Closed,
}

/// Which of DEVICES' E-Call channel sets a path gain is read from
/// (docs/devices/ECALL.md, "In the World"): the full-wave maps are solved
/// with each apartment's varied leaf closed and with it open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum ChannelSet {
    /// The interior doors open: an open en-suite door.
    Open,
    /// The interior doors closed: a closed en-suite door.
    Closed,
    /// The worse (lower) path gain of the two per cell, for each of the
    /// receiver's polarisations [D]: a part-open en-suite door, or one whose
    /// state the World does not hold.
    PerCellWorse,
}

/// The walking aid's true pose at one of the robot's deliveries: the World's
/// walker at the end of the tick the robot said "Walking aid is at the
/// bedside", the state a recorded frame of that tick keeps (scoring only).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AidPoseAt {
    /// The delivery event's time, on the night log's clock (the World's tick time).
    pub t: f32,
    /// The aid's centre, m (apartment frame).
    pub position: [f32; 2],
    /// Its heading, rad.
    pub yaw_rad: f32,
    /// When the delivery's errand was dispatched, on the same clock (vigil-wing
    /// errands: the errand's first "Robot bringing the walking aid"). Absent
    /// if no aid errand was open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub errand: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReferenceAlert {
    pub t: f32,
    pub kind: EventKind,
}
