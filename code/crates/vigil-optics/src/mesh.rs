//! Triangle meshes for the renderer: smooth vertex normals and a bounding
//! volume hierarchy (binned surface-area heuristic, 12 bins, leaves of at
//! most 4 triangles). A skinned person's parts keep one tree structure
//! (`Topology`, built once per character part in its bind pose) whose bounds
//! are refitted to each frame's pose (`TriMesh::refit`); `TriMesh::new`
//! builds a tree for one set of positions.
//!
//! Intersection is two-sided (Möller–Trumbore); the returned normal faces
//! the ray's origin: the interpolated vertex normal on the side the ray came
//! from, or the face normal where that would be grazing (`shading_normal`).

use crate::geometry::{Aabb, Hit, Ray, V3};

const BINS: usize = 12;
const LEAF_MAX: usize = 4;

#[derive(Clone, Debug)]
struct Node {
    bounds: Aabb,
    /// Leaf: first entry in `order`; inner: index of the right child (the left is the next node).
    first_or_right: u32,
    /// Triangles in a leaf; 0 for inner nodes.
    count: u32,
}

#[derive(Clone, Debug)]
pub struct TriMesh {
    pub positions: Vec<V3>,
    pub normals: Vec<V3>,
    pub tris: Vec<[u32; 3]>,
    nodes: Vec<Node>,
    order: Vec<u32>,
}

fn tri_bounds(p: &[V3], t: [u32; 3]) -> Aabb {
    let (a, b, c) = (p[t[0] as usize], p[t[1] as usize], p[t[2] as usize]);
    Aabb {
        lo: a.min(b).min(c),
        hi: a.max(b).max(c),
    }
}

fn area(b: &Aabb) -> f64 {
    let d = b.hi - b.lo;
    if d.x < 0.0 {
        return 0.0;
    }
    2.0 * (d.x * d.y + d.y * d.z + d.z * d.x)
}

