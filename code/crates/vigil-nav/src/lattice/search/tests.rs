//! The search's internals against exhaustive answers on small maps.

use super::*;
use crate::footprint::Part;
use crate::lattice::Suffix;
use crate::models::{Gate, Step, Stepper, StepperParams};
use crate::obstacles::LatticeGrid;
use crate::shape::Rect;
use crate::test_rng::Rng;

fn cfg(margin_m: f32) -> SearchConfig {
    SearchConfig {
        margin_m,
        sweep_resolution_m: 0.002,
        max_steps: 5_000_000,
        analytic_max_interval: 1,
        analytic_h_unit_s: 0.0,
        rotation_weight: 1.0,
        rotation_penalty_s: 0.0,
        switch_penalty_s: 0.0,
        smooth: false,
        smooth_max_pairs: 0,
    }
}

/// A 1.6 x 1.2 m room at 0.1 m: walls around, a box and a post inside.
fn room() -> Obstacles {
    let grid = LatticeGrid::covering([0.0, 0.0], [1.6, 1.2], 0.1);
    let shapes = vec![
        Shape::Rect(Rect::segment([-0.05, 0.0], [1.65, 0.0], 0.1)),
        Shape::Rect(Rect::segment([-0.05, 1.2], [1.65, 1.2], 0.1)),
        Shape::Rect(Rect::segment([0.0, 0.0], [0.0, 1.2], 0.1)),
        Shape::Rect(Rect::segment([1.6, 0.0], [1.6, 1.2], 0.1)),
        Shape::Rect(Rect { c: [0.8, 0.45], yaw: 0.3, half: [0.15, 0.08] }),
        Shape::Disc(crate::shape::Disc { c: [1.25, 0.85], r: 0.05 }),
    ];
    Obstacles::new(grid, shapes, 0.5, 1.0)
}

/// A small walker user: a 0.12 m disc and a 0.2 x 0.16 m box ahead.
fn small_person() -> Footprint {
    Footprint::new(vec![Part::disc([0.0, 0.0], 0.12, 0.0), Part::rect([0.15, 0.0], 0.0, [0.10, 0.08], 0.0)]).unwrap()
}

fn small_stepper() -> Stepper {
    let bin = core::f32::consts::TAU / 16.0;
    Stepper::new(StepperParams {
        cell_m: 0.1,
        headings: 16,
        forward_m_s: 0.4,
        back_m_s: 0.17,
        side_m_s: 0.17,
        turn_rate_rad_s: 0.6,
        turn_rate_max_rad_s: 1.6,
        steps: vec![Step { length_m: 0.3, min_m: 0.2, max_m: 0.45, dir_tol_rad: bin / 2.0 }],
        step_turn: true,
        turn_in_place: true,
        back: Some(Step { length_m: 0.1, min_m: 0.1, max_m: 0.25, dir_tol_rad: bin }),
        side: Some(Step { length_m: 0.1, min_m: 0.1, max_m: 0.25, dir_tol_rad: bin }),
        shuffle: true,
        gate: Gate { radius_m: 0.4, clearance_m: 0.08 },
        straight_tol_rad: 1e-3,
        gated_max_m: f32::INFINITY,
    })
    .unwrap()
}

/// The planner with its 2D heuristic built for `goal`, and the run.
fn ready<M: Model>(pl: &mut Planner<M>, start: Pose2, goal: Goal) -> Run {
    pl.start(start, goal).unwrap();
    let mut run = pl.run.take().unwrap();
    while pl.h2d_step(&mut run) {}
    pl.h2d_finish(&run);
    run
}

/// Every valid state's true cost to the goal, by Dijkstra backwards over
/// every lattice move the search could make (same gates, same swept
/// checks), ending either within the goal's tolerance or with a clear
/// analytic expansion (any of its candidates).
fn exhaustive<M: Model>(pl: &mut Planner<M>, run: &mut Run) -> Vec<f32> {
    let n = pl.stamp.len();
    let mut term = vec![f32::INFINITY; n];
    let mut rev: Vec<Vec<(u32, f32)>> = vec![Vec::new(); n];
    let margin = pl.cfg.margin_m;
    let grid = *pl.obs.grid();
    for (i, ti) in term.iter_mut().enumerate() {
        let l0 = pl.state_slack(i);
        if l0 < margin {
            continue;
        }
        let (ix, iy, k) = pl.decode(i);
        let pose = pl.pose(ix, iy, k);
        let gate = pl.gate_open(pose, Some(l0), run);
        if pl.at_goal(pose, run) {
            *ti = 0.0;
        } else if let Some((c, _)) = pl.shoot(pose, Some(l0), run.target, gate, Ctx::default(), &mut run.stats) {
            *ti = c;
        }
        for pi in 0..pl.table[k as usize].len() {
            let p = pl.table[k as usize][pi];
            if p.gated && !gate {
                continue;
            }
            let (nx, ny) = (ix as i64 + p.d[0] as i64, iy as i64 + p.d[1] as i64);
            if nx < 0 || ny < 0 || nx >= grid.w as i64 || ny >= grid.h as i64 {
                continue;
            }
            let ni = pl.index(nx as u32, ny as u32, p.to_k);
            let l1 = pl.state_slack(ni);
            if l1 >= margin && pl.edge_clear(&p, pose, (nx as u32, ny as u32), l0, l1) {
                rev[ni].push((i as u32, p.duration));
            }
        }
    }
    let mut t = term.clone();
    let mut heap: BinaryHeap<Reverse<(u32, u32)>> = (0..n).filter(|&i| t[i].is_finite()).map(|i| Reverse((t[i].to_bits(), i as u32))).collect();
    let mut done = vec![false; n];
    while let Some(Reverse((_, i))) = heap.pop() {
        let i = i as usize;
        if std::mem::replace(&mut done[i], true) {
            continue;
        }
        for &(j, c) in &rev[i] {
            let v = t[i] + c;
            if v < t[j as usize] {
                t[j as usize] = v;
                heap.push(Reverse((v.to_bits(), j)));
            }
        }
    }
    t
}

