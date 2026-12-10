//! The rules that drive a rigged human from the simulator (formerly the
//! website's `humanRig.ts`, now defined once here and recorded):
//! which character a person is, which clip their state plays, the
//! cross-fade, the walk-cycle timing, the heading follow, breathing on the
//! chest bone, and each mesh part's NIR surface.

use vigil_core::state::{PersonState, Role};

/// The characters in `assets/humans` (manifest.json; tools/humans/characters.py).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum CharacterId {
    ResidentFemale,
    ResidentMale,
    Caregiver,
    ResidentFemale2,
    ResidentMale2,
    ResidentFemale3,
    CaregiverMale,
    Caregiver2,
}

/// Residents (and visitors) are drawn as one of these, staff as one of
/// `STAFF`, picked per id by `character_for`. The order is part of the
/// contract with the website (`humanRig.ts`): it decides who looks like whom.
pub const RESIDENTS: [CharacterId; 5] = [
    CharacterId::ResidentFemale,
    CharacterId::ResidentMale,
    CharacterId::ResidentFemale2,
    CharacterId::ResidentMale2,
    CharacterId::ResidentFemale3,
];
pub const STAFF: [CharacterId; 3] = [CharacterId::Caregiver, CharacterId::CaregiverMale, CharacterId::Caregiver2];

impl CharacterId {
    pub const ALL: [CharacterId; 8] = [
        CharacterId::ResidentFemale,
        CharacterId::ResidentMale,
        CharacterId::Caregiver,
        CharacterId::ResidentFemale2,
        CharacterId::ResidentMale2,
        CharacterId::ResidentFemale3,
        CharacterId::CaregiverMale,
        CharacterId::Caregiver2,
    ];

    /// The manifest key and file stem.
    pub fn name(self) -> &'static str {
        match self {
            CharacterId::ResidentFemale => "resident_female",
            CharacterId::ResidentMale => "resident_male",
            CharacterId::Caregiver => "caregiver",
            CharacterId::ResidentFemale2 => "resident_female_2",
            CharacterId::ResidentMale2 => "resident_male_2",
            CharacterId::ResidentFemale3 => "resident_female_3",
            CharacterId::CaregiverMale => "caregiver_male",
            CharacterId::Caregiver2 => "caregiver_2",
        }
    }

    /// Whether the character is dressed as staff (plays the staff clips).
    pub fn is_staff(self) -> bool {
        STAFF.contains(&self)
    }

    pub fn from_name(name: &str) -> Option<CharacterId> {
        CharacterId::ALL.into_iter().find(|c| c.name() == name)
    }
}

/// Levels of detail in the asset set. The IR renderer uses LOD0 (full
/// detail); the website picks a level per view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lod {
    Lod0,
    Lod1,
    Lod2,
}

impl Lod {
    pub fn file(self, c: CharacterId) -> String {
        match self {
            Lod::Lod0 => format!("{}.glb", c.name()),
            Lod::Lod1 => format!("{}_lod1.glb", c.name()),
            Lod::Lod2 => format!("{}_lod2.glb", c.name()),
        }
    }
}

