//! Public reconstruction datasets through the product's own mapping code
//! (docs/results/recon_eval_preregistration.md, section 3).
//!
//! A dataset reader (tools/recon/manifest.py) writes a frame manifest: per
//! frame a depth image, its scale, the pinhole intrinsics and the
//! camera-to-world pose in the evaluation frame (gravity-aligned, the floor
//! at z = 0, the origin under the first frame's camera, as the map frame is
//! the robot's dock). This module feeds those frames to the product,
//! unchanged:
//!
//! - frames are kept by the product's keyframe spacing applied to the camera
//!   (`SlamConfig::keyframe_dist_m`, `keyframe_angle_rad`), or all of them;
//! - the kept frames are fused at their 6-DoF poses by `tsdf::fuse_views`,
//!   the code path `fuse_at_keyframes` takes: the product's voxel and
//!   truncation, and the z extent `volume_z` takes from the frames' bands
//!   (candidate C1 of docs/results/recon_eval_preregistration.md, Amendment
//!   12's third addendum, bfd10476; before it the extent was `Z_RANGE_M`),
//!   over the observed occupancy plus the margin run.rs gives;
//! - the LiDAR-plane inputs the structure step needs are made from the same
//!   frames by the standard depth-to-scan conversion (as ROS
//!   pointcloud_to_laserscan does): the frame's points within `BAND_M` of
//!   the C1's plane height, the nearest per C1 angular step around the
//!   camera's floor position, as rays into the product's `Occupancy` and as
//!   the keyframe's scan points;
//! - `sitemap::build_from_parts_with` then makes the walls, doors, rooms,
//!   furniture, kinds and ceiling, exactly as after a mapping run.
//!
//! Intrinsics in the manifest follow the datasets' (and OpenCV's) convention,
//! pixel centres at integer coordinates; the product's depth view puts pixel
//! i's centre at i + 0.5 (tsdf.rs `integrate`), so cx and cy gain 0.5 here.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use vigil_mapping::mesh::Mesh;
use vigil_mapping::occupancy::Occupancy;
use vigil_mapping::scan::{c1_ray_fraction, thin, LaserScan};
use vigil_mapping::sitemap::{build_from_parts_with, Built, RunFacts};
use vigil_mapping::structure::StructureConfig;
use vigil_mapping::tsdf::{fuse_views, volume_z, CamPose, DepthView, Tsdf, FUSE_STRIDE, MAX_DEPTH_M};
use vigil_mapping::{Se2, SlamConfig};

pub const MANIFEST_FORMAT: &str = "vigil-recon-frames/1";

/// Height band of the depth-to-scan conversion around the C1's plane,
/// metres [D: ± 5 cm, pre-registered].
pub const BAND_M: f64 = 0.05;

/// Margin of the fused volume beyond the observed occupancy, metres (run.rs).
pub const VOLUME_MARGIN_M: f64 = 0.3;

