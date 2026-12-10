//! The robot's depth perception (product code: runs on the robot, builds for
//! QNX): what the Intel RealSense D435 on the base front sees, for two jobs
//! the LiDAR cannot do.
//!
//! - **Low obstacles.** The RPLIDAR C1 scans one plane 0.30 m above the
//!   floor; a person lying on the floor is below it. The depth image sees
//!   everything from the floor up to the robot's height, so the speed and
//!   separation rule (`separation`) also counts what is under the LiDAR.
//! - **A second opinion on a fall.** On the way to a resident the room
//!   node reported on the floor, the robot measures how high the person
//!   reaches above the floor.
//!
//! Input: the depth image as the D435 delivers it, Z in mm (0 = no depth),
//! with its pinhole intrinsics; the product runs the camera in its native
//! 424 × 240 mode (D400 datasheet Table 4-2; Min-Z 105 mm, Table 4-12) [D].
//! The mount is the URDF's depth_camera_link (vigil-hw `RobotDesign`),
//! looking straight ahead, level.
//!
//! Steps (all deterministic):
//! 1. Valid pixels to points in the base frame (x forward, y left, z up,
//!    origin on the floor under the base centre).
//! 2. Floor: RANSAC plane among points near the calibrated floor (z = 0 —
//!    the robot stands on it), least-squares refined; points within
//!    `floor_tol_m` of it are floor. With too few candidates the
//!    calibrated plane is used as is (`floor_fitted = false`).
//! 3. Everything else between the floor and `max_height_m`: 5 cm voxels,
//!    26-connected components = clusters.
//! 4. Clearance: the nearest cluster point in the forward sector, as the
//!    LiDAR rule measures it, with the same exclusion of a handled object.
//! 5. Fall view: the clusters at the reported resident position; their top
//!    above the floor and length; whether the image top cuts them off (then
//!    the top is only a lower bound).

use vigil_hw::RobotDesign;

/// Label of a point, also the class byte of the robot's point cloud
/// (vigil-contract `vigil-pointcloud/1`, `classNames` = `LABEL_NAMES`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Label {
    /// Above `max_height_m` (ceiling, high shelves): neither floor nor an obstacle.
    Other = 0,
    Floor = 1,
    Obstacle = 2,
    /// The cluster the fall view picked as the resident.
    Person = 3,
}

pub const LABEL_NAMES: [&str; 4] = ["other", "floor", "obstacle", "person"];

/// A depth image as the camera delivers it.
#[derive(Clone, Debug, PartialEq)]
pub struct DepthImage {
    pub width: u32,
    pub height: u32,
    pub fx: f32,
    pub fy: f32,
    pub cx: f32,
    pub cy: f32,
    /// Row-major Z along the optical axis, mm; 0 = no depth.
    pub depth_mm: Vec<u16>,
}

/// Where the depth camera is on the robot.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct DepthMount {
    /// Optical centre in the base frame, m.
    pub position: [f32; 3],
    /// Upward tilt of the optical axis about the base's y axis, rad.
    pub tilt_rad: f32,
}

impl DepthMount {
    /// The URDF's depth_camera_link: (base radius − 0.03, 0, depth-camera
    /// height), tilted up by the design's `depth_camera_tilt_deg`.
    pub fn of(d: &RobotDesign) -> Self {
        DepthMount {
            position: d.depth_camera_mount().map(|v| v as f32),
            tilt_rad: d.depth_camera_tilt_deg.to_radians() as f32,
        }
    }

    /// A camera-frame point (x right, y down, z forward; RealSense) in the
    /// base frame: axis = (cos t, 0, sin t), right = −y, down = (sin t, 0, −cos t).
    pub fn to_base(&self, cam: [f32; 3]) -> [f32; 3] {
        let (s, c) = self.tilt_rad.sin_cos();
        let [x, y, z] = cam;
        let p = self.position;
        [p[0] + c * z + s * y, p[1] - x, p[2] + s * z - c * y]
    }

