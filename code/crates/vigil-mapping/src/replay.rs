//! The onboarding replay (`vigil-mapreplay/2`, vigil-contract mapreplay.rs)
//! as the robot writes it after mapping, for the onboarding view: its pose
//! per scan, every keyframe's LiDAR points and new-surface depth points at
//! the keyframe's final pose, the occupancy with first-seen times, the 3D
//! surface file, and the site map's objects with when they appeared.
//!
//! The robot produces these from its own data (SLAM, the fused depth, the
//! site map); the simulation lab and a real robot call the same functions.

use crate::geom::Se2;
use crate::mesh::Mesh;
use crate::occupancy::{Cell, Occupancy};
use crate::slam::Keyframe;
use crate::tsdf::{mounted_camera, KeyframeDepth, MAX_DEPTH_M};
use sha2::{Digest, Sha256};
/// The upload caps (vigil-contract, so the gateway shares them without the mapping stack).
pub use vigil_contract::{MAX_MANIFEST_BYTES, MAX_MESH_BYTES, MAX_PAYLOAD_BYTES, MAX_SITEMAP_BYTES};
use vigil_contract::{
    MapReplayManifest, ReplayGrid, ReplayObject, ReplayProvenance, ReplaySection, RobotSpec, SiteMap, DEPTH_VOXEL_M, MAP_REPLAY_FORMAT,
};

pub fn sha256_hex(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn mm(v: f64) -> i16 {
    (v * 1000.0).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16
}

fn ds(t: f32) -> u16 {
    if t.is_nan() {
        u16::MAX
    } else {
        (t * 10.0).round().clamp(0.0, (u16::MAX - 1) as f32) as u16
    }
}

/// What the replay is made from.
pub struct ReplayInputs<'a> {
    pub space_id: &'a str,
    pub robot: RobotSpec,
    pub duration_s: f32,
    pub lidar_height_m: f32,
    /// The robot's own estimate at the scans to show (t, pose).
    pub poses: &'a [(f64, Se2)],
    /// SLAM's keyframes at their final (loop-closed) poses.
    pub keyframes: &'a [Keyframe],
    /// Per keyframe, its new-surface depth points (`depth_batches`); None
    /// without the depth camera.
    pub depth_batches: Option<&'a [Vec<[f32; 3]>]>,
    pub occupancy: &'a Occupancy,
    /// The structure's plan frame (`Structure::frame.rot`), if it ran.
    pub plan_rotation_rad: Option<f64>,
}

/// Every keyframe's depth image back-projected at the keyframe's final pose
/// through the camera's mount (every second pixel), keeping a point only for
/// a `DEPTH_VOXEL_M` voxel no earlier keyframe filled: the cloud as it
/// accumulated.
pub fn depth_batches(keyframes: &[Keyframe], frames: &[KeyframeDepth], mount: [f64; 3], tilt_rad: f64) -> Vec<Vec<[f32; 3]>> {
    let voxel = DEPTH_VOXEL_M as f64;
    let mut seen = std::collections::HashSet::new();
    let mut out = vec![Vec::new(); keyframes.len()];
    for f in frames {
        let Some(kf) = keyframes.get(f.keyframe) else { continue };
        let cam = mounted_camera(kf.pose, mount, tilt_rad);
        for v in (0..f.height).step_by(2) {
            for u in (0..f.width).step_by(2) {
                let z = f.depth_mm[(v * f.width + u) as usize] as f64 / 1000.0;
                if z <= 0.0 || z > MAX_DEPTH_M {
                    continue;
                }
                let (x, y) = ((u as f64 - f.cx) / f.fx * z, (v as f64 - f.cy) / f.fy * z);
                let p: [f64; 3] = std::array::from_fn(|k| cam.position[k] + cam.axis[k] * z + cam.right[k] * x + cam.down[k] * y);
                if seen.insert(p.map(|c| (c / voxel).floor() as i32)) {
                    out[f.keyframe].push(p.map(|c| c as f32));
                }
            }
        }
    }
    out
}

/// An object needs the manager's confirmation below this fit [D: the
/// classifier's half-way score], or with a close runner-up kind.
pub const CONFIRM_BELOW: f32 = 0.5;

