//! The depth fusion (vigil-mapping tsdf.rs) against the map run's mesh
//! threshold (run.rs `MESH_MIN_WEIGHT`), and what fusing the product's
//! frames costs.

use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use rand_distr::{Distribution, Normal};
use std::time::Instant;
use vigil_mapping::mesh::marching_cubes;
use vigil_mapping::tsdf::{mounted_camera, CamPose, DepthView, Tsdf, MAX_DEPTH_M, TRUNC_M, VOXEL_M, Z_RANGE_M};
use vigil_mapping::Se2;
use vigil_mapping_lab::depth::DepthSim;
use vigil_mapping_lab::run::MESH_MIN_WEIGHT;
use vigil_mapping_lab::site::{Site, BASE_RADIUS_M, TRUTH_RES_M};

/// The D435's depth noise at depth z in the product's 424 × 240 mode, as
/// tsdf.rs `MAX_DEPTH_M` states it: σz = z²·σd/(f·B), f ≈ 223 px, B 50 mm,
/// σd 0.08 px (ROBOT-SENSORS' datasheet values).
fn sigma_m(z: f64) -> f64 {
    z * z * 0.08 / (223.0 * 0.050)
}

const SIZE: [u32; 2] = [424, 240];
const K: [f64; 4] = [223.0, 223.0, 212.0, 120.0];
/// A level camera 1 m up looking along +x at a wall at x = 2.
const WALL_X_M: f64 = 2.0;

fn camera() -> CamPose {
    CamPose { position: [0.0, 0.0, 1.0], axis: [1.0, 0.0, 0.0], right: [0.0, -1.0, 0.0], down: [0.0, 0.0, -1.0] }
}

/// One frame of a wall at x = `x_m`, every pixel with its own D435 noise.
fn noisy_wall_at(x_m: f64, seed: u64) -> Vec<u16> {
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let noise = Normal::new(0.0, sigma_m(x_m)).expect("a normal");
    // A level camera's depth to a plane facing it is the plane's distance, at every pixel.
    (0..SIZE[0] * SIZE[1]).map(|_| ((x_m + noise.sample(&mut rng)) * 1000.0).round() as u16).collect()
}

fn noisy_wall(seed: u64) -> Vec<u16> {
    noisy_wall_at(WALL_X_M, seed)
}

fn view(depth: &[u16]) -> DepthView<'_> {
    DepthView { width: SIZE[0], height: SIZE[1], fx: K[0], fy: K[1], cx: K[2], cy: K[3], depth_mm: depth, pose: camera(), max_depth_m: MAX_DEPTH_M }
}

/// One frame's stereo noise makes no surface at the map's threshold, at the
/// fused 3 cm or the published 6 cm (`downsampled`): every voxel it fused
/// weighs 1. Two frames make none either; the third makes one at both,
/// near the wall: each voxel holds three frames' pixels, so its noise is
/// σ/√3, and the median vertex is within that.
#[test]
fn a_noisy_wall_seen_by_one_frame_makes_no_mesh() {
    let mut t = Tsdf::new([-0.5, -2.0, Z_RANGE_M[0]], [3.0, 2.0, Z_RANGE_M[1]], VOXEL_M, TRUNC_M);
    let first = noisy_wall(1);
    assert!(t.integrate(&view(&first), 1, 0.0) > 100_000);
    assert!(!marching_cubes(&t, 1.0).triangles.is_empty(), "the frame alone makes surface at weight 1");
    let made = |t: &Tsdf| marching_cubes(t, MESH_MIN_WEIGHT).triangles.len();
    assert_eq!(made(&t), 0, "one frame's noise made surface");
    assert_eq!(made(&t.downsampled()), 0, "one frame's noise made the published surface");
    assert!(t.w.iter().all(|&w| w <= 1.0));
    t.integrate(&view(&noisy_wall(2)), 1, 1.0);
    assert_eq!((made(&t), made(&t.downsampled())), (0, 0), "two frames made surface");
    t.integrate(&view(&noisy_wall(3)), 1, 2.0);
    let m = marching_cubes(&t, MESH_MIN_WEIGHT);
    assert!(!m.triangles.is_empty());
    let mut off: Vec<f64> = m.positions.iter().map(|p| (p[0] as f64 - WALL_X_M).abs()).collect();
    off.sort_by(|a, b| a.total_cmp(b));
    let median = off[off.len() / 2];
    assert!(median < sigma_m(WALL_X_M) / 3f64.sqrt(), "median {median} m");
    assert!(made(&t.downsampled()) > 0, "three frames made no published surface");
}

