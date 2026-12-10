//! The Demo tenant: a care home whose devices are the simulator's.
//!
//! [`seed`] onboards it through the API exactly as an operator would (an
//! admin account, the organisation, the care home, its wing and apartments,
//! the devices claimed with their label codes, the floor plans imported and
//! their zones confirmed, the residents admitted, the night staff added,
//! and the care values the simulated room nodes were provisioned from, the
//! residents' alarm thresholds and the site's dispatch policy, commissioned
//! from the demo home's file, code/crates/vigil-world/demo_home.json).
//! [`replay`] then plays the simulated night through the device protocol:
//! the site gateway relays every device's heartbeats, the room nodes' care
//! events, breathing estimates and alarm episode records (the whole record
//! after every change, as the node recorded it) and the robots' modes; the
//! simulated carers acknowledge, arrive and resolve through the staff API,
//! which signs each action as a command for the room node, at the times and
//! with the command ids the simulation recorded; the gateway answers the
//! commands it relays with the node's recorded outcome.
//!
//! The source is the care-home wing recording (`vigil_wing_record`,
//! web/public/recordings/wing_night.json.gz): what the product produced in
//! the simulated night. The cloud receives only what real devices send:
//! never the simulator's ground truth (true states, true breathing rates).

use crate::clock::ReplayClock;
use crate::factory::{register, FactoryDevice};
use crate::ids::secret_token;
use crate::transport::{bearer, CallError, Transport, NO_BODY};
use axum::http::Method;
use chrono::{DateTime, Duration, TimeZone, Utc};
use sqlx::PgPool;
use std::collections::{HashMap, HashSet};
use vigil_contract::*;

pub const DEMO_SLUG: &str = "demo";
/// [D] The demo operator's name.
pub const DEMO_TENANT_NAME: &str = "Vigil Demo";
/// The wing recording and the layout record name the home and the wing in
/// `layout.name` ("Vigil care home, east wing (simulated)"); [`seed`] checks
/// the recording's, [`onboard`] the record's.
pub const DEMO_SITE_NAME: &str = "Vigil care home";
pub const DEMO_UNIT_NAME: &str = "East wing";
/// [D] No country is chosen yet (PLAN.md §1a), so the demo home keeps UTC.
pub const DEMO_TIMEZONE: &str = "UTC";
/// [D] The night is dated the night the wing recording was produced
/// (written 2026-11-12 00:30 UTC); t = 0 is this date's midnight plus the
/// recording's `startClockS`.
pub const DEMO_NIGHT_DATE: (i32, u32, u32) = (2026, 11, 12);
/// [D] The home was installed six hours before the night.
pub const ONBOARDING_LEAD_H: i64 = 6;
/// [D] Accounts use the reserved documentation domain (RFC 2606 `.example`).
pub const DEMO_DOMAIN: &str = "vigil-demo.example";
/// The gateway sends what it collected once per second [D].
pub const GATEWAY_FLUSH_S: f64 = 1.0;

/// The devices the Demo's factory registers, with their models from
/// vigil-hw's device records (the one source of device facts: product
/// data, not the simulator).
const GATEWAY: vigil_hw::devices::Device = vigil_hw::devices::GATEWAY;
const ROOM_NODE: vigil_hw::devices::Device = vigil_hw::devices::ROOM_NODE;
const ROBOT: vigil_hw::devices::Device = vigil_hw::devices::ROBOT;

#[derive(Debug)]
pub struct DemoError(pub String);

impl std::fmt::Display for DemoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DemoError {}

impl From<CallError> for DemoError {
    fn from(e: CallError) -> Self {
        DemoError(e.to_string())
    }
}

impl From<crate::error::ApiError> for DemoError {
    fn from(e: crate::error::ApiError) -> Self {
        DemoError(e.to_string())
    }
}

fn fail<T>(msg: impl Into<String>) -> Result<T, DemoError> {
    Err(DemoError(msg.into()))
}

/// Wall-clock time of the night's t = 0.
pub fn night_start(wing: &WingRecording) -> DateTime<Utc> {
    let (y, m, d) = DEMO_NIGHT_DATE;
    Utc.with_ymd_and_hms(y, m, d, 0, 0, 0).unwrap() + Duration::milliseconds((wing.meta.start_clock_s as f64 * 1000.0).round() as i64)
}

/// The wing recording at `path`, as the site serves it (`.json.gz`) or plain
/// JSON (vigil_contract::fixtures, the one reader), with the file's own
/// bytes (what a manifest hashes).
pub fn read_wing(path: &std::path::Path) -> Result<(Vec<u8>, WingRecording), DemoError> {
    let raw = std::fs::read(path).map_err(|e| DemoError(format!("{}: {e}", path.display())))?;
    let json = vigil_contract::fixtures::read_json_bytes(path).map_err(|e| DemoError(e.to_string()))?;
    let wing = serde_json::from_slice(&json).map_err(|e| DemoError(format!("{}: {e}", path.display())))?;
    Ok((raw, wing))
}

