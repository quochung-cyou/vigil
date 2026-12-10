//! Exact shapes on the floor and the gaps between them: oriented
//! rectangles (a footprint; a thick segment, such as a wall piece) and
//! discs. Pure geometry on plain types, for the robot and the simulator
//! alike (a resident's walking aid, the robot's base, walls and furniture).
//!
//! A gap is negative when two shapes overlap and 0 when they touch. Between
//! a rectangle and a disc it is the exact distance from the disc's centre to
//! the rectangle's closest point, less the radius. Between two rectangles it
//! is their separation along the axis that separates them most (the
//! separating axis theorem): exact at contact and when they overlap (minus
//! how far one must move to clear the other), and never more than their
//! distance apart.

/// An oriented rectangle: its centre, heading, and half sides [along the
/// heading, across].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub c: [f32; 2],
    pub yaw: f32,
    pub half: [f32; 2],
}

fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

/// The gap between two discs (centres, radii).
pub fn disc_gap(a: [f32; 2], ra: f32, b: [f32; 2], rb: f32) -> f32 {
    crate::geom::dist(a, b) - ra - rb
}

impl Rect {
    /// A thick segment from `a` to `b` (square ends at `a` and `b`), `thickness` across.
    pub fn segment(a: [f32; 2], b: [f32; 2], thickness: f32) -> Rect {
        let len = crate::geom::dist(a, b);
        Rect { c: [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], yaw: (b[1] - a[1]).atan2(b[0] - a[0]), half: [len / 2.0, thickness / 2.0] }
    }

    /// Its two unit axes: along its heading, and across.
    pub fn axes(&self) -> [[f32; 2]; 2] {
        let (s, c) = self.yaw.sin_cos();
        [[c, s], [-s, c]]
    }

    /// Its axis-aligned bounding box, [x0, y0, x1, y1].
    pub fn aabb(&self) -> [f32; 4] {
        let (s, c) = self.yaw.sin_cos();
        let ex = self.half[0] * c.abs() + self.half[1] * s.abs();
        let ey = self.half[0] * s.abs() + self.half[1] * c.abs();
        [self.c[0] - ex, self.c[1] - ey, self.c[0] + ex, self.c[1] + ey]
    }

    /// Its four corners, counter-clockwise.
    pub fn corners(&self) -> [[f32; 2]; 4] {
        let [u, v] = self.axes();
        let at = |a: f32, b: f32| [self.c[0] + u[0] * a + v[0] * b, self.c[1] + u[1] * a + v[1] * b];
        let [hx, hy] = self.half;
        [at(hx, -hy), at(hx, hy), at(-hx, hy), at(-hx, -hy)]
    }

    /// Its extent along unit axis `a`.
    fn project(&self, a: [f32; 2]) -> (f32, f32) {
        let [u, v] = self.axes();
        let mid = dot(self.c, a);
        let r = self.half[0] * dot(u, a).abs() + self.half[1] * dot(v, a).abs();
        (mid - r, mid + r)
    }

    /// Its farthest point from its centre, m.
    pub fn reach(&self) -> f32 {
        self.half[0].hypot(self.half[1])
    }

    /// Signed distance from `p`: outside, the distance to its closest
    /// point; inside, minus the distance to its nearest side.
    pub fn distance_to(&self, p: [f32; 2]) -> f32 {
        let [u, v] = self.axes();
        let d = [p[0] - self.c[0], p[1] - self.c[1]];
        // `p` in the rectangle's own frame, and the rectangle's closest point to it.
        let local = [dot(d, u), dot(d, v)];
        let closest = [local[0].clamp(-self.half[0], self.half[0]), local[1].clamp(-self.half[1], self.half[1])];
        if closest == local {
            -(self.half[0] - local[0].abs()).min(self.half[1] - local[1].abs())
        } else {
            (local[0] - closest[0]).hypot(local[1] - closest[1])
        }
    }

    /// The gap to a disc at `centre` of `radius`.
    pub fn disc_gap(&self, centre: [f32; 2], radius: f32) -> f32 {
        self.distance_to(centre) - radius
    }