    /// Horizontal distance ahead of the camera at which the floor enters the
    /// bottom edge of `img`, m (infinite if the bottom edge looks at or above
    /// the horizon). Nearer, the floor and anything lying on it are out of view.
    pub fn floor_in_view_from_m(&self, img: &DepthImage) -> f32 {
        let below = ((img.height as f32 - img.cy) / img.fy).atan() - self.tilt_rad;
        if below <= 0.0 {
            f32::INFINITY
        } else {
            self.position[2] / below.tan()
        }
    }
}

impl Default for DepthMount {
    fn default() -> Self {
        DepthMount::of(&RobotDesign::default())
    }
}

/// Thresholds of the depth perception. All [D].
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct DepthConfig {
    /// Floor candidates: within this of the calibrated floor, m.
    pub floor_search_m: f32,
    /// Points within this of the fitted floor are floor, m (≈ 3 σ of the
    /// D435's stereo noise at 1.5 m in the 424 × 240 mode).
    pub floor_tol_m: f32,
    pub ransac_iterations: u32,
    /// Fewer floor candidates than this: use the calibrated floor.
    pub min_floor_points: usize,
    /// Points higher than this above the floor are not obstacles, m (the
    /// robot's top with the neck fully out: 0.34 + 0.70 + 0.18 = 1.22 m).
    pub max_height_m: f32,
    pub voxel_m: f32,
    /// Clusters with fewer points are noise.
    pub min_cluster_points: usize,
    /// Rows at the image top: a cluster with pixels here is cut off by the image.
    pub top_rows: u32,
    /// A cluster belongs to the reported person if a point is this close to the report, m.
    pub person_radius_m: f32,
    /// A person whose top is at most this above the floor is on the floor, m.
    pub on_floor_max_top_m: f32,
    /// The D435's stereo baseline, m [DS: D400 datasheet Table 3-49], and
    /// its sub-pixel disparity rms, px [DS: RealSense tuning guide]: the
    /// depth noise σz = z²·σd/(fx·B) the product allows for.
    pub stereo_baseline_m: f32,
    pub subpixel_rms_px: f32,
}

impl Default for DepthConfig {
    fn default() -> Self {
        DepthConfig {
            floor_search_m: 0.10,
            floor_tol_m: 0.04,
            ransac_iterations: 64,
            min_floor_points: 200,
            max_height_m: 1.25,
            voxel_m: 0.05,
            min_cluster_points: 25,
            top_rows: 2,
            person_radius_m: 0.5,
            on_floor_max_top_m: 1.0,
            stereo_baseline_m: 0.050,
            subpixel_rms_px: 0.08,
        }
    }
}

impl DepthConfig {
    /// The D435's depth noise at range `z` for focal length `fx` (px), m.
    pub fn depth_sigma_m(&self, z: f32, fx: f32) -> f32 {
        z * z * self.subpixel_rms_px / (fx * self.stereo_baseline_m)
    }
}

/// A plane n·p + d = 0 with n the unit upward normal; `height(p)` = n·p + d.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Plane {
    pub n: [f32; 3],
    pub d: f32,
}

impl Plane {
    pub const FLOOR: Plane = Plane {
        n: [0.0, 0.0, 1.0],
        d: 0.0,
    };
    pub fn height(&self, p: [f32; 3]) -> f32 {
        self.n[0] * p[0] + self.n[1] * p[1] + self.n[2] * p[2] + self.d
    }
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Cluster {
    /// Indices into `DepthScene::points`.
    pub members: Vec<u32>,
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Highest point above the floor, m.
    pub top_m: f32,
    /// Some pixel lies in the image's top rows: `top_m` is a lower bound.
    pub cut_off: bool,
}

/// One analysed depth frame.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct DepthScene {
    /// Valid pixels as base-frame points, m.
    pub points: Vec<[f32; 3]>,
    /// Pixel index of each point.
    pub pixels: Vec<u32>,
    /// Height above the floor of each point, m.
    pub heights: Vec<f32>,
    /// `Label` of each point.
    pub labels: Vec<u8>,
    pub floor: Plane,
    pub floor_fitted: bool,
    pub clusters: Vec<Cluster>,
    /// Image width, pixels (`pixels` are row-major indices).
    pub width: u32,
    /// Horizontal distance ahead of the camera from which the floor is in
    /// view, m (`DepthMount::floor_in_view_from_m`).
    pub floor_in_view_from_m: f32,
    /// The image's focal length, px (for the depth noise, `DepthConfig::depth_sigma_m`).
    pub fx: f32,
}

