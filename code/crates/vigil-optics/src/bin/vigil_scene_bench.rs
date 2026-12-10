//! vigil_scene_bench: what building one frame's scene costs, and whether the
//! people's refitted BVHs change the image.
//!
//!   vigil_scene_bench --recording ../fixtures/recordings/wing_night_apt-1.json.gz
//!       [--frames 20] [--width 320] [--height 180] [--samples 3] [--out-json PATH]
//!   vigil_scene_bench --check        a 2-frame run that must report identical images
//!
//! For evenly spaced frames with someone in them it times, in this process:
//! - skin: posing and skinning every person (vigil-body), no BVH;
//! - scene (refit): `frame_scene`, the people's bind-pose trees refitted;
//! - scene (rebuild): `frame_scene_with(.., Bvh::Rebuild)`, trees built per frame;
//! - render: one CPU capture of each scene at the given size and samples;
//! and compares the two captures pixel for pixel (signal, moon, range, class
//! must be bit-identical). Exits 1 if any pixel differs.
use std::path::PathBuf;
use std::time::Instant;
use vigil_contract::fixtures;
use vigil_optics::camera::RelIllum;
use vigil_optics::people::Bvh;
use vigil_optics::render::{render, Lights, Settings};
use vigil_optics::sensor::SensorParams;
use vigil_optics::sources::LedArray;

struct Args {
    recording: PathBuf,
    frames: usize,
    width: u32,
    height: u32,
    samples: u32,
    out_json: Option<PathBuf>,
}

fn parse() -> Result<Args, String> {
    let mut a = Args {
        recording: fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::APARTMENT_NIGHT),
        frames: 20,
        width: 320,
        height: 180,
        samples: 3,
        out_json: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut v = || it.next().ok_or(format!("{k} needs a value"));
        match k.as_str() {
            "--recording" => a.recording = PathBuf::from(v()?),
            "--frames" => a.frames = v()?.parse().map_err(|e| format!("--frames: {e}"))?,
            "--width" => a.width = v()?.parse().map_err(|e| format!("--width: {e}"))?,
            "--height" => a.height = v()?.parse().map_err(|e| format!("--height: {e}"))?,
            "--samples" => a.samples = v()?.parse().map_err(|e| format!("--samples: {e}"))?,
            "--out-json" => a.out_json = Some(PathBuf::from(v()?)),
            "--check" => {
                a.frames = 2;
                a.width = 160;
                a.height = 90;
                a.samples = 1;
            }
            _ => return Err(format!("unknown argument {k}")),
        }
    }
    Ok(a)
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn stats(v: &mut [f64]) -> (f64, f64) {
    v.sort_by(f64::total_cmp);
    let q = |p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
    (q(0.5), q(0.95))
}

