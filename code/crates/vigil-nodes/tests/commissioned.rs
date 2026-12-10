//! The commissioning message (ledger N-32): its one constructor
//! (`CommissionedMsg::from_reply`, T6), the bus cap, and the robot node as
//! its consumer (T5, the docked-only swap, the hold on a map it cannot use);
//! and the robot part from the reply's care places (B49): each refusal in
//! from_reply's order, the places (T-PLACES) and the route places (T-ROUTE).
//! Every message here is built through `from_reply` from a reply the way the
//! cloud's `current_map` shapes it. The cloud still refuses keep-out zones
//! (zones.rs KEEP_OUT_NOT_YET), so the replies are built here, not fetched.
//! Last, a commissioned robot node behind its own vigil-ipc server: the room
//! node's body axis (`ViewMsg::resident_head_pos`) reaching its mission over
//! the bus.

mod common;

use vigil_contract::*;
use vigil_core::care::{EventKind, Severity};
use vigil_core::state::PersonState;
use vigil_nodes::commissioned::{bus_cap, fits_bus, NO_CARE_PLACES, NO_DOCK_ITEM};
use vigil_nodes::msg::*;
use vigil_nodes::node::{Envelope, Node};
use vigil_nodes::robot::RobotNode;

const MAP_ID: &str = "4d2c0b1e-0000-4000-8000-000000000001";
/// Where the site plan puts the robot's map: its dock (the map's origin) at (0.6, 2.0).
const MAP_TO_SITE: [f32; 3] = [0.6, 2.0, 0.0];
const RESIDENT: [f32; 2] = [4.0, 2.0];

fn zone_view(id: &str, kind: &str, polygon: Vec<[f32; 2]>) -> ZoneView {
    ZoneView { id: id.into(), kind: kind.into(), label: kind.into(), polygon, confirmed: true }
}

fn view(format: &str, version: u32, zones: Vec<ZoneView>) -> MapVersionView {
    MapVersionView {
        id: MAP_ID.into(),
        apartment_id: "apt-1".into(),
        version,
        status: MapStatus::Confirmed,
        source: if format == SITE_MAP_FORMAT { MapSource::RobotMapping } else { MapSource::FloorPlanImport },
        format: format.into(),
        sha256: "ab".repeat(32),
        bytes: 0,
        uploaded_by: "device:VRB-S0001".into(),
        created_at: "2026-11-15T10:00:00Z".into(),
        confirmed_at: Some("2026-11-15T11:00:00Z".into()),
        zones,
        sensors: vec![],
    }
}

/// A robot's map of a 6 x 4 m room (map frame: the dock at the origin),
/// registered by `reg`, with one proposed zone of its own and the walking aid.
fn site_map(reg: [f32; 3]) -> String {
    let (origin, res, w, h) = ([-0.6, -2.0], 0.04, 150u32, 100u32);
    let mut wall_points = Vec::new();
    for i in 0..=120 {
        let s = i as f64 * 0.05;
        wall_points.extend([[-0.6 + s, -2.0], [-0.6 + s, 2.0]]);
        if s <= 4.0 {
            wall_points.extend([[-0.6, -2.0 + s], [5.4, -2.0 + s]]);
        }
    }
    let walker = Furniture { id: "aid".into(), kind: FurnitureKind::Walker, position: [4.7, 1.4], yaw_rad: 0.3, size_m: [0.6, 0.55, 0.9], movable: true };
    serde_json::to_string(&SiteMap {
        format: SITE_MAP_FORMAT.into(),
        space_id: "apt-1".into(),
        robot_id: "VRB-S0001".into(),
        occupancy: OccupancyGrid::encode(origin, res, w, h, (0..w * h).map(|_| OccupancyState::Free)),
        ceiling_height_m: Some(2.4),
        ceiling_lower_bound_m: None,
        rooms: vec![],
        walls: vec![],
        doors: vec![],
        furniture: vec![MappedFurniture { item: walker, room_id: None, kind_score: 0.9, alternative: None, height_measured: true }],
        zones: vec![MappedZone {
            zone: Zone { id: "proposed".into(), kind: ZoneKind::BedExit, polygon: vec![[0.0, 1.0], [0.5, 1.0], [0.5, 1.5]] },
            status: ProposalStatus::Proposed,
            rule: "test".into(),
        }],
        places: MappedPlaces { dock: [0.0; 3], bed_id: None, standing_at_bed: Some([-0.1, 1.2]), aid_bedside: Some([0.4, 1.2]), wait_point: Some([0.4, -1.2]), mattress_m: Some(0.55) },
        sensors: vec![],
        registration: Some(SiteRegistration { site_plan_id: "plan".into(), map_to_site: reg, method: "test".into(), residual_m: 0.0 }),
        mesh: None,
        quality: MappingQuality { outcome: "Complete".into(), duration_s: 600.0, distance_m: 40.0, keyframes: 300, loop_closures: 2, odometry_fallbacks: 0, free_m2: 24.0, back_on_dock: true },
        surfaces: MapSurfaces::encode(&wall_points, 0.02, 0.005).unwrap(),
    })
    .unwrap()
}

fn floor_plan() -> String {
    serde_json::to_string(&Layout {
        name: "room".into(),
        ceiling_height_m: 2.4,
        rooms: vec![],
        walls: vec![Wall { id: "s".into(), a: [0.0, 0.0], b: [6.0, 0.0], thickness_m: 0.12, height_m: 2.4, construction: None }],
        openings: vec![],
        furniture: vec![],
        zones: vec![],
    })
    .unwrap()
}

fn sign_off(category: DataCategory, map_id: &str, version: u32) -> DeviceSignOff {
    DeviceSignOff {
        category,
        item_id: format!("item-{category:?}"),
        map_id: map_id.into(),
        version,
        signed_off_at: "2026-11-15T12:00:00Z".into(),
        value_sha256: "cd".repeat(32),
    }
}

/// The care places staff entered for the robot's map (`site_map`, map frame):
/// the map's own docking pose (its origin) as the dock, its own wait, bedside
/// and stand-up places, and the walking aid's heading as the map parks it.
fn site_map_places() -> ApartmentPlaces {
    ApartmentPlaces { dock: [0.0; 3], wait_point: [0.4, -1.2], aid_bedside: [0.4, 1.2], stand_up: [-0.1, 1.2], aid_parked_yaw: 0.3 }
}

/// The robot's map's reply, version 3, registered as `MAP_TO_SITE`, with the confirmed `zones` (map frame)
/// and its care places for MAP_ID v3 (`site_map_places`).
fn robot_reply(zones: Vec<ZoneView>) -> DeviceMapReply {
    DeviceMapReply {
        map: view(SITE_MAP_FORMAT, 3, zones),
        document: site_map(MAP_TO_SITE),
        sign_offs: vec![],
        care_places: Some(CarePlacesValue { map_id: MAP_ID.into(), version: 3, places: site_map_places() }),
    }
}

/// The reply as the cloud gives a newer `version` of the same map: the map
/// and its care places (delivered only for the version they name) together.
fn at_version(reply: &mut DeviceMapReply, version: u32) {
    reply.map.version = version;
    if let Some(c) = reply.care_places.as_mut() {
        c.version = version;
    }
}

