//! Planar rigid transforms (SE(2)) and the small dense linear algebra the
//! pose graph needs. f64 throughout: SLAM composes thousands of transforms.

use core::f64::consts::PI;

/// A pose on the floor plan (or a relative transform): metres, radians.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Se2 {
    pub x: f64,
    pub y: f64,
    pub th: f64,
}

/// Wrap an angle to (-π, π].
pub fn wrap(a: f64) -> f64 {
    let mut x = (a + PI).rem_euclid(2.0 * PI) - PI;
    if x <= -PI {
        x += 2.0 * PI;
    }
    x
}

impl Se2 {
    pub const IDENTITY: Se2 = Se2 { x: 0.0, y: 0.0, th: 0.0 };

    pub fn new(x: f64, y: f64, th: f64) -> Self {
        Se2 { x, y, th: wrap(th) }
    }

    /// `self ⊕ b`: b expressed in self's frame, mapped to the parent frame.
    pub fn compose(&self, b: &Se2) -> Se2 {
        let (s, c) = self.th.sin_cos();
        Se2::new(self.x + c * b.x - s * b.y, self.y + s * b.x + c * b.y, self.th + b.th)
    }

    pub fn inverse(&self) -> Se2 {
        let (s, c) = self.th.sin_cos();
        Se2::new(-(c * self.x + s * self.y), s * self.x - c * self.y, -self.th)
    }

    /// The transform taking `self` to `b`: `self⁻¹ ⊕ b` (b in self's frame).
    pub fn between(&self, b: &Se2) -> Se2 {
        self.inverse().compose(b)
    }

    /// A point in this frame mapped to the parent frame.
    pub fn apply(&self, p: [f64; 2]) -> [f64; 2] {
        let (s, c) = self.th.sin_cos();
        [self.x + c * p[0] - s * p[1], self.y + s * p[0] + c * p[1]]
    }

    pub fn dist(&self, b: &Se2) -> f64 {
        ((self.x - b.x).powi(2) + (self.y - b.y).powi(2)).sqrt()
    }

    pub fn xy(&self) -> [f64; 2] {
        [self.x, self.y]
    }
}

/// Dense symmetric positive-definite solve `A x = b` by Cholesky (A is n×n,
/// row-major, overwritten). Returns None if A is not positive definite.
pub fn cholesky_solve(a: &mut [f64], b: &[f64], n: usize) -> Option<Vec<f64>> {
    for j in 0..n {
        let mut d = a[j * n + j];
        for k in 0..j {
            d -= a[j * n + k] * a[j * n + k];
        }
        if d <= 0.0 || !d.is_finite() {
            return None;
        }
        let d = d.sqrt();
        a[j * n + j] = d;
        for i in j + 1..n {
            let mut s = a[i * n + j];
            for k in 0..j {
                s -= a[i * n + k] * a[j * n + k];
            }
            a[i * n + j] = s / d;
        }
    }
    // Forward then back substitution with L (lower triangle of a).
    let mut y = b.to_vec();
    for i in 0..n {
        let mut s = y[i];
        for k in 0..i {
            s -= a[i * n + k] * y[k];
        }
        y[i] = s / a[i * n + i];
    }
    for i in (0..n).rev() {
        let mut s = y[i];
        for k in i + 1..n {
            s -= a[k * n + i] * y[k];
        }
        y[i] = s / a[i * n + i];
    }
    Some(y)
}

/// Inverse of a symmetric 3×3 matrix, None if singular.
pub fn inv3(m: &[[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if det.abs() < 1e-300 || !det.is_finite() {
        return None;
    }
    let i = 1.0 / det;
    Some([
        [
            (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * i,
            (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * i,
            (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * i,
        ],
        [
            (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * i,
            (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * i,
            (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * i,
        ],
        [
            (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * i,
            (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * i,
            (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * i,
        ],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_inverse_between() {
        let a = Se2::new(1.0, 2.0, 0.7);
        let b = Se2::new(-0.3, 0.5, -1.2);
        let ab = a.compose(&b);
        let back = a.between(&ab);
        assert!((back.x - b.x).abs() < 1e-12 && (back.y - b.y).abs() < 1e-12 && wrap(back.th - b.th).abs() < 1e-12);
        let id = a.compose(&a.inverse());
        assert!(id.x.abs() < 1e-12 && id.y.abs() < 1e-12 && id.th.abs() < 1e-12);
        let p = a.apply([1.0, 0.0]);
        assert!((p[0] - (1.0 + 0.7f64.cos())).abs() < 1e-12);
    }

    #[test]
    fn cholesky_solves_spd() {
        let mut a = vec![4.0, 2.0, 0.6, 2.0, 5.0, 1.0, 0.6, 1.0, 3.0];
        let x_true = [1.0, -2.0, 0.5];
        let b: Vec<f64> = (0..3).map(|i| (0..3).map(|j| a[i * 3 + j] * x_true[j]).sum()).collect();
        let x = cholesky_solve(&mut a, &b, 3).unwrap();
        for i in 0..3 {
            assert!((x[i] - x_true[i]).abs() < 1e-12);
        }
        let m = [[2.0, 0.3, 0.1], [0.3, 1.0, 0.2], [0.1, 0.2, 3.0]];
        let mi = inv3(&m).unwrap();
        for i in 0..3 {
            for j in 0..3 {
                let s: f64 = (0..3).map(|k| m[i][k] * mi[k][j]).sum();
                assert!((s - if i == j { 1.0 } else { 0.0 }).abs() < 1e-12);
            }
        }
    }
}
