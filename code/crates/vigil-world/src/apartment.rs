//! The simulated care apartment: bedroom, en-suite bathroom, living room.
//!
//! Dimensions are a design reference [D] (a 4.5 x 4.0 m care-home bedroom,
//! ceiling 2.4 m as in docs/PLAN.md §4); real sites replace this with a scan.

use vigil_contract::*;
use vigil_nav::{Grid, Pose2};

pub const CEILING_M: f32 = 2.4;
const WALL_T: f32 = 0.12;
/// Distance from a seat's centre to where one stands before sitting down on
/// it, metres [D]: the same for the chairs, the sofa and the toilet.
pub const SEAT_FRONT_M: f32 = 0.6;
/// The WC's seat top, metres: ADM vol 2 Diagram 19, "480mm*" (the asterisk
/// is the pan's tolerance), and the Scottish Technical Handbook
/// (non-domestic) 3.12.8, "a seat height of 480 mm, to assist in ease of
/// transfer to and from a wheelchair" (research table R12). It was 0.43 [D],
/// the scene asset's pan rim 0.40 m plus seat and lid 0.03 m
/// (tools/scene/parametric.py `toilet`), which regen-2 rebuilds to it.
pub const TOILET_SEAT_M: f32 = 0.48;
/// The basin's rim, metres: ADM vol 2 Diagram 20, 720–740 mm for a basin used
/// from the WC, as in Diagrams 18 and 24 (R12), the middle [D]. It was 0.85
/// [D]. The layout's sink height is its rim (the scene fits the asset's rim
/// to it, tools/scene/parametric.py `washbasin`).
pub const BASIN_RIM_M: f32 = 0.73;
/// Seated on the toilet, the pelvis is over the seat ring's centre: this far
/// from the toilet's centre along its facing (parametric.py: the ring's
/// centre sits 0.08 m toward the front), metres.
const TOILET_PELVIS_FORWARD_M: f32 = 0.08;
/// Standing to wash at the basin, the pelvis is this far in front of the
/// basin's front edge, metres [D].
const BASIN_STAND_M: f32 = 0.3;
/// Where the walker is parked by the armchair (the layout's walker item and
/// `Places::walker_start`), heading `world::AID_PARKED_YAW`: its footprint
/// `PARKED_CLEARANCE_M` east of the armchair's. It stood at (2.85, 1.15),
/// 0.05 m into the armchair (SIM-PHYS's MuJoCo run pushed it out).
const WALKER_PARKING: [f32; 2] = [2.95, 1.15];
/// Between a parked walker and the furniture beside it, m [D: 5 cm, so it
/// stands free of the chair rather than touching it, as a carer leaves it,
/// and a contact solver has nothing to push apart].
pub const PARKED_CLEARANCE_M: f32 = 0.05;

/// Named places used by the simulation and the robot's missions.
#[derive(Clone, Copy, Debug)]
pub struct Places {
    pub robot_dock: Pose2,
    /// Pelvis positions of the resident.
    pub in_bed: [f32; 2],
    pub sitting_in_bed: [f32; 2],
    pub bed_edge: [f32; 2],
    pub standing_at_bed: [f32; 2],
    /// Where a bathroom visit's walk ends: in front of the toilet, where one
    /// turns to sit down (`SEAT_FRONT_M` from its centre along its facing).
    pub bathroom_inside: [f32; 2],
    /// Seated on the toilet: the pelvis, and the way the seated person faces
    /// (the seat top is `TOILET_SEAT_M`).
    pub toilet_seat: [f32; 2],
    pub toilet_yaw: f32,
    /// Standing at the basin to wash: where, and facing it.
    pub basin_front: [f32; 2],
    pub basin_yaw: f32,
    /// The corridor entry door's place (`ENTRY_DOOR_ID`'s `ExitPlace::inside`):
    /// where staff coming in from the corridor arrive. It is one of the
    /// apartment's doors out (`Apartment::exits`), named, never "the" exit.
    pub entry_door: [f32; 2],
    /// Walking-aid start (out of reach) and bedside target.
    pub walker_start: [f32; 2],
    pub aid_bedside: [f32; 2],
    pub robot_wait: [f32; 2],
    /// Mattress top height.
    pub mattress_m: f32,
}

pub struct Apartment {
    pub layout: Layout,
    pub places: Places,
    /// Raw occupancy: walls (minus openings) and fixed furniture.
    pub map: Grid,
}

/// A walk through a door out starts and ends this far from the doorway's
/// middle on its wall's centre line, m [D].
pub const EXIT_PLACE_M: f32 = 0.15;

/// One door out of the apartment as the simulation walks it, from the
/// product's exit rule (vigil_perception::exits). The corridor entry is the
/// one named `ENTRY_DOOR_ID`; any other door out (the patio door) is an exit
/// too, but not the entry.
#[derive(Clone, Debug, PartialEq)]
pub struct ExitPlace {
    pub door_id: String,
    /// `EXIT_PLACE_M` into the apartment from the doorway's middle.
    pub inside: [f32; 2],
    /// `EXIT_PLACE_M` out of it, beyond the wall.
    pub outside: [f32; 2],
}

/// Every door out of `layout` (vigil_perception::exits), in its order.
pub fn exit_places(layout: &Layout) -> Vec<ExitPlace> {
    let exits = vigil_perception::exits(layout).unwrap_or_else(|e| panic!("the apartment's exits: {e}"));
    exits
        .into_iter()
        .map(|e| {
            let at = |d: f32| [e.middle[0] + e.inward[0] * d, e.middle[1] + e.inward[1] * d];
            ExitPlace { door_id: e.zone.id, inside: at(EXIT_PLACE_M), outside: at(-EXIT_PLACE_M) }
        })
        .collect()
}

impl Apartment {
    /// Every door out of the apartment (`exit_places`).
    pub fn exits(&self) -> Vec<ExitPlace> {
        exit_places(&self.layout)
    }
}

/// What a wall the simulator authors is for; its construction follows from
/// it [D] (docs/RESIDENTS.md, "Wall construction", with the sources). Every
/// wall of the apartment, its en-suite and the wing states its function where
/// it is built, and the layout carries the construction it gives: the one
/// source of wall build-up for the radio, the radar, the scene and the
/// acoustics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallFunction {
    /// The outside beyond it: solid concrete of the wall's thickness.
    Envelope,
    /// Encloses a suite (party walls, the apartment's walls to the corridor
    /// and to communal rooms) or a communal or ancillary room: concrete of
    /// its own thickness.
    FireSeparating,
    /// Inside one suite (the bedroom's east wall, the en-suite's south wall,
    /// its boxed ducts): a stud partition, two gypsum boards around an air
    /// cavity.
    SuiteInternal,
}

impl WallFunction {
    /// The construction of a wall of this function, `thickness_m` thick.
    pub fn construction(self, thickness_m: f32) -> WallConstruction {
        match self {
            WallFunction::Envelope | WallFunction::FireSeparating => {
                WallConstruction { material: P2040Material::Concrete, layers: 1, layer_thickness_m: thickness_m }
            }
            WallFunction::SuiteInternal => {
                WallConstruction { material: P2040Material::Plasterboard, layers: 2, layer_thickness_m: vigil_scene::shell::BOARD_M as f32 }
            }
        }
    }

    /// A wall of this function from `a` to `b`, `thickness_m` thick, floor to ceiling.
    pub fn wall(self, id: &str, a: P2, b: P2, thickness_m: f32) -> Wall {
        Wall { id: id.into(), a, b, thickness_m, height_m: CEILING_M, construction: Some(self.construction(thickness_m)) }
    }
}

fn wall(id: &str, a: P2, b: P2, function: WallFunction) -> Wall {
    function.wall(id, a, b, WALL_T)
}

fn opening(id: &str, wall_id: &str, kind: OpeningKind, offset_m: f32, width_m: f32) -> Opening {
    let (sill_m, height_m) = match kind {
        OpeningKind::Door => (0.0, 2.05),
        OpeningKind::Window => (0.8, 1.3),
    };
    Opening {
        id: id.into(),
        wall_id: wall_id.into(),
        kind,
        offset_m,
        width_m,
        sill_m,
        height_m,
        leaf: None,
    }
}

/// The bathroom door's opening id (the en-suite's door, `ensuite::ensuite`).
pub const BATH_DOOR_ID: &str = "door-bath";
/// Door leaf thickness, metres: the scene manifest's `door_wood` layer
/// (assets/scene/manifest.json, "door leaf thickness" [D]; a test holds
/// them equal).
pub const DOOR_LEAF_T_M: f32 = 0.04;

/// The bathroom door's leaf: hung on its north jamb (the opening's end
/// along the bedroom's east wall; y 4.47 in the apartment) [D: the hinge
/// side is not from a source], swinging out of the bathroom into the
/// bedroom, as Approved Document M Vol 2 5.3 prefers for WC doors
/// ("Preferably, all doors to WC cubicles … open out") and 5.4(e) asks of
/// their emergency release ("capable of being opened outwards, from the
/// outside"); 5.21(e), the en-suite's own (R14); docs/RESIDENTS.md "The
/// bathroom door". It has no closer: a door inside the suite stays where
/// its users leave it (vigil-day `BathDoorHabit`), the apartment's one leaf
/// without a rest angle (`vigil_contract::door::varied_leaf`).
fn bath_door_leaf() -> DoorLeaf {
    DoorLeaf { hinge: HingeEnd::End, swings_into: "bedroom".into(), thickness_m: DOOR_LEAF_T_M, closer: DoorCloser::None }
}

/// The entry door's opening id (w-east, onto the corridor).
pub const ENTRY_DOOR_ID: &str = "door-entry";

/// The id of the wall closing the apartment's corridor-side notch (`build`).
pub const NOTCH_WALL_ID: &str = "notch";
/// The entry door's clear width, m [D: 1.0; Approved Document M vol 2
/// Table 2 asks at least 800 mm effective clear width straight on and
/// 825 mm at right angles to a 1200 mm access route, Approved Document B
/// vol 2 Table 2.3 at least 750 mm for up to 60 people].
pub const ENTRY_DOOR_W_M: f32 = 1.0;
/// Where a walking-aid user's free-swing entry door is left, rad [D: open
/// square to the wall, so the closer is no obstacle, the reason ADB vol 2
/// 2.45 gives for a free-swing closer].
pub const ENTRY_LEFT_OPEN_RAD: f32 = vigil_contract::door::DOOR_OPEN_RAD;

/// The entry door's closer for the apartment's resident: a fire door's
/// self-closer (Approved Document B vol 2 2.42 p. 26, every door from a
/// care home bedroom to a corridor a fire door E 30; Appendix C 5, p. 165,
/// fire doors fitted with a self-closing device; the fire safety risk
/// assessment guide for residential care premises §4.1, p. 73), or, for a
/// resident who uses a walking aid, a free-swing closer left open (ADB vol
/// 2 2.45 p. 27, "Bedrooms: free-swing door closers" where a self-closer
/// "could present an obstacle"; ADM vol 2 3.10(l)) [D: which residents get
/// one is the site's risk assessment; here every walking-aid user].
pub fn entry_closer(uses_walking_aid: bool) -> DoorCloser {
    if uses_walking_aid {
        DoorCloser::FreeSwing { left_rad: ENTRY_LEFT_OPEN_RAD }
    } else {
        DoorCloser::SelfClosing
    }
}

/// The entry door's leaf: 1.0 m (`ENTRY_DOOR_W_M`), hung on its south jamb
/// (y 0.6) [D: so that open it lies along the living room's south part,
/// clear of the table (its corner 1.10 m from that jamb, the leaf's sweep
/// 1.0 m), the dining chair and the walker let go at it], swinging into
/// the apartment [D: Approved Document B vol 2 5.11, p. 48, asks a door to
/// open in the direction of escape "whenever reasonably practicable" and
/// requires it only for more than 60 people; opening outward it would need
/// a recess off the corridor, 5.13 and ADM vol 2 3.14(g)].
fn entry_door_leaf(closer: DoorCloser) -> DoorLeaf {
    DoorLeaf { hinge: HingeEnd::Start, swings_into: "living".into(), thickness_m: DOOR_LEAF_T_M, closer }
}

/// The patio door's opening id: the bedroom's door to the garden (N-13's C1,
/// chosen by the engineering review 2026-11-15; docs/RESIDENTS.md "The patio door").
pub const PATIO_DOOR_ID: &str = "door-patio";
/// Its clear opening along w-west, y [south, north], m: 0.90 m [D] (ADM vol
/// 1 M4(3) 3.23 asks 3.22(f)'s 850 mm of other external doors), 2.05 m high,
/// its frame y 0.30–1.40, 0.05 m south of the dock (y 1.45).
pub const PATIO_Y_M: [f32; 2] = [0.40, 1.30];
/// The patio door's frame (lining and architrave) on the bedroom's face at
/// each jamb: this far beyond the clear opening along the wall, projecting
/// this far from the face, m [D: no official source read gives a frame's
/// size]. Checked clear by the tests (`patio_frame`: every item, the
/// walker's places and the robot's reverse onto the dock); not an obstacle
/// in any model (no occupancy grid, footprint or sensor scene has it).
pub const PATIO_FRAME_BEYOND_M: f32 = 0.10;
pub const PATIO_FRAME_PROJECTION_M: f32 = 0.02;

/// The patio door's leaf: solid [D: unglazed], 0.90 × 2.05 m and
/// `DOOR_LEAF_T_M` thick, hung on the opening's north jamb [D: the latch
/// edge at the south jamb, not beside the dock where the docked robot
/// stands], opening 90° outward into the garden (Approved Document B vol 2
/// 5.11, p. 48, "The door of any doorway or exit should be hung to open in
/// the direction of escape whenever reasonably practicable"; 5.12(a), "Open
/// by a minimum of 90 degrees"). Closed at rest and held by a security
/// latch [D] (the fire safety risk assessment guide for residential care
/// premises, pp. 29–30: "where elderly people may wander out of a building
/// … you may have some form of security latches on final exit doors"),
/// which the fire alarm releases: not modelled, so nobody passes it in the
/// simulation (`vigil_contract::door::passable`).
fn patio_door_leaf() -> DoorLeaf {
    DoorLeaf { hinge: HingeEnd::Start, swings_into: vigil_contract::door::OUTSIDE.into(), thickness_m: DOOR_LEAF_T_M, closer: DoorCloser::Latched }
}

/// The bedroom's two windows on w-west, y [south, north], m (approved by the
/// engineering review 2026-11-15) [D]: 1.30 m tall, sill 0.80 m (`opening`),
/// side-hung, opening at least 30° (not modelled: the sash is the full
/// opening). The bedroom's window was on w-south, which faces the party core
/// between the rows; the Care Inspectorate's design guide §7.4 asks that
/// bedrooms "have windows that can be opened".
/// - `win-bedroom` north of the patio door's frame, 0.075 m south of the
///   bed's head end (y 2.275), over the dock (0.12 m high);
/// - `win-bedroom-2` from the nightstand's north end (y 3.775; the
///   nightstand, 0.60 m high, stands below the sill) to a 0.10 m return at
///   the north corner (the wall's face at y 4.66).
pub const WINDOW_Y_M: [f32; 2] = [1.55, 2.20];
pub const WINDOW_2_Y_M: [f32; 2] = [3.775, 4.56];
/// The floor lamp's centre, m: by the armchair's west side (x 1.45–1.75,
/// y 0.10–0.40), the engineering review's choice of 2026-11-15 between it and the
/// bedroom's south-east (docs/RESIDENTS.md "The patio door").
pub const LAMP_AT: [f32; 2] = [1.60, 0.25];

/// The patio door's frame on the bedroom's face, north jamb then south
/// (`PATIO_FRAME_BEYOND_M` × `PATIO_FRAME_PROJECTION_M`), in the
/// apartment's frame.
pub fn patio_frame() -> [vigil_nav::shape::Rect; 2] {
    let face = WALL_T / 2.0;
    let at = |y: f32| vigil_nav::shape::Rect { c: [face + PATIO_FRAME_PROJECTION_M / 2.0, y], yaw: 0.0, half: [PATIO_FRAME_PROJECTION_M / 2.0, PATIO_FRAME_BEYOND_M / 2.0] };
    [at(PATIO_Y_M[1] + PATIO_FRAME_BEYOND_M / 2.0), at(PATIO_Y_M[0] - PATIO_FRAME_BEYOND_M / 2.0)]
}

/// `layout`'s entry door (`ENTRY_DOOR_ID`, or `apt-N/door-entry` in the
/// wing's) with `closer`. Panics if it has no leafed entry door.
pub fn set_entry_closer(layout: &mut Layout, id: &str, closer: DoorCloser) {
    match layout.openings.iter_mut().find(|o| o.id == id).and_then(|o| o.leaf.as_mut()) {
        Some(leaf) => leaf.closer = closer,
        None => panic!("{}: no leafed entry door {id}", layout.name),
    }
}

/// `build()` for its resident: the entry door's closer by whether they use
/// a walking aid (`entry_closer`).
pub fn build_for(uses_walking_aid: bool) -> Apartment {
    let mut apt = build();
    set_entry_closer(&mut apt.layout, ENTRY_DOOR_ID, entry_closer(uses_walking_aid));
    apt
}

fn item(id: &str, kind: FurnitureKind, position: P2, yaw_rad: f32, size_m: [f32; 3]) -> Furniture {
    let movable = matches!(kind, FurnitureKind::Walker | FurnitureKind::Wheelchair);
    Furniture {
        id: id.into(),
        kind,
        position,
        yaw_rad,
        size_m,
        movable,
    }
}

