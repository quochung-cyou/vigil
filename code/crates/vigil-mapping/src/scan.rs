//! One LiDAR revolution as the RPLIDAR C1 driver delivers it: ranges in
//! whole millimetres (0 = no return), ray `i` at `angle0 + i·step`,
//! counter-clockwise, leaving the scanner at `origin_m` in the robot base
//! frame (the C1 sits `lidar_x` ahead of the base centre, vigil-hw design;
//! hardware/robot/vigil_robot.urdf `lidar_link`).

use crate::geom::Se2;

/// Shortest range the C1 returns, m (datasheet).
pub const C1_MIN_RANGE_M: f64 = 0.05;
/// A return whose point lies within this of the base centre is the robot
/// itself or a person leaning on it [D: base radius 0.23 m + 2 cm]. Taken
/// on the point's base-frame position, not on the range: the scanner sits
/// ahead of the centre, and a range limit would hide obstacles just in
/// front of the bumper.
pub const SELF_RADIUS_M: f64 = 0.25;
/// Longest range used for mapping, m: beyond 8 m the 0.72° step spreads rays
/// 10 cm apart, coarser than the map [D].
pub const MAX_RANGE_M: f64 = 8.0;

#[derive(Clone, Debug, PartialEq)]
pub struct LaserScan {
    pub ranges_mm: Vec<u16>,
    /// Angle of ray 0 in the robot frame, radians.
    pub angle0_rad: f64,
    /// Angle between rays, radians.
    pub step_rad: f64,
    /// Where the rays leave from: the scanner's position in the robot base
    /// frame, metres (`vigil_robot::lidar::mount_xy`).
    pub origin_m: [f64; 2],
}

impl LaserScan {
    /// One revolution as the C1 driver delivers it: a range per ray in
    /// metres (None: no return), ray `i` at `i·step_deg` counter-clockwise
    /// from the robot's +x. The driver's self-mask first (rays onto the
    /// robot's own neck tube are not the room, `vigil_robot::lidar::self_filter`),
    /// then whole millimetres, leaving the C1 at its mount
    /// (`vigil_robot::lidar::mount_xy`). The robot node and the mapping lab
    /// both build their scans here.
    pub fn from_driver(ranges_m: &[Option<f32>], step_deg: f32) -> LaserScan {
        let mut ranges = ranges_m.to_vec();
        vigil_robot::lidar::self_filter(&mut ranges, step_deg);
        let [mx, my] = vigil_robot::lidar::mount_xy();
        LaserScan {
            ranges_mm: ranges
                .iter()
                .map(|r| r.map_or(0, |m| (m as f64 * 1000.0).round().clamp(1.0, u16::MAX as f64) as u16))
                .collect(),
            angle0_rad: 0.0,
            step_rad: (step_deg as f64).to_radians(),
            origin_m: [mx as f64, my as f64],
        }
    }

    /// Valid returns as points in the robot frame, metres.
    pub fn points(&self) -> Vec<[f64; 2]> {
        let [ox, oy] = self.origin_m;
        self.rays()
            .map(|(a, r)| [ox + r * a.cos(), oy + r * a.sin()])
            .collect()
    }

    /// (angle, range m) of every valid return, from the scanner at `origin_m`:
    /// a C1 range, and a point outside `SELF_RADIUS_M` of the base centre.
    pub fn rays(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        self.indexed_rays().map(|(_, a, r)| (a, r))
    }

    /// As `rays`, with each return's ray index.
    fn indexed_rays(&self) -> impl Iterator<Item = (usize, f64, f64)> + '_ {
        let [ox, oy] = self.origin_m;
        self.ranges_mm.iter().enumerate().filter_map(move |(i, &mm)| {
            let r = mm as f64 / 1000.0;
            let a = self.angle0_rad + i as f64 * self.step_rad;
            let off_robot = (ox + r * a.cos()).hypot(oy + r * a.sin()) >= SELF_RADIUS_M;
            (mm != 0 && (C1_MIN_RANGE_M..=MAX_RANGE_M).contains(&r) && off_robot).then_some((i, a, r))
        })
    }

    /// Points thinned so neighbours are at least `spacing` metres apart
    /// (the matcher's input: near walls the C1 returns several points per
    /// map cell, which would over-weight them).
    pub fn thinned_points(&self, spacing: f64) -> Vec<[f64; 2]> {
        thin(self.points(), spacing)
    }

    /// The returns as points in the robot frame at the END of the revolution,
    /// each corrected for how the base moved while the scanner turned. A
    /// revolution takes 0.1 s; ray `i` of `n` was measured at the fraction
    /// `ray_fraction(i, n)` of it (0 at the start; the driver's timing,
    /// vigil_robot::lidar::ray_time_fraction). `start_in_end` is the base
    /// pose at the start of the revolution in the frame of its end (from
    /// odometry); each ray's base pose is interpolated between the two. With
    /// no motion this is `points`.
    pub fn deskewed_points(&self, start_in_end: Se2, ray_fraction: impl Fn(usize, usize) -> f64) -> Vec<[f64; 2]> {
        self.deskewed_rays(start_in_end, ray_fraction).into_iter().map(|(_, p)| p).collect()
    }

    /// As `deskewed_points`, each with where its ray left from: (scanner
    /// position at the ray's instant, return), both in the robot frame at the
    /// end of the revolution. The map integrates these (free space along the
    /// ray, occupied at its end).
    pub fn deskewed_rays(&self, start_in_end: Se2, ray_fraction: impl Fn(usize, usize) -> f64) -> Vec<([f64; 2], [f64; 2])> {
        let n = self.ranges_mm.len();
        let [ox, oy] = self.origin_m;
        let dth = crate::geom::wrap(-start_in_end.th);
        self.indexed_rays()
            .map(|(i, a, r)| {
                let s = ray_fraction(i, n).clamp(0.0, 1.0);
                // The base at the ray's instant, in the end frame.
                let pose = Se2::new(start_in_end.x * (1.0 - s), start_in_end.y * (1.0 - s), start_in_end.th + dth * s);
                (pose.apply(self.origin_m), pose.apply([ox + r * a.cos(), oy + r * a.sin()]))
            })
            .collect()
    }
}

