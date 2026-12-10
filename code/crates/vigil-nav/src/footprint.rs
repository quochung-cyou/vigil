//! A body's footprint on the floor: a union of convex parts in its own
//! frame (x ahead, y to the left, the origin at the point it turns about),
//! each with its own margin. A resident with a walker is their body's disc
//! and the walker's box. The caller builds the parts; this module holds no
//! numbers of any body.
//!
//! A part's margin is how much clearance it needs beyond the planner's
//! own margin.

use crate::geom::Pose2;
use crate::shape::{Disc, Rect, Shape};

/// A part's shape, in the body frame.
#[derive(Clone, Debug, PartialEq)]
pub enum PartShape {
    Rect(Rect),
    Disc(Disc),
}

/// One convex part of a footprint and the margin it needs, m (on top of the
/// planner's margin).
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub shape: PartShape,
    pub margin_m: f32,
}

impl Part {
    /// A rectangle centred at `c` (body frame), turned `yaw`, with half sides `half`.
    pub fn rect(c: [f32; 2], yaw: f32, half: [f32; 2], margin_m: f32) -> Part {
        Part { shape: PartShape::Rect(Rect { c, yaw, half }), margin_m }
    }

    /// A disc centred at `c` (body frame).
    pub fn disc(c: [f32; 2], r: f32, margin_m: f32) -> Part {
        Part { shape: PartShape::Disc(Disc { c, r }), margin_m }
    }

    /// The farthest any of its points is from `p`, m.
    pub fn reach_from(&self, p: [f32; 2]) -> f32 {
        match &self.shape {
            PartShape::Rect(r) => r.corners().iter().map(|q| crate::geom::dist(*q, p)).fold(0.0f32, f32::max),
            PartShape::Disc(d) => crate::geom::dist(d.c, p) + d.r,
        }
    }

    /// Signed distance from `p` (body frame) to the part: negative inside.
    pub fn distance_to(&self, p: [f32; 2]) -> f32 {
        match &self.shape {
            PartShape::Rect(r) => r.distance_to(p),
            PartShape::Disc(d) => d.distance_to(p),
        }
    }

    fn valid(&self) -> bool {
        let finite = |v: &[f32]| v.iter().all(|x| x.is_finite());
        let shape = match &self.shape {
            PartShape::Rect(r) => finite(&[r.c[0], r.c[1], r.yaw]) && r.half[0] > 0.0 && r.half[1] > 0.0 && finite(&r.half),
            PartShape::Disc(d) => finite(&d.c) && d.r > 0.0 && d.r.is_finite(),
        };
        shape && self.margin_m >= 0.0 && self.margin_m.is_finite()
    }
}

/// A part in the world frame, at a pose.
#[derive(Clone, Debug, PartialEq)]
pub enum WorldPart {
    Rect(Rect),
    Disc(Disc),
}

/// Why a footprint was refused.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FootprintError {
    /// No parts.
    Empty,
    /// Part `n` has a non-positive or non-finite size, or a negative margin.
    BadPart(usize),
}

/// The footprint: its parts and the radii the planner's broad phase uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Footprint {
    parts: Vec<Part>,
    margins: Vec<f32>,
    r_inscribed: f32,
    rot_reach: f32,
    clear_reach: f32,
    block_reach: Option<f32>,
}

