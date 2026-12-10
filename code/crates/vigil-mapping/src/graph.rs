//! SE(2) pose-graph optimisation by Gauss-Newton (G. Grisetti, R. Kümmerle,
//! C. Stachniss, W. Burgard, "A tutorial on graph-based SLAM", IEEE ITS
//! Magazine 2010, §IV, with the SE(2) error and Jacobians of its eq. 30–33).
//!
//! Nodes are keyframe poses; an edge says "j seen from i is z" with an
//! information matrix. Loop-closure edges carry a Huber kernel so one wrong
//! closure cannot drag the whole map. The first node is held fixed: it is the
//! map frame's origin (the dock where mapping started).

use crate::geom::{cholesky_solve, wrap, Se2};

#[derive(Clone, Copy, Debug)]
pub struct Edge {
    pub i: usize,
    pub j: usize,
    /// Pose of j in i's frame.
    pub z: Se2,
    /// Information (inverse covariance) of z.
    pub info: [[f64; 3]; 3],
    /// Huber threshold on the Mahalanobis distance (None: plain least squares).
    pub huber: Option<f64>,
}

fn rot_t(th: f64) -> [[f64; 2]; 2] {
    let (s, c) = th.sin_cos();
    [[c, s], [-s, c]]
}

fn mul22(a: [[f64; 2]; 2], b: [[f64; 2]; 2]) -> [[f64; 2]; 2] {
    [
        [a[0][0] * b[0][0] + a[0][1] * b[1][0], a[0][0] * b[0][1] + a[0][1] * b[1][1]],
        [a[1][0] * b[0][0] + a[1][1] * b[1][0], a[1][0] * b[0][1] + a[1][1] * b[1][1]],
    ]
}

/// Error of an edge and its Jacobians with respect to node i and node j.
fn linearise(xi: &Se2, xj: &Se2, z: &Se2) -> ([f64; 3], [[f64; 3]; 3], [[f64; 3]; 3]) {
    let rzt = rot_t(z.th);
    let rit = rot_t(xi.th);
    let dt = [xj.x - xi.x, xj.y - xi.y];
    let rzrit = mul22(rzt, rit);
    let local = [rit[0][0] * dt[0] + rit[0][1] * dt[1], rit[1][0] * dt[0] + rit[1][1] * dt[1]];
    let et = [
        rzt[0][0] * (local[0] - z.x) + rzt[0][1] * (local[1] - z.y),
        rzt[1][0] * (local[0] - z.x) + rzt[1][1] * (local[1] - z.y),
    ];
    let e = [et[0], et[1], wrap(xj.th - xi.th - z.th)];
    // d(R_i^T)/dθ_i
    let (s, c) = xi.th.sin_cos();
    let drit = [[-s, c], [-c, -s]];
    let d = mul22(rzt, drit);
    let dd = [d[0][0] * dt[0] + d[0][1] * dt[1], d[1][0] * dt[0] + d[1][1] * dt[1]];
    let a = [
        [-rzrit[0][0], -rzrit[0][1], dd[0]],
        [-rzrit[1][0], -rzrit[1][1], dd[1]],
        [0.0, 0.0, -1.0],
    ];
    let b = [[rzrit[0][0], rzrit[0][1], 0.0], [rzrit[1][0], rzrit[1][1], 0.0], [0.0, 0.0, 1.0]];
    (e, a, b)
}

/// Result of an optimisation.
#[derive(Clone, Copy, Debug)]
pub struct Solved {
    pub iterations: usize,
    pub initial_chi2: f64,
    pub final_chi2: f64,
}

pub fn chi2(nodes: &[Se2], edges: &[Edge]) -> f64 {
    edges
        .iter()
        .map(|ed| {
            let (e, _, _) = linearise(&nodes[ed.i], &nodes[ed.j], &ed.z);
            let mut s = 0.0;
            for a in 0..3 {
                for b in 0..3 {
                    s += e[a] * ed.info[a][b] * e[b];
                }
            }
            s
        })
        .sum()
}

