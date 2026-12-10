//! The map's localisation surfaces (`vigil_contract::MapSurfaces`): what
//! the robot matches its scans against once the map is provisioned
//! (localize.rs).
//!
//! The occupancy grid cannot be the reference. Its 4 cm cells place every
//! surface 0–4 cm from where it is, depending on where the surface falls in
//! its cell, and those offsets do not cancel, so a localiser matching the
//! grid is about 1 cm off almost everywhere (vigil-mapping-lab
//! tests/parked_clutter.rs: median 0.97 cm over 132 poses, against 0.06 cm
//! on the true surfaces). The surfaces keep the LiDAR's own returns: every
//! keyframe's points at the keyframe's optimised pose, averaged per
//! `SURFACE_SPACING_M` cell (which also averages the C1's range noise), and
//! quantised to `SURFACE_QUANT_M`.

use crate::geom::Se2;
use std::collections::BTreeMap;
use vigil_contract::MapSurfaces;

/// Cell the returns are averaged over, metres [D: half the SLAM's 4 cm
/// point spacing, so a wall keeps a point every 2 cm along it].
pub const SURFACE_SPACING_M: f64 = 0.02;
/// Quantum of the stored coordinates, metres [D: a sixth of the C1's 30 mm
/// accuracy band; at 5 mm an i16 reaches ±163 m].
pub const SURFACE_QUANT_M: f64 = 0.005;

/// The surfaces of a map from its keyframes (pose in the map frame, points
/// in the robot frame at that pose).
pub fn from_keyframes(kfs: &[(Se2, &[[f64; 2]])]) -> MapSurfaces {
    let mut cells: BTreeMap<(i64, i64), ([f64; 2], u32)> = BTreeMap::new();
    for (pose, pts) in kfs {
        for p in pts.iter() {
            let w = pose.apply(*p);
            let key = ((w[0] / SURFACE_SPACING_M).floor() as i64, (w[1] / SURFACE_SPACING_M).floor() as i64);
            let e = cells.entry(key).or_insert(([0.0, 0.0], 0));
            e.0[0] += w[0];
            e.0[1] += w[1];
            e.1 += 1;
        }
    }
    let points: Vec<[f64; 2]> = cells.values().map(|(s, n)| [s[0] / *n as f64, s[1] / *n as f64]).collect();
    // The SLAM map spans ±16 m around the dock (SlamConfig::map_half_extent_m)
    // and the C1 reaches 8 m past it: always inside the ±163 m an i16 holds.
    MapSurfaces::encode(&points, SURFACE_SPACING_M as f32, SURFACE_QUANT_M as f32).expect("a SLAM map lies within ±163 m of its dock")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two keyframes seeing the same 2 m wall from different poses give one
    /// wall: every stored point within 3 mm of it (half a quantum plus
    /// rounding), one point per 2 cm row when the wall runs through the
    /// middle of a column of cells, at most two when it runs along a cell
    /// boundary (returns either side of it average into both columns).
    #[test]
    fn keyframes_of_one_wall_give_one_wall_of_points() {
        let a = Se2::IDENTITY;
        let b = Se2::new(0.5, 0.3, 0.2);
        for (x, rows_max) in [(2.01, 1), (2.0, 2)] {
            let wall: Vec<[f64; 2]> = (0..100).map(|i| [x, -1.0 + 0.01 + i as f64 * 0.02]).collect();
            let pts_a: Vec<[f64; 2]> = wall.iter().map(|w| a.inverse().apply(*w)).collect();
            let pts_b: Vec<[f64; 2]> = wall.iter().map(|w| b.inverse().apply(*w)).collect();
            let s = from_keyframes(&[(a, &pts_a), (b, &pts_b)]);
            assert!(s.count >= 100 && s.count <= 100 * rows_max, "x {x}: {} points", s.count);
            for p in s.decode().expect("decodes") {
                assert!((p[0] as f64 - x).abs() < 0.003, "x {x}: {p:?}");
            }
        }
    }
}
