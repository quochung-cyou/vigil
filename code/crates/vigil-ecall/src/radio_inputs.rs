//! What the wing's radio solve depends on, as one record with one fingerprint.
//!
//! tools/radio/fdtd869.py solves the whole wing once per receiver, so every
//! channel map depends on every wall, door leaf, bed and receiver of the wing.
//! [`RadioInputs`] holds what the solver reads and nothing it does not, decided
//! here once, so its fingerprint changes exactly when the grid or a receiver
//! can. It holds:
//! - every wall's ends and, from the construction the layout gives it
//!   (`Wall.construction`, [`wall_form`]), its material, its form (solid, or a
//!   stud wall's boards) and the thickness of its material;
//! - every opening's wall, place, width, sill and height, and, when the layout
//!   gives it a leaf (`Opening.leaf`), the leaf's box in this set and its
//!   material: at its night rest angle (`door::rest_rad(leaf, true)`,
//!   [`NIGHT_REST`]) in both sets, or, for the apartment's one leaf without a
//!   rest (`door::varied_leaf`), closed in the closed set and open in the open
//!   set ([`leaf_angle`], `vigil_contract::door::leaf_box`). A latched leaf is
//!   closed wood, not wall. An opening without a leaf is air in both sets; its
//!   kind is not read;
//! - every bed's footprint and yaw, and the ceiling height;
//! - every apartment's receiver antenna in wing coordinates
//!   (vigil_hw::room::INSTALL.antenna placed); the placement itself is not read;
//! - the numbers the solver rasterises with ([`Modelling`]): the slabs and their
//!   material, the bed sheet, the narrowest wall's width in cells;
//! - the format and the interior-door state (the solver checks both, and the
//!   door state names the set the maps belong to).
//!
//! Ids stay because the solver uses them: wall ids link openings to their
//! walls, apartment ids name the map files, and opening and bed ids give the
//! canonical order and the solver's checks and messages. Renaming one alone
//! changes the fingerprint and gives a refusal on the safe side.
//!
//! [`check_layout`] comes first (`vigil_radio_inputs` exits on it): every wall
//! states a construction that fits it (vigil_contract::check_constructions);
//! every leaf is one the two sets can place (`door::check_leaves`: at most one
//! leaf without a rest angle per apartment, none outside every apartment,
//! rest angles within 0..π/2); and every material the layout uses has ITU-R
//! P.2040-4 coefficients in the solver.
//!
//! The material rules' text ([`MATERIAL_RULES`]) describes these numbers and
//! what is not modelled; it is not hashed. It goes in the fingerprints file
//! beside the record, which fdtd869.py copies into its manifest.
//!
//! Lengths are whole millimetres and angles whole milliradians, rounded half
//! away from zero from the f64 value [D], so noise under half a millimetre
//! (an f32 round trip) leaves the record as it is. Vectors are sorted by id and
//! the field order is fixed, so the compact JSON ([`RadioInputs::canonical_bytes`])
//! is the same for the same wing, whatever order the layout lists it in.
//!
//! `vigil_radio_inputs` writes the record for the solver, which builds its
//! grid from nothing else and records [`RadioInputs::fingerprint`] (the
//! sha256 of those bytes) in its manifest; [`check_channel_dir`] and
//! [`check_channel_set`] compare that with the wing a reader runs.
//! docs/devices/ECALL.md, "Channel map provenance".

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use vigil_contract::door::{check_leaves, leaf_box, rest_rad, LeafBox, DOOR_CLOSED_RAD, DOOR_LEAF_MATERIAL, DOOR_OPEN_RAD};
use vigil_contract::{
    check_constructions, Furniture, FurnitureKind, Layout, Opening, OpeningKind, P2040Material, Wall, WallConstruction, WingApartment,
};

/// The record's layout; the solver refuses any other (2: walls from their
/// construction, every wall with its material's thickness).
pub const FORMAT: u32 = 2;

/// How the solver turns the layout into materials [D], per kind of element,
/// and what it leaves out. The text describes the record (its numbers are in
/// [`MODELLING`]); it is not hashed. The losses quoted are fdtd869.py's own
/// slab_transmission_db at ITU-R P.2040-4 Table 3 values, checked by its --check.
pub const MATERIAL_RULES: [(&str, &str); 17] = [
    (
        "solid walls (Wall.construction Concrete)",
        "concrete, the one layer of the wall's own thickness the construction states, drawn as max(1, round(thickness / dx)) whole cells centred on the wall line: 0.12 m is 5 cells at 2.5 cm, wherever the wall sits [D]",
    ),
    (
        "stud walls (Wall.construction Plasterboard)",
        "plasterboard, the construction's boards together (layers x board thickness; the cavity between them is air), drawn as max(1, round(boards / dx)) whole cells centred on the wall line: two 12.5 mm boards are 1 cell at 2.5 cm [D]",
    ),
    (
        "door leaves",
        "only the layout's (Opening.leaf): wood (door::DOOR_LEAF_MATERIAL, ITU-R P.2040-4 wood), in the box door::leaf_box gives at the leaf's angle in the set (interior doors); a cell is wood if its centre lies in the box, and a box thinner than a cell takes the nearest layer of cells, at least one, so a leaf never vanishes [D]. A latched leaf, which no one passes (door::passable), is its closed wood leaf, not wall. A closed 4 cm wood leaf costs 0.58 dB at normal incidence (slab_transmission_db, ITU-R P.2040-4 wood)",
    ),
    ("openings without a leaf", "air in both sets, as the layout has them: a doorway the layout gives no leaf [D]"),
    (
        "interior doors",
        "every leaf at its night rest angle (door::rest_rad(leaf, true)) in both sets: a self-closing, latched or hold-open leaf closed (0), a free-swing leaf at the angle it is left at; the apartment's one leaf without a rest angle (door::varied_leaf, the en-suite door; door::check_leaves allows one) closed (0) in the closed set and open square to its wall (pi/2) in the open set, one solve per state (interiorDoors); a part-open varied leaf takes the worse of the two sets per cell [D]",
    ),
    (
        "resting states",
        "someone passing a self-closing door opens it briefly, a transient the maps don't model: the radio uses each leaf's rest [D]; a transmission while a leaf is away from its rest uses the rest-state maps [D]; no run records the doors' openings yet (`NightTruth::door_openings` was dropped until a scorer needs it). The maps are the night rest's, when the E-Call matters most: the corridor's hold-open fire doors closed, as the wing's night programme closes them. Their day-open state (the hold-open angle) is not solved; closed is the conservative case for it",
    ),
    ("windows", "uncoated glazing, transparent at 869 MHz (not modelled) [D]"),
    ("floor and ceiling slabs", "concrete, 0.2 m, below z = 0 and above the ceiling height [D]"),
    ("beds", "steel care-bed frame, perfect conductor sheet 0.30-0.35 m above the floor over the bed footprint [D]"),
    (
        "receivers",
        "each apartment's receiver antenna (vigil_hw::room::INSTALL.antenna, placed), a point source in the cell that holds it, found in whole millimetres, (receiver - grid origin) // cell, so a receiver exactly on a cell face belongs to the cell above, the same on every machine [D]",
    ),
    (
        "where walls meet",
        "a solid wall runs through the junction and a stud wall stops at its face; an opening clears only its own wall, and a leaf fills only what no wall covers [D]",
    ),
    (
        "not modelled",
        "furniture other than the steel bed frame, the robot and its dock, people's bodies (body loss is a swept parameter), window glass: not modelled [D]",
    ),
    (
        "not modelled: window glass",
        "a single uncoated pane of 4 mm or 6 mm [D] passes a plane wave at normal incidence with 0.18 dB or 0.37 dB of loss (slab_transmission_db, ITU-R P.2040-4 glass), against 5.42 dB for a 0.12 m concrete wall; low-E (metal-coated) glazing is not uncoated glass and is not covered: an open gap if the building has it",
    ),
    (
        "not modelled: wooden furniture",
        "an 18 mm wood panel [D] costs 0.22 dB per panel at normal incidence (slab_transmission_db, ITU-R P.2040-4 wood); its scattering is unquantified [D]",
    ),
    ("not modelled: metal furniture and fittings", "radiators, a fridge, metal bed parts other than the frame sheet: unquantified [D]"),
    (
        "not modelled: people's bodies",
        "the wearer's body loss is a swept parameter (vigil_ecall::link LinkParams.body_loss_db); other people in the room are unquantified [D]",
    ),
    (
        "not modelled: the robot and its dock",
        "an OPEN PHYSICS GAP: a metal object of the robot's size within a wavelength or two (0.34-0.69 m at 869.225 MHz) of the receiver can change the map, and it is not solved",
    ),
];

/// The numbers the solver rasterises the layout with [D], beside the rules
/// above: everything it puts on the grid comes from the record. Quantities set
/// in grid cells stay in cells (the cell size is the solver's, in its manifest).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Modelling {
    /// The floor and ceiling slabs, below z = 0 and above the ceiling.
    pub slab_mm: i64,
    pub slab_material: Material,
    /// The steel bed frame's conductor sheet, from and to above the floor.
    pub bed_sheet_mm: [i64; 2],
    /// No wall is narrower than this many cells: max(this, round(material / dx)).
    pub min_wall_width_cells: i64,
}

/// The rules' numbers (concrete slabs 0.2 m, the bed sheet 0.30-0.35 m, no
/// wall under one cell) as fdtd869.py used them.
pub const MODELLING: Modelling = Modelling { slab_mm: 200, slab_material: Material::Concrete, bed_sheet_mm: [300, 350], min_wall_width_cells: 1 };

/// The state of the doors inside every apartment for one solve: the maps are
/// solved for both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InteriorDoors {
    /// Each leafed door open square to its wall (door::DOOR_OPEN_RAD).
    Open,
    /// Each leafed door closed in its wall (door::DOOR_CLOSED_RAD).
    Closed,
}

