//! The published clips against the code that renders them: a spot check.
//!
//! vigil-stream/2 keeps no lossless frames (the clips are the camera's only
//! rendition), and the clip check (`check_stream`) proves the files are the
//! ones stream.json lists, decodable and grey, not that they still show what
//! the renderer makes. The spot check renders `k` frames of every clip again
//! (`spot_frames`) on the CPU reference, at the clip's own settings
//! (stream.json's rate, width, samples and seed; vigil_render's flags for what
//! it does not record, `Unrecorded`), from the plain recording the clips were
//! rendered from (its JSON's sha256 is `recordingSha256`). Each frame goes
//! through the encode's own scaling and colour conversion
//! (`encode::video_filter`), and its luma is compared with the decoded clip
//! frame's two ways (`FrameError`): over the whole frame (`psnr_db`), and
//! block by block (`block_mean_max`), where a change confined to a small part
//! of the frame shows that the whole-frame figure averages away. At matching
//! code the only difference left is the encoder's own error, which
//! `encode_error` measures over every frame of a stream against the lossless
//! frames it was encoded from; a frame further from its re-render than that
//! error comes (`spot_limits`) fails.

use super::encode::{self, EncodeParams};
use super::manifest::{StreamManifest, Video};
use super::{schedule, transfer, FramesMeta, Rig, StreamOptions};
use crate::camera::RelIllum;
use crate::sensor::Metering;
use rayon::prelude::*;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::Instant;
use vigil_contract::Recording;

/// Frames re-rendered per clip by gate.sh's stream-full step.
pub const SPOT_FRAMES: usize = 10;

/// How far a decoded clip frame may be from the same frame rendered again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpotLimits {
    /// Least luma PSNR over the frame, dB.
    pub min_psnr_db: f64,
    /// Largest block mean luma difference (`block_mean_max`), 8-bit levels.
    pub max_block_mean: f64,
}

/// The IR videos' limits: 1.5 times the encode's own worst error, in
/// amplitude, rounded outwards (to 0.5 dB, 0.5 levels). Measured
/// (`encode_error`, 2026-11-14) over all 5,146 frames of the ten published
/// IR clips (CRF 28 and 29) against the lossless frames they were encoded
/// from: luma PSNR 39.62 dB at worst (median 40.8-41.9 per stream), a block
/// mean 5.15 levels off at worst (p99 2.2-3.8 per stream); 39.62 dB less
/// 20·log10 1.5 is 36.10 dB, 1.5 × 5.15 is 7.73 levels. The 1.5 [D] is about
/// the spread of the worst block error between today's streams (3.27 to
/// 5.15, 1.57×), room for a later clip's own worst frame; the CPU reference
/// moves a spot frame's figures far less (it differs from the GPU frames the
/// clips were encoded from by 60-84 dB of luma PSNR at full size), and
/// tools/optics/home_clips.py spot-checks every clip it publishes, so one
/// beyond these limits at matching code is refused there, not at night.
pub const IR_SPOT_LIMITS: SpotLimits = SpotLimits { min_psnr_db: 36.0, max_block_mean: 8.0 };

/// A channel's limits, or None when none have been measured for it (its
/// videos are refused, not spot-checked).
pub fn spot_limits(channel: &str) -> Option<SpotLimits> {
    (channel == "ir").then_some(IR_SPOT_LIMITS)
}

/// Side of the blocks `block_mean_max` compares, pixels: the H.264 macroblock.
pub const BLOCK: usize = 16;

/// The render settings stream.json does not record: vigil_render's
/// `--no-moon`, `--ri` and `--metering` (tools/optics/home_clips.py renders
/// the published clips with their defaults).
#[derive(Clone, Copy, Debug)]
pub struct Unrecorded {
    pub moon: bool,
    pub rel_illum: RelIllum,
    pub metering: Metering,
}

/// Grid indices of the `k` frames spot-checked in a clip of `n` frames from
/// `first`: the middle frames of `k` equal parts (all of them when n ≤ k).
pub fn spot_frames(first: usize, n: usize, k: usize) -> Vec<usize> {
    let k = k.min(n);
    (0..k).map(|j| first + (2 * j + 1) * n / (2 * k)).collect()
}

