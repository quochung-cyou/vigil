//! The real-data gate's scorer (#104), as pre-registered in
//! docs/results/perception_realdata_preregistration.md. Internal diagnostic,
//! not a product claim: public non-commercial dataset.
//!
//!   vigil_realdata --set ../perception/real/urfall/prepared
//!       --model ../perception/models/vigilnet_int8.onnx [--model-f F_int8.onnx]
//!       [--arm p1=coco17:p1.jsonl] [--arm p2=coco17:p2.jsonl] [--arm p3=mediapipe33:p3.jsonl]
//!       --out-json OUT.json [--out-md OUT.md] [--no-fall-events]
//!       (--no-fall-events: a set with no fall, UR Fall's ADLs; amendment A7)
//!   vigil_realdata --rule-ceiling ../perception/data-v2/val --out-json OUT.json [--out-md OUT.md]
//!       rule R on a rendered split's true joints and boxes (section 2.1's ceiling; no real data)
//!   vigil_realdata --latency V.onnx,F.onnx --frames ../perception/data-v2/episodes_test/frames.u8
//!       [--frames-n 600] --out-json OUT.json [--out-md OUT.md]
//!       product-path latency, as perception_v2.md measures V's (run under taskset -c <one CPU>);
//!       beside it, the walker's full search with the near and the exhaustive nearest-point
//!       search on the same regions (walker::fit, walker::fit_exhaustive), timed in turns, and
//!       how many of their fits differ in any bit
//!   vigil_realdata --latency V.onnx --warm-start [--memo-row] --frames F [--frames-n 600] [--frames-from K]
//!       --out-json OUT.json [--out-md OUT.md]
//!       the walker warm start's latency (docs/results/perception_walker_warmstart_preregistration.md
//!       §3.3): HEAD's arm and the warm arm, the fit memo off in both, in turns on the same
//!       frames; refuses unless pinned to one CPU at nice 19 with the 1-minute load below 40.
//!       --memo-row adds the fit memo on with the warm start off: not pre-registered,
//!       reported only, no threshold.
//!
//! Arms: V (and F) through the product path (the Perceiver at its defaults,
//! then the care engine); B0 and B1; V-R (VigilNet's own boxes and keypoints)
//! and every --arm (tools/perception/arms/arms.py lines) through rule R, the
//! product's StateFilter and the care engine. Criteria (i) and (ii) with the
//! section 5 bounds, bootstrap over sequences; F against V and every rule arm
//! against V-R by paired bootstrap.
//!
//! On a CAUCAFall set (its prepared.json names CAUCAFall, or its index rows
//! carry "subject"), RV's arms and bars instead
//! (docs/results/perception_realvideo_preregistration.md RV.2.1, RV.3; row R1 of RV.7):
//!
//!   vigil_realdata --set ../perception/real/caucafall/dev --c1 ../docs/results/perception_realvideo_c1.json
//!       [--model COMPARATOR_int8.onnx [--model-f M3_int8.onnx] [--beside NAME=M.onnx]...]
//!       [--config NAME] [--dev-rules-out FILE] --out-json OUT.json [--out-md OUT.md]
//!
//! - It refuses to run unless --c1 FILE is a valid C1 file (`c1`: the schema
//!   and rules 2-8) whose items prepared the set and, once its outcomes
//!   exist, whose fit did. The oracle and B0 run with the items alone; every
//!   model arm needs the complete file.
//! - The label arms: the oracle (on the floor on label 1) and B0 (always on
//!   the floor) through `RuleChain`. Each model: the frame rule on every
//!   frame (C-1, C-2), V-F (the frame rule through `RuleChain`, C-3, C-4) and
//!   V (the product path, reported). --model is V, the comparator; --model-f
//!   is F, the candidate (M3), and C-1 is F − V; every --beside model is
//!   reported only (M1 beside another comparator, RV.3).
//! - Steps: the frame nearest each 0.2 s tick of the rows' "t" (RV.2.1).
//! - Bounds: the subject-level bootstrap for C-1 and C-2, the video-level one
//!   beside it; exact bounds for C-3 and C-4; each bar's informativeness line.
//! - Every video not scored is listed, with its rule; kneeling apart.
//! - --dev-rules-out FILE: on the four development subjects, RV.11's
//!   dev-rules output (`c1::dev_rules`), for C1's outcomes; never over a file.
//! - A test subject is scored only with the models: the label-only test
//!   counts are computed only inside the scoring run (RV.3).
//!
//! --config NAME (`configs`: cell, companion) sets the perceiver's and the
//! decoder's configuration; without it, `PerceptionConfig::default()`. Each
//! scoring output records the name and the configuration's Debug string.

use rayon::prelude::*;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use vigil_perception::decode::{decode, decode_with};
use vigil_perception::spec::{CAMERA_H, CAMERA_W};
use vigil_perception::{Model, PerceptionConfig};
use vigil_perception_lab::realdata::{
    self, binomial_lower, bootstrap_f1, false_alarm_rate_upper, fall_outcome, hours_needed, paired_f1_difference,
    rule_r, rule_r_score, ArmFrame, CareChain, CaucaRow, ChainCounts, ChainTrace, Counts, FallOutcome, IndexRow, Kind,
    Lighting, Person2d, Skeleton, Video, VideoScore, ALPHA, FALSE_ALARMS_PER_H, FPS, RESAMPLES, SENSITIVITY_BOUND,
    SENSITIVITY_POINT, STEP, TICK_S,
};
use vigil_perception_lab::stage::Lab;
use vigil_perception_lab::{c1, configs, fall, warmstart};

const PX: usize = CAMERA_W * CAMERA_H;
/// Seed of every bootstrap: the same resamples of sequences for every arm
/// (RV.3: "2,000 resamples, seed 104").
const SEED: u64 = 104;
const MARK: &str = "Internal diagnostic, not a product claim: public non-commercial dataset.";

struct Args {
    rule_ceiling: Option<PathBuf>,
    set: PathBuf,
    /// V; on CAUCAFall the comparator, and none for the label arms alone.
    model: Option<PathBuf>,
    model_f: Option<PathBuf>,
    arms: Vec<(String, Skeleton, PathBuf)>,
    out_json: PathBuf,
    out_md: Option<PathBuf>,
    /// The set holds no fall (UR Fall's ADLs): every alarm is a false one (amendment A7).
    no_fall_events: bool,
    /// --latency A.onnx,B.onnx --frames FILE [--frames-n 600]: the product-path latency comparison.
    latency: Vec<PathBuf>,
    latency_frames: Option<PathBuf>,
    latency_n: usize,
    /// --frames-from K: the comparison's first frame (blocks of a longer file, for two binaries in turn).
    latency_from: usize,
    /// --warm-start: the walker warm start's registered arms on one model (`latency_rows`).
    warm_start: bool,
    /// --memo-row: with --warm-start, the unregistered fit-memo row too.
    memo_row: bool,
    /// --c1 FILE: Amendment C1's file, which a CAUCAFall set needs (RV.11).
    c1: Option<PathBuf>,
    /// --dev-rules-out FILE: the development rules' numbers, RV.11's dev-rules output.
    dev_rules_out: Option<PathBuf>,
    /// --config NAME: a configuration by RV.3's names (`configs::parse`).
    config: Option<String>,
    /// --beside NAME=FILE: models scored on a CAUCAFall set, reported only.
    beside: Vec<(String, PathBuf)>,
}