/// A recording time, rounded to the millisecond (the recording stores f32,
/// and the room nodes' episode times as f64).
pub fn ms(t: f64) -> f64 {
    (t * 1000.0).round() / 1000.0
}

/// A recording's f32 time as a replay step's time: through the one conversion
/// the node's episode times took (MonoS::from_f32), so a staff command and the
/// update the node made for it on the same World tick get the same time, and
/// the command (pushed first) sorts first.
fn step_t(t: f32) -> f64 {
    ms(MonoS::from_f32(t).secs())
}

pub struct Account {
    pub id: uuid::Uuid,
    pub email: String,
    pub password: String,
    pub token: String,
}

impl Account {
    /// How the cloud names this account in what it stores and signs.
    pub fn actor(&self) -> String {
        crate::auth::actor_of(self.id)
    }
}

/// Everything the replay needs from onboarding.
pub struct Demo {
    pub admin: Account,
    /// By the recording's staff id.
    pub staff: HashMap<String, Account>,
    /// By the recording's device id ("ceiling-node-1", "robot-1"; "gateway").
    pub devices: HashMap<String, FactoryDevice>,
    pub gateway_credential: String,
    pub site_id: String,
    /// By the recording's apartment id.
    pub apartments: HashMap<String, String>,
}

fn serial_of(prefix: &str, n: u32) -> String {
    format!("{prefix}-D{n:04}")
}

/// The wing's layout record (vigil-wing `vigil_wing_record --layout-only`,
/// [`LAYOUT_RECORD`]): the layout and its apartments, each with its care
/// places as the installer enters them. The Demo's commissioning (floor
/// plans and care places) comes from it; the night recording is the source
/// of the events and episodes only, so a run never feeds the commissioning
/// it ran on.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutRecord {
    pub layout: Layout,
    pub apartments: Vec<WingApartment>,
}

/// Where the committed layout record lives, from the repository root.
pub const LAYOUT_RECORD: &str = "fixtures/wing/layout.json";

/// The layout record at `path` (vigil_contract::fixtures, the one reader), with the file's own bytes.
pub fn read_layout(path: &std::path::Path) -> Result<(Vec<u8>, LayoutRecord), DemoError> {
    let raw = std::fs::read(path).map_err(|e| DemoError(format!("{}: {e}", path.display())))?;
    let json = vigil_contract::fixtures::read_json_bytes(path).map_err(|e| DemoError(e.to_string()))?;
    let rec = serde_json::from_slice(&json).map_err(|e| DemoError(format!("{}: {e}", path.display())))?;
    Ok((raw, rec))
}

/// One apartment's floor plan from the wing layout (its elements carry the
/// apartment's id as prefix), in wing coordinates.
pub fn floor_plan(layout: &Layout, apt: &WingApartment) -> Result<Layout, DemoError> {
    let p = format!("{}/", apt.id);
    let l = layout;
    let plan = Layout {
        name: format!("{}, {}", l.name, apt.name),
        ceiling_height_m: l.ceiling_height_m,
        rooms: l.rooms.iter().filter(|r| r.id.starts_with(&p)).cloned().collect(),
        walls: l.walls.iter().filter(|w| w.id.starts_with(&p)).cloned().collect(),
        openings: l.openings.iter().filter(|o| o.id.starts_with(&p)).cloned().collect(),
        furniture: l.furniture.iter().filter(|f| f.id.starts_with(&p)).cloned().collect(),
        zones: l.zones.iter().filter(|z| z.id.starts_with(&p)).cloned().collect(),
    };
    if plan.rooms.is_empty() || plan.walls.is_empty() {
        return fail(format!("the wing layout has no rooms or walls for {}", apt.id));
    }
    Ok(plan)
}

async fn as_json<T: serde::de::DeserializeOwned>(
    api: &Transport,
    method: Method,
    path: &str,
    token: Option<&str>,
    body: Option<&impl serde::Serialize>,
) -> Result<T, DemoError> {
    let auth = token.map(bearer);
    let headers: Vec<(&str, &str)> = auth.iter().map(|a| ("authorization", a.as_str())).collect();
    Ok(api.json(method, path, &headers, body).await?)
}

async fn new_account(api: &Transport, local: &str, display_name: &str) -> Result<Account, DemoError> {
    let email = format!("{local}@{DEMO_DOMAIN}");
    let password = secret_token();
    let s: SessionView = as_json(
        api,
        Method::POST,
        "/api/v1/auth/register",
        None,
        Some(&RegisterRequest { email: email.clone(), password: password.clone(), display_name: display_name.into() }),
    )
    .await?;
    let id = s
        .me
        .account
        .and_then(|a| uuid::Uuid::parse_str(&a.id).ok())
        .ok_or_else(|| DemoError(format!("registering {email} returned no account id")))?;
    Ok(Account { id, email, password, token: s.token })
}

