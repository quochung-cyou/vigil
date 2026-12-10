//! The robot's mapping run as the product's `SiteMap` (vigil-contract), and
//! the provisioning the robot node and the room node take from it.
//!
//! Room kinds come from what a room holds: the room with the bed is the
//! bedroom, the smallest room with a toilet or sink the bathroom, a room
//! with a sofa or table the living room. Furniture is classified twice:
//! once without room hints (to find the rooms' kinds), then with them.
//! An item's height is the 90th percentile of the depth camera's surface
//! tops over its footprint when the depth camera saw it; otherwise the
//! middle of its kind's prior, flagged `heightMeasured: false`.

use crate::ceiling::Ceiling;
use crate::classify::{classify, priors, Classified, Height};
use crate::occupancy::Cell;
use crate::slam::Slam;
use crate::structure::{extract, Structure, StructureConfig};
use crate::tsdf::Tsdf;
use crate::zones::{propose, PlacesShape, ZoneShape};
use vigil_contract::*;

/// Standard door height when the depth camera did not see the head, metres
/// [S: 2040 mm, the common European leaf height (EN 1529 nominal sizes)].
pub const STANDARD_DOOR_HEIGHT_M: f32 = 2.04;

#[derive(Clone, Debug)]
pub struct RunFacts {
    pub space_id: String,
    pub robot_id: String,
    pub outcome: String,
    pub duration_s: f64,
    pub distance_m: f64,
    pub back_on_dock: bool,
}

/// Everything the map products came from, for the replay and the scorer.
pub struct Built {
    pub map: SiteMap,
    pub structure: Structure,
    pub classified: Vec<Classified>,
    pub heights: Vec<Option<Height>>,
    pub room_kinds: Vec<Option<RoomKind>>,
    pub zones: Vec<ZoneShape>,
    pub places: PlacesShape,
    /// Per furniture item, whether `facing` saw its front.
    pub front_measured: Vec<bool>,
}

fn p2(p: [f64; 2]) -> P2 {
    [p[0] as f32, p[1] as f32]
}

/// Height of an item from the depth volume: 90th percentile of the column
/// tops inside its footprint (2 cm in from the edges), map frame.
/// A voxel is surface if its signed distance is within this share of the
/// truncation [D: a third, one voxel either side of the zero crossing].
const SURFACE_D: f32 = 0.34;
/// Fused from at least this many depth frames [D: as the mesh, three].
///
/// Since Amendment 12 those frames include frames that saw through the
/// voxel, each fused as +1 (tsdf.rs module doc); the mesh's weight counts the
/// same frames, so "as the mesh" holds. A voxel only seen through sits at
/// +1 and never counts, and a later frame that sees through a surface voxel
/// moves its mean toward +1, out of `SURFACE_D` (an item's old top stops
/// counting). No longer true: that all three frames read a surface near the
/// voxel. One band reading with the voxel almost `trunc` behind it (x ≤
/// −0.98) and two frames that saw through it average within `SURFACE_D`.
const SURFACE_MIN_WEIGHT: f32 = 3.0;
/// Columns this close to a wall line (beyond its half thickness) belong to
/// the wall: its surface voxels reach the truncation from the face, plus a
/// voxel for the face's own position error [D].
const WALL_BAND_M: f64 = crate::tsdf::TRUNC_M + crate::tsdf::VOXEL_M;

fn segment_distance(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = (dx * dx + dy * dy).max(1e-12);
    let u = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0);
    (p[0] - a[0] - u * dx).hypot(p[1] - a[1] - u * dy)
}

