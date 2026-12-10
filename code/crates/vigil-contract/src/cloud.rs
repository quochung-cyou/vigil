//! Vigil Cloud: the multi-tenant service's HTTP API (crate vigil-cloud) and
//! the device protocol between a site's gateway and the cloud.
//!
//! The website reads these shapes from the live service or, for the Demo
//! tenant on the static site, from the snapshot `vigil_cloud export` writes
//! with the service's own handlers (web/public/tenants). Either way the
//! client sees the same JSON.
//!
//! Conventions: ids are UUID strings (events: decimal strings); `at` fields
//! are RFC 3339 UTC; `deviceT` is the producing device's own clock, seconds.
//!
//! What leaves a site (privacy by design, PLAN.md §1a "medical route"): care
//! events, breathing estimates, robot modes and device health. Never images,
//! video or audio. Residents are pseudonymous: the devices do not know who
//! lives in the apartment; the cloud attaches the admitted resident.

use crate::episodes::{CommandOutcome, EpisodeKey, PostFallChecks, StaffActionKind};
use crate::insights::FallRisk;
use crate::sitemap::RegisteredSensor;
use crate::{MonoS, P2, P3};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vigil_core::care::{EventKind, Severity};
use vigil_core::robot::{LightMode, RobotMode};
use vigil_core::state::PersonState;

/// Version of the cloud API and device protocol. Bump on any breaking change.
pub const CLOUD_API_VERSION: u32 = 1;

// ---- access ---------------------------------------------------------------

/// What a member of a tenant may do.
/// - `Admin`: everything in the tenant (sites, devices, maps, members, invites).
/// - `Nurse`: the clinical work (admitting residents, confirming maps, the
///   commissioning items a nurse signs off, care-plan suggestions) and calls.
/// - `Carer` [D]: reads the organisation and answers calls (acknowledge,
///   arrive, resolve with the post-fall checks the room node requires); no
///   clinical rights.
/// - `Family`: one resident's daily summary only (no events of others, no staff names).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum MemberRole {
    Admin,
    Nurse,
    Carer,
    Family,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AccountView {
    pub id: String,
    pub email: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MembershipView {
    pub tenant_id: String,
    pub tenant_slug: String,
    pub tenant_name: String,
    pub role: MemberRole,
    /// For `Family`: the one resident they may see.
    pub resident_id: Option<String>,
}

/// The signed-in account (none when anonymous) and its tenants.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MeView {
    pub account: Option<AccountView>,
    pub memberships: Vec<MembershipView>,
}

/// Reply to sign-up and sign-in. The token is shown once; send it as
/// `Authorization: Bearer <token>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionView {
    pub token: String,
    pub expires_at: String,
    pub me: MeView,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RegisterRequest {
    pub email: String,
    /// At least 12 characters (NIST SP 800-63B §3.1.1.2 sets 8 as the floor; [D] 12).
    pub password: String,
    /// The name colleagues see ("Mai"), e.g. on an acknowledged call.
    pub display_name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CreateTenantRequest {
    pub name: String,
    pub slug: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MemberView {
    pub account_id: String,
    pub email: String,
    pub display_name: String,
    pub role: MemberRole,
    pub resident_id: Option<String>,
}

/// Add a member by e-mail (the account must exist).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AddMemberRequest {
    pub email: String,
    pub role: MemberRole,
    pub resident_id: Option<String>,
}

/// `POST .../invites`: invite someone by e-mail who may not have an account yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CreateInviteRequest {
    pub email: String,
    pub role: MemberRole,
    /// A family member's resident (Family only).
    #[serde(default)]
    pub resident_id: Option<String>,
}

/// An invitation (`GET .../invites` for admins). The token is in the view
/// only when it is created: the cloud keeps its SHA-256, and the staff app
/// builds the link `<site origin>/#/invite?token=<token>` from it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InviteView {
    pub id: String,
    pub email: String,
    pub role: MemberRole,
    pub resident_id: Option<String>,
    pub created_at: String,
    /// [D] 7 days after it was created.
    pub expires_at: String,
    pub accepted_at: Option<String>,
    pub revoked_at: Option<String>,
    /// Shown once, in the reply that created it.
    pub token: Option<String>,
}

/// `GET /api/v1/invites/{token}` (no sign-in): what the invitation is for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InviteInfo {
    pub tenant_name: String,
    pub tenant_slug: String,
    pub email: String,
    pub role: MemberRole,
    pub expires_at: String,
}

/// `POST /api/v1/invites/{token}/accept`: signed in as the invited e-mail
/// (an empty body), or creating that account (`displayName`, `password`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AcceptInviteRequest {
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
}

// ---- organisation ---------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Counts {
    pub sites: u32,
    pub apartments: u32,
    pub apartments_live: u32,
    pub residents: u32,
    pub devices: u32,
    pub devices_online: u32,
    pub open_alarms: u32,
}

/// A customer organisation (a care-home operator), or the Demo tenant
/// whose devices are the simulator's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TenantView {
    pub id: String,
    pub slug: String,
    pub name: String,
    /// Readable without signing in; its devices are simulated.
    pub demo: bool,
    /// The caller's role (none: anonymous reader of a demo tenant).
    pub role: Option<MemberRole>,
    pub counts: Counts,
    pub sites: Vec<SiteView>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CreateSiteRequest {
    pub name: String,
    /// IANA time zone of the care home ("Europe/Copenhagen").
    pub timezone: String,
    /// Postal address, one line (at most 200 characters).
    #[serde(default)]
    pub address: Option<String>,
}

/// `PATCH .../sites/{site}`: correct the name, address or time zone (the
/// fields given change; an empty address clears it).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UpdateSiteRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub timezone: Option<String>,
}

/// One care home.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SiteView {
    pub id: String,
    pub name: String,
    pub timezone: String,
    pub address: Option<String>,
    pub counts: Counts,
    pub units: Vec<UnitView>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CreateUnitRequest {
    pub name: String,
}

/// A wing or floor of a care home.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UnitView {
    pub id: String,
    pub name: String,
    pub apartments: Vec<ApartmentView>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CreateApartmentsRequest {
    /// One apartment per label ("Room 1", "Room 2", ...).
    pub labels: Vec<String>,
    /// Empty, or one per label: the site model's id for each apartment
    /// (`ApartmentView::site_model_id`).
    #[serde(default)]
    pub site_model_ids: Vec<String>,
}

/// Where an apartment is in onboarding. Every step is a fact in the
/// database, not a flag: `Mapping` once a robot is claimed into it,
/// `Review` once a map awaits review, `Commissioning` once staff confirmed a
/// map and a resident is admitted with a room node in place, `Live` once
/// every required commissioning item is also signed off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum ApartmentStatus {
    Setup,
    Mapping,
    Review,
    Commissioning,
    Live,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ApartmentView {
    pub id: String,
    pub site_id: String,
    pub unit_id: String,
    pub label: String,
    /// The site model's id for this apartment, unique in its site (for the
    /// Demo tenant the simulated apartment, e.g. `apt-3`): the one link to
    /// its 3D Twin and to its rooms in the building.
    pub site_model_id: Option<String>,
    pub status: ApartmentStatus,
    pub resident: Option<ResidentView>,
    pub devices: Vec<DeviceView>,
    /// The confirmed map in use (latest version), if any.
    pub map: Option<MapVersionView>,
    /// The latest map awaiting review, if newer than the confirmed one.
    pub draft_map: Option<MapVersionView>,
    /// The resident's latest state as the room node reported it.
    pub last_state: Option<StateView>,
    /// The apartment robot's latest reported status.
    pub robot: Option<RobotStatusView>,
    pub open_alarm: Option<AlarmView>,
    /// Required commissioning items not yet signed off (empty when live).
    pub blockers: Vec<DataCategory>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RobotStatusView {
    pub serial: String,
    pub mode: RobotMode,
    pub light: LightMode,
    /// Deprecated and unused since walker delivery was descoped
    /// (2026-11-15): the robot tows nothing. Kept, never dropped (ledger
    /// N-41), as the stored robot status's column is.
    pub towing: bool,
    pub shutter_open: Option<bool>,
    pub battery_pct: Option<f32>,
    pub device_t: MonoS,
    pub at: String,
}


#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AdmitResidentRequest {
    /// What staff call the resident on screen (initials or a room name; no
    /// full names are needed by the product).
    pub label: String,
    pub uses_walking_aid: bool,
    pub fall_risk: FallRisk,
}

