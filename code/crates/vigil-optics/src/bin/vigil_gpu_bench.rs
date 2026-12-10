//! Measure the IR renderer on the CPU reference and on the GPU backend, on a
//! recording's frames, and check that both agree.
//!
//!   vigil_gpu_bench [--recording FILE] [--frames N] [--batch K] [--stream]
//!                   [--out FILE.json]
//!       (FILE: plain or gzip JSON; default apartment 1's night,
//!       fixtures/recordings/wing_night_apt-1.json.gz)
//!   vigil_gpu_bench --check      quick parity self-test (one frame)
//!
//! Captures are the room node's (320 × 180, 3 × 3 samples, cos⁴, LEDs and
//! moonlight). Reported:
//! - CPU: ms per capture with every core (rayon) and on one core;
//! - GPU: ms per capture rendered alone, and per capture in a batch of K
//!   different frames (K apartments in one dispatch), with the scene
//!   flattening and readback included;
//! - frame_scene: the CPU time to build a frame's scene (people skinned and
//!   their BVHs built), which every capture needs on either backend;
//! - the GPU buffers this process holds (ray cache and scratch), peak;
//! - with --stream, one 2304 × 1296 × 2 × 2 stream frame on each backend;
//! - a full night: 12 h at 5 Hz for 8 apartments, from the batched figure.
//! Parity: the worst relative signal error, worst range error and class
//! mismatches over the frames (render.wgsl explains the tolerance).

use std::path::PathBuf;
use std::time::Instant;
use vigil_contract::{fixtures, Recording};
use vigil_optics::camera::{Fisheye, RelIllum};
use vigil_optics::gpu::{self, Job};
use vigil_optics::render::{render_cpu, Image, Lights, Settings};
use vigil_optics::scene::Scene;
use vigil_optics::sensor::SensorParams;
use vigil_optics::sources::{LedArray, Moon};

const SIGNAL_REL_TOL: f64 = 1e-5;
const RANGE_TOL_M: f64 = 1e-5;

struct Args {
    recording: PathBuf,
    frames: usize,
    batch: usize,
    stream: bool,
    out: Option<PathBuf>,
    check: bool,
}

