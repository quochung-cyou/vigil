//! Messages between the simulator (or the real sensors), the nodes and the
//! recorder. Sensor and care types from vigil-core go on the wire as they are;
//! the few product types without serde (poses, commands, configs) have plain
//! mirrors here with lossless conversions, so nothing is re-modelled.

use serde::{Deserialize, Serialize};
use vigil_care::Alert;
use vigil_core::care::{EventKind, Severity};
use vigil_core::radar::{RadarConfig, RadarFrame};
use vigil_core::robot::{LightMode, RobotMode};
use vigil_core::state::PersonState;
pub use vigil_core::time::MonoS;
use vigil_nav::{Grid, Pose2, VelocityCommand};
use vigil_robot::mission::{ErrandLeg, LegStart};
use vigil_robot::{BodyTargets, MissionOutput, WorldView};

pub use crate::perception_node::{CalibrationMsg, PerceptionOut, PerceptionSetup, RoomContextMsg, RoomFrameMsg};
pub use crate::radar_dsp::{BandPsdMsg, RadarDspOut};
pub use crate::insights_node::{InsightsReportMsg, InsightsSetupMsg};
use vigil_contract::{AlarmEpisode, EpisodeRaise, EpisodeResolution, EpisodeResponse, PerceptionSpec, RefusedAction};
pub use vigil_core::care::{PostFallChecks, StaffActionKind};
use vigil_contract::{CareEvent, ResidentStatusCard};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PoseMsg {
    pub x: f32,
    pub y: f32,
    pub yaw: f32,
}

impl From<Pose2> for PoseMsg {
    fn from(p: Pose2) -> Self {
        PoseMsg { x: p.x, y: p.y, yaw: p.yaw }
    }
}

impl From<PoseMsg> for Pose2 {
    fn from(p: PoseMsg) -> Self {
        Pose2 { x: p.x, y: p.y, yaw: p.yaw }
    }
}

// ---- ceiling node ---------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CeilingReq {
    /// (Re)start the breathing pipeline for this radar configuration.
    Configure(RadarConfig),
    /// One radar frame (all sweeps) from the room node's 60 GHz radar.
    Radar(RadarFrame),
    /// Load the camera perception model (path on the node) for this camera and room.
    PerceptionConfigure(PerceptionSetup),
    /// One IR camera frame: 8-bit pixels, row-major, at the calibration's size.
    Camera { t: f32, pixels: Vec<u8> },
    /// Start the night's sleep and behaviour insights (vigil-insights); from
    /// then on every camera frame and breathing estimate feeds them.
    InsightsConfigure(InsightsSetupMsg),
    /// A care event for the night's insights. Acknowledged and not used: the
    /// insights no longer read care events, because alarm episodes and staff
    /// responses are the room node's own records (CareReq::Episodes,
    /// vigil_care::episode). Kept only until the World stops sending it;
    /// then this variant and InsightsSetupMsg's node_source/staff_source go.
    InsightsEvent(CareEvent),
    /// The live status card.
    InsightsStatus,
    /// End the night: its epochs, summary and timeline.
    InsightsFinish,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CeilingRep {
    Configured,
    Radar(RadarDspOut),
    PerceptionConfigured(Result<PerceptionSpec, String>),
    Camera(Result<PerceptionOut, String>),
    InsightsConfigured(Result<(), String>),
    InsightsAck,
    InsightsStatus(Option<ResidentStatusCard>),
    InsightsReport(Result<InsightsReportMsg, String>),
}

// ---- care node ------------------------------------------------------------

/// vigil_care::Observation on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObservationMsg {
    pub t: MonoS,
    pub clock_s: f32,
    pub state: PersonState,
    pub aid_distance_m: Option<f32>,
    /// The aid distance's error bound, m: the care rule keeps an aid alert
    /// that is within reach by less than it. None: no bound known.
    #[serde(default)]
    pub aid_distance_bound_m: Option<f32>,
    /// The resident's perceived floor position now (site frame, as the room
    /// node's perception gives it); None: not seen in this frame. The door
    /// rule uses it.
    #[serde(default)]
    pub resident_pos: Option<[f32; 2]>,
}

impl From<ObservationMsg> for vigil_care::Observation {
    fn from(o: ObservationMsg) -> Self {
        vigil_care::Observation {
            t: o.t,
            clock_s: o.clock_s,
            state: o.state,
            aid_distance_m: o.aid_distance_m,
            aid_distance_bound_m: o.aid_distance_bound_m,
        }
    }
}

/// vigil_care::Alert on the wire.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AlertMsg {
    pub t: MonoS,
    pub kind: EventKind,
    pub severity: Severity,
    pub message: String,
    pub state: Option<PersonState>,
}

impl From<Alert> for AlertMsg {
    fn from(a: Alert) -> Self {
        AlertMsg {
            t: a.t,
            kind: a.kind,
            severity: a.severity,
            message: a.message,
            state: a.state,
        }
    }
}

impl From<AlertMsg> for Alert {
    fn from(a: AlertMsg) -> Self {
        Alert {
            t: a.t,
            kind: a.kind,
            severity: a.severity,
            message: a.message,
            state: a.state,
        }
    }
}

/// The care node's requests. Until it is provisioned with a resident's care
/// plan (`Provision`) the node runs every care rule on the product's default
/// plan (`CarePlanMsg::product_defaults`) and tells staff so.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CareReq {
    Observe(ObservationMsg),
    /// Start the care rules afresh with one resident's care plan and the
    /// home's dispatch policy, both commissioned (`CarePlanMsg::commissioned`;
    /// the room node is provisioned per resident): power-on state, no history.
    Provision(CarePlanMsg),
    /// The robot's depth-camera check of the open fall.
    RobotDepth(DepthCheckMsg),
    /// A carer's command in the staff app on the alarm episode it names.
    Staff(StaffActionMsg),
    /// The robot responded to the open episode (the host forwards the robot
    /// node's response events, vigil_care::is_response): recorded on it.
    Response(EpisodeResponseMsg),
    /// Every alarm episode so far (vigil_care::episode), in `CareRep.episodes`.
    Episodes,
    /// An event from a device in the apartment (the E-Call pendant's receiver,
    /// the two-way audio call); a raising one joins the alarm episodes.
    /// vigil_care::DeviceEvent goes on the wire as it is.
    Device(vigil_care::DeviceEvent),
}

/// An episode's key on its room node: the one definition,
/// vigil_core::care::EpisodeKey (the node's boot counter, that boot's random
/// nonce as 16 hex digits on the wire, and the episode's id in that boot).
pub use vigil_core::care::EpisodeKey;
pub type EpisodeKeyMsg = EpisodeKey;

/// A carer's command from the staff app (vigil_care::StaffCommand).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StaffActionMsg {
    pub t: MonoS,
    /// The episode the carer acted on, as the node announced it (`CareRep.open_episode`).
    pub episode: EpisodeKeyMsg,
    pub action: StaffActionKind,
    /// With Resolve: the post-fall checks (NICE QS86 statements 4–6).
    pub post_fall: Option<PostFallChecks>,
    /// The carer (staff pseudonym).
    pub by: Option<String>,
    /// The staff app's id for the command; the node echoes applied ones.
    pub command_id: Option<String>,
}

