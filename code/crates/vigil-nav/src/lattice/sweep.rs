//! The exact swept check of a footprint's motion, turns in place included.
//!
//! A pose's slack is, over the footprint's parts and the obstacles, the
//! least gap less the part's margin: exact for discs, the separating-axis
//! separation for two rectangles (never more than the true distance, exact
//! in contact). Along a segment x, y and yaw move linearly, so no point of the
//! footprint moves farther than D = |translation| + rot_reach · |turn| over
//! the whole of it, and the true distance anywhere inside an interval is at
//! least min(slack at its ends) − D_interval / 2. If that is at least the
//! margin, the interval is clear; else it is bisected, until an interval's
//! D is under the resolution, which then counts as contact. So "clear" is a
//! proof; "blocked" may be conservative within the resolution.

use super::Segment;
use crate::footprint::{to_world, Footprint, PartShape};
use crate::geom::Pose2;
use crate::obstacles::Obstacles;
use crate::shape::{Disc, Rect, Shape};

/// The swept checker: the margin and resolution, and scratch space.
#[derive(Clone, Debug)]
pub struct Checker {
    pub margin_m: f32,
    pub resolution_m: f32,
    /// Slack evaluations so far.
    pub slack_evals: u64,
    stack: Vec<(f32, f32, f32, f32)>,
}

fn inflate(b: [f32; 4], d: f32) -> [f32; 4] {
    [b[0] - d, b[1] - d, b[2] + d, b[3] + d]
}

impl Checker {
    pub fn new(margin_m: f32, resolution_m: f32) -> Checker {
        Checker { margin_m, resolution_m, slack_evals: 0, stack: Vec::new() }
    }

    /// A lower bound on the footprint's slack at `pose`, m: exact (to the
    /// separating axes) where under `reach_m`; at or above it, "at least that".
    pub fn slack(&mut self, fp: &Footprint, obs: &Obstacles, pose: Pose2, reach_m: f32) -> f32 {
        self.slack_evals += 1;
        let broad = obs.clearance_lower_bound([pose.x, pose.y]) - fp.clear_reach();
        if broad >= reach_m {
            return broad;
        }
        broad.max(self.narrow(fp, obs, pose, reach_m))
    }

    fn narrow(&mut self, fp: &Footprint, obs: &Obstacles, pose: Pose2, reach_m: f32) -> f32 {
        let (s, c) = pose.yaw.sin_cos();
        let mut best = reach_m;
        for (part, &m) in fp.parts().iter().zip(fp.margins()) {
            // Only shapes nearer than the best so far matter; never shrink
            // the box (in overlap, a deeper one still meets the part's box).
            let lim = (best + m).max(0.0);
            match &part.shape {
                PartShape::Rect(r) => {
                    let w = Shape::Rect(Rect { c: to_world(pose, s, c, r.c), yaw: r.yaw + pose.yaw, half: r.half });
                    obs.for_each_near(inflate(w.aabb(), lim), |o| best = best.min(w.gap(o) - m));
                }
                PartShape::Disc(d) => {
                    let w = Shape::Disc(Disc { c: to_world(pose, s, c, d.c), r: d.r });
                    obs.for_each_near(inflate(w.aabb(), lim), |o| best = best.min(w.gap(o) - m));
                }
            }
        }
        best
    }

    /// The pose is clear.
    pub fn pose_clear(&mut self, fp: &Footprint, obs: &Obstacles, pose: Pose2) -> bool {
        self.slack(fp, obs, pose, self.margin_m + self.resolution_m) >= self.margin_m
    }

    /// The whole motion of `seg` is clear (a proof).
    pub fn segment_clear(&mut self, fp: &Footprint, obs: &Obstacles, seg: &Segment) -> bool {
        let reach = self.margin_m + 0.5 * lipschitz(fp, seg) + self.resolution_m;
        let l0 = self.slack(fp, obs, seg.from, reach);
        if l0 < self.margin_m {
            return false;
        }
        let l1 = self.slack(fp, obs, seg.to, reach);
        self.bisect(fp, obs, seg, l0, l1)
    }