/// This thread's CPU time so far, seconds: utime + stime, fields 14 and 15
/// of Linux's /proc/[pid]/task/[tid]/stat (proc(5)), in clock ticks of
/// 1/100 s (USER_HZ). None off Linux. On a loaded host the wall clock
/// counts time spent waiting for a core; this does not.
fn thread_cpu_s() -> Option<f64> {
    let s = std::fs::read_to_string("/proc/thread-self/stat").ok()?;
    let f: Vec<&str> = s[s.rfind(')')? + 1..].split_whitespace().collect();
    // After the command name: field 3 (state) is f[0], so 14 and 15 are f[11] and f[12].
    Some((f.get(11)?.parse::<f64>().ok()? + f.get(12)?.parse::<f64>().ok()?) / 100.0)
}

/// What fusing one of the product's frames costs: 424 × 240 frames from
/// the simulator's D435 (depth.rs) in the night apartment, taken from each
/// room's centre (where the robot's base fits) at eight headings, fused at
/// the robot's true map pose through the product's mount into a volume
/// over the apartment's rooms plus run.rs's 0.3 m margin, as
/// `fuse_at_keyframes` bounds it. Prints the time per frame and what the
/// frames fused. Not run by default (a measurement):
///
///   cargo test --release -p vigil-mapping-lab --test tsdf_fusion -- --ignored --nocapture
#[test]
#[ignore]
fn time_to_fuse_a_product_frame() {
    let site = Site::by_name("night").expect("the night site");
    let mut sim = DepthSim::new(&site, 7);
    let mount = vigil_robot::depth::DepthMount::default();
    let (xyz, tilt) = (mount.position.map(|v| v as f64), mount.tilt_rad as f64);
    let d = site.dock;
    let fits = site.obstacle_grid(TRUTH_RES_M).inflated(BASE_RADIUS_M);
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let mut frames = Vec::new();
    for room in site.rooms() {
        let n = room.polygon.len() as f64;
        let c = room.polygon.iter().fold([0.0f64; 2], |s, p| [s[0] + p[0] as f64 / n, s[1] + p[1] as f64 / n]);
        for p in &room.polygon {
            let m = d.inverse().apply([p[0] as f64, p[1] as f64]);
            for a in 0..2 {
                lo[a] = lo[a].min(m[a]);
                hi[a] = hi[a].max(m[a]);
            }
        }
        if !fits.free_at([c[0] as f32, c[1] as f32]) {
            continue;
        }
        for k in 0..8 {
            let world = Se2::new(c[0], c[1], k as f64 * std::f64::consts::FRAC_PI_4);
            frames.push((d.between(&world), sim.capture(0.0, world)));
        }
    }
    assert!(!frames.is_empty(), "no room centre the base fits at");
    let volume = || Tsdf::new([lo[0] - 0.3, lo[1] - 0.3, Z_RANGE_M[0]], [hi[0] + 0.3, hi[1] + 0.3, Z_RANGE_M[1]], VOXEL_M, TRUNC_M);
    let views: Vec<DepthView> = frames
        .iter()
        .map(|(map_pose, f)| DepthView {
            width: f.width,
            height: f.height,
            fx: f.fx,
            fy: f.fy,
            cx: f.cx,
            cy: f.cy,
            depth_mm: &f.depth_mm,
            pose: mounted_camera(*map_pose, xyz, tilt),
            max_depth_m: MAX_DEPTH_M,
        })
        .collect();
    // What the frames hold and fuse, one pass.
    let mut t = volume();
    let (mut pixels, mut inside, mut updates, mut touched, mut depth_sum) = (0, 0usize, 0usize, 0usize, 0.0);
    for v in &views {
        // The pixels whose surface point lies in the volume (what can be fused at all).
        for j in 0..v.height {
            for i in 0..v.width {
                let z = v.depth_mm[(j * v.width + i) as usize] as f64 / 1000.0;
                if z > 0.0 && z <= MAX_DEPTH_M {
                    let (xn, yn) = ((i as f64 + 0.5 - v.cx) / v.fx, (j as f64 + 0.5 - v.cy) / v.fy);
                    let p = [0, 1, 2].map(|a| v.pose.position[a] + z * (xn * v.pose.right[a] + yn * v.pose.down[a] + v.pose.axis[a]));
                    inside += t.voxel_of(p).is_some() as usize;
                    depth_sum += z;
                }
            }
        }
        let before = t.w.clone();
        pixels += t.integrate(v, 1, 0.0);
        for (a, b) in before.iter().zip(&t.w) {
            updates += (b - a).round() as usize;
            touched += (b != a) as usize;
        }
    }
    let (cpu_ms, wall_ms) = cost(&views, volume);
    let n = views.len() as f64;
    eprintln!(
        "tsdf integrate: {} frames {}x{} into {}x{}x{} voxels, {} passes: {:.1} ms CPU per frame ({:.1} ms wall); per frame {:.0} pixels with depth (mean {:.2} m), {:.0} on a point in the volume, {:.0} voxels updated, {:.0} weight added",
        views.len(),
        views[0].width,
        views[0].height,
        t.n[0],
        t.n[1],
        t.n[2],
        PASSES,
        cpu_ms,
        wall_ms,
        pixels as f64 / n,
        depth_sum / pixels.max(1) as f64,
        inside as f64 / n,
        touched as f64 / n,
        updates as f64 / n
    );
    // The costliest frame for the projective fusion: a wall filling the
    // view at 2.9 m, near `MAX_DEPTH_M` (the most surface, so the most
    // blocks); the ray march's cost is per pixel, so about the same.
    let far: Vec<Vec<u16>> = (0..8).map(|seed| noisy_wall_at(2.9, seed)).collect();
    let views: Vec<DepthView> = far.iter().map(|d| view(d)).collect();
    let (cpu_ms, wall_ms) = cost(&views, || Tsdf::new([-0.5, -3.0, Z_RANGE_M[0]], [3.5, 3.0, Z_RANGE_M[1]], VOXEL_M, TRUNC_M));
    eprintln!("tsdf integrate: a wall filling the view at 2.9 m, {} frames, {PASSES} passes: {cpu_ms:.1} ms CPU per frame ({wall_ms:.1} ms wall)", views.len());
}

const PASSES: usize = 5;

/// What fusing `views` costs per frame, (CPU ms, wall ms): every frame
/// fused into a fresh volume, `PASSES` times over.
fn cost(views: &[DepthView], volume: impl Fn() -> Tsdf) -> (f64, f64) {
    let (mut wall_s, mut cpu_s) = (0.0, 0.0);
    for _ in 0..PASSES {
        let mut t = volume();
        let (start, cpu0) = (Instant::now(), thread_cpu_s());
        for v in views {
            t.integrate(v, 1, 0.0);
        }
        wall_s += start.elapsed().as_secs_f64();
        cpu_s += thread_cpu_s().zip(cpu0).map_or(f64::NAN, |(b, a)| b - a);
    }
    let per = (views.len() * PASSES) as f64 / 1000.0;
    (cpu_s / per, wall_s / per)
}