/// An item's height: the top of its own surface in the 3D model. The robot's
/// D435 looks level from 0.28 m, so most of what it sees of furniture is
/// the sides, rarely a top from above; the height is the 95th percentile of
/// the surface voxels over the footprint (one voxel wider), leaving out the
/// band along the walls (an item against a wall would take the wall's height).
/// A surface voxel is |d| ≤ `SURFACE_D` at weight ≥ `SURFACE_MIN_WEIGHT`;
/// since Amendment 12 both read frames that saw through the voxel too
/// (`SURFACE_MIN_WEIGHT` says what that changes).
fn item_height(t: &Tsdf, s: &Structure, rect: [f64; 4]) -> Option<f64> {
    let grow = t.voxel;
    let r = [rect[0] - grow, rect[1] - grow, rect[2] + grow, rect[3] + grow];
    let corners = [[r[0], r[1]], [r[2], r[1]], [r[0], r[3]], [r[2], r[3]]].map(|c| s.frame.to_map(c));
    let lo = [corners.iter().map(|c| c[0]).fold(f64::MAX, f64::min), corners.iter().map(|c| c[1]).fold(f64::MAX, f64::min)];
    let hi = [corners.iter().map(|c| c[0]).fold(f64::MIN, f64::max), corners.iter().map(|c| c[1]).fold(f64::MIN, f64::max)];
    let (Some(v0), Some(v1)) = (t.voxel_of([lo[0], lo[1], t.origin[2]]), t.voxel_of([hi[0], hi[1], t.origin[2]])) else {
        return None;
    };
    // Above the floor's own surface [D: 5 cm, the D435's noise at 2 m].
    let k0 = ((0.05 - t.origin[2]) / t.voxel).ceil().max(0.0) as usize;
    let mut zs = Vec::new();
    for j in v0[1]..=v1[1] {
        for i in v0[0]..=v1[0] {
            let c = t.centre([i, j, 0]);
            let p = s.frame.to_plan([c[0], c[1]]);
            if p[0] < r[0] || p[0] > r[2] || p[1] < r[1] || p[1] > r[3] {
                continue;
            }
            if s.walls.iter().any(|w| segment_distance(p, w.a, w.b) < w.thickness_m / 2.0 + WALL_BAND_M) {
                continue;
            }
            for k in k0..t.n[2] {
                let idx = t.index(i, j, k);
                if t.w[idx] >= SURFACE_MIN_WEIGHT && t.d[idx].abs() <= SURFACE_D {
                    zs.push(t.centre([i, j, k])[2]);
                }
            }
        }
    }
    if zs.len() < 4 {
        return None;
    }
    zs.sort_by(|a, b| a.total_cmp(b));
    Some(zs[(zs.len() * 19 / 20).min(zs.len() - 1)])
}

/// A measured top this close to the highest point the camera could see
/// over the item is only a lower bound [D: two voxels].
const CENSOR_MARGIN_M: f64 = 2.0 * crate::tsdf::VOXEL_M;

/// The item's height and whether its top was really seen: the D435 sees an
/// item only up to the highest point a view fuses over it (the image's
/// upper edge there, or lower where that edge lies beyond the depth limit
/// along the optical axis: `FusedView::highest_fused`), so a top that
/// reaches it says "at least this tall".
fn item_height_seen(t: &Tsdf, s: &Structure, rect: [f64; 4]) -> Option<Height> {
    let h = item_height(t, s, rect)?;
    // Over the footprint's point nearest each camera, in the map frame.
    let ceiling = t.visible_ceiling(|cam| {
        let p = s.frame.to_plan(cam);
        s.frame.to_map([p[0].max(rect[0]).min(rect[2]), p[1].max(rect[1]).min(rect[3])])
    });
    Some(match ceiling {
        Some(c) if c > h + CENSOR_MARGIN_M => Height::Measured(h),
        _ => Height::AtLeast(h),
    })
}

/// A bed's head or foot board stands within this of its short ends [D: a
/// board 5 cm thick plus the D435's noise and the footprint's error].
const BOARD_BAND_M: f64 = 0.15;

/// The mattress top: the bed's surface with both short ends (the boards)
/// left out; only a top the camera really saw (not a censored one).
fn mattress_height(t: &Tsdf, s: &Structure, rect: [f64; 4]) -> Option<f64> {
    let along_x = rect[2] - rect[0] >= rect[3] - rect[1];
    let r = if along_x {
        [rect[0] + BOARD_BAND_M, rect[1], rect[2] - BOARD_BAND_M, rect[3]]
    } else {
        [rect[0], rect[1] + BOARD_BAND_M, rect[2], rect[3] - BOARD_BAND_M]
    };
    item_height_seen(t, s, r).and_then(Height::measured)
}

/// A seat's backrest or a bed's headboard stands at least this much higher
/// than the opposite side [D: a backrest rises 0.3–0.5 m above a seat].
const FRONT_STEP_M: f64 = 0.15;
/// The share of a seat's depth taken as its back or front strip [D].
const SEAT_STRIP: f64 = 0.35;

