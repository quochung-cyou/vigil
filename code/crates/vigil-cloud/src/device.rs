//! The device protocol: bootstrap with the factory identity, then the
//! site's gateway sends the product's outputs with its credential.
//!
//! Only the gateway talks to the cloud (the room nodes and robots have no
//! internet route); each uplink message names the device that produced it,
//! which must belong to the gateway's site.

use crate::clock::rfc3339;
use crate::db::{audit, tenant_tx, Tx};
use crate::error::{ApiError, ApiResult};
use crate::ids::{digest_eq, secret_token, sha256, sha256_hex};
use crate::views::{alarm_view, device_view, episodes_where, event_view, map_view, name, parse, DeviceRow, EvRow, MapRow, People, ZoneRow, EVENT_COLUMNS, MAP_COLUMNS};
use crate::AppState;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::Json;
use chrono::{DateTime, TimeZone, Utc};
use serde::Deserialize;
use sqlx::Row;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;
use vigil_contract::*;
use vigil_core::state::PersonState;

/// Largest map document accepted: the site-map bound of the gateway link
/// (vigil-nodes wire.rs MAX_FRAME, 8 MiB).
pub const MAX_MAP_BYTES: usize = 8 << 20;
/// Messages per uplink batch [D].
pub const MAX_BATCH: usize = 10_000;

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok().map(str::trim)
}

fn scheme<'a>(headers: &'a HeaderMap, scheme: &str) -> Option<&'a str> {
    header(headers, "authorization")?.strip_prefix(scheme)?.strip_prefix(' ').map(str::trim)
}

