//! Validate the robot's head radar over seeded scenes of a person lying on
//! the floor (vigil_vitals_lab::head: robot-like geometries, the World's
//! torso and breathing, the product's head-radar configuration and gate).
//!
//!   vigil_head_radar_validate [--scenes 96] [--variant product|jitter|fast80|before]
//!                             [--threads 4] [--out DIR]
//!                             [--determine-s S] [--settle-s S] [--window-s S]   (startup study)
//!   vigil_head_radar_validate --from DIR [--out DIR] [--compare label=DIR]... [--cost-file F] [--report F]
//!                             [--adopt-candidate RUN --fast-candidate F --fast-this F]
//!                             [--ceiling-base DIR --ceiling-patched DIR]
//!                             (re-score saved records; set other runs, the cost and the
//!                             adoption rule for candidate RUN against this run beside them)
//!   vigil_head_radar_validate --check                   (two scenes, no files)
//!   vigil_head_radar_validate --cost [--out DIR]        (the pipeline's CPU time per frame)
//!   vigil_head_radar_validate --fast-set --gate-from RUN [--variant V] [--out DIR]
//!                             (the fast-breather set, square on, with RUN's validation gate)
//!   vigil_head_radar_validate --standoff-sweep [--scenes 96] [--threads 4] [--out DIR]
//!                             [--sweep-from-m 0.85] [--sweep-to-m 1.50] [--sweep-step-m 0.05]
//!                             [--band LABEL=LO:HI]... [--source TEXT] [--repeat-of TEXT]
//!                             (the fall standoff's chest distance, validation scenes only:
//!                             each scene with the robot where the fall response may stop,
//!                             vigil_vitals_lab::head `HeadScene::at_standoff`, bin by bin,
//!                             with the gate the pipeline runs with; a band pools its bins.
//!                             Outputs: records_sweep.jsonl, scenes_sweep.json, sweep.json,
//!                             sweep.md. It chooses nothing. `--source` names the code the
//!                             binary was built from, for a build with no commit (an export);
//!                             `--repeat-of` names the run this one repeats. Both go into
//!                             the page's provenance line and sweep.json)
//!
//! Validation scenes use seeds 1000.., test scenes 9000.. (never mixed): each
//! draws its own resident, position, state, materials, room and robot pose
//! from its seed. The report gate is chosen on validation by the ceiling's
//! objective (vigil_vitals_lab::gate, amended for ledger N-36) with the head
//! radar's own limit as L (HEAD_VALIDATED_LOA_BPM; docs/results/
//! breathing_gate_preregistration.md section 3), and applied once to test,
//! beside the frozen head gate (vigil-radar HEAD_GATE_*). With no gate
//! chosen, the tables are at the frozen gate and say so. Outputs:
//! records_{val,test}.jsonl, scenes_{val,test}.json, summary.json, report.md.

use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use vigil_robot::mission::BREATHING_CHECK_TIMEOUT_S;
use vigil_vitals_lab::bland_altman::{agreement, Agreement};
use vigil_vitals_lab::gate::{choose, evaluate, score, Gate, GateScore, Objective, MAE_TARGET_BPM, PREREGISTRATION};
use vigil_radar::acceptance::OUTSIDE_LOA_SHARE;
use vigil_radar::breathing::{BreathingConfig, HEAD_VALIDATED_LOA_BPM};
use vigil_vitals_lab::head::{fast_breather_set, pipeline_cost, run_scene_with, HeadRecord, HeadScene, HeadSceneStats, Variant, RANGE_M, SHARE};
use vigil_vitals_lab::night::EstimateRecord;
use vigil_vitals_lab::provenance::Provenance;

struct Args {
    scenes: usize,
    variant: Variant,
    threads: usize,
    out: PathBuf,
    from: Option<PathBuf>,
    check: bool,
    cost: bool,
    /// Other runs' summaries to set beside this one (label, dir).
    compare: Vec<(String, PathBuf)>,
    /// A `--cost` run's cost.json.
    cost_file: Option<PathBuf>,
    /// The startup study: determination, settling and window, s (None: the variant's own).
    determine_s: Option<f64>,
    settle_s: Option<f64>,
    window_s: Option<f64>,
    /// Run the fast-breather set with the gate another run's validation chose.
    fast_set: bool,
    gate_from: Option<PathBuf>,
    /// Where report.md goes (default: the out dir).
    report: Option<PathBuf>,
    /// The adoption rule: the comparator run, and both configs' fast-set results.
    adopt_candidate: Option<PathBuf>,
    fast_candidate: Option<PathBuf>,
    fast_this: Option<PathBuf>,
    /// The ceiling's validation run by HEAD's lab and by this tree's (same nights).
    ceiling_base: Option<PathBuf>,
    ceiling_patched: Option<PathBuf>,
    /// The standoff sweep: its bins' first lower edge, last upper edge and width, m, and its bands.
    standoff_sweep: bool,
    sweep_from_m: f64,
    sweep_to_m: f64,
    sweep_step_m: f64,
    bands: Vec<(String, f64, f64)>,
    /// The sweep's provenance: the code it was built from, and the run it repeats.
    source: Option<String>,
    repeat_of: Option<String>,
}

fn args() -> Args {
    let mut a = Args { scenes: 96, variant: Variant::Product, threads: 4, out: PathBuf::from("target-vitalsd/out/head-validate"), from: None, check: false, cost: false, compare: Vec::new(), cost_file: None, determine_s: None, settle_s: None, window_s: None, fast_set: false, gate_from: None, report: None, adopt_candidate: None, fast_candidate: None, fast_this: None, ceiling_base: None, ceiling_patched: None, standoff_sweep: false, sweep_from_m: 0.85, sweep_to_m: 1.50, sweep_step_m: 0.05, bands: Vec::new(), source: None, repeat_of: None };
    let v: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < v.len() {
        let next = |i: usize| v.get(i + 1).cloned().expect("missing value");
        match v[i].as_str() {
            "--scenes" => {
                a.scenes = next(i).parse().expect("--scenes N");
                i += 1;
            }
            "--variant" => {
                a.variant = Variant::parse(&next(i)).expect("--variant product|jitter|fast80|before");
                i += 1;
            }
            "--threads" => {
                a.threads = next(i).parse().expect("--threads N");
                i += 1;
            }
            "--out" => {
                a.out = PathBuf::from(next(i));
                i += 1;
            }
            "--from" => {
                a.from = Some(PathBuf::from(next(i)));
                i += 1;
            }
            "--check" => a.check = true,
            "--cost" => a.cost = true,
            "--fast-set" => a.fast_set = true,
            "--standoff-sweep" => a.standoff_sweep = true,
            "--sweep-from-m" => {
                a.sweep_from_m = next(i).parse().expect("--sweep-from-m M");
                i += 1;
            }
            "--sweep-to-m" => {
                a.sweep_to_m = next(i).parse().expect("--sweep-to-m M");
                i += 1;
            }
            "--sweep-step-m" => {
                a.sweep_step_m = next(i).parse().expect("--sweep-step-m M");
                i += 1;
            }
            "--source" => {
                a.source = Some(next(i));
                i += 1;
            }
            "--repeat-of" => {
                a.repeat_of = Some(next(i));
                i += 1;
            }
            "--band" => {
                a.bands.push(parse_band(&next(i)).unwrap_or_else(|e| panic!("--band LABEL=LO:HI: {e}")));
                i += 1;
            }
            "--adopt-candidate" => {
                a.adopt_candidate = Some(PathBuf::from(next(i)));
                i += 1;
            }
            "--fast-this" => {
                a.fast_this = Some(PathBuf::from(next(i)));
                i += 1;
            }
            "--fast-candidate" => {
                a.fast_candidate = Some(PathBuf::from(next(i)));
                i += 1;
            }
            "--ceiling-base" => {
                a.ceiling_base = Some(PathBuf::from(next(i)));
                i += 1;
            }
            "--ceiling-patched" => {
                a.ceiling_patched = Some(PathBuf::from(next(i)));
                i += 1;
            }
            "--report" => {
                a.report = Some(PathBuf::from(next(i)));
                i += 1;
            }
            "--gate-from" => {
                a.gate_from = Some(PathBuf::from(next(i)));
                i += 1;
            }
            "--compare" => {
                let s = next(i);
                let (label, dir) = s.split_once('=').expect("--compare label=DIR");
                a.compare.push((label.to_string(), PathBuf::from(dir)));
                i += 1;
            }
            "--determine-s" => {
                a.determine_s = Some(next(i).parse().expect("--determine-s S"));
                i += 1;
            }
            "--settle-s" => {
                a.settle_s = Some(next(i).parse().expect("--settle-s S"));
                i += 1;
            }
            "--window-s" => {
                a.window_s = Some(next(i).parse().expect("--window-s S"));
                i += 1;
            }
            "--cost-file" => {
                a.cost_file = Some(PathBuf::from(next(i)));
                i += 1;
            }
            "-h" | "--help" => {
                println!("see the doc comment at the top of vigil_head_radar_validate.rs");
                std::process::exit(0);
            }
            other => panic!("unknown argument {other}"),
        }
        i += 1;
    }
    a
}

