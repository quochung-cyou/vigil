//! GPU vs CPU on scenes that use every primitive kind: the GPU must give the
//! CPU reference's class and range for every pixel and its signal to the
//! precision of the f32 cos^m (render.wgsl header).
//!
//! These tests need the GPU. On a machine without one they fail with the
//! reason; set VIGIL_OPTICS_SKIP_GPU_TESTS=1 to skip them explicitly.

use super::*;
use crate::camera::{Fisheye, RelIllum};
use crate::geometry::{Shape, V3};
use crate::mesh::TriMesh;
use crate::render::{render_cpu, Lights, Settings};
use crate::scene::{Class, Material, Object, Prim, Scene};
use crate::sensor::SensorParams;
use crate::sources::{LedArray, Moon};
use std::sync::Arc;

/// Relative signal tolerance: the LED pattern's cos^m is evaluated in f32.
pub const SIGNAL_REL_TOL: f64 = 1e-5;
/// Range tolerance, m (f64 geometry; f32 output).
pub const RANGE_TOL_M: f64 = 1e-5;

fn gpu() -> Option<&'static Gpu> {
    if std::env::var("VIGIL_OPTICS_SKIP_GPU_TESTS").as_deref() == Ok("1") {
        eprintln!("VIGIL_OPTICS_SKIP_GPU_TESTS=1: GPU parity test skipped");
        return None;
    }
    Some(context().unwrap_or_else(|e| panic!("GPU backend unavailable ({e}); set VIGIL_OPTICS_SKIP_GPU_TESTS=1 to skip")))
}

fn cube(c: V3, s: f64) -> TriMesh {
    let p: Vec<V3> = (0..8)
        .map(|i| {
            c + V3::new(
                if i & 1 == 0 { -s } else { s },
                if i & 2 == 0 { -s } else { s },
                if i & 4 == 0 { -s } else { s },
            )
        })
        .collect();
    let n: Vec<V3> = p.iter().map(|&v| (v - c).normalized()).collect();
    let faces = [[0, 1, 3, 2], [4, 6, 7, 5], [0, 4, 5, 1], [2, 3, 7, 6], [0, 2, 6, 4], [1, 5, 7, 3]];
    let mut tris = Vec::new();
    for f in faces {
        tris.push([f[0], f[1], f[2]]);
        tris.push([f[0], f[2], f[3]]);
    }
    TriMesh::new(p, n, tris)
}

/// An L-shaped room with every primitive kind in it.
pub fn test_room() -> Scene {
    let floor_polys = vec![
        vec![[0.0, 0.0], [4.0, 0.0], [4.0, 3.0], [0.0, 3.0]],
        vec![[4.0, 0.0], [6.0, 0.0], [6.0, 1.5], [4.0, 1.5]],
    ];
    let plane = |z: f64, m, c| {
        Object::new(
            c,
            vec![Prim::new(
                Shape::HPlane {
                    z,
                    polygons: floor_polys.clone(),
                },
                m,
            )],
        )
    };
    let wall = |c: V3, half: V3, yaw: f64| Prim::new(Shape::Box { c, half, yaw }, Material::WhiteWall);
    // A mesh of many small cubes (deep BVH) next to one big cube.
    let mut mp = Vec::new();
    let mut mn = Vec::new();
    let mut mt = Vec::new();
    for i in 0..40 {
        let k = cube(V3::new(2.5 + (i % 5) as f64 * 0.12, 1.8 + (i / 5) as f64 * 0.11, 0.3 + (i % 3) as f64 * 0.2), 0.04);
        let base = mp.len() as u32;
        mp.extend(k.positions);
        mn.extend(k.normals);
        mt.extend(k.tris.iter().map(|t| [t[0] + base, t[1] + base, t[2] + base]));
    }
    Scene {
        objects: vec![
            plane(0.0, Material::OakFloor, Class::Floor),
            plane(2.4, Material::WhiteWall, Class::Wall),
            Object::new(
                Class::Wall,
                vec![
                    wall(V3::new(2.0, -0.05, 1.2), V3::new(2.1, 0.05, 1.2), 0.0),
                    wall(V3::new(-0.05, 1.5, 1.2), V3::new(0.05, 1.6, 1.2), 0.0),
                    wall(V3::new(3.0, 3.05, 1.2), V3::new(3.1, 0.05, 1.2), 0.0),
                ],
            ),
            Object::new(
                Class::Bed,
                vec![Prim::new(
                    Shape::Box {
                        c: V3::new(1.2, 1.0, 0.25),
                        half: V3::new(1.0, 0.45, 0.25),
                        yaw: 0.35,
                    },
                    Material::Bedding,
                )],
            ),
            Object::new(
                Class::Robot,
                vec![
                    Prim::new(
                        Shape::Cylinder {
                            a: V3::new(3.2, 0.8, 0.0),
                            b: V3::new(3.25, 0.82, 0.34),
                            r: 0.23,
                        },
                        Material::RobotShell,
                    ),
                    Prim::new(
                        Shape::Sphere {
                            c: V3::new(3.22, 0.81, 0.6),
                            r: 0.09,
                        },
                        Material::RobotShell,
                    ),
                ],
            ),
            Object::new(
                Class::Walker,
                vec![Prim::new(
                    Shape::Capsule {
                        a: V3::new(1.0, 2.2, 0.1),
                        b: V3::new(1.6, 2.5, 0.9),
                        r: 0.05,
                    },
                    Material::MetalFrame,
                )],
            ),
            Object::new(
                Class::Person,
                vec![
                    Prim::new(Shape::Mesh(Arc::new(TriMesh::new(mp, mn, mt))), Material::Body(vigil_body::Surface::Cotton)),
                    Prim::new(Shape::Mesh(Arc::new(cube(V3::new(4.8, 0.7, 0.5), 0.3))), Material::Body(vigil_body::Surface::SkinLight)),
                    // An empty mesh is never hit.
                    Prim::new(Shape::Mesh(Arc::new(TriMesh::new(vec![], vec![], vec![]))), Material::Foliage),
                ],
            ),
        ],
    }
}