fn axis(v: V3, k: usize) -> f64 {
    match k {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

/// The structure of a BVH over a fixed triangle list: which triangles each
/// leaf holds and how the nodes nest. Built once (for a skinned part, in its
/// bind pose) and refitted to every pose with `TriMesh::refit`: the bounds
/// are recomputed exactly, so intersections stay exact; only how tightly the
/// tree groups triangles depends on the pose it was built in.
#[derive(Clone, Debug)]
pub struct Topology {
    nodes: Vec<Node>,
    order: Vec<u32>,
    tris: Vec<[u32; 3]>,
}

impl Topology {
    /// The binned-SAH tree over `tris` with vertices at `positions`.
    pub fn build(positions: &[V3], tris: Vec<[u32; 3]>) -> Topology {
        let boxes: Vec<Aabb> = tris.iter().map(|&t| tri_bounds(positions, t)).collect();
        let centres: Vec<V3> = boxes.iter().map(|b| (b.lo + b.hi) * 0.5).collect();
        let mut order: Vec<u32> = (0..tris.len() as u32).collect();
        let mut nodes = Vec::with_capacity(2 * tris.len() / LEAF_MAX + 1);
        if !tris.is_empty() {
            build(&mut nodes, &mut order, &boxes, &centres, 0, tris.len());
        }
        Topology { nodes, order, tris }
    }

    pub fn triangles(&self) -> usize {
        self.tris.len()
    }
}

impl TriMesh {
    /// A mesh from vertices, unit vertex normals and triangles, with a BVH
    /// built for exactly these positions.
    pub fn new(positions: Vec<V3>, normals: Vec<V3>, tris: Vec<[u32; 3]>) -> TriMesh {
        assert_eq!(positions.len(), normals.len(), "one normal per vertex");
        let Topology { nodes, order, tris } = Topology::build(&positions, tris);
        TriMesh {
            positions,
            normals,
            tris,
            nodes,
            order,
        }
    }

    /// The mesh of `topology`'s triangles at new vertex positions: the tree's
    /// bounds refitted bottom-up (leaves from their triangles, inner nodes
    /// from their children), O(triangles), no rebuild.
    pub fn refit(topology: &Topology, positions: Vec<V3>, normals: Vec<V3>) -> TriMesh {
        assert_eq!(positions.len(), normals.len(), "one normal per vertex");
        let mut nodes = topology.nodes.clone();
        // Children come after their parent (left = next node, right = a later
        // index), so a reverse sweep sees both children before the parent.
        for i in (0..nodes.len()).rev() {
            let bounds = if nodes[i].count > 0 {
                let first = nodes[i].first_or_right as usize;
                topology.order[first..first + nodes[i].count as usize]
                    .iter()
                    .fold(Aabb::EMPTY, |b, &ti| b.union(tri_bounds(&positions, topology.tris[ti as usize])))
            } else {
                nodes[i + 1].bounds.union(nodes[nodes[i].first_or_right as usize].bounds)
            };
            nodes[i].bounds = bounds;
        }
        TriMesh {
            positions,
            normals,
            tris: topology.tris.clone(),
            nodes,
            order: topology.order.clone(),
        }
    }

    pub fn bounds(&self) -> Aabb {
        self.nodes.first().map_or(Aabb::EMPTY, |n| n.bounds)
    }

    pub fn triangles(&self) -> usize {
        self.tris.len()
    }

    /// The BVH as flat data for the GPU renderer (`gpu`): per node its
    /// bounds, the leaf's first `bvh_order` entry or the inner node's right
    /// child index, and its triangle count (0 = inner node).
    #[cfg(feature = "gpu")]
    pub(crate) fn bvh_nodes(&self) -> impl ExactSizeIterator<Item = (Aabb, u32, u32)> + '_ {
        self.nodes.iter().map(|n| (n.bounds, n.first_or_right, n.count))
    }

    /// Leaf triangle order of the BVH (`bvh_nodes`).
    #[cfg(feature = "gpu")]
    pub(crate) fn bvh_order(&self) -> &[u32] {
        &self.order
    }

    /// Nearest hit with `t_min < t < t_max`.
    pub fn intersect(&self, ray: &Ray, t_min: f64, t_max: f64) -> Option<Hit> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv_d = V3::new(1.0 / ray.d.x, 1.0 / ray.d.y, 1.0 / ray.d.z);
        let mut best_t = t_max;
        let mut best: Option<(u32, f64, f64)> = None;
        let mut stack = [0u32; 64];
        let mut sp = 1usize;
        while sp > 0 {
            sp -= 1;
            let node = &self.nodes[stack[sp] as usize];
            if !node.bounds.hit(ray, inv_d, t_min, best_t) {
                continue;
            }
            if node.count > 0 {
                let first = node.first_or_right as usize;
                for &ti in &self.order[first..first + node.count as usize] {
                    if let Some((t, u, v)) = self.hit_tri(ti, ray, t_min, best_t) {
                        best_t = t;
                        best = Some((ti, u, v));
                    }
                }
            } else {
                let here = stack[sp];
                stack[sp] = node.first_or_right;
                stack[sp + 1] = here + 1;
                sp += 2;
            }
        }
        best.map(|(ti, u, v)| Hit {
            t: best_t,
            n: self.shading_normal(ti, u, v, ray.d),
        })
    }

    /// The normal a hit returns, facing the ray's origin: the interpolated
    /// vertex normal, kept on the side of the triangle the ray came from and
    /// replaced by the face normal where it would be grazing or turned away
    /// (at silhouettes a smooth normal can face away from the viewer while
    /// its triangle faces it; the renderer offsets shadow rays along the
    /// normal, which would then start inside the body).
    fn shading_normal(&self, ti: u32, u: f64, v: f64, d: V3) -> V3 {
        /// Smallest cosine between the shading normal and the way back to the viewer [D].
        const MIN_FACING: f64 = 0.05;
        let t = self.tris[ti as usize];
        let (a, b, c) = (
            self.positions[t[0] as usize],
            self.positions[t[1] as usize],
            self.positions[t[2] as usize],
        );
        let face = (b - a).cross(c - a);
        let face = if face.norm() > 1e-18 { face.normalized() } else { -d };
        let face = if face.dot(d) > 0.0 { -face } else { face };
        let (na, nb, nc) = (
            self.normals[t[0] as usize],
            self.normals[t[1] as usize],
            self.normals[t[2] as usize],
        );
        let n = na * (1.0 - u - v) + nb * u + nc * v;
        if n.norm() < 1e-12 {
            return face;
        }
        let n = n.normalized();
        let n = if n.dot(face) < 0.0 { -n } else { n };
        if -n.dot(d) < MIN_FACING {
            face
        } else {
            n
        }
    }

    /// Möller–Trumbore, two-sided: (t, u, v).
    fn hit_tri(&self, ti: u32, ray: &Ray, t_min: f64, t_max: f64) -> Option<(f64, f64, f64)> {
        let t = self.tris[ti as usize];
        let a = self.positions[t[0] as usize];
        let e1 = self.positions[t[1] as usize] - a;
        let e2 = self.positions[t[2] as usize] - a;
        let p = ray.d.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-14 {
            return None;
        }
        let inv = 1.0 / det;
        let s = ray.o - a;
        let u = s.dot(p) * inv;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = s.cross(e1);
        let v = ray.d.dot(q) * inv;
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        let tt = e2.dot(q) * inv;
        (tt > t_min && tt < t_max).then_some((tt, u, v))
    }
}