fn map_of(msg: &CommissionedMsg) -> &ConfirmedMapMsg {
    msg.map.as_ref().expect("a usable map")
}

// ---- T6: the constructor ---------------------------------------------------

#[test]
fn the_zones_are_the_confirmed_ones_turned_onto_the_site_plan() {
    let keep_out = vec![[1.0, -0.5], [1.4, -0.5], [1.4, 0.5], [1.0, 0.5]];
    let reply = DeviceMapReply {
        document: site_map([10.0, 5.0, std::f32::consts::FRAC_PI_2]),
        ..robot_reply(vec![zone_view("z-keep", "KeepOut", keep_out.clone()), zone_view("z-exit", "ApartmentExit", vec![[5.0, -0.5], [5.4, -0.5], [5.4, 0.5]])])
    };
    let msg = CommissionedMsg::from_reply(&reply);
    let m = map_of(&msg);
    assert_eq!((m.map_id.as_str(), m.version, m.format.as_str()), (MAP_ID, 3, SITE_MAP_FORMAT));
    // The confirmed zones only, never the document's proposal, in map order.
    assert_eq!(m.zones.iter().map(|z| (z.id.as_str(), z.kind)).collect::<Vec<_>>(), [("z-keep", ZoneKind::KeepOut), ("z-exit", ZoneKind::ApartmentExit)]);
    // A quarter turn and a shift: map (1.0, -0.5) is site (10.5, 6.0).
    let p = m.zones[0].polygon[0];
    assert!((p[0] - 10.5).abs() < 1e-4 && (p[1] - 6.0).abs() < 1e-4, "{p:?}");
    assert_eq!(m.zones_of(ZoneKind::KeepOut).len(), 1);
    // The robot part: provision's grid and surfaces, the care places through the registration.
    let r = m.robot.as_ref().expect("a robot part");
    assert!((r.dock.x - 10.0).abs() < 1e-4 && (r.dock.y - 5.0).abs() < 1e-4 && (r.dock.yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
    assert!((r.aid_parked_yaw - (0.3 + std::f32::consts::FRAC_PI_2)).abs() < 1e-4);
    assert!(!r.surfaces.is_empty());
}

#[test]
fn every_exit_zone_is_kept_in_map_order_and_a_floor_plan_without_care_places_has_no_robot_part() {
    let exits = vec![
        zone_view("patio", "ApartmentExit", vec![[1.0, 3.6], [2.0, 3.6], [2.0, 4.0]]),
        zone_view("bath", "BathroomDoor", vec![[3.0, 2.0], [3.5, 2.0], [3.5, 2.5]]),
        zone_view("entry", "ApartmentExit", vec![[5.6, 1.0], [6.0, 1.0], [6.0, 2.0]]),
    ];
    let reply = DeviceMapReply { map: view(FLOOR_PLAN_FORMAT, 2, exits), document: floor_plan(), sign_offs: vec![], care_places: None };
    let msg = CommissionedMsg::from_reply(&reply);
    let m = map_of(&msg);
    assert_eq!(m.zones.iter().map(|z| z.id.as_str()).collect::<Vec<_>>(), ["patio", "bath", "entry"]);
    assert_eq!(m.zones_of(ZoneKind::ApartmentExit).len(), 2, "every door out, not the first only");
    assert_eq!(m.zones[0].polygon[0], [1.0, 3.6], "a floor plan is in the site plan's frame");
    // A1: no care places commissioned for this version, so no robot part.
    assert_eq!(m.robot, Err(NO_CARE_PLACES.to_string()));
    assert_eq!(NO_CARE_PLACES, "no care places commissioned for this map version");
}

#[test]
fn the_step_downs_sign_off_is_taken_only_for_this_map_version() {
    let mut reply = robot_reply(vec![]);
    reply.sign_offs = vec![
        sign_off(DataCategory::ExitsConfirmed, MAP_ID, 3),
        sign_off(DataCategory::StepDownsConfirmed, MAP_ID, 2),
        sign_off(DataCategory::StepDownsConfirmed, "another-map", 3),
    ];
    assert_eq!(map_of(&CommissionedMsg::from_reply(&reply)).step_downs, None, "the exits, an older version, another map");
    reply.sign_offs.push(sign_off(DataCategory::StepDownsConfirmed, MAP_ID, 3));
    let s = map_of(&CommissionedMsg::from_reply(&reply)).step_downs.clone().expect("this version's");
    assert_eq!(s.item_id, "item-StepDownsConfirmed");
}

#[test]
fn a_reply_the_robot_cannot_use_fails_closed_saying_why() {
    let err = |reply: &DeviceMapReply| CommissionedMsg::from_reply(reply).map.expect_err("refused");
    // An unknown kind could be a keep-out: refused, not skipped.
    let e = err(&robot_reply(vec![zone_view("z", "Trapdoor", vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]])]));
    assert!(e.contains("Trapdoor") && e.contains("keep-out"), "{e}");
    let e = err(&robot_reply(vec![zone_view("z", "KeepOut", vec![[0.0, 0.0], [1.0, 0.0]])]));
    assert!(e.contains("at least 3 finite points"), "{e}");
    let e = err(&robot_reply(vec![zone_view("z", "KeepOut", vec![[0.0, 0.0], [f32::NAN, 0.0], [1.0, 1.0]])]));
    assert!(e.contains("finite"), "{e}");
    let mut draft = robot_reply(vec![]);
    draft.map.status = MapStatus::Draft;
    assert!(err(&draft).contains("not confirmed"));
    let mut unplaced: SiteMap = serde_json::from_str(&site_map(MAP_TO_SITE)).unwrap();
    unplaced.registration = None;
    let e = err(&DeviceMapReply { document: serde_json::to_string(&unplaced).unwrap(), ..robot_reply(vec![]) });
    assert!(e.contains("not placed on the site plan"), "{e}");
    let mut other = robot_reply(vec![]);
    other.map.format = "vigil-cad/9".into();
    assert!(err(&other).contains("vigil-cad/9"));
}

/// A robot's map with no walking aid (a resident who uses none) is applied:
/// the robot fetches no aid, so it is no reason to hold it. The aid's parked
/// heading is the care places' (B49, ruling (4) and P2: the map's walker is
/// not read), and the robot leaves its dock for a fall.
#[test]
fn a_map_without_a_walking_aid_is_applied_and_the_robot_leaves_its_dock_for_a_fall() {
    let mut no_aid: SiteMap = serde_json::from_str(&site_map(MAP_TO_SITE)).unwrap();
    no_aid.furniture.clear();
    let reply = DeviceMapReply { document: serde_json::to_string(&no_aid).unwrap(), ..robot_reply(vec![]) };
    let msg = CommissionedMsg::from_reply(&reply);
    let r = map_of(&msg).robot.as_ref().expect("a robot part without a walking aid");
    assert_eq!(r.aid_parked_yaw, site_map_places().aid_parked_yaw + MAP_TO_SITE[2]);
    let mut node = node_on(&reply);
    assert_eq!(node.handle(RobotReq::Alert(fall())), RobotRep::Ack);
    let out = tick(&mut node, 10.0);
    assert!(out.events.iter().any(|e| e.0 == EventKind::RobotDispatched && e.2 == vigil_robot::mission::FALL_ERRAND_START), "{:?}", out.events);
    assert!(!out.path.is_empty(), "a route to the resident");
}

