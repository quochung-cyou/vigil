//! Log-odds occupancy grid built from LiDAR rays (Thrun, Burgard & Fox,
//! *Probabilistic Robotics*, §9.2, inverse sensor model with ray casting).
//!
//! Inverse sensor model [D]: a return makes its cell occupied with p = 0.70
//! and every cell the ray crossed before it free with p = 0.40; log-odds are
//! clamped to ±4.6 (p 0.01–0.99) so the map can still change when furniture
//! moves. A cell is occupied above log-odds 0.8 and free below −0.8; between
//! the two, or never crossed by a ray, it is unknown.

pub const L_HIT: f32 = 0.847; // ln(0.70 / 0.30)
pub const L_MISS: f32 = -0.405; // ln(0.40 / 0.60)
pub const L_CLAMP: f32 = 4.6;
pub const L_OCC: f32 = 0.8;
pub const L_FREE: f32 = -0.8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    Unknown,
    Free,
    Occupied,
}

#[derive(Clone, Debug)]
pub struct Occupancy {
    pub origin: [f64; 2],
    pub res: f64,
    pub w: usize,
    pub h: usize,
    pub logodds: Vec<f32>,
    /// Time each cell was first crossed or hit, seconds (NaN: never).
    pub first_seen_s: Vec<f32>,
}

impl Occupancy {
    pub fn new(min: [f64; 2], max: [f64; 2], res: f64) -> Self {
        let w = ((max[0] - min[0]) / res).ceil() as usize;
        let h = ((max[1] - min[1]) / res).ceil() as usize;
        Occupancy {
            origin: min,
            res,
            w,
            h,
            logodds: vec![0.0; w * h],
            first_seen_s: vec![f32::NAN; w * h],
        }
    }

    pub fn cell_of(&self, p: [f64; 2]) -> Option<(usize, usize)> {
        let cx = ((p[0] - self.origin[0]) / self.res).floor();
        let cy = ((p[1] - self.origin[1]) / self.res).floor();
        (cx >= 0.0 && cy >= 0.0 && (cx as usize) < self.w && (cy as usize) < self.h).then(|| (cx as usize, cy as usize))
    }

    pub fn centre_of(&self, c: (usize, usize)) -> [f64; 2] {
        [
            self.origin[0] + (c.0 as f64 + 0.5) * self.res,
            self.origin[1] + (c.1 as f64 + 0.5) * self.res,
        ]
    }

    pub fn state(&self, c: (usize, usize)) -> Cell {
        let l = self.logodds[c.1 * self.w + c.0];
        if self.first_seen_s[c.1 * self.w + c.0].is_nan() {
            Cell::Unknown
        } else if l >= L_OCC {
            Cell::Occupied
        } else if l <= L_FREE {
            Cell::Free
        } else {
            Cell::Unknown
        }
    }

    fn touch(&mut self, i: usize, dl: f32, t: f32) {
        self.logodds[i] = (self.logodds[i] + dl).clamp(-L_CLAMP, L_CLAMP);
        if self.first_seen_s[i].is_nan() {
            self.first_seen_s[i] = t;
        }
    }

    /// Integrate one ray from `from` to the return at `to` (world metres):
    /// cells crossed become freer, the return's cell more occupied.
    pub fn integrate_ray(&mut self, from: [f64; 2], to: [f64; 2], t: f32) {
        let Some(end) = self.cell_of(to) else { return };
        let mut cells = Vec::with_capacity(256);
        self.traverse(from, to, &mut cells);
        for &(x, y) in &cells {
            if (x, y) == end {
                break;
            }
            self.touch(y * self.w + x, L_MISS, t);
        }
        self.touch(end.1 * self.w + end.0, L_HIT, t);
    }