fn fall_risk(s: &str) -> Result<FallRisk, DemoError> {
    match s {
        "Low" => Ok(FallRisk::Low),
        "Medium" => Ok(FallRisk::Medium),
        "High" => Ok(FallRisk::High),
        other => fail(format!("fall risk {other:?} is not Low, Medium or High")),
    }
}

/// Where the demo home's commissioned care values live, from the repository
/// root: the file the simulated room nodes are provisioned from (vigil-world
/// `demo_home::REPO_PATH`).
pub const HOME_RECORD: &str = "code/crates/vigil-world/demo_home.json";

/// The demo home's commissioned care values at `path` ([`HOME_RECORD`]), with the file's own bytes.
pub fn read_home(path: &std::path::Path) -> Result<(Vec<u8>, HomeCommissioning), DemoError> {
    let raw = std::fs::read(path).map_err(|e| DemoError(format!("{}: {e}", path.display())))?;
    let home = serde_json::from_slice(&raw).map_err(|e| DemoError(format!("{}: {e}", path.display())))?;
    Ok((raw, home))
}

/// What the Demo's installation made ([`onboard`]): what the night's people,
/// care values and replay need next ([`seed`]), and what the devices fetch
/// their map with (crate::replies).
pub struct Onboarded {
    pub admin: Account,
    /// By the layout record's device id ("ceiling-node-1", "robot-1"; "gateway").
    pub devices: HashMap<String, FactoryDevice>,
    pub gateway_credential: String,
    pub site_id: String,
    /// By the layout record's apartment id.
    pub apartments: HashMap<String, String>,
}