/// Compare a GPU image with the CPU reference; returns (worst relative
/// signal error, worst range error, pixels with signal).
pub fn compare(cpu: &Image, gpu: &Image) -> (f64, f64, usize) {
    assert_eq!((cpu.width, cpu.height), (gpu.width, gpu.height));
    let (mut worst_sig, mut worst_range, mut lit) = (0f64, 0f64, 0usize);
    let mut worst_at = None;
    for (i, (a, b)) in cpu.px.iter().zip(&gpu.px).enumerate() {
        assert_eq!(a.class, b.class, "pixel {i} ({}, {}): class cpu {} gpu {}", i % cpu.width, i / cpu.width, a.class, b.class);
        let dr = (a.range_m as f64 - b.range_m as f64).abs();
        worst_range = worst_range.max(dr);
        for (x, y) in [(a.signal_e, b.signal_e), (a.moon_e, b.moon_e)] {
            let (x, y) = (x as f64, y as f64);
            if x == 0.0 && y == 0.0 {
                continue;
            }
            let rel = (x - y).abs() / x.abs().max(y.abs());
            if rel > worst_sig {
                worst_sig = rel;
                worst_at = Some((i % cpu.width, i / cpu.width, *a, *b));
            }
        }
        if a.signal_e > 0.0 {
            lit += 1;
        }
    }
    if worst_sig > SIGNAL_REL_TOL || worst_range > RANGE_TOL_M {
        eprintln!("worst pixel (x, y, cpu, gpu): {worst_at:?}");
    }
    (worst_sig, worst_range, lit)
}

fn check(scene: &Scene, cam: &Fisheye, lights: &Lights, n: u32, rel: RelIllum) {
    let Some(g) = gpu() else { return };
    let sensor = SensorParams::imx708_night();
    let s = Settings {
        samples_per_axis: n,
        rel_illum: rel,
    };
    let cpu = render_cpu(scene, cam, lights, &sensor, &s);
    let gpu = g
        .render(&Job {
            scene,
            cam,
            lights,
            sensor: &sensor,
            settings: &s,
        })
        .expect("gpu render");
    let (sig, range, lit) = compare(&cpu, &gpu);
    eprintln!("{}×{} n={n} {rel:?}: worst signal rel {sig:.2e}, worst range {range:.2e} m, lit {lit}", cam.width, cam.height);
    assert!(lit > cam.width as usize, "scene barely lit: {lit} pixels");
    assert!(sig <= SIGNAL_REL_TOL, "signal differs by {sig:e}");
    assert!(range <= RANGE_TOL_M, "range differs by {range} m");
}

