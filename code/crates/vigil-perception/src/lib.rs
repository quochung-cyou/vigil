//! Room-node perception: what the ceiling IR camera shows, as people with a
//! posture, keypoints and floor position, and the resident's state for the
//! care engine. Product code: pure Rust, the network runs in tract, nothing
//! here knows the simulator or the ground truth.
//!
//! ```text
//! IR frame (8-bit, 320×180, padded to 320×192) → network (seg, posture, keypoint heatmaps, stride 4)
//!   → decode (person regions, posture vote, keypoints) → back-projection (fisheye calibration)
//!   → tracking (resident / staff) → state filter (sustained postures, bathroom by door)
//! ```
//!
//! API: `Perceiver::new(model, info, calibration, room)`, then
//! `perceive(&IrFrame) -> Result<PerceptionFrame, String>` once per camera
//! frame; `aid_distance_m()` is the walking aid's distance to the bed for
//! the care rules.

pub mod calib;
pub mod cloud;
pub mod decode;
pub mod model;
pub mod room_frame;
pub mod spec;
pub mod state;
pub mod track;
pub mod walker;

pub use calib::Calibration;
pub use model::Model;
pub use room_frame::RoomFrame;

use decode::{PersonDetection, Region};
use std::path::Path;
use std::time::Instant;
use track::Tracker;
use vigil_contract::{
    Layout, OpeningKind, PerceivedObject, PerceivedPerson, PerceivedPosture, PerceptionFrame, PerceptionSpec,
    Zone, ZoneKind,
};
use vigil_core::state::{PersonState, Role};

/// Walking aid within this distance of a walking person: walking with it, m [D].
pub const WITH_AID_M: f32 = 0.9;
/// Height of the robot body centre, m [D].
const ROBOT_Z_M: f64 = 0.3;

/// The time of the frame being analysed.
struct FrameTime {
    t: f32,
}

/// One camera frame as the room node receives it.
#[derive(Clone, Copy, Debug)]
pub struct IrFrame<'a> {
    /// Seconds since the node started.
    pub t: f32,
    /// spec::CAMERA_W × spec::CAMERA_H 8-bit IR values, row-major.
    pub pixels: &'a [u8],
}

/// Installation facts of the room the camera watches.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomContext {
    /// Bathroom door zone (floor plan), for "left by the bathroom door".
    pub bathroom_door: Vec<[f32; 2]>,
    /// Where the resident stands up from the bed; the aid should be near it.
    pub standing_at_bed: [f32; 2],
    /// Mattress top height, m.
    pub mattress_m: f32,
    /// State assumed at power-on until the camera confirms one.
    pub initial_state: PersonState,
    /// The room's fixed furniture, as the site layout places it: what can
    /// hide part of the walking aid from the camera (`walker::Visibility`).
    pub occluders: Vec<walker::Occluder>,
    /// The centroid estimate's calibration at the room's known aid places
    /// ([x, y, bound m, correction x, y m]: the bound stated with the
    /// corrected estimate, and the steady error taken off an estimate whose
    /// raw position lies at the place) and its bound elsewhere: the
    /// installation's commissioning calibration
    /// (perception/walker_place_bounds.json; measured with the walker placed
    /// at each place, again whenever the camera moves). None: not measured,
    /// and the centroid estimate states no bound.
    pub aid_place_bounds: Vec<[f32; 5]>,
    pub aid_elsewhere_bound_m: Option<f32>,
    /// What a walker region must show to take a known place's row
    /// (`PlaceGate`), as the calibration was measured with it. None: any
    /// single region whose estimate lies at a place takes it (robotsens-21's
    /// tables), and every other region the elsewhere bound.
    pub aid_place_gate: Option<PlaceGate>,
}

/// The evidence a walker region needs before the centroid estimate takes a
/// known aid place's row (its correction and the bound measured there): the
/// walker as the commissioning saw it at the place, at least `min_cells`
/// cells, and no perceived person's box within `person_gap_px` of the
/// region's (0: none touching it; negative: people are not looked at). The
/// row's bound is the p99 of whole-walker regions there; a fragment (one
/// leg's foot, a top rail: its centroid on `WALKER_Z_M` off by its unseen
/// height) or a region a person touches (their feet, or a walker they hide
/// in part) is not that walker, and states `walker::fragment_bound_m`
/// instead, at least the elsewhere bound (D-30). Nor is a region whose
/// corrected estimate lies farther from the place than the row's bound: the
/// row is for a walker at the place, and a whole walker 0.6 m from it can
/// have its raw estimate within `AID_PLACE_NEAR_M` (the perceiver's place
/// check, `Perceiver::estimate`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaceGate {
    pub min_cells: usize,
    pub person_gap_px: f32,
}

impl PlaceGate {
    /// Whether a region of `cells` cells in box `bbox_px` may take a place's
    /// row, with these perceived people's boxes in the frame.
    pub fn admits(&self, cells: usize, bbox_px: [f32; 4], people_px: &[[f32; 4]]) -> bool {
        cells >= self.min_cells && (self.person_gap_px < 0.0 || people_px.iter().all(|p| box_gap(bbox_px, *p) > self.person_gap_px))
    }
}

/// An estimate within this of a known aid place takes that place's bound, m
/// [D: the places are 1.25 m apart; the centroid estimate's p99 error at a
/// place is up to 0.47 m].
pub const AID_PLACE_NEAR_M: f32 = 0.6;

/// Centres of the doors of the camera's room (the room the resident stands
/// up in) other than the bathroom's: where carers come in and the resident
/// leaves, floor plan. An installation fact, like the bathroom door zone.
pub fn room_exits(layout: &Layout, standing_at_bed: [f32; 2]) -> Vec<[f32; 2]> {
    let bathroom_door = layout
        .zones
        .iter()
        .find(|z| z.kind == ZoneKind::BathroomDoor)
        .map(|z| z.polygon.clone())
        .unwrap_or_default();
    let Some(room) = layout
        .rooms
        .iter()
        .find(|r| polygon_distance(&r.polygon, standing_at_bed) == 0.0)
    else {
        return Vec::new();
    };
    layout
        .openings
        .iter()
        .filter(|o| o.kind == vigil_contract::OpeningKind::Door)
        .filter_map(|o| {
            let w = layout.walls.iter().find(|w| w.id == o.wall_id)?;
            let (dx, dy) = (w.b[0] - w.a[0], w.b[1] - w.a[1]);
            let len = (dx * dx + dy * dy).sqrt().max(1e-6);
            let k = (o.offset_m + o.width_m / 2.0) / len;
            Some([w.a[0] + dx * k, w.a[1] + dy * k])
        })
        .filter(|p| polygon_edge_distance(&room.polygon, *p) <= 0.2)
        .filter(|p| polygon_distance(&bathroom_door, *p) > 0.0)
        .collect()
}

/// How far an exit zone reaches into the apartment from its door's wall
/// (the wall's inner face; the zone also covers the doorway's reveal), m
/// [D: the onboarding zone template's 0.50 m, vigil-mapping
/// `zones::EXIT_DEPTH_M`, which the robot's map measures the same way].
pub const EXIT_ZONE_DEPTH_M: f32 = 0.5;

/// One door out of the apartment (`exits`).
#[derive(Clone, Debug, PartialEq)]
pub struct Exit {
    /// Its exit zone (`ZoneKind::ApartmentExit`, the door's id).
    pub zone: Zone,
    /// The doorway's middle on its wall's centre line, apartment frame, m.
    pub middle: [f32; 2],
    /// Unit normal of the wall towards the apartment.
    pub inward: [f32; 2],
    /// Unit direction of the wall (its `a` to `b`).
    pub along: [f32; 2],
    /// The doorway's width and its wall's thickness, m.
    pub width_m: f32,
    pub wall_thickness_m: f32,
}

impl Exit {
    /// A strip over the doorway's width from `from_m` to `to_m` off the
    /// wall's centre line, positive into the apartment: the exit zone is
    /// `strip(-wall_thickness_m / 2, wall_thickness_m / 2 + EXIT_ZONE_DEPTH_M)`.
    pub fn strip(&self, from_m: f32, to_m: f32) -> Vec<[f32; 2]> {
        let at = |s: f32, d: f32| {
            [self.middle[0] + self.along[0] * s + self.inward[0] * d, self.middle[1] + self.along[1] * s + self.inward[1] * d]
        };
        let h = self.width_m / 2.0;
        vec![at(-h, from_m), at(h, from_m), at(h, to_m), at(-h, to_m)]
    }
}

/// The apartment's doors out, one for every exit of `layout` (the
/// apartment's own layout: its rooms are the apartment). Of the two strips
/// beside a door, each its doorway's width along the wall, from the wall's
/// far face across the reveal to `EXIT_ZONE_DEPTH_M` in from its near face,
/// a door is an exit when exactly one has its centre on a room of the
/// layout: the other side is not the apartment (a corridor, a garden,
/// another block). That strip is the door's exit zone: the doorway itself
/// and the floor in front of it, so a resident last seen in the reveal was
/// last seen at the door. A door with a room on both sides is inside the
/// apartment. A window is not an exit because each ground-floor bedroom
/// window has a secure measure (Approved Document O 3.7) that the installer
/// confirms on site, a window without one getting an exit zone like a door:
/// the commissioning item "Exits confirmed" (docs/CLOUD.md), which also
/// confirms the set of exit doors. That item is not built yet, so excluding
/// windows is an assumption [D]. A door on a wall the layout does not have,
/// or with no room on either side, is not a layout of an apartment: refused.
pub fn exits(layout: &Layout) -> Result<Vec<Exit>, String> {
    let mut exits = Vec::new();
    for o in layout.openings.iter().filter(|o| o.kind == OpeningKind::Door) {
        let w = layout
            .walls
            .iter()
            .find(|w| w.id == o.wall_id)
            .ok_or_else(|| format!("{}: door {} is on wall {}, which the layout does not have", layout.name, o.id, o.wall_id))?;
        let (dx, dy) = (w.b[0] - w.a[0], w.b[1] - w.a[1]);
        let len = (dx * dx + dy * dy).sqrt();
        if !(len > 0.0) {
            return Err(format!("{}: door {} is on wall {}, which has no length", layout.name, o.id, w.id));
        }
        let dir = [dx / len, dy / len];
        let s = o.offset_m + o.width_m / 2.0;
        // The door seen from the wall's left (side 1) or right (side -1).
        let facing = |side: f32| Exit {
            zone: Zone { id: o.id.clone(), kind: ZoneKind::ApartmentExit, polygon: Vec::new() },
            middle: [w.a[0] + dir[0] * s, w.a[1] + dir[1] * s],
            inward: [-dir[1] * side, dir[0] * side],
            along: dir,
            width_m: o.width_m,
            wall_thickness_m: w.thickness_m,
        };
        // Its zone: the doorway's reveal, from the wall's far face, and
        // `EXIT_ZONE_DEPTH_M` in from its near face.
        let zone = |e: &Exit| e.strip(-e.wall_thickness_m / 2.0, e.wall_thickness_m / 2.0 + EXIT_ZONE_DEPTH_M);
        let on_a_room = |strip: &[[f32; 2]]| {
            let c = [strip.iter().map(|p| p[0]).sum::<f32>() / 4.0, strip.iter().map(|p| p[1]).sum::<f32>() / 4.0];
            layout.rooms.iter().any(|r| r.contains(c))
        };
        let (left, right) = (facing(1.0), facing(-1.0));
        let (l, r) = (zone(&left), zone(&right));
        let (mut exit, polygon) = match (on_a_room(&l), on_a_room(&r)) {
            (true, true) => continue,
            (true, false) => (left, l),
            (false, true) => (right, r),
            (false, false) => return Err(format!("{}: door {} has no room of the layout on either side", layout.name, o.id)),
        };
        exit.zone.polygon = polygon;
        exits.push(exit);
    }
    Ok(exits)
}

/// The apartment's exit zones, one per door out (`exits`).
pub fn exit_zones(layout: &Layout) -> Result<Vec<Zone>, String> {
    Ok(exits(layout)?.into_iter().map(|e| e.zone).collect())
}

impl RoomContext {
    pub fn from_layout(layout: &Layout, standing_at_bed: [f32; 2], mattress_m: f32) -> Self {
        RoomContext {
            bathroom_door: layout
                .zones
                .iter()
                .find(|z| z.kind == ZoneKind::BathroomDoor)
                .map(|z| z.polygon.clone())
                .unwrap_or_default(),
            standing_at_bed,
            mattress_m,
            initial_state: PersonState::LyingInBed,
            // The same boxes the renderer, the web and the robot's map place furniture by.
            occluders: layout
                .furniture
                .iter()
                .filter(|f| !f.movable)
                .map(|f| walker::Occluder { centre: f.position, size: f.size_m, yaw: f.yaw_rad })
                .collect(),
            aid_place_bounds: Vec::new(),
            aid_elsewhere_bound_m: None,
            aid_place_gate: None,
        }
    }

    /// The known aid place an estimate at `p` lies at: the nearest within
    /// `AID_PLACE_NEAR_M` ([x, y, bound, correction x, y]). `p` is the raw
    /// estimate, never a corrected one, so a correction cannot pick its own
    /// place; a walker near but not at the place is corrected too, and the
    /// measured bound covers what that leaves.
    pub fn aid_place_at(&self, p: [f32; 2]) -> Option<[f32; 5]> {
        let d = |q: &[f32; 5]| (q[0] - p[0]).hypot(q[1] - p[1]);
        self.aid_place_bounds.iter().filter(|q| d(q) <= AID_PLACE_NEAR_M).min_by(|a, b| d(a).total_cmp(&d(b))).copied()
    }

    /// The centroid estimate's stated bound for a raw estimate at `p`: its
    /// place's, else the elsewhere bound.
    pub fn aid_bound_at(&self, p: [f32; 2]) -> Option<f32> {
        self.aid_place_at(p).map(|q| q[2]).or(self.aid_elsewhere_bound_m)
    }

    /// The centroid estimate made from a raw one at `p`: at a known place,
    /// the place's correction taken off, with the place's bound; elsewhere,
    /// as it is, with the elsewhere bound.
    pub fn corrected_aid(&self, p: [f32; 2]) -> ([f32; 2], Option<f32>) {
        match self.aid_place_at(p) {
            Some(q) => ([p[0] - q[3], p[1] - q[4]], Some(q[2])),
            None => (p, self.aid_elsewhere_bound_m),
        }
    }

    /// Distance from a floor point to the bathroom door zone (0 inside), m.
    pub fn dist_to_bathroom_door(&self, p: [f32; 2]) -> f32 {
        polygon_distance(&self.bathroom_door, p)
    }

    /// Height of a person's torso centre for each posture, m [D]: the plane
    /// the detection's centre is back-projected onto.
    pub fn torso_height_m(&self, posture: PerceivedPosture) -> f64 {
        use PerceivedPosture as P;
        let m = self.mattress_m as f64;
        match posture {
            P::LyingInBed => m + 0.10,
            P::SittingInBed | P::SittingOnBedEdge => m + 0.30,
            P::Standing | P::Walking => 1.10,
            P::SittingInChair => 0.75,
            P::LyingOnFloor => LYING_ON_FLOOR_TORSO_M,
            P::SittingOnFloor => 0.35,
        }
    }

    /// Height of the hip joints for each posture, m [D]: hip height 0.53 of a
    /// 1.70 m stature standing (anthropometric ratio), else the supporting
    /// surface plus the thigh radius.
    pub fn hip_height_m(&self, posture: PerceivedPosture) -> f64 {
        use PerceivedPosture as P;
        let m = self.mattress_m as f64;
        match posture {
            P::Standing | P::Walking => 0.90,
            P::LyingInBed => m + 0.10,
            P::SittingInBed | P::SittingOnBedEdge => m + 0.08,
            P::SittingInChair => 0.53,
            P::LyingOnFloor | P::SittingOnFloor => 0.08,
        }
    }
}

/// Height of the ankle joints of a person standing on the floor, m [D].
const ANKLE_M: f64 = 0.066;

/// The torso plane of a person lying on the floor, m (`RoomContext::torso_height_m`
/// of `LyingOnFloor`) [D]: their hips and their head lie on it too, to a few cm.
pub const LYING_ON_FLOOR_TORSO_M: f64 = 0.10;

/// Where the head end of a person the camera model sees lying on the floor
/// is on the floor plan: the first of their head keypoint, their neck and
/// their shoulders' midpoint that is sure (confidence above 0.5, as for the
/// hips, `Perceiver::position`; both shoulders for the midpoint),
/// back-projected through `calib` onto their torso plane
/// (`LYING_ON_FLOOR_TORSO_M`). Each lies from their hips towards the head:
/// with their position it gives their body axis, which the robot's fall
/// response plans its standoff by (vigil-robot `WorldView::resident_head_pos`).
/// The neck and shoulders stand in for the head when the model is not sure of
/// its keypoint.
/// None for any other posture, none of them sure, or a point off the floor's
/// side of the lens. `person` is as `Perceiver::perceive` gives it:
/// keypoints in the calibration's image pixels, in `spec::KEYPOINTS` order.
pub fn lying_head_position(calib: &Calibration, person: &PerceivedPerson) -> Option<[f32; 2]> {
    if person.posture != PerceivedPosture::LyingOnFloor {
        return None;
    }
    let sure = |k: usize| person.keypoints.get(k).copied().filter(|j| j[2] > 0.5);
    let (head, neck, left, right) = (0, 1, 2, 3);
    let [u, v, _] = sure(head).or_else(|| sure(neck)).or_else(|| {
        let (l, r) = (sure(left)?, sure(right)?);
        Some([(l[0] + r[0]) / 2.0, (l[1] + r[1]) / 2.0, 1.0])
    })?;
    calib.plane_point(u as f64, v as f64, LYING_ON_FLOOR_TORSO_M)
}

/// A walker box this close to a person's box (image pixels) counts as in their
/// hands (negative: off). v1 had it off (it changed no event on v1's
/// validation, docs/results/perception_validation_round3.md); on v2's it
/// lowered the cost from 19 to 15 (docs/results/perception_v2_validation_round2.md).
pub const AID_ADJACENT_PX: f32 = 12.0;
/// Once seen walking with the aid, keep it this long through missed walker
/// detections (the aid does not vanish between frames), s [D].
pub const AID_HOLD_S: f32 = 1.5;

/// Gap between two image boxes, pixels (0 when they overlap).
fn box_gap(a: [f32; 4], b: [f32; 4]) -> f32 {
    let dx = (b[0] - a[2]).max(a[0] - b[2]).max(0.0);
    let dy = (b[1] - a[3]).max(a[1] - b[3]).max(0.0);
    dx.hypot(dy)
}

/// Distance between two floor points, m.
fn apart_m(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Distance from a point to a polygon's boundary, m (inside or out).
fn polygon_edge_distance(poly: &[[f32; 2]], p: [f32; 2]) -> f32 {
    (0..poly.len())
        .map(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len2 = dx * dx + dy * dy;
            let t = if len2 > 0.0 {
                (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            ((a[0] + t * dx - p[0]).powi(2) + (a[1] + t * dy - p[1]).powi(2)).sqrt()
        })
        .fold(f32::INFINITY, f32::min)
}

fn polygon_distance(poly: &[[f32; 2]], p: [f32; 2]) -> f32 {
    if poly.len() < 3 {
        return f32::INFINITY;
    }
    let mut inside = false;
    let mut best = f32::INFINITY;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 0.0 {
            (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (qx, qy) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
        best = best.min((qx * qx + qy * qy).sqrt());
    }
    if inside {
        0.0
    } else {
        best
    }
}

/// What the deployed model is (from the export's sidecar JSON), and the
/// sha256 of the model file itself.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelInfo {
    pub name: String,
    pub int8: bool,
    pub params: u64,
    pub macs: u64,
    /// sha256 of the .onnx file, hex.
    pub sha256: String,
}

impl ModelInfo {
    /// Read `<model>.json` written by perception/export.py (parsed as JSON:
    /// the name holds commas, audit E-17) and hash the model file.
    pub fn for_model(path: &Path) -> Result<Self, String> {
        use sha2::{Digest, Sha256};
        let side = path.with_extension("json");
        let text =
            std::fs::read_to_string(&side).map_err(|e| format!("{}: {e}", side.display()))?;
        let v: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", side.display()))?;
        let name = v["name"]
            .as_str()
            .ok_or_else(|| format!("{}: no \"name\"", side.display()))?
            .to_string();
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(ModelInfo {
            name,
            int8: v["int8"].as_bool().unwrap_or(false),
            params: v["params"].as_u64().unwrap_or(0),
            macs: v["macs"].as_u64().unwrap_or(0),
            sha256: format!("{:x}", Sha256::digest(&bytes)),
        })
    }
}

/// How a person's floor position is found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Placement {
    /// Ankles on the floor (upright), else hips at hip height, else the region centre.
    Joints,
    /// Hips (or the region centre) on the posture's torso plane: the first design.
    TorsoPlane,
    /// N-44's placement (docs/results/perception_leaf_retrain_preregistration.md
    /// §5, P1).
    /// - A Standing or Walking person is placed by their joints, each at its
    ///   height for stature `stature_m` (`UPRIGHT_SHARE_OF_STATURE`): the hips
    ///   if both are sure, else the lowest sure joint of the knees, wrists and
    ///   elbows.
    /// - With none of those sure (a body half hidden in a doorway), they are
    ///   placed by the median floor point of their own cells' measured range
    ///   (a depth model's); with no depth either, as `TorsoPlane`.
    /// - Any other posture as `TorsoPlane`.
    ///
    /// `stature_m` is the population's (the registration's E.2), never a
    /// simulated body's.
    Upright { stature_m: f32 },
}

/// Each keypoint's height as a share of stature for a person standing
/// upright (`spec::KEYPOINTS` order), from published anthropometry: NASA
/// Reference Publication 1024, *Anthropometric Source Book*, Vol. I (1978),
/// "Projected 1985 body size data". Each share is a dimension's mean over
/// the mean stature, male (pp. III-85, III-91) and female (pp. III-86,
/// III-92), the two averaged [D: the product does not know a person's sex].
/// The landmarks are the book's (pp. III-13 to III-18):
/// - hips: trochanteric height, the greater trochanter's top: 94.6 / 178.4
///   and 82.8 / 162.8 cm, so 0.5194;
/// - knees: tibiale height, the knee's joint line: 48.9 / 178.4 and
///   42.1 / 162.8, so 0.2664;
/// - elbows: the depression between humerus and radius: 113.0 / 178.4 and
///   102.6 / 162.8, so 0.6318;
/// - wrists: the ulna's most distal point: 87.1 / 178.4 and 79.4 / 162.8,
///   so 0.4880.
///
/// None where the book has no landmark matching the keypoint: its ankle
/// height is the ankle's minimum circumference, not the joint; its acromial
/// height the shoulder's top, not its joint; and it has no standing neck or
/// head-centre height. `Placement::Upright` does not use those keypoints.
pub const UPRIGHT_SHARE_OF_STATURE: [Option<f32>; 14] = [
    None,
    None,
    None,
    None,
    Some(0.6318),
    Some(0.6318),
    Some(0.4880),
    Some(0.4880),
    Some(0.5194),
    Some(0.5194),
    Some(0.2664),
    Some(0.2664),
    None,
    None,
];

/// Fewest of a person's depth cells their depth placement is taken from [D:
/// a median of fewer is one cell's error].
pub const DEPTH_PLACEMENT_MIN_CELLS: usize = 3;

/// How the perceiver placed a person on the floor (`Perceiver::placed_by`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum PlacedBy {
    /// `Placement::Joints`: the ankles, else the hips, else the region's centre.
    Joints,
    /// The torso plane: `Placement::TorsoPlane`, and `Placement::Upright`
    /// for anyone not upright, or upright with neither a joint nor the depth.
    TorsoPlane,
    /// `Placement::Upright` by this keypoint (`spec::KEYPOINTS` index) at its
    /// height: the hips' midpoint is the left hip's.
    Joint(usize),
    /// `Placement::Upright` by the depth median of the person's own cells.
    Depth,
}

/// One frame's detections, before tracking (`Perceiver::detections`): the
/// decoded network outputs, and each person's floor position and how it
/// was taken, in `decoded.people` order.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameDetections {
    pub decoded: decode::Decoded,
    pub positions: Vec<Option<[f32; 2]>>,
    pub placed: Vec<PlacedBy>,
}

/// H: the population stature N-44's fix (`n44_fix`) is evaluated at, m.
/// docs/results/perception_leaf_retrain_preregistration.md §5 E.2 fixes how
/// it is taken, and Part E's Amendment 2 pins it: the unweighted mean of the
/// Health Survey for England 2019's mean measured heights of men and women
/// aged 65–74 and 75+ (HSE19-Overweight-obesity-tab.xlsx, "Table 1", cells
/// AB22, AB25, AB66 and AB69; the table has no medians), 1.645574298865787025
/// m, 1.646 m to the millimetre. The literal is the amendment's; the f32
/// this constant holds is 1.6455743312835693359375 m.
pub const POPULATION_STATURE_M: Option<f32> = Some(1.645574298865787025);

/// F5's reaches (`IdentityConfig::return_bathroom_m`, `return_exit_m`), m:
/// the largest first-sighting distance measured on smoke data before any
/// registered set was rendered, plus 0.5 m [D], as
/// docs/results/perception_leaf_retrain_preregistration.md Part E
/// Amendment 3 records. From the bathroom door zone: the resident's first
/// sighting after leaving the bathroom, 0.98 m at most. From a room exit:
/// a companion's first sighting coming in by the room's door, 0.60 m at most.
pub const RETURN_BATHROOM_M: f32 = 1.5;
pub const RETURN_EXIT_M: f32 = 1.1;

/// N-44's fix, P1 of the registration's §5 (E.1), with F5 (P1′, Part E
/// Amendment 3): P0 (`PerceptionConfig::p0`) with `Placement::Upright` at
/// stature `stature_m`, the bathroom-return rule
/// (`StateConfig::bathroom_return`) and the return rule
/// (`IdentityConfig::return_bathroom_m`, `return_exit_m`).
pub fn n44_fix(stature_m: f32) -> PerceptionConfig {
    let d = PerceptionConfig::p0();
    PerceptionConfig {
        placement: Placement::Upright { stature_m },
        state: state::StateConfig { bathroom_return: true, ..d.state },
        identity: IdentityConfig { return_bathroom_m: RETURN_BATHROOM_M, return_exit_m: RETURN_EXIT_M, ..d.identity },
        ..d
    }
}

/// F7 (Part E2's identity part (a)): the bathroom reach of the return rule
/// while InBathroom, m, as Part E2's registration registers it
/// (docs/results/perception_part_e2_preregistration.md E2.2): 0.900 m. It is
/// the reach the builder-commit smoke chose by the rule of its note, which was
/// frozen before the smoke ran (docs/results/perception_part_e2_f7_smoke_note.md,
/// sha256 a974aa29…; seeds 17100, 17200 and 17300 + k, disjoint from E2's
/// sets; the grid's table perception_part_e2_f7_smoke_grid.txt, 785c5714… as
/// the run wrote it).
/// On the smoke, of the reaches that block no return, keep the entry, held and
/// return counts of E2-B's smoke and leave at least 0.100 m of return headroom
/// with both models, it has the fewest wrong hand-overs and premature exits
/// summed over M0 and M1: 13, against 17 for P1′ (F5's 1.5 m) and for 1.0 m to
/// 1.5 m. The grid ran at the f32 of "0.900", which is this literal's
/// (0.89999997615814208984375 m).
pub const F7_RETURN_BATHROOM_M: f32 = 0.9;

/// N-44's fix (`n44_fix`) with the return rule's bathroom reach given
/// (`IdentityConfig::return_bathroom_m`, F7): while InBathroom, a figure takes
/// the resident's identity only if first placed within `return_bathroom_m` of
/// the bathroom door zone. Everything else is `n44_fix(stature_m)`'s, and
/// `n44_fix_with(s, RETURN_BATHROOM_M)` is `n44_fix(s)`. At H
/// (`POPULATION_STATURE_M`) and F7's reach it is Part E3's cell, the default
/// (`PerceptionConfig::default`).
pub fn n44_fix_with(stature_m: f32, return_bathroom_m: f32) -> PerceptionConfig {
    let fix = n44_fix(stature_m);
    PerceptionConfig { identity: IdentityConfig { return_bathroom_m, ..fix.identity }, ..fix }
}

/// C1, the companion rule's values (`CompanionRule`), as PERCEPTION-D set them
/// from Part E2's E2-C frame dumps before any replay of the rule
/// [D: `clear_m` 1.0 m, the companion's second figures on those dumps lying
/// 0.15-0.77 m from them; `place_m` 0.5 m and `still_m` 0.3 m, a standing
/// person's placement jitter; `dwell_s` 2 s; `recent_s` 5 s, an older
/// resident's walk of about 1 m from the door; `clear_frames` 2, one-frame
/// misplacements].
pub const COMPANION_RULE: CompanionRule = CompanionRule { clear_m: 1.0, place_m: 0.5, dwell_s: 2.0, still_m: 0.3, recent_s: 5.0, clear_frames: 2 };

/// C1 (Part E4's candidate, not adopted: E4.8): Part E3's cell
/// (`n44_fix_with(H, F7_RETURN_BATHROOM_M)`) with the companion rule at
/// `COMPANION_RULE`.
pub fn companion_fix(stature_m: f32) -> PerceptionConfig {
    let cell = n44_fix_with(stature_m, F7_RETURN_BATHROOM_M);
    PerceptionConfig { identity: IdentityConfig { companion: COMPANION_RULE, ..cell.identity }, ..cell }
}

/// P's threshold (`PerceptionConfig::joint_check_m`), m: Part E5's, fixed in
/// its E5.0 from E2-C's single-person joint placements (p99.9 0.61 m,
/// maximum 0.67 m), as the lab's `e5::JOINT_CHECK_M` registers it.
pub const JOINT_CHECK_M: f32 = 1.0;

/// R+P (Part E5's shipped candidate): Part E3's cell (`n44_fix_with(H,
/// F7_RETURN_BATHROOM_M)`) with the placement check at `JOINT_CHECK_M`, and
/// nothing else changed. It passed every bar of Part E5 on its four fresh
/// sets with M1, scored once at the pins commit 462e74fe
/// (docs/results/perception_part_e5_result_record.md; E5.4 ships it).
pub fn placement_fix(stature_m: f32) -> PerceptionConfig {
    PerceptionConfig { joint_check_m: JOINT_CHECK_M, ..n44_fix_with(stature_m, F7_RETURN_BATHROOM_M) }
}

/// Who is the resident when the camera loses them for a moment (v2 rules;
/// every one off by default, i.e. v1's identity rules, until chosen on the
/// validation episodes).
#[derive(Clone, Copy, PartialEq)]
pub struct IdentityConfig {
    /// For this long after the resident was last seen on their own, s, (a)
    /// their state stands while their figure is merged with a carer's or
    /// hidden by the robot (not when last seen at a door), and (b) a figure
    /// reappearing where they were takes their identity (0: off).
    pub hold_s: f32,
    /// Hand-over radius in the image, pixels (0: off).
    pub handover_px: f32,
    /// A figure first seen within this distance of a room exit while the
    /// resident is known is staff, never the resident, m (negative: off).
    pub door_staff_m: f32,
    /// The return rule (N-46's fix, F5), m (negative: off): while the state
    /// is InBathroom, a figure takes the resident's identity only if it was
    /// first placed within this of the bathroom door zone, where the
    /// resident comes back. Any other figure (one already in the room, a
    /// carer coming in by the room's door, a false detection elsewhere) is
    /// not the resident.
    pub return_bathroom_m: f32,
    /// The same while the state is OutOfView, from a room exit (`room_exits`).
    /// It cannot tell the resident coming back from a carer coming in by
    /// that door.
    pub return_exit_m: f32,
    /// The companion rule (N-50, `CompanionRule`): while InBathroom, who
    /// may come back as the resident when a companion is at the door.
    pub companion: CompanionRule,
    /// A1, the hold allowance (`HoldAllowance`; the C2 development plan's
    /// candidate, development only, off in every shipped configuration).
    pub hold_allowance: HoldAllowance,
    /// B1, no phantom takes a stay's identity (the C2 development plan's
    /// candidate, development only; 0: off): while InBathroom, a track may
    /// take the resident's identity only once it has been placed by a joint
    /// (`PlacedBy::Joint`, the hips' midpoint among them) with at least three
    /// sure joints of known height (`Perceiver::joint_floor_points`) on this
    /// many frames on end. A frame on which the track is not seen, is placed
    /// otherwise, or has fewer such joints starts its count again. The plan
    /// fixes it at `confirm_frames` (5); its notes 2 (N2.1) and 3 read it.
    pub joint_frames: u32,
    /// B3, the identity cannot outlast the stay's start (the C2 development
    /// plan's candidate, development only; false: off): on the frame the
    /// state becomes InBathroom, the identity is taken from whatever track
    /// holds it. She is unseen in the bathroom, so a track still holding it
    /// then held it from before her entry and is not her; any track then
    /// takes it only by the return rule (`may_return`, F7's reach and the
    /// companion rule under C1). The plan's note 2 (N2.2) reads it.
    pub stay_drops_identity: bool,
    /// G, the hand-over guard (`FloorGuard`; the G development plan's
    /// candidates G0 and G1, development only, off in every shipped
    /// configuration).
    pub floor_guard: FloorGuard,
}

/// G, the hand-over guard (N-64; the G development plan,
/// code/target-percd/out/g-dev-plan.md P.5, sha256 c2cb6d9c…, frozen and
/// approved 2026-12-04, read where P.5 is silent by its Amendment 3,
/// code/target-percd/out/g-dev-plan-amendment-3.md, sha256 6082b1a9…, R1-R8,
/// approved by the engineering review 2026-12-04): while the resident has vanished
/// in the room, another person does not take her identity by the hand-over
/// or the only-confirmed rule, and her state is held while another person is
/// near her last place (G0). G1 is G0 and the floor proxy: another person's
/// floor posture beside where she vanished is a sighting of her. Off: the
/// identity rules as before it, and every frame as without G.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum FloorGuard {
    Off,
    G0,
    G1,
}

impl FloorGuard {
    pub fn on(&self) -> bool {
        *self != FloorGuard::Off
    }
}

/// G.2 (a): a track first placed farther than this from the resident is not
/// a split of her, m [D: the G plan's P.5: past the 0.15-0.77 m at which a
/// split second figure lay in E2-C's dumps (`COMPANION_RULE`'s note)].
pub const G_APART_M: f32 = 0.8;
/// G.2 (b): a track first placed this close to a room exit, m [D: the G
/// plan's P.5].
pub const G_DOOR_M: f32 = 1.0;
/// G.2 (b): within this long after the resident's last sighting, s [D: the G
/// plan's P.5, the lab's `fall::DETECT_WINDOW_S`].
pub const G_DOOR_S: f32 = 30.0;
/// G.2 (c): a track born this soon after another person's track was last
/// seen (5 frames at 5 Hz), s, and this close to where it was, m [D: the G
/// plan's P.5].
pub const G_REBORN_S: f32 = 1.0;
pub const G_REBORN_M: f32 = 0.8;
/// G.4 and G1: another person this close to the resident's last place, m
/// [D: the G plan's P.5: its widest kneel (1.4 m) plus the room node's
/// largest p99 error placing a person on the floor on apt-1's nights
/// (0.46 m, docs/ROBOT_SENSORS.md), rounded up].
pub const G_NEAR_M: f32 = 1.9;
/// G1: the floor posture's least confidence (the bed rule's threshold).
pub const G_FLOOR_CONFIDENCE: f32 = 0.5;
/// Times are f32 seconds: a thousandth of a second absorbs their rounding
/// when G.2 (c) compares a difference of frame times with `G_REBORN_S`.
const G_TIME_ROUNDING_S: f32 = 1e-3;

