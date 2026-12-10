//! A bedroom as the ceiling breathing radar sees it, for validation nights.
//!
//! The bed, the nominal sleeping place and the torso geometry are the
//! world's (vigil-world apartment: bed centre (1.15, 2.75), 2.05 x 0.95 m,
//! mattress 0.55 m, head end at x = 0.125, ceiling 2.40 m; the supine chest
//! 0.18 m above the mattress and the abdomen 0.23 m towards the feet). The
//! radar is installed by vigil_sim::radar_mount from the bed alone. Each
//! night draws a resident (vigil_sim::respiration), lying positions
//! (vigil_sim::sleep_position) and the unmeasured materials [M] from ranges.

use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::Serialize;
use vigil_core::radar::ceiling_radar_config;
use vigil_sim::radar::{Beam, Mirror, RadarPose, RadarScene, RadarSim, Scatterer};
use vigil_sim::radar_mount::{above_bed, BedFootprint, CeilingRadarMount};
use vigil_sim::respiration::{Activity, BodyPosition, RespContext, Respiration, RespirationProfile, Sex};
use vigil_sim::sleep_position::{BedPose, PoseNow, SleepPositions};
use vigil_sim::vec3::V3;

/// The night apartment's bed (vigil-world/src/apartment.rs).
pub const BED: BedFootprint = BedFootprint { centre: [1.15, 2.75], head_to_foot: [1.0, 0.0], length_m: 2.05, width_m: 0.95, mattress_m: 0.55 };
pub const CEILING_M: f64 = 2.40;
/// Where the world's supine resident's chest is (pelvis (1.15, 2.75) + 0.35 m
/// towards the head end; vigil-world resident::body_points::torso).
pub const WORLD_CHEST_XY: [f64; 2] = [0.80, 2.75];

/// Materials nobody has measured yet [M], drawn per night from these ranges.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Materials {
    /// Radar cross section of a chest or abdomen patch at 60 GHz, m².
    pub patch_rcs_m2: f64,
    /// Reflectivity factor γ of skin and clothing (Acconeer SNR formula).
    pub reflectivity: f64,
    /// Two-way power factor through the duvet.
    pub duvet_two_way: f64,
    /// Floor power reflection coefficient Γ².
    pub floor_power_reflection: f64,
}

impl Materials {
    pub const MID: Materials = Materials { patch_rcs_m2: 0.01, reflectivity: 0.5, duvet_two_way: 0.5, floor_power_reflection: 0.15 };

    pub fn draw(rng: &mut ChaCha8Rng) -> Self {
        // Log-uniform RCS 0.005–0.02 m², γ 0.3–0.7, duvet −5.2 to −0.5 dB, Γ² 0.05–0.3 [M].
        Materials {
            patch_rcs_m2: 0.005 * 4f64.powf(rng.gen::<f64>()),
            reflectivity: rng.gen_range(0.3..0.7),
            duvet_two_way: rng.gen_range(0.3..0.9),
            floor_power_reflection: rng.gen_range(0.05..0.3),
        }
    }
}

/// The ceiling radar's antenna options for the coverage study.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Antenna {
    Bare,
    Lens { diameter_mm: u32 },
}

impl Antenna {
    pub fn beam(self) -> Beam {
        match self {
            Antenna::Bare => Beam::on_chip(),
            // Aperture efficiency 0.5 [M], as the world's 20 mm lens (radar_link::ceiling_radar_beam).
            Antenna::Lens { diameter_mm } => Beam::lens(diameter_mm as f64 / 1000.0, 0.5),
        }
    }
    pub fn label(self) -> String {
        match self {
            Antenna::Bare => "bare A121".into(),
            Antenna::Lens { diameter_mm } => format!("{diameter_mm} mm lens"),
        }
    }
}

/// Chest and abdomen points and their outward normal for a pose on the bed.
#[derive(Clone, Copy, Debug)]
pub struct Torso {
    pub chest: V3,
    pub abdomen: V3,
    pub normal: V3,
}

/// Torso for a bed pose [D heights: supine 0.18/0.16 m as the world; lateral
/// 0.20/0.17 m (the flank, about half a chest width up); prone 0.10 m].
pub fn torso_for(pose: &BedPose) -> Torso {
    let [x0, y0] = WORLD_CHEST_XY;
    let m = BED.mattress_m;
    let (hc, ha) = match pose.position {
        BodyPosition::Supine => (0.18, 0.16),
        BodyPosition::LeftLateral | BodyPosition::RightLateral => (0.20, 0.17),
        BodyPosition::Prone => (0.10, 0.10),
        BodyPosition::Seated | BodyPosition::Upright => (0.42, 0.22),
    };
    let x = x0 + pose.along_m;
    let y = y0 + pose.across_m;
    Torso { chest: V3::new(x, y, m + hc), abdomen: V3::new(x + 0.23, y, m + ha), normal: V3::new(0.0, 0.0, 1.0) }
}

fn lerp(a: V3, b: V3, u: f64) -> V3 {
    a + (b - a) * u
}

/// The torso now, moving along an arc during a position shift.
pub fn torso_now(p: &PoseNow) -> Torso {
    let to = torso_for(&p.pose);
    match p.shifting {
        None => to,
        Some(u) => {
            let from = torso_for(&p.from);
            let lift = V3::new(0.0, 0.0, 0.06 * (core::f64::consts::PI * u).sin());
            Torso { chest: lerp(from.chest, to.chest, u) + lift, abdomen: lerp(from.abdomen, to.abdomen, u) + lift, normal: to.normal }
        }
    }
}

