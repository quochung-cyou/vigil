//! The robot's localisation in the loop (simulation side). Every physics
//! step the wheel encoders (vigil-sim wheels.rs) report the travel the body
//! really made, with slip, to the robot node on the product bus; the node
//! localises on that and on the LiDAR scans it already receives
//! (vigil-mapping::localize) and drives on its own estimate. The estimate
//! that comes back is compared with the true pose here, for scoring only:
//! nothing of the truth goes back to the product.

use crate::product::link;
use crate::robot_body::RobotBody;
use crate::site_frame::SiteFrame;
use vigil_sim::wheels::WheelEncoders;
use vigil_nodes::bus::ProductBus;
use vigil_nodes::msg::{OdometryMsg, PoseEstimateMsg, RobotRep, RobotReq};

/// Localisation error over a run (robot estimate vs true pose).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalisationSummary {
    pub steps: usize,
    /// Position error RMSE and maximum, metres; heading RMSE, degrees.
    pub rmse_m: f64,
    pub max_m: f64,
    pub heading_rmse_deg: f64,
    /// Same, while the base was moving (> 2 cm/s or 0.05 rad/s).
    pub moving_steps: usize,
    pub moving_rmse_m: f64,
    pub scans_matched: u32,
    pub scans_odometry_only: u32,
    pub relocalisations: u32,
    /// Every stretch of at least `PARKED_MIN_S` with the base still, once the
    /// robot has localised on a scan: where it stood and how its estimate sat
    /// there (a bias is a mean offset, noise is the spread around it).
    pub parked: Vec<ParkedStretch>,
}

/// Shortest still stretch reported as parked, s [D: a pause at a door is not parking].
pub const PARKED_MIN_S: f32 = 5.0;

/// The robot standing still, and its estimate's error over that time.
#[derive(Clone, Debug, Default, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct ParkedStretch {
    pub t0: f32,
    pub t1: f32,
    /// True pose: x, y (m), yaw (rad).
    pub pose: [f32; 3],
    pub steps: usize,
    /// Mean estimate − truth: x, y (m, world frame), heading (degrees).
    pub mean_error: [f64; 3],
    /// RMS distance of the position error from its mean, m.
    pub spread_m: f64,
    /// Scans matched while parked.
    pub scans_matched: u32,
}

#[derive(Default)]
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct ParkedSum {
    t0: f32,
    t1: f32,
    pose: [f32; 3],
    n: usize,
    sum: [f64; 3],
    sum2: f64,
    matched0: u32,
    matched1: u32,
}

impl ParkedSum {
    fn finish(&self) -> ParkedStretch {
        let n = self.n.max(1) as f64;
        let mean = [self.sum[0] / n, self.sum[1] / n, self.sum[2] / n];
        let var = (self.sum2 / n - mean[0] * mean[0] - mean[1] * mean[1]).max(0.0);
        ParkedStretch {
            t0: self.t0,
            t1: self.t1,
            pose: self.pose,
            steps: self.n,
            mean_error: [mean[0], mean[1], mean[2].to_degrees()],
            spread_m: var.sqrt(),
            scans_matched: self.matched1 - self.matched0,
        }
    }
}

pub struct LocalisationLink {
    encoders: WheelEncoders,
    pub last: Option<PoseEstimateMsg>,
    sum2: f64,
    sum2_heading: f64,
    max: f64,
    n: usize,
    moving_sum2: f64,
    moving_n: usize,
    parked: Vec<ParkedStretch>,
    parking: Option<ParkedSum>,
}

/// Everything a `LocalisationLink` has become, for the simulator's checkpoint.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct LocalisationState {
    encoders: vigil_sim::rng_state::RngState,
    last: Option<PoseEstimateMsg>,
    sum2: f64,
    sum2_heading: f64,
    max: f64,
    n: usize,
    moving_sum2: f64,
    moving_n: usize,
    parked: Vec<ParkedStretch>,
    parking: Option<ParkedSum>,
}

impl LocalisationLink {
    pub fn state(&self) -> LocalisationState {
        let LocalisationLink { encoders, last, sum2, sum2_heading, max, n, moving_sum2, moving_n, parked, parking } = self;
        LocalisationState {
            encoders: encoders.state(),
            last: last.clone(),
            sum2: *sum2,
            sum2_heading: *sum2_heading,
            max: *max,
            n: *n,
            moving_sum2: *moving_sum2,
            moving_n: *moving_n,
            parked: parked.clone(),
            parking: parking.clone(),
        }
    }

