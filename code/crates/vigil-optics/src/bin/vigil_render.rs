//! Render simulated ceiling-camera NIR frames from an episode recording
//! (plain or gzip JSON).
//!
//! vigil_render --recording ../fixtures/recordings/wing_night_apt-1.json.gz \
//!              --out ../web/public/renders
//!   [--times T1,T2,...] [--seed N] [--no-moon] [--ri cos4|equidistant-pupil]
//!   [--samples S] [--metering roi|full]
//!
//! Writes ir_/depth_/seg_/privacy_<t>.png per frame and renders.json. Frame
//! captions come from the recording's states and care events. Without
//! --times the frames are the recording's own moments (vigil_optics::moments,
//! found in its events and true states).
//!
//! Camera video clips (stream.json `vigil-stream/2`, `vigil_optics::stream`):
//!
//! vigil_render --recording <file.json> --stream --out <dir> --clips SPEC [--clips SPEC ...]
//!   SPEC = episodes        the clips of the alarm episodes the recording holds,
//!                          by the window rule of stream::clips, [--episode-channels ir]
//!        | recording:CH+CH  one clip over the whole recording
//!        | ID:T0:T1:CH+CH[:WxH]  an explicit window, e.g. hero:120:150:ir+seg; WxH its own IR size
//!                          (e.g. hero:140.4:162.4:ir:1152x648; never above the rendered frames)
//!   [--fps 10] [--width 2304] [--vmaf 93] [--ir-size 1280x720] [--display-size 960x540]
//!   [--frames-dir DIR] [--ffmpeg PATH]
//!   [--preset slow] [--encode-only]  (encode frames already in --frames-dir)
//! vigil_render --recording <file.json[.gz]> --stream --out <dir> --check [--full]
//!   [--site-files <folder>/manifest.json]  (the recording is a site copy: the
//!   stream must be of the plain file its manifest entry names, sourceSha256)
//!   [--write-provenance]  once the check passes, (re)write <dir>/manifest.json,
//!   the folder's provenance record (tools/provenance): the recording (and the
//!   site files manifest) and every published file, with their sha256
//!   [--spot [--spot-frames K] --sources DIR [--frames-dir DIR]]  with --full: K
//!   frames of every clip (stream::spot::SPOT_FRAMES) rendered again on the CPU reference
//!   from the plain recording the clips were rendered from (DIR/<recording id>.json.gz, its sha256 checked)
//!   and compared with the decoded clip (stream::spot; scratch frames under
//!   --frames-dir/spot/). --no-moon, --ri and --metering as the render.
//! vigil_render --recording <file.json[.gz]> --stream --out <dir> --encode-error --frames-dir DIR
//!   the encode's own error: luma PSNR of every frame of every video against
//!   the lossless frames it was encoded from (DIR, as the render left them)
//!
//! Each video is encoded at the highest CRF whose mean VMAF against the
//! lossless frames stays at or above --vmaf (stream::DEFAULT_VMAF).
//! `--check` validates the published clips as a checkout holds them:
//! stream.json against the recording's sha256 and frame grid, every listed
//! video's size, sha256 and measured quality, no unlisted video. It needs
//! no decoder. `--full` also decodes every video (frame counts, grey IR).

use std::path::{Path, PathBuf};
use std::time::Instant;
use vigil_contract::Recording;
use vigil_optics::camera::{RelIllum, BINNING, NATIVE_SIZE_PX};
use vigil_optics::moments::episode_moments;
use vigil_optics::outputs::{self as out, FrameEntry, Manifest};
use vigil_optics::render::{self, Lights, Settings};
use vigil_optics::sensor::{self, Metering, SensorParams};
use vigil_optics::sources::{LedArray, Moon};
use vigil_optics::stream;

/// Default noise seed (any fixed value; recorded in the manifest).
const DEFAULT_SEED: u64 = 0x5EED_0850;