impl InteriorDoors {
    pub fn parse(s: &str) -> Option<InteriorDoors> {
        match s {
            "open" => Some(InteriorDoors::Open),
            "closed" => Some(InteriorDoors::Closed),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            InteriorDoors::Open => "open",
            InteriorDoors::Closed => "closed",
        }
    }
}

/// The materials the solver uses (ITU-R P.2040-4 Table 3 rows, by these names).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Material {
    Concrete,
    Plasterboard,
    Wood,
}

/// How a wall's cross-section is put on the grid, from its construction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Modelled {
    /// One layer of the wall's own thickness: it runs through where walls meet.
    Solid,
    /// A stud wall's boards together (the cavity between them is air): it
    /// stops at a solid wall's face.
    Boards,
}

/// The wall materials of the layout (`vigil_contract::P2040Material`, by its
/// ITU-R P.2040-4 Table 3 name) that the solver has coefficients for, with the
/// record's material and form for each. A layout using any other is refused
/// (`check_layout`), naming it.
pub const WALL_MATERIALS: [(&str, Material, Modelled); 2] =
    [("Concrete", Material::Concrete, Modelled::Solid), ("Plasterboard", Material::Plasterboard, Modelled::Boards)];

/// The door leaf materials (door::DOOR_LEAF_MATERIAL, the scene manifest's
/// name) that the solver has coefficients for: "door_wood" is P2040 wood.
pub const LEAF_MATERIALS: [(&str, Material); 1] = [("door_wood", Material::Wood)];

/// A wall material's record material and form, by its P2040 name (`WALL_MATERIALS`).
pub fn wall_class(m: P2040Material) -> Option<(Material, Modelled)> {
    let name = serde_json::to_value(m).ok()?;
    WALL_MATERIALS.iter().find(|(n, _, _)| name == *n).map(|&(_, material, form)| (material, form))
}

/// A door leaf's material (door::DOOR_LEAF_MATERIAL, `LEAF_MATERIALS`).
pub fn leaf_material() -> Option<Material> {
    LEAF_MATERIALS.iter().find(|(n, _)| *n == DOOR_LEAF_MATERIAL).map(|&(_, m)| m)
}

/// One of [`MATERIAL_RULES`], as the fingerprints file holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MaterialRule {
    pub element: String,
    pub rule: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WallInput {
    pub id: String,
    pub a_mm: [i64; 2],
    pub b_mm: [i64; 2],
    pub material: Material,
    pub modelled_as: Modelled,
    /// The thickness of its material, drawn centred on the wall line: a solid
    /// wall's one layer, a stud wall's boards together (layers x board thickness).
    pub material_mm: i64,
}

/// A door leaf where this set has it: door::leaf_box's box, less its height
/// (the z range is read instead).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LeafInput {
    pub centre_mm: [i64; 2],
    /// [along the leaf (the opening's width), its thickness].
    pub size_mm: [i64; 2],
    pub yaw_mrad: i64,
    pub z_mm: [i64; 2],
    pub material: Material,
}

impl LeafInput {
    fn of(b: &LeafBox) -> LeafInput {
        LeafInput {
            centre_mm: mm2(b.centre),
            size_mm: [mm(b.size_m[0] as f64), mm(b.size_m[1] as f64)],
            yaw_mrad: mrad(b.yaw_rad as f64),
            z_mm: [mm(b.z_m[0] as f64), mm(b.z_m[1] as f64)],
            material: leaf_material().unwrap_or_else(|| panic!("door leaf material {DOOR_LEAF_MATERIAL:?}: no row (check_layout first)")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpeningInput {
    pub id: String,
    pub wall_id: String,
    /// Along the wall from its `a` end.
    pub offset_mm: i64,
    pub width_mm: i64,
    pub sill_mm: i64,
    pub height_mm: i64,
    /// The layout's leaf in this set; none: the opening is air.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaf: Option<LeafInput>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BedInput {
    pub id: String,
    pub centre_mm: [i64; 2],
    /// The footprint: width along the bed's local x, depth along its local y.
    pub size_mm: [i64; 2],
    pub yaw_mrad: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApartmentInput {
    pub id: String,
    /// The receiver antenna's feed in wing coordinates: INSTALL.antenna placed.
    pub receiver_mm: [i64; 3],
}

/// Everything the radio solve of a wing reads (module docs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RadioInputs {
    pub format: u32,
    pub interior_doors: InteriorDoors,
    pub modelling: Modelling,
    pub ceiling_mm: i64,
    pub walls: Vec<WallInput>,
    pub openings: Vec<OpeningInput>,
    pub beds: Vec<BedInput>,
    pub apartments: Vec<ApartmentInput>,
}

/// Whole millimetres of a length in metres, half away from zero.
pub fn mm(m: f64) -> i64 {
    (m * 1000.0).round() as i64
}

/// Whole milliradians, half away from zero.
pub fn mrad(rad: f64) -> i64 {
    (rad * 1000.0).round() as i64
}

fn mm2(p: [f32; 2]) -> [i64; 2] {
    [mm(p[0] as f64), mm(p[1] as f64)]
}

/// The thickness of a construction's material, whole mm: layers x layer
/// thickness (a solid wall's one layer, a stud wall's boards together).
pub fn material_mm(c: &WallConstruction) -> i64 {
    mm(c.layers as f64 * c.layer_thickness_m as f64)
}

/// What a wall is on the grid, from the construction the layout gives it
/// (`Wall.construction`): its material and form (`WALL_MATERIALS`) and its
/// material's thickness (`material_mm`). The one place they are decided; the
/// wall's id is not read. Requires `check_layout` (a wall without a
/// construction, or of a material with no row, panics, named).
pub fn wall_form(w: &Wall) -> (Material, Modelled, i64) {
    let c = w.construction.as_ref().unwrap_or_else(|| panic!("{}: states no construction (check_layout first)", w.id));
    let (material, form) = wall_class(c.material).unwrap_or_else(|| panic!("{}: {:?} has no row (check_layout first)", w.id, c.material));
    (material, form, material_mm(c))
}

/// The rest the maps are solved for: the night's (`door::rest_rad(leaf,
/// NIGHT_REST)`), when the E-Call matters most. A hold-open leaf rests closed
/// then, the conservative case for coverage; its day rest (open) is not solved.
pub const NIGHT_REST: bool = true;

/// Where the opening's leaf is in a set, from closed, or none (no leaf in the
/// layout: the opening is air). The one place that decides it: a leaf with a
/// night rest angle (`door::rest_rad(leaf, NIGHT_REST)`: a self-closing,
/// latched or hold-open leaf 0, a free-swing leaf its left_rad) is at rest in
/// both sets; a leaf without one is its apartment's varied leaf
/// (`door::varied_leaf`; `check_layout` allows one per apartment and none
/// outside), closed in the closed set and open square to its wall in the open set.
pub fn leaf_angle(doors: InteriorDoors, o: &Opening) -> Option<f32> {
    let leaf = o.leaf.as_ref()?;
    Some(rest_rad(leaf, NIGHT_REST).unwrap_or(match doors {
        InteriorDoors::Closed => DOOR_CLOSED_RAD,
        InteriorDoors::Open => DOOR_OPEN_RAD,
    }))
}

/// The one precondition a layout must meet before `RadioInputs::from_layout`
/// (which panics with the wall or opening id otherwise): `vigil_radio_inputs`
/// calls it first, and so does the World's load (vigil-world `pendant::check_runs`),
/// before `check_channel_set` for each set. In order, vigil-contract's two (not
/// restated here): check_constructions (every wall states a construction that
/// fits it) and door::check_leaves (every leaf one the two sets can place: at
/// most one without a rest angle per apartment, none outside every apartment,
/// rest angles within 0..π/2); then the radio's own rule, `check_materials`.
pub fn check_layout(layout: &Layout) -> Result<(), String> {
    check_constructions(layout)?;
    check_leaves(layout)?;
    check_materials(layout)
}

/// What the radio reads of a wing file: its layout and apartments. A whole
/// WingRecording or the layout record (fixtures/wing/layout.json); any other
/// field, a recording's frames or an apartment's care places, is not read.
#[derive(Deserialize)]
struct WingFile {
    layout: Layout,
    apartments: Vec<WingApartment>,
}

/// The record for `doors` of a wing file's bytes (plain or gzip JSON): the one
/// parser of wing files, for `vigil_radio_inputs` and link.rs's
/// `Manifest::check_layout`. It reads the layout and apartments only, refuses a
/// layout `check_layout` refuses, and builds `RadioInputs::from_layout`, so two
/// files with the same geometry give the same record whatever else they hold.
pub fn record_from_wing(bytes: &[u8], doors: InteriorDoors) -> Result<RadioInputs, String> {
    let json = if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(bytes), &mut out).map_err(|e| format!("gunzip: {e}"))?;
        out
    } else {
        bytes.to_vec()
    };
    let w: WingFile = serde_json::from_slice(&json).map_err(|e| format!("not a wing file (its layout and apartments): {e}"))?;
    check_layout(&w.layout)?;
    Ok(RadioInputs::from_layout(&w.layout, &w.apartments, doors))
}

/// Every material the layout uses has ITU-R P.2040-4 coefficients in the
/// solver: each wall's construction material (`WALL_MATERIALS`) and, where an
/// opening has a leaf, the leaf's (`LEAF_MATERIALS`). The refusal names each
/// other material and the walls or openings that use it.
pub fn check_materials(layout: &Layout) -> Result<(), String> {
    let walls = layout.walls.iter().filter_map(|w| w.construction.as_ref().map(|c| (c.material, w.id.as_str())));
    let mut used: Vec<(String, &str)> = walls.filter(|(m, _)| wall_class(*m).is_none()).map(|(m, id)| (format!("{m:?}"), id)).collect();
    if leaf_material().is_none() {
        used.extend(layout.openings.iter().filter(|o| o.leaf.is_some()).map(|o| (format!("{DOOR_LEAF_MATERIAL:?} (door leaf)"), o.id.as_str())));
    }
    refuse_materials(&used)
}

/// The refusal of `check_materials` for (material, element id) pairs with no
/// coefficients: Ok when there are none.
fn refuse_materials(unknown: &[(String, &str)]) -> Result<(), String> {
    let mut by: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (m, id) in unknown {
        by.entry(m.as_str()).or_default().push(id);
    }
    if by.is_empty() {
        return Ok(());
    }
    let named: Vec<String> = by.iter().map(|(m, ids)| format!("{m} ({})", ids.join(", "))).collect();
    Err(format!(
        "no ITU-R P.2040-4 coefficients in the radio solver for {}: the solver has {} for walls and {} for door leaves",
        named.join("; "),
        WALL_MATERIALS.map(|(n, _, _)| n).join(", "),
        LEAF_MATERIALS.map(|(n, _)| n).join(", ")
    ))
}

/// A point of the apartment's frame in wing coordinates, wing = origin +
/// R(yaw) · local (WingApartment; fdtd869.py's apartment_to_world), in f64.
pub fn apartment_to_wing(apt: &WingApartment, p: [f64; 2]) -> [f64; 2] {
    let (s, c) = (apt.yaw_rad as f64).sin_cos();
    [apt.origin[0] as f64 + c * p[0] - s * p[1], apt.origin[1] as f64 + s * p[0] + c * p[1]]
}

/// The receiver antenna's feed (vigil_hw::room::INSTALL.antenna, apartment
/// frame) in wing coordinates, metres.
pub fn receiver_in_wing(apt: &WingApartment) -> [f64; 3] {
    let a = vigil_hw::room::INSTALL.antenna;
    let [x, y] = apartment_to_wing(apt, [a[0], a[1]]);
    [x, y, a[2]]
}

/// The receiver polarisation a set of maps was solved for (fdtd869.py
/// --source-axis and --tag; docs/devices/ECALL.md, "Receiver polarisation").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Polarisation {
    /// The meander antenna's main, vertical part: tag "", axis (0, 0, 1).
    Vertical,
    /// Its horizontal part along the unit's face (vigil_hw::room): tag "h", axis (0.70710678, 0.70710678, 0).
    CrossPolar,
}

impl Polarisation {
    pub fn tag(self) -> &'static str {
        match self {
            Polarisation::Vertical => "",
            Polarisation::CrossPolar => "h",
        }
    }

