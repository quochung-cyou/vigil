//! Commissioning: everything a real installation must supply before an
//! apartment goes live, one item per data category and scope (the audit's
//! "Real-world data a deployment must supply", docs/audit/2026-11-12/LEDGER.md).
//!
//! Items are collected from the confirmed map, from devices, from on-site
//! measurement, from staff configuration, from operation, or from the
//! product release in use. Each item records its source and the SHA-256 of
//! its value; required items need a sign-off by the role the catalogue
//! names, and an apartment is `Live` only once all of its required items
//! are signed off. Every write goes to the audit log.

use crate::clock::rfc3339;
use crate::db::{audit, Tx};
use crate::error::{ApiError, ApiResult};
use crate::ids::sha256_hex;
use crate::views::{name, parse};
use chrono::{DateTime, Utc};
use uuid::Uuid;
use vigil_contract::*;

fn spec(
    category: DataCategory,
    title: &str,
    scope: CategoryScope,
    collected_by: CollectedBy,
    required_for_live: bool,
    sign_off: MemberRole,
    demo_hard_codes: &str,
) -> CategorySpec {
    CategorySpec {
        category,
        title: title.into(),
        scope,
        collected_by,
        required_for_live,
        sign_off,
        demo_hard_codes: demo_hard_codes.into(),
        retired: false,
    }
}

/// A retired category: still in the catalogue so stored items read, never
/// required, offered, recorded or signed off (`CategorySpec::retired`).
fn retired(s: CategorySpec) -> CategorySpec {
    CategorySpec { required_for_live: false, retired: true, ..s }
}

