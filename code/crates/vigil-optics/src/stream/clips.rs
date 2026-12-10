//! Which parts of a recording are published as camera video: clips, each a
//! window on the recording's frame grid with its channels.
//!
//! - **Episode clips**, per alarm episode the room node recorded
//!   (`Recording::episodes`, vigil_care::episode), by the engineering review's rule
//!   for the published camera video (`episode_pieces`): from LEAD_S before
//!   the first raise to TAIL_S after staff arrival or the resolution,
//!   whichever came first (an episode with neither runs to the recording's
//!   end: the alarm is still active); a long episode is capped to two
//!   pieces, the raise ± RAISE_CAP_S and the arrival ± ARRIVAL_CAP_S, and
//!   the gap between them is marked (`EpisodeRef::piece` of `pieces`).
//!   Pieces that overlap or touch are one clip listing every episode piece
//!   in it. The windows come from the recorded episodes only; they are never
//!   derived again from events.
//! - **Explicit clips** (`ClipSpec::parse`): `ID:T0:T1:CH[+CH...]`, e.g. a
//!   hero clip `hero:120:150:ir+seg`.
//! - **The whole recording** (`whole`): one clip over every frame.
//!
//! Frame grid: t_i = t0 + i / fps over the recording (`schedule::frame_times`).
//! A clip holds the frames with t_i in [start, end].

use std::collections::BTreeSet;
use vigil_contract::{MonoS, Recording};

/// What a clip is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Purpose {
    /// Around one or more recorded alarm episodes.
    Episode,
    /// An explicitly chosen window (e.g. the Perception page's hero clip).
    Explicit,
    /// Every frame of the recording.
    Recording,
}

/// One recorded episode (or one piece of a long one) a clip shows.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeRef {
    pub apartment_id: String,
    pub id: u32,
    /// Which piece of the episode's video this is (1-based), of `pieces`:
    /// 1 of 1 for an episode shown whole; 1 of 2 and 2 of 2 for a long
    /// episode, with the gap between them unpublished.
    pub piece: u32,
    pub pieces: u32,
}

/// The episode window rule (engineering review, stage-1 camera decision), s.
pub const LEAD_S: f64 = 10.0;
pub const TAIL_S: f64 = 10.0;
pub const RAISE_CAP_S: f64 = 60.0;
pub const ARRIVAL_CAP_S: f64 = 30.0;

/// The pieces of an episode's video, recording time (unclamped):
/// W ∩ (R ∪ A), with W = [first raise − LEAD_S, e + TAIL_S],
/// R = first raise ± RAISE_CAP_S, A = e ± ARRIVAL_CAP_S, and e the staff
/// arrival or the resolution, whichever came first (`t_end` when neither).
/// One piece when R and A meet (the episode is shown whole), else two.
///
/// R and A meet when e comes at most RAISE_CAP_S + ARRIVAL_CAP_S = 90 s after the raise. Both are
/// the World's f32 ticks, so ticks exactly 90 s apart can read a hair over. The slack at the later
/// tick, e, covers both ticks' rounding: at most 0.88 × (spacing(raise) + spacing(e)), which is at
/// most 1.76 × spacing(e) (vigil_core::tick::cross_clock_slack_s).
pub fn episode_pieces(e: &vigil_contract::AlarmEpisode, t_end: f64) -> Vec<(f64, f64)> {
    let raise = e.raised.first().map(|r| r.t).unwrap_or(e.opened_t).secs();
    let e_t = [e.arrived_t, e.resolved_t].into_iter().flatten().map(vigil_contract::MonoS::secs).fold(f64::INFINITY, f64::min);
    let e_t = if e_t.is_finite() { e_t } else { t_end };
    let (w0, w1) = (raise - LEAD_S, e_t.max(raise) + TAIL_S);
    let (r0, r1) = (raise - RAISE_CAP_S, raise + RAISE_CAP_S);
    let (a0, a1) = (e_t - ARRIVAL_CAP_S, e_t + ARRIVAL_CAP_S);
    if a0 <= r1 + vigil_core::tick::cross_clock_slack_s(e_t) {
        return vec![(w0, w1)];
    }
    vec![(w0.max(r0), w1.min(r1)), (w0.max(a0), w1.min(a1))]
}

/// A clip to publish: a window and the channels it carries.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipSpec {
    pub id: String,
    pub purpose: Purpose,
    pub episodes: Vec<EpisodeRef>,
    /// Window, recording time, s (inclusive).
    pub start: f64,
    pub end: f64,
    pub channels: Vec<String>,
    /// This clip's IR video size, if not the stream's (`StreamOptions::ir_size`):
    /// a clip the site shows larger (never above the rendered frames).
    pub ir_size: Option<(u32, u32)>,
}