/// Deterministic xorshift64* for RANSAC.
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % n.max(1)
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// Plane through three points with an upward normal, if they are not collinear.
fn plane3(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Option<Plane> {
    let mut n = cross(sub(b, a), sub(c, a));
    let l = norm(n);
    if l < 1e-6 {
        return None;
    }
    if n[2] < 0.0 {
        n = [-n[0], -n[1], -n[2]];
    }
    let n = [n[0] / l, n[1] / l, n[2] / l];
    Some(Plane {
        n,
        d: -(n[0] * a[0] + n[1] * a[1] + n[2] * a[2]),
    })
}

/// Least-squares plane z = a·x + b·y + c through `pts` (a floor is never vertical).
fn fit_plane(pts: &[[f32; 3]]) -> Option<Plane> {
    let n = pts.len() as f64;
    if n < 3.0 {
        return None;
    }
    let (mut sx, mut sy, mut sz, mut sxx, mut syy, mut sxy, mut sxz, mut syz) = (0.0f64, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for p in pts {
        let (x, y, z) = (p[0] as f64, p[1] as f64, p[2] as f64);
        sx += x;
        sy += y;
        sz += z;
        sxx += x * x;
        syy += y * y;
        sxy += x * y;
        sxz += x * z;
        syz += y * z;
    }
    // Normal equations [sxx sxy sx; sxy syy sy; sx sy n] [a b c]ᵀ = [sxz syz sz]ᵀ (Cramer).
    let m = [[sxx, sxy, sx], [sxy, syy, sy], [sx, sy, n]];
    let r = [sxz, syz, sz];
    let det3 = |m: [[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let det = det3(m);
    if det.abs() < 1e-9 {
        return None;
    }
    let col = |k: usize| {
        let mut c = m;
        for (row, v) in c.iter_mut().zip(r) {
            row[k] = v;
        }
        det3(c) / det
    };
    let (a, b, c) = (col(0), col(1), col(2));
    let l = (a * a + b * b + 1.0).sqrt();
    Some(Plane {
        n: [(-a / l) as f32, (-b / l) as f32, (1.0 / l) as f32],
        d: (-c / l) as f32,
    })
}

/// Analyse one depth frame.
pub fn analyse(img: &DepthImage, mount: &DepthMount, cfg: &DepthConfig) -> DepthScene {
    // 1. Points in the base frame: camera (x right, y down, z forward) ->
    //    base through the mount's position and tilt (`DepthMount::to_base`).
    let mut points = Vec::new();
    let mut pixels = Vec::new();
    for j in 0..img.height {
        for i in 0..img.width {
            let k = (j * img.width + i) as usize;
            let d = img.depth_mm[k];
            if d == 0 {
                continue;
            }
            let z = d as f32 / 1000.0;
            let (u, v) = (i as f32 + 0.5, j as f32 + 0.5);
            let (cx, cy) = ((u - img.cx) / img.fx * z, (v - img.cy) / img.fy * z);
            points.push(mount.to_base([cx, cy, z]));
            pixels.push(k as u32);
        }
    }
    // 2. Floor.
    let candidates: Vec<[f32; 3]> = points.iter().copied().filter(|p| p[2].abs() <= cfg.floor_search_m).collect();
    let mut floor = Plane::FLOOR;
    let mut floor_fitted = false;
    if candidates.len() >= cfg.min_floor_points {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let mut best = (0usize, Plane::FLOOR);
        for _ in 0..cfg.ransac_iterations {
            let (a, b, c) = (
                candidates[rng.below(candidates.len())],
                candidates[rng.below(candidates.len())],
                candidates[rng.below(candidates.len())],
            );
            let Some(p) = plane3(a, b, c) else { continue };
            // A floor tilts by a few degrees at most (thresholds, ramps).
            if p.n[2] < 0.985 {
                continue;
            }
            let inliers = candidates.iter().filter(|q| p.height(**q).abs() <= cfg.floor_tol_m).count();
            if inliers > best.0 {
                best = (inliers, p);
            }
        }
        if best.0 >= cfg.min_floor_points {
            let inl: Vec<[f32; 3]> = candidates
                .iter()
                .copied()
                .filter(|q| best.1.height(*q).abs() <= cfg.floor_tol_m)
                .collect();
            floor = fit_plane(&inl).filter(|p| p.n[2] >= 0.985).unwrap_or(best.1);
            floor_fitted = true;
        }
    }
    let heights: Vec<f32> = points.iter().map(|p| floor.height(*p)).collect();
    let mut labels: Vec<u8> = heights
        .iter()
        .map(|&h| {
            if h.abs() <= cfg.floor_tol_m {
                Label::Floor as u8
            } else if h > cfg.max_height_m {
                Label::Other as u8
            } else {
                Label::Obstacle as u8
            }
        })
        .collect();
    // 3. Clusters of the obstacle points: voxel grid, 26-connected components.
    let key = |p: [f32; 3]| {
        (
            (p[0] / cfg.voxel_m).floor() as i32,
            (p[1] / cfg.voxel_m).floor() as i32,
            (p[2] / cfg.voxel_m).floor() as i32,
        )
    };
    let mut voxels: std::collections::HashMap<(i32, i32, i32), Vec<u32>> = std::collections::HashMap::new();
    for (i, p) in points.iter().enumerate() {
        if labels[i] == Label::Obstacle as u8 && heights[i] > cfg.floor_tol_m {
            voxels.entry(key(*p)).or_default().push(i as u32);
        }
    }
    let mut keys: Vec<(i32, i32, i32)> = voxels.keys().copied().collect();
    keys.sort_unstable();
    let mut seen: std::collections::HashSet<(i32, i32, i32)> = std::collections::HashSet::new();
    let mut clusters = Vec::new();
    for start in keys {
        if !seen.insert(start) {
            continue;
        }
        let mut stack = vec![start];
        let mut members = Vec::new();
        while let Some(v) = stack.pop() {
            members.extend_from_slice(&voxels[&v]);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let n = (v.0 + dx, v.1 + dy, v.2 + dz);
                        if voxels.contains_key(&n) && seen.insert(n) {
                            stack.push(n);
                        }
                    }
                }
            }
        }
        if members.len() < cfg.min_cluster_points {
            for &m in &members {
                labels[m as usize] = Label::Other as u8;
            }
            continue;
        }
        members.sort_unstable();
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        let mut top = f32::NEG_INFINITY;
        let mut cut_off = false;
        for &m in &members {
            let p = points[m as usize];
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
            top = top.max(heights[m as usize]);
            cut_off |= pixels[m as usize] / img.width < cfg.top_rows;
        }
        clusters.push(Cluster {
            members,
            min,
            max,
            top_m: top,
            cut_off,
        });
    }
    DepthScene {
        points,
        pixels,
        heights,
        labels,
        floor,
        floor_fitted,
        clusters,
        width: img.width,
        floor_in_view_from_m: mount.floor_in_view_from_m(img),
        fx: img.fx,
    }
}

/// What the depth camera saw at the reported resident position.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct FallView {
    /// Some cluster lies at the reported position.
    pub person_seen: bool,
    /// Top of the person above the floor, m (a lower bound if `cut_off`).
    pub top_m: f32,
    /// Length of the person's footprint along its main axis, m.
    pub length_m: f32,
    /// From the camera to the person's nearest point, m.
    pub range_m: f32,
    pub points: usize,
    pub cut_off: bool,
    /// On the floor (`Some(true)`), upright (`Some(false)`) or not decidable
    /// from this frame (cut off below the threshold).
    pub on_floor: Option<bool>,
}

