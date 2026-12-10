// vigil-optics GPU renderer: the deterministic part of `render::render`
// (single-bounce 850 nm direct illumination, shadow rays, the camera
// equation's per-sample terms, majority class and mean range), in f64.
//
// Every function is a line-by-line port of the CPU reference in
// geometry.rs, mesh.rs, scene.rs, sources.rs and render.rs, with the same
// operation order: dot products are written out (no builtin `dot`, whose
// summation order is not specified), and Rust's NaN-ignoring `f64::min/max`
// and `signum` are reproduced.
//
// Rounding: every floating-point operation of the compiled module is
// decorated NoContraction (spirv.rs), so a·b + c is rounded twice as on the
// CPU instead of fused into one FMA (which the driver otherwise does; rays
// through a shared triangle edge then slipped between the two triangles,
// found by `mesh_bvh_straight_down`). The device's f64 `/` and `sqrt` are
// IEEE round-to-nearest (checked by `f64_division_and_sqrt_match_ieee`).
// `mul`/`mulv` mark the CPU's products; they are plain products.
//
// The one deviation is the LED's cos^m: SPIR-V has no f64 `pow`, so it is
// evaluated in f32 (relative error ~1e-6).
//
// Data layout: `flatten.rs` (the header slots below must match `hdr`).

const MAX_RANGE_M: f64 = 100.0lf;
const SHADOW_OFFSET_M: f64 = 1e-4lf;
const RAY_EPS_M: f64 = 1e-6lf;
const N_CLASSES: u32 = 8u;
const CLASS_NONE: u32 = 0u;

const KIND_HPLANE: u32 = 0u;
const KIND_BOX: u32 = 1u;
const KIND_CYLINDER: u32 = 2u;
const KIND_CAPSULE: u32 = 3u;
const KIND_SPHERE: u32 = 4u;
const KIND_MESH: u32 = 5u;

const OBJ_U: u32 = 4u;
const PRIM_U: u32 = 4u;
const RING_U: u32 = 2u;
const MESH_U: u32 = 4u;
const NODE_U: u32 = 2u;
const CAM_U: u32 = 8u;
const OBJ_F: u32 = 6u;
const PRIM_F: u32 = 12u;
const POLY_F: u32 = 2u;
const NODE_F: u32 = 6u;
const VERT_F: u32 = 6u;
const CAM_F: u32 = 16u;
const PRIM_RHO: u32 = 11u;

const H_OBJ_U: u32 = 0u;
const H_PRIM_U: u32 = 1u;
const H_RING_U: u32 = 2u;
const H_MESH_U: u32 = 3u;
const H_NODE_U: u32 = 4u;
const H_ORDER: u32 = 5u;
const H_TRIS: u32 = 6u;
const H_CAM_U: u32 = 7u;
const H_OBJ_F: u32 = 8u;
const H_PRIM_F: u32 = 9u;
const H_POLY_F: u32 = 10u;
const H_NODE_F: u32 = 11u;
const H_VERT_F: u32 = 12u;
const H_CAM_F: u32 = 13u;

@group(0) @binding(0) var<storage, read> U: array<u32>;
@group(0) @binding(1) var<storage, read> F: array<f64>;
// Per sample: direction (3) and the lens's relative-illumination factor.
@group(0) @binding(2) var<storage, read> RAYS: array<f64>;
// Per pixel: signal e⁻ (f32 bits), moon e⁻ (f32 bits), range m (f32 bits), class.
@group(0) @binding(3) var<storage, read_write> OUT: array<u32>;

struct Hit {
    ok: bool,
    t: f64,
    n: vec3<f64>,
}

struct SurfaceHit {
    ok: bool,
    t: f64,
    p: vec3<f64>,
    n: vec3<f64>,
    rho: f64,
    cls: u32,
}

fn inf() -> f64 { return F[0]; }
fn neg_inf() -> f64 { return F[1]; }

fn mul(a: f64, b: f64) -> f64 { return a * b; }
fn mulv(v: vec3<f64>, s: f64) -> vec3<f64> { return v * s; }

fn miss() -> Hit { return Hit(false, 0.0lf, vec3<f64>(0.0lf, 0.0lf, 0.0lf)); }

fn fv3(i: u32) -> vec3<f64> { return vec3<f64>(F[i], F[i + 1u], F[i + 2u]); }

