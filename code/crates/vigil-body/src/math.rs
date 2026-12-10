//! Small 3D math in the conventions of glTF and three.js: column-major 4×4
//! matrices, quaternions stored (x, y, z, w), single precision like the
//! website's skinning, so both evaluate the same numbers.

pub type Vec3 = [f32; 3];
/// Quaternion (x, y, z, w).
pub type Quat = [f32; 4];
/// Column-major 4×4 matrix: element (row r, column c) is `m[c * 4 + r]`.
pub type Mat4 = [f32; 16];

pub const IDENTITY: Mat4 = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];
pub const QUAT_IDENTITY: Quat = [0.0, 0.0, 0.0, 1.0];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn scale(a: Vec3, k: f32) -> Vec3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn norm(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}
pub fn normalize(a: Vec3) -> Vec3 {
    let n = norm(a);
    if n > 0.0 {
        scale(a, 1.0 / n)
    } else {
        a
    }
}
pub fn lerp3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Matrix from translation, rotation and scale (three.js `Matrix4.compose`).
pub fn compose(t: Vec3, q: Quat, s: Vec3) -> Mat4 {
    let [x, y, z, w] = q;
    let (x2, y2, z2) = (x + x, y + y, z + z);
    let (xx, xy, xz) = (x * x2, x * y2, x * z2);
    let (yy, yz, zz) = (y * y2, y * z2, z * z2);
    let (wx, wy, wz) = (w * x2, w * y2, w * z2);
    let [sx, sy, sz] = s;
    [
        (1.0 - (yy + zz)) * sx,
        (xy + wz) * sx,
        (xz - wy) * sx,
        0.0,
        (xy - wz) * sy,
        (1.0 - (xx + zz)) * sy,
        (yz + wx) * sy,
        0.0,
        (xz + wy) * sz,
        (yz - wx) * sz,
        (1.0 - (xx + yy)) * sz,
        0.0,
        t[0],
        t[1],
        t[2],
        1.0,
    ]
}

/// a · b.
pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut m = [0.0f32; 16];
    for c in 0..4 {
        for r in 0..4 {
            m[c * 4 + r] = a[r] * b[c * 4]
                + a[4 + r] * b[c * 4 + 1]
                + a[8 + r] * b[c * 4 + 2]
                + a[12 + r] * b[c * 4 + 3];
        }
    }
    m
}

pub fn transform_point(m: &Mat4, p: Vec3) -> Vec3 {
    [
        m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12],
        m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13],
        m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14],
    ]
}

pub fn transform_dir(m: &Mat4, d: Vec3) -> Vec3 {
    [
        m[0] * d[0] + m[4] * d[1] + m[8] * d[2],
        m[1] * d[0] + m[5] * d[1] + m[9] * d[2],
        m[2] * d[0] + m[6] * d[1] + m[10] * d[2],
    ]
}

pub fn translation(m: &Mat4) -> Vec3 {
    [m[12], m[13], m[14]]
}

/// Weighted sum of matrices (linear blend skinning).
pub fn add_scaled(acc: &mut Mat4, m: &Mat4, w: f32) {
    for i in 0..16 {
        acc[i] += m[i] * w;
    }
}

