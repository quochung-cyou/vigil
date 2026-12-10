//! `vigil-sitemap/1`: a space (an apartment, or a common area) as the
//! product knows it after onboarding. Nothing here is authored: the robot
//! mapped it (vigil-mapping), and every sensor in the space is registered
//! into the same frame, so their 3D views are one shared 3D world.
//!
//! Frames:
//! - **map frame** (everything below unless named otherwise): the robot's
//!   pose on its dock when mapping started; x forward, y left, z up, metres.
//! - **site frame**: the care home's floor plan. `registration` places the
//!   map in it, so many apartments (each mapped by its own robot) and the
//!   common areas line up on one plan.
//!
//! What staff confirm in the onboarding wizard (zones, door roles, the bed)
//! carries a `ProposalStatus`; the product only acts on confirmed items once
//! the site goes live.

use crate::{FurnitureKind, Opening, RoomKind, SensorKind, Zone, P2, P3};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Format name written in every site map.
pub const SITE_MAP_FORMAT: &str = "vigil-sitemap/1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SiteMap {
    /// [`SITE_MAP_FORMAT`].
    pub format: String,
    /// The space this map covers ("apt-3").
    pub space_id: String,
    /// The robot that mapped it.
    pub robot_id: String,
    /// The LiDAR-plane occupancy (the robot's navigation map before inflation).
    pub occupancy: OccupancyGrid,
    /// Measured from the depth camera, if it saw the ceiling.
    pub ceiling_height_m: Option<f32>,
    /// When it did not: the height up to which it saw free space, so the
    /// ceiling is at least this high where the robot looked. Never set
    /// together with `ceiling_height_m` ([`SiteMap::check_ceiling`]). The
    /// robot's D435, 0.275 m up and tilted 12°, its image's top edge 28.56°
    /// above its axis, fuses depth to 3.0 m along that axis, so up to 0.275 +
    /// 3.0 · (sin 12° + tan 28.56° · cos 12°) ≈ 2.50 m above the floor: a
    /// 2.4 m ceiling is within its reach (sources: vigil_mapping::ceiling).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub ceiling_lower_bound_m: Option<f32>,
    pub rooms: Vec<MappedRoom>,
    /// Wall centre lines; `thicknessM` measured where both faces were seen.
    pub walls: Vec<MappedWall>,
    pub doors: Vec<MappedDoor>,
    pub furniture: Vec<MappedFurniture>,
    pub zones: Vec<MappedZone>,
    pub places: MappedPlaces,
    /// Every sensor in the space, registered into the map frame.
    pub sensors: Vec<RegisteredSensor>,
    /// Where this map sits on the care home's floor plan.
    pub registration: Option<SiteRegistration>,
    /// The fused 3D surface (TSDF → triangle mesh) beside this file.
    pub mesh: Option<MeshRef>,
    pub quality: MappingQuality,
    /// The surfaces the robot localises against. A map without them cannot
    /// be provisioned: the occupancy grid is for planning, and its 4 cm cells
    /// put every surface 0–4 cm off, a ~1 cm localisation bias.
    #[serde(default)]
    #[ts(optional, as = "Option<MapSurfaces>")]
    pub surfaces: MapSurfaces,
}

impl SiteMap {
    /// A ceiling is measured, or bounded from below, or neither; never both
    /// (a reader taking either as the ceiling would be told two things).
    pub fn check_ceiling(&self) -> Result<(), String> {
        match (self.ceiling_height_m, self.ceiling_lower_bound_m) {
            (Some(h), Some(b)) => Err(format!("site map {}: ceiling measured at {h} m and also bounded below at {b} m", self.space_id)),
            _ => Ok(()),
        }
    }

