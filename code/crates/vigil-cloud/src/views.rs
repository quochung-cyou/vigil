//! Reading a tenant: its organisation in a handful of queries, then every
//! API view built from those rows. All reads run inside a tenant
//! transaction, so they can only ever see that tenant.

use crate::clock::rfc3339;
use crate::db::Tx;
use crate::error::{ApiError, ApiResult};
use chrono::{DateTime, Duration, Utc};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::collections::HashMap;
use uuid::Uuid;
use vigil_contract::*;

/// Devices report a heartbeat every 60 s [D]; one missing more than three
/// periods is offline.
pub use vigil_contract::HEARTBEAT_S;
pub const OFFLINE_AFTER_S: i64 = 3 * HEARTBEAT_S;

/// A contract enum from its stored variant name.
pub fn parse<T: DeserializeOwned>(s: &str) -> ApiResult<T> {
    serde_json::from_value(serde_json::Value::String(s.to_string()))
        .map_err(|_| ApiError::internal(format!("stored value {s:?} is not a known variant")))
}

/// A contract enum's variant name, as stored.
pub fn name<T: Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s,
        other => panic!("not a unit variant: {other:?}"),
    }
}

#[derive(sqlx::FromRow, Clone, Debug)]
pub struct SiteRow {
    pub id: Uuid,
    pub name: String,
    pub timezone: String,
    pub address: Option<String>,
}

#[derive(sqlx::FromRow, Clone, Debug)]
pub struct UnitRow {
    pub id: Uuid,
    pub site_id: Uuid,
    pub name: String,
}

#[derive(sqlx::FromRow, Clone, Debug)]
pub struct AptRow {
    pub id: Uuid,
    pub site_id: Uuid,
    pub unit_id: Uuid,
    pub label: String,
    pub site_model_id: Option<String>,
}

#[derive(sqlx::FromRow, Clone, Debug)]
pub struct ResidentRow {
    pub id: Uuid,
    pub apartment_id: Uuid,
    pub pseudonym: String,
    pub label: String,
    pub uses_walking_aid: bool,
    pub fall_risk: String,
    pub admitted_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow, Clone, Debug)]
pub struct DeviceRow {
    pub id: Uuid,
    pub serial: String,
    pub kind: String,
    pub model: String,
    pub site_id: Uuid,
    pub apartment_id: Option<Uuid>,
    pub state: String,
    pub firmware: Option<String>,
    pub claimed_at: DateTime<Utc>,
    pub last_seen_at: Option<DateTime<Utc>>,
}

#[derive(sqlx::FromRow, Clone, Debug)]
pub struct MapRow {
    pub id: Uuid,
    pub apartment_id: Uuid,
    pub version: i32,
    pub status: String,
    pub source: String,
    pub format: String,
    pub sha256: String,
    pub bytes: i32,
    pub uploaded_by: String,
    pub created_at: DateTime<Utc>,
    pub confirmed_at: Option<DateTime<Utc>>,
    /// Kept from a robot's map document at upload (0007): its site
    /// registration and its own registered sensors.
    pub registration: Option<serde_json::Value>,
    pub mapped_sensors: serde_json::Value,
}

/// The `site_maps` columns of a `MapRow` (not the document).
pub const MAP_COLUMNS: &str =
    "id, apartment_id, version, status, source, format, sha256, bytes, uploaded_by, created_at, confirmed_at, registration, mapped_sensors";

#[derive(sqlx::FromRow, Clone, Debug)]
pub struct ZoneRow {
    pub id: Uuid,
    pub map_id: Uuid,
    pub kind: String,
    pub label: String,
    pub polygon: serde_json::Value,
    pub confirmed: bool,
}

#[derive(sqlx::FromRow, Clone, Debug)]
pub struct EvRow {
    pub id: i64,
    pub site_id: Uuid,
    pub apartment_id: Uuid,
    pub resident_id: Option<Uuid>,
    pub source: String,
    pub kind: String,
    pub severity: String,
    pub message: String,
    pub state: Option<String>,
    pub device_t: Option<f64>,
    pub at: DateTime<Utc>,
}

