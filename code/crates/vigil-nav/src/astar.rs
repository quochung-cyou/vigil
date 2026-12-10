//! A* on the 8-connected occupancy grid with the octile heuristic.

use crate::grid::Grid;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

#[derive(Copy, Clone, PartialEq)]
struct Node {
    f: f32,
    idx: usize,
}

impl Eq for Node {}

impl Ord for Node {
    fn cmp(&self, o: &Self) -> Ordering {
        // Min-heap on f.
        o.f.partial_cmp(&self.f).unwrap_or(Ordering::Equal)
    }
}

impl PartialOrd for Node {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

fn octile(a: (usize, usize), b: (usize, usize)) -> f32 {
    let dx = (a.0 as f32 - b.0 as f32).abs();
    let dy = (a.1 as f32 - b.1 as f32).abs();
    dx.max(dy) + (core::f32::consts::SQRT_2 - 1.0) * dx.min(dy)
}

/// Shortest grid path from `start` to `goal` (world coordinates), as cell centres.
/// Returns None when either end is blocked or no path exists.
pub fn plan(grid: &Grid, start: [f32; 2], goal: [f32; 2]) -> Option<Vec<[f32; 2]>> {
    let s = grid.cell_of(start)?;
    let g = grid.cell_of(goal)?;
    if grid.occupied(s) || grid.occupied(g) {
        return None;
    }
    let n = grid.w * grid.h;
    let idx = |c: (usize, usize)| c.1 * grid.w + c.0;
    let mut cost = vec![f32::INFINITY; n];
    let mut parent = vec![usize::MAX; n];
    let mut closed = vec![false; n];
    let mut open = BinaryHeap::new();
    cost[idx(s)] = 0.0;
    open.push(Node {
        f: octile(s, g),
        idx: idx(s),
    });
    while let Some(Node { idx: i, .. }) = open.pop() {
        if closed[i] {
            continue;
        }
        closed[i] = true;
        let c = (i % grid.w, i / grid.w);
        if c == g {
            let mut out = vec![goal];
            let mut k = parent[i];
            while k != usize::MAX && k != idx(s) {
                out.push(grid.centre_of((k % grid.w, k / grid.w)));
                k = parent[k];
            }
            out.push(start);
            out.reverse();
            return Some(out);
        }
        for dy in -1isize..=1 {
            for dx in -1isize..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (nx, ny) = (c.0 as isize + dx, c.1 as isize + dy);
                if nx < 0 || ny < 0 || nx as usize >= grid.w || ny as usize >= grid.h {
                    continue;
                }
                let nc = (nx as usize, ny as usize);
                if grid.occupied(nc) {
                    continue;
                }
                // No corner cutting between two occupied orthogonal neighbours.
                if dx != 0
                    && dy != 0
                    && (grid.occupied(((c.0 as isize + dx) as usize, c.1))
                        || grid.occupied((c.0, (c.1 as isize + dy) as usize)))
                {
                    continue;
                }
                let step = if dx != 0 && dy != 0 {
                    core::f32::consts::SQRT_2
                } else {
                    1.0
                };
                let ni = idx(nc);
                let nc_cost = cost[i] + step;
                if nc_cost < cost[ni] {
                    cost[ni] = nc_cost;
                    parent[ni] = i;
                    open.push(Node {
                        f: nc_cost + octile(nc, g),
                        idx: ni,
                    });
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_around_a_wall_with_a_gap() {
        let mut g = Grid::new([0.0, 0.0], [4.0, 4.0], 0.05);
        // Wall at x = 2 with a door gap between y = 3.0 and 3.6.
        g.fill_segment([2.0, 0.0], [2.0, 3.0], 0.1);
        g.fill_segment([2.0, 3.6], [2.0, 4.0], 0.1);
        let p = plan(&g, [1.0, 0.5], [3.0, 0.5]).expect("path exists through the gap");
        assert!(
            p.iter().any(|q| q[1] > 3.0 && (q[0] - 2.0).abs() < 0.1),
            "path must pass the door"
        );
        for w in p.windows(2) {
            assert!(g.line_free(w[0], w[1]));
        }
    }

    #[test]
    fn no_path_when_sealed() {
        let mut g = Grid::new([0.0, 0.0], [4.0, 4.0], 0.05);
        g.fill_segment([2.0, 0.0], [2.0, 4.0], 0.1);
        assert!(plan(&g, [1.0, 0.5], [3.0, 0.5]).is_none());
    }
}