impl StaffActionMsg {
    /// The staff app's command id: `<apartment>/<episode id>/<action>/<t ms>`
    /// (deterministic, so a replay sends the ids the node recorded).
    pub fn command_id(apartment_id: &str, episode: u32, action: StaffActionKind, t: MonoS) -> String {
        format!("{apartment_id}/{episode}/{}/{}", action.name(), (t.secs() * 1000.0).round() as u64)
    }
}

impl From<StaffActionMsg> for vigil_care::StaffCommand {
    fn from(s: StaffActionMsg) -> Self {
        vigil_care::StaffCommand {
            t: s.t,
            episode: s.episode,
            action: s.action,
            post_fall: s.post_fall,
            by: s.by,
            command_id: s.command_id,
        }
    }
}

/// What the node did with a staff command: the contract's reply
/// (vigil_contract::CommandOutcome), which the gateway relays to the cloud.
pub use vigil_contract::CommandOutcome;

/// The contract's reply for the care rules' outcome.
pub fn command_outcome(o: vigil_care::Outcome) -> CommandOutcome {
    match o {
        vigil_care::Outcome::Applied(_) => CommandOutcome::Applied,
        vigil_care::Outcome::Refused(reason) => CommandOutcome::Rejected { reason },
        vigil_care::Outcome::Stale => CommandOutcome::Stale { reason: vigil_care::episode::NOT_THIS_BOOT.into() },
    }
}

/// The robot's response to the open episode, as the robot reported it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EpisodeResponseMsg {
    pub t: MonoS,
    pub kind: EventKind,
    pub source: String,
}

/// An alarm episode as the care node recorded it (vigil_care::Episode), in
/// the contract's types; the recorder adds the apartment, resident and node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EpisodeMsg {
    pub id: u32,
    pub boot: u32,
    #[serde(with = "vigil_core::hex_u64")]
    pub boot_nonce: u64,
    pub opened_t: MonoS,
    pub raised: Vec<EpisodeRaise>,
    pub headlines: Vec<EpisodeRaise>,
    pub acknowledged_t: Option<MonoS>,
    pub acknowledged_by: Option<String>,
    pub arrived_t: Option<MonoS>,
    pub arrived_by: Option<String>,
    pub escalated_t: Option<MonoS>,
    pub resolved_t: Option<MonoS>,
    pub resolved_by: Option<String>,
    pub resolution: Option<EpisodeResolution>,
    pub responses: Vec<EpisodeResponse>,
    pub refused: Vec<RefusedAction>,
    pub post_fall: Option<PostFallChecks>,
    pub applied_commands: Vec<String>,
    /// Whether, when and how the episode called staff under the home's
    /// dispatch policy (vigil_care::dispatch); None: none of its alerts did.
    /// Not in the uplinked record (`recorded`, vigil_contract::AlarmEpisode) yet.
    pub call: Option<EpisodeCallMsg>,
}

impl From<&vigil_care::Episode> for EpisodeMsg {
    fn from(e: &vigil_care::Episode) -> Self {
        let r = |x: &vigil_care::episode::Raised| EpisodeRaise { t: x.t, kind: x.kind, severity: x.severity };
        EpisodeMsg {
            id: e.id,
            boot: e.boot,
            boot_nonce: e.boot_nonce,
            opened_t: e.opened_t,
            raised: e.raised.iter().map(r).collect(),
            headlines: e.headlines.iter().map(r).collect(),
            acknowledged_t: e.acknowledged_t,
            acknowledged_by: e.acknowledged_by.clone(),
            arrived_t: e.arrived_t,
            arrived_by: e.arrived_by.clone(),
            escalated_t: e.escalated_t,
            resolved_t: e.resolved_t,
            resolved_by: e.resolved_by.clone(),
            resolution: e.resolution.map(|r| match r {
                vigil_care::Resolution::Staff => EpisodeResolution::Staff,
                vigil_care::Resolution::Auto => EpisodeResolution::Auto,
            }),
            responses: e
                .responses
                .iter()
                .map(|x| EpisodeResponse { t: x.t, kind: x.kind, source: x.source.clone() })
                .collect(),
            refused: e
                .refused
                .iter()
                .map(|x| RefusedAction {
                    t: x.t,
                    action: x.action,
                    by: x.by.clone(),
                    command_id: x.command_id.clone(),
                    reason: x.reason.clone(),
                })
                .collect(),
            post_fall: e.post_fall.clone(),
            applied_commands: e.applied_commands.clone(),
            call: e.call.map(Into::into),
        }
    }
}

impl EpisodeMsg {
    /// The recorded episode, with the apartment, resident and room node it belongs to.
    pub fn recorded(&self, apartment_id: &str, resident_id: &str, source: &str) -> AlarmEpisode {
        AlarmEpisode {
            id: self.id,
            boot: self.boot,
            boot_nonce: self.boot_nonce,
            apartment_id: apartment_id.to_string(),
            resident_id: resident_id.to_string(),
            source: source.to_string(),
            opened_t: self.opened_t,
            raised: self.raised.clone(),
            headlines: self.headlines.clone(),
            acknowledged_t: self.acknowledged_t,
            acknowledged_by: self.acknowledged_by.clone(),
            arrived_t: self.arrived_t,
            arrived_by: self.arrived_by.clone(),
            escalated_t: self.escalated_t,
            resolved_t: self.resolved_t,
            resolved_by: self.resolved_by.clone(),
            resolution: self.resolution,
            responses: self.responses.clone(),
            refused: self.refused.clone(),
            post_fall: self.post_fall.clone(),
            applied_commands: self.applied_commands.clone(),
        }
    }

    /// Two runs' episodes, by everything but the node's boot (its counter,
    /// how often that node's care rules have started, and its random nonce:
    /// the node's, not the episode's). What two buses' runs of the same night compare.
    pub fn same_lifecycles(a: &[EpisodeMsg], b: &[EpisodeMsg]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| *x == EpisodeMsg { boot: x.boot, boot_nonce: x.boot_nonce, ..y.clone() })
    }
}