/// An alarm episode as its room node last reported it (crate::episodes).
#[derive(sqlx::FromRow, Clone, Debug)]
pub struct EpisodeRow {
    pub id: Uuid,
    pub site_id: Uuid,
    pub apartment_id: Uuid,
    pub resident_id: Option<Uuid>,
    /// The room node's serial.
    pub source: String,
    /// The `AlarmEpisode`.
    pub record: serde_json::Value,
    /// Wall time of the node's t = 0, ms since the Unix epoch.
    pub t0_ms: i64,
    /// `Vec<AlarmChange>`.
    pub changes: serde_json::Value,
}

impl EpisodeRow {
    pub fn record(&self) -> ApiResult<AlarmEpisode> {
        serde_json::from_value(self.record.clone()).map_err(|e| ApiError::internal(format!("episode {}: {e}", self.id)))
    }
}

pub const EPISODE_COLUMNS: &str = "id, site_id, apartment_id, resident_id, source, record, t0_ms, changes";

/// A staff command for an episode's room node (crate::episodes).
#[derive(sqlx::FromRow, Clone, Debug)]
pub struct CommandRow {
    pub id: String,
    pub episode_id: Uuid,
    pub seq: i64,
    pub action: String,
    pub actor: String,
    pub note: Option<String>,
    pub issued_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// `CommandOutcome`; none while on its way.
    pub outcome: Option<serde_json::Value>,
    pub answered_at: Option<DateTime<Utc>>,
}

#[derive(sqlx::FromRow, Clone, Debug)]
pub struct BreathingRow {
    pub apartment_id: Uuid,
    pub serial: String,
    pub device_t: f64,
    pub at: DateTime<Utc>,
    pub rate_bpm: f32,
    pub quality: f32,
}

#[derive(sqlx::FromRow, Clone, Debug)]
pub struct RobotRow {
    pub serial: String,
    pub apartment_id: Option<Uuid>,
    pub mode: String,
    pub light: String,
    /// robot_status.towing (migrations/0001_init.sql): deprecated and unused
    /// since walker delivery was descoped (2026-11-15); kept, never dropped
    /// (ledger N-41).
    pub towing: bool,
    pub shutter_open: Option<bool>,
    pub battery_pct: Option<f32>,
    pub device_t: f64,
    pub at: DateTime<Utc>,
}

pub fn robot_view(r: &RobotRow) -> ApiResult<RobotStatusView> {
    Ok(RobotStatusView {
        serial: r.serial.clone(),
        mode: parse(&r.mode)?,
        light: parse(&r.light)?,
        towing: r.towing,
        shutter_open: r.shutter_open,
        battery_pct: r.battery_pct,
        device_t: MonoS::new(r.device_t),
        at: rfc3339(r.at),
    })
}

pub const EVENT_COLUMNS: &str = "id, site_id, apartment_id, resident_id, source, kind, severity, message, state, device_t, at";

/// One tenant's organisation, as of one transaction.
/// Display names of the organisation's members. Stored records name people
/// only as `account:<id>` (`auth::actor_of`); a view shows the name while the
/// account exists, and "former member" once it is erased (GDPR: nothing
/// personal stays behind in the audit log or the care records).
#[derive(Clone, Debug, Default)]
pub struct People(HashMap<String, String>);

impl People {
    /// The members of the transaction's tenant (`vigil.tenant`).
    pub async fn load(tx: &mut Tx) -> ApiResult<People> {
        let rows: Vec<(Uuid, String)> = sqlx::query_as(
            "select a.id, a.display_name from memberships m join accounts a on a.id = m.account_id \
             where m.tenant_id = nullif(current_setting('vigil.tenant', true), '')::uuid",
        )
        .fetch_all(&mut **tx)
        .await?;
        Ok(People(rows.into_iter().map(|(id, n)| (crate::auth::actor_of(id), n)).collect()))
    }

    /// The name for a stored actor: a member's display name, "former member"
    /// for an erased account, any other source (a device, "map v2") as it is.
    pub fn name(&self, actor: &str) -> String {
        match self.0.get(actor) {
            Some(n) => n.clone(),
            None if actor.starts_with("account:") => "former member".into(),
            None => actor.to_string(),
        }
    }
}

