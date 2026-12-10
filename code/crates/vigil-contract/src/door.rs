//! Where a hinged door's leaf is at an opening angle: one function,
//! `leaf_box`, for every user (the IR renderer, vigil-optics
//! `frame_scene_with`; the robot's LiDAR scene, vigil-world `lidar_scene`;
//! and their tests). It lives here, below both crates, because vigil-world
//! builds on vigil-optics.
//!
//! The leaf (`DoorLeaf`) is a box the opening's width long, its height
//! high and `thickness_m` thick. It turns about a vertical axis at its hinge
//! jamb (`HingeEnd`) on the wall face of the room it swings into. Closed
//! (0) it fills the opening, its face flush with that wall face; opening, it
//! turns into that room; at π/2 it stands square to the wall, its thickness
//! on the doorway's side of the hinge. `leaf_frame` is the angle-free part
//! (the hinge and the two directions from it), from which anyone standing by
//! the door finds where the leaf cannot reach (`LeafFrame::sweep_radius_m`).
//! A leaf that swings `OUTSIDE` turns into the side of its wall where the
//! layout has no room (a final exit opening outward).
//!
//! What the leaf does when nobody holds it is its closer (`DoorCloser`):
//! `rest_rad(leaf, night)` is the angle it rests at, if it has one, by day or
//! during the home's night programme (a hold-open device is released at
//! night, so its leaf rests closed; every other closer rests the same in
//! both). The one rule the World reads, and the radio solve's inputs are to
//! read (DEVICES' radio inputs, landing-order row B32; the radio scene's
//! exporter, rows B32 and B33, #154, which row B31e retired into). A leaf
//! without a rest (no closer) is the apartment's one varied leaf
//! (`varied_leaf`), whose angle those inputs are to take both ways;
//! `check_leaves` refuses a layout with more than one per apartment, or one
//! outside every apartment.
//! A `Latched` leaf is held shut: no one passes it in the simulation
//! (`passable`), since the latch's release on the fire alarm is not modelled.

use crate::{DoorCloser, DoorLeaf, Layout, Opening, OpeningKind, P2};

/// `DoorLeaf::swings_into` for a leaf that opens away from every room of its
/// layout: into the side of its wall where no room is (the outside).
pub const OUTSIDE: &str = "outside";

/// The angle `leaf` comes to rest at when nobody holds it, rad (0 closed,
/// π/2 open square to the wall): a self-closer's or a latched leaf's 0, a
/// hold-open device's `open_rad` by day and 0 at `night`, a free-swing
/// closer's `left_rad`. None for a leaf without a closer, which stays
/// wherever it was left. `night`: during the home's night programme, when
/// the hold-open device is released and its self-closer shuts the leaf (the
/// hours are the home's: vigil-wing door.rs `night_programme`).
pub fn rest_rad(leaf: &DoorLeaf, night: bool) -> Option<f32> {
    leaf.closer.rest_rad(night)
}

impl DoorCloser {
    /// `door::rest_rad` of a leaf with this closer, by day or at `night`.
    pub fn rest_rad(self, night: bool) -> Option<f32> {
        match self {
            DoorCloser::SelfClosing | DoorCloser::Latched => Some(DOOR_CLOSED_RAD),
            DoorCloser::HoldOpenRelease { open_rad } => Some(if night { DOOR_CLOSED_RAD } else { open_rad }),
            DoorCloser::FreeSwing { left_rad } => Some(left_rad),
            DoorCloser::None => None,
        }
    }
}

/// Whether people and robots pass opening `o` in the simulation: a door,
/// unless its leaf is `Latched` (held shut; its release on the fire alarm
/// is not modelled). Every occupancy grid cuts these doorways and no other.
pub fn passable(o: &Opening) -> bool {
    o.kind == OpeningKind::Door && !o.leaf.as_ref().is_some_and(|l| l.closer == DoorCloser::Latched)
}