/// The states G counts as on the floor: LyingOnFloor and SittingOnFloor (the
/// states a Fall comes from) and Kneeling, at floor level too (as A1's
/// `HoldAllowance` has them; Amendment 3, R4).
fn floor_state(s: PersonState) -> bool {
    matches!(s, PersonState::LyingOnFloor | PersonState::SittingOnFloor | PersonState::Kneeling)
}

/// What G did on the last frame (`Perceiver::floor_guard_acts`; read-only,
/// the G plan's P.3, the frames where G acted). All false with G off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct FloorGuardActs {
    /// G.3 kept another person out of the hand-over rule's candidates within
    /// its radius, or out of the only-confirmed rule's (with G*'s oracle,
    /// lab-oracle, G.3 or the oracle; the oracle's keeping a track from the
    /// bed rule is not counted).
    pub refused: bool,
    /// G.4 held the state on a frame the hold without G would not have.
    pub held: bool,
    /// G1's floor proxy gave the state filter its sighting.
    pub proxy: bool,
}

/// What G keeps of one track (`GuardState`).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
struct GuardTrack {
    id: u32,
    /// When its first placement was taken (the frame the tracker set its
    /// `first_position`); None until then.
    placed_t: Option<f32>,
    /// G.2 (a): its first placement lay farther than `G_APART_M` from the
    /// resident's placement on that frame (false when she was not reported
    /// placed on her own track then); None until it is placed.
    apart: Option<bool>,
    /// G.2 (a): the frames it was reported on while she was reported on her
    /// own track.
    with_her: u32,
    /// Another person (G.2), from the frame it became one to its end.
    other: bool,
    /// G1: when its run of floor postures began. The run is over the frames
    /// it is detected on: one in another posture ends it, a frame it is not
    /// detected on does not.
    floor_since: Option<f32>,
}

/// What G keeps (`FloorGuard`): each track the tracker holds, and what it did
/// on the last frame. Empty with G off.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
struct GuardState {
    tracks: Vec<GuardTrack>,
    acts: FloorGuardActs,
}

/// G*'s truth oracle (N-64; ruling d291bba0 on the G
/// design brief, code/target-percd/out/g-design-brief-cycle3-draft-1-ruling.txt,
/// item 2): the lab's feasibility bound on the G plan's bars, never a
/// candidate and never shipped. The lab gives it each track by its birth,
/// classed by the truth (vigil-perception-lab `g::oracle_of`), before the
/// first frame (`Perceiver::set_birth_oracle`). A `barred` track never takes
/// her identity, by the bed rule, the hand-over or the only-confirmed rule,
/// on any frame; G.3 never keeps a `free` track from it, which then takes it
/// by those rules as without G. Behind the feature `lab-oracle`, off by
/// default (only vigil-perception-lab turns it on), and empty until the lab
/// sets it.
///
/// The figure oracle (N-64; the ruling on G*'s replay,
/// code/target-percd/out/g-star-ruling.txt, item 3, and the ruling on its
/// design, code/target-percd/out/g-figure-oracle-ruling.txt) is the same
/// oracle set anew before every frame (vigil-perception-lab
/// `g::figure_oracle`): `free` the tracks on her by truth on that frame,
/// `barred` every other, and `release` those on the carer. A track in
/// `release` that holds her identity loses it before the rules run on that
/// frame, which then give it as above. G*'s `release` is empty.
#[cfg(feature = "lab-oracle")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BirthOracle {
    /// The tracks born carer-born or ambiguous (the G plan's A4.4 classes);
    /// under the figure oracle, the tracks not on her on this frame.
    pub barred: Vec<u32>,
    /// The tracks born resident-born and unambiguous; under the figure
    /// oracle, the tracks on her on this frame.
    pub free: Vec<u32>,
    /// The figure oracle's: the tracks on the carer on this frame, each of
    /// which loses her identity if it holds it. Empty for G*.
    pub release: Vec<u32>,
}

/// Which identity rule left the resident's identity where it is on the last
/// frame (`Perceiver::identity_rule`; read-only, the G development plan's
/// P.3): `Kept`, the track that held it on the frame before and is reported
/// now; `Bed`, `HandOver` or `OnlyConfirmed`, the rule that gave it to
/// another track on this frame; `None`, no reported track holds it (also
/// after B3 drops it; the G plan's Amendment 3, R8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum IdentityRule {
    Kept,
    Bed,
    HandOver,
    OnlyConfirmed,
    #[default]
    None,
}

/// A1, the hold allowance (the C2 development plan's candidate,
/// code/target-percd/out/c2-dev-plan.md P.5, read by its note 2, N2.3;
/// development only, off in every shipped configuration). When the gone rule
/// fires after the perceiver held the resident's state on at least one frame
/// since her last sighting (`Perceiver::holding`), and within `within_s` of
/// that sighting, it compares her last position with the state filter's
/// `bathroom_door_m` + `extra_m` instead of `bathroom_door_m`
/// (`StateFilter::update_with_gone_reach`). A resident last placed just
/// beyond the door's reach is held as one who is still in the room (the hold
/// needs her farther than `bathroom_door_m` from the door), and the hold
/// then runs out into OutOfView: with the allowance it runs out into
/// InBathroom. Only the distance changes: the gone rule fires on the frame it
/// fires without it, and the stay starts there (`StateFilter::update`'s gone
/// rule; the care engine's bathroom timer from its confirmation of that
/// state, vigil-care `Engine::confirm`). Never for a resident last seen in a
/// floor state (LyingOnFloor, SittingOnFloor, the states a Fall comes from,
/// or Kneeling, at floor level too): the diagnosis behind A1 is a walking
/// resident's, and after the floor hold the gone rule is as without A1 (the
/// plan's note 4, N4.5). Off with a negative `extra_m`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoldAllowance {
    pub extra_m: f32,
    pub within_s: f32,
}

impl HoldAllowance {
    pub const OFF: HoldAllowance = HoldAllowance { extra_m: -1.0, within_s: 0.0 };

    pub fn on(&self) -> bool {
        self.extra_m >= 0.0
    }
}

impl IdentityConfig {
    /// v1's identity rules: none of the v2 rules.
    pub const OFF: IdentityConfig = IdentityConfig {
        hold_s: 0.0,
        handover_px: 0.0,
        door_staff_m: -1.0,
        return_bathroom_m: -1.0,
        return_exit_m: -1.0,
        companion: CompanionRule::OFF,
        hold_allowance: HoldAllowance::OFF,
        joint_frames: 0,
        stay_drops_identity: false,
        floor_guard: FloorGuard::Off,
    };
}

/// The derived form, but the companion rule, the C2 development rules (A1,
/// B1, B3) and G each only when it is on. Off, the identity rules are the
/// ones before them, and a configuration reads as it did then: the published
/// scores' frozen configuration (docs/results/perception_v2.md) stays
/// `PerceptionConfig::default()`'s Debug form (scores_note.rs).
impl std::fmt::Debug for IdentityConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let IdentityConfig { hold_s, handover_px, door_staff_m, return_bathroom_m, return_exit_m, companion, hold_allowance, joint_frames, stay_drops_identity, floor_guard } = self;
        let mut d = f.debug_struct("IdentityConfig");
        d.field("hold_s", hold_s)
            .field("handover_px", handover_px)
            .field("door_staff_m", door_staff_m)
            .field("return_bathroom_m", return_bathroom_m)
            .field("return_exit_m", return_exit_m);
        if companion.on() {
            d.field("companion", companion);
        }
        if hold_allowance.on() {
            d.field("hold_allowance", hold_allowance);
        }
        if *joint_frames > 0 {
            d.field("joint_frames", joint_frames);
        }
        if *stay_drops_identity {
            d.field("stay_drops_identity", stay_drops_identity);
        }
        if floor_guard.on() {
            d.field("floor_guard", floor_guard);
        }
        d.finish()
    }
}

/// The companion rule (N-50; PERCEPTION-D's development, not yet evaluated):
/// while the state is InBathroom, a companion at the bathroom door is the
/// companion, whatever track the tracker puts them on, and the resident is
/// the one who comes out clear of them.
/// - **Born beside an arriving companion.** A track first placed within
///   `clear_m` of another confirmed track seen on the same frame, that one
///   not standing at its place, is the companion's (a second figure of their
///   body as they arrive, or someone coming out right beside them): it may
///   not take the identity by the return rule's first placement. Not one
///   first placed inside the bathroom door zone: it came out of the door. A
///   companion standing at their place is placed well, and their second
///   figures fall within `place_m` of it (the next rule).
/// - **The companion's places.** Where a confirmed track has stood (its
///   positions over `dwell_s` all within `still_m` of their mean) is a
///   companion's place for the rest of the stay. A figure within `place_m`
///   of a place is the companion's, and no figure there takes the identity.
/// - **Clear of the companion.** A track born beside a companion, or one that
///   stood at a companion's place, takes the identity once it is `clear_m`
///   from every place another figure stands at and from every other figure
///   seen, while another figure stands at a place (two people seen apart:
///   the companion stayed, so the other came out), if within the last
///   `recent_s` it was within the return rule's reach of the bathroom door,
///   on `clear_frames` frames on end. Its sighting then ends the stay at
///   once, as one at the door does under the bathroom-return rule
///   (`state::Sighting::from_door`).
/// Off with a negative `clear_m`; it needs the return rule on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompanionRule {
    pub clear_m: f32,
    pub place_m: f32,
    pub dwell_s: f32,
    pub still_m: f32,
    pub recent_s: f32,
    pub clear_frames: u32,
}

impl CompanionRule {
    pub const OFF: CompanionRule = CompanionRule { clear_m: -1.0, place_m: 0.0, dwell_s: 0.0, still_m: 0.0, recent_s: 0.0, clear_frames: 0 };

    pub fn on(&self) -> bool {
        self.clear_m >= 0.0
    }
}

/// What the companion rule keeps during one stay (`CompanionRule`).
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
struct CompanionState {
    /// Tracks first placed beside another confirmed track.
    beside: Vec<u32>,
    /// Tracks that stood at a place.
    placed: Vec<u32>,
    /// The companion's places.
    places: Vec<[f32; 2]>,
    /// Each track's detected positions over the window, (track, t, position).
    trail: Vec<(u32, f32, [f32; 2])>,
    /// Frames on end each track has been clear of the companion (`companion_clear`).
    clear: Vec<(u32, u32)>,
}

impl CompanionState {
    /// Whether track `o` stands settled at a companion's place: it stood at a
    /// place (`placed`) and is now within `place_m` of one. The companion
    /// rule's bookkeeping (`Perceiver::companion_update`) and its place claims
    /// (`Perceiver::place_claims`) both read this one test.
    fn settled(&self, o: &track::Track, place_m: f32) -> bool {
        self.placed.contains(&o.id) && o.position.is_some_and(|p| self.places.iter().any(|pl| (p[0] - pl[0]).hypot(p[1] - pl[1]) <= place_m))
    }
}

impl Default for IdentityConfig {
    /// Chosen on the v2 validation episodes (docs/results/perception_v2_validation_round1.md):
    /// state hold 5 s with hand-over within 64 px lowered the cost from 21 to 19 with the
    /// highest state agreement of the cost-19 changes (0.833); 10 s scored the same, so the
    /// shorter hold is kept; door staff raised the cost (22 at 0.8 m, 32 at 1.2 m) and stays off.
    ///
    /// The identity rules assume one resident per room (the camera's room is
    /// one resident's apartment): every figure that is not the resident is
    /// staff. Two residents in one room are not supported.
    fn default() -> Self {
        IdentityConfig {
            hold_s: 5.0,
            handover_px: 64.0,
            door_staff_m: -1.0,
            // Off: P0 is HEAD's; N-44's fix (`n44_fix`) turns it on.
            return_bathroom_m: -1.0,
            return_exit_m: -1.0,
            companion: CompanionRule::OFF,
            hold_allowance: HoldAllowance::OFF,
            joint_frames: 0,
            stay_drops_identity: false,
            floor_guard: FloorGuard::Off,
        }
    }
}

/// The walking aid as one object over time (v2; off by default until chosen
/// on validation). Without it each frame takes the largest walker region, so
/// the aid's position hops when the robot hides it or another blob is read as
/// a walker.
#[derive(Clone, Copy, PartialEq)]
pub struct WalkerConfig {
    /// Take the walker region nearest the tracked aid if within this much of
    /// it on the floor, m (negative: off, the largest region every frame).
    pub continuity_m: f32,
    /// Hold the last confident estimate (its bound within
    /// `WALKER_HOLD_BOUND_M`) while nothing could have moved the aid: released
    /// as soon as the robot comes within `robot_hides_aid_m()` of it or a person
    /// within `WITH_AID_M` (robotsens-21; it replaces v2's hold of the aid
    /// where it was while the robot hid it, which kept a stale place after the
    /// robot had moved it).
    pub hold: bool,
    /// Which of the walker's estimates to report (`WalkerEstimator`).
    pub estimator: WalkerEstimator,
    /// Fit the tracked walker's region by the warm start from its last fit
    /// where its conditions hold (`walker::fit_with`), as pre-registered in
    /// docs/results/perception_walker_warmstart_preregistration.md (581c42b0).
    /// Off by default until that evaluation passes: off, every region gets the
    /// full search every frame, as before.
    pub warm_start: bool,
    /// With the warm start off, reuse the previous frame's full-search fit for
    /// a region that is the same cell for cell, cells in the same order
    /// (`walker::fit` is a function of the region and the perceiver's fixed
    /// calibration, walker model and visibility alone): the same output,
    /// without the search.
    pub fit_memo: bool,
    /// Join the pieces the ground-contact rule leaves apart when one walker
    /// pose explains them all (`walker::join_pieces`). Off: `walker::join`,
    /// the ground contacts alone, as before.
    pub join_by_fit: bool,
    /// With `hold`: a seated person (in bed, on its edge, in a chair) within
    /// `WITH_AID_M` of the held aid does not release it, but grows its bound
    /// by this, m/s, the fastest they could slide it from where they sit
    /// (walker::Hold::update_seated). Negative: off, anyone near releases it.
    /// An installation that turns it on uses `SEATED_HOLD_M_S`.
    pub hold_seated_m_s: f32,
    /// A known aid place's row (its correction and bound) only for a walker
    /// at rest (D-30's rule 2, candidate K1; audit N-66): the tracked walker's
    /// last `state::CONFIRM_FRAMES` frames before this one each placed it, and
    /// none of those places lies farther from this frame's than
    /// `SEATED_HOLD_M_S` times the time since the first of them
    /// (`walker_at_rest`; 0.2 m over 1.0 s at 5 Hz). A walker not at rest is
    /// placed as by no place's row: the fit's bound, or the elsewhere bound
    /// (under a gate, its fragment bound), widened by `covering_bounds` as
    /// before. Off (the default): a row applies as before, moving or not.
    pub place_rows_at_rest: bool,
}

/// The derived form, but the join by fit, the seated hold and the rows at
/// rest only when on (`join_by_fit` true, `hold_seated_m_s` not negative,
/// `place_rows_at_rest` true). Off, the walker rules are the ones before
/// them, and a configuration reads as it did then: the published scores'
/// frozen configuration (docs/results/perception_v2.md) stays
/// `PerceptionConfig::default()`'s Debug form (scores_note.rs).
impl std::fmt::Debug for WalkerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let WalkerConfig { continuity_m, hold, estimator, warm_start, fit_memo, join_by_fit, hold_seated_m_s, place_rows_at_rest } = self;
        let mut d = f.debug_struct("WalkerConfig");
        d.field("continuity_m", continuity_m)
            .field("hold", hold)
            .field("estimator", estimator)
            .field("warm_start", warm_start)
            .field("fit_memo", fit_memo);
        if *join_by_fit {
            d.field("join_by_fit", join_by_fit);
        }
        if *hold_seated_m_s >= 0.0 {
            d.field("hold_seated_m_s", hold_seated_m_s);
        }
        if *place_rows_at_rest {
            d.field("place_rows_at_rest", place_rows_at_rest);
        }
        d.finish()
    }
}

/// The walker's position estimates (vigil_perception::walker): the
/// reference walker's frame fitted to its region (its bound: the fit's
/// spread), and the region's centroid on the frame's mid plane (its bound:
/// the installation's calibration at that place, `RoomContext::corrected_aid`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkerEstimator {
    /// The one with the smaller bound.
    Auto,
    /// Only the fit, or only the centroid: for measuring each.
    Fit,
    Centroid,
}

/// Which of the two estimates placed a walker region (`WalkerEstimator`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkerSource {
    Fit,
    Centroid,
}

/// A walker region's position estimate: which estimate, where, and its bound
/// (`Perceiver::walker_estimate`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkerEstimate {
    pub source: WalkerSource,
    pub position: [f32; 2],
    pub bound_m: Option<f32>,
}

impl WalkerConfig {
    pub const OFF: WalkerConfig = WalkerConfig {
        continuity_m: -1.0,
        hold: false,
        estimator: WalkerEstimator::Auto,
        warm_start: false,
        fit_memo: true,
        join_by_fit: false,
        hold_seated_m_s: -1.0,
        place_rows_at_rest: false,
    };
}

/// An estimate this sure (its bound, m) is held while nothing near could
/// move the aid [D: the fit's spread is 0.02–0.10 m at the wardrobe parking
/// and 0.50–0.54 m at the bedside, wing-r19c and wing-45b6af6].
pub const WALKER_HOLD_BOUND_M: f32 = 0.15;

/// How fast a seated person may have slid the held walker, m/s: the value
/// of `WalkerConfig::hold_seated_m_s` where the seated hold is on [D: 0.2,
/// the largest of a dev bracket (0.2, 0.35 and 0.5 m/s; D-30, the gated table
/// on the scripted nights with seeds 20011 and 30011) that leaves every
/// bedside sit-up with the walker at the bedside place free of a false
/// AidOutOfReach and every frame at rest within its stated bound. At 0.35
/// m/s one of the four sit-ups alerts (0.50 m ± 0.55 m), at 0.5 m/s all
/// four (0.46–0.50 m ± 0.63–0.73 m). It equals the simulator's own slide speed (vigil-wing
/// `SEATED_SLIDE_M_S`), so the dev nights cannot show that a resident slides
/// it no faster. A bound from reach instead was ruled out: seated on the bed
/// edge a resident is about 0.37 m from `standing_at_bed`, and a walker they
/// slid lies within their grip reach plus its half depth (0.30 m) of them,
/// so up to 0.37 m + reach + 0.30 m from that point, within the care rule's
/// 1.0 m only for a reach of 0.33 m or less; grip reach from the back is
/// 600 mm at the 2.5th percentile of older women and 748 mm at the 97.5th of
/// older men (AIST Anthropometric Database 1991–92, item C3, older adults,
/// 45 men and 45 women)].
pub const SEATED_HOLD_M_S: f32 = 0.2;

/// Whether the tracked walker is at rest at `t`, its raw estimate now at
/// `now` (`WalkerConfig::place_rows_at_rest`, D-30's rule 2, K1): `window`
/// holds the track's frames before this one, oldest first, each frame's
/// time and the raw estimate (the centroid on `WALKER_Z_M`, before any
/// place's correction) of the region chosen then, None where none was.
/// At rest when the last `state::CONFIRM_FRAMES` of them (1.0 s at 5 Hz: the
/// state filter's window, no new constant) each placed the walker and none
/// lies farther from `now` than `SEATED_HOLD_M_S` (the seated hold's speed,
/// 0.2 m/s) times the time from the first of them to `t`.
pub fn walker_at_rest(window: &[(f32, Option<[f32; 2]>)], t: f32, now: [f32; 2]) -> bool {
    let Some(first) = window.len().checked_sub(state::CONFIRM_FRAMES as usize) else {
        return false;
    };
    let last = &window[first..];
    let reach = SEATED_HOLD_M_S * (t - last[0].0);
    last.iter().all(|(_, p)| p.is_some_and(|p| (p[0] - now[0]).hypot(p[1] - now[1]) <= reach))
}

/// Height of the plane the centroid estimate puts the walker on, m [D: v1's
/// walker estimate, kept as the low-confidence estimate with its measured
/// error at each place (robotsens-21; the engineering review's decision (a))].
pub const WALKER_Z_M: f64 = 0.45;

/// The frame's walking aid among its walker objects (largest first): within
/// `continuity_m` of the tracked aid at `track`, the largest such region,
/// else the largest of all (which restarts the track); with a negative
/// `continuity_m`, always the largest. The largest, not the nearest: pieces of
/// one walker that the join left apart are not told apart by which lies
/// nearer the track (in the 45b6af6 apt-5 and apt-7 windows the track moved to
/// a 4-cell piece 0.65 m off when the 7-cell one dropped for a frame, and
/// stayed on it).
pub fn choose_walker(objects: &[PerceivedObject], track: Option<[f32; 2]>, continuity_m: f32) -> Option<PerceivedObject> {
    let largest = objects.first().cloned();
    if continuity_m < 0.0 {
        return largest;
    }
    let dist = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    track
        .and_then(|p| objects.iter().find(|o| o.position.is_some_and(|q| dist(p, q) <= continuity_m)).cloned())
        .or(largest)
}

/// A frame's walker objects with bounds that cover one another: when the
/// network marked more than one walker region that the join left apart (one
/// walker in pieces, or two things), any one of them may be the aid, so each
/// states at least its distance to every other's estimate plus that one's
/// bound. A bound not stated counts as `elsewhere` (the installation's bound
/// away from its places), or 0 without one. One object: as it is.
/// (The 45b6af6 apt-5 and apt-7 windows with the walker moved 0.6 m from the
/// bedside: a 4-cell piece of it lay 0.65 m off, at the bedside place, and
/// stated the place's 0.40 m.)
pub fn covering_bounds(objects: Vec<PerceivedObject>, elsewhere: Option<f32>) -> Vec<PerceivedObject> {
    if objects.len() < 2 {
        return objects;
    }
    let bound = |o: &PerceivedObject| o.position_error_m.or(elsewhere).unwrap_or(0.0);
    objects
        .iter()
        .map(|o| {
            let Some(p) = o.position else { return o.clone() };
            let reach = objects
                .iter()
                .filter(|q| !std::ptr::eq(*q, o))
                .filter_map(|q| q.position.map(|r| (p[0] - r[0]).hypot(p[1] - r[1]) + bound(q)))
                .fold(bound(o), f32::max);
            PerceivedObject { position_error_m: Some(reach), ..o.clone() }
        })
        .collect()
}

/// The robot this close to a held aid's place could be touching the aid, m:
/// beyond it the robot cannot have moved it, so the hold stands. The robot no
/// longer tows the walker (walker delivery was descoped on 2026-11-15), so
/// touching is the only way it could move one. Its outermost part is the
/// bumper band (vigil-hw `RobotDesign::DEFAULT.bumper_radius`, 0.24 m), and
/// the walker's farthest point from its centre is a footprint corner
/// (`walkers::WALKER`, 0.60 × 0.55 m: half diagonal 0.407 m). A held place lies
/// within `WALKER_HOLD_BOUND_M` (0.15 m) of the walker's centre. So
/// 0.24 + 0.407 + 0.15 = 0.797 m, computed here from those constants
/// (`the_robot_reach_is_the_bumper_the_walker_corner_and_the_hold_bound`).
/// The robot's position as the room node sees it is taken as exact: its
/// error is unmeasured. (It was `ROBOT_HIDES_AID_M`, 0.8 m: the robot's
/// radius, the aid's half length and the hitch clearance, from when the
/// robot towed the walker.)
pub fn robot_hides_aid_m() -> f32 {
    let w = vigil_hw::walkers::WALKER;
    let corner = (w.len_m / 2.0).hypot(w.wid_m / 2.0);
    (vigil_hw::RobotDesign::DEFAULT.bumper_radius + corner) as f32 + WALKER_HOLD_BOUND_M
}

/// Every post-processing choice of the perceiver. The default is the shipped
/// configuration, Part E5's R+P (`Default`, `placement_fix`); Part E3's cell
/// is `n44_fix_with(H, F7_RETURN_BATHROOM_M)`; P0, the v2 validation
/// episodes' choice with the floor-exit rules, is `p0`.
#[derive(Clone, Copy, PartialEq)]
pub struct PerceptionConfig {
    pub decode: decode::DecodeConfig,
    pub gate_px: f32,
    /// Floor-plan tracking gate, m (infinite: off).
    pub gate_m: f32,
    pub state: state::StateConfig,
    pub with_aid_m: f32,
    /// Walker box within this many pixels of a person's box: with the aid (negative: off).
    pub aid_adjacent_px: f32,
    /// Hold "with the aid" through missed walker detections, s (0: off).
    pub aid_hold_s: f32,
    pub walker: WalkerConfig,
    pub placement: Placement,
    /// The placement check (N-64's candidate P, shipped by Part E5 at
    /// `JOINT_CHECK_M`; `Perceiver::check_placements`), m (infinite: off, as
    /// in P0 and Part E3's cell). An upright person placed by a joint (`PlacedBy::Joint`),
    /// with at least three sure joints of known height, whose placement lies
    /// more than this from those joints' median floor point is placed by the
    /// lowest of them within this of the median. A region grown over another
    /// person's limbs can hold that person's joint. E5 registers 1.0 m, set
    /// from E2-C's single-person joint placements (their distance to that
    /// median: p99.9 0.61 m, maximum 0.67 m).
    pub joint_check_m: f32,
    pub identity: IdentityConfig,
}

/// The derived form, but `joint_check_m` only when it is set (finite, as
/// `Perceiver::check_placements` runs it). Off, the placement is the one
/// before the check, and a configuration reads as it did then: the published
/// scores' frozen configuration (docs/results/perception_v2.md) stays
/// `PerceptionConfig::default()`'s Debug form (scores_note.rs).
impl std::fmt::Debug for PerceptionConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let PerceptionConfig { decode, gate_px, gate_m, state, with_aid_m, aid_adjacent_px, aid_hold_s, walker, placement, joint_check_m, identity } = self;
        let mut d = f.debug_struct("PerceptionConfig");
        d.field("decode", decode)
            .field("gate_px", gate_px)
            .field("gate_m", gate_m)
            .field("state", state)
            .field("with_aid_m", with_aid_m)
            .field("aid_adjacent_px", aid_adjacent_px)
            .field("aid_hold_s", aid_hold_s)
            .field("walker", walker)
            .field("placement", placement);
        if joint_check_m.is_finite() {
            d.field("joint_check_m", joint_check_m);
        }
        d.field("identity", identity).finish()
    }
}

/// The shipped configuration: Part E5's R+P (`placement_fix(H)`), Part E3's
/// cell with the placement check at `JOINT_CHECK_M`, which passed every bar
/// of Part E5 on its four fresh sets with M1, scored once at 462e74fe
/// (docs/results/perception_part_e5_result_record.md; E5.4 ships it).
/// Before it was Part E3's cell (`n44_fix_with(H, F7_RETURN_BATHROOM_M)`,
/// E3.4), and before that P0 (`PerceptionConfig::p0`).
impl Default for PerceptionConfig {
    fn default() -> Self {
        let Some(h) = POPULATION_STATURE_M else { panic!("H (POPULATION_STATURE_M) is pinned by Part E's Amendment 2") };
        placement_fix(h)
    }
}

impl PerceptionConfig {
    /// P0: the post-processing chosen on the v2 validation episodes
    /// (docs/results/perception_v2.md) with the floor-exit rules added after
    /// it (`StateConfig::floor_exit`, dc0778b), shipped until Part E3's cell.
    /// It is the
    /// P0 that Part E, Part E2 and Part E3 register and score against, and the
    /// base N-44's fix changes (`n44_fix`).
    pub fn p0() -> Self {
        PerceptionConfig {
            decode: decode::DecodeConfig::default(),
            gate_px: track::GATE_PX,
            gate_m: track::GATE_M,
            state: state::StateConfig::default(),
            with_aid_m: WITH_AID_M,
            aid_adjacent_px: AID_ADJACENT_PX,
            aid_hold_s: AID_HOLD_S,
            // v2 validation (round 5 of the box-room rehearsal): TorsoPlane lowered the cost from 13 to 12.
            placement: Placement::TorsoPlane,
            joint_check_m: f32::INFINITY,
            identity: IdentityConfig::default(),
            // Chosen on v2 validation (round 4 of the box-room rehearsal): cost 15 -> 13.
            walker: WalkerConfig {
                continuity_m: 0.8,
                hold: true,
                estimator: WalkerEstimator::Auto,
                warm_start: false,
                fit_memo: true,
                join_by_fit: false,
                hold_seated_m_s: -1.0,
                place_rows_at_rest: false,
            },
        }
    }
}

pub struct Perceiver {
    model: Model,
    info: ModelInfo,
    calib: Calibration,
    room: RoomContext,
    cfg: PerceptionConfig,
    tracker: Tracker,
    filter: state::StateFilter,
    resident: Option<u32>,
    aid_distance_m: Option<f32>,
    aid_distance_bound_m: Option<f32>,
    /// The resident counts as walking with the aid until this time (hysteresis).
    aid_until: f32,
    /// Camera frames per second the node analyses (for the spec).
    pub rate_hz: f32,
    /// Tracks known to be staff (IdentityConfig::door_staff_m).
    staff: Vec<u32>,
    /// Where and when the resident was last seen on their own.
    resident_seen: Option<Seen>,
    /// The room's exits (room_exits), floor plan.
    exits: Vec<[f32; 2]>,
    /// The walking aid as last seen: its object and when (WalkerConfig).
    walker_track: Option<(f32, PerceivedObject)>,
    /// The reference walker's frame (vigil-hw `walkers::WALKER`), for locating it (`walker::fit`).
    walker_model: walker::WalkerModel,
    /// The room's own frame in the frame the perceiver is set up in (`set_room_frame`):
    /// the walker is located there (module `room_frame`).
    room_frame: RoomFrame,
    /// The calibration in the room's own frame, for locating the walker; the
    /// calibration itself in it (`RoomFrame::IDENTITY`).
    walker_calib: Calibration,
    /// What of a walker the camera sees past the furniture, in the room's own frame.
    walker_vis: walker::Visibility,
    /// The last confident walker estimate, held while nothing near could move it (`WalkerConfig::hold`).
    walker_hold: walker::Hold,
    /// The walker track's last fit, for the warm start (`WalkerConfig::warm_start`).
    walker_last: Option<walker::LastFit>,
    /// This frame's fits with the warm start on: each joined region, its fit and the path it took.
    walker_fits: Vec<(Region, walker::WalkerFit, walker::FitPath)>,
    /// How many fits took each path since the perceiver started (`walker::FitPath::ALL` order).
    walker_paths: [u32; 7],
    /// The previous frame's full-search fits by region cells (`WalkerConfig::fit_memo`).
    walker_memo: Vec<(Vec<usize>, Option<walker::WalkerFit>)>,
    /// Fits the memo answered, and full searches it could not spare.
    walker_memo_counts: (u32, u32),
    /// The previous frame's `walker::join_pieces` decisions by the two pieces' cells (`WalkerConfig::join_by_fit`).
    walker_join_memo: Vec<(Vec<usize>, Vec<usize>, bool)>,
    /// This frame's joined walker regions (`walker::join`).
    walker_joined: usize,
    /// How each person of the last frame was placed, in its `people` order.
    placed_by: Vec<PlacedBy>,
    /// The companion rule's state during the current stay (`CompanionRule`).
    companion: CompanionState,
    /// A1 (`IdentityConfig::hold_allowance`): the state was held
    /// (`holding`) on at least one frame since the resident's last sighting.
    held_since_seen: bool,
    /// B1 (`IdentityConfig::joint_frames`): each track seen on the last
    /// frame and its frames on end placed by a joint with at least three
    /// sure joints of known height. Empty with the rule off.
    joint_runs: Vec<(u32, u32)>,
    /// The rule that left the identity where it is on the last frame (`identity_rule`).
    identity_rule: IdentityRule,
    /// G's state (`IdentityConfig::floor_guard`). Empty with G off.
    guard: GuardState,
    /// The walker track's last `state::CONFIRM_FRAMES` frames, oldest first:
    /// each frame's time and the raw estimate of the region chosen then (None:
    /// no region, or one with no centroid on the floor), for
    /// `walker_at_rest` (`WalkerConfig::place_rows_at_rest`). Empty with it off.
    walker_rest: Vec<(f32, Option<[f32; 2]>)>,
    /// G*'s truth oracle (`BirthOracle`, lab-oracle only): empty unless the lab sets it.
    #[cfg(feature = "lab-oracle")]
    oracle: BirthOracle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
struct Seen {
    t: f32,
    centroid_px: [f32; 2],
    position: Option<[f32; 2]>,
}

/// What of a `Perceiver` changes as it runs, for the simulator's checkpoint
/// (vigil-wing, behind `sim-checkpoint`; never in a shipped build). The rest
/// (the network, its info, the calibration, the room, the configuration, the
/// walker's model and visibility) is what the perceiver was built with, so a
/// resumed run builds it again and imports only this.
#[cfg(feature = "sim-checkpoint")]
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct PerceiverState {
    tracker: Tracker,
    filter: state::StateFilter,
    resident: Option<u32>,
    aid_distance_m: Option<f32>,
    aid_distance_bound_m: Option<f32>,
    aid_until: f32,
    rate_hz: f32,
    staff: Vec<u32>,
    resident_seen: Option<Seen>,
    exits: Vec<[f32; 2]>,
    walker_track: Option<(f32, PerceivedObject)>,
    walker_hold: walker::Hold,
    walker_last: Option<walker::LastFit>,
    walker_fits: Vec<(Region, walker::WalkerFit, walker::FitPath)>,
    walker_paths: [u32; 7],
    walker_memo: Vec<(Vec<usize>, Option<walker::WalkerFit>)>,
    walker_memo_counts: (u32, u32),
    #[serde(default)]
    walker_join_memo: Vec<(Vec<usize>, Vec<usize>, bool)>,
    walker_joined: usize,
    placed_by: Vec<PlacedBy>,
    companion: CompanionState,
    #[serde(default)]
    held_since_seen: bool,
    #[serde(default)]
    joint_runs: Vec<(u32, u32)>,
    #[serde(default)]
    identity_rule: IdentityRule,
    #[serde(default)]
    guard: GuardState,
    /// Empty with `WalkerConfig::place_rows_at_rest` off. Always written, as
    /// every field is: the checkpoint's encoding (postcard, vigil-nodes
    /// `checkpoint`) is positional, so a field left out would shift the rest.
    #[serde(default)]
    walker_rest: Vec<(f32, Option<[f32; 2]>)>,
}

#[cfg(feature = "sim-checkpoint")]
impl Perceiver {
    /// The perceiver's running state (`PerceiverState`). Every field is named,
    /// so a field added to `Perceiver` does not compile until it is classified
    /// here as running state or as what it was built with.
    pub fn export_state(&self) -> PerceiverState {
        let Perceiver {
            model: _,
            info: _,
            calib: _,
            room: _,
            cfg: _,
            tracker,
            filter,
            resident,
            aid_distance_m,
            aid_distance_bound_m,
            aid_until,
            rate_hz,
            staff,
            resident_seen,
            exits,
            walker_track,
            walker_model: _,
            room_frame: _,
            walker_calib: _,
            walker_vis: _,
            walker_hold,
            walker_last,
            walker_fits,
            walker_paths,
            walker_memo,
            walker_memo_counts,
            walker_join_memo,
            walker_joined,
            placed_by,
            companion,
            held_since_seen,
            joint_runs,
            identity_rule,
            guard,
            walker_rest,
            // G*'s oracle is the lab's, set before the first frame: never checkpointed.
            #[cfg(feature = "lab-oracle")]
            oracle: _,
        } = self;
        PerceiverState {
            tracker: tracker.clone(),
            filter: filter.clone(),
            resident: *resident,
            aid_distance_m: *aid_distance_m,
            aid_distance_bound_m: *aid_distance_bound_m,
            aid_until: *aid_until,
            rate_hz: *rate_hz,
            staff: staff.clone(),
            resident_seen: *resident_seen,
            exits: exits.clone(),
            walker_track: walker_track.clone(),
            walker_hold: walker_hold.clone(),
            walker_last: *walker_last,
            walker_fits: walker_fits.clone(),
            walker_paths: *walker_paths,
            walker_memo: walker_memo.clone(),
            walker_memo_counts: *walker_memo_counts,
            walker_join_memo: walker_join_memo.clone(),
            walker_joined: *walker_joined,
            placed_by: placed_by.clone(),
            companion: companion.clone(),
            held_since_seen: *held_since_seen,
            joint_runs: joint_runs.clone(),
            identity_rule: *identity_rule,
            guard: guard.clone(),
            walker_rest: walker_rest.clone(),
        }
    }

