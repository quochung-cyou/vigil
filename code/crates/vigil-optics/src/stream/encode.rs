//! H.264 encoding of a PNG frame sequence with ffmpeg, and a decode check.
//!
//! Constant frame rate, frame i at presentation time i/fps exactly: no
//! B-frames (no composition offset or edit list), a keyframe every `gop`
//! frames so a seek decodes at most gop − 1 frames, yuv420p for every
//! browser, the index at the front (+faststart) so playback starts before
//! the file has downloaded.

use std::path::Path;
use std::process::Command;

/// Default ffmpeg binary (static build with libx264): ffmpeg-7.0.2 in the home folder's
/// tools/ffmpeg, as tools/optics/home_clips.py's DEFAULT_FFMPEG.
pub fn default_ffmpeg() -> String {
    format!("{}/tools/ffmpeg/ffmpeg-7.0.2", std::env::var("HOME").unwrap_or_default())
}

/// File name of frame `i` in a channel's frame directory.
pub fn frame_file(i: usize) -> String {
    format!("{i:05}.png")
}

/// Default x264 preset.
pub const DEFAULT_PRESET: &str = "slow";

/// Transfer function of a channel's 8-bit PNG frames, so resampling happens
/// in linear light (averaging gamma-encoded values darkens edges and noise).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    /// A pure 2.2 power: the IR tone map, 255·(DN/full scale)^(1/2.2).
    Gamma22,
    /// sRGB: the display palettes (depth, segmentation, privacy).
    Srgb,
}

impl Transfer {
    /// zscale's name of the transfer (`transferin=`/`transfer=`).
    pub fn zscale(self) -> &'static str {
        match self {
            Transfer::Gamma22 => "bt470m",
            Transfer::Srgb => "iec61966-2-1",
        }
    }

    /// ffmpeg's name of the same transfer for the H.264 VUI tag (`-color_trc`):
    /// the BT.470 System M curve is "gamma22" there.
    pub fn vui(self) -> &'static str {
        match self {
            Transfer::Gamma22 => "gamma22",
            Transfer::Srgb => "iec61966-2-1",
        }
    }
}

/// x264 settings for one channel.
#[derive(Clone, Debug, PartialEq)]
pub struct EncodeParams {
    pub fps: u32,
    pub crf: u32,
    /// Keyframe interval, frames (one per second keeps seeks cheap).
    pub gop: u32,
    /// x264 preset (slower = smaller at the same CRF).
    pub preset: String,
    /// Output size, or None for the frames' own size.
    pub size: Option<(u32, u32)>,
    pub transfer: Transfer,
}

/// The -vf chain: with a size, a Lanczos downscale in linear light (zscale
/// linearises with the frames' transfer, resamples, re-encodes); then
/// BT.709 limited-range 4:2:0, the colour every browser decodes untagged HD
/// video as, and which the output is tagged with.
///
/// Frames go through 8-bit RGB first: a greyscale PNG converted straight to
/// planar float RGB reaches zscale with wrong colour planes (measured: grey
/// IR came out green, U ≈ 46 / V ≈ 36 instead of 128). The PNGs are full
/// range, said explicitly.
pub fn video_filter(size: Option<(u32, u32)>, transfer: Transfer) -> String {
    let t = transfer.zscale();
    let input = "format=rgb24,format=gbrpf32le,zscale=rangein=full:";
    let to_yuv = format!("transfer={t}:matrix=709:range=limited:npl=100,format=yuv420p");
    match size {
        Some((w, h)) => format!(
            "{input}transferin={t}:transfer=linear:npl=100,\
             zscale=w={w}:h={h}:filter=lanczos,zscale=transferin=linear:{to_yuv}"
        ),
        None => format!("{input}transferin={t}:{to_yuv}"),
    }
}

/// ffmpeg arguments encoding frames `0 .. frames` of `frames_dir/%05d.png` into `out`.
pub fn ffmpeg_args(frames_dir: &Path, frames: usize, p: &EncodeParams, out: &Path) -> Vec<String> {
    ffmpeg_args_from(frames_dir, 0, frames, p, out)
}