/// The C1's scan plane above the floor, metres (vigil-hw design, through
/// vigil-world's device list).
pub fn lidar_height_m() -> f64 {
    vigil_world::devices::LIDAR_MOUNT_M as f64
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Frame {
    pub index: usize,
    pub t: f64,
    /// 16-bit depth image (PNG), absolute path.
    pub depth: PathBuf,
    /// Depth units per metre (TUM 5000, millimetres 1000).
    pub depth_scale: f64,
    #[serde(default)]
    pub rgb: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    pub fx: f64,
    pub fy: f64,
    /// Principal point, pixel centres at integer coordinates (OpenCV).
    pub cx: f64,
    pub cy: f64,
    /// Camera to evaluation frame, row-major 4 x 4; camera axes x right,
    /// y down, z forward (OpenCV).
    #[serde(rename = "T_eval_cam")]
    pub t_eval_cam: [f64; 16],
    /// The C1's scan at this frame, when the frames are the robot rig's
    /// renders (tools/recon/render_rig.py): the structure step then takes the
    /// robot's own LiDAR, not the depth band.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan: Option<ScanIn>,
}

/// One C1 revolution as its driver delivers it, with the base pose it was
/// taken from (evaluation frame).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ScanIn {
    /// Range per ray, metres; null for no return. Ray i at i · step_deg CCW
    /// from the base's +x.
    pub ranges_m: Vec<Option<f32>>,
    pub step_deg: f32,
    /// Base pose [x, y, heading rad].
    pub base: [f64; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Manifest {
    pub format: String,
    pub dataset: String,
    pub sequence: String,
    #[serde(rename = "T_eval_from_dataset")]
    pub t_eval_from_dataset: [f64; 16],
    pub frames: Vec<Frame>,
    /// Everything else the reader recorded (sources, floor fit), kept as is.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Manifest {
    pub fn read(path: &Path) -> Result<Manifest, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let m: Manifest = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if m.format != MANIFEST_FORMAT {
            return Err(format!("{}: format {:?}, expected {MANIFEST_FORMAT:?}", path.display(), m.format));
        }
        Ok(m)
    }

    /// The same manifest with only `keep` (indices into `frames`).
    pub fn subset(&self, keep: &[usize]) -> Manifest {
        Manifest {
            frames: keep.iter().map(|&i| self.frames[i].clone()).collect(),
            ..self.clone()
        }
    }
}

/// The camera pose of a row-major camera-to-world matrix, as the product's
/// depth view takes it (optical axis, image right, image down).
pub fn cam_pose(t: &[f64; 16]) -> CamPose {
    CamPose {
        position: [t[3], t[7], t[11]],
        right: [t[0], t[4], t[8]],
        down: [t[1], t[5], t[9]],
        axis: [t[2], t[6], t[10]],
    }
}

fn angle_between(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let na = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    let nb = (b[0] * b[0] + b[1] * b[1] + b[2] * b[2]).sqrt();
    (dot / (na * nb)).clamp(-1.0, 1.0).acos()
}

/// Indices of the frames the product would fuse: the first, then each frame
/// whose camera moved `keyframe_dist_m` or whose optical axis turned
/// `keyframe_angle_rad` since the last one kept.
pub fn keyframes(frames: &[Frame], cfg: &SlamConfig) -> Vec<usize> {
    let mut keep: Vec<usize> = Vec::new();
    for (i, f) in frames.iter().enumerate() {
        let p = cam_pose(&f.t_eval_cam);
        let take = match keep.last() {
            None => true,
            Some(&j) => {
                let q = cam_pose(&frames[j].t_eval_cam);
                let d = ((p.position[0] - q.position[0]).powi(2) + (p.position[1] - q.position[1]).powi(2) + (p.position[2] - q.position[2]).powi(2)).sqrt();
                d >= cfg.keyframe_dist_m || angle_between(p.axis, q.axis) >= cfg.keyframe_angle_rad
            }
        };
        if take {
            keep.push(i);
        }
    }
    keep
}

/// A 16-bit greyscale PNG as millimetres (0 = no depth).
pub fn read_depth_mm(path: &Path, depth_scale: f64) -> Result<(u32, u32, Vec<u16>), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let decoder = png::Decoder::new(std::io::BufReader::new(file));
    let mut reader = decoder.read_info().map_err(|e| format!("{}: {e}", path.display()))?;
    let info = reader.info();
    if info.bit_depth != png::BitDepth::Sixteen || info.color_type != png::ColorType::Grayscale {
        return Err(format!("{}: {:?} {:?}, expected 16-bit greyscale", path.display(), info.bit_depth, info.color_type));
    }
    let (w, h) = (info.width, info.height);
    let mut buf = vec![0u8; reader.output_buffer_size().ok_or_else(|| format!("{}: image too large", path.display()))?];
    reader.next_frame(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
    let mm = buf
        .chunks_exact(2)
        .take((w * h) as usize)
        .map(|b| {
            let v = u16::from_be_bytes([b[0], b[1]]) as f64;
            (v / depth_scale * 1000.0).round().clamp(0.0, u16::MAX as f64) as u16
        })
        .collect();
    Ok((w, h, mm))
}

/// The product's view of one frame (principal point moved to its pixel-centre
/// convention).
pub fn depth_view<'a>(f: &Frame, depth_mm: &'a [u16]) -> DepthView<'a> {
    DepthView {
        width: f.width,
        height: f.height,
        fx: f.fx,
        fy: f.fy,
        cx: f.cx + 0.5,
        cy: f.cy + 0.5,
        depth_mm,
        pose: cam_pose(&f.t_eval_cam),
        max_depth_m: MAX_DEPTH_M,
    }
}