/// The catalogue: one entry per audit row, with how it is collected, whether
/// going live needs it, and who signs it off [D].
pub fn catalogue() -> Vec<CategorySpec> {
    use CategoryScope::*;
    use CollectedBy::*;
    use DataCategory as C;
    use MemberRole::{Admin, Nurse};
    vec![
        spec(C::BuildingLayout, "Building and room layout", Apartment, Map, true, Admin, "one apartment layout reused 8 times (vigil-world apartment.rs, vigil-wing layout.rs)"),
        spec(C::Furniture, "Furniture positions and heights", Apartment, Map, true, Admin, "bed, armchair, wardrobe, walker start (apartment.rs:142ff)"),
        spec(C::Zones, "Care zones", Apartment, Map, true, Nurse, "BedExit, BathroomDoor, ApartmentExit polygons (vigil-world apartment.rs build; an ApartmentExit zone per door out, vigil-perception exit_zones)"),
        spec(C::CarePlaces, "Care places (dock, bedside aid place, wait point)", Apartment, Map, true, Admin, "one apartment's places reused 8 times, placed in the wing and entered through the commissioning route (vigil-world apartment.rs places_of, vigil-wing layout.rs care_places)"),
        spec(C::CommonAreas, "Common areas (nurse station, lounge)", Site, Map, false, Admin, "vigil-wing layout.rs:636-638"),
        spec(C::RobotMap, "Robot navigation map", Apartment, Map, true, Admin, "the confirmed floor plan's grid, no SLAM (vigil-mapping floor_plan.rs grid, through vigil-nodes commissioned.rs from_reply)"),
        spec(C::SensorPlacement, "Sensor placement, surveyed per room", Device, Measurement, true, Admin, "one camera and radar mount for every room (devices.rs)"),
        spec(C::CameraCalibration, "Camera calibration", Device, Measurement, true, Admin, "nominal fisheye, zero install error (camera.rs, calib.rs)"),
        spec(C::SensorRadiometry, "Camera night-image check", Device, Measurement, true, Admin, "QE, read noise, full well [DS pending] (sensor.rs:67-91)"),
        spec(C::IrIllumination, "IR illumination and ambient light", Apartment, Measurement, false, Admin, "4x SFH 4715AS, moonlight 1e-3 W/m2 (sources.rs)"),
        spec(C::SurfaceProperties, "Surface properties (NIR, RF, floor)", Apartment, Measurement, false, Admin, "NIR reflectances, RCS, friction (scene.rs, radar_link.rs)"),
        spec(C::RadarConfiguration, "Radar configuration", Device, DeviceReport, true, Admin, "P3, HWAAS 32, 0.3-2.6 m (vigil-core radar.rs)"),
        spec(C::ResidentProfile, "Resident profile (care plan)", Resident, Configuration, true, Nurse, "8 hard-coded profiles (vigil-day residents.rs)"),
        spec(C::ResidentPhysiology, "Resident stature and baselines", Resident, Configuration, false, Nurse, "stature 1.70 m for everyone (mannequin.rs)"),
        spec(C::DailyRoutines, "Daily routines", Resident, Operation, false, Nurse, "scripted day and night (vigil-day schedule)"),
        spec(C::StaffRoster, "Staff roster and shifts", Site, Configuration, true, Admin, "two night carers, Mai and Jonas (vigil-wing staff.rs)"),
        spec(C::StaffResponse, "Staff response times", Site, Operation, false, Admin, "ack 18 s, walk 1.1 m/s, kneel 3 s (staff.rs)"),
        spec(C::DispatchPolicy, "Dispatch policy and call routing", Site, Configuration, true, Admin, "every Alarm, LongBathroomStay, nearest free worker, escalation after 120 s (the demo home's file, vigil-world demo_home.json)"),
        spec(C::StaffApp, "Staff app enrolment", Site, Configuration, true, Admin, "simulator fires staff-app events on proximity (C-26)"),
        spec(C::AlarmThresholds, "Alarm thresholds, signed off clinically", Resident, Configuration, true, Nurse, "night 21-07, debounce 0.5 s, aid 1.0 m, bathroom 10 min, resident 6's wander risk and night bed-exit call (the demo home's file, vigil-world demo_home.json)"),
        spec(C::PerceptionThresholds, "Perception thresholds", CategoryScope::Release, CollectedBy::Release, false, Admin, "confirm 5 frames, tracker gates (vigil-perception state.rs)"),
        spec(C::PerceptionModel, "Perception model and site acceptance test", CategoryScope::Release, CollectedBy::Release, true, Admin, "synthetic-only model (perception/models)"),
        spec(C::RiskObjective, "Risk analysis (ISO 14971)", CategoryScope::Release, CollectedBy::Release, false, Admin, "10 x missed fall + 3 x missed bed exit + 1 x false event (validation.rs)"),
        spec(C::DeviceIds, "Device identities", Device, DeviceReport, true, Admin, "ceiling-node-1 reused in every room (devices.rs)"),
        spec(C::NetworkSecurity, "Network and security", Site, DeviceReport, true, Admin, "plaintext TCP gateway on 0.0.0.0:7701 (names.rs)"),
        spec(C::ProcessScheduling, "Process scheduling on the devices", Device, DeviceReport, false, Admin, "all nodes priority 10 round-robin (hil.sh)"),
        spec(C::RobotLimits, "Robot limits and site physics", Device, DeviceReport, false, Admin, "0.6/1.0 m/s, braking 1.0 m/s2 (separation.rs)"),
        spec(C::RobotProgramme, "Robot programme", Apartment, Configuration, false, Nurse, "rounds at 10:30 and 15:30 (vigil-day robot.rs)"),
        spec(C::ClockTimezone, "Clock, date and time zone", Site, Configuration, true, Admin, "seconds after local midnight, no date or zone (world.rs:76)"),
        spec(C::Consent, "Consent and privacy", Resident, Configuration, true, Nurse, "no consent flow; IR video by default (CameraPov.tsx:78)"),
        spec(C::FloorReflectance, "Floor reflectance for the robot's cliff sensors", Apartment, Measurement, true, Admin, "floors not measured; the cliff ToF sensors need NIR reflectance >= 0.16 at 940 nm (hardware/robot/SAFETY_CHECKS.md)"),
        // Retired 2026-11-15: robot walker delivery is descoped (SIM-PHYS's bed-edge check of the last
        // hitch variant failed), so installers fit no hitch. Kept so items stored before still read.
        retired(spec(C::WalkerHitch, "Walking aid hitch fitted (retired)", Resident, Configuration, false, Admin, "retired 2026-11-15: the robot no longer brings walking aids, so no hitch is fitted")),
        // Sources: ledger N-22 (docs/audit/2026-11-12/ROUTING.md) and docs/CLOUD.md's "Exits confirmed"
        // definition. Checked on site against the confirmed map (crate::exits); signed off clinically, as Zones.
        spec(C::ExitsConfirmed, "Exits confirmed: every door out, and each ground-floor bedroom window", Apartment, Measurement, true, Nurse, "exit zones from the authored layout (#150); the review kept every proposed zone ticked and could not add or edit one (ledger N-22, docs/CLOUD.md \"Exits confirmed\")"),
        // Source: ledger N-31 (the robot's cliff stop does not reliably detect its 30 mm / 45° design drop) and
        // docs/CLOUD.md's "No step-downs in robot zones confirmed". Checked on site against the confirmed map
        // (crate::stepdowns); signed off by an admin, as FloorReflectance is (the same cliff-sensor hazard).
        spec(C::StepDownsConfirmed, "No step-downs in robot zones confirmed", Apartment, Measurement, true, Admin, "the authored layouts model no level changes, so the simulated robot never meets a step-down (ledger N-31)"),
    ]
}