// V3::dot, V3::cross, V3::norm, V3::normalized.
fn dot3(a: vec3<f64>, b: vec3<f64>) -> f64 { return mul(a.x, b.x) + mul(a.y, b.y) + mul(a.z, b.z); }
fn cross3(a: vec3<f64>, b: vec3<f64>) -> vec3<f64> {
    return vec3<f64>(mul(a.y, b.z) - mul(a.z, b.y), mul(a.z, b.x) - mul(a.x, b.z), mul(a.x, b.y) - mul(a.y, b.x));
}
fn norm3(a: vec3<f64>) -> f64 { return sqrt(dot3(a, a)); }
fn normalized3(a: vec3<f64>) -> vec3<f64> { return a * (1.0lf / norm3(a)); }

// Rust f64::min / f64::max: a NaN argument yields the other one.
fn rmin(a: f64, b: f64) -> f64 {
    if (a != a) { return b; }
    if (b != b) { return a; }
    if (a < b) { return a; }
    return b;
}
fn rmax(a: f64, b: f64) -> f64 {
    if (a != a) { return b; }
    if (b != b) { return a; }
    if (a > b) { return a; }
    return b;
}
// Rust f64::signum: +1 for +0 and positives, −1 for −0 and negatives.
fn rsignum(x: f64) -> f64 {
    if (x > 0.0lf) { return 1.0lf; }
    if (x < 0.0lf) { return -1.0lf; }
    if (x == 0.0lf) {
        if (1.0lf / x > 0.0lf) { return 1.0lf; }
        return -1.0lf;
    }
    return x;
}

fn comp(v: vec3<f64>, k: u32) -> f64 {
    if (k == 0u) { return v.x; }
    if (k == 1u) { return v.y; }
    return v.z;
}

// Aabb::hit, the slab test.
fn aabb_hit(lo: vec3<f64>, hi: vec3<f64>, o: vec3<f64>, inv_d: vec3<f64>, t_min: f64, t_max: f64) -> bool {
    var t0 = t_min;
    var t1 = t_max;
    for (var k = 0u; k < 3u; k++) {
        let a = (comp(lo, k) - comp(o, k)) * comp(inv_d, k);
        let b = (comp(hi, k) - comp(o, k)) * comp(inv_d, k);
        t0 = rmax(t0, rmin(a, b));
        t1 = rmin(t1, rmax(a, b));
    }
    return t0 <= t1;
}

fn inv3(d: vec3<f64>) -> vec3<f64> {
    return vec3<f64>(1.0lf / d.x, 1.0lf / d.y, 1.0lf / d.z);
}

// geometry::inside_polygon (even–odd).
fn inside_ring(px: f64, py: f64, ring: u32) -> bool {
    let start = U[U[H_RING_U] + ring * RING_U];
    let count = U[U[H_RING_U] + ring * RING_U + 1u];
    let base = U[H_POLY_F];
    var inside = false;
    var j = count - 1u;
    for (var i = 0u; i < count; i++) {
        let ax = F[base + (start + i) * POLY_F];
        let ay = F[base + (start + i) * POLY_F + 1u];
        let bx = F[base + (start + j) * POLY_F];
        let by = F[base + (start + j) * POLY_F + 1u];
        if ((ay > py) != (by > py)) && (px < (bx - ax) * (py - ay) / (by - ay) + ax) {
            inside = !inside;
        }
        j = i;
    }
    return inside;
}

fn hplane(o: vec3<f64>, d: vec3<f64>, z: f64, ring_start: u32, ring_count: u32) -> Hit {
    if (d.z == 0.0lf) { return miss(); }
    let t = (z - o.z) / d.z;
    let p = o + mulv(d, t);
    var found = false;
    for (var r = 0u; r < ring_count; r++) {
        if (inside_ring(p.x, p.y, ring_start + r)) { found = true; break; }
    }
    if (!found) { return miss(); }
    return Hit(true, t, vec3<f64>(0.0lf, 0.0lf, -rsignum(d.z)));
}

