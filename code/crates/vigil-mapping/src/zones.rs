//! Care zones and named places proposed from the map, for staff to confirm
//! in the onboarding wizard. Each comes from a written rule (the `rule`
//! text travels with the zone), from the furniture and doors the robot
//! found, never from an authored layout. Sizes are the product's zone
//! templates [D].
//!
//! - Bed-exit strip: along the bed's open long side (the side with the most
//!   free floor within 0.5 m), 0.43 m deep, from 0.28 m off the head end to
//!   0.08 m off the foot end. The head end is the short side nearer a wall.
//! - Bathroom door: the door of the room classified as bathroom, over its
//!   width, 0.40 m either side of the wall line.
//! - Apartment exit: each closed door found in an outer wall (every door
//!   out of the apartment is closed for the scan): its reveal, from the
//!   wall's outer face, and 0.50 m deep on the inside from its inner face
//!   (the authored layout's rule, vigil-perception `exits`).
//! - Standing point at the bed: 0.33 m out from the open side, 0.15 m past
//!   the bed's middle towards the foot. Aid's bedside place: 0.38 m out,
//!   0.33 m before the foot end. Mattress height: the bed's measured height.
//! - Robot wait point: in the bed's room, at least 0.45 m from any
//!   obstacle, 0.70 m off the straight routes from the standing point to
//!   the room's doors, within 1.5 m of the door the robot leaves by,
//!   nearest the standing point among those.

use crate::raster::edt_squared;
use crate::structure::{Rect, Structure};
use crate::Cell;
use vigil_contract::{FurnitureKind, RoomKind, ZoneKind};

pub const BED_EXIT_DEPTH_M: f64 = 0.425;
pub const BED_EXIT_HEAD_INSET_M: f64 = 0.275;
pub const BED_EXIT_FOOT_INSET_M: f64 = 0.075;
pub const BATH_DOOR_HALF_DEPTH_M: f64 = 0.40;
pub const EXIT_DEPTH_M: f64 = 0.50;

/// A proposed zone in the plan frame.
#[derive(Clone, Debug, PartialEq)]
pub struct ZoneShape {
    pub kind: ZoneKind,
    pub polygon: Vec<[f64; 2]>,
    pub rule: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlacesShape {
    pub bed_item: Option<usize>,
    pub standing_at_bed: Option<[f64; 2]>,
    pub aid_bedside: Option<[f64; 2]>,
    pub wait_point: Option<[f64; 2]>,
    pub mattress_m: Option<f64>,
}

fn rect_poly(r: Rect) -> Vec<[f64; 2]> {
    vec![[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]]
}

fn free_in(s: &Structure, r: Rect) -> usize {
    let mut n = 0;
    let res = s.raster.res;
    let mut y = r[1] + res / 2.0;
    while y < r[3] {
        let mut x = r[0] + res / 2.0;
        while x < r[2] {
            if s.raster.state_at([x, y]) == Cell::Free {
                n += 1;
            }
            x += res;
        }
        y += res;
    }
    n
}

fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    ((p[0] - a[0] - t * dx).powi(2) + (p[1] - a[1] - t * dy).powi(2)).sqrt()
}