/// A resident, pseudonymous: `pseudonym` is generated by the cloud and is
/// the only identifier other systems see.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ResidentView {
    pub id: String,
    pub pseudonym: String,
    pub label: String,
    pub apartment_id: String,
    pub uses_walking_aid: bool,
    pub fall_risk: FallRisk,
    pub admitted_at: String,
}

// ---- devices --------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum DeviceKind {
    /// Ceiling node: IR camera, 60 GHz radar, the care rules.
    RoomNode,
    Robot,
    /// The site's only internet-facing device; the others reach the cloud through it.
    Gateway,
    Pendant,
    /// The ceiling radar unit above the bed, on a cable to its room node
    /// (vigil-hw devices); part of the room node, never registered on its own.
    CeilingRadar,
    /// The E-Call receiver inside the room node; part of the room node, never
    /// registered on its own.
    EcallReceiver,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum ClaimState {
    /// Bound to a tenant, never connected.
    Claimed,
    /// Has connected with its credential.
    Active,
    Retired,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClaimDeviceRequest {
    /// Printed on the device label.
    pub serial: String,
    /// One-time code printed under the label's QR code.
    pub claim_code: String,
    pub site_id: String,
    /// Room nodes, robots and pendants belong to an apartment; gateways to the site.
    pub apartment_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DeviceView {
    pub id: String,
    pub serial: String,
    pub kind: DeviceKind,
    pub model: String,
    /// As the device last reported it.
    pub firmware: Option<String>,
    pub state: ClaimState,
    pub site_id: String,
    pub apartment_id: Option<String>,
    pub claimed_at: String,
    pub last_seen_at: Option<String>,
    /// Seen within the last three heartbeat periods.
    pub online: bool,
}

// ---- maps -----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum MapStatus {
    /// Uploaded by the robot, awaiting staff review.
    Draft,
    /// Confirmed by staff; the devices use it.
    Confirmed,
    /// Replaced by a newer confirmed version.
    Superseded,
}

/// How a map version came to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum MapSource {
    /// The apartment's robot mapped it (onboarding mapping run).
    RobotMapping,
    /// An admin imported the apartment's floor plan.
    FloorPlanImport,
}

/// Map document formats the cloud reads (it takes the proposed zones from
/// the document itself):
/// - `vigil-sitemap/1` ([`crate::SITE_MAP_FORMAT`]): a robot's mapping result;
/// - `vigil-layout/1` ([`FLOOR_PLAN_FORMAT`]): a floor plan as the contract's `Layout`.
pub const FLOOR_PLAN_FORMAT: &str = "vigil-layout/1";

/// `POST .../apartments/{id}/maps`: an admin imports a map document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FloorPlanImport {
    /// `vigil-layout/1` or `vigil-sitemap/1`.
    pub format: String,
    /// The document (JSON text).
    pub document: String,
}

/// A zone the map proposes (bed exit, chair, door, bathroom door ...).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ZoneView {
    pub id: String,
    /// The map's own zone kind name.
    pub kind: String,
    pub label: String,
    /// Floor polygon in the map frame, metres.
    pub polygon: Vec<P2>,
    pub confirmed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MapVersionView {
    pub id: String,
    pub apartment_id: String,
    pub version: u32,
    pub status: MapStatus,
    pub source: MapSource,
    /// The map document's format name.
    pub format: String,
    pub sha256: String,
    pub bytes: u32,
    /// Who uploaded it: the robot's serial (mapping), or the name of the
    /// member who imported it ("former member" once their account is erased).
    pub uploaded_by: String,
    pub created_at: String,
    pub confirmed_at: Option<String>,
    pub zones: Vec<ZoneView>,
    /// The apartment's sensors in this map's frame: the ones the robot
    /// registered (in the document), then each surveyed room node camera the
    /// robot has not registered (`SensorPlacementValue`, nominal axis). Empty
    /// while a robot's map is not placed on the site plan. The document stays
    /// as uploaded (its sha256 names it). Absent from change-feed records made
    /// before sensors were placed.
    #[serde(default)]
    pub sensors: Vec<RegisteredSensor>,
}

/// `POST .../maps/{map}/confirm`: staff's decision on every zone of a draft
/// map. Each zone is accepted or rejected, none is accepted by default: the
/// two lists together are exactly the map's zones (the ones it proposed and
/// any staff added), no zone in both and none left out, or the cloud refuses
/// the request (400). A request without `rejectedZoneIds` (the shape before
/// every zone needed a decision) is refused too.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ConfirmMapRequest {
    /// The zones staff accept: they become the map version's confirmed zones.
    pub zone_ids: Vec<String>,
    /// The zones staff reject: deleted from the map version (its document,
    /// kept as uploaded, still holds every zone it proposed).
    pub rejected_zone_ids: Vec<String>,
}

/// `POST .../maps/{map}/zones`: staff add a zone the draft map does not
/// propose, such as an exit door the robot's scan missed, or the exit zone
/// of a ground-floor bedroom window with no secure measure. It needs a
/// decision at confirmation like every other zone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AddZoneRequest {
    pub kind: crate::ZoneKind,
    /// What staff call it ("Patio door"), 1-80 characters.
    pub label: String,
    /// Floor polygon in the map frame, metres: at least 3 finite points
    /// enclosing an area.
    pub polygon: Vec<P2>,
}

/// `PATCH .../maps/{map}/zones/{zone}`: staff correct a zone's floor polygon
/// on a draft map (same rule as `AddZoneRequest::polygon`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EditZoneRequest {
    pub polygon: Vec<P2>,
}

/// Where a zone of a map version came from. Kept in the audit log
/// (`zone.add`, `zone.edit`, with the zone's id), never in its label or kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum ZoneOrigin {
    /// As the map's document proposed it.
    Proposed,
    /// Added by staff (`AddZoneRequest`).
    Added,
    /// Proposed, then its polygon corrected by staff (`EditZoneRequest`).
    Edited,
}

// ---- care data ------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StateView {
    pub state: PersonState,
    pub device_t: MonoS,
    pub at: String,
}

/// A care event a device reported (staff actions are commands to the room
/// node, recorded on its alarm episode: `AlarmView`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EventView {
    pub id: String,
    pub site_id: String,
    pub apartment_id: String,
    pub resident_id: Option<String>,
    /// The device's serial.
    pub source: String,
    pub kind: EventKind,
    pub severity: Severity,
    pub message: String,
    pub state: Option<PersonState>,
    /// The device clock.
    pub device_t: Option<MonoS>,
    pub at: String,
}

