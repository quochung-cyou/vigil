//! Regression: apartment 1 of the stage-1 night (1bb1546, fixtures::APARTMENT_NIGHT).
//! The resident falls and lies on the floor; the robot comes to check their
//! breathing; the carer arrives (217.1 s), walks between the ceiling camera
//! and the resident, and kneels beside them. The room node perceived the
//! resident as WalkingWithAid from 218.6 s: the carer had taken the
//! resident's identity (the hand-over rule), and the robot left its
//! breathing check (staff present, resident "off the floor").
//!
//! The camera is rendered from the recorded world as the night rendered it
//! (vigil-world CeilingCamera, the apartment's camera seed, the camera frame
//! index) and only the IR pixels reach the room node's perceiver, from 20 s
//! before the fall to 30 s after the carer is first beside the resident.
//!
//!   [VIGIL_RECORDING=…/wing_night_apt-1.json] cargo test --release -p vigil-wing --test fall_with_carer -- --ignored --nocapture

use std::path::PathBuf;
use vigil_contract::{fixtures, WorldFrame};
use vigil_core::state::{PersonState, Role};
use vigil_perception::{room_exits, IrFrame, Perceiver, RoomContext};
use vigil_wing::sim::WingConfig;
use vigil_world::camera_node::{CeilingCamera, Variation};

/// Perception starts this long before the fall, s [D]: who the resident is is established first.
const LEAD_S: f32 = 20.0;
/// The window ends this long after the carer is first beside the resident, s [D].
const AFTER_CARER_S: f32 = 30.0;
/// A carer this close to the fallen resident is beside them, m [D]
/// (vigil_perception_trace's NEAR_M: half a lying body's length plus an arm's reach).
const NEAR_M: f32 = 1.5;

fn on_floor(s: PersonState) -> bool {
    matches!(s, PersonState::LyingOnFloor | PersonState::SittingOnFloor | PersonState::Kneeling)
}

fn upright(s: PersonState) -> bool {
    matches!(s, PersonState::Standing | PersonState::Walking | PersonState::WalkingWithAid)
}

#[test]
#[ignore = "renders apartment 1's fall window (about 500 frames); run with --ignored"]
fn the_fallen_resident_is_not_read_as_walking_when_the_carer_comes() {
    // VIGIL_RECORDING: another run of the same night (its apartment 1 recording), e.g. before the fixture lands.
    let path = std::env::var("VIGIL_RECORDING")
        .map(PathBuf::from)
        .unwrap_or_else(|_| fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::APARTMENT_NIGHT));
    let rec = fixtures::read_recording(&path).expect("apartment 1's night recording");
    let resident = |f: &WorldFrame| f.people.iter().find(|p| p.role == Role::Resident).cloned();
    let down = |f: &WorldFrame| resident(f).is_some_and(|p| on_floor(p.truth_state));
    let beside = |f: &WorldFrame| {
        resident(f).is_some_and(|r| {
            on_floor(r.truth_state)
                && f.people.iter().any(|p| {
                    p.role == Role::Staff && (p.position[0] - r.position[0]).hypot(p.position[1] - r.position[1]) <= NEAR_M
                })
        })
    };
    let t_floor = rec.frames.iter().find(|f| down(f)).expect("the night has a fall").t;
    let t_carer = rec.frames.iter().find(|f| beside(f)).expect("a carer comes to the fallen resident").t;
    let cfg = WingConfig::default();
    let apt = rec.meta.apartment.as_ref().expect("a wing apartment's recording");
    let seed = cfg.apartment_seed(apt.number as usize - 1) + 3;
    let cam = CeilingCamera::new(&rec.layout, &rec.robot, &rec.sensors, seed, Variation::default()).unwrap();
    let places = vigil_world::apartment::build().places;
    let room = RoomContext::from_layout(&rec.layout, places.standing_at_bed, places.mattress_m);
    let mut node = Perceiver::load(&PathBuf::from(&cfg.perception_model), cam.calibration(), room).unwrap();
    node.set_exits(room_exits(&rec.layout, places.standing_at_bed));
    let every = (cfg.camera_dt / cfg.apt_frame_dt).round().max(1.0) as usize;
    let (from, to) = (t_floor - LEAD_S, t_carer + AFTER_CARER_S);
    let mut detected = None;
    let (mut floor_frames, mut upright_frames) = (0usize, Vec::new());
    for (index, f) in rec.frames.iter().step_by(every).enumerate() {
        if f.t < from || f.t > to {
            continue;
        }
        let cap = cam.capture(f, index as u32);
        let pf = node.perceive(&IrFrame { t: f.t, pixels: &cap.pixels }).unwrap();
        if f.t >= t_floor && detected.is_none() && on_floor(pf.resident_state) {
            detected = Some(f.t);
        }
        if detected.is_some() && down(f) {
            floor_frames += 1;
            if upright(pf.resident_state) {
                upright_frames.push((f.t, pf.resident_state));
            }
        }
    }
    println!(
        "on the floor at {t_floor:.1} s, perceived at {detected:?}; carer beside from {t_carer:.1} s; \
         upright while on the floor in {} of {floor_frames} frames: {:?}",
        upright_frames.len(),
        upright_frames.first()
    );
    assert!(detected.is_some_and(|t| t - t_floor <= 2.0), "the fall perceived at {detected:?}");
    assert!(upright_frames.is_empty(), "read upright on the floor: {upright_frames:?}");
}