/// `POST /device/v1/bootstrap`: `X-Vigil-Serial` + `Authorization: Factory <secret>`.
pub async fn bootstrap(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<BootstrapReply>> {
    let serial = header(&headers, "x-vigil-serial").ok_or_else(|| ApiError::unauthorized("X-Vigil-Serial missing"))?;
    let secret = scheme(&headers, "Factory").ok_or_else(|| ApiError::unauthorized("factory identity missing"))?;
    let row = sqlx::query("select factory_secret_sha256, tenant_id, device_id, kind from device_registry where serial = $1")
        .bind(serial)
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| ApiError::unauthorized("unknown device"))?;
    let stored: Vec<u8> = row.get("factory_secret_sha256");
    if !digest_eq(&stored, &sha256(secret.as_bytes())) {
        return Err(ApiError::unauthorized("unknown device"));
    }
    let (Some(tenant), Some(device)) = (row.get::<Option<Uuid>, _>("tenant_id"), row.get::<Option<Uuid>, _>("device_id"))
    else {
        return Ok(Json(BootstrapReply {
            status: BootstrapStatus::Unclaimed,
            credential: None,
            tenant_id: None,
            site_id: None,
            site_devices: Vec::new(),
        }));
    };
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, tenant).await?;
    let d = sqlx::query("select site_id, state, kind from devices where id = $1")
        .bind(device)
        .fetch_one(&mut *tx)
        .await?;
    if d.get::<String, _>("state") == "Retired" {
        return Ok(Json(BootstrapReply {
            status: BootstrapStatus::Retired,
            credential: None,
            tenant_id: None,
            site_id: None,
            site_devices: Vec::new(),
        }));
    }
    let site: Uuid = d.get("site_id");
    let credential = secret_token();
    sqlx::query("update device_registry set credential_sha256 = $1, credential_issued_at = $2 where serial = $3")
        .bind(&sha256(credential.as_bytes())[..])
        .bind(now)
        .bind(serial)
        .execute(&mut *tx)
        .await?;
    let site_devices = if d.get::<String, _>("kind") == "Gateway" {
        sqlx::query("select serial, kind, apartment_id from devices where site_id = $1 and state <> 'Retired' order by serial")
            .bind(site)
            .fetch_all(&mut *tx)
            .await?
            .iter()
            .map(|r| {
                Ok(SiteDevice {
                    serial: r.get("serial"),
                    kind: parse(r.get::<String, _>("kind").as_str())?,
                    apartment_id: r.get::<Option<Uuid>, _>("apartment_id").map(|a| a.to_string()),
                })
            })
            .collect::<ApiResult<_>>()?
    } else {
        Vec::new()
    };
    audit(&mut tx, tenant, now, &format!("device:{serial}"), "device.bootstrap", serial).await?;
    if d.get::<String, _>("kind") == "Gateway" {
        // Network and security: the site's one outbound path, now holding a credential (an admin signs it off).
        let value = serde_json::json!({
            "gateway": serial,
            "credentialIssuedAt": rfc3339(now),
            "uplink": "HTTPS to the cloud's device API; room nodes and robots have no internet route",
            "siteDevices": site_devices.len(),
        });
        crate::commissioning::upsert(
            &mut tx, state.ids.uuid(), tenant, site, DataCategory::NetworkSecurity, &site.to_string(), &value,
            &format!("device:{serial}"), None, now,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(Json(BootstrapReply {
        status: BootstrapStatus::Claimed,
        credential: Some(credential),
        tenant_id: Some(tenant.to_string()),
        site_id: Some(site.to_string()),
        site_devices,
    }))
}

/// The device behind `Authorization: Device <credential>`: (tenant, device id).
async fn credential(state: &AppState, headers: &HeaderMap) -> ApiResult<(Uuid, Uuid)> {
    let cred = scheme(headers, "Device").ok_or_else(|| ApiError::unauthorized("device credential missing"))?;
    let row = sqlx::query("select tenant_id, device_id, credential_sha256 from device_registry where credential_sha256 = $1")
        .bind(&sha256(cred.as_bytes())[..])
        .fetch_optional(&state.pool)
        .await?
        .ok_or_else(|| ApiError::unauthorized("unknown or revoked credential"))?;
    let stored: Vec<u8> = row.get("credential_sha256");
    if !digest_eq(&stored, &sha256(cred.as_bytes())) {
        return Err(ApiError::unauthorized("unknown or revoked credential"));
    }
    Ok((row.get("tenant_id"), row.get("device_id")))
}

#[derive(sqlx::FromRow, Clone, Debug)]
struct SiteDeviceRow {
    id: Uuid,
    serial: String,
    kind: String,
    site_id: Uuid,
    apartment_id: Option<Uuid>,
    state: String,
    last_seq: i64,
    last_seen_at: Option<DateTime<Utc>>,
    firmware: Option<String>,
    os: Option<String>,
}

/// The authenticated device and its site's devices by serial.
async fn site_of(tx: &mut Tx, device: Uuid) -> ApiResult<(SiteDeviceRow, HashMap<String, SiteDeviceRow>)> {
    let cols = "id, serial, kind, site_id, apartment_id, state, last_seq, last_seen_at, firmware, os";
    let me = sqlx::query_as::<_, SiteDeviceRow>(&format!("select {cols} from devices where id = $1"))
        .bind(device)
        .fetch_one(&mut **tx)
        .await?;
    if me.state == "Retired" {
        return Err(ApiError::forbidden("this device is retired"));
    }
    let site = sqlx::query_as::<_, SiteDeviceRow>(&format!(
        "select {cols} from devices where site_id = $1 and state <> 'Retired' for update"
    ))
    .bind(me.site_id)
    .fetch_all(&mut **tx)
    .await?;
    Ok((me, site.into_iter().map(|d| (d.serial.clone(), d)).collect()))
}

/// Store one care event a device reported for `apartment`.
#[allow(clippy::too_many_arguments)]
async fn ingest_event(
    state: &AppState,
    tx: &mut Tx,
    tenant: Uuid,
    site: Uuid,
    apartment: Uuid,
    source: &str,
    kind: EventKind,
    severity: Severity,
    message: &str,
    person_state: Option<PersonState>,
    device_t: MonoS,
    at: DateTime<Utc>,
) -> ApiResult<EvRow> {
    Ok(sqlx::query_as::<_, EvRow>(&format!(
        "insert into events (tenant_id, site_id, apartment_id, resident_id, source, kind, severity, message, state, device_t, at, \
         received_at) values ($1, $2, $3, (select id from residents where apartment_id = $3 and discharged_at is null), \
         $4, $5, $6, $7, $8, $9, $10, $11) returning {EVENT_COLUMNS}"
    ))
    .bind(tenant)
    .bind(site)
    .bind(apartment)
    .bind(source)
    .bind(name(&kind))
    .bind(name(&severity))
    .bind(message)
    .bind(person_state.map(|s| name(&s)))
    .bind(device_t.secs())
    .bind(at)
    .bind(state.clock.now())
    .fetch_one(&mut **tx)
    .await?)
}

/// The episode's view with its commands, for the live stream and the API.
pub async fn alarm_of(tx: &mut Tx, episode: Uuid, people: &People) -> ApiResult<(Option<Uuid>, AlarmView)> {
    let (row, commands) = episodes_where(tx, &format!("id = '{episode}'"))
        .await?
        .pop()
        .ok_or_else(|| ApiError::not_found("alarm"))?;
    Ok((row.resident_id, alarm_view(&row, &commands, people)?))
}

/// Applied staff actions are recorded on the room node's episode, not reported as events.
const STAFF_KINDS: [EventKind; 3] = [EventKind::StaffAcknowledged, EventKind::StaffArrived, EventKind::Resolved];

fn unix_ms(ms: i64) -> ApiResult<DateTime<Utc>> {
    Utc.timestamp_millis_opt(ms).single().ok_or_else(|| ApiError::bad_request(format!("atUnixMs {ms} out of range")))
}

/// Why the cloud refuses a message from `src`, if it does. Decided from the
/// device and the message alone (`admitted`: the site's apartments with a
/// resident admitted), before anything is written, so a refused message
/// leaves nothing behind.
fn refusal(m: &Uplink, src: &SiteDeviceRow, admitted: &HashSet<Uuid>) -> Option<(RejectionCode, String)> {
    use RejectionCode::{Invalid, WrongKind};
    match &m.body {
        UplinkBody::Event { kind, .. } if STAFF_KINDS.contains(kind) => {
            return Some((WrongKind, format!("{kind:?} comes from staff, not devices")));
        }
        UplinkBody::Episode { .. } | UplinkBody::CommandResult { .. } | UplinkBody::StatusCard { .. } | UplinkBody::NightReport { .. }
            if src.kind != "RoomNode" =>
        {
            return Some((WrongKind, format!("{} is not a room node", m.source)));
        }
        UplinkBody::Robot { .. } if src.kind != "Robot" => return Some((WrongKind, format!("{} is not a robot", m.source))),
        _ => {}
    }
    if !m.device_t.secs().is_finite() {
        return Some((Invalid, "deviceT must be finite".into()));
    }
    if let Err(e) = unix_ms(m.at_unix_ms) {
        return Some((Invalid, e.message));
    }
    let in_apartment = !matches!(m.body, UplinkBody::Heartbeat { .. } | UplinkBody::Robot { .. } | UplinkBody::CommandResult { .. });
    if in_apartment && src.apartment_id.is_none() {
        return Some((Invalid, format!("{} has no apartment", m.source)));
    }
    let invalid = |why: &str| Some((Invalid, why.to_string()));
    match &m.body {
        UplinkBody::Breathing { rate_bpm, quality, distance_m }
            if !(rate_bpm.is_finite() && quality.is_finite() && distance_m.is_finite()) =>
        {
            invalid("breathing values must be finite")
        }
        UplinkBody::Episode { episode } => crate::episodes::check(episode).err().map(|e| (Invalid, e.message)),
        UplinkBody::NightReport { summary, timeline } => match crate::insights::night_refusal(summary, timeline) {
            Some(why) => invalid(why),
            None if !src.apartment_id.is_some_and(|a| admitted.contains(&a)) => {
                invalid("a night report for an apartment with no resident admitted")
            }
            None => None,
        },
        _ => None,
    }
}

/// The site's apartments with a resident admitted.
async fn admitted_apartments(tx: &mut Tx, site: Uuid) -> ApiResult<HashSet<Uuid>> {
    let rows: Vec<Uuid> = sqlx::query_scalar(
        "select r.apartment_id from residents r join apartments a on a.id = r.apartment_id \
         where a.site_id = $1 and r.discharged_at is null",
    )
    .bind(site)
    .fetch_all(&mut **tx)
    .await?;
    Ok(rows.into_iter().collect())
}

/// `POST /device/v1/uplink`.
pub async fn uplink(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(batch): Json<UplinkBatch>,
) -> ApiResult<Json<UplinkAck>> {
    if batch.messages.len() > MAX_BATCH {
        return Err(ApiError::bad_request(format!("at most {MAX_BATCH} messages per batch")));
    }
    let (tenant, device) = credential(&state, &headers).await?;
    let now = state.clock.now();
    let mut tx = tenant_tx(&state.pool, tenant).await?;
    let (me, mut site) = site_of(&mut tx, device).await?;
    let mut live: Vec<(Option<Uuid>, LiveMessage)> = Vec::new();
    // Names for the views this batch produces, loaded once per batch.
    let people = People::load(&mut tx).await?;
    let admitted = if batch.messages.iter().any(|m| matches!(m.body, UplinkBody::NightReport { .. })) {
        admitted_apartments(&mut tx, me.site_id).await?
    } else {
        HashSet::new()
    };
    let (mut accepted, mut duplicates, mut rejected) = (0u32, 0u32, Vec::new());
    for m in &batch.messages {
        let refuse = |code, reason| UplinkRejection { source: m.source.clone(), seq: m.seq, code, reason };
        let Some(src) = site.get_mut(&m.source) else {
            rejected.push(refuse(RejectionCode::UnknownSource, format!("{} is not a device of this site", m.source)));
            continue;
        };
        if m.seq == 0 || m.seq > i64::MAX as u64 {
            rejected.push(refuse(RejectionCode::Invalid, "seq starts at 1".into()));
            continue;
        }
        if m.seq as i64 <= src.last_seq {
            duplicates += 1;
            continue;
        }
        // A refused message does not consume its seq: last_seq is left as it was.
        if let Some((code, reason)) = refusal(m, src, &admitted) {
            rejected.push(refuse(code, reason));
            continue;
        }
        src.last_seq = m.seq as i64;
        // A gateway clock ahead of the cloud's is clamped to the cloud's.
        let at = unix_ms(m.at_unix_ms)?.min(now);
        src.last_seen_at = Some(src.last_seen_at.map_or(at, |t| t.max(at)));
        let apartment = src.apartment_id;
        // `refusal` has refused every message that needs an apartment and has none.
        let need_apartment = || apartment.ok_or_else(|| ApiError::internal(format!("{} has no apartment", m.source)));
        match &m.body {
            UplinkBody::Event { kind, severity, message, state: person } => {
                let apt = need_apartment()?;
                let (site_id, serial) = (src.site_id, src.serial.clone());
                let event =
                    ingest_event(&state, &mut tx, tenant, site_id, apt, &serial, *kind, *severity, message, *person, m.device_t, at)
                        .await?;
                live.push((event.resident_id, LiveMessage::Event { event: event_view(&event)? }));
            }
            UplinkBody::Episode { episode } => {
                let apt = need_apartment()?;
                let (site_id, serial) = (src.site_id, src.serial.clone());
                let row =
                    crate::episodes::store(&state, &mut tx, tenant, site_id, apt, &serial, episode, m.device_t, at).await?;
                let (resident, alarm) = alarm_of(&mut tx, row.id, &people).await?;
                live.push((resident, LiveMessage::Alarm { alarm }));
            }
            UplinkBody::CommandResult { id, seq, outcome } => {
                if let Some(episode) = crate::episodes::answer(&mut tx, src.id, id, *seq, outcome, at).await? {
                    let (resident, alarm) = alarm_of(&mut tx, episode, &people).await?;
                    live.push((resident, LiveMessage::Alarm { alarm }));
                }
            }
            UplinkBody::Breathing { rate_bpm, quality, distance_m } => {
                let apt = need_apartment()?;
                sqlx::query(
                    "insert into breathing (tenant_id, apartment_id, device_id, device_t, at, rate_bpm, quality, distance_m) \
                     values ($1, $2, $3, $4, $5, $6, $7, $8)",
                )
                .bind(tenant)
                .bind(apt)
                .bind(src.id)
                .bind(m.device_t.secs())
                .bind(at)
                .bind(rate_bpm)
                .bind(quality)
                .bind(distance_m)
                .execute(&mut *tx)
                .await?;
                let resident: Option<Uuid> =
                    sqlx::query_scalar("select id from residents where apartment_id = $1 and discharged_at is null")
                        .bind(apt)
                        .fetch_optional(&mut *tx)
                        .await?;
                live.push((
                    resident,
                    LiveMessage::Breathing {
                        apartment_id: apt.to_string(),
                        point: BreathingPoint {
                            device_t: m.device_t,
                            at: rfc3339(at),
                            source: src.serial.clone(),
                            rate_bpm: *rate_bpm,
                            quality: *quality,
                        },
                    },
                ));
            }
            UplinkBody::Robot { mode, light, towing, shutter_open, battery_pct } => {
                sqlx::query(
                    "insert into robot_status (tenant_id, device_id, device_t, at, mode, light, towing, shutter_open, battery_pct) \
                     values ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
                )
                .bind(tenant)
                .bind(src.id)
                .bind(m.device_t.secs())
                .bind(at)
                .bind(name(mode))
                .bind(name(light))
                .bind(towing)
                .bind(shutter_open)
                .bind(battery_pct)
                .execute(&mut *tx)
                .await?;
            }
            UplinkBody::Heartbeat { firmware, os, .. } => {
                src.firmware = Some(firmware.clone());
                src.os = Some(os.clone());
            }
            UplinkBody::StatusCard { card } => {
                let apt = need_apartment()?;
                let resident: Option<Uuid> =
                    sqlx::query_scalar("select id from residents where apartment_id = $1 and discharged_at is null")
                        .bind(apt)
                        .fetch_optional(&mut *tx)
                        .await?;
                let card = crate::insights::store_status(&mut tx, tenant, apt, resident, card.clone(), at).await?;
                live.push((resident, LiveMessage::Status { card }));
            }
            UplinkBody::NightReport { summary, timeline } => {
                let apt = need_apartment()?;
                let resident: Uuid =
                    sqlx::query_scalar("select id from residents where apartment_id = $1 and discharged_at is null")
                        .bind(apt)
                        .fetch_optional(&mut *tx)
                        .await?
                        .ok_or_else(|| ApiError::internal("a night report passed refusal with no resident admitted"))?;
                let actor = format!("device:{}", src.serial);
                crate::insights::store_night(&mut tx, tenant, apt, resident, summary.clone(), timeline.clone(), at, &actor).await?;
            }
        }
        accepted += 1;
    }
    let mut changed: Vec<Uuid> = Vec::new();
    for d in site.values() {
        let r = sqlx::query(
            "update devices set last_seq = $1, last_seen_at = $2, firmware = $3, os = $4, \
             state = case when state = 'Claimed' and $2 is not null then 'Active' else state end \
             where id = $5 and (last_seq, last_seen_at, firmware, os) is distinct from ($1, $2, $3, $4) returning id",
        )
        .bind(d.last_seq)
        .bind(d.last_seen_at)
        .bind(&d.firmware)
        .bind(&d.os)
        .bind(d.id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(r) = r {
            changed.push(r.get("id"));
        }
    }
    let changed_rows = if changed.is_empty() {
        Vec::new()
    } else {
        sqlx::query_as::<_, DeviceRow>(
            "select id, serial, kind, model, site_id, apartment_id, state, firmware, claimed_at, last_seen_at \
             from devices where id = any($1) order by serial",
        )
        .bind(&changed)
        .fetch_all(&mut *tx)
        .await?
    };
    for (resident, msg) in &live {
        crate::live::record(&mut tx, tenant, *resident, now, msg).await?;
    }
    for d in &changed_rows {
        crate::live::record(&mut tx, tenant, None, now, &LiveMessage::Device { device: device_view(d, now)? }).await?;
    }
    // The gateway relays the staff commands its room nodes have not answered yet.
    let commands = if me.kind == "Gateway" { crate::episodes::pending(&mut tx, me.site_id).await? } else { Vec::new() };
    tx.commit().await?;
    Ok(Json(UplinkAck { accepted, duplicates, rejected, commands }))
}

/// A zone a map document proposes: kind name, label, polygon.
pub struct DocZone {
    pub kind: String,
    pub label: String,
    pub polygon: Vec<P2>,
}

/// "BedExit" → "Bed exit".
pub fn words(kind: &str) -> String {
    let mut out = String::new();
    for (i, c) in kind.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// What the cloud keeps from a map document: the zones it proposes, and for
/// a robot's map its site registration and its own registered sensors
/// (`site_maps.registration`, `mapped_sensors`).
pub struct MapDocument {
    pub zones: Vec<DocZone>,
    pub registration: Option<SiteRegistration>,
    pub sensors: Vec<RegisteredSensor>,
}

/// Parse a map document by its format. A robot's site map proposes only
/// zones still `Proposed` or already `Confirmed` on the robot (not
/// `Rejected`).
pub fn read_map_document(format: &str, document: &str) -> ApiResult<MapDocument> {
    let zone = |z: &Zone| DocZone { kind: name(&z.kind), label: words(&name(&z.kind)), polygon: z.polygon.clone() };
    let doc = match format {
        SITE_MAP_FORMAT => {
            let m: SiteMap = serde_json::from_str(document)
                .map_err(|e| ApiError::bad_request(format!("not a {SITE_MAP_FORMAT} document: {e}")))?;
            if m.format != SITE_MAP_FORMAT {
                return Err(ApiError::bad_request(format!("the document says it is {:?}", m.format)));
            }
            MapDocument {
                zones: m.zones.iter().filter(|p| p.status != ProposalStatus::Rejected).map(|p| zone(&p.zone)).collect(),
                registration: m.registration,
                sensors: m.sensors,
            }
        }
        FLOOR_PLAN_FORMAT => {
            let l: Layout = serde_json::from_str(document)
                .map_err(|e| ApiError::bad_request(format!("not a {FLOOR_PLAN_FORMAT} document: {e}")))?;
            if l.rooms.is_empty() || l.walls.is_empty() {
                return Err(ApiError::bad_request("a floor plan needs rooms and walls"));
            }
            MapDocument { zones: l.zones.iter().map(zone).collect(), registration: None, sensors: Vec::new() }
        }
        other => {
            return Err(ApiError::bad_request(format!(
                "map format {other:?}: expected {SITE_MAP_FORMAT} or {FLOOR_PLAN_FORMAT}"
            )))
        }
    };
    for z in &doc.zones {
        if z.polygon.len() < 3 || z.polygon.iter().flatten().any(|v| !v.is_finite()) {
            return Err(ApiError::bad_request(format!("zone {:?}: a polygon of at least 3 finite points", z.label)));
        }
        if z.kind == name(&ZoneKind::KeepOut) {
            return Err(ApiError::bad_request(format!("zone {:?}: {}", z.label, crate::zones::KEEP_OUT_NOT_YET)));
        }
    }
    Ok(doc)
}

/// Validate and store a new map version for `apartment` (Draft), with the
/// zones its document proposes.
#[allow(clippy::too_many_arguments)]
pub async fn insert_map(
    state: &AppState,
    tx: &mut Tx,
    tenant: Uuid,
    apartment: Uuid,
    source: MapSource,
    format: &str,
    document: &str,
    uploaded_by: &str,
) -> ApiResult<MapVersionView> {
    if document.len() > MAX_MAP_BYTES {
        return Err(ApiError::bad_request(format!("map document over {MAX_MAP_BYTES} bytes")));
    }
    // Stored verbatim and served to devices again, so nothing beside the map (N-20); stored rows are read tolerantly.
    if format == SITE_MAP_FORMAT { SiteMap::parse_strict(document).map_err(ApiError::bad_request)?; }
    let doc = read_map_document(format, document)?;
    let zones = &doc.zones;
    let now = state.clock.now();
    let version: i32 = sqlx::query_scalar("select coalesce(max(version), 0) + 1 from site_maps where apartment_id = $1")
        .bind(apartment)
        .fetch_one(&mut **tx)
        .await?;
    let id = state.ids.uuid();
    let map = sqlx::query_as::<_, MapRow>(&format!(
        "insert into site_maps (id, tenant_id, apartment_id, version, status, source, format, document, sha256, bytes, \
         uploaded_by, created_at, registration, mapped_sensors) values ($1, $2, $3, $4, 'Draft', $5, $6, $7, $8, $9, $10, $11, $12, $13) \
         returning {MAP_COLUMNS}"
    ))
    .bind(id)
    .bind(tenant)
    .bind(apartment)
    .bind(version)
    .bind(name(&source))
    .bind(format)
    .bind(document)
    .bind(sha256_hex(document.as_bytes()))
    .bind(document.len() as i32)
    .bind(uploaded_by)
    .bind(now)
    .bind(doc.registration.as_ref().map(serde_json::to_value).transpose()?)
    .bind(serde_json::to_value(&doc.sensors)?)
    .fetch_one(&mut **tx)
    .await?;
    let mut rows = Vec::new();
    for (i, z) in zones.iter().enumerate() {
        let zid = state.ids.uuid();
        let row = sqlx::query_as::<_, ZoneRow>(
            "insert into zones (id, tenant_id, map_id, position, kind, label, polygon) values ($1, $2, $3, $4, $5, $6, $7) \
             returning id, map_id, kind, label, polygon, confirmed",
        )
        .bind(zid)
        .bind(tenant)
        .bind(id)
        .bind(i as i32)
        .bind(&z.kind)
        .bind(&z.label)
        .bind(serde_json::to_value(&z.polygon)?)
        .fetch_one(&mut **tx)
        .await?;
        rows.push(row);
    }
    audit(tx, tenant, now, uploaded_by, "map.upload", &format!("apartment:{apartment} v{version}")).await?;
    let people = People::load(tx).await?;
    let view = map_view(&map, &rows, &crate::sensors::surveys(tx, apartment).await?, &people)?;
    record_map(tx, tenant, apartment, &view, now).await?;
    Ok(view)
}

/// A map version arrived or was confirmed: on the feed for staff (no
/// resident on it, so families never see it).
pub async fn record_map(tx: &mut Tx, tenant: Uuid, apartment: Uuid, map: &MapVersionView, now: DateTime<Utc>) -> ApiResult<()> {
    let msg = LiveMessage::Map { apartment_id: apartment.to_string(), map: map.clone() };
    crate::live::record(tx, tenant, None, now, &msg).await?;
    Ok(())
}

/// `POST /device/v1/maps`: a robot's mapping result, through its gateway.
pub async fn upload_map(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(up): Json<MapUpload>,
) -> ApiResult<Json<MapVersionView>> {
    let (tenant, device) = credential(&state, &headers).await?;
    let mut tx = tenant_tx(&state.pool, tenant).await?;
    let (_me, site) = site_of(&mut tx, device).await?;
    let robot = site.get(&up.source).ok_or_else(|| ApiError::bad_request(format!("{} is not a device of this site", up.source)))?;
    if robot.kind != "Robot" {
        return Err(ApiError::bad_request("maps come from robots"));
    }
    let apt = robot.apartment_id.ok_or_else(|| ApiError::bad_request("the robot has no apartment"))?;
    let view = insert_map(
        &state, &mut tx, tenant, apt, MapSource::RobotMapping, SITE_MAP_FORMAT, &up.document,
        &format!("device:{}", robot.serial),
    )
    .await?;
    tx.commit().await?;
    Ok(Json(view))
}

#[derive(Deserialize)]
pub struct MapQuery {
    pub source: String,
}

/// `GET /device/v1/map?source=<serial>`: the confirmed map of that device's
/// apartment. Its zones are the version's zone rows, the ones staff
/// confirmed (`DeviceMapReply`: devices watch `map.zones`); the document is
/// returned as uploaded and still holds every zone it proposed.
pub async fn current_map(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<MapQuery>,
) -> ApiResult<Json<DeviceMapReply>> {
    let (tenant, device) = credential(&state, &headers).await?;
    let mut tx = tenant_tx(&state.pool, tenant).await?;
    let (_me, site) = site_of(&mut tx, device).await?;
    let src = site.get(&q.source).ok_or_else(|| ApiError::bad_request(format!("{} is not a device of this site", q.source)))?;
    let apt = src.apartment_id.ok_or_else(|| ApiError::bad_request("the device has no apartment"))?;
    let map = sqlx::query_as::<_, MapRow>(&format!(
        "select {MAP_COLUMNS} from site_maps where apartment_id = $1 and status = 'Confirmed' order by version desc limit 1"
    ))
    .bind(apt)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| ApiError::not_found("confirmed map"))?;
    let document: String = sqlx::query_scalar("select document from site_maps where id = $1").bind(map.id).fetch_one(&mut *tx).await?;
    let zones = sqlx::query_as::<_, ZoneRow>(
        "select id, map_id, kind, label, polygon, confirmed from zones where map_id = $1 order by position",
    )
    .bind(map.id)
    .fetch_all(&mut *tx)
    .await?;
    let surveys = crate::sensors::surveys(&mut tx, apt).await?;
    let people = People::load(&mut tx).await?;
    let sign_offs = crate::commissioning::sign_offs(&mut tx, apt, map.id, map.version).await?;
    let care_places = crate::places::for_reply(&mut tx, apt, map.id, map.version).await?;
    let reply = DeviceMapReply { map: map_view(&map, &zones, &surveys, &people)?, document, sign_offs, care_places };
    tx.commit().await?;
    Ok(Json(reply))
}