fn yawed_box(o_w: vec3<f64>, d_w: vec3<f64>, pf: u32, t_min: f64) -> Hit {
    let c = fv3(pf);
    let half = fv3(pf + 3u);
    let s = F[pf + 6u];
    let k = F[pf + 7u];
    let ov = o_w - c;
    let o = vec3<f64>(mul(k, ov.x) + mul(s, ov.y), mul(-s, ov.x) + mul(k, ov.y), ov.z);
    let d = vec3<f64>(mul(k, d_w.x) + mul(s, d_w.y), mul(-s, d_w.x) + mul(k, d_w.y), d_w.z);
    var t_near = neg_inf();
    var t_far = inf();
    var axis_near = 0u;
    var axis_far = 0u;
    for (var i = 0u; i < 3u; i++) {
        let oi = comp(o, i);
        let di = comp(d, i);
        let hi = comp(half, i);
        let inv = 1.0lf / di;
        let a = ((-hi) - oi) * inv;
        let b = (hi - oi) * inv;
        let lo = rmin(a, b);
        let hi_t = rmax(a, b);
        if (lo > t_near) { t_near = lo; axis_near = i; }
        if (hi_t < t_far) { t_far = hi_t; axis_far = i; }
    }
    if (t_near > t_far) { return miss(); }
    var t: f64;
    var axis: u32;
    var sgn: f64;
    if (t_near > t_min) { t = t_near; axis = axis_near; sgn = -1.0lf; }
    else { t = t_far; axis = axis_far; sgn = 1.0lf; }
    let dl = comp(d, axis);
    var nl = vec3<f64>(0.0lf, 0.0lf, 0.0lf);
    let v = sgn * rsignum(dl);
    if (axis == 0u) { nl.x = v; } else if (axis == 1u) { nl.y = v; } else { nl.z = v; }
    let n = vec3<f64>(mul(k, nl.x) - mul(s, nl.y), mul(s, nl.x) + mul(k, nl.y), nl.z);
    return Hit(true, t, n);
}

fn sphere(o: vec3<f64>, d: vec3<f64>, c: vec3<f64>, r: f64, t_min: f64) -> Hit {
    let oc = o - c;
    let b = dot3(oc, d);
    let h = mul(b, b) - (dot3(oc, oc) - mul(r, r));
    if (h < 0.0lf) { return miss(); }
    let sq = sqrt(h);
    var t: f64;
    if ((-b) - sq > t_min) { t = (-b) - sq; } else { t = (-b) + sq; }
    return Hit(true, t, (o + mulv(d, t) - c) * (1.0lf / r));
}

fn keep(best: Hit, h: Hit, t_min: f64) -> Hit {
    if (h.t > t_min && (!best.ok || h.t < best.t)) { return h; }
    return best;
}

fn cylinder(o: vec3<f64>, d: vec3<f64>, a: vec3<f64>, b: vec3<f64>, r: f64, t_min: f64) -> Hit {
    let ba = b - a;
    let oc = o - a;
    let baba = dot3(ba, ba);
    let bard = dot3(ba, d);
    let baoc = dot3(ba, oc);
    let k2 = baba - mul(bard, bard);
    let k1 = mul(baba, dot3(oc, d)) - mul(baoc, bard);
    let k0 = mul(baba, dot3(oc, oc)) - mul(baoc, baoc) - mul(mul(r, r), baba);
    var best = miss();
    let disc = mul(k1, k1) - mul(k2, k0);
    if (disc >= 0.0lf && k2 > 1e-12lf) {
        let t = ((-k1) - sqrt(disc)) / k2;
        let y = baoc + mul(t, bard);
        if (y > 0.0lf && y < baba) {
            best = keep(best, Hit(true, t, (oc + mulv(d, t) - mulv(ba, y / baba)) * (1.0lf / r)), t_min);
        }
    }
    if (abs(bard) > 1e-12lf) {
        let axis = ba * (1.0lf / sqrt(baba));
        for (var e = 0u; e < 2u; e++) {
            var cap = a;
            var n = -axis;
            if (e == 1u) { cap = b; n = axis; }
            let t = dot3(cap - o, n) / dot3(d, n);
            let q = o + mulv(d, t) - cap;
            if (dot3(q, q) < r * r) {
                best = keep(best, Hit(true, t, n), t_min);
            }
        }
    }
    return best;
}

fn capsule(o: vec3<f64>, d: vec3<f64>, a: vec3<f64>, b: vec3<f64>, r: f64, t_min: f64) -> Hit {
    let ba = b - a;
    let oa = o - a;
    let baba = dot3(ba, ba);
    let bard = dot3(ba, d);
    let baoa = dot3(ba, oa);
    let k2 = baba - mul(bard, bard);
    let k1 = mul(baba, dot3(oa, d)) - mul(baoa, bard);
    let k0 = mul(baba, dot3(oa, oa)) - mul(baoa, baoa) - mul(mul(r, r), baba);
    var best = miss();
    let disc = mul(k1, k1) - mul(k2, k0);
    if (disc >= 0.0lf && k2 > 1e-12lf) {
        let t = ((-k1) - sqrt(disc)) / k2;
        let y = baoa + mul(t, bard);
        if (y > 0.0lf && y < baba && t > t_min) {
            let p = o + mulv(d, t);
            let q = a + mulv(ba, y / baba);
            best = Hit(true, t, (p - q) * (1.0lf / r));
        }
    }
    for (var e = 0u; e < 2u; e++) {
        var c = a;
        if (e == 1u) { c = b; }
        let h = sphere(o, d, c, r, t_min);
        if (h.ok && h.t > t_min && (!best.ok || h.t < best.t)) { best = h; }
    }
    return best;
}

