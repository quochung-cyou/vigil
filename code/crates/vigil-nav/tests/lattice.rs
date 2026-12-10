//! The lattice planner end to end: models, determinism, doors, seats, bad
//! ends, the disc, the gated bound and the robot beside a seat.

mod common;

use common::*;
use core::f32::consts::{FRAC_PI_2, PI};
use vigil_nav::geom::wrap;
use vigil_nav::lattice::{Goal, PlanError, Planner, SegKind, Suffix};
use vigil_nav::models::{snap_step, Model, Stepper, StepperParams};
use vigil_nav::obstacles::{LatticeGrid, Obstacles};
use vigil_nav::shape::{Disc, Rect, Shape};
use vigil_nav::Pose2;

fn exact(pose: Pose2) -> Goal {
    Goal::new(pose, 1e-3, 1e-3)
}

/// Every heading of the rollator model has each of its primitives within
/// its limits: the forward steps, back-step and side-steps snapped to a
/// lattice point within their length windows and direction tolerances,
/// turns and step-turns by one bin, each at its rate.
#[test]
fn every_heading_has_its_primitives_within_their_limits() {
    let p = rollator_params();
    let m = rollator();
    let bin = core::f32::consts::TAU / 72.0;
    assert_eq!(m.headings().len(), 72);
    for k in 0..72 {
        let yaw = m.headings()[k];
        assert!((wrap(yaw - k as f32 * bin)).abs() < 1e-5);
        let prims = m.primitives(k);
        let len = |d: [i32; 2]| (d[0] as f32).hypot(d[1] as f32) * CELL;
        let dir = |d: [i32; 2]| (d[1] as f32).atan2(d[0] as f32);
        let within = |d: [i32; 2], want: f32, s: &vigil_nav::models::Step| len(d) >= s.min_m && len(d) <= s.max_m && wrap(dir(d) - want).abs() <= s.dir_tol_rad + 1e-6;
        for (i, s) in p.steps.iter().enumerate() {
            let d = snap_step(yaw, s, CELL).unwrap();
            assert!(within(d, yaw, s), "heading {k}, step {i}: {d:?}");
            let fwd = prims.iter().find(|q| q.d == d && q.dk == 0 && q.kind == SegKind::Forward).unwrap_or_else(|| panic!("heading {k} lacks step {i}"));
            assert!((fwd.duration_s - len(d) / p.forward_m_s).abs() < 1e-6 && !fwd.gated);
            for dk in [1, -1] {
                let t = prims.iter().find(|q| q.d == d && q.dk == dk).unwrap();
                assert_eq!(t.kind, SegKind::StepTurn);
                assert!((t.duration_s - (len(d) / p.forward_m_s).max(bin / p.turn_rate_rad_s)).abs() < 1e-6);
            }
        }
        let back = prims.iter().find(|q| q.kind == SegKind::Back && q.gated && within(q.d, wrap(yaw + PI), p.back.as_ref().unwrap())).expect("a back-step");
        assert!((back.duration_s - len(back.d) / p.back_m_s).abs() < 1e-6);
        for side in [FRAC_PI_2, -FRAC_PI_2] {
            let s = prims.iter().find(|q| q.kind == SegKind::Side && q.gated && within(q.d, wrap(yaw + side), p.side.as_ref().unwrap()));
            assert!(s.is_some(), "heading {k} lacks a side-step to {side}");
        }
        for dk in [1, -1] {
            let t = prims.iter().find(|q| q.d == [0, 0] && q.dk == dk).unwrap();
            assert!((t.duration_s - bin / p.turn_rate_rad_s).abs() < 1e-6 && t.kind == SegKind::Rotate && !t.gated);
        }
        assert_eq!(prims.iter().filter(|q| q.gated && q.d[0].abs() <= 1 && q.d[1].abs() <= 1).count(), 8, "heading {k}: the 8 shuffles");
        // No move is faster than the rates it was made from.
        for q in prims {
            assert!(q.duration_s * p.forward_m_s >= len(q.d) - 1e-6);
            assert!(q.duration_s * p.turn_rate_rad_s >= q.dk.abs() as f32 * bin - 1e-6);
        }
    }
    // Where the design's half-bin rule holds: the 0.35 m step at 2.5° needs
    // lattice points up to 0.403 m; the short steps need wider tolerances.
    let worst = |s: &vigil_nav::models::Step| {
        (0..72).map(|k| {
            let d = snap_step(k as f32 * bin, s, CELL).unwrap();
            wrap(dir(d) - k as f32 * bin).abs().to_degrees()
        })
        .fold(0.0f32, f32::max)
    };
    fn dir(d: [i32; 2]) -> f32 {
        (d[1] as f32).atan2(d[0] as f32)
    }
    let (w0, w1) = (worst(&p.steps[0]), worst(&p.steps[1]));
    println!("worst direction error: 0.35 m step {w0:.2}°, 0.15 m step {w1:.2}°, back {:.2}°, side {:.2}°", worst(p.back.as_ref().unwrap()), worst(p.side.as_ref().unwrap()));
    assert!(w0 <= 2.5 && w1 <= 6.0);
}