/// Which way an item faces, from the depth surface. For seats the backrest
/// is the taller long side; for the bed the headboard is the taller short
/// end. Some(true): the default yaw (local x along the long side, plan
/// order) already puts it where the Furniture convention wants it (a seat's
/// back along local +y, a bed's head at local −x); Some(false): turn by π;
/// None: not seen clearly enough to say.
fn facing(t: &Tsdf, s: &Structure, rect: [f64; 4], kind: FurnitureKind) -> Option<bool> {
    let [x0, y0, x1, y1] = rect;
    let along_x = x1 - x0 >= y1 - y0;
    // (the strip the default yaw calls the back, the opposite strip)
    let (back, front) = match kind {
        FurnitureKind::Bed => {
            let band = BOARD_BAND_M + 0.10;
            if along_x {
                ([x0, y0, x0 + band, y1], [x1 - band, y0, x1, y1])
            } else {
                ([x0, y0, x1, y0 + band], [x0, y1 - band, x1, y1])
            }
        }
        FurnitureKind::Armchair | FurnitureKind::Sofa | FurnitureKind::DiningChair => {
            if along_x {
                let d = SEAT_STRIP * (y1 - y0);
                ([x0, y1 - d, x1, y1], [x0, y0, x1, y0 + d])
            } else {
                let d = SEAT_STRIP * (x1 - x0);
                ([x0, y0, x0 + d, y1], [x1 - d, y0, x1, y1])
            }
        }
        _ => return None,
    };
    let (hb, hf) = (item_height(t, s, back)?, item_height(t, s, front)?);
    if hb - hf >= FRONT_STEP_M {
        Some(true)
    } else if hf - hb >= FRONT_STEP_M {
        Some(false)
    } else {
        None
    }
}

fn kinds_of_rooms(s: &Structure, first: &[Classified]) -> Vec<Option<RoomKind>> {
    let mut kinds = vec![None; s.rooms.len()];
    let holds = |room: usize, k: FurnitureKind| s.items.iter().zip(first).any(|(it, c)| it.room == room && c.kind == k);
    for r in 0..s.rooms.len() {
        if holds(r, FurnitureKind::Bed) {
            kinds[r] = Some(RoomKind::Bedroom);
        }
    }
    // A bathroom is small [D: en-suite care bathrooms 2–6 m²]: the smallest
    // such room with a toilet or sink; if none was recognised (furniture
    // kinds are uncertain without the depth camera's heights), the smallest
    // such room behind a single door, for staff to confirm.
    let area = |r: usize| {
        let q = s.rooms[r].rect;
        (q[2] - q[0]) * (q[3] - q[1])
    };
    let small = |r: usize| (2.0..=6.0).contains(&area(r));
    let doors_of = |r: usize| s.doors.iter().filter(|d| d.rooms.contains(&r)).count();
    let wet: Vec<usize> = (0..s.rooms.len())
        .filter(|&r| kinds[r].is_none() && small(r) && (holds(r, FurnitureKind::Toilet) || holds(r, FurnitureKind::Sink)))
        .collect();
    let closet: Vec<usize> = (0..s.rooms.len()).filter(|&r| kinds[r].is_none() && small(r) && doors_of(r) == 1).collect();
    let pick = if wet.is_empty() { &closet } else { &wet };
    if let Some(&b) = pick.iter().min_by(|a, b| area(**a).total_cmp(&area(**b))) {
        kinds[b] = Some(RoomKind::Bathroom);
    }
    for r in 0..s.rooms.len() {
        if kinds[r].is_none() && (holds(r, FurnitureKind::Sofa) || holds(r, FurnitureKind::Table)) {
            kinds[r] = Some(RoomKind::Living);
        }
    }
    kinds
}

/// Build the site map from a finished SLAM run and, if the depth camera ran,
/// its fused volume.
pub fn build(slam: &Slam, tsdf: Option<&Tsdf>, facts: &RunFacts) -> Built {
    let kfs: Vec<(crate::Se2, &[[f64; 2]])> = slam.keyframes.iter().map(|k| (k.pose, k.points.as_slice())).collect();
    build_from_parts(
        &slam.occupancy,
        &kfs,
        tsdf,
        facts,
        slam.keyframes.len() as u32,
        slam.loops.len() as u32,
        slam.stats.odometry_fallbacks as u32,
    )
}

/// The same from the map's parts: the final occupancy, every keyframe's
/// points with its pose, and the depth volume if any.
pub fn build_from_parts(
    occ: &crate::Occupancy,
    kfs: &[(crate::Se2, &[[f64; 2]])],
    tsdf: Option<&Tsdf>,
    facts: &RunFacts,
    keyframes: u32,
    loop_closures: u32,
    odometry_fallbacks: u32,
) -> Built {
    build_from_parts_with(occ, kfs, tsdf, facts, keyframes, loop_closures, odometry_fallbacks, &StructureConfig::default())
}