fn run_split(seeds: &[u64], variant: Variant, bcfg: &BreathingConfig, threads: usize) -> (Vec<HeadRecord>, Vec<HeadSceneStats>) {
    run_scenes(&seeds.iter().map(|&s| HeadScene::draw(s)).collect::<Vec<_>>(), variant, bcfg, threads)
}

/// The scenes on `threads` threads, in seed order.
fn run_scenes(scenes: &[HeadScene], variant: Variant, bcfg: &BreathingConfig, threads: usize) -> (Vec<HeadRecord>, Vec<HeadSceneStats>) {
    let n = threads.max(1);
    let mut results: Vec<(u64, Vec<HeadRecord>, HeadSceneStats)> = Vec::new();
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..n)
            .map(|k| {
                let chunk: Vec<&HeadScene> = scenes.iter().skip(k).step_by(n).collect();
                let bcfg = bcfg.clone();
                s.spawn(move || {
                    chunk
                        .into_iter()
                        .map(|scene| {
                            let (r, st) = run_scene_with(scene, variant, bcfg.clone());
                            (scene.seed, r, st)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for h in handles {
            results.extend(h.join().expect("scene thread"));
        }
    });
    results.sort_by_key(|r| r.0);
    let mut recs = Vec::new();
    let mut stats = Vec::new();
    for (_, r, s) in results {
        recs.extend(r);
        stats.push(s);
    }
    (recs, stats)
}

fn estimates(recs: &[HeadRecord]) -> Vec<EstimateRecord> {
    recs.iter().map(|r| r.estimate.clone()).collect()
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Breakdown {
    label: String,
    agreement: Agreement,
    produced: usize,
    reported: usize,
    /// Of the produced estimates, the share flagged motion by this gate's tolerance.
    motion_share: f64,
}

fn breakdown(recs: &[HeadRecord], gate: Gate, key: impl Fn(&HeadRecord) -> Vec<String>) -> Vec<Breakdown> {
    let mut groups: BTreeMap<String, Vec<EstimateRecord>> = BTreeMap::new();
    for r in recs {
        for k in key(r) {
            groups.entry(k).or_default().push(r.estimate.clone());
        }
    }
    groups
        .into_iter()
        .map(|(label, g)| {
            let s = score(&g, gate);
            let motion = g.iter().filter(|r| r.fast_share > gate.max_fast_share).count() as f64 / g.len().max(1) as f64;
            Breakdown { label, agreement: s.agreement, produced: s.produced, reported: s.reported, motion_share: motion }
        })
        .collect()
}

fn bin(x: f64, edges: &[f64]) -> String {
    for w in edges.windows(2) {
        if x >= w[0] && x < w[1] + 1e-12 {
            return format!("{:.2}–{:.2}", w[0], w[1]);
        }
    }
    format!("{x:.2}")
}

const RANGE_BINS: [f64; 6] = [0.3, 0.5, 0.75, 1.0, 1.5, 2.0];
const SHARE_BINS: [f64; 5] = [0.3, 0.5, 0.7, 0.85, 1.0];

/// The robot's check on each awake scene: its first estimate the gate passes,
/// within the mission's BREATHING_CHECK_TIMEOUT_S of the radar starting.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct FirstCheck {
    awake_scenes: usize,
    with_check: usize,
    share: f64,
    /// Agreement of those first estimates with truth.
    agreement: Agreement,
    /// Seconds from the radar's start to the first reported estimate, median.
    median_s: f64,
}

fn first_check(recs: &[HeadRecord], gate: Gate) -> FirstCheck {
    let mut by_scene: BTreeMap<u64, Option<&HeadRecord>> = BTreeMap::new();
    for r in recs.iter().filter(|r| !r.asleep) {
        let e = by_scene.entry(r.estimate.night_seed).or_insert(None);
        if e.is_none() && gate.passes(&r.estimate) && r.since_start_s <= BREATHING_CHECK_TIMEOUT_S as f64 {
            *e = Some(r);
        }
    }
    let firsts: Vec<&HeadRecord> = by_scene.values().filter_map(|r| *r).collect();
    let pairs: Vec<(f64, f64)> = firsts.iter().map(|r| (r.estimate.rate_bpm, r.estimate.truth_bpm)).collect();
    let mut s: Vec<f64> = firsts.iter().map(|r| r.since_start_s).collect();
    s.sort_by(|a, b| a.total_cmp(b));
    FirstCheck {
        awake_scenes: by_scene.len(),
        with_check: firsts.len(),
        share: firsts.len() as f64 / by_scene.len().max(1) as f64,
        agreement: agreement(&pairs),
        median_s: s.get(s.len() / 2).copied().unwrap_or(f64::NAN),
    }
}

/// Per-frame measures over scenes, by range bin.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct FrameRow {
    label: String,
    scenes: usize,
    stepped: u64,
    fast_share: f64,
    fast_not_motion_share: f64,
    median_step_error_rms_mm: f64,
    max_step_error_rms_mm: f64,
    max_measured_step_mm: f64,
    /// Phase slips or aliases per 1000 stepped frames.
    slips_per_1000: f64,
}

fn frame_rows(stats: &[HeadSceneStats]) -> Vec<FrameRow> {
    let mut groups: BTreeMap<String, Vec<&HeadSceneStats>> = BTreeMap::new();
    for s in stats {
        groups.entry(bin(s.range_m, &RANGE_BINS)).or_default().push(s);
        groups.entry("all".into()).or_default().push(s);
    }
    groups
        .into_iter()
        .map(|(label, g)| {
            let stepped: u64 = g.iter().map(|s| s.stepped).sum();
            let mut rms: Vec<f64> = g.iter().map(|s| s.step_error_rms_m).filter(|x| x.is_finite()).collect();
            rms.sort_by(|a, b| a.total_cmp(b));
            FrameRow {
                label,
                scenes: g.len(),
                stepped,
                fast_share: g.iter().map(|s| s.fast).sum::<u64>() as f64 / stepped.max(1) as f64,
                fast_not_motion_share: g.iter().map(|s| s.fast_not_motion).sum::<u64>() as f64 / stepped.max(1) as f64,
                median_step_error_rms_mm: rms.get(rms.len() / 2).copied().unwrap_or(f64::NAN) * 1e3,
                max_step_error_rms_mm: rms.last().copied().unwrap_or(f64::NAN) * 1e3,
                max_measured_step_mm: g.iter().map(|s| s.max_measured_step_m).fold(0.0, f64::max) * 1e3,
                slips_per_1000: 1e3 * g.iter().map(|s| s.slips).sum::<u64>() as f64 / stepped.max(1) as f64,
            }
        })
        .collect()
}

fn write_jsonl(p: &Path, recs: &[HeadRecord]) {
    let mut f = std::io::BufWriter::new(std::fs::File::create(p).expect("create jsonl"));
    for r in recs {
        serde_json::to_writer(&mut f, r).unwrap();
        f.write_all(b"\n").unwrap();
    }
}

fn read_jsonl(p: &Path) -> Vec<HeadRecord> {
    let f = std::io::BufReader::new(std::fs::File::open(p).unwrap_or_else(|e| panic!("{}: {e}", p.display())));
    f.lines().map(|l| serde_json::from_str(&l.unwrap()).expect("a head record")).collect()
}

fn fmt_gate(g: &Gate) -> String {
    let snr = if g.min_motion_snr_db.is_finite() { format!("{:.0} dB", g.min_motion_snr_db) } else { "off".into() };
    format!("modulation SNR ≥ {snr}, peak quality ≥ {:.0}, motion share ≤ {:.2}", g.min_quality, g.max_fast_share)
}

fn ba_row(label: &str, s: &GateScore) -> String {
    let a = &s.agreement;
    format!(
        "| {label} | {} of {} ({:.0} %) | {:+.2} | {:.2} | {:+.2} to {:+.2} (±{:.2}) | {:.2} | {:.2} |\n",
        s.reported,
        s.produced,
        100.0 * s.share_reported,
        a.bias,
        a.sd,
        a.loa_low,
        a.loa_high,
        a.loa_ci_half,
        a.mae,
        a.p95_abs
    )
}

fn table(title: &str, rows: &[Breakdown]) -> String {
    let mut s = format!("### {title}\n\n| group | reported of produced | motion | bias | LoA | MAE |\n|---|---|---|---|---|---|\n");
    for b in rows {
        s.push_str(&format!(
            "| {} | {} of {} | {:.0} % | {:+.2} | {:+.2} to {:+.2} | {:.2} |\n",
            b.label,
            b.reported,
            b.produced,
            100.0 * b.motion_share,
            b.agreement.bias,
            b.agreement.loa_low,
            b.agreement.loa_high,
            b.agreement.mae
        ));
    }
    s.push('\n');
    s
}

fn check() {
    // Two scenes, one per split, through the product: estimates within the
    // domain, finite, and the two splits' frames never the same scene.
    let (val, vs) = run_split(&[1000], Variant::Product, &Variant::Product.breathing(), 1);
    let (test, ts) = run_split(&[9000], Variant::Product, &Variant::Product.breathing(), 1);
    assert!(!val.is_empty() && !test.is_empty(), "no estimates: {} {}", val.len(), test.len());
    for r in val.iter().chain(&test) {
        assert!(r.estimate.rate_bpm.is_finite() && r.estimate.truth_bpm.is_finite(), "{r:?}");
        assert!((RANGE_M.0..=RANGE_M.1).contains(&r.range_m) && (SHARE.0..=SHARE.1).contains(&r.radial_share), "{r:?}");
    }
    assert!(vs[0].stepped > 0 && ts[0].stepped > 0);
    assert_ne!((vs[0].range_m, vs[0].radial_share), (ts[0].range_m, ts[0].radial_share));
    let open = score(&estimates(&val), Gate::OPEN);
    println!(
        "check: OK ({} + {} estimates; scene 1000 range {:.2} m share {:.2}, open-gate MAE {:.2} /min; step error rms {:.4} mm)",
        val.len(),
        test.len(),
        vs[0].range_m,
        vs[0].radial_share,
        open.agreement.mae,
        vs[0].step_error_rms_m * 1e3
    );
}

/// This run beside others (their summary.json, same seeds): each run's own
/// validation choice on test, the robot's check, and the motion flags (the
/// chosen tolerance) by radial share.
fn compare_section(this: &serde_json::Value, others: &[(String, PathBuf)]) -> String {
    let runs: Vec<(String, serde_json::Value)> = std::iter::once(("this run".to_string(), this.clone()))
        .chain(others.iter().map(|(l, d)| {
            let s = std::fs::read_to_string(d.join("summary.json")).unwrap_or_else(|e| panic!("{}: {e}", d.display()));
            (l.clone(), serde_json::from_str(&s).expect("summary.json"))
        }))
        .collect();
    let f = |v: &serde_json::Value, p: &str| v.pointer(p).and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
    let mut s = String::from(
        "## Beside other runs (the same scenes)\n\nOne row per run, test split. Startup is distance + settling + window, s. The first estimate is every awake scene's first, with no gate; the gate, reported share, MAE, LoA and robot check (an estimate the gate passes within the timeout, awake scenes) are each run's own validation choice, unless the row says frozen.\n\n| run | variant | frames | slips per 1000 frames | startup | first estimate: MAE, bias | gate | reported | MAE | LoA | robot check (its MAE) |\n|---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    let row = |label: &str, v: &serde_json::Value, gate: Gate, score: &str, check: &str| {
        format!(
            "| {label} | {} | {} Hz × {} | {:.2} | {}+{}+{} | {:.2}, {:+.2} | {} | {:.0} % | {:.2} | {:+.2} to {:+.2} | {:.0} % ({:.2}) |\n",
            v.pointer("/variant").and_then(|x| x.as_str()).unwrap_or("?"),
            f(v, "/radar/frameRateHz"),
            f(v, "/radar/sweepsPerFrame"),
            v.pointer("/test/frames").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|r| r["label"] == "all")).and_then(|r| r["slipsPer1000"].as_f64()).unwrap_or(f64::NAN),
            f(v, "/startup/determineS"),
            f(v, "/startup/settleS"),
            f(v, "/startup/windowS"),
            f(v, "/test/firstEstimateNoGate/agreement/mae"),
            f(v, "/test/firstEstimateNoGate/agreement/bias"),
            fmt_gate(&gate),
            100.0 * f(v, &format!("{score}/shareReported")),
            f(v, &format!("{score}/agreement/mae")),
            f(v, &format!("{score}/agreement/loaLow")),
            f(v, &format!("{score}/agreement/loaHigh")),
            100.0 * f(v, &format!("{check}/share")),
            f(v, &format!("{check}/agreement/mae"))
        )
    };
    for (label, v) in &runs {
        match chosen_gate(v) {
            Some(g) => s.push_str(&row(label, v, g, "/test/chosenGate", "/test/firstCheck")),
            // A run whose validation chose no gate: its frozen gate's figures, said so.
            None => {
                let frozen = Gate { min_motion_snr_db: f(v, "/frozenGate/minMotionSnrDb").max(f64::NEG_INFINITY), min_quality: f(v, "/frozenGate/minQuality"), max_fast_share: f(v, "/frozenGate/maxFastShare") };
                s.push_str(&row(&format!("{label} (chose no gate), frozen gate"), v, frozen, "/test/frozenGate", "/test/firstCheckFrozenGate"));
            }
        }
        // The comparison pipeline also with the gate it runs today (the ceiling's).
        if v.pointer("/variant").and_then(|x| x.as_str()) == Some("before") {
            let frozen = Gate { min_motion_snr_db: f(v, "/frozenGate/minMotionSnrDb").max(f64::NEG_INFINITY), min_quality: f(v, "/frozenGate/minQuality"), max_fast_share: f(v, "/frozenGate/maxFastShare") };
            s.push_str(&row(&format!("{label}, frozen gate"), v, frozen, "/test/frozenGate", "/test/firstCheckFrozenGate"));
        }
    }
    if let Some((_, v)) = runs.iter().find(|(_, v)| v.pointer("/variant").and_then(|x| x.as_str()) == Some("before")) {
        s.push_str(&format!(
            "\nUntil the head radar's own gate lands, the robot runs the ceiling's gate ({}). On this test split its first check is within the timeout in {:.0} % of awake scenes, with MAE {:.2} and bias {:+.2} /min; all its reported estimates have MAE {:.2}.\n",
            fmt_gate(&Gate { min_motion_snr_db: f(v, "/frozenGate/minMotionSnrDb").max(f64::NEG_INFINITY), min_quality: f(v, "/frozenGate/minQuality"), max_fast_share: f(v, "/frozenGate/maxFastShare") }),
            100.0 * f(v, "/test/firstCheckFrozenGate/share"),
            f(v, "/test/firstCheckFrozenGate/agreement/mae"),
            f(v, "/test/firstCheckFrozenGate/agreement/bias"),
            f(v, "/test/frozenGate/agreement/mae")
        ));
    }
    s.push_str("\nMotion flags (test) by radial share, each run's own large-motion speed and its validation-chosen fast-frame tolerance:\n\n| radial share |");
    for (label, _) in &runs {
        s.push_str(&format!(" {label} |"));
    }
    s.push_str("\n|---|");
    s.push_str(&"---|".repeat(runs.len()));
    s.push('\n');
    let bins: Vec<String> = runs[0].1.pointer("/test/byRadialShare").and_then(|x| x.as_array()).map(|a| a.iter().filter_map(|b| b["label"].as_str().map(String::from)).collect()).unwrap_or_default();
    for b in &bins {
        s.push_str(&format!("| {b} |"));
        for (_, v) in &runs {
            let row = v.pointer("/test/byRadialShare").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|r| r["label"].as_str() == Some(b)));
            match row {
                Some(r) => s.push_str(&format!(" {:.0} % of {} |", 100.0 * r["motionShare"].as_f64().unwrap_or(f64::NAN), r["produced"])),
                None => s.push_str(" – |"),
            }
        }
        s.push('\n');
    }
    s.push('\n');
    s
}

