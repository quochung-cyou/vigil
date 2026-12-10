//! Line-of-sight path shortening ("string pulling") over the occupancy grid.

use crate::grid::Grid;

/// Remove waypoints that can be skipped by a straight free line.
pub fn smooth(grid: &Grid, path: &[[f32; 2]]) -> Vec<[f32; 2]> {
    if path.len() <= 2 {
        return path.to_vec();
    }
    let mut out = vec![path[0]];
    let mut anchor = 0;
    while anchor < path.len() - 1 {
        let mut next = anchor + 1;
        for j in (anchor + 1..path.len()).rev() {
            if grid.line_free(path[anchor], path[j]) {
                next = j;
                break;
            }
        }
        out.push(path[next]);
        anchor = next;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::astar::plan;
    use crate::geom::path_length;

    #[test]
    fn smoothing_shortens_and_stays_free() {
        let mut g = Grid::new([0.0, 0.0], [4.0, 4.0], 0.05);
        g.fill_box([2.0, 1.5], [0.3, 3.0], 0.0);
        let raw = plan(&g, [0.5, 0.5], [3.5, 0.5]).unwrap();
        let s = smooth(&g, &raw);
        assert!(s.len() < raw.len());
        assert!(path_length(&s) <= path_length(&raw) + 1e-4);
        for w in s.windows(2) {
            assert!(g.line_free(w[0], w[1]));
        }
    }
}