struct Args {
    recording: PathBuf,
    out: PathBuf,
    /// Still times, s; None = the recording's moments (asleep, bed edge with
    /// the robot leaving its dock, the robot bringing the walker, walking
    /// with it, fallen with the robot on its way, its breathing check, staff
    /// helping, back in bed: vigil_optics::moments).
    times: Option<Vec<f64>>,
    seed: u64,
    moon: bool,
    ri: RelIllum,
    /// None = the mode's default (stills: one ray per native pixel; stream: 2).
    samples: Option<u32>,
    metering: Metering,
    stream: bool,
    check: bool,
    /// With --check: also decode every video.
    full: bool,
    fps: u32,
    width: u32,
    frames_dir: Option<PathBuf>,
    ffmpeg: PathBuf,
    preset: String,
    encode_only: bool,
    /// --clips specs, in order.
    clips: Vec<String>,
    episode_channels: Vec<String>,
    vmaf: f64,
    ir_size: (u32, u32),
    /// The site copy's folder manifest (--check of a stream against a site copy).
    site_files: Option<PathBuf>,
    /// With --check: (re)write the folder's provenance record once the check passes.
    write_provenance: bool,
    display_size: (u32, u32),
    /// With --check --full: re-render spot frames of every clip (stream::spot).
    spot: bool,
    /// Frames per clip for --spot, and the spot frames --encode-error reports.
    spot_frames: usize,
    /// The plain recordings the spot check renders from.
    sources: Option<PathBuf>,
    /// The encode's own error against the frames in --frames-dir.
    encode_error: bool,
}

const USAGE: &str = "usage: vigil_render --recording <file.json[.gz]> --out <dir> [--times T1,T2,...] \
    [--seed N] [--no-moon] [--ri cos4|equidistant-pupil] [--samples S] [--metering roi|full]\n\
    \x20      vigil_render --recording <file.json> --out <dir> --stream --clips episodes|recording:CH+CH|ID:T0:T1:CH+CH[:WxH] ... \
    [--episode-channels ir] [--vmaf 93] [--ir-size 1280x720] [--display-size 960x540] [--fps 10] [--width 2304] \
    [--frames-dir DIR] [--ffmpeg PATH] [--preset slow] [--encode-only] [--check [--full [--spot [--spot-frames K] --sources DIR]] [--site-files M] [--write-provenance]]\n\
    \x20      vigil_render --recording <file.json> --out <dir> --stream --encode-error --frames-dir DIR";

/// The clips `a.clips` asks for, on `rec`.
fn clip_specs(a: &Args, rec: &Recording) -> Result<Vec<stream::clips::ClipSpec>, String> {
    let mut out = Vec::new();
    for s in &a.clips {
        if s == "episodes" {
            let eps = stream::clips::episode_clips(rec, &a.episode_channels)?;
            if eps.is_empty() {
                return Err(format!("--clips episodes: {} records no alarm episodes", rec.meta.id));
            }
            out.extend(eps);
        } else if let Some(chans) = s.strip_prefix("recording:") {
            let chans: Vec<String> = chans.split('+').map(str::to_string).collect();
            out.push(stream::clips::whole(rec, &chans)?);
        } else {
            out.push(stream::clips::ClipSpec::parse(s)?);
        }
    }
    if out.is_empty() {
        return Err(format!("--stream needs --clips\n{USAGE}"));
    }
    Ok(out)
}