/// The same query gives the same plan, bit for bit: twice on one planner
/// (its heuristic cached) and on a fresh one.
#[test]
fn repeat_plans_are_bitwise_identical() {
    let start = Pose2 { x: 2.9, y: 1.45, yaw: 0.3 };
    let goal = exact(seats()[2].1).with_suffix(Suffix::BackUp(0.30));
    let mut a = Planner::new(rollator(), person(), apartment(), people_cfg()).unwrap();
    let first = a.plan(start, goal).unwrap();
    let again = a.plan(start, goal).unwrap();
    let fresh = Planner::new(rollator(), person(), apartment(), people_cfg()).unwrap().plan(start, goal).unwrap();
    assert!(first.stats.expansions > 100, "{} expansions: the search is exercised", first.stats.expansions);
    assert!(first.stats.heuristic_cells > 0 && again.stats.heuristic_cells == 0, "the second plan reuses the heuristic");
    assert_eq!(bits(&first), bits(&again));
    assert_eq!(bits(&first), bits(&fresh));
    assert_eq!(first.stats, fresh.stats);
}

/// Two rooms 2.0 m deep, a 0.12 m wall between them with one door. A
/// 0.55 m-wide footprint passes a 0.85 m door; at 0.50 m the search fails
/// cleanly: no path, never a partial plan or a jump.
#[test]
fn a_door_085_passes_and_050_fails_cleanly() {
    let rooms = |door: f32| {
        let grid = LatticeGrid::covering([-0.1, -0.1], [4.2, 1.7], CELL);
        let mut s: Vec<Shape> = [([0.0, 0.0], [4.12, 0.0]), ([0.0, 1.6], [4.12, 1.6]), ([0.0, 0.0], [0.0, 1.6]), ([4.12, 0.0], [4.12, 1.6])]
            .iter()
            .map(|&(a, b)| Shape::Rect(Rect::segment(a, b, 0.12)))
            .collect();
        s.push(Shape::Rect(Rect::segment([2.06, 0.0], [2.06, 0.8 - door / 2.0], 0.12)));
        s.push(Shape::Rect(Rect::segment([2.06, 0.8 + door / 2.0], [2.06, 1.6], 0.12)));
        Obstacles::new(grid, s, 0.5, 1.5)
    };
    let start = Pose2 { x: 0.8, y: 0.8, yaw: 0.3 };
    let goal = exact(Pose2 { x: 3.2, y: 0.75, yaw: -0.2 });
    let fp = person();
    let mut pass = Planner::new(rollator(), fp.clone(), rooms(0.85), people_cfg()).unwrap();
    let plan = pass.plan(start, goal).expect("a 0.85 m door passes a 0.55 m footprint");
    assert_continuous(&plan, start);
    assert_eq!(plan.segments.last().unwrap().to, goal.pose);
    let slack = min_slack_along(&fp, pass.obstacles(), &plan.segments);
    assert!(slack >= 0.0, "the plan comes {slack} m into an obstacle");
    assert!(plan.segments.iter().any(|s| s.from.x < 2.06 && s.to.x > 2.06 || s.from.x < 1.9 && s.to.x > 2.2), "it goes through the door");
    println!("0.85 m door: {} segments, {:.1} s, {} expansions, least slack {slack:.4} m", plan.segments.len(), plan.duration_s, plan.stats.expansions);
    // Facing away from the door, in a room 1.48 m across: too narrow to
    // turn round in place (the turning circle is 1.50 m), so a turn in steps.
    let away = Pose2 { x: 1.0, y: 0.8, yaw: PI };
    let turn = pass.plan(away, goal).expect("a turn in steps");
    assert_continuous(&turn, away);
    assert_eq!(turn.segments.last().unwrap().to, goal.pose);
    let slack = min_slack_along(&fp, pass.obstacles(), &turn.segments);
    assert!(slack >= 0.0, "the plan comes {slack} m into an obstacle");
    println!("0.85 m door, facing away: {} segments, {:.1} s, {} expansions, least slack {slack:.4} m", turn.segments.len(), turn.duration_s, turn.stats.expansions);

    let mut fail = Planner::new(rollator(), fp.clone(), rooms(0.50), people_cfg()).unwrap();
    match fail.plan(start, goal) {
        Err(PlanError::NoPath { expansions }) => println!("0.50 m door: no path after {expansions} expansions"),
        other => panic!("a 0.50 m door must give no path, got {other:?}"),
    }
    // The body alone (0.44 m across) passes the 0.50 m door.
    let mut disc = Planner::new(disc_model(), body(), rooms(0.50), people_cfg()).unwrap();
    let d = disc.plan(start, goal).expect("the body alone passes");
    assert_continuous(&d, start);
    assert_eq!(d.segments.last().unwrap().to, goal.pose);
    assert!(min_slack_along(&body(), disc.obstacles(), &d.segments) >= 0.0);
}

