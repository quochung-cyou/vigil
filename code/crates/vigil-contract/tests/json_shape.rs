//! The JSON shape the website relies on: camelCase fields, plain string enums.

use vigil_contract::*;
use vigil_core::state::PersonState;

#[test]
fn care_event_serialises_as_the_website_expects() {
    let e = CareEvent {
        t: 66.0,
        kind: EventKind::SittingOnBedEdge,
        severity: Severity::Alert,
        resident_id: "r1".into(),
        source: "ceiling-node-1".into(),
        message: "Sitting on bed edge".into(),
        state: Some(PersonState::SittingOnBedEdge),
    };
    let v: serde_json::Value = serde_json::to_value(&e).unwrap();
    assert_eq!(v["residentId"], "r1");
    assert_eq!(v["kind"], "SittingOnBedEdge");
    assert_eq!(v["severity"], "Alert");
    assert_eq!(v["state"], "SittingOnBedEdge");
    let back: CareEvent = serde_json::from_value(v).unwrap();
    assert_eq!(back, e);
}

/// A pendant press records the en-suite door and the channel set at the
/// press, and each transmission the set it was read from. An attempt written
/// before the set was recorded reads, and writes back byte for byte.
#[test]
fn pendant_presses_carry_the_door_and_the_channel_set() {
    let attempt = |channel_set| PendantAttempt { t: 10.0, rx_dbm: Some(-52.0), offset_hz: 120.0, channel_set, lost: None, acked: true };
    let p = PendantPress {
        t: 10.0,
        counter: 7,
        ensuite_door: EnsuiteDoor::PartOpen,
        channel_set: ChannelSet::PerCellWorse,
        attempts: vec![attempt(Some(ChannelSet::PerCellWorse)), attempt(Some(ChannelSet::Closed))],
        heard_t: Some(10.02),
        acked_t: Some(10.04),
        gave_up_t: None,
    };
    let v = serde_json::to_value(&p).unwrap();
    assert_eq!((&v["ensuiteDoor"], &v["channelSet"]), (&"PartOpen".into(), &"PerCellWorse".into()));
    assert_eq!((&v["attempts"][0]["channelSet"], &v["attempts"][1]["channelSet"]), (&"PerCellWorse".into(), &"Closed".into()));
    assert_eq!(serde_json::from_value::<PendantPress>(v).unwrap(), p);
    let old = r#"{"t":10.0,"rxDbm":-52.0,"offsetHz":120.0,"acked":true}"#;
    let read: PendantAttempt = serde_json::from_str(old).unwrap();
    assert_eq!(read, attempt(None));
    assert_eq!(serde_json::to_string(&read).unwrap(), old);
}
