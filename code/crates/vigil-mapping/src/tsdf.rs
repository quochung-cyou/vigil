//! Truncated signed distance volume fused from the depth camera (B. Curless,
//! M. Levoy, "A volumetric method for building complex models from range
//! images", SIGGRAPH 1996), by projective integration as in KinectFusion
//! (R. Newcombe et al., "KinectFusion: Real-Time Dense Surface Mapping and
//! Tracking", ISMAR 2011, section 3.3), ported from Open3D's VoxelBlockGrid
//! (v0.20.0, the version the G1 baseline runs; the files are named at
//! `fuse_voxel`).
//!
//! Each frame updates each voxel at most once. The voxel's centre is
//! projected into the image, and the pixel it falls in gives the measured
//! depth d (nearest neighbour, as KinectFusion: "We use a nearest neighbour
//! lookup […] instead of interpolating the depth value, to prevent smearing
//! of measurements at depth discontinuities"). The voxel's signed distance is
//! d − z, z its own depth along the optical axis, positive in front of the
//! surface. Every voxel of each block the frame touches (`BLOCK`,
//! `touched_blocks`) that is not behind the truncation band, d − z ≥
//! −`trunc`, takes the running weighted mean of min(d − z, `trunc`) /
//! `trunc` with weight 1: within the band its scaled distance, and +1 when
//! it lies more than `trunc` in front of the depth (space the camera saw
//! through). Only a voxel more than `trunc` behind the depth is skipped:
//!
//! - Curless & Levoy, eq. 3–4: "D_{i+1}(x) = (W_i(x) D_i(x) + w_{i+1}(x)
//!   d_{i+1}(x)) / (W_i(x) + w_{i+1}(x)), W_{i+1}(x) = W_i(x) + w_{i+1}(x)";
//! - KinectFusion, eq. 11–13, "simply letting W_Rk(p) = 1, resulting in a
//!   simple average", and "by truncating the updated weight over some value
//!   W_η, […] a moving average surface reconstruction can be obtained"
//!   (`MAX_WEIGHT`, so the surface can follow furniture that moved).
//!
//! So a voxel's weight is the number of frames that fused it (up to
//! `MAX_WEIGHT`): each read a depth either within `trunc` of the voxel or
//! more than `trunc` beyond it. The mesh's minimum weight (mesh.rs;
//! vigil-mapping-lab run.rs `MESH_MIN_WEIGHT`) is a number of such frames.
//!
//! The write in front of the band is Open3D's (`fuse_voxel` quotes its
//! lines), ported by docs/results/recon_eval_preregistration.md Amendment 12
//! (ac112655) and its addendum (b0c790fc). tsdf-01 fused only the band, as
//! Curless & Levoy allow ("the signed distance and weight functions need not
//! extend far in front of the surface") and as KinectFusion's region of
//! uncertainty, "|r − λR_k(u)| ≤ µ", describes; with it G1 failed at every
//! frame on ICL-NUIM. The amendment's diagnostic removed each of tsdf-01's
//! two departures from Open3D alone, on lr_kt0 at every frame with
//! ground-truth poses. Without the band-only write (D1) the 3 cm mesh's
//! accuracy in the 0.5–1.5 m height band went from 16.244 to 9.290 cm, more
//! than the 1.0 cm the naming rule asks, so D1 is removed here; without the
//! weight cap (D2) it moved by +0.089 cm, so `MAX_WEIGHT` stays.
//!
//! What that changes for the volume's readers:
//!
//! - an observed voxel (w > 0) is no longer always near a seen surface: one
//!   at d = +1 can be up to a block or more in front of every surface its
//!   frames saw, on space they saw through;
//! - a frame that sees through a surface fused earlier pulls its voxels
//!   toward +1, so a surface that is gone (moved furniture, a noisy depth)
//!   fades with the frames that see past it, as fast as `MAX_WEIGHT` lets
//!   the mean move (test `a_voxel_a_later_frame_sees_through_moves_toward_free`);
//! - how far in front of a surface free space is written depends on the
//!   blocks a frame touches and where their edges fall (`BLOCK`).
//!
//! Each reader states what it now means: `vertical_crossings`,
//! `free_space_top` and `downsampled` here; ceiling.rs `read` and
//! `FREE_LAYER_MIN_VOXELS`; mesh.rs `marching_cubes`; sitemap.rs
//! `item_height`; vigil-mapping-lab run.rs `MESH_MIN_WEIGHT`.
//!
//! The volume's z extent comes from the fused data since candidate C1
//! (docs/results/recon_eval_preregistration.md, Amendment 12's third
//! addendum, bfd10476; C1 here is that candidate, not the C1 LiDAR).
//!
//! - Before C1 the volume ended at `Z_RANGE_M`[1] = 2.7 m, its top voxel
//!   centre at 2.685 m. A surface above that had no voxel behind it, so it
//!   made no zero crossing and no triangle.
//! - Now `volume_z` starts from `Z_RANGE_M` and extends it to hold every
//!   fused band sample: up to the highest, and down only by whole `BLOCK`s.
//!   x and y are the caller's.
//! - `fuse_views` fuses into that volume. `fuse_at_keyframes` and
//!   vigil-mapping-lab recon.rs both call it, one code path.
//! - There is no cap. The volume costs 12 bytes per voxel. `VOXEL_M`'s "an
//!   apartment in under 40 MB" is a design target that the code does not
//!   enforce.
//! - On the robot's camera mount the band reaches at most about 2.555 m:
//!   0.275 + (`MAX_DEPTH_M` + `TRUNC_M`) × 0.738, where 0.738 is how far the
//!   top row's pixel-centre ray climbs per metre of depth. So the volume's
//!   top there stays at `Z_RANGE_M`[1].
//!
//! The camera pose comes from the robot's own SLAM pose and the URDF mount
//! of the depth camera: the product never sees the simulator's truth.

/// Voxel size for the product's model, metres [D: below the D435's 2 % (4 cm
/// at 2 m) depth accuracy, coarse enough for an apartment in under 40 MB].
pub const VOXEL_M: f64 = 0.03;
/// Truncation, metres [D: three voxels, about 3σ of the D435's depth noise at 2.5 m].
pub const TRUNC_M: f64 = 0.09;
/// Most frames a voxel's mean holds (KinectFusion's W_η, eq. 13): past it
/// each new frame moves the mean by 1/(1 + `MAX_WEIGHT`), so the surface
/// can follow furniture that moved. A count of frames, as every weight is.
pub const MAX_WEIGHT: f32 = 50.0;
/// Depths beyond this are not fused, metres [D: the D435's stereo error
/// σz = z²·σd/(f·B) is 6.5 cm at 3 m in the 424 × 240 mode (f ≈ 223 px, B
/// 50 mm, σd 0.08 px; ROBOT-SENSORS' datasheet values), under `TRUNC_M`].
pub const MAX_DEPTH_M: f64 = 3.0;
/// The least floor and ceiling of the volume around the floor, metres [D:
/// below the floor for its surface, above a 2.5 m ceiling]. Until candidate
/// C1 (docs/results/recon_eval_preregistration.md, Amendment 12's third
/// addendum, bfd10476; module doc) it was the volume's whole z extent, its
/// top voxel centre at 2.685 m, so a surface above that made no zero
/// crossing. Since C1, `volume_z` takes it as the least extent and extends
/// it to hold every fused band sample (`fuse_views`).
pub const Z_RANGE_M: [f64; 2] = [-0.15, 2.7];

/// The pixel stride `fuse_views` fuses at and takes `volume_z` at, so the
/// extent holds the band of every pixel it fuses: every pixel, as
/// `fuse_at_keyframes` and vigil-mapping-lab recon.rs fused before C1.
pub const FUSE_STRIDE: u32 = 1;

/// The volume's z extent [z_min, z_max], metres, for `views` fused every
/// `stride`-th pixel: C1's rule (Amendment 12's third addendum, bfd10476).
///
/// Its band samples are `touched_blocks`' own (`band_segments`): every kept
/// pixel, stepped by the stride, whose depth d satisfies 0 < d ≤
/// `max_depth_m`, taken at the end points p0 + t·r of its band segment, for
/// t in {max(d − trunc, 0), d + trunc}, with trunc `TRUNC_M`. h is the
/// highest sample's z over all views and l the lowest's.
///
/// - z_max = max(`Z_RANGE_M`[1], h + `VOXEL_M`/2). `Tsdf::new` takes n_z =
///   ⌈(z_max − z_min)/`VOXEL_M`⌉ layers, so the top voxel centre, z_min +
///   (n_z − 0.5)·`VOXEL_M`, is at least h, and a surface at the top gets its
///   zero crossing.
/// - z_min = `Z_RANGE_M`[0], unless l − `VOXEL_M`/2 < `Z_RANGE_M`[0]. Then
///   z_min = `Z_RANGE_M`[0] − k·`BLOCK`·`VOXEL_M`, with k the fewest whole
///   blocks that give z_min ≤ l − `VOXEL_M`/2. So the voxel lattice and the
///   block edges stay at their heights from `Z_RANGE_M`[0].
///
/// With no band sample it is `Z_RANGE_M`. There is no cap: the volume costs
/// 12 bytes per voxel (`Tsdf::d`, `w`, `first_seen_s`).
pub fn volume_z(views: &[(DepthView, f32)], stride: u32) -> [f64; 2] {
    let (mut l, mut h) = (f64::INFINITY, f64::NEG_INFINITY);
    for (view, _) in views {
        let p0 = view.pose.position;
        band_segments(view, stride.max(1), TRUNC_M, |r, t0, t1| {
            for t in [t0, t1] {
                let z = p0[2] + t * r[2];
                l = l.min(z);
                h = h.max(z);
            }
        });
    }
    let top = Z_RANGE_M[1].max(h + VOXEL_M / 2.0);
    let need = l - VOXEL_M / 2.0;
    if !(need < Z_RANGE_M[0]) {
        return [Z_RANGE_M[0], top];
    }
    // The fewest whole blocks, as z_min itself is computed.
    let block = BLOCK as f64 * VOXEL_M;
    let below = |k: f64| Z_RANGE_M[0] - k * block;
    let mut k = ((Z_RANGE_M[0] - need) / block).ceil().max(1.0);
    while k > 1.0 && below(k - 1.0) <= need {
        k -= 1.0;
    }
    while below(k) > need {
        k += 1.0;
    }
    [below(k), top]
}

/// The product's volume over `xy` ([x0, y0, x1, y1], map frame), its z
/// extent `volume_z`'s, with `views` fused in order, each at its time,
/// every `FUSE_STRIDE`-th pixel (one code path for `fuse_at_keyframes` and
/// vigil-mapping-lab recon.rs; Amendment 12's third addendum, bfd10476).
pub fn fuse_views(xy: [f64; 4], views: &[(DepthView, f32)]) -> Tsdf {
    let z = volume_z(views, FUSE_STRIDE);
    let mut t = Tsdf::new([xy[0], xy[1], z[0]], [xy[2], xy[3], z[1]], VOXEL_M, TRUNC_M);
    for (view, time) in views {
        t.integrate(view, FUSE_STRIDE, *time);
    }
    t
}

/// How many of `view`'s kept pixels, every `stride`-th in each direction,
/// have a depth to fuse (0 < d ≤ `max_depth_m`): what `Tsdf::integrate`
/// returns for it, counted by the same pixel walk (`band_segments`).
pub fn fused_pixels(view: &DepthView, stride: u32) -> usize {
    band_segments(view, stride.max(1), TRUNC_M, |_, _, _| {})
}