/// D-6: the bus cap is vigil-ipc's real limit less its header and the
/// request's measured overhead; at the cap a message fits, at cap + 1 not.
#[test]
fn the_bus_cap_is_derived_and_holds_at_the_cap_and_refuses_one_byte_more() {
    let cap = bus_cap();
    let of_size = |n: usize| {
        // Err(String): 1 tag byte, the length's varint, the bytes.
        let len = (n.saturating_sub(4)..n).rev().find(|&l| 1 + vigil_ipc::encode(&(l as u64)).unwrap().len() + l == n).expect("a length for that size");
        CommissionedMsg { map: Err("x".repeat(len)) }
    };
    let at = of_size(cap);
    assert_eq!(vigil_ipc::encode(&at).unwrap().len(), cap);
    assert!(fits_bus(&at).is_ok());
    let frame = vigil_ipc::HEADER_LEN + vigil_ipc::encode(&Envelope::Work(RobotReq::Commissioned(at))).unwrap().len();
    assert_eq!(frame, vigil_ipc::MAX_MSG, "the request at the cap is exactly vigil-ipc's largest message");
    let over = of_size(cap + 1);
    assert!(fits_bus(&over).unwrap_err().contains("cap"));
    // A reply too large for the bus is refused with its size.
    let huge: Vec<[f32; 2]> = (0..140_000).map(|i| [i as f32 * 1e-5, (i % 7) as f32 * 1e-3]).collect();
    let reply = DeviceMapReply { map: view(FLOOR_PLAN_FORMAT, 1, vec![zone_view("z", "KeepOut", huge)]), document: floor_plan(), sign_offs: vec![], care_places: None };
    assert!(CommissionedMsg::from_reply(&reply).map.unwrap_err().contains("over the bus's"));
}

// ---- the robot node as consumer (T5) -------------------------------------

fn setup() -> RobotSetupMsg {
    // The walking aid's footprint as this crate's other robot tests take it
    // (the reference walker's, vigil-world AID_SIZE).
    RobotSetupMsg { robot_radius_m: 0.27, standoff_m: 0.6, aid_size: [0.6, 0.55], room_view: None }
}

fn commissioned(node: &mut RobotNode, reply: &DeviceMapReply) -> CommissionState {
    match node.handle(RobotReq::Commissioned(CommissionedMsg::from_reply(reply))) {
        RobotRep::Commissioned(s) => s,
        other => panic!("{other:?}"),
    }
}

fn node_on(reply: &DeviceMapReply) -> RobotNode {
    let mut node = RobotNode::default();
    assert_eq!(node.handle(RobotReq::Setup(setup())), RobotRep::Configured);
    assert_eq!(commissioned(&mut node, reply), CommissionState::Applied { map_id: MAP_ID.into(), version: 3 });
    node
}

fn fall() -> AlertMsg {
    AlertMsg { t: MonoS::new(10.0), kind: EventKind::Fall, severity: Severity::Alarm, message: "On the floor".into(), state: Some(PersonState::LyingOnFloor) }
}

/// What the host tells the robot at `t` with the resident on the floor at
/// `RESIDENT`, no head of theirs. The host sends no robot pose: the message
/// has none (ledger N-33).
fn fall_view(t: f32) -> ViewMsg {
    ViewMsg {
        t,
        resident_pos: RESIDENT,
        resident_state: Some(PersonState::LyingOnFloor),
        walker_pos: [5.3, 3.4],
        walker_bound_m: 0.334,
        staff_present: false,
        resident_head_pos: None,
    }
}

/// A tick of `fall_view`.
fn tick(node: &mut RobotNode, t: f32) -> TickRep {
    match node.handle(RobotReq::Tick(fall_view(t))) {
        RobotRep::Tick(t) => t,
        other => panic!("{other:?}"),
    }
}

/// The robot node's commissioning tests, with the robot's pose taken off the
/// tick's message: no message carries a pose from the host (`ViewMsg` has no
/// robot field, ledger N-33), and provisioned from the confirmed map the
/// mission drives on its own estimate: its first tick plans from the
/// commissioned dock, and after odometry from where that moved it.
#[test]
fn the_mission_never_drives_on_a_pose_the_host_sends() {
    let mut node = node_on(&robot_reply(vec![]));
    assert_eq!(node.commissioned_map(), Some((MAP_ID, 3)));
    assert_eq!(node.handle(RobotReq::Alert(fall())), RobotRep::Ack);
    let out = tick(&mut node, 10.0);
    let from = out.path.first().copied().expect("a route to the resident");
    assert!((from[0] - 0.6).abs() < 1e-3 && (from[1] - 2.0).abs() < 1e-3, "planned from {from:?}, not the dock");
    // The wheels report 0.2 m straight ahead: the estimate moves. (The
    // localiser takes the first odometry message as its reference,
    // vigil-mapping localize.rs `predict`: it moves from the second.)
    node.handle(RobotReq::Odometry(OdometryMsg { t: 10.02, left_m: 0.0, right_m: 0.0 }));
    match node.handle(RobotReq::Odometry(OdometryMsg { t: 10.05, left_m: 0.2, right_m: 0.2 })) {
        RobotRep::Pose(p) => assert!((p.pose.x - 0.8).abs() < 1e-3 && (p.pose.y - 2.0).abs() < 1e-3, "{p:?}"),
        other => panic!("{other:?}"),
    }
    let from = tick(&mut node, 10.1).path.first().copied().unwrap();
    assert!((from[0] - 0.8).abs() < 1e-3 && (from[1] - 2.0).abs() < 1e-3, "{from:?}");
    // The wire type has no field a pose could travel in: every field of the
    // tick's message, by name (the resident's head is the room node's
    // perception of them, not the robot's pose).
    let v = serde_json::to_value(ViewMsg { t: 0.0, resident_pos: [0.0; 2], resident_state: None, walker_pos: [0.0; 2], walker_bound_m: 0.0, staff_present: false, resident_head_pos: None }).unwrap();
    let fields: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(fields, ["resident_head_pos", "resident_pos", "resident_state", "staff_present", "t", "walker_bound_m", "walker_pos"]);
}