/// Where an alarm episode stands: the furthest of resolved, staff with the
/// resident, acknowledged, the robot there, the robot on its way (robot
/// responses count from the current headline: a fall after the robot came
/// for a bed exit is raised afresh), raised.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum AlarmStage {
    Raised,
    RobotOnWay,
    RobotPresent,
    Acknowledged,
    StaffPresent,
    Resolved,
}

/// An alarm episode as its room node recorded it (`AlarmEpisode`, from
/// vigil_care::episode on the node, the one lifecycle), with the node's
/// times as wall-clock instants and staff named, plus the staff commands
/// the cloud signed for the node and their answers. The cloud runs no
/// alarm rules: every field is read off the node's latest record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AlarmView {
    /// The cloud's id for the episode (the staff API's `{alarm}`).
    pub id: String,
    pub site_id: String,
    pub apartment_id: String,
    pub resident_id: Option<String>,
    /// The room node's serial.
    pub source: String,
    /// The episode's key on that node (what staff commands name).
    pub episode: EpisodeKey,
    /// The headline's severity (the highest raised).
    pub severity: Severity,
    pub stage: AlarmStage,
    /// What opened it.
    pub trigger_kind: EventKind,
    pub headline_kind: EventKind,
    pub raised_at: String,
    pub headline_at: String,
    pub robot_dispatched_at: Option<String>,
    pub robot_arrived_at: Option<String>,
    pub acknowledged_at: Option<String>,
    pub acknowledged_by: Option<String>,
    pub staff_arrived_at: Option<String>,
    pub arrived_by: Option<String>,
    /// When the node escalated it (no acknowledgement in time).
    pub escalated_at: Option<String>,
    pub resolved_at: Option<String>,
    pub resolved_by: Option<String>,
    pub resolution: Option<crate::EpisodeResolution>,
    /// For a fall: the post-fall checks it was resolved with.
    pub post_fall: Option<PostFallChecks>,
    /// The episode raised a fall, whatever its headline (ledger N-62): it
    /// resolves only with the post-fall checks (vigil-care `Episode::fell`).
    pub fell: bool,
    /// Staff commands the node refused, in order (the reason as the node gave it).
    pub refused: Vec<AlarmRefusal>,
    /// Every staff command for this episode, in seq order.
    pub commands: Vec<CommandView>,
    /// Stage, severity and headline after every report of the node that
    /// changed them, at the report's time (the last entry equals the fields
    /// above). A reader shows the alarm as it stood at any instant by taking
    /// the last entry at or before it, with no rules of its own.
    pub changes: Vec<AlarmChange>,
}

/// A staff command the room node refused (`RefusedAction`, named and timed).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AlarmRefusal {
    pub at: String,
    pub action: StaffActionKind,
    pub by: Option<String>,
    pub command_id: Option<String>,
    pub reason: String,
}

/// A staff command on its way to the room node or answered by it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CommandView {
    pub id: String,
    pub action: StaffActionKind,
    #[ts(type = "number")]
    pub seq: u64,
    /// Who acted.
    pub by: String,
    /// The note given with a resolution (kept in the cloud, never sent to the node).
    pub note: Option<String>,
    pub issued_at: String,
    pub expires_at: String,
    /// The node's answer; none while it is on its way.
    pub outcome: Option<CommandOutcome>,
    pub answered_at: Option<String>,
}

/// One step of an alarm episode's history (`AlarmView::changes`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AlarmChange {
    pub at: String,
    pub stage: AlarmStage,
    pub severity: Severity,
    pub headline_kind: EventKind,
}

/// `POST .../alarms/{id}/resolve`: how staff closed the call. The room
/// node resolves an episode that raised a fall only with complete post-fall
/// checks (`PostFallChecks::problems`); otherwise it refuses the command
/// with the reasons, and the episode stays open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ResolveAlarmRequest {
    pub note: String,
    /// For an episode that raised a fall: the checks the room node requires.
    #[serde(default)]
    pub post_fall: Option<PostFallChecks>,
    /// An idempotency id for the command (`StaffActionRequest::command_id`).
    #[serde(default)]
    pub command_id: Option<String>,
}

// ---- commissioning --------------------------------------------------------

/// Everything a real installation must supply (docs/audit/2026-11-12/LEDGER.md,
/// "Real-world data a deployment must supply"): one category per row, and
/// the floors' reflectance for the robot's cliff sensors (HARDWARE).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum DataCategory {
    BuildingLayout,
    Furniture,
    Zones,
    CarePlaces,
    CommonAreas,
    RobotMap,
    SensorPlacement,
    CameraCalibration,
    SensorRadiometry,
    IrIllumination,
    SurfaceProperties,
    RadarConfiguration,
    ResidentProfile,
    ResidentPhysiology,
    DailyRoutines,
    StaffRoster,
    StaffResponse,
    DispatchPolicy,
    StaffApp,
    AlarmThresholds,
    PerceptionThresholds,
    PerceptionModel,
    RiskObjective,
    DeviceIds,
    NetworkSecurity,
    ProcessScheduling,
    RobotLimits,
    RobotProgramme,
    ClockTimezone,
    Consent,
    /// NIR reflectance of each floor at 940 nm, where the robot's cliff
    /// sensors look (HARDWARE, hardware/robot/SAFETY_CHECKS.md).
    FloorReflectance,
    /// RETIRED (2026-11-15: the robot no longer brings walking aids, so no
    /// hitch is fitted). It was the hitch bar on the front legs of the
    /// resident's walking aid, a value `{fittedBy, robotSeated}`. The variant
    /// stays so items stored before the retirement still read
    /// (`CategorySpec::retired`): never required, never offered, never
    /// created or signed off.
    WalkerHitch,
    /// Every way out of the apartment, confirmed by the installer on site at
    /// every commissioning (`ExitsConfirmedValue`, docs/CLOUD.md "Exits
    /// confirmed", ledger N-22): each exit door with its exit zone, and each
    /// ground-floor bedroom window with its secure measure or, without one,
    /// the exit zone that watches it.
    ExitsConfirmed,
    /// No step-down in any room the robot drives, and every threshold on its
    /// routes removed, confirmed by the installer on site against the
    /// confirmed map (`StepDownsConfirmedValue`, docs/CLOUD.md, ledger N-31):
    /// the robot's cliff stop does not reliably detect its design drop, so
    /// the robot does not operate where a step-down exists.
    StepDownsConfirmed,
}

/// What one item covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum CategoryScope {
    Site,
    Apartment,
    Resident,
    Device,
    /// Fixed per product release (model, risk analysis), recorded per site as the release in use.
    Release,
}

/// How an item is obtained.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum CollectedBy {
    /// From the confirmed map (the robot's mapping run or an imported floor plan).
    Map,
    /// Reported by the device itself (configuration, self-test).
    DeviceReport,
    /// Measured on site by the installer (commissioning test).
    Measurement,
    /// Entered by staff in the dashboard.
    Configuration,
    /// From operation data once live (the cloud's own records).
    Operation,
    /// The product release in use.
    Release,
}

