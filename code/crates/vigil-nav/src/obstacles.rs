//! What a footprint keeps out of: static shapes (walls between their doors,
//! furniture) in square buckets, dynamic shapes (the robot's disc, a parked walker), and a
//! point-clearance field for the broad phase: at every lattice point, the
//! exact distance to the nearest shape, capped.
//!
//! The field is exact at lattice points and 1-Lipschitz, so anywhere else
//! `field(q) − |p − q|` (q the nearest lattice point) is a lower bound on the
//! clearance at `p`.

use crate::geom::dist;
use crate::shape::Shape;

/// The planner's lattice in x and y: points `origin + (ix, iy) · cell_m`
/// for ix < w, iy < h.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LatticeGrid {
    pub origin: [f32; 2],
    pub cell_m: f32,
    pub w: u32,
    pub h: u32,
}

impl LatticeGrid {
    /// The points from `min` to at least `max` at `cell_m`.
    pub fn covering(min: [f32; 2], max: [f32; 2], cell_m: f32) -> LatticeGrid {
        let n = |a: f32, b: f32| ((b - a) / cell_m - 1e-4).ceil().max(0.0) as u32 + 1;
        LatticeGrid { origin: min, cell_m, w: n(min[0], max[0]), h: n(min[1], max[1]) }
    }

    /// Lattice point (ix, iy).
    pub fn point(&self, ix: u32, iy: u32) -> [f32; 2] {
        [self.origin[0] + ix as f32 * self.cell_m, self.origin[1] + iy as f32 * self.cell_m]
    }

    /// The last lattice point, [x, y].
    pub fn max(&self) -> [f32; 2] {
        self.point(self.w - 1, self.h - 1)
    }

    /// `p` lies within the lattice's rectangle.
    pub fn contains(&self, p: [f32; 2]) -> bool {
        let m = self.max();
        p[0] >= self.origin[0] && p[1] >= self.origin[1] && p[0] <= m[0] && p[1] <= m[1]
    }

    /// The lattice point nearest `p` (clamped into the grid).
    pub fn nearest(&self, p: [f32; 2]) -> (u32, u32) {
        let i = |v: f32, o: f32, n: u32| (((v - o) / self.cell_m).round().max(0.0) as u32).min(n - 1);
        (i(p[0], self.origin[0], self.w), i(p[1], self.origin[1], self.h))
    }

    /// Its number of points.
    pub fn len(&self) -> usize {
        self.w as usize * self.h as usize
    }

    /// It has no points.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The shapes a footprint keeps out of.
#[derive(Clone, Debug)]
pub struct Obstacles {
    grid: LatticeGrid,
    bucket_m: f32,
    bw: u32,
    bh: u32,
    bucket_start: Vec<u32>,
    bucket_items: Vec<u32>,
    statics: Vec<Shape>,
    boxes: Vec<[f32; 4]>,
    ranges: Vec<[u32; 4]>,
    dynamic: Vec<Shape>,
    cap: f32,
    static_field: Vec<f32>,
    field: Vec<f32>,
    epoch: u64,
}

impl Obstacles {
    /// `statics` over the lattice `grid`, in square buckets of `bucket_m`,
    /// with the clearance field capped at `field_cap_m` (it must exceed the
    /// footprint's clear reach plus margin for the broad phase to clear anything).
    pub fn new(grid: LatticeGrid, statics: Vec<Shape>, bucket_m: f32, field_cap_m: f32) -> Obstacles {
        let span = grid.max();
        let bw = (((span[0] - grid.origin[0]) / bucket_m).floor() as u32 + 1).max(1);
        let bh = (((span[1] - grid.origin[1]) / bucket_m).floor() as u32 + 1).max(1);
        let mut o = Obstacles {
            grid,
            bucket_m,
            bw,
            bh,
            bucket_start: Vec::new(),
            bucket_items: Vec::new(),
            boxes: statics.iter().map(Shape::aabb).collect(),
            ranges: Vec::new(),
            statics,
            dynamic: Vec::new(),
            cap: field_cap_m,
            static_field: Vec::new(),
            field: Vec::new(),
            epoch: 0,
        };
        o.ranges = o.boxes.iter().map(|b| o.bucket_range(*b)).collect();
        let mut count = vec![0u32; (bw * bh) as usize + 1];
        for r in &o.ranges {
            for by in r[1]..=r[3] {
                for bx in r[0]..=r[2] {
                    count[(by * bw + bx) as usize + 1] += 1;
                }
            }
        }
        for i in 1..count.len() {
            count[i] += count[i - 1];
        }
        let mut fill = count.clone();
        o.bucket_items = vec![0; *count.last().unwrap_or(&0) as usize];
        for (i, r) in o.ranges.iter().enumerate() {
            for by in r[1]..=r[3] {
                for bx in r[0]..=r[2] {
                    let b = (by * bw + bx) as usize;
                    o.bucket_items[fill[b] as usize] = i as u32;
                    fill[b] += 1;
                }
            }
        }
        o.bucket_start = count;
        o.static_field = vec![field_cap_m; grid.len()];
        for s in &o.statics {
            fold_field(&grid, field_cap_m, &mut o.static_field, s);
        }
        o.field = o.static_field.clone();
        o
    }

