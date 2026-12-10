//! Occupancy grid with obstacle rasterisation and robot-radius inflation.

/// Square-cell occupancy grid. `true` = occupied.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Grid {
    pub origin: [f32; 2],
    pub res: f32,
    pub w: usize,
    pub h: usize,
    occ: Vec<bool>,
}

impl Grid {
    /// Empty grid covering [min, max] at `res` metres per cell.
    pub fn new(min: [f32; 2], max: [f32; 2], res: f32) -> Self {
        let w = ((max[0] - min[0]) / res).ceil() as usize;
        let h = ((max[1] - min[1]) / res).ceil() as usize;
        Grid {
            origin: min,
            res,
            w,
            h,
            occ: vec![false; w * h],
        }
    }

    pub fn cell_of(&self, p: [f32; 2]) -> Option<(usize, usize)> {
        let cx = ((p[0] - self.origin[0]) / self.res).floor();
        let cy = ((p[1] - self.origin[1]) / self.res).floor();
        if cx < 0.0 || cy < 0.0 || cx as usize >= self.w || cy as usize >= self.h {
            None
        } else {
            Some((cx as usize, cy as usize))
        }
    }

    pub fn centre_of(&self, c: (usize, usize)) -> [f32; 2] {
        [
            self.origin[0] + (c.0 as f32 + 0.5) * self.res,
            self.origin[1] + (c.1 as f32 + 0.5) * self.res,
        ]
    }

    pub fn occupied(&self, c: (usize, usize)) -> bool {
        self.occ[c.1 * self.w + c.0]
    }

    pub fn set(&mut self, c: (usize, usize), v: bool) {
        self.occ[c.1 * self.w + c.0] = v;
    }

    /// Free and inside the grid.
    pub fn free_at(&self, p: [f32; 2]) -> bool {
        self.cell_of(p).is_some_and(|c| !self.occupied(c))
    }

    /// Mark a rotated rectangle (centre, [width x, depth y], yaw) as occupied.
    pub fn fill_box(&mut self, centre: [f32; 2], size: [f32; 2], yaw: f32) {
        let (s, c) = yaw.sin_cos();
        let (hx, hy) = (size[0] / 2.0, size[1] / 2.0);
        let r = (hx * hx + hy * hy).sqrt();
        self.for_cells_near(centre, r, |g, cell| {
            let p = g.centre_of(cell);
            let (dx, dy) = (p[0] - centre[0], p[1] - centre[1]);
            let (lx, ly) = (c * dx + s * dy, -s * dx + c * dy);
            if lx.abs() <= hx && ly.abs() <= hy {
                g.set(cell, true);
            }
        });
    }

    /// A grid of the same origin, resolution and size, every cell free.
    pub fn empty_like(&self) -> Grid {
        Grid {
            origin: self.origin,
            res: self.res,
            w: self.w,
            h: self.h,
            occ: vec![false; self.w * self.h],
        }
    }

    /// Mark every cell occupied in `other` as occupied here. The two must be
    /// the same grid (origin, resolution, size); a different one is a caller
    /// error.
    pub fn union(&mut self, other: &Grid) {
        assert!(
            (self.origin, self.res, self.w, self.h) == (other.origin, other.res, other.w, other.h),
            "union of grids of different shape: {:?} {} {}x{} and {:?} {} {}x{}",
            self.origin,
            self.res,
            self.w,
            self.h,
            other.origin,
            other.res,
            other.w,
            other.h
        );
        for (a, b) in self.occ.iter_mut().zip(&other.occ) {
            *a |= *b;
        }
    }

