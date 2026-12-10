//! The demo's dock places against the product's dock rule (B49, FC-2), on
//! the committed wing layout fixture (fixtures/wing/layout.json). Each
//! apartment's floor plan is the fixture's layout cut by the apartment's id
//! prefix (as vigil-cloud demo.rs `floor_plan` cuts it), with its zones
//! confirmed, and its care places are the fixture's (the demo's
//! commissioning). The reply goes through `CommissionedMsg::from_reply` and
//! a robot node, as a device's would.
//!
//! - T-DOCK-DEMO: every apartment's dock place is the docking pose at its
//!   plan's dock item (vigil-hw `charge::docking_pose_of`) within the dock
//!   rule's 1e-6 m and 1e-6 rad, so its reply has a robot part the robot
//!   node applies (B48's World needs it). It prints the figures; at B49 x and
//!   y are equal bit for bit and the heading is at most 1.2e-7 rad off (the
//!   tolerance ruling's measurement, 2.4e-7 rad, took the heading through
//!   vigil-world's f32 `wrap`, which the dock rule does not: it wraps the
//!   difference, in f64).
//! - T-DOCK-MOVED: a dock place moved off that pose. The spec's 2e-6 and 5e-7
//!   are taken as the powers of two nearest them, 2^-19 (1.9e-6) and 2^-21
//!   (4.8e-7), so that f32 stores each offset exactly where it is applied,
//!   and the test asserts the stored offset is the one asked for:
//!   - apt-1 (the west row, dock x 0.3881, where one f32 ulp is 2^-25): the
//!     dock's x moved by 2^-19 m, and separately its heading by 2^-19 rad, is
//!     refused, naming both poses, and the robot holds on its dock (Refused,
//!     a docked tick with a zero command, one answer to one fall alert).
//!     Moved by 2^-21 m, or by 2^-21 rad (apt-1's heading starts 1.2e-7 rad
//!     off, so 6.0e-7 in all), it is applied;
//!   - apt-5 (the east row, dock x 19.0119, where one f32 ulp is 2^-19, so
//!     5e-7 cannot be stored there): the dock's x moved by two ulps, 2^-18 m
//!     (3.8e-6), is refused: the rule refuses far from the origin, where the
//!     ulp is coarsest, too.

use vigil_contract::*;
use vigil_core::care::{EventKind, Severity};
use vigil_core::state::PersonState;
use vigil_nodes::commissioned::{DOCK_PLACE_TOL_M, DOCK_PLACE_TOL_RAD};
use vigil_nodes::msg::*;
use vigil_nodes::node::Node;
use vigil_nodes::robot::RobotNode;
use vigil_wing::output::LAYOUT_FIXTURE;

const MAP_ID: &str = "4d2c0b1e-0000-4000-8000-0000000000b4";
const VERSION: u32 = 1;

/// The committed fixture's layout and apartments.
fn committed_record() -> (Layout, Vec<WingApartment>) {
    let path = fixtures::path(env!("CARGO_MANIFEST_DIR"), LAYOUT_FIXTURE);
    let bytes = fixtures::read_json_bytes(&path).unwrap_or_else(|e| panic!("{LAYOUT_FIXTURE}: {e}"));
    let v: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
    let layout: Layout = serde_json::from_value(v["layout"].clone()).expect("the layout");
    let apartments: Vec<WingApartment> = serde_json::from_value(v["apartments"].clone()).expect("the apartments");
    (layout, apartments)
}

fn places_of(a: &WingApartment) -> ApartmentPlaces {
    a.places.clone().unwrap_or_else(|| panic!("{}: the fixture's apartment has no care places", a.id))
}

/// One apartment's floor plan cut from the wing layout by its id prefix.
fn plan_of(wing: &Layout, id: &str) -> Layout {
    let p = format!("{id}/");
    Layout {
        name: id.into(),
        ceiling_height_m: wing.ceiling_height_m,
        rooms: wing.rooms.iter().filter(|r| r.id.starts_with(&p)).cloned().collect(),
        walls: wing.walls.iter().filter(|w| w.id.starts_with(&p)).cloned().collect(),
        openings: wing.openings.iter().filter(|o| o.id.starts_with(&p)).cloned().collect(),
        furniture: wing.furniture.iter().filter(|f| f.id.starts_with(&p)).cloned().collect(),
        zones: wing.zones.iter().filter(|z| z.id.starts_with(&p)).cloned().collect(),
    }
}

/// The plan's one dock item.
fn dock_of(plan: &Layout) -> &Furniture {
    let docks: Vec<_> = plan.furniture.iter().filter(|f| f.kind == FurnitureKind::RobotDock).collect();
    assert_eq!(docks.len(), 1, "{}: its plan's robot docks", plan.name);
    docks[0]
}