/// Stable 32-bit FNV-1a hash over UTF-16 code units (the website's
/// `hashString`, so recordings without poses pick the same character).
pub fn hash_id(text: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for u in text.encode_utf16() {
        h ^= u as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// The character drawn for a person: staff one of `STAFF`, residents and
/// visitors one of `RESIDENTS`, fixed per id by its hash (the same person
/// looks the same in every view and every recording).
pub fn character_for(id: &str, role: Role) -> CharacterId {
    let pool: &[CharacterId] = if role == Role::Staff { &STAFF } else { &RESIDENTS };
    pool[(hash_id(id) % pool.len() as u32) as usize]
}

/// Clip names carried by every character file.
pub const CLIPS: [&str; 16] = [
    "LyingInBed",
    "LyingLeft",
    "LyingRight",
    "LyingProne",
    "SittingInBed",
    "SittingOnBedEdge",
    "SittingInChair",
    "Standing",
    "StandingUpright",
    "Walking",
    "WalkingBrisk",
    "WalkingWithAid",
    "Kneeling",
    "KneelToHelp",
    "SittingOnFloor",
    "LyingOnFloor",
];

/// Body region of a bone of the rig (MakeHuman game-engine names): "trunk"
/// (pelvis, spine, clavicles), "arm_l", "hand_l", "leg_l", "foot_l" and the
/// right-side ones, or "head" (neck, head, face).
pub fn body_region(bone: &str) -> &'static str {
    let side = |l: &'static str, r: &'static str| if bone.ends_with("_l") { l } else { r };
    let starts = |names: &[&str]| names.iter().any(|b| bone.starts_with(b));
    if starts(&["pelvis", "spine_", "clavicle_"]) {
        "trunk"
    } else if starts(&["upperarm", "lowerarm"]) {
        side("arm_l", "arm_r")
    } else if starts(&["hand", "thumb", "index", "middle", "ring", "pinky"]) {
        side("hand_l", "hand_r")
    } else if starts(&["thigh", "calf"]) {
        side("leg_l", "leg_r")
    } else if starts(&["foot", "ball"]) {
        side("foot_l", "foot_r")
    } else {
        "head"
    }
}

/// The clip a person plays now: their state's clip, and in bed the one for
/// the side they lie on (supine, left or right lateral decubitus, prone).
pub fn clip_for_person(p: &vigil_contract::PersonFrame) -> &'static str {
    use vigil_contract::LyingSide;
    match (p.truth_state, p.lying_side) {
        (PersonState::LyingInBed, LyingSide::Left) => "LyingLeft",
        (PersonState::LyingInBed, LyingSide::Right) => "LyingRight",
        (PersonState::LyingInBed, LyingSide::Prone) => "LyingProne",
        // Seated on the toilet: the chair sit at the seat's height (the
        // frame's support height) [D: there is no toilet clip yet, BODY-B].
        (PersonState::InBathroom, _) if p.posture == vigil_contract::Posture::Sitting => "SittingInChair",
        (state, _) => clip_for(state, p.role),
    }
}

/// The clip a state plays (assets/humans/INTEGRATION.md; staff use their own
/// stand, walk and kneel). In bed this is the supine clip; `clip_for_person`
/// adds the side.
pub fn clip_for(state: PersonState, role: Role) -> &'static str {
    let staff = role == Role::Staff;
    match state {
        PersonState::LyingInBed => "LyingInBed",
        PersonState::SittingInBed => "SittingInBed",
        PersonState::SittingOnBedEdge => "SittingOnBedEdge",
        PersonState::SittingInChair | PersonState::SittingInWheelchair | PersonState::InCommonArea => "SittingInChair",
        PersonState::Walking => {
            if staff {
                "WalkingBrisk"
            } else {
                "Walking"
            }
        }
        PersonState::WalkingWithAid => "WalkingWithAid",
        PersonState::Kneeling => {
            if staff {
                "KneelToHelp"
            } else {
                "Kneeling"
            }
        }
        PersonState::SittingOnFloor => "SittingOnFloor",
        PersonState::LyingOnFloor => "LyingOnFloor",
        PersonState::Standing | PersonState::InBathroom | PersonState::OutOfView => {
            if staff {
                "StandingUpright"
            } else {
                "Standing"
            }
        }
    }
}

pub fn is_walk(clip: &str) -> bool {
    matches!(clip, "Walking" | "WalkingBrisk" | "WalkingWithAid")
}

/// Seconds to cross-fade between two clips (INTEGRATION.md).
pub const CROSSFADE_S: f32 = 0.35;
/// Walk cycles never run faster than this multiple of their natural speed [D].
pub const MAX_WALK_TIME_SCALE: f32 = 2.5;
/// Heading follow rate, 1/s [D]: the figure turns toward the simulator's
/// heading exponentially, so a heading step (lying down, a state change)
/// becomes a turn instead of a snap.
pub const TURN_RATE: f32 = 8.0;
/// Ground-speed smoothing time constant, s [D].
pub const SPEED_TAU_S: f32 = 0.25;
/// A displacement faster than this is a jump (re-placement), not walking, m/s [D].
pub const JUMP_MPS: f32 = 6.0;
/// Stance fraction of the gait cycle used to measure stride (INTEGRATION.md).
pub const STANCE_FRACTION: f32 = 0.60;

/// Heading of the figure about the vertical (scene +Y) from the simulator's
/// yaw θ: the figure faces +Z in its file, θ faces world (cos θ, sin θ).
pub fn figure_yaw(sim_yaw: f32) -> f32 {
    sim_yaw + std::f32::consts::FRAC_PI_2
}