/// The Demo's installation, from the wing's layout record alone: the admin,
/// the tenant (marked a public demo), the care home and its wing, the
/// apartments, the devices built and claimed, the gateway's credential, and
/// per apartment its floor plan imported with every proposed zone
/// confirmed, the step-downs check and the care places entered. Nothing of
/// a night recording: this is all a device's map reply depends on
/// (crate::replies). The clock (if any) is moved to `onboarding` plus the
/// minutes of each step. `pool` is used for the two steps that are not
/// tenant API calls: the factory registering the devices, and the platform
/// operator marking the tenant as a public demo.
pub async fn onboard(
    api: &Transport,
    pool: &PgPool,
    clock: Option<&ReplayClock>,
    onboarding: DateTime<Utc>,
    record: &LayoutRecord,
) -> Result<Onboarded, DemoError> {
    let name = &record.layout.name;
    if !name.starts_with(DEMO_SITE_NAME) || !name.to_lowercase().contains(&DEMO_UNIT_NAME.to_lowercase()) {
        return fail(format!("the layout record's layout is {name:?}, not the {DEMO_SITE_NAME}, {DEMO_UNIT_NAME}"));
    }
    let tick = |minutes: i64| {
        if let Some(c) = clock {
            c.advance_to(onboarding + Duration::minutes(minutes));
        }
    };
    tick(0);
    let admin = new_account(api, "admin", "Demo admin").await?;
    let tok = Some(admin.token.as_str());
    let _: TenantView = as_json(
        api,
        Method::POST,
        "/api/v1/tenants",
        tok,
        Some(&CreateTenantRequest { name: DEMO_TENANT_NAME.into(), slug: DEMO_SLUG.into() }),
    )
    .await?;
    sqlx::query("update tenants set demo = true where slug = $1")
        .bind(DEMO_SLUG)
        .execute(pool)
        .await
        .map_err(|e| DemoError(format!("mark demo: {e}")))?;
    let t = format!("/api/v1/t/{DEMO_SLUG}");
    tick(5);
    let site: SiteView = as_json(
        api,
        Method::POST,
        &format!("{t}/sites"),
        tok,
        // A simulated home has no postal address.
        Some(&CreateSiteRequest { name: DEMO_SITE_NAME.into(), timezone: DEMO_TIMEZONE.into(), address: None }),
    )
    .await?;
    let unit: UnitView =
        as_json(api, Method::POST, &format!("{t}/sites/{}/units", site.id), tok, Some(&CreateUnitRequest { name: DEMO_UNIT_NAME.into() }))
            .await?;
    let apts: Vec<ApartmentView> = as_json(
        api,
        Method::POST,
        &format!("{t}/units/{}/apartments", unit.id),
        tok,
        Some(&CreateApartmentsRequest {
            labels: record.apartments.iter().map(|a| a.name.clone()).collect(),
            site_model_ids: record.apartments.iter().map(|a| a.id.clone()).collect(),
        }),
    )
    .await?;
    let apartments: HashMap<String, String> =
        record.apartments.iter().zip(&apts).map(|(w, a)| (w.id.clone(), a.id.clone())).collect();

    // The factory builds the devices; the installer claims them from their labels.
    tick(20);
    let now = clock.map_or_else(Utc::now, |c| crate::clock::Clock::now(c));
    let mut devices = HashMap::new();
    let gateway = register(pool, &serial_of("VGW", 1), GATEWAY.kind, GATEWAY.model, now).await?;
    devices.insert("gateway".to_string(), gateway.clone());
    for a in &record.apartments {
        let rn = register(pool, &serial_of("VRN", a.number), ROOM_NODE.kind, ROOM_NODE.model, now).await?;
        let rb = register(pool, &serial_of("VRB", a.number), ROBOT.kind, ROBOT.model, now).await?;
        devices.insert(a.ceiling_node_id.clone(), rn);
        devices.insert(a.robot_id.clone(), rb);
    }
    tick(40);
    let claim = |d: &FactoryDevice, apt: Option<String>| ClaimDeviceRequest {
        serial: d.serial.clone(),
        claim_code: d.claim_code.clone(),
        site_id: site.id.clone(),
        apartment_id: apt,
    };
    let _: DeviceView = as_json(api, Method::POST, &format!("{t}/devices/claim"), tok, Some(&claim(&gateway, None))).await?;
    for a in &record.apartments {
        let apt = apartments[&a.id].clone();
        for id in [&a.ceiling_node_id, &a.robot_id] {
            let _: DeviceView =
                as_json(api, Method::POST, &format!("{t}/devices/claim"), tok, Some(&claim(&devices[id], Some(apt.clone())))).await?;
        }
    }
    // Only the gateway has an internet route; it bootstraps its credential.
    tick(45);
    let headers = [("x-vigil-serial", gateway.serial.as_str()), ("authorization", &format!("Factory {}", gateway.factory_secret))];
    let boot: BootstrapReply = api.json(Method::POST, "/device/v1/bootstrap", &headers, NO_BODY).await?;
    let Some(gateway_credential) = boot.credential else {
        return fail(format!("the gateway did not get a credential: {:?}", boot.status));
    };
    if boot.site_devices.len() != 1 + 2 * record.apartments.len() {
        return fail(format!("the gateway sees {} site devices", boot.site_devices.len()));
    }

    // Floor plans: imported, and each zone the plan proposes accepted (the plan is the
    // simulator's own layout, so none is rejected).
    tick(60);
    for a in &record.apartments {
        let plan = floor_plan(&record.layout, a)?;
        let places = a.places.clone().ok_or_else(|| DemoError(format!("the layout record has no care places for {}", a.id)))?;
        let document = serde_json::to_string(&plan).expect("layout serialises");
        let map: MapVersionView = as_json(
            api,
            Method::POST,
            &format!("{t}/apartments/{}/maps", apartments[&a.id]),
            tok,
            Some(&FloorPlanImport { format: FLOOR_PLAN_FORMAT.into(), document }),
        )
        .await?;
        let confirmed: MapVersionView = as_json(
            api,
            Method::POST,
            &format!("{t}/maps/{}/confirm", map.id),
            tok,
            Some(&ConfirmMapRequest { zone_ids: map.zones.iter().map(|z| z.id.clone()).collect(), rejected_zone_ids: Vec::new() }),
        )
        .await?;
        // No step-downs in the rooms the robot drives (ledger N-31): true by construction, since the
        // simulated layouts model no level changes; nobody checked a building. The admin signs it.
        let step_downs = StepDownsConfirmedValue {
            map_id: confirmed.id.clone(),
            version: confirmed.version,
            rooms: plan.rooms.iter().map(|r| RoomStepCheck { room_id: r.id.clone(), no_step_down: true }).collect(),
            thresholds_removed: true,
            checked_by: "Demo: the simulated layout has no level changes".into(),
        };
        let _: CommissioningView = as_json(
            api,
            Method::POST,
            &format!("{t}/sites/{}/commissioning", site.id),
            tok,
            Some(&SubmitItemRequest {
                category: DataCategory::StepDownsConfirmed,
                scope_id: apartments[&a.id].clone(),
                value: serde_json::to_string(&step_downs).expect("value serialises"),
            }),
        )
        .await?;
        // The care places, entered as the installer enters them (the layout record's, in the floor
        // plan's wing frame), through the commissioning route; the demo's admin signs them as it does.
        let care_places = CarePlacesValue { map_id: confirmed.id.clone(), version: confirmed.version, places };
        let _: CommissioningView = as_json(
            api,
            Method::POST,
            &format!("{t}/sites/{}/commissioning", site.id),
            tok,
            Some(&SubmitItemRequest {
                category: DataCategory::CarePlaces,
                scope_id: apartments[&a.id].clone(),
                value: serde_json::to_string(&care_places).expect("value serialises"),
            }),
        )
        .await?;
    }
    Ok(Onboarded { admin, devices, gateway_credential, site_id: site.id, apartments })
}