pub fn quat_mul(a: Quat, b: Quat) -> Quat {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        ax * bw + aw * bx + ay * bz - az * by,
        ay * bw + aw * by + az * bx - ax * bz,
        az * bw + aw * bz + ax * by - ay * bx,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

pub fn quat_conj(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

pub fn quat_normalize(q: Quat) -> Quat {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if n > 0.0 {
        [q[0] / n, q[1] / n, q[2] / n, q[3] / n]
    } else {
        QUAT_IDENTITY
    }
}

pub fn quat_axis_angle(axis: Vec3, angle: f32) -> Quat {
    let a = normalize(axis);
    let (s, c) = (angle * 0.5).sin_cos();
    [a[0] * s, a[1] * s, a[2] * s, c]
}

pub fn quat_rotate(q: Quat, v: Vec3) -> Vec3 {
    let u = [q[0], q[1], q[2]];
    let t = scale(cross(u, v), 2.0);
    add(add(v, scale(t, q[3])), cross(u, t))
}

/// The shortest rotation taking unit vector `a` to unit vector `b`.
pub fn quat_between(a: Vec3, b: Vec3) -> Quat {
    let a = normalize(a);
    let b = normalize(b);
    let d = dot(a, b);
    if d < -0.999_999 {
        // Opposite: any axis perpendicular to a.
        let mut axis = cross([1.0, 0.0, 0.0], a);
        if norm(axis) < 1e-6 {
            axis = cross([0.0, 1.0, 0.0], a);
        }
        return quat_axis_angle(axis, std::f32::consts::PI);
    }
    let c = cross(a, b);
    quat_normalize([c[0], c[1], c[2], 1.0 + d])
}

/// Spherical interpolation, as three.js `Quaternion.slerpFlat` (shortest
/// arc; a normalised lerp for nearly equal rotations).
pub fn slerp(a: Quat, b: Quat, t: f32) -> Quat {
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    if a == b {
        return a;
    }
    let mut b = b;
    let mut d = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    if d < 0.0 {
        b = [-b[0], -b[1], -b[2], -b[3]];
        d = -d;
    }
    let (s, u);
    if d < 0.9995 {
        let theta = d.acos();
        let sin = theta.sin();
        s = ((1.0 - t) * theta).sin() / sin;
        u = (t * theta).sin() / sin;
        [
            a[0] * s + b[0] * u,
            a[1] * s + b[1] * u,
            a[2] * s + b[2] * u,
            a[3] * s + b[3] * u,
        ]
    } else {
        s = 1.0 - t;
        u = t;
        quat_normalize([
            a[0] * s + b[0] * u,
            a[1] * s + b[1] * u,
            a[2] * s + b[2] * u,
            a[3] * s + b[3] * u,
        ])
    }
}

/// Rotation of a matrix with positive scale (columns normalised), as a quaternion.
pub fn mat_rotation(m: &Mat4) -> Quat {
    let c0 = normalize([m[0], m[1], m[2]]);
    let c1 = normalize([m[4], m[5], m[6]]);
    let c2 = normalize([m[8], m[9], m[10]]);
    // Rotation matrix elements r[row][col].
    let (m00, m01, m02) = (c0[0], c1[0], c2[0]);
    let (m10, m11, m12) = (c0[1], c1[1], c2[1]);
    let (m20, m21, m22) = (c0[2], c1[2], c2[2]);
    let trace = m00 + m11 + m22;
    let q = if trace > 0.0 {
        let s = 0.5 / (trace + 1.0).sqrt();
        [(m21 - m12) * s, (m02 - m20) * s, (m10 - m01) * s, 0.25 / s]
    } else if m00 > m11 && m00 > m22 {
        let s = 2.0 * (1.0 + m00 - m11 - m22).sqrt();
        [0.25 * s, (m01 + m10) / s, (m02 + m20) / s, (m21 - m12) / s]
    } else if m11 > m22 {
        let s = 2.0 * (1.0 + m11 - m00 - m22).sqrt();
        [(m01 + m10) / s, 0.25 * s, (m12 + m21) / s, (m02 - m20) / s]
    } else {
        let s = 2.0 * (1.0 + m22 - m00 - m11).sqrt();
        [(m02 + m20) / s, (m12 + m21) / s, 0.25 * s, (m10 - m01) / s]
    };
    quat_normalize(q)
}

/// Inverse of an affine matrix (rotation, scale, translation).
pub fn invert_affine(m: &Mat4) -> Mat4 {
    let (a, b, c) = (m[0], m[4], m[8]);
    let (d, e, f) = (m[1], m[5], m[9]);
    let (g, h, i) = (m[2], m[6], m[10]);
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    let k = 1.0 / det;
    let inv3 = [
        (e * i - f * h) * k,
        (c * h - b * i) * k,
        (b * f - c * e) * k,
        (f * g - d * i) * k,
        (a * i - c * g) * k,
        (c * d - a * f) * k,
        (d * h - e * g) * k,
        (b * g - a * h) * k,
        (a * e - b * d) * k,
    ];
    // inv3 is row-major; write it column-major.
    let t = [m[12], m[13], m[14]];
    let r = |row: usize, col: usize| inv3[row * 3 + col];
    let tx = -(r(0, 0) * t[0] + r(0, 1) * t[1] + r(0, 2) * t[2]);
    let ty = -(r(1, 0) * t[0] + r(1, 1) * t[1] + r(1, 2) * t[2]);
    let tz = -(r(2, 0) * t[0] + r(2, 1) * t[1] + r(2, 2) * t[2]);
    [
        r(0, 0),
        r(1, 0),
        r(2, 0),
        0.0,
        r(0, 1),
        r(1, 1),
        r(2, 1),
        0.0,
        r(0, 2),
        r(1, 2),
        r(2, 2),
        0.0,
        tx,
        ty,
        tz,
        1.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: &[f32], b: &[f32], tol: f32) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tol)
    }

    #[test]
    fn compose_and_invert_round_trip() {
        let q = quat_axis_angle([0.3, 1.0, -0.2], 0.9);
        let m = compose([0.5, -1.0, 2.0], q, [1.2, 0.8, 1.0]);
        let id = mul(&m, &invert_affine(&m));
        assert!(close(&id, &IDENTITY, 1e-5), "{id:?}");
    }

    #[test]
    fn rotation_matches_matrix() {
        let q = quat_axis_angle([0.0, 1.0, 0.0], std::f32::consts::FRAC_PI_2);
        let m = compose([0.0; 3], q, [1.0; 3]);
        // +Z rotated 90° about +Y is +X (three.js convention).
        assert!(close(&transform_dir(&m, [0.0, 0.0, 1.0]), &[1.0, 0.0, 0.0], 1e-6));
        assert!(close(&quat_rotate(q, [0.0, 0.0, 1.0]), &[1.0, 0.0, 0.0], 1e-6));
    }

    #[test]
    fn matrix_rotation_round_trips() {
        let q = quat_axis_angle([0.2, -1.0, 0.5], 2.4);
        let m = compose([1.0, 2.0, 3.0], q, [1.1, 1.1, 1.1]);
        let r = mat_rotation(&m);
        let same = close(&r, &q, 1e-5) || close(&r, &[-q[0], -q[1], -q[2], -q[3]], 1e-5);
        assert!(same, "{r:?} vs {q:?}");
    }

    #[test]
    fn slerp_halfway_and_between() {
        let a = QUAT_IDENTITY;
        let b = quat_axis_angle([0.0, 0.0, 1.0], 1.0);
        let h = slerp(a, b, 0.5);
        let e = quat_axis_angle([0.0, 0.0, 1.0], 0.5);
        assert!(close(&h, &e, 1e-6));
        let q = quat_between([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        assert!(close(&quat_rotate(q, [1.0, 0.0, 0.0]), &[0.0, 1.0, 0.0], 1e-6));
    }
}