#[test]
fn corner_camera_every_primitive_with_moon() {
    let pos = V3::new(5.6, 0.2, 2.3);
    let axis = V3::new(-0.7, 0.45, -0.55);
    let cam = Fisheye::matching_hfov(160, 90, 102.0, pos, axis);
    let lights = Lights {
        led: LedArray::ceiling_node(pos, axis),
        moon: Some(Moon::full_moon_south()),
    };
    for n in [1, 3] {
        check(&test_room(), &cam, &lights, n, RelIllum::Cos4);
    }
    check(&test_room(), &cam, &lights, 2, RelIllum::EquidistantPupil);
}

/// Odd size, looking straight down: the centre sample's ray is exactly the
/// axis (0, 0, −1), so its inverse direction has infinite components.
#[test]
fn straight_down_axis_aligned_rays() {
    let pos = V3::new(2.0, 1.5, 2.39);
    let down = V3::new(0.0, 0.0, -1.0);
    let cam = Fisheye::matching_hfov(95, 55, 102.0, pos, down);
    assert_eq!(cam.ray_dir(47.5, 27.5), cam.axis);
    let lights = Lights {
        led: LedArray::ceiling_node(pos, down),
        moon: None,
    };
    check(&test_room(), &cam, &lights, 1, RelIllum::Cos4);
}

/// The triangle-mesh BVH alone, seen straight down: every pixel's nearest
/// triangle as on the CPU.
#[test]
fn mesh_bvh_straight_down() {
    let Some(g) = gpu() else { return };
    let room = test_room();
    let person = room.objects.iter().find(|o| o.class == Class::Person).expect("person").clone();
    let scene = Scene { objects: vec![person] };
    let pos = V3::new(2.0, 1.5, 2.39);
    let down = V3::new(0.0, 0.0, -1.0);
    let cam = Fisheye::matching_hfov(95, 55, 102.0, pos, down);
    let lights = Lights {
        led: LedArray::ceiling_node(pos, down),
        moon: None,
    };
    let sensor = SensorParams::imx708_night();
    let s = Settings {
        samples_per_axis: 1,
        rel_illum: RelIllum::Cos4,
    };
    let cpu = render_cpu(&scene, &cam, &lights, &sensor, &s);
    let gpu = g
        .render(&Job {
            scene: &scene,
            cam: &cam,
            lights: &lights,
            sensor: &sensor,
            settings: &s,
        })
        .expect("gpu render");
    let bad: Vec<(usize, usize, f32, f32)> = cpu
        .px
        .iter()
        .zip(&gpu.px)
        .enumerate()
        .filter(|(_, (a, b))| (a.range_m - b.range_m).abs() > 1e-5 || a.class != b.class)
        .map(|(i, (a, b))| (i % cam.width as usize, i / cam.width as usize, a.range_m, b.range_m))
        .collect();
    for &(x, y, _, _) in bad.iter().take(3) {
        let d = cam.ray_dir(x as f64 + 0.5, y as f64 + 0.5);
        eprintln!("pixel ({x}, {y}) ray {d:?}: triangles crossed (t, prim, tri, u, v):");
        for (pi, p) in scene.objects[0].prims.iter().enumerate() {
            let Shape::Mesh(m) = &p.shape else { continue };
            for (ti, t) in m.tris.iter().enumerate() {
                let a = m.positions[t[0] as usize];
                let (e1, e2) = (m.positions[t[1] as usize] - a, m.positions[t[2] as usize] - a);
                let pv = d.cross(e2);
                let det = e1.dot(pv);
                if det.abs() < 1e-14 {
                    continue;
                }
                let s = pos - a;
                let (u, q) = (s.dot(pv) / det, s.cross(e1));
                let v = d.dot(q) / det;
                let tt = e2.dot(q) / det;
                if (-1e-9..=1.0 + 1e-9).contains(&u) && v >= -1e-9 && u + v <= 1.0 + 1e-9 && tt > 0.0 && tt < 2.3 {
                    eprintln!("  {tt:.9} prim {pi} tri {ti} u {u:e} v {v:e} u+v-1 {:e}", u + v - 1.0);
                }
            }
        }
    }
    if let Some(&(x, y, _, _)) = bad.first() {
        debug_ray_against_cpu(g, &scene, &cam, &lights, &sensor, &s, y * cam.width as usize + x);
    }
    assert!(bad.is_empty(), "{} pixels differ: {:?}", bad.len(), &bad[..bad.len().min(12)]);
}