    /// The motion of `seg` is clear, given lower bounds on the slack at its ends.
    pub(crate) fn bisect(&mut self, fp: &Footprint, obs: &Obstacles, seg: &Segment, l0: f32, l1: f32) -> bool {
        self.bisect_to(fp, obs, seg, [l0, l1], self.margin_m, self.resolution_m)
    }

    /// No point of the motion of `seg` has a slack under `m` (a proof),
    /// bisecting down to `res` of travel; given lower bounds on the slack at its ends.
    pub(crate) fn bisect_to(&mut self, fp: &Footprint, obs: &Obstacles, seg: &Segment, [l0, l1]: [f32; 2], m: f32, res: f32) -> bool {
        if l0 < m || l1 < m {
            return false;
        }
        let lip = lipschitz(fp, seg);
        if lip <= 0.0 {
            return true;
        }
        self.stack.clear();
        self.stack.push((0.0, 1.0, l0, l1));
        while let Some((a, b, la, lb)) = self.stack.pop() {
            let d = (b - a) * lip;
            if la.min(lb) - 0.5 * d >= m {
                continue;
            }
            if d <= res {
                return false;
            }
            let mid = 0.5 * (a + b);
            // Each half needs at most m + d/4 at the midpoint to clear at once.
            let lm = self.slack(fp, obs, seg.pose_at(mid), m + 0.25 * d + res);
            if lm < m {
                return false;
            }
            self.stack.push((mid, b, lm, lb));
            self.stack.push((a, mid, la, lm));
        }
        true
    }
}