/// One category's definition (the catalogue is the same for every tenant).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CategorySpec {
    pub category: DataCategory,
    pub title: String,
    pub scope: CategoryScope,
    pub collected_by: CollectedBy,
    /// Must be signed off before an apartment goes live.
    pub required_for_live: bool,
    /// Who signs it off.
    pub sign_off: MemberRole,
    /// What the demo hard-codes instead (the audit row), for the record.
    pub demo_hard_codes: String,
    /// Retired: kept so items stored before still read (they stay in the
    /// item list, as the record of what was done), but never required for
    /// going live, never offered and never recorded or signed off again.
    /// Absent from Demo snapshots exported before any category was retired.
    #[serde(default)]
    pub retired: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum ItemStatus {
    Missing,
    Collected,
    SignedOff,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CommissioningItemView {
    pub id: String,
    pub category: DataCategory,
    /// The site, apartment, resident or device id the item is for.
    pub scope_id: String,
    pub status: ItemStatus,
    /// Where the value came from ("map v2", "device VRN-0001", "account:mai@...").
    pub source: String,
    pub value_sha256: String,
    /// The value as JSON text (the shape `SubmitItemRequest.value` takes), so
    /// a manager sees and edits what was entered.
    pub value: String,
    pub collected_at: String,
    pub signed_off_by: Option<String>,
    pub signed_off_at: Option<String>,
}

/// A site's commissioning: the catalogue, every item, and what still blocks going live.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CommissioningView {
    pub site_id: String,
    pub catalogue: Vec<CategorySpec>,
    pub items: Vec<CommissioningItemView>,
    /// Per apartment: the required categories not yet signed off.
    pub blockers: Vec<ApartmentBlockers>,
    /// Per apartment: its doors out and ground-floor bedroom windows, each
    /// confirmed or UNWATCHED. Absent from Demo snapshots exported before
    /// the exits were recorded.
    #[serde(default)]
    pub exits: Vec<ApartmentExits>,
    /// Per apartment: the rooms the robot drives, each confirmed free of
    /// step-downs or not. Absent from Demo snapshots exported before the
    /// step-downs were recorded.
    #[serde(default)]
    pub step_downs: Vec<ApartmentStepDowns>,
}

/// One apartment's rooms on its commissioning record for "No step-downs in
/// robot zones confirmed": every room of its confirmed map version's
/// document (the rooms the robot drives), confirmed or not. Nothing counts
/// until the current item for this version is signed off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ApartmentStepDowns {
    pub apartment_id: String,
    /// The confirmed map version the rooms come from; none before a map is confirmed.
    pub map_id: Option<String>,
    pub version: Option<u32>,
    /// The item for this map version: `Missing`, `Collected` or `SignedOff`.
    pub status: ItemStatus,
    pub rooms: Vec<StepDownRoomView>,
    /// The item says every threshold on the robot's routes is removed.
    pub thresholds_removed: bool,
}

/// A room of the confirmed map on the step-downs record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StepDownRoomView {
    /// The room's id in the map version's document (`SiteMap.rooms[].id`
    /// for a robot's map, `Layout.rooms[].id` for a floor plan).
    pub room_id: String,
    /// Its name in the document, else its kind, else its id.
    pub label: String,
    /// `Confirmed` once the signed-off item says it has no step-down.
    pub watch: ExitWatch,
}

/// `DataCategory::StepDownsConfirmed` for an apartment (the item's scope):
/// the installer's check, on site, against one confirmed map version, that no
/// room the robot drives has a step-down (stairs, a sunken floor, a shower
/// step) and that every threshold on its routes is removed (ledger N-31).
/// A room with a step-down cannot be ticked, so its apartment cannot go live
/// with the robot; there is no keep-out zone to fence a drop off yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StepDownsConfirmedValue {
    /// The apartment's confirmed map version the rooms belong to.
    pub map_id: String,
    pub version: u32,
    /// Exactly every room of that version's document, each ticked.
    pub rooms: Vec<RoomStepCheck>,
    /// Every threshold on the robot's routes is removed (no ramps; a speed
    /// cap is not the safeguard).
    pub thresholds_removed: bool,
    /// Who checked on site, as typed (1-80 characters).
    pub checked_by: String,
}

/// One room in `StepDownsConfirmedValue`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RoomStepCheck {
    pub room_id: String,
    /// No step-down anywhere in the room (checked on site).
    pub no_step_down: bool,
}

/// One apartment's ways out, as its commissioning record shows them: every
/// exit zone of its confirmed map (a door, or the zone watching a window),
/// every ground-floor bedroom window the installer listed, and whether each
/// is confirmed. Nothing counts as confirmed until the current "Exits
/// confirmed" item for this map version is signed off; until then every door
/// and window is `Unwatched`, never assumed safe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ApartmentExits {
    pub apartment_id: String,
    /// The confirmed map version the exit zones come from; none before a map
    /// is confirmed (there is nothing to confirm yet).
    pub map_id: Option<String>,
    pub version: Option<u32>,
    /// The "Exits confirmed" item for this map version: `Missing`,
    /// `Collected` (awaiting sign-off) or `SignedOff`.
    pub status: ItemStatus,
    /// Every `ApartmentExit` zone of the confirmed map, in map order.
    pub zones: Vec<ExitZoneView>,
    /// The windows the installer listed (empty until they have: `windowsKnown`).
    pub windows: Vec<ExitWindowView>,
    /// The installer has said which ground-floor bedroom windows there are
    /// (the list, or that there are none). Until then the windows are not
    /// known, so none is confirmed.
    pub windows_known: bool,
}

/// An exit zone of the confirmed map on the commissioning record: a door out,
/// or (`window`) the zone that watches a window with no secure measure.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExitZoneView {
    pub zone_id: String,
    pub label: String,
    pub polygon: Vec<P2>,
    pub origin: ZoneOrigin,
    /// The window it watches, by the installer's name for it; none: a door.
    pub window: Option<String>,
    pub watch: ExitWatch,
}

/// A ground-floor bedroom window on the commissioning record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExitWindowView {
    pub name: String,
    pub secure_measure: SecureMeasure,
    /// The exit zone watching it (a window with no secure measure).
    pub exit_zone_id: Option<String>,
    pub watch: ExitWatch,
}

/// Whether a door, window or room of the commissioning record is confirmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum ExitWatch {
    /// In the signed-off item ("Exits confirmed", or "No step-downs in robot
    /// zones confirmed" for a room) for the confirmed map.
    Confirmed,
    /// Not confirmed: shown as UNWATCHED (a room: NOT CHECKED), never as safe.
    Unwatched,
}

/// A ground-floor bedroom window's secure measure (Approved Document O
/// 3.6-3.7: lockable louvred shutters, grilles or railings), or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum SecureMeasure {
    LockableLouvredShutters,
    Grilles,
    Railings,
    /// No secure measure: the window gets an exit zone (a zone staff add to
    /// the draft map, `AddZoneRequest`) and the door rule watches it.
    NoSecureMeasure,
}

/// `DataCategory::ExitsConfirmed` for an apartment (the item's scope): the
/// installer's confirmation, on site, of every way out, against one
/// confirmed map version. The cloud checks it against that version's zone
/// rows and stores the doors as the rows hold them; a newer map version
/// confirmed reopens the item.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExitsConfirmedValue {
    /// The apartment's confirmed map version the doors are zones of.
    pub map_id: String,
    pub version: u32,
    /// Every exit door: each `ApartmentExit` zone of that version not
    /// watching a window, at least one (the entrance).
    pub doors: Vec<ExitDoor>,
    /// Every ground-floor bedroom window; empty only with
    /// `noGroundFloorBedroomWindows`.
    pub windows: Vec<WindowCheck>,
    /// The apartment has no ground-floor bedroom window (said, not assumed
    /// from an empty list).
    pub no_ground_floor_bedroom_windows: bool,
    /// Who checked on site, as typed (1-80 characters).
    pub confirmed_by: String,
}