/// The adoption rule (engineering review, 2026-11-13, margins fixed before the
/// re-run): a candidate configuration replaces this run's only if, on the
/// test split with each one's validation-chosen gate, it is non-inferior on
/// every row and better for the fastest breathers at full projection.
pub const ADOPT_CHECK_PP: f64 = 0.02;
pub const ADOPT_MAE_BPM: f64 = 0.10;
pub const ADOPT_LOA_BPM: f64 = 0.20;
pub const ADOPT_COVERAGE_PP: f64 = 0.02;

fn adoption_section(candidate_dir: &Path, this_run: &serde_json::Value, fast_candidate: &Path, fast_this: &Path) -> String {
    let read = |p: &Path| -> serde_json::Value { serde_json::from_str(&std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).expect("json") };
    // Below, `this` is the candidate and `vs` the comparator (this run).
    let candidate = read(&candidate_dir.join("summary.json"));
    let (this, vs) = (&candidate, this_run);
    let (ft, fv) = (read(fast_candidate), read(fast_this));
    let f = |v: &serde_json::Value, p: &str| v.pointer(p).and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
    let band = |v: &serde_json::Value, label: &str, field: &str| {
        v.pointer("/test/byBand").and_then(|x| x.as_array()).and_then(|a| a.iter().find(|r| r["label"].as_str() == Some(label))).and_then(|r| r.pointer(field)).and_then(|x| x.as_f64()).unwrap_or(f64::NAN)
    };
    let loa = |low: f64, high: f64| low.abs().max(high.abs());
    // (measure, this, comparator, rule, passes)
    let mut rows: Vec<(String, f64, f64, String, bool)> = Vec::new();
    let (c1, c0) = (f(this, "/test/firstCheck/share"), f(vs, "/test/firstCheck/share"));
    rows.push(("robot check within 60 s, awake".into(), 100.0 * c1, 100.0 * c0, format!("≥ comparator − {:.0} pp", 100.0 * ADOPT_CHECK_PP), c1 >= c0 - ADOPT_CHECK_PP));
    let (m1, m0) = (f(this, "/test/chosenGate/agreement/mae"), f(vs, "/test/chosenGate/agreement/mae"));
    rows.push(("MAE overall (/min)".into(), m1, m0, format!("≤ comparator + {ADOPT_MAE_BPM:.2}"), m1 <= m0 + ADOPT_MAE_BPM));
    let (b1, b0) = (band(this, "1–2 m", "/agreement/mae"), band(vs, "1–2 m", "/agreement/mae"));
    rows.push(("MAE 1–2 m (/min)".into(), b1, b0, format!("≤ comparator + {ADOPT_MAE_BPM:.2}"), b1 <= b0 + ADOPT_MAE_BPM));
    let (l1, l0) = (loa(f(this, "/test/chosenGate/agreement/loaLow"), f(this, "/test/chosenGate/agreement/loaHigh")), loa(f(vs, "/test/chosenGate/agreement/loaLow"), f(vs, "/test/chosenGate/agreement/loaHigh")));
    rows.push(("LoA overall, larger limit (/min)".into(), l1, l0, format!("≤ comparator + {ADOPT_LOA_BPM:.2}"), l1 <= l0 + ADOPT_LOA_BPM));
    let (lb1, lb0) = (loa(band(this, "1–2 m", "/agreement/loaLow"), band(this, "1–2 m", "/agreement/loaHigh")), loa(band(vs, "1–2 m", "/agreement/loaLow"), band(vs, "1–2 m", "/agreement/loaHigh")));
    rows.push(("LoA 1–2 m, larger limit (/min)".into(), lb1, lb0, format!("≤ comparator + {ADOPT_LOA_BPM:.2}"), lb1 <= lb0 + ADOPT_LOA_BPM));
    let (v1, v0) = (f(this, "/test/chosenGate/shareReported"), f(vs, "/test/chosenGate/shareReported"));
    rows.push(("coverage, share reported".into(), 100.0 * v1, 100.0 * v0, format!("≥ comparator − {:.0} pp", 100.0 * ADOPT_COVERAGE_PP), v1 >= v0 - ADOPT_COVERAGE_PP));
    let (s1, s0) = (f(&ft, "/firstCheck/share"), f(&fv, "/firstCheck/share"));
    rows.push(("fast set: robot check within 60 s".into(), 100.0 * s1, 100.0 * s0, "> comparator".into(), s1 > s0));
    let (fm1, fm0) = (f(&ft, "/firstCheck/agreement/mae"), f(&fv, "/firstCheck/agreement/mae"));
    rows.push(("fast set: first-check MAE (/min)".into(), fm1, fm0, format!("≤ comparator + {ADOPT_MAE_BPM:.2}"), fm1 <= fm0 + ADOPT_MAE_BPM));
    let adopt = rows.iter().all(|r| r.4);
    let mut s = format!(
        "## Adoption rule: {} Hz in place of {} Hz\n\nThe candidate run {} against this run (the test split, each with its own validation-chosen gate) and the fast-breather set (seeds {}, square on at {} m; it chooses nothing). Margins fixed before the candidate's run.\n\n| measure | candidate | this run | rule for the candidate | met |\n|---|---|---|---|---|\n",
        f(this, "/radar/frameRateHz"),
        f(vs, "/radar/frameRateHz"),
        candidate_dir.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()),
        ft["seeds"],
        ft["rangeM"]
    );
    for (m, a, b, rule, ok) in &rows {
        s.push_str(&format!("| {m} | {a:.2} | {b:.2} | {rule} | {} |\n", if *ok { "yes" } else { "no" }));
    }
    s.push_str(&format!("\nAdopt the candidate: {}.\n\n", if adopt { "yes" } else { "no" }));
    s
}