/// For one sample of a one-mesh scene: every BVH node's slab test and every
/// triangle's Möller–Trumbore values, GPU against CPU.
fn debug_ray_against_cpu(g: &Gpu, scene: &Scene, cam: &Fisheye, lights: &Lights, sensor: &SensorParams, s: &Settings, sample: usize) {
    use crate::geometry::Ray;
    use wgpu::util::DeviceExt;
    let Shape::Mesh(m) = &scene.objects[0].prims[0].shape else { panic!("mesh first") };
    let nodes: Vec<_> = m.bvh_nodes().collect();
    let ntris = m.tris.len();
    let entry = "@group(0) @binding(4) var<storage, read_write> DBG: array<f64>;\n\
        @compute @workgroup_size(1) fn debug_ray() {\n\
          let sidx = u32(DBG[0]);\n\
          let cf = U[H_CAM_F];\n\
          let o = fv3(cf);\n\
          let d = vec3<f64>(RAYS[sidx * 4u], RAYS[sidx * 4u + 1u], RAYS[sidx * 4u + 2u]);\n\
          let mu = U[H_MESH_U];\n\
          let node0 = U[mu]; let tri0 = U[mu + 2u]; let vert0 = U[mu + 3u];\n\
          let inv_d = inv3(d);\n\
          var w = 16u;\n\
          for (var ni = 0u; ni < u32(DBG[1]); ni++) {\n\
            let lo = fv3(U[H_NODE_F] + (node0 + ni) * NODE_F);\n\
            let hi = fv3(U[H_NODE_F] + (node0 + ni) * NODE_F + 3u);\n\
            DBG[w] = select(0.0lf, 1.0lf, aabb_hit(lo, hi, o, inv_d, RAY_EPS_M, 100.0lf)); w++;\n\
          }\n\
          for (var ti = 0u; ti < u32(DBG[2]); ti++) {\n\
            let tb = U[H_TRIS] + (tri0 + ti) * 3u;\n\
            let va = fv3(U[H_VERT_F] + (vert0 + U[tb]) * VERT_F);\n\
            let e1 = fv3(U[H_VERT_F] + (vert0 + U[tb + 1u]) * VERT_F) - va;\n\
            let e2 = fv3(U[H_VERT_F] + (vert0 + U[tb + 2u]) * VERT_F) - va;\n\
            let pv = cross3(d, e2);\n\
            let det = dot3(e1, pv);\n\
            let inv = 1.0lf / det;\n\
            let sv = o - va;\n\
            let u = dot3(sv, pv) * inv;\n\
            let qv = cross3(sv, e1);\n\
            let v = dot3(d, qv) * inv;\n\
            DBG[w] = det; DBG[w + 1u] = u; DBG[w + 2u] = v; DBG[w + 3u] = dot3(e2, qv) * inv; w += 4u;\n\
          }\n\
          DBG[4] = mesh_hit(o, d, 0u, RAY_EPS_M, 100.0lf).t;\n\
        }";
    let src = format!("{SHADER_WGSL}\n{entry}");
    let (bgl, pl) = layout(g, &[(0, true), (1, true), (2, true), (4, false)]);
    let pipe = compute_pipeline(&g.device, &src, "debug_ray", (1, 1, 1), &pl).expect("debug kernel compiles");
    // The scene, camera and rays exactly as render_batch lays them out.
    let mut batch = flatten::Batch::default();
    let objects = batch.push_scene(scene);
    let n = s.samples_per_axis.max(1);
    let pitch = cam.pixel_pitch_m();
    let to_e = sensor.responsivity_e_per_w() * pitch * pitch / (n * n) as f64;
    batch.push_camera(objects, cam, lights, n, to_e, 0, 0);
    let (u, f) = batch.finish();
    let rays = flatten::camera_rays(cam, n, s.rel_illum);
    let mut dbg = vec![0f64; 16 + nodes.len() + 4 * ntris];
    dbg[0] = sample as f64;
    dbg[1] = nodes.len() as f64;
    dbg[2] = ntris as f64;
    let mk = |bytes: &[u8], usage| g.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytes, usage });
    let bu = mk(bytemuck::cast_slice(&u), wgpu::BufferUsages::STORAGE);
    let bf = mk(bytemuck::cast_slice(&f), wgpu::BufferUsages::STORAGE);
    let br = mk(bytemuck::cast_slice(&rays), wgpu::BufferUsages::STORAGE);
    let bd = mk(bytemuck::cast_slice(&dbg), wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let size = (dbg.len() * 8) as u64;
    let rb = g.device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let bind = g.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &bgl,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: bu.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: bf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: br.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 4, resource: bd.as_entire_binding() },
        ],
    });
    let mut enc = g.device.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipe);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    enc.copy_buffer_to_buffer(&bd, 0, &rb, 0, Some(size));
    g.queue.submit([enc.finish()]);
    rb.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    g.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let out: Vec<f64> = bytemuck::cast_slice(&rb.slice(..).get_mapped_range().expect("view")).to_vec();
    // The CPU's values for the same ray.
    let d = crate::geometry::V3::new(rays[sample * 4], rays[sample * 4 + 1], rays[sample * 4 + 2]);
    let ray = Ray { o: cam.position, d };
    let inv_d = crate::geometry::V3::new(1.0 / d.x, 1.0 / d.y, 1.0 / d.z);
    eprintln!("debug ray {sample}: gpu mesh t {} cpu mesh t {:?}", out[4], m.intersect(&ray, 1e-6, 100.0).map(|h| h.t));
    for (ni, (b, _, count)) in nodes.iter().enumerate() {
        let cpu_hit = b.hit(&ray, inv_d, 1e-6, 100.0);
        let gpu_hit = out[16 + ni] == 1.0;
        if cpu_hit != gpu_hit {
            eprintln!("  node {ni} (count {count}): cpu {cpu_hit} gpu {gpu_hit} bounds {b:?}");
        }
    }
    for ti in 0..ntris {
        let t = m.tris[ti];
        let a = m.positions[t[0] as usize];
        let (e1, e2) = (m.positions[t[1] as usize] - a, m.positions[t[2] as usize] - a);
        let pv = d.cross(e2);
        let det = e1.dot(pv);
        let inv = 1.0 / det;
        let sv = cam.position - a;
        let u = sv.dot(pv) * inv;
        let qv = sv.cross(e1);
        let v = d.dot(qv) * inv;
        let tt = e2.dot(qv) * inv;
        let w = 16 + nodes.len() + 4 * ti;
        let gv = [out[w], out[w + 1], out[w + 2], out[w + 3]];
        let cv = [det, u, v, tt];
        if gv.iter().zip(&cv).any(|(x, y)| x.to_bits() != y.to_bits()) {
            eprintln!("  tri {ti}: cpu (det, u, v, t) {cv:?} gpu {gv:?}");
        }
    }
}

