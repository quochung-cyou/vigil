//! One snapshot of the simulated world.

use crate::{RobotState, P2};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vigil_core::state::{PersonState, Role};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum Posture {
    Lying,
    Sitting,
    Standing,
    Walking,
    OnFloor,
}

/// Which way a person lies in bed (simulator truth; the behaviour model's
/// sleep position). Read only while lying in bed: it picks the body's clip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum LyingSide {
    #[default]
    Supine,
    /// Lateral decubitus on the person's left side.
    Left,
    Right,
    Prone,
}

impl LyingSide {
    fn is_supine(&self) -> bool {
        *self == LyingSide::Supine
    }
}

/// How far the duvet covers a person in bed (simulator truth, set by the
/// in-bed movement model; vigil-body `duvet` drapes it). `Auto` follows the
/// state: lying in bed → `Shoulders`, sitting in bed → `Hips`, any other
/// state → `Off` (out of bed the duvet lies folded back, see vigil-body).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum DuvetCover {
    #[default]
    Auto,
    /// Pulled up to the shoulder line.
    Shoulders,
    /// Folded down to the hip line.
    Hips,
    /// Pushed down to the foot third, bunched.
    PushedDown,
    /// Off the sleeper.
    Off,
}

impl DuvetCover {
    fn is_auto(&self) -> bool {
        *self == DuvetCover::Auto
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PersonFrame {
    pub id: String,
    pub role: Role,
    /// Pelvis position on the floor plan.
    pub position: P2,
    pub yaw_rad: f32,
    /// Height of the supporting surface under the pelvis (mattress, seat, floor).
    pub support_height_m: f32,
    pub posture: Posture,
    /// Ground-truth state from the simulator.
    pub truth_state: PersonState,
    /// Rib-cage wall excursion from breathing, metres (VITALS' respiration
    /// model; moves the body's `breath_chest` surface).
    pub breath_m: f32,
    /// Abdominal wall excursion from breathing, metres (moves the body's
    /// `breath_abdomen` surface). 0 where no respiration is simulated.
    #[serde(default)]
    #[ts(optional, as = "Option<f32>")]
    pub breath_abdomen_m: f32,
    /// Which way they lie in bed (read while `truth_state` is LyingInBed).
    #[serde(default, skip_serializing_if = "LyingSide::is_supine")]
    #[ts(optional, as = "Option<LyingSide>")]
    pub lying_side: LyingSide,
    /// How far the duvet covers them (read in bed).
    #[serde(default, skip_serializing_if = "DuvetCover::is_auto")]
    #[ts(optional, as = "Option<DuvetCover>")]
    pub duvet: DuvetCover,
    /// The body as drawn, from vigil-body's pose tracker during a world run.
    /// Absent for single frames made outside a run (dataset samples), whose
    /// pose follows from the state alone (vigil-body `rig`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub body: Option<BodyPose>,
}

/// The body as drawn (code/crates/vigil-body): the character, the clips it
/// plays at which times and weights, its heading and any bone corrections.
/// The IR camera renderer, the perception labels and the website all
/// evaluate this one record, so they show the same body in the same pose.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BodyPose {
    /// Character in assets/humans/manifest.json (vigil-body `rig::CharacterId::name`, e.g. `resident_female`).
    pub character: String,
    /// Heading of the figure in the simulator's convention (radians, CCW
    /// from east): `yawRad` followed at vigil-body's turn rate.
    pub yaw_rad: f32,
    /// Clip layers in mixing order (three.js AnimationMixer semantics).
    pub layers: Vec<ClipLayer>,
    /// Local bone rotations that replace the mixed ones (inverse kinematics).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<BoneRotation>>")]
    pub overrides: Vec<BoneRotation>,
    /// Breathing: rib-cage and abdominal wall excursions, metres, applied as
    /// the body's `breath_chest` / `breath_abdomen` morph targets (vigil-body
    /// `breath`): the surface moves along its normal by these amounts, at
    /// physical size (no magnification).
    pub breath_chest_m: f32,
    pub breath_abdomen_m: f32,
    /// Uniform scale of the whole figure about its support point: the
    /// person's stature (vigil-body `stature`, published percentiles) over
    /// the character's built height.
    pub scale: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClipLayer {
    /// Clip name in the character file (assets/humans/skeleton.json `clips`).
    pub clip: String,
    /// Time in the clip, seconds on the file's key times.
    pub time_s: f32,
    /// Mixing weight, 0..1.
    pub weight: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BoneRotation {
    /// Bone name (assets/humans/skeleton.json `bones`).
    pub bone: String,
    /// Local rotation quaternion (x, y, z, w), glTF convention.
    pub rotation: [f32; 4],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ObjectFrame {
    pub id: String,
    pub position: P2,
    pub yaw_rad: f32,
    /// Who moved it in the tick this frame records (simulator truth, for the
    /// night check's bound per mover). Absent: at rest, or a recording
    /// written before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub moved_by: Option<AidMover>,
}

/// What moves the walking aid in one tick (vigil-world `AidMove`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum AidMover {
    /// The resident, standing or walking, hands on its grips.
    Grip,
    /// The resident, seated, sliding it by hand.
    Hand,
    /// A carer carrying it.
    Carer,
    /// The robot, its tongue in the hitch (inserting or seated). Recorded
    /// before the 2026-11-15 descope; nothing produces it: walker delivery is
    /// descoped (docs/results/walker_delivery_descoped.md); kept so recorded
    /// nights still read (vigil-wing motion.rs checks their Hitch frames).
    Hitch,
}

/// A hinged door's opening angle in one frame (simulator truth): the leaf
/// of the layout's opening `id` (its `DoorLeaf`) turned `open_rad` from
/// closed, 0 = closed in the wall, π/2 = open square to the wall into the
/// leaf's `swings_into` room (`door::leaf_box` is where the leaf then is).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DoorFrame {
    /// The opening's id in the recording's layout.
    pub id: String,
    pub open_rad: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorldFrame {
    /// Seconds since the start of the recording.
    pub t: f32,
    pub people: Vec<PersonFrame>,
    pub robot: RobotState,
    /// Movable furniture (walker, wheelchair) positions.
    pub objects: Vec<ObjectFrame>,
    /// Room light level 0..1 (0 = night, lights off).
    pub room_light: f32,
    /// Every door leaf's angle this frame. A leaf without an entry is not
    /// drawn or scanned: the opening is an empty gap, as in recordings
    /// written before doors had leaves (they read and write unchanged).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<DoorFrame>>")]
    pub doors: Vec<DoorFrame>,
}