/// When the C1 measured ray `i` of a revolution of `n`, as a fraction of the
/// revolution (0 = first): the driver's timing, vigil_robot::lidar.
pub fn c1_ray_fraction(i: usize, n: usize) -> f64 {
    vigil_robot::lidar::ray_time_fraction(i, n) as f64
}

/// Points thinned so consecutive ones are at least `spacing` metres apart.
pub fn thin(points: Vec<[f64; 2]>, spacing: f64) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::new();
    for p in points {
        if out.last().is_none_or(|q| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) >= spacing * spacing) {
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_skip_no_return_and_near_hits() {
        let s = LaserScan {
            ranges_mm: vec![1000, 0, 100, 2000],
            angle0_rad: 0.0,
            step_rad: core::f64::consts::FRAC_PI_2,
            origin_m: [0.0, 0.0],
        };
        let p = s.points();
        assert_eq!(p.len(), 2);
        assert!((p[0][0] - 1.0).abs() < 1e-12);
        assert!((p[1][1] + 2.0).abs() < 1e-9, "{p:?}");
        // From a scanner 0.135 m ahead of the centre the same rays land 0.135 m further forward.
        let ahead = LaserScan { origin_m: [0.135, 0.0], ..s };
        let q = ahead.points();
        assert!((q[0][0] - 1.135).abs() < 1e-12 && (q[1][0] - 0.135).abs() < 1e-9, "{q:?}");
    }

    /// The robot is filtered by where a return lands, not by its range: from
    /// the scanner 0.135 m ahead, a return 0.15 m straight ahead (0.285 m
    /// from the centre, just past the bumper) is kept; one 0.135 m straight
    /// back (the base centre, the neck tube) is dropped.
    #[test]
    fn the_robot_is_filtered_by_position_not_range() {
        let s = LaserScan {
            ranges_mm: vec![150, 0, 135, 0],
            angle0_rad: 0.0,
            step_rad: core::f64::consts::FRAC_PI_2,
            origin_m: [0.135, 0.0],
        };
        let p = s.points();
        assert_eq!(p.len(), 1, "{p:?}");
        assert!((p[0][0] - 0.285).abs() < 1e-9 && p[0][1].abs() < 1e-9, "{p:?}");
    }

    /// Without motion de-skewing changes nothing; a ray measured at the start
    /// of a revolution the base turned through moves with the turn.
    #[test]
    fn deskewing_follows_the_base_through_the_revolution() {
        let s = LaserScan { ranges_mm: vec![1000, 1000], angle0_rad: 0.0, step_rad: core::f64::consts::FRAC_PI_2, origin_m: [0.135, 0.0] };
        let still = s.deskewed_points(Se2::IDENTITY, |i, n| i as f64 / n as f64);
        assert_eq!(still, s.points());
        // Ray 0 at the start; the base then turned +0.1 rad, so at the end its
        // start pose is −0.1 rad: ray 0's point swings by −0.1 rad.
        let turned = s.deskewed_points(Se2::new(0.0, 0.0, -0.1), |i, _| if i == 0 { 0.0 } else { 1.0 });
        let p = Se2::new(0.0, 0.0, -0.1).apply([1.135, 0.0]);
        assert!((turned[0][0] - p[0]).abs() < 1e-12 && (turned[0][1] - p[1]).abs() < 1e-12, "{turned:?}");
        assert_eq!(turned[1], s.points()[1]);
    }
}
