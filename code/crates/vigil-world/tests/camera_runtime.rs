//! Camera frames through the room-node runtime across vigil-ipc, as on a room
//! node. A producer in camd's place pushes IR frames into the feed service; the
//! runtime's camera loop sends each to the ceiling-node process for perception
//! (CeilingReq::Camera, then CeilingRep::Camera with the walker and the robot it
//! perceived), hands what it perceived to the care-node process, and the care
//! replies reach the uplink. Everything is compared with the same frames
//! through the same runtime in-process (LocalBus).
//!
//! The frames: the first 4 s of apartment 1's committed home night
//! (fixtures::APARTMENT_NIGHT), rendered by its ceiling camera (its layout,
//! robot and sensors; the night's noise seed where the recording states it, a
//! fixed one for this fixture, which predates that). The robot is docked in view
//! and the walking aid parked. The room is provisioned with the installation's
//! walker place bounds, as the World provisions it. In these frames the walker
//! states a bound (its fit's) and the robot none: the robot's unstated bound is
//! the None that broke the bus. A walker without a bound is not met in real
//! frames here; bus_round_trip (vigil-nodes) and perception_postcard
//! (vigil-contract) cover it on the wire.
//!
//! What this does not prove: camd on QNX Video Capture, or the node processes
//! on QNX (the HIL closed loop does that).

#[path = "../../vigil-nodes/tests/common/fed.rs"]
mod fed;

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use vigil_contract::{fixtures, MonoS, PerceptionFrame};
use vigil_nodes::bus::{IpcBus, LocalBus, ProductBus, Timed};
use vigil_nodes::care::CareNode;
use vigil_nodes::ceiling::CeilingNode;
use vigil_nodes::msg::{CarePlanMsg, CareRep, CareReq, CeilingRep, CeilingReq, CommissionedMsg, PerceptionSetup, RobotRep, RobotReq};
use vigil_world::site_frame::{Placement, SiteFrame};
use vigil_nodes::runtime::{self, Uplink};
use vigil_nodes::sources::{serve_feed, CameraFrame, CameraSource, FeedClient, FeedRadar, SensorFrame};
use vigil_nodes::{names, serve};
use vigil_perception::RoomContext;
use vigil_world::camera_node::{CeilingCamera, Variation};

/// The care replies the runtime handed to its uplink, in order.
#[derive(Clone, Default)]
struct Recorded(Arc<Mutex<Vec<(MonoS, String)>>>);

impl Uplink for Recorded {
    fn care(&mut self, t: MonoS, rep: &CareRep) -> io::Result<()> {
        self.0.lock().unwrap().push((t, format!("{rep:?}")));
        Ok(())
    }
    fn breathing(&mut self, t: MonoS, out: &vigil_nodes::radar_dsp::RadarDspOut) -> io::Result<()> {
        self.0.lock().unwrap().push((t, format!("breathing {:?}", out.estimate)));
        Ok(())
    }
    fn answer(&mut self, t: MonoS, a: &vigil_nodes::command::Answer) -> io::Result<()> {
        self.0.lock().unwrap().push((t, format!("answer {a:?}")));
        Ok(())
    }
}

/// A product bus that keeps the perception frames its ceiling node answered with.
struct Seen {
    bus: Box<dyn ProductBus + Send>,
    frames: Arc<Mutex<Vec<PerceptionFrame>>>,
}

impl ProductBus for Seen {
    fn ceiling(&mut self, req: CeilingReq) -> io::Result<Timed<CeilingRep>> {
        let rep = self.bus.ceiling(req)?;
        if let CeilingRep::Camera(Ok(out)) = &rep.rep {
            // The frame alone: its inference time (out.latency_ms) is a measurement, not an output.
            self.frames.lock().unwrap().push(out.frame.clone());
        }
        Ok(rep)
    }
    fn care(&mut self, req: CareReq) -> io::Result<Timed<CareRep>> {
        self.bus.care(req)
    }
    fn robot(&mut self, req: RobotReq) -> io::Result<Timed<RobotRep>> {
        self.bus.robot(req)
    }
    fn in_process(&self) -> bool {
        self.bus.in_process()
    }
}

/// The frames in memory, as a camera source.
struct Frames(std::vec::IntoIter<CameraFrame>);

impl CameraSource for Frames {
    fn next_frame(&mut self) -> io::Result<Option<CameraFrame>> {
        Ok(self.0.next())
    }
}