    /// The gap to rectangle `o`, by separating axes: the largest separation
    /// of their extents along the four sides' axes.
    pub fn gap(&self, o: &Rect) -> f32 {
        let [a, b] = self.axes();
        let [c, d] = o.axes();
        [a, b, c, d]
            .into_iter()
            .map(|axis| {
                let (lo, hi) = self.project(axis);
                let (olo, ohi) = o.project(axis);
                (olo - hi).max(lo - ohi)
            })
            .fold(f32::NEG_INFINITY, f32::max)
    }

    /// Their insides overlap (touching is no overlap).
    pub fn overlaps(&self, o: &Rect) -> bool {
        self.gap(o) < 0.0
    }
}

/// A disc: its centre and radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Disc {
    pub c: [f32; 2],
    pub r: f32,
}

impl Disc {
    /// Signed distance from `p`: outside, the distance to its edge; inside, minus it.
    pub fn distance_to(&self, p: [f32; 2]) -> f32 {
        crate::geom::dist(self.c, p) - self.r
    }

    /// Its axis-aligned bounding box, [x0, y0, x1, y1].
    pub fn aabb(&self) -> [f32; 4] {
        [self.c[0] - self.r, self.c[1] - self.r, self.c[0] + self.r, self.c[1] + self.r]
    }
}

/// An obstacle on the floor: an oriented rectangle (a thick segment is one)
/// or a disc.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Rect(Rect),
    Disc(Disc),
}

impl Shape {
    /// Signed distance from `p` (exact; negative inside).
    pub fn distance_to(&self, p: [f32; 2]) -> f32 {
        match self {
            Shape::Rect(r) => r.distance_to(p),
            Shape::Disc(d) => d.distance_to(p),
        }
    }

    /// The gap to `o`: exact when a disc is involved, the separating-axis
    /// separation between two rectangles (exact at contact and in overlap,
    /// never more than their distance apart).
    pub fn gap(&self, o: &Shape) -> f32 {
        match (self, o) {
            (Shape::Rect(a), Shape::Rect(b)) => a.gap(b),
            (Shape::Rect(a), Shape::Disc(d)) | (Shape::Disc(d), Shape::Rect(a)) => a.disc_gap(d.c, d.r),
            (Shape::Disc(a), Shape::Disc(b)) => disc_gap(a.c, a.r, b.c, b.r),
        }
    }

