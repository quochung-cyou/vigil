//! Walking: along a polyline at a given speed with a turn-rate limit
//! (`Walk`, the carers' walks), or a lattice plan's motion exactly
//! (`PoseWalk`, the residents' walks, gait.rs).

use vigil_nav::geom::{dist, wrap};

/// The fastest a walking person turns, rad/s: the peak turn rate of
/// nursing-home residents turning 180° (Dierick 2022, Sensors, PMC8950330,
/// "ωV1max (° s−1) | 82.0±19.0 | 92.9±23.4", fallers and non-fallers:
/// 1.43 and 1.62 rad/s). It bounds every turn; the residents plan and walk
/// at their mean rates (`gait::TURN_RAD_S`, `gait::TURN_HIGH_RISK_RAD_S`).
/// It also bounds how fast a carried walking aid sweeps round them
/// (world::v_carry).
pub const TURN_RATE_RAD_S: f32 = 1.6;

#[derive(Clone, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Walk {
    path: Vec<[f32; 2]>,
    seg: usize,
    pub pos: [f32; 2],
    pub yaw: f32,
    pub speed: f32,
    pub turn_rate: f32,
    pub travelled: f32,
}

impl Walk {
    pub fn new(path: Vec<[f32; 2]>, yaw: f32, speed: f32) -> Self {
        let pos = path[0];
        Walk {
            path,
            seg: 0,
            pos,
            yaw,
            speed,
            turn_rate: TURN_RATE_RAD_S,
            travelled: 0.0,
        }
    }

    pub fn done(&self) -> bool {
        self.seg + 1 >= self.path.len()
    }

    /// Where the walk ends.
    pub fn goal(&self) -> [f32; 2] {
        self.path[self.path.len() - 1]
    }

    /// Path length still to walk to the goal, m.
    pub fn remaining_m(&self) -> f32 {
        if self.done() {
            return 0.0;
        }
        let ahead = &self.path[self.seg + 1..];
        dist(self.pos, ahead[0]) + ahead.windows(2).map(|w| dist(w[0], w[1])).sum::<f32>()
    }

    /// Ends the walk where it is: the rest of its path is dropped, and it is
    /// done here (its goal is now where they stand).
    pub fn finish_here(&mut self) {
        self.path.truncate(self.seg + 1);
        self.path[self.seg] = self.pos;
    }

    /// Advance by dt seconds. Turning in place slows forward motion.
    pub fn step(&mut self, dt: f32) {
        if self.done() {
            return;
        }
        let tgt = self.path[self.seg + 1];
        let want = (tgt[1] - self.pos[1]).atan2(tgt[0] - self.pos[0]);
        let err = wrap(want - self.yaw);
        let max_turn = self.turn_rate * dt;
        self.yaw = wrap(self.yaw + err.clamp(-max_turn, max_turn));
        let along = self.speed * dt * err.cos().max(0.0);
        let d = dist(self.pos, tgt);
        if along >= d {
            self.pos = tgt;
            self.seg += 1;
            self.travelled += d;
        } else {
            self.pos = [
                self.pos[0] + (tgt[0] - self.pos[0]) / d * along,
                self.pos[1] + (tgt[1] - self.pos[1]) / d * along,
            ];
            self.travelled += along;
        }
    }
}

/// Walking a lattice plan (vigil-nav `lattice`, `gait::WalkPlanner`):
/// each segment's motion exactly as planned, x, y and yaw moving linearly
/// over it, at the walker's own rates (`gait::Rates::segment_s`). The motion
/// is the one the plan's swept check proved clear; only its timing is the
/// walker's.
#[derive(Clone, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct PoseWalk {
    segs: Vec<vigil_nav::lattice::Segment>,
    durs: Vec<f32>,
    seg: usize,
    /// Time into the current segment, s.
    t_in: f32,
    pub pos: [f32; 2],
    pub yaw: f32,
    /// How far the pelvis has travelled along the plan, m.
    pub travelled: f32,
}