/// Every seat of the apartment from the room's middle: the plan begins at
/// the start, ends exactly on the seat backing up 0.30 m straight into it,
/// and never comes into an obstacle (dense exact check).
#[test]
fn seats_are_reached_backing_up_exactly_and_clear() {
    let fp = person();
    let mut pl = Planner::new(rollator(), fp.clone(), apartment(), people_cfg()).unwrap();
    let start = Pose2 { x: 3.6, y: 1.6, yaw: 0.0 };
    for (name, s) in seats() {
        let plan = pl.plan(start, exact(s).with_suffix(Suffix::BackUp(0.30))).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_continuous(&plan, start);
        let last = plan.segments.last().unwrap();
        assert_eq!(last.to, s, "{name}");
        assert_eq!(last.kind, SegKind::Back);
        assert!((last.travel_m() - 0.30).abs() < 1e-4 && last.turn_rad == 0.0);
        let slack = min_slack_along(&fp, pl.obstacles(), &plan.segments);
        assert!(slack >= 0.0, "{name}: {slack}");
        let total: f32 = plan.segments.iter().map(|s| s.duration_s).sum();
        assert!((total - plan.duration_s).abs() < 1e-3);
        println!("{name}: {} segments, {:.1} s, {} expansions, least slack {slack:.4} m", plan.segments.len(), plan.duration_s, plan.stats.expansions);
    }
}

/// A start or goal in contact, or outside, fails at once; so does a
/// suffix the model cannot make.
#[test]
fn bad_ends_fail_at_once() {
    let mut pl = Planner::new(rollator(), person(), apartment(), people_cfg()).unwrap();
    let free = Pose2 { x: 3.6, y: 1.6, yaw: 0.0 };
    let in_bed = Pose2 { x: 1.15, y: 2.75, yaw: 0.0 };
    assert!(matches!(pl.plan(in_bed, exact(free)), Err(PlanError::StartInCollision { .. })));
    assert!(matches!(pl.plan(free, exact(in_bed)), Err(PlanError::GoalInCollision { .. })));
    assert_eq!(pl.plan(Pose2 { x: 20.0, ..free }, exact(free)), Err(PlanError::StartOutside));
    assert_eq!(pl.plan(free, exact(Pose2 { x: -3.0, ..free })), Err(PlanError::GoalOutside));
    // A seat's back-up the model cannot make, refused before any geometry:
    // a stepper with no back-step and no shuffles (the move straight behind
    // it is no forward walk and no move it has), and the disc (its heading
    // is not part of its state).
    let back_up = exact(Pose2 { x: 3.0, y: 1.2, yaw: 0.0 }).with_suffix(Suffix::BackUp(0.3));
    let no_back = Stepper::new(StepperParams { back: None, shuffle: false, ..rollator_params() }).unwrap();
    let mut stiff = Planner::new(no_back, person(), apartment(), people_cfg()).unwrap();
    assert_eq!(stiff.plan(free, back_up), Err(PlanError::SuffixNotAllowed));
    let mut disc = Planner::new(disc_model(), body(), apartment(), people_cfg()).unwrap();
    assert_eq!(disc.plan(free, back_up), Err(PlanError::SuffixNotAllowed));
}

