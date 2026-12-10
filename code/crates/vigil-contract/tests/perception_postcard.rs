//! The perception frame crosses the node processes' bus (vigil-ipc, postcard):
//! CeilingRep::Camera carries it from the ceiling node to the room node's
//! runtime and, in the HIL, to the gateway. postcard is not self-describing,
//! so a field the serializer skips shifts every byte after it. And the same
//! type is the perception file's JSON, which the site holds.

use vigil_contract::{fixtures, PerceivedObject, PerceptionFrame, PerceptionRecording};
use vigil_core::state::PersonState;

fn frame(walker_bound: Option<f32>) -> PerceptionFrame {
    PerceptionFrame {
        t: 12.5,
        people: Vec::new(),
        walker: Some(PerceivedObject { bbox_px: [1.0, 2.0, 3.0, 4.0], area_px: 9, position: Some([0.5, 1.5]), position_error_m: walker_bound }),
        robot: Some(PerceivedObject { bbox_px: [5.0, 6.0, 7.0, 8.0], area_px: 4, position: None, position_error_m: None }),
        resident_state: PersonState::LyingInBed,
        resident_confidence: 0.75,
        truth_state: None,
    }
}

/// A walker with a stated bound and without one, and a robot (never a bound):
/// each frame reads back from postcard as it was written.
#[test]
fn a_perception_frame_survives_the_node_bus_encoding() {
    for bound in [Some(0.334), None] {
        let f = frame(bound);
        let bytes = postcard::to_stdvec(&f).expect("encode");
        let back: Result<PerceptionFrame, _> = postcard::from_bytes(&bytes);
        assert_eq!(back.as_ref().ok(), Some(&f), "walker bound {bound:?}: {back:?}");
    }
}

/// The JSON: an object without a bound writes "positionErrorM":null, one with a
/// bound writes it, and both read back.
#[test]
fn an_unstated_bound_is_written_as_null_and_reads_back() {
    let json = serde_json::to_string(&frame(None)).unwrap();
    assert_eq!(json.matches("\"positionErrorM\":null").count(), 2, "{json}");
    assert_eq!(serde_json::from_str::<PerceptionFrame>(&json).unwrap(), frame(None));
    let json = serde_json::to_string(&frame(Some(0.25))).unwrap();
    assert!(json.contains("\"positionErrorM\":0.25"), "{json}");
    assert_eq!(serde_json::from_str::<PerceptionFrame>(&json).unwrap(), frame(Some(0.25)));
}

/// The frame carries no measured time: a file written before the timing
/// sidecar (frames with "latencyMs") still reads, and writes back without it.
#[test]
fn a_frame_with_the_old_latency_field_still_reads() {
    let json = serde_json::to_string(&frame(None)).unwrap();
    assert!(!json.contains("latencyMs"), "{json}");
    let old = json.replacen("\"t\":12.5,", "\"t\":12.5,\"latencyMs\":30.0,", 1);
    assert!(old.contains("\"latencyMs\":30.0"), "{old}");
    assert_eq!(serde_json::from_str::<PerceptionFrame>(&old).unwrap(), frame(None));
}

/// A perception file the site publishes reads, writes back out, and the output
/// reads back to the same values. Where the file has no positionErrorM (files
/// written before the field: the site's today), the output writes
/// "positionErrorM":null, and only there; where it has one (regenerated files),
/// the output writes the same. So the bytes of a regenerated file grow by the
/// nulls; its values do not change. Checked on today's file and on it as this
/// contract writes it (what a regeneration's file holds).
#[test]
fn a_published_perception_file_writes_back_to_the_same_values() {
    let name = "web/public/recordings/wing_night_apt-1_perception.json.gz";
    let path = fixtures::path(env!("CARGO_MANIFEST_DIR"), name);
    let text = String::from_utf8(fixtures::read_json_bytes(&path).unwrap_or_else(|e| panic!("{e}"))).unwrap();
    let rewritten = writes_back_to_the_same_values(name, &text);
    writes_back_to_the_same_values(&format!("{name}, written by this contract"), &rewritten);
}

/// `text` read, written back and read again; every object's bound written as the
/// file has it, or null where it has none (and only there). Returns what was written.
fn writes_back_to_the_same_values(name: &str, text: &str) -> String {
    let rec: PerceptionRecording = serde_json::from_str(text).unwrap();
    let written = serde_json::to_string(&rec).unwrap();
    let back: PerceptionRecording = serde_json::from_str(&written).unwrap();
    assert_eq!(back, rec, "{name}: written back, it reads to other values");

    // Object by object: the bound written is the file's, or null where the file had none.
    let source: serde_json::Value = serde_json::from_str(text).unwrap();
    let output: serde_json::Value = serde_json::from_str(&written).unwrap();
    let frames = |v: &serde_json::Value| v["frames"].as_array().expect("frames").clone();
    let (source, output) = (frames(&source), frames(&output));
    assert_eq!(source.len(), output.len());
    let (mut objects, mut nulls_kept, mut nulls_added) = (0, 0, 0);
    for (k, (s, o)) in source.iter().zip(&output).enumerate() {
        for which in ["walker", "robot"] {
            let Some(s) = s[which].as_object() else { continue };
            objects += 1;
            let written = o[which].get("positionErrorM").unwrap_or_else(|| panic!("{name}: frame {k} {which}: no positionErrorM written"));
            match s.get("positionErrorM") {
                Some(bound) => {
                    assert_eq!(written, bound, "{name}: frame {k} {which}: the file's bound is written as it is");
                    nulls_kept += usize::from(bound.is_null());
                }
                None => {
                    assert!(written.is_null(), "{name}: frame {k} {which}: no bound in the file, {written} written");
                    nulls_added += 1;
                }
            }
        }
    }
    assert!(objects > 0, "{name}: no walker or robot to write back");
    // Every null the (compact) output holds is one the file had, or one added where it had no key.
    assert_eq!(written.matches("\"positionErrorM\":null").count(), nulls_kept + nulls_added, "{name}: a null written where the file had a bound");
    written
}