#[test]
fn the_keep_outs_reach_the_navigator_and_a_dock_in_their_margin_is_refused() {
    let keep_out = vec![[1.0, -0.5], [1.4, -0.5], [1.4, 0.5], [1.0, 0.5]];
    let node = node_on(&robot_reply(vec![zone_view("k", "KeepOut", keep_out), zone_view("x", "ApartmentExit", vec![[5.0, 0.0], [5.4, 0.0], [5.4, 0.4]])]));
    let nav = node.navigator().expect("a mission");
    assert_eq!(nav.keep_out().len(), 1, "the keep-out only, in the site frame");
    assert!((nav.keep_out()[0][0][0] - 1.6).abs() < 1e-4);
    // A keep-out 0.2 m from the dock (map origin): refused, and the robot holds.
    let mut fresh = RobotNode::default();
    fresh.handle(RobotReq::Setup(setup()));
    let near = robot_reply(vec![zone_view("k", "KeepOut", vec![[0.2, -0.2], [0.6, -0.2], [0.6, 0.2], [0.2, 0.2]])]);
    match commissioned(&mut fresh, &near) {
        CommissionState::Refused(e) => assert!(e.contains("dock lies within"), "{e}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(fresh.commissioned_map(), None);
}

/// A map the robot cannot use holds it on its dock, never on an older map:
/// each fall alert is answered once with the reason (a fall is the only
/// alert the robot acts on: another one gets no answer).
#[test]
fn a_map_it_cannot_use_holds_the_robot_on_its_dock_and_each_alert_is_answered() {
    let held = |out: &TickRep| out.events.iter().filter(|e| e.0 == EventKind::RobotStoodDown && e.2.starts_with("Robot stays on its dock: ")).count();
    // No usable map ever: no mission, a docked tick.
    let mut node = RobotNode::default();
    node.handle(RobotReq::Setup(setup()));
    let plan = DeviceMapReply { map: view(FLOOR_PLAN_FORMAT, 2, vec![]), document: floor_plan(), sign_offs: vec![], care_places: None };
    assert_eq!(commissioned(&mut node, &plan), CommissionState::Refused(NO_CARE_PLACES.into()));
    node.handle(RobotReq::Alert(fall()));
    let aid = AlertMsg { kind: EventKind::AidOutOfReach, severity: Severity::Alert, message: "Walking aid out of reach".into(), ..fall() };
    assert_eq!(node.handle(RobotReq::Alert(aid)), RobotRep::Ack);
    let out = tick(&mut node, 10.0);
    assert_eq!((out.v_m_s, out.omega_rad_s, out.mode), (0.0, 0.0, vigil_core::robot::RobotMode::Docked));
    assert_eq!(held(&out), 1, "the fall's answer only: {:?}", out.events);
    assert!(out.events[0].2.ends_with(NO_CARE_PLACES));
    assert_eq!(held(&tick(&mut node, 10.1)), 0, "answered once");
    // On a usable map, then a newer version it cannot use: it holds on the old one's dock.
    let mut node = node_on(&robot_reply(vec![]));
    let mut v4 = robot_reply(vec![zone_view("z", "Trapdoor", vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]])]);
    at_version(&mut v4, 4);
    assert!(matches!(commissioned(&mut node, &v4), CommissionState::Refused(_)));
    node.handle(RobotReq::Alert(fall()));
    let out = tick(&mut node, 10.0);
    assert_eq!(held(&out), 1);
    assert!(out.path.is_empty() && out.v_m_s == 0.0);
}

/// A tick with the resident in `state` and staff there or not.
fn tick_as(node: &mut RobotNode, t: f32, state: PersonState, staff_present: bool) -> TickRep {
    let v = ViewMsg { resident_state: Some(state), staff_present, ..fall_view(t) };
    match node.handle(RobotReq::Tick(v)) {
        RobotRep::Tick(t) => t,
        other => panic!("{other:?}"),
    }
}

/// Design E12 end to end through the node.
/// - A newer version arrives while the robot is on a fall response, and waits.
/// - Staff take over, the resident goes back to bed, and the robot drives
///   home on its own odometry (the wheel travel of its own commands).
/// - The new version is applied once the robot is on its dock again.
#[test]
fn a_pending_version_is_applied_when_the_robot_is_back_on_its_dock() {
    use vigil_mapping::odom::{wheel_travel, TRACK_M};
    let mut node = node_on(&robot_reply(vec![]));
    node.handle(RobotReq::Odometry(OdometryMsg { t: 9.95, left_m: 0.0, right_m: 0.0 }));
    node.handle(RobotReq::Alert(fall()));
    let dt = 0.05f32;
    let out = tick_as(&mut node, 10.0, PersonState::LyingOnFloor, false);
    assert!(!out.path.is_empty(), "dispatched");
    let keep_out = vec![[4.6, -1.8], [4.9, -1.8], [4.9, -1.5]];
    let mut v4 = robot_reply(vec![zone_view("k", "KeepOut", keep_out)]);
    at_version(&mut v4, 4);
    assert_eq!(commissioned(&mut node, &v4), CommissionState::Pending);
    let mut out = out;
    for i in 1..2000 {
        let t = 10.0 + i as f32 * dt;
        let (l, r) = wheel_travel(out.v_m_s as f64, out.omega_rad_s as f64, dt as f64, TRACK_M);
        node.handle(RobotReq::Odometry(OdometryMsg { t, left_m: l as f32, right_m: r as f32 }));
        // Staff take over at once; after 2 s the resident is back in bed.
        let (state, staff) = if i < 40 { (PersonState::Standing, true) } else { (PersonState::LyingInBed, false) };
        out = tick_as(&mut node, t, state, staff);
        if node.commissioned_map() == Some((MAP_ID, 4)) {
            assert_eq!(out.mode, vigil_core::robot::RobotMode::Returning, "the tick that docked it");
            assert_eq!(node.navigator().unwrap().keep_out().len(), 1, "version 4's keep-out");
            return;
        }
        assert_eq!(node.commissioned_map(), Some((MAP_ID, 3)), "still version 3 at t = {t}");
    }
    panic!("the robot did not get back to its dock: mode {:?}", out.mode);
}

/// A newer version while the robot is away from its dock waits for the dock.
#[test]
fn a_new_version_away_from_the_dock_waits() {
    let mut node = node_on(&robot_reply(vec![]));
    node.handle(RobotReq::Alert(fall()));
    let out = tick(&mut node, 10.0);
    assert!(!out.path.is_empty(), "dispatched");
    let mut v4 = robot_reply(vec![zone_view("k", "KeepOut", vec![[3.0, 1.0], [3.2, 1.0], [3.2, 1.2]])]);
    at_version(&mut v4, 4);
    assert_eq!(commissioned(&mut node, &v4), CommissionState::Pending);
    assert_eq!(node.commissioned_map(), Some((MAP_ID, 3)), "still the version it set out on");
    assert!(node.navigator().unwrap().keep_out().is_empty());
}

// ---- B49: the robot part from the care places ------------------------------
//
// One test per refusal, each tripping that check with every other satisfied,
// in from_reply's order: FC-1, A1, A2, A3/A4, A5, FC-2 (the dock rule; a
// floor plan's is T-DOCK-MOVED, vigil-wing tests/care_places_dock.rs, on the
// demo's own apartments). Then the places (T-PLACES) and the route places
// (T-ROUTE).

/// A robot dock item against `room_plan`'s west wall (its inner face at
/// x 0.06), its centre line at `y`, facing +x (the apartment's dock's shape).
fn dock_item(id: &str, y: f32) -> Furniture {
    Furniture {
        id: id.into(),
        kind: FurnitureKind::RobotDock,
        position: [0.125, y],
        yaw_rad: std::f32::consts::FRAC_PI_2,
        size_m: [0.5, 0.13, 0.135],
        movable: false,
    }
}