/// The apartment an element id of a layout belongs to: the `apt-N` of an
/// `apt-N/…` id (the wing's apartments, vigil-wing layout.rs), else "" when
/// the layout is one apartment's own (none of its openings' ids has that
/// prefix, as vigil-world's apartment). None: outside every apartment (an
/// unprefixed id in a layout whose openings have apartments).
pub fn apartment_of<'a>(layout: &Layout, id: &'a str) -> Option<&'a str> {
    match apartment_prefix(id) {
        Some(apt) => Some(apt),
        None if layout.openings.iter().all(|o| apartment_prefix(&o.id).is_none()) => Some(""),
        None => None,
    }
}

/// The `apt-N` of an `apt-N/…` id (N one or more digits).
fn apartment_prefix(id: &str) -> Option<&str> {
    let (head, _) = id.split_once('/')?;
    let n = head.strip_prefix("apt-")?;
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then_some(head)
}

/// The one leaf of apartment `apartment_id` (`apartment_of`'s: "" for one
/// apartment's own layout) without a rest angle (`rest_rad` None, by day or
/// night alike), if it has
/// one: the leaf whose angle varies with its users (the en-suite's door).
/// Err when the apartment has more than one, naming them (`check_leaves`).
pub fn varied_leaf<'a>(layout: &'a Layout, apartment_id: &str) -> Result<Option<&'a Opening>, String> {
    let varied: Vec<&Opening> = layout
        .openings
        .iter()
        .filter(|o| o.leaf.as_ref().is_some_and(|l| rest_rad(l, false).is_none()) && apartment_of(layout, &o.id) == Some(apartment_id))
        .collect();
    match varied.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(*one)),
        more => Err(format!(
            "layout {:?}: apartment {apartment_id:?} has {} leaves without a rest angle ({}); at most one is supported",
            layout.name,
            more.len(),
            more.iter().map(|o| o.id.as_str()).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// Every leaf of `layout` fits the radio's rule: at most one leaf without a
/// rest angle per apartment (`varied_leaf`), and none outside every
/// apartment (`apartment_of`); every `HoldOpenRelease` and `FreeSwing` angle
/// within closed to open square. The error names every opening that fails.
pub fn check_leaves(layout: &Layout) -> Result<(), String> {
    let mut bad = Vec::new();
    let mut apartments: Vec<&str> = Vec::new();
    for o in &layout.openings {
        let Some(leaf) = &o.leaf else { continue };
        match (apartment_of(layout, &o.id), rest_rad(leaf, false)) {
            (None, None) => bad.push(format!("{} has no rest angle outside every apartment", o.id)),
            (Some(apt), None) if !apartments.contains(&apt) => apartments.push(apt),
            _ => {}
        }
        // By day and at night (whether a leaf has a rest is the same in both).
        for a in [false, true].into_iter().filter_map(|night| rest_rad(leaf, night)) {
            if !(DOOR_CLOSED_RAD..=DOOR_OPEN_RAD).contains(&a) {
                bad.push(format!("{} rests at {a} rad, outside 0..π/2", o.id));
                break;
            }
        }
    }
    for apt in apartments {
        if let Err(e) = varied_leaf(layout, apt) {
            bad.push(e);
        }
    }
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!("layout {:?}: door leaves refused: {}", layout.name, bad.join("; ")))
    }
}

/// Closed: the leaf in the wall (`DoorFrame::open_rad`).
pub const DOOR_CLOSED_RAD: f32 = 0.0;
/// Open square to the wall.
pub const DOOR_OPEN_RAD: f32 = core::f32::consts::FRAC_PI_2;
/// How fast a door leaf turns, rad/s [D]: closed to open (`DOOR_OPEN_RAD`)
/// in 1.5 s. The one rate for the wing's doors (vigil-wing door.rs
/// `BathDoor`) and the perception lab's scripted bathroom visits.
pub const DOOR_RATE_RAD_S: f32 = DOOR_OPEN_RAD / 1.5;
/// Every door leaf's material: its id in the scene manifest
/// (assets/scene/manifest.json `materials`, tools/scene/materials.json), where
/// its NIR albedo, emissivity, radio properties and look are, with their
/// sources. The renderer, the LiDAR and the website all take it from there.
pub const DOOR_LEAF_MATERIAL: &str = "door_wood";