    /// Mark as occupied every cell whose closed square meets the polygon
    /// `poly` (its area or its boundary), not only the cells whose centre is
    /// inside (`fill_box`'s rule): a strip narrower than a cell still marks
    /// the cells it crosses. Fewer than 3 points mark the cells their points
    /// and segments touch. Non-finite points mark nothing (there is no place
    /// to mark); callers validate their polygons first.
    pub fn fill_polygon_touching(&mut self, poly: &[[f32; 2]]) {
        if poly.is_empty() || poly.iter().flatten().any(|v| !v.is_finite()) {
            return;
        }
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in poly {
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }
        // Candidate cells: the bounding box's, one more below so that a point on
        // a cell's lower boundary also reaches the cell beneath it.
        let index = |v: f32, o: f32, n: usize| -> isize { (((v - o) / self.res).floor() as isize).clamp(-1, n as isize) };
        let (x0, x1) = (index(lo[0], self.origin[0], self.w) - 1, index(hi[0], self.origin[0], self.w));
        let (y0, y1) = (index(lo[1], self.origin[1], self.h) - 1, index(hi[1], self.origin[1], self.h));
        let n = poly.len();
        for y in y0.max(0)..=y1.min(self.h as isize - 1) {
            for x in x0.max(0)..=x1.min(self.w as isize - 1) {
                let c = (x as usize, y as usize);
                let cell_lo = [self.origin[0] + x as f32 * self.res, self.origin[1] + y as f32 * self.res];
                let cell_hi = [cell_lo[0] + self.res, cell_lo[1] + self.res];
                let edge = (0..n).any(|i| crate::geom::segment_meets_box(poly[i], poly[(i + 1) % n], cell_lo, cell_hi));
                if edge || (n >= 3 && crate::geom::point_in_polygon(self.centre_of(c), poly)) {
                    self.set(c, true);
                }
            }
        }
    }

    /// Mark a thick segment (a wall) as occupied.
    pub fn fill_segment(&mut self, a: [f32; 2], b: [f32; 2], thickness: f32) {
        let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let len = crate::geom::dist(a, b);
        let yaw = (b[1] - a[1]).atan2(b[0] - a[0]);
        self.fill_box(mid, [len, thickness], yaw);
    }

    /// New grid where every cell within `radius` of an obstacle is occupied
    /// (configuration space of a round robot).
    pub fn inflated(&self, radius: f32) -> Grid {
        let mut out = self.clone();
        let k = (radius / self.res).ceil() as isize;
        for y in 0..self.h {
            for x in 0..self.w {
                if !self.occupied((x, y)) {
                    continue;
                }
                for dy in -k..=k {
                    for dx in -k..=k {
                        if ((dx * dx + dy * dy) as f32).sqrt() * self.res > radius {
                            continue;
                        }
                        let (nx, ny) = (x as isize + dx, y as isize + dy);
                        if nx >= 0 && ny >= 0 && (nx as usize) < self.w && (ny as usize) < self.h {
                            out.set((nx as usize, ny as usize), true);
                        }
                    }
                }
            }
        }
        out
    }

    /// Straight line between two points crosses only free cells.
    pub fn line_free(&self, a: [f32; 2], b: [f32; 2]) -> bool {
        let n = (crate::geom::dist(a, b) / (self.res * 0.5)).ceil().max(1.0) as usize;
        (0..=n).all(|i| {
            let t = i as f32 / n as f32;
            self.free_at([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t])
        })
    }

