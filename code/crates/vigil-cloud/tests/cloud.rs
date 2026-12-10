//! Vigil Cloud against a real Postgres (a private cluster per test, see
//! vigil_cloud::pgtemp): tenant isolation in the database, onboarding from
//! claim to live, the device protocol, alarms, the change feed, family
//! access, retention, and the Demo tenant's export.

use axum::http::Method;
use chrono::{Duration, TimeZone, Utc};
use std::path::PathBuf;
use std::sync::Arc;
use vigil_cloud::api::{purge_expired, router};
use vigil_cloud::clock::{Clock, ReplayClock};
use vigil_cloud::db::{connect, migrate, tenant_tx};
use vigil_cloud::episodes::CommandSigner;
use vigil_cloud::factory::{register, FactoryDevice};
use vigil_cloud::ids::Ids;
use vigil_cloud::pgtemp::TempPostgres;
use vigil_cloud::transport::{bearer, Transport, NO_BODY};
use vigil_cloud::AppState;
use vigil_contract::*;

fn scratch() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vigil-cloud-tests")
}

fn repo_file(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..").join(rel)
}

struct Harness {
    _pg: TempPostgres,
    pool: sqlx::PgPool,
    api: Transport,
    clock: ReplayClock,
    /// The service's command key, as the room node image pins it.
    command_key: String,
}

async fn harness() -> Harness {
    let pg = TempPostgres::start(&scratch()).await.expect("private postgres");
    let pool = connect(&pg.url).await.unwrap();
    migrate(&pool).await.unwrap();
    // A second run of the migrations is a no-op (idempotent).
    migrate(&pool).await.unwrap();
    let clock = ReplayClock::new(Utc.with_ymd_and_hms(2026, 11, 12, 20, 0, 0).unwrap());
    let (signer, _) = CommandSigner::generate();
    let command_key = signer.public_key_b64();
    let state = AppState::new(pool.clone(), Arc::new(clock.clone()), Ids::Random).with_signer(signer);
    Harness { _pg: pg, pool, api: Transport::InProcess(router(state, &[])), clock, command_key }
}

/// What the room node checks first: the command is signed by the pinned key.
fn signed_by(key_b64: &str, c: &NodeCommand) -> bool {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let key = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, b64.decode(key_b64).unwrap());
    key.verify(&node_command_signing_bytes(&c.body), &b64.decode(&c.sig).unwrap()).is_ok()
}

/// An alarm episode record as a room node reports it (vigil_care::episode
/// on the node runs the lifecycle; the cloud only stores and shows it).
fn record(source: &str, raised: &[(f64, EventKind, Severity)], headlines: &[usize]) -> AlarmEpisode {
    let raised: Vec<EpisodeRaise> = raised.iter().map(|&(t, kind, severity)| EpisodeRaise { t: MonoS::new(t), kind, severity }).collect();
    AlarmEpisode {
        id: 1,
        boot: 3,
        boot_nonce: 0x00c0_ffee_0000_0001,
        apartment_id: "apt-1".into(),
        resident_id: "r-1".into(),
        source: source.into(),
        opened_t: raised[0].t,
        headlines: headlines.iter().map(|&i| raised[i]).collect(),
        raised,
        acknowledged_t: None,
        acknowledged_by: None,
        arrived_t: None,
        arrived_by: None,
        escalated_t: None,
        resolved_t: None,
        resolved_by: None,
        resolution: None,
        responses: Vec::new(),
        refused: Vec::new(),
        post_fall: None,
        applied_commands: Vec::new(),
    }
}

/// Send a batch; every ack accounts for each message exactly once.
async fn uplink(h: &Harness, cred: &str, messages: Vec<Uplink>) -> UplinkAck {
    let n = messages.len();
    let ack: UplinkAck =
        h.api.json(Method::POST, "/device/v1/uplink", &[("authorization", cred)], Some(&UplinkBatch { messages })).await.unwrap();
    assert_eq!(ack.accepted as usize + ack.duplicates as usize + ack.rejected.len(), n, "the ack adds up: {ack:?}");
    ack
}

/// The one refusal of a batch of one message: its code and reason.
async fn refused(h: &Harness, cred: &str, message: Uplink) -> (RejectionCode, String) {
    let ack = uplink(h, cred, vec![message]).await;
    assert_eq!((ack.accepted, ack.duplicates, ack.rejected.len()), (0, 0, 1), "refused: {ack:?}");
    let r = ack.rejected.into_iter().next().unwrap();
    (r.code, r.reason)
}

impl Harness {
    async fn call<T: serde::de::DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Option<&impl serde::Serialize>,
    ) -> Result<T, vigil_cloud::transport::CallError> {
        let auth = token.map(bearer);
        let headers: Vec<(&str, &str)> = auth.iter().map(|a| ("authorization", a.as_str())).collect();
        self.api.json(method, path, &headers, body).await
    }

    async fn status(&self, method: Method, path: &str, token: Option<&str>, body: Option<serde_json::Value>) -> u16 {
        let auth = token.map(bearer);
        let headers: Vec<(&str, &str)> = auth.iter().map(|a| ("authorization", a.as_str())).collect();
        self.api.call(method, path, &headers, body.map(|b| serde_json::to_vec(&b).unwrap())).await.unwrap().0
    }

    /// A refused call's status and the cloud's message.
    async fn refusal(&self, method: Method, path: &str, token: &str, body: &impl serde::Serialize) -> (u16, String) {
        let e = self.call::<serde_json::Value>(method, path, Some(token), Some(body)).await.expect_err("refused");
        (e.status, e.body)
    }

    async fn account(&self, email: &str, name: &str) -> String {
        let s: SessionView = self
            .call(
                Method::POST,
                "/api/v1/auth/register",
                None,
                Some(&RegisterRequest { email: email.into(), password: "a long passphrase".into(), display_name: name.into() }),
            )
            .await
            .unwrap();
        s.token
    }

    async fn tenant(&self, token: &str, slug: &str) -> TenantView {
        self.call(Method::POST, "/api/v1/tenants", Some(token), Some(&CreateTenantRequest { name: slug.to_uppercase(), slug: slug.into() }))
            .await
            .unwrap()
    }
}

/// A site with one unit and `n` apartments; returns (site, apartments).
async fn site(h: &Harness, token: &str, slug: &str, n: usize) -> (SiteView, Vec<ApartmentView>) {
    let t = format!("/api/v1/t/{slug}");
    let site: SiteView = h
        .call(Method::POST, &format!("{t}/sites"), Some(token), Some(&CreateSiteRequest { name: "Home".into(), timezone: "Europe/Copenhagen".into(), address: Some("  1 Example Road, Copenhagen ".into()) }))
        .await
        .unwrap();
    let unit: UnitView =
        h.call(Method::POST, &format!("{t}/sites/{}/units", site.id), Some(token), Some(&CreateUnitRequest { name: "Wing".into() })).await.unwrap();
    let apts: Vec<ApartmentView> = h
        .call(
            Method::POST,
            &format!("{t}/units/{}/apartments", unit.id),
            Some(token),
            Some(&CreateApartmentsRequest {
                labels: (1..=n).map(|i| format!("Room {i}")).collect(),
                site_model_ids: (1..=n).map(|i| format!("apt-{i}")).collect(),
            }),
        )
        .await
        .unwrap();
    (site, apts)
}