// TriMesh::intersect: BVH traversal, then Möller–Trumbore per leaf triangle.
fn mesh_hit(o: vec3<f64>, d: vec3<f64>, mesh: u32, t_min: f64, t_max: f64) -> Hit {
    let mu = U[H_MESH_U] + mesh * MESH_U;
    let node0 = U[mu];
    let order0 = U[mu + 1u];
    let tri0 = U[mu + 2u];
    let vert0 = U[mu + 3u];
    let node_u = U[H_NODE_U];
    let node_f = U[H_NODE_F];
    let vert_f = U[H_VERT_F];
    let inv_d = inv3(d);
    var best_t = t_max;
    var best_ok = false;
    var best_tri = 0u;
    var best_u = 0.0lf;
    var best_v = 0.0lf;
    var stack: array<u32, 64>;
    var sp = 1u;
    stack[0] = 0u;
    while (sp > 0u) {
        sp -= 1u;
        let ni = node0 + stack[sp];
        let lo = fv3(node_f + ni * NODE_F);
        let hi = fv3(node_f + ni * NODE_F + 3u);
        if (!aabb_hit(lo, hi, o, inv_d, t_min, best_t)) { continue; }
        let first_or_right = U[node_u + ni * NODE_U];
        let count = U[node_u + ni * NODE_U + 1u];
        if (count > 0u) {
            for (var q = 0u; q < count; q++) {
                let ti = U[U[H_ORDER] + order0 + first_or_right + q];
                let tb = U[H_TRIS] + (tri0 + ti) * 3u;
                let va = fv3(vert_f + (vert0 + U[tb]) * VERT_F);
                let e1 = fv3(vert_f + (vert0 + U[tb + 1u]) * VERT_F) - va;
                let e2 = fv3(vert_f + (vert0 + U[tb + 2u]) * VERT_F) - va;
                let pv = cross3(d, e2);
                let det = dot3(e1, pv);
                if (abs(det) < 1e-14lf) { continue; }
                let inv = 1.0lf / det;
                let s = o - va;
                let u = dot3(s, pv) * inv;
                if (!(u >= 0.0lf && u <= 1.0lf)) { continue; }
                let qv = cross3(s, e1);
                let v = dot3(d, qv) * inv;
                if (v < 0.0lf || u + v > 1.0lf) { continue; }
                let tt = dot3(e2, qv) * inv;
                if (tt > t_min && tt < best_t) {
                    best_t = tt;
                    best_ok = true;
                    best_tri = ti;
                    best_u = u;
                    best_v = v;
                }
            }
        } else {
            let here = stack[sp];
            stack[sp] = first_or_right;
            stack[sp + 1u] = here + 1u;
            sp += 2u;
        }
    }
    if (!best_ok) { return miss(); }
    return Hit(true, best_t, shading_normal(tri0 + best_tri, vert0, best_u, best_v, d));
}

// TriMesh::shading_normal: the interpolated vertex normal on the side of
// the triangle the ray came from, or the face normal where it would be
// grazing or turned away from the viewer.
const MIN_FACING: f64 = 0.05lf;
fn shading_normal(tri: u32, vert0: u32, u: f64, v: f64, d: vec3<f64>) -> vec3<f64> {
    let vert_f = U[H_VERT_F];
    let tb = U[H_TRIS] + tri * 3u;
    let ia = vert0 + U[tb];
    let ib = vert0 + U[tb + 1u];
    let ic = vert0 + U[tb + 2u];
    let a = fv3(vert_f + ia * VERT_F);
    let b = fv3(vert_f + ib * VERT_F);
    let c = fv3(vert_f + ic * VERT_F);
    var face = cross3(b - a, c - a);
    if (norm3(face) > 1e-18lf) { face = normalized3(face); } else { face = -d; }
    if (dot3(face, d) > 0.0lf) { face = -face; }
    let na = fv3(vert_f + ia * VERT_F + 3u);
    let nb = fv3(vert_f + ib * VERT_F + 3u);
    let nc = fv3(vert_f + ic * VERT_F + 3u);
    let n = mulv(na, 1.0lf - u - v) + mulv(nb, u) + mulv(nc, v);
    if (norm3(n) < 1e-12lf) { return face; }
    var nn = normalized3(n);
    if (dot3(nn, face) < 0.0lf) { nn = -nn; }
    if (-dot3(nn, d) < MIN_FACING) { return face; }
    return nn;
}

