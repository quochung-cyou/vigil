//! The home's people as the contract describes them (posture and true
//! state), in wing coordinates: the residents and the night staff, for the
//! wing's frames and, moved into an apartment's frame, for its sensors.

use crate::resident::WingResident;
use crate::staff::StaffMember;
use vigil_contract::{LyingSide, PersonFrame, Posture};
use vigil_core::state::{PersonState, Role};
use vigil_sim::respiration::BodyPosition;

/// How a resident lies in bed, from the behaviour model's body position (the
/// one that also sets the respiration context, so the drawn pose and the
/// breathing split agree). Seated and upright are not lying: Supine, unread.
pub fn lying_side(p: BodyPosition) -> LyingSide {
    match p {
        BodyPosition::Supine | BodyPosition::Seated | BodyPosition::Upright => LyingSide::Supine,
        BodyPosition::LeftLateral => LyingSide::Left,
        BodyPosition::RightLateral => LyingSide::Right,
        BodyPosition::Prone => LyingSide::Prone,
    }
}

/// A staff member's posture and state for frames and sensors. The contract
/// has no kneeling posture: a crouch is drawn as sitting. The poses are
/// vigil-world `kneel`'s, the ones its rules and the walks to her are checked in.
pub fn staff_pose(walking: bool, kneeling: bool) -> (Posture, PersonState) {
    if walking {
        vigil_world::kneel::WALK_POSE
    } else if kneeling {
        vigil_world::kneel::KNEEL_POSE
    } else {
        vigil_world::kneel::STAND_POSE
    }
}

/// A resident now, in wing coordinates.
pub fn resident_frame(r: &WingResident) -> PersonFrame {
    PersonFrame {
        id: r.id.clone(),
        role: Role::Resident,
        position: r.pos,
        yaw_rad: r.yaw,
        support_height_m: r.support_m,
        posture: r.posture,
        truth_state: r.state,
        breath_m: r.breathing.chest_m(0.0) as f32,
        breath_abdomen_m: r.breathing.abdomen_m(0.0) as f32,
        lying_side: lying_side(r.breathing.position),
        duvet: Default::default(),
        body: None,
    }
}

/// A resident lying on the floor as they will be once helped to sit up where
/// they lie (`resident::sat_up_from_floor`), in wing coordinates; None if
/// they are not lying on the floor.
pub fn sat_up_pose(r: &WingResident) -> Option<PersonFrame> {
    (r.state == PersonState::LyingOnFloor).then(|| {
        let (posture, truth_state, yaw_rad) = crate::resident::sat_up_from_floor(r.yaw);
        PersonFrame { posture, truth_state, yaw_rad, ..resident_frame(r) }
    })
}

/// A staff member now, in wing coordinates.
pub fn staff_frame(m: &StaffMember) -> PersonFrame {
    let (posture, state) = staff_pose(m.walking, m.kneeling());
    PersonFrame {
        id: m.id.clone(),
        role: Role::Staff,
        position: m.pos,
        yaw_rad: m.yaw,
        support_height_m: 0.0,
        posture,
        truth_state: state,
        breath_m: 0.0,
        breath_abdomen_m: 0.0,
        lying_side: Default::default(),
        duvet: Default::default(),
        body: None,
    }
}
