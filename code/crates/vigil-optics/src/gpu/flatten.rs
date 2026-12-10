//! Scenes, cameras and lights as the flat arrays the GPU kernel reads
//! (`render.wgsl`): one `u32` array and one `f64` array per batch, each
//! starting with a header of section offsets. All geometry keeps the CPU's
//! f64 values; derived constants the CPU computes per call (a box's
//! `yaw.sin_cos()`) are computed here once with the same expression, so
//! both renderers do the same arithmetic.

use crate::camera::Fisheye;
use crate::geometry::{Aabb, Shape};
use crate::render::Lights;
use crate::scene::Scene;

/// Words of the `u32` header (`render.wgsl` reads the same indices).
pub const U_HEADER: usize = 16;
/// Words of the `f64` header: +∞ and −∞ (WGSL has no infinity literal).
pub const F_HEADER: usize = 2;

/// `u32` words per object, primitive, ring, mesh, BVH node, camera.
pub const OBJ_U: usize = 4;
pub const PRIM_U: usize = 4;
pub const RING_U: usize = 2;
pub const MESH_U: usize = 4;
pub const NODE_U: usize = 2;
pub const CAM_U: usize = 8;
/// `f64` words per object, primitive, polygon vertex, BVH node, mesh vertex, camera.
pub const OBJ_F: usize = 6;
pub const PRIM_F: usize = 12;
pub const POLY_F: usize = 2;
pub const NODE_F: usize = 6;
pub const VERT_F: usize = 6;
pub const CAM_F: usize = 16;

/// Primitive kinds (`render.wgsl` `KIND_*`).
pub const KIND_HPLANE: u32 = 0;
pub const KIND_BOX: u32 = 1;
pub const KIND_CYLINDER: u32 = 2;
pub const KIND_CAPSULE: u32 = 3;
pub const KIND_SPHERE: u32 = 4;
pub const KIND_MESH: u32 = 5;

/// Index of the reflectance in a primitive's `f64` record.
pub const PRIM_RHO: usize = 11;

/// The header slots (u32 indices).
pub mod hdr {
    pub const OBJ_U: usize = 0;
    pub const PRIM_U: usize = 1;
    pub const RING_U: usize = 2;
    pub const MESH_U: usize = 3;
    pub const NODE_U: usize = 4;
    pub const ORDER: usize = 5;
    pub const TRIS: usize = 6;
    pub const CAM_U: usize = 7;
    pub const OBJ_F: usize = 8;
    pub const PRIM_F: usize = 9;
    pub const POLY_F: usize = 10;
    pub const NODE_F: usize = 11;
    pub const VERT_F: usize = 12;
    pub const CAM_F: usize = 13;
    pub const N_CAMS: usize = 14;
}

/// One camera of a batch: its scene's object range and where its rays and
/// pixels live in the batch buffers.
#[derive(Clone, Copy, Debug)]
pub struct CamRecord {
    pub obj_start: u32,
    pub obj_count: u32,
    pub width: u32,
    pub height: u32,
    pub samples_per_axis: u32,
    /// First sample of this camera in the batch ray buffer.
    pub ray_start: u32,
    /// First pixel of this camera in the batch output buffer.
    pub out_start: u32,
}

/// Growable sections, concatenated into the two arrays by `finish`.
#[derive(Default)]
pub struct Batch {
    obj_u: Vec<u32>,
    prim_u: Vec<u32>,
    ring_u: Vec<u32>,
    mesh_u: Vec<u32>,
    node_u: Vec<u32>,
    order: Vec<u32>,
    tris: Vec<u32>,
    cam_u: Vec<u32>,
    obj_f: Vec<f64>,
    prim_f: Vec<f64>,
    poly_f: Vec<f64>,
    node_f: Vec<f64>,
    vert_f: Vec<f64>,
    cam_f: Vec<f64>,
    n_cams: u32,
}

fn push_aabb(f: &mut Vec<f64>, b: &Aabb) {
    f.extend([b.lo.x, b.lo.y, b.lo.z, b.hi.x, b.hi.y, b.hi.z]);
}

fn index(n: usize, what: &str) -> u32 {
    u32::try_from(n).unwrap_or_else(|_| panic!("gpu batch: too many {what} for u32 indices: {n}"))
}