// Shape::intersect.
fn prim_hit(o: vec3<f64>, d: vec3<f64>, prim: u32, t_min: f64, t_max: f64) -> Hit {
    let pu = U[H_PRIM_U] + prim * PRIM_U;
    let kind = U[pu];
    let pf = U[H_PRIM_F] + prim * PRIM_F;
    var h: Hit;
    if (kind == KIND_MESH) {
        if (U[pu + 2u] == 0u) { return miss(); }
        return mesh_hit(o, d, U[pu + 1u], t_min, t_max);
    } else if (kind == KIND_HPLANE) {
        h = hplane(o, d, F[pf], U[pu + 1u], U[pu + 2u]);
    } else if (kind == KIND_BOX) {
        h = yawed_box(o, d, pf, t_min);
    } else if (kind == KIND_CYLINDER) {
        h = cylinder(o, d, fv3(pf), fv3(pf + 3u), F[pf + 6u], t_min);
    } else if (kind == KIND_CAPSULE) {
        h = capsule(o, d, fv3(pf), fv3(pf + 3u), F[pf + 6u], t_min);
    } else {
        h = sphere(o, d, fv3(pf), F[pf + 3u], t_min);
    }
    if (h.ok && h.t > t_min && h.t < t_max) { return h; }
    return miss();
}

// Scene::intersect.
fn scene_hit(o: vec3<f64>, d: vec3<f64>, obj_start: u32, obj_count: u32, t_max: f64) -> SurfaceHit {
    let inv_d = inv3(d);
    var best_t = t_max;
    var best = miss();
    var best_rho = 0.0lf;
    var best_class = 0u;
    for (var oi = obj_start; oi < obj_start + obj_count; oi++) {
        let obf = U[H_OBJ_F] + oi * OBJ_F;
        if (!aabb_hit(fv3(obf), fv3(obf + 3u), o, inv_d, RAY_EPS_M, best_t)) { continue; }
        let ou = U[H_OBJ_U] + oi * OBJ_U;
        let prim_start = U[ou + 1u];
        let prim_count = U[ou + 2u];
        for (var p = prim_start; p < prim_start + prim_count; p++) {
            let h = prim_hit(o, d, p, RAY_EPS_M, best_t);
            if (h.ok) {
                best_t = h.t;
                best = h;
                best_rho = F[U[H_PRIM_F] + p * PRIM_F + PRIM_RHO];
                best_class = U[ou];
            }
        }
    }
    if (!best.ok) {
        return SurfaceHit(false, 0.0lf, vec3<f64>(0.0lf), vec3<f64>(0.0lf), 0.0lf, 0u);
    }
    var n = best.n;
    if (dot3(best.n, d) > 0.0lf) { n = -best.n; }
    return SurfaceHit(true, best.t, o + mulv(d, best.t), n, best_rho, best_class);
}

// Scene::occluded.
fn occluded(o: vec3<f64>, d: vec3<f64>, obj_start: u32, obj_count: u32, t_max: f64) -> bool {
    let inv_d = inv3(d);
    for (var oi = obj_start; oi < obj_start + obj_count; oi++) {
        let obf = U[H_OBJ_F] + oi * OBJ_F;
        if (!aabb_hit(fv3(obf), fv3(obf + 3u), o, inv_d, RAY_EPS_M, t_max)) { continue; }
        let ou = U[H_OBJ_U] + oi * OBJ_U;
        let prim_start = U[ou + 1u];
        let prim_count = U[ou + 2u];
        for (var p = prim_start; p < prim_start + prim_count; p++) {
            if (prim_hit(o, d, p, RAY_EPS_M, t_max).ok) { return true; }
        }
    }
    return false;
}