/// What a room node's care rules run with for one resident: the product's
/// `CareConfig` and the episodes' `EpisodeConfig`, every value from the
/// home's commissioning (`CarePlanMsg::commissioned`), or before the node is
/// provisioned from the product's default plan (`CarePlanMsg::product_defaults`,
/// through the same function).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CarePlanMsg {
    pub uses_walking_aid: bool,
    /// Bathroom stays longer than this raise an alert, seconds.
    pub long_bathroom_s: f32,
    /// The apartment's exit zones from the site map, one per door out of it
    /// (site frame, as a room node runs it; the scoring-only replays'
    /// apartment frame, `demo_home::care_plan`); none: no door rule.
    #[serde(default)]
    pub exit_zones: Vec<Vec<[f32; 2]>>,
    /// At the door this long at night raises "At a door out of the apartment", s [D].
    #[serde(default = "default_exit_dwell_s")]
    pub exit_dwell_s: f32,
    /// The resident has a wander risk: leaving at night is an Alarm.
    #[serde(default)]
    pub wander_risk: bool,
    /// The resident's night window, wall-clock seconds after local midnight,
    /// [start, end), wrapping past midnight when start > end.
    pub night_start_s: f32,
    pub night_end_s: f32,
    /// A new state must hold this long before it counts, s.
    pub debounce_s: f32,
    /// The walking aid counts as out of reach beyond this distance from the bed, m.
    pub aid_reach_m: f32,
    /// The resident's care plan calls staff to their bed exit at night
    /// (vigil_care::dispatch).
    pub bed_exit_call_at_night: bool,
    /// The home's dispatch policy: which raising alerts call staff, who is
    /// called, when an unacknowledged call escalates.
    pub dispatch: DispatchPolicyValue,
}

/// The care plan's default door dwell [D] (vigil_care::door).
pub use vigil_care::DEFAULT_EXIT_DWELL_S;

pub use vigil_contract::{AlarmThresholdsValue, Assignment, DispatchPolicyValue};

fn default_exit_dwell_s() -> f32 {
    vigil_care::DEFAULT_EXIT_DWELL_S
}

/// "HH:MM" local time as seconds after midnight.
fn clock_s(hhmm: &str, what: &str) -> Result<f32, String> {
    let bad = || format!("alarm thresholds: {what} {hhmm:?} is not a local time HH:MM");
    let (h, m) = hhmm.split_once(':').filter(|(h, m)| h.len() == 2 && m.len() == 2).ok_or_else(bad)?;
    let (h, m) = (h.parse::<u32>().map_err(|_| bad())?, m.parse::<u32>().map_err(|_| bad())?);
    if h >= 24 || m >= 60 {
        return Err(bad());
    }
    Ok((h * 3600 + m * 60) as f32)
}

impl CarePlanMsg {
    /// The care plan a room node is provisioned with, from what the home
    /// commissioned for the resident and the site:
    /// - `thresholds`: the resident's alarm thresholds (the nurse-signed
    ///   `AlarmThresholds` item): night window, debounce, aid reach,
    ///   bathroom time, door alert and dwell, wander risk, the bed-exit
    ///   flag; a value left out (None) is the product's default for it;
    /// - `dispatch`: the site's `DispatchPolicy` item;
    /// - `uses_walking_aid`: the resident's record (the cloud's residents,
    ///   `ResidentView.uses_walking_aid`, set when they were admitted);
    /// - `exit_zones`: the apartment's exit zones from its site map, one per
    ///   door out of it (the confirmed map's `ApartmentExit` zones, site
    ///   frame); used when the thresholds ask for the door alert, which needs
    ///   at least one. Kept a separate argument for ledger N-32 (the
    ///   device-side provisioning fetcher); `from_commissioned` takes them
    ///   from the commissioning message.
    pub fn commissioned(
        thresholds: &AlarmThresholdsValue,
        dispatch: &DispatchPolicyValue,
        uses_walking_aid: bool,
        exit_zones: Vec<Vec<[f32; 2]>>,
    ) -> Result<CarePlanMsg, String> {
        let t = thresholds;
        if t.apartment_door_alert && exit_zones.is_empty() {
            return Err("alarm thresholds: the apartment-door alert needs the site map's exit zones, and it has none".into());
        }
        let plan = CarePlanMsg {
            uses_walking_aid,
            long_bathroom_s: t.long_bathroom_min * 60.0,
            exit_zones: if t.apartment_door_alert { exit_zones } else { Vec::new() },
            exit_dwell_s: t.exit_dwell_s.unwrap_or(DEFAULT_EXIT_DWELL_S),
            wander_risk: t.wander_risk,
            night_start_s: clock_s(&t.night_start, "nightStart")?,
            night_end_s: clock_s(&t.night_end, "nightEnd")?,
            debounce_s: t.debounce_s.unwrap_or(vigil_care::DEFAULT_DEBOUNCE_S),
            aid_reach_m: t.aid_reach_m.unwrap_or(vigil_care::DEFAULT_AID_REACH_M),
            bed_exit_call_at_night: t.bed_exit_call_at_night,
            dispatch: dispatch.clone(),
        };
        match plan.problem() {
            Some(p) => Err(p),
            None => Ok(plan),
        }
    }

    /// `commissioned`, with the exit zones of the confirmed map in `msg`
    /// (`CommissionedMsg::from_reply`): every `ApartmentExit` zone staff
    /// confirmed, in map order, in the site frame. A map the device cannot
    /// use is refused whole, its reason given (FC-1's room-node half: care
    /// places naming another map id or version, commissioned.rs): no zone of
    /// it reaches the room node.
    pub fn from_commissioned(
        thresholds: &AlarmThresholdsValue,
        dispatch: &DispatchPolicyValue,
        uses_walking_aid: bool,
        msg: &CommissionedMsg,
    ) -> Result<CarePlanMsg, String> {
        let map = msg.map.as_ref().map_err(|e| format!("the room node refuses the whole map: {e}"))?;
        CarePlanMsg::commissioned(thresholds, dispatch, uses_walking_aid, map.zones_of(vigil_contract::ZoneKind::ApartmentExit))
    }

    /// The product's default care plan (vigil_care::defaults, the one sourced
    /// table): what a room node runs from boot until it is provisioned. The
    /// table's values as the commissioning items carry them, through
    /// `commissioned` like any commissioned plan, with no exit zones (an
    /// unprovisioned node has no site map, ledger N-32: no door rule).
    pub fn product_defaults() -> CarePlanMsg {
        use vigil_care::defaults as d;
        let hhmm = |s: f32| format!("{:02}:{:02}", s as u32 / 3600, s as u32 % 3600 / 60);
        let thresholds = AlarmThresholdsValue {
            night_start: hhmm(d::DEFAULT_NIGHT_START_S),
            night_end: hhmm(d::DEFAULT_NIGHT_END_S),
            debounce_s: Some(d::DEFAULT_DEBOUNCE_S),
            aid_reach_m: Some(d::DEFAULT_AID_REACH_M),
            long_bathroom_min: d::DEFAULT_LONG_BATHROOM_S / 60.0,
            wander_risk: d::DEFAULT_WANDER_RISK,
            bed_exit_call_at_night: d::DEFAULT_BED_EXIT_CALL_AT_NIGHT,
            apartment_door_alert: d::DEFAULT_APARTMENT_DOOR_ALERT,
            exit_dwell_s: Some(d::DEFAULT_EXIT_DWELL_S),
            care_plan_ref: d::DEFAULT_CARE_PLAN_REF.into(),
        };
        let dispatch = DispatchPolicyValue {
            call_staff_for: d::DEFAULT_CALL_STAFF_FOR.to_vec(),
            assignment: contract_assignment(d::DEFAULT_ASSIGNMENT),
            escalate_after_s: d::DEFAULT_ESCALATE_AFTER_S,
        };
        CarePlanMsg::commissioned(&thresholds, &dispatch, d::DEFAULT_USES_WALKING_AID, Vec::new()).expect("the product's default care plan runs")
    }