/// The device fields [`onboard`] takes from the layout record's apartments,
/// for [`seed`]'s check that the night recording names the same.
fn onboarding_fields(a: &WingApartment) -> (&str, u32, &str, &str, &str) {
    (&a.id, a.number, &a.name, &a.ceiling_node_id, &a.robot_id)
}

/// Onboard the Demo tenant for the night of `wing`: the installation
/// ([`onboard`], from the layout record, six hours before the night), then
/// the night staff, the residents admitted, the sign-offs and the home's
/// commissioned care values (`home`). The night recording must name the
/// layout record's apartments and devices, in the record's order.
pub async fn seed(
    api: &Transport,
    pool: &PgPool,
    clock: Option<&ReplayClock>,
    wing: &WingRecording,
    record: &LayoutRecord,
    home: &HomeCommissioning,
) -> Result<Demo, DemoError> {
    if !wing.layout.name.starts_with(DEMO_SITE_NAME) || !wing.layout.name.to_lowercase().contains(&DEMO_UNIT_NAME.to_lowercase()) {
        return fail(format!("the wing recording's layout is {:?}, not the {DEMO_SITE_NAME}, {DEMO_UNIT_NAME}", wing.layout.name));
    }
    let (night, installed): (Vec<_>, Vec<_>) =
        (wing.apartments.iter().map(onboarding_fields).collect(), record.apartments.iter().map(onboarding_fields).collect());
    if night != installed {
        return fail(format!(
            "the wing recording's apartments (id, number, name, room node, robot) {night:?} are not the layout record's {installed:?}"
        ));
    }
    let onboarding = night_start(wing) - Duration::hours(ONBOARDING_LEAD_H);
    let tick = |minutes: i64| {
        if let Some(c) = clock {
            c.advance_to(onboarding + Duration::minutes(minutes));
        }
    };
    let Onboarded { admin, devices, gateway_credential, site_id, apartments } = onboard(api, pool, clock, onboarding, record).await?;
    let tok = Some(admin.token.as_str());
    let t = format!("/api/v1/t/{DEMO_SLUG}");

    // The night staff join, then a nurse admits the residents and signs off the zones.
    tick(90);
    let mut staff = HashMap::new();
    for s in &wing.staff {
        let acct = new_account(api, &s.display_name.to_lowercase(), &s.display_name).await?;
        let _: MemberView = as_json(
            api,
            Method::POST,
            &format!("{t}/members"),
            tok,
            Some(&AddMemberRequest { email: acct.email.clone(), role: MemberRole::Nurse, resident_id: None }),
        )
        .await?;
        staff.insert(s.id.clone(), acct);
    }
    let first = wing.staff.first().ok_or_else(|| DemoError("the wing recording has no staff".into()))?;
    let nurse = Some(staff[&first.id].token.as_str());
    tick(100);
    let mut admitted = Vec::new();
    for a in &wing.apartments {
        let r = wing
            .residents
            .iter()
            .find(|r| r.id == a.resident_id)
            .ok_or_else(|| DemoError(format!("no resident {} for {}", a.resident_id, a.id)))?;
        let view: ResidentView = as_json(
            api,
            Method::POST,
            &format!("{t}/apartments/{}/resident", apartments[&a.id]),
            nurse,
            Some(&AdmitResidentRequest {
                label: r.display_name.clone(),
                uses_walking_aid: r.uses_walking_aid,
                fall_risk: fall_risk(&r.fall_risk)?,
            }),
        )
        .await?;
        admitted.push((r.id.clone(), view.id));
    }
    let view: CommissioningView = as_json(api, Method::GET, &format!("{t}/sites/{}/commissioning", site_id), nurse, NO_BODY).await?;
    for item in view.items.iter().filter(|i| i.category == DataCategory::Zones && i.status == ItemStatus::Collected) {
        let _: CommissioningItemView =
            as_json(api, Method::POST, &format!("{t}/commissioning/{}/sign-off", item.id), nurse, NO_BODY).await?;
    }
    // Confirming a map signs only its zones (ledger N-35): the demo's admin ("Demo admin" on the record)
    // signs the layout and furniture each floor plan gave, through the sign-off a real admin uses. The
    // floor plans are the simulator's own layouts, so there is nothing to correct.
    let map_signed = [DataCategory::BuildingLayout, DataCategory::Furniture, DataCategory::CarePlaces, DataCategory::RobotMap];
    for item in view.items.iter().filter(|i| map_signed.contains(&i.category) && i.status == ItemStatus::Collected) {
        let _: CommissioningItemView =
            as_json(api, Method::POST, &format!("{t}/commissioning/{}/sign-off", item.id), tok, NO_BODY).await?;
    }
    // The home's commissioned care values, the ones the simulated room nodes
    // were provisioned from (the demo home's file): each resident's alarm
    // thresholds entered by the nurse, the site's dispatch policy by the
    // admin, each signed off as it is saved (the submitter holds the role).
    let at = format!("{t}/sites/{}/commissioning", site_id);
    for (resident, id) in &admitted {
        let v = home.thresholds(resident).map_err(DemoError)?;
        let item = SubmitItemRequest { category: DataCategory::AlarmThresholds, scope_id: id.clone(), value: serde_json::to_string(v).expect("serialises") };
        let _: CommissioningView = as_json(api, Method::POST, &at, nurse, Some(&item)).await?;
    }
    let policy = serde_json::to_string(&home.dispatch_policy).expect("serialises");
    let item = SubmitItemRequest { category: DataCategory::DispatchPolicy, scope_id: site_id.clone(), value: policy };
    let _: CommissioningView = as_json(api, Method::POST, &at, tok, Some(&item)).await?;
    // What the simulation does not model (sensor survey, calibration,
    // consent, roster, the robot's own map, the exits checked on site) stays
    // open: the Demo shows those blockers.
    Ok(Demo { admin, staff, devices, gateway_credential, site_id, apartments })
}

