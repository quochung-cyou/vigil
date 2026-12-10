//! Plan time over the apartment (176 x 86 lattice points): a resident with
//! a walker (72 headings) and without one (the disc), over many start/goal
//! pairs.
//!
//! Ignored by default (it times; the host's load shifts it):
//! `cargo test --release -p vigil-nav --test lattice_bench -- --ignored --nocapture`.
//! It prints wall time and the thread's on-CPU time (Linux schedstat) per
//! plan, and the work counts, which do not depend on the machine.

mod common;

use common::*;
use std::time::Instant;
use vigil_nav::lattice::{Goal, PlanError, Planner, Suffix};
use vigil_nav::models::Model;
use vigil_nav::Pose2;

/// This thread's on-CPU time, ns (Linux).
fn cpu_ns() -> Option<u64> {
    std::fs::read_to_string("/proc/thread-self/schedstat").ok()?.split_whitespace().next()?.parse().ok()
}

#[derive(Clone, Copy)]
struct Row {
    ok: bool,
    wall_ms: f64,
    cpu_ms: f64,
    expansions: u32,
    steps: u32,
    evals: u64,
    err: Option<PlanError>,
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    if v.is_empty() {
        return f64::NAN;
    }
    v[(((v.len() - 1) as f64) * p).round() as usize]
}

fn report(name: &str, rows: &[Row]) {
    let ok: Vec<&Row> = rows.iter().filter(|r| r.ok).collect();
    let fail = rows.len() - ok.len();
    let mut w: Vec<f64> = ok.iter().map(|r| r.wall_ms).collect();
    let mut c: Vec<f64> = ok.iter().map(|r| r.cpu_ms).collect();
    let mut e: Vec<f64> = ok.iter().map(|r| r.expansions as f64).collect();
    let mut s: Vec<f64> = ok.iter().map(|r| r.steps as f64).collect();
    let mut v: Vec<f64> = ok.iter().map(|r| r.evals as f64).collect();
    println!(
        "{name}: {} plans ({fail} failed) | wall ms p50 {:.2} p99 {:.2} max {:.2} | cpu ms p50 {:.2} p99 {:.2} max {:.2} | expansions p50 {} p99 {} max {} | steps p50 {} p99 {} max {} | slack evals p50 {} p99 {} max {}",
        ok.len(),
        pct(&mut w.clone(), 0.5),
        pct(&mut w.clone(), 0.99),
        pct(&mut w, 1.0),
        pct(&mut c.clone(), 0.5),
        pct(&mut c.clone(), 0.99),
        pct(&mut c, 1.0),
        pct(&mut e.clone(), 0.5),
        pct(&mut e.clone(), 0.99),
        pct(&mut e, 1.0),
        pct(&mut s.clone(), 0.5),
        pct(&mut s.clone(), 0.99),
        pct(&mut s, 1.0),
        pct(&mut v.clone(), 0.5),
        pct(&mut v.clone(), 0.99),
        pct(&mut v, 1.0),
    );
    let failed: Vec<&Row> = rows.iter().filter(|r| !r.ok).collect();
    if !failed.is_empty() {
        let mut fc: Vec<f64> = failed.iter().map(|r| r.cpu_ms).collect();
        let mut fe: Vec<f64> = failed.iter().map(|r| r.expansions as f64).collect();
        let no_path = failed.iter().filter(|r| matches!(r.err, Some(PlanError::NoPath { .. }))).count();
        let budget = failed.iter().filter(|r| matches!(r.err, Some(PlanError::BudgetExhausted { .. }))).count();
        println!(
            "  failed: {no_path} no path, {budget} out of budget, {} other | cpu ms p50 {:.1} max {:.1} | expansions p50 {} max {}",
            failed.len() - no_path - budget,
            pct(&mut fc.clone(), 0.5),
            pct(&mut fc, 1.0),
            pct(&mut fe.clone(), 0.5),
            pct(&mut fe, 1.0)
        );
    }
}