/// The site map's objects as the replay shows them appear: first seen when
/// the median map cell under the footprint was, classified at the end.
/// `front_measured[i]` says whether furniture item i's front was seen.
pub fn objects(map: &SiteMap, occ: &Occupancy, end_s: f32, front_measured: &[bool]) -> Vec<ReplayObject> {
    map.furniture
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let (s, c) = (f.item.yaw_rad as f64).sin_cos();
            let (hx, hy) = (f.item.size_m[0] as f64 / 2.0, f.item.size_m[1] as f64 / 2.0);
            let ctr = [f.item.position[0] as f64, f.item.position[1] as f64];
            let mut ts: Vec<f32> = (0..occ.h)
                .flat_map(|y| (0..occ.w).map(move |x| (x, y)))
                .filter_map(|cell| {
                    let p = occ.centre_of(cell);
                    let (dx, dy) = (p[0] - ctr[0], p[1] - ctr[1]);
                    let inside = (c * dx + s * dy).abs() <= hx && (-s * dx + c * dy).abs() <= hy;
                    let t = occ.first_seen_s[cell.1 * occ.w + cell.0];
                    (inside && !t.is_nan()).then_some(t)
                })
                .collect();
            ts.sort_by(|a, b| a.total_cmp(b));
            ReplayObject {
                id: f.item.id.clone(),
                first_seen_s: ts.get(ts.len() / 2).copied().unwrap_or(end_s),
                classified_s: end_s,
                confidence: f.kind_score,
                needs_confirmation: f.kind_score < CONFIRM_BELOW || f.alternative.is_some(),
                front_measured: front_measured.get(i).copied().unwrap_or(false),
            }
        })
        .collect()
}

/// The mesh file (vigil-contract mapreplay.rs): `u32 vertices, u32
/// triangles`, per vertex `i16 x_mm, y_mm, z_mm, u16 first_seen_ds`, then per
/// triangle three `u16` indices (≤ 65 535 vertices) or `u32`, all LE.
pub fn mesh_bytes(m: &Mesh) -> Result<Vec<u8>, String> {
    let narrow = m.positions.len() <= u16::MAX as usize;
    let mut out = Vec::with_capacity(8 + m.positions.len() * 8 + m.triangles.len() * if narrow { 6 } else { 12 });
    out.extend((m.positions.len() as u32).to_le_bytes());
    out.extend((m.triangles.len() as u32).to_le_bytes());
    for (p, t) in m.positions.iter().zip(&m.first_seen_s) {
        p.iter().for_each(|v| out.extend(mm(*v as f64).to_le_bytes()));
        out.extend(ds(*t).to_le_bytes());
    }
    for t in &m.triangles {
        for v in t {
            if narrow {
                out.extend((*v as u16).to_le_bytes());
            } else {
                out.extend(v.to_le_bytes());
            }
        }
    }
    if out.len() > MAX_MESH_BYTES {
        return Err(format!("mesh {} bytes, over the {MAX_MESH_BYTES}-byte cap", out.len()));
    }
    Ok(out)
}

/// The mesh file read back (the inverse of `mesh_bytes`): positions to the
/// millimetre, first-seen times to the decisecond (`u16::MAX`, never seen, as NaN, as `ds` writes it).
pub fn decode_mesh(b: &[u8]) -> Result<Mesh, String> {
    let u32_at = |o: usize| -> Result<u32, String> {
        b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok_or_else(|| format!("mesh: short at byte {o}"))
    };
    let (nv, nt) = (u32_at(0)? as usize, u32_at(4)? as usize);
    let narrow = nv <= u16::MAX as usize;
    let need = 8 + nv * 8 + nt * if narrow { 6 } else { 12 };
    if b.len() != need {
        return Err(format!("mesh: {} bytes for {nv} vertices and {nt} triangles (expected {need})", b.len()));
    }
    let i16_at = |o: usize| i16::from_le_bytes([b[o], b[o + 1]]);
    let u16_at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
    let mut positions = Vec::with_capacity(nv);
    let mut first_seen_s = Vec::with_capacity(nv);
    for k in 0..nv {
        let o = 8 + k * 8;
        positions.push([i16_at(o) as f32 / 1000.0, i16_at(o + 2) as f32 / 1000.0, i16_at(o + 4) as f32 / 1000.0]);
        let ds = u16_at(o + 6);
        first_seen_s.push(if ds == u16::MAX { f32::NAN } else { ds as f32 / 10.0 });
    }
    let base = 8 + nv * 8;
    let triangles = (0..nt)
        .map(|k| {
            if narrow {
                let o = base + k * 6;
                [u16_at(o) as u32, u16_at(o + 2) as u32, u16_at(o + 4) as u32]
            } else {
                let o = base + k * 12;
                [0, 4, 8].map(|d| u32::from_le_bytes([b[o + d], b[o + d + 1], b[o + d + 2], b[o + d + 3]]))
            }
        })
        .collect();
    Ok(Mesh { positions, triangles, first_seen_s })
}