fn parse() -> Result<Args, String> {
    let mut a = Args {
        recording: fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::APARTMENT_NIGHT),
        frames: 24,
        batch: 8,
        stream: false,
        out: None,
        check: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut val = || it.next().ok_or_else(|| format!("{k} needs a value"));
        match k.as_str() {
            "--recording" => a.recording = PathBuf::from(val()?),
            "--frames" => a.frames = val()?.parse().map_err(|e| format!("--frames: {e}"))?,
            "--batch" => a.batch = val()?.parse().map_err(|e| format!("--batch: {e}"))?,
            "--out" => a.out = Some(PathBuf::from(val()?)),
            "--stream" => a.stream = true,
            "--check" => a.check = true,
            "-h" | "--help" => {
                println!("see the doc comment at the top of vigil_gpu_bench.rs");
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if a.frames == 0 || a.batch == 0 {
        return Err("--frames and --batch must be at least 1".into());
    }
    Ok(a)
}

/// (worst relative signal error, worst range error m, class mismatches).
fn compare(cpu: &Image, gpu: &Image) -> (f64, f64, usize) {
    let (mut sig, mut range, mut class) = (0f64, 0f64, 0usize);
    for (a, b) in cpu.px.iter().zip(&gpu.px) {
        class += (a.class != b.class) as usize;
        range = range.max((a.range_m as f64 - b.range_m as f64).abs());
        for (x, y) in [(a.signal_e as f64, b.signal_e as f64), (a.moon_e as f64, b.moon_e as f64)] {
            if x != 0.0 || y != 0.0 {
                sig = sig.max((x - y).abs() / x.abs().max(y.abs()));
            }
        }
    }
    (sig, range, class)
}

struct Rig {
    cam: Fisheye,
    sensor: SensorParams,
    lights: Lights,
    settings: Settings,
}

fn room_node(rec: &Recording, width: u32, height: u32, samples: u32) -> Result<Rig, String> {
    let spec = vigil_optics::ceiling_camera_spec(&rec.sensors)?;
    let cam = vigil_optics::ceiling_camera(spec, width, height);
    let mut sensor = SensorParams::imx708_night();
    let k = vigil_optics::camera::NATIVE_SIZE_PX[0] as f64 / width as f64;
    sensor.pixels_binned = (k * k).round() as u32;
    Ok(Rig {
        lights: Lights {
            led: LedArray::ceiling_node(cam.position, cam.axis),
            moon: Some(Moon::full_moon_south()),
        },
        cam,
        sensor,
        settings: Settings {
            samples_per_axis: samples,
            rel_illum: RelIllum::Cos4,
        },
    })
}

fn job<'a>(scene: &'a Scene, r: &'a Rig) -> Job<'a> {
    Job {
        scene,
        cam: &r.cam,
        lights: &r.lights,
        sensor: &r.sensor,
        settings: &r.settings,
    }
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn run() -> Result<(), String> {
    let a = parse()?;
    let rec = fixtures::read_recording(&a.recording).map_err(|e| e.to_string())?;
    let g = gpu::context()?;
    let rig = room_node(&rec, 320, 180, 3)?;
    let fixed = vigil_optics::static_scene(&vigil_optics::SceneSource::of(&rec));
    let span = rec.frames.last().map_or(0.0, |f| f.t as f64);
    let n_frames = if a.check { 1 } else { a.frames };
    let times: Vec<f64> = (0..n_frames).map(|i| span * (i as f64 + 0.5) / n_frames as f64).collect();

    let t = Instant::now();
    let scenes: Vec<Scene> = times
        .iter()
        .map(|&t| vigil_optics::frame_scene(&vigil_optics::SceneSource::of(&rec), &fixed, vigil_optics::frame_at(&rec, t).expect("frames").1))
        .collect();
    let scene_ms = ms(t) / scenes.len() as f64;

    // CPU reference, every core.
    let t = Instant::now();
    let cpu: Vec<Image> = scenes
        .iter()
        .map(|s| render_cpu(s, &rig.cam, &rig.lights, &rig.sensor, &rig.settings))
        .collect();
    let cpu_ms = ms(t) / scenes.len() as f64;
    // One core, on a few frames.
    let one = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .map_err(|e| format!("rayon: {e}"))?;
    let k1 = scenes.len().min(3);
    let t = Instant::now();
    one.install(|| {
        for s in &scenes[..k1] {
            render_cpu(s, &rig.cam, &rig.lights, &rig.sensor, &rig.settings);
        }
    });
    let cpu_core_ms = ms(t) / k1 as f64;

    // Per capture: where the GPU path's time goes, from the backend's stats.
    let split = |a: &gpu::Stats, b: &gpu::Stats, n: usize| {
        let per = |x: f64, y: f64| (y - x) * 1e3 / n as f64;
        serde_json::json!({
            "flattenMs": per(a.flatten_s, b.flatten_s),
            "prepMs": per(a.prep_s, b.prep_s),
            "waitMs": per(a.wait_s, b.wait_s),
            "kernelMs": per(a.kernel_s, b.kernel_s),
        })
    };
    // GPU, one capture per call (first call warms the pipeline and the ray cache).
    g.render(&job(&scenes[0], &rig))?;
    let s0 = g.stats();
    let t = Instant::now();
    let single: Vec<Image> = scenes
        .iter()
        .map(|s| g.render(&job(s, &rig)))
        .collect::<Result<_, _>>()?;
    let gpu_single_ms = ms(t) / scenes.len() as f64;
    let s1 = g.stats();

    // GPU, K different frames per dispatch.
    let k = a.batch.min(scenes.len().max(1));
    let mut batched = Vec::new();
    let t = Instant::now();
    let mut batches = 0usize;
    for chunk in scenes.chunks(k) {
        let jobs: Vec<Job> = chunk.iter().map(|s| job(s, &rig)).collect();
        batched.extend(g.render_batch(&jobs)?);
        batches += 1;
    }
    let gpu_batch_ms = ms(t) / scenes.len() as f64;
    let s2 = g.stats();
    let single_split = split(&s0, &s1, scenes.len());
    let batch_split = split(&s1, &s2, scenes.len());

    let (mut sig, mut range, mut class) = (0f64, 0f64, 0usize);
    for ((c, s), b) in cpu.iter().zip(&single).zip(&batched) {
        for img in [s, b] {
            let (x, y, z) = compare(c, img);
            sig = sig.max(x);
            range = range.max(y);
            class += z;
        }
    }
    let parity_ok = class == 0 && sig <= SIGNAL_REL_TOL && range <= RANGE_TOL_M;

    let mut stream = serde_json::Value::Null;
    if a.stream && !a.check {
        let r = room_node(&rec, 2304, 1296, 2)?;
        let s = &scenes[scenes.len() / 2];
        let t = Instant::now();
        let c = render_cpu(s, &r.cam, &r.lights, &r.sensor, &r.settings);
        let cpu_stream_ms = ms(t);
        g.render(&job(s, &r))?; // rays upload once per camera
        let t = Instant::now();
        let gi = g.render(&job(s, &r))?;
        let gpu_stream_ms = ms(t);
        let (x, y, z) = compare(&c, &gi);
        stream = serde_json::json!({
            "size": [2304, 1296], "samplesPerAxis": 2,
            "cpuMsPerFrame": cpu_stream_ms, "gpuMsPerFrame": gpu_stream_ms,
            "parity": {"worstSignalRel": x, "worstRangeM": y, "classMismatches": z},
            "frames4200": {"cpuHours": cpu_stream_ms * 4200.0 / 3.6e6, "gpuMinutes": gpu_stream_ms * 4200.0 / 6e4},
        });
    }

    let stats = g.stats();
    // A full night for the wing: 12 h at the room node's 5 Hz, 8 apartments.
    let captures = 12.0 * 3600.0 * 5.0 * 8.0;
    let report = serde_json::json!({
        "recording": a.recording.display().to_string(),
        "device": g.info(),
        "capture": {"size": [320, 180], "samplesPerAxis": 3, "relIllum": "cos4", "moon": true},
        "frames": scenes.len(),
        "frameSceneMs": scene_ms,
        "cpu": {"msPerCapture": cpu_ms, "threads": rayon::current_num_threads(), "coreMsPerCapture": cpu_core_ms},
        "gpu": {
            "msPerCaptureSingle": gpu_single_ms,
            "msPerCaptureBatched": gpu_batch_ms,
            "perCaptureSingle": single_split,
            "perCaptureBatched": batch_split,
            "batchSize": k,
            "batches": batches,
            "stats": stats,
        },
        "fractionOfRealTimeAt5Hz": {
            "cpuAllCores": cpu_ms * 5.0 / 1e3,
            "cpuOneCore": cpu_core_ms * 5.0 / 1e3,
            "gpuBatched": gpu_batch_ms * 5.0 / 1e3,
            "frameScene": scene_ms * 5.0 / 1e3,
        },
        "wingNight8x12h": {
            "captures": captures,
            "cpuAllCoresHours": cpu_ms * captures / 3.6e6,
            "cpuCoreHours": cpu_core_ms * captures / 3.6e6,
            "gpuHours": gpu_batch_ms * captures / 3.6e6,
            "frameSceneHours": scene_ms * captures / 3.6e6,
        },
        "parity": {"worstSignalRel": sig, "worstRangeM": range, "classMismatches": class,
                   "tolerance": {"signalRel": SIGNAL_REL_TOL, "rangeM": RANGE_TOL_M}, "ok": parity_ok},
        "stream": stream,
    });
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    match &a.out {
        Some(p) => std::fs::write(p, &text).map_err(|e| format!("{}: {e}", p.display()))?,
        None => println!("{text}"),
    }
    if !parity_ok {
        return Err(format!("GPU and CPU disagree: signal {sig:e}, range {range} m, {class} class mismatches"));
    }
    if a.check {
        eprintln!("check: OK ({} on {}; signal {sig:.1e}, range {range:.1e} m)", g.info().name, g.info().backend);
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("vigil_gpu_bench: {e}");
        std::process::exit(1);
    }
}