impl Batch {
    /// Empty every section, keeping its allocation for the next batch: a
    /// frame with people carries megabytes of mesh data, and fresh
    /// allocations that large are page-faulted in on every call.
    pub fn clear(&mut self) {
        for v in [
            &mut self.obj_u,
            &mut self.prim_u,
            &mut self.ring_u,
            &mut self.mesh_u,
            &mut self.node_u,
            &mut self.order,
            &mut self.tris,
            &mut self.cam_u,
        ] {
            v.clear();
        }
        for v in [
            &mut self.obj_f,
            &mut self.prim_f,
            &mut self.poly_f,
            &mut self.node_f,
            &mut self.vert_f,
            &mut self.cam_f,
        ] {
            v.clear();
        }
        self.n_cams = 0;
    }

    /// Append a scene; returns its object range (start, count).
    pub fn push_scene(&mut self, scene: &Scene) -> (u32, u32) {
        let obj_start = index(self.obj_u.len() / OBJ_U, "objects");
        for o in &scene.objects {
            let prim_start = index(self.prim_u.len() / PRIM_U, "primitives");
            for p in &o.prims {
                self.push_prim(&p.shape, p.material.reflectance());
            }
            self.obj_u
                .extend([o.class as u32, prim_start, index(o.prims.len(), "primitives"), 0]);
            push_aabb(&mut self.obj_f, &o.bounds);
        }
        (obj_start, index(scene.objects.len(), "objects"))
    }

    fn push_prim(&mut self, shape: &Shape, rho: f64) {
        let mut f = [0f64; PRIM_F];
        f[PRIM_RHO] = rho;
        let (kind, i0, i1) = match shape {
            Shape::HPlane { z, polygons } => {
                f[0] = *z;
                let ring_start = index(self.ring_u.len() / RING_U, "rings");
                for poly in polygons {
                    let vert_start = index(self.poly_f.len() / POLY_F, "polygon vertices");
                    for v in poly {
                        self.poly_f.extend([v[0], v[1]]);
                    }
                    self.ring_u.extend([vert_start, index(poly.len(), "polygon vertices")]);
                }
                (KIND_HPLANE, ring_start, index(polygons.len(), "rings"))
            }
            Shape::Box { c, half, yaw } => {
                // The CPU evaluates `yaw.sin_cos()` per ray; the same expression, once.
                let (s, k) = yaw.sin_cos();
                f[..8].copy_from_slice(&[c.x, c.y, c.z, half.x, half.y, half.z, s, k]);
                (KIND_BOX, 0, 0)
            }
            Shape::Cylinder { a, b, r } | Shape::Capsule { a, b, r } => {
                f[..7].copy_from_slice(&[a.x, a.y, a.z, b.x, b.y, b.z, *r]);
                let kind = if matches!(shape, Shape::Cylinder { .. }) {
                    KIND_CYLINDER
                } else {
                    KIND_CAPSULE
                };
                (kind, 0, 0)
            }
            Shape::Sphere { c, r } => {
                f[..4].copy_from_slice(&[c.x, c.y, c.z, *r]);
                (KIND_SPHERE, 0, 0)
            }
            Shape::Mesh(m) => {
                let mesh = index(self.mesh_u.len() / MESH_U, "meshes");
                let node_start = index(self.node_u.len() / NODE_U, "BVH nodes");
                let order_start = index(self.order.len(), "BVH order entries");
                let tri_start = index(self.tris.len() / 3, "triangles");
                let vert_start = index(self.vert_f.len() / VERT_F, "vertices");
                let mut nodes = 0usize;
                for (bounds, first_or_right, count) in m.bvh_nodes() {
                    self.node_u.extend([first_or_right, count]);
                    push_aabb(&mut self.node_f, &bounds);
                    nodes += 1;
                }
                self.order.extend_from_slice(m.bvh_order());
                for t in &m.tris {
                    self.tris.extend(*t);
                }
                for (p, n) in m.positions.iter().zip(&m.normals) {
                    self.vert_f.extend([p.x, p.y, p.z, n.x, n.y, n.z]);
                }
                self.mesh_u.extend([node_start, order_start, tri_start, vert_start]);
                // i1: the node count; an empty mesh (no nodes) is never hit, as on the CPU.
                (KIND_MESH, mesh, index(nodes, "BVH nodes"))
            }
        };
        self.prim_u.extend([kind, i0, i1, 0]);
        self.prim_f.extend(f);
    }