/// Why a recorded value cannot be signed off, if it cannot: a floor the
/// cliff sensors are blind on (the value is kept, and the apartment stays
/// blocked until a new value passes), care places that are not places staff
/// entered (crate::places), or a retired category.
pub fn sign_off_refusal(category: DataCategory, value: &serde_json::Value) -> Option<String> {
    match category {
        DataCategory::FloorReflectance if failing_floor(category, value) => Some(format!(
            "a floor below {CLIFF_TOF_MIN_REFLECTANCE} NIR reflectance blinds the robot's cliff sensors: treat the floor and measure again"
        )),
        // Only places staff entered (B31c): a value stored before B31c is never signed off.
        DataCategory::CarePlaces => crate::places::sign_off_refusal(value),
        c if spec_of(c).retired => Some(retired_words(c)),
        _ => None,
    }
}

/// Why a retired category is refused, in words.
fn retired_words(c: DataCategory) -> String {
    format!("{} is retired: it is kept on the record but never recorded or signed off again", name(&c))
}

/// The robot's cliff sensors (ST VL53L4CD, 940 nm) are blind on floors below
/// this NIR reflectance; the robot then stops (fails safe), so a floor below
/// it cannot go live. Source: hardware/robot/SAFETY_CHECKS.md (HARDWARE).
pub const CLIFF_TOF_MIN_REFLECTANCE: f64 = 0.16;

/// Is `value` a floor-reflectance report that fails?
pub fn failing_floor(category: DataCategory, value: &serde_json::Value) -> bool {
    category == DataCategory::FloorReflectance
        && serde_json::from_value::<ReportValue>(value.clone()).map_or(true, |r| !floor_report_passes(&r))
}

/// A floor-reflectance report passes when it measured at least one floor and
/// every measured reflectance (unit "1") is at or above the cliff sensors' limit.
pub fn floor_report_passes(r: &ReportValue) -> bool {
    let measured: Vec<f64> = r.values.iter().filter(|v| v.unit == "1").map(|v| v.value).collect();
    !measured.is_empty() && measured.iter().all(|&v| v >= CLIFF_TOF_MIN_REFLECTANCE)
}

pub fn spec_of(c: DataCategory) -> CategorySpec {
    catalogue().into_iter().find(|s| s.category == c).expect("every category is in the catalogue")
}

fn hhmm(s: &str, what: &str) -> ApiResult<()> {
    let ok = s.len() == 5
        && s.as_bytes()[2] == b':'
        && s[..2].parse::<u8>().is_ok_and(|h| h < 24)
        && s[3..].parse::<u8>().is_ok_and(|m| m < 60);
    if ok {
        Ok(())
    } else {
        Err(ApiError::bad_request(format!("{what}: a local time HH:MM")))
    }
}

fn positive(v: f32, what: &str) -> ApiResult<()> {
    if v.is_finite() && v > 0.0 {
        Ok(())
    } else {
        Err(ApiError::bad_request(format!("{what} must be a positive number")))
    }
}

fn typed<T: serde::de::DeserializeOwned>(value: &serde_json::Value, what: &str) -> ApiResult<T> {
    serde_json::from_value(value.clone()).map_err(|e| ApiError::bad_request(format!("{what}: {e}")))
}

