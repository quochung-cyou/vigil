//! stream.json (`vigil-stream/2`): which parts of a recording the site can
//! play as camera video, and how each video was made.
//!
//! The recording has one frame grid, t_i = recordingT0 + i/fps. A clip is a
//! run of that grid: frames firstFrame .. firstFrame + frameCount, so its
//! frame k was taken at t0 + k/fps and sits at video time k/fps (playback
//! time t maps to video time t − t0 inside [t0, t0 + durationS)). Outside
//! every clip there is no camera video. Each clip carries some channels;
//! each channel's video records its file, size, sha256, pixel size, the CRF
//! it was encoded at and the quality measured for it (`QualityRule`).

use super::clips::{EpisodeRef, Purpose};
use super::schedule::frame_times;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use vigil_contract::{MonoS, Recording};

pub const FORMAT: &str = "vigil-stream/2";

/// The four channels, in a fixed order.
pub const CHANNELS: [&str; 4] = ["ir", "depth", "seg", "privacy"];

/// The H.264 settings every video shares (the CRF is per video).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Encoder {
    pub codec: String,
    pub pix_fmt: String,
    /// Frames per keyframe interval.
    pub gop: u32,
    pub b_frames: u32,
    pub preset: String,
}

/// How each video's bitrate was chosen: the highest CRF in `crfRange` whose
/// mean VMAF against the lossless frames (scaled to the video's size by the
/// same filter) is at least `threshold`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityRule {
    pub metric: String,
    pub threshold: f64,
    pub crf_range: [u32; 2],
}