    /// Why the care node cannot run this plan, if it cannot: a duration or
    /// distance that is not a positive number, a night time outside the day,
    /// or a dispatch policy whose escalation is not a positive time.
    pub fn problem(&self) -> Option<String> {
        let durations = [
            (self.long_bathroom_s, "long_bathroom_s"),
            (self.exit_dwell_s, "exit_dwell_s"),
            (self.debounce_s, "debounce_s"),
            (self.aid_reach_m, "aid_reach_m"),
        ];
        if let Some((v, what)) = durations.iter().find(|(v, _)| !(v.is_finite() && *v > 0.0)) {
            return Some(format!("care plan: {what} {v} is not a positive number"));
        }
        if let Some((v, what)) =
            [(self.night_start_s, "night_start_s"), (self.night_end_s, "night_end_s")].iter().find(|(v, _)| !(0.0..86_400.0).contains(v))
        {
            return Some(format!("care plan: {what} {v} is not a time of day in seconds"));
        }
        self.dispatch_policy().problem()
    }

    /// The care rules' settings.
    pub fn config(&self) -> vigil_care::CareConfig {
        vigil_care::CareConfig {
            night_start_s: self.night_start_s,
            night_end_s: self.night_end_s,
            debounce_s: self.debounce_s,
            aid_reach_m: self.aid_reach_m,
            long_bathroom_s: self.long_bathroom_s,
            uses_walking_aid: self.uses_walking_aid,
            door: (!self.exit_zones.is_empty()).then(|| vigil_care::DoorPlan {
                zones: self.exit_zones.clone(),
                dwell_s: self.exit_dwell_s,
                wander_risk: self.wander_risk,
            }),
        }
    }

    /// The commissioned dispatch policy in the care rules' terms.
    pub fn dispatch_policy(&self) -> vigil_care::DispatchPolicy {
        vigil_care::DispatchPolicy {
            call_staff_for: self.dispatch.call_staff_for.clone(),
            assignment: assignment(self.dispatch.assignment),
            escalate_after_s: self.dispatch.escalate_after_s,
        }
    }

    /// The episodes' settings: the dispatch policy and the resident's bed-exit flag.
    pub fn episodes(&self) -> vigil_care::EpisodeConfig {
        vigil_care::EpisodeConfig::new(self.dispatch_policy(), self.bed_exit_call_at_night)
    }
}

/// The contract's assignment in the care rules' terms.
pub fn assignment(a: Assignment) -> vigil_care::Assignment {
    match a {
        Assignment::NearestFree => vigil_care::Assignment::NearestFree,
        Assignment::NotifyAll => vigil_care::Assignment::NotifyAll,
    }
}

/// The care rules' assignment in the contract's terms.
pub fn contract_assignment(a: vigil_care::Assignment) -> Assignment {
    match a {
        vigil_care::Assignment::NearestFree => Assignment::NearestFree,
        vigil_care::Assignment::NotifyAll => Assignment::NotifyAll,
    }
}

/// An episode's call to staff on the wire (vigil_care::Call).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EpisodeCallMsg {
    pub t: MonoS,
    pub kind: EventKind,
    pub assignment: Assignment,
}

impl From<vigil_care::Call> for EpisodeCallMsg {
    fn from(c: vigil_care::Call) -> Self {
        EpisodeCallMsg { t: c.t, kind: c.kind, assignment: contract_assignment(c.assignment) }
    }
}

/// vigil_robot::depth::DepthCheck on the wire (robot node -> care rules).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DepthCheckMsg {
    pub t: f32,
    pub on_floor: Option<bool>,
    pub top_m: f32,
    pub length_m: f32,
    pub range_m: f32,
    pub frames: u32,
    /// A carer was with the resident during the check (absent in older messages: no).
    #[serde(default)]
    pub staff_present: bool,
}

impl From<vigil_robot::depth::DepthCheck> for DepthCheckMsg {
    fn from(c: vigil_robot::depth::DepthCheck) -> Self {
        DepthCheckMsg {
            t: c.t,
            on_floor: c.on_floor,
            top_m: c.top_m,
            length_m: c.length_m,
            range_m: c.range_m,
            frames: c.frames,
            staff_present: c.staff_present,
        }
    }
}

impl From<DepthCheckMsg> for vigil_robot::depth::DepthCheck {
    fn from(c: DepthCheckMsg) -> Self {
        vigil_robot::depth::DepthCheck {
            t: c.t,
            on_floor: c.on_floor,
            top_m: c.top_m,
            length_m: c.length_m,
            range_m: c.range_m,
            frames: c.frames,
            staff_present: c.staff_present,
        }
    }
}

/// The check's time is the robot mission's (vigil-robot's f32 seconds).
impl From<DepthCheckMsg> for vigil_care::RobotDepthObservation {
    fn from(c: DepthCheckMsg) -> Self {
        vigil_care::RobotDepthObservation {
            t: MonoS::from_f32(c.t),
            on_floor: c.on_floor,
            top_m: c.top_m,
            range_m: c.range_m,
            frames: c.frames,
            staff_present: c.staff_present,
        }
    }
}

/// One depth frame from the robot's RealSense D435 driver (vigil_robot::depth::DepthImage).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DepthMsg {
    /// Capture time, s.
    pub t: f32,
    pub width: u32,
    pub height: u32,
    pub fx: f32,
    pub fy: f32,
    pub cx: f32,
    pub cy: f32,
    /// Row-major Z, mm; 0 = no depth.
    pub depth_mm: Vec<u16>,
}

impl DepthMsg {
    pub fn image(&self) -> vigil_robot::depth::DepthImage {
        vigil_robot::depth::DepthImage {
            width: self.width,
            height: self.height,
            fx: self.fx,
            fy: self.fy,
            cx: self.cx,
            cy: self.cy,
            depth_mm: self.depth_mm.clone(),
        }
    }
}

/// The alerts the request raised and the debounced state after it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CareRep {
    pub alerts: Vec<AlertMsg>,
    /// The debounced state, as the robot's view uses it.
    pub confirmed: Option<PersonState>,
    /// The alarm episodes, filled in reply to `CareReq::Episodes` only.
    #[serde(default)]
    pub episodes: Vec<EpisodeMsg>,
    /// The open episode's key after the request: what the staff app's
    /// commands name.
    pub open_episode: Option<EpisodeKeyMsg>,
    /// In reply to `CareReq::Staff`: what the node did with the command.
    pub command: Option<CommandOutcome>,
    /// Every episode the request changed, its whole record after the change:
    /// what the node uplinks (vigil_care::Episodes::take_changed).
    pub changed_episodes: Vec<EpisodeMsg>,
}

