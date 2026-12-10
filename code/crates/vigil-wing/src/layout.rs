//! The wing's floor plan [D]: eight standard apartments (vigil-world's
//! apartment, unchanged) along a central corridor, four per side; the east
//! row is turned by π so every entry door opens onto the corridor. A south
//! block holds the utility room, the entrance hall and the staff room; a
//! north block at the corridor head holds the dining room, the lounge and
//! the nurse station.
//!
//! Dimensions: the corridor is 2.4 m clear [D], above Approved Document M
//! vol 2 3.14(b)'s 1200 mm and the 1800 mm below which 3.14(c) asks for
//! passing places for wheelchair users (p. 31), and above Approved Document
//! B vol 2 Table 2.3's escape-route widths (p. 19: 750 mm for up to 60
//! people, 1050 mm for up to 220), so a bed or two wheelchairs pass. Doors
//! to shared rooms are ≥ 0.9 m, above ADM vol 2 Table 2's minimum effective
//! clear widths (800 mm straight on, 825 mm at right angles to a route at
//! least 1200 mm wide) [D]. Room sizes are [D].
//!
//! Fire doors (docs/RESIDENTS.md "Fire doors"): each apartment's entry door
//! is a self-closing fire door (vigil-world `apartment::entry_closer`; a
//! free-swing closer for a walking-aid user), and the corridor is closed at
//! both ends by compartment walls (`compartment_walls`), each with a fire
//! door to the entrance hall or the lounge, so travel from every apartment
//! door is in two directions, to either.

use crate::grid::rasterise;
use crate::placement::Placement;
use core::f32::consts::{FRAC_PI_2, PI};
use vigil_contract::*;
use vigil_nav::Grid;
use vigil_world::apartment::{self, Apartment, Places, WallFunction};

/// Footprint of the standard apartment in its own frame (checked in tests).
pub const APT_SPAN: [f32; 2] = [8.5, 4.72];
/// Corridor clear width, metres [D, above ADM vol 2 and ADB vol 2 Table 2.3, see module docs].
pub const CORRIDOR_W: f32 = 2.4;
/// Solid core between neighbouring apartments, metres [D].
pub const PARTY_GAP: f32 = 0.2;
pub const PER_SIDE: usize = 4;
/// Depth of the south (utility, entrance, staff room) and north (dining,
/// lounge, nurse station) blocks, metres [D].
pub const SOUTH_D: f32 = 6.0;
pub const NORTH_D: f32 = 8.0;
const WALL_T: f32 = 0.12;

