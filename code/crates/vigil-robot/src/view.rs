//! What the robot knows about the room at one instant.

use vigil_core::state::PersonState;
use vigil_nav::Pose2;

#[derive(Clone, Copy, Debug)]
pub struct WorldView {
    pub t: f32,
    pub robot: Pose2,
    /// Resident pelvis position and confirmed state (from the room node's perception).
    pub resident_pos: [f32; 2],
    pub resident_state: Option<PersonState>,
    /// Walking-aid position as the room node's camera last perceived it
    /// (its heading is not perceived: the mission takes the parked heading).
    pub walker_pos: [f32; 2],
    /// How far `walker_pos` may be from the aid, m: the bound the room node
    /// stated with it (vigil-perception `position_error_m`). At an aid place
    /// it is the commissioning calibration's: 99 % of the fit nights' errors
    /// at rest, 99.7–99.9 % on the same scenes with fresh sensor noise, but
    /// 31.9 % at the bedside on held-out routine nights, and less where the
    /// resident gets up beside the aid (docs/ROBOT_SENSORS.md, "the
    /// commissioning calibration"; audit D-30). The robot keeps this clear of
    /// its routes around the aid.
    pub walker_bound_m: f32,
    /// A carer is with the resident, as the staff app reports it.
    pub staff_present: bool,
    /// The resident's head on the floor plan, from the same perception as
    /// `resident_pos`, when the room node saw them lying on the floor: their
    /// body axis runs from `resident_pos` towards it. None: not known (the
    /// fall standoff is then planned without it, crate::mission).
    pub resident_head_pos: Option<[f32; 2]>,
}
