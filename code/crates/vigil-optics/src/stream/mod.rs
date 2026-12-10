//! The ceiling camera as video clips of a recording: the windows the site
//! may show (`clips`: around each recorded alarm episode, an explicit hero
//! window, or the whole recording), every chosen channel rendered at a fixed
//! frame rate with the same physics, metering and noise as the stills, then
//! encoded as H.264 at the lowest bitrate that keeps a measured quality
//! (`encode::encode_at_quality`, VMAF against the lossless frames), with a
//! manifest (stream.json, `vigil-stream/2`) the website plays in sync with
//! the recording. vigil-optics stays the one source of what the camera sees.

pub mod clips;
pub mod display;
pub mod encode;
pub mod manifest;
pub mod schedule;
pub mod source;
pub mod spot;

use crate::camera::RelIllum;
use crate::outputs;
use crate::render::{self, Image, Lights, Settings};
use crate::scene::Class;
use crate::sensor::{self, Exposure, Metering, SensorParams};
use crate::sources::{LedArray, Moon};
use manifest::{Clip, Display, Encoder, QualityRule, StreamManifest, Video, CHANNELS};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
use vigil_contract::Recording;

/// Default stream rate, frames/s: the product camera rate (docs/PLAN.md §4.5:
/// 100 ms frame period at 10 fps; G8: 10 fps unless gait timing needs 20).
pub const DEFAULT_FPS: u32 = 10;
/// Default width: 2304 × 1296, the native 4608 × 2592 readout summed 2 × 2
/// (at least the plan's 1920 px sensor-head output, docs/PLAN.md §4.4).
pub const DEFAULT_WIDTH: u32 = 2304;
/// Samples per pixel per axis when not given: one ray per native pixel (=
/// the binning), the same sampling as the stills. Anti-aliasing only: a
/// pixel's signal is the mean over its samples times its area, so the level
/// does not depend on the count.
pub fn default_samples(binning: u32) -> u32 {
    binning
}

/// Default scratch directory for the PNG frame sequences: the workspace's
/// target/ (per repository, gitignored), not the shared system temp.
pub fn default_frames_dir() -> PathBuf {
    PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/vigil-render-stream"
    ))
}
/// Depth colour range is rounded up to this step, m.
const DEPTH_STEP_M: f64 = 0.5;

/// Default video sizes (what the website plays; StreamOptions::ir_size and
/// display_size choose others): IR at 1280 × 720 and the display
/// channels at 960 × 540, 16:9 like the sensor, Lanczos-downscaled in linear
/// light from the rendered frames, as a camera product's dashboard stream.
pub const WEB_IR_SIZE: (u32, u32) = (1280, 720);
pub const WEB_DISPLAY_SIZE: (u32, u32) = (960, 540);

/// Transfer function of a channel's frames (IR: the 2.2 tone map; the rest: sRGB palettes).
pub fn transfer(channel: &str) -> encode::Transfer {
    if channel == "ir" {
        encode::Transfer::Gamma22
    } else {
        encode::Transfer::Srgb
    }
}

/// Default quality threshold, mean VMAF (`manifest::QualityRule`) [D]: the
/// knee of the curve measured for the night IR stream at 1280 × 720 (30 s
/// of night_bed_exit, x264 slow): CRF 24 → 95.3 at 4.34 MB, 28 → 93.4 at
/// 0.91 MB, 32 → 90.6 at 0.48 MB, 36 → 85.7, 40 → 77.4. Above 93 every
/// point costs about 2.4× in bytes; below it every CRF step loses ≥ 2.8
/// points for less than 2× in bytes.
pub const DEFAULT_VMAF: f64 = 93.0;
/// CRF range searched.
pub const CRF_RANGE: [u32; 2] = [18, 45];

