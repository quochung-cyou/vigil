//! The room's own frame, where the walker is located (ledger N-55).
//!
//! The walker fit (`walker::fit`, `walker::fit_with`) is not independent of
//! the frame its inputs are given in:
//! - its coarse search samples headings over a half turn from 0 in that frame,
//!   and the reference walker's front and back differ;
//! - its visibility lattice (`walker::Visibility`) is anchored at the
//!   furniture's low corner in that frame.
//! Given the same room in a frame turned by π, in the attribution test, the
//! same walker's fitted centre moved up to 0.554 m (one leg marked, no
//! furniture; ledger N-55). So the perceiver locates the walker in the room's own frame,
//! the one its walker place bounds were measured in, whatever frame it is set
//! up in: the calibration and the furniture go into the room frame, and the
//! fit's centre comes back out. In the room's own frame (the identity) nothing
//! is mapped: the very same inputs are used.

use crate::calib::{Calibration, V};
use crate::walker::Occluder;

/// Where the room's own frame lies in the frame the perceiver is set up in:
/// setup = origin + R(yaw) · room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoomFrame {
    pub origin: [f64; 2],
    pub yaw_rad: f64,
}

impl RoomFrame {
    /// The perceiver is set up in the room's own frame.
    pub const IDENTITY: RoomFrame = RoomFrame { origin: [0.0, 0.0], yaw_rad: 0.0 };

    /// A room frame, refused unless every number is finite.
    pub fn new(origin: [f64; 2], yaw_rad: f64) -> Result<Self, String> {
        if origin.iter().chain(std::iter::once(&yaw_rad)).all(|v| v.is_finite()) {
            Ok(RoomFrame { origin, yaw_rad })
        } else {
            Err(format!("the room frame at {origin:?}, yaw {yaw_rad} rad is not finite"))
        }
    }

    pub fn is_identity(&self) -> bool {
        *self == Self::IDENTITY
    }

    /// sin and cos of the yaw, exact at quarter turns.
    fn sin_cos(&self) -> (f64, f64) {
        let (s, c) = self.yaw_rad.sin_cos();
        let snap = |v: f64| if v.abs() < 1e-12 { 0.0 } else if (v.abs() - 1.0).abs() < 1e-12 { v.signum() } else { v };
        (snap(s), snap(c))
    }

    /// A point of the setup frame in the room frame.
    pub fn to_room(&self, p: [f64; 2]) -> [f64; 2] {
        let (s, c) = self.sin_cos();
        let (dx, dy) = (p[0] - self.origin[0], p[1] - self.origin[1]);
        [c * dx + s * dy, -s * dx + c * dy]
    }

    /// A direction of the setup frame in the room frame (turned only).
    pub fn dir_to_room(&self, v: V) -> V {
        let (s, c) = self.sin_cos();
        [c * v[0] + s * v[1], -s * v[0] + c * v[1], v[2]]
    }

    /// A point of the room frame in the setup frame.
    pub fn to_setup(&self, p: [f64; 2]) -> [f64; 2] {
        let (s, c) = self.sin_cos();
        [self.origin[0] + c * p[0] - s * p[1], self.origin[1] + s * p[0] + c * p[1]]
    }

    /// The camera's calibration in the room frame: its position moved, its axes turned.
    pub fn calibration_in_room(&self, c: &Calibration) -> Calibration {
        if self.is_identity() {
            return *c;
        }
        let p = self.to_room([c.position[0], c.position[1]]);
        Calibration {
            position: [p[0], p[1], c.position[2]],
            axis: self.dir_to_room(c.axis),
            right: self.dir_to_room(c.right),
            down: self.dir_to_room(c.down),
            ..*c
        }
    }

    /// A piece of furniture in the room frame: its centre moved, its heading turned.
    pub fn occluder_in_room(&self, o: &Occluder) -> Occluder {
        if self.is_identity() {
            return *o;
        }
        let p = self.to_room([o.centre[0] as f64, o.centre[1] as f64]);
        Occluder { centre: [p[0] as f32, p[1] as f32], size: o.size, yaw: (o.yaw as f64 - self.yaw_rad) as f32 }
    }

    /// A floor point the walker fit found (room frame) in the setup frame.
    pub fn centre_to_setup(&self, p: [f32; 2]) -> [f32; 2] {
        if self.is_identity() {
            return p;
        }
        let q = self.to_setup([p[0] as f64, p[1] as f64]);
        [q[0] as f32, q[1] as f32]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_and_directions_go_into_the_room_and_back() {
        let f = RoomFrame::new([19.4, 4.72], std::f64::consts::PI).unwrap();
        // A half turn is exact: the room's (1, 2) is the setup's (18.4, 2.72).
        let q = f.to_setup([1.0, 2.0]);
        assert!((q[0] - 18.4).abs() < 1e-12 && (q[1] - 2.72).abs() < 1e-12, "{q:?}");
        assert_eq!(f.dir_to_room([1.0, 0.0, -1.0]), [-1.0, 0.0, -1.0]);
        for f in [f, RoomFrame::new([5.0, -2.0], 0.3).unwrap(), RoomFrame::new([-3.0, 11.0], 1.7).unwrap()] {
            let p = [2.85, 1.15];
            let back = f.to_room(f.to_setup(p));
            assert!((back[0] - p[0]).abs() < 1e-12 && (back[1] - p[1]).abs() < 1e-12, "{f:?}: {back:?}");
        }
        assert!(RoomFrame::new([f64::NAN, 0.0], 0.0).is_err());
        assert!(RoomFrame::new([0.0, 0.0], f64::INFINITY).is_err());
    }

    #[test]
    fn the_identity_maps_nothing() {
        let i = RoomFrame::IDENTITY;
        let o = Occluder { centre: [2.2, 0.55], size: [0.8, 0.8, 0.9], yaw: 0.1 };
        assert_eq!(i.occluder_in_room(&o), o);
        assert_eq!(i.centre_to_setup([1.0e-7, 3.3]), [1.0e-7, 3.3]);
    }
}
