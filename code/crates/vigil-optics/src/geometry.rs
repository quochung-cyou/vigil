//! Vectors, rays and ray–primitive intersection. All lengths in metres.
//!
//! Primitives: horizontal polygons (floor, ceiling), yawed boxes (walls,
//! furniture), capped cylinders and capsules with any axis (robot, frames,
//! limbs) and spheres (heads, hands). Each intersection returns the nearest
//! distance `t` along a unit ray with `t_min < t < t_max` and the outward
//! surface normal.

use std::ops::{Add, Mul, Neg, Sub};

/// A 3-vector, metres (or unitless for directions).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl V3 {
    pub const ZERO: V3 = V3::new(0.0, 0.0, 0.0);
    pub const Z: V3 = V3::new(0.0, 0.0, 1.0);

    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        V3 { x, y, z }
    }
    pub fn from_f32(p: [f32; 3]) -> Self {
        V3::new(p[0] as f64, p[1] as f64, p[2] as f64)
    }
    pub fn dot(self, o: V3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: V3) -> V3 {
        V3::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    pub fn norm(self) -> f64 {
        self.dot(self).sqrt()
    }
    pub fn normalized(self) -> V3 {
        self * (1.0 / self.norm())
    }
    pub fn min(self, o: V3) -> V3 {
        V3::new(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }
    pub fn max(self, o: V3) -> V3 {
        V3::new(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }
    /// Unit vector in the floor plane at heading `yaw` (radians, CCW from east).
    pub fn heading(yaw: f64) -> V3 {
        V3::new(yaw.cos(), yaw.sin(), 0.0)
    }
}

impl Add for V3 {
    type Output = V3;
    fn add(self, o: V3) -> V3 {
        V3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl Sub for V3 {
    type Output = V3;
    fn sub(self, o: V3) -> V3 {
        V3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Mul<f64> for V3 {
    type Output = V3;
    fn mul(self, k: f64) -> V3 {
        V3::new(self.x * k, self.y * k, self.z * k)
    }
}
impl Neg for V3 {
    type Output = V3;
    fn neg(self) -> V3 {
        V3::new(-self.x, -self.y, -self.z)
    }
}

/// A ray with origin `o` and unit direction `d`.
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub o: V3,
    pub d: V3,
}

impl Ray {
    pub fn at(&self, t: f64) -> V3 {
        self.o + self.d * t
    }
}

/// Axis-aligned bounding box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub lo: V3,
    pub hi: V3,
}

impl Aabb {
    pub const EMPTY: Aabb = Aabb {
        lo: V3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY),
        hi: V3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY),
    };

    pub fn union(self, o: Aabb) -> Aabb {
        Aabb {
            lo: self.lo.min(o.lo),
            hi: self.hi.max(o.hi),
        }
    }

    fn around(c: V3, r: V3) -> Aabb {
        Aabb {
            lo: c - r,
            hi: c + r,
        }
    }

    /// Slab test: does the ray meet the box within `(t_min, t_max)`?
    pub fn hit(&self, ray: &Ray, inv_d: V3, t_min: f64, t_max: f64) -> bool {
        let (mut t0, mut t1) = (t_min, t_max);
        for (o, inv, lo, hi) in [
            (ray.o.x, inv_d.x, self.lo.x, self.hi.x),
            (ray.o.y, inv_d.y, self.lo.y, self.hi.y),
            (ray.o.z, inv_d.z, self.lo.z, self.hi.z),
        ] {
            let (a, b) = ((lo - o) * inv, (hi - o) * inv);
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
        }
        t0 <= t1
    }
}

/// A surface hit: distance along the ray and the outward unit normal.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub t: f64,
    pub n: V3,
}

/// A floor-plan polygon `[x, y]`, metres.
pub type Polygon = Vec<[f64; 2]>;

/// Geometric primitives.
#[derive(Clone, Debug)]
pub enum Shape {
    /// The horizontal plane `z`, restricted to the union of `polygons`
    /// (floor or ceiling). Two-sided.
    HPlane {
        z: f64,
        polygons: Vec<Polygon>,
    },
    /// Box with centre `c`, half extents `half` along its local axes, rotated
    /// by `yaw` about the vertical (local x = heading `yaw`).
    Box {
        c: V3,
        half: V3,
        yaw: f64,
    },
    /// Capped cylinder from `a` to `b` with radius `r`.
    Cylinder {
        a: V3,
        b: V3,
        r: f64,
    },
    /// Capsule (segment `a`–`b` swept by a sphere of radius `r`).
    Capsule {
        a: V3,
        b: V3,
        r: f64,
    },
    Sphere {
        c: V3,
        r: f64,
    },
    /// Triangle mesh with its own BVH (people: skinned rigged humans).
    Mesh(std::sync::Arc<crate::mesh::TriMesh>),
}

impl Shape {
    pub fn aabb(&self) -> Aabb {
        match self {
            Shape::Mesh(m) => m.bounds(),
            Shape::HPlane { z, polygons } => {
                let mut b = Aabb::EMPTY;
                for p in polygons.iter().flatten() {
                    let v = V3::new(p[0], p[1], *z);
                    b = b.union(Aabb { lo: v, hi: v });
                }
                b
            }
            Shape::Box { c, half, yaw } => {
                let (s, k) = (yaw.sin().abs(), yaw.cos().abs());
                let r = V3::new(k * half.x + s * half.y, s * half.x + k * half.y, half.z);
                Aabb::around(*c, r)
            }
            Shape::Cylinder { a, b, r } | Shape::Capsule { a, b, r } => {
                let rr = V3::new(*r, *r, *r);
                Aabb::around(*a, rr).union(Aabb::around(*b, rr))
            }
            Shape::Sphere { c, r } => Aabb::around(*c, V3::new(*r, *r, *r)),
        }
    }

    /// Nearest intersection with `t_min < t < t_max`.
    pub fn intersect(&self, ray: &Ray, t_min: f64, t_max: f64) -> Option<Hit> {
        let h = match self {
            Shape::HPlane { z, polygons } => hplane(ray, *z, polygons),
            Shape::Box { c, half, yaw } => yawed_box(ray, *c, *half, *yaw, t_min),
            Shape::Cylinder { a, b, r } => cylinder(ray, *a, *b, *r, t_min),
            Shape::Capsule { a, b, r } => capsule(ray, *a, *b, *r, t_min),
            Shape::Sphere { c, r } => sphere(ray, *c, *r, t_min),
            Shape::Mesh(m) => return m.intersect(ray, t_min, t_max),
        }?;
        (h.t > t_min && h.t < t_max).then_some(h)
    }
}

/// Even–odd point-in-polygon test.
pub fn inside_polygon(p: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn hplane(ray: &Ray, z: f64, polygons: &[Polygon]) -> Option<Hit> {
    if ray.d.z == 0.0 {
        return None;
    }
    let t = (z - ray.o.z) / ray.d.z;
    let p = ray.at(t);
    polygons
        .iter()
        .any(|poly| inside_polygon([p.x, p.y], poly))
        .then(|| Hit {
            t,
            n: V3::new(0.0, 0.0, -ray.d.z.signum()),
        })
}

fn yawed_box(ray: &Ray, c: V3, half: V3, yaw: f64, t_min: f64) -> Option<Hit> {
    let (s, k) = yaw.sin_cos();
    // World -> local: rotate by -yaw.
    let to_local = |v: V3| V3::new(k * v.x + s * v.y, -s * v.x + k * v.y, v.z);
    let o = to_local(ray.o - c);
    let d = to_local(ray.d);
    let (mut t_near, mut t_far) = (f64::NEG_INFINITY, f64::INFINITY);
    let (mut axis_near, mut axis_far) = (0usize, 0usize);
    for (i, (oi, di, hi)) in [(o.x, d.x, half.x), (o.y, d.y, half.y), (o.z, d.z, half.z)]
        .into_iter()
        .enumerate()
    {
        let inv = 1.0 / di;
        let (a, b) = ((-hi - oi) * inv, (hi - oi) * inv);
        let (lo, hi_t) = (a.min(b), a.max(b));
        if lo > t_near {
            t_near = lo;
            axis_near = i;
        }
        if hi_t < t_far {
            t_far = hi_t;
            axis_far = i;
        }
    }
    if t_near > t_far {
        return None;
    }
    let (t, axis, sign) = if t_near > t_min {
        (t_near, axis_near, -1.0)
    } else {
        (t_far, axis_far, 1.0)
    };
    let dl = [d.x, d.y, d.z][axis];
    let mut nl = [0.0; 3];
    nl[axis] = sign * dl.signum();
    // Local -> world: rotate by +yaw.
    let n = V3::new(k * nl[0] - s * nl[1], s * nl[0] + k * nl[1], nl[2]);
    Some(Hit { t, n })
}

fn sphere(ray: &Ray, c: V3, r: f64, t_min: f64) -> Option<Hit> {
    let oc = ray.o - c;
    let b = oc.dot(ray.d);
    let h = b * b - (oc.dot(oc) - r * r);
    if h < 0.0 {
        return None;
    }
    let sq = h.sqrt();
    let t = if -b - sq > t_min { -b - sq } else { -b + sq };
    Some(Hit {
        t,
        n: (ray.at(t) - c) * (1.0 / r),
    })
}

/// Capped cylinder, any axis: the side wall from the quadratic in the
/// distance to the axis, the end caps as discs.
fn cylinder(ray: &Ray, a: V3, b: V3, r: f64, t_min: f64) -> Option<Hit> {
    let ba = b - a;
    let oc = ray.o - a;
    let baba = ba.dot(ba);
    let bard = ba.dot(ray.d);
    let baoc = ba.dot(oc);
    let k2 = baba - bard * bard;
    let k1 = baba * oc.dot(ray.d) - baoc * bard;
    let k0 = baba * oc.dot(oc) - baoc * baoc - r * r * baba;
    let mut best: Option<Hit> = None;
    let mut keep = |h: Hit| {
        if h.t > t_min && best.is_none_or(|b| h.t < b.t) {
            best = Some(h);
        }
    };
    // Side wall.
    let disc = k1 * k1 - k2 * k0;
    if disc >= 0.0 && k2 > 1e-12 {
        let t = (-k1 - disc.sqrt()) / k2;
        let y = baoc + t * bard;
        if y > 0.0 && y < baba {
            keep(Hit {
                t,
                n: (oc + ray.d * t - ba * (y / baba)) * (1.0 / r),
            });
        }
    }
    // End caps.
    if bard.abs() > 1e-12 {
        let axis = ba * (1.0 / baba.sqrt());
        for (cap, n) in [(a, -axis), (b, axis)] {
            let t = (cap - ray.o).dot(n) / ray.d.dot(n);
            let q = ray.at(t) - cap;
            if q.dot(q) < r * r {
                keep(Hit { t, n });
            }
        }
    }
    best
}

fn capsule(ray: &Ray, a: V3, b: V3, r: f64, t_min: f64) -> Option<Hit> {
    let ba = b - a;
    let oa = ray.o - a;
    let baba = ba.dot(ba);
    let bard = ba.dot(ray.d);
    let baoa = ba.dot(oa);
    let k2 = baba - bard * bard;
    let k1 = baba * oa.dot(ray.d) - baoa * bard;
    let k0 = baba * oa.dot(oa) - baoa * baoa - r * r * baba;
    let mut best: Option<Hit> = None;
    let disc = k1 * k1 - k2 * k0;
    if disc >= 0.0 && k2 > 1e-12 {
        let t = (-k1 - disc.sqrt()) / k2;
        let y = baoa + t * bard;
        if y > 0.0 && y < baba && t > t_min {
            let p = ray.at(t);
            let q = a + ba * (y / baba);
            best = Some(Hit {
                t,
                n: (p - q) * (1.0 / r),
            });
        }
    }
    for c in [a, b] {
        if let Some(h) = sphere(ray, c, r, t_min) {
            if h.t > t_min && best.is_none_or(|b| h.t < b.t) {
                best = Some(h);
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ray(o: V3, d: V3) -> Ray {
        Ray {
            o,
            d: d.normalized(),
        }
    }

    #[test]
    fn box_hit_distance_and_normal_with_yaw() {
        let b = Shape::Box {
            c: V3::new(2.0, 0.0, 0.5),
            half: V3::new(0.5, 0.25, 0.5),
            yaw: std::f64::consts::FRAC_PI_2,
        };
        // Rotated 90°: the local y half-extent (0.25) now lies along world x.
        let h = b
            .intersect(
                &ray(V3::new(0.0, 0.0, 0.5), V3::new(1.0, 0.0, 0.0)),
                1e-9,
                1e9,
            )
            .unwrap();
        assert!((h.t - 1.75).abs() < 1e-12, "{h:?}");
        assert!((h.n - V3::new(-1.0, 0.0, 0.0)).norm() < 1e-12);
    }

    #[test]
    fn capsule_cylinder_sphere_distances() {
        let r = ray(V3::ZERO, V3::new(1.0, 0.0, 0.0));
        let a = V3::new(3.0, 0.0, -1.0);
        let b = V3::new(3.0, 0.0, 1.0);
        let cap = Shape::Capsule { a, b, r: 0.2 };
        assert!((cap.intersect(&r, 1e-9, 1e9).unwrap().t - 2.8).abs() < 1e-12);
        let cyl = Shape::Cylinder { a, b, r: 0.2 };
        assert!((cyl.intersect(&r, 1e-9, 1e9).unwrap().t - 2.8).abs() < 1e-12);
        // Along the axis (no side-wall solution): the top cap at z = 1.
        let down = ray(V3::new(3.0, 0.05, 3.0), V3::new(0.0, 0.0, -1.0));
        let h = cyl.intersect(&down, 1e-9, 1e9).unwrap();
        assert!(
            (h.n - V3::Z).norm() < 1e-12 && (h.t - 2.0).abs() < 1e-12,
            "{h:?}"
        );
        // The capsule's end sphere instead: 3 - (1 + 0.2·cos(asin(0.25))).
        let hc = cap.intersect(&down, 1e-9, 1e9).unwrap();
        let expect = 2.0 - (0.2f64 * 0.2 - 0.05 * 0.05).sqrt();
        assert!((hc.t - expect).abs() < 1e-12, "{hc:?}");
        let s = Shape::Sphere {
            c: V3::new(0.0, 5.0, 0.0),
            r: 1.0,
        };
        let hs = s
            .intersect(&ray(V3::ZERO, V3::new(0.0, 1.0, 0.0)), 1e-9, 1e9)
            .unwrap();
        assert!((hs.t - 4.0).abs() < 1e-12);
    }

    #[test]
    fn floor_polygon_clips_the_plane() {
        let floor = Shape::HPlane {
            z: 0.0,
            polygons: vec![vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]],
        };
        let inside = ray(V3::new(0.5, 0.5, 2.0), V3::new(0.0, 0.0, -1.0));
        let outside = ray(V3::new(1.5, 0.5, 2.0), V3::new(0.0, 0.0, -1.0));
        assert!((floor.intersect(&inside, 1e-9, 1e9).unwrap().t - 2.0).abs() < 1e-12);
        assert!(floor.intersect(&outside, 1e-9, 1e9).is_none());
    }
}
