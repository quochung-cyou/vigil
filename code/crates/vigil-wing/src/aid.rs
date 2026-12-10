//! The residents' hands on the walking aid (#79 (b)), in wing coordinates:
//! where it is held, where one stands to take hold of it, and where each
//! resident leaves it at the bed (docs/RESIDENTS.md has the sources).
//!
//! - Sitting down, the resident backs up to the bed or chair with the walker
//!   in front, lets go and sits: it stays in front of the seat.
//! - At the bed, a resident whose habit is `AidParking::Bedside` then slides
//!   it, still seated, to the care plan's place beside the bed.
//! - Getting up, they slide it in front of them while seated, push up from
//!   the seat without pulling on it, and take hold once standing.
//! - Standing anywhere else (out of the bathroom, up from the floor), they
//!   step to it and take hold.
//!
//! The World moves it (vigil_world::AidMove), each move at most its mover's
//! bound; the residents only say what their hands do.

use vigil_day::residents::AidParking;
use vigil_nav::Pose2;
use vigil_world::world::{AID_AT_M, AID_AT_RAD, AID_REACH_M, GRIP_OFFSET_M};

/// How fast a seated resident slides the walker by hand, m/s [D: no source
/// gives it; slower than any resident walks (0.30-0.60 m/s), as the arms do
/// it, not the legs]. The World holds it to `v_carry`.
pub const SEATED_SLIDE_M_S: f32 = 0.2;

/// What the resident's hands do with the walking aid this step (wing frame).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum Hands {
    /// Not touching it.
    #[default]
    Off,
    /// On its grips, standing or walking.
    Grip,
    /// Seated, sliding it toward this pose.
    Slide(Pose2),
}

/// Where the walker is held by someone standing at `pos` facing `yaw`: its
/// centre `GRIP_OFFSET_M` ahead, facing the same way.
pub fn grip_pose(pos: [f32; 2], yaw: f32) -> Pose2 {
    let (s, c) = yaw.sin_cos();
    Pose2 { x: pos[0] + GRIP_OFFSET_M * c, y: pos[1] + GRIP_OFFSET_M * s, yaw }
}

/// Where one stands, and faces, to take hold of a walker at `w`.
pub fn grip_point(w: Pose2) -> ([f32; 2], f32) {
    let (s, c) = w.yaw.sin_cos();
    ([w.x - GRIP_OFFSET_M * c, w.y - GRIP_OFFSET_M * s], w.yaw)
}

/// The walker is at `target`, within the World's own tolerances.
pub fn at(w: Pose2, target: Pose2) -> bool {
    (w.x - target.x).hypot(w.y - target.y) <= AID_AT_M && vigil_nav::geom::wrap(w.yaw - target.yaw).abs() <= AID_AT_RAD
}

/// Within reach of a pelvis at `pos` (the World's rule, `AID_REACH_M`).
pub fn within_reach(w: Pose2, pos: [f32; 2]) -> bool {
    (w.x - pos[0]).hypot(w.y - pos[1]) <= AID_REACH_M
}

/// `yaw` turned toward `to` by at most `max_rad`.
pub fn turn_toward(yaw: f32, to: f32, max_rad: f32) -> f32 {
    let d = vigil_nav::geom::wrap(to - yaw);
    if d.abs() <= max_rad {
        to
    } else {
        vigil_nav::geom::wrap(yaw + max_rad.copysign(d))
    }
}

/// One step of taking hold of the walker, standing at `pos` facing `yaw`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Take {
    /// At its grip point, facing its way: hands on the grips.
    Hold,
    /// Within reach: step there (the pelvis at walking speed, `transfer`) and turn.
    Step { pos: [f32; 2], yaw: f32 },
    /// Out of reach, or no walker to take.
    OutOfReach,
}

