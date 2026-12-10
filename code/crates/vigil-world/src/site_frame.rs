//! The site frame (ledger N-32, CAREHOME's (c)): where an
//! apartment's World, which runs in the standard apartment's own frame
//! (crate::apartment), meets the product, which runs in the frame its site
//! plan and confirmed map are drawn in.
//!
//! [`Placement`] is the rigid placement of the standard apartment in the
//! wing, the one transform (moved here from vigil-wing, which re-exports it):
//! wing = origin + R(yaw) · local, with yaw 0 (west row) or π (east row,
//! entry door facing the corridor). Rotation, not mirroring, so furniture
//! keeps its handedness and the seat convention (front = local −y) holds.
//! The wing's frame is the demo's site frame: each apartment's floor plan is
//! the wing layout's elements with its id prefix.
//!
//! [`SiteFrame`] is the adapter a World maps through:
//! - R1: it is built from the caller's placement (`AptSetup::site_from_apartment`),
//!   which has no default;
//! - R3: it refuses a placement not turned by a multiple of π/2, by
//!   Placement's own snap (sin and cos each within 1e-6 of −1, 0 or 1), with a
//!   message naming the yaw. A grid is moved by an index map and a new origin,
//!   never resampled;
//! - R2 and R4: what the World builds itself goes out through it (`to_site_*`):
//!   the camera's calibration, the room context, the exits, the room view,
//!   the scripted and initial perception. What the product sends it (its
//!   commissioning message, the room node's outputs) goes on to the product untouched;
//! - R5: what comes back for the World's recording and scoring only is
//!   mapped back (`to_apartment_*`): perception frame positions, the robot's
//!   pose estimate, path and planning grid, and the mission's first waiting place.

use crate::resident::body_points::TorsoPoints;
use vigil_contract::{DoorLeaf, Furniture, Layout, Opening, PerceptionFrame, PersonFrame, Room, Wall, Zone};
use vigil_nav::geom::wrap;
use vigil_nav::{Grid, Pose2};
use vigil_nodes::perception_node::{CalibrationMsg, RoomContextMsg, RoomFrameMsg};
use vigil_sim::vec3::V3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub origin: [f32; 2],
    pub yaw: f32,
}

/// sin/cos with the exact values at multiples of π/2 (no 1e-7 drift in walls).
fn sin_cos(yaw: f32) -> (f32, f32) {
    let (s, c) = yaw.sin_cos();
    let snap = |v: f32| {
        if v.abs() < 1e-6 {
            0.0
        } else if (v.abs() - 1.0).abs() < 1e-6 {
            v.signum()
        } else {
            v
        }
    };
    (snap(s), snap(c))
}

impl Placement {
    pub fn identity() -> Self {
        Placement {
            origin: [0.0, 0.0],
            yaw: 0.0,
        }
    }

    pub fn to_wing(&self, p: [f32; 2]) -> [f32; 2] {
        let (s, c) = sin_cos(self.yaw);
        [
            self.origin[0] + c * p[0] - s * p[1],
            self.origin[1] + s * p[0] + c * p[1],
        ]
    }

    pub fn to_local(&self, p: [f32; 2]) -> [f32; 2] {
        let (s, c) = sin_cos(self.yaw);
        let (dx, dy) = (p[0] - self.origin[0], p[1] - self.origin[1]);
        [c * dx + s * dy, -s * dx + c * dy]
    }

    pub fn yaw_to_wing(&self, yaw: f32) -> f32 {
        wrap(yaw + self.yaw)
    }

    pub fn yaw_to_local(&self, yaw: f32) -> f32 {
        wrap(yaw - self.yaw)
    }

    pub fn pose_to_local(&self, p: Pose2) -> Pose2 {
        let [x, y] = self.to_local([p.x, p.y]);
        Pose2 {
            x,
            y,
            yaw: self.yaw_to_local(p.yaw),
        }
    }

