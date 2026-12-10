//! Correlative scan matching (E. Olson, "Real-time correlative scan
//! matching", ICRA 2009) with a sub-cell Gauss-Newton refinement on the
//! interpolated field (S. Kohlbrecher et al., "A flexible and scalable SLAM
//! system with full 3D motion estimation" (Hector SLAM), SSRR 2011, §IV).
//!
//! The reference (earlier scans in their current pose estimates) becomes a
//! likelihood field: each cell holds `exp(−d²/2σ²)`, d the distance to the
//! nearest reference point. A candidate pose scores the log-likelihood of
//! the scan's points, each a mixture of that Gaussian and a uniform
//! "unexplained return" term. The search is exhaustive over a window around
//! the prior (translations on the field's own grid, rotations in steps that
//! move the farthest point by under one cell), so it cannot lock onto a
//! local optimum inside the window. The covariance follows Olson §III-D:
//! the likelihood-weighted spread of the candidates.

use crate::geom::{wrap, Se2};

/// Field resolution, metres [D: below the C1's 30 mm accuracy band, 2.5× finer than the 4 cm map].
pub const FIELD_RES_M: f64 = 0.025;
/// Field spread σ, metres [D: the C1's 10 mm range σ (vigil-sim) plus wall
/// roughness, beam footprint and the field's discretisation].
pub const FIELD_SIGMA_M: f64 = 0.05;
/// Weight of the uniform term in the per-point mixture [D].
pub const OUTLIER_P: f64 = 0.10;

#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct LikelihoodField {
    pub origin: [f64; 2],
    pub res: f64,
    pub w: usize,
    pub h: usize,
    /// The field on its grid (cell centres), for the exhaustive search.
    pub v: Vec<f32>,
    /// ln of the per-point mixture likelihood per cell (precomputed: the
    /// search adds these instead of taking a logarithm per lookup).
    lv: Vec<f32>,
    /// The reference points in buckets of `BUCKET_M`, for the exact field
    /// the refinement uses (interpolating the grid would pull every point
    /// onto the nearest cell centre: a bias of up to half a cell that does
    /// not average out when walls run along the grid).
    points: Vec<[f64; 2]>,
    buckets: Vec<Vec<u32>>,
    bw: usize,
    bh: usize,
}

/// Bucket size of the exact field, metres (≥ 2σ, so ±1 bucket covers ±3σ).
const BUCKET_M: f64 = 0.15;

impl LikelihoodField {
    /// Field over the reference points (world frame), with `margin` metres around them.
    pub fn build(points: &[[f64; 2]], margin: f64) -> LikelihoodField {
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for p in points {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        if points.is_empty() {
            lo = [0.0, 0.0];
            hi = [0.0, 0.0];
        }
        let res = FIELD_RES_M;
        let origin = [lo[0] - margin, lo[1] - margin];
        let w = (((hi[0] - lo[0]) + 2.0 * margin) / res).ceil() as usize + 1;
        let h = (((hi[1] - lo[1]) + 2.0 * margin) / res).ceil() as usize + 1;
        let mut v = vec![0.0f32; w * h];
        let r = (3.0 * FIELD_SIGMA_M / res).ceil() as i64;
        let inv2s2 = 1.0 / (2.0 * FIELD_SIGMA_M * FIELD_SIGMA_M);
        for p in points {
            let gx = (p[0] - origin[0]) / res;
            let gy = (p[1] - origin[1]) / res;
            let (cx, cy) = (gx.floor() as i64, gy.floor() as i64);
            for dy in -r..=r {
                for dx in -r..=r {
                    let (x, y) = (cx + dx, cy + dy);
                    if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
                        continue;
                    }
                    // Distance from the point to this cell's centre.
                    let ex = (x as f64 + 0.5 - gx) * res;
                    let ey = (y as f64 + 0.5 - gy) * res;
                    let val = (-(ex * ex + ey * ey) * inv2s2).exp() as f32;
                    let i = y as usize * w + x as usize;
                    if val > v[i] {
                        v[i] = val;
                    }
                }
            }
        }
        let bw = ((w as f64 * res) / BUCKET_M).ceil() as usize + 1;
        let bh = ((h as f64 * res) / BUCKET_M).ceil() as usize + 1;
        let mut buckets = vec![Vec::new(); bw * bh];
        for (k, p) in points.iter().enumerate() {
            let bx = ((p[0] - origin[0]) / BUCKET_M).floor();
            let by = ((p[1] - origin[1]) / BUCKET_M).floor();
            if bx >= 0.0 && by >= 0.0 && (bx as usize) < bw && (by as usize) < bh {
                buckets[by as usize * bw + bx as usize].push(k as u32);
            }
        }
        let lv = v.iter().map(|&x| log_l(x as f64) as f32).collect();
        LikelihoodField {
            origin,
            res,
            w,
            h,
            v,
            lv,
            points: points.to_vec(),
            buckets,
            bw,
            bh,
        }
    }