fn parse() -> Result<Args, String> {
    let mut a = Args {
        recording: PathBuf::new(),
        out: PathBuf::new(),
        times: None,
        seed: DEFAULT_SEED,
        moon: true,
        ri: RelIllum::Cos4,
        samples: None,
        metering: Metering::PRODUCT,
        stream: false,
        check: false,
        full: false,
        fps: stream::DEFAULT_FPS,
        width: stream::DEFAULT_WIDTH,
        frames_dir: None,
        ffmpeg: stream::encode::default_ffmpeg().into(),
        preset: stream::encode::DEFAULT_PRESET.into(),
        encode_only: false,
        clips: Vec::new(),
        episode_channels: vec!["ir".into()],
        vmaf: stream::DEFAULT_VMAF,
        ir_size: stream::WEB_IR_SIZE,
        site_files: None,
        write_provenance: false,
        display_size: stream::WEB_DISPLAY_SIZE,
        spot: false,
        spot_frames: stream::spot::SPOT_FRAMES,
        sources: None,
        encode_error: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut val = || it.next().ok_or(format!("{k} needs a value"));
        match k.as_str() {
            "--recording" => a.recording = val()?.into(),
            "--out" => a.out = val()?.into(),
            "--times" => {
                a.times = Some(
                    val()?
                        .split(',')
                        .map(|s| s.trim().parse().map_err(|e| format!("--times {s}: {e}")))
                        .collect::<Result<_, String>>()?,
                )
            }
            "--seed" => a.seed = val()?.parse().map_err(|e| format!("--seed: {e}"))?,
            "--no-moon" => a.moon = false,
            "--ri" => {
                a.ri = match val()?.as_str() {
                    "cos4" => RelIllum::Cos4,
                    "equidistant-pupil" => RelIllum::EquidistantPupil,
                    o => return Err(format!("--ri {o}: use cos4 or equidistant-pupil")),
                }
            }
            "--samples" => a.samples = Some(val()?.parse().map_err(|e| format!("--samples: {e}"))?),
            "--stream" => a.stream = true,
            "--check" => a.check = true,
            "--full" => a.full = true,
            "--fps" => a.fps = val()?.parse().map_err(|e| format!("--fps: {e}"))?,
            "--width" => a.width = val()?.parse().map_err(|e| format!("--width: {e}"))?,
            "--frames-dir" => a.frames_dir = Some(val()?.into()),
            "--ffmpeg" => a.ffmpeg = val()?.into(),
            "--clips" => a.clips.push(val()?),
            "--episode-channels" => a.episode_channels = val()?.split('+').map(str::to_string).collect(),
            "--vmaf" => a.vmaf = val()?.parse().map_err(|e| format!("--vmaf: {e}"))?,
            "--ir-size" => a.ir_size = size(&val()?)?,
            "--site-files" => a.site_files = Some(val()?.into()),
            "--write-provenance" => a.write_provenance = true,
            "--display-size" => a.display_size = size(&val()?)?,
            "--preset" => a.preset = val()?,
            "--encode-only" => a.encode_only = true,
            "--spot" => a.spot = true,
            "--spot-frames" => a.spot_frames = val()?.parse().map_err(|e| format!("--spot-frames: {e}"))?,
            "--sources" => a.sources = Some(val()?.into()),
            "--encode-error" => a.encode_error = true,
            "--metering" => {
                a.metering = match val()?.as_str() {
                    "roi" => Metering::PRODUCT,
                    "full" => Metering::Full,
                    o => return Err(format!("--metering {o}: use roi or full")),
                }
            }
            o => return Err(format!("unknown argument {o}\n{USAGE}")),
        }
    }
    if a.recording.as_os_str().is_empty() || a.out.as_os_str().is_empty() {
        return Err(USAGE.into());
    }
    if a.spot && !(a.check && a.full && a.sources.is_some()) {
        return Err(format!("--spot needs --check --full and --sources DIR\n{USAGE}"));
    }
    if a.spot_frames == 0 {
        return Err("--spot-frames 0: give the number of frames per clip".into());
    }
    if a.encode_error && (a.check || a.frames_dir.is_none()) {
        return Err(format!("--encode-error needs --frames-dir DIR (and no --check)\n{USAGE}"));
    }
    Ok(a)
}

/// A video size "WxH" (both even: 4:2:0 chroma), as a clip's own size is read.
fn size(s: &str) -> Result<(u32, u32), String> {
    stream::clips::parse_size(s)
}

/// File tag for a time: whole seconds as "30", otherwise "30.5".
fn tag(t: f64) -> String {
    if t.fract() == 0.0 {
        format!("{t:.0}")
    } else {
        format!("{t:.1}")
    }
}

/// The metering mode not in use, for the comparison in the manifest.
fn other(m: Metering) -> Metering {
    match m {
        Metering::Full => Metering::PRODUCT,
        Metering::Roi { .. } => Metering::Full,
    }
}

fn run(a: Args) -> Result<(), String> {
    let text = stream::source::read_text(&a.recording)?;
    let rec: Recording =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", a.recording.display()))?;
    if a.stream {
        run_stream(&a, &rec, &text)
    } else {
        run_stills(&a, &rec)
    }
}

