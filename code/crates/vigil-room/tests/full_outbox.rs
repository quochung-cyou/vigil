//! The room node's uplink when the site link's outbox is full: the runtime
//! keeps running, care events wait (the newest PENDING_EVENTS), breathing is
//! dropped, and everything held goes out in order once there is room.

use std::io;
use std::sync::{Arc, Mutex};
use vigil_contract::{MonoS, UplinkBody};
use vigil_core::state::PersonState;
use vigil_nodes::msg::{AlertMsg, CareRep, CareReq, ObservationMsg};
use vigil_nodes::radar_dsp::RadarDspOut;
use vigil_nodes::runtime::Uplink;
use vigil_room::{Enqueue, SiteLinkUplink, PENDING_EVENTS};
use vigil_sitelink::SiteLinkError;

/// A site link whose outbox is full while `full` is set; records what it took.
#[derive(Clone, Default)]
struct Scripted {
    full: Arc<Mutex<bool>>,
    taken: Arc<Mutex<Vec<(MonoS, UplinkBody)>>>,
    broken: Arc<Mutex<bool>>,
}

impl Enqueue for Scripted {
    fn enqueue(&mut self, device_t: MonoS, body: UplinkBody) -> Result<u64, SiteLinkError> {
        if *self.broken.lock().unwrap() {
            return Err(SiteLinkError::Io(io::Error::other("vigil-sitelink gone")));
        }
        if *self.full.lock().unwrap() {
            return Err(SiteLinkError::Full);
        }
        let mut taken = self.taken.lock().unwrap();
        taken.push((device_t, body));
        Ok(taken.len() as u64)
    }
}

/// A real care node's reply to a quiet observation (no alerts), so new
/// CareRep fields need no change here. The node is provisioned with a
/// commissioned care plan first (an unprovisioned one runs on the product's
/// defaults and tells staff so in its first reply).
fn quiet() -> CareRep {
    use vigil_nodes::msg::{AlarmThresholdsValue, Assignment, CarePlanMsg, DispatchPolicyValue};
    use vigil_nodes::node::Node;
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
        care_plan_ref: "outbox test".into(),
    };
    let dispatch = DispatchPolicyValue { call_staff_for: Vec::new(), assignment: Assignment::NotifyAll, escalate_after_s: 120.0 };
    let mut node = vigil_nodes::care::CareNode::default();
    node.handle(CareReq::Provision(CarePlanMsg::commissioned(&thresholds, &dispatch, true, Vec::new()).unwrap()));
    let obs = ObservationMsg { t: MonoS::new(0.0), clock_s: 7200.0, state: PersonState::LyingInBed, aid_distance_m: Some(0.3), aid_distance_bound_m: None, resident_pos: None };
    let rep = node.handle(CareReq::Observe(obs));
    assert!(rep.alerts.is_empty(), "{rep:?}");
    rep
}

fn alert(t: f64, message: &str) -> CareRep {
    let a = AlertMsg { t: MonoS::new(t), kind: vigil_core::care::EventKind::Fall, severity: vigil_core::care::Severity::Alarm, message: message.into(), state: None };
    CareRep { alerts: vec![a], ..quiet() }
}

/// The first breathing estimate of the real radar pipeline on the simulator's bedside scenario.
fn breathing() -> RadarDspOut {
    let (mut radar, scene) = vigil_sim::scenario::BedsideBreathing::default().build();
    let mut dsp = vigil_nodes::radar_dsp::RadarDsp::default();
    dsp.configure(radar.cfg.clone());
    let rate = radar.cfg.frame_rate_hz;
    (0..(90.0 * rate) as usize).map(|k| dsp.push(&radar.frame(k as f64 / rate, &scene))).find(|o| o.estimate.is_some()).expect("an estimate within 90 s")
}

fn messages(link: &Scripted) -> Vec<String> {
    link.taken
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(_, b)| match b {
            UplinkBody::Event { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_full_outbox_holds_care_events_drops_breathing_and_sends_in_order_after() {
    let link = Scripted::default();
    let mut up = SiteLinkUplink::new(link.clone(), "VRN-TEST");
    up.care(MonoS::new(1.0), &alert(1.0, "before")).unwrap();
    up.breathing(MonoS::new(1.5), &breathing()).unwrap();
    assert_eq!(link.taken.lock().unwrap().len(), 2, "with room, both go out at once");

    *link.full.lock().unwrap() = true;
    for k in 0..(PENDING_EVENTS + 3) {
        up.care(MonoS::new(2.0 + k as f64), &alert(2.0 + k as f64, &format!("held {k}"))).unwrap(); // an integer, not an f32 time
        up.breathing(MonoS::new(2.5 + k as f64), &breathing()).unwrap(); // an integer, not an f32 time
    }
    let s = up.status();
    assert!(s.cloud_path_full);
    assert_eq!(s.full_transitions, 1, "the transition is counted once");
    assert_eq!(s.events_pending, PENDING_EVENTS);
    assert_eq!(s.events_dropped, 3, "the oldest held events go first");
    assert_eq!(s.breathing_dropped, (PENDING_EVENTS + 3) as u64);
    assert_eq!(link.taken.lock().unwrap().len(), 2, "nothing reached a full outbox");

    *link.full.lock().unwrap() = false;
    // The next camera tick (no new alert) sends everything held, in order.
    up.care(MonoS::new(100.0), &quiet()).unwrap();
    let s = up.status();
    assert!(!s.cloud_path_full);
    assert_eq!(s.events_pending, 0);
    let want: Vec<String> = std::iter::once("before".to_string()).chain((3..PENDING_EVENTS + 3).map(|k| format!("held {k}"))).collect();
    assert_eq!(messages(&link), want);
}

#[test]
fn an_io_error_from_the_site_link_is_an_error() {
    let link = Scripted::default();
    *link.broken.lock().unwrap() = true;
    let mut up = SiteLinkUplink::new(link, "VRN-TEST");
    assert!(up.care(MonoS::new(1.0), &alert(1.0, "x")).is_err(), "a dead vigil-sitelink is the supervisor's to restart");
}