/// The gate a run's validation chose (its summary.json); None when it chose
/// none (validation.chosen is null, the amended objective's outcome).
fn chosen_gate(v: &serde_json::Value) -> Option<Gate> {
    if v.pointer("/validation/chosen").is_none_or(|c| c.is_null()) {
        return None;
    }
    let f = |p: &str| v.pointer(p).and_then(|x| x.as_f64()).unwrap_or(f64::NAN);
    // A gate's "off" SNR (−∞) is null in JSON, read as NaN: max() makes it −∞.
    Some(Gate {
        min_motion_snr_db: f("/validation/chosen/gate/minMotionSnrDb").max(f64::NEG_INFINITY),
        min_quality: f("/validation/chosen/gate/minQuality"),
        max_fast_share: f("/validation/chosen/gate/maxFastShare"),
    })
}

/// The fast-breather set (vigil_vitals_lab::head::fast_breather_set) through
/// `variant` with the gate `run`'s validation chose: the robot's check within
/// its timeout and the first checks' agreement. Chooses nothing.
fn fast_set(a: &Args, bcfg: &BreathingConfig) {
    let run = a.gate_from.as_ref().expect("--fast-set needs --gate-from RUN");
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(run.join("summary.json")).expect("RUN/summary.json")).expect("summary.json");
    let gate = chosen_gate(&v).unwrap_or_else(|| panic!("{}: its validation chose no gate (validation.chosen is null); the fast set takes a chosen one", run.display()));
    let scenes = fast_breather_set();
    let (recs, stats) = run_scenes(&scenes, a.variant, bcfg, a.threads);
    let first = first_check(&recs, gate);
    let all = score(&estimates(&recs), gate);
    let motion = recs.iter().filter(|r| r.estimate.fast_share > gate.max_fast_share).count() as f64 / recs.len().max(1) as f64;
    let max_true_speed = stats.iter().map(|s| s.max_true_step_m).fold(0.0, f64::max) * a.variant.radar().frame_rate_hz;
    println!(
        "fast set ({:?}, gate {}): robot check {} of {} ({:.1} %), median {:.0} s, first-check MAE {:.2} bias {:+.2} /min; all estimates {} of {} reported, MAE {:.2}; motion {:.1} %; fastest true radial speed {:.1} mm/s",
        a.variant,
        fmt_gate(&gate),
        first.with_check,
        first.awake_scenes,
        100.0 * first.share,
        first.median_s,
        first.agreement.mae,
        first.agreement.bias,
        all.reported,
        all.produced,
        all.agreement.mae,
        100.0 * motion,
        1e3 * max_true_speed
    );
    std::fs::create_dir_all(&a.out).expect("out dir");
    let doc = serde_json::json!({
        "provenance": Provenance::here("vigil-vitals-lab vigil_head_radar_validate --fast-set", vec![]),
        "variant": a.variant,
        "gateFrom": run.display().to_string(),
        "gate": gate,
        "seeds": [vigil_vitals_lab::head::FAST_SET_SEEDS, vigil_vitals_lab::head::FAST_SET_SEEDS + scenes.len() as u64 - 1],
        "rangeM": vigil_vitals_lab::head::FAST_SET_RANGE_M,
        "firstCheck": first,
        "all": all,
        "motionShare": motion,
        "maxTrueRadialSpeedMS": max_true_speed,
    });
    std::fs::write(a.out.join("fast_set.json"), serde_json::to_string_pretty(&doc).unwrap()).unwrap();
}

/// The ceiling radar's validation by HEAD's lab and by this tree's, on the
/// same nights (vigil_breathing_validate): records byte for byte, summaries
/// but for their provenance.
fn ceiling_section(base: &Path, patched: &Path) -> String {
    let sha = |d: &Path, n: &str| vigil_vitals_lab::provenance::sha256_file(&d.join(n)).unwrap_or_else(|e| panic!("{}: {e}", d.join(n).display()));
    let summary = |d: &Path| {
        let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(d.join("summary.json")).expect("summary.json")).expect("json");
        let prov = v.as_object_mut().and_then(|o| o.remove("provenance")).unwrap_or_default();
        (v, prov)
    };
    let ((sb, pb), (sp, pp)) = (summary(base), summary(patched));
    let mut s = String::from("## The ceiling radar, unchanged\n\nThe ceiling's 16 + 16-night validation (vigil_breathing_validate, seeds 1000–1015 and 9000–9015, 1.5 h asleep, 20 mm lens), run by HEAD's lab and by this tree's:\n\n| file | HEAD | this tree | identical |\n|---|---|---|---|\n");
    for n in ["records_val.jsonl", "records_test.jsonl"] {
        let (a, b) = (sha(base, n), sha(patched, n));
        s.push_str(&format!("| {n} | {}… | {}… | {} |\n", &a[..16], &b[..16], if a == b { "yes" } else { "no" }));
    }
    s.push_str(&format!(
        "| summary.json but provenance (test MAE) | {} | {} | {} |\n\nHEAD's commit {} (dirty {}); this tree's {} (dirty {}).\n\n",
        sb["test"]["frozenGate"]["agreement"]["mae"],
        sp["test"]["frozenGate"]["agreement"]["mae"],
        if sb == sp { "yes" } else { "no" },
        pb["commit"],
        pb["dirty"],
        pp["commit"],
        pp["dirty"]
    ));
    s
}