/// As `build_from_parts`, with the structure extraction's settings (a
/// rebuild passes the run's plan rotation, `StructureConfig::plan_rotation_rad`).
#[allow(clippy::too_many_arguments)]
pub fn build_from_parts_with(
    occ: &crate::Occupancy,
    kfs: &[(crate::Se2, &[[f64; 2]])],
    tsdf: Option<&Tsdf>,
    facts: &RunFacts,
    keyframes: u32,
    loop_closures: u32,
    odometry_fallbacks: u32,
    cfg: &StructureConfig,
) -> Built {
    let s = extract(occ, kfs, cfg);
    let size = |r: [f64; 4]| (r[2] - r[0], r[3] - r[1]);
    let heights: Vec<Option<Height>> = s.items.iter().map(|it| tsdf.and_then(|t| item_height_seen(t, &s, it.rect))).collect();
    let first: Vec<Classified> = s
        .items
        .iter()
        .zip(&heights)
        .map(|(it, h)| {
            let (a, b) = size(it.rect);
            classify(a.max(b), a.min(b), *h, None)
        })
        .collect();
    let room_kinds = kinds_of_rooms(&s, &first);
    let classified: Vec<Classified> = s
        .items
        .iter()
        .zip(&heights)
        .map(|(it, h)| {
            let (a, b) = size(it.rect);
            classify(a.max(b), a.min(b), *h, room_kinds[it.room])
        })
        .collect();
    // Heights for the places: a bed's is its mattress top (the bed rules
    // need that, not the headboard), the others' their measured top.
    let kh: Vec<(FurnitureKind, Option<f64>)> = classified
        .iter()
        .zip(&s.items)
        .zip(&heights)
        .map(|((c, it), h)| match c.kind {
            FurnitureKind::Bed => (c.kind, tsdf.and_then(|t| mattress_height(t, &s, it.rect))),
            _ => (c.kind, h.and_then(Height::measured)),
        })
        .collect();
    let (zones, places) = propose(&s, &kh, &room_kinds);
    let to_map = |p: [f64; 2]| p2(s.frame.to_map(p));
    let rooms: Vec<MappedRoom> = s
        .rooms
        .iter()
        .map(|r| {
            let [x0, y0, x1, y1] = r.rect;
            MappedRoom {
                id: format!("room-{}", r.index + 1),
                kind: room_kinds[r.index],
                polygon: vec![to_map([x0, y0]), to_map([x1, y0]), to_map([x1, y1]), to_map([x0, y1])],
                area_m2: ((x1 - x0) * (y1 - y0)) as f32,
            }
        })
        .collect();
    // The ceiling as seen (ceiling.rs): measured, or only bounded from below.
    let (ceiling_height_m, ceiling_lower_bound_m) = match tsdf.and_then(crate::ceiling::read) {
        Some(Ceiling::Measured(h)) => (Some(h as f32), None),
        Some(Ceiling::AtLeast(b)) => (None, Some(b as f32)),
        None => (None, None),
    };
    // Walls run floor to ceiling: to the measured one, else up to its bound,
    // else a door's height (the least a wall with a door can be).
    let wall_h = ceiling_height_m.or(ceiling_lower_bound_m).unwrap_or(STANDARD_DOOR_HEIGHT_M);
    let walls: Vec<MappedWall> = s
        .walls
        .iter()
        .enumerate()
        .map(|(i, w)| MappedWall {
            id: format!("wall-{}", i + 1),
            a: to_map(w.a),
            b: to_map(w.b),
            thickness_m: w.thickness_m as f32,
            height_m: wall_h,
        })
        .collect();
    let doors: Vec<MappedDoor> = s
        .doors
        .iter()
        .enumerate()
        .map(|(i, d)| MappedDoor {
            opening: Opening {
                id: format!("door-{}", i + 1),
                wall_id: format!("wall-{}", d.wall + 1),
                kind: OpeningKind::Door,
                offset_m: d.offset_m as f32,
                width_m: d.width_m as f32,
                sill_m: 0.0,
                height_m: STANDARD_DOOR_HEIGHT_M,
                // The scan finds the opening, not which jamb a leaf hangs on.
                leaf: None,
            },
            state: if d.closed { DoorState::Closed } else { DoorState::Open },
            centre: to_map(d.centre),
            connects: d.rooms.iter().map(|r| format!("room-{}", r + 1)).collect(),
            height_measured: false,
        })
        .collect();
    // Which way each item faces, where the depth camera showed it.
    let facings: Vec<Option<bool>> = s.items.iter().zip(&classified).map(|(it, c)| tsdf.and_then(|t| facing(t, &s, it.rect, c.kind))).collect();
    let prior_mid = |k: FurnitureKind| priors().iter().find(|p| p.kind == k).map(|p| 0.5 * (p.height_m.0 + p.height_m.1)).unwrap_or(0.0);
    let furniture: Vec<MappedFurniture> = s
        .items
        .iter()
        .zip(&classified)
        .zip(&heights)
        .enumerate()
        .map(|(i, ((it, c), h))| {
            let (wx, wy) = size(it.rect);
            let centre = [(it.rect[0] + it.rect[2]) / 2.0, (it.rect[1] + it.rect[3]) / 2.0];
            // Local x along the long side; turned by π where the depth
            // camera showed the front the other way (`facing`).
            let mut yaw = if wx >= wy { s.frame.rot } else { s.frame.rot + core::f64::consts::FRAC_PI_2 };
            if facings[i] == Some(false) {
                yaw += core::f64::consts::PI;
            }
            MappedFurniture {
                item: Furniture {
                    id: format!("item-{}", i + 1),
                    kind: c.kind,
                    position: to_map(centre),
                    yaw_rad: vigil_nav::geom::wrap(yaw as f32),
                    // A censored height is a lower bound: the box takes the kind's typical height if taller.
                    size_m: [
                        wx.max(wy) as f32,
                        wx.min(wy) as f32,
                        match h {
                            Some(Height::Measured(v)) => *v,
                            Some(Height::AtLeast(v)) => v.max(prior_mid(c.kind)),
                            None => prior_mid(c.kind),
                        } as f32,
                    ],
                    movable: matches!(c.kind, FurnitureKind::Walker | FurnitureKind::Wheelchair),
                },
                room_id: Some(format!("room-{}", it.room + 1)),
                kind_score: c.score as f32,
                alternative: c.alternative,
                height_measured: matches!(h, Some(Height::Measured(_))),
            }
        })
        .collect();
    let zones_out: Vec<MappedZone> = zones
        .iter()
        .enumerate()
        .map(|(i, z)| MappedZone {
            zone: Zone {
                id: format!("zone-{}", i + 1),
                kind: z.kind,
                polygon: z.polygon.iter().map(|p| to_map(*p)).collect(),
            },
            status: ProposalStatus::Proposed,
            rule: z.rule.to_string(),
        })
        .collect();
    let b = occ.observed_bounds().unwrap_or([0, 0, occ.w, occ.h]);
    let crop = occ.crop(b);
    let cells = (0..crop.h).flat_map(|y| (0..crop.w).map(move |x| (x, y))).map(|c| match crop.state(c) {
        Cell::Unknown => OccupancyState::Unknown,
        Cell::Free => OccupancyState::Free,
        Cell::Occupied => OccupancyState::Occupied,
    });
    let occupancy = OccupancyGrid::encode(p2(crop.origin), crop.res as f32, crop.w as u32, crop.h as u32, cells);
    let free_m2 = crop.count(Cell::Free) as f32 * (crop.res * crop.res) as f32;
    let map = SiteMap {
        format: SITE_MAP_FORMAT.into(),
        space_id: facts.space_id.clone(),
        robot_id: facts.robot_id.clone(),
        occupancy,
        ceiling_height_m,
        ceiling_lower_bound_m,
        rooms,
        walls,
        doors,
        furniture,
        zones: zones_out,
        places: MappedPlaces {
            dock: [0.0, 0.0, 0.0],
            bed_id: places.bed_item.map(|i| format!("item-{}", i + 1)),
            standing_at_bed: places.standing_at_bed.map(to_map),
            aid_bedside: places.aid_bedside.map(to_map),
            wait_point: places.wait_point.map(to_map),
            mattress_m: places.mattress_m.map(|m| m as f32),
        },
        sensors: Vec::new(),
        registration: None,
        mesh: None,
        quality: MappingQuality {
            outcome: facts.outcome.clone(),
            duration_s: facts.duration_s as f32,
            distance_m: facts.distance_m as f32,
            keyframes,
            loop_closures,
            odometry_fallbacks,
            free_m2,
            back_on_dock: facts.back_on_dock,
        },
        surfaces: crate::surfaces::from_keyframes(kfs),
    };
    assert!(map.check_ceiling().is_ok(), "{}: a ceiling both measured and bounded", map.space_id);
    Built {
        map,
        structure: s,
        classified,
        heights,
        front_measured: facings.iter().map(Option::is_some).collect(),
        room_kinds,
        zones,
        places,
    }
}