    /// The exact field at a world point: the Gaussian of the distance to the
    /// nearest reference point, and its gradient (per metre).
    pub fn exact(&self, p: [f64; 2]) -> (f64, [f64; 2]) {
        let bx = ((p[0] - self.origin[0]) / BUCKET_M).floor() as i64;
        let by = ((p[1] - self.origin[1]) / BUCKET_M).floor() as i64;
        let mut best = (f64::INFINITY, [0.0, 0.0]);
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (x, y) = (bx + dx, by + dy);
                if x < 0 || y < 0 || x as usize >= self.bw || y as usize >= self.bh {
                    continue;
                }
                for &k in &self.buckets[y as usize * self.bw + x as usize] {
                    let q = self.points[k as usize];
                    let d = [p[0] - q[0], p[1] - q[1]];
                    let d2 = d[0] * d[0] + d[1] * d[1];
                    if d2 < best.0 {
                        best = (d2, d);
                    }
                }
            }
        }
        if !best.0.is_finite() {
            return (0.0, [0.0, 0.0]);
        }
        let s2 = FIELD_SIGMA_M * FIELD_SIGMA_M;
        let v = (-best.0 / (2.0 * s2)).exp();
        (v, [-v * best.1[0] / s2, -v * best.1[1] / s2])
    }

    #[inline]
    fn at(&self, x: i64, y: i64) -> f32 {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            0.0
        } else {
            self.v[y as usize * self.w + x as usize]
        }
    }

    /// Bilinear value and gradient (per metre) at a world point.
    pub fn sample(&self, p: [f64; 2]) -> (f64, [f64; 2]) {
        let gx = (p[0] - self.origin[0]) / self.res - 0.5;
        let gy = (p[1] - self.origin[1]) / self.res - 0.5;
        let (x0, y0) = (gx.floor(), gy.floor());
        let (fx, fy) = (gx - x0, gy - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let v00 = self.at(x0, y0) as f64;
        let v10 = self.at(x0 + 1, y0) as f64;
        let v01 = self.at(x0, y0 + 1) as f64;
        let v11 = self.at(x0 + 1, y0 + 1) as f64;
        let v = v00 * (1.0 - fx) * (1.0 - fy) + v10 * fx * (1.0 - fy) + v01 * (1.0 - fx) * fy + v11 * fx * fy;
        let dx = ((v10 - v00) * (1.0 - fy) + (v11 - v01) * fy) / self.res;
        let dy = ((v01 - v00) * (1.0 - fx) + (v11 - v10) * fx) / self.res;
        (v, [dx, dy])
    }
}

/// Search window around the prior pose.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Window {
    pub xy_m: f64,
    pub th_rad: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Match {
    pub pose: Se2,
    /// Mean field value over the scan points at `pose`, 0–1: how well the
    /// scan agrees with the reference (1 = every point on a reference surface).
    pub quality: f64,
    /// Share of points within about 1.2σ of a reference surface.
    pub inlier_share: f64,
    /// Covariance of (x, y, θ) (Olson §III-D), floored at one search step.
    pub cov: [[f64; 3]; 3],
}

fn log_l(v: f64) -> f64 {
    (OUTLIER_P + (1.0 - OUTLIER_P) * v).ln()
}

