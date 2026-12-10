//! The descoped walker errand's values (2026-11-15,
//! docs/results/walker_delivery_descoped.md) still read where recorded data
//! holds them. Nothing produces them any more (tools/provenance code_checks
//! `recorded-only`), but the QNX HIL's pinned input cannot be made again and
//! night logs and the cloud's stored episodes from before the descope hold
//! them: EventKind::RobotBroughtAid, RobotMode::FetchingAid,
//! RobotLegKind::Fetch and Push.

use vigil_contract::{fixtures, RobotLeg, RobotLegKind, RobotMode};
use vigil_core::care::EventKind;

/// The HIL's pinned input (byte for byte, docs/results/qnx/inputs.sha256)
/// records the robot bringing the walking aid: the event and the mode read.
#[test]
fn the_pinned_hil_input_reads_its_walking_aid_errand() {
    let rec = fixtures::read_recording(&fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::HIL_INPUT)).unwrap_or_else(|e| panic!("{e}"));
    let brought: Vec<_> = rec.events.iter().filter(|e| e.kind == EventKind::RobotBroughtAid).collect();
    assert_eq!(brought.len(), 1, "{brought:?}");
    assert_eq!((brought[0].t, brought[0].message.as_str()), (73.1, "Walking aid is at the bedside"));
    assert!(rec.frames.iter().any(|f| f.robot.mode == RobotMode::FetchingAid), "no frame with the robot fetching the aid");
}

/// A night log's legs as the home run recorded them before the descope:
/// apt-1's in web/public/recordings/wing_night_log.json.gz as published at
/// f08abbc (the showcase night), copied here because regen-2 replaces that file.
#[test]
fn a_recorded_aid_errand_leg_reads() {
    let json = r#"[{"t":68.5,"leg":"Fetch","plannedM":4.4492607},{"t":91.95,"leg":"Push","plannedM":0.9716775},{"t":169.09999,"leg":"Fall","plannedM":1.6238978}]"#;
    let legs: Vec<RobotLeg> = serde_json::from_str(json).expect("the recorded legs read");
    assert_eq!(legs.iter().map(|l| l.leg).collect::<Vec<_>>(), [RobotLegKind::Fetch, RobotLegKind::Push, RobotLegKind::Fall]);
    assert_eq!(serde_json::to_string(&legs).expect("written back"), json, "and write back as they were");
}