/// A rectangular room; `r` is [x0, y0, x1, y1].
fn room(id: &str, name: &str, kind: RoomKind, r: [f32; 4], floor: FloorMaterial) -> Room {
    let [x0, y0, x1, y1] = r;
    Room {
        id: id.into(),
        name: name.into(),
        kind,
        polygon: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
        floor,
    }
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<P2> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

/// The robot's charging dock (vigil-hw `charge`): its back on the wall face
/// `charge::APARTMENT_DOCK_WALL_FACE` (the west wall's inner face, checked
/// against the wall by the contact test), its front (local -y) facing
/// `charge::APARTMENT_DOCK_OUTWARD_YAW`; as wide, deep and high as the dock's
/// blocks (`charge::dock_blocks`, which the scene asset is built from).
pub fn dock_item() -> Furniture {
    use vigil_hw::charge::{APARTMENT_DOCK_OUTWARD_YAW, APARTMENT_DOCK_WALL_FACE, DOCK_DEPTH_M, DOCK_HEIGHT_M, DOCK_WIDTH_M};
    let (out, half) = (APARTMENT_DOCK_OUTWARD_YAW, DOCK_DEPTH_M / 2.0);
    let centre = [APARTMENT_DOCK_WALL_FACE[0] + half * out.cos(), APARTMENT_DOCK_WALL_FACE[1] + half * out.sin()];
    let size = [DOCK_WIDTH_M, DOCK_DEPTH_M, DOCK_HEIGHT_M].map(|v| v as f32);
    item("dock", FurnitureKind::RobotDock, centre.map(|v| v as f32), (out + std::f64::consts::FRAC_PI_2) as f32, size)
}

/// The docking pose at a layout's dock (vigil-hw `charge::docking_pose_of`,
/// the product's rule): the dock's back is its wall face, its front (local -y)
/// the outward axis the robot backs on along.
pub fn docking_pose(dock: &Furniture) -> Pose2 {
    let [x, y, yaw] = vigil_hw::charge::docking_pose_of(dock);
    Pose2 { x, y, yaw: vigil_nav::geom::wrap(yaw) }
}

/// The en-suite's clear floor's south-west corner (N-07, placement B, chosen
/// 2026-11-14): north of the living room, so the room is x 4.5–7.12 × y
/// 2.2–4.72 on its walls' centre lines and the apartment 4.72 m deep.
pub const ENSUITE_CLEAR_SW: [f32; 2] = [4.5 + WALL_T / 2.0, 2.2 + WALL_T / 2.0];

/// The apartment's en-suite (`ensuite::ensuite` at `ENSUITE_CLEAR_SW`).
pub fn en_suite() -> ensuite::Ensuite {
    ensuite::ensuite(ENSUITE_CLEAR_SW)
}

/// The en-suite's floor, [x0, y0, x1, y1] (the `bathroom` room, `en_suite()`'s).
pub fn bathroom_rect() -> [f32; 4] {
    static RECT: std::sync::OnceLock<[f32; 4]> = std::sync::OnceLock::new();
    *RECT.get_or_init(|| en_suite().room)
}

pub fn build() -> Apartment {
    use std::f32::consts::{FRAC_PI_2, PI};
    let e = en_suite();
    // The en-suite's walls' lines: the bedroom's east wall (x 4.5), the
    // living room's north wall (y 2.2), its east wall (x 7.12, where the
    // wing's notch begins) and the apartment's north wall (y 4.72).
    let [_, living_y1, notch_x0, north] = e.room;
    let rooms = vec![
        room(
            "bedroom",
            "Bedroom",
            RoomKind::Bedroom,
            [0.0, 0.0, 4.5, north],
            FloorMaterial::Oak,
        ),
        room("bathroom", "Bathroom", RoomKind::Bathroom, e.room, FloorMaterial::Tile),
        room(
            "living",
            "Living room",
            RoomKind::Living,
            [4.5, 0.0, 8.5, living_y1],
            FloorMaterial::Oak,
        ),
    ];
    // Functions in the wing: w-south and w-north are party walls (or face a
    // communal room), w-east, w-living-north and the en-suite's east wall
    // face the corridor and its recess by the entry, w-west the outside.
    use WallFunction::{Envelope, FireSeparating, SuiteInternal};
    let mut walls = vec![
        wall("w-south", [0.0, 0.0], [8.5, 0.0], FireSeparating),
        wall("w-east", [8.5, 0.0], [8.5, living_y1], FireSeparating),
        wall("w-living-north", [8.5, living_y1], [notch_x0, living_y1], FireSeparating),
        wall("w-north", [notch_x0, north], [0.0, north], FireSeparating),
        wall("w-west", [0.0, north], [0.0, 0.0], Envelope),
        wall("w-bed-east", [4.5, 0.0], [4.5, north], SuiteInternal),
    ];
    walls.extend(e.walls.iter().cloned());
    // The wall closing the corridor-side notch, the corner no room takes
    // (x 7.12–8.5, y 2.2–4.72), along the apartment's north line. It is the
    // apartment's own (the wing placed it until CAREHOME's (c)), so the
    // apartment's layout placed in the wing is its floor plan (ledger N-32,
    // R1). The wing's layout keeps it where it always stood, after every
    // apartment's other walls (vigil-wing layout.rs `closing_walls`), so each
    // floor plan has it last, as here.
    walls.push(wall(NOTCH_WALL_ID, [notch_x0, north], [8.5, north], FireSeparating));
    // Along w-west (from the north wall south to y 0), the offset of y.
    let along_west = |y: f32| north - y;
    let openings = vec![
        // Inside the suite and without a leaf [D]: a door inside one suite
        // separates no fire compartment.
        opening("door-living", "w-bed-east", OpeningKind::Door, 0.5, 0.9),
        e.door.clone(),
        Opening { leaf: Some(entry_door_leaf(entry_closer(false))), ..opening(ENTRY_DOOR_ID, "w-east", OpeningKind::Door, 0.6, ENTRY_DOOR_W_M) },
        Opening {
            leaf: Some(patio_door_leaf()),
            ..opening(PATIO_DOOR_ID, "w-west", OpeningKind::Door, along_west(PATIO_Y_M[1]), PATIO_Y_M[1] - PATIO_Y_M[0])
        },
        opening("win-bedroom", "w-west", OpeningKind::Window, along_west(WINDOW_Y_M[1]), WINDOW_Y_M[1] - WINDOW_Y_M[0]),
        opening("win-bedroom-2", "w-west", OpeningKind::Window, along_west(WINDOW_2_Y_M[1]), WINDOW_2_Y_M[1] - WINDOW_2_Y_M[0]),
        // It faces the party core (ledger N-14: the living room has no envelope wall).
        opening("win-living", "w-south", OpeningKind::Window, 6.2, 1.6),
    ];
    // Placement [D], checked by the reachability tests below and by vigil-day's
    // route check: the bedroom-living door (x = 4.5, y 0.5-1.4), the bathroom
    // door (x = 4.5, `ensuite::DOOR_FROM_SOUTH_M` along its room's west wall)
    // and the entry door (x = 8.5, y 0.6-1.6) keep clear approaches for a
    // person with a walker and for the robot.
    let mut furniture = vec![
        // Bedroom.
        item(
            "bed",
            FurnitureKind::Bed,
            [1.15, 2.75],
            0.0,
            [2.05, 0.95, 0.55],
        ),
        // Fronts are at local -y (Furniture::seat_facing_rad): the nightstand
        // faces east, toward the bed's foot, beside its head (yaw pi/2; at 0
        // its drawer faced the bed's long side 0.125 m away), and the dock
        // faces east into the room with its back flush on the west wall's
        // inner face (`dock_item`; at x 0.12 its housing was 0.02 m into the wall).
        // Items against a wall stand flush on its face (#139): the wardrobe
        // on the north wall's, the sofa, the table and the dining chair on
        // the living room's north wall's (y 2.14; before #139 the wardrobe,
        // the sink and the sofa stood 0.055, 0.05 and 0.04 m into theirs).
        item(
            "nightstand",
            FurnitureKind::Nightstand,
            [0.32, 3.55],
            FRAC_PI_2,
            [0.45, 0.4, 0.6],
        ),
        dock_item(),
        // Reading chair by the window, facing into the room (north). Seats face
        // local -y (Furniture::seat_facing_rad), so yaw pi faces +y.
        item(
            "armchair",
            FurnitureKind::Armchair,
            [2.2, 0.55],
            PI,
            [0.8, 0.8, 0.95],
        ),
        // West of the bathroom door's leaf: hinged on the door's north jamb
        // and opened 90° outward, it lies along that jamb's line to x 3.59 [D].
        item(
            "wardrobe",
            FurnitureKind::Wardrobe,
            [3.0, north - WALL_T / 2.0 - 0.275],
            0.0,
            [1.0, 0.55, 2.0],
        ),
        // By the armchair's west side (engineering review, 2026-11-15; docs/RESIDENTS.md
        // "The patio door", the lamp's table): at (0.35, 0.35) it narrowed the
        // way out through the patio door to 0.78 m.
        item(
            "lamp",
            FurnitureKind::FloorLamp,
            LAMP_AT,
            0.0,
            [0.3, 0.3, 1.6],
        ),
        item(
            "plant",
            FurnitureKind::Plant,
            [4.2, 0.3],
            0.0,
            [0.35, 0.35, 1.1],
        ),
        item(
            "walker",
            FurnitureKind::Walker,
            WALKER_PARKING,
            crate::world::AID_PARKED_YAW,
            [0.6, 0.55, 0.85],
        ),
        // Living room: the sofa against the en-suite's wall facing south (yaw
        // 0), the table west of the entry door and the dining chair facing it
        // from the west, between it and the sofa, north of the entry door's
        // jamb (y 1.6); the plant stands in the corner [D]. B31c2
        // (engineering review, 2026-11-18) moved the sofa from x 5.8 to 5.455 (and
        // the table and the chair, then east of it facing west, from 7.22 and
        // 7.85 to 6.86 and 7.49), so that the entry door's leaf, a free-swing
        // door that must close on the fire alarm, sweeps clear of every seat's
        // standing spot and of the walker let go there (vigil-wing
        // `every_seat_spot_and_its_walker_clear_every_door_leaf`). DINING-2
        // (engineering review, 2026-11-19) turned the dining set: with the chair east
        // of the table, no pose beside it held the walker in front clear of
        // both the table and the entry leaf's sweep (B31d's walker-aware
        // walks), and with the sofa where it is the chair's front could not
        // keep 1.00 m clear any further west. West of the table, the walker
        // held in front of a walker user standing on the chair's south side,
        // 0.05 m back, clears the sofa and the table and is far from every
        // leaf. The table's corner is 1.10 m from the entry door's south jamb,
        // as before B31c2: the way from the bedroom door to the entry door is
        // 1.09 m clear, between the entry door's wall and the table, and
        // between the bedroom's east wall and the sofa (ADM vol 1 M4(3)
        // 3.24(a), 1.05 m); the dining chair's front is 1.26 m clear, to the
        // plant (3.35(e)'s 1.00 m).
        item(
            "sofa",
            FurnitureKind::Sofa,
            [5.455, living_y1 - WALL_T / 2.0 - 0.4],
            0.0,
            [1.6, 0.8, 0.85],
        ),
        item(
            "table",
            FurnitureKind::Table,
            [7.23, living_y1 - WALL_T / 2.0 - 0.4],
            0.0,
            [0.8, 0.8, 0.75],
        ),
        item(
            "dining-chair",
            FurnitureKind::DiningChair,
            [6.6, living_y1 - WALL_T / 2.0 - 0.225],
            FRAC_PI_2,
            [0.45, 0.45, 0.9],
        ),
        item(
            "plant-living",
            FurnitureKind::Plant,
            [8.26, 1.95],
            0.0,
            [0.35, 0.35, 1.0],
        ),
    ];
    // The en-suite's WC and basin (`ensuite`).
    furniture.extend(e.furniture.iter().cloned());
    let zones = vec![
        Zone {
            id: "bed-exit".into(),
            kind: ZoneKind::BedExit,
            polygon: rect(0.4, 1.85, 2.1, 2.275),
        },
        e.zone.clone(),
    ];
    let mut layout = Layout {
        name: "Care apartment A".into(),
        ceiling_height_m: CEILING_M,
        rooms,
        walls,
        openings,
        furniture,
        zones,
    };
    // An exit zone for every door out of the apartment, from its doors by
    // the product's rule (vigil_perception::exit_zones), none by hand.
    let exits = vigil_perception::exit_zones(&layout).unwrap_or_else(|e| panic!("the apartment's exits: {e}"));
    layout.zones.extend(exits);
    let places = places_of(&layout);
    let map = rasterise(&layout);
    Apartment {
        layout,
        places,
        map,
    }
}

/// `layout` built to a ceiling `h` m high, for the real-video plan's
/// installation spread (docs/results/perception_realvideo_preregistration.md
/// RV-A: "The room's walls are built to H"): the ceiling at `h`, and every
/// wall, each built floor to ceiling (`WallFunction::wall`), to `h`.
/// Openings, furniture, rooms and zones stay as they are. `CEILING_M` gives
/// `build`'s layout back unchanged.
///
/// Refused, naming each reason, if a wall is not floor to ceiling, or an
/// opening's head or an item's top is above `h`: that room would not be this
/// apartment at another height, and RV-A's fallback "is not to fake the
/// height".
pub fn with_ceiling(layout: &Layout, h: f32) -> Result<Layout, String> {
    let mut faults = Vec::new();
    if !(h.is_finite() && h > 0.0) {
        faults.push(format!("{h} m is not a height"));
    }
    for w in layout.walls.iter().filter(|w| w.height_m != layout.ceiling_height_m) {
        faults.push(format!("wall {} is {} m high, not floor to ceiling ({} m)", w.id, w.height_m, layout.ceiling_height_m));
    }
    for o in layout.openings.iter().filter(|o| o.sill_m + o.height_m > h) {
        faults.push(format!("opening {}'s head is at {} m", o.id, o.sill_m + o.height_m));
    }
    for f in layout.furniture.iter().filter(|f| f.size_m[2] > h) {
        faults.push(format!("item {} is {} m high", f.id, f.size_m[2]));
    }
    if !faults.is_empty() {
        return Err(format!("{} cannot be built to a {h} m ceiling: {}", layout.name, faults.join("; ")));
    }
    let mut built = layout.clone();
    built.ceiling_height_m = h;
    for w in &mut built.walls {
        w.height_m = h;
    }
    Ok(built)
}

/// The named places of `layout`: the robot's docking pose follows from its
/// dock (`docking_pose`: backed on, facing the room); the bathroom's from its
/// toilet and basin (the walk ends `SEAT_FRONT_M` in front of the toilet;
/// seated, the pelvis is over its seat ring; at the basin, `BASIN_STAND_M` in
/// front of its front edge, facing it); the corridor entry's is its door's
/// `ExitPlace::inside`; the others are the bedroom's and the living room's
/// [D], the same for every placement of the en-suite.
fn places_of(layout: &Layout) -> Places {
    use std::f32::consts::PI;
    let item_named = |id: &str| layout.furniture.iter().find(|f| f.id == id).unwrap_or_else(|| panic!("the layout has no {id}"));
    let along = |f: &Furniture, d: f32, a: f32| [f.position[0] + d * a.cos(), f.position[1] + d * a.sin()];
    let toilet = item_named("toilet");
    let toilet_facing = toilet.seat_facing_rad();
    let sink = item_named("sink");
    let sink_facing = sink.seat_facing_rad();
    let entry = exit_places(layout)
        .into_iter()
        .find(|e| e.door_id == ENTRY_DOOR_ID)
        .unwrap_or_else(|| panic!("{}: no door out named {ENTRY_DOOR_ID}, the corridor entry", layout.name));
    Places {
        robot_dock: docking_pose(item_named("dock")),
        in_bed: [1.15, 2.75],
        sitting_in_bed: [0.95, 2.75],
        bed_edge: [1.3, 2.38],
        standing_at_bed: [1.3, 1.95],
        bathroom_inside: along(toilet, SEAT_FRONT_M, toilet_facing),
        toilet_seat: along(toilet, TOILET_PELVIS_FORWARD_M, toilet_facing),
        toilet_yaw: toilet_facing,
        basin_front: along(sink, sink.size_m[1] / 2.0 + BASIN_STAND_M, sink_facing),
        basin_yaw: vigil_nav::geom::wrap(sink_facing + PI),
        entry_door: entry.inside,
        walker_start: WALKER_PARKING,
        aid_bedside: [1.85, 1.9],
        robot_wait: [3.6, 1.2],
        mattress_m: 0.55,
    }
}

/// The WC model, m: 0.40 wide, 0.65 deep (front at its local -y), 0.80 to
/// the cistern's top [D: tools/scene/sources.json `toilet`].
pub const TOILET_SIZE_M: [f32; 3] = [0.4, 0.65, 0.8];
/// The basin, m: 0.55 wide, 0.42 deep [D], its rim at `BASIN_RIM_M`.
pub const BASIN_SIZE_M: [f32; 3] = [0.55, 0.42, BASIN_RIM_M];

/// The accessible en-suite of ledger N-07: ADM vol 2 (2015 incorporating
/// 2020 and 2024 amendments) Diagram 24, "shower room incorporating corner
/// WC", the same handing, in every apartment [D: a design choice. It meets
/// ADM 5.18(r) and the Care Inspectorate's rule for every en-suite, "Ensuites
/// must have a wet-floor shower, wash-hand basin and toilet" (Care Homes for
/// Adults: The Design Guide, © 2025, §5.4, p. 25); ADM asks it of one
/// bedroom in 20, 4.24(g) and (m)]. The research table's rows (R1–R20) are
/// in docs/RESIDENTS.md, "The en-suite (N-07)".
///
/// `ensuite` builds it at any south-west corner of its clear floor, so the
/// two placements under decision (`EnsuiteOption`) are one room. `build()`
/// keeps today's bathroom until the engineering review chooses one.
pub mod ensuite {
    use super::{bath_door_leaf, item, opening, BASIN_SIZE_M, BATH_DOOR_ID, TOILET_SIZE_M, WALL_T};
    use std::f32::consts::{FRAC_PI_2, PI};
    use vigil_contract::*;

    /// The clear floor inside the walls' faces, m: [along x, along y] =
    /// 2500 × 2400 mm, ADM 5.18(r) p. 57, "the minimum overall dimensions
    /// of, and the arrangement of fittings within, an individual
    /// self-contained shower area incorporating a corner WC … comply with
    /// Diagram 24" (its labels "2400mm", "2500mm"; R3). The door is in the
    /// 2400 mm wall, here the west wall (the bedroom's w-bed-east).
    pub const CLEAR_M: [f32; 2] = [2.50, 2.40];
    /// The WC's centre line from the wall beside it, m: Diagram 18 "500mm"
    /// (Diagram 24: "The arrangement of corner WC and ancillary fittings is as
    /// Diagram 18"); Scottish Technical Handbook (non-domestic) Fig 3.36
    /// "500" (R7). That wall is the basin duct's face.
    pub const WC_CENTRE_FROM_SIDE_M: f32 = 0.50;
    /// The WC's front from the wall behind it, m: Diagram 18 "750mm";
    /// Scottish Fig 3.36 "750" (R9).
    pub const WC_FRONT_FROM_BACK_M: f32 = 0.75;
    /// The boxed cistern duct the WC stands against, m: the 0.65 m-deep model
    /// stands in front of it so that its front is `WC_FRONT_FROM_BACK_M`
    /// from the wall behind [D].
    pub const CISTERN_DUCT_M: f32 = WC_FRONT_FROM_BACK_M - TOILET_SIZE_M[1];
    /// The duct along the side wall beside the WC, m: Diagram 24's note,
    /// "The larger basin is set back 200mm to maintain the correct
    /// relationship of its leading edge with the WC" (R11; the drawing shows
    /// about 120 mm, the note governs [D]). The basin stands in the recess
    /// beyond it; the WC's side rail is on its face.
    pub const BASIN_DUCT_M: f32 = 0.20;
    /// How far the basin's near edge lies beyond the WC's front, m: Diagrams
    /// 18 and 24 "140–160mm", the middle (R11), so a person seated on the WC
    /// can wash and dry their hands (5.8).
    pub const BASIN_BEYOND_WC_M: f32 = 0.15;
    /// The transfer space beside the WC, from its centre line to the
    /// opposite wall, at least, m: Diagram 18 "1000mm min."; 5.8 p. 49: "It
    /// is important that the transfer space alongside the WC is kept clear to
    /// the back wall" (R8).
    pub const WC_TRANSFER_M: f32 = 1.0;
    /// The turning space, m: 1500 × 1500 mm, Diagrams 18, 23 and 24;
    /// Scottish 3.12.7, "…clear of any obstruction, including a door swing,
    /// other than a wall-mounted wash hand basin which may project not more
    /// than 300 mm into this space" (R10).
    pub const TURNING_M: f32 = 1.5;
    /// The shower Diagram 24 draws, m: level access, the room's floor laid
    /// to fall to a floor drain in the corner ("Fall of floor", "Floor
    /// drain"; 5.18(o): "the floor of the shower and shower area is slip
    /// resistant and self-draining"), behind a curtain that "encloses the
    /// seat and the rails when they are in a horizontal position" (5.18(m)).
    /// [D: scaled from ADM Diagram 24, which gives these no dimension: its
    /// curtain's track runs 1196 mm along the seat's wall from the drain's
    /// corner, then turns and runs back to the flanking wall 990 mm out
    /// from the seat's wall; rounded to 1.2 m along it and 1.0 m out.] It
    /// replaced the Scottish 3.12.10 1.2 × 1.2 m drainage area (decision 6,
    /// changed 2026-11-14: one standard throughout, Diagram 24's), which
    /// overlapped the turning space by 0.2 m.
    pub const SHOWER_ALONG_WALL_M: f32 = 1.2;
    pub const SHOWER_OUT_M: f32 = 1.0;
    /// The floor drain's centre from the seat's wall and from the flanking
    /// wall, m [D: scaled from ADM Diagram 24, 80 and 86 mm].
    pub const DRAIN_FROM_WALLS_M: [f32; 2] = [0.08, 0.09];
    /// The folding shower seat, m: its centre this far from the flanking
    /// wall, projecting this far, at this height (Diagrams 23 and 24;
    /// Scottish 3.12.10, "a folding shower seat positioned 500 mm from a
    /// flanking wall…"; R16).
    pub const SHOWER_SEAT_FROM_WALL_M: f32 = 0.50;
    pub const SHOWER_SEAT_PROJECTION_M: f32 = 0.65;
    pub const SHOWER_SEAT_HEIGHT_M: f32 = 0.48;
    /// The shower's transfer space beside the seat, m: Scottish Fig 3.38
    /// "700 min transfer space" (R17), outside the curtain along the seat's
    /// wall [D].
    pub const SHOWER_TRANSFER_M: f32 = 0.70;
    /// The WC's rails (Diagram 18; 5.10(j), 5.10(r); R18), m: the drop-down
    /// rail 320 mm from the centre line on the transfer side, the vertical
    /// rail 150 mm farther, both on the wall behind it; the 600 mm side rail
    /// on the side wall from 250 mm off the back wall. The shower seat's
    /// drop-down rail 300 mm from its centre (Diagram 24; R16). Heights:
    /// 680 mm for the horizontal rails (Diagram 20; R12); the read sources
    /// give none for the vertical rail.
    pub const WC_DROP_DOWN_RAIL_M: f32 = 0.32;
    pub const WC_VERTICAL_RAIL_BEYOND_M: f32 = 0.15;
    pub const WC_SIDE_RAIL_M: [f32; 2] = [0.25, 0.85];
    pub const SHOWER_DROP_DOWN_RAIL_M: f32 = 0.30;
    pub const RAIL_HEIGHT_M: f32 = 0.68;
    /// The door's south jamb from the clear floor's south face, m [D: scaled
    /// from Diagram 24, the door at the turning space and the WC's rails
    /// (0.32 and 0.47 m north of its centre line) on solid wall south of it].
    pub const DOOR_FROM_SOUTH_M: f32 = 1.36;
    /// The door's effective clear width, m [D: 0.85]: ADM vol 2 Table 2's
    /// measure (p. 25: "measured … from the outside of the door stop on the
    /// door closing side to any obstruction on the hinge side…"; at least
    /// 800 mm straight-on; R13). The layout's opening is this clear width:
    /// the frame, stops and leaf lie outside it. It opens outward (5.21(e),
    /// "doors are preferably outward opening and are fitted with a
    /// horizontal closing bar fixed to the inside face"; R14), hinged on its
    /// north jamb (Diagram 24's handing): the door's leaf (`bath_door_leaf`).
    pub const DOOR_WIDTH_M: f32 = 0.85;

    /// A floor area, apartment frame: [x0, y0, x1, y1], m.
    pub type Area = [f32; 4];

    /// A grab rail: from `a` to `b` on a wall face (a vertical or
    /// drop-down rail's fixing: `a` = `b`), its height where sourced.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Rail {
        pub id: &'static str,
        pub a: [f32; 2],
        pub b: [f32; 2],
        pub height_m: Option<f32>,
    }

    /// The folding shower seat: the middle of its back on the wall face, the
    /// way a seated person faces, how far it projects and its height.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct ShowerSeat {
        pub centre: [f32; 2],
        pub facing_rad: f32,
        pub projection_m: f32,
        pub height_m: f32,
    }

    /// The fittings the layout's furniture items do not hold. vigil-contract
    /// has no shower or rail kind, and one would need a model in every
    /// renderer, the scene catalogue and the website, so they are data here
    /// and none is an obstacle: the shower is level floor and its seat folds
    /// up [D] (down, it projects `SHOWER_SEAT_PROJECTION_M`).
    #[derive(Clone, Debug, PartialEq)]
    pub struct Fittings {
        /// The clear floor inside the walls' faces.
        pub clear: Area,
        /// The turning space inside the door (R10).
        pub turning: Area,
        /// Beside the WC on its flush side, clear to the back wall (R8).
        pub wc_transfer: Area,
        /// The curtained shower (`SHOWER_ALONG_WALL_M` × `SHOWER_OUT_M`) in
        /// the corner opposite the WC, its curtain's track along its two open
        /// sides (from the seat's wall to the corner, then to the flanking
        /// wall), and its floor drain.
        pub shower: Area,
        pub curtain: [[f32; 2]; 3],
        pub floor_drain: [f32; 2],
        pub shower_seat: ShowerSeat,
        pub shower_transfer: Area,
        pub rails: Vec<Rail>,
        /// The WC's flush is on its transfer side (R18: 5.10(j)), north.
        pub flush_toward: [f32; 2],
    }

    /// The en-suite at one placement: its own walls (south, east and the two
    /// ducts; the west is the bedroom's w-bed-east and the north the
    /// apartment's), its door on w-bed-east, the WC and the basin, the
    /// bath-door zone and the fittings.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Ensuite {
        /// Its walls' centre lines, [x0, y0, x1, y1].
        pub room: Area,
        pub walls: Vec<Wall>,
        pub door: Opening,
        pub furniture: Vec<Furniture>,
        pub zone: Zone,
        pub fittings: Fittings,
    }

    /// The en-suite whose clear floor's south-west corner is `sw`, on the
    /// bedroom's east wall w-bed-east (x = `sw[0]` - its half thickness,
    /// running north from y 0).
    pub fn ensuite(sw: [f32; 2]) -> Ensuite {
        let h = WALL_T / 2.0;
        let clear = [sw[0], sw[1], sw[0] + CLEAR_M[0], sw[1] + CLEAR_M[1]];
        let room = [clear[0] - h, clear[1] - h, clear[2] + h, clear[3] + h];
        // The basin duct along the south wall, from the WC's back wall to the basin.
        let duct_face = clear[1] + BASIN_DUCT_M;
        let wc_y = duct_face + WC_CENTRE_FROM_SIDE_M;
        let wc_front = clear[0] + WC_FRONT_FROM_BACK_M;
        let wc_x = wc_front - TOILET_SIZE_M[1] / 2.0;
        let wc_side = wc_y + TOILET_SIZE_M[0] / 2.0;
        let basin_x0 = wc_front + BASIN_BEYOND_WC_M;
        // Its south wall is the living room's, inside the suite; its east
        // wall faces the corridor's recess by the entry.
        use super::WallFunction::{FireSeparating, SuiteInternal};
        let walls = vec![
            SuiteInternal.wall("w-bath-south", [room[0], room[1]], [room[2], room[1]], WALL_T),
            FireSeparating.wall("w-bath-east", [room[2], room[1]], [room[2], room[3]], WALL_T),
            // Boxed ducts, full height [D]: the basin's recess and the
            // cistern's, boarded both faces as the stud partitions (a real
            // boxed duct is often boarded on its room face only).
            SuiteInternal.wall("w-bath-duct", [clear[0], clear[1] + BASIN_DUCT_M / 2.0], [basin_x0, clear[1] + BASIN_DUCT_M / 2.0], BASIN_DUCT_M),
            SuiteInternal.wall("w-bath-cistern", [clear[0] + CISTERN_DUCT_M / 2.0, duct_face], [clear[0] + CISTERN_DUCT_M / 2.0, wc_side], CISTERN_DUCT_M),
        ];
        let door_y = clear[1] + DOOR_FROM_SOUTH_M;
        // Its leaf hangs on the north jamb and opens out into the bedroom.
        let door = Opening { leaf: Some(bath_door_leaf()), ..opening(BATH_DOOR_ID, "w-bed-east", OpeningKind::Door, door_y, DOOR_WIDTH_M) };
        // The WC faces east (its front is local -y, so yaw pi/2), its back on
        // the cistern duct; the basin faces north in its recess.
        let furniture = vec![
            item("toilet", FurnitureKind::Toilet, [wc_x, wc_y], FRAC_PI_2, TOILET_SIZE_M),
            item("sink", FurnitureKind::Sink, [basin_x0 + BASIN_SIZE_M[0] / 2.0, clear[1] + BASIN_SIZE_M[1] / 2.0], PI, BASIN_SIZE_M),
        ];
        // The bathroom door's care zone: 0.4 m either side of the wall's centre line.
        let zone = Zone {
            id: "bath-door".into(),
            kind: ZoneKind::BathroomDoor,
            polygon: super::rect(room[0] - 0.4, door_y, room[0] + 0.4, door_y + DOOR_WIDTH_M),
        };
        let shower = [clear[2] - SHOWER_OUT_M, clear[3] - SHOWER_ALONG_WALL_M, clear[2], clear[3]];
        let seat_y = clear[3] - SHOWER_SEAT_FROM_WALL_M;
        let fittings = Fittings {
            clear,
            turning: [clear[0], wc_side, clear[0] + TURNING_M, wc_side + TURNING_M],
            wc_transfer: [clear[0], wc_side, wc_front, clear[3]],
            shower,
            curtain: [[clear[2], shower[1]], [shower[0], shower[1]], [shower[0], clear[3]]],
            floor_drain: [clear[2] - DRAIN_FROM_WALLS_M[0], clear[3] - DRAIN_FROM_WALLS_M[1]],
            shower_seat: ShowerSeat { centre: [clear[2], seat_y], facing_rad: PI, projection_m: SHOWER_SEAT_PROJECTION_M, height_m: SHOWER_SEAT_HEIGHT_M },
            shower_transfer: [clear[2] - SHOWER_TRANSFER_M, shower[1] - SHOWER_TRANSFER_M, clear[2], shower[1]],
            rails: vec![
                Rail { id: "wc-side", a: [clear[0] + WC_SIDE_RAIL_M[0], duct_face], b: [clear[0] + WC_SIDE_RAIL_M[1], duct_face], height_m: Some(RAIL_HEIGHT_M) },
                Rail { id: "wc-drop-down", a: [clear[0], wc_y + WC_DROP_DOWN_RAIL_M], b: [clear[0], wc_y + WC_DROP_DOWN_RAIL_M], height_m: Some(RAIL_HEIGHT_M) },
                Rail { id: "wc-vertical", a: [clear[0], wc_y + WC_DROP_DOWN_RAIL_M + WC_VERTICAL_RAIL_BEYOND_M], b: [clear[0], wc_y + WC_DROP_DOWN_RAIL_M + WC_VERTICAL_RAIL_BEYOND_M], height_m: None },
                Rail { id: "shower-drop-down", a: [clear[2], seat_y - SHOWER_DROP_DOWN_RAIL_M], b: [clear[2], seat_y - SHOWER_DROP_DOWN_RAIL_M], height_m: Some(RAIL_HEIGHT_M) },
            ],
            flush_toward: [0.0, 1.0],
        };
        Ensuite { room, walls, door, furniture, zone, fittings }
    }
}

