//! Pure-pursuit path follower producing (v, omega) for a differential drive.

use crate::geom::{dist, wrap, Pose2};

#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct PursuitConfig {
    pub lookahead_m: f32,
    pub max_speed_m_s: f32,
    pub max_turn_rad_s: f32,
    /// Heading error above which the robot turns in place first.
    pub turn_in_place_rad: f32,
    /// Distance to the final point at which the goal counts as reached.
    pub goal_tolerance_m: f32,
    /// Speed is reduced linearly within this distance of the goal.
    pub slow_zone_m: f32,
}

impl Default for PursuitConfig {
    fn default() -> Self {
        PursuitConfig {
            lookahead_m: 0.35,
            max_speed_m_s: 0.6,
            max_turn_rad_s: 1.5,
            turn_in_place_rad: 1.0,
            goal_tolerance_m: 0.06,
            slow_zone_m: 0.5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct VelocityCommand {
    pub v: f32,
    pub omega: f32,
}

#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Pursuit {
    pub cfg: PursuitConfig,
    path: Vec<[f32; 2]>,
    seg: usize,
}

impl Pursuit {
    pub fn new(cfg: PursuitConfig, path: Vec<[f32; 2]>) -> Self {
        Pursuit { cfg, path, seg: 0 }
    }

    pub fn remaining_path(&self, pose: Pose2) -> Vec<[f32; 2]> {
        let mut v = vec![[pose.x, pose.y]];
        v.extend_from_slice(&self.path[(self.seg + 1).min(self.path.len())..]);
        v
    }

    pub fn goal(&self) -> Option<[f32; 2]> {
        self.path.last().copied()
    }

    pub fn reached(&self, pose: Pose2) -> bool {
        self.goal()
            .is_none_or(|g| dist([pose.x, pose.y], g) <= self.cfg.goal_tolerance_m)
    }

    /// Point at `lookahead` along the path ahead of the robot's projection.
    fn target(&mut self, p: [f32; 2]) -> [f32; 2] {
        // Advance the active segment while the robot has passed its end.
        while self.seg + 1 < self.path.len() - 1
            && dist(p, self.path[self.seg + 1]) < self.cfg.lookahead_m
        {
            self.seg += 1;
        }
        let mut remaining = self.cfg.lookahead_m;
        let mut from = p;
        for k in self.seg + 1..self.path.len() {
            let to = self.path[k];
            let d = dist(from, to);
            if d >= remaining {
                let t = remaining / d.max(1e-6);
                return [
                    from[0] + (to[0] - from[0]) * t,
                    from[1] + (to[1] - from[1]) * t,
                ];
            }
            remaining -= d;
            from = to;
        }
        *self.path.last().unwrap_or(&p)
    }

    pub fn command(&mut self, pose: Pose2) -> VelocityCommand {
        if self.path.len() < 2 || self.reached(pose) {
            return VelocityCommand::default();
        }
        let p = [pose.x, pose.y];
        let tgt = self.target(p);
        let alpha = wrap((tgt[1] - p[1]).atan2(tgt[0] - p[0]) - pose.yaw);
        let to_goal = dist(p, self.goal().unwrap_or(p));
        if alpha.abs() > self.cfg.turn_in_place_rad {
            return VelocityCommand {
                v: 0.0,
                omega: self.cfg.max_turn_rad_s.copysign(alpha),
            };
        }
        let l = dist(p, tgt).max(1e-3);
        let curvature = 2.0 * alpha.sin() / l;
        let slow = (to_goal / self.cfg.slow_zone_m).clamp(0.15, 1.0);
        let mut v = self.cfg.max_speed_m_s * slow;
        let mut omega = v * curvature;
        if omega.abs() > self.cfg.max_turn_rad_s {
            let k = self.cfg.max_turn_rad_s / omega.abs();
            v *= k;
            omega *= k;
        }
        VelocityCommand { v, omega }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Integrate an ideal unicycle with the controller: it must reach the goal.
    #[test]
    fn follows_an_l_shaped_path_to_the_goal() {
        let path = vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0]];
        let mut pp = Pursuit::new(PursuitConfig::default(), path);
        let mut pose = Pose2 {
            x: 0.0,
            y: 0.0,
            yaw: 0.0,
        };
        let dt = 0.02;
        for _ in 0..3000 {
            if pp.reached(pose) {
                break;
            }
            let c = pp.command(pose);
            pose.x += c.v * pose.yaw.cos() * dt;
            pose.y += c.v * pose.yaw.sin() * dt;
            pose.yaw = wrap(pose.yaw + c.omega * dt);
        }
        assert!(pp.reached(pose), "ended at {pose:?}");
    }
}