impl CareRep {
    /// What the room node `source` sends the cloud for this reply, in order: one
    /// `Event` per alert, then one `Episode` per changed record. Every caller of
    /// the care rules hands these on (the runtime's camera loop, the E-Call bridge,
    /// the staff-command path): a changed record is in one reply only.
    /// The record's apartment and resident are left empty: the cloud takes them from
    /// the node's claim (vigil_cloud::device), which the node does not know.
    /// A message longer than `MAX_EVENT_MESSAGE_BYTES` is cut (vigil_contract::event_message).
    pub fn uplinks(&self, source: &str) -> Vec<vigil_contract::UplinkBody> {
        use vigil_contract::UplinkBody;
        let events = self.alerts.iter().map(|a| UplinkBody::Event { kind: a.kind, severity: a.severity, message: vigil_contract::event_message(&a.message), state: a.state });
        let records = self.changed_episodes.iter().map(|e| UplinkBody::Episode { episode: e.recorded("", "", source) });
        events.chain(records).collect()
    }
}

// ---- commissioning (ledger N-32) ------------------------------------------

/// What a device runs on from its commissioning record: one message to every
/// node that uses it, each node taking its own part. It is built only by
/// [`CommissionedMsg::from_reply`] (commissioned.rs) from the cloud's
/// `DeviceMapReply`, on a device and in the simulator alike.
///
/// Phase B (N-32 design r5) carries the confirmed map, its zones (KeepOut
/// included) and the step-downs sign-off. Nothing here holds the robot on a
/// missing sign-off yet. The four-item clearance gate (StepDownsConfirmed,
/// ExitsConfirmed, RobotMap and CarePlaces, all signed for this version)
/// comes after phase C. N-25's care plan joins this message later.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CommissionedMsg {
    /// The apartment's confirmed map, or why the device has none it can use.
    pub map: Result<ConfirmedMapMsg, String>,
}

/// A confirmed map version as the nodes use it, in the apartment's site frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConfirmedMapMsg {
    pub map_id: String,
    pub apartment_id: String,
    pub version: u32,
    /// The confirmed document's SHA-256 (`MapVersionView::sha256`).
    pub sha256: String,
    /// `vigil-sitemap/1` (a robot's map) or `vigil-layout/1` (a floor plan).
    pub format: String,
    /// The zones staff confirmed (`DeviceMapReply::map.zones`, never the
    /// document's own proposals), in the site frame, in map order. The
    /// robot's route places are their centres (robot.rs).
    pub zones: Vec<vigil_contract::Zone>,
    /// "No step-downs in robot zones confirmed", signed off for THIS version.
    pub step_downs: Option<SignOffMsg>,
    /// The robot's navigation part, from the same document and the reply's
    /// care places, in the same frame.
    pub robot: Result<RobotMapMsg, String>,
}

impl ConfirmedMapMsg {
    /// The polygons of the zones of `kind`, in map order.
    pub fn zones_of(&self, kind: vigil_contract::ZoneKind) -> Vec<Vec<[f32; 2]>> {
        self.zones.iter().filter(|z| z.kind == kind).map(|z| z.polygon.clone()).collect()
    }
}

/// A sign-off bound to this map version (`vigil_contract::DeviceSignOff`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SignOffMsg {
    pub item_id: String,
    pub signed_off_at: String,
    pub value_sha256: String,
}

/// The robot's part of a confirmed map, in the site frame.
///
/// Its places are the reply's care places (`DeviceMapReply::care_places`,
/// entered by staff for this map version): the dock (held to the map's own
/// docking pose, commissioned.rs), the wait point, the stand-up point and the
/// aid's heading. The resident's route places are not here: the robot node
/// takes them from the confirmed zones (`ConfirmedMapMsg::zones`).
///
/// Stated limit (N-32 design D-3, agreed): the Demo's robot navigates on its
/// floor plan's rasterised grid; a real install's robot uses its own
/// registered map (D-3 (a)), which waits for mapping's S1/G1/G2.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RobotMapMsg {
    /// Raw occupancy (walls, fixed furniture; for a robot's map, every cell
    /// not seen free), not inflated: the navigator inflates it by the robot's
    /// own radius.
    pub grid: GridMsg,
    pub dock: PoseMsg,
    pub wait_point: [f32; 2],
    /// Where the resident stands up at the bed (`MissionPlaces::stand_up`:
    /// the fall response's waiting places keep clear of it).
    pub stand_up: [f32; 2],
    /// The walking aid's heading at its parking place, rad: the care places'
    /// `aid_parked_yaw`, for both map formats.
    pub aid_parked_yaw: f32,
    /// The localisation surfaces of a robot's map. Empty for a floor plan,
    /// whose localiser runs on the grid.
    pub surfaces: Vec<[f32; 2]>,
}

/// The robot's own constants, which no map carries: its radius (N-26 will
/// derive it from vigil-hw) and the mission's stand-off and walking-aid
/// footprint (`MissionPlaces`); and where the room's ceiling camera sees it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RobotSetupMsg {
    pub robot_radius_m: f32,
    pub standoff_m: f32,
    pub aid_size: [f32; 2],
    /// Where the room's ceiling camera sees the robot whole, in the site
    /// frame: free where it does, from the room node's calibration at
    /// commissioning (vigil-robot `MissionManager::with_room_view`). Applied
    /// to the mission of every map version. None: every place counts as seen.
    pub room_view: Option<GridMsg>,
}

/// What the robot node did with a `CommissionedMsg`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CommissionState {
    /// The map is the robot's now.
    Applied { map_id: String, version: u32 },
    /// It waits until the robot is on its dock (a new version can have a new
    /// frame, and the localiser starts from the dock: design E12).
    Pending,
    /// The robot cannot use it. It holds on its dock, saying why, and never
    /// drives on an older map instead (design E6).
    Refused(String),
}

// ---- robot node -----------------------------------------------------------

/// An occupancy grid (the site map provisioned to the robot), bit-packed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GridMsg {
    pub origin: [f32; 2],
    pub res: f32,
    pub w: u32,
    pub h: u32,
    /// Row-major occupancy, one bit per cell (LSB first).
    pub occ: Vec<u8>,
}

impl From<&Grid> for GridMsg {
    fn from(g: &Grid) -> Self {
        let mut occ = vec![0u8; (g.w * g.h).div_ceil(8)];
        for y in 0..g.h {
            for x in 0..g.w {
                if g.occupied((x, y)) {
                    let i = y * g.w + x;
                    occ[i / 8] |= 1 << (i % 8);
                }
            }
        }
        GridMsg { origin: g.origin, res: g.res, w: g.w as u32, h: g.h as u32, occ }
    }
}

