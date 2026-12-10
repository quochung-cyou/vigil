//! The robot's camera streams over one recording, for the website
//! (docs/ROBOT_SENSORS.md §3-4), with a provenance `manifest.json`:
//!
//! - the D435 depth video and the carer's silhouette view, at the product's
//!   depth rate while the D435 is on;
//! - the head-camera video, only for frames with the shutter open;
//! - the D435's point cloud (`vigil-pointcloud/1`).
//!
//! Every depth frame is the one the product had: rendered from the
//! recorded state with the same seeds (crate::robot_sensors), and labelled
//! by the product's own depth perception (vigil_robot::depth), with the
//! person picked at the resident position the room node reported (the
//! perception recording). Points are placed with the sensor's simulated
//! pose (truth), which is where it measured from.

use crate::robot_sensors::{depth_index_at, RobotCameras, DEPTH_PERIOD_S, DEPTH_SENSOR_ID};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use vigil_contract::{
    PerceptionRecording, PointCloudFrame, PointCloudManifest, PointRecord, Recording, RobotStreamManifest, RobotVideo, POINT_CLOUD_FORMAT,
    ROBOT_STREAM_FORMAT,
};
use vigil_core::state::{PersonState, Role};
use vigil_robot::mission::{FALL_VIEW_HALF_ANGLE_DEG, FALL_VIEW_RANGE_M, FALL_VIEW_VOTES};
use vigil_optics::depth::DepthFrame;
use vigil_optics::stream::display::ramp;
use vigil_optics::stream::encode::{self, EncodeParams, Transfer};
use vigil_optics::stream::sha256_hex;
use vigil_robot::depth::{analyse, DepthConfig, DepthImage, DepthMount, Label, LABEL_NAMES};

/// Depth colour scale, m: the 424 × 240 mode's Min-Z [DS] to the white-wall limit of the model [D].
pub const DEPTH_RANGE_M: [f32; 2] = [0.105, 4.0];
/// Point-cloud voxel for the web rendition, m [D].
pub const CLOUD_VOXEL_M: f32 = 0.04;

#[derive(Clone, Debug)]
pub struct Options {
    pub recording: PathBuf,
    /// The room node's perception recording (where it saw the resident).
    pub perception: PathBuf,
    pub out: PathBuf,
    pub ffmpeg: PathBuf,
    /// Every n-th depth frame goes into the point cloud.
    pub cloud_every: usize,
    pub head: bool,
    /// Repository root, for the manifest's input paths.
    pub repo: PathBuf,
    pub command: String,
}

/// One gated fall view and the truth at that frame.
#[derive(Clone, Copy, Debug)]
pub struct FallViewScore {
    pub t: f32,
    pub range_m: f32,
    pub person_seen: bool,
    pub on_floor: Option<bool>,
    pub top_m: f32,
    pub truth_on_floor: bool,
}

impl Summary {
    /// The verdict the mission's vote (`FALL_VIEW_VOTES` decisive frames,
    /// ties to the floor) gives on the first response, and the truth then:
    /// (verdict on the floor, frames, truth on the floor at the deciding frame).
    pub fn first_verdict(&self) -> Option<(bool, usize, bool)> {
        let decisive: Vec<&FallViewScore> = self.fall_views.iter().filter(|v| v.on_floor.is_some()).collect();
        let votes = decisive.get(..FALL_VIEW_VOTES)?;
        let floor = votes.iter().filter(|v| v.on_floor == Some(true)).count();
        Some((2 * floor >= votes.len(), votes.len(), votes[votes.len() - 1].truth_on_floor))
    }
}

/// What a run wrote.
#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub depth_frames: usize,
    pub head_frames: usize,
    pub cloud_frames: usize,
    pub cloud_points: usize,
    pub mean_fill: f64,
    pub person_frames: usize,
    /// Every depth frame that passed the mission's fall-view gates during a
    /// response, with the simulator's truth beside it (scoring only).
    pub fall_views: Vec<FallViewScore>,
}

fn rgb_png(path: &Path, w: u32, h: u32, rgb: &[u8]) -> Result<(), String> {
    vigil_optics::outputs::write_png_with(
        path,
        w as usize,
        h as usize,
        png::ColorType::Rgb,
        png::BitDepth::Eight,
        None,
        rgb,
        png::Compression::Fast,
    )
    .map_err(|e| format!("{}: {e}", path.display()))
}

/// Depth colour-coded on `DEPTH_RANGE_M`, no depth black.
pub fn depth_rgb(f: &DepthFrame) -> Vec<u8> {
    let [z0, z1] = DEPTH_RANGE_M;
    f.depth_mm
        .iter()
        .flat_map(|&d| {
            if d == 0 {
                [0, 0, 0]
            } else {
                ramp(((d as f32 / 1000.0 - z0) / (z1 - z0)) as f64)
            }
        })
        .collect()
}

/// The carer's privacy view: the person a warm silhouette, everything else
/// a dim relief by distance, nothing of faces or the room's look.
pub fn silhouette_rgb(f: &DepthFrame, pixels: &[u32], labels: &[u8]) -> Vec<u8> {
    let n = f.depth_mm.len();
    let mut out = vec![0u8; 3 * n];
    let [z0, z1] = DEPTH_RANGE_M;
    for (&p, &l) in pixels.iter().zip(labels) {
        let k = p as usize;
        let near = 1.0 - ((f.depth_mm[k] as f32 / 1000.0 - z0) / (z1 - z0)).clamp(0.0, 1.0);
        let c = match l {
            x if x == Label::Person as u8 => [255, 214, 170],
            x if x == Label::Floor as u8 => [(10.0 + 18.0 * near) as u8, (14.0 + 22.0 * near) as u8, (22.0 + 30.0 * near) as u8],
            x if x == Label::Obstacle as u8 => [(30.0 + 70.0 * near) as u8, (38.0 + 80.0 * near) as u8, (52.0 + 90.0 * near) as u8],
            _ => [6, 8, 12],
        };
        out[3 * k..3 * k + 3].copy_from_slice(&c);
    }
    out
}