pub struct StreamOptions {
    pub fps: u32,
    pub width: u32,
    pub samples_per_axis: u32,
    pub seed: u64,
    pub moon: bool,
    pub rel_illum: RelIllum,
    pub metering: Metering,
    /// What to publish (`clips`).
    pub clips: Vec<clips::ClipSpec>,
    /// Video sizes: IR, and the display channels (`WEB_IR_SIZE`, `WEB_DISPLAY_SIZE` by default).
    pub ir_size: (u32, u32),
    pub display_size: (u32, u32),
    /// Least mean VMAF of every video (`DEFAULT_VMAF`).
    pub vmaf_threshold: f64,
    /// Scratch directory for the PNG frame sequences (one subdirectory per
    /// channel, frames named by their index on the recording's grid).
    pub frames_dir: PathBuf,
    /// Output directory: <clip>/<channel>.mp4 and stream.json.
    pub out: PathBuf,
    pub ffmpeg: PathBuf,
    /// x264 preset for every video.
    pub preset: String,
    /// Encode frames already rendered into `frames_dir` (checked against
    /// these options) instead of rendering them again.
    pub encode_only: bool,
    /// sha256 (hex) of the recording file being rendered (`sha256_hex`).
    pub recording_sha256: String,
}

/// sha256 of `bytes`, lower-case hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Path of the pinned copy of a recording in `frames_dir`: the frames show
/// exactly this file, whatever later happens to the recording on disk.
pub fn pinned_recording_path(frames_dir: &Path, sha256: &str) -> PathBuf {
    frames_dir.join(format!("recording.{sha256}.json"))
}

/// What a rendered frame directory holds, written next to the frames so an
/// encode-only run can check they match the requested stream. `frames` is
/// the length of the recording's frame grid (the files are named by grid
/// index; only the frames some clip needs are rendered).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FramesMeta {
    pub fps: u32,
    pub width: u32,
    pub samples_per_axis: u32,
    pub seed: u64,
    pub frames: usize,
    pub render_s: f64,
    /// The renderer backend that made the frames (`backend::Backend::name`):
    /// an encode-only run states the frames' backend, not its own.
    pub backend: String,
    /// sha256 of the recording the frames show.
    pub recording_sha256: String,
}

impl FramesMeta {
    const FILE: &'static str = "render.json";