/// PSNR of two 8-bit planes, dB, peak 255 (infinite when equal).
pub fn psnr_db(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len(), "planes of different sizes");
    let se: u64 = a
        .iter()
        .zip(b)
        .map(|(&x, &y)| {
            let d = x.abs_diff(y) as u64;
            d * d
        })
        .sum();
    if se == 0 {
        return f64::INFINITY;
    }
    let mse = se as f64 / a.len() as f64;
    10.0 * (255.0 * 255.0 / mse).log10()
}

/// Largest difference between the mean of the same `BLOCK` × `BLOCK` block
/// (partial at the right and bottom edges) of two 8-bit planes `w` wide, in
/// levels. A block's mean is what the encoder keeps best, so a change
/// confined to a small part of the frame (a person, an object moved) shows
/// here where the whole-frame PSNR averages it away.
pub fn block_mean_max(a: &[u8], b: &[u8], w: usize) -> f64 {
    assert_eq!(a.len(), b.len(), "planes of different sizes");
    assert!(w > 0 && a.len() % w == 0, "not a plane {w} wide");
    let h = a.len() / w;
    let mut worst = 0.0f64;
    for by in (0..h).step_by(BLOCK) {
        for bx in (0..w).step_by(BLOCK) {
            let (mut d, mut n) = (0i64, 0i64);
            for y in by..(by + BLOCK).min(h) {
                for x in bx..(bx + BLOCK).min(w) {
                    d += a[y * w + x] as i64 - b[y * w + x] as i64;
                    n += 1;
                }
            }
            worst = worst.max((d as f64 / n as f64).abs());
        }
    }
    worst
}

/// ffmpeg arguments writing frames `ks` of `video` (ascending indices into
/// it; every frame when None) to stdout as raw yuv420p, as decoded.
pub fn decoded_args(video: &Path, ks: Option<&[usize]>) -> Vec<String> {
    let mut a: Vec<String> = ["-hide_banner", "-loglevel", "error", "-i", &video.to_string_lossy()]
        .into_iter()
        .map(String::from)
        .collect();
    if let Some(ks) = ks {
        let pick: Vec<String> = ks.iter().map(|k| format!("eq(n\\,{k})")).collect();
        a.extend(["-vf".into(), format!("select={}", pick.join("+")), "-fps_mode".into(), "passthrough".into()]);
    }
    a.extend(["-f", "rawvideo", "-pix_fmt", "yuv420p", "-"].map(String::from));
    a
}