/// Check a submitted value: configuration categories have their typed
/// shape; measurements and device reports are a `ReportValue`; map-derived
/// and release items an object describing their source. A retired category
/// takes no value at all: every store goes through here ([`upsert`]), so no
/// path records one.
pub fn validate(category: DataCategory, value: &serde_json::Value) -> ApiResult<()> {
    use DataCategory as C;
    if spec_of(category).retired {
        return Err(ApiError::bad_request(retired_words(category)));
    }
    match category {
        C::AlarmThresholds => {
            let v: AlarmThresholdsValue = typed(value, "alarm thresholds")?;
            hhmm(&v.night_start, "nightStart")?;
            hhmm(&v.night_end, "nightEnd")?;
            // None: the product default (vigil_care), not restated here.
            for (v, what) in [(v.debounce_s, "debounceS"), (v.aid_reach_m, "aidReachM"), (v.exit_dwell_s, "exitDwellS")] {
                if let Some(v) = v {
                    positive(v, what)?;
                }
            }
            positive(v.long_bathroom_min, "longBathroomMin")?;
            if v.care_plan_ref.trim().is_empty() {
                return Err(ApiError::bad_request("thresholds need the care plan they come from"));
            }
        }
        C::StaffRoster => {
            let v: StaffRosterValue = typed(value, "staff roster")?;
            if v.shifts.is_empty() {
                return Err(ApiError::bad_request("a roster has at least one shift"));
            }
            for s in &v.shifts {
                hhmm(&s.start, "shift start")?;
                hhmm(&s.end, "shift end")?;
                if s.staff.is_empty() {
                    return Err(ApiError::bad_request(format!("shift {:?} has no staff", s.name)));
                }
            }
        }
        C::DispatchPolicy => {
            let v: DispatchPolicyValue = typed(value, "dispatch policy")?;
            positive(v.escalate_after_s, "escalateAfterS")?;
        }
        C::Consent => {
            let v: ConsentValue = typed(value, "consent")?;
            if v.given_by.trim().is_empty() || v.document_ref.trim().is_empty() {
                return Err(ApiError::bad_request("consent needs who gave it and the signed record"));
            }
        }
        // Its check against the confirmed map's zones is crate::exits::checked, before it is stored.
        C::ExitsConfirmed => crate::exits::validate(&typed::<ExitsConfirmedValue>(value, "exits confirmed")?)?,
        // Its check against the confirmed map's rooms is crate::stepdowns::checked, before it is stored.
        C::StepDownsConfirmed => crate::stepdowns::validate(&typed::<StepDownsConfirmedValue>(value, "step-downs confirmed")?)?,
        // Its check against the confirmed map's rooms is crate::places::checked, before it is stored.
        C::CarePlaces => crate::places::validate(&typed::<CarePlacesValue>(value, "care places")?)?,
        C::RobotProgramme => {
            let v: RobotProgrammeValue = typed(value, "robot programme")?;
            for r in &v.rounds {
                hhmm(&r.at, "round time")?;
            }
        }
        C::FloorReflectance => {
            let v: ReportValue = typed(value, "floor reflectance")?;
            if v.procedure.trim().is_empty() || v.record_ref.trim().is_empty() {
                return Err(ApiError::bad_request("a report names its procedure and record"));
            }
            if v.values.iter().any(|n| n.unit == "1" && !(0.0..=1.0).contains(&n.value)) {
                return Err(ApiError::bad_request("a reflectance (unit \"1\") is between 0 and 1"));
            }
            if v.passed != floor_report_passes(&v) {
                return Err(ApiError::bad_request(format!(
                    "passed must match the measurements: every floor at or above {CLIFF_TOF_MIN_REFLECTANCE} NIR reflectance"
                )));
            }
        }
        C::SensorPlacement => {
            let v: SensorPlacementValue = typed(value, "sensor placement")?;
            if !v.position.iter().all(|c| c.is_finite()) || v.position[2] < 0.0 {
                return Err(ApiError::bad_request("position: finite metres on the site plan, height not below the floor"));
            }
            if !v.heading_deg.is_finite() {
                return Err(ApiError::bad_request("headingDeg must be a finite number"));
            }
            positive(v.tolerance_cm, "toleranceCm")?;
            let by = v.surveyed_by.trim();
            if by.is_empty() || by.chars().count() > 80 {
                return Err(ApiError::bad_request("name who surveyed the unit (1-80 characters)"));
            }
        }
        C::CameraCalibration
        | C::SensorRadiometry
        | C::IrIllumination
        | C::SurfaceProperties
        | C::RadarConfiguration
        | C::ProcessScheduling
        | C::RobotLimits
        | C::PerceptionThresholds
        | C::PerceptionModel
        | C::RiskObjective => {
            let v: ReportValue = typed(value, "report")?;
            if v.procedure.trim().is_empty() || v.record_ref.trim().is_empty() {
                return Err(ApiError::bad_request("a report names its procedure and record"));
            }
            if v.values.iter().any(|n| !n.value.is_finite() || n.name.trim().is_empty()) {
                return Err(ApiError::bad_request("report values are named, finite numbers"));
            }
        }
        _ => {
            if !value.is_object() || value.as_object().is_some_and(|o| o.is_empty()) {
                return Err(ApiError::bad_request("the value is a JSON object describing the item"));
            }
        }
    }
    Ok(())
}