/// The camera on the floor plane: its position and the heading of its
/// optical axis (of the image's down direction turned by −90° when the axis
/// is vertical).
pub fn floor_pose(p: &CamPose) -> Se2 {
    let (ax, ay) = (p.axis[0], p.axis[1]);
    let th = if ax.hypot(ay) > 1e-6 { ay.atan2(ax) } else { p.down[1].atan2(p.down[0]) };
    Se2::new(p.position[0], p.position[1], th)
}

/// One frame as a scan in the C1's plane: the points of `view` whose height
/// lies within `BAND_M` of `plane_m`, at most `MAX_DEPTH_M` away, the nearest
/// per `step_rad` of bearing from the camera's floor position, map frame.
pub fn band_scan(view: &DepthView, plane_m: f64, step_rad: f64) -> Vec<[f64; 2]> {
    let p0 = view.pose.position;
    let (ax, rt, dn) = (view.pose.axis, view.pose.right, view.pose.down);
    let bins = (std::f64::consts::TAU / step_rad).round() as usize;
    let mut best: Vec<Option<(f64, [f64; 2])>> = vec![None; bins];
    for j in 0..view.height {
        for i in 0..view.width {
            let z = view.depth_mm[(j * view.width + i) as usize] as f64 / 1000.0;
            if z <= 0.0 || z > view.max_depth_m {
                continue;
            }
            let xn = (i as f64 + 0.5 - view.cx) / view.fx;
            let yn = (j as f64 + 0.5 - view.cy) / view.fy;
            let q = [
                p0[0] + z * (xn * rt[0] + yn * dn[0] + ax[0]),
                p0[1] + z * (xn * rt[1] + yn * dn[1] + ax[1]),
                p0[2] + z * (xn * rt[2] + yn * dn[2] + ax[2]),
            ];
            if (q[2] - plane_m).abs() > BAND_M {
                continue;
            }
            let (dx, dy) = (q[0] - p0[0], q[1] - p0[1]);
            let r = dx.hypot(dy);
            let b = ((dy.atan2(dx).rem_euclid(std::f64::consts::TAU)) / step_rad) as usize % bins;
            if best[b].is_none_or(|(rb, _)| r < rb) {
                best[b] = Some((r, [q[0], q[1]]));
            }
        }
    }
    best.into_iter().flatten().map(|(_, p)| p).collect()
}

/// What one pass of the product over a manifest made.
pub struct ReconRun {
    pub kept: Vec<usize>,
    pub occupancy: Occupancy,
    /// Keyframe poses (camera on the floor) and scan points in their frame.
    pub keyframes: Vec<(Se2, Vec<[f64; 2]>)>,
    pub tsdf: Tsdf,
    /// The volume's bounds in the map frame: [x0, y0, z0, x1, y1, z1], with
    /// [z0, z1] the extent `volume_z` gave it (candidate C1).
    pub bounds: [f64; 6],
    pub built: Built,
    pub fused_pixels: usize,
    /// The structure step's input: the C1 scans ("lidar") or the depth band.
    pub structure_input: &'static str,
    pub seconds: f64,
}