/// `--stream`: render and encode the clips, or (`--check`) validate them.
/// `text` is the recording's JSON exactly as read: its sha256 ties the stream
/// to it. With `--site-files` the recording is a site copy and the stream is
/// tied to the plain file that copy was reduced from (stream::source).
fn run_stream(a: &Args, rec: &Recording, text: &str) -> Result<(), String> {
    let sha = match &a.site_files {
        Some(m) if a.check => stream::source::site_source_sha256(m, &a.recording, text)?,
        Some(_) => return Err("--site-files is for --check: clips are rendered from the run's plain recording only".into()),
        None => stream::sha256_hex(text.as_bytes()),
    };
    if a.encode_error {
        return encode_error(a, &sha);
    }
    if a.check {
        let mut problems = stream::check_published_stream(rec, &sha, &a.out)?;
        if a.full && problems.is_empty() {
            problems = stream::check_stream(rec, &sha, &a.out, &a.ffmpeg)?;
        }
        let m = stream::read_manifest(&a.out)?;
        if let (true, Some(sources), true) = (a.spot, &a.sources, problems.is_empty()) {
            problems.extend(spot(a, &m, a.spot_frames, sources)?);
        }
        if problems.is_empty() && a.write_provenance {
            // The record of the published folder: the recording (or its site
            // copy and that copy's own entry of its folder manifest, not the
            // whole manifest: B-23) and every file, by sha256.
            let mut inputs = vec![stream::source::Input::File(a.recording.clone())];
            if let Some(manifest) = &a.site_files {
                let name = a.recording.file_name().and_then(|n| n.to_str()).ok_or("recording path has no file name")?;
                inputs.push(stream::source::Input::Entry { manifest: manifest.clone(), name: name.to_string() });
            }
            let command = std::iter::once("vigil_render".to_string()).chain(std::env::args().skip(1)).collect::<Vec<_>>().join(" ");
            let p = stream::source::write_provenance(&a.out, &m, &inputs, &command)?;
            println!("wrote {}", p.display());
        }
        problems.extend(stream::source::provenance_problems(&a.out, &m));
        if problems.is_empty() {
            println!(
                "check: {} holds valid camera clips of {} (sha256 and quality of every video{}{})",
                a.out.display(),
                rec.meta.id,
                if a.full { "; every video decoded" } else { "" },
                if a.spot {
                    format!("; {} frames of every clip rendered again and within the encode's error", a.spot_frames)
                } else {
                    String::new()
                }
            );
            return Ok(());
        }
        return Err(format!("check failed:\n  {}", problems.join("\n  ")));
    }
    let opts = stream::StreamOptions {
        fps: a.fps,
        width: a.width,
        samples_per_axis: match a.samples {
            Some(s) => s,
            None => stream::default_samples(stream::schedule::binning_for_width(a.width)?.0),
        },
        seed: a.seed,
        moon: a.moon,
        rel_illum: a.ri,
        metering: a.metering,
        clips: clip_specs(a, rec)?,
        ir_size: a.ir_size,
        display_size: a.display_size,
        vmaf_threshold: a.vmaf,
        frames_dir: a
            .frames_dir
            .clone()
            .unwrap_or_else(stream::default_frames_dir),
        out: a.out.clone(),
        ffmpeg: a.ffmpeg.clone(),
        preset: a.preset.clone(),
        encode_only: a.encode_only,
        recording_sha256: sha.clone(),
    };
    if !a.encode_only {
        // Pin the exact recording these frames will show, next to them.
        std::fs::create_dir_all(&opts.frames_dir)
            .map_err(|e| format!("{}: {e}", opts.frames_dir.display()))?;
        let pinned = stream::pinned_recording_path(&opts.frames_dir, &sha);
        std::fs::write(&pinned, text).map_err(|e| format!("{}: {e}", pinned.display()))?;
        println!("pinned recording {} (sha256 {sha})", pinned.display());
    }
    let start = Instant::now();
    let m = stream::render_stream(rec, &opts, &|line| println!("{line}"))?;
    let videos: Vec<&stream::manifest::Video> = m.clips.iter().flat_map(|c| c.channels.values()).collect();
    let total: u64 = videos.iter().map(|v| v.bytes).sum();
    let frames: usize = m.clips.iter().map(|c| c.frame_count).sum();
    println!(
        "stream: {} clips, {frames} frames, {:.2} MB in {} videos, {:.0} s",
        m.clips.len(),
        total as f64 / 1e6,
        videos.len(),
        start.elapsed().as_secs_f64()
    );
    let problems = stream::check_stream(rec, &sha, &a.out, &a.ffmpeg)?;
    if !problems.is_empty() {
        return Err(format!("written stream fails its check:\n  {}", problems.join("\n  ")));
    }
    println!("check: ok (every video decoded, sha256 and quality as recorded)");
    println!("publish: copy {} into web/public/renders/stream/..., then run --check --write-provenance there", a.out.display());
    Ok(())
}

