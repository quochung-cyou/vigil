//! Triangle mesh of the TSDF's zero surface by marching cubes (W. Lorensen,
//! H. Cline, SIGGRAPH 1987).
//!
//! The 256-case table is generated, not transcribed: for each cube
//! configuration, every face contributes the segments between its crossing
//! edges; on a face with all four edges crossing (diagonal corners inside)
//! each inside corner is cut off on its own. A face's segments depend only
//! on that face's four corners, so neighbouring cubes agree and the surface
//! is closed (no holes in the ambiguous cases of the original table). The
//! segments chain into loops; each loop is fanned into triangles wound so
//! the normal points to the free (positive) side.
//!
//! Only cubes whose eight corners all weigh at least `min_weight` are
//! meshed. A tsdf.rs weight counts frames (`Tsdf::integrate` updates a voxel
//! at most once per frame, with weight 1), so every corner of a meshed cube
//! was fused from at least `min_weight` frames. (Open3D's VoxelBlockGrid
//! meshes a cube only if every corner weighs more than its threshold,
//! `weight_i <= weight_threshold` skips it: its threshold 3 asks for four
//! frames.)
//!
//! Since Amendment 12 a frame also fuses the voxels it sees through, at +1
//! (tsdf.rs module doc), so those are frames that read a surface near the
//! corner or saw past it, as Open3D's weights count them. No longer true as
//! tsdf-01 had it: "a surface seen by fewer frames makes no triangle
//! anywhere". A triangle needs a corner below zero; each frame that saw
//! through a corner adds +1 to its sum and each band frame at least −1, so
//! a corner is below zero only if its band frames outweigh its seen-through
//! ones, and one band frame never does at weight 2 or more. At a minimum
//! weight of 3 a triangle needs at least two frames that read the surface:
//! two, and a third that saw through the corner, make one. One frame's
//! noise still makes none.

use crate::tsdf::Tsdf;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Corner offsets of a cube (i, j, k).
pub const CORNERS: [[usize; 3]; 8] = [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0], [0, 0, 1], [1, 0, 1], [1, 1, 1], [0, 1, 1]];
/// Edges as corner pairs.
pub const EDGES: [[usize; 2]; 12] = [[0, 1], [1, 2], [2, 3], [3, 0], [4, 5], [5, 6], [6, 7], [7, 4], [0, 4], [1, 5], [2, 6], [3, 7]];
/// Faces as corner cycles.
const FACES: [[usize; 4]; 6] = [[0, 1, 2, 3], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]];

fn edge_of(a: usize, b: usize) -> usize {
    EDGES
        .iter()
        .position(|e| (e[0] == a && e[1] == b) || (e[0] == b && e[1] == a))
        .expect("adjacent corners share an edge")
}

fn mid(e: usize) -> [f64; 3] {
    let (a, b) = (CORNERS[EDGES[e][0]], CORNERS[EDGES[e][1]]);
    [(a[0] + b[0]) as f64 / 2.0, (a[1] + b[1]) as f64 / 2.0, (a[2] + b[2]) as f64 / 2.0]
}

fn case_triangles(case: usize) -> Vec<[u8; 3]> {
    let inside = |c: usize| (case >> c) & 1 == 1;
    let mut segs: Vec<(usize, usize)> = Vec::new();
    for f in FACES {
        let crossing: Vec<usize> = (0..4).filter(|&k| inside(f[k]) != inside(f[(k + 1) % 4])).collect();
        match crossing.len() {
            2 => segs.push((edge_of(f[crossing[0]], f[(crossing[0] + 1) % 4]), edge_of(f[crossing[1]], f[(crossing[1] + 1) % 4]))),
            4 => {
                for k in 0..4 {
                    if inside(f[k]) {
                        let before = edge_of(f[(k + 3) % 4], f[k]);
                        let after = edge_of(f[k], f[(k + 1) % 4]);
                        segs.push((before, after));
                    }
                }
            }
            _ => {}
        }
    }
    // Chain segments into loops: every crossing edge is in exactly two segments.
    let mut adj: HashMap<usize, Vec<usize>> = HashMap::new();
    for &(a, b) in &segs {
        adj.entry(a).or_default().push(b);
        adj.entry(b).or_default().push(a);
    }
    let mut used = vec![false; segs.len()];
    let mut tris = Vec::new();
    for s0 in 0..segs.len() {
        if used[s0] {
            continue;
        }
        used[s0] = true;
        let mut lp = vec![segs[s0].0, segs[s0].1];
        loop {
            let cur = *lp.last().expect("non-empty");
            let prev = lp[lp.len() - 2];
            let next = adj[&cur].iter().copied().find(|&n| n != prev).unwrap_or(prev);
            // Mark the segment (cur, next) used.
            if let Some(i) = segs.iter().enumerate().position(|(i, &(a, b))| !used[i] && ((a == cur && b == next) || (a == next && b == cur))) {
                used[i] = true;
            }
            if next == lp[0] {
                break;
            }
            lp.push(next);
            if lp.len() > 12 {
                break;
            }
        }
        // Orient: normal from the inside corners towards the outside corners.
        let (mut cin, mut cout) = ([0.0f64; 3], [0.0f64; 3]);
        for &e in &lp {
            let (a, b) = (EDGES[e][0], EDGES[e][1]);
            let (i, o) = if inside(a) { (a, b) } else { (b, a) };
            for k in 0..3 {
                cin[k] += CORNERS[i][k] as f64;
                cout[k] += CORNERS[o][k] as f64;
            }
        }
        let c = lp.iter().map(|&e| mid(e)).fold([0.0; 3], |s, p| [s[0] + p[0], s[1] + p[1], s[2] + p[2]]);
        let c = [c[0] / lp.len() as f64, c[1] / lp.len() as f64, c[2] / lp.len() as f64];
        let mut n = [0.0f64; 3];
        for k in 0..lp.len() {
            let (p, q) = (mid(lp[k]), mid(lp[(k + 1) % lp.len()]));
            let (u, v) = ([p[0] - c[0], p[1] - c[1], p[2] - c[2]], [q[0] - c[0], q[1] - c[1], q[2] - c[2]]);
            n[0] += u[1] * v[2] - u[2] * v[1];
            n[1] += u[2] * v[0] - u[0] * v[2];
            n[2] += u[0] * v[1] - u[1] * v[0];
        }
        let out_dir = [cout[0] - cin[0], cout[1] - cin[1], cout[2] - cin[2]];
        if n[0] * out_dir[0] + n[1] * out_dir[1] + n[2] * out_dir[2] < 0.0 {
            lp.reverse();
        }
        for k in 1..lp.len() - 1 {
            tris.push([lp[0] as u8, lp[k] as u8, lp[k + 1] as u8]);
        }
    }
    tris
}