/// Store `value` as the current item for (category, scope); the previous
/// one is superseded. `signed_off_by` signs it off at once (when the act of
/// supplying it is the sign-off, such as a nurse admitting a resident).
#[allow(clippy::too_many_arguments)]
pub async fn upsert(
    tx: &mut Tx,
    id: Uuid,
    tenant: Uuid,
    site: Uuid,
    category: DataCategory,
    scope_id: &str,
    value: &serde_json::Value,
    source: &str,
    signed_off_by: Option<&str>,
    now: DateTime<Utc>,
) -> ApiResult<()> {
    validate(category, value)?;
    // A failing floor is recorded, never signed off: the apartment stays blocked until a floor passes.
    let signed_off_by = if sign_off_refusal(category, value).is_some() { None } else { signed_off_by };
    let text = serde_json::to_string(value)?;
    sqlx::query(
        "update commissioning_items set superseded = true where site_id = $1 and category = $2 and scope_id = $3 and not superseded",
    )
    .bind(site)
    .bind(name(&category))
    .bind(scope_id)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "insert into commissioning_items (id, tenant_id, site_id, category, scope_id, value, value_sha256, source, collected_at, \
         signed_off_by, signed_off_at) values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(id)
    .bind(tenant)
    .bind(site)
    .bind(name(&category))
    .bind(scope_id)
    .bind(value)
    .bind(sha256_hex(text.as_bytes()))
    .bind(source)
    .bind(now)
    .bind(signed_off_by)
    .bind(signed_off_by.map(|_| now))
    .execute(&mut **tx)
    .await?;
    audit(tx, tenant, now, source, &format!("commissioning.{}", name(&category)), scope_id).await?;
    if let Some(by) = signed_off_by {
        audit(tx, tenant, now, by, &format!("commissioning.signoff.{}", name(&category)), scope_id).await?;
    }
    Ok(())
}

#[derive(sqlx::FromRow, Clone, Debug)]
pub struct ItemRow {
    pub id: Uuid,
    pub site_id: Uuid,
    pub category: String,
    pub scope_id: String,
    pub value_sha256: String,
    /// The value as JSON text.
    pub value: String,
    pub source: String,
    pub collected_at: DateTime<Utc>,
    pub signed_off_by: Option<String>,
    pub signed_off_at: Option<DateTime<Utc>>,
}

pub const ITEM_COLUMNS: &str =
    "id, site_id, category, scope_id, value_sha256, value::text as value, source, collected_at, signed_off_by, signed_off_at";

pub async fn current_items(tx: &mut Tx) -> ApiResult<Vec<ItemRow>> {
    Ok(sqlx::query_as::<_, ItemRow>(&format!(
        "select {ITEM_COLUMNS} from commissioning_items where not superseded order by site_id, category, scope_id"
    ))
    .fetch_all(&mut **tx)
    .await?)
}

/// One item, with people named from the organisation's members (stored records hold only account ids).
pub fn item_view(r: &ItemRow, people: &crate::views::People) -> ApiResult<CommissioningItemView> {
    Ok(CommissioningItemView {
        id: r.id.to_string(),
        category: parse(&r.category)?,
        scope_id: r.scope_id.clone(),
        status: if r.signed_off_by.is_some() { ItemStatus::SignedOff } else { ItemStatus::Collected },
        source: people.name(&r.source),
        value_sha256: r.value_sha256.clone(),
        value: r.value.clone(),
        collected_at: rfc3339(r.collected_at),
        signed_off_by: r.signed_off_by.as_deref().map(|by| people.name(by)),
        signed_off_at: r.signed_off_at.map(rfc3339),
    })
}

/// The scope ids an apartment's required items are expected for.
pub struct ApartmentScopes {
    pub site: String,
    pub apartment: String,
    pub resident: Option<String>,
    /// Room nodes (sensors, radar) and every device (identities).
    pub room_nodes: Vec<String>,
    pub devices: Vec<String>,
}

/// Required categories of one apartment not yet signed off (a retired one never is).
pub fn blockers(items: &[ItemRow], scopes: &ApartmentScopes) -> Vec<DataCategory> {
    let signed = |c: DataCategory, scope: &str| {
        let n = name(&c);
        items.iter().any(|i| i.category == n && i.scope_id == scope && i.signed_off_by.is_some())
    };
    let mut out = Vec::new();
    for s in catalogue().into_iter().filter(|s| s.required_for_live && !s.retired) {
        let c = s.category;
        let ok = match s.scope {
            CategoryScope::Site | CategoryScope::Release => signed(c, &scopes.site),
            CategoryScope::Apartment => signed(c, &scopes.apartment),
            CategoryScope::Resident => scopes.resident.as_deref().is_some_and(|r| signed(c, r)),
            CategoryScope::Device => {
                let ids = if c == DataCategory::DeviceIds { &scopes.devices } else { &scopes.room_nodes };
                !ids.is_empty() && ids.iter().all(|d| signed(c, d))
            }
        };
        if !ok {
            out.push(c);
        }
    }
    out
}