/// `--spot`: the published clips against `k` frames each rendered again on
/// the CPU reference (stream::spot), from the plain recording in `sources`.
fn spot(a: &Args, m: &stream::manifest::StreamManifest, k: usize, sources: &Path) -> Result<Vec<String>, String> {
    let (path, source) = match stream::spot::source_recording(m, sources) {
        Ok(found) => found,
        Err(e) => return Ok(vec![e]),
    };
    // Against the CPU reference, whatever the clips were rendered on.
    vigil_optics::backend::set(vigil_optics::backend::Backend::Cpu);
    let scratch = a.frames_dir.clone().unwrap_or_else(stream::default_frames_dir).join("spot").join(&m.recording);
    println!("spot: rendering from {} into {}", path.display(), scratch.display());
    let flags = stream::spot::Unrecorded { moon: a.moon, rel_illum: a.ri, metering: a.metering };
    let (_, problems) = stream::spot::spot_check(&source, m, &a.out, &a.ffmpeg, &scratch, k, flags, &|l| println!("{l}"))?;
    Ok(problems)
}

/// `--encode-error`: luma PSNR of every published frame against the lossless
/// frames in --frames-dir, per video and overall (stream::spot::encode_error).
fn encode_error(a: &Args, sha: &str) -> Result<(), String> {
    let m = stream::read_manifest(&a.out)?;
    if let Some(p) = stream::manifest::recording_hash_problem(&m, sha) {
        return Err(p);
    }
    let frames_dir = a.frames_dir.as_ref().ok_or("--encode-error needs --frames-dir")?;
    let all = stream::spot::encode_error(&m, &a.out, frames_dir, &a.ffmpeg)?;
    let summary = |rows: &[&stream::spot::FrameError]| -> String {
        let sorted = |f: fn(&stream::spot::FrameError) -> f64| {
            let mut v: Vec<f64> = rows.iter().map(|r| f(r)).collect();
            v.sort_by(f64::total_cmp);
            v
        };
        let (db, block) = (sorted(|r| r.psnr_db), sorted(|r| r.block_mean_max));
        let q = |v: &[f64], p: f64| v[((v.len() - 1) as f64 * p).round() as usize];
        let worst = rows.iter().min_by(|x, y| x.psnr_db.total_cmp(&y.psnr_db)).expect("frames");
        let widest = rows.iter().max_by(|x, y| x.block_mean_max.total_cmp(&y.block_mean_max)).expect("frames");
        format!(
            "{} frames, luma PSNR min {:.2} dB (frame {}), p1 {:.2}, median {:.2}, max {:.2}; block mean off by max {:.2} (frame {}), p99 {:.2}, median {:.2}",
            db.len(),
            q(&db, 0.0),
            worst.frame,
            q(&db, 0.01),
            q(&db, 0.5),
            q(&db, 1.0),
            q(&block, 1.0),
            widest.frame,
            q(&block, 0.99),
            q(&block, 0.5)
        )
    };
    for c in &m.clips {
        for (ch, v) in &c.channels {
            let rows: Vec<_> = all.iter().filter(|r| r.clip == c.id && &r.channel == ch).collect();
            println!("encode error: {} (CRF {}, {}x{}): {}", v.file, v.crf, v.size[0], v.size[1], summary(&rows));
            // At the frames the spot check renders again (--spot-frames).
            let spots = stream::spot::spot_frames(c.first_frame, c.frame_count, a.spot_frames);
            let at: Vec<String> = rows
                .iter()
                .filter(|r| spots.contains(&r.frame))
                .map(|r| format!("{} {:.2} dB {:.2}", r.frame, r.psnr_db, r.block_mean_max))
                .collect();
            println!("  at the {} spot frames: {}", spots.len(), at.join(", "));
        }
    }
    let rows: Vec<_> = all.iter().collect();
    println!("encode error: {}: {}", m.recording, summary(&rows));
    Ok(())
}