/// H.264 of a frame directory: `size` downscales (Lanczos in linear light),
/// `transfer` is the frames' (sRGB for the colour views, gamma 2.2 for the IR camera).
fn encode_dir(ffmpeg: &Path, dir: &Path, frames: usize, fps: u32, enc: Enc, out: &Path) -> Result<(), String> {
    let p = EncodeParams {
        fps,
        crf: enc.crf,
        gop: fps.max(1),
        preset: encode::DEFAULT_PRESET.into(),
        size: enc.size,
        transfer: enc.transfer,
    };
    let mut args = encode::ffmpeg_args(dir, frames, &p, out);
    if let Some(dn) = enc.denoise {
        if let Some(i) = args.iter().position(|a| a == "-vf") {
            args[i + 1] = format!("{dn},{}", args[i + 1]);
        }
    }
    encode::run(ffmpeg, &args).map(|_| ())
}

/// How one stream is encoded.
#[derive(Clone, Copy, Debug)]
struct Enc {
    crf: u32,
    size: Option<(u32, u32)>,
    transfer: Transfer,
    /// An ffmpeg filter applied first, if any.
    denoise: Option<&'static str>,
}

/// The depth and silhouette views, as rendered [D].
const COLOUR: Enc = Enc {
    crf: 20,
    size: None,
    transfer: Transfer::Srgb,
    denoise: None,
};

/// The head camera's web rendition [D]: the sensor's shot and read noise at
/// night gain is what the camera's ISP removes before a video call goes
/// out, so the stream is spatio-temporally denoised (ffmpeg hqdn3d) and
/// downscaled to 960 × 540 in linear light (raw, it is 55 MB for 46 s).
const HEAD_WEB: Enc = Enc {
    crf: 26,
    size: Some((960, 540)),
    transfer: Transfer::Gamma22,
    denoise: Some("hqdn3d=6:4:9:6"),
};

fn sha_file(p: &Path) -> Result<String, String> {
    std::fs::read(p).map(|b| sha256_hex(&b)).map_err(|e| format!("{}: {e}", p.display()))
}

fn repo_rel(repo: &Path, p: &Path) -> String {
    let abs = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let root = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
    abs.strip_prefix(&root).map_or_else(|_| abs.display().to_string(), |r| r.display().to_string())
}

fn git_commit(repo: &Path) -> String {
    std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".into())
}

/// The resident's floor position as the room node last reported it at or before `t`.
fn reported_at(seen: &[(f32, [f32; 2])], t: f32) -> Option<[f32; 2]> {
    let i = seen.partition_point(|(st, _)| *st <= t + 1e-4);
    (i > 0).then(|| seen[i - 1].1)
}

/// A file's JSON text: gunzipped if its name ends in .gz (the home run's
/// per-apartment recordings).
fn json_bytes(path: &Path, bytes: &[u8]) -> Result<Vec<u8>, String> {
    if path.extension().is_some_and(|e| e == "gz") {
        let mut out = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(bytes), &mut out).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(out)
    } else {
        Ok(bytes.to_vec())
    }
}

/// A recording file's JSON and the sha256 of that JSON, however the file is
/// stored: what the site manifests record (vigil-contract `SiteFileEntry`),
/// so the website matches the stream to its recording from the manifest.
fn json_and_sha(path: &Path) -> Result<(Vec<u8>, String), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let json = json_bytes(path, &bytes)?;
    let sha = sha256_hex(&json);
    Ok((json, sha))
}