/// The placements N-07 decided between, kept as test code for the record
/// (docs/RESIDENTS.md, "The en-suite (N-07)"): B is `build()`; A1, rejected
/// 2026-11-14, is B before the fire doors and C1 (`b_before_c1`) with the
/// en-suite moved into the living room's north-west and the apartment back
/// to 4.0 m.
#[cfg(any(test, feature = "n07-record"))]
pub mod n07 {
    use super::*;

    /// B as N-07 chose it and N-13 measured it, before the fire doors and
    /// the patio door (N-13's C1, the engineering review's choice of 2026-11-15):
    /// `build()` without the patio door, the second bedroom window or the
    /// entry door's leaf, with the bedroom's window back on w-south (1.4 m,
    /// 1.2 m along it) and the floor lamp back by the patio door's place
    /// (0.35, 0.35). Its exit zones are its own doors' by the product's rule
    /// (`vigil_perception::exit_zones`), as `build()`'s are: the entry's
    /// alone. The record those measurements compare with; test code only.
    pub fn b_before_c1() -> Apartment {
        let mut layout = build().layout;
        // The record layouts predate the notch wall's move into the apartment
        // (CAREHOME's (c)): the wing closes their notch itself (vigil-wing
        // layout.rs `closing_walls`), as it did when they were recorded.
        layout.walls.retain(|w| w.id != NOTCH_WALL_ID);
        layout.openings.retain(|o| o.id != PATIO_DOOR_ID && o.id != "win-bedroom-2");
        for o in layout.openings.iter_mut() {
            match o.id.as_str() {
                ENTRY_DOOR_ID => o.leaf = None,
                "win-bedroom" => *o = opening("win-bedroom", "w-south", OpeningKind::Window, 1.2, 1.4),
                _ => {}
            }
        }
        // build()'s exit zones replaced by the rule's on this layout's own doors.
        let exits = vigil_perception::exit_zones(&layout).unwrap_or_else(|e| panic!("B before C1's exits: {e}"));
        layout.zones.retain(|z| z.kind != ZoneKind::ApartmentExit);
        layout.zones.extend(exits);
        layout.furniture.iter_mut().find(|f| f.id == "lamp").expect("the lamp").position = [0.35, 0.35];
        let places = places_of(&layout);
        let map = rasterise(&layout);
        Apartment { layout, places, map }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum EnsuiteOption {
        /// A1: the en-suite at x 4.5–7.12 × y 1.48–4.0 (walls' centre lines),
        /// taking x 4.5–7.12 × y 1.48–2.2 of the living room. With no sofa: it
        /// fits nowhere with its 0.6 m front free and the entry door clear.
        /// The table stands in the corner by the entry door on the en-suite's
        /// east and the north wall, the dining chair east of it facing it,
        /// north of the entry door's jamb, and the plant in the south-east
        /// corner [D].
        A1NoSofa,
        /// A1 with a 1.6 × 0.74 m sofa against the en-suite's south wall,
        /// facing south, its front strip ending at the south wall (rejected
        /// by the engineering review; measured for comparison) [D].
        A1ShallowSofa,
        /// B, chosen: `build()`.
        B,
    }

    impl EnsuiteOption {
        pub const ALL: [EnsuiteOption; 3] = [EnsuiteOption::A1NoSofa, EnsuiteOption::A1ShallowSofa, EnsuiteOption::B];

        /// The en-suite's clear floor's south-west corner.
        pub fn clear_sw(self) -> [f32; 2] {
            match self {
                EnsuiteOption::A1NoSofa | EnsuiteOption::A1ShallowSofa => [4.5 + WALL_T / 2.0, 1.48 + WALL_T / 2.0],
                EnsuiteOption::B => ENSUITE_CLEAR_SW,
            }
        }
    }

    /// The apartment as it was before N-07 (the merged line's `build()`,
    /// tree 8f0b44e1, but for the WC seat and basin rim heights): the
    /// baseline the N-07 and N-12 measurements compare with. Test code only.
    /// Its furniture is pinned where it stood then, the sofa included: the
    /// sofa at (5.8, 1.74) records the layout before N-07 and is not a live
    /// position (B31c2 moved `build()`'s sofa to x 5.455).
    pub fn pre_n07() -> Apartment {
        use std::f32::consts::FRAC_PI_2;
        let mut layout = b_before_c1().layout;
        let built: Vec<String> = en_suite().walls.iter().map(|w| w.id.clone()).collect();
        layout.walls.retain(|w| !built.contains(&w.id));
        let (bath, north) = ([4.5, 2.2, 6.7, 4.0], 4.0);
        layout.walls.push(wall("w-bath-south", [bath[0], bath[1]], [bath[2], bath[1]], WallFunction::SuiteInternal));
        layout.walls.push(wall("w-bath-east", [bath[2], bath[1]], [bath[2], north], WallFunction::FireSeparating));
        for w in layout.walls.iter_mut() {
            match w.id.as_str() {
                "w-living-north" => w.b = [bath[2], bath[1]],
                "w-north" => (w.a, w.b) = ([bath[2], north], [0.0, north]),
                "w-west" => w.a = [0.0, north],
                "w-bed-east" => w.b = [4.5, north],
                _ => {}
            }
        }
        for r in layout.rooms.iter_mut() {
            match r.id.as_str() {
                "bedroom" => r.polygon = rect(0.0, 0.0, 4.5, north),
                "bathroom" => r.polygon = rect(bath[0], bath[1], bath[2], bath[3]),
                _ => {}
            }
        }
        let (door_y, door_w) = (2.6, 0.85);
        for o in layout.openings.iter_mut().filter(|o| o.id == "door-bath") {
            o.offset_m = door_y;
            o.width_m = door_w;
        }
        for z in layout.zones.iter_mut().filter(|z| z.id == "bath-door") {
            z.polygon = rect(4.1, door_y, 4.9, door_y + door_w);
        }
        let set = |l: &mut Layout, id: &str, at: [f32; 2], yaw: f32| {
            let f = l.furniture.iter_mut().find(|f| f.id == id).unwrap_or_else(|| panic!("no {id}"));
            f.position = at;
            f.yaw_rad = yaw;
        };
        set(&mut layout, "toilet", [6.30, 3.55], -FRAC_PI_2);
        set(&mut layout, "sink", [5.2, 3.73], 0.0);
        set(&mut layout, "wardrobe", [3.3, 3.665], 0.0);
        set(&mut layout, "sofa", [5.8, bath[1] - WALL_T / 2.0 - 0.4], 0.0);
        set(&mut layout, "table", [7.6, 1.6], 0.0);
        set(&mut layout, "dining-chair", [6.95, 1.6], FRAC_PI_2);
        set(&mut layout, "plant-living", [8.25, 1.95], 0.0);
        let places = places_of(&layout);
        let map = rasterise(&layout);
        Apartment { layout, places, map }
    }

    /// The apartment with the en-suite at `option`.
    pub fn build_option(option: EnsuiteOption) -> Apartment {
        use std::f32::consts::FRAC_PI_2;
        if option == EnsuiteOption::B {
            return build();
        }
        let e = ensuite::ensuite(option.clear_sw());
        let [_, ey0, ex1, north] = e.room;
        let mut layout = b_before_c1().layout;
        let by_id = |l: &Layout, id: &str| -> usize { l.walls.iter().position(|w| w.id == id).unwrap_or_else(|| panic!("no wall {id}")) };
        let built: Vec<String> = en_suite().walls.iter().map(|w| w.id.clone()).collect();
        layout.walls.retain(|w| !built.contains(&w.id));
        layout.walls.extend(e.walls.iter().cloned());
        let i = by_id(&layout, "w-living-north");
        layout.walls[i].b = [ex1, 2.2];
        let i = by_id(&layout, "w-north");
        layout.walls[i].a = [ex1, north];
        layout.walls[i].b = [0.0, north];
        let i = by_id(&layout, "w-west");
        layout.walls[i].a = [0.0, north];
        let i = by_id(&layout, "w-bed-east");
        layout.walls[i].b = [4.5, north];
        for r in layout.rooms.iter_mut() {
            match r.id.as_str() {
                "bedroom" => r.polygon = rect(0.0, 0.0, 4.5, north),
                "bathroom" => r.polygon = rect(e.room[0], ey0, ex1, north),
                // A1 takes the living room's north-west: an L remains.
                "living" => r.polygon = vec![[4.5, 0.0], [8.5, 0.0], [8.5, 2.2], [ex1, 2.2], [ex1, ey0], [4.5, ey0]],
                _ => {}
            }
        }
        let door = layout.openings.iter_mut().find(|o| o.id == "door-bath").expect("the bathroom door");
        *door = e.door.clone();
        for z in layout.zones.iter_mut().filter(|z| z.id == "bath-door") {
            *z = e.zone.clone();
        }
        layout.furniture.retain(|f| !matches!(f.id.as_str(), "toilet" | "sink"));
        layout.furniture.extend(e.furniture.iter().cloned());
        let set = |l: &mut Layout, id: &str, at: [f32; 2], yaw: f32| {
            let f = l.furniture.iter_mut().find(|f| f.id == id).unwrap_or_else(|| panic!("no {id}"));
            f.position = at;
            f.yaw_rad = yaw;
        };
        set(&mut layout, "wardrobe", [3.0, north - WALL_T / 2.0 - 0.55 / 2.0], 0.0);
        // The corner by the entry door: the table flush on the en-suite's
        // east wall and the north wall, the chair east of it facing it (west),
        // flush on the east wall and north of the entry door's jamb (y 1.6).
        set(&mut layout, "table", [ex1 + WALL_T / 2.0 + 0.4, 2.2 - WALL_T / 2.0 - 0.4], 0.0);
        set(&mut layout, "dining-chair", [8.5 - WALL_T / 2.0 - 0.225, 1.6 + 0.225], -FRAC_PI_2);
        set(&mut layout, "plant-living", [8.25, 0.25], 0.0);
        if option == EnsuiteOption::A1NoSofa {
            layout.furniture.retain(|f| f.id != "sofa");
        } else {
            let sofa = layout.furniture.iter_mut().find(|f| f.id == "sofa").expect("the sofa");
            sofa.size_m[1] = 0.74;
            sofa.position = [6.2, ey0 - WALL_T / 2.0 - 0.37];
            sofa.yaw_rad = 0.0;
        }
        let places = places_of(&layout);
        let map = rasterise(&layout);
        Apartment { layout, places, map }
    }
}

/// The extent of `layout`'s walls' end points: [x, y] least and greatest.
pub fn walls_extent(layout: &Layout) -> ([f32; 2], [f32; 2]) {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in layout.walls.iter().flat_map(|w| [w.a, w.b]) {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    (lo, hi)
}

/// Walls (with the doorways people pass cut out: every door but a latched
/// one, vigil-contract `door::passable`) and fixed furniture into an occupancy grid
/// over the walls' extent and 0.3 m around it (`FLOOR_PLAN_PAD_M`): the
/// product's floor-plan rasteriser (vigil-mapping floor_plan.rs), over this
/// apartment's bounds.
pub fn rasterise(layout: &Layout) -> Grid {
    use vigil_mapping::floor_plan::{rasterise_in, FLOOR_PLAN_PAD_M, FLOOR_PLAN_RES_M};
    let (lo, hi) = walls_extent(layout);
    rasterise_in(layout, [lo[0] - FLOOR_PLAN_PAD_M, lo[1] - FLOOR_PLAN_PAD_M], [hi[0] + FLOOR_PLAN_PAD_M, hi[1] + FLOOR_PLAN_PAD_M], FLOOR_PLAN_RES_M)
}

#[cfg(test)]
mod tests {
    use super::n07::{build_option, pre_n07, EnsuiteOption};
    use super::*;

    /// RV-A's ceiling height (`with_ceiling`): the apartment built to H has
    /// its ceiling and every wall at H and nothing else changed, and at
    /// `CEILING_M` it is `build`'s layout. The scene the camera renders from
    /// it (vigil-optics `static_scene`) reaches H: a ray straight up from the
    /// bedroom floor meets the ceiling at H, and a level ray 5 cm under H
    /// meets the east wall's inner face (x 4.44), where the 2.40 m room has
    /// no wall. A room that cannot be built to H is refused, naming why.
    #[test]
    fn the_apartment_is_built_to_the_ceiling_asked_for() {
        use vigil_optics::geometry::{Ray, V3};
        let base = build().layout;
        assert_eq!(with_ceiling(&base, CEILING_M).unwrap(), base);
        let robot = crate::devices::robot_spec();
        let scene_of = |l: &Layout| vigil_optics::static_scene(&vigil_optics::SceneSource::new(l, &robot));
        let level = |z: f64| Ray { o: V3::new(4.0, 1.5, z), d: V3::new(1.0, 0.0, 0.0) };
        for h in [2.30f32, 2.55, 2.70] {
            let l = with_ceiling(&base, h).unwrap();
            assert!(l.ceiling_height_m == h && l.walls.iter().all(|w| w.height_m == h), "{h}");
            let mut back = l.clone();
            back.ceiling_height_m = CEILING_M;
            back.walls.iter_mut().for_each(|w| w.height_m = CEILING_M);
            assert_eq!(back, base, "only the heights change");
            let scene = scene_of(&l);
            let up = scene.intersect(&Ray { o: V3::new(2.0, 2.0, 0.1), d: V3::Z }, 10.0).expect("the ceiling");
            assert!((0.1 + up.t - h as f64).abs() < 1e-6, "the ceiling at {} m in the {h} m room", 0.1 + up.t);
            let east = scene.intersect(&level(h as f64 - 0.05), 10.0).expect("the east wall under the ceiling");
            assert!((east.p.x - 4.44).abs() < 1e-4, "{:?}", east.p);
        }
        assert!(scene_of(&base).intersect(&level(2.65), 10.0).is_none(), "the 2.40 m room has a wall at 2.65 m");
        let mut half = base.clone();
        half.walls[0].height_m = 1.2;
        let id = half.walls[0].id.clone();
        let e = with_ceiling(&half, 2.3).expect_err("a wall not floor to ceiling");
        assert!(e.contains(&format!("wall {id} is 1.2 m high")), "{e}");
        let e = with_ceiling(&base, 2.0).expect_err("below the door heads");
        assert!(e.contains("opening door-living's head is at 2.05 m"), "{e}");
    }

    #[test]
    fn key_places_are_reachable_by_the_robot() {
        let a = build();
        let free = a.map.inflated(0.27);
        let d = a.places.robot_dock;
        for p in [
            a.places.robot_wait,
            a.places.aid_bedside,
            a.places.walker_start,
        ] {
            assert!(
                vigil_nav::plan(&free, [d.x, d.y], free.nearest_free(p).unwrap()).is_some(),
                "no path to {p:?}"
            );
        }
    }

    #[test]
    fn bathroom_is_reachable_on_foot() {
        let a = build();
        let people = a.map.inflated(0.22);
        assert!(
            vigil_nav::plan(&people, a.places.standing_at_bed, a.places.bathroom_inside).is_some()
        );
        // The basin, from the toilet, on foot.
        let basin = people.nearest_free(a.places.basin_front).unwrap();
        assert!(vigil_geom_dist(basin, a.places.basin_front) < 0.05, "the basin spot is clear: {basin:?}");
        assert!(vigil_nav::plan(&people, a.places.bathroom_inside, basin).is_some());
    }

    fn vigil_geom_dist(a: [f32; 2], b: [f32; 2]) -> f32 {
        (a[0] - b[0]).hypot(a[1] - b[1])
    }

    /// The toilet faces into the bathroom (its front is local -y), its back
    /// on the cistern duct's face; the bathroom's places lie inside the
    /// bathroom, the seat over the bowl and the approach in front of it, and
    /// the basin is faced from its front.
    #[test]
    fn the_toilet_faces_into_the_bathroom_and_its_places_are_inside_it() {
        let a = build();
        let p = a.places;
        let f = |id: &str| a.layout.furniture.iter().find(|x| x.id == id).unwrap().clone();
        let toilet = f("toilet");
        let facing = toilet.seat_facing_rad();
        // Facing east (+x), into the room, its back to the bedroom's wall.
        assert!(facing.cos() > 0.999, "the toilet faces {facing}");
        let back_x = toilet.position[0] - toilet.size_m[1] / 2.0;
        let duct_face = 4.5 + WALL_T / 2.0 + ensuite::CISTERN_DUCT_M;
        assert!((back_x - duct_face).abs() < 1e-4, "the cistern at x {back_x}, the duct's face at {duct_face}");
        let bath = a.layout.rooms.iter().find(|r| r.id == "bathroom").unwrap();
        let inside = |q: [f32; 2]| {
            let xs: Vec<f32> = bath.polygon.iter().map(|v| v[0]).collect();
            let ys: Vec<f32> = bath.polygon.iter().map(|v| v[1]).collect();
            let (x0, x1) = (xs.iter().cloned().fold(f32::MAX, f32::min), xs.iter().cloned().fold(f32::MIN, f32::max));
            let (y0, y1) = (ys.iter().cloned().fold(f32::MAX, f32::min), ys.iter().cloned().fold(f32::MIN, f32::max));
            q[0] > x0 && q[0] < x1 && q[1] > y0 && q[1] < y1
        };
        for (name, q) in [("approach", p.bathroom_inside), ("seat", p.toilet_seat), ("basin", p.basin_front)] {
            assert!(inside(q), "{name} {q:?} outside the bathroom");
        }
        assert!(vigil_geom_dist(p.toilet_seat, toilet.position) < 0.1, "the seat over the bowl");
        assert!((vigil_geom_dist(p.bathroom_inside, toilet.position) - SEAT_FRONT_M).abs() < 1e-5);
        // Seated, they face the toilet's way; at the basin, they face it.
        assert!((vigil_nav::geom::wrap(p.toilet_yaw - facing)).abs() < 1e-5);
        let sink = f("sink");
        let to_sink = (sink.position[1] - p.basin_front[1]).atan2(sink.position[0] - p.basin_front[0]);
        assert!(vigil_nav::geom::wrap(p.basin_yaw - to_sink).abs() < 1e-4, "facing the basin");
    }

    /// The bathroom door's leaf (vigil_contract::door::leaf_box), at the
    /// en-suite's door (`ensuite::ensuite`: y 3.62–4.47): closed, it lies in
    /// the opening, within the wall's thickness (x 4.44–4.56) and flush with
    /// its bedroom face, the opening's 0.85 m long; at π/2 it stands square
    /// to the wall in the bedroom along the north jamb's line (y 4.47); the
    /// hinge on that jamb at the bedroom face never moves.
    #[test]
    fn the_bathroom_door_leaf_closes_in_the_opening_and_opens_square_into_the_bedroom() {
        use vigil_contract::door::{leaf_box, DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
        let a = build();
        let near = |p: [f32; 2], q: [f32; 2]| vigil_geom_dist(p, q) < 1e-5;
        let closed = leaf_box(&a.layout, BATH_DOOR_ID, DOOR_CLOSED_RAD).expect("the bathroom door has a leaf");
        let face = 4.5 - WALL_T / 2.0;
        let door = a.layout.openings.iter().find(|o| o.id == BATH_DOOR_ID).expect("the bathroom door");
        let (y0, w) = (door.offset_m, door.width_m);
        let jamb = y0 + w;
        assert!((y0 - (ENSUITE_CLEAR_SW[1] + ensuite::DOOR_FROM_SOUTH_M)).abs() < 1e-5 && w == ensuite::DOOR_WIDTH_M, "the en-suite's door: {y0}-{jamb}");
        assert!((y0 - 3.62).abs() < 1e-5 && (jamb - 4.47).abs() < 1e-5, "the en-suite's door: {y0}-{jamb}");
        assert!(near(closed.hinge, [face, jamb]), "the hinge: {:?}", closed.hinge);
        assert!(closed.centre[0] > 4.5 - WALL_T / 2.0 && closed.centre[0] < 4.5 + WALL_T / 2.0, "{closed:?}");
        assert!((closed.centre[1] - (y0 + w / 2.0)).abs() < 1e-5, "{closed:?}");
        assert_eq!(closed.size_m, [w, DOOR_LEAF_T_M, 2.05]);
        assert!(closed.yaw_rad.sin().abs() > 0.99999, "along the wall: {}", closed.yaw_rad);
        let xs = closed.corners().map(|c| c[0]);
        assert!(xs.iter().all(|x| (face - 1e-5..=face + DOOR_LEAF_T_M + 1e-5).contains(x)), "flush with the bedroom face: {xs:?}");
        let open = leaf_box(&a.layout, BATH_DOOR_ID, DOOR_OPEN_RAD).unwrap();
        assert!(open.yaw_rad.cos().abs() > 0.99999, "square to the wall: {}", open.yaw_rad);
        let bedroom = a.layout.rooms.iter().find(|r| r.id == "bedroom").unwrap();
        assert!(bedroom.contains(open.centre), "into the bedroom: {open:?}");
        assert!(near(open.centre, [face - w / 2.0, jamb - DOOR_LEAF_T_M / 2.0]), "{open:?}");
        // The swinging leaf touches nothing (`footprint::swept_leaves`: every
        // item, the walker's places and the other walls). The wardrobe (at x
        // 3.0 for it, N-07) stands beyond the leaf's reach from its hinge, so
        // no angle brings the leaf to it. Printed (`--nocapture`).
        let swept = crate::footprint::swept_leaves(&a.layout, &aid_poses(&a.places));
        assert!(swept.is_empty(), "{swept:#?}");
        let frame = vigil_contract::door::leaf_frame(&a.layout, BATH_DOOR_ID).unwrap();
        let wardrobe = crate::footprint::furniture_rect(a.layout.furniture.iter().find(|f| f.id == "wardrobe").expect("the wardrobe"));
        let beyond = wardrobe.distance_to(frame.hinge) - frame.sweep_radius_m();
        println!("the bathroom door's leaf and the wardrobe: the wardrobe is {beyond:.3} m beyond the leaf's reach ({:.3} m from its hinge)", frame.sweep_radius_m());
        assert!(beyond > 0.0, "the wardrobe is within the leaf's reach: {beyond}");
        for k in 0..=8 {
            let b = leaf_box(&a.layout, BATH_DOOR_ID, DOOR_OPEN_RAD * k as f32 / 8.0).unwrap();
            assert!(near(b.hinge, closed.hinge), "the hinge moved at step {k}");
            assert!(b.corners().iter().any(|c| near(*c, closed.hinge)), "the hinge edge left the jamb at step {k}");
        }
        // The leaf is as thick as the scene manifest's door wood layer.
        let wood = &vigil_scene::Scene::shared().manifest.materials[vigil_contract::door::DOOR_LEAF_MATERIAL];
        assert_eq!(wood.layer_m.as_ref().map(|l| l.value as f32), Some(DOOR_LEAF_T_M));
    }

    /// The living room must be usable: the robot can drive in, a person at full
    /// body clearance reaches the armchair and sofa fronts, the spot beside
    /// the dining chair (its front is under the table) and every door out,
    /// and staff can walk from the corridor entry door to the bed.
    #[test]
    fn living_room_and_entry_are_reachable() {
        let a = build();
        let robot = a.map.inflated(0.27);
        let people = a.map.inflated(0.22);
        let d = a.places.robot_dock;
        for p in [[5.8, 0.9], [7.0, 0.8]] {
            assert!(
                vigil_nav::plan(&robot, [d.x, d.y], p).is_some(),
                "robot cannot reach living-room point {p:?}"
            );
        }
        // Beside the dining chair (its front is under the table): its south
        // side, 0.3 m off it (vigil-day's seat side gap).
        let chair = a.layout.furniture.iter().find(|f| f.id == "dining-chair").unwrap();
        let beside = [chair.position[0], chair.position[1] - chair.size_m[0] / 2.0 - 0.3];
        // Every door out, up to its leaf: the free floor nearest its inside
        // place (a closed leaf is in the map, so the doorway itself is not).
        let exits = a.exits();
        let doors: Vec<[f32; 2]> = exits.iter().map(|e| people.nearest_free(e.inside).unwrap_or(e.inside)).collect();
        for p in [[2.2, 1.2], [5.8, 1.1], beside].into_iter().chain(doors) {
            assert!(
                vigil_nav::plan(&people, a.places.standing_at_bed, p).is_some(),
                "person cannot reach {p:?}"
            );
        }
        let door = people.nearest_free(a.places.entry_door).unwrap();
        assert!(
            vigil_nav::plan(&people, door, a.places.standing_at_bed).is_some(),
            "staff cannot reach the bed from the entry"
        );
    }

    /// The apartment's doors out are the corridor entry door and C1's patio
    /// door, and each exit zone (vigil_perception::exit_zones) lies over its
    /// doorway: the reveal from the wall's outer face, and 0.5 m into the
    /// room from its inner face. The entry's (w-east, 0.12 m, centre line at
    /// x 8.5): x 7.94-8.56, y 0.6-1.6; it was x 8.0-8.5, the hand-authored
    /// zone's corners, measured from the centre line. The patio door's
    /// (w-west at x 0): x -0.06-0.56, y 0.40-1.30. The doors between its
    /// rooms and its windows (the bedroom's two on w-west among them) are not
    /// exits. The entry's place is the one the layout named by hand before,
    /// `EXIT_PLACE_M` inside the doorway's middle: (8.35, 1.1).
    #[test]
    fn the_apartments_exits_are_the_entry_and_the_patio_door() {
        let a = build();
        let exits: Vec<&Zone> = a.layout.zones.iter().filter(|z| z.kind == ZoneKind::ApartmentExit).collect();
        let ids: Vec<&str> = exits.iter().map(|z| z.id.as_str()).collect();
        assert_eq!(ids, [ENTRY_DOOR_ID, PATIO_DOOR_ID], "{exits:?}");
        let near = |got: &[P2], want: [[f32; 2]; 4]| {
            assert_eq!(got.len(), 4, "{got:?}");
            for (p, q) in got.iter().zip(want) {
                assert!((p[0] - q[0]).abs() < 1e-5 && (p[1] - q[1]).abs() < 1e-5, "{got:?} is not {want:?}");
            }
        };
        near(&exits[0].polygon, [[8.56, 0.6], [8.56, 1.6], [7.94, 1.6], [7.94, 0.6]]);
        near(&exits[1].polygon, [[-0.06, PATIO_Y_M[1]], [-0.06, PATIO_Y_M[0]], [0.56, PATIO_Y_M[0]], [0.56, PATIO_Y_M[1]]]);
        let places = a.exits();
        let ids: Vec<&str> = places.iter().map(|e| e.door_id.as_str()).collect();
        assert_eq!(ids, [ENTRY_DOOR_ID, PATIO_DOOR_ID]);
        assert_eq!(places[0].inside, [8.35, 1.1]);
        assert_eq!(a.places.entry_door, [8.35, 1.1]);
        assert!((places[0].outside[0] - 8.65).abs() < 1e-5 && places[0].outside[1] == 1.1, "{:?}", places[0].outside);
        let mid = (PATIO_Y_M[0] + PATIO_Y_M[1]) / 2.0;
        assert!((places[1].inside[0] - 0.15).abs() < 1e-5 && (places[1].inside[1] - mid).abs() < 1e-5, "{:?}", places[1].inside);
        assert!((places[1].outside[0] + 0.15).abs() < 1e-5 && (places[1].outside[1] - mid).abs() < 1e-5, "{:?}", places[1].outside);
    }

    /// Every exit zone the rule derives on the apartment (the entry and the
    /// patio door) strictly contains the zone measured before (0.5 m in from
    /// the wall's centre line): the same doorway width, reaching half the
    /// wall's thickness further out (the reveal) and as much further in. So
    /// no door alert can be lost to the change, only added or raised
    /// earlier. Checked in each door's own frame (along its wall, into the
    /// apartment), exact to 1e-5 m.
    #[test]
    fn every_exit_zone_strictly_contains_the_zone_from_the_centre_line() {
        let layout = build().layout;
        let exits = vigil_perception::exits(&layout).expect("the apartment's exits");
        let ids: Vec<&str> = exits.iter().map(|e| e.zone.id.as_str()).collect();
        assert_eq!(ids, [ENTRY_DOOR_ID, PATIO_DOOR_ID]);
        for e in &exits {
            // Each corner in the door's frame: (along the wall, into the apartment) from the doorway's middle.
            let frame = |p: &[f32; 2]| {
                let d = [p[0] - e.middle[0], p[1] - e.middle[1]];
                (d[0] * e.along[0] + d[1] * e.along[1], d[0] * e.inward[0] + d[1] * e.inward[1])
            };
            let range = |poly: &[[f32; 2]]| {
                let (a, n): (Vec<f32>, Vec<f32>) = poly.iter().map(frame).unzip();
                let lo_hi = |v: &[f32]| (v.iter().copied().fold(f32::MAX, f32::min), v.iter().copied().fold(f32::MIN, f32::max));
                (lo_hi(&a), lo_hi(&n))
            };
            let (old, new) = (range(&e.strip(0.0, vigil_perception::EXIT_ZONE_DEPTH_M)), range(&e.zone.polygon));
            let tol = 1e-5;
            let half_t = e.wall_thickness_m / 2.0;
            assert!(half_t > tol, "{}: a wall of no thickness", e.zone.id);
            // The same doorway width.
            assert!((old.0 .0 - new.0 .0).abs() < tol && (old.0 .1 - new.0 .1).abs() < tol, "{}: {old:?} {new:?}", e.zone.id);
            assert!((new.0 .1 - new.0 .0 - e.width_m).abs() < tol, "{}: {new:?}", e.zone.id);
            // Strictly deeper at both ends: out across the reveal, and in from the face.
            assert!((old.1 .0 - new.1 .0 - half_t).abs() < tol && (new.1 .1 - old.1 .1 - half_t).abs() < tol, "{}: {old:?} {new:?}", e.zone.id);
            assert!(new.1 .0 < old.1 .0 && old.1 .1 < new.1 .1, "{}", e.zone.id);
        }
    }

    /// B before C1 (`n07::b_before_c1`, the N-07 and N-13 record) has no
    /// patio door, so its exit zones, from its own doors by the same rule,
    /// are the entry's alone: no zone for the patio door, and the entry's as
    /// `build()` has it. `pre_n07` and A1, built from it, carry the same.
    #[test]
    fn the_record_before_c1_has_the_entrys_exit_zone_and_no_patio_one() {
        let built = build();
        let entry = built.layout.zones.iter().find(|z| z.id == ENTRY_DOOR_ID).expect("build()'s entry exit zone");
        let records = [
            ("B before C1", n07::b_before_c1()),
            ("before N-07", pre_n07()),
            ("A1NoSofa", build_option(EnsuiteOption::A1NoSofa)),
            ("A1ShallowSofa", build_option(EnsuiteOption::A1ShallowSofa)),
        ];
        for (name, a) in records {
            assert!(a.layout.openings.iter().all(|o| o.id != PATIO_DOOR_ID), "{name}: a patio door");
            let exits: Vec<&Zone> = a.layout.zones.iter().filter(|z| z.kind == ZoneKind::ApartmentExit).collect();
            assert!(exits.iter().all(|z| z.id != PATIO_DOOR_ID), "{name}: an exit zone for the patio door it has not: {exits:?}");
            assert_eq!(exits, [entry], "{name}: the entry's exit zone alone, as build() has it");
        }
    }

    /// #79: the bed's standing point is a seat's final pose (where a walker
    /// user stands, facing away from the bed, before letting go and sitting
    /// on its edge). There, with the walker held in front facing that way,
    /// the walker's footprint clears the robot's base at its dock: the exact
    /// gap (`footprint::aid_disc_gap`), the docked robot 0.946 m from the
    /// standing point (0.886 m before N-06's docking pose). The chairs'
    /// standing spots are vigil-day's (`FloorPlan`); vigil-wing's routine
    /// tests check those in every apartment of the wing.
    #[test]
    fn the_walker_in_front_at_the_beds_standing_point_clears_the_docked_robot() {
        use crate::footprint::aid_disc_gap;
        use crate::world::{AID_SIZE, GRIP_OFFSET_M};
        let p = build().places;
        let yaw = -std::f32::consts::FRAC_PI_2;
        let s = p.standing_at_bed;
        let walker = Pose2 { x: s[0] + GRIP_OFFSET_M * yaw.cos(), y: s[1] + GRIP_OFFSET_M * yaw.sin(), yaw };
        let radius = vigil_hw::RobotDesign::DEFAULT.base_radius as f32;
        let gap = aid_disc_gap(walker, [p.robot_dock.x, p.robot_dock.y], radius);
        eprintln!("the dock {:.3} m from the standing point; the walker {gap:.4} m clear of the docked robot", vigil_geom_dist(s, [p.robot_dock.x, p.robot_dock.y]));
        assert!(gap > 0.0, "the walker is {:.3} m into the docked robot", -gap);
        // Its long side faces the dock (the robot's centre lies within the walker's length):
        // the standing point's x, less half the walker's width, less the robot's reach east.
        assert!((p.robot_dock.y - walker.y).abs() < AID_SIZE[0] / 2.0);
        let side = s[0] - AID_SIZE[1] / 2.0 - (p.robot_dock.x + radius);
        assert!((gap - side).abs() < 1e-4, "{gap:.4} against {side:.4}");
    }

    /// The walker's poses at the bed and its parking place, in the
    /// apartment's frame: parked by the armchair; in front of the bed's
    /// standing point (the in-front habit, `world::GRIP_OFFSET_M` ahead,
    /// facing away from the bed); at the bedside place (the bedside habit,
    /// `world::aid_bedside_yaw`); and where a scripted night leaves it at
    /// the bedside (heading 0, vigil-wing `apartment::setup`).
    fn aid_poses(p: &Places) -> Vec<(String, Pose2)> {
        use crate::world::{aid_bedside_yaw, AID_PARKED_YAW, GRIP_OFFSET_M};
        let edge = -std::f32::consts::FRAC_PI_2;
        let s = p.standing_at_bed;
        vec![
            ("parked".into(), Pose2 { x: p.walker_start[0], y: p.walker_start[1], yaw: AID_PARKED_YAW }),
            ("in front of the bed".into(), Pose2 { x: s[0] + GRIP_OFFSET_M * edge.cos(), y: s[1] + GRIP_OFFSET_M * edge.sin(), yaw: edge }),
            ("at the bedside".into(), Pose2 { x: p.aid_bedside[0], y: p.aid_bedside[1], yaw: aid_bedside_yaw(p) }),
            ("left at the bedside".into(), Pose2 { x: p.aid_bedside[0], y: p.aid_bedside[1], yaw: 0.0 }),
        ]
    }

    /// #139: no two items' footprints overlap, no item is set into a wall
    /// (flush is allowed, `footprint::WALL_TOL_M`), and nor is the walker's
    /// at its places by the bed and where it is parked (`aid_poses`), or with
    /// any item (exact, `footprint::overlapping`). Its places at the seats
    /// are the routine's, so vigil-wing's layout test
    /// `no_item_and_no_place_of_the_walker_overlaps_another_item_in_the_wing`
    /// checks them, in every apartment. The walker parked at (2.85, 1.15), as it
    /// was, stood 0.05 m into the armchair; parked now, it is
    /// `PARKED_CLEARANCE_M` clear of it. The wardrobe, sink, sofa and dock as
    /// they were stood 0.055, 0.05, 0.04 and 0.02 m into their walls.
    #[test]
    fn no_item_and_no_place_of_the_walker_overlaps_another_item() {
        use crate::footprint::{aid_rect, furniture_rect, overlapping};
        let a = build();
        let found = overlapping(&a.layout, &aid_poses(&a.places));
        assert!(found.is_empty(), "{found:#?}");
        let armchair = a.layout.furniture.iter().find(|f| f.id == "armchair").map(furniture_rect).unwrap();
        let parked = aid_rect(aid_poses(&a.places)[0].1);
        assert!((parked.gap(&armchair) - PARKED_CLEARANCE_M).abs() < 1e-4, "{:.4}", parked.gap(&armchair));
        let was = overlapping(&a.layout, &[("as it was".into(), Pose2 { x: 2.85, y: 1.15, yaw: 0.0 })]);
        assert!(was.len() == 1 && was[0].contains("armchair: 0.050 m"), "{was:?}");
        // Each flush item, pushed back into its wall by as much as it stood
        // in it before #139, is found there by that much.
        let mut set_in = a.layout.clone();
        let by = [("wardrobe", 0.055f32), ("sink", 0.050), ("sofa", 0.040), ("dock", 0.020)];
        for (id, d) in by {
            let f = set_in.furniture.iter_mut().find(|f| f.id == id).unwrap();
            // Its back is local +y.
            let (s, c) = f.yaw_rad.sin_cos();
            f.position = [f.position[0] - s * d, f.position[1] + c * d];
        }
        let into = overlapping(&set_in, &[]);
        for (id, d) in by {
            assert!(into.iter().any(|o| o.starts_with(&format!("{id} into a wall: {d:.3}"))), "{id}: {into:?}");
        }
    }

    /// #139: the floor in front of every item with a front is free to the
    /// depth its kind needs (`footprint::front_depth_m`, [D]) of walls and
    /// other items. It finds a front that faced the bed: the nightstand at
    /// yaw 0, its drawer 0.125 m from the bed's long side.
    #[test]
    fn the_floor_in_front_of_every_item_is_free() {
        use crate::footprint::blocked_fronts;
        let a = build();
        let found = blocked_fronts(&a.layout);
        assert!(found.is_empty(), "{found:#?}");
        let mut was = a.layout.clone();
        if let Some(n) = was.furniture.iter_mut().find(|f| f.kind == FurnitureKind::Nightstand) {
            n.yaw_rad = 0.0;
        }
        let found = blocked_fronts(&was);
        assert!(found.iter().any(|b| b.starts_with("nightstand front") && b.contains("bed")), "{found:?}");
    }

    /// A layout's dock in vigil-hw's dock frame (`charge`): the wall face its
    /// back stands on, the outward axis (its front, local -y) and the axis
    /// along it to the left looking out.
    struct DockFrame {
        wall: [f32; 2],
        out: [f32; 2],
        along: [f32; 2],
        yaw: f32,
    }

    impl DockFrame {
        fn of(dock: &Furniture) -> DockFrame {
            let yaw = dock.seat_facing_rad();
            let out = [yaw.cos(), yaw.sin()];
            let wall = [dock.position[0] - out[0] * dock.size_m[1] / 2.0, dock.position[1] - out[1] * dock.size_m[1] / 2.0];
            DockFrame { wall, out, along: [-out[1], out[0]], yaw }
        }

        /// A room point's (u, v).
        fn uv(&self, p: [f32; 2]) -> [f32; 2] {
            let d = [p[0] - self.wall[0], p[1] - self.wall[1]];
            [d[0] * self.out[0] + d[1] * self.out[1], d[0] * self.along[0] + d[1] * self.along[1]]
        }

        /// A dock-frame point in the room.
        fn room(&self, [u, v]: [f32; 2]) -> [f32; 2] {
            [self.wall[0] + u * self.out[0] + v * self.along[0], self.wall[1] + u * self.out[1] + v * self.along[1]]
        }
    }

    /// The four corners of a rectangle.
    fn corners(r: &vigil_nav::shape::Rect) -> [[f32; 2]; 4] {
        let [u, v] = r.axes();
        [(1.0, 1.0), (1.0, -1.0), (-1.0, -1.0), (-1.0, 1.0)].map(|(a, b): (f32, f32)| [r.c[0] + a * r.half[0] * u[0] + b * r.half[1] * v[0], r.c[1] + a * r.half[0] * u[1] + b * r.half[1] * v[1]])
    }

    /// A vigil-hw layout part in the robot's plan (robot frame): an upright
    /// cylinder, band, cap or a ball exactly, any other prim as its
    /// robot-frame bounding box (larger than the part, so a check passed on
    /// it holds).
    #[derive(Clone, Copy, Debug)]
    enum PlanShape {
        Disc { c: [f32; 2], r: f32 },
        Ring { c: [f32; 2], r_out: f32, r_in: f32 },
        Ball { c: [f32; 2], r: f32, z: f32 },
        Block(vigil_nav::shape::Rect),
    }

    /// A part's plan shape and its height range [bottom, top], m.
    fn plan_shape(s: &vigil_hw::layout::Solid) -> (PlanShape, [f32; 2]) {
        use vigil_hw::layout::Prim;
        let (c, z) = ([s.pos[0] as f32, s.pos[1] as f32], s.pos[2] as f32);
        let upright = s.rpy == [0.0; 3];
        match s.prim {
            Prim::CylZ { d, h } if upright => (PlanShape::Disc { c, r: d as f32 / 2.0 }, [z - h as f32 / 2.0, z + h as f32 / 2.0]),
            Prim::Band { d_out, d_in, h } if upright => (PlanShape::Ring { c, r_out: d_out as f32 / 2.0, r_in: d_in as f32 / 2.0 }, [z - h as f32 / 2.0, z + h as f32 / 2.0]),
            Prim::Sphere { d } => (PlanShape::Ball { c, r: d as f32 / 2.0, z }, [z - d as f32 / 2.0, z + d as f32 / 2.0]),
            // A cap's local origin is the centre of its base circle.
            Prim::Cap { r, rise, .. } if upright => (PlanShape::Disc { c, r: r as f32 }, [z, z + rise as f32]),
            _ => {
                let (lo, hi) = s.aabb();
                let half = [((hi[0] - lo[0]) / 2.0) as f32, ((hi[1] - lo[1]) / 2.0) as f32];
                (PlanShape::Block(vigil_nav::shape::Rect { c: [((lo[0] + hi[0]) / 2.0) as f32, ((lo[1] + hi[1]) / 2.0) as f32], yaw: 0.0, half }), [lo[2] as f32, hi[2] as f32])
            }
        }
    }

    impl PlanShape {
        /// The part's lowest point over rectangle `r` (robot frame), or None
        /// where no part of it is over `r`; `bottom` is its bottom.
        fn lowest_over(&self, r: &vigil_nav::shape::Rect, bottom: f32) -> Option<f32> {
            match *self {
                PlanShape::Disc { c, r: radius } => (r.distance_to(c) < radius).then_some(bottom),
                PlanShape::Ring { c, r_out, r_in } => {
                    let far = corners(r).iter().map(|p| vigil_nav::geom::dist(*p, c)).fold(0.0f32, f32::max);
                    (r.distance_to(c) < r_out && far > r_in).then_some(bottom)
                }
                PlanShape::Ball { c, r: radius, z } => {
                    let rho = r.distance_to(c).max(0.0);
                    (rho < radius).then(|| z - (radius * radius - rho * rho).sqrt())
                }
                PlanShape::Block(b) => (b.gap(r) < 0.0).then_some(bottom),
            }
        }

        /// How far the part stays out of the plan of rectangle `r` at height
        /// `h` (a ball's section there), m: negative inside it.
        fn margin_at(&self, r: &vigil_nav::shape::Rect, h: f32) -> f32 {
            match *self {
                PlanShape::Disc { c, r: radius } | PlanShape::Ring { c, r_out: radius, .. } => r.distance_to(c) - radius,
                PlanShape::Ball { c, r: radius, z } => r.distance_to(c) - (radius * radius - (z - h).powi(2)).max(0.0).sqrt(),
                PlanShape::Block(b) => b.gap(r),
            }
        }

        /// Its farthest point from the robot's axis in plan, m.
        fn reach(&self) -> f32 {
            match *self {
                PlanShape::Disc { c, r } | PlanShape::Ball { c, r, .. } | PlanShape::Ring { c, r_out: r, .. } => c[0].hypot(c[1]) + r,
                PlanShape::Block(b) => corners(&b).iter().map(|p| p[0].hypot(p[1])).fold(0.0, f32::max),
            }
        }
    }

    /// Every vigil-hw layout part at every neck extension the layout checks
    /// (`layout::check_extensions`): (id, plan shape, [bottom, top]).
    fn robot_parts(d: &vigil_hw::RobotDesign) -> Vec<(&'static str, PlanShape, [f32; 2])> {
        vigil_hw::layout::check_extensions(d)
            .into_iter()
            .flat_map(|e| vigil_hw::layout::parts(d, e))
            .map(|p| {
                let (shape, z) = plan_shape(&p.solid);
                (p.id, shape, z)
            })
            .collect()
    }

    /// N-06's contact test, which replaces the side-on dock-gap ratchet (the
    /// docked robot's base 0.078 m off a contact face it stood side-on to).
    /// The layout's dock and the apartment's docking pose against vigil-hw
    /// `charge` (the robot's contacts, the dock's blocks, which the scene
    /// asset is built from) and the robot's parts (vigil-hw `layout`):
    /// - the dock stands flush on the west wall's inner face, facing into the
    ///   room along its normal (`charge::APARTMENT_DOCK_WALL_FACE` is that
    ///   wall's face), the dock's size;
    /// - at the docking pose the robot has backed on square: both contacts'
    ///   tips on their strips, compressed to Hnom, inside the working stroke;
    /// - across the dock tolerance (`dock_tolerance_m` along the dock,
    ///   ±`dock_tolerance_deg`) and the working stroke, each contact lands on
    ///   its own strip with `STRIP_EDGE_MIN_M` to its edges; no part of the
    ///   robot but the contacts enters the housing, the lip or a strip; and
    ///   nothing stands on the plate: a wheel or caster ball (on the floor)
    ///   stays out of its plan at its height, and every part over it clears
    ///   its top. Those clearances are printed (`--nocapture`); the balls'
    ///   least is `charge::caster_plate_clearance_m`'s.
    /// - The base disc (`base_radius`) overlaps the dock's footprint in plan,
    ///   by design: the base overhangs the 12 mm plate it never stands on,
    ///   above it by the clearances printed, which is why the occupancy grids
    ///   and `footprint::obstacles` leave the dock out. The test checks that
    ///   the overlap lies over the plate alone and prints it.
    /// The asset matching the layout's dock is the scene's check (assets/scene
    /// fit = exact, `vigil_scene check`), once regen-2 rebuilds the scene.
    #[test]
    fn the_robot_meets_the_dock_strips_and_never_stands_on_its_plate() {
        use std::collections::BTreeMap;
        use vigil_hw::charge;
        use vigil_nav::geom::wrap;
        use vigil_nav::shape::Rect;
        let a = build();
        let d = vigil_hw::RobotDesign::DEFAULT;
        let dock = a.layout.furniture.iter().find(|f| f.kind == FurnitureKind::RobotDock).expect("a dock");
        let f = DockFrame::of(dock);
        let near = |x: f32, y: f64| (x - y as f32).abs() < 1e-5;
        // The dock on the west wall's inner face, facing into the bedroom along its normal.
        let west = a.layout.walls.iter().find(|w| w.id == "w-west").expect("the west wall");
        let len = vigil_nav::geom::dist(west.a, west.b);
        let dir = [(west.b[0] - west.a[0]) / len, (west.b[1] - west.a[1]) / len];
        let rel = [f.wall[0] - west.a[0], f.wall[1] - west.a[1]];
        let (s, off) = (rel[0] * dir[0] + rel[1] * dir[1], rel[0] * -dir[1] + rel[1] * dir[0]);
        let inward = [-dir[1] * off.signum(), dir[0] * off.signum()];
        assert!((off.abs() - west.thickness_m / 2.0).abs() < 1e-5 && s > 0.0 && s < len, "the dock's back at {:?} is not on the west wall's face", f.wall);
        assert!(f.out[0] * inward[0] + f.out[1] * inward[1] > 1.0 - 1e-6, "the dock does not face away from the wall");
        let bedroom = a.layout.rooms.iter().find(|r| r.id == "bedroom").expect("the bedroom");
        let (xs, ys): (Vec<f32>, Vec<f32>) = bedroom.polygon.iter().map(|p| (p[0], p[1])).unzip();
        let span = |v: &[f32]| (v.iter().cloned().fold(f32::MAX, f32::min), v.iter().cloned().fold(f32::MIN, f32::max));
        let ((x0, x1), (y0, y1)) = (span(&xs), span(&ys));
        let probe = f.room([charge::DOCK_DEPTH_M as f32, 0.0]);
        assert!(probe[0] > x0 && probe[0] < x1 && probe[1] > y0 && probe[1] < y1, "the dock's front at {probe:?} is not in the bedroom");
        assert!(near(f.wall[0], charge::APARTMENT_DOCK_WALL_FACE[0]) && near(f.wall[1], charge::APARTMENT_DOCK_WALL_FACE[1]) && near(f.yaw, charge::APARTMENT_DOCK_OUTWARD_YAW));
        assert_eq!(dock.size_m, [charge::DOCK_WIDTH_M, charge::DOCK_DEPTH_M, charge::DOCK_HEIGHT_M].map(|v| v as f32));

        // The docking pose: square on the dock's axis, the free tips at the docking compression (1 mm) past the strips' face.
        let p = a.places.robot_dock;
        let [u, v] = f.uv([p.x, p.y]);
        let heading = wrap(p.yaw - f.yaw);
        let c = charge::strip_u_m() as f32 - (u - charge::tip_free_r_m() as f32 * heading.cos());
        let [c_lo, c_hi] = charge::working_compression_m();
        assert!(heading.abs() < 1e-6 && v.abs() < 1e-5, "the docking pose ({u:.4}, {v:.4}) heading {heading:.5} is off the dock's axis");
        assert!(near(c, charge::docking_compression_m()) && c > c_lo as f32 && c < c_hi as f32, "the contacts are compressed {:.2} mm at the docking pose", c * 1e3);
        assert!(near(u, charge::docking_pose_dock_frame()[0]));
        let base = d.base_radius as f32;
        let overlap = -crate::footprint::furniture_rect(dock).disc_gap([p.x, p.y], base);
        assert!(overlap > 0.0 && u - base > charge::strip_u_m() as f32 && u - base < charge::DOCK_PLATE_U_M as f32, "the base disc's overlap with the dock is not over the plate alone");
        eprintln!(
            "docking pose ({:.4}, {:.4}, yaw {:.3}): u {:.4} m from the wall face, contacts at {:.2} mm; the {base:.2} m base disc overlaps the dock's footprint by {overlap:.4} m, over the plate only (the base reaches u {:.4}, the strips' face is at {:.4}): by design, it overhangs the plate",
            p.x, p.y, p.yaw, u, c * 1e3, u - base, charge::strip_u_m()
        );

        // Across the tolerance and the stroke: the robot backed on until its contacts are compressed `c`.
        let (tol_m, tol) = (d.dock_tolerance_m as f32, d.dock_tolerance_deg.to_radians() as f32);
        let [s_lo, s_hi] = charge::stop_compression_m(&d);
        let blocks = charge::dock_blocks();
        let plate = blocks.iter().find(|b| b.id == "plate").expect("the plate");
        let top = plate.z[1] as f32;
        let parts = robot_parts(&d);
        let (mut over, mut feet, mut clashes, mut strips_worst) = (BTreeMap::<&str, (f32, f32)>::new(), BTreeMap::<&str, (f32, f32)>::new(), Vec::new(), f32::INFINITY);
        for lateral in [-tol_m, 0.0, tol_m] {
            for k in -4..=4 {
                let phi = tol * k as f32 / 4.0;
                for comp in [c_lo, s_lo, charge::docking_compression_m(), s_hi, c_hi] {
                    let centre = f.room([charge::docked_u_m(comp, phi as f64) as f32, lateral]);
                    let yaw = f.yaw + phi;
                    let to_robot = |q: [f32; 2]| {
                        let dq = [q[0] - centre[0], q[1] - centre[1]];
                        [dq[0] * yaw.cos() + dq[1] * yaw.sin(), -dq[0] * yaw.sin() + dq[1] * yaw.cos()]
                    };
                    // Each contact's tip on its strip's face, inside the strip along the dock and up it.
                    let reach = (charge::tip_free_r_m() - comp) as f32;
                    let tip = f.uv([centre[0] - reach * yaw.cos(), centre[1] - reach * yaw.sin()]);
                    assert!((tip[0] - charge::strip_u_m() as f32).abs() < 1e-5, "a tip at u {:.5}", tip[0]);
                    for (z, strip) in charge::PIN_Z_M.iter().zip(blocks.iter().filter(|b| b.strip)) {
                        let edge = (strip.v[1] as f32 - tip[1].abs()).min(((*z - strip.z[0]).min(strip.z[1] - *z)) as f32) - charge::PIN_PISTON_D_M as f32 / 2.0;
                        strips_worst = strips_worst.min(edge);
                        assert!(edge >= charge::STRIP_EDGE_MIN_M as f32 - 1e-6, "at {lateral:+.3} m, {:+.1}°, {:.2} mm the contact at {z} m is {:.1} mm from its strip's edge", phi.to_degrees(), comp * 1e3, edge * 1e3);
                    }
                    for b in &blocks {
                        let mid = f.room([((b.u[0] + b.u[1]) / 2.0) as f32, ((b.v[0] + b.v[1]) / 2.0) as f32]);
                        let r = Rect { c: to_robot(mid), yaw: -phi, half: [((b.u[1] - b.u[0]) / 2.0) as f32, ((b.v[1] - b.v[0]) / 2.0) as f32] };
                        for (id, shape, [bottom, part_top]) in &parts {
                            if b.id == "plate" {
                                if *bottom < top {
                                    let margin = shape.margin_at(&r, top);
                                    let m = feet.entry(*id).or_insert((f32::INFINITY, f32::INFINITY));
                                    m.0 = m.0.min(margin);
                                    if k == 0 && lateral == 0.0 && comp == charge::docking_compression_m() {
                                        m.1 = m.1.min(margin);
                                    }
                                } else if let Some(low) = shape.lowest_over(&r, *bottom) {
                                    let e = over.entry(*id).or_insert((f32::INFINITY, f32::INFINITY));
                                    *e = (e.0.min(low - top), e.1.min(phi.abs()));
                                }
                            } else if !charge::PIN_IDS.contains(id) {
                                if let Some(low) = shape.lowest_over(&r, *bottom) {
                                    if low < b.z[1] as f32 && *part_top > b.z[0] as f32 {
                                        clashes.push(format!("{id} enters the dock's {} at {lateral:+.3} m, {:+.1}°, {:.2} mm", b.id, phi.to_degrees(), comp * 1e3));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        eprintln!("over the {:.0} mm plate, across ±{:.0} mm and ±{:.0}°:", top * 1e3, tol_m * 1e3, tol.to_degrees());
        for (id, (clear, from)) in &over {
            eprintln!("  {id}: {:.1} mm above its top (over it from {:.0}°)", clear * 1e3, from.to_degrees());
        }
        for (id, (least, square)) in &feet {
            eprintln!("  {id} (on the floor): {:.1} mm short of it at its height, {:.1} mm docked square on", least * 1e3, square * 1e3);
        }
        eprintln!("  each contact at least {:.1} mm inside its strip", strips_worst * 1e3);
        assert!(clashes.is_empty(), "{clashes:#?}");
        let low: Vec<_> = over.iter().filter(|(_, (clear, _))| *clear <= 0.0).collect();
        assert!(low.is_empty(), "parts over the plate below its top: {low:?}");
        let on: Vec<_> = feet.iter().filter(|(_, m)| m.0 <= 0.0).collect();
        assert!(on.is_empty(), "standing on the plate: {on:?}");
        let balls = parts.iter().filter(|(_, s, _)| matches!(s, PlanShape::Ball { .. })).map(|(id, ..)| feet[id].0).fold(f32::INFINITY, f32::min);
        assert!((balls - charge::caster_plate_clearance_m(&d) as f32).abs() < 1e-5, "the balls stop {:.2} mm short, vigil-hw says {:.2} mm", balls * 1e3, charge::caster_plate_clearance_m(&d) * 1e3);
    }

    /// A layout the reverse onto the dock is checked on, and obstacles the
    /// layout does not hold (a door's frame and leaf): (what, footprint).
    struct ApproachFixture {
        name: &'static str,
        layout: Layout,
        extra: Vec<(&'static str, vigil_nav::shape::Rect)>,
    }

    /// The layouts the reverse onto the dock is checked on: B as N-13
    /// measured it (`n07::b_before_c1`, no patio door), and B with N-13's
    /// second exit C1 as built (`build()`, the fire-doors patch): the patio
    /// door on w-west, clear opening y 0.40–1.30 (`PATIO_Y_M`), its frame
    /// (`patio_frame`: 0.10 m beyond the opening each side, 0.02 m proud
    /// [D]), and its leaf as the contract hangs it (`door::leaf_box`: hinged
    /// at the north jamb on the outer face, (-0.06, 1.30)), closed (latched:
    /// its doorway is wall, `door::passable`) or, the latch released, opened
    /// 90° outward into the garden. (The windows on w-west are no gap in the
    /// wall's footprint.) DOCK first measured C1 on REPLAN's test-only
    /// fixture (`door-exit-2`, the leaf centred in the wall, hinge
    /// (-0.02, 1.30)): the contract's leaf is 0.04 m farther west.
    fn approach_layouts() -> Vec<ApproachFixture> {
        use vigil_contract::door::{leaf_box, DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
        use vigil_nav::shape::Rect;
        let c1 = build().layout;
        let leaf = |a: f32| {
            let b = leaf_box(&c1, PATIO_DOOR_ID, a).expect("the patio door's leaf");
            Rect { c: b.centre, yaw: b.yaw_rad, half: [b.size_m[0] / 2.0, b.size_m[1] / 2.0] }
        };
        let [north, south] = patio_frame();
        let frame = [("C1's frame, north jamb", north), ("C1's frame, south jamb", south)];
        let (closed, open) = (leaf(DOOR_CLOSED_RAD), leaf(DOOR_OPEN_RAD));
        let mut released = c1.clone();
        released.openings.iter_mut().find(|o| o.id == PATIO_DOOR_ID).and_then(|o| o.leaf.as_mut()).expect("the patio door's leaf").closer = DoorCloser::None;
        vec![
            ApproachFixture { name: "B", layout: n07::b_before_c1().layout, extra: vec![] },
            ApproachFixture { name: "C1, leaf closed", layout: c1, extra: [frame.to_vec(), vec![("C1's leaf, closed", closed)]].concat() },
            ApproachFixture { name: "C1, leaf open 90° outward", layout: released, extra: [frame.to_vec(), vec![("C1's leaf, open", open)]].concat() },
        ]
    }

    /// The least gap between a disc of `radius` swept from `a` to `b` and
    /// rectangle `r`, m: the signed distance to a convex shape is convex
    /// along a line, so a ternary search finds its least value.
    fn swept_gap(r: &vigil_nav::shape::Rect, a: [f32; 2], b: [f32; 2], radius: f32) -> f32 {
        let at = |t: f32| r.distance_to([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..100 {
            let (m1, m2) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
            if at(m1) <= at(m2) {
                hi = m2;
            } else {
                lo = m1;
            }
        }
        at(0.0).min(at(1.0)).min(at((lo + hi) / 2.0)) - radius
    }

    /// The robot backs onto its dock straight along the dock's axis, from the
    /// pre-dock point `charge::approach_m` out (vigil-hw
    /// `charge::predock_pose`) to the docking pose, and keeps clear of every
    /// wall piece (cut at its doors) and every item but the dock itself (the
    /// robot backs over the dock's plate by design: the contact test checks
    /// the dock in 3D), and of a fixture's extra obstacles (C1's frame and
    /// leaf), in every fixture of `approach_layouts`. The robot is a disc as
    /// far out as its farthest part (vigil-hw layout, every neck extension,
    /// the bumper band). Two sweeps: its centre anywhere on the line moved up
    /// to `dock_tolerance_m` across; and, wider, from anywhere the navigator
    /// may stop near the pre-dock point (`charge::NAV_GOAL_TOLERANCE_M` along
    /// and across) to within `dock_tolerance_m` of the docking pose. The
    /// nearest, the bed, and every extra obstacle's least gap are printed.
    #[test]
    fn the_reverse_onto_the_dock_clears_every_wall_and_item() {
        use vigil_hw::charge;
        let d = vigil_hw::RobotDesign::DEFAULT;
        let parts = robot_parts(&d);
        let (widest, radius) = parts.iter().map(|(id, s, _)| (*id, s.reach())).fold(("", 0.0f32), |m, p| if p.1 > m.1 { p } else { m });
        assert!(radius >= d.bumper_radius as f32 - 1e-6, "the robot's outline {radius} is inside its bumper band");
        let (tol, goal, length) = (d.dock_tolerance_m as f32, charge::NAV_GOAL_TOLERANCE_M as f32, charge::approach_m(&d) as f32);
        let sweeps = [(format!("±{tol} m across"), 0.0, tol), (format!("from the navigator's ±{goal} m at the pre-dock point to ±{tol} m"), goal, goal)];
        for ApproachFixture { name, layout, extra } in approach_layouts() {
            let dock = layout.furniture.iter().find(|f| f.kind == FurnitureKind::RobotDock).expect("a dock");
            let f = DockFrame::of(dock);
            let to = docking_pose(dock);
            let [u, _] = f.uv([to.x, to.y]);
            let from = f.room([u + length, 0.0]);
            let pre = charge::predock_pose(&d, charge::APARTMENT_DOCK_WALL_FACE, charge::APARTMENT_DOCK_OUTWARD_YAW);
            assert!((from[0] - pre[0] as f32).abs() < 1e-5 && (from[1] - pre[1] as f32).abs() < 1e-5, "{name}: the reverse starts at {from:?}, not vigil-hw's pre-dock point {pre:?}");
            for (sweep, beyond, start_side) in &sweeps {
                let mut gaps = Vec::new();
                for s in [-1.0f32, 0.0, 1.0] {
                    let (a, b) = (f.room([u + length + beyond, s * start_side]), f.room([u, s * tol]));
                    for w in crate::footprint::wall_pieces(&layout) {
                        gaps.push((format!("the wall piece at ({:.2}, {:.2})", w.c[0], w.c[1]), swept_gap(&w, a, b, radius)));
                    }
                    for item in layout.furniture.iter().filter(|i| i.kind != FurnitureKind::RobotDock) {
                        gaps.push((item.id.clone(), swept_gap(&crate::footprint::furniture_rect(item), a, b, radius)));
                    }
                    for (what, r) in &extra {
                        gaps.push((what.to_string(), swept_gap(r, a, b, radius)));
                    }
                }
                gaps.sort_by(|x, y| x.1.total_cmp(&y.1));
                eprintln!("{name}: reversing {length:.4} m from ({:.4}, {:.4}) to ({:.4}, {:.4}) as a {radius:.3} m disc ({widest}), {sweep}:", from[0], from[1], to.x, to.y);
                // The two nearest, then the bed and the extra obstacles, each at its least gap.
                let named = extra.iter().map(|(w, _)| w.to_string()).chain(["bed".to_string()]).collect::<Vec<_>>();
                let mut seen: Vec<&String> = Vec::new();
                for (what, gap) in &gaps {
                    if seen.contains(&what) {
                        continue;
                    }
                    if seen.len() < 2 || named.contains(what) {
                        eprintln!("  {what}: {gap:.3} m");
                    }
                    seen.push(what);
                }
                let into: Vec<_> = gaps.iter().filter(|g| g.1 <= 0.0).collect();
                assert!(into.is_empty(), "{name}, {sweep}: the reverse onto the dock meets {into:#?}");
            }
        }
    }

    /// Rail `id`'s fixing's y.
    fn rail_y(e: &ensuite::Ensuite, id: &str) -> f32 {
        e.fittings.rails.iter().find(|r| r.id == id).unwrap_or_else(|| panic!("no rail {id}")).a[1]
    }

    /// The gap from `area` ([x0, y0, x1, y1]) to the nearest obstacle of
    /// `layout` (`footprint::obstacles`), m: 0 touching, negative inside.
    fn area_gap(layout: &Layout, area: ensuite::Area) -> f32 {
        let r = vigil_nav::shape::Rect { c: [(area[0] + area[2]) / 2.0, (area[1] + area[3]) / 2.0], yaw: 0.0, half: [(area[2] - area[0]) / 2.0, (area[3] - area[1]) / 2.0] };
        crate::footprint::obstacles(layout).iter().map(|o| r.gap(o)).fold(f32::INFINITY, f32::min)
    }

    /// N-07: the en-suite at both placements under decision holds every
    /// sourced dimension (research table R3–R18, `ensuite`'s constants):
    /// the clear room, the WC's centre line, front and transfer space, the
    /// basin's reach and recess, the turning space, the shower area, its
    /// seat and transfer space, the rails, the door; the places derived from
    /// the fixtures lie where the fixtures put them.
    #[test]
    fn the_en_suite_meets_its_sourced_dimensions_at_both_placements() {
        use ensuite::*;
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        for option in EnsuiteOption::ALL {
            let e = ensuite(option.clear_sw());
            let a = build_option(option);
            let l = &a.layout;
            let p = a.places;
            let f = |id: &str| l.furniture.iter().find(|x| x.id == id).unwrap_or_else(|| panic!("{option:?}: no {id}")).clone();
            let c = e.fittings.clear;
            let at = format!("{option:?}");
            // R3, R6: 2.50 x 2.40 m clear, 6.0 m2 (at least 3.5).
            assert!(near(c[2] - c[0], 2.50) && near(c[3] - c[1], 2.40), "{at}: clear {c:?}");
            assert!((c[2] - c[0]) * (c[3] - c[1]) >= 3.5);
            // The door in the 2400 mm wall (w-bed-east), at least 800 mm clear (R13), with its zone.
            let door = l.openings.iter().find(|o| o.id == "door-bath").unwrap();
            assert!(door.wall_id == "w-bed-east" && door.width_m >= 0.80, "{at}: {door:?}");
            assert!(door.offset_m >= c[1] && door.offset_m + door.width_m <= c[3], "{at}: the door within the room's west wall");
            let zone = &l.zones.iter().find(|z| z.id == "bath-door").unwrap().polygon;
            assert!(zone.iter().all(|q| q[1] >= door.offset_m - 1e-5 && q[1] <= door.offset_m + door.width_m + 1e-5));
            // The WC: facing east, its back on the cistern duct, its centre line
            // 500 mm off the basin duct's face (R7), its front 750 mm off the wall behind (R9).
            let wc = f("toilet");
            assert!(wc.seat_facing_rad().cos() > 0.999, "{at}: the WC faces {}", wc.seat_facing_rad());
            let duct_face = c[1] + BASIN_DUCT_M;
            assert!(near(wc.position[1] - duct_face, 0.50), "{at}: centre line {:.3} m from the side wall", wc.position[1] - duct_face);
            let (wc_back, wc_front) = (wc.position[0] - wc.size_m[1] / 2.0, wc.position[0] + wc.size_m[1] / 2.0);
            assert!(near(wc_front - c[0], 0.75) && near(wc_back - c[0], CISTERN_DUCT_M), "{at}: back {wc_back}, front {wc_front}");
            // Its transfer space, 1.0 m at least from the centre line, clear to the back wall (R8).
            let t = e.fittings.wc_transfer;
            assert!(t[3] - wc.position[1] >= 1.0 && near(t[0], c[0]) && near(t[2], wc_front), "{at}: transfer {t:?}");
            assert!(area_gap(l, t) >= -1e-4, "{at}: something in the WC's transfer space ({:.3} m)", area_gap(l, t));
            // The basin: its near edge 140-160 mm beyond the WC's front (R11), set back 200 mm
            // in its recess, its back on the south wall.
            let sink = f("sink");
            let basin_x0 = sink.position[0] - sink.size_m[0] / 2.0;
            assert!((0.14..=0.16).contains(&(basin_x0 - wc_front + 1e-5)), "{at}: {:.3} m beyond the WC's front", basin_x0 - wc_front);
            assert!(near(sink.position[1] - sink.size_m[1] / 2.0, c[1]) && near(duct_face - c[1], 0.20));
            assert!(near(sink.size_m[2], BASIN_RIM_M) && near(TOILET_SEAT_M, 0.48));
            // The turning space (R10): 1.5 x 1.5 m in the clear room, clear of
            // every obstacle, of the shower and of the door's swing (the door
            // opens outward, R14: its leaf never enters the room). A basin may
            // project at most 0.3 m into it: this one is outside it.
            let tu = e.fittings.turning;
            assert!(near(tu[2] - tu[0], 1.5) && near(tu[3] - tu[1], 1.5) && tu[0] >= c[0] - 1e-5 && tu[3] <= c[3] + 1e-5, "{at}: turning {tu:?}");
            let into = |a: Area, b: Area| [(a[2].min(b[2]) - a[0].max(b[0])).max(0.0), (a[3].min(b[3]) - a[1].max(b[1])).max(0.0)];
            let basin = [basin_x0, sink.position[1] - sink.size_m[1] / 2.0, basin_x0 + sink.size_m[0], sink.position[1] + sink.size_m[1] / 2.0];
            let basin_in = into(basin, tu);
            assert!(basin_in[0].min(basin_in[1]) <= 0.3, "{at}: the basin {basin_in:?} into the turning space");
            let obstacles: Vec<_> = crate::footprint::obstacles(l).into_iter().filter(|o| (o.c[0] - sink.position[0]).hypot(o.c[1] - sink.position[1]) > 1e-4).collect();
            let r = vigil_nav::shape::Rect { c: [(tu[0] + tu[2]) / 2.0, (tu[1] + tu[3]) / 2.0], yaw: 0.0, half: [(tu[2] - tu[0]) / 2.0, (tu[3] - tu[1]) / 2.0] };
            assert!(obstacles.iter().all(|o| r.gap(o) >= -1e-4), "{at}: something but the basin in the turning space");
            // The shower Diagram 24 draws: curtained, 1.2 m along the seat's
            // wall from the room's north-east corner and 1.0 m out, clear, and
            // none of it in the turning space.
            let sh = e.fittings.shower;
            assert!(near(sh[2] - sh[0], 1.0) && near(sh[3] - sh[1], 1.2) && near(sh[2], c[2]) && near(sh[3], c[3]), "{at}: shower {sh:?}");
            assert!(area_gap(l, sh) >= -1e-4, "{at}: something in the shower area");
            let overlap = into(tu, sh);
            assert!(overlap[0] * overlap[1] <= 1e-6, "{at}: the shower {overlap:?} into the turning space");
            assert_eq!(e.fittings.curtain, [[c[2], sh[1]], [sh[0], sh[1]], [sh[0], c[3]]], "{at}: the curtain's track along the shower's open sides");
            let drain = e.fittings.floor_drain;
            assert!(drain[0] > sh[0] && drain[1] > sh[1], "{at}: the drain in the shower");
            // The seat (R16) on the east wall's face, 500 mm from the north wall, 0.65 m out, 0.48 m high;
            // the curtain encloses it and its drop-down rail (5.18(m)).
            let seat = e.fittings.shower_seat;
            assert!(near(seat.centre[0], c[2]) && near(c[3] - seat.centre[1], 0.50) && near(seat.projection_m, 0.65) && near(seat.height_m, 0.48));
            assert!(seat.centre[0] - seat.projection_m >= sh[0] - 1e-5 && rail_y(&e, "shower-drop-down") > sh[1], "{at}: the seat or its rail outside the curtain");
            // Its transfer space (R17) beside it, outside the curtain, clear.
            let st = e.fittings.shower_transfer;
            assert!(near(st[2] - st[0], 0.70) && near(st[3] - st[1], 0.70) && area_gap(l, st) >= -1e-4, "{at}: shower transfer {st:?}");
            assert!(into(st, sh)[1] <= 1e-6 && into(st, tu)[0] * into(st, tu)[1] <= 1e-6, "{at}: the transfer space in the shower or the turning space");
            // The rails (R18, R16).
            let rail = |id: &str| *e.fittings.rails.iter().find(|r| r.id == id).unwrap();
            assert!(near(rail("wc-drop-down").a[1] - wc.position[1], 0.32) && near(rail("wc-vertical").a[1] - wc.position[1], 0.47));
            let side = rail("wc-side");
            assert!(near(side.a[0] - c[0], 0.25) && near(side.b[0] - side.a[0], 0.60) && near(side.a[1], duct_face));
            assert!(near(seat.centre[1] - rail("shower-drop-down").a[1], 0.30));
            // The rails on solid wall: neither WC rail in the doorway.
            assert!(rail("wc-vertical").a[1] < door.offset_m, "{at}: the vertical rail in the doorway");
            // The places from the fixtures (`places_of`).
            assert!(near(p.toilet_seat[0] - wc.position[0], 0.08) && near(p.bathroom_inside[0] - wc.position[0], SEAT_FRONT_M), "{at}: {p:?}");
            assert!(near(p.toilet_yaw, 0.0) && near(p.basin_front[1] - (sink.position[1] + sink.size_m[1] / 2.0), 0.3));
            let inside = |q: [f32; 2]| q[0] > c[0] && q[0] < c[2] && q[1] > c[1] && q[1] < c[3];
            assert!(inside(p.toilet_seat) && inside(p.bathroom_inside) && inside(p.basin_front), "{at}");
        }
    }

    /// N-07, both placements: no two items overlap, none is set into a wall,
    /// nor is the walker at its places (#139), every front is free to its
    /// depth, every door leaf swings clear, and the en-suite, the entry and
    /// the robot's places are reached.
    #[test]
    fn both_placements_leave_nothing_overlapping_and_every_front_free() {
        use crate::footprint::{blocked_fronts, overlapping, swept_leaves};
        for option in EnsuiteOption::ALL {
            let a = build_option(option);
            let found = overlapping(&a.layout, &aid_poses(&a.places));
            assert!(found.is_empty(), "{option:?}: {found:#?}");
            let fronts = blocked_fronts(&a.layout);
            assert!(fronts.is_empty(), "{option:?}: {fronts:#?}");
            let swept = swept_leaves(&a.layout, &aid_poses(&a.places));
            assert!(swept.is_empty(), "{option:?}: {swept:#?}");
            let people = a.map.inflated(0.22);
            let doors_out: Vec<(String, [f32; 2])> = a.exits().into_iter().map(|e| (format!("the door out {}", e.door_id), e.inside)).collect();
            let fixtures = [("the WC".to_string(), a.places.bathroom_inside), ("the basin".to_string(), a.places.basin_front)];
            for (what, q) in fixtures.into_iter().chain(doors_out) {
                let g = people.nearest_free(q).unwrap();
                assert!(vigil_nav::plan(&people, a.places.standing_at_bed, g).is_some(), "{option:?}: no walk to {what}");
            }
            let robot = a.map.inflated(0.27);
            let d = a.places.robot_dock;
            for q in [a.places.robot_wait, a.places.aid_bedside, a.places.walker_start] {
                assert!(vigil_nav::plan(&robot, [d.x, d.y], robot.nearest_free(q).unwrap()).is_some(), "{option:?}: the robot cannot reach {q:?}");
            }
        }
    }

    /// The route-width rule the N-07 measurement applies, m: ADM vol 1
    /// (2015 incorporating 2016 amendments), M4(3), the nearest official
    /// widths for routes inside a resident's rooms: ADM vol 2, which covers a
    /// care home (a "room for residential purposes", Building Regulations
    /// 2010 reg. 2), gives none within rooms, and the Care Inspectorate asks
    /// "sufficient space for wheelchair access with enough width and turning
    /// space for wheelchairs and hoists" without a figure. M4(3) because the
    /// en-suite is ADM's wheelchair-accessible Diagram 24 and the CI asks for
    /// wheelchairs and hoists: 3.24(a), "The minimum clear width of every
    /// hallway, approach or landing is 1050mm", for the way between the
    /// apartment's doors; 3.35(e), "a minimum 1000mm wide clear access zone
    /// to both sides and the foot of the bed and in front of all furniture",
    /// for a route to a seat or fixture. M4(2)'s 2.22(a) 900 mm and 2.25(a)
    /// 750 mm are shown beside them.
    const M43_BETWEEN_ROOMS_M: f32 = 1.05;
    const M43_TO_FURNITURE_M: f32 = 1.00;
    const M42_BETWEEN_ROOMS_M: f32 = 0.90;
    const M42_TO_FURNITURE_M: f32 = 0.75;

    /// N-07's measurement, printed for the engineering review (`cargo test --release
    /// -p vigil-world --lib apartment::tests::n_07 -- --nocapture`): the
    /// apartment before N-07 (`n07::pre_n07`) and the options (B is
    /// `build()`), each room's free floor (1 cm samples off
    /// the walls and the fixed furniture), every route a walker user and the
    /// robot take, with its clear width at its narrowest point against the
    /// rule (`footprint::clear_width`, exact against the walls and the fixed
    /// furniture; the last 0.25 m at each end and 0.15 m about each doorway's
    /// line left out), whether a walker user's pelvis (0.22 m) is routed and
    /// whether the robot (0.27 m) reaches it from its dock. It asserts only
    /// what is measured (the rule is the engineering review's decision).
    #[test]
    fn n_07_free_floor_route_widths_and_robot_reach_of_each_option() {
        use crate::footprint::{clear_width, door_jambs, obstacles};
        let mut apartments = vec![("before N-07".to_string(), pre_n07())];
        apartments.extend(EnsuiteOption::ALL.map(|o| (format!("{o:?}"), build_option(o))));
        let mut today_reach: Option<Vec<bool>> = None;
        for (name, a) in &apartments {
            let l = &a.layout;
            let obs: Vec<_> = obstacles(l);
            let doors = door_jambs(l);
            let free_floor = |r: &Room| {
                let xs = r.polygon.iter().map(|q| q[0]);
                let ys = r.polygon.iter().map(|q| q[1]);
                let (x0, x1) = (xs.clone().fold(f32::MAX, f32::min), xs.fold(f32::MIN, f32::max));
                let (y0, y1) = (ys.clone().fold(f32::MAX, f32::min), ys.fold(f32::MIN, f32::max));
                let mut n = 0usize;
                for i in 0..((x1 - x0) / 0.01) as usize {
                    for j in 0..((y1 - y0) / 0.01) as usize {
                        let q = [x0 + 0.005 + i as f32 * 0.01, y0 + 0.005 + j as f32 * 0.01];
                        n += usize::from(r.contains(q) && obs.iter().all(|o| o.distance_to(q) > 0.0));
                    }
                }
                n as f32 * 1e-4
            };
            let floors: Vec<String> = l.rooms.iter().map(|r| format!("{} {:.2} m2", r.id, free_floor(r))).collect();
            println!("== {name}: free floor {}", floors.join(", "));
            // The obstacles by name: each wall's pieces and each fixed item.
            let mut named: Vec<(String, vigil_nav::shape::Rect)> = Vec::new();
            for w in &l.walls {
                let one = Layout { walls: vec![w.clone()], ..l.clone() };
                named.extend(crate::footprint::wall_pieces(&one).into_iter().map(|r| (w.id.clone(), r)));
            }
            let fixed = |f: &&Furniture| !matches!(f.kind, FurnitureKind::Walker | FurnitureKind::RobotDock);
            named.extend(l.furniture.iter().filter(fixed).map(|f| (f.id.clone(), crate::footprint::furniture_rect(f))));
            // M4(3) 3.35(e)/(h)'s access zones: the clear depth in front of each
            // item with a front (a bed's side and foot), to the nearest wall or
            // other fixed item, at the item's width (1 cm steps, to 1.5 m).
            let mut zones = Vec::new();
            for f in l.furniture.iter().filter(fixed).filter(|f| crate::footprint::front_depth_m(f.kind).is_some()) {
                let r = crate::footprint::furniture_rect(f);
                let [u, v] = r.axes();
                let sides: Vec<(&str, [f32; 2], [f32; 2])> = if f.kind == FurnitureKind::Bed {
                    vec![("side", [-v[0], -v[1]], [r.half[0], r.half[1]]), ("foot", u, [r.half[1], r.half[0]])]
                } else {
                    vec![("front", [-v[0], -v[1]], [r.half[0], r.half[1]])]
                };
                for (which, out, [along, depth0]) in sides {
                    let clear_at = |d: f32| {
                        let c = [r.c[0] + out[0] * (depth0 + d / 2.0), r.c[1] + out[1] * (depth0 + d / 2.0)];
                        let strip = vigil_nav::shape::Rect { c, yaw: out[1].atan2(out[0]) + std::f32::consts::FRAC_PI_2, half: [along, d / 2.0] };
                        named.iter().filter(|(n, _)| *n != f.id && !(f.kind == FurnitureKind::DiningChair && n.as_str() == "table")).all(|(_, o)| strip.gap(o) >= -crate::footprint::WALL_TOL_M)
                    };
                    let depth = (1..=150).map(|k| k as f32 * 0.01).take_while(|&d| clear_at(d)).last().unwrap_or(0.0);
                    zones.push(format!("{} {which} {depth:.2}{}", f.id, if depth >= M43_TO_FURNITURE_M { "" } else if depth >= M42_TO_FURNITURE_M { " (< 1.00)" } else { " (< 0.75)" }));
                }
            }
            println!("  clear depth in front, m (M4(3) 1.00, M4(2) 0.75): {}", zones.join(", "));
            let people = a.map.inflated(0.22);
            let robot = a.map.inflated(0.27);
            let item = |id: &str| l.furniture.iter().find(|f| f.id == id);
            let along = |f: &Furniture, d: f32, ang: f32| [f.position[0] + d * ang.cos(), f.position[1] + d * ang.sin()];
            // Seats as vigil-day takes them: in front, else beside (its 0.3 m side gap).
            let seat = |id: &str| {
                item(id).map(|f| {
                    let face = f.seat_facing_rad();
                    let side = f.size_m[0] / 2.0 + 0.3;
                    [along(f, SEAT_FRONT_M, face), along(f, side, face + std::f32::consts::FRAC_PI_2), along(f, side, face - std::f32::consts::FRAC_PI_2)]
                        .into_iter()
                        .find(|&q| people.free_at(q))
                        .unwrap_or_else(|| people.nearest_free(along(f, SEAT_FRONT_M, face)).unwrap())
                })
            };
            let p = a.places;
            let bedroom_door = [4.5 - WALL_T / 2.0 - 0.25, 0.95];
            let living_door = [4.5 + WALL_T / 2.0 + 0.25, 0.95];
            let mut routes: Vec<(&str, [f32; 2], Option<[f32; 2]>, bool)> = vec![
                ("door to door (bedroom door to the corridor entry)", living_door, Some(p.entry_door), true),
                ("to the bed edge (bedroom door to its standing point)", bedroom_door, Some(p.standing_at_bed), false),
                ("bed to the armchair", p.standing_at_bed, seat("armchair"), false),
                ("bed to the sofa", p.standing_at_bed, seat("sofa"), false),
                ("bed to the dining chair", p.standing_at_bed, seat("dining-chair"), false),
                ("bed to the en-suite (the WC)", p.standing_at_bed, Some(p.bathroom_inside), false),
                ("WC to the basin", p.bathroom_inside, Some(p.basin_front), false),
            ];
            let mut reach = Vec::new();
            for (what, from, to, between_rooms) in routes.drain(..) {
                let Some(to) = to else {
                    println!("  {what}: none (no such item)");
                    reach.push(false);
                    continue;
                };
                let (rule3, rule2) = if between_rooms { (M43_BETWEEN_ROOMS_M, M42_BETWEEN_ROOMS_M) } else { (M43_TO_FURNITURE_M, M42_TO_FURNITURE_M) };
                let routed = |g: &Grid| g.nearest_free(from).zip(g.nearest_free(to)).and_then(|(s, t)| vigil_nav::plan(g, s, t)).is_some();
                // A seat's or fixture's own approach (its standing spot is
                // SEAT_FRONT_M from its centre) is its access zone, below.
                let ends = if between_rooms { 0.25 } else { SEAT_FRONT_M };
                // Twice: with the doorways (a door's jambs bound it there: its
                // width, ADM Table 2's rule), and away from them (0.45 m about
                // each door's line), the route's own narrowest point.
                let measure = |door_m: f32| match clear_width(&obs, &doors, from, to, ends, door_m) {
                    Some((w, q)) => {
                        let mut by: Vec<&str> = named.iter().filter(|(_, r)| r.distance_to(q) <= w / 2.0 + 0.03).map(|(n, _)| n.as_str()).collect();
                        by.dedup();
                        let between = if by.len() == 1 { format!("the doorway in {}", by[0]) } else { by.join(" and ") };
                        format!(
                            "{w:.2} m at ({:.2}, {:.2}), {between}: M4(3) {rule3:.2} {}, M4(2) {rule2:.2} {}",
                            q[0],
                            q[1],
                            if w >= rule3 { "met" } else { "NOT met" },
                            if w >= rule2 { "met" } else { "NOT met" }
                        )
                    }
                    None => "nothing left to measure".to_string(),
                };
                let width = format!("narrowest {}; away from the doorways {}", measure(0.0), measure(0.45));
                let d = p.robot_dock;
                let from_dock = robot.nearest_free(to).and_then(|t| vigil_nav::plan(&robot, [d.x, d.y], t)).is_some();
                let yes = |b: bool| if b { "yes" } else { "NO" };
                println!("  {what}: {width}; walker user (0.22 m) routed: {}; robot (0.27 m) from its dock: {}", yes(routed(&people)), yes(from_dock));
                reach.push(from_dock);
            }
            match &today_reach {
                None => today_reach = Some(reach),
                Some(t) => {
                    let lost: Vec<usize> = t.iter().zip(&reach).enumerate().filter(|(_, (a, b))| **a && !**b).map(|(i, _)| i).collect();
                    println!("  the robot reaches every place it reaches before N-07: {}", if lost.is_empty() { "yes".to_string() } else { format!("NO (routes {lost:?})") });
                }
            }
        }
        assert!(today_reach.is_some());
    }

    /// The doors' leaves (docs/RESIDENTS.md "Fire doors"): the en-suite's
    /// door has no closer (the apartment's one varied leaf), the entry door
    /// a self-closer (a free-swing closer left open for a walking-aid
    /// user) and swings into the living room, the patio door is latched and
    /// opens outward; the bedroom's door to the living room has none
    /// [D]. The layout passes `check_leaves`.
    #[test]
    fn every_door_out_has_a_closer_and_the_en_suites_is_the_one_varied_leaf() {
        use vigil_contract::door::{check_leaves, rest_rad, varied_leaf, OUTSIDE};
        let a = build();
        let leaf = |id: &str| a.layout.openings.iter().find(|o| o.id == id).unwrap_or_else(|| panic!("no {id}")).leaf.clone();
        assert_eq!(leaf(BATH_DOOR_ID).map(|l| l.closer), Some(DoorCloser::None));
        let entry = leaf(ENTRY_DOOR_ID).expect("the entry door's leaf");
        assert_eq!((entry.closer, entry.hinge, entry.swings_into.as_str()), (DoorCloser::SelfClosing, HingeEnd::Start, "living"));
        let patio = leaf(PATIO_DOOR_ID).expect("the patio door's leaf");
        assert_eq!((patio.closer, patio.hinge, patio.swings_into.as_str()), (DoorCloser::Latched, HingeEnd::Start, OUTSIDE));
        assert!(leaf("door-living").is_none(), "the bedroom's door to the living room is leafless [D]");
        assert_eq!(varied_leaf(&a.layout, "").unwrap().map(|o| o.id.as_str()), Some(BATH_DOOR_ID));
        assert_eq!(check_leaves(&a.layout), Ok(()));
        for (walker, closer, rest) in [(false, DoorCloser::SelfClosing, 0.0), (true, DoorCloser::FreeSwing { left_rad: ENTRY_LEFT_OPEN_RAD }, ENTRY_LEFT_OPEN_RAD)] {
            let b = build_for(walker);
            let e = b.layout.openings.iter().find(|o| o.id == ENTRY_DOOR_ID).and_then(|o| o.leaf.clone()).unwrap();
            assert_eq!((e.closer, rest_rad(&e, false), rest_rad(&e, true)), (closer, Some(rest), Some(rest)));
            let same = (b.map.w, b.map.h) == (a.map.w, a.map.h) && (0..a.map.h).all(|j| (0..a.map.w).all(|i| b.map.occupied((i, j)) == a.map.occupied((i, j))));
            assert!(same, "the closer changes no grid");
        }
        // The entry door's leaf, swung 0-90 degrees into the living room,
        // keeps clear of every item (its sweep, sampled every degree).
        for k in 0..=90 {
            let b = vigil_contract::door::leaf_box(&a.layout, ENTRY_DOOR_ID, (k as f32).to_radians()).unwrap();
            let r = vigil_nav::shape::Rect { c: b.centre, yaw: b.yaw_rad, half: [b.size_m[0] / 2.0, b.size_m[1] / 2.0] };
            for f in a.layout.furniture.iter().filter(|f| !f.movable) {
                let g = r.gap(&crate::footprint::furniture_rect(f));
                assert!(g >= 0.0, "the entry door's leaf at {k} degrees is {:.3} m into {}", -g, f.id);
            }
        }
    }

    /// ADO (2021) Appendix D's equivalent area of a side-hung window, m²:
    /// Tables D3 (opening angle 30°, p. 26) and D9 (90°, p. 29), the rows h
    /// 1.25 and 1.5 m and the columns w 0.5, 0.75 and 1.0 m, interpolated
    /// linearly in w and h [D: ADO gives no rule between its rows and
    /// columns]; None outside those (REPLAN's, 2026-11-15).
    fn ado_equivalent_area(w: f32, h: f32, angle_deg: u32) -> Option<f32> {
        let table: [[f32; 3]; 2] = match angle_deg {
            30 => [[0.38, 0.60, 0.80], [0.45, 0.68, 0.96]],
            90 => [[0.53, 0.83, 1.10], [0.64, 0.96, 1.33]],
            _ => return None,
        };
        let (ws, hs) = ([0.5f32, 0.75, 1.0], [1.25f32, 1.5]);
        if !(ws[0]..=ws[2]).contains(&w) || !(hs[0]..=hs[1]).contains(&h) {
            return None;
        }
        let i = if w <= ws[1] { 0 } else { 1 };
        let tw = (w - ws[i]) / (ws[i + 1] - ws[i]);
        let th = (h - hs[0]) / (hs[1] - hs[0]);
        let row = |r: usize| table[r][i] + (table[r][i + 1] - table[r][i]) * tw;
        Some(row(0) + (row(1) - row(0)) * th)
    }

    /// N-13's C1 as built (docs/RESIDENTS.md "The patio door"): the patio
    /// door, its frame and leaf, the bedroom's two windows, the dock and the
    /// robot beside them, and the routes. REPLAN's checks (2026-11-15) as
    /// landing checks, the robot swept as its bumper band (vigil-hw
    /// `RobotDesign::bumper_radius`, 0.240 m), not its 0.23 m base. Printed
    /// (`--nocapture`); asserted where a rule or a design choice is checked.
    /// - The door: y 0.40–1.30 on w-west, 0.90 m clear, 2.05 m high; its leaf
    ///   (vigil-contract `door::leaf_box`, hinged on the north jamb at the
    ///   outer face, opening outward) swung 0–90° in 1° steps never reaches
    ///   the bedroom's face (x 0.06).
    /// - The frame (`patio_frame`): nothing overlaps it (every item, the
    ///   walker at its places); at least 0.05 m from the dock and the lamp [D].
    /// - The windows on w-west: clear of the frame and the north wall's face,
    ///   nothing in front of them above the sill; against ADO (2021) Table 1.2
    ///   (p. 6: west, moderate risk, no cross-ventilation, at most 11 % of the
    ///   bedroom's floor glazed), Table 1.4 (p. 7: bedroom free area at least
    ///   4 %; ADO's equivalent area at 30°, both windows open securely at
    ///   night with the ADO 3.7 measure [D], neither alone enough) and ADF vol
    ///   1 Table 1.4 (p. 11: purge openings at least 1/20 of the floor; the
    ///   patio door, an external door, counts).
    /// - The robot: docked (`docking_pose`, vigil-hw `charge`), and its
    ///   straight reverse onto it from `charge::approach_m` out (the dock's
    ///   contact and approach tests sweep it wider) in 1 mm steps: the least gap of the bumper disc to
    ///   the doorway, the frame, the leaf closed and open and w-west's wall
    ///   piece north of the door; docked, its plan overlap with the
    ///   dock's footprint (by design over the 12 mm plate).
    /// - The grids: with the leaf closed (latched: `door::passable`), the
    ///   apartment's grid is the grid of the same plan without the opening,
    ///   cell for cell; against B before C1, only the lamp's cells differ.
    /// - The routes: the robot's and on foot on that grid; with the latch
    ///   released and the leaf open 90° in the garden, the robot's routes
    ///   keep out of the doorway and the way to the garden is at least
    ///   0.84 m wide in the doorway and 1.05 m away from it (the
    ///   engineering review's rule: ADM vol 1 M4(3) 3.22(f), 3.24(a)).
    #[test]
    fn c1_the_patio_door_windows_dock_reverse_and_routes() {
        use crate::footprint::{blocked_fronts, clear_width, door_jambs, furniture_rect, named_obstacles, obstacles, overlapping};
        use vigil_contract::door::{leaf_box, DOOR_OPEN_RAD};
        use vigil_nav::shape::Rect;
        let a = build();
        let l = &a.layout;
        let p = a.places;
        let found = overlapping(l, &aid_poses(&p));
        assert!(found.is_empty(), "{found:#?}");
        let fronts = blocked_fronts(l);
        assert!(fronts.is_empty(), "{fronts:#?}");
        let door = l.openings.iter().find(|o| o.id == PATIO_DOOR_ID).expect("the patio door");
        let west = l.walls.iter().find(|w| w.id == "w-west").unwrap();
        let y_of = |s: f32| west.a[1] - s;
        let (dy0, dy1) = (y_of(door.offset_m + door.width_m), y_of(door.offset_m));
        assert!((dy0 - PATIO_Y_M[0]).abs() < 1e-5 && (dy1 - PATIO_Y_M[1]).abs() < 1e-5 && door.kind == OpeningKind::Door && door.height_m == 2.05, "{door:?}");
        let face = WALL_T / 2.0;
        let as_rect = |b: vigil_contract::door::LeafBox| Rect { c: b.centre, yaw: b.yaw_rad, half: [b.size_m[0] / 2.0, b.size_m[1] / 2.0] };
        let closed = leaf_box(l, PATIO_DOOR_ID, 0.0).unwrap();
        let hinge = closed.hinge;
        println!("C1: the patio door on w-west, y {dy0:.2}-{dy1:.2} ({:.2} m clear, {:.2} m high); its leaf {:.2} x {:.2} m, hinged at ({:.3}, {:.3}) (the outer face, the contract's swing-side face)", door.width_m, door.height_m, door.width_m, DOOR_LEAF_T_M, hinge[0], hinge[1]);
        // The leaf's swing, closed to 90 degrees outward.
        let swing: Vec<[f32; 2]> = (0..=90).flat_map(|d| leaf_box(l, PATIO_DOOR_ID, (d as f32).to_radians()).unwrap().corners()).collect();
        let east = swing.iter().map(|q| q[0]).fold(f32::MIN, f32::max);
        let out = swing.iter().map(|q| q[0]).fold(f32::MAX, f32::min);
        println!("C1: the leaf swung 0-90 degrees outward: its easternmost point x {east:.3}, the bedroom's face x {face:.2} ({:.3} m clear); it reaches x {out:.3} into the garden", face - east);
        assert!(east < face, "the leaf sweeps the bedroom");
        // The windows along w-west, and what stands against the wall below them.
        let windows: Vec<&Opening> = ["win-bedroom", "win-bedroom-2"].iter().map(|id| l.openings.iter().find(|o| o.id == *id).expect("a bedroom window")).collect();
        let wall_face_n = west.a[1] - WALL_T / 2.0;
        let span_y = |r: &Rect| [-1.0f32, 1.0].map(|s| r.c[1] + s * (r.half[0] * r.yaw.sin().abs() + r.half[1] * r.yaw.cos().abs()));
        let against: Vec<(&Furniture, Rect)> = l.furniture.iter().map(|f| (f, furniture_rect(f))).filter(|(_, r)| r.distance_to([face, r.c[1]]) < 0.6).collect();
        for win in &windows {
            assert_eq!(win.wall_id, "w-west");
            let (wy0, wy1) = (y_of(win.offset_m + win.width_m), y_of(win.offset_m));
            let mut row = vec![format!("the door's frame (to y {:.2}) {:.3} m", dy1 + PATIO_FRAME_BEYOND_M, wy0 - (dy1 + PATIO_FRAME_BEYOND_M)), format!("the north wall's face {:.3} m", wall_face_n - wy1)];
            for (f, r) in &against {
                let [y0, y1] = span_y(r);
                let along = (y0 - wy1).max(wy0 - y1);
                if along < 0.5 {
                    row.push(format!("{} (y {y0:.3}-{y1:.3}, {:.2} m high) {}", f.id, f.size_m[2], if along > 0.0 { format!("{along:.3} m beside it") } else { format!("under it, {:.2} m below the sill", win.sill_m - f.size_m[2]) }));
                    assert!(along > -1e-4 || f.size_m[2] < win.sill_m, "{} stands in front of {}", f.id, win.id);
                }
            }
            println!("C1: {} on w-west, y {wy0:.3}-{wy1:.3} ({:.3} m wide, sill {:.2} m, {:.2} m high): {}", win.id, win.width_m, win.sill_m, win.height_m, row.join("; "));
            assert!(wy0 > dy1 + PATIO_FRAME_BEYOND_M - 1e-4 && wy1 <= wall_face_n + 1e-4, "{} against the frame or the north wall", win.id);
            assert_eq!((win.sill_m, win.height_m), (0.8, 1.3));
        }
        // The windows against ADO and ADF vol 1: the bedroom's floor to the
        // inside faces of its walls (ADO Appendix A).
        let bedroom = l.rooms.iter().find(|r| r.id == "bedroom").unwrap();
        let (xs, ys): (Vec<f32>, Vec<f32>) = bedroom.polygon.iter().map(|q| (q[0], q[1])).unzip();
        let span = |v: &[f32]| v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min);
        let floor = (span(&xs) - WALL_T) * (span(&ys) - WALL_T);
        let (cap, night_min, purge_min) = (0.11 * floor, 0.04 * floor, floor / 20.0);
        let opening_area: f32 = windows.iter().map(|o| o.width_m * o.height_m).sum();
        let eq30 = |set: &[&Opening]| -> f32 { set.iter().map(|o| ado_equivalent_area(o.width_m, o.height_m, 30).expect("within ADO's table")).sum() };
        let (w1, w2, both) = (eq30(&windows[..1]), eq30(&windows[1..]), eq30(&windows));
        let patio_area = door.width_m * door.height_m;
        println!(
            "C1: the bedroom's floor {floor:.3} m2 inside its walls. Glazing (the windows' openings, the frames not modelled) {opening_area:.3} m2 against ADO Table 1.2's 11 % {cap:.3} m2: {}. ADO's equivalent area at 30 deg (Tables D3) W1 {w1:.3}, W2 {w2:.3}, both {both:.3} m2 against ADO Table 1.4's bedroom 4 % {night_min:.3} m2: both {}, W1 alone {}, W2 alone {} (ADO 3.6: at night only what opens securely counts; both have the ADO 3.7 secure measure [D], not modelled in the scene). Purge (ADF vol 1 Table 1.4, 1/20 = {purge_min:.3} m2): the patio door {patio_area:.3} (its leaf solid) + the windows {opening_area:.3} = {:.3} m2: {}",
            if opening_area <= cap { "within" } else { "OVER" },
            if both >= night_min { "meets it" } else { "FAILS" },
            if w1 >= night_min { "meets it" } else { "fails" },
            if w2 >= night_min { "meets it" } else { "fails" },
            patio_area + opening_area,
            if patio_area + opening_area >= purge_min { "met" } else { "NOT met" }
        );
        assert!(opening_area <= cap && both >= night_min && w1 < night_min && w2 < night_min && patio_area + opening_area >= purge_min);
        // The frame: its no-overlap row, the dock and the lamp.
        let frames = patio_frame();
        let dock_item = l.furniture.iter().find(|f| f.kind == FurnitureKind::RobotDock).unwrap();
        for (jamb, f) in ["north", "south"].iter().zip(frames) {
            let mut row: Vec<(String, f32)> = l.furniture.iter().map(|x| (x.id.clone(), f.gap(&furniture_rect(x)))).collect();
            row.extend(aid_poses(&p).into_iter().map(|(w, pose)| (format!("the walker {w}"), f.gap(&crate::footprint::aid_rect(pose)))));
            row.sort_by(|a, b| a.1.total_cmp(&b.1));
            let near: Vec<String> = row.iter().take(4).map(|(n, g)| format!("{n} {g:.3} m")).collect();
            println!("C1: the frame's {jamb} jamb, x {:.2}-{:.2}, y {:.2}-{:.2}: nearest {}", f.c[0] - f.half[0], f.c[0] + f.half[0], f.c[1] - f.half[1], f.c[1] + f.half[1], near.join(", "));
            assert!(row.iter().all(|(_, g)| *g >= 0.0), "{jamb} frame overlaps: {row:?}");
            let lamp = row.iter().find(|(n, _)| n == "lamp").map(|r| r.1).unwrap();
            assert!(lamp >= 0.05 - 1e-4, "the lamp {lamp:.3} m from the frame");
        }
        let dock_gap = furniture_rect(dock_item).gap(&frames[0]);
        println!("C1: the dock (y {:.3}-{:.3}) {dock_gap:.3} m from the frame", dock_item.position[1] - dock_item.size_m[0] / 2.0, dock_item.position[1] + dock_item.size_m[0] / 2.0);
        assert!(dock_gap >= 0.05 - 1e-4, "the frame within 0.05 m of the dock");
        // The robot: its bumper band, docked today and on CHARGE's reverse.
        let radius = vigil_hw::RobotDesign::DEFAULT.bumper_radius as f32;
        let doorway = Rect::segment([0.0, dy1], [0.0, dy0], WALL_T);
        let jamb_north = Rect::segment([0.0, west.a[1]], [0.0, dy1], WALL_T);
        let (closed_r, open_r) = (as_rect(closed), as_rect(leaf_box(l, PATIO_DOOR_ID, DOOR_OPEN_RAD).unwrap()));
        let names = ["the doorway", "the frame", "the leaf closed", "the leaf open", "w-west's wall piece"];
        let gaps = |c: [f32; 2]| [doorway.disc_gap(c, radius), frames[0].disc_gap(c, radius).min(frames[1].disc_gap(c, radius)), closed_r.disc_gap(c, radius), open_r.disc_gap(c, radius), jamb_north.disc_gap(c, radius)];
        let show = |g: [f32; 5]| names.iter().zip(g).map(|(n, v)| format!("{n} {v:.3} m")).collect::<Vec<_>>().join(", ");
        // Docked (`places_of`: vigil-hw `charge::docking_pose` at the dock),
        // and the straight reverse onto it from the pre-dock point
        // `charge::approach_m` out along the dock's axis, in 1 mm steps.
        let d = p.robot_dock;
        assert!((d.x - 0.3881).abs() < 1e-3 && (d.y - 1.70).abs() < 1e-4 && d.yaw.abs() < 1e-5, "the docking pose {d:?}");
        let length = vigil_hw::charge::approach_m(&vigil_hw::RobotDesign::DEFAULT) as f32;
        let (x_end, x_start, y) = (d.x, d.x + length, d.y);
        let mut least = [f32::INFINITY; 5];
        let mut k = 0;
        while x_start - k as f32 * 0.001 >= x_end - 1e-6 {
            for (m, g) in least.iter_mut().zip(gaps([x_start - k as f32 * 0.001, y])) {
                *m = m.min(g);
            }
            k += 1;
        }
        let into_dock = furniture_rect(dock_item).disc_gap([x_end, y], radius);
        println!(
            "C1: the reverse onto the dock ({length:.4} m), x {x_start:.4} -> {x_end:.4} at y {y:.4}, {k} steps of 1 mm, the bumper band r {radius:.3}: least {}; docked, the bumper disc and the dock's footprint {into_dock:+.3} m",
            show(least)
        );
        assert!(least.iter().all(|g| *g > 0.0), "the reverse comes into the doorway, the frame, the leaf or the wall: {least:?}");
        // The grids: the leaf closed is the plan without the opening; B's but for the lamp.
        let mut no_opening = l.clone();
        no_opening.openings.retain(|o| o.id != PATIO_DOOR_ID);
        let sealed = rasterise(&no_opening);
        let b = n07::b_before_c1();
        let differ = |g: &Grid, h: &Grid| {
            assert!(g.origin == h.origin && g.res == h.res && (g.w, g.h) == (h.w, h.h), "the grids' frames");
            (0..g.h).flat_map(|j| (0..g.w).map(move |i| (i, j))).filter(|&c| g.occupied(c) != h.occupied(c)).count()
        };
        let (n_sealed, n_b) = (differ(&a.map, &sealed), differ(&a.map, &b.map));
        let mut b_lamp = b.layout.clone();
        b_lamp.furniture.iter_mut().find(|f| f.id == "lamp").unwrap().position = LAMP_AT;
        // B's record predates the notch wall's move into the apartment
        // (CAREHOME's (c)), which C1 did not change: compare with it there too.
        b_lamp.walls.extend(a.layout.walls.iter().filter(|w| w.id == NOTCH_WALL_ID).cloned());
        let n_b_lamp = differ(&a.map, &rasterise(&b_lamp));
        println!("C1, the leaf closed: {n_sealed} cells of the apartment's grid differ from the plan's without the opening; {n_b} from B's before C1 (the lamp moved), {n_b_lamp} from B's with its lamp moved too");
        assert_eq!((n_sealed, n_b_lamp), (0, 0));
        let (people, robot) = (a.map.inflated(0.22), a.map.inflated(crate::nav_map::ROBOT_PLANNING_RADIUS_M));
        for q in [p.robot_wait, p.aid_bedside, p.walker_start] {
            assert!(vigil_nav::plan(&robot, robot.nearest_free([d.x, d.y]).unwrap(), robot.nearest_free(q).unwrap()).is_some(), "closed: the robot to {q:?}");
        }
        for q in [p.bathroom_inside, people.nearest_free(p.entry_door).unwrap()] {
            assert!(vigil_nav::plan(&people, p.standing_at_bed, q).is_some(), "closed: on foot to {q:?}");
        }
        let garden = [-0.25f32, (dy0 + dy1) / 2.0];
        assert!(vigil_nav::plan(&people, p.standing_at_bed, garden).is_none(), "closed: a walk to the garden");
        // The latch released (the fire alarm, test only) and the leaf open in the garden.
        let mut released = l.clone();
        released.openings.iter_mut().find(|o| o.id == PATIO_DOOR_ID).unwrap().leaf.as_mut().unwrap().closer = DoorCloser::None;
        let mut ajar = rasterise(&released);
        ajar.fill_box(open_r.c, [2.0 * open_r.half[0], 2.0 * open_r.half[1]], open_r.yaw);
        let robot = ajar.inflated(crate::nav_map::ROBOT_PLANNING_RADIUS_M);
        let dock = robot.nearest_free([d.x, d.y]).unwrap();
        for (what, q) in [("the wait point", p.robot_wait), ("the bedside", p.aid_bedside), ("the walker's parking", p.walker_start)] {
            let q = robot.nearest_free(q).unwrap();
            for (leg, path) in [("out", vigil_nav::plan(&robot, dock, q)), ("back", vigil_nav::plan(&robot, q, dock))] {
                let path = path.unwrap_or_else(|| panic!("open: no robot route {leg} to {what}"));
                let near = path.iter().map(|&c| doorway.distance_to(c)).fold(f32::INFINITY, f32::min);
                let west_most = path.iter().map(|c| c[0]).fold(f32::INFINITY, f32::min);
                println!("C1, the latch released and the leaf open: the robot {leg} between its dock and {what}: {} waypoints, its centre at least {near:.3} m from the doorway, westmost x {west_most:.3}", path.len());
                assert!(west_most > face, "open: the robot's route {leg} to {what} enters the doorway");
            }
        }
        assert!(vigil_nav::plan(&ajar.inflated(0.22), p.standing_at_bed, garden).is_some(), "open: no walk to the garden");
        // The way out to the garden, the bedroom's other doors shut (its
        // maximin route could otherwise leave by them and come round outside).
        let mut only_patio = released.clone();
        only_patio.openings.retain(|o| !matches!(o.id.as_str(), "door-living" | "door-entry"));
        let doors = door_jambs(&only_patio);
        let named = named_obstacles(&only_patio);
        let mut obs = obstacles(&only_patio);
        obs.push(open_r);
        obs.extend(frames);
        let by = |q: [f32; 2], w: f32| {
            let mut n: Vec<&str> = named.iter().filter(|(_, r)| r.distance_to(q) <= w / 2.0 + 0.03).map(|(n, _)| n.as_str()).collect();
            n.dedup();
            n.join(" and ")
        };
        let widths: Vec<(f32, [f32; 2])> = [0.0f32, 0.45].iter().map(|&door_m| clear_width(&obs, &doors, p.standing_at_bed, garden, 0.25, door_m).expect("a way to the garden")).collect();
        println!(
            "C1, the leaf open: the way from the bed's standing point to the garden ({:.2}, {:.2}), the lamp at ({:.2}, {:.2}): in the doorway {:.2} m at ({:.2}, {:.2}) by {}, away from the doorways {:.2} m at ({:.2}, {:.2}) by {} (the rule: 0.84 / 1.05 m)",
            garden[0], garden[1], LAMP_AT[0], LAMP_AT[1], widths[0].0, widths[0].1[0], widths[0].1[1], by(widths[0].1, widths[0].0), widths[1].0, widths[1].1[0], widths[1].1[1], by(widths[1].1, widths[1].0)
        );
        assert!(widths[0].0 >= 0.84 - 1e-4 && widths[1].0 >= 1.05 - 1e-4, "the way to the garden: {widths:?}");
    }
}
