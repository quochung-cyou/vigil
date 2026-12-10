//! The robot's head radar over a person lying on the floor, for its
//! validation scenes (`vigil_head_radar_validate`).
//!
//! Every part is the product's or the World's, not a copy:
//! - the robot: the head radar's pose from the robot's state
//!   (vigil-optics `rig::head_radar_pose`, the URDF's mounts), the neck
//!   anywhere in its travel (vigil-hw `RobotDesign::neck_max`), the head
//!   pitched as the mission aims it, at the reported position at
//!   `FLOOR_CHEST_HEIGHT_M` (vigil-robot `head_radar_view`, clamped to
//!   `HEAD_PITCH_LIMIT_RAD`);
//! - the person: the World's lying torso (vigil-world `body_points::torso`,
//!   `Posture::OnFloor`: chest 0.35 m from the pelvis, moving straight up)
//!   and its breathing (vigil-world `BreathingState`, the vigil-sim
//!   respiration model) at the rates the wing asks for, awake or asleep, in
//!   the four lying positions, each resident drawn from the population and,
//!   in half the scenes, at the wing's excursion (5 mm; 6 mm at 22 /min);
//! - the radar: vigil-core `head_radar_config`, the bare A121's beam, the
//!   product's pipeline with the head radar's gate (vigil-radar
//!   `BreathingConfig::head_radar`).
//!
//! Drawn per scene [M, as the ceiling's scenes]: skin and clothing (RCS,
//! reflectivity; `scene::Materials`, no duvet on the floor), the floor's
//! reflection, a wall, and three still reflectors in the room. The reported
//! position is off the pelvis by the room node's error [D: per axis σ 0.10 m,
//! so its p95 is 0.24 m, the 0.20–0.27 m ROBOT-SENSORS and CAREHOME measured
//! over four nights]. The robot stands 0.25–2.2 m from the reported position
//! at any bearing, facing it [D]. A scene is kept when the head radar's range
//! to the chest is in `RANGE_M` and its share of the chest's motion along the
//! line (the radial share) in `SHARE`, the validated domain.

use crate::night::{event_name, stage_name, EstimateRecord};
use crate::scene::Materials;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use rand_distr::{Distribution, Normal};
use serde::{Deserialize, Serialize};
use vigil_contract::Posture;
use vigil_core::radar::{head_radar_config, RadarConfig, HEAD_RADAR_RANGE_M};
use vigil_contract::RobotState;
use vigil_core::robot::{LightMode, RobotMode};
use vigil_radar::breathing::{BreathingConfig, BreathingProcessor, GATE_MAX_FAST_SHARE, GATE_MIN_MOTION_SNR_DB, GATE_MIN_QUALITY};
use vigil_sim::radar::{Beam, Mirror, RadarPose, RadarScene, RadarSim, Scatterer};
use vigil_sim::respiration::BodyPosition;
use vigil_sim::vec3::V3;
use vigil_world::breathing::BreathingState;
use vigil_world::resident::body_points::{torso, TorsoPoints};

/// The validated ranges, m: the head radar's own (vigil-core `HEAD_RADAR_RANGE_M`).
pub const RANGE_M: (f64, f64) = HEAD_RADAR_RANGE_M;
/// The validated radial shares [D: from an oblique 0.3 to square on].
pub const SHARE: (f64, f64) = (0.3, 1.0);
/// The rates the wing asks a resident to breathe at, /min (vigil-wing
/// resident.rs; the derivation's, vigil-world tests/head_radar_gate.rs).
pub const RATES_BPM: [f64; 4] = [12.0, 16.0, 20.0, 22.0];
/// The room node's reported-position error per axis, m [D, see the module doc].
pub const REPORTED_SIGMA_M: f64 = 0.10;
/// The robot centre's distance from the reported position, m [D].
pub const ROBOT_DISTANCE_M: (f64, f64) = (0.25, 2.2);
/// Seconds of breathing before the radar starts, so every scene starts in a
/// settled model (as the derivation's minute), s [D].
pub const SETTLE_S: f64 = 60.0;
/// How long the radar measures an awake and an asleep person, s [D]: the
/// robot's check needs one estimate within a minute; asleep scenes run long
/// enough to pass sleep onset into N2.
pub const AWAKE_S: f64 = 300.0;
pub const ASLEEP_S: f64 = 900.0;
/// Head pitch jitter of a re-aiming robot (the head-motion case): a new
/// offset every 0.1 s, Gaussian with this SD, clipped at the maximum, rad.
/// CAREHOME's per-frame probe on the 1bb1546 night: rms 0.0093, max 0.041.
pub const JITTER_STEP_S: f64 = 0.1;
pub const JITTER_RMS_RAD: f64 = 0.0093;
pub const JITTER_MAX_RAD: f64 = 0.041;