/// ffmpeg arguments writing frames `first .. first + frames` of
/// `frames_dir/%05d.png` to stdout as raw yuv420p after the encode's own
/// filter (`encode::video_filter`): what the encoder was given.
pub fn reference_args(frames_dir: &Path, first: usize, frames: usize, p: &EncodeParams) -> Vec<String> {
    let pattern = frames_dir.join("%05d.png");
    [
        "-hide_banner",
        "-loglevel",
        "error",
        "-framerate",
        &p.fps.to_string(),
        "-start_number",
        &first.to_string(),
        "-i",
        &pattern.to_string_lossy(),
        "-frames:v",
        &frames.to_string(),
        "-vf",
        &encode::video_filter(p.size, p.transfer),
        "-f",
        "rawvideo",
        "-pix_fmt",
        "yuv420p",
        "-",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

/// A channel's video as it was encoded (the filter's size and transfer).
fn params(m: &StreamManifest, channel: &str, v: &Video) -> EncodeParams {
    EncodeParams {
        fps: m.fps,
        crf: v.crf,
        gop: m.encoder.gop,
        preset: m.encoder.preset.clone(),
        size: Some((v.size[0], v.size[1])),
        transfer: transfer(channel),
    }
}

/// Raw yuv420p frames from an ffmpeg child's stdout, one luma plane at a time.
struct Lumas {
    child: Child,
    out: ChildStdout,
    luma: usize,
    frame: Vec<u8>,
    what: String,
}

impl Lumas {
    fn spawn(ffmpeg: &Path, args: &[String], size: [u32; 2], what: String) -> Result<Lumas, String> {
        let mut child = Command::new(ffmpeg)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{}: {e}", ffmpeg.display()))?;
        let out = child.stdout.take().ok_or("ffmpeg: no stdout")?;
        let luma = size[0] as usize * size[1] as usize;
        Ok(Lumas { child, out, luma, frame: vec![0; luma + luma / 2], what })
    }

    /// The next frame's luma plane, or None at the end of the stream.
    fn next(&mut self) -> Result<Option<&[u8]>, String> {
        let mut got = 0;
        while got < self.frame.len() {
            match self.out.read(&mut self.frame[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(format!("{}: {e}", self.what)),
            }
        }
        match got {
            0 => Ok(None),
            n if n == self.frame.len() => Ok(Some(&self.frame[..self.luma])),
            n => Err(format!("{}: a partial frame ({n} of {} bytes)", self.what, self.frame.len())),
        }
    }

    /// Exactly `n` more frames' luma planes, then the end of the stream.
    fn take(&mut self, n: usize) -> Result<Vec<Vec<u8>>, String> {
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            match self.next()? {
                Some(f) => out.push(f.to_vec()),
                None => return Err(format!("{}: {} frames, not {n}", self.what, out.len())),
            }
        }
        if self.next()?.is_some() {
            return Err(format!("{}: more than {n} frames", self.what));
        }
        Ok(out)
    }

    /// Wait for ffmpeg; an error carries its stderr.
    fn finish(self) -> Result<(), String> {
        let Lumas { child, out, what, .. } = self;
        drop(out);
        let done = child.wait_with_output().map_err(|e| format!("{what}: {e}"))?;
        if !done.status.success() {
            return Err(format!("{what}: ffmpeg failed ({}): {}", done.status, String::from_utf8_lossy(&done.stderr).trim()));
        }
        Ok(())
    }
}

/// How far one decoded clip frame's luma is from a reference's.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameError {
    pub clip: String,
    pub channel: String,
    /// Index on the recording's frame grid.
    pub frame: usize,
    /// `psnr_db`, dB.
    pub psnr_db: f64,
    /// `block_mean_max`, levels.
    pub block_mean_max: f64,
}

impl FrameError {
    fn of(clip: &str, channel: &str, frame: usize, decoded: &[u8], reference: &[u8], width: u32) -> FrameError {
        FrameError {
            clip: clip.into(),
            channel: channel.into(),
            frame,
            psnr_db: psnr_db(decoded, reference),
            block_mean_max: block_mean_max(decoded, reference, width as usize),
        }
    }

    /// What is off limits, empty when within them.
    pub fn beyond(&self, l: SpotLimits) -> Vec<String> {
        let mut out = Vec::new();
        if self.psnr_db < l.min_psnr_db {
            out.push(format!("luma PSNR {:.2} dB, below {} dB", self.psnr_db, l.min_psnr_db));
        }
        if self.block_mean_max > l.max_block_mean {
            out.push(format!("a {BLOCK}x{BLOCK} block's mean {:.2} levels off, above {}", self.block_mean_max, l.max_block_mean));
        }
        out
    }
}

/// The encode's own error: every frame of every video of `m` (published in
/// `dir`) against the lossless frames it was encoded from, `frames_dir` as
/// render_stream leaves it (its render.json must describe this stream).
pub fn encode_error(m: &StreamManifest, dir: &Path, frames_dir: &Path, ffmpeg: &Path) -> Result<Vec<FrameError>, String> {
    let meta = FramesMeta::load(frames_dir)?;
    let want = (&m.recording_sha256, m.fps, m.width, m.samples_per_axis, m.seed);
    let have = (&meta.recording_sha256, meta.fps, meta.width, meta.samples_per_axis, meta.seed);
    if want != have {
        return Err(format!(
            "{}: frames of (recording sha256, fps, width, samples, seed) = {have:?}, not the stream's {want:?}",
            frames_dir.display()
        ));
    }
    let mut out = Vec::new();
    for c in &m.clips {
        for (ch, v) in &c.channels {
            let p = params(m, ch, v);
            let video = dir.join(&v.file);
            let mut dec = Lumas::spawn(ffmpeg, &decoded_args(&video, None), v.size, v.file.clone())?;
            let mut lossless = Lumas::spawn(
                ffmpeg,
                &reference_args(&frames_dir.join(ch), c.first_frame, c.frame_count, &p),
                v.size,
                format!("{} frames {}..", frames_dir.join(ch).display(), c.first_frame),
            )?;
            for k in 0..c.frame_count {
                let a = dec.next()?.ok_or_else(|| format!("{}: {k} frames, not {}", v.file, c.frame_count))?;
                let b = lossless.next()?.ok_or_else(|| format!("{}: lossless frame {} missing", v.file, c.first_frame + k))?;
                out.push(FrameError::of(&c.id, ch, c.first_frame + k, a, b, v.size[0]));
            }
            if dec.next()?.is_some() {
                return Err(format!("{}: more than its {} frames", v.file, c.frame_count));
            }
            dec.finish()?;
            lossless.finish()?;
        }
    }
    Ok(out)
}

/// The plain recording a stream was rendered from: `<dir>/<recording id>.json.gz`
/// (or `.json`), with its JSON text, refused unless that text hashes to the
/// stream's `recordingSha256`.
pub fn source_recording(m: &StreamManifest, dir: &Path) -> Result<(PathBuf, Recording), String> {
    let path = [".json.gz", ".json"]
        .iter()
        .map(|ext| dir.join(format!("{}{ext}", m.recording)))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            format!(
                "no {}/{}.json.gz: the spot check renders from the plain recording the clips were rendered from (sha256 {})",
                dir.display(),
                m.recording,
                m.recording_sha256
            )
        })?;
    let text = super::source::read_text(&path)?;
    let sha = super::sha256_hex(text.as_bytes());
    if sha != m.recording_sha256 {
        return Err(format!(
            "{}: its JSON hashes to {sha}, not {} (the recording the clips were rendered from)",
            path.display(),
            m.recording_sha256
        ));
    }
    let rec = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((path, rec))
}