/// The robot's verdict on a reported fall, from several depth frames on its
/// way to the resident; the care rules (vigil-care) get it as an observation.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct DepthCheck {
    pub t: f32,
    /// On the floor, upright, or `None`: no one at the reported position
    /// (or, with `staff_present`, not decisive).
    pub on_floor: Option<bool>,
    /// Medians over the frames that agree with the verdict, m.
    pub top_m: f32,
    pub length_m: f32,
    pub range_m: f32,
    /// Frames the verdict rests on.
    pub frames: u32,
    /// A carer was with the resident (the staff app said so) during the
    /// check. A carer beside the person joins the person's points, so then
    /// only "on the floor" is a verdict, and `on_floor` is never `Some(false)`.
    pub staff_present: bool,
}

impl DepthCheck {
    /// Whether the check decides anything: not when a carer was there and
    /// the frames did not show the person on the floor.
    pub fn decisive(&self) -> bool {
        !self.staff_present || self.on_floor == Some(true)
    }
}

impl DepthScene {
    /// Nearest obstacle point (cluster member, below `max_height_m`) within
    /// ±`half_angle_deg` of straight ahead, distance from the base centre in
    /// the floor plane. Every point counts, the walking aid's too (as
    /// `separation::forward_clearance`). Infinite if clear.
    pub fn clearance_ahead(&self, half_angle_deg: f32) -> f32 {
        let tan = half_angle_deg.to_radians().tan();
        let mut best = f32::INFINITY;
        for c in &self.clusters {
            for &m in &c.members {
                let p = self.points[m as usize];
                if p[0] <= 0.0 || p[1].abs() > p[0] * tan {
                    continue;
                }
                best = best.min((p[0] * p[0] + p[1] * p[1]).sqrt());
            }
        }
        best
    }