    pub fn pose_to_wing(&self, p: Pose2) -> Pose2 {
        let [x, y] = self.to_wing([p.x, p.y]);
        Pose2 {
            x,
            y,
            yaw: self.yaw_to_wing(p.yaw),
        }
    }

    /// A person given in wing coordinates, in the apartment's frame.
    pub fn person_to_local(&self, p: PersonFrame) -> PersonFrame {
        PersonFrame {
            position: self.to_local(p.position),
            yaw_rad: self.yaw_to_local(p.yaw_rad),
            ..p
        }
    }

    /// A point in wing coordinates (z unchanged), in the apartment's frame.
    pub fn v3_to_local(&self, v: V3) -> V3 {
        let d = V3::new(v.x - self.origin[0] as f64, v.y - self.origin[1] as f64, v.z);
        self.dir_to_local(d)
    }

    /// A direction in wing coordinates, in the apartment's frame.
    pub fn dir_to_local(&self, v: V3) -> V3 {
        let (s, c) = sin_cos(self.yaw);
        let (s, c) = (s as f64, c as f64);
        V3::new(c * v.x + s * v.y, -s * v.x + c * v.y, v.z)
    }

    /// A point in the apartment's frame (z unchanged), in wing coordinates.
    pub fn v3_to_wing(&self, v: V3) -> V3 {
        let d = self.dir_to_wing(v);
        V3::new(self.origin[0] as f64 + d.x, self.origin[1] as f64 + d.y, d.z)
    }

    /// A direction in the apartment's frame, in wing coordinates.
    pub fn dir_to_wing(&self, v: V3) -> V3 {
        let (s, c) = sin_cos(self.yaw);
        let (s, c) = (s as f64, c as f64);
        V3::new(c * v.x - s * v.y, s * v.x + c * v.y, v.z)
    }

    /// The radar's view of a torso given in wing coordinates, in the apartment's frame.
    pub fn torso_to_local(&self, t: &TorsoPoints) -> TorsoPoints {
        TorsoPoints {
            chest: self.v3_to_local(t.chest),
            abdomen: self.v3_to_local(t.abdomen),
            normal: self.dir_to_local(t.normal),
        }
    }
}

/// The adapter between an apartment's own frame and its site frame (see the
/// module). It has no `Default`: the placement is always the caller's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SiteFrame {
    placement: Placement,
    /// The placement's turn in quarter turns, 0 to 3.
    quarter: u8,
}

impl SiteFrame {
    /// The adapter for `site_from_apartment`. Refused (R3): a turn that is
    /// not a multiple of π/2 by Placement's snap, and an origin or a yaw that
    /// is not finite. Nothing is ever resampled to fit another turn.
    pub fn new(site_from_apartment: Placement) -> Result<SiteFrame, String> {
        let Placement { origin, yaw } = site_from_apartment;
        if !yaw.is_finite() || !origin.iter().all(|v| v.is_finite()) {
            return Err(format!("the site-frame adapter refuses the placement at {origin:?}, yaw {yaw:e} rad: not finite"));
        }
        let quarter = match sin_cos(yaw) {
            (s, c) if s == 0.0 && c == 1.0 => 0,
            (s, c) if s == 1.0 && c == 0.0 => 1,
            (s, c) if s == 0.0 && c == -1.0 => 2,
            (s, c) if s == -1.0 && c == 0.0 => 3,
            _ => {
                return Err(format!(
                    "the site-frame adapter refuses yaw {yaw:e} rad: not a multiple of π/2 (sin and cos each within 1e-6 of -1, 0 or 1); a grid would have to be resampled, which it never is"
                ))
            }
        };
        Ok(SiteFrame { placement: site_from_apartment, quarter })
    }

    /// The placement it maps by.
    pub fn placement(&self) -> Placement {
        self.placement
    }

    /// Where the room's own frame (the apartment's, where its walker place
    /// bounds were measured) lies in this site frame, for the room node's
    /// walker fit (vigil-nodes `RoomFrameMsg`, ledger N-55): this placement,
    /// its turn an exact multiple of π/2.
    pub fn room_frame(&self) -> RoomFrameMsg {
        RoomFrameMsg {
            origin: [self.placement.origin[0] as f64, self.placement.origin[1] as f64],
            yaw_rad: self.quarter as f64 * std::f64::consts::FRAC_PI_2,
        }
    }