/// A door's leaf without its angle: where it hangs and which ways it turns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeafFrame {
    /// The hinge axis on the floor plan: at the hinge jamb, on the wall face
    /// of the room the leaf swings into.
    pub hinge: P2,
    /// Unit, from the hinge along the closed leaf to the latch jamb.
    pub to_latch: P2,
    /// Unit, the wall's normal into the room the leaf swings into.
    pub into_room: P2,
    /// The opening's width (the leaf's length), the leaf's thickness, and its
    /// floor-to-head extent.
    pub width_m: f32,
    pub thickness_m: f32,
    pub z_m: [f32; 2],
    /// From the wall's centre line to the face the hinge is on.
    pub half_wall_m: f32,
}

impl LeafFrame {
    /// The leaf turned `open_rad` from closed.
    pub fn at(&self, open_rad: f32) -> LeafBox {
        let (e, m, hinge) = (self.to_latch, self.into_room, self.hinge);
        let (sn, cs) = open_rad.sin_cos();
        // Hinge to free edge (closed: along the opening; open: into the room),
        // and swing face to back face (closed: into the wall; open: toward the doorway).
        let u = [e[0] * cs + m[0] * sn, e[1] * cs + m[1] * sn];
        let v = [-m[0] * cs + e[0] * sn, -m[1] * cs + e[1] * sn];
        let (l, t) = (self.width_m, self.thickness_m);
        LeafBox {
            centre: [hinge[0] + u[0] * l / 2.0 + v[0] * t / 2.0, hinge[1] + u[1] * l / 2.0 + v[1] * t / 2.0],
            z_m: self.z_m,
            size_m: [l, t, self.z_m[1] - self.z_m[0]],
            yaw_rad: u[1].atan2(u[0]),
            hinge,
        }
    }

    /// The farthest any part of the leaf comes from the hinge axis, at any
    /// angle: its free edge's outer corner.
    pub fn sweep_radius_m(&self) -> f32 {
        self.width_m.hypot(self.thickness_m)
    }

    /// The floor-plan point `along` from the hinge toward the latch jamb and
    /// `out` from the hinge's wall face into the room the leaf swings into.
    pub fn point(&self, along: f32, out: f32) -> P2 {
        let (e, m) = (self.to_latch, self.into_room);
        [self.hinge[0] + e[0] * along + m[0] * out, self.hinge[1] + e[1] * along + m[1] * out]
    }
}

/// A door leaf at one angle, as a box: `size_m` = [length along its local
/// x (the opening's width), thickness along its local y, height], centred
/// on `centre` (floor plan) from `z_m[0]` to `z_m[1]` above the floor, its
/// local x turned `yaw_rad` from world x (the convention of the wall boxes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeafBox {
    pub centre: P2,
    pub z_m: [f32; 2],
    pub size_m: [f32; 3],
    pub yaw_rad: f32,
    /// The hinge axis on the floor plan: the leaf's corner at the hinge jamb
    /// on the swing side's wall face, the same at every angle.
    pub hinge: P2,
}

/// The leaf of opening `opening_id` in `layout` turned `open_rad` from
/// closed (0 closed, π/2 open square to the wall; see the module docs).
/// None when the layout has no such opening or it has no leaf.
///
/// Panics on a layout that contradicts itself: a leaf in a wall the layout
/// lacks, one swinging into a room that is not beside its wall, or one
/// swinging `OUTSIDE` from a wall with rooms on both sides (or neither).
pub fn leaf_box(layout: &Layout, opening_id: &str, open_rad: f32) -> Option<LeafBox> {
    leaf_frame(layout, opening_id).map(|f| f.at(open_rad))
}