pub struct Org {
    pub people: People,
    pub sites: Vec<SiteRow>,
    pub units: Vec<UnitRow>,
    pub apartments: Vec<AptRow>,
    pub residents: Vec<ResidentRow>,
    pub devices: Vec<DeviceRow>,
    pub maps: Vec<MapRow>,
    pub zones: Vec<ZoneRow>,
    pub last_states: HashMap<Uuid, EvRow>,
    pub robots: Vec<RobotRow>,
    pub open_alarms: Vec<(EpisodeRow, Vec<CommandRow>)>,
    pub items: Vec<crate::commissioning::ItemRow>,
    pub now: DateTime<Utc>,
}

pub async fn load_org(tx: &mut Tx, now: DateTime<Utc>) -> ApiResult<Org> {
    let sites = sqlx::query_as::<_, SiteRow>("select id, name, timezone, address from sites order by created_at, id")
        .fetch_all(&mut **tx)
        .await?;
    let units = sqlx::query_as::<_, UnitRow>("select id, site_id, name from units order by created_at, id")
        .fetch_all(&mut **tx)
        .await?;
    let apartments =
        sqlx::query_as::<_, AptRow>("select id, site_id, unit_id, label, site_model_id from apartments order by unit_id, position, id")
            .fetch_all(&mut **tx)
            .await?;
    let residents = sqlx::query_as::<_, ResidentRow>(
        "select id, apartment_id, pseudonym, label, uses_walking_aid, fall_risk, admitted_at \
         from residents where discharged_at is null",
    )
    .fetch_all(&mut **tx)
    .await?;
    let devices = sqlx::query_as::<_, DeviceRow>(
        "select id, serial, kind, model, site_id, apartment_id, state, firmware, claimed_at, last_seen_at \
         from devices order by kind, serial",
    )
    .fetch_all(&mut **tx)
    .await?;
    let maps = sqlx::query_as::<_, MapRow>(&format!(
        "select {MAP_COLUMNS} from site_maps where status <> 'Superseded' order by apartment_id, version"
    ))
    .fetch_all(&mut **tx)
    .await?;
    let zones = sqlx::query_as::<_, ZoneRow>(
        "select z.id, z.map_id, z.kind, z.label, z.polygon, z.confirmed from zones z \
         join site_maps m on m.id = z.map_id where m.status <> 'Superseded' order by z.map_id, z.position",
    )
    .fetch_all(&mut **tx)
    .await?;
    let states = sqlx::query_as::<_, EvRow>(&format!(
        "select distinct on (apartment_id) {EVENT_COLUMNS} from events \
         where state is not null order by apartment_id, at desc, id desc"
    ))
    .fetch_all(&mut **tx)
    .await?;
    let last_states = states.into_iter().map(|e| (e.apartment_id, e)).collect();
    let robots = sqlx::query_as::<_, RobotRow>(
        "select distinct on (r.device_id) d.serial, d.apartment_id, r.mode, r.light, r.towing, r.shutter_open, \
         r.battery_pct, r.device_t, r.at from robot_status r join devices d on d.id = r.device_id \
         where d.state <> 'Retired' order by r.device_id, r.at desc, r.id desc",
    )
    .fetch_all(&mut **tx)
    .await?;
    let open_alarms = episodes_where(tx, "resolved_at is null").await?;
    let items = crate::commissioning::current_items(tx).await?;
    let people = People::load(tx).await?;
    Ok(Org { people, sites, units, apartments, residents, devices, maps, zones, last_states, robots, open_alarms, items, now })
}

/// Episodes matching `filter` (a fixed SQL condition) with their staff commands.
pub async fn episodes_where(tx: &mut Tx, filter: &str) -> ApiResult<Vec<(EpisodeRow, Vec<CommandRow>)>> {
    let episodes = sqlx::query_as::<_, EpisodeRow>(&format!(
        "select {EPISODE_COLUMNS} from episodes where {filter} order by opened_at, id"
    ))
    .fetch_all(&mut **tx)
    .await?;
    if episodes.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<Uuid> = episodes.iter().map(|e| e.id).collect();
    let commands = sqlx::query_as::<_, CommandRow>(
        "select id, episode_id, seq, action, actor, note, issued_at, expires_at, outcome, answered_at \
         from node_commands where episode_id = any($1) order by seq",
    )
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await?;
    let mut by_episode: HashMap<Uuid, Vec<CommandRow>> = HashMap::new();
    for c in commands {
        by_episode.entry(c.episode_id).or_default().push(c);
    }
    Ok(episodes
        .into_iter()
        .map(|e| {
            let c = by_episode.remove(&e.id).unwrap_or_default();
            (e, c)
        })
        .collect())
}