impl PoseWalk {
    /// `segs` (end to end) at `rates`.
    pub fn new(segs: Vec<vigil_nav::lattice::Segment>, rates: &crate::gait::Rates) -> PoseWalk {
        assert!(!segs.is_empty(), "a walk with no motion");
        let durs = segs.iter().map(|s| rates.segment_s(s)).collect();
        let start = segs[0].from;
        PoseWalk { segs, durs, seg: 0, t_in: 0.0, pos: [start.x, start.y], yaw: start.yaw, travelled: 0.0 }
    }

    pub fn done(&self) -> bool {
        self.seg >= self.segs.len()
    }

    /// Where it ends.
    pub fn goal(&self) -> vigil_nav::Pose2 {
        self.segs[self.segs.len() - 1].to
    }

    /// The plan's segments.
    pub fn segments(&self) -> &[vigil_nav::lattice::Segment] {
        &self.segs
    }

    /// The whole walk's time at its rates, s.
    pub fn duration_s(&self) -> f32 {
        self.durs.iter().sum()
    }

    /// What is left of it, s.
    pub fn remaining_s(&self) -> f32 {
        if self.done() {
            return 0.0;
        }
        self.durs[self.seg] - self.t_in + self.durs[self.seg + 1..].iter().sum::<f32>()
    }

    /// The pelvis's travel still to come, m.
    pub fn remaining_m(&self) -> f32 {
        if self.done() {
            return 0.0;
        }
        let here = self.fraction();
        self.segs[self.seg].travel_m() * (1.0 - here) + self.segs[self.seg + 1..].iter().map(|s| s.travel_m()).sum::<f32>()
    }

    /// Ends the walk where it is: what is left is dropped.
    pub fn finish_here(&mut self) {
        let here = vigil_nav::Pose2 { x: self.pos[0], y: self.pos[1], yaw: self.yaw };
        self.segs.truncate(self.seg);
        self.durs.truncate(self.seg);
        self.segs.push(vigil_nav::lattice::Segment { kind: vigil_nav::lattice::SegKind::Rotate, from: here, to: here, turn_rad: 0.0, duration_s: 0.0 });
        self.durs.push(0.0);
        self.seg = self.segs.len();
        self.t_in = 0.0;
    }

    fn fraction(&self) -> f32 {
        let d = self.durs[self.seg];
        if d > 0.0 {
            (self.t_in / d).min(1.0)
        } else {
            1.0
        }
    }