fn check_admissible<M: Model>(mut pl: Planner<M>, start: Pose2, goals: &[Goal]) {
    for goal in goals {
        let mut run = ready(&mut pl, start, *goal);
        let t = exhaustive(&mut pl, &mut run);
        let (mut reachable, mut ratio) = (0usize, 0.0f64);
        for (i, &ti) in t.iter().enumerate() {
            if !ti.is_finite() {
                continue;
            }
            let (ix, iy, k) = pl.decode(i);
            let h = pl.heuristic(ix, iy, k, &run);
            assert!(h <= ti + 1e-4, "state ({ix}, {iy}, {k}): h {h} exceeds the true cost {ti} to {goal:?}");
            if ti > 0.5 {
                reachable += 1;
                ratio += (h / ti) as f64;
            }
        }
        assert!(reachable > 100, "only {reachable} states reach {goal:?}");
        let mean = ratio / reachable as f64;
        assert!(mean > 0.3, "the heuristic is {mean:.2} of the true cost on average: too weak to be a useful test");
    }
}

/// The heuristic never exceeds the true cost to the goal, for the stepping
/// model, an exact goal and one with a tolerance and a back-up suffix.
#[test]
fn the_heuristic_is_admissible_against_exhaustive_dijkstra() {
    let up = core::f32::consts::FRAC_PI_2;
    let goals = [
        Goal::new(Pose2 { x: 0.42, y: 0.83, yaw: 0.4 }, 1e-3, 1e-3),
        Goal::new(Pose2 { x: 1.3, y: 0.35, yaw: up }, 0.12, 0.3).with_suffix(Suffix::BackUp(0.15)),
    ];
    let start = Pose2 { x: 0.3, y: 0.3, yaw: 0.0 };
    check_admissible(Planner::new(small_stepper(), small_person(), room(), cfg(1e-6)).unwrap(), start, &goals);
}

/// Every analytic connection ends exactly on its goal: its segments join
/// end to end, bit for bit, the last one at the goal pose. Of the 2000
/// draws about 1 in 5 turn on the spot (one connection) and the rest move
/// (four with the gate open, one with it shut, each half the time): about
/// 2000 × (0.2 + 0.8 × 2.5) = 4400 connections, so more than 3000.
#[test]
fn analytic_expansion_ends_exactly_on_the_goal() {
    let mut g = Rng::new(31);
    let pl = Planner::new(small_stepper(), small_person(), room(), cfg(1e-6)).unwrap();
    let mut count = 0;
    for _ in 0..2000 {
        let a = Pose2 { x: g.range(0.1, 1.5), y: g.range(0.1, 1.1), yaw: g.range(-3.2, 3.2) };
        let b = if g.next_u64().is_multiple_of(5) { Pose2 { yaw: g.range(-3.2, 3.2), ..a } } else { Pose2 { x: g.range(0.1, 1.5), y: g.range(0.1, 1.1), yaw: g.range(-3.2, 3.2) } };
        let gate = g.next_u64().is_multiple_of(2);
        for (_, segs) in pl.candidates(a, b, gate, Ctx::default()) {
            assert_eq!(segs[0].from, a);
            assert_eq!(segs.last().unwrap().to, b);
            assert_eq!(segs.last().unwrap().pose_at(1.0), b);
            for w in segs.windows(2) {
                assert_eq!(w[0].to, w[1].from);
            }
            for s in &segs {
                // Each turns by exactly the change in heading it records.
                assert!(wrap(s.from.yaw + s.turn_rad - s.to.yaw).abs() < 1e-5, "{s:?}");
            }
            count += 1;
        }
    }
    assert!(count > 3000, "{count} connections");
}
