//! The robot's cameras in the simulated world, rendered from the same scene
//! as the ceiling camera (vigil-optics `frame_scene`, so the same people,
//! furniture and robot):
//!
//! - the Intel RealSense D435 on the base front (vigil_optics::depth), in
//!   the product's 424 × 240 mode, every `DEPTH_PERIOD_S` while the robot is
//!   out of its dock [D]. A frame is captured on the World's tick count at
//!   every detail level, after the physics step (at full detail from exactly
//!   the state the recording keeps at that tick), and reaches the robot node
//!   at the next control tick, within one control period, as a USB camera's
//!   frame would;
//! - the head camera (Camera Module 3 Wide NoIR, the ceiling node's camera
//!   model) behind its privacy shutter: rendered only while the mission has
//!   the shutter open, lit by what is there at night: the D435's 850 nm
//!   projector (the head has no illuminator of its own) and the moon.
//!
//! Noise seeds come from ids the recording carries (device and sensor id),
//! so any recorded frame renders again, offline, to the very image the
//! product had (`RobotCameras::from_recording`, used by the robot stream
//! tool).

use vigil_contract::{Layout, Recording, RobotMode, RobotSpec, RobotState, SensorKind, SensorSpec, WorldFrame};
use vigil_optics::SceneSource;
use vigil_nodes::bus::ProductBus;
use vigil_nodes::msg::{AlertMsg, CareReq, DepthCheckMsg, DepthMsg};
use vigil_optics::camera::RelIllum;
use vigil_optics::depth::{D435Mode, DepthFrame, D435};
use vigil_optics::illum::{self, Emitter};
use vigil_optics::lens::Lens;
use vigil_optics::outputs::tone_map;
use vigil_optics::render::Settings;
use vigil_optics::rig::{self, Mounts};
use vigil_optics::scene::Scene;
use vigil_optics::sensor::{self, SensorParams};
use vigil_optics::sources::Moon;

use crate::product::link;

/// The product's depth mode (vigil_robot::depth: 424 × 240 native, Min-Z 105 mm).
pub const DEPTH_MODE: D435Mode = D435Mode::LOW;
/// Depth frames for the product, s [D]: 5 Hz, on the recording's 0.1 s grid.
pub const DEPTH_PERIOD_S: f32 = 0.2;
/// Head-camera video for the carer [D]: 1152 × 648 (4 × 4 binning of the
/// IMX708, as the stills), one 30 fps video frame's exposure.
pub const HEAD_SIZE: (u32, u32) = (1152, 648);
pub const HEAD_EXPOSURE_S: f64 = 1.0 / 30.0;
/// Sensor ids (vigil-world `devices::sensors`).
pub const DEPTH_SENSOR_ID: &str = "robot-depth";
pub const HEAD_SENSOR_ID: &str = "robot-head-camera";