/// An exit door in `ExitsConfirmedValue`: its zone as the map version holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExitDoor {
    pub zone_id: String,
    pub label: String,
    pub polygon: Vec<P2>,
    pub origin: ZoneOrigin,
}

/// A ground-floor bedroom window in `ExitsConfirmedValue`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WindowCheck {
    /// The installer's name for it ("Bedroom window, garden side"), 1-80
    /// characters, unique in the apartment.
    pub name: String,
    pub secure_measure: SecureMeasure,
    /// With `NoSecureMeasure`: the `ApartmentExit` zone of the map version
    /// that watches it (one zone per window); none with a secure measure.
    #[serde(default)]
    pub exit_zone_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ApartmentBlockers {
    pub apartment_id: String,
    pub missing: Vec<DataCategory>,
}

/// `POST .../sites/{site}/commissioning`: supply one item (JSON value).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SubmitItemRequest {
    pub category: DataCategory,
    pub scope_id: String,
    /// The value as JSON text (typed for configuration categories, see vigil-cloud commissioning.rs).
    pub value: String,
}

/// Alarm thresholds for one resident (vigil-care CareConfig), signed off by a nurse.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AlarmThresholdsValue {
    /// Local time "HH:MM" the night rules start and end (the resident's bedtime and wake time).
    pub night_start: String,
    pub night_end: String,
    /// None: the product's default (vigil_care::defaults, DEFAULT_DEBOUNCE_S).
    #[serde(default)]
    pub debounce_s: Option<f32>,
    /// None: the product's default (vigil_care::defaults, DEFAULT_AID_REACH_M).
    #[serde(default)]
    pub aid_reach_m: Option<f32>,
    pub long_bathroom_min: f32,
    /// Leaving the apartment at night is an Alarm (else an Alert): vigil_care's DoorPlan.wander_risk.
    #[serde(default)]
    pub wander_risk: bool,
    /// Call staff when this resident gets out of bed at night (inside
    /// nightStart to nightEnd): the room node's bed exit then calls a carer
    /// under the home's dispatch policy, as a bed alarm does in care practice
    /// (vigil_care::dispatch). A decision for this resident, from their falls
    /// assessment and care plan, not for everyone: NICE NG249 1.3.20 asks, in
    /// residential care, that falls interventions be "tailored to the
    /// individual"; its evidence review G records that "Bed alarms are
    /// sometimes used for certain patients such as those unable to stand" and
    /// may "result in a quicker response if an alarm was activated" (sources
    /// in docs/CLOUD.md, Dispatch policy). Off (the default, and every value
    /// stored before the field): a bed exit is raised and recorded as an
    /// Alert and calls no one, unless the home's policy lists BedExit.
    #[serde(default)]
    pub bed_exit_call_at_night: bool,
    /// Alert when the resident waits at a door out of the apartment at night (the exit zones on).
    #[serde(default)]
    pub apartment_door_alert: bool,
    /// At the door this long raises the alert, s; None: the product's default (vigil_care::defaults, DEFAULT_EXIT_DWELL_S).
    #[serde(default)]
    pub exit_dwell_s: Option<f32>,
    /// Who decided them clinically (care plan reference).
    pub care_plan_ref: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ShiftValue {
    pub name: String,
    pub start: String,
    pub end: String,
    /// Account ids of the staff on the shift.
    pub staff: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StaffRosterValue {
    pub shifts: Vec<ShiftValue>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum Assignment {
    /// The nearest free carer (needs staff locations).
    NearestFree,
    /// Every carer on shift is notified; the first to acknowledge takes it.
    NotifyAll,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DispatchPolicyValue {
    /// Event kinds that call staff (every Alarm severity always does).
    pub call_staff_for: Vec<EventKind>,
    pub assignment: Assignment,
    /// Escalate to the next carer when not acknowledged within this many seconds.
    pub escalate_after_s: f32,
}

/// A home's commissioned care values in one document: the site's dispatch
/// policy and each resident's alarm thresholds, the values of their
/// commissioning items (`SubmitItemRequest.value`), with where each value
/// comes from. The demo home's is a committed file
/// (code/crates/vigil-world/demo_home.json): the simulated room nodes are
/// provisioned from it (vigil_nodes::msg::CarePlanMsg::commissioned) and the
/// cloud's Demo tenant is commissioned with it through the commissioning API
/// (vigil_cloud::demo::seed).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HomeCommissioning {
    /// What the document is, in a sentence or two.
    pub about: String,
    /// The site's `DataCategory::DispatchPolicy` value.
    pub dispatch_policy: DispatchPolicyValue,
    /// Each resident's `DataCategory::AlarmThresholds` value.
    pub residents: Vec<ResidentCommissioning>,
    /// Where each value comes from, by its field ("dispatchPolicy.callStaffFor",
    /// "alarmThresholds.nightStart", ...): a source, or [D] with the reason.
    pub sources: std::collections::BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResidentCommissioning {
    /// The resident's id in the home ("resident-6").
    pub resident_id: String,
    pub alarm_thresholds: AlarmThresholdsValue,
}

impl HomeCommissioning {
    /// The resident's alarm thresholds.
    pub fn thresholds(&self, resident_id: &str) -> Result<&AlarmThresholdsValue, String> {
        self.residents
            .iter()
            .find(|r| r.resident_id == resident_id)
            .map(|r| &r.alarm_thresholds)
            .ok_or_else(|| format!("the home's commissioning has no alarm thresholds for {resident_id}"))
    }

    /// Every field of the values without its entry in `sources`, as "dispatchPolicy.x" / "alarmThresholds.y".
    pub fn unsourced(&self) -> Vec<String> {
        let fields = |prefix: &str, v: serde_json::Value| -> Vec<String> {
            v.as_object().map(|o| o.keys().map(|k| format!("{prefix}.{k}")).collect()).unwrap_or_default()
        };
        let mut all = fields("dispatchPolicy", serde_json::to_value(&self.dispatch_policy).expect("serialises"));
        for r in &self.residents {
            all.extend(fields("alarmThresholds", serde_json::to_value(&r.alarm_thresholds).expect("serialises")));
        }
        all.sort();
        all.dedup();
        all.retain(|k| !self.sources.contains_key(k));
        all
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ConsentValue {
    /// Processing of care events and vital signs (lawful basis recorded by the home).
    pub care_monitoring: bool,
    /// The robot's camera may open during an emergency response.
    pub emergency_video: bool,
    /// De-identified data may improve the product.
    pub product_improvement: bool,
    /// Who gave it (the resident, or their legal representative) and the signed record's reference.
    pub given_by: String,
    pub document_ref: String,
}

/// `DataCategory::SensorPlacement` for a room node: the installer's survey of
/// the unit on the site plan. The item's scope is the device, so the value
/// does not name it again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SensorPlacementValue {
    /// The camera window in the unit's bezel on the site plan, metres: x and
    /// y in the plan, z above the floor.
    pub position: P3,
    /// The direction the unit faces: degrees counter-clockwise from the site
    /// plan's +x, the chamfer face's outward normal (design 135°,
    /// vigil_hw::room::FACE_YAW). Not a compass bearing.
    pub heading_deg: f32,
    /// The survey's stated tolerance on the position, centimetres.
    pub tolerance_cm: f32,
    /// Who surveyed it, as typed.
    pub surveyed_by: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RobotRoundValue {
    pub at: String,
    pub task: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RobotProgrammeValue {
    pub rounds: Vec<RobotRoundValue>,
}

/// A device's or installer's commissioning report: what was measured or
/// reported, with a reference to the test record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReportValue {
    /// The procedure followed (document and version).
    pub procedure: String,
    /// The test or report record reference.
    pub record_ref: String,
    /// The measured or reported values, as named quantities.
    pub values: Vec<NamedValue>,
    pub passed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NamedValue {
    pub name: String,
    pub value: f64,
    pub unit: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BreathingPoint {
    pub device_t: MonoS,
    pub at: String,
    pub source: String,
    pub rate_bpm: f32,
    pub quality: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ApartmentTimeline {
    pub apartment: ApartmentView,
    pub events: Vec<EventView>,
    pub alarms: Vec<AlarmView>,
    pub breathing: Vec<BreathingPoint>,
}

/// What a family member sees: their resident's night, without other
/// residents and without staff names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FamilyView {
    pub resident: ResidentView,
    pub apartment_label: String,
    pub site_name: String,
    pub last_state: Option<StateView>,
    pub events: Vec<EventView>,
    pub breathing: Vec<BreathingPoint>,
    /// The resident's calls and when care staff responded (no staff names, no notes).
    pub calls: Vec<FamilyCall>,
}

/// One of the resident's alarm episodes, as a family member sees it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FamilyCall {
    pub headline_kind: EventKind,
    pub raised_at: String,
    pub acknowledged_at: Option<String>,
    pub staff_arrived_at: Option<String>,
    pub resolved_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AuditEntry {
    pub id: String,
    pub at: String,
    /// "account:<email>", "device:<serial>" or "system".
    pub actor: String,
    pub action: String,
    pub target: String,
}

/// `GET .../changes?after=<cursor>`: what changed since the cursor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChangeFeed {
    /// Pass it as `after` on the next poll.
    #[ts(type = "number")]
    pub cursor: i64,
    /// The cursor is older than the feed keeps: reload every view.
    pub reload: bool,
    /// More changes are waiting: poll again at once.
    pub more: bool,
    pub messages: Vec<LiveMessage>,
}

/// One change on a tenant's feed (`GET .../changes`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum LiveMessage {
    Event { event: EventView },
    Alarm { alarm: AlarmView },
    Device { device: DeviceView },
    Breathing { apartment_id: String, point: BreathingPoint },
    Status { card: crate::ResidentStatusCard },
    /// A map version arrived (the robot's mapping run or a floor-plan import) or was confirmed.
    Map { apartment_id: String, map: MapVersionView },
}

// ---- device protocol ------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum BootstrapStatus {
    /// Not yet claimed by a tenant: keep polling.
    Unclaimed,
    /// Claimed: `credential` is issued (once per bootstrap; the previous one is revoked).
    Claimed,
    Retired,
}

/// `POST /device/v1/bootstrap` with the factory identity
/// (`X-Vigil-Serial`, `Authorization: Factory <secret>`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BootstrapReply {
    pub status: BootstrapStatus,
    pub credential: Option<String>,
    pub tenant_id: Option<String>,
    pub site_id: Option<String>,
    /// For a gateway: the site's devices it relays for (serial, kind).
    pub site_devices: Vec<SiteDevice>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SiteDevice {
    pub serial: String,
    pub kind: DeviceKind,
    pub apartment_id: Option<String>,
}

/// How often a device sends `UplinkBody::Heartbeat`, seconds [D]. The site
/// gateway's uplink sends its own (vigil-uplink) and the cloud counts a device
/// offline after three missed periods (vigil-cloud views::OFFLINE_AFTER_S).
pub const HEARTBEAT_S: i64 = 60;

/// What a device reports. Mirrors the product's outputs one for one:
/// `Event` is a care-rule alert (vigil-care, on the room node) or a robot
/// mission event (vigil-robot); `Breathing` a radar estimate (vigil-radar,
/// room node or robot head); `Robot` a change of the robot's mode or body
/// targets; `Heartbeat` device health.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum UplinkBody {
    #[serde(rename_all = "camelCase")]
    Event {
        kind: EventKind,
        severity: Severity,
        message: String,
        state: Option<PersonState>,
    },
    #[serde(rename_all = "camelCase")]
    Breathing { rate_bpm: f32, quality: f32, distance_m: f32 },
    /// Mode and light come from the mission (vigil-robot); the camera
    /// shutter and battery are reported when the source exposes them (the
    /// robot node's mission reply carries the shutter, the body's battery
    /// monitor the charge).
    #[serde(rename_all = "camelCase")]
    Robot {
        mode: RobotMode,
        light: LightMode,
        /// Deprecated and unused since walker delivery was descoped
        /// (2026-11-15): the robot tows nothing. Kept, never dropped (ledger
        /// N-41), as the stored robot status's column is.
        towing: bool,
        shutter_open: Option<bool>,
        battery_pct: Option<f32>,
    },
    #[serde(rename_all = "camelCase")]
    Heartbeat { firmware: String, uptime_s: f64, os: String },
    /// The room node's live status card (vigil-insights NodeInsights::status).
    #[serde(rename_all = "camelCase")]
    StatusCard { card: crate::ResidentStatusCard },
    /// The room node's report of one finished night: its summary and sleep timeline.
    #[serde(rename_all = "camelCase")]
    NightReport { summary: crate::NightSummary, timeline: crate::SleepTimeline },
    /// One alarm episode as the room node recorded it, the whole record,
    /// sent on every change: vigil_care::episode on the node is the only
    /// place the lifecycle runs. The cloud keeps the latest record per key
    /// (source, boot, bootNonce, id) and runs no lifecycle of its own.
    #[serde(rename_all = "camelCase")]
    Episode { episode: crate::AlarmEpisode },
    /// The room node's answer to a staff command (`UplinkAck.commands`).
    #[serde(rename_all = "camelCase")]
    CommandResult {
        id: String,
        #[ts(type = "number")]
        seq: u64,
        outcome: CommandOutcome,
    },
}

// ---- staff commands, down to the room node --------------------------------

/// The longest command id a room node accepts (it caches its answers by id).
pub const MAX_COMMAND_ID_BYTES: usize = 128;

/// A command id the node accepts: 1 to 128 bytes of printable ASCII. One
/// rule for the cloud (which refuses others up front) and the node (which
/// answers others `Rejected { "command id" }`).
pub fn valid_command_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_COMMAND_ID_BYTES && id.bytes().all(|b| (0x20..0x7f).contains(&b))
}

/// The longest `UplinkBody::Event` message a device sends, bytes of UTF-8 [D]:
/// also the egress census's bound on all free text (vigil-room tests/egress.rs,
/// which measures it). In the committed recordings the longest event message
/// is 191 bytes, a robot mission event (fixtures/recordings/wing_night_apt-1.json.gz),
/// and the longest free text 207, a night summary's provenance note
/// (2026-11-15); 256 is a quarter over that.
pub const MAX_EVENT_MESSAGE_BYTES: usize = 256;

/// An event message as a device sends it: `text` itself when it fits
/// [`MAX_EVENT_MESSAGE_BYTES`], else cut at a character boundary and ended
/// with "…" within the bound. Cut, not refused: the message only words the
/// alert, whose kind and severity are what staff act on, and an alarm must
/// not be lost for its wording.
pub fn event_message(text: &str) -> String {
    if text.len() <= MAX_EVENT_MESSAGE_BYTES {
        return text.to_string();
    }
    const MORE: &str = "…";
    let mut end = MAX_EVENT_MESSAGE_BYTES - MORE.len();
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{MORE}", &text[..end])
}

/// A carer's action for the room node that owns the episode, as the cloud
/// signs it. The node applies it through vigil_care::episode (which may
/// refuse it: the post-fall rule lives there) and reports the updated
/// episode; the gateway forwards it but can neither forge, redirect nor
/// replay it (the signature, `target`, the claim generation and the
/// per-target `seq`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NodeCommandBody {
    /// The command's id: given by the staff app (an idempotency id, e.g. the
    /// Demo's recorded `<apartment>/<episode id>/<action>/<t ms>`) or a uuid.
    /// `valid_command_id`.
    pub id: String,
    /// The room node's serial.
    pub target: String,
    /// The device's claim generation: per serial, 1 at its first claim, one
    /// more at every claim after, never reused. A node adopts a higher one
    /// (and starts its seq again), and refuses a lower one even unexpired:
    /// a command from an earlier owner.
    #[ts(type = "number")]
    pub claim: u64,
    /// Per target and claim, from 1, in the order staff acted.
    #[ts(type = "number")]
    pub seq: u64,
    /// The episode, as the node recorded its key.
    pub episode: EpisodeKey,
    pub action: StaffActionKind,
    /// With Resolve: the post-fall checks (NICE QS86 statements 4–6), checked by the node.
    pub post_fall: Option<PostFallChecks>,
    /// Who acted (the staff member's pseudonym, `account:<id>` or a site's staff id).
    pub actor: String,
    #[ts(type = "number")]
    pub issued_at_ms: i64,
    /// [D] 15 min after `issued_at_ms`; later the node answers `Stale`.
    #[ts(type = "number")]
    pub expires_at_ms: i64,
}

/// A signed staff command. `sig` is Ed25519 over
/// `node_command_signing_bytes(body)` by the cloud's command key (whose
/// public keys the node image pins), base64url without padding.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NodeCommand {
    pub body: NodeCommandBody,
    pub sig: String,
}

