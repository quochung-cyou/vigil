//! Shared by the bus tests: node servers on vigil-ipc, the gateway, and a
//! script of real product calls whose replies are compared between buses.
#![allow(dead_code)] // each test file uses its own subset

pub mod fed;
pub mod room;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;
use vigil_core::radar::{RadarConfig, RadarFrame};
use vigil_core::state::PersonState;
use vigil_nodes::bus::ProductBus;
use vigil_nodes::care::CareNode;
use vigil_nodes::ceiling::CeilingNode;
use vigil_core::care::EventKind;
use vigil_nodes::msg::{
    AlarmThresholdsValue, Assignment, CarePlanMsg, CareRep, CareReq, CeilingReq, DispatchPolicyValue, MonoS, ObservationMsg,
};
use vigil_nodes::robot::RobotNode;
use vigil_nodes::{names, serve};
use vigil_sim::scenario::BedsideBreathing;

pub fn ns_dir() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!("vigil-nodes-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub fn spawn_nodes(dir: &Path) {
    let (a, b, c) = (dir.to_path_buf(), dir.to_path_buf(), dir.to_path_buf());
    thread::spawn(move || serve::serve(names::CEILING, Some(&a), &mut CeilingNode::default()));
    thread::spawn(move || serve::serve(names::CARE, Some(&b), &mut CareNode::default()));
    thread::spawn(move || serve::serve(names::ROBOT, Some(&c), &mut RobotNode::default()));
    for name in [names::CEILING, names::CARE, names::ROBOT] {
        for _ in 0..200 {
            if vigil_ipc::Client::open_in(dir, name).is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// `seconds` of radar frames of a person breathing in bed (vigil-sim's scenario).
pub fn frames_for(seconds: f64) -> (RadarConfig, Vec<RadarFrame>) {
    let (mut radar, scene) = BedsideBreathing::default().build();
    let cfg = radar.cfg.clone();
    let n = (seconds * cfg.frame_rate_hz) as usize;
    let frames = (0..n).map(|k| radar.frame(k as f64 / cfg.frame_rate_hz, &scene)).collect();
    (cfg, frames)
}

/// 60 s of radar frames.
pub fn frames() -> (RadarConfig, Vec<RadarFrame>) {
    frames_for(60.0)
}

/// Requests `script` sends: Configure, the radar frames, the care node's
/// Provision, the care observations.
pub fn script_requests() -> usize {
    1 + frames().1.len() + 1 + CARE_STEPS
}

pub fn script(bus: &mut dyn ProductBus) -> String {
    let (cfg, frames) = frames();
    let mut log = format!("{:?}\n", bus.ceiling(CeilingReq::Configure(cfg)).unwrap().rep);
    for f in frames {
        log += &format!("{:?}\n", bus.ceiling(CeilingReq::Radar(f)).unwrap().rep);
    }
    log += &format!("{:?}\n", provision(bus));
    log + &care_script(bus)
}

/// A commissioned care plan for the tests' resident: night 21:00-07:00,
/// bathroom after 20 min, a walking aid, no door alert; the home calls
/// staff for long bathroom stays, the nearest free carer, escalating after 120 s.
pub fn care_plan() -> CarePlanMsg {
    let thresholds = AlarmThresholdsValue {
        night_start: "21:00".into(),
        night_end: "07:00".into(),
        debounce_s: None,
        aid_reach_m: None,
        long_bathroom_min: 20.0,
        wander_risk: false,
        bed_exit_call_at_night: false,
        apartment_door_alert: false,
        exit_dwell_s: None,
        care_plan_ref: "integration tests' care plan".into(),
    };
    let dispatch = DispatchPolicyValue { call_staff_for: vec![EventKind::LongBathroomStay], assignment: Assignment::NearestFree, escalate_after_s: 120.0 };
    CarePlanMsg::commissioned(&thresholds, &dispatch, true, Vec::new()).expect("the tests' plan runs")
}

/// The care node provisioned with `care_plan` (a new boot, power-on state).
pub fn provision(bus: &mut dyn ProductBus) -> CareRep {
    let rep = bus.care(CareReq::Provision(care_plan())).unwrap().rep;
    assert!(rep.alerts.is_empty(), "a node provisioned at start tells staff nothing: {rep:?}");
    rep
}

const CARE_STEPS: usize = 200;

/// 20 s of observations through every person state (night clock, aid out of
/// reach) to a provisioned care node: the node's behaviour, its alerts,
/// confirmed state and open episode (by id: its boot is the node's history,
/// see bus_equivalence's a_provision_starts_the_care_node_afresh).
pub fn care_script(bus: &mut dyn ProductBus) -> String {
    let states = [PersonState::LyingInBed, PersonState::SittingOnBedEdge, PersonState::Standing, PersonState::LyingOnFloor];
    let mut log = String::new();
    for k in 0..CARE_STEPS {
        let obs = ObservationMsg { t: MonoS::from_f32(k as f32 * 0.1), clock_s: 7200.0 + k as f32 * 0.1, state: states[(k / 50) % 4], aid_distance_m: Some(1.7), aid_distance_bound_m: None, resident_pos: None };
        let rep = bus.care(CareReq::Observe(obs)).unwrap().rep;
        log += &format!("{:?} {:?} {:?}\n", rep.alerts, rep.confirmed, rep.open_episode.map(|k| k.id));
    }
    log
}

/// A free loopback port (bound, then released for the server to take).
pub fn free_addr() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().to_string()
}

/// Retry `connect` while the server thread is still binding its port or
/// creating its socket (Linux vigil-ipc: the name is not there yet).
pub fn wait_connect<B>(mut connect: impl FnMut() -> std::io::Result<B>) -> B {
    use std::io::ErrorKind::{ConnectionRefused, NotFound};
    for _ in 0..200 {
        match connect() {
            Ok(b) => return b,
            Err(e) if matches!(e.kind(), ConnectionRefused | NotFound) => thread::sleep(Duration::from_millis(10)),
            Err(e) => panic!("connect: {e}"),
        }
    }
    panic!("server did not start")
}