/// ffmpeg arguments encoding frames `first .. first + frames` of `frames_dir/%05d.png`
/// into `out` (other frames in the directory are ignored).
pub fn ffmpeg_args_from(frames_dir: &Path, first: usize, frames: usize, p: &EncodeParams, out: &Path) -> Vec<String> {
    let (fps, crf, gop) = (p.fps, p.crf, p.gop);
    let pattern = frames_dir.join("%05d.png");
    let filter = video_filter(p.size, p.transfer);
    [
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-framerate",
        &fps.to_string(),
        "-start_number",
        &first.to_string(),
        "-i",
        &pattern.to_string_lossy(),
        "-frames:v",
        &frames.to_string(),
        "-an",
        "-vf",
        &filter,
        "-c:v",
        "libx264",
        "-preset",
        &p.preset,
        "-crf",
        &crf.to_string(),
        "-pix_fmt",
        "yuv420p",
        "-g",
        &gop.to_string(),
        "-keyint_min",
        &gop.to_string(),
        "-sc_threshold",
        "0",
        "-bf",
        "0",
        "-r",
        &fps.to_string(),
        "-fps_mode",
        "cfr",
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_range",
        "tv",
        "-color_trc",
        p.transfer.vui(),
        "-movflags",
        "+faststart",
        &out.to_string_lossy(),
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

/// The quality metric every video is chosen and checked by.
pub const VMAF_METRIC: &str = "VMAF (libvmaf, model vmaf_v0.6.1), mean over the clip's frames, of the decoded video against the lossless frames passed through the same scaling and colour conversion; luma only";

/// ffmpeg arguments printing the mean VMAF of `video` against frames
/// `first .. first + frames` of `frames_dir` (the reference goes through
/// the same `video_filter` as the encode, so only the codec is measured).
pub fn vmaf_args(frames_dir: &Path, first: usize, frames: usize, p: &EncodeParams, video: &Path) -> Vec<String> {
    let pattern = frames_dir.join("%05d.png");
    let lavfi = format!(
        "[1:v]{}[ref];[0:v]format=yuv420p[dist];[dist][ref]libvmaf=n_threads=8",
        video_filter(p.size, p.transfer)
    );
    [
        "-hide_banner",
        "-nostats",
        "-i",
        &video.to_string_lossy(),
        "-framerate",
        &p.fps.to_string(),
        "-start_number",
        &first.to_string(),
        "-i",
        &pattern.to_string_lossy(),
        "-frames:v",
        &frames.to_string(),
        "-lavfi",
        &lavfi,
        "-f",
        "null",
        "-",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

/// The score libvmaf prints ("VMAF score: 93.406480").
pub fn parse_vmaf(log: &str) -> Option<f64> {
    log.lines().rev().find_map(|l| l.split("VMAF score:").nth(1).and_then(|s| s.trim().parse().ok()))
}

/// Measured mean VMAF (`vmaf_args`); libvmaf logs to stderr.
pub fn vmaf(ffmpeg: &Path, frames_dir: &Path, first: usize, frames: usize, p: &EncodeParams, video: &Path) -> Result<f64, String> {
    let out = Command::new(ffmpeg)
        .args(vmaf_args(frames_dir, first, frames, p, video))
        .output()
        .map_err(|e| format!("{}: {e}", ffmpeg.display()))?;
    let log = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        return Err(format!("ffmpeg VMAF failed ({}): {}", out.status, log.trim()));
    }
    parse_vmaf(&log).ok_or_else(|| format!("{}: no VMAF score in ffmpeg's output (needs libvmaf)", video.display()))
}

/// The highest CRF in `crf_range` whose encode keeps mean VMAF ≥ `threshold`,
/// found by bisection (VMAF falls as CRF rises), encoded into `out`. Each
/// probe encodes the clip into `probe_dir` and measures it; the chosen
/// encode is moved to `out`. Returns (crf, measured VMAF). Errors if even
/// the lowest CRF misses the threshold.
#[allow(clippy::too_many_arguments)]
pub fn encode_at_quality(
    ffmpeg: &Path,
    frames_dir: &Path,
    first: usize,
    frames: usize,
    base: &EncodeParams,
    out: &Path,
    probe_dir: &Path,
    threshold: f64,
    crf_range: [u32; 2],
    log: &(dyn Fn(&str) + Sync),
) -> Result<(u32, f64), String> {
    std::fs::create_dir_all(probe_dir).map_err(|e| format!("{}: {e}", probe_dir.display()))?;
    let mut measured = std::collections::BTreeMap::new();
    let mut probe = |crf: u32| -> Result<f64, String> {
        if let Some(&v) = measured.get(&crf) {
            return Ok(v);
        }
        let p = EncodeParams { crf, ..base.clone() };
        let file = probe_dir.join(format!("crf{crf}.mp4"));
        run(ffmpeg, &ffmpeg_args_from(frames_dir, first, frames, &p, &file))?;
        let v = vmaf(ffmpeg, frames_dir, first, frames, &p, &file)?;
        let bytes = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
        log(&format!("    CRF {crf}: VMAF {v:.2}, {:.2} MB", bytes as f64 / 1e6));
        measured.insert(crf, v);
        Ok(v)
    };
    let [mut lo, mut hi] = crf_range;
    let at_lo = probe(lo)?;
    if at_lo < threshold {
        return Err(format!("{}: VMAF {at_lo:.2} at CRF {lo} already misses the threshold {threshold}", out.display()));
    }
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if probe(mid)? >= threshold {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let chosen = probe(lo)?;
    let file = probe_dir.join(format!("crf{lo}.mp4"));
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::rename(&file, out).or_else(|_| std::fs::copy(&file, out).map(|_| ())).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok((lo, chosen))
}

/// Run ffmpeg with `args`; an error carries its stderr.
pub fn run(ffmpeg: &Path, args: &[String]) -> Result<String, String> {
    let out = Command::new(ffmpeg)
        .args(args)
        .output()
        .map_err(|e| format!("{}: {e}", ffmpeg.display()))?;
    if !out.status.success() {
        return Err(format!(
            "ffmpeg failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Arguments that decode the whole video and report progress on stdout.
pub fn decode_args(video: &Path) -> Vec<String> {
    [
        "-hide_banner",
        "-v",
        "error",
        "-nostats",
        "-i",
        &video.to_string_lossy(),
        "-map",
        "0:v:0",
        "-f",
        "null",
        "-progress",
        "pipe:1",
        "-",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

/// The last `frame=N` of ffmpeg's `-progress` output.
pub fn decoded_frames(progress: &str) -> Option<usize> {
    progress
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix("frame=").and_then(|n| n.trim().parse().ok()))
}

/// Decode `video` fully (errors fail) and return its frame count.
pub fn count_frames(ffmpeg: &Path, video: &Path) -> Result<usize, String> {
    let progress = run(ffmpeg, &decode_args(video))?;
    decoded_frames(&progress).ok_or_else(|| format!("{}: no frames decoded", video.display()))
}

/// ffmpeg arguments printing frame `n`'s signal statistics (mean U, V) to stdout.
pub fn chroma_args(video: &Path, n: usize) -> Vec<String> {
    [
        "-hide_banner",
        "-v",
        "error",
        "-i",
        &video.to_string_lossy(),
        "-vf",
        &format!("select=eq(n\\,{n}),signalstats,metadata=mode=print:file=-"),
        "-frames:v",
        "1",
        "-f",
        "null",
        "-",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

/// Mean (U, V) from `chroma_args` output.
pub fn parse_chroma(out: &str) -> Option<(f64, f64)> {
    let get = |key: &str| {
        out.lines()
            .find_map(|l| l.trim().strip_prefix(key)?.parse::<f64>().ok())
    };
    Some((
        get("lavfi.signalstats.UAVG=")?,
        get("lavfi.signalstats.VAVG=")?,
    ))
}

/// Largest allowed distance of a grey channel's mean chroma from neutral (128), code values.
pub const GREY_CHROMA_TOLERANCE: f64 = 2.0;

/// A problem if a channel that must be grey (IR) has coloured chroma.
pub fn grey_chroma_problem(file: &str, (u, v): (f64, f64)) -> Option<String> {
    let off = (u - 128.0).abs().max((v - 128.0).abs());
    (off > GREY_CHROMA_TOLERANCE).then(|| {
        format!("{file}: mean chroma U {u:.1} / V {v:.1}, but grey IR must be neutral (128 ± {GREY_CHROMA_TOLERANCE})")
    })
}

/// Mean (U, V) of frame `n` of `video`.
pub fn mean_chroma(ffmpeg: &Path, video: &Path, n: usize) -> Result<(f64, f64), String> {
    let out = run(ffmpeg, &chroma_args(video, n))?;
    parse_chroma(&out)
        .ok_or_else(|| format!("{}: no signal statistics for frame {n}", video.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn after<'a>(args: &'a [String], flag: &str) -> &'a str {
        let i = args
            .iter()
            .position(|a| a == flag)
            .unwrap_or_else(|| panic!("no {flag}"));
        &args[i + 1]
    }

    #[test]
    fn downscales_in_linear_light_and_tags_bt709() {
        let web = video_filter(Some((1280, 720)), Transfer::Gamma22);
        assert_eq!(
            web,
            "format=rgb24,format=gbrpf32le,zscale=rangein=full:transferin=bt470m:transfer=linear:npl=100,\
             zscale=w=1280:h=720:filter=lanczos,\
             zscale=transferin=linear:transfer=bt470m:matrix=709:range=limited:npl=100,format=yuv420p"
        );
        // Full size: no resampling, only the BT.709 conversion with the same transfer.
        let full = video_filter(None, Transfer::Srgb);
        assert_eq!(
            full,
            "format=rgb24,format=gbrpf32le,zscale=rangein=full:transferin=iec61966-2-1:\
             transfer=iec61966-2-1:matrix=709:range=limited:npl=100,format=yuv420p"
        );
        let p = EncodeParams {
            fps: 10,
            crf: 30,
            gop: 10,
            preset: "slow".into(),
            size: Some((960, 540)),
            transfer: Transfer::Srgb,
        };
        let a = ffmpeg_args_from(
            &PathBuf::from("/f/seg"),
            0,
            4199,
            &p,
            &PathBuf::from("/o/seg.mp4"),
        );
        assert!(after(&a, "-vf").contains("w=960:h=540:filter=lanczos"));
        assert_eq!(after(&a, "-colorspace"), "bt709");
        assert_eq!(after(&a, "-color_range"), "tv");
        assert_eq!(after(&a, "-color_trc"), "iec61966-2-1");
    }

    #[test]
    fn measures_vmaf_against_the_frames_through_the_same_filter() {
        assert_eq!(parse_vmaf("x\n[Parsed_libvmaf_3 @ 0x5] VMAF score: 93.406480\n"), Some(93.40648));
        assert_eq!(parse_vmaf("no score here"), None);
        let p = EncodeParams {
            fps: 10,
            crf: 28,
            gop: 10,
            preset: "slow".into(),
            size: Some((1280, 720)),
            transfer: Transfer::Gamma22,
        };
        let a = vmaf_args(&PathBuf::from("/f/ir"), 433, 168, &p, &PathBuf::from("/o/ir.mp4"));
        assert_eq!(after(&a, "-start_number"), "433");
        assert_eq!(after(&a, "-frames:v"), "168");
        let lavfi = after(&a, "-lavfi");
        assert!(lavfi.contains(&video_filter(p.size, p.transfer)), "{lavfi}");
        assert!(lavfi.ends_with("libvmaf=n_threads=8"), "{lavfi}");
        let e = ffmpeg_args_from(&PathBuf::from("/f/ir"), 433, 168, &p, &PathBuf::from("/o/ir.mp4"));
        assert_eq!(after(&e, "-start_number"), "433");
    }

    #[test]
    fn reads_mean_chroma_and_flags_coloured_grey() {
        let out = "frame:0    pts:6400  pts_time:64\nlavfi.signalstats.YAVG=138.2\nlavfi.signalstats.UAVG=46.47\nlavfi.signalstats.VAVG=35.89\n";
        assert_eq!(parse_chroma(out), Some((46.47, 35.89)));
        assert_eq!(parse_chroma("frame:0\n"), None);
        assert!(grey_chroma_problem("ir.mp4", (46.47, 35.89))
            .unwrap()
            .contains("U 46.5 / V 35.9"));
        assert_eq!(grey_chroma_problem("ir.mp4", (128.0, 129.5)), None);
        let a = chroma_args(&PathBuf::from("/o/ir.mp4"), 2099);
        assert!(after(&a, "-vf").starts_with("select=eq(n\\,2099),signalstats"));
    }

    #[test]
    fn encodes_constant_rate_seekable_h264() {
        let p = EncodeParams {
            fps: 5,
            crf: 28,
            gop: 5,
            preset: "slower".into(),
            size: None,
            transfer: Transfer::Gamma22,
        };
        let a = ffmpeg_args_from(
            &PathBuf::from("/f/ir"),
            0,
            2100,
            &p,
            &PathBuf::from("/o/ir.mp4"),
        );
        assert_eq!(after(&a, "-preset"), "slower");
        assert_eq!(after(&a, "-color_trc"), "gamma22");
        assert_eq!(after(&a, "-frames:v"), "2100");
        assert_eq!(after(&a, "-framerate"), "5");
        assert_eq!(after(&a, "-i"), "/f/ir/%05d.png");
        assert_eq!(after(&a, "-c:v"), "libx264");
        assert_eq!(after(&a, "-crf"), "28");
        assert_eq!(after(&a, "-pix_fmt"), "yuv420p");
        assert_eq!(after(&a, "-g"), "5");
        assert_eq!(after(&a, "-keyint_min"), "5");
        assert_eq!(after(&a, "-bf"), "0");
        assert_eq!(after(&a, "-r"), "5");
        assert_eq!(after(&a, "-fps_mode"), "cfr");
        assert_eq!(after(&a, "-movflags"), "+faststart");
        assert!(a.contains(&"-an".to_string()));
        assert_eq!(a.last().unwrap(), "/o/ir.mp4");
        // Input options precede the input.
        assert!(a.iter().position(|x| x == "-framerate") < a.iter().position(|x| x == "-i"));
    }

    #[test]
    fn frame_files_match_the_input_pattern() {
        assert_eq!(frame_file(0), "00000.png");
        assert_eq!(frame_file(2099), "02099.png");
    }

    #[test]
    fn reads_the_last_progress_frame_count() {
        let p = "frame=120\nfps=0.0\nprogress=continue\nframe=2100\nprogress=end\n";
        assert_eq!(decoded_frames(p), Some(2100));
        assert_eq!(decoded_frames("progress=end\n"), None);
        let d = decode_args(&PathBuf::from("/o/ir.mp4"));
        assert_eq!(after(&d, "-i"), "/o/ir.mp4");
        assert_eq!(after(&d, "-progress"), "pipe:1");
    }
}
