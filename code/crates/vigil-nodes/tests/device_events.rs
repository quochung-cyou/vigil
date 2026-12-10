//! The product's device path end to end, without the radio: a press on the
//! real pendant state machine, its authenticated frame through the RCU's
//! E-Call service, the event into the room node's care rules, where it opens
//! the same alarm episode a fall would. The carer's emergency audio call is
//! allowed because that alarm is open; the call is logged, and the episode
//! closes only when the carer resolves it.

mod common;

use vigil_audio::service::{AudioNode, AudioRep, AudioReq};
use vigil_audio::session::{CallRequest, CarePlanConsent, MicIndicator, Purpose};
use vigil_core::care::{EventKind, Severity};
use vigil_ecall::pendant::{Action, Pendant};
use vigil_ecall::radio::TxPower;
use vigil_ecall::receiver::{ECallEvent, Pairing, MISSING_AFTER_S};
use vigil_ecall::service::{EcallNode, EcallRep, EcallReq};
use vigil_nodes::care::CareNode;
use vigil_nodes::msg::{AlertMsg, CareReq, CommandOutcome, EpisodeKeyMsg, MonoS, StaffActionKind, StaffActionMsg};
use vigil_nodes::node::Node;

const KEY: [u8; 16] = *b"pendant-key-0007";

fn pairing() -> Pairing {
    Pairing { pendant: 7, key: KEY, resident: "resident-1".into(), low_battery_volts: 2.6 }
}

/// The wearer's care node, provisioned with the tests' commissioned care plan.
fn provisioned() -> CareNode {
    let mut care = CareNode::default();
    assert!(care.handle(CareReq::Provision(common::care_plan())).alerts.is_empty(), "provisioned at start: no notice");
    care
}

/// What the RCU does with the E-Call service's events: each goes to the wearer's care node.
fn to_care(care: &mut CareNode, events: &[ECallEvent]) -> Vec<AlertMsg> {
    events
        .iter()
        .flat_map(|e| {
            assert_eq!(e.resident(), "resident-1");
            care.handle(CareReq::Device(e.device_event())).alerts
        })
        .collect()
}

#[test]
fn a_pendant_press_opens_an_alarm_episode_the_carer_calls_into_and_resolves() {
    let mut ecall = EcallNode::new(vec![pairing()], 0.0);
    let mut care = provisioned();
    let mut pendant = Pendant::new(7, TxPower::Dbm10, 0, 0.0);
    let frame = pendant
        .press(100.0)
        .into_iter()
        .find_map(|a| match a {
            Action::Transmit(f) => Some(f),
            _ => None,
        })
        .expect("the press transmits");
    let EcallRep::Handled { ack, events } =
        ecall.handle(EcallReq::Frame { bytes: frame.encode(&KEY), rssi_dbm: -61.0, t: 100.02 })
    else {
        panic!("the frame was not accepted");
    };
    assert!(ack.is_some(), "the receiver acknowledges the press");
    let alerts = to_care(&mut care, &events);
    assert_eq!(alerts.len(), 1);
    assert_eq!((alerts[0].kind, alerts[0].severity), (EventKind::ECall, Severity::Alarm));

    let episodes = care.handle(CareReq::Episodes).episodes;
    assert_eq!(episodes.len(), 1);
    assert_eq!(episodes[0].headlines[0].kind, EventKind::ECall);
    assert!(episodes[0].resolved_t.is_none());

    // The carer's emergency audio: allowed because the E-Call alarm is open.
    let alarm_open = episodes.iter().any(|e| e.resolved_t.is_none());
    let mut audio = AudioNode::new(CarePlanConsent::default());
    let call = CallRequest { caller: "carer-2".into(), purpose: Purpose::Emergency, t: 130.0, local_time_s: 2.0 * 3600.0 };
    assert_eq!(audio.handle(AudioReq::Call { req: call, alarm_open }), AudioRep::Mic(MicIndicator::Live));
    audio.handle(AudioReq::HangUp { t: 190.0, by: "carer-2".into() });
    let logged: Vec<AlertMsg> = audio
        .session
        .audit
        .iter()
        .filter_map(|a| a.device_event())
        .flat_map(|e| care.handle(CareReq::Device(e)).alerts)
        .collect();
    assert_eq!(logged.iter().map(|a| a.kind).collect::<Vec<_>>(), [EventKind::AudioCallOpened, EventKind::AudioCallClosed]);
    assert!(logged.iter().all(|a| a.severity == Severity::Info));

    // Only the carer closes it, with commands on the episode the node keyed.
    let key = EpisodeKeyMsg { boot: episodes[0].boot, nonce: episodes[0].boot_nonce, id: episodes[0].id };
    for (t, action) in [(MonoS::new(140.0), StaffActionKind::Acknowledge), (MonoS::new(200.0), StaffActionKind::Resolve)] {
        let cmd = StaffActionMsg {
            t,
            episode: key,
            action,
            post_fall: None,
            by: Some("carer-2".into()),
            command_id: Some(StaffActionMsg::command_id("apt-1", key.id, action, t)),
        };
        assert_eq!(care.handle(CareReq::Staff(cmd)).command, Some(CommandOutcome::Applied));
    }
    let episodes = care.handle(CareReq::Episodes).episodes;
    assert_eq!(episodes.len(), 1, "the audio call is logged, it opens no episode of its own");
    assert!(episodes[0].resolved_t.is_some());
}

#[test]
fn a_pendant_that_stops_checking_in_tells_staff() {
    let mut ecall = EcallNode::new(vec![pairing()], 0.0);
    let mut care = provisioned();
    let EcallRep::Events(events) = ecall.handle(EcallReq::Tick { t: MISSING_AFTER_S + 1.0 }) else {
        panic!("a tick answers with events");
    };
    let alerts = to_care(&mut care, &events);
    assert_eq!(alerts.len(), 1);
    assert_eq!((alerts[0].kind, alerts[0].severity), (EventKind::PendantNotHeard, Severity::Alert));
    assert_eq!(care.handle(CareReq::Episodes).episodes.len(), 1, "staff are asked to deal with it");
}