/// Exhaustive search of `points` (robot frame) over `window` around `prior`,
/// then sub-cell refinement.
pub fn match_scan(field: &LikelihoodField, points: &[[f64; 2]], prior: Se2, window: Window) -> Option<Match> {
    if points.len() < 20 {
        return None;
    }
    let res = field.res;
    let r_max = points.iter().map(|p| (p[0] * p[0] + p[1] * p[1]).sqrt()).fold(0.0, f64::max).max(0.5);
    let dth = (res / r_max).min(0.5f64.to_radians());
    let n_th = (window.th_rad / dth).ceil() as i64;
    let n_xy = (window.xy_m / res).ceil() as i64;
    let side = (2 * n_xy + 1) as usize;
    let mut best = (f64::NEG_INFINITY, 0i64, 0i64, 0i64);
    // Per-candidate log-likelihoods, for the covariance.
    let mut scores: Vec<(f64, f64, f64, f64)> = Vec::with_capacity(side * side * (2 * n_th + 1) as usize);
    let mut idx: Vec<(i64, i64)> = Vec::with_capacity(points.len());
    let mut acc = vec![0.0f64; side * side];
    for k in -n_th..=n_th {
        let th = prior.th + k as f64 * dth;
        let (s, c) = th.sin_cos();
        idx.clear();
        for p in points {
            let wx = prior.x + c * p[0] - s * p[1];
            let wy = prior.y + s * p[0] + c * p[1];
            idx.push((
                ((wx - field.origin[0]) / res).floor() as i64,
                ((wy - field.origin[1]) / res).floor() as i64,
            ));
        }
        acc.iter_mut().for_each(|a| *a = 0.0);
        let outside = log_l(0.0);
        for &(ix, iy) in &idx {
            for (j, dy) in (-n_xy..=n_xy).enumerate() {
                let row = &mut acc[j * side..(j + 1) * side];
                let y = iy + dy;
                if y < 0 || y as usize >= field.h {
                    row.iter_mut().for_each(|a| *a += outside);
                    continue;
                }
                let base = y as usize * field.w;
                for (i, dx) in (-n_xy..=n_xy).enumerate() {
                    let x = ix + dx;
                    row[i] += if x < 0 || x as usize >= field.w { outside } else { field.lv[base + x as usize] as f64 };
                }
            }
        }
        for (j, dy) in (-n_xy..=n_xy).enumerate() {
            for (i, dx) in (-n_xy..=n_xy).enumerate() {
                let l = acc[j * side + i];
                scores.push((l, dx as f64 * res, dy as f64 * res, k as f64 * dth));
                if l > best.0 {
                    best = (l, dx, dy, k);
                }
            }
        }
    }
    let coarse = Se2::new(
        prior.x + best.1 as f64 * res,
        prior.y + best.2 as f64 * res,
        prior.th + best.3 as f64 * dth,
    );
    // Covariance: weights exp(l − l_max). Per-point likelihoods are treated
    // as independent, which overstates confidence; the floor below bounds it.
    let mut wsum = 0.0;
    let mut mean = [0.0f64; 3];
    let mut m2 = [[0.0f64; 3]; 3];
    for &(l, x, y, t) in &scores {
        let w = (l - best.0).exp();
        if w < 1e-12 {
            continue;
        }
        let v = [x, y, t];
        wsum += w;
        for a in 0..3 {
            mean[a] += w * v[a];
            for b in 0..3 {
                m2[a][b] += w * v[a] * v[b];
            }
        }
    }
    let mut cov = [[0.0f64; 3]; 3];
    for a in 0..3 {
        for b in 0..3 {
            cov[a][b] = m2[a][b] / wsum - mean[a] * mean[b] / (wsum * wsum);
        }
    }
    let floor = [res * res, res * res, dth * dth];
    for a in 0..3 {
        cov[a][a] = cov[a][a].max(floor[a]);
    }
    let pose = refine(field, points, coarse, 8);
    let (q, inl) = quality(field, points, &pose);
    Some(Match {
        pose,
        quality: q,
        inlier_share: inl,
        cov,
    })
}

/// A point is explained by the reference (an inlier) when its field value
/// exceeds this: within σ·√(2 ln 2) ≈ 5.9 cm of a reference surface
/// [D: the C1's 30 mm accuracy band plus half a 4 cm map cell's diagonal].
pub const INLIER_V: f64 = 0.5;