/// Write the streams of `o.recording` into `o.out`.
pub fn run(o: &Options) -> Result<Summary, String> {
    let (rec_json, rec_sha) = json_and_sha(&o.recording)?;
    let rec: Recording = serde_json::from_slice(&rec_json).map_err(|e| format!("{}: {e}", o.recording.display()))?;
    let (perc_json, perc_sha) = json_and_sha(&o.perception)?;
    let perc: PerceptionRecording = serde_json::from_slice(&perc_json).map_err(|e| format!("{}: {e}", o.perception.display()))?;
    if perc.recording != rec.meta.id {
        return Err(format!("perception is of {:?}, the recording is {:?}", perc.recording, rec.meta.id));
    }
    let seen: Vec<(f32, [f32; 2])> = perc
        .frames
        .iter()
        .filter_map(|f| f.people.iter().find(|p| p.role == Role::Resident).and_then(|p| p.position).map(|pos| (f.t, pos)))
        .collect();
    // Where the room node saw the walking aid (what the mission excludes from the person).
    let aid_seen: Vec<(f32, [f32; 2])> = perc
        .frames
        .iter()
        .filter_map(|f| f.walker.as_ref().and_then(|w| w.position).map(|pos| (f.t, pos)))
        .collect();
    let aid_r = 0.5 * crate::world::AID_SIZE[0].hypot(crate::world::AID_SIZE[1]) + 0.05;
    let cams = RobotCameras::from_recording(&rec)?;
    let id = rec.meta.id.clone();
    let frames_dir = o.out.join("frames");
    for d in ["depth", "silhouette", "head"] {
        std::fs::create_dir_all(frames_dir.join(d)).map_err(|e| e.to_string())?;
    }
    let (mount, cfg) = (DepthMount::default(), DepthConfig::default());
    let mut s = Summary::default();
    let (mut depth_t, mut head_t) = (Vec::new(), Vec::new());
    let mut payload = Vec::new();
    let mut cloud_frames = Vec::new();
    let mut fill_sum = 0.0;
    let (mut dsize, mut hsize) = ((0u32, 0u32), (0u32, 0u32));
    for (fi, frame) in rec.frames.iter().enumerate() {
        if let Some(f) = depth_index_at(frame.t).and_then(|k| cams.depth(frame, k)) {
            let k = f.intrinsics;
            let img = DepthImage {
                width: k.width,
                height: k.height,
                fx: k.fx as f32,
                fy: k.fy as f32,
                cx: k.cx as f32,
                cy: k.cy as f32,
                depth_mm: f.depth_mm.clone(),
            };
            let mut scene = analyse(&img, &mount, &cfg);
            if let Some(pos) = reported_at(&seen, frame.t) {
                // The reported position in the base frame, as the mission computes it.
                let (sy, cy) = (frame.robot.yaw_rad.sin(), frame.robot.yaw_rad.cos());
                let (dx, dy) = (pos[0] - frame.robot.position[0], pos[1] - frame.robot.position[1]);
                let target = [cy * dx + sy * dy, -sy * dx + cy * dy];
                let aid = reported_at(&aid_seen, frame.t).map(|a| {
                    let (ax, ay) = (a[0] - frame.robot.position[0], a[1] - frame.robot.position[1]);
                    [cy * ax + sy * ay, -sy * ax + cy * ay]
                });
                let view = scene.fall_view(
                    target,
                    |p| aid.is_some_and(|a| (p[0] - a[0]).hypot(p[1] - a[1]) <= aid_r),
                    &mount,
                    &cfg,
                );
                if view.person_seen {
                    s.person_frames += 1;
                }
                // Scoring: the mission's fall-view gates during a response, against the truth.
                let (fx, fy) = (target[0] - mount.position[0], target[1] - mount.position[1]);
                let (range, angle) = (fx.hypot(fy), fy.atan2(fx).to_degrees().abs());
                let gated = frame.robot.mode == vigil_contract::RobotMode::Responding
                    && (FALL_VIEW_RANGE_M.0..=FALL_VIEW_RANGE_M.1).contains(&range)
                    && angle <= FALL_VIEW_HALF_ANGLE_DEG;
                if gated {
                    let truth = frame.people.iter().find(|p| p.role == Role::Resident).map(|p| p.truth_state);
                    let on_floor_truth = matches!(truth, Some(PersonState::LyingOnFloor | PersonState::SittingOnFloor));
                    s.fall_views.push(FallViewScore {
                        t: frame.t,
                        range_m: range,
                        person_seen: view.person_seen,
                        on_floor: view.on_floor,
                        top_m: view.top_m,
                        truth_on_floor: on_floor_truth,
                    });
                }
            }
            let n = depth_t.len();
            dsize = (k.width, k.height);
            rgb_png(&frames_dir.join("depth").join(encode::frame_file(n)), k.width, k.height, &depth_rgb(&f))?;
            rgb_png(
                &frames_dir.join("silhouette").join(encode::frame_file(n)),
                k.width,
                k.height,
                &silhouette_rgb(&f, &scene.pixels, &scene.labels),
            )?;
            fill_sum += f.fill_rate();
            if n % o.cloud_every.max(1) == 0 {
                // Valid pixels in the same row-major order as the scene's points.
                let world = f.points();
                let mut vox: HashMap<(i32, i32, i32), ([f64; 3], u32, [u32; 4], u32)> = HashMap::new();
                for ((p, &px), &l) in world.iter().zip(&scene.pixels).zip(&scene.labels) {
                    let key = (
                        (p[0] / CLOUD_VOXEL_M).floor() as i32,
                        (p[1] / CLOUD_VOXEL_M).floor() as i32,
                        (p[2] / CLOUD_VOXEL_M).floor() as i32,
                    );
                    let e = vox.entry(key).or_insert(([0.0; 3], 0, [0; 4], 0));
                    for c in 0..3 {
                        e.0[c] += p[c] as f64;
                    }
                    e.1 += 1;
                    e.2[(l as usize).min(3)] += 1;
                    e.3 += f.ir[px as usize] as u32;
                }
                let mut keys: Vec<_> = vox.keys().copied().collect();
                keys.sort_unstable();
                let offset = (payload.len() / vigil_contract::POINT_RECORD_BYTES) as u32;
                let mut count = 0u32;
                for key in keys {
                    let (sum, c, votes, ir) = vox[&key];
                    let mean = [(sum[0] / c as f64) as f32, (sum[1] / c as f64) as f32, (sum[2] / c as f64) as f32];
                    // The person wins a voxel it is in; otherwise the majority.
                    let class = if votes[Label::Person as usize] > 0 {
                        Label::Person as u8
                    } else {
                        (0..4).max_by_key(|&i| votes[i]).unwrap_or(0) as u8
                    };
                    if let Some(r) = PointRecord::quantise(mean, [0.0; 3], 0.001, class, (ir / c) as u8) {
                        r.encode(&mut payload);
                        count += 1;
                    }
                }
                let a = f.pose.axis;
                cloud_frames.push(PointCloudFrame {
                    t: frame.t,
                    offset,
                    count,
                    sensor_position: [f.pose.position.x as f32, f.pose.position.y as f32, f.pose.position.z as f32],
                    sensor_axis: [a.x as f32, a.y as f32, a.z as f32],
                });
                s.cloud_points += count as usize;
            }
            depth_t.push(frame.t);
        }
        if o.head {
            if let Some(h) = cams.head(frame, fi as u32) {
                let rgb: Vec<u8> = h.pixels.iter().flat_map(|&v| [v, v, v]).collect();
                hsize = (h.width, h.height);
                rgb_png(&frames_dir.join("head").join(encode::frame_file(head_t.len())), h.width, h.height, &rgb)?;
                head_t.push(frame.t);
            }
        }
    }
    s.depth_frames = depth_t.len();
    s.head_frames = head_t.len();
    s.cloud_frames = cloud_frames.len();
    s.mean_fill = fill_sum / s.depth_frames.max(1) as f64;
    let mut outputs: Vec<(String, String)> = Vec::new();
    let mut video = |name: &str, dir: &str, t: &[f32], size: (u32, u32), fps: f32, enc: Enc, description: &str| -> Result<Option<RobotVideo>, String> {
        if t.is_empty() {
            return Ok(None);
        }
        let file = format!("{id}_robot_{name}.mp4");
        let path = o.out.join(&file);
        encode_dir(&o.ffmpeg, &frames_dir.join(dir), t.len(), fps.round() as u32, enc, &path)?;
        let sha = sha_file(&path)?;
        outputs.push((file.clone(), sha.clone()));
        Ok(Some(RobotVideo {
            file,
            sha256: sha,
            width: enc.size.map_or(size.0, |s| s.0),
            height: enc.size.map_or(size.1, |s| s.1),
            fps,
            frame_t: t.to_vec(),
            description: description.into(),
        }))
    };
    let depth_fps = 1.0 / DEPTH_PERIOD_S;
    let depth = video(
        "depth",
        "depth",
        &depth_t,
        dsize,
        depth_fps,
        COLOUR,
        "RealSense D435 depth (measured by the simulated sensor), 424 × 240, near red to far blue over 0.105-4 m; black: no depth",
    )?;
    let silhouette = video(
        "silhouette",
        "silhouette",
        &depth_t,
        dsize,
        depth_fps,
        COLOUR,
        "The carer's default privacy view: the robot's depth perception (vigil-robot) labels the person at the room node's reported position",
    )?;
    let head = video(
        "head",
        "head",
        &head_t,
        hsize,
        rec.meta.frame_rate_hz,
        HEAD_WEB,
        "Head camera (Camera Module 3 Wide NoIR) while the privacy shutter is open, lit only by the D435 projector and the moon (the head has no illuminator); web rendition denoised as an ISP would and scaled to 960 × 540",
    )?;
    // The point cloud.
    let cloud_base = format!("{id}_cloud_{DEPTH_SENSOR_ID}");
    let payload_name = format!("{cloud_base}.bin");
    std::fs::write(o.out.join(&payload_name), &payload).map_err(|e| e.to_string())?;
    let cloud = PointCloudManifest {
        format: POINT_CLOUD_FORMAT.into(),
        sensor_id: DEPTH_SENSOR_ID.into(),
        sensor_part: "Intel RealSense D435".into(),
        source: format!(
            "simulated D435 (vigil-optics depth, 424 × 240), labelled by the robot's depth perception (vigil-robot), every {} depth frame(s), {:.0} mm voxels",
            o.cloud_every.max(1),
            CLOUD_VOXEL_M * 1000.0
        ),
        recording: id.clone(),
        recording_sha256: rec_sha.clone(),
        payload: payload_name.clone(),
        payload_sha256: sha256_hex(&payload),
        payload_bytes: payload.len() as u64,
        unit_m: 0.001,
        origin: [0.0; 3],
        class_names: LABEL_NAMES.iter().map(|s| s.to_string()).collect(),
        intensity: "the left imager's projector return, 8-bit, gamma 2.2 (vigil-optics depth)".into(),
        frames: cloud_frames,
    };
    let problems = vigil_contract::point_cloud_problems(&cloud, &payload);
    if !problems.is_empty() {
        return Err(format!("point cloud: {problems:?}"));
    }
    let cloud_name = format!("{cloud_base}.json");
    std::fs::write(o.out.join(&cloud_name), serde_json::to_vec_pretty(&cloud).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    outputs.push((payload_name, sha256_hex(&payload)));
    outputs.push((cloud_name.clone(), sha_file(&o.out.join(&cloud_name))?));
    let manifest = RobotStreamManifest {
        format: ROBOT_STREAM_FORMAT.into(),
        recording: id.clone(),
        recording_sha256: rec_sha.clone(),
        depth_period_s: DEPTH_PERIOD_S,
        depth_range_m: DEPTH_RANGE_M,
        depth,
        silhouette,
        head,
        cloud: Some(cloud_name),
        notes: vec![
            "Depth noise, invalid pixels and the projector: docs/ROBOT_SENSORS.md (datasheet [DS] and design [D] values).".into(),
            format!("Mean fill rate of the depth frames: {:.3} (measured in the simulation).", s.mean_fill),
            "Point positions use the sensor's simulated pose (truth); the classes are the product's.".into(),
        ],
    };
    let mname = format!("{id}_robot.json");
    std::fs::write(o.out.join(&mname), serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    outputs.push((mname.clone(), sha_file(&o.out.join(&mname))?));
    // Provenance (tools/provenance: generator, commit, inputs, outputs).
    let mut inputs = serde_json::Map::new();
    inputs.insert(repo_rel(&o.repo, &o.recording), rec_sha.into());
    inputs.insert(repo_rel(&o.repo, &o.perception), perc_sha.into());
    let mut outs = serde_json::Map::new();
    for (k, v) in outputs {
        outs.insert(k, v.into());
    }
    let prov = serde_json::json!({
        "generator": o.command,
        "commit": git_commit(&o.repo),
        "inputs": inputs,
        "outputs": outs,
    });
    std::fs::write(o.out.join("manifest.json"), serde_json::to_vec_pretty(&prov).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(s)
}

/// The room node's estimate of the walking aid's position against the true
/// aid, m (scoring only: the recording's objects are the simulator's truth),
/// in the perception frames the robot plans on it: the frame has an
/// estimate and the true aid is at rest (where it was at the recording's
/// frame before, within 1 mm), wherever the robot is (it plans on the
/// estimate everywhere): the estimate minus the true centre, apartment frame.
/// Also the number of frames with an estimate at all. What the route margin
/// covers: the bound the room node states (docs/ROBOT_SENSORS.md, "Walking aid").
pub fn walker_estimate_errors(rec: &Recording, perc: &PerceptionRecording) -> (Vec<[f32; 2]>, usize) {
    let (rest, with_estimate) = walker_at_rest(rec, perc);
    (rest.into_iter().map(|r| r.error).collect(), with_estimate)
}

/// One perception frame with the true aid at rest (where it was at the
/// recording's frame before, within 1 mm): where it truly is, how far the
/// robot is from it, and the estimate minus the truth, m (scoring only).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AidAtRest {
    pub aid: [f32; 2],
    pub robot_m: f32,
    pub error: [f32; 2],
    /// The resident truly getting up beside the aid (`getting_up_beside`):
    /// the condition the care rule decides in.
    pub resident_up_beside: bool,
}

/// How near the aid a resident on the bed edge or standing counts as
/// getting up beside it, m [D: the care rule's 1 m reach].
pub const UP_BESIDE_M: f32 = 1.0;

/// Whether `frame`'s resident is truly on the bed edge or standing within
/// `UP_BESIDE_M` of `aid`: as when the care rule decides whether the aid is
/// in reach (the resident sat up on the bed edge), with the resident's body
/// beside the aid in the ceiling camera's view.
pub fn getting_up_beside(frame: &vigil_contract::WorldFrame, aid: [f32; 2]) -> bool {
    frame.people.iter().any(|p| {
        p.role == Role::Resident
            && matches!(p.truth_state, PersonState::SittingOnBedEdge | PersonState::Standing)
            && (p.position[0] - aid[0]).hypot(p.position[1] - aid[1]) <= UP_BESIDE_M
    })
}

/// Every frame with an estimate and the true aid at rest; also the number
/// of frames with an estimate at all.
pub fn walker_at_rest(rec: &Recording, perc: &PerceptionRecording) -> (Vec<AidAtRest>, usize) {
    let (rest, with_estimate) = walker_at_rest_indexed(rec, perc);
    (rest.into_iter().map(|(_, _, r)| r).collect(), with_estimate)
}

/// `walker_at_rest`'s frames, each with the index of its perception frame
/// and of its recording frame (`vigil_optics::frame_at`).
pub fn walker_at_rest_indexed(rec: &Recording, perc: &PerceptionRecording) -> (Vec<(usize, usize, AidAtRest)>, usize) {
    let mut with_estimate = 0;
    let rest = perc
        .frames
        .iter()
        .enumerate()
        .filter_map(|(k, f)| {
            let est = f.walker.as_ref()?.position?;
            with_estimate += 1;
            let (i, frame) = vigil_optics::frame_at(rec, f.t as f64)?;
            let walker = |fr: &vigil_contract::WorldFrame| fr.objects.iter().find(|o| o.id == "walker").map(|o| o.position);
            let aid = walker(frame)?;
            let before = walker(rec.frames.get(i.checked_sub(1)?)?)?;
            let robot = frame.robot.position;
            ((aid[0] - before[0]).hypot(aid[1] - before[1]) <= 1e-3).then(|| {
                (
                    k,
                    i,
                    AidAtRest {
                        aid,
                        robot_m: (robot[0] - aid[0]).hypot(robot[1] - aid[1]),
                        error: [est[0] - aid[0], est[1] - aid[1]],
                        resident_up_beside: getting_up_beside(frame, aid),
                    },
                )
            })
        })
        .collect();
    (rest, with_estimate)
}

/// The estimate's error vectors (estimate − truth), m, by where the
/// estimate itself lies, as the room node picks its place (vigil-perception
/// `RoomContext::aid_place_at`): the nearest of `places` within `near_m`,
/// else elsewhere (the last bucket). `rest` holds uncorrected estimates, so
/// the place never depends on a correction.
pub fn walker_error_vectors_by_place(rest: &[AidAtRest], places: &[[f32; 2]], near_m: f32) -> Vec<Vec<[f32; 2]>> {
    let mut by = vec![Vec::new(); places.len() + 1];
    for r in rest {
        let est = [r.aid[0] + r.error[0], r.aid[1] + r.error[1]];
        let d = |p: &[f32; 2]| (p[0] - est[0]).hypot(p[1] - est[1]);
        let k = (0..places.len()).filter(|&i| d(&places[i]) <= near_m).min_by(|&a, &b| d(&places[a]).total_cmp(&d(&places[b]))).unwrap_or(places.len());
        by[k].push(r.error);
    }
    by
}

/// The sizes of `walker_error_vectors_by_place`, m.
pub fn walker_errors_by_place(rest: &[AidAtRest], places: &[[f32; 2]], near_m: f32) -> Vec<Vec<f32>> {
    walker_error_vectors_by_place(rest, places, near_m).into_iter().map(|v| v.iter().map(|e| e[0].hypot(e[1])).collect()).collect()
}

/// The mean of error vectors, m (zero for none).
pub fn mean_error(v: &[[f32; 2]]) -> [f32; 2] {
    let n = v.len().max(1) as f32;
    [v.iter().map(|e| e[0]).sum::<f32>() / n, v.iter().map(|e| e[1]).sum::<f32>() / n]
}

/// What is left of each error once `correction` is taken off the estimate, m.
pub fn residuals(v: &[[f32; 2]], correction: [f32; 2]) -> Vec<f32> {
    v.iter().map(|e| (e[0] - correction[0]).hypot(e[1] - correction[1])).collect()
}

/// One "is the aid out of reach?" decision the care rules would make if the
/// resident sat up on the bed edge at `t` (scoring only): the aid's true
/// distance from the stand-up point, and what the room node perceived then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AidDecision {
    pub t: f32,
    pub true_m: f32,
    /// The perceived distance and the bound stated with it (None: no estimate, or no bound).
    pub est_m: Option<f32>,
    pub bound_m: Option<f32>,
}

/// The decisions at `times` (the perception frame at each), the true aid
/// moved by `offset` (as `vigil_reperceive --move-walker` moved it).
pub fn aid_decisions(rec: &Recording, perc: &PerceptionRecording, stand: [f32; 2], offset: [f32; 2], times: &[f32]) -> Vec<AidDecision> {
    times
        .iter()
        .filter_map(|&t| {
            let f = perc.frames.iter().min_by(|a, b| (a.t - t).abs().total_cmp(&(b.t - t).abs()))?;
            let (_, frame) = vigil_optics::frame_at(rec, f.t as f64)?;
            let w = frame.objects.iter().find(|o| o.id == "walker")?.position;
            let true_m = (w[0] + offset[0] - stand[0]).hypot(w[1] + offset[1] - stand[1]);
            let est = f.walker.as_ref().and_then(|w| w.position).map(|p| (p[0] - stand[0]).hypot(p[1] - stand[1]));
            Some(AidDecision { t: f.t, true_m, est_m: est, bound_m: f.walker.as_ref().and_then(|w| w.position_error_m) })
        })
        .collect()
}

/// False alerts (the aid truly within reach, the rule alerting) and misses
/// (truly out of reach, no alert; no estimate is no alert) of `decisions`,
/// with how many were on each side: (in reach, false alerts, out of reach,
/// misses), the rule's bound used (`with_bound`) or not (before robotsens-21).
pub fn aid_decision_score(cfg: &vigil_care::CareConfig, decisions: &[AidDecision], with_bound: bool) -> (usize, usize, usize, usize) {
    let mut s = (0, 0, 0, 0);
    for d in decisions {
        let alert = d.est_m.is_some_and(|e| vigil_care::rules::aid_may_be_out_of_reach(cfg, e, if with_bound { d.bound_m } else { None }));
        if d.true_m > cfg.aid_reach_m {
            s.2 += 1;
            s.3 += usize::from(!alert);
        } else {
            s.0 += 1;
            s.1 += usize::from(alert);
        }
    }
    s
}

/// The care rules' "walking aid out of reach" judged on what the room node
/// perceived against the truth (scoring only): the aid's distance from where
/// the resident stands up at the bed (`stand`, what the perception reports
/// as `aid_distance_m`), decided as the care rule decides it (vigil-care
/// `rules::aid_may_be_out_of_reach`: the distance with its stated bound
/// against `CareConfig::aid_reach_m`), the truth by its true distance.
#[derive(Clone, Debug, PartialEq)]
pub struct AidReachScore {
    /// Frames with an estimate, and those whose out-of-reach call agrees with the truth's.
    pub frames: usize,
    pub agree: usize,
    /// Where the rule decides (vigil-care `alerts_for`): each perceived change
    /// to sitting on the bed edge from lying or sitting in bed, with the
    /// perceived distance and its bound, and the true distance, m (None: no
    /// estimate, or no bound, then).
    pub at_bed_edge: Vec<(f32, Option<f32>, Option<f32>, f32)>,
}

pub fn aid_reach_decisions(rec: &Recording, perc: &PerceptionRecording, stand: [f32; 2], cfg: &vigil_care::CareConfig) -> AidReachScore {
    use vigil_core::state::PersonState as S;
    let true_d = |t: f32| -> Option<f32> {
        let (_, frame) = vigil_optics::frame_at(rec, t as f64)?;
        let w = frame.objects.iter().find(|o| o.id == "walker")?.position;
        Some((w[0] - stand[0]).hypot(w[1] - stand[1]))
    };
    let mut s = AidReachScore { frames: 0, agree: 0, at_bed_edge: Vec::new() };
    let mut last = None;
    for f in &perc.frames {
        let est = f.walker.as_ref().and_then(|w| w.position).map(|w| (w[0] - stand[0]).hypot(w[1] - stand[1]));
        let bound = f.walker.as_ref().and_then(|w| w.position_error_m);
        let Some(t_d) = true_d(f.t) else { continue };
        if let Some(d) = est {
            s.frames += 1;
            s.agree += usize::from(vigil_care::rules::aid_may_be_out_of_reach(cfg, d, bound) == (t_d > cfg.aid_reach_m));
        }
        if f.resident_state == S::SittingOnBedEdge && last.is_some_and(|l| matches!(l, S::LyingInBed | S::SittingInBed)) {
            s.at_bed_edge.push((f.t, est, bound, t_d));
        }
        last = Some(f.resident_state);
    }
    s
}

/// The `q` quantile (0 to 1) of `v`, nearest rank; None when empty.
pub fn quantile(v: &[f32], q: f32) -> Option<f32> {
    let mut s = v.to_vec();
    s.sort_by(f32::total_cmp);
    let n = s.len();
    (n > 0).then(|| s[((q * n as f32).ceil() as usize).clamp(1, n) - 1])
}

/// One perception frame's walker estimate against the true aid (scoring only).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkerTrack {
    pub t: f32,
    pub aid: [f32; 2],
    /// The true aid moved since the recording's frame before (over 1 mm).
    pub moving: bool,
    pub robot_m: f32,
    pub estimate: [f32; 2],
    pub error_m: f32,
    /// The bound the room node stated with it (`position_error_m`).
    pub bound_m: Option<f32>,
}