/// Turn `current` toward `target` along the shorter arc, exponentially at `rate` per second.
pub fn damp_angle(current: f32, target: f32, rate: f32, dt: f32) -> f32 {
    let delta = (target - current).sin().atan2((target - current).cos());
    current + delta * (1.0 - (-rate * dt).exp())
}

/// Exponential smoothing of a measured speed, ignoring jumps above `jump`.
pub fn smooth_speed(prev: f32, measured: f32, dt: f32, tau: f32, jump: f32) -> f32 {
    if !(dt > 0.0) || !measured.is_finite() || measured > jump {
        return prev;
    }
    prev + (measured - prev) * (1.0 - (-dt / tau).exp())
}

/// NIR surface kinds of the mesh parts, with the albedo keys of
/// `manifest.json` → `nirAlbedo` (tools/humans/characters.py).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    SkinLight,
    SkinDark,
    Cotton,
    Felt,
    Leather,
    HairSilver,
    HairDark,
    Eyes,
}

impl Surface {
    pub const ALL: [Surface; 8] = [
        Surface::SkinLight,
        Surface::SkinDark,
        Surface::Cotton,
        Surface::Felt,
        Surface::Leather,
        Surface::HairSilver,
        Surface::HairDark,
        Surface::Eyes,
    ];

    /// The `nirAlbedo` key in manifest.json.
    pub fn key(self) -> &'static str {
        match self {
            Surface::SkinLight => "skin_light",
            Surface::SkinDark => "skin_dark",
            Surface::Cotton => "cotton_dyed",
            Surface::Felt => "felt",
            Surface::Leather => "leather",
            Surface::HairSilver => "hair_silver",
            Surface::HairDark => "hair_dark",
            Surface::Eyes => "eyes",
        }
    }
}

impl Surface {
    /// The surface of a `nirAlbedo` key. Each character's mesh parts are
    /// mapped to these keys in manifest.json `surfaces` (written by
    /// tools/humans/surfaces.py from how characters.py dresses them), so the
    /// one definition of what a part is made of is characters.py.
    pub fn from_key(key: &str) -> Option<Surface> {
        Surface::ALL.into_iter().find(|s| s.key() == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_matches_the_website() {
        // web/src/lib/random.ts hashString("resident") and ("r1") computed with Math.imul.
        assert_eq!(hash_id(""), 0x811c_9dc5);
        assert_eq!(hash_id("a"), 0xe40c_292c);
        assert_eq!(hash_id("foobar"), 0xbf9c_f968);
    }

    #[test]
    fn staff_wear_the_staff_characters_and_residents_the_residents() {
        let mut seen = std::collections::HashSet::new();
        for i in 0..200 {
            let s = character_for(&format!("staff-{i}"), Role::Staff);
            let r = character_for(&format!("resident-{i}"), Role::Resident);
            assert!(s.is_staff() && !r.is_staff(), "{s:?} {r:?}");
            seen.insert(s);
            seen.insert(r);
        }
        // Every character is somebody (the hash spreads over each pool).
        assert_eq!(seen.len(), CharacterId::ALL.len());
        assert_eq!(character_for("staff-1", Role::Staff), character_for("staff-1", Role::Staff));
    }

    #[test]
    fn surfaces_round_trip_their_manifest_keys() {
        for s in Surface::ALL {
            assert_eq!(Surface::from_key(s.key()), Some(s));
        }
        assert_eq!(Surface::from_key("chrome"), None);
    }

    #[test]
    fn every_state_has_a_clip() {
        for s in [
            PersonState::LyingInBed,
            PersonState::SittingInBed,
            PersonState::SittingOnBedEdge,
            PersonState::SittingInChair,
            PersonState::SittingInWheelchair,
            PersonState::InCommonArea,
            PersonState::Standing,
            PersonState::Walking,
            PersonState::WalkingWithAid,
            PersonState::Kneeling,
            PersonState::SittingOnFloor,
            PersonState::LyingOnFloor,
            PersonState::InBathroom,
            PersonState::OutOfView,
        ] {
            for r in [Role::Resident, Role::Staff] {
                assert!(CLIPS.contains(&clip_for(s, r)));
            }
        }
    }

    #[test]
    fn damping_takes_the_short_way() {
        let a = damp_angle(3.0, -3.0, 8.0, 10.0);
        assert!((a - (2.0 * std::f32::consts::PI - 3.0)).abs() < 1e-3, "{a}");
    }
}
