//! Planar geometry helpers.

/// Robot pose on the floor plan: metres and radians (counter-clockwise from +x).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Pose2 {
    pub x: f32,
    pub y: f32,
    pub yaw: f32,
}

pub fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// Wrap an angle to (-pi, pi].
pub fn wrap(a: f32) -> f32 {
    let two_pi = 2.0 * core::f32::consts::PI;
    let mut x = (a + core::f32::consts::PI).rem_euclid(two_pi) - core::f32::consts::PI;
    if x <= -core::f32::consts::PI {
        x += two_pi;
    }
    x
}

/// Total length of a polyline.
pub fn path_length(p: &[[f32; 2]]) -> f32 {
    p.windows(2).map(|w| dist(w[0], w[1])).sum()
}

/// Even-odd point-in-polygon test (either winding; the polygon is closed
/// implicitly). A point exactly on an edge may fall either side; callers that
/// need the boundary use [`polygon_distance`].
pub fn point_in_polygon(p: [f32; 2], poly: &[[f32; 2]]) -> bool {
    let n = poly.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
    }
    inside
}

/// Distance from `p` to the segment `a`-`b`.
pub fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let len2 = d[0] * d[0] + d[1] * d[1];
    let t = if len2 > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len2).clamp(0.0, 1.0) } else { 0.0 };
    dist(p, [a[0] + t * d[0], a[1] + t * d[1]])
}

/// Distance from `p` to the polygon's area: 0 inside it (or on it), else the
/// distance to its nearest edge. Fewer than 3 points: the distance to the
/// points and the segments between them.
pub fn polygon_distance(poly: &[[f32; 2]], p: [f32; 2]) -> f32 {
    match poly.len() {
        0 => f32::INFINITY,
        1 => dist(p, poly[0]),
        n => {
            if n >= 3 && point_in_polygon(p, poly) {
                return 0.0;
            }
            (0..n).map(|i| segment_distance(p, poly[i], poly[(i + 1) % n])).fold(f32::INFINITY, f32::min)
        }
    }
}

/// Whether the segment `a`-`b` meets the closed box [lo, hi] (Liang-Barsky
/// clipping; a segment touching the box's boundary meets it).
pub fn segment_meets_box(a: [f32; 2], b: [f32; 2], lo: [f32; 2], hi: [f32; 2]) -> bool {
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for k in 0..2 {
        let d = b[k] - a[k];
        if d == 0.0 {
            if a[k] < lo[k] || a[k] > hi[k] {
                return false;
            }
            continue;
        }
        let (mut ta, mut tb) = ((lo[k] - a[k]) / d, (hi[k] - a[k]) / d);
        if ta > tb {
            core::mem::swap(&mut ta, &mut tb);
        }
        t0 = t0.max(ta);
        t1 = t1.min(tb);
        if t0 > t1 {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polygon_distance_is_zero_inside_and_the_edge_distance_outside() {
        let sq = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        assert_eq!(polygon_distance(&sq, [1.0, 1.0]), 0.0);
        assert!((polygon_distance(&sq, [3.0, 1.0]) - 1.0).abs() < 1e-6);
        assert!((polygon_distance(&sq, [3.0, 3.0]) - 2f32.sqrt()).abs() < 1e-6);
        // Clockwise gives the same.
        let cw: Vec<[f32; 2]> = sq.iter().rev().copied().collect();
        assert_eq!(polygon_distance(&cw, [1.0, 1.0]), 0.0);
        assert!((polygon_distance(&[[0.0, 0.0], [2.0, 0.0]], [1.0, 0.5]) - 0.5).abs() < 1e-6, "a segment");
    }

    #[test]
    fn a_segment_meets_a_box_it_crosses_or_touches_only() {
        let (lo, hi) = ([0.0, 0.0], [1.0, 1.0]);
        assert!(segment_meets_box([-1.0, 0.5], [2.0, 0.5], lo, hi), "crosses");
        assert!(segment_meets_box([0.2, 0.2], [0.3, 0.3], lo, hi), "inside");
        assert!(segment_meets_box([1.0, -1.0], [1.0, 2.0], lo, hi), "along an edge");
        assert!(segment_meets_box([-1.0, 2.0], [1.0, 0.0], lo, hi), "touching a corner");
        assert!(!segment_meets_box([-1.0, 2.0], [-0.01, 1.01], lo, hi), "stopping short of the corner");
        assert!(!segment_meets_box([1.5, 0.0], [3.0, 1.0], lo, hi));
    }

    #[test]
    fn wrap_stays_in_range() {
        for k in -20..20 {
            let a = k as f32 * 0.7;
            let w = wrap(a);
            assert!(w > -core::f32::consts::PI - 1e-6 && w <= core::f32::consts::PI + 1e-6);
            assert!(
                ((w - a) / (2.0 * core::f32::consts::PI)).round() * 2.0 * core::f32::consts::PI
                    - (w - a)
                    < 1e-4
            );
        }
    }
}