/// The first `seconds` of apartment 1's night through its ceiling camera, and the room
/// node's perception setup, provisioned with the installation's place bounds.
fn night(seconds: f32) -> (Vec<CameraFrame>, PerceptionSetup) {
    let path = fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::APARTMENT_NIGHT);
    let rec = fixtures::read_recording(&path).unwrap_or_else(|e| panic!("{e}"));
    // The camera's sensor-noise seed: the night's (the apartment World's seed + 3, as World::with_bus
    // and vigil_reperceive take it) where the recording states it; the fixture predates that, so a
    // fixed one. Both paths get the same frames either way.
    let seed = rec.meta.apartment.as_ref().and_then(|a| a.world_seed).map_or(20_011, |s| s + 3);
    let camera = CeilingCamera::new(&rec.layout, &rec.robot, &rec.sensors, seed, Variation::default()).unwrap();
    // A camera frame every 0.2 s (vigil-wing WingConfig camera_dt), from the 10 Hz recording.
    let frames: Vec<CameraFrame> = rec
        .frames
        .iter()
        .take_while(|f| f.t < seconds)
        .step_by(2)
        .enumerate()
        .map(|(k, f)| CameraFrame { t: MonoS::from_f32(f.t), clock_s: 7200.0 + f.t, pixels: camera.capture(f, k as u32).pixels })
        .collect();
    let p = vigil_world::apartment::build().places;
    let mut room = RoomContext::from_layout(&rec.layout, p.standing_at_bed, p.mattress_m);
    let bounds = vigil_world::place_bounds::PlaceBounds::load(&vigil_world::place_bounds::PlaceBounds::path()).unwrap_or_else(|e| panic!("{e}"));
    (room.aid_place_bounds, room.aid_elsewhere_bound_m) = bounds.for_room("apt-1");
    room.aid_place_gate = bounds.room_gate();
    // Through apartment 1's site frame, as its World sends it (the site's
    // origin, unturned: given explicitly, R1).
    let site = SiteFrame::new(Placement::identity()).unwrap();
    let setup = PerceptionSetup {
        model_path: vigil_world::world::default_perception_model().display().to_string(),
        calibration: site.to_site_calibration(camera.calibration().into()),
        room: site.to_site_room(room.into()),
        exits: vigil_perception::room_exits(&rec.layout, p.standing_at_bed).into_iter().map(|q| site.to_site(q)).collect(),
        // The room's own frame in that site frame, as its World sends it (N-55).
        room_frame: site.room_frame(),
    };
    (frames, setup)
}

/// Start perception and the care rules on a bus, as the room node is
/// provisioned: the care rules with apartment 1's resident's commissioned
/// care plan (the demo home's file, through the product's mapping).
fn configure(bus: &mut dyn ProductBus, setup: &PerceptionSetup) {
    match bus.ceiling(CeilingReq::PerceptionConfigure(setup.clone())).unwrap().rep {
        CeilingRep::PerceptionConfigured(Ok(_)) => {}
        other => panic!("perception configure: {other:?}"),
    }
    let home = vigil_world::demo_home::home();
    let thresholds = home.thresholds("resident-1").unwrap();
    // The exit zones of apartment 1's confirmed map, as its World provisions them.
    let reply = vigil_world::world::commissioning_reply(&vigil_world::WorldConfig::default(), "apt-1");
    let plan = CarePlanMsg::from_commissioned(thresholds, &home.dispatch_policy, true, &CommissionedMsg::from_reply(&reply)).unwrap();
    let rep = bus.care(CareReq::Provision(plan)).unwrap().rep;
    // Applied: at most the notice that it now runs the commissioned plan (a node asked before, as the IPC probe does, was told it ran on the defaults).
    assert!(rep.alerts.iter().all(|a| a.kind == vigil_core::care::EventKind::CareProvisioned), "{rep:?}");
}

