//! The GPU backend renders the night recording's frames as the CPU
//! reference does: the room node's capture (320 × 180, 3 × 3 samples,
//! cos⁴, LEDs and moonlight) of the night's six moments (vigil_optics::moments:
//! asleep, a carer with the resident, fallen, walking with the aid, on the
//! bed edge, back in bed), one by one and as one batch of six "apartments".
//!
//! Needs the GPU; fails with the reason without one, unless
//! VIGIL_OPTICS_SKIP_GPU_TESTS=1 skips it explicitly.
#![cfg(feature = "gpu")]

use vigil_contract::{fixtures, Recording};
use vigil_optics::camera::RelIllum;
use vigil_optics::gpu::{self, Job};
use vigil_optics::moments::{episode_moments, ASLEEP, BACK_IN_BED, BED_EDGE, FALLEN, STAFF, WALKING_WITH_AID};
use vigil_optics::render::{render_cpu, Image, Lights, Settings};
use vigil_optics::scene::Class;
use vigil_optics::sensor::SensorParams;
use vigil_optics::sources::{LedArray, Moon};

const SIGNAL_REL_TOL: f64 = 1e-5;
const RANGE_TOL_M: f64 = 1e-5;

/// Apartment 1's night (fixtures::APARTMENT_NIGHT).
fn recording() -> Recording {
    let path = fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::APARTMENT_NIGHT);
    fixtures::read_recording(&path).unwrap_or_else(|e| panic!("{e}"))
}

fn skip() -> bool {
    let s = std::env::var("VIGIL_OPTICS_SKIP_GPU_TESTS").as_deref() == Ok("1");
    if s {
        eprintln!("VIGIL_OPTICS_SKIP_GPU_TESTS=1: GPU parity test skipped");
    }
    s
}

/// (worst relative signal error, worst range error m, class mismatches).
fn compare(cpu: &Image, gpu: &Image) -> (f64, f64, usize) {
    let (mut sig, mut range, mut class) = (0f64, 0f64, 0usize);
    for (a, b) in cpu.px.iter().zip(&gpu.px) {
        if a.class != b.class {
            class += 1;
        }
        range = range.max((a.range_m as f64 - b.range_m as f64).abs());
        for (x, y) in [(a.signal_e as f64, b.signal_e as f64), (a.moon_e as f64, b.moon_e as f64)] {
            if x != 0.0 || y != 0.0 {
                sig = sig.max((x - y).abs() / x.abs().max(y.abs()));
            }
        }
    }
    (sig, range, class)
}

#[test]
fn night_frames_match_the_cpu_reference() {
    if skip() {
        return;
    }
    let g = gpu::context().unwrap_or_else(|e| panic!("GPU backend unavailable ({e}); set VIGIL_OPTICS_SKIP_GPU_TESTS=1 to skip"));
    let rec = recording();
    let spec = vigil_optics::ceiling_camera_spec(&rec.sensors).unwrap();
    let cam = vigil_optics::ceiling_camera(spec, 320, 180);
    let mut sensor = SensorParams::imx708_night();
    sensor.pixels_binned = ((4608.0f64 / 320.0).powi(2)).round() as u32;
    let lights = Lights {
        led: LedArray::ceiling_node(cam.position, cam.axis),
        moon: Some(Moon::full_moon_south()),
    };
    let s = Settings {
        samples_per_axis: 3,
        rel_illum: RelIllum::Cos4,
    };
    let moments = episode_moments(&rec);
    let names: Vec<_> = moments.iter().map(|m| m.name).collect();
    assert_eq!(
        names,
        [ASLEEP, STAFF, FALLEN, WALKING_WITH_AID, BED_EDGE, BACK_IN_BED],
        "the night's moments (vigil_optics::moments): {moments:?}"
    );
    let src = vigil_optics::SceneSource::of(&rec);
    let fixed = vigil_optics::static_scene(&src);
    let frames: Vec<_> = moments.iter().map(|m| vigil_optics::frame_at(&rec, m.t).unwrap().1).collect();
    let scenes: Vec<_> = frames.iter().map(|f| vigil_optics::frame_scene(&src, &fixed, f)).collect();
    let jobs: Vec<Job> = scenes
        .iter()
        .map(|scene| Job {
            scene,
            cam: &cam,
            lights: &lights,
            sensor: &sensor,
            settings: &s,
        })
        .collect();
    let batch = g.render_batch(&jobs).expect("gpu batch");
    // Person pixels of the frames with someone in them.
    let mut people_px = 0usize;
    for ((m, frame), (job, gimg)) in moments.iter().zip(&frames).zip(jobs.iter().zip(&batch)) {
        let cpu = render_cpu(job.scene, job.cam, job.lights, job.sensor, job.settings);
        let (sig, range, class) = compare(&cpu, gimg);
        let person = cpu.px.iter().filter(|p| p.class == Class::Person as u8).count();
        let t = m.t;
        eprintln!(
            "t={t:>6.1}s ({}): worst signal rel {sig:.2e}, worst range {range:.2e} m, class mismatches {class}, person px {person}",
            m.name
        );
        if !frame.people.is_empty() {
            people_px += person;
        } else {
            assert_eq!(person, 0, "t={t}: nobody is in the frame, yet {person} person pixels");
        }
        assert_eq!(class, 0, "t={t}: {class} pixels classed differently");
        assert!(sig <= SIGNAL_REL_TOL, "t={t}: signal differs by {sig:e}");
        assert!(range <= RANGE_TOL_M, "t={t}: range differs by {range} m");
        // The batch equals a single render of the same camera, bit for bit.
        let single = g.render(job).expect("gpu single");
        assert!(single.px.iter().zip(&gimg.px).all(|(a, b)| a.signal_e.to_bits() == b.signal_e.to_bits()
            && a.range_m.to_bits() == b.range_m.to_bits()
            && a.class == b.class));
    }
    assert!(people_px > 200, "the frames should show people (rigged meshes): {people_px} px");
}