fn main() {
    let a = parse().unwrap_or_else(|e| {
        eprintln!("vigil_scene_bench: {e}");
        std::process::exit(2)
    });
    let rec = fixtures::read_recording(&a.recording).unwrap_or_else(|e| panic!("{e}"));
    let spec = vigil_optics::ceiling_camera_spec(&rec.sensors).expect("ceiling camera");
    let cam = vigil_optics::ceiling_camera(spec, a.width, a.height);
    let lights = Lights {
        led: LedArray::ceiling_node(cam.position, cam.axis),
        moon: None,
    };
    let settings = Settings {
        samples_per_axis: a.samples,
        rel_illum: RelIllum::Cos4,
    };
    let sensor = SensorParams::imx708_night();
    let fixed = vigil_optics::static_scene(&vigil_optics::SceneSource::of(&rec));
    let with_people: Vec<_> = rec.frames.iter().filter(|f| !f.people.is_empty()).collect();
    assert!(!with_people.is_empty(), "no frame has anyone in it");
    let n = a.frames.min(with_people.len()).max(1);
    let last = with_people.len() - 1;
    let picks: Vec<_> = (0..n)
        .map(|k| with_people[if n == 1 { 0 } else { k * last / (n - 1) }])
        .collect();

    // Warm-up: loads the humans and builds the trees once (not timed).
    let _ = vigil_optics::frame_scene(&vigil_optics::SceneSource::of(&rec), &fixed, picks[0]);

    let (mut skin, mut refit, mut rebuild, mut r_refit, mut r_rebuild) = (vec![], vec![], vec![], vec![], vec![]);
    let mut differing = 0usize;
    for frame in &picks {
        let t = Instant::now();
        for p in &frame.people {
            let body = vigil_body::body_of(p);
            let posed = vigil_body::evaluate(vigil_body::library(), vigil_body::rig::Lod::Lod0, p, &body).expect("pose");
            for i in 0..posed.figure.asset.parts.len() {
                std::hint::black_box(posed.skin_part(i));
            }
        }
        skin.push(ms(t));
        let t = Instant::now();
        let s_refit = vigil_optics::frame_scene(&vigil_optics::SceneSource::of(&rec), &fixed, frame);
        refit.push(ms(t));
        let t = Instant::now();
        let s_rebuild = vigil_optics::frame_scene_with(&vigil_optics::SceneSource::of(&rec), &fixed, frame, Bvh::Rebuild);
        rebuild.push(ms(t));
        let t = Instant::now();
        let img_a = render(&s_refit, &cam, &lights, &sensor, &settings);
        r_refit.push(ms(t));
        let t = Instant::now();
        let img_b = render(&s_rebuild, &cam, &lights, &sensor, &settings);
        r_rebuild.push(ms(t));
        differing += img_a
            .px
            .iter()
            .zip(&img_b.px)
            .filter(|(p, q)| {
                p.signal_e.to_bits() != q.signal_e.to_bits()
                    || p.moon_e.to_bits() != q.moon_e.to_bits()
                    || p.range_m.to_bits() != q.range_m.to_bits()
                    || p.class != q.class
            })
            .count();
    }
    let (skin_p50, skin_p95) = stats(&mut skin);
    let (refit_p50, refit_p95) = stats(&mut refit);
    let (rebuild_p50, rebuild_p95) = stats(&mut rebuild);
    let (rr_p50, _) = stats(&mut r_refit);
    let (rb_p50, _) = stats(&mut r_rebuild);
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let load1 = load.split_whitespace().next().unwrap_or("?").to_string();
    println!("vigil_scene_bench: {} frames with people, {}x{} x {}^2 samples, load {load1}", picks.len(), a.width, a.height, a.samples);
    println!("  skin only          p50 {skin_p50:8.2} ms   p95 {skin_p95:8.2} ms");
    println!("  frame_scene refit  p50 {refit_p50:8.2} ms   p95 {refit_p95:8.2} ms");
    println!("  frame_scene rebuild p50 {rebuild_p50:7.2} ms   p95 {rebuild_p95:8.2} ms");
    println!("  CPU render refit   p50 {rr_p50:8.2} ms;  rebuild p50 {rb_p50:8.2} ms");
    println!("  pixels differing between the two captures: {differing}");
    if let Some(path) = a.out_json {
        let j = serde_json::json!({
            "tool": "vigil_scene_bench",
            "recording": a.recording.display().to_string(),
            "frames": picks.len(),
            "width": a.width, "height": a.height, "samplesPerAxis": a.samples,
            "load1": load1,
            "skinMs": {"p50": skin_p50, "p95": skin_p95},
            "frameSceneRefitMs": {"p50": refit_p50, "p95": refit_p95},
            "frameSceneRebuildMs": {"p50": rebuild_p50, "p95": rebuild_p95},
            "cpuRenderRefitMsP50": rr_p50,
            "cpuRenderRebuildMsP50": rb_p50,
            "pixelsDiffering": differing,
        });
        std::fs::write(&path, serde_json::to_string_pretty(&j).unwrap() + "\n").unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }
    if differing > 0 {
        std::process::exit(1);
    }
}