/// Each kept pixel of `view`, every `s`-th in each direction, rows outer,
/// whose depth d satisfies 0 < d ≤ `max_depth_m`: `f(r, t0, t1)`, with r the
/// pixel's ray per metre of depth and [t0, t1] = [max(d − trunc, 0), d +
/// trunc] its band segment along r from the camera (p0 + t·r). Returns how
/// many pixels it visited. `touched_blocks`, `volume_z` and `fused_pixels`
/// walk the pixels through it.
fn band_segments(view: &DepthView, s: u32, trunc: f64, mut f: impl FnMut([f64; 3], f64, f64)) -> usize {
    let (ax, rt, dn) = (view.pose.axis, view.pose.right, view.pose.down);
    let mut fused = 0;
    for j in (0..view.height).step_by(s as usize) {
        for i in (0..view.width).step_by(s as usize) {
            let z = view.depth_mm[(j * view.width + i) as usize] as f64 / 1000.0;
            if !(z > 0.0 && z <= view.max_depth_m) {
                continue;
            }
            fused += 1;
            let xn = (i as f64 + 0.5 - view.cx) / view.fx;
            let yn = (j as f64 + 0.5 - view.cy) / view.fy;
            // The pixel's ray per metre of depth.
            let r = [
                xn * rt[0] + yn * dn[0] + ax[0],
                xn * rt[1] + yn * dn[1] + ax[1],
                xn * rt[2] + yn * dn[2] + ax[2],
            ];
            f(r, (z - trunc).max(0.0), z + trunc);
        }
    }
    fused
}

/// Edge of the blocks a frame is fused in, voxels [D: 16, 48 cm at 3 cm: the
/// G1 baseline's `block_resolution` (tools/recon/geometry.py `fuse_open3d`),
/// the reach Amendment 12's diagnostic tested (V1)]. Every voxel of a block
/// the frame touches that is not behind the band is fused, so the block
/// sets how far in front of a seen surface free space is written: which
/// voxels are fused depends on `BLOCK` and on where the block edges fall,
/// at multiples of `BLOCK` voxels from the volume's origin. Open3D's fall at
/// multiples of 48 cm from the world origin; Amendment 12: "The difference
/// moves where the write's reach ends, not whether the write happens." The
/// touched blocks hold every voxel of the frame's band (test
/// `the_blocks_hold_every_band_voxel_and_bound_the_in_front_write`).
/// `volume_z` moves the volume's bottom only by whole blocks, so the z
/// edges keep their heights from `Z_RANGE_M`[0].
const BLOCK: usize = 16;

/// The depth camera in the map frame: the robot's base pose and the camera's
/// URDF mount (optical centre in the base frame, and its upward tilt about
/// the base's y axis), looking along the heading tilted up by `tilt_rad`,
/// image right to the robot's right (vigil_robot::depth::DepthMount: axis =
/// (cos t, 0, sin t), right = −y, down = (sin t, 0, −cos t) in the base frame).
pub fn mounted_camera(base: crate::geom::Se2, mount: [f64; 3], tilt_rad: f64) -> CamPose {
    let (s, c) = base.th.sin_cos();
    let (st, ct) = tilt_rad.sin_cos();
    CamPose {
        position: [base.x + c * mount[0] - s * mount[1], base.y + s * mount[0] + c * mount[1], mount[2]],
        axis: [ct * c, ct * s, st],
        right: [s, -c, 0.0],
        down: [st * c, st * s, -ct],
    }
}

/// One depth image taken when SLAM made a keyframe, kept until the pose
/// graph is final.
#[derive(Clone, Debug)]
pub struct KeyframeDepth {
    pub keyframe: usize,
    pub t: f32,
    pub width: u32,
    pub height: u32,
    pub fx: f64,
    pub fy: f64,
    pub cx: f64,
    pub cy: f64,
    pub depth_mm: Vec<u16>,
}

/// Fuse the keyframes' depth images at the keyframes' final (optimised)
/// poses, so loop closures straighten the 3D model as they do the map.
/// `xy` bounds the volume in the map frame: [x0, y0, x1, y1]; its z extent
/// is `volume_z`'s (`fuse_views`, C1). A frame whose keyframe is missing is
/// not fused.
pub fn fuse_at_keyframes(keyframes: &[crate::slam::Keyframe], frames: &[KeyframeDepth], mount: [f64; 3], tilt_rad: f64, xy: [f64; 4]) -> Tsdf {
    let views: Vec<(DepthView, f32)> = frames
        .iter()
        .filter_map(|f| {
            let kf = keyframes.get(f.keyframe)?;
            let view = DepthView {
                width: f.width,
                height: f.height,
                fx: f.fx,
                fy: f.fy,
                cx: f.cx,
                cy: f.cy,
                depth_mm: &f.depth_mm,
                pose: mounted_camera(kf.pose, mount, tilt_rad),
                max_depth_m: MAX_DEPTH_M,
            };
            Some((view, f.t))
        })
        .collect();
    fuse_views(xy, &views)
}

/// A camera pose in the map frame: position, then optical axis, image right
/// and image down (unit, orthogonal).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CamPose {
    pub position: [f64; 3],
    pub axis: [f64; 3],
    pub right: [f64; 3],
    pub down: [f64; 3],
}

/// One depth image as the camera driver delivers it.
#[derive(Clone, Copy, Debug)]
pub struct DepthView<'a> {
    pub width: u32,
    pub height: u32,
    pub fx: f64,
    pub fy: f64,
    pub cx: f64,
    pub cy: f64,
    /// Row-major Z (along the optical axis), millimetres, 0 = no depth.
    pub depth_mm: &'a [u16],
    pub pose: CamPose,
    /// Depths beyond this are not fused, metres [D: the D435's error grows as z²].
    pub max_depth_m: f64,
}

/// What one fused image could see: its camera, its image and the depth it
/// was fused out to, at the pixel stride it was fused at (`Tsdf::integrate`
/// records one per image).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FusedView {
    pub pose: CamPose,
    pub width: u32,
    pub height: u32,
    pub fx: f64,
    pub fy: f64,
    pub cx: f64,
    pub cy: f64,
    pub max_depth_m: f64,
    pub stride: u32,
}

impl FusedView {
    fn of(view: &DepthView, stride: u32) -> FusedView {
        let DepthView { width, height, fx, fy, cx, cy, pose, max_depth_m, .. } = *view;
        FusedView { pose, width, height, fx, fy, cx, cy, max_depth_m, stride }
    }

    /// The highest z at which a surface at the map point (q[0], q[1], z)
    /// could be fused from this image (`Tsdf::fuse_voxel`): in front of the
    /// camera at a depth along the optical axis of at most `max_depth_m`,
    /// and projecting within reach of a kept pixel (`kept_pixel`). None if
    /// no height there is (q out of the view, or every height there beyond
    /// the depth).
    ///
    /// For x = (q, z) each condition is linear in z once multiplied by the
    /// depth (> 0): depth = a0 + a1·z along the axis, and likewise along the
    /// image's right and down, so the heights that pass are one interval;
    /// this is its top.
    pub fn highest_fused(&self, q: [f64; 2]) -> Option<f64> {
        let p = self.pose.position;
        // dot(x − p, a) = c0 + c1·z.
        let along = |a: [f64; 3]| (a[0] * (q[0] - p[0]) + a[1] * (q[1] - p[1]) - a[2] * p[2], a[2]);
        let (z0, z1) = along(self.pose.axis);
        let (r0, r1) = along(self.pose.right);
        let (d0, d1) = along(self.pose.down);
        let (ru, rv) = (kept_reach(self.stride, self.width), kept_reach(self.stride, self.height));
        // (c0, c1, strict): c0 + c1·z > 0 if strict, else ≥ 0.
        let conditions = [
            (z0, z1, true),                                                            // depth > 0
            (self.max_depth_m - z0, -z1, false),                                       // depth ≤ max_depth_m
            (self.fx * r0 + self.cx * z0, self.fx * r1 + self.cx * z1, false),         // u ≥ 0
            ((ru - self.cx) * z0 - self.fx * r0, (ru - self.cx) * z1 - self.fx * r1, true), // u < reach
            (self.fy * d0 + self.cy * z0, self.fy * d1 + self.cy * z1, false),         // v ≥ 0
            ((rv - self.cy) * z0 - self.fy * d0, (rv - self.cy) * z1 - self.fy * d1, true), // v < reach
        ];
        let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
        for (c0, c1, strict) in conditions {
            if c1 > 0.0 {
                lo = lo.max(-c0 / c1);
            } else if c1 < 0.0 {
                hi = hi.min(-c0 / c1);
            } else if c0 < 0.0 || (strict && c0 == 0.0) {
                return None;
            }
        }
        (lo < hi && hi.is_finite()).then_some(hi)
    }
}

#[derive(Clone, Debug)]
pub struct Tsdf {
    pub origin: [f64; 3],
    pub voxel: f64,
    pub trunc: f64,
    pub n: [usize; 3],
    /// Normalised signed distance, 1 = free/unobserved (or seen through).
    pub d: Vec<f32>,
    /// How many frames the voxel was fused from (`integrate` updates a voxel
    /// at most once per frame, with weight 1), up to `MAX_WEIGHT`; 0 = never.
    /// A frame fuses it from a depth within `trunc` of it or one more than
    /// `trunc` beyond it (+1), so w > 0 says it was seen, not that a surface
    /// is near it (module doc).
    pub w: Vec<f32>,
    /// Time each voxel was first updated, seconds (NaN: never): the first
    /// frame that fused it, from the band or from in front of it.
    pub first_seen_s: Vec<f32>,
    /// Where it was observed from: each fused image's camera, image and
    /// depth limit (what it could see, `FusedView::highest_fused`).
    pub views: Vec<FusedView>,
}

#[inline]
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The kept pixel image coordinate `u` falls in, along an axis of `n`
/// pixels of which every `s`-th is kept. Pixel i spans [i, i + 1), its
/// centre at i + 0.5 (`integrate`'s rays, and the principal point the
/// driver gives); a kept pixel stands for the coordinates within s/2 of its
/// centre. None outside the image, or past the last kept pixel's reach.
#[inline]
fn kept_pixel(u: f64, s: u32, n: u32) -> Option<u32> {
    if !(u >= 0.0 && u < n as f64) {
        return None;
    }
    let i = ((u + (s as f64 - 1.0) / 2.0) / s as f64).floor() as u32 * s;
    (i < n).then_some(i)
}

/// Where `kept_pixel` stops along an axis of `n` pixels kept every `s`-th:
/// it gives a pixel for 0 ≤ u < this and none from it on (the last kept
/// pixel L = ⌊(n − 1)/s⌋·s stands for u < L + (s + 1)/2, within the image).
#[inline]
fn kept_reach(s: u32, n: u32) -> f64 {
    let s = s.max(1);
    let last = (n.saturating_sub(1) / s) * s;
    (n as f64).min(last as f64 + (s as f64 + 1.0) / 2.0)
}

