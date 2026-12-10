//! A walking resident gives way to the apartment's robot (#79): they do not
//! walk into it, with or without their walking aid.
//!
//! - **Exact contact** [D]. What leads them is the walker's footprint when
//!   walking with it (`AID_SIZE`, centred `GRIP_OFFSET_M` ahead of the
//!   pelvis and turned with them), else their body, a disc of
//!   `BODY_RADIUS_M`. The robot is a disc of its base radius (vigil-hw).
//!   `gap_m` is the exact gap between the two (vigil-nav `shape`, through
//!   vigil-world `footprint`), negative when they overlap.
//! - A walk planned round the robot where it stands (the first plan while
//!   it is docked, design Q4, and every replan) is walked as planned: the
//!   lattice's swept check keeps the walker and the body off it all the way.
//! - Otherwise a step is not taken (`refused`) only if its next pose leaves
//!   the gap below 0 and smaller than now: they stop. Stepping away or
//!   sliding along is always allowed.
//! - Stopped with at most `ARRIVE_NEAR_M` [D] of the walk left, they plan
//!   the rest again round the robot at once (#145, design §5); farther out,
//!   after `REPLAN_S` [D]. A replan starts where they stand, a few
//!   millimetres into the robot if it drove into them (the planner's
//!   widen-only start escape). With no way round it they keep waiting and
//!   try again every `REPLAN_S`.
//!
//! The realism gap: at night a real resident may not see a dark robot and
//! may bump into it; the model stops at contact instead.

use crate::aid::grip_pose;
use vigil_nav::Pose2;
use vigil_world::footprint::aid_disc_gap;
use vigil_world::walk::PoseWalk;

/// A resident's body radius, m (vigil-world `gait::BODY_RADIUS_M`; the
/// people map's inflation, sim.rs).
pub const BODY_RADIUS_M: f32 = vigil_world::gait::BODY_RADIUS_M;
/// Stopped this long for the robot, a resident plans round it, s [D].
pub const REPLAN_S: f32 = 5.0;
/// Stopped for the robot with at most this much of the walk left, they plan
/// round it at once, m [D: about one short rollator step].
pub const ARRIVE_NEAR_M: f32 = 0.3;
/// A gap smaller than now by less than this is not smaller, m: f32 rounding,
/// so that sliding along the robot is never stopped.
const GAP_TOL_M: f32 = 1e-6;

fn robot_radius_m() -> f32 {
    vigil_hw::RobotDesign::DEFAULT.base_radius as f32
}

/// The gap between the walker at `w` (its footprint, `AID_SIZE`) and the
/// robot's base at `robot`, m: negative when they overlap.
pub fn walker_gap_m(w: Pose2, robot: [f32; 2]) -> f32 {
    aid_disc_gap(w, robot, robot_radius_m())
}

/// The gap between a resident's body (pelvis at `pelvis`) and the robot's
/// base at `robot`, m: negative when they overlap.
pub fn body_gap_m(pelvis: [f32; 2], robot: [f32; 2]) -> f32 {
    vigil_nav::shape::disc_gap(pelvis, BODY_RADIUS_M, robot, robot_radius_m())
}

/// The gap between what leads a resident at `pos` facing `yaw` (the walker
/// on their grips, `with_walker`; else their body) and the robot, m.
pub fn gap_m(pos: [f32; 2], yaw: f32, with_walker: bool, robot: [f32; 2]) -> f32 {
    if with_walker {
        walker_gap_m(grip_pose(pos, yaw), robot)
    } else {
        body_gap_m(pos, robot)
    }
}

/// The step from pose `now` to pose `next` ((pelvis, yaw)) is not taken
/// with the robot at `robot`: it would leave the gap below 0 and smaller than now.
pub fn refused(now: ([f32; 2], f32), next: ([f32; 2], f32), with_walker: bool, robot: Option<[f32; 2]>) -> bool {
    robot.is_some_and(|rb| {
        let then = gap_m(next.0, next.1, with_walker, rb);
        then < 0.0 && then < gap_m(now.0, now.1, with_walker, rb) - GAP_TOL_M
    })
}

