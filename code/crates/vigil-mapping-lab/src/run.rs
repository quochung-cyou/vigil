//! One onboarding mapping run: the product's mission and SLAM
//! (vigil-mapping) in the loop with the simulated robot (drive.rs).
//!
//! Rates: control 20 Hz, LiDAR 10 Hz (the C1's typical scan rate). The D435
//! frame of the moment is kept each time SLAM makes a keyframe and fused into
//! the 3D model once the pose graph is final (vigil_mapping::tsdf).

use crate::depth::DepthSim;
use crate::drive::RobotSim;
use crate::site::Site;
use vigil_mapping::explore::MissionEvent;
use vigil_mapping::tsdf::{fuse_at_keyframes, KeyframeDepth, Tsdf};
use vigil_mapping::{ExploreConfig, MappingMission, Outcome, Se2, Slam, SlamConfig};

pub const CONTROL_DT_S: f64 = 0.05;

/// The map's mesh keeps only voxels the depth camera saw in at least this
/// many frames [D: three frames, so one frame's stereo noise does not make
/// surface]. A weight is a count of frames: vigil-mapping's
/// `Tsdf::integrate` updates each voxel at most once per frame, with weight
/// 1 (tsdf.rs tests `one_frame_weighs_one_on_every_voxel_it_updates`,
/// `three_frames_weigh_three`), and `marching_cubes` meshes a cube only if
/// all eight corners reach this. The published 6 cm mesh is cut from
/// `Tsdf::downsampled`, whose weight is the most frames any of its eight
/// voxels was fused from, so the threshold counts frames there too
/// (tests/tsdf_fusion.rs).
///
/// Since Amendment 12 "saw" includes frames that saw through the voxel,
/// fused as +1 (tsdf.rs module doc). The reason still holds: a meshed cube
/// needs a corner below zero, which takes at least two frames that read a
/// surface near it (mesh.rs module doc), so one frame's stereo noise makes
/// no surface; but two such frames and a third that saw through can.
pub const MESH_MIN_WEIGHT: f32 = 3.0;

/// The occupancy as a binary PGM over its observed cells, north up: white
/// free, black occupied, grey unknown.
pub fn occupancy_pgm(occ: &vigil_mapping::Occupancy) -> Vec<u8> {
    use vigil_mapping::Cell;
    let b = occ.observed_bounds().unwrap_or([0, 0, occ.w, occ.h]);
    let c = occ.crop(b);
    let mut out = format!("P5\n{} {}\n255\n", c.w, c.h).into_bytes();
    for y in (0..c.h).rev() {
        for x in 0..c.w {
            out.push(match c.state((x, y)) {
                Cell::Free => 255,
                Cell::Occupied => 0,
                Cell::Unknown => 160,
            });
        }
    }
    out
}
pub const SCANS_PER_CONTROL: usize = 2;

pub struct MappingRun {
    pub site: Site,
    pub seed: u64,
    pub slam: Slam,
    pub events: Vec<MissionEvent>,
    pub outcome: Option<Outcome>,
    pub goals: usize,
    /// (t, true pose in the map frame) at every scan.
    pub truth: Vec<(f64, Se2)>,
    /// (t, the robot's own estimate at that moment, before later corrections).
    pub online: Vec<(f64, Se2)>,
    /// (t, odometry-only pose).
    pub odometry: Vec<(f64, Se2)>,
    pub duration_s: f64,
    pub distance_m: f64,
    pub bump_events: usize,
    /// World pose [x, y, yaw] at each bump.
    pub bump_at: Vec<[f32; 3]>,
    pub finished_on_dock: bool,
    /// The D435 frames fused (one per keyframe) and the fused volume.
    pub depth_frames: usize,
    pub tsdf: Option<Tsdf>,
    /// Per keyframe, the depth points of surface first seen by its frame
    /// (one per `DEPTH_VOXEL_M` voxel), map frame, for the replay.
    pub depth_batches: Vec<Vec<[f32; 3]>>,
}


