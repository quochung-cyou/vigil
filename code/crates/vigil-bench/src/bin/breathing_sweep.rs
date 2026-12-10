//! Sensitivity sweep of the breathing pipeline over rate, distance, chest RCS
//! and antenna (bare chip / lens).
//!
//! Usage:
//!   breathing_sweep                     one table (markdown) to stdout
//!   breathing_sweep --check             nominal case only; exit 1 unless worst error <= 1 bpm
//!   breathing_sweep --lens-mm 30        add a lens of this diameter (efficiency --lens-eta, default 0.5)
//!   breathing_sweep --duration 80       simulated seconds per case
//!   breathing_sweep --report FILE       bare-chip and 30 mm-lens tables with header, written to FILE

use std::fmt::Write as _;
use std::process::ExitCode;
use vigil_bench::breathing::run;
use vigil_radar::breathing::BreathingConfig;
use vigil_sim::radar::Beam;
use vigil_sim::scenario::BedsideBreathing;

fn arg_value(args: &[String], name: &str) -> Option<f64> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
}

fn arg_str<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(|s| s.as_str())
}

/// Markdown table for one beam. Returns (table, failing cases, max worst error among estimating cases).
fn table(beam: Beam, duration: f64) -> (String, usize, f64) {
    let cfg = BreathingConfig::default();
    let mut out = String::new();
    let _ = writeln!(
        out,
        "beam: HPBW {:.1} x {:.1} deg, one-way gain vs bare chip {:.1} dB; {} s per case\n",
        beam.hpbw_e_deg,
        beam.hpbw_h_deg,
        10.0 * beam.gain_ratio.log10(),
        duration
    );
    let _ = writeln!(out, "| rate bpm | dist m | chest RCS m² | chest SNR dB | estimates | worst err bpm | mean err bpm | restarts | no-presence |");
    let _ = writeln!(out, "|---|---|---|---|---|---|---|---|---|");
    let (mut fails, mut max_err) = (0usize, 0.0f64);
    for &rcs in &[0.001, 0.01, 0.1] {
        for &dist in &[0.5, 1.0, 1.5, 2.0, 2.5] {
            for &rate in &[6.0, 12.0, 18.0, 30.0, 40.0] {
                let sc = BedsideBreathing {
                    rate_bpm: rate,
                    distance_m: dist,
                    chest_rcs_m2: rcs,
                    beam,
                    seed: (rate * 7.0 + dist * 101.0 + rcs * 1e4) as u64,
                    ..BedsideBreathing::default()
                };
                let r = run(&sc, &cfg, duration);
                if r.stats.estimates == 0 || r.worst_error_bpm > 1.0 {
                    fails += 1;
                }
                if r.stats.estimates > 0 {
                    max_err = max_err.max(r.worst_error_bpm);
                }
                let _ = writeln!(
                    out,
                    "| {rate} | {dist} | {rcs} | {:.1} | {} | {:.2} | {:.2} | {} | {} |",
                    r.chest_snr_db,
                    r.stats.estimates,
                    r.worst_error_bpm,
                    r.mean_abs_error_bpm,
                    r.stats.large_motion_restarts,
                    r.stats.no_presence
                );
            }
        }
    }
    (out, fails, max_err)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let duration = arg_value(&args, "--duration").unwrap_or(80.0);

    if args.iter().any(|a| a == "--check") {
        let r = run(
            &BedsideBreathing::default(),
            &BreathingConfig::default(),
            90.0,
        );
        println!(
            "nominal: SNR {:.1} dB, estimates {}, worst error {:.2} bpm, restarts {}",
            r.chest_snr_db, r.stats.estimates, r.worst_error_bpm, r.stats.large_motion_restarts
        );
        return if r.stats.estimates >= 6 && r.worst_error_bpm <= 1.0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if let Some(spec) = arg_str(&args, "--case") {
        let v: Vec<f64> = spec.split(',').filter_map(|s| s.parse().ok()).collect();
        if v.len() != 3 {
            eprintln!("--case needs rate,distance,rcs (e.g. 30,2.5,0.01)");
            return ExitCode::FAILURE;
        }
        let (rate, dist, rcs) = (v[0], v[1], v[2]);
        let beam = match arg_value(&args, "--lens-mm") {
            Some(mm) => Beam::lens(mm * 1e-3, arg_value(&args, "--lens-eta").unwrap_or(0.5)),
            None => Beam::on_chip(),
        };
        // Same seed rule as the table, so a failing row reproduces exactly.
        let sc = BedsideBreathing {
            rate_bpm: rate,
            distance_m: dist,
            chest_rcs_m2: rcs,
            beam,
            seed: (rate * 7.0 + dist * 101.0 + rcs * 1e4) as u64,
            ..BedsideBreathing::default()
        };
        println!("       t    est  truth  quality  dist m");
        let r = vigil_bench::breathing::run_with(&sc, &BreathingConfig::default(), duration, |e| {
            println!(
                "  {:6.1}  {:5.1}  {:5.1}  {:7.2}  {:6.2}",
                e.t, e.rate_bpm, e.truth_bpm, e.quality, e.distance_m
            );
        });
        println!("SNR {:.1} dB, stats {:?}", r.chest_snr_db, r.stats);
        return ExitCode::SUCCESS;
    }

    if let Some(path) = arg_str(&args, "--report") {
        let (bare, bare_fail, bare_max) = table(Beam::on_chip(), duration);
        let (lens, lens_fail, lens_max) = table(Beam::lens(0.030, 0.5), duration);
        let mut doc = String::new();
        let _ = writeln!(doc, "# Radar breathing sweep results\n");
        let _ = writeln!(doc, "Generated by `breathing_sweep --report` (crate vigil-bench), {duration} simulated seconds per case, fixed seeds.");
        let _ = writeln!(doc, "Regenerate: `cd code && cargo run --release -p vigil-bench --bin breathing_sweep -- --report ../docs/results/radar_breathing_sweep.md`.\n");
        let _ = writeln!(doc, "Body and material values are the mid-range defaults of `BedsideBreathing` (to be measured, [M]); chest RCS is swept.");
        let _ = writeln!(doc, "A case fails if it gives no estimate or any estimate is more than 1 breath/min from the exact simulated mean rate.\n");
        let _ = writeln!(doc, "| antenna | failing cases (of 75) | worst error among estimating cases, bpm |\n|---|---|---|");
        let _ = writeln!(doc, "| bare A121 | {bare_fail} | {bare_max:.2} |\n| 30 mm lens, efficiency 0.5 | {lens_fail} | {lens_max:.2} |\n");
        let _ = writeln!(doc, "## Bare A121 (no lens)\n\n{bare}\n## With a 30 mm dielectric lens, aperture efficiency 0.5\n\n{lens}");
        if let Err(e) = std::fs::write(path, doc) {
            eprintln!("cannot write {path}: {e}");
            return ExitCode::FAILURE;
        }
        println!("bare: {bare_fail} failing, worst {bare_max:.2} bpm; lens: {lens_fail} failing, worst {lens_max:.2} bpm -> {path}");
        return ExitCode::SUCCESS;
    }

    let beam = match arg_value(&args, "--lens-mm") {
        Some(mm) => Beam::lens(mm * 1e-3, arg_value(&args, "--lens-eta").unwrap_or(0.5)),
        None => Beam::on_chip(),
    };
    print!("{}", table(beam, duration).0);
    ExitCode::SUCCESS
}