impl Tsdf {
    /// The highest point the fused images could have seen above the map
    /// point `at(camera)` gives for each image's camera position (x, y): the
    /// top of what any image could fuse there (`FusedView::highest_fused`,
    /// by depth along its optical axis); None if no image could fuse any
    /// height there.
    pub fn visible_ceiling(&self, at: impl Fn([f64; 2]) -> [f64; 2]) -> Option<f64> {
        self.views
            .iter()
            .filter_map(|v| v.highest_fused(at([v.pose.position[0], v.pose.position[1]])))
            .reduce(f64::max)
    }

    pub fn new(min: [f64; 3], max: [f64; 3], voxel: f64, trunc: f64) -> Tsdf {
        let n = [
            ((max[0] - min[0]) / voxel).ceil() as usize,
            ((max[1] - min[1]) / voxel).ceil() as usize,
            ((max[2] - min[2]) / voxel).ceil() as usize,
        ];
        let len = n[0] * n[1] * n[2];
        Tsdf {
            origin: min,
            voxel,
            trunc,
            n,
            d: vec![1.0; len],
            w: vec![0.0; len],
            first_seen_s: vec![f32::NAN; len],
            views: Vec::new(),
        }
    }

    #[inline]
    pub fn index(&self, i: usize, j: usize, k: usize) -> usize {
        (k * self.n[1] + j) * self.n[0] + i
    }

    pub fn voxel_of(&self, p: [f64; 3]) -> Option<[usize; 3]> {
        let mut v = [0usize; 3];
        for a in 0..3 {
            let g = ((p[a] - self.origin[a]) / self.voxel).floor();
            if g < 0.0 || g as usize >= self.n[a] {
                return None;
            }
            v[a] = g as usize;
        }
        Some(v)
    }

    pub fn centre(&self, v: [usize; 3]) -> [f64; 3] {
        [
            self.origin[0] + (v[0] as f64 + 0.5) * self.voxel,
            self.origin[1] + (v[1] as f64 + 0.5) * self.voxel,
            self.origin[2] + (v[2] as f64 + 0.5) * self.voxel,
        ]
    }

    /// Fuse one depth image, every `stride`-th pixel in each direction (a
    /// voxel reads the kept pixel nearest its projection). Each voxel of the
    /// blocks the frame touches that is not more than `trunc` behind the
    /// depth at its pixel is updated once, with weight 1 (`fuse_voxel`):
    /// every voxel of the band, and those of the blocks in front of it.
    /// Returns how many kept pixels had a depth to fuse (0 < z ≤ `max_depth_m`).
    pub fn integrate(&mut self, view: &DepthView, stride: u32, t: f32) -> usize {
        let s = stride.max(1);
        self.views.push(FusedView::of(view, s));
        let (blocks, fused) = self.touched_blocks(view, s);
        let nb = self.blocks_per_axis();
        for b in blocks {
            let (bi, bj, bk) = (b % nb[0], (b / nb[0]) % nb[1], b / (nb[0] * nb[1]));
            for k in bk * BLOCK..((bk + 1) * BLOCK).min(self.n[2]) {
                for j in bj * BLOCK..((bj + 1) * BLOCK).min(self.n[1]) {
                    for i in bi * BLOCK..((bi + 1) * BLOCK).min(self.n[0]) {
                        self.fuse_voxel([i, j, k], view, s, t);
                    }
                }
            }
        }
        fused
    }

    fn blocks_per_axis(&self) -> [usize; 3] {
        self.n.map(|n| n.div_ceil(BLOCK))
    }

    /// The blocks (`BLOCK`³ voxels, flat index) holding every voxel of the
    /// frame's band (|d − z| ≤ `trunc` at its pixel), each once, and the
    /// count of kept pixels with a depth. `integrate` fuses every voxel of
    /// these blocks that is not behind the band, so they also bound how far
    /// in front of the band the frame writes +1.
    ///
    /// Open3D's DepthTouch, made exact. Open3D samples every 4th pixel's
    /// band at four depths and takes the block each sample falls in. Here
    /// every kept pixel's band [d − trunc, d + trunc] (`band_segments`, whose
    /// end points `volume_z` reads) is sampled at most a
    /// voxel apart, and each sample takes every block within `reach` of it.
    /// A voxel of the band has its centre within `reach` of a sample of its
    /// own pixel's band: its depth z lies in that band, so a sample is
    /// within half a step of z along the pixel's ray (whose length per metre
    /// of depth is |r|), and the centre projects within half a stride of the
    /// pixel's centre, so it is within z · (s/2) · √(fx⁻² + fy⁻²) of the ray
    /// at depth z. The set is not Open3D's (its sampled blocks, at 48 cm
    /// multiples from the world origin), so neither is the reach of the
    /// write in front of the band (`BLOCK`).
    fn touched_blocks(&self, view: &DepthView, s: u32) -> (Vec<usize>, usize) {
        let nb = self.blocks_per_axis();
        let mut seen = vec![false; nb[0] * nb[1] * nb[2]];
        let mut blocks = Vec::new();
        let size = self.voxel * BLOCK as f64;
        let p0 = view.pose.position;
        let spread = s as f64 / 2.0 * (view.fx.powi(-2) + view.fy.powi(-2)).sqrt();
        let fused = band_segments(view, s, self.trunc, |r, t0, t1| {
            let steps = ((t1 - t0) / self.voxel).ceil().max(1.0);
            let dt = (t1 - t0) / steps;
            // Plus a micrometre for rounding.
            let reach = t1 * spread + 0.5 * dt * dot(r, r).sqrt() + 1e-6;
            let mut last = None;
            for q in 0..=steps as usize {
                let tq = t0 + q as f64 * dt;
                let mut range = [[0usize; 2]; 3];
                let mut inside = true;
                for a in 0..3 {
                    let c = p0[a] + tq * r[a] - self.origin[a];
                    let (lo, hi) = (((c - reach) / size).floor(), ((c + reach) / size).floor());
                    if hi < 0.0 || lo >= nb[a] as f64 {
                        inside = false;
                        break;
                    }
                    range[a] = [lo.max(0.0) as usize, (hi as usize).min(nb[a] - 1)];
                }
                if !inside || last == Some(range) {
                    continue;
                }
                last = Some(range);
                for bk in range[2][0]..=range[2][1] {
                    for bj in range[1][0]..=range[1][1] {
                        for bi in range[0][0]..=range[0][1] {
                            let b = (bk * nb[1] + bj) * nb[0] + bi;
                            if !seen[b] {
                                seen[b] = true;
                                blocks.push(b);
                            }
                        }
                    }
                }
            }
        });
        // In memory order (each voxel's update depends on nothing else).
        blocks.sort_unstable();
        (blocks, fused)
    }

    // The update below is ported from Open3D v0.20.0 (github.com/isl-org/Open3D,
    // tag v0.20.0), cpp/open3d/t/geometry/kernel/VoxelBlockGridImpl.h,
    // IntegrateCPU: the voxel into camera coordinates, TransformIndexer::Project
    // (cpp/open3d/t/geometry/kernel/GeometryIndexer.h), the pixel the projection
    // falls in, `sdf = depth - zc`, the checks `depth <= 0 || depth > depth_max ||
    // zc <= 0 || sdf < -sdf_trunc`, `sdf /= sdf_trunc`, and
    // `tsdf = (weight * tsdf + sdf) / (weight + 1); weight += 1`. The block
    // gathering above follows DepthTouchCPU in
    // cpp/open3d/t/geometry/kernel/VoxelBlockGridCPU.cpp.
    //
    // The write in front of the band, ported by Amendment 12 (ac112655,
    // b0c790fc; module doc), as IntegrateCPU has it in our copy of that file,
    // code/target-recon/ref-tsdf/open3d-v0.20.0/VoxelBlockGridImpl.h (sha256
    // 04e61d8028e7c8cdc6500334bf9813993a4756749db4897cb865be68920f6b76):
    //
    //   219      index_t n = indices.GetLength() * resolution3;
    //   262          float sdf = depth - zc;
    //   263          if (depth <= 0 || depth > depth_max || zc <= 0 || sdf < -sdf_trunc) {
    //   266          sdf = sdf < sdf_trunc ? sdf : sdf_trunc;
    //   267          sdf /= sdf_trunc;
    //   302          *weight_ptr = weight + 1;
    //
    // Line 219: every voxel of each block the frame touches is visited (the
    // frame's own blocks: VoxelBlockGrid.cpp, same tag, lines 314-315 and
    // 321-322 hand IntegrateCPU the indices of the block_coords it was given);
    // lines 263 and 266-267: only a voxel more than sdf_trunc behind is
    // skipped, one more than sdf_trunc in front is fused as +1.
    //
    // Changed from Open3D: the weight saturates at MAX_WEIGHT (line 302 has
    // no cap; Amendment 12's D2, not named by its diagnostic, so kept); the
    // touched blocks are every block within reach of every kept pixel's band,
    // their edges at multiples of BLOCK voxels from the volume's origin
    // (`touched_blocks`); voxel centres sit at (i + 0.5) voxels and pixel
    // centres at i + 0.5, so the pixel is floor(u).
    //
    // Open3D's licence, from its LICENSE at that tag:
    //
    //   The MIT License (MIT)
    //
    //   Open3D: www.open3d.org
    //   Copyright (c) 2018-2026 www.open3d.org
    //
    //   Permission is hereby granted, free of charge, to any person obtaining a copy
    //   of this software and associated documentation files (the "Software"), to deal
    //   in the Software without restriction, including without limitation the rights
    //   to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
    //   copies of the Software, and to permit persons to whom the Software is
    //   furnished to do so, subject to the following conditions:
    //
    //   The above copyright notice and this permission notice shall be included in
    //   all copies or substantial portions of the Software.
    //
    //   THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
    //   IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
    //   FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
    //   AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
    //   LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
    //   OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
    //   THE SOFTWARE.
    //
    //   SPDX-License-Identifier: MIT

    /// The frame's one update of voxel `v`: the depth d at the kept pixel its
    /// centre projects into, and the signed distance d − z along the optical
    /// axis, fused as min(d − z, `trunc`) / `trunc` if d is valid and
    /// d − z ≥ −`trunc` (in front of the band: +1).
    #[inline]
    fn fuse_voxel(&mut self, v: [usize; 3], view: &DepthView, s: u32, t: f32) {
        let c = self.centre(v);
        let p0 = view.pose.position;
        let q = [c[0] - p0[0], c[1] - p0[1], c[2] - p0[2]];
        let z = dot(q, view.pose.axis);
        if z <= 0.0 {
            return;
        }
        let u = view.fx * dot(q, view.pose.right) / z + view.cx;
        let w = view.fy * dot(q, view.pose.down) / z + view.cy;
        let (Some(i), Some(j)) = (kept_pixel(u, s, view.width), kept_pixel(w, s, view.height)) else {
            return;
        };
        let d = view.depth_mm[j as usize * view.width as usize + i as usize] as f64 / 1000.0;
        if !(d > 0.0 && d <= view.max_depth_m) {
            return;
        }
        let sdf = d - z;
        if sdf < -self.trunc {
            return;
        }
        let sdf = sdf.min(self.trunc);
        let idx = self.index(v[0], v[1], v[2]);
        let x = (sdf / self.trunc).clamp(-1.0, 1.0) as f32;
        let weight = self.w[idx];
        self.d[idx] = (self.d[idx] * weight + x) / (weight + 1.0);
        self.w[idx] = (weight + 1.0).min(MAX_WEIGHT);
        if self.first_seen_s[idx].is_nan() {
            self.first_seen_s[idx] = t;
        }
    }