    // ---- out: apartment frame to site frame (R2, R4) ----

    pub fn to_site(&self, p: [f32; 2]) -> [f32; 2] {
        self.placement.to_wing(p)
    }

    pub fn to_site_yaw(&self, yaw: f32) -> f32 {
        self.placement.yaw_to_wing(yaw)
    }

    pub fn to_site_pose(&self, p: Pose2) -> Pose2 {
        self.placement.pose_to_wing(p)
    }

    pub fn to_site_polygon(&self, polygon: &[[f32; 2]]) -> Vec<[f32; 2]> {
        polygon.iter().map(|p| self.to_site(*p)).collect()
    }

    /// A direction (a vector between two points), turned only.
    pub fn to_site_dir(&self, v: [f32; 2]) -> [f32; 2] {
        let d = self.placement.dir_to_wing(V3::new(v[0] as f64, v[1] as f64, 0.0));
        [d.x as f32, d.y as f32]
    }

    /// The room node's camera calibration: its position moved, its axes turned.
    pub fn to_site_calibration(&self, c: CalibrationMsg) -> CalibrationMsg {
        let v = |a: [f64; 3]| V3::new(a[0], a[1], a[2]);
        let a = |v: V3| [v.x, v.y, v.z];
        CalibrationMsg {
            position: a(self.placement.v3_to_wing(v(c.position))),
            axis: a(self.placement.dir_to_wing(v(c.axis))),
            right: a(self.placement.dir_to_wing(v(c.right))),
            down: a(self.placement.dir_to_wing(v(c.down))),
            ..c
        }
    }

    /// The room node's room context: the bathroom door zone and where the
    /// resident stands up moved; each occluder's centre moved and its heading
    /// turned; each aid place moved, its correction (a vector) only turned.
    pub fn to_site_room(&self, r: RoomContextMsg) -> RoomContextMsg {
        RoomContextMsg {
            bathroom_door: self.to_site_polygon(&r.bathroom_door),
            standing_at_bed: self.to_site(r.standing_at_bed),
            occluders: r
                .occluders
                .iter()
                .map(|o| {
                    let [x, y] = self.to_site([o[0], o[1]]);
                    [x, y, o[2], o[3], o[4], self.to_site_yaw(o[5])]
                })
                .collect(),
            aid_place_bounds: r
                .aid_place_bounds
                .iter()
                .map(|q| {
                    let [x, y] = self.to_site([q[0], q[1]]);
                    let [cx, cy] = self.to_site_dir([q[3], q[4]]);
                    [x, y, q[2], cx, cy]
                })
                .collect(),
            ..r
        }
    }

    /// A grid moved into the site frame (R3): the same cells, by the
    /// placement's index map (the identity for no turn, (h−1−y, x) for a
    /// quarter turn, (w−1−x, h−1−y) for a half turn, (y, w−1−x) for three
    /// quarters; w and h swap for an odd turn), at the moved grid's lower
    /// corner. Never resampled.
    pub fn to_site_grid(&self, g: &Grid) -> Grid {
        let (o, r) = (g.origin, g.res);
        let (ew, eh) = (g.w as f32 * r, g.h as f32 * r);
        // The corner of the grid that lands lowest in both site axes, and the
        // moved grid's size in cells.
        let (corner, w, h) = match self.quarter {
            0 => ([o[0], o[1]], g.w, g.h),
            1 => ([o[0], o[1] + eh], g.h, g.w),
            2 => ([o[0] + ew, o[1] + eh], g.w, g.h),
            _ => ([o[0] + ew, o[1]], g.h, g.w),
        };
        let origin = self.to_site(corner);
        // Half a cell inside the last cell's far edge: exactly w x h cells
        // (as vigil-nodes GridMsg::to_grid rebuilds one).
        let max = [origin[0] + (w as f32 - 0.5) * r, origin[1] + (h as f32 - 0.5) * r];
        let mut out = Grid::new(origin, max, r);
        assert_eq!((out.w, out.h), (w, h), "the site-frame grid of {}x{} cells came out {}x{}", w, h, out.w, out.h);
        for y in 0..g.h {
            for x in 0..g.w {
                out.set(self.to_site_cell((x, y), g.w, g.h), g.occupied((x, y)));
            }
        }
        out
    }