/// Mean field value and inlier share of `points` placed at `pose`.
pub fn quality(field: &LikelihoodField, points: &[[f64; 2]], pose: &Se2) -> (f64, f64) {
    let mut sum = 0.0;
    let mut inl = 0usize;
    for p in points {
        let (v, _) = field.exact(pose.apply(*p));
        sum += v;
        if v > INLIER_V {
            inl += 1;
        }
    }
    (sum / points.len() as f64, inl as f64 / points.len() as f64)
}

/// The `points` that `pose` puts within the inlier distance of the
/// reference (`INLIER_V`): the rest are returns the reference does not
/// explain (something not in the map, or the map out of date there).
pub fn inliers(field: &LikelihoodField, points: &[[f64; 2]], pose: &Se2) -> Vec<[f64; 2]> {
    points.iter().copied().filter(|p| field.exact(pose.apply(*p)).0 > INLIER_V).collect()
}

/// Gauss-Newton on Σ (1 − M(T·p))² over (x, y, θ) (Hector SLAM eq. 7–12),
/// Levenberg-Marquardt damped: a step that does not lower the cost is
/// retried with ten times the damping.
pub fn refine(field: &LikelihoodField, points: &[[f64; 2]], start: Se2, iters: usize) -> Se2 {
    let cost = |pose: &Se2| -> f64 {
        points
            .iter()
            .map(|p| {
                let (v, _) = field.exact(pose.apply(*p));
                (1.0 - v).powi(2)
            })
            .sum()
    };
    let mut pose = start;
    let mut c0 = cost(&pose);
    let mut lambda = 1e-3;
    for _ in 0..4 * iters {
        let (s, c) = pose.th.sin_cos();
        let mut h = [[0.0f64; 3]; 3];
        let mut g = [0.0f64; 3];
        for p in points {
            let (v, grad) = field.exact(pose.apply(*p));
            let r = 1.0 - v;
            // ∂(T·p)/∂θ
            let dpdth = [-s * p[0] - c * p[1], c * p[0] - s * p[1]];
            let j = [grad[0], grad[1], grad[0] * dpdth[0] + grad[1] * dpdth[1]];
            for a in 0..3 {
                g[a] += j[a] * r;
                for b in 0..3 {
                    h[a][b] += j[a] * j[b];
                }
            }
        }
        for (a, row) in h.iter_mut().enumerate() {
            row[a] += 1e-9 + lambda * row[a];
        }
        let Some(hi) = crate::geom::inv3(&h) else { break };
        let d: Vec<f64> = (0..3).map(|a| (0..3).map(|b| hi[a][b] * g[b]).sum()).collect();
        let cand = Se2::new(pose.x + d[0], pose.y + d[1], wrap(pose.th + d[2]));
        let c1 = cost(&cand);
        if c1 >= c0 {
            lambda *= 10.0;
            if lambda > 1e4 {
                break;
            }
            continue;
        }
        lambda = (lambda * 0.3).max(1e-6);
        let step = (d[0] * d[0] + d[1] * d[1]).sqrt();
        pose = cand;
        c0 = c1;
        if step < 1e-5 && d[2].abs() < 1e-5 {
            break;
        }
    }
    pose
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An L-shaped room corner sampled densely: the match recovers a known
    /// offset from a perturbed prior.
    #[test]
    fn recovers_offset_in_a_corner() {
        let mut world = Vec::new();
        for i in 0..200 {
            let t = i as f64 * 0.02;
            world.push([t, 0.0]);
            world.push([0.0, t]);
            world.push([4.0, t]);
            world.push([t, 3.0]);
        }
        let field = LikelihoodField::build(&world, 0.5);
        let truth = Se2::new(1.3, 1.1, 0.25);
        // The scan: world points seen from `truth`, in the robot frame.
        let inv = truth.inverse();
        let scan: Vec<[f64; 2]> = world.iter().step_by(3).map(|p| inv.apply(*p)).collect();
        let prior = Se2::new(1.42, 1.02, 0.25 - 4f64.to_radians());
        let m = match_scan(
            &field,
            &scan,
            prior,
            Window {
                xy_m: 0.2,
                th_rad: 8f64.to_radians(),
            },
        )
        .unwrap();
        assert!(m.pose.dist(&truth) < 0.01, "{:?}", m.pose);
        assert!(wrap(m.pose.th - truth.th).abs() < 0.3f64.to_radians(), "{:?}", m.pose);
        assert!(m.quality > 0.9, "{}", m.quality);
    }
}