/// What happens at one moment of the night.
enum Action {
    Uplink { source: String, body: UplinkBody },
    /// A carer's command in the staff app (`WingStaffCommand`), through the staff API.
    Command(usize),
}

struct Step {
    t: f64,
    action: Action,
}

/// The night as the devices and staff produced it, in time order.
fn timeline(wing: &WingRecording, demo: &Demo) -> Result<Vec<Step>, DemoError> {
    let serial = |id: &str| -> Result<String, DemoError> {
        demo.devices.get(id).map(|d| d.serial.clone()).ok_or_else(|| DemoError(format!("no device {id:?} in the demo")))
    };
    let mut steps: Vec<Step> = Vec::new();
    // Heartbeats: every device, every period, from the start to the end.
    let firmware = format!("vigil {}", wing.meta.generator.split_whitespace().nth(1).unwrap_or("?"));
    let os = format!("simulated device (product code in-process, {})", wing.meta.generator);
    let period = crate::views::HEARTBEAT_S as f64;
    let mut ids: Vec<&String> = demo.devices.keys().collect();
    ids.sort();
    let mut hb = 0.0;
    while hb <= wing.meta.duration_s as f64 + 1e-6 {
        for id in &ids {
            steps.push(Step {
                t: hb,
                action: Action::Uplink {
                    source: serial(id)?,
                    body: UplinkBody::Heartbeat { firmware: firmware.clone(), uptime_s: hb, os: os.clone() },
                },
            });
        }
        hb += period;
    }
    // The carers' commands come before the room node's record of them at the
    // same instant (the sort below is stable): the staff app sends, the node applies.
    for (i, c) in wing.staff_commands.iter().enumerate() {
        steps.push(Step { t: step_t(c.t), action: Action::Command(i) });
    }
    // The room nodes' alarm episodes, the whole record after every change,
    // with the carers named as the cloud names their Demo accounts [D] (a
    // real node records the signed command's actor).
    for u in &wing.episode_updates {
        steps.push(Step {
            t: ms(u.t.secs()),
            action: Action::Uplink {
                source: serial(&u.episode.source)?,
                body: UplinkBody::Episode { episode: with_actors(&u.episode, demo)? },
            },
        });
    }
    // Care events from the room nodes and robots. The recorder's staff-app
    // log is not a device's: staff actions travel as the commands above.
    for we in &wing.events {
        let e = &we.event;
        let t = step_t(e.t);
        if e.source != STAFF_APP {
            steps.push(Step {
                t,
                action: Action::Uplink {
                    source: serial(&e.source)?,
                    body: UplinkBody::Event { kind: e.kind, severity: e.severity, message: e.message.clone(), state: e.state },
                },
            });
        }
    }
    for b in &wing.breathing {
        steps.push(Step {
            t: step_t(b.t),
            action: Action::Uplink {
                source: serial(&b.source)?,
                body: UplinkBody::Breathing { rate_bpm: b.rate_bpm, quality: b.quality, distance_m: b.distance_m },
            },
        });
    }
    // Robot status on every change of mode, light or towing, or a 1 % battery step [D].
    let mut last: HashMap<&str, (RobotMode, LightMode, bool, f32)> = HashMap::new();
    for f in &wing.frames {
        for r in &f.robots {
            let now = (r.mode, r.light, r.towing, r.battery_pct);
            let changed = last.get(r.id.as_str()).is_none_or(|p| {
                p.0 != now.0 || p.1 != now.1 || p.2 != now.2 || (p.3 - now.3).abs() >= 1.0
            });
            if changed {
                last.insert(&r.id, now);
                steps.push(Step {
                    t: step_t(f.t),
                    action: Action::Uplink {
                        source: serial(&r.id)?,
                        body: UplinkBody::Robot {
                            mode: r.mode,
                            light: r.light,
                            towing: r.towing,
                            // The wing recording does not keep the robots' shutter state.
                            shutter_open: None,
                            battery_pct: Some(r.battery_pct),
                        },
                    },
                });
            }
        }
    }
    // Stable: same-time steps keep their order above (heartbeats, events in recorded order, ...).
    steps.sort_by(|a, b| a.t.partial_cmp(&b.t).expect("finite times"));
    Ok(steps)
}