    /// Advance by `dt` s, across segment ends as needed.
    pub fn step(&mut self, dt: f32) {
        let mut left = dt;
        while !self.done() && left > 0.0 {
            let (d, s) = (self.durs[self.seg], &self.segs[self.seg]);
            let rest = d - self.t_in;
            if left >= rest {
                self.travelled += s.travel_m() * (1.0 - self.fraction());
                left -= rest.max(0.0);
                self.seg += 1;
                self.t_in = 0.0;
                let end = s.to;
                (self.pos, self.yaw) = ([end.x, end.y], end.yaw);
            } else {
                let before = self.fraction();
                self.t_in += left;
                left = 0.0;
                let f = self.fraction();
                self.travelled += s.travel_m() * (f - before);
                let p = s.pose_at(f);
                (self.pos, self.yaw) = ([p.x, p.y], p.yaw);
            }
        }
        // Zero-length segments at the end are done at once.
        while !self.done() && self.durs[self.seg] <= 0.0 {
            let end = self.segs[self.seg].to;
            (self.pos, self.yaw) = ([end.x, end.y], end.yaw);
            self.seg += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plan walked at a person's rates: it begins at the plan's start,
    /// takes the rates' time, ends exactly on the plan's end, never moves
    /// the pelvis faster than the rates or turns it faster than the turn
    /// rate in a step, and is on the plan's motion at every step.
    #[test]
    fn a_pose_walk_follows_its_plan_at_the_walkers_rates() {
        use vigil_nav::lattice::{SegKind, Segment};
        use vigil_nav::Pose2;
        let p = |x: f32, y: f32, yaw: f32| Pose2 { x, y, yaw };
        let segs = vec![
            Segment { kind: SegKind::Rotate, from: p(1.0, 1.0, 0.0), to: p(1.0, 1.0, 1.0), turn_rad: 1.0, duration_s: 0.0 },
            Segment { kind: SegKind::Forward, from: p(1.0, 1.0, 1.0), to: p(1.3, 1.4, 1.0), turn_rad: 0.0, duration_s: 0.0 },
            Segment { kind: SegKind::StepTurn, from: p(1.3, 1.4, 1.0), to: p(1.3, 1.75, 1.1), turn_rad: 0.1, duration_s: 0.0 },
            Segment { kind: SegKind::Back, from: p(1.3, 1.75, 1.1), to: p(1.2, 1.5, 1.1), turn_rad: 0.0, duration_s: 0.0 },
        ];
        let rates = crate::gait::Rates::new(0.4, false);
        let mut w = PoseWalk::new(segs.clone(), &rates);
        let want = rates.duration_s(&segs);
        assert!((w.duration_s() - want).abs() < 1e-6 && (w.remaining_m() - 1.1193).abs() < 1e-3, "{} {}", w.duration_s(), w.remaining_m());
        let dt = 0.01;
        let (mut t, mut prev) = (0.0f32, (w.pos, w.yaw));
        while !w.done() {
            w.step(dt);
            t += dt;
            let moved = dist(prev.0, w.pos);
            assert!(moved <= rates.forward_m_s * dt + 1e-5 && wrap(w.yaw - prev.1).abs() <= rates.turn_rad_s * dt + 1e-5, "{t:.2} s: {moved} m");
            prev = (w.pos, w.yaw);
            assert!(t < 60.0);
        }
        assert!((t - want).abs() <= dt + 1e-4, "{t} against {want}");
        assert_eq!((w.pos, w.yaw), ([1.2, 1.5], 1.1));
        assert!((w.travelled - (0.5 + 0.35 + 0.1f32.hypot(0.25))).abs() < 1e-4, "{}", w.travelled);
        // Ended early: it is done where it stands.
        let mut e = PoseWalk::new(segs, &rates);
        for _ in 0..400 {
            e.step(dt);
        }
        let here = e.pos;
        e.finish_here();
        assert!(e.done() && e.remaining_m() == 0.0 && [e.goal().x, e.goal().y] == here);
    }

    #[test]
    fn walks_the_whole_path() {
        let mut w = Walk::new(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]], 0.0, 0.5);
        for _ in 0..2000 {
            w.step(0.01);
        }
        assert!(w.done());
        assert!(dist(w.pos, [1.0, 1.0]) < 1e-5);
        assert!((w.travelled - 2.0).abs() < 1e-3);
    }

    #[test]
    fn what_is_left_of_a_walk_and_ending_it_where_it_is() {
        let mut w = Walk::new(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]], 0.0, 0.5);
        assert!((w.remaining_m() - 2.0).abs() < 1e-6);
        for _ in 0..300 {
            w.step(0.01);
        }
        // On the second leg: what is left is the path less what was walked.
        assert!(w.pos[0] == 1.0 && w.pos[1] > 0.0, "{:?}", w.pos);
        assert!((w.remaining_m() - (2.0 - w.travelled)).abs() < 1e-4, "{} vs {}", w.remaining_m(), 2.0 - w.travelled);
        let here = w.pos;
        w.finish_here();
        assert!(w.done() && w.goal() == here && w.remaining_m() == 0.0);
        w.step(0.01);
        assert_eq!(w.pos, here, "a finished walk stays where it ended");
    }
}
