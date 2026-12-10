//! Regression (audit B-12): the night recording's fall, through the room
//! node's camera and the product perceiver. On v1 the fallen resident was
//! reported off the floor for 13.8 s, staff appeared before any carer came
//! in, and the resident's identity switched to a carer.
//!
//! The night is apartment 1's (fixtures::APARTMENT_NIGHT). The fall window
//! comes from the recording's truth (the first run of frames with the
//! resident on the floor), never from typed times. The camera is rendered
//! from the recorded world (vigil-world CeilingCamera) and only the IR
//! pixels reach the perceiver. The night must have been recorded in the
//! World's layout (`stage::night_layout`, which names what differs): the
//! stored night, recorded before the en-suite layout B, is refused until it
//! is recorded again (phase C).
//!
//!   VIGIL_MODEL=../perception/models-v2/vigilnet_int8.onnx \
//!     cargo test --release -p vigil-perception-lab --test night_fall -- --ignored --nocapture
//!
//! Without VIGIL_MODEL the deployed model (perception/models/vigilnet_int8.onnx) is used.

use std::path::PathBuf;
use vigil_contract::fixtures;
use vigil_core::state::{PersonState, Role};
use vigil_perception::{room_exits, IrFrame, Perceiver, RoomContext};
use vigil_world::camera_node::{CeilingCamera, Variation};

/// The floor state must come within this of the resident reaching the floor, s [D]
/// (PLAN §3: falls alarmed within seconds).
const DETECT_WITHIN_S: f32 = 2.0;
/// Share of the floor period (after detection) the state must read "on the floor" [D].
const HOLD_SHARE: f32 = 0.9;
/// A "resident" figure farther than this from the true resident is someone else (metrics.rs).
use vigil_perception_lab::metrics::SAME_PERSON_M;
/// Frames before the fall that establish who the resident is, s [D].
const LEAD_S: f32 = 20.0;
const RATE_HZ: f32 = 5.0;

fn repo(p: &str) -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../")).join(p)
}

fn on_floor(s: PersonState) -> bool {
    matches!(s, PersonState::LyingOnFloor | PersonState::SittingOnFloor)
}

#[test]
#[ignore = "renders the night's fall window; run with --ignored (VIGIL_MODEL selects the model)"]
fn the_fallen_resident_is_on_the_floor_and_stays_the_resident() {
    let model = std::env::var("VIGIL_MODEL")
        .map(PathBuf::from)
        .unwrap_or_else(|_| repo("perception/models/vigilnet_int8.onnx"));
    let rec = fixtures::read_recording(&repo(fixtures::APARTMENT_NIGHT)).expect("the night recording");
    let layout = vigil_perception_lab::stage::night_layout(&rec).unwrap_or_else(|e| panic!("{e}"));
    let resident = |f: &vigil_contract::WorldFrame| {
        f.people.iter().find(|p| p.role == Role::Resident).cloned()
    };
    let down = |f: &vigil_contract::WorldFrame| resident(f).is_some_and(|p| on_floor(p.truth_state));
    let first = rec.frames.iter().position(down).expect("the night has a fall");
    let floor: Vec<f32> = rec.frames[first..].iter().take_while(|f| down(f)).map(|f| f.t).collect();
    let (t_floor, t_up) = (floor[0], *floor.last().unwrap());
    let places = vigil_world::apartment::build().places;
    let cam = CeilingCamera::new(layout, &rec.robot, &rec.sensors, 3, Variation::default()).unwrap();
    let room = RoomContext::from_layout(layout, places.standing_at_bed, places.mattress_m);
    let mut p = Perceiver::load(&model, cam.calibration(), room).unwrap();
    p.set_exits(room_exits(layout, places.standing_at_bed));

    let mut next = t_floor - LEAD_S;
    let mut detected_at = None;
    let (mut floor_frames, mut floor_ok) = (0, 0);
    let mut wrong_identity = Vec::new();
    let mut off_floor: Vec<(f32, PersonState)> = Vec::new();
    for (i, f) in rec.frames.iter().enumerate() {
        if f.t + 1e-4 < next || f.t > t_up {
            continue;
        }
        next += 1.0 / RATE_HZ;
        let cap = cam.capture(f, i as u32);
        let pf = p.perceive(&IrFrame { t: f.t, pixels: &cap.pixels }).unwrap();
        let truth = resident(f);
        if f.t >= t_floor {
            if detected_at.is_none() && on_floor(pf.resident_state) {
                detected_at = Some(f.t);
            }
            if detected_at.is_some() {
                floor_frames += 1;
                floor_ok += on_floor(pf.resident_state) as u32;
                if !on_floor(pf.resident_state) {
                    off_floor.push((f.t, pf.resident_state));
                }
            }
        }
        if let (Some(t), Some(seen)) = (&truth, pf.people.iter().find(|q| q.role == Role::Resident)) {
            if let Some(q) = seen.position {
                let d = ((q[0] - t.position[0]).powi(2) + (q[1] - t.position[1]).powi(2)).sqrt();
                if d > SAME_PERSON_M {
                    wrong_identity.push((f.t, d));
                }
            }
        }
    }
    let share = floor_ok as f32 / floor_frames.max(1) as f32;
    println!(
        "model {}: on the floor at {t_floor:.1} s, perceived at {detected_at:?}; floor held {share:.3} of {floor_frames} frames; resident identity on someone else in {} frames",
        model.display(),
        wrong_identity.len()
    );
    // Where the floor state lapsed: runs of consecutive frames, with the state shown instead.
    let mut runs: Vec<(f32, f32, PersonState)> = Vec::new();
    for &(t, s) in &off_floor {
        match runs.last_mut() {
            Some(r) if r.2 == s && t - r.1 <= 1.5 / RATE_HZ => r.1 = t,
            _ => runs.push((t, t, s)),
        }
    }
    for (a, b, s) in &runs {
        println!("  not on the floor {a:.1}-{b:.1} s: {s:?}");
    }
    for (t, d) in &wrong_identity {
        println!("  resident identity {d:.2} m from the resident at {t:.1} s");
    }
    let detected = detected_at.expect("the fall is never perceived");
    assert!(detected - t_floor <= DETECT_WITHIN_S, "perceived {:.1} s after the fall", detected - t_floor);
    assert!(share >= HOLD_SHARE, "on the floor in only {share:.3} of the frames");
    assert!(wrong_identity.is_empty(), "the resident's identity moved: {wrong_identity:?}");
}