/// Storage-buffer bind group layout entries: (binding, read-only).
fn layout(g: &Gpu, entries: &[(u32, bool)]) -> (wgpu::BindGroupLayout, wgpu::PipelineLayout) {
    let e: Vec<wgpu::BindGroupLayoutEntry> = entries
        .iter()
        .map(|&(binding, read_only)| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        })
        .collect();
    let bgl = g.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &e });
    let pl = g.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });
    (bgl, pl)
}

/// Run `body` (WGSL computing `OUT[i]` from `A[i]`, `B[i]`) over the pairs,
/// compiled as the renderer is (NoContraction passthrough), or with
/// `naga_default` through wgpu's own WGSL path. `C[0]` is 1.0 from a buffer.
fn run_f64_kernel(g: &Gpu, body: &str, a: &[f64], b: &[f64]) -> Vec<f64> {
    run_f64_kernel_with(g, body, a, b, false)
}

fn run_f64_kernel_with(g: &Gpu, body: &str, a: &[f64], b: &[f64], naga_default: bool) -> Vec<f64> {
    use wgpu::util::DeviceExt;
    let src = format!(
        "@group(0) @binding(0) var<storage, read> A: array<f64>;\n\
         @group(0) @binding(1) var<storage, read> B: array<f64>;\n\
         @group(0) @binding(2) var<storage, read_write> OUT: array<f64>;\n\
         @group(0) @binding(3) var<storage, read> C: array<f64>;\n\
         {}\n\
         @compute @workgroup_size(64) fn main(@builtin(global_invocation_id) gid: vec3<u32>) {{\n\
           let i = gid.x; if (i >= arrayLength(&A)) {{ return; }}\n\
           OUT[i] = f(A[i], B[i]) + C[1];\n\
         }}",
        body
    );
    let d = &g.device;
    let (bgl, pl) = layout(g, &[(0, true), (1, true), (2, false), (3, true)]);
    let pipe = if naga_default {
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("f64 kernel"),
            source: wgpu::ShaderSource::Wgsl(src.into()),
        });
        d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: Some(&pl),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        })
    } else {
        compute_pipeline(d, &src, "main", (64, 1, 1), &pl).expect("kernel compiles")
    };
    let buf = |v: &[f64], usage| d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(v), usage });
    let ba = buf(a, wgpu::BufferUsages::STORAGE);
    let bb = buf(b, wgpu::BufferUsages::STORAGE);
    // C[1] = 0.0 keeps the binding used by every kernel (+0.0 is exact).
    let bc = buf(&[1.0, 0.0], wgpu::BufferUsages::STORAGE);
    let bytes = (a.len() * 8) as u64;
    let out = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: bytes, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let rb = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: bytes, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &bgl,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: ba.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: bb.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: out.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: bc.as_entire_binding() },
        ],
    });
    let mut enc = d.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipe);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups((a.len() as u32).div_ceil(64), 1, 1);
    }
    enc.copy_buffer_to_buffer(&out, 0, &rb, 0, Some(bytes));
    g.queue.submit([enc.finish()]);
    rb.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    d.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let v: Vec<f64> = bytemuck::cast_slice(&rb.slice(..).get_mapped_range().expect("view")).to_vec();
    v
}

