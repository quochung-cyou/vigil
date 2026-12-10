//! The map resampled into the "plan frame": the map frame turned so the
//! apartment's dominant wall direction lies along x. Indoor walls meet at
//! right angles in nearly every care home ("Manhattan world", J. Coughlan
//! and A. Yuille, ICCV 1999), so in the plan frame walls are axis-aligned
//! and rooms are found as rectangles.

use crate::geom::Se2;
use crate::occupancy::{Cell, Occupancy};
use core::f64::consts::FRAC_PI_2;

/// Dominant wall direction of the map, in [0, π/2): the peak of a
/// length-weighted histogram of local surface directions (consecutive scan
/// points of each keyframe less than 12 cm apart), folded modulo 90°.
pub fn dominant_direction(keyframes: &[(Se2, &[[f64; 2]])]) -> f64 {
    const BINS: usize = 180; // 0.5° over 90°
    let mut h = [0.0f64; BINS];
    for (pose, pts) in keyframes {
        for w in pts.windows(2) {
            let d = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
            let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
            if !(0.005..0.12).contains(&len) {
                continue;
            }
            let a = (d[1].atan2(d[0]) + pose.th).rem_euclid(FRAC_PI_2);
            let b = ((a / FRAC_PI_2) * BINS as f64).floor() as usize % BINS;
            h[b] += len;
        }
    }
    // Circular smoothing over ±2 bins, then the weighted circular mean around the peak.
    let s: Vec<f64> = (0..BINS)
        .map(|i| (-2i64..=2).map(|k| h[(i as i64 + k).rem_euclid(BINS as i64) as usize]).sum())
        .collect();
    let peak = (0..BINS).max_by(|&a, &b| s[a].total_cmp(&s[b])).unwrap_or(0);
    let (mut num, mut den) = (0.0, 0.0);
    for k in -4i64..=4 {
        let i = (peak as i64 + k).rem_euclid(BINS as i64) as usize;
        // Unwrapped angle of bin peak + k (may leave [0, 90°) near the ends).
        let a = (peak as f64 + k as f64 + 0.5) / BINS as f64 * FRAC_PI_2;
        num += h[i] * a;
        den += h[i];
    }
    if den > 0.0 {
        (num / den).rem_euclid(FRAC_PI_2)
    } else {
        0.0
    }
}

/// Turn between the map and plan frames: plan = R(−rot)·map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanFrame {
    pub rot: f64,
}

impl PlanFrame {
    pub fn to_plan(&self, p: [f64; 2]) -> [f64; 2] {
        let (s, c) = self.rot.sin_cos();
        [c * p[0] + s * p[1], -s * p[0] + c * p[1]]
    }
    pub fn to_map(&self, p: [f64; 2]) -> [f64; 2] {
        let (s, c) = self.rot.sin_cos();
        [c * p[0] - s * p[1], s * p[0] + c * p[1]]
    }
}

/// The occupancy resampled on a plan-frame grid (nearest cell).
#[derive(Clone, Debug)]
pub struct Raster {
    pub frame: PlanFrame,
    pub origin: [f64; 2],
    pub res: f64,
    pub w: usize,
    pub h: usize,
    pub cells: Vec<Cell>,
}