    /// Heights of horizontal surfaces (a sign change between vertically
    /// adjacent observed voxels, with the free side up: floors, tops, or
    /// down: the ceiling) in z order, over every column. (z, faces up).
    pub fn horizontal_surfaces(&self) -> Vec<(f64, bool)> {
        self.vertical_crossings().into_iter().map(|(_, _, z, up)| (z, up)).collect()
    }

    /// Downward-facing horizontal surfaces (observed free voxel below, solid
    /// above): each crossing as (column i, column j, height).
    pub fn downward_surfaces(&self) -> Vec<(usize, usize, f64)> {
        self.vertical_crossings().into_iter().filter(|c| !c.3).map(|(i, j, z, _)| (i, j, z)).collect()
    }

    /// Every sign change between vertically adjacent observed voxels:
    /// (column i, column j, height, faces up: solid below, free above).
    ///
    /// Observed (w > 0) now includes voxels seen through, at d = +1
    /// (`integrate`, Amendment 12). The free side of a crossing is space seen
    /// in front of a surface, in the band or beyond it; where tsdf-01 left a
    /// voxel beyond the band unobserved, a crossing now also forms between it
    /// and a band voxel behind a surface (at a depth step, or where a later
    /// frame saw through a surface an earlier one fused): the sign changes
    /// marching cubes meshes (mesh.rs), at the same interpolated height.
    fn vertical_crossings(&self) -> Vec<(usize, usize, f64, bool)> {
        let mut out = Vec::new();
        for j in 0..self.n[1] {
            for i in 0..self.n[0] {
                for k in 0..self.n[2].saturating_sub(1) {
                    let (a, b) = (self.index(i, j, k), self.index(i, j, k + 1));
                    if self.w[a] > 0.0 && self.w[b] > 0.0 && (self.d[a] < 0.0) != (self.d[b] < 0.0) {
                        let t = self.d[a] as f64 / (self.d[a] as f64 - self.d[b] as f64);
                        out.push((i, j, self.origin[2] + (k as f64 + 0.5 + t) * self.voxel, self.d[a] < 0.0));
                    }
                }
            }
        }
        out
    }

    /// The centre height of the highest layer holding at least `min_voxels`
    /// observed voxels on the free side of a surface: space was seen open
    /// that high.
    ///
    /// An observed voxel with d > 0 is in front of a depth its pixel read:
    /// within the band, or more than `trunc` in front of it (seen through,
    /// fused as +1 inside a block the frame touched, `integrate`). Either way
    /// it lies in its pixel's view cone between the camera and the patch of
    /// surface that pixel saw, so it is space the camera saw open, never
    /// higher than the camera or that patch, whichever is higher: the layer
    /// still bounds a ceiling from below.
    ///
    /// No longer true since Amendment 12 (the module doc): "only voxels
    /// within the truncation band of a seen surface are fused". A layer now
    /// counts free space seen up to a block in front of the surfaces, so it
    /// reaches `min_voxels` with more of the space below the top of what was
    /// seen, and where that reach ends depends on the block edges (`BLOCK`).
    pub fn free_space_top(&self, min_voxels: usize) -> Option<f64> {
        (0..self.n[2])
            .rev()
            .find(|&k| {
                let mut n = 0;
                for j in 0..self.n[1] {
                    for i in 0..self.n[0] {
                        let idx = self.index(i, j, k);
                        if self.w[idx] > 0.0 && self.d[idx] > 0.0 {
                            n += 1;
                            if n >= min_voxels {
                                return true;
                            }
                        }
                    }
                }
                false
            })
            .map(|k| self.origin[2] + (k as f64 + 0.5) * self.voxel)
    }

