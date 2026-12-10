//! Validate the ceiling breathing radar over seeded nights.
//!
//!   vigil_breathing_validate [--nights 24] [--asleep-h 2.0] [--antenna lens20]
//!                            [--threads 4] [--out ../code/target-vitals/out/validate]
//!   vigil_breathing_validate --check      (two short nights, no files)
//!   vigil_breathing_validate --compare-records EARLIER_DIR LATER_DIR
//!                            (two runs' records_{val,test}.jsonl by Amendment 1
//!                            of docs/results/breathing_gate_preregistration.md;
//!                            exit 1 on any difference beyond its rule)
//!   vigil_breathing_validate --pause-candidates [--records-only] [the options above]
//!                            [--val-seed-base 1000] [--test-seed-base 9000]
//!                            (the breath-pause selection,
//!                            docs/results/breathing_pause_preregistration.md)
//!   vigil_breathing_validate --check --pause-candidates   (its path on the check nights, no files)
//!   vigil_breathing_validate --compare-pause-records EARLIER_DIR LATER_DIR
//!                            (its section 4 step 2: LATER_DIR's records, every
//!                            pause member cut, against B57 stage 2's in
//!                            EARLIER_DIR; exit 1 unless byte-identical)
//!
//! Validation nights use seeds 1000.., test nights 9000.. (never mixed; other
//! first seeds by --val-seed-base and --test-seed-base). The report gate is
//! chosen on validation (vigil_vitals_lab::gate, the objective amended for
//! ledger N-36), compared with the product's frozen gate, and the chosen gate
//! applied once to test. Outputs: records_{val,test}.jsonl, summary.json,
//! report.md.
//!
//! With --pause-candidates every record has the candidates' measures appended
//! (vigil_vitals_lab::pause), and the gate is not chosen. The validation
//! nights run first; their records and the choice (pause_choice.json: the
//! chosen candidate, or none) are written before any test night is run; then
//! the test nights, scored once at the chosen candidate and K0
//! (pause_summary.json, pause_report.md). --records-only writes both splits'
//! records and nothing else (the integrity run of section 4 step 2).

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use vigil_radar::acceptance::OUTSIDE_LOA_SHARE;
use vigil_radar::breathing::{BreathingConfig, GATE_MAX_FAST_SHARE, GATE_MIN_MOTION_SNR_DB, GATE_MIN_QUALITY, VALIDATED_LOA_BPM};
use vigil_vitals_lab::bland_altman::Agreement;
use vigil_vitals_lab::gate::{choose, evaluate, score, validated_loa_bpm, Candidate, Gate, GateScore, Objective, PREREGISTRATION};
use vigil_vitals_lab::night::{run_night, EstimateRecord, NightStats, TEST_SEED_BASE, VALIDATION_SEED_BASE};
use vigil_vitals_lab::pause::{self, run_night_pause, PauseCandidate, PauseScore, PauseTestReport, TestSide, Verdict};
use vigil_vitals_lab::provenance::{sha256_file, Provenance};
use vigil_vitals_lab::record_compare::{compare_dirs, Rule, REGEN2_RECORDS_SHA256};
use vigil_vitals_lab::scene::{Antenna, NightSetup};

struct Args {
    nights: usize,
    asleep_h: f64,
    antenna: Antenna,
    threads: usize,
    out: PathBuf,
    check: bool,
    compare: Option<(PathBuf, PathBuf)>,
    pause: bool,
    records_only: bool,
    val_seed_base: u64,
    test_seed_base: u64,
    compare_pause: Option<(PathBuf, PathBuf)>,
}

fn parse_antenna(s: &str) -> Antenna {
    if s == "bare" {
        Antenna::Bare
    } else if let Some(mm) = s.strip_prefix("lens") {
        Antenna::Lens { diameter_mm: mm.parse().expect("--antenna lensNN (mm)") }
    } else {
        panic!("--antenna bare|lensNN")
    }
}