/// The standard apartment's footprint and its corridor-side notch (the
/// corner no room takes, closed by a wall), in its own frame, from its
/// walls: the span is their extent; the notch starts at w-living-north's
/// west end, at its line (x 7.12–8.5, y 2.2–4.72 since the en-suite of N-07).
fn span_and_notch(apt: &Apartment) -> ([f32; 2], [f32; 2]) {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in apt.layout.walls.iter().flat_map(|w| [w.a, w.b]) {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    assert!(lo == [0.0, 0.0], "the apartment's walls start at its origin: {lo:?}");
    let w = apt.layout.walls.iter().find(|w| w.id == "w-living-north").expect("the apartment's w-living-north");
    (hi, [w.a[0].min(w.b[0]), w.a[1]])
}

/// One apartment slot: number, id, where it sits, and its places in wing coordinates.
#[derive(Clone, Debug)]
pub struct AptSlot {
    pub number: u32,
    pub id: String,
    pub placement: Placement,
    pub places: Places,
}

pub struct Wing {
    pub layout: Layout,
    pub spaces: Vec<WingSpace>,
    pub slots: Vec<AptSlot>,
    /// The standard apartment in its own frame (robots plan on its map).
    pub apartment: Apartment,
    /// Wing occupancy (walls minus doors, fixed furniture).
    pub map: Grid,
    pub nurse_station: [f32; 2],
    pub staff_room: [f32; 2],
    pub lounge: [f32; 2],
    pub entrance: [f32; 2],
    /// Corridor centre line x and its south/north ends.
    pub corridor_x: f32,
    pub corridor_y: [f32; 2],
    /// The standard apartment's footprint and its notch's corner, in its own
    /// frame (`span_and_notch`).
    pub span: [f32; 2],
    pub notch: [f32; 2],
}

impl Wing {
    pub fn east(&self) -> f32 {
        2.0 * self.span[0] + CORRIDOR_W
    }

    /// Every apartment as the wing's recording lists it (`WingRecording::
    /// apartments`), without its own recording's path: its ids, where it
    /// sits, and its door, bed and dock in the wing's frame. Its resident is
    /// the roster's (vigil-day `residents::roster`), the one a run puts there.
    pub fn apartments(&self) -> Vec<WingApartment> {
        use crate::recorder::r3p;
        let roster = vigil_day::residents::roster();
        self.slots
            .iter()
            .map(|s| WingApartment {
                id: s.id.clone(),
                number: s.number,
                name: format!("Room {}", s.number),
                resident_id: roster[s.number as usize - 1].id(),
                robot_id: format!("robot-{}", s.number),
                ceiling_node_id: format!("ceiling-node-{}", s.number),
                origin: s.placement.origin,
                yaw_rad: s.placement.yaw,
                door: r3p(s.places.entry_door),
                bed: r3p(s.places.in_bed),
                dock: r3p([s.places.robot_dock.x, s.places.robot_dock.y]),
                // Only the layout record carries them (`output::layout_record_json`).
                places: None,
                // Set by the writer, which names the files and hashes them.
                recording: None,
                recording_sha256: None,
            })
            .collect()
    }

    /// Apartment `slot`'s care places in the wing's frame: the robot's
    /// mission places in the apartment (vigil-world `world::mission_places`
    /// of the standard apartment: its docking pose, wait point, where the
    /// resident stands up, the aid's parked heading) and the aid's bedside
    /// place (the apartment's own, `Places::aid_bedside`: the robot no
    /// longer takes it, walker delivery being descoped on 2026-11-15)
    /// through the placement that puts the apartment's layout in the wing
    /// (positions by `to_wing`, headings by `yaw_to_wing`).
    pub fn care_places(&self, slot: usize) -> ApartmentPlaces {
        let m = vigil_world::world::mission_places(&self.apartment);
        let pl = &self.slots[slot].placement;
        let dock = pl.pose_to_wing(m.dock);
        ApartmentPlaces {
            dock: [dock.x, dock.y, dock.yaw],
            wait_point: pl.to_wing(m.wait_point),
            aid_bedside: pl.to_wing(self.apartment.places.aid_bedside),
            stand_up: pl.to_wing(m.stand_up),
            aid_parked_yaw: pl.yaw_to_wing(m.aid_parked_yaw),
        }
    }

    /// The apartment slot containing a wing point, if any.
    pub fn slot_at(&self, p: [f32; 2]) -> Option<usize> {
        self.slots.iter().position(|s| {
            let l = s.placement.to_local(p);
            (0.0..=self.span[0]).contains(&l[0])
                && (0.0..=self.span[1]).contains(&l[1])
                && !(l[0] > self.notch[0] && l[1] > self.notch[1])
        })
    }
}

/// A wing wall, 0.12 m and floor to ceiling, of `function` (its construction
/// follows from it: vigil-world `WallFunction`).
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

fn item(id: &str, kind: FurnitureKind, position: P2, yaw_rad: f32, size_m: [f32; 3]) -> Furniture {
    Furniture {
        id: id.into(),
        kind,
        position,
        yaw_rad,
        size_m,
        movable: false,
    }
}

fn rect_room(id: &str, name: &str, kind: RoomKind, r: [f32; 4], floor: FloorMaterial) -> Room {
    Room {
        id: id.into(),
        name: name.into(),
        kind,
        polygon: vec![[r[0], r[1]], [r[2], r[1]], [r[2], r[3]], [r[0], r[3]]],
        floor,
    }
}

/// Where apartment `i` (0-based; 0..4 west row south→north, 4..8 east row) sits.
pub fn placement(i: usize) -> Placement {
    placement_in(i, APT_SPAN)
}

/// `placement` for apartments of footprint `span`.
fn placement_in(i: usize, span: [f32; 2]) -> Placement {
    let row = (i % PER_SIDE) as f32;
    let y0 = row * (span[1] + PARTY_GAP);
    if i < PER_SIDE {
        Placement {
            origin: [0.0, y0],
            yaw: 0.0,
        }
    } else {
        Placement {
            origin: [2.0 * span[0] + CORRIDOR_W, y0 + span[1]],
            yaw: PI,
        }
    }
}

fn place_places(p: &Places, pl: &Placement) -> Places {
    Places {
        robot_dock: pl.pose_to_wing(p.robot_dock),
        in_bed: pl.to_wing(p.in_bed),
        sitting_in_bed: pl.to_wing(p.sitting_in_bed),
        bed_edge: pl.to_wing(p.bed_edge),
        standing_at_bed: pl.to_wing(p.standing_at_bed),
        bathroom_inside: pl.to_wing(p.bathroom_inside),
        toilet_seat: pl.to_wing(p.toilet_seat),
        toilet_yaw: pl.yaw_to_wing(p.toilet_yaw),
        basin_front: pl.to_wing(p.basin_front),
        basin_yaw: pl.yaw_to_wing(p.basin_yaw),
        entry_door: pl.to_wing(p.entry_door),
        walker_start: pl.to_wing(p.walker_start),
        aid_bedside: pl.to_wing(p.aid_bedside),
        robot_wait: pl.to_wing(p.robot_wait),
        mattress_m: p.mattress_m,
    }
}

/// The apartment layout moved into the wing, ids prefixed with `apt`: its
/// site-frame layout (vigil-world `SiteFrame::to_site_layout`, the one
/// placement its World checks its floor plan by).
fn place_layout(src: &Layout, apt: &str, pl: &Placement, out: &mut Layout) {
    let placed = vigil_world::site_frame::SiteFrame::new(*pl)
        .unwrap_or_else(|e| panic!("{apt}: {e}"))
        .to_site_layout(src, apt);
    let notch = format!("{apt}/{}", apartment::NOTCH_WALL_ID);
    out.rooms.extend(placed.rooms);
    // The apartment's notch wall is placed with the walls that close the
    // corridor (`closing_walls`), where the wing has always had it.
    out.walls.extend(placed.walls.into_iter().filter(|w| w.id != notch));
    out.openings.extend(placed.openings);
    out.furniture.extend(placed.furniture);
    out.zones.extend(placed.zones);
}

fn space(room_id: &str, role: SpaceRole, apartment_id: Option<&str>) -> WingSpace {
    WingSpace {
        room_id: room_id.into(),
        role,
        apartment_id: apartment_id.map(Into::into),
    }
}

/// Walls closing each apartment's corridor-side notch and the party-wall
/// gaps along the corridor: they enclose the corridor (fire-separating).
/// The notch wall is the apartment's own (vigil-world `apartment::build`,
/// `NOTCH_WALL_ID`), placed; it must lie where the wing's footprint puts it,
/// from the notch's corner to the footprint's corner along its north line.
/// A record layout from before CAREHOME's (c) has none, and the wing closes
/// its notch with a wall of its own there, as it did when it was recorded.
fn closing_walls(layout: &mut Layout, apt: &Layout, span: [f32; 2], notch: [f32; 2]) {
    use WallFunction::FireSeparating;
    let (a, b) = ([notch[0], span[1]], [span[0], span[1]]);
    let own = apt.walls.iter().find(|w| w.id == apartment::NOTCH_WALL_ID).cloned();
    if let Some(w) = &own {
        assert!(w.a == a && w.b == b, "the apartment's notch wall runs {:?}–{:?}, not {a:?}–{b:?} where its footprint closes the notch", w.a, w.b);
    }
    for i in 0..2 * PER_SIDE {
        let pl = placement_in(i, span);
        let id = format!("apt-{}/notch", i + 1);
        layout.walls.push(match &own {
            Some(w) => Wall { id, a: pl.to_wing(w.a), b: pl.to_wing(w.b), ..w.clone() },
            None => wall(&id, pl.to_wing(a), pl.to_wing(b), FireSeparating),
        });
    }
    let east = 2.0 * span[0] + CORRIDOR_W;
    for k in 0..PER_SIDE - 1 {
        let y0 = k as f32 * (span[1] + PARTY_GAP) + span[1];
        let y1 = y0 + PARTY_GAP;
        let (xw, xe) = (span[0], east - span[0]);
        layout
            .walls
            .push(wall(&format!("gap-w-{k}"), [xw, y0], [xw, y1], FireSeparating));
        layout
            .walls
            .push(wall(&format!("gap-e-{k}"), [xe, y0], [xe, y1], FireSeparating));
    }
}

/// The corridor's two fire doors' ids, to the entrance hall (south) and to
/// the lounge (north).
pub const CORRIDOR_DOOR_IDS: [&str; 2] = ["door-corridor-south", "door-corridor-north"];
/// Their clear width, m [D: 1.0, as the entry doors; above ADM vol 2
/// Table 2's 800 mm and ADB vol 2 Table 2.3's 750 mm].
pub const CORRIDOR_DOOR_W_M: f32 = 1.0;
/// Where their hold-open devices hold them by day, rad: open square to the
/// wall [D].
pub const CORRIDOR_DOOR_HELD_RAD: f32 = vigil_contract::door::DOOR_OPEN_RAD;

/// The compartment walls closing the corridor at its two ends (B1, decided
/// by the engineering review 2026-11-15), each with a fire door in its middle [D]:
/// to the entrance hall at y 0 and to the lounge at the north block's wall.
/// Every apartment's entry door then opens onto a corridor with a storey
/// exit at each end, so travel from it is possible in two directions
/// (Approved Document B vol 2 Table 2.1, p. 14, purpose group 2(a): 18 m).
/// - The walls: fire-separating, the corridor's and the party walls'
///   construction [D] (REI 30: ADB vol 2 Table B2, p. 147, purpose group
///   2(a) "Up to 5" m, "30 min"; the fire safety risk assessment guide for
///   residential care premises, Appendix B1, a masonry example).
/// - The doors: fire doors with a self-closer and a hold-open device (ADB vol
///   2 2.45(b), p. 27, "Circulation spaces: hold-open devices"), held open by
///   day and closed at night (the guide, p. 85, "Where fitted such doors
///   should be closed at night", and p. 34, "a routine for closing all
///   compartmentation corridor fire doors at night within a pre-determined
///   programme"; the wing's programme is its routine night, 19:00 to 07:00,
///   door.rs `PassDoor`). Hinged on the west jamb [D], each opens out of the
///   corridor (ADB vol 2 5.11, p. 48) [D: travel is in two directions, so
///   either way is the direction of escape for half the corridor].
/// - The release on the fire alarm is not modelled.
fn compartment_walls(layout: &mut Layout, x0: f32, ys: [f32; 2]) {
    use WallFunction::FireSeparating;
    let held = DoorCloser::HoldOpenRelease { open_rad: CORRIDOR_DOOR_HELD_RAD };
    for ((wall_id, door_id), (y, room)) in ["c-south", "c-north"].into_iter().zip(CORRIDOR_DOOR_IDS).zip([(ys[0], "entrance"), (ys[1], "lounge")]) {
        layout.walls.push(wall(wall_id, [x0, y], [x0 + CORRIDOR_W, y], FireSeparating));
        layout.openings.push(Opening {
            leaf: Some(DoorLeaf { hinge: HingeEnd::Start, swings_into: room.into(), thickness_m: apartment::DOOR_LEAF_T_M, closer: held }),
            ..opening(door_id, wall_id, OpeningKind::Door, (CORRIDOR_W - CORRIDOR_DOOR_W_M) / 2.0, CORRIDOR_DOOR_W_M)
        });
    }
}

/// Utility room, entrance hall and staff room south of the corridor.
fn south_block(layout: &mut Layout, spaces: &mut Vec<WingSpace>, east: f32) {
    let y = -SOUTH_D;
    let (xu, xs) = (5.5, east - 5.5);
    layout.rooms.push(rect_room(
        "utility",
        "Utility room",
        RoomKind::Living,
        [0.0, y, xu, 0.0],
        FloorMaterial::Vinyl,
    ));
    layout.rooms.push(rect_room(
        "entrance",
        "Entrance hall",
        RoomKind::Hallway,
        [xu, y, xs, 0.0],
        FloorMaterial::Vinyl,
    ));
    layout.rooms.push(rect_room(
        "staff-room",
        "Staff room",
        RoomKind::Living,
        [xs, y, east, 0.0],
        FloorMaterial::Vinyl,
    ));
    spaces.push(space("utility", SpaceRole::Utility, None));
    spaces.push(space("entrance", SpaceRole::Entrance, None));
    spaces.push(space("staff-room", SpaceRole::StaffRoom, None));
    // The block's outer walls and the enclosures of its ancillary rooms.
    use WallFunction::{Envelope, FireSeparating};
    layout.walls.push(wall("s-south", [0.0, y], [east, y], Envelope));
    layout.walls.push(wall("s-west", [0.0, 0.0], [0.0, y], Envelope));
    layout.walls.push(wall("s-east", [east, y], [east, 0.0], Envelope));
    layout.walls.push(wall("s-utility", [xu, y], [xu, 0.0], FireSeparating));
    layout.walls.push(wall("s-staff", [xs, y], [xs, 0.0], FireSeparating));
    let mid = APT_SPAN[0] + CORRIDOR_W / 2.0;
    layout.openings.push(opening(
        "door-main",
        "s-south",
        OpeningKind::Door,
        mid - 0.9,
        1.8,
    ));
    layout.openings.push(opening(
        "door-utility",
        "s-utility",
        OpeningKind::Door,
        SOUTH_D - 1.4,
        0.9,
    ));
    layout.openings.push(opening(
        "door-staff",
        "s-staff",
        OpeningKind::Door,
        SOUTH_D - 1.4,
        0.9,
    ));
    layout.openings.push(opening(
        "win-staff",
        "s-south",
        OpeningKind::Window,
        east - 4.2,
        1.6,
    ));
    let f = &mut layout.furniture;
    f.push(item(
        "utility/linen-1",
        FurnitureKind::Wardrobe,
        [0.6, y + 2.0],
        FRAC_PI_2,
        [1.6, 0.6, 2.0],
    ));
    f.push(item(
        "utility/linen-2",
        FurnitureKind::Wardrobe,
        [0.6, y + 4.0],
        FRAC_PI_2,
        [1.6, 0.6, 2.0],
    ));
    f.push(item(
        "utility/sink",
        FurnitureKind::Sink,
        [3.5, y + 0.3],
        PI,
        [0.6, 0.45, 0.9],
    ));
    f.push(item(
        "entrance/chair-1",
        FurnitureKind::Armchair,
        [xu + 0.7, y + 3.0],
        FRAC_PI_2,
        [0.8, 0.8, 0.95],
    ));
    f.push(item(
        "entrance/chair-2",
        FurnitureKind::Armchair,
        [xu + 0.7, y + 4.2],
        FRAC_PI_2,
        [0.8, 0.8, 0.95],
    ));
    f.push(item(
        "entrance/plant",
        FurnitureKind::Plant,
        [xs - 0.5, y + 0.5],
        0.0,
        [0.4, 0.4, 1.2],
    ));
    f.push(item(
        "staff-room/table",
        FurnitureKind::Table,
        [xs + 2.6, y + 3.0],
        0.0,
        [1.2, 0.8, 0.75],
    ));
    f.push(item(
        "staff-room/chair-1",
        FurnitureKind::DiningChair,
        [xs + 2.6, y + 2.2],
        PI,
        [0.45, 0.45, 0.9],
    ));
    f.push(item(
        "staff-room/chair-2",
        FurnitureKind::DiningChair,
        [xs + 2.6, y + 3.8],
        0.0,
        [0.45, 0.45, 0.9],
    ));
    f.push(item(
        "staff-room/sofa",
        FurnitureKind::Sofa,
        [east - 0.5, y + 3.0],
        -FRAC_PI_2,
        [1.8, 0.85, 0.85],
    ));
}

/// Dining room, lounge and nurse station at the corridor head.
fn north_block(layout: &mut Layout, spaces: &mut Vec<WingSpace>, east: f32, y0: f32) {
    let y1 = y0 + NORTH_D;
    let (xd, xn) = (6.5, 13.0);
    let ys = y0 + 5.0;
    layout.rooms.push(rect_room(
        "dining",
        "Dining room",
        RoomKind::Living,
        [0.0, y0, xd, y1],
        FloorMaterial::Oak,
    ));
    layout.rooms.push(rect_room(
        "lounge",
        "Lounge",
        RoomKind::Living,
        [xd, y0, xn, y1],
        FloorMaterial::Oak,
    ));
    layout.rooms.push(rect_room(
        "nurse-station",
        "Nurse station",
        RoomKind::Living,
        [xn, y0, east, ys],
        FloorMaterial::Vinyl,
    ));
    layout.rooms.push(rect_room(
        "quiet-room",
        "Quiet room",
        RoomKind::Living,
        [xn, ys, east, y1],
        FloorMaterial::Oak,
    ));
    spaces.push(space("dining", SpaceRole::Dining, None));
    spaces.push(space("lounge", SpaceRole::Lounge, None));
    spaces.push(space("nurse-station", SpaceRole::NurseStation, None));
    spaces.push(space("quiet-room", SpaceRole::Lounge, None));
    // The block's outer walls and the enclosures of its communal rooms.
    use WallFunction::{Envelope, FireSeparating};
    layout.walls.push(wall("n-north", [east, y1], [0.0, y1], Envelope));
    layout.walls.push(wall("n-west", [0.0, y1], [0.0, y0], Envelope));
    layout.walls.push(wall("n-east", [east, y0], [east, y1], Envelope));
    layout.walls.push(wall("n-dining", [xd, y0], [xd, y1], FireSeparating));
    layout.walls.push(wall("n-nurse-west", [xn, y0], [xn, y1], FireSeparating));
    layout
        .walls
        .push(wall("n-nurse-north", [xn, ys], [east, ys], FireSeparating));
    layout.openings.push(opening(
        "arch-dining",
        "n-dining",
        OpeningKind::Door,
        2.8,
        2.4,
    ));
    layout.openings.push(opening(
        "door-nurse",
        "n-nurse-west",
        OpeningKind::Door,
        0.5,
        1.2,
    ));
    layout.openings.push(opening(
        "door-quiet",
        "n-nurse-west",
        OpeningKind::Door,
        5.8,
        0.9,
    ));
    layout.openings.push(opening(
        "win-dining",
        "n-north",
        OpeningKind::Window,
        east - 5.5,
        3.0,
    ));
    layout.openings.push(opening(
        "win-lounge",
        "n-north",
        OpeningKind::Window,
        east - 11.8,
        3.0,
    ));
    let f = &mut layout.furniture;
    for (k, x) in [1.8_f32, 4.6].into_iter().enumerate() {
        let c = [x, y0 + 4.2];
        f.push(item(
            &format!("dining/table-{k}"),
            FurnitureKind::Table,
            c,
            0.0,
            [1.2, 0.8, 0.75],
        ));
        f.push(item(
            &format!("dining/chair-{k}a"),
            FurnitureKind::DiningChair,
            [x - 0.3, c[1] - 0.7],
            PI,
            [0.45, 0.45, 0.9],
        ));
        f.push(item(
            &format!("dining/chair-{k}b"),
            FurnitureKind::DiningChair,
            [x + 0.3, c[1] - 0.7],
            PI,
            [0.45, 0.45, 0.9],
        ));
        f.push(item(
            &format!("dining/chair-{k}c"),
            FurnitureKind::DiningChair,
            [x - 0.3, c[1] + 0.7],
            0.0,
            [0.45, 0.45, 0.9],
        ));
        f.push(item(
            &format!("dining/chair-{k}d"),
            FurnitureKind::DiningChair,
            [x + 0.3, c[1] + 0.7],
            0.0,
            [0.45, 0.45, 0.9],
        ));
    }
    f.push(item(
        "dining/plant",
        FurnitureKind::Plant,
        [0.4, y1 - 0.4],
        0.0,
        [0.4, 0.4, 1.2],
    ));
    f.push(item(
        "lounge/sofa-1",
        FurnitureKind::Sofa,
        [xd + 3.2, y1 - 0.55],
        0.0,
        [2.0, 0.85, 0.85],
    ));
    f.push(item(
        "lounge/sofa-2",
        FurnitureKind::Sofa,
        [xn - 0.55, y0 + 5.0],
        -FRAC_PI_2,
        [1.8, 0.85, 0.85],
    ));
    f.push(item(
        "lounge/table",
        FurnitureKind::Table,
        [xd + 3.2, y0 + 5.8],
        0.0,
        [1.0, 0.6, 0.45],
    ));
    f.push(item(
        "lounge/armchair-1",
        FurnitureKind::Armchair,
        [xd + 1.2, y0 + 5.8],
        FRAC_PI_2,
        [0.8, 0.8, 0.95],
    ));
    f.push(item(
        "lounge/lamp",
        FurnitureKind::FloorLamp,
        [xd + 0.4, y1 - 0.4],
        0.0,
        [0.3, 0.3, 1.6],
    ));
    f.push(item(
        "nurse-station/desk",
        FurnitureKind::Table,
        [xn + 3.2, y0 + 1.0],
        0.0,
        [2.0, 0.7, 0.75],
    ));
    f.push(item(
        "nurse-station/chair-1",
        FurnitureKind::DiningChair,
        [xn + 2.6, y0 + 1.7],
        0.0,
        [0.45, 0.45, 0.9],
    ));
    f.push(item(
        "nurse-station/chair-2",
        FurnitureKind::DiningChair,
        [xn + 3.8, y0 + 1.7],
        0.0,
        [0.45, 0.45, 0.9],
    ));
    f.push(item(
        "nurse-station/cabinet",
        FurnitureKind::Wardrobe,
        [east - 0.4, y0 + 3.0],
        -FRAC_PI_2,
        [1.4, 0.5, 2.0],
    ));
    f.push(item(
        "nurse-station/sink",
        FurnitureKind::Sink,
        [xn + 5.4, ys - 0.3],
        0.0,
        [0.55, 0.42, 0.85],
    ));
    f.push(item(
        "quiet-room/armchair",
        FurnitureKind::Armchair,
        [east - 1.2, y1 - 1.0],
        -FRAC_PI_2,
        [0.8, 0.8, 0.95],
    ));
    f.push(item(
        "quiet-room/plant",
        FurnitureKind::Plant,
        [xn + 0.5, y1 - 0.4],
        0.0,
        [0.4, 0.4, 1.1],
    ));
}

pub fn build() -> Wing {
    build_with(apartment::build())
}

/// The wing of standard apartment `apt` (vigil-world `apartment::build`, or
/// the N-07 record's layouts in tests, `apartment::n07`): its
/// footprint and notch set the rows' spacing, the corridor's length and the
/// north block's place (`span_and_notch`).
pub fn build_with(apt: Apartment) -> Wing {
    let (span, notch) = span_and_notch(&apt);
    let east = 2.0 * span[0] + CORRIDOR_W;
    let north_y0 = PER_SIDE as f32 * (span[1] + PARTY_GAP) - PARTY_GAP;
    let mut layout = Layout {
        name: crate::site::layout_name(),
        ceiling_height_m: apt.layout.ceiling_height_m,
        rooms: Vec::new(),
        walls: Vec::new(),
        openings: Vec::new(),
        furniture: Vec::new(),
        zones: Vec::new(),
    };
    let mut spaces = Vec::new();
    let mut slots = Vec::new();
    let roster = vigil_day::residents::roster();
    for i in 0..2 * PER_SIDE {
        let number = i as u32 + 1;
        let id = format!("apt-{number}");
        let pl = placement_in(i, span);
        // The entry door's closer is its resident's (vigil-world `apartment::entry_closer`).
        let mut own = apt.layout.clone();
        // (A record layout from before the fire doors has no entry leaf.)
        if own.openings.iter().any(|o| o.id == apartment::ENTRY_DOOR_ID && o.leaf.is_some()) {
            apartment::set_entry_closer(&mut own, apartment::ENTRY_DOOR_ID, apartment::entry_closer(roster[i].uses_walking_aid));
        }
        place_layout(&own, &id, &pl, &mut layout);
        for (room, role) in [
            ("bedroom", SpaceRole::ApartmentBedroom),
            ("bathroom", SpaceRole::ApartmentBathroom),
            ("living", SpaceRole::ApartmentLiving),
        ] {
            spaces.push(space(&format!("{id}/{room}"), role, Some(&id)));
        }
        slots.push(AptSlot {
            number,
            id,
            placement: pl,
            places: place_places(&apt.places, &pl),
        });
    }
    let cx0 = span[0];
    layout.rooms.push(rect_room(
        "corridor",
        "Corridor",
        RoomKind::Hallway,
        [cx0, 0.0, cx0 + CORRIDOR_W, north_y0],
        FloorMaterial::Vinyl,
    ));
    spaces.push(space("corridor", SpaceRole::Corridor, None));
    closing_walls(&mut layout, &apt.layout, span, notch);
    compartment_walls(&mut layout, cx0, [0.0, north_y0]);
    south_block(&mut layout, &mut spaces, east);
    north_block(&mut layout, &mut spaces, east, north_y0);
    let map = rasterise(&layout);
    Wing {
        layout,
        spaces,
        slots,
        apartment: apt,
        map,
        nurse_station: [13.0 + 3.2, north_y0 + 2.4],
        staff_room: [east - 2.6, -2.4],
        lounge: [6.5 + 3.2, north_y0 + 4.2],
        entrance: [cx0 + CORRIDOR_W / 2.0, -4.0],
        corridor_x: cx0 + CORRIDOR_W / 2.0,
        corridor_y: [0.0, north_y0],
        span,
        notch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_nav::plan;

    /// Every place the walker stands at rest in apartment `slot`, in the
    /// wing's frame: parked by the armchair; in front of the bed's standing
    /// point and at the bedside place (the two habits); left at the bedside
    /// by a scripted night (heading 0, `apartment::setup`); and at every
    /// other seat the routine sits a resident on (`routine::is_seated_at`:
    /// each chair, the toilet), in front of the seat's standing pose, where a
    /// walker user lets go of it to sit (`RoutinePlaces::seat_approach`, as
    /// the routine takes it; vigil-day `FloorPlan::approach`, N-05: the
    /// armchair, the sofa, beside the dining chair, the toilet): slid back
    /// there before standing up, and where a routine window starting on that
    /// seat has it (`Follower::walker_start`).
    fn aid_poses(w: &Wing, fp: &vigil_day::places::FloorPlan, slot: usize) -> Vec<(String, vigil_nav::Pose2)> {
        use crate::aid::bed_place;
        use crate::routine::{is_seated_at, RoutinePlaces};
        use vigil_core::state::PersonState;
        use vigil_day::places::Place;
        use vigil_day::residents::AidParking;
        use vigil_world::world::{aid_bedside_yaw, AID_PARKED_YAW};
        let s = &w.slots[slot];
        let (pl, p) = (&s.placement, &s.places);
        let local = |x: [f32; 2], yaw: f32| pl.pose_to_wing(vigil_nav::Pose2 { x: x[0], y: x[1], yaw });
        let places = RoutinePlaces::new(&w.apartment.layout, fp, *p, pl);
        let edge = pl.yaw_to_wing(-FRAC_PI_2);
        let bed = |habit| bed_place(habit, p.standing_at_bed, edge, p.aid_bedside, aid_bedside_yaw(p));
        let at = |what: &str| format!("{} {what}", s.id);
        let mut poses = vec![
            (at("parked"), local(w.apartment.places.walker_start, AID_PARKED_YAW)),
            (at("in front of the bed"), bed(AidParking::InFront)),
            (at("at the bedside"), bed(AidParking::Bedside)),
            (at("left at the bedside"), local(w.apartment.places.aid_bedside, 0.0)),
        ];
        // The seats but the bed's edge (the habits above): a chair is sat in
        // SittingInChair, the toilet InBathroom.
        for place in Place::ALL {
            for state in [PersonState::SittingInChair, PersonState::InBathroom] {
                if let Some(a) = places.seat_approach(state, place).filter(|_| is_seated_at(state, place)) {
                    poses.push((at(&format!("let go at the {place:?}")), a.walker));
                }
            }
        }
        poses
    }

    /// #139, in the wing's layout: no two items' footprints overlap, none is
    /// set into a wall (flush is allowed), and nor is the walker at any of
    /// its places in any apartment (vigil-world `footprint::overlapping`).
    #[test]
    fn no_item_and_no_place_of_the_walker_overlaps_another_item_in_the_wing() {
        let w = build();
        let fp = vigil_day::places::FloorPlan::new(&w.apartment);
        let aids: Vec<_> = (0..w.slots.len()).flat_map(|i| aid_poses(&w, &fp, i)).collect();
        let found = vigil_world::footprint::overlapping(&w.layout, &aids);
        assert!(found.is_empty(), "{found:#?}");
    }

    /// The perception lab's rest poses of the walker (vigil-perception-lab
    /// `walker_poses::rest_poses`: the poses M2 is trained and scored on, in
    /// the apartment's frame) are `aid_poses` in the camera's room, in every
    /// apartment: the same names (the bed's four, and each seat whose place
    /// is in the bedroom), each mapped to the wing by the slot's placement
    /// within 1 mm and 1 mrad of the wing's.
    #[test]
    fn the_perception_labs_rest_poses_are_the_wings() {
        use vigil_day::places::Place;
        use vigil_day::timeline::Room;
        let w = build();
        let fp = vigil_day::places::FloorPlan::new(&w.apartment);
        let room = w.apartment.layout.rooms.iter().find(|r| r.id == vigil_perception_lab::stage::CAMERA_ROOM).expect("the camera's room").polygon.clone();
        let lab = vigil_perception_lab::walker_poses::rest_poses(&w.apartment, &room);
        let mut want: Vec<String> = ["parked", "in front of the bed", "at the bedside", "left at the bedside"].map(String::from).to_vec();
        want.extend(Place::ALL.iter().filter(|p| p.room() == Room::Bedroom && vigil_perception_lab::walker_poses::seats().contains(p)).map(|p| format!("let go at the {p:?}")));
        let mut got: Vec<String> = lab.iter().map(|p| p.name.clone()).collect();
        got.sort();
        want.sort();
        assert_eq!(got, want);
        for slot in 0..w.slots.len() {
            let s = &w.slots[slot];
            let wing = aid_poses(&w, &fp, slot);
            for p in &lab {
                let at = format!("{} {}", s.id, p.name);
                let (_, q) = wing.iter().find(|(n, _)| *n == at).unwrap_or_else(|| panic!("{at}: not among the wing's poses"));
                let m = s.placement.pose_to_wing(p.pose);
                assert!((m.x - q.x).hypot(m.y - q.y) < 1e-3 && vigil_nav::geom::wrap(m.yaw - q.yaw).abs() < 1e-3, "{at}: the lab's {m:?}, the wing's {q:?}");
            }
        }
    }

    /// In the wing's layout every door leaf swings clear, from closed to
    /// fully open, of every item, of the walker at any of its places in any
    /// apartment, and of the other walls (vigil-world `footprint::swept_leaves`).
    #[test]
    fn every_door_leaf_in_the_wing_swings_clear() {
        let w = build();
        let fp = vigil_day::places::FloorPlan::new(&w.apartment);
        let aids: Vec<_> = (0..w.slots.len()).flat_map(|i| aid_poses(&w, &fp, i)).collect();
        let leaves = w.layout.openings.iter().filter(|o| o.leaf.is_some()).count();
        assert!(leaves >= w.slots.len(), "{leaves} leaves for {} apartments", w.slots.len());
        let found = vigil_world::footprint::swept_leaves(&w.layout, &aids);
        assert!(found.is_empty(), "{found:#?}");
    }

    /// B31c2: in every apartment of the wing, at each seat the routine sits
    /// a walker user on (the "let go at" poses of `aid_poses`, from
    /// `RoutinePlaces::seat_approach`), every door leaf, swung from closed to
    /// `DOOR_OPEN_RAD` and sampled as `footprint::leaf_clearances` samples it
    /// (`swing_steps`), clears by `LEAF_SWEEP_TOL_M` both the body standing
    /// at the seat's spot (a `give_way::BODY_RADIUS_M` disc) and the walker
    /// let go there to sit down (`footprint::aid_rect`): a free-swing entry
    /// door must close on the fire alarm. With the dining set as it stood
    /// (the table at (7.22, 1.74), the chair at (7.85, 1.915), the sofa at
    /// (5.8, 1.74)) the walker at the dining chair was 0.103 m into the
    /// entry leaf's sweep and the body 0.221 m. It prints apt-1's seats in
    /// its own frame, and each row's gap in apt-1 and its least over the
    /// apartments: the spot's and the walker's to the table (entry 55's,
    /// row B31d's, not asserted here) and to each leaf, and the table's, the
    /// dining chair's and the living room's plant's to each leaf (asserted
    /// by `every_door_leaf_in_the_wing_swings_clear`).
    #[test]
    fn every_seat_spot_and_its_walker_clear_every_door_leaf() {
        use crate::give_way::BODY_RADIUS_M;
        use crate::routine::{is_seated_at, RoutinePlaces};
        use vigil_contract::door::{leaf_frame, DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
        use vigil_core::state::PersonState;
        use vigil_day::places::Place;
        use vigil_nav::shape::Rect;
        use vigil_world::footprint::{aid_rect, furniture_rect, leaf_rect, swing_steps, LEAF_SWEEP_TOL_M};
        let w = build();
        let fp = vigil_day::places::FloorPlan::new(&w.apartment);
        let span = DOOR_OPEN_RAD - DOOR_CLOSED_RAD;
        // Every leaf in the wing: its id, and its samples over the swing.
        let leaves: Vec<(String, Vec<Rect>)> = w
            .layout
            .openings
            .iter()
            .filter(|o| o.leaf.is_some())
            .filter_map(|o| {
                let f = leaf_frame(&w.layout, &o.id)?;
                let n = swing_steps(f.sweep_radius_m(), span);
                Some((o.id.clone(), (0..=n).map(|k| leaf_rect(&f.at(DOOR_CLOSED_RAD + span * k as f32 / n as f32))).collect()))
            })
            .collect();
        assert!(leaves.len() >= w.slots.len(), "{} leaves for {} apartments", leaves.len(), w.slots.len());
        // The entry door's hinge in the apartment's own frame, for apt-1's rows.
        let hinge = leaf_frame(&w.apartment.layout, apartment::ENTRY_DOOR_ID).expect("the entry door's leaf").hinge;
        let least = |samples: &[Rect], gap: &dyn Fn(&Rect) -> f32| samples.iter().map(gap).fold(f32::INFINITY, f32::min);
        // Rows in the order first met: (what, the gap in each apartment).
        let mut rows: Vec<(String, Vec<f32>)> = Vec::new();
        let mut put = |what: String, gap: f32| match rows.iter_mut().find(|r| r.0 == what) {
            Some(r) => r.1.push(gap),
            None => rows.push((what, vec![gap])),
        };
        let mut swept = Vec::new();
        let mut seats = 0;
        for (i, s) in w.slots.iter().enumerate() {
            let own = |id: &str| id.strip_prefix(&format!("{}/", s.id)).map(str::to_string);
            let item = |id: &str| w.layout.furniture.iter().find(|f| f.id == format!("{}/{id}", s.id)).unwrap_or_else(|| panic!("{}: no {id}", s.id));
            let table = furniture_rect(item("table"));
            let places = RoutinePlaces::new(&w.apartment.layout, &fp, s.places, &s.placement);
            // Each leaf as this apartment's own (by its id), or the nearest other one.
            let per_leaf = |what: &str, gap: &dyn Fn(&Rect) -> f32, put: &mut dyn FnMut(String, f32), swept: &mut Vec<String>, checked: bool| {
                let mut other = (f32::INFINITY, String::new());
                for (id, samples) in &leaves {
                    let g = least(samples, gap);
                    if checked && g < LEAF_SWEEP_TOL_M {
                        swept.push(format!("{id} leaf and {} {what}: {g:.4} m", s.id));
                    }
                    match own(id) {
                        Some(local) => put(format!("{what} | {local} leaf"), g),
                        None if g < other.0 => other = (g, id.clone()),
                        None => {}
                    }
                }
                put(format!("{what} | nearest other leaf"), other.0);
            };
            for place in Place::ALL {
                for state in [PersonState::SittingInChair, PersonState::InBathroom] {
                    let Some(a) = places.seat_approach(state, place).filter(|_| is_seated_at(state, place)) else { continue };
                    let (spot, yaw, walker) = ([a.stand.x, a.stand.y], a.stand.yaw, a.walker);
                    seats += 1;
                    if i == 0 {
                        let (p, q) = (s.placement.to_local(spot), s.placement.pose_to_local(walker));
                        println!(
                            "seat spot {} {place:?}: standing at ({:.3}, {:.3}) facing {:.3} rad; the walker let go at ({:.3}, {:.3}, {:.3} rad), its nearest corner {:.3} m from the entry door's hinge ({:.2}, {:.2})",
                            s.id,
                            p[0],
                            p[1],
                            s.placement.yaw_to_local(yaw),
                            q.x,
                            q.y,
                            q.yaw,
                            aid_rect(q).corners().iter().map(|c| (c[0] - hinge[0]).hypot(c[1] - hinge[1])).fold(f32::INFINITY, f32::min),
                            hinge[0],
                            hinge[1]
                        );
                    }
                    put(format!("{place:?} standing spot (body {BODY_RADIUS_M} m) | the table"), table.disc_gap(spot, BODY_RADIUS_M));
                    put(format!("{place:?} walker let go | the table"), aid_rect(walker).gap(&table));
                    per_leaf(&format!("{place:?} standing spot (body {BODY_RADIUS_M} m)"), &|l: &Rect| l.disc_gap(spot, BODY_RADIUS_M), &mut put, &mut swept, true);
                    per_leaf(&format!("{place:?} walker let go"), &|l: &Rect| l.gap(&aid_rect(walker)), &mut put, &mut swept, true);
                }
            }
            for id in ["table", "dining-chair", "plant-living"] {
                let r = furniture_rect(item(id));
                if i == 0 {
                    let f = item(id);
                    let local = s.placement.to_local(f.position);
                    println!("seat spot {} {id}: at ({:.3}, {:.3}), yaw {:.4} rad, {:.2} x {:.2} m", s.id, local[0], local[1], s.placement.yaw_to_local(f.yaw_rad), f.size_m[0], f.size_m[1]);
                }
                per_leaf(id, &|l: &Rect| l.gap(&r), &mut put, &mut swept, false);
            }
        }
        for (what, gaps) in &rows {
            let (lo, at) = gaps.iter().enumerate().fold((f32::INFINITY, 0), |m, (k, g)| if *g < m.0 { (*g, k) } else { m });
            println!("seat spot {what}: {} {:+.4} m; least over the {} apartments {lo:+.4} m ({})", w.slots[0].id, gaps[0], gaps.len(), w.slots[at].id);
        }
        assert!(seats >= 4 * w.slots.len(), "{seats} seats in {} apartments", w.slots.len());
        assert!(swept.is_empty(), "{swept:#?}");
    }

    /// B31d r3: in every apartment of the wing, no seat of the floor plan is
    /// unreachable (vigil-day `FloorPlan::unreachable_seats`), and at each
    /// place a walker user backs into (`RoutinePlaces::approach`) the
    /// back-up's start (vigil-world `gait::WalkGoal::back_up_start`) holds the
    /// body's disc and the walker's box clear of every wall and item of the
    /// wing and of the apartment's docked robot by `gait::MARGIN_M`, and the
    /// walker clear of every door leaf of the wing by `LEAF_SWEEP_TOL_M`
    /// (vigil-day `PoseMargins`). Prints each start with its nearest wall and item.
    #[test]
    fn every_back_up_into_a_seat_starts_clear_of_every_item_in_every_apartment() {
        use crate::routine::RoutinePlaces;
        use vigil_day::places::{Place, PoseMargins};
        let w = build();
        let fp = vigil_day::places::FloorPlan::new(&w.apartment);
        assert!(fp.unreachable_seats().is_empty(), "{:#?}", fp.unreachable_seats());
        let named = vigil_world::footprint::named_obstacles(&w.layout);
        let (mut starts, mut faults) = (0, Vec::new());
        for s in &w.slots {
            let places = RoutinePlaces::new(&w.apartment.layout, &fp, s.places, &s.placement);
            let robot = [vigil_world::gait::robot_disc([s.places.robot_dock.x, s.places.robot_dock.y])];
            for place in Place::WITH_WALKER {
                let Some(b) = places.approach(place).goal(true).back_up_start() else { continue };
                let m = PoseMargins::at(&w.layout, &named, &robot, b);
                println!("back-up start {} {place:?}: {m}", s.id);
                starts += 1;
                if !m.clear() {
                    faults.push(format!("{} {place:?}: {m}", s.id));
                }
            }
        }
        assert_eq!(starts, Place::WITH_WALKER.len() * w.slots.len());
        assert!(faults.is_empty(), "{faults:#?}");
    }

    /// #139, in the wing's layout: the floor in front of every item with a
    /// front is free to its kind's depth (vigil-world
    /// `footprint::front_depth_m`), the wing's own rooms' included. With the
    /// yaws as they were it finds the seven fronts that faced their wall:
    /// the utility sink, the entrance's two chairs, the lounge's two sofas,
    /// the nurse station's sink and the quiet room's armchair. The lounge's
    /// armchair-1 faced the dining wall 0.8 m away, past its 0.6 m: turned
    /// to face the lounge's table, but no depth catches that.
    #[test]
    fn the_floor_in_front_of_every_item_in_the_wing_is_free() {
        let w = build();
        let found = vigil_world::footprint::blocked_fronts(&w.layout);
        assert!(found.is_empty(), "{found:#?}");
        let was: [(&str, f32); 8] = [
            ("utility/sink", 0.0),
            ("entrance/chair-1", -FRAC_PI_2),
            ("entrance/chair-2", -FRAC_PI_2),
            ("lounge/sofa-1", PI),
            ("lounge/sofa-2", FRAC_PI_2),
            ("lounge/armchair-1", -FRAC_PI_2),
            ("nurse-station/sink", PI),
            ("quiet-room/armchair", PI),
        ];
        let mut old = w.layout.clone();
        for (id, yaw) in was {
            old.furniture.iter_mut().find(|f| f.id == id).unwrap_or_else(|| panic!("no {id}")).yaw_rad = yaw;
        }
        let found = vigil_world::footprint::blocked_fronts(&old);
        let blocked: Vec<&str> = was.iter().map(|w| w.0).filter(|id| found.iter().any(|b| b.starts_with(&format!("{id} front")))).collect();
        let faced_a_wall: Vec<&str> = was.iter().map(|w| w.0).filter(|id| *id != "lounge/armchair-1").collect();
        assert_eq!(blocked, faced_a_wall, "{found:#?}");
    }

    #[test]
    fn the_apartment_footprint_is_the_one_placed() {
        let apt = apartment::build();
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for w in &apt.layout.walls {
            for p in [w.a, w.b] {
                lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                hi = [hi[0].max(p[0]), hi[1].max(p[1])];
            }
        }
        assert_eq!(lo, [0.0, 0.0]);
        assert_eq!(hi, APT_SPAN);
    }

    /// Every apartment's bathroom door in the wing's layout (`place_layout`):
    /// `apt-N/door-bath` at the en-suite's door (y 3.62–4.47 along the
    /// bedroom's east wall), its leaf swinging into `apt-N/bedroom`; open
    /// (π/2), the leaf's box stands in that bedroom (vigil_contract::door::
    /// leaf_box on the wing's layout, the east row turned by π). What
    /// tests/recording_shape.rs asserts of the wing frames' doors, here
    /// without a run (that test stops earlier, at World::new's place bounds).
    #[test]
    fn every_bathroom_door_leaf_in_the_wing_swings_into_its_own_bedroom() {
        use vigil_contract::door::{leaf_box, DOOR_OPEN_RAD};
        let w = build();
        for s in &w.slots {
            let id = format!("{}/door-bath", s.id);
            let o = w.layout.openings.iter().find(|o| o.id == id).expect("the bathroom door");
            assert!((o.offset_m - 3.62).abs() < 1e-5 && (o.width_m - 0.85).abs() < 1e-5, "{id}: {} + {}", o.offset_m, o.width_m);
            assert_eq!(o.leaf.as_ref().map(|l| l.swings_into.clone()), Some(format!("{}/bedroom", s.id)), "{id}");
            let leaf = leaf_box(&w.layout, &id, DOOR_OPEN_RAD).expect("its leaf");
            let bedroom = w.layout.rooms.iter().find(|r| r.id == format!("{}/bedroom", s.id)).expect("its bedroom");
            assert!(bedroom.contains(leaf.centre), "{id}: the open leaf at {:?} is not in its bedroom", leaf.centre);
        }
    }

    /// Each apartment's corridor entry door (vigil-world `ENTRY_DOOR_ID`)
    /// opens onto the corridor, and every door out of every apartment
    /// (vigil-world `Apartment::exits`, the product's exit rule; the entry
    /// and the patio door) leads out of it, to the corridor or out of the
    /// building, never into an apartment.
    #[test]
    fn every_entry_door_opens_onto_the_corridor() {
        let w = build();
        let exits = w.apartment.exits();
        assert!(exits.iter().any(|e| e.door_id == vigil_world::apartment::ENTRY_DOOR_ID), "{exits:?}");
        for s in &w.slots {
            let d = s.places.entry_door;
            let gap = (d[0] - w.corridor_x).abs();
            assert!(
                gap < CORRIDOR_W / 2.0 + 0.6,
                "{} door {d:?} is {gap} m from the corridor centre",
                s.id
            );
            for e in &exits {
                let (inside, outside) = (s.placement.to_wing(e.inside), s.placement.to_wing(e.outside));
                assert_eq!(w.slot_at(inside), Some(s.number as usize - 1), "{}: {} starts in the apartment", s.id, e.door_id);
                assert_eq!(w.slot_at(outside), None, "{}: {} leads into an apartment at {outside:?}", s.id, e.door_id);
            }
        }
    }

    #[test]
    fn staff_reach_every_bed_and_bathroom_from_the_nurse_station() {
        let w = build();
        let people = w.map.inflated(0.22);
        let start = people.nearest_free(w.nurse_station).unwrap();
        for s in &w.slots {
            for goal in [s.places.standing_at_bed, s.places.bathroom_inside] {
                let g = people.nearest_free(goal).unwrap();
                assert!(
                    plan(&people, start, g).is_some(),
                    "{}: no route to {goal:?}",
                    s.id
                );
            }
        }
        let staff = people.nearest_free(w.staff_room).unwrap();
        assert!(
            plan(&people, staff, start).is_some(),
            "staff room to nurse station"
        );
    }

    #[test]
    fn residents_reach_their_bathroom_and_the_lounge() {
        let w = build();
        let people = w.map.inflated(0.22);
        let lounge = people.nearest_free(w.lounge).unwrap();
        for s in &w.slots {
            let bed = people.nearest_free(s.places.standing_at_bed).unwrap();
            let bath = people.nearest_free(s.places.bathroom_inside).unwrap();
            assert!(
                plan(&people, bed, bath).is_some(),
                "{}: bed to bathroom",
                s.id
            );
            assert!(
                plan(&people, bed, lounge).is_some(),
                "{}: bed to lounge",
                s.id
            );
        }
    }

    /// The docking pose is the product's, in the apartment frame (vigil-hw `charge::docking_pose`):
    /// every wing slot's pose is its slot transform of the apartment's, never a typed wing pose,
    /// and the product's derived pose moved by the same transform lies in its own slot. The
    /// apartment's `places.robot_dock` is that derived pose (vigil-world `apartment::docking_pose`,
    /// ledger N-06).
    #[test]
    fn every_wing_dock_pose_is_the_slot_transform_of_the_apartments() {
        use vigil_hw::charge::{docking_pose, APARTMENT_DOCK_OUTWARD_YAW, APARTMENT_DOCK_WALL_FACE};
        let w = build();
        let apt = w.apartment.places.robot_dock;
        let [x, y, yaw] = docking_pose(APARTMENT_DOCK_WALL_FACE, APARTMENT_DOCK_OUTWARD_YAW);
        let product = vigil_nav::Pose2 { x: x as f32, y: y as f32, yaw: yaw as f32 };
        let dyaw = vigil_nav::geom::wrap(apt.yaw - product.yaw);
        assert!((apt.x - product.x).abs() < 1e-5 && (apt.y - product.y).abs() < 1e-5 && dyaw.abs() < 1e-6, "the apartment docks at {apt:?}, the product at {product:?}");
        for (i, s) in w.slots.iter().enumerate() {
            let want = s.placement.pose_to_wing(apt);
            let got = s.places.robot_dock;
            let dyaw = vigil_nav::geom::wrap(got.yaw - want.yaw);
            assert!((got.x - want.x).abs() < 1e-5 && (got.y - want.y).abs() < 1e-5 && dyaw.abs() < 1e-5, "{}: {got:?}, not the slot transform {want:?}", s.id);
            let p = s.placement.pose_to_wing(product);
            assert_eq!(w.slot_at([p.x, p.y]), Some(i), "{}: the product's docking pose leaves its slot", s.id);
        }
    }

    /// The docking approach's inputs vigil-hw `charge` cannot read itself (it does not depend on
    /// vigil-nav or vigil-wing): the navigator's arrival tolerance and the mission's control period.
    #[test]
    fn the_docking_approach_reads_the_products_navigator_and_tick() {
        use vigil_hw::charge::{CONTROL_PERIOD_S, NAV_GOAL_TOLERANCE_M};
        assert_eq!(vigil_nav::PursuitConfig::default().goal_tolerance_m as f64, NAV_GOAL_TOLERANCE_M as f32 as f64);
        assert_eq!(crate::sim::WingConfig::default().control_dt as f64, CONTROL_PERIOD_S as f32 as f64);
    }

    #[test]
    fn robots_reach_the_bedside_from_their_dock() {
        let w = build();
        let robot = w.map.inflated(0.27);
        for s in &w.slots {
            let d = s.places.robot_dock;
            let start = robot.nearest_free([d.x, d.y]).unwrap();
            let goal = robot.nearest_free(s.places.aid_bedside).unwrap();
            assert!(plan(&robot, start, goal).is_some(), "{}", s.id);
        }
    }

    #[test]
    fn no_wall_void_is_reachable_from_the_corridor() {
        // The core between two apartments on the corridor side must be closed.
        let w = build();
        let people = w.map.inflated(0.22);
        let start = people.nearest_free([w.corridor_x, 2.0]).unwrap();
        for k in 0..PER_SIDE - 1 {
            let y = k as f32 * (APT_SPAN[1] + PARTY_GAP) + APT_SPAN[1] + PARTY_GAP / 2.0;
            assert!(!people.free_at([3.0, y]), "party core at y {y} is open");
            assert!(plan(&people, start, [3.0, y]).is_none());
        }
    }

    #[test]
    fn slot_lookup_finds_the_apartment_and_not_the_corridor() {
        let w = build();
        for (i, s) in w.slots.iter().enumerate() {
            assert_eq!(w.slot_at(s.places.in_bed), Some(i));
        }
        assert_eq!(w.slot_at([w.corridor_x, 5.0]), None);
    }

    /// Every door opening of the wing lies in order along its wall (the
    /// apartment's are checked in vigil-world's footprint), so the occupancy
    /// grid's spans from `wall_solid_spans` are the ones its own advance gave.
    #[test]
    fn the_wings_door_openings_lie_in_order_along_their_walls() {
        assert_eq!(vigil_world::footprint::misplaced_doors(&build().layout), Vec::<(String, String)>::new());
    }

    /// N-07: the wing built of each en-suite placement under decision
    /// (`build_with`; vigil-world `apartment::n07`, the record), against the wing before N-07.
    /// Each holds the wing's own checks (entry doors on the corridor; staff
    /// reach every bed and en-suite from the nurse station; residents their
    /// en-suite and the lounge; robots the bedside; no party core open; slot
    /// lookup; no item overlapping or set into a wall; every front free).
    /// What moves is printed (`--nocapture`): the apartments' footprint and
    /// rows, the corridor, the north block, the wing's extent, each
    /// apartment's origin and its room camera (vigil-hw `room::INSTALL`, at
    /// local (4.38, 0.12)) in the wing.
    #[test]
    fn n_07_the_wing_of_each_en_suite_placement() {
        use vigil_world::apartment::n07::{build_option, pre_n07, EnsuiteOption};
        let today = build_with(pre_n07());
        let extent = |w: &Wing| {
            let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
            for p in w.layout.walls.iter().flat_map(|x| [x.a, x.b]) {
                lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                hi = [hi[0].max(p[0]), hi[1].max(p[1])];
            }
            (lo, hi)
        };
        let cam = vigil_hw::room::INSTALL.camera_mount;
        let describe = |name: &str, w: &Wing| {
            let (lo, hi) = extent(w);
            println!(
                "== {name}: apartment {:.2} x {:.2} m, notch from ({:.2}, {:.2}); rows every {:.2} m; corridor y {:.2}-{:.2} m; north block from y {:.2}; wing x {:.2}-{:.2}, y {:.2}-{:.2} m",
                w.span[0], w.span[1], w.notch[0], w.notch[1], w.span[1] + PARTY_GAP, w.corridor_y[0], w.corridor_y[1], w.corridor_y[1], lo[0], hi[0], lo[1], hi[1]
            );
            for s in &w.slots {
                let c = s.placement.to_wing([cam[0] as f32, cam[1] as f32]);
                println!("   {}: origin ({:.2}, {:.2}), yaw {:.3}; room camera at ({:.2}, {:.2})", s.id, s.placement.origin[0], s.placement.origin[1], s.placement.yaw, c[0], c[1]);
            }
        };
        describe("before N-07", &today);
        for option in EnsuiteOption::ALL {
            let w = build_with(build_option(option));
            describe(&format!("{option:?}"), &w);
            let at = format!("{option:?}");
            let people = w.map.inflated(0.22);
            let robot = w.map.inflated(0.27);
            let start = people.nearest_free(w.nurse_station).unwrap();
            let lounge = people.nearest_free(w.lounge).unwrap();
            for s in &w.slots {
                let d = s.places.entry_door;
                assert!((d[0] - w.corridor_x).abs() < CORRIDOR_W / 2.0 + 0.6, "{at}: {} door {d:?}", s.id);
                let bed = people.nearest_free(s.places.standing_at_bed).unwrap();
                let bath = people.nearest_free(s.places.bathroom_inside).unwrap();
                assert!(plan(&people, start, bed).is_some() && plan(&people, start, bath).is_some(), "{at}: staff to {}", s.id);
                assert!(plan(&people, bed, bath).is_some() && plan(&people, bed, lounge).is_some(), "{at}: {} resident routes", s.id);
                let dock = s.places.robot_dock;
                let (r0, r1) = (robot.nearest_free([dock.x, dock.y]).unwrap(), robot.nearest_free(s.places.aid_bedside).unwrap());
                assert!(plan(&robot, r0, r1).is_some(), "{at}: {} robot to the bedside", s.id);
            }
            let core_start = people.nearest_free([w.corridor_x, 2.0]).unwrap();
            for k in 0..PER_SIDE - 1 {
                let y = k as f32 * (w.span[1] + PARTY_GAP) + w.span[1] + PARTY_GAP / 2.0;
                assert!(!people.free_at([3.0, y]) && plan(&people, core_start, [3.0, y]).is_none(), "{at}: party core at y {y} open");
            }
            for (i, s) in w.slots.iter().enumerate() {
                assert_eq!(w.slot_at(s.places.in_bed), Some(i), "{at}");
                assert_eq!(w.slot_at(s.places.bathroom_inside), Some(i), "{at}: the en-suite in its slot");
            }
            let found = vigil_world::footprint::overlapping(&w.layout, &[]);
            assert!(found.is_empty(), "{at}: {found:#?}");
            let fronts = vigil_world::footprint::blocked_fronts(&w.layout);
            assert!(fronts.is_empty(), "{at}: {fronts:#?}");
            let swept = vigil_world::footprint::swept_leaves(&w.layout, &[]);
            assert!(swept.is_empty(), "{at}: {swept:#?}");
        }
    }

    /// The segment from `a` to `b` passes through the inside of `r` (touching
    /// its sides or corners does not), exact: the segment clipped against
    /// the rectangle's two slabs, shrunk by 1e-5 m.
    fn through(r: &vigil_nav::shape::Rect, a: [f32; 2], b: [f32; 2]) -> bool {
        let [u, v] = r.axes();
        let local = |p: [f32; 2]| {
            let d = [(p[0] - r.c[0]) as f64, (p[1] - r.c[1]) as f64];
            [d[0] * u[0] as f64 + d[1] * u[1] as f64, d[0] * v[0] as f64 + d[1] * v[1] as f64]
        };
        let (la, lb) = (local(a), local(b));
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        for k in 0..2 {
            let h = r.half[k] as f64 - 1e-5;
            let d = lb[k] - la[k];
            if d.abs() < 1e-12 {
                if la[k].abs() >= h {
                    return false;
                }
                continue;
            }
            let (s0, s1) = ((-h - la[k]) / d, (h - la[k]) / d);
            t0 = t0.max(s0.min(s1));
            t1 = t1.min(s0.max(s1));
        }
        t0 < t1
    }

    /// Shortest routes among rectangles (a visibility graph, exact for a
    /// point among them): from every point of `starts` to the nearest of
    /// `targets`, through the free floor between `obstacles`. The nodes are
    /// the obstacles' corners, 1 mm out. Returns, per start, its length and
    /// waypoints (start first, target last), or None when no route joins it.
    fn routes(obstacles: &[vigil_nav::shape::Rect], targets: &[[f32; 2]], starts: &[[f32; 2]]) -> Vec<Option<(f32, Vec<[f32; 2]>)>> {
        use std::cmp::Ordering;
        use std::collections::BinaryHeap;
        let inside = |p: [f32; 2]| obstacles.iter().any(|o| o.distance_to(p) < 0.0);
        let clear = |a: [f32; 2], b: [f32; 2]| obstacles.iter().all(|o| !through(o, a, b));
        let mut nodes: Vec<[f32; 2]> = targets.to_vec();
        for o in obstacles {
            let [u, v] = o.axes();
            for (su, sv) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                let (hu, hv) = (o.half[0] + 0.001, o.half[1] + 0.001);
                let p = [o.c[0] + su * hu * u[0] + sv * hv * v[0], o.c[1] + su * hu * u[1] + sv * hv * v[1]];
                if !inside(p) {
                    nodes.push(p);
                }
            }
        }
        // Dijkstra from the targets over the nodes.
        #[derive(PartialEq)]
        struct Open(f32, usize);
        impl Eq for Open {}
        impl PartialOrd for Open {
            fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
                Some(self.cmp(o))
            }
        }
        impl Ord for Open {
            fn cmp(&self, o: &Self) -> Ordering {
                o.0.total_cmp(&self.0)
            }
        }
        let n = nodes.len();
        let mut dist = vec![f32::INFINITY; n];
        let mut next = vec![usize::MAX; n];
        let mut heap = BinaryHeap::new();
        for (i, d) in dist.iter_mut().enumerate().take(targets.len()) {
            *d = 0.0;
            heap.push(Open(0.0, i));
        }
        while let Some(Open(d, i)) = heap.pop() {
            if d > dist[i] {
                continue;
            }
            for j in 0..n {
                if j == i || dist[j] <= d {
                    continue;
                }
                let nd = d + vigil_nav::geom::dist(nodes[i], nodes[j]);
                if nd < dist[j] && clear(nodes[i], nodes[j]) {
                    dist[j] = nd;
                    next[j] = i;
                    heap.push(Open(nd, j));
                }
            }
        }
        starts
            .iter()
            .map(|&p| {
                let mut by: Vec<(f32, usize)> = (0..n).filter(|&i| dist[i].is_finite()).map(|i| (vigil_nav::geom::dist(p, nodes[i]) + dist[i], i)).collect();
                by.sort_by(|a, b| a.0.total_cmp(&b.0));
                let best = by.into_iter().find(|&(_, i)| clear(p, nodes[i]));
                best.map(|(d, mut i)| {
                    let mut way = vec![p, nodes[i]];
                    while next[i] != usize::MAX {
                        i = next[i];
                        way.push(nodes[i]);
                    }
                    (d, way)
                })
            })
            .collect()
    }

    /// The route finder's own check: around a wall with a gap, the route
    /// goes through the gap, its length the two legs'.
    #[test]
    fn a_route_goes_round_what_is_in_its_way() {
        let wall = vigil_nav::shape::Rect::segment([2.0, -2.0], [2.0, 1.0], 0.1);
        let r = routes(&[wall], &[[4.0, 0.0]], &[[0.0, 0.0], [5.0, 0.0]]);
        let (d, way) = r[0].clone().unwrap();
        // Over the wall's end: to its near corner, across its 0.1 m (1 mm out each side), down to the target.
        let expect = 2.0 * (1.949f32.powi(2) + 1.001f32.powi(2)).sqrt() + 0.102;
        assert!((d - expect).abs() < 0.002 && way.len() == 4, "{d} vs {expect}: {way:?}");
        assert!((r[1].clone().unwrap().0 - 1.0).abs() < 1e-5);
    }

    /// N-13: travel distance to the nearest storey exit, Approved Document B
    /// vol 2 Table 2.1 (p. 14), purpose group 2(a) Residential
    /// (institutional): 9 m where travel is in one direction only, 18 m in
    /// more than one. Travel distance (App. A, p. 136): "The distance that a
    /// person would travel from any point within the floor area to the
    /// nearest storey exit, determined by the layout of walls, partitions
    /// and fittings", "measured as the shortest route" (D3, p. 175); for
    /// 2(a) from any point in the room (Table 2.1's note 2 is 2(b)'s). The
    /// two corridor-end doors are the storey exits (doors in compartment
    /// walls, App. A).
    /// - Inside each apartment: from every free point of a 5 cm grid over
    ///   the bedroom, the living room and the en-suite to the entry door's
    ///   opening, round the walls (through doorways) and the fixed items
    ///   (bed, wardrobe, nightstand, WC, basin, shower seat folded down
    ///   (0.455 m wide [D: scaled from ADM Diagram 24]), table, sofa,
    ///   armchair, dock): as a point (the shortest), and as the 0.22 m
    ///   person disc (the obstacles grown by it as rectangles: a little
    ///   longer at corners). One direction only.
    /// - In the corridor: from the entry door's opening to each corridor end
    ///   (its centre line at y 0 and at the north block's wall), straight
    ///   (the corridor is clear). More than one direction.
    /// Per apartment of each layout (before N-07, A1, B): the inside maximum
    /// ≤ 9 m, and it plus the nearer corridor end ≤ 18 m, PASS or FAIL with
    /// the margin. Printed (`--nocapture`); a measurement: nothing moves to
    /// pass it. Measured 2026-11-15: every apartment fails the 9 m on all
    /// three layouts as a point (before N-07 9.29 m, A1 9.28, B 9.50, from
    /// the bedroom's north-west corner), and B's apt-3 and apt-6 fail the
    /// 18 m (18.12 m).
    #[test]
    fn n_13_travel_distance_to_the_nearest_storey_exit_on_each_layout() {
        use vigil_world::apartment::n07::{build_option, pre_n07, EnsuiteOption};
        let layouts: [(&str, fn() -> Apartment, Option<[f32; 2]>); 3] = [
            ("before N-07", pre_n07, None),
            ("A1NoSofa", || build_option(EnsuiteOption::A1NoSofa), Some(EnsuiteOption::A1NoSofa.clear_sw())),
            ("B", vigil_world::apartment::n07::b_before_c1, Some(apartment::ENSUITE_CLEAR_SW)),
        ];
        for (name, make, en_suite) in layouts {
            let apt = make();
            let obstacles = travel_obstacles(&apt, en_suite);
            let targets = opening_points(&apt.layout, "door-entry");
            let points = floor_points(&apt.layout);
            let door = apt.layout.openings.iter().find(|o| o.id == "door-entry").expect("the entry door");
            for (variant, r) in [("a point", 0.0f32), ("the 0.22 m disc", 0.22)] {
                let grown = grow(&obstacles, r);
                let free_targets: Vec<[f32; 2]> = targets.iter().copied().filter(|&t| grown.iter().all(|o| o.distance_to(t) >= 0.0)).collect();
                let free: Vec<[f32; 2]> = points.iter().copied().filter(|&q| grown.iter().all(|o| o.distance_to(q) > 0.0)).collect();
                let found = routes(&grown, &free_targets, &free);
                let unreached = found.iter().filter(|f| f.is_none()).count();
                let (max_d, way) = found.iter().flatten().max_by(|a, b| a.0.total_cmp(&b.0)).cloned().expect("some route");
                println!("N-13 {name}, inside, as {variant}: {} free points (5 cm), {unreached} with no route; the farthest {max_d:.2} m from ({:.2}, {:.2}), by {}", free.len(), way[0][0], way[0][1], waypoints(&way));
                let w = build_with(make());
                for s in &w.slots {
                    let (end, along) = nearest_end(&w, s.placement.to_wing([8.5, door.offset_m + door.width_m / 2.0]));
                    let total = max_d + along;
                    println!(
                        "N-13 {name}, {}, as {variant}: inside {max_d:.2} m (one direction, 9 m): {}; nearest corridor end ({:.2}, {:.2}) {along:.2} m; total {total:.2} m (18 m): {}",
                        s.id,
                        verdict(max_d, 9.0),
                        end[0],
                        end[1],
                        verdict(total, 18.0)
                    );
                }
            }
        }
    }

    /// N-13's obstacles in the apartment's frame: its walls cut at their
    /// openings, the fixed items (bed, wardrobe, nightstand, WC, basin,
    /// table, sofa, armchair, dock) and the en-suite's folded shower seat
    /// (0.455 m wide [D: scaled from ADM Diagram 24]), when it has one.
    fn travel_obstacles(apt: &Apartment, en_suite: Option<[f32; 2]>) -> Vec<vigil_nav::shape::Rect> {
        use vigil_world::footprint::{furniture_rect, wall_pieces};
        use FurnitureKind::*;
        let l = &apt.layout;
        let mut obstacles = wall_pieces(l);
        obstacles.extend(l.furniture.iter().filter(|f| matches!(f.kind, Bed | Wardrobe | Nightstand | Toilet | Sink | Table | Sofa | Armchair | RobotDock)).map(furniture_rect));
        if let Some(sw) = en_suite {
            let seat = vigil_world::apartment::ensuite::ensuite(sw).fittings.shower_seat;
            let (p, w) = (seat.projection_m, 0.455);
            obstacles.push(vigil_nav::shape::Rect { c: [seat.centre[0] - p / 2.0, seat.centre[1]], yaw: 0.0, half: [p / 2.0, w / 2.0] });
        }
        obstacles
    }

    /// 21 points across opening `id`, on its wall's centre line.
    fn opening_points(l: &Layout, id: &str) -> Vec<[f32; 2]> {
        let o = l.openings.iter().find(|o| o.id == id).unwrap_or_else(|| panic!("the opening {id}"));
        let w = l.walls.iter().find(|w| w.id == o.wall_id).expect("its wall");
        let len = vigil_nav::geom::dist(w.a, w.b);
        let u = [(w.b[0] - w.a[0]) / len, (w.b[1] - w.a[1]) / len];
        (0..=20).map(|k| o.offset_m + o.width_m * k as f32 / 20.0).map(|s| [w.a[0] + s * u[0], w.a[1] + s * u[1]]).collect()
    }

    /// The 5 cm grid's points inside the apartment's rooms.
    fn floor_points(l: &Layout) -> Vec<[f32; 2]> {
        let mut points = Vec::new();
        for i in 0..(8.5 / 0.05) as usize {
            for j in 0..(5.0 / 0.05) as usize {
                let q = [0.025 + i as f32 * 0.05, 0.025 + j as f32 * 0.05];
                if l.rooms.iter().any(|r| r.contains(q)) {
                    points.push(q);
                }
            }
        }
        points
    }

    /// The obstacles grown by `r` as rectangles (a disc of radius `r` among
    /// them, as a point among these: a little longer at the corners).
    fn grow(obstacles: &[vigil_nav::shape::Rect], r: f32) -> Vec<vigil_nav::shape::Rect> {
        obstacles.iter().map(|o| vigil_nav::shape::Rect { half: [o.half[0] + r, o.half[1] + r], ..*o }).collect()
    }

    fn waypoints(way: &[[f32; 2]]) -> String {
        way.iter().map(|p| format!("({:.2}, {:.2})", p[0], p[1])).collect::<Vec<_>>().join(" -> ")
    }

    fn verdict(d: f32, limit: f32) -> String {
        format!("{} ({:+.2} m)", if d <= limit { "PASS" } else { "FAIL" }, limit - d)
    }

    /// The nearer corridor end (its centre line's end) to a wing point on
    /// the corridor, straight (the corridor is clear), and its distance.
    fn nearest_end(w: &Wing, from: [f32; 2]) -> ([f32; 2], f32) {
        [[w.corridor_x, w.corridor_y[0]], [w.corridor_x, w.corridor_y[1]]].into_iter().map(|e| (e, vigil_nav::geom::dist(from, e))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap()
    }

    /// N-13's facts for B: what lies beyond each of the apartment's outer
    /// walls (and the en-suite's east wall, on the notch), per apartment of
    /// the wing, from the wing's layout: probed 0.1 m beyond the wall's face
    /// every 0.25 m along it, and named by the wing room there (another
    /// apartment's, the corridor, a block's), "the corridor's alcove" (the
    /// notch, no room, open to the corridor), "the party core" (the 0.2 m
    /// solid core between rows, no room inside the wing) or "outside"
    /// (beyond the wing's footprint). Consecutive probes with the same
    /// answer are one stretch. Printed (`--nocapture`).
    #[test]
    fn n_13_what_lies_beyond_each_outer_wall_of_b() {
        let apt = apartment::build();
        let w = build_with(apartment::build());
        let (lo, hi) = ([0.0f32, -SOUTH_D], [w.east(), w.corridor_y[1] + NORTH_D]);
        for s in &w.slots {
            let mut rows = Vec::new();
            for id in ["w-west", "w-south", "w-north", "w-east", "w-living-north", "w-bath-east"] {
                let wall = apt.layout.walls.iter().find(|x| x.id == id).expect("the wall");
                let len = vigil_nav::geom::dist(wall.a, wall.b);
                let u = [(wall.b[0] - wall.a[0]) / len, (wall.b[1] - wall.a[1]) / len];
                // Outward: away from the apartment's own room at the wall's middle.
                let mid = [(wall.a[0] + wall.b[0]) / 2.0, (wall.a[1] + wall.b[1]) / 2.0];
                let n0 = [-u[1], u[0]];
                let side = |sign: f32| [mid[0] + sign * 0.1 * n0[0], mid[1] + sign * 0.1 * n0[1]];
                let sign = if apt.layout.rooms.iter().any(|r| r.contains(side(1.0))) { -1.0 } else { 1.0 };
                let off = wall.thickness_m / 2.0 + 0.1;
                let mut stretches: Vec<(f32, f32, String)> = Vec::new();
                let mut t = 0.125f32;
                while t < len {
                    let local = [wall.a[0] + t * u[0] + sign * off * n0[0], wall.a[1] + t * u[1] + sign * off * n0[1]];
                    let p = s.placement.to_wing(local);
                    let what = if let Some(r) = w.layout.rooms.iter().find(|r| r.contains(p)) {
                        r.id.clone()
                    } else if local[0] > w.notch[0] && local[1] > w.notch[1] && local[0] < w.span[0] && local[1] < w.span[1] {
                        "the corridor's alcove".into()
                    } else if (lo[0]..=hi[0]).contains(&p[0]) && (lo[1]..=hi[1]).contains(&p[1]) {
                        "the party core".into()
                    } else {
                        "outside".into()
                    };
                    match stretches.last_mut() {
                        Some(last) if last.2 == what => last.1 = t,
                        _ => stretches.push((t, t, what)),
                    }
                    t += 0.25;
                }
                let at = |t: f32| {
                    let q = [wall.a[0] + t * u[0], wall.a[1] + t * u[1]];
                    format!("({:.2}, {:.2})", q[0], q[1])
                };
                let parts: Vec<String> = stretches.iter().map(|(t0, t1, what)| format!("{}-{} {what}", at((t0 - 0.125).max(0.0)), at((t1 + 0.125).min(len)))).collect();
                rows.push(format!("{id}: {}", parts.join("; ")));
            }
            println!("N-13 B, {}: {}", s.id, rows.join(" | "));
        }
    }

    /// N-13, test-only candidates for a second exit from B's suite (the
    /// apartment unchanged; each candidate one 0.90 m door [D: position]),
    /// measured as N-13 measures (above), PASS or FAIL with the margin. A
    /// candidate is not a choice:
    /// - C1, the bedroom's west wall to outside (a final exit: travel ends
    ///   there), y 0.52-1.42, between the lamp and the dock [D];
    /// - C2, the en-suite's east wall to the corridor's alcove (then the
    ///   corridor, round the alcove's mouth corner to either end),
    ///   y 2.35-3.25, south of the shower's curtain [D];
    /// - C3, the living room's north wall to the corridor's alcove,
    ///   x 7.36-8.26 [D], behind the table and the plant.
    /// The other outer walls give no candidate: w-east already has the entry
    /// door, and w-south and w-north face the party core (a block's room in
    /// two apartments each, which the layout does not make a protected area).
    /// Per point the nearer of the two suite exits counts: inside, the
    /// largest distance to the nearer exit (against 9 m), and the total, the
    /// largest of the shorter way out to a storey or final exit (18 m). Also
    /// printed: the farthest point's distance to the entry door alone; from
    /// the toilet approach to each door (a carer coming in); the clearance of each
    /// item within 1 m of the new opening; whether the room camera sees the
    /// opening (its middle on the room's face, 0.1, 1.0 and 1.9 m up); the
    /// wall that gets the opening (DEVICES' solve).
    #[test]
    fn n_13_second_exit_candidates_on_b() {
        use vigil_world::footprint::furniture_rect;
        // (name, wall, offset along it, a final exit, the room's side of the wall).
        let candidates = [
            ("C1, the bedroom's west wall to outside, y 0.52-1.42", "w-west", 4.72 - 1.42, true, [1.0f32, 0.0]),
            ("C2, the en-suite's east wall to the corridor's alcove, y 2.35-3.25", "w-bath-east", 0.15, false, [-1.0, 0.0]),
            ("C3, the living room's north wall to the corridor's alcove, x 7.36-8.26", "w-living-north", 0.24, false, [0.0, -1.0]),
        ];
        for (name, wall_id, offset_m, final_exit, inward) in candidates {
            let make = || {
                let mut a = vigil_world::apartment::n07::b_before_c1();
                a.layout.openings.push(opening("door-exit-2", wall_id, OpeningKind::Door, offset_m, 0.90));
                a
            };
            let apt = make();
            let l = &apt.layout;
            // The way to the entry door stays inside the apartment (the new
            // door closed: the obstacles here know nothing beyond its walls,
            // so through the new door it could come back round outside);
            // the way to the new door is through the apartment as it is.
            let entry_obstacles = travel_obstacles(&vigil_world::apartment::n07::b_before_c1(), Some(apartment::ENSUITE_CLEAR_SW));
            let obstacles = travel_obstacles(&apt, Some(apartment::ENSUITE_CLEAR_SW));
            let (entry, second) = (opening_points(l, "door-entry"), opening_points(l, "door-exit-2"));
            let points = floor_points(l);
            let w = build_with(make());
            let door = l.openings.iter().find(|o| o.id == "door-entry").expect("the entry door");
            let mid = second[10];
            println!("N-13 B + {name}: the opening in apt-N/{wall_id} at ({:.2}, {:.2})-({:.2}, {:.2})", second[0][0], second[0][1], second[20][0], second[20][1]);
            for (variant, r) in [("a point", 0.0f32), ("the 0.22 m disc", 0.22)] {
                let (grown, entry_grown) = (grow(&obstacles, r), grow(&entry_obstacles, r));
                let free_of = |pts: &[[f32; 2]], obs: &[vigil_nav::shape::Rect]| pts.iter().copied().filter(|&t| obs.iter().all(|o| o.distance_to(t) >= 0.0)).collect::<Vec<_>>();
                let free: Vec<[f32; 2]> = points.iter().copied().filter(|&q| grown.iter().all(|o| o.distance_to(q) > 0.0)).collect();
                let (to_entry, to_second) = (routes(&entry_grown, &free_of(&entry, &entry_grown), &free), routes(&grown, &free_of(&second, &grown), &free));
                let d = |f: &Option<(f32, Vec<[f32; 2]>)>| f.as_ref().map_or(f32::INFINITY, |f| f.0);
                let nearer: Vec<f32> = to_entry.iter().zip(&to_second).map(|(a, b)| d(a).min(d(b))).collect();
                let (k, inside) = nearer.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).expect("some point");
                let entry_max = to_entry.iter().map(d).filter(|v| v.is_finite()).fold(0.0f32, f32::max);
                println!(
                    "N-13 B + {name}, as {variant}: the farthest point from the nearer suite exit ({:.2}, {:.2}), {inside:.2} m (9 m): {}; to the entry door alone the farthest is {entry_max:.2} m",
                    free[k][0],
                    free[k][1],
                    verdict(inside, 9.0)
                );
                let wc = routes(&entry_grown, &free_of(&entry, &entry_grown), &[apt.places.bathroom_inside]);
                let wc2 = routes(&grown, &free_of(&second, &grown), &[apt.places.bathroom_inside]);
                println!("N-13 B + {name}, as {variant}: from the toilet approach to the entry door {:.2} m, to the new door {:.2} m", d(&wc[0]), d(&wc2[0]));
                for s in &w.slots {
                    let (_, entry_end) = nearest_end(&w, s.placement.to_wing([8.5, door.offset_m + door.width_m / 2.0]));
                    let after_second = if final_exit {
                        0.0
                    } else {
                        // Out of the alcove round one of its mouth's corners, then
                        // straight to either end (each such way is clear).
                        let ends = [[w.corridor_x, w.corridor_y[0]], [w.corridor_x, w.corridor_y[1]]];
                        [[w.span[0], w.notch[1]], [w.span[0], w.span[1]]]
                            .into_iter()
                            .flat_map(|c| ends.map(|e| vigil_nav::geom::dist(mid, c) + vigil_nav::geom::dist(s.placement.to_wing(c), e)))
                            .fold(f32::INFINITY, f32::min)
                    };
                    let total = to_entry.iter().zip(&to_second).map(|(a, b)| (d(a) + entry_end).min(d(b) + after_second)).fold(0.0f32, f32::max);
                    println!(
                        "N-13 B + {name}, {}, as {variant}: inside {inside:.2} m (9 m): {}; after the new door {after_second:.2} m; total {total:.2} m (18 m): {}",
                        s.id,
                        verdict(inside, 9.0),
                        verdict(total, 18.0)
                    );
                }
            }
            let near: Vec<String> = l
                .furniture
                .iter()
                .filter(|f| f.kind != FurnitureKind::Walker)
                .map(|f| (f.id.clone(), furniture_rect(f)))
                .map(|(n, o)| (n, second.iter().map(|&q| o.distance_to(q)).fold(f32::INFINITY, f32::min)))
                .filter(|(_, g)| *g < 1.0)
                .map(|(n, g)| format!("{n} {g:.2} m"))
                .collect();
            println!("N-13 B + {name}: items within 1.0 m of the opening: {}", if near.is_empty() { "none".into() } else { near.join(", ") });
            let cam = vigil_world::pose_check::room_camera(&apt);
            let face = [mid[0] + 0.07 * inward[0], mid[1] + 0.07 * inward[1]];
            let seen: Vec<String> = [0.1f64, 1.0, 1.9].iter().map(|&z| format!("{z} m up: {}", if cam.sees(face, z) { "seen" } else { "not seen" })).collect();
            println!("N-13 B + {name}: the room camera and the opening's middle, {}", seen.join(", "));
        }
    }

    /// The apartment with the patio door's latch released (the fire alarm;
    /// not modelled in the simulation, which never passes it): its leaf has
    /// no closer, so its doorway is a doorway to every grid and obstacle.
    fn released(mut apt: Apartment) -> Apartment {
        let o = apt.layout.openings.iter_mut().find(|o| o.id == apartment::PATIO_DOOR_ID).expect("the patio door");
        o.leaf.as_mut().expect("its leaf").closer = DoorCloser::None;
        apt.map = vigil_world::apartment::rasterise(&apt.layout);
        apt
    }

    /// N-13 on the final plan, B with C1 (vigil-world `apartment::build`:
    /// the patio door to the garden, a final exit, its latch released by the
    /// fire alarm). A landing check (the layout landing procedure, step 3).
    /// - Approved Document B vol 2 Table 2.1 (p. 14), purpose group 2(a), as
    ///   N-13 measures (`n_13_travel_distance…`): inside, the largest
    ///   distance from a free point to the nearer suite exit, as a point and
    ///   as the 0.22 m disc, at most 9 m (one direction); the worst total,
    ///   the shorter way out to a storey exit (the corridor's fire doors) or
    ///   the final exit, at most 18 m (more than one).
    /// - 2.11(b) (p. 16), "The inner room is not a bedroom": the bedroom's
    ///   own doors, in every apartment, the patio door to outside, so its
    ///   escape no longer passes through another room.
    /// - 2.11(d) and (e) for the en-suite (the inner room, the bedroom its
    ///   access room): from every free point of the en-suite to the patio
    ///   door with the living room's door shut (the escape through one
    ///   access room, within Table 2.1); B's en-suite failed (d), escaping
    ///   only through two access rooms.
    #[test]
    fn n_13_c1_travel_distance_and_inner_rooms_on_the_final_plan() {
        let apt = released(apartment::build());
        let l = apt.layout.clone();
        let sw = Some(apartment::ENSUITE_CLEAR_SW);
        let patio_id = apartment::PATIO_DOOR_ID;
        // The way to the entry door stays inside (the patio door shut); the
        // way to the patio door goes through the apartment as it is.
        let shut = {
            let mut a = apartment::build();
            a.layout.openings.retain(|o| o.id != patio_id);
            a
        };
        let entry_obstacles = travel_obstacles(&shut, sw);
        let obstacles = travel_obstacles(&apt, sw);
        let (entry, patio) = (opening_points(&l, "door-entry"), opening_points(&l, patio_id));
        let points = floor_points(&l);
        let w = build();
        let door = l.openings.iter().find(|o| o.id == "door-entry").expect("the entry door");
        let bath = l.rooms.iter().find(|r| r.id == "bathroom").expect("the en-suite").clone();
        // 2.11(d)'s route: the living room's door shut too.
        let one_room = {
            let mut a = released(apartment::build());
            a.layout.openings.retain(|o| o.id != "door-living");
            a
        };
        let one_room_obstacles = travel_obstacles(&one_room, sw);
        let d = |f: &Option<(f32, Vec<[f32; 2]>)>| f.as_ref().map_or(f32::INFINITY, |f| f.0);
        for (variant, r) in [("a point", 0.0f32), ("the 0.22 m disc", 0.22)] {
            let (grown, entry_grown, one_grown) = (grow(&obstacles, r), grow(&entry_obstacles, r), grow(&one_room_obstacles, r));
            let free_of = |pts: &[[f32; 2]], obs: &[vigil_nav::shape::Rect]| pts.iter().copied().filter(|&t| obs.iter().all(|o| o.distance_to(t) >= 0.0)).collect::<Vec<_>>();
            let free: Vec<[f32; 2]> = points.iter().copied().filter(|&q| grown.iter().all(|o| o.distance_to(q) > 0.0)).collect();
            let (to_entry, to_patio) = (routes(&entry_grown, &free_of(&entry, &entry_grown), &free), routes(&grown, &free_of(&patio, &grown), &free));
            let nearer: Vec<f32> = to_entry.iter().zip(&to_patio).map(|(a, b)| d(a).min(d(b))).collect();
            let unreached = nearer.iter().filter(|v| !v.is_finite()).count();
            let (k, inside) = nearer.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).expect("some point");
            let way = if d(&to_entry[k]) <= d(&to_patio[k]) { &to_entry[k] } else { &to_patio[k] };
            let entry_max = to_entry.iter().map(d).filter(|v| v.is_finite()).fold(0.0f32, f32::max);
            println!(
                "N-13 C1, as {variant}: {} free points, {unreached} with no route; the farthest from the nearer suite exit ({:.2}, {:.2}), {inside:.2} m (9 m): {}, by {}; to the entry door alone the farthest is {entry_max:.2} m",
                free.len(),
                free[k][0],
                free[k][1],
                verdict(inside, 9.0),
                way.as_ref().map_or("no route".into(), |w| waypoints(&w.1))
            );
            assert!(unreached == 0 && inside <= 9.0, "C1 inside {inside:.2} m as {variant}");
            let mut worst = (0.0f32, String::new());
            for s in &w.slots {
                let (_, entry_end) = nearest_end(&w, s.placement.to_wing([8.5, door.offset_m + door.width_m / 2.0]));
                let total = to_entry.iter().zip(&to_patio).map(|(a, b)| (d(a) + entry_end).min(d(b))).fold(0.0f32, f32::max);
                println!("N-13 C1, {}, as {variant}: inside {inside:.2} m (9 m): {}; total {total:.2} m (18 m): {}", s.id, verdict(inside, 9.0), verdict(total, 18.0));
                if total > worst.0 {
                    worst = (total, s.id.clone());
                }
            }
            println!("N-13 C1, as {variant}: the worst total {:.2} m ({}): {}", worst.0, worst.1, verdict(worst.0, 18.0));
            assert!(worst.0 <= 18.0, "C1 total {:.2} m as {variant}", worst.0);
            // 2.11(d), (e): the en-suite to the bedroom's exits.
            let en_suite: Vec<[f32; 2]> = free.iter().copied().filter(|&q| bath.contains(q) && one_grown.iter().all(|o| o.distance_to(q) > 0.0)).collect();
            let via_bedroom = routes(&one_grown, &free_of(&patio, &one_grown), &en_suite);
            let far = via_bedroom.iter().zip(&en_suite).filter_map(|(f, q)| f.as_ref().map(|f| (f.0, *q, f.1.clone()))).max_by(|a, b| a.0.total_cmp(&b.0));
            let unrouted = via_bedroom.iter().filter(|f| f.is_none()).count();
            let (v, q, way) = far.expect("an en-suite point routed");
            println!(
                "N-13 C1, as {variant}: 2.11(d)/(e), the en-suite's {} free points to the patio door through the bedroom alone (the living room's door shut), {unrouted} unrouted: the farthest ({:.2}, {:.2}) {v:.2} m (9 m): {}, by {}",
                en_suite.len(),
                q[0],
                q[1],
                verdict(v, 9.0),
                waypoints(&way)
            );
            assert!(unrouted == 0 && v <= 9.0, "the en-suite's way out through the bedroom alone, as {variant}");
        }
        // 2.11(b): the bedroom's doors and what lies beyond each.
        let probe = |s: &AptSlot, local: [f32; 2]| {
            let p = s.placement.to_wing(local);
            let (lo, hi) = ([0.0f32, -SOUTH_D], [w.east(), w.corridor_y[1] + NORTH_D]);
            if let Some(r) = w.layout.rooms.iter().find(|r| r.contains(p)) {
                r.id.clone()
            } else if (lo[0]..=hi[0]).contains(&p[0]) && (lo[1]..=hi[1]).contains(&p[1]) {
                "inside the wing's footprint, no room".into()
            } else {
                "outside".into()
            }
        };
        let mid_y = (apartment::PATIO_Y_M[0] + apartment::PATIO_Y_M[1]) / 2.0;
        for s in &w.slots {
            let beyond = probe(s, [-0.16, mid_y]);
            println!("N-13 C1, {}: 2.11(b), the bedroom's doors: the patio door (w-west) to {beyond}; door-living to {}; door-bath to {}", s.id, probe(s, [4.66, 0.95]), probe(s, [4.66, 4.0]));
            assert_eq!(beyond, "outside", "{}: the patio door does not lead outside", s.id);
        }
    }

    /// B1 (the engineering review, 2026-11-15): the corridor's compartment walls and
    /// their fire doors at both ends make travel from every apartment door
    /// possible in two directions. Approved Document B vol 2 Table 2.1 (p.
    /// 14), purpose group 2(a) "Residential (institutional)": "9" m "One
    /// direction only", "18" m "More than one direction". Every apartment's
    /// entry door, out to the corridor's centre line and along it to the nearer corridor
    /// fire door (the corridor is clear, so straight), is within 18 m; a
    /// failure is reported, not adjusted. Also printed: each fire door's
    /// share of its compartment wall against Appendix C 8's 25 % (p. 166,
    /// "Where it is practicable to maintain a clear space on both sides of
    /// the doorway, the above percentage may be greater").
    #[test]
    fn b1_every_apartment_door_is_within_the_two_direction_limit() {
        let w = build();
        let ends: Vec<([f32; 2], &str)> = CORRIDOR_DOOR_IDS
            .iter()
            .map(|id| {
                let o = w.layout.openings.iter().find(|o| o.id == *id).unwrap_or_else(|| panic!("no {id}"));
                let wall = w.layout.walls.iter().find(|x| x.id == o.wall_id).unwrap();
                let s = o.offset_m + o.width_m / 2.0;
                let len = vigil_nav::geom::dist(wall.a, wall.b);
                println!("B1: {id} in {} ({:.2} m), {:.2} m wide: {:.0} % of the wall (Appendix C 8: 25 %, more with a clear space both sides)", wall.id, len, o.width_m, 100.0 * o.width_m / len);
                ([wall.a[0] + (wall.b[0] - wall.a[0]) * s / len, wall.a[1] + (wall.b[1] - wall.a[1]) * s / len], *id)
            })
            .collect();
        let door = w.apartment.layout.openings.iter().find(|o| o.id == "door-entry").unwrap();
        let mut worst = 0.0f32;
        for s in &w.slots {
            let at = s.placement.to_wing([8.5, door.offset_m + door.width_m / 2.0]);
            let to: Vec<(f32, &str)> = ends.iter().map(|(e, id)| ((at[0] - e[0]).abs() + (at[1] - e[1]).abs(), *id)).collect();
            let (near, id) = to.iter().cloned().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
            println!("B1, {}: its door at ({:.2}, {:.2}) to {} {:.2} m, to {} {:.2} m; the nearer {id} {near:.2} m (18 m): {}", s.id, at[0], at[1], to[0].1, to[0].0, to[1].1, to[1].0, verdict(near, 18.0));
            worst = worst.max(near);
        }
        println!("B1: the farthest apartment door from the nearer corridor fire door {worst:.2} m (18 m): {}", verdict(worst, 18.0));
        assert!(worst <= 18.0, "an apartment door {worst:.2} m from the nearer storey exit");
    }

    /// The corridor's fire doors in the wing's layout: in their compartment
    /// walls (fire-separating), each a self-closing fire door with a
    /// hold-open device, opening out of the corridor, its leaf clear of
    /// every item over its swing. Every apartment's entry door has its
    /// resident's closer; each apartment's one varied leaf is its en-suite
    /// door, and the wing passes `check_leaves`.
    #[test]
    fn the_corridors_fire_doors_and_every_apartments_leaves() {
        use vigil_contract::door::{check_leaves, leaf_box, varied_leaf};
        let w = build();
        assert_eq!(check_leaves(&w.layout), Ok(()));
        for (id, room) in CORRIDOR_DOOR_IDS.iter().zip(["entrance", "lounge"]) {
            let o = w.layout.openings.iter().find(|o| o.id == *id).unwrap();
            let leaf = o.leaf.as_ref().unwrap();
            assert_eq!((leaf.closer, leaf.swings_into.as_str()), (DoorCloser::HoldOpenRelease { open_rad: CORRIDOR_DOOR_HELD_RAD }, room));
            let wall = w.layout.walls.iter().find(|x| x.id == o.wall_id).unwrap();
            assert_eq!(wall.construction, Some(WallFunction::FireSeparating.construction(wall.thickness_m)));
            for k in 0..=90 {
                let b = leaf_box(&w.layout, id, (k as f32).to_radians()).unwrap();
                let r = vigil_nav::shape::Rect { c: b.centre, yaw: b.yaw_rad, half: [b.size_m[0] / 2.0, b.size_m[1] / 2.0] };
                for f in &w.layout.furniture {
                    assert!(r.gap(&vigil_world::footprint::furniture_rect(f)) >= 0.0, "{id} at {k} degrees into {}", f.id);
                }
                assert!(b.corners().iter().all(|c| !w.layout.rooms.iter().find(|r| r.id == "corridor").unwrap().contains(*c)), "{id} at {k} degrees in the corridor");
            }
        }
        // The leaves the wing's frames carry (sim.rs `record_frame`: each
        // apartment's `Apt::wing_door_frames`, then the corridor's doors) are
        // every leaf of the wing's layout.
        let mut leafed: Vec<String> = w.layout.openings.iter().filter(|o| o.leaf.is_some()).map(|o| o.id.clone()).collect();
        let mut framed: Vec<String> = w.slots.iter().flat_map(|s| ["door-bath", "door-entry", "door-patio"].map(|d| format!("{}/{d}", s.id))).chain(CORRIDOR_DOOR_IDS.map(String::from)).collect();
        leafed.sort();
        framed.sort();
        assert_eq!(leafed, framed);
        let roster = vigil_day::residents::roster();
        for s in &w.slots {
            let entry = w.layout.openings.iter().find(|o| o.id == format!("{}/door-entry", s.id)).and_then(|o| o.leaf.clone()).unwrap();
            assert_eq!(entry.closer, apartment::entry_closer(roster[s.number as usize - 1].uses_walking_aid), "{}", s.id);
            assert_eq!(varied_leaf(&w.layout, &s.id).unwrap().map(|o| o.id.clone()), Some(format!("{}/door-bath", s.id)));
        }
    }

    /// The wing with the patio doors' leaves closed (latched) is the wing of
    /// the same plan without the openings, cell for cell, and B's but for the
    /// lamp's cells; its routes hold with the leaves closed, and with every
    /// latch released and every leaf open 90° in its garden: staff from the
    /// nurse station to every bed and en-suite, every resident to the
    /// en-suite and the lounge (the wanderer's walk), every robot from its
    /// dock to the bedside, 40 routes, none leaving the building through a
    /// garden. Printed (`--nocapture`).
    #[test]
    fn n_13_c1_the_wings_grid_and_routes_with_the_patio_doors_closed_and_open() {
        let w = build();
        let sealed = {
            let mut a = apartment::build();
            a.layout.openings.retain(|o| o.id != apartment::PATIO_DOOR_ID);
            build_with(a)
        };
        let differ = |g: &Grid, h: &Grid| {
            assert!(g.origin == h.origin && (g.w, g.h) == (h.w, h.h), "the grids' frames");
            (0..g.h).flat_map(|j| (0..g.w).map(move |i| (i, j))).filter(|&c| g.occupied(c) != h.occupied(c)).count()
        };
        let b = build_with(vigil_world::apartment::n07::b_before_c1());
        let mut b_lamp = vigil_world::apartment::n07::b_before_c1();
        b_lamp.layout.furniture.iter_mut().find(|f| f.id == "lamp").unwrap().position = apartment::LAMP_AT;
        let b_lamp = build_with(b_lamp);
        println!(
            "N-13 C1, the leaves closed: {} cells of the wing's grid differ from the plan's without the patio openings, {} from B's wing before C1, {} from B's with its lamp moved too",
            differ(&w.map, &sealed.map),
            differ(&w.map, &b.map),
            differ(&w.map, &b_lamp.map)
        );
        assert_eq!((differ(&w.map, &sealed.map), differ(&w.map, &b_lamp.map)), (0, 0));
        // Each apartment's latch released and its leaf open in its garden.
        let open = build_with(released(apartment::build()));
        let mut ajar = open.map.clone();
        let leaf = vigil_contract::door::leaf_box(&open.apartment.layout, apartment::PATIO_DOOR_ID, vigil_contract::door::DOOR_OPEN_RAD).unwrap();
        for s in &open.slots {
            ajar.fill_box(s.placement.to_wing(leaf.centre), [leaf.size_m[0], leaf.size_m[1]], s.placement.yaw_to_wing(leaf.yaw_rad));
        }
        let (lo, hi) = ([0.0f32, -SOUTH_D], [w.east(), w.corridor_y[1] + NORTH_D]);
        let outside = |q: &[f32; 2]| !((lo[0]..=hi[0]).contains(&q[0]) && (lo[1]..=hi[1]).contains(&q[1]));
        for (state, grid) in [("closed", &w.map), ("open", &ajar)] {
            let people = grid.inflated(0.22);
            let robot = grid.inflated(0.27);
            let start = people.nearest_free(w.nurse_station).unwrap();
            let lounge = people.nearest_free(w.lounge).unwrap();
            let (mut routes_n, mut out_n) = (0usize, 0usize);
            for s in &w.slots {
                let bed = people.nearest_free(s.places.standing_at_bed).unwrap();
                let bath = people.nearest_free(s.places.bathroom_inside).unwrap();
                for (what, a, z) in [("staff to the bed", start, bed), ("staff to the en-suite", start, bath), ("bed to the en-suite", bed, bath), ("bed to the lounge (the wanderer's walk)", bed, lounge)] {
                    let path = plan(&people, a, z).unwrap_or_else(|| panic!("{state}: {}: no route {what}", s.id));
                    routes_n += 1;
                    let n = path.iter().filter(|q| outside(q)).count();
                    if n > 0 {
                        out_n += 1;
                        println!("N-13 C1, the leaves {state}: {}: {what} leaves the building ({n} waypoints outside)", s.id);
                    }
                }
                let dock = s.places.robot_dock;
                let path = plan(&robot, robot.nearest_free([dock.x, dock.y]).unwrap(), robot.nearest_free(s.places.aid_bedside).unwrap()).unwrap_or_else(|| panic!("{state}: {}: the robot to the bedside", s.id));
                routes_n += 1;
                out_n += usize::from(path.iter().any(outside));
            }
            println!("N-13 C1, the leaves {state}: {routes_n} routes (staff, residents, the wanderer's, the robots'), every one found; {out_n} leave the building");
            assert_eq!((routes_n, out_n), (40, 0), "{state}");
        }
    }
}
