//! Wheel odometry of the differential drive: the robot's dead reckoning
//! between LiDAR scans. Inputs are the distances each wheel rolled since the
//! last update (encoder counts × wheel circumference / counts per turn, from
//! the motor controllers).
//!
//! Geometry from hardware/robot/vigil_robot.urdf: wheels at y = ±0.20 m
//! (track 0.40 m), radius 0.08 m.

use crate::geom::Se2;

/// Distance between the wheel contact points, metres (URDF wheel joints at y = ±0.20 m).
pub const TRACK_M: f64 = 0.40;
/// Wheel radius, metres (URDF wheel cylinder radius 0.08 m; BOM wheel Ø 160 mm).
pub const WHEEL_RADIUS_M: f64 = 0.08;

/// Integrates wheel travel into a pose in the odometry frame.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct WheelOdometry {
    pub track_m: f64,
    pub pose: Se2,
    /// Total distance driven by the base centre, metres.
    pub distance_m: f64,
}

impl WheelOdometry {
    pub fn new(start: Se2) -> Self {
        WheelOdometry {
            track_m: TRACK_M,
            pose: start,
            distance_m: 0.0,
        }
    }

    /// Advance by the left and right wheel travel (metres, forward positive),
    /// midpoint integration of the unicycle.
    pub fn update(&mut self, d_left: f64, d_right: f64) {
        let d = 0.5 * (d_left + d_right);
        let dth = (d_right - d_left) / self.track_m;
        let mid = self.pose.th + 0.5 * dth;
        self.pose = Se2::new(self.pose.x + d * mid.cos(), self.pose.y + d * mid.sin(), self.pose.th + dth);
        self.distance_m += d.abs();
    }
}

/// Wheel travel for a base motion of `v` m/s and `omega` rad/s over `dt` s
/// (the inverse kinematics the motor controllers execute).
pub fn wheel_travel(v: f64, omega: f64, dt: f64, track_m: f64) -> (f64, f64) {
    ((v - 0.5 * omega * track_m) * dt, (v + 0.5 * omega * track_m) * dt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_and_turn_in_place() {
        let mut o = WheelOdometry::new(Se2::IDENTITY);
        for _ in 0..100 {
            let (l, r) = wheel_travel(0.5, 0.0, 0.02, TRACK_M);
            o.update(l, r);
        }
        assert!((o.pose.x - 1.0).abs() < 1e-9 && o.pose.y.abs() < 1e-9);
        let mut o = WheelOdometry::new(Se2::IDENTITY);
        for _ in 0..100 {
            let (l, r) = wheel_travel(0.0, core::f64::consts::FRAC_PI_2, 0.01, TRACK_M);
            o.update(l, r);
        }
        assert!((o.pose.th - core::f64::consts::FRAC_PI_2).abs() < 1e-9);
        assert!(o.pose.x.abs() < 1e-9 && o.pose.y.abs() < 1e-9);
    }
}