/// The confirmed floor plan's reply for apartment `a`: its plan, its zones as
/// staff confirmed them, and `places` named for this map version.
fn reply_for(layout: &Layout, a: &WingApartment, places: ApartmentPlaces) -> DeviceMapReply {
    let plan = plan_of(layout, &a.id);
    let zones = plan
        .zones
        .iter()
        .map(|z| {
            let kind = serde_json::to_value(z.kind).expect("a zone kind").as_str().expect("a name").to_string();
            ZoneView { id: z.id.clone(), kind: kind.clone(), label: kind, polygon: z.polygon.clone(), confirmed: true }
        })
        .collect();
    DeviceMapReply {
        map: MapVersionView {
            id: MAP_ID.into(),
            apartment_id: a.id.clone(),
            version: VERSION,
            status: MapStatus::Confirmed,
            source: MapSource::FloorPlanImport,
            format: FLOOR_PLAN_FORMAT.into(),
            sha256: "ab".repeat(32),
            bytes: 0,
            uploaded_by: "admin".into(),
            created_at: "2026-11-15T10:00:00Z".into(),
            confirmed_at: Some("2026-11-15T11:00:00Z".into()),
            zones,
            sensors: vec![],
        },
        document: serde_json::to_string(&plan).expect("the plan serialises"),
        sign_offs: vec![],
        care_places: Some(CarePlacesValue { map_id: MAP_ID.into(), version: VERSION, places }),
    }
}

/// The robot's own constants as the World sends them (vigil-world), without
/// the room view (the World's own, tests/site_frame.rs T-RV).
fn setup() -> RobotSetupMsg {
    RobotSetupMsg {
        robot_radius_m: vigil_world::nav_map::ROBOT_PLANNING_RADIUS_M,
        standoff_m: vigil_world::world::ROBOT_STANDOFF_M,
        aid_size: vigil_world::world::AID_SIZE,
        room_view: None,
    }
}

/// A robot node set up and given `reply`: what it did with it.
fn commissioned(reply: &DeviceMapReply) -> (RobotNode, CommissionState) {
    let mut node = RobotNode::default();
    assert_eq!(node.handle(RobotReq::Setup(setup())), RobotRep::Configured);
    match node.handle(RobotReq::Commissioned(CommissionedMsg::from_reply(reply))) {
        RobotRep::Commissioned(s) => (node, s),
        other => panic!("{other:?}"),
    }
}

/// `place` minus `pose`, exactly (two f32 values subtracted in f64), the
/// heading wrapped: x, y and heading.
fn off(place: [f32; 3], pose: [f32; 3]) -> [f64; 3] {
    let d = |i: usize| (place[i] as f64 - pose[i] as f64).abs();
    [d(0), d(1), vigil_mapping::geom::wrap(place[2] as f64 - pose[2] as f64).abs()]
}

#[test]
fn t_dock_demo_every_apartments_dock_place_is_its_plans_docking_pose() {
    let (layout, apartments) = committed_record();
    assert_eq!(apartments.len(), 8);
    let mut worst = [0.0f64; 3];
    for a in &apartments {
        let plan = plan_of(&layout, &a.id);
        let place = places_of(a).dock;
        let pose = vigil_robot::docking_pose_of(dock_of(&plan));
        let d = off(place, pose);
        eprintln!(
            "T-DOCK-DEMO {}: place {place:?}, docking pose {pose:?}: |dx| {:e} m, |dy| {:e} m, |dyaw| {:e} rad",
            a.id, d[0], d[1], d[2]
        );
        worst = [worst[0].max(d[0]), worst[1].max(d[1]), worst[2].max(d[2])];
        assert!(d[0] <= DOCK_PLACE_TOL_M && d[1] <= DOCK_PLACE_TOL_M && d[2] <= DOCK_PLACE_TOL_RAD, "{}: the dock place is {d:?} off the docking pose", a.id);
        let reply = reply_for(&layout, a, places_of(a));
        let msg = CommissionedMsg::from_reply(&reply);
        let map = msg.map.as_ref().unwrap_or_else(|e| panic!("{}: the map is refused: {e}", a.id));
        let robot = map.robot.as_ref().unwrap_or_else(|e| panic!("{}: no robot part: {e}", a.id));
        assert_eq!([robot.dock.x, robot.dock.y, robot.dock.yaw], place, "{}: the dock place as entered", a.id);
        let (_, state) = commissioned(&reply);
        assert_eq!(state, CommissionState::Applied { map_id: MAP_ID.into(), version: VERSION }, "{}", a.id);
    }
    eprintln!("T-DOCK-DEMO largest over the 8 apartments: |dx| {:e} m, |dy| {:e} m, |dyaw| {:e} rad (the dock rule: {DOCK_PLACE_TOL_M:e} m, {DOCK_PLACE_TOL_RAD:e} rad)", worst[0], worst[1], worst[2]);
}