impl ClipSpec {
    /// `ID:T0:T1:CH[+CH...][:WxH]` (seconds, recording time; WxH its IR size).
    pub fn parse(s: &str) -> Result<ClipSpec, String> {
        let parts: Vec<&str> = s.split(':').collect();
        let (id, t0, t1, chans, size) = match parts[..] {
            [id, t0, t1, chans] => (id, t0, t1, chans, None),
            [id, t0, t1, chans, size] => (id, t0, t1, chans, Some(size)),
            _ => return Err(format!("clip {s:?}: expected ID:T0:T1:CH[+CH...][:WxH]")),
        };
        let num = |v: &str| v.parse::<f64>().map_err(|e| format!("clip {s:?}: {v:?}: {e}"));
        let (start, end) = (num(t0)?, num(t1)?);
        if !(end > start) {
            return Err(format!("clip {s:?}: T1 must be after T0"));
        }
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(format!("clip {s:?}: id must be letters, digits, '-' or '_'"));
        }
        let channels: Vec<String> = chans.split('+').map(str::to_string).collect();
        check_channels(&channels).map_err(|e| format!("clip {s:?}: {e}"))?;
        let ir_size = match size {
            None => None,
            Some(_) if !channels.iter().any(|c| c == "ir") => return Err(format!("clip {s:?}: a size is for its IR video, and it has none")),
            Some(v) => Some(parse_size(v).map_err(|e| format!("clip {s:?}: {e}"))?),
        };
        Ok(ClipSpec {
            id: id.to_string(),
            purpose: Purpose::Explicit,
            episodes: Vec::new(),
            start,
            end,
            channels,
            ir_size,
        })
    }
}

/// `WxH` in pixels, both even (4:2:0 video), e.g. `1152x648`.
pub fn parse_size(v: &str) -> Result<(u32, u32), String> {
    let (w, h) = v.split_once('x').ok_or_else(|| format!("size {v:?}: expected WxH"))?;
    let px = |s: &str| s.parse::<u32>().map_err(|e| format!("size {v:?}: {e}"));
    let (w, h) = (px(w)?, px(h)?);
    if w == 0 || h == 0 || w % 2 == 1 || h % 2 == 1 {
        return Err(format!("size {v:?}: width and height must be even and positive (4:2:0 video)"));
    }
    Ok((w, h))
}

fn check_channels(channels: &[String]) -> Result<(), String> {
    if channels.is_empty() {
        return Err("no channels".into());
    }
    for c in channels {
        if !super::manifest::CHANNELS.contains(&c.as_str()) {
            return Err(format!("unknown channel {c:?} (one of {:?})", super::manifest::CHANNELS));
        }
    }
    Ok(())
}

/// The recording's time span (first and last frame), s.
pub fn span(rec: &Recording) -> Result<(f64, f64), String> {
    match (rec.frames.first(), rec.frames.last()) {
        (Some(a), Some(b)) => Ok((MonoS::from_f32(a.t).secs(), MonoS::from_f32(b.t).secs())),
        _ => Err("recording has no frames".into()),
    }
}

/// Episode clips (see the module docs), clamped to the recording.
pub fn episode_clips(rec: &Recording, channels: &[String]) -> Result<Vec<ClipSpec>, String> {
    check_channels(channels)?;
    let (t0, t_end) = span(rec)?;
    let mut windows: Vec<(f64, f64, EpisodeRef)> = Vec::new();
    for e in &rec.episodes {
        let pieces = episode_pieces(e, t_end);
        let n = pieces.len() as u32;
        for (k, (a, b)) in pieces.into_iter().enumerate() {
            let (a, b) = (a.max(t0), b.min(t_end));
            if b < a {
                continue;
            }
            windows.push((a, b, EpisodeRef { apartment_id: e.apartment_id.clone(), id: e.id, piece: k as u32 + 1, pieces: n }));
        }
    }
    windows.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut clips: Vec<ClipSpec> = Vec::new();
    for (a, b, ep) in windows {
        match clips.last_mut() {
            Some(c) if a <= c.end => {
                c.end = c.end.max(b);
                c.episodes.push(ep);
            }
            _ => clips.push(ClipSpec {
                id: String::new(),
                purpose: Purpose::Episode,
                episodes: vec![ep],
                start: a,
                end: b,
                channels: channels.to_vec(),
                ir_size: None,
            }),
        }
    }
    for c in &mut clips {
        c.episodes.sort();
        c.episodes.dedup();
        let ids: Vec<String> = c
            .episodes
            .iter()
            .map(|e| if e.pieces > 1 { format!("{}-{}p{}", e.apartment_id, e.id, e.piece) } else { format!("{}-{}", e.apartment_id, e.id) })
            .collect();
        c.id = format!("episode-{}", ids.join("_"));
    }
    Ok(clips)
}