/// Encode the replay; returns (manifest, payload), or an error if the payload
/// would exceed `MAX_PAYLOAD_BYTES` (the run fails rather than truncates).
pub fn encode(
    inp: &ReplayInputs,
    sitemap_file: &str,
    sitemap_json: &[u8],
    payload_name: &str,
    provenance: ReplayProvenance,
    objects: Vec<ReplayObject>,
) -> Result<(MapReplayManifest, Vec<u8>), String> {
    let mut out = Vec::new();
    let mut sections = Vec::new();
    let mut section = |name: &str, out: &mut Vec<u8>, start: usize, count: u32| {
        sections.push(ReplaySection { name: name.into(), offset: start as u64, bytes: (out.len() - start) as u64, count });
    };
    let start = out.len();
    for (t, p) in inp.poses {
        for v in [*t as f32, p.x as f32, p.y as f32, p.th as f32] {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    section("poses", &mut out, start, inp.poses.len() as u32);
    let batch = |k: usize| inp.depth_batches.and_then(|b| b.get(k)).map_or(0, |b| b.len()) as u32;
    let start = out.len();
    let (mut lidar_n, mut depth_n) = (0u32, 0u32);
    for (k, kf) in inp.keyframes.iter().enumerate() {
        for v in [kf.t as f32, kf.pose.x as f32, kf.pose.y as f32, kf.pose.th as f32] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in [lidar_n, kf.points.len() as u32, depth_n, batch(k)] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        lidar_n += kf.points.len() as u32;
        depth_n += batch(k);
    }
    section("keyframes", &mut out, start, inp.keyframes.len() as u32);
    let start = out.len();
    for kf in inp.keyframes {
        for q in &kf.points {
            let w = kf.pose.apply(*q);
            out.extend_from_slice(&mm(w[0]).to_le_bytes());
            out.extend_from_slice(&mm(w[1]).to_le_bytes());
        }
    }
    section("lidar", &mut out, start, lidar_n);
    if let Some(batches) = inp.depth_batches {
        let start = out.len();
        for p in batches.iter().flatten() {
            for c in p {
                out.extend_from_slice(&mm(*c as f64).to_le_bytes());
            }
        }
        section("depth", &mut out, start, depth_n);
    }
    let occ = inp.occupancy;
    let b = occ.observed_bounds().unwrap_or([0, 0, occ.w, occ.h]);
    let c = occ.crop(b);
    let start = out.len();
    for y in 0..c.h {
        for x in 0..c.w {
            out.push(match c.state((x, y)) {
                Cell::Unknown => 0u8,
                Cell::Free => 1,
                Cell::Occupied => 2,
            });
            out.extend_from_slice(&ds(c.first_seen_s[y * c.w + x]).to_le_bytes());
        }
    }
    section("grid", &mut out, start, (c.w * c.h) as u32);
    if out.len() > MAX_PAYLOAD_BYTES {
        return Err(format!("replay payload {} bytes, over the {MAX_PAYLOAD_BYTES}-byte cap", out.len()));
    }
    if sitemap_json.len() > MAX_SITEMAP_BYTES {
        return Err(format!("site map {} bytes, over the {MAX_SITEMAP_BYTES}-byte cap", sitemap_json.len()));
    }
    let manifest = MapReplayManifest {
        format: MAP_REPLAY_FORMAT.into(),
        space_id: inp.space_id.into(),
        robot: inp.robot.clone(),
        duration_s: inp.duration_s,
        lidar_height_m: inp.lidar_height_m,
        sitemap_file: sitemap_file.into(),
        sitemap_sha256: sha256_hex(sitemap_json),
        payload: payload_name.into(),
        payload_sha256: sha256_hex(&out),
        payload_bytes: out.len() as u64,
        sections,
        grid: ReplayGrid { origin: [c.origin[0] as f32, c.origin[1] as f32], res: c.res as f32, w: c.w as u32, h: c.h as u32 },
        provenance,
        objects,
        plan_rotation_rad: inp.plan_rotation_rad,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?.len();
    if manifest_bytes > MAX_MANIFEST_BYTES {
        return Err(format!("replay manifest {manifest_bytes} bytes, over the {MAX_MANIFEST_BYTES}-byte cap"));
    }
    Ok((manifest, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mesh written and read back: positions to the millimetre, times to
    /// the decisecond, a never-seen vertex still never seen, and a file of
    /// the wrong length refused.
    #[test]
    fn mesh_files_read_back() {
        let m = Mesh { positions: vec![[1.2344, -0.5, 2.0], [0.0, 0.1, 0.2], [3.0, 3.0, 0.0]], triangles: vec![[0, 1, 2]], first_seen_s: vec![12.34, f32::NAN, 0.0] };
        let back = decode_mesh(&mesh_bytes(&m).unwrap()).unwrap();
        assert_eq!(back.triangles, m.triangles);
        for (a, b) in back.positions.iter().zip(&m.positions) {
            assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 0.0005 + 1e-6), "{a:?} {b:?}");
        }
        assert!((back.first_seen_s[0] - 12.3).abs() < 1e-4 && back.first_seen_s[1].is_nan() && back.first_seen_s[2] == 0.0);
        let bytes = mesh_bytes(&m).unwrap();
        assert!(decode_mesh(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn keyframe_batches_tile_the_point_sections() {
        let kf = |t: f64, x: f64, n: usize| Keyframe { pose: Se2::new(x, 0.0, 0.0), t, points: (0..n).map(|i| [i as f64 * 0.1, 0.5]).collect() };
        let keyframes = [kf(0.0, 0.0, 3), kf(1.0, 0.25, 2)];
        let depth = vec![vec![[0.1f32, 0.2, 0.3]], vec![[1.0, 1.0, 0.5], [1.05, 1.0, 0.5]]];
        let mut occ = Occupancy::new([-1.0, -1.0], [1.0, 1.0], 0.5);
        occ.first_seen_s[0] = 0.4;
        let robot = RobotSpec {
            name: "robot".into(),
            base_diameter_m: 0.46,
            base_height_m: 0.34,
            neck_min_m: 0.0,
            neck_max_m: 0.7,
            head_diameter_m: 0.2,
            head_height_m: 0.18,
            wheel_diameter_m: 0.16,
            max_speed_room_m_s: 0.5,
            max_speed_corridor_m_s: 0.8,
            mass_kg: 20.0,
            compute: Vec::new(),
        };
        let inputs = ReplayInputs {
            space_id: "test",
            robot,
            duration_s: 2.0,
            lidar_height_m: 0.3,
            poses: &[(0.0, Se2::IDENTITY), (1.0, Se2::new(0.25, 0.0, 0.0))],
            keyframes: &keyframes,
            depth_batches: Some(&depth),
            occupancy: &occ,
            plan_rotation_rad: Some(1.5668),
        };
        let prov = ReplayProvenance { command: String::new(), commit: String::new(), inputs: Vec::new(), tag: String::new() };
        let (m, payload) = encode(&inputs, "s.json", b"{}", "p.bin", prov, Vec::new()).expect("under the cap");
        let sec = |n: &str| m.sections.iter().find(|s| s.name == n).cloned().expect(n);
        assert_eq!((sec("keyframes").count, sec("lidar").count, sec("depth").count), (2, 5, 3));
        assert_eq!((sec("lidar").bytes, sec("depth").bytes, sec("keyframes").bytes), (20, 18, 64));
        // The second keyframe's batches start where the first one's end.
        let k1 = sec("keyframes").offset as usize + 32;
        let word = |o: usize| u32::from_le_bytes(payload[o..o + 4].try_into().expect("4 bytes"));
        assert_eq!([word(k1 + 16), word(k1 + 20), word(k1 + 24), word(k1 + 28)], [3, 2, 1, 2]);
        // Its first LiDAR point is at its final pose: (0.25 + 0.0, 0.5) → 250, 500 mm.
        let p = sec("lidar").offset as usize + 4 * 3;
        assert_eq!([i16::from_le_bytes([payload[p], payload[p + 1]]), i16::from_le_bytes([payload[p + 2], payload[p + 3]])], [250, 500]);
        assert_eq!(m.payload_sha256, sha256_hex(&payload));
        assert_eq!(m.format, MAP_REPLAY_FORMAT);
        // The plan frame goes out exactly (f64), and a manifest without it reads as None.
        let json = serde_json::to_value(&m).expect("json");
        assert_eq!(json["planRotationRad"].as_f64(), Some(1.5668));
        let mut old = json.clone();
        old.as_object_mut().expect("object").remove("planRotationRad");
        assert_eq!(serde_json::from_value::<MapReplayManifest>(old).expect("old manifest").plan_rotation_rad, None);
    }
}