    /// A map document as it arrives (a robot's upload, the site gateway's map
    /// slot): parsed, then written again, and refused if any key of `doc`, at
    /// any depth, is not in what was written. A key whose value is null may be
    /// missing (`ceilingLowerBoundM` is not written when None). So a document
    /// carries nothing the type does not, such as a `"thumbnail"` beside the
    /// map: plain `serde_json::from_str` drops such a key on reading, but the
    /// stored text keeps it and devices are served it again (N-20). Only
    /// ingest is strict: stored maps are read with `from_str`, so a stored row
    /// is never judged again. The serde attributes of the types are unchanged.
    pub fn parse_strict(doc: &str) -> Result<SiteMap, String> {
        let original: serde_json::Value = serde_json::from_str(doc).map_err(|e| format!("not JSON: {e}"))?;
        let map: SiteMap = serde_json::from_str(doc).map_err(|e| format!("not a {SITE_MAP_FORMAT} document: {e}"))?;
        let written = serde_json::to_value(&map).map_err(|e| format!("the map does not write again: {e}"))?;
        match first_unknown(&original, &written, "") {
            Some(path) => Err(format!("not a {SITE_MAP_FORMAT} document: {path} is not part of a site map")),
            None => Ok(map),
        }
    }
}

/// The first place where `original` has a key (or a shape) that `written`
/// lacks, as a JSON pointer whose keys are cut to 40 characters (the reason
/// goes back to the device and into logs). Scalars are not compared: numbers
/// may print differently once read.
fn first_unknown(original: &serde_json::Value, written: &serde_json::Value, at: &str) -> Option<String> {
    use serde_json::Value;
    let key = |k: &str| format!("{at}/{}", k.chars().take(40).collect::<String>());
    match (original, written) {
        (Value::Object(a), Value::Object(b)) => a.iter().find_map(|(k, v)| match b.get(k) {
            Some(w) => first_unknown(v, w, &key(k)),
            None if v.is_null() => None,
            None => Some(key(k)),
        }),
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            a.iter().zip(b).enumerate().find_map(|(i, (v, w))| first_unknown(v, w, &key(&i.to_string())))
        }
        (Value::Object(_) | Value::Array(_), _) => Some(if at.is_empty() { "/".into() } else { at.into() }),
        _ => None,
    }
}

/// The LiDAR-plane surfaces of a map, for localisation: the mapping run's
/// returns at their keyframes' optimised poses, one point per `spacingM`
/// cell (the mean of the returns in it), map frame.
///
/// `points`: `count` little-endian i16 pairs (x, y), each coordinate an
/// integer multiple of `quantM` (x metres = x·`quantM`), as standard padded
/// base64 (RFC 4648 §4). A run maps ~8 000 points (~43 KB here; as JSON
/// number pairs they were ~90 KB compact and ~4× that pretty-printed).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MapSurfaces {
    pub spacing_m: f32,
    pub quant_m: f32,
    pub count: u32,
    pub points: String,
}

impl MapSurfaces {
    /// `points` (metres, map frame) quantised to `quant_m`; fails for a
    /// point beyond the i16 range (±163 m at 5 mm).
    pub fn encode(points: &[[f64; 2]], spacing_m: f32, quant_m: f32) -> Result<MapSurfaces, String> {
        use base64::Engine;
        let q = |v: f64| -> Result<i16, String> {
            let k = (v / quant_m as f64).round();
            if k.abs() > i16::MAX as f64 {
                return Err(format!("surface point {v:.2} m is beyond the {:.0} m range", i16::MAX as f64 * quant_m as f64));
            }
            Ok(k as i16)
        };
        let mut bytes = Vec::with_capacity(points.len() * 4);
        for p in points {
            bytes.extend_from_slice(&q(p[0])?.to_le_bytes());
            bytes.extend_from_slice(&q(p[1])?.to_le_bytes());
        }
        Ok(MapSurfaces { spacing_m, quant_m, count: points.len() as u32, points: base64::engine::general_purpose::STANDARD.encode(bytes) })
    }