/// What runs on the frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Variant {
    /// The product: `head_radar_config` and `BreathingConfig::head_radar`, the head held still.
    Product,
    /// The product with the head re-aiming (`JITTER_*`).
    HeadJitter,
    /// The validated alternative that was not adopted: `fast80_config` with
    /// `FAST80_MAX_SPEED_M_S` (the comparison only).
    Fast80,
    /// The head radar's pipeline before its own gate: the ceiling's report
    /// gate on the same radar (the comparison only).
    Before,
}

/// The alternative: 8 sweeps at 800 Hz in 80 Hz frames, the rest the head
/// radar's (it fits Acconeer's timing model, vigil-core
/// `eighty_hz_needs_eight_sweeps_by_the_timing_model`). Its phase limit (79.3
/// mm/s with the margin) follows the awake breathing peak square on.
pub fn fast80_config() -> RadarConfig {
    RadarConfig { sweeps_per_frame: 8, sweep_rate_hz: 800.0, frame_rate_hz: 80.0, ..head_radar_config() }
}

/// The alternative's large-motion speed: the awake breathing peak at full
/// projection × 1.25 [D], 62.4 mm/s, inside its 79.3 mm/s phase limit.
pub const FAST80_MAX_SPEED_M_S: f64 = 1.25 * vigil_core::radar::BREATHING_PEAK_SURFACE_SPEED_M_S;

impl Variant {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "product" => Some(Variant::Product),
            "jitter" => Some(Variant::HeadJitter),
            "fast80" => Some(Variant::Fast80),
            "before" => Some(Variant::Before),
            _ => None,
        }
    }

    pub fn radar(self) -> RadarConfig {
        match self {
            Variant::Product | Variant::HeadJitter | Variant::Before => head_radar_config(),
            Variant::Fast80 => fast80_config(),
        }
    }

    pub fn breathing(self) -> BreathingConfig {
        match self {
            Variant::Product | Variant::HeadJitter => BreathingConfig::head_radar(),
            Variant::Fast80 => BreathingConfig { max_speed_m_s: FAST80_MAX_SPEED_M_S, ..BreathingConfig::head_radar() },
            Variant::Before => BreathingConfig { min_motion_snr_db: GATE_MIN_MOTION_SNR_DB, min_quality: GATE_MIN_QUALITY, max_fast_share: GATE_MAX_FAST_SHARE, ..BreathingConfig::head_radar() },
        }
    }
}

/// One scene's draws.
#[derive(Clone, Debug)]
pub struct HeadScene {
    pub seed: u64,
    pub position: BodyPosition,
    pub asleep: bool,
    pub rate_bpm: f64,
    pub wing_excursion: bool,
    pub materials: Materials,
    pub torso: TorsoPoints,
    /// Where the room node reports the person (the robot aims there).
    pub reported: [f64; 2],
    /// The robot as it stands, its head aimed by the mission.
    pub robot: RobotState,
    pub clutter: Vec<Scatterer>,
    pub mirrors: Vec<Mirror>,
    /// The resident's population profile (`BreathingState::sampled`): the scene's seed.
    pub profile_seed: u64,
    /// A bench position for the radar, looking at the chest, in place of the
    /// robot's head (the fast-breather set's square-on view).
    pub radar_at: Option<V3>,
}

fn head_pose(robot: &RobotState) -> RadarPose {
    let p = vigil_optics::rig::head_radar_pose(&vigil_optics::rig::Mounts::default(), robot);
    let (pos, a) = (p.position, p.axis);
    let pos = V3::new(pos.x, pos.y, pos.z);
    RadarPose::looking_at(pos, pos + V3::new(a.x, a.y, a.z))
}

/// The head radar's range to the chest and its radial share for a lying
/// torso (whose breathing moves along `torso.normal`).
pub fn range_and_share(pose: &RadarPose, t: &TorsoPoints) -> (f64, f64) {
    let v = t.chest - pose.pos;
    let r = v.norm();
    (r, (v * (1.0 / r)).dot(t.normal).abs())
}