/// Domain separator of the signed command bytes.
pub const NODE_COMMAND_DOMAIN: &[u8] = b"vigil-node-command/1\0";

/// The exact bytes the cloud signs and the node verifies:
/// `NODE_COMMAND_DOMAIN || postcard(body)` (postcard is deterministic for a
/// struct without maps; the nonce encodes as its 16 hex digits).
pub fn node_command_signing_bytes(body: &NodeCommandBody) -> Vec<u8> {
    let mut out = NODE_COMMAND_DOMAIN.to_vec();
    out.extend(postcard::to_stdvec(body).expect("a command body always encodes"));
    out
}

/// The pinned staff-command vector, one ground truth for both ends: the
/// cloud's signer and the room node's verifier test against these constants
/// (tests/node_command.rs here; the node's own tests in vigil-nodes). The key
/// is RFC 8032 section 7.1 TEST 1's, a published test key, never a real one.
pub mod node_command_vector {
    use super::{NodeCommandBody, PostFallChecks};
    use crate::episodes::{EpisodeKey, MoveMethod, StaffActionKind};

    /// RFC 8032 TEST 1 secret key (the 32-byte Ed25519 seed), hex.
    pub const SEED_HEX: &str = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
    /// Its public key, base64url without padding (RFC 8032 TEST 1:
    /// d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a).
    pub const PUBLIC_KEY_B64: &str = "11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo";
    /// The body as JSON, as `UplinkAck.commands` carries it: the nonce keeps
    /// its leading zeros, the examiner's name has a non-ASCII letter (postcard
    /// lengths are UTF-8 bytes), the claim generation is 2 (a re-claimed
    /// device) and `seq` needs a two-byte varint.
    pub const BODY_JSON: &str = r#"{"id":"apt-1/3/resolve/5025000","target":"VRN-D0001","claim":2,"seq":300,"episode":{"boot":3,"nonce":"00a1b2c3d4e5f607","id":3},"action":"Resolve","postFall":{"fractureSigns":false,"spinalInjurySigns":false,"moved":"StaffAssisted","medicalExaminationBy":"GP, Dr Zoë Adair","headInjurySuspected":false},"actor":"account:7d0c5a4e-2f3b-4c1a-9e8d-6b5a4c3d2e1f","issuedAtMs":1794453120000,"expiresAtMs":1794454020000}"#;
    /// `node_command_signing_bytes(&body())`, hex.
    pub const SIGNING_BYTES_HEX: &str = concat!(
        "766967696c2d6e6f64652d636f6d6d616e642f3100",
        "176170742d312f332f7265736f6c76652f35303235303030",
        "0956524e2d4430303031",
        "02",
        "ac02",
        "03103030613162326333643465356636303703",
        "02",
        "010000011147502c204472205a6fc3ab20416461697200",
        "2c6163636f756e743a37643063356134652d326633622d346331612d396538642d366235613463336432653166",
        "8090eddbb968",
        "c0fedadcb968",
    );
    /// The Ed25519 signature over those bytes, base64url without padding (Ed25519 is deterministic).
    pub const SIG_B64: &str = "3FIC_YCAqJBYS8zkDWykiuTG_qZ9RxP9IWjGYB-CpEWbBLo5xAC_h3idH4rxVdNOq-hNJQDbDdQ69eTPg67fCA";