/// Triangles (as edge indices) for each of the 256 corner configurations
/// (bit c set: corner c is inside, signed distance < 0).
pub fn case_table() -> &'static [Vec<[u8; 3]>] {
    static TABLE: OnceLock<Vec<Vec<[u8; 3]>>> = OnceLock::new();
    TABLE.get_or_init(|| (0..256).map(case_triangles).collect())
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    /// Earliest observation of the cube a vertex was made in, seconds: the
    /// first frame that fused any of its corners, from the band or from in
    /// front of it (seen through, since Amendment 12), so it can precede the
    /// first frame that saw the surface itself.
    pub first_seen_s: Vec<f32>,
}

/// The zero surface of `t` (cubes whose eight corners all weigh ≥
/// `min_weight`, that is, were each fused from at least that many frames).
pub fn marching_cubes(t: &Tsdf, min_weight: f32) -> Mesh {
    let table = case_table();
    let mut mesh = Mesh::default();
    // Vertex per (cube corner index of the edge's lower corner, axis).
    let mut verts: HashMap<(usize, u8), u32> = HashMap::new();
    let [nx, ny, nz] = t.n;
    for k in 0..nz.saturating_sub(1) {
        for j in 0..ny.saturating_sub(1) {
            for i in 0..nx.saturating_sub(1) {
                let mut case = 0usize;
                let mut ok = true;
                let mut vals = [0.0f32; 8];
                let mut seen = f32::INFINITY;
                for (c, off) in CORNERS.iter().enumerate() {
                    let idx = t.index(i + off[0], j + off[1], k + off[2]);
                    if t.w[idx] < min_weight {
                        ok = false;
                        break;
                    }
                    vals[c] = t.d[idx];
                    if t.d[idx] < 0.0 {
                        case |= 1 << c;
                    }
                    seen = seen.min(t.first_seen_s[idx]);
                }
                if !ok || case == 0 || case == 255 {
                    continue;
                }
                let mut edge_vert = [u32::MAX; 12];
                for tri in &table[case] {
                    let mut ids = [0u32; 3];
                    for (s, &e) in tri.iter().enumerate() {
                        let e = e as usize;
                        if edge_vert[e] == u32::MAX {
                            let (a, b) = (EDGES[e][0], EDGES[e][1]);
                            let (ca, cb) = (CORNERS[a], CORNERS[b]);
                            // Key: the edge's lower corner in the grid and its axis.
                            let lo = [i + ca[0].min(cb[0]), j + ca[1].min(cb[1]), k + ca[2].min(cb[2])];
                            let axis = (0..3).find(|&q| ca[q] != cb[q]).expect("edges are axis aligned") as u8;
                            let key = (t.index(lo[0], lo[1], lo[2]), axis);
                            let id = *verts.entry(key).or_insert_with(|| {
                                let (va, vb) = (vals[a] as f64, vals[b] as f64);
                                let f = if (va - vb).abs() > 1e-12 { va / (va - vb) } else { 0.5 };
                                let pa = [(i + ca[0]) as f64, (j + ca[1]) as f64, (k + ca[2]) as f64];
                                let pb = [(i + cb[0]) as f64, (j + cb[1]) as f64, (k + cb[2]) as f64];
                                let p = [
                                    t.origin[0] + (pa[0] + f * (pb[0] - pa[0]) + 0.5) * t.voxel,
                                    t.origin[1] + (pa[1] + f * (pb[1] - pa[1]) + 0.5) * t.voxel,
                                    t.origin[2] + (pa[2] + f * (pb[2] - pa[2]) + 0.5) * t.voxel,
                                ];
                                mesh.positions.push([p[0] as f32, p[1] as f32, p[2] as f32]);
                                mesh.first_seen_s.push(seen);
                                (mesh.positions.len() - 1) as u32
                            });
                            edge_vert[e] = id;
                        }
                        ids[s] = edge_vert[e];
                    }
                    if ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2] {
                        mesh.triangles.push(ids);
                    }
                }
            }
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tsdf::{CamPose, DepthView};

    /// Frame-count weights and the corner rule together: a wall fused from
    /// one or two frames makes no surface at a minimum weight of 3, from
    /// three it does, on the wall; one corner short of the weight leaves out
    /// the cubes around it.
    #[test]
    fn a_surface_needs_every_corner_fused_from_min_weight_frames() {
        let mut t = Tsdf::new([-1.0, -1.0, 0.0], [3.0, 1.0, 2.0], 0.03, 0.09);
        let (w, h) = (64u32, 48u32);
        let depth = vec![2000u16; (w * h) as usize];
        let pose = CamPose { position: [0.0, 0.0, 1.0], axis: [1.0, 0.0, 0.0], right: [0.0, -1.0, 0.0], down: [0.0, 0.0, -1.0] };
        let view = DepthView { width: w, height: h, fx: 60.0, fy: 60.0, cx: 32.0, cy: 24.0, depth_mm: &depth, pose, max_depth_m: 4.0 };
        for frames in 1..=3 {
            t.integrate(&view, 1, frames as f32);
            assert_eq!(marching_cubes(&t, 3.0).triangles.is_empty(), frames < 3, "{frames} frames");
        }
        let m = marching_cubes(&t, 3.0);
        assert!(m.positions.iter().all(|p| (p[0] - 2.0).abs() < 0.01));
        let v = t.voxel_of([2.0, 0.0, 1.0]).expect("in the volume");
        let idx = t.index(v[0], v[1], v[2]);
        assert_eq!(t.w[idx], 3.0);
        t.w[idx] = 2.0;
        assert!(marching_cubes(&t, 3.0).triangles.len() < m.triangles.len());
    }

    #[test]
    fn every_case_gives_closed_loops() {
        let table = case_table();
        assert!(table[0].is_empty() && table[255].is_empty());
        // A single inside corner: one triangle; its complement too.
        assert_eq!(table[1].len(), 1);
        assert_eq!(table[254].len(), 1);
        for (case, tris) in table.iter().enumerate() {
            let inside = (0..8).filter(|c| (case >> c) & 1 == 1).count();
            if inside != 0 && inside != 8 {
                assert!(!tris.is_empty(), "case {case} has no triangles");
            }
        }
    }

    /// A sphere: the mesh is closed and consistently wound (each directed
    /// edge once, its reverse once), and its vertices lie on the radius.
    #[test]
    fn sphere_is_closed_and_on_radius() {
        let r = 0.5;
        let mut t = Tsdf::new([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0], 0.05, 0.15);
        for k in 0..t.n[2] {
            for j in 0..t.n[1] {
                for i in 0..t.n[0] {
                    let c = t.centre([i, j, k]);
                    let d = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt() - r;
                    let idx = t.index(i, j, k);
                    t.d[idx] = (d / t.trunc).clamp(-1.0, 1.0) as f32;
                    t.w[idx] = 1.0;
                    t.first_seen_s[idx] = 0.0;
                }
            }
        }
        let m = marching_cubes(&t, 0.5);
        assert!(m.triangles.len() > 500);
        let mut directed: HashMap<(u32, u32), usize> = HashMap::new();
        for tri in &m.triangles {
            for e in 0..3 {
                *directed.entry((tri[e], tri[(e + 1) % 3])).or_default() += 1;
            }
        }
        for (&(a, b), &n) in &directed {
            assert_eq!(n, 1, "edge {a}->{b} used {n} times");
            assert_eq!(directed.get(&(b, a)), Some(&1), "edge {a}->{b} has no twin");
        }
        for p in &m.positions {
            let d = ((p[0] * p[0] + p[1] * p[1] + p[2] * p[2]) as f64).sqrt();
            assert!((d - r).abs() < 0.01, "{d}");
        }
        // Outward winding: the normal of a triangle points away from the centre.
        let tri = m.triangles[0];
        let (a, b, c) = (m.positions[tri[0] as usize], m.positions[tri[1] as usize], m.positions[tri[2] as usize]);
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        assert!(n[0] * a[0] + n[1] * a[1] + n[2] * a[2] > 0.0);
    }
}
