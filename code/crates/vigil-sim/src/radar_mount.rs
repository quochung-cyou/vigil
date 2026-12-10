//! Where the ceiling breathing radar is installed, decided at commissioning
//! from the bed alone (never from where a person happens to lie).
//!
//! Design decision [D], with its reasons:
//! - The radar is a unit of its own on the ceiling above the bed, not inside
//!   the room node in the corner. In the hackathon build the A121 sits on an
//!   XE121 board on the node's SPI bus (docs/PLAN.md §16), and SPI does not
//!   span the 3–4 m from a corner node to the bed. From the corner the chest
//!   would also be at about 4 m (SNR falls as R^-4: about 16 dB worse than
//!   at 1.6 m) and seen at about 65° from vertical, where a supine chest's
//!   vertical motion projects onto the line of sight by cos 65° ≈ 0.42.
//!   The above-bed unit reaches the node over a cable run along the ceiling;
//!   the cable type is HARDWARE's (hardware/robot is the robot only).
//! - It points straight down at the nominal chest of an adult lying supine
//!   with the head at the head end: (1 - 0.720) H below the top of the head
//!   (nipple level 0.720 H, Drillis & Contini as tabulated in Winter,
//!   Biomechanics and Motor Control of Human Movement, Fig. 4.1) [P], with
//!   H = 1.70 m [D] and the head 0.10 m from the head end (pillow) [D].
//! - Housing depth: the antenna is 0.02 m below the ceiling [D].

use crate::vec3::V3;

/// Nipple-level height as a fraction of stature (Drillis & Contini via Winter) [P].
pub const CHEST_FRACTION_OF_STATURE: f64 = 0.720;
/// Reference stature for commissioning [D].
pub const COMMISSIONING_STATURE_M: f64 = 1.70;
/// Top of the head to the head end of the mattress [D].
pub const HEAD_TO_HEAD_END_M: f64 = 0.10;
/// Antenna below the ceiling plane [D].
pub const HOUSING_DEPTH_M: f64 = 0.02;

/// A bed as the installer sees it: footprint, height and which end the head goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BedFootprint {
    /// Centre of the footprint on the floor plan, m.
    pub centre: [f64; 2],
    /// Unit vector along the bed's long axis pointing from the head end to the foot end.
    pub head_to_foot: [f64; 2],
    pub length_m: f64,
    pub width_m: f64,
    /// Mattress top above the floor, m.
    pub mattress_m: f64,
}

/// Commissioned pose of the ceiling radar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CeilingRadarMount {
    pub pos: V3,
    /// Point the boresight passes through (the nominal chest).
    pub aim: V3,
}

/// Distance from the head end of the mattress to the nominal chest, m.
pub fn nominal_chest_from_head_end_m() -> f64 {
    HEAD_TO_HEAD_END_M + (1.0 - CHEST_FRACTION_OF_STATURE) * COMMISSIONING_STATURE_M
}

/// The commissioned mount above `bed` under a ceiling at `ceiling_m`.
pub fn above_bed(bed: &BedFootprint, ceiling_m: f64) -> CeilingRadarMount {
    let [ux, uy] = bed.head_to_foot;
    let head_end = [bed.centre[0] - ux * bed.length_m / 2.0, bed.centre[1] - uy * bed.length_m / 2.0];
    let d = nominal_chest_from_head_end_m();
    let x = head_end[0] + ux * d;
    let y = head_end[1] + uy * d;
    // Nominal chest height: mattress plus the supine chest above it (0.18 m, the
    // torso model the world uses for a lying person) [D].
    let aim = V3::new(x, y, bed.mattress_m + 0.18);
    CeilingRadarMount { pos: V3::new(x, y, ceiling_m - HOUSING_DEPTH_M), aim }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_is_above_the_bed_axis_at_the_nominal_chest() {
        let bed = BedFootprint { centre: [1.15, 2.75], head_to_foot: [1.0, 0.0], length_m: 2.05, width_m: 0.95, mattress_m: 0.55 };
        let m = above_bed(&bed, 2.40);
        assert!((m.pos.y - 2.75).abs() < 1e-12);
        let from_head = m.pos.x - (1.15 - 2.05 / 2.0);
        assert!((from_head - (0.10 + 0.28 * 1.70)).abs() < 1e-9);
        assert!((m.pos.z - 2.38).abs() < 1e-12);
        assert!(m.aim.z < m.pos.z);
    }
}