impl HeadScene {
    /// The scene of `seed`: redrawn until it lies in the validated domain.
    pub fn draw(seed: u64) -> Self {
        let mut rng = ChaCha8Rng::seed_from_u64(seed ^ 0x6865_6164_7261_6461);
        let positions = [BodyPosition::Supine, BodyPosition::LeftLateral, BodyPosition::RightLateral, BodyPosition::Prone];
        let position = positions[rng.gen_range(0..positions.len())];
        let asleep = rng.gen::<bool>();
        let rate_bpm = RATES_BPM[rng.gen_range(0..RATES_BPM.len())];
        let wing_excursion = rng.gen::<bool>();
        let materials = Materials::draw(&mut rng);
        let design = vigil_hw::RobotDesign::default();
        let err = Normal::new(0.0, REPORTED_SIGMA_M).unwrap();
        for _ in 0..100_000 {
            let pelvis = [rng.gen_range(1.0..3.0), rng.gen_range(1.0..3.0)];
            let body_yaw = rng.gen_range(0.0..core::f64::consts::TAU);
            let t = torso([pelvis[0] as f32, pelvis[1] as f32], body_yaw as f32, Posture::OnFloor, 0.0);
            let reported = [pelvis[0] + err.sample(&mut rng), pelvis[1] + err.sample(&mut rng)];
            let d = rng.gen_range(ROBOT_DISTANCE_M.0..ROBOT_DISTANCE_M.1);
            let bearing = rng.gen_range(0.0..core::f64::consts::TAU);
            let at = [reported[0] + d * bearing.cos(), reported[1] + d * bearing.sin()];
            let neck = rng.gen_range(0.0..design.neck_max);
            // The robot faces the reported position; the mission pitches the head there.
            let yaw = (reported[1] - at[1]).atan2(reported[0] - at[0]);
            let lim = vigil_robot::mission::HEAD_PITCH_LIMIT_RAD;
            let pitch = vigil_robot::mission::head_radar_view(d as f32, neck as f32).1.clamp(-lim, lim);
            let robot = robot_state(at, yaw, neck, pitch);
            let pose = head_pose(&robot);
            let (r, share) = range_and_share(&pose, &t);
            // The robot's base must not stand on the body (base radius from the chest or pelvis).
            let base_clear = [t.chest, t.abdomen].iter().all(|p| ((p.x - at[0]).powi(2) + (p.y - at[1]).powi(2)).sqrt() > design.base_radius);
            if !(RANGE_M.0..=RANGE_M.1).contains(&r) || !(SHARE.0..=SHARE.1).contains(&share) || !base_clear {
                continue;
            }
            let clutter = (0..3)
                .map(|_| {
                    // A still reflector on the floor or on furniture within the radar's range [M].
                    let a = rng.gen_range(0.0..core::f64::consts::TAU);
                    let rho = rng.gen_range(0.3..2.0);
                    Scatterer {
                        pos: V3::new(pelvis[0] + rho * a.cos(), pelvis[1] + rho * a.sin(), rng.gen_range(0.0..0.8)),
                        rcs_m2: 0.01 * 50f64.powf(rng.gen::<f64>()),
                        reflectivity: 0.3,
                        path_loss: 1.0,
                    }
                })
                .collect();
            // The floor, and a wall 0.5–2.0 m from the pelvis, normal towards it.
            let wall_a = rng.gen_range(0.0..core::f64::consts::TAU);
            let wall_d = rng.gen_range(0.5..2.0);
            let n = V3::new(-wall_a.cos(), -wall_a.sin(), 0.0);
            let mirrors = vec![
                Mirror { point: V3::new(0.0, 0.0, 0.0), normal: V3::new(0.0, 0.0, 1.0), power_reflection: materials.floor_power_reflection },
                Mirror { point: V3::new(pelvis[0] + wall_d * wall_a.cos(), pelvis[1] + wall_d * wall_a.sin(), 0.0), normal: n, power_reflection: 0.10 },
            ];
            return HeadScene { seed, position, asleep, rate_bpm, wing_excursion, materials, torso: t, reported, robot, clutter, mirrors, profile_seed: seed, radar_at: None };
        }
        panic!("scene {seed}: no draw in the validated domain");
    }