fn args(mut it: impl Iterator<Item = String>) -> Result<Args, String> {
    let (mut no_fall_events, mut warm_start, mut memo_row) = (false, false, false);
    let (mut latency, mut latency_frames, mut latency_n, mut latency_from) = (Vec::new(), None, 600usize, 0usize);
    let (mut set, mut model, mut model_f, mut arms, mut out_json, mut out_md) = (None, None, None, Vec::new(), None, None);
    let mut rule_ceiling = None;
    let (mut c1, mut dev_rules_out, mut config, mut beside) = (None, None, None, Vec::new());
    while let Some(k) = it.next() {
        let mut val = || it.next().ok_or(format!("{k} needs a value"));
        match k.as_str() {
            "--c1" => c1 = Some(PathBuf::from(val()?)),
            "--dev-rules-out" => dev_rules_out = Some(PathBuf::from(val()?)),
            "--config" => config = Some(val()?),
            "--beside" => {
                let v = val()?;
                let (name, file) = v.split_once('=').ok_or("--beside NAME=FILE")?;
                beside.push((name.to_string(), PathBuf::from(file)));
            }
            "--rule-ceiling" => rule_ceiling = Some(PathBuf::from(val()?)),
            "--no-fall-events" => no_fall_events = true,
            "--warm-start" => warm_start = true,
            "--memo-row" => memo_row = true,
            "--latency" => latency = val()?.split(',').map(PathBuf::from).collect(),
            "--frames" => latency_frames = Some(PathBuf::from(val()?)),
            "--frames-n" => latency_n = val()?.parse().map_err(|e| format!("--frames-n: {e}"))?,
            "--frames-from" => latency_from = val()?.parse().map_err(|e| format!("--frames-from: {e}"))?,
            "--set" => set = Some(PathBuf::from(val()?)),
            "--model" => model = Some(PathBuf::from(val()?)),
            "--model-f" => model_f = Some(PathBuf::from(val()?)),
            "--out-json" => out_json = Some(PathBuf::from(val()?)),
            "--out-md" => out_md = Some(PathBuf::from(val()?)),
            "--arm" => {
                let v = val()?;
                let (name, rest) = v.split_once('=').ok_or("--arm NAME=SKELETON:FILE")?;
                let (sk, file) = rest.split_once(':').ok_or("--arm NAME=SKELETON:FILE")?;
                let skeleton = match sk {
                    "coco17" => Skeleton::Coco17,
                    "mediapipe33" => Skeleton::MediaPipe33,
                    other => return Err(format!("--arm {name}: unknown skeleton {other} (coco17, mediapipe33)")),
                };
                arms.push((name.to_string(), skeleton, PathBuf::from(file)));
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let needed = rule_ceiling.is_none() && latency.is_empty();
    if !needed && (c1.is_some() || dev_rules_out.is_some() || config.is_some() || !beside.is_empty()) {
        return Err("--c1, --dev-rules-out, --config and --beside apply to scoring a --set".into());
    }
    Ok(Args {
        set: set.or_else(|| (!needed).then(PathBuf::new)).ok_or("--set is required")?,
        model,
        c1,
        dev_rules_out,
        config,
        beside,
        rule_ceiling,
        model_f,
        arms,
        out_json: out_json.ok_or("--out-json is required")?,
        out_md,
        no_fall_events,
        latency,
        latency_frames,
        latency_n,
        latency_from,
        warm_start,
        memo_row,
    })
}

fn read(p: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))
}

/// One arm's answer on one sequence.
#[derive(Clone, Default)]
struct SeqResult {
    counts: Counts,
    alarms: Vec<f32>,
    /// The product path's resident state at each step (V and F only): the trace
    /// behind the published row's definition (a floor-state start), kept beside the alarms.
    states: Vec<(f32, vigil_core::state::PersonState)>,
}

/// An arm over every sequence (in the index's sequence order).
struct ArmRun {
    name: String,
    how: &'static str,
    per_seq: Vec<SeqResult>,
}

/// One model's arms on one video: its frame answer on every frame (V's, as
/// published: any person with a floor posture at confidence ≥ 0.5, the frame
/// rule of RV.3's C-1), and three chains on the video's steps: V, the full
/// perceiver (tracking, state filter) at the configuration and then the care
/// engine; V-R, rule R on the decoder's people; V-F, the frame rule through
/// `RuleChain` (RV.3's C-3).
#[derive(Clone, Default)]
struct ModelArms {
    answers: Vec<bool>,
    v: SeqResult,
    vr: SeqResult,
    vf: ChainTrace,
}

/// A model's arms on every video, under the configuration `cfg` (its decoder too).
fn product_arm(lab: &Lab, model_path: &Path, cfg: PerceptionConfig, frames: &[u8], videos: &[Video]) -> Result<Vec<ModelArms>, String> {
    let model = Model::load(model_path)?;
    videos
        .par_iter()
        .map(|v| {
            let mut p = lab.perceiver_with(model_path, cfg)?;
            let mut arms = ModelArms::default();
            let mut care = CareChain::default();
            let is_step = v.step_mask();
            let (mut said_f, mut said_r) = (Vec::new(), Vec::new());
            for (k, &i) in v.idx.iter().enumerate() {
                let out = model.run(&frames[i * PX..(i + 1) * PX])?;
                let people = decode_with(&out, &cfg.decode).people;
                let (v_floor, v_confidence) = realdata::frame_rule(&people);
                // V-R: every decoded person passes (no score); rule R takes the larger box.
                let as2d: Vec<Person2d> = people
                    .iter()
                    .map(|q| Person2d { score: 1.0, bbox: q.region.bbox_px, keypoints: q.keypoints.iter().map(|k| Some(*k)).collect() })
                    .collect();
                let vr_floor = rule_r(&as2d, Skeleton::Vigil14);
                if v.label[k] != 0 {
                    arms.v.counts.add(v_floor, v.label[k] == 1);
                    arms.vr.counts.add(vr_floor, v.label[k] == 1);
                }
                arms.answers.push(v_floor);
                said_f.push((v_floor, v_confidence));
                said_r.push((vr_floor, rule_r_score(&as2d)));
                if is_step[k] {
                    // The same model output, through the full perceiver (tracking, state filter).
                    let state = p.perceive_outputs(v.t[k], &out).resident_state;
                    arms.v.states.push((v.t[k], state));
                    care.observe(v.t[k], state);
                }
            }
            arms.v.alarms = care.alarms;
            arms.vr.alarms = realdata::chain_trace(v, |k| said_r[k]).alarms;
            arms.vf = realdata::chain_trace(v, |k| said_f[k]);
            Ok(arms)
        })
        .collect()
}

fn rule_arm(lines: &[ArmFrame], skeleton: Skeleton, videos: &[Video]) -> Vec<SeqResult> {
    videos
        .iter()
        .map(|v| {
            let said: Vec<(bool, f32)> = v.idx.iter().map(|&i| (rule_r(&lines[i].people, skeleton), rule_r_score(&lines[i].people))).collect();
            SeqResult {
                counts: realdata::frame_counts(v, &said.iter().map(|s| s.0).collect::<Vec<_>>(), |_| true),
                alarms: realdata::chain_trace(v, |k| said[k]).alarms,
                states: Vec::new(),
            }
        })
        .collect()
}

fn constant_arm(answer: bool, videos: &[Video]) -> Vec<SeqResult> {
    videos.iter().map(|v| SeqResult { counts: realdata::frame_counts(v, &vec![answer; v.idx.len()], |_| true), ..SeqResult::default() }).collect()
}

/// Each sequence's fall outcome. With `no_fall_events` (UR Fall's ADLs,
/// amendment A7) no sequence holds a fall, whatever its labels: every alarm
/// is a false one and the whole sequence is non-fall footage.
fn outcomes(run: &ArmRun, videos: &[Video], no_fall_events: bool) -> Vec<FallOutcome> {
    run.per_seq
        .iter()
        .zip(videos)
        .map(|(s, v)| {
            let (start, end) = (v.t.first().copied().unwrap_or(0.0), v.t.last().copied().unwrap_or(0.0));
            fall_outcome(&s.alarms, start, end, if no_fall_events { None } else { v.fall_t() })
        })
        .collect()
}

/// Alarms raised while the set labels the person lying (1) or getting down (0):
/// the label of the last frame at or before the alarm (amendment A7).
fn alarms_while_lying(run: &ArmRun, videos: &[Video]) -> u32 {
    run.per_seq
        .iter()
        .zip(videos)
        .map(|(s, v)| s.alarms.iter().filter(|&&t| v.t.iter().zip(&v.label).take_while(|(&ft, _)| ft <= t).last().is_some_and(|(_, &l)| l >= 0)).count() as u32)
        .sum()
}

/// Frames each model runs before the next model's turn in the latency comparison.
const LATENCY_BLOCK: usize = 50;

fn proc_text(p: &str) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

/// Product-path latency of several models, measured as docs/results/perception_v2.md
/// measures V's: `Perceiver::perceive` (inference, decoding, tracking, state filter)
/// on one thread, frame after frame at 5 Hz, over the first `n` frames of a file of
/// consecutive episode frames. The models take turns in blocks of LATENCY_BLOCK
/// frames, each with its own perceiver, so they share the machine's load. Pin the
/// process to one CPU (taskset) for "one core".
/// One frame's stage times through the product path, ms: inference
/// (`Model::run`), everything after it (`Perceiver::perceive_outputs`:
/// decoding, tracking, the walker, the state filter); run + post is
/// `Perceiver::perceive`. Beside them, timed apart on the same outputs:
/// decoding (`decode::decode`) and the walker's join and fit
/// (`walker::join`, then `walker::fit` on every joined region, as the
/// perceiver's Auto estimator does), how many joined walker regions there
/// were, and whether the decoded output had a walker region at all. Then the
/// same search with the pose score's exhaustive nearest-point search
/// (`walker::fit_exhaustive`, as `fit` scored before the near search) on the
/// same joined regions, and how many of its fits differ from `fit`'s in any
/// bit (the two go first in turns, frame by frame).
#[derive(Clone, Copy, Default)]
struct Stages {
    run: f32,
    post: f32,
    decode: f32,
    walker: f32,
    walker_exhaustive: f32,
    walker_regions: f32,
    walker_frame: bool,
    fits_differing: u32,
}

/// A walker fit's every field as bits (None: no fit), to compare two searches' outputs exactly.
fn fit_bits(f: Option<vigil_perception::walker::WalkerFit>) -> Option<[u32; 5]> {
    f.map(|f| [f.centre[0].to_bits(), f.centre[1].to_bits(), f.yaw.to_bits(), f.score.to_bits(), f.spread_m.to_bits()])
}

/// Mean, p50, p95 and max of `v`, ms (all 0 with none).
fn summary(v: &[f32]) -> serde_json::Value {
    let mut s = v.to_vec();
    s.sort_by(f32::total_cmp);
    let q = |q: f64| s.get(((q * s.len() as f64).ceil() as usize).clamp(1, s.len().max(1)) - 1).copied().unwrap_or(0.0);
    let mean = if s.is_empty() { 0.0 } else { s.iter().map(|&x| x as f64).sum::<f64>() / s.len() as f64 };
    serde_json::json!({"n": s.len(), "meanMs": mean, "p50Ms": q(0.5), "p95Ms": q(0.95), "maxMs": s.last().copied().unwrap_or(0.0)})
}

fn ms_since(t: std::time::Instant) -> f32 {
    t.elapsed().as_secs_f32() * 1e3
}

fn latency_report(a: &Args, models: &[PathBuf], frames_path: &Path, n: usize) -> Result<(), String> {
    use std::io::{Read as _, Seek as _};
    use std::time::Instant;
    use vigil_perception::decode::Region;
    use vigil_perception::{walker, Calibration};
    let mut frames = vec![0u8; n * PX];
    std::fs::File::open(frames_path)
        .and_then(|mut f| {
            f.seek(std::io::SeekFrom::Start((a.latency_from * PX) as u64))?;
            f.take((n * PX) as u64).read_exact(&mut frames)
        })
        .map_err(|e| format!("{}: {e} (need frames {}..{})", frames_path.display(), a.latency_from, a.latency_from + n))?;
    let rows = latency_rows(a, models)?;
    let (cpus, nice) = run_conditions();
    let nice_text = nice.map_or("unknown".to_string(), |v| v.to_string());
    let load = || warmstart::load_1min(&proc_text("/proc/loadavg")).unwrap_or(f64::INFINITY);
    if a.warm_start {
        if !warmstart::one_cpu(&cpus) || nice != Some(19) {
            return Err(format!("--warm-start: §3.3 runs one process on one pinned core at nice 19 (taskset -c K nice -n 19 ...); this one may run on CPUs {cpus} at nice {nice_text}"));
        }
        let l = load();
        if l >= warmstart::LOAD_BELOW {
            return Err(format!("--warm-start: the 1-minute load average is {l:.2}; §3.3 takes the latency only below {}", warmstart::LOAD_BELOW));
        }
    }
    let lab = Lab::world()?;
    let mut ps = rows.iter().map(|r| lab.perceiver_with(&r.model, r.cfg)).collect::<Result<Vec<_>, _>>()?;
    let nets = rows.iter().map(|r| Model::load(&r.model)).collect::<Result<Vec<_>, _>>()?;
    // The walker fit's inputs, built as the perceiver builds them (lib.rs Perceiver::load).
    let room = vigil_perception::RoomContext::from_layout(&lab.layout, lab.stage.places.standing_at_bed, lab.stage.places.mattress_m);
    let calib = ps[0].calibration().clone();
    let wmodel = walker::WalkerModel::of(&vigil_hw::walkers::WALKER);
    let wvis = walker::Visibility::new(&calib, &room.occluders, vigil_hw::walkers::WALKER.h_m);
    let mut lat: Vec<Vec<f32>> = vec![Vec::new(); rows.len()];
    let mut stages: Vec<Vec<Stages>> = vec![Vec::new(); rows.len()];
    let load_before = proc_text("/proc/loadavg").trim().to_string();
    // The 1-minute load at the start and after every block.
    let mut loads = vec![load()];
    for b in (0..n).step_by(LATENCY_BLOCK) {
        for k in 0..rows.len() {
            for i in b..(b + LATENCY_BLOCK).min(n) {
                let px = &frames[i * PX..(i + 1) * PX];
                let t0 = Instant::now();
                let out = nets[k].run(px)?;
                let run = ms_since(t0);
                let t1 = Instant::now();
                let _ = ps[k].perceive_outputs((a.latency_from + i) as f32 / 5.0, &out);
                let post = ms_since(t1);
                let t2 = Instant::now();
                let d = decode(&out);
                let dec = ms_since(t2);
                // The join and the near search's fits, timed as before, and the join and the
                // exhaustive search's on the same regions, the near one first on even frames.
                let search = |fits: &mut Vec<Option<walker::WalkerFit>>, f: fn(&Region, &Calibration, &walker::WalkerModel, &walker::Visibility) -> Option<walker::WalkerFit>| {
                    let t = Instant::now();
                    let joined = walker::join(&d.walkers, &calib, &wmodel);
                    fits.extend(joined.iter().map(|r| f(r, &calib, &wmodel, &wvis)));
                    ms_since(t)
                };
                let (mut fits, mut before) = (Vec::new(), Vec::new());
                let (wk, wx) = if i % 2 == 0 {
                    let wk = search(&mut fits, walker::fit);
                    (wk, search(&mut before, walker::fit_exhaustive))
                } else {
                    let wx = search(&mut before, walker::fit_exhaustive);
                    (search(&mut fits, walker::fit), wx)
                };
                let joined = fits.len();
                let fits_differing = fits.iter().zip(&before).filter(|(f, b)| fit_bits(**f) != fit_bits(**b)).count() as u32;
                lat[k].push(run + post);
                stages[k].push(Stages {
                    run,
                    post,
                    decode: dec,
                    walker: wk,
                    walker_exhaustive: wx,
                    walker_regions: joined as f32,
                    walker_frame: !d.walkers.is_empty(),
                    fits_differing: fits_differing + joined.abs_diff(before.len()) as u32,
                });
            }
        }
        loads.push(load());
    }
    let max_load = loads.iter().copied().fold(0.0, f64::max);
    let min_load = loads.iter().copied().fold(f64::INFINITY, f64::min);
    let load_after = proc_text("/proc/loadavg").trim().to_string();
    let cpu = proc_text("/proc/cpuinfo").lines().find(|l| l.starts_with("model name")).and_then(|l| l.split(':').nth(1)).unwrap_or("").trim().to_string();
    let q = |v: &[f32], q: f64| -> f32 {
        let mut s = v.to_vec();
        s.sort_by(f32::total_cmp);
        s[((q * s.len() as f64).ceil() as usize).clamp(1, s.len()) - 1]
    };
    let mut md = String::new();
    let _ = writeln!(md, "# Product-path latency: frames {}..{} of {}\n", a.latency_from, a.latency_from + n, frames_path.display());
    let _ = writeln!(md, "One thread, {} in turns of {LATENCY_BLOCK} frames; CPU {cpu}; allowed CPUs {cpus}, nice {}; load average before {load_before}, after {load_after}; 1-minute load at the start and after every block: min {min_load:.2}, max {max_load:.2}. Total = inference (`Model::run`) + post (`Perceiver::perceive_outputs`), which is `Perceiver::perceive`. Decode and walker (join + the full search on every joined region) are timed apart on the same outputs: they are part of post, shown to attribute it. Inference does not depend on a model's weights; post does (what the model finds is what the later stages work on). A walker frame is one whose decoded output has at least one walker region. Beside the walker's time, the same join and search with the pose score's exhaustive nearest-point search (`walker::fit_exhaustive`, how the search scored before the near search), on the same regions, the two in turns frame by frame, and how many of its fits differ in any bit from the near search's.\n", if a.warm_start { "the arms" } else { "models" }, nice_text);
    let first = if a.warm_start { "arm" } else { "model" };
    let _ = writeln!(md, "| {first} | total p50 / p95 (ms) | over 200 ms (5 Hz period) | over 100 ms (PLAN §4.5, 10 Hz) | inference p50 / p95 | post p50 / p95 | decode p50 | full-search walker p50 / p95 | walker regions per frame (mean) | walker frames over 200 ms | walker fit on frames with a joined region, mean / p95: near / exhaustive | fits differing |\n|---|---|---|---|---|---|---|---|---|---|---|---|");
    let mut json_rows = Vec::new();
    let mut walker_over = Vec::new();
    for ((row, l), st) in rows.iter().zip(&lat).zip(&stages) {
        let over = |ms: f32| 100.0 * l.iter().filter(|&&x| x > ms).count() as f64 / l.len() as f64;
        let (p50, p95, max) = (q(l, 0.5), q(l, 0.95), l.iter().copied().fold(0.0, f32::max));
        let col = |f: fn(&Stages) -> f32| st.iter().map(f).collect::<Vec<f32>>();
        let (run, post, dec, wk) = (col(|s| s.run), col(|s| s.post), col(|s| s.decode), col(|s| s.walker));
        let regions = st.iter().map(|s| s.walker_regions).sum::<f32>() / st.len().max(1) as f32;
        let walker_frames = st.iter().filter(|s| s.walker_frame).count();
        let w_over = l.iter().zip(st).filter(|(x, s)| s.walker_frame && **x > warmstart::PERIOD_MS).count();
        let w_pct = 100.0 * w_over as f64 / walker_frames.max(1) as f64;
        walker_over.push((w_over, walker_frames, w_pct));
        // The walker's two searches on the frames whose join made a region.
        let on_joined = |f: fn(&Stages) -> f32| st.iter().filter(|s| s.walker_regions > 0.0).map(f).collect::<Vec<f32>>();
        let (near, exhaustive) = (summary(&on_joined(|s| s.walker)), summary(&on_joined(|s| s.walker_exhaustive)));
        let fits = st.iter().map(|s| s.walker_regions as u64).sum::<u64>();
        let differing = st.iter().map(|s| s.fits_differing as u64).sum::<u64>();
        let _ = writeln!(
            md,
            "| {} | {p50:.1} / {p95:.1} | {:.1} % | {:.1} % | {:.1} / {:.1} | {:.1} / {:.1} | {:.1} | {:.1} / {:.1} | {regions:.2} | {w_over} of {walker_frames} ({w_pct:.2} %) | {:.1} / {:.1} against {:.1} / {:.1} ({} frames) | {differing} of {fits} |",
            row.label,
            over(200.0),
            over(100.0),
            q(&run, 0.5),
            q(&run, 0.95),
            q(&post, 0.5),
            q(&post, 0.95),
            q(&dec, 0.5),
            q(&wk, 0.5),
            q(&wk, 0.95),
            near["meanMs"].as_f64().unwrap_or(0.0),
            near["p95Ms"].as_f64().unwrap_or(0.0),
            exhaustive["meanMs"].as_f64().unwrap_or(0.0),
            exhaustive["p95Ms"].as_f64().unwrap_or(0.0),
            near["n"]
        );
        json_rows.push(serde_json::json!({
            "model": row.model.display().to_string(), "p50Ms": p50, "p95Ms": p95, "maxMs": max, "over200MsPct": over(200.0), "over100MsPct": over(100.0),
            "inferenceP50Ms": q(&run, 0.5), "inferenceP95Ms": q(&run, 0.95), "postP50Ms": q(&post, 0.5), "postP95Ms": q(&post, 0.95),
            "decodeP50Ms": q(&dec, 0.5), "walkerP50Ms": q(&wk, 0.5), "walkerP95Ms": q(&wk, 0.95), "walkerRegionsMean": regions,
            "label": row.label, "arm": row.arm, "warmStart": row.cfg.walker.warm_start, "fitMemo": row.cfg.walker.fit_memo,
            "walkerFrames": walker_frames, "walkerFramesOver200": w_over, "walkerFramesOver200Pct": w_pct,
            "walkerFitOnJoinedFrames": {"near": near, "exhaustive": exhaustive, "fits": fits, "fitsDiffering": differing},
        }));
    }
    let mut json = serde_json::json!({"frames": n, "from": a.latency_from, "block": LATENCY_BLOCK, "cpu": cpu, "cpusAllowed": cpus, "nice": nice, "loadBefore": load_before, "loadAfter": load_after, "load1Samples": loads, "load1Max": max_load, "models": json_rows});
    if a.warm_start {
        let arm = |name: &str| rows.iter().position(|r| r.arm == Some(name)).map(|k| walker_over[k]).expect("both arms run");
        let (head, warm) = (arm("head"), arm("warm"));
        let v = warmstart::latency_verdict(warm.0, warm.1, max_load);
        let _ = writeln!(
            md,
            "\n**§4, walker frames over 200 ms for the warm build, at most {:.0} %** (docs/results/perception_walker_warmstart_preregistration.md; both arms with the fit memo off): warm {:.2} % ({} of {}), HEAD {:.2} % ({} of {}), 1-minute load at most {max_load:.2}: **{}**.",
            warmstart::OVER_PERIOD_MAX_PCT,
            warm.2,
            warm.0,
            warm.1,
            head.2,
            head.0,
            head.1,
            match v {
                Some(true) => "pass",
                Some(false) => "fail",
                None if warm.1 == 0 => "no verdict: no walker frame",
                None => "not taken: the load reached 40 during the run, so the figure decides nothing (§3.3)",
            }
        );
        json["warmStartThreshold"] = serde_json::json!({ "maxPct": warmstart::OVER_PERIOD_MAX_PCT, "loadBelow": warmstart::LOAD_BELOW, "pass": v });
    }
    write_outputs(a, &json, &md)
}

/// One row of the latency comparison: a model through the perceiver with a configuration.
struct LatencyRow {
    label: String,
    model: PathBuf,
    cfg: PerceptionConfig,
    /// The warm-start pre-registration's arm ("head" or "warm"), or None.
    arm: Option<&'static str>,
}

/// The rows that take turns: each model at the defaults; with --warm-start,
/// one model's two registered arms (`warmstart::arms`, the fit memo off in
/// both), and with --memo-row one more, not pre-registered, reported only
/// (`warmstart::memo_arm`).
fn latency_rows(a: &Args, models: &[PathBuf]) -> Result<Vec<LatencyRow>, String> {
    let row = |label: &str, model: &PathBuf, cfg, arm| LatencyRow { label: label.to_string(), model: model.clone(), cfg, arm };
    if !a.warm_start {
        return Ok(models.iter().map(|m| row(&m.display().to_string(), m, PerceptionConfig::default(), None)).collect());
    }
    let [m] = models else {
        return Err("--warm-start compares the arms on one model: --latency M.onnx".into());
    };
    let [head, warm] = warmstart::arms();
    let mut rows = vec![
        row("HEAD: the full search every frame (warm_start off, fit_memo off)", m, head, Some("head")),
        row("warm start (warm_start on, fit_memo off)", m, warm, Some("warm")),
    ];
    if a.memo_row {
        rows.push(row("fit_memo on, warm_start off: not pre-registered, reported only, no threshold", m, warmstart::memo_arm(), None));
    }
    Ok(rows)
}

/// This process's allowed CPUs and nice value, as /proc reports them.
fn run_conditions() -> (String, Option<i32>) {
    let status = proc_text("/proc/self/status");
    let cpus = status.lines().find_map(|l| l.strip_prefix("Cpus_allowed_list:")).unwrap_or("").trim().to_string();
    (cpus, warmstart::nice_of(&proc_text("/proc/self/stat")))
}

/// Every mode's output: the JSON to --out-json, the Markdown to --out-md or stdout.
fn write_outputs(a: &Args, json: &serde_json::Value, md: &str) -> Result<(), String> {
    std::fs::write(&a.out_json, serde_json::to_string_pretty(json).unwrap() + "\n").map_err(|e| e.to_string())?;
    match &a.out_md {
        Some(p) => std::fs::write(p, md).map_err(|e| e.to_string()),
        None => {
            print!("{md}");
            Ok(())
        }
    }
}

/// Section 2.1's rule ceiling on a rendered split (simulated frames, no real data).
fn rule_ceiling_report(a: &Args, dir: &Path) -> Result<(), String> {
    let meta = String::from_utf8_lossy(&read(&dir.join("meta.jsonl"))?).into_owned();
    let kp: Vec<f32> = read(&dir.join("keypoints.f32"))?.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let inst = read(&dir.join("instance.u8"))?;
    let (c, by) = realdata::rule_ceiling(&meta, &kp, &inst)?;
    let mut md = String::new();
    let _ = writeln!(md, "# Rule R's ceiling on the product's view: {}\n", dir.display());
    let _ = writeln!(md, "Rule R (pre-registration section 2.1, amendments A1 and A2) on the renderer's true joints and person boxes. Truth: someone lying on the floor. Reported only; rule R's thresholds are not changed by it.\n");
    let _ = writeln!(md, "Frames: TP {} FP {} FN {} TN {}; F1 {:.4}.\n", c.tp, c.fp, c.fn_, c.tn, c.f1());
    let _ = writeln!(md, "| true posture | people | in frames called on the floor |\n|---|---|---|");
    for (p, (n, k)) in &by {
        let _ = writeln!(md, "| {p} | {n} | {k} ({:.1} %) |", 100.0 * *k as f64 / (*n).max(1) as f64);
    }
    let json = serde_json::json!({
        "split": dir.display().to_string(),
        "counts": {"tp": c.tp, "fp": c.fp, "fn": c.fn_, "tn": c.tn},
        "f1": c.f1(),
        "byPosture": by.iter().map(|(p, (n, k))| (p.clone(), serde_json::json!({"people": n, "calledOnFloor": k}))).collect::<serde_json::Map<_, _>>(),
    });
    write_outputs(a, &json, &md)
}

fn main() -> Result<(), String> {
    run(&args(std::env::args().skip(1))?)
}

fn run(a: &Args) -> Result<(), String> {
    if let Some(dir) = &a.rule_ceiling {
        return rule_ceiling_report(a, dir);
    }
    if !a.latency.is_empty() {
        let frames = a.latency_frames.as_ref().ok_or("--latency needs --frames")?;
        return latency_report(a, &a.latency, frames, a.latency_n);
    }
    let config = match &a.config {
        Some(name) => (name.clone(), configs::parse(name)?),
        None => (configs::default_name().unwrap_or("PerceptionConfig::default()").to_string(), PerceptionConfig::default()),
    };
    if c1::is_caucafall(&a.set)? {
        return caucafall_report(a, &config);
    }
    if a.c1.is_some() || a.dev_rules_out.is_some() || !a.beside.is_empty() {
        return Err(format!("{} is not a CAUCAFall set: --c1, --dev-rules-out and --beside apply to CAUCAFall's (RV.7)", a.set.display()));
    }
    urfall_report(a, &config)
}

/// The configuration's record in every scoring output (RV.3: "Every scorer
/// output records the name and the configuration's Debug string").
fn config_json(config: &(String, PerceptionConfig)) -> serde_json::Value {
    let (name, debug) = configs::record(&config.0, &config.1);
    serde_json::json!({"name": name, "debug": debug})
}

/// The real-data gate's scoring of a UR Fall set (#104), as before RV.
fn urfall_report(a: &Args, config: &(String, PerceptionConfig)) -> Result<(), String> {
    let model = a.model.as_ref().ok_or("--model is required")?;
    let frames = read(&a.set.join("frames.u8"))?;
    let index: Vec<IndexRow> = String::from_utf8_lossy(&read(&a.set.join("index.jsonl"))?)
        .lines()
        .map(|l| serde_json::from_str(l).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    if frames.len() != index.len() * PX {
        return Err(format!("{} frames for {} index rows", frames.len() / PX, index.len()));
    }
    let seqs = realdata::urfall_videos(&index);
    let lab = Lab::world()?;

    let (v, vr): (Vec<SeqResult>, Vec<SeqResult>) = product_arm(&lab, model, config.1, &frames, &seqs)?.into_iter().map(|m| (m.v, m.vr)).unzip();
    let mut runs = vec![
        ArmRun { name: "V".into(), how: "VigilNet through the product path", per_seq: v },
        ArmRun { name: "B0".into(), how: "always on the floor", per_seq: constant_arm(true, &seqs) },
        ArmRun { name: "B1".into(), how: "never on the floor", per_seq: constant_arm(false, &seqs) },
        ArmRun { name: "V-R".into(), how: "VigilNet's boxes and keypoints through rule R", per_seq: vr },
    ];
    if let Some(f) = &a.model_f {
        let fp = product_arm(&lab, f, config.1, &frames, &seqs)?.into_iter().map(|m| m.v).collect();
        runs.push(ArmRun { name: "F".into(), how: "VigilNetF through the product path", per_seq: fp });
    }
    for (name, skeleton, file) in &a.arms {
        let lines: Vec<ArmFrame> = String::from_utf8_lossy(&read(file)?)
            .lines()
            .map(|l| serde_json::from_str(l).map_err(|e| format!("{}: {e}", file.display())))
            .collect::<Result<_, _>>()?;
        if lines.len() != index.len() || lines.iter().enumerate().any(|(k, l)| l.i != k) {
            return Err(format!("{}: {} lines, not one per frame of the set ({})", file.display(), lines.len(), index.len()));
        }
        runs.push(ArmRun { name: name.clone(), how: "pretrained, through rule R", per_seq: rule_arm(&lines, *skeleton, &seqs) });
    }

    // Criterion (i): the better trivial baseline's F1.
    let pooled = |r: &ArmRun| {
        let mut c = Counts::default();
        r.per_seq.iter().for_each(|s| c.merge(&s.counts));
        c
    };
    let baseline_f1 = runs.iter().filter(|r| r.name == "B0" || r.name == "B1").map(|r| pooled(r).f1()).fold(0.0, f64::max);
    // A set with no lying frame (UR Fall's ADLs) scores false alarms only: F1 is undefined there.
    let positives = {
        let c = pooled(&runs[1]);
        c.tp + c.fn_
    };
    let mut rows = Vec::new();
    let mut md = String::new();
    let _ = writeln!(md, "# Real-data gate (#104): {}\n\n{MARK}\n", a.set.display());
    let _ = writeln!(md, "Pre-registration: docs/results/perception_realdata_preregistration.md. One-sided 95 % bounds; F1 bounds by bootstrap over {} sequences ({RESAMPLES} resamples, seed {SEED}).\n", seqs.len());
    let _ = writeln!(md, "| arm | how | F1 | F1 lower | (i) | falls detected | sensitivity lower | (ii) sensitivity | false alarms / non-fall h | rate upper /h |");
    let _ = writeln!(md, "|---|---|---|---|---|---|---|---|---|---|");
    for r in &runs {
        let seq_counts: Vec<Counts> = r.per_seq.iter().map(|s| s.counts).collect();
        let (f1, f1_lower) = bootstrap_f1(&seq_counts, RESAMPLES, SEED);
        let crit_i = positives > 0 && !r.name.starts_with('B') && f1_lower > baseline_f1;
        let oc = outcomes(r, &seqs, a.no_fall_events);
        let falls = oc.iter().filter(|o| o.fall_t.is_some()).count() as u32;
        let detected = oc.iter().filter(|o| o.detected_after_s.is_some()).count() as u32;
        let fa: u32 = oc.iter().map(|o| o.false_alarms).sum();
        let fa_lying = if a.no_fall_events { alarms_while_lying(r, &seqs) } else { 0 };
        let quiet_h: f64 = oc.iter().map(|o| o.quiet_s as f64).sum::<f64>() / 3600.0;
        let sens_lower = if falls > 0 { binomial_lower(detected, falls, ALPHA) } else { 0.0 };
        let sens_point = if falls > 0 { detected as f64 / falls as f64 } else { 0.0 };
        let crit_ii = falls > 0 && sens_point >= SENSITIVITY_POINT && sens_lower >= SENSITIVITY_BOUND;
        let rate_upper = if quiet_h > 0.0 { false_alarm_rate_upper(fa, quiet_h, ALPHA) } else { f64::INFINITY };
        let has_alarms = r.name != "B0" && r.name != "B1";
        let na = || "n/a".to_string();
        let _ = writeln!(
            md,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            r.name,
            r.how,
            if positives > 0 { format!("{f1:.4}") } else { na() },
            if positives > 0 { format!("{f1_lower:.4}") } else { na() },
            if positives == 0 { "n/a" } else if r.name.starts_with('B') { "baseline" } else if crit_i { "pass" } else { "fail" },
            if has_alarms && falls > 0 { format!("{detected} of {falls}") } else { "n/a".into() },
            if has_alarms && falls > 0 { format!("{sens_lower:.4}") } else { "n/a".into() },
            if has_alarms && falls > 0 { if crit_ii { "pass" } else { "fail" }.to_string() } else { "n/a".into() },
            if !has_alarms {
                "n/a".into()
            } else if a.no_fall_events {
                format!("{fa} ({fa_lying} while labelled lying or getting down) / {quiet_h:.3}")
            } else {
                format!("{fa} / {quiet_h:.3}")
            },
            if has_alarms { format!("{rate_upper:.2}") } else { "n/a".into() },
        );
        let c = pooled(r);
        rows.push(serde_json::json!({
            "arm": r.name, "how": r.how, "f1": f1, "f1Lower": f1_lower, "criterionI": crit_i,
            "counts": {"tp": c.tp, "fp": c.fp, "fn": c.fn_, "tn": c.tn},
            "falls": falls, "detected": detected, "sensitivityLower": sens_lower, "criterionIISensitivity": crit_ii,
            "falseAlarms": fa, "nonFallHours": quiet_h, "falseAlarmRateUpperPerH": rate_upper,
            "falseAlarmsWhileLabelledLying": if a.no_fall_events { serde_json::json!(fa_lying) } else { serde_json::Value::Null },
        }));
    }
    let need_h = hours_needed(0, FALSE_ALARMS_PER_H, ALPHA);
    let _ = writeln!(md, "\nFalse-alarm bar (at most 1 per 10 h): not testable here; the bound needs at least {need_h:.1} h of non-fall footage with no false alarm, and these sequences hold the hours above.\n");

    let mut paired = Vec::new();
    let by_name = |n: &str| runs.iter().find(|r| r.name == n);
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    if by_name("F").is_some() {
        pairs.push(("F", "V"));
    }
    for (name, _, _) in &a.arms {
        pairs.push((name.as_str(), "V-R"));
    }
    if !pairs.is_empty() {
        let _ = writeln!(md, "| paired | F1 difference | lower | upper |\n|---|---|---|---|");
    }
    for (x, y) in pairs {
        let (rx, ry) = (by_name(x).unwrap(), by_name(y).unwrap());
        let cx: Vec<Counts> = rx.per_seq.iter().map(|s| s.counts).collect();
        let cy: Vec<Counts> = ry.per_seq.iter().map(|s| s.counts).collect();
        let (d, lo, hi) = paired_f1_difference(&cx, &cy, RESAMPLES, SEED);
        let _ = writeln!(md, "| {x} − {y} | {d:.4} | {lo:.4} | {hi:.4} |");
        paired.push(serde_json::json!({"a": x, "b": y, "f1Difference": d, "lower": lo, "upper": hi}));
    }
    // The product arms' trace: the published row's definition (a floor-state start from
    // EARLY_S before the first lying frame to DETECT_WINDOW_S after it, fall.rs) against
    // the care engine's fall alarm, per sequence.
    let mut traces = Vec::new();
    for r in runs.iter().filter(|r| r.name == "V" || r.name == "F") {
        let oc = outcomes(r, &seqs, a.no_fall_events);
        let mut by_start = 0;
        let mut differ = Vec::new();
        for ((s, video), o) in r.per_seq.iter().zip(&seqs).zip(&oc) {
            let starts: Vec<f32> = s
                .states
                .iter()
                .zip(std::iter::once(None).chain(s.states.iter().map(Some)))
                .filter(|((_, st), prev)| fall::on_floor(*st) && !prev.is_some_and(|(_, p)| fall::on_floor(*p)))
                .map(|((t, _), _)| *t)
                .collect();
            // Each floor-state run: (start, end), end = the first later step off the floor
            // (or the last step), so a run shorter than the care rules' debounce shows.
            let mut runs_floor: Vec<[f32; 2]> = Vec::new();
            let mut open: Option<f32> = None;
            for (t, st) in &s.states {
                match (open, fall::on_floor(*st)) {
                    (None, true) => open = Some(*t),
                    (Some(a), false) => {
                        runs_floor.push([a, *t]);
                        open = None;
                    }
                    _ => {}
                }
            }
            if let (Some(a), Some((t, _))) = (open, s.states.last()) {
                runs_floor.push([a, *t]);
            }
            let by_state = fall::score(&s.states, o.fall_t).time_to_detect_s;
            by_start += by_state.is_some() as u32;
            let row = serde_json::json!({
                "sequence": video.sequence, "fallT": o.fall_t, "floorStateStarts": starts, "floorStateRuns": runs_floor, "alarms": s.alarms,
                "detectedByStateStartAfterS": by_state, "detectedByAlarmAfterS": o.detected_after_s,
            });
            if by_state.is_some() != o.detected_after_s.is_some() {
                differ.push(row.clone());
            }
            traces.push(serde_json::json!({"arm": r.name, "trace": row}));
        }
        let falls = oc.iter().filter(|o| o.fall_t.is_some()).count();
        let _ = writeln!(md, "\n{}: {} of {falls} falls by the published definition (a floor-state start within the window), against the alarms above. Sequences where the two differ:\n", r.name, by_start);
        let _ = writeln!(md, "| sequence | first lying frame (s) | floor-state runs, start–end (s) | fall alarms (s) |\n|---|---|---|---|");
        let fmt = |v: &serde_json::Value| {
            v.as_array().map_or(String::new(), |a| a.iter().map(|x| format!("{:.1}", x.as_f64().unwrap_or(f64::NAN))).collect::<Vec<_>>().join(", "))
        };
        for d in &differ {
            let _ = writeln!(
                md,
                "| {} | {:.1} | {} | {} |",
                d["sequence"].as_str().unwrap_or(""),
                d["fallT"].as_f64().unwrap_or(f64::NAN),
                d["floorStateRuns"].as_array().map_or(String::new(), |rs| rs
                    .iter()
                    .map(|r| format!("{:.1}–{:.1}", r[0].as_f64().unwrap_or(f64::NAN), r[1].as_f64().unwrap_or(f64::NAN)))
                    .collect::<Vec<_>>()
                    .join(", ")),
                fmt(&d["alarms"])
            );
        }
    }
    let report = serde_json::json!({
        "productTraces": traces,
        "marking": MARK,
        "preregistration": "docs/results/perception_realdata_preregistration.md",
        "set": a.set.display().to_string(),
        "sequences": seqs.len(),
        "frames": index.len(),
        "bootstrap": {"resamples": RESAMPLES, "seed": SEED, "alpha": ALPHA},
        "baselineF1": baseline_f1,
        "arms": rows,
        "paired": paired,
        "falseAlarmHoursNeeded": need_h,
        "stepFrames": STEP,
        "fps": FPS,
        "config": config_json(config),
    });
    write_outputs(a, &report, &md)
}

/// The line every CAUCAFall result carries (RV.10), with the fit's word.
fn attribution(fit: &str) -> String {
    let how = if fit == c1::Fit::CentreCrop.as_str() { "centre-cropped" } else { "pillarboxed" };
    format!(
        "CAUCAFall: J. C. Eraso, E. Muñoz, M. Muñoz, J. Pinto (Universidad del Cauca, Universidad de la Amazonia), Mendeley Data V4, 2022, \
         doi:10.17632/7w7fccy7ky.4, CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/); frames converted to grey, {how} and resized \
         to 320 × 180 by Vigil."
    )
}

/// A model scored on a CAUCAFall set.
struct Scored {
    name: String,
    /// "comparator" (V, --model), "candidate" (F, --model-f: M3) or "reported only" (--beside).
    role: &'static str,
    path: PathBuf,
}

fn scored_models(a: &Args) -> Result<Vec<Scored>, String> {
    if !a.arms.is_empty() || a.no_fall_events {
        return Err("--arm and --no-fall-events are UR Fall's; a CAUCAFall set takes neither".into());
    }
    let mut m: Vec<Scored> = a.model.iter().map(|p| Scored { name: "V".into(), role: "comparator", path: p.clone() }).collect();
    m.extend(a.model_f.iter().map(|p| Scored { name: "F".into(), role: "candidate", path: p.clone() }));
    for (name, p) in &a.beside {
        if ["V", "F", "oracle", "B0"].contains(&name.as_str()) || a.beside.iter().filter(|(n, _)| n == name).count() > 1 {
            return Err(format!("--beside {name}: the name is taken"));
        }
        m.push(Scored { name: name.clone(), role: "reported only", path: p.clone() });
    }
    if a.model.is_none() && !m.is_empty() {
        return Err("--model-f and --beside are scored against --model, the comparator".into());
    }
    Ok(m)
}

/// A chain arm on a CAUCAFall set: its trace, score and counts per video.
struct Chain {
    arm: &'static str,
    model: Option<String>,
    traces: Vec<ChainTrace>,
    scores: Vec<VideoScore>,
    counts: ChainCounts,
}

impl Chain {
    fn new(arm: &'static str, model: Option<&str>, traces: Vec<ChainTrace>, videos: &[Video]) -> Chain {
        let scores: Vec<VideoScore> = videos.iter().zip(&traces).map(|(v, t)| realdata::video_score(v, t)).collect();
        let counts = realdata::chain_counts(videos.iter().zip(&scores));
        Chain { arm, model: model.map(str::to_string), traces, scores, counts }
    }

    fn label(&self) -> String {
        self.model.as_ref().map_or(self.arm.to_string(), |m| format!("{} ({m})", self.arm))
    }

    /// Falls caught by C-3's measure.
    fn caught(&self, m: c1::Measure) -> u32 {
        match m {
            c1::Measure::Alarm => self.counts.caught_alarm,
            c1::Measure::FloorState => self.counts.caught_floor_state,
        }
    }
}

/// C-1's and C-2's videos: scored, not kneeling (RV.3 C-1: "every scored frame, the kneeling videos apart").
fn main_video(v: &Video) -> bool {
    v.not_scored().is_none() && v.info().kind != Kind::Kneeling
}

/// A frame arm's counts per video, on the frames `keep` keeps of the videos `pick` picks (else nothing).
fn tallies(videos: &[Video], answers: &[Vec<bool>], pick: impl Fn(&Video) -> bool, keep: impl Fn(&Video, usize) -> bool) -> Vec<Counts> {
    videos.iter().zip(answers).map(|(v, a)| if pick(v) { realdata::frame_counts(v, a, |k| keep(v, k)) } else { Counts::default() }).collect()
}

fn pool(c: &[Counts]) -> Counts {
    let mut t = Counts::default();
    c.iter().for_each(|x| t.merge(x));
    t
}

fn counts_json(c: &Counts) -> serde_json::Value {
    serde_json::json!({"tp": c.tp, "fp": c.fp, "fn": c.fn_, "tn": c.tn})
}

/// A frame arm's measures (RV.3 C-1, C-2): pooled over C-1's videos, one
/// Counts per subject (the bootstrap's unit) and per scored video (the
/// bootstrap beside it), kneeling apart, and by the frames' lighting.
struct FrameScore {
    name: String,
    total: Counts,
    subjects: Vec<Counts>,
    videos: Vec<Counts>,
    kneeling: Counts,
    by_lighting: [(Lighting, Counts); 2],
}

impl FrameScore {
    fn new(name: &str, videos: &[Video], answers: &[Vec<bool>]) -> FrameScore {
        let per_video = tallies(videos, answers, main_video, |_, _| true);
        let kneeling = |v: &Video| v.not_scored().is_none() && v.info().kind == Kind::Kneeling;
        FrameScore {
            name: name.to_string(),
            total: pool(&per_video),
            subjects: realdata::per_subject(videos.iter().zip(per_video.iter().copied())),
            videos: videos.iter().zip(&per_video).filter(|(v, _)| main_video(v)).map(|(_, c)| *c).collect(),
            kneeling: pool(&tallies(videos, answers, kneeling, |_, _| true)),
            by_lighting: [Lighting::Ir, Lighting::Colour].map(|l| (l, pool(&tallies(videos, answers, main_video, |v, k| v.info().lighting[k] == l)))),
        }
    }

    /// F1 and its one-sided lower bound by bootstrap over `units` (None with none).
    fn bound(units: &[Counts]) -> Option<(f64, f64)> {
        (!units.is_empty()).then(|| bootstrap_f1(units, RESAMPLES, SEED))
    }

    fn json(&self) -> serde_json::Value {
        let bound = |u: &[Counts]| Self::bound(u).map(|(f1, lower)| serde_json::json!({"f1": f1, "lower": lower, "units": u.len()}));
        serde_json::json!({
            "arm": self.name, "counts": counts_json(&self.total), "f1": self.total.f1(),
            "subjectLevel": bound(&self.subjects), "videoLevel": bound(&self.videos),
            "kneeling": {"counts": counts_json(&self.kneeling), "f1": self.kneeling.f1()},
            "byLighting": self.by_lighting.iter().map(|(l, c)| serde_json::json!({"lighting": l, "counts": counts_json(c), "f1": c.f1()})).collect::<Vec<_>>(),
        })
    }
}

/// One of RV.3's bars on CAUCAFall, as the scoring run reports it.
struct Bar {
    bar: &'static str,
    verdict: String,
    numbers: String,
    informative: String,
}

const NO_UNINFORMATIVE_RULE: &str = "RV.3 fixes no uninformative rule for this bar";

/// C-1 and C-2 (RV.3): F − V's subject-level lower bound above 0; F's
/// subject-level F1 lower bound above B0's F1 on the same frames.
fn frame_bars(fs: &[FrameScore]) -> Vec<Bar> {
    let find = |n: &str| fs.iter().find(|s| s.name == n);
    let na = |bar, why: &str| Bar { bar, verdict: format!("n/a: {why}"), numbers: String::new(), informative: NO_UNINFORMATIVE_RULE.into() };
    let b0_f1 = fs[0].total.f1();
    let (Some(v), Some(f)) = (find("V"), find("F")) else {
        return vec![na("C-1", "needs --model and --model-f"), na("C-2", "needs --model-f, the candidate")];
    };
    if f.videos.is_empty() {
        return vec![na("C-1", "no scored video"), na("C-2", "no scored video")];
    }
    let (d, lo, hi) = paired_f1_difference(&f.subjects, &v.subjects, RESAMPLES, SEED);
    let (dv, lov, hiv) = paired_f1_difference(&f.videos, &v.videos, RESAMPLES, SEED);
    let (f1, lower) = FrameScore::bound(&f.subjects).unwrap_or_default();
    let verdict = |pass: bool| if pass { "pass" } else { "fail" }.to_string();
    vec![
        Bar {
            bar: "C-1",
            verdict: verdict(lo > 0.0),
            numbers: format!("F − V {d:.4}, subject-level lower {lo:.4} (upper {hi:.4}, {} subjects); video-level {dv:.4}, lower {lov:.4} (upper {hiv:.4}, {} videos)", f.subjects.len(), f.videos.len()),
            informative: NO_UNINFORMATIVE_RULE.into(),
        },
        Bar {
            bar: "C-2",
            verdict: verdict(lower > b0_f1),
            numbers: format!("F's F1 {f1:.4}, subject-level lower {lower:.4}, against B0's F1 {b0_f1:.4} on the same frames"),
            informative: NO_UNINFORMATIVE_RULE.into(),
        },
    ]
}

/// C-3 and C-4 (RV.3), V-F of F against V-F of V: falls caught by C1's
/// measure, at least as many; fall alarms on the footage without a fall, at
/// most as many; each with its uninformative rule (a fail).
fn chain_bars(chains: &[Chain], measure: Option<c1::Measure>, videos: &[Video]) -> Vec<Bar> {
    let vf = |m: &str| chains.iter().find(|c| c.arm == "V-F" && c.model.as_deref() == Some(m));
    let (oracle, b0) = (&chains[0].counts, &chains[1].counts);
    let (Some(v), Some(f), Some(m)) = (vf("V"), vf("F"), measure) else {
        let na = |bar| Bar { bar, verdict: "n/a: needs --model, --model-f and C1's outcomes".into(), numbers: String::new(), informative: String::new() };
        return vec![na("C-3"), na("C-4")];
    };
    let n = oracle.falls_scored as u64;
    let need3 = realdata::fraction_up(n, 1, 2);
    let (cv, cf, co) = (v.caught(m), f.caught(m), chains[0].caught(m));
    let other = match m {
        c1::Measure::Alarm => c1::Measure::FloorState,
        c1::Measure::FloorState => c1::Measure::Alarm,
    };
    let (name, other_name, cv_other, cf_other) = (m.as_str(), other.as_str(), v.caught(other), f.caught(other));
    let informative3 = co as u64 >= need3 && (cv > 0 || cf > 0);
    let caught_by = |c: &Chain, i: usize| match m {
        c1::Measure::Alarm => c.scores[i].caught_alarm,
        c1::Measure::FloorState => c.scores[i].caught_floor_state,
    };
    let discordant: Vec<String> = (0..videos.len())
        .filter(|&i| videos[i].not_scored().is_none() && videos[i].info().kind == Kind::Fall && caught_by(v, i) != caught_by(f, i))
        .map(|i| format!("{} (caught by {})", videos[i].sequence, if caught_by(f, i) { "F" } else { "V" }))
        .collect();
    let lower = |k: u32| if n > 0 { binomial_lower(k, n as u32, ALPHA) } else { 0.0 };
    let verdict = |informative: bool, pass: bool| if !informative { "uninformative: a fail" } else if pass { "pass" } else { "fail" }.to_string();
    let n4 = b0.activity_scored as u64;
    let need4 = realdata::fraction_up(n4, 1, 2);
    let informative4 = b0.activity_alarmed as u64 >= need4;
    let rate = |c: &ChainCounts| {
        let h = c.footage_s / 3600.0;
        if h > 0.0 { format!("{:.2} /h (upper {:.2})", c.false_alarms as f64 / h, false_alarm_rate_upper(c.false_alarms, h, ALPHA)) } else { "no footage".into() }
    };
    vec![
        Bar {
            bar: "C-3",
            verdict: verdict(informative3, cf >= cv),
            numbers: format!(
                "by {name}: F {cf} and V {cv} of {n} falls (exact lower {:.4} and {:.4}); discordant: {}; the oracle's ceiling {} by the alarm, {} by the floor state; by {other_name}: F {cf_other}, V {cv_other}",
                lower(cf),
                lower(cv),
                if discordant.is_empty() { "none".into() } else { discordant.join(", ") },
                oracle.caught_alarm,
                oracle.caught_floor_state
            ),
            informative: format!("the oracle reaches {name} on {co} of the {n} falls scored (needs {need3}, half rounded up); F and V not both 0: {}", cv > 0 || cf > 0),
        },
        Bar {
            bar: "C-4",
            verdict: verdict(informative4, f.counts.false_alarms <= v.counts.false_alarms),
            numbers: format!(
                "fall alarms on {:.3} h without a fall: F {}, {}; V {}, {}",
                v.counts.footage_s / 3600.0,
                f.counts.false_alarms,
                rate(&f.counts),
                v.counts.false_alarms,
                rate(&v.counts)
            ),
            informative: format!("B0 alarms in {} of the {n4} activity videos scored (needs {need4}, half rounded up)", b0.activity_alarmed),
        },
    ]
}

/// RV's arms on a CAUCAFall set (module doc). The label arms read the
/// index only; the frames are read only for the models.
fn caucafall_report(a: &Args, config: &(String, PerceptionConfig)) -> Result<(), String> {
    use serde_json::json;
    let models = scored_models(a)?;
    let (doc, prep) = c1::for_set(a.c1.as_deref(), &a.set, !models.is_empty())?.ok_or("not a CAUCAFall set")?;
    if let Some(p) = a.dev_rules_out.as_ref().filter(|p| p.exists()) {
        return Err(format!("refused: {} exists; --dev-rules-out writes a new file only", p.display()));
    }
    let index_bytes = read(&a.set.join("index.jsonl"))?;
    let rows: Vec<CaucaRow> = String::from_utf8_lossy(&index_bytes)
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(k, l)| serde_json::from_str(l).map_err(|e| format!("index.jsonl line {}: {e}", k + 1)))
        .collect::<Result<_, _>>()?;
    let frames_path = a.set.join("frames.u8");
    let size = std::fs::metadata(&frames_path).map_err(|e| format!("{}: {e}", frames_path.display()))?.len();
    if size != (rows.len() * PX) as u64 {
        return Err(format!("{} bytes of frames for {} index rows", size, rows.len()));
    }
    let frames = if models.is_empty() { None } else { Some(read(&frames_path)?) };
    // The files' sha256, beside the ones prepared.json names, recorded. A difference
    // can remain only on the development side (a probe of the set carries
    // prepared.json along with other frames, probes.py): on the test side
    // `c1::for_set` has refused any file prepared.json does not name.
    let sha = vigil_perception_lab::cloud_file::sha256_hex;
    let (index_sha256, frames_sha256) = (sha(&index_bytes), frames.as_deref().map(sha));
    let differs: Vec<&str> = [("index.jsonl", &prep.index_sha256, Some(&index_sha256)), ("frames.u8", &prep.frames_sha256, frames_sha256.as_ref())]
        .into_iter()
        .filter(|(_, named, got)| matches!((named, got), (Some(n), Some(g)) if n != *g))
        .map(|(what, _, _)| what)
        .collect();
    let videos = realdata::caucafall_videos(&rows)?;
    let subjects: BTreeSet<&str> = rows.iter().map(|r| r.subject.as_str()).collect();
    let listed: BTreeSet<&str> = prep.subjects.iter().map(String::as_str).collect();
    if subjects != listed {
        return Err(format!("refused: the index's subjects {subjects:?} are not prepared.json's {listed:?}"));
    }
    let dev_side = subjects.iter().all(|s| c1::DEV.contains(s));
    if !dev_side && subjects.iter().any(|s| c1::DEV.contains(s)) {
        return Err(format!("refused: {} holds subjects of both sides: {subjects:?}", a.set.display()));
    }
    if !dev_side && models.is_empty() {
        return Err(format!(
            "refused: {} holds test subjects: their label-only counts are computed only inside the scoring run, with the models (RV.3)",
            a.set.display()
        ));
    }
    if a.dev_rules_out.is_some() && subjects != c1::DEV.into_iter().collect::<BTreeSet<&str>>() {
        return Err(format!("refused: --dev-rules-out needs the four development subjects {:?} (RV.11); this set holds {subjects:?}", c1::DEV));
    }

    let lab = if models.is_empty() { None } else { Some(Lab::world()?) };
    let runs: Vec<Vec<ModelArms>> = match (&lab, &frames) {
        (Some(lab), Some(frames)) => models.iter().map(|m| product_arm(lab, &m.path, config.1, frames, &videos)).collect::<Result<_, _>>()?,
        _ => Vec::new(),
    };
    let oracle = videos.iter().map(|v| realdata::chain_trace(v, |k| (v.label[k] == 1, (v.label[k] == 1) as u8 as f32))).collect();
    let b0 = videos.iter().map(|v| realdata::chain_trace(v, |_| (true, 1.0))).collect();
    let mut chains = vec![Chain::new("oracle", None, oracle, &videos), Chain::new("B0", None, b0, &videos)];
    // Each frame arm's answer on every frame of every video: B0's, then each model's frame rule.
    let mut frame_answers: Vec<(String, Vec<Vec<bool>>)> = vec![("B0".into(), videos.iter().map(|v| vec![true; v.idx.len()]).collect())];
    for (m, r) in models.iter().zip(&runs) {
        chains.push(Chain::new("V-F", Some(&m.name), r.iter().map(|x| x.vf.clone()).collect(), &videos));
        let product = r.iter().map(|x| ChainTrace { states: x.v.states.clone(), alarms: x.v.alarms.clone() }).collect();
        chains.push(Chain::new("V", Some(&m.name), product, &videos));
        frame_answers.push((m.name.clone(), r.iter().map(|x| x.answers.clone()).collect()));
    }
    let fs: Vec<FrameScore> = frame_answers.iter().map(|(name, answers)| FrameScore::new(name, &videos, answers)).collect();
    let measure = doc.outcomes.as_ref().map(|o| o.c3_measure);
    let mut bars = frame_bars(&fs);
    bars.extend(chain_bars(&chains, measure, &videos));
    let side = if dev_side { "development" } else { "test" };

    // C1's development rules (RV.11), on the development side: the oracle on the falls, B0 on the activity videos.
    let subject_list: Vec<String> = subjects.iter().map(|s| s.to_string()).collect();
    let dev_rules = dev_side.then(|| {
        let (o, b) = (&chains[0].counts, &chains[1].counts);
        let c3 = c1::C3Dev { falls_scored: o.falls_scored.into(), oracle_alarm: o.caught_alarm.into(), oracle_floor_state: o.caught_floor_state.into() };
        let c4 = c1::C4Dev { videos_scored: b.activity_scored.into(), b0_alarm: b.activity_alarmed.into() };
        (c1::dev_rules(&doc.items_sha256, &subject_list, c3, c4), c1::measure_by_counts(&c3), c1::c4_informative(&c4))
    });
    if let (Some(p), Some((rules, _, _))) = (&a.dev_rules_out, &dev_rules) {
        use std::io::Write as _;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(p).map_err(|e| format!("{}: {e}", p.display()))?;
        f.write_all((serde_json::to_string_pretty(rules).unwrap() + "\n").as_bytes()).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    // RV.6 step 10, on the development side: F's frame F1 above V's.
    let gate = match (dev_side, fs.iter().find(|s| s.name == "V"), fs.iter().find(|s| s.name == "F")) {
        (true, Some(v), Some(f)) => Some((f.total.f1(), v.total.f1())),
        _ => None,
    };

    let not_scored: Vec<&Video> = videos.iter().filter(|v| v.not_scored().is_some()).collect();
    let scored_of = |k: Kind| videos.iter().filter(|v| v.not_scored().is_none() && v.info().kind == k).count();
    let folders: BTreeSet<&str> = videos.iter().map(|v| v.info().activity.as_str()).collect();
    let by_activity: Vec<serde_json::Value> = folders
        .iter()
        .map(|folder| {
            let pick = |v: &Video| v.info().activity == *folder && v.not_scored().is_none();
            let frame_arms: Vec<serde_json::Value> = frame_answers
                .iter()
                .map(|(name, answers)| {
                    let c = pool(&tallies(&videos, answers, pick, |_, _| true));
                    json!({"arm": name, "counts": counts_json(&c), "f1": c.f1()})
                })
                .collect();
            let chain_arms: Vec<serde_json::Value> = chains
                .iter()
                .map(|c| json!({"arm": c.arm, "model": c.model, "counts": realdata::chain_counts(videos.iter().zip(&c.scores).filter(|(v, _)| v.info().activity == *folder))}))
                .collect();
            json!({"activityFolder": folder, "videosScored": videos.iter().filter(|v| pick(v)).count(), "frameArms": frame_arms, "chainArms": chain_arms})
        })
        .collect();
    let per_video: Vec<serde_json::Value> = videos
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let info = v.info();
            let arms: Vec<serde_json::Value> = chains
                .iter()
                .map(|c| json!({"arm": c.arm, "model": c.model, "alarms": c.traces[i].alarms, "caughtAlarm": c.scores[i].caught_alarm, "caughtFloorState": c.scores[i].caught_floor_state, "falseAlarms": c.scores[i].false_alarms}))
                .collect();
            json!({
                "sequence": v.sequence, "subject": info.subject, "activityFolder": info.activity, "kind": info.kind, "frames": v.idx.len(),
                "scoredFrames": v.label.iter().filter(|&&l| l != 0).count(), "steps": v.steps.len(), "firstFloorT": info.first_floor_t,
                "notScored": v.not_scored(), "chains": arms,
            })
        })
        .collect();
    let fit = prep.fit.clone().unwrap_or_default();
    let need_h = hours_needed(0, FALSE_ALARMS_PER_H, ALPHA);
    let report = json!({
        "preregistration": "docs/results/perception_realvideo_preregistration.md",
        "dataset": "CAUCAFall",
        "attribution": attribution(&fit),
        "set": a.set.display().to_string(),
        "side": side,
        "subjects": subject_list,
        "c1": {"file": a.c1.as_ref().map(|p| p.display().to_string()), "itemsSha256": doc.items_sha256, "complete": doc.outcomes.is_some(), "c3Measure": measure, "fit": doc.outcomes.as_ref().map(|o| o.fit)},
        "prepared": {
            "fit": prep.fit, "indexSha256": index_sha256, "framesSha256": frames_sha256,
            "indexSha256Named": prep.index_sha256, "framesSha256Named": prep.frames_sha256, "differFromNamed": differs,
        },
        "config": config_json(config),
        "steps": {"tickS": TICK_S, "rule": "the frame nearest each tick t = 0, 0.2, 0.4 … s up to the last frame (a tie: the earlier frame), each frame stepped once"},
        "bootstrap": {"resamples": RESAMPLES, "seed": SEED, "alpha": ALPHA, "unit": "subject", "beside": "video"},
        "models": models.iter().map(|m| json!({"name": m.name, "role": m.role, "path": m.path.display().to_string()})).collect::<Vec<_>>(),
        "videos": {"total": videos.len(), "scored": {"fall": scored_of(Kind::Fall), "activity": scored_of(Kind::Activity), "kneeling": scored_of(Kind::Kneeling)}},
        "notScored": not_scored.iter().map(|v| json!({"subject": v.info().subject, "activityFolder": v.info().activity, "kind": v.info().kind, "rule": v.not_scored(), "kneeling": v.info().kind == Kind::Kneeling})).collect::<Vec<_>>(),
        "bars": bars.iter().map(|b| json!({"bar": b.bar, "verdict": b.verdict, "numbers": b.numbers, "informative": b.informative, "gating": !dev_side})).collect::<Vec<_>>(),
        "frameArms": fs.iter().map(FrameScore::json).collect::<Vec<_>>(),
        "chainArms": chains.iter().map(|c| json!({"arm": c.arm, "model": c.model, "counts": c.counts})).collect::<Vec<_>>(),
        "byActivity": by_activity,
        "devRules": dev_rules.as_ref().map(|(r, m, c4)| json!({"output": r, "c3MeasureByRule": m, "c4Informative": c4, "written": a.dev_rules_out.as_ref().map(|p| p.display().to_string())})),
        "devGate": gate.map(|(f, v)| json!({"fF1": f, "vF1": v, "fAboveV": f > v})),
        "falseAlarmHoursNeeded": need_h,
        "perVideo": per_video,
    });

    let mut md = String::new();
    let _ = writeln!(md, "# RV's CAUCAFall arms: {}\n\n{}\n", a.set.display(), attribution(&fit));
    let _ = writeln!(
        md,
        "Pre-registration: docs/results/perception_realvideo_preregistration.md (RV.2.1, RV.3). The {side} side: {}. C1: items sha256 {}, {}. Configuration `{}`: `{}`. Steps: the frame nearest each {TICK_S} s tick. One-sided 95 % bounds; F1 bounds by bootstrap over the {} subjects (the unit), and beside it over the scored videos, {RESAMPLES} resamples, seed {SEED}.\n",
        subject_list.join(", "),
        doc.items_sha256,
        measure.map_or("items only".to_string(), |m| format!("complete, C-3's measure {}", m.as_str())),
        config.0,
        configs::record(&config.0, &config.1).1,
        subject_list.len()
    );
    for m in &models {
        let _ = writeln!(md, "- {} ({}): {}", m.name, m.role, m.path.display());
    }
    if !differs.is_empty() {
        let _ = writeln!(md, "\n**The sha256 of {} is not the one prepared.json names** (a probe of the set, or another set's prepared.json).", differs.join(" and "));
    }
    let _ = writeln!(
        md,
        "\n{} videos; scored: {} falls, {} activities, {} kneeling (apart). Not scored: {}.\n",
        videos.len(),
        scored_of(Kind::Fall),
        scored_of(Kind::Activity),
        scored_of(Kind::Kneeling),
        not_scored.len()
    );
    if !not_scored.is_empty() {
        let _ = writeln!(md, "| subject | activity folder | rule |\n|---|---|---|");
        for v in &not_scored {
            let kneel = if v.info().kind == Kind::Kneeling { " (kneeling)" } else { "" };
            let _ = writeln!(md, "| {} | {} | {}{kneel} |", v.info().subject, v.info().activity, v.not_scored().unwrap_or(""));
        }
    }
    let _ = writeln!(md, "\n| bar | verdict | numbers | informative |\n|---|---|---|---|");
    for b in &bars {
        let _ = writeln!(md, "| {} | {} | {} | {} |", b.bar, b.verdict, b.numbers, b.informative);
    }
    if dev_side {
        let _ = writeln!(md, "\nThe development side: the bars gate on the test subjects only (RV.3); reported here.");
    }
    let _ = writeln!(md, "\n| frame arm | TP / FP / FN / TN | F1 | subject-level lower | video-level lower | ir F1 | colour F1 | kneeling F1 |\n|---|---|---|---|---|---|---|---|");
    for s in &fs {
        let lower = |u: &[Counts]| FrameScore::bound(u).map_or("n/a".to_string(), |(_, lo)| format!("{lo:.4}"));
        let c = &s.total;
        let (ir, colour) = (s.by_lighting[0].1.f1(), s.by_lighting[1].1.f1());
        let _ = writeln!(md, "| {} | {} / {} / {} / {} | {:.4} | {} | {} | {ir:.4} | {colour:.4} | {:.4} |", s.name, c.tp, c.fp, c.fn_, c.tn, c.f1(), lower(&s.subjects), lower(&s.videos), s.kneeling.f1());
    }
    let _ = writeln!(md, "\n| chain arm | falls caught: alarm / floor state | fall alarms without a fall / h | activity videos alarmed | kneeling videos alarmed |\n|---|---|---|---|---|");
    for c in &chains {
        let k = &c.counts;
        let _ = writeln!(
            md,
            "| {} | {} / {} of {} | {} / {:.3} | {} of {} | {} of {} |",
            c.label(),
            k.caught_alarm,
            k.caught_floor_state,
            k.falls_scored,
            k.false_alarms,
            k.footage_s / 3600.0,
            k.activity_alarmed,
            k.activity_scored,
            k.kneeling_alarmed,
            k.kneeling_scored
        );
    }
    let _ = writeln!(md, "\nThe product's bar of 1 false alarm in 10 h needs at least {need_h:.1} h without an alarm (realdata.rs `hours_needed`): not testable here, stated, not gated (RV.3 C-4).");
    if let Some((_, by_rule, c4_ok)) = &dev_rules {
        let (o, b) = (&chains[0].counts, &chains[1].counts);
        let _ = writeln!(
            md,
            "\nC1's development rules (RV.11): the oracle's alarm in {} and floor state in {} of {} falls, so C-3's measure by RV.3's rule is {}; B0 alarms in {} of {} activity videos, so C-4's check {}.",
            o.caught_alarm,
            o.caught_floor_state,
            o.falls_scored,
            by_rule.map_or("none (the plan stops)".to_string(), |m| m.as_str().to_string()),
            b.activity_alarmed,
            b.activity_scored,
            if *c4_ok { "passes" } else { "fails (the plan stops)" }
        );
    }
    if let Some((f, v)) = gate {
        let _ = writeln!(md, "\nThe development gate (RV.6 step 10): F's frame F1 {f:.4}, V's {v:.4}: F {} V's.", if f > v { "is above" } else { "is not above" });
    }
    write_outputs(a, &report, &md)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn repo(rel: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").join(rel)
    }

    /// A scratch folder of its own below the test run's temporary folder.
    fn scratch(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("vigil-realdata-{name}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn s(p: &Path) -> String {
        p.to_str().unwrap().to_string()
    }

    fn run_with(argv: &[String]) -> Result<(), String> {
        run(&args(argv.iter().cloned())?)
    }

    fn read_json(p: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
    }

    /// c1_examples.json's base, complete, and the same with its outcomes null
    /// (the items alone); and their items' sha256.
    fn c1_files(dir: &Path) -> (PathBuf, PathBuf, String) {
        let mut base = read_json(&repo("tools/perception/realgap/c1_examples.json"))["base"].clone();
        let (complete, items) = (dir.join("c1.json"), dir.join("c1-items.json"));
        std::fs::write(&complete, base.to_string()).unwrap();
        base["outcomes"] = Value::Null;
        std::fs::write(&items, base.to_string()).unwrap();
        (complete, items, base["items_sha256"].as_str().unwrap().to_string())
    }

    /// One video: "subject/folder", its kind, n frames at fps from t = 0, on
    /// the floor from frame `floor_from` (with its first on-the-floor time if
    /// `first_floor`), or no frame scored.
    struct Clip {
        seq: String,
        kind: &'static str,
        n: usize,
        fps: f64,
        floor_from: Option<usize>,
        unscored: bool,
        first_floor: bool,
    }

    fn clip(seq: &str, kind: &'static str, n: usize, fps: f64, floor_from: Option<usize>) -> Clip {
        Clip { seq: seq.into(), kind, n, fps, floor_from, unscored: false, first_floor: kind == "fall" && floor_from.is_some() }
    }

    /// The clips' index rows, as RV.2.1 lists them.
    fn rows(clips: &[Clip]) -> Vec<Value> {
        let mut out = Vec::new();
        for c in clips {
            let (subject, activity) = c.seq.split_once('/').unwrap();
            let first_floor_t = c.floor_from.filter(|_| c.first_floor).map(|k| k as f64 / c.fps);
            for k in 0..c.n {
                let label = if c.unscored { 0 } else if c.floor_from.is_some_and(|f| k >= f) { 1 } else { -1 };
                out.push(json!({
                    "subject": subject, "sequence": c.seq, "activity": activity, "kind": c.kind, "frame": k, "t": k as f64 / c.fps,
                    "label": label, "scored": label != 0, "first_floor_t": first_floor_t, "boxes": [], "lighting": if k % 3 == 0 { "colour" } else { "ir" },
                    "raw_label": "made up",
                }));
            }
        }
        out
    }

    /// A prepared set in `dir`/set: index.jsonl, zero frames of the right
    /// length, and prepared.json naming them, the items and the fit.
    fn write_set(dir: &Path, rows: &[Value], items_sha256: &str, fit: &str) -> PathBuf {
        let set = dir.join("set");
        std::fs::create_dir_all(&set).unwrap();
        let index: String = rows.iter().map(|r| r.to_string() + "\n").collect();
        let frames = vec![0u8; rows.len() * PX];
        std::fs::write(set.join("index.jsonl"), &index).unwrap();
        std::fs::write(set.join("frames.u8"), &frames).unwrap();
        let subjects: BTreeSet<&str> = rows.iter().map(|r| r["subject"].as_str().unwrap()).collect();
        let sha = vigil_perception_lab::cloud_file::sha256_hex;
        let prepared = json!({
            "dataset": "CAUCAFall", "c1_items_sha256": items_sha256, "fit": fit, "subjects": subjects,
            "frames_sha256": sha(&frames), "index_sha256": sha(index.as_bytes()),
        });
        std::fs::write(set.join("prepared.json"), prepared.to_string()).unwrap();
        set
    }

    /// The four development subjects: a fall (on the floor from 3 s), a walk
    /// and a kneeling video each; subject-05 also an activity with no scored
    /// frame and a fall with no first on-the-floor frame; subject-07's
    /// kneeling video keeps no scored frame.
    fn dev_clips() -> Vec<Clip> {
        let mut c = Vec::new();
        for subject in c1::DEV {
            c.push(clip(&format!("{subject}/Fall back"), "fall", 23 * 8, 23.0, Some(69)));
            c.push(clip(&format!("{subject}/Walk"), "activity", 23 * 6, 23.0, None));
            c.push(Clip { unscored: subject == "subject-07", ..clip(&format!("{subject}/Kneel"), "kneeling", 23 * 4, 23.0, Some(47)) });
        }
        c.push(Clip { unscored: true, ..clip("subject-05/Pick up", "activity", 23 * 3, 23.0, None) });
        c.push(clip("subject-05/Fall left", "fall", 23 * 3, 23.0, None));
        c
    }

    #[test]
    fn the_label_arms_run_on_the_development_items_and_write_the_dev_rules() {
        let dir = scratch("dev");
        let (_, items, sha) = c1_files(&dir);
        let set = write_set(&dir, &rows(&dev_clips()), &sha, "pillarbox");
        let (out, md, rules) = (dir.join("out.json"), dir.join("out.md"), dir.join("rules.json"));
        let argv: Vec<String> = ["--set", &s(&set), "--c1", &s(&items), "--dev-rules-out", &s(&rules), "--out-json", &s(&out), "--out-md", &s(&md)].map(String::from).to_vec();
        run_with(&argv).unwrap();
        let want = json!({
            "schema": "vigil-realvideo-dev-rules-v1", "c1_items_sha256": sha, "subjects": c1::DEV,
            "c3_dev": {"falls_scored": 4, "oracle_alarm": 4, "oracle_floor_state": 4}, "c4_dev": {"videos_scored": 4, "b0_alarm": 4},
        });
        assert_eq!(read_json(&rules), want);
        let o = read_json(&out);
        assert_eq!((o["side"].as_str(), o["c1"]["complete"].as_bool()), (Some("development"), Some(false)));
        assert_eq!(
            o["notScored"],
            json!([
                {"subject": "subject-05", "activityFolder": "Fall left", "kind": "fall", "rule": "no first on-the-floor frame", "kneeling": false},
                {"subject": "subject-05", "activityFolder": "Pick up", "kind": "activity", "rule": "no scored frame", "kneeling": false},
                {"subject": "subject-07", "activityFolder": "Kneel", "kind": "kneeling", "rule": "no scored frame", "kneeling": true},
            ])
        );
        assert_eq!(o["videos"]["scored"], json!({"fall": 4, "activity": 4, "kneeling": 3}));
        assert_eq!((o["devRules"]["c3MeasureByRule"].as_str(), o["devRules"]["c4Informative"].as_bool()), (Some("alarm"), Some(true)));
        assert_eq!(o["config"], json!({"name": configs::default_name().unwrap(), "debug": format!("{:?}", PerceptionConfig::default())}));
        assert!(o["bars"].as_array().unwrap().iter().all(|b| b["verdict"].as_str().unwrap().starts_with("n/a")), "{}", o["bars"]);
        assert_eq!(o["frameArms"].as_array().unwrap().len(), 1, "B0 alone without a model");
        assert_eq!(o["prepared"]["framesSha256"], Value::Null, "the label arms read no frame");
        assert_eq!((&o["prepared"]["indexSha256"], &o["prepared"]["differFromNamed"]), (&o["prepared"]["indexSha256Named"], &json!([])));
        let text = std::fs::read_to_string(&md).unwrap();
        assert!(text.contains("frames converted to grey, pillarboxed and resized to 320 × 180 by Vigil."), "{text}");
        // Never over a file that exists.
        let before = std::fs::read(&rules).unwrap();
        let e = run_with(&argv).unwrap_err();
        assert!(e.contains("exists"), "{e}");
        assert_eq!(std::fs::read(&rules).unwrap(), before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn edit_prepared(set: &Path, key: &str, v: Value) {
        let mut p = read_json(&set.join("prepared.json"));
        p[key] = v;
        std::fs::write(set.join("prepared.json"), p.to_string()).unwrap();
    }

    /// The refusals of a CAUCAFall run, each before anything is scored.
    #[test]
    fn a_caucafall_set_is_refused_without_its_c1_or_with_files_it_does_not_name() {
        let dir = scratch("refusals");
        let (complete, items, sha) = c1_files(&dir);
        let set = write_set(&dir, &rows(&dev_clips()), &sha, "pillarbox");
        let out = s(&dir.join("out.json"));
        let refused = |extra: &[&str], what: &str| {
            let mut argv: Vec<String> = ["--set", &s(&set), "--out-json", &out].map(String::from).to_vec();
            argv.extend(extra.iter().map(|x| x.to_string()));
            let e = run_with(&argv).unwrap_err();
            assert!(e.contains(what), "{extra:?}: {e}");
        };
        let (complete, items) = (s(&complete), s(&items));
        refused(&[], "--c1 FILE");
        refused(&["--c1", &items, "--model", "m.onnx"], "items only");
        refused(&["--c1", &complete, "--model-f", "m.onnx"], "against --model");
        refused(&["--c1", &items, "--arm", "p1=coco17:p1.jsonl"], "UR Fall's");
        refused(&["--c1", &complete, "--model", "m.onnx", "--beside", "V=m.onnx"], "taken");
        refused(&["--c1", &items, "--config", "p0"], "not a configuration name");
        edit_prepared(&set, "c1_items_sha256", json!("0".repeat(64)));
        refused(&["--c1", &items], "prepared with C1 items");
        edit_prepared(&set, "c1_items_sha256", json!(sha));
        edit_prepared(&set, "fit", json!("centre-crop"));
        refused(&["--c1", &complete], "fit");
        // Another index's sha256 in prepared.json is recorded, not refused (probes.py carries prepared.json along).
        edit_prepared(&set, "index_sha256", json!("0".repeat(64)));
        run_with(&["--set", &s(&set), "--c1", &items, "--out-json", &out, "--out-md", &s(&dir.join("out.md"))].map(String::from)).unwrap();
        assert_eq!(read_json(Path::new(&out))["prepared"]["differFromNamed"], json!(["index.jsonl"]));
        edit_prepared(&set, "subjects", json!(["subject-02"]));
        refused(&["--c1", &items], "not prepared.json's");
        std::fs::write(set.join("frames.u8"), [0u8; 3]).unwrap();
        refused(&["--c1", &items], "bytes of frames");
        // --dev-rules-out needs all four development subjects.
        let two = scratch("refusals-two");
        let one = write_set(&two, &rows(&[clip("subject-02/Walk", "activity", 30, 23.0, None)]), &sha, "pillarbox");
        let argv = ["--set", &s(&one), "--c1", &items, "--dev-rules-out", &s(&two.join("r.json")), "--out-json", &out].map(String::from);
        assert!(run_with(&argv).unwrap_err().contains("four development subjects"));
        // A UR Fall set takes no --c1.
        let ur = scratch("refusals-urfall");
        std::fs::write(ur.join("index.jsonl"), "{\"sequence\": \"fall-01\", \"frame\": 0, \"label\": -1}\n").unwrap();
        let argv = ["--set", &s(&ur), "--c1", &items, "--model", "m.onnx", "--out-json", &out].map(String::from);
        assert!(run_with(&argv).unwrap_err().contains("not a CAUCAFall set"));
        // --config belongs to scoring a set.
        let latency = ["--latency", "m.onnx", "--config", "cell", "--out-json", "o.json"].map(String::from);
        assert!(args(latency.into_iter()).is_err());
        for d in [&dir, &two, &ur] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn test_subjects_are_scored_only_with_the_models() {
        let dir = scratch("test-side");
        let (_, items, sha) = c1_files(&dir);
        let set = write_set(&dir, &rows(&[clip("subject-01/Walk", "activity", 30, 23.0, None)]), &sha, "pillarbox");
        let argv = |set: &Path| ["--set", &s(set), "--c1", &s(&items), "--out-json", &s(&dir.join("o.json"))].map(String::from);
        assert!(run_with(&argv(&set)).unwrap_err().contains("only inside the scoring run"));
        let both = scratch("both-sides");
        let mixed = rows(&[clip("subject-01/Walk", "activity", 30, 23.0, None), clip("subject-02/Walk", "activity", 30, 23.0, None)]);
        let set = write_set(&both, &mixed, &sha, "pillarbox");
        assert!(run_with(&argv(&set)).unwrap_err().contains("both sides"));
        for d in [&dir, &both] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    /// A run on test subjects, the registered scoring run among them, refuses
    /// a set whose index.jsonl or frames.u8 is not the file its prepared.json
    /// names, before it reads a row or runs a model, and writes nothing; with
    /// the files as named it passes that gate (and, without models, stops at
    /// the next refusal). The development side records instead (the test above).
    #[test]
    fn a_test_side_set_that_is_not_its_prepared_files_is_refused_before_anything_is_scored() {
        let dir = scratch("test-side-files");
        let (complete, _, sha) = c1_files(&dir);
        let clips = [clip("subject-01/Fall back", "fall", 41, 5.0, Some(15)), clip("subject-03/Walk", "activity", 21, 5.0, None)];
        let set = write_set(&dir, &rows(&clips), &sha, "pillarbox");
        let model = s(&repo("perception/models/vigilnet_int8.onnx"));
        let (out, md) = (dir.join("out.json"), dir.join("out.md"));
        let scoring = ["--set", &s(&set), "--c1", &s(&complete), "--model", &model, "--model-f", &model, "--out-json", &s(&out), "--out-md", &s(&md)].map(String::from);
        let (index, frames) = (std::fs::read(set.join("index.jsonl")).unwrap(), std::fs::read(set.join("frames.u8")).unwrap());
        let changed = String::from_utf8(index.clone()).unwrap().replacen("\"label\":-1", "\"label\":1", 1);
        assert_ne!(changed.as_bytes(), index.as_slice());
        std::fs::write(set.join("index.jsonl"), &changed).unwrap();
        let e = run_with(&scoring).unwrap_err();
        assert!(e.contains("is a test-side set") && e.contains("index.jsonl (sha256 "), "{e}");
        std::fs::write(set.join("index.jsonl"), &index).unwrap();
        let mut one = frames.clone();
        one[0] = 1;
        std::fs::write(set.join("frames.u8"), &one).unwrap();
        let e = run_with(&scoring).unwrap_err();
        assert!(e.contains("is a test-side set") && e.contains("frames.u8 (sha256 "), "{e}");
        assert!(!out.exists() && !md.exists(), "nothing written");
        std::fs::write(set.join("frames.u8"), &frames).unwrap();
        let labels_only = ["--set", &s(&set), "--c1", &s(&complete), "--out-json", &s(&out)].map(String::from);
        assert!(run_with(&labels_only).unwrap_err().contains("only inside the scoring run"), "the files as named pass the gate");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Every model arm on a tiny test set through the shipped INT8 model,
    /// twice (as V and as F), under `--config companion`: the frames are zero
    /// bytes, so this tests the plumbing, not the model. F and V are one
    /// model, so C-1's paired difference is 0 and C-1 fails.
    #[test]
    fn the_model_arms_score_a_tiny_test_set_through_the_shipped_model() {
        let dir = scratch("models");
        let (complete, _, sha) = c1_files(&dir);
        let mut clips = Vec::new();
        for subject in ["subject-01", "subject-03"] {
            clips.push(clip(&format!("{subject}/Fall back"), "fall", 41, 5.0, Some(15)));
            clips.push(clip(&format!("{subject}/Walk"), "activity", 21, 5.0, None));
            clips.push(clip(&format!("{subject}/Kneel"), "kneeling", 16, 5.0, Some(8)));
        }
        let set = write_set(&dir, &rows(&clips), &sha, "pillarbox");
        let model = s(&repo("perception/models/vigilnet_int8.onnx"));
        let (out, md) = (dir.join("out.json"), dir.join("out.md"));
        let argv = ["--set", &s(&set), "--c1", &s(&complete), "--model", &model, "--model-f", &model, "--config", "companion", "--out-json", &s(&out), "--out-md", &s(&md)].map(String::from);
        run_with(&argv).unwrap();
        let o = read_json(&out);
        assert_eq!((o["side"].as_str(), o["c1"]["c3Measure"].as_str()), (Some("test"), Some("alarm")));
        assert_eq!(o["config"], json!({"name": "companion", "debug": format!("{:?}", configs::by_name("companion").unwrap())}));
        let frames = o["frameArms"].as_array().unwrap();
        assert_eq!(frames.iter().map(|f| f["arm"].as_str().unwrap()).collect::<Vec<_>>(), ["B0", "V", "F"]);
        assert_eq!(frames[1]["counts"], frames[2]["counts"]);
        let c = &frames[1]["counts"];
        let total: u64 = ["tp", "fp", "fn", "tn"].iter().map(|k| c[k].as_u64().unwrap()).sum();
        assert_eq!(total, 2 * (41 + 21), "every scored frame of the falls and the activities, kneeling apart");
        let chains = o["chainArms"].as_array().unwrap();
        let label = |c: &Value| format!("{} {}", c["arm"].as_str().unwrap(), c["model"].as_str().unwrap_or("-"));
        assert_eq!(chains.iter().map(label).collect::<Vec<_>>(), ["oracle -", "B0 -", "V-F V", "V V", "V-F F", "V F"]);
        assert_eq!(chains[2]["counts"], chains[4]["counts"]);
        assert_eq!((chains[0]["counts"]["fallsScored"].as_u64(), chains[0]["counts"]["caughtAlarm"].as_u64()), (Some(2), Some(2)));
        let bars = o["bars"].as_array().unwrap();
        assert_eq!(bars.iter().map(|b| b["bar"].as_str().unwrap()).collect::<Vec<_>>(), ["C-1", "C-2", "C-3", "C-4"]);
        assert_eq!(bars[0]["verdict"], "fail", "{}", bars[0]);
        assert!(bars[0]["numbers"].as_str().unwrap().starts_with("F − V 0.0000, subject-level lower 0.0000"), "{}", bars[0]);
        assert!(bars.iter().all(|b| b["gating"] == true && !b["verdict"].as_str().unwrap().starts_with("n/a")), "{bars:?}");
        assert!(bars[3]["informative"].as_str().unwrap().starts_with("B0 alarms in 2 of the 2 activity videos"), "{}", bars[3]);
        assert_eq!(o["perVideo"].as_array().unwrap().len(), 6);
        assert_eq!(o["notScored"], json!([]));
        assert!(o["prepared"]["framesSha256"].is_string());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The UR Fall test's set folder for the process `pid`, below the temporary
    /// folder (#267). It was one fixed folder, so two runs at once on one
    /// TMPDIR (two verifies) wrote each other's frames.u8 and one scored "0
    /// frames for 70 index rows".
    fn urfall_fixture_dir(pid: u32) -> PathBuf {
        std::env::temp_dir().join(format!("vigil-realdata-urfall-fixture-{pid}"))
    }

    /// #267: two processes running at once have two pids, so the UR Fall test
    /// gives them two folders, and its own is named by its pid.
    #[test]
    fn the_urfall_set_folder_is_its_process_s_own() {
        assert_ne!(urfall_fixture_dir(1), urfall_fixture_dir(2));
        let mine = urfall_fixture_dir(std::process::id());
        assert_eq!(mine.parent(), Some(std::env::temp_dir().as_path()));
        assert_eq!(mine.file_name().and_then(|n| n.to_str()), Some(format!("vigil-realdata-urfall-fixture-{}", std::process::id()).as_str()));
    }

    /// A UR Fall set scores as it did before RV's arms: the same arms, steps
    /// and sequences, the configuration recorded beside. The set lies in the
    /// process's own folder (`urfall_fixture_dir`), removed at the end.
    #[test]
    fn the_urfall_path_scores_as_it_did() {
        let dir = urfall_fixture_dir(std::process::id());
        std::fs::create_dir_all(&dir).unwrap();
        let mut index = String::new();
        for k in 0..40 {
            let label = if k < 20 { -1 } else if k < 25 { 0 } else { 1 };
            index += &format!("{{\"sequence\": \"fall-01\", \"frame\": {k}, \"label\": {label}}}\n");
        }
        for k in 0..30 {
            index += &format!("{{\"sequence\": \"fall-02\", \"frame\": {k}, \"label\": -1}}\n");
        }
        std::fs::write(dir.join("index.jsonl"), index).unwrap();
        std::fs::write(dir.join("frames.u8"), vec![0u8; 70 * PX]).unwrap();
        // A rule arm's lines: one person, no keypoints, a wide box (on the floor) on fall-01's lying frames.
        let arm: String = (0..70)
            .map(|i| {
                let [w, h] = if (25..40).contains(&i) { [60, 20] } else { [20, 60] };
                format!("{{\"i\": {i}, \"ms\": 1.0, \"people\": [{{\"score\": 0.9, \"bbox\": [0, 0, {w}, {h}], \"keypoints\": null}}]}}\n")
            })
            .collect();
        std::fs::write(dir.join("arm.jsonl"), arm).unwrap();
        let model = s(&repo("perception/models/vigilnet_int8.onnx"));
        let arm = format!("p1=coco17:{}", s(&dir.join("arm.jsonl")));
        let argv = ["--set", &s(&dir), "--model", &model, "--model-f", &model, "--arm", &arm, "--out-json", &s(&dir.join("out.json")), "--out-md", &s(&dir.join("out.md"))].map(String::from);
        run_with(&argv).unwrap();
        let o = read_json(&dir.join("out.json"));
        let arms: Vec<&str> = o["arms"].as_array().unwrap().iter().map(|r| r["arm"].as_str().unwrap()).collect();
        assert_eq!(arms, ["V", "B0", "B1", "V-R", "F", "p1"]);
        assert_eq!(o["arms"][5]["counts"], json!({"tp": 15, "fp": 0, "fn": 0, "tn": 50}), "rule R on the boxes");
        let paired: Vec<(&str, &str)> = o["paired"].as_array().unwrap().iter().map(|p| (p["a"].as_str().unwrap(), p["b"].as_str().unwrap())).collect();
        assert_eq!(paired, [("F", "V"), ("p1", "V-R")]);
        assert_eq!((o["stepFrames"].as_u64(), o["fps"].as_f64(), o["sequences"].as_u64(), o["frames"].as_u64()), (Some(6), Some(30.0), Some(2), Some(70)));
        assert_eq!(o["arms"][1]["counts"], json!({"tp": 15, "fp": 50, "fn": 0, "tn": 0}), "B0 on the scored frames: 'falling' is not scored");
        let traces = o["productTraces"].as_array().unwrap();
        assert_eq!(traces.len(), 4, "V's and F's, per sequence");
        assert_eq!(traces[0]["trace"]["sequence"], "fall-01");
        assert!((traces[0]["trace"]["fallT"].as_f64().unwrap() - 25.0 / 30.0).abs() < 1e-6, "the first lying frame, t = frame / 30");
        assert_eq!(o["config"]["name"], configs::default_name().unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_attribution_is_rv_10_s_line() {
        let flat = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
        let doc = flat(&std::fs::read_to_string(repo("docs/results/perception_realvideo_preregistration.md")).unwrap());
        let line = flat(&attribution("pillarbox"));
        assert!(doc.contains(&format!("\"{line}\"")), "the pre-registration lacks {line}");
        assert!(attribution("centre-crop").contains("grey, centre-cropped and resized"));
    }
}
