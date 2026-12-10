//! The room node's radar path into its site link's outbox, on Linux.
//!
//! What this proves: radar frames pushed into the feed service (vigil-ipc)
//! go through the runtime's radar loop and the room node's uplink
//! (SiteLinkUplink) to the vigil-sitelink process's service (vigil-ipc,
//! vigil_sitelink::service::run), which writes them to the device's outbox on disk.
//! Every breathing estimate the same frames give in-process is in that outbox,
//! in order, carrying the frame's time, as the UplinkBody the cloud ingests;
//! and every message, as the site link and the gateway send it, keeps to the
//! egress census (tests/egress.rs).
//! What it does not prove:
//!  - the ceiling node as its own process (it runs in-process here; vigil-nodes
//!    tests/runtime.rs runs it as a process, with an uplink that only records);
//!  - the outbox on to the gateway and the cloud (vigil-sitelink tests/site.rs;
//!    here no gateway listens, so everything stays in the outbox);
//!  - camera frames through perception and the care rules to the uplink;
//!  - QNX.

#[path = "egress/census.rs"]
mod census;
#[path = "../../vigil-nodes/tests/common/fed.rs"]
mod fed;

use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;
use vigil_contract::{MonoS, UplinkBody};
use vigil_nodes::bus::{LocalBus, ProductBus};
use vigil_nodes::msg::{CeilingRep, CeilingReq};
use vigil_nodes::runtime;
use vigil_nodes::sources::{serve_feed, FeedClient, RadarSample, SensorFrame};
use vigil_room::SiteLinkUplink;
use vigil_sim::scenario::BedsideBreathing;
use vigil_sitelink::{DeviceIdentity, Forwarder, Gateway};
use vigil_uplink::Limits;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vigil-room-test-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Retry while the server has not bound its name yet.
fn wait_connect<B>(mut connect: impl FnMut() -> std::io::Result<B>) -> B {
    use std::io::ErrorKind::{ConnectionRefused, NotFound};
    for _ in 0..500 {
        match connect() {
            Ok(b) => return b,
            Err(e) if matches!(e.kind(), ConnectionRefused | NotFound) => thread::sleep(Duration::from_millis(10)),
            Err(e) => panic!("connect: {e}"),
        }
    }
    panic!("server did not start")
}

#[test]
fn radar_frames_through_the_feed_reach_the_site_links_outbox_as_in_process() {
    let (mut radar, scene) = BedsideBreathing::default().build();
    let cfg = radar.cfg.clone();
    let rate = cfg.frame_rate_hz;
    let frames: Vec<_> = (0..(60.0 * rate) as usize).map(|k| radar.frame(k as f64 / rate, &scene)).collect();
    let configured = {
        let cfg = cfg.clone();
        move || {
            let mut bus = LocalBus::default();
            bus.ceiling(CeilingReq::Configure(cfg.clone())).unwrap();
            bus
        }
    };

    // In-process: the frames straight into a ceiling node, as the cloud would get them.
    let mut local = configured();
    let want: Vec<(MonoS, UplinkBody)> = frames
        .iter()
        .enumerate()
        .filter_map(|(k, f)| match local.ceiling(CeilingReq::Radar(f.clone())).unwrap().rep {
            CeilingRep::Radar(out) => out.estimate.map(|e| {
                let t = MonoS::new(k as f64 / rate);
                (t, UplinkBody::Breathing { rate_bpm: e.rate_bpm, quality: e.quality, distance_m: e.distance_m })
            }),
            _ => None,
        })
        .collect();
    assert!(!want.is_empty(), "the frames give breathing estimates");

    // The vigil-sitelink process's service, its gateway an address nothing listens on.
    let ns = tmp("ns");
    let unused = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let gateway = Gateway { addr: unused.to_string(), public: vigil_link::secure::generate_keypair().unwrap().public };
    let me = DeviceIdentity { serial: "RN-TEST-0001".into(), private: vigil_link::secure::generate_keypair().unwrap().private };
    let mut fwd = Forwarder::open(me, gateway, &tmp("outbox"), Limits::default()).unwrap();
    fwd.heartbeat_ms = None;
    let outbox = fwd.outbox();
    let service_ns = ns.clone();
    thread::spawn(move || vigil_sitelink::service::run(fwd, Some(&service_ns)));

    // The runtime: the feed service, a producer thread, the room node's uplink.
    let (camera, radar_feed) = serve_feed(Some(&ns));
    let producer_ns = ns.clone();
    let producer = move || {
        let mut feed = wait_connect(|| FeedClient::open(Some(&producer_ns)));
        for (k, frame) in frames.into_iter().enumerate() {
            feed.push(SensorFrame::Radar(RadarSample { t: MonoS::new(k as f64 / rate), frame })).unwrap();
        }
        feed.push(SensorFrame::End).unwrap();
    };
    let uplink = wait_connect(|| SiteLinkUplink::open(Some(&ns)));
    let stats = fed::run(producer, move || runtime::run(camera, Some(radar_feed), move || Box::new(configured()), Box::new(uplink))).unwrap();

    let uplinks = outbox.lock().unwrap().batch(usize::MAX, u64::MAX);
    let held: Vec<(MonoS, UplinkBody)> = uplinks.iter().map(|u| (u.device_t, u.body.clone())).collect();
    assert_eq!(held, want, "the outbox differs from the in-process breathing estimates");
    assert_eq!(stats.camera_frames, 0);
    assert_eq!(stats.breathing_estimates, want.len() as u64);

    // What leaves: every held message as the site link sends it and as the gateway
    // batches it for the cloud, kept to the egress census (tests/egress.rs).
    let mut sent = census::Record::default();
    for batch in uplinks.chunks(census::bound("BATCH").unwrap()) {
        sent.add(&vigil_contract::UplinkBatch { messages: batch.to_vec() });
    }
    uplinks.into_iter().for_each(|u| sent.add(&vigil_link::site::SiteReq::Uplink(u)));
    census::check_stream("the room node's outbox", &sent);
}