    pub fn axis(self) -> [f64; 3] {
        match self {
            Polarisation::Vertical => [0.0, 0.0, 1.0],
            Polarisation::CrossPolar => [0.70710678, 0.70710678, 0.0],
        }
    }

    /// The polarisation a manifest's tag and sourceAxis (within 1e-6) say, or why neither.
    pub(crate) fn of_manifest(m: &serde_json::Value) -> Result<Polarisation, String> {
        let tag = m.get("tag").and_then(|v| v.as_str()).ok_or("the manifest has no tag")?;
        let axis: Vec<f64> = m
            .get("sourceAxis")
            .and_then(|v| v.as_array())
            .and_then(|a| a.iter().map(|x| x.as_f64()).collect())
            .ok_or("the manifest has no sourceAxis of numbers")?;
        [Polarisation::Vertical, Polarisation::CrossPolar]
            .into_iter()
            .find(|p| p.tag() == tag && axis.len() == 3 && axis.iter().zip(p.axis()).all(|(a, b)| (a - b).abs() <= 1e-6))
            .ok_or_else(|| {
                format!("tag {tag:?} with sourceAxis {axis:?} is neither the vertical set (tag \"\", (0, 0, 1)) nor the cross-polar one (tag \"h\", (0.70710678, 0.70710678, 0))")
            })
    }
}

/// Sort by id; equal ids (a malformed layout) by their whole JSON, so the
/// order is canonical even then.
fn sort_by_id<T: Serialize>(v: &mut [T], id: impl Fn(&T) -> &str) {
    let json = |t: &T| serde_json::to_vec(t).expect("a record element serialises");
    v.sort_by(|a, b| id(a).cmp(id(b)).then_with(|| json(a).cmp(&json(b))));
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// One apartment's share of the record, for its diagnostic fingerprint.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApartmentShare<'a> {
    apartment: &'a ApartmentInput,
    walls: Vec<&'a WallInput>,
    openings: Vec<&'a OpeningInput>,
    beds: Vec<&'a BedInput>,
}

impl RadioInputs {
    /// The solver's inputs for the whole wing: `layout` is the wing's (every
    /// apartment's elements prefixed "apt-N/"), `apartments` their placements.
    /// Requires `check_layout(layout)` to be Ok; a leaf the layout contradicts
    /// (no such wall or room) panics in door::leaf_box, naming the opening.
    pub fn from_layout(layout: &Layout, apartments: &[WingApartment], doors: InteriorDoors) -> RadioInputs {
        let mut walls: Vec<WallInput> = layout
            .walls
            .iter()
            .map(|w| {
                let (material, modelled_as, material_mm) = wall_form(w);
                WallInput { id: w.id.clone(), a_mm: mm2(w.a), b_mm: mm2(w.b), material, modelled_as, material_mm }
            })
            .collect();
        let mut openings: Vec<OpeningInput> = layout
            .openings
            .iter()
            .map(|o| OpeningInput {
                id: o.id.clone(),
                wall_id: o.wall_id.clone(),
                offset_mm: mm(o.offset_m as f64),
                width_mm: mm(o.width_m as f64),
                sill_mm: mm(o.sill_m as f64),
                height_mm: mm(o.height_m as f64),
                leaf: leaf_angle(doors, o).and_then(|a| leaf_box(layout, &o.id, a)).map(|b| LeafInput::of(&b)),
            })
            .collect();
        let mut beds: Vec<BedInput> = layout
            .furniture
            .iter()
            .filter(|f| f.kind == FurnitureKind::Bed)
            .map(|f| BedInput {
                id: f.id.clone(),
                centre_mm: mm2(f.position),
                size_mm: [mm(f.size_m[0] as f64), mm(f.size_m[1] as f64)],
                yaw_mrad: mrad(f.yaw_rad as f64),
            })
            .collect();
        let mut apts: Vec<ApartmentInput> =
            apartments.iter().map(|a| ApartmentInput { id: a.id.clone(), receiver_mm: receiver_in_wing(a).map(mm) }).collect();
        sort_by_id(&mut walls, |w| w.id.as_str());
        sort_by_id(&mut openings, |o| o.id.as_str());
        sort_by_id(&mut beds, |b| b.id.as_str());
        sort_by_id(&mut apts, |a| a.id.as_str());
        RadioInputs {
            format: FORMAT,
            interior_doors: doors,
            modelling: MODELLING,
            ceiling_mm: mm(layout.ceiling_height_m as f64),
            walls,
            openings,
            beds,
            apartments: apts,
        }
    }

    /// The record as compact JSON, fields in declaration order: what
    /// `vigil_radio_inputs` writes and the solver reads.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("the record serialises")
    }

    /// The layout fingerprint: sha256 (hex) of the canonical bytes, over the
    /// whole solved wing. The channel guard compares this one.
    pub fn fingerprint(&self) -> String {
        sha256_hex(&self.canonical_bytes())
    }

    /// For diagnostics, per apartment: the sha256 of its own walls, openings
    /// and beds (ids "apt-N/…") and its receiver. They show which apartment
    /// changed; a map depends on the whole wing (`fingerprint`).
    pub fn apartment_fingerprints(&self) -> BTreeMap<String, String> {
        self.apartments
            .iter()
            .map(|a| {
                let prefix = format!("{}/", a.id);
                let share = ApartmentShare {
                    apartment: a,
                    walls: self.walls.iter().filter(|w| w.id.starts_with(&prefix)).collect(),
                    openings: self.openings.iter().filter(|o| o.id.starts_with(&prefix)).collect(),
                    beds: self.beds.iter().filter(|b| b.id.starts_with(&prefix)).collect(),
                };
                (a.id.clone(), sha256_hex(&serde_json::to_vec(&share).expect("a share serialises")))
            })
            .collect()
    }

    /// The fingerprints file beside a record (`fingerprints_path`): the
    /// fingerprints, the door state, and the material rules' text (not hashed).
    pub fn fingerprints_json(&self) -> serde_json::Value {
        serde_json::json!({
            "layoutFingerprint": self.fingerprint(),
            "apartmentFingerprints": self.apartment_fingerprints(),
            "interiorDoors": self.interior_doors,
            "materialRules": current_rules(),
        })
    }

    /// A record file's bytes back, refused unless they are exactly what
    /// `canonical_bytes` writes: compact, every vector sorted, the format and
    /// modelling of this build.
    pub fn from_canonical(bytes: &[u8]) -> Result<RadioInputs, String> {
        let r: RadioInputs = serde_json::from_slice(bytes).map_err(|e| format!("not a radio-inputs record: {e}"))?;
        if r.format != FORMAT {
            return Err(format!("record format {}, this build reads {FORMAT}", r.format));
        }
        if r.modelling != MODELLING {
            return Err("written with other modelling numbers than this build's".into());
        }
        let mut sorted = r.clone();
        sort_by_id(&mut sorted.walls, |w| w.id.as_str());
        sort_by_id(&mut sorted.openings, |o| o.id.as_str());
        sort_by_id(&mut sorted.beds, |b| b.id.as_str());
        sort_by_id(&mut sorted.apartments, |a| a.id.as_str());
        if sorted != r {
            return Err("its vectors are not sorted by id: not written by vigil_radio_inputs".into());
        }
        if r.canonical_bytes() != bytes {
            return Err("not in canonical form (re-serialised, the bytes differ): hand-edited? write it with vigil_radio_inputs".into());
        }
        Ok(r)
    }
}

fn current_rules() -> Vec<MaterialRule> {
    MATERIAL_RULES.iter().map(|(e, r)| MaterialRule { element: e.to_string(), rule: r.to_string() }).collect()
}