/// Fixed reflections of the bedroom inside the ceiling radar's range [M]:
/// mattress top patches, the headboard edge, bed-frame corners and the
/// nightstand top (vigil-world apartment: nightstand at (0.32, 3.55), 0.6 m).
pub fn fixed_scatterers() -> Vec<Scatterer> {
    let m = BED.mattress_m;
    let x0 = BED.centre[0] - BED.length_m / 2.0;
    let y0 = BED.centre[1] - BED.width_m / 2.0;
    let mut v = Vec::new();
    for i in 0..3 {
        for j in 0..2 {
            let x = x0 + 0.35 + 0.65 * i as f64;
            let y = y0 + 0.25 + 0.45 * j as f64;
            v.push(Scatterer { pos: V3::new(x, y, m), rcs_m2: 0.02, reflectivity: 0.3, path_loss: 1.0 });
        }
    }
    v.push(Scatterer { pos: V3::new(x0 + 0.02, BED.centre[1], m + 0.35), rcs_m2: 0.05, reflectivity: 0.3, path_loss: 1.0 });
    for (dx, dy) in [(0.0, 0.0), (BED.length_m, 0.0), (0.0, BED.width_m), (BED.length_m, BED.width_m)] {
        v.push(Scatterer { pos: V3::new(x0 + dx, y0 + dy, m), rcs_m2: 0.01, reflectivity: 0.3, path_loss: 1.0 });
    }
    v.push(Scatterer { pos: V3::new(0.32, 3.55, 0.60), rcs_m2: 0.05, reflectivity: 0.3, path_loss: 1.0 });
    v
}

/// The room's large reflecting planes [M]: the floor, and the wall behind the head end.
pub fn mirrors(mat: &Materials) -> Vec<Mirror> {
    vec![
        Mirror { point: V3::new(0.0, 0.0, 0.0), normal: V3::new(0.0, 0.0, 1.0), power_reflection: mat.floor_power_reflection },
        Mirror { point: V3::new(0.0, 0.0, 0.0), normal: V3::new(1.0, 0.0, 0.0), power_reflection: 0.1 },
    ]
}

/// What the radar sees during one frame.
pub struct FrameScene<'a> {
    pub torso: Torso,
    pub resp: &'a Respiration,
    pub fixed: &'a [Scatterer],
    pub mat: Materials,
    /// Under the duvet (in bed).
    pub covered: bool,
}

impl RadarScene for FrameScene<'_> {
    fn scatterers_at(&self, t: f64, out: &mut Vec<Scatterer>) {
        out.extend_from_slice(self.fixed);
        let loss = if self.covered { self.mat.duvet_two_way } else { 1.0 };
        let n = self.torso.normal;
        out.push(Scatterer { pos: self.torso.chest + n * self.resp.chest_m(t), rcs_m2: self.mat.patch_rcs_m2, reflectivity: self.mat.reflectivity, path_loss: loss });
        out.push(Scatterer { pos: self.torso.abdomen + n * self.resp.abdomen_m(t), rcs_m2: self.mat.patch_rcs_m2, reflectivity: self.mat.reflectivity, path_loss: loss });
    }
}

/// The commissioned ceiling radar with an antenna, its config and the room's mirrors.
pub fn ceiling_radar(antenna: Antenna, mat: &Materials, seed: u64) -> (RadarSim, CeilingRadarMount) {
    let mount = above_bed(&BED, CEILING_M);
    let mut r = RadarSim::new(ceiling_radar_config(), RadarPose::looking_at(mount.pos, mount.aim), seed);
    r.beam = antenna.beam();
    r.mirrors = mirrors(mat);
    // Long runs: skip terms below 1e-13 of an echo (vigil_sim::radar).
    r.envelope_cutoff_sigmas = 8.0;
    (r, mount)
}

/// One validation night's draws.
#[derive(Clone, Debug)]
pub struct NightSetup {
    pub seed: u64,
    pub sex: Sex,
    pub profile: RespirationProfile,
    pub materials: Materials,
    /// Awake in bed before sleep onset, seconds.
    pub awake_s: f64,
    pub asleep_s: f64,
}

impl NightSetup {
    pub fn draw(seed: u64, asleep_s: f64) -> Self {
        let mut rng = ChaCha8Rng::seed_from_u64(seed ^ 0x6e69_6768_74);
        let sex = if rng.gen::<bool>() { Sex::Male } else { Sex::Female };
        let profile = RespirationProfile::sample(seed, sex);
        let materials = Materials::draw(&mut rng);
        // Sleep latency of older adults: 10–40 min awake in bed first [D].
        let awake_s = rng.gen_range(600.0..2400.0);
        NightSetup { seed, sex, profile, materials, awake_s, asleep_s }
    }
}

/// The person's context at time t of a validation night.
pub fn context_at(setup: &NightSetup, t: f64, pose: &BedPose) -> RespContext {
    let activity = if t < setup.awake_s { Activity::Awake } else { Activity::Asleep };
    RespContext { activity, position: pose.position, target_rate_bpm: None }
}

/// Positions for a night (seeded).
pub fn positions(setup: &NightSetup) -> SleepPositions {
    SleepPositions::new(setup.seed, 0.0)
}
