//! Searches on the apartment's occupancy grid used by the floor plan:
//! clearance ladders, first feasible planned path, nearest reachable cell,
//! point in polygon.

use std::collections::VecDeque;
use vigil_nav::geom::dist;
use vigil_nav::{plan, smooth, Grid};

/// Point in a simple polygon (ray casting).
pub fn inside(poly: &[[f32; 2]], p: [f32; 2]) -> bool {
    let mut c = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if p[0] < x {
                c = !c;
            }
        }
    }
    c
}

/// Inflated maps for a ladder of clearance radii (metres), nominal first.
pub fn ladder(map: &Grid, clearances_m: &[f32]) -> Vec<(f32, Grid)> {
    clearances_m.iter().map(|&r| (r, map.inflated(r))).collect()
}

/// The path at the first clearance that has one, with that clearance. The
/// path is planned and smoothed as vigil-world plans walks (ends snapped to
/// free cells, first point exact). None if no clearance has a path.
pub fn first_path(
    maps: &[(f32, Grid)],
    from: [f32; 2],
    to: [f32; 2],
) -> Option<(Vec<[f32; 2]>, f32)> {
    maps.iter().find_map(|(r, map)| {
        let s = map.nearest_free(from)?;
        let g = map.nearest_free(to)?;
        let raw = plan(map, s, g)?;
        let mut p = smooth(map, &raw);
        p[0] = from;
        Some((p, *r))
    })
}

/// The free cell centre nearest `target` among the cells connected to `from`
/// (4-connected flood fill): the closest point to `target` one can walk to.
pub fn nearest_reachable(map: &Grid, from: [f32; 2], target: [f32; 2]) -> Option<[f32; 2]> {
    let start = map.cell_of(map.nearest_free(from)?)?;
    let idx = |c: (usize, usize)| c.1 * map.w + c.0;
    let mut seen = vec![false; map.w * map.h];
    seen[idx(start)] = true;
    let mut queue = VecDeque::from([start]);
    let mut best: Option<([f32; 2], f32)> = None;
    while let Some((x, y)) = queue.pop_front() {
        let p = map.centre_of((x, y));
        let d = dist(p, target);
        if best.is_none_or(|(_, bd)| d < bd) {
            best = Some((p, d));
        }
        for (dx, dy) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (x as isize + dx, y as isize + dy);
            if nx < 0 || ny < 0 || nx as usize >= map.w || ny as usize >= map.h {
                continue;
            }
            let c = (nx as usize, ny as usize);
            if !seen[idx(c)] && !map.occupied(c) {
                seen[idx(c)] = true;
                queue.push_back(c);
            }
        }
    }
    best.map(|(p, _)| p)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2 x 1 m grid split by a wall at x = 1 m.
    fn split_room() -> Grid {
        let mut g = Grid::new([0.0, 0.0], [2.0, 1.0], 0.05);
        g.fill_segment([1.0, 0.0], [1.0, 1.0], 0.1);
        g
    }

    #[test]
    fn nearest_reachable_stays_on_its_side_of_a_wall() {
        let g = split_room();
        let p = nearest_reachable(&g, [0.3, 0.5], [1.5, 0.5]).unwrap();
        assert!(p[0] < 1.0, "{p:?} is behind the wall");
        assert!(p[0] > 0.85, "{p:?} should be against the wall");
    }

    #[test]
    fn first_path_takes_the_first_clearance_that_fits() {
        let mut g = split_room();
        // A 0.3 m door through the whole wall thickness: a 0.2 m clearance
        // cannot pass, 0.1 m can.
        for x in 0..g.w {
            for y in 0..g.h {
                let p = g.centre_of((x, y));
                if (p[0] - 1.0).abs() < 0.15 && (0.35..0.65).contains(&p[1]) {
                    g.set((x, y), false);
                }
            }
        }
        let maps = ladder(&g, &[0.2, 0.1]);
        let (path, r) = first_path(&maps, [0.3, 0.5], [1.7, 0.5]).unwrap();
        assert_eq!(r, 0.1);
        assert_eq!(path[0], [0.3, 0.5]);
        assert!(first_path(&ladder(&g, &[0.2]), [0.3, 0.5], [1.7, 0.5]).is_none());
    }

    #[test]
    fn point_in_polygon() {
        let sq = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        assert!(inside(&sq, [0.5, 0.5]));
        assert!(!inside(&sq, [1.5, 0.5]));
    }
}