    /// The frames' description, `frames_dir/render.json`.
    fn load(frames_dir: &Path) -> Result<FramesMeta, String> {
        let own = frames_dir.join(Self::FILE);
        let text = std::fs::read_to_string(&own).map_err(|_| format!("no {}: render the frames first", own.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", own.display()))
    }

    /// Write `frames_dir/render.json`.
    fn save(&self, frames_dir: &Path) -> Result<(), String> {
        let path = frames_dir.join(Self::FILE);
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&path, json + "\n").map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Problems making these frames unusable for options `o` on a grid of `frames`.
    fn mismatch(&self, o: &StreamOptions, frames: usize) -> Option<String> {
        if self.recording_sha256 != o.recording_sha256 {
            return Some(format!(
                "frames show recording sha256 {:?}, not the given recording's {}",
                self.recording_sha256, o.recording_sha256
            ));
        }
        let want = (o.fps, o.width, o.samples_per_axis, o.seed, frames);
        let have = (self.fps, self.width, self.samples_per_axis, self.seed, self.frames);
        (want != have).then(|| {
            format!("frames were rendered with (fps, width, samples, seed, grid) = {have:?}, not {want:?}")
        })
    }
}

/// Everything fixed for the stream: camera, sensor, lights, static scene.
struct Rig {
    cam: crate::camera::Fisheye,
    sensor: SensorParams,
    lights: Lights,
    settings: Settings,
    fixed: crate::scene::Scene,
}

impl Rig {
    fn new(
        rec: &Recording,
        o: &StreamOptions,
        binning: u32,
        w: u32,
        h: u32,
    ) -> Result<Rig, String> {
        let spec = crate::ceiling_camera_spec(&rec.sensors)?;
        let cam = crate::ceiling_camera(spec, w, h);
        let mut sensor = SensorParams::imx708_night();
        // The output pixel sums binning² native pixels: read noise, full well
        // and dark current scale with it (pixel area follows the width).
        sensor.pixels_binned = binning * binning;
        let lights = Lights {
            led: LedArray::ceiling_node(cam.position, cam.axis),
            moon: o.moon.then(Moon::full_moon_south),
        };
        let settings = Settings {
            samples_per_axis: o.samples_per_axis,
            rel_illum: o.rel_illum,
        };
        Ok(Rig {
            cam,
            sensor,
            lights,
            settings,
            fixed: crate::static_scene(&crate::SceneSource::of(rec)),
        })
    }

    /// Render the recorded frame nearest `t`, with its noise and exposure.
    fn frame(
        &self,
        rec: &Recording,
        o: &StreamOptions,
        t: f64,
    ) -> Result<(Image, Exposure), String> {
        let (index, frame) = crate::frame_at(rec, t).ok_or("recording has no frames")?;
        let scene = crate::frame_scene(&crate::SceneSource::of(rec), &self.fixed, frame);
        let img = render::render(
            &scene,
            &self.cam,
            &self.lights,
            &self.sensor,
            &self.settings,
        );
        let signal: Vec<f32> = img.px.iter().map(|p| p.signal_e).collect();
        let range: Vec<f32> = img.px.iter().map(|p| p.range_m).collect();
        let electrons =
            sensor::noisy_electrons(&self.sensor, &signal, img.width, o.seed, index as u32);
        let exp = sensor::digitise(&self.sensor, &electrons, &o.metering.mask(&range));
        Ok((img, exp))
    }

    /// Write frame `i` of every channel as PNG into the scratch directory.
    fn write(
        &self,
        dir: &Path,
        i: usize,
        img: &Image,
        exp: &Exposure,
        depth_max_m: f64,
    ) -> Result<(), String> {
        use png::{BitDepth, ColorType, Compression};
        let (w, h) = (img.width, img.height);
        let name = encode::frame_file(i);
        let ir = outputs::tone_map(&exp.dn, self.sensor.full_scale_dn());
        let jobs: [(&str, ColorType, Vec<u8>); 4] = [
            ("ir", ColorType::Grayscale, ir),
            (
                "depth",
                ColorType::Rgb,
                display::depth_rgb(img, depth_max_m),
            ),
            ("seg", ColorType::Rgb, display::seg_rgb(img)),
            (
                "privacy",
                ColorType::Rgb,
                display::privacy_rgb(img, &self.cam),
            ),
        ];
        for (ch, color, data) in jobs {
            let p = dir.join(ch).join(&name);
            outputs::write_png_with(
                &p,
                w,
                h,
                color,
                BitDepth::Eight,
                None,
                &data,
                Compression::Fast,
            )
            .map_err(|e| format!("{}: {e}", p.display()))?;
        }
        Ok(())
    }
}

/// Farthest surface of a frame, rounded up to DEPTH_STEP_M.
fn depth_range(img: &Image) -> f64 {
    let max = img.px.iter().map(|p| p.range_m as f64).fold(0.0, f64::max);
    ((max / DEPTH_STEP_M).ceil() * DEPTH_STEP_M).max(DEPTH_STEP_M)
}

/// Render, encode and describe the clips; writes `<out>/<clip>/<channel>.mp4`
/// and `<out>/stream.json`. `log` receives progress lines.
pub fn render_stream(
    rec: &Recording,
    o: &StreamOptions,
    log: &(dyn Fn(&str) + Sync),
) -> Result<StreamManifest, String> {
    let (binning, w, h) = schedule::binning_for_width(o.width)?;
    let (t0, t_end) = clips::span(rec)?;
    clips::validate(&o.clips, rec)?;
    check_sizes(o, (w, h))?;
    check_fps(o.fps, rec.meta.frame_rate_hz)?;
    let fps = o.fps as f64;
    let grid = schedule::frame_times(t0, t_end, fps);
    let ranges: Vec<(usize, usize)> = o
        .clips
        .iter()
        .map(|c| clips::frame_range(t0, t_end, fps, c.start, c.end))
        .collect::<Result<_, _>>()?;
    let needed: BTreeSet<usize> = ranges.iter().flat_map(|&(first, n)| first..first + n).collect();
    let rig = Rig::new(rec, o, binning, w, h)?;
    for ch in CHANNELS {
        let d = o.frames_dir.join(ch);
        std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::create_dir_all(&o.out).map_err(|e| format!("{}: {e}", o.out.display()))?;

    // Depth colours on one range for every clip (from the recording's first
    // frame: the room shell sets the farthest surface), so they never jump.
    let start = Instant::now();
    let (img0, _) = rig.frame(rec, o, grid[0])?;
    let depth_max_m = depth_range(&img0);
    log(&format!(
        "{} clips, {} of {} frames at {} fps, {w}x{h} ({binning}x{binning} binning, {}x{} samples), depth 0-{depth_max_m} m",
        o.clips.len(),
        needed.len(),
        grid.len(),
        o.fps,
        o.samples_per_axis,
        o.samples_per_axis,
    ));

    let (render_s, backend) = if o.encode_only {
        let meta = FramesMeta::load(&o.frames_dir)?;
        if let Some(why) = meta.mismatch(o, grid.len()) {
            return Err(format!("--encode-only: {why}"));
        }
        for (c, &(first, n)) in o.clips.iter().zip(&ranges) {
            for ch in &c.channels {
                for i in [first, first + n - 1] {
                    let f = o.frames_dir.join(ch).join(encode::frame_file(i));
                    if !f.is_file() {
                        return Err(format!("--encode-only: clip {} needs {}", c.id, f.display()));
                    }
                }
            }
        }
        log(&format!(
            "  reusing {} rendered frames from {} ({} backend)",
            needed.len(),
            o.frames_dir.display(),
            meta.backend
        ));
        (meta.render_s, meta.backend)
    } else {
        let done = AtomicUsize::new(0);
        let frames: Vec<usize> = needed.iter().copied().collect();
        frames.par_iter().try_for_each(|&i| -> Result<(), String> {
            let (img, exp) = rig.frame(rec, o, grid[i])?;
            rig.write(&o.frames_dir, i, &img, &exp, depth_max_m)?;
            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
            if n.is_multiple_of(250) || n == frames.len() {
                log(&format!("  rendered {n}/{} ({:.0} s)", frames.len(), start.elapsed().as_secs_f64()));
            }
            Ok(())
        })?;
        let render_s = start.elapsed().as_secs_f64();
        // The backend every frame above was rendered on (chosen once per process).
        let backend = crate::backend::get().name().to_string();
        FramesMeta {
            fps: o.fps,
            width: o.width,
            samples_per_axis: o.samples_per_axis,
            seed: o.seed,
            frames: grid.len(),
            render_s,
            backend: backend.clone(),
            recording_sha256: o.recording_sha256.clone(),
        }
        .save(&o.frames_dir)?;
        (render_s, backend)
    };

    let gop = o.fps;
    let mut out_clips = Vec::with_capacity(o.clips.len());
    for (c, &(first, n)) in o.clips.iter().zip(&ranges) {
        log(&format!("clip {}: frames {first}..{} ({:.1} s)", c.id, first + n, n as f64 / fps));
        let mut channels = BTreeMap::new();
        for ch in &c.channels {
            let size = if ch == "ir" { c.ir_size.unwrap_or(o.ir_size) } else { o.display_size };
            let params = encode::EncodeParams {
                fps: o.fps,
                crf: CRF_RANGE[0],
                gop,
                preset: o.preset.clone(),
                size: Some(size),
                transfer: transfer(ch),
            };
            let file = format!("{}/{ch}.mp4", c.id);
            let out = o.out.join(&file);
            let probes = o.frames_dir.join("probe").join(&c.id).join(ch);
            let (crf, vmaf) = encode::encode_at_quality(
                &o.ffmpeg,
                &o.frames_dir.join(ch),
                first,
                n,
                &params,
                &out,
                &probes,
                o.vmaf_threshold,
                CRF_RANGE,
                log,
            )?;
            let bytes = std::fs::metadata(&out).map_err(|e| format!("{}: {e}", out.display()))?.len();
            log(&format!("  {file}: CRF {crf}, VMAF {vmaf:.2}, {:.2} MB", bytes as f64 / 1e6));
            channels.insert(
                ch.clone(),
                Video {
                    file,
                    bytes,
                    sha256: manifest::file_sha256(&out)?,
                    size: [size.0, size.1],
                    crf,
                    vmaf,
                },
            );
        }
        out_clips.push(Clip {
            id: c.id.clone(),
            purpose: c.purpose,
            episodes: c.episodes.clone(),
            first_frame: first,
            t0: t0 + first as f64 / fps,
            frame_count: n,
            duration_s: n as f64 / fps,
            channels,
        });
    }

    let m = StreamManifest {
        format: manifest::FORMAT.into(),
        generator: format!("vigil-optics {} (vigil_render --stream)", env!("CARGO_PKG_VERSION")),
        recording: rec.meta.id.clone(),
        recording_sha256: o.recording_sha256.clone(),
        fps: o.fps,
        recording_t0: t0,
        recording_t_end: t_end,
        width: w,
        height: h,
        encoder: Encoder {
            codec: "h264".into(),
            pix_fmt: "yuv420p".into(),
            gop,
            b_frames: 0,
            preset: o.preset.clone(),
        },
        quality: QualityRule {
            metric: encode::VMAF_METRIC.into(),
            threshold: o.vmaf_threshold,
            crf_range: CRF_RANGE,
        },
        clips: out_clips,
        display: display_info(depth_max_m),
        binning,
        samples_per_axis: o.samples_per_axis,
        seed: o.seed,
        notes: notes(binning, o, render_s, &backend),
    };
    let path = o.out.join("stream.json");
    let json = serde_json::to_string_pretty(&m).map_err(|e| e.to_string())?;
    std::fs::write(&path, json + "\n").map_err(|e| format!("{}: {e}", path.display()))?;
    log(&format!("wrote {}", path.display()));
    Ok(m)
}

fn display_info(depth_max_m: f64) -> Display {
    Display {
        seg: display::SEG_COLORS.iter().map(|(k, c)| (k.to_string(), *c)).collect(),
        classes: Class::ALL.iter().map(|&c| (c as u8, c.name().to_string())).collect(),
        depth_ramp: display::DEPTH_RAMP.to_vec(),
        depth_none: display::DEPTH_NONE,
        depth_max_m,
        ir: "8-bit grey: 255 * (DN / full scale)^(1/2.2), as the stills".into(),
        privacy: "the stills' privacy palette (scene blues by surface orientation and range, people reds)".into(),
    }
}

/// Every video is a downscale of the rendered `frame` (w, h): no size above it,
/// the stream's or a clip's own (`ClipSpec::ir_size`).
fn check_sizes(o: &StreamOptions, frame: (u32, u32)) -> Result<(), String> {
    let mut sizes = vec![("the IR videos".to_string(), o.ir_size), ("the display videos".to_string(), o.display_size)];
    sizes.extend(o.clips.iter().filter_map(|c| c.ir_size.map(|s| (format!("clip {}'s IR video", c.id), s))));
    for (what, (w, h)) in sizes {
        if w > frame.0 || h > frame.1 {
            return Err(format!("{what}: {w}x{h} is above the rendered {}x{} frames (videos are never upscaled)", frame.0, frame.1));
        }
    }
    Ok(())
}

/// A stream's frame rate is at most the recording's (`meta.frame_rate_hz`). Each stream frame is the
/// recorded frame nearest its grid time (`frame_at`), so a faster grid repeats recorded frames, and at a
/// rate that is not a multiple of the recording's it repeats them irregularly.
fn check_fps(fps: u32, recording_hz: f32) -> Result<(), String> {
    if recording_hz > 0.0 && fps as f64 > recording_hz as f64 {
        return Err(format!(
            "--fps {fps} is above the recording's {recording_hz} frames/s: stream frames would repeat recorded ones"
        ));
    }
    Ok(())
}

fn notes(binning: u32, o: &StreamOptions, render_s: f64, backend: &str) -> Vec<String> {
    vec![
        "Same radiometric model, sources, sensor noise and auto-exposure as the stills (renders.json physics); per-frame auto-exposure.".into(),
        format!(
            "{b}x{b} summed binning of the native 4608x2592 readout ({n} native pixels per output pixel: read noise x{b}, full well x{n}).",
            n = binning * binning,
            b = binning
        ),
        format!(
            "{n}x{n} samples per pixel (anti-aliasing; the signal is the mean over samples, so its level does not depend on the count).",
            n = o.samples_per_axis
        ),
        format!("Clip frame k is the recorded frame nearest t0 + k/{} s of its clip; video time = k/{}.", o.fps, o.fps),
        format!("{} fps: the product camera rate (docs/PLAN.md §4.5, G8).", o.fps),
        "Clips are the windows the site shows: around each alarm episode the room node recorded (episode clips), an explicitly chosen window, or the whole recording. Outside every clip there is no camera video.".into(),
        format!(
            "Videos: IR {}x{}{}, the other channels {}x{}, Lanczos-downscaled in linear light from the {}x{} frames (never upscaled); each at the highest CRF whose mean VMAF at its own size stays at or above {} (quality.metric).",
            o.ir_size.0,
            o.ir_size.1,
            {
                let own: Vec<String> = o.clips.iter().filter_map(|c| c.ir_size.map(|(w, h)| format!("{} {w}x{h}", c.id))).collect();
                if own.is_empty() { String::new() } else { format!(" (clip {})", own.join(", ")) }
            },
            o.display_size.0,
            o.display_size.1,
            4608 / binning,
            2592 / binning,
            o.vmaf_threshold
        ),
        "BT.709 limited-range 4:2:0, tagged; IR transfer is the 2.2 power tone map (bt470m), the display channels sRGB.".into(),
        "Depth, segmentation and privacy are display colours (lossy video cannot carry class ids or millimetres); see display.".into(),
        format!(
            "Rendered in {render_s:.0} s on the {backend} backend (VIGIL_OPTICS_BACKEND: the CPU reference or the GPU, parity-tested against it)."
        ),
    ]
}

/// `<dir>/stream.json`, parsed.
pub fn read_manifest(dir: &Path) -> Result<StreamManifest, String> {
    let path = dir.join("stream.json");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Videos under `dir` that stream.json does not list (they would ship unused).
fn unlisted_videos(m: &StreamManifest, dir: &Path) -> Vec<String> {
    let listed: BTreeSet<String> = m.clips.iter().flat_map(|c| c.channels.values().map(|v| v.file.clone())).collect();
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "mp4") {
                let rel = p.strip_prefix(dir).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                if !listed.contains(&rel) {
                    out.push(format!("{rel}: a video stream.json does not list"));
                }
            }
        }
    }
    out.sort();
    out
}

/// Problems with the published stream as a checkout holds it (empty =
/// valid): the recording hash, the clips and every listed file's size,
/// sha256 and quality (`manifest::check`), and no unlisted video. Needs no
/// decoder.
pub fn check_published_stream(rec: &Recording, recording_sha256: &str, dir: &Path) -> Result<Vec<String>, String> {
    let m = read_manifest(dir)?;
    if let Some(p) = manifest::recording_hash_problem(&m, recording_sha256) {
        return Ok(vec![p]);
    }
    let mut p = manifest::check(&m, rec, dir, &BTreeMap::new());
    p.extend(unlisted_videos(&m, dir));
    Ok(p)
}

/// `check_published_stream`, and every video decoded: frame counts, and IR
/// grey (a colour-conversion slip once turned it green).
pub fn check_stream(rec: &Recording, recording_sha256: &str, dir: &Path, ffmpeg: &Path) -> Result<Vec<String>, String> {
    let m = read_manifest(dir)?;
    if let Some(p) = manifest::recording_hash_problem(&m, recording_sha256) {
        return Ok(vec![p]);
    }
    let mut decoded = BTreeMap::new();
    let mut problems = Vec::new();
    for c in &m.clips {
        for (ch, v) in &c.channels {
            let path = dir.join(&v.file);
            match encode::count_frames(ffmpeg, &path) {
                Ok(n) => {
                    decoded.insert(v.file.clone(), n);
                }
                Err(e) => problems.push(e),
            }
            if ch == "ir" {
                let uv = encode::mean_chroma(ffmpeg, &path, c.frame_count / 2)?;
                problems.extend(encode::grey_chroma_problem(&v.file, uv));
            }
        }
    }
    problems.extend(manifest::check(&m, rec, dir, &decoded));
    problems.extend(unlisted_videos(&m, dir));
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(dir: &Path) -> StreamOptions {
        StreamOptions {
            fps: 10,
            width: 2304,
            samples_per_axis: 2,
            seed: 7,
            moon: true,
            rel_illum: RelIllum::Cos4,
            metering: Metering::PRODUCT,
            clips: vec![],
            ir_size: WEB_IR_SIZE,
            display_size: WEB_DISPLAY_SIZE,
            vmaf_threshold: DEFAULT_VMAF,
            frames_dir: dir.join("frames"),
            out: dir.join("out"),
            ffmpeg: encode::default_ffmpeg().into(),
            preset: encode::DEFAULT_PRESET.into(),
            encode_only: true,
            recording_sha256: "ab12".into(),
        }
    }

    /// A clip's own IR size up to the rendered frames passes; above them (an
    /// upscale), for the stream or a clip, it is refused.
    #[test]
    fn no_video_is_larger_than_the_rendered_frames() {
        let dir = Path::new("/nonexistent");
        let mut o = options(dir);
        o.ir_size = (960, 540);
        o.clips = vec![clips::ClipSpec::parse("hero:140.4:162.4:ir:1152x648").unwrap()];
        let (_, w, h) = schedule::binning_for_width(1152).unwrap();
        assert_eq!((w, h), (1152, 648));
        assert!(check_sizes(&o, (w, h)).is_ok());
        o.clips = vec![clips::ClipSpec::parse("hero:140.4:162.4:ir:1280x720").unwrap()];
        assert!(check_sizes(&o, (w, h)).unwrap_err().contains("hero"));
        o.clips.clear();
        o.ir_size = (1280, 720);
        assert!(check_sizes(&o, (w, h)).is_err());
        assert!(check_sizes(&o, (2304, 1296)).is_ok());
    }

    #[test]
    fn frames_meta_round_trips_and_rejects_other_settings() {
        let dir = std::env::temp_dir().join(format!("vigil-stream-meta-{}", std::process::id()));
        let o = options(&dir);
        std::fs::create_dir_all(&o.frames_dir).unwrap();
        let meta = FramesMeta {
            fps: 10,
            width: 2304,
            samples_per_axis: 2,
            seed: 7,
            frames: 4199,
            render_s: 4800.0,
            backend: "cpu".into(),
            recording_sha256: "ab12".into(),
        };
        meta.save(&o.frames_dir).unwrap();
        let loaded = FramesMeta::load(&o.frames_dir).unwrap();
        assert_eq!(loaded, meta);
        assert_eq!(loaded.backend, "cpu");
        assert_eq!(loaded.mismatch(&o, 4199), None);
        assert!(loaded.mismatch(&o, 2100).is_some());
        let five_fps = StreamOptions { fps: 5, ..options(&dir) };
        assert!(loaded.mismatch(&five_fps, 4199).is_some());
        let other = FramesMeta { recording_sha256: "old".into(), ..meta };
        assert!(other.mismatch(&o, 4199).unwrap().contains("recording sha256"));
    }

    #[test]
    fn frames_meta_is_required() {
        let dir = std::env::temp_dir().join(format!("vigil-stream-none-{}", std::process::id()));
        let err = FramesMeta::load(&options(&dir).frames_dir).unwrap_err();
        assert!(err.contains("render the frames first"), "{err}");
    }

    #[test]
    fn frames_without_their_backend_are_not_reused() {
        // A render.json from before the backend was recorded: encode-only refuses it, so a
        // stream never states a backend its frames were not rendered on.
        let dir = std::env::temp_dir().join(format!("vigil-stream-nobackend-{}", std::process::id()));
        let o = options(&dir);
        std::fs::create_dir_all(&o.frames_dir).unwrap();
        std::fs::write(
            o.frames_dir.join(FramesMeta::FILE),
            r#"{"fps":10,"width":2304,"samplesPerAxis":2,"seed":7,"frames":4199,"renderS":1.0,"recordingSha256":"ab12"}"#,
        )
        .unwrap();
        let err = FramesMeta::load(&o.frames_dir).unwrap_err();
        assert!(err.contains("backend"), "{err}");
    }

    #[test]
    fn the_notes_name_the_backend_the_frames_were_rendered_on() {
        let dir = std::env::temp_dir().join(format!("vigil-stream-notes-{}", std::process::id()));
        let o = options(&dir);
        for b in ["cpu", "gpu"] {
            let n = notes(2, &o, 1234.4, b);
            assert_eq!(n.iter().filter(|l| l.contains("backend")).count(), 1);
            assert!(n.last().unwrap().starts_with(&format!("Rendered in 1234 s on the {b} backend")), "{n:?}");
        }
    }

    #[test]
    fn hashes_and_pins_recordings() {
        // FIPS 180-2 test vector.
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(pinned_recording_path(Path::new("/f"), "ab12").ends_with("recording.ab12.json"));
    }

    #[test]
    fn unlisted_videos_are_reported() {
        let dir = std::env::temp_dir().join(format!("vigil-stream-unlisted-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("old")).unwrap();
        std::fs::write(dir.join("old/ir.mp4"), b"x").unwrap();
        use vigil_contract::fixtures;
        let rec = fixtures::read_recording(&fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::HIL_INPUT)).unwrap();
        let m = StreamManifest {
            format: manifest::FORMAT.into(),
            generator: String::new(),
            recording: rec.meta.id.clone(),
            recording_sha256: String::new(),
            fps: 10,
            recording_t0: 0.0,
            recording_t_end: 0.0,
            width: 2304,
            height: 1296,
            encoder: Encoder { codec: String::new(), pix_fmt: String::new(), gop: 10, b_frames: 0, preset: String::new() },
            quality: QualityRule { metric: String::new(), threshold: DEFAULT_VMAF, crf_range: CRF_RANGE },
            clips: vec![],
            display: display_info(6.0),
            binning: 2,
            samples_per_axis: 2,
            seed: 0,
            notes: vec![],
        };
        assert_eq!(unlisted_videos(&m, &dir), ["old/ir.mp4: a video stream.json does not list"]);
    }

    #[test]
    fn a_stream_is_never_faster_than_its_recording() {
        // The home recordings run at 10 frames/s.
        assert!(check_fps(20, 10.0).unwrap_err().contains("--fps 20 is above the recording's 10 frames/s"));
        assert!(check_fps(11, 10.0).is_err());
        assert_eq!(check_fps(10, 10.0), Ok(()));
        assert_eq!(check_fps(5, 10.0), Ok(()));
        // A recording that does not state its rate (0) is not refused on it.
        assert_eq!(check_fps(20, 0.0), Ok(()));
    }

    #[test]
    fn product_defaults() {
        assert_eq!(DEFAULT_FPS, 10);
        let (binning, w, h) = schedule::binning_for_width(DEFAULT_WIDTH).unwrap();
        assert_eq!((binning, w, h), (2, 2304, 1296));
        // One ray per native pixel, as the stills.
        assert_eq!(default_samples(binning), binning);
        assert!(default_frames_dir().ends_with("target/vigil-render-stream"));
        assert!(CRF_RANGE[0] < CRF_RANGE[1] && DEFAULT_VMAF > 90.0);
    }
}
