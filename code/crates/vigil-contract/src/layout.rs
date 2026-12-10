//! The physical apartment: rooms, walls, openings, furniture, zones.

use crate::P2;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Layout {
    pub name: String,
    pub ceiling_height_m: f32,
    pub rooms: Vec<Room>,
    pub walls: Vec<Wall>,
    pub openings: Vec<Opening>,
    pub furniture: Vec<Furniture>,
    pub zones: Vec<Zone>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum RoomKind {
    Bedroom,
    Bathroom,
    Living,
    Hallway,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum FloorMaterial {
    Oak,
    Vinyl,
    Tile,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Room {
    pub id: String,
    pub name: String,
    pub kind: RoomKind,
    /// Counter-clockwise floor polygon.
    pub polygon: Vec<P2>,
    pub floor: FloorMaterial,
}

impl Room {
    /// Whether `p` lies on this room's floor (`point_in_polygon`).
    pub fn contains(&self, p: P2) -> bool {
        point_in_polygon(p, &self.polygon)
    }
}

/// Even-odd point-in-polygon test (either winding); a point exactly on an
/// edge may fall either side. The one implementation is vigil-nav's (the
/// planner's keep-out cells use it too).
pub use vigil_nav::geom::point_in_polygon;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Wall {
    pub id: String,
    pub a: P2,
    pub b: P2,
    /// The wall's overall thickness, faces included, m.
    pub thickness_m: f32,
    pub height_m: f32,
    /// What the wall is built of: the one source for every simulator model of
    /// its build-up (radio, radar wall loss, the scene's wall layers and outer
    /// faces, room acoustics), which refuse a wall without one
    /// (`check_constructions`). Optional here because the product never
    /// reads it, and a floor plan imported as `vigil-layout/1` before it
    /// existed must still load as stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub construction: Option<WallConstruction>,
}

/// A wall's material, by its ITU-R P.2040-4 Table 3 name (the variants the
/// layouts use).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum P2040Material {
    Concrete,
    Plasterboard,
}

/// A wall's build-up. A solid wall (`Concrete`) is one layer of the wall's
/// own thickness. A stud partition (`Plasterboard`) is `layers` boards of
/// `layer_thickness_m` each, the rest of the wall's thickness the cavity
/// between them (air).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WallConstruction {
    pub material: P2040Material,
    pub layers: u8,
    pub layer_thickness_m: f32,
}

/// How far a solid wall's layer may differ from the wall's thickness, m: the
/// two are one length, written twice in f32.
pub const SOLID_LAYER_TOLERANCE_M: f32 = 0.0005;

/// Every wall of `layout` states a construction that fits it: a solid
/// (`Concrete`) wall is one layer of its own thickness (within
/// [`SOLID_LAYER_TOLERANCE_M`]); a stud wall's boards fit inside its
/// thickness; no wall has zero layers or a layer of no thickness. The one
/// check every consumer of wall build-up calls; the error names every wall
/// that fails and why.
pub fn check_constructions(layout: &Layout) -> Result<(), String> {
    let bad: Vec<String> = layout
        .walls
        .iter()
        .filter_map(|w| {
            let why = match w.construction {
                None => "states no construction".to_string(),
                Some(c) if c.layers == 0 => "has a construction of 0 layers".to_string(),
                Some(c) if !(c.layer_thickness_m > 0.0) => format!("has a layer {} m thick", c.layer_thickness_m),
                Some(c) => match c.material {
                    P2040Material::Concrete if c.layers != 1 => format!("is solid concrete in {} layers, not 1", c.layers),
                    P2040Material::Concrete if (c.layer_thickness_m - w.thickness_m).abs() > SOLID_LAYER_TOLERANCE_M => format!(
                        "is solid concrete with a {} m layer in a {} m wall",
                        c.layer_thickness_m, w.thickness_m
                    ),
                    P2040Material::Plasterboard if c.layers as f32 * c.layer_thickness_m > w.thickness_m => format!(
                        "has {} boards of {} m in a {} m wall",
                        c.layers, c.layer_thickness_m, w.thickness_m
                    ),
                    _ => return None,
                },
            };
            Some(format!("{} {why}", w.id))
        })
        .collect();
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!("layout {:?}: wall construction refused: {}", layout.name, bad.join("; ")))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum OpeningKind {
    Door,
    Window,
}

/// A door or window cut into a wall, measured along the wall from `a`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Opening {
    pub id: String,
    pub wall_id: String,
    pub kind: OpeningKind,
    pub offset_m: f32,
    pub width_m: f32,
    pub sill_m: f32,
    pub height_m: f32,
    /// A hinged door's leaf (`door::leaf_box` places it at a frame's
    /// `DoorFrame` angle). Absent: an empty gap, as every opening was
    /// before leaves (layouts without one read and write unchanged).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub leaf: Option<DoorLeaf>,
}