/// The confirmed map version an on-site check of apartment `scope` (of
/// `site`) is against: the apartment, the map's id and version, and its
/// format and document. `what` names the check in the refusals.
pub struct ConfirmedMap {
    pub apartment: Uuid,
    pub id: Uuid,
    pub version: i32,
    pub format: String,
    pub document: String,
}

/// The apartment's confirmed map, checked to be the version `(map_id,
/// version)` a submitted value names: 409 when there is none yet or the value
/// is for another version (a stale page), 404 for an apartment not in `site`.
pub async fn confirmed_map(tx: &mut Tx, site: Uuid, scope: &str, map_id: &str, version: u32, what: &str) -> ApiResult<ConfirmedMap> {
    let apartment =
        Uuid::parse_str(scope).map_err(|_| ApiError::bad_request(format!("{what} per apartment: scopeId is the apartment's id")))?;
    let in_site: Option<Uuid> =
        sqlx::query_scalar("select site_id from apartments where id = $1").bind(apartment).fetch_optional(&mut **tx).await?;
    if in_site != Some(site) {
        return Err(ApiError::not_found("apartment in this home"));
    }
    let (id, v, format, document): (Uuid, i32, String, String) = sqlx::query_as(
        "select id, version, format, document from site_maps where apartment_id = $1 and status = 'Confirmed' \
         order by version desc limit 1",
    )
    .bind(apartment)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or_else(|| ApiError::conflict(format!("confirm the apartment's map first: {what} against the confirmed map")))?;
    if map_id.trim() != id.to_string() || version != v as u32 {
        return Err(ApiError::conflict(format!("the apartment's confirmed map is v{v} ({id}): {what} against that version")));
    }
    Ok(ConfirmedMap { apartment, id, version: v, format, document })
}

/// The on-site checks made against one confirmed map version (their value
/// names its `mapId` and `version`): confirming a newer version reopens them,
/// and a device receives their sign-offs with the map ([`sign_offs`]).
pub const MAP_VERSION_CHECKS: [DataCategory; 2] = [DataCategory::ExitsConfirmed, DataCategory::StepDownsConfirmed];

/// Whether a map-version check's value names map `map` version `version`.
pub fn names_version(value: &serde_json::Value, map: Uuid, version: i32) -> bool {
    value["mapId"].as_str() == Some(map.to_string().as_str()) && value["version"].as_i64() == Some(version as i64)
}

/// The signed-off map-version checks of apartment `apt` for map `map`
/// version `version`, in category order: what `DeviceMapReply::sign_offs`
/// carries. An item for another version is left out (a newer confirmed
/// version supersedes it anyway).
pub async fn sign_offs(tx: &mut Tx, apt: Uuid, map: Uuid, version: i32) -> ApiResult<Vec<DeviceSignOff>> {
    let categories: Vec<String> = MAP_VERSION_CHECKS.iter().map(name).collect();
    let rows: Vec<(Uuid, String, serde_json::Value, String, DateTime<Utc>)> = sqlx::query_as(
        "select id, category, value, value_sha256, signed_off_at from commissioning_items \
         where not superseded and scope_id = $1 and category = any($2) and signed_off_at is not null order by category",
    )
    .bind(apt.to_string())
    .bind(&categories)
    .fetch_all(&mut **tx)
    .await?;
    let mut out = Vec::new();
    for (id, category, value, sha, at) in rows {
        if names_version(&value, map, version) {
            out.push(DeviceSignOff {
                category: parse(&category)?,
                item_id: id.to_string(),
                map_id: map.to_string(),
                version: version as u32,
                signed_off_at: rfc3339(at),
                value_sha256: sha,
            });
        }
    }
    Ok(out)
}