    /// The volume at twice the voxel size (each 2×2×2 block's weighted mean),
    /// for a lighter mesh. A block's weight is the most frames any of its
    /// eight voxels was fused from, so it stays a count of frames and a mesh
    /// threshold means the same on both volumes: at least that many frames
    /// fused into the block, and one or two frames can never reach 3. (The
    /// mean of the eight, as before frame-count weights, would ask every
    /// voxel of a block for that many frames: a wall seen by three noisy
    /// frames made no 6 cm surface at all, tests/tsdf_fusion.rs in
    /// vigil-mapping-lab.)
    ///
    /// Since Amendment 12 a voxel is also fused from frames that saw through
    /// it (+1; module doc). A block's weight then counts the frames that
    /// fused any of its voxels from the band or from in front of it, still a
    /// count of frames, so one or two frames still never reach 3; and its
    /// mean also averages the seen-through +1s, by their weights.
    pub fn downsampled(&self) -> Tsdf {
        let n = [self.n[0] / 2, self.n[1] / 2, self.n[2] / 2];
        let len = n[0] * n[1] * n[2];
        let mut out = Tsdf {
            origin: self.origin,
            voxel: self.voxel * 2.0,
            trunc: self.trunc,
            n,
            d: vec![1.0; len],
            w: vec![0.0; len],
            first_seen_s: vec![f32::NAN; len],
            views: self.views.clone(),
        };
        for k in 0..n[2] {
            for j in 0..n[1] {
                for i in 0..n[0] {
                    let (mut sw, mut sd, mut mw, mut fs) = (0.0f32, 0.0f32, 0.0f32, f32::INFINITY);
                    for (di, dj, dk) in (0..8).map(|b| (b & 1, (b >> 1) & 1, (b >> 2) & 1)) {
                        let idx = self.index(2 * i + di, 2 * j + dj, 2 * k + dk);
                        let w = self.w[idx];
                        sw += w;
                        sd += w * self.d[idx];
                        mw = mw.max(w);
                        if !self.first_seen_s[idx].is_nan() {
                            fs = fs.min(self.first_seen_s[idx]);
                        }
                    }
                    let o = out.index(i, j, k);
                    if sw > 0.0 {
                        out.d[o] = sd / sw;
                        out.w[o] = mw;
                        out.first_seen_s[o] = fs;
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A level camera at `position` looking along +x (image right −y, down −z).
    fn along_x(position: [f64; 3]) -> CamPose {
        CamPose { position, axis: [1.0, 0.0, 0.0], right: [0.0, -1.0, 0.0], down: [0.0, 0.0, -1.0] }
    }

    /// A depth image of the surface `hit` gives, per pixel centre ray (origin
    /// and direction per metre of depth): the depth along the optical axis,
    /// to the millimetre, as a driver delivers it; `noise_m(i, j)` added.
    fn render(pose: CamPose, k: [f64; 4], size: [u32; 2], hit: impl Fn([f64; 3], [f64; 3]) -> Option<f64>, noise_m: impl Fn(u32, u32) -> f64) -> Vec<u16> {
        let [fx, fy, cx, cy] = k;
        let mut out = vec![0u16; (size[0] * size[1]) as usize];
        for j in 0..size[1] {
            for i in 0..size[0] {
                let (xn, yn) = ((i as f64 + 0.5 - cx) / fx, (j as f64 + 0.5 - cy) / fy);
                let r = [0, 1, 2].map(|a| xn * pose.right[a] + yn * pose.down[a] + pose.axis[a]);
                if let Some(z) = hit(pose.position, r) {
                    let z = z + noise_m(i, j);
                    if z > 0.0 && z < 65.0 {
                        out[(j * size[0] + i) as usize] = (z * 1000.0).round() as u16;
                    }
                }
            }
        }
        out
    }

    fn view<'a>(pose: CamPose, k: [f64; 4], size: [u32; 2], depth_mm: &'a [u16]) -> DepthView<'a> {
        DepthView { width: size[0], height: size[1], fx: k[0], fy: k[1], cx: k[2], cy: k[3], depth_mm, pose, max_depth_m: MAX_DEPTH_M }
    }

    /// A room corner with a box on the floor: the floor z = 0, a wall at
    /// x = 2.5, a 0.4 m cube at x ∈ [1.2, 1.6], y ∈ [−0.5, −0.1] (depth steps
    /// at its edges). The ray parameter per metre of depth of the first hit.
    fn corner(o: [f64; 3], r: [f64; 3]) -> Option<f64> {
        let mut best = f64::INFINITY;
        if r[2] < -1e-9 {
            best = best.min(-o[2] / r[2]);
        }
        if r[0] > 1e-9 {
            best = best.min((2.5 - o[0]) / r[0]);
        }
        // The cube, by slabs.
        let (lo, hi) = ([1.2, -0.5, 0.0], [1.6, -0.1, 0.4]);
        let (mut t0, mut t1) = (0.0f64, f64::INFINITY);
        for a in 0..3 {
            if r[a].abs() < 1e-12 {
                if o[a] < lo[a] || o[a] > hi[a] {
                    t1 = -1.0;
                }
                continue;
            }
            let (ta, tb) = ((lo[a] - o[a]) / r[a], (hi[a] - o[a]) / r[a]);
            t0 = t0.max(ta.min(tb));
            t1 = t1.min(ta.max(tb));
        }
        if t0 <= t1 {
            best = best.min(t0);
        }
        best.is_finite().then_some(best)
    }

    /// Deterministic noise in [−a, a] per pixel (a hash, no RNG crate).
    fn hash_noise(a: f64) -> impl Fn(u32, u32) -> f64 {
        move |i, j| {
            let mut h = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (j as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
            h ^= h >> 31;
            h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
            h ^= h >> 29;
            a * (2.0 * (h >> 11) as f64 / (1u64 << 53) as f64 - 1.0)
        }
    }

    /// The product's D435 mode, about: 424 × 240, f 213 px.
    const K: [f64; 4] = [213.0, 213.0, 212.0, 120.0];
    const SIZE: [u32; 2] = [424, 240];

    fn product_camera() -> CamPose {
        mounted_camera(crate::geom::Se2::new(0.0, 0.2, 0.15), [0.17, 0.0, 0.275], 12f64.to_radians())
    }

    /// A camera 2 m in front of a flat wall: the zero crossing sits on the wall.
    #[test]
    fn wall_surface_lands_at_its_depth() {
        let mut t = Tsdf::new([-1.0, -1.0, 0.0], [3.0, 1.0, 2.0], 0.03, 0.09);
        let (w, h) = (64u32, 48u32);
        let (fx, fy, cx, cy) = (60.0, 60.0, 32.0, 24.0);
        let depth: Vec<u16> = vec![2000; (w * h) as usize];
        let pose = CamPose {
            position: [0.0, 0.0, 1.0],
            axis: [1.0, 0.0, 0.0],
            right: [0.0, -1.0, 0.0],
            down: [0.0, 0.0, -1.0],
        };
        let view = DepthView {
            width: w,
            height: h,
            fx,
            fy,
            cx,
            cy,
            depth_mm: &depth,
            pose,
            max_depth_m: 4.0,
        };
        assert!(t.integrate(&view, 1, 0.0) > 0);
        // Along the optical axis, find the sign change.
        let j = t.voxel_of([0.0, 0.0, 1.0]).unwrap()[1];
        let k = t.voxel_of([0.0, 0.0, 1.0]).unwrap()[2];
        let mut crossing = None;
        for i in 0..t.n[0] - 1 {
            let (a, b) = (t.index(i, j, k), t.index(i + 1, j, k));
            if t.w[a] > 0.0 && t.w[b] > 0.0 && t.d[a] > 0.0 && t.d[b] <= 0.0 {
                let f = t.d[a] as f64 / (t.d[a] as f64 - t.d[b] as f64);
                crossing = Some(t.origin[0] + (i as f64 + 0.5 + f) * t.voxel);
            }
        }
        let x = crossing.expect("a surface");
        assert!((x - 2.0).abs() < 0.01, "{x}");
    }

    /// One frame adds weight exactly 1 to every voxel it updates, however
    /// many pixels' rays cross the voxel (near the camera, hundreds), and
    /// records when and from where it was seen.
    #[test]
    fn one_frame_weighs_one_on_every_voxel_it_updates() {
        let mut t = Tsdf::new([-0.5, -2.0, Z_RANGE_M[0]], [3.0, 2.0, Z_RANGE_M[1]], VOXEL_M, TRUNC_M);
        let pose = product_camera();
        let depth = render(pose, K, SIZE, corner, hash_noise(0.03));
        let pixels = t.integrate(&view(pose, K, SIZE, &depth), 1, 4.5);
        assert!(pixels > 50_000, "{pixels}");
        let updated: Vec<usize> = (0..t.w.len()).filter(|&i| t.w[i] > 0.0).collect();
        assert!(updated.len() > 10_000, "{}", updated.len());
        for &i in &updated {
            assert_eq!(t.w[i], 1.0);
            assert_eq!(t.first_seen_s[i], 4.5);
            assert!(t.d[i].abs() <= 1.0);
        }
        assert!(t.w.iter().zip(&t.first_seen_s).all(|(w, s)| (*w > 0.0) != s.is_nan()));
        assert_eq!(t.views.len(), 1);
        assert_eq!(t.views[0], FusedView::of(&view(pose, K, SIZE, &depth), 1));
    }

    /// Three frames: a voxel seen by all three weighs 3, and the same
    /// frame three times leaves the mean where one frame put it.
    #[test]
    fn three_frames_weigh_three() {
        let pose = product_camera();
        let depth = render(pose, K, SIZE, corner, hash_noise(0.03));
        let mut once = Tsdf::new([-0.5, -2.0, Z_RANGE_M[0]], [3.0, 2.0, Z_RANGE_M[1]], VOXEL_M, TRUNC_M);
        once.integrate(&view(pose, K, SIZE, &depth), 1, 0.0);
        let mut thrice = once.clone();
        thrice.integrate(&view(pose, K, SIZE, &depth), 1, 1.0);
        thrice.integrate(&view(pose, K, SIZE, &depth), 1, 2.0);
        for i in 0..once.w.len() {
            assert_eq!(thrice.w[i], 3.0 * once.w[i]);
            if once.w[i] > 0.0 {
                assert!((thrice.d[i] - once.d[i]).abs() < 1e-6);
                assert_eq!(thrice.first_seen_s[i], 0.0);
            }
        }
        // Three frames from three places along the way: no voxel weighs more
        // than 3, and those all three saw weigh exactly 3.
        let mut t = Tsdf::new([-0.5, -2.0, Z_RANGE_M[0]], [3.0, 2.0, Z_RANGE_M[1]], VOXEL_M, TRUNC_M);
        for (k, y) in [0.1, 0.2, 0.3].into_iter().enumerate() {
            let pose = mounted_camera(crate::geom::Se2::new(0.05 * k as f64, y, 0.1 * k as f64), [0.17, 0.0, 0.275], 12f64.to_radians());
            let depth = render(pose, K, SIZE, corner, hash_noise(0.03));
            t.integrate(&view(pose, K, SIZE, &depth), 1, k as f32);
        }
        assert!(t.w.iter().all(|&w| w == 0.0 || w == 1.0 || w == 2.0 || w == 3.0));
        assert!(t.w.iter().filter(|&&w| w == 3.0).count() > 10_000);
    }

    /// The 6 cm volume's weights count frames too: each block weighs the most
    /// frames any of its eight voxels was fused from, and its distance is
    /// their weighted mean.
    #[test]
    fn a_downsampled_block_weighs_the_most_frames_of_its_voxels() {
        let pose = product_camera();
        let depth = render(pose, K, SIZE, corner, hash_noise(0.03));
        let mut t = Tsdf::new([-0.5, -2.0, Z_RANGE_M[0]], [3.0, 2.0, Z_RANGE_M[1]], VOXEL_M, TRUNC_M);
        for frame in 0..3 {
            t.integrate(&view(pose, K, SIZE, &depth), 1, frame as f32);
            let c = t.downsampled();
            assert!(c.w.iter().all(|&w| w == 0.0 || w == (frame + 1) as f32));
        }
        // A second pose sees some of the same voxels: weights 1 to 4.
        let other = mounted_camera(crate::geom::Se2::new(0.1, 0.0, -0.1), [0.17, 0.0, 0.275], 12f64.to_radians());
        let depth2 = render(other, K, SIZE, corner, hash_noise(0.03));
        t.integrate(&view(other, K, SIZE, &depth2), 1, 3.0);
        let c = t.downsampled();
        let mut checked = 0;
        for k in 0..c.n[2] {
            for j in 0..c.n[1] {
                for i in 0..c.n[0] {
                    let kids: Vec<usize> = (0..8).map(|b| t.index(2 * i + (b & 1), 2 * j + ((b >> 1) & 1), 2 * k + ((b >> 2) & 1))).collect();
                    let o = c.index(i, j, k);
                    assert_eq!(c.w[o], kids.iter().map(|&x| t.w[x]).fold(0.0, f32::max));
                    let sw: f32 = kids.iter().map(|&x| t.w[x]).sum();
                    if sw > 0.0 {
                        let d = kids.iter().map(|&x| t.w[x] * t.d[x]).sum::<f32>() / sw;
                        assert!((c.d[o] - d).abs() < 1e-6);
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 1_000);
        assert!(c.w.iter().any(|&w| w == 4.0));
    }

    /// The 16-voxel blocks a frame touches hold every voxel of its band, and
    /// `integrate` fuses exactly the voxels of those blocks (depth steps at
    /// the cube's edges, noise, a tilted camera, strides 1 and 3; the
    /// volume's edges cut blocks short on every axis).
    ///
    /// Changed with Amendment 12's in-front write. This test used to fuse
    /// every voxel of the volume and ask for the identical volume; now a
    /// voxel the frame sees through is fused (+1) wherever it lies, and the
    /// touched blocks are what bound that write, so the two differ by design.
    /// Each frame's voxels are split by block instead: inside a touched block
    /// they are fused into the reference by `fuse_voxel`, and the result must
    /// be bit for bit `integrate`'s; outside, each voxel is fused alone into
    /// an empty volume and must come out unfused or at exactly +1, at least
    /// `trunc` in front of its depth, so no band voxel lies outside.
    #[test]
    fn the_blocks_hold_every_band_voxel_and_bound_the_in_front_write() {
        assert_eq!(BLOCK, 16);
        let volume = || Tsdf::new([-0.5, -2.0, Z_RANGE_M[0]], [3.0, 2.0, Z_RANGE_M[1]], VOXEL_M, TRUNC_M);
        for stride in [1u32, 3] {
            let mut fast = volume();
            assert!(fast.n.iter().all(|n| n % BLOCK != 0), "{:?}", fast.n);
            let mut every = fast.clone();
            let nb = fast.blocks_per_axis();
            let mut outside_seen_through = 0usize;
            for (k, th) in [0.15, -0.25].into_iter().enumerate() {
                let pose = mounted_camera(crate::geom::Se2::new(0.1 * k as f64, 0.2, th), [0.17, 0.0, 0.275], 12f64.to_radians());
                let depth = render(pose, K, SIZE, corner, hash_noise(0.05));
                let v = view(pose, K, SIZE, &depth);
                let mut touched = vec![false; nb[0] * nb[1] * nb[2]];
                every.touched_blocks(&v, stride).0.into_iter().for_each(|b| touched[b] = true);
                fast.integrate(&v, stride, k as f32);
                let mut alone = volume();
                for kk in 0..every.n[2] {
                    for j in 0..every.n[1] {
                        for i in 0..every.n[0] {
                            if touched[((kk / BLOCK) * nb[1] + j / BLOCK) * nb[0] + i / BLOCK] {
                                every.fuse_voxel([i, j, kk], &v, stride, k as f32);
                                continue;
                            }
                            alone.fuse_voxel([i, j, kk], &v, stride, k as f32);
                            let x = alone.index(i, j, kk);
                            if alone.w[x] > 0.0 {
                                assert_eq!(alone.d[x], 1.0, "stride {stride}: voxel ({i}, {j}, {kk}) of the band outside the blocks");
                                outside_seen_through += 1;
                            }
                        }
                    }
                }
            }
            assert!(every.w.iter().filter(|&&w| w > 0.0).count() > 5_000);
            assert_eq!(fast.w, every.w, "stride {stride}");
            assert!(fast.d.iter().zip(&every.d).all(|(a, b)| a.to_bits() == b.to_bits()), "stride {stride}");
            // The write in front of the band happened inside the blocks, and
            // there was space seen through outside them that it did not reach.
            assert!(fast.w.iter().zip(&fast.d).filter(|(w, d)| **w > 0.0 && **d == 1.0).count() > 10_000, "stride {stride}");
            assert!(outside_seen_through > 0, "stride {stride}");
        }
    }

    /// The write in front of the band (Amendment 12: D1 removed). A wall at
    /// x = 2.0 seen by three frames, then gone: three more frames see a wall
    /// at x = 2.2. A voxel 4.5 cm behind the first wall (d < 0) lies 15.5 cm
    /// in front of the second, beyond `trunc`; tsdf-01 left it, and the old
    /// surface with it. Now each later frame fuses it as +1, so its mean
    /// moves toward +1, exactly by the running mean, and once as many frames
    /// have seen through it as saw the old wall the mesh at weight 3 holds
    /// the new wall only.
    #[test]
    fn a_voxel_a_later_frame_sees_through_moves_toward_free() {
        let size = [64u32, 48];
        let (old, new) = (vec![2000u16; 64 * 48], vec![2200u16; 64 * 48]);
        let (k, pose) = ([60.0, 60.0, 32.0, 24.0], along_x([0.0, 0.0, 1.0]));
        let mut t = Tsdf::new([-1.0, -1.0, 0.0], [3.0, 1.0, 2.0], 0.03, 0.09);
        for f in 0..3 {
            t.integrate(&view(pose, k, size, &old), 1, f as f32);
        }
        let v = t.voxel_of([2.04, 0.0, 1.0]).expect("in the volume");
        assert!((t.centre(v)[0] - 2.045).abs() < 1e-9);
        let i = t.index(v[0], v[1], v[2]);
        assert!(t.w[i] == 3.0 && t.d[i] < 0.0, "w {} d {}", t.w[i], t.d[i]);
        let mut before = t.d[i];
        for f in 3..6 {
            t.integrate(&view(pose, k, size, &new), 1, f as f32);
            let w = f as f32;
            assert_eq!(t.w[i], w + 1.0);
            assert_eq!(t.d[i], (before * w + 1.0) / (w + 1.0));
            assert!(t.d[i] > before && t.d[i] < 1.0);
            before = t.d[i];
        }
        assert!(before > 0.0, "{before}");
        let m = crate::mesh::marching_cubes(&t, 3.0);
        assert!(!m.positions.is_empty());
        assert!(m.positions.iter().all(|p| (p[0] - 2.2).abs() < 0.01), "the old wall is still meshed");
    }

    /// A sphere of radius 0.5 m, its centre 1.6 m in front of the camera,
    /// fused from one exact frame: the mesh's vertices on the part facing
    /// the camera (normal within 60° of the view) lie on the sphere, and
    /// every pixel there has a vertex near its surface point (no holes).
    /// Error bound: a voxel reads the depth of the pixel its centre falls
    /// in, whose ray passes within half a pixel diagonal of that centre
    /// (z·√2/(2f) ≤ 3.8 mm out to 1.6 m at f = 300 px); where the surface
    /// faces the camera within 60° its depth changes by at most tan 60° ≈
    /// 1.73 per unit of that offset, so the signed distance is off by at
    /// most 6.6 mm along the axis, plus 0.5 mm of rounding to the
    /// millimetre: the zero crossing is under 7 mm off the surface.
    #[test]
    fn projective_fusion_puts_the_zero_surface_on_a_sphere() {
        let (centre, radius) = ([1.6, 0.0, 1.0], 0.5);
        let sphere = |o: [f64; 3], r: [f64; 3]| {
            let oc = [o[0] - centre[0], o[1] - centre[1], o[2] - centre[2]];
            let (a, b, c) = (dot(r, r), 2.0 * dot(oc, r), dot(oc, oc) - radius * radius);
            let disc = b * b - 4.0 * a * c;
            (disc >= 0.0).then(|| (-b - disc.sqrt()) / (2.0 * a))
        };
        let (k, size) = ([300.0, 300.0, 160.0, 120.0], [320u32, 240]);
        let pose = along_x([0.0, 0.0, 1.0]);
        let depth = render(pose, k, size, sphere, |_, _| 0.0);
        let mut t = Tsdf::new([0.5, -0.8, 0.2], [2.3, 0.8, 1.8], VOXEL_M, TRUNC_M);
        t.integrate(&view(pose, k, size, &depth), 1, 0.0);
        let m = crate::mesh::marching_cubes(&t, 1.0);
        // Facing the camera: the outward normal within 60° of the direction to it.
        let facing = |p: [f64; 3]| {
            let n = [p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]];
            let to_cam = [pose.position[0] - p[0], pose.position[1] - p[1], pose.position[2] - p[2]];
            dot(n, to_cam) / (dot(n, n).sqrt() * dot(to_cam, to_cam).sqrt()) > 60f64.to_radians().cos()
        };
        let off = |p: [f64; 3]| (dot([p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]], [p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]]).sqrt() - radius).abs();
        let all: Vec<[f64; 3]> = m.positions.iter().map(|p| p.map(|v| v as f64)).collect();
        let verts: Vec<[f64; 3]> = all.iter().copied().filter(|&p| facing(p)).collect();
        assert!(verts.len() > 500, "{}", verts.len());
        let worst = verts.iter().map(|&p| off(p)).fold(0.0, f64::max);
        assert!(worst < 0.007, "a vertex {worst} m off the sphere");
        // No holes: every 8th pixel's surface point facing the camera has a vertex within a voxel.
        for j in (0..size[1]).step_by(8) {
            for i in (0..size[0]).step_by(8) {
                let (xn, yn) = ((i as f64 + 0.5 - k[2]) / k[0], (j as f64 + 0.5 - k[3]) / k[1]);
                let r = [0, 1, 2].map(|a| xn * pose.right[a] + yn * pose.down[a] + pose.axis[a]);
                let Some(z) = sphere(pose.position, r) else { continue };
                let p = [0, 1, 2].map(|a| pose.position[a] + z * r[a]);
                if !facing(p) {
                    continue;
                }
                let near = all.iter().map(|v| dot([v[0] - p[0], v[1] - p[1], v[2] - p[2]], [v[0] - p[0], v[1] - p[1], v[2] - p[2]])).fold(f64::INFINITY, f64::min).sqrt();
                assert!(near < VOXEL_M, "pixel ({i}, {j}): nearest vertex {near} m away");
            }
        }
    }

    /// The volume as it was allocated before C1: `Z_RANGE_M` in z, every
    /// view fused in order at stride 1.
    fn old_volume(xy: [f64; 4], views: &[(DepthView, f32)]) -> Tsdf {
        let mut t = Tsdf::new([xy[0], xy[1], Z_RANGE_M[0]], [xy[2], xy[3], Z_RANGE_M[1]], VOXEL_M, TRUNC_M);
        for (v, time) in views {
            t.integrate(v, 1, *time);
        }
        t
    }

    fn same_bits(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
    }

    /// Two volumes are the same bit for bit: lattice, every voxel's
    /// distance, weight and first time, and the views.
    fn assert_same_volume(a: &Tsdf, b: &Tsdf) {
        assert_eq!((a.n, a.origin.map(f64::to_bits), a.voxel.to_bits(), a.trunc.to_bits()), (b.n, b.origin.map(f64::to_bits), b.voxel.to_bits(), b.trunc.to_bits()));
        assert!(same_bits(&a.d, &b.d) && same_bits(&a.w, &b.w) && same_bits(&a.first_seen_s, &b.first_seen_s));
        assert_eq!(a.views, b.views);
    }

    fn assert_same_mesh(a: &crate::mesh::Mesh, b: &crate::mesh::Mesh) {
        assert_eq!(a.triangles, b.triangles);
        assert!(a.positions.iter().zip(&b.positions).all(|(p, q)| p.map(f32::to_bits) == q.map(f32::to_bits)) && a.positions.len() == b.positions.len());
        assert!(same_bits(&a.first_seen_s, &b.first_seen_s));
    }

    /// The product camera at three poses in the room corner (floor z = 0;
    /// the band reaches about 2.1 m, below the old top).
    fn corner_frames() -> Vec<(CamPose, Vec<u16>)> {
        [(0.0, 0.2, 0.15), (0.05, 0.1, -0.2), (0.1, 0.3, 0.05)]
            .into_iter()
            .map(|(x, y, th)| {
                let pose = mounted_camera(crate::geom::Se2::new(x, y, th), [0.17, 0.0, 0.275], 12f64.to_radians());
                (pose, render(pose, K, SIZE, corner, hash_noise(0.03)))
            })
            .collect()
    }

    /// Every band sample's z by C1's rule, computed here on its own: each
    /// kept pixel with 0 < d ≤ `max_depth_m`, at t = max(d − `TRUNC_M`, 0)
    /// and d + `TRUNC_M` along its ray. (lowest, highest).
    fn band_sample_range(views: &[(DepthView, f32)], stride: u32) -> (f64, f64) {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for (v, _) in views {
            for j in (0..v.height).step_by(stride as usize) {
                for i in (0..v.width).step_by(stride as usize) {
                    let d = v.depth_mm[(j * v.width + i) as usize] as f64 / 1000.0;
                    if !(d > 0.0 && d <= v.max_depth_m) {
                        continue;
                    }
                    let (xn, yn) = ((i as f64 + 0.5 - v.cx) / v.fx, (j as f64 + 0.5 - v.cy) / v.fy);
                    let r = [0, 1, 2].map(|a| xn * v.pose.right[a] + yn * v.pose.down[a] + v.pose.axis[a]);
                    for t in [(d - TRUNC_M).max(0.0), d + TRUNC_M] {
                        let z = v.pose.position[2] + t * r[2];
                        lo = lo.min(z);
                        hi = hi.max(z);
                    }
                }
            }
        }
        (lo, hi)
    }

    /// C1 test 1 (Amendment 12's third addendum): where the fused bands
    /// never reach the old top, `fuse_views` and `fuse_at_keyframes` give
    /// the volume, the 3 cm and 6 cm meshes, and the fused-pixel count of
    /// the old allocation (`Z_RANGE_M`, then `integrate`), bit for bit.
    #[test]
    fn below_the_old_top_the_volume_is_the_old_allocation_bit_for_bit() {
        let frames = corner_frames();
        let views: Vec<(DepthView, f32)> = frames.iter().enumerate().map(|(k, (p, d))| (view(*p, K, SIZE, d), 1.5 * k as f32)).collect();
        let (_, h) = band_sample_range(&views, 1);
        assert!(h > 1.5 && h + VOXEL_M / 2.0 <= Z_RANGE_M[1], "{h}");
        let xy = [-0.5, -2.0, 3.0, 2.0];
        let (old, new) = (old_volume(xy, &views), fuse_views(xy, &views));
        assert_eq!(new.n[2], 95);
        assert_same_volume(&old, &new);
        assert!(new.w.iter().filter(|&&w| w > 0.0).count() > 10_000);
        assert_same_mesh(&crate::mesh::marching_cubes(&old, 3.0), &crate::mesh::marching_cubes(&new, 3.0));
        assert_same_mesh(&crate::mesh::marching_cubes(&old.downsampled(), 3.0), &crate::mesh::marching_cubes(&new.downsampled(), 3.0));
        assert!(!crate::mesh::marching_cubes(&new, 3.0).positions.is_empty());
        // `fused_pixels` counts what `integrate` returns, at strides 1 and 3.
        for stride in [1u32, 3] {
            let mut t = Tsdf::new([-0.5, -2.0, Z_RANGE_M[0]], [3.0, 2.0, Z_RANGE_M[1]], VOXEL_M, TRUNC_M);
            let integrated: usize = views.iter().map(|(v, time)| t.integrate(v, stride, *time)).sum();
            assert_eq!(integrated, views.iter().map(|(v, _)| fused_pixels(v, stride)).sum::<usize>());
            assert!(integrated > 10_000 / (stride * stride) as usize);
        }
        // The sim's path: keyframes' final poses through the mount, a frame
        // whose keyframe is missing left out, as before.
        let (mount, tilt) = ([0.17, 0.0, 0.275], 12f64.to_radians());
        let keyframes: Vec<crate::slam::Keyframe> = [(0.0, 0.2, 0.15), (0.05, 0.1, -0.2)].into_iter().map(|(x, y, th)| crate::slam::Keyframe { pose: crate::geom::Se2::new(x, y, th), t: 0.0, points: Vec::new() }).collect();
        let kd: Vec<KeyframeDepth> = [0usize, 1, 7]
            .into_iter()
            .enumerate()
            .map(|(n, k)| {
                let pose = keyframes.get(k).map_or_else(product_camera, |kf| mounted_camera(kf.pose, mount, tilt));
                let depth_mm = render(pose, K, SIZE, corner, hash_noise(0.03));
                KeyframeDepth { keyframe: k, t: n as f32, width: SIZE[0], height: SIZE[1], fx: K[0], fy: K[1], cx: K[2], cy: K[3], depth_mm }
            })
            .collect();
        let old_views: Vec<(DepthView, f32)> = kd[..2].iter().map(|f| (view(mounted_camera(keyframes[f.keyframe].pose, mount, tilt), K, SIZE, &f.depth_mm), f.t)).collect();
        let sim = fuse_at_keyframes(&keyframes, &kd, mount, tilt, xy);
        assert_same_volume(&old_volume(xy, &old_views), &sim);
        assert_eq!(sim.views.len(), 2);
    }

    /// A room 5 m square, its floor at z = 0 and its ceiling at the old top
    /// (2.70 m); a camera 1.6 m up looking 50° above the horizon, as a
    /// hand-held one does.
    fn room_at_the_old_top(o: [f64; 3], r: [f64; 3]) -> Option<f64> {
        let mut best = f64::INFINITY;
        for (a, lo, hi) in [(0, -2.5, 2.5), (1, -2.5, 2.5), (2, 0.0, 2.7)] {
            if r[a] > 1e-9 {
                best = best.min((hi - o[a]) / r[a]);
            } else if r[a] < -1e-9 {
                best = best.min((lo - o[a]) / r[a]);
            }
        }
        best.is_finite().then_some(best)
    }

    fn looking_up(th: f64) -> CamPose {
        mounted_camera(crate::geom::Se2::new(0.0, 0.0, th), [0.0, 0.0, 1.6], 50f64.to_radians())
    }

    /// C1 test 2: a ceiling at the old top (2.70 m) is meshed now. The old
    /// allocation's top voxel centre is 2.685 m, so it has no voxel behind
    /// that ceiling and no vertex near it. Under C1, every eighth pixel of
    /// the first view that sees the ceiling has a vertex within a voxel of
    /// its surface point. The image's outer 8 pixels are left out: there,
    /// voxels behind the ceiling project outside the image and are not fused.
    #[test]
    fn a_ceiling_at_the_old_top_is_meshed() {
        let (k, size) = ([300.0, 300.0, 160.0, 120.0], [320u32, 240]);
        let poses: Vec<CamPose> = [0.0, 0.3, -0.3].into_iter().map(looking_up).collect();
        let depths: Vec<Vec<u16>> = poses.iter().map(|&p| render(p, k, size, room_at_the_old_top, |_, _| 0.0)).collect();
        let views: Vec<(DepthView, f32)> = poses.iter().zip(&depths).enumerate().map(|(n, (p, d))| (view(*p, k, size, d), n as f32)).collect();
        let xy = [-2.8, -2.8, 2.8, 2.8];
        let near_ceiling = |m: &crate::mesh::Mesh| m.positions.iter().filter(|p| (p[2] as f64 - 2.7).abs() < 0.01).count();
        let old = old_volume(xy, &views);
        assert_eq!(near_ceiling(&crate::mesh::marching_cubes(&old, 1.0)), 0);
        let t = fuse_views(xy, &views);
        let top = t.centre([0, 0, t.n[2] - 1])[2];
        assert!(top > 2.7 && t.n[2] > old.n[2], "top voxel centre {top}, {} layers", t.n[2]);
        let m = crate::mesh::marching_cubes(&t, 1.0);
        assert!(near_ceiling(&m) > 1_000, "{}", near_ceiling(&m));
        let pose = poses[0];
        let mut checked = 0;
        for j in (8..size[1] - 8).step_by(8) {
            for i in (8..size[0] - 8).step_by(8) {
                let (xn, yn) = ((i as f64 + 0.5 - k[2]) / k[0], (j as f64 + 0.5 - k[3]) / k[1]);
                let r = [0, 1, 2].map(|a| xn * pose.right[a] + yn * pose.down[a] + pose.axis[a]);
                let Some(d) = room_at_the_old_top(pose.position, r) else { continue };
                let p = [0, 1, 2].map(|a| pose.position[a] + d * r[a]);
                if (p[2] - 2.7).abs() > 1e-6 || d > MAX_DEPTH_M {
                    continue;
                }
                let near = m.positions.iter().map(|v| (0..3).map(|a| (v[a] as f64 - p[a]).powi(2)).sum::<f64>()).fold(f64::INFINITY, f64::min).sqrt();
                assert!(near < VOXEL_M, "pixel ({i}, {j}): nearest vertex {near} m from the ceiling point {p:?}");
                checked += 1;
            }
        }
        assert!(checked > 300, "{checked}");
    }

    /// `fuse_views` takes `volume_z` at the stride it fuses at
    /// (`FUSE_STRIDE`, 1): its volume is `Tsdf::new` over that extent with
    /// every view integrated at that stride, bit for bit, on frames whose
    /// extent differs from `Z_RANGE_M`.
    #[test]
    fn fuse_views_takes_the_extent_at_the_stride_it_fuses_at() {
        assert_eq!(FUSE_STRIDE, 1);
        let (k, size) = ([300.0, 300.0, 160.0, 120.0], [320u32, 240]);
        let poses: Vec<CamPose> = [0.0, 1.0].into_iter().map(looking_up).collect();
        let depths: Vec<Vec<u16>> = poses.iter().map(|&p| render(p, k, size, room_at_the_old_top, hash_noise(0.01))).collect();
        let views: Vec<(DepthView, f32)> = poses.iter().zip(&depths).enumerate().map(|(n, (p, d))| (view(*p, k, size, d), n as f32)).collect();
        let xy = [-2.8, -2.8, 2.8, 2.8];
        let z = volume_z(&views, FUSE_STRIDE);
        assert!(z[1] > Z_RANGE_M[1]);
        let mut t = Tsdf::new([xy[0], xy[1], z[0]], [xy[2], xy[3], z[1]], VOXEL_M, TRUNC_M);
        for (v, time) in &views {
            t.integrate(v, FUSE_STRIDE, *time);
        }
        assert_same_volume(&t, &fuse_views(xy, &views));
    }

    /// A camera pose looking along heading `yaw`, `pitch` above the horizon,
    /// rolled by `roll` about its axis (so its image corners point higher
    /// than its top edge's centre).
    fn rolled(position: [f64; 3], yaw: f64, pitch: f64, roll: f64) -> CamPose {
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let (sr, cr) = roll.sin_cos();
        let axis = [cp * cy, cp * sy, sp];
        let right = [sy, -cy, 0.0];
        // down = axis × right.
        let down = [axis[1] * right[2] - axis[2] * right[1], axis[2] * right[0] - axis[0] * right[2], axis[0] * right[1] - axis[1] * right[0]];
        CamPose {
            position,
            axis,
            right: [0, 1, 2].map(|a| cr * right[a] + sr * down[a]),
            down: [0, 1, 2].map(|a| -sr * right[a] + cr * down[a]),
        }
    }

    /// C1 test 3: on synthetic views (cameras tilted up to straight up, some
    /// rolled, so an upward corner ray is the highest; depths out to
    /// `MAX_DEPTH_M`, some beyond it or missing), at strides 1, 2 and 3, the
    /// top voxel centre of the volume over `volume_z` lies at or above every
    /// band sample, and less than a voxel above the highest. Its extent is
    /// the rule's exactly.
    #[test]
    fn the_top_voxel_centre_is_at_or_above_every_band_sample() {
        let (k, size) = ([213.0, 213.0, 212.0, 120.0], [424u32, 240]);
        let poses = [
            rolled([0.0, 0.0, 1.5], 0.3, 40f64.to_radians(), 0.0),
            rolled([0.5, -0.2, 1.2], -1.0, 60f64.to_radians(), 25f64.to_radians()),
            rolled([-0.3, 0.4, 1.7], 2.0, 89f64.to_radians(), -40f64.to_radians()),
            rolled([0.1, 0.1, 0.9], 0.0, 90f64.to_radians(), 0.0),
        ];
        let noise = hash_noise(1.0);
        let depths: Vec<Vec<u16>> = poses
            .iter()
            .enumerate()
            .map(|(n, _)| {
                (0..size[1])
                    .flat_map(|j| (0..size[0]).map(move |i| (i, j)))
                    .map(|(i, j)| {
                        // The odd images hold 3.000 m everywhere; the others
                        // 0 to 3.2 m, some missing (0) and some beyond `MAX_DEPTH_M`.
                        if n % 2 == 1 {
                            3000
                        } else {
                            ((noise(i + 7 * n as u32, j) + 1.0) * 1600.0) as u16
                        }
                    })
                    .collect()
            })
            .collect();
        let views: Vec<(DepthView, f32)> = poses.iter().zip(&depths).map(|(p, d)| (view(*p, k, size, d), 0.0)).collect();
        for stride in [1u32, 2, 3] {
            let (lo, hi) = band_sample_range(&views, stride);
            assert!(hi > 4.0, "stride {stride}: {hi}");
            let z = volume_z(&views, stride);
            assert_eq!(z[1].to_bits(), Z_RANGE_M[1].max(hi + VOXEL_M / 2.0).to_bits(), "stride {stride}");
            assert_eq!(z[0].to_bits(), Z_RANGE_M[0].to_bits(), "stride {stride}: the lowest sample {lo}");
            let t = Tsdf::new([-1.0, -1.0, z[0]], [1.0, 1.0, z[1]], VOXEL_M, TRUNC_M);
            let top = t.centre([0, 0, t.n[2] - 1])[2];
            assert!(top >= hi && top < hi + VOXEL_M, "stride {stride}: top voxel centre {top}, highest sample {hi}");
        }
        // View 1 (60° up, rolled 25°) has an upward corner ray that climbs
        // faster than its top edge's centre ray (z per metre of depth), so at
        // the same depth it reaches higher. Its 3 m image has its highest
        // samples at that corner.
        let (v, _) = views[1];
        let ray_z = |i: u32, j: u32| {
            let (xn, yn) = ((i as f64 + 0.5 - v.cx) / v.fx, (j as f64 + 0.5 - v.cy) / v.fy);
            xn * v.pose.right[2] + yn * v.pose.down[2] + v.pose.axis[2]
        };
        assert!(ray_z(0, 0).max(ray_z(size[0] - 1, 0)) > ray_z(size[0] / 2, 0) + 0.1);
        assert!(v.depth_mm.iter().all(|&d| d == 3000));
    }

    /// C1 test 4: with every band sample at or below 2.685 m (the old top
    /// voxel centre) and the floor at z = 0, the extent is `Z_RANGE_M` bit
    /// for bit; a band sample at 2.685 m exactly is the edge. Above it, at
    /// 2.69 m, the top moves up.
    #[test]
    fn below_the_old_top_with_the_floor_at_zero_the_extent_is_z_range() {
        let frames = corner_frames();
        let mut views: Vec<(DepthView, f32)> = frames.iter().map(|(p, d)| (view(*p, K, SIZE, d), 0.0)).collect();
        let (lo, hi) = band_sample_range(&views, 1);
        assert!(lo > -0.1 && lo < 0.0 && hi < 2.685, "{lo} {hi}");
        for stride in [1u32, 3] {
            assert_eq!(volume_z(&views, stride).map(f64::to_bits), Z_RANGE_M.map(f64::to_bits));
        }
        // One level row at a camera height of exactly 2.685 m (its pixels'
        // rays are horizontal, so every sample is at 2.685 m).
        let row = vec![2000u16; 16];
        let level = |z: f64| DepthView { width: 16, height: 1, fx: 20.0, fy: 20.0, cx: 8.0, cy: 0.5, depth_mm: &row, pose: along_x([0.0, 0.0, z]), max_depth_m: MAX_DEPTH_M };
        views.push((level(2.685), 1.0));
        assert_eq!(band_sample_range(&views, 1).1, 2.685);
        assert_eq!(volume_z(&views, 1).map(f64::to_bits), Z_RANGE_M.map(f64::to_bits));
        views.pop();
        views.push((level(2.69), 1.0));
        let z = volume_z(&views, 1);
        assert_eq!(z[0].to_bits(), Z_RANGE_M[0].to_bits());
        assert_eq!(z[1].to_bits(), (2.69 + VOXEL_M / 2.0).to_bits());
        // No view at all: `Z_RANGE_M`.
        assert_eq!(volume_z(&[], 1).map(f64::to_bits), Z_RANGE_M.map(f64::to_bits));
    }

    /// C1 test 5: a floor below `Z_RANGE_M`[0] (here 0.30 m and 0.80 m
    /// below the map's floor, seen by a camera looking down) extends the
    /// volume's bottom by whole 16-voxel blocks, the fewest that hold the
    /// lowest band sample half a voxel up, and leaves every voxel of the
    /// old volume as it was, bit for bit, `BLOCK` layers per block higher in
    /// the index.
    #[test]
    fn a_floor_below_the_range_extends_the_bottom_by_whole_blocks() {
        let block = BLOCK as f64 * VOXEL_M;
        for (floor, blocks) in [(-0.3, 1usize), (-0.8, 2)] {
            let sunken = move |o: [f64; 3], r: [f64; 3]| corner([o[0], o[1], o[2] - floor], r);
            let frames: Vec<(CamPose, Vec<u16>)> = [(0.0, 0.2, 0.15), (0.1, 0.0, -0.2)]
                .into_iter()
                .map(|(x, y, th)| {
                    let pose = mounted_camera(crate::geom::Se2::new(x, y, th), [0.17, 0.0, 0.5], (-30f64).to_radians());
                    (pose, render(pose, K, SIZE, sunken, hash_noise(0.02)))
                })
                .collect();
            let views: Vec<(DepthView, f32)> = frames.iter().enumerate().map(|(n, (p, d))| (view(*p, K, SIZE, d), n as f32)).collect();
            let (lo, _) = band_sample_range(&views, 1);
            assert!(lo < floor && lo > floor - 0.2, "{lo}");
            let z = volume_z(&views, 1);
            assert_eq!(z[1].to_bits(), Z_RANGE_M[1].to_bits());
            assert_eq!(z[0].to_bits(), (Z_RANGE_M[0] - blocks as f64 * block).to_bits(), "floor {floor}: {z:?}");
            // The fewest whole blocks: one fewer would not hold the lowest sample.
            assert!(z[0] <= lo - VOXEL_M / 2.0 && z[0] + block > lo - VOXEL_M / 2.0);
            let xy = [-0.5, -2.0, 3.0, 2.0];
            let (old, new) = (old_volume(xy, &views), fuse_views(xy, &views));
            let shift = blocks * BLOCK;
            assert_eq!(new.n, [old.n[0], old.n[1], old.n[2] + shift]);
            assert_eq!(new.origin[..2], old.origin[..2]);
            for kk in 0..old.n[2] {
                for j in 0..old.n[1] {
                    for i in 0..old.n[0] {
                        let (a, b) = (old.index(i, j, kk), new.index(i, j, kk + shift));
                        assert!(
                            old.d[a].to_bits() == new.d[b].to_bits() && old.w[a].to_bits() == new.w[b].to_bits() && old.first_seen_s[a].to_bits() == new.first_seen_s[b].to_bits(),
                            "floor {floor}: voxel ({i}, {j}, {kk}) changed: d {} -> {}, w {} -> {}",
                            old.d[a],
                            new.d[b],
                            old.w[a],
                            new.w[b]
                        );
                    }
                }
            }
            // The sunken floor is in the volume now, and meshed.
            let m = crate::mesh::marching_cubes(&new, 1.0);
            assert!(m.positions.iter().filter(|p| (p[2] as f64 - floor).abs() < 0.02).count() > 1_000, "floor {floor}");
            assert!(crate::mesh::marching_cubes(&old, 1.0).positions.iter().all(|p| (p[2] as f64 - floor).abs() >= 0.02), "floor {floor}");
        }
    }

    #[test]
    fn a_kept_pixel_covers_the_coordinates_nearest_it() {
        // Stride 1: the pixel the coordinate falls in.
        assert_eq!(kept_pixel(0.0, 1, 4), Some(0));
        assert_eq!(kept_pixel(3.999, 1, 4), Some(3));
        assert_eq!(kept_pixel(4.0, 1, 4), None);
        assert_eq!(kept_pixel(-0.001, 1, 4), None);
        // Stride 3 over 10 pixels: 0, 3, 6, 9 kept, centres 0.5, 3.5, 6.5, 9.5.
        assert_eq!(kept_pixel(1.99, 3, 10), Some(0));
        assert_eq!(kept_pixel(2.0, 3, 10), Some(3));
        assert_eq!(kept_pixel(9.99, 3, 10), Some(9));
        // Over 12 pixels the last kept is 9: coordinates past 11 have none within 1.5.
        assert_eq!(kept_pixel(11.5, 3, 12), None);
        for s in 1..5u32 {
            for q in 0..400 {
                let u = q as f64 * 0.025;
                if let Some(i) = kept_pixel(u, s, 10) {
                    assert!(i % s == 0 && (u - (i as f64 + 0.5)).abs() <= s as f64 / 2.0 + 1e-12, "u {u} s {s} -> {i}");
                }
            }
        }
    }

    #[test]
    fn kept_reach_is_where_kept_pixel_stops() {
        for s in 1..6u32 {
            for n in 1..40u32 {
                let r = kept_reach(s, n);
                assert!(kept_pixel(r - 1e-9, s, n).is_some(), "s {s} n {n} reach {r}");
                assert!(kept_pixel(r, s, n).is_none(), "s {s} n {n} reach {r}");
            }
        }
    }

    /// The robot's D435 as N-39 reads it (vigil-optics lens.rs:117-124,
    /// vigil-hw design.rs): 424 × 240, f 220.48 px, 0.275 m up, tilted 12°.
    const D435_K: [f64; 4] = [220.48, 220.48, 212.0, 120.0];

    fn d435_at_origin() -> CamPose {
        mounted_camera(crate::geom::Se2::new(0.0, 0.0, 0.0), [0.0, 0.0, 0.275], 12f64.to_radians())
    }

    /// A wall x = `x_w` across the camera's view: the depth along the axis
    /// of each pixel ray's hit.
    fn wall_at(x_w: f64) -> impl Fn([f64; 3], [f64; 3]) -> Option<f64> {
        move |o, r| (r[0] > 1e-9).then(|| (x_w - o[0]) / r[0])
    }

    /// What the view fused over (x, y): the centre height of the highest
    /// band voxel (seen, d < 1) in the voxel column holding (x, y).
    fn highest_band_voxel(t: &Tsdf, x: f64, y: f64) -> Option<f64> {
        let [i, j, _] = t.voxel_of([x, y, 0.0])?;
        (0..t.n[2]).rev().find(|&k| t.w[t.index(i, j, k)] > 0.0 && t.d[t.index(i, j, k)] < 1.0).map(|k| t.centre([i, j, k])[2])
    }

    /// The pre-N-39 reading: the camera height plus the horizontal distance
    /// times the tangent of the image top edge's elevation, for views within
    /// `MAX_DEPTH_M` horizontally.
    fn old_visible_ceiling(pose: CamPose, fy: f64, height: u32, q: [f64; 2]) -> Option<f64> {
        let d = (q[0] - pose.position[0]).hypot(q[1] - pose.position[1]);
        let top = pose.axis[2].asin() + ((height as f64 / 2.0) / fy).atan();
        (d <= MAX_DEPTH_M).then(|| pose.position[2] + d * top.tan())
    }

    /// Fuse one D435 image of the wall at `x_w` and compare, over q, the
    /// visible height with what the image fused there.
    fn wall_seen_from_the_d435(x_w: f64, q: [f64; 2]) -> (Option<f64>, Option<f64>) {
        let pose = d435_at_origin();
        let depth = render(pose, D435_K, SIZE, wall_at(x_w), |_, _| 0.0);
        let mut t = Tsdf::new([-0.2, -2.6, Z_RANGE_M[0]], [x_w + 0.3, 2.6, Z_RANGE_M[1]], VOXEL_M, TRUNC_M);
        t.integrate(&view(pose, D435_K, SIZE, &depth), 1, 0.0);
        (t.visible_ceiling(|_| q), highest_band_voxel(&t, q[0], q[1]))
    }

    /// N-39, between 2.6 and 3.0 m out: straight ahead at 2.8 m, the image's
    /// top edge is beyond the 3.0 m depth limit along the axis, so the view
    /// fuses only up to 0.275 + (3.0 − 2.8 cos 12°) / sin 12° = 1.531 m
    /// there. The old reading said 2.67 m.
    #[test]
    fn the_visible_height_stops_at_the_depth_limit_between_2_6_and_3_0_m_out() {
        let q = [2.8, 0.0];
        let (seen, fused) = wall_seen_from_the_d435(2.8, q);
        let (seen, fused) = (seen.expect("seen"), fused.expect("fused"));
        let (s12, c12) = 12f64.to_radians().sin_cos();
        assert!((seen - (0.275 + (MAX_DEPTH_M - 2.8 * c12) / s12)).abs() < 1e-9, "{seen}");
        // The highest band voxel's centre lies within a voxel below it.
        assert!(fused <= seen + 0.02 && fused > seen - VOXEL_M - 0.02, "seen {seen} fused {fused}");
        let old = old_visible_ceiling(d435_at_origin(), D435_K[1], SIZE[1], q).unwrap();
        assert!(old > 2.6 && old - fused > 1.0, "old {old} fused {fused}");
    }

    /// N-39, between 3.0 and 3.88 m out: a point 3.4 m away horizontally,
    /// 2.6 m ahead and 2.19 m aside, is in the image, nearer than 3.0 m
    /// along the axis up to 0.275 + (3.0 − 2.6 cos 12°) / sin 12° = 2.472 m.
    /// The old reading skipped the view (over 3.0 m horizontally).
    #[test]
    fn the_visible_height_counts_views_between_3_0_and_3_88_m_out() {
        let q = [2.6, 2.6f64.mul_add(-2.6, 3.4 * 3.4).sqrt()];
        assert!((q[0].hypot(q[1]) - 3.4).abs() < 1e-12);
        let (seen, fused) = wall_seen_from_the_d435(2.6, q);
        let (seen, fused) = (seen.expect("seen"), fused.expect("fused"));
        let (s12, c12) = 12f64.to_radians().sin_cos();
        assert!((seen - (0.275 + (MAX_DEPTH_M - 2.6 * c12) / s12)).abs() < 1e-9, "{seen}");
        assert!(fused <= seen + 0.02 && fused > seen - VOXEL_M - 0.02, "seen {seen} fused {fused}");
        assert_eq!(old_visible_ceiling(d435_at_origin(), D435_K[1], SIZE[1], q), None);
    }

    /// Where the view fuses no height at all, there is no visible height:
    /// behind the camera, outside the image's sides, and straight ahead
    /// beyond the depth limit (3.5 m: the bottom edge there is above where
    /// the depth limit cuts).
    #[test]
    fn no_visible_height_where_the_view_fuses_nothing() {
        let f = FusedView {
            pose: d435_at_origin(),
            width: SIZE[0],
            height: SIZE[1],
            fx: D435_K[0],
            fy: D435_K[1],
            cx: D435_K[2],
            cy: D435_K[3],
            max_depth_m: MAX_DEPTH_M,
            stride: 1,
        };
        assert_eq!(f.highest_fused([-1.0, 0.0]), None);
        assert_eq!(f.highest_fused([1.0, 2.0]), None);
        assert_eq!(f.highest_fused([3.5, 0.0]), None);
        assert!(f.highest_fused([1.5, 0.0]).is_some());
    }
}