/// One clip over every frame of the recording.
pub fn whole(rec: &Recording, channels: &[String]) -> Result<ClipSpec, String> {
    check_channels(channels)?;
    let (start, end) = span(rec)?;
    Ok(ClipSpec {
        id: "recording".into(),
        purpose: Purpose::Recording,
        episodes: Vec::new(),
        start,
        end,
        channels: channels.to_vec(),
        ir_size: None,
    })
}

/// Frame indices (on the recording's grid at `fps`) a window holds:
/// (first index, count). Empty windows are an error.
///
/// The window's edges are the World's f32 ticks (an episode's raise or
/// arrival ± whole seconds), and the grid is the exact decimal. A grid frame
/// within the cross-clock slack of an edge is that edge's tick, so it is
/// held. A raise at tick 16980 is 169.80000305 s, which puts its window's
/// start at 159.80000305 s, on frame 1598.
pub fn frame_range(rec_t0: f64, rec_t_end: f64, fps: f64, start: f64, end: f64) -> Result<(usize, usize), String> {
    use vigil_core::tick::cross_clock_slack_s as slack;
    let n = super::schedule::frame_times(rec_t0, rec_t_end, fps).len();
    let first = ((start - slack(start) - rec_t0) * fps).ceil().max(0.0) as usize;
    let last = (((end + slack(end) - rec_t0) * fps).floor() as usize).min(n.saturating_sub(1));
    if n == 0 || first > last {
        return Err(format!("window [{start}, {end}] s holds no frame at {fps} fps"));
    }
    Ok((first, last - first + 1))
}