    /// A layout placed in the site frame, every element's id prefixed with
    /// `apartment_id` ("apt-3/door-entry"): positions moved, headings turned,
    /// a door leaf swinging into the apartment's own room named by its
    /// prefixed id (or outside). The one way an apartment is placed: the wing
    /// places its apartments with it (vigil-wing layout.rs `place_layout`;
    /// their notch walls, kept with the corridor's closing walls, by the same
    /// Placement), and the World checks R1 with it.
    pub fn to_site_layout(&self, src: &Layout, apartment_id: &str) -> Layout {
        let id = |s: &str| format!("{apartment_id}/{s}");
        Layout {
            name: src.name.clone(),
            ceiling_height_m: src.ceiling_height_m,
            rooms: src.rooms.iter().map(|r| Room { id: id(&r.id), polygon: self.to_site_polygon(&r.polygon), ..r.clone() }).collect(),
            walls: src.walls.iter().map(|w| Wall { id: id(&w.id), a: self.to_site(w.a), b: self.to_site(w.b), ..w.clone() }).collect(),
            openings: src
                .openings
                .iter()
                .map(|o| Opening {
                    id: id(&o.id),
                    wall_id: id(&o.wall_id),
                    // A door leaf swings into the apartment's own room, or outside.
                    leaf: o.leaf.as_ref().map(|l| DoorLeaf {
                        swings_into: if l.swings_into == vigil_contract::door::OUTSIDE { l.swings_into.clone() } else { id(&l.swings_into) },
                        ..l.clone()
                    }),
                    ..o.clone()
                })
                .collect(),
            furniture: src
                .furniture
                .iter()
                .map(|f| Furniture { id: id(&f.id), position: self.to_site(f.position), yaw_rad: self.to_site_yaw(f.yaw_rad), ..f.clone() })
                .collect(),
            zones: src.zones.iter().map(|z| Zone { id: id(&z.id), polygon: self.to_site_polygon(&z.polygon), ..z.clone() }).collect(),
        }
    }

    /// Where cell `c` of a `w` x `h` apartment-frame grid lands in the
    /// moved grid (`to_site_grid`).
    pub fn to_site_cell(&self, (x, y): (usize, usize), w: usize, h: usize) -> (usize, usize) {
        match self.quarter {
            0 => (x, y),
            1 => (h - 1 - y, x),
            2 => (w - 1 - x, h - 1 - y),
            _ => (y, w - 1 - x),
        }
    }

    // ---- back: site frame to apartment frame (R5), recording and scoring only ----

    pub fn to_apartment(&self, p: [f32; 2]) -> [f32; 2] {
        self.placement.to_local(p)
    }

    pub fn to_apartment_yaw(&self, yaw: f32) -> f32 {
        self.placement.yaw_to_local(yaw)
    }

    pub fn to_apartment_pose(&self, p: Pose2) -> Pose2 {
        self.placement.pose_to_local(p)
    }

    pub fn to_apartment_path(&self, path: &[[f32; 2]]) -> Vec<[f32; 2]> {
        path.iter().map(|p| self.to_apartment(*p)).collect()
    }