/// The leaf of opening `opening_id` without its angle (`leaf_box` turns it).
/// None and panics as `leaf_box`.
pub fn leaf_frame(layout: &Layout, opening_id: &str) -> Option<LeafFrame> {
    let o = layout.openings.iter().find(|o| o.id == opening_id)?;
    let leaf = o.leaf.as_ref()?;
    let w = layout
        .walls
        .iter()
        .find(|w| w.id == o.wall_id)
        .unwrap_or_else(|| panic!("door {}: the layout has no wall {}", o.id, o.wall_id));
    // The side it swings to: its room's, or for OUTSIDE the side no room is on.
    let room = (leaf.swings_into != OUTSIDE).then(|| {
        layout
            .rooms
            .iter()
            .find(|r| r.id == leaf.swings_into)
            .unwrap_or_else(|| panic!("door {}: the layout has no room {}", o.id, leaf.swings_into))
    });
    let in_side = |p: P2| match room {
        Some(r) => r.contains(p),
        None => !layout.rooms.iter().any(|r| r.contains(p)),
    };
    let (ax, ay) = (w.b[0] - w.a[0], w.b[1] - w.a[1]);
    let len = ax.hypot(ay);
    // Along the wall from a to b, and its left normal.
    let d = [ax / len, ay / len];
    let left = [-d[1], d[0]];
    let half_t = w.thickness_m / 2.0;
    // The swing side: the side of the wall the room lies on, probed just
    // beyond the wall face at the opening's middle.
    let mid = o.offset_m + o.width_m / 2.0;
    let probe = |side: f32| {
        let k = side * (half_t + SIDE_PROBE_M);
        [w.a[0] + d[0] * mid + left[0] * k, w.a[1] + d[1] * mid + left[1] * k]
    };
    let side = match (in_side(probe(1.0)), in_side(probe(-1.0))) {
        (true, false) => 1.0,
        (false, true) => -1.0,
        _ => panic!("door {}: {} is not on one side of wall {}", o.id, leaf.swings_into, w.id),
    };
    let m = [left[0] * side, left[1] * side];
    // The hinge jamb, and the way from it along the closed leaf.
    let (s_hinge, e) = match leaf.hinge {
        crate::HingeEnd::Start => (o.offset_m, d),
        crate::HingeEnd::End => (o.offset_m + o.width_m, [-d[0], -d[1]]),
    };
    let hinge = [w.a[0] + d[0] * s_hinge + m[0] * half_t, w.a[1] + d[1] * s_hinge + m[1] * half_t];
    Some(LeafFrame {
        hinge,
        to_latch: e,
        into_room: m,
        width_m: o.width_m,
        thickness_m: leaf.thickness_m,
        z_m: [o.sill_m, o.sill_m + o.height_m],
        half_wall_m: half_t,
    })
}

/// How far beyond the wall face the swing side is probed, metres: well
/// inside any room, well short of the next wall.
const SIDE_PROBE_M: f32 = 0.05;

impl LeafBox {
    /// The box's four floor-plan corners (one of them `hinge`).
    pub fn corners(&self) -> [P2; 4] {
        let (s, c) = self.yaw_rad.sin_cos();
        let (hl, ht) = (self.size_m[0] / 2.0, self.size_m[1] / 2.0);
        let at = |x: f32, y: f32| [self.centre[0] + c * x - s * y, self.centre[1] + s * x + c * y];
        [at(-hl, -ht), at(hl, -ht), at(hl, ht), at(-hl, ht)]
    }

    /// The floor-plan distance from `p` to the box (0 inside it): a body
    /// disc of radius r at `p` keeps clear of the leaf while this is ≥ r.
    pub fn distance_to(&self, p: P2) -> f32 {
        let (s, c) = self.yaw_rad.sin_cos();
        let (dx, dy) = (p[0] - self.centre[0], p[1] - self.centre[1]);
        let (lx, ly) = (c * dx + s * dy, -s * dx + c * dy);
        let ox = (lx.abs() - self.size_m[0] / 2.0).max(0.0);
        let oy = (ly.abs() - self.size_m[1] / 2.0).max(0.0);
        ox.hypot(oy)
    }
}