/// No point of the footprint moves farther than this along `seg`, m.
pub(crate) fn lipschitz(fp: &Footprint, seg: &Segment) -> f32 {
    seg.travel_m() + fp.rot_reach() * seg.turn_rad.abs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::footprint::{Footprint, Part};
    use crate::geom::wrap;
    use crate::lattice::SegKind;
    use crate::obstacles::LatticeGrid;
    use crate::test_rng::Rng;

    /// The exact slack at `pose`, by brute force over every part and shape.
    fn exact_slack(fp: &Footprint, obs: &Obstacles, pose: Pose2) -> f32 {
        let parts = fp.at(pose);
        let mut best = f32::INFINITY;
        for o in obs.statics().iter().chain(obs.dynamic()) {
            for (p, m) in parts.iter().zip(fp.margins()) {
                best = best.min(crate::footprint::world_gap(p, o) - m);
            }
        }
        best
    }

    fn footprints() -> Vec<Footprint> {
        vec![
            // A resident with a walker.
            Footprint::new(vec![Part::disc([0.0, 0.0], 0.22, 0.0), Part::rect([0.40, 0.0], 0.0, [0.30, 0.275], 0.0)]).unwrap(),
            // Three parts, each with its own margin, one a disc off the origin.
            Footprint::new(vec![
                Part::disc([0.0, 0.0], 0.22, 0.0),
                Part::rect([0.40, 0.0], 0.0, [0.30, 0.275], 0.04),
                Part::disc([0.65, 0.25], 0.04, 0.01),
            ])
            .unwrap(),
            // The body alone: a disc about the origin (turning moves no point of it).
            Footprint::new(vec![Part::disc([0.0, 0.0], 0.22, 0.0)]).unwrap(),
        ]
    }

    fn scene(g: &mut Rng) -> Obstacles {
        let grid = LatticeGrid::covering([0.0, 0.0], [5.0, 4.0], 0.05);
        let mut shapes = Vec::new();
        for _ in 0..10 {
            shapes.push(Shape::Rect(Rect { c: [g.range(0.0, 5.0), g.range(0.0, 4.0)], yaw: g.range(-3.0, 3.0), half: [g.range(0.03, 0.7), g.range(0.03, 0.2)] }));
        }
        for _ in 0..4 {
            shapes.push(Shape::Disc(Disc { c: [g.range(0.0, 5.0), g.range(0.0, 4.0)], r: g.range(0.03, 0.3) }));
        }
        Obstacles::new(grid, shapes, 0.5, 1.5)
    }

    /// The swept check never says clear where a dense brute-force sweep
    /// (steps of at most 1e-4 m and 1e-4 rad) finds the slack below the
    /// margin; and it does say clear for most motions the brute force finds
    /// clear by more than the resolution.
    #[test]
    fn the_swept_check_is_never_clear_where_a_dense_sweep_finds_contact() {
        let mut g = Rng::new(21);
        let fps = footprints();
        let (mut clear, mut near, mut proven_near) = (0, 0, 0);
        for case in 0..600 {
            let obs = scene(&mut g);
            let fp = &fps[case % fps.len()];
            let margin = [1e-6, 0.04][case % 2];
            let mut ch = Checker::new(margin, 0.002);
            let from = Pose2 { x: g.range(0.8, 4.2), y: g.range(0.8, 3.2), yaw: g.range(-3.1, 3.1) };
            let (dx, dy, turn) = match case % 3 {
                0 => (0.0, 0.0, g.range(-1.6, 1.6)),
                1 => (g.range(-0.5, 0.5), g.range(-0.5, 0.5), 0.0),
                _ => (g.range(-0.4, 0.4), g.range(-0.4, 0.4), g.range(-0.3, 0.3)),
            };
            let to = Pose2 { x: from.x + dx, y: from.y + dy, yaw: wrap(from.yaw + turn) };
            let seg = Segment { kind: SegKind::StepTurn, from, to, turn_rad: turn, duration_s: 1.0 };
            let says = ch.segment_clear(fp, &obs, &seg);
            let n = ((dx.hypot(dy) / 1e-4).max(turn.abs() / 1e-4)).ceil().max(1.0) as usize;
            let brute = (0..=n).map(|i| exact_slack(fp, &obs, seg.pose_at(i as f32 / n as f32))).fold(f32::INFINITY, f32::min);
            if says {
                assert!(brute >= margin - 1e-5, "case {case}: clear, but the dense sweep finds slack {brute} under the margin {margin}");
                clear += 1;
            }
            // Clear by 5 mm, more than twice the resolution: it is proven.
            if brute >= margin + 0.005 {
                assert!(says, "case {case}: the dense sweep finds slack {brute}, {:.4} m over the margin, but the check is not clear", brute - margin);
            }
            if brute >= margin && brute < margin + 0.03 {
                near += 1;
                proven_near += usize::from(says);
            }
        }
        assert!(clear > 150, "only {clear} of 600 motions proven clear");
        assert!(near >= 8 && proven_near >= 4, "{near} motions within 3 cm of the margin, {proven_near} of them proven clear");
    }

    /// A turn in place sweeps the footprint's far corner: the end poses are
    /// clear but the turn is not, and the check says so.
    #[test]
    fn a_turn_in_place_that_only_its_middle_hits_is_blocked() {
        let fp = &footprints()[0];
        let grid = LatticeGrid::covering([0.0, 0.0], [3.0, 3.0], 0.05);
        // A post 0.70 m from the centre, at 45° to the left: the walker's
        // front corner (0.752 m out at 21.4°) passes it when turning from -30° to 120°.
        let post = Disc { c: [1.5 + 0.70 * core::f32::consts::FRAC_1_SQRT_2, 1.5 + 0.70 * core::f32::consts::FRAC_1_SQRT_2], r: 0.02 };
        let obs = Obstacles::new(grid, vec![Shape::Disc(post)], 0.5, 1.5);
        let mut ch = Checker::new(1e-6, 0.002);
        let a = Pose2 { x: 1.5, y: 1.5, yaw: (-30f32).to_radians() };
        let b = Pose2 { x: 1.5, y: 1.5, yaw: 120f32.to_radians() };
        assert!(ch.pose_clear(fp, &obs, a) && ch.pose_clear(fp, &obs, b));
        let turn = Segment { kind: SegKind::Rotate, from: a, to: b, turn_rad: 150f32.to_radians(), duration_s: 4.0 };
        assert!(!ch.segment_clear(fp, &obs, &turn));
        // The other way round, away from the post, is clear.
        let back = Segment { turn_rad: wrap(150f32.to_radians()) - core::f32::consts::TAU, ..turn };
        assert!(ch.segment_clear(fp, &obs, &back));
    }
}