/// Which jamb of an opening a door leaf hangs on: the opening's end nearer
/// the wall's `a` (Start, at `offset_m`) or its `b` (End, at `offset_m +
/// width_m`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum HingeEnd {
    Start,
    End,
}

/// A hinged door leaf in an opening: the full opening width and height,
/// `thickness_m` thick, on hinges at the `hinge` jamb on the wall face of
/// the room it swings into (`swings_into`, a room id of the same layout, or
/// `door::OUTSIDE`: the side of its wall where the layout has no room, for
/// a final exit's door that opens outward), and what closes it (`closer`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DoorLeaf {
    pub hinge: HingeEnd,
    pub swings_into: String,
    pub thickness_m: f32,
    pub closer: DoorCloser,
}

/// What a door leaf comes to rest at when nobody holds it (`door::rest_rad`
/// gives the angle). The release of any device on the fire alarm (a
/// hold-open's, a free-swing closer's, a security latch's) is not modelled.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum DoorCloser {
    /// No closer: the leaf stays wherever the last hand left it (an en-suite
    /// door inside a suite). It has no rest angle.
    None,
    /// A self-closing device: it closes the leaf (rest 0) once it is let go.
    SelfClosing,
    /// A self-closer with a hold-open device, holding the leaf at `open_rad`
    /// by day. The home's night programme releases it, and so does the fire
    /// alarm (not modelled); released, its self-closer shuts the leaf
    /// (`door::rest_rad(leaf, night)`).
    HoldOpenRelease {
        #[serde(rename = "openRad")]
        open_rad: f32,
    },
    /// A free-swing closer: the leaf swings freely and is left at `left_rad`;
    /// the closer acts only when the fire alarm releases it.
    FreeSwing {
        #[serde(rename = "leftRad")]
        left_rad: f32,
    },
    /// Closed at rest and held shut by a security latch (a final exit where
    /// residents may wander), which the fire alarm releases.
    Latched,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum FurnitureKind {
    Bed,
    Nightstand,
    Armchair,
    Wheelchair,
    Walker,
    Wardrobe,
    Table,
    DiningChair,
    Sofa,
    Toilet,
    Sink,
    Plant,
    FloorLamp,
    RobotDock,
}

/// A piece of furniture: footprint centred at `position`, rotated by `yaw_rad`.
/// `size_m` is [width along local x, depth along local y, height]. Seats
/// (armchair, sofa, dining chair) face local -y, with the backrest along +y.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Furniture {
    pub id: String,
    pub kind: FurnitureKind,
    pub position: P2,
    pub yaw_rad: f32,
    pub size_m: [f32; 3],
    /// Movable objects (walker, wheelchair) are also reported per frame.
    pub movable: bool,
}