#[tokio::test]
async fn erasure_removes_an_organisation_and_an_account() {
    let h = harness().await;
    let a = h.account("a@erase.example", "Ada Admin").await;
    let b = h.account("b@erase.example", "Bo Admin").await;
    let n = h.account("n@erase.example", "Nia Nurse").await;
    let c = h.account("c@erase.example", "Cai Nurse").await;
    h.tenant(&a, "erase-a").await;
    h.tenant(&b, "erase-b").await;
    let (site_a, apts_a) = site(&h, &a, "erase-a", 2).await;
    let (site_b, apts_b) = site(&h, &b, "erase-b", 1).await;
    for (slug, admin, email) in [("erase-a", &a, "n@erase.example"), ("erase-b", &b, "c@erase.example")] {
        let add = serde_json::json!({ "email": email, "role": "Nurse", "residentId": null });
        assert_eq!(h.status(Method::POST, &format!("/api/v1/t/{slug}/members"), Some(admin), Some(add)).await, 200);
    }
    let rn = register(&h.pool, "VRN-E0001", DeviceKind::RoomNode, "room node", Utc::now()).await.unwrap();
    claim(&h, &a, "erase-a", &rn, &site_a.id, Some(&apts_a[0].id)).await.unwrap();
    let id_a: uuid::Uuid = sqlx::query_scalar("select id from tenants where slug = 'erase-a'").fetch_one(&h.pool).await.unwrap();

    // Only the organisation's own admin may erase it; its last admin may not leave it.
    assert_eq!(h.status(Method::DELETE, "/api/v1/t/erase-a", Some(&n), None).await, 403, "a nurse cannot erase it");
    assert_eq!(h.status(Method::DELETE, "/api/v1/t/erase-a", Some(&b), None).await, 404, "another organisation's admin does not see it");
    assert_eq!(h.status(Method::DELETE, "/api/v1/t/erase-a", None, None).await, 404, "nor does an anonymous caller");
    assert_eq!(h.status(Method::DELETE, "/api/v1/me", Some(&a), None).await, 409, "the last admin cannot leave");

    assert_eq!(h.status(Method::DELETE, "/api/v1/t/erase-a", Some(&a), None).await, 204);
    assert_eq!(h.status(Method::GET, "/api/v1/t/erase-a", Some(&a), None).await, 404);
    // Nothing of it is left in any tenant table: counted under its own tenant
    // setting, since row-level security hides other tenants' rows anyway.
    let tables: Vec<String> = sqlx::query_scalar(
        "select table_name::text from information_schema.columns where table_schema = 'public' and column_name = 'tenant_id' order by 1",
    )
    .fetch_all(&h.pool)
    .await
    .unwrap();
    assert!(tables.len() >= 15, "every tenant table is checked: {tables:?}");
    let mut tx = tenant_tx(&h.pool, id_a).await.unwrap();
    for t in &tables {
        let left: i64 = sqlx::query_scalar(&format!("select count(*) from {t} where tenant_id = $1"))
            .bind(id_a)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        assert_eq!(left, 0, "{t} still holds rows of the erased organisation");
    }
    tx.rollback().await.unwrap();
    let members: i64 = sqlx::query_scalar("select count(*) from memberships where tenant_id = $1").bind(id_a).fetch_one(&h.pool).await.unwrap();
    assert_eq!(members, 0);
    // Its room node is back in the factory state and can be claimed again.
    let (owner, cred): (Option<uuid::Uuid>, Option<Vec<u8>>) =
        sqlx::query_as("select tenant_id, credential_sha256 from device_registry where serial = 'VRN-E0001'").fetch_one(&h.pool).await.unwrap();
    assert_eq!((owner, cred), (None, None), "unclaimed, credential revoked");
    // The other organisation is untouched.
    let other: TenantView = h.call(Method::GET, "/api/v1/t/erase-b", Some(&b), NO_BODY).await.unwrap();
    assert_eq!(other.sites[0].units[0].apartments.len(), 1);
    // Claimed again, the room node is in its second claim generation: its new
    // owner's commands carry 2, and it refuses any still-unexpired command of claim 1.
    claim(&h, &b, "erase-b", &rn, &site_b.id, Some(&apts_b[0].id)).await.unwrap();
    let generation: i64 = sqlx::query_scalar("select claim_generation from device_registry where serial = 'VRN-E0001'")
        .fetch_one(&h.pool)
        .await
        .unwrap();
    assert_eq!(generation, 2);

    // An account erases itself: gone with its sessions; its organisation's
    // audit log keeps only the pseudonymous id, shown as "former member".
    assert_eq!(h.status(Method::DELETE, "/api/v1/me", Some(&c), None).await, 204);
    assert_eq!(h.status(Method::GET, "/api/v1/me", Some(&c), None).await, 401, "its session is gone");
    let accounts: i64 = sqlx::query_scalar("select count(*) from accounts where email = 'c@erase.example'").fetch_one(&h.pool).await.unwrap();
    assert_eq!(accounts, 0);
    let audit: Vec<AuditEntry> = h.call(Method::GET, "/api/v1/t/erase-b/audit", Some(&b), NO_BODY).await.unwrap();
    let left = audit.iter().find(|e| e.action == "member.erased").expect("the erasure is audited");
    assert_eq!(left.actor, "former member");
    let id_b: uuid::Uuid = sqlx::query_scalar("select id from tenants where slug = 'erase-b'").fetch_one(&h.pool).await.unwrap();
    let mut tx = tenant_tx(&h.pool, id_b).await.unwrap();
    let personal: i64 = sqlx::query_scalar(
        "select count(*) from audit_log where actor || ' ' || target ~ '(@|Cai|Bo Admin|Nia|Ada)'",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(personal, 0, "the audit log names nobody by email or name");
    tx.rollback().await.unwrap();
    // A nurse whose organisation was erased can still erase their own account.
    assert_eq!(h.status(Method::DELETE, "/api/v1/me", Some(&n), None).await, 204);
}

#[tokio::test]
async fn row_level_security_isolates_tenants_in_the_database() {
    let h = harness().await;
    let a = h.account("a@x.example", "A").await;
    let b = h.account("b@x.example", "B").await;
    let ta = h.tenant(&a, "alpha").await;
    let tb = h.tenant(&b, "beta").await;
    site(&h, &a, "alpha", 2).await;
    site(&h, &b, "beta", 3).await;
    let ida: uuid::Uuid = ta.id.parse().unwrap();
    let idb: uuid::Uuid = tb.id.parse().unwrap();
    // Inside beta's transaction only beta's rows exist ...
    let mut tx = tenant_tx(&h.pool, idb).await.unwrap();
    let n: i64 = sqlx::query_scalar("select count(*) from apartments").fetch_one(&mut *tx).await.unwrap();
    assert_eq!(n, 3);
    let other: i64 = sqlx::query_scalar("select count(*) from apartments where tenant_id = $1").bind(ida).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(other, 0, "alpha's rows are invisible from beta");
    // ... and writing one of alpha's rows is refused by the policy.
    let r = sqlx::query("insert into sites (id, tenant_id, name, timezone, created_at) values ($1, $2, 'x', 'UTC', now())")
        .bind(uuid::Uuid::new_v4())
        .bind(ida)
        .execute(&mut *tx)
        .await;
    assert!(r.is_err(), "a write into another tenant must fail");
    drop(tx);
    // Without a tenant set, nothing is visible at all.
    let none: i64 = sqlx::query_scalar("select count(*) from apartments").fetch_one(&h.pool).await.unwrap();
    assert_eq!(none, 0);
    // Through the API, beta's member cannot see alpha (it does not exist for them).
    assert_eq!(h.status(Method::GET, "/api/v1/t/alpha", Some(&b), None).await, 404);
    assert_eq!(h.status(Method::GET, "/api/v1/t/alpha", None, None).await, 404);
    let mine: Vec<TenantView> = h.call(Method::GET, "/api/v1/tenants", Some(&b), NO_BODY).await.unwrap();
    assert_eq!(mine.iter().map(|t| t.slug.as_str()).collect::<Vec<_>>(), ["beta"]);
}

async fn claim(h: &Harness, token: &str, slug: &str, d: &FactoryDevice, site: &str, apt: Option<&str>) -> Result<DeviceView, vigil_cloud::transport::CallError> {
    h.call(
        Method::POST,
        &format!("/api/v1/t/{slug}/devices/claim"),
        Some(token),
        Some(&ClaimDeviceRequest { serial: d.serial.clone(), claim_code: d.claim_code.clone(), site_id: site.into(), apartment_id: apt.map(str::to_string) }),
    )
    .await
}

/// The wing recording as the site serves it.
const WING_NIGHT: &str = "web/public/recordings/wing_night.json.gz";
/// The wing's layout record, where the Demo's commissioning comes from.
const LAYOUT_RECORD: &str = vigil_cloud::demo::LAYOUT_RECORD;
/// The demo home's commissioned care values (vigil-world demo_home.json).
const DEMO_HOME: &str = vigil_cloud::demo::HOME_RECORD;

/// A one-room apartment's floor plan (vigil-layout/1) as an installer
/// imports it: four walls, a bed, and the bed-exit zone beside it.
fn layout_doc() -> String {
    layout_doc_with(vec![bed_exit()])
}

/// The bed-exit zone beside the floor plan's bed.
fn bed_exit() -> Zone {
    Zone { id: "apt-1/bed-exit".into(), kind: ZoneKind::BedExit, polygon: vec![[0.2, 2.0], [2.2, 2.0], [2.2, 2.6], [0.2, 2.6]] }
}

/// An exit zone at a doorway: `x0..x1` along the wall y = 0, 0.5 m into the room.
fn exit_zone(id: &str, x0: f32, x1: f32) -> Zone {
    Zone { id: id.into(), kind: ZoneKind::ApartmentExit, polygon: vec![[x0, 0.0], [x1, 0.0], [x1, 0.5], [x0, 0.5]] }
}

/// The one-room floor plan proposing `zones`.
fn layout_doc_with(zones: Vec<Zone>) -> String {
    let corners: [P2; 4] = [[0.0, 0.0], [4.0, 0.0], [4.0, 3.5], [0.0, 3.5]];
    let plan = Layout {
        name: "Room 1".into(),
        ceiling_height_m: 2.5,
        rooms: vec![Room {
            id: "apt-1/bedroom".into(),
            name: "Bedroom".into(),
            kind: RoomKind::Bedroom,
            polygon: corners.to_vec(),
            floor: FloorMaterial::Vinyl,
        }],
        walls: (0..4)
            .map(|i| Wall { id: format!("apt-1/wall-{i}"), a: corners[i], b: corners[(i + 1) % 4], thickness_m: 0.1, height_m: 2.5, construction: None })
            .collect(),
        openings: Vec::new(),
        furniture: vec![Furniture {
            id: "apt-1/bed".into(),
            kind: FurnitureKind::Bed,
            position: [1.2, 1.5],
            yaw_rad: 0.0,
            size_m: [2.0, 0.9, 0.5],
            movable: false,
        }],
        zones,
    };
    serde_json::to_string(&plan).unwrap()
}

/// An installer's floor plan states no wall construction (the product never
/// reads one; only the simulator's models do), so vigil-layout/1 is the
/// document it was: no construction key, and a load and a save give back the
/// stored text byte for byte.
#[test]
fn a_floor_plan_without_wall_construction_is_vigil_layout_1_byte_for_byte() {
    assert_eq!(FLOOR_PLAN_FORMAT, "vigil-layout/1");
    let doc = layout_doc();
    assert!(!doc.contains("construction"), "{doc}");
    assert!(doc.contains(r#"{"id":"apt-1/wall-0","a":[0.0,0.0],"b":[4.0,0.0],"thicknessM":0.1,"heightM":2.5}"#), "{doc}");
    let plan: Layout = serde_json::from_str(&doc).unwrap();
    assert!(plan.walls.iter().all(|w| w.construction.is_none()));
    assert_eq!(serde_json::to_string(&plan).unwrap(), doc);
}

#[tokio::test]
async fn onboarding_from_claim_to_live_with_alarms_and_family() {
    let h = harness().await;
    let admin = h.account("admin@home.example", "Admin").await;
    h.tenant(&admin, "sunrise").await;
    let (site, apts) = site(&h, &admin, "sunrise", 2).await;
    let t = "/api/v1/t/sunrise";
    let apt = apts[0].id.clone();
    assert_eq!(apts[0].status, ApartmentStatus::Setup);
    assert_eq!(apts[1].site_model_id.as_deref(), Some("apt-2"), "the site model's id round-trips");
    let again = serde_json::json!({ "labels": ["Room 9"], "siteModelIds": ["apt-2"] });
    let unit_path = format!("{t}/units/{}/apartments", apts[0].unit_id);
    assert_eq!(h.status(Method::POST, &unit_path, Some(&admin), Some(again)).await, 409, "one apartment per site model id in a site");
    let short = serde_json::json!({ "labels": ["Room 9", "Room 10"], "siteModelIds": ["apt-9"] });
    assert_eq!(h.status(Method::POST, &unit_path, Some(&admin), Some(short)).await, 400, "none, or one per label");

    let now = Utc::now();
    let gw = register(&h.pool, "VGW-T0001", DeviceKind::Gateway, "gateway", now).await.unwrap();
    let rn = register(&h.pool, "VRN-T0001", DeviceKind::RoomNode, "room node", now).await.unwrap();
    let rb = register(&h.pool, "VRB-T0001", DeviceKind::Robot, "robot", now).await.unwrap();

    // Before claim the device is told to wait.
    let boot_headers = |d: &FactoryDevice| (d.serial.clone(), format!("Factory {}", d.factory_secret));
    let (s, f) = boot_headers(&gw);
    let unclaimed: BootstrapReply =
        h.api.json(Method::POST, "/device/v1/bootstrap", &[("x-vigil-serial", &s), ("authorization", &f)], NO_BODY).await.unwrap();
    assert_eq!(unclaimed.status, BootstrapStatus::Unclaimed);
    assert_eq!(h.api.call(Method::POST, "/device/v1/bootstrap", &[("x-vigil-serial", &s), ("authorization", "Factory wrong")], None).await.unwrap().0, 401);

    // A nurse cannot claim; a wrong code is refused; five wrong codes lock the device.
    let nurse = h.account("nurse@home.example", "Mai").await;
    let _: MemberView = h
        .call(Method::POST, &format!("{t}/members"), Some(&admin), Some(&AddMemberRequest { email: "nurse@home.example".into(), role: MemberRole::Nurse, resident_id: None }))
        .await
        .unwrap();
    assert_eq!(claim(&h, &nurse, "sunrise", &gw, &site.id, None).await.unwrap_err().status, 403);
    let mut wrong = rn.clone();
    wrong.claim_code = "0000-0000-0000-0000".into();
    for _ in 0..5 {
        assert_eq!(claim(&h, &admin, "sunrise", &wrong, &site.id, Some(&apt)).await.unwrap_err().status, 403);
    }
    assert_eq!(claim(&h, &admin, "sunrise", &rn, &site.id, Some(&apt)).await.unwrap_err().status, 429, "locked after five wrong codes");
    sqlx::query("update device_registry set failed_claims = 0 where serial = $1").bind(&rn.serial).execute(&h.pool).await.unwrap();

    // Claim: gateway to the site, room node and robot to the apartment (lower-case code typed by hand works).
    claim(&h, &admin, "sunrise", &gw, &site.id, None).await.unwrap();
    assert_eq!(claim(&h, &admin, "sunrise", &rb, &site.id, None).await.unwrap_err().status, 400, "robots belong to an apartment");
    let mut typed = rb.clone();
    typed.claim_code = rb.claim_code.to_lowercase();
    claim(&h, &admin, "sunrise", &typed, &site.id, Some(&apt)).await.unwrap();
    assert_eq!(claim(&h, &admin, "sunrise", &rb, &site.id, Some(&apt)).await.unwrap_err().status, 409, "claimed once");
    let a: ApartmentTimeline = h.call(Method::GET, &format!("{t}/apartments/{apt}"), Some(&admin), NO_BODY).await.unwrap();
    assert_eq!(a.apartment.status, ApartmentStatus::Mapping, "a robot is in place: mapping comes next");
    claim(&h, &admin, "sunrise", &rn, &site.id, Some(&apt)).await.unwrap();

    // The gateway bootstraps and sees its site's devices.
    let boot: BootstrapReply =
        h.api.json(Method::POST, "/device/v1/bootstrap", &[("x-vigil-serial", &s), ("authorization", &f)], NO_BODY).await.unwrap();
    assert_eq!(boot.status, BootstrapStatus::Claimed);
    assert_eq!(boot.site_devices.len(), 3);
    let cred = format!("Device {}", boot.credential.unwrap());

    // The floor plan becomes a draft (Review); confirming its zones and admitting a resident makes it Live.
    // It proposes the bed exit, the entrance, and an exit zone at a door that is not there.
    let plan = layout_doc_with(vec![bed_exit(), exit_zone("apt-1/entrance", 1.0, 1.9), exit_zone("apt-1/not-a-door", 3.0, 3.8)]);
    let map: MapVersionView = h
        .call(Method::POST, &format!("{t}/apartments/{apt}/maps"), Some(&admin), Some(&FloorPlanImport { format: FLOOR_PLAN_FORMAT.into(), document: plan }))
        .await
        .unwrap();
    assert_eq!(map.status, MapStatus::Draft);
    assert!(!map.zones.is_empty(), "the floor plan proposes its zones");
    assert_eq!(map.uploaded_by, "Admin", "the importer by name, not their account id");
    let a: ApartmentTimeline = h.call(Method::GET, &format!("{t}/apartments/{apt}"), Some(&admin), NO_BODY).await.unwrap();
    assert_eq!(a.apartment.status, ApartmentStatus::Review);
    assert_eq!(
        h.status(Method::POST, &format!("{t}/apartments/{apt}/maps"), Some(&admin), Some(serde_json::json!({"format": "vigil-layout/1", "document": "{\"rooms\": []}"}))).await,
        400,
        "a malformed floor plan is refused"
    );
    let keep = vec![map.zones[0].id.clone(), map.zones[1].id.clone()];
    let decided = ConfirmMapRequest { zone_ids: keep.clone(), rejected_zone_ids: vec![map.zones[2].id.clone()] };
    let confirmed: MapVersionView = h.call(Method::POST, &format!("{t}/maps/{}/confirm", map.id), Some(&nurse), Some(&decided)).await.unwrap();
    assert_eq!(confirmed.status, MapStatus::Confirmed);
    assert_eq!(confirmed.zones.iter().map(|z| z.id.clone()).collect::<Vec<_>>(), keep, "only the accepted zones stay");
    let resident: ResidentView = h
        .call(
            Method::POST,
            &format!("{t}/apartments/{apt}/resident"),
            Some(&nurse),
            Some(&AdmitResidentRequest { label: "M.K.".into(), uses_walking_aid: true, fall_risk: FallRisk::High }),
        )
        .await
        .unwrap();
    assert!(resident.pseudonym.starts_with("R-"));
    let a: ApartmentTimeline = h.call(Method::GET, &format!("{t}/apartments/{apt}"), Some(&admin), NO_BODY).await.unwrap();
    assert_eq!(a.apartment.status, ApartmentStatus::Commissioning, "map, resident and room node: commissioning");
    // The resident uses a walking aid. A walker hitch item from before the hitch was retired
    // (2026-11-15), written as the earlier code wrote it: the robot reported the bar not seated,
    // so it was never signed off. It still reads, is never required, and blocks nothing below.
    let tenant: TenantView = h.call(Method::GET, t, Some(&admin), NO_BODY).await.unwrap();
    let me: MeView = h.call(Method::GET, "/api/v1/me", Some(&admin), NO_BODY).await.unwrap();
    let hitch = serde_json::json!({"fittedBy": "Installer", "robotSeated": false});
    let mut tx = tenant_tx(&h.pool, tenant.id.parse().unwrap()).await.unwrap();
    sqlx::query(
        "insert into commissioning_items (id, tenant_id, site_id, category, scope_id, value, value_sha256, source, collected_at, \
         signed_off_by, signed_off_at) values ($1, $2, $3, 'WalkerHitch', $4, $5, $6, $7, $8, null, null)",
    )
    .bind(uuid::Uuid::new_v4())
    .bind(tenant.id.parse::<uuid::Uuid>().unwrap())
    .bind(site.id.parse::<uuid::Uuid>().unwrap())
    .bind(&resident.id)
    .bind(&hitch)
    .bind(vigil_cloud::ids::sha256_hex(serde_json::to_string(&hitch).unwrap().as_bytes()))
    .bind(format!("account:{}", me.account.unwrap().id))
    .bind(h.clock.now())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let comm: CommissioningView = h.call(Method::GET, &format!("{t}/sites/{}/commissioning", site.id), Some(&admin), NO_BODY).await.unwrap();
    let stored = comm.items.iter().find(|i| i.category == DataCategory::WalkerHitch).expect("the stored item is on the record");
    assert_eq!((stored.scope_id.as_str(), stored.status), (resident.id.as_str(), ItemStatus::Collected));
    let spec = comm.catalogue.iter().find(|s| s.category == DataCategory::WalkerHitch).unwrap();
    assert!(spec.retired && !spec.required_for_live, "listed as retired, never required");
    assert!(!comm.blockers.iter().any(|b| b.missing.contains(&DataCategory::WalkerHitch)));
    // No path records or signs off a hitch any more.
    let fitted = SubmitItemRequest { category: DataCategory::WalkerHitch, scope_id: resident.id.clone(), value: hitch.to_string() };
    let (code, why) = h.refusal(Method::POST, &format!("{t}/sites/{}/commissioning", site.id), &admin, &fitted).await;
    assert!(code == 400 && why.contains("retired"), "{code} {why}");
    let (code, why) = h.refusal(Method::POST, &format!("{t}/commissioning/{}/sign-off", stored.id), &admin, &serde_json::json!({})).await;
    assert!(code == 409 && why.contains("retired"), "{code} {why}");
    // Commissioning: supply every blocker with the role that signs it off, or sign off what onboarding collected.
    let room_node_id = a.apartment.devices.iter().find(|d| d.kind == DeviceKind::RoomNode).unwrap().id.clone();
    let report = |procedure: &str| {
        serde_json::json!({"procedure": procedure, "recordRef": "COMM-001", "values": [{"name": "check", "value": 1.0, "unit": "1"}], "passed": true})
            .to_string()
    };
    let value_of = |c: DataCategory| -> String {
        match c {
            DataCategory::AlarmThresholds => serde_json::to_string(&AlarmThresholdsValue {
                night_start: "21:00".into(),
                night_end: "07:00".into(),
                // The product defaults for the debounce and the exit dwell; the care plan sets the rest.
                debounce_s: None,
                aid_reach_m: Some(1.0),
                wander_risk: true,
                // Their falls assessment asks for staff at a night-time bed exit.
                bed_exit_call_at_night: true,
                apartment_door_alert: true,
                exit_dwell_s: None,
                long_bathroom_min: 20.0,
                care_plan_ref: "Care plan 2026-11, falls section".into(),
            })
            .unwrap(),
            DataCategory::Consent => serde_json::to_string(&ConsentValue {
                care_monitoring: true,
                emergency_video: false,
                product_improvement: false,
                given_by: "Resident".into(),
                document_ref: "Consent form 7".into(),
            })
            .unwrap(),
            DataCategory::StaffRoster => serde_json::to_string(&StaffRosterValue {
                shifts: vec![ShiftValue { name: "Night".into(), start: "21:00".into(), end: "07:00".into(), staff: vec!["mai".into()] }],
            })
            .unwrap(),
            DataCategory::DispatchPolicy => serde_json::to_string(&DispatchPolicyValue {
                call_staff_for: vec![EventKind::Fall, EventKind::BedExit],
                assignment: Assignment::NotifyAll,
                escalate_after_s: 120.0,
            })
            .unwrap(),
            // The installer's survey of the room node on the floor plan, facing as designed.
            DataCategory::SensorPlacement => serde_json::to_string(&SensorPlacementValue {
                position: [2.9, 0.1, 2.36],
                heading_deg: 135.0,
                tolerance_cm: 2.0,
                surveyed_by: "Installer".into(),
            })
            .unwrap(),
            // Entered by staff for the confirmed floor plan, in its one room (4 m x 3.5 m).
            DataCategory::CarePlaces => serde_json::to_string(&CarePlacesValue {
                map_id: confirmed.id.clone(),
                version: confirmed.version,
                places: ApartmentPlaces { dock: [0.4, 1.7, 0.0], wait_point: [3.0, 1.0], aid_bedside: [1.85, 1.9], stand_up: [1.3, 1.95], aid_parked_yaw: 0.0 },
            })
            .unwrap(),
            DataCategory::RobotMap => serde_json::json!({"from": "installer survey", "occupancy": "from the floor plan"}).to_string(),
            other => report(&format!("{other:?} procedure v1")),
        }
    };
    let comm: CommissioningView = h.call(Method::GET, &format!("{t}/sites/{}/commissioning", site.id), Some(&admin), NO_BODY).await.unwrap();
    let blockers = comm.blockers.iter().find(|b| b.apartment_id == apt).unwrap().missing.clone();
    assert!(blockers.contains(&DataCategory::SensorPlacement) && !blockers.contains(&DataCategory::ResidentProfile));
    assert!(blockers.contains(&DataCategory::ExitsConfirmed), "nothing confirms the exits but the check on site");
    // Every other blocker first: the exits are checked last, below.
    for c in blockers.into_iter().filter(|c| *c != DataCategory::ExitsConfirmed) {
        let spec = comm.catalogue.iter().find(|s| s.category == c).unwrap();
        let signer = if spec.sign_off == MemberRole::Nurse { &nurse } else { &admin };
        let scope = match spec.scope {
            CategoryScope::Site | CategoryScope::Release => site.id.clone(),
            CategoryScope::Apartment => apt.clone(),
            CategoryScope::Resident => resident.id.clone(),
            CategoryScope::Device => room_node_id.clone(),
        };
        let existing = comm.items.iter().find(|i| i.category == c && i.scope_id == scope && i.status == ItemStatus::Collected);
        match existing {
            Some(item) => {
                let _: CommissioningItemView =
                    h.call(Method::POST, &format!("{t}/commissioning/{}/sign-off", item.id), Some(signer), NO_BODY).await.unwrap();
            }
            None => {
                // The rooms' step-downs are checked against the confirmed map, room by room.
                let value = if c == DataCategory::StepDownsConfirmed {
                    let sd = comm.step_downs.iter().find(|s| s.apartment_id == apt).unwrap();
                    serde_json::to_string(&StepDownsConfirmedValue {
                        map_id: sd.map_id.clone().unwrap(),
                        version: sd.version.unwrap(),
                        rooms: sd.rooms.iter().map(|r| RoomStepCheck { room_id: r.room_id.clone(), no_step_down: true }).collect(),
                        thresholds_removed: true,
                        checked_by: "Installer".into(),
                    })
                    .unwrap()
                } else {
                    value_of(c)
                };
                let _: CommissioningView = h
                    .call(
                        Method::POST,
                        &format!("{t}/sites/{}/commissioning", site.id),
                        Some(signer),
                        Some(&SubmitItemRequest { category: c, scope_id: scope, value }),
                    )
                    .await
                    .unwrap();
            }
        }
    }
    // A nurse cannot sign off a technical item, nor an admin a clinical one.
    let bad = SubmitItemRequest { category: DataCategory::AlarmThresholds, scope_id: resident.id.clone(), value: "{\"nightStart\": \"25:00\"}".into() };
    assert_eq!(h.call::<CommissioningView>(Method::POST, &format!("{t}/sites/{}/commissioning", site.id), Some(&nurse), Some(&bad)).await.unwrap_err().status, 400);
    // Everything else is signed off, and the apartment still waits: its exits are not checked, and
    // the record lists its one door out and the unlisted windows as UNWATCHED.
    let a: ApartmentTimeline = h.call(Method::GET, &format!("{t}/apartments/{apt}"), Some(&admin), NO_BODY).await.unwrap();
    assert_eq!((a.apartment.status, a.apartment.blockers.clone()), (ApartmentStatus::Commissioning, vec![DataCategory::ExitsConfirmed]));
    let exits_of = |c: &CommissioningView| c.exits.iter().find(|e| e.apartment_id == apt).unwrap().clone();
    let comm: CommissioningView = h.call(Method::GET, &format!("{t}/sites/{}/commissioning", site.id), Some(&admin), NO_BODY).await.unwrap();
    let ex = exits_of(&comm);
    assert_eq!((ex.status, ex.map_id.as_deref(), ex.version, ex.windows_known), (ItemStatus::Missing, Some(confirmed.id.as_str()), Some(1), false));
    assert_eq!(
        ex.zones.iter().map(|z| (z.zone_id.as_str(), z.window.as_deref(), z.watch)).collect::<Vec<_>>(),
        [(keep[1].as_str(), None, ExitWatch::Unwatched)],
        "the entrance, a door, unwatched"
    );
    // The installer records the check (an admin: recorded, not signed off); still waiting, still unwatched.
    let checked = ExitsConfirmedValue {
        map_id: confirmed.id.clone(),
        version: confirmed.version,
        doors: ex.zones.iter().map(|z| ExitDoor { zone_id: z.zone_id.clone(), label: z.label.clone(), polygon: z.polygon.clone(), origin: z.origin }).collect(),
        windows: Vec::new(),
        no_ground_floor_bedroom_windows: true,
        confirmed_by: "Installer A. Berg".into(),
    };
    let submit = SubmitItemRequest { category: DataCategory::ExitsConfirmed, scope_id: apt.clone(), value: serde_json::to_string(&checked).unwrap() };
    let comm: CommissioningView = h.call(Method::POST, &format!("{t}/sites/{}/commissioning", site.id), Some(&admin), Some(&submit)).await.unwrap();
    let ex = exits_of(&comm);
    assert_eq!((ex.status, ex.windows_known, ex.zones[0].watch), (ItemStatus::Collected, true, ExitWatch::Unwatched));
    let a: ApartmentTimeline = h.call(Method::GET, &format!("{t}/apartments/{apt}"), Some(&admin), NO_BODY).await.unwrap();
    assert_eq!((a.apartment.status, a.apartment.blockers.clone()), (ApartmentStatus::Commissioning, vec![DataCategory::ExitsConfirmed]));
    // A nurse signs it off (an admin may not): the door is confirmed and the apartment goes live.
    let item = comm.items.iter().find(|i| i.category == DataCategory::ExitsConfirmed && i.scope_id == apt).unwrap();
    assert_eq!(h.status(Method::POST, &format!("{t}/commissioning/{}/sign-off", item.id), Some(&admin), None).await, 403);
    let _: CommissioningItemView = h.call(Method::POST, &format!("{t}/commissioning/{}/sign-off", item.id), Some(&nurse), NO_BODY).await.unwrap();
    let comm: CommissioningView = h.call(Method::GET, &format!("{t}/sites/{}/commissioning", site.id), Some(&admin), NO_BODY).await.unwrap();
    let ex = exits_of(&comm);
    assert_eq!((ex.status, ex.zones[0].watch), (ItemStatus::SignedOff, ExitWatch::Confirmed));
    let a: ApartmentTimeline = h.call(Method::GET, &format!("{t}/apartments/{apt}"), Some(&admin), NO_BODY).await.unwrap();
    assert_eq!(a.apartment.blockers, Vec::<DataCategory>::new());
    assert_eq!(a.apartment.status, ApartmentStatus::Live);
    // The installer's survey places the room node's camera on the confirmed floor plan (the site plan's own frame).
    let node = a.apartment.devices.iter().find(|d| d.kind == DeviceKind::RoomNode).unwrap();
    let placed = &a.apartment.map.as_ref().unwrap().sensors;
    assert_eq!(placed.len(), 1);
    assert_eq!(
        (placed[0].device_id.as_str(), placed[0].kind, placed[0].method.as_str(), placed[0].position),
        (node.serial.as_str(), SensorKind::CeilingCamera, SURVEY_METHOD, [2.9, 0.1, 2.36])
    );

    // Uplink: a heartbeat, a bed exit, a robot dispatch, a fall, breathing, and
    // the room node's record of the episode they raised (bed exit, then the fall as headline).
    h.clock.advance_to(h.clock.now() + Duration::minutes(1));
    let at = |s: i64| (h.clock.now() + Duration::seconds(s)).timestamp_millis();
    // Each message at its device time after the night's start (the clock is moved past them first).
    let up = |seq: u64, source: &str, t: f64, body: UplinkBody| Uplink { seq, source: source.into(), device_t: MonoS::new(t), at_unix_ms: at(t as i64 - 60), body };
    let mut rec = record(&rn.serial, &[(10.0, EventKind::BedExit, Severity::Alert), (20.0, EventKind::Fall, Severity::Alarm)], &[0, 1]);
    rec.responses.push(EpisodeResponse { t: MonoS::new(10.0), kind: EventKind::RobotDispatched, source: rb.serial.clone() });
    let batch = UplinkBatch {
        messages: vec![
            up(1, &rn.serial, 0.0, UplinkBody::Heartbeat { firmware: "vigil 0.1.0".into(), uptime_s: 0.0, os: "QNX 8.0".into() }),
            up(2, &rn.serial, 10.0, UplinkBody::Event { kind: EventKind::BedExit, severity: Severity::Alert, message: "Out of bed".into(), state: Some(vigil_core::state::PersonState::Standing) }),
            up(1, &rb.serial, 10.0, UplinkBody::Event { kind: EventKind::RobotDispatched, severity: Severity::Info, message: "Robot going".into(), state: None }),
            up(3, &rn.serial, 20.0, UplinkBody::Event { kind: EventKind::Fall, severity: Severity::Alarm, message: "On the floor".into(), state: Some(vigil_core::state::PersonState::LyingOnFloor) }),
            up(4, &rn.serial, 20.0, UplinkBody::Episode { episode: rec.clone() }),
            up(5, &rn.serial, 30.0, UplinkBody::Breathing { rate_bpm: 14.5, quality: 9.0, distance_m: 1.6 }),
            up(2, &rb.serial, 30.0, UplinkBody::Robot { mode: vigil_core::robot::RobotMode::Responding, light: vigil_core::robot::LightMode::Talking, towing: false, shutter_open: Some(false), battery_pct: Some(88.0) }),
        ],
    };
    let ack = uplink(&h, &cred, batch.messages.clone()).await;
    assert_eq!((ack.accepted, ack.duplicates, ack.commands.len()), (7, 0, 0));
    let again = uplink(&h, &cred, batch.messages.clone()).await;
    assert_eq!((again.accepted, again.duplicates), (0, 7), "a resent batch is recognised");
    // A refused message is answered in the ack, leaves nothing behind and does not consume its seq.
    let staff_kind = up(6, &rn.serial, 31.0, UplinkBody::Event { kind: EventKind::Resolved, severity: Severity::Info, message: "x".into(), state: None });
    assert_eq!(refused(&h, &cred, staff_kind).await.0, RejectionCode::WrongKind, "staff actions come from staff");
    let breath = |seq: u64, source: &str| up(seq, source, 31.0, UplinkBody::Breathing { rate_bpm: 1.0, quality: 1.0, distance_m: 1.0 });
    assert_eq!(refused(&h, &cred, breath(1, "VRN-OTHER1")).await.0, RejectionCode::UnknownSource);
    let from_robot = up(3, &rb.serial, 31.0, UplinkBody::Episode { episode: rec.clone() });
    assert_eq!(refused(&h, &cred, from_robot).await.0, RejectionCode::WrongKind, "episodes come from room nodes");
    let mixed = uplink(&h, &cred, vec![breath(0, &rn.serial), breath(2, &rn.serial), breath(1, "VRN-OTHER1")]).await;
    assert_eq!((mixed.accepted, mixed.duplicates), (0, 1));
    assert_eq!(
        mixed.rejected.iter().map(|r| (r.source.as_str(), r.seq, r.code)).collect::<Vec<_>>(),
        vec![(rn.serial.as_str(), 0, RejectionCode::Invalid), ("VRN-OTHER1", 1, RejectionCode::UnknownSource)],
        "each refusal in batch order, the rest of the batch still counted"
    );

    let alarms_of = || async { h.call::<Vec<AlarmView>>(Method::GET, &format!("{t}/sites/{}/alarms", site.id), Some(&nurse), NO_BODY).await.unwrap() };
    let alarms = alarms_of().await;
    assert_eq!(alarms.len(), 1);
    let al = &alarms[0];
    assert_eq!((al.trigger_kind, al.headline_kind, al.severity), (EventKind::BedExit, EventKind::Fall, Severity::Alarm));
    assert_eq!((al.source.as_str(), al.episode), (rn.serial.as_str(), EpisodeKey { boot: 3, nonce: rec.boot_nonce, id: 1 }));
    // The robot was dispatched before the fall became the headline, so it does not count for it.
    assert_eq!((al.stage, al.robot_dispatched_at.as_deref()), (AlarmStage::Raised, None));
    assert_eq!(al.raised_at, vigil_cloud::clock::rfc3339(Utc.timestamp_millis_opt(at(10 - 60)).unwrap()), "node times on the wall clock");

    // Staff: each action is a signed command for the room node, answered by it.
    let p = format!("{t}/alarms/{}", al.id);
    let q: CommandQueued = h.call(Method::POST, &format!("{p}/ack"), Some(&nurse), NO_BODY).await.unwrap();
    assert_eq!(q.seq, 1);
    let retry: CommandQueued =
        h.call(Method::POST, &format!("{p}/ack"), Some(&nurse), Some(&StaffActionRequest { command_id: Some(q.command_id.clone()) })).await.unwrap();
    assert_eq!(retry, q, "a retried tap is the same command");
    let reuse = serde_json::json!({ "commandId": q.command_id });
    assert_eq!(h.status(Method::POST, &format!("{p}/arrive"), Some(&nurse), Some(reuse)).await, 409, "a command id names one action");
    let pending = alarms_of().await;
    assert_eq!((pending[0].stage, pending[0].commands.len(), pending[0].commands[0].outcome.as_ref()), (AlarmStage::Raised, 1, None));
    // The gateway's next uplink (an empty batch is a poll) carries it, signed for the room node.
    let poll = uplink(&h, &cred, vec![]).await;
    assert_eq!(poll.commands.len(), 1);
    let cmd = &poll.commands[0];
    assert!(signed_by(&h.command_key, cmd), "signed with the service's command key");
    assert_eq!((cmd.body.target.as_str(), cmd.body.claim, cmd.body.seq, cmd.body.action, cmd.body.episode), (rn.serial.as_str(), 1, 1, StaffActionKind::Acknowledge, al.episode), "first claim, first command");
    assert_eq!(cmd.body.expires_at_ms - cmd.body.issued_at_ms, 15 * 60 * 1000);
    // The node applies it and reports the record; the record answers the command.
    rec.acknowledged_t = Some(MonoS::new(40.0));
    rec.acknowledged_by = Some(cmd.body.actor.clone());
    rec.applied_commands.push(cmd.body.id.clone());
    let after = uplink(&h, &cred, vec![up(6, &rn.serial, 40.0, UplinkBody::Episode { episode: rec.clone() })]).await;
    assert_eq!(after.accepted, 1, "seq 6 was not consumed by the refused staff action");
    assert!(after.commands.is_empty(), "answered: no longer relayed");
    let acked = &alarms_of().await[0];
    assert_eq!((acked.stage, acked.acknowledged_by.as_deref()), (AlarmStage::Acknowledged, Some("Mai")));
    assert_eq!((acked.commands[0].outcome.clone(), acked.commands[0].by.as_str()), (Some(CommandOutcome::Applied), "Mai"));
    // Arrive and resolve the same way; the node records the post-fall checks.
    let checks = PostFallChecks {
        fracture_signs: false,
        spinal_injury_signs: false,
        moved: MoveMethod::StaffAssisted,
        medical_examination_by: "Night nurse, at 02:30".into(),
        head_injury_suspected: false,
    };
    let q2: CommandQueued = h.call(Method::POST, &format!("{p}/arrive"), Some(&nurse), NO_BODY).await.unwrap();
    let resolve = ResolveAlarmRequest { note: "Back in bed".into(), post_fall: Some(checks.clone()), command_id: None };
    let q3: CommandQueued = h.call(Method::POST, &format!("{p}/resolve"), Some(&nurse), Some(&resolve)).await.unwrap();
    assert_eq!((q2.seq, q3.seq), (2, 3), "per room node, in the order staff acted");
    let poll = uplink(&h, &cred, vec![]).await;
    assert_eq!(poll.commands.iter().map(|c| c.body.seq).collect::<Vec<_>>(), vec![2, 3]);
    assert_eq!(poll.commands[1].body.post_fall.as_ref(), Some(&checks), "the checks travel with the resolve");
    rec.arrived_t = Some(MonoS::new(50.0));
    rec.arrived_by = Some(cmd.body.actor.clone());
    rec.applied_commands.push(q2.command_id.clone());
    let _ = uplink(&h, &cred, vec![up(7, &rn.serial, 50.0, UplinkBody::Episode { episode: rec.clone() })]).await;
    rec.resolved_t = Some(MonoS::new(60.0));
    rec.resolved_by = Some(cmd.body.actor.clone());
    rec.resolution = Some(EpisodeResolution::Staff);
    rec.post_fall = Some(checks.clone());
    rec.applied_commands.push(q3.command_id.clone());
    let _ = uplink(&h, &cred, vec![up(8, &rn.serial, 60.0, UplinkBody::Episode { episode: rec.clone() })]).await;
    let done = &alarms_of().await[0];
    assert_eq!((done.stage, done.resolution, done.resolved_by.as_deref()), (AlarmStage::Resolved, Some(EpisodeResolution::Staff), Some("Mai")));
    assert_eq!(done.post_fall.as_ref(), Some(&checks));
    assert!(done.commands.iter().all(|c| c.outcome == Some(CommandOutcome::Applied)));
    assert_eq!(done.commands[2].note.as_deref(), Some("Back in bed"));
    let stages: Vec<AlarmStage> = done.changes.iter().map(|c| c.stage).collect();
    use AlarmStage::*;
    assert_eq!(stages, vec![Raised, Acknowledged, StaffPresent, Resolved], "one change per report that moved the stage");

    let a: ApartmentTimeline = h.call(Method::GET, &format!("{t}/apartments/{apt}"), Some(&nurse), NO_BODY).await.unwrap();
    assert_eq!(a.events.len(), 3, "bed exit, dispatch, fall: staff actions are on the episode, not events");
    assert_eq!(a.breathing.len(), 1);
    assert_eq!(a.apartment.last_state.as_ref().unwrap().state, vigil_core::state::PersonState::LyingOnFloor);
    assert_eq!(a.apartment.robot.as_ref().unwrap().mode, vigil_core::robot::RobotMode::Responding);
    assert!(a.apartment.devices.iter().all(|d| d.online && d.state == ClaimState::Active));
    assert!(a.apartment.open_alarm.is_none());

    // The change feed: every change in order, an ETag, 304 when nothing is new.
    let feed: ChangeFeed = h.call(Method::GET, &format!("{t}/changes?after=0"), Some(&nurse), NO_BODY).await.unwrap();
    assert!(!feed.reload && !feed.more);
    assert!(feed.messages.iter().any(|m| matches!(m, LiveMessage::Alarm { alarm } if alarm.stage == AlarmStage::Resolved)));
    let (code, _) = h.api.call(Method::GET, &format!("{t}/changes?after={}", feed.cursor), &[("authorization", &bearer(&nurse))], None).await.unwrap();
    assert_eq!(code, 200);
    let tid: TenantView = h.call(Method::GET, t, Some(&nurse), NO_BODY).await.unwrap();
    let tag = format!("W/\"{}-{}\"", tid.id, feed.cursor);
    let (code, _) = h
        .api
        .call(Method::GET, &format!("{t}/changes?after={}", feed.cursor), &[("authorization", &bearer(&nurse)), ("if-none-match", &tag)], None)
        .await
        .unwrap();
    assert_eq!(code, 304);

    // Family: their resident only, staff names hidden; nothing organisation-wide.
    let fam = h.account("daughter@family.example", "Daughter").await;
    let _: MemberView = h
        .call(Method::POST, &format!("{t}/members"), Some(&admin), Some(&AddMemberRequest { email: "daughter@family.example".into(), role: MemberRole::Family, resident_id: Some(resident.id.clone()) }))
        .await
        .unwrap();
    let fv: FamilyView = h.call(Method::GET, &format!("{t}/family"), Some(&fam), NO_BODY).await.unwrap();
    assert_eq!(fv.resident.id, resident.id);
    assert_eq!(fv.calls.len(), 1);
    assert_eq!((fv.calls[0].headline_kind, fv.calls[0].staff_arrived_at.is_some()), (EventKind::Fall, true), "when care staff came");
    assert!(!serde_json::to_string(&fv).unwrap().contains("Mai"), "never who, nor the notes");
    assert_eq!(h.status(Method::GET, &format!("{t}/sites/{}/events", site.id), Some(&fam), None).await, 403);
    assert_eq!(h.status(Method::GET, &format!("{t}/audit"), Some(&nurse), None).await, 403, "the audit log is for admins");
    let audit: Vec<AuditEntry> = h.call(Method::GET, &format!("{t}/audit"), Some(&admin), NO_BODY).await.unwrap();
    for action in ["device.claim", "device.bootstrap", "map.upload", "map.confirm", "resident.admit", "alarm.acknowledge", "alarm.arrive", "alarm.resolve"] {
        assert!(audit.iter().any(|e| e.action == action), "audit has {action}");
    }
    // The audit log is append-only, even for the tenant's own transaction.
    let mut tx = tenant_tx(&h.pool, tid.id.parse().unwrap()).await.unwrap();
    assert!(sqlx::query("update audit_log set actor = 'x'").execute(&mut *tx).await.is_err());
    drop(tx);

    // Retiring the gateway revokes its credential.
    let devices: Vec<DeviceView> = h.call(Method::GET, &format!("{t}/devices"), Some(&admin), NO_BODY).await.unwrap();
    let gw_id = devices.iter().find(|d| d.kind == DeviceKind::Gateway).unwrap().id.clone();
    let _: DeviceView = h.call(Method::POST, &format!("{t}/devices/{gw_id}/retire"), Some(&admin), NO_BODY).await.unwrap();
    let empty = UplinkBatch { messages: vec![] };
    assert_eq!(h.api.call(Method::POST, "/device/v1/uplink", &[("authorization", &cred)], Some(serde_json::to_vec(&empty).unwrap())).await.unwrap().0, 401);

    // Retention: a year and a day later the care data is gone, the audit log stays.
    let deleted = purge_expired(&h.pool, Utc::now() + Duration::days(366)).await.unwrap();
    assert!(deleted >= 3 + 1 + 1 + 1, "events, breathing, robot status and the resolved episode purged ({deleted})");
    let a: ApartmentTimeline = h.call(Method::GET, &format!("{t}/apartments/{apt}"), Some(&nurse), NO_BODY).await.unwrap();
    assert!(a.events.is_empty() && a.breathing.is_empty() && a.alarms.is_empty());
}

/// The map review and the exits (ledger N-22): every zone needs a decision
/// (none is kept by default), staff add the exit the map missed and correct
/// a zone's polygon, the devices get the confirmed zones and never a
/// rejected one, provenance is in the audit log and the Zones item, and the
/// exits are confirmed on site against the confirmed version.
#[tokio::test]
async fn every_zone_is_decided_and_the_exits_are_confirmed_on_site() {
    let h = harness().await;
    let admin = h.account("admin@exits.example", "Admin").await;
    h.tenant(&admin, "exits").await;
    let (site, apts) = site(&h, &admin, "exits", 2).await;
    let t = "/api/v1/t/exits";
    let apt = apts[0].id.clone();
    let nurse = h.account("nurse@exits.example", "Nia").await;
    let carer = h.account("carer@exits.example", "Cai").await;
    for (email, role) in [("nurse@exits.example", MemberRole::Nurse), ("carer@exits.example", MemberRole::Carer)] {
        let _: MemberView =
            h.call(Method::POST, &format!("{t}/members"), Some(&admin), Some(&AddMemberRequest { email: email.into(), role, resident_id: None })).await.unwrap();
    }
    let now = Utc::now();
    let gw = register(&h.pool, "VGW-X0001", DeviceKind::Gateway, "gateway", now).await.unwrap();
    let rn = register(&h.pool, "VRN-X0001", DeviceKind::RoomNode, "room node", now).await.unwrap();
    claim(&h, &admin, "exits", &gw, &site.id, None).await.unwrap();
    claim(&h, &admin, "exits", &rn, &site.id, Some(&apt)).await.unwrap();
    let boot: BootstrapReply = h
        .api
        .json(Method::POST, "/device/v1/bootstrap", &[("x-vigil-serial", &gw.serial), ("authorization", &format!("Factory {}", gw.factory_secret))], NO_BODY)
        .await
        .unwrap();
    let cred = format!("Device {}", boot.credential.unwrap());

    // The map proposes the bed exit, the entrance (its zone a little short) and a "door" that is
    // not there; it misses the patio door. Nothing is decided yet.
    let plan = layout_doc_with(vec![bed_exit(), exit_zone("apt-1/entrance", 1.0, 1.7), exit_zone("apt-1/not-a-door", 3.0, 3.8)]);
    let import = FloorPlanImport { format: FLOOR_PLAN_FORMAT.into(), document: plan.clone() };
    let map: MapVersionView = h.call(Method::POST, &format!("{t}/apartments/{apt}/maps"), Some(&admin), Some(&import)).await.unwrap();
    assert!(map.zones.iter().all(|z| !z.confirmed), "every proposal starts undecided");
    let [bed, entrance, false_door] = [0, 1, 2].map(|i| map.zones[i].id.clone());
    let confirm = format!("{t}/maps/{}/confirm", map.id);
    let decide = |keep: &[&String], reject: &[&String]| {
        ConfirmMapRequest { zone_ids: keep.iter().map(|z| z.to_string()).collect(), rejected_zone_ids: reject.iter().map(|z| z.to_string()).collect() }
    };

    // (1) A confirmation with a zone undecided is refused, and so is one with nothing decided.
    let (code, why) = h.refusal(Method::POST, &confirm, &nurse, &decide(&[&bed, &entrance], &[])).await;
    assert_eq!(code, 400);
    assert!(why.contains("1 of the map's 3 zones are undecided") && why.contains(false_door.as_str()), "{why}");
    assert_eq!(h.refusal(Method::POST, &confirm, &nurse, &decide(&[], &[])).await.0, 400, "nothing is kept by default");
    assert_eq!(h.refusal(Method::POST, &confirm, &nurse, &decide(&[&bed, &entrance, &false_door], &[&false_door])).await.0, 400, "both");
    let other = uuid::Uuid::new_v4().to_string();
    assert_eq!(h.refusal(Method::POST, &confirm, &nurse, &decide(&[&bed, &entrance, &other], &[&false_door])).await.0, 400, "unknown zone");
    // (2) The shape from before every zone needed a decision is refused with a 400 that says so.
    let (code, why) = h.refusal(Method::POST, &confirm, &nurse, &serde_json::json!({ "zoneIds": [bed, entrance, false_door] })).await;
    assert_eq!(code, 400);
    assert!(why.contains("rejectedZoneIds") && why.contains("reload"), "{why}");
    assert_eq!(h.refusal(Method::POST, &confirm, &carer, &decide(&[&bed, &entrance], &[&false_door])).await.0, 403, "a carer does no clinical work");
    let a: ApartmentTimeline = h.call(Method::GET, &format!("{t}/apartments/{apt}"), Some(&admin), NO_BODY).await.unwrap();
    assert_eq!((a.apartment.status, a.apartment.draft_map.as_ref().map(|m| m.status)), (ApartmentStatus::Review, Some(MapStatus::Draft)), "still a draft");

    // (b1) The patio door the scan missed, and the exit zone of a bedroom window with no secure measure.
    let zones = format!("{t}/maps/{}/zones", map.id);
    let add = |label: &str, polygon: Vec<P2>| AddZoneRequest { kind: ZoneKind::ApartmentExit, label: label.into(), polygon };
    let patio_poly: Vec<P2> = vec![[0.0, 1.0], [0.5, 1.0], [0.5, 2.6], [0.0, 2.6]];
    assert_eq!(h.refusal(Method::POST, &zones, &carer, &add("Patio door", patio_poly.clone())).await.0, 403);
    assert_eq!(h.refusal(Method::POST, &zones, &nurse, &add("Patio door", vec![[0.0, 1.0], [0.5, 1.0]])).await.0, 400, "two points");
    assert_eq!(h.refusal(Method::POST, &zones, &nurse, &add("Patio door", vec![[0.0, 0.0], [1.0, 1.0], [2.0, 2.0]])).await.0, 400, "no area");
    assert_eq!(h.refusal(Method::POST, &zones, &nurse, &add("  ", patio_poly.clone())).await.0, 400, "a label");
    let with_patio: MapVersionView = h.call(Method::POST, &zones, Some(&nurse), Some(&add("Patio door", patio_poly.clone()))).await.unwrap();
    let patio = with_patio.zones.last().unwrap().clone();
    assert_eq!((with_patio.zones.len(), patio.kind.as_str(), patio.label.as_str(), patio.confirmed), (4, "ApartmentExit", "Patio door", false));
    assert_eq!(patio.polygon, patio_poly);
    let window_poly: Vec<P2> = vec![[4.0, 1.5], [4.0, 2.5], [3.5, 2.5], [3.5, 1.5]];
    let with_window: MapVersionView = h.call(Method::POST, &zones, Some(&admin), Some(&add("Bedroom window, garden side", window_poly))).await.unwrap();
    let window_zone = with_window.zones.last().unwrap().id.clone();
    // (b2) The entrance's zone corrected to the doorway's full width: the polygon round-trips.
    let fixed: Vec<P2> = vec![[1.0, 0.0], [1.9, 0.0], [1.9, 0.5], [1.0, 0.5]];
    let edit_path = format!("{t}/maps/{}/zones/{entrance}", map.id);
    assert_eq!(h.refusal(Method::PATCH, &edit_path, &nurse, &EditZoneRequest { polygon: vec![[1.0, 0.0]; 3] }).await.0, 400);
    assert_eq!(h.refusal(Method::PATCH, &format!("{t}/maps/{}/zones/{other}", map.id), &nurse, &EditZoneRequest { polygon: fixed.clone() }).await.0, 404);
    let edited: MapVersionView = h.call(Method::PATCH, &edit_path, Some(&nurse), Some(&EditZoneRequest { polygon: fixed.clone() })).await.unwrap();
    assert_eq!(edited.zones.iter().find(|z| z.id == entrance).unwrap().polygon, fixed);
    let a: ApartmentTimeline = h.call(Method::GET, &format!("{t}/apartments/{apt}"), Some(&admin), NO_BODY).await.unwrap();
    let draft = a.apartment.draft_map.unwrap();
    assert_eq!(draft.zones.iter().find(|z| z.id == entrance).unwrap().polygon, fixed, "read back as stored");
    assert!(draft.zones.iter().all(|z| !z.confirmed), "added and edited zones await a decision too");

    // The added zones need their decisions like the proposed ones.
    let (code, why) = h.refusal(Method::POST, &confirm, &nurse, &decide(&[&bed, &entrance], &[&false_door])).await;
    assert_eq!(code, 400);
    assert!(why.contains("2 of the map's 5 zones are undecided"), "{why}");
    let confirmed: MapVersionView =
        h.call(Method::POST, &confirm, Some(&nurse), Some(&decide(&[&bed, &entrance, &patio.id, &window_zone], &[&false_door]))).await.unwrap();
    assert_eq!(confirmed.status, MapStatus::Confirmed);
    let kept: Vec<String> = confirmed.zones.iter().map(|z| z.id.clone()).collect();
    assert_eq!(kept, [bed.clone(), entrance.clone(), patio.id.clone(), window_zone.clone()]);
    // A confirmed map's zones change only with a new version.
    assert_eq!(h.refusal(Method::POST, &zones, &nurse, &add("Patio door", patio_poly.clone())).await.0, 409);
    assert_eq!(h.refusal(Method::PATCH, &edit_path, &nurse, &EditZoneRequest { polygon: fixed.clone() }).await.0, 409);

    // (b3) Provenance: the audit log names each zone; the Zones item carries each zone's origin.
    let audit: Vec<AuditEntry> = h.call(Method::GET, &format!("{t}/audit"), Some(&admin), NO_BODY).await.unwrap();
    let logged = |action: &str, zone: &str| audit.iter().any(|e| e.action == action && e.target.starts_with(&format!("zone:{zone} ")));
    assert!(logged("zone.add", &patio.id) && logged("zone.add", &window_zone) && logged("zone.edit", &entrance) && logged("zone.reject", &false_door));
    assert!(!logged("zone.reject", &bed) && !audit.iter().any(|e| e.target.contains("Patio")), "no label in the audit log");
    let comm: CommissioningView = h.call(Method::GET, &format!("{t}/sites/{}/commissioning", site.id), Some(&admin), NO_BODY).await.unwrap();
    let zones_item = comm.items.iter().find(|i| i.category == DataCategory::Zones && i.scope_id == apt).unwrap();
    assert_eq!(zones_item.status, ItemStatus::SignedOff, "confirmed by a nurse");
    let v: serde_json::Value = serde_json::from_str(&zones_item.value).unwrap();
    let origins: Vec<(String, String, String)> = v["zones"]
        .as_array()
        .unwrap()
        .iter()
        .map(|z| (z["id"].as_str().unwrap().into(), z["origin"].as_str().unwrap().into(), z["label"].as_str().unwrap().into()))
        .collect();
    assert_eq!(
        origins,
        [
            (bed.clone(), "Proposed".into(), "Bed exit".into()),
            (entrance.clone(), "Edited".into(), "Apartment exit".into()),
            (patio.id.clone(), "Added".into(), "Patio door".into()),
            (window_zone.clone(), "Added".into(), "Bedroom window, garden side".into()),
        ]
    );
    assert_eq!(v["zones"][1]["polygon"], serde_json::json!(fixed), "the corrected polygon");

    // (3, 5) The devices get the confirmed zones: the added patio door is in, the rejected "door" is
    // not, though the document, as uploaded and named by its sha256, still holds it.
    let reply: DeviceMapReply =
        h.api.json(Method::GET, &format!("/device/v1/map?source={}", rn.serial), &[("authorization", &cred)], NO_BODY).await.unwrap();
    assert_eq!(reply.map.id, confirmed.id);
    assert_eq!(reply.map.zones.iter().map(|z| z.id.clone()).collect::<Vec<_>>(), kept);
    assert!(reply.map.zones.iter().all(|z| z.confirmed));
    assert_eq!(reply.map.zones.iter().find(|z| z.id == patio.id).unwrap().polygon, patio_poly, "the added exit");
    assert_eq!(reply.map.zones.iter().find(|z| z.id == entrance).unwrap().polygon, fixed, "the corrected entrance");
    assert_eq!(reply.document, plan, "the document as uploaded");
    assert_eq!(reply.map.sha256, vigil_cloud::ids::sha256_hex(plan.as_bytes()));
    let doc: Layout = serde_json::from_str(&reply.document).unwrap();
    let rejected_poly = exit_zone("", 3.0, 3.8).polygon;
    assert!(doc.zones.iter().any(|z| z.polygon == rejected_poly), "the document still proposes the rejected door");
    assert!(!reply.map.zones.iter().any(|z| z.polygon == rejected_poly), "the devices are not given it");

    // (6) The exits on the commissioning record: nothing checked, everything UNWATCHED.
    let exits = |c: &CommissioningView| c.exits.iter().find(|e| e.apartment_id == apt).unwrap().clone();
    let ex = exits(&comm);
    assert_eq!((ex.status, ex.version, ex.windows_known, ex.windows.len()), (ItemStatus::Missing, Some(1), false, 0));
    assert_eq!(
        ex.zones.iter().map(|z| (z.zone_id.clone(), z.origin, z.watch)).collect::<Vec<_>>(),
        [(entrance.clone(), ZoneOrigin::Edited, ExitWatch::Unwatched), (patio.id.clone(), ZoneOrigin::Added, ExitWatch::Unwatched), (window_zone.clone(), ZoneOrigin::Added, ExitWatch::Unwatched)]
    );
    let none_yet = comm.exits.iter().find(|e| e.apartment_id == apts[1].id).unwrap();
    assert_eq!((none_yet.map_id.as_ref(), none_yet.status, none_yet.zones.len()), (None, ItemStatus::Missing, 0), "no map: nothing to confirm yet");

    // (c1, c2) The check on site: two doors (the entrance and the patio door), the garden window with
    // no secure measure watched by its zone, the street window shuttered.
    let door = |z: &String| ExitDoor { zone_id: z.clone(), label: String::new(), polygon: Vec::new(), origin: ZoneOrigin::Proposed };
    let windows = vec![
        WindowCheck { name: "Bedroom window, garden side".into(), secure_measure: SecureMeasure::NoSecureMeasure, exit_zone_id: Some(window_zone.clone()) },
        WindowCheck { name: "Bedroom window, street side".into(), secure_measure: SecureMeasure::LockableLouvredShutters, exit_zone_id: None },
    ];
    let value = |doors: Vec<ExitDoor>, windows: Vec<WindowCheck>| ExitsConfirmedValue {
        map_id: confirmed.id.clone(),
        version: confirmed.version,
        no_ground_floor_bedroom_windows: windows.is_empty(),
        doors,
        windows,
        confirmed_by: "Installer A. Berg".into(),
    };
    let commissioning = format!("{t}/sites/{}/commissioning", site.id);
    let submit = |scope: &str, v: &ExitsConfirmedValue| SubmitItemRequest {
        category: DataCategory::ExitsConfirmed,
        scope_id: scope.into(),
        value: serde_json::to_string(v).unwrap(),
    };
    let good = value(vec![door(&entrance), door(&patio.id)], windows.clone());
    let refused = |v: ExitsConfirmedValue| {
        let s = submit(&apt, &v);
        let c = commissioning.clone();
        let h = &h;
        let nurse = nurse.clone();
        async move { h.refusal(Method::POST, &c, &nurse, &s).await }
    };
    assert_eq!(refused(value(vec![door(&entrance)], windows.clone())).await.0, 400, "the patio door left out");
    assert_eq!(refused(value(vec![door(&entrance), door(&patio.id), door(&window_zone)], windows.clone())).await.0, 400, "a window's zone is no door");
    assert_eq!(refused(value(vec![door(&entrance), door(&patio.id), door(&bed)], windows.clone())).await.0, 400, "not an exit zone");
    let mut no_zone = windows.clone();
    no_zone[0].exit_zone_id = None;
    let (code, why) = refused(value(vec![door(&entrance), door(&patio.id), door(&window_zone)], no_zone)).await;
    assert!(code == 400 && why.contains("add an exit zone"), "{why}");
    let mut silent = value(vec![door(&entrance), door(&patio.id), door(&window_zone)], Vec::new());
    silent.no_ground_floor_bedroom_windows = false;
    assert_eq!(refused(silent).await.0, 400, "an empty window list is not a statement");
    let mut stale = good.clone();
    stale.version = 2;
    assert_eq!(refused(stale).await.0, 409, "against the confirmed version");
    assert_eq!(h.refusal(Method::POST, &commissioning, &nurse, &submit(&apts[1].id, &good)).await.0, 409, "no confirmed map there");
    assert_eq!(h.refusal(Method::POST, &commissioning, &carer, &submit(&apt, &good)).await.0, 403);
    // Recorded by the admin: awaiting a nurse's sign-off, so still UNWATCHED.
    let comm: CommissioningView = h.call(Method::POST, &commissioning, Some(&admin), Some(&submit(&apt, &good))).await.unwrap();
    let ex = exits(&comm);
    assert_eq!((ex.status, ex.windows_known), (ItemStatus::Collected, true));
    assert!(ex.zones.iter().all(|z| z.watch == ExitWatch::Unwatched) && ex.windows.iter().all(|w| w.watch == ExitWatch::Unwatched));
    assert_eq!(
        ex.zones.iter().map(|z| (z.zone_id.clone(), z.window.clone())).collect::<Vec<_>>(),
        [(entrance.clone(), None), (patio.id.clone(), None), (window_zone.clone(), Some("Bedroom window, garden side".into()))]
    );
    // Stored with the doors as the zone rows hold them, and the map version they belong to.
    let item = comm.items.iter().find(|i| i.category == DataCategory::ExitsConfirmed && i.scope_id == apt).unwrap().clone();
    let stored: ExitsConfirmedValue = serde_json::from_str(&item.value).unwrap();
    assert_eq!((stored.map_id.as_str(), stored.version), (confirmed.id.as_str(), 1));
    assert_eq!(
        stored.doors.iter().map(|d| (d.zone_id.clone(), d.label.clone(), d.polygon.clone(), d.origin)).collect::<Vec<_>>(),
        [(entrance.clone(), "Apartment exit".into(), fixed.clone(), ZoneOrigin::Edited), (patio.id.clone(), "Patio door".into(), patio_poly.clone(), ZoneOrigin::Added)]
    );
    assert_eq!(stored.windows, windows);
    // A nurse signs it off: every door and window is confirmed.
    let _: CommissioningItemView = h.call(Method::POST, &format!("{t}/commissioning/{}/sign-off", item.id), Some(&nurse), NO_BODY).await.unwrap();
    let comm: CommissioningView = h.call(Method::GET, &commissioning, Some(&admin), NO_BODY).await.unwrap();
    let ex = exits(&comm);
    assert_eq!(ex.status, ItemStatus::SignedOff);
    assert!(ex.zones.iter().all(|z| z.watch == ExitWatch::Confirmed) && ex.windows.iter().all(|w| w.watch == ExitWatch::Confirmed));
    assert!(!comm.blockers.iter().find(|b| b.apartment_id == apt).unwrap().missing.contains(&DataCategory::ExitsConfirmed));

    // Re-commissioning: a newer map version confirmed reopens the exits (blocked, UNWATCHED again).
    let again: MapVersionView = h.call(Method::POST, &format!("{t}/apartments/{apt}/maps"), Some(&admin), Some(&import)).await.unwrap();
    let ids: Vec<&String> = again.zones.iter().map(|z| &z.id).collect();
    let _: MapVersionView =
        h.call(Method::POST, &format!("{t}/maps/{}/confirm", again.id), Some(&nurse), Some(&decide(&ids[..2], &ids[2..]))).await.unwrap();
    let comm: CommissioningView = h.call(Method::GET, &commissioning, Some(&admin), NO_BODY).await.unwrap();
    let ex = exits(&comm);
    assert_eq!((ex.status, ex.version, ex.windows_known), (ItemStatus::Missing, Some(2), false));
    assert!(ex.zones.iter().all(|z| z.watch == ExitWatch::Unwatched));
    assert!(comm.blockers.iter().find(|b| b.apartment_id == apt).unwrap().missing.contains(&DataCategory::ExitsConfirmed));
    let audit: Vec<AuditEntry> = h.call(Method::GET, &format!("{t}/audit"), Some(&admin), NO_BODY).await.unwrap();
    assert!(audit.iter().any(|e| e.action == "commissioning.reopen.ExitsConfirmed" && e.target == apt));
}

/// Ledger N-35 (interim): "This map is right" shows and decides only the
/// zones, so an admin's confirmation of a robot's map signs none of the other
/// items it records (layout, furniture, robot map), though an
/// admin holds their sign-off role. They wait for that admin's own sign-off.
#[tokio::test]
async fn an_admins_confirmation_signs_none_of_the_map_items_it_did_not_show() {
    let h = harness().await;
    let admin = h.account("admin@n35.example", "Ada").await;
    h.tenant(&admin, "n35").await;
    let (site, apts) = site(&h, &admin, "n35", 1).await;
    let t = "/api/v1/t/n35";
    let apt = apts[0].id.clone();
    // A robot's map: it records three map items at confirmation; its care
    // places are never copied from it (B31c), staff enter them.
    let robot_map = SiteMap {
        format: SITE_MAP_FORMAT.into(),
        space_id: "apt-1".into(),
        robot_id: "robot".into(),
        occupancy: OccupancyGrid::encode([0.0, 0.0], 0.04, 1, 1, [OccupancyState::Free]),
        ceiling_height_m: None,
        ceiling_lower_bound_m: None,
        rooms: vec![],
        walls: vec![],
        doors: vec![],
        furniture: vec![],
        zones: vec![],
        places: MappedPlaces { dock: [0.0; 3], bed_id: None, standing_at_bed: None, aid_bedside: None, wait_point: None, mattress_m: None },
        sensors: vec![],
        registration: None,
        mesh: None,
        quality: MappingQuality { outcome: "Complete".into(), duration_s: 0.0, distance_m: 0.0, keyframes: 0, loop_closures: 0, odometry_fallbacks: 0, free_m2: 0.0, back_on_dock: true },
        surfaces: MapSurfaces::default(),
    };
    let import = FloorPlanImport { format: SITE_MAP_FORMAT.into(), document: serde_json::to_string(&robot_map).unwrap() };
    let draft: MapVersionView = h.call(Method::POST, &format!("{t}/apartments/{apt}/maps"), Some(&admin), Some(&import)).await.unwrap();
    let none = ConfirmMapRequest { zone_ids: Vec::new(), rejected_zone_ids: Vec::new() };
    let _: MapVersionView = h.call(Method::POST, &format!("{t}/maps/{}/confirm", draft.id), Some(&admin), Some(&none)).await.unwrap();
    let comm: CommissioningView = h.call(Method::GET, &format!("{t}/sites/{}/commissioning", site.id), Some(&admin), NO_BODY).await.unwrap();
    let three = [DataCategory::BuildingLayout, DataCategory::Furniture, DataCategory::RobotMap];
    for c in three {
        let item = comm.items.iter().find(|i| i.category == c && i.scope_id == apt).unwrap_or_else(|| panic!("{c:?} recorded"));
        assert_eq!((item.status, item.signed_off_by.as_deref()), (ItemStatus::Collected, None), "{c:?} not signed at confirmation");
        assert_eq!(comm.catalogue.iter().find(|s| s.category == c).unwrap().sign_off, MemberRole::Admin, "an admin could sign {c:?}");
    }
    // Care places: nothing recorded, so nothing signed (Missing), and the apartment still waits on them.
    assert!(!comm.items.iter().any(|i| i.category == DataCategory::CarePlaces && i.scope_id == apt), "care places not copied at confirmation");
    assert_eq!(comm.catalogue.iter().find(|s| s.category == DataCategory::CarePlaces).unwrap().sign_off, MemberRole::Admin);
    let blockers = &comm.blockers.iter().find(|b| b.apartment_id == apt).unwrap().missing;
    assert!([DataCategory::BuildingLayout, DataCategory::Furniture, DataCategory::CarePlaces, DataCategory::RobotMap].iter().all(|c| blockers.contains(c)));
    // The admin's own, separate sign-off records them signed.
    let layout = comm.items.iter().find(|i| i.category == DataCategory::BuildingLayout && i.scope_id == apt).unwrap();
    let signed: CommissioningItemView = h.call(Method::POST, &format!("{t}/commissioning/{}/sign-off", layout.id), Some(&admin), NO_BODY).await.unwrap();
    assert_eq!((signed.status, signed.signed_off_by.as_deref()), (ItemStatus::SignedOff, Some("Ada")));
}

/// "No step-downs in robot zones confirmed" (ledger N-31): every room of the
/// confirmed map version, checked on site, blocks going live until an admin
/// signs it off, refuses a room with a step-down, and is reopened by a newer
/// confirmed version.
#[tokio::test]
async fn the_rooms_the_robot_drives_are_checked_for_step_downs() {
    let h = harness().await;
    let admin = h.account("admin@steps.example", "Admin").await;
    h.tenant(&admin, "steps").await;
    let (site, apts) = site(&h, &admin, "steps", 2).await;
    let t = "/api/v1/t/steps";
    let apt = apts[0].id.clone();
    let nurse = h.account("nurse@steps.example", "Nia").await;
    let _: MemberView = h
        .call(Method::POST, &format!("{t}/members"), Some(&admin), Some(&AddMemberRequest { email: "nurse@steps.example".into(), role: MemberRole::Nurse, resident_id: None }))
        .await
        .unwrap();
    // The site's gateway and the apartment's room node, to read the map as a device does.
    let now = Utc::now();
    let gw = register(&h.pool, "VGW-S0001", DeviceKind::Gateway, "gateway", now).await.unwrap();
    let rn = register(&h.pool, "VRN-S0001", DeviceKind::RoomNode, "room node", now).await.unwrap();
    claim(&h, &admin, "steps", &gw, &site.id, None).await.unwrap();
    claim(&h, &admin, "steps", &rn, &site.id, Some(&apt)).await.unwrap();
    let boot: BootstrapReply = h
        .api
        .json(Method::POST, "/device/v1/bootstrap", &[("x-vigil-serial", &gw.serial), ("authorization", &format!("Factory {}", gw.factory_secret))], NO_BODY)
        .await
        .unwrap();
    let cred = format!("Device {}", boot.credential.unwrap());
    let device_map = || async {
        h.api.json::<DeviceMapReply>(Method::GET, &format!("/device/v1/map?source={}", rn.serial), &[("authorization", &cred)], NO_BODY).await.unwrap()
    };
    // A floor plan with two rooms: the bedroom and its bathroom.
    let mut plan: Layout = serde_json::from_str(&layout_doc()).unwrap();
    plan.rooms.push(Room {
        id: "apt-1/bathroom".into(),
        name: "Bathroom".into(),
        kind: RoomKind::Bathroom,
        polygon: vec![[4.0, 0.0], [6.0, 0.0], [6.0, 2.0], [4.0, 2.0]],
        floor: FloorMaterial::Tile,
    });
    let import = FloorPlanImport { format: FLOOR_PLAN_FORMAT.into(), document: serde_json::to_string(&plan).unwrap() };
    let confirm_all = |m: &MapVersionView| ConfirmMapRequest { zone_ids: m.zones.iter().map(|z| z.id.clone()).collect(), rejected_zone_ids: Vec::new() };
    let draft: MapVersionView = h.call(Method::POST, &format!("{t}/apartments/{apt}/maps"), Some(&admin), Some(&import)).await.unwrap();
    // No keep-out zone is accepted yet, drawn or imported: the robot does not honour one (N-32).
    let keep_out = AddZoneRequest { kind: ZoneKind::KeepOut, label: "Stairs".into(), polygon: vec![[1.0, 1.0], [2.0, 1.0], [2.0, 2.0], [1.0, 2.0]] };
    let (code, why) = h.refusal(Method::POST, &format!("{t}/maps/{}/zones", draft.id), &nurse, &keep_out).await;
    assert!(code == 400 && why.contains("keep-out zones are not accepted yet"), "{code} {why}");
    let mut fenced = plan.clone();
    fenced.zones.push(Zone { id: "apt-1/stairs".into(), kind: ZoneKind::KeepOut, polygon: keep_out.polygon.clone() });
    let fenced = FloorPlanImport { format: FLOOR_PLAN_FORMAT.into(), document: serde_json::to_string(&fenced).unwrap() };
    assert_eq!(h.refusal(Method::POST, &format!("{t}/apartments/{apt}/maps"), &admin, &fenced).await.0, 400);
    let map: MapVersionView = h.call(Method::POST, &format!("{t}/maps/{}/confirm", draft.id), Some(&nurse), Some(&confirm_all(&draft))).await.unwrap();
    let commissioning = format!("{t}/sites/{}/commissioning", site.id);
    let of = |c: &CommissioningView| c.step_downs.iter().find(|s| s.apartment_id == apt).unwrap().clone();
    let blocked = |c: &CommissioningView| c.blockers.iter().find(|b| b.apartment_id == apt).unwrap().missing.contains(&DataCategory::StepDownsConfirmed);

    // Nothing checked: both rooms listed, unconfirmed, and the item blocks going live.
    let comm: CommissioningView = h.call(Method::GET, &commissioning, Some(&admin), NO_BODY).await.unwrap();
    let sd = of(&comm);
    assert_eq!((sd.status, sd.map_id.as_deref(), sd.version, sd.thresholds_removed), (ItemStatus::Missing, Some(map.id.as_str()), Some(1), false));
    assert_eq!(
        sd.rooms.iter().map(|r| (r.room_id.as_str(), r.label.as_str(), r.watch)).collect::<Vec<_>>(),
        [("apt-1/bedroom", "Bedroom", ExitWatch::Unwatched), ("apt-1/bathroom", "Bathroom", ExitWatch::Unwatched)]
    );
    assert!(blocked(&comm));
    let spec = comm.catalogue.iter().find(|s| s.category == DataCategory::StepDownsConfirmed).unwrap();
    assert_eq!((spec.scope, spec.required_for_live, spec.sign_off), (CategoryScope::Apartment, true, MemberRole::Admin));
    assert!(comm.step_downs.iter().find(|s| s.apartment_id == apts[1].id).is_some_and(|s| s.map_id.is_none() && s.rooms.is_empty()), "no map yet");

    // Each refusal names what is wrong.
    let value = |rooms: &[(&str, bool)], thresholds: bool, version: u32| StepDownsConfirmedValue {
        map_id: map.id.clone(),
        version,
        rooms: rooms.iter().map(|&(id, ok)| RoomStepCheck { room_id: id.into(), no_step_down: ok }).collect(),
        thresholds_removed: thresholds,
        checked_by: " Installer A. Berg ".into(),
    };
    let submit = |scope: &str, v: &StepDownsConfirmedValue| SubmitItemRequest {
        category: DataCategory::StepDownsConfirmed,
        scope_id: scope.into(),
        value: serde_json::to_string(v).unwrap(),
    };
    let both = [("apt-1/bathroom", true), ("apt-1/bedroom", true)];
    for (v, code, says) in [
        (value(&both[..1], true, 1), 400, "missing: Bedroom (apt-1/bedroom)"),
        (value(&[("apt-1/bedroom", true), ("apt-1/bathroom", true), ("apt-1/hall", true)], true, 1), 400, "apt-1/hall is not a room"),
        (value(&[("apt-1/bedroom", true), ("apt-1/bedroom", true), ("apt-1/bathroom", true)], true, 1), 400, "listed twice"),
        (value(&[("apt-1/bedroom", true), ("apt-1/bathroom", false)], true, 1), 400, "a step-down in apt-1/bathroom"),
        (value(&both, false, 1), 400, "threshold"),
        (value(&both, true, 2), 409, "confirmed map is v1"),
    ] {
        let (got, why) = h.refusal(Method::POST, &commissioning, &admin, &submit(&apt, &v)).await;
        assert!(got == code && why.contains(says), "{got} {why}");
    }
    let stepped = h.refusal(Method::POST, &commissioning, &admin, &submit(&apt, &value(&[("apt-1/bedroom", true), ("apt-1/bathroom", false)], true, 1))).await.1;
    assert!(stepped.contains("cannot go live") && stepped.contains("ledger N-31"), "{stepped}");
    assert_eq!(h.refusal(Method::POST, &commissioning, &admin, &submit(&apts[1].id, &value(&both, true, 1))).await.0, 409, "no confirmed map there");

    // Recorded by a nurse: awaiting an admin's sign-off, so still blocking and unconfirmed.
    let comm: CommissioningView = h.call(Method::POST, &commissioning, Some(&nurse), Some(&submit(&apt, &value(&both, true, 1)))).await.unwrap();
    let sd = of(&comm);
    assert_eq!((sd.status, sd.thresholds_removed), (ItemStatus::Collected, true));
    assert!(sd.rooms.iter().all(|r| r.watch == ExitWatch::Unwatched) && blocked(&comm));
    assert!(device_map().await.sign_offs.is_empty(), "not signed off: nothing clears the robot");
    // Stored as checked, the rooms in the document's order (the value round-trips).
    let item = comm.items.iter().find(|i| i.category == DataCategory::StepDownsConfirmed && i.scope_id == apt).unwrap().clone();
    let stored: StepDownsConfirmedValue = serde_json::from_str(&item.value).unwrap();
    assert_eq!(stored, StepDownsConfirmedValue { checked_by: "Installer A. Berg".into(), ..value(&[("apt-1/bedroom", true), ("apt-1/bathroom", true)], true, 1) });
    let sign = format!("{t}/commissioning/{}/sign-off", item.id);
    assert_eq!(h.refusal(Method::POST, &sign, &nurse, &serde_json::json!({})).await.0, 403, "an admin signs it off");
    let _: CommissioningItemView = h.call(Method::POST, &sign, Some(&admin), NO_BODY).await.unwrap();
    let comm: CommissioningView = h.call(Method::GET, &commissioning, Some(&admin), NO_BODY).await.unwrap();
    let sd = of(&comm);
    assert_eq!(sd.status, ItemStatus::SignedOff);
    assert!(sd.rooms.iter().all(|r| r.watch == ExitWatch::Confirmed) && !blocked(&comm));
    // The device receives the sign-off with the map version it names (D-2).
    let reply = device_map().await;
    let signed = comm.items.iter().find(|i| i.category == DataCategory::StepDownsConfirmed && i.scope_id == apt).unwrap();
    assert_eq!(reply.map.id, map.id);
    assert_eq!(
        reply.sign_offs.iter().map(|s| (s.category, s.item_id.as_str(), s.map_id.as_str(), s.version, s.value_sha256.as_str())).collect::<Vec<_>>(),
        [(DataCategory::StepDownsConfirmed, signed.id.as_str(), map.id.as_str(), 1, signed.value_sha256.as_str())]
    );
    assert_eq!(Some(reply.sign_offs[0].signed_off_at.clone()), signed.signed_off_at.clone());

    // A newer confirmed version makes it stale: blocking, unconfirmed, checked again.
    let again: MapVersionView = h.call(Method::POST, &format!("{t}/apartments/{apt}/maps"), Some(&admin), Some(&import)).await.unwrap();
    let _: MapVersionView = h.call(Method::POST, &format!("{t}/maps/{}/confirm", again.id), Some(&nurse), Some(&confirm_all(&again))).await.unwrap();
    let comm: CommissioningView = h.call(Method::GET, &commissioning, Some(&admin), NO_BODY).await.unwrap();
    let sd = of(&comm);
    assert_eq!((sd.status, sd.version, sd.map_id.as_deref()), (ItemStatus::Missing, Some(2), Some(again.id.as_str())));
    assert!(sd.rooms.iter().all(|r| r.watch == ExitWatch::Unwatched) && blocked(&comm));
    let reply = device_map().await;
    assert_eq!((reply.map.id.as_str(), reply.sign_offs.len()), (again.id.as_str(), 0), "version 1's sign-off never reaches version 2");
    assert_eq!(h.refusal(Method::POST, &commissioning, &admin, &submit(&apt, &value(&both, true, 1))).await.0, 409, "the old version's check is refused");
    let audit: Vec<AuditEntry> = h.call(Method::GET, &format!("{t}/audit"), Some(&admin), NO_BODY).await.unwrap();
    assert!(audit.iter().any(|e| e.action == "commissioning.reopen.StepDownsConfirmed" && e.target == apt));
}

/// The robot's care places: entered by staff for the confirmed version only,
/// checked against its rooms, never copied from a robot map's classifier
/// (ledger N-35), and delivered to the device only with the version they name.
#[tokio::test]
async fn care_places_are_entered_by_staff_for_the_confirmed_version() {
    let h = harness().await;
    let admin = h.account("admin@places.example", "Ada").await;
    h.tenant(&admin, "places").await;
    let (site, apts) = site(&h, &admin, "places", 2).await;
    let t = "/api/v1/t/places";
    let apt = apts[0].id.clone();
    let now = Utc::now();
    let gw = register(&h.pool, "VGW-P0001", DeviceKind::Gateway, "gateway", now).await.unwrap();
    let rn = register(&h.pool, "VRN-P0001", DeviceKind::RoomNode, "room node", now).await.unwrap();
    claim(&h, &admin, "places", &gw, &site.id, None).await.unwrap();
    claim(&h, &admin, "places", &rn, &site.id, Some(&apt)).await.unwrap();
    let boot: BootstrapReply = h
        .api
        .json(Method::POST, "/device/v1/bootstrap", &[("x-vigil-serial", &gw.serial), ("authorization", &format!("Factory {}", gw.factory_secret))], NO_BODY)
        .await
        .unwrap();
    let cred = format!("Device {}", boot.credential.unwrap());
    let device_map = || async {
        h.api.json::<DeviceMapReply>(Method::GET, &format!("/device/v1/map?source={}", rn.serial), &[("authorization", &cred)], NO_BODY).await.unwrap()
    };
    let import = FloorPlanImport { format: FLOOR_PLAN_FORMAT.into(), document: layout_doc() };
    let confirm_all = |m: &MapVersionView| ConfirmMapRequest { zone_ids: m.zones.iter().map(|z| z.id.clone()).collect(), rejected_zone_ids: Vec::new() };
    let draft: MapVersionView = h.call(Method::POST, &format!("{t}/apartments/{apt}/maps"), Some(&admin), Some(&import)).await.unwrap();
    let map: MapVersionView = h.call(Method::POST, &format!("{t}/maps/{}/confirm", draft.id), Some(&admin), Some(&confirm_all(&draft))).await.unwrap();
    assert_eq!(device_map().await.care_places, None, "none entered yet");

    // The floor plan's one room is 4 m x 3.5 m from the origin.
    let places = ApartmentPlaces { dock: [0.4, 1.7, 0.0], wait_point: [3.0, 1.0], aid_bedside: [1.85, 1.9], stand_up: [1.3, 1.95], aid_parked_yaw: 0.0 };
    let value = |places: ApartmentPlaces, version: u32| CarePlacesValue { map_id: map.id.clone(), version, places };
    let commissioning = format!("{t}/sites/{}/commissioning", site.id);
    let submit = |scope: &str, v: &serde_json::Value| SubmitItemRequest { category: DataCategory::CarePlaces, scope_id: scope.into(), value: v.to_string() };
    let json = |v: &CarePlacesValue| serde_json::to_value(v).unwrap();
    for (v, code, says) in [
        (json(&value(ApartmentPlaces { wait_point: [5.0, 1.0], ..places.clone() }, 1)), 400, "waitPoint"),
        (json(&value(ApartmentPlaces { stand_up: [1.3, -0.5], ..places.clone() }, 1)), 400, "standUp"),
        (json(&value(ApartmentPlaces { dock: [-0.235, 1.7, 0.0], ..places.clone() }, 1)), 400, "robot's radius"),
        (json(&value(places.clone(), 2)), 409, "confirmed map is v1"),
        (serde_json::json!({"from": "installer survey", "dock": [0.4, 1.7]}), 400, "care places"),
    ] {
        let (got, why) = h.refusal(Method::POST, &commissioning, &admin, &submit(&apt, &v)).await;
        assert!(got == code && why.contains(says), "{got} {why}");
    }
    assert_eq!(h.refusal(Method::POST, &commissioning, &admin, &submit(&apts[1].id, &json(&value(places.clone(), 1)))).await.0, 409, "no confirmed map there");
    // The dock boundary from both sides: 0.235 m outside the wall is refused (above), 0.225 m (within
    // the robot's 0.23 m radius) is accepted.
    let entered = value(ApartmentPlaces { dock: [-0.225, 1.7, 0.0], ..places.clone() }, 1);
    let comm: CommissioningView = h.call(Method::POST, &commissioning, Some(&admin), Some(&submit(&apt, &json(&entered)))).await.unwrap();
    let item = comm.items.iter().find(|i| i.category == DataCategory::CarePlaces && i.scope_id == apt).unwrap();
    assert_eq!((item.status, serde_json::from_str::<CarePlacesValue>(&item.value).unwrap()), (ItemStatus::SignedOff, entered.clone()), "an admin's entry, signed");
    assert_eq!(device_map().await.care_places, Some(entered), "delivered with the version it names");

    // A newer version: the places name the old one, so the device gets none until they are entered again.
    let again: MapVersionView = h.call(Method::POST, &format!("{t}/apartments/{apt}/maps"), Some(&admin), Some(&import)).await.unwrap();
    let _: MapVersionView = h.call(Method::POST, &format!("{t}/maps/{}/confirm", again.id), Some(&admin), Some(&confirm_all(&again))).await.unwrap();
    let reply = device_map().await;
    assert_eq!((reply.map.id.as_str(), reply.care_places), (again.id.as_str(), None));

    // A robot's map: its classifier's places are never copied into the item.
    let robot_map = SiteMap {
        format: SITE_MAP_FORMAT.into(),
        space_id: "apt-2".into(),
        robot_id: "robot".into(),
        occupancy: OccupancyGrid::encode([0.0, 0.0], 0.04, 1, 1, [OccupancyState::Free]),
        ceiling_height_m: None,
        ceiling_lower_bound_m: None,
        rooms: vec![],
        walls: vec![],
        doors: vec![],
        furniture: vec![],
        zones: vec![],
        places: MappedPlaces { dock: [0.0; 3], bed_id: None, standing_at_bed: Some([1.0, 1.0]), aid_bedside: Some([1.5, 1.0]), wait_point: Some([2.0, 1.0]), mattress_m: None },
        sensors: vec![],
        registration: None,
        mesh: None,
        quality: MappingQuality { outcome: "Complete".into(), duration_s: 0.0, distance_m: 0.0, keyframes: 0, loop_closures: 0, odometry_fallbacks: 0, free_m2: 0.0, back_on_dock: true },
        surfaces: MapSurfaces::default(),
    };
    let robot_import = FloorPlanImport { format: SITE_MAP_FORMAT.into(), document: serde_json::to_string(&robot_map).unwrap() };
    let robot_draft: MapVersionView = h.call(Method::POST, &format!("{t}/apartments/{}/maps", apts[1].id), Some(&admin), Some(&robot_import)).await.unwrap();
    let _: MapVersionView = h.call(Method::POST, &format!("{t}/maps/{}/confirm", robot_draft.id), Some(&admin), Some(&confirm_all(&robot_draft))).await.unwrap();
    let comm: CommissioningView = h.call(Method::GET, &commissioning, Some(&admin), NO_BODY).await.unwrap();
    assert!(!comm.items.iter().any(|i| i.category == DataCategory::CarePlaces && i.scope_id == apts[1].id), "not copied from the map");
    assert!(comm.blockers.iter().find(|b| b.apartment_id == apts[1].id).unwrap().missing.contains(&DataCategory::CarePlaces), "waits for staff");
}

/// Care places items stored before B31c (tests/fixtures/care_places_before_b31c.json:
/// rows 4d9a1cf2 wrote, read back from its own database): a map confirmation's
/// copy of the classifier's places, with every point or with none, and a
/// free-form object. Each stays on the record as written; GET /device/v1/map
/// carries none of them, and none can be signed off. Places a nurse enters for
/// the confirmed version are delivered, and the admin signs them off.
#[tokio::test]
async fn care_places_stored_before_b31c_are_neither_delivered_nor_signed_off() {
    let h = harness().await;
    let admin = h.account("admin@legacy.example", "Ada").await;
    let nurse = h.account("nurse@legacy.example", "Nia").await;
    let tenant = h.tenant(&admin, "legacy").await;
    let t = "/api/v1/t/legacy";
    let add = serde_json::json!({ "email": "nurse@legacy.example", "role": "Nurse", "residentId": null });
    assert_eq!(h.status(Method::POST, &format!("{t}/members"), Some(&admin), Some(add)).await, 200);
    let (site, apts) = site(&h, &admin, "legacy", 4).await;
    let now = Utc::now();
    let gw = register(&h.pool, "VGW-L0001", DeviceKind::Gateway, "gateway", now).await.unwrap();
    claim(&h, &admin, "legacy", &gw, &site.id, None).await.unwrap();
    let import = FloorPlanImport { format: FLOOR_PLAN_FORMAT.into(), document: layout_doc() };
    let mut confirmed = Vec::new();
    for (i, a) in apts.iter().enumerate() {
        let rn = register(&h.pool, &format!("VRN-L000{}", i + 1), DeviceKind::RoomNode, "room node", now).await.unwrap();
        claim(&h, &admin, "legacy", &rn, &site.id, Some(&a.id)).await.unwrap();
        let draft: MapVersionView = h.call(Method::POST, &format!("{t}/apartments/{}/maps", a.id), Some(&admin), Some(&import)).await.unwrap();
        let all = ConfirmMapRequest { zone_ids: draft.zones.iter().map(|z| z.id.clone()).collect(), rejected_zone_ids: Vec::new() };
        let map: MapVersionView = h.call(Method::POST, &format!("{t}/maps/{}/confirm", draft.id), Some(&admin), Some(&all)).await.unwrap();
        confirmed.push((rn, map));
    }
    let boot: BootstrapReply = h
        .api
        .json(Method::POST, "/device/v1/bootstrap", &[("x-vigil-serial", &gw.serial), ("authorization", &format!("Factory {}", gw.factory_secret))], NO_BODY)
        .await
        .unwrap();
    let cred = format!("Device {}", boot.credential.unwrap());
    let commissioning = format!("{t}/sites/{}/commissioning", site.id);

    // Each stored row, as 4d9a1cf2's upsert wrote it and left it unsigned, into its own apartment.
    let fixture: serde_json::Value = serde_json::from_str(include_str!("fixtures/care_places_before_b31c.json")).unwrap();
    let me: MeView = h.call(Method::GET, "/api/v1/me", Some(&admin), NO_BODY).await.unwrap();
    let tid: uuid::Uuid = tenant.id.parse().unwrap();
    let rows = [
        ("classifierCopy", "classifier proposal (N-35), not staff-entered"),
        ("classifierCopyAllNull", "classifier proposal (N-35), not staff-entered"),
        ("freeForm", "free-form value entered before B31c"),
    ];
    for ((row, why), (a, (rn, _))) in rows.into_iter().zip(apts.iter().zip(&confirmed)) {
        let text = fixture["rows"][row]["valueText"].as_str().unwrap();
        let value: serde_json::Value = serde_json::from_str(text).unwrap();
        let id = uuid::Uuid::new_v4();
        let mut tx = tenant_tx(&h.pool, tid).await.unwrap();
        sqlx::query(
            "insert into commissioning_items (id, tenant_id, site_id, category, scope_id, value, value_sha256, source, collected_at, \
             signed_off_by, signed_off_at) values ($1, $2, $3, 'CarePlaces', $4, $5, $6, $7, $8, null, null)",
        )
        .bind(id)
        .bind(tid)
        .bind(site.id.parse::<uuid::Uuid>().unwrap())
        .bind(&a.id)
        .bind(&value)
        .bind(vigil_cloud::ids::sha256_hex(serde_json::to_string(&value).unwrap().as_bytes()))
        .bind(format!("account:{}", me.account.as_ref().unwrap().id))
        .bind(h.clock.now())
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let reply: DeviceMapReply =
            h.api.json(Method::GET, &format!("/device/v1/map?source={}", rn.serial), &[("authorization", &cred)], NO_BODY).await.unwrap();
        assert_eq!(reply.care_places, None, "{row}: not delivered");
        let refused = h.call::<serde_json::Value>(Method::POST, &format!("{t}/commissioning/{id}/sign-off"), Some(&admin), NO_BODY).await.expect_err("refused");
        assert!(refused.status == 409 && refused.body.contains(why), "{row}: {} {}", refused.status, refused.body);
        // Kept as written: the same value, unsigned, and the apartment still waits for its care places.
        let comm: CommissioningView = h.call(Method::GET, &commissioning, Some(&admin), NO_BODY).await.unwrap();
        let item = comm.items.iter().find(|i| i.id == id.to_string()).unwrap();
        assert_eq!((item.value.as_str(), item.status), (text, ItemStatus::Collected), "{row}");
        assert!(comm.blockers.iter().find(|b| b.apartment_id == a.id).unwrap().missing.contains(&DataCategory::CarePlaces), "{row}");
    }

    // Places a nurse enters for the confirmed version: delivered, and signed off by the admin.
    let (a, (rn, map)) = (&apts[3], &confirmed[3]);
    let entered = CarePlacesValue {
        map_id: map.id.clone(),
        version: map.version,
        places: ApartmentPlaces { dock: [0.4, 1.7, 0.0], wait_point: [3.0, 1.0], aid_bedside: [1.85, 1.9], stand_up: [1.3, 1.95], aid_parked_yaw: 0.0 },
    };
    let submit = SubmitItemRequest { category: DataCategory::CarePlaces, scope_id: a.id.clone(), value: serde_json::to_string(&entered).unwrap() };
    let comm: CommissioningView = h.call(Method::POST, &commissioning, Some(&nurse), Some(&submit)).await.unwrap();
    let item = comm.items.iter().find(|i| i.category == DataCategory::CarePlaces && i.scope_id == a.id).unwrap();
    assert_eq!(item.status, ItemStatus::Collected, "a nurse's entry waits for the admin's sign-off");
    let reply: DeviceMapReply =
        h.api.json(Method::GET, &format!("/device/v1/map?source={}", rn.serial), &[("authorization", &cred)], NO_BODY).await.unwrap();
    assert_eq!(reply.care_places, Some(entered));
    let signed: CommissioningItemView = h.call(Method::POST, &format!("{t}/commissioning/{}/sign-off", item.id), Some(&admin), NO_BODY).await.unwrap();
    assert_eq!((signed.status, signed.signed_off_by.as_deref()), (ItemStatus::SignedOff, Some("Ada")));
}

/// A care places item written as 4d9a1cf2's upsert wrote one (the test above),
/// signed off by `signed` as a sign-off before B31c recorded it, or unsigned.
async fn stored_care_places(h: &Harness, tenant: &TenantView, apt: &ApartmentView, value: &serde_json::Value, source: &str, signed: Option<&str>) {
    let tid: uuid::Uuid = tenant.id.parse().unwrap();
    let mut tx = tenant_tx(&h.pool, tid).await.unwrap();
    sqlx::query(
        "insert into commissioning_items (id, tenant_id, site_id, category, scope_id, value, value_sha256, source, collected_at, \
         signed_off_by, signed_off_at) values ($1, $2, $3, 'CarePlaces', $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(uuid::Uuid::new_v4())
    .bind(tid)
    .bind(apt.site_id.parse::<uuid::Uuid>().unwrap())
    .bind(&apt.id)
    .bind(value)
    .bind(vigil_cloud::ids::sha256_hex(serde_json::to_string(value).unwrap().as_bytes()))
    .bind(source)
    .bind(h.clock.now())
    .bind(signed)
    .bind(signed.map(|_| h.clock.now()))
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

/// `vigil_cloud places-audit --env-file <file>` with no DATABASE_URL in its
/// environment and HOME at `home` (so no real env file): exit code, stdout, stderr.
async fn places_audit(file: &std::path::Path, home: &std::path::Path) -> (Option<i32>, String, String) {
    let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_vigil_cloud"))
        .arg("places-audit")
        .arg("--env-file")
        .arg(file)
        .env_remove("DATABASE_URL")
        .env_remove("VIGIL_DATABASE_URL")
        .env("HOME", home)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .unwrap();
    (out.status.code(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

/// `vigil_cloud places-audit` (places_audit.rs): of the current signed-off care
/// places items, how many B31c's reader (places::classify) reads as places staff
/// entered and how many as no places, by its reason, in how many apartments and
/// tenants; unsigned and superseded items are not counted. Its session refuses
/// every write, the database is as it was after it, a role bound by row-level
/// security is refused, and it prints counts only: no name, id or value of a
/// row, and nothing of the connection, on success or on error.
#[tokio::test]
async fn places_audit_counts_signed_off_care_places_read_only_and_prints_counts_only() {
    use sqlx::Connection as _;
    let h = harness().await;
    let fixture: serde_json::Value = serde_json::from_str(include_str!("fixtures/care_places_before_b31c.json")).unwrap();
    let before_b31c = |row: &str| -> serde_json::Value { serde_json::from_str(fixture["rows"][row]["valueText"].as_str().unwrap()).unwrap() };
    let admin = h.account("admin@audit-a.example", "Ada Audit").await;
    let ta = h.tenant(&admin, "audit-a").await;
    let (_, a) = site(&h, &admin, "audit-a", 4).await;
    let other = h.account("admin@audit-b.example", "Bo Audit").await;
    let tb = h.tenant(&other, "audit-b").await;
    let (_, b) = site(&h, &other, "audit-b", 3).await;
    let mut sources = Vec::new();
    for token in [&admin, &other] {
        let me: MeView = h.call(Method::GET, "/api/v1/me", Some(token), NO_BODY).await.unwrap();
        sources.push(format!("account:{}", me.account.as_ref().unwrap().id));
    }
    let t = "/api/v1/t/audit-a";
    let import = FloorPlanImport { format: FLOOR_PLAN_FORMAT.into(), document: layout_doc() };
    let mut maps = Vec::new();
    for apt in [&a[0], &a[3]] {
        let draft: MapVersionView = h.call(Method::POST, &format!("{t}/apartments/{}/maps", apt.id), Some(&admin), Some(&import)).await.unwrap();
        let all = ConfirmMapRequest { zone_ids: draft.zones.iter().map(|z| z.id.clone()).collect(), rejected_zone_ids: Vec::new() };
        let map: MapVersionView = h.call(Method::POST, &format!("{t}/maps/{}/confirm", draft.id), Some(&admin), Some(&all)).await.unwrap();
        maps.push(map);
    }
    let enter = |apt: &ApartmentView, map: &MapVersionView| SubmitItemRequest {
        category: DataCategory::CarePlaces,
        scope_id: apt.id.clone(),
        value: serde_json::to_string(&CarePlacesValue {
            map_id: map.id.clone(),
            version: map.version,
            places: ApartmentPlaces { dock: [0.4, 1.7, 0.0], wait_point: [3.0, 1.0], aid_bedside: [1.85, 1.9], stand_up: [1.3, 1.95], aid_parked_yaw: 0.0 },
        })
        .unwrap(),
    };
    let commissioning = format!("{t}/sites/{}/commissioning", a[0].site_id);

    // Tenant A: places an admin entered (signed off at once); a classifier proposal and a free-form
    // value, each signed off before B31c; and a free-form value signed off before B31c that an
    // admin's entry then superseded.
    let _: CommissioningView = h.call(Method::POST, &commissioning, Some(&admin), Some(&enter(&a[0], &maps[0]))).await.unwrap();
    stored_care_places(&h, &ta, &a[1], &before_b31c("classifierCopy"), &sources[0], Some("Ada Audit")).await;
    stored_care_places(&h, &ta, &a[2], &before_b31c("freeForm"), &sources[0], Some("Ada Audit")).await;
    stored_care_places(&h, &ta, &a[3], &before_b31c("freeForm"), &sources[0], Some("Ada Audit")).await;
    let comm: CommissioningView = h.call(Method::POST, &commissioning, Some(&admin), Some(&enter(&a[3], &maps[1]))).await.unwrap();
    for apt in [&a[0], &a[3]] {
        let item = comm.items.iter().find(|i| i.category == DataCategory::CarePlaces && i.scope_id == apt.id).unwrap();
        assert_eq!(item.status, ItemStatus::SignedOff, "an admin's entry, signed");
    }
    // Tenant B: a classifier proposal left unsigned; a value no path stores and a classifier
    // proposal, both signed off.
    stored_care_places(&h, &tb, &b[0], &before_b31c("classifierCopyAllNull"), &sources[1], None).await;
    stored_care_places(&h, &tb, &b[1], &serde_json::json!("dock"), &sources[1], Some("Bo Audit")).await;
    stored_care_places(&h, &tb, &b[2], &before_b31c("classifierCopyAllNull"), &sources[1], Some("Bo Audit")).await;

    // As the cluster's superuser (a role that sees every tenant, like Neon's owner).
    let owner_url = format!("postgres://postgres_admin@127.0.0.1:{}/vigil", h._pg.port);
    let mut owner = sqlx::PgConnection::connect(&owner_url).await.unwrap();
    let seeded: (i64, i64) = sqlx::query_as(
        "select count(*) filter (where superseded), count(*) filter (where not superseded and signed_off_by is null) \
         from commissioning_items where category = 'CarePlaces'",
    )
    .fetch_one(&mut owner)
    .await
    .unwrap();
    assert_eq!(seeded, (1, 1), "one superseded care places item, one unsigned");
    let state = "select (select md5(coalesce(string_agg(t::text, ',' order by t.id), '')) from commissioning_items t), \
                 (select count(*) from pg_class where relnamespace = 'public'::regnamespace)";
    let before: (String, i64) = sqlx::query_as(state).fetch_one(&mut owner).await.unwrap();
    let counts = [
        "signed-off care places items (current): 6",
        "  read as places staff entered: 2",
        "  read as no places, stored before B31c: 3",
        "    classifier proposal (N-35), not staff-entered: 2",
        "    free-form value entered before B31c: 1",
        "  read as no value any path stored (the reader's error): 1",
        "    the stored care places value is a string, which no commissioning path stores: 1",
        "not read as places: 4 apartments in 2 tenants",
    ]
    .map(|l| format!("{l}\n"))
    .concat();

    // The tool's session refuses a write, in its transaction and outside it.
    let sqlstate = |e: sqlx::Error| {
        let code = e.as_database_error().and_then(|d| d.code()).map(|c| c.into_owned());
        code
    };
    let mut conn = vigil_cloud::places_audit::session(&owner_url).await.unwrap();
    {
        let mut tx = conn.begin_with(vigil_cloud::places_audit::BEGIN).await.unwrap();
        let e = sqlx::query("update commissioning_items set signed_off_by = null").execute(&mut *tx).await.expect_err("a write in its transaction");
        assert_eq!(sqlstate(e).as_deref(), Some("25006"), "read_only_sql_transaction");
    }
    for sql in ["update commissioning_items set signed_off_by = null", "delete from commissioning_items", "create table places_audit_probe (x int)"] {
        let e = sqlx::raw_sql(sql).execute(&mut conn).await.expect_err(sql);
        assert_eq!(sqlstate(e).as_deref(), Some("25006"), "{sql}: every transaction of the session is read-only");
    }
    assert_eq!(vigil_cloud::places_audit::audit(&mut conn).await.unwrap().to_string(), counts);
    conn.close().await.unwrap();

    // The binary, from an env file holding the pooled URL (here the role bound by row-level
    // security) beside the owner's direct one, as cloud.env does: it takes the direct one.
    let home = scratch().join(format!("places-audit-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let env_file = |name: &str, text: String| {
        let p = home.join(name);
        std::fs::write(&p, text).unwrap();
        p
    };
    let cloud_env = env_file("cloud.env", format!("DATABASE_URL={}\nDATABASE_URL_UNPOOLED={owner_url}\n", h._pg.url));
    let (code, out, err) = places_audit(&cloud_env, &home).await;
    assert_eq!((code, err.as_str()), (Some(0), ""), "{out}");
    let header = "places-audit: one read-only transaction, rolled back, as a role that sees every tenant (DATABASE_URL_UNPOOLED from the env file)\n";
    assert_eq!(out, format!("{header}{counts}"));
    // A role bound by row-level security sees no tenant's items: refused, never counted as none.
    let (code, bound_out, bound) = places_audit(&env_file("app.env", format!("DATABASE_URL={}\n", h._pg.url)), &home).await;
    assert_eq!((code, bound_out.as_str()), (Some(1), ""));
    assert_eq!(bound, "vigil_cloud: this role is bound by row-level security and sees no tenant's items; connect as the owner\n");
    // An unreachable database: the step and the error's kind, never the URL.
    let gone = env_file("gone.env", "DATABASE_URL=postgres://audit_user:pw-never-printed@127.0.0.1:1/audit_db\n".into());
    let (code, gone_out, unreachable) = places_audit(&gone, &home).await;
    assert_eq!((code, gone_out.as_str(), unreachable.as_str()), (Some(1), "", "vigil_cloud: connecting: i/o error (ConnectionRefused)\n"));
    let (code, _, missing) = places_audit(&env_file("none.env", "OTHER=1\n".into()), &home).await;
    assert_eq!(code, Some(1));
    assert!(missing.contains("neither DATABASE_URL_UNPOOLED nor DATABASE_URL is in"), "{missing}");

    // Nothing it printed names a row: no string any seeded row holds (ids, slugs, names, emails,
    // values), and nothing of either connection.
    let mut strings = vec![owner_url.clone(), h._pg.url.clone(), "postgres_admin".into(), "127.0.0.1".into(), h._pg.port.to_string()];
    strings.extend(["audit_user", "pw-never-printed", "audit_db"].map(String::from));
    for table in ["tenants", "accounts", "memberships", "sites", "units", "apartments", "site_maps", "commissioning_items"] {
        let rows: Vec<serde_json::Value> = sqlx::query_scalar(&format!("select to_jsonb(t) from {table} t")).fetch_all(&mut owner).await.unwrap();
        for r in rows {
            strings.extend(r.as_object().unwrap().values().filter_map(|v| v.as_str()).filter(|s| s.len() >= 4).map(str::to_string));
            if let Some(v) = r.get("value") {
                strings.push(v.to_string());
            }
        }
    }
    for must in [&ta.id, &tb.id, &a[1].id, &b[1].id, &maps[0].id, &"admin@audit-a.example".to_string(), &"Bo Audit".to_string(), &"audit-a".to_string()] {
        assert!(strings.contains(must), "{must} is among the strings checked");
    }
    let printed = [out, err, bound, unreachable, missing].concat();
    for s in &strings {
        assert!(!printed.contains(s.as_str()), "printed {s:?}");
    }
    let after: (String, i64) = sqlx::query_as(state).fetch_one(&mut owner).await.unwrap();
    assert_eq!(after, before, "the items and the schema's tables are as they were");
}

/// The Demo's floor plans come from the wing's layout record now, cut by
/// apartment exactly as they were cut from the night recording's layout.
#[test]
fn the_demos_floor_plans_are_the_same_from_the_layout_record_as_from_the_recording() {
    let (_, wing) = vigil_cloud::demo::read_wing(&repo_file(WING_NIGHT)).unwrap();
    let (_, record) = vigil_cloud::demo::read_layout(&repo_file(LAYOUT_RECORD)).unwrap();
    assert_eq!(record.apartments.iter().map(|a| a.id.clone()).collect::<Vec<_>>(), wing.apartments.iter().map(|a| a.id.clone()).collect::<Vec<_>>());
    for a in &wing.apartments {
        let from_record = vigil_cloud::demo::floor_plan(&record.layout, a).unwrap();
        let from_recording = vigil_cloud::demo::floor_plan(&wing.layout, a).unwrap();
        assert_eq!(from_record, from_recording, "{}", a.id);
        assert!(record.apartments.iter().find(|x| x.id == a.id).unwrap().places.is_some(), "{} has its care places", a.id);
    }
}

/// (7) A draft map uploaded before every zone needed a decision (production
/// holds such drafts at the deploy): no decision was ever stored, since the
/// earlier page ticked every zone in the browser only, so its rows are as
/// the earlier code wrote them. Written here with that code's statements,
/// not through today's API, it reviews afresh: every zone undecided, the
/// old confirmation refused, completed through the new rule.
#[tokio::test]
async fn a_draft_from_before_the_review_rule_is_reviewed_afresh() {
    let h = harness().await;
    let admin = h.account("admin@inflight.example", "Admin").await;
    let tenant = h.tenant(&admin, "inflight").await;
    let (_site, apts) = site(&h, &admin, "inflight", 1).await;
    let t = "/api/v1/t/inflight";
    let apt: uuid::Uuid = apts[0].id.parse().unwrap();
    let me: MeView = h.call(Method::GET, "/api/v1/me", Some(&admin), NO_BODY).await.unwrap();
    let document = layout_doc_with(vec![bed_exit(), exit_zone("apt-1/entrance", 1.0, 1.9), exit_zone("apt-1/not-a-door", 3.0, 3.8)]);
    let plan: Layout = serde_json::from_str(&document).unwrap();
    let map = uuid::Uuid::new_v4();
    let tid: uuid::Uuid = tenant.id.parse().unwrap();
    // 7deb9a4's insert_map: the version row (Draft), then one zone row per proposal, confirmed left
    // at its default (false), labels in words.
    let mut tx = tenant_tx(&h.pool, tid).await.unwrap();
    sqlx::query(
        "insert into site_maps (id, tenant_id, apartment_id, version, status, source, format, document, sha256, bytes, \
         uploaded_by, created_at, registration, mapped_sensors) values ($1, $2, $3, 1, 'Draft', 'FloorPlanImport', $4, $5, $6, $7, $8, $9, null, '[]')",
    )
    .bind(map)
    .bind(tid)
    .bind(apt)
    .bind(FLOOR_PLAN_FORMAT)
    .bind(&document)
    .bind(vigil_cloud::ids::sha256_hex(document.as_bytes()))
    .bind(document.len() as i32)
    .bind(format!("account:{}", me.account.unwrap().id))
    .bind(h.clock.now())
    .execute(&mut *tx)
    .await
    .unwrap();
    for (i, z) in plan.zones.iter().enumerate() {
        let kind = serde_json::to_value(z.kind).unwrap().as_str().unwrap().to_string();
        sqlx::query("insert into zones (id, tenant_id, map_id, position, kind, label, polygon) values ($1, $2, $3, $4, $5, $6, $7)")
            .bind(uuid::Uuid::new_v4())
            .bind(tid)
            .bind(map)
            .bind(i as i32)
            .bind(&kind)
            .bind(vigil_cloud::device::words(&kind))
            .bind(serde_json::to_value(&z.polygon).unwrap())
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx.commit().await.unwrap();

    let a: ApartmentTimeline = h.call(Method::GET, &format!("{t}/apartments/{apt}"), Some(&admin), NO_BODY).await.unwrap();
    assert_eq!(a.apartment.status, ApartmentStatus::Review);
    let draft = a.apartment.draft_map.unwrap();
    assert_eq!(draft.id, map.to_string());
    assert_eq!(draft.zones.len(), 3);
    assert!(draft.zones.iter().all(|z| !z.confirmed), "every zone shows undecided");
    let ids: Vec<String> = draft.zones.iter().map(|z| z.id.clone()).collect();
    let confirm = format!("{t}/maps/{map}/confirm");
    // The earlier page's request (every zone ticked) and a partial decision are refused; the draft is untouched.
    assert_eq!(h.refusal(Method::POST, &confirm, &admin, &serde_json::json!({ "zoneIds": ids })).await.0, 400);
    let partial = ConfirmMapRequest { zone_ids: ids[..2].to_vec(), rejected_zone_ids: Vec::new() };
    assert_eq!(h.refusal(Method::POST, &confirm, &admin, &partial).await.0, 400);
    let a: ApartmentTimeline = h.call(Method::GET, &format!("{t}/apartments/{apt}"), Some(&admin), NO_BODY).await.unwrap();
    assert_eq!(a.apartment.draft_map.map(|m| (m.status, m.zones.len())), Some((MapStatus::Draft, 3)));
    // Completed through the new rule: two kept, the false door rejected.
    let decided = ConfirmMapRequest { zone_ids: ids[..2].to_vec(), rejected_zone_ids: ids[2..].to_vec() };
    let confirmed: MapVersionView = h.call(Method::POST, &confirm, Some(&admin), Some(&decided)).await.unwrap();
    assert_eq!((confirmed.status, confirmed.zones.iter().map(|z| z.id.clone()).collect::<Vec<_>>()), (MapStatus::Confirmed, ids[..2].to_vec()));
    let comm: CommissioningView = h.call(Method::GET, &format!("{t}/sites/{}/commissioning", apts[0].site_id), Some(&admin), NO_BODY).await.unwrap();
    let zones_item = comm.items.iter().find(|i| i.category == DataCategory::Zones).unwrap();
    let v: serde_json::Value = serde_json::from_str(&zones_item.value).unwrap();
    assert!(v["zones"].as_array().unwrap().iter().all(|z| z["origin"] == "Proposed"), "proposed, as the document has them");
    assert_eq!(zones_item.status, ItemStatus::Collected, "confirmed by an admin: a nurse signs the zones off");
}

fn file<T: serde::de::DeserializeOwned>(e: &vigil_cloud::export::Export, rel: &str) -> T {
    serde_json::from_slice(e.files.get(rel).unwrap_or_else(|| panic!("export has no {rel}"))).unwrap()
}

#[tokio::test]
async fn demo_export_replays_the_wing_night_and_repeats_byte_for_byte() {
    let wing_path = repo_file(WING_NIGHT);
    let home_path = repo_file(DEMO_HOME);
    let (_, wing) = vigil_cloud::demo::read_wing(&wing_path).unwrap();
    let (_, home) = vigil_cloud::demo::read_home(&home_path).unwrap();
    let layout = repo_file(LAYOUT_RECORD);
    let a = vigil_cloud::export::export(&wing_path, WING_NIGHT, &layout, LAYOUT_RECORD, &home_path, DEMO_HOME, &scratch()).await.unwrap();
    let b = vigil_cloud::export::export(&wing_path, WING_NIGHT, &layout, LAYOUT_RECORD, &home_path, DEMO_HOME, &scratch()).await.unwrap();
    assert_eq!(a.files, b.files, "two exports of the same night are identical");

    let tenant: TenantView = file(&a, "api/v1/t/demo.json");
    assert!(tenant.demo && tenant.role.is_none());
    let n = wing.apartments.len() as u32;
    let c = &tenant.counts;
    // Not live: the simulation does not supply the sensor survey, calibration,
    // consent or roster, so every apartment waits in commissioning with those blockers.
    assert_eq!((c.sites, c.apartments, c.apartments_live, c.residents), (1, n, 0, n));
    assert_eq!((c.devices, c.devices_online), (1 + 2 * n, 1 + 2 * n), "gateway, room nodes and robots, all reporting");
    let apt0 = &tenant.sites[0].units[0].apartments[0];
    assert_eq!(apt0.status, ApartmentStatus::Commissioning);
    for b in [DataCategory::SensorPlacement, DataCategory::CameraCalibration, DataCategory::Consent, DataCategory::ExitsConfirmed] {
        assert!(apt0.blockers.contains(&b), "{b:?} blocks going live");
    }
    // The step-downs are true by construction in the simulated layouts (no level changes), so the Demo supplies them.
    // The care values the room nodes ran with are the home's commissioned ones, signed off.
    for done in [
        DataCategory::BuildingLayout,
        DataCategory::Zones,
        DataCategory::ResidentProfile,
        DataCategory::DeviceIds,
        DataCategory::ClockTimezone,
        DataCategory::StaffApp,
        DataCategory::StepDownsConfirmed,
        DataCategory::CarePlaces,
        DataCategory::AlarmThresholds,
        DataCategory::DispatchPolicy,
    ] {
        assert!(!apt0.blockers.contains(&done), "{done:?} is supplied through onboarding");
    }
    // Confirming the floor plans signed only their zones (N-35): the layout and furniture carry the
    // demo's admin's own sign-off, through the sign-off route.
    let comm: CommissioningView = file(&a, &format!("api/v1/t/demo/sites/{}/commissioning.json", tenant.sites[0].id));
    for c in [DataCategory::BuildingLayout, DataCategory::Furniture] {
        let item = comm.items.iter().find(|i| i.category == c && i.scope_id == apt0.id).unwrap();
        assert_eq!((item.status, item.signed_off_by.as_deref()), (ItemStatus::SignedOff, Some("Demo admin")), "{c:?}");
    }
    // The care places: the demo's admin entered every apartment's, so each was signed off at entry
    // (demo.rs's sign-off loop, which signs Collected items, has none to sign) and none blocks.
    for apt in &tenant.sites[0].units[0].apartments {
        let item = comm.items.iter().find(|i| i.category == DataCategory::CarePlaces && i.scope_id == apt.id).unwrap();
        assert_eq!((item.status, item.signed_off_by.as_deref()), (ItemStatus::SignedOff, Some("Demo admin")), "{}", apt.id);
        assert!(!apt.blockers.contains(&DataCategory::CarePlaces), "{}", apt.id);
    }
    let signed = |c: DataCategory| comm.items.iter().filter(|i| i.category == c && i.status == ItemStatus::SignedOff).collect::<Vec<_>>();
    let policy = signed(DataCategory::DispatchPolicy);
    assert_eq!(policy.len(), 1);
    assert_eq!(serde_json::from_str::<DispatchPolicyValue>(&policy[0].value).unwrap(), home.dispatch_policy, "the file's policy, as posted");
    let thresholds = signed(DataCategory::AlarmThresholds);
    assert_eq!(thresholds.len(), n as usize, "every resident's thresholds, signed by the nurse");
    let flagged = thresholds.iter().filter(|i| serde_json::from_str::<AlarmThresholdsValue>(&i.value).unwrap().bed_exit_call_at_night).count();
    assert_eq!(flagged, 1, "the wander-risk resident's bed exit at night calls staff");

    // The alarms are the room nodes' episodes exactly as they recorded them:
    // the last record per key, its times on the night's clock, its carers named.
    let site = &tenant.sites[0];
    let alarms: Vec<AlarmView> = file(&a, &format!("api/v1/t/demo/sites/{}/alarms.json", site.id));
    let recorded = EpisodeUpdate::replay(&wing.episode_updates);
    assert!(!recorded.is_empty() && !wing.staff_commands.is_empty(), "the night has alarm episodes and staff commands");
    let start = vigil_cloud::demo::night_start(&wing);
    let at = |t: MonoS| vigil_cloud::clock::rfc3339(start + Duration::milliseconds((vigil_cloud::demo::ms(t.secs()) * 1000.0).round() as i64));
    let carer = |by: &Option<String>| by.as_ref().map(|s| wing.staff.iter().find(|x| &x.id == s).unwrap().display_name.clone());
    let apt_of = |id: &str| site.units[0].apartments.iter().find(|x| x.site_model_id.as_deref() == Some(id)).unwrap().id.clone();
    assert_eq!(alarms.len(), recorded.len());
    for r in &recorded {
        let x = alarms.iter().find(|x| x.episode == EpisodeKey { boot: r.boot, nonce: r.boot_nonce, id: r.id } && x.apartment_id == apt_of(&r.apartment_id)).unwrap();
        let head = r.headlines.last().unwrap();
        assert_eq!((x.trigger_kind, x.headline_kind, x.severity), (r.raised[0].kind, head.kind, head.severity), "{}/{}", r.apartment_id, r.id);
        assert_eq!((x.raised_at.clone(), x.acknowledged_at.clone(), x.staff_arrived_at.clone(), x.resolved_at.clone()),
            (at(r.opened_t), r.acknowledged_t.map(at), r.arrived_t.map(at), r.resolved_t.map(at)));
        assert_eq!((x.acknowledged_by.clone(), x.arrived_by.clone(), x.resolved_by.clone()), (carer(&r.acknowledged_by), carer(&r.arrived_by), carer(&r.resolved_by)));
        assert_eq!((x.resolution, x.post_fall.as_ref(), x.refused.len()), (r.resolution, r.post_fall.as_ref(), r.refused.len()));
        // Every staff command for it went down signed and was answered as the node answered it.
        let mine: Vec<&WingStaffCommand> = wing.staff_commands.iter().filter(|c| c.episode == x.episode && c.apartment_id == r.apartment_id).collect();
        assert_eq!(x.commands.iter().map(|c| (c.id.clone(), c.outcome.clone())).collect::<Vec<_>>(),
            mine.iter().map(|c| (c.command_id.clone(), Some(c.outcome.clone()))).collect::<Vec<_>>());
    }

    // Every care event and breathing estimate of the night reached the cloud, and nothing else did.
    let events: Vec<EventView> = file(&a, &format!("api/v1/t/demo/sites/{}/events.json", site.id));
    assert_eq!(events.len(), wing.events.iter().filter(|e| e.event.source != STAFF_APP).count(), "the devices' events, not the recorder's staff-app log");
    let breathing: usize = site.units[0]
        .apartments
        .iter()
        .map(|x| file::<ApartmentTimeline>(&a, &format!("api/v1/t/demo/apartments/{}.json", x.id)).breathing.len())
        .sum();
    assert_eq!(breathing, wing.breathing.len());
    let manifest: serde_json::Value = file(&a, "manifest.json");
    assert_eq!(manifest["replay"]["staffActions"], wing.staff_commands.len());
    let rejected = wing.staff_commands.iter().filter(|c| matches!(c.outcome, CommandOutcome::Rejected { .. })).count();
    assert_eq!(manifest["replay"]["refused"].as_array().unwrap().len(), rejected);
    assert!(manifest["provenance"]["command"].as_str().unwrap().contains("vigil_cloud -- export"));
}

/// A care places value's numbers by their bits, field by field.
fn place_bits(p: &ApartmentPlaces) -> Vec<u32> {
    let mut v: Vec<f32> = p.dock.to_vec();
    v.extend(p.wait_point);
    v.extend(p.aid_bedside);
    v.extend(p.stand_up);
    v.push(p.aid_parked_yaw);
    v.iter().map(|x| x.to_bits()).collect()
}

/// T-REPLY, the cloud's half (B48): the device map replies the simulator
/// commissions from (vigil-contract `fixtures::DEVICE_MAP_REPLIES`) are a
/// fresh generation's, byte for byte: the Demo installed from the layout
/// record alone (`demo::onboard`) and each apartment's robot asking for its
/// map through the gateway. And what a robot is commissioned from holds:
/// one reply per apartment of the record, apt-1 to apt-8; each map confirmed
/// and a floor plan; its care places named for its own map version and equal
/// to the record's, bit for bit; its zones the floor plan's, in order, every
/// one confirmed.
#[tokio::test]
async fn t_reply_the_committed_device_map_replies_are_a_fresh_generation() {
    let layout = repo_file(LAYOUT_RECORD);
    let (_, record) = vigil_cloud::demo::read_layout(&layout).unwrap();
    let fresh = vigil_cloud::replies::generate(&layout, &scratch()).await.unwrap();
    let committed = repo_file(fixtures::DEVICE_MAP_REPLIES);
    if let Some(why) = vigil_cloud::replies::check(&committed, &vigil_cloud::replies::to_bytes(&fresh)) {
        panic!("T-REPLY: {why}; regenerate it: (cd code && cargo run -p vigil-cloud --bin vigil_cloud -- device-map-replies --out ../{})", fixtures::DEVICE_MAP_REPLIES);
    }
    let replies = fixtures::read_device_map_replies(&committed).unwrap();
    assert_eq!(replies, fresh, "the file reads back as generated");
    let ids: Vec<String> = (1..=8).map(|n| format!("apt-{n}")).collect();
    assert_eq!(replies.keys().cloned().collect::<Vec<_>>(), ids, "one reply per apartment");
    assert_eq!(record.apartments.iter().map(|a| a.id.clone()).collect::<Vec<_>>(), ids, "the record's apartments");
    for a in &record.apartments {
        let r = &replies[&a.id];
        assert_eq!((r.map.status, r.map.format.as_str()), (MapStatus::Confirmed, FLOOR_PLAN_FORMAT), "{}", a.id);
        let c = r.care_places.as_ref().unwrap_or_else(|| panic!("{}: no care places in the reply", a.id));
        assert_eq!((c.map_id.as_str(), c.version), (r.map.id.as_str(), r.map.version), "{}: the care places name the reply's own map version", a.id);
        assert_eq!(place_bits(&c.places), place_bits(a.places.as_ref().unwrap()), "{}: the record's care places, bit for bit", a.id);
        let plan = vigil_cloud::demo::floor_plan(&record.layout, a).unwrap();
        let kind = |k: ZoneKind| serde_json::to_value(k).unwrap().as_str().unwrap().to_string();
        let bits = |poly: &[[f32; 2]]| poly.iter().map(|p| [p[0].to_bits(), p[1].to_bits()]).collect::<Vec<_>>();
        let want: Vec<(String, Vec<[u32; 2]>)> = plan.zones.iter().map(|z| (kind(z.kind), bits(&z.polygon))).collect();
        let got: Vec<(String, Vec<[u32; 2]>)> = r.map.zones.iter().map(|z| (z.kind.clone(), bits(&z.polygon))).collect();
        assert_eq!(got, want, "{}: the reply's zones are its floor plan's, in order", a.id);
        assert!(r.map.zones.iter().all(|z| z.confirmed), "{}: every zone confirmed", a.id);
    }
}

#[tokio::test]
async fn the_room_node_decides_staff_commands_and_answers_them_through_the_gateway() {
    let h = harness().await;
    let admin = h.account("admin@home.example", "Admin").await;
    h.tenant(&admin, "willow").await;
    let (site, apts) = site(&h, &admin, "willow", 1).await;
    let t = "/api/v1/t/willow";
    let gw = register(&h.pool, "VGW-F0001", DeviceKind::Gateway, "gateway", Utc::now()).await.unwrap();
    let rn = register(&h.pool, "VRN-F0001", DeviceKind::RoomNode, "room node", Utc::now()).await.unwrap();
    claim(&h, &admin, "willow", &gw, &site.id, None).await.unwrap();
    claim(&h, &admin, "willow", &rn, &site.id, Some(&apts[0].id)).await.unwrap();
    let headers = [("x-vigil-serial", gw.serial.clone()), ("authorization", format!("Factory {}", gw.factory_secret))];
    let h2: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let boot: BootstrapReply = h.api.json(Method::POST, "/device/v1/bootstrap", &h2, NO_BODY).await.unwrap();
    let cred = format!("Device {}", boot.credential.unwrap());
    let mut seq = 0u64;
    let mut up = |t: f64, body: UplinkBody| {
        seq += 1;
        Uplink { seq, source: rn.serial.clone(), device_t: MonoS::new(t), at_unix_ms: h.clock.now().timestamp_millis(), body }
    };
    let mut rec = record(&rn.serial, &[(1.0, EventKind::Fall, Severity::Alarm)], &[0]);
    let mut broken = rec.clone();
    broken.headlines.clear();
    let (code, reason) = refused(&h, &cred, up(1.0, UplinkBody::Episode { episode: broken })).await;
    assert_eq!(code, RejectionCode::Invalid, "a record has its headlines: {reason}");
    let _ = uplink(&h, &cred, vec![up(1.0, UplinkBody::Episode { episode: rec.clone() })]).await;
    let alarms_of = || async { h.call::<Vec<AlarmView>>(Method::GET, &format!("{t}/sites/{}/alarms", site.id), Some(&admin), NO_BODY).await.unwrap() };
    let id = alarms_of().await[0].id.clone();
    let p = format!("{t}/alarms/{id}/resolve");
    let resolve = |checks: Option<PostFallChecks>, command_id: Option<&str>| ResolveAlarmRequest {
        note: "Back in bed".into(),
        post_fall: checks,
        command_id: command_id.map(str::to_string),
    };
    assert_eq!(h.call::<CommandQueued>(Method::POST, &p, Some(&admin), Some(&resolve(None, Some("zoë")))).await.unwrap_err().status, 400, "command ids are printable ASCII");
    // The cloud does not judge the checks: the command goes to the node, which refuses it.
    let first: CommandQueued = h.call(Method::POST, &p, Some(&admin), Some(&resolve(None, Some("app/1")))).await.unwrap();
    let relayed = uplink(&h, &cred, vec![]).await.commands;
    assert_eq!((relayed.len(), relayed[0].body.post_fall.is_none(), relayed[0].body.id.as_str()), (1, true, "app/1"));
    rec.refused.push(RefusedAction {
        t: MonoS::new(30.0),
        action: StaffActionKind::Resolve,
        by: Some(relayed[0].body.actor.clone()),
        command_id: Some(first.command_id.clone()),
        reason: PostFallChecks::MISSING.into(),
    });
    let _ = uplink(&h, &cred, vec![up(30.0, UplinkBody::Episode { episode: rec.clone() })]).await;
    let refused = &alarms_of().await[0];
    assert_eq!((refused.stage, refused.refused.len()), (AlarmStage::Raised, 1), "a refused resolve leaves it open");
    assert_eq!(refused.refused[0].reason, PostFallChecks::MISSING);
    assert_eq!(refused.commands[0].outcome, Some(CommandOutcome::Rejected { reason: PostFallChecks::MISSING.into() }));
    // With the checks, the node applies it; its answer comes as a command result, then the record.
    let checks = PostFallChecks {
        fracture_signs: true,
        spinal_injury_signs: false,
        moved: MoveMethod::LiftingEquipment,
        medical_examination_by: "GP, requested 02:25".into(),
        head_injury_suspected: false,
    };
    let second: CommandQueued = h.call(Method::POST, &p, Some(&admin), Some(&resolve(Some(checks.clone()), None))).await.unwrap();
    assert_eq!(second.seq, 2);
    let relayed = uplink(&h, &cred, vec![]).await.commands;
    assert_eq!(relayed.iter().map(|c| c.body.seq).collect::<Vec<_>>(), vec![2], "answered commands are not relayed again");
    assert!(signed_by(&h.command_key, &relayed[0]));
    let result = UplinkBody::CommandResult { id: second.command_id.clone(), seq: 2, outcome: CommandOutcome::Applied };
    let _ = uplink(&h, &cred, vec![up(40.0, result)]).await;
    rec.resolved_t = Some(MonoS::new(40.0));
    rec.resolution = Some(EpisodeResolution::Staff);
    rec.acknowledged_t = Some(MonoS::new(40.0));
    rec.post_fall = Some(checks.clone());
    rec.applied_commands.push(second.command_id.clone());
    let _ = uplink(&h, &cred, vec![up(40.0, UplinkBody::Episode { episode: rec.clone() })]).await;
    let done = &alarms_of().await[0];
    assert_eq!((done.stage, done.post_fall.as_ref()), (AlarmStage::Resolved, Some(&checks)));
    assert_eq!(done.commands.iter().map(|c| c.outcome.clone()).collect::<Vec<_>>(), vec![
        Some(CommandOutcome::Rejected { reason: PostFallChecks::MISSING.into() }),
        Some(CommandOutcome::Applied),
    ]);
    // A command the node cannot place (another boot) is answered Stale; an
    // unanswered one is relayed again even after it expired, so the node's
    // sequence never waits behind a gap.
    let stale: CommandQueued = h.call(Method::POST, &format!("{t}/alarms/{id}/ack"), Some(&admin), NO_BODY).await.unwrap();
    h.clock.advance_to(h.clock.now() + Duration::minutes(20));
    let relayed = uplink(&h, &cred, vec![]).await.commands;
    assert_eq!(relayed.iter().map(|c| c.body.seq).collect::<Vec<_>>(), vec![3]);
    assert!(relayed[0].body.expires_at_ms < h.clock.now().timestamp_millis(), "expired, still relayed");
    let reason = "no episode with that key on the room node's current boot".to_string();
    let _ = uplink(&h, &cred, vec![up(50.0, UplinkBody::CommandResult { id: stale.command_id, seq: 3, outcome: CommandOutcome::Stale { reason: reason.clone() } })]).await;
    assert!(uplink(&h, &cred, vec![]).await.commands.is_empty());
    assert_eq!(alarms_of().await[0].commands[2].outcome, Some(CommandOutcome::Stale { reason }));
    // A service without the command key takes no staff actions.
    let unsigned = AppState::new(h.pool.clone(), Arc::new(h.clock.clone()), Ids::Random);
    let plain = Transport::InProcess(router(unsigned, &[]));
    let (code, _) = plain.call(Method::POST, &format!("{t}/alarms/{id}/ack"), &[("authorization", &bearer(&admin))], None).await.unwrap();
    assert_eq!(code, 503);

    // The room node's status card reaches the site's status list under the cloud's own ids.
    let card = ResidentStatusCard {
        resident_id: "whoever-the-node-thinks".into(),
        apartment_id: "node-local".into(),
        night: "2026-11-11".into(),
        activity: ResidentActivity::Asleep,
        since_clock_s: 84_000.0,
        carer_present: false,
        breathing_bpm: Some(13.5),
        breathing_clock_s: Some(86_000.0),
        updated_clock_s: 86_400.0,
        provenance: Provenance { kind: ProvenanceKind::MeasuredInSim, method: "vigil-insights test".into(), inputs: vec![], notes: vec![] },
    };
    let _ = uplink(&h, &cred, vec![up(60.0, UplinkBody::StatusCard { card })]).await;
    let cards: Vec<ResidentStatusCard> = h.call(Method::GET, &format!("{t}/sites/{}/status", site.id), Some(&admin), NO_BODY).await.unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!((cards[0].apartment_id.as_str(), cards[0].resident_id.as_str(), cards[0].activity), (apts[0].id.as_str(), "", ResidentActivity::Asleep));
}

/// A room node's times are seconds on its monotonic clock since boot. The same
/// episode reported by a node just booted and by one up for 100 days, at the same
/// wall-clock time (so their t = 0 differ by exactly the uptime), is the same alarm
/// on the wall clock, to the millisecond.
#[tokio::test]
async fn an_episode_reported_after_100_days_of_uptime_has_the_wall_clock_times_it_has_at_boot() {
    let h = harness().await;
    let admin = h.account("admin@home.example", "Admin").await;
    h.tenant(&admin, "willow").await;
    let (site, apts) = site(&h, &admin, "willow", 2).await;
    let gw = register(&h.pool, "VGW-U0001", DeviceKind::Gateway, "gateway", Utc::now()).await.unwrap();
    claim(&h, &admin, "willow", &gw, &site.id, None).await.unwrap();
    let mut nodes = Vec::new();
    for (i, apt) in apts.iter().enumerate() {
        let rn = register(&h.pool, &format!("VRN-U000{}", i + 1), DeviceKind::RoomNode, "room node", Utc::now()).await.unwrap();
        claim(&h, &admin, "willow", &rn, &site.id, Some(&apt.id)).await.unwrap();
        nodes.push(rn.serial);
    }
    let headers = [("x-vigil-serial", gw.serial.clone()), ("authorization", format!("Factory {}", gw.factory_secret))];
    let h2: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let boot: BootstrapReply = h.api.json(Method::POST, "/device/v1/bootstrap", &h2, NO_BODY).await.unwrap();
    let cred = format!("Device {}", boot.credential.unwrap());

    // One fall, its times in seconds after the node's boot (to the millisecond, off whole seconds).
    let fall = |source: &str, uptime: f64| {
        let t = |s: f64| MonoS::new(uptime + s);
        let mut e = record(source, &[(uptime + 12.345, EventKind::BedExit, Severity::Alert), (uptime + 15.678, EventKind::Fall, Severity::Alarm)], &[0, 1]);
        e.responses = vec![
            EpisodeResponse { t: t(20.402), kind: EventKind::RobotDispatched, source: "VRB-U0001".into() },
            EpisodeResponse { t: t(61.007), kind: EventKind::RobotArrived, source: "VRB-U0001".into() },
        ];
        e.escalated_t = Some(t(135.678));
        (e.acknowledged_t, e.acknowledged_by) = (Some(t(150.25)), Some("account:carer".into()));
        (e.arrived_t, e.arrived_by) = (Some(t(190.5)), Some("account:carer".into()));
        e.refused.push(RefusedAction {
            t: t(200.125),
            action: StaffActionKind::Resolve,
            by: Some("account:carer".into()),
            command_id: Some(format!("{source}/1/resolve")),
            reason: PostFallChecks::MISSING.into(),
        });
        (e.resolved_t, e.resolved_by, e.resolution) = (Some(t(260.875)), Some("account:carer".into()), Some(EpisodeResolution::Staff));
        // Reported a little after its last change, at the same wall-clock time from either node.
        Uplink { seq: 1, source: source.into(), device_t: t(261.0), at_unix_ms: h.clock.now().timestamp_millis(), body: UplinkBody::Episode { episode: e } }
    };
    let uptime = 100.0 * 86_400.0;
    let ack = uplink(&h, &cred, vec![fall(&nodes[0], 0.0), fall(&nodes[1], uptime)]).await;
    assert_eq!(ack.accepted, 2, "{ack:?}");

    let alarms: Vec<AlarmView> = h.call(Method::GET, &format!("/api/v1/t/willow/sites/{}/alarms", site.id), Some(&admin), NO_BODY).await.unwrap();
    let of = |serial: &str| alarms.iter().find(|a| a.source == serial).unwrap_or_else(|| panic!("no alarm from {serial}: {alarms:?}"));
    let times = |a: &AlarmView| {
        vec![
            Some(a.raised_at.clone()),
            Some(a.headline_at.clone()),
            a.robot_dispatched_at.clone(),
            a.robot_arrived_at.clone(),
            a.escalated_at.clone(),
            a.acknowledged_at.clone(),
            a.staff_arrived_at.clone(),
            a.refused.first().map(|r| r.at.clone()),
            a.resolved_at.clone(),
        ]
    };
    let (at_boot, after_100_days) = (times(of(&nodes[0])), times(of(&nodes[1])));
    assert!(at_boot.iter().all(Option::is_some), "every time is shown: {at_boot:?}");
    assert_eq!(after_100_days, at_boot, "the node times after 100 days of uptime are the same instants");
    // And they are the node's instants on the wall clock: raised 261.000 - 12.345 s before the report.
    let reported = h.clock.now().timestamp_millis();
    assert_eq!(at_boot[0].as_deref(), Some(vigil_cloud::clock::rfc3339(Utc.timestamp_millis_opt(reported - 248_655).unwrap()).as_str()));
    assert_eq!(at_boot[8].as_deref(), Some(vigil_cloud::clock::rfc3339(Utc.timestamp_millis_opt(reported - 125).unwrap()).as_str()));
}

/// A room node that boots on the product's default care plan tells staff
/// (vigil_care::notices): its CareNotProvisioned notice (a silent Alert) and,
/// once it is provisioned, its CareProvisioned (Info) are taken in like any
/// room-node event (events.kind is free text: no migration) and shown on the
/// site's events as the node sent them, raising no alarm.
#[tokio::test]
async fn a_room_node_s_care_plan_notices_are_taken_in_as_its_events() {
    let h = harness().await;
    let admin = h.account("admin@notices.example", "Admin").await;
    h.tenant(&admin, "rowan").await;
    let (site, apts) = site(&h, &admin, "rowan", 1).await;
    let gw = register(&h.pool, "VGW-N0001", DeviceKind::Gateway, "gateway", Utc::now()).await.unwrap();
    claim(&h, &admin, "rowan", &gw, &site.id, None).await.unwrap();
    let rn = register(&h.pool, "VRN-N0001", DeviceKind::RoomNode, "room node", Utc::now()).await.unwrap();
    claim(&h, &admin, "rowan", &rn, &site.id, Some(&apts[0].id)).await.unwrap();
    let headers = [("x-vigil-serial", gw.serial.clone()), ("authorization", format!("Factory {}", gw.factory_secret))];
    let h2: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let boot: BootstrapReply = h.api.json(Method::POST, "/device/v1/bootstrap", &h2, NO_BODY).await.unwrap();
    let cred = format!("Device {}", boot.credential.unwrap());
    // The two notices as the care node raises them (vigil_care::notices; their texts start so).
    let not = (EventKind::CareNotProvisioned, Severity::Alert, "care not provisioned: running on product defaults. The door alerts are off");
    let yes = (EventKind::CareProvisioned, Severity::Info, "care provisioned: the room node runs the resident's commissioned care plan");
    let up = |seq: u64, t: f64, (kind, severity, message): (EventKind, Severity, &str)| Uplink {
        seq,
        source: rn.serial.clone(),
        device_t: MonoS::new(t),
        at_unix_ms: h.clock.now().timestamp_millis(),
        body: UplinkBody::Event { kind, severity, message: message.into(), state: None },
    };
    let ack = uplink(&h, &cred, vec![up(1, 0.5, not), up(2, 30.0, yes)]).await;
    assert_eq!((ack.accepted, ack.rejected.len()), (2, 0), "{ack:?}");
    let events: Vec<EventView> = h.call(Method::GET, &format!("/api/v1/t/rowan/sites/{}/events", site.id), Some(&admin), NO_BODY).await.unwrap();
    let shown: Vec<(EventKind, Severity, &str)> = events.iter().map(|e| (e.kind, e.severity, e.message.as_str())).collect();
    for n in [not, yes] {
        assert!(shown.contains(&n), "{:?} shown as sent: {shown:?}", n.0);
    }
    let alarms: Vec<AlarmView> = h.call(Method::GET, &format!("/api/v1/t/rowan/sites/{}/alarms", site.id), Some(&admin), NO_BODY).await.unwrap();
    assert!(alarms.is_empty(), "a notice is no alarm: {alarms:?}");
}

#[tokio::test]
async fn the_service_runs_only_as_a_role_bound_by_row_level_security() {
    use vigil_cloud::api::guard_rls;
    use vigil_cloud::clock::SystemClock;
    let pg = TempPostgres::start(&scratch()).await.unwrap();
    let owner = connect(&pg.url).await.unwrap();
    migrate(&owner).await.unwrap();
    // A superuser (like a managed database's BYPASSRLS owner) would see every tenant: refused.
    let superuser = connect(&format!("postgres://postgres_admin@127.0.0.1:{}/vigil", pg.port)).await.unwrap();
    for (pool, want) in [(owner.clone(), 200), (superuser, 503)] {
        let state = AppState::new(pool.clone(), Arc::new(SystemClock), Ids::Random);
        let api = Transport::InProcess(guard_rls(router(state, &[]), pool));
        assert_eq!(api.call(Method::GET, "/api/v1/health", &[], None).await.unwrap().0, want);
    }
    // The service's own role, provisioned by the schema owner, is bound and reaches every table,
    // including tables later migrations create (default privileges).
    let password = vigil_cloud::ids::secret_token();
    vigil_cloud::db::provision_app_role(&owner, "vigil_app", &password).await.unwrap();
    sqlx::query("create table later_table (x int)").execute(&owner).await.unwrap();
    let app = connect(&format!("postgres://vigil_app:{password}@127.0.0.1:{}/vigil", pg.port)).await.unwrap();
    assert!(vigil_cloud::db::bound_by_rls(&app).await.unwrap());
    let n: i64 = sqlx::query_scalar("select count(*) from tenants").fetch_one(&app).await.unwrap();
    assert_eq!(n, 0);
    sqlx::query("insert into later_table values (1)").execute(&app).await.unwrap();
    // Rotating the password keeps the role usable.
    let rotated = vigil_cloud::ids::secret_token();
    vigil_cloud::db::provision_app_role(&owner, "vigil_app", &rotated).await.unwrap();
    assert!(connect(&format!("postgres://vigil_app:{rotated}@127.0.0.1:{}/vigil", pg.port)).await.is_ok());
    assert!(vigil_cloud::db::provision_app_role(&owner, "Bad Role", &rotated).await.is_err());
}

#[tokio::test]
async fn onboarding_invites_staff_with_roles_and_corrects_the_home() {
    let h = harness().await;
    let admin = h.account("admin@maple.example", "Admin").await;
    h.tenant(&admin, "maple").await;
    let (site, apts) = site(&h, &admin, "maple", 1).await;
    let t = "/api/v1/t/maple";
    assert_eq!(site.address.as_deref(), Some("1 Example Road, Copenhagen"), "trimmed");

    // A typo is corrected, not a new home: name, time zone, the address cleared.
    let fix = UpdateSiteRequest { name: Some("Maple House".into()), address: Some(String::new()), timezone: Some("Europe/Oslo".into()) };
    let fixed: SiteView = h.call(Method::PATCH, &format!("{t}/sites/{}", site.id), Some(&admin), Some(&fix)).await.unwrap();
    assert_eq!((fixed.name.as_str(), fixed.timezone.as_str(), fixed.address.as_deref()), ("Maple House", "Europe/Oslo", None));
    let bad = serde_json::json!({ "timezone": "europe/oslo" });
    assert_eq!(h.status(Method::PATCH, &format!("{t}/sites/{}", site.id), Some(&admin), Some(bad)).await, 400);
    // The clock item follows, and every item's value is readable.
    let comm: CommissioningView = h.call(Method::GET, &format!("{t}/sites/{}/commissioning", site.id), Some(&admin), NO_BODY).await.unwrap();
    let clock = comm.items.iter().find(|i| i.category == DataCategory::ClockTimezone).unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(&clock.value).unwrap()["timezone"], "Europe/Oslo");

    // Invitations: a token shown once, a public look-up, accepted by creating the account.
    let invite = |email: &str, role: MemberRole| CreateInviteRequest { email: email.into(), role, resident_id: None };
    let carer: InviteView =
        h.call(Method::POST, &format!("{t}/invites"), Some(&admin), Some(&invite("Cora@Maple.example", MemberRole::Carer))).await.unwrap();
    let token = carer.token.clone().expect("shown once");
    assert_eq!((carer.email.as_str(), carer.role), ("cora@maple.example", MemberRole::Carer));
    let listed: Vec<InviteView> = h.call(Method::GET, &format!("{t}/invites"), Some(&admin), NO_BODY).await.unwrap();
    assert!(listed.iter().all(|i| i.token.is_none()), "never listed with its token");
    let info: InviteInfo = h.call(Method::GET, &format!("/api/v1/invites/{token}"), None, NO_BODY).await.unwrap();
    assert_eq!((info.tenant_name.as_str(), info.email.as_str(), info.role), ("MAPLE", "cora@maple.example", MemberRole::Carer));
    let accept = format!("/api/v1/invites/{token}/accept");
    assert_eq!(h.status(Method::POST, &accept, None, Some(serde_json::json!({}))).await, 401, "sign in or create the account");
    let new_account = AcceptInviteRequest { display_name: Some("Cora".into()), password: Some("a long passphrase".into()) };
    let cora: SessionView = h.call(Method::POST, &accept, None, Some(&new_account)).await.unwrap();
    let joined: Vec<(&str, MemberRole)> = cora.me.memberships.iter().map(|m| (m.tenant_slug.as_str(), m.role)).collect();
    assert_eq!(joined, vec![("maple", MemberRole::Carer)]);
    assert_eq!(h.status(Method::POST, &accept, None, Some(serde_json::to_value(&new_account).unwrap())).await, 404, "used once");
    let again = serde_json::to_value(invite("cora@maple.example", MemberRole::Nurse)).unwrap();
    assert_eq!(h.status(Method::POST, &format!("{t}/invites"), Some(&admin), Some(again)).await, 409, "already a member");

    // An existing account accepts signed in, as the invited address only.
    let nina = h.account("nina@maple.example", "Nina").await;
    let other = h.account("other@maple.example", "Other").await;
    let nurse: InviteView =
        h.call(Method::POST, &format!("{t}/invites"), Some(&admin), Some(&invite("nina@maple.example", MemberRole::Nurse))).await.unwrap();
    let accept = format!("/api/v1/invites/{}/accept", nurse.token.unwrap());
    assert_eq!(h.status(Method::POST, &accept, Some(&other), Some(serde_json::json!({}))).await, 403, "another address");
    let _: SessionView = h.call(Method::POST, &accept, Some(&nina), Some(&AcceptInviteRequest::default())).await.unwrap();
    // The staff app enrols the care staff who answer calls.
    let comm: CommissioningView = h.call(Method::GET, &format!("{t}/sites/{}/commissioning", site.id), Some(&admin), NO_BODY).await.unwrap();
    let app = comm.items.iter().find(|i| i.category == DataCategory::StaffApp).unwrap();
    let carers = serde_json::from_str::<serde_json::Value>(&app.value).unwrap()["carers"].clone();
    assert_eq!(carers, serde_json::json!(["cora@maple.example", "nina@maple.example"]));

    // Revoked, replaced or expired invitations cannot be used.
    let x: InviteView = h.call(Method::POST, &format!("{t}/invites"), Some(&admin), Some(&invite("x@maple.example", MemberRole::Carer))).await.unwrap();
    let revoked: InviteView = h.call(Method::POST, &format!("{t}/invites/{}/revoke", x.id), Some(&admin), NO_BODY).await.unwrap();
    assert!(revoked.revoked_at.is_some());
    assert_eq!(h.status(Method::GET, &format!("/api/v1/invites/{}", x.token.unwrap()), None, None).await, 404);
    assert_eq!(h.status(Method::POST, &format!("{t}/invites/{}/revoke", carer.id), Some(&admin), None).await, 409, "accepted: not revocable");
    let y1: InviteView = h.call(Method::POST, &format!("{t}/invites"), Some(&admin), Some(&invite("y@maple.example", MemberRole::Carer))).await.unwrap();
    let y2: InviteView = h.call(Method::POST, &format!("{t}/invites"), Some(&admin), Some(&invite("y@maple.example", MemberRole::Nurse))).await.unwrap();
    assert_eq!(h.status(Method::GET, &format!("/api/v1/invites/{}", y1.token.unwrap()), None, None).await, 404, "replaced");
    let y2 = format!("/api/v1/invites/{}", y2.token.unwrap());
    assert_eq!(h.status(Method::GET, &y2, None, None).await, 200);
    let z = serde_json::to_value(invite("z@maple.example", MemberRole::Carer)).unwrap();
    assert_eq!(h.status(Method::POST, &format!("{t}/invites"), Some(&nina), Some(z)).await, 403, "admins invite");

    // A carer reads the organisation and answers calls, but does no clinical work.
    let cora = cora.token;
    assert_eq!(h.status(Method::GET, t, Some(&cora), None).await, 200);
    let admit = serde_json::json!({ "label": "R.K.", "usesWalkingAid": false, "fallRisk": "Low" });
    let resident = format!("{t}/apartments/{}/resident", apts[0].id);
    assert_eq!(h.status(Method::POST, &resident, Some(&cora), Some(admit.clone())).await, 403);
    assert_eq!(h.status(Method::POST, &resident, Some(&nina), Some(admit)).await, 200);
    assert_eq!(h.status(Method::GET, &format!("{t}/members"), Some(&cora), None).await, 403);

    // A floor plan's arrival is on the staff's change feed.
    let before: ChangeFeed = h.call(Method::GET, &format!("{t}/changes?after=0"), Some(&admin), NO_BODY).await.unwrap();
    let import = FloorPlanImport { format: FLOOR_PLAN_FORMAT.into(), document: layout_doc() };
    let map: MapVersionView = h.call(Method::POST, &format!("{t}/apartments/{}/maps", apts[0].id), Some(&admin), Some(&import)).await.unwrap();
    let feed: ChangeFeed = h.call(Method::GET, &format!("{t}/changes?after={}", before.cursor), Some(&admin), NO_BODY).await.unwrap();
    assert!(feed.messages.iter().any(|m| matches!(m, LiveMessage::Map { apartment_id, map: v } if *apartment_id == apts[0].id && v.id == map.id)));

    // An open invitation expires after 7 days (last: the sessions above expire too).
    h.clock.advance_to(h.clock.now() + Duration::days(8));
    assert_eq!(h.status(Method::GET, &y2, None, None).await, 404, "expired");
}