fn ns_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("vigil-world-camera-runtime-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Retry while the server has not bound its name yet.
fn wait_connect<B>(mut connect: impl FnMut() -> io::Result<B>) -> B {
    for _ in 0..500 {
        match connect() {
            Ok(b) => return b,
            Err(e) if matches!(e.kind(), io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound) => thread::sleep(Duration::from_millis(10)),
            Err(e) => panic!("connect: {e}"),
        }
    }
    panic!("server did not start")
}

/// The runtime in-process: the frames straight into its camera loop, nodes in this process.
fn in_process(frames: &[CameraFrame], setup: &PerceptionSetup) -> (Vec<(MonoS, String)>, Vec<PerceptionFrame>) {
    let (recorded, seen) = (Recorded::default(), Arc::new(Mutex::new(Vec::new())));
    let (setup, seen_bus) = (setup.clone(), seen.clone());
    let bus = move || -> Box<dyn ProductBus + Send> {
        let mut local = LocalBus::default();
        configure(&mut local, &setup);
        Box::new(Seen { bus: Box::new(local), frames: seen_bus.clone() })
    };
    runtime::run(Frames(frames.to_vec().into_iter()), None::<FeedRadar>, bus, Box::new(recorded.clone())).unwrap();
    let out = (recorded.0.lock().unwrap().clone(), seen.lock().unwrap().clone());
    out
}

/// The runtime as on a room node: the ceiling and care nodes as servers on vigil-ipc,
/// the feed service, a producer pushing the frames as camd does.
fn across_ipc(frames: &[CameraFrame], setup: &PerceptionSetup, name: &str) -> (Vec<(MonoS, String)>, Vec<PerceptionFrame>) {
    let dir = ns_dir(name);
    let (a, b) = (dir.clone(), dir.clone());
    thread::spawn(move || serve::serve(names::CEILING, Some(&a), &mut CeilingNode::default()));
    thread::spawn(move || serve::serve(names::CARE, Some(&b), &mut CareNode::default()));
    let mut admin = wait_connect(|| {
        let mut bus = IpcBus::new(Some(&dir));
        bus.care(CareReq::Episodes).map(|_| bus)
    });
    configure(&mut admin, setup);
    let (camera, _radar) = serve_feed(Some(&dir));
    let (producer_dir, pushed) = (dir.clone(), frames.to_vec());
    let producer = move || {
        let mut feed = wait_connect(|| FeedClient::open(Some(&producer_dir)));
        for f in pushed {
            feed.push(SensorFrame::Camera(f)).unwrap();
        }
        feed.push(SensorFrame::End).unwrap();
    };
    let (recorded, seen) = (Recorded::default(), Arc::new(Mutex::new(Vec::new())));
    let (bus_dir, seen_bus) = (dir.clone(), seen.clone());
    let bus = move || -> Box<dyn ProductBus + Send> { Box::new(Seen { bus: Box::new(IpcBus::new(Some(&bus_dir))), frames: seen_bus.clone() }) };
    let up = Box::new(recorded.clone());
    let stats = fed::run(producer, move || runtime::run(camera, None::<FeedRadar>, bus, up)).unwrap();
    assert_eq!(stats.camera_frames, frames.len() as u64);
    let out = (recorded.0.lock().unwrap().clone(), seen.lock().unwrap().clone());
    out
}

fn bounds(frames: &[PerceptionFrame]) -> (usize, usize, usize) {
    let walker_bound = frames.iter().filter(|f| f.walker.as_ref().is_some_and(|w| w.position_error_m.is_some())).count();
    let walker_no_bound = frames.iter().filter(|f| f.walker.as_ref().is_some_and(|w| w.position_error_m.is_none())).count();
    let robot = frames.iter().filter(|f| f.robot.is_some()).count();
    (walker_bound, walker_no_bound, robot)
}

#[test]
fn camera_frames_through_the_runtime_across_ipc_give_what_they_give_in_process() {
    let (frames, setup) = night(4.0);
    assert_eq!(frames.len(), 20);
    let (want_up, want_seen) = in_process(&frames, &setup);
    let (got_up, got_seen) = across_ipc(&frames, &setup, "night");
    assert_eq!(got_seen.len(), frames.len(), "every frame perceived across the bus");
    assert_eq!(got_seen, want_seen, "perception across the bus differs from in-process");
    assert_eq!(got_up, want_up, "the runtime's care replies differ from in-process");
    assert_eq!(got_up.len(), frames.len(), "one care reply per frame reaches the uplink");
    // The frames hold what broke the bus: a perceived robot, which never states a
    // bound (None on the wire), beside a walker that states one.
    let (walker_bound, _, robot) = bounds(&want_seen);
    assert!(robot > 0, "no perceived robot in {} frames", frames.len());
    assert!(walker_bound > 0, "no walker with a stated bound in {} frames", frames.len());
}