    /// The points in metres, map frame; fails if `points` is not `count`
    /// pairs of valid base64.
    pub fn decode(&self) -> Result<Vec<P2>, String> {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD.decode(&self.points).map_err(|e| format!("surfaces: {e}"))?;
        if bytes.len() != self.count as usize * 4 {
            return Err(format!("surfaces: {} bytes for {} points", bytes.len(), self.count));
        }
        Ok(bytes
            .chunks_exact(4)
            .map(|c| [i16::from_le_bytes([c[0], c[1]]) as f32 * self.quant_m, i16::from_le_bytes([c[2], c[3]]) as f32 * self.quant_m])
            .collect())
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

/// Three-state occupancy, run-length encoded.
///
/// `cells`: comma-separated runs `<state><count>`, state `u` unknown, `f`
/// free, `o` occupied; cells row-major from the cell at `origin` (index =
/// y·w + x, x along the map frame's x); the counts sum to w·h.
/// Example: `"u3,f2,o1"` is unknown ×3, free ×2, occupied ×1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OccupancyGrid {
    /// Corner of cell (0, 0), metres.
    pub origin: P2,
    pub res: f32,
    pub w: u32,
    pub h: u32,
    pub cells: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum OccupancyState {
    Unknown,
    Free,
    Occupied,
}

impl OccupancyGrid {
    pub fn encode(origin: P2, res: f32, w: u32, h: u32, cells: impl IntoIterator<Item = OccupancyState>) -> Self {
        let mut runs: Vec<(OccupancyState, u32)> = Vec::new();
        for c in cells {
            match runs.last_mut() {
                Some((s, n)) if *s == c => *n += 1,
                _ => runs.push((c, 1)),
            }
        }
        let letter = |s: OccupancyState| match s {
            OccupancyState::Unknown => 'u',
            OccupancyState::Free => 'f',
            OccupancyState::Occupied => 'o',
        };
        let cells = runs.iter().map(|(s, n)| format!("{}{n}", letter(*s))).collect::<Vec<_>>().join(",");
        OccupancyGrid { origin, res, w, h, cells }
    }

    pub fn decode(&self) -> Result<Vec<OccupancyState>, String> {
        let n = self.w as usize * self.h as usize;
        let mut out = Vec::with_capacity(n);
        if self.cells.is_empty() {
            return if n == 0 { Ok(out) } else { Err(format!("no runs for {n} cells")) };
        }
        for (i, run) in self.cells.split(',').enumerate() {
            let mut ch = run.chars();
            let state = match ch.next() {
                Some('u') => OccupancyState::Unknown,
                Some('f') => OccupancyState::Free,
                Some('o') => OccupancyState::Occupied,
                other => return Err(format!("run {i} {run:?}: state {other:?}")),
            };
            let count: usize = ch.as_str().parse().map_err(|e| format!("run {i} {run:?}: {e}"))?;
            out.extend(std::iter::repeat_n(state, count));
        }
        if out.len() != n {
            return Err(format!("runs cover {} cells, grid has {n}", out.len()));
        }
        Ok(out)
    }
}

/// A wall as the robot mapped it: its geometry only. A map cannot see what a
/// wall is built of, so, unlike a layout's `Wall`, it states no
/// construction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MappedWall {
    pub id: String,
    pub a: P2,
    pub b: P2,
    pub thickness_m: f32,
    pub height_m: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MappedRoom {
    pub id: String,
    /// Inferred from what the room contains (bed → bedroom, toilet → bathroom);
    /// `None` until staff name it.
    pub kind: Option<RoomKind>,
    /// Counter-clockwise floor polygon at the wall faces.
    pub polygon: Vec<P2>,
    pub area_m2: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum DoorState {
    /// An opening the robot drove or saw through.
    Open,
    /// A door leaf seen recessed in a wall (a door out of the apartment, closed for the scan).
    Closed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MappedDoor {
    /// The opening in its wall (`kind` Door; `heightM` is the standard door
    /// height unless `heightMeasured`).
    pub opening: Opening,
    pub state: DoorState,
    pub centre: P2,
    /// Ids of the rooms it connects (one for an exterior door).
    pub connects: Vec<String>,
    pub height_measured: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MappedFurniture {
    /// Footprint, yaw and size as measured; `kind` the best match of its size
    /// and height to the product's furniture priors.
    pub item: crate::Furniture,
    pub room_id: Option<String>,
    /// How well the size and height fit `kind`'s prior, 0–1.
    pub kind_score: f32,
    /// Runner-up kind, if the match was close.
    pub alternative: Option<FurnitureKind>,
    pub height_measured: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum ProposalStatus {
    Proposed,
    Confirmed,
    Rejected,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MappedZone {
    pub zone: Zone,
    pub status: ProposalStatus,
    /// The rule that placed it, in words, for the staff reviewing it.
    pub rule: String,
}

/// Places the robot's missions and the room node's rules need.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MappedPlaces {
    /// The dock: [x, y, yaw] (the map origin, by definition [0, 0, 0]).
    pub dock: [f32; 3],
    pub bed_id: Option<String>,
    /// Where the resident stands up from the bed.
    pub standing_at_bed: Option<P2>,
    /// Where the walking aid should be left, within reach of the bed edge.
    pub aid_bedside: Option<P2>,
    /// Where the robot waits, clear of the resident's routes.
    pub wait_point: Option<P2>,
    /// Mattress top height, from the bed's measured height.
    pub mattress_m: Option<f32>,
}

/// A sensor's pose in the map frame: the result of registering its own view
/// into the shared 3D map (for the ceiling node, its extrinsic calibration).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RegisteredSensor {
    pub sensor_id: String,
    pub device_id: String,
    pub kind: SensorKind,
    pub position: P3,
    /// Optical axis, image right and image down (unit, orthogonal).
    pub axis: P3,
    pub right: P3,
    pub down: P3,
    /// How it was registered, in words.
    pub method: String,
    /// Fit residual, in `residualUnit`.
    pub residual: f32,
    pub residual_unit: String,
    pub observations: u32,
}

/// The map on the site's floor plan: site = R(yaw)·map + [x, y].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SiteRegistration {
    pub site_plan_id: String,
    pub map_to_site: [f32; 3],
    pub method: String,
    pub residual_m: f32,
}

impl SiteRegistration {
    /// A map-frame point on the site plan (heights unchanged).
    pub fn map_to_site_point(&self, p: P3) -> P3 {
        let [x, y, _] = self.map_to_site;
        let [d0, d1, d2] = self.map_to_site_dir(p);
        [d0 + x, d1 + y, d2]
    }

    /// A site-plan point in the map frame: the inverse of `map_to_site_point`.
    pub fn site_to_map(&self, p: P3) -> P3 {
        let [x, y, _] = self.map_to_site;
        self.site_to_map_dir([p[0] - x, p[1] - y, p[2]])
    }

    /// A map-frame direction on the site plan (rotation only).
    pub fn map_to_site_dir(&self, d: P3) -> P3 {
        rotate_z(d, self.map_to_site[2])
    }

    /// A site-plan direction in the map frame (rotation only).
    pub fn site_to_map_dir(&self, d: P3) -> P3 {
        rotate_z(d, -self.map_to_site[2])
    }
}

/// `d` turned by `angle` radians about the vertical.
fn rotate_z(d: P3, angle: f32) -> P3 {
    let (s, c) = angle.sin_cos();
    [c * d[0] - s * d[1], s * d[0] + c * d[1], d[2]]
}

/// A sensor unit's camera as designed: its optical axis, image right and
/// image down in the site frame of the design install, and the design
/// heading of the part of the unit the installer's survey measures (radians
/// CCW from +x). `from_survey` turns the axes by the surveyed heading minus
/// this one, so both must refer to the same thing.
///
/// For the room node: `axis`, `right` and `down` are
/// `vigil_hw::room::camera_basis(&INSTALL)`'s; `heading_rad` is the chamfer
/// face's outward normal, `vigil_hw::room::FACE_YAW`, which the installer can
/// measure. It is not `CameraBasis::heading_rad`: that is the optical axis's
/// direction on the floor, inside the unit and 3.4° off the face.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DesignAxes {
    pub axis: P3,
    pub right: P3,
    pub down: P3,
    pub heading_rad: f32,
}

/// An installer's survey of one unit on the site plan: where it is (m), the
/// heading it faces (radians, as `DesignAxes::heading_rad`), and the
/// survey's stated tolerance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SensorSurvey {
    pub position_site: P3,
    pub heading_rad: f32,
    pub tolerance_cm: f32,
}

impl RegisteredSensor {
    /// What the survey fills `SiteMap.sensors` with until the robot registers
    /// the camera: the surveyed position, and the design axes turned about the
    /// vertical from the design heading to the surveyed one (nominal: the
    /// tilt and roll are as designed, not measured), both moved into the map
    /// frame by the map's site registration.
    pub fn from_survey(sensor_id: String, device_id: String, kind: SensorKind, survey: &SensorSurvey, design: &DesignAxes, registration: &SiteRegistration) -> Self {
        let turn = survey.heading_rad - design.heading_rad;
        let to_map = |d: P3| registration.site_to_map_dir(rotate_z(d, turn));
        RegisteredSensor {
            sensor_id,
            device_id,
            kind,
            position: registration.site_to_map(survey.position_site),
            axis: to_map(design.axis),
            right: to_map(design.right),
            down: to_map(design.down),
            method: SURVEY_METHOD.into(),
            residual: survey.tolerance_cm,
            residual_unit: "cm".into(),
            observations: 1,
        }
    }
}

/// `RegisteredSensor::method` of a sensor placed by the installer's survey.
pub const SURVEY_METHOD: &str = "installer survey (nominal axis)";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MeshRef {
    pub file: String,
    pub sha256: String,
    pub vertices: u32,
    pub triangles: u32,
    pub voxel_m: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MappingQuality {
    /// "Complete" (every reachable frontier visited) or "TimeBudget".
    pub outcome: String,
    pub duration_s: f32,
    pub distance_m: f32,
    pub keyframes: u32,
    pub loop_closures: u32,
    pub odometry_fallbacks: u32,
    /// Floor the map knows as free, m².
    pub free_m2: f32,
    pub back_on_dock: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn occupancy_runs_round_trip() {
        use OccupancyState::*;
        let cells = vec![Unknown, Unknown, Unknown, Free, Free, Occupied];
        let g = OccupancyGrid::encode([0.0, 0.0], 0.04, 3, 2, cells.clone());
        assert_eq!(g.cells, "u3,f2,o1");
        assert_eq!(g.decode().unwrap(), cells);
        let bad = OccupancyGrid { cells: "u3,f2".into(), ..g.clone() };
        assert!(bad.decode().is_err());
        let bad = OccupancyGrid { cells: "x3,f3".into(), ..g };
        assert!(bad.decode().is_err());
    }

    /// Surfaces round-trip within half a quantum, refuse what i16 cannot
    /// hold or a string that is not their pairs, and a map written before
    /// them reads with none.
    #[test]
    fn surfaces_round_trip_and_old_maps_read_with_none() {
        let pts = [[1.2341, -0.5], [0.0, 3.9999], [-12.0, 7.5]];
        let s = MapSurfaces::encode(&pts, 0.02, 0.005).unwrap();
        assert_eq!(s.count, 3);
        for (p, q) in pts.iter().zip(s.decode().unwrap()) {
            assert!((p[0] - q[0] as f64).abs() <= 0.0025 + 1e-6 && (p[1] - q[1] as f64).abs() <= 0.0025 + 1e-6, "{p:?} {q:?}");
        }
        assert!(MapSurfaces::encode(&[[200.0, 0.0]], 0.02, 0.005).is_err());
        assert!(MapSurfaces { count: 4, ..s.clone() }.decode().is_err());
        assert!(MapSurfaces { points: "not base64!".into(), ..s.clone() }.decode().is_err());
        // Little-endian (x, y) = (1, −2): 01 00 FE FF.
        let json = serde_json::json!({ "spacingM": 0.02, "quantM": 0.005, "count": 1, "points": "AQD+/w==" });
        let back: MapSurfaces = serde_json::from_value(json).unwrap();
        assert_eq!(back.decode().unwrap(), vec![[0.005, -0.01]]);
        // A map written before surfaces existed.
        let mut v = serde_json::to_value(SiteMap { surfaces: s, ..minimal_map() }).unwrap();
        v.as_object_mut().unwrap().remove("surfaces");
        let old: SiteMap = serde_json::from_value(v).unwrap();
        assert!(old.surfaces.is_empty());
    }

    /// A site map's walls are MappedWall, geometry only, and its JSON is the
    /// vigil-sitemap/1 it was when they were the layout's Wall: the same keys
    /// in the same order, so a map written before the split reads and writes
    /// back byte for byte.
    #[test]
    fn a_site_maps_walls_keep_the_vigil_sitemap_1_json_byte_for_byte() {
        let walls = vec![
            MappedWall { id: "wall-1".into(), a: [0.0, 0.0], b: [4.2, 0.0], thickness_m: 0.12, height_m: 2.4 },
            MappedWall { id: "wall-2".into(), a: [4.2, 0.0], b: [4.2, 3.05], thickness_m: 0.096, height_m: 2.05 },
        ];
        // The form a vigil-sitemap/1 wall had (the layout's Wall, before it had a construction).
        let as_written = r#"{"id":"wall-2","a":[4.2,0.0],"b":[4.2,3.05],"thicknessM":0.096,"heightM":2.05}"#;
        assert_eq!(serde_json::to_string(&walls[1]).unwrap(), as_written);
        let w = &walls[0];
        let layout_wall = crate::Wall { id: w.id.clone(), a: w.a, b: w.b, thickness_m: w.thickness_m, height_m: w.height_m, construction: None };
        assert_eq!(serde_json::to_string(w).unwrap(), serde_json::to_string(&layout_wall).unwrap());
        let text = serde_json::to_string(&SiteMap { walls, ..minimal_map() }).unwrap();
        assert!(text.contains(&format!(r#""walls":[{{"id":"wall-1","a":[0.0,0.0],"b":[4.2,0.0],"thicknessM":0.12,"heightM":2.4}},{as_written}]"#)), "{text}");
        let back: SiteMap = serde_json::from_str(&text).unwrap();
        assert_eq!(serde_json::to_string(&back).unwrap(), text);
        assert_eq!(back.format, "vigil-sitemap/1");
    }

    #[test]
    fn a_ceiling_is_measured_or_bounded_never_both() {
        let measured = SiteMap { ceiling_height_m: Some(2.4), ..minimal_map() };
        let bounded = SiteMap { ceiling_lower_bound_m: Some(2.3), ..minimal_map() };
        assert!(measured.check_ceiling().is_ok() && bounded.check_ceiling().is_ok() && minimal_map().check_ceiling().is_ok());
        let both = SiteMap { ceiling_height_m: Some(2.4), ceiling_lower_bound_m: Some(2.3), ..minimal_map() };
        assert!(both.check_ceiling().unwrap_err().contains("bounded below"));
        // The bound is left out when absent, and maps written before it read as unbounded.
        let v = serde_json::to_value(&measured).unwrap();
        assert!(v.get("ceilingLowerBoundM").is_none() && v["ceilingHeightM"].as_f64().is_some());
        let v = serde_json::to_value(&bounded).unwrap();
        assert!((v["ceilingLowerBoundM"].as_f64().unwrap() - 2.3).abs() < 1e-6);
        let old: SiteMap = serde_json::from_value(serde_json::to_value(&measured).unwrap()).unwrap();
        assert_eq!(old.ceiling_lower_bound_m, None);
    }

    /// Ingest takes a map as the type writes it, a null for a skipped field and
    /// a map from before surfaces; it refuses a key the type does not have, at
    /// the top or nested, and a value of another shape.
    #[test]
    fn a_strict_parse_refuses_a_key_the_site_map_does_not_have() {
        let room = MappedRoom { id: "bedroom".into(), kind: Some(RoomKind::Bedroom), polygon: vec![[0.0, 0.0], [3.0, 0.0], [3.0, 3.0]], area_m2: 4.5 };
        let map = SiteMap { rooms: vec![room], surfaces: MapSurfaces::encode(&[[1.0, 2.0]], 0.02, 0.005).unwrap(), ..minimal_map() };
        let doc = serde_json::to_string(&map).unwrap();
        assert_eq!(SiteMap::parse_strict(&doc).unwrap(), map);
        let with = |edit: &dyn Fn(&mut serde_json::Value)| {
            let mut v: serde_json::Value = serde_json::from_str(&doc).unwrap();
            edit(&mut v);
            SiteMap::parse_strict(&v.to_string())
        };
        assert!(with(&|v| v["ceilingLowerBoundM"] = serde_json::Value::Null).is_ok(), "null for a field skipped when None");
        assert!(with(&|v| drop(v.as_object_mut().unwrap().remove("surfaces"))).is_ok(), "a map written before surfaces");
        let refused = |r: Result<SiteMap, String>, at: &str| {
            let e = r.unwrap_err();
            assert!(e.contains(at), "{e}");
        };
        refused(with(&|v| v["thumbnail"] = "iVBORw0KGgo=".into()), "/thumbnail");
        refused(with(&|v| v["rooms"][0]["thumbnail"] = "iVBORw0KGgo=".into()), "/rooms/0/thumbnail");
        refused(with(&|v| v["occupancy"]["pixels"] = serde_json::json!([0, 255])), "/occupancy/pixels");
        refused(with(&|v| v["places"]["dock"] = serde_json::json!({ "x": 0.0 })), "not a vigil-sitemap/1 document");
        // A long key is reported cut short.
        let long = "k".repeat(500);
        let e = with(&|v| v[long.as_str()] = 1.into()).unwrap_err();
        assert!(e.len() < 200 && e.contains(&"k".repeat(40)), "{e}");
        assert!(SiteMap::parse_strict("[]").is_err() && SiteMap::parse_strict("{").is_err());
    }

    fn minimal_map() -> SiteMap {
        SiteMap {
            format: SITE_MAP_FORMAT.into(),
            space_id: "apt-1".into(),
            robot_id: "robot".into(),
            occupancy: OccupancyGrid::encode([0.0, 0.0], 0.04, 1, 1, [OccupancyState::Free]),
            ceiling_height_m: None,
            ceiling_lower_bound_m: None,
            rooms: vec![],
            walls: vec![],
            doors: vec![],
            furniture: vec![],
            zones: vec![],
            places: MappedPlaces { dock: [0.0; 3], bed_id: None, standing_at_bed: None, aid_bedside: None, wait_point: None, mattress_m: None },
            sensors: vec![],
            registration: None,
            mesh: None,
            quality: MappingQuality { outcome: "Complete".into(), duration_s: 0.0, distance_m: 0.0, keyframes: 0, loop_closures: 0, odometry_fallbacks: 0, free_m2: 0.0, back_on_dock: true },
            surfaces: MapSurfaces::default(),
        }
    }

    fn close(a: P3, b: P3) -> bool {
        a.iter().zip(b).all(|(p, q)| (p - q).abs() < 1e-5)
    }

    /// site = R(yaw)·map + [x, y], heights unchanged, and its inverse.
    #[test]
    fn site_and_map_frames_round_trip() {
        let reg = SiteRegistration { site_plan_id: "plan".into(), map_to_site: [3.0, -1.0, core::f32::consts::FRAC_PI_2], method: "m".into(), residual_m: 0.03 };
        // Map +x is site +y after a quarter turn.
        assert!(close(reg.map_to_site_point([1.0, 0.0, 2.4]), [3.0, 0.0, 2.4]));
        assert!(close(reg.map_to_site_dir([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]));
        let p = [0.7, -2.2, 1.1];
        assert!(close(reg.site_to_map(reg.map_to_site_point(p)), p));
        assert!(close(reg.site_to_map_dir(reg.map_to_site_dir(p)), p));
    }

    /// A unit surveyed facing the design heading keeps the design axes (in the
    /// map frame); one surveyed a quarter turn further has them turned with it.
    #[test]
    fn a_surveyed_sensor_has_the_design_axes_turned_to_its_heading() {
        let reg = SiteRegistration { site_plan_id: "plan".into(), map_to_site: [1.0, 2.0, 0.0], method: "m".into(), residual_m: 0.02 };
        let design = DesignAxes { axis: [-0.6, 0.6, -0.529_150_3], right: [-0.707_106_8, -0.707_106_8, 0.0], down: [-0.374_165_7, 0.374_165_7, 0.848_528_1], heading_rad: 3.0 * core::f32::consts::FRAC_PI_4 };
        let survey = SensorSurvey { position_site: [5.38, 2.12, 2.36], heading_rad: design.heading_rad, tolerance_cm: 2.0 };
        let s = RegisteredSensor::from_survey("cam".into(), "room-node-1".into(), SensorKind::CeilingCamera, &survey, &design, &reg);
        assert!(close(s.position, [4.38, 0.12, 2.36]) && close(s.axis, design.axis) && close(s.right, design.right) && close(s.down, design.down));
        assert_eq!((s.method.as_str(), s.residual, s.residual_unit.as_str(), s.observations), (SURVEY_METHOD, 2.0, "cm", 1));
        let turned = RegisteredSensor::from_survey("cam".into(), "room-node-1".into(), SensorKind::CeilingCamera, &SensorSurvey { heading_rad: design.heading_rad + core::f32::consts::FRAC_PI_2, ..survey }, &design, &reg);
        assert!(close(turned.axis, [-0.6, -0.6, -0.529_150_3]), "{:?}", turned.axis);
        assert!(close(turned.down, [-0.374_165_7, -0.374_165_7, 0.848_528_1]), "{:?}", turned.down);
    }
}