/// A resident without the walker: a disc, its heading free; the plan is
/// straight lines (string-pulled) then one turn to the goal's heading, and
/// its body never comes into anything.
#[test]
fn the_disc_plans_straight_lines_and_a_final_turn() {
    let fp = body();
    let mut pl = Planner::new(disc_model(), fp.clone(), apartment(), people_cfg()).unwrap();
    let start = Pose2 { x: 1.3, y: 1.95, yaw: 1.0 };
    let goal = exact(Pose2 { x: 5.25, y: 3.0, yaw: PI });
    let plan = pl.plan(start, goal).unwrap();
    assert_continuous(&plan, start);
    assert_eq!(plan.segments.last().unwrap().to, goal.pose);
    let (last, walk) = plan.segments.split_last().unwrap();
    assert_eq!(last.kind, SegKind::Rotate);
    assert!(walk.iter().all(|s| s.kind == SegKind::Forward && s.from.yaw == start.yaw && s.turn_rad == 0.0));
    assert!(walk.len() <= 6, "{} straight lines", walk.len());
    assert!(min_slack_along(&fp, pl.obstacles(), &plan.segments) >= 0.0);
    // A parked walker is an obstacle for it.
    pl.set_dynamic(vec![Shape::Rect(Rect { c: [3.0, 1.9], yaw: 0.0, half: [0.30, 0.275] })]);
    let around = pl.plan(start, goal).unwrap();
    assert!(min_slack_along(&fp, pl.obstacles(), &around.segments) >= 0.0);
}

/// A gated translation in one piece is at most `gated_max_m`: with the
/// gate open a 0.4 m back-step or side-step is made, a 0.6 m one is not, and
/// walking ahead has no bound; the seat's 0.30 m back-up is still made, and
/// with no such move left the plans to the seats back into them as before.
#[test]
fn a_gated_translation_is_at_most_its_bound() {
    let m = Stepper::new(StepperParams { gated_max_m: 0.5, ..rollator_params() }).unwrap();
    let back = |len: f32| [-len, 0.0];
    assert_eq!(m.translation(0.0, back(0.4), true).map(|t| t.0), Some(SegKind::Back));
    assert_eq!(m.translation(0.0, back(0.6), true), None);
    assert_eq!(m.translation(0.0, [0.0, 0.6], true), None, "sideways");
    assert_eq!(m.translation(0.0, [3.0, 0.0], false).map(|t| t.0), Some(SegKind::Forward));
    assert!(Stepper::new(StepperParams { gated_max_m: 0.0, ..rollator_params() }).is_err());
    let mut pl = Planner::new(m, person(), apartment(), people_cfg()).unwrap();
    let start = Pose2 { x: 3.6, y: 1.6, yaw: 0.0 };
    for (name, s) in seats() {
        let plan = pl.plan(start, exact(s).with_suffix(Suffix::BackUp(0.30))).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let last = plan.segments.last().unwrap();
        assert!(last.to == s && last.kind == SegKind::Back, "{name}");
    }
}

/// The robot's disc is a dynamic obstacle for people: a seat beside it is
/// planned around, and the plan never comes into it.
#[test]
fn a_seat_beside_the_robot_is_planned_around_it() {
    let mut pl = Planner::new(rollator(), person(), apartment(), people_cfg()).unwrap();
    pl.set_dynamic(vec![Shape::Disc(Disc { c: [0.45, 1.70], r: 0.23 })]);
    let s = seats()[0].1;
    let plan = pl.plan(Pose2 { x: 3.0, y: 1.5, yaw: 0.0 }, exact(s).with_suffix(Suffix::BackUp(0.30))).unwrap();
    assert!(min_slack_along(&person(), pl.obstacles(), &plan.segments) >= 0.0);
}