// LedArray::irradiance (I(φ)·cos α / d²; cos^m in f32, see the header).
fn led_irradiance(cf: u32, p: vec3<f64>, n: vec3<f64>) -> f64 {
    let led_pos = fv3(cf + 3u);
    let led_axis = fv3(cf + 6u);
    let i0 = F[cf + 9u];
    let m = F[cf + 10u];
    let to_led = led_pos - p;
    let d2 = dot3(to_led, to_led);
    let dist = sqrt(d2);
    let cos_alpha = dot3(n, to_led) / dist;
    if (cos_alpha <= 0.0lf) { return 0.0lf; }
    let dir = (-to_led) * (1.0lf / dist);
    let c = dot3(dir, led_axis);
    var intensity = 0.0lf;
    if (c > 0.0lf) { intensity = i0 * f64(pow(f32(c), f32(m))); }
    return intensity * cos_alpha / d2;
}

struct Sample {
    led: f64,
    moon: f64,
    t: f64,
    cls: u32,
}

// render::sample.
fn sample(cu: u32, cf: u32, s: u32) -> Sample {
    let obj_start = U[cu];
    let obj_count = U[cu + 1u];
    let o = fv3(cf);
    let d = vec3<f64>(RAYS[s * 4u], RAYS[s * 4u + 1u], RAYS[s * 4u + 2u]);
    let k_lens = RAYS[s * 4u + 3u];
    let h = scene_hit(o, d, obj_start, obj_count, MAX_RANGE_M);
    if (!h.ok) { return Sample(0.0lf, 0.0lf, 0.0lf, CLASS_NONE); }
    // render::SHADOW_OFFSET_M: back along the ray that found the surface.
    let origin = h.p - mulv(d, SHADOW_OFFSET_M);
    var e_led = led_irradiance(cf, h.p, h.n);
    if (e_led > 0.0lf) {
        let to_led = fv3(cf + 3u) - origin;
        let dist = norm3(to_led);
        let sd = to_led * (1.0lf / dist);
        if (occluded(origin, sd, obj_start, obj_count, dist - SHADOW_OFFSET_M)) { e_led = 0.0lf; }
    }
    var e_moon = 0.0lf;
    if (U[cu + 7u] != 0u) {
        let travel = fv3(cf + 11u);
        let e = F[cf + 14u] * rmax(-dot3(h.n, travel), 0.0lf);
        if (e > 0.0lf && !occluded(origin, -travel, obj_start, obj_count, MAX_RANGE_M)) { e_moon = e; }
    }
    let k = h.rho * k_lens;
    return Sample(mul(k, e_led), mul(k, e_moon), h.t, h.cls);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(workgroup_id) wid: vec3<u32>) {
    let cam = wid.y;
    let cu = U[H_CAM_U] + cam * CAM_U;
    let cf = U[H_CAM_F] + cam * CAM_F;
    let w = U[cu + 2u];
    let h = U[cu + 3u];
    let pix = gid.x;
    if (pix >= w * h) { return; }
    let n = max(U[cu + 4u], 1u);
    let ray0 = U[cu + 5u] + pix * n * n;
    var led = 0.0lf;
    var moon = 0.0lf;
    var count: array<u32, 8>;
    var range: array<f64, 8>;
    for (var c = 0u; c < N_CLASSES; c++) { count[c] = 0u; range[c] = 0.0lf; }
    for (var b = 0u; b < n; b++) {
        for (var a = 0u; a < n; a++) {
            let s = sample(cu, cf, ray0 + b * n + a);
            led += s.led;
            moon += s.moon;
            count[s.cls] += 1u;
            range[s.cls] += s.t;
        }
    }
    // Majority class; ties go to the nearer surface (Iterator::max_by keeps the last maximum).
    var best = 0u;
    var have = false;
    for (var c = 0u; c < N_CLASSES; c++) {
        if (count[c] == 0u) { continue; }
        if (!have) { best = c; have = true; continue; }
        if (count[c] > count[best]) { best = c; continue; }
        if (count[c] == count[best]) {
            let rc = range[c] / f64(count[c]);
            let rb = range[best] / f64(count[best]);
            if (!(rb < rc)) { best = c; }
        }
    }
    let to_e = F[cf + 15u];
    let o = (U[cu + 6u] + pix) * 4u;
    OUT[o] = bitcast<u32>(f32((led + moon) * to_e));
    OUT[o + 1u] = bitcast<u32>(f32(moon * to_e));
    OUT[o + 2u] = bitcast<u32>(f32(range[best] / f64(max(count[best], 1u))));
    OUT[o + 3u] = best;
}
