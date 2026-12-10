//! The room node's measured point cloud for a recording, as `vigil-pointcloud/1`.
//!
//! vigil_ceiling_cloud --recording ../fixtures/recordings/wing_night_apt-1.json.gz
//!   --model ../perception/models-v2/vigilnet_int8.onnx --out DIR [--name ceiling_cloud]
//!   [--seed 3] [--rate 5] [--classes all|people|room] [--from 0] [--to 1e9]
//! vigil_ceiling_cloud --check DIR/NAME.json
//!
//! For each camera frame (every 1/rate s of the recording's frames) the
//! ceiling camera is rendered from the recorded world frame (vigil-world's
//! CeilingCamera: radiometric IR, noise, 10-bit ADC, 8-bit output; seed and
//! frame index as the world's room node uses them, so with the world's
//! seed the pixels are the node's), the product perceiver runs the v2 model
//! once (`Perceiver::perceive_with_cloud`), and the cloud is every visible
//! surface cell back-projected through the installation calibration
//! (vigil_perception::cloud). Nothing is taken from the recording but the
//! world the camera looks at. `--classes people` keeps person points,
//! `room` everything but people, `all` every point. The recording is plain
//! or gzip JSON; the cloud names it by the sha256 of its JSON.

use std::path::{Path, PathBuf};
use vigil_contract::{fixtures, Recording};
use vigil_perception::spec::SEG_PERSON;
use vigil_perception::{room_exits, IrFrame, Perceiver, RoomContext};
use vigil_perception_lab::cloud_file::{check, sha256_hex, CloudFile};
use vigil_world::camera_node::{CeilingCamera, Variation};

struct Args {
    recording: PathBuf,
    model: PathBuf,
    out: PathBuf,
    name: String,
    seed: u64,
    rate_hz: f32,
    classes: String,
    from_s: f32,
    to_s: f32,
    check: Option<PathBuf>,
}

fn parse() -> Result<Args, String> {
    let mut a = Args {
        recording: Path::new("..").join(fixtures::APARTMENT_NIGHT),
        model: "../perception/models-v2/vigilnet_int8.onnx".into(),
        out: PathBuf::new(),
        name: "ceiling_cloud".into(),
        seed: 3,
        rate_hz: 5.0,
        classes: "all".into(),
        from_s: 0.0,
        to_s: f32::INFINITY,
        check: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut val = || it.next().ok_or(format!("{k} needs a value"));
        match k.as_str() {
            "--recording" => a.recording = val()?.into(),
            "--model" => a.model = val()?.into(),
            "--out" => a.out = val()?.into(),
            "--name" => a.name = val()?,
            "--seed" => a.seed = val()?.parse().map_err(|e| format!("--seed: {e}"))?,
            "--rate" => a.rate_hz = val()?.parse().map_err(|e| format!("--rate: {e}"))?,
            "--classes" => a.classes = val()?,
            "--from" => a.from_s = val()?.parse().map_err(|e| format!("--from: {e}"))?,
            "--to" => a.to_s = val()?.parse().map_err(|e| format!("--to: {e}"))?,
            "--check" => a.check = Some(val()?.into()),
            "-h" | "--help" => return Err("see the header of vigil_ceiling_cloud.rs".into()),
            o => return Err(format!("unknown argument {o}")),
        }
    }
    Ok(a)
}

fn main() -> Result<(), String> {
    let a = parse()?;
    if let Some(m) = &a.check {
        let man = check(m)?;
        let points: u32 = man.frames.iter().map(|f| f.count).sum();
        println!("{}: OK ({} frames, {points} points)", m.display(), man.frames.len());
        return Ok(());
    }
    if a.out.as_os_str().is_empty() {
        return Err("--out DIR".into());
    }
    let keep: fn(u8) -> bool = match a.classes.as_str() {
        "all" => |_| true,
        "people" => |c| c as usize == SEG_PERSON,
        "room" => |c| c as usize != SEG_PERSON,
        o => return Err(format!("--classes {o}: use all, people or room")),
    };
    let bytes = fixtures::read_json_bytes(&a.recording).map_err(|e| e.to_string())?;
    let rec: Recording = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", a.recording.display()))?;
    let places = vigil_world::apartment::build().places;
    let cam = CeilingCamera::new(&rec.layout, &rec.robot, &rec.sensors, a.seed, Variation::default())?;
    let room = RoomContext::from_layout(&rec.layout, places.standing_at_bed, places.mattress_m);
    let mut p = Perceiver::load(&a.model, cam.calibration(), room)?;
    p.set_exits(room_exits(&rec.layout, places.standing_at_bed));
    if !p.model().has_depth() {
        return Err(format!("{}: no depth head (a v1 model); the cloud needs VigilNet v2", a.model.display()));
    }
    let cal = *p.calibration();
    let mut file = CloudFile::new(
        &cam.spec.id,
        &cam.spec.part,
        &format!(
            "measured: VigilNet v2 depth and segmentation ({}) on the room node's IR frames, back-projected through the installation calibration (vigil_perception::cloud)",
            a.model.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        ),
        &rec.meta.id,
        &sha256_hex(&bytes),
        [0.0, 0.0, 0.0],
        p.model().classes().iter().map(|s| s.to_string()).collect(),
    );
    let dt = 1.0 / a.rate_hz;
    let mut next_t = 0.0f32;
    let mut index = 0u32;
    let mut frames = 0;
    for f in &rec.frames {
        if f.t + 1e-4 < next_t {
            continue;
        }
        next_t += dt;
        // The node's frame counter advances on every capture, kept or not.
        let i = index;
        index += 1;
        if f.t < a.from_s || f.t > a.to_s {
            continue;
        }
        let cap = cam.capture(f, i);
        let (_, points) = p.perceive_with_cloud(&IrFrame { t: f.t, pixels: &cap.pixels }, keep)?;
        let pos = [cal.position[0] as f32, cal.position[1] as f32, cal.position[2] as f32];
        let axis = [cal.axis[0] as f32, cal.axis[1] as f32, cal.axis[2] as f32];
        file.push(f.t, &points, pos, axis);
        frames += 1;
        if frames % 100 == 0 {
            eprint!("\r{frames} frames (t = {:.1} s)", f.t);
        }
    }
    let path = file.write(&a.out, &a.name)?;
    let man = check(&path)?;
    let points: u32 = man.frames.iter().map(|f| f.count).sum();
    eprintln!();
    println!("wrote {} ({} frames, {points} points, {} bytes)", path.display(), man.frames.len(), man.payload_bytes);
    Ok(())
}