    /// Append a camera with its lights, rendering objects `objects` (from `push_scene`).
    pub fn push_camera(
        &mut self,
        objects: (u32, u32),
        cam: &Fisheye,
        lights: &Lights,
        samples_per_axis: u32,
        to_e: f64,
        ray_start: u32,
        out_start: u32,
    ) -> CamRecord {
        let rec = CamRecord {
            obj_start: objects.0,
            obj_count: objects.1,
            width: cam.width,
            height: cam.height,
            samples_per_axis,
            ray_start,
            out_start,
        };
        self.cam_u.extend([
            rec.obj_start,
            rec.obj_count,
            rec.width,
            rec.height,
            rec.samples_per_axis,
            rec.ray_start,
            rec.out_start,
            lights.moon.is_some() as u32,
        ]);
        let led = &lights.led;
        let (travel, irr) = lights
            .moon
            .map_or(([0.0; 3], 0.0), |m| ([m.travel.x, m.travel.y, m.travel.z], m.irradiance_w_m2));
        self.cam_f.extend([
            cam.position.x,
            cam.position.y,
            cam.position.z,
            led.position.x,
            led.position.y,
            led.position.z,
            led.axis.x,
            led.axis.y,
            led.axis.z,
            led.i0_w_sr,
            led.m,
            travel[0],
            travel[1],
            travel[2],
            irr,
            to_e,
        ]);
        self.n_cams += 1;
        rec
    }

    /// The two arrays: header, then the sections in header order.
    pub fn finish(self) -> (Vec<u32>, Vec<f64>) {
        let (mut u, mut f) = (Vec::new(), Vec::new());
        self.finish_into(&mut u, &mut f);
        (u, f)
    }

    /// `finish` into reused vectors (their contents are replaced).
    pub fn finish_into(&self, u: &mut Vec<u32>, f: &mut Vec<f64>) {
        u.clear();
        u.resize(U_HEADER, 0);
        let put_u = |u: &mut Vec<u32>, slot: usize, data: &[u32]| {
            u[slot] = index(u.len(), "u32 words");
            u.extend_from_slice(data);
        };
        put_u(u, hdr::OBJ_U, &self.obj_u);
        put_u(u, hdr::PRIM_U, &self.prim_u);
        put_u(u, hdr::RING_U, &self.ring_u);
        put_u(u, hdr::MESH_U, &self.mesh_u);
        put_u(u, hdr::NODE_U, &self.node_u);
        put_u(u, hdr::ORDER, &self.order);
        put_u(u, hdr::TRIS, &self.tris);
        put_u(u, hdr::CAM_U, &self.cam_u);
        u[hdr::N_CAMS] = self.n_cams;
        f.clear();
        f.extend([f64::INFINITY, f64::NEG_INFINITY]);
        debug_assert_eq!(f.len(), F_HEADER);
        let put_f = |u: &mut Vec<u32>, f: &mut Vec<f64>, slot: usize, data: &[f64]| {
            u[slot] = index(f.len(), "f64 words");
            f.extend_from_slice(data);
        };
        put_f(u, f, hdr::OBJ_F, &self.obj_f);
        put_f(u, f, hdr::PRIM_F, &self.prim_f);
        put_f(u, f, hdr::POLY_F, &self.poly_f);
        put_f(u, f, hdr::NODE_F, &self.node_f);
        put_f(u, f, hdr::VERT_F, &self.vert_f);
        put_f(u, f, hdr::CAM_F, &self.cam_f);
        // Storage bindings must not be empty.
        if f.len() < 4 {
            f.resize(4, 0.0);
        }
    }
}

/// Every sample's ray direction and lens factor for `cam`, as the CPU
/// renderer computes them: `cam.ray_dir(u, v)` at the sample's image point
/// and `rel_illum.factor(cam.field_angle(dir))`, 4 f64 per sample, pixels
/// row-major, samples (b, a) row-major inside each pixel.
pub fn camera_rays(cam: &Fisheye, n: u32, rel_illum: crate::camera::RelIllum) -> Vec<f64> {
    use rayon::prelude::*;
    let (w, h) = (cam.width as usize, cam.height as usize);
    let n = n.max(1);
    let per_pixel = (n * n) as usize * 4;
    let mut out = vec![0f64; w * h * per_pixel];
    out.par_chunks_mut(w * per_pixel).enumerate().for_each(|(j, row)| {
        for i in 0..w {
            for b in 0..n {
                for a in 0..n {
                    let u = i as f64 + (a as f64 + 0.5) / n as f64;
                    let v = j as f64 + (b as f64 + 0.5) / n as f64;
                    let d = cam.ray_dir(u, v);
                    let k = rel_illum.factor(cam.field_angle(d));
                    let at = i * per_pixel + ((b * n + a) as usize) * 4;
                    row[at..at + 4].copy_from_slice(&[d.x, d.y, d.z, k]);
                }
            }
        }
    });
    out
}