    pub fn body() -> NodeCommandBody {
        NodeCommandBody {
            id: "apt-1/3/resolve/5025000".into(),
            target: "VRN-D0001".into(),
            claim: 2,
            seq: 300,
            episode: EpisodeKey { boot: 3, nonce: 0x00a1_b2c3_d4e5_f607, id: 3 },
            action: StaffActionKind::Resolve,
            post_fall: Some(PostFallChecks {
                fracture_signs: false,
                spinal_injury_signs: false,
                moved: MoveMethod::StaffAssisted,
                medical_examination_by: "GP, Dr Zoë Adair".into(),
                head_injury_suspected: false,
            }),
            actor: "account:7d0c5a4e-2f3b-4c1a-9e8d-6b5a4c3d2e1f".into(),
            issued_at_ms: 1_794_453_120_000,
            expires_at_ms: 1_794_453_120_000 + 15 * 60 * 1000,
        }
    }
}

/// `POST .../alarms/{id}/ack|arrive` (the body is optional).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StaffActionRequest {
    /// An idempotency id for the command (`valid_command_id`); a retried tap reuses it.
    #[serde(default)]
    pub command_id: Option<String>,
}

/// The staff API's reply (202): the command is on its way to the room node,
/// which answers through the gateway; the alarm shows the outcome.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CommandQueued {
    pub command_id: String,
    #[ts(type = "number")]
    pub seq: u64,
    pub expires_at: String,
}

/// `GET .../residents/{id}/insights`: the resident's nights as their room
/// node reported them, and what the cloud computes over them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ResidentInsightsView {
    pub resident: ResidentView,
    /// Oldest first.
    pub nights: Vec<crate::NightSummary>,
    pub timelines: Vec<crate::SleepTimeline>,
    pub behaviour: Option<crate::BehaviourSummary>,
    pub suggestions: Vec<crate::RiskSuggestion>,
}

/// `POST .../suggestions/{id}/decision`: staff apply or dismiss a care-plan suggestion.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DecideSuggestionRequest {
    pub accept: bool,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Uplink {
    /// Per-source sequence number, from 1; the cloud ignores repeats (store-and-forward resends).
    #[ts(type = "number")]
    pub seq: u64,
    /// Serial of the device that produced it (the gateway itself or a device of its site).
    pub source: String,
    /// The producing device's clock, seconds.
    pub device_t: MonoS,
    /// Wall clock at the gateway, milliseconds since the Unix epoch.
    #[ts(type = "number")]
    pub at_unix_ms: i64,
    pub body: UplinkBody,
}