/// How the replay keeps time.
pub enum Pace<'a> {
    /// Move the service's replay clock (in-process export): the night's own dates.
    Replay(&'a ReplayClock),
    /// A running service on the system clock: play the night now, `speed`× real time.
    RealTime { speed: f64 },
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ReplayStats {
    pub uplinks: u32,
    pub batches: u32,
    pub duplicates: u32,
    /// Staff commands sent through the staff API.
    pub staff_actions: u32,
    /// Relayed commands the gateway answered with the room node's recorded outcome.
    pub commands_answered: u32,
    /// Staff commands the room node refused, with its reason (Room 1's
    /// scripted carer error [D]: a fall resolved before the post-fall checks).
    pub refused: Vec<String>,
}

/// The record with its carers named as the cloud names their Demo accounts.
fn with_actors(e: &AlarmEpisode, demo: &Demo) -> Result<AlarmEpisode, DemoError> {
    let actor = |by: &Option<String>| -> Result<Option<String>, DemoError> {
        by.as_ref()
            .map(|s| demo.staff.get(s).map(Account::actor).ok_or_else(|| DemoError(format!("no Demo account for carer {s}"))))
            .transpose()
    };
    let mut out = e.clone();
    out.acknowledged_by = actor(&e.acknowledged_by)?;
    out.arrived_by = actor(&e.arrived_by)?;
    out.resolved_by = actor(&e.resolved_by)?;
    for (r, was) in out.refused.iter_mut().zip(&e.refused) {
        r.by = actor(&was.by)?;
    }
    Ok(out)
}

/// One recorded staff-app command through the staff API, as its carer.
async fn send_command(api: &Transport, demo: &Demo, c: &WingStaffCommand) -> Result<CommandQueued, DemoError> {
    let t = format!("/api/v1/t/{DEMO_SLUG}");
    let acct = demo.staff.get(&c.by).ok_or_else(|| DemoError(format!("no Demo account for carer {}", c.by)))?;
    let apt = demo.apartments.get(&c.apartment_id).ok_or_else(|| DemoError(format!("no apartment {}", c.apartment_id)))?;
    let alarms: Vec<AlarmView> =
        as_json(api, Method::GET, &format!("{t}/sites/{}/alarms", demo.site_id), Some(&acct.token), NO_BODY).await?;
    let alarm = alarms
        .iter()
        .find(|a| &a.apartment_id == apt && a.episode == c.episode)
        .ok_or_else(|| DemoError(format!("{} at {}: the cloud has no episode {:?}", c.command_id, c.t, c.episode)))?;
    let path = format!("{t}/alarms/{}/{}", alarm.id, match c.action {
        StaffActionKind::Acknowledge => "ack",
        StaffActionKind::Arrive => "arrive",
        StaffActionKind::Resolve => "resolve",
    });
    let command_id = Some(c.command_id.clone());
    let token = Some(acct.token.as_str());
    match c.action {
        StaffActionKind::Resolve => {
            let body = ResolveAlarmRequest { note: c.note.clone(), post_fall: c.post_fall.clone(), command_id };
            as_json(api, Method::POST, &path, token, Some(&body)).await
        }
        _ => as_json(api, Method::POST, &path, token, Some(&StaffActionRequest { command_id })).await,
    }
}

/// The gateway's answers to the commands an uplink relayed, from the room
/// nodes' recorded outcomes, each once.
fn answers(relayed: Vec<NodeCommand>, wing: &WingRecording, answered: &mut HashSet<String>) -> Vec<(String, UplinkBody)> {
    relayed
        .into_iter()
        .filter_map(|c| {
            let rec = wing.staff_commands.iter().find(|r| r.command_id == c.body.id)?;
            answered.insert(c.body.id.clone()).then(|| {
                let body = UplinkBody::CommandResult { id: c.body.id, seq: c.body.seq, outcome: rec.outcome.clone() };
                (c.body.target, body)
            })
        })
        .collect()
}

/// Play the night: uplinks through the gateway, staff commands through the API.
pub async fn replay(api: &Transport, wing: &WingRecording, demo: &Demo, pace: Pace<'_>) -> Result<ReplayStats, DemoError> {
    let steps = timeline(wing, demo)?;
    let start_wall = match &pace {
        Pace::Replay(_) => night_start(wing),
        Pace::RealTime { .. } => Utc::now(),
    };
    let started = std::time::Instant::now();
    let speed = match &pace {
        Pace::RealTime { speed } if *speed > 0.0 => *speed,
        Pace::RealTime { .. } => return fail("speed must be positive"),
        Pace::Replay(_) => 1.0,
    };
    let at = |t: f64| start_wall + Duration::milliseconds((t * 1000.0 / speed).round() as i64);
    let wait_until = |t: f64| {
        let pace = &pace;
        async move {
            match pace {
                Pace::Replay(c) => c.advance_to(at(t)),
                Pace::RealTime { .. } => {
                    let due = std::time::Duration::from_secs_f64(t / speed);
                    if let Some(d) = due.checked_sub(started.elapsed()) {
                        tokio::time::sleep(d).await;
                    }
                }
            }
        }
    };
    let gw_auth = format!("Device {}", demo.gateway_credential);
    let mut seq: HashMap<String, u64> = HashMap::new();
    let mut stats = ReplayStats::default();
    let mut batch: Vec<Uplink> = Vec::new();
    let mut batch_t = 0.0f64;
    let mut window: Option<i64> = None;
    let mut answered: HashSet<String> = HashSet::new();
    let mut push = |batch: &mut Vec<Uplink>, source: String, t: f64, body: UplinkBody| {
        let n = seq.entry(source.clone()).or_insert(0);
        *n += 1;
        batch.push(Uplink { seq: *n, source, device_t: MonoS::new(t), at_unix_ms: at(t).timestamp_millis(), body });
    };

    /// Send the batch; returns the staff commands the cloud relayed for the site's room nodes.
    async fn flush(api: &Transport, auth: &str, batch: &mut Vec<Uplink>, stats: &mut ReplayStats) -> Result<Vec<NodeCommand>, DemoError> {
        if batch.is_empty() {
            return Ok(Vec::new());
        }
        let ack: UplinkAck = api
            .json(Method::POST, "/device/v1/uplink", &[("authorization", auth)], Some(&UplinkBatch { messages: std::mem::take(batch) }))
            .await?;
        // The simulated home sends only what its devices may send: a refusal is a replay bug.
        if let Some(r) = ack.rejected.first() {
            return Err(DemoError(format!("the cloud refused {} seq {} ({:?}): {}", r.source, r.seq, r.code, r.reason)));
        }
        stats.uplinks += ack.accepted;
        stats.duplicates += ack.duplicates;
        stats.batches += 1;
        Ok(ack.commands)
    }

    for step in steps {
        let w = (step.t / GATEWAY_FLUSH_S).floor() as i64;
        let is_command = matches!(step.action, Action::Command(_));
        if window.is_some_and(|x| x != w) || is_command {
            wait_until(batch_t).await;
            let relayed = flush(api, &gw_auth, &mut batch, &mut stats).await?;
            for (source, body) in answers(relayed, wing, &mut answered) {
                push(&mut batch, source, batch_t, body);
                stats.commands_answered += 1;
            }
        }
        window = Some(w);
        match step.action {
            Action::Uplink { source, body } => {
                push(&mut batch, source, step.t, body);
                batch_t = step.t;
            }
            Action::Command(i) => {
                let c = &wing.staff_commands[i];
                wait_until(step.t).await;
                send_command(api, demo, c).await?;
                stats.staff_actions += 1;
                if let CommandOutcome::Rejected { reason } = &c.outcome {
                    stats.refused.push(format!("{} t={}: {:?} refused: {reason}", c.apartment_id, step.t, c.action));
                }
            }
        }
    }
    // The last batch, then the answers to what it relayed, until nothing waits.
    loop {
        wait_until(batch_t).await;
        let relayed = flush(api, &gw_auth, &mut batch, &mut stats).await?;
        let more = answers(relayed, wing, &mut answered);
        if more.is_empty() {
            break;
        }
        for (source, body) in more {
            push(&mut batch, source, batch_t, body);
            stats.commands_answered += 1;
        }
    }
    wait_until(wing.meta.duration_s as f64).await;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn past_16384_s_an_update_never_sorts_before_its_command() {
        // A staff command keeps the World's f32 tick time; the update the node made for
        // it on that tick carries the node's MonoS of the same f32 (MonoS::from_f32).
        let dt = 0.01f32; // the home's step (vigil-wing sim.rs)
        let (mut old_misordered, mut ticks) = (0u32, 0u32);
        for k in (16_384 * 100)..(16_384 * 100 + 200_000) {
            let t = k as f32 * dt;
            let update = ms(MonoS::from_f32(t).secs());
            assert_eq!(step_t(t), update, "tick {k}: the command and its update share one time");
            // The binary widening it replaces put the command later than its update here.
            if ms(t as f64) > update {
                old_misordered += 1;
            }
            ticks += 1;
        }
        assert!(old_misordered > 0, "the old widening misordered {old_misordered} of {ticks} ticks");
    }

    #[test]
    fn zone_labels_read_as_words() {
        assert_eq!(crate::device::words("BedExit"), "Bed exit");
        assert_eq!(crate::device::words("BathroomDoor"), "Bathroom door");
        assert_eq!(serial_of("VRN", 3), "VRN-D0003");
        assert_eq!(ms(158.11f32 as f64), 158.11);
    }
}