/// The product over the frames `kept` of `m`: occupancy and scans from the
/// depth band, the TSDF, then the site map.
pub fn run(m: &Manifest, kept: &[usize]) -> Result<ReconRun, String> {
    let start = std::time::Instant::now();
    let cfg = SlamConfig::default();
    let plane = lidar_height_m();
    let step = vigil_sim::lidar::ANGLE_STEP_DEG.to_radians();
    // The occupancy around the cameras, out to the depth the product trusts.
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for &i in kept {
        let p = cam_pose(&m.frames[i].t_eval_cam).position;
        for a in 0..2 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    if kept.is_empty() {
        return Err("no frames".into());
    }
    // Every kept frame carries a C1 scan (robot-rig renders): the LiDAR feeds the structure step.
    let lidar = kept.iter().all(|&i| m.frames[i].scan.is_some());
    let reach = if lidar { vigil_sim::lidar::WHITE_TARGET.range_m } else { MAX_DEPTH_M } + 1.0;
    let mut occ = Occupancy::new([lo[0] - reach, lo[1] - reach], [hi[0] + reach, hi[1] + reach], cfg.map_res_m);
    let mut depth: Vec<Vec<u16>> = Vec::with_capacity(kept.len());
    let mut keyframes = Vec::with_capacity(kept.len());
    for &i in kept {
        let f = &m.frames[i];
        let (w, h, mm) = read_depth_mm(&f.depth, f.depth_scale)?;
        if (w, h) != (f.width, f.height) {
            return Err(format!("{}: {w} x {h}, the manifest says {} x {}", f.depth.display(), f.width, f.height));
        }
        if let (true, Some(s)) = (lidar, &f.scan) {
            // The robot's own LiDAR, through the product's scan type, as slam.rs integrates it.
            let base = Se2::new(s.base[0], s.base[1], s.base[2]);
            let scan = LaserScan::from_driver(&s.ranges_m, s.step_deg);
            for (o, p) in scan.deskewed_rays(Se2::IDENTITY, c1_ray_fraction) {
                occ.integrate_ray(base.apply(o), base.apply(p), f.t as f32);
            }
            keyframes.push((base, thin(scan.deskewed_points(Se2::IDENTITY, c1_ray_fraction), cfg.point_spacing_m)));
        } else {
            let view = depth_view(f, &mm);
            let pose = floor_pose(&view.pose);
            let pts = band_scan(&view, plane, step);
            for p in &pts {
                occ.integrate_ray(pose.xy(), *p, f.t as f32);
            }
            let local: Vec<[f64; 2]> = pts.iter().map(|p| pose.inverse().apply(*p)).collect();
            keyframes.push((pose, thin(local, cfg.point_spacing_m)));
        }
        depth.push(mm);
    }
    let b = occ.observed_bounds().ok_or("the depth band saw nothing")?;
    let (c0, c1) = (occ.centre_of((b[0], b[1])), occ.centre_of((b[2] - 1, b[3] - 1)));
    let xy = [c0[0] - VOLUME_MARGIN_M, c0[1] - VOLUME_MARGIN_M, c1[0] + VOLUME_MARGIN_M, c1[1] + VOLUME_MARGIN_M];
    let views: Vec<(DepthView, f32)> = kept.iter().zip(&depth).map(|(&i, mm)| (depth_view(&m.frames[i], mm), m.frames[i].t as f32)).collect();
    // The product's volume and fusion (tsdf.rs `fuse_views`, candidate
    // C1); the bounds' z is the extent `volume_z` gives it.
    let z = volume_z(&views, FUSE_STRIDE);
    let bounds = [xy[0], xy[1], z[0], xy[2], xy[3], z[1]];
    let fused_pixels: usize = views.iter().map(|(v, _)| vigil_mapping::tsdf::fused_pixels(v, FUSE_STRIDE)).sum();
    let tsdf = fuse_views(xy, &views);
    let facts = RunFacts {
        space_id: format!("{}/{}", m.dataset, m.sequence),
        robot_id: "dataset".into(),
        outcome: "dataset".into(),
        duration_s: kept.last().map_or(0.0, |&i| m.frames[i].t - m.frames[kept[0]].t),
        distance_m: kept.windows(2).map(|w| keyframe_distance(&m.frames[w[0]], &m.frames[w[1]])).sum(),
        back_on_dock: false,
    };
    let kfs: Vec<(Se2, &[[f64; 2]])> = keyframes.iter().map(|(p, pts)| (*p, pts.as_slice())).collect();
    let built = build_from_parts_with(&occ, &kfs, Some(&tsdf), &facts, kfs.len() as u32, 0, 0, &StructureConfig::default());
    Ok(ReconRun {
        kept: kept.to_vec(),
        occupancy: occ,
        keyframes,
        tsdf,
        bounds,
        built,
        fused_pixels,
        structure_input: if lidar { "lidar" } else { "depth band" },
        seconds: start.elapsed().as_secs_f64(),
    })
}

fn keyframe_distance(a: &Frame, b: &Frame) -> f64 {
    let (p, q) = (cam_pose(&a.t_eval_cam).position, cam_pose(&b.t_eval_cam).position);
    (p[0] - q[0]).hypot(p[1] - q[1])
}

/// A mesh as binary little-endian PLY (float vertices, uchar-count int faces).
pub fn ply_bytes(mesh: &Mesh) -> Vec<u8> {
    let mut out = format!(
        "ply\nformat binary_little_endian 1.0\ncomment vigil-mapping marching cubes\nelement vertex {}\nproperty float x\nproperty float y\nproperty float z\nelement face {}\nproperty list uchar int vertex_indices\nend_header\n",
        mesh.positions.len(),
        mesh.triangles.len()
    )
    .into_bytes();
    for p in &mesh.positions {
        for v in p {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    for t in &mesh.triangles {
        out.push(3);
        for v in t {
            out.extend_from_slice(&(*v as i32).to_le_bytes());
        }
    }
    out
}

/// The robot's depth rig as the product defines it: the D435's mount on the
/// base and its product mode's intrinsics (OpenCV convention, as the
/// manifests carry them), for the sensor-gap renders.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Rig {
    /// Optical centre in the base frame, metres.
    pub mount_m: [f64; 3],
    pub tilt_deg: f64,
    pub width: u32,
    pub height: u32,
    pub fx: f64,
    pub fy: f64,
    pub cx: f64,
    pub cy: f64,
    pub max_depth_m: f64,
    pub lidar_height_m: f64,
    /// The C1 on the base: its position (x forward, y left), ray step and
    /// range on a white target (vigil-robot, vigil-sim: the datasheet's).
    pub lidar_mount_xy_m: [f64; 2],
    pub lidar_step_deg: f64,
    pub lidar_max_range_m: f64,
}

pub fn robot_rig() -> Rig {
    let mount = vigil_robot::depth::DepthMount::default();
    let k = vigil_optics::depth::D435::new(vigil_world::robot_sensors::DEPTH_MODE, 0).intrinsics();
    Rig {
        mount_m: mount.position.map(|v| v as f64),
        tilt_deg: (mount.tilt_rad as f64).to_degrees(),
        width: k.width,
        height: k.height,
        fx: k.fx,
        fy: k.fy,
        cx: k.cx - 0.5,
        cy: k.cy - 0.5,
        max_depth_m: MAX_DEPTH_M,
        lidar_height_m: lidar_height_m(),
        lidar_mount_xy_m: vigil_robot::lidar::mount_xy().map(|v| v as f64),
        lidar_step_deg: vigil_sim::lidar::ANGLE_STEP_DEG,
        lidar_max_range_m: vigil_sim::lidar::WHITE_TARGET.range_m,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_mapping::tsdf::VOXEL_M;

    fn frame(t: [f64; 16], depth: PathBuf, w: u32, h: u32) -> Frame {
        Frame {
            index: 0,
            t: 0.0,
            depth,
            depth_scale: 1000.0,
            rgb: None,
            width: w,
            height: h,
            fx: 60.0,
            fy: 60.0,
            cx: (w as f64 - 1.0) / 2.0,
            cy: (h as f64 - 1.0) / 2.0,
            t_eval_cam: t,
            scan: None,
        }
    }

    /// A camera at (x, y, z) looking along +x (OpenCV axes: x right = −y,
    /// y down = −z, z forward = +x).
    fn looking_along_x(x: f64, y: f64, z: f64) -> [f64; 16] {
        [0.0, 0.0, 1.0, x, -1.0, 0.0, 0.0, y, 0.0, -1.0, 0.0, z, 0.0, 0.0, 0.0, 1.0]
    }

    fn write_png(path: &Path, w: u32, h: u32, v: impl Fn(u32, u32) -> u16) {
        let file = std::fs::File::create(path).unwrap();
        let mut e = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        e.set_color(png::ColorType::Grayscale);
        e.set_depth(png::BitDepth::Sixteen);
        let mut wr = e.write_header().unwrap();
        let data: Vec<u8> = (0..h).flat_map(|j| (0..w).map(move |i| (i, j))).flat_map(|(i, j)| v(i, j).to_be_bytes()).collect();
        wr.write_image_data(&data).unwrap();
    }

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vigil-recon-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn opencv_pose_becomes_the_products_camera_axes() {
        let p = cam_pose(&looking_along_x(1.0, 2.0, 1.5));
        assert_eq!(p.position, [1.0, 2.0, 1.5]);
        assert_eq!(p.axis, [1.0, 0.0, 0.0]);
        assert_eq!(p.right, [0.0, -1.0, 0.0]);
        assert_eq!(p.down, [0.0, 0.0, -1.0]);
        let s = floor_pose(&p);
        assert!((s.x - 1.0).abs() < 1e-12 && (s.y - 2.0).abs() < 1e-12 && s.th.abs() < 1e-12);
    }

    #[test]
    fn keyframes_follow_the_products_spacing() {
        let cfg = SlamConfig::default();
        let f = |x: f64| frame(looking_along_x(x, 0.0, 1.0), PathBuf::new(), 4, 4);
        let frames: Vec<Frame> = [0.0, 0.1, 0.2, 0.26, 0.3, 0.52].iter().map(|&x| f(x)).collect();
        assert_eq!(keyframes(&frames, &cfg), vec![0, 3, 5]);
        // A turn of the optical axis by 50° is a keyframe without moving.
        let mut turned = f(0.0);
        let (s, c) = 50f64.to_radians().sin_cos();
        // Rotate the camera about the vertical: axis (c, s, 0), right (s, −c, 0).
        turned.t_eval_cam = [s, 0.0, c, 0.0, -c, 0.0, s, 0.0, 0.0, -1.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        assert_eq!(keyframes(&[f(0.0), turned], &cfg), vec![0, 1]);
    }

    #[test]
    fn depth_png_reads_as_millimetres_at_its_scale() {
        let d = tmpdir("png");
        let p = d.join("d.png");
        write_png(&p, 3, 2, |i, j| (i + 3 * j) as u16 * 5000);
        let (w, h, mm) = read_depth_mm(&p, 5000.0).unwrap();
        assert_eq!((w, h), (3, 2));
        assert_eq!(mm, vec![0, 1000, 2000, 3000, 4000, 5000]);
    }

    /// A level camera 0.6 m up, 2 m in front of a flat wall at x = 2: the
    /// fused surface lies on the wall, and the depth band at the C1's height
    /// (0.3 m below the camera: rows 0.15 · 60 px below the centre, inside
    /// the 48-row image) gives wall points 2 m ahead, occupied there and free
    /// before.
    #[test]
    fn a_wall_seen_by_a_level_camera_lands_in_the_volume_and_the_scan() {
        let d = tmpdir("wall");
        let (w, h) = (64u32, 48u32);
        let p = d.join("wall.png");
        // Depth along the optical axis to the plane x = 2 is 2 m for every pixel.
        write_png(&p, w, h, |_, _| 2000);
        let f = frame(looking_along_x(0.0, 0.0, 0.6), p, w, h);
        let m = Manifest {
            format: MANIFEST_FORMAT.into(),
            dataset: "test".into(),
            sequence: "wall".into(),
            t_eval_from_dataset: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            frames: vec![f],
            extra: Default::default(),
        };
        let r = run(&m, &[0]).unwrap();
        assert_eq!(r.fused_pixels, (w * h) as usize);
        // Candidate C1: the bounds' z is the extent `volume_z` gave the
        // volume. This wall's band stays below the old top, so the top is
        // `Z_RANGE_M`[1].
        // The plane x = 2 has no floor under it: its lowest row's band ends
        // at 0.6 − 2.09 · 23.5/60 = −0.22 m, below `Z_RANGE_M`[0], so the
        // bottom is one 16-voxel block lower.
        let z_range = vigil_mapping::tsdf::Z_RANGE_M;
        assert_eq!([r.bounds[2], r.bounds[5]].map(f64::to_bits), [z_range[0] - 16.0 * VOXEL_M, z_range[1]].map(f64::to_bits));
        assert_eq!(r.tsdf.origin, [r.bounds[0], r.bounds[1], r.bounds[2]]);
        let scan = &r.keyframes[0].1;
        assert!(!scan.is_empty(), "the band sees the wall");
        for q in scan {
            assert!((q[0] - 2.0).abs() < 0.01, "{q:?}");
        }
        let cell = |x: f64| r.occupancy.state(r.occupancy.cell_of([x, 0.0]).unwrap());
        // The wall's return lands on the cell boundary at x = 2: one of the
        // two cells holds it (one hit, L_HIT ≥ L_OCC).
        assert!(cell(1.99) == vigil_mapping::Cell::Occupied || cell(2.01) == vigil_mapping::Cell::Occupied);
        assert_eq!(cell(1.0), vigil_mapping::Cell::Free, "rays cross it on their way to the wall");
        // The zero crossing of the fused volume along the axis at 0.6 m is at the wall.
        let t = &r.tsdf;
        let v = t.voxel_of([0.5, 0.0, 0.6]).unwrap();
        let mut crossing = None;
        for i in v[0]..t.n[0] - 1 {
            let (a, b) = (t.index(i, v[1], v[2]), t.index(i + 1, v[1], v[2]));
            if t.w[a] > 0.0 && t.w[b] > 0.0 && t.d[a] > 0.0 && t.d[b] <= 0.0 {
                crossing = Some(t.origin[0] + (i as f64 + 0.5 + t.d[a] as f64 / (t.d[a] - t.d[b]) as f64) * t.voxel);
            }
        }
        let x = crossing.expect("a surface");
        assert!((x - 2.0).abs() < 0.02, "{x}");
    }

    /// Candidate C1 (Amendment 12's third addendum): a level camera 1.55 m
    /// up, 2 m from a wall, with a tall view (fy 20 px over 48 rows: the
    /// wall from −0.8 to 3.9 m, one row at the C1 LiDAR's plane), has its
    /// band reach above the old top (2.7 m). The bounds' z is `volume_z`'s extent of the
    /// frame, the volume is allocated over it, and the wall is meshed above
    /// 2.7 m.
    #[test]
    fn a_band_above_the_old_top_raises_the_bounds_and_the_volume() {
        let d = tmpdir("high");
        let (w, h) = (64u32, 48u32);
        let p = d.join("wall.png");
        write_png(&p, w, h, |_, _| 2000);
        let mut f = frame(looking_along_x(0.0, 0.0, 1.55), p.clone(), w, h);
        f.fy = 20.0;
        let m = Manifest {
            format: MANIFEST_FORMAT.into(),
            dataset: "test".into(),
            sequence: "high".into(),
            t_eval_from_dataset: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            frames: vec![f.clone()],
            extra: Default::default(),
        };
        let r = run(&m, &[0]).unwrap();
        let (_, _, mm) = read_depth_mm(&p, f.depth_scale).unwrap();
        let z = volume_z(&[(depth_view(&f, &mm), f.t as f32)], FUSE_STRIDE);
        assert!(z[1] > 3.0, "{z:?}");
        assert_eq!([r.bounds[2], r.bounds[5]].map(f64::to_bits), z.map(f64::to_bits));
        assert_eq!(r.tsdf.origin, [r.bounds[0], r.bounds[1], r.bounds[2]]);
        assert_eq!(r.tsdf.n[2], ((z[1] - z[0]) / VOXEL_M).ceil() as usize);
        let mesh = vigil_mapping::mesh::marching_cubes(&r.tsdf, 1.0);
        assert!(mesh.positions.iter().any(|q| q[2] > 2.8 && (q[0] - 2.0).abs() < 0.02));
    }

    /// With a C1 scan on every frame the structure step takes the LiDAR: a
    /// base at the centre of a 4 m square room, every ray to its wall.
    #[test]
    fn frames_with_scans_feed_the_lidar_to_the_structure_step() {
        let d = tmpdir("lidar");
        let p = d.join("blank.png");
        write_png(&p, 8, 6, |_, _| 0);
        let step = vigil_sim::lidar::ANGLE_STEP_DEG as f32;
        let mount = vigil_robot::lidar::mount_xy();
        let n = vigil_sim::lidar::rays_per_scan();
        // From the scanner at (mount, 0) facing +x, the range to the square |x|, |y| = 2.
        let ranges: Vec<Option<f32>> = (0..n)
            .map(|i| {
                let a = (i as f64 * step as f64).to_radians();
                let (c, s) = (a.cos(), a.sin());
                let ox = mount[0] as f64;
                let tx = if c > 1e-9 { (2.0 - ox) / c } else if c < -1e-9 { (-2.0 - ox) / c } else { f64::INFINITY };
                let ty = if s.abs() > 1e-9 { 2.0 / s.abs() } else { f64::INFINITY };
                Some(tx.min(ty) as f32)
            })
            .collect();
        let mut f = frame(looking_along_x(0.0, 0.0, 0.275), p, 8, 6);
        f.scan = Some(ScanIn { ranges_m: ranges, step_deg: step, base: [0.0, 0.0, 0.0] });
        let m = Manifest {
            format: MANIFEST_FORMAT.into(),
            dataset: "test".into(),
            sequence: "square".into(),
            t_eval_from_dataset: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            frames: vec![f],
            extra: Default::default(),
        };
        let r = run(&m, &[0]).unwrap();
        assert_eq!(r.structure_input, "lidar");
        let state = |x: f64, y: f64| r.occupancy.state(r.occupancy.cell_of([x, y]).unwrap());
        assert!(state(2.01, 0.5) == vigil_mapping::Cell::Occupied || state(1.99, 0.5) == vigil_mapping::Cell::Occupied);
        assert_eq!(state(0.5, 0.5), vigil_mapping::Cell::Free);
        // The keyframe holds the scan's points in the base frame, on the square.
        for q in &r.keyframes[0].1 {
            assert!((q[0].abs().max(q[1].abs()) - 2.0).abs() < 0.002, "{q:?}");
        }
    }

    #[test]
    fn mesh_ply_header_counts_match() {
        let m = Mesh {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            triangles: vec![[0, 1, 2]],
            first_seen_s: vec![0.0; 3],
        };
        let b = ply_bytes(&m);
        let text = String::from_utf8_lossy(&b).to_string();
        assert!(text.contains("element vertex 3") && text.contains("element face 1"));
        let header_end = text.find("end_header\n").unwrap() + "end_header\n".len();
        assert_eq!(b.len(), header_end + 3 * 12 + (1 + 12));
    }

    #[test]
    fn the_robot_rig_is_the_products() {
        let r = robot_rig();
        assert!((r.mount_m[2] - 0.275).abs() < 1e-6, "{r:?}");
        assert!((r.tilt_deg - 12.0).abs() < 1e-4);
        assert_eq!((r.width, r.height), (424, 240));
        // 0.30 m, carried as f32 by vigil-world.
        assert!((r.lidar_height_m - 0.30).abs() < 1e-6);
    }
}