impl Footprint {
    /// The union of `parts`.
    pub fn new(parts: Vec<Part>) -> Result<Footprint, FootprintError> {
        if parts.is_empty() {
            return Err(FootprintError::Empty);
        }
        if let Some(i) = parts.iter().position(|p| !p.valid()) {
            return Err(FootprintError::BadPart(i));
        }
        let o = [0.0, 0.0];
        let margins: Vec<f32> = parts.iter().map(|p| p.margin_m).collect();
        let reach: Vec<f32> = parts.iter().map(|p| p.reach_from(o)).collect();
        // A disc turns into itself about its centre, so only its centre moves
        // when the body turns; every other part's farthest point does.
        let rot_reach = parts
            .iter()
            .zip(&reach)
            .map(|(p, &r)| match &p.shape {
                PartShape::Disc(d) => crate::geom::dist(d.c, o),
                _ => r,
            })
            .fold(0.0, f32::max);
        let clear_reach = reach.iter().zip(&margins).map(|(r, m)| r + m).fold(0.0, f32::max);
        // Each part's largest disc about the origin (its depth there), and,
        // over the parts that hold the origin, that radius plus the part's margin.
        let inner: Vec<f32> = parts.iter().map(|p| -p.distance_to(o)).collect();
        let r_inscribed = inner.iter().copied().fold(0.0, f32::max);
        let block_reach = inner.iter().zip(&margins).filter(|(i, _)| **i > 0.0).map(|(i, m)| i + m).reduce(f32::max);
        Ok(Footprint { parts, margins, r_inscribed, rot_reach, clear_reach, block_reach })
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// Each part's margin, m, in part order.
    pub fn margins(&self) -> &[f32] {
        &self.margins
    }

    /// The largest disc about its origin inside one of its parts, m.
    pub fn r_inscribed(&self) -> f32 {
        self.r_inscribed
    }

    /// Turning moves no point of it (it is discs about its origin).
    pub fn rotation_invariant(&self) -> bool {
        self.rot_reach <= 1e-6
    }

    /// The farthest a point of it that moves when it turns is from the
    /// origin, m: the slack changes by at most |translation| + this · |turn|.
    pub fn rot_reach(&self) -> f32 {
        self.rot_reach
    }

    /// Over its parts, reach plus margin: farther than this from every
    /// obstacle, the footprint is clear at any heading.
    pub fn clear_reach(&self) -> f32 {
        self.clear_reach
    }

    /// Over the parts that hold a disc about the origin, that disc's radius
    /// plus the part's margin: nearer than this to an obstacle, the
    /// footprint is in contact at any heading. None if no part holds the origin.
    pub fn block_reach(&self) -> Option<f32> {
        self.block_reach
    }

    /// Its parts in the world frame at `pose`.
    pub fn at(&self, pose: Pose2) -> Vec<WorldPart> {
        let (s, c) = pose.yaw.sin_cos();
        self.parts
            .iter()
            .map(|p| match &p.shape {
                PartShape::Rect(r) => WorldPart::Rect(Rect { c: to_world(pose, s, c, r.c), yaw: r.yaw + pose.yaw, half: r.half }),
                PartShape::Disc(d) => WorldPart::Disc(Disc { c: to_world(pose, s, c, d.c), r: d.r }),
            })
            .collect()
    }

    /// Its slack to one shape at `pose`: over its parts, the gap less the
    /// part's margin (negative in contact), m.
    pub fn slack_to(&self, pose: Pose2, o: &Shape) -> f32 {
        self.at(pose).iter().zip(&self.margins).map(|(p, m)| world_gap(p, o) - m).fold(f32::INFINITY, f32::min)
    }
}

pub(crate) fn to_world(pose: Pose2, s: f32, c: f32, p: [f32; 2]) -> [f32; 2] {
    [pose.x + c * p[0] - s * p[1], pose.y + s * p[0] + c * p[1]]
}

/// The gap between a world-frame part and an obstacle.
pub(crate) fn world_gap(p: &WorldPart, o: &Shape) -> f32 {
    match p {
        WorldPart::Rect(r) => Shape::Rect(*r).gap(o),
        WorldPart::Disc(d) => Shape::Disc(*d).gap(o),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A resident with a walker: the body's disc and the walker's box ahead.
    fn person() -> Footprint {
        Footprint::new(vec![Part::disc([0.0, 0.0], 0.22, 0.0), Part::rect([0.40, 0.0], 0.0, [0.30, 0.275], 0.0)]).unwrap()
    }

    #[test]
    fn its_radii_are_the_far_corner_and_the_body_disc() {
        let f = person();
        // The box spans x 0.10 to 0.70: its far corner (0.70, ±0.275) moves
        // when the body turns; the disc, centred on the origin, does not.
        assert!((f.rot_reach() - 0.70f32.hypot(0.275)).abs() < 1e-6 && !f.rotation_invariant(), "{}", f.rot_reach());
        assert!((f.r_inscribed() - 0.22).abs() < 1e-6);
        assert_eq!(f.block_reach(), Some(0.22));
        assert!(Footprint::new(vec![Part::disc([0.0, 0.0], 0.22, 0.0)]).unwrap().rotation_invariant());
        assert_eq!(Footprint::new(vec![]), Err(FootprintError::Empty));
        assert_eq!(Footprint::new(vec![Part::disc([0.0, 0.0], -0.1, 0.0)]), Err(FootprintError::BadPart(0)));
    }
}
