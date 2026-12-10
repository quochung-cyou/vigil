//! The robot's RPLIDAR C1 as the product sees it: the scan timing, where the
//! scanner sits on the robot, and the robot's own body in the scan plane.
//!
//! - Scan rate 10 Hz typical, 500 rays at 0.72° [DS: C1 datasheet]. The
//!   core turns clockwise (datasheet "Coordinate System Definition"); the
//!   driver hands rays over counter-clockwise from the robot's forward axis
//!   (contract `RobotState.lidar`), so CCW ray i was measured at fraction
//!   ((N − i) mod N) / N of the rotation that ends when the scan arrives.
//! - The C1 sits `lidar_x` ahead of the base centre, its laser plane at
//!   `lidar_height` (vigil-hw design, HARDWARE layout), and looks out through
//!   the dome's full 360° window. Ranges are from the scanner, bearings CCW
//!   from the robot's forward axis at the scanner.
//! - The only part of the robot in the scan plane is the neck's fixed tube at
//!   the base centre: it hides a rear sector of ±asin(neck radius / lidar_x)
//!   about 180° (vigil-hw `layout::lidar_blind_sector_deg`, 25.7° wide) and
//!   returns at ≈ lidar_x − neck radius. The driver drops those rays
//!   (`self_filter`); the sector is far outside the ±30° protective field
//!   (`separation::FORWARD_HALF_ANGLE_DEG`).

use vigil_hw::RobotDesign;

/// Scan (rotation) rate, Hz [DS: 10 Hz typical].
pub const SCAN_RATE_HZ: f32 = 10.0;

/// The scanner's position on the base (x forward, y left), m: the origin of
/// every range.
pub fn mount_xy() -> [f32; 2] {
    [RobotDesign::DEFAULT.lidar_x as f32, 0.0]
}

/// The rear sector the neck tube hides: (centre, full width), degrees CCW
/// from the forward axis, measured at the scanner (vigil-hw layout).
pub fn blind_sector_deg() -> (f32, f32) {
    let (c, w) = vigil_hw::layout::lidar_blind_sector_deg(&RobotDesign::DEFAULT);
    (c as f32, w as f32)
}

/// Does a ray at `bearing_deg` (CCW from the front, at the scanner) look at the neck tube?
pub fn in_blind_sector(bearing_deg: f32) -> bool {
    let (c, w) = blind_sector_deg();
    let d = (bearing_deg - c + 540.0).rem_euclid(360.0) - 180.0;
    d.abs() <= w / 2.0
}

/// Distance from the scanner to the neck tube along `bearing_deg`, m, if the
/// ray hits it (a circle of the neck radius about the base centre).
pub fn neck_range_m(bearing_deg: f32) -> Option<f32> {
    let d = RobotDesign::DEFAULT;
    let (ox, r) = (d.lidar_x, d.neck_radius);
    let c = (bearing_deg as f64).to_radians().cos();
    // Ray o + t·(cos, sin) against |p| = r with o = (ox, 0): t² + 2·ox·cos·t + ox² − r² = 0.
    let b = ox * c;
    let disc = b * b - (ox * ox - r * r);
    if disc < 0.0 {
        return None;
    }
    let t = -b - disc.sqrt();
    (t > 0.0).then_some(t as f32)
}

/// Fraction of the rotation at which CCW ray `i` of `n` was measured (0 = first).
pub fn ray_time_fraction(i: usize, n: usize) -> f32 {
    ((n - i % n) % n) as f32 / n as f32
}

/// Drop the rays that look at the robot's own neck tube (the driver's self-mask).
pub fn self_filter(ranges: &mut [Option<f32>], step_deg: f32) {
    for (i, r) in ranges.iter_mut().enumerate() {
        if in_blind_sector(i as f32 * step_deg) {
            *r = None;
        }
    }
}