/// A 6 x 4 m room drawn in the site plan's frame (walls on their centre
/// lines, or none), with `furniture` and the document's own zones (proposals).
fn room_plan(walls: bool, furniture: Vec<Furniture>, zones: Vec<Zone>) -> Layout {
    let wall = |id: &str, a: [f32; 2], b: [f32; 2]| Wall { id: id.into(), a, b, thickness_m: 0.12, height_m: 2.4, construction: None };
    let walls = if walls {
        vec![wall("s", [0.0, 0.0], [6.0, 0.0]), wall("e", [6.0, 0.0], [6.0, 4.0]), wall("n", [6.0, 4.0], [0.0, 4.0]), wall("w", [0.0, 4.0], [0.0, 0.0])]
    } else {
        vec![]
    };
    Layout { name: "room".into(), ceiling_height_m: 2.4, rooms: vec![], walls, openings: vec![], furniture, zones }
}

/// Care places for a floor plan whose dock item is `dock`: the docking pose
/// at it (vigil-hw `charge::docking_pose_of`, the product's rule) and places
/// in `room_plan`'s room.
fn plan_places(dock: &Furniture) -> ApartmentPlaces {
    ApartmentPlaces { dock: vigil_robot::docking_pose_of(dock), wait_point: [3.0, 0.8], aid_bedside: [4.6, 3.0], stand_up: [4.2, 2.6], aid_parked_yaw: 0.25 }
}

/// A floor plan's reply, version 3, with the confirmed `zones` and the care places `places` for MAP_ID v3.
fn plan_reply(plan: &Layout, zones: Vec<ZoneView>, places: Option<ApartmentPlaces>) -> DeviceMapReply {
    DeviceMapReply {
        map: view(FLOOR_PLAN_FORMAT, 3, zones),
        document: serde_json::to_string(plan).unwrap(),
        sign_offs: vec![],
        care_places: places.map(|places| CarePlacesValue { map_id: MAP_ID.into(), version: 3, places }),
    }
}

/// Why `reply`'s map has no robot part; the map itself (its zones) is delivered.
fn robot_refusal(reply: &DeviceMapReply) -> String {
    map_of(&CommissionedMsg::from_reply(reply)).robot.clone().expect_err("no robot part")
}

/// The fall answers in a tick that say the robot stays on its dock.
fn held_answers(out: &TickRep) -> usize {
    out.events.iter().filter(|e| e.0 == EventKind::RobotStoodDown && e.2.starts_with("Robot stays on its dock: ")).count()
}

/// B41's held path: a robot node given `reply` refuses it and holds, docked
/// with a zero command, answering one fall alert once. Its refusal.
fn holds_on(reply: &DeviceMapReply) -> String {
    let mut node = RobotNode::default();
    node.handle(RobotReq::Setup(setup()));
    let reason = match commissioned(&mut node, reply) {
        CommissionState::Refused(e) => e,
        other => panic!("{other:?}"),
    };
    node.handle(RobotReq::Alert(fall()));
    let out = tick(&mut node, 10.0);
    assert_eq!((out.v_m_s, out.omega_rad_s, out.mode), (0.0, 0.0, vigil_core::robot::RobotMode::Docked));
    assert_eq!(held_answers(&out), 1, "the fall's answer: {:?}", out.events);
    assert!(out.events[0].2.ends_with(&reason), "{:?}", out.events);
    assert_eq!(held_answers(&tick(&mut node, 10.1)), 0, "answered once");
    assert_eq!(node.commissioned_map(), None);
    reason
}

/// FC-1: care places naming another map id, or another version, refuse the
/// whole map, naming both (the cloud never delivers such a reply: an
/// inconsistent or tampered one), and the robot holds on its dock.
#[test]
fn fc1_care_places_naming_another_map_or_version_refuse_the_whole_map() {
    let dock = dock_item("dock", 2.0);
    let good = plan_reply(&room_plan(true, vec![dock.clone()], vec![]), vec![], Some(plan_places(&dock)));
    assert!(map_of(&CommissionedMsg::from_reply(&good)).robot.is_ok(), "the control");
    for (id, version) in [("another-map", 3), (MAP_ID, 2)] {
        let mut reply = good.clone();
        let c = reply.care_places.as_mut().unwrap();
        (c.map_id, c.version) = (id.into(), version);
        let e = CommissionedMsg::from_reply(&reply).map.expect_err("the whole map is refused");
        assert!(e.contains(&format!("name map {id} v{version}")) && e.contains(&format!("reply's map {MAP_ID} v3")), "{e}");
        assert_eq!(holds_on(&reply), e);
    }
    // A robot's map the same way: its care places name version 4.
    let mut reply = robot_reply(vec![]);
    reply.care_places.as_mut().unwrap().version = 4;
    let e = CommissionedMsg::from_reply(&reply).map.expect_err("the whole map is refused");
    assert!(e.contains(&format!("name map {MAP_ID} v4")) && e.contains(&format!("reply's map {MAP_ID} v3")), "{e}");
}

/// FC-1's room-node half (the room node's commissioning tests, B48): the room
/// node's care plan takes its exit zones from the commissioning message
/// (`CarePlanMsg::from_commissioned`): every confirmed ApartmentExit zone, in
/// map order. A map refused whole (its care places naming another version)
/// gives the room node none of its zones: the care plan is refused, with the
/// map's reason. Keeping the last good set when a later version is refused on
/// a running room node is not built: the care node takes its plan only by
/// `Provision` (`CareReq` has no Commissioned arm).
#[test]
fn fc1_the_room_node_takes_exit_zones_only_from_a_map_it_may_use() {
    let t = AlarmThresholdsValue {
        night_start: "22:00".into(),
        night_end: "07:00".into(),
        debounce_s: None,
        aid_reach_m: None,
        long_bathroom_min: 10.0,
        wander_risk: false,
        bed_exit_call_at_night: false,
        apartment_door_alert: true,
        exit_dwell_s: None,
        care_plan_ref: "care plan (test)".into(),
    };
    let d = DispatchPolicyValue { call_staff_for: vec![], assignment: Assignment::NotifyAll, escalate_after_s: 120.0 };
    let dock = dock_item("dock", 2.0);
    let (entry, patio) = (vec![[5.0, -0.5], [5.4, -0.5], [5.4, 0.5]], vec![[2.0, 3.6], [2.4, 3.6], [2.4, 4.0]]);
    let zones = vec![
        zone_view("entry", "ApartmentExit", entry.clone()),
        zone_view("bath", "BathroomDoor", vec![[1.0, 1.0], [1.4, 1.0], [1.4, 1.4]]),
        zone_view("patio", "ApartmentExit", patio.clone()),
    ];
    let good = plan_reply(&room_plan(true, vec![dock.clone()], vec![]), zones, Some(plan_places(&dock)));
    let plan = CarePlanMsg::from_commissioned(&t, &d, false, &CommissionedMsg::from_reply(&good)).expect("the control");
    assert_eq!(plan.exit_zones, vec![entry, patio]);
    let mut refused = good.clone();
    refused.care_places.as_mut().unwrap().version = 2;
    let msg = CommissionedMsg::from_reply(&refused);
    let reason = msg.map.clone().expect_err("the whole map is refused");
    let e = CarePlanMsg::from_commissioned(&t, &d, false, &msg).expect_err("the room node refuses the whole map");
    assert_eq!(e, format!("the room node refuses the whole map: {reason}"));
}

