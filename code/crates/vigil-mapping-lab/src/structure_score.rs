//! Scores of the map's structure, furniture, zones and places against the
//! authored ground truth, in the world frame (the map placed by the dock's
//! known pose, never fitted to the truth).
//!
//! - Walls: every 2 cm along the detected wall faces, the distance to the
//!   nearest true interior wall face (RMSE, max); coverage is the share of
//!   the true faces (outside door openings) within 5 cm of a detected face.
//! - Doors: matched by centre within 0.40 m; centre and width errors.
//! - Rooms: footprint IoU of each true room with its best detected room.
//! - Furniture: true items (all but the dock plate, which is below the
//!   LiDAR plane) matched to detected boxes by footprint IoU ≥ 0.25;
//!   precision, recall, kind accuracy among matches, centre and size errors.
//! - Zones: footprint IoU with the authored zone of the same kind.
//! - Places: distance to the authored place.
//!
//! IoUs are computed on a 2 cm raster of the polygons.

use crate::score::point_in_polygon;
use crate::site::Site;
use serde::{Deserialize, Serialize};
use vigil_contract::{FurnitureKind, OpeningKind, ZoneKind};
use vigil_mapping::Se2;

pub type Poly = Vec<[f64; 2]>;

pub fn iou(a: &Poly, b: &Poly) -> f64 {
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in a.iter().chain(b.iter()) {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let res = 0.02;
    let (fa, fb): (Vec<[f32; 2]>, Vec<[f32; 2]>) = (
        a.iter().map(|p| [p[0] as f32, p[1] as f32]).collect(),
        b.iter().map(|p| [p[0] as f32, p[1] as f32]).collect(),
    );
    let (mut inter, mut uni) = (0usize, 0usize);
    let mut y = lo[1] + res / 2.0;
    while y < hi[1] {
        let mut x = lo[0] + res / 2.0;
        while x < hi[0] {
            let p = [x as f32, y as f32];
            let (ia, ib) = (point_in_polygon(&fa, p), point_in_polygon(&fb, p));
            if ia && ib {
                inter += 1;
            }
            if ia || ib {
                uni += 1;
            }
            x += res;
        }
        y += res;
    }
    if uni == 0 {
        0.0
    } else {
        inter as f64 / uni as f64
    }
}

fn obb(centre: [f64; 2], size: [f64; 2], yaw: f64) -> Poly {
    let (s, c) = yaw.sin_cos();
    let (hx, hy) = (size[0] / 2.0, size[1] / 2.0);
    [[-hx, -hy], [hx, -hy], [hx, hy], [-hx, hy]]
        .iter()
        .map(|q| [centre[0] + c * q[0] - s * q[1], centre[1] + s * q[0] + c * q[1]])
        .collect()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallScore {
    pub detected_faces: usize,
    pub rmse_m: f64,
    pub max_m: f64,
    pub coverage_5cm: f64,
    pub thickness_measured_m: Vec<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoorMatch {
    pub id: String,
    pub true_width_m: f64,
    pub entry: bool,
    pub found: bool,
    pub closed_detected: bool,
    pub centre_error_m: Option<f64>,
    pub width_error_m: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FurnitureMatch {
    pub true_id: String,
    pub true_kind: FurnitureKind,
    pub detected_kind: Option<FurnitureKind>,
    pub iou: f64,
    pub centre_error_m: Option<f64>,
    /// Detected minus true, long and short side, metres.
    pub size_error_m: Option<[f64; 2]>,
    pub height_error_m: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructureScore {
    pub rooms_true: usize,
    pub rooms_detected: usize,
    pub room_iou: Vec<(String, f64)>,
    pub walls: WallScore,
    pub doors: Vec<DoorMatch>,
    pub doors_detected: usize,
    pub furniture: Vec<FurnitureMatch>,
    pub furniture_detected: usize,
    pub furniture_precision: f64,
    pub furniture_recall: f64,
    pub furniture_kind_accuracy: f64,
    pub zones: Vec<(ZoneKind, Option<f64>)>,
    pub places_error_m: Vec<(String, Option<f64>)>,
    pub mattress_error_m: Option<f64>,
    /// The map placed on the floor plan, against the truth (the map frame
    /// starts at the dock). Absent where no registration was run.
    #[serde(default)]
    pub registration: Option<RegistrationScore>,
    /// Where the map's surfaces sit against the truth, by source (map_quality.rs).
    /// Absent in scores written before it existed.
    #[serde(default)]
    pub quality: Option<crate::map_quality::MapQualityScore>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistrationScore {
    pub position_error_m: f64,
    pub heading_error_deg: f64,
    /// The product's own residual and inlier share (what it reports).
    pub residual_m: f64,
    pub inlier_share: f64,
}

/// The top of the furniture as the simulator builds it (vigil-optics, the
/// same geometry the D435 model sees), metres above the floor.
pub fn physical_top(f: &vigil_contract::Furniture) -> f64 {
    vigil_optics::furniture::furniture(f, f.position, f.yaw_rad).bounds.hi.z
}

pub fn registration_score(r: &vigil_mapping::register::Registration, dock: &Se2) -> RegistrationScore {
    RegistrationScore {
        position_error_m: r.map_to_site.dist(dock),
        heading_error_deg: vigil_mapping::geom::wrap(r.map_to_site.th - dock.th).abs().to_degrees(),
        residual_m: (1.0 - r.quality).max(0.0) * vigil_mapping::matcher::FIELD_SIGMA_M,
        inlier_share: r.inlier_share,
    }
}

/// The map products in the world frame, as the scorer needs them.
pub struct Detected {
    /// Room footprints.
    pub rooms: Vec<Poly>,
    /// Wall faces as segments, each with the side its room lies on.
    pub faces: Vec<DetectedFace>,
    pub wall_thickness_measured: Vec<f64>,
    /// (centre, width, closed).
    pub doors: Vec<([f64; 2], f64, bool)>,
    /// (footprint, centre, [long, short], kind, measured height).
    pub items: Vec<(Poly, [f64; 2], [f64; 2], FurnitureKind, Option<f64>)>,
    pub zones: Vec<(ZoneKind, Poly)>,
    pub standing_at_bed: Option<[f64; 2]>,
    pub aid_bedside: Option<[f64; 2]>,
    pub wait_point: Option<[f64; 2]>,
    pub mattress_m: Option<f64>,
}

/// True interior wall-face sample points (2 cm), outside door openings.
/// One wall face of the map (world frame).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DetectedFace {
    pub a: [f64; 2],
    pub b: [f64; 2],
    /// Unit normal towards the room the face bounds.
    pub into_room: [f64; 2],
}

/// A true room's floor at its wall faces. The layout draws a room to its
/// walls' centre lines; a map's room ends at the faces (`MappedRoom.polygon`).
/// Each side lying on a wall moves in by half that wall's thickness; a side
/// on no wall (an open boundary) stays. Convex rooms (the layouts' rectangles).
pub fn true_room_at_faces(site: &Site, room: &vigil_contract::Room) -> Poly {
    let p: Poly = room.polygon.iter().map(|q| [q[0] as f64, q[1] as f64]).collect();
    let n = p.len();
    let area2: f64 = (0..n).map(|i| p[i][0] * p[(i + 1) % n][1] - p[(i + 1) % n][0] * p[i][1]).sum();
    let ccw = if area2 >= 0.0 { 1.0 } else { -1.0 };
    let walls = site.walls();
    // Each side's line (a point on it, its direction), moved inward.
    let lines: Vec<([f64; 2], [f64; 2])> = (0..n)
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % n]);
            let len = (b[0] - a[0]).hypot(b[1] - a[1]);
            let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
            let inward = [-d[1] * ccw, d[0] * ccw];
            let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            let half = walls
                .iter()
                .filter_map(|w| {
                    let (wa, wb) = ([w.a[0] as f64, w.a[1] as f64], [w.b[0] as f64, w.b[1] as f64]);
                    let wl = (wb[0] - wa[0]).hypot(wb[1] - wa[1]);
                    let wd = [(wb[0] - wa[0]) / wl, (wb[1] - wa[1]) / wl];
                    let rel = [mid[0] - wa[0], mid[1] - wa[1]];
                    let along = rel[0] * wd[0] + rel[1] * wd[1];
                    let off = (rel[0] * wd[1] - rel[1] * wd[0]).abs();
                    let parallel = (wd[0] * d[1] - wd[1] * d[0]).abs() < 0.01;
                    (parallel && off < 0.01 && along > -0.01 && along < wl + 0.01).then_some(w.thickness_m as f64 / 2.0)
                })
                .fold(0.0, f64::max);
            ([a[0] + inward[0] * half, a[1] + inward[1] * half], d)
        })
        .collect();
    // Each corner where the previous side's line meets this one's.
    (0..n)
        .map(|i| {
            let ((p1, d1), (p2, d2)) = (lines[(i + n - 1) % n], lines[i]);
            let den = d1[0] * d2[1] - d1[1] * d2[0];
            let t = ((p2[0] - p1[0]) * d2[1] - (p2[1] - p1[1]) * d2[0]) / den;
            [p1[0] + d1[0] * t, p1[1] + d1[1] * t]
        })
        .collect()
}

/// The true wall faces outside door openings, sampled every 2 cm.
pub fn true_faces(site: &Site) -> Vec<[f64; 2]> {
    true_faces_facing(site).into_iter().map(|(p, _)| p).collect()
}

/// `true_faces` with each sample's unit normal towards its room.
pub fn true_faces_facing(site: &Site) -> Vec<([f64; 2], [f64; 2])> {
    let rooms = site.rooms();
    let inside = |p: [f64; 2]| rooms.iter().any(|r| point_in_polygon(&r.polygon, [p[0] as f32, p[1] as f32]));
    let mut out = Vec::new();
    for w in site.walls() {
        let (a, b) = ([w.a[0] as f64, w.a[1] as f64], [w.b[0] as f64, w.b[1] as f64]);
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let dir = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
        let nrm = [-dir[1], dir[0]];
        let half = w.thickness_m as f64 / 2.0;
        let cuts: Vec<(f64, f64)> = site
            .layout
            .openings
            .iter()
            .filter(|o| o.wall_id == w.id && o.kind == OpeningKind::Door)
            .map(|o| (o.offset_m as f64, (o.offset_m + o.width_m) as f64))
            .collect();
        let mut s = 0.0;
        while s <= len {
            if !cuts.iter().any(|(c0, c1)| s >= *c0 && s <= *c1) {
                for side in [-1.0, 1.0] {
                    let f = [a[0] + dir[0] * s + nrm[0] * side * half, a[1] + dir[1] * s + nrm[1] * side * half];
                    let probe = [f[0] + nrm[0] * side * 0.03, f[1] + nrm[1] * side * 0.03];
                    if inside(probe) {
                        out.push((f, [nrm[0] * side, nrm[1] * side]));
                    }
                }
            }
            s += 0.02;
        }
    }
    out
}

pub fn score_structure(site: &Site, d: &Detected) -> StructureScore {
    // Walls.
    let tf = true_faces(site);
    let mut det_pts = Vec::new();
    for DetectedFace { a, b, .. } in &d.faces {
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let n = (len / 0.02).ceil().max(1.0) as usize;
        for k in 0..=n {
            let t = k as f64 / n as f64;
            det_pts.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    let nearest = |p: [f64; 2], set: &[[f64; 2]]| set.iter().map(|q| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt()).fold(f64::INFINITY, f64::min);
    let errs: Vec<f64> = det_pts.iter().map(|p| nearest(*p, &tf)).collect();
    let rmse = (errs.iter().map(|e| e * e).sum::<f64>() / errs.len().max(1) as f64).sqrt();
    let maxe = errs.iter().copied().fold(0.0, f64::max);
    let covered = tf.iter().filter(|p| nearest(**p, &det_pts) <= 0.05).count();
    let walls = WallScore {
        detected_faces: d.faces.len(),
        rmse_m: rmse,
        max_m: maxe,
        coverage_5cm: covered as f64 / tf.len().max(1) as f64,
        thickness_measured_m: d.wall_thickness_measured.clone(),
    };
    // Doors.
    let doors: Vec<DoorMatch> = site
        .doors()
        .into_iter()
        .map(|(o, c, _)| {
            let c = [c[0] as f64, c[1] as f64];
            let best = d
                .doors
                .iter()
                .map(|(dc, w, closed)| (((dc[0] - c[0]).powi(2) + (dc[1] - c[1]).powi(2)).sqrt(), *w, *closed))
                .filter(|(e, _, _)| *e < 0.40)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            DoorMatch {
                id: o.id.clone(),
                true_width_m: o.width_m as f64,
                entry: o.id == site.entry_id,
                found: best.is_some(),
                closed_detected: best.is_some_and(|b| b.2),
                centre_error_m: best.map(|b| b.0),
                width_error_m: best.map(|b| b.1 - o.width_m as f64),
            }
        })
        .collect();
    // Rooms, at their wall faces as the map's are (`MappedRoom.polygon`).
    let room_iou = site
        .rooms()
        .iter()
        .map(|r| {
            let poly = true_room_at_faces(site, r);
            let best = d.rooms.iter().map(|q| iou(&poly, q)).fold(0.0, f64::max);
            (r.id.clone(), best)
        })
        .collect();
    // Furniture.
    let truth: Vec<_> = site.furniture().into_iter().filter(|f| f.kind != FurnitureKind::RobotDock).collect();
    let mut used = vec![false; d.items.len()];
    let mut furniture = Vec::new();
    for f in &truth {
        let fp = obb([f.position[0] as f64, f.position[1] as f64], [f.size_m[0] as f64, f.size_m[1] as f64], f.yaw_rad as f64);
        let best = d
            .items
            .iter()
            .enumerate()
            .filter(|(i, _)| !used[*i])
            .map(|(i, it)| (i, iou(&fp, &it.0)))
            .filter(|(_, v)| *v >= 0.25)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let (tl, ts) = {
            let (a, b) = (f.size_m[0] as f64, f.size_m[1] as f64);
            (a.max(b), a.min(b))
        };
        furniture.push(match best {
            Some((i, v)) => {
                used[i] = true;
                let it = &d.items[i];
                FurnitureMatch {
                    true_id: f.id.clone(),
                    true_kind: f.kind,
                    detected_kind: Some(it.3),
                    iou: v,
                    centre_error_m: Some(((it.1[0] - f.position[0] as f64).powi(2) + (it.1[1] - f.position[1] as f64).powi(2)).sqrt()),
                    size_error_m: Some([it.2[0] - tl, it.2[1] - ts]),
                    // Against the simulated object's physical top (a bed's
                    // headboard, a chair's back), which is what a camera sees.
                    height_error_m: it.4.map(|h| h - physical_top(f)),
                }
            }
            None => FurnitureMatch {
                true_id: f.id.clone(),
                true_kind: f.kind,
                detected_kind: None,
                iou: 0.0,
                centre_error_m: None,
                size_error_m: None,
                height_error_m: None,
            },
        });
    }
    let matched = furniture.iter().filter(|m| m.detected_kind.is_some()).count();
    let right_kind = furniture.iter().filter(|m| m.detected_kind == Some(m.true_kind)).count();
    // Zones.
    let zones = [ZoneKind::BedExit, ZoneKind::BathroomDoor, ZoneKind::ApartmentExit]
        .iter()
        .map(|k| {
            let t = site.zones().into_iter().find(|z| z.kind == *k).map(|z| z.polygon.iter().map(|p| [p[0] as f64, p[1] as f64]).collect::<Poly>());
            let v = t.and_then(|t| d.zones.iter().filter(|(dk, _)| dk == k).map(|(_, p)| iou(&t, p)).reduce(f64::max));
            (*k, v)
        })
        .collect();
    let pl = &site.places;
    let dist = |a: Option<[f64; 2]>, b: [f32; 2]| a.map(|a| ((a[0] - b[0] as f64).powi(2) + (a[1] - b[1] as f64).powi(2)).sqrt());
    let places_error_m = vec![
        ("standingAtBed".to_string(), dist(d.standing_at_bed, pl.standing_at_bed)),
        ("aidBedside".to_string(), dist(d.aid_bedside, pl.aid_bedside)),
        ("waitPoint".to_string(), dist(d.wait_point, pl.robot_wait)),
    ];
    StructureScore {
        rooms_true: site.rooms().len(),
        rooms_detected: d.rooms.len(),
        room_iou,
        walls,
        doors_detected: d.doors.len(),
        doors,
        furniture_detected: d.items.len(),
        furniture_precision: matched as f64 / d.items.len().max(1) as f64,
        furniture_recall: matched as f64 / truth.len().max(1) as f64,
        furniture_kind_accuracy: right_kind as f64 / matched.max(1) as f64,
        furniture,
        zones,
        places_error_m,
        mattress_error_m: d.mattress_m.map(|m| m - pl.mattress_m as f64),
        registration: None,
        quality: None,
    }
}

/// Map-frame point to world, by the dock pose.
pub fn to_world(dock: &Se2, p: [f64; 2]) -> [f64; 2] {
    dock.apply(p)
}

/// A fallback only: the plan frame a site map was extracted in, radians in
/// [0, π/2), estimated as its walls' direction modulo 90°, averaged on the
/// circle of quarter turns. None without walls. It assumes the walls are
/// axis-aligned in that frame, which held for `vigil-sitemap/1` (rectangle
/// rooms) and holds for most walls of a `vigil-sitemap/2` map, whose walls
/// may lie at any angle; a run's replay carries the frame itself
/// (`planRotationRad`), and vigil_map_rebuild uses this only for a replay
/// written before it did.
pub fn plan_rotation_of(map: &vigil_contract::SiteMap) -> Option<f64> {
    use std::f64::consts::FRAC_PI_2;
    let (mut s, mut c) = (0.0, 0.0);
    for w in &map.walls {
        let a = ((w.b[1] - w.a[1]) as f64).atan2((w.b[0] - w.a[0]) as f64);
        // Angles modulo 90° are points on a circle traversed four times as fast.
        s += (4.0 * a).sin();
        c += (4.0 * a).cos();
    }
    (!map.walls.is_empty()).then(|| (s.atan2(c) / 4.0).rem_euclid(FRAC_PI_2))
}

/// How `b`'s room geometry differs from `a`'s (map frame): a room of `a`
/// that no room of `b` matches (`matched_rooms`), a matched pair whose
/// outlines lie more than `tol` apart (`outline_distance`), or a different
/// room count. Empty when they match. Kinds are not compared (a rebuild has
/// no depth fusion, and kinds follow the furniture its heights classify):
/// see `room_kind_differences`.
pub fn room_differences(a: &vigil_contract::SiteMap, b: &vigil_contract::SiteMap, tol: f32) -> Vec<String> {
    let mut out = Vec::new();
    if a.rooms.len() != b.rooms.len() {
        out.push(format!("{} rooms against {}", b.rooms.len(), a.rooms.len()));
    }
    let m = matched_rooms(a, b);
    for (i, ra) in a.rooms.iter().enumerate() {
        match m[i] {
            None => out.push(format!("room {} ({:?}) {:?} has no match", ra.id, ra.kind, ra.polygon)),
            Some(j) => {
                let d = outline_distance(&ra.polygon, &b.rooms[j].polygon);
                if d > tol as f64 {
                    out.push(format!("room {} ({:?}) moved {d:.4} m (against {})", ra.id, ra.kind, b.rooms[j].id));
                }
            }
        }
    }
    out
}

/// Rooms matched by geometry whose kinds differ: (`a`'s, `b`'s).
pub fn room_kind_differences(a: &vigil_contract::SiteMap, b: &vigil_contract::SiteMap, tol: f32) -> Vec<(Option<vigil_contract::RoomKind>, Option<vigil_contract::RoomKind>)> {
    let m = matched_rooms(a, b);
    a.rooms
        .iter()
        .zip(m)
        .filter_map(|(ra, j)| j.map(|j| (ra, &b.rooms[j])))
        .filter(|(ra, rb)| outline_distance(&ra.polygon, &rb.polygon) <= tol as f64 && rb.kind != ra.kind)
        .map(|(ra, rb)| (ra.kind, rb.kind))
        .collect()
}

/// For each room of `a`, the room of `b` it matches: one to one, greedily by
/// descending footprint IoU (`iou`, a 2 cm raster), a pair accepted only at
/// IoU ≥ 0.5. Greedy is exact here: one map's rooms are disjoint, so a room
/// of `b` overlaps at most one room of `a` by more than half their union
/// (and the other way round), the pairs above 0.5 are unique, and greedy and
/// Hungarian assignment give the same pairs. Polygons are compared as areas,
/// so an outline that gains or loses a vertex (a traced `vigil-sitemap/2`
/// room) matches as well as a rectangle's corners did.
pub fn matched_rooms(a: &vigil_contract::SiteMap, b: &vigil_contract::SiteMap) -> Vec<Option<usize>> {
    let poly = |r: &vigil_contract::MappedRoom| -> Poly { r.polygon.iter().map(|p| [p[0] as f64, p[1] as f64]).collect() };
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (i, ra) in a.rooms.iter().enumerate() {
        for (j, rb) in b.rooms.iter().enumerate() {
            let v = iou(&poly(ra), &poly(rb));
            if v >= 0.5 {
                pairs.push((v, i, j));
            }
        }
    }
    pairs.sort_by(|x, y| y.0.total_cmp(&x.0));
    let (mut out, mut taken) = (vec![None; a.rooms.len()], vec![false; b.rooms.len()]);
    for (_, i, j) in pairs {
        if out[i].is_none() && !taken[j] {
            out[i] = Some(j);
            taken[j] = true;
        }
    }
    out
}

/// How far apart two outlines lie: the largest distance from a vertex of
/// either polygon to the other's boundary (the Hausdorff distance sampled at
/// both outlines' vertices), metres; a vertex added on a straight edge moves
/// nothing.
pub fn outline_distance(a: &[[f32; 2]], b: &[[f32; 2]]) -> f64 {
    let to_edges = |p: [f32; 2], poly: &[[f32; 2]]| -> f64 {
        let n = poly.len();
        (0..n)
            .map(|i| {
                let (s, e) = (poly[i], poly[(i + 1) % n]);
                let (sx, sy, ex, ey, px, py) = (s[0] as f64, s[1] as f64, e[0] as f64, e[1] as f64, p[0] as f64, p[1] as f64);
                let (dx, dy) = (ex - sx, ey - sy);
                let l2 = dx * dx + dy * dy;
                let t = if l2 > 0.0 { (((px - sx) * dx + (py - sy) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
                (px - sx - t * dx).hypot(py - sy - t * dy)
            })
            .fold(f64::INFINITY, f64::min)
    };
    let one = |x: &[[f32; 2]], y: &[[f32; 2]]| x.iter().map(|p| to_edges(*p, y)).fold(0.0, f64::max);
    if a.is_empty() || b.is_empty() {
        return f64::INFINITY;
    }
    one(a, b).max(one(b, a))
}

/// The product's site map, in the world frame, as the scorer reads it.
///
/// Wall faces: along every published wall segment, each of its two faces
/// (the centre line ±thickness/2), sampled every 2 cm and kept where a probe
/// 4 cm beyond the face lies inside a room polygon. That drops the outside
/// face of an outer wall (no room beyond it) and the stretches past a wall's
/// end. It assumes a published room polygon reaches the wall faces, so the
/// probe beyond a face lands inside it: true of `vigil-sitemap/1`'s
/// rectangles placed at the faces, and of `vigil-sitemap/2`'s polygons, whose
/// wall edges are the fitted faces themselves, at any angle and any outline.
pub fn detected_from_map(map: &vigil_contract::SiteMap, dock: &Se2) -> Detected {
    let w = |p: [f32; 2]| to_world(dock, [p[0] as f64, p[1] as f64]);
    let rooms: Vec<Poly> = map.rooms.iter().map(|r| r.polygon.iter().map(|p| w(*p)).collect()).collect();
    let rooms32: Vec<Vec<[f32; 2]>> = map.rooms.iter().map(|r| r.polygon.clone()).collect();
    // Wall faces: each centre line offset by ±thickness/2, kept where a room lies beside it.
    let mut faces = Vec::new();
    for wl in &map.walls {
        let len = ((wl.b[0] - wl.a[0]).powi(2) + (wl.b[1] - wl.a[1]).powi(2)).sqrt().max(1e-6);
        let dir = [(wl.b[0] - wl.a[0]) / len, (wl.b[1] - wl.a[1]) / len];
        let nrm = [-dir[1], dir[0]];
        for side in [-1.0f32, 1.0] {
            let off = side * wl.thickness_m / 2.0;
            let a = [wl.a[0] + nrm[0] * off, wl.a[1] + nrm[1] * off];
            let b = [wl.b[0] + nrm[0] * off, wl.b[1] + nrm[1] * off];
            // This side's normal, turned into the world frame with the face.
            let into_room = {
                let (o, q) = (w(a), w([a[0] + nrm[0] * side, a[1] + nrm[1] * side]));
                [q[0] - o[0], q[1] - o[1]]
            };
            let face = |s: [f32; 2], e: [f32; 2]| DetectedFace { a: w(s), b: w(e), into_room };
            // Clip to the stretch with a room on this side (sampled every 2 cm).
            let n = (len / 0.02).ceil() as usize;
            let mut run: Option<[f32; 2]> = None;
            let mut last = a;
            for k in 0..=n {
                let t = k as f32 / n as f32;
                let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                let probe = [p[0] + nrm[0] * side * 0.04, p[1] + nrm[1] * side * 0.04];
                let room = rooms32.iter().any(|r| point_in_polygon(r, probe));
                match (room, run) {
                    (true, None) => run = Some(p),
                    (false, Some(s)) => {
                        faces.push(face(s, last));
                        run = None;
                    }
                    _ => {}
                }
                last = p;
            }
            if let Some(s) = run {
                faces.push(face(s, last));
            }
        }
    }
    Detected {
        rooms,
        faces,
        wall_thickness_measured: Vec::new(),
        doors: map
            .doors
            .iter()
            .map(|d| (w(d.centre), d.opening.width_m as f64, d.state == vigil_contract::DoorState::Closed))
            .collect(),
        items: map
            .furniture
            .iter()
            .map(|f| {
                let it = &f.item;
                let c = w(it.position);
                let yaw = it.yaw_rad as f64 + dock.th;
                let fp = obb(c, [it.size_m[0] as f64, it.size_m[1] as f64], yaw);
                (fp, c, [it.size_m[0] as f64, it.size_m[1] as f64], it.kind, f.height_measured.then_some(it.size_m[2] as f64))
            })
            .collect(),
        zones: map.zones.iter().map(|z| (z.zone.kind, z.zone.polygon.iter().map(|p| w(*p)).collect())).collect(),
        standing_at_bed: map.places.standing_at_bed.map(w),
        aid_bedside: map.places.aid_bedside.map(w),
        wait_point: map.places.wait_point.map(w),
        mattress_m: map.places.mattress_m.map(|m| m as f64),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::{MappedRoom, Wall};

    /// A site map holding only these rooms and walls.
    fn site_map(rooms: &[MappedRoom], walls: &[Wall]) -> vigil_contract::SiteMap {
        let occupancy = vigil_contract::OccupancyGrid::encode([0.0, 0.0], 0.04, 1, 1, [vigil_contract::OccupancyState::Free]);
        serde_json::from_value(serde_json::json!({
            "format": vigil_contract::SITE_MAP_FORMAT, "spaceId": "test", "robotId": "robot", "occupancy": occupancy,
            "ceilingHeightM": null, "rooms": rooms, "walls": walls, "doors": [], "furniture": [], "zones": [],
            "places": {"dock": [0.0, 0.0, 0.0], "bedId": null, "standingAtBed": null, "aidBedside": null, "waitPoint": null, "mattressM": null},
            "sensors": [], "registration": null, "mesh": null,
            "quality": {"outcome": "Complete", "durationS": 0.0, "distanceM": 0.0, "keyframes": 0, "loopClosures": 0, "odometryFallbacks": 0, "freeM2": 0.0, "backOnDock": true},
        }))
        .expect("a site map")
    }

    fn room(id: &str, polygon: Vec<[f32; 2]>) -> MappedRoom {
        MappedRoom { id: id.into(), kind: None, polygon, area_m2: 0.0 }
    }

    /// An L-shaped room (6 m × 5 m less 3.5 m × 2 m), counter-clockwise,
    /// turned 30° and moved: not a rectangle, not axis-aligned.
    fn ell() -> Vec<[f32; 2]> {
        let (s, c) = 30f32.to_radians().sin_cos();
        [[0.0, 0.0], [6.0, 0.0], [6.0, 3.0], [2.5, 3.0], [2.5, 5.0], [0.0, 5.0]]
            .iter()
            .map(|p: &[f32; 2]| [1.0 + c * p[0] - s * p[1], 2.0 + s * p[0] + c * p[1]])
            .collect()
    }

    #[test]
    fn the_face_probe_keeps_every_inner_face_of_a_turned_ell_and_drops_the_outer_ones() {
        let poly = ell();
        let t = 0.12f32;
        // Each side's wall: its centre line half a thickness outside (the
        // room is on the left of a counter-clockwise side), half a thickness longer at each end.
        let walls: Vec<Wall> = (0..poly.len())
            .map(|i| {
                let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                let len = (b[0] - a[0]).hypot(b[1] - a[1]);
                let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
                let out = [d[1], -d[0]];
                let at = |p: [f32; 2], s: f32| [p[0] + d[0] * s + out[0] * t / 2.0, p[1] + d[1] * s + out[1] * t / 2.0];
                Wall { id: format!("wall-{}", i + 1), a: at(a, -t / 2.0), b: at(b, t / 2.0), thickness_m: t, height_m: 2.4, construction: None }
            })
            .collect();
        let d = detected_from_map(&site_map(&[room("room-1", poly.clone())], &walls), &Se2::IDENTITY);
        let p64: Poly = poly.iter().map(|p| [p[0] as f64, p[1] as f64]).collect();
        let on_side = |f: &DetectedFace, i: usize| {
            let (a, b) = (p64[i], p64[(i + 1) % p64.len()]);
            let len = (b[0] - a[0]).hypot(b[1] - a[1]);
            let dist = |p: [f64; 2]| ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])).abs() / len;
            dist(f.a) < 1e-3 && dist(f.b) < 1e-3
        };
        // Every kept face lies on a side of the room (an inner face), but
        // where the two walls of the reflex corner run on half a thickness
        // into the room: their outer faces' last 6 cm each.
        let stray: f64 = d.faces.iter().filter(|f| !(0..poly.len()).any(|i| on_side(f, i))).map(|f| (f.b[0] - f.a[0]).hypot(f.b[1] - f.a[1])).sum();
        assert!(stray <= 0.15, "{stray:.3} m of outer faces kept: {:?}", d.faces);
        // And every side is covered to within the 2 cm sampling at its ends.
        for i in 0..poly.len() {
            let (a, b) = (p64[i], p64[(i + 1) % p64.len()]);
            let side = (b[0] - a[0]).hypot(b[1] - a[1]);
            let kept: f64 = d.faces.iter().filter(|f| on_side(f, i)).map(|f| (f.b[0] - f.a[0]).hypot(f.b[1] - f.a[1])).sum();
            assert!(kept >= side - 0.1, "side {i}: {kept:.3} of {side:.3} m kept");
        }
    }

    #[test]
    fn rooms_match_by_area_one_to_one_and_a_collinear_vertex_moves_nothing() {
        let a = site_map(&[room("room-1", ell()), room("room-2", vec![[10.0, 0.0], [12.0, 0.0], [12.0, 2.0], [10.0, 2.0]])], &[]);
        // The same rooms, listed the other way round; the L gains a vertex
        // halfway along its first side, the square moves 1.5 cm.
        let mut l = ell();
        let mid = [(l[0][0] + l[1][0]) / 2.0, (l[0][1] + l[1][1]) / 2.0];
        l.insert(1, mid);
        let b = site_map(&[room("room-a", vec![[10.015, 0.0], [12.015, 0.0], [12.015, 2.0], [10.015, 2.0]]), room("room-b", l.clone())], &[]);
        assert_eq!(matched_rooms(&a, &b), vec![Some(1), Some(0)]);
        assert!(outline_distance(&ell(), &l) < 1e-5);
        assert!(room_differences(&a, &b, 0.02).is_empty(), "{:?}", room_differences(&a, &b, 0.02));
        let moved = room_differences(&a, &b, 0.01);
        assert_eq!(moved.len(), 1, "{moved:?}");
        assert!(moved[0].contains("room-2"), "{moved:?}");
        // A room with no counterpart above IoU 0.5 has no match.
        let c = site_map(&[room("room-x", vec![[11.5, 0.0], [13.5, 0.0], [13.5, 2.0], [11.5, 2.0]])], &[]);
        assert_eq!(matched_rooms(&a, &c), vec![None, None]);
    }
}