fn poses<M: Model>(pl: &mut Planner<M>, g: &mut Rng, n: usize, min_slack: f32) -> Vec<Pose2> {
    clear_poses(pl, g, n, min_slack)
}

fn run<M: Model>(pl: &mut Planner<M>, pairs: &[(Pose2, Goal)]) -> Vec<Row> {
    pairs
        .iter()
        .map(|&(s, goal)| {
            let (t0, c0) = (Instant::now(), cpu_ns());
            let r = pl.plan(s, goal);
            let wall_ms = t0.elapsed().as_secs_f64() * 1e3;
            let cpu_ms = match (c0, cpu_ns()) {
                (Some(a), Some(b)) => (b - a) as f64 / 1e6,
                _ => f64::NAN,
            };
            match r {
                Ok(p) => Row { ok: true, wall_ms, cpu_ms, expansions: p.stats.expansions, steps: p.stats.steps, evals: p.stats.slack_evals, err: None },
                Err(e) => {
                    let expansions = if let PlanError::NoPath { expansions } = e { expansions } else { 0 };
                    Row { ok: false, wall_ms, cpu_ms, expansions, steps: 0, evals: 0, err: Some(e) }
                }
            }
        })
        .collect()
}

#[test]
#[ignore]
fn bench_apartment() {
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    println!("host load average: {}", load.trim());
    let exact = |p: Pose2| Goal::new(p, 1e-3, 1e-3);

    // A resident with a walker: random exact pose pairs, and every seat from random starts.
    let fp = person();
    let mut pl = Planner::new(rollator(), fp.clone(), apartment(), people_cfg()).unwrap();
    let mut g = Rng(77);
    let ends = poses(&mut pl, &mut g, 400, 0.02);
    let mut pairs: Vec<(Pose2, Goal)> = ends.chunks(2).map(|w| (w[0], exact(w[1]))).collect();
    let starts = poses(&mut pl, &mut g, 40, 0.02);
    for (i, s) in starts.iter().enumerate() {
        pairs.push((*s, exact(seats()[i % 4].1).with_suffix(Suffix::BackUp(0.30))));
    }
    let rows = run(&mut pl, &pairs);
    report("walker, 72 headings, all pairs", &rows);
    // The design parks the walker outside the bathroom (no 1.5 m turning
    // circle in it): the pairs that keep out of it.
    let bath = |p: &Pose2| p.x > 4.5 && p.y > 2.2;
    let dry: Vec<Row> = pairs.iter().zip(rows.iter()).filter(|((s, g), _)| !bath(s) && !bath(&g.pose)).map(|(_, r)| *r).collect();
    report("walker, 72 headings, outside the bathroom", &dry);
    let mut worst: Vec<usize> = (0..rows.len()).collect();
    worst.sort_by(|a, b| rows[*b].expansions.cmp(&rows[*a].expansions));
    for &i in worst.iter().take(4) {
        let (s, goal) = pairs[i];
        println!("  hardest: {s:?} -> {:?}: {} expansions, {:.1} ms cpu", goal.pose, rows[i].expansions, rows[i].cpu_ms);
    }
    let failed: Vec<(Pose2, Goal)> = pairs.iter().zip(&rows).filter(|(_, r)| !r.ok).map(|(p, _)| *p).take(10).collect();
    for (s, goal) in failed {
        println!("  {s:?} -> {:?}: {:?}", goal.pose, pl.plan(s, goal).err());
    }

    // Without a walker: the disc.
    let mut disc = Planner::new(disc_model(), body(), apartment(), people_cfg()).unwrap();
    let ends = poses(&mut disc, &mut g, 200, 0.02);
    let pairs: Vec<(Pose2, Goal)> = ends.chunks(2).map(|w| (w[0], exact(w[1]))).collect();
    report("disc (no walker)", &run(&mut disc, &pairs));
}