/// The room view the robot is set up with (`RobotSetupMsg::room_view`)
/// reaches its mission, and a new map version applied on the dock keeps it:
/// with a view in which the camera sees the robot nowhere, the robot has no
/// waiting place, before the new version and after it. Without a view it has
/// some.
#[test]
fn the_setup_room_view_reaches_the_mission_and_holds_across_versions() {
    let reply = robot_reply(vec![]);
    let grid = map_of(&CommissionedMsg::from_reply(&reply)).robot.as_ref().unwrap().grid.to_grid().unwrap();
    let mut nowhere = grid.empty_like();
    for y in 0..nowhere.h {
        for x in 0..nowhere.w {
            nowhere.set((x, y), true);
        }
    }
    assert!(!node_on(&reply).mission().unwrap().waiting_places().is_empty(), "the control: no view, places to wait");
    let mut node = RobotNode::default();
    let viewed = RobotSetupMsg { room_view: Some(GridMsg::from(&nowhere)), ..setup() };
    assert_eq!(node.handle(RobotReq::Setup(viewed)), RobotRep::Configured);
    assert_eq!(commissioned(&mut node, &reply), CommissionState::Applied { map_id: MAP_ID.into(), version: 3 });
    assert!(node.mission().unwrap().waiting_places().is_empty());
    let mut newer = reply.clone();
    at_version(&mut newer, 4);
    assert_eq!(commissioned(&mut node, &newer), CommissionState::Applied { map_id: MAP_ID.into(), version: 4 });
    assert!(node.mission().unwrap().waiting_places().is_empty(), "the new version keeps the room view");
}

/// A1: a reply without care places has no robot part, a floor plan's and a
/// robot map's alike, all else in order; its zones are still delivered, and
/// the robot holds.
#[test]
fn a1_a_reply_without_care_places_has_no_robot_part() {
    let exit = zone_view("entry", "ApartmentExit", vec![[5.0, -0.5], [5.4, -0.5], [5.4, 0.5]]);
    let plan = plan_reply(&room_plan(true, vec![dock_item("dock", 2.0)], vec![]), vec![exit.clone()], None);
    assert_eq!(robot_refusal(&plan), NO_CARE_PLACES);
    assert_eq!(map_of(&CommissionedMsg::from_reply(&plan)).zones.len(), 1, "the zones are delivered");
    let robot = DeviceMapReply { care_places: None, ..robot_reply(vec![exit]) };
    assert_eq!(robot_refusal(&robot), NO_CARE_PLACES);
    assert_eq!(holds_on(&robot), NO_CARE_PLACES);
}

/// A2: a care place that is not finite gives no robot part, naming it, for
/// each of the five and both formats. It is checked before the dock items
/// and the dock rule: a NaN dock heading is refused as not finite.
#[test]
fn a2_a_care_place_that_is_not_finite_gives_no_robot_part() {
    let dock = dock_item("dock", 2.0);
    let plan = room_plan(true, vec![dock.clone()], vec![]);
    let cases: [(&str, fn(&mut ApartmentPlaces)); 5] = [
        ("dock", |p| p.dock[2] = f32::NAN),
        ("wait point", |p| p.wait_point[0] = f32::INFINITY),
        ("aid bedside place", |p| p.aid_bedside[1] = f32::NAN),
        ("stand-up point", |p| p.stand_up[0] = f32::NEG_INFINITY),
        ("aid heading", |p| p.aid_parked_yaw = f32::NAN),
    ];
    for (what, spoil) in cases {
        let mut places = plan_places(&dock);
        spoil(&mut places);
        let e = robot_refusal(&plan_reply(&plan, vec![], Some(places)));
        assert!(e.starts_with(&format!("the care places' {what} [")) && e.ends_with("is not finite metres and radians"), "{what}: {e}");
        let mut robot = robot_reply(vec![]);
        spoil(&mut robot.care_places.as_mut().unwrap().places);
        let e = robot_refusal(&robot);
        assert!(e.starts_with(&format!("the care places' {what} [")), "a robot's map, {what}: {e}");
    }
}

/// A3: a floor plan with no robot dock item gives no robot part: no dock
/// place can be the docking pose at it.
#[test]
fn a3_a_floor_plan_without_a_robot_dock_gives_no_robot_part() {
    let places = plan_places(&dock_item("dock", 2.0));
    assert_eq!(robot_refusal(&plan_reply(&room_plan(true, vec![], vec![]), vec![], Some(places))), NO_DOCK_ITEM);
}

/// A4 (ruling (3)): a floor plan with two robot docks gives no robot part,
/// though its dock place is the docking pose at one of them.
#[test]
fn a4_a_floor_plan_with_two_robot_docks_gives_no_robot_part() {
    let (one, two) = (dock_item("dock", 2.0), dock_item("dock-2", 3.0));
    let e = robot_refusal(&plan_reply(&room_plan(true, vec![one.clone(), two], vec![]), vec![], Some(plan_places(&one))));
    assert!(e.contains("has 2 robot docks (dock, dock-2)"), "{e}");
}

/// A5: a floor plan the product cannot grid (no walls, vigil-mapping
/// `floor_plan::grid`) gives no robot part.
#[test]
fn a5_a_floor_plan_with_no_grid_gives_no_robot_part() {
    let dock = dock_item("dock", 2.0);
    let e = robot_refusal(&plan_reply(&room_plan(false, vec![dock.clone()], vec![]), vec![], Some(plan_places(&dock))));
    assert!(e.starts_with("the floor plan's grid: ") && e.contains("walls"), "{e}");
}

/// A6: care places missing a place do not parse as a `DeviceMapReply` at all
/// (`ApartmentPlaces` has no optional field), so they never reach `from_reply`.
#[test]
fn a6_care_places_missing_a_place_do_not_parse() {
    let whole = serde_json::to_value(robot_reply(vec![])).unwrap();
    assert!(serde_json::from_value::<DeviceMapReply>(whole.clone()).is_ok(), "the control");
    for key in ["dock", "waitPoint", "aidBedside", "standUp", "aidParkedYaw"] {
        let mut less = whole.clone();
        less["carePlaces"].as_object_mut().unwrap().remove(key).unwrap_or_else(|| panic!("no {key}"));
        let e = serde_json::from_value::<DeviceMapReply>(less).expect_err(key);
        assert!(e.to_string().contains(key), "{key}: {e}");
    }
}

