//! The ceiling node's insights over the wire: a night configured, fed by
//! camera perception results and breathing estimates through the node's own
//! handler path, and finished; every request and reply survives postcard
//! (the framing of QNX message passing and the gateway link).

use vigil_contract::{PerceivedPerson, PerceivedPosture, PerceptionFrame, Zone, ZoneKind};
use vigil_core::state::{PersonState, Role};
use vigil_insights::SleepModel;
use vigil_nodes::insights_node::{InsightsNode, InsightsSetupMsg};
use vigil_nodes::msg::{CeilingRep, CeilingReq};

fn roundtrip<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(v: &T) -> T {
    let bytes = postcard::to_allocvec(v).expect("postcard encode");
    let back: T = postcard::from_bytes(&bytes).expect("postcard decode");
    assert_eq!(&back, v);
    back
}

fn frame(t: f32, state: PersonState, dx: f32) -> PerceptionFrame {
    PerceptionFrame {
        t,
        people: vec![PerceivedPerson {
            track_id: 1,
            role: Role::Resident,
            bbox_px: [0.0; 4],
            area_px: 100,
            keypoints: (0..14).map(|k| [100.0 + k as f32 + dx, 50.0, 0.9]).collect(),
            posture: PerceivedPosture::LyingInBed,
            posture_confidence: 0.9,
            position: Some([1.0, 2.0]),
            with_aid: false,
        }],
        walker: None,
        robot: None,
        resident_state: state,
        resident_confidence: 0.9,
        truth_state: None,
    }
}

fn setup(model: Option<SleepModel>) -> InsightsSetupMsg {
    InsightsSetupMsg {
        resident_id: "resident-1".into(),
        apartment_id: "apt-1".into(),
        night: "2026-11-11".into(),
        window_start_s: 22.0 * 3600.0,
        window_end_s: 23.0 * 3600.0,
        clock0_s: 22.0 * 3600.0,
        zones: vec![Zone {
            id: "exit".into(),
            kind: ZoneKind::ApartmentExit,
            polygon: vec![[5.0, 0.0], [6.0, 0.0], [6.0, 1.0], [5.0, 1.0]],
        }],
        model,
        node_source: "ceiling-node-1".into(),
        staff_source: "staff-app".into(),
        inputs: vec![],
        notes: vec!["test".into()],
    }
}

#[test]
fn a_night_through_the_ceiling_node_messages() {
    let model = SleepModel {
        id: "wire-test".into(),
        before: 4,
        after: 2,
        bias: -3.0,
        weights: vec![0.3, 0.3, 0.4, 0.6, 1.5, 0.6, 0.4],
        threshold: 0.5,
        fitted_on: vec![],
        validation_accuracy: 0.0,
        samples: 0,
        awake_samples: 0,
    };
    let req = roundtrip(&CeilingReq::InsightsConfigure(setup(Some(model))));
    let mut node = InsightsNode::default();
    let CeilingReq::InsightsConfigure(s) = req else { panic!() };
    node.configure(s).unwrap();
    // 20 min still in bed at 5 Hz with a breathing estimate every 10 s, then
    // 2 min walking (moving keypoints).
    for i in 0..(20 * 60 * 5) {
        let t = i as f32 * 0.2;
        node.perception(t, &frame(t, PersonState::LyingInBed, 0.0));
        if i % 50 == 0 {
            node.breathing(t as f64, 14.0, vigil_core::state::BreathingFlag::Ok);
        }
    }
    for i in 0..(2 * 60 * 5) {
        let t = 1200.0 + i as f32 * 0.2;
        node.perception(t, &frame(t, PersonState::Walking, i as f32 * 2.0));
    }
    let status = roundtrip(&CeilingRep::InsightsStatus(node.status()));
    let CeilingRep::InsightsStatus(Some(card)) = status else { panic!() };
    assert_eq!(card.activity, vigil_contract::ResidentActivity::UpInRoom);
    assert!((card.since_clock_s - (22.0 * 3600.0 + 1200.0)).abs() < 0.5);
    let rep = roundtrip(&CeilingRep::InsightsReport(node.finish()));
    let CeilingRep::InsightsReport(Ok(r)) = rep else { panic!() };
    assert_eq!(r.epochs.len(), 120);
    assert!(r.epochs[..40].iter().all(|e| e.place == vigil_contract::EpochPlace::InBed));
    assert!(r.epochs[5].asleep == Some(true), "still in bed scores asleep");
    assert!(r.epochs[41].walking_s > 25.0);
    assert!(r.summary.mobility.walking_s > 110.0);
    assert!(!node.configured(), "finish ends the night");
}

#[test]
fn without_a_fitted_model_sleep_is_not_reported() {
    let mut node = InsightsNode::default();
    node.configure(setup(None)).unwrap();
    for i in 0..(30 * 60 * 5) {
        let t = i as f32 * 0.2;
        node.perception(t, &frame(t, PersonState::LyingInBed, 0.0));
    }
    let r = node.finish().unwrap();
    assert!(r.epochs.iter().all(|e| e.asleep.is_none()));
    assert!(r.summary.sleep_onset_s.is_none() && r.summary.total_sleep_s == 0.0);
    assert!(r.timeline.segments.iter().any(|s| s.activity == vigil_contract::ResidentActivity::InBed));
}