impl GridMsg {
    /// Rebuild the grid through vigil-nav's public constructor; fails if the
    /// dimensions do not come back identical.
    pub fn to_grid(&self) -> Result<Grid, String> {
        let (w, h) = (self.w as usize, self.h as usize);
        if self.occ.len() != (w * h).div_ceil(8) {
            return Err(format!("grid: {} bytes for {w}×{h} cells", self.occ.len()));
        }
        // Cell centres sit half a cell inside [min, max]; ask for exactly w × h cells.
        let max = [
            self.origin[0] + (w as f32 - 0.5) * self.res,
            self.origin[1] + (h as f32 - 0.5) * self.res,
        ];
        let mut g = Grid::new(self.origin, max, self.res);
        if (g.w, g.h, g.origin) != (w, h, self.origin) {
            return Err(format!("grid: rebuilt as {}×{} at {:?}, sent {w}×{h} at {:?}", g.w, g.h, g.origin, self.origin));
        }
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                g.set((x, y), self.occ[i / 8] & (1 << (i % 8)) != 0);
            }
        }
        Ok(g)
    }
}

/// What the host tells the robot's mission each control tick: what the room
/// node perceived, what the care rules confirmed, and what the staff app has
/// said. Never a pose (ledger N-33): the mission drives on the robot node's
/// own estimate, from the commissioned dock (`seen_from`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewMsg {
    pub t: f32,
    pub resident_pos: [f32; 2],
    pub resident_state: Option<PersonState>,
    pub walker_pos: [f32; 2],
    /// The bound the room node stated with `walker_pos`, m.
    pub walker_bound_m: f32,
    pub staff_present: bool,
    /// The resident's head on the floor plan, from the same perception as
    /// `resident_pos`, when the room node saw them lying on the floor
    /// (`PerceptionOut::resident_head_m`): from `resident_pos` towards it
    /// runs their body axis, which the fall response's standoff is planned
    /// by. None: not seen lying on the floor with a sure head. Appended and
    /// always sent (postcard); a message without it (older JSON) reads None,
    /// and the mission then plans as it did before the field.
    #[serde(default)]
    pub resident_head_pos: Option<[f32; 2]>,
}

impl ViewMsg {
    /// vigil_robot::WorldView, with the robot where its own localisation
    /// puts it (`robot`, the robot node's estimate).
    pub fn seen_from(self, robot: Pose2) -> WorldView {
        WorldView {
            t: self.t,
            robot,
            resident_pos: self.resident_pos,
            resident_state: self.resident_state,
            walker_pos: self.walker_pos,
            walker_bound_m: self.walker_bound_m,
            staff_present: self.staff_present,
            resident_head_pos: self.resident_head_pos,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RobotReq {
    /// The robot's own constants and its room view, at boot, before `Commissioned`.
    Setup(RobotSetupMsg),
    /// The confirmed map, at start and on every new version
    /// (`CommissionedMsg::from_reply`). The robot applies it only on its dock.
    Commissioned(CommissionedMsg),
    Alert(AlertMsg),
    /// The LiDAR driver's latest scan: metres per ray (None = no return), ray step.
    Scan { ranges_m: Vec<Option<f32>>, step_deg: f32 },
    Tick(ViewMsg),
    /// (Re)start the head radar's breathing pipeline.
    RadarConfigure(RadarConfig),
    /// One frame of the head radar.
    Radar(RadarFrame),
    /// One frame of the depth camera.
    Depth(DepthMsg),
    /// The resident's video consent from their care plan (the cloud's consent
    /// record): may the head camera open in an emergency?
    VideoConsent { emergency_video: bool },
    /// The resident started (`start`) or ended a video call at the robot's screen.
    Call { start: bool, with: String },
    /// The wheel encoders' travel since the previous message. The robot node
    /// localises on it and on the scans (vigil-mapping::localize), from the
    /// commissioned dock; the mission drives on that estimate.
    Odometry(OdometryMsg),
    /// The safety controller's latest status frame (on hardware from its
    /// UART link, in the simulator from the simulated controller).
    Safety(SafetyStatusMsg),
}

/// The robot's safety controller's status frame, vigil-safety `link::Status`,
/// field for field (that type is the controller's, `no_std`, without serde).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SafetyStatusMsg {
    pub seq: u8,
    pub state: u8,
    pub reason: u8,
    pub faults: u16,
    pub torque: bool,
    pub motor_power: bool,
    pub estop_pressed: bool,
    pub brake_released: bool,
    pub v_m_s: f32,
    pub omega_rad_s: f32,
    pub bumper: u8,
    pub cliff: u8,
    pub crc_errors: u16,
}

impl From<vigil_safety::Status> for SafetyStatusMsg {
    fn from(s: vigil_safety::Status) -> Self {
        SafetyStatusMsg {
            seq: s.seq,
            state: s.state,
            reason: s.reason,
            faults: s.faults,
            torque: s.torque,
            motor_power: s.motor_power,
            estop_pressed: s.estop_pressed,
            brake_released: s.brake_released,
            v_m_s: s.v_m_s,
            omega_rad_s: s.omega_rad_s,
            bumper: s.bumper,
            cliff: s.cliff,
            crc_errors: s.crc_errors,
        }
    }
}

/// What the mission acts on, read with the controller's own state and
/// reason codes (vigil-safety): whether it is stopping or holds the robot
/// with torque off, and why.
impl From<SafetyStatusMsg> for vigil_robot::SafetyStatus {
    fn from(s: SafetyStatusMsg) -> Self {
        let stopped = SAFETY_STOPPED_STATES
            .contains(&s.state)
            .then(|| vigil_safety::driver::reason_of(s.reason).map_or("an unknown stop reason", vigil_safety::StopReason::name));
        vigil_robot::SafetyStatus { stopped }
    }
}

/// The controller's state codes for Stopping and TorqueOff, whatever the
/// reason (vigil-safety `SafetyState::code`; a test below holds them to it).
pub const SAFETY_STOPPED_STATES: [u8; 2] = [2, 3];

#[cfg(test)]
mod safety_tests {
    #[test]
    fn the_stopped_states_are_the_controllers() {
        use vigil_safety::{SafetyState, StopReason};
        for r in [StopReason::EStop, StopReason::Bumper, StopReason::Cliff, StopReason::Heartbeat] {
            assert_eq!(super::SAFETY_STOPPED_STATES, [SafetyState::Stopping(r).code(), SafetyState::TorqueOff(r).code()]);
        }
        assert!(!super::SAFETY_STOPPED_STATES.contains(&SafetyState::Ready.code()) && !super::SAFETY_STOPPED_STATES.contains(&SafetyState::Boot.code()));
    }
}

/// Wheel travel since the previous message, metres (forward positive).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OdometryMsg {
    pub t: f32,
    pub left_m: f32,
    pub right_m: f32,
}

/// The robot's own pose estimate and how its localisation is doing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PoseEstimateMsg {
    pub pose: PoseMsg,
    /// Match quality of the last scan, 0–1 (0: it fell back to odometry).
    pub quality: f32,
    pub scans_matched: u32,
    pub scans_odometry_only: u32,
    pub relocalisations: u32,
}