pub fn event_view(e: &EvRow) -> ApiResult<EventView> {
    Ok(EventView {
        id: e.id.to_string(),
        site_id: e.site_id.to_string(),
        apartment_id: e.apartment_id.to_string(),
        resident_id: e.resident_id.map(|r| r.to_string()),
        source: e.source.clone(),
        kind: parse(&e.kind)?,
        severity: parse(&e.severity)?,
        message: e.message.clone(),
        state: e.state.as_deref().map(parse).transpose()?,
        device_t: e.device_t.map(MonoS::new),
        at: rfc3339(e.at),
    })
}

/// The instant of node time `t` for a node whose t = 0 is `t0_ms`.
pub fn node_instant(t0_ms: i64, t: MonoS) -> DateTime<Utc> {
    DateTime::<Utc>::from_timestamp_millis(t0_ms + (t.secs() * 1000.0).round() as i64).unwrap_or(DateTime::<Utc>::MIN_UTC)
}

fn headline(e: &AlarmEpisode) -> ApiResult<&EpisodeRaise> {
    e.headlines.last().ok_or_else(|| ApiError::internal(format!("episode {} has no headline", e.id)))
}

/// The first robot response of `kind` since the current headline.
fn robot_since(e: &AlarmEpisode, head: &EpisodeRaise, kind: EventKind) -> Option<MonoS> {
    e.responses.iter().find(|r| r.kind == kind && r.t >= head.t).map(|r| r.t)
}

/// Whether the robot is on its way: the latest dispatch or stand-down since
/// the current headline is a dispatch (a robot that stood down is not coming,
/// until it is dispatched again).
fn robot_on_way(e: &AlarmEpisode, head: &EpisodeRaise) -> bool {
    e.responses
        .iter()
        .filter(|r| r.t >= head.t && matches!(r.kind, EventKind::RobotDispatched | EventKind::RobotStoodDown))
        .last()
        .is_some_and(|r| r.kind == EventKind::RobotDispatched)
}

/// Where a record stands (`AlarmStage`): read off it, never derived again.
pub fn stage_of(e: &AlarmEpisode) -> ApiResult<AlarmStage> {
    let head = headline(e)?;
    let robot = |kind| robot_since(e, head, kind).is_some();
    Ok(if e.resolved_t.is_some() {
        AlarmStage::Resolved
    } else if e.arrived_t.is_some() {
        AlarmStage::StaffPresent
    } else if e.acknowledged_t.is_some() {
        AlarmStage::Acknowledged
    } else if robot(EventKind::RobotArrived) || robot(EventKind::RobotBroughtAid) {
        AlarmStage::RobotPresent
    } else if robot_on_way(e, head) {
        AlarmStage::RobotOnWay
    } else {
        AlarmStage::Raised
    })
}

/// A record's stage, severity and headline, as reported at `at`.
pub fn change_of(e: &AlarmEpisode, at: DateTime<Utc>) -> ApiResult<AlarmChange> {
    let head = headline(e)?;
    Ok(AlarmChange { at: rfc3339(at), stage: stage_of(e)?, severity: head.severity, headline_kind: head.kind })
}

pub fn command_view(c: &CommandRow, people: &People) -> ApiResult<CommandView> {
    Ok(CommandView {
        id: c.id.clone(),
        action: parse(&c.action)?,
        seq: c.seq as u64,
        by: people.name(&c.actor),
        note: c.note.clone(),
        issued_at: rfc3339(c.issued_at),
        expires_at: rfc3339(c.expires_at),
        outcome: c.outcome.clone().map(serde_json::from_value).transpose()?,
        answered_at: c.answered_at.map(rfc3339),
    })
}