    /// Continue from `s`, exported from a perceiver built as this one was.
    pub fn import_state(&mut self, s: PerceiverState) {
        let PerceiverState {
            tracker,
            filter,
            resident,
            aid_distance_m,
            aid_distance_bound_m,
            aid_until,
            rate_hz,
            staff,
            resident_seen,
            exits,
            walker_track,
            walker_hold,
            walker_last,
            walker_fits,
            walker_paths,
            walker_memo,
            walker_memo_counts,
            walker_join_memo,
            walker_joined,
            placed_by,
            companion,
            held_since_seen,
            joint_runs,
            identity_rule,
            guard,
            walker_rest,
        } = s;
        self.tracker = tracker;
        self.filter = filter;
        self.resident = resident;
        self.aid_distance_m = aid_distance_m;
        self.aid_distance_bound_m = aid_distance_bound_m;
        self.aid_until = aid_until;
        self.rate_hz = rate_hz;
        self.staff = staff;
        self.resident_seen = resident_seen;
        self.exits = exits;
        self.walker_track = walker_track;
        self.walker_hold = walker_hold;
        self.walker_last = walker_last;
        self.walker_fits = walker_fits;
        self.walker_paths = walker_paths;
        self.walker_memo = walker_memo;
        self.walker_memo_counts = walker_memo_counts;
        self.walker_join_memo = walker_join_memo;
        self.walker_joined = walker_joined;
        self.placed_by = placed_by;
        self.companion = companion;
        self.held_since_seen = held_since_seen;
        self.joint_runs = joint_runs;
        self.identity_rule = identity_rule;
        self.guard = guard;
        self.walker_rest = walker_rest;
    }
}

impl Perceiver {
    pub fn new(model: Model, info: ModelInfo, calib: Calibration, room: RoomContext) -> Self {
        Self::with_config(model, info, calib, room, PerceptionConfig::default())
    }

    pub fn with_config(
        model: Model,
        info: ModelInfo,
        calib: Calibration,
        room: RoomContext,
        cfg: PerceptionConfig,
    ) -> Self {
        let filter = state::StateFilter::with_config(room.initial_state, cfg.state);
        // What of a walker the camera sees past the fixed furniture, once (walker::Visibility).
        let walker_vis = walker::Visibility::new(&calib, &room.occluders, vigil_hw::walkers::WALKER.h_m);
        Perceiver {
            model,
            info,
            calib,
            room,
            cfg,
            tracker: Tracker::new(cfg.gate_px, cfg.gate_m),
            filter,
            resident: None,
            aid_distance_m: None,
            aid_distance_bound_m: None,
            aid_until: f32::NEG_INFINITY,
            rate_hz: 5.0,
            staff: Vec::new(),
            resident_seen: None,
            exits: Vec::new(),
            walker_track: None,
            walker_model: walker::WalkerModel::of(&vigil_hw::walkers::WALKER),
            room_frame: RoomFrame::IDENTITY,
            walker_calib: calib,
            walker_vis,
            walker_hold: walker::Hold::default(),
            walker_last: None,
            walker_fits: Vec::new(),
            walker_paths: [0; 7],
            walker_memo: Vec::new(),
            walker_memo_counts: (0, 0),
            walker_join_memo: Vec::new(),
            walker_joined: 0,
            placed_by: Vec::new(),
            companion: CompanionState::default(),
            held_since_seen: false,
            joint_runs: Vec::new(),
            identity_rule: IdentityRule::None,
            guard: GuardState::default(),
            walker_rest: Vec::new(),
            #[cfg(feature = "lab-oracle")]
            oracle: BirthOracle::default(),
        }
    }

    /// How each person of the last frame (`PerceptionFrame::people`, in
    /// order) was placed on the floor.
    pub fn placed_by(&self) -> &[PlacedBy] {
        &self.placed_by
    }

    /// The rule that left the resident's identity where it is on the last
    /// frame (`IdentityRule`). Read-only, with G on or off; the G plan's P.3
    /// classifies hand-overs by it.
    pub fn identity_rule(&self) -> IdentityRule {
        self.identity_rule
    }

    /// What G did on the last frame (`FloorGuardActs`). Read-only; all false
    /// with G off.
    pub fn floor_guard_acts(&self) -> FloorGuardActs {
        self.guard.acts
    }

    /// G*'s truth oracle (`BirthOracle`), from the next frame on; the lab sets
    /// it before the first, and the figure oracle's before every frame
    /// (lab-oracle only).
    #[cfg(feature = "lab-oracle")]
    pub fn set_birth_oracle(&mut self, oracle: BirthOracle) {
        self.oracle = oracle;
    }

    /// The oracle `set_birth_oracle` set; empty until then (lab-oracle only).
    #[cfg(feature = "lab-oracle")]
    pub fn birth_oracle(&self) -> &BirthOracle {
        &self.oracle
    }

    /// G*'s oracle keeps track `id` from her identity (`BirthOracle::barred`).
    /// Never without lab-oracle.
    #[cfg(feature = "lab-oracle")]
    fn oracle_bars(&self, id: u32) -> bool {
        self.oracle.barred.contains(&id)
    }

    #[cfg(not(feature = "lab-oracle"))]
    fn oracle_bars(&self, _id: u32) -> bool {
        false
    }

    /// The tracks kept from the hand-over and the only-confirmed rule on this
    /// frame: G.3's (`guard_barred`), and with G*'s oracle (lab-oracle) less
    /// its free tracks and with its barred ones on every frame.
    fn rules_barred(&self, vanished: bool) -> Vec<u32> {
        let barred = self.guard_barred(vanished);
        #[cfg(feature = "lab-oracle")]
        let barred: Vec<u32> = barred.into_iter().filter(|id| !self.oracle.free.contains(id)).chain(self.oracle.barred.iter().copied()).collect();
        barred
    }

    /// Where track `id` was first placed on the floor (`Track::first_position`:
    /// the quantity the return rule, F5/F7, tests), if it is still tracked.
    /// Read-only; Part E2's builder-commit smoke reports the return headroom
    /// from it.
    pub fn track_first_position(&self, id: u32) -> Option<[f32; 2]> {
        self.tracker.get(id).and_then(|t| t.first_position)
    }

    /// Every track the tracker holds after the last frame, reported or not
    /// (read-only, for diagnosis: the identity rules read the same tracks).
    pub fn tracks(&self) -> &[track::Track] {
        &self.tracker.tracks
    }

    /// The track taken for the resident after the last frame, if any.
    pub fn resident_track(&self) -> Option<u32> {
        self.resident
    }

    /// The regions this perceiver's join makes of a frame's walker regions
    /// (`walker::join`, as `track_walker` runs it), read-only.
    pub fn walker_regions(&self, regions: &[Region]) -> Vec<Region> {
        walker::join(regions, &self.walker_calib, &self.walker_model)
    }

    /// The walker fit's memo (`WalkerConfig::fit_memo`) for the next frame:
    /// each joined region's cells and its full-search fit (`walker_full_fit`),
    /// as a replay of cached detections has them. The fit is a function of
    /// the region and the perceiver's fixed calibration, walker model and
    /// visibility, so a region found here takes the fit the search would
    /// give; only `walker_memo_counts` tells them apart.
    pub fn prime_walker_fits(&mut self, fits: Vec<(Vec<usize>, Option<walker::WalkerFit>)>) {
        self.walker_memo = fits;
    }

    /// How many walker regions this frame's join made (`walker::join`).
    pub fn walker_joined(&self) -> usize {
        self.walker_joined
    }

    /// The full search on `r` with this perceiver's calibration, walker model
    /// and visibility (`walker::fit`), as the perceiver runs it: in the room's
    /// own frame (`set_room_frame`), as are `walker_fits`.
    pub fn walker_full_fit(&self, r: &Region) -> Option<walker::WalkerFit> {
        walker::fit(r, &self.walker_calib, &self.walker_model, &self.walker_vis)
    }

    /// The walker estimator's estimate of region `r` given its fit (`fit`;
    /// None: the fit failed), as `walker_object` places it; `single`: the
    /// frame's join made this one region only. No person is taken to touch
    /// it (a gated calibration's `PlaceGate` looks at its cells only). A
    /// region alone has no track, so it is taken at rest
    /// (`WalkerConfig::place_rows_at_rest` asks the track).
    pub fn walker_estimate(&self, r: &Region, single: bool, fit: Option<walker::WalkerFit>) -> Option<WalkerEstimate> {
        self.estimate(r, single, true, &[], || fit)
    }

    /// Region `r`'s raw estimate: its centroid on the walker plane
    /// (`WALKER_Z_M`), before any place's correction.
    fn walker_raw(&self, r: &Region) -> Option<[f32; 2]> {
        self.calib.plane_point(r.centroid_px[0] as f64, r.centroid_px[1] as f64, WALKER_Z_M)
    }

    /// (memo hits, full searches) of the walker fit since the perceiver started (`WalkerConfig::fit_memo`).
    pub fn walker_memo_counts(&self) -> (u32, u32) {
        self.walker_memo_counts
    }

    /// This frame's walker fits with the warm start on (`WalkerConfig::warm_start`):
    /// each joined region, its fit and the path it took; empty with it off.
    pub fn walker_fits(&self) -> &[(Region, walker::WalkerFit, walker::FitPath)] {
        &self.walker_fits
    }

    /// How many fits have taken each path (`walker::FitPath::ALL` order), warm start on.
    pub fn walker_fit_paths(&self) -> [(walker::FitPath, u32); 7] {
        let mut out = [(walker::FitPath::Warm, 0); 7];
        for (o, (p, n)) in out.iter_mut().zip(walker::FitPath::ALL.iter().zip(self.walker_paths)) {
            *o = (*p, n);
        }
        out
    }

    pub fn config(&self) -> &PerceptionConfig {
        &self.cfg
    }

    /// Load `model_path` (ONNX) and its sidecar info.
    pub fn load(model_path: &Path, calib: Calibration, room: RoomContext) -> Result<Self, String> {
        let model = Model::load(model_path)?;
        let info = ModelInfo::for_model(model_path)?;
        Ok(Self::new(model, info, calib, room))
    }

    pub fn spec(&self) -> PerceptionSpec {
        PerceptionSpec {
            model: self.info.name.clone(),
            input_size: [spec::INPUT_W as u32, spec::INPUT_H as u32],
            rate_hz: self.rate_hz,
            int8: self.info.int8,
            params: self.info.params,
            macs: self.info.macs,
            classes: self.model.classes().iter().map(|s| s.to_string()).collect(),
            keypoints: spec::KEYPOINTS.iter().map(|s| s.to_string()).collect(),
            runtime: "tract-onnx 0.23 (pure Rust, CPU, single thread)".into(),
            model_sha256: Some(self.info.sha256.clone()),
        }
    }

    /// The walking aid's distance to the bed-side standing point, if seen in the last frame.
    pub fn aid_distance_m(&self) -> Option<f32> {
        self.aid_distance_m
    }

    /// The error bound of `aid_distance_m`, m (the walker estimate's
    /// `position_error_m`); None when there is no distance or no bound.
    pub fn aid_distance_bound_m(&self) -> Option<f32> {
        self.aid_distance_bound_m
    }

    /// The head of the resident in `frame` (a frame this perceiver gave), on
    /// the floor plan of its calibration, when they are seen lying on the
    /// floor (`lying_head_position`).
    pub fn resident_lying_head(&self, frame: &PerceptionFrame) -> Option<[f32; 2]> {
        let resident = frame.people.iter().find(|p| p.role == Role::Resident)?;
        lying_head_position(&self.calib, resident)
    }

    /// The room's exits (see `room_exits`), for the identity rules.
    pub fn set_exits(&mut self, exits: Vec<[f32; 2]>) {
        self.exits = exits;
    }

    /// The room frame the walker is located in (`set_room_frame`).
    pub fn room_frame(&self) -> RoomFrame {
        self.room_frame
    }

    /// Where the room's own frame lies in the frame this perceiver is set up
    /// in (its calibration and room): the walker is located in the room's own
    /// frame and its place comes back out (module `room_frame`). Set before
    /// the first frame; without it the perceiver is set up in the room's own
    /// frame (`RoomFrame::IDENTITY`), where nothing is mapped.
    pub fn set_room_frame(&mut self, room_frame: RoomFrame) {
        self.room_frame = room_frame;
        self.walker_calib = room_frame.calibration_in_room(&self.calib);
        let occluders: Vec<walker::Occluder> = self.room.occluders.iter().map(|o| room_frame.occluder_in_room(o)).collect();
        self.walker_vis = walker::Visibility::new(&self.walker_calib, &occluders, vigil_hw::walkers::WALKER.h_m);
    }

    /// The room's point cloud from a frame's network outputs (v2 models; empty
    /// for v1): every visible surface cell back-projected through this
    /// installation's calibration (module `cloud`), the classes `keep` chooses.
    pub fn cloud(
        &self,
        out: &model::Outputs,
        pixels: &[u8],
        keep: impl Fn(u8) -> bool,
    ) -> Vec<cloud::CloudPoint> {
        cloud::back_project(out, &self.calib, pixels, keep)
    }

    pub fn calibration(&self) -> &Calibration {
        &self.calib
    }

    /// The return rule (`IdentityConfig::return_bathroom_m`, F5): whether track
    /// `id` may take the resident's identity, given where the resident went.
    /// While the state is InBathroom, only if it was first placed within
    /// `return_bathroom_m` of the bathroom door zone. While it is OutOfView
    /// after the resident was last seen within `return_exit_m` of a room
    /// exit (they left by it), only if it was first placed within that of a
    /// room exit. A track never placed on the floor may not then. Otherwise,
    /// and with the rule off, any track may: a resident lost from view in
    /// the room is found again as before. With B1 on
    /// (`IdentityConfig::joint_frames`), while InBathroom, only a track
    /// placed by joints on `joint_frames` frames on end (`joint_run`), and
    /// then as above.
    fn may_return(&self, id: u32) -> bool {
        let idc = self.cfg.identity;
        if idc.joint_frames > 0 && self.filter.state() == PersonState::InBathroom && self.joint_run(id) < idc.joint_frames {
            return false;
        }
        let first = || self.tracker.get(id).and_then(|t| t.first_position);
        let left_by_exit = || self.resident_seen.and_then(|s| s.position).is_some_and(|p| self.dist_to_exit(p) <= idc.return_exit_m);
        match self.filter.state() {
            PersonState::InBathroom if idc.return_bathroom_m >= 0.0 && idc.companion.on() => self.companion_may_return(id),
            PersonState::InBathroom if idc.return_bathroom_m >= 0.0 => first().is_some_and(|p| self.room.dist_to_bathroom_door(p) <= idc.return_bathroom_m),
            PersonState::OutOfView if idc.return_exit_m >= 0.0 && left_by_exit() => first().is_some_and(|p| self.dist_to_exit(p) <= idc.return_exit_m),
            _ => true,
        }
    }

    /// The return rule with the companion rule (`CompanionRule`), while
    /// InBathroom: never a figure at a companion's place; the return rule's
    /// first placement for a track not born beside a companion; and for one
    /// born beside a companion or that stood at a place, clear of the
    /// companion.
    fn companion_may_return(&self, id: u32) -> bool {
        let idc = self.cfg.identity;
        let c = idc.companion;
        let cs = &self.companion;
        let Some(tr) = self.tracker.get(id) else { return false };
        let Some(now) = tr.position else { return false };
        let d = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        if cs.places.iter().any(|p| d(now, *p) <= c.place_m) {
            return false;
        }
        if !cs.beside.contains(&id) && !cs.placed.contains(&id) {
            return tr.first_position.is_some_and(|p| self.room.dist_to_bathroom_door(p) <= idc.return_bathroom_m);
        }
        self.companion_cleared(id)
    }

    /// Whether track `id` came back by the companion rule's clear path this
    /// stay (`CompanionRule`, rule 3): born beside a companion or stood at a
    /// place, and clear of the companion on `clear_frames` frames on end. Its
    /// trail lay within the return rule's reach of the door within
    /// `recent_s`, so its sighting ends the stay as one at the door does
    /// (`state::Sighting::from_door`). Never with the rule off or outside
    /// InBathroom.
    fn companion_cleared(&self, id: u32) -> bool {
        let c = self.cfg.identity.companion;
        c.on() && self.filter.state() == PersonState::InBathroom && self.companion.clear.iter().any(|(k, n)| *k == id && *n >= c.clear_frames)
    }

    /// Whether track `id` is clear of the companion this frame
    /// (`CompanionRule`): another figure seen stands at a place, and `id` is
    /// `clear_m` from every such place and every other figure seen, and was
    /// within the return rule's reach of the bathroom door within `recent_s`.
    fn companion_clear(&self, id: u32, t: f32) -> bool {
        let idc = self.cfg.identity;
        let c = idc.companion;
        let cs = &self.companion;
        let Some(now) = self.tracker.get(id).filter(|tr| tr.misses == 0).and_then(|tr| tr.position) else { return false };
        let d = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        let others: Vec<[f32; 2]> = self.tracker.tracks.iter().filter(|o| o.id != id && o.confirmed() && o.misses == 0).filter_map(|o| o.position).collect();
        let held: Vec<[f32; 2]> = cs.places.iter().copied().filter(|p| others.iter().any(|o| d(*o, *p) <= c.place_m)).collect();
        let near_door = cs.trail.iter().any(|(k, ts, p)| *k == id && t - ts <= c.recent_s + 1e-3 && self.room.dist_to_bathroom_door(*p) <= idc.return_bathroom_m);
        !held.is_empty() && held.iter().chain(&others).all(|p| d(now, *p) >= c.clear_m) && near_door
    }

    /// One frame of the companion rule's bookkeeping (`CompanionRule`), after
    /// the tracker's update and before the identity rules: while InBathroom,
    /// the trail, the tracks born beside a confirmed track this frame, the
    /// places, and the tracks at a place; outside it, nothing is kept.
    fn companion_update(&mut self, t: f32) {
        let c = self.cfg.identity.companion;
        if !c.on() || self.filter.state() != PersonState::InBathroom {
            self.companion = CompanionState::default();
            return;
        }
        let d = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        let tracks = &self.tracker.tracks;
        let cs = &mut self.companion;
        for tr in tracks.iter().filter(|tr| tr.misses == 0) {
            if let Some(p) = tr.position {
                cs.trail.push((tr.id, t, p));
            }
        }
        let keep = c.dwell_s.max(c.recent_s);
        cs.trail.retain(|(k, ts, _)| t - ts <= keep + 1e-3 && tracks.iter().any(|tr| tr.id == *k));
        for tr in tracks.iter().filter(|tr| tr.first_t == t) {
            let Some(q) = tr.first_position else { continue };
            // First placed inside the bathroom door zone: it came out of the door.
            if self.room.dist_to_bathroom_door(q) <= 0.0 {
                continue;
            }
            // A companion who stands at their place (has stood there
            // `dwell_s`) is placed well: the place rule (`place_m`) covers
            // their second figures, and someone first seen farther from it
            // is not theirs. Only an arriving companion has a second figure
            // anywhere within `clear_m`.
            if tracks.iter().any(|o| o.id != tr.id && o.confirmed() && o.misses == 0 && !cs.settled(o, c.place_m) && o.position.is_some_and(|p| d(p, q) <= c.clear_m)) && !cs.beside.contains(&tr.id) {
                cs.beside.push(tr.id);
            }
        }
        // A place: a confirmed track's positions over the last dwell_s all within still_m of their mean.
        for tr in tracks.iter().filter(|tr| tr.confirmed() && tr.misses == 0 && t - tr.first_t >= c.dwell_s) {
            let pts: Vec<[f32; 2]> = cs.trail.iter().filter(|(k, ts, _)| *k == tr.id && t - ts <= c.dwell_s + 1e-3).map(|x| x.2).collect();
            if pts.len() < 2 {
                continue;
            }
            let n = pts.len() as f32;
            let m = [pts.iter().map(|p| p[0]).sum::<f32>() / n, pts.iter().map(|p| p[1]).sum::<f32>() / n];
            let span = cs.trail.iter().filter(|(k, _, _)| *k == tr.id).map(|x| x.1).fold(f32::INFINITY, f32::min);
            if t - span + 1e-3 >= c.dwell_s && pts.iter().all(|p| d(*p, m) <= c.still_m) && !cs.places.iter().any(|p| d(*p, m) <= c.place_m) {
                cs.places.push(m);
            }
        }
        // A track that stood at a place: its positions over the last dwell_s
        // all within place_m of one place (a figure passing through is not).
        let stood: Vec<u32> = tracks
            .iter()
            .filter(|tr| tr.confirmed() && tr.misses == 0 && !cs.placed.contains(&tr.id))
            .filter(|tr| {
                let pts: Vec<[f32; 2]> = cs.trail.iter().filter(|(k, ts, _)| *k == tr.id && t - ts <= c.dwell_s + 1e-3).map(|x| x.2).collect();
                let span = cs.trail.iter().filter(|(k, _, _)| *k == tr.id).map(|x| x.1).fold(f32::INFINITY, f32::min);
                t - span + 1e-3 >= c.dwell_s && cs.places.iter().any(|p| pts.iter().all(|q| d(*p, *q) <= c.place_m))
            })
            .map(|tr| tr.id)
            .collect();
        cs.placed.extend(stood);
        cs.beside.retain(|k| tracks.iter().any(|tr| tr.id == *k));
        cs.placed.retain(|k| tracks.iter().any(|tr| tr.id == *k));
        // Frames on end clear of the companion, for the tracks that need it.
        let ids: Vec<u32> = cs.beside.iter().chain(&cs.placed).copied().collect();
        let clear: Vec<(u32, u32)> = ids
            .iter()
            .map(|&k| {
                let before = self.companion.clear.iter().find(|x| x.0 == k).map_or(0, |x| x.1);
                (k, if self.companion_clear(k, t) { before + 1 } else { 0 })
            })
            .collect();
        self.companion.clear = clear;
    }

    /// The companion rule's place claims on the last frame (`CompanionRule`;
    /// read-only, for the C2 development plan's P.3): the tracks born on it
    /// (at `t`) whose first placement lies within `place_m` of a companion's
    /// place at which another confirmed track seen on the frame stands,
    /// settled by the rule's own test (`CompanionState::settled`), so that no
    /// figure there takes the identity. Empty with the rule off or outside
    /// InBathroom (the rule keeps nothing then).
    pub fn place_claims(&self, t: f32) -> Vec<u32> {
        let c = self.cfg.identity.companion;
        let cs = &self.companion;
        if !c.on() {
            return Vec::new();
        }
        let d = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        let tracks = &self.tracker.tracks;
        let held = |born: u32, place: [f32; 2]| tracks.iter().any(|o| o.id != born && o.confirmed() && o.misses == 0 && cs.settled(o, c.place_m) && o.position.is_some_and(|p| d(p, place) <= c.place_m));
        tracks
            .iter()
            .filter(|tr| tr.first_t == t)
            .filter(|tr| tr.first_position.is_some_and(|q| cs.places.iter().any(|pl| d(q, *pl) <= c.place_m && held(tr.id, *pl))))
            .map(|tr| tr.id)
            .collect()
    }

    /// B1 (`IdentityConfig::joint_frames`): track `id`'s frames on end, up to
    /// this one, placed by a joint (`PlacedBy::Joint`) with at least three
    /// sure joints of known height (`joint_floor_points`); 0 for a track not
    /// seen on this frame, or with the rule off.
    fn joint_run(&self, id: u32) -> u32 {
        self.joint_runs.iter().find(|(k, _)| *k == id).map_or(0, |(_, n)| *n)
    }

    /// One frame of B1's counts (`joint_run`), after the tracker's update and
    /// before the identity rules: each detection's track, its count one more
    /// if this frame places it by a joint with at least three such joints,
    /// else 0. A track not seen on this frame drops out (its count starts
    /// again). With the rule off nothing is kept.
    fn joint_runs_update(&mut self, ids: &[u32], d: &FrameDetections) {
        if self.cfg.identity.joint_frames == 0 {
            self.joint_runs.clear();
            return;
        }
        let runs: Vec<(u32, u32)> = ids
            .iter()
            .zip(&d.placed)
            .zip(&d.decoded.people)
            .map(|((&id, by), p)| {
                let placed = matches!(by, PlacedBy::Joint(_)) && self.joint_floor_points(p).len() >= 3;
                (id, if placed { self.joint_run(id) + 1 } else { 0 })
            })
            .collect();
        self.joint_runs = runs;
    }

    /// The gone rule's reach this frame (`StateFilter::update_with_gone_reach`):
    /// the state filter's `bathroom_door_m`, or with A1 on
    /// (`IdentityConfig::hold_allowance`) that plus its `extra_m` when the
    /// state was held since the last sighting, that sighting is at most
    /// `within_s` old, and the state at it (the filter's, which stands from
    /// the sighting to the gone rule) is not a floor state (`HoldAllowance`).
    fn gone_reach(&self, t: f32) -> f32 {
        let a = self.cfg.identity.hold_allowance;
        let base = self.cfg.state.bathroom_door_m;
        let floor = matches!(self.filter.state(), PersonState::LyingOnFloor | PersonState::SittingOnFloor | PersonState::Kneeling);
        if a.on() && !floor && self.held_since_seen && self.resident_seen.is_some_and(|s| t - s.t <= a.within_s) {
            base + a.extra_m
        } else {
            base
        }
    }

    fn dist_to_exit(&self, p: [f32; 2]) -> f32 {
        self.exits
            .iter()
            .map(|e| ((e[0] - p[0]).powi(2) + (e[1] - p[1]).powi(2)).sqrt())
            .fold(f32::INFINITY, f32::min)
    }

    /// This frame's walking aid (WalkerConfig): the network's pieces of one
    /// walker joined, their bounds made to cover one another
    /// (`covering_bounds`), then the largest within reach of the tracked aid,
    /// else the largest of all, which restarts the track (`choose_walker`).
    /// With `hold`, the last confident estimate stands for a less
    /// certain one while nothing near it could have moved the aid: the robot
    /// within `robot_hides_aid_m()` or a person (`people`, this frame's
    /// positions) within `WITH_AID_M` releases it. `people_px`: the image
    /// boxes of the people this frame reports, for a gated calibration's
    /// place rows (`PlaceGate`).
    fn track_walker(
        &mut self,
        t: f32,
        regions: &[decode::Region],
        robot: Option<&PerceivedObject>,
        people: &[Option<[f32; 2]>],
        seated: &[bool],
        people_px: &[[f32; 4]],
    ) -> Option<PerceivedObject> {
        let wc = self.cfg.walker;
        // One object per walker: the network's pieces of one walker joined first.
        let joined = if wc.join_by_fit {
            // The previous frame's pair decisions answer a pair seen again cell for cell
            // (the decision is a function of the two pieces and the fixed calibration).
            let (calib, model, vis) = (&self.walker_calib, &self.walker_model, &self.walker_vis);
            let prev = std::mem::take(&mut self.walker_join_memo);
            let mut next = Vec::new();
            let out = walker::join_pieces_with(regions, calib, model, |a, b| {
                let d = prev.iter().find(|(x, y, _)| *x == a.cells && *y == b.cells).map(|m| m.2).unwrap_or_else(|| walker::one_walker(a, b, calib, model, vis));
                next.push((a.cells.clone(), b.cells.clone(), d));
                d
            });
            self.walker_join_memo = next;
            out
        } else {
            walker::join(regions, &self.walker_calib, &self.walker_model)
        };
        self.walker_joined = joined.len();
        let single = joined.len() == 1;
        // K1 (`WalkerConfig::place_rows_at_rest`): a place's row only for a walker at rest.
        // A row goes only to a frame's one region (`single`, gated or not), so only the
        // first region's raw estimate is judged (with several, `at_rest` is not read),
        // against the track's last frames (`walker_at_rest`).
        let at_rest = !wc.place_rows_at_rest || joined.first().and_then(|r| self.walker_raw(r)).is_some_and(|c| walker_at_rest(&self.walker_rest, t, c));
        // With the warm start, each region's fit is computed here: the region
        // whose search start lies nearest the track's last fit may start warm
        // from it, every other gets the full search. Without it, `walker_object`
        // runs the full search itself, as before.
        let warm = if wc.warm_start { Some(self.warm_fits(t, &joined)) } else { None };
        // Without it, the memo spares the full search for a region seen the
        // frame before, cell for cell (WalkerConfig::fit_memo).
        let memo = if !wc.warm_start && wc.fit_memo { Some(self.memo_fits(&joined)) } else { None };
        let objects = covering_bounds(
            joined
                .iter()
                .enumerate()
                .map(|(k, r)| {
                    let fitted = warm.as_ref().map(|w| w[k].map(|f| f.0)).or(memo.as_ref().map(|m| m[k]));
                    self.walker_object(r, single, at_rest, people_px, fitted)
                })
                .collect(),
            self.room.aid_elsewhere_bound_m,
        );
        let track = self.walker_track.as_ref().and_then(|(_, w)| w.position);
        let chosen = choose_walker(&objects, track, wc.continuity_m);
        if let Some(o) = &chosen {
            self.walker_track = Some((t, o.clone()));
            // The track's last fit is the fit of the region chosen for it.
            if let Some(w) = &warm {
                if let Some(k) = objects.iter().position(|x| x == o) {
                    if let Some((_, keep)) = w[k] {
                        self.walker_last = Some(keep);
                    }
                }
            }
        }
        if wc.place_rows_at_rest {
            // The track's raw estimate this frame: the chosen region's, before any place's
            // correction, so a row taken or left never moves it (None: no region chosen).
            let raw = chosen.as_ref().and_then(|o| objects.iter().position(|x| x == o)).and_then(|k| self.walker_raw(&joined[k]));
            self.walker_rest.push((t, raw));
            let keep = state::CONFIRM_FRAMES as usize;
            if self.walker_rest.len() > keep {
                self.walker_rest.drain(..self.walker_rest.len() - keep);
            }
        }
        if !wc.hold {
            return chosen;
        }
        let rule = walker::HoldRule { robot_m: robot_hides_aid_m(), person_m: WITH_AID_M, sure_m: WALKER_HOLD_BOUND_M };
        // Who could move the held aid: anyone, or (with `hold_seated_m_s`) only the
        // people not seated, the seated ones growing its bound instead.
        let (seated, movers): (Vec<_>, Vec<_>) = people.iter().zip(seated).filter_map(|(p, s)| p.map(|p| (p, *s))).partition(|(_, s)| *s && wc.hold_seated_m_s >= 0.0);
        let at = |v: Vec<([f32; 2], bool)>| -> Vec<[f32; 2]> { v.into_iter().map(|(p, _)| p).collect() };
        self.walker_hold.update_seated(chosen, robot.and_then(|r| r.position), &at(movers), &at(seated), rule, t, wc.hold_seated_m_s)
    }

    /// The resident was seen on their own within the hold window.
    fn recently_seen(&self, t: f32) -> bool {
        let h = self.cfg.identity.hold_s;
        h > 0.0 && self.resident_seen.is_some_and(|s| t - s.t <= h)
    }

    /// Hold the state this frame: the resident was seen alone within the
    /// window, away from the bathroom door and the room's exits (where
    /// vanishing means leaving), or on the floor anywhere once the floor
    /// state has stood a rise time (StateFilter::settled_on_floor): with the
    /// floor-exit rule (StateConfig::floor_exit) nobody leaves the floor by
    /// a door without first rising, which takes at least state::RISE_MIN_S
    /// (older adults at least 4.7 s) and which the camera would see. A
    /// fallen resident 0.8 m from the bathroom door, hidden for a moment by
    /// the carer coming to them, is not in the bathroom; a resident read on
    /// the floor only as they went through the door (a low glimpse in the
    /// doorway) is.
    fn holding(&self, t: f32) -> bool {
        let Some(seen) = self.resident_seen else {
            return false;
        };
        let Some(p) = seen.position else {
            return false;
        };
        let fallen = self.cfg.state.floor_exit && self.filter.settled_on_floor();
        self.recently_seen(t) && (fallen || self.away_from_doors(p))
    }

    /// `p` lies farther than `bathroom_door_m` from the bathroom door zone and
    /// from every room exit (the hold's place test).
    fn away_from_doors(&self, p: [f32; 2]) -> bool {
        let away = self.cfg.state.bathroom_door_m;
        self.room.dist_to_bathroom_door(p) > away && self.dist_to_exit(p) > away
    }

    /// G.1 (`FloorGuard`), less its first condition, which the caller tests
    /// (no reported track holds her identity): her last sighting is placed
    /// away from the doors (`away_from_doors`, the hold's place test without
    /// its time limit), or her state is a floor state. A last sighting
    /// without a place passes only by her state (Amendment 3, R1).
    fn vanished_in_room(&self) -> bool {
        let placed_away = self.resident_seen.and_then(|s| s.position).is_some_and(|p| self.away_from_doors(p));
        placed_away || floor_state(self.filter.state())
    }

    /// G, before the identity rules, on the frame's detections (`ids` and
    /// their `people`): a record for each new track and its floor run (G1),
    /// and for each track first placed on this frame, whether it is another
    /// person by G.2 (b) or (c). `vanished`: G.1 holds on this frame.
    fn guard_births(&mut self, t: f32, ids: &[u32], people: &[PersonDetection], vanished: bool) {
        let tracker = &self.tracker;
        self.guard.tracks.retain(|g| tracker.get(g.id).is_some());
        self.guard.acts = FloorGuardActs::default();
        let seen = self.resident_seen;
        for (id, d) in ids.iter().zip(people) {
            let Some(tr) = self.tracker.get(*id) else { continue };
            let i = match self.guard.tracks.iter().position(|g| g.id == *id) {
                Some(i) => i,
                None => {
                    self.guard.tracks.push(GuardTrack { id: *id, placed_t: None, apart: None, with_her: 0, other: false, floor_since: None });
                    self.guard.tracks.len() - 1
                }
            };
            let floor_since = self.guard.tracks[i].floor_since;
            self.guard.tracks[i].floor_since = if d.posture.on_floor() { floor_since.or(Some(t)) } else { None };
            let (Some(first), None) = (tr.first_position, self.guard.tracks[i].placed_t) else { continue };
            self.guard.tracks[i].placed_t = Some(t);
            // (b) a carer coming in at the door while she is vanished.
            let at_door = vanished && seen.is_some_and(|s| t - s.t <= G_DOOR_S) && self.dist_to_exit(first) <= G_DOOR_M;
            // (c) another person re-born: another person's track last seen
            // (its last frame and place; the tracker drops it only after
            // MAX_MISSES more) within G_REBORN_S before this one's birth and
            // G_REBORN_M of where this one was first placed (Amendment 3, R3).
            let reborn = self.guard.tracks.iter().filter(|g| g.other && g.id != *id).any(|g| {
                self.tracker.get(g.id).is_some_and(|o| {
                    let gap = tr.first_t - o.last_t;
                    gap > 0.0 && gap <= G_REBORN_S + G_TIME_ROUNDING_S && o.position.is_some_and(|p| apart_m(p, first) <= G_REBORN_M)
                })
            });
            if at_door || reborn {
                self.guard.tracks[i].other = true;
            }
        }
    }