/// Operands spread over many binades (deterministic).
fn operands(n: usize) -> (Vec<f64>, Vec<f64>) {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let m = (x >> 11) as f64 / (1u64 << 53) as f64;
        (m + 0.5) * 2f64.powi(((x >> 3) % 40) as i32 - 20) * if x & 1 == 0 { 1.0 } else { -1.0 }
    };
    ((0..n).map(|_| next()).collect(), (0..n).map(|_| next()).collect())
}

/// The device's f64 `/` and `sqrt` give the correctly rounded (IEEE 754)
/// results the CPU computes; SPIR-V does not require it, so it is checked.
#[test]
fn f64_division_and_sqrt_match_ieee() {
    let Some(g) = gpu() else { return };
    let (a, b) = operands(200_000);
    let count = |got: &[f64], want: &dyn Fn(usize) -> f64| (0..got.len()).filter(|&i| got[i].to_bits() != want(i).to_bits()).count();
    let div = run_f64_kernel(g, "fn f(x: f64, y: f64) -> f64 { return x / y; }", &a, &b);
    let sqrt = run_f64_kernel(g, "fn f(x: f64, y: f64) -> f64 { return sqrt(abs(x)); }", &a, &b);
    let (d, s) = (count(&div, &|i| a[i] / b[i]), count(&sqrt, &|i| a[i].abs().sqrt()));
    eprintln!("of {} operand pairs, not IEEE-rounded: `/` {d}, sqrt {s}", a.len());
    assert_eq!((d, s), (0, 0));
}

/// f64 literals and constants reach the GPU with full f64 precision.
#[test]
fn f64_literals_are_exact() {
    let Some(g) = gpu() else { return };
    let a = vec![1.0f64; 4];
    let lits = [3.1f64, 1e-4, 1e-6, 1e-12];
    let src = "const LIT: f64 = 1e-6lf;\nfn f(x: f64, y: f64) -> f64 { if (y == 0.0lf) { return 3.1lf; } if (y == 1.0lf) { return 1e-4lf; } if (y == 2.0lf) { return LIT; } return 1e-12lf; }";
    let got = run_f64_kernel(g, src, &a, &[0.0, 1.0, 2.0, 3.0]);
    for (g, w) in got.iter().zip(lits) {
        assert_eq!(g.to_bits(), w.to_bits(), "literal {w:e} arrives as {g:e}");
    }
}