    /// Continue from `s` (`state` of a link built as this one was).
    pub fn set_state(&mut self, s: LocalisationState) {
        let LocalisationState { encoders, last, sum2, sum2_heading, max, n, moving_sum2, moving_n, parked, parking } = s;
        self.encoders.set_state(encoders);
        self.last = last;
        self.sum2 = sum2;
        self.sum2_heading = sum2_heading;
        self.max = max;
        self.n = n;
        self.moving_sum2 = moving_sum2;
        self.moving_n = moving_n;
        self.parked = parked;
        self.parking = parking;
    }

    pub fn new(seed: u64) -> Self {
        LocalisationLink {
            encoders: WheelEncoders::new(seed),
            last: None,
            sum2: 0.0,
            sum2_heading: 0.0,
            max: 0.0,
            n: 0,
            moving_sum2: 0.0,
            moving_n: 0,
            parked: Vec::new(),
            parking: None,
        }
    }

    fn close_parking(&mut self) {
        if let Some(p) = self.parking.take() {
            if p.t1 - p.t0 >= PARKED_MIN_S {
                self.parked.push(p.finish());
            }
        }
    }

    /// After the body moved by one physics step of `dt`. The node's estimate
    /// is in the site frame (`site`); it is scored, and kept as `last`, in the
    /// apartment's frame the body moves in (R5).
    pub fn step(&mut self, bus: &mut dyn ProductBus, t: f32, body: &RobotBody, dt: f32, site: &SiteFrame) {
        let (l, r) = self.encoders.read(body.v as f64, body.omega as f64, dt as f64);
        let req = RobotReq::Odometry(OdometryMsg {
            t,
            left_m: l as f32,
            right_m: r as f32,
        });
        let est = match link(bus.robot(req), "robot odometry").rep {
            RobotRep::Pose(p) => p,
            other => panic!("product bus: robot odometry: {other:?}"),
        };
        let est = PoseEstimateMsg { pose: site.to_apartment_pose(est.pose.into()).into(), ..est };
        let e = ((est.pose.x - body.pose.x).powi(2) + (est.pose.y - body.pose.y).powi(2)).sqrt() as f64;
        let mut dh = (est.pose.yaw - body.pose.yaw) as f64;
        dh = (dh + core::f64::consts::PI).rem_euclid(2.0 * core::f64::consts::PI) - core::f64::consts::PI;
        self.n += 1;
        self.sum2 += e * e;
        self.sum2_heading += dh * dh;
        self.max = self.max.max(e);
        if body.v.abs() > 0.02 || body.omega.abs() > 0.05 {
            self.moving_n += 1;
            self.moving_sum2 += e * e;
            self.close_parking();
        } else if est.scans_matched > 0 {
            let p = self.parking.get_or_insert_with(|| ParkedSum {
                t0: t,
                pose: [body.pose.x, body.pose.y, body.pose.yaw],
                matched0: est.scans_matched,
                ..ParkedSum::default()
            });
            let (ex, ey) = ((est.pose.x - body.pose.x) as f64, (est.pose.y - body.pose.y) as f64);
            p.t1 = t;
            p.n += 1;
            p.sum[0] += ex;
            p.sum[1] += ey;
            p.sum[2] += dh;
            p.sum2 += ex * ex + ey * ey;
            p.matched1 = est.scans_matched;
        }
        self.last = Some(est);
    }

    pub fn summary(&self) -> LocalisationSummary {
        let n = self.n.max(1) as f64;
        let last = self.last.unwrap_or(PoseEstimateMsg {
            pose: vigil_nodes::msg::PoseMsg { x: 0.0, y: 0.0, yaw: 0.0 },
            quality: 0.0,
            scans_matched: 0,
            scans_odometry_only: 0,
            relocalisations: 0,
        });
        LocalisationSummary {
            steps: self.n,
            rmse_m: (self.sum2 / n).sqrt(),
            max_m: self.max,
            heading_rmse_deg: (self.sum2_heading / n).sqrt().to_degrees(),
            moving_steps: self.moving_n,
            moving_rmse_m: (self.moving_sum2 / self.moving_n.max(1) as f64).sqrt(),
            scans_matched: last.scans_matched,
            scans_odometry_only: last.scans_odometry_only,
            relocalisations: last.relocalisations,
            parked: {
                let mut all = self.parked.clone();
                if let Some(p) = self.parking.as_ref().filter(|p| p.t1 - p.t0 >= PARKED_MIN_S) {
                    all.push(p.finish());
                }
                all
            },
        }
    }
}
