//! Speed and separation monitoring from the robot's own LiDAR.
//!
//! A speed-dependent protective field, as on safety laser scanners: the robot
//! may only go as fast as lets it stop before the nearest thing ahead,
//!
//!   free distance d = v·t_react + v² / (2·a_brake)
//!   =>  v_max = -a·t + sqrt((a·t)² + 2·a·d),
//!
//! where d is the clearance ahead minus the shell radius and a margin. Near
//! known furniture the robot therefore slows to a crawl instead of stopping,
//! and a person stepping into its path is never touched (the risk measure an
//! ISO 13482 assessment asks for). Distances are from the robot centre.

/// Shell radius, metres (vigil-hw RobotDesign).
pub const SHELL_RADIUS_M: f32 = 0.23;
/// Gap kept between the shell and anything ahead at standstill [D]. Shell +
/// margin (0.26 m) stays inside the planner's 0.27 m inflation, so planned
/// paths past furniture remain drivable.
pub const MARGIN_M: f32 = 0.03;
/// Braking deceleration (docs/PLAN.md §5.4).
pub const BRAKE_DECEL_M_S2: f32 = 1.0;
/// Sense-to-brake reaction time (docs/PLAN.md §5.4).
pub const REACTION_S: f32 = 0.1;
/// Half-width of the forward sector watched, degrees [D].
pub const FORWARD_HALF_ANGLE_DEG: f32 = 30.0;

/// Nearest return within ±`half_angle_deg` of the heading, from the robot
/// centre. Every return counts: nothing in the room, the walking aid
/// included, can be left out (the robot handles no object; walker delivery
/// was descoped 2026-11-15). The scan was taken from `origin` on the base (x
/// forward, y left; `lidar::mount_xy()` for the C1): ray `i` leaves it at
/// `i·step_deg` counter-clockwise from the heading, and each hit is placed on
/// the base before the sector and the distance are taken from the centre.
/// Infinite if the sector is clear.
pub fn forward_clearance(ranges_m: &[Option<f32>], step_deg: f32, half_angle_deg: f32, origin: [f32; 2]) -> f32 {
    ranges_m
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let r = (*r)?;
            let a = (i as f32 * step_deg).to_radians();
            // The hit on the base, then its bearing and distance from the centre.
            let p = [origin[0] + r * a.cos(), origin[1] + r * a.sin()];
            (p[1].atan2(p[0]).to_degrees().abs() <= half_angle_deg).then(|| p[0].hypot(p[1]))
        })
        .fold(f32::INFINITY, f32::min)
}

/// The speed near obstacles at which a contact is absorbed by the bumper
/// band, m/s: vigil-hw `RobotDesign::contact_safe_speed_m_s()`, the speed the
/// usable bumper travel absorbs (brake deceleration and reaction time) times
/// the design margin (hardware/robot/SAFETY_CHECKS.md, vigil_safety_check;
/// 0.14 m/s). One source: not typed here again.
pub fn contact_safe_speed_m_s() -> f32 {
    vigil_hw::RobotDesign::DEFAULT.contact_safe_speed_m_s() as f32
}

/// Distance needed to stop from `v`: v·t_react + v²/(2·a_brake), m.
pub fn stopping_distance(v: f32) -> f32 {
    let v = v.max(0.0);
    v * REACTION_S + v * v / (2.0 * BRAKE_DECEL_M_S2)
}

/// The contact zone, m: anything closer than the robot needs to stop from
/// its top speed (vigil-hw `max_speed_room`; 0.24 m from 0.6 m/s) can be
/// touched, whatever speed the robot happens to be doing.
pub fn contact_zone_m() -> f32 {
    stopping_distance(vigil_hw::RobotDesign::DEFAULT.max_speed_room as f32)
}

/// The speed allowed with the nearest thing ahead at `clearance_m` (from the
/// robot centre; the nearest of LiDAR, depth camera and site map): never
/// faster than lets it stop before it (`max_safe_speed`), and with it inside
/// the contact zone, never faster than a contact the bumper absorbs.
pub fn speed_limit(clearance_m: f32) -> f32 {
    let v = max_safe_speed(clearance_m);
    let free = clearance_m - SHELL_RADIUS_M - MARGIN_M;
    if free < contact_zone_m() {
        v.min(contact_safe_speed_m_s())
    } else {
        v
    }
}