/// A new map version of apartment `apt` is confirmed: an on-site check of the
/// previous version (`category`) must be made again, so its current item is
/// superseded with no successor and the apartment is blocked until a new one
/// is signed off.
pub async fn reopen(
    tx: &mut Tx,
    tenant: Uuid,
    site: Uuid,
    apt: Uuid,
    category: DataCategory,
    actor: &str,
    now: DateTime<Utc>,
) -> ApiResult<()> {
    let category = name(&category);
    let n = sqlx::query(
        "update commissioning_items set superseded = true where site_id = $1 and category = $2 and scope_id = $3 and not superseded",
    )
    .bind(site)
    .bind(&category)
    .bind(apt.to_string())
    .execute(&mut **tx)
    .await?
    .rows_affected();
    if n > 0 {
        audit(tx, tenant, now, actor, &format!("commissioning.reopen.{category}"), &apt.to_string()).await?;
    }
    Ok(())
}

/// What a map document gives the map-derived categories: a summary of
/// each, with the map version it came from.
pub fn map_items(format: &str, document: &str, map_id: Uuid, version: i32) -> ApiResult<Vec<(DataCategory, serde_json::Value)>> {
    use serde_json::json;
    let from = json!({ "mapId": map_id.to_string(), "version": version, "format": format });
    let mut out = Vec::new();
    match format {
        SITE_MAP_FORMAT => {
            let m: SiteMap = serde_json::from_str(document).map_err(|e| ApiError::bad_request(format!("site map: {e}")))?;
            out.push((DataCategory::BuildingLayout, json!({ "from": from, "rooms": m.rooms.len(), "walls": m.walls.len(), "doors": m.doors.len() })));
            out.push((DataCategory::Furniture, json!({ "from": from, "items": m.furniture.iter().map(|f| json!({"kind": name(&f.item.kind), "position": f.item.position, "sizeM": f.item.size_m})).collect::<Vec<_>>() })));
            out.push((DataCategory::Zones, json!({ "from": from, "zones": m.zones.iter().filter(|z| z.status != ProposalStatus::Rejected).map(|z| json!({"kind": name(&z.zone.kind), "polygon": z.zone.polygon})).collect::<Vec<_>>() })));
            // Care places are not copied from the classifier: staff enter them (crate::places, ledger N-35).
            out.push((DataCategory::RobotMap, json!({ "from": from, "occupancy": { "w": m.occupancy.w, "h": m.occupancy.h, "res": m.occupancy.res } })));
        }
        FLOOR_PLAN_FORMAT => {
            let l: Layout = serde_json::from_str(document).map_err(|e| ApiError::bad_request(format!("floor plan: {e}")))?;
            out.push((DataCategory::BuildingLayout, json!({ "from": from, "rooms": l.rooms.len(), "walls": l.walls.len(), "openings": l.openings.len() })));
            out.push((DataCategory::Furniture, json!({ "from": from, "items": l.furniture.iter().map(|f| json!({"kind": name(&f.kind), "position": f.position, "sizeM": f.size_m})).collect::<Vec<_>>() })));
            out.push((DataCategory::Zones, json!({ "from": from, "zones": l.zones.iter().map(|z| json!({"kind": name(&z.kind), "polygon": z.polygon})).collect::<Vec<_>>() })));
            // A floor plan has no robot map or care places: the robot maps them (or staff configure them).
        }
        other => return Err(ApiError::bad_request(format!("map format {other:?}"))),
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_has_every_category_once() {
        let c = catalogue();
        assert_eq!(c.len(), 34);
        let mut names: Vec<String> = c.iter().map(|s| name(&s.category)).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 34);
        assert!(c.iter().filter(|s| s.required_for_live).count() >= 15);
        assert!(c.iter().all(|s| !(s.retired && s.required_for_live)), "a retired category is never required");
    }

    #[test]
    fn typed_values_are_checked() {
        let good = serde_json::json!({"nightStart": "21:00", "nightEnd": "07:00", "debounceS": 0.5, "aidReachM": 1.0,
            "longBathroomMin": 20.0, "carePlanRef": "CP-12 rev 3"});
        assert!(validate(DataCategory::AlarmThresholds, &good).is_ok());
        let mut bad = good.clone();
        bad["nightStart"] = "25:00".into();
        assert!(validate(DataCategory::AlarmThresholds, &bad).is_err());
        assert!(validate(DataCategory::Consent, &serde_json::json!({"careMonitoring": true})).is_err());
        // The sensor survey is typed: the unit's place and heading on the site plan, not a free report.
        let survey = serde_json::json!({"position": [3.1, 0.4, 2.36], "headingDeg": 135.0, "toleranceCm": 2.0, "surveyedBy": "Installer"});
        assert!(validate(DataCategory::SensorPlacement, &survey).is_ok());
        assert!(validate(DataCategory::SensorPlacement, &serde_json::json!({"procedure": "IQ-01 v2", "recordRef": "R-7",
            "values": [{"name": "mount height", "value": 2.36, "unit": "m"}], "passed": true})).is_err());
        for (field, v) in [("toleranceCm", serde_json::json!(0.0)), ("surveyedBy", serde_json::json!(" ")), ("position", serde_json::json!([3.1, 0.4, -0.1]))] {
            let mut bad = survey.clone();
            bad[field] = v;
            assert!(validate(DataCategory::SensorPlacement, &bad).is_err(), "{field}");
        }
        assert!(validate(DataCategory::DeviceIds, &serde_json::json!({})).is_err());
    }

    #[test]
    fn a_floor_too_dark_for_the_cliff_sensors_cannot_pass() {
        let report = |bedroom: f64, bathroom: f64, passed: bool| {
            serde_json::json!({"procedure": "SAFETY_CHECKS floor NIR 940 nm", "recordRef": "FL-3",
                "values": [{"name": "bedroom vinyl", "value": bedroom, "unit": "1"},
                           {"name": "bathroom tiles", "value": bathroom, "unit": "1"}], "passed": passed})
        };
        let ok = report(0.31, 0.22, true);
        assert!(validate(DataCategory::FloorReflectance, &ok).is_ok());
        assert!(!failing_floor(DataCategory::FloorReflectance, &ok));
        let dark = report(0.31, 0.12, false);
        assert!(validate(DataCategory::FloorReflectance, &dark).is_ok(), "a failing floor is recorded");
        assert!(failing_floor(DataCategory::FloorReflectance, &dark));
        assert!(validate(DataCategory::FloorReflectance, &report(0.31, 0.12, true)).is_err(), "passed must match the measurements");
        assert!(validate(DataCategory::FloorReflectance, &report(1.4, 0.2, false)).is_err(), "a reflectance is between 0 and 1");
    }

    #[test]
    fn an_apartment_is_blocked_until_every_required_item_is_signed_off() {
        let scopes = ApartmentScopes {
            site: "s".into(),
            apartment: "a".into(),
            resident: Some("r".into()),
            room_nodes: vec!["n".into()],
            devices: vec!["n".into(), "g".into()],
        };
        let all = blockers(&[], &scopes);
        assert_eq!(all.len(), catalogue().iter().filter(|s| s.required_for_live).count());
        let row = |c: DataCategory, scope: &str, signed: bool| ItemRow {
            id: Uuid::nil(),
            site_id: Uuid::nil(),
            category: name(&c),
            scope_id: scope.into(),
            value_sha256: String::new(),
            value: "{}".into(),
            source: "t".into(),
            collected_at: Utc::now(),
            signed_off_by: signed.then(|| "x".into()),
            signed_off_at: None,
        };
        // A walker hitch stored before its retirement, never signed off: it blocks nothing.
        let items = vec![
            row(DataCategory::Zones, "a", true),
            row(DataCategory::Consent, "r", false),
            row(DataCategory::DeviceIds, "n", true),
            row(DataCategory::WalkerHitch, "r", false),
        ];
        let b = blockers(&items, &scopes);
        assert!(!b.contains(&DataCategory::Zones));
        assert!(b.contains(&DataCategory::Consent), "collected but not signed off");
        assert!(b.contains(&DataCategory::DeviceIds), "the gateway's identity is missing");
        assert!(!b.contains(&DataCategory::WalkerHitch) && !all.contains(&DataCategory::WalkerHitch), "retired");
    }

    #[test]
    fn the_walker_hitch_is_retired_and_takes_no_new_value() {
        let spec = spec_of(DataCategory::WalkerHitch);
        assert!(spec.retired && !spec.required_for_live, "kept in the catalogue so a stored item reads, never required");
        assert_eq!(catalogue().iter().filter(|s| s.retired).map(|s| s.category).collect::<Vec<_>>(), [DataCategory::WalkerHitch]);
        // What the earlier code stored and validated is refused now, and a stored one is never signed off.
        let hitch = |seated: Option<bool>| serde_json::json!({"fittedBy": "Installer A. Berg", "robotSeated": seated});
        for v in [hitch(None), hitch(Some(true)), hitch(Some(false))] {
            assert!(validate(DataCategory::WalkerHitch, &v).unwrap_err().message.contains("retired"));
            assert!(sign_off_refusal(DataCategory::WalkerHitch, &v).is_some_and(|why| why.contains("retired")));
        }
        // The stored category still reads.
        assert_eq!(parse::<DataCategory>("WalkerHitch").unwrap(), DataCategory::WalkerHitch);
    }
}
