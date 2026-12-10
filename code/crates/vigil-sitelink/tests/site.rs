//! The site link end to end, against Vigil Cloud itself: its router and
//! ingest on a private Postgres (vigil_cloud::pgtemp), with a gateway, a room
//! node and a robot registered at the factory and claimed through the API.
//! The two devices forward over Noise IK to the gateway's site link
//! (vigil-uplink site.rs), and only the gateway talks to the cloud.

use axum::http::Method;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use vigil_cloud::api::router;
use vigil_cloud::episodes::CommandSigner;
use vigil_cloud::clock::SystemClock;
use vigil_cloud::db::{connect, migrate};
use vigil_cloud::factory::{register, FactoryDevice};
use vigil_cloud::ids::Ids;
use vigil_cloud::pgtemp::TempPostgres;
use vigil_cloud::transport::{bearer, Transport, NO_BODY};
use vigil_cloud::AppState;
use vigil_contract::*;
use vigil_link::secure::{generate_keypair, Keypair, SecureStream};
use vigil_link::site::{SiteRep, SiteReq};
use vigil_care::DeviceEvent;
use vigil_nodes::bus::{IpcBus, ProductBus};
use vigil_nodes::care::CareNode;
use vigil_nodes::msg::CareReq;
use vigil_nodes::runtime::Uplink as _;
use vigil_nodes::{names, serve};
use vigil_sitelink::{DeviceIdentity, Forwarder, Gateway, Step};
use vigil_uplink::site::SiteInbox;
use vigil_uplink::{CloudClient, Identity, Limits, Outbox, Policy, Step as UpStep, Uplinker};

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("vigil-sitelink-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

async fn post<T: serde::de::DeserializeOwned>(api: &Transport, path: &str, token: Option<&str>, body: &impl serde::Serialize) -> T {
    let auth = token.map(bearer);
    let headers: Vec<(&str, &str)> = auth.iter().map(|a| ("authorization", a.as_str())).collect();
    api.json(Method::POST, path, &headers, Some(body)).await.unwrap()
}

struct Cloud {
    _pg: TempPostgres,
    api: Transport,
    base: String,
    admin: String,
    site: SiteView,
    gateway: FactoryDevice,
    room_node: FactoryDevice,
    robot: FactoryDevice,
    /// The public half of this cloud's command key (a new one per run).
    command_key: [u8; 32],
}

impl Cloud {
    async fn start() -> Cloud {
        let pg = TempPostgres::start(&tmp("pg")).await.expect("private postgres");
        let pool = connect(&pg.url).await.unwrap();
        migrate(&pool).await.unwrap();
        let (signer, _seed) = CommandSigner::generate();
        eprintln!("this run's command key: sha256 {}", signer.fingerprint());
        let command_key: [u8; 32] = URL_SAFE_NO_PAD.decode(signer.public_key_b64()).unwrap().try_into().unwrap();
        let state = AppState::new(pool.clone(), Arc::new(SystemClock), Ids::Random).with_signer(signer);
        let app = router(state, &[]);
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
        let tok = Some(admin.as_str());
        let t = "/api/v1/t/oak";
        let _: TenantView = post(&api, "/api/v1/tenants", tok, &CreateTenantRequest { name: "OAK".into(), slug: "oak".into() }).await;
        let site: SiteView = post(&api, &format!("{t}/sites"), tok, &CreateSiteRequest { name: "Home".into(), timezone: "Europe/Copenhagen".into(), address: None }).await;
        let unit: UnitView = post(&api, &format!("{t}/sites/{}/units", site.id), tok, &CreateUnitRequest { name: "Wing".into() }).await;
        let apts: Vec<ApartmentView> =
            post(&api, &format!("{t}/units/{}/apartments", unit.id), tok, &CreateApartmentsRequest { labels: vec!["Room 1".into()], site_model_ids: vec![] })
                .await;
        let now = chrono::Utc::now();
        let gateway = register(&pool, "VGW-S0001", DeviceKind::Gateway, "gateway", now).await.unwrap();
        let room_node = register(&pool, "VRN-S0001", DeviceKind::RoomNode, "room node", now).await.unwrap();
        let robot = register(&pool, "VRB-S0001", DeviceKind::Robot, "robot", now).await.unwrap();
        let cloud = Cloud { _pg: pg, api, base, admin, site, gateway, room_node, robot, command_key };
        for (d, apt) in [(&cloud.gateway, None), (&cloud.room_node, Some(apts[0].id.as_str())), (&cloud.robot, Some(apts[0].id.as_str()))] {
            let req = ClaimDeviceRequest { serial: d.serial.clone(), claim_code: d.claim_code.clone(), site_id: cloud.site.id.clone(), apartment_id: apt.map(str::to_string) };
            let _: DeviceView = post(&cloud.api, "/api/v1/t/oak/devices/claim", Some(&cloud.admin), &req).await;
        }
        cloud
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> T {
        let auth = bearer(&self.admin);
        self.api.json(Method::GET, path, &[("authorization", auth.as_str())], NO_BODY).await.unwrap()
    }
}

fn event(kind: EventKind, severity: Severity) -> UplinkBody {
    UplinkBody::Event { kind, severity, message: format!("{kind:?}"), state: None }
}

fn robot_map(robot: &str) -> String {
    serde_json::to_string(&SiteMap {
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
    })
    .unwrap()
}

/// A raw site-link session, as a device would open one.
fn raw(addr: &str, key: &Keypair, gateway_public: &[u8]) -> std::io::Result<SecureStream<TcpStream>> {
    SecureStream::initiate(TcpStream::connect(addr)?, &key.private, gateway_public)
}

#[test]
fn two_devices_reach_the_cloud_only_through_their_gateway() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let cloud = rt.block_on(Cloud::start());
    let (rn, rb) = (cloud.room_node.serial.clone(), cloud.robot.serial.clone());
    let t0 = chrono::Utc::now().timestamp_millis();

    // The gateway: the cloud uplink plus the site link's listener.
    let gw_key = generate_keypair().unwrap();
    let (rn_key, rb_key) = (generate_keypair().unwrap(), generate_keypair().unwrap());
    let gw_dir = tmp("gateway");
    let outbox = Arc::new(Mutex::new(Outbox::open(&gw_dir.join("outbox"), Limits::default()).unwrap()));
    let policy = Policy { heartbeat_ms: None, ..Policy::default() };
    let identity = Identity { serial: cloud.gateway.serial.clone(), factory_secret: cloud.gateway.factory_secret.clone() };
    let mut up = Uplinker::new(CloudClient::new(&cloud.base).unwrap(), identity, policy, &gw_dir).unwrap();
    let inbox = Arc::new(SiteInbox::new(Arc::clone(&outbox), Arc::new(Condvar::new()), up.map_slot(), up.command_box()));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let site_addr = listener.local_addr().unwrap().to_string();
    let allow = vec![(rn.clone(), rn_key.public.clone()), (rb.clone(), rb_key.public.clone())];
    {
        let (private, inbox) = (gw_key.private.clone(), Arc::clone(&inbox));
        std::thread::spawn(move || vigil_uplink::site::serve(listener, private, allow, inbox));
    }
    let gateway = Gateway { addr: site_addr.clone(), public: gw_key.public.clone() };
    let mut gw_step = |now: i64| up.step(&mut outbox.lock().unwrap(), now).unwrap();
    assert!(matches!(gw_step(t0), UpStep::Claimed { .. }));

    // The devices, each with its own outbox.
    let rn_dir = tmp("room-node");
    let open_rn = || Forwarder::open(DeviceIdentity { serial: rn.clone(), private: rn_key.private.clone() }, gateway.clone(), &rn_dir, Limits::default()).unwrap();
    let mut room = open_rn();
    room.heartbeat_ms = None;
    // This test counts messages; staff commands have their own test below.
    room.command_poll_ms = None;
    let mut robot =
        Forwarder::open(DeviceIdentity { serial: rb.clone(), private: rb_key.private.clone() }, gateway.clone(), &tmp("robot"), Limits::default()).unwrap();

    // An E-Call on the room node: device → gateway → cloud, the site's alarm.
    // The room node's care rules open an episode for the press and report
    // its record (the cloud's alarm), right after the event.
    room.enqueue(MonoS::new(1.0), t0, event(EventKind::ECall, Severity::Alarm)).unwrap();
    let press = serde_json::json!({
        "id": 1, "boot": 1, "bootNonce": "0123456789abcdef", "apartmentId": "apt-1", "residentId": "r-1", "source": rn,
        "openedT": 1.0, "raised": [{"t": 1.0, "kind": "ECall", "severity": "Alarm"}],
        "headlines": [{"t": 1.0, "kind": "ECall", "severity": "Alarm"}],
        "acknowledgedT": null, "acknowledgedBy": null, "arrivedT": null, "arrivedBy": null, "escalatedT": null,
        "resolvedT": null, "resolvedBy": null, "resolution": null, "responses": [], "refused": [], "postFall": null,
        "appliedCommands": []
    });
    room.enqueue(MonoS::new(1.0), t0, UplinkBody::Episode { episode: serde_json::from_value(press).unwrap() }).unwrap();
    assert_eq!(room.step(t0).unwrap(), Step::Sent { seq: 1 });
    assert_eq!(room.step(t0).unwrap(), Step::Sent { seq: 2 });
    assert_eq!(gw_step(t0 + 10), UpStep::Sent { messages: 2, duplicates: 0, refused: vec![] });
    let alarms: Vec<AlarmView> = rt.block_on(cloud.get(&format!("/api/v1/t/oak/sites/{}/alarms", cloud.site.id)));
    assert_eq!(alarms.len(), 1);
    assert_eq!(alarms[0].trigger_kind, EventKind::ECall);

    // The robot: its heartbeat and its map, through the gateway.
    assert_eq!(robot.step(t0 + 20).unwrap(), Step::Sent { seq: 1 }, "the robot's heartbeat");
    robot.map_slot().put(&rb, &robot_map(&rb), t0 + 30).unwrap();
    assert_eq!(robot.step(t0 + 30).unwrap(), Step::MapSent);
    assert_eq!(gw_step(t0 + 40), UpStep::MapSent { source: rb.clone(), version: 1 });
    assert_eq!(gw_step(t0 + 6_000), UpStep::Sent { messages: 1, duplicates: 0, refused: vec![] }, "the heartbeat after the flush interval");
    let devices: Vec<DeviceView> = rt.block_on(cloud.get("/api/v1/t/oak/devices"));
    let me = devices.iter().find(|d| d.serial == rb).unwrap();
    assert!(me.online, "the robot shows connected through its gateway: {me:?}");

    // No device speaks for another, and an unknown key gets no session.
    let mut forged = raw(&site_addr, &rb_key, &gw_key.public).unwrap();
    let as_room = Uplink { seq: 99, source: rn.clone(), device_t: MonoS::new(0.0), at_unix_ms: t0, body: event(EventKind::Fall, Severity::Alarm) };
    forged.write_json(&SiteReq::Uplink(as_room)).unwrap();
    assert!(matches!(forged.read_json::<SiteRep>().unwrap(), SiteRep::Refused(r) if r.contains("only as itself")));
    let stranger = generate_keypair().unwrap();
    let refused = raw(&site_addr, &stranger, &gw_key.public).and_then(|mut s| {
        s.write_json(&SiteReq::Map { document: "{}".into() })?;
        s.read_json::<SiteRep>()
    });
    assert!(refused.is_err(), "a key off the allow-list got an answer: {refused:?}");

    // A reply lost on the way back: the device resends, the gateway knows it.
    room.enqueue(MonoS::new(2.0), t0 + 7_000, event(EventKind::PendantNotHeard, Severity::Alert)).unwrap();
    let pending = room.outbox().lock().unwrap().batch(1, u64::MAX);
    let mut first_try = raw(&site_addr, &rn_key, &gw_key.public).unwrap();
    first_try.write_json(&SiteReq::Uplink(pending[0].clone())).unwrap();
    assert_eq!(first_try.read_json::<SiteRep>().unwrap(), SiteRep::Stored { seq: 3 });
    assert_eq!(room.step(t0 + 7_000).unwrap(), Step::Duplicate { seq: 3 });

    // The room node restarts with a message not yet sent: it is kept and goes.
    room.enqueue(MonoS::new(3.0), t0 + 8_000, event(EventKind::PendantLowBattery, Severity::Alert)).unwrap();
    drop(room);
    let mut room = open_rn();
    room.heartbeat_ms = None;
    // This test counts messages; staff commands have their own test below.
    room.command_poll_ms = None;
    assert_eq!(room.step(t0 + 8_100).unwrap(), Step::Sent { seq: 4 });
    assert_eq!(room.step(t0 + 8_200).unwrap(), Step::Idle);
    assert_eq!(gw_step(t0 + 8_300), UpStep::Sent { messages: 2, duplicates: 0, refused: vec![] });

    // Every event of the room node stored once, in its own order.
    let events: Vec<EventView> = rt.block_on(cloud.get(&format!("/api/v1/t/oak/sites/{}/events", cloud.site.id)));
    let mut mine: Vec<(f64, EventKind)> = events.iter().filter(|e| e.source == rn).map(|e| (e.device_t.map_or(f64::NAN, MonoS::secs), e.kind)).collect();
    mine.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(mine.iter().map(|(_, k)| *k).collect::<Vec<_>>(), [EventKind::ECall, EventKind::PendantNotHeard, EventKind::PendantLowBattery]);
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !done() {
        assert!(t0.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A carer's acknowledgement of an E-Call, from the staff API to the room node's
/// care rules and the answer back: the cloud signs the command, the gateway's
/// next answer from the cloud carries it, the room node's site link fetches it,
/// and the room node's command path (vigil_room::command_path, as room-node runs
/// it) checks it and hands it to the care rules (a care node over vigil-ipc),
/// whose record and answer go back up the same way. The alarm in the cloud is the
/// care rules' own record, not one written for the test.
#[test]
fn a_carers_acknowledgement_reaches_the_room_nodes_care_rules_and_the_answer_comes_back() {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let cloud = rt.block_on(Cloud::start());
    let rn = cloud.room_node.serial.clone();
    let t0 = chrono::Utc::now().timestamp_millis();

    // The gateway.
    let gw_key = generate_keypair().unwrap();
    let rn_key = generate_keypair().unwrap();
    let gw_dir = tmp("cmd-gateway");
    let outbox = Arc::new(Mutex::new(Outbox::open(&gw_dir.join("outbox"), Limits::default()).unwrap()));
    let policy = Policy { heartbeat_ms: None, ..Policy::default() };
    let identity = Identity { serial: cloud.gateway.serial.clone(), factory_secret: cloud.gateway.factory_secret.clone() };
    let mut up = Uplinker::new(CloudClient::new(&cloud.base).unwrap(), identity, policy, &gw_dir).unwrap();
    let inbox = Arc::new(SiteInbox::new(Arc::clone(&outbox), Arc::new(Condvar::new()), up.map_slot(), up.command_box()));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let gateway = Gateway { addr: listener.local_addr().unwrap().to_string(), public: gw_key.public.clone() };
    {
        let (private, inbox, allow) = (gw_key.private.clone(), Arc::clone(&inbox), vec![(rn.clone(), rn_key.public.clone())]);
        std::thread::spawn(move || vigil_uplink::site::serve(listener, private, allow, inbox));
    }
    let mut gw_step = |now: i64| up.step(&mut outbox.lock().unwrap(), now).unwrap();
    assert!(matches!(gw_step(t0), UpStep::Claimed { .. }));

    // The room node's processes: its care node and its site link (threads here, in a
    // namespace under the system temp dir: a socket path is shorter than 108 bytes).
    let ns = std::env::temp_dir().join(format!("vigil-downlink-{}", std::process::id()));
    std::fs::create_dir_all(&ns).unwrap();
    let care_ns = ns.clone();
    std::thread::spawn(move || serve::serve(names::CARE, Some(&care_ns), &mut CareNode::default()));
    let mut fwd = Forwarder::open(DeviceIdentity { serial: rn.clone(), private: rn_key.private.clone() }, gateway, &tmp("cmd-room-node"), Limits::default()).unwrap();
    fwd.heartbeat_ms = None;
    let link_ns = ns.clone();
    std::thread::spawn(move || vigil_sitelink::service::run(fwd, Some(&link_ns)));
    wait_until("the care node and the site link serve", || {
        vigil_ipc::Client::open_in(&ns, names::CARE).is_ok() && vigil_ipc::Client::open_in(&ns, vigil_sitelink::SERVICE).is_ok()
    });

    // A press: the care rules open the episode, and their reply goes up as room-node and the
    // E-Call bridge send it (the alarm, then the episode's record).
    let mut care = IpcBus::new(Some(&ns));
    // Provisioned with the resident's commissioned care plan (the fields left out are off or the product's defaults).
    let thresholds: AlarmThresholdsValue =
        serde_json::from_str(r#"{"nightStart":"21:00","nightEnd":"07:00","longBathroomMin":20,"carePlanRef":"site test"}"#).unwrap();
    let dispatch = DispatchPolicyValue { call_staff_for: Vec::new(), assignment: Assignment::NearestFree, escalate_after_s: 120.0 };
    let plan = vigil_nodes::msg::CarePlanMsg::commissioned(&thresholds, &dispatch, false, Vec::new()).unwrap();
    assert!(care.care(CareReq::Provision(plan)).unwrap().rep.alerts.is_empty(), "provisioned at start: no notice");
    let t_press = vigil_room::care_clock();
    let rep = care.care(CareReq::Device(DeviceEvent::ECallPressed { t: t_press, pendant: 7, rssi_dbm: -70.0 })).unwrap().rep;
    let key = rep.open_episode.expect("the press opened an episode");
    vigil_room::SiteLinkUplink::open(Some(&ns)).unwrap().care(t_press, &rep).unwrap();
    wait_until("the press reached the gateway", || outbox.lock().unwrap().pending_len() == 2);
    assert_eq!(gw_step(t0 + 10), UpStep::Sent { messages: 2, duplicates: 0, refused: vec![] });
    let alarms: Vec<AlarmView> = rt.block_on(cloud.get(&format!("/api/v1/t/oak/sites/{}/alarms", cloud.site.id)));
    let [alarm] = &alarms[..] else { panic!("{alarms:?}") };
    assert_eq!((alarm.trigger_kind, alarm.episode, alarm.source.as_str()), (EventKind::ECall, key, rn.as_str()));
    assert!(alarm.acknowledged_at.is_none());

    // A carer acknowledges it in the staff app: the cloud signs a command for the room node.
    let queued: CommandQueued =
        rt.block_on(post(&cloud.api, &format!("/api/v1/t/oak/alarms/{}/ack", alarm.id), Some(&cloud.admin), &StaffActionRequest { command_id: None }));
    assert_eq!(queued.seq, 1, "the node's first command");

    // The room node's command path, accepting this cloud's key.
    let stop = Arc::new(AtomicBool::new(false));
    let path = {
        let (ns, stop) = (ns.clone(), Arc::clone(&stop));
        let state = tmp("cmd-room-node").join("commands.json");
        let keys = vec![cloud.command_key];
        std::thread::spawn(move || vigil_room::command_path(Some(ns), state, keys, stop))
    };

    // The gateway has nothing to send: its poll's answer carries the command.
    assert_eq!(gw_step(t0 + 10 + vigil_uplink::sender::COMMAND_POLL_MS), UpStep::Polled { commands: 1 });
    // The site link fetches it, the gate passes it, the care rules apply it, and the
    // record and the answer reach the gateway.
    wait_until("the answer reached the gateway", || outbox.lock().unwrap().pending_len() == 2);
    assert_eq!(gw_step(t0 + 20 + vigil_uplink::sender::COMMAND_POLL_MS), UpStep::Sent { messages: 2, duplicates: 0, refused: vec![] });

    // In the cloud: acknowledged by that carer, the command answered as applied.
    let alarms: Vec<AlarmView> = rt.block_on(cloud.get(&format!("/api/v1/t/oak/sites/{}/alarms", cloud.site.id)));
    let a = &alarms[0];
    assert!(a.acknowledged_at.is_some() && a.acknowledged_by.is_some(), "{a:?}");
    let [c] = &a.commands[..] else { panic!("{:?}", a.commands) };
    assert_eq!((c.id.as_str(), c.seq, c.outcome.as_ref()), (queued.command_id.as_str(), 1, Some(&CommandOutcome::Applied)));

    stop.store(true, Ordering::Relaxed);
    let served = path.join().unwrap().unwrap();
    assert_eq!((served.applied, served.answered), (1, 0), "applied once, never twice");
}

/// A gateway that does not answer command polls (one not yet updated: it reads a
/// request it does not know and drops the session) never holds a device's alarm back.
#[test]
fn a_gateway_that_does_not_answer_polls_never_holds_an_alarm_back() {
    let (gw_key, rn_key) = (generate_keypair().unwrap(), generate_keypair().unwrap());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let gateway = Gateway { addr: listener.local_addr().unwrap().to_string(), public: gw_key.public.clone() };
    let allowed = vec![rn_key.public.clone()];
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let Ok(mut s) = SecureStream::respond(stream, &gw_key.private, &allowed) else { continue };
            // An old gateway: messages and maps it knows, `Commands` it cannot parse.
            while let Ok(req) = s.read_json::<serde_json::Value>() {
                let Some(m) = req.get("Uplink") else { break };
                let seq = m["seq"].as_u64().unwrap();
                if s.write_json(&SiteRep::Stored { seq }).is_err() {
                    break;
                }
            }
        }
    });
    let mut room =
        Forwarder::open(DeviceIdentity { serial: "VRN-OLD-GW".into(), private: rn_key.private.clone() }, gateway, &tmp("old-gateway"), Limits::default()).unwrap();
    room.heartbeat_ms = None;
    let t0 = 1_000_000;
    let Step::Failed { error, retry_in_ms } = room.step(t0).unwrap() else { panic!("the poll did not fail") };
    assert!(error.starts_with("command poll") && retry_in_ms == 1_000, "{error} {retry_in_ms}");
    // An alarm right after: it goes at once, the failed poll's back-off is the poll's alone.
    room.enqueue(MonoS::new(1.0), t0 + 10, event(EventKind::ECall, Severity::Alarm)).unwrap();
    assert_eq!(room.step(t0 + 10).unwrap(), Step::Sent { seq: 1 });
    // The next poll waits out its back-off, and the one after that doubles it.
    assert_eq!(room.step(t0 + 500).unwrap(), Step::Idle);
    let Step::Failed { retry_in_ms, .. } = room.step(t0 + 1_000).unwrap() else { panic!("the poll was not retried") };
    assert_eq!(retry_in_ms, 2_000);
}