    /// Replace the dynamic shapes (the field follows).
    pub fn set_dynamic(&mut self, shapes: Vec<Shape>) {
        self.dynamic = shapes;
        self.field.clone_from(&self.static_field);
        for s in &self.dynamic {
            fold_field(&self.grid, self.cap, &mut self.field, s);
        }
        self.epoch += 1;
    }

    pub fn grid(&self) -> &LatticeGrid {
        &self.grid
    }

    pub fn statics(&self) -> &[Shape] {
        &self.statics
    }

    pub fn dynamic(&self) -> &[Shape] {
        &self.dynamic
    }

    pub fn field_cap_m(&self) -> f32 {
        self.cap
    }

    /// Bumped whenever the shapes change.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The clearance field at lattice point (ix, iy): the exact distance to
    /// the nearest shape (negative inside one), capped at the field cap.
    pub fn clearance(&self, ix: u32, iy: u32) -> f32 {
        self.field[(iy * self.grid.w + ix) as usize]
    }

    /// A lower bound on the clearance at `p`, from the field.
    pub fn clearance_lower_bound(&self, p: [f32; 2]) -> f32 {
        let (ix, iy) = self.grid.nearest(p);
        self.clearance(ix, iy) - dist(p, self.grid.point(ix, iy))
    }

    /// The exact distance from `p` to the nearest shape, if under `cap_m`; else `cap_m`.
    pub fn distance(&self, p: [f32; 2], cap_m: f32) -> f32 {
        let mut best = cap_m;
        self.for_each_near([p[0] - cap_m, p[1] - cap_m, p[0] + cap_m, p[1] + cap_m], |s| best = best.min(s.distance_to(p)));
        best
    }

    /// Call `f` once for every shape whose bounding box meets `aabb`
    /// ([x0, y0, x1, y1]), statics in bucket order, then the dynamic ones.
    pub fn for_each_near(&self, aabb: [f32; 4], mut f: impl FnMut(&Shape)) {
        let q = self.bucket_range(aabb);
        for by in q[1]..=q[3] {
            for bx in q[0]..=q[2] {
                let b = (by * self.bw + bx) as usize;
                for &i in &self.bucket_items[self.bucket_start[b] as usize..self.bucket_start[b + 1] as usize] {
                    let r = self.ranges[i as usize];
                    // Each shape once: in the first bucket the query and it share.
                    if bx == r[0].max(q[0]) && by == r[1].max(q[1]) && meets(self.boxes[i as usize], aabb) {
                        f(&self.statics[i as usize]);
                    }
                }
            }
        }
        for s in &self.dynamic {
            if meets(s.aabb(), aabb) {
                f(s);
            }
        }
    }

