//! The core's follow-up: leaving a start in contact (a widen-only chain of
//! the model's own moves), and which goal pose is in contact.

mod common;

use common::*;
use core::f32::consts::{FRAC_PI_2, PI};
use vigil_nav::footprint::Footprint;
use vigil_nav::lattice::{Goal, GoalPose, Plan, PlanError, Planner, StartEscape, Suffix};
use vigil_nav::obstacles::{LatticeGrid, Obstacles};
use vigil_nav::shape::{Disc, Rect, Shape};
use vigil_nav::Pose2;

fn exact(pose: Pose2) -> Goal {
    Goal::new(pose, 1e-3, 1e-3)
}

/// The escape bounds the tests use [D].
const ESCAPE: StartEscape = StartEscape { max_travel_m: 0.30, max_turn_rad: 0.6, tol_m: 1e-4, max_nodes: 400 };

/// The plan's escape: its first segments, swept densely (every 1e-4 m and
/// 1e-4 rad), never under the start's slack less the tolerance; the rest of
/// the plan clear; and the least slack along the escape.
fn check_escape(fp: &Footprint, obs: &Obstacles, plan: &Plan, start: Pose2, margin: f32) -> f32 {
    assert_continuous(plan, start);
    let n = plan.stats.escape_segments as usize;
    assert!(n >= 1, "no escape segments");
    let l0 = exact_slack(fp, obs, start);
    let mut least = f32::INFINITY;
    for s in &plan.segments[..n] {
        let k = ((s.travel_m() / 1e-4).max(s.turn_rad.abs() / 1e-4)).ceil().max(1.0) as usize;
        for i in 0..=k {
            least = least.min(exact_slack(fp, obs, s.pose_at(i as f32 / k as f32)));
        }
    }
    assert!(least >= l0 - ESCAPE.tol_m - 1e-6, "the escape passes {least}, deeper than the start's {l0}");
    assert!(exact_slack(fp, obs, plan.segments[n - 1].to) >= margin, "the escape ends in contact");
    assert!(min_slack_along(fp, obs, &plan.segments[n..]) >= margin - 1e-6, "the rest of the plan is not clear");
    least
}

/// A resident whose walker starts 1-3 cm into the armchair, at a few
/// headings: without an escape the start fails as before; with one, a
/// widen-only chain leaves the contact and the plan carries on.
#[test]
fn a_start_a_few_centimetres_into_a_box_escapes_and_plans() {
    let fp = person();
    let mut pl = Planner::new(rollator(), fp.clone(), apartment(), people_cfg()).unwrap();
    let goal = exact(Pose2 { x: 3.6, y: 1.6, yaw: 0.0 });
    // The armchair's top edge is at y 0.95. Facing about south, the walker's
    // lowest point is a front corner (0.70, ±0.275 in the body frame): put it
    // `depth` below that edge.
    for depth in [0.01, 0.02, 0.03] {
        for dyaw in [0.0, 0.15, -0.2] {
            let yaw = -FRAC_PI_2 + dyaw;
            let start = Pose2 { x: 2.2, y: 0.95 - depth - 0.70 * yaw.sin() + 0.275 * yaw.cos().abs(), yaw };
            let l0 = exact_slack(&fp, pl.obstacles(), start);
            assert!(l0 < 0.0, "depth {depth}, yaw {yaw}: starts at slack {l0}");
            pl.set_start_escape(None);
            match pl.plan(start, goal) {
                Err(PlanError::StartInCollision { slack_m, best_m }) => assert!(slack_m == best_m && slack_m < 0.0),
                other => panic!("without an escape: {other:?}"),
            }
            pl.set_start_escape(Some(ESCAPE));
            let plan = pl.plan(start, goal).unwrap_or_else(|e| panic!("depth {depth}, yaw {yaw}: {e:?}"));
            assert_eq!(plan.segments.last().unwrap().to, goal.pose);
            let least = check_escape(&fp, pl.obstacles(), &plan, start, people_cfg().margin_m);
            println!("depth {depth} yaw {yaw:.2}: start slack {l0:.4}, {} escape segments ({:?}), least slack on it {least:.4}", plan.stats.escape_segments, plan.segments[..plan.stats.escape_segments as usize].iter().map(|s| s.kind).collect::<Vec<_>>());
        }
    }
}