/// One channel's video of a clip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Video {
    /// Path relative to the stream directory.
    pub file: String,
    pub bytes: u64,
    /// sha256 (hex) of the file.
    pub sha256: String,
    /// [width, height], pixels.
    pub size: [u32; 2],
    pub crf: u32,
    /// Measured mean VMAF (`QualityRule::metric`).
    pub vmaf: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    pub purpose: Purpose,
    /// The recorded alarm episodes the clip shows (episode clips).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub episodes: Vec<EpisodeRef>,
    /// Index of the clip's first frame on the recording's grid.
    pub first_frame: usize,
    /// Recording time of the clip's first frame, s.
    pub t0: f64,
    pub frame_count: usize,
    /// frameCount / fps, s.
    pub duration_s: f64,
    /// Channel → its video.
    pub channels: BTreeMap<String, Video>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Display {
    /// Segmentation colours by class name, and class id → name.
    pub seg: BTreeMap<String, [u8; 3]>,
    pub classes: BTreeMap<u8, String>,
    /// Depth ramp stops near → far over [0, depthMaxM]; colour of "no surface".
    pub depth_ramp: Vec<[u8; 3]>,
    pub depth_none: [u8; 3],
    pub depth_max_m: f64,
    pub ir: String,
    pub privacy: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamManifest {
    pub format: String,
    pub generator: String,
    /// Recording id the frames were rendered from.
    pub recording: String,
    /// sha256 (hex) of the exact recording file rendered (`--check` and the
    /// website compare it with the recording they hold).
    pub recording_sha256: String,
    /// The recording's frame grid: rate and first and last frame time, s.
    pub fps: u32,
    pub recording_t0: f64,
    pub recording_t_end: f64,
    /// Rendered frame size (each video states its own, scaled, size).
    pub width: u32,
    pub height: u32,
    pub encoder: Encoder,
    pub quality: QualityRule,
    pub clips: Vec<Clip>,
    pub display: Display,
    /// Native pixels summed per output pixel along each axis.
    pub binning: u32,
    pub samples_per_axis: u32,
    pub seed: u64,
    /// How the frames were made (physics, metering), short notes.
    pub notes: Vec<String>,
}

/// A problem unless the stream was rendered from the recording whose file
/// hashes to `sha256` (hex).
pub fn recording_hash_problem(m: &StreamManifest, sha256: &str) -> Option<String> {
    (m.recording_sha256 != sha256).then(|| {
        format!(
            "rendered from recording sha256 {:?}, but the recording given hashes to {sha256}: re-render",
            m.recording_sha256
        )
    })
}

/// sha256 (hex) of a file's contents.
pub fn file_sha256(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(super::sha256_hex(&bytes))
}

/// Problems with a stream directory against its recording (empty = valid),
/// without decoding: the format, the recording's id and frame grid, every
/// clip on that grid with known channels, every video present with its
/// recorded size and sha256 and at the stated quality, and (if any clip is
/// an episode clip) every recorded episode shown by one. `decoded` (frames
/// decoded per file, when the caller decoded them) must equal each clip's
/// frame count.
pub fn check(m: &StreamManifest, rec: &Recording, dir: &Path, decoded: &BTreeMap<String, usize>) -> Vec<String> {
    let mut p = Vec::new();
    if m.format != FORMAT {
        p.push(format!("format {:?}, expected {FORMAT:?}", m.format));
        return p;
    }
    if m.recording != rec.meta.id {
        p.push(format!("rendered from {:?}, recording is {:?}", m.recording, rec.meta.id));
    }
    let (Some(first), Some(last)) = (rec.frames.first(), rec.frames.last()) else {
        p.push("recording has no frames".into());
        return p;
    };
    let (t0, t_end) = (MonoS::from_f32(first.t).secs(), MonoS::from_f32(last.t).secs());
    // Published stream.json files wrote the span as `t as f64` (the f32's exact
    // value), these read it through MonoS::from_f32 (its shortest decimal): two
    // clocks for one f32 time, so they are compared within the cross-clock slack.
    let off = |a: f64, b: f64| (a - b).abs() > vigil_core::tick::cross_clock_slack_s(b);
    if off(m.recording_t0, t0) || off(m.recording_t_end, t_end) {
        p.push(format!(
            "recording span [{}, {}] s, the recording has [{t0}, {t_end}] s",
            m.recording_t0, m.recording_t_end
        ));
    }
    let fps = m.fps.max(1) as f64;
    let grid = frame_times(t0, t_end, fps).len();
    if m.clips.is_empty() {
        p.push("no clips".into());
    }
    let mut ids = BTreeSet::new();
    for c in &m.clips {
        let tag = format!("clip {}", c.id);
        if !ids.insert(c.id.as_str()) {
            p.push(format!("{tag}: id used twice"));
        }
        if c.frame_count == 0 || c.first_frame + c.frame_count > grid {
            p.push(format!("{tag}: frames {}..{} outside the recording's {grid}", c.first_frame, c.first_frame + c.frame_count));
        }
        if (c.t0 - (t0 + c.first_frame as f64 / fps)).abs() > 1e-6 {
            p.push(format!("{tag}: t0 {} is not frame {} of the grid", c.t0, c.first_frame));
        }
        if (c.duration_s - c.frame_count as f64 / fps).abs() > 1e-6 {
            p.push(format!("{tag}: durationS {} but frameCount/fps = {}", c.duration_s, c.frame_count as f64 / fps));
        }
        if c.channels.is_empty() {
            p.push(format!("{tag}: no channels"));
        }
        for (ch, v) in &c.channels {
            if !CHANNELS.contains(&ch.as_str()) {
                p.push(format!("{tag}: unknown channel {ch:?}"));
            }
            match std::fs::metadata(dir.join(&v.file)) {
                Err(e) => p.push(format!("{}: {e}", v.file)),
                Ok(md) if md.len() != v.bytes => p.push(format!("{}: {} bytes, manifest says {}", v.file, md.len(), v.bytes)),
                Ok(_) => match file_sha256(&dir.join(&v.file)) {
                    Ok(got) if got == v.sha256 => {}
                    Ok(got) => p.push(format!("{}: sha256 {got}, manifest says {}", v.file, v.sha256)),
                    Err(e) => p.push(e),
                },
            }
            if !(v.vmaf >= m.quality.threshold) {
                p.push(format!("{}: VMAF {} below the threshold {}", v.file, v.vmaf, m.quality.threshold));
            }
            if v.crf < m.quality.crf_range[0] || v.crf > m.quality.crf_range[1] {
                p.push(format!("{}: CRF {} outside {:?}", v.file, v.crf, m.quality.crf_range));
            }
            if let Some(&n) = decoded.get(&v.file) {
                if n != c.frame_count {
                    p.push(format!("{}: decodes to {n} frames, expected {}", v.file, c.frame_count));
                }
            }
        }
    }
    // Episode clips are exactly what the window rule gives for the recorded
    // episodes (clips::episode_clips): the same clips, episode pieces and
    // frames, every recorded episode shown and nothing else.
    if m.clips.iter().any(|c| c.purpose == Purpose::Episode) {
        match super::clips::episode_clips(rec, &["ir".to_string()]) {
            Err(e) => p.push(e),
            Ok(want) => {
                let got: Vec<&Clip> = m.clips.iter().filter(|c| c.purpose == Purpose::Episode).collect();
                let ids = |v: Vec<&str>| v.join(", ");
                let (want_ids, got_ids) = (ids(want.iter().map(|c| c.id.as_str()).collect()), ids(got.iter().map(|c| c.id.as_str()).collect()));
                if want_ids != got_ids {
                    p.push(format!("episode clips [{got_ids}] are not the recorded episodes' [{want_ids}] (stream/clips.rs rule)"));
                } else {
                    for (w, g) in want.iter().zip(&got) {
                        if g.episodes != w.episodes {
                            p.push(format!("clip {}: episodes {:?}, the rule gives {:?}", g.id, g.episodes, w.episodes));
                        }
                        match super::clips::frame_range(m.recording_t0, m.recording_t_end, m.fps as f64, w.start, w.end) {
                            Ok((first, n)) if (g.first_frame, g.frame_count) != (first, n) => p.push(format!(
                                "clip {}: frames {}+{}, the rule gives {first}+{n} ([{:.1}, {:.1}] s)",
                                g.id, g.first_frame, g.frame_count, w.start, w.end
                            )),
                            Ok(_) => {}
                            Err(e) => p.push(format!("clip {}: {e}", g.id)),
                        }
                    }
                }
            }
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording() -> Recording {
        use vigil_contract::fixtures;
        fixtures::read_recording(&fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::HIL_INPUT)).unwrap()
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("vigil-stream2-test-{name}-{}", std::process::id()));
        std::fs::create_dir_all(d.join("c1")).unwrap();
        d
    }

    /// A one-clip stream over frames 100..400 with an IR video of four bytes.
    fn manifest(dir: &Path, rec: &Recording) -> StreamManifest {
        std::fs::write(dir.join("c1/ir.mp4"), b"0123").unwrap();
        let video = Video {
            file: "c1/ir.mp4".into(),
            bytes: 4,
            sha256: file_sha256(&dir.join("c1/ir.mp4")).unwrap(),
            size: [1280, 720],
            crf: 30,
            vmaf: 93.5,
        };
        let (t0, t_end) = (MonoS::from_f32(rec.frames[0].t).secs(), MonoS::from_f32(rec.frames.last().unwrap().t).secs());
        StreamManifest {
            format: FORMAT.into(),
            generator: "test".into(),
            recording: rec.meta.id.clone(),
            recording_sha256: "ab12".into(),
            fps: 10,
            recording_t0: t0,
            recording_t_end: t_end,
            width: 2304,
            height: 1296,
            encoder: Encoder { codec: "h264".into(), pix_fmt: "yuv420p".into(), gop: 10, b_frames: 0, preset: "slow".into() },
            quality: QualityRule { metric: "VMAF".into(), threshold: 93.0, crf_range: [18, 40] },
            clips: vec![Clip {
                id: "c1".into(),
                purpose: Purpose::Explicit,
                episodes: vec![],
                first_frame: 100,
                t0: t0 + 10.0,
                frame_count: 300,
                duration_s: 30.0,
                channels: BTreeMap::from([("ir".to_string(), video)]),
            }],
            display: Display {
                seg: BTreeMap::new(),
                classes: BTreeMap::new(),
                depth_ramp: vec![],
                depth_none: [0, 0, 0],
                depth_max_m: 6.0,
                ir: String::new(),
                privacy: String::new(),
            },
            binning: 2,
            samples_per_axis: 2,
            seed: 1,
            notes: vec![],
        }
    }

    #[test]
    fn a_valid_stream_passes_and_round_trips_through_json() {
        let (rec, d) = (recording(), tmp("ok"));
        let m = manifest(&d, &rec);
        assert_eq!(check(&m, &rec, &d, &BTreeMap::new()), Vec::<String>::new());
        let back: StreamManifest = serde_json::from_str(&serde_json::to_string(&m).unwrap()).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn finds_wrong_files_grid_quality_and_decodes() {
        let (rec, d) = (recording(), tmp("bad"));
        let mut m = manifest(&d, &rec);
        std::fs::write(d.join("c1/ir.mp4"), b"3210").unwrap(); // same size, other bytes
        let c = &mut m.clips[0];
        c.t0 += 0.05;
        c.channels.get_mut("ir").unwrap().vmaf = 90.0;
        let decoded = BTreeMap::from([("c1/ir.mp4".to_string(), 299usize)]);
        let p = check(&m, &rec, &d, &decoded);
        let has = |s: &str| p.iter().any(|x| x.contains(s));
        assert!(has("sha256"), "{p:?}");
        assert!(has("is not frame 100"), "{p:?}");
        assert!(has("below the threshold"), "{p:?}");
        assert!(has("decodes to 299"), "{p:?}");
    }

    #[test]
    fn episode_clips_must_be_the_rules_clips_for_the_recorded_episodes() {
        let (mut rec, d) = (recording(), tmp("episodes"));
        let mut m = manifest(&d, &rec);
        // Raised at 63.3 s, staff arrived at 100 s: one piece, [53.3, 110] s.
        rec.episodes = vec![vigil_contract::AlarmEpisode {
            id: 1,
            boot: 1,
            boot_nonce: 1,
            apartment_id: "a1".into(),
            resident_id: "r1".into(),
            source: "room-node".into(),
            // The World's f32 simulated seconds, as the room node stamps them.
            opened_t: vigil_contract::MonoS::from_f32(63.3f32),
            raised: vec![],
            headlines: vec![],
            acknowledged_t: None,
            acknowledged_by: None,
            arrived_t: Some(vigil_contract::MonoS::new(100.0)),
            arrived_by: None,
            escalated_t: None,
            resolved_t: None,
            resolved_by: None,
            resolution: None,
            responses: vec![],
            refused: vec![],
            post_fall: None,
            applied_commands: vec![],
        }];
        m.clips[0].purpose = Purpose::Episode;
        let p = check(&m, &rec, &d, &BTreeMap::new());
        assert!(p.iter().any(|x| x.contains("are not the recorded episodes' [episode-a1-1]")), "{p:?}");
        let c = &mut m.clips[0];
        c.id = "episode-a1-1".into();
        c.episodes = vec![EpisodeRef { apartment_id: "a1".into(), id: 1, piece: 1, pieces: 1 }];
        let p = check(&m, &rec, &d, &BTreeMap::new());
        assert!(p.iter().any(|x| x.contains("the rule gives 533+568")), "{p:?}");
        let t0 = frame_times(m.recording_t0, m.recording_t_end, m.fps as f64)[533];
        let c = &mut m.clips[0];
        (c.first_frame, c.frame_count, c.t0, c.duration_s) = (533, 568, t0, 56.8);
        assert_eq!(check(&m, &rec, &d, &BTreeMap::new()), Vec::<String>::new());
    }

    /// A published stream.json wrote its span as `t as f64`, the f32's exact
    /// value; the check reads the recording through MonoS::from_f32, its
    /// shortest decimal. That span passes, within the cross-clock slack; one
    /// 0.1 s off does not.
    #[test]
    fn a_span_written_as_t_as_f64_passes_and_one_off_by_a_tenth_fails() {
        let (mut rec, d) = (recording(), tmp("span"));
        // Frame times as f32 whose exact value and shortest decimal differ.
        let n = rec.frames.len();
        for (k, f) in rec.frames.iter_mut().enumerate() {
            f.t = 16_000.1 + k as f32 * 0.1;
        }
        let (first, last) = (rec.frames[0].t, rec.frames[n - 1].t);
        assert_ne!(first as f64, MonoS::from_f32(first).secs(), "the two clocks differ for this time");
        let mut m = manifest(&d, &rec);
        (m.recording_t0, m.recording_t_end) = (first as f64, last as f64);
        let span_problems = |m: &StreamManifest| check(m, &rec, &d, &BTreeMap::new()).into_iter().filter(|p| p.starts_with("recording span")).count();
        assert_eq!(span_problems(&m), 0, "a span written as t as f64 passes");
        m.recording_t_end += 0.1;
        assert_eq!(span_problems(&m), 1, "a span 0.1 s off fails");
    }

    #[test]
    fn the_exact_recording_is_required() {
        let (rec, d) = (recording(), tmp("sha"));
        let m = manifest(&d, &rec);
        assert!(recording_hash_problem(&m, "ab12").is_none());
        assert!(recording_hash_problem(&m, "cd34").unwrap().contains("re-render"));
    }
}