/// Where a record's fingerprints file lives: FILE.fingerprints.json.
pub fn fingerprints_path(record: &Path) -> PathBuf {
    let mut s = record.as_os_str().to_owned();
    s.push(".fingerprints.json");
    PathBuf::from(s)
}

/// Where a record came from, for its fingerprints file (not hashed): the wing
/// recording it was made from, by its path from the repository root, its
/// sha256, and the command that made the record, so the chain from a committed
/// layout to the record to the maps can be repeated from git alone.
pub fn record_source(recording: &str, recording_bytes: &[u8], doors: InteriorDoors, out_name: &str) -> serde_json::Value {
    serde_json::json!({
        "recording": recording,
        "sha256": sha256_hex(recording_bytes),
        "command": format!("vigil_radio_inputs --wing {recording} --interior-doors {} --out {out_name}", doors.as_str()),
    })
}

/// A record and its fingerprints file, both as `vigil_radio_inputs` writes
/// them: the record canonical (`from_canonical`) and the fingerprints file's
/// content the record's own (so its layoutFingerprint is the record's sha256),
/// with this build's rules, and a source (`record_source`).
pub fn check_record(record: &[u8], fingerprints: &[u8]) -> Result<RadioInputs, String> {
    let r = RadioInputs::from_canonical(record)?;
    let mut have: serde_json::Value = serde_json::from_slice(fingerprints).map_err(|e| format!("the fingerprints file: {e}"))?;
    let source = have.as_object_mut().and_then(|o| o.remove("source"));
    let named = |k: &str| source.as_ref().and_then(|s| s.get(k)).and_then(|v| v.as_str()).is_some_and(|s| !s.is_empty());
    if !(named("recording") && named("sha256") && named("command")) {
        return Err("the fingerprints file names no source (recording, sha256, command)".into());
    }
    let want = r.fingerprints_json();
    if have != want {
        return Err(format!(
            "the fingerprints file does not match the record (layoutFingerprint {} there, the record's sha256 is {}; or other rules)",
            have["layoutFingerprint"],
            r.fingerprint()
        ));
    }
    Ok(r)
}

fn read_manifest(path: &Path) -> Result<serde_json::Value, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Whether the channel maps in `dir` were solved for `inputs`: the
/// manifest's radioInputs.layoutFingerprint (written by fdtd869.py) must be
/// `inputs.fingerprint()`. Refused: a manifest without one (solved before
/// layout fingerprints) or with another one (both are named); one solved at
/// another frequency than the radio's carrier (vigil_hw::radio::PHY); and one
/// whose tag and source axis are not one of the two polarisations together.
pub fn check_channel_dir(dir: &Path, inputs: &RadioInputs) -> Result<(), String> {
    check_channel_manifest(&dir.join("manifest.json"), inputs)
}

/// `check_channel_dir` on a manifest file: a run's manifest.json, or its committed copy
/// (vigil-ecall link.rs `CHANNEL_RUNS`, docs/devices/radio_channel/<set>.manifest.json), which
/// the committed extract's windows are sha256-linked to.
pub fn check_channel_manifest(path: &Path, inputs: &RadioInputs) -> Result<(), String> {
    let m = read_manifest(path)?;
    let want = inputs.fingerprint();
    let Some(have) = m.pointer("/radioInputs/layoutFingerprint").and_then(|v| v.as_str()) else {
        return Err(format!(
            "{}: no radioInputs.layoutFingerprint: solved before layout fingerprints; re-solve (tools/radio/fdtd869.py --inputs) for this layout, {want}",
            path.display()
        ));
    };
    if have != want {
        let mut why = Vec::new();
        let doors = m.pointer("/radioInputs/interiorDoors").and_then(|v| v.as_str()).unwrap_or("unrecorded");
        if doors != inputs.interior_doors.as_str() {
            why.push(format!("interior doors {doors} there, {} here", inputs.interior_doors.as_str()));
        }
        if let Some(theirs) = m.pointer("/radioInputs/apartmentFingerprints").and_then(|v| v.as_object()) {
            let ours = inputs.apartment_fingerprints();
            let differ: Vec<&str> =
                ours.iter().filter(|(id, f)| theirs.get(id.as_str()).and_then(|v| v.as_str()) != Some(f.as_str())).map(|(id, _)| id.as_str()).collect();
            if !differ.is_empty() {
                why.push(format!("apartments that differ: {}", differ.join(", ")));
            }
        }
        let why = if why.is_empty() { String::new() } else { format!(" ({})", why.join("; ")) };
        return Err(format!("{}: the maps were solved for layout {have}, but this layout is {want}{why}", path.display()));
    }
    let carrier = vigil_hw::radio::PHY.carrier_hz;
    match m.get("frequencyHz").and_then(|v| v.as_f64()) {
        Some(f) if f == carrier => {}
        f => return Err(format!("{}: solved at {f:?} Hz, but the radio's carrier is {carrier} Hz (vigil_hw::radio::PHY)", path.display())),
    }
    Polarisation::of_manifest(&m).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(())
}

/// `check_channel_dir`, and the set in `dir` is the `pol` polarisation's.
pub fn check_channel_set(dir: &Path, inputs: &RadioInputs, pol: Polarisation) -> Result<(), String> {
    check_channel_manifest_set(&dir.join("manifest.json"), inputs, pol)
}

/// `check_channel_set` on a manifest file (`check_channel_manifest`).
pub fn check_channel_manifest_set(path: &Path, inputs: &RadioInputs, pol: Polarisation) -> Result<(), String> {
    check_channel_manifest(path, inputs)?;
    let m = read_manifest(path)?;
    match Polarisation::of_manifest(&m)? {
        found if found == pol => Ok(()),
        found => Err(format!("{}: a {found:?} set, not the {pol:?} one", path.display())),
    }
}

/// Solid concrete: one layer of the wall's own 0.12 m [D].
const SOLID: WallConstruction = WallConstruction { material: P2040Material::Concrete, layers: 1, layer_thickness_m: 0.12 };
/// A stud wall: two 12.5 mm gypsum boards (vigil_scene::shell::BOARD_M) around an air cavity [D].
const STUD: WallConstruction = WallConstruction { material: P2040Material::Plasterboard, layers: 2, layer_thickness_m: 0.0125 };

/// A wall 0.12 m thick, floor to ceiling, of `construction`.
fn wall_of(id: &str, a: [f32; 2], b: [f32; 2], construction: WallConstruction) -> Wall {
    Wall { id: id.into(), a, b, thickness_m: 0.12, height_m: 2.4, construction: Some(construction) }
}

/// A solid concrete wall.
fn wall(id: &str, a: [f32; 2], b: [f32; 2]) -> Wall {
    wall_of(id, a, b, SOLID)
}

/// A stud wall.
fn stud(id: &str, a: [f32; 2], b: [f32; 2]) -> Wall {
    wall_of(id, a, b, STUD)
}

fn opening(id: &str, wall_id: &str, kind: OpeningKind, at: [f32; 4]) -> Opening {
    let [offset_m, width_m, sill_m, height_m] = at;
    Opening { id: id.into(), wall_id: wall_id.into(), kind, offset_m, width_m, sill_m, height_m, leaf: None }
}

/// A 4 cm leaf on the opening's start jamb, swinging into `room`, with `closer` [D].
fn with_closer(mut o: Opening, room: &str, closer: vigil_contract::DoorCloser) -> Opening {
    o.leaf = Some(vigil_contract::DoorLeaf { hinge: vigil_contract::HingeEnd::Start, swings_into: room.into(), thickness_m: 0.04, closer });
    o
}

/// A leaf without a closer: no rest angle, the apartment's varied leaf.
fn with_leaf(o: Opening, room: &str) -> Opening {
    with_closer(o, room, vigil_contract::DoorCloser::None)
}

fn room(id: &str, polygon: Vec<[f32; 2]>) -> vigil_contract::Room {
    vigil_contract::Room {
        id: id.into(),
        name: id.into(),
        kind: vigil_contract::RoomKind::Bedroom,
        polygon,
        floor: vigil_contract::FloorMaterial::Vinyl,
    }
}

fn furniture(id: &str, kind: FurnitureKind, position: [f32; 2], yaw_rad: f32, size_m: [f32; 3]) -> Furniture {
    Furniture { id: id.into(), kind, position, yaw_rad, size_m, movable: false }
}

/// An apartment placed at `origin`, turned by `yaw_rad`, from its JSON: the
/// fields the radio reads and those WingApartment requires, its optional ones
/// (recordings, care places) absent, so it builds whichever of them the
/// contract has. f32 values go through JSON exactly.
fn apartment(id: &str, origin: [f32; 2], yaw_rad: f32) -> WingApartment {
    serde_json::from_value(serde_json::json!({
        "id": id, "number": 1, "name": id, "residentId": format!("resident-{id}"), "robotId": format!("robot-{id}"),
        "ceilingNodeId": format!("ceiling-node-{id}"), "origin": origin, "yawRad": yaw_rad,
        "door": [0.0, 0.0], "bed": [0.0, 0.0], "dock": [0.0, 0.0],
    }))
    .expect("a WingApartment's JSON")
}