/// The pipeline's CPU time (a `--cost` run's cost.json).
fn cost_section(file: &Path) -> String {
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))).expect("cost.json");
    let mut s = format!(
        "## Compute\n\nThe product's pipeline alone on scene {}'s frames, fastest of 7 passes (a loaded machine only slows a pass), on {}:\n\n| configuration | frame rate | per frame | share of one core |\n|---|---|---|---|\n",
        v["scene"],
        v["cpu"].as_str().unwrap_or("this machine")
    );
    for r in v["rows"].as_array().into_iter().flatten() {
        s.push_str(&format!(
            "| {} | {} Hz | {:.1} µs | {:.3} % |\n",
            r["variant"].as_str().unwrap_or("?"),
            r["frameRateHz"],
            r["nsPerFrame"].as_f64().unwrap_or(f64::NAN) * 1e-3,
            100.0 * r["coreShare"].as_f64().unwrap_or(f64::NAN)
        ));
    }
    s.push('\n');
    s
}

/// The pipeline's CPU time on this machine, the head radar against the
/// configuration before it, on the same scene (vigil_vitals_lab::head::pipeline_cost).
fn cost(out: &Path) {
    let scene = HeadScene::draw(1000);
    let rows: Vec<_> = [Variant::Product, Variant::Fast80].into_iter().map(|v| pipeline_cost(&scene, v, 300.0, 7)).collect();
    for r in &rows {
        println!(
            "cost: {:?} at {} Hz: {:.1} µs per frame, {:.3} % of one core ({} frames, {} estimates; fastest of 7 passes)",
            r.variant,
            r.frame_rate_hz,
            r.ns_per_frame * 1e-3,
            100.0 * r.core_share,
            r.frames,
            r.estimates
        );
    }
    let cpu = std::fs::read_to_string("/proc/cpuinfo").ok().and_then(|s| s.lines().find(|l| l.starts_with("model name")).map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string()));
    std::fs::create_dir_all(out).expect("out dir");
    let doc = serde_json::json!({ "provenance": Provenance::here("vigil-vitals-lab vigil_head_radar_validate --cost", vec![]), "cpu": cpu, "scene": 1000, "rows": rows });
    std::fs::write(out.join("cost.json"), serde_json::to_string_pretty(&doc).unwrap()).unwrap();
}

/// `--band LABEL=LO:HI`, m.
fn parse_band(s: &str) -> Result<(String, f64, f64), String> {
    let (label, range) = s.split_once('=').ok_or("no '='")?;
    let (lo, hi) = range.split_once(':').ok_or("no ':'")?;
    let lo: f64 = lo.parse().map_err(|e| format!("{lo}: {e}"))?;
    let hi: f64 = hi.parse().map_err(|e| format!("{hi}: {e}"))?;
    if label.is_empty() || lo >= hi {
        return Err(format!("{s}: a label, and LO under HI"));
    }
    Ok((label.to_string(), lo, hi))
}

/// The standoff sweep's bins' lower edges, m: `from`, `from + step`, … to `to`.
fn sweep_bins(from: f64, to: f64, step: f64) -> Vec<f64> {
    assert!(step > 0.0 && to > from, "the standoff sweep needs FROM under TO and a positive step");
    let n = ((to - from) / step).round() as usize;
    (0..n).map(|k| from + k as f64 * step).collect()
}

/// The sweep's bins (lower edges `bins`, width `step`) a band from `lo` to `hi` pools: those within it.
fn band_bins(bins: &[f64], step: f64, lo: f64, hi: f64) -> Vec<usize> {
    (0..bins.len()).filter(|&k| bins[k] >= lo - 1e-6 && bins[k] + step <= hi + 1e-6).collect()
}

/// The validation seeds the sweep may use: from 1000, under the fast-breather
/// set's first (5000), so never a test scene (9000..) nor a fast-set one.
fn sweep_seeds(scenes: usize) -> Vec<u64> {
    let seeds: Vec<u64> = (0..scenes as u64).map(|k| 1000 + k).collect();
    assert!(seeds.iter().all(|&s| s < vigil_vitals_lab::head::FAST_SET_SEEDS), "the standoff sweep runs validation scenes only (seeds 1000..5000)");
    seeds
}

/// One bin of the standoff sweep.
struct SweepBin {
    lo: f64,
    /// Each scene's seed and the robot centre's distance from the chest, m.
    chest_m: Vec<(u64, f64)>,
    /// Seeds with no standoff that fits (`HeadScene::at_standoff`).
    no_fit: Vec<u64>,
    recs: Vec<HeadRecord>,
    stats: Vec<HeadSceneStats>,
}

/// A bin's, or a band's, measures, with the gate the pipeline runs with.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SweepRow {
    label: String,
    scenes: usize,
    no_fit: usize,
    /// Least and most: the robot centre's distance from the chest, the head radar's range to it, the radial share.
    chest_m: [f64; 2],
    range_m: [f64; 2],
    radial_share: [f64; 2],
    score: GateScore,
    /// The robot's check (awake scenes), each scene of each bin a scene of its own.
    first_check: FirstCheck,
    /// Of the produced estimates, the share flagged motion by the gate's tolerance.
    motion_share: f64,
    /// Per frame: the share over the large-motion speed, and phase slips per 1000.
    fast_frame_share: f64,
    slips_per_1000: f64,
}

fn span(xs: impl Iterator<Item = f64>) -> [f64; 2] {
    xs.fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], x| [lo.min(x), hi.max(x)])
}

/// The row of bins `ks` pooled. A scene's records are told apart by bin as
/// well as seed (the same seed is in every bin), so the robot's check counts
/// each scene of each bin.
fn sweep_row(label: &str, bins: &[SweepBin], ks: &[usize], gate: Gate) -> SweepRow {
    let recs: Vec<HeadRecord> = ks
        .iter()
        .flat_map(|&k| {
            bins[k].recs.iter().cloned().map(move |mut r| {
                r.estimate.night_seed += (k as u64 + 1) << 32;
                r
            })
        })
        .collect();
    let stats: Vec<&HeadSceneStats> = ks.iter().flat_map(|&k| &bins[k].stats).collect();
    let stepped: u64 = stats.iter().map(|s| s.stepped).sum();
    SweepRow {
        label: label.to_string(),
        scenes: stats.len(),
        no_fit: ks.iter().map(|&k| bins[k].no_fit.len()).sum(),
        chest_m: span(ks.iter().flat_map(|&k| bins[k].chest_m.iter().map(|c| c.1))),
        range_m: span(stats.iter().map(|s| s.range_m)),
        radial_share: span(stats.iter().map(|s| s.radial_share)),
        score: score(&estimates(&recs), gate),
        first_check: first_check(&recs, gate),
        motion_share: recs.iter().filter(|r| r.estimate.fast_share > gate.max_fast_share).count() as f64 / recs.len().max(1) as f64,
        fast_frame_share: stats.iter().map(|s| s.fast).sum::<u64>() as f64 / stepped.max(1) as f64,
        slips_per_1000: 1e3 * stats.iter().map(|s| s.slips).sum::<u64>() as f64 / stepped.max(1) as f64,
    }
}

fn sweep_table_row(r: &SweepRow) -> String {
    let a = &r.score.agreement;
    let fc = &r.first_check;
    format!(
        "| {} | {}{} | {:.2}–{:.2} | {:.2}–{:.2} | {:.2}–{:.2} | {} of {} ({:.1} %) | {:.2} | {:+.2} | {:+.2} to {:+.2} | {} of {} ({:.1} %, MAE {:.2}) | {:.1} % | {:.3} % | {:.2} |\n",
        r.label,
        r.scenes,
        if r.no_fit > 0 { format!(" ({} no fit)", r.no_fit) } else { String::new() },
        r.chest_m[0],
        r.chest_m[1],
        r.range_m[0],
        r.range_m[1],
        r.radial_share[0],
        r.radial_share[1],
        r.score.reported,
        r.score.produced,
        100.0 * r.score.share_reported,
        a.mae,
        a.bias,
        a.loa_low,
        a.loa_high,
        fc.with_check,
        fc.awake_scenes,
        100.0 * fc.share,
        fc.agreement.mae,
        100.0 * r.motion_share,
        100.0 * r.fast_frame_share,
        r.slips_per_1000
    )
}

/// The standoff sweep page's provenance line: the command, and the code it
/// was built from (`source` when given, for a build with no commit; else the
/// build's commit), and with `repeat_of` the run it repeats, which is the
/// same frozen procedure run again, not a second look for choosing.
fn sweep_provenance_line(command: &str, commit: Option<&str>, dirty: Option<bool>, source: Option<&str>, repeat_of: Option<&str>) -> String {
    let built = match source {
        Some(s) => format!("from {s}"),
        None => format!("at commit {} (dirty: {})", commit.unwrap_or("unknown"), dirty.map_or("unknown".into(), |d| d.to_string())),
    };
    let mut line = format!("Generated by `{command}` {built}.");
    if let Some(r) = repeat_of {
        line += &format!(" It repeats {r}: the same frozen procedure (seeds, bins, gate and rule) run again, not a second look for choosing.");
    }
    line
}