    /// Look for the person reported at `target` (base frame, m), mark their
    /// points `Person`, and judge whether they are on the floor. Points for
    /// which `exclude` (base-frame x, y) holds are not the person: the
    /// walking aid the robot knows is there, which a fallen person often
    /// lies against (its 0.85 m frame would read as an upright person).
    pub fn fall_view(
        &mut self,
        target: [f32; 2],
        exclude: impl Fn([f32; 2]) -> bool,
        mount: &DepthMount,
        cfg: &DepthConfig,
    ) -> FallView {
        let mut members: Vec<u32> = Vec::new();
        for c in &self.clusters {
            let mine: Vec<u32> = c
                .members
                .iter()
                .copied()
                .filter(|&m| {
                    let p = self.points[m as usize];
                    !exclude([p[0], p[1]])
                })
                .collect();
            let near = mine.iter().any(|&m| {
                let p = self.points[m as usize];
                (p[0] - target[0]).hypot(p[1] - target[1]) <= cfg.person_radius_m
            });
            if near {
                members.extend(mine);
            }
        }
        if members.is_empty() {
            return FallView {
                person_seen: false,
                top_m: 0.0,
                length_m: 0.0,
                range_m: 0.0,
                points: 0,
                cut_off: false,
                on_floor: None,
            };
        }
        let (mut top, mut cut, mut range) = (f32::NEG_INFINITY, false, f32::INFINITY);
        let (mut sx, mut sy) = (0.0f64, 0.0f64);
        for &m in &members {
            let p = self.points[m as usize];
            self.labels[m as usize] = Label::Person as u8;
            top = top.max(self.heights[m as usize]);
            cut |= self.pixels[m as usize] / self.width < cfg.top_rows;
            sx += p[0] as f64;
            sy += p[1] as f64;
            range = range.min(norm(sub(p, mount.position)));
        }
        let n = members.len();
        // Footprint length along the main axis (2-D principal component).
        let (mx, my) = (sx / n as f64, sy / n as f64);
        let (mut cxx, mut cyy, mut cxy) = (0.0f64, 0.0f64, 0.0f64);
        for &m in &members {
            let p = self.points[m as usize];
            let (dx, dy) = (p[0] as f64 - mx, p[1] as f64 - my);
            cxx += dx * dx;
            cyy += dy * dy;
            cxy += dx * dy;
        }
        let angle = 0.5 * (2.0 * cxy).atan2(cxx - cyy);
        let (s, co) = angle.sin_cos();
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for &m in &members {
            let p = self.points[m as usize];
            let a = (p[0] as f64 - mx) * co + (p[1] as f64 - my) * s;
            lo = lo.min(a);
            hi = hi.max(a);
        }
        let on_floor = if top > cfg.on_floor_max_top_m {
            // Higher than the threshold even if cut off: upright for sure.
            Some(false)
        } else if cut {
            None
        } else {
            Some(true)
        };
        FallView {
            person_seen: true,
            top_m: top,
            length_m: (hi - lo) as f32,
            range_m: range,
            points: n,
            cut_off: cut,
            on_floor,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An analytic depth image: the D435 at the design's mount (tilted up),
    /// looking +x, over a floor at z = 0 with axis-aligned boxes (base frame).
    fn image(boxes: &[([f32; 3], [f32; 3])]) -> DepthImage {
        image_from(&DepthMount::default(), boxes)
    }

    /// The same with the mount level (the pre-tilt design, for comparison).
    fn level_image(boxes: &[([f32; 3], [f32; 3])]) -> DepthImage {
        image_from(&DepthMount { tilt_rad: 0.0, ..DepthMount::default() }, boxes)
    }

    pub(crate) fn image_from(mount: &DepthMount, boxes: &[([f32; 3], [f32; 3])]) -> DepthImage {
        let (w, h) = (424u32, 240u32);
        let f = 212.0 / (43.875f32).to_radians().tan();
        let (st, ct) = mount.tilt_rad.sin_cos();
        let mut depth = vec![0u16; (w * h) as usize];
        for j in 0..h {
            for i in 0..w {
                let (u, v) = (i as f32 + 0.5, j as f32 + 0.5);
                // Ray in the base frame per unit Z (distance along the optical axis):
                // axis + right·du + down·dv (`DepthMount::to_base`).
                let (du, dv) = ((u - 212.0) / f, (v - 120.0) / f);
                let d = [ct + st * dv, -du, st - ct * dv];
                let o = mount.position;
                let mut t_best = f32::INFINITY;
                if d[2] < 0.0 {
                    t_best = -o[2] / d[2];
                }
                for (lo, hi) in boxes {
                    let (mut t0, mut t1) = (0.0f32, f32::INFINITY);
                    let mut hit = true;
                    for k in 0..3 {
                        if d[k].abs() < 1e-9 {
                            if o[k] < lo[k] || o[k] > hi[k] {
                                hit = false;
                            }
                            continue;
                        }
                        let (a, b) = ((lo[k] - o[k]) / d[k], (hi[k] - o[k]) / d[k]);
                        t0 = t0.max(a.min(b));
                        t1 = t1.min(a.max(b));
                    }
                    if hit && t0 <= t1 && t0 > 0.0 {
                        t_best = t_best.min(t0);
                    }
                }
                // Z along the axis is t (the ray's axis component is 1); keep within 4 m.
                if t_best.is_finite() && t_best <= 4.0 && t_best >= 0.105 {
                    depth[(j * w + i) as usize] = (t_best * 1000.0).round() as u16;
                }
            }
        }
        DepthImage {
            width: w,
            height: h,
            fx: f,
            fy: f,
            cx: 212.0,
            cy: 120.0,
            depth_mm: depth,
        }
    }

    #[test]
    fn floor_is_found_and_a_lying_person_is_on_the_floor() {
        // A person lying across the view 2 m ahead: 1.7 m long, 0.35 m wide, 0.25 m high.
        let img = image(&[([1.85, -0.85, 0.0], [2.2, 0.85, 0.25])]);
        let cfg = DepthConfig::default();
        let m = DepthMount::default();
        let mut s = analyse(&img, &m, &cfg);
        assert!(s.floor_fitted && (s.floor.d.abs() < 0.005) && s.floor.n[2] > 0.999);
        // The front face, and the top face seen at a grazing 3 cm above it from
        // 0.24 m further on: two clusters, both on the person (the fall view merges them).
        assert!(!s.clusters.is_empty());
        for c in &s.clusters {
            assert!(c.min[0] >= 1.84 && c.max[0] <= 2.21 && c.max[2] <= 0.26, "{:?}", (c.min, c.max));
        }
        let v = s.fall_view([2.0, 0.0], |_| false, &m, &cfg);
        let person = s.labels.iter().filter(|&&l| l == Label::Person as u8).count();
        assert_eq!(person, s.clusters.iter().map(|c| c.members.len()).sum::<usize>());
        assert!(v.person_seen && v.on_floor == Some(true), "{v:?}");
        assert!((v.top_m - 0.25).abs() < 0.02 && (v.length_m - 1.7).abs() < 0.1, "{v:?}");
        assert!((v.range_m - (1.85 - 0.2)).abs() < 0.05, "{v:?}");
        assert!(s.labels.iter().any(|&l| l == Label::Person as u8));
        // The LiDAR plane (0.30 m) would miss it; the depth clearance does not.
        let c = s.clearance_ahead(30.0);
        assert!((c - 1.85).abs() < 0.02, "clearance {c}");
    }

    #[test]
    fn standing_people_are_upright_even_when_cut_off() {
        // 1.7 m tall at 1.5 m: the image top of the 12°-up D435 (≈ 0.28 +
        // 1.3·tan 40.6° = 1.39 m above the floor at that range) cuts them, but
        // what is in view already rises to the 1.25 m cap (points above it are
        // not clustered, so the cluster itself is not cut off): upright. The
        // level mount's top there was 0.98 m: cut off, undecidable. At 3 m the
        // top clears them.
        let cfg = DepthConfig::default();
        let m = DepthMount::default();
        let near = image(&[([1.5, -0.2, 0.0], [1.75, 0.2, 1.7])]);
        let v = analyse(&near, &m, &cfg).fall_view([1.6, 0.0], |_| false, &m, &cfg);
        assert!(v.person_seen && v.top_m >= cfg.on_floor_max_top_m && v.on_floor == Some(false), "{v:?}");
        let level = DepthMount { tilt_rad: 0.0, ..m };
        let v = analyse(&level_image(&[([1.5, -0.2, 0.0], [1.75, 0.2, 1.7])]), &level, &cfg).fall_view([1.6, 0.0], |_| false, &level, &cfg);
        assert!(v.person_seen && v.cut_off && v.top_m < cfg.on_floor_max_top_m && v.on_floor.is_none(), "{v:?}");
        let far = image(&[([3.0, -0.2, 0.0], [3.25, 0.2, 1.7])]);
        let v = analyse(&far, &m, &cfg).fall_view([3.1, 0.0], |_| false, &m, &cfg);
        assert!(!v.cut_off && v.on_floor == Some(false) && (v.top_m - 1.25).abs() < 0.03, "{v:?}");
        // Points above max_height are not obstacles, but the cluster's top is capped there.
        let empty = image(&[]);
        let mut s = analyse(&empty, &m, &cfg);
        assert!(s.clusters.is_empty() && !s.fall_view([2.0, 0.0], |_| false, &m, &cfg).person_seen);
    }

    #[test]
    fn sitting_on_the_floor_is_on_the_floor() {
        // Legs out along x, torso up to 0.9 m, seen from 2.5 m: not cut off (top of view ≈ 1.4 m).
        let cfg = DepthConfig::default();
        let m = DepthMount::default();
        let img = image(&[([2.5, -0.2, 0.0], [3.3, 0.2, 0.15]), ([3.1, -0.2, 0.0], [3.4, 0.2, 0.9])]);
        let v = analyse(&img, &m, &cfg).fall_view([3.0, 0.0], |_| false, &m, &cfg);
        assert!(v.on_floor == Some(true) && (v.top_m - 0.9).abs() < 0.03, "{v:?}");
    }

    /// The a80c33b night: the resident lies against the dropped walking aid
    /// (0.85 m frame). Merged with the aid, the person's cluster takes the
    /// aid's top for theirs; with the aid's footprint left out, they lie on
    /// the floor at their own height.
    #[test]
    fn a_person_lying_against_the_walking_aid_is_on_the_floor() {
        let cfg = DepthConfig::default();
        let m = DepthMount::default();
        // Person 1.4-1.75 m ahead (beyond the 1.12 m where the tilted view
        // reaches the floor), 0.25 m high; the aid right behind, 1.75-2.35 m, 0.85 m high.
        let img = image(&[([1.4, -0.8, 0.0], [1.75, 0.8, 0.25]), ([1.75, -0.3, 0.0], [2.35, 0.3, 0.85])]);
        let merged = analyse(&img, &m, &cfg).fall_view([1.55, 0.0], |_| false, &m, &cfg);
        assert!(merged.person_seen && merged.top_m > 0.8 && !merged.cut_off, "{merged:?}");
        let aid = |p: [f32; 2]| p[0] >= 1.74 && p[0] <= 2.36 && p[1].abs() <= 0.31;
        let v = analyse(&img, &m, &cfg).fall_view([1.55, 0.0], aid, &m, &cfg);
        assert!(v.on_floor == Some(true) && (v.top_m - 0.25).abs() < 0.03 && !v.cut_off, "{v:?}");
    }

    /// The tilted mount: the optical axis rises by the design's tilt, a level
    /// mount maps camera right/down to −y/−z, and the analysed floor starts
    /// where `floor_in_view_from_m` says (0.92 m ahead of the camera at 424 × 240, the D435 0.275 m up).
    #[test]
    fn the_tilted_mount_projects_and_sees_the_floor_from_its_edge() {
        let m = DepthMount::default();
        assert!((m.tilt_rad.to_degrees() - RobotDesign::default().depth_camera_tilt_deg as f32).abs() < 1e-4);
        let close = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-5);
        let (s, c) = m.tilt_rad.sin_cos();
        let p = m.position;
        assert!(close(m.to_base([0.0, 0.0, 1.0]), [p[0] + c, p[1], p[2] + s]));
        let level = DepthMount { tilt_rad: 0.0, ..m };
        assert!(close(level.to_base([0.1, 0.2, 1.0]), [p[0] + 1.0, p[1] - 0.1, p[2] - 0.2]));
        let img = image(&[]);
        let edge = m.floor_in_view_from_m(&img);
        // The design's mount height over the tangent of the bottom edge below the horizon.
        let below = (120.0f32 / img.fy).atan() - m.tilt_rad;
        let z = RobotDesign::default().depth_camera_mount()[2] as f32;
        assert!((edge - z / below.tan()).abs() < 1e-5 && (edge - 0.925).abs() < 0.01, "{edge}");
        assert!(level.floor_in_view_from_m(&img) < 0.6, "the level view reaches the floor nearer");
        let scene = analyse(&img, &m, &DepthConfig::default());
        assert!(scene.floor_fitted && (scene.floor_in_view_from_m - edge).abs() < 1e-6);
        let nearest = scene.points.iter().map(|q| q[0] - p[0]).fold(f32::INFINITY, f32::min);
        assert!((nearest - edge).abs() < 0.03, "nearest floor {nearest} vs edge {edge}");
    }
}