/// x·k − y with y = round(x·k) (from the CPU) is exactly 0 in IEEE
/// arithmetic; fused into one FMA it is the rounding error of x·k. Compiled
/// as the renderer is (spirv.rs, NoContraction) it must be 0 everywhere;
/// through wgpu's default WGSL path the driver fuses.
#[test]
fn products_are_not_fused_into_fma() {
    let Some(g) = gpu() else { return };
    let (a, _) = operands(200_000);
    let k = 3.1f64;
    let b: Vec<f64> = a.iter().map(|x| x * k).collect();
    // k is read from a buffer so the compiler cannot fold it.
    let body = "fn f(x: f64, y: f64) -> f64 { let k = C[0] * 3.1lf; return x * k - y; }";
    let ours = run_f64_kernel(g, body, &a, &b);
    let default = run_f64_kernel_with(g, body, &a, &b, true);
    let nonzero = |v: &[f64]| v.iter().filter(|&&z| z != 0.0).count();
    eprintln!(
        "x·k − round(x·k) ≠ 0 in {} pairs: NoContraction {}, wgpu default path {}",
        a.len(),
        nonzero(&ours),
        nonzero(&default)
    );
    assert_eq!(nonzero(&ours), 0, "products fused despite NoContraction");
}

/// Two room nodes in one apartment: both cameras share the scene in one
/// batch, and each image equals its CPU reference.
#[test]
fn two_cameras_share_one_scene() {
    let Some(g) = gpu() else { return };
    let sensor = SensorParams::imx708_night();
    let s = Settings {
        samples_per_axis: 2,
        rel_illum: RelIllum::Cos4,
    };
    let room = test_room();
    let cams = [
        Fisheye::matching_hfov(64, 36, 102.0, V3::new(5.6, 0.2, 2.3), V3::new(-0.7, 0.45, -0.55)),
        Fisheye::matching_hfov(64, 36, 102.0, V3::new(0.3, 2.8, 2.3), V3::new(0.6, -0.5, -0.6)),
    ];
    let lights: Vec<Lights> = cams
        .iter()
        .map(|c| Lights {
            led: LedArray::ceiling_node(c.position, c.axis),
            moon: None,
        })
        .collect();
    let jobs: Vec<Job> = (0..2)
        .map(|i| Job {
            scene: &room,
            cam: &cams[i],
            lights: &lights[i],
            sensor: &sensor,
            settings: &s,
        })
        .collect();
    let imgs = g.render_batch(&jobs).expect("batch");
    for (job, img) in jobs.iter().zip(&imgs) {
        let cpu = render_cpu(job.scene, job.cam, job.lights, &sensor, &s);
        let (sig, range, _) = compare(&cpu, img);
        assert!(sig <= SIGNAL_REL_TOL && range <= RANGE_TOL_M, "{sig:e} {range}");
    }
}

/// A batch renders each camera with its own scene, as separate calls would.
#[test]
fn batch_equals_single_renders() {
    let Some(g) = gpu() else { return };
    let sensor = SensorParams::imx708_night();
    let s = Settings {
        samples_per_axis: 2,
        rel_illum: RelIllum::Cos4,
    };
    let room = test_room();
    let mut moved = test_room();
    moved.objects.truncate(4);
    let cams = [
        Fisheye::matching_hfov(64, 36, 102.0, V3::new(5.6, 0.2, 2.3), V3::new(-0.7, 0.45, -0.55)),
        Fisheye::matching_hfov(80, 45, 102.0, V3::new(0.3, 2.8, 2.3), V3::new(0.6, -0.5, -0.6)),
    ];
    let lights: Vec<Lights> = cams
        .iter()
        .map(|c| Lights {
            led: LedArray::ceiling_node(c.position, c.axis),
            moon: Some(Moon::full_moon_south()),
        })
        .collect();
    let scenes = [&room, &moved];
    let jobs: Vec<Job> = (0..2)
        .map(|i| Job {
            scene: scenes[i],
            cam: &cams[i],
            lights: &lights[i],
            sensor: &sensor,
            settings: &s,
        })
        .collect();
    let batch = g.render_batch(&jobs).expect("batch");
    for (i, job) in jobs.iter().enumerate() {
        let single = g.render(job).expect("single");
        for (a, b) in single.px.iter().zip(&batch[i].px) {
            assert_eq!(a.signal_e.to_bits(), b.signal_e.to_bits());
            assert_eq!(a.range_m.to_bits(), b.range_m.to_bits());
            assert_eq!(a.class, b.class);
        }
        let cpu = render_cpu(job.scene, job.cam, job.lights, &sensor, &s);
        let (sig, range, _) = compare(&cpu, &batch[i]);
        assert!(sig <= SIGNAL_REL_TOL && range <= RANGE_TOL_M, "camera {i}: {sig:e} {range}");
    }
}