    /// Scene `seed` (`draw`: its resident, lying position, state, rate,
    /// materials, room and reported position) with the robot moved to where
    /// the fall response may stop for it (vigil-robot `standoff_candidates`),
    /// for the standoff sweep (`vigil_head_radar_validate --standoff-sweep`):
    /// - its centre `lo_m + u · width_m` from the chest on the floor plan, u
    ///   in [0, 1) drawn from the seed alone (`standoff_offset`), so a seed
    ///   sits at the same place within every bin;
    /// - at least the standoff (vigil-world `world::ROBOT_STANDOFF_M`) from the
    ///   reported position, its shell off the body's line (vigil-robot
    ///   `clear_of_the_body`), its base off the chest and abdomen (as `draw`)
    ///   and on the room's side of the wall;
    /// - at the responding neck (vigil-robot `BodyTargets::responding`),
    ///   facing the reported position, the head pitched there as the mission
    ///   pitches it (`head_radar_view`, clamped to `HEAD_PITCH_LIMIT_RAD`);
    /// - the bearing round the chest the first of a sequence drawn from the
    ///   seed alone that fits, so a seed keeps its bearing across distances
    ///   wherever it fits; the chest within the head radar's range (`RANGE_M`).
    ///
    /// The radial share is not held to the validated `SHARE`: the sweep
    /// measures where the robot stands, and from about 1.15 m to the chest
    /// at the responding neck the share of the World's lying torso is under
    /// 0.3 (the sweep's report says which bins are). None when no bearing of
    /// `STANDOFF_TRIES` fits.
    pub fn at_standoff(seed: u64, lo_m: f64, width_m: f64) -> Option<Self> {
        let mut s = Self::draw(seed);
        let chest_m = lo_m + standoff_offset(seed) * width_m;
        let neck = vigil_robot::BodyTargets::responding().neck_m as f64;
        let design = vigil_hw::RobotDesign::default();
        let (c, a) = (s.torso.chest, s.torso.abdomen);
        let along = (c.x - a.x).hypot(c.y - a.y);
        let axis = [((c.x - a.x) / along) as f32, ((c.y - a.y) / along) as f32];
        let wall = s.mirrors.get(1).map(|m| (m.point, m.normal));
        let mut rng = ChaCha8Rng::seed_from_u64(seed ^ 0x7374_616e_646f_6666);
        for _ in 0..STANDOFF_TRIES {
            let b = rng.gen_range(0.0..core::f64::consts::TAU);
            let at = [c.x + chest_m * b.cos(), c.y + chest_m * b.sin()];
            let to_reported = (s.reported[0] - at[0]).hypot(s.reported[1] - at[1]);
            let base_clear = [c, a].iter().all(|p| (p.x - at[0]).hypot(p.y - at[1]) > design.base_radius);
            let room_side = wall.is_none_or(|(p, n)| (at[0] - p.x) * n.x + (at[1] - p.y) * n.y > design.base_radius);
            let off_body = vigil_robot::mission::clear_of_the_body([at[0] as f32, at[1] as f32], [c.x as f32, c.y as f32], axis);
            if to_reported < vigil_world::world::ROBOT_STANDOFF_M as f64 || !base_clear || !room_side || !off_body {
                continue;
            }
            let yaw = (s.reported[1] - at[1]).atan2(s.reported[0] - at[0]);
            let lim = vigil_robot::mission::HEAD_PITCH_LIMIT_RAD;
            let pitch = vigil_robot::mission::head_radar_view(to_reported as f32, neck as f32).1.clamp(-lim, lim);
            let robot = robot_state(at, yaw, neck, pitch);
            let (r, _) = range_and_share(&head_pose(&robot), &s.torso);
            if !(RANGE_M.0..=RANGE_M.1).contains(&r) {
                continue;
            }
            s.robot = robot;
            return Some(s);
        }
        None
    }

    /// The robot centre's distance from the chest on the floor plan, m.
    pub fn chest_distance_m(&self) -> f64 {
        let (p, c) = (self.robot.position, self.torso.chest);
        (p[0] as f64 - c.x).hypot(p[1] as f64 - c.y)
    }

    pub fn duration_s(&self) -> f64 {
        if self.asleep { ASLEEP_S } else { AWAKE_S }
    }

    /// The resident's breathing for this scene (the World's model).
    pub fn breathing(&self) -> BreathingState {
        let mut b = BreathingState::sampled(self.profile_seed, None);
        if self.wing_excursion {
            b.amplitude_m = if self.rate_bpm >= 22.0 { 0.006 } else { 0.005 };
        }
        b.rate_bpm = self.rate_bpm;
        b.asleep = self.asleep;
        b.position = self.position;
        b
    }

    /// The head radar's pose with the head held, and its range and share.
    pub fn view(&self) -> (RadarPose, f64, f64) {
        let pose = match self.radar_at {
            Some(at) => RadarPose::looking_at(at, self.torso.chest),
            None => head_pose(&self.robot),
        };
        let (r, s) = range_and_share(&pose, &self.torso);
        (pose, r, s)
    }
}

/// Bearings `HeadScene::at_standoff` tries before it gives up [D].
pub const STANDOFF_TRIES: usize = 1000;

/// Where scene `seed` sits within each bin of the standoff sweep: u in [0, 1),
/// from the seed alone (`HeadScene::at_standoff`).
pub fn standoff_offset(seed: u64) -> f64 {
    ChaCha8Rng::seed_from_u64(seed ^ 0x6f66_6673_6574).gen::<f64>()
}