pub fn alarm_view(row: &EpisodeRow, commands: &[CommandRow], people: &People) -> ApiResult<AlarmView> {
    let e = row.record()?;
    let head = headline(&e)?;
    let at = |t: MonoS| rfc3339(node_instant(row.t0_ms, t));
    let who = |by: &Option<String>| by.as_deref().map(|b| people.name(b));
    let trigger = e.raised.first().ok_or_else(|| ApiError::internal(format!("episode {} raised nothing", row.id)))?;
    Ok(AlarmView {
        id: row.id.to_string(),
        site_id: row.site_id.to_string(),
        apartment_id: row.apartment_id.to_string(),
        resident_id: row.resident_id.map(|r| r.to_string()),
        source: row.source.clone(),
        episode: EpisodeKey { boot: e.boot, nonce: e.boot_nonce, id: e.id },
        severity: head.severity,
        stage: stage_of(&e)?,
        trigger_kind: trigger.kind,
        headline_kind: head.kind,
        raised_at: at(e.opened_t),
        headline_at: at(head.t),
        robot_dispatched_at: robot_since(&e, head, EventKind::RobotDispatched).map(at),
        robot_arrived_at: robot_since(&e, head, EventKind::RobotArrived).map(at),
        acknowledged_at: e.acknowledged_t.map(at),
        acknowledged_by: who(&e.acknowledged_by),
        staff_arrived_at: e.arrived_t.map(at),
        arrived_by: who(&e.arrived_by),
        escalated_at: e.escalated_t.map(at),
        resolved_at: e.resolved_t.map(at),
        resolved_by: who(&e.resolved_by),
        resolution: e.resolution,
        post_fall: e.post_fall.clone(),
        fell: e.raised.iter().any(|r| r.kind == EventKind::Fall),
        refused: e
            .refused
            .iter()
            .map(|r| AlarmRefusal {
                at: at(r.t),
                action: r.action,
                by: who(&r.by),
                command_id: r.command_id.clone(),
                reason: r.reason.clone(),
            })
            .collect(),
        commands: commands.iter().map(|c| command_view(c, people)).collect::<ApiResult<_>>()?,
        changes: serde_json::from_value(row.changes.clone())?,
    })
}

pub fn device_view(d: &DeviceRow, now: DateTime<Utc>) -> ApiResult<DeviceView> {
    let state: ClaimState = parse(&d.state)?;
    Ok(DeviceView {
        id: d.id.to_string(),
        serial: d.serial.clone(),
        kind: parse(&d.kind)?,
        model: d.model.clone(),
        firmware: d.firmware.clone(),
        state,
        site_id: d.site_id.to_string(),
        apartment_id: d.apartment_id.map(|a| a.to_string()),
        claimed_at: rfc3339(d.claimed_at),
        last_seen_at: d.last_seen_at.map(rfc3339),
        online: state != ClaimState::Retired
            && d.last_seen_at.is_some_and(|t| now - t <= Duration::seconds(OFFLINE_AFTER_S)),
    })
}

pub fn resident_view(r: &ResidentRow) -> ApiResult<ResidentView> {
    Ok(ResidentView {
        id: r.id.to_string(),
        pseudonym: r.pseudonym.clone(),
        label: r.label.clone(),
        apartment_id: r.apartment_id.to_string(),
        uses_walking_aid: r.uses_walking_aid,
        fall_risk: parse(&r.fall_risk)?,
        admitted_at: rfc3339(r.admitted_at),
    })
}

pub fn zone_view(z: &ZoneRow) -> ApiResult<ZoneView> {
    Ok(ZoneView {
        id: z.id.to_string(),
        kind: z.kind.clone(),
        label: z.label.clone(),
        polygon: serde_json::from_value(z.polygon.clone())
            .map_err(|e| ApiError::internal(format!("zone {} polygon: {e}", z.id)))?,
        confirmed: z.confirmed,
    })
}

/// A map version's view; `surveys`: its apartment's room node surveys
/// (`Org::surveys` or `sensors::surveys`); `people` names who uploaded it
/// (a member's name, a robot's serial as it is).
pub fn map_view(
    m: &MapRow,
    zones: &[ZoneRow],
    surveys: &[crate::sensors::Survey],
    people: &People,
) -> ApiResult<MapVersionView> {
    Ok(MapVersionView {
        id: m.id.to_string(),
        apartment_id: m.apartment_id.to_string(),
        version: m.version as u32,
        status: parse(&m.status)?,
        source: parse(&m.source)?,
        format: m.format.clone(),
        sha256: m.sha256.clone(),
        bytes: m.bytes as u32,
        uploaded_by: people.name(&m.uploaded_by),
        created_at: rfc3339(m.created_at),
        confirmed_at: m.confirmed_at.map(rfc3339),
        zones: zones.iter().filter(|z| z.map_id == m.id).map(zone_view).collect::<ApiResult<_>>()?,
        sensors: crate::sensors::placed(m, surveys)?,
    })
}