/// Apartment `a`'s care places with its dock's coordinate `i` (0 x, 2 the
/// heading) moved by `by`; the offset f32 stores must be `by` exactly.
fn moved(a: &WingApartment, i: usize, by: f32) -> ApartmentPlaces {
    let mut p = places_of(a);
    let before = p.dock[i];
    p.dock[i] += by;
    let stored = p.dock[i] as f64 - before as f64;
    assert_eq!(stored, by as f64, "{}: dock coordinate {i} moved by {by:e}, {stored:e} stored", a.id);
    p
}

fn fall() -> AlertMsg {
    AlertMsg { t: MonoS::new(10.0), kind: EventKind::Fall, severity: Severity::Alarm, message: "On the floor".into(), state: Some(PersonState::LyingOnFloor) }
}

/// A tick with the resident on the floor at `at` (the host sends no pose:
/// the message has none, ledger N-33).
fn tick(node: &mut RobotNode, t: f32, at: [f32; 2]) -> TickRep {
    let v = ViewMsg {
        t,
        resident_pos: at,
        resident_state: Some(PersonState::LyingOnFloor),
        walker_pos: at,
        walker_bound_m: 0.334,
        staff_present: false,
        resident_head_pos: None,
    };
    match node.handle(RobotReq::Tick(v)) {
        RobotRep::Tick(t) => t,
        other => panic!("{other:?}"),
    }
}

#[test]
fn t_dock_moved_a_dock_place_off_its_docking_pose_is_refused_and_the_robot_holds() {
    let (layout, apartments) = committed_record();
    let apt = |id: &str| apartments.iter().find(|a| a.id == id).unwrap_or_else(|| panic!("no {id}"));
    let (apt1, apt5) = (apt("apt-1"), apt("apt-5"));
    let (refuse, accept) = (2f32.powi(-19), 2f32.powi(-21));
    // The ulps the offsets are chosen against.
    assert_eq!(f32::from_bits(places_of(apt1).dock[0].to_bits() + 1) - places_of(apt1).dock[0], 2f32.powi(-25));
    assert_eq!(f32::from_bits(places_of(apt5).dock[0].to_bits() + 1) - places_of(apt5).dock[0], 2f32.powi(-19));
    for (a, i, by) in [(apt1, 0, refuse), (apt1, 2, refuse), (apt5, 0, 2f32.powi(-18))] {
        let places = moved(a, i, by);
        let pose = vigil_robot::docking_pose_of(dock_of(&plan_of(&layout, &a.id)));
        let reply = reply_for(&layout, a, places.clone());
        let msg = CommissionedMsg::from_reply(&reply);
        let map = msg.map.as_ref().expect("the zones are still delivered");
        let e = map.robot.clone().expect_err("the moved dock place is refused");
        assert!(
            e.contains(&format!("the dock place {:?} is not the docking pose at the plan's dock {}/dock {pose:?}", places.dock, a.id)),
            "{} coordinate {i} moved by {by:e}: {e}",
            a.id
        );
        eprintln!("T-DOCK-MOVED {} coordinate {i} moved by {by:e}: refused: {e}", a.id);
        let (mut node, state) = commissioned(&reply);
        assert_eq!(state, CommissionState::Refused(e.clone()));
        node.handle(RobotReq::Alert(fall()));
        let held = |out: &TickRep| out.events.iter().filter(|ev| ev.0 == EventKind::RobotStoodDown && ev.2.ends_with(&e)).count();
        let stand_up = places.stand_up;
        let out = tick(&mut node, 10.0, stand_up);
        assert_eq!((out.v_m_s, out.omega_rad_s, out.mode), (0.0, 0.0, vigil_core::robot::RobotMode::Docked), "{}", a.id);
        assert_eq!(held(&out), 1, "{}: one answer to the fall: {:?}", a.id, out.events);
        assert_eq!(held(&tick(&mut node, 10.1, stand_up)), 0, "{}: answered once", a.id);
    }
    for (i, by) in [(0, accept), (2, accept)] {
        let reply = reply_for(&layout, apt1, moved(apt1, i, by));
        let (_, state) = commissioned(&reply);
        assert_eq!(state, CommissionState::Applied { map_id: MAP_ID.into(), version: VERSION }, "apt-1 coordinate {i} moved by {by:e}");
    }
}