fn run_stills(a: &Args, rec: &Recording) -> Result<(), String> {
    let rec = rec.clone();
    std::fs::create_dir_all(&a.out).map_err(|e| format!("{}: {e}", a.out.display()))?;
    let spec = vigil_optics::ceiling_camera_spec(&rec.sensors)?;
    let (w, h) = (NATIVE_SIZE_PX[0] / BINNING, NATIVE_SIZE_PX[1] / BINNING);
    let cam = vigil_optics::ceiling_camera(spec, w, h);
    let sensor = SensorParams::imx708_night();
    let lights = Lights {
        led: LedArray::ceiling_node(cam.position, cam.axis),
        moon: a.moon.then(Moon::full_moon_south),
    };
    let settings = Settings {
        samples_per_axis: a.samples.unwrap_or(BINNING),
        rel_illum: a.ri,
    };
    let times: Vec<f64> = match &a.times {
        Some(times) => times.clone(),
        None => {
            let moments = episode_moments(&rec);
            if moments.is_empty() {
                return Err(format!("{}: the recording has none of the episode moments; pass --times", a.recording.display()));
            }
            for m in &moments {
                println!("moment {:>6.1} s: {}", m.t, m.name);
            }
            moments.iter().map(|m| m.t).collect()
        }
    };
    let fixed = vigil_optics::static_scene(&vigil_optics::SceneSource::of(&rec));
    let mut frames = Vec::new();
    for &t in &times {
        let (index, frame) = vigil_optics::frame_at(&rec, t).ok_or("recording has no frames")?;
        let start = Instant::now();
        let scene = vigil_optics::frame_scene(&vigil_optics::SceneSource::of(&rec), &fixed, frame);
        let img = render::render(&scene, &cam, &lights, &sensor, &settings);
        let signal: Vec<f32> = img.px.iter().map(|p| p.signal_e).collect();
        let range: Vec<f32> = img.px.iter().map(|p| p.range_m).collect();
        let electrons = sensor::noisy_electrons(&sensor, &signal, img.width, a.seed, index as u32);
        let mask = a.metering.mask(&range);
        let exp = sensor::digitise(&sensor, &electrons, &mask);
        let render_ms = start.elapsed().as_secs_f64() * 1e3;
        // Same photons, the other metering mode: for the comparison only.
        let alt_mode = other(a.metering);
        let alt = sensor::digitise(&sensor, &electrons, &alt_mode.mask(&range));
        let k = tag(t);
        let files = out::Files {
            ir: format!("ir_{k}.png"),
            depth: format!("depth_{k}.png"),
            seg: format!("seg_{k}.png"),
            privacy: format!("privacy_{k}.png"),
        };
        write_frame(&a.out, &files, &img, &exp, &cam, &sensor)?;
        let mut entry = FrameEntry::new(t, frame, &rec.events, files);
        entry.stats(&img, &exp, a.metering, &mask);
        entry.other_metering = Some(out::OtherMetering::new(alt_mode, &img, &alt));
        entry.render_ms = render_ms;
        let dn = |v: Option<f64>| v.map_or("-".into(), |d| format!("{d:.0}"));
        println!(
            "t={k:>4} s {render_ms:>5.0} ms  {} gain {:>5.1}x ({:.0}% metered)  person {:>6} px {:>5} e- {:>4} DN  [{} {:>4} DN]  {}",
            entry.metering,
            entry.gain_x,
            100.0 * entry.metering_fraction,
            entry.person_pixels,
            entry.person_mean_signal_e.map_or("-".into(), |e| format!("{e:.0}")),
            dn(entry.person_mean_dn),
            alt_mode.name(),
            dn(entry.other_metering.as_ref().and_then(|o| o.person_mean_dn)),
            entry.caption,
        );
        frames.push(entry);
    }
    let written: Vec<String> = frames
        .iter()
        .flat_map(|f| {
            let n = &f.files;
            [
                n.ir.clone(),
                n.depth.clone(),
                n.seg.clone(),
                n.privacy.clone(),
            ]
        })
        .collect();
    let removed = out::remove_stale_frames(&a.out, &written)
        .map_err(|e| format!("{}: {e}", a.out.display()))?;
    if !removed.is_empty() {
        println!("removed stale frames: {}", removed.join(" "));
    }
    let manifest = Manifest {
        generator: format!("vigil-optics {}", env!("CARGO_PKG_VERSION")),
        recording: rec.meta.id.clone(),
        physics: physics_notes(),
        camera: out::CameraInfo::new(&cam, &spec.id, &spec.part, a.ri),
        led: out::LedInfo {
            part: "ams OSRAM SFH 4715AS".into(),
            count: vigil_optics::sources::LED_COUNT,
            i0_w_sr_total: lights.led.i0_w_sr,
            cos_exponent: lights.led.m,
            position: [
                lights.led.position.x,
                lights.led.position.y,
                lights.led.position.z,
            ],
            axis: [lights.led.axis.x, lights.led.axis.y, lights.led.axis.z],
            pulse_s: sensor.exposure_s,
        },
        moon_irradiance_w_m2: lights.moon.map(|m| m.irradiance_w_m2),
        exposure_s: sensor.exposure_s,
        metering: out::MeteringInfo::new(a.metering, &sensor),
        seed: a.seed,
        encoding: out::encoding_notes(),
        classes: out::class_table(),
        materials: out::material_table(),
        parameters: out::parameter_table(
            &sensor,
            &lights.led,
            &cam,
            lights.moon.as_ref(),
            a.ri,
            a.metering,
        ),
        frames,
    };
    let json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    let path = a.out.join("renders.json");
    std::fs::write(&path, json + "\n").map_err(|e| format!("{}: {e}", path.display()))?;
    println!("wrote {}", path.display());
    Ok(())
}