/// The solver's own test wing (tools/radio/example, read by fdtd869.py and
/// compare_build.py --check): a solid wall with a leafless corridor door and
/// a window, a stud wall meeting it with a leafed door into the bedroom west
/// of it, a solid stub crossing the window, a second stud wall on a cell face,
/// a bed, an armchair (not solved) and one apartment, placed so its receiver
/// lands at (0.51, 1.51).
pub fn example_wing() -> (Layout, Vec<WingApartment>) {
    let layout = Layout {
        name: "fdtd869 test wing".into(),
        ceiling_height_m: 2.4,
        rooms: vec![room("apt-1/bedroom", vec![[0.0, 0.0], [1.005, 0.0], [1.005, 2.0], [0.0, 2.0]])],
        walls: vec![
            wall("s-south", [0.0, 0.0], [3.0, 0.0]),
            stud("apt-1/w-bed-east", [1.005, 0.0], [1.005, 2.0]),
            wall("s-stub", [2.2, 0.0], [2.2, -1.0]),
            stud("apt-1/w-living-north", [1.5, 1.6], [2.8, 1.6]),
        ],
        openings: vec![
            with_leaf(opening("apt-1/door-bath", "apt-1/w-bed-east", OpeningKind::Door, [1.0, 0.8, 0.0, 2.05]), "apt-1/bedroom"),
            opening("door-main", "s-south", OpeningKind::Door, [0.1, 0.6, 0.0, 2.05]),
            opening("win-a", "s-south", OpeningKind::Window, [1.8, 0.8, 0.8, 1.3]),
        ],
        furniture: vec![
            furniture("apt-1/bed", FurnitureKind::Bed, [2.0, 1.0], 0.0, [0.9, 0.5, 0.55]),
            furniture("apt-1/armchair", FurnitureKind::Armchair, [0.5, 0.4], 0.0, [0.6, 0.6, 1.0]),
        ],
        zones: vec![],
    };
    (layout, vec![apartment("apt-1", [-3.87, 1.39], 0.0)])
}

/// The files of tools/radio/example: the test wing as a recording holds it
/// (layout and apartments), and its record and fingerprints file for each
/// door state, as `vigil_radio_inputs` writes them.
pub fn example_files() -> Vec<(String, Vec<u8>)> {
    /// Serialised as the recordings are, so an f32 reads back as its shortest decimal (2.4, not 2.4000000953674316).
    #[derive(Serialize)]
    struct WingFile<'a> {
        layout: &'a Layout,
        apartments: &'a [WingApartment],
    }
    let (layout, apartments) = example_wing();
    fn pretty<T: Serialize>(v: &T) -> Vec<u8> {
        let mut b = serde_json::to_vec_pretty(v).expect("JSON serialises");
        b.push(b'\n');
        b
    }
    let wing = pretty(&WingFile { layout: &layout, apartments: &apartments });
    let mut out = vec![];
    for doors in [InteriorDoors::Open, InteriorDoors::Closed] {
        let r = RadioInputs::from_layout(&layout, &apartments, doors);
        let name = format!("inputs-{}.json", doors.as_str());
        let mut side = r.fingerprints_json();
        side["source"] = record_source(&format!("{EXAMPLE_DIR}/wing.json"), &wing, doors, &name);
        out.push((format!("{name}.fingerprints.json"), pretty(&side)));
        out.push((name, r.canonical_bytes()));
    }
    out.insert(0, ("wing.json".to_string(), wing));
    out
}