/// vigil_robot::MissionOutput on the wire.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TickRep {
    pub v_m_s: f32,
    pub omega_rad_s: f32,
    pub mode: RobotMode,
    pub neck_m: f32,
    pub head_pitch_rad: f32,
    pub light: LightMode,
    pub shutter_open: bool,
    pub path: Vec<[f32; 2]>,
    pub events: Vec<(EventKind, Severity, String)>,
    pub radar_target: Option<[f32; 2]>,
    /// The depth camera's verdict on the reported fall, once per response.
    pub depth_check: Option<DepthCheckMsg>,
    /// The errand leg started this tick, with its planned path, m.
    pub leg_started: Option<LegStartMsg>,
}

/// vigil_robot::mission::LegStart on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LegStartMsg {
    pub leg: ErrandLegMsg,
    pub planned_m: f32,
}

/// vigil_robot::mission::ErrandLeg on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrandLegMsg {
    /// A fall response, to the resident.
    Fall,
}

impl From<LegStart> for LegStartMsg {
    fn from(l: LegStart) -> Self {
        let leg = match l.leg {
            ErrandLeg::Fall => ErrandLegMsg::Fall,
        };
        LegStartMsg { leg, planned_m: l.planned_m }
    }
}

impl From<LegStartMsg> for LegStart {
    fn from(m: LegStartMsg) -> Self {
        let leg = match m.leg {
            ErrandLegMsg::Fall => ErrandLeg::Fall,
        };
        LegStart { leg, planned_m: m.planned_m }
    }
}

impl From<MissionOutput> for TickRep {
    fn from(o: MissionOutput) -> Self {
        TickRep {
            v_m_s: o.cmd.v,
            omega_rad_s: o.cmd.omega,
            mode: o.mode,
            neck_m: o.body.neck_m,
            head_pitch_rad: o.body.head_pitch_rad,
            light: o.body.light,
            shutter_open: o.body.shutter_open,
            path: o.path,
            events: o.events,
            radar_target: o.radar_target,
            depth_check: o.depth_check.map(Into::into),
            leg_started: o.leg_started.map(Into::into),
        }
    }
}

impl From<TickRep> for MissionOutput {
    fn from(r: TickRep) -> Self {
        MissionOutput {
            cmd: VelocityCommand { v: r.v_m_s, omega: r.omega_rad_s },
            mode: r.mode,
            body: BodyTargets {
                neck_m: r.neck_m,
                head_pitch_rad: r.head_pitch_rad,
                light: r.light,
                shutter_open: r.shutter_open,
            },
            path: r.path,
            events: r.events,
            radar_target: r.radar_target,
            depth_check: r.depth_check.map(Into::into),
            leg_started: r.leg_started.map(Into::into),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RobotRep {
    Configured,
    Ack,
    Tick(TickRep),
    Radar(RadarDspOut),
    /// Reply to `Odometry`: the pose estimate after it.
    Pose(PoseEstimateMsg),
    /// Reply to `Commissioned`.
    Commissioned(CommissionState),
    /// A request arrived before Configure, or the map was invalid.
    Error(String),
}

// ---- envelopes ------------------------------------------------------------

/// A node's reply with its own processing time (measured inside the node).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timed<T> {
    pub body: T,
    pub node_ns: u64,
}

/// Host to gateway, over TCP.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum HostReq {
    Ceiling(CeilingReq),
    Care(CareReq),
    Robot(RobotReq),
    /// Measure: the gateway does `count` empty MsgSend round trips to each node.
    IpcBench { payload: u32, count: u32 },
    Ping,
    /// Several requests in one TCP message, handled in order; each is still its
    /// own MsgSend to its node (no nesting).
    Batch(Vec<HostReq>),
    /// Exactly once across reconnects: the gateway runs `req` once per host,
    /// `session` (one per client process) and `seq` (1, 2, … within the
    /// session), and answers a resend of the same `seq` with the reply it
    /// kept, so a request whose reply was lost with the link is not run twice.
    Once { session: u64, seq: u64, req: Box<HostReq> },
    /// HIL only: a sensor frame from the simulator into the room-node
    /// runtime's feed (sources.rs), as camd would push one on a device.
    Feed(crate::sources::SensorFrame),
}

impl HostReq {
    /// The node and message, for logs and errors: "ceiling Camera", "care Observe".
    pub fn label(&self) -> String {
        // The variant name is the Debug text up to the first non-identifier
        // character; used on error paths only.
        fn variant(v: &impl std::fmt::Debug) -> String {
            format!("{v:?}").chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect()
        }
        match self {
            HostReq::Ceiling(r) => format!("ceiling {}", variant(r)),
            HostReq::Care(r) => format!("care {}", variant(r)),
            HostReq::Robot(r) => format!("robot {}", variant(r)),
            HostReq::IpcBench { .. } => "gateway IpcBench".into(),
            HostReq::Ping => "gateway Ping".into(),
            HostReq::Batch(reqs) => match reqs.first() {
                Some(first) => format!("batch of {} from {}", reqs.len(), first.label()),
                None => "empty batch".into(),
            },
            HostReq::Once { seq, req, .. } => format!("{} (seq {seq})", req.label()),
            HostReq::Feed(f) => format!("room feed {}", variant(f)),
        }
    }
}

/// Gateway to host: the node's reply, its processing time, and the native
/// message-passing round trip the gateway measured around MsgSend.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum HostRep {
    Ceiling { rep: CeilingRep, node_ns: u64, ipc_ns: u64 },
    Care { rep: CareRep, node_ns: u64, ipc_ns: u64 },
    Robot { rep: RobotRep, node_ns: u64, ipc_ns: u64 },
    /// Per node: its service name and the measured round trips.
    IpcBench { results: Vec<(String, Vec<u64>)> },
    Pong { os: String },
    /// One reply per batched request, in order.
    Batch(Vec<HostRep>),
    /// The reply to `HostReq::Once` number `seq`, run once or kept from its first run.
    Once { seq: u64, rep: Box<HostRep> },
    /// The frame is queued in the room-node runtime's feed.
    Fed,
    Error(String),
}