fn write_frame(
    dir: &Path,
    f: &out::Files,
    img: &render::Image,
    exp: &sensor::Exposure,
    cam: &vigil_optics::camera::Fisheye,
    sensor: &SensorParams,
) -> Result<(), String> {
    use png::{BitDepth, ColorType};
    let (w, h) = (img.width, img.height);
    let seg: Vec<u8> = img.px.iter().map(|p| p.class).collect();
    let palette = out::privacy_palette();
    /// File name, colour type, bit depth, palette, pixel bytes.
    type Job<'a> = (&'a str, ColorType, BitDepth, Option<&'a [u8]>, Vec<u8>);
    let jobs: [Job; 4] = [
        (
            &f.ir,
            ColorType::Grayscale,
            BitDepth::Eight,
            None,
            out::tone_map(&exp.dn, sensor.full_scale_dn()),
        ),
        (
            &f.depth,
            ColorType::Grayscale,
            BitDepth::Sixteen,
            None,
            out::depth_mm_be(img),
        ),
        (&f.seg, ColorType::Grayscale, BitDepth::Eight, None, seg),
        (
            &f.privacy,
            ColorType::Indexed,
            BitDepth::Eight,
            Some(&palette),
            out::privacy_indexed(img, cam),
        ),
    ];
    for (name, color, depth, palette, data) in jobs {
        let p = dir.join(name);
        out::write_png(&p, w, h, color, depth, palette, &data)
            .map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(())
}

fn physics_notes() -> Vec<String> {
    [
        "Single-bounce direct illumination, radiometric; global illumination (interreflections) is not modelled.",
        "Sources: 4x ams OSRAM SFH 4715AS at the camera, 850 nm, 0.9 W/sr typ. each, I(phi) = I0 cos^m phi with m = 2.60 from the 40 deg half angle, strobed for the 10 ms exposure; moonlight through the window as a directional source [M].",
        "Lambertian surfaces with NIR reflectances [M]; one shadow ray per sample to the LED and to the moon.",
        "Camera Module 3 Wide NoIR as an equidistant fisheye r = f theta matched to the 102 deg HFOV (real distortion [DS pending]); 1152x648 = 4x4 binning, one ray per native pixel.",
        "Camera equation: e- = rho I(phi) cos(alpha)/d^2 * T RI/(4N^2) * A_pix * t_exp * QE * lambda/(hc); T = 0.9, RI = cos^4 theta, N = 2.2.",
        "Sensor: Poisson shot noise, Gaussian read noise, full-well clip, 10-bit ADC. QE, read noise, full well, dark current [DS pending].",
        "Auto-exposure [D]: the 99th percentile of the metered pixels at 80% of full scale; the product meters only surfaces >= 0.8 m from the camera, so the walls beside the corner mount clip instead of darkening the room.",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

fn main() {
    if let Err(e) = parse().and_then(run) {
        eprintln!("vigil_render: {e}");
        std::process::exit(2);
    }
}