/// The fast-breather set's first room seed: seeds 5000–5191, disjoint from
/// the validation (1000–) and test (9000–) scenes; it chooses nothing.
pub const FAST_SET_SEEDS: u64 = 5000;
/// The fast-breather set's range, square on, m [D: the robot's standoff band].
pub const FAST_SET_RANGE_M: f64 = 0.45;

/// The fast-breather set (the adoption rule's, fixed before its run): the
/// derivation's population profiles 0–11 (vigil-world tests/head_radar_gate.rs)
/// × 20 and 22 /min × the four lying positions × their own and the wing's
/// excursion, awake: 192 cases, each seen square on (radial share 1.0) from
/// `FAST_SET_RANGE_M`, in the room, materials and clutter of seed
/// `FAST_SET_SEEDS + i`.
pub fn fast_breather_set() -> Vec<HeadScene> {
    let positions = [BodyPosition::Supine, BodyPosition::LeftLateral, BodyPosition::RightLateral, BodyPosition::Prone];
    let mut out = Vec::new();
    for profile in 0..12u64 {
        for rate in [20.0, 22.0] {
            for &position in &positions {
                for wing in [false, true] {
                    let mut s = HeadScene::draw(FAST_SET_SEEDS + out.len() as u64);
                    s.profile_seed = profile;
                    s.rate_bpm = rate;
                    s.position = position;
                    s.wing_excursion = wing;
                    s.asleep = false;
                    s.radar_at = Some(s.torso.chest + s.torso.normal * FAST_SET_RANGE_M);
                    out.push(s);
                }
            }
        }
    }
    out
}

/// A robot standing at `at`, facing `yaw`, with its neck and head pitch.
pub fn robot_state(at: [f64; 2], yaw: f64, neck_m: f64, pitch_rad: f32) -> RobotState {
    RobotState {
        position: [at[0] as f32, at[1] as f32],
        yaw_rad: yaw as f32,
        linear_speed_m_s: 0.0,
        neck_m: neck_m as f32,
        head_pitch_rad: pitch_rad,
        mode: RobotMode::Responding,
        light: LightMode::Talking,
        path: vec![],
        battery_pct: 100.0,
        towing: None,
        shutter_open: true,
        lidar: vec![],
    }
}

/// What the head radar sees during one frame.
pub struct FloorScene<'a> {
    pub torso: TorsoPoints,
    pub breathing: &'a BreathingState,
    /// The time the breathing state was stepped to.
    pub t_ref: f64,
    pub materials: Materials,
    pub clutter: &'a [Scatterer],
}

impl RadarScene for FloorScene<'_> {
    fn scatterers_at(&self, t: f64, out: &mut Vec<Scatterer>) {
        out.extend_from_slice(self.clutter);
        let ahead = t - self.t_ref;
        let (n, m) = (self.torso.normal, self.materials);
        out.push(Scatterer { pos: self.torso.chest + n * self.breathing.chest_m(ahead), rcs_m2: m.patch_rcs_m2, reflectivity: m.reflectivity, path_loss: 1.0 });
        out.push(Scatterer { pos: self.torso.abdomen + n * self.breathing.abdomen_m(ahead), rcs_m2: m.patch_rcs_m2, reflectivity: m.reflectivity, path_loss: 1.0 });
    }
}

/// One estimate of a head-radar scene, with the geometry it was made at.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadRecord {
    #[serde(flatten)]
    pub estimate: EstimateRecord,
    pub variant: Variant,
    pub asleep: bool,
    pub target_rate_bpm: f64,
    pub wing_excursion: bool,
    /// The head radar's range to the chest and its radial share, with the head held.
    pub range_m: f64,
    pub radial_share: f64,
    pub neck_m: f64,
    pub head_pitch_rad: f64,
    /// The chest's angle off the head radar's boresight, degrees.
    pub off_axis_deg: f64,
    /// Seconds since the radar started measuring.
    pub since_start_s: f64,
}