    /// Nearest free cell centre to `p` (breadth-first over the grid), for goals inside obstacles.
    pub fn nearest_free(&self, p: [f32; 2]) -> Option<[f32; 2]> {
        let start = self.cell_of(p)?;
        if !self.occupied(start) {
            return Some(p);
        }
        let mut seen = vec![false; self.w * self.h];
        let mut q = std::collections::VecDeque::from([start]);
        seen[start.1 * self.w + start.0] = true;
        while let Some((x, y)) = q.pop_front() {
            if !self.occupied((x, y)) {
                return Some(self.centre_of((x, y)));
            }
            for (dx, dy) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x as isize + dx, y as isize + dy);
                if nx >= 0 && ny >= 0 && (nx as usize) < self.w && (ny as usize) < self.h {
                    let i = ny as usize * self.w + nx as usize;
                    if !seen[i] {
                        seen[i] = true;
                        q.push_back((nx as usize, ny as usize));
                    }
                }
            }
        }
        None
    }

    fn for_cells_near(
        &mut self,
        centre: [f32; 2],
        r: f32,
        mut f: impl FnMut(&mut Grid, (usize, usize)),
    ) {
        let lo = [centre[0] - r, centre[1] - r];
        let x0 = (((lo[0] - self.origin[0]) / self.res).floor().max(0.0)) as usize;
        let y0 = (((lo[1] - self.origin[1]) / self.res).floor().max(0.0)) as usize;
        let x1 = ((((centre[0] + r) - self.origin[0]) / self.res).ceil() as usize).min(self.w);
        let y1 = ((((centre[1] + r) - self.origin[1]) / self.res).ceil() as usize).min(self.h);
        for y in y0..y1 {
            for x in x0..x1 {
                f(self, (x, y));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_fill_and_inflation() {
        let mut g = Grid::new([0.0, 0.0], [4.0, 4.0], 0.05);
        g.fill_box([2.0, 2.0], [1.0, 0.5], 0.0);
        assert!(!g.free_at([2.0, 2.0]));
        assert!(g.free_at([2.0, 2.4]));
        let inf = g.inflated(0.25);
        assert!(
            !inf.free_at([2.0, 2.4]),
            "inflation should cover 0.15 m beyond the edge"
        );
        assert!(inf.free_at([2.0, 2.6]));
    }

    /// T1: a polygon marks every cell it touches, a strip narrower than a
    /// cell included, and only those.
    #[test]
    fn a_polygon_marks_every_cell_it_touches_a_thin_strip_included() {
        let mut g = Grid::new([0.0, 0.0], [2.0, 2.0], 0.04);
        // A 1 cm strip across x = 1.005..1.015, y 0.5..1.5: no cell centre lies in it.
        let strip = [[1.005, 0.5], [1.015, 0.5], [1.015, 1.5], [1.005, 1.5]];
        g.fill_polygon_touching(&strip);
        for y in 0..g.h {
            for x in 0..g.w {
                let lo = [x as f32 * 0.04, y as f32 * 0.04];
                let hi = [lo[0] + 0.04, lo[1] + 0.04];
                let meets = lo[0] <= 1.015 && hi[0] >= 1.005 && lo[1] <= 1.5 && hi[1] >= 0.5;
                assert_eq!(g.occupied((x, y)), meets, "cell {x},{y}");
            }
        }
        // A rotated square marks its interior and every cell its edges cross.
        let mut r = Grid::new([0.0, 0.0], [2.0, 2.0], 0.04);
        let diamond = [[1.0, 0.4], [1.6, 1.0], [1.0, 1.6], [0.4, 1.0]];
        r.fill_polygon_touching(&diamond);
        assert!(r.occupied(r.cell_of([1.0, 1.0]).unwrap()), "interior");
        assert!(r.occupied(r.cell_of([1.0, 0.4]).unwrap()), "a vertex's cell");
        assert!(!r.occupied(r.cell_of([0.5, 0.5]).unwrap()), "outside");
        // A vertex exactly on a cell boundary (exact binary values: 0.25 m cells)
        // touches the cells on both sides of it.
        let mut e = Grid::new([0.0, 0.0], [2.0, 2.0], 0.25);
        e.fill_polygon_touching(&[[1.0, 0.5], [1.5, 1.0], [1.0, 1.5], [0.5, 1.0]]);
        assert!(e.occupied((3, 1)) && e.occupied((4, 1)), "the cells below the vertex at (1.0, 0.5)");
        assert!(!e.occupied((3, 0)) && !e.occupied((2, 1)), "cells it does not touch");
        // Every cell whose centre is inside is marked (it contains the polygon's area).
        for y in 0..r.h {
            for x in 0..r.w {
                if crate::geom::point_in_polygon(r.centre_of((x, y)), &diamond) {
                    assert!(r.occupied((x, y)));
                }
            }
        }
    }

    #[test]
    fn union_and_empty_like_keep_the_grid_s_shape() {
        let mut a = Grid::new([0.0, 0.0], [1.0, 1.0], 0.1);
        a.fill_box([0.25, 0.25], [0.1, 0.1], 0.0);
        let mut b = a.empty_like();
        assert!((0..b.h).all(|y| (0..b.w).all(|x| !b.occupied((x, y)))));
        b.fill_box([0.75, 0.75], [0.1, 0.1], 0.0);
        b.union(&a);
        assert!(!b.free_at([0.25, 0.25]) && !b.free_at([0.75, 0.75]) && b.free_at([0.5, 0.5]));
    }

    #[test]
    fn nearest_free_escapes_obstacle() {
        let mut g = Grid::new([0.0, 0.0], [2.0, 2.0], 0.05);
        g.fill_box([1.0, 1.0], [0.4, 0.4], 0.0);
        let p = g.nearest_free([1.0, 1.0]).unwrap();
        assert!(g.free_at(p));
        assert!(crate::geom::dist(p, [1.0, 1.0]) < 0.3);
    }
}