impl Org {
    fn live_devices(&self) -> impl Iterator<Item = &DeviceRow> {
        self.devices.iter().filter(|d| d.state != "Retired")
    }

    pub fn confirmed_map(&self, apt: Uuid) -> Option<&MapRow> {
        self.maps.iter().rev().find(|m| m.apartment_id == apt && m.status == "Confirmed")
    }

    /// Apartment `apt`'s map-version check of `category` for map version `m`:
    /// its value and status. An item whose value names another version does
    /// not count for this one (`None`, `Missing`).
    pub fn version_item<T: DeserializeOwned>(&self, apt: Uuid, category: DataCategory, m: &MapRow) -> (Option<T>, ItemStatus) {
        let (category, scope) = (name(&category), apt.to_string());
        let item = self.items.iter().find(|i| i.category == category && i.scope_id == scope);
        let value = item
            .and_then(|i| serde_json::from_str::<serde_json::Value>(&i.value).ok())
            .filter(|v| crate::commissioning::names_version(v, m.id, m.version))
            .and_then(|v| serde_json::from_value::<T>(v).ok());
        let status = match (item, &value) {
            (Some(i), Some(_)) if i.signed_off_by.is_some() => ItemStatus::SignedOff,
            (Some(_), Some(_)) => ItemStatus::Collected,
            _ => ItemStatus::Missing,
        };
        (value, status)
    }

    fn draft_map(&self, apt: Uuid) -> Option<&MapRow> {
        let confirmed = self.confirmed_map(apt).map_or(0, |m| m.version);
        self.maps.iter().rev().find(|m| m.apartment_id == apt && m.status == "Draft" && m.version > confirmed)
    }

    pub fn resident_of(&self, apt: Uuid) -> Option<&ResidentRow> {
        self.residents.iter().find(|r| r.apartment_id == apt)
    }

    /// The scope ids an apartment's commissioning items are kept under.
    pub fn scopes(&self, apt: &AptRow) -> crate::commissioning::ApartmentScopes {
        let mine: Vec<&DeviceRow> = self.live_devices().filter(|d| d.apartment_id == Some(apt.id)).collect();
        let gateways = self.live_devices().filter(|d| d.site_id == apt.site_id && d.kind == "Gateway");
        crate::commissioning::ApartmentScopes {
            site: apt.site_id.to_string(),
            apartment: apt.id.to_string(),
            resident: self.resident_of(apt.id).map(|r| r.id.to_string()),
            room_nodes: mine.iter().filter(|d| d.kind == "RoomNode").map(|d| d.id.to_string()).collect(),
            devices: mine.iter().map(|d| d.id.to_string()).chain(gateways.map(|d| d.id.to_string())).collect(),
        }
    }

    /// The surveys of the apartment's live room nodes, by serial (as `sensors::surveys`).
    pub fn surveys(&self, apt: Uuid) -> ApiResult<Vec<crate::sensors::Survey>> {
        let category = name(&DataCategory::SensorPlacement);
        let mut nodes: Vec<&DeviceRow> = self.live_devices().filter(|d| d.apartment_id == Some(apt) && d.kind == "RoomNode").collect();
        nodes.sort_by(|a, b| a.serial.cmp(&b.serial));
        nodes
            .iter()
            .filter_map(|d| {
                let id = d.id.to_string();
                self.items.iter().find(|i| i.category == category && i.scope_id == id).map(|i| crate::sensors::survey(&d.serial, &i.value))
            })
            .collect()
    }

    pub fn blockers(&self, apt: &AptRow) -> Vec<DataCategory> {
        crate::commissioning::blockers(&self.items, &self.scopes(apt))
    }