/// Per-frame measures of a scene: the large-motion test against the truth.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadSceneStats {
    pub seed: u64,
    pub variant: Option<Variant>,
    pub asleep: bool,
    pub position: String,
    pub range_m: f64,
    pub radial_share: f64,
    pub truth_chest_snr_db: f64,
    pub frames: u64,
    /// Frames on which the pipeline measured a step.
    pub stepped: u64,
    /// Of those, frames over the large-motion speed.
    pub fast: u64,
    /// Fast frames whose true chest step was within the speed (not motion).
    pub fast_not_motion: u64,
    /// RMS of (measured − true chest step) over stepped frames whose true step
    /// is within λ/8 (no wrap), m (NaN, null in JSON, with none).
    #[serde(deserialize_with = "nan_if_null")]
    pub step_error_rms_m: f64,
    /// Largest |measured step| and |true chest step| over stepped frames, m.
    pub max_measured_step_m: f64,
    pub max_true_step_m: f64,
    /// Stepped frames whose measured step is off the true chest step by more
    /// than λ/8: a phase slip (noise or mixing past ±π) or an alias.
    #[serde(default)]
    pub slips: u64,
    pub estimates: usize,
    pub large_motion_restarts: u32,
    pub presence_lost: u32,
    pub no_presence: u32,
}

/// An f64 that JSON holds as null (serde_json writes NaN so) reads back as NaN.
fn nan_if_null<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.unwrap_or(f64::NAN))
}

/// Run one scene through the pipeline.
pub fn run_scene(scene: &HeadScene, variant: Variant) -> (Vec<HeadRecord>, HeadSceneStats) {
    run_scene_with(scene, variant, variant.breathing())
}

/// Run one scene through the pipeline with `bcfg` in place of the variant's
/// own (the startup study: shorter determination, settling or window).
pub fn run_scene_with(scene: &HeadScene, variant: Variant, bcfg: BreathingConfig) -> (Vec<HeadRecord>, HeadSceneStats) {
    let cfg = variant.radar();
    let (pose0, range, share) = scene.view();
    let mut radar = RadarSim::new(cfg.clone(), pose0, scene.seed);
    radar.beam = Beam::on_chip();
    radar.mirrors = scene.mirrors.clone();
    radar.envelope_cutoff_sigmas = 8.0;
    let fs = cfg.frame_rate_hz;
    let mut proc = BreathingProcessor::new(cfg.clone(), bcfg.clone());
    let mut b = scene.breathing();
    let window_s = bcfg.time_series_length_s;
    let max_step = bcfg.max_speed_m_s / fs;
    let lambda = vigil_core::radar::wavelength_m();
    // The settled model, stepped at the frame rate up to the radar's start.
    let settle_frames = (SETTLE_S * fs).round() as u64;
    for k in 1..settle_frames {
        b.step(k as f64 / fs, 1.0 / fs);
    }
    let frames = (scene.duration_s() * fs).round() as u64;
    let mut jitter_rng = ChaCha8Rng::seed_from_u64(scene.seed ^ 0x6a69_7474_6572);
    let jitter = Normal::new(0.0, JITTER_RMS_RAD).unwrap();
    let (mut jitter_off, mut jitter_next) = (0.0f64, 0.0f64);
    let chest_snr = {
        let m = scene.materials;
        let chest = Scatterer { pos: scene.torso.chest, rcs_m2: m.patch_rcs_m2, reflectivity: m.reflectivity, path_loss: 1.0 };
        10.0 * radar.snr_linear(&chest).max(1e-12).log10()
    };
    let mut stats = HeadSceneStats {
        seed: scene.seed,
        variant: Some(variant),
        asleep: scene.asleep,
        position: format!("{:?}", scene.position),
        range_m: range,
        radial_share: share,
        truth_chest_snr_db: chest_snr,
        ..HeadSceneStats::default()
    };
    let (mut err2, mut err_n) = (0.0f64, 0u64);
    let mut prev_range: Option<f64> = None;
    let mid_sweep = (cfg.sweeps_per_frame as f64 - 1.0) / 2.0 / cfg.sweep_rate_hz;
    let mut out = Vec::new();
    for k in 0..frames {
        let t = (settle_frames + k) as f64 / fs;
        b.step(t, 1.0 / fs);
        if variant == Variant::HeadJitter {
            let since = k as f64 / fs;
            if since >= jitter_next {
                jitter_off = jitter.sample(&mut jitter_rng).clamp(-JITTER_MAX_RAD, JITTER_MAX_RAD);
                jitter_next += JITTER_STEP_S;
            }
            let mut moved = scene.robot.clone();
            moved.head_pitch_rad += jitter_off as f32;
            radar.pose = head_pose(&moved);
        }
        let fscene = FloorScene { torso: scene.torso, breathing: &b, t_ref: t, materials: scene.materials, clutter: &scene.clutter };
        let frame = radar.frame(t, &fscene);
        let est = proc.push(&frame);
        // The true chest range at the frame's middle sweep, for the step test.
        let chest_now = scene.torso.chest + scene.torso.normal * b.chest_m(mid_sweep);
        let true_range = (chest_now - radar.pose.pos).norm();
        if let (Some(step), Some(prev)) = (proc.last_step_m(), prev_range) {
            let true_step = true_range - prev;
            stats.stepped += 1;
            stats.max_measured_step_m = stats.max_measured_step_m.max(step.abs());
            stats.max_true_step_m = stats.max_true_step_m.max(true_step.abs());
            if step.abs() > max_step {
                stats.fast += 1;
                if true_step.abs() <= max_step {
                    stats.fast_not_motion += 1;
                }
            }
            if (step - true_step).abs() > lambda / 8.0 {
                stats.slips += 1;
            }
            if true_step.abs() <= lambda / 8.0 {
                err2 += (step - true_step).powi(2);
                err_n += 1;
            }
        }
        prev_range = Some(true_range);
        let Some(e) = est else { continue };
        let t0 = t - window_s;
        let r = b.respiration();
        let mut events: Vec<String> = r.events_in(t0, t).map(|e| event_name(e.kind).to_string()).collect();
        events.sort();
        events.dedup();
        let pose = radar.pose;
        let to_chest = (scene.torso.chest - pose.pos).normalized();
        let chest = Scatterer { pos: scene.torso.chest, rcs_m2: scene.materials.patch_rcs_m2, reflectivity: scene.materials.reflectivity, path_loss: 1.0 };
        out.push(HeadRecord {
            estimate: EstimateRecord {
                night_seed: scene.seed,
                t,
                rate_bpm: e.rate_bpm as f64,
                truth_bpm: b.mean_rate_bpm(t0, t),
                quality: e.quality as f64,
                motion_snr_db: e.motion_snr_db as f64,
                echo_snr_db: e.echo_snr_db as f64,
                fast_share: proc.window_fast_share(),
                flag: e.flag.name().into(),
                distance_m: e.distance_m as f64,
                truth_chest_snr_db: 10.0 * radar.snr_linear(&chest).max(1e-12).log10(),
                position: format!("{:?}", scene.position),
                stage: r.stage(t).map(|s| stage_name(s).to_string()),
                events,
                shift_in_window: false,
            },
            variant,
            asleep: scene.asleep,
            target_rate_bpm: scene.rate_bpm,
            wing_excursion: scene.wing_excursion,
            range_m: range,
            radial_share: share,
            neck_m: scene.robot.neck_m as f64,
            head_pitch_rad: scene.robot.head_pitch_rad as f64,
            off_axis_deg: to_chest.dot(pose.boresight).clamp(-1.0, 1.0).acos().to_degrees(),
            since_start_s: (k + 1) as f64 / fs,
        });
    }
    let st = proc.stats();
    stats.frames = st.frames;
    stats.estimates = out.len();
    stats.large_motion_restarts = st.large_motion_restarts;
    stats.presence_lost = st.presence_lost;
    stats.no_presence = st.no_presence;
    stats.step_error_rms_m = if err_n > 0 { (err2 / err_n as f64).sqrt() } else { f64::NAN };
    (out, stats)
}