    /// A site-frame grid moved back into the apartment's frame, `to_site_grid`'s
    /// inverse (R3): the same cells, by the inverse index map, at the moved
    /// grid's lower corner. Never resampled.
    pub fn to_apartment_grid(&self, g: &Grid) -> Grid {
        let (o, r) = (g.origin, g.res);
        let (ew, eh) = (g.w as f32 * r, g.h as f32 * r);
        // The apartment-frame grid's size: a quarter turn swaps the sides.
        let (w, h) = if self.quarter % 2 == 1 { (g.h, g.w) } else { (g.w, g.h) };
        // Its lower corner: the least of the site grid's corners taken back.
        let corners = [[o[0], o[1]], [o[0] + ew, o[1]], [o[0], o[1] + eh], [o[0] + ew, o[1] + eh]].map(|c| self.to_apartment(c));
        let origin = [corners.iter().map(|c| c[0]).fold(f32::INFINITY, f32::min), corners.iter().map(|c| c[1]).fold(f32::INFINITY, f32::min)];
        let max = [origin[0] + (w as f32 - 0.5) * r, origin[1] + (h as f32 - 0.5) * r];
        let mut out = Grid::new(origin, max, r);
        assert_eq!((out.w, out.h), (w, h), "the apartment-frame grid of {}x{} cells came out {}x{}", w, h, out.w, out.h);
        for y in 0..h {
            for x in 0..w {
                out.set((x, y), g.occupied(self.to_site_cell((x, y), w, h)));
            }
        }
        out
    }

    /// A room-node perception frame's floor positions (each person's, the
    /// walking aid's, the robot's), in the apartment's frame. Pixels and
    /// everything else as the node gave them.
    pub fn to_apartment_perception(&self, mut f: PerceptionFrame) -> PerceptionFrame {
        for p in &mut f.people {
            p.position = p.position.map(|q| self.to_apartment(q));
        }
        for o in [f.walker.as_mut(), f.robot.as_mut()].into_iter().flatten() {
            o.position = o.position.map(|q| self.to_apartment(q));
        }
        f
    }
}

/// The placement that puts apartment `id`'s layout on its confirmed floor
/// plan (`reply`), taken from the commissioned map itself: for each of the
/// four quarter turns, the origin that carries the layout's points (its
/// walls' ends, its furniture, its rooms' corners, in order) onto the plan's
/// (their mean offset, f64, to the nearest f32), kept only if R1 holds for it
/// (`check_floor_plan`, 1e-6). Exactly one turn must pass: none, or more than
/// one, is refused, naming the apartment; the placement is never guessed.
pub fn placement_from_reply(layout: &Layout, id: &str, reply: &vigil_contract::DeviceMapReply) -> Result<Placement, String> {
    let plan: Layout = serde_json::from_str(&reply.document).map_err(|e| format!("{id}: its confirmed floor plan does not read: {e}"))?;
    let points = |l: &Layout| -> Vec<[f32; 2]> {
        let walls = l.walls.iter().flat_map(|w| [w.a, w.b]);
        let furniture = l.furniture.iter().map(|f| f.position);
        let rooms = l.rooms.iter().flat_map(|r| r.polygon.iter().copied());
        walls.chain(furniture).chain(rooms).collect()
    };
    let (own, planned) = (points(layout), points(&plan));
    if own.is_empty() || own.len() != planned.len() {
        return Err(format!("{id}: its layout has {} points, its confirmed floor plan {}: no placement puts one on the other", own.len(), planned.len()));
    }
    let mut passing = Vec::new();
    for quarter in 0..4u8 {
        let yaw = quarter as f32 * std::f32::consts::FRAC_PI_2;
        let (s, c) = sin_cos(yaw);
        let (s, c) = (s as f64, c as f64);
        let sum = own.iter().zip(&planned).fold([0.0f64; 2], |o, (a, b)| {
            let (x, y) = (a[0] as f64, a[1] as f64);
            [o[0] + b[0] as f64 - (c * x - s * y), o[1] + b[1] as f64 - (s * x + c * y)]
        });
        let n = own.len() as f64;
        let placement = Placement { origin: [(sum[0] / n) as f32, (sum[1] / n) as f32], yaw };
        let site = SiteFrame::new(placement)?;
        if crate::world::check_floor_plan(&site, layout, id, reply).is_ok() {
            passing.push(placement);
        }
    }
    match passing[..] {
        [p] => Ok(p),
        [] => Err(format!("{id}: no quarter turn puts the apartment's layout on its confirmed floor plan (R1, {R1_TOL_M} m)")),
        _ => Err(format!(
            "{id}: {} quarter turns put the apartment's layout on its confirmed floor plan (R1): the placement is ambiguous, and it is never guessed",
            passing.len()
        )),
    }
}

