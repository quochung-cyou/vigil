//! The uplink against Vigil Cloud itself: the cloud's router and ingest
//! (vigil-cloud) on a private Postgres (vigil_cloud::pgtemp), served over
//! loopback HTTP, with a gateway and a room node registered at the factory
//! and claimed by a care home's admin through the API. Exercises the real
//! HTTP client, outbox and sender policy: polling while unclaimed, the
//! claim, alarm-first batching, an outage (the platform answering 503), a
//! revoked credential, and a gateway restart that resends what the cloud
//! already stored. The room node's record of an E-Call press, sent by the
//! gateway, becomes the site's alarm, as the staff app reads it.

use axum::extract::Request;
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use vigil_cloud::api::router;
use vigil_cloud::clock::SystemClock;
use vigil_cloud::db::{connect, migrate};
use vigil_cloud::factory::{register, FactoryDevice};
use vigil_cloud::ids::Ids;
use vigil_cloud::pgtemp::TempPostgres;
use vigil_cloud::transport::{bearer, Transport, NO_BODY};
use vigil_cloud::AppState;
use vigil_contract::*;
use vigil_uplink::{CloudClient, DeadLetters, Identity, Limits, Outbox, Policy, Step, Uplinker};

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("vigil-uplink-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn event(kind: EventKind, severity: Severity, message: &str) -> UplinkBody {
    UplinkBody::Event { kind, severity, message: message.into(), state: None }
}

fn heartbeat() -> UplinkBody {
    UplinkBody::Heartbeat { firmware: "vigil 0.1.0".into(), uptime_s: 1.0, os: "QNX 8.0".into() }
}

async fn post<T: serde::de::DeserializeOwned>(api: &Transport, path: &str, token: Option<&str>, body: &impl serde::Serialize) -> T {
    let auth = token.map(bearer);
    let headers: Vec<(&str, &str)> = auth.iter().map(|a| ("authorization", a.as_str())).collect();
    api.json(Method::POST, path, &headers, Some(body)).await.unwrap()
}

/// The cloud, a care home with one apartment, and a gateway and room node from the factory.
struct Cloud {
    _pg: TempPostgres,
    api: Transport,
    base: String,
    down: Arc<AtomicBool>,
    admin: String,
    site: SiteView,
    apartment: String,
    gateway: FactoryDevice,
    room_node: FactoryDevice,
    robot: FactoryDevice,
}