/// The standoff sweep (`--standoff-sweep`): validation scenes only, each bin
/// of chest distance with every seed's scene moved there
/// (`HeadScene::at_standoff`), through `a.variant` with the gate its pipeline
/// runs with (`bcfg`'s). Chooses nothing.
fn standoff_sweep(a: &Args, bcfg: &BreathingConfig) {
    let seeds = sweep_seeds(a.scenes);
    let step = a.sweep_step_m;
    let edges = sweep_bins(a.sweep_from_m, a.sweep_to_m, step);
    let gate = Gate { min_motion_snr_db: bcfg.min_motion_snr_db, min_quality: bcfg.min_quality, max_fast_share: bcfg.max_fast_share };
    let mut bins = Vec::new();
    for &lo in &edges {
        let mut scenes = Vec::new();
        let mut no_fit = Vec::new();
        for &s in &seeds {
            match HeadScene::at_standoff(s, lo, step) {
                Some(scene) => scenes.push(scene),
                None => no_fit.push(s),
            }
        }
        eprintln!("standoff sweep: chest {lo:.2}–{:.2} m, {} scenes ({} no fit)", lo + step, scenes.len(), no_fit.len());
        let chest_m = scenes.iter().map(|s| (s.seed, s.chest_distance_m())).collect();
        let (recs, stats) = run_scenes(&scenes, a.variant, bcfg, a.threads);
        bins.push(SweepBin { lo, chest_m, no_fit, recs, stats });
    }
    let label = |lo: f64| format!("{lo:.2}–{:.2}", lo + step);
    let rows: Vec<SweepRow> = (0..bins.len()).map(|k| sweep_row(&label(bins[k].lo), &bins, &[k], gate)).collect();
    let bands: Vec<SweepRow> = a
        .bands
        .iter()
        .map(|(name, lo, hi)| {
            let ks = band_bins(&edges, step, *lo, *hi);
            assert!(!ks.is_empty(), "--band {name}={lo}:{hi}: no bin of the sweep lies within it");
            sweep_row(&format!("{name} ({lo:.2}–{hi:.2})"), &bins, &ks, gate)
        })
        .collect();
    std::fs::create_dir_all(&a.out).expect("out dir");
    let mut f = std::io::BufWriter::new(std::fs::File::create(a.out.join("records_sweep.jsonl")).expect("records_sweep.jsonl"));
    for b in &bins {
        for r in &b.recs {
            let chest = b.chest_m.iter().find(|c| c.0 == r.estimate.night_seed).map(|c| c.1);
            let mut v = serde_json::to_value(r).unwrap();
            v["chestBinM"] = serde_json::json!(b.lo);
            v["chestM"] = serde_json::json!(chest);
            serde_json::to_writer(&mut f, &v).unwrap();
            f.write_all(b"\n").unwrap();
        }
    }
    f.flush().unwrap();
    let scenes: Vec<serde_json::Value> = bins.iter().map(|b| serde_json::json!({ "chestBinM": b.lo, "chestM": b.chest_m, "noFit": b.no_fit, "scenes": b.stats })).collect();
    std::fs::write(a.out.join("scenes_sweep.json"), serde_json::to_string_pretty(&scenes).unwrap()).unwrap();
    let prov = Provenance::here("vigil-vitals-lab vigil_head_radar_validate --standoff-sweep", vec![]);
    let doc = serde_json::json!({
        "provenance": prov,
        "source": a.source,
        "repeatOf": a.repeat_of,
        "variant": a.variant,
        "split": "validation",
        "seeds": [seeds[0], seeds[seeds.len() - 1]],
        "gate": gate,
        "binWidthM": step,
        "neckM": vigil_robot::BodyTargets::responding().neck_m,
        "bins": rows,
        "bands": bands,
    });
    std::fs::write(a.out.join("sweep.json"), serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    let mut md = format!(
        "# Head radar: the fall standoff's distance to the chest\n\n{} Validation scenes only (seeds {}–{}), each with the robot moved to where the fall response may stop (vigil_vitals_lab::head `HeadScene::at_standoff`: its centre the bin's distance from the chest, at least {} m from the reported position, its shell off the body's line, the neck at {} m, facing the reported position). {:?} pipeline, the gate it runs with: {}. The robot's check: a reported estimate within {} s of the radar starting, awake scenes.\n\n",
        sweep_provenance_line(&prov.command, prov.commit.as_deref(), prov.dirty, a.source.as_deref(), a.repeat_of.as_deref()),
        seeds[0],
        seeds[seeds.len() - 1],
        vigil_world::world::ROBOT_STANDOFF_M,
        vigil_robot::BodyTargets::responding().neck_m,
        a.variant,
        fmt_gate(&gate),
        BREATHING_CHECK_TIMEOUT_S
    );
    let head = "| chest from the robot's centre (m) | scenes | chest (m) | range to the chest (m) | radial share | reported of produced | MAE | bias | LoA | robot check | motion | fast frames | slips per 1000 frames |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|\n";
    md.push_str("## By bin\n\n");
    md.push_str(head);
    for r in &rows {
        md.push_str(&sweep_table_row(r));
    }
    if !bands.is_empty() {
        md.push_str("\n## Bands (their bins pooled)\n\n");
        md.push_str(head);
        for r in &bands {
            md.push_str(&sweep_table_row(r));
        }
    }
    std::fs::write(a.out.join("sweep.md"), &md).unwrap();
    print!("{md}");
}

fn main() {
    let a = args();
    if a.check {
        check();
        return;
    }
    if a.cost {
        cost(&a.out);
        return;
    }
    // The variant's pipeline with the startup study's overrides (the same ones again with --from).
    let startup = |v: Variant| {
        let mut c = v.breathing();
        if let Some(s) = a.determine_s {
            c.distance_determination_duration_s = s;
        }
        if let Some(s) = a.settle_s {
            c.filter_settle_s = s;
        }
        if let Some(s) = a.window_s {
            c.time_series_length_s = s;
        }
        c
    };
    if a.fast_set {
        fast_set(&a, &startup(a.variant));
        return;
    }
    if a.standoff_sweep {
        standoff_sweep(&a, &startup(a.variant));
        return;
    }
    let (val, val_stats, test, test_stats, variant, scenes) = if let Some(dir) = &a.from {
        let val = read_jsonl(&dir.join("records_val.jsonl"));
        let test = read_jsonl(&dir.join("records_test.jsonl"));
        let rd = |n: &str| -> Vec<HeadSceneStats> { serde_json::from_str(&std::fs::read_to_string(dir.join(n)).expect("scenes file")).expect("scenes json") };
        let (vs, ts) = (rd("scenes_val.json"), rd("scenes_test.json"));
        let variant = vs.first().and_then(|s| s.variant).unwrap_or(Variant::Product);
        let n = vs.len();
        (val, vs, test, ts, variant, n)
    } else {
        let val_seeds: Vec<u64> = (0..a.scenes as u64).map(|k| 1000 + k).collect();
        let test_seeds: Vec<u64> = (0..a.scenes as u64).map(|k| 9000 + k).collect();
        eprintln!("validation: {} scenes ({:?})", val_seeds.len(), a.variant);
        let (val, vs) = run_split(&val_seeds, a.variant, &startup(a.variant), a.threads);
        eprintln!("test: {} scenes", test_seeds.len());
        let (test, ts) = run_split(&test_seeds, a.variant, &startup(a.variant), a.threads);
        (val, vs, test, ts, a.variant, a.scenes)
    };
    // The ceiling's objective with the head radar's own limit as L (the pre-registration's section 3).
    let obj = Objective::with_limit(HEAD_VALIDATED_LOA_BPM);
    let choice = choose(&estimates(&val), &obj);
    // The gate the variant's pipeline runs with (the head radar's HEAD_GATE_*, or the ceiling's for `before`).
    let run_cfg = startup(variant);
    let frozen = Gate { min_motion_snr_db: run_cfg.min_motion_snr_db, min_quality: run_cfg.min_quality, max_fast_share: run_cfg.max_fast_share };
    let choice_gate = choice.chosen.as_ref().map(|c| c.score.gate);
    let frozen_matches = choice_gate == Some(frozen);
    let test_est = estimates(&test);
    let test_open = score(&test_est, Gate::OPEN);
    let test_chosen = choice_gate.map(|g| evaluate(&test_est, g, &obj));
    let test_frozen = score(&test_est, frozen);
    // The tables' gate: the chosen one, or with none chosen the frozen one, which stays.
    let g = choice_gate.unwrap_or(frozen);
    let gate_label = if choice_gate.is_some() { "chosen gate" } else { "frozen gate (none chosen)" };
    let test_at_g = test_chosen.as_ref().map_or_else(|| test_frozen.clone(), |c| c.score.clone());
    let seconds: f64 = test_stats.iter().map(|s| s.frames as f64).sum::<f64>() / variant.radar().frame_rate_hz;
    let time_coverage = test_at_g.reported as f64 * (startup(variant).time_series_length_s / 2.0) / seconds.max(1.0);
    let by_position = breakdown(&test, g, |r| vec![r.estimate.position.clone()]);
    let by_state = breakdown(&test, g, |r| vec![if r.asleep { r.estimate.stage.clone().unwrap_or_else(|| "asleep".into()) } else { "awake".into() }, if r.asleep { "asleep (all)".into() } else { "awake (all)".into() }]);
    let by_range = breakdown(&test, g, |r| vec![bin(r.range_m, &RANGE_BINS)]);
    let by_band = breakdown(&test, g, |r| vec![if r.range_m <= 1.0 { "0.3–1 m".to_string() } else { "1–2 m".to_string() }]);
    let by_share = breakdown(&test, g, |r| vec![bin(r.radial_share, &SHARE_BINS)]);
    let by_event = breakdown(&test, g, |r| if r.estimate.events.is_empty() { vec!["none".into()] } else { r.estimate.events.clone() });
    let by_rate = breakdown(&test, g, |r| vec![format!("{} /min, {}", r.target_rate_bpm, if r.wing_excursion { "wing excursion" } else { "own excursion" })]);
    let first_test = first_check(&test, g);
    let first_test_frozen = first_check(&test, frozen);
    // The accuracy of the very first estimate, whatever any gate says (the startup study).
    let first_test_open = first_check(&test, Gate::OPEN);
    let first_val = first_check(&val, g);
    let frames_val = frame_rows(&val_stats);
    let frames_test = frame_rows(&test_stats);
    let product_flags = |recs: &[HeadRecord]| recs.iter().filter(|r| r.estimate.flag == "motion").count() as f64 / recs.len().max(1) as f64;
    std::fs::create_dir_all(&a.out).expect("out dir");
    if a.from.is_none() {
        write_jsonl(&a.out.join("records_val.jsonl"), &val);
        write_jsonl(&a.out.join("records_test.jsonl"), &test);
        std::fs::write(a.out.join("scenes_val.json"), serde_json::to_string_pretty(&val_stats).unwrap()).unwrap();
        std::fs::write(a.out.join("scenes_test.json"), serde_json::to_string_pretty(&test_stats).unwrap()).unwrap();
    }
    let prov = Provenance::here("vigil-vitals-lab vigil_head_radar_validate", vec![]);
    let radar = variant.radar();
    let bcfg = startup(variant);
    let summary = serde_json::json!({
        "provenance": prov,
        "variant": variant,
        "radar": { "frameRateHz": radar.frame_rate_hz, "sweepsPerFrame": radar.sweeps_per_frame, "sweepRateHz": radar.sweep_rate_hz, "hwaas": radar.hwaas, "numPoints": radar.num_points },
        "largeMotionSpeedMS": bcfg.max_speed_m_s,
        "startup": { "determineS": bcfg.distance_determination_duration_s, "settleS": bcfg.filter_settle_s, "windowS": bcfg.time_series_length_s },
        "scenesPerSplit": scenes,
        "domain": { "rangeM": RANGE_M, "radialShare": SHARE },
        "objective": obj.text(),
        "maeTargetBpm": obj.mae_target_bpm,
        "selection": { "preregistration": PREREGISTRATION, "objective": obj, "outsideShare": OUTSIDE_LOA_SHARE, "threshold": obj.threshold() },
        // chosen: null when no candidate met both constraints; the tables (by*, firstCheck) are then at the frozen gate.
        "validation": { "chosen": choice.chosen, "maeOnly": choice.mae_only, "candidates": choice.candidates, "firstCheck": first_val, "frames": frames_val, "productMotionFlagShare": product_flags(&val) },
        "frozenGate": frozen,
        "frozenMatchesValidationChoice": frozen_matches,
        "tableGate": g,
        "test": {
            "noGate": test_open,
            "chosenGate": test_chosen,
            "frozenGate": test_frozen,
            "reportedTimeCoverage": time_coverage,
            "firstCheck": first_test,
            "firstCheckFrozenGate": first_test_frozen,
            "firstEstimateNoGate": first_test_open,
            "byPosition": by_position,
            "byState": by_state,
            "byRange": by_range,
            "byBand": by_band,
            "byRadialShare": by_share,
            "byEvent": by_event,
            "byRate": by_rate,
            "frames": frames_test,
            "productMotionFlagShare": product_flags(&test),
        },
    });
    std::fs::write(a.out.join("summary.json"), serde_json::to_string_pretty(&summary).unwrap()).unwrap();
    let mut md = String::new();
    md.push_str("# Head radar: validation over simulated scenes of a person on the floor\n\n");
    md.push_str(&format!("Generated by `{}` at commit {} (dirty: {}). Every number below comes from that run.\n\n", prov.command, prov.commit.clone().unwrap_or_default(), prov.dirty.map_or("unknown".into(), |d| d.to_string())));
    md.push_str(&format!(
        "- Scenes: {scenes} validation (seeds 1000–{}) and {scenes} test (seeds 9000–{}); awake {} s or asleep {} s each; resident, lying position, rate, materials, room and robot pose drawn per scene (vigil_vitals_lab::head).\n",
        1000 + scenes - 1,
        9000 + scenes - 1,
        vigil_vitals_lab::head::AWAKE_S,
        vigil_vitals_lab::head::ASLEEP_S
    ));
    md.push_str(&format!(
        "- Radar ({variant:?}): {} Hz frames of {} sweeps at {} Hz, HWAAS {}, {} points; large-motion speed {:.1} mm/s. Domain: range {:.1}–{:.1} m, radial share {:.1}–{:.1}.\n",
        radar.frame_rate_hz,
        radar.sweeps_per_frame,
        radar.sweep_rate_hz,
        radar.hwaas,
        radar.num_points,
        1e3 * bcfg.max_speed_m_s,
        RANGE_M.0,
        RANGE_M.1,
        SHARE.0,
        SHARE.1
    ));
    md.push_str(&format!("- Startup: distance {} s, band-pass settling {} s, window {} s (an estimate every half window). Truth: breaths counted in each estimate's window (simulator). Agreement: Bland–Altman (estimate − truth, breaths/min).\n", bcfg.distance_determination_duration_s, bcfg.filter_settle_s, bcfg.time_series_length_s));
    md.push_str(&format!("- Gate objective: {}.\n\n", obj.text()));
    md.push_str("## The gate\n\n");
    let line = |c: &vigil_vitals_lab::gate::Candidate| {
        format!(
            "{} (MAE {:.3} /min, {} reported; {} outside {:.1} /min, P = {})",
            fmt_gate(&c.score.gate),
            c.score.agreement.mae,
            c.score.reported,
            c.outside,
            obj.loa_bpm,
            c.p_value.map_or("not computed".into(), |p| format!("{p:.4}"))
        )
    };
    match &choice.chosen {
        Some(c) => md.push_str(&format!("- Chosen on validation: {}.\n", line(c))),
        None => md.push_str(&format!("- Chosen on validation: none. No candidate gate met both constraints, so the frozen gate stays ({PREREGISTRATION} section 3); the tables below are at it.\n")),
    }
    match &choice.mae_only {
        Some(c) => md.push_str(&format!("- Constraint (a) alone would choose: {}.\n", line(c))),
        None => md.push_str("- Constraint (a) alone would choose: none (no candidate met the MAE target).\n"),
    }
    md.push_str(&format!("- The gate this pipeline runs with (vigil-radar `BreathingConfig`; the head radar's HEAD_GATE_*): {} — matches the validation choice: {frozen_matches}.\n\n", fmt_gate(&frozen)));
    md.push_str("## Test split\n\n| gate | reported | bias | SD | 95 % limits of agreement (CI) | MAE | p95 abs |\n|---|---|---|---|---|---|---|\n");
    md.push_str(&ba_row("none (every estimate)", &test_open));
    if let Some(c) = &test_chosen {
        md.push_str(&ba_row("chosen on validation", &c.score));
    }
    md.push_str(&ba_row("the gate the pipeline runs with", &test_frozen));
    md.push_str(&format!("\nReported estimates cover {:.0} % of the time measured (one estimate per half window).\n\n", 100.0 * time_coverage));
    md.push_str(&format!(
        "G4 (docs/PLAN.md: respiration MAE ≤ {MAE_TARGET_BPM} breath/min against belts) names the reported estimates: on test, with the gate the pipeline runs with, their MAE is {:.2}, so G4 is {} on test. The robot's first check, a spot check and a different measure, has MAE {:.2} (bias {:+.2}).\n\n",
        test_frozen.agreement.mae,
        if test_frozen.agreement.mae <= MAE_TARGET_BPM { "met" } else { "not met" },
        first_test_frozen.agreement.mae,
        first_test_frozen.agreement.bias
    ));
    md.push_str(&format!(
        "The robot's check (awake scenes, first reported estimate within {:.0} s of the radar starting): {} of {} ({:.0} %), median {:.0} s; their MAE {:.2} /min, bias {:+.2}.\n\n",
        BREATHING_CHECK_TIMEOUT_S,
        first_test.with_check,
        first_test.awake_scenes,
        100.0 * first_test.share,
        first_test.median_s,
        first_test.agreement.mae,
        first_test.agreement.bias
    ));
    md.push_str(&table(&format!("Test, {gate_label}, by lying position"), &by_position));
    md.push_str(&table(&format!("Test, {gate_label}, by state"), &by_state));
    md.push_str(&table(&format!("Test, {gate_label}, by range to the chest (m)"), &by_range));
    md.push_str(&table(&format!("Test, {gate_label}, by radial share"), &by_share));
    md.push_str(&table(&format!("Test, {gate_label}, by event in the window"), &by_event));
    md.push_str(&table(&format!("Test, {gate_label}, by the rate asked for"), &by_rate));
    md.push_str("### Per frame (test): the large-motion test against the true chest step\n\n| range (m) | scenes | frames | fast | fast, not motion | step error rms, median (max) | largest measured step | slips per 1000 frames |\n|---|---|---|---|---|---|---|---|\n");
    for r in &frames_test {
        md.push_str(&format!(
            "| {} | {} | {} | {:.3} % | {:.3} % | {:.4} ({:.4}) mm | {:.2} mm | {:.2} |\n",
            r.label,
            r.scenes,
            r.stepped,
            100.0 * r.fast_share,
            100.0 * r.fast_not_motion_share,
            r.median_step_error_rms_mm,
            r.max_step_error_rms_mm,
            r.max_measured_step_mm,
            r.slips_per_1000
        ));
    }
    if !a.compare.is_empty() {
        md.push_str(&compare_section(&summary, &a.compare));
    }
    if let Some(f) = &a.cost_file {
        md.push_str(&cost_section(f));
    }
    if let (Some(b), Some(p)) = (&a.ceiling_base, &a.ceiling_patched) {
        md.push_str(&ceiling_section(b, p));
    }
    if let (Some(c), Some(fc), Some(ft)) = (&a.adopt_candidate, &a.fast_candidate, &a.fast_this) {
        md.push_str(&adoption_section(c, &summary, fc, ft));
    }
    md.push_str(concat!(
        "\n## Limits\n\n",
        "- Simulated people and materials: the [M] parameters are drawn from ranges, not measured, and the body is the World's two-point torso (chest and abdomen, moving straight up in every lying position). A body model with surfaces needs this validation again.\n",
        "- The splits are scene-disjoint by seed: each scene draws its own resident, room and robot pose. This validation's splits have not been run through the frame-level split check (vigil_contract::split, ROBOT-SENSORS' 21).\n",
        "- The head must be held still while it measures: the re-aiming case above loses the check.\n",
        "- At 20 Hz the phase method follows 19.8 mm/s along the beam, under the awake breathing peak square on: the respiration model's fastest awake breath gets no check (vigil-world tests/head_radar_breathing.rs holds that). Asleep arousal breaths are faster still.\n",
        "- Obstructive apnoeas are counted as breaths (the by-event table), as on the ceiling.\n",
        "- At 80 Hz (8 sweeps a frame) the pipeline's estimates are biased low before any gate (the first-estimate column above); the cause is not found, and phase slips per second are about the same as at 20 Hz. Any later frame-rate change needs it found first.\n",
        "- Acconeer's timing model is approximate: the head radar's sweep fills 99 % of its period, a bench item (vigil-core head_radar_config).\n",
    ));
    std::fs::write(a.report.clone().unwrap_or_else(|| a.out.join("report.md")), md).unwrap();
    println!(
        "test, {gate_label}: {} of {} reported, bias {:+.2}, LoA {:+.2} to {:+.2}, MAE {:.2} /min; time coverage {:.0} %; robot check {} of {} awake scenes; frozen matches validation choice: {}",
        test_at_g.reported,
        test_at_g.produced,
        test_at_g.agreement.bias,
        test_at_g.agreement.loa_low,
        test_at_g.agreement.loa_high,
        test_at_g.agreement.mae,
        100.0 * time_coverage,
        first_test.with_check,
        first_test.awake_scenes,
        frozen_matches
    );
    println!("validation choice: {}", choice_gate.map_or("none (no candidate met both constraints)".into(), |g| fmt_gate(&g)));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A head record of scene `seed`, awake, `since_s` into the radar's run, reporting `rate` against `truth`.
    fn record(seed: u64, since_s: f64, rate: f64, truth: f64) -> HeadRecord {
        serde_json::from_value(serde_json::json!({
            "nightSeed": seed, "t": 60.0 + since_s, "rateBpm": rate, "truthBpm": truth, "quality": 20.0, "motionSnrDb": 12.0,
            "echoSnrDb": 30.0, "fastShare": 0.0, "flag": "ok", "distanceM": 1.0, "truthChestSnrDb": 30.0, "position": "Supine",
            "stage": null, "events": [], "shiftInWindow": false, "variant": "product", "asleep": false, "targetRateBpm": 16.0,
            "wingExcursion": false, "rangeM": 1.0, "radialShare": 0.35, "neckM": 0.15, "headPitchRad": -0.4, "offAxisDeg": 5.0,
            "sinceStartS": since_s
        }))
        .unwrap()
    }

    /// The bins run from FROM in STEP to TO; a band pools the bins wholly
    /// within it; a band needs a label and LO under HI.
    #[test]
    fn the_sweep_bins_and_bands_are_its_edges() {
        let bins = sweep_bins(0.85, 1.50, 0.05);
        assert_eq!(bins.len(), 13);
        assert!((bins[0] - 0.85).abs() < 1e-12 && (bins[12] - 1.45).abs() < 1e-9);
        assert_eq!(band_bins(&bins, 0.05, 1.00, 1.15), vec![3, 4, 5]);
        assert_eq!(band_bins(&bins, 0.05, 0.85, 0.95), vec![0, 1]);
        assert!(band_bins(&bins, 0.05, 2.0, 3.0).is_empty());
        assert_eq!(parse_band("design=1.0:1.15").unwrap(), ("design".to_string(), 1.0, 1.15));
        assert!(parse_band("=1:2").is_err() && parse_band("x=2:1").is_err() && parse_band("x=1").is_err());
    }

    /// The page's provenance line names the build's commit, or with `--source`
    /// the code it was built from; with `--repeat-of` it says which run it
    /// repeats and that the repeat chooses nothing.
    #[test]
    fn the_sweeps_provenance_names_its_source_and_the_run_it_repeats() {
        assert_eq!(sweep_provenance_line("t --x", Some("abc"), Some(false), None, None), "Generated by `t --x` at commit abc (dirty: false).");
        assert_eq!(sweep_provenance_line("t", None, None, None, None), "Generated by `t` at commit unknown (dirty: unknown).");
        let line = sweep_provenance_line("t", None, None, Some("tree 5116 + code diff sha256 ab"), Some("run X"));
        assert!(line.starts_with("Generated by `t` from tree 5116 + code diff sha256 ab. It repeats run X: ") && line.contains("not a second look for choosing"), "{line}");
        assert!(!sweep_provenance_line("t", Some("abc"), Some(true), Some("tree 5116"), None).contains("abc"), "the source stands in for the commit");
    }

    /// The sweep never draws a test or fast-set scene.
    #[test]
    fn the_sweep_runs_validation_scenes_only() {
        assert_eq!(sweep_seeds(96), (1000..1096).collect::<Vec<u64>>());
        assert!(std::panic::catch_unwind(|| sweep_seeds(4001)).is_err());
    }

    /// Pooled bins count each scene of each bin for the robot's check, though
    /// the same seed is in both, and the estimates of both.
    #[test]
    fn a_band_counts_each_bins_scene_on_its_own() {
        let bin = |lo: f64, rate: f64| SweepBin {
            lo,
            chest_m: vec![(1000, lo + 0.01)],
            no_fit: vec![],
            recs: vec![record(1000, 30.0, rate, 16.0), record(1000, 40.0, 16.0, 16.0)],
            stats: vec![HeadSceneStats { seed: 1000, range_m: lo, radial_share: 0.3, stepped: 10, slips: 1, ..HeadSceneStats::default() }],
        };
        let bins = vec![bin(1.0, 17.0), bin(1.05, 15.0)];
        let one = sweep_row("one", &bins, &[0], Gate::OPEN);
        assert_eq!((one.scenes, one.score.produced, one.first_check.awake_scenes, one.first_check.with_check), (1, 2, 1, 1));
        let both = sweep_row("both", &bins, &[0, 1], Gate::OPEN);
        assert_eq!((both.scenes, both.score.produced, both.first_check.awake_scenes, both.first_check.with_check), (2, 4, 2, 2));
        assert!((both.first_check.agreement.mae - 1.0).abs() < 1e-12, "{:?}", both.first_check.agreement);
        let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-12 && (a[1] - b[1]).abs() < 1e-12;
        assert!(near(both.chest_m, [1.01, 1.06]) && near(both.range_m, [1.0, 1.05]), "{:?} {:?}", both.chest_m, both.range_m);
        assert!((both.slips_per_1000 - 100.0).abs() < 1e-9);
        let row = sweep_table_row(&both);
        assert!(row.starts_with("| both | 2 | 1.01–1.06 |") && row.contains("4 of 4 (100.0 %)") && row.contains("2 of 2 (100.0 %, MAE 1.00)"), "{row}");
    }
}