/// `POST /device/v1/uplink` from a gateway (`Authorization: Device <credential>`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UplinkBatch {
    pub messages: Vec<Uplink>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UplinkAck {
    pub accepted: u32,
    /// Already received (same source and seq).
    pub duplicates: u32,
    /// The messages the cloud refused, in batch order. A refused message
    /// leaves nothing behind and does not consume its (source, seq), so
    /// `accepted + duplicates + rejected.len()` is the batch's length.
    #[serde(default)]
    pub rejected: Vec<UplinkRejection>,
    /// Staff commands for the room nodes of the gateway's site that have no
    /// answer yet, in (target, seq) order. Resent on every uplink (an empty
    /// batch is a poll) until the node answers, expired ones too, so a
    /// node's `seq` never waits behind a gap.
    #[serde(default)]
    pub commands: Vec<NodeCommand>,
}

/// One message of an uplink batch the cloud refused. The rest of the batch
/// is still stored; a fault of the cloud's own (its database) fails the
/// whole batch instead, so the gateway resends it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UplinkRejection {
    pub source: String,
    #[ts(type = "number")]
    pub seq: u64,
    pub code: RejectionCode,
    /// Why, in words, for the gateway's dead-letter file.
    pub reason: String,
}

/// Why a message was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum RejectionCode {
    /// Not a device of the gateway's site: unknown, retired or not claimed yet.
    UnknownSource,
    /// A body this device's kind does not send (an episode from a robot,
    /// a staff action from any device).
    WrongKind,
    /// The message or its values fail validation.
    Invalid,
}

/// `POST /device/v1/maps` from a robot, through its gateway: a mapping
/// result for the robot's apartment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MapUpload {
    /// The robot that mapped.
    pub source: String,
    /// The robot's `SiteMap` (`vigil-sitemap/1`) as JSON text; its zones
    /// become the map version's proposed zones.
    pub document: String,
}

/// `GET /device/v1/map?source=<serial>`: the confirmed map of the device's
/// apartment, as the robot and room node load it.
///
/// Devices take the zones they watch from `map.zones`, never from
/// `document`. `map.zones` are the zone rows staff confirmed: the proposals
/// they accepted (with any polygon they corrected) and the zones they added.
/// `document` is the map as uploaded, bound to its `map.sha256`, and still
/// holds every zone it proposed, the ones staff rejected included.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DeviceMapReply {
    /// The confirmed map version; its `zones` are the ones to watch.
    pub map: MapVersionView,
    /// The document as uploaded (rooms, walls, furniture, occupancy); its
    /// zones are proposals, not what was confirmed.
    pub document: String,
    /// The signed-off on-site checks bound to THIS map version ("Exits
    /// confirmed", "No step-downs in robot zones confirmed"), in category
    /// order. A check of an earlier version is never here: a newer confirmed
    /// version reopens it. A device clears what a check gates (the robot, for
    /// the step-downs) only when the sign-off names the map id it holds.
    /// Absent from replies before sign-offs were delivered.
    #[serde(default)]
    pub sign_offs: Vec<DeviceSignOff>,
    /// The robot's care places for THIS map version, as staff entered them
    /// (`DataCategory::CarePlaces`), in the map's frame. None until they are
    /// entered for this version; never copied from the map's own guesses.
    /// No sign-off gates them here (the clearance set comes with N-32).
    #[serde(default)]
    pub care_places: Option<CarePlacesValue>,
}

/// `DataCategory::CarePlaces` for an apartment (the item's scope): where the
/// robot docks and waits and where the walking aid's places are, entered by
/// staff (or the Demo's admin, from the wing's layout record) for one
/// confirmed map version, in that map's frame. The cloud never copies them
/// from a map document's classifier (ledger N-35).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CarePlacesValue {
    /// The apartment's confirmed map version the places are in.
    pub map_id: String,
    pub version: u32,
    /// The places themselves (`ApartmentPlaces`, flat in the JSON).
    #[serde(flatten)]
    pub places: crate::ApartmentPlaces,
}

/// A signed-off commissioning item bound to one map version, as a device
/// receives it (`DeviceMapReply::sign_offs`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DeviceSignOff {
    pub category: DataCategory,
    /// The commissioning item's id.
    pub item_id: String,
    /// The map version the check was made against (the item value's own).
    pub map_id: String,
    pub version: u32,
    pub signed_off_at: String,
    /// The SHA-256 of the item's value, as the commissioning record shows it.
    pub value_sha256: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An AlarmThresholds value stored before the bed-exit flag (commissioning_items.value
    /// jsonb, migrations/0002) still parses, with the flag off.
    #[test]
    fn stored_alarm_thresholds_without_the_bed_exit_flag_parse_with_it_off() {
        let stored = r#"{"nightStart":"21:00","nightEnd":"07:00","debounceS":null,"aidReachM":1.0,
            "longBathroomMin":20.0,"wanderRisk":true,"apartmentDoorAlert":true,"exitDwellS":null,
            "carePlanRef":"Care plan 2026-11, falls section"}"#;
        let v: AlarmThresholdsValue = serde_json::from_str(stored).unwrap();
        assert!(!v.bed_exit_call_at_night);
        assert!(v.wander_risk && v.apartment_door_alert, "the rest as stored");
        // The oldest shape, before the door fields too.
        let oldest = r#"{"nightStart":"22:00","nightEnd":"06:30","longBathroomMin":15,"carePlanRef":"CP-1"}"#;
        let v: AlarmThresholdsValue = serde_json::from_str(oldest).unwrap();
        assert!(!v.bed_exit_call_at_night && !v.wander_risk);
        // Written back, it carries the flag.
        let json = serde_json::to_value(&v).unwrap();
        assert_eq!(json["bedExitCallAtNight"], false);
    }

    #[test]
    fn a_home_s_commissioning_names_the_source_of_every_field_and_finds_its_residents() {
        let thresholds = AlarmThresholdsValue {
            night_start: "21:00".into(),
            night_end: "07:00".into(),
            debounce_s: None,
            aid_reach_m: None,
            long_bathroom_min: 10.0,
            wander_risk: false,
            bed_exit_call_at_night: false,
            apartment_door_alert: true,
            exit_dwell_s: None,
            care_plan_ref: "CP".into(),
        };
        let mut home = HomeCommissioning {
            about: "a test home".into(),
            dispatch_policy: DispatchPolicyValue { call_staff_for: vec![EventKind::LongBathroomStay], assignment: Assignment::NearestFree, escalate_after_s: 120.0 },
            residents: vec![ResidentCommissioning { resident_id: "resident-1".into(), alarm_thresholds: thresholds }],
            sources: Default::default(),
        };
        assert!(home.thresholds("resident-1").is_ok());
        assert!(home.thresholds("resident-9").is_err());
        let missing = home.unsourced();
        assert!(missing.contains(&"dispatchPolicy.callStaffFor".to_string()), "{missing:?}");
        assert!(missing.contains(&"alarmThresholds.bedExitCallAtNight".to_string()), "{missing:?}");
        for k in missing {
            home.sources.insert(k, "[D] test".into());
        }
        assert!(home.unsourced().is_empty());
        // The document's shape is closed: a misspelt field is an error, not ignored.
        let mut json = serde_json::to_value(&home).unwrap();
        json["dispatchPolicyy"] = serde_json::json!({});
        assert!(serde_json::from_value::<HomeCommissioning>(json).is_err());
    }
}