    /// G, after the identity rules: for each track first placed on this frame,
    /// whether it lay apart from her (G.2 (a), Amendment 3, R2), then the
    /// frames each reported track shares with her on her own track
    /// (`resident`: the track holding her identity, if reported), and so G.2
    /// (a).
    fn guard_with_her(&mut self, t: f32, ids: &[u32], positions: &[Option<[f32; 2]>], resident: Option<u32>) {
        let her = resident.and_then(|r| ids.iter().position(|id| *id == r)).and_then(|i| positions[i]);
        for id in ids {
            let Some(tr) = self.tracker.get(*id) else { continue };
            let reported = tr.confirmed() || Some(*id) == resident;
            let Some(g) = self.guard.tracks.iter_mut().find(|g| g.id == *id) else { continue };
            if g.placed_t == Some(t) && g.apart.is_none() {
                g.apart = Some(match (tr.first_position, her) {
                    (Some(a), Some(b)) if Some(*id) != resident => apart_m(a, b) > G_APART_M,
                    _ => false,
                });
            }
            if reported && resident.is_some() && Some(*id) != resident {
                g.with_her += 1;
                if g.with_her >= track::CONFIRM_HITS && g.apart == Some(true) {
                    g.other = true;
                }
            }
        }
    }

    /// The tracks G.3 keeps from the hand-over and only-confirmed rules on
    /// this frame: every other person, while she is vanished in the room. The
    /// rules then choose among the others as without G (Amendment 3, R7).
    fn guard_barred(&self, vanished: bool) -> Vec<u32> {
        if !vanished {
            return Vec::new();
        }
        self.guard.tracks.iter().filter(|g| g.other).map(|g| g.id).collect()
    }

    /// G.4 and G1's floor proxy, on a frame she is vanished in the room and
    /// not seen: whether another person is detected placed within `G_NEAR_M`
    /// of her last sighting's place, and with G1 the proxy's sighting, from
    /// the nearest such figure whose detection is in a floor posture with
    /// confidence above `G_FLOOR_CONFIDENCE`, when her state is upright and
    /// that figure's floor run began after her last sighting, or her state is
    /// already a floor state (never when she is seated). Nothing without a
    /// placed last sighting (Amendment 3, R5 and R6).
    fn guard_near(&self, ids: &[u32], positions: &[Option<[f32; 2]>], people: &[PersonDetection]) -> (bool, Option<state::Sighting>) {
        let Some(seen) = self.resident_seen else { return (false, None) };
        let Some(at) = seen.position else { return (false, None) };
        let near: Vec<(f32, &PersonDetection, &GuardTrack)> = ids
            .iter()
            .zip(positions)
            .zip(people)
            .filter_map(|((id, p), d)| {
                let g = self.guard.tracks.iter().find(|g| g.id == *id && g.other)?;
                let dist = apart_m(at, (*p)?);
                (dist <= G_NEAR_M).then_some((dist, d, g))
            })
            .collect();
        let state = self.filter.state();
        let upright = matches!(state, PersonState::Standing | PersonState::Walking | PersonState::WalkingWithAid);
        let proxy = (self.cfg.identity.floor_guard == FloorGuard::G1)
            .then(|| {
                near.iter()
                    .filter(|(_, d, g)| {
                        d.posture.on_floor()
                            && d.posture_confidence > G_FLOOR_CONFIDENCE
                            && (floor_state(state) || (upright && g.floor_since.is_some_and(|s| s > seen.t)))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, d, _)| state::Sighting {
                        posture: d.posture,
                        confidence: d.posture_confidence,
                        with_aid: false,
                        position: Some(at),
                        from_door: false,
                    })
            })
            .flatten();
        (!near.is_empty(), proxy)
    }

    /// Each joined region's full-search fit, taken from the previous frame's
    /// fits where a region repeats cell for cell (in the same order: the
    /// fit's score sums over them in that order), else computed. Keeps this
    /// frame's fits for the next.
    fn memo_fits(&mut self, joined: &[Region]) -> Vec<Option<walker::WalkerFit>> {
        let mut next = Vec::with_capacity(joined.len());
        let out = joined
            .iter()
            .map(|r| {
                let f = match self.walker_memo.iter().find(|(cells, _)| *cells == r.cells) {
                    Some((_, f)) => {
                        self.walker_memo_counts.0 += 1;
                        *f
                    }
                    None => {
                        self.walker_memo_counts.1 += 1;
                        walker::fit(r, &self.walker_calib, &self.walker_model, &self.walker_vis)
                    }
                };
                next.push((r.cells.clone(), f));
                f
            })
            .collect();
        self.walker_memo = next;
        out
    }

    /// Each joined region's fit with the warm start on: the region whose search
    /// start lies nearest the track's last fit (within `walker::WARM_START_M`)
    /// is offered that last fit, the others the full search. Records this
    /// frame's fits and counts their paths.
    fn warm_fits(&mut self, t: f32, joined: &[Region]) -> Vec<Option<(walker::WalkerFit, walker::LastFit)>> {
        let last = self.walker_last;
        let candidate = last.and_then(|l| {
            joined
                .iter()
                .enumerate()
                .filter_map(|(k, r)| walker::search_start(r, &self.walker_calib, &self.walker_model).map(|s| (k, (s[0] - l.start[0]).hypot(s[1] - l.start[1]))))
                .filter(|(_, d)| *d <= walker::WARM_START_M)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(k, _)| k)
        });
        self.walker_fits.clear();
        let mut out = Vec::with_capacity(joined.len());
        for (k, r) in joined.iter().enumerate() {
            let offer = if candidate == Some(k) { last.as_ref() } else { None };
            let res = walker::fit_with(r, &self.walker_calib, &self.walker_model, &self.walker_vis, t, self.rate_hz, offer);
            if let Some((f, _, path)) = res {
                if let Some(i) = walker::FitPath::ALL.iter().position(|p| *p == path) {
                    self.walker_paths[i] += 1;
                }
                self.walker_fits.push((r.clone(), f, path));
            }
            out.push(res.map(|(f, keep, _)| (f, keep)));
        }
        out
    }

    /// A walker region as an object, placed by one of its two estimates
    /// (`WalkerEstimator`) with that estimate's bound: the reference walker's
    /// frame fitted to it (`walker::fit`; bound: its spread), or its centroid
    /// on the frame's mid plane (bound: the installation's measured error at
    /// that place, `RoomContext::aid_bound_at`; none stated where unmeasured).
    /// The place's correction and bound are for a frame with this one walker
    /// region (`single`): with several, the elsewhere bound
    /// (`covering_bounds` then widens it to cover the others). With a gated
    /// calibration (`RoomContext::aid_place_gate`), only a region the gate
    /// admits, given this frame's perceived people (`people_px`, their image
    /// boxes), takes a place's row; any other states its fragment bound
    /// (`fragment_bound_m`). `at_rest`: the tracked walker is at rest, or the
    /// rows need not ask (`WalkerConfig::place_rows_at_rest` off); false, no
    /// place's row applies. `fitted`: the region's fit if already computed
    /// (the warm start's, `warm_fits`); None to run the full search here.
    fn walker_object(&self, r: &Region, single: bool, at_rest: bool, people_px: &[[f32; 4]], fitted: Option<Option<walker::WalkerFit>>) -> PerceivedObject {
        let est = self.estimate(r, single, at_rest, people_px, || match fitted {
            Some(f) => f,
            None => self.walker_full_fit(r),
        });
        PerceivedObject {
            bbox_px: r.bbox_px,
            area_px: r.area_px(),
            position: est.map(|e| e.position),
            position_error_m: est.and_then(|e| e.bound_m),
        }
    }

    /// The centroid estimate's bound for region `r` placed at `c` (setup
    /// frame) when no place's row applies, under a gated calibration: the
    /// farthest the walker's centre can be given that the region's box shows
    /// some part of it (`walker::fragment_bound_m`), at least the
    /// calibration's elsewhere bound (which also covers regions that show no
    /// part of the walker at all, as measured).
    fn fragment_bound_m(&self, r: &Region, c: [f32; 2]) -> Option<f32> {
        let w = vigil_hw::walkers::WALKER;
        let own = walker::fragment_bound_m(&self.calib, r.bbox_px, c, w.h_m + w.grip_r_m, self.walker_model.reach_m());
        match (own, self.room.aid_elsewhere_bound_m) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }

    /// Region `r` placed by the estimator (`WalkerEstimator`), its fit taken
    /// from `fit` only where the estimator uses it (see `walker_object`).
    fn estimate(&self, r: &Region, single: bool, at_rest: bool, people_px: &[[f32; 4]], fit: impl FnOnce() -> Option<walker::WalkerFit>) -> Option<WalkerEstimate> {
        let fit = || fit().map(|f| WalkerEstimate { source: WalkerSource::Fit, position: self.room_frame.centre_to_setup(f.centre), bound_m: Some(f.bound_m()) });
        let centroid = || {
            self.walker_raw(r).map(|c| {
                let (position, bound_m) = match self.room.aid_place_gate {
                    // robotsens-21's tables: a single region at a place takes its row
                    // (with K1, only while the walker is at rest).
                    None if single && at_rest => self.room.corrected_aid(c),
                    None => (c, self.room.aid_elsewhere_bound_m),
                    // A gated table (D-30): only the walker as commissioned at a place takes its
                    // row, and only while its corrected estimate lies within the row's bound of
                    // the place (the row's bound is for a walker at the place); any other region
                    // states its own fragment bound, at least elsewhere's.
                    Some(gate) => {
                        let at_place = |q: &[f32; 5]| (c[0] - q[3] - q[0]).hypot(c[1] - q[4] - q[1]) <= q[2];
                        match self.room.aid_place_at(c).filter(|q| single && at_rest && gate.admits(r.cells.len(), r.bbox_px, people_px) && at_place(q)) {
                            Some(q) => ([c[0] - q[3], c[1] - q[4]], Some(q[2])),
                            None => (c, self.fragment_bound_m(r, c)),
                        }
                    }
                };
                WalkerEstimate { source: WalkerSource::Centroid, position, bound_m }
            })
        };
        match self.cfg.walker.estimator {
            WalkerEstimator::Fit => fit(),
            WalkerEstimator::Centroid => centroid(),
            WalkerEstimator::Auto => {
                let b = |e: &WalkerEstimate| e.bound_m.unwrap_or(f32::INFINITY);
                match (fit(), centroid()) {
                    (Some(f), Some(c)) => Some(if b(&c) < b(&f) { c } else { f }),
                    (f, c) => f.or(c),
                }
            }
        }
    }

    fn object(&self, r: &Region, z: f64) -> PerceivedObject {
        PerceivedObject {
            bbox_px: r.bbox_px,
            area_px: r.area_px(),
            position: self
                .calib
                .plane_point(r.centroid_px[0] as f64, r.centroid_px[1] as f64, z),
            position_error_m: None,
        }
    }