/// Zones and places from the structure, the classified items (kind and
/// measured height per `s.items` entry) and the room kinds.
pub fn propose(
    s: &Structure,
    kinds: &[(FurnitureKind, Option<f64>)],
    room_kinds: &[Option<RoomKind>],
) -> (Vec<ZoneShape>, PlacesShape) {
    let mut zones = Vec::new();
    let mut places = PlacesShape::default();
    // The bed: the largest item classified as a bed.
    let bed = s
        .items
        .iter()
        .enumerate()
        .filter(|(i, _)| kinds.get(*i).is_some_and(|k| k.0 == FurnitureKind::Bed))
        .max_by(|a, b| {
            let area = |r: &Rect| (r[2] - r[0]) * (r[3] - r[1]);
            area(&a.1.rect).total_cmp(&area(&b.1.rect))
        });
    if let Some((bi, item)) = bed {
        places.bed_item = Some(bi);
        places.mattress_m = kinds[bi].1;
        let r = item.rect;
        let along_x = r[2] - r[0] >= r[3] - r[1];
        let room = &s.rooms[item.room];
        // Long sides: (outward normal, strip just outside).
        let strip = |side: i32| -> Rect {
            match (along_x, side) {
                (true, 0) => [r[0], r[1] - 0.5, r[2], r[1]],
                (true, _) => [r[0], r[3], r[2], r[3] + 0.5],
                (false, 0) => [r[0] - 0.5, r[1], r[0], r[3]],
                (false, _) => [r[2], r[1], r[2] + 0.5, r[3]],
            }
        };
        let open = if free_in(s, strip(0)) >= free_in(s, strip(1)) { 0 } else { 1 };
        // Head end: the short side nearer the room's wall face.
        let (lo_gap, hi_gap) = if along_x { (r[0] - room.rect[0], room.rect[2] - r[2]) } else { (r[1] - room.rect[1], room.rect[3] - r[3]) };
        let head_low = lo_gap <= hi_gap;
        let (a0, a1) = if along_x { (r[0], r[2]) } else { (r[1], r[3]) };
        let (h, f) = if head_low { (a0, a1) } else { (a1, a0) };
        let dirf = if f > h { 1.0 } else { -1.0 };
        let z0 = h + dirf * BED_EXIT_HEAD_INSET_M;
        let z1 = f - dirf * BED_EXIT_FOOT_INSET_M;
        let mid = 0.5 * (a0 + a1) + dirf * 0.15;
        let foot_place = f - dirf * 0.325;
        // Edge coordinate of the open side and the outward sign.
        let (edge, out) = match (along_x, open) {
            (true, 0) => (r[1], -1.0),
            (true, _) => (r[3], 1.0),
            (false, 0) => (r[0], -1.0),
            (false, _) => (r[2], 1.0),
        };
        let pt = |along: f64, off: f64| if along_x { [along, edge + out * off] } else { [edge + out * off, along] };
        let (lo, hi) = (z0.min(z1), z0.max(z1));
        let zone = if along_x {
            [lo, (edge).min(edge + out * BED_EXIT_DEPTH_M), hi, (edge).max(edge + out * BED_EXIT_DEPTH_M)]
        } else {
            [(edge).min(edge + out * BED_EXIT_DEPTH_M), lo, (edge).max(edge + out * BED_EXIT_DEPTH_M), hi]
        };
        zones.push(ZoneShape {
            kind: ZoneKind::BedExit,
            polygon: rect_poly(zone),
            rule: "Strip along the bed's open long side, 0.43 m deep, from 0.28 m off the head end to 0.08 m off the foot end.",
        });
        places.standing_at_bed = Some(pt(mid, 0.33));
        places.aid_bedside = Some(pt(foot_place, 0.375));
    }
    // Doors: the bathroom's, and the closed exterior one.
    for d in &s.doors {
        let w = &s.walls[d.wall];
        let len = ((w.b[0] - w.a[0]).powi(2) + (w.b[1] - w.a[1]).powi(2)).sqrt();
        let dir = [(w.b[0] - w.a[0]) / len, (w.b[1] - w.a[1]) / len];
        let nrm = [-dir[1], dir[0]];
        let corner = |along: f64, across: f64| {
            [d.centre[0] + dir[0] * along + nrm[0] * across, d.centre[1] + dir[1] * along + nrm[1] * across]
        };
        let half = d.width_m / 2.0;
        if !d.closed && d.rooms.iter().any(|&r| room_kinds.get(r).copied().flatten() == Some(RoomKind::Bathroom)) {
            let k = BATH_DOOR_HALF_DEPTH_M;
            zones.push(ZoneShape {
                kind: ZoneKind::BathroomDoor,
                polygon: vec![corner(-half, -k), corner(half, -k), corner(half, k), corner(-half, k)],
                rule: "The bathroom's door over its width, 0.40 m either side of the wall line.",
            });
        }
        if d.closed {
            // Inside: the side of the wall facing the door's room.
            let room = &s.rooms[d.rooms[0]];
            let rc = [(room.rect[0] + room.rect[2]) / 2.0, (room.rect[1] + room.rect[3]) / 2.0];
            let side = if (rc[0] - d.centre[0]) * nrm[0] + (rc[1] - d.centre[1]) * nrm[1] >= 0.0 { 1.0 } else { -1.0 };
            // From the outer face across the reveal (a resident last seen
            // in the doorway was at the door) to EXIT_DEPTH_M in from the inner face.
            let face = w.thickness_m / 2.0;
            let (k0, k1) = (-side * face, side * (face + EXIT_DEPTH_M));
            zones.push(ZoneShape {
                kind: ZoneKind::ApartmentExit,
                polygon: vec![corner(-half, k0), corner(half, k0), corner(half, k1), corner(-half, k1)],
                rule: "A closed door in an outer wall found in the scan (a door out of the apartment): its doorway, and 0.50 m deep inside from the wall's face, over its width.",
            });
        }
    }
    // Wait point.
    if let (Some(sp), Some(bi)) = (places.standing_at_bed, places.bed_item) {
        let room = s.items[bi].room;
        let doors: Vec<[f64; 2]> = s.doors.iter().filter(|d| !d.closed && d.rooms.contains(&room)).map(|d| d.centre).collect();
        let (w, h) = (s.raster.w, s.raster.h);
        let blocked: Vec<bool> = s.raster.cells.iter().map(|c| *c != Cell::Free).collect();
        let d2 = edt_squared(&blocked, w, h);
        let clear2 = (0.45 / s.raster.res).powi(2);
        // The door the robot leaves by: the room's open door nearest the dock.
        let dock = s.frame.to_plan([0.0, 0.0]);
        let exit = doors.iter().copied().min_by(|a, b| {
            let da = (a[0] - dock[0]).powi(2) + (a[1] - dock[1]).powi(2);
            let db = (b[0] - dock[0]).powi(2) + (b[1] - dock[1]).powi(2);
            da.total_cmp(&db)
        });
        let mut best: Option<(f64, [f64; 2])> = None;
        for y in 0..h {
            for x in 0..w {
                if s.labels[y * w + x] != Some(room) || d2[y * w + x] < clear2 {
                    continue;
                }
                let p = s.raster.centre(x, y);
                if doors.iter().any(|dc| seg_dist(p, sp, *dc) < 0.70) {
                    continue;
                }
                if let Some(e) = exit {
                    if ((p[0] - e[0]).powi(2) + (p[1] - e[1]).powi(2)).sqrt() > 1.5 {
                        continue;
                    }
                }
                let ds = ((p[0] - sp[0]).powi(2) + (p[1] - sp[1]).powi(2)).sqrt();
                if best.is_none_or(|(b, _)| ds < b) {
                    best = Some((ds, p));
                }
            }
        }
        places.wait_point = best.map(|(_, p)| p);
    }
    (zones, places)
}