/// Commissioned values for the crate's unit tests.
#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    /// Night 22:30-06:45, aid reach 1.2 m, bathroom after 15 min, wander
    /// risk, the bed-exit flag, the door alert after 20 s.
    pub fn thresholds() -> AlarmThresholdsValue {
        AlarmThresholdsValue {
            night_start: "22:30".into(),
            night_end: "06:45".into(),
            debounce_s: None,
            aid_reach_m: Some(1.2),
            long_bathroom_min: 15.0,
            wander_risk: true,
            bed_exit_call_at_night: true,
            apartment_door_alert: true,
            exit_dwell_s: Some(20.0),
            care_plan_ref: "care plan (test)".into(),
        }
    }

    /// Long bathroom stays and an aid out of reach call staff, every carer notified, escalating after 90 s.
    pub fn dispatch() -> DispatchPolicyValue {
        DispatchPolicyValue { call_staff_for: vec![EventKind::LongBathroomStay, EventKind::AidOutOfReach], assignment: Assignment::NotifyAll, escalate_after_s: 90.0 }
    }

    /// A walking-aid user's plan without the door alert or the bed-exit flag,
    /// bathroom after 5 min, calls escalating after `escalate_after_s`.
    pub fn care_plan(escalate_after_s: f32) -> CarePlanMsg {
        let t = AlarmThresholdsValue { long_bathroom_min: 5.0, apartment_door_alert: false, bed_exit_call_at_night: false, ..thresholds() };
        CarePlanMsg::commissioned(&t, &DispatchPolicyValue { escalate_after_s, ..dispatch() }, true, Vec::new()).expect("the test plan runs")
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::{dispatch, thresholds};
    use super::*;

    /// Two doors out: the site map's exit zones, one per door (EXITS).
    fn zones() -> Vec<Vec<[f32; 2]>> {
        vec![vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]], vec![[4.0, 2.0], [4.5, 2.0], [4.5, 3.0], [4.0, 3.0]]]
    }

    /// The fields the body axis added read as None from a message written
    /// before them (JSON), and travel on the bus (postcard) as sent; the
    /// mission gets the head (tests/bus_round_trip.rs samples every message
    /// with each Option Some and None).
    #[test]
    fn a_message_from_before_the_body_axis_reads_without_one() {
        let v = ViewMsg { t: 1.0, resident_pos: [4.0, 2.0], resident_state: None, walker_pos: [5.3, 3.4], walker_bound_m: 0.334, staff_present: false, resident_head_pos: Some([4.7, 2.0]) };
        let mut json = serde_json::to_value(v).unwrap();
        json.as_object_mut().unwrap().remove("resident_head_pos").expect("the field is sent");
        assert_eq!(serde_json::from_value::<ViewMsg>(json).unwrap(), ViewMsg { resident_head_pos: None, ..v });
        let bytes = postcard::to_stdvec(&RobotReq::Tick(v)).unwrap();
        assert_eq!(postcard::from_bytes::<RobotReq>(&bytes).unwrap(), RobotReq::Tick(v));
        assert_eq!(v.seen_from(Pose2 { x: 0.6, y: 2.0, yaw: 0.0 }).resident_head_pos, Some([4.7, 2.0]));
        let out = PerceptionOut {
            frame: vigil_contract::PerceptionFrame { t: 1.0, people: vec![], walker: None, robot: None, resident_state: PersonState::LyingOnFloor, resident_confidence: 0.9, truth_state: None },
            aid_distance_m: None,
            aid_distance_bound_m: None,
            latency_ms: 30.0,
            resident_head_m: Some([4.7, 2.0]),
        };
        let mut json = serde_json::to_value(&out).unwrap();
        json.as_object_mut().unwrap().remove("resident_head_m").expect("the field is sent");
        assert_eq!(serde_json::from_value::<PerceptionOut>(json).unwrap(), PerceptionOut { resident_head_m: None, ..out });
    }

    #[test]
    fn the_commissioned_values_are_what_the_care_rules_and_the_episodes_run_with() {
        let plan = CarePlanMsg::commissioned(&thresholds(), &dispatch(), false, zones()).unwrap();
        let c = plan.config();
        assert_eq!((c.night_start_s, c.night_end_s), (22.5 * 3600.0, 6.75 * 3600.0));
        assert!(c.is_night(23.0 * 3600.0) && c.is_night(6.0 * 3600.0) && !c.is_night(22.0 * 3600.0) && !c.is_night(7.0 * 3600.0));
        assert_eq!(c.debounce_s, vigil_care::DEFAULT_DEBOUNCE_S, "left out: the product default");
        assert_eq!((c.aid_reach_m, c.long_bathroom_s, c.uses_walking_aid), (1.2, 900.0, false));
        let door = c.door.expect("the door alert is on, with the map's exit zones");
        assert_eq!((door.zones, door.dwell_s, door.wander_risk), (zones(), 20.0, true));
        let e = plan.episodes();
        assert!(e.bed_exit_call_at_night);
        assert_eq!(e.dispatch.call_staff_for, vec![EventKind::LongBathroomStay, EventKind::AidOutOfReach]);
        assert_eq!((e.dispatch.assignment, e.dispatch.escalate_after_s), (vigil_care::Assignment::NotifyAll, 90.0));
        assert_eq!(e.auto_resolve_s, vigil_care::AUTO_RESOLVE_S);
    }

    #[test]
    fn the_door_rule_follows_the_door_alert_and_a_plan_that_cannot_run_is_refused() {
        let off = AlarmThresholdsValue { apartment_door_alert: false, ..thresholds() };
        let plan = CarePlanMsg::commissioned(&off, &dispatch(), true, zones()).unwrap();
        assert!(plan.exit_zones.is_empty() && plan.config().door.is_none(), "no door alert: no door rule");
        assert!(CarePlanMsg::commissioned(&thresholds(), &dispatch(), true, Vec::new()).unwrap_err().contains("exit zones"));
        for bad in ["24:00", "7:00", "07-00", "ab:cd"] {
            let t = AlarmThresholdsValue { night_end: bad.into(), ..thresholds() };
            assert!(CarePlanMsg::commissioned(&t, &dispatch(), true, zones()).is_err(), "{bad}");
        }
        let t = AlarmThresholdsValue { long_bathroom_min: 0.0, ..thresholds() };
        assert!(CarePlanMsg::commissioned(&t, &dispatch(), true, zones()).unwrap_err().contains("long_bathroom_s"));
        let d = DispatchPolicyValue { escalate_after_s: -1.0, ..dispatch() };
        assert!(CarePlanMsg::commissioned(&thresholds(), &d, true, zones()).unwrap_err().contains("escalate_after_s"));
    }

    /// The boot plan is the one defaults table (vigil_care::defaults), mapped
    /// as a commissioned plan is: the same settings the care rules and the
    /// episodes take from the table, no door rule (no exit zones, N-32).
    #[test]
    fn the_product_default_plan_is_the_defaults_table_through_the_commissioned_mapping() {
        let plan = CarePlanMsg::product_defaults();
        assert_eq!(plan.config(), vigil_care::CareConfig::product_defaults());
        assert_eq!(plan.episodes(), vigil_care::EpisodeConfig::product_defaults());
        assert!(plan.problem().is_none() && plan.exit_zones.is_empty() && plan.config().door.is_none());
        assert_eq!((plan.night_start_s, plan.night_end_s, plan.long_bathroom_s), (21.0 * 3600.0, 7.0 * 3600.0, 600.0));
        assert!(plan.bed_exit_call_at_night && plan.wander_risk && plan.uses_walking_aid);
        assert_eq!(plan.dispatch.assignment, Assignment::NotifyAll);
        assert!(!plan.dispatch.call_staff_for.contains(&EventKind::AidOutOfReach) && !plan.dispatch.call_staff_for.contains(&EventKind::BedExit), "a bed exit calls at night by the flag");
    }
}
