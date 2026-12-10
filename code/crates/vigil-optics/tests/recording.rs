//! The episode recording renders with the resident in view.
//!
//! Uses apartment 1's night (fixtures::APARTMENT_NIGHT) at its own moments
//! (vigil_optics::moments), rendered at a quarter of the output resolution
//! with one ray per pixel to keep debug builds quick.

use vigil_contract::{fixtures, Recording};
use vigil_core::state::{PersonState, Role};
use vigil_optics::camera::RelIllum;
use vigil_optics::moments::{self, episode_moments};
use vigil_optics::outputs as out;
use vigil_optics::render::{render, Lights, Settings};
use vigil_optics::scene::Class;
use vigil_optics::sensor::SensorParams;
use vigil_optics::sources::LedArray;

fn recording() -> Recording {
    let path = fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::APARTMENT_NIGHT);
    fixtures::read_recording(&path).unwrap_or_else(|e| panic!("{e}"))
}

fn count(img: &vigil_optics::render::Image, c: Class) -> usize {
    img.px.iter().filter(|p| p.class == c as u8).count()
}

/// Captions come only from the recorded frame: every person's state and the
/// robot's mode appear in words, and the quoted events bracket the frame.
#[test]
fn captions_are_built_from_recorded_states_and_events() {
    let rec = recording();
    let moments = episode_moments(&rec);
    assert!(!moments.is_empty(), "the night has no moments");
    for t in moments.iter().map(|m| m.t) {
        let (_, frame) = vigil_optics::frame_at(&rec, t).unwrap();
        let files = out::Files {
            ir: String::new(),
            depth: String::new(),
            seg: String::new(),
            privacy: String::new(),
        };
        let e = out::FrameEntry::new(t, frame, &rec.events, files);
        for p in &frame.people {
            let state = out::words(&format!("{:?}", p.truth_state));
            assert!(e.caption.contains(&state), "{t}: {}", e.caption);
        }
        assert!(e
            .caption
            .contains(&out::words(&format!("{:?}", frame.robot.mode))));
        let ft = frame.t as f64;
        if let Some(last) = &e.last_event {
            assert!(last.t <= ft && last.kind != "StateChanged", "{last:?}");
            assert!(e.caption.contains(&last.message));
        }
        if let Some(next) = &e.next_event {
            assert!(next.t > ft && next.kind != "StateChanged", "{next:?}");
        }
    }
}

/// Asleep before the night's first alert (moments::ASLEEP), the resident is
/// seen lying on the bed.
#[test]
fn the_resident_asleep_before_the_first_alert_is_seen_in_bed() {
    let rec = recording();
    let asleep = episode_moments(&rec)
        .into_iter()
        .find(|m| m.name == moments::ASLEEP)
        .expect("precondition: the night starts with the resident asleep in bed");
    let (_, frame) = vigil_optics::frame_at(&rec, asleep.t).unwrap();
    let resident = frame.people.iter().find(|p| p.role == Role::Resident).expect("the resident");
    assert!(
        resident.truth_state == PersonState::LyingInBed,
        "precondition: the resident is asleep at {:.1} s, got {resident:?}",
        asleep.t
    );
    let spec = vigil_optics::ceiling_camera_spec(&rec.sensors).unwrap();
    let cam = vigil_optics::ceiling_camera(spec, 288, 162);
    let lights = Lights {
        led: LedArray::ceiling_node(cam.position, cam.axis),
        moon: None,
    };
    let settings = Settings {
        samples_per_axis: 1,
        rel_illum: RelIllum::Cos4,
    };
    let scene = vigil_optics::frame_scene(&vigil_optics::SceneSource::of(&rec), &vigil_optics::static_scene(&vigil_optics::SceneSource::of(&rec)), frame);
    let img = render(
        &scene,
        &cam,
        &lights,
        &SensorParams::imx708_night(),
        &settings,
    );
    let person = count(&img, Class::Person);
    assert!(person > 0, "no person pixels");
    assert!(
        count(&img, Class::Bed) > person,
        "the bed is larger than the person on it"
    );
    // Every person pixel is lit and lies 3–7 m from the camera (bed at ≈4.5 m).
    for p in img.px.iter().filter(|p| p.class == Class::Person as u8) {
        assert!(p.signal_e > 0.0 && (3.0..7.0).contains(&p.range_m), "{p:?}");
    }
}