/// Every perception frame with a walker estimate, against the truth.
pub fn walker_track(rec: &Recording, perc: &PerceptionRecording) -> Vec<WalkerTrack> {
    perc.frames
        .iter()
        .filter_map(|f| {
            let w = f.walker.as_ref()?;
            let est = w.position?;
            let (i, frame) = vigil_optics::frame_at(rec, f.t as f64)?;
            let walker = |fr: &vigil_contract::WorldFrame| fr.objects.iter().find(|o| o.id == "walker").map(|o| o.position);
            let aid = walker(frame)?;
            let before = i.checked_sub(1).and_then(|j| rec.frames.get(j)).and_then(walker).unwrap_or(aid);
            let robot = frame.robot.position;
            Some(WalkerTrack {
                t: f.t,
                aid,
                moving: (aid[0] - before[0]).hypot(aid[1] - before[1]) > 1e-3,
                robot_m: (robot[0] - aid[0]).hypot(robot[1] - aid[1]),
                estimate: est,
                error_m: (est[0] - aid[0]).hypot(est[1] - aid[1]),
                bound_m: w.position_error_m,
            })
        })
        .collect()
}

/// Of the frames that state a bound, how many errors are within it; and
/// how many frames state none.
pub fn bound_coverage(track: &[WalkerTrack]) -> (usize, usize, usize) {
    let stated: Vec<&WalkerTrack> = track.iter().filter(|w| w.bound_m.is_some()).collect();
    let within = stated.iter().filter(|w| w.error_m <= w.bound_m.unwrap_or(f32::NEG_INFINITY)).count();
    (within, stated.len(), track.len() - stated.len())
}