/// A 2D C1 scan for the mission's tests: rays against boxes and discs.
#[cfg(test)]
pub(crate) mod testing {
    /// Distance along the ray from `o` in direction `d` to a box (centre,
    /// [x, y] size, yaw), if it hits the box from outside.
    pub fn ray_box(o: [f32; 2], d: [f32; 2], (c, size, yaw): ([f32; 2], [f32; 2], f32)) -> Option<f32> {
        let (s, co) = yaw.sin_cos();
        // The ray in the box frame.
        let o = [o[0] - c[0], o[1] - c[1]];
        let ol = [co * o[0] + s * o[1], -s * o[0] + co * o[1]];
        let dl = [co * d[0] + s * d[1], -s * d[0] + co * d[1]];
        let (mut t0, mut t1) = (0.0f32, f32::INFINITY);
        for k in 0..2 {
            let h = size[k] / 2.0;
            if dl[k].abs() < 1e-9 {
                if ol[k].abs() > h {
                    return None;
                }
                continue;
            }
            let (a0, a1) = ((-h - ol[k]) / dl[k], (h - ol[k]) / dl[k]);
            t0 = t0.max(a0.min(a1));
            t1 = t1.min(a0.max(a1));
        }
        (t0 <= t1 && t0 > 0.0).then_some(t0)
    }

    /// Distance along the ray from `o` in direction `d` to a disc (centre, radius).
    pub fn ray_disc(o: [f32; 2], d: [f32; 2], (c, r): ([f32; 2], f32)) -> Option<f32> {
        let o = [o[0] - c[0], o[1] - c[1]];
        let b = o[0] * d[0] + o[1] * d[1];
        let disc = b * b - (o[0] * o[0] + o[1] * o[1] - r * r);
        let t = -b - disc.max(0.0).sqrt();
        (disc >= 0.0 && t > 0.0).then_some(t)
    }

    /// A 2D C1 scan from `scanner` (rays at i·step from `heading`) against
    /// axis-aligned-in-their-frame boxes (centre, [x, y] size, yaw) and
    /// discs (centre, radius), with the range rounded to `noise_mm` steps
    /// alternating in sign (a deterministic stand-in for the C1's noise).
    pub fn scan(
        scanner: [f32; 2],
        heading: f32,
        step_deg: f32,
        boxes: &[([f32; 2], [f32; 2], f32)],
        discs: &[([f32; 2], f32)],
        noise_mm: f32,
    ) -> Vec<Option<f32>> {
        let n = (360.0 / step_deg).round() as usize;
        (0..n)
            .map(|i| {
                let a = heading + (i as f32 * step_deg).to_radians();
                let d = [a.cos(), a.sin()];
                let best = boxes
                    .iter()
                    .filter_map(|b| ray_box(scanner, d, *b))
                    .chain(discs.iter().filter_map(|c| ray_disc(scanner, d, *c)))
                    .fold(f32::INFINITY, f32::min);
                best.is_finite().then(|| {
                    let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
                    best + sign * noise_mm / 1000.0
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mask is the neck tube's shadow as HARDWARE's layout gives it: 25.7°
    /// wide about the rear, the tube itself 0.105 m behind the scanner, and
    /// nowhere near the protective field.
    #[test]
    fn the_neck_tube_shadow_is_the_layouts_blind_sector() {
        let d = RobotDesign::DEFAULT;
        let (c, w) = blind_sector_deg();
        assert!((c - 180.0).abs() < 1e-6 && (w - 25.7).abs() < 0.05, "{c} {w}");
        let half = (d.neck_radius / d.lidar_x).asin().to_degrees() as f32;
        assert!((w / 2.0 - half).abs() < 1e-4);
        assert!((neck_range_m(180.0).unwrap() as f64 - (d.lidar_x - d.neck_radius)).abs() < 1e-6);
        // The tube's silhouette edges are exactly the sector's edges.
        assert!(neck_range_m(180.0 - half + 0.05).is_some() && neck_range_m(180.0 - half - 0.05).is_none());
        for b in [-30.0f32, 0.0, 30.0, 150.0, 210.0] {
            assert!(!in_blind_sector(b) && neck_range_m(b).is_none(), "{b}");
        }
        // 500 rays at 0.72°: the 25.7° sector masks 35 rays.
        let mut scan = vec![Some(2.0f32); 500];
        self_filter(&mut scan, 0.72);
        assert_eq!(scan.iter().filter(|r| r.is_none()).count(), 35);
        assert!((mount_xy()[0] as f64 - d.lidar_x).abs() < 1e-6);
    }

    #[test]
    fn clockwise_core_measures_ccw_rays_backwards() {
        assert_eq!(ray_time_fraction(0, 500), 0.0);
        assert!((ray_time_fraction(1, 500) - 499.0 / 500.0).abs() < 1e-6);
        assert!((ray_time_fraction(250, 500) - 0.5).abs() < 1e-6);
    }
}