/// A test fixture (this crate's tests, and other crates' through the
/// `fixtures` feature): two rooms either side of a north-south wall at x = 2
/// (0.1 m thick), a 0.8 m door in it from y = 1 to 1.8, its leaf on `hinge`
/// swinging west.
#[cfg(any(test, feature = "fixtures"))]
pub fn two_rooms(hinge: crate::HingeEnd) -> Layout {
    use crate::{DoorLeaf, FloorMaterial, Opening, OpeningKind, Room, RoomKind, Wall};
    let room = |id: &str, x0: f32, x1: f32| Room {
        id: id.into(),
        name: id.into(),
        kind: RoomKind::Bedroom,
        polygon: vec![[x0, 0.0], [x1, 0.0], [x1, 3.0], [x0, 3.0]],
        floor: FloorMaterial::Oak,
    };
    Layout {
        name: "t".into(),
        ceiling_height_m: 2.4,
        rooms: vec![room("west", 0.0, 2.0), room("east", 2.0, 4.0)],
        walls: vec![Wall { id: "w".into(), a: [2.0, 0.0], b: [2.0, 3.0], thickness_m: 0.1, height_m: 2.4, construction: None }],
        openings: vec![Opening {
            id: "d".into(),
            wall_id: "w".into(),
            kind: OpeningKind::Door,
            offset_m: 1.0,
            width_m: 0.8,
            sill_m: 0.0,
            height_m: 2.0,
            leaf: Some(DoorLeaf { hinge, swings_into: "west".into(), thickness_m: 0.04, closer: DoorCloser::None }),
        }],
        furniture: vec![],
        zones: vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;
    use core::f32::consts::FRAC_PI_2;

    fn near(a: P2, b: P2) -> bool {
        (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-5
    }

    /// Closed, the leaf fills the opening flush with the west face (x 1.95);
    /// at π/2 it stands square to the wall in the west room, along the hinge
    /// jamb's line, its thickness on the doorway's side; the hinge corner
    /// stays put. Hinged on the other jamb, it mirrors.
    #[test]
    fn the_leaf_turns_about_its_hinge_into_the_swing_room() {
        for (hinge, jamb, inward) in [(HingeEnd::End, 1.8, -1.0f32), (HingeEnd::Start, 1.0, 1.0)] {
            let lay = two_rooms(hinge);
            let closed = leaf_box(&lay, "d", DOOR_CLOSED_RAD).unwrap();
            assert!(near(closed.hinge, [1.95, jamb]), "{closed:?}");
            assert!(near(closed.centre, [1.97, 1.4]), "{closed:?}");
            assert_eq!(closed.size_m, [0.8, 0.04, 2.0]);
            assert_eq!(closed.z_m, [0.0, 2.0]);
            let open = leaf_box(&lay, "d", DOOR_OPEN_RAD).unwrap();
            assert!(near(open.hinge, closed.hinge));
            // West of the face, 0.4 m out, 2 cm into the doorway from the jamb's line.
            assert!(near(open.centre, [1.95 - 0.4, jamb + inward * 0.02]), "{open:?}");
            assert!(open.yaw_rad.cos().abs() > 0.99999, "square to the wall: {}", open.yaw_rad);
            for a in [0.0, 0.3, 1.0, FRAC_PI_2] {
                let b = leaf_box(&lay, "d", a).unwrap();
                assert!(b.corners().iter().any(|c| near(*c, closed.hinge)), "the hinge corner at {a} rad: {:?}", b.corners());
                // Nothing of the leaf crosses into the east room.
                assert!(b.corners().iter().all(|c| c[0] <= 1.99 + 1e-5), "{a} rad: {:?}", b.corners());
            }
        }
    }

    /// The angle-free frame: every corner of the leaf at every angle lies
    /// within `sweep_radius_m` of the hinge (the outer free corner on it),
    /// and `distance_to` is the exact point-to-box distance: 0 inside, the
    /// gap to the nearest face or corner outside.
    #[test]
    fn the_leaf_stays_within_its_sweep_and_distances_to_it_are_exact() {
        let lay = two_rooms(HingeEnd::End);
        let f = leaf_frame(&lay, "d").unwrap();
        assert!((f.sweep_radius_m() - 0.8f32.hypot(0.04)).abs() < 1e-6);
        assert!(near(f.point(0.0, 0.0), f.hinge) && near(f.point(0.8, 0.0), [1.95, 1.0]) && near(f.point(0.0, 0.5), [1.45, 1.8]));
        for k in 0..=32 {
            let b = f.at(DOOR_OPEN_RAD * k as f32 / 32.0);
            let far = b.corners().iter().map(|c| (c[0] - f.hinge[0]).hypot(c[1] - f.hinge[1])).fold(0.0f32, f32::max);
            assert!(far <= f.sweep_radius_m() + 1e-5 && far >= f.sweep_radius_m() - 1e-5, "step {k}: {far}");
        }
        // Open square into the west room: x 1.15–1.95, y 1.76–1.80.
        let open = f.at(DOOR_OPEN_RAD);
        assert_eq!(open.distance_to([1.5, 1.78]), 0.0, "inside");
        assert!((open.distance_to([1.5, 1.5]) - 0.26).abs() < 1e-5, "below its face");
        assert!((open.distance_to([1.0, 2.0]) - 0.15f32.hypot(0.2)).abs() < 1e-5, "off its corner");
    }

    /// The door rate moved here from vigil-wing unchanged: `DOOR_OPEN_RAD` is
    /// `FRAC_PI_2`, so `DOOR_OPEN_RAD / 1.5` is the same f32 as the old `FRAC_PI_2 / 1.5`.
    #[test]
    fn the_door_rate_is_the_same_f32_as_before_it_moved() {
        assert_eq!(DOOR_RATE_RAD_S.to_bits(), (FRAC_PI_2 / 1.5).to_bits());
    }

    #[test]
    fn an_opening_without_a_leaf_has_no_box() {
        let mut lay = two_rooms(HingeEnd::End);
        assert!(leaf_box(&lay, "nowhere", 0.0).is_none());
        lay.openings[0].leaf = None;
        assert!(leaf_box(&lay, "d", 0.0).is_none());
    }

    /// The door fields add nothing to what was written before them: an
    /// opening without a leaf and a frame without doors write neither key,
    /// and JSON without them reads as no leaf and no doors.
    #[test]
    fn layouts_and_frames_without_doors_read_and_write_unchanged() {
        let mut lay = two_rooms(HingeEnd::End);
        let with = serde_json::to_string(&lay.openings[0]).unwrap();
        assert!(with.contains("\"leaf\":{\"hinge\":\"End\",\"swingsInto\":\"west\",\"thicknessM\":0.04,\"closer\":{\"type\":\"none\"}}"), "{with}");
        lay.openings[0].leaf = None;
        let without = serde_json::to_string(&lay.openings[0]).unwrap();
        assert!(!without.contains("leaf"), "{without}");
        let back: Opening = serde_json::from_str(&without).unwrap();
        assert_eq!(back, lay.openings[0]);
        let frame = serde_json::json!({
            "t": 0.0, "people": [], "objects": [], "roomLight": 0.0,
            "robot": {"position": [0.0, 0.0], "yawRad": 0.0, "linearSpeedMS": 0.0, "neckM": 0.7, "headPitchRad": 0.0,
                      "mode": "Docked", "light": "Off", "path": [], "batteryPct": 90.0, "towing": null, "shutterOpen": false},
        });
        let mut f: WorldFrame = serde_json::from_value(frame).unwrap();
        assert!(f.doors.is_empty());
        assert!(!serde_json::to_string(&f).unwrap().contains("doors"));
        f.doors.push(DoorFrame { id: "d".into(), open_rad: 0.5 });
        assert!(serde_json::to_string(&f).unwrap().contains("\"doors\":[{\"id\":\"d\",\"openRad\":0.5}]"));
    }

    #[test]
    fn typescript_marks_the_door_fields_optional() {
        use ts_rs::TS;
        assert!(Opening::decl().contains("leaf?: DoorLeaf"), "{}", Opening::decl());
        assert!(WorldFrame::decl().contains("doors?: Array<DoorFrame>"), "{}", WorldFrame::decl());
        assert!(WingFrame::decl().contains("doors?: Array<DoorFrame>"), "{}", WingFrame::decl());
    }

    /// Each closer's rest angle by day and at night, and its JSON: tagged by
    /// `type`, its angle camelCase; a leaf states its closer. Only a
    /// hold-open device rests otherwise at night: released, its leaf closes.
    #[test]
    fn each_closer_rests_where_its_device_leaves_the_leaf() {
        let cases = [
            (DoorCloser::None, None, None, "{\"type\":\"none\"}"),
            (DoorCloser::SelfClosing, Some(0.0), Some(0.0), "{\"type\":\"selfClosing\"}"),
            (DoorCloser::Latched, Some(0.0), Some(0.0), "{\"type\":\"latched\"}"),
            (DoorCloser::HoldOpenRelease { open_rad: 1.5 }, Some(1.5), Some(0.0), "{\"type\":\"holdOpenRelease\",\"openRad\":1.5}"),
            (DoorCloser::FreeSwing { left_rad: 0.25 }, Some(0.25), Some(0.25), "{\"type\":\"freeSwing\",\"leftRad\":0.25}"),
        ];
        for (closer, day, night, json) in cases {
            assert_eq!((closer.rest_rad(false), closer.rest_rad(true)), (day, night), "{closer:?}");
            let leaf = DoorLeaf { hinge: HingeEnd::End, swings_into: "west".into(), thickness_m: 0.04, closer };
            assert_eq!((rest_rad(&leaf, false), rest_rad(&leaf, true)), (day, night));
            assert_eq!(day.is_some(), night.is_some(), "{closer:?}: a rest in one state and not the other");
            assert_eq!(serde_json::to_string(&closer).unwrap(), json);
            assert_eq!(serde_json::from_str::<DoorCloser>(json).unwrap(), closer);
        }
        let without = "{\"hinge\":\"End\",\"swingsInto\":\"west\",\"thicknessM\":0.04}";
        assert!(serde_json::from_str::<DoorLeaf>(without).is_err(), "a leaf states its closer");
    }

    /// Only a latched leaf closes its doorway to people and robots; a window
    /// is never passed.
    #[test]
    fn a_latched_door_is_the_only_door_nobody_passes() {
        let mut lay = two_rooms(HingeEnd::End);
        assert!(passable(&lay.openings[0]));
        for closer in [DoorCloser::SelfClosing, DoorCloser::FreeSwing { left_rad: 1.0 }, DoorCloser::HoldOpenRelease { open_rad: 1.0 }] {
            lay.openings[0].leaf.as_mut().unwrap().closer = closer;
            assert!(passable(&lay.openings[0]), "{closer:?}");
        }
        lay.openings[0].leaf.as_mut().unwrap().closer = DoorCloser::Latched;
        assert!(!passable(&lay.openings[0]));
        lay.openings[0].leaf = None;
        assert!(passable(&lay.openings[0]));
        lay.openings[0].kind = OpeningKind::Window;
        assert!(!passable(&lay.openings[0]));
    }

    /// A leaf swinging `OUTSIDE` turns into the side of its wall that no room
    /// takes: the west room's wall at x 0 with nothing beyond, hinged on its
    /// south jamb (y 1), opens west, away from the room, and never into it.
    #[test]
    fn a_leaf_hung_outside_opens_away_from_every_room() {
        let mut lay = two_rooms(HingeEnd::Start);
        lay.walls.push(Wall { id: "outer".into(), a: [0.0, 0.0], b: [0.0, 3.0], thickness_m: 0.1, height_m: 2.4, construction: None });
        lay.openings[0].wall_id = "outer".into();
        lay.openings[0].leaf = Some(DoorLeaf { hinge: HingeEnd::Start, swings_into: OUTSIDE.into(), thickness_m: 0.04, closer: DoorCloser::Latched });
        let closed = leaf_box(&lay, "d", DOOR_CLOSED_RAD).unwrap();
        assert!(near(closed.hinge, [-0.05, 1.0]), "on the outer face: {closed:?}");
        // Closed it lies in the wall (x -0.05 to -0.01); turning, it goes west.
        for k in 0..=16 {
            let b = leaf_box(&lay, "d", DOOR_OPEN_RAD * k as f32 / 16.0).unwrap();
            assert!(b.corners().iter().all(|c| c[0] <= -0.01 + 1e-5), "step {k}: {:?}", b.corners());
        }
        let open = leaf_box(&lay, "d", DOOR_OPEN_RAD).unwrap();
        assert!(near(open.centre, [-0.05 - 0.4, 1.0 + 0.02]), "{open:?}");
    }

    /// Two apartments' layouts as the wing names them, one varied leaf in
    /// each, and an unprefixed leaf outside both: the selector finds each
    /// apartment's, `check_leaves` passes with a rest-angled leaf outside,
    /// and refuses a rest-less one there and a second varied leaf in an
    /// apartment, naming them. One apartment's own layout (no prefixes) is
    /// its apartment "".
    #[test]
    fn each_apartment_has_at_most_one_varied_leaf_and_none_outside() {
        let own = two_rooms(HingeEnd::End);
        assert_eq!(varied_leaf(&own, "").unwrap().map(|o| o.id.as_str()), Some("d"));
        assert_eq!(apartment_of(&own, "d"), Some(""));
        assert!(check_leaves(&own).is_ok());
        let mut wing = two_rooms(HingeEnd::End);
        let leafed = |id: &str, closer: DoorCloser| Opening {
            id: id.into(),
            leaf: Some(DoorLeaf { hinge: HingeEnd::End, swings_into: "west".into(), thickness_m: 0.04, closer }),
            ..own.openings[0].clone()
        };
        wing.openings = vec![
            leafed("apt-1/door-bath", DoorCloser::None),
            leafed("apt-1/door-entry", DoorCloser::SelfClosing),
            leafed("apt-12/door-bath", DoorCloser::None),
            leafed("door-corridor", DoorCloser::HoldOpenRelease { open_rad: DOOR_OPEN_RAD }),
        ];
        assert_eq!(apartment_of(&wing, "apt-12/door-bath"), Some("apt-12"));
        assert_eq!(apartment_of(&wing, "door-corridor"), None);
        assert_eq!(apartment_of(&wing, "apt-x/door"), None, "apt- with no number");
        assert_eq!(varied_leaf(&wing, "apt-1").unwrap().map(|o| o.id.as_str()), Some("apt-1/door-bath"));
        assert_eq!(varied_leaf(&wing, "apt-12").unwrap().map(|o| o.id.as_str()), Some("apt-12/door-bath"));
        assert_eq!(varied_leaf(&wing, "apt-2").unwrap(), None);
        assert!(check_leaves(&wing).is_ok(), "{:?}", check_leaves(&wing));
        let mut two = wing.clone();
        two.openings.push(leafed("apt-1/door-other", DoorCloser::None));
        let e = varied_leaf(&two, "apt-1").unwrap_err();
        assert!(e.contains("apt-1/door-bath") && e.contains("apt-1/door-other"), "{e}");
        assert!(check_leaves(&two).unwrap_err().contains("apt-1/door-other"));
        let mut outside = wing.clone();
        outside.openings.push(leafed("door-hall", DoorCloser::None));
        assert!(check_leaves(&outside).unwrap_err().contains("door-hall has no rest angle outside every apartment"));
        let mut wide = wing;
        wide.openings.push(leafed("apt-1/door-x", DoorCloser::FreeSwing { left_rad: 2.0 }));
        assert!(check_leaves(&wide).unwrap_err().contains("apt-1/door-x rests at 2 rad"));
    }
}