    /// Its axis-aligned bounding box, [x0, y0, x1, y1].
    pub fn aabb(&self) -> [f32; 4] {
        match self {
            Shape::Rect(r) => r.aabb(),
            Shape::Disc(d) => d.aabb(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f32::consts::FRAC_PI_2;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    /// A walking aid's 0.6 x 0.55 m footprint.
    fn walker(x: f32, y: f32, yaw: f32) -> Rect {
        Rect { c: [x, y], yaw, half: [0.3, 0.275] }
    }

    /// A rectangle against a point: the distance to its closest point
    /// outside, minus the depth to its nearest side inside.
    #[test]
    fn the_distance_to_a_point_is_exact_head_on_oblique_at_a_corner_and_inside() {
        let w = walker(1.0, 2.0, 0.0);
        // Head-on: 1 m ahead of the centre, 0.7 m from the front side.
        assert!(close(w.distance_to([2.0, 2.0]), 0.7));
        // Oblique, still facing the front side: the same 0.7 m, though 1.02 m from the centre.
        assert!(close(w.distance_to([2.0, 2.2]), 0.7));
        // Beside it: 1 m to the side is 0.725 m from the long side.
        assert!(close(w.distance_to([1.0, 3.0]), 0.725));
        // Off a corner: (0.3, 0.4) beyond the front-left corner.
        assert!(close(w.distance_to([1.6, 2.675]), 0.5));
        // The same corner turned with it (yaw 0.7 rad).
        let t = walker(1.0, 2.0, 0.7);
        let (s, c) = 0.7f32.sin_cos();
        let off = [0.3 + 0.3, 0.275 + 0.4];
        assert!(close(t.distance_to([1.0 + c * off[0] - s * off[1], 2.0 + s * off[0] + c * off[1]]), 0.5));
        // Turned a quarter: its length lies along y.
        assert!(close(walker(1.0, 2.0, FRAC_PI_2).distance_to([1.0, 3.0]), 0.7));
        // Inside: minus the distance to the nearest side.
        assert!(close(w.distance_to([1.2, 2.1]), -0.1));
        assert!(close(w.distance_to([1.0, 2.0]), -0.275));
        // Against a disc: less its radius; two discs, less both.
        assert!(close(w.disc_gap([2.0, 2.0], 0.23), 0.47));
        assert!(close(disc_gap([0.0, 0.0], 0.22, [1.0, 0.0], 0.23), 0.55));
    }

    /// Two rectangles: apart along a side's axis, touching, overlapping, and
    /// corner to corner.
    #[test]
    fn the_gap_between_two_rectangles_is_their_separating_axis_separation() {
        let w = walker(0.0, 0.0, 0.0);
        let box_at = |x: f32, y: f32, yaw: f32| Rect { c: [x, y], yaw, half: [0.2, 0.1] };
        // Ahead of its front side (x = 0.3): a box from x = 0.4.
        assert!(close(w.gap(&box_at(0.6, 0.0, 0.0)), 0.1));
        assert!(close(w.gap(&box_at(0.5, 0.0, 0.0)), 0.0) && !w.overlaps(&box_at(0.5, 0.0, 0.0)), "touching");
        assert!(close(w.gap(&box_at(0.45, 0.0, 0.0)), -0.05) && w.overlaps(&box_at(0.45, 0.0, 0.0)), "0.05 m into it");
        assert!(close(box_at(0.45, 0.0, 0.0).gap(&w), -0.05), "symmetric");
        // A box turned so its corner is nearest: apart, by no more than the distance.
        let turned = Rect { c: [0.3 + 0.1 + 0.2f32.hypot(0.1), 0.0], yaw: 0.1f32.atan2(0.2), half: [0.2, 0.1] };
        assert!(w.gap(&turned) > 0.0 && w.gap(&turned) <= 0.1 + 1e-5, "{}", w.gap(&turned));
        // Corner to corner, apart by (0.1, 0.1): the separation is 0.1.
        assert!(close(w.gap(&box_at(0.3 + 0.1 + 0.2, 0.275 + 0.1 + 0.1, 0.0)), 0.1));
        // One inside the other: minus the shallower way out.
        assert!(close(w.gap(&box_at(0.0, 0.0, 0.0)), -(0.275 + 0.1)));
    }

    /// A thick segment is the rectangle around it, square-ended.
    #[test]
    fn a_thick_segment_is_its_rectangle() {
        let wall = Rect::segment([0.0, 0.0], [0.0, 4.0], 0.12);
        assert!(close(wall.distance_to([0.06, 2.0]), 0.0) && close(wall.distance_to([0.5, 2.0]), 0.44));
        assert!(close(wall.distance_to([0.0, 4.5]), 0.5) && wall.distance_to([0.0, 2.0]) < 0.0);
        assert!(close(wall.reach(), 2.0f32.hypot(0.06)));
    }

    use crate::test_rng::Rng;

    /// Inside, by a test independent of the distance code: the rectangle's
    /// frame, the disc's radius.
    fn inside(s: &Shape, p: [f32; 2]) -> bool {
        match s {
            Shape::Rect(r) => {
                let [u, v] = r.axes();
                let d = [p[0] - r.c[0], p[1] - r.c[1]];
                dot(d, u).abs() < r.half[0] && dot(d, v).abs() < r.half[1]
            }
            Shape::Disc(d) => (p[0] - d.c[0]).powi(2) + (p[1] - d.c[1]).powi(2) < d.r * d.r,
        }
    }

    /// Points along its boundary, about `step` apart.
    fn boundary(s: &Shape, step: f32) -> Vec<[f32; 2]> {
        match s {
            Shape::Rect(r) => {
                let v = r.corners();
                let mut out = Vec::new();
                for i in 0..4 {
                    let (a, b) = (v[i], v[(i + 1) % 4]);
                    let n = (crate::geom::dist(a, b) / step).ceil().max(1.0) as usize;
                    out.extend((0..n).map(|k| {
                        let t = k as f32 / n as f32;
                        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
                    }));
                }
                out
            }
            Shape::Disc(d) => {
                let n = (core::f32::consts::TAU * d.r / step).ceil() as usize;
                (0..n).map(|k| {
                    let a = k as f32 / n as f32 * core::f32::consts::TAU;
                    [d.c[0] + d.r * a.cos(), d.c[1] + d.r * a.sin()]
                }).collect()
            }
        }
    }

    fn random_rect(g: &mut Rng) -> Rect {
        Rect { c: [g.range(-1.0, 1.0), g.range(-1.0, 1.0)], yaw: g.range(-3.2, 3.2), half: [g.range(0.03, 0.6), g.range(0.03, 0.6)] }
    }

    fn random_disc(g: &mut Rng) -> Disc {
        Disc { c: [g.range(-1.0, 1.0), g.range(-1.0, 1.0)], r: g.range(0.03, 0.5) }
    }

    fn random_shape(g: &mut Rng) -> Shape {
        if g.next_u64().is_multiple_of(2) {
            Shape::Rect(random_rect(g))
        } else {
            Shape::Disc(random_disc(g))
        }
    }

    /// Every shape's signed distance to a point against brute force: the
    /// nearest of its boundary points 0.5 mm apart, negative inside by an
    /// independent containment test.
    #[test]
    fn point_distances_match_brute_force_sampling() {
        let mut g = Rng::new(11);
        for case in 0..600 {
            let s = random_shape(&mut g);
            let pts = boundary(&s, 5e-4);
            for _ in 0..8 {
                let p = [g.range(-2.0, 2.0), g.range(-2.0, 2.0)];
                let near = pts.iter().map(|q| crate::geom::dist(*q, p)).fold(f32::INFINITY, f32::min);
                let brute = if inside(&s, p) { -near } else { near };
                let d = s.distance_to(p);
                assert!((d - brute).abs() < 1e-3, "case {case}: {d} against brute force {brute} at {p:?}");
            }
        }
    }

    /// Every pair of shapes against brute force over boundary points 0.5 mm
    /// apart: the gap is never more than the brute-force distance (exact
    /// when a disc is involved), positive only when no boundary point of
    /// either lies inside the other, and negative only when one does.
    #[test]
    fn gaps_match_brute_force_sampling() {
        let mut g = Rng::new(12);
        let (mut apart, mut overlapping) = (0, 0);
        for case in 0..1500 {
            let a = random_shape(&mut g);
            let o = random_shape(&mut g);
            let gap = a.gap(&o);
            let (pa, po) = (boundary(&a, 5e-4), boundary(&o, 5e-4));
            let overlap = pa.iter().any(|p| inside(&o, *p)) || po.iter().any(|p| inside(&a, *p));
            let brute = pa.iter().map(|p| o.distance_to(*p)).fold(f32::INFINITY, f32::min);
            if gap > 1e-3 {
                apart += 1;
                assert!(!overlap, "case {case}: gap {gap} but they overlap");
                assert!(gap <= brute + 1e-3, "case {case}: gap {gap} exceeds the distance {brute}");
                let exact = matches!(o, Shape::Disc(_)) || matches!(a, Shape::Disc(_));
                if exact {
                    assert!((gap - brute).abs() < 1e-3, "case {case}: gap {gap} against the exact {brute}");
                }
            } else if gap < -1e-3 {
                overlapping += 1;
                assert!(overlap, "case {case}: gap {gap} but no point of either is inside the other");
            }
        }
        assert!(apart > 300 && overlapping > 300, "{apart} apart, {overlapping} overlapping");
    }
}