/// Two perception runs over the same camera frames, walker estimate against
/// walker estimate (e.g. one renderer or code version against another).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WalkerDiff {
    /// Frames at the same time in both runs.
    pub frames: usize,
    pub neither: usize,
    /// A walker position in one run only.
    pub one_only: usize,
    pub identical: usize,
    /// How far apart the two positions are where both have one and they differ, m.
    pub apart_m: Vec<f32>,
}

/// Compare the walker positions of two runs, frame by frame (same `t`).
pub fn walker_diff(a: &[(f32, Option<[f32; 2]>)], b: &[(f32, Option<[f32; 2]>)]) -> WalkerDiff {
    let key = |t: f32| (t as f64 * 1000.0).round() as i64;
    let b: std::collections::BTreeMap<i64, Option<[f32; 2]>> = b.iter().map(|(t, p)| (key(*t), *p)).collect();
    let mut d = WalkerDiff::default();
    for (t, pa) in a {
        let Some(pb) = b.get(&key(*t)) else { continue };
        d.frames += 1;
        match (pa, pb) {
            (None, None) => d.neither += 1,
            (Some(x), Some(y)) if x == y => d.identical += 1,
            (Some(x), Some(y)) => d.apart_m.push((x[0] - y[0]).hypot(x[1] - y[1])),
            _ => d.one_only += 1,
        }
    }
    d
}