    fn bucket_range(&self, b: [f32; 4]) -> [u32; 4] {
        let i = |v: f32, o: f32, n: u32| (((v - o) / self.bucket_m).floor().max(0.0) as u32).min(n - 1);
        let (ox, oy) = (self.grid.origin[0], self.grid.origin[1]);
        [i(b[0], ox, self.bw), i(b[1], oy, self.bh), i(b[2], ox, self.bw), i(b[3], oy, self.bh)]
    }
}

fn meets(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// Lower `field` to `s`'s exact distance at every lattice point within the cap of it.
fn fold_field(grid: &LatticeGrid, cap: f32, field: &mut [f32], s: &Shape) {
    let b = s.aabb();
    let lo = grid.nearest([b[0] - cap, b[1] - cap]);
    let hi = grid.nearest([b[2] + cap, b[3] + cap]);
    for iy in lo.1..=hi.1 {
        for ix in lo.0..=hi.0 {
            let i = (iy * grid.w + ix) as usize;
            let d = s.distance_to(grid.point(ix, iy));
            if d < field[i] {
                field[i] = d;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::{Disc, Rect};
    use crate::test_rng::Rng;

    fn scene(g: &mut Rng) -> Obstacles {
        let grid = LatticeGrid::covering([0.0, 0.0], [4.0, 3.0], 0.05);
        let mut shapes = Vec::new();
        for _ in 0..12 {
            shapes.push(Shape::Rect(Rect { c: [g.range(0.0, 4.0), g.range(0.0, 3.0)], yaw: g.range(-3.0, 3.0), half: [g.range(0.02, 0.8), g.range(0.02, 0.3)] }));
        }
        let mut o = Obstacles::new(grid, shapes, 0.5, 1.0);
        o.set_dynamic(vec![Shape::Disc(Disc { c: [2.0, 1.5], r: 0.23 })]);
        o
    }

    /// The field at every lattice point is the exact distance to the
    /// nearest shape, capped; between points the lower bound holds.
    #[test]
    fn the_field_is_the_capped_exact_distance_and_bounds_it_between_points() {
        let mut g = Rng::new(3);
        let o = scene(&mut g);
        let all: Vec<Shape> = o.statics().iter().chain(o.dynamic()).copied().collect();
        let exact = |p: [f32; 2]| all.iter().map(|s| s.distance_to(p)).fold(f32::INFINITY, f32::min);
        let grid = *o.grid();
        for iy in 0..grid.h {
            for ix in 0..grid.w {
                let e = exact(grid.point(ix, iy)).min(1.0);
                assert!((o.clearance(ix, iy) - e).abs() < 1e-6, "({ix}, {iy}): {} against {e}", o.clearance(ix, iy));
            }
        }
        for _ in 0..5000 {
            let p = [g.range(-0.2, 4.2), g.range(-0.2, 3.2)];
            assert!(o.clearance_lower_bound(p) <= exact(p) + 1e-6);
            assert!((o.distance(p, 0.4) - exact(p).min(0.4)).abs() < 1e-6);
        }
    }

    /// A box query visits exactly the shapes whose boxes meet it, each once.
    #[test]
    fn a_query_visits_each_nearby_shape_once() {
        let mut g = Rng::new(4);
        let o = scene(&mut g);
        for _ in 0..2000 {
            let (x, y) = (g.range(-0.5, 4.5), g.range(-0.5, 3.5));
            let q = [x, y, x + g.range(0.0, 1.5), y + g.range(0.0, 1.5)];
            let mut seen = Vec::new();
            o.for_each_near(q, |s| seen.push(*s));
            let want: Vec<Shape> = o.statics().iter().chain(o.dynamic()).filter(|s| meets(s.aabb(), q)).copied().collect();
            assert_eq!(seen.len(), want.len());
            assert!(want.iter().all(|w| seen.contains(w)));
        }
    }
}