/// Ids are unique and windows of clips are checked against the recording.
pub fn validate(clips: &[ClipSpec], rec: &Recording) -> Result<(), String> {
    let (t0, t_end) = span(rec)?;
    let mut ids = BTreeSet::new();
    for c in clips {
        if !ids.insert(c.id.as_str()) {
            return Err(format!("two clips are called {:?}", c.id));
        }
        // An explicit clip's edges are decimals, and the recording's are f32 ticks.
        use vigil_core::tick::cross_clock_slack_s as slack;
        if c.start < t0 - slack(t0) || c.end > t_end + slack(t_end) {
            return Err(format!("clip {:?} [{}, {}] s is outside the recording [{t0}, {t_end}] s", c.id, c.start, c.end));
        }
    }
    if clips.is_empty() {
        return Err("no clips to publish".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::{AlarmEpisode, EpisodeRaise, MonoS};
    use vigil_core::care::{EventKind, Severity};

    fn rec_with(episodes: Vec<AlarmEpisode>) -> Recording {
        use vigil_contract::fixtures;
        let mut r = fixtures::read_recording(&fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::HIL_INPUT)).unwrap();
        r.episodes = episodes;
        r
    }

    /// An episode raised at `raise` (opened then), with staff arrival and resolution times.
    fn episode(id: u32, raise: f32, arrived: Option<f32>, resolved: Option<f32>) -> AlarmEpisode {
        let (raise, arrived, resolved) = (MonoS::from_f32(raise), arrived.map(|t| MonoS::from_f32(t)), resolved.map(|t| MonoS::from_f32(t)));
        AlarmEpisode {
            id,
            boot: 1,
            boot_nonce: 1,
            apartment_id: "a1".into(),
            resident_id: "r1".into(),
            source: "room-node".into(),
            opened_t: raise,
            raised: vec![EpisodeRaise { t: raise, kind: EventKind::BedExit, severity: Severity::Alert }],
            headlines: vec![],
            acknowledged_t: None,
            acknowledged_by: None,
            arrived_t: arrived,
            arrived_by: None,
            escalated_t: None,
            resolved_t: resolved,
            resolved_by: None,
            resolution: None,
            responses: vec![],
            refused: vec![],
            post_fall: None,
            applied_commands: vec![],
        }
    }

    fn close(a: &[(f64, f64)], b: &[(f64, f64)]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.0 - y.0).abs() < 1e-4 && (x.1 - y.1).abs() < 1e-4)
    }

    #[test]
    fn an_episode_runs_from_10_s_before_the_raise_to_10_s_after_arrival_or_resolution() {
        // Arrival 37 s after the raise: one piece [raise - 10, arrival + 10].
        assert!(close(&episode_pieces(&episode(1, 100.0, Some(137.0), Some(300.0)), 1000.0), &[(90.0, 147.0)]));
        // Resolved before anyone arrived: the resolution ends it.
        assert!(close(&episode_pieces(&episode(1, 100.0, None, Some(120.0)), 1000.0), &[(90.0, 130.0)]));
        assert!(close(&episode_pieces(&episode(1, 100.0, Some(150.0), Some(120.0)), 1000.0), &[(90.0, 130.0)]));
        // Neither: the alarm is still active at the end of the recording.
        assert!(close(&episode_pieces(&episode(1, 100.0, None, None), 150.0), &[(90.0, 160.0)]));
        // Exactly 90 s: the raise's and the arrival's caps meet, still one piece.
        assert!(close(&episode_pieces(&episode(1, 100.0, Some(190.0), None), 1000.0), &[(90.0, 200.0)]));
    }

    /// The World's tick `i` at dt = 0.01 s (vigil-wing sim.rs, WingSim::run), as an episode holds it.
    fn tick_f32(i: u32) -> f32 {
        i as f32 * 0.01
    }

    #[test]
    fn caps_that_meet_on_the_ticks_are_one_piece_whatever_the_f32_rounding() {
        // An arrival exactly 9000 ticks (90 s) after the raise is one piece, at a raise every 997 ticks
        // over a 30 h run and at every tick around 65 536 s, where the f32 spacing doubles.
        let mut over = 0;
        for raise in (0..10_800_000u32).step_by(997).chain(6_552_000..6_556_000) {
            let (r, a) = (tick_f32(raise), tick_f32(raise + 9_000));
            if a as f64 - r as f64 > RAISE_CAP_S + ARRIVAL_CAP_S {
                over += 1;
            }
            assert_eq!(episode_pieces(&episode(1, r, Some(a), None), 2e5).len(), 1, "raise tick {raise}");
            // 90.1 s apart, the caps do not meet.
            assert_eq!(episode_pieces(&episode(1, r, Some(tick_f32(raise + 9_010)), None), 2e5).len(), 2, "raise tick {raise}");
        }
        // The sweep holds pairs whose f32 difference reads over 90 s: the ones `a0 <= r1` alone split.
        assert!(over > 0);
    }

    #[test]
    fn a_long_episode_is_two_pieces_the_raise_plus_60_s_and_the_arrival_less_30_s() {
        // A 10-minute bathroom stay: [raise - 10, raise + 60] and [arrival - 30, arrival + 10].
        let p = episode_pieces(&episode(4, 100.0, Some(700.0), Some(800.0)), 2000.0);
        assert!(close(&p, &[(90.0, 160.0), (670.0, 710.0)]), "{p:?}");
    }

    #[test]
    fn episode_clips_merge_overlapping_pieces_mark_long_ones_and_clamp_to_the_recording() {
        let rec = rec_with(vec![
            episode(1, 63.3, Some(90.0), None),
            episode(2, 95.0, None, Some(110.0)),
            episode(3, 150.0, Some(330.0), None),
            episode(4, 410.0, None, None),
        ]);
        let ir = vec!["ir".to_string()];
        let c = episode_clips(&rec, &ir).unwrap();
        let (_, t_end) = span(&rec).unwrap();
        // 1: [53.3, 100] and 2: [85, 120] overlap → one clip; 3 is long: [140, 210] and [300, 340];
        // 4: [400, end].
        let ids: Vec<&str> = c.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, ["episode-a1-1_a1-2", "episode-a1-3p1", "episode-a1-3p2", "episode-a1-4"], "{c:?}");
        // The raise at 63.3 s, as the one f32 conversion gives it (MonoS::from_f32), less 10 s.
        assert!((c[0].start - (MonoS::from_f32(63.3).secs() - 10.0)).abs() < 1e-9 && c[0].end == 120.0);
        assert_eq!((c[1].start, c[1].end, c[2].start, c[2].end), (140.0, 210.0, 300.0, 340.0));
        assert_eq!(c[1].episodes[0].piece, 1);
        assert_eq!(c[2].episodes[0], EpisodeRef { apartment_id: "a1".into(), id: 3, piece: 2, pieces: 2 });
        assert_eq!(c[3].end, t_end, "clamped to the recording");
        assert!(c.iter().all(|x| x.purpose == Purpose::Episode && x.channels == ir));
    }

    #[test]
    fn no_recorded_episodes_means_no_episode_clips() {
        let rec = rec_with(vec![]);
        assert!(episode_clips(&rec, &["ir".to_string()]).unwrap().is_empty());
    }

    #[test]
    fn explicit_clips_parse_and_reject_bad_specs() {
        let c = ClipSpec::parse("hero:120:150:ir+seg").unwrap();
        assert_eq!((c.id.as_str(), c.start, c.end), ("hero", 120.0, 150.0));
        assert_eq!(c.channels, ["ir", "seg"]);
        assert_eq!(c.ir_size, None);
        // Its own IR size: a clip the site shows larger.
        assert_eq!(ClipSpec::parse("hero:140.4:162.4:ir:1152x648").unwrap().ir_size, Some((1152, 648)));
        for bad in ["hero:150:120:ir", "hero:1:2:thermal", "h ero:1:2:ir", "hero:1:2", "hero:1:2:seg:1152x648", "hero:1:2:ir:1151x648", "hero:1:2:ir:big", "hero:1:2:ir:1152x648:x"] {
            assert!(ClipSpec::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn frame_ranges_sit_on_the_recording_grid() {
        // 10 fps over [0, 419.9]: 4200 frames; [43.3, 60.0] holds 433..=600 (43.3 s is frame 433).
        assert_eq!(frame_range(0.0, 419.9, 10.0, 43.3, 60.0).unwrap(), (433, 168));
        assert_eq!(frame_range(0.0, 419.9, 10.0, 0.0, 419.9).unwrap(), (0, 4200));
        assert!(frame_range(0.0, 419.9, 10.0, 10.01, 10.05).is_err());
    }

    /// The World's tick `i` at dt = 0.01 s (vigil-wing sim.rs, WingSim::run), as a recording holds it.
    fn tick(i: u32) -> f64 {
        (i as f32 * 0.01) as f64
    }

    #[test]
    fn window_edges_on_f32_ticks_hold_their_own_frames() {
        // An 18 min night's frames run to tick 107990 (1079.9 s).
        let t_end = tick(107_990);
        // A raise at tick 16980 is 169.80000305 s, so its window starts on frame 1598.
        assert!(tick(16_980) > 169.8);
        let (first, _) = frame_range(0.0, t_end, 10.0, tick(16_980) - LEAD_S, tick(16_980) + TAIL_S).unwrap();
        assert_eq!(first, 1598);
        // An arrival at tick 16920 is 169.19999695 s, so its window ends on frame 1792.
        assert!(tick(16_920) < 169.2);
        let (first, count) = frame_range(0.0, t_end, 10.0, tick(16_920) - LEAD_S, tick(16_920) + TAIL_S).unwrap();
        assert_eq!((first, first + count - 1), (1592, 1792));
        // The HIL night's last frame (tick 41990, below 419.9) and a 29 h window's
        // (tick 10799990, 107999.8984375 s) each get their grid slot.
        assert!(tick(41_990) < 419.9 && tick(10_799_990) < 107_999.9);
        assert_eq!(super::super::schedule::frame_times(0.0, tick(41_990), 10.0).len(), 4200);
        assert_eq!(super::super::schedule::frame_times(0.0, tick(10_799_990), 10.0).len(), 1_080_000);
        // A window between two frames still holds none, and the slack never reaches the next frame.
        assert!(frame_range(0.0, t_end, 10.0, 10.01, 10.05).is_err());
        assert_eq!(frame_range(0.0, t_end, 10.0, 43.302, 60.0).unwrap().0, 434);
    }

    #[test]
    fn an_explicit_clip_may_end_on_the_recordings_last_tick() {
        // The HIL night's last frame is written "419.9" (419.8999939 s as the f32 it
        // is); the span reads it through MonoS::from_f32, its shortest decimal: 419.9 s.
        let rec = rec_with(vec![]);
        let (_, t_end) = span(&rec).unwrap();
        assert!((rec.frames.last().unwrap().t as f64) < 419.9 && t_end == 419.9, "{t_end}");
        let clip = |s: &str| ClipSpec::parse(s).unwrap();
        assert_eq!(validate(&[clip("tail:400:419.9:ir")], &rec), Ok(()));
        assert!(validate(&[clip("past:400:419.95:ir")], &rec).is_err());
        // And the whole grid, frame 4199 (419.9 s) included.
        assert_eq!(super::super::schedule::frame_times(0.0, t_end, 10.0).len(), 4200);
    }
}