fn args() -> Args {
    let mut a = Args {
        nights: 24,
        asleep_h: 2.0,
        antenna: Antenna::Lens { diameter_mm: 20 },
        threads: 4,
        out: PathBuf::from("target-vitals/out/validate"),
        check: false,
        compare: None,
        pause: false,
        records_only: false,
        val_seed_base: VALIDATION_SEED_BASE,
        test_seed_base: TEST_SEED_BASE,
        compare_pause: None,
    };
    let v: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < v.len() {
        let next = |i: usize| v.get(i + 1).cloned().expect("missing value");
        match v[i].as_str() {
            "--nights" => { a.nights = next(i).parse().unwrap(); i += 1; }
            "--asleep-h" => { a.asleep_h = next(i).parse().unwrap(); i += 1; }
            "--antenna" => { a.antenna = parse_antenna(&next(i)); i += 1; }
            "--threads" => { a.threads = next(i).parse().unwrap(); i += 1; }
            "--out" => { a.out = PathBuf::from(next(i)); i += 1; }
            "--check" => a.check = true,
            "--compare-records" => {
                a.compare = Some((PathBuf::from(next(i)), PathBuf::from(next(i + 1))));
                i += 2;
            }
            "--pause-candidates" => a.pause = true,
            "--records-only" => a.records_only = true,
            "--val-seed-base" => { a.val_seed_base = next(i).parse().unwrap(); i += 1; }
            "--test-seed-base" => { a.test_seed_base = next(i).parse().unwrap(); i += 1; }
            "--compare-pause-records" => {
                a.compare_pause = Some((PathBuf::from(next(i)), PathBuf::from(next(i + 1))));
                i += 2;
            }
            "-h" | "--help" => {
                println!("see the doc comment at the top of vigil_breathing_validate.rs");
                std::process::exit(0);
            }
            other => panic!("unknown argument {other}"),
        }
        i += 1;
    }
    assert!(!a.records_only || a.pause, "--records-only is a --pause-candidates mode");
    a
}

/// The pipeline both selections ran on (the records keep the raw measures):
/// the ceiling's, with its frozen gate, counting zero crossings and with no
/// amplitude-contrast test (pause::k0_config). The breath-pause freeze changed
/// those two in the product; the gate selection (N-36) and the breath-pause
/// selection (N-56) are reproduced on the pipeline they were run on.
fn selection_config() -> BreathingConfig {
    pause::k0_config()
}

/// One night's records: run_night's, or run_night_pause's (the same records with the pause measures).
type NightFn<R> = fn(&NightSetup, Antenna, &BreathingConfig) -> (Vec<R>, NightStats);