impl Raster {
    pub fn from_occupancy(occ: &Occupancy, frame: PlanFrame) -> Raster {
        let b = occ.observed_bounds().unwrap_or([0, 0, occ.w, occ.h]);
        let corners = [
            occ.centre_of((b[0], b[1])),
            occ.centre_of((b[2] - 1, b[1])),
            occ.centre_of((b[0], b[3] - 1)),
            occ.centre_of((b[2] - 1, b[3] - 1)),
        ];
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for c in corners {
            let p = frame.to_plan(c);
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let res = occ.res;
        let origin = [lo[0] - 2.0 * res, lo[1] - 2.0 * res];
        let w = ((hi[0] - lo[0]) / res).ceil() as usize + 4;
        let h = ((hi[1] - lo[1]) / res).ceil() as usize + 4;
        let mut cells = vec![Cell::Unknown; w * h];
        for y in 0..h {
            for x in 0..w {
                let p = [origin[0] + (x as f64 + 0.5) * res, origin[1] + (y as f64 + 0.5) * res];
                if let Some(c) = occ.cell_of(frame.to_map(p)) {
                    cells[y * w + x] = occ.state(c);
                }
            }
        }
        Raster { frame, origin, res, w, h, cells }
    }

    pub fn at(&self, x: usize, y: usize) -> Cell {
        self.cells[y * self.w + x]
    }

    pub fn centre(&self, x: usize, y: usize) -> [f64; 2] {
        [self.origin[0] + (x as f64 + 0.5) * self.res, self.origin[1] + (y as f64 + 0.5) * self.res]
    }

    pub fn cell_of(&self, p: [f64; 2]) -> Option<(usize, usize)> {
        let x = ((p[0] - self.origin[0]) / self.res).floor();
        let y = ((p[1] - self.origin[1]) / self.res).floor();
        (x >= 0.0 && y >= 0.0 && (x as usize) < self.w && (y as usize) < self.h).then(|| (x as usize, y as usize))
    }

    /// State at a plan-frame point (Unknown outside).
    pub fn state_at(&self, p: [f64; 2]) -> Cell {
        self.cell_of(p).map(|(x, y)| self.at(x, y)).unwrap_or(Cell::Unknown)
    }
}

/// Exact Euclidean distance transform (P. Felzenszwalb, D. Huttenlocher,
/// "Distance transforms of sampled functions", Theory of Computing 8, 2012):
/// squared distance, in cells², from every cell to the nearest cell where
/// `seed` is true. Columns first, then rows.
pub fn edt_squared(seed: &[bool], w: usize, h: usize) -> Vec<f64> {
    edt_nearest(seed, w, h).0
}

/// As `edt_squared`, with each cell's nearest seed cell (its index `y * w +
/// x`; meaningless where there is no seed at all): the feature transform, from
/// the same two passes (the 1-D transform's lower envelope names its parabola).
pub fn edt_nearest(seed: &[bool], w: usize, h: usize) -> (Vec<f64>, Vec<usize>) {
    const INF: f64 = 1e20;
    let mut f: Vec<f64> = seed.iter().map(|&s| if s { 0.0 } else { INF }).collect();
    // After the column pass: each cell's nearest seed row in its own column.
    let mut row_of = vec![0usize; w * h];
    let mut col = vec![0.0f64; h];
    for x in 0..w {
        for y in 0..h {
            col[y] = f[y * w + x];
        }
        let (r, at) = distance_1d(&col);
        for y in 0..h {
            f[y * w + x] = r[y];
            row_of[y * w + x] = at[y];
        }
    }
    let mut nearest = vec![0usize; w * h];
    for y in 0..h {
        let (r, at) = distance_1d(&f[y * w..(y + 1) * w]);
        f[y * w..(y + 1) * w].copy_from_slice(&r);
        for x in 0..w {
            nearest[y * w + x] = row_of[y * w + at[x]] * w + at[x];
        }
    }
    (f, nearest)
}

/// One-dimensional squared distance transform (Felzenszwalb & Huttenlocher,
/// Algorithm 1), and for each sample the sample whose parabola gives it.
fn distance_1d(f: &[f64]) -> (Vec<f64>, Vec<usize>) {
    const INF: f64 = 1e20;
    let n = f.len();
    let mut d = vec![0.0f64; n];
    let mut at = vec![0usize; n];
    if n == 0 {
        return (d, at);
    }
    let mut v = vec![0usize; n];
    let mut z = vec![0.0f64; n + 1];
    let mut k = 0usize;
    z[0] = -INF;
    z[1] = INF;
    let inter = |q: usize, p: usize| ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64)) / (2.0 * (q as f64 - p as f64));
    for q in 1..n {
        let mut s = inter(q, v[k]);
        while s <= z[k] {
            k -= 1;
            s = inter(q, v[k]);
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = INF;
    }
    k = 0;
    for (q, dq) in d.iter_mut().enumerate() {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let t = q as f64 - v[k] as f64;
        *dq = t * t + f[v[k]];
        at[q] = v[k];
    }
    (d, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both transforms against brute force. Squared cell distances are
    /// integers, exact in f64, so `edt_squared` equals the brute-force value
    /// bit for bit (as it did before `edt_nearest` took over its two passes),
    /// and the feature transform names a seed at exactly that distance.
    #[test]
    fn edt_matches_brute_force() {
        let (w, h) = (23, 17);
        let seeds = [(3usize, 4usize), (15, 2), (20, 14), (7, 12), (0, 16), (22, 0), (11, 8), (12, 8)];
        let mut seed = vec![false; w * h];
        for &(x, y) in &seeds {
            seed[y * w + x] = true;
        }
        let d = edt_squared(&seed, w, h);
        let (d2, nearest) = edt_nearest(&seed, w, h);
        assert_eq!(d, d2, "edt_squared is edt_nearest's distances");
        for y in 0..h {
            for x in 0..w {
                let brute = seeds
                    .iter()
                    .map(|&(sx, sy)| (x as f64 - sx as f64).powi(2) + (y as f64 - sy as f64).powi(2))
                    .fold(f64::INFINITY, f64::min);
                assert_eq!(d[y * w + x].to_bits(), brute.to_bits(), "({x},{y}) {} vs {brute}", d[y * w + x]);
                let n = nearest[y * w + x];
                assert!(seed[n], "({x},{y}) names no seed");
                let (nx, ny) = ((n % w) as f64, (n / w) as f64);
                assert_eq!((x as f64 - nx).powi(2) + (y as f64 - ny).powi(2), brute, "({x},{y})");
            }
        }
    }

    #[test]
    fn dominant_direction_of_a_turned_box() {
        let rot = 0.4f64;
        let mut pts = Vec::new();
        for i in 0..200 {
            pts.push([i as f64 * 0.02 - 2.0, 1.5]);
        }
        for i in 0..150 {
            pts.push([2.0, i as f64 * 0.02 - 1.5]);
        }
        let kf = [(Se2::new(0.0, 0.0, rot), pts.as_slice())];
        let d = dominant_direction(&kf);
        assert!((d - rot).abs() < 0.3f64.to_radians(), "{}", d.to_degrees());
    }
}