/// One resident's giving way, across their walks.
#[derive(Clone, Debug, Default)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct GiveWay {
    stopped_since: Option<f32>,
    /// When the rest of the walk was last planned again round the robot.
    tried_at: Option<f32>,
}

impl GiveWay {
    /// Stopped for the robot now.
    pub fn stopped(&self) -> bool {
        self.stopped_since.is_some()
    }

    /// One step of `walk` at `t`, with the robot at `robot` (wing frame;
    /// None: none in reach of the walk), the walk planned round it where it
    /// stood at `planned_round` (if it was). The step taken; or not taken
    /// (they stop), and then, due (`ARRIVE_NEAR_M`, `REPLAN_S`), the rest
    /// planned again by `replan` from where they stand round the robot
    /// where it is (None: no way round it yet, they keep waiting). True when
    /// the walk was planned again.
    pub fn step(&mut self, walk: &mut PoseWalk, with_walker: bool, robot: Option<[f32; 2]>, planned_round: Option<[f32; 2]>, t: f32, dt: f32, replan: impl FnOnce(Pose2, [f32; 2]) -> Option<PoseWalk>) -> bool {
        let mut next = walk.clone();
        next.step(dt);
        let trusted = robot.is_some() && planned_round == robot;
        if trusted || !refused((walk.pos, walk.yaw), (next.pos, next.yaw), with_walker, robot) {
            (self.stopped_since, self.tried_at) = (None, None);
            *walk = next;
            return false;
        }
        let since = *self.stopped_since.get_or_insert(t);
        let due = match self.tried_at {
            None => walk.remaining_m() <= ARRIVE_NEAR_M || t - since >= REPLAN_S,
            Some(at) => t - at >= REPLAN_S,
        };
        let Some(rb) = robot.filter(|_| due) else { return false };
        self.tried_at = Some(t);
        match replan(Pose2 { x: walk.pos[0], y: walk.pos[1], yaw: walk.yaw }, rb) {
            Some(w) => {
                *walk = w;
                self.stopped_since = None;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f32::consts::{FRAC_PI_2, FRAC_PI_4};
    use vigil_contract::{Layout, Wall};
    use vigil_world::gait::{Rates, WalkGoal, WalkPlanner};
    use vigil_world::world::{AID_SIZE, GRIP_OFFSET_M};

    const HALF: [f32; 2] = [AID_SIZE[0] / 2.0, AID_SIZE[1] / 2.0];

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    /// A room `w` x `h` m inside its 0.12 m walls (their inner faces at 0
    /// and `w`, `h`), and boxes in it.
    fn room(w: f32, h: f32, boxes: &[[f32; 4]]) -> Layout {
        let wall = |id: &str, a: [f32; 2], b: [f32; 2]| Wall { id: id.into(), a, b, thickness_m: 0.12, height_m: 2.4, construction: None };
        let t = 0.06;
        let mut walls = vec![wall("s", [-t, -t], [w + t, -t]), wall("e", [w + t, -t], [w + t, h + t]), wall("n", [w + t, h + t], [-t, h + t]), wall("w", [-t, h + t], [-t, -t])];
        for (i, b) in boxes.iter().enumerate() {
            walls.push(Wall { id: format!("box-{i}"), a: [b[0], (b[1] + b[3]) / 2.0], b: [b[2], (b[1] + b[3]) / 2.0], thickness_m: b[3] - b[1], height_m: 2.4, construction: None });
        }
        Layout { name: "test".into(), ceiling_height_m: 2.4, rooms: vec![], walls, openings: vec![], furniture: vec![], zones: vec![] }
    }

    /// The walk from `a` to `b`, with the walker or not, round `robot` (if any).
    fn walk(pl: &mut WalkPlanner, a: Pose2, b: Pose2, with_walker: bool, robot: Option<[f32; 2]>) -> Option<PoseWalk> {
        let dynamic: Vec<_> = robot.map(vigil_world::gait::robot_disc).into_iter().collect();
        pl.plan(a, WalkGoal { pose: b, back_up: false }, with_walker, &dynamic).ok().map(|p| PoseWalk::new(p.segments, &Rates::new(0.3, false)))
    }

    /// The gaps to the robot's disc: the walker's footprint's exact distance
    /// (vigil-world `footprint`, tested there: head-on, oblique, at a corner,
    /// inside), and the body's, less the radii.
    #[test]
    fn the_gaps_to_the_robot_are_the_footprints_distances_less_the_radii() {
        let w = Pose2 { x: 1.0, y: 2.0, yaw: 0.0 };
        assert!(close(walker_gap_m(w, [2.0, 2.0]), 0.7 - robot_radius_m()));
        assert!(close(walker_gap_m(w, [2.0, 2.2]), 0.7 - robot_radius_m()), "oblique, still the front side");
        assert!(close(walker_gap_m(w, [1.6, 2.675]), 0.5 - robot_radius_m()), "off a corner");
        assert!(close(walker_gap_m(Pose2 { yaw: FRAC_PI_2, ..w }, [1.0, 3.0]), 0.7 - robot_radius_m()), "turned");
        assert!(close(walker_gap_m(w, [1.2, 2.1]), -0.1 - robot_radius_m()), "inside");
        assert!(close(gap_m([0.6, 2.0], 0.0, true, [2.0, 2.0]), 0.7 - robot_radius_m()), "held 0.4 m ahead");
        assert!(close(body_gap_m([0.0, 0.0], [1.0, 0.0]), 1.0 - BODY_RADIUS_M - robot_radius_m()));
    }

    /// The defect (#79): the walker's corner touches the robot while the
    /// walker's centre is still beyond 0.53 m (the old centre-distance
    /// contact), and the step that would take it in is not taken.
    #[test]
    fn a_step_bringing_the_walkers_corner_into_the_robot_is_refused() {
        let pos = [1.0, 2.0];
        let corner = [pos[0] + GRIP_OFFSET_M + HALF[0], pos[1] + HALF[1]];
        let reach = robot_radius_m() + 0.001;
        let robot = [corner[0] + reach * FRAC_PI_4.cos(), corner[1] + reach * FRAC_PI_4.sin()];
        assert!(gap_m(pos, 0.0, true, robot) > 0.0);
        let mut pl = WalkPlanner::new(&room(6.0, 4.0, &[]));
        let mut w = walk(&mut pl, Pose2 { x: pos[0], y: pos[1], yaw: 0.0 }, Pose2 { x: 5.0, y: 2.0, yaw: 0.0 }, true, None).unwrap();
        let mut ahead = w.clone();
        ahead.step(0.01);
        assert!(gap_m(ahead.pos, ahead.yaw, true, robot) < 0.0, "the step takes the corner in");
        let mut g = GiveWay::default();
        let replanned = g.step(&mut w, true, Some(robot), None, 0.0, 0.01, |_, _| panic!("not due yet"));
        assert!(g.stopped() && !replanned && w.pos == pos, "stopped at {:?}", w.pos);
    }

    /// Stepping away from the robot or sliding along it is never refused,
    /// even overlapping it (a robot that drove into them); stepping into it is.
    #[test]
    fn walking_away_or_sliding_along_is_never_refused() {
        // Facing south, the walker's long side 0.125 m from the robot's centre: 0.105 m into it.
        let (pos, yaw) = ([2.0, 2.0], -FRAC_PI_2);
        let robot = [2.0 + HALF[1] + 0.125, 1.6];
        assert!(gap_m(pos, yaw, true, robot) < -0.1);
        for k in 1..=100 {
            let d = 0.003 * k as f32;
            assert!(!refused((pos, yaw), ([pos[0], pos[1] - d], yaw), true, Some(robot)), "sliding {d:.3} m");
            assert!(!refused((pos, yaw), ([pos[0] - d, pos[1]], yaw), true, Some(robot)), "away {d:.3} m");
        }
        assert!(refused((pos, yaw), ([pos[0] + 0.003, pos[1]], yaw), true, Some(robot)), "into it");
        let robot = [2.0, 2.0 + BODY_RADIUS_M + robot_radius_m() - 0.05];
        assert!(!refused((pos, 0.0), ([2.0, 1.997], 0.0), false, Some(robot)));
    }

    /// Stopped short of a robot in the way, they wait `REPLAN_S`, plan round
    /// it from where they stand and walk on; the walker never comes into
    /// it. Stopped by it near the walk's end (turning on the spot to face
    /// north, the walker's corner would sweep into a robot 0.95 m off at
    /// 45°, clear of the walker before and after the turn), they plan round
    /// it at once.
    #[test]
    fn a_resident_stops_short_of_the_robot_then_walks_round_it() {
        let mut pl = WalkPlanner::new(&room(6.0, 4.0, &[]));
        let a = Pose2 { x: 1.0, y: 2.0, yaw: 0.0 };
        let off = 0.95 * FRAC_PI_4.cos();
        for (b, robot, near_end) in [(Pose2 { x: 5.0, y: 2.0, yaw: 0.0 }, [3.0, 2.0], false), (Pose2 { x: 5.0, y: 2.0, yaw: FRAC_PI_2 }, [5.0 + off, 2.0 + off], true)] {
            let mut w = walk(&mut pl, a, b, true, None).unwrap();
            let mut g = GiveWay::default();
            let (dt, mut t, mut closest) = (0.01, 0.0f32, f32::INFINITY);
            let (mut stopped, mut replanned, mut round) = (None, None, None);
            while !w.done() && t < 120.0 {
                let left = w.remaining_m();
                let r = g.step(&mut w, true, Some(robot), round, t, dt, |from, rb| walk(&mut pl, from, b, true, Some(rb)));
                if g.stopped() || r {
                    stopped.get_or_insert((t, left));
                }
                if r {
                    replanned.get_or_insert(t);
                    round = Some(robot);
                }
                closest = closest.min(gap_m(w.pos, w.yaw, true, robot));
                t += dt;
            }
            assert!(w.done(), "reached the goal round the robot by {t:.1} s");
            assert!(closest >= -1e-5, "the walker came {:.4} m into the robot", -closest);
            let ((stop, left), at) = (stopped.expect("stopped by the robot"), replanned.expect("planned round it"));
            assert_eq!(left <= ARRIVE_NEAR_M, near_end, "stopped with {left:.3} m left");
            if near_end {
                assert_eq!(at, stop, "near the end it plans round at once");
            } else {
                assert!(at - stop >= REPLAN_S - 1e-3, "it planned round after {:.2} s", at - stop);
            }
        }
    }

    /// With no way round the robot they wait, trying again every
    /// `REPLAN_S`; once it is gone they walk on.
    #[test]
    fn with_no_route_round_the_robot_they_wait() {
        // A 0.9 m corridor the robot fills: its 0.46 m base leaves 0.22 m each side.
        let mut pl = WalkPlanner::new(&room(6.0, 0.9, &[]));
        let (a, b) = (Pose2 { x: 1.0, y: 0.45, yaw: 0.0 }, Pose2 { x: 5.0, y: 0.45, yaw: 0.0 });
        let robot = [3.0, 0.45];
        let mut w = walk(&mut pl, a, b, false, None).unwrap();
        let mut g = GiveWay::default();
        let mut tries = 0;
        for k in 0..6000 {
            g.step(&mut w, false, Some(robot), None, k as f32 * 0.01, 0.01, |from, rb| {
                tries += 1;
                walk(&mut pl, from, b, false, Some(rb))
            });
        }
        assert!(!w.done() && g.stopped(), "still waiting at {:?}", w.pos);
        assert!(body_gap_m(w.pos, robot) >= -1e-5);
        assert!((10..=12).contains(&tries), "{tries} tries in 60 s");
        for k in 6000..12000 {
            g.step(&mut w, false, None, None, k as f32 * 0.01, 0.01, |_, _| unreachable!("no robot"));
        }
        assert!(w.done());
    }

    #[test]
    fn walking_away_from_the_robot_is_never_stopped() {
        let mut pl = WalkPlanner::new(&room(6.0, 4.0, &[]));
        let mut w = walk(&mut pl, Pose2 { x: 3.3, y: 2.0, yaw: 0.0 }, Pose2 { x: 5.0, y: 2.0, yaw: 0.0 }, false, None).unwrap();
        let mut g = GiveWay::default();
        for k in 0..300 {
            g.step(&mut w, false, Some([3.0, 2.0]), None, k as f32 * 0.01, 0.01, |_, _| unreachable!("never stopped"));
        }
        assert!(!g.stopped() && w.pos[0] > 3.5);
    }
}