/// Where the example lives, from the repository root.
pub const EXAMPLE_DIR: &str = "tools/radio/example";

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::DoorCloser;

    /// Two apartments as the wing places them (apt-2 turned by π), a corridor
    /// wall and door, values as f32 holds them (6.3999996, 3.1415927); each
    /// apartment's en-suite door has a leaf, its living-room door none. The
    /// bedroom's east walls are stud walls; apt-1's living-room north wall is
    /// one too, apt-2's is solid (the same id, another construction).
    fn wing() -> (Layout, Vec<WingApartment>) {
        let door = |id: &str, w: &str, offset: f32| opening(id, w, OpeningKind::Door, [offset, 0.9, 0.0, 2.05]);
        let bed = |id: &str, at: [f32; 2], yaw: f32| furniture(id, FurnitureKind::Bed, at, yaw, [2.05, 0.95, 0.55]);
        let layout = Layout {
            name: "test wing".into(),
            ceiling_height_m: 2.4,
            rooms: vec![
                room("apt-1/bathroom", vec![[4.5, 2.2], [6.7, 2.2], [6.7, 4.0], [4.5, 4.0]]),
                room("apt-1/living", vec![[4.5, 0.0], [8.5, 0.0], [8.5, 2.2], [4.5, 2.2]]),
                room("apt-2/bathroom", vec![[12.7, 0.0], [14.9, 0.0], [14.9, 1.8], [12.7, 1.8]]),
            ],
            walls: vec![
                wall("apt-1/w-south", [0.0, 0.0], [8.5, 0.0]),
                stud("apt-1/w-bed-east", [4.5, 0.0], [4.5, 4.0]),
                stud("apt-1/w-living-north", [8.5, 2.2], [6.7, 2.2]),
                wall("apt-2/w-south", [19.4, 4.0], [10.9, 4.0]),
                stud("apt-2/w-bed-east", [14.9, 4.0], [14.9, 0.0]),
                wall("apt-2/w-living-north", [10.9, 1.8], [12.7, 1.8]),
                wall("s-south", [0.0, -6.0], [19.4, -6.0]),
                wall("gap-w-0", [8.5, 4.0], [8.5, 6.3999996]),
            ],
            openings: vec![
                door("apt-1/door-entry", "apt-1/w-south", 0.6),
                with_leaf(door("apt-1/door-bath", "apt-1/w-bed-east", 2.6), "apt-1/bathroom"),
                door("apt-1/door-living", "apt-1/w-bed-east", 0.5),
                opening("apt-1/win-bedroom", "apt-1/w-south", OpeningKind::Window, [1.2, 0.9, 0.8, 2.05]),
                door("apt-2/door-entry", "apt-2/w-south", 0.6),
                with_leaf(door("apt-2/door-bath", "apt-2/w-bed-east", 2.6), "apt-2/bathroom"),
                door("door-main", "s-south", 8.8),
            ],
            furniture: vec![
                bed("apt-1/bed", [1.15, 2.75], 0.0),
                furniture("apt-1/armchair", FurnitureKind::Armchair, [3.0, 1.0], 0.5, [0.8, 0.8, 1.0]),
                bed("apt-2/bed", [18.25, 1.25], std::f32::consts::PI),
            ],
            zones: vec![],
        };
        (layout, vec![apartment("apt-1", [0.0, 0.0], 0.0), apartment("apt-2", [19.4, 4.0], std::f32::consts::PI)])
    }

    fn inputs(l: &Layout, a: &[WingApartment]) -> RadioInputs {
        RadioInputs::from_layout(l, a, InteriorDoors::Open)
    }

    fn leaf_of<'a>(r: &'a RadioInputs, id: &str) -> Option<&'a LeafInput> {
        r.openings.iter().find(|o| o.id == id).unwrap().leaf.as_ref()
    }

    fn wall_input<'a>(r: &'a RadioInputs, id: &str) -> &'a WallInput {
        r.walls.iter().find(|w| w.id == id).unwrap()
    }

    /// A wall is what its construction says, whatever its id: apt-1's and
    /// apt-2's living-room north walls share a name and differ in build.
    #[test]
    fn a_walls_material_and_form_are_its_constructions() {
        assert_eq!(wall_class(P2040Material::Concrete), Some((Material::Concrete, Modelled::Solid)));
        assert_eq!(wall_class(P2040Material::Plasterboard), Some((Material::Plasterboard, Modelled::Boards)));
        assert_eq!(leaf_material(), Some(Material::Wood));
        let (l, a) = wing();
        let r = inputs(&l, &a);
        let form = |id: &str| {
            let w = wall_input(&r, id);
            (w.material, w.modelled_as, w.material_mm)
        };
        assert_eq!(form("apt-1/w-living-north"), (Material::Plasterboard, Modelled::Boards, 25));
        assert_eq!(form("apt-2/w-living-north"), (Material::Concrete, Modelled::Solid, 120));
        assert_eq!(form("apt-1/w-bed-east"), (Material::Plasterboard, Modelled::Boards, 25));
        assert_eq!(form("gap-w-0"), (Material::Concrete, Modelled::Solid, 120));
        // Layers x layer thickness, half a millimetre away from zero: three boards are 37.5 mm.
        assert_eq!(material_mm(&WallConstruction { layers: 3, ..STUD }), 38);
        let mut l3 = l.clone();
        l3.walls.iter_mut().find(|w| w.id == "apt-1/w-living-north").unwrap().construction = Some(WallConstruction { layers: 3, ..STUD });
        assert_eq!(wall_input(&inputs(&l3, &a), "apt-1/w-living-north").material_mm, 38);
    }

    #[test]
    fn check_layout_takes_constructions_then_doors_then_materials() {
        let (l, _) = wing();
        assert_eq!(check_layout(&l), Ok(()));
        assert_eq!(check_materials(&l), Ok(()));
        // A wall without a construction (a recording from before constructions) is refused by
        // vigil-contract's check, before the door rule.
        let mut bare = l.clone();
        bare.walls[1].construction = None;
        bare.openings[2] = with_leaf(bare.openings[2].clone(), "apt-1/living");
        let e = check_layout(&bare).unwrap_err();
        assert_eq!(Err(e.clone()), check_constructions(&bare));
        assert!(e.contains("apt-1/w-bed-east states no construction"), "{e}");
        // A construction that does not fit its wall: a solid layer of another thickness.
        let mut off = l.clone();
        off.walls[0].construction = Some(WallConstruction { layer_thickness_m: 0.2, ..SOLID });
        assert!(check_layout(&off).unwrap_err().contains("apt-1/w-south is solid concrete with a 0.2 m layer in a 0.12 m wall"));
        // A material without coefficients is named with what uses it (none can be built from
        // today's P2040Material, so the refusal itself is held here).
        assert_eq!(refuse_materials(&[]), Ok(()));
        let e = refuse_materials(&[("Brick".into(), "w-1"), ("Brick".into(), "w-2"), ("\"steel\" (door leaf)".into(), "apt-1/door-bath")])
            .unwrap_err();
        assert!(e.contains("Brick (w-1, w-2)") && e.contains("\"steel\" (door leaf) (apt-1/door-bath)"), "{e}");
        assert!(e.contains("the solver has Concrete, Plasterboard for walls and door_wood for door leaves"), "{e}");
    }

    #[test]
    fn a_leaf_is_closed_in_the_closed_set_open_in_the_open_set_and_absent_without_one() {
        let (l, a) = wing();
        let open = RadioInputs::from_layout(&l, &a, InteriorDoors::Open);
        let closed = RadioInputs::from_layout(&l, &a, InteriorDoors::Closed);
        // apt-1's en-suite leaf: hinge at (4.56, 2.6) on the bathroom face of the wall at x = 4.5.
        // Closed it fills the opening, 4 cm into the wall; open it stands 0.9 m into the bathroom.
        let shut = leaf_of(&closed, "apt-1/door-bath").unwrap();
        assert_eq!((shut.centre_mm, shut.size_mm, shut.yaw_mrad, shut.z_mm), ([4540, 3050], [900, 40], 1571, [0, 2050]));
        let wide = leaf_of(&open, "apt-1/door-bath").unwrap();
        assert_eq!((wide.centre_mm, wide.size_mm, wide.yaw_mrad), ([5010, 2620], [900, 40], 0));
        let lb = |rad| leaf_box(&l, "apt-1/door-bath", rad).map(|b| LeafInput::of(&b));
        assert_eq!((Some(shut.clone()), Some(wide.clone())), (lb(DOOR_CLOSED_RAD), lb(DOOR_OPEN_RAD)));
        assert_eq!(shut.material, Material::Wood);
        // No leaf in the layout: air in both sets, the entrance and corridor doors included.
        for id in ["apt-1/door-living", "apt-1/door-entry", "door-main", "apt-1/win-bedroom"] {
            assert!(leaf_of(&open, id).is_none() && leaf_of(&closed, id).is_none(), "{id}");
        }
        // Both states show in the fingerprint, and a leaf on the leafless door would too.
        assert_ne!(open.fingerprint(), closed.fingerprint());
        assert_ne!(open.apartment_fingerprints()["apt-1"], closed.apartment_fingerprints()["apt-1"]);
        let mut moved = l.clone();
        for o in &mut moved.openings {
            let id = o.id.clone();
            match id.as_str() {
                "apt-1/door-bath" => o.leaf = None,
                "apt-1/door-living" => *o = with_leaf(o.clone(), "apt-1/living"),
                _ => {}
            }
        }
        let other = RadioInputs::from_layout(&moved, &a, InteriorDoors::Closed);
        assert!(leaf_of(&other, "apt-1/door-living").is_some() && leaf_of(&other, "apt-1/door-bath").is_none());
        assert_ne!(other.fingerprint(), closed.fingerprint());
        assert_eq!(leaf_angle(InteriorDoors::Closed, &l.openings[1]), Some(DOOR_CLOSED_RAD));
        assert_eq!(leaf_angle(InteriorDoors::Open, &l.openings[1]), Some(DOOR_OPEN_RAD));
        assert_eq!(leaf_angle(InteriorDoors::Open, &l.openings[0]), None);
    }

    #[test]
    fn check_layout_takes_the_leaves_the_two_sets_can_place() {
        let (l, _) = wing();
        assert_eq!(check_layout(&l), Ok(()));
        let (ex, _) = example_wing();
        assert_eq!(check_layout(&ex), Ok(()));
        // Two leaves without a rest angle in one apartment: vigil-contract's check_leaves refuses.
        let mut two = l.clone();
        two.openings[2] = with_leaf(two.openings[2].clone(), "apt-1/living");
        let e = check_layout(&two).unwrap_err();
        assert_eq!(Err(e.clone()), check_leaves(&two), "the gate holds vigil-contract's rule");
        assert!(e.contains("apartment \"apt-1\" has 2 leaves without a rest angle (apt-1/door-bath, apt-1/door-living)"), "{e}");
        // A leaf without a rest angle outside every apartment is refused; with a closer it is placed.
        let mut corridor = l.clone();
        let i = corridor.openings.iter().position(|o| o.id == "door-main").unwrap();
        corridor.openings[i] = with_leaf(corridor.openings[i].clone(), "apt-1/bathroom");
        assert!(check_layout(&corridor).unwrap_err().contains("door-main has no rest angle outside every apartment"));
        corridor.openings[i].leaf.as_mut().unwrap().closer = DoorCloser::HoldOpenRelease { open_rad: DOOR_OPEN_RAD };
        assert_eq!(check_layout(&corridor), Ok(()));
        // A rest angle past open square.
        corridor.openings[i].leaf.as_mut().unwrap().closer = DoorCloser::FreeSwing { left_rad: 2.0 };
        assert!(check_layout(&corridor).unwrap_err().contains("door-main rests at 2 rad, outside 0..π/2"));
    }

    /// Every closer's night rest (door::rest_rad(leaf, NIGHT_REST)), the same in both sets:
    /// self-closing and latched closed (a latched leaf is its closed wood leaf, not wall), a
    /// hold-open leaf closed at night (its day angle is not solved), free-swing at its angle.
    #[test]
    fn a_leaf_with_a_rest_angle_rests_there_in_both_sets() {
        let (mut l, a) = wing();
        let i = l.openings.iter().position(|o| o.id == "apt-1/door-living").unwrap();
        assert_eq!(DoorCloser::HoldOpenRelease { open_rad: 1.0 }.rest_rad(false), Some(1.0), "its day rest, not the maps'");
        for (closer, rest) in [
            (DoorCloser::SelfClosing, DOOR_CLOSED_RAD),
            (DoorCloser::Latched, DOOR_CLOSED_RAD),
            (DoorCloser::FreeSwing { left_rad: DOOR_OPEN_RAD }, DOOR_OPEN_RAD),
            (DoorCloser::HoldOpenRelease { open_rad: 1.0 }, DOOR_CLOSED_RAD),
        ] {
            l.openings[i] = with_closer(l.openings[i].clone(), "apt-1/living", closer);
            assert_eq!(check_layout(&l), Ok(()), "{closer:?}");
            let want = leaf_box(&l, "apt-1/door-living", rest).map(|b| LeafInput::of(&b));
            assert!(want.is_some());
            for doors in [InteriorDoors::Closed, InteriorDoors::Open] {
                assert_eq!(leaf_of(&RadioInputs::from_layout(&l, &a, doors), "apt-1/door-living").cloned(), want, "{closer:?} {doors:?}");
                assert_eq!(leaf_angle(doors, &l.openings[i]), Some(rest));
            }
            assert_eq!(want.unwrap().material, Material::Wood);
        }
    }

    /// The decided layout (fixtures/wing/layout.json, which vigil-wing holds to its
    /// layout::build()): it passes check_layout; each apartment has exactly one leaf without a
    /// rest angle, its en-suite door; and the two sets differ in those eight leaves only, every
    /// other leaf at its night rest: the corridor's two hold-open fire doors closed (open by day,
    /// not solved), and the entry and patio doors at their day rest, which is the same.
    #[test]
    fn the_decided_layout_varies_one_leaf_per_apartment() {
        #[derive(Deserialize)]
        struct WingFile {
            layout: Layout,
            apartments: Vec<WingApartment>,
        }
        let path = vigil_contract::fixtures::path(env!("CARGO_MANIFEST_DIR"), "fixtures/wing/layout.json");
        let w: WingFile = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let l = &w.layout;
        assert_eq!(check_layout(l), Ok(()));
        assert_eq!(w.apartments.len(), 8);
        for apt in &w.apartments {
            let varied = vigil_contract::door::varied_leaf(l, &apt.id).unwrap().map(|o| o.id.clone());
            assert_eq!(varied, Some(format!("{}/door-bath", apt.id)));
        }
        let open = RadioInputs::from_layout(l, &w.apartments, InteriorDoors::Open);
        let closed = RadioInputs::from_layout(l, &w.apartments, InteriorDoors::Closed);
        let differ: Vec<&str> = open.openings.iter().zip(&closed.openings).filter(|(o, c)| o != c).map(|(o, _)| o.id.as_str()).collect();
        assert_eq!(differ, (1..=8).map(|n| format!("apt-{n}/door-bath")).collect::<Vec<_>>());
        let leaves = |r: &RadioInputs| r.openings.iter().filter(|o| o.leaf.is_some()).count();
        assert_eq!((leaves(&open), leaves(&closed)), (26, 26));
        let at = |id: &str, rad: f32| leaf_box(l, id, rad).map(|b| LeafInput::of(&b));
        let leaf = |id: &str| l.openings.iter().find(|o| o.id == id).and_then(|o| o.leaf.as_ref()).unwrap();
        for r in [&open, &closed] {
            for id in ["door-corridor-south", "door-corridor-north"] {
                assert_eq!(leaf_of(r, id).cloned(), at(id, DOOR_CLOSED_RAD), "{id}: closed at night");
                assert_eq!(rest_rad(leaf(id), false), Some(DOOR_OPEN_RAD), "{id}: open by day, which is not solved");
            }
            for o in l.openings.iter().filter(|o| o.id.ends_with("/door-entry") || o.id.ends_with("/door-patio")) {
                let day = rest_rad(o.leaf.as_ref().unwrap(), false).unwrap();
                assert_eq!(rest_rad(o.leaf.as_ref().unwrap(), true), Some(day), "{}: the same night and day", o.id);
                assert_eq!(leaf_of(r, &o.id).cloned(), at(&o.id, day), "{}", o.id);
            }
            assert_eq!(leaf_of(r, "apt-1/door-patio").cloned(), at("apt-1/door-patio", DOOR_CLOSED_RAD));
        }
        for o in l.openings.iter().filter(|o| o.id.ends_with("/door-bath")) {
            assert_eq!((rest_rad(o.leaf.as_ref().unwrap(), true), rest_rad(o.leaf.as_ref().unwrap(), false)), (None, None), "{}", o.id);
        }
        assert_eq!(leaf_of(&closed, "apt-1/door-bath").cloned(), at("apt-1/door-bath", DOOR_CLOSED_RAD));
        assert_eq!(leaf_of(&open, "apt-1/door-bath").cloned(), at("apt-1/door-bath", DOOR_OPEN_RAD));
    }

    #[test]
    fn the_layouts_order_changes_nothing() {
        let (l, a) = wing();
        let base = inputs(&l, &a);
        let (mut r, mut ra) = (l.clone(), a.clone());
        r.walls.reverse();
        r.openings.reverse();
        r.furniture.reverse();
        r.rooms.reverse();
        r.walls.swap(0, 3);
        ra.reverse();
        let other = inputs(&r, &ra);
        assert_eq!(other.canonical_bytes(), base.canonical_bytes());
        assert_eq!(other.apartment_fingerprints(), base.apartment_fingerprints());
        assert!(base.walls.windows(2).all(|w| w[0].id < w[1].id));
    }

    /// 0.4 mm on every value the record reads directly, and the whole wing moved 0.4 mm. A leaf's
    /// box is derived from its wall's position and thickness and its opening's place together,
    /// so noise on those at once can add up past half a millimetre there; it is moved whole.
    #[test]
    fn noise_under_half_a_millimetre_changes_nothing() {
        let (l, a) = wing();
        for doors in [InteriorDoors::Open, InteriorDoors::Closed] {
            let base = RadioInputs::from_layout(&l, &a, doors).fingerprint();
            for sign in [1.0f32, -1.0] {
                let d = sign * 0.0004;
                let (mut n, mut na) = (l.clone(), a.clone());
                n.ceiling_height_m += d;
                for w in &mut n.walls {
                    w.a = [w.a[0] + d, w.a[1] + d];
                    w.b = [w.b[0] + d, w.b[1] + d];
                    // The material's thickness (layers x layer) by d; a solid wall's own with it. A
                    // stud wall's own thickness places the leaf on its face, so it stays.
                    let c = w.construction.as_mut().unwrap();
                    c.layer_thickness_m += d / c.layers as f32;
                    if c.material == P2040Material::Concrete {
                        w.thickness_m += d;
                    }
                }
                for r in &mut n.rooms {
                    r.polygon.iter_mut().for_each(|p| *p = [p[0] + d, p[1] + d]);
                }
                for o in &mut n.openings {
                    if o.leaf.is_none() {
                        o.offset_m += d;
                        o.width_m -= d;
                    }
                    o.sill_m += d;
                    o.height_m -= d;
                }
                for f in &mut n.furniture {
                    f.position = [f.position[0] + d, f.position[1] + d];
                    f.size_m[0] -= d;
                    f.size_m[1] += d;
                    f.yaw_rad += sign * 2e-5;
                }
                for ap in &mut na {
                    ap.origin = [ap.origin[0] + d, ap.origin[1] - d];
                    // 0.01 mrad, against the origin's shift: the receiver, 4.38 m out, moves 0.04 mm.
                    ap.yaw_rad -= sign * 1e-5;
                }
                assert_eq!(RadioInputs::from_layout(&n, &na, doors).fingerprint(), base, "noise {d}, {doors:?}");
            }
        }
    }

    #[test]
    fn a_millimetre_on_one_apt2_wall_changes_the_wing_and_apt2_only() {
        let (l, a) = wing();
        let base = inputs(&l, &a);
        let mut moved = l.clone();
        let w = moved.walls.iter_mut().find(|w| w.id == "apt-2/w-living-north").unwrap();
        w.a[1] += 0.001;
        w.b[1] += 0.001;
        let m = inputs(&moved, &a);
        assert_ne!(m.fingerprint(), base.fingerprint());
        let (fb, fm) = (base.apartment_fingerprints(), m.apartment_fingerprints());
        assert_ne!(fm["apt-2"], fb["apt-2"]);
        assert_eq!(fm["apt-1"], fb["apt-1"]);
        // A corridor wall is in no apartment's share, but in the wing's.
        let mut corridor = l.clone();
        corridor.walls.iter_mut().find(|w| w.id == "s-south").unwrap().a[1] += 0.001;
        let c = inputs(&corridor, &a);
        assert_ne!(c.fingerprint(), base.fingerprint());
        assert_eq!(c.apartment_fingerprints(), fb);
    }

    #[test]
    fn what_the_solver_reads_changes_the_fingerprint() {
        let (l, a) = wing();
        let open = inputs(&l, &a);
        let changed = |f: &dyn Fn(&mut RadioInputs)| {
            let mut r = open.clone();
            f(&mut r);
            r.fingerprint() != open.fingerprint()
        };
        assert!(changed(&|r| r.modelling.slab_mm = 250));
        assert!(changed(&|r| r.modelling.slab_material = Material::Plasterboard));
        assert!(changed(&|r| r.modelling.bed_sheet_mm[1] = 400));
        assert!(changed(&|r| r.modelling.min_wall_width_cells = 2));
        assert!(changed(&|r| r.walls[0].material = Material::Concrete));
        assert!(changed(&|r| r.walls[0].modelled_as = Modelled::Solid));
        assert!(changed(&|r| r.walls[0].material_mm = 26));
        assert!(changed(&|r| r.apartments[0].receiver_mm[2] = 2300));
        assert!(changed(&|r| r.openings[0].sill_mm = 10));
        // A solid wall's layer, a stud wall's boards, a wall's construction and a leaf's thickness are read.
        let mut thick = l.clone();
        let s = thick.walls.iter_mut().find(|w| w.id == "s-south").unwrap();
        s.thickness_m = 0.2;
        s.construction = Some(WallConstruction { layer_thickness_m: 0.2, ..SOLID });
        assert_ne!(inputs(&thick, &a).fingerprint(), open.fingerprint());
        let mut boards = l.clone();
        boards.walls.iter_mut().find(|w| w.id == "apt-1/w-living-north").unwrap().construction = Some(WallConstruction { layers: 3, ..STUD });
        assert_ne!(inputs(&boards, &a).fingerprint(), open.fingerprint());
        let mut built = l.clone();
        built.walls.iter_mut().find(|w| w.id == "apt-1/w-living-north").unwrap().construction =
            Some(WallConstruction { layer_thickness_m: 0.12, ..SOLID });
        assert_ne!(inputs(&built, &a).fingerprint(), open.fingerprint());
        let mut leaf = l.clone();
        leaf.openings[1].leaf.as_mut().unwrap().thickness_m = 0.05;
        assert_ne!(inputs(&leaf, &a).fingerprint(), open.fingerprint());
    }

    #[test]
    fn what_the_solver_does_not_read_leaves_the_fingerprint() {
        let (l, a) = wing();
        let base = inputs(&l, &a);
        // A leafless window turned into a leafless door: air both ways.
        let mut kind = l.clone();
        kind.openings.iter_mut().find(|o| o.id == "apt-1/win-bedroom").unwrap().kind = OpeningKind::Door;
        assert_eq!(inputs(&kind, &a).fingerprint(), base.fingerprint());
        // apt-1 placed elsewhere and turned by π, its receiver where it was: (8.76, 0.24) + R(π) (4.38, 0.12).
        let mut placed = a.clone();
        placed[0].origin = [8.76, 0.24];
        placed[0].yaw_rad = std::f32::consts::PI;
        assert_eq!(inputs(&l, &placed).fingerprint(), base.fingerprint());
        // A stud wall's own thickness (its cavity): only its boards are drawn (a leaf hangs on a
        // wall's face, so it would move: compare a stud wall without a leaf).
        let mut thin = l.clone();
        thin.walls.iter_mut().find(|w| w.id == "apt-1/w-living-north").unwrap().thickness_m = 0.1;
        assert_eq!(inputs(&thin, &a).fingerprint(), base.fingerprint());
        // An armchair, a room's name, the rules' text: not in the record at all.
        let mut named = l.clone();
        named.rooms[0].name = "en-suite".into();
        assert_eq!(inputs(&named, &a).fingerprint(), base.fingerprint());
        let text = String::from_utf8(base.canonical_bytes()).unwrap();
        for absent in ["armchair", "materialRules", "\"kind\"", "originMm", "not modelled", "swingsInto", "hinge"] {
            assert!(!text.contains(absent), "{absent}");
        }
        // The rules travel in the fingerprints file instead.
        let rules = base.fingerprints_json()["materialRules"].as_array().unwrap().clone();
        assert_eq!(rules.len(), MATERIAL_RULES.len());
        assert!(rules.iter().any(|r| r["rule"].as_str().unwrap().contains("OPEN PHYSICS GAP")));
    }

    #[test]
    fn canonical_bytes_parse_and_reserialise_identically() {
        let (l, a) = wing();
        let r = RadioInputs::from_layout(&l, &a, InteriorDoors::Closed);
        let bytes = r.canonical_bytes();
        let back: RadioInputs = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(back, r);
        assert_eq!(back.canonical_bytes(), bytes);
        assert_eq!(RadioInputs::from_canonical(&bytes).unwrap(), r);
        assert_eq!(r.fingerprint(), format!("{:x}", Sha256::digest(&bytes)));
        // The field order is fixed, and lengths are integers.
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(text.starts_with(
            r#"{"format":2,"interiorDoors":"closed","modelling":{"slabMm":200,"slabMaterial":"concrete","bedSheetMm":[300,350],"minWallWidthCells":1},"ceilingMm":2400,"walls":["#
        ));
        assert!(text.contains(r#"{"id":"apt-1/w-bed-east","aMm":[4500,0],"bMm":[4500,4000],"material":"plasterboard","modelledAs":"boards","materialMm":25}"#));
        assert!(text.contains(r#"{"id":"gap-w-0","aMm":[8500,4000],"bMm":[8500,6400],"material":"concrete","modelledAs":"solid","materialMm":120}"#));
        assert!(text.contains(
            r#"{"id":"apt-1/door-bath","wallId":"apt-1/w-bed-east","offsetMm":2600,"widthMm":900,"sillMm":0,"heightMm":2050,"leaf":{"centreMm":[4540,3050],"sizeMm":[900,40],"yawMrad":1571,"zMm":[0,2050],"material":"wood"}}"#
        ));
        assert!(text.contains(r#"{"id":"apt-1/door-entry","wallId":"apt-1/w-south","offsetMm":600,"widthMm":900,"sillMm":0,"heightMm":2050}"#));
        assert!(text.contains(r#"{"id":"apt-2/bed","centreMm":[18250,1250],"sizeMm":[2050,950],"yawMrad":3142}"#));
        assert!(text.ends_with(r#""apartments":[{"id":"apt-1","receiverMm":[4380,120,2200]},{"id":"apt-2","receiverMm":[15020,3880,2200]}]}"#));
        // Anything else is refused: pretty-printed, unsorted, other modelling, the format before
        // constructions, a wall without its material's thickness, an extra field.
        let pretty = serde_json::to_vec_pretty(&r).unwrap();
        assert!(RadioInputs::from_canonical(&pretty).unwrap_err().contains("canonical"));
        let mut unsorted = r.clone();
        unsorted.walls.swap(0, 1);
        assert!(RadioInputs::from_canonical(&unsorted.canonical_bytes()).unwrap_err().contains("sorted"));
        let mut other = r.clone();
        other.modelling.slab_mm = 250;
        assert!(RadioInputs::from_canonical(&other.canonical_bytes()).unwrap_err().contains("modelling"));
        let mut old = r.clone();
        old.format = 1;
        assert!(RadioInputs::from_canonical(&old.canonical_bytes()).unwrap_err().contains("record format 1, this build reads 2"));
        let bare = text.replacen(r#","materialMm":120"#, "", 1);
        assert!(RadioInputs::from_canonical(bare.as_bytes()).unwrap_err().contains("materialMm"));
        let extra = text.replacen(r#"{"format":2,"#, r#"{"format":2,"note":"x","#, 1);
        assert!(RadioInputs::from_canonical(extra.as_bytes()).is_err());
    }

    #[test]
    fn the_fingerprints_file_must_be_the_records() {
        let (l, a) = wing();
        let r = inputs(&l, &a);
        let source = record_source("web/public/recordings/wing_night.json.gz", b"the recording", InteriorDoors::Open, "radio_inputs.open.json");
        assert_eq!(source["sha256"], format!("{:x}", Sha256::digest(b"the recording")));
        assert_eq!(
            source["command"],
            "vigil_radio_inputs --wing web/public/recordings/wing_night.json.gz --interior-doors open --out radio_inputs.open.json"
        );
        let mut side = r.fingerprints_json();
        side["source"] = source;
        let fp = serde_json::to_vec(&side).unwrap();
        assert_eq!(check_record(&r.canonical_bytes(), &fp).unwrap(), r);
        assert_eq!(r.fingerprints_json()["layoutFingerprint"], r.fingerprint());
        assert_eq!(r.fingerprints_json()["interiorDoors"], "open");
        // A fingerprints file that names no source is refused.
        let bare = serde_json::to_vec(&r.fingerprints_json()).unwrap();
        assert!(check_record(&r.canonical_bytes(), &bare).unwrap_err().contains("names no source"));
        // A hand edit that stays canonical (the ceiling 1 mm higher) no longer matches its fingerprints.
        let edited = String::from_utf8(r.canonical_bytes()).unwrap().replace(r#""ceilingMm":2400"#, r#""ceilingMm":2401"#);
        assert!(check_record(edited.as_bytes(), &fp).unwrap_err().contains("does not match"));
        // Nor does a fingerprints file with another rule text.
        let mut v = side.clone();
        v["materialRules"][0]["rule"] = "concrete, 0.15 m [D]".into();
        assert!(check_record(&r.canonical_bytes(), &serde_json::to_vec(&v).unwrap()).is_err());
    }

    #[test]
    fn the_receiver_is_install_antenna_placed() {
        let (l, a) = wing();
        let r = inputs(&l, &a);
        let ant = vigil_hw::room::INSTALL.antenna;
        let rx = |id: &str| r.apartments.iter().find(|x| x.id == id).unwrap().receiver_mm;
        // apt-1: origin (0, 0), yaw 0.
        assert_eq!(rx("apt-1"), [mm(ant[0]), mm(ant[1]), mm(ant[2])]);
        assert_eq!(rx("apt-1"), [4380, 120, 2200]);
        // apt-2: origin (19.4, 4.0), turned by π: x = 19.4 - 4.38, y = 4.0 - 0.12.
        assert_eq!(rx("apt-2"), [mm(19.4 - ant[0]), mm(4.0 - ant[1]), mm(ant[2])]);
        assert_eq!(rx("apt-2"), [15020, 3880, 2200]);
    }

    #[test]
    fn the_solvers_example_is_current() {
        let dir = vigil_contract::fixtures::repo_root(env!("CARGO_MANIFEST_DIR")).join(EXAMPLE_DIR);
        for (name, want) in example_files() {
            let have = std::fs::read(dir.join(&name)).unwrap_or_default();
            assert!(have == want, "{EXAMPLE_DIR}/{name} is not this build's: rewrite it with vigil_radio_inputs --example {EXAMPLE_DIR}");
        }
        let (layout, apts) = example_wing();
        let r = RadioInputs::from_layout(&layout, &apts, InteriorDoors::Closed);
        assert_eq!(r.apartments[0].receiver_mm, [510, 1510, 2200]);
        assert_eq!(r.beds.len(), 1);
        assert!(leaf_of(&r, "apt-1/door-bath").is_some() && leaf_of(&r, "door-main").is_none());
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vigil-radio-inputs-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A manifest as fdtd869.py writes one, for these inputs and polarisation.
    fn manifest(r: &RadioInputs, pol: Polarisation) -> serde_json::Value {
        serde_json::json!({
            "frequencyHz": 869.225e6, "tag": pol.tag(),
            "sourceAxis": if pol == Polarisation::Vertical { vec![0.0, 0.0, 1.0] } else { vec![0.7071067811865476, 0.7071067811865476, 0.0] },
            "radioInputs": {"file": "radio_inputs.json", "layoutFingerprint": r.fingerprint(),
                            "apartmentFingerprints": r.apartment_fingerprints(), "interiorDoors": r.interior_doors},
        })
    }

    #[test]
    fn check_channel_dir_refuses_a_missing_or_other_fingerprint() {
        let (l, a) = wing();
        let r = inputs(&l, &a);
        let dir = scratch("channel");
        let write = |m: &serde_json::Value| std::fs::write(dir.join("manifest.json"), serde_json::to_vec(m).unwrap()).unwrap();
        // Today's manifests: the old input path entry, no fingerprint.
        write(&serde_json::json!({"inputs": {"web/public/recordings/wing_night.json": "d234ffaa"}, "receivers": []}));
        let e = check_channel_dir(&dir, &r).unwrap_err();
        assert!(e.contains("solved before layout fingerprints; re-solve"), "{e}");
        // Solved for the other door state.
        let closed = RadioInputs::from_layout(&l, &a, InteriorDoors::Closed);
        write(&manifest(&closed, Polarisation::Vertical));
        let e = check_channel_dir(&dir, &r).unwrap_err();
        assert!(e.contains(&closed.fingerprint()) && e.contains(&r.fingerprint()), "{e}");
        assert!(e.contains("interior doors closed there, open here") && e.contains("apartments that differ: apt-1, apt-2"), "{e}");
        // Solved for this wing.
        write(&manifest(&r, Polarisation::Vertical));
        assert_eq!(check_channel_dir(&dir, &r), Ok(()));
        assert!(check_channel_dir(&dir.join("absent"), &r).is_err());
    }

    #[test]
    fn check_channel_dir_refuses_another_frequency() {
        let (l, a) = wing();
        let r = inputs(&l, &a);
        let dir = scratch("frequency");
        for f in [serde_json::json!(869.2e6), serde_json::Value::Null] {
            let mut m = manifest(&r, Polarisation::Vertical);
            m["frequencyHz"] = f;
            std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&m).unwrap()).unwrap();
            let e = check_channel_dir(&dir, &r).unwrap_err();
            assert!(e.contains("but the radio's carrier is 869225000 Hz"), "{e}");
        }
    }

    #[test]
    fn check_channel_dir_refuses_a_tag_that_is_not_its_axis() {
        let (l, a) = wing();
        let r = inputs(&l, &a);
        let dir = scratch("tag");
        let bad: [(serde_json::Value, serde_json::Value); 5] = [
            ("h".into(), serde_json::json!([0.0, 0.0, 1.0])),
            ("".into(), serde_json::json!([0.7071067811865476, 0.7071067811865476, 0.0])),
            ("".into(), serde_json::json!([0.0, 0.00001, 1.0])),
            ("v".into(), serde_json::json!([0.0, 0.0, 1.0])),
            (serde_json::Value::Null, serde_json::json!([0.0, 0.0, 1.0])),
        ];
        for (tag, axis) in bad {
            let mut m = manifest(&r, Polarisation::Vertical);
            m["tag"] = tag.clone();
            m["sourceAxis"] = axis.clone();
            std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&m).unwrap()).unwrap();
            assert!(check_channel_dir(&dir, &r).is_err(), "tag {tag} axis {axis} was accepted");
        }
        let mut m = manifest(&r, Polarisation::Vertical);
        m.as_object_mut().unwrap().remove("sourceAxis");
        std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&m).unwrap()).unwrap();
        assert!(check_channel_dir(&dir, &r).unwrap_err().contains("no sourceAxis"));
    }

    #[test]
    fn check_channel_set_wants_its_polarisation() {
        let (l, a) = wing();
        let r = inputs(&l, &a);
        let dir = scratch("set");
        for (solved, asked, ok) in [
            (Polarisation::Vertical, Polarisation::Vertical, true),
            (Polarisation::CrossPolar, Polarisation::CrossPolar, true),
            (Polarisation::Vertical, Polarisation::CrossPolar, false),
            (Polarisation::CrossPolar, Polarisation::Vertical, false),
        ] {
            std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&manifest(&r, solved)).unwrap()).unwrap();
            let got = check_channel_set(&dir, &r, asked);
            assert_eq!(got.is_ok(), ok, "{solved:?} checked as {asked:?}: {got:?}");
            if !ok {
                assert!(got.unwrap_err().contains(&format!("a {solved:?} set, not the {asked:?} one")));
            }
        }
    }
}