    /// The person's floor position and how it was taken (`Placement`); with
    /// `Placement::Joints`, from the best-known joints: the ankles on the
    /// floor for someone upright, else the hips at the posture's hip height,
    /// else the region's centre on the posture's torso plane.
    fn position(&self, d: &PersonDetection, out: &model::Outputs) -> (Option<[f32; 2]>, PlacedBy) {
        let mid = |a: [f32; 3], b: [f32; 3]| ((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0);
        let sure = |a: [f32; 3], b: [f32; 3]| a[2] > 0.5 && b[2] > 0.5;
        let upright = matches!(
            d.posture,
            PerceivedPosture::Standing | PerceivedPosture::Walking
        );
        if let Placement::Upright { stature_m } = self.cfg.placement {
            if upright {
                return self.upright_position(d, out, stature_m);
            }
        }
        let (la, ra, lh, rh) = (
            d.keypoints[12],
            d.keypoints[13],
            d.keypoints[8],
            d.keypoints[9],
        );
        if matches!(self.cfg.placement, Placement::TorsoPlane | Placement::Upright { .. }) {
            return (self.torso_plane_position(d), PlacedBy::TorsoPlane);
        }
        let (u, v, z) = if upright && sure(la, ra) {
            let (u, v) = mid(la, ra);
            (u, v, ANKLE_M)
        } else if sure(lh, rh) {
            let (u, v) = mid(lh, rh);
            (u, v, self.room.hip_height_m(d.posture))
        } else {
            let c = d.region.centroid_px;
            (c[0], c[1], self.room.torso_height_m(d.posture))
        };
        (self.calib.plane_point(u as f64, v as f64, z), PlacedBy::Joints)
    }

    /// `Placement::TorsoPlane`: the hips' midpoint when both are sure, else
    /// the region's centre, on the posture's torso plane.
    fn torso_plane_position(&self, d: &PersonDetection) -> Option<[f32; 2]> {
        let (lh, rh) = (d.keypoints[8], d.keypoints[9]);
        let (u, v) = if lh[2] > 0.5 && rh[2] > 0.5 {
            ((lh[0] + rh[0]) / 2.0, (lh[1] + rh[1]) / 2.0)
        } else {
            (d.region.centroid_px[0], d.region.centroid_px[1])
        };
        self.calib.plane_point(u as f64, v as f64, self.room.torso_height_m(d.posture))
    }

    /// `Placement::Upright` for an upright person (see it). Where neither a
    /// joint nor the depth places them (no depth model, or too few cells),
    /// `torso_plane_position` [D: the person keeps a position, as today].
    fn upright_position(&self, d: &PersonDetection, out: &model::Outputs, stature_m: f32) -> (Option<[f32; 2]>, PlacedBy) {
        // A joint is used only where it is sure and has a published height.
        let known = |k: usize| d.keypoints.get(k).is_some_and(|j| j[2] > 0.5) && UPRIGHT_SHARE_OF_STATURE.get(k).copied().flatten().is_some();
        let height = |k: usize| UPRIGHT_SHARE_OF_STATURE[k].unwrap_or(0.0) as f64 * stature_m as f64;
        let (lh, rh) = (8, 9);
        if known(lh) && known(rh) {
            let (a, b) = (d.keypoints[lh], d.keypoints[rh]);
            let (u, v) = ((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0);
            return (self.calib.plane_point(u as f64, v as f64, (height(lh) + height(rh)) / 2.0), PlacedBy::Joint(lh));
        }
        let lowest = (0..d.keypoints.len().min(UPRIGHT_SHARE_OF_STATURE.len())).filter(|&k| known(k)).min_by(|&a, &b| height(a).total_cmp(&height(b)));
        if let Some(k) = lowest {
            let j = d.keypoints[k];
            return (self.calib.plane_point(j[0] as f64, j[1] as f64, height(k)), PlacedBy::Joint(k));
        }
        match self.depth_position(&d.region, out) {
            Some(p) => (Some(p), PlacedBy::Depth),
            None => (self.torso_plane_position(d), PlacedBy::TorsoPlane),
        }
    }

    /// The median floor point (x and y apart) of the person's own cells'
    /// measured range: each depth cell inside one of the region's cells, its
    /// range along its ray from the lens. None without a depth model or with
    /// fewer than `DEPTH_PLACEMENT_MIN_CELLS` cells.
    fn depth_position(&self, r: &Region, out: &model::Outputs) -> Option<[f32; 2]> {
        out.depth.as_ref()?;
        let k = spec::STRIDE / spec::DEPTH_STRIDE;
        let sx = self.calib.width as f64 / spec::CAMERA_W as f64;
        let sy = self.calib.height as f64 / spec::CAMERA_H as f64;
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        for &c in &r.cells {
            let (gx, gy) = (c % spec::GRID_W, c / spec::GRID_W);
            for (dx, dy) in (0..k).flat_map(|dy| (0..k).map(move |dx| (dx, dy))) {
                let (x, y) = (gx * k + dx, gy * k + dy);
                let (Some((u, v)), Some(range)) = (cloud::cell_pixel(x, y), out.range_m(x, y)) else { continue };
                let ray = self.calib.ray(u * sx, v * sy);
                xs.push((self.calib.position[0] + ray[0] * range as f64) as f32);
                ys.push((self.calib.position[1] + ray[1] * range as f64) as f32);
            }
        }
        if xs.len() < DEPTH_PLACEMENT_MIN_CELLS {
            return None;
        }
        let median = |v: &mut Vec<f32>| {
            v.sort_by(f32::total_cmp);
            v[v.len() / 2]
        };
        Some([median(&mut xs), median(&mut ys)])
    }

    /// Analyse one camera frame.
    pub fn perceive(&mut self, frame: &IrFrame) -> Result<PerceptionFrame, String> {
        self.perceive_timed(frame).map(|(pf, _)| pf)
    }

    /// Analyse one camera frame, and how long that took on this CPU, ms
    /// (inference, decoding, tracking, the state filter). The time is
    /// returned beside the frame, never in it: it is the wall clock's, while
    /// the frame is the same on every run of the same pixels.
    pub fn perceive_timed(&mut self, frame: &IrFrame) -> Result<(PerceptionFrame, f32), String> {
        let start = Instant::now();
        let out = self.model.run(frame.pixels)?;
        let pf = self.perceive_outputs(frame.t, &out);
        Ok((pf, start.elapsed().as_secs_f32() * 1000.0))
    }

    /// Analyse one camera frame and measure the room's point cloud from the
    /// same inference (v2 models; the cloud is empty for v1).
    pub fn perceive_with_cloud(
        &mut self,
        frame: &IrFrame,
        keep: impl Fn(u8) -> bool,
    ) -> Result<(PerceptionFrame, Vec<cloud::CloudPoint>), String> {
        let out = self.model.run(frame.pixels)?;
        let pf = self.perceive_outputs(frame.t, &out);
        let points = self.cloud(&out, frame.pixels, keep);
        Ok((pf, points))
    }

    /// The network's raw outputs of a frame (already run), through decoding,
    /// tracking and the state filter. Lets several configurations share one
    /// inference when they are compared.
    pub fn model(&self) -> &Model {
        &self.model
    }

    pub fn perceive_outputs(&mut self, t: f32, out: &model::Outputs) -> PerceptionFrame {
        let d = self.detections(out);
        self.perceive_detections(t, &d)
    }

    /// The first stage of `perceive_outputs`: the network's outputs decoded
    /// (`decode::decode_with` at this perceiver's `DecodeConfig`) and each
    /// person placed on the floor (`Placement`). It reads only the
    /// configuration, the calibration and the room, never what the perceiver
    /// has seen, so the same outputs give the same detections on every frame.
    pub fn detections(&self, out: &model::Outputs) -> FrameDetections {
        let decoded = decode::decode_with(out, &self.cfg.decode);
        let (positions, placed) = decoded.people.iter().map(|d| self.position(d, out)).unzip();
        let mut d = FrameDetections { decoded, positions, placed };
        self.check_placements(&mut d);
        d
    }

    /// The placement check (`PerceptionConfig::joint_check_m`) on one
    /// frame's detections. An upright person placed by a joint
    /// (`PlacedBy::Joint`), with at least three sure joints of known height
    /// (`joint_floor_points`), whose placement lies more than the check from
    /// those joints' median floor point (x and y apart), is placed instead by
    /// the lowest of those joints within the check of the median. A joint of
    /// another body inside the person's window (a region grown over the other
    /// person's limbs) lies far from the person's own joints. With no such
    /// joint, the placement stands. It reads the decoded people only, so a
    /// cache of detections made with the check off gives, through it, the
    /// detections with it on. Off (infinite), nothing changes.
    pub fn check_placements(&self, d: &mut FrameDetections) {
        let m = self.cfg.joint_check_m;
        if !m.is_finite() {
            return;
        }
        for ((p, pos), by) in d.decoded.people.iter().zip(d.positions.iter_mut()).zip(d.placed.iter_mut()) {
            let (PlacedBy::Joint(_), Some(a)) = (*by, *pos) else { continue };
            let pts = self.joint_floor_points(p);
            if pts.len() < 3 {
                continue;
            }
            let median = |i: usize| {
                let mut v: Vec<f32> = pts.iter().map(|(_, q)| q[i]).collect();
                v.sort_by(f32::total_cmp);
                v[v.len() / 2]
            };
            let c = [median(0), median(1)];
            let off = |q: [f32; 2]| (q[0] - c[0]).hypot(q[1] - c[1]);
            if off(a) <= m {
                continue;
            }
            let lowest = pts.iter().filter(|(_, q)| off(*q) <= m).min_by(|x, y| UPRIGHT_SHARE_OF_STATURE[x.0].unwrap_or(0.0).total_cmp(&UPRIGHT_SHARE_OF_STATURE[y.0].unwrap_or(0.0)));
            if let Some(&(k, q)) = lowest {
                *pos = Some(q);
                *by = PlacedBy::Joint(k);
            }
        }
    }

    /// Under `Placement::Upright`, an upright person's sure joints of known
    /// height (`UPRIGHT_SHARE_OF_STATURE`), each placed on the floor from its
    /// height: (keypoint, floor point). Empty otherwise.
    pub fn joint_floor_points(&self, d: &PersonDetection) -> Vec<(usize, [f32; 2])> {
        let Placement::Upright { stature_m } = self.cfg.placement else { return Vec::new() };
        if !matches!(d.posture, PerceivedPosture::Standing | PerceivedPosture::Walking) {
            return Vec::new();
        }
        (0..d.keypoints.len().min(UPRIGHT_SHARE_OF_STATURE.len()))
            .filter_map(|k| {
                let share = UPRIGHT_SHARE_OF_STATURE[k]?;
                let j = d.keypoints[k];
                (j[2] > 0.5).then_some(())?;
                Some((k, self.calib.plane_point(j[0] as f64, j[1] as f64, share as f64 * stature_m as f64)?))
            })
            .collect()
    }

    /// Where `d`'s region centroid lies on its posture's torso plane: the
    /// placement check's reference (`check_placements`), the person's own
    /// mass whatever their joints.
    pub fn centroid_on_torso_plane(&self, d: &PersonDetection) -> Option<[f32; 2]> {
        let c = d.region.centroid_px;
        self.calib.plane_point(c[0] as f64, c[1] as f64, self.room.torso_height_m(d.posture))
    }

    /// The second stage of `perceive_outputs`: one frame's detections
    /// (`detections`) through tracking, the identity rules and the state
    /// filter. `perceive_outputs(t, out)` is `perceive_detections(t,
    /// &detections(out))`.
    pub fn perceive_detections(&mut self, t: f32, d: &FrameDetections) -> PerceptionFrame {
        let frame = FrameTime { t };
        let dec = &d.decoded;
        let (positions, placed) = (d.positions.clone(), d.placed.clone());
        let robot = dec.robot.as_ref().map(|r| self.object(r, ROBOT_Z_M));
        let dets: Vec<([f32; 2], Option<[f32; 2]>)> = dec
            .people
            .iter()
            .zip(&positions)
            .map(|(d, p)| (d.region.centroid_px, *p))
            .collect();
        let (ids, lost) = self.tracker.update(frame.t, &dets);
        // Who held the identity on the frame before, and which rule gives it
        // on this one (`identity_rule`).
        let held_before = self.resident;
        let mut given_by = IdentityRule::None;
        if lost.iter().any(|l| Some(l.id) == self.resident) {
            self.resident = None;
        }
        // The figure oracle (lab-oracle): a holder on the carer on this frame
        // loses her identity before the rules below give it.
        #[cfg(feature = "lab-oracle")]
        if self.resident.is_some_and(|r| self.oracle.release.contains(&r)) {
            self.resident = None;
        }
        let idc = self.cfg.identity;
        let tracker = &self.tracker;
        self.staff.retain(|s| tracker.get(*s).is_some());
        self.companion_update(frame.t);
        self.joint_runs_update(&ids, d);
        // Identity: one resident lives here. A figure first seen at a room
        // exit while the resident is known is staff (IdentityConfig). A track
        // in a bed posture is the resident; else the figure reappearing where
        // the resident was just seen (hand-over); else the only confirmed
        // track while nobody is the resident; anyone else is staff. Neither
        // of the last two takes a figure in a posture the resident could not
        // have now (StateFilter::admits: not upright straight off the floor).
        if idc.door_staff_m >= 0.0 && (self.resident.is_some() || self.recently_seen(frame.t)) {
            for (pos, id) in positions.iter().zip(&ids) {
                let born_now = self.tracker.get(*id).is_some_and(|t| t.first_t == frame.t);
                let at_exit = pos.is_some_and(|p| self.dist_to_exit(p) <= idc.door_staff_m);
                if born_now && at_exit && Some(*id) != self.resident && !self.staff.contains(id) {
                    self.staff.push(*id);
                }
            }
        }
        let in_bed = |p: PerceivedPosture| {
            matches!(
                p,
                PerceivedPosture::LyingInBed
                    | PerceivedPosture::SittingInBed
                    | PerceivedPosture::SittingOnBedEdge
            )
        };
        for (d, id) in dec.people.iter().zip(&ids) {
            if in_bed(d.posture) && d.posture_confidence > 0.5 && !self.staff.contains(id) && self.may_return(*id) && !self.oracle_bars(*id) {
                self.resident = Some(*id);
                given_by = IdentityRule::Bed;
            }
        }
        let resident_here = self.resident.is_some_and(|r| ids.contains(&r));
        // G (`FloorGuard`): G.1 on this frame (the bed rule ends it: its track
        // is reported), G.2's births, and G.3's tracks kept from the two rules
        // below, which then choose among the others as without G (with G*'s
        // oracle, lab-oracle: `rules_barred`).
        let vanished = idc.floor_guard.on() && !resident_here && self.vanished_in_room();
        if idc.floor_guard.on() {
            self.guard_births(frame.t, &ids, &dec.people, vanished);
        }
        let barred = self.rules_barred(vanished);
        let mut refused = false;
        if !resident_here && idc.handover_px > 0.0 && self.recently_seen(frame.t) {
            if let Some(seen) = self.resident_seen {
                let near: Vec<(f32, u32)> = dec
                    .people
                    .iter()
                    .zip(&ids)
                    .filter(|(d, id)| {
                        !self.staff.contains(id) && Some(**id) != self.resident && self.filter.admits(d.posture) && self.may_return(**id)
                    })
                    .map(|(d, id)| {
                        let c = d.region.centroid_px;
                        ((c[0] - seen.centroid_px[0]).hypot(c[1] - seen.centroid_px[1]), *id)
                    })
                    .filter(|(dist, _)| *dist <= idc.handover_px)
                    .collect();
                refused |= near.iter().any(|(_, id)| barred.contains(id));
                let best = near.into_iter().filter(|(_, id)| !barred.contains(id)).min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((_, id)) = best {
                    self.resident = Some(id);
                    given_by = IdentityRule::HandOver;
                }
            }
        }
        if self.resident.is_none() {
            let confirmed: Vec<u32> = dec
                .people
                .iter()
                .zip(&ids)
                .filter(|(d, id)| {
                    !self.staff.contains(id)
                        && self.tracker.get(**id).is_some_and(|t| t.confirmed())
                        && self.filter.admits(d.posture)
                        && self.may_return(**id)
                })
                .map(|(_, id)| *id)
                .collect();
            refused |= confirmed.iter().any(|id| barred.contains(id));
            let confirmed: Vec<u32> = confirmed.into_iter().filter(|id| !barred.contains(id)).collect();
            if confirmed.len() == 1 {
                self.resident = Some(confirmed[0]);
                given_by = IdentityRule::OnlyConfirmed;
            }
        }
        let resident_now = self.resident.filter(|r| ids.contains(r));
        self.identity_rule = match resident_now {
            None => IdentityRule::None,
            Some(r) if Some(r) == held_before => IdentityRule::Kept,
            Some(_) => given_by,
        };
        if idc.floor_guard.on() {
            self.guard_with_her(frame.t, &ids, &positions, resident_now);
            self.guard.acts.refused = refused;
        }
        // The walker, from this frame's people: one near the held aid may have moved it
        // (their positions, every figure's), and a place's row needs no reported person
        // touching the region (their boxes: the people the frame reports, as below).
        // Neither the tracker nor the identity above reads the walker.
        let reported_px: Vec<[f32; 4]> = dec
            .people
            .iter()
            .zip(&ids)
            .filter(|(_, id)| self.tracker.get(**id).is_some_and(|t| t.confirmed()) || Some(**id) == self.resident)
            .map(|(d, _)| d.region.bbox_px)
            .collect();
        // Seated (in bed, on its edge, in a chair): one who can only slide the aid
        // within arm's reach (`WalkerConfig::hold_seated_m_s`).
        let seated: Vec<bool> = dec
            .people
            .iter()
            .map(|d| matches!(d.posture, PerceivedPosture::LyingInBed | PerceivedPosture::SittingInBed | PerceivedPosture::SittingOnBedEdge | PerceivedPosture::SittingInChair))
            .collect();
        let walker = self.track_walker(frame.t, &dec.walkers, robot.as_ref(), &positions, &seated, &reported_px);
        // The aid is with a person when its box touches theirs in the image or
        // its floor position is close to theirs.
        let with_aid = |d: &PersonDetection, p: Option<[f32; 2]>| {
            let near_floor = match (p, walker.as_ref().and_then(|w| w.position)) {
                (Some(a), Some(b)) => {
                    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt() <= self.cfg.with_aid_m
                }
                _ => false,
            };
            let touching = dec.walker.as_ref().is_some_and(|w| {
                self.cfg.aid_adjacent_px >= 0.0
                    && box_gap(w.bbox_px, d.region.bbox_px) <= self.cfg.aid_adjacent_px
            });
            near_floor || touching
        };
        let mut people = Vec::new();
        let mut sighting = None;
        self.placed_by.clear();
        for (((d, id), pos), by) in dec.people.iter().zip(&ids).zip(&positions).zip(&placed) {
            let confirmed = self.tracker.get(*id).is_some_and(|t| t.confirmed());
            let resident = Some(*id) == self.resident;
            if !confirmed && !resident {
                continue;
            }
            self.placed_by.push(*by);
            let walking = d.posture == PerceivedPosture::Walking;
            let mut aid = walking && with_aid(d, *pos);
            if resident {
                if aid {
                    self.aid_until = frame.t + self.cfg.aid_hold_s;
                }
                aid = walking && (aid || frame.t < self.aid_until);
                sighting = Some(state::Sighting {
                    posture: d.posture,
                    confidence: d.posture_confidence,
                    with_aid: aid,
                    position: *pos,
                    from_door: self.companion_cleared(*id),
                });
                self.resident_seen = Some(Seen {
                    t: frame.t,
                    centroid_px: d.region.centroid_px,
                    position: *pos,
                });
            }
            people.push(PerceivedPerson {
                track_id: *id,
                role: if resident {
                    Role::Resident
                } else {
                    Role::Staff
                },
                bbox_px: d.region.bbox_px,
                area_px: d.region.area_px(),
                keypoints: d.keypoints.clone(),
                posture: d.posture,
                posture_confidence: d.posture_confidence,
                position: *pos,
                with_aid: aid,
            });
        }
        let state_before = self.filter.state();
        // G.4 and G1's proxy: she is unseen on this frame, so no reported track
        // holds her identity, and G.1 stands as tested above.
        let (g_near, proxy) = if vanished && sighting.is_none() { self.guard_near(&ids, &positions, &dec.people) } else { (false, None) };
        let hold = sighting.is_none() && proxy.is_none() && self.holding(frame.t);
        if g_near && proxy.is_none() && !hold {
            self.guard.acts.held = true;
        }
        self.guard.acts.proxy = proxy.is_some();
        let resident_state = if sighting.is_none() && proxy.is_none() && (hold || g_near) {
            self.held_since_seen = true;
            self.filter.hold()
        } else {
            if sighting.is_some() {
                self.held_since_seen = false;
            }
            // The state filter's own reach, or with A1 its allowance (`gone_reach`).
            let reach = self.gone_reach(frame.t);
            let room = &self.room;
            self.filter
                .update_with_gone_reach(sighting.or(proxy), |p| room.dist_to_bathroom_door(p), reach)
        };
        // B3: the stay has just started; whoever holds the identity loses it.
        if self.cfg.identity.stay_drops_identity && state_before != PersonState::InBathroom && resident_state == PersonState::InBathroom {
            self.resident = None;
            self.identity_rule = IdentityRule::None;
        }
        self.aid_distance_m = walker.as_ref().and_then(|w| w.position).map(|w| {
            let s = self.room.standing_at_bed;
            ((w[0] - s[0]).powi(2) + (w[1] - s[1]).powi(2)).sqrt()
        });
        // A distance to a fixed point is off by at most the position's error.
        self.aid_distance_bound_m =
            walker.as_ref().filter(|w| w.position.is_some()).and_then(|w| w.position_error_m);
        PerceptionFrame {
            t: frame.t,
            people,
            walker,
            robot,
            resident_state,
            resident_confidence: self.filter.confidence(),
            truth_state: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A person lying on the floor with their head keypoint where a ceiling
    /// camera images the floor point (2.6, 1.9) at the lying torso's height:
    /// the head comes back there. With the head unsure, their sure neck; with
    /// neither, both shoulders' midpoint (one is not enough). Not lying on the
    /// floor, or none sure: no head. The keypoints are the model's order.
    #[test]
    fn the_head_of_a_person_lying_on_the_floor_is_their_keypoint_on_the_torso_plane() {
        assert_eq!(spec::KEYPOINTS[..4], ["head", "neck", "left_shoulder", "right_shoulder"]);
        let cal = Calibration::from_hfov(320, 180, 102.0, [0.4, 0.3, 2.4], [0.5, 0.4, -0.75]);
        let at = [2.6, 1.9];
        let px = |p: [f64; 2]| cal.project([p[0], p[1], LYING_ON_FLOOR_TORSO_M]).map(|(u, v)| [u as f32, v as f32]).unwrap();
        let near = |q: Option<[f32; 2]>, p: [f64; 2]| q.is_some_and(|q| (q[0] as f64 - p[0]).abs() < 1e-3 && (q[1] as f64 - p[1]).abs() < 1e-3);
        let [u, v] = px(at);
        let mut keypoints = vec![[0.0, 0.0, 0.0]; spec::KEYPOINTS.len()];
        keypoints[0] = [u, v, 0.9];
        let person = PerceivedPerson {
            track_id: 3,
            role: Role::Resident,
            bbox_px: [0.0; 4],
            area_px: 0,
            keypoints,
            posture: PerceivedPosture::LyingOnFloor,
            posture_confidence: 0.9,
            position: Some([2.0, 2.2]),
            with_aid: false,
        };
        assert!(near(lying_head_position(&cal, &person), at), "{:?}", lying_head_position(&cal, &person));
        for posture in PerceivedPosture::ALL.into_iter().filter(|p| *p != PerceivedPosture::LyingOnFloor) {
            assert_eq!(lying_head_position(&cal, &PerceivedPerson { posture, ..person.clone() }), None, "{posture:?}");
        }
        let mut unsure = person.clone();
        unsure.keypoints[0][2] = 0.4;
        assert_eq!(lying_head_position(&cal, &unsure), None);
        // The neck when the head is unsure; then both shoulders' midpoint.
        let (neck, left, right) = ([2.5, 1.95], [2.45, 2.1], [2.55, 1.7]);
        let ([nu, nv], [lu, lv], [ru, rv]) = (px(neck), px(left), px(right));
        unsure.keypoints[1] = [nu, nv, 0.8];
        assert!(near(lying_head_position(&cal, &unsure), neck));
        unsure.keypoints[1][2] = 0.2;
        unsure.keypoints[2] = [lu, lv, 0.7];
        assert_eq!(lying_head_position(&cal, &unsure), None, "one shoulder");
        unsure.keypoints[3] = [ru, rv, 0.7];
        // The pixels' midpoint, not the floor points': the lens bends it by under 2 cm here.
        let mid = lying_head_position(&cal, &unsure).expect("both shoulders");
        assert!((mid[0] - 2.5).hypot(mid[1] - 1.9) < 0.02, "{mid:?}");
    }

    #[test]
    fn distance_to_a_door_zone() {
        // The en-suite's door zone (vigil-world `apartment::build`, N-07).
        let door = vec![[4.1, 3.62], [4.9, 3.62], [4.9, 4.47], [4.1, 4.47]];
        assert_eq!(polygon_distance(&door, [4.5, 4.0]), 0.0);
        assert!((polygon_distance(&door, [3.1, 4.0]) - 1.0).abs() < 1e-6);
        assert!(polygon_distance(&[], [0.0, 0.0]).is_infinite());
    }

    // Exit zones, on layouts built with the contract's own types.

    fn wall(id: &str, a: [f32; 2], b: [f32; 2]) -> vigil_contract::Wall {
        vigil_contract::Wall { id: id.into(), a, b, thickness_m: 0.12, height_m: 2.4, construction: None }
    }

    fn opening(id: &str, wall_id: &str, kind: OpeningKind, offset_m: f32, width_m: f32) -> vigil_contract::Opening {
        vigil_contract::Opening { id: id.into(), wall_id: wall_id.into(), kind, offset_m, width_m, sill_m: 0.0, height_m: 2.05, leaf: None }
    }

    /// Two rooms, x 0-8 × y 0-4 on the walls' centre lines: a bedroom
    /// (x 0-4) and a living room (x 4-8), a door between them, the entry
    /// door in the living room's east wall (y 0.6-1.6) and a window in the
    /// south wall.
    fn two_rooms() -> Layout {
        use vigil_contract::{FloorMaterial, Room, RoomKind};
        let room = |id: &str, kind: RoomKind, x0: f32, x1: f32| Room {
            id: id.into(),
            name: id.into(),
            kind,
            polygon: vec![[x0, 0.0], [x1, 0.0], [x1, 4.0], [x0, 4.0]],
            floor: FloorMaterial::Oak,
        };
        Layout {
            name: "two rooms".into(),
            ceiling_height_m: 2.4,
            rooms: vec![room("bedroom", RoomKind::Bedroom, 0.0, 4.0), room("living", RoomKind::Living, 4.0, 8.0)],
            walls: vec![
                wall("w-south", [0.0, 0.0], [8.0, 0.0]),
                wall("w-east", [8.0, 0.0], [8.0, 4.0]),
                wall("w-north", [8.0, 4.0], [0.0, 4.0]),
                wall("w-west", [0.0, 4.0], [0.0, 0.0]),
                wall("w-mid", [4.0, 0.0], [4.0, 4.0]),
            ],
            openings: vec![
                opening("door-mid", "w-mid", OpeningKind::Door, 1.0, 0.9),
                opening("door-entry", "w-east", OpeningKind::Door, 0.6, 1.0),
                opening("win", "w-south", OpeningKind::Window, 1.0, 1.2),
            ],
            furniture: vec![],
            zones: vec![],
        }
    }

    #[test]
    fn the_entry_door_is_the_only_exit_of_two_rooms() {
        let zones = exit_zones(&two_rooms()).expect("an apartment's layout");
        assert_eq!(zones.len(), 1, "the door between the rooms and the window are not exits: {zones:?}");
        assert_eq!((zones[0].id.as_str(), zones[0].kind), ("door-entry", ZoneKind::ApartmentExit));
        // Over the doorway: its reveal from the wall's far face (the 0.12 m
        // wall's centre line at x 8.0, its faces at 8.06 and 7.94), and 0.5 m
        // into the living room from the near face.
        near(&zones[0].polygon, &[[8.06, 0.6], [8.06, 1.6], [7.44, 1.6], [7.44, 0.6]]);
        // The doorway's middle on the centre line, and the way into the apartment.
        let e = &exits(&two_rooms()).unwrap()[0];
        assert_eq!((e.middle, e.inward), ([8.0, 1.1], [-1.0, 0.0]));
    }

    /// The same polygon to within 1e-5 m, corner by corner.
    fn near(got: &[[f32; 2]], want: &[[f32; 2]]) {
        assert_eq!(got.len(), want.len(), "{got:?}");
        for (p, q) in got.iter().zip(want) {
            assert!((p[0] - q[0]).abs() < 1e-5 && (p[1] - q[1]).abs() < 1e-5, "{got:?} is not {want:?}");
        }
    }

    #[test]
    fn a_second_door_out_of_the_apartment_is_a_second_exit() {
        let mut l = two_rooms();
        // A patio door in the bedroom's west wall (measured from its north end), y 0.40-1.30.
        l.openings.push(opening("door-patio", "w-west", OpeningKind::Door, 4.0 - 1.30, 0.9));
        let zones = exit_zones(&l).expect("an apartment's layout");
        let ids: Vec<&str> = zones.iter().map(|z| z.id.as_str()).collect();
        assert_eq!(ids, ["door-entry", "door-patio"]);
        assert_eq!(zones[0], exit_zones(&two_rooms()).unwrap()[0], "the entry's zone is unchanged");
        // Into the bedroom, on the wall's east side: the reveal from x -0.06, then 0.5 m in from x 0.06.
        assert_eq!(zones[1].kind, ZoneKind::ApartmentExit);
        near(&zones[1].polygon, &[[-0.06, 1.30], [-0.06, 0.40], [0.56, 0.40], [0.56, 1.30]]);
        let e = &exits(&l).unwrap()[1];
        assert!((e.middle[0]).abs() < 1e-6 && (e.middle[1] - 0.85).abs() < 1e-5 && e.inward == [1.0, 0.0], "{e:?}");
    }

    #[test]
    fn a_door_that_is_not_the_apartments_is_refused() {
        let mut l = two_rooms();
        l.openings.push(opening("door-x", "w-nowhere", OpeningKind::Door, 0.5, 0.9));
        let e = exit_zones(&l).unwrap_err();
        assert!(e.contains("door-x") && e.contains("w-nowhere"), "{e}");
        // A door in a wall with no room of the layout on either side (a shed beyond the garden).
        let mut l = two_rooms();
        l.walls.push(wall("w-shed", [10.0, 0.0], [10.0, 2.0]));
        l.openings.push(opening("door-shed", "w-shed", OpeningKind::Door, 0.5, 0.9));
        let e = exit_zones(&l).unwrap_err();
        assert!(e.contains("door-shed") && e.contains("no room"), "{e}");
        // A window on such a wall is no door: nothing to refuse.
        let mut l = two_rooms();
        l.walls.push(wall("w-shed", [10.0, 0.0], [10.0, 2.0]));
        l.openings.push(opening("win-shed", "w-shed", OpeningKind::Window, 0.5, 0.9));
        assert_eq!(exit_zones(&l).unwrap().len(), 1);
    }

    // Identity rules, through the product path from synthetic network outputs.

    use crate::spec::{GRID_W, KEYPOINTS, POSTURES, SEG_BACKGROUND, SEG_CLASSES, SEG_PERSON};

    /// A person region on the stride-4 grid: cells x0..x1 × y0..y1, a posture, a head peak.
    type Figure = (usize, usize, usize, usize, PerceivedPosture);

    fn outputs(people: &[Figure]) -> model::Outputs {
        let n = model::Outputs::cells();
        let mut o = model::Outputs {
            seg: vec![0.0; SEG_CLASSES.len() * n],
            posture: vec![0.0; POSTURES.len() * n],
            heat: vec![-8.0; KEYPOINTS.len() * n],
            depth: None,
        };
        for i in 0..n {
            o.seg[SEG_BACKGROUND * n + i] = 5.0;
        }
        for &(x0, y0, x1, y1, p) in people {
            for y in y0..y1 {
                for x in x0..x1 {
                    o.seg[SEG_PERSON * n + y * GRID_W + x] = 10.0;
                    o.posture[p.index() * n + y * GRID_W + x] = 4.0;
                }
            }
            o.heat[(y0 + 1) * GRID_W + (x0 + x1) / 2] = 3.0;
        }
        o
    }

    /// The night apartment's ceiling camera (its sensor spec).
    fn calib() -> Calibration {
        Calibration::from_hfov(320, 180, 102.0, [4.38, 0.12, 2.36], [-0.62, 0.55, -0.56])
    }

    /// A person standing at `at` whose keypoints are where the published
    /// shares of stature `h` put them, seen by `calib()`, each with
    /// confidence `conf[k]`; their region the one seg cell under the hips.
    fn upright_figure(at: [f32; 2], h: f32, conf: [f32; 14]) -> PersonDetection {
        let c = calib();
        let keypoints: Vec<[f32; 3]> = (0..14)
            .map(|k| {
                let z = UPRIGHT_SHARE_OF_STATURE[k].unwrap_or(0.5) * h;
                let (u, v) = c.project([at[0] as f64, at[1] as f64, z as f64]).expect("in view");
                [u as f32, v as f32, conf[k]]
            })
            .collect();
        let hips = keypoints[8];
        let cell = ((hips[1] as usize + spec::PAD_TOP) / spec::STRIDE) * GRID_W + hips[0] as usize / spec::STRIDE;
        PersonDetection { region: Region::new(vec![cell]), posture: PerceivedPosture::Standing, posture_confidence: 0.9, keypoints }
    }

    /// N-44's placement puts an upright person back where they stand, from
    /// whichever joint with a published height is sure: the hips, else the
    /// lowest of knees, wrists and elbows. Joints without a published height
    /// (head, neck, shoulders, ankles) are never used: with only those sure
    /// it falls to the depth, and with no depth to the torso plane. Any
    /// other posture is placed as `TorsoPlane`.
    #[test]
    fn the_upright_placement_puts_each_joint_at_its_published_height() {
        let mut p = perceiver(IdentityConfig::default());
        let h = 1.65;
        p.cfg.placement = Placement::Upright { stature_m: h };
        let at = [3.0, 2.5];
        let near = |q: (Option<[f32; 2]>, PlacedBy), by: PlacedBy| q.1 == by && q.0.is_some_and(|q| (q[0] - at[0]).hypot(q[1] - at[1]) < 0.01);
        let no_depth = outputs(&[]);
        let all = upright_figure(at, h, [0.9; 14]);
        assert!(near(p.position(&all, &no_depth), PlacedBy::Joint(8)), "the hips");
        let mut conf = [0.9; 14];
        conf[8] = 0.1;
        conf[9] = 0.1;
        assert!(near(p.position(&upright_figure(at, h, conf), &no_depth), PlacedBy::Joint(10)), "the knees, lowest of the rest");
        // Only unsourced joints sure: never placed by them.
        let mut unsourced = [0.1; 14];
        for k in [0, 1, 2, 3, 12, 13] {
            unsourced[k] = 0.9;
        }
        let d = upright_figure(at, h, unsourced);
        assert_eq!(p.position(&d, &no_depth), (p.torso_plane_position(&d), PlacedBy::TorsoPlane), "no depth: the torso plane");
        // Seated: the torso plane, as today.
        let mut seated = all.clone();
        seated.posture = PerceivedPosture::SittingInChair;
        assert_eq!(p.position(&seated, &no_depth), (p.torso_plane_position(&seated), PlacedBy::TorsoPlane));
        p.cfg.placement = Placement::Joints;
        assert_eq!(p.position(&all, &no_depth).1, PlacedBy::Joints);
        // P0 is unchanged; N-44's fix differs from it only by the placement, the bathroom-return rule and F5.
        let (head, fix) = (PerceptionConfig::p0(), n44_fix(h));
        assert_eq!(head.placement, Placement::TorsoPlane);
        assert!(!head.state.bathroom_return);
        assert!(head.identity.return_bathroom_m < 0.0 && head.identity.return_exit_m < 0.0, "F5 off in P0");
        assert_eq!(fix.placement, Placement::Upright { stature_m: h });
        assert!(fix.state.bathroom_return);
        assert_eq!((fix.identity.return_bathroom_m, fix.identity.return_exit_m), (RETURN_BATHROOM_M, RETURN_EXIT_M));
        let undo = PerceptionConfig { placement: head.placement, state: state::StateConfig { bathroom_return: false, ..fix.state }, identity: head.identity, ..fix };
        assert_eq!(undo, head);
    }

    /// The placement check (N-64's candidate P): a resident whose hips are
    /// not sure, and whose left knee is another person's 1.6 m away (a region
    /// grown over a carer's legs, E2-C e2c17 frame 1387), is placed by that
    /// knee without the check. With it, the knee lies far from the median of
    /// her sure joints, so she is placed by her own lowest joint within the
    /// check. A person whose joints agree is placed as before, and with the
    /// check off (P0, Part E3's cell) nothing changes.
    #[test]
    fn the_placement_check_drops_a_joint_far_from_the_persons_own_joints() {
        let mut p = perceiver(IdentityConfig::default());
        let h = 1.65;
        p.cfg.placement = Placement::Upright { stature_m: h };
        assert!(p.cfg.joint_check_m.is_infinite(), "off in this test's perceiver until set");
        assert_eq!(PerceptionConfig::default().joint_check_m, JOINT_CHECK_M, "on in the shipped default (R+P, E5.4)");
        let (at, other) = ([3.0, 2.5], [3.0, 4.1]);
        let mut conf = [0.9; 14];
        conf[8] = 0.1;
        conf[9] = 0.1;
        let mut d = upright_figure(at, h, conf);
        d.keypoints[10] = upright_figure(other, h, conf).keypoints[10];
        let no_depth = outputs(&[]);
        fn frame(p: &Perceiver, d: &PersonDetection, out: &model::Outputs) -> FrameDetections {
            let (pos, by) = p.position(d, out);
            FrameDetections { decoded: decode::Decoded { people: vec![d.clone()], walker: None, walkers: Vec::new(), robot: None }, positions: vec![pos], placed: vec![by] }
        }
        let near = |q: Option<[f32; 2]>, x: [f32; 2]| q.is_some_and(|q| (q[0] - x[0]).hypot(q[1] - x[1]) < 0.05);
        let mut off = frame(&p, &d, &no_depth);
        assert_eq!(off.placed[0], PlacedBy::Joint(10));
        assert!(near(off.positions[0], other), "without the check: the other person's knee {:?}", off.positions[0]);
        let before = off.clone();
        p.check_placements(&mut off);
        assert_eq!(off, before, "the check off: unchanged");
        p.cfg.joint_check_m = 1.0;
        let mut on = frame(&p, &d, &no_depth);
        p.check_placements(&mut on);
        assert_eq!(on.placed[0], PlacedBy::Joint(11), "her own right knee");
        assert!(near(on.positions[0], at), "with the check: where she stands {:?}", on.positions[0]);
        let mut agree = frame(&p, &upright_figure(at, h, conf), &no_depth);
        let before = agree.clone();
        p.check_placements(&mut agree);
        assert_eq!(agree, before, "joints that agree: as before");
    }

    /// The depth placement: with every depth cell under the person's region
    /// at the lens's range to a point 1 m up over where they stand, the
    /// median floor point lands within a few centimetres of it.
    #[test]
    fn the_depth_placement_takes_the_person_cells_measured_range() {
        let mut p = perceiver(IdentityConfig::default());
        p.cfg.placement = Placement::Upright { stature_m: 1.65 };
        let c = calib();
        let at = [3.0, 2.5];
        let body = [at[0] as f64, at[1] as f64, 1.0];
        let (u, v) = c.project(body).unwrap();
        let cell = ((v as usize + spec::PAD_TOP) / spec::STRIDE) * GRID_W + u as usize / spec::STRIDE;
        let d = PersonDetection { region: Region::new(vec![cell]), posture: PerceivedPosture::Walking, posture_confidence: 0.9, keypoints: vec![[0.0, 0.0, 0.1]; 14] };
        let range = ((body[0] - c.position[0]).powi(2) + (body[1] - c.position[1]).powi(2) + (body[2] - c.position[2]).powi(2)).sqrt();
        let mut out = outputs(&[]);
        out.depth = Some(vec![(range as f32).ln(); spec::DEPTH_GRID_W * spec::DEPTH_GRID_H]);
        let (q, by) = p.position(&d, &out);
        let q = q.expect("placed by its depth");
        assert_eq!(by, PlacedBy::Depth);
        assert!((q[0] - at[0]).hypot(q[1] - at[1]) < 0.05, "{q:?}");
        // No measured cell (a region in the padding rows above the image): the torso plane.
        let none = PersonDetection { region: Region::new(vec![10]), ..d.clone() };
        assert_eq!(p.depth_position(&none.region, &out), None);
        assert_eq!(p.position(&none, &out), (p.torso_plane_position(&none), PlacedBy::TorsoPlane));
    }

    /// The perceiver says how it placed each person of the frame, in the
    /// frame's order: one record per reported person, none for the rest.
    #[test]
    fn the_perceiver_says_how_it_placed_each_reported_person() {
        let mut p = perceiver(IdentityConfig::default());
        p.cfg.placement = Placement::Upright { stature_m: 1.65 };
        let two = outputs(&[(10, 10, 16, 22, PerceivedPosture::Standing), (50, 10, 56, 16, PerceivedPosture::SittingInChair)]);
        for i in 0..4 {
            let f = p.perceive_outputs(i as f32 * 0.2, &two);
            assert_eq!(p.placed_by().len(), f.people.len(), "frame {i}");
            for (q, by) in f.people.iter().zip(p.placed_by()) {
                let upright = matches!(q.posture, PerceivedPosture::Standing | PerceivedPosture::Walking);
                assert!(upright || *by == PlacedBy::TorsoPlane, "frame {i}: {q:?} {by:?}");
            }
        }
        assert!(!p.placed_by().is_empty(), "confirmed tracks are reported");
    }

    /// The centroid estimate is corrected by the place its raw position lies
    /// at, never by where the correction would move it: at the bedside place
    /// and 0.3 m beside it (a walker near but not at the place), corrected,
    /// with the place's bound; just outside the place, left as it is with the
    /// elsewhere bound, though its correction would have moved it inside.
    #[test]
    fn the_raw_estimate_picks_the_place_and_its_correction() {
        let room = RoomContext {
            bathroom_door: vec![[20.0, 20.0], [21.0, 20.0], [21.0, 21.0], [20.0, 21.0]],
            standing_at_bed: [1.3, 1.95],
            mattress_m: 0.55,
            initial_state: PersonState::LyingInBed,
            occluders: Vec::new(),
            aid_place_bounds: vec![[1.85, 1.9, 0.21, 0.18, -0.04]],
            aid_elsewhere_bound_m: Some(0.70),
            aid_place_gate: None,
        };
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6;
        let (p, b) = room.corrected_aid([2.03, 1.86]);
        assert!(near(p, [1.85, 1.90]) && b == Some(0.21), "{p:?} {b:?}");
        let (p, b) = room.corrected_aid([2.15, 1.90]);
        assert!(near(p, [1.97, 1.94]) && b == Some(0.21), "beside the place: {p:?} {b:?}");
        let outside = [1.85 + AID_PLACE_NEAR_M + 0.05, 1.9];
        let (p, b) = room.corrected_aid(outside);
        assert!(near(p, outside) && b == Some(0.70), "outside the place: {p:?} {b:?}");
        assert!((outside[0] - 0.18 - 1.85) < AID_PLACE_NEAR_M, "the correction would have moved it inside");
    }

    fn object(at: [f32; 2], cells: usize, bound: Option<f32>) -> PerceivedObject {
        PerceivedObject { bbox_px: [0.0; 4], area_px: (cells * crate::spec::STRIDE * crate::spec::STRIDE) as u32, position: Some(at), position_error_m: bound }
    }

    /// The 45b6af6 apt-7 window, the walker moved 0.6 m from the bedside: a
    /// 7-cell region 0.11 m from it and a 4-cell piece 0.65 m off. With the
    /// track on the piece (the big region dropped for a frame), the track
    /// keeps the larger region within reach, not the nearer piece; outside
    /// reach the largest of all; with no track the largest.
    #[test]
    fn the_track_keeps_the_largest_region_within_reach() {
        let (big, piece) = (object([2.48, 1.95], 7, Some(0.70)), object([1.79, 1.85], 4, Some(0.40)));
        let objects = [big.clone(), piece.clone()];
        assert_eq!(choose_walker(&objects, Some([1.79, 1.85]), 0.8), Some(big.clone()));
        assert_eq!(choose_walker(&objects, Some([5.0, 5.0]), 0.8), Some(big.clone()));
        assert_eq!(choose_walker(&objects, None, 0.8), Some(big.clone()));
        assert_eq!(choose_walker(&[piece.clone()], Some([2.48, 1.95]), 0.8), Some(piece));
        assert_eq!(choose_walker(&[], Some([2.48, 1.95]), 0.8), None);
    }

    /// Two walker regions the join left apart: each states at least its
    /// distance to the other plus the other's bound (a bound not stated
    /// counting as the elsewhere bound), so whichever is reported covers
    /// both. One region: as it is.
    #[test]
    fn walker_regions_left_apart_state_bounds_that_cover_one_another() {
        let (big, piece) = (object([2.48, 1.95], 7, Some(0.70)), object([1.79, 1.85], 4, None));
        let d = (2.48f32 - 1.79).hypot(1.95 - 1.85);
        let out = covering_bounds(vec![big.clone(), piece.clone()], Some(0.70));
        assert!((out[0].position_error_m.unwrap() - (d + 0.70)).abs() < 1e-5, "{out:?}");
        assert!((out[1].position_error_m.unwrap() - (d + 0.70)).abs() < 1e-5, "{out:?}");
        assert_eq!(covering_bounds(vec![big.clone()], Some(0.70)), vec![big]);
    }

    /// Mark a block of `w` × `h` walker cells around where the walker plane
    /// point `at` falls in the camera image.
    fn walker_block(o: &mut model::Outputs, at: [f32; 2], w: usize, h: usize) {
        use crate::spec::{PAD_TOP, SEG_WALKER, STRIDE};
        let n = model::Outputs::cells();
        let (u, v) = calib().project([at[0] as f64, at[1] as f64, WALKER_Z_M]).expect("in view");
        let (gx, gy) = ((u as usize) / STRIDE, (v as usize + PAD_TOP) / STRIDE);
        for y in gy - h / 2..gy - h / 2 + h {
            for x in gx - w / 2..gx - w / 2 + w {
                o.seg[SEG_BACKGROUND * n + y * GRID_W + x] = 0.0;
                o.seg[SEG_WALKER * n + y * GRID_W + x] = 10.0;
            }
        }
    }

    /// D-30's gate (`PlaceGate`) through the perceiver, the centroid
    /// estimate, at the bedside place of a gated calibration (6 cells, no
    /// person touching), its raw estimate where the place's steady error puts
    /// a walker at the place: a 6-cell region alone takes the place's
    /// correction and bound; a 4-cell fragment there, and the same 6 cells
    /// with the resident's box touching them, stay where the centroid puts
    /// them and state their fragment bound (wider than the elsewhere bound
    /// here). So does the whole walker 0.35 m beyond, its raw estimate still
    /// within `AID_PLACE_NEAR_M` of the place but its corrected one outside
    /// the row's bound. The same calibration ungated (robotsens-21's rule)
    /// gives all four the row.
    #[test]
    fn a_gated_place_row_takes_only_the_whole_walker_at_the_place_with_no_one_touching_it() {
        use crate::spec::{PAD_TOP, STRIDE};
        let row: [f32; 5] = [1.85, 1.9, 0.12, 0.17, -0.02];
        let raw_at_place = [row[0] + row[3], row[1] + row[4]];
        let beyond = [raw_at_place[0] + 0.35, raw_at_place[1]];
        assert!((beyond[0] - row[0]).hypot(beyond[1] - row[1]) < AID_PLACE_NEAR_M);
        let run = |at: [f32; 2], w: usize, h: usize, person: bool, gate: Option<PlaceGate>| {
            let (u, v) = calib().project([at[0] as f64, at[1] as f64, WALKER_Z_M]).expect("in view");
            let (gx, gy) = ((u as usize) / STRIDE, (v as usize + PAD_TOP) / STRIDE);
            // The resident lying in bed, their box's left edge on the walker block's right edge.
            let x0 = gx - w / 2 + w;
            let figures: Vec<Figure> = if person { vec![(x0, gy - h / 2, x0 + 3, gy - h / 2 + 4, PerceivedPosture::LyingInBed)] } else { Vec::new() };
            let mut out = outputs(&figures);
            walker_block(&mut out, at, w, h);
            let mut p = perceiver(IdentityConfig::default());
            p.cfg.walker.estimator = WalkerEstimator::Centroid;
            p.cfg.walker.hold = false;
            p.room.aid_place_bounds = vec![row];
            p.room.aid_elsewhere_bound_m = Some(0.73);
            p.room.aid_place_gate = gate;
            let mut last = None;
            for k in 0..6 {
                let f = p.perceive_outputs(1.0 + 0.2 * k as f32, &out);
                assert_eq!(f.people.len(), usize::from(person), "frame {k}: {:?}", f.people);
                last = f.walker;
            }
            let w = last.expect("a walker");
            (w.position.expect("placed"), w.position_error_m.expect("a bound"), w.area_px as usize / (STRIDE * STRIDE))
        };
        let gate = Some(PlaceGate { min_cells: 6, person_gap_px: 0.0 });
        let (whole, b_whole, n) = run(raw_at_place, 3, 2, false, gate);
        assert_eq!((n, b_whole), (6, 0.12), "the whole walker alone at the place takes the row");
        let (touched, b_touched, _) = run(raw_at_place, 3, 2, true, gate);
        assert!((touched[0] - row[3] - whole[0]).abs() < 1e-5 && (touched[1] - row[4] - whole[1]).abs() < 1e-5, "{touched:?} is the raw centroid of {whole:?}");
        let (_, b_frag, n) = run(raw_at_place, 2, 2, false, gate);
        assert_eq!(n, 4);
        let (_, b_beyond, n) = run(beyond, 3, 2, false, gate);
        assert_eq!(n, 6);
        for (what, b) in [("touched", b_touched), ("fragment", b_frag), ("beyond", b_beyond)] {
            assert!(b > 0.73 + 0.3, "{what}: the fragment bound {b} m covers the part's unseen height");
        }
        for (at, w, h, person) in [(raw_at_place, 3, 2, false), (raw_at_place, 3, 2, true), (raw_at_place, 2, 2, false), (beyond, 3, 2, false)] {
            assert_eq!(run(at, w, h, person, None).1, 0.12, "ungated {at:?} {w}x{h}, person {person}");
        }
    }

    /// The walker rules' Debug form names the seated hold and the join by fit
    /// only when on: the shipped default reads as the derived form of the
    /// rules before them, and the hold at `SEATED_HOLD_M_S` (with the join) as
    /// that form and the switches on.
    #[test]
    fn the_seated_hold_shows_in_a_configuration_only_when_on() {
        let w = PerceptionConfig::default().walker;
        assert!(w.hold_seated_m_s < 0.0 && !w.join_by_fit);
        let before = format!(
            "WalkerConfig {{ continuity_m: {:?}, hold: {:?}, estimator: {:?}, warm_start: {:?}, fit_memo: {:?} }}",
            w.continuity_m, w.hold, w.estimator, w.warm_start, w.fit_memo
        );
        assert_eq!(format!("{w:?}"), before);
        let on = WalkerConfig { hold_seated_m_s: SEATED_HOLD_M_S, ..w };
        let head = before.strip_suffix(" }").unwrap();
        assert_eq!(format!("{on:?}"), format!("{head}, hold_seated_m_s: {SEATED_HOLD_M_S:?} }}"));
        let joined = WalkerConfig { join_by_fit: true, ..on };
        assert_eq!(format!("{joined:?}"), format!("{head}, join_by_fit: true, hold_seated_m_s: {SEATED_HOLD_M_S:?} }}"));
    }

    /// K1's switch (`WalkerConfig::place_rows_at_rest`, D-30's rule 2) is off
    /// in the shipped default and in `WalkerConfig::OFF`, and a configuration
    /// names it only when on: the default's Debug form is the one before it.
    #[test]
    fn the_rows_at_rest_show_in_a_configuration_only_when_on() {
        let w = PerceptionConfig::default().walker;
        assert!(!w.place_rows_at_rest, "K1 off by default");
        assert!(!WalkerConfig::OFF.place_rows_at_rest, "K1 off with the walker rules off");
        let before = format!("{w:?}");
        assert!(!before.contains("place_rows_at_rest"), "off, the form before K1: {before}");
        let on = WalkerConfig { place_rows_at_rest: true, ..w };
        let head = before.strip_suffix(" }").unwrap();
        assert_eq!(format!("{on:?}"), format!("{head}, place_rows_at_rest: true }}"), "on, named last");
    }

    /// K1's rest test (`walker_at_rest`): at rest when each of the track's
    /// last `state::CONFIRM_FRAMES` frames (1.0 s at 5 Hz) placed the walker
    /// no farther from where it is now than `SEATED_HOLD_M_S` (0.2 m/s) times
    /// the time since the first of them. At 5 Hz, frames from 1.0 s and now
    /// at 2.0 s, that is 0.2 m: a frame exactly there is at rest, one an f32
    /// step farther (faster than 0.2 m/s) is not, whichever frame of the
    /// window it is. Only the window's frames count: one before it may lie
    /// anywhere, the window's first may not. Fewer frames than the window, or
    /// one of them with no estimate, is not at rest. Frames farther apart (a
    /// slower camera) span more time, so the walker may have gone farther.
    #[test]
    fn a_walker_is_at_rest_only_if_its_last_window_kept_within_the_seated_hold_speed() {
        let n = state::CONFIRM_FRAMES as usize;
        assert_eq!(n, 5, "the window: 1.0 s at 5 Hz");
        let (now, t) = ([0.0f32, 0.0], 2.0f32);
        let still: Vec<(f32, Option<[f32; 2]>)> = (0..n).map(|k| (1.0 + 0.2 * k as f32, Some(now))).collect();
        assert!(walker_at_rest(&still, t, now), "still through the window: at rest");
        assert!(!walker_at_rest(&still[1..], t, now), "4 frames, fewer than the window: not at rest");
        assert!(!walker_at_rest(&[], t, now), "no frame yet: not at rest");
        let reach = SEATED_HOLD_M_S * (t - 1.0);
        assert_eq!(reach, SEATED_HOLD_M_S, "0.2 m over the 1.0 s window");
        let beyond = f32::from_bits(reach.to_bits() + 1);
        let with = |k: usize, p: Option<[f32; 2]>| {
            let mut w = still.clone();
            w[k].1 = p;
            w
        };
        assert!(walker_at_rest(&with(0, Some([reach, 0.0])), t, now), "the window's first frame 0.2 m off (0.2 m/s): at rest");
        assert!(!walker_at_rest(&with(0, Some([beyond, 0.0])), t, now), "the window's first frame just beyond (faster): not at rest");
        assert!(walker_at_rest(&with(n - 1, Some([0.0, reach])), t, now), "its last frame 0.2 m off: at rest");
        assert!(!walker_at_rest(&with(n - 1, Some([0.0, beyond])), t, now), "its last frame just beyond: not at rest");
        assert!(!walker_at_rest(&with(2, None), t, now), "a frame of the window with no estimate: not at rest");
        let mut longer = vec![(0.8f32, Some([1.0f32, 0.0]))];
        longer.extend(still.iter().copied());
        assert!(walker_at_rest(&longer, t, now), "a frame before the window, 1 m off, does not count");
        longer[1].1 = Some([1.0, 0.0]);
        assert!(!walker_at_rest(&longer, t, now), "the window's first frame 1 m off does");
        // Frames 0.4 s apart: the window spans 0.0-2.0 s, so 0.4 m.
        let slow: Vec<(f32, Option<[f32; 2]>)> = (0..n).map(|k| (0.4 * k as f32, Some(now))).collect();
        let mut s = slow.clone();
        s[0].1 = Some([0.3, 0.0]);
        assert!(walker_at_rest(&s, t, now), "0.3 m over 2.0 s: at rest");
        s[0].1 = Some([0.41, 0.0]);
        assert!(!walker_at_rest(&s, t, now), "0.41 m over 2.0 s: not at rest");
    }

    /// A raw estimate within `AID_PLACE_NEAR_M` of more than one place takes
    /// the nearest place's row, and on an exact tie the row first in the
    /// table, whatever the bounds (`RoomContext::aid_place_at`: the landed
    /// rule K2 keeps, D-30's rule 2). The radius is inclusive: 0.6 m is at
    /// the place, an f32 step beyond is not.
    #[test]
    fn a_raw_estimate_near_two_places_takes_the_nearest_row_and_on_a_tie_the_first() {
        let mut room = perceiver(IdentityConfig::default()).room;
        let (a, b) = ([0.5f32, 0.0, 0.10, 0.0, 0.0], [-0.5f32, 0.0, 0.30, 0.0, 0.0]);
        room.aid_place_bounds = vec![a, b];
        assert_eq!(room.aid_place_at([0.1, 0.0]), Some(a), "0.4 m from the first, 0.6 m from the second: the nearest");
        assert_eq!(room.aid_place_at([-0.1, 0.0]), Some(b), "the nearest, listed second");
        assert_eq!(room.aid_place_at([0.0, 0.0]), Some(a), "a tie: the first row, not the larger bound");
        room.aid_place_bounds = vec![b, a];
        assert_eq!(room.aid_place_at([0.0, 0.0]), Some(b), "a tie, the rows the other way round: the first row");
        assert_eq!(room.aid_place_at([0.1, 0.0]), Some(a), "the nearest, whatever the order");
        let edge = [AID_PLACE_NEAR_M, 0.0, 0.2, 0.0, 0.0];
        room.aid_place_bounds = vec![edge];
        assert_eq!(room.aid_place_at([0.0, 0.0]), Some(edge), "exactly the radius off: at the place");
        room.aid_place_bounds = vec![[f32::from_bits(AID_PLACE_NEAR_M.to_bits() + 1), 0.0, 0.2, 0.0, 0.0]];
        assert_eq!(room.aid_place_at([0.0, 0.0]), None, "an f32 step beyond the radius: elsewhere");
    }

    /// K1 through the perceiver (ungated table, the centroid estimate, no
    /// hold). The walker is parked where its raw estimate lies at a place
    /// whose row corrects it by 0.30 m, more than the 0.2 m the rest test
    /// allows, so the test must judge the raw estimate: were it the reported
    /// one, a row taken would undo itself the next frame. With K1 on, the
    /// first `CONFIRM_FRAMES` frames state the elsewhere bound at the raw
    /// estimate, and from then on the row, every frame. Moved 0.35 m in one
    /// frame, still within the place's radius, the walker loses the row for
    /// `CONFIRM_FRAMES` frames, then has it again; one frame with no walker
    /// does the same. Off, the row in every frame with a walker, moved or not.
    #[test]
    fn with_rows_at_rest_a_place_row_applies_only_once_the_walker_kept_still_through_the_window() {
        let n = state::CONFIRM_FRAMES as usize;
        let place = [3.2f32, 1.6];
        let row = [place[0], place[1], 0.21, 0.30, 0.0];
        let (here, there) = ([place[0] + 0.30, place[1]], [place[0] + 0.30, place[1] + 0.35]);
        let make = |on: bool, rows: Vec<[f32; 5]>| {
            let mut p = perceiver(IdentityConfig::default());
            p.cfg.walker.estimator = WalkerEstimator::Centroid;
            p.cfg.walker.hold = false;
            p.cfg.walker.place_rows_at_rest = on;
            p.room.aid_place_bounds = rows;
            p.room.aid_elsewhere_bound_m = Some(0.70);
            p
        };
        // Parked 8 frames, moved for 8, gone for 1, back (moved) for 8.
        let script: Vec<Option<[f32; 2]>> = [vec![Some(here); 8], vec![Some(there); 8], vec![None], vec![Some(there); 8]].concat();
        let frame = |q: Option<[f32; 2]>| {
            let mut o = outputs(&[]);
            if let Some(q) = q {
                walker_block(&mut o, q, 3, 2);
            }
            o
        };
        let run = |p: &mut Perceiver| -> Vec<Option<([f32; 2], f32)>> {
            script.iter().enumerate().map(|(k, q)| p.perceive_outputs(1.0 + 0.2 * k as f32, &frame(*q)).walker.map(|w| (w.position.expect("placed"), w.position_error_m.expect("a bound")))).collect()
        };
        let raw = run(&mut make(false, Vec::new()));
        let (raw_here, raw_there) = (raw[0].expect("seen").0, raw[8].expect("seen").0);
        let off = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        assert!(off(raw_here, place) <= AID_PLACE_NEAR_M && off(raw_there, place) <= AID_PLACE_NEAR_M, "both at the place: {raw_here:?}, {raw_there:?}");
        assert!(off(raw_here, raw_there) > SEATED_HOLD_M_S + 0.05, "the move is more than the window's 0.2 m: {raw_here:?} to {raw_there:?}");
        // Frames with the row: off, every frame with a walker; on, those whose last n frames were where it is.
        let rows_on: Vec<bool> = (0..script.len()).map(|k| script[k].is_some() && k >= n && script[k - n..k].iter().all(|q| *q == script[k])).collect();
        for (on, expect) in [(false, script.iter().map(Option::is_some).collect::<Vec<_>>()), (true, rows_on)] {
            let got = run(&mut make(on, vec![row]));
            for (k, (g, r)) in got.iter().zip(&raw).enumerate() {
                let (Some((at, bound)), Some((raw_at, _))) = (g, r) else {
                    assert!(g.is_none() && r.is_none() && script[k].is_none(), "K1 {on}, frame {k}: a walker only when one is seen");
                    continue;
                };
                if expect[k] {
                    assert_eq!(*bound, 0.21, "K1 {on}, frame {k}: the row's bound");
                    assert!(off(*at, [raw_at[0] - 0.30, raw_at[1]]) < 1e-6, "K1 {on}, frame {k}: the row's correction, {at:?} from {raw_at:?}");
                } else {
                    assert_eq!(*bound, 0.70, "K1 {on}, frame {k}: the elsewhere bound, no row");
                    assert_eq!(at, raw_at, "K1 {on}, frame {k}: the raw estimate, no correction");
                }
            }
        }
    }

    /// K1 under a gated table (D-30's gate): the whole walker alone at the
    /// place takes the row only once at rest; before that it states the gate's
    /// fragment bound, as a region no row takes. Off, the row from the first
    /// frame.
    #[test]
    fn with_rows_at_rest_a_gated_place_row_also_waits_for_the_window() {
        let n = state::CONFIRM_FRAMES as usize;
        let row: [f32; 5] = [1.85, 1.9, 0.12, 0.17, -0.02];
        let raw_at_place = [row[0] + row[3], row[1] + row[4]];
        let mut o = outputs(&[]);
        walker_block(&mut o, raw_at_place, 3, 2);
        for on in [false, true] {
            let mut p = perceiver(IdentityConfig::default());
            p.cfg.walker.estimator = WalkerEstimator::Centroid;
            p.cfg.walker.hold = false;
            p.cfg.walker.place_rows_at_rest = on;
            p.room.aid_place_bounds = vec![row];
            p.room.aid_elsewhere_bound_m = Some(0.73);
            p.room.aid_place_gate = Some(PlaceGate { min_cells: 6, person_gap_px: 0.0 });
            for k in 0..n + 3 {
                let b = p.perceive_outputs(1.0 + 0.2 * k as f32, &o).walker.expect("a walker").position_error_m.expect("a bound");
                if !on || k >= n {
                    assert_eq!(b, 0.12, "K1 {on}, frame {k}: the row");
                } else {
                    assert!(b > 0.73 + 0.3, "K1 {on}, frame {k}: the fragment bound {b} m, no row");
                }
            }
        }
    }

    /// K1's window goes into the simulator's checkpoint (sim-checkpoint): a
    /// perceiver restored part-way through it takes the row on the same frame
    /// as the original, the window's first full frame.
    #[cfg(feature = "sim-checkpoint")]
    #[test]
    fn a_restored_perceiver_keeps_the_rows_at_rest_window() {
        let n = state::CONFIRM_FRAMES as usize;
        let mut o = outputs(&[]);
        walker_block(&mut o, [3.5, 1.6], 3, 2);
        let make = || {
            let mut p = perceiver(IdentityConfig::default());
            p.cfg.walker.estimator = WalkerEstimator::Centroid;
            p.cfg.walker.hold = false;
            p.cfg.walker.place_rows_at_rest = true;
            p.room.aid_place_bounds = vec![[3.2, 1.6, 0.21, 0.30, 0.0]];
            p.room.aid_elsewhere_bound_m = Some(0.70);
            p
        };
        let mut a = make();
        for k in 0..3 {
            a.perceive_outputs(1.0 + 0.2 * k as f32, &o);
        }
        let mut b = make();
        b.import_state(a.export_state());
        for k in 3..n + 3 {
            let t = 1.0 + 0.2 * k as f32;
            let (wa, wb) = (a.perceive_outputs(t, &o).walker, b.perceive_outputs(t, &o).walker);
            assert_eq!(wa.as_ref().and_then(|w| w.position_error_m), Some(if k >= n { 0.21 } else { 0.70 }), "the original, frame {k}");
            assert_eq!(wb, wa, "restored, frame {k}");
        }
    }

    /// The warm start through the perceiver (WalkerConfig::warm_start): a
    /// parked walker seen on six frames gets the full search first, then the
    /// warm path, and the walker is placed and bounded as the full search
    /// places it. Off (the default), no warm fit is made or recorded.
    #[test]
    fn the_warm_start_places_a_parked_walker_as_the_full_search_does() {
        let mut out = outputs(&[]);
        walker_block(&mut out, [3.2, 1.6], 4, 3);
        let mut off = perceiver(IdentityConfig::default());
        let mut on = perceiver(IdentityConfig::default());
        on.cfg.walker.warm_start = true;
        for k in 0..6 {
            let t = 1.0 + 0.2 * k as f32;
            let (a, b) = (off.perceive_outputs(t, &out).walker, on.perceive_outputs(t, &out).walker);
            let (a, b) = (a.expect("a walker, off"), b.expect("a walker, on"));
            let (pa, pb) = (a.position.expect("placed"), b.position.expect("placed"));
            assert!((pa[0] - pb[0]).hypot(pa[1] - pb[1]) < 0.02, "frame {k}: {pa:?} against {pb:?}");
            assert!((a.position_error_m.unwrap_or(0.0) - b.position_error_m.unwrap_or(0.0)).abs() < 0.02, "frame {k}: {a:?} against {b:?}");
            let path = on.walker_fits().first().map(|f| f.2);
            assert_eq!(path, Some(if k == 0 { walker::FitPath::FullNoLast } else { walker::FitPath::Warm }), "frame {k}");
        }
        let paths = on.walker_fit_paths();
        assert_eq!((paths[0], paths[1]), ((walker::FitPath::Warm, 5), (walker::FitPath::FullNoLast, 1)));
        assert!(off.walker_fits().is_empty() && off.walker_fit_paths().iter().all(|(_, n)| *n == 0), "off: no warm fit recorded");
    }

    /// What the warm-start evaluation compares a warm fit by: the full search
    /// on the same region (`walker_full_fit`) and the estimator's estimate for
    /// a given fit (`walker_estimate`). For a lone parked walker's first frame
    /// (a full search) they give the fit and the walker the perceiver reports;
    /// with no fit, Auto takes the centroid.
    #[test]
    fn the_walker_estimate_of_a_fit_is_what_the_perceiver_reports() {
        let mut out = outputs(&[]);
        walker_block(&mut out, [3.2, 1.6], 4, 3);
        let mut p = perceiver(IdentityConfig::default());
        p.cfg.walker.warm_start = true;
        let w = p.perceive_outputs(1.0, &out).walker.expect("a walker");
        assert_eq!(p.walker_joined(), 1);
        let (r, f, path) = p.walker_fits()[0].clone();
        assert_eq!((path, p.walker_full_fit(&r)), (walker::FitPath::FullNoLast, Some(f)));
        let e = p.walker_estimate(&r, true, Some(f)).expect("an estimate");
        assert_eq!((Some(e.position), e.bound_m), (w.position, w.position_error_m));
        assert_eq!(p.walker_estimate(&r, true, None).map(|e| e.source), Some(WalkerSource::Centroid));
    }

    /// `robot_hides_aid_m()` from vigil-hw's geometry: the robot's bumper
    /// band is its outermost part, and the sum is the 0.797 m its doc states.
    #[test]
    fn the_robot_reach_is_the_bumper_the_walker_corner_and_the_hold_bound() {
        let robot = vigil_hw::RobotDesign::DEFAULT;
        assert!(robot.bumper_radius >= robot.base_radius && robot.bumper_radius >= robot.head_radius, "the bumper is the outermost part");
        assert!((robot_hides_aid_m() - 0.797).abs() < 5e-4, "{} m", robot_hides_aid_m());
    }

    /// The fit memo (WalkerConfig::fit_memo): a parked walker's region repeats
    /// and is answered from the memo; moved, its region differs and misses it,
    /// so it is fitted afresh. Every frame's walker is exactly what the
    /// perceiver without the memo reports.
    #[test]
    fn the_fit_memo_spares_a_repeated_region_and_misses_a_changed_one() {
        let (mut parked, mut moved) = (outputs(&[]), outputs(&[]));
        walker_block(&mut parked, [3.2, 1.6], 4, 3);
        walker_block(&mut moved, [3.5, 1.6], 4, 3);
        let mut with = perceiver(IdentityConfig::default());
        let mut without = perceiver(IdentityConfig::default());
        assert!(with.cfg.walker.fit_memo, "on by default");
        without.cfg.walker.fit_memo = false;
        let frames = [&parked, &parked, &parked, &moved, &moved];
        let mut counts = Vec::new();
        for (k, out) in frames.iter().enumerate() {
            let t = 1.0 + 0.2 * k as f32;
            let (a, b) = (with.perceive_outputs(t, out).walker, without.perceive_outputs(t, out).walker);
            assert_eq!(a, b, "frame {k}: the memo changes nothing");
            counts.push(with.walker_memo_counts());
        }
        // (hits, searches) after each frame: a search, two hits, a search (moved), a hit.
        assert_eq!(counts, vec![(0, 1), (1, 1), (2, 1), (2, 2), (3, 2)]);
        assert_eq!(without.walker_memo_counts(), (0, 0), "off: no memo kept");
    }

    /// A perceiver whose room has one aid place at `place` (bound 0.21, no
    /// correction) and the elsewhere bound 0.70.
    fn perceiver_with_place(place: [f32; 2]) -> Perceiver {
        let mut p = perceiver(IdentityConfig::default());
        p.room.aid_place_bounds = vec![[place[0], place[1], 0.21, 0.0, 0.0]];
        p.room.aid_elsewhere_bound_m = Some(0.70);
        p
    }

    /// `perceiver_with_place(place)` with `occluders`, set up in the frame
    /// that places the room's own frame by `f`: its calibration and room
    /// moved there, then told where its room frame is (`set_room_frame`).
    fn perceiver_set_up(f: RoomFrame, place: [f32; 2], occluders: &[walker::Occluder]) -> Perceiver {
        let mut p = perceiver_with_place(place);
        p.room.occluders = occluders.to_vec();
        let (s, c) = f.yaw_rad.sin_cos();
        let dir = |v: [f64; 3]| [c * v[0] - s * v[1], s * v[0] + c * v[1], v[2]];
        let at = |q: [f32; 2]| {
            let r = f.to_setup([q[0] as f64, q[1] as f64]);
            [r[0] as f32, r[1] as f32]
        };
        let k = p.calib;
        let o = f.to_setup([k.position[0], k.position[1]]);
        p.calib = Calibration { position: [o[0], o[1], k.position[2]], axis: dir(k.axis), right: dir(k.right), down: dir(k.down), ..k };
        p.room.bathroom_door = p.room.bathroom_door.iter().map(|q| at(*q)).collect();
        p.room.standing_at_bed = at(p.room.standing_at_bed);
        p.room.occluders = p.room.occluders.iter().map(|o| walker::Occluder { centre: at(o.centre), yaw: (o.yaw as f64 + f.yaw_rad) as f32, ..*o }).collect();
        p.room.aid_place_bounds = p
            .room
            .aid_place_bounds
            .iter()
            .map(|b| {
                let (q, d) = (at([b[0], b[1]]), dir([b[3] as f64, b[4] as f64, 0.0]));
                [q[0], q[1], b[2], d[0] as f32, d[1] as f32]
            })
            .collect();
        p.set_room_frame(f);
        p
    }

    /// N-55, through the perceiver: set up in another frame (a half turn
    /// about apt-5's origin and three other placements), told where its
    /// room's own frame is, it places the walker of the same network outputs
    /// where the perceiver set up in the room's own frame does, within
    /// 1e-5 m, with the same bound; with and without furniture.
    #[test]
    fn the_walker_is_placed_the_same_whatever_frame_the_perceiver_is_set_up_in() {
        let place = [3.2, 1.6];
        let furniture = [
            walker::Occluder { centre: [2.2, 0.55], size: [0.8, 0.8, 0.9], yaw: 0.0 },
            walker::Occluder { centre: [3.35, 0.8], size: [0.5, 0.5, 0.6], yaw: 0.0 },
        ];
        let frames = [
            RoomFrame::new([19.4, 4.72], std::f64::consts::PI).unwrap(),
            RoomFrame::new([5.0, -2.0], 0.3).unwrap(),
            RoomFrame::new([-3.0, 11.0], 1.7).unwrap(),
            RoomFrame::new([40.0, 7.0], -2.2).unwrap(),
        ];
        let blocks: [([f32; 2], usize, usize); 4] = [(place, 3, 3), ([2.85, 1.15], 4, 3), ([1.85, 1.9], 2, 2), ([3.4, 0.9], 3, 2)];
        let mut checked = 0;
        for occluders in [&[][..], &furniture[..]] {
            for &(at, w, h) in &blocks {
                let mut o = outputs(&[]);
                walker_block(&mut o, at, w, h);
                let a = perceiver_set_up(RoomFrame::IDENTITY, place, occluders).perceive_outputs(1.0, &o).walker.expect("placed");
                let pa = a.position.expect("a position");
                for f in frames {
                    let b = perceiver_set_up(f, place, occluders).perceive_outputs(1.0, &o).walker.expect("placed");
                    let pb = b.position.expect("a position");
                    let back = f.to_room([pb[0] as f64, pb[1] as f64]);
                    let off = (back[0] - pa[0] as f64).hypot(back[1] - pa[1] as f64);
                    let bound = (b.position_error_m.unwrap_or(-1.0) - a.position_error_m.unwrap_or(-1.0)).abs();
                    assert!(off <= 1e-5 && bound <= 1e-5, "{f:?}, block at {at:?}: {off:e} m off, bounds {:?} vs {:?}", b.position_error_m, a.position_error_m);
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 2 * 4 * 4);
    }

    /// The bedside misses of the 45b6af6 moved windows, through the product
    /// path from synthetic network outputs: the walker is seen at its place
    /// (one region, the place's bound), out of view for a while (the robot
    /// in front of it), then back 0.7 m away in two pieces (the night's were
    /// 0.70 m apart), the smaller lying at the old place. Whichever region is
    /// reported, its bound covers the walker's true position, and is wider
    /// than the place's.
    #[test]
    fn a_walker_moved_while_out_of_view_and_seen_in_pieces_is_not_placed_by_the_piece() {
        let place = [3.2, 1.6];
        let moved = [place[0] + 0.7, place[1]];
        let mut p = perceiver_with_place(place);
        let empty = || outputs(&[]);
        let mut at_place = empty();
        walker_block(&mut at_place, place, 3, 3);
        let f = p.perceive_outputs(1.0, &at_place);
        let w = f.walker.expect("the walker at its place");
        assert_eq!(w.position_error_m, Some(0.21), "one region at the place: {w:?}");
        for k in 0..20 {
            let f = p.perceive_outputs(1.2 + 0.2 * k as f32, &empty());
            assert!(f.walker.is_none() || f.walker.as_ref().is_some_and(|w| w.position_error_m != Some(0.0)));
        }
        let mut pieces = empty();
        walker_block(&mut pieces, moved, 3, 3);
        walker_block(&mut pieces, place, 2, 2);
        // For one frame the network marks only the small piece (as at 34 s in
        // apt-7): the track moves to it, and must leave it once the big one is back.
        let mut piece_only = empty();
        walker_block(&mut piece_only, place, 2, 2);
        for k in 0..10 {
            let t = 6.0 + 0.2 * k as f32;
            if k == 3 {
                p.perceive_outputs(t, &piece_only);
                continue;
            }
            let f = p.perceive_outputs(t, &pieces);
            let w = f.walker.expect("a walker");
            let (q, b) = (w.position.expect("placed"), w.position_error_m.expect("a bound"));
            assert!((q[0] - moved[0]).hypot(q[1] - moved[1]) <= b, "frame {k}: reported {q:?} ± {b} m, truly {moved:?}");
            assert!(b > 0.21, "frame {k}: the place's bound for a frame with two regions");
        }
    }

    fn perceiver(identity: IdentityConfig) -> Perceiver {
        let path = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../perception/models/vigilnet_int8.onnx"
        ));
        let model = Model::load(path).expect("the deployed model");
        let info = ModelInfo::for_model(path).expect("its sidecar");
        let room = RoomContext {
            bathroom_door: vec![[20.0, 20.0], [21.0, 20.0], [21.0, 21.0], [20.0, 21.0]],
            standing_at_bed: [1.2, 2.0],
            mattress_m: 0.55,
            initial_state: PersonState::LyingInBed,
            occluders: Vec::new(),
            aid_place_bounds: Vec::new(),
            aid_elsewhere_bound_m: None,
            aid_place_gate: None,
        };
        // The rule tests build on P0, the base each rule was added to.
        let cfg = PerceptionConfig {
            identity,
            ..PerceptionConfig::p0()
        };
        Perceiver::with_config(model, info, calib(), room, cfg)
    }

    const ON: IdentityConfig = IdentityConfig {
        hold_s: 5.0,
        handover_px: 64.0,
        door_staff_m: 1.0,
        return_bathroom_m: -1.0,
        return_exit_m: -1.0,
        companion: CompanionRule::OFF,
        hold_allowance: HoldAllowance::OFF,
        joint_frames: 0,
        stay_drops_identity: false,
        floor_guard: FloorGuard::Off,
    };

    /// The default perceiver with the floor-exit rule off: as it was on the 1bb1546 night.
    fn before() -> Perceiver {
        let mut p = perceiver(IdentityConfig::default());
        p.cfg.state.floor_exit = false;
        p.filter = state::StateFilter::with_config(p.room.initial_state, p.cfg.state);
        p
    }

    fn box_x0(f: &PerceptionFrame, role: Role) -> Vec<f32> {
        f.people.iter().filter(|p| p.role == role).map(|p| p.bbox_px[0]).collect()
    }

    #[test]
    fn a_carer_walking_between_the_camera_and_a_fallen_resident_does_not_take_their_identity() {
        // apt-1 of the 1bb1546 night, 216.4-219 s, on the grid: the resident
        // lies on the floor 0.8 m from the bathroom door; a carer walks in
        // beside them (both seen), then in front of them (one figure, nearer
        // the carer's track: the resident's track misses), then kneels beside
        // them (the resident seen again), then stands up.
        let walk = PerceivedPosture::Walking;
        let lying = (30, 24, 40, 28, PerceivedPosture::LyingOnFloor);
        let mut frames = at(0.0, 20, vec![lying]);
        frames.extend(at(4.0, 2, vec![lying, (50, 20, 54, 32, walk)]));
        frames.extend(at(4.4, 8, vec![(42, 20, 46, 32, walk)]));
        frames.extend(at(6.0, 10, vec![lying, (44, 22, 48, 30, PerceivedPosture::SittingOnFloor)]));
        frames.extend(at(8.0, 10, vec![lying, (44, 20, 48, 32, walk)]));
        let p = run(&mut perceiver(IdentityConfig::default()), &frames[..5])[4].people[0].position.unwrap();
        let door = |q: &mut Perceiver| {
            let (x, y) = (p[0] + 1.0, p[1]);
            q.room.bathroom_door = vec![[x - 0.2, y - 0.2], [x + 0.2, y - 0.2], [x + 0.2, y + 0.2], [x - 0.2, y + 0.2]];
            assert!((q.room.dist_to_bathroom_door(p) - 0.8).abs() < 1e-4);
        };
        let mut a = perceiver(IdentityConfig::default());
        door(&mut a);
        let after = run(&mut a, &frames);
        // From the resident's floor state on, it stays on the floor, and the
        // carer's figures (every box right of the resident's) are never the resident.
        for f in after.iter().skip(3) {
            assert_eq!(f.resident_state, PersonState::LyingOnFloor, "at {:.1} s", f.t);
            assert!(box_x0(f, Role::Resident).iter().all(|x| *x == 120.0), "at {:.1} s: {:?}", f.t, f.people);
        }
        // Before the rule the carer took the identity and their walking became
        // the resident's (or, hidden near the door, the resident went "into the bathroom").
        let mut b = before();
        door(&mut b);
        let night = run(&mut b, &frames);
        assert!(night.iter().any(|f| f.resident_state == PersonState::Walking), "the night's failure");
        assert!(night.iter().any(|f| box_x0(f, Role::Resident).iter().any(|x| *x > 160.0)));
    }

    #[test]
    fn a_resident_hidden_by_the_carer_beside_the_bathroom_door_is_not_in_the_bathroom() {
        // Lying 0.8 m from the bathroom door, hidden 0.8 s by a carer's figure
        // that is not nearer them than the hand-over radius: held on the floor.
        let lying = (30, 24, 40, 28, PerceivedPosture::LyingOnFloor);
        let carer = (60, 20, 64, 32, PerceivedPosture::Walking);
        let mut frames = at(0.0, 10, vec![lying]);
        frames.extend(at(2.0, 10, vec![lying, carer]));
        frames.extend(at(4.0, 4, vec![carer]));
        frames.extend(at(4.8, 5, vec![lying, carer]));
        let p = run(&mut perceiver(IdentityConfig::default()), &frames[..5])[4]
            .people
            .iter()
            .find(|q| q.role == Role::Resident)
            .and_then(|q| q.position)
            .unwrap();
        let door = vec![[p[0] + 0.8, p[1] - 0.2], [p[0] + 1.2, p[1] - 0.2], [p[0] + 1.2, p[1] + 0.2], [p[0] + 0.8, p[1] + 0.2]];
        let mut a = perceiver(IdentityConfig::default());
        a.room.bathroom_door = door.clone();
        assert!(run(&mut a, &frames).iter().skip(3).all(|f| f.resident_state == PersonState::LyingOnFloor));
        let mut b = before();
        b.room.bathroom_door = door;
        assert!(run(&mut b, &frames).iter().any(|f| f.resident_state == PersonState::InBathroom));
    }

    /// N-46: while the resident is in the bathroom, a figure that appears
    /// elsewhere in the room (a carer coming in, a false detection) took their
    /// identity and ended the stay. With the return rule only a figure first
    /// placed at the bathroom door may: the other stays staff and the stay
    /// holds until the resident comes out. Without it (HEAD's default), the
    /// other figure ends the stay.
    #[test]
    fn the_return_rule_lets_only_a_figure_from_the_bathroom_door_end_a_stay() {
        let elsewhere = (10, 10, 14, 22, PerceivedPosture::Walking);
        let at_door = (50, 14, 54, 26, PerceivedPosture::Walking);
        let placed = |fig| run(&mut perceiver(IdentityConfig::default()), &at(0.0, 3, vec![fig]))[2].people[0].position.unwrap();
        let (pd, pe) = (placed(at_door), placed(elsewhere));
        let door = vec![[pd[0] - 0.1, pd[1] - 0.1], [pd[0] + 0.1, pd[1] - 0.1], [pd[0] + 0.1, pd[1] + 0.1], [pd[0] - 0.1, pd[1] + 0.1]];
        let r = 0.5;
        assert!(polygon_distance(&door, pe) > 2.0 * r, "the other figure is well away from the door: {pe:?} {pd:?}");
        let mut frames = at(0.0, 12, vec![elsewhere]);
        frames.extend(at(2.4, 12, vec![elsewhere, at_door]));
        let in_bathroom = |identity: IdentityConfig| {
            let mut p = perceiver(identity);
            p.room.bathroom_door = door.clone();
            p.filter = state::StateFilter::with_config(PersonState::InBathroom, p.cfg.state);
            run(&mut p, &frames)
        };
        let is_other = |q: &&PerceivedPerson| q.bbox_px[0] == (elsewhere.0 * 4) as f32;
        let on = in_bathroom(IdentityConfig { return_bathroom_m: r, ..IdentityConfig::default() });
        assert!(on[..12].iter().all(|f| f.resident_state == PersonState::InBathroom), "the stay holds while only the other figure is seen");
        assert!(on.iter().flat_map(|f| &f.people).filter(is_other).all(|q| q.role == Role::Staff), "the other figure never takes the identity");
        assert!(on[12..].iter().flat_map(|f| &f.people).any(|q| q.role == Role::Resident), "the figure from the door is the resident");
        assert_ne!(on.last().unwrap().resident_state, PersonState::InBathroom, "and their return ends the stay");
        let off = in_bathroom(IdentityConfig::default());
        assert!(off[..12].iter().any(|f| f.resident_state != PersonState::InBathroom), "without the rule the other figure ends the stay (N-46)");
    }

    /// F7 (Part E2's (a)): `n44_fix_with` narrows the return rule's bathroom
    /// reach. A figure that appears during the stay 1.1 m from the bathroom
    /// door zone, inside F5's 1.5 m (`n44_fix`, before F7) and outside F7's
    /// registered 0.900 m: before, it takes the identity and ends the stay;
    /// with F7, it stays staff and the stay holds. (1) beyond the reach: no;
    /// (2) within it: yes (the same figure under the wider reach).
    #[test]
    fn f7_lets_no_figure_first_placed_beyond_its_reach_take_the_identity_during_a_stay() {
        let h = POPULATION_STATURE_M.unwrap();
        let fig = (10, 10, 14, 22, PerceivedPosture::Walking);
        let pe = run(&mut perceiver(IdentityConfig::default()), &at(0.0, 3, vec![fig]))[2].people[0].position.unwrap();
        // The door zone: a 0.2 m square 1.1 m from the figure's placement (its near edge).
        let c = [pe[0] + 1.2, pe[1]];
        let door = vec![[c[0] - 0.1, c[1] - 0.1], [c[0] + 0.1, c[1] - 0.1], [c[0] + 0.1, c[1] + 0.1], [c[0] - 0.1, c[1] + 0.1]];
        let d = polygon_distance(&door, pe);
        assert!((d - 1.1).abs() < 1e-3 && F7_RETURN_BATHROOM_M < d && d < RETURN_BATHROOM_M, "{d}");
        let frames = at(0.0, 24, vec![fig]);
        let stay = |identity: IdentityConfig| {
            let mut p = perceiver(identity);
            p.room.bathroom_door = door.clone();
            p.filter = state::StateFilter::with_config(PersonState::InBathroom, p.cfg.state);
            run(&mut p, &frames)
        };
        let before = stay(n44_fix(h).identity);
        assert!(before.iter().flat_map(|f| &f.people).any(|q| q.role == Role::Resident), "before F7 (F5's 1.5 m) the figure takes the identity");
        assert!(before.iter().any(|f| f.resident_state != PersonState::InBathroom), "and ends the stay");
        let after = stay(n44_fix_with(h, F7_RETURN_BATHROOM_M).identity);
        assert!(after.iter().flat_map(|f| &f.people).all(|q| q.role == Role::Staff), "(1) beyond F7's reach it stays staff");
        assert!(after.iter().all(|f| f.resident_state == PersonState::InBathroom), "and the stay holds");
        let wider = stay(n44_fix_with(h, 1.2).identity);
        assert!(wider.iter().flat_map(|f| &f.people).any(|q| q.role == Role::Resident), "(2) within the reach it takes the identity");
    }

    /// F7: (3) the resident coming out of the bathroom, first placed inside
    /// F7's reach of the door zone, still takes the identity and ends the
    /// stay. (4) `n44_fix_with` at F5's reach is `n44_fix`, field for field,
    /// and at any reach differs from it only in `return_bathroom_m`.
    #[test]
    fn f7_keeps_the_residents_return_and_changes_nothing_else() {
        let h = POPULATION_STATURE_M.unwrap();
        let at_door = (50, 14, 54, 26, PerceivedPosture::Walking);
        let pd = run(&mut perceiver(IdentityConfig::default()), &at(0.0, 3, vec![at_door]))[2].people[0].position.unwrap();
        // The door zone 0.3 m from the returning figure's placement: inside F7's 0.900 m.
        let c = [pd[0] + 0.4, pd[1]];
        let door = vec![[c[0] - 0.1, c[1] - 0.1], [c[0] + 0.1, c[1] - 0.1], [c[0] + 0.1, c[1] + 0.1], [c[0] - 0.1, c[1] + 0.1]];
        assert!(polygon_distance(&door, pd) < F7_RETURN_BATHROOM_M);
        let mut p = perceiver(n44_fix_with(h, F7_RETURN_BATHROOM_M).identity);
        p.room.bathroom_door = door;
        p.filter = state::StateFilter::with_config(PersonState::InBathroom, p.cfg.state);
        let out = run(&mut p, &at(0.0, 24, vec![at_door]));
        assert!(out.iter().flat_map(|f| &f.people).any(|q| q.role == Role::Resident), "(3) the resident's return takes the identity");
        assert_ne!(out.last().unwrap().resident_state, PersonState::InBathroom, "and ends the stay");
        assert_eq!(n44_fix_with(h, RETURN_BATHROOM_M), n44_fix(h), "(4) at F5's reach it is n44_fix");
        let f7 = n44_fix_with(h, F7_RETURN_BATHROOM_M);
        assert_eq!(f7.identity.return_bathroom_m, F7_RETURN_BATHROOM_M);
        assert_eq!(PerceptionConfig { identity: IdentityConfig { return_bathroom_m: RETURN_BATHROOM_M, ..f7.identity }, ..f7 }, n44_fix(h), "and differs only in the reach");
    }

    #[test]
    fn a_resident_read_on_the_floor_only_as_they_go_through_the_bathroom_door_is_in_the_bathroom() {
        // ROBOT-SENSORS' routine window d5-0220, apt-5, 447.6 s: walking into
        // the bathroom, the body seen low in the doorway reads LyingOnFloor for
        // three frames, then is gone. The floor state is not held there: it
        // had not stood a rise time.
        let lying = (30, 24, 40, 28, PerceivedPosture::LyingOnFloor);
        let mut frames = at(0.0, 10, vec![(33, 16, 37, 28, PerceivedPosture::Walking)]);
        frames.extend(at(2.0, 3, vec![lying]));
        frames.extend(at(2.6, 6, vec![]));
        let p = run(&mut perceiver(IdentityConfig::default()), &frames[..13])[12].people[0].position.unwrap();
        let door = vec![[p[0] + 0.3, p[1] - 0.2], [p[0] + 0.7, p[1] - 0.2], [p[0] + 0.7, p[1] + 0.2], [p[0] + 0.3, p[1] + 0.2]];
        for mut q in [perceiver(IdentityConfig::default()), before()] {
            q.room.bathroom_door = door.clone();
            let out = run(&mut q, &frames);
            assert_eq!(out[12].resident_state, PersonState::LyingOnFloor, "the doorway glimpse (a false fall, a v3 item)");
            assert_eq!(out[15].resident_state, PersonState::InBathroom, "{:?}", out.iter().map(|f| f.resident_state).collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_real_get_up_is_believed_and_a_real_exit_by_the_bathroom_door_is_not_held() {
        // Lying 2 s, sitting up 1 s, standing 3 s, walking 1 s, then gone at
        // the bathroom door (0.6 m from where they stood).
        let mut frames = at(0.0, 10, vec![(30, 24, 40, 28, PerceivedPosture::LyingOnFloor)]);
        frames.extend(at(2.0, 5, vec![(32, 22, 38, 28, PerceivedPosture::SittingOnFloor)]));
        frames.extend(at(3.0, 15, vec![(33, 16, 37, 28, PerceivedPosture::Standing)]));
        frames.extend(at(6.0, 5, vec![(33, 16, 37, 28, PerceivedPosture::Walking)]));
        frames.extend(at(7.0, 5, vec![]));
        let p = run(&mut perceiver(IdentityConfig::default()), &frames[..20])[19].people[0].position.unwrap();
        let mut a = perceiver(IdentityConfig::default());
        a.room.bathroom_door = vec![[p[0] + 0.6, p[1] - 0.2], [p[0] + 1.0, p[1] - 0.2], [p[0] + 1.0, p[1] + 0.2], [p[0] + 0.6, p[1] + 0.2]];
        let out = run(&mut a, &frames);
        let first = |s: PersonState| out.iter().position(|f| f.resident_state == s);
        let (lying, sitting, standing) =
            (first(PersonState::LyingOnFloor), first(PersonState::SittingOnFloor), first(PersonState::Standing));
        assert!(lying < sitting && sitting < standing, "{lying:?} {sitting:?} {standing:?}");
        // Standing believed RISE_MIN_FRAMES after the resident was last seen lying (frame 9).
        assert_eq!(standing, Some(9 + state::RISE_MIN_FRAMES as usize));
        assert!(out.iter().any(|f| f.resident_state == PersonState::Walking));
        assert_eq!(out.last().unwrap().resident_state, PersonState::InBathroom, "the floor hold trapped a real exit");
    }

    #[test]
    fn a_falling_resident_split_in_two_figures_keeps_their_identity() {
        // Mid-fall the decoder splits the resident's body by posture family
        // (upright part, floor part); then only the part on the floor remains,
        // beyond the tracker's gate from the upright part: it takes the
        // resident's identity (hand-over), and the fall is perceived.
        let walk = PerceivedPosture::Walking;
        let mut frames = at(0.0, 10, vec![(30, 16, 34, 26, walk)]);
        frames.extend(at(2.0, 1, vec![(30, 14, 34, 22, walk), (36, 24, 42, 28, PerceivedPosture::LyingOnFloor)]));
        frames.extend(at(2.2, 10, vec![(38, 24, 48, 28, PerceivedPosture::LyingOnFloor)]));
        for mut p in [perceiver(IdentityConfig::default()), before()] {
            let out = run(&mut p, &frames);
            let last = out.last().unwrap();
            assert_eq!(last.resident_state, PersonState::LyingOnFloor, "{:?}", last.people);
            assert_eq!(box_x0(last, Role::Resident), vec![152.0]);
        }
    }

    #[test]
    fn the_resident_hidden_behind_furniture_with_a_carer_in_the_room_is_found_again() {
        // The resident walks; a carer stands 68 px from them (beyond the
        // hand-over radius) and farther than where they
        // reappear; hidden alone for 0.4 s, the resident reappears 56 px from
        // where they were (beyond the tracker's gate: a new track).
        let walk = PerceivedPosture::Walking;
        let resident = (30, 20, 34, 30, walk);
        let carer = (47, 20, 51, 30, PerceivedPosture::Standing);
        let mut frames = at(0.0, 6, vec![resident]);
        frames.extend(at(1.2, 4, vec![resident, carer]));
        frames.extend(at(2.0, 2, vec![carer]));
        frames.extend(at(2.4, 10, vec![(16, 20, 20, 30, walk), carer]));
        let after = run(&mut perceiver(IdentityConfig::default()), &frames);
        let last = after.last().unwrap();
        assert_eq!(last.resident_state, PersonState::Walking);
        assert_eq!(box_x0(last, Role::Resident), vec![64.0], "{:?}", last.people);
        assert!(after.iter().all(|f| !box_x0(f, Role::Resident).contains(&188.0)), "the carer was taken for the resident");
    }

    // G, the hand-over guard (the G plan's P.5), on the shipped configuration.

    /// The shipped configuration (the G plan's reference) with G at `g`, its
    /// state filter fresh from the room's initial state.
    fn guarded(g: FloorGuard) -> Perceiver {
        let mut p = perceiver(IdentityConfig { floor_guard: g, ..PerceptionConfig::default().identity });
        p.cfg = PerceptionConfig { identity: p.cfg.identity, ..PerceptionConfig::default() };
        p.filter = state::StateFilter::with_config(p.room.initial_state, p.cfg.state);
        p
    }

    /// `run`, with what G did and the identity's rule on each frame.
    fn run_g(p: &mut Perceiver, frames: &[(f32, Vec<Figure>)]) -> Vec<(PerceptionFrame, FloorGuardActs, IdentityRule)> {
        frames
            .iter()
            .map(|(t, figs)| {
                let f = p.perceive_outputs(*t, &outputs(figs));
                (f, p.floor_guard_acts(), p.identity_rule())
            })
            .collect()
    }

    fn states(out: &[(PerceptionFrame, FloorGuardActs, IdentityRule)]) -> Vec<PersonState> {
        out.iter().map(|(f, _, _)| f.resident_state).collect()
    }

    /// The resident walking at the grid's (30..34, 16..26) and a carer
    /// standing at (45..49, 16..26), 60 px from her (inside the hand-over's
    /// 64 px).
    const G_HER: Figure = (30, 16, 34, 26, PerceivedPosture::Walking);
    const G_CARER: Figure = (45, 16, 49, 26, PerceivedPosture::Standing);

    /// N-64's apt-1 at 333.2 s, on the grid: a carer stands beside the
    /// walking resident for 2 s, first placed farther than `G_APART_M` from
    /// her, then she vanishes in the room for 8 s (past `hold_s`, 5 s) while
    /// the carer stays. The reference hands her identity to the carer (the
    /// hand-over) and does nothing with G off. Under G0 and G1 the carer is
    /// another person (G.2 (a)): G.3 keeps it from her identity on every
    /// frame (it would take it by the hand-over, then by the only-confirmed
    /// rule), and G.4 holds her state past `hold_s` (without it the state
    /// leaves Walking once the hold runs out).
    #[test]
    fn g_keeps_a_carer_beside_a_resident_who_vanished_in_the_room_from_her_identity_and_holds_her_state() {
        let (her, them) = (placed_alone(G_HER), placed_alone(G_CARER));
        assert!(dist(her, them) > G_APART_M && dist(her, them) < G_NEAR_M, "{her:?} {them:?}");
        let mut frames = at(0.0, 10, vec![G_HER]);
        frames.extend(at(2.0, 10, vec![G_HER, G_CARER]));
        frames.extend(at(4.0, 40, vec![G_CARER]));
        let reference = run_g(&mut guarded(FloorGuard::Off), &frames);
        assert_eq!(reference[20].0.people[0].role, Role::Resident, "the reference hands her identity to the carer");
        assert_eq!(reference[20].2, IdentityRule::HandOver);
        assert!(reference.iter().all(|(_, a, _)| *a == FloorGuardActs::default()), "G off does nothing");
        for g in [FloorGuard::G0, FloorGuard::G1] {
            let out = run_g(&mut guarded(g), &frames);
            assert!(out[..20].iter().zip(&reference).all(|(a, b)| a.0 == b.0 && a.1 == FloorGuardActs::default()), "{g:?}: nothing before she vanished");
            assert!(out[20..].iter().all(|(f, _, _)| f.people.iter().all(|q| q.role == Role::Staff)), "{g:?}: the carer took her identity");
            assert!(out[20..].iter().all(|(_, a, _)| a.refused), "{g:?}: G.3 acted on every frame");
            assert!(out[20..].iter().all(|(_, _, r)| *r == IdentityRule::None));
            assert!(out[19..].iter().all(|(f, _, _)| f.resident_state == PersonState::Walking), "{g:?}: G.4 holds her state: {:?}", states(&out));
            assert!(!out[40].1.held && out[48].1.held, "{g:?}: G.4 acts once the hold's 5 s have run out");
        }
    }

    /// A split of her is not another person: mid-fall the decoder splits the
    /// resident's figure in two for three frames (an upright part and a part
    /// on the floor, born within `G_APART_M` of her), then only the floor part
    /// remains. Under G0 and G1, as without G, that part takes her identity by
    /// the hand-over and the fall is perceived (G.2 (a)'s distance test).
    #[test]
    fn g_does_not_take_a_split_of_the_resident_for_another_person() {
        let walk = PerceivedPosture::Walking;
        let (upper, lower) = ((30, 14, 34, 22, walk), (36, 24, 42, 28, PerceivedPosture::LyingOnFloor));
        assert!(dist(placed_alone(upper), placed_alone(lower)) <= G_APART_M, "{:?} {:?}", placed_alone(upper), placed_alone(lower));
        let mut frames = at(0.0, 10, vec![(30, 16, 34, 26, walk)]);
        frames.extend(at(2.0, 3, vec![upper, lower]));
        frames.extend(at(2.6, 10, vec![(38, 24, 48, 28, PerceivedPosture::LyingOnFloor)]));
        for g in [FloorGuard::Off, FloorGuard::G0, FloorGuard::G1] {
            let out = run_g(&mut guarded(g), &frames);
            let last = &out.last().unwrap().0;
            assert_eq!(last.resident_state, PersonState::LyingOnFloor, "{g:?}: {:?}", states(&out));
            assert_eq!(box_x0(last, Role::Resident), vec![152.0], "{g:?}");
            assert_eq!(out[13].2, IdentityRule::HandOver, "{g:?}");
        }
    }

    /// G.2 (b): she vanishes in the room; 0.4 s later a carer appears at a
    /// room exit and stands there. Without G the only-confirmed rule gives
    /// the carer her identity once her track is dropped. Under G0 and G1 the
    /// carer, first placed at the exit within `G_DOOR_S` of her last sighting
    /// while she was vanished, is another person and never takes it.
    #[test]
    fn g_keeps_a_carer_coming_in_at_the_door_while_she_is_vanished_from_her_identity() {
        let carer = (60, 16, 64, 26, PerceivedPosture::Standing);
        let (her, them) = (placed_alone(G_HER), placed_alone(carer));
        let exit = [them[0] + 0.3, them[1]];
        assert!(dist(her, exit) > state::BATHROOM_DOOR_M, "{her:?} {exit:?}");
        let mut frames = at(0.0, 10, vec![G_HER]);
        frames.extend(at(2.0, 2, vec![]));
        frames.extend(at(2.4, 30, vec![carer]));
        for g in [FloorGuard::Off, FloorGuard::G0, FloorGuard::G1] {
            let mut p = guarded(g);
            p.set_exits(vec![exit]);
            let out = run_g(&mut p, &frames);
            let taken = out.iter().position(|(f, _, _)| f.people.iter().any(|q| q.role == Role::Resident && q.bbox_px[0] == 240.0));
            if g == FloorGuard::Off {
                assert!(taken.is_some(), "without G the carer takes her identity");
                assert_eq!(out[taken.unwrap()].2, IdentityRule::OnlyConfirmed);
            } else {
                assert_eq!(taken, None, "{g:?}: the carer at the door took her identity");
                assert!(out.iter().any(|(_, a, _)| a.refused), "{g:?}");
            }
        }
    }

    /// G.2 (c) and G1's proxy: as N-64's carer, the carer beside her (another
    /// person by (a)) goes down to the floor 0.4 s after she vanished, and the
    /// figure jumps beyond the tracker's gate: a new track, born 0.2 s after
    /// the carer's track was last seen and within `G_REBORN_M` of it. It is
    /// another person too (G.2 (c)), so neither candidate gives it her
    /// identity; without (c) the hand-over would. G0 holds her state upright
    /// (G.4). G1's proxy reads the kneeling figure's floor posture, begun after
    /// her last sighting, as a sighting of her: her state goes to the floor
    /// while the role stays off the carer.
    #[test]
    fn g_takes_a_carer_reborn_as_they_kneel_for_another_person_and_g1_reads_their_floor_posture() {
        let her = (34, 16, 38, 26, PerceivedPosture::Walking);
        let (standing, kneeling) = ((44, 6, 48, 26, PerceivedPosture::Standing), (42, 26, 50, 32, PerceivedPosture::SittingOnFloor));
        let (h, s, k) = (placed_alone(her), placed_alone(standing), placed_alone(kneeling));
        assert!(dist(h, s) > G_APART_M && dist(s, k) <= G_REBORN_M && dist(h, k) < G_NEAR_M, "{h:?} {s:?} {k:?}");
        let mut frames = at(0.0, 10, vec![her]);
        frames.extend(at(2.0, 10, vec![her, standing]));
        frames.extend(at(4.0, 2, vec![standing]));
        frames.extend(at(4.4, 20, vec![kneeling]));
        let mut off = guarded(FloorGuard::Off);
        let reference = run_g(&mut off, &frames);
        assert!(reference.iter().any(|(f, _, _)| box_x0(f, Role::Resident) == vec![168.0]), "the reference gives the kneeling carer her identity");
        for g in [FloorGuard::G0, FloorGuard::G1] {
            let out = run_g(&mut guarded(g), &frames);
            assert!(out[20..].iter().all(|(f, _, _)| f.people.iter().all(|q| q.role == Role::Staff)), "{g:?}: the carer took her identity");
            let last = out.last().unwrap();
            if g == FloorGuard::G0 {
                assert_eq!(last.0.resident_state, PersonState::Walking, "G0 holds her state: {:?}", states(&out));
                assert!(out.iter().all(|(_, a, _)| !a.proxy));
            } else {
                assert_eq!(last.0.resident_state, PersonState::SittingOnFloor, "G1's proxy: {:?}", states(&out));
                assert!(out[22..].iter().all(|(_, a, _)| a.proxy), "G1's proxy on every kneeling frame");
            }
        }
    }

    /// G1's proxy is not a carer already on the floor when she vanished (their
    /// floor run began before her last sighting) nor a carer kneeling beside
    /// her while she is seated: in both her state is held (G.4), not read
    /// from the carer's posture.
    #[test]
    fn g1s_proxy_needs_a_floor_run_begun_after_her_last_sighting_and_never_reads_a_seated_resident() {
        let kneeling = (43, 20, 49, 26, PerceivedPosture::SittingOnFloor);
        assert!(dist(placed_alone(G_HER), placed_alone(kneeling)) > G_APART_M);
        // Kneeling before she vanished.
        let mut frames = at(0.0, 10, vec![G_HER]);
        frames.extend(at(2.0, 10, vec![G_HER, kneeling]));
        frames.extend(at(4.0, 20, vec![kneeling]));
        let out = run_g(&mut guarded(FloorGuard::G1), &frames);
        assert!(out[19..].iter().all(|(f, _, _)| f.resident_state == PersonState::Walking), "{:?}", states(&out));
        assert!(out.iter().all(|(_, a, _)| !a.proxy));
        // Seated, the carer kneeling only after she vanished (the same track).
        let chair = (30, 18, 34, 26, PerceivedPosture::SittingInChair);
        let mut frames = at(0.0, 20, vec![chair]);
        frames.extend(at(4.0, 10, vec![chair, G_CARER]));
        frames.extend(at(6.0, 2, vec![G_CARER]));
        frames.extend(at(6.4, 20, vec![kneeling]));
        let out = run_g(&mut guarded(FloorGuard::G1), &frames);
        assert_eq!(out[29].0.resident_state, PersonState::SittingInChair, "{:?}", states(&out));
        assert!(out[29..].iter().all(|(f, _, _)| f.resident_state == PersonState::SittingInChair), "{:?}", states(&out));
        assert!(out.iter().all(|(_, a, _)| !a.proxy));
        assert!(out[32..].iter().all(|(f, _, _)| f.people.len() == 1 && f.people[0].role == Role::Staff && f.people[0].posture == PerceivedPosture::SittingOnFloor), "the carer's own track kneels");
    }

    /// G.1's scope: her last sighting within `bathroom_door_m` of the bathroom
    /// door zone is not vanishing in the room (she may have gone in), and G
    /// changes nothing there: frame for frame as G off. Her floor state is:
    /// fallen there, a carer kneeling beside her is kept from her identity.
    #[test]
    fn g_acts_only_while_she_has_vanished_in_the_room_or_on_the_floor() {
        // The bathroom door zone, a 0.2 m square 0.6 m beside `p`.
        let door = |q: &mut Perceiver, p: [f32; 2]| {
            let c = [p[0] - 0.6, p[1]];
            q.room.bathroom_door = vec![[c[0] - 0.1, c[1] - 0.1], [c[0] + 0.1, c[1] - 0.1], [c[0] + 0.1, c[1] + 0.1], [c[0] - 0.1, c[1] + 0.1]];
            assert!(polygon_distance(&q.room.bathroom_door, p) <= state::BATHROOM_DOOR_M);
        };
        let mut frames = at(0.0, 10, vec![G_HER]);
        frames.extend(at(2.0, 10, vec![G_HER, G_CARER]));
        frames.extend(at(4.0, 10, vec![G_CARER]));
        let [off, g0, g1] = [FloorGuard::Off, FloorGuard::G0, FloorGuard::G1].map(|g| {
            let mut p = guarded(g);
            door(&mut p, placed_alone(G_HER));
            run_g(&mut p, &frames).into_iter().map(|x| x.0).collect::<Vec<_>>()
        });
        assert_eq!(off[20].people[0].role, Role::Resident, "the hand-over at the bathroom door");
        assert_eq!(g0, off);
        assert_eq!(g1, off);
        // Fallen 0.6 m from the door, a carer kneeling beside her; she vanishes.
        let lying = (30, 24, 40, 28, PerceivedPosture::LyingOnFloor);
        let kneeling = (44, 20, 50, 28, PerceivedPosture::SittingOnFloor);
        assert!(dist(placed_alone(lying), placed_alone(kneeling)) > G_APART_M);
        let mut frames = at(0.0, 20, vec![lying]);
        frames.extend(at(4.0, 10, vec![lying, kneeling]));
        frames.extend(at(6.0, 10, vec![kneeling]));
        let mut off = guarded(FloorGuard::Off);
        door(&mut off, placed_alone(lying));
        let reference = run_g(&mut off, &frames);
        assert!(reference[30..].iter().any(|(f, _, _)| box_x0(f, Role::Resident) == vec![176.0]), "the reference gives the kneeling carer her identity");
        let mut g0 = guarded(FloorGuard::G0);
        door(&mut g0, placed_alone(lying));
        let out = run_g(&mut g0, &frames);
        assert!(out[30..].iter().all(|(f, _, _)| f.people.iter().all(|q| q.role == Role::Staff)), "{:?}", out[30].0.people);
        assert!(out[30..].iter().all(|(f, _, _)| f.resident_state == PersonState::LyingOnFloor));
    }

    /// The identity's rule (`Perceiver::identity_rule`), with G off: the bed
    /// rule, then kept; the only-confirmed rule on a new track's second
    /// frame, then kept; nobody reported holding it while she is hidden; the
    /// hand-over to her reappearing figure, then kept.
    #[test]
    fn the_identity_rule_names_the_rule_that_moved_the_identity() {
        let rules = |frames: &[(f32, Vec<Figure>)]| run_g(&mut guarded(FloorGuard::Off), frames).into_iter().map(|x| x.2).collect::<Vec<_>>();
        use IdentityRule::*;
        assert_eq!(rules(&at(0.0, 3, vec![(30, 20, 40, 26, PerceivedPosture::LyingInBed)])), vec![Bed, Kept, Kept]);
        let walk = PerceivedPosture::Walking;
        let mut frames = at(0.0, 3, vec![(30, 20, 34, 30, walk)]);
        frames.extend(at(0.6, 2, vec![]));
        frames.extend(at(1.0, 2, vec![(16, 20, 20, 30, walk)]));
        assert_eq!(rules(&frames), vec![None, OnlyConfirmed, Kept, None, None, HandOver, Kept]);
    }

    /// G off is the configuration as it was: its field is left out of the
    /// configuration's Debug form, which names it when on; and every
    /// configuration the crate ships or names leaves it off.
    #[test]
    fn g_is_off_in_every_shipped_configuration_and_named_only_when_on() {
        let h = POPULATION_STATURE_M.unwrap();
        for c in [PerceptionConfig::default(), PerceptionConfig::p0(), n44_fix(h), n44_fix_with(h, F7_RETURN_BATHROOM_M)] {
            assert_eq!(c.identity.floor_guard, FloorGuard::Off);
            assert!(!format!("{c:?}").contains("floor_guard"));
        }
        assert_eq!(IdentityConfig::OFF.floor_guard, FloorGuard::Off);
        let g1 = IdentityConfig { floor_guard: FloorGuard::G1, ..IdentityConfig::default() };
        assert!(format!("{g1:?}").contains("floor_guard: G1"), "{g1:?}");
    }

    /// G*'s truth oracle (lab-oracle): every perceiver starts with it empty, and
    /// one naming no track of the frames changes nothing. Its barred track
    /// never takes her identity: not by the hand-over (G off, the carer beside
    /// her when she vanishes, whom the reference hands it to), not by the
    /// only-confirmed rule (G off, a carer coming in at the door after she
    /// vanished), and not by the bed rule (a lone figure in bed). G.3 never
    /// keeps its free track from her identity: under G1 the carer beside her,
    /// another person by G.2 (a), takes it by the hand-over, frame for frame
    /// as without G.
    #[cfg(feature = "lab-oracle")]
    #[test]
    fn g_stars_oracle_keeps_its_barred_tracks_from_every_rule_and_g3_from_its_free_ones() {
        let with = |g: FloorGuard, barred: Vec<u32>, free: Vec<u32>| {
            let mut p = guarded(g);
            assert_eq!(p.birth_oracle(), &BirthOracle::default(), "empty until set");
            p.set_birth_oracle(BirthOracle { barred, free, release: Vec::new() });
            p
        };
        let roles = |out: &[(PerceptionFrame, FloorGuardActs, IdentityRule)]| out.iter().map(|(f, _, r)| (f.people.iter().find(|q| q.role == Role::Resident).map(|q| q.track_id), *r)).collect::<Vec<_>>();
        // The hand-over.
        let mut frames = at(0.0, 10, vec![G_HER]);
        frames.extend(at(2.0, 10, vec![G_HER, G_CARER]));
        frames.extend(at(4.0, 40, vec![G_CARER]));
        let reference = run_g(&mut guarded(FloorGuard::Off), &frames);
        let carer = reference[20].0.people[0].track_id;
        assert_eq!(roles(&reference)[20], (Some(carer), IdentityRule::HandOver), "the reference hands her identity to the carer");
        let out = run_g(&mut with(FloorGuard::Off, vec![carer], Vec::new()), &frames);
        assert_eq!(out[..20], reference[..20]);
        assert!(roles(&out)[20..].iter().all(|x| *x == (None, IdentityRule::None)), "the barred carer took her identity: {:?}", roles(&out));
        // The only-confirmed rule.
        let at_door = (60, 16, 64, 26, PerceivedPosture::Standing);
        let exit = [placed_alone(at_door)[0] + 0.3, placed_alone(at_door)[1]];
        let mut door = at(0.0, 10, vec![G_HER]);
        door.extend(at(2.0, 2, vec![]));
        door.extend(at(2.4, 30, vec![at_door]));
        let door_run = |mut p: Perceiver| {
            p.set_exits(vec![exit]);
            run_g(&mut p, &door)
        };
        let reference = door_run(guarded(FloorGuard::Off));
        let taken = (12..door.len()).find(|&i| roles(&reference)[i].1 == IdentityRule::OnlyConfirmed).expect("without G the carer takes her identity");
        let them = roles(&reference)[taken].0.unwrap();
        assert_ne!(Some(them), roles(&reference)[5].0, "the carer's track is not hers");
        let barred = door_run(with(FloorGuard::Off, vec![them], Vec::new()));
        assert_eq!(barred[..12], reference[..12]);
        assert!(roles(&barred)[12..].iter().all(|x| *x == (None, IdentityRule::None)), "the barred carer took her identity: {:?}", roles(&barred));
        // The bed rule.
        let bed = at(0.0, 3, vec![(30, 20, 40, 26, PerceivedPosture::LyingInBed)]);
        let reference = run_g(&mut guarded(FloorGuard::Off), &bed);
        let lying = reference[0].0.people[0].track_id;
        assert_eq!(roles(&reference), vec![(Some(lying), IdentityRule::Bed), (Some(lying), IdentityRule::Kept), (Some(lying), IdentityRule::Kept)]);
        assert_eq!(roles(&run_g(&mut with(FloorGuard::Off, vec![lying], Vec::new()), &bed)), vec![(None, IdentityRule::None); 3]);
        // G.3 and the free track.
        let g1 = run_g(&mut guarded(FloorGuard::G1), &frames);
        assert!(g1[20..].iter().all(|(_, a, r)| a.refused && *r == IdentityRule::None), "G1 keeps the carer from her identity");
        let freed = run_g(&mut with(FloorGuard::G1, Vec::new(), vec![carer]), &frames);
        let off = run_g(&mut guarded(FloorGuard::Off), &frames);
        assert!(freed.iter().zip(&off).all(|(a, b)| a.0 == b.0 && a.2 == b.2), "the free carer takes her identity as without G: {:?}", roles(&freed));
        // An oracle naming no track of the frames.
        assert_eq!(run_g(&mut with(FloorGuard::G1, vec![carer + 10], vec![carer + 11]), &frames), g1);
        assert_eq!(run_g(&mut with(FloorGuard::Off, vec![lying + 10], vec![lying + 11]), &bed), reference);
    }

    /// The figure oracle (lab-oracle): set anew before a frame, its `release`
    /// takes her identity from a holder on the carer before the rules run,
    /// and a free track then takes it by the hand-over on that frame. She
    /// walks alone, then the carer stands beside her; from frame 15 the
    /// oracle names her track as on the carer and the carer's as on her.
    /// Without `release` (G*'s rule set anew) her track keeps the identity,
    /// and a release naming a track that does not hold it changes nothing,
    /// even with the holder barred (no rule could give it back to her).
    #[cfg(feature = "lab-oracle")]
    #[test]
    fn the_figure_oracle_releases_a_holder_on_the_carer_and_a_free_track_takes_her_identity() {
        let mut frames = at(0.0, 10, vec![G_HER]);
        frames.extend(at(2.0, 10, vec![G_HER, G_CARER]));
        let swap_at = 15;
        let run_from = |oracle: &dyn Fn(u32, u32) -> BirthOracle| {
            let mut p = guarded(FloorGuard::G1);
            let mut out = Vec::new();
            let mut tracks = None;
            for (i, (t, figs)) in frames.iter().enumerate() {
                if i == swap_at {
                    let (her, carer): (u32, u32) = tracks.expect("both tracked by now");
                    p.set_birth_oracle(oracle(her, carer));
                }
                let f = p.perceive_outputs(*t, &outputs(figs));
                if i < swap_at && f.people.len() == 2 {
                    let id = |r: Role| f.people.iter().find(|q| q.role == r).map(|q| q.track_id).expect("both reported");
                    tracks = Some((id(Role::Resident), id(Role::Staff)));
                }
                out.push((f, p.identity_rule()));
            }
            out
        };
        let role = |out: &[(PerceptionFrame, IdentityRule)], i: usize| (out[i].0.people.iter().find(|q| q.role == Role::Resident).map(|q| q.track_id), out[i].1);
        let reference = run_from(&|_, _| BirthOracle::default());
        let (her, carer) = (role(&reference, swap_at - 1).0.unwrap(), reference[swap_at - 1].0.people.iter().find(|q| q.role == Role::Staff).unwrap().track_id);
        assert!((swap_at..frames.len()).all(|i| role(&reference, i) == (Some(her), IdentityRule::Kept)), "her track keeps it without an oracle");
        let released = run_from(&|h, c| BirthOracle { barred: vec![h], free: vec![c], release: vec![h] });
        assert!(released[..swap_at].iter().zip(&reference).all(|(a, b)| a.0 == b.0), "nothing before the oracle is set");
        assert_eq!(role(&released, swap_at), (Some(carer), IdentityRule::HandOver), "released, and the free track takes it");
        assert!((swap_at + 1..frames.len()).all(|i| role(&released, i) == (Some(carer), IdentityRule::Kept)));
        let kept = run_from(&|h, c| BirthOracle { barred: vec![h], free: vec![c], release: Vec::new() });
        assert!((swap_at..frames.len()).all(|i| role(&kept, i) == (Some(her), IdentityRule::Kept)), "without release a barred holder keeps it");
        let elsewhere = run_from(&|h, c| BirthOracle { barred: vec![h], free: Vec::new(), release: vec![c] });
        assert!(elsewhere.iter().zip(&reference).all(|(a, b)| a == b), "a release of a track not holding it changes nothing, its holder barred");
    }

    /// G*'s oracle reaches no product build, with or without lab-oracle here:
    /// it is no field of `PerceptionConfig`, so no configuration (the shipped
    /// `PerceptionConfig::default()` among them) can turn it on; the feature is
    /// off by default and turns `sim-checkpoint` on, which DEP-02's feature
    /// firewall (tools/provenance/feature_firewall.py) lets no shipped build
    /// resolve; of the workspace's manifests only vigil-perception-lab's turns
    /// it on, and the firewall names that crate and every crate depending on
    /// it as not shipped; and no product crate's source names it.
    #[test]
    fn g_stars_oracle_is_off_by_default_and_reaches_no_product_build() {
        let code = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let read = |p: &Path| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let live = |s: &str| s.lines().filter(|l| !l.trim_start().starts_with('#')).map(String::from).collect::<Vec<_>>();
        let own = live(&read(&code.join("crates/vigil-perception/Cargo.toml")));
        let features: Vec<&String> = own.iter().skip_while(|l| l.trim() != "[features]").skip(1).take_while(|l| !l.starts_with('[')).filter(|l| !l.trim().is_empty()).collect();
        assert!(features.iter().any(|l| l.as_str() == r#"lab-oracle = ["sim-checkpoint"]"#), "{features:?}");
        assert!(!features.iter().any(|l| l.starts_with("default")), "a default feature: {features:?}");
        let firewall = read(&code.join("../tools/provenance/feature_firewall.py"));
        assert!(firewall.lines().any(|l| l == r#"FEATURE = "sim-checkpoint""#), "DEP-02 gates sim-checkpoint");
        let not_shipped: Vec<String> = firewall
            .lines()
            .skip_while(|l| !l.starts_with("NOT_SHIPPED = {"))
            .skip(1)
            .take_while(|l| !l.starts_with('}'))
            .filter_map(|l| l.trim().strip_prefix('"')?.split('"').next().map(String::from))
            .collect();
        assert!(not_shipped.iter().any(|n| n == "vigil-perception-lab"), "{not_shipped:?}");
        let names_it = |text: &str| text.contains("lab-oracle") || text.contains("BirthOracle") || text.contains("birth_oracle");
        let mut turned_on = Vec::new();
        assert!(!live(&read(&code.join("Cargo.toml"))).iter().any(|l| names_it(l)), "the workspace manifest turns it on");
        for entry in std::fs::read_dir(code.join("crates")).expect("the crates") {
            let dir = entry.expect("a crate").path();
            let Ok(manifest) = std::fs::read_to_string(dir.join("Cargo.toml")) else { continue };
            let name = dir.file_name().expect("its name").to_string_lossy().to_string();
            let lines = live(&manifest);
            if name != "vigil-perception" && lines.iter().any(|l| names_it(l)) {
                turned_on.push(name.clone());
            }
            if lines.iter().any(|l| l.trim_start().starts_with("vigil-perception-lab ")) {
                assert!(not_shipped.contains(&name), "{name} depends on vigil-perception-lab and ships");
            }
            if name != "vigil-perception" && !not_shipped.contains(&name) {
                let mut dirs = vec![dir.join("src")];
                while let Some(d) = dirs.pop() {
                    for f in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                        let p = f.path();
                        if p.is_dir() {
                            dirs.push(p);
                        } else if p.extension().is_some_and(|x| x == "rs") {
                            assert!(!names_it(&read(&p)), "{} names G*'s oracle", p.display());
                        }
                    }
                }
            }
        }
        assert_eq!(turned_on, ["vigil-perception-lab"], "only the lab turns lab-oracle on");
    }

    fn run(p: &mut Perceiver, frames: &[(f32, Vec<Figure>)]) -> Vec<PerceptionFrame> {
        frames
            .iter()
            .map(|(t, figs)| p.perceive_outputs(*t, &outputs(figs)))
            .collect()
    }

    fn at(t0: f32, n: usize, figs: Vec<Figure>) -> Vec<(f32, Vec<Figure>)> {
        (0..n).map(|i| (t0 + i as f32 * 0.2, figs.clone())).collect()
    }

    /// The companion rule's development values (PERCEPTION-D's candidate).
    const COMPANION: CompanionRule = COMPANION_RULE;

    /// A perceiver in the bathroom stay under the shipped cell, with or
    /// without the companion rule, its bathroom door zone a 0.2 m square
    /// centred `at`.
    fn in_stay(companion: CompanionRule, at: [f32; 2]) -> Perceiver {
        let mut p = perceiver(IdentityConfig { companion, ..PerceptionConfig::default().identity });
        p.cfg = PerceptionConfig { identity: p.cfg.identity, ..PerceptionConfig::default() };
        p.room.bathroom_door = vec![[at[0] - 0.1, at[1] - 0.1], [at[0] + 0.1, at[1] - 0.1], [at[0] + 0.1, at[1] + 0.1], [at[0] - 0.1, at[1] + 0.1]];
        p.filter = state::StateFilter::with_config(PersonState::InBathroom, p.cfg.state);
        p
    }

    /// Where a figure alone is placed under the shipped configuration.
    fn placed_alone(fig: Figure) -> [f32; 2] {
        let mut p = perceiver(IdentityConfig::default());
        p.cfg = PerceptionConfig::default();
        run(&mut p, &at(0.0, 3, vec![fig]))[2].people[0].position.expect("placed")
    }

    fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
        (a[0] - b[0]).hypot(a[1] - b[1])
    }

    /// The point `d` beyond `b` on the line from `a`: a bathroom door zone's
    /// centre beyond a figure, seen from another.
    fn beyond(a: [f32; 2], b: [f32; 2], d: f32) -> [f32; 2] {
        let dir = [(b[0] - a[0]) / dist(b, a), (b[1] - a[1]) / dist(b, a)];
        [b[0] + dir[0] * d, b[1] + dir[1] * d]
    }

    /// A figure walking along the row, its box's left edge at `x`.
    fn walking(x: usize) -> Figure {
        (x, 14, x + 4, 26, PerceivedPosture::Walking)
    }

    /// A frame sequence 0.2 s apart from t = 0, as the companion rule's
    /// tests build it: a figure walking along the row, beside figures that
    /// stand, and figures held still.
    #[derive(Clone, Default)]
    struct Frames {
        frames: Vec<(f32, Vec<Figure>)>,
        t: f32,
    }

    impl Frames {
        fn push(&mut self, figs: Vec<Figure>) {
            self.frames.push((self.t, figs));
            self.t += 0.2;
        }

        /// One frame per left edge in `xs`: the figures `with`, then one
        /// walking there (`walking`).
        fn walk(&mut self, xs: impl IntoIterator<Item = usize>, with: &[Figure]) {
            for x in xs {
                self.push(with.iter().copied().chain([walking(x)]).collect());
            }
        }

        /// `n` frames of the figures `figs`.
        fn hold(&mut self, n: usize, figs: &[Figure]) {
            for _ in 0..n {
                self.push(figs.to_vec());
            }
        }
    }

    /// A carer walks in from across the room, F7 refusing their track, and
    /// stops near the bathroom door; as they stop a second figure appears
    /// beside them, within F7's reach of the door zone (E-G's split, N-50).
    /// Under the cell the second figure takes the identity and ends the stay;
    /// with the companion rule it is the companion's, and the stay holds.
    #[test]
    fn a_second_figure_beside_the_arriving_carer_does_not_end_the_stay() {
        let carer = |x: usize, p: PerceivedPosture| (x, 14, x + 4, 26, p);
        let second = (40, 14, 44, 26, PerceivedPosture::Standing);
        let mut f = Frames::default();
        f.walk((10..=34).step_by(2), &[]);
        f.hold(10, &[carer(34, PerceivedPosture::Standing), second]);
        f.hold(10, &[carer(34, PerceivedPosture::Standing)]);
        let frames = f.frames;
        let (ps, pc, born) = (placed_alone(second), placed_alone(carer(34, PerceivedPosture::Standing)), placed_alone(carer(10, PerceivedPosture::Walking)));
        // The door zone beyond the second figure, 0.4 m from it.
        let door = beyond(pc, ps, 0.5);
        let zone = |p: &Perceiver, q: [f32; 2]| p.room.dist_to_bathroom_door(q);
        let probe = in_stay(CompanionRule::OFF, door);
        assert!(zone(&probe, ps) < F7_RETURN_BATHROOM_M && zone(&probe, born) > F7_RETURN_BATHROOM_M, "{} {}", zone(&probe, ps), zone(&probe, born));
        assert!(dist(ps, pc) < COMPANION.clear_m, "beside: {}", dist(ps, pc));
        let cell = run(&mut in_stay(CompanionRule::OFF, door), &frames);
        assert!(cell.iter().any(|f| f.resident_state != PersonState::InBathroom), "the cell: the second figure ends the stay");
        let with = run(&mut in_stay(COMPANION, door), &frames);
        assert!(with.iter().all(|f| f.resident_state == PersonState::InBathroom), "{:?}", with.iter().map(|f| f.resident_state).collect::<Vec<_>>());
        assert!(with.iter().flat_map(|f| &f.people).all(|q| q.role == Role::Staff));
    }

    /// A carer arrives at the bathroom door just as the resident comes out
    /// beside them, and she walks away while they stand. Born beside the
    /// arriving carer, she is not given the identity by her first placement;
    /// once she is clear of the carer and their place it is hers, and her
    /// sighting ends the stay at once (rule 3 with (A)); while she is beside
    /// them the stay holds.
    #[test]
    fn the_resident_coming_out_beside_the_arriving_carer_takes_the_identity_once_clear() {
        let carer = (34, 14, 38, 26, PerceivedPosture::Standing);
        let mut f = Frames::default();
        f.walk((10..=34).step_by(2), &[]);
        let out_at = f.frames.len();
        f.walk((40..=64).step_by(2), &[carer]);
        f.hold(10, &[carer, (66, 14, 70, 26, PerceivedPosture::Standing)]);
        let frames = f.frames;
        let (pr, pc) = (placed_alone(walking(40)), placed_alone(carer));
        let door = beyond(pc, pr, 0.3);
        assert!(dist(pr, pc) < COMPANION.clear_m, "she comes out beside the carer: {}", dist(pr, pc));
        let with = run(&mut in_stay(COMPANION, door), &frames);
        let first_r = with.iter().position(|f| f.people.iter().any(|q| q.role == Role::Resident)).expect("she takes the identity");
        assert!(first_r > out_at, "not at once");
        let rpos = with[first_r].people.iter().find(|q| q.role == Role::Resident).and_then(|q| q.position).unwrap();
        assert!(dist(rpos, pc) >= COMPANION.clear_m, "clear of the carer: {}", dist(rpos, pc));
        assert!(with[..first_r].iter().all(|f| f.resident_state == PersonState::InBathroom), "the stay holds while she is beside them");
        assert_ne!(with[first_r].resident_state, PersonState::InBathroom, "clear of the carer, her sighting ends the stay at once");
        assert_ne!(with.last().unwrap().resident_state, PersonState::InBathroom, "her return ends the stay");
        assert!(with.last().unwrap().people.iter().any(|q| q.role == Role::Resident && q.bbox_px[0] == 264.0), "the identity is on her");
    }

    /// A carer has stood at the bathroom door (their place); the resident
    /// comes out beside them, farther than `place_m` from their place, and
    /// walks away. A settled companion's second figures fall at their
    /// place, so she is not one: her return is the cell's, frame for frame.
    /// A figure that appears within `place_m` of the standing carer's place
    /// (their second figure) does not take the identity, and the stay holds.
    #[test]
    fn beside_a_standing_carer_the_place_decides() {
        let carer = (34, 14, 38, 26, PerceivedPosture::Standing);
        let mut lead = Frames::default();
        lead.walk((10..=34).step_by(2), &[]);
        lead.hold(15, &[carer]);
        let (pc, pr) = (placed_alone(carer), placed_alone(walking(44)));
        let mut out = lead.clone();
        out.walk((44..=68).step_by(2), &[carer]);
        assert!(dist(pr, pc) < COMPANION.clear_m && dist(pr, pc) > COMPANION.place_m, "beside the carer, off their place: {}", dist(pr, pc));
        let door = beyond(pc, pr, 0.3);
        let states = |c: CompanionRule, f: &[(f32, Vec<Figure>)]| run(&mut in_stay(c, door), f).iter().map(|x| x.resident_state).collect::<Vec<_>>();
        let cell = states(CompanionRule::OFF, &out.frames);
        assert!(cell.iter().any(|s| *s != PersonState::InBathroom), "the cell: her return ends the stay");
        assert_eq!(states(COMPANION, &out.frames), cell, "her return is the cell's");
        // The carer's second figure, one cell's gap from them, at their place.
        let second = (39, 14, 43, 26, PerceivedPosture::Standing);
        let ps = placed_alone(second);
        assert!(dist(ps, pc) <= COMPANION.place_m, "at the carer's place: {}", dist(ps, pc));
        let mut split = lead;
        split.hold(10, &[carer, second]);
        assert!(states(COMPANION, &split.frames).iter().all(|s| *s == PersonState::InBathroom), "the second figure does not end the stay");
    }

    /// The resident first placed inside the bathroom door zone, beside a
    /// carer standing at the door, came out of the door: she is not the
    /// companion's second figure, and her return is the cell's, frame for frame.
    #[test]
    fn the_resident_first_seen_inside_the_door_zone_beside_the_carer_returns_as_by_the_cell() {
        let carer = (34, 14, 38, 26, PerceivedPosture::Standing);
        let mut f = Frames::default();
        f.walk((10..=34).step_by(2), &[]);
        f.hold(15, &[carer]);
        f.walk((40..=64).step_by(2), &[carer]);
        let frames = f.frames;
        let (pr, pc) = (placed_alone(walking(40)), placed_alone(carer));
        assert!(dist(pr, pc) < COMPANION.clear_m, "beside the carer: {}", dist(pr, pc));
        // The door zone centred on her first placement: she is first seen inside it.
        let probe = in_stay(COMPANION, pr);
        assert_eq!(probe.room.dist_to_bathroom_door(pr), 0.0);
        let cell = run(&mut in_stay(CompanionRule::OFF, pr), &frames);
        let with = run(&mut in_stay(COMPANION, pr), &frames);
        assert!(cell.iter().any(|f| f.resident_state != PersonState::InBathroom), "the cell ends the stay");
        assert_eq!(with.iter().map(|f| f.resident_state).collect::<Vec<_>>(), cell.iter().map(|f| f.resident_state).collect::<Vec<_>>());
    }

    /// A carer stands at the bathroom door (a companion's place), then walks
    /// back across the room and out of view; later the resident comes out
    /// alone. The departed carer holds no place (no one seen stands at it),
    /// so the resident's return is the cell's: she takes the identity and
    /// the stay ends, at most a second after the cell's leave.
    #[test]
    fn the_resident_returning_alone_after_the_carer_left_is_found_as_by_the_cell() {
        let carer = (34, 14, 38, 26, PerceivedPosture::Standing);
        let mut f = Frames::default();
        f.walk((10..=34).step_by(2), &[]);
        f.hold(15, &[carer]);
        f.walk((10..=32).rev().step_by(2), &[]);
        f.hold(15, &[]);
        f.walk((40..=64).step_by(2), &[]);
        let frames = f.frames;
        let (pr, pc) = (placed_alone(walking(40)), placed_alone(carer));
        let door = beyond(pc, pr, 0.3);
        let leave = |c: CompanionRule| run(&mut in_stay(c, door), &frames).iter().position(|f| f.resident_state != PersonState::InBathroom);
        let (cell, with) = (leave(CompanionRule::OFF).expect("the cell ends the stay"), leave(COMPANION).expect("so does the rule"));
        assert!(cell >= frames.len() - 13, "the cell's leave is the resident's return: {cell}");
        assert!(with <= cell + 5, "at most a second after the cell's: {with} {cell}");
    }

    /// Off (`CompanionRule::OFF`), as in the shipped default, the rule keeps
    /// nothing and changes nothing.
    #[test]
    fn the_companion_rule_is_off_in_the_shipped_configuration() {
        assert_eq!(PerceptionConfig::default().identity.companion, CompanionRule::OFF);
        assert_eq!(IdentityConfig::default().companion, CompanionRule::OFF);
        assert!(!CompanionRule::OFF.on() && COMPANION.on());
        let h = POPULATION_STATURE_M.unwrap();
        let c1 = companion_fix(h);
        assert_eq!(c1.identity.companion, COMPANION_RULE);
        assert_eq!(PerceptionConfig { identity: IdentityConfig { companion: CompanionRule::OFF, ..c1.identity }, ..c1 }, n44_fix_with(h, F7_RETURN_BATHROOM_M), "C1 is the cell and the rule");
    }

    /// The shipped default is Part E5's R+P (E5.4): Part E3's cell with the
    /// placement check at `JOINT_CHECK_M` (1.0 m), and nothing else changed:
    /// exclusive peaks and the companion rule stay off.
    #[test]
    fn the_shipped_default_is_the_cell_with_the_placement_check() {
        let h = POPULATION_STATURE_M.unwrap();
        let (d, cell) = (PerceptionConfig::default(), n44_fix_with(h, F7_RETURN_BATHROOM_M));
        assert_eq!(d, placement_fix(h));
        assert_eq!((d.joint_check_m, JOINT_CHECK_M), (1.0, 1.0));
        assert_eq!(PerceptionConfig { joint_check_m: cell.joint_check_m, ..d }, cell, "R+P differs from the cell only in P");
        assert!(cell.joint_check_m.is_infinite() && !d.decode.exclusive_keypoints && !d.identity.companion.on());
    }

    /// The identity rules' Debug form names the companion rule only when it
    /// is on: the shipped default reads as the derived form of the rules
    /// before it, and C1 as that form and the rule.
    #[test]
    fn the_companion_rule_shows_in_a_configuration_only_when_on() {
        let i = PerceptionConfig::default().identity;
        let before = format!(
            "IdentityConfig {{ hold_s: {:?}, handover_px: {:?}, door_staff_m: {:?}, return_bathroom_m: {:?}, return_exit_m: {:?} }}",
            i.hold_s, i.handover_px, i.door_staff_m, i.return_bathroom_m, i.return_exit_m
        );
        assert_eq!(format!("{i:?}"), before);
        let c1 = companion_fix(POPULATION_STATURE_M.unwrap()).identity;
        let head = before.strip_suffix(" }").unwrap();
        assert_eq!(format!("{c1:?}"), format!("{head}, companion: {COMPANION_RULE:?} }}"));
    }

    /// The configuration's Debug form names the placement check only when it
    /// is set. Part E3's cell reads as before Part E5: the derived form of the
    /// fields before the check, with the decoder and the identity rules in
    /// theirs (exclusive peaks and the companion rule off, so not named). With
    /// the check set (E5's 1.0 m, as in the shipped default since E5.4), it
    /// stands between the placement and the identity rules, where the derived
    /// form puts it.
    #[test]
    fn the_placement_check_shows_in_a_configuration_only_when_set() {
        let c = n44_fix_with(POPULATION_STATURE_M.unwrap(), F7_RETURN_BATHROOM_M);
        assert!(!c.decode.exclusive_keypoints && !c.identity.companion.on() && !c.joint_check_m.is_finite(), "every E4 and E5 rule off in Part E3's cell");
        let before = format!(
            "PerceptionConfig {{ decode: {:?}, gate_px: {:?}, gate_m: {:?}, state: {:?}, with_aid_m: {:?}, aid_adjacent_px: {:?}, aid_hold_s: {:?}, walker: {:?}, placement: {:?}, identity: {:?} }}",
            c.decode, c.gate_px, c.gate_m, c.state, c.with_aid_m, c.aid_adjacent_px, c.aid_hold_s, c.walker, c.placement, c.identity
        );
        assert_eq!(format!("{c:?}"), before);
        assert!(!before.contains("exclusive_keypoints") && !before.contains("companion") && !before.contains("joint_check_m"), "{before}");
        let set = PerceptionConfig { joint_check_m: 1.0, ..c };
        let at = before.find(", identity: ").unwrap();
        assert_eq!(format!("{set:?}"), format!("{}, joint_check_m: 1.0{}", &before[..at], &before[at..]));
        assert_eq!(format!("{:?}", PerceptionConfig::default()), format!("{set:?}"), "the shipped default is the cell with the check");
    }

    /// The C2 development plan's values (P.5): A1's 0.3 m within 6.0 s, B1's 5 frames.
    const A1: HoldAllowance = HoldAllowance { extra_m: 0.3, within_s: 6.0 };
    const B1_FRAMES: u32 = state::CONFIRM_FRAMES;

    /// A 0.2 m square door zone whose near edge is `d` beyond `p` along x.
    fn door_beyond(p: [f32; 2], d: f32) -> Vec<[f32; 2]> {
        let c = [p[0] + d + 0.1, p[1]];
        vec![[c[0] - 0.1, c[1] - 0.1], [c[0] + 0.1, c[1] - 0.1], [c[0] + 0.1, c[1] + 0.1], [c[0] - 0.1, c[1] + 0.1]]
    }

    /// A1 (the hold allowance): the resident stands 1.2 m from the bathroom
    /// door zone, beyond the state filter's 1.0 m, and is then unseen. The
    /// perceiver holds her state (she was last seen away from the door) for
    /// `hold_s`, 5 s, and the gone rule fires `gone_frames`, 3 frames at 5 Hz,
    /// later: 5.6 s after her last sighting, inside A1's 6.0 s. Without A1 the
    /// hold runs out into OutOfView; with it into InBathroom, on the same
    /// frame (the stay's start is unchanged). Last placed 1.4 m away, beyond
    /// 1.3 m, or with a window shorter than 5.6 s, OutOfView as without it.
    /// Last seen 0.8 m from the door she is not held, and InBathroom comes
    /// after the 3 gone frames, with or without A1.
    #[test]
    fn a1_lets_a_hold_that_runs_out_near_the_door_end_in_the_bathroom() {
        let fig = (30, 16, 34, 28, PerceivedPosture::Standing);
        let mut frames = at(0.0, 10, vec![fig]);
        frames.extend(at(2.0, 40, vec![]));
        let p = run(&mut perceiver(IdentityConfig::default()), &frames[..3])[2].people[0].position.unwrap();
        let last_seen = frames[9].0;
        let gone = |allowance: HoldAllowance, door_m: f32| {
            let mut q = perceiver(IdentityConfig { hold_allowance: allowance, ..IdentityConfig::default() });
            q.room.bathroom_door = door_beyond(p, door_m);
            assert!((q.room.dist_to_bathroom_door(p) - door_m).abs() < 1e-4);
            let out = run(&mut q, &frames);
            let k = out.iter().position(|f| matches!(f.resident_state, PersonState::InBathroom | PersonState::OutOfView)).expect("gone");
            (k, out[k].resident_state, frames[k].0 - last_seen)
        };
        let hold_s = IdentityConfig::default().hold_s;
        let rate_hz = 5.0;
        let to_gone_s = hold_s + state::GONE_FRAMES as f32 / rate_hz;
        assert!((to_gone_s - 5.6).abs() < 1e-6 && to_gone_s <= A1.within_s, "5 s of hold and 3 gone frames: 5.6 s, inside 6.0 s");
        let (k0, s0, dt) = gone(HoldAllowance::OFF, 1.2);
        assert_eq!(s0, PersonState::OutOfView, "without A1");
        assert!((dt - to_gone_s).abs() < 0.25, "the gone rule fired {dt:.2} s after the last sighting");
        let (k1, s1, _) = gone(A1, 1.2);
        assert_eq!((k1, s1), (k0, PersonState::InBathroom), "with A1: InBathroom on the same frame");
        assert_eq!(gone(A1, 1.4).1, PersonState::OutOfView, "beyond 1.3 m");
        assert_eq!(gone(HoldAllowance { within_s: 5.0, ..A1 }, 1.2).1, PersonState::OutOfView, "a window shorter than the hold");
        let (k2, s2, dt2) = gone(HoldAllowance::OFF, 0.8);
        assert_eq!((gone(A1, 0.8), s2), ((k2, s2, dt2), PersonState::InBathroom), "not held at the door: as without A1");
        assert!(dt2 < 1.0, "{dt2}");
        assert!(!IdentityConfig::default().hold_allowance.on() && !PerceptionConfig::default().identity.hold_allowance.on(), "off in the shipped default");
    }

    /// A1's floor bound (the plan's note 4, N4.5): the resident lies on the
    /// floor until her state is held there (StateFilter::settled_on_floor),
    /// 1.05, 1.2 or 1.28 m from the bathroom door zone, and is then unseen.
    /// The hold runs out and the gone rule fires inside A1's window, her
    /// state held since her last sighting, the case A1 widens for a resident
    /// last seen off the floor. Her last state is a floor state, so the
    /// output is the same, frame for frame, with A1 on and off: OutOfView.
    #[test]
    fn a1_leaves_a_resident_held_on_the_floor_as_without_it() {
        let lying = (30, 24, 40, 28, PerceivedPosture::LyingOnFloor);
        let mut frames = at(0.0, 30, vec![lying]);
        frames.extend(at(6.0, 40, vec![]));
        let p = run(&mut perceiver(IdentityConfig::default()), &frames[..5])[4].people[0].position.unwrap();
        let last_seen = frames[29].0;
        for door_m in [1.05, 1.2, 1.28] {
            let with = |allowance: HoldAllowance| {
                let mut q = perceiver(IdentityConfig { hold_allowance: allowance, ..IdentityConfig::default() });
                q.room.bathroom_door = door_beyond(p, door_m);
                assert!((q.room.dist_to_bathroom_door(p) - door_m).abs() < 1e-4);
                let mut out = run(&mut q, &frames[..30]);
                assert!(q.filter.settled_on_floor(), "held on the floor at {door_m} m");
                let mut gone = None;
                for (t, figs) in &frames[30..] {
                    let f = q.perceive_outputs(*t, &outputs(figs));
                    if gone.is_none() && matches!(f.resident_state, PersonState::InBathroom | PersonState::OutOfView) {
                        gone = Some((f.resident_state, q.held_since_seen, *t - last_seen));
                    }
                    out.push(f);
                }
                (out, gone.expect("gone"))
            };
            let (off, (s0, held, dt)) = with(HoldAllowance::OFF);
            assert!(held && dt <= A1.within_s, "at {door_m} m: held since the last sighting, gone {dt:.2} s after it");
            assert_eq!(s0, PersonState::OutOfView, "at {door_m} m");
            let (on, _) = with(A1);
            assert_eq!(on, off, "at {door_m} m: A1 changes nothing");
        }
    }

    /// One frame's detections of `d` alone, placed as `p` places it.
    fn alone(p: &Perceiver, d: &PersonDetection) -> FrameDetections {
        let (pos, by) = p.position(d, &outputs(&[]));
        FrameDetections { decoded: decode::Decoded { people: vec![d.clone()], walker: None, walkers: Vec::new(), robot: None }, positions: vec![pos], placed: vec![by] }
    }

    /// B1 (no phantom takes a stay's identity), the four cases of the plan's
    /// note 2 (N2.1) and note 3: while InBathroom, a figure takes the identity
    /// only on its 5th frame on end placed by a joint with at least three sure
    /// joints of known height: one placed by its hips (`Joint(8)`, a third
    /// joint sure), one by its lowest sure joint (the knees, `Joint(10)`);
    /// never one with 2 such joints (the hips alone), nor one whose run is 4
    /// frames, broken, then 4 again. Outside InBathroom, and with the rule
    /// off, the figure takes it once confirmed, as before.
    #[test]
    fn b1_lets_only_a_figure_placed_by_joints_on_five_frames_take_a_stays_identity() {
        let h = POPULATION_STATURE_M.unwrap();
        let at_ = [3.0, 2.5];
        let mut knees = [0.9; 14];
        knees[8] = 0.1;
        knees[9] = 0.1;
        let mut hips_only = [0.1; 14];
        hips_only[8] = 0.9;
        hips_only[9] = 0.9;
        let (hips, lowest, two) = (upright_figure(at_, h, [0.9; 14]), upright_figure(at_, h, knees), upright_figure(at_, h, hips_only));
        let first_taken = |joint_frames: u32, start: PersonState, seq: &[&PersonDetection]| {
            let mut p = perceiver(IdentityConfig { joint_frames, ..IdentityConfig::default() });
            p.cfg.placement = Placement::Upright { stature_m: h };
            p.filter = state::StateFilter::with_config(start, p.cfg.state);
            seq.iter().enumerate().find_map(|(i, d)| {
                let f = p.perceive_detections(i as f32 * 0.2, &alone(&p, d));
                f.people.iter().any(|q| q.role == Role::Resident).then_some(i)
            })
        };
        let mut probe = perceiver(IdentityConfig::default());
        probe.cfg.placement = Placement::Upright { stature_m: h };
        assert_eq!(alone(&probe, &hips).placed[0], PlacedBy::Joint(8), "the hips");
        assert!(probe.joint_floor_points(&hips).len() >= 3);
        assert_eq!(alone(&probe, &lowest).placed[0], PlacedBy::Joint(10), "the knees, the lowest sure joint");
        assert!(probe.joint_floor_points(&lowest).len() >= 3);
        assert_eq!((alone(&probe, &two).placed[0], probe.joint_floor_points(&two).len()), (PlacedBy::Joint(8), 2), "the hips alone");
        let stay = PersonState::InBathroom;
        let fifth = Some(B1_FRAMES as usize - 1);
        assert_eq!(first_taken(B1_FRAMES, stay, &[&hips; 12]), fifth, "by the hips: on the 5th frame");
        assert_eq!(first_taken(B1_FRAMES, stay, &[&lowest; 12]), fifth, "by the lowest joint: on the 5th frame");
        assert_eq!(first_taken(B1_FRAMES, stay, &[&two; 12]), None, "2 sure joints: never");
        let broken = [&hips, &hips, &hips, &hips, &two, &hips, &hips, &hips, &hips];
        assert_eq!(first_taken(B1_FRAMES, stay, &broken), None, "4 frames, broken, 4 again: never");
        let then = [&broken[..], &[&hips]].concat();
        assert_eq!(first_taken(B1_FRAMES, stay, &then), Some(9), "the 5th of a new run");
        let confirmed = Some(track::CONFIRM_HITS as usize - 1);
        assert_eq!(first_taken(0, stay, &[&two; 12]), confirmed, "off: once confirmed");
        assert_eq!(first_taken(B1_FRAMES, PersonState::Standing, &[&two; 12]), confirmed, "outside InBathroom: once confirmed");
        assert_eq!(PerceptionConfig::default().identity.joint_frames, 0, "off in the shipped default");
    }

    /// B3 (the identity cannot outlast the stay's start): the resident walks
    /// to the bathroom door and is unseen; on the frame the gone rule puts her
    /// in the bathroom her track loses the identity, while without B3 it
    /// keeps it. Her track seen again then takes it back only by the return
    /// rule: first placed 0.4 m from the door zone, beyond a 0.1 m reach, it
    /// does not, and the stay holds; without B3 the track still held it, and
    /// its sighting ends the stay.
    #[test]
    fn b3_takes_the_identity_from_its_holder_when_the_stay_starts() {
        let fig = (30, 16, 34, 28, PerceivedPosture::Walking);
        let mut frames = at(0.0, 10, vec![fig]);
        frames.extend(at(2.0, 3, vec![]));
        frames.extend(at(2.6, 10, vec![fig]));
        let p = run(&mut perceiver(IdentityConfig::default()), &frames[..3])[2].people[0].position.unwrap();
        let go = |drops: bool| {
            let mut q = perceiver(IdentityConfig { stay_drops_identity: drops, return_bathroom_m: 0.1, ..IdentityConfig::default() });
            q.room.bathroom_door = door_beyond(p, 0.4);
            let mut held = Vec::new();
            let out: Vec<PerceptionFrame> = frames
                .iter()
                .map(|(t, figs)| {
                    let f = q.perceive_outputs(*t, &outputs(figs));
                    held.push(q.resident_track());
                    f
                })
                .collect();
            (out, held)
        };
        let (with, held) = go(true);
        let entry = with.iter().position(|f| f.resident_state == PersonState::InBathroom).expect("in the bathroom");
        assert_eq!(entry, 12, "after the 3 gone frames");
        assert!(held[entry - 1].is_some() && held[entry].is_none(), "dropped on the stay's first frame: {held:?}");
        assert!(with[entry..].iter().all(|f| f.resident_state == PersonState::InBathroom), "her track takes it back only by the return rule");
        assert!(with[entry..].iter().flat_map(|f| &f.people).all(|q| q.role == Role::Staff));
        let (without, held) = go(false);
        assert_eq!(without[entry].resident_state, PersonState::InBathroom);
        assert_eq!(held[entry], held[entry - 1], "without B3 the track keeps it");
        assert_ne!(without.last().unwrap().resident_state, PersonState::InBathroom, "and its sighting ends the stay");
        assert!(!PerceptionConfig::default().identity.stay_drops_identity, "off in the shipped default");
    }

    /// The companion rule's place claims (`place_claims`, the C2 plan's P.3):
    /// a carer stands at the bathroom door through the stay (a place, with
    /// them settled at it), and a second figure of theirs appears within
    /// `place_m` of it: that birth is claimed on its first frame, and no other
    /// frame claims one. Off, nothing is claimed.
    #[test]
    fn a_birth_at_a_settled_companions_place_is_claimed() {
        let carer = (34, 14, 38, 26, PerceivedPosture::Standing);
        let second = (39, 14, 43, 26, PerceivedPosture::Standing);
        let mut f = Frames::default();
        f.walk((10..=34).step_by(2), &[]);
        f.hold(15, &[carer]);
        let born_at = f.frames.len();
        f.hold(10, &[carer, second]);
        let frames = f.frames;
        let (pc, ps) = (placed_alone(carer), placed_alone(second));
        assert!(dist(ps, pc) <= COMPANION.place_m, "{}", dist(ps, pc));
        let door = beyond(pc, placed_alone(walking(44)), 0.3);
        let claims = |c: CompanionRule| {
            let mut p = in_stay(c, door);
            frames.iter().map(|(t, figs)| {
                p.perceive_outputs(*t, &outputs(figs));
                p.place_claims(*t)
            }).collect::<Vec<_>>()
        };
        let on = claims(COMPANION);
        assert_eq!(on[born_at].len(), 1, "the second figure's birth: {on:?}");
        assert!(on.iter().enumerate().all(|(i, c)| i == born_at || c.is_empty()), "{on:?}");
        assert!(claims(CompanionRule::OFF).iter().all(|c| c.is_empty()));
    }

    /// The C2 development rules (A1, B1, B3 in the identity rules, B2 in the
    /// state filter) each show in a configuration's Debug form only when on,
    /// after the rules before them; off, as in every shipped configuration,
    /// the form is the one before them.
    #[test]
    fn the_c2_rules_show_in_a_configuration_only_when_on() {
        let c1 = companion_fix(POPULATION_STATURE_M.unwrap());
        let before = format!("{:?}", c1.identity);
        let head = before.strip_suffix(" }").unwrap();
        let with = |i: IdentityConfig| format!("{i:?}");
        assert_eq!(with(IdentityConfig { hold_allowance: A1, ..c1.identity }), format!("{head}, hold_allowance: {A1:?} }}"));
        assert_eq!(with(IdentityConfig { joint_frames: 5, ..c1.identity }), format!("{head}, joint_frames: 5 }}"));
        assert_eq!(with(IdentityConfig { stay_drops_identity: true, ..c1.identity }), format!("{head}, stay_drops_identity: true }}"));
        assert!(!before.contains("hold_allowance") && !before.contains("joint_frames") && !before.contains("stay_drops_identity"), "{before}");
        let b2 = PerceptionConfig { state: state::StateConfig { stay_ends_at_door: true, ..c1.state }, ..c1 };
        assert!(format!("{b2:?}").contains("bathroom_return: true, stay_ends_at_door: true }") && !format!("{c1:?}").contains("stay_ends_at_door"));
        for d in [PerceptionConfig::default(), PerceptionConfig::p0(), n44_fix_with(POPULATION_STATURE_M.unwrap(), F7_RETURN_BATHROOM_M)] {
            let s = format!("{d:?}");
            assert!(["hold_allowance", "joint_frames", "stay_drops_identity", "stay_ends_at_door"].iter().all(|x| !s.contains(x)), "{s}");
        }
    }

    /// `detections` reads nothing the perceiver has seen: one frame's
    /// detections, taken by a fresh perceiver before any frame was run, fed
    /// through `perceive_detections`, give every frame `perceive_outputs`
    /// gives, under P0 and under the shipped configuration.
    #[test]
    fn the_two_stages_are_perceive_outputs_whatever_was_seen_before() {
        let walk = PerceivedPosture::Walking;
        let mut frames = at(0.0, 6, vec![(30, 20, 34, 30, walk)]);
        frames.extend(at(1.2, 4, vec![(30, 20, 34, 30, walk), (47, 20, 51, 30, PerceivedPosture::Standing)]));
        frames.extend(at(2.0, 3, vec![]));
        frames.extend(at(2.6, 5, vec![(36, 24, 42, 28, PerceivedPosture::LyingOnFloor)]));
        for cfg in [PerceptionConfig::p0(), PerceptionConfig::default()] {
            let fresh = || {
                let mut p = perceiver(IdentityConfig::default());
                p.cfg = cfg;
                p.filter = state::StateFilter::with_config(p.room.initial_state, cfg.state);
                p
            };
            let (mut a, mut b) = (fresh(), fresh());
            let ahead: Vec<FrameDetections> = frames.iter().map(|(_, figs)| fresh().detections(&outputs(figs))).collect();
            for ((t, figs), d) in frames.iter().zip(&ahead) {
                assert_eq!(a.perceive_outputs(*t, &outputs(figs)), b.perceive_detections(*t, d), "at {t:.1} s");
                assert_eq!(a.placed_by(), b.placed_by());
            }
        }
    }

    #[test]
    fn a_resident_hidden_for_a_moment_keeps_their_state() {
        let bed = (30, 20, 36, 30, PerceivedPosture::LyingInBed);
        let mut frames = at(0.0, 10, vec![bed]);
        frames.extend(at(2.0, 10, vec![]));
        let v1 = run(&mut perceiver(IdentityConfig::OFF), &frames);
        let v2 = run(&mut perceiver(ON), &frames);
        assert_eq!(v1[9].resident_state, PersonState::LyingInBed);
        assert_eq!(v1.last().unwrap().resident_state, PersonState::OutOfView);
        assert!(v2.iter().all(|f| f.resident_state == PersonState::LyingInBed));
    }

    #[test]
    fn the_figure_reappearing_where_the_resident_was_is_the_resident() {
        let walk = PerceivedPosture::Walking;
        let mut frames = at(0.0, 8, vec![(30, 20, 34, 30, walk)]);
        // Merged out of sight for a moment, then two figures: one 13 cells
        // (52 px, beyond the tracker's 48 px gate) from the resident's last
        // place, one far away.
        frames.extend(at(1.6, 2, vec![]));
        frames.extend(at(2.0, 10, vec![(43, 20, 47, 30, walk), (5, 30, 9, 40, walk)]));
        let v1 = run(&mut perceiver(IdentityConfig::OFF), &frames);
        let v2 = run(&mut perceiver(ON), &frames);
        let resident_box = |f: &PerceptionFrame| {
            f.people
                .iter()
                .find(|p| p.role == Role::Resident)
                .map(|p| p.bbox_px[0])
        };
        // v1 loses the resident (two confirmed strangers); v2 hands the identity over.
        assert_eq!(v1.last().unwrap().resident_state, PersonState::OutOfView);
        assert_eq!(v2.last().unwrap().resident_state, PersonState::Walking);
        assert_eq!(resident_box(v2.last().unwrap()), Some(43.0 * 4.0));
    }

    #[test]
    fn a_figure_coming_in_at_the_door_is_staff() {
        let cal = calib();
        let exit = [4.5, 0.95];
        // First seen a step inside the door (the camera hangs beside it).
        let inside = [3.9, 1.0, 1.1];
        let (u, v) = cal.project(inside).unwrap();
        let (gx, gy) = ((u / 4.0) as usize, ((v + 6.0) / 4.0) as usize);
        assert!((3..GRID_W - 3).contains(&gx) && (5..48 - 5).contains(&gy), "door at cell ({gx}, {gy})");
        let door_fig = (gx - 2, gy - 4, gx + 2, gy + 4, PerceivedPosture::Walking);
        let bed = (30, 20, 36, 30, PerceivedPosture::LyingInBed);
        // The resident sleeps; a carer comes in at the door; the resident
        // drops out of view (behind the carer) while the carer stays.
        let mut frames = at(0.0, 5, vec![bed]);
        frames.extend(at(1.0, 5, vec![bed, door_fig]));
        frames.extend(at(2.0, 20, vec![door_fig]));
        let carer_x0 = (door_fig.0 * 4) as f32;
        let is_carer = |p: &&PerceivedPerson| p.bbox_px[0] == carer_x0;
        let mut with_exit = perceiver(ON);
        with_exit.set_exits(vec![exit]);
        let v2 = run(&mut with_exit, &frames);
        let carer_seen = v2.iter().flat_map(|f| &f.people).filter(is_carer).count();
        assert!(carer_seen > 10, "the carer was tracked in {carer_seen} frames");
        assert!(
            v2.iter()
                .flat_map(|f| &f.people)
                .filter(is_carer)
                .all(|p| p.role == Role::Staff),
            "the carer was taken for the resident"
        );
        let v1 = run(&mut perceiver(IdentityConfig::OFF), &frames);
        assert!(
            v1.iter()
                .flat_map(|f| &f.people)
                .filter(is_carer)
                .any(|p| p.role == Role::Resident),
            "v1 hands the carer the resident's identity (the failure this rule fixes)"
        );
    }

    #[test]
    fn the_model_id_is_the_whole_sidecar_name_with_the_files_hash() {
        let path = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../perception/models/vigilnet_int8.onnx"
        ));
        let info = ModelInfo::for_model(path).unwrap();
        let side: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path.with_extension("json")).unwrap())
                .unwrap();
        // The name holds commas; v1's hand parser cut it at the first (audit E-17).
        assert_eq!(info.name, side["name"].as_str().unwrap());
        assert!(info.name.contains(','));
        assert_eq!(info.sha256.len(), 64);
    }

    /// Apartment 1's bedroom, as its night's layout has it (the layout record,
    /// fixtures/wing/layout.json): its exits are the door to the living room
    /// (apt-1/door-living on w-bed-east, x 4.5 m, centred at y 0.95 m) and the
    /// patio door (apt-1/door-patio on w-west, x 0, centred at y 0.85 m; B31),
    /// not the bathroom's door.
    #[test]
    fn exits_are_the_rooms_doors_but_the_bathroom() {
        use vigil_contract::fixtures;
        let path = fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::APARTMENT_NIGHT);
        let rec = fixtures::read_recording(&path).expect("apartment 1's night recording");
        let exits = room_exits(&rec.layout, [1.2, 2.0]);
        assert_eq!(exits.len(), 2, "{exits:?}");
        let at = |x: f32, y: f32| exits.iter().any(|e| (e[0] - x).abs() < 0.1 && (e[1] - y).abs() < 0.1);
        assert!(at(4.5, 0.95) && at(0.0, 0.85), "{exits:?}");
    }

    /// The simulator's checkpoint (sim-checkpoint): a perceiver restored with
    /// its tracks, its identity hold and its state filter mid-way (a carer
    /// beside the fallen resident) goes on frame for frame as the original.
    #[cfg(feature = "sim-checkpoint")]
    #[test]
    fn a_restored_perceiver_goes_on_as_the_original() {
        let lying = (30, 24, 40, 28, PerceivedPosture::LyingOnFloor);
        let carer = (60, 20, 64, 32, PerceivedPosture::Walking);
        let mut frames = at(0.0, 10, vec![lying]);
        frames.extend(at(2.0, 10, vec![lying, carer]));
        frames.extend(at(4.0, 4, vec![carer]));
        frames.extend(at(4.8, 10, vec![lying, carer]));
        let mut a = perceiver(IdentityConfig::default());
        run(&mut a, &frames[..16]);
        let mut b = perceiver(IdentityConfig::default());
        b.import_state(a.export_state());
        assert_eq!(format!("{:?}", b.export_state()), format!("{:?}", a.export_state()));
        assert_eq!(run(&mut a, &frames[16..]), run(&mut b, &frames[16..]));
        assert_eq!(a.aid_distance_m(), b.aid_distance_m());
        // With G1 (its state, `GuardState`), restored while she is vanished
        // beside a carer it took for another person, after the carer kneels.
        let kneeling = (42, 26, 50, 32, PerceivedPosture::SittingOnFloor);
        let mut frames = at(0.0, 10, vec![(34, 16, 38, 26, PerceivedPosture::Walking)]);
        frames.extend(at(2.0, 10, vec![(34, 16, 38, 26, PerceivedPosture::Walking), (44, 6, 48, 26, PerceivedPosture::Standing)]));
        frames.extend(at(4.0, 2, vec![(44, 6, 48, 26, PerceivedPosture::Standing)]));
        frames.extend(at(4.4, 20, vec![kneeling]));
        let mut a = guarded(FloorGuard::G1);
        run(&mut a, &frames[..26]);
        assert!(a.floor_guard_acts().proxy, "restored mid-way through G1's proxy");
        let mut b = guarded(FloorGuard::G1);
        b.import_state(a.export_state());
        assert_eq!(format!("{:?}", b.export_state()), format!("{:?}", a.export_state()));
        assert_eq!(run_g(&mut a, &frames[26..]), run_g(&mut b, &frames[26..]));
    }

    /// Part E3's cell is N-44's fix at H with F7's reach. It differs from P0
    /// only by the upright placement at H, the bathroom-return rule and the
    /// return rule at (F7, F5's exit reach). The shipped configuration is the
    /// cell with the placement check (Part E5's R+P), and `Perceiver::new`
    /// (the room node's `Perceiver::load`) starts with it.
    #[test]
    fn the_default_is_part_e3s_cell_and_p0_is_unchanged() {
        let h = POPULATION_STATURE_M.unwrap();
        let (cell, p0) = (n44_fix_with(h, F7_RETURN_BATHROOM_M), PerceptionConfig::p0());
        assert_eq!(PerceptionConfig::default(), PerceptionConfig { joint_check_m: JOINT_CHECK_M, ..cell });
        assert_eq!(cell.placement, Placement::Upright { stature_m: h });
        assert!(cell.state.bathroom_return);
        assert_eq!((cell.identity.return_bathroom_m, cell.identity.return_exit_m), (F7_RETURN_BATHROOM_M, RETURN_EXIT_M));
        assert_eq!(p0.placement, Placement::TorsoPlane);
        assert!(!p0.state.bathroom_return);
        assert!(p0.identity.return_bathroom_m < 0.0 && p0.identity.return_exit_m < 0.0, "F5 off in P0");
        let undo = PerceptionConfig { placement: p0.placement, state: state::StateConfig { bathroom_return: false, ..cell.state }, identity: p0.identity, ..cell };
        assert_eq!(undo, p0, "and nothing else differs");
        let path = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../perception/models/vigilnet_int8.onnx"));
        let p = Perceiver::new(Model::load(path).unwrap(), ModelInfo::for_model(path).unwrap(), calib(), perceiver(IdentityConfig::default()).room.clone());
        assert_eq!(*p.config(), PerceptionConfig::default());
    }
}