/// The walker positions of a perception file, by frame time.
pub fn walker_positions(perc: &PerceptionRecording) -> Vec<(f32, Option<[f32; 2]>)> {
    perc.frames.iter().map(|f| (f.t, f.walker.as_ref().and_then(|w| w.position))).collect()
}

/// Read a recording (plain or gzip).
pub fn read_recording(recording: &Path) -> Result<Recording, String> {
    let (json, _) = json_and_sha(recording)?;
    serde_json::from_slice(&json).map_err(|e| format!("{}: {e}", recording.display()))
}

/// Read a perception file (plain or gzip).
pub fn read_perception(perception: &Path) -> Result<PerceptionRecording, String> {
    let (json, _) = json_and_sha(perception)?;
    serde_json::from_slice(&json).map_err(|e| format!("{}: {e}", perception.display()))
}

/// Read a recording and its perception file (plain or gzip) for scoring.
pub fn read_recording_pair(recording: &Path, perception: &Path) -> Result<(Recording, PerceptionRecording), String> {
    let (rec_json, _) = json_and_sha(recording)?;
    let (perc_json, _) = json_and_sha(perception)?;
    let rec = serde_json::from_slice(&rec_json).map_err(|e| format!("{}: {e}", recording.display()))?;
    let perc = serde_json::from_slice(&perc_json).map_err(|e| format!("{}: {e}", perception.display()))?;
    Ok((rec, perc))
}