    /// Onboarding status from the stored facts (see `ApartmentStatus`).
    pub fn status(&self, apt: Uuid) -> ApartmentStatus {
        let has = |kind: &str| self.live_devices().any(|d| d.apartment_id == Some(apt) && d.kind == kind);
        if self.confirmed_map(apt).is_some() && self.resident_of(apt).is_some() && has("RoomNode") {
            match self.apartments.iter().find(|a| a.id == apt) {
                Some(a) if self.blockers(a).is_empty() => ApartmentStatus::Live,
                _ => ApartmentStatus::Commissioning,
            }
        } else if self.draft_map(apt).is_some() {
            ApartmentStatus::Review
        } else if has("Robot") {
            ApartmentStatus::Mapping
        } else {
            ApartmentStatus::Setup
        }
    }

    pub fn apartment(&self, id: Uuid) -> ApiResult<&AptRow> {
        self.apartments.iter().find(|a| a.id == id).ok_or_else(|| ApiError::not_found("apartment"))
    }

    pub fn apartment_view(&self, a: &AptRow) -> ApiResult<ApartmentView> {
        let zones = &self.zones;
        let surveys = self.surveys(a.id)?;
        Ok(ApartmentView {
            id: a.id.to_string(),
            site_id: a.site_id.to_string(),
            unit_id: a.unit_id.to_string(),
            label: a.label.clone(),
            site_model_id: a.site_model_id.clone(),
            status: self.status(a.id),
            resident: self.resident_of(a.id).map(resident_view).transpose()?,
            devices: self
                .devices
                .iter()
                .filter(|d| d.apartment_id == Some(a.id))
                .map(|d| device_view(d, self.now))
                .collect::<ApiResult<_>>()?,
            map: self.confirmed_map(a.id).map(|m| map_view(m, zones, &surveys, &self.people)).transpose()?,
            draft_map: self.draft_map(a.id).map(|m| map_view(m, zones, &surveys, &self.people)).transpose()?,
            last_state: self
                .last_states
                .get(&a.id)
                .map(|e| -> ApiResult<StateView> {
                    Ok(StateView {
                        state: parse(e.state.as_deref().expect("selected non-null"))?,
                        device_t: MonoS::new(e.device_t.unwrap_or(0.0)),
                        at: rfc3339(e.at),
                    })
                })
                .transpose()?,
            robot: self.robots.iter().find(|r| r.apartment_id == Some(a.id)).map(robot_view).transpose()?,
            blockers: self.blockers(a),
            open_alarm: self
                .open_alarms
                .iter()
                .find(|(al, _)| al.apartment_id == a.id)
                .map(|(al, ev)| alarm_view(al, ev, &self.people))
                .transpose()?,
        })
    }

    pub fn counts(&self, site: Option<Uuid>) -> Counts {
        let in_site = |s: Uuid| site.is_none_or(|x| x == s);
        let apts: Vec<&AptRow> = self.apartments.iter().filter(|a| in_site(a.site_id)).collect();
        let devices: Vec<&DeviceRow> = self.live_devices().filter(|d| in_site(d.site_id)).collect();
        Counts {
            sites: self.sites.iter().filter(|s| in_site(s.id)).count() as u32,
            apartments: apts.len() as u32,
            apartments_live: apts.iter().filter(|a| self.status(a.id) == ApartmentStatus::Live).count() as u32,
            residents: apts.iter().filter(|a| self.resident_of(a.id).is_some()).count() as u32,
            devices: devices.len() as u32,
            devices_online: devices
                .iter()
                .filter(|d| d.last_seen_at.is_some_and(|t| self.now - t <= Duration::seconds(OFFLINE_AFTER_S)))
                .count() as u32,
            open_alarms: self.open_alarms.iter().filter(|(a, _)| in_site(a.site_id)).count() as u32,
        }
    }

    pub fn site_view(&self, s: &SiteRow) -> ApiResult<SiteView> {
        Ok(SiteView {
            id: s.id.to_string(),
            name: s.name.clone(),
            timezone: s.timezone.clone(),
            address: s.address.clone(),
            counts: self.counts(Some(s.id)),
            units: self
                .units
                .iter()
                .filter(|u| u.site_id == s.id)
                .map(|u| -> ApiResult<UnitView> {
                    Ok(UnitView {
                        id: u.id.to_string(),
                        name: u.name.clone(),
                        apartments: self
                            .apartments
                            .iter()
                            .filter(|a| a.unit_id == u.id)
                            .map(|a| self.apartment_view(a))
                            .collect::<ApiResult<_>>()?,
                    })
                })
                .collect::<ApiResult<_>>()?,
        })
    }