/// FC-2 for a robot's map (ruling 5): its dock place must be the map's own
/// docking pose (`SiteMap::places.dock`), both through the registration,
/// within the dock rule's 1e-6 m and 1e-6 rad. 2e-6 off in x, or in heading,
/// is refused, naming both poses, and the robot holds; 5e-7 off is applied.
#[test]
fn fc2_a_robot_maps_dock_place_must_be_its_own_docking_pose() {
    let moved = |dx: f32, dyaw: f32| {
        let mut reply = robot_reply(vec![]);
        let d = &mut reply.care_places.as_mut().unwrap().places.dock;
        d[0] += dx;
        d[2] += dyaw;
        reply
    };
    for (dx, dyaw) in [(2e-6, 0.0), (0.0, 2e-6)] {
        let reply = moved(dx, dyaw);
        let e = robot_refusal(&reply);
        assert!(e.contains("is not the robot map's own docking pose through its registration [0.6, 2.0, 0.0]"), "{e}");
        assert_eq!(holds_on(&reply), e);
    }
    for (dx, dyaw) in [(5e-7, 0.0), (0.0, 5e-7)] {
        node_on(&moved(dx, dyaw));
    }
}

/// T-PLACES, a floor plan: the robot part's dock, wait point, stand-up point
/// and aid heading are the care places bit for bit (a floor plan is in the
/// site frame); its grid is the product's grid of the plan (vigil-mapping
/// `floor_plan::grid`) cell for cell; and the robot node's localiser starts
/// on that grid at the dock.
#[test]
fn t_places_a_floor_plans_robot_part_is_its_care_places_on_the_plans_grid() {
    let dock = dock_item("dock", 2.0);
    let plan = room_plan(true, vec![dock.clone()], vec![]);
    let places = plan_places(&dock);
    let reply = plan_reply(&plan, vec![], Some(places.clone()));
    let msg = CommissionedMsg::from_reply(&reply);
    let r = map_of(&msg).robot.as_ref().expect("a robot part");
    let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&[r.dock.x, r.dock.y, r.dock.yaw]), bits(&places.dock));
    assert_eq!(bits(&r.wait_point), bits(&places.wait_point));
    assert_eq!(bits(&r.stand_up), bits(&places.stand_up));
    assert_eq!(r.aid_parked_yaw.to_bits(), places.aid_parked_yaw.to_bits());
    assert_eq!(r.grid, GridMsg::from(&vigil_mapping::floor_plan::grid(&plan).unwrap()), "the plan's grid, cell for cell");
    assert!(r.surfaces.is_empty(), "the localiser runs on the grid");
    // The localiser takes the first odometry message as its reference: the estimate is the dock.
    let mut node = node_on(&reply);
    node.handle(RobotReq::Odometry(OdometryMsg { t: 9.95, left_m: 0.0, right_m: 0.0 }));
    match node.handle(RobotReq::Odometry(OdometryMsg { t: 10.0, left_m: 0.0, right_m: 0.0 })) {
        RobotRep::Pose(p) => assert!((p.pose.x - places.dock[0]).abs() < 1e-6 && (p.pose.y - places.dock[1]).abs() < 1e-6, "{p:?}"),
        other => panic!("{other:?}"),
    }
}