/// Check a written stream directory: every output's sha256, the videos'
/// frame counts against their `frameT`, and the point cloud against its payload.
pub fn check(dir: &Path, ffmpeg: &Path) -> Result<Vec<String>, String> {
    let read = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    let prov: serde_json::Value = serde_json::from_slice(&read(&dir.join("manifest.json"))?).map_err(|e| e.to_string())?;
    let mut problems = Vec::new();
    let outs = prov["outputs"].as_object().ok_or("manifest.json has no outputs")?;
    let mut robot = None;
    for (name, sha) in outs {
        let b = read(&dir.join(name))?;
        if Some(sha256_hex(&b).as_str()) != sha.as_str() {
            problems.push(format!("{name}: sha256 differs from manifest.json"));
        }
        if name.ends_with("_robot.json") {
            robot = Some(serde_json::from_slice::<RobotStreamManifest>(&b).map_err(|e| format!("{name}: {e}"))?);
        }
    }
    let robot = robot.ok_or("no *_robot.json among the outputs")?;
    for v in [&robot.depth, &robot.silhouette, &robot.head].into_iter().flatten() {
        let n = encode::count_frames(ffmpeg, &dir.join(&v.file))?;
        if n != v.frame_t.len() {
            problems.push(format!("{}: {n} frames, frameT lists {}", v.file, v.frame_t.len()));
        }
    }
    if let Some(c) = &robot.cloud {
        let m: PointCloudManifest = serde_json::from_slice(&read(&dir.join(c))?).map_err(|e| format!("{c}: {e}"))?;
        let payload = read(&dir.join(&m.payload))?;
        problems.extend(vigil_contract::point_cloud_problems(&m, &payload).into_iter().map(|p| format!("{c}: {p}")));
        if m.recording_sha256 != robot.recording_sha256 {
            problems.push(format!("{c}: made from another recording"));
        }
    }
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Within reach an alert is false; out of reach no alert (or no
    /// estimate) is a miss; the bound turns a near call into an alert.
    #[test]
    fn decisions_are_scored_as_false_alerts_and_misses() {
        let cfg = crate::demo_home::care_config("resident-1", true, &crate::apartment::build());
        let d = |true_m: f32, est_m: Option<f32>, bound_m: Option<f32>| AidDecision { t: 0.0, true_m, est_m, bound_m };
        let set = [
            d(0.55, Some(0.74), Some(0.40)), // truly within reach; with the bound it alerts (false)
            d(0.55, Some(0.60), Some(0.20)), // within reach either way
            d(1.20, Some(0.95), Some(0.40)), // truly out; only the bound alerts
            d(1.70, None, None),             // truly out, no estimate: a miss
        ];
        assert_eq!(aid_decision_score(&cfg, &set, true), (2, 1, 2, 1));
        assert_eq!(aid_decision_score(&cfg, &set, false), (2, 0, 2, 2));
    }

    /// A steady offset is the mean error; taking it off leaves the scatter.
    #[test]
    fn the_mean_error_is_taken_off_and_the_scatter_left() {
        let v = [[0.20, -0.05], [0.18, -0.03], [0.16, -0.04]];
        let c = mean_error(&v);
        assert!((c[0] - 0.18).abs() < 1e-6 && (c[1] + 0.04).abs() < 1e-6, "{c:?}");
        let r = residuals(&v, c);
        assert!((r[0] - 0.02f32.hypot(0.01)).abs() < 1e-6 && (r[1] - 0.01f32.hypot(0.0)).abs() < 1e-6 && (r[2] - 0.02).abs() < 1e-6, "{r:?}");
        assert_eq!(mean_error(&[]), [0.0, 0.0]);
    }

    /// Coverage counts errors within the stated bound (the edge counts as
    /// within), and frames that state none apart.
    #[test]
    fn the_stated_bound_covers_what_lies_within_it() {
        let w = |error_m: f32, bound_m: Option<f32>| WalkerTrack { t: 0.0, aid: [0.0; 2], moving: false, robot_m: 2.0, estimate: [0.0; 2], error_m, bound_m };
        let track = [w(0.1, Some(0.2)), w(0.2, Some(0.2)), w(0.3, Some(0.2)), w(0.5, None)];
        assert_eq!(bound_coverage(&track), (2, 3, 1));
    }

    /// Frames are matched by time; each counts once as neither, one only,
    /// identical or apart (by how far); frames in one run only are skipped.
    #[test]
    fn two_runs_walker_estimates_are_compared_frame_by_frame() {
        let a = [(0.0, None), (0.2, Some([1.0, 1.0])), (0.4, Some([2.0, 1.0])), (0.6, Some([1.0, 2.0])), (0.8, None)];
        let b = [(0.0, None), (0.2, Some([1.0, 1.0])), (0.4, Some([2.3, 1.4])), (0.6, None), (1.0, Some([0.0, 0.0]))];
        let d = walker_diff(&a, &b);
        assert_eq!((d.frames, d.neither, d.one_only, d.identical), (4, 1, 1, 1));
        assert_eq!(d.apart_m.len(), 1);
        assert!((d.apart_m[0] - 0.5).abs() < 1e-6, "{:?}", d.apart_m);
    }

    #[test]
    fn reported_position_is_the_latest_at_or_before() {
        let seen = [(1.0, [1.0, 1.0]), (2.0, [2.0, 2.0])];
        assert_eq!(reported_at(&seen, 0.5), None);
        assert_eq!(reported_at(&seen, 1.5), Some([1.0, 1.0]));
        assert_eq!(reported_at(&seen, 2.0), Some([2.0, 2.0]));
    }

    #[test]
    fn the_quantile_is_the_nearest_rank() {
        let v = [0.05, 0.01, 0.04, 0.02, 0.03];
        assert_eq!(quantile(&v, 0.5), Some(0.03));
        assert_eq!(quantile(&v, 0.95), Some(0.05));
        assert_eq!(quantile(&v, 0.0), Some(0.01));
        assert_eq!(quantile(&[], 0.5), None);
    }

    #[test]
    fn a_recording_is_named_by_its_json_however_it_is_stored() {
        let json = br#"{"meta":{"id":"wing_night_apt-3"}}"#;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut gz, json).unwrap();
        let gz = gz.finish().unwrap();
        let plain = json_bytes(Path::new("wing_night_apt-3.json"), json).unwrap();
        let inflated = json_bytes(Path::new("wing_night_apt-3.json.gz"), &gz).unwrap();
        assert_eq!(inflated, plain);
        // The site manifest's sha256 is of the JSON, never of the gzip bytes.
        assert_eq!(sha256_hex(&inflated), sha256_hex(json));
        assert_ne!(sha256_hex(&gz), sha256_hex(json));
    }
}