/// Optimise `nodes` in place; node 0 fixed.
pub fn optimise(nodes: &mut [Se2], edges: &[Edge], max_iters: usize) -> Solved {
    let n = nodes.len();
    let initial = chi2(nodes, edges);
    let mut iterations = 0;
    if n < 2 {
        return Solved {
            iterations,
            initial_chi2: initial,
            final_chi2: initial,
        };
    }
    let dim = 3 * n;
    for _ in 0..max_iters {
        iterations += 1;
        let mut h = vec![0.0f64; dim * dim];
        let mut bvec = vec![0.0f64; dim];
        for ed in edges {
            let (e, a, b) = linearise(&nodes[ed.i], &nodes[ed.j], &ed.z);
            let mut info = ed.info;
            if let Some(k) = ed.huber {
                let mut m2 = 0.0;
                for p in 0..3 {
                    for q in 0..3 {
                        m2 += e[p] * ed.info[p][q] * e[q];
                    }
                }
                let m = m2.sqrt();
                if m > k {
                    let w = k / m;
                    for row in info.iter_mut() {
                        for v in row.iter_mut() {
                            *v *= w;
                        }
                    }
                }
            }
            // H blocks: A^T Ω A, A^T Ω B, B^T Ω A, B^T Ω B; b: A^T Ω e, B^T Ω e.
            let mut oa = [[0.0; 3]; 3];
            let mut ob = [[0.0; 3]; 3];
            let mut oe = [0.0; 3];
            for p in 0..3 {
                for q in 0..3 {
                    for k in 0..3 {
                        oa[p][q] += info[p][k] * a[k][q];
                        ob[p][q] += info[p][k] * b[k][q];
                    }
                    oe[p] += info[p][q] * e[q];
                }
            }
            let (bi, bj) = (3 * ed.i, 3 * ed.j);
            for p in 0..3 {
                for q in 0..3 {
                    let (mut haa, mut hab, mut hba, mut hbb) = (0.0, 0.0, 0.0, 0.0);
                    for k in 0..3 {
                        haa += a[k][p] * oa[k][q];
                        hab += a[k][p] * ob[k][q];
                        hba += b[k][p] * oa[k][q];
                        hbb += b[k][p] * ob[k][q];
                    }
                    h[(bi + p) * dim + bi + q] += haa;
                    h[(bi + p) * dim + bj + q] += hab;
                    h[(bj + p) * dim + bi + q] += hba;
                    h[(bj + p) * dim + bj + q] += hbb;
                }
                let (mut ba, mut bb) = (0.0, 0.0);
                for k in 0..3 {
                    ba += a[k][p] * oe[k];
                    bb += b[k][p] * oe[k];
                }
                bvec[bi + p] += ba;
                bvec[bj + p] += bb;
            }
        }
        // Fix node 0 (gauge) with a strong prior; damp the rest slightly.
        for p in 0..3 {
            h[p * dim + p] += 1e12;
        }
        for d in 0..dim {
            h[d * dim + d] += 1e-9;
        }
        let rhs: Vec<f64> = bvec.iter().map(|v| -v).collect();
        let Some(dx) = cholesky_solve(&mut h, &rhs, dim) else { break };
        let mut step = 0.0f64;
        for (k, node) in nodes.iter_mut().enumerate() {
            node.x += dx[3 * k];
            node.y += dx[3 * k + 1];
            node.th = wrap(node.th + dx[3 * k + 2]);
            step = step.max(dx[3 * k].abs()).max(dx[3 * k + 1].abs()).max(dx[3 * k + 2].abs());
        }
        if step < 1e-6 {
            break;
        }
    }
    Solved {
        iterations,
        initial_chi2: initial,
        final_chi2: chi2(nodes, edges),
    }
}

/// Information matrix from a covariance, None if singular.
pub fn info_of(cov: &[[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    crate::geom::inv3(cov)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square loop driven with a drifting heading: the loop closure pulls
    /// the last node back onto the first.
    #[test]
    fn loop_closure_removes_drift() {
        let truth: Vec<Se2> = (0..8)
            .map(|k| {
                let a = k as f64 * core::f64::consts::FRAC_PI_4;
                Se2::new(2.0 * a.cos(), 2.0 * a.sin(), a + core::f64::consts::FRAC_PI_2)
            })
            .collect();
        let info = [[400.0, 0.0, 0.0], [0.0, 400.0, 0.0], [0.0, 0.0, 2000.0]];
        let mut edges = Vec::new();
        let mut nodes = vec![truth[0]];
        for k in 1..8 {
            // Odometry with a 2° heading bias per step.
            let z = truth[k - 1].between(&truth[k]);
            let biased = Se2::new(z.x, z.y, z.th + 2f64.to_radians());
            edges.push(Edge { i: k - 1, j: k, z: biased, info, huber: None });
            let prev = *nodes.last().unwrap();
            nodes.push(prev.compose(&biased));
        }
        let drift_before = nodes[7].dist(&truth[7]);
        edges.push(Edge {
            i: 7,
            j: 0,
            z: truth[7].between(&truth[0]),
            info: [[4e4, 0.0, 0.0], [0.0, 4e4, 0.0], [0.0, 0.0, 2e5]],
            huber: Some(3.0),
        });
        let s = optimise(&mut nodes, &edges, 20);
        let drift_after = nodes[7].dist(&truth[7]);
        assert!(s.final_chi2 < s.initial_chi2);
        assert!(drift_after < 0.3 * drift_before, "{drift_before} -> {drift_after}");
    }
}