/// T-PLACES, a robot's map turned a quarter turn onto the site plan: the care
/// places are turned by its registration (to 1e-4 m, v2's transform
/// tolerance). A map recording no wait, bedside or stand-up place of its own
/// (a robot's map records none, B31c, N-35) is applied: it is no longer
/// refused for "no wait point".
#[test]
fn t_places_a_robot_maps_care_places_are_turned_by_its_registration() {
    let mut doc: SiteMap = serde_json::from_str(&site_map([10.0, 5.0, std::f32::consts::FRAC_PI_2])).unwrap();
    (doc.places.wait_point, doc.places.standing_at_bed, doc.places.aid_bedside) = (None, None, None);
    let reply = DeviceMapReply { document: serde_json::to_string(&doc).unwrap(), ..robot_reply(vec![]) };
    let msg = CommissionedMsg::from_reply(&reply);
    let r = map_of(&msg).robot.as_ref().expect("a robot part from the care places alone");
    // Map (x, y) is site (10 - y, 5 + x).
    let near = |p: [f32; 2], q: [f32; 2]| (p[0] - q[0]).abs() < 1e-4 && (p[1] - q[1]).abs() < 1e-4;
    assert!(near([r.dock.x, r.dock.y], [10.0, 5.0]) && (r.dock.yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-4, "{:?}", r.dock);
    assert!(near(r.wait_point, [11.2, 5.4]), "{:?}", r.wait_point);
    assert!(near(r.stand_up, [8.8, 4.9]), "{:?}", r.stand_up);
    assert!((r.aid_parked_yaw - (0.3 + std::f32::consts::FRAC_PI_2)).abs() < 1e-4);
    node_on(&reply);
}

/// A polygon's centre, the mean of its points (the route places' rule).
fn centre_of(polygon: &[[f32; 2]]) -> [f32; 2] {
    let n = polygon.len() as f32;
    let sum = polygon.iter().fold([0.0f32; 2], |s, p| [s[0] + p[0], s[1] + p[1]]);
    [sum[0] / n, sum[1] / n]
}

/// T-ROUTE (ruling (1)), a floor plan: the resident's route places are the
/// centres of the zones staff confirmed, never the document's proposals.
/// The document proposes a bathroom door A, an exit E and an exit R that
/// staff rejected; staff moved A by 0.5 m (B) and E by 0.4 m (F), and added
/// a second exit G. Through from_reply, Setup and Commissioned, the route
/// places are centre(B), bit for bit (0.5 m from centre(A)), and
/// [centre(F), centre(G)] in map order, and the first route leads to the
/// free cell nearest centre(B) on the plan's grid inflated by the aid's half
/// width (vigil-robot `resident_routes`).
#[test]
fn t_route_a_staff_corrected_zone_moves_the_route_place() {
    let shift = |poly: &[[f32; 2]], d: [f32; 2]| poly.iter().map(|p| [p[0] + d[0], p[1] + d[1]]).collect::<Vec<_>>();
    let a = vec![[3.0, 2.3], [3.6, 2.3], [3.6, 2.7], [3.0, 2.7]];
    let e = vec![[5.5, 1.0], [5.9, 1.0], [5.9, 1.8], [5.5, 1.8]];
    let r = vec![[2.0, 3.5], [2.8, 3.5], [2.8, 3.9], [2.0, 3.9]];
    let (b, f) = (shift(&a, [0.5, 0.0]), shift(&e, [0.0, 0.4]));
    let g = vec![[1.0, 0.1], [1.8, 0.1], [1.8, 0.5], [1.0, 0.5]];
    let proposal = |id: &str, kind, polygon: &Vec<[f32; 2]>| Zone { id: id.into(), kind, polygon: polygon.clone() };
    let dock = dock_item("dock", 2.0);
    let plan = room_plan(
        true,
        vec![dock.clone()],
        vec![proposal("bath", ZoneKind::BathroomDoor, &a), proposal("entry", ZoneKind::ApartmentExit, &e), proposal("rejected", ZoneKind::ApartmentExit, &r)],
    );
    let confirmed = vec![zone_view("bath", "BathroomDoor", b.clone()), zone_view("entry", "ApartmentExit", f.clone()), zone_view("patio", "ApartmentExit", g.clone())];
    let node = node_on(&plan_reply(&plan, confirmed, Some(plan_places(&dock))));
    let mission = node.mission().expect("a mission");
    let p = mission.places();
    assert_eq!(p.bathroom_door.map(|c| c.map(f32::to_bits)), Some(centre_of(&b).map(f32::to_bits)), "centre(B), bit for bit");
    let moved = centre_of(&b)[0] - centre_of(&a)[0];
    assert!((moved - 0.5).abs() <= 1e-6 && centre_of(&b)[1] == centre_of(&a)[1], "0.5 m from centre(A): {moved}");
    assert_eq!(p.apartment_exits, vec![centre_of(&f), centre_of(&g)], "the exits in map order");
    for proposed in [&a, &e, &r] {
        let c = centre_of(proposed);
        assert!(p.bathroom_door != Some(c) && !p.apartment_exits.contains(&c), "a route place from the document's proposal at {c:?}");
    }
    assert_eq!(mission.routes().len(), 3, "the bathroom door's and the two exits'");
    let inflated = vigil_mapping::floor_plan::grid(&plan).unwrap().inflated(setup().aid_size[1] / 2.0);
    assert_eq!(mission.routes()[0].last().copied(), inflated.nearest_free(centre_of(&b)), "the first route leads to centre(B)'s free cell");
}

/// T-ROUTE, a robot's map turned a quarter turn: a zone its document
/// proposes and staff rejected (so absent from the confirmed zones) gives no
/// route place, and the confirmed ones are turned onto the site plan by the
/// registration (to 1e-4 m).
#[test]
fn t_route_a_robot_maps_route_places_are_its_confirmed_zones_turned() {
    let mut doc: SiteMap = serde_json::from_str(&site_map([10.0, 5.0, std::f32::consts::FRAC_PI_2])).unwrap();
    let square = |x: f32| vec![[x - 0.2, -0.2], [x + 0.2, -0.2], [x + 0.2, 0.2], [x - 0.2, 0.2]];
    doc.zones.extend([
        MappedZone { zone: Zone { id: "bath".into(), kind: ZoneKind::BathroomDoor, polygon: square(2.2) }, status: ProposalStatus::Proposed, rule: "test".into() },
        MappedZone { zone: Zone { id: "rejected".into(), kind: ZoneKind::ApartmentExit, polygon: square(3.2) }, status: ProposalStatus::Rejected, rule: "test".into() },
    ]);
    let confirmed = vec![zone_view("bath", "BathroomDoor", square(2.6)), zone_view("entry", "ApartmentExit", square(5.0))];
    let node = node_on(&DeviceMapReply { document: serde_json::to_string(&doc).unwrap(), ..robot_reply(confirmed) });
    let p = node.mission().expect("a mission").places();
    // Map (x, y) is site (10 - y, 5 + x).
    let near = |p: [f32; 2], q: [f32; 2]| (p[0] - q[0]).abs() < 1e-4 && (p[1] - q[1]).abs() < 1e-4;
    assert!(p.bathroom_door.is_some_and(|c| near(c, [10.0, 7.6])), "staff's bathroom door, not the proposal: {:?}", p.bathroom_door);
    assert_eq!(p.apartment_exits.len(), 1, "none from the rejected proposal: {:?}", p.apartment_exits);
    assert!(near(p.apartment_exits[0], [10.0, 10.0]), "{:?}", p.apartment_exits);
}

// ---- the room node's body axis over the bus ---------------------------------

/// A fall alert and one tick, from its dock, to a commissioned robot node
/// behind its own vigil-ipc server (postcard both ways), the resident on the
/// floor at `RESIDENT` with the room node's `head` of them.
fn fall_tick_over_the_bus(head: Option<[f32; 2]>) -> TickRep {
    let dir = common::ns_dir();
    let mut node = node_on(&robot_reply(vec![]));
    let at = dir.clone();
    std::thread::spawn(move || vigil_nodes::serve::serve(vigil_nodes::names::ROBOT, Some(&at), &mut node));
    for _ in 0..200 {
        if vigil_ipc::Client::open_in(&dir, vigil_nodes::names::ROBOT).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let mut bus = vigil_nodes::bus::IpcBus::new(Some(&dir));
    use vigil_nodes::bus::ProductBus;
    assert_eq!(bus.robot(RobotReq::Alert(fall())).unwrap().rep, RobotRep::Ack);
    match bus.robot(RobotReq::Tick(ViewMsg { resident_head_pos: head, ..fall_view(10.0) })).unwrap().rep {
        RobotRep::Tick(t) => t,
        other => panic!("{other:?}"),
    }
}

/// The room node's body axis reaches the mission over the bus. With the
/// resident's head 0.7 m east of their reported hips, the robot sets off for
/// the 0.6 m circle's point off the body's line where the chest (0.35 m
/// towards the head) has the lowest share, and says that share once: under
/// the reported position's 0.61, still over the 20 Hz limit. Without it, as
/// before the field, it sets off for the 0.6 m circle and says the reported
/// position's 0.61 once.
#[test]
fn the_body_axis_reaches_the_mission_over_the_bus() {
    use vigil_robot::mission::{body_axis, chest_radial_share, clear_of_the_body, lying_chest, max_radial_share, FALL_ERRAND_START, RADAR_SHARE_NOTE};
    let notes = |t: &TickRep| t.events.iter().filter(|e| e.2.starts_with(RADAR_SHARE_NOTE)).map(|e| e.2.clone()).collect::<Vec<_>>();
    let set_off = |t: &TickRep| t.events.iter().filter(|e| e.0 == EventKind::RobotDispatched && e.2 == FALL_ERRAND_START).count();
    let neck = vigil_robot::BodyTargets::responding().neck_m;
    let max = max_radial_share(&vigil_core::radar::head_radar_config());
    let head = [RESIDENT[0] + 0.7, RESIDENT[1]];
    let with = fall_tick_over_the_bus(Some(head));
    let said = notes(&with);
    assert_eq!((set_off(&with), said.len()), (1, 1), "{:?}", with.events);
    let goal = *with.path.last().expect("a route to the standoff");
    let axis = body_axis(RESIDENT, Some(head)).expect("an axis");
    let share = chest_radial_share(goal, lying_chest(RESIDENT, Some(axis)), neck);
    assert!(((goal[0] - RESIDENT[0]).hypot(goal[1] - RESIDENT[1]) - 0.6).abs() < 1e-3 && clear_of_the_body(goal, RESIDENT, axis), "planned for {goal:?}");
    assert!(share > max && share < 0.5 && said[0].contains(&format!("{share:.2} of the chest's motion")), "{share} {}", said[0]);
    let without = fall_tick_over_the_bus(None);
    let said = notes(&without);
    assert_eq!((set_off(&without), said.len()), (1, 1), "{:?}", without.events);
    assert!(said[0].contains("0.61 of the chest's motion"), "{}", said[0]);
    let goal = *without.path.last().expect("a route to the standoff");
    assert!(((goal[0] - RESIDENT[0]).hypot(goal[1] - RESIDENT[1]) - 0.6).abs() < 1e-3, "planned for {goal:?}");
}