/// R1's tolerance on a position, m (the frame tests' 1e-6): f32 rounding
/// of coordinates up to the wing's 30 m (half an f32 step, at most 9.6e-7 m
/// from 16 m up) is under it.
pub const R1_TOL_M: f64 = 1e-6;
/// R1's tolerance on a heading, wrapped, rad (the wing layout fixture's, vigil-wing tests/layout_fixture.rs).
pub const R1_TOL_RAD: f64 = 1e-6;

/// R1 (the only rule the World checks): where `placed` (an apartment's
/// layout placed in its site frame, `SiteFrame::to_site_layout`) and `plan`
/// (its confirmed floor plan) first differ: the ceiling height, else the
/// first element, named by kind and id; None when they agree. Elements are
/// compared in order, every field: a number within `R1_TOL_M` (a heading,
/// `yawRad`, within `R1_TOL_RAD`, wrapped), everything else equal. The
/// layouts' names are not compared (the plan's is the site's own).
pub fn floor_plan_difference(placed: &Layout, plan: &Layout) -> Option<String> {
    fn close(a: &serde_json::Value, b: &serde_json::Value, key: &str) -> bool {
        use serde_json::Value::*;
        match (a, b) {
            (Number(x), Number(y)) => {
                let (x, y) = (x.as_f64().unwrap_or(f64::NAN), y.as_f64().unwrap_or(f64::NAN));
                if key == "yawRad" {
                    let d = (x - y + std::f64::consts::PI).rem_euclid(2.0 * std::f64::consts::PI) - std::f64::consts::PI;
                    d.abs() <= R1_TOL_RAD
                } else {
                    (x - y).abs() <= R1_TOL_M
                }
            }
            (Array(x), Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| close(p, q, key)),
            (Object(x), Object(y)) => x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| close(v, w, k))),
            _ => a == b,
        }
    }
    fn first<T: serde::Serialize>(kind: &str, a: &[T], b: &[T], id: impl Fn(&T) -> &str) -> Option<String> {
        for i in 0..a.len().max(b.len()) {
            match (a.get(i), b.get(i)) {
                (Some(x), Some(y)) => {
                    let (vx, vy) = (serde_json::to_value(x).ok()?, serde_json::to_value(y).ok()?);
                    if !close(&vx, &vy, "") {
                        return Some(format!("{kind} {} (placed {vx}, the floor plan's {} {vy})", id(x), id(y)));
                    }
                }
                (Some(x), None) => return Some(format!("{kind} {} only in the placed layout", id(x))),
                (None, Some(y)) => return Some(format!("{kind} {} only in the floor plan", id(y))),
                (None, None) => {}
            }
        }
        None
    }
    if (placed.ceiling_height_m as f64 - plan.ceiling_height_m as f64).abs() > R1_TOL_M {
        return Some(format!("the ceiling: placed {} m, the floor plan's {} m", placed.ceiling_height_m, plan.ceiling_height_m));
    }
    first("room", &placed.rooms, &plan.rooms, |r| &r.id)
        .or_else(|| first("wall", &placed.walls, &plan.walls, |w| &w.id))
        .or_else(|| first("opening", &placed.openings, &plan.openings, |o| &o.id))
        .or_else(|| first("item", &placed.furniture, &plan.furniture, |f| &f.id))
        .or_else(|| first("zone", &placed.zones, &plan.zones, |z| &z.id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f32::consts::PI;

    #[test]
    fn round_trips_and_turns_by_pi() {
        let pl = Placement {
            origin: [19.4, 4.0],
            yaw: PI,
        };
        let p = [8.5, 1.1];
        let w = pl.to_wing(p);
        assert!(
            (w[0] - 10.9).abs() < 1e-5 && (w[1] - 2.9).abs() < 1e-5,
            "{w:?}"
        );
        let back = pl.to_local(w);
        assert!((back[0] - p[0]).abs() < 1e-5 && (back[1] - p[1]).abs() < 1e-5);
        assert!((pl.yaw_to_wing(0.0).abs() - PI).abs() < 1e-6);
        assert!((pl.yaw_to_local(pl.yaw_to_wing(0.3)) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn identity_changes_nothing() {
        let pl = Placement::identity();
        assert_eq!(pl.to_wing([1.0, 2.0]), [1.0, 2.0]);
    }

    /// The grid the two grid tests below move: 0.04 m cells over x −0.3 to
    /// 2.1 m and y −0.3 to 1.5 m, four cells set in turn to occupied and free
    /// (the corners (0, 0) and (w − 1, 0), (3, 7) inside, (5, h − 1) on the
    /// far row).
    fn marked_grid() -> Grid {
        let mut g = Grid::new([-0.3, -0.3], [2.1, 1.5], 0.04);
        for (k, c) in [(0, 0), (3, 7), (g.w - 1, 0), (5, g.h - 1)].into_iter().enumerate() {
            g.set(c, k % 2 == 0);
        }
        g
    }

    /// A grid moved by each quarter turn keeps every cell: each cell's centre
    /// moved by the placement is the moved cell's centre (to f32 rounding),
    /// and its occupancy is the same.
    #[test]
    fn a_grid_moves_by_its_index_map_for_every_quarter_turn() {
        let g = marked_grid();
        for k in -4..=4 {
            let pl = Placement { origin: [12.4, 3.1], yaw: k as f32 * core::f32::consts::FRAC_PI_2 };
            let f = SiteFrame::new(pl).unwrap();
            let m = f.to_site_grid(&g);
            assert_eq!(m.w * m.h, g.w * g.h);
            for y in 0..g.h {
                for x in 0..g.w {
                    let to = f.to_site_cell((x, y), g.w, g.h);
                    assert_eq!(m.occupied(to), g.occupied((x, y)), "k {k}, cell {x},{y}");
                    let (a, b) = (f.to_site(g.centre_of((x, y))), m.centre_of(to));
                    assert!((a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5, "k {k}, cell {x},{y}: {a:?} vs {b:?}");
                }
            }
        }
    }

    /// A grid moved into the site frame and back is the same grid: its size,
    /// its origin to f32 rounding, every cell, for every quarter turn.
    #[test]
    fn a_grid_moved_out_and_back_is_the_same_grid() {
        let g = marked_grid();
        for k in -4..=4 {
            let f = SiteFrame::new(Placement { origin: [12.4, 3.1], yaw: k as f32 * core::f32::consts::FRAC_PI_2 }).unwrap();
            let back = f.to_apartment_grid(&f.to_site_grid(&g));
            assert_eq!((back.w, back.h), (g.w, g.h), "k {k}");
            assert!((back.origin[0] - g.origin[0]).abs() < 1e-5 && (back.origin[1] - g.origin[1]).abs() < 1e-5, "k {k}: {:?}", back.origin);
            for y in 0..g.h {
                for x in 0..g.w {
                    assert_eq!(back.occupied((x, y)), g.occupied((x, y)), "k {k}, cell {x},{y}");
                }
            }
        }
    }

    #[test]
    fn a_turn_off_a_quarter_is_refused_naming_it() {
        for yaw in [PI / 4.0, 0.1, PI / 2.0 + 2e-6] {
            let e = SiteFrame::new(Placement { origin: [0.0, 0.0], yaw }).unwrap_err();
            assert!(e.contains(&format!("{yaw:e}")), "{e}");
        }
        assert!(SiteFrame::new(Placement { origin: [f32::NAN, 0.0], yaw: 0.0 }).is_err());
    }
}
