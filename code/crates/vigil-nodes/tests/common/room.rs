//! A robot node commissioned on an open 6 × 4 m room, the way a device is:
//! `Setup`, then `Commissioned` from a confirmed floor plan's reply through
//! the one constructor (`CommissionedMsg::from_reply`, ledger N-32). The
//! robot tests here moved off the simulator's `Configure` with CAREHOME's (c),
//! which removes it: a variant nothing sends is a second, untested path. The
//! room's walls lie on its edges; its dock item stands so that
//! the docking pose at it (vigil-hw `charge::docking_pose_of`, the dock rule)
//! is the tests' dock: x 0.272 + 0.328 = 0.600 m, y 2.0, facing +x, where the
//! tests' open room had it before.

use vigil_contract::*;
use vigil_nav::Pose2;
use vigil_nodes::msg::{CommissionState, CommissionedMsg, RobotRep, RobotReq, RobotSetupMsg};
use vigil_nodes::node::Node;
use vigil_nodes::robot::RobotNode;

pub const MAP_ID: &str = "4d2c0b1e-0000-4000-8000-0000000000c1";
pub const VERSION: u32 = 1;

/// The dock item: its back 0.272 m from the west wall's centre line, so the
/// robot docks with its centre at x 0.6 (the dock frame's 0.328 m).
pub fn dock_item() -> Furniture {
    Furniture {
        id: "dock".into(),
        kind: FurnitureKind::RobotDock,
        position: [0.337, 2.0],
        yaw_rad: std::f32::consts::FRAC_PI_2,
        size_m: [0.5, 0.13, 0.135],
        movable: false,
    }
}

/// The robot's dock: the docking pose at `dock_item`.
pub fn dock() -> Pose2 {
    let [x, y, yaw] = vigil_robot::docking_pose_of(&dock_item());
    Pose2 { x, y, yaw }
}

/// The confirmed floor plan's reply for the open room: its four walls and the
/// dock item, no zones, and care places with the dock, `wait_point`,
/// `stand_up` and the walking aid's parked heading `aid_parked_yaw`.
pub fn reply(wait_point: [f32; 2], stand_up: [f32; 2], aid_parked_yaw: f32) -> DeviceMapReply {
    let wall = |id: &str, a: [f32; 2], b: [f32; 2]| Wall { id: id.into(), a, b, thickness_m: 0.12, height_m: 2.4, construction: None };
    let plan = Layout {
        name: "open room".into(),
        ceiling_height_m: 2.4,
        rooms: vec![],
        walls: vec![wall("s", [0.0, 0.0], [6.0, 0.0]), wall("e", [6.0, 0.0], [6.0, 4.0]), wall("n", [6.0, 4.0], [0.0, 4.0]), wall("w", [0.0, 4.0], [0.0, 0.0])],
        openings: vec![],
        furniture: vec![dock_item()],
        zones: vec![],
    };
    let d = dock();
    let places = ApartmentPlaces { dock: [d.x, d.y, d.yaw], wait_point, aid_bedside: [4.6, 3.0], stand_up, aid_parked_yaw };
    DeviceMapReply {
        map: MapVersionView {
            id: MAP_ID.into(),
            apartment_id: "apt-1".into(),
            version: VERSION,
            status: MapStatus::Confirmed,
            source: MapSource::FloorPlanImport,
            format: FLOOR_PLAN_FORMAT.into(),
            sha256: "ab".repeat(32),
            bytes: 0,
            uploaded_by: "admin".into(),
            created_at: "2026-11-15T10:00:00Z".into(),
            confirmed_at: Some("2026-11-15T11:00:00Z".into()),
            zones: vec![],
            sensors: vec![],
        },
        document: serde_json::to_string(&plan).expect("the plan serialises"),
        sign_offs: vec![],
        care_places: Some(CarePlacesValue { map_id: MAP_ID.into(), version: VERSION, places }),
    }
}

/// A robot node set up (radius 0.27 m, stand-off 0.6 m, the reference
/// walker's footprint, no room view) and commissioned on `reply`, applied.
pub fn commissioned_node(reply: &DeviceMapReply) -> RobotNode {
    let mut node = RobotNode::default();
    let setup = RobotSetupMsg { robot_radius_m: 0.27, standoff_m: 0.6, aid_size: [0.6, 0.55], room_view: None };
    assert_eq!(node.handle(RobotReq::Setup(setup)), RobotRep::Configured);
    match node.handle(RobotReq::Commissioned(CommissionedMsg::from_reply(reply))) {
        RobotRep::Commissioned(CommissionState::Applied { map_id, version }) => assert_eq!((map_id.as_str(), version), (MAP_ID, VERSION)),
        other => panic!("the open room's map is not applied: {other:?}"),
    }
    node
}