/// The pipeline's own compute cost on this machine: one scene's frames are
/// simulated once, then pushed through a fresh pipeline `passes` times; the
/// fastest pass is kept (a loaded machine only ever slows a pass down).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineCost {
    pub variant: Variant,
    pub frames: usize,
    pub frame_rate_hz: f64,
    pub estimates: usize,
    /// Fastest pass, nanoseconds per frame.
    pub ns_per_frame: f64,
    /// The same as a share of one core: ns per frame × frames per second.
    pub core_share: f64,
}

pub fn pipeline_cost(scene: &HeadScene, variant: Variant, seconds: f64, passes: usize) -> PipelineCost {
    let cfg = variant.radar();
    let (pose, _, _) = scene.view();
    let mut radar = RadarSim::new(cfg.clone(), pose, scene.seed);
    radar.mirrors = scene.mirrors.clone();
    radar.envelope_cutoff_sigmas = 8.0;
    let fs = cfg.frame_rate_hz;
    let mut b = scene.breathing();
    let n = (seconds * fs).round() as usize;
    let frames: Vec<_> = (0..n)
        .map(|k| {
            let t = (k + 1) as f64 / fs;
            b.step(t, 1.0 / fs);
            radar.frame(t, &FloorScene { torso: scene.torso, breathing: &b, t_ref: t, materials: scene.materials, clutter: &scene.clutter })
        })
        .collect();
    let (mut best, mut estimates) = (f64::INFINITY, 0);
    for _ in 0..passes.max(1) {
        let mut proc = BreathingProcessor::new(cfg.clone(), variant.breathing());
        let start = std::time::Instant::now();
        estimates = frames.iter().filter(|f| proc.push(f).is_some()).count();
        best = best.min(start.elapsed().as_nanos() as f64 / n as f64);
    }
    PipelineCost { variant, frames: n, frame_rate_hz: fs, estimates, ns_per_frame: best, core_share: best * 1e-9 * fs }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every scene lies in the validated domain, and the draws vary: the
    /// four positions, awake and asleep, near and far, oblique and square.
    #[test]
    fn scenes_lie_in_the_domain_and_vary() {
        let scenes: Vec<HeadScene> = (1000..1040).map(HeadScene::draw).collect();
        let mut positions = std::collections::BTreeSet::new();
        let (mut asleep, mut near, mut far, mut square, mut oblique) = (0, 0, 0, 0, 0);
        for s in &scenes {
            let (_, r, share) = s.view();
            assert!((RANGE_M.0..=RANGE_M.1).contains(&r) && (SHARE.0..=SHARE.1).contains(&share), "{} {r} {share}", s.seed);
            positions.insert(format!("{:?}", s.position));
            asleep += s.asleep as usize;
            near += (r < 0.7) as usize;
            far += (r > 1.2) as usize;
            square += (share > 0.8) as usize;
            oblique += (share < 0.5) as usize;
        }
        assert_eq!(positions.len(), 4);
        assert!(asleep > 5 && asleep < 35, "{asleep}");
        assert!(near > 0 && far > 0 && square > 0 && oblique > 0, "{near} {far} {square} {oblique}");
        // Another seed, another scene.
        assert_ne!(format!("{:?}", HeadScene::draw(1000).torso.chest), format!("{:?}", HeadScene::draw(9000).torso.chest));
    }

    /// A standoff scene keeps its seed's resident, room and reported position
    /// and stands the robot where the fall response may: its centre the bin's
    /// distance from the chest (the seed's own place in the bin), at least the
    /// standoff from the reported position, off the body's line, at the
    /// responding neck, facing the reported position, the chest in the head
    /// radar's range. The same seed and bin give the same scene; a seed sits
    /// at the same place within each bin. The share falls with the distance:
    /// over the validated 0.3 near the 0.6 m circle, under it at 1.45 m.
    #[test]
    fn a_standoff_scene_stands_the_robot_where_the_fall_response_may() {
        let neck = vigil_robot::BodyTargets::responding().neck_m;
        for seed in 1000..1012 {
            let u = standoff_offset(seed);
            assert!((0.0..1.0).contains(&u), "{u}");
            let shares: Vec<f64> = [0.85, 1.45].iter().map(|&lo| HeadScene::at_standoff(seed, lo, 0.05).expect("fits").view().2).collect();
            assert!(shares[0] > SHARE.0 && shares[1] < SHARE.0, "seed {seed}: {shares:?}");
            for lo in [0.85, 1.45] {
                let s = HeadScene::at_standoff(seed, lo, 0.05).unwrap_or_else(|| panic!("seed {seed} at {lo} m: no bearing fits"));
                let d = HeadScene::draw(seed);
                assert_eq!((s.position, s.asleep, s.rate_bpm, s.reported), (d.position, d.asleep, d.rate_bpm, d.reported));
                assert!((s.chest_distance_m() - (lo + 0.05 * u)).abs() < 1e-4, "{} {lo} {u}", s.chest_distance_m());
                let at = s.robot.position;
                assert!((at[0] as f64 - s.reported[0]).hypot(at[1] as f64 - s.reported[1]) >= vigil_world::world::ROBOT_STANDOFF_M as f64 - 1e-4);
                let (c, a) = (s.torso.chest, s.torso.abdomen);
                let n = (c.x - a.x).hypot(c.y - a.y);
                let axis = [((c.x - a.x) / n) as f32, ((c.y - a.y) / n) as f32];
                assert!(vigil_robot::mission::clear_of_the_body(at, [c.x as f32, c.y as f32], axis), "seed {seed}: on the body");
                assert_eq!(s.robot.neck_m, neck);
                let to = (s.reported[1] - at[1] as f64).atan2(s.reported[0] - at[0] as f64);
                assert!((s.robot.yaw_rad as f64 - to).abs() < 1e-4, "seed {seed}: not facing the reported position");
                let (_, r, _) = s.view();
                assert!((RANGE_M.0..=RANGE_M.1).contains(&r), "{seed} {r}");
                let again = HeadScene::at_standoff(seed, lo, 0.05).unwrap();
                assert_eq!(format!("{:?}", again.robot), format!("{:?}", s.robot));
            }
        }
    }
}