fn run_split<R: Send>(seeds: Vec<u64>, asleep_s: f64, antenna: Antenna, threads: usize, run_night: NightFn<R>) -> (Vec<R>, Vec<NightStats>) {
    let cfg = selection_config();
    let chunks: Vec<Vec<u64>> = (0..threads.max(1)).map(|k| seeds.iter().copied().skip(k).step_by(threads.max(1)).collect()).collect();
    let mut results: Vec<(u64, Vec<R>, NightStats)> = Vec::new();
    std::thread::scope(|s| {
        let handles: Vec<_> = chunks
            .into_iter()
            .map(|c| {
                let cfg = cfg.clone();
                s.spawn(move || {
                    c.into_iter()
                        .map(|seed| {
                            let setup = NightSetup::draw(seed, asleep_s);
                            let (r, st) = run_night(&setup, antenna, &cfg);
                            (seed, r, st)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for h in handles {
            results.extend(h.join().expect("night thread"));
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

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Breakdown {
    label: String,
    agreement: Agreement,
    produced: usize,
    reported: usize,
}

fn breakdown(recs: &[EstimateRecord], gate: Gate, key: impl Fn(&EstimateRecord) -> Vec<String>) -> Vec<Breakdown> {
    let mut groups: BTreeMap<String, Vec<EstimateRecord>> = BTreeMap::new();
    for r in recs {
        for k in key(r) {
            groups.entry(k).or_default().push(r.clone());
        }
    }
    groups
        .into_iter()
        .map(|(label, g)| {
            let s = score(&g, gate);
            Breakdown { label, agreement: s.agreement, produced: s.produced, reported: s.reported }
        })
        .collect()
}

fn snr_bin(db: f64) -> String {
    let lo = (db / 5.0).floor() * 5.0;
    format!("{lo:.0} to {:.0} dB", lo + 5.0)
}

fn fmt_gate(g: &Gate) -> String {
    let snr = if g.min_motion_snr_db.is_finite() { format!("{:.0} dB", g.min_motion_snr_db) } else { "off".into() };
    format!("modulation SNR ≥ {snr}, peak quality ≥ {:.0}, motion share ≤ {:.2}", g.min_quality, g.max_fast_share)
}

fn ba_row(label: &str, s: &GateScore) -> String {
    let a = &s.agreement;
    format!(
        "| {label} | {} of {} ({:.0} %) | {:+.2} | {:.2} | {:+.2} to {:+.2} (±{:.2}) | {:.2} | {:.2} | {:+.3} |",
        s.reported,
        s.produced,
        100.0 * s.share_reported,
        a.bias,
        a.sd,
        a.loa_low,
        a.loa_high,
        a.loa_ci_half,
        a.mae,
        a.p95_abs,
        a.proportional_slope
    )
}

fn write_jsonl<R: serde::Serialize>(p: &PathBuf, recs: &[R]) {
    let mut f = std::fs::File::create(p).expect("create jsonl");
    for r in recs {
        serde_json::to_writer(&mut f, r).unwrap();
        f.write_all(b"\n").unwrap();
    }
}

/// A P value as it reads: four decimals, or two significant digits when smaller.
fn fmt_p(p: f64) -> String {
    if p >= 1e-4 {
        format!("{p:.4}")
    } else {
        format!("{p:.1e}")
    }
}

/// A candidate on a split: its gate, MAE and share, and constraint (b)'s count and P.
fn fmt_candidate(c: &Candidate, obj: &Objective) -> String {
    format!(
        "{} (MAE {:.3} /min, {} of {} reported ({:.1} %); {} of {} outside {:.1} /min, P = {})",
        fmt_gate(&c.score.gate),
        c.score.agreement.mae,
        c.score.reported,
        c.score.produced,
        100.0 * c.score.share_reported,
        c.outside,
        c.score.reported,
        obj.loa_bpm,
        c.p_value.map_or("not computed".into(), fmt_p)
    )
}

/// Two runs' records by Amendment 1 (vigil_vitals_lab::record_compare): each
/// file's sha256s and counts, then every problem. False on any.
fn compare_records(earlier: &PathBuf, later: &PathBuf) -> bool {
    let rule = Rule::regen2_against_this_build().expect("the comparison's rule");
    println!(
        "rule ({PREREGISTRATION}, Amendment 1): the earlier run flagged under {}, this build flags under {}; the flags may differ only where the motion share is above {:.2} and at most {:.2}",
        fmt_gate(&rule.old),
        fmt_gate(&rule.new),
        rule.old.max_fast_share,
        rule.new.max_fast_share
    );
    let pairs = compare_dirs(earlier, later, &rule).unwrap_or_else(|e| panic!("{} and {}: {e}", earlier.display(), later.display()));
    let mut holds = true;
    for (name, c) in &pairs {
        println!("{name}: {} records, {} records", c.old_records, c.new_records);
        println!("  earlier  sha256 {}  flag-blanked sha256 {}", c.old_sha256, c.old_blanked_sha256);
        println!("  later    sha256 {}  flag-blanked sha256 {}", c.new_sha256, c.new_blanked_sha256);
        let regen2 = REGEN2_RECORDS_SHA256.iter().any(|&(n, sha)| n == *name && sha == c.old_sha256);
        println!("  earlier is the regen-2 run's file (the pre-registration's section 2): {}", if regen2 { "yes" } else { "no" });
        if !regen2 {
            println!("  STOP the earlier file is not the regen-2 run's");
            holds = false;
        }
        println!("  flag-blanked identical: {}", if c.old_blanked_sha256 == c.new_blanked_sha256 { "yes" } else { "no" });
        println!("  flags differ: {}; motion share in the band: {}; flag not decided by the stored measures, checked by (c) alone: {}", c.flags_differ, c.in_band, c.undecided);
        for p in c.problems.iter().take(20) {
            println!("  STOP {p}");
        }
        if c.problems.len() > 20 {
            println!("  ... {} problems in all", c.problems.len());
        }
        holds &= c.holds();
    }
    println!("compare: {}", if holds { "HOLDS: every byte but the flags identical, and (a), (b) and (c) hold" } else { "STOP" });
    holds
}

/// Section 4 step 2 of docs/results/breathing_pause_preregistration.md:
/// every file's sha256s, and every problem. False on any.
fn compare_pause_records(earlier: &PathBuf, later: &PathBuf) -> bool {
    let files = pause::integrity(earlier, later).unwrap_or_else(|e| panic!("{} and {}: {e}", earlier.display(), later.display()));
    let mut holds = true;
    for f in &files {
        println!("{}: {} records", f.name, f.lines);
        println!("  earlier  sha256 {} (B57 stage 2's: {})", f.earlier_sha256, if f.earlier_is_b57 { "yes" } else { "no" });
        println!("  later    sha256 {}  with every pause member cut: {}", f.later_sha256, f.later_stripped_sha256);
        println!("  byte-identical once cut: {}", if f.earlier_sha256 == f.later_stripped_sha256 { "yes" } else { "no" });
        for p in f.problems.iter().take(20) {
            println!("  STOP {p}");
        }
        if f.problems.len() > 20 {
            println!("  ... {} problems in all", f.problems.len());
        }
        holds &= f.holds();
    }
    println!("integrity: {}", if holds { "HOLDS: every record, its pause member cut, byte-identical to B57 stage 2's" } else { "STOP" });
    holds
}

fn fmt_pause_candidate(c: &PauseCandidate) -> String {
    let test = |name: &str, v: Option<f64>| v.map_or(format!("{name} off"), |x| format!("{name} < {x} withheld"));
    format!("{:?}, {}, {}", c.rate, test("contrast", c.min_contrast), test("autocorrelation peak", c.min_acf_peak))
}

fn fmt_tested(t: &pause::LimitTested) -> String {
    format!("{}/{} outside {} /min, P = {}, power {:.2}", t.outside, t.n, pause::SELECTION_LOA_BPM, fmt_p(t.p_value), t.power)
}

fn verdict_row(v: &Verdict) -> String {
    let s = &v.score;
    let yes = |b: bool| if b { "yes" } else { "no" };
    format!(
        "| {} | {} of {} | {:.3} | {:.2} | {} | {} | {:.1} % | {:.1} % | {} {} {} {} {} |\n",
        fmt_pause_candidate(&s.candidate),
        s.reported,
        s.produced,
        s.agreement.mae,
        s.loa_magnitude(),
        fmt_tested(&s.asleep),
        fmt_tested(&s.all),
        100.0 * s.event_free_share(),
        100.0 * s.asleep_share(),
        yes(v.a),
        yes(v.b),
        yes(v.c),
        yes(v.d),
        yes(v.e)
    )
}

fn withheld_by_class(s: &PauseScore) -> String {
    s.by_class.iter().map(|(k, c)| format!("{k} {}/{}", c.withheld, c.gate_ok)).collect::<Vec<_>>().join(", ")
}

fn test_rows(name: &str, t: &TestSide) -> String {
    let (s, a) = (&t.score, &t.score.agreement);
    let events = t.events.iter().map(|e| format!("{} {} events, mean {:.0} % withheld", e.kind, e.events, 100.0 * e.mean_share_withheld)).collect::<Vec<_>>().join("; ");
    format!(
        "| {name} | {} of {} | {:+.2} | {:.2} | {:+.2} to {:+.2} (±{:.2}) | {:.3} | {:.2} | {} | {} | {:.0} % | {} | {} | {:.1} |\n",
        s.reported,
        s.produced,
        a.bias,
        a.sd,
        a.loa_low,
        a.loa_high,
        a.loa_ci_half,
        a.mae,
        a.p95_abs,
        fmt_tested(&s.asleep),
        fmt_tested(&s.all),
        100.0 * t.time_coverage,
        withheld_by_class(s),
        if events.is_empty() { "none".into() } else { events },
        t.withheld_per_event_free_sleep_h
    )
}

/// The breath-pause run (docs/results/breathing_pause_preregistration.md
/// section 4): validation, the choice written, then the test split scored once.
fn pause_main(a: &Args, val_seeds: Vec<u64>, test_seeds: Vec<u64>, asleep_s: f64) {
    std::fs::create_dir_all(&a.out).expect("out dir");
    let range = |s: &[u64]| s.first().copied().unwrap_or(0)..s.last().map_or(0, |l| l + 1);
    let (val_range, test_range) = (range(&val_seeds), range(&test_seeds));
    let prov = Provenance::here("vigil-vitals-lab vigil_breathing_validate --pause-candidates", vec![]);
    let setup = serde_json::json!({
        "preregistration": pause::PREREGISTRATION,
        "nightsPerSplit": a.nights,
        "asleepHours": a.asleep_h,
        "antenna": a.antenna,
        "validationSeeds": [val_seeds.first(), val_seeds.last()],
        "testSeeds": [test_seeds.first(), test_seeds.last()],
    });
    eprintln!("validation: {} nights (pause candidates)", val_seeds.len());
    let (val, val_stats) = run_split(val_seeds, asleep_s, a.antenna, a.threads, run_night_pause);
    let val_path = a.out.join("records_val.jsonl");
    write_jsonl(&val_path, &val);
    if a.records_only {
        eprintln!("test: {} nights (pause candidates, records only)", test_seeds.len());
        let (test, _) = run_split(test_seeds, asleep_s, a.antenna, a.threads, run_night_pause);
        write_jsonl(&a.out.join("records_test.jsonl"), &test);
        println!("records only: {} validation and {} test records written; nothing chosen, nothing scored", val.len(), test.len());
        return;
    }
    // The choice takes the validation split only: every record of a validation night,
    // the validation seeds apart from the test seeds.
    let val = pause::ValidationSplit::new(val, val_range, test_range).unwrap_or_else(|e| panic!("{e}"));
    let choice = pause::choose(&val);
    let choice_path = a.out.join("pause_choice.json");
    let choice_json = serde_json::json!({
        "provenance": prov,
        "setup": setup,
        "recordsValSha256": sha256_file(&val_path).expect("records_val.jsonl"),
        "validationNights": val_stats,
        "choice": choice,
    });
    std::fs::write(&choice_path, serde_json::to_string_pretty(&choice_json).unwrap()).expect("pause_choice.json");
    println!("validation choice (written before any test night ran): {}", choice.chosen.as_ref().map_or("none (no candidate met all five constraints)".into(), fmt_pause_candidate));
    eprintln!("test: {} nights (pause candidates)", test_seeds.len());
    let (test, test_stats) = run_split(test_seeds, asleep_s, a.antenna, a.threads, run_night_pause);
    let test_path = a.out.join("records_test.jsonl");
    write_jsonl(&test_path, &test);
    let in_bed_s: f64 = test_stats.iter().map(|s| s.in_bed_s).sum();
    let period_s = selection_config().time_series_length_s / 2.0;
    let report: PauseTestReport = pause::test_report(&test, choice.chosen, in_bed_s, period_s);
    let summary = serde_json::json!({
        "provenance": prov,
        "setup": setup,
        "choiceSha256": sha256_file(&choice_path).expect("pause_choice.json"),
        "recordsTestSha256": sha256_file(&test_path).expect("records_test.jsonl"),
        "testNights": test_stats,
        "test": report,
    });
    std::fs::write(a.out.join("pause_summary.json"), serde_json::to_string_pretty(&summary).unwrap()).unwrap();
    let mut md = String::from("# Ceiling breathing radar: the breath-pause selection\n\n");
    md.push_str(&format!("Generated by `{}` at commit {} (dirty: {}), by {}. Every number below comes from that run.\n\n", prov.command, prov.commit.clone().unwrap_or_default(), prov.dirty.map_or("unknown".into(), |d| d.to_string()), pause::PREREGISTRATION));
    md.push_str(&format!("- Objective: {}.\n", choice.objective));
    md.push_str(&format!("- Chosen on validation: {}.\n\n", choice.chosen.as_ref().map_or("none".into(), fmt_pause_candidate)));
    md.push_str("## Validation\n\n| candidate | reported | MAE | larger LoA magnitude | asleep | all | event-free reported | asleep reported | (a) (b) (c) (d) (e) |\n|---|---|---|---|---|---|---|---|---|\n");
    for v in &choice.candidates {
        md.push_str(&verdict_row(v));
    }
    md.push_str("\n## Test split, scored once\n\n| candidate | reported | bias | SD | 95 % LoA (CI) | MAE | p95 | asleep | all | time coverage | withheld by class (of gate-passed) | events of at least 10 s | withheld event-free windows per hour of sleep |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|\n");
    md.push_str(&test_rows("K0 (the product as it is)", &report.k0));
    if let Some(t) = &report.chosen {
        md.push_str(&test_rows(&fmt_pause_candidate(&t.score.candidate), t));
    }
    if let (Some(bar), Some(r), Some(adopted)) = (report.meets_test_bar, report.rederived_loa_bpm, report.rederived_adopted) {
        md.push_str(&format!(
            "\n- The test bar (stated before the run; a finding if missed): {}.\n- VALIDATED_LOA_BPM by its rule on the chosen candidate's test estimates: {r:.1} ({}).\n",
            if bar { "met" } else { "missed" },
            if adopted { "at most the in-force 4.1: adopted" } else { "above the in-force 4.1: not adopted without a ruling" }
        ));
    }
    std::fs::write(a.out.join("pause_report.md"), md).unwrap();
    for (name, t) in std::iter::once(("K0", &report.k0)).chain(report.chosen.as_ref().map(|t| ("chosen", t))) {
        println!("test, {name}: {} of {} reported, MAE {:.3}; asleep {}; all {}", t.score.reported, t.score.produced, t.score.agreement.mae, fmt_tested(&t.score.asleep), fmt_tested(&t.score.all));
    }
}

/// `--check --pause-candidates`: the pause path on the check nights (the
/// first two validation nights, shortened, as `--check`), no files. The
/// choice and section 6's scoring run on these validation records only; no
/// test night is run. Their outcome is not printed.
fn pause_check(a: &Args) {
    let (val, stats) = run_split(vec![VALIDATION_SEED_BASE, VALIDATION_SEED_BASE + 1], 600.0, a.antenna, 2, run_night_pause);
    assert!(val.len() > 20, "too few estimates in the check nights: {}", val.len());
    for r in &val {
        let line = serde_json::to_string(r).unwrap();
        assert_eq!(pause::strip_pause_member(&line).unwrap(), serde_json::to_string(&r.base).unwrap(), "the pause member cuts back to the record");
        assert!((0.0..=1.0).contains(&r.pause.amplitude_contrast) && (0.0..=1.0).contains(&r.pause.acf_peak), "{:?}", r.pause);
    }
    let n = val.len();
    let split = pause::ValidationSplit::new(val, VALIDATION_SEED_BASE..VALIDATION_SEED_BASE + 2, TEST_SEED_BASE..TEST_SEED_BASE + 2).unwrap_or_else(|e| panic!("{e}"));
    let choice = pause::choose(&split);
    assert_eq!(choice.k0.produced, n);
    assert!(choice.candidates.iter().all(|v| v.score.reported >= 20 && v.score.reported <= choice.k0.reported));
    assert!(choice.chosen.is_none_or(|c| choice.candidates.iter().any(|v| v.score.candidate == c && v.meets_all())));
    let in_bed_s: f64 = stats.iter().map(|s| s.in_bed_s).sum();
    let report = pause::test_report(split.records(), choice.chosen, in_bed_s, selection_config().time_series_length_s / 2.0);
    assert!(report.k0.time_coverage > 0.0 && report.k0.time_coverage <= 1.0, "{}", report.k0.time_coverage);
    assert_eq!(report.chosen.is_some(), choice.chosen.is_some());
    let _ = (verdict_row(&choice.candidates[0]), test_rows("K0", &report.k0), serde_json::to_string(&report).unwrap(), serde_json::to_string(&choice).unwrap());
    println!("check: OK, pause candidates ({n} estimates, {} candidates scored)", choice.candidates.len());
}

fn main() {
    let a = args();
    if let Some((earlier, later)) = &a.compare {
        std::process::exit(if compare_records(earlier, later) { 0 } else { 1 });
    }
    let obj = Objective::CEILING;
    if a.check && a.pause {
        pause_check(&a);
        return;
    }
    if a.check {
        let (val, _) = run_split(vec![1000, 1001], 600.0, a.antenna, 2, run_night);
        assert!(val.len() > 20, "too few estimates in the check nights: {}", val.len());
        let open = score(&val, Gate::OPEN);
        assert!(open.agreement.n == val.len());
        assert!(val.iter().all(|r| r.truth_bpm.is_finite() && r.rate_bpm.is_finite()));
        // The objective runs on them (its outcome on these nights is not printed: they are
        // the first validation nights, shortened).
        let c = choose(&val, &obj);
        assert!(!c.candidates.is_empty() && c.candidates.iter().all(|x| x.score.reported >= obj.min_reported && x.outside <= x.score.reported));
        assert!(c.chosen.as_ref().is_none_or(|x| x.meets_both()) && c.mae_only.as_ref().is_none_or(|x| x.meets_mae && x.p_value.is_some()));
        println!("check: OK ({} estimates, open-gate MAE {:.2} /min)", val.len(), open.agreement.mae);
        return;
    }
    if let Some((earlier, later)) = &a.compare_pause {
        std::process::exit(if compare_pause_records(earlier, later) { 0 } else { 1 });
    }
    let asleep_s = a.asleep_h * 3600.0;
    let val_seeds: Vec<u64> = (0..a.nights as u64).map(|k| a.val_seed_base + k).collect();
    let test_seeds: Vec<u64> = (0..a.nights as u64).map(|k| a.test_seed_base + k).collect();
    if a.pause {
        pause_main(&a, val_seeds, test_seeds, asleep_s);
        return;
    }
    eprintln!("validation: {} nights", val_seeds.len());
    let (val, val_stats) = run_split(val_seeds, asleep_s, a.antenna, a.threads, run_night);
    let choice = choose(&val, &obj);
    let frozen = Gate { min_motion_snr_db: GATE_MIN_MOTION_SNR_DB, min_quality: GATE_MIN_QUALITY, max_fast_share: GATE_MAX_FAST_SHARE };
    let chosen_gate = choice.chosen.as_ref().map(|c| c.score.gate);
    let frozen_matches = chosen_gate == Some(frozen);
    eprintln!("test: {} nights", test_seeds.len());
    let (test, test_stats) = run_split(test_seeds, asleep_s, a.antenna, a.threads, run_night);
    let test_open = score(&test, Gate::OPEN);
    // The test split scored once with the chosen gate; with none chosen, at no choice.
    let test_chosen = chosen_gate.map(|g| evaluate(&test, g, &obj));
    let test_frozen = score(&test, frozen);
    let rederived = test_chosen.as_ref().map(|c| validated_loa_bpm(&c.score.agreement));
    let in_bed_s: f64 = test_stats.iter().map(|s| s.in_bed_s).sum();
    let time_coverage = test_frozen.reported as f64 * 10.0 / in_bed_s;
    let by_position = breakdown(&test, frozen, |r| vec![r.position.clone()]);
    let by_state = breakdown(&test, frozen, |r| vec![r.stage.clone().unwrap_or_else(|| "awake".into())]);
    let by_event = breakdown(&test, frozen, |r| {
        let mut v: Vec<String> = r.events.clone();
        if r.shift_in_window {
            v.push("positionShift".into());
        }
        if v.is_empty() {
            v.push("none".into());
        }
        v
    });
    let by_snr = breakdown(&test, frozen, |r| vec![snr_bin(r.truth_chest_snr_db)]);
    std::fs::create_dir_all(&a.out).expect("out dir");
    write_jsonl(&a.out.join("records_val.jsonl"), &val);
    write_jsonl(&a.out.join("records_test.jsonl"), &test);
    let prov = Provenance::here("vigil-vitals-lab vigil_breathing_validate", vec![]);
    let summary = serde_json::json!({
        "provenance": prov,
        // What these nights ran as, so a report can say which configuration and rate method they are.
        "rateMethod": format!("{:?}", selection_config().rate_method),
        "sweepRateHz": vigil_core::radar::ceiling_radar_config().sweep_rate_hz,
        "antenna": a.antenna,
        "nightsPerSplit": a.nights,
        "asleepHours": a.asleep_h,
        "objective": obj.text(),
        "maeTargetBpm": obj.mae_target_bpm,
        // The amended objective's parameters and constraint (b)'s test.
        "selection": { "preregistration": PREREGISTRATION, "objective": obj, "outsideShare": OUTSIDE_LOA_SHARE, "threshold": obj.threshold() },
        // chosen: null when no candidate met both constraints; maeOnly: the choice of (a) alone.
        "validation": { "chosen": choice.chosen, "maeOnly": choice.mae_only, "candidates": choice.candidates, "nights": val_stats },
        "frozenGate": frozen,
        "frozenMatchesValidationChoice": frozen_matches,
        // VALIDATED_LOA_BPM in this build, and by its rule on the test split at the chosen gate.
        "validatedLoaBpm": { "inForce": VALIDATED_LOA_BPM, "rederived": rederived },
        "test": {
            "noGate": test_open,
            "frozenGate": test_frozen,
            "chosenGate": test_chosen,
            "reportedTimeCoverage": time_coverage,
            "byPosition": by_position,
            "byState": by_state,
            "byEvent": by_event,
            "byTrueChestSnr": by_snr,
            "nights": test_stats,
        },
    });
    std::fs::write(a.out.join("summary.json"), serde_json::to_string_pretty(&summary).unwrap()).unwrap();
    let mut md = String::new();
    md.push_str("# Ceiling breathing radar: validation over simulated nights\n\n");
    md.push_str(&format!("Generated by `{}` at commit {} (dirty: {}). Every number below comes from that run.\n\n", prov.command, prov.commit.clone().unwrap_or_default(), prov.dirty.map_or("unknown".into(), |d| d.to_string())));
    md.push_str(&format!(
        "- Nights: {} validation (seeds {}–{}) and {} test (seeds {}–{}), each 10–40 min awake in bed then {:.1} h asleep; residents, lying positions and materials drawn per night (vigil_sim::respiration, vigil_sim::sleep_position, vigil_vitals_lab::scene).\n",
        a.nights,
        a.val_seed_base,
        a.val_seed_base + a.nights as u64 - 1,
        a.nights,
        a.test_seed_base,
        a.test_seed_base + a.nights as u64 - 1,
        a.asleep_h
    ));
    md.push_str(&format!("- Radar: A121 with {}, commissioned above the bed from the bed alone (vigil_sim::radar_mount).\n", a.antenna.label()));
    md.push_str("- Truth: breaths counted in each estimate's 20 s window (simulator). Agreement: Bland–Altman (estimate − truth, breaths/min).\n");
    md.push_str(&format!("- Gate objective: {}.\n\n", obj.text()));
    md.push_str("## The gate\n\n");
    match &choice.chosen {
        Some(c) => md.push_str(&format!("- Chosen on validation: {}; it meets both constraints (P ≥ {}).\n", fmt_candidate(c, &obj), obj.threshold())),
        None => md.push_str(&format!("- Chosen on validation: none. No candidate gate met both constraints, so no gate is chosen from this run and the frozen gate stays ({PREREGISTRATION} section 3).\n")),
    }
    match &choice.mae_only {
        Some(c) => md.push_str(&format!("- Constraint (a) alone would choose: {}.\n", fmt_candidate(c, &obj))),
        None => md.push_str("- Constraint (a) alone would choose: none (no candidate met the MAE target).\n"),
    }
    md.push_str(&format!("- Frozen in the product (vigil-radar GATE_*): {} — matches the validation choice: {frozen_matches}.\n", fmt_gate(&frozen)));
    if let (Some(c), Some(r)) = (&test_chosen, rederived) {
        md.push_str(&format!(
            "- Test split at the chosen gate: {} of {} outside {:.1} /min, P = {}. VALIDATED_LOA_BPM by its rule (the larger magnitude of the 95 % limits of agreement, rounded up to 0.1 /min): {r:.1} (in force in this build: {VALIDATED_LOA_BPM}).\n",
            c.outside,
            c.score.reported,
            obj.loa_bpm,
            c.p_value.map_or("n/a".into(), fmt_p)
        ));
    }
    md.push('\n');
    md.push_str("## Test split\n\n| gate | reported | bias | SD | 95 % limits of agreement (CI) | MAE | p95 abs | prop. slope |\n|---|---|---|---|---|---|---|---|\n");
    md.push_str(&ba_row("none (every estimate)", &test_open));
    md.push('\n');
    md.push_str(&ba_row("product (frozen)", &test_frozen));
    if let Some(c) = &test_chosen {
        md.push('\n');
        md.push_str(&ba_row("chosen on validation", &c.score));
    }
    md.push_str(&format!("\n\nReported estimates cover {:.0} % of the time in bed (one estimate per 10 s).\n\n", 100.0 * time_coverage));
    let table = |title: &str, rows: &[Breakdown]| {
        let mut s = format!("### {title}\n\n| group | reported of produced | bias | LoA | MAE |\n|---|---|---|---|---|\n");
        for b in rows {
            s.push_str(&format!(
                "| {} | {} of {} | {:+.2} | {:+.2} to {:+.2} | {:.2} |\n",
                b.label, b.reported, b.produced, b.agreement.bias, b.agreement.loa_low, b.agreement.loa_high, b.agreement.mae
            ));
        }
        s.push('\n');
        s
    };
    md.push_str(&table("Test, product gate, by lying position", &by_position));
    md.push_str(&table("Test, product gate, by state", &by_state));
    md.push_str(&table("Test, product gate, by event in the window", &by_event));
    md.push_str(&table("Test, product gate, by true chest SNR (radar equation)", &by_snr));
    md.push_str("Limits: simulated people and materials; the [M] parameters are drawn from ranges, not measured; see docs/results/radar_vitals.md for the real-data check.\n");
    std::fs::write(a.out.join("report.md"), md).unwrap();
    println!(
        "test, product gate: {} of {} reported, bias {:+.2}, LoA {:+.2} to {:+.2}, MAE {:.2} /min; time coverage {:.0} %; frozen matches validation choice: {}",
        test_frozen.reported,
        test_frozen.produced,
        test_frozen.agreement.bias,
        test_frozen.agreement.loa_low,
        test_frozen.agreement.loa_high,
        test_frozen.agreement.mae,
        100.0 * time_coverage,
        frozen_matches
    );
    println!("validation choice: {}", choice.chosen.as_ref().map_or("none (no candidate met both constraints)".into(), |c| fmt_candidate(c, &obj)));
    println!("constraint (a) alone: {}", choice.mae_only.as_ref().map_or("none".into(), |c| fmt_candidate(c, &obj)));
    if let (Some(c), Some(r)) = (&test_chosen, rederived) {
        println!("test, chosen gate: {}; VALIDATED_LOA_BPM by its rule {r:.1} (in force {VALIDATED_LOA_BPM})", fmt_candidate(c, &obj));
    }
}