/// Keep the D435 frame of the moment if SLAM just made a keyframe.
fn keep_depth(slam: &Slam, depth: &mut DepthSim, robot: &RobotSim, t: f64, frames: &mut Vec<KeyframeDepth>) {
    let k = slam.keyframes.len();
    if k == 0 || frames.last().is_some_and(|f| f.keyframe + 1 >= k) {
        return;
    }
    let c = depth.capture(t as f32, robot.world_pose());
    frames.push(KeyframeDepth {
        keyframe: k - 1,
        t: c.t,
        width: c.width,
        height: c.height,
        fx: c.fx,
        fy: c.fy,
        cx: c.cx,
        cy: c.cy,
        depth_mm: c.depth_mm,
    });
}

pub fn run_mapping(site: Site, seed: u64, slam_cfg: SlamConfig, explore_cfg: ExploreConfig) -> MappingRun {
    let mut robot = RobotSim::new(&site, seed);
    // The D435 noise seed: the run seed, offset so it differs from the LiDAR and wheels [D].
    let mut depth = DepthSim::new(&site, seed.wrapping_add(0xD435));
    let mut frames: Vec<KeyframeDepth> = Vec::new();
    let mut slam = Slam::new(slam_cfg);
    let budget = explore_cfg.time_budget_s;
    let mut mission = MappingMission::new(explore_cfg, 0.0);
    let mut truth = Vec::new();
    let mut online = Vec::new();
    let mut odometry = Vec::new();
    let mut t = 0.0;
    let scan = robot.scan();
    mission.observe_scan(scan.points());
    let p = slam.process(t, robot.odom.pose, &scan);
    keep_depth(&slam, &mut depth, &robot, t, &mut frames);
    truth.push((t, robot.true_map_pose()));
    online.push((t, p));
    odometry.push((t, robot.odom.pose));
    let mut step = 0usize;
    // Hard stop well past the mission's own budget (a stuck return home).
    while !mission.done() && t < budget + 600.0 {
        let pose = slam.predict(robot.odom.pose);
        let cmd = mission.command(t, CONTROL_DT_S, &slam.occupancy, &pose);
        robot.step(cmd, CONTROL_DT_S);
        t += CONTROL_DT_S;
        step += 1;
        if step % 1200 == 0 {
            eprintln!(
                "progress: {t:.0} s, {} goals, {} keyframes, {} loop closures, {} bumps",
                mission.goals.len(),
                slam.keyframes.len(),
                slam.loops.len(),
                robot.bump_events
            );
        }
        if step % SCANS_PER_CONTROL == 0 {
            let scan = robot.scan();
            mission.observe_scan(scan.points());
            let p = slam.process(t, robot.odom.pose, &scan);
            keep_depth(&slam, &mut depth, &robot, t, &mut frames);
            truth.push((t, robot.true_map_pose()));
            online.push((t, p));
            odometry.push((t, robot.odom.pose));
        }
    }
    slam.finish();
    let finished_on_dock = mission.done() && robot.true_map_pose().dist(&Se2::IDENTITY) < 0.15;
    // The product's own mount of the camera (URDF position and tilt).
    let mount = vigil_robot::depth::DepthMount::default();
    let mount_xyz = mount.position.map(|v| v as f64);
    // The 3D model over the mapped floor (and a margin for the walls).
    let tsdf = slam.occupancy.observed_bounds().map(|b| {
        let lo = slam.occupancy.centre_of((b[0], b[1]));
        let hi = slam.occupancy.centre_of((b[2] - 1, b[3] - 1));
        fuse_at_keyframes(&slam.keyframes, &frames, mount_xyz, mount.tilt_rad as f64, [lo[0] - 0.3, lo[1] - 0.3, hi[0] + 0.3, hi[1] + 0.3])
    });
    let depth_batches = vigil_mapping::replay::depth_batches(&slam.keyframes, &frames, mount_xyz, mount.tilt_rad as f64);
    MappingRun {
        site,
        seed,
        events: mission.events.clone(),
        outcome: mission.outcome.clone(),
        goals: mission.goals.len(),
        truth,
        online,
        odometry,
        duration_s: t,
        distance_m: robot.odom.distance_m,
        bump_events: robot.bump_events,
        bump_at: robot.bump_at.clone(),
        finished_on_dock,
        depth_frames: frames.len(),
        tsdf,
        depth_batches,
        slam,
    }
}