impl Furniture {
    /// World direction a seat faces, radians: local -y rotated by `yaw_rad`.
    pub fn seat_facing_rad(&self) -> f32 {
        self.yaw_rad - core::f32::consts::FRAC_PI_2
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum ZoneKind {
    BedExit,
    BathroomDoor,
    ApartmentExit,
    /// An area the robot must never enter (a drop: stairs, a sunken floor, a
    /// shower step). The kind only, for the robot's keep-out mask (N-32): the
    /// cloud accepts no keep-out zone yet, neither drawn in the review nor in
    /// an imported document, until the robot honours it.
    KeepOut,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Zone {
    pub id: String,
    pub kind: ZoneKind,
    pub polygon: Vec<P2>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_is_in_a_polygon_of_either_winding() {
        let ccw = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        let cw: Vec<P2> = ccw.iter().rev().copied().collect();
        for poly in [&ccw[..], &cw[..]] {
            assert!(point_in_polygon([1.0, 1.0], poly));
            assert!(!point_in_polygon([3.0, 1.0], poly));
        }
    }

    fn walled(walls: Vec<Wall>) -> Layout {
        Layout { name: "t".into(), ceiling_height_m: 2.4, rooms: Vec::new(), walls, openings: Vec::new(), furniture: Vec::new(), zones: Vec::new() }
    }

    fn wall(id: &str, thickness_m: f32, construction: Option<WallConstruction>) -> Wall {
        Wall { id: id.into(), a: [0.0, 0.0], b: [1.0, 0.0], thickness_m, height_m: 2.4, construction }
    }

    const CONCRETE: WallConstruction = WallConstruction { material: P2040Material::Concrete, layers: 1, layer_thickness_m: 0.12 };
    const STUD: WallConstruction = WallConstruction { material: P2040Material::Plasterboard, layers: 2, layer_thickness_m: 0.0125 };

    #[test]
    fn a_solid_wall_and_a_stud_wall_that_fit_pass() {
        assert_eq!(check_constructions(&walled(vec![wall("c", 0.12, Some(CONCRETE)), wall("s", 0.12, Some(STUD)), wall("tight", 0.025, Some(STUD))])), Ok(()));
        // Within the solid tolerance: the same 0.12 m written as another f32.
        let near = WallConstruction { layer_thickness_m: 0.12 + 0.0004, ..CONCRETE };
        assert_eq!(check_constructions(&walled(vec![wall("c", 0.12, Some(near))])), Ok(()));
    }

    #[test]
    fn every_bad_construction_is_refused_by_its_wall_id_and_all_in_one_message() {
        let cases = [
            ("none", wall("none", 0.12, None), "none states no construction"),
            ("zero", wall("zero", 0.12, Some(WallConstruction { layers: 0, ..STUD })), "zero has a construction of 0 layers"),
            ("thin", wall("thin", 0.12, Some(WallConstruction { layer_thickness_m: 0.0, ..STUD })), "thin has a layer 0 m thick"),
            ("negative", wall("negative", 0.12, Some(WallConstruction { layer_thickness_m: -0.01, ..CONCRETE })), "negative has a layer -0.01 m thick"),
            ("nan", wall("nan", 0.12, Some(WallConstruction { layer_thickness_m: f32::NAN, ..STUD })), "nan has a layer NaN m thick"),
            ("two-leaf", wall("two-leaf", 0.12, Some(WallConstruction { layers: 2, ..CONCRETE })), "two-leaf is solid concrete in 2 layers, not 1"),
            ("off", wall("off", 0.2, Some(CONCRETE)), "off is solid concrete with a 0.12 m layer in a 0.2 m wall"),
            ("over", wall("over", 0.02, Some(STUD)), "over has 2 boards of 0.0125 m in a 0.02 m wall"),
        ];
        for (id, w, why) in &cases {
            let err = check_constructions(&walled(vec![wall("fine", 0.12, Some(CONCRETE)), w.clone()])).unwrap_err();
            assert!(err.contains(why), "{id}: {err}");
            assert!(!err.contains("fine"), "{id}: a good wall is not named: {err}");
        }
        let all = check_constructions(&walled(cases.iter().map(|c| c.1.clone()).collect())).unwrap_err();
        for (_, _, why) in &cases {
            assert!(all.contains(why), "one message names every wall: {all}");
        }
        // Just past the solid tolerance.
        let past = WallConstruction { layer_thickness_m: 0.12 + 0.0006, ..CONCRETE };
        assert!(check_constructions(&walled(vec![wall("past", 0.12, Some(past))])).is_err());
    }

    /// A floor plan as the cloud stores it (site_maps.document: `vigil-layout/1`
    /// text kept as uploaded, parsed as a Layout at import and at confirm)
    /// loads unchanged: every key and every number's text survives a load and
    /// a save, and the compact form the cloud stores (serde_json::to_string)
    /// writes back byte for byte. Returns the plan.
    fn loads_and_saves_unchanged(p: &std::path::Path) -> Layout {
        let text = std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let plan: Layout = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let stored = serde_json::to_string(&plan).unwrap();
        let (file, back): (serde_json::Value, serde_json::Value) = (serde_json::from_str(&text).unwrap(), serde_json::from_str(&stored).unwrap());
        assert_eq!(back, file, "{}: a load and a save changed it", p.display());
        let again: Layout = serde_json::from_str(&stored).unwrap();
        assert_eq!(serde_json::to_string(&again).unwrap(), stored, "{}", p.display());
        plan
    }

    /// The Demo tenant's floor plans, published under web/public/tenants,
    /// load and save unchanged.
    #[test]
    fn the_published_floor_plans_load_and_save_unchanged() {
        let dir = crate::fixtures::path(env!("CARGO_MANIFEST_DIR"), "web/public/tenants/api/v1/t/demo/maps");
        let mut n = 0;
        for e in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
            let p = e.unwrap().path().join("document.json");
            if !p.is_file() {
                continue;
            }
            loads_and_saves_unchanged(&p);
            n += 1;
        }
        assert!(n > 0, "no floor plans under {}", dir.display());
    }

    /// Plans the cloud stored before walls had a construction load and save
    /// unchanged too, and still have none: the Demo export's 7 plans of that
    /// time, kept byte for byte in tests/fixtures/floor_plans_before_constructions,
    /// whose provenance.json says where they come from and pins each file by
    /// its sha256. The folder holds exactly the files it lists.
    #[test]
    fn the_floor_plans_stored_before_walls_had_a_construction_load_and_save_unchanged() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/floor_plans_before_constructions");
        let record = dir.join("provenance.json");
        let record: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&record).unwrap_or_else(|e| panic!("{}: {e}", record.display()))).unwrap();
        let files = record["files"].as_object().expect("provenance.json lists its files with their sha256");
        let mut listed: Vec<&String> = files.keys().collect();
        listed.sort();
        let mut held: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n != "provenance.json")
            .collect();
        held.sort();
        assert_eq!(held.iter().collect::<Vec<_>>(), listed, "the folder holds exactly the files its provenance lists");
        for (name, sha) in files {
            let p = dir.join(name);
            let bytes = std::fs::read(&p).unwrap();
            let got: String = ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref().iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(Some(got.as_str()), sha.as_str(), "{name}: not the bytes its provenance pins");
            let plan = loads_and_saves_unchanged(&p);
            assert!(!plan.walls.is_empty(), "{name}: a plan with no walls tests nothing here");
            assert!(plan.walls.iter().all(|w| w.construction.is_none()), "{name}: a wall has a construction");
        }
    }

    #[test]
    fn a_wall_without_construction_is_written_and_read_as_before_it_existed() {
        let text = r#"{"id":"w","a":[0.0,0.0],"b":[4.0,0.0],"thicknessM":0.1,"heightM":2.5}"#;
        let w: Wall = serde_json::from_str(text).unwrap();
        assert_eq!(w.construction, None);
        assert_eq!(serde_json::to_string(&w).unwrap(), text);
        let with = Wall { construction: Some(STUD), ..w };
        let t2 = serde_json::to_string(&with).unwrap();
        assert_eq!(t2, r#"{"id":"w","a":[0.0,0.0],"b":[4.0,0.0],"thicknessM":0.1,"heightM":2.5,"construction":{"material":"Plasterboard","layers":2,"layerThicknessM":0.0125}}"#);
        assert_eq!(serde_json::from_str::<Wall>(&t2).unwrap(), with);
    }
}
