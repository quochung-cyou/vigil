//! A bed and where a sleeper lies on it: the one definition the world, the
//! radar's installation rule and lab, the duvet and the website share.
//!
//! Along the bed the top of the head is [`HEAD_TO_HEAD_END_M`] from the
//! mattress's head end (the pillow), in every lying clip and at every
//! stature. Across it, the torso's middle (the horizontal midpoint of the
//! torso-weighted skin, as the breathing gate weighs it) lies on the bed's
//! long axis: a side sleeper's heavy trunk settles mid-mattress, not the
//! clip's root, which sits at the pelvis joint toward the back. Drawn
//! offsets (vigil-sim `sleep_position`) move the body from there.

use crate::library::Library;
use crate::rig::{CharacterId, Lod};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use vigil_contract::{BodyPose, ClipLayer, Furniture, FurnitureKind, PersonFrame, Posture};
use vigil_core::state::{PersonState, Role};

/// The top of a lying head from the mattress's head end (the pillow), m [D].
pub const HEAD_TO_HEAD_END_M: f32 = 0.10;

/// A bed as the duvet and the sleeper see it: the mattress's footprint and top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bed {
    pub center: [f32; 2],
    pub yaw_rad: f32,
    /// Along the bed, head to foot, and across it, m.
    pub length_m: f32,
    pub width_m: f32,
    /// Mattress top above the floor, m.
    pub top_m: f32,
}

impl Bed {
    /// The bed furniture of a layout (vigil-optics `furniture::bed`: local +x
    /// runs from the headboard at −x to the foot, size [length, width, top]).
    pub fn from_furniture(f: &Furniture) -> Option<Bed> {
        (f.kind == FurnitureKind::Bed).then(|| Bed {
            center: f.position,
            yaw_rad: f.yaw_rad,
            length_m: f.size_m[0],
            width_m: f.size_m[1],
            top_m: f.size_m[2],
        })
    }

    /// World (x, y) of the bed-frame point `u` m from the head end along the
    /// bed and `v` m across it (+v the bed's local +y).
    pub fn world(&self, u: f32, v: f32) -> [f32; 2] {
        let (s, c) = self.yaw_rad.sin_cos();
        let lx = u - self.length_m / 2.0;
        [self.center[0] + c * lx - s * v, self.center[1] + s * lx + c * v]
    }

    /// Bed-frame (u, v) of a world (x, y).
    pub fn local(&self, xy: [f32; 2]) -> (f32, f32) {
        let (s, c) = self.yaw_rad.sin_cos();
        let (dx, dy) = (xy[0] - self.center[0], xy[1] - self.center[1]);
        (c * dx + s * dy + self.length_m / 2.0, -s * dx + c * dy)
    }

    /// Whether a world point lies over the mattress.
    pub fn contains(&self, xy: [f32; 2]) -> bool {
        let (u, v) = self.local(xy);
        (0.0..=self.length_m).contains(&u) && v.abs() <= self.width_m / 2.0
    }

    /// The yaw of a person lying in this bed: lying, the head points along the
    /// person's yaw, toward the head end (the bed's local −x).
    pub fn lying_yaw(&self) -> f32 {
        self.yaw_rad + std::f32::consts::PI
    }
}

/// The beds of a layout's furniture.
pub fn beds<'a>(furniture: impl IntoIterator<Item = &'a Furniture>) -> Vec<Bed> {
    furniture.into_iter().filter_map(Bed::from_furniture).collect()
}

/// A lying clip's geometry at stature 1, in its own frame (position at the
/// origin, yaw 0: the head toward +x, the person's left toward +y): how far
/// the top of the head is ahead of the root, and where the torso's middle is
/// across.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LyingGeometry {
    pub head_top_m: f32,
    pub torso_mid_m: f32,
}

/// [`LyingGeometry`] of a character's clip, measured once at its first key.
pub fn lying_geometry(lib: &Library, character: CharacterId, clip: &str) -> Option<LyingGeometry> {
    static CACHE: OnceLock<Mutex<HashMap<(CharacterId, String), LyingGeometry>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(g) = cache.lock().expect("lying geometry cache").get(&(character, clip.to_string())) {
        return Some(*g);
    }
    let fig = lib.figure(character, Lod::Lod0);
    let (t0, _) = crate::clip::key_span(fig.asset.clip(clip)?);
    let p = PersonFrame {
        id: String::new(),
        role: Role::Resident,
        position: [0.0, 0.0],
        yaw_rad: 0.0,
        support_height_m: 0.0,
        posture: Posture::Lying,
        truth_state: PersonState::LyingInBed,
        breath_m: 0.0,
        breath_abdomen_m: 0.0,
        lying_side: Default::default(),
        duvet: Default::default(),
        body: None,
    };
    let body = BodyPose {
        character: character.name().into(),
        yaw_rad: 0.0,
        layers: vec![ClipLayer { clip: clip.into(), time_s: t0, weight: 1.0 }],
        overrides: vec![],
        breath_chest_m: 0.0,
        breath_abdomen_m: 0.0,
        scale: 1.0,
    };
    let posed = crate::pose::evaluate(lib, Lod::Lod0, &p, &body).ok()?;
    let gate = crate::breath::torso_gate(&fig.asset)?;
    let (mut head_top, mut lo, mut hi) = (f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
    for (i, part) in fig.asset.parts.iter().enumerate() {
        if part.alpha_mask {
            continue;
        }
        let skinned = posed.skin_part(i).positions;
        for (v, x) in skinned.iter().enumerate() {
            let heaviest = (0..4).max_by(|&a, &b| part.weights[v][a].total_cmp(&part.weights[v][b])).unwrap_or(0);
            let bone = &fig.asset.nodes[fig.asset.joints[part.joints[v][heaviest] as usize]].name;
            if crate::rig::body_region(bone) == "head" {
                head_top = head_top.max(x[0] as f32);
            }
            if gate(part, v) >= 0.5 {
                lo = lo.min(x[1] as f32);
                hi = hi.max(x[1] as f32);
            }
        }
    }
    if !(head_top.is_finite() && lo <= hi) {
        return None;
    }
    let g = LyingGeometry { head_top_m: head_top, torso_mid_m: (lo + hi) / 2.0 };
    cache.lock().expect("lying geometry cache").insert((character, clip.to_string()), g);
    Some(g)
}

/// Where a person lying in `bed` in `clip` goes: the `PersonFrame` position
/// and yaw that put the top of their head [`HEAD_TO_HEAD_END_M`] from the
/// head end and their torso's middle on the bed's axis, at stature `scale`,
/// then moved `along_m` toward the foot and `across_m` toward the bed's
/// local +y (vigil-sim `sleep_position` draws these).
pub fn lying_place(lib: &Library, character: CharacterId, clip: &str, scale: f32, bed: &Bed, along_m: f32, across_m: f32) -> Option<([f32; 2], f32)> {
    let g = lying_geometry(lib, character, clip)?;
    // The person's yaw turns their +x (head) to the bed's −u and their +y to −v.
    let u = HEAD_TO_HEAD_END_M + scale * g.head_top_m + along_m;
    let v = scale * g.torso_mid_m + across_m;
    Some((bed.world(u, v), bed.lying_yaw()))
}