    /// Cells crossed by the segment a→b (Amanatides & Woo 1987 voxel traversal).
    pub fn traverse(&self, a: [f64; 2], b: [f64; 2], out: &mut Vec<(usize, usize)>) {
        out.clear();
        let g = |p: [f64; 2]| [(p[0] - self.origin[0]) / self.res, (p[1] - self.origin[1]) / self.res];
        let (ga, gb) = (g(a), g(b));
        let mut c = [ga[0].floor() as i64, ga[1].floor() as i64];
        let end = [gb[0].floor() as i64, gb[1].floor() as i64];
        let d = [gb[0] - ga[0], gb[1] - ga[1]];
        let step = [d[0].signum() as i64, d[1].signum() as i64];
        let mut t_max = [0.0f64; 2];
        let mut t_delta = [f64::INFINITY; 2];
        for k in 0..2 {
            if d[k] != 0.0 {
                let next = if d[k] > 0.0 { c[k] as f64 + 1.0 } else { c[k] as f64 };
                t_max[k] = (next - ga[k]) / d[k];
                t_delta[k] = 1.0 / d[k].abs();
            } else {
                t_max[k] = f64::INFINITY;
            }
        }
        let n_max = (end[0] - c[0]).abs() + (end[1] - c[1]).abs() + 1;
        for _ in 0..n_max {
            if c[0] >= 0 && c[1] >= 0 && (c[0] as usize) < self.w && (c[1] as usize) < self.h {
                out.push((c[0] as usize, c[1] as usize));
            }
            if c == end {
                break;
            }
            if t_max[0] < t_max[1] {
                c[0] += step[0];
                t_max[0] += t_delta[0];
            } else {
                c[1] += step[1];
                t_max[1] += t_delta[1];
            }
        }
    }

    /// Bounding box of every cell ever observed, as cell ranges [x0, y0, x1, y1).
    pub fn observed_bounds(&self) -> Option<[usize; 4]> {
        let mut b = [usize::MAX, usize::MAX, 0, 0];
        for y in 0..self.h {
            for x in 0..self.w {
                if !self.first_seen_s[y * self.w + x].is_nan() {
                    b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
                }
            }
        }
        (b[0] != usize::MAX).then_some(b)
    }

    /// Copy of the cells inside `[x0, y0, x1, y1)`, with the origin moved.
    pub fn crop(&self, b: [usize; 4]) -> Occupancy {
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        let mut out = Occupancy {
            origin: [self.origin[0] + b[0] as f64 * self.res, self.origin[1] + b[1] as f64 * self.res],
            res: self.res,
            w,
            h,
            logodds: vec![0.0; w * h],
            first_seen_s: vec![f32::NAN; w * h],
        };
        for y in 0..h {
            for x in 0..w {
                let i = (b[1] + y) * self.w + b[0] + x;
                out.logodds[y * w + x] = self.logodds[i];
                out.first_seen_s[y * w + x] = self.first_seen_s[i];
            }
        }
        out
    }

    pub fn count(&self, s: Cell) -> usize {
        (0..self.h)
            .flat_map(|y| (0..self.w).map(move |x| (x, y)))
            .filter(|&c| self.state(c) == s)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ray_frees_its_path_and_marks_its_end() {
        let mut g = Occupancy::new([0.0, 0.0], [4.0, 4.0], 0.05);
        for _ in 0..3 {
            g.integrate_ray([0.52, 2.02], [3.02, 2.02], 1.0);
        }
        assert_eq!(g.state(g.cell_of([3.02, 2.02]).unwrap()), Cell::Occupied);
        assert_eq!(g.state(g.cell_of([1.5, 2.02]).unwrap()), Cell::Free);
        assert_eq!(g.state(g.cell_of([1.5, 3.0]).unwrap()), Cell::Unknown);
        let mut cells = Vec::new();
        g.traverse([0.1, 0.1], [0.9, 0.42], &mut cells);
        // Contiguous 4-connected walk from start to end cell.
        assert_eq!(cells.first(), Some(&(2, 2)));
        assert_eq!(cells.last(), Some(&(18, 8)));
        for w in cells.windows(2) {
            let d = (w[0].0 as i64 - w[1].0 as i64).abs() + (w[0].1 as i64 - w[1].1 as i64).abs();
            assert_eq!(d, 1);
        }
    }
}