/// Taking hold of `walker` (None: there is none to take) from `pos` facing `yaw`,
/// turning at most `max_turn_rad` this step.
pub fn take_hold(pos: [f32; 2], yaw: f32, walker: Option<Pose2>, max_turn_rad: f32) -> Take {
    let Some(w) = walker.filter(|w| within_reach(*w, pos)) else {
        return Take::OutOfReach;
    };
    let (point, facing) = grip_point(w);
    let there = (point[0] - pos[0]).hypot(point[1] - pos[1]) <= AID_AT_M;
    if there && vigil_nav::geom::wrap(facing - yaw).abs() <= AID_AT_RAD {
        Take::Hold
    } else {
        Take::Step { pos: point, yaw: turn_toward(yaw, facing, max_turn_rad) }
    }
}

/// Where a resident leaves the walker at the bed for the night: in front of
/// them where they sat (the grip pose of the standing point, facing away
/// from the bed), or the care plan's place beside the bed with the heading
/// the robot parks it at. `standing`, `edge_yaw`, `bedside` and
/// `bedside_yaw` are in the frame the answer is wanted in.
pub fn bed_place(parking: AidParking, standing: [f32; 2], edge_yaw: f32, bedside: [f32; 2], bedside_yaw: f32) -> Pose2 {
    match parking {
        AidParking::InFront => grip_pose(standing, edge_yaw),
        AidParking::Bedside => Pose2 { x: bedside[0], y: bedside[1], yaw: bedside_yaw },
    }
}

/// The tests' stand-in for the World's walking aid (vigil_world World,
/// step_objects): it moves only as a resident's hands say, at most their
/// bound per step, turning at the walk's rate, and the World's reach rule
/// is asserted when a move starts. The wing's runs (sim.rs) use the World.
#[cfg(test)]
pub(crate) struct TestWalker {
    pub w: Pose2,
    hands: Hands,
}

#[cfg(test)]
impl TestWalker {
    pub fn at(w: Pose2) -> TestWalker {
        TestWalker { w, hands: Hands::Off }
    }

    /// One step for a resident at `pos` facing `yaw` walking at `walk_m_s`.
    pub fn step(&mut self, hands: Hands, pos: [f32; 2], yaw: f32, walk_m_s: f32, dt: f32) {
        let starts = std::mem::discriminant(&hands) != std::mem::discriminant(&self.hands);
        self.hands = hands;
        let (to, v) = match hands {
            Hands::Off => return,
            Hands::Grip => (grip_pose(pos, yaw), vigil_world::world::v_carry(walk_m_s)),
            Hands::Slide(to) => (to, SEATED_SLIDE_M_S),
        };
        assert!(!starts || within_reach(self.w, pos), "{hands:?} from beyond reach: walker {:?}, pelvis {pos:?}", self.w);
        let (dx, dy) = (to.x - self.w.x, to.y - self.w.y);
        let (d, s) = (dx.hypot(dy), v * dt);
        (self.w.x, self.w.y) = if d <= s { (to.x, to.y) } else { (self.w.x + dx / d * s, self.w.y + dy / d * s) };
        self.w.yaw = turn_toward(self.w.yaw, to.yaw, vigil_world::walk::TURN_RATE_RAD_S * dt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grip_point_of_a_grip_pose_is_where_one_stood() {
        let g = grip_pose([1.3, 1.95], -core::f32::consts::FRAC_PI_2);
        assert!((g.x - 1.3).abs() < 1e-6 && (g.y - 1.55).abs() < 1e-6);
        let (p, yaw) = grip_point(g);
        assert!((p[0] - 1.3).abs() < 1e-6 && (p[1] - 1.95).abs() < 1e-6 && yaw == g.yaw);
    }

    #[test]
    fn both_bed_places_are_within_reach_of_the_bed_edge() {
        let p = vigil_world::apartment::build().places;
        let edge_yaw = -core::f32::consts::FRAC_PI_2;
        let yaw = vigil_world::world::aid_bedside_yaw(&p);
        for parking in [AidParking::InFront, AidParking::Bedside] {
            let w = bed_place(parking, p.standing_at_bed, edge_yaw, p.aid_bedside, yaw);
            assert!(within_reach(w, p.bed_edge), "{parking:?} at {w:?}");
        }
        assert!(SEATED_SLIDE_M_S <= vigil_world::world::v_carry(0.30), "the slowest walker's bound");
    }
}