/// Spot-check the clips of `m` (published in `dir`) against `source`, the
/// plain recording they were rendered from (`source_recording`): `k` frames
/// per clip (`spot_frames`) rendered on the CPU reference into `scratch` at
/// the stream's settings and `flags`, each compared with its decoded clip
/// frame. Returns every comparison and the problems: a frame beyond its
/// channel's limits (`spot_limits`), a channel without them.
#[allow(clippy::too_many_arguments)]
pub fn spot_check(
    source: &Recording,
    m: &StreamManifest,
    dir: &Path,
    ffmpeg: &Path,
    scratch: &Path,
    k: usize,
    flags: Unrecorded,
    log: &(dyn Fn(&str) + Sync),
) -> Result<(Vec<FrameError>, Vec<String>), String> {
    let backend = crate::backend::get();
    if backend != crate::backend::Backend::Cpu {
        return Err(format!("the spot check renders on the CPU reference, not the {} backend", backend.name()));
    }
    let span = super::clips::span(source)?;
    if span != (m.recording_t0, m.recording_t_end) {
        return Err(format!(
            "the recording spans {span:?} s, the stream's grid ({}, {}) s",
            m.recording_t0, m.recording_t_end
        ));
    }
    let (binning, w, h) = schedule::binning_for_width(m.width)?;
    if (w, h) != (m.width, m.height) {
        return Err(format!("stream.json's {}x{} frames are not the {w}x{h} of its width", m.width, m.height));
    }
    let o = StreamOptions {
        fps: m.fps,
        width: m.width,
        samples_per_axis: m.samples_per_axis,
        seed: m.seed,
        moon: flags.moon,
        rel_illum: flags.rel_illum,
        metering: flags.metering,
        clips: Vec::new(),
        ir_size: super::WEB_IR_SIZE,
        display_size: super::WEB_DISPLAY_SIZE,
        vmaf_threshold: m.quality.threshold,
        frames_dir: scratch.to_path_buf(),
        out: dir.to_path_buf(),
        ffmpeg: ffmpeg.to_path_buf(),
        preset: m.encoder.preset.clone(),
        encode_only: false,
        recording_sha256: m.recording_sha256.clone(),
    };
    let grid = schedule::frame_times(span.0, span.1, m.fps as f64);
    let mut problems = Vec::new();
    let mut needed = BTreeSet::new();
    for c in &m.clips {
        if c.first_frame + c.frame_count > grid.len() {
            return Err(format!("clip {}: frames {}.. run past the grid's {}", c.id, c.first_frame, grid.len()));
        }
        for ch in c.channels.keys() {
            if spot_limits(ch).is_none() {
                problems.push(format!("clip {}: no spot limits have been measured for {ch} videos", c.id));
            }
        }
        needed.extend(spot_frames(c.first_frame, c.frame_count, k));
    }
    let rig = Rig::new(source, &o, binning, w, h)?;
    for ch in super::CHANNELS {
        let d = scratch.join(ch);
        std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let start = Instant::now();
    let frames: Vec<usize> = needed.into_iter().collect();
    frames.par_iter().try_for_each(|&i| -> Result<(), String> {
        let (img, exp) = rig.frame(source, &o, grid[i])?;
        rig.write(scratch, i, &img, &exp, m.display.depth_max_m)
    })?;
    log(&format!(
        "spot: {} frames of {} clips rendered again on the CPU reference in {:.0} s",
        frames.len(),
        m.clips.len(),
        start.elapsed().as_secs_f64()
    ));
    let mut out = Vec::new();
    for c in &m.clips {
        let spots = spot_frames(c.first_frame, c.frame_count, k);
        let ks: Vec<usize> = spots.iter().map(|i| i - c.first_frame).collect();
        for (ch, v) in &c.channels {
            let Some(limits) = spot_limits(ch) else { continue };
            let p = params(m, ch, v);
            let mut dec = Lumas::spawn(ffmpeg, &decoded_args(&dir.join(&v.file), Some(&ks)), v.size, v.file.clone())?;
            let decoded = dec.take(ks.len())?;
            dec.finish()?;
            for (&i, a) in spots.iter().zip(&decoded) {
                let mut again = Lumas::spawn(ffmpeg, &reference_args(&scratch.join(ch), i, 1, &p), v.size, format!("spot frame {i}"))?;
                let b = again.take(1)?;
                again.finish()?;
                let e = FrameError::of(&c.id, ch, i, a, &b[0], v.size[0]);
                log(&format!(
                    "  {}: frame {i} (video frame {}): luma PSNR {:.2} dB, block mean off by {:.2} (limits {} dB, {})",
                    v.file,
                    i - c.first_frame,
                    e.psnr_db,
                    e.block_mean_max,
                    limits.min_psnr_db,
                    limits.max_block_mean
                ));
                let beyond = e.beyond(limits);
                if !beyond.is_empty() {
                    problems.push(format!(
                        "{}: frame {i} (video frame {}) against the frame rendered again on the CPU: {}, beyond the encode's own error: the clip is not what the code renders (re-render it)",
                        v.file,
                        i - c.first_frame,
                        beyond.join(", ")
                    ));
                }
                out.push(e);
            }
        }
    }
    Ok((out, problems))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spot_frames_are_the_middles_of_equal_parts() {
        // apartment 1's hero: 221 frames from 1606.
        assert_eq!(spot_frames(1606, 221, 3), [1642, 1716, 1790]);
        assert_eq!(spot_frames(0, 10, 1), [5]);
        assert_eq!(spot_frames(7, 2, 3), [7, 8]);
        for (n, k) in [(701, 3), (400, 3), (519, 5), (3, 3)] {
            let f = spot_frames(100, n, k);
            assert_eq!(f.len(), k.min(n));
            assert!(f.windows(2).all(|w| w[0] < w[1]) && f[0] >= 100 && *f.last().unwrap() < 100 + n);
        }
    }

    #[test]
    fn psnr_of_8_bit_planes() {
        let a = vec![100u8; 1000];
        assert_eq!(psnr_db(&a, &a), f64::INFINITY);
        // Every sample one level off: MSE 1, 20·log10(255) = 48.13 dB.
        let b = vec![101u8; 1000];
        assert!((psnr_db(&a, &b) - 48.1308).abs() < 1e-3);
        // Half of them 10 levels off: MSE 50.
        let c: Vec<u8> = (0..1000).map(|i| if i % 2 == 0 { 110 } else { 100 }).collect();
        assert!((psnr_db(&a, &c) - 10.0 * (65025.0f64 / 50.0).log10()).abs() < 1e-9);
    }

    #[test]
    fn only_measured_channels_have_limits() {
        let ir = spot_limits("ir").unwrap();
        assert!(ir.min_psnr_db.is_finite() && ir.min_psnr_db > 0.0);
        assert!(ir.max_block_mean.is_finite() && ir.max_block_mean > 0.0);
        for ch in ["depth", "seg", "privacy"] {
            assert_eq!(spot_limits(ch), None);
        }
    }

    #[test]
    fn block_means_over_macroblocks_partial_at_the_edges() {
        // 40 x 20: blocks of 16 x 16, 8 x 16, 16 x 4 and 8 x 4 at the edges.
        let (w, h) = (40, 20);
        let a = vec![100u8; w * h];
        assert_eq!(block_mean_max(&a, &a, w), 0.0);
        let up: Vec<u8> = a.iter().map(|v| v + 1).collect();
        assert_eq!(block_mean_max(&a, &up, w), 1.0);
        // +10 on one pixel of the 8 x 4 corner block: its mean moves 10/32.
        let mut corner = a.clone();
        corner[(h - 1) * w + w - 1] = 110;
        assert!((block_mean_max(&a, &corner, w) - 10.0 / 32.0).abs() < 1e-12);
        // ±10 alternating inside every block: no block's mean moves.
        let wiggle: Vec<u8> = (0..w * h).map(|i| if (i % w + i / w) % 2 == 0 { 110 } else { 90 }).collect();
        assert_eq!(block_mean_max(&a, &wiggle, w), 0.0);
    }

    #[test]
    fn a_local_change_the_frame_psnr_averages_away_is_caught_by_its_block() {
        // A 960 x 540 frame, one 16 x 16 block a level past the block limit brighter (a figure
        // in a corner): the whole-frame PSNR stays near 60 dB, far inside its limit.
        let (w, h) = (960usize, 540usize);
        let shift = IR_SPOT_LIMITS.max_block_mean.ceil() as u8 + 1;
        let reference = vec![80u8; w * h];
        let mut decoded = reference.clone();
        for y in 0..16 {
            for x in 0..16 {
                decoded[y * w + x] = 80 + shift;
            }
        }
        let e = FrameError::of("hero", "ir", 1716, &decoded, &reference, w as u32);
        assert!(e.psnr_db > 55.0 && e.psnr_db > IR_SPOT_LIMITS.min_psnr_db, "{}", e.psnr_db);
        assert_eq!(e.block_mean_max, shift as f64);
        let beyond = e.beyond(IR_SPOT_LIMITS);
        assert_eq!(beyond.len(), 1, "{beyond:?}");
        assert!(beyond[0].contains("block"), "{beyond:?}");
        // The same frame within the encode's error passes.
        let ok = FrameError::of("hero", "ir", 1716, &reference, &reference, w as u32);
        assert!(ok.beyond(IR_SPOT_LIMITS).is_empty());
    }

    #[test]
    fn decodes_and_references_through_the_encodes_filter() {
        let all = decoded_args(Path::new("/s/hero/ir.mp4"), None);
        assert!(!all.contains(&"-vf".to_string()));
        assert_eq!(all[all.len() - 5..], ["-f", "rawvideo", "-pix_fmt", "yuv420p", "-"]);
        let some = decoded_args(Path::new("/s/hero/ir.mp4"), Some(&[36, 110, 184]));
        let vf = some.iter().position(|a| a == "-vf").unwrap();
        assert_eq!(some[vf + 1], "select=eq(n\\,36)+eq(n\\,110)+eq(n\\,184)");
        assert_eq!(some[vf + 2..vf + 4], ["-fps_mode", "passthrough"]);
        let p = EncodeParams {
            fps: 10,
            crf: 28,
            gop: 10,
            preset: "slow".into(),
            size: Some((1152, 648)),
            transfer: encode::Transfer::Gamma22,
        };
        let r = reference_args(Path::new("/f/ir"), 1716, 1, &p);
        let at = |flag: &str| r[r.iter().position(|a| a == flag).unwrap() + 1].clone();
        assert_eq!(at("-start_number"), "1716");
        assert_eq!(at("-frames:v"), "1");
        assert_eq!(at("-i"), "/f/ir/%05d.png");
        // The very filter the encode and the VMAF reference use.
        assert_eq!(at("-vf"), encode::video_filter(Some((1152, 648)), encode::Transfer::Gamma22));
        assert_eq!(r[r.len() - 5..], ["-f", "rawvideo", "-pix_fmt", "yuv420p", "-"]);
    }
}