    pub fn site(&self, id: Uuid) -> ApiResult<&SiteRow> {
        self.sites.iter().find(|s| s.id == id).ok_or_else(|| ApiError::not_found("site"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fall raised at t = 10 s, with the robot's responses `(t, kind)` recorded on it.
    fn fall_with(responses: &[(f64, EventKind)]) -> AlarmEpisode {
        let raise = EpisodeRaise { t: MonoS::new(10.0), kind: EventKind::Fall, severity: Severity::Alarm };
        AlarmEpisode {
            id: 1,
            boot: 1,
            boot_nonce: 7,
            apartment_id: "apt".into(),
            resident_id: "res".into(),
            source: "VRN-D0001".into(),
            opened_t: MonoS::new(10.0),
            raised: vec![raise],
            headlines: vec![raise],
            acknowledged_t: None,
            acknowledged_by: None,
            arrived_t: None,
            arrived_by: None,
            escalated_t: None,
            resolved_t: None,
            resolved_by: None,
            resolution: None,
            responses: responses
                .iter()
                .map(|&(t, kind)| EpisodeResponse { t: MonoS::new(t), kind, source: "VRB-0001".into() })
                .collect(),
            refused: vec![],
            post_fall: None,
            applied_commands: vec![],
        }
    }

    /// N-62: the staff app's resolve form follows `fell`, which is read off
    /// the episode's raises, not its headline: an episode recorded under the
    /// earlier headline rule (a walking-without-aid call, acknowledged, then a
    /// fall that did not take the headline) still says it fell.
    #[test]
    fn an_alarm_says_it_fell_from_its_raises_whatever_its_headline() {
        let view = |raised: &[EventKind]| {
            let mut e = fall_with(&[]);
            e.raised = raised
                .iter()
                .enumerate()
                .map(|(i, &kind)| EpisodeRaise { t: MonoS::new(10.0 + i as f64), kind, severity: Severity::Alarm }) // an integer, not an f32 time
                .collect();
            e.headlines = vec![e.raised[0]];
            e.acknowledged_t = Some(MonoS::new(10.5));
            let row = EpisodeRow {
                id: Uuid::nil(),
                site_id: Uuid::nil(),
                apartment_id: Uuid::nil(),
                resident_id: None,
                source: e.source.clone(),
                record: serde_json::to_value(&e).unwrap(),
                t0_ms: 0,
                changes: serde_json::json!([]),
            };
            alarm_view(&row, &[], &People(HashMap::new())).unwrap()
        };
        let a = view(&[EventKind::WalkingWithoutAid, EventKind::Fall]);
        assert_eq!((a.headline_kind, a.fell), (EventKind::WalkingWithoutAid, true));
        let b = view(&[EventKind::WalkingWithoutAid]);
        assert_eq!((b.headline_kind, b.fell), (EventKind::WalkingWithoutAid, false));
        assert!(view(&[EventKind::Fall]).fell);
    }

    #[test]
    fn a_robot_that_stood_down_is_no_longer_on_its_way() {
        use EventKind as K;
        let stage = |r: &[(f64, EventKind)]| stage_of(&fall_with(r)).unwrap();
        assert_eq!(stage(&[(12.0, K::RobotDispatched)]), AlarmStage::RobotOnWay);
        assert_eq!(stage(&[(12.0, K::RobotDispatched), (20.0, K::RobotStoodDown)]), AlarmStage::Raised);
        assert_eq!(
            stage(&[(12.0, K::RobotDispatched), (20.0, K::RobotStoodDown), (30.0, K::RobotDispatched)]),
            AlarmStage::RobotOnWay,
            "dispatched again"
        );
        // A stand-down before this headline does not count against a dispatch after it.
        assert_eq!(stage(&[(5.0, K::RobotStoodDown), (12.0, K::RobotDispatched)]), AlarmStage::RobotOnWay);
        // A robot that arrived is present, whatever came after its dispatch.
        assert_eq!(
            stage(&[(12.0, K::RobotDispatched), (15.0, K::RobotArrived), (20.0, K::RobotStoodDown)]),
            AlarmStage::RobotPresent
        );
    }
}