/// Highest forward speed that still stops before the nearest return ahead.
pub fn max_safe_speed(clearance_m: f32) -> f32 {
    let d = clearance_m - SHELL_RADIUS_M - MARGIN_M;
    if d <= 0.0 {
        return 0.0;
    }
    if !d.is_finite() {
        return f32::INFINITY;
    }
    let (a, t) = (BRAKE_DECEL_M_S2, REACTION_S);
    -a * t + ((a * t).powi(2) + 2.0 * a * d).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_forward_sector_counts() {
        let mut scan = vec![None; 500];
        scan[250] = Some(0.30); // directly behind
        scan[480] = Some(0.60); // 14.4° to the right
        let c = forward_clearance(&scan, 0.72, FORWARD_HALF_ANGLE_DEG, [0.0, 0.0]);
        assert!((c - 0.60).abs() < 1e-6);
    }

    /// The C1 sits `lidar_x` ahead of the centre: a wall 1 m ahead of the
    /// centre is 0.865 m from the scanner, and the clearance is from the centre.
    #[test]
    fn clearance_is_from_the_centre_whatever_the_scanner_offset() {
        let o = crate::lidar::mount_xy();
        let mut scan = vec![None; 500];
        // A wall at x = 1.0 (base frame), every ray within ±40° of the scanner's front.
        for (i, r) in scan.iter_mut().enumerate() {
            let a = (i as f32 * 0.72).to_radians();
            if a.cos() > 40f32.to_radians().cos() {
                *r = Some((1.0 - o[0]) / a.cos());
            }
        }
        let c = forward_clearance(&scan, 0.72, FORWARD_HALF_ANGLE_DEG, o);
        assert!((c - 1.0).abs() < 1e-4, "{c}");
        // Taken as if from the centre it would read the scanner range, 13.5 cm short.
        let wrong = forward_clearance(&scan, 0.72, FORWARD_HALF_ANGLE_DEG, [0.0, 0.0]);
        assert!((wrong - (1.0 - o[0])).abs() < 1e-4, "{wrong}");
    }

    /// The walking aid ahead counts like anything else (until the 2026-11-15
    /// descope, its returns were excluded while the robot docked to it and
    /// pushed it): at the standstill distance the robot may not move.
    #[test]
    fn the_walking_aid_ahead_counts_like_anything_else() {
        let mut scan = vec![None; 500];
        scan[0] = Some(SHELL_RADIUS_M + MARGIN_M); // the walking aid's leg ahead
        scan[5] = Some(1.40); // something beyond it
        let c = forward_clearance(&scan, 0.72, 30.0, [0.0, 0.0]);
        assert!((c - (SHELL_RADIUS_M + MARGIN_M)).abs() < 1e-6, "{c}");
        assert_eq!(speed_limit(c), 0.0);
    }

    #[test]
    fn allowed_speed_stops_within_the_free_distance() {
        assert_eq!(max_safe_speed(0.25), 0.0);
        assert!(max_safe_speed(f32::INFINITY).is_infinite());
        for c in [0.3f32, 0.5, 1.0, 2.0] {
            let v = max_safe_speed(c);
            let stop = v * REACTION_S + v * v / (2.0 * BRAKE_DECEL_M_S2);
            assert!(
                (stop - (c - SHELL_RADIUS_M - MARGIN_M)).abs() < 1e-5,
                "c {c}: v {v}, stop {stop}"
            );
        }
    }

    /// SAFETY_CHECKS.md: with something within the stopping distance at the
    /// current speed, the robot goes no faster than the bumper absorbs.
    #[test]
    fn near_obstacles_the_speed_is_contact_safe() {
        // The zone is the stopping distance from the top speed: 0.06 + 0.18 m.
        assert!((stopping_distance(0.6) - 0.24).abs() < 1e-6 && (contact_zone_m() - 0.24).abs() < 1e-6);
        // The cap is vigil-hw's (0.14 m/s, the figure ROBOT_SENSORS.md quotes).
        assert!((contact_safe_speed_m_s() - 0.14).abs() < 0.005, "{}", contact_safe_speed_m_s());
        // Open space: the full braking rule only.
        assert!(speed_limit(f32::INFINITY).is_infinite());
        // 0.5 m free: outside the zone.
        assert!((speed_limit(0.26 + 0.5) - max_safe_speed(0.76)).abs() < 1e-6);
        // Anything inside the zone, from 0.23 m down to 3 cm free: never above the
        // contact-safe speed, whatever the robot was doing (braking alone would allow
        // up to 0.6 m/s at the zone edge and 0.165 m/s at 3 cm).
        for free in [0.23f32, 0.2, 0.1, 0.03] {
            let v = speed_limit(0.26 + free);
            assert!(v <= contact_safe_speed_m_s() + 1e-6 && v <= max_safe_speed(0.26 + free) + 1e-6, "free {free}: {v}");
        }
    }
}