/// Build the subtree over `order[lo..hi]`, appending nodes; returns its index.
fn build(nodes: &mut Vec<Node>, order: &mut [u32], boxes: &[Aabb], centres: &[V3], lo: usize, hi: usize) -> u32 {
    let here = nodes.len() as u32;
    let bounds = order[lo..hi].iter().fold(Aabb::EMPTY, |b, &i| b.union(boxes[i as usize]));
    nodes.push(Node {
        bounds,
        first_or_right: lo as u32,
        count: (hi - lo) as u32,
    });
    let n = hi - lo;
    if n <= LEAF_MAX {
        return here;
    }
    let cb = order[lo..hi].iter().fold(Aabb::EMPTY, |b, &i| {
        let c = centres[i as usize];
        b.union(Aabb { lo: c, hi: c })
    });
    // Best split over the three axes by the surface-area heuristic.
    let mut best: Option<(f64, usize, f64)> = None;
    for k in 0..3 {
        let (a0, a1) = (axis(cb.lo, k), axis(cb.hi, k));
        if a1 - a0 < 1e-12 {
            continue;
        }
        let mut bin_box = [Aabb::EMPTY; BINS];
        let mut bin_n = [0usize; BINS];
        let scale = BINS as f64 / (a1 - a0);
        for &i in &order[lo..hi] {
            let b = (((axis(centres[i as usize], k) - a0) * scale) as usize).min(BINS - 1);
            bin_n[b] += 1;
            bin_box[b] = bin_box[b].union(boxes[i as usize]);
        }
        for split in 1..BINS {
            let (mut lb, mut rb) = (Aabb::EMPTY, Aabb::EMPTY);
            let (mut ln, mut rn) = (0usize, 0usize);
            for b in 0..split {
                lb = lb.union(bin_box[b]);
                ln += bin_n[b];
            }
            for b in split..BINS {
                rb = rb.union(bin_box[b]);
                rn += bin_n[b];
            }
            if ln == 0 || rn == 0 {
                continue;
            }
            let cost = area(&lb) * ln as f64 + area(&rb) * rn as f64;
            if best.is_none_or(|(c, _, _)| cost < c) {
                best = Some((cost, k, a0 + split as f64 / scale));
            }
        }
    }
    let mid = match best {
        Some((cost, k, at)) if cost < area(&bounds) * n as f64 => {
            let mut i = lo;
            let mut j = hi;
            while i < j {
                if axis(centres[order[i] as usize], k) < at {
                    i += 1;
                } else {
                    j -= 1;
                    order.swap(i, j);
                }
            }
            i
        }
        // No split pays off (or all centres coincide): split the middle so leaves stay small.
        _ => lo + n / 2,
    };
    let mid = if mid == lo || mid == hi { lo + n / 2 } else { mid };
    build(nodes, order, boxes, centres, lo, mid);
    let right = build(nodes, order, boxes, centres, mid, hi);
    let node = &mut nodes[here as usize];
    node.first_or_right = right;
    node.count = 0;
    here
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit cube of 12 triangles centred at `c`.
    fn cube(c: V3) -> TriMesh {
        let mut p = Vec::new();
        for i in 0..8 {
            p.push(c + V3::new(
                if i & 1 == 0 { -0.5 } else { 0.5 },
                if i & 2 == 0 { -0.5 } else { 0.5 },
                if i & 4 == 0 { -0.5 } else { 0.5 },
            ));
        }
        let n: Vec<V3> = p.iter().map(|&v| (v - c).normalized()).collect();
        let faces = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
        let mut tris = Vec::new();
        for f in faces {
            tris.push([f[0], f[1], f[2]]);
            tris.push([f[0], f[2], f[3]]);
        }
        TriMesh::new(p, n, tris)
    }

    #[test]
    fn rays_hit_the_near_face() {
        let m = cube(V3::new(3.0, 0.0, 0.0));
        let r = Ray {
            o: V3::ZERO,
            d: V3::new(1.0, 0.0, 0.0),
        };
        let h = m.intersect(&r, 1e-9, 100.0).unwrap();
        assert!((h.t - 2.5).abs() < 1e-9, "{}", h.t);
        let miss = Ray {
            o: V3::ZERO,
            d: V3::new(0.0, 1.0, 0.0),
        };
        assert!(m.intersect(&miss, 1e-9, 100.0).is_none());
    }

    #[test]
    fn bvh_agrees_with_brute_force() {
        // Many small cubes: every ray's nearest hit equals the brute-force one.
        let mut p = Vec::new();
        let mut n = Vec::new();
        let mut tris = Vec::new();
        for i in 0..200 {
            let c = V3::new((i % 10) as f64 * 1.3, ((i / 10) % 5) as f64 * 1.1, (i / 50) as f64 * 1.7);
            let k = cube(c);
            let base = p.len() as u32;
            p.extend(k.positions);
            n.extend(k.normals);
            tris.extend(k.tris.iter().map(|t| [t[0] + base, t[1] + base, t[2] + base]));
        }
        let m = TriMesh::new(p.clone(), n.clone(), tris.clone());
        let brute = TriMesh {
            nodes: vec![Node {
                bounds: m.bounds(),
                first_or_right: 0,
                count: tris.len() as u32,
            }],
            order: (0..tris.len() as u32).collect(),
            positions: p,
            normals: n,
            tris,
        };
        for i in 0..500 {
            let a = i as f64 * 0.37;
            let r = Ray {
                o: V3::new(-5.0, 2.0 + a.sin(), 3.0 + a.cos()),
                d: V3::new(1.0, 0.3 * (a * 1.7).sin(), 0.3 * (a * 0.9).cos()).normalized(),
            };
            let a_hit = m.intersect(&r, 1e-9, 1e9).map(|h| h.t);
            let b_hit = brute.intersect(&r, 1e-9, 1e9).map(|h| h.t);
            assert_eq!(a_hit.map(|t| (t * 1e9).round()), b_hit.map(|t| (t * 1e9).round()), "ray {i}");
        }
    }

    fn cubes(n: usize) -> (Vec<V3>, Vec<V3>, Vec<[u32; 3]>) {
        let (mut p, mut nn, mut tris) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..n {
            let c = V3::new((i % 10) as f64 * 1.3, ((i / 10) % 5) as f64 * 1.1, (i / 50) as f64 * 1.7);
            let k = cube(c);
            let base = p.len() as u32;
            p.extend(k.positions);
            nn.extend(k.normals);
            tris.extend(k.tris.iter().map(|t| [t[0] + base, t[1] + base, t[2] + base]));
        }
        (p, nn, tris)
    }

    /// Refitted at the positions it was built for, the tree is the built one.
    #[test]
    fn refit_at_the_build_positions_is_the_built_tree() {
        let (p, n, tris) = cubes(120);
        let topo = Topology::build(&p, tris.clone());
        let built = TriMesh::new(p.clone(), n.clone(), tris);
        let refit = TriMesh::refit(&topo, p, n);
        assert_eq!(built.order, refit.order);
        assert_eq!(built.nodes.len(), refit.nodes.len());
        for (a, b) in built.nodes.iter().zip(&refit.nodes) {
            assert_eq!((a.first_or_right, a.count), (b.first_or_right, b.count));
            assert_eq!((a.bounds.lo, a.bounds.hi), (b.bounds.lo, b.bounds.hi));
        }
    }

    /// Refitted to a deformed copy (every vertex moved, shapes scattered), the
    /// nearest hits are the brute-force ones: refitting never loses a triangle.
    #[test]
    fn refit_after_deformation_agrees_with_brute_force() {
        let (p, n, tris) = cubes(200);
        let topo = Topology::build(&p, tris.clone());
        let moved: Vec<V3> = p
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let a = i as f64 * 0.61;
                V3::new(v.x * 0.8 + 0.4 * (v.y * 1.3).sin(), v.y + 0.7 * (v.z + a).cos(), v.z * 1.2 - 0.3 * a.sin())
            })
            .collect();
        let refit = TriMesh::refit(&topo, moved.clone(), n.clone());
        let brute = TriMesh {
            nodes: vec![Node {
                bounds: refit.bounds(),
                first_or_right: 0,
                count: tris.len() as u32,
            }],
            order: (0..tris.len() as u32).collect(),
            positions: moved,
            normals: n,
            tris,
        };
        for i in 0..800 {
            let a = i as f64 * 0.29;
            let r = Ray {
                o: V3::new(-6.0, 2.0 + 2.0 * a.sin(), 3.0 + 2.0 * a.cos()),
                d: V3::new(1.0, 0.35 * (a * 1.7).sin(), 0.35 * (a * 0.9).cos()).normalized(),
            };
            let a_hit = refit.intersect(&r, 1e-9, 1e9).map(|h| h.t);
            let b_hit = brute.intersect(&r, 1e-9, 1e9).map(|h| h.t);
            assert_eq!(a_hit.map(|t| (t * 1e9).round()), b_hit.map(|t| (t * 1e9).round()), "ray {i}");
        }
    }
}