/// FNV-1a 64 of `device/sensor`: a robot camera's noise seed.
pub fn sensor_seed(device: &str, sensor: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in device.bytes().chain(std::iter::once(b'/')).chain(sensor.bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// When the robot's sensors deliver, on the World's tick count from tick 0:
/// a LiDAR scan every `scan_every` ticks (the C1 turns at
/// `vigil_robot::lidar::SCAN_RATE_HZ`) and a D435 frame every `depth_every`
/// (`DEPTH_PERIOD_S`).
///
/// The schedule is kept on integers. A rule on the f32 tick time fails over
/// a night: the World's tick `i as f32 * dt` and a multiple of the period
/// read several f32 spacings apart (3.9 ms each at 12 h), past any fixed
/// tolerance; the test below names the ticks where the old 1 ms rule did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SensorTicks {
    pub scan_every: u64,
    pub depth_every: u64,
}

impl SensorTicks {
    /// The schedule for physics step `dt` and recording frame period
    /// `frame_dt`. Refused unless both periods are whole numbers of ticks
    /// and the depth period is a whole number of recording frames: at full
    /// detail every D435 frame's state is a recorded frame, so it renders
    /// again offline from the recording (`RobotCameras::from_recording`).
    pub fn new(dt: f32, frame_dt: f32) -> Result<Self, String> {
        use vigil_core::tick::period_ticks;
        let scan_every = period_ticks(1.0 / vigil_robot::lidar::SCAN_RATE_HZ as f64, dt as f64).map_err(|e| format!("LiDAR scans: {e}"))?;
        let depth_every = period_ticks(DEPTH_PERIOD_S as f64, dt as f64).map_err(|e| format!("D435 frames: {e}"))?;
        let frame_every = period_ticks(frame_dt as f64, dt as f64).map_err(|e| format!("recording frames: {e}"))?;
        if !depth_every.is_multiple_of(frame_every) {
            return Err(format!(
                "D435 frames every {depth_every} ticks do not fall on the recording's frames every {frame_every}"
            ));
        }
        Ok(SensorTicks { scan_every, depth_every })
    }

    /// Does a LiDAR scan complete at `tick`?
    pub fn lidar_due(&self, tick: u64) -> bool {
        tick.is_multiple_of(self.scan_every)
    }

    /// The index of the D435 frame due at `tick`, if one is (frames count from tick 0).
    pub fn depth_index(&self, tick: u64) -> Option<u32> {
        tick.is_multiple_of(self.depth_every).then(|| u32::try_from(tick / self.depth_every).expect("D435 frame index fits u32"))
    }
}

/// The index of the D435 frame recorded at `t`, for a reader that has the
/// recording's times but not its ticks (the robot stream tool). This
/// crosses clocks: `t` is the World's f32 tick time, the grid is the period's
/// multiples, and they are the same frame within
/// `vigil_core::tick::cross_clock_slack_s` (16 ms at 29 h). That slack is far
/// under the 0.1 s to the next recorded frame, so a recorded frame between
/// depth frames is never taken for one.
pub fn depth_index_at(t: f32) -> Option<u32> {
    let (t, period) = (t as f64, DEPTH_PERIOD_S as f64);
    let k = (t / period).round();
    (k >= 0.0 && (t - k * period).abs() <= vigil_core::tick::cross_clock_slack_s(t)).then_some(k as u32)
}

/// The D435 runs while the robot is out of its dock [D] (power, and no
/// projector light in the room while it is parked for the night).
pub fn depth_on(r: &RobotState) -> bool {
    r.mode != RobotMode::Docked
}

/// The head camera's image of one frame.
#[derive(Clone, Debug)]
pub struct HeadCapture {
    pub width: u32,
    pub height: u32,
    /// 8-bit, gamma-encoded as the ceiling camera's output.
    pub pixels: Vec<u8>,
    /// Auto-exposure gain over unity.
    pub gain_x: f64,
}

/// The robot's two cameras over one apartment.
pub struct RobotCameras {
    /// What their scenes are built from (vigil_optics::SceneSource).
    layout: Layout,
    robot: RobotSpec,
    fixed: Scene,
    mounts: Mounts,
    d435: D435,
    head_seed: u64,
}

impl RobotCameras {
    /// The cameras of the robot in an apartment; `sensors` must list its depth camera.
    pub fn new(layout: &Layout, robot: &RobotSpec, sensors: &[SensorSpec]) -> Result<Self, String> {
        let depth = sensors
            .iter()
            .find(|s| s.kind == SensorKind::DepthCamera && s.id == DEPTH_SENSOR_ID)
            .ok_or_else(|| format!("no {DEPTH_SENSOR_ID} among the sensors"))?;
        let head_seed = sensors
            .iter()
            .find(|s| s.id == HEAD_SENSOR_ID)
            .map_or_else(|| sensor_seed(&depth.device, HEAD_SENSOR_ID), |s| sensor_seed(&s.device, &s.id));
        let fixed = vigil_optics::static_scene(&SceneSource::new(layout, robot));
        Ok(RobotCameras {
            d435: D435::new(DEPTH_MODE, sensor_seed(&depth.device, &depth.id)),
            layout: layout.clone(),
            robot: robot.clone(),
            fixed,
            mounts: Mounts::default(),
            head_seed,
        })
    }

    /// The cameras of the robot a recording describes.
    pub fn from_recording(rec: &Recording) -> Result<Self, String> {
        Self::new(&rec.layout, &rec.robot, &rec.sensors)
    }

    pub fn d435(&self) -> &D435 {
        &self.d435
    }

    /// The scene of `frame` as the robot's own cameras see it: everything but
    /// the robot itself. Both look out through windows in its shell (the D435's
    /// optical centre is 3 cm behind the base front, URDF depth_camera_link),
    /// and the robot's body is outside their fields of view: the head camera's
    /// lowest ray in a response (pitch −0.6, 28.5° below its axis) passes ahead
    /// of the base's front edge [D].
    fn scene(&self, frame: &WorldFrame) -> Scene {
        let mut s = vigil_optics::frame_scene(&SceneSource::new(&self.layout, &self.robot), &self.fixed, frame);
        s.objects.retain(|o| o.class != vigil_optics::scene::Class::Robot);
        s
    }

    /// Depth frame `index` (`SensorTicks::depth_index`, or `depth_index_at` for a
    /// recording), captured from `frame`, if the D435 is on then.
    pub fn depth(&self, frame: &WorldFrame, index: u32) -> Option<DepthFrame> {
        if !depth_on(&frame.robot) {
            return None;
        }
        let scene = self.scene(frame);
        let pose = rig::depth_camera_pose(&self.mounts, &frame.robot);
        Some(self.d435.capture(&scene, &pose, index))
    }

    /// The head camera's image of `frame`, if the shutter is open.
    pub fn head(&self, frame: &WorldFrame, index: u32) -> Option<HeadCapture> {
        if !frame.robot.shutter_open {
            return None;
        }
        let scene = self.scene(frame);
        let (w, h) = HEAD_SIZE;
        let cam = rig::head_camera(&self.mounts, &frame.robot, w, h);
        let projector = self.d435.projector(&rig::depth_camera_pose(&self.mounts, &frame.robot));
        let emitters: Vec<&dyn Emitter> = if depth_on(&frame.robot) { vec![&projector] } else { vec![] };
        let mut params = SensorParams::imx708_night();
        params.exposure_s = HEAD_EXPOSURE_S;
        let settings = Settings {
            samples_per_axis: 1,
            rel_illum: RelIllum::Cos4,
        };
        let img = illum::render(&scene, &cam as &dyn Lens, &emitters, Some(Moon::full_moon_south()), &params, &settings);
        let signal: Vec<f32> = img.px.iter().map(|p| p.signal_e).collect();
        let electrons = sensor::noisy_electrons(&params, &signal, img.width, self.head_seed, index);
        // A video-call camera meters the whole frame (the person is close).
        let exp = sensor::digitise(&params, &electrons, &vec![true; signal.len()]);
        Some(HeadCapture {
            width: w,
            height: h,
            pixels: tone_map(&exp.dn, params.full_scale_dn()),
            gain_x: exp.gain_x,
        })
    }
}

/// A depth frame as the D435's driver hands it to the robot node.
pub fn depth_msg(t: f32, f: &DepthFrame) -> DepthMsg {
    let k = f.intrinsics;
    DepthMsg {
        t,
        width: k.width,
        height: k.height,
        fx: k.fx as f32,
        fy: k.fy as f32,
        cx: k.cx as f32,
        cy: k.cy as f32,
        depth_mm: f.depth_mm.clone(),
    }
}

/// One C1 scan that ends now, taken while the robot moved from `from` (the
/// pose when the previous scan ended, i.e. when this rotation began) to
/// `to`: each ray leaves the scanner (`vigil_robot::lidar::mount_xy`, ahead
/// of the base centre) at the pose of its own instant (the core turns
/// clockwise, vigil_robot::lidar::ray_time_fraction). Rays in the neck
/// tube's shadow return the tube (the C1's own range noise).
pub fn moving_scan(
    lidar: &mut vigil_sim::lidar::LidarSim,
    from: vigil_nav::Pose2,
    to: vigil_nav::Pose2,
    height_m: f64,
    obstacles: &[vigil_sim::lidar::Obstacle],
) -> Vec<Option<f32>> {
    use vigil_robot::lidar::{mount_xy, neck_range_m, ray_time_fraction};
    let n = vigil_sim::lidar::rays_per_scan();
    let [mx, my] = mount_xy();
    let dyaw = (to.yaw - from.yaw + std::f32::consts::PI).rem_euclid(2.0 * std::f32::consts::PI) - std::f32::consts::PI;
    let poses: Vec<([f64; 2], f64)> = (0..n)
        .map(|i| {
            let s = ray_time_fraction(i, n);
            let (x, y, yaw) = (from.x + (to.x - from.x) * s, from.y + (to.y - from.y) * s, from.yaw + dyaw * s);
            let (sy, cy) = yaw.sin_cos();
            ([(x + cy * mx - sy * my) as f64, (y + sy * mx + cy * my) as f64], yaw as f64)
        })
        .collect();
    let step = vigil_sim::lidar::ANGLE_STEP_DEG as f32;
    let mut out: Vec<Option<f32>> = lidar
        .scan_from_poses(&poses, height_m, obstacles)
        .into_iter()
        .map(|r| r.map(|m| m as f32))
        .collect();
    for (i, r) in out.iter_mut().enumerate() {
        if let Some(neck) = neck_range_m(i as f32 * step) {
            *r = Some(lidar.noisy(neck as f64) as f32);
        }
    }
    out
}

/// One depth verdict the robot gave on a reported fall, with the simulator's
/// truth at that tick beside it: scoring only, never fed back (as the room
/// node's perception frames carry `truth_state`).
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct DepthVerdictScore {
    pub t: f32,
    /// The verdict: on the floor, upright, or no one at the reported position.
    pub on_floor: Option<bool>,
    pub top_m: f32,
    pub range_m: f32,
    pub frames: u32,
    /// The staff app said a carer was with the resident (vigil-robot `DepthCheck`).
    pub staff_present: bool,
    /// The resident's true state then (OutOfView when not in the apartment).
    pub truth_state: vigil_core::state::PersonState,
    /// The resident truly on the floor then.
    pub truth_on_floor: bool,
}

impl DepthVerdictScore {
    /// Whether the robot gave a verdict: with a carer there, only "on the floor" is one.
    pub fn decisive(&self) -> bool {
        !self.staff_present || self.on_floor == Some(true)
    }

    /// Whether a decisive verdict matches the truth: an on-floor or upright
    /// verdict against where the resident truly was; "no one there" is right
    /// only if the resident was not on the floor. A check that was not
    /// decisive neither agrees nor is wrong.
    pub fn agrees(&self) -> bool {
        self.decisive()
            && match self.on_floor {
                Some(v) => v == self.truth_on_floor,
                None => !self.truth_on_floor,
            }
    }

    /// One line for a run's log.
    pub fn line(&self, apartment: &str) -> String {
        let verdict = match (self.on_floor, self.decisive()) {
            (Some(true), _) => format!("on the floor (top {:.2} m)", self.top_m),
            (_, false) => "staff with the resident: not decisive".into(),
            (Some(false), true) => format!("upright (top {:.2} m)", self.top_m),
            (None, true) => "no one at the reported position".into(),
        };
        let score = match (self.decisive(), self.agrees()) {
            (false, _) => "not scored",
            (true, true) => "agrees",
            (true, false) => "WRONG",
        };
        format!(
            "robot depth verdict: {apartment} t = {:.1} s: {verdict}, from {:.1} m, {} frames; truth {:?}, {} -> {score}",
            self.t,
            self.range_m,
            self.frames,
            self.truth_state,
            if self.truth_on_floor { "on the floor" } else { "not on the floor" },
        )
    }
}

/// The robot's verdict on a fall to the care rules; the alerts they raise.
pub fn forward_check(bus: &mut dyn ProductBus, check: DepthCheckMsg) -> Vec<AlertMsg> {
    link(bus.care(CareReq::RobotDepth(check)), "care robot depth").rep.alerts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rules before #83 (robot-clock), kept only to name the ticks where
    /// they failed: an f32 tick time within 1 ms of an f32 multiple of the period.
    fn old_lidar_due(t: f32) -> bool {
        let period = 1.0 / vigil_robot::lidar::SCAN_RATE_HZ;
        let k = (t / period).round();
        (k * period - t).abs() < 1e-3
    }
    fn old_depth_index(t: f32) -> Option<u32> {
        let k = (t / DEPTH_PERIOD_S).round();
        ((k * DEPTH_PERIOD_S - t).abs() < 1e-3 && k >= 0.0).then_some(k as u32)
    }

    /// The World's step and recording period (WorldConfig::default, which the
    /// wing's config gives every apartment), and the wing's robot control
    /// period in ticks (vigil-wing WingConfig: 0.05 s; its tests hold the
    /// schedule to it). A routine night is 19:00 to 07:00.
    const CONTROL_EVERY: u64 = 5;
    const NIGHT_TICKS: u64 = 4_320_000;

    #[test]
    fn a_12_hour_night_keeps_every_scan_and_depth_frame_on_the_tick_count() {
        let c = crate::world::WorldConfig::default();
        let s = SensorTicks::new(c.dt, c.frame_dt).expect("the World's schedule");
        assert_eq!((s.scan_every, s.depth_every), (10, 20));
        let (mut scans, mut last_scan, mut next_depth) = (0u64, None::<u64>, 0u32);
        let (mut scan_misses, mut depth_misses) = (Vec::new(), Vec::new());
        for i in 0..NIGHT_TICKS {
            if s.lidar_due(i) {
                // Exactly every 10 ticks (1 / (10 Hz × 0.01 s)).
                assert_eq!(i - last_scan.unwrap_or(i), if last_scan.is_some() { 10 } else { 0 });
                last_scan = Some(i);
                scans += 1;
            }
            if let Some(k) = s.depth_index(i) {
                // Consecutive indices, every 20 ticks.
                assert_eq!((k, i % 20), (next_depth, 0));
                next_depth += 1;
            }
            let t = i as f32 * c.dt;
            // Where the World asked the old rules: LiDAR on control ticks,
            // depth on recorded frames.
            if i % CONTROL_EVERY == 0 && old_lidar_due(t) != s.lidar_due(i) {
                scan_misses.push(i);
            }
            if i % 10 == 0 && old_depth_index(t) != s.depth_index(i) {
                depth_misses.push(i);
            }
        }
        assert_eq!((scans, next_depth), (432_000, 216_000));
        // The real failing ticks of the old rules, found by this sweep. Each is
        // a due scan or frame the old rule missed: it never took a tick where
        // none was due. None before tick 1 638 400 (16 384 s = 2^14 s, 4.55 h
        // into the night, where the f32 spacing reaches 1.95 ms); the first
        // is tick 1 638 420 (16 384.2 s).
        assert!(scan_misses.iter().all(|i| i % 10 == 0) && depth_misses.iter().all(|i| i % 20 == 0));
        assert_eq!(scan_misses[..5], [1_638_420, 1_638_430, 1_638_470, 1_638_480, 1_638_520]);
        assert_eq!(depth_misses[..5], [1_638_420, 1_638_480, 1_638_520, 1_638_580, 1_638_620]);
        assert_eq!((scan_misses.last(), depth_misses.last()), (Some(&4_319_990), Some(&4_319_960)));
        // 27.9 % of the night's scans and frames: 48.0 % of them from 16 384 s
        // to 32 768 s, 40.0 % from there to the end at 43 200 s.
        assert_eq!((scan_misses.len(), depth_misses.len()), (120_372, 60_186));
        let from = |m: &[u64], lo: u64| m.iter().filter(|&&i| i >= lo).count();
        assert_eq!((from(&scan_misses, 3_276_800), from(&depth_misses, 3_276_800)), (41_728, 20_864));
        assert_eq!((scan_misses[0] as f32 * c.dt, old_lidar_due(scan_misses[0] as f32 * c.dt)), (16_384.2, false));
        assert_ne!(sensor_seed("robot-1", "robot-depth"), sensor_seed("robot-2", "robot-depth"));
    }

    /// The localisation traverse (vigil-mapping-lab) summed its clock step by
    /// step, `t += dt`, before #83. Over its longest route (4 legs of 180 s)
    /// that sum drifts 0.39 s off the tick's time, and from 41.8 s the old
    /// rule on it took scans at the wrong ticks or none: 1695 scans in 720 s
    /// where 7200 were due. On the tick count it takes every one.
    #[test]
    fn a_clock_summed_step_by_step_missed_scans_under_the_old_rule() {
        let c = crate::world::WorldConfig::default();
        let s = SensorTicks::new(c.dt, c.frame_dt).expect("the World's schedule");
        let (mut t, mut drift, mut fired, mut missed, mut first, mut kept) = (0.0f32, 0.0f64, 0u32, 0u32, None, 0u32);
        for tick in 1..=72_000u64 {
            t += c.dt;
            drift = drift.max((t as f64 - tick as f64 / 100.0).abs());
            let due = s.lidar_due(tick);
            kept += due as u32;
            fired += old_lidar_due(t) as u32;
            missed += (due && !old_lidar_due(t)) as u32;
            if first.is_none() && due != old_lidar_due(t) {
                first = Some(tick);
            }
        }
        assert_eq!((kept, fired, missed, first), (7200, 1695, 6571, Some(4180)));
        assert!((drift - 0.3916).abs() < 1e-4, "{drift}");
    }

    /// The robot stream tool reads a recording's times, not its ticks: on
    /// every recorded frame of a 29 h window (the longest a routine run
    /// takes), the cross-clock index is the tick count's.
    #[test]
    fn a_recording_s_times_give_the_tick_count_s_depth_frames_for_29_hours() {
        let c = crate::world::WorldConfig::default();
        let s = SensorTicks::new(c.dt, c.frame_dt).expect("the World's schedule");
        for i in (0..10_440_000u64).step_by(10) {
            assert_eq!(depth_index_at(i as f32 * c.dt), s.depth_index(i), "tick {i}");
        }
        // Where the old rule had already failed (test above).
        assert_eq!(depth_index_at(1_638_420.0 * 0.01), Some(81_921));
    }

    /// A schedule no tick count keeps is refused when the World is built.
    #[test]
    fn a_schedule_off_the_tick_or_the_recording_grid_is_refused() {
        assert_eq!(SensorTicks::new(0.01, 0.1), Ok(SensorTicks { scan_every: 10, depth_every: 20 }));
        assert_eq!(SensorTicks::new(0.005, 0.05), Ok(SensorTicks { scan_every: 20, depth_every: 40 }));
        // 0.2 s is no whole number of 0.03 s ticks; 0.08 s frames do not land on 0.2 s.
        assert!(SensorTicks::new(0.03, 0.1).is_err());
        assert!(SensorTicks::new(0.01, 0.08).is_err());
        // A 0.15 s step is longer than a scan.
        assert!(SensorTicks::new(0.15, 0.15).is_err());
    }

    /// The D435 noise the product allows for (vigil-robot `DepthConfig`) is
    /// the one the simulator renders with (vigil-optics `depth`): the same
    /// datasheet baseline and sub-pixel rms.
    #[test]
    fn the_product_allows_for_the_simulated_d435_noise() {
        let cfg = vigil_robot::depth::DepthConfig::default();
        assert_eq!(cfg.stereo_baseline_m as f64, vigil_optics::depth::BASELINE_M as f32 as f64);
        assert_eq!(cfg.subpixel_rms_px as f64, vigil_optics::depth::SUBPIXEL_RMS_PX as f32 as f64);
    }

    /// The robot-head-camera spec every recording carries is where the rig
    /// (tested against the URDF) puts the head camera: level head, full neck,
    /// robot at the origin facing +x; its field is the camera model's.
    #[test]
    fn the_head_camera_spec_is_where_the_rig_puts_it() {
        let layout = crate::apartment::build().layout;
        let mount = crate::radar_link::commissioned_ceiling_radar(&layout).expect("ceiling radar");
        let sensors = crate::devices::sensors(&mount);
        let spec = sensors.iter().find(|s| s.id == HEAD_SENSOR_ID).expect("head camera spec");
        assert_eq!(spec.kind, SensorKind::RobotCamera);
        let robot = RobotState {
            position: [0.0, 0.0],
            yaw_rad: 0.0,
            linear_speed_m_s: 0.0,
            neck_m: vigil_hw::RobotDesign::DEFAULT.neck_max as f32,
            head_pitch_rad: 0.0,
            mode: RobotMode::Docked,
            light: vigil_core::robot::LightMode::Off,
            path: vec![],
            battery_pct: 100.0,
            towing: None,
            shutter_open: false,
            lidar: vec![],
        };
        let pose = rig::head_camera_pose(&Mounts::default(), &robot);
        let p = [pose.position.x as f32, pose.position.y as f32, pose.position.z as f32];
        assert!((0..3).all(|k| (p[k] - spec.mount[k]).abs() < 1e-5), "rig {p:?} vs spec {:?}", spec.mount);
        assert!((pose.axis.x - 1.0).abs() < 1e-9 && (spec.axis[0] - 1.0).abs() < 1e-9);
        assert_eq!(spec.fov_deg[0] as f64, vigil_optics::camera::FOV_DEG[0]);
        let depth = sensors.iter().find(|s| s.id == DEPTH_SENSOR_ID).expect("depth spec");
        assert_eq!(spec.range_m, depth.range_m);
    }
}