impl Cloud {
    async fn start() -> Cloud {
        let pg = TempPostgres::start(&tmp("pg")).await.expect("private postgres");
        let pool = connect(&pg.url).await.unwrap();
        migrate(&pool).await.unwrap();
        let state = AppState::new(pool.clone(), Arc::new(SystemClock), Ids::Random);
        // An outage as the platform reports one: every request answered 503 while `down`.
        let down = Arc::new(AtomicBool::new(false));
        let gate = Arc::clone(&down);
        let app = router(state, &[]).layer(axum::middleware::from_fn(move |req: Request, next: Next| {
            let gate = Arc::clone(&gate);
            async move {
                if gate.load(Ordering::SeqCst) {
                    StatusCode::SERVICE_UNAVAILABLE.into_response()
                } else {
                    let r: Response = next.run(req).await;
                    r
                }
            }
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let api = Transport::InProcess(app.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let session: SessionView = post(
            &api,
            "/api/v1/auth/register",
            None,
            &RegisterRequest { email: "admin@home.example".into(), password: "a long passphrase".into(), display_name: "Admin".into() },
        )
        .await;
        let admin = session.token;
        let t = "/api/v1/t/willow";
        let tok = Some(admin.as_str());
        let _: TenantView = post(&api, "/api/v1/tenants", tok, &CreateTenantRequest { name: "WILLOW".into(), slug: "willow".into() }).await;
        let site: SiteView =
            post(&api, &format!("{t}/sites"), tok, &CreateSiteRequest { name: "Home".into(), timezone: "Europe/Copenhagen".into(), address: None }).await;
        let unit: UnitView = post(&api, &format!("{t}/sites/{}/units", site.id), tok, &CreateUnitRequest { name: "Wing".into() }).await;
        let apts: Vec<ApartmentView> =
            post(&api, &format!("{t}/units/{}/apartments", unit.id), tok, &CreateApartmentsRequest { labels: vec!["Room 1".into()], site_model_ids: vec![] }).await;
        let now = chrono::Utc::now();
        let gateway = register(&pool, "VGW-U0001", DeviceKind::Gateway, "gateway", now).await.unwrap();
        let room_node = register(&pool, "VRN-U0001", DeviceKind::RoomNode, "room node", now).await.unwrap();
        let robot = register(&pool, "VRB-U0001", DeviceKind::Robot, "robot", now).await.unwrap();
        Cloud { _pg: pg, api, base, down, admin, site, apartment: apts[0].id.clone(), gateway, room_node, robot }
    }

    async fn claim(&self, d: &FactoryDevice, apartment: Option<&str>) {
        let auth = bearer(&self.admin);
        let req = ClaimDeviceRequest {
            serial: d.serial.clone(),
            claim_code: d.claim_code.clone(),
            site_id: self.site.id.clone(),
            apartment_id: apartment.map(str::to_string),
        };
        let _: DeviceView =
            self.api.json(Method::POST, "/api/v1/t/willow/devices/claim", &[("authorization", auth.as_str())], Some(&req)).await.unwrap();
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> T {
        let auth = bearer(&self.admin);
        self.api.json(Method::GET, path, &[("authorization", auth.as_str())], NO_BODY).await.unwrap()
    }
}

#[test]
fn claim_send_outage_revocation_and_restart_against_the_cloud() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let cloud = rt.block_on(Cloud::start());
    let rn = cloud.room_node.serial.clone();
    let dir = tmp("gateway");
    let identity = Identity { serial: cloud.gateway.serial.clone(), factory_secret: cloud.gateway.factory_secret.clone() };
    // This test counts messages; the gateway's own heartbeat has its own test below.
    let policy = Policy { unclaimed_poll_ms: 1_000, heartbeat_ms: None, ..Policy::default() };
    let mut ob = Outbox::open(&dir.join("outbox"), Limits::default()).unwrap();
    let mut up = Uplinker::new(CloudClient::new(&cloud.base).unwrap(), identity.clone(), policy, &dir).unwrap();
    let t0 = chrono::Utc::now().timestamp_millis();

    // Not claimed yet: the cloud says wait, nothing is sent, outputs stay queued.
    ob.enqueue(&rn, MonoS::new(1.0), t0, heartbeat()).unwrap();
    assert_eq!(up.step(&mut ob, t0).unwrap(), Step::Unclaimed);
    assert_eq!(up.step(&mut ob, t0 + 500).unwrap(), Step::Idle, "poll period respected");
    rt.block_on(cloud.claim(&cloud.gateway, None));
    rt.block_on(cloud.claim(&cloud.room_node, Some(&cloud.apartment)));
    assert_eq!(up.step(&mut ob, t0 + 1_000).unwrap(), Step::Claimed { site_id: Some(cloud.site.id.clone()) });

    // A heartbeat alone waits for the flush interval; an E-Call goes at once and carries it along.
    assert_eq!(up.step(&mut ob, t0 + 1_100).unwrap(), Step::Idle);
    ob.enqueue(&rn, MonoS::new(2.0), t0 + 1_200, event(EventKind::ECall, Severity::Alarm, "E-Call: the resident pressed the pendant")).unwrap();
    // The room node's care rules open an episode for the press and report its record.
    let press = serde_json::json!({
        "id": 1, "boot": 1, "bootNonce": "0123456789abcdef", "apartmentId": "apt-1", "residentId": "r-1", "source": rn,
        "openedT": 2.0, "raised": [{"t": 2.0, "kind": "ECall", "severity": "Alarm"}],
        "headlines": [{"t": 2.0, "kind": "ECall", "severity": "Alarm"}],
        "acknowledgedT": null, "acknowledgedBy": null, "arrivedT": null, "arrivedBy": null, "escalatedT": null,
        "resolvedT": null, "resolvedBy": null, "resolution": null, "responses": [], "refused": [], "postFall": null,
        "appliedCommands": []
    });
    ob.enqueue(&rn, MonoS::new(2.0), t0 + 1_200, UplinkBody::Episode { episode: serde_json::from_value(press).unwrap() }).unwrap();
    assert_eq!(up.step(&mut ob, t0 + 1_200).unwrap(), Step::Sent { messages: 3, duplicates: 0, refused: vec![] });
    assert_eq!(ob.pending_len(), 0);
    let alarms: Vec<AlarmView> = rt.block_on(cloud.get(&format!("/api/v1/t/willow/sites/{}/alarms", cloud.site.id)));
    assert_eq!(alarms.len(), 1, "the press is the site's alarm in the staff app");
    assert_eq!((alarms[0].trigger_kind, alarms[0].severity), (EventKind::ECall, Severity::Alarm));

    // Outage: the alert is kept and retried with backoff, then delivered once.
    cloud.down.store(true, Ordering::SeqCst);
    ob.enqueue(&rn, MonoS::new(3.0), t0 + 2_000, event(EventKind::PendantNotHeard, Severity::Alert, "Pendant not heard")).unwrap();
    let Step::Failed { retry_in_ms, .. } = up.step(&mut ob, t0 + 2_000).unwrap() else { panic!("expected a failure") };
    assert!((500..=1_000).contains(&retry_in_ms), "first backoff is 0.5-1 x 1 s, got {retry_in_ms}");
    assert_eq!(up.step(&mut ob, t0 + 2_000 + retry_in_ms - 1).unwrap(), Step::Idle);
    let Step::Failed { retry_in_ms: r2, .. } = up.step(&mut ob, t0 + 2_000 + retry_in_ms).unwrap() else { panic!("expected a failure") };
    assert!((1_000..=2_000).contains(&r2), "second backoff doubles, got {r2}");
    cloud.down.store(false, Ordering::SeqCst);
    assert_eq!(up.step(&mut ob, t0 + 10_000).unwrap(), Step::Sent { messages: 1, duplicates: 0, refused: vec![] });

    // The gateway is bootstrapped again elsewhere (a re-provisioned unit): the cloud revokes
    // this credential; the uplink bootstraps again and resends.
    let f = format!("Factory {}", cloud.gateway.factory_secret);
    let _: BootstrapReply = rt
        .block_on(cloud.api.json(Method::POST, "/device/v1/bootstrap", &[("x-vigil-serial", &cloud.gateway.serial), ("authorization", &f)], NO_BODY))
        .unwrap();
    ob.enqueue(&rn, MonoS::new(4.0), t0 + 20_000, event(EventKind::ECallCancelled, Severity::Info, "E-Call cancelled at the pendant")).unwrap();
    assert_eq!(up.step(&mut ob, t0 + 20_000).unwrap(), Step::Idle, "an Info event waits for the flush interval");
    assert!(matches!(up.step(&mut ob, t0 + 25_000).unwrap(), Step::Failed { .. }), "the revoked credential is refused");
    assert!(!up.has_credential());
    assert!(matches!(up.step(&mut ob, t0 + 30_000).unwrap(), Step::Claimed { .. }));
    assert_eq!(up.step(&mut ob, t0 + 30_000).unwrap(), Step::Sent { messages: 1, duplicates: 0, refused: vec![] });

    // The reply to a delivered batch is lost and the gateway restarts: it resends, and the
    // cloud recognises the repeat. (The batch is delivered here with the gateway's own credential.)
    ob.enqueue(&rn, MonoS::new(5.0), t0 + 40_000, event(EventKind::PendantLowBattery, Severity::Alert, "Pendant battery low")).unwrap();
    let cred = format!("Device {}", std::fs::read_to_string(dir.join("credential")).unwrap().trim());
    let lost = UplinkBatch { messages: ob.batch(10, 1 << 20) };
    let ack: UplinkAck = rt.block_on(cloud.api.json(Method::POST, "/device/v1/uplink", &[("authorization", &cred)], Some(&lost))).unwrap();
    assert_eq!((ack.accepted, ack.duplicates), (1, 0));
    drop(ob);
    drop(up);
    let mut ob = Outbox::open(&dir.join("outbox"), Limits::default()).unwrap();
    let mut up = Uplinker::new(CloudClient::new(&cloud.base).unwrap(), identity, policy, &dir).unwrap();
    assert!(up.has_credential(), "the credential survives a restart");
    assert_eq!(up.step(&mut ob, t0 + 40_000).unwrap(), Step::Sent { messages: 1, duplicates: 1, refused: vec![] });

    // Every event stored exactly once, in order.
    let events: Vec<EventView> = rt.block_on(cloud.get(&format!("/api/v1/t/willow/sites/{}/events", cloud.site.id)));
    let mut mine: Vec<(f64, EventKind)> =
        events.iter().filter(|e| e.source == rn).map(|e| (e.device_t.map_or(f64::NAN, MonoS::secs), e.kind)).collect();
    mine.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(
        mine.iter().map(|(_, k)| *k).collect::<Vec<_>>(),
        [EventKind::ECall, EventKind::PendantNotHeard, EventKind::ECallCancelled, EventKind::PendantLowBattery]
    );
}

#[test]
fn a_refused_message_is_dead_lettered_and_the_rest_of_its_batch_lands() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let cloud = rt.block_on(Cloud::start());
    let gw = cloud.gateway.serial.clone();
    let rn = cloud.room_node.serial.clone();
    let stranger = "VRN-NOT-OURS";
    let dir = tmp("refusals");
    let identity = Identity { serial: gw.clone(), factory_secret: cloud.gateway.factory_secret.clone() };
    let policy = Policy { unclaimed_poll_ms: 1_000, heartbeat_ms: None, ..Policy::default() };
    let mut ob = Outbox::open(&dir.join("outbox"), Limits::default()).unwrap();
    let mut up = Uplinker::new(CloudClient::new(&cloud.base).unwrap(), identity.clone(), policy, &dir).unwrap();
    let t0 = chrono::Utc::now().timestamp_millis();
    rt.block_on(cloud.claim(&cloud.gateway, None));
    rt.block_on(cloud.claim(&cloud.room_node, Some(&cloud.apartment)));
    assert!(matches!(up.step(&mut ob, t0).unwrap(), Step::Claimed { .. }));

    // One batch: a good alert, and one message for each reason the cloud refuses.
    ob.enqueue(&rn, MonoS::new(1.0), t0, event(EventKind::PendantNotHeard, Severity::Alert, "Pendant not heard")).unwrap();
    // Not a device of this site.
    ob.enqueue(stranger, MonoS::new(1.0), t0, event(EventKind::PendantLowBattery, Severity::Alert, "Pendant battery low")).unwrap();
    // A staff action, which no device sends.
    ob.enqueue(&rn, MonoS::new(2.0), t0, event(EventKind::StaffArrived, Severity::Info, "Staff arrived")).unwrap();
    // An apartment's event from the gateway, which has no apartment.
    ob.enqueue(&gw, MonoS::new(1.0), t0, event(EventKind::PendantLowBattery, Severity::Alert, "Pendant battery low")).unwrap();
    let Step::Sent { messages, duplicates, refused } = up.step(&mut ob, t0 + 10_000).unwrap() else { panic!("expected the batch to settle") };
    assert_eq!((messages, duplicates, refused.len()), (4, 0, 3));
    let code_of = |s: &str| refused.iter().filter(|r| r.source == s).map(|r| r.code).collect::<Vec<_>>();
    assert_eq!(code_of(stranger), [RejectionCode::UnknownSource]);
    assert_eq!(code_of(&rn), [RejectionCode::WrongKind]);
    assert_eq!(code_of(&gw), [RejectionCode::Invalid]);
    assert_eq!(ob.pending_len(), 0, "a refused message is not retried");
    let tally = DeadLetters { unknown_source: 1, wrong_kind: 1, invalid: 1, http: 0, unreadable: 0 };
    assert_eq!(up.dead_letters(), tally);

    // The dead-letter file keeps each refused message whole, with the cloud's code and reason.
    let kept: Vec<serde_json::Value> = std::fs::read_to_string(dir.join("deadletter.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(kept.len(), 3);
    for (k, r) in kept.iter().zip(&refused) {
        assert_eq!(k["code"], serde_json::to_value(r.code).unwrap());
        assert_eq!(k["reason"].as_str(), Some(r.reason.as_str()));
        assert!(!r.reason.is_empty());
        assert_eq!((k["message"]["source"].as_str(), k["message"]["seq"].as_u64()), (Some(r.source.as_str()), Some(r.seq)));
    }

    // Only the good alert is stored.
    let events: Vec<EventView> = rt.block_on(cloud.get(&format!("/api/v1/t/willow/sites/{}/events", cloud.site.id)));
    let ours: Vec<(&str, EventKind)> =
        events.iter().filter(|e| [rn.as_str(), gw.as_str(), stranger].contains(&e.source.as_str())).map(|e| (e.source.as_str(), e.kind)).collect();
    assert_eq!(ours, [(rn.as_str(), EventKind::PendantNotHeard)]);

    // After a restart the tally is read back from the file, and the room node's next alarm
    // lands: its refused seq 2 did not move the cloud's high-water mark past seq 3.
    drop(up);
    let mut up = Uplinker::new(CloudClient::new(&cloud.base).unwrap(), identity, policy, &dir).unwrap();
    assert_eq!(up.dead_letters(), tally);
    ob.enqueue(&rn, MonoS::new(3.0), t0 + 20_000, event(EventKind::ECall, Severity::Alarm, "E-Call: the resident pressed the pendant")).unwrap();
    assert_eq!(up.step(&mut ob, t0 + 20_000).unwrap(), Step::Sent { messages: 1, duplicates: 0, refused: vec![] });
}

/// A robot's SiteMap, built from the contract's own types (the shape vigil-mapping writes).
fn robot_map(robot: &str) -> String {
    let map = SiteMap {
        format: SITE_MAP_FORMAT.into(),
        space_id: "apt-1".into(),
        robot_id: robot.into(),
        occupancy: OccupancyGrid::encode([0.0, 0.0], 0.04, 2, 2, [OccupancyState::Free; 4]),
        ceiling_height_m: Some(2.4),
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
        quality: MappingQuality {
            outcome: "Complete".into(),
            duration_s: 600.0,
            distance_m: 40.0,
            keyframes: 300,
            loop_closures: 2,
            odometry_fallbacks: 0,
            free_m2: 30.0,
            back_on_dock: true,
        },
        surfaces: vigil_contract::MapSurfaces::default(),
    };
    serde_json::to_string(&map).unwrap()
}

#[test]
fn the_gateway_reports_itself_and_sends_a_robots_map_after_any_alarm() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let cloud = rt.block_on(Cloud::start());
    let gw = cloud.gateway.serial.clone();
    let rb = cloud.robot.serial.clone();
    let dir = tmp("presence");
    let identity = Identity { serial: gw.clone(), factory_secret: cloud.gateway.factory_secret.clone() };
    let policy = Policy { unclaimed_poll_ms: 1_000, ..Policy::default() };
    let mut ob = Outbox::open(&dir.join("outbox"), Limits::default()).unwrap();
    let mut up = Uplinker::new(CloudClient::new(&cloud.base).unwrap(), identity, policy, &dir).unwrap();
    let t0 = chrono::Utc::now().timestamp_millis();
    let devices = |c: &Cloud| -> Vec<DeviceView> { rt.block_on(c.get("/api/v1/t/willow/devices")) };

    // No heartbeat before the claim: there is nobody to report to.
    assert_eq!(up.step(&mut ob, t0).unwrap(), Step::Unclaimed);
    assert_eq!(ob.pending_len(), 0);
    rt.block_on(cloud.claim(&cloud.gateway, None));
    rt.block_on(cloud.claim(&cloud.robot, Some(&cloud.apartment)));
    assert!(matches!(up.step(&mut ob, t0 + 1_000).unwrap(), Step::Claimed { .. }));

    // Claimed: the heartbeat is queued at once and sent with the flush interval.
    assert_eq!(up.step(&mut ob, t0 + 1_100).unwrap(), Step::Idle);
    assert_eq!(ob.pending_len(), 1, "the gateway's heartbeat");
    assert_eq!(up.step(&mut ob, t0 + 6_200).unwrap(), Step::Sent { messages: 1, duplicates: 0, refused: vec![] });
    let me = devices(&cloud).into_iter().find(|d| d.serial == gw).expect("the gateway is listed");
    assert!(me.online && me.last_seen_at.is_some(), "the gateway shows connected: {me:?}");

    // An outage of three minutes holds one heartbeat, not three.
    cloud.down.store(true, Ordering::SeqCst);
    for minute in 1..=3 {
        let _ = up.step(&mut ob, t0 + 6_200 + minute * 60_000);
    }
    assert_eq!(ob.pending_len(), 1, "one heartbeat waits through the outage");
    cloud.down.store(false, Ordering::SeqCst);
    assert_eq!(up.step(&mut ob, t0 + 400_000).unwrap(), Step::Sent { messages: 1, duplicates: 0, refused: vec![] });

    // A robot's map and an alarm: the alarm goes first, then the map.
    let slot = up.map_slot();
    rt.block_on(cloud.claim(&cloud.room_node, Some(&cloud.apartment)));
    slot.put(&rb, &robot_map(&rb), t0 + 401_000).unwrap();
    let rn = cloud.room_node.serial.clone();
    ob.enqueue(&rn, MonoS::new(1.0), t0 + 401_000, UplinkBody::Event { kind: EventKind::ECall, severity: Severity::Alarm, message: "E-Call".into(), state: None })
        .unwrap();
    assert_eq!(up.step(&mut ob, t0 + 401_000).unwrap(), Step::Sent { messages: 1, duplicates: 0, refused: vec![] }, "the alarm first");
    assert_eq!(up.step(&mut ob, t0 + 401_100).unwrap(), Step::MapSent { source: rb.clone(), version: 1 });
    assert!(slot.is_empty().unwrap(), "a stored map leaves the slot");

    // A map the cloud refuses (it names a device that is not a robot) is kept, not retried.
    slot.put(&gw, &robot_map(&gw), t0 + 402_000).unwrap();
    let Step::MapRejected { source, reason } = up.step(&mut ob, t0 + 402_000).unwrap() else { panic!("expected a refusal") };
    assert_eq!(source, gw);
    assert!(reason.contains("maps come from robots"), "{reason}");
    assert!(slot.is_empty().unwrap());
}
