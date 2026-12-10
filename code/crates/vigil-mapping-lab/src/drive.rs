//! The robot's physical side during mapping (simulation only): the base
//! moving under its velocity commands (vigil-world's body model), bumping
//! into what is really there, its wheel encoders with slip (vigil-sim's
//! wheels, the same model as in the care-home night), and its LiDAR.

use crate::site::{Site, BASE_RADIUS_M, TRUTH_RES_M};
use vigil_mapping::{LaserScan, Se2, WheelOdometry};
use vigil_nav::{Grid, Pose2, VelocityCommand};
use vigil_sim::lidar::{LidarSim, Obstacle, ANGLE_STEP_DEG};
use vigil_world::devices::LIDAR_MOUNT_M;
use vigil_sim::wheels::WheelEncoders;
use vigil_world::robot_body::{BodyLimits, RobotBody};
use vigil_world::robot_sensors::moving_scan;

pub struct RobotSim {
    pub body: RobotBody,
    /// The robot's odometry (product side), in the map frame.
    pub odom: WheelOdometry,
    lidar: LidarSim,
    obstacles: Vec<Obstacle>,
    collision: Grid,
    encoders: WheelEncoders,
    /// Steps where a command was refused because the base would have hit something.
    pub bumps: usize,
    bumping: bool,
    pub bump_events: usize,
    /// World pose [x, y, yaw] at each bump event.
    pub bump_at: Vec<[f32; 3]>,
    dock: Se2,
    /// The true pose when the previous scan ended (the next revolution starts there).
    last_scan_pose: Option<Pose2>,
}

impl RobotSim {
    pub fn new(site: &Site, seed: u64) -> Self {
        let d = site.dock;
        RobotSim {
            body: RobotBody::new(
                Pose2 {
                    x: d.x as f32,
                    y: d.y as f32,
                    yaw: d.th as f32,
                },
                BodyLimits::default(),
            ),
            odom: WheelOdometry::new(Se2::IDENTITY),
            lidar: LidarSim::new(seed),
            obstacles: site.lidar_obstacles(),
            collision: site.obstacle_grid(TRUTH_RES_M).inflated(BASE_RADIUS_M),
            encoders: WheelEncoders::new(seed ^ 0x5eed_0d0),
            bumps: 0,
            bumping: false,
            bump_events: 0,
            bump_at: Vec::new(),
            dock: d,
            last_scan_pose: None,
        }
    }

    /// True pose in the world frame.
    pub fn world_pose(&self) -> Se2 {
        Se2::new(self.body.pose.x as f64, self.body.pose.y as f64, self.body.pose.yaw as f64)
    }

    /// True pose in the map frame (the dock at the start is the origin).
    pub fn true_map_pose(&self) -> Se2 {
        self.dock.between(&self.world_pose())
    }

    /// Advance the body by one control step; the encoders see what the wheels did.
    pub fn step(&mut self, cmd: VelocityCommand, dt: f64) {
        let before = self.body.clone();
        self.body.step(cmd, self.body.neck_m, self.body.head_pitch, dt as f32);
        if !self.collision.free_at([self.body.pose.x, self.body.pose.y]) {
            // The bumper stops the base where it was.
            self.body = before;
            self.body.v = 0.0;
            self.body.omega = 0.0;
            self.bumps += 1;
            if !self.bumping {
                self.bump_events += 1;
                self.bump_at.push([self.body.pose.x, self.body.pose.y, self.body.pose.yaw]);
            }
            self.bumping = true;
            self.odom.update(0.0, 0.0);
            return;
        }
        self.bumping = false;
        let (l, r) = self.encoders.read(self.body.v as f64, self.body.omega as f64, dt);
        self.odom.update(l, r);
    }

    /// One LiDAR revolution, the one that ends now: cast as the care-home
    /// World casts it (vigil_world::robot_sensors::moving_scan), each ray
    /// from the true pose at its own instant while the base moved since the
    /// previous scan; then the driver's self-mask, as on the robot.
    pub fn scan(&mut self) -> LaserScan {
        let to = self.body.pose;
        let from = self.last_scan_pose.unwrap_or(to);
        self.last_scan_pose = Some(to);
        let r = moving_scan(&mut self.lidar, from, to, LIDAR_MOUNT_M as f64, &self.obstacles);
        LaserScan::from_driver(&r, ANGLE_STEP_DEG as f32)
    }
}