/// Wedged: a walker in a slot 0.52 m wide (it is 0.55 m), longer than the
/// escape may travel. Every move keeps or deepens the contact, so the start
/// fails cleanly, with the best slack the escape reached.
#[test]
fn a_walker_wedged_in_a_slot_fails_cleanly() {
    let grid = LatticeGrid::covering([-0.5, 0.0], [3.0, 3.0], CELL);
    let slab = |x0: f32, y0: f32, x1: f32, y1: f32| Shape::Rect(Rect { c: [(x0 + x1) / 2.0, (y0 + y1) / 2.0], yaw: 0.0, half: [(x1 - x0) / 2.0, (y1 - y0) / 2.0] });
    let obs = Obstacles::new(grid, vec![slab(0.5, 1.26, 2.6, 1.36), slab(0.5, 0.64, 2.6, 0.74), slab(2.6, 0.64, 2.7, 1.36)], 0.5, 1.5);
    let fp = person();
    let mut pl = Planner::new(rollator(), fp, obs, people_cfg()).unwrap();
    pl.set_start_escape(Some(ESCAPE));
    let start = Pose2 { x: 1.5, y: 1.0, yaw: 0.0 };
    match pl.plan(start, exact(Pose2 { x: 0.2, y: 2.0, yaw: FRAC_PI_2 })) {
        Err(PlanError::StartInCollision { slack_m, best_m }) => {
            assert!((slack_m + 0.015).abs() < 1e-4, "{slack_m}");
            assert!(best_m >= slack_m && best_m < people_cfg().margin_m, "{best_m}");
        }
        other => panic!("a wedged walker must fail at its start: {other:?}"),
    }
}

/// A resident without a walker (the disc, its heading not part of the
/// state) 1.5 cm into a post: the body's 0.22 m disc centred 0.255 m from
/// the post's 0.05 m one overlaps it by 0.27 - 0.255 = 0.015 m. Without an
/// escape the start fails; with one, a single 5 cm lattice step with a part
/// away from the post clears that overlap, so the escape is one move,
/// straight, at the start's heading, and the plan carries on.
#[test]
fn the_disc_escapes_a_post_by_one_step_away() {
    let fp = body();
    let grid = LatticeGrid::covering([0.0, 0.0], [3.0, 3.0], CELL);
    let start = Pose2 { x: 1.5, y: 1.5, yaw: 0.4 };
    let post = [1.5 + 0.255, 1.5];
    let mut pl = Planner::new(disc_model(), fp.clone(), Obstacles::new(grid, vec![Shape::Disc(Disc { c: post, r: 0.05 })], 0.5, 1.5), people_cfg()).unwrap();
    let goal = exact(Pose2 { x: 0.6, y: 2.4, yaw: PI });
    match pl.plan(start, goal) {
        Err(PlanError::StartInCollision { slack_m, best_m }) => assert!((slack_m + 0.015).abs() < 1e-5 && best_m == slack_m, "{slack_m} {best_m}"),
        other => panic!("without an escape: {other:?}"),
    }
    pl.set_start_escape(Some(ESCAPE));
    let plan = pl.plan(start, goal).unwrap();
    assert_eq!(plan.segments.last().unwrap().to, goal.pose);
    let least = check_escape(&fp, pl.obstacles(), &plan, start, people_cfg().margin_m);
    assert_eq!(plan.stats.escape_segments, 1);
    let e = plan.segments[0];
    let away = (e.to.x - e.from.x) * (start.x - post[0]) + (e.to.y - e.from.y) * (start.y - post[1]);
    assert!(e.turn_rad == 0.0 && e.from.yaw == start.yaw && e.to.yaw == start.yaw && away > 0.0, "{e:?}");
    println!("disc: escape {:?} by {:.3} m, least slack on it {least:.4}", e.kind, e.travel_m());
}

/// GoalInCollision names the pose: the goal itself, the end of its suffix
/// (the goal pose), or the start of its suffix (the pose the search aims for).
#[test]
fn goal_in_collision_names_the_pose() {
    let mut pl = Planner::new(rollator(), person(), apartment(), people_cfg()).unwrap();
    let free = Pose2 { x: 3.6, y: 1.6, yaw: PI };
    let in_bed = Pose2 { x: 1.15, y: 2.75, yaw: 0.0 };
    let at = |r: Result<Plan, PlanError>| match r {
        Err(PlanError::GoalInCollision { slack_m, at }) => {
            assert!(slack_m < 0.0);
            at
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(at(pl.plan(free, exact(in_bed))), GoalPose::Goal);
    assert_eq!(at(pl.plan(free, exact(in_bed).with_suffix(Suffix::BackUp(0.3)))), GoalPose::SuffixEnd);
    // Facing the wall at x 4.44: clear where it stands, 0.30 m nearer (where the back-up starts) not.
    let near_wall = Pose2 { x: 3.6, y: 1.6, yaw: 0.0 };
    assert!(pl.slack(near_wall) >= 0.0);
    assert_eq!(at(pl.plan(free, exact(near_wall).with_suffix(Suffix::BackUp(0.3)))), GoalPose::SuffixStart);
}
