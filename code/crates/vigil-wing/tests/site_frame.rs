//! The site frame at the World's end (ledger N-32, CAREHOME's (c), row B48),
//! on the wing's 8 apartments: each apartment's World runs in
//! the standard apartment's own frame and maps what it gives the product
//! through its placement in the wing (`AptSetup::site_from_apartment`,
//! vigil-world `site_frame::SiteFrame`), and maps back only what it records
//! and scores.
//!
//! - T-RT: every point of each apartment's floor plan and layout round-trips
//!   through its site frame to 1e-6 m in each coordinate (R1's rule), every
//!   heading to 1e-6 rad.
//! - T-R1: each apartment's layout, placed, is its confirmed floor plan to
//!   1e-6 m (the committed layout fixture cut by the apartment's id, and the
//!   committed reply's document).
//! - T-NODEF: the placement has no `Default`, vigil-world's code outside
//!   site_frame.rs makes none, and the wing passes each apartment's own.
//! - T-R1-REFUSE: a World given another apartment's placement refuses to
//!   run, naming the first element that differs.
//! - T-YAW: a placement turned by a multiple of π/2 (to Placement's 1e-6
//!   snap) is accepted, any other turn refused with a message naming it.
//! - T-R5: what the World records comes back in the apartment's frame, bit
//!   for bit the back-map of what the node answered (perception frames, the
//!   robot's path), and its localisation is scored on the back-mapped
//!   estimate.
//! - T-R8: the head radar starts on the robot at rest on its dock.
//! - T-FRAME: a keep-out drawn in the site frame lands, through the World's
//!   whole path, on exactly the cells a direct rasterisation gives.
//! - T-RV, T-REPLY's World half, T-DOCK-DEMO through the World, T-WAIT and
//!   T-NODES: every World's robot applies its reply; the room view it was
//!   sent is the World's own grid moved by the index map, 0 cells differing;
//!   the World's commissioning message is `from_reply` on the committed file;
//!   the reply's wait point is the apartment's `Places::robot_wait` placed,
//!   and the robot waits first where `first_waiting_place` says; what the
//!   World sends the room node is its own values mapped out, or the reply's.
//!
//! Every World here runs with the commissioning configuration
//! (`WingConfig::commissioning`): before phase C's re-measure the place
//! bounds hold at no layout aid place (#139).

use std::f32::consts::FRAC_PI_2;
use std::sync::{Arc, Mutex};
use vigil_contract::*;
use vigil_core::state::{PersonState, Role};
use vigil_nav::Grid;
use vigil_nodes::bus::{LocalBus, ProductBus, Timed};
use vigil_nodes::msg::*;
use vigil_nodes::node::Node;
use vigil_nodes::robot::RobotNode;
use vigil_wing::layout::placement;
use vigil_wing::{apartment, plan, WingConfig};
use vigil_world::breathing::BreathingState;
use vigil_world::resident::body_points;
use vigil_world::site_frame::{floor_plan_difference, Placement, SiteFrame, R1_TOL_M, R1_TOL_RAD};
use vigil_world::world::{check_floor_plan, robot_room_view};
use vigil_world::{AidMove, AptNow, ResidentNow, World, WorldConfig};

// ---- shared ------------------------------------------------------------------

fn id(i: usize) -> String {
    format!("apt-{}", i + 1)
}

/// Apartment `i`'s site frame: its placement in the wing.
fn site(i: usize) -> SiteFrame {
    SiteFrame::new(placement(i)).unwrap_or_else(|e| panic!("{}: {e}", id(i)))
}

/// Apartment `i` as its World builds it (its resident's entry closer).
fn apartment_of(i: usize) -> vigil_world::apartment::Apartment {
    vigil_world::apartment::build_for(plan::tonight()[i].profile.uses_walking_aid)
}

/// The committed layout fixture's wing layout and apartments.
fn committed_record() -> (Layout, Vec<WingApartment>) {
    let path = fixtures::path(env!("CARGO_MANIFEST_DIR"), vigil_wing::output::LAYOUT_FIXTURE);
    let v: serde_json::Value = serde_json::from_slice(&fixtures::read_json_bytes(&path).unwrap()).unwrap();
    (serde_json::from_value(v["layout"].clone()).unwrap(), serde_json::from_value(v["apartments"].clone()).unwrap())
}

/// One apartment's floor plan cut from the wing layout by its id prefix (as
/// vigil-cloud demo.rs `floor_plan` cuts it).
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

/// The committed device map replies.
fn replies() -> std::collections::BTreeMap<String, DeviceMapReply> {
    fixtures::read_device_map_replies(&vigil_world::world::default_device_map_replies()).unwrap()
}

/// The commissioning configuration (see the module).
fn commissioning() -> WingConfig {
    WingConfig { commissioning: true, ..WingConfig::default() }
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f64 {
    (a[0] as f64 - b[0] as f64).hypot(a[1] as f64 - b[1] as f64)
}

fn turned(a: f32, b: f32) -> f64 {
    let d = a as f64 - b as f64;
    (d + std::f64::consts::PI).rem_euclid(2.0 * std::f64::consts::PI) - std::f64::consts::PI
}

/// What the World sent on its bus, in order: every ceiling request but the
/// camera frames (kept apart in `camera`: each frame's time and pixels), every
/// care request, and every robot request but the scans, depth and radar
/// frames, each with its reply; and every ceiling reply and robot tick reply.
#[derive(Default)]
struct Sent {
    ceiling: Vec<CeilingReq>,
    camera: Vec<(f32, Vec<u8>)>,
    ceiling_reps: Vec<CeilingRep>,
    care: Vec<CareReq>,
    robot: Vec<(RobotReq, RobotRep)>,
    ticks: Vec<TickRep>,
}

/// A product bus that keeps everything it carries (`Sent`): the room node in
/// this process (LocalBus), the robot node a node of the test's own, so the
/// test reads what the World made of it.
struct Capture {
    local: LocalBus,
    robot: Arc<Mutex<RobotNode>>,
    sent: Arc<Mutex<Sent>>,
}

impl ProductBus for Capture {
    fn ceiling(&mut self, req: CeilingReq) -> std::io::Result<Timed<CeilingRep>> {
        match &req {
            CeilingReq::Camera { t, pixels } => self.sent.lock().unwrap().camera.push((*t, pixels.clone())),
            other => self.sent.lock().unwrap().ceiling.push(other.clone()),
        }
        let rep = self.local.ceiling(req)?;
        self.sent.lock().unwrap().ceiling_reps.push(rep.rep.clone());
        Ok(rep)
    }
    fn care(&mut self, req: CareReq) -> std::io::Result<Timed<CareRep>> {
        self.sent.lock().unwrap().care.push(req.clone());
        self.local.care(req)
    }
    fn robot(&mut self, req: RobotReq) -> std::io::Result<Timed<RobotRep>> {
        let keep = (!matches!(req, RobotReq::Scan { .. } | RobotReq::Depth(_) | RobotReq::Radar(_))).then(|| req.clone());
        let rep = self.robot.lock().unwrap().handle(req);
        let mut sent = self.sent.lock().unwrap();
        if let RobotRep::Tick(t) = &rep {
            sent.ticks.push(t.clone());
        }
        if let Some(req) = keep {
            sent.robot.push((req, rep.clone()));
        }
        Ok(Timed { rep, node_ns: 0, ipc_ns: None, total_ns: 0 })
    }
    fn in_process(&self) -> bool {
        true
    }
}

/// Apartment `i`'s World on a capturing bus, on `cfg`.
fn captured(i: usize, cfg: &WorldConfig, site_from_apartment: Placement) -> (World, Arc<Mutex<RobotNode>>, Arc<Mutex<Sent>>) {
    let c = commissioning();
    let setup = vigil_world::AptSetup { site_from_apartment, ..apartment::setup(i, &vigil_wing::layout::build(), &plan::tonight()[i], None, c.apartment_seed(i)) };
    let (robot, sent) = (Arc::new(Mutex::new(RobotNode::default())), Arc::new(Mutex::new(Sent::default())));
    let bus = Capture { local: LocalBus::default(), robot: robot.clone(), sent: sent.clone() };
    (World::with_bus(cfg, setup, Box::new(bus)), robot, sent)
}

/// Every floor point of a layout: wall ends, room and zone vertices, furniture centres.
fn points(l: &Layout) -> Vec<[f32; 2]> {
    let mut out: Vec<[f32; 2]> = l.walls.iter().flat_map(|w| [w.a, w.b]).collect();
    out.extend(l.rooms.iter().flat_map(|r| r.polygon.iter().copied()));
    out.extend(l.zones.iter().flat_map(|z| z.polygon.iter().copied()));
    out.extend(l.furniture.iter().map(|f| f.position));
    out
}

// ---- T-RT, T-R1, T-NODEF, T-YAW ------------------------------------------------

/// T-RT (the frame tests', 1e-6): every point of the apartment's floor plan (the
/// committed layout fixture cut by its id, site frame) taken to the apartment
/// and back, and every point of the apartment's layout taken to the site and
/// back, lands within 1e-6 m of itself in each coordinate; every heading
/// within 1e-6 rad. The criterion is per coordinate, aligned to R1's own
/// rule (`floor_plan_difference`, and layout_fixture.rs (a)), which is the
/// physical bound: half an f32 ulp between 16 and 32 m is 9.5e-7 m per
/// coordinate, so the east row holds with little slack. Two such errors
/// together are farther than 1e-6 m as a distance (1.066e-6 m measured at the
/// cut on 2aad0120), so the Euclidean figure is printed beside the asserted
/// one, never asserted.
#[test]
fn t_rt_every_point_round_trips_through_its_site_frame() {
    let (wing, _) = committed_record();
    let (mut worst_axis, mut worst_m, mut worst_rad) = (0.0f64, 0.0f64, 0.0f64);
    let mut take = |a: [f32; 2], b: [f32; 2]| {
        let axis = (a[0] as f64 - b[0] as f64).abs().max((a[1] as f64 - b[1] as f64).abs());
        (worst_axis, worst_m) = (worst_axis.max(axis), worst_m.max(dist(a, b)));
    };
    for i in 0..8 {
        let s = site(i);
        let (plan, own) = (plan_of(&wing, &id(i)), apartment_of(i).layout);
        for p in points(&plan) {
            take(s.to_site(s.to_apartment(p)), p);
        }
        for q in points(&own) {
            take(s.to_apartment(s.to_site(q)), q);
        }
        for f in plan.furniture.iter().chain(&own.furniture) {
            worst_rad = worst_rad.max(turned(s.to_site_yaw(s.to_apartment_yaw(f.yaw_rad)), f.yaw_rad).abs());
            worst_rad = worst_rad.max(turned(s.to_apartment_yaw(s.to_site_yaw(f.yaw_rad)), f.yaw_rad).abs());
        }
    }
    eprintln!("T-RT largest round-trip error over the 8 apartments: {worst_axis:e} m in a coordinate (asserted), {worst_m:e} m as a distance (printed), {worst_rad:e} rad");
    assert!(worst_axis <= R1_TOL_M && worst_rad <= R1_TOL_RAD, "{worst_axis:e} m in a coordinate, {worst_rad:e} rad");
}

/// T-R1 (R1): each apartment's layout as its World builds it,
/// placed by its placement, is its floor plan: the committed layout fixture
/// cut by its id, and the committed reply's document (the World's own check,
/// `world::check_floor_plan`), element for element to 1e-6 m. Both go through
/// the same `to_site_layout`, so bit identity is expected; it is printed.
#[test]
fn t_r1_each_apartment_placed_is_its_confirmed_floor_plan() {
    let (wing, _) = committed_record();
    let replies = replies();
    for i in 0..8 {
        let (s, apt) = (site(i), apartment_of(i));
        let placed = s.to_site_layout(&apt.layout, &id(i));
        let plan = plan_of(&wing, &id(i));
        assert_eq!(floor_plan_difference(&placed, &plan), None, "{}: the layout fixture's plan", id(i));
        let reply = replies.get(&id(i)).unwrap_or_else(|| panic!("{}: no reply", id(i)));
        check_floor_plan(&s, &apt.layout, &id(i), reply).unwrap_or_else(|e| panic!("{}: {e}", id(i)));
        let document: Layout = serde_json::from_str(&reply.document).unwrap();
        let bits = (placed.rooms == plan.rooms, placed.walls == plan.walls, placed.openings == plan.openings, placed.furniture == plan.furniture, placed.zones == plan.zones);
        eprintln!("T-R1 {}: within {R1_TOL_M:e} m and {R1_TOL_RAD:e} rad; bit for bit (rooms, walls, openings, items, zones): {bits:?}; the reply's document is the fixture's plan: {}", id(i), document.walls == plan.walls && document.zones == plan.zones && document.furniture == plan.furniture);
        assert!(placed.walls.iter().any(|w| w.id == format!("{}/notch", id(i))), "{}: the notch wall is the apartment's own", id(i));
    }
}

/// `(&Probe::<T>(..)).has_default()` answers whether `T` has a `Default`,
/// without naming one (autoref specialisation: the impl on `Probe<T>`, which
/// needs `T: Default`, is found before the fallback on `&Probe<T>`).
struct Probe<T>(std::marker::PhantomData<T>);
trait ViaDefault {
    fn has_default(&self) -> bool {
        true
    }
}
impl<T: Default> ViaDefault for Probe<T> {}
trait ViaNone {
    fn has_default(&self) -> bool {
        false
    }
}
impl<T> ViaNone for &Probe<T> {}

/// T-NODEF (R1, "no default"): the placement a World is given
/// has no `Default`; nothing in vigil-world's code outside site_frame.rs (its
/// tests apart) makes one, and site_frame.rs makes one only from a confirmed
/// floor plan (`placement_from_reply`, which no World calls), so a World's
/// placement is always its caller's; and the wing gives each apartment its own.
#[test]
fn t_nodef_a_worlds_placement_is_always_its_callers() {
    assert!((&Probe::<String>(std::marker::PhantomData)).has_default(), "the probe sees a Default where there is one");
    assert!(!(&Probe::<Placement>(std::marker::PhantomData)).has_default(), "Placement has a Default");
    assert!(!(&Probe::<SiteFrame>(std::marker::PhantomData)).has_default(), "SiteFrame has a Default");
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../vigil-world/src");
    let mut found = Vec::new();
    let mut files = vec![src.clone()];
    while let Some(p) = files.pop() {
        if p.is_dir() {
            files.extend(std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
            continue;
        }
        if p.extension().is_none_or(|x| x != "rs") || p.file_name().is_some_and(|n| n == "site_frame.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap();
        // The file's own tests (`#[cfg(test)] mod tests`, last in every file) apart.
        let code = text.split("#[cfg(test)]\nmod tests").next().unwrap();
        for (k, line) in code.lines().enumerate() {
            let line = line.split("//").next().unwrap();
            if line.contains("Placement {") || line.contains("Placement::identity") {
                found.push(format!("{}:{}: {}", p.display(), k + 1, line.trim()));
            }
        }
    }
    assert!(found.is_empty(), "vigil-world's code makes a placement: {found:#?}");
    let wing = vigil_wing::layout::build();
    for i in 0..8 {
        let s = apartment::setup(i, &wing, &plan::tonight()[i], None, 1);
        assert_eq!(s.site_from_apartment, wing.slots[i].placement, "{}", id(i));
    }
}

/// T-YAW (R3): the adapter accepts a placement turned by k·π/2 for k
/// = −4 to 4 (by Placement's own snap of sin and cos to 1e-6), and refuses
/// k·π/2 ± 2e-6, π/4 and 0.1, each with a message that names the turn; no
/// adapter exists for a refused one.
#[test]
fn t_yaw_only_quarter_turns_are_accepted() {
    for k in -4..=4 {
        let yaw = k as f32 * FRAC_PI_2;
        SiteFrame::new(Placement { origin: [19.4, 4.0], yaw }).unwrap_or_else(|e| panic!("k {k}: {e}"));
        for off in [2e-6f32, -2e-6] {
            let bad = yaw + off;
            let e = SiteFrame::new(Placement { origin: [19.4, 4.0], yaw: bad }).expect_err("refused");
            assert!(e.contains(&format!("{bad:e}")), "k {k} {off:e}: {e}");
        }
    }
    for bad in [std::f32::consts::FRAC_PI_4, 0.1] {
        let e = SiteFrame::new(Placement { origin: [0.0, 0.0], yaw: bad }).expect_err("refused");
        assert!(e.contains(&format!("{bad:e}")) && e.contains("not a multiple of π/2"), "{e}");
    }
}

// ---- T-R1-REFUSE, T-R8 -----------------------------------------------------------

/// T-R1-REFUSE: apartment 5's World given apartment 1's placement refuses to
/// run, naming the first element that differs; given its own, it runs.
#[test]
fn t_r1_refuse_a_world_given_another_apartments_placement_does_not_run() {
    let cfg = commissioning().world();
    let wrong = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| captured(4, &cfg, placement(0)))).map(|_| ()).expect_err("apt-5 at apt-1's placement must not run");
    let msg = wrong.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(msg.starts_with("apt-5: the apartment placed at [0.0, 0.0], yaw 0 rad is not its confirmed floor plan") && msg.contains("the first difference is room apt-5/bedroom"), "{msg}");
    eprintln!("T-R1-REFUSE: {msg}");
    let (world, _, _) = captured(4, &cfg, placement(4));
    assert_eq!(world.site_frame().placement(), placement(4));
}

/// T-R8: the head radar starts where the rig puts it on the robot at rest on
/// its dock, bit for bit; a dock moved 0.5 m moves it 0.5 m; and the old
/// literal is gone from world.rs.
#[test]
fn t_r8_the_head_radar_starts_on_the_robot_at_rest_on_its_dock() {
    let p = vigil_world::apartment::build().places;
    let start = vigil_world::world::head_radar_start(&p);
    let rig = vigil_optics::rig::head_radar_pose(&vigil_optics::rig::Mounts::default(), &vigil_world::world::robot_at_rest(p.robot_dock)).position;
    assert_eq!((start.x, start.y, start.z), (rig.x, rig.y, rig.z));
    let mut moved = p;
    moved.robot_dock.x += 0.5;
    let after = vigil_world::world::head_radar_start(&moved);
    assert!((after.x - start.x - 0.5).abs() < 1e-6 && (after.y - start.y).abs() < 1e-9 && (after.z - start.z).abs() < 1e-9, "{start:?} → {after:?}");
    let world_rs = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../vigil-world/src/world.rs")).unwrap();
    assert!(!world_rs.contains("V3::new(0.45, 1.70"), "the head radar's start literal is gone");
    eprintln!("T-R8: the head radar starts at ({:.4}, {:.4}, {:.4}) m, the robot docked at ({:.4}, {:.4})", start.x, start.y, start.z, p.robot_dock.x, p.robot_dock.y);
}

// ---- T-RV, T-REPLY (the World's half), T-DOCK-DEMO (a), T-WAIT, T-NODES -------------

/// The Setup and Commissioned the World sent, and the robot's answer to the latter.
fn commissioning_of(sent: &Sent) -> (RobotSetupMsg, CommissionedMsg, RobotRep) {
    let k = sent.robot.iter().position(|r| matches!(r.0, RobotReq::Commissioned(_))).expect("a Commissioned was sent");
    let (RobotReq::Setup(setup), RobotRep::Configured) = sent.robot[k - 1].clone() else { panic!("Setup first, then Commissioned: {:?}", sent.robot[k - 1]) };
    let (RobotReq::Commissioned(msg), answer) = sent.robot[k].clone() else { unreachable!() };
    (setup, msg, answer)
}

/// On all 8 apartments, each World built on a capturing bus:
/// - T-DOCK-DEMO's assumption (a) through the World's own path: its robot
///   answers `Applied` with its reply's map id and version and runs on it;
/// - T-REPLY's World half: the message the World sent is `from_reply` on the
///   committed file, and the World keeps that same message;
/// - T-RV: the room view sent in Setup is the World's own grid
///   (`robot_room_view`) moved by the placement's index map: the same w x h,
///   its origin the legacy corner moved, to 1e-6 m (computed in f64), and 0
///   cells differing;
/// - T-WAIT (i) and (ii): the reply's wait point, taken back to the
///   apartment's frame, is `Places::robot_wait` to 1e-6 m (i); the robot
///   waits first where `first_waiting_place` says, from the same reply and
///   site frame, bit for bit in the apartment's frame (ii);
/// - T-NODES: the room node's perception setup is the World's own values
///   mapped out (the exits and the stand-up point, bit for bit), and its camera,
///   mapped back, sits where apt-1's does with the same axis, to 1e-6 m (one
///   standard apartment, one mount); the care plan's exit zones, when it has
///   any, and the insights zones are the reply's own; the robot's control
///   ticks carry no pose (the type has none).
#[test]
fn every_worlds_robot_applies_its_reply_with_the_worlds_room_view_and_waits_at_its_wait_point() {
    let cfg = commissioning().world();
    let replies = replies();
    let mut camera_of_apt_1: Option<([f64; 3], [f64; 3])> = None;
    for i in 0..8 {
        let (s, apt) = (site(i), apartment_of(i));
        let reply = &replies[&id(i)];
        let (world, robot, sent) = captured(i, &cfg, placement(i));
        let sent = sent.lock().unwrap();
        let (setup, msg, answer) = commissioning_of(&sent);
        // T-DOCK-DEMO (a), T-REPLY.
        assert_eq!(answer, RobotRep::Commissioned(CommissionState::Applied { map_id: reply.map.id.clone(), version: reply.map.version }), "{}", id(i));
        assert_eq!(msg, CommissionedMsg::from_reply(reply), "{}: the message is from_reply on the file", id(i));
        assert_eq!(world.commissioned(), &msg, "{}", id(i));
        let robot = robot.lock().unwrap();
        assert_eq!(robot.commissioned_map(), Some((reply.map.id.as_str(), reply.map.version)), "{}", id(i));
        // T-RV.
        let legacy = robot_room_view(&apt);
        let view = setup.room_view.as_ref().expect("a room view").to_grid().unwrap();
        assert_eq!((view.w, view.h, view.res), (legacy.w, legacy.h, legacy.res), "{}: the grid's size", id(i));
        let (o, r) = (legacy.origin, legacy.res as f64);
        let pl = placement(i);
        let half_turn = (pl.yaw.abs() - std::f32::consts::PI).abs() < 1e-6;
        let corner = if half_turn { [o[0] as f64 + legacy.w as f64 * r, o[1] as f64 + legacy.h as f64 * r] } else { [o[0] as f64, o[1] as f64] };
        let (c, sn) = (if half_turn { -1.0 } else { 1.0 }, 0.0);
        let moved = [pl.origin[0] as f64 + c * corner[0] - sn * corner[1], pl.origin[1] as f64 + sn * corner[0] + c * corner[1]];
        let off = (view.origin[0] as f64 - moved[0]).abs().max((view.origin[1] as f64 - moved[1]).abs());
        assert!(off <= 1e-6, "{}: the room view's origin {:?} is {off:e} m from {moved:?}", id(i), view.origin);
        let differing = (0..legacy.h)
            .flat_map(|y| (0..legacy.w).map(move |x| (x, y)))
            .filter(|&c| legacy.occupied(c) != view.occupied(s.to_site_cell(c, legacy.w, legacy.h)))
            .count();
        assert_eq!(differing, 0, "{}: room view cells differing", id(i));
        // T-WAIT (i), (ii).
        let wait = reply.care_places.as_ref().unwrap().places.wait_point;
        let back = s.to_apartment(wait);
        assert!(dist(back, apt.places.robot_wait) <= 1e-6, "{}: the reply's wait point {wait:?} is {back:?} in the apartment, not {:?}", id(i), apt.places.robot_wait);
        let first = robot.mission().unwrap().waiting_places().first().map(|p| s.to_apartment(*p));
        let expected = vigil_world::world::first_waiting_place(&apt, &s, &reply);
        assert_eq!(first, expected, "{}: the robot waits first where first_waiting_place says", id(i));
        // T-NODES.
        let setup_msg = sent.ceiling.iter().find_map(|r| if let CeilingReq::PerceptionConfigure(p) = r { Some(p.clone()) } else { None }).expect("a perception setup");
        let own_exits = vigil_perception::room_exits(&apt.layout, apt.places.standing_at_bed);
        assert_eq!(setup_msg.exits, own_exits.iter().map(|q| s.to_site(*q)).collect::<Vec<_>>(), "{}: the exits mapped out", id(i));
        assert_eq!(setup_msg.room.standing_at_bed, s.to_site(apt.places.standing_at_bed), "{}", id(i));
        // The camera mapped back sits where apartment 1's does, its axis the same: one
        // standard apartment, one mount (apt-1's is its own, the identity).
        let v3 = |a: [f64; 3]| vigil_sim::vec3::V3::new(a[0], a[1], a[2]);
        let (cam, axis) = (s.placement().v3_to_local(v3(setup_msg.calibration.position)), s.placement().dir_to_local(v3(setup_msg.calibration.axis)));
        let (cam, axis) = ([cam.x, cam.y, cam.z], [axis.x, axis.y, axis.z]);
        match camera_of_apt_1 {
            None => camera_of_apt_1 = Some((cam, axis)),
            Some((c1, a1)) => {
                let far = |a: [f64; 3], b: [f64; 3]| (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f64::max);
                assert!(far(cam, c1) <= 1e-6 && far(axis, a1) <= 1e-6, "{}: the camera mapped back is at {cam:?} {axis:?}, apt-1's at {c1:?} {a1:?}", id(i));
            }
        }
        if i == 0 {
            assert_eq!(s.to_site(apt.places.standing_at_bed), apt.places.standing_at_bed, "apt-1 is the identity");
        }
        let exits = msg.map.as_ref().unwrap().zones_of(ZoneKind::ApartmentExit);
        let plan = sent.care.iter().find_map(|r| if let CareReq::Provision(p) = r { Some(p.clone()) } else { None }).expect("a care plan");
        assert!(plan.exit_zones.is_empty() || plan.exit_zones == exits, "{}: the care plan's exit zones are the reply's", id(i));
        let insights = sent.ceiling.iter().find_map(|r| if let CeilingReq::InsightsConfigure(m) = r { Some(m.zones.clone()) } else { None }).expect("insights");
        assert_eq!(insights, msg.map.as_ref().unwrap().zones, "{}: the insights zones are the reply's", id(i));
        eprintln!(
            "{}: applied {} v{}; room view {}x{} at {:?} ({off:e} m), 0 cells differ; waits first at {wait:?} (apartment {back:?}); camera at {cam:?} in the apartment",
            id(i),
            reply.map.id,
            reply.map.version,
            view.w,
            view.h,
            view.origin,
        );
    }
}

// ---- FC-1's room-node half, through the World -----------------------------------------

/// The committed replies with `edit` made, in a scratch file: a configuration on it.
fn replies_edited(name: &str, edit: impl FnOnce(&mut std::collections::BTreeMap<String, DeviceMapReply>)) -> WorldConfig {
    let mut all = replies();
    edit(&mut all);
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("vigil-wing-site-frame-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("device_map_replies.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&all).unwrap()).unwrap();
    WorldConfig { device_map_replies: path, ..commissioning().world() }
}

/// FC-1's room-node half (the half B49 left to B48), through the World's
/// path: a reply whose care places name another version of its map is refused
/// whole. The World stops before the room node gets any zone of it and before
/// the robot is commissioned: no care plan and no `Commissioned` is sent, and
/// the stop names the refusal. Keeping the last good set when a later version
/// is refused on a running room node is not built: the care node takes its
/// plan only by `Provision` (`CareReq` has no Commissioned arm).
#[test]
fn fc1_a_map_refused_whole_reaches_neither_the_room_node_nor_the_robot() {
    let cfg = replies_edited("fc1", |all| all.get_mut("apt-1").unwrap().care_places.as_mut().unwrap().version += 1);
    let (robot, sent) = (Arc::new(Mutex::new(RobotNode::default())), Arc::new(Mutex::new(Sent::default())));
    let c = commissioning();
    let setup = apartment::setup(0, &vigil_wing::layout::build(), &plan::tonight()[0], None, c.apartment_seed(0));
    let bus = Capture { local: LocalBus::default(), robot: robot.clone(), sent: sent.clone() };
    let stop = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| World::with_bus(&cfg, setup, Box::new(bus)))).map(|_| ()).expect_err("refused whole");
    let msg = stop.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(msg.contains("the care plan: the room node refuses the whole map: the care places name map") && msg.contains("not this reply's map"), "{msg}");
    let sent = sent.lock().unwrap();
    assert!(!sent.care.iter().any(|r| matches!(r, CareReq::Provision(_))), "a care plan was sent");
    assert!(!sent.robot.iter().any(|r| matches!(r.0, RobotReq::Commissioned(_))), "the robot was commissioned");
    eprintln!("FC-1 (the room node's half): {msg}");
}

// ---- T-FRAME -----------------------------------------------------------------------------

/// keep_out_frame.rs's keep-out across the bathroom threshold, in the apartment's own frame.
fn threshold() -> Vec<[f32; 2]> {
    vec![[4.13, 2.61], [4.87, 2.63], [4.85, 2.79], [4.12, 2.77]]
}

fn cells(g: &Grid) -> Vec<(usize, usize)> {
    (0..g.h).flat_map(|y| (0..g.w).map(move |x| (x, y))).filter(|&c| g.occupied(c)).collect()
}

/// T-FRAME, the World's end of the engineering review's frame test: a keep-out drawn
/// in the site frame, added to the committed reply as a confirmed KeepOut
/// zone (the cloud refuses keep-outs yet), takes the World's whole path (the
/// reply file, `from_reply`, the World's commissioning, `RobotReq::Commissioned`)
/// to the robot's navigator, whose keep-out cells are exactly a direct
/// rasterisation of the polygon on its planning grid, and whose planning grid
/// is the walls inflated plus those cells inflated: nothing else. For apt-1
/// (unturned) and apt-5 (a half turn).
#[test]
fn t_frame_a_site_frame_keep_out_lands_through_the_worlds_whole_path() {
    let cfg = replies_edited("keep-out", |all| {
        for index in [0usize, 4] {
            let pl = placement(index);
            let polygon: Vec<[f32; 2]> = threshold().iter().map(|p| pl.to_wing(*p)).collect();
            all.get_mut(&id(index)).unwrap().map.zones.push(ZoneView { id: "test-keep-out".into(), kind: "KeepOut".into(), label: "KeepOut".into(), polygon, confirmed: true });
        }
    });
    for index in [0usize, 4] {
        let (_world, robot, _) = captured(index, &cfg, placement(index));
        let robot = robot.lock().unwrap();
        let nav = robot.navigator().expect("a navigator");
        let keep_out: Vec<[f32; 2]> = threshold().iter().map(|p| placement(index).to_wing(*p)).collect();
        let grid = nav.map();
        let mut direct = grid.empty_like();
        direct.fill_polygon_touching(&keep_out);
        assert!(!cells(&direct).is_empty());
        assert_eq!(cells(nav.keep_out_cells().unwrap()), cells(&direct), "{}: the keep-out's cells", id(index));
        let r = vigil_world::nav_map::ROBOT_PLANNING_RADIUS_M;
        let (walls, lethal) = (grid.inflated(r), direct.inflated(nav.keep_out_inflation(r)));
        for (x, y) in (0..grid.h).flat_map(|y| (0..grid.w).map(move |x| (x, y))) {
            assert_eq!(!nav.free_at(grid.centre_of((x, y))), walls.occupied((x, y)) || lethal.occupied((x, y)), "{}: cell {x},{y}", id(index));
        }
        eprintln!("T-FRAME {}: {} keep-out cells, as rasterised directly", id(index), cells(&direct).len());
    }
}

// ---- T-R5 -----------------------------------------------------------------------------------

/// T-R5 (a): the back-maps undo their out-maps, to 1e-6 m and 1e-6 rad, in
/// apt-5's frame (a half turn far from the origin): a point, a pose, a path,
/// and a perception frame's walker position (its pixels untouched).
#[test]
fn t_r5_every_back_map_undoes_its_out_map() {
    let s = site(4);
    let p = [3.47f32, 0.64];
    assert!(dist(s.to_apartment(s.to_site(p)), p) <= 1e-6);
    let pose = vigil_nav::Pose2 { x: 0.3881, y: 1.25, yaw: 0.0 };
    let back = s.to_apartment_pose(s.to_site_pose(pose));
    assert!(dist([back.x, back.y], [pose.x, pose.y]) <= 1e-6 && turned(back.yaw, pose.yaw).abs() <= 1e-6, "{back:?}");
    let path = vec![[0.4f32, 1.2], [2.0, 2.0], [4.0, 2.0]];
    let out: Vec<[f32; 2]> = path.iter().map(|q| s.to_site(*q)).collect();
    assert!(s.to_apartment_path(&out).iter().zip(&path).all(|(a, b)| dist(*a, *b) <= 1e-6));
    let object = |at: [f32; 2]| PerceivedObject { bbox_px: [1.0, 2.0, 3.0, 4.0], area_px: 9, position: Some(at), position_error_m: Some(0.3) };
    let frame = PerceptionFrame {
        t: 1.0,
        people: vec![],
        walker: Some(object(s.to_site([1.85, 1.9]))),
        robot: Some(object(s.to_site([0.39, 1.25]))),
        resident_state: PersonState::LyingInBed,
        resident_confidence: 0.9,
        truth_state: None,
    };
    let back = s.to_apartment_perception(frame.clone());
    assert!(dist(back.walker.as_ref().unwrap().position.unwrap(), [1.85, 1.9]) <= 1e-6);
    assert_eq!(back.walker.as_ref().unwrap().bbox_px, frame.walker.as_ref().unwrap().bbox_px, "pixels as the node gave them");
}

/// Steps `world` for `seconds`, the resident lying in bed and, from
/// `fall_s`, on the floor where the showcase night's resident lay (the room
/// node's output scripted, `World::perceive_scripted`, when `render` is
/// false; the ceiling camera rendered and perceived when it is), a frame
/// recorded every recording period, as the wing does.
fn run(world: &mut World, c: &WingConfig, seconds: f32, fall_s: f32, render: bool) {
    let p = world.apartment().places;
    let mut breathing = BreathingState::new(14.0, 0.005);
    let every = |period: f32| (period / c.dt).round().max(1.0) as usize;
    let (n_cam, n_care, n_ctrl, n_frame) = (every(c.camera_dt), every(c.care_dt), every(c.control_dt), every(c.apt_frame_dt));
    for i in 0..((seconds / c.dt) as usize) {
        let t = i as f32 * c.dt;
        breathing.step(t as f64, c.dt as f64);
        let fallen = t >= fall_s;
        // On the floor where apt-1's resident lay on the showcase night (fall_response_detail.rs FELL_AT).
        let (pos, yaw, posture, support, state) = if fallen {
            ([3.613, 2.560], -1.212, Posture::OnFloor, 0.0, PersonState::LyingOnFloor)
        } else {
            (p.in_bed, std::f32::consts::PI, Posture::Lying, p.mattress_m, PersonState::LyingInBed)
        };
        let frame = PersonFrame {
            id: "resident".into(),
            role: Role::Resident,
            position: pos,
            yaw_rad: yaw,
            support_height_m: support,
            posture,
            truth_state: state,
            breath_m: breathing.chest_m(0.0) as f32,
            breath_abdomen_m: breathing.abdomen_m(0.0) as f32,
            body: None,
            lying_side: Default::default(),
            duvet: Default::default(),
        };
        let now = AptNow {
            people: vec![frame],
            resident: ResidentNow {
                inside: true,
                pos,
                yaw,
                state,
                aid: AidMove::Rest,
                walk_speed_m_s: 0.6,
                on_floor: fallen,
                torso: body_points::torso(pos, yaw, posture, support),
                breathing: &breathing,
            },
            doors: vec![vigil_wing::door::BathDoor::new().frame()],
        };
        if i % n_cam == 0 {
            if render {
                let scene = world.camera_scene(t, &now);
                let image = vigil_world::render_cameras(&[(&*world, &scene)]).pop().unwrap();
                world.camera_frame(t, &now, image);
            } else {
                let (w, _) = world.walker();
                world.perceive_scripted(t, state, pos, w, 0.334, (w[0] - pos[0]).hypot(w[1] - pos[1]));
            }
        }
        if i % n_care == 0 {
            world.step_care(t);
        }
        if i % n_ctrl == 0 {
            world.step_mission(i as u64, &now);
        }
        world.step_physics(i as u64, &now);
        if i % n_frame == 0 {
            world.record_frame(i as u64, &now);
        }
    }
}

fn meta(i: usize) -> RecordingMeta {
    RecordingMeta {
        contract_version: CONTRACT_VERSION,
        id: format!("t-r5-{}", id(i)),
        title: "T-R5".into(),
        description: "T-R5".into(),
        start_clock_s: 7200.0,
        calendar: None,
        duration_s: 0.0,
        frame_rate_hz: 10.0,
        generator: "site_frame.rs".into(),
        physics_notes: Vec::new(),
        apartment: None,
    }
}

/// The bedroom of `layout` holds `p`.
fn in_bedroom(layout: &Layout, p: [f32; 2]) -> bool {
    let bedroom = layout.rooms.iter().find(|r| r.kind == RoomKind::Bedroom).expect("a bedroom");
    vigil_nav::geom::polygon_distance(&bedroom.polygon, p) == 0.0
}

/// T-R5 (b), the camera's half: apt-5's World (a half turn) with its ceiling
/// camera rendered and perceived for 2 s, the resident in bed: every recorded
/// perception frame is the node's answer mapped back, bit for bit (the truth
/// the World adds apart), and the perceived in-bed resident lies in the
/// apartment's bedroom.
#[test]
fn t_r5_recorded_perception_is_the_nodes_answer_mapped_back() {
    let c = commissioning();
    let (mut world, _, sent) = captured(4, &c.world(), placement(4));
    run(&mut world, &c, 2.0, f32::INFINITY, true);
    let layout = world.apartment().layout.clone();
    let s = *world.site_frame();
    let (_, perception, _) = world.finish(meta(4));
    let answered: Vec<PerceptionFrame> = sent
        .lock()
        .unwrap()
        .ceiling_reps
        .iter()
        .filter_map(|r| if let CeilingRep::Camera(Ok(out)) = r { Some(out.frame.clone()) } else { None })
        .collect();
    assert!(!perception.frames.is_empty() && perception.frames.len() == answered.len(), "{} recorded, {} answered", perception.frames.len(), answered.len());
    for (recorded, node) in perception.frames.iter().zip(&answered) {
        assert_eq!(recorded, &PerceptionFrame { truth_state: recorded.truth_state, ..s.to_apartment_perception(node.clone()) });
    }
    let seen: Vec<[f32; 2]> = perception.frames.iter().flat_map(|f| f.people.iter().filter(|p| p.role == Role::Resident).filter_map(|p| p.position)).collect();
    assert!(!seen.is_empty() && seen.iter().all(|p| in_bedroom(&layout, *p)), "the in-bed resident perceived outside the bedroom: {seen:?}");
}

/// The tie between the simulator's tools and the room node (N-55): apt-5's
/// World (turned by π) for 2 s, its room node set up in the site frame with
/// its room frame (`SiteFrame::room_frame`), against a perceiver set up as
/// vigil_reperceive and vigil_perception_trace set theirs up, in the
/// apartment's own frame with the identity, fed the same camera frames. The
/// apartment-frame setup is the node's taken back by the inverse of the
/// World's placement (computed here, apart from the product's `RoomFrame`).
/// The two perceive the same: the node's frames mapped back (R5) and the
/// tool's agree in everything, every number within 1e-5 (the truth beside
/// the recorded frames left out).
#[test]
fn the_tools_path_and_the_room_nodes_path_perceive_the_same() {
    let c = commissioning();
    let (mut world, _, sent) = captured(4, &c.world(), placement(4));
    run(&mut world, &c, 2.0, f32::INFINITY, true);
    let s = *world.site_frame();
    let (_, recorded, _) = world.finish(meta(4));
    let sent = sent.lock().unwrap();
    let setup = sent.ceiling.iter().find_map(|r| if let CeilingReq::PerceptionConfigure(p) = r { Some(p.clone()) } else { None }).expect("a perception setup");
    assert_eq!(setup.room_frame, s.room_frame(), "the node's room frame is the World's placement");
    // The inverse of the placement: apartment = R(-yaw) · (site - origin).
    let RoomFrameMsg { origin: o, yaw_rad } = setup.room_frame;
    let snap = |v: f64| if v.abs() < 1e-12 { 0.0 } else if (v.abs() - 1.0).abs() < 1e-12 { v.signum() } else { v };
    let (sn, cs) = (snap(yaw_rad.sin()), snap(yaw_rad.cos()));
    assert_eq!((sn, cs), (0.0, -1.0), "apt-5 is turned by π");
    let back = |x: f64, y: f64| [cs * (x - o[0]) + sn * (y - o[1]), -sn * (x - o[0]) + cs * (y - o[1])];
    let back32 = |q: [f32; 2]| {
        let r = back(q[0] as f64, q[1] as f64);
        [r[0] as f32, r[1] as f32]
    };
    let turn = |v: [f64; 3]| [cs * v[0] + sn * v[1], -sn * v[0] + cs * v[1], v[2]];
    let k = setup.calibration;
    let at = back(k.position[0], k.position[1]);
    let calibration = CalibrationMsg { position: [at[0], at[1], k.position[2]], axis: turn(k.axis), right: turn(k.right), down: turn(k.down), ..k };
    let r = setup.room.clone();
    let room = RoomContextMsg {
        bathroom_door: r.bathroom_door.iter().map(|q| back32(*q)).collect(),
        standing_at_bed: back32(r.standing_at_bed),
        occluders: r.occluders.iter().map(|b| { let q = back32([b[0], b[1]]); [q[0], q[1], b[2], b[3], b[4], (b[5] as f64 - yaw_rad) as f32] }).collect(),
        aid_place_bounds: r
            .aid_place_bounds
            .iter()
            .map(|b| { let (q, d) = (back32([b[0], b[1]]), turn([b[3] as f64, b[4] as f64, 0.0])); [q[0], q[1], b[2], d[0] as f32, d[1] as f32] })
            .collect(),
        ..r
    };
    let mut tool = vigil_perception::Perceiver::load(std::path::Path::new(&setup.model_path), calibration.into(), room.into()).unwrap();
    tool.set_exits(setup.exits.iter().map(|q| back32(*q)).collect());
    tool.set_room_frame(vigil_perception::RoomFrame::IDENTITY);
    assert!(!sent.camera.is_empty() && sent.camera.len() == recorded.frames.len(), "{} camera frames, {} recorded", sent.camera.len(), recorded.frames.len());
    fn same(a: &serde_json::Value, b: &serde_json::Value, at: &str) -> Result<(), String> {
        use serde_json::Value as V;
        match (a, b) {
            (V::Number(x), V::Number(y)) => {
                let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
                if (x - y).abs() <= 1e-5 { Ok(()) } else { Err(format!("{at}: {x} vs {y}")) }
            }
            (V::Array(x), V::Array(y)) if x.len() == y.len() => x.iter().zip(y).enumerate().try_for_each(|(k, (p, q))| same(p, q, &format!("{at}[{k}]"))),
            (V::Object(x), V::Object(y)) => {
                let keys: std::collections::BTreeSet<&String> = x.keys().chain(y.keys()).filter(|k| k.as_str() != "truthState").collect();
                keys.into_iter().try_for_each(|k| same(x.get(k).unwrap_or(&V::Null), y.get(k).unwrap_or(&V::Null), &format!("{at}.{k}")))
            }
            _ if a == b => Ok(()),
            _ => Err(format!("{at}: {a} vs {b}")),
        }
    }
    for ((t, pixels), node) in sent.camera.iter().zip(&recorded.frames) {
        let (mine, _) = tool.perceive_timed(&vigil_perception::IrFrame { t: *t, pixels }).unwrap();
        same(&serde_json::to_value(node).unwrap(), &serde_json::to_value(&mine).unwrap(), &format!("t {t}")).unwrap_or_else(|e| panic!("the tool's path and the room node's differ at {e}"));
    }
    eprintln!("tie: {} camera frames of apt-5, the tool's path and the room node's the same within 1e-5", sent.camera.len());
}

/// T-R5 (b), the robot's half: apt-5's World with its room node's output
/// scripted, the resident falling at 1 s, the run 30 s long: the robot
/// responds; every recorded frame's non-empty robot path is the path of one
/// of the robot's tick answers mapped back, bit for bit; the docked robot's
/// first path starts in the bedroom; and its localisation is scored in the
/// apartment's frame (an estimate left in the site frame would be some 12 to
/// 19 m off the truth).
#[test]
fn t_r5_the_robots_recorded_path_and_localisation_are_mapped_back() {
    let c = WingConfig { detail: vigil_world::Detail::Full, ..commissioning() };
    let (mut world, _, sent) = captured(4, &c.world(), placement(4));
    run(&mut world, &c, 30.0, 1.0, false);
    let s = *world.site_frame();
    let layout = world.apartment().layout.clone();
    let paths: Vec<Vec<[f32; 2]>> = sent.lock().unwrap().ticks.iter().map(|t| t.path.clone()).collect();
    let start = paths.iter().find(|p| !p.is_empty()).expect("the robot responds to the fall")[0];
    assert!(in_bedroom(&layout, s.to_apartment(start)), "the path starts at {:?} in the apartment", s.to_apartment(start));
    let recorded: Vec<Vec<[f32; 2]>> = world.frames().iter().map(|f| f.robot.path.clone()).collect();
    let mapped: Vec<Vec<[f32; 2]>> = paths.iter().map(|p| s.to_apartment_path(p)).collect();
    assert!(recorded.iter().filter(|p| !p.is_empty()).all(|p| mapped.contains(p)), "a recorded path is no answer mapped back");
    let loc = world.localisation();
    eprintln!("T-R5 apt-5 localisation: rmse {:.4} m, max {:.4} m over {} steps", loc.rmse_m, loc.max_m, loc.steps);
    assert!(loc.max_m < 0.25, "scored on the back-mapped estimate: {:.3} m", loc.max_m);
}

// ---- the placement from the confirmed floor plan -----------------------------------

/// `placement_from_reply` takes each apartment's placement from its own
/// layout and its confirmed floor plan alone (never the wing's placement),
/// and it is the wing's R1 placement, the turned east row included. The
/// wing's placement is this test's oracle only, never the function's source.
#[test]
fn every_apartments_placement_comes_from_its_confirmed_floor_plan() {
    let replies = replies();
    for i in 0..plan::tonight().len() {
        let apt = apartment_of(i);
        let got = vigil_world::site_frame::placement_from_reply(&apt.layout, &id(i), &replies[&id(i)]).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(got, placement(i), "{}: the placement from the confirmed floor plan", id(i));
    }
}

/// A confirmed floor plan that no quarter turn fits, and one that several
/// fit, are refused, naming the apartment: the placement is never guessed.
#[test]
fn a_placement_that_no_turn_or_several_turns_fit_is_refused() {
    use vigil_world::site_frame::placement_from_reply;
    let replies = replies();
    let apt = apartment_of(0);
    // None: one wall of apt-1's confirmed plan moved by 1 cm.
    let mut moved = replies["apt-1"].clone();
    let mut plan: Layout = serde_json::from_str(&moved.document).unwrap();
    plan.walls[0].a[0] += 0.01;
    moved.document = serde_json::to_string(&plan).unwrap();
    let e = placement_from_reply(&apt.layout, "apt-1", &moved).unwrap_err();
    assert!(e.contains("apt-1") && e.contains("no quarter turn"), "{e}");
    // Several: a layout of one point, and its plan that point moved: all four turns fit.
    let room = Room { polygon: vec![[0.0, 0.0]], ..apt.layout.rooms[0].clone() };
    let dot = Layout { rooms: vec![room], walls: Vec::new(), openings: Vec::new(), furniture: Vec::new(), zones: Vec::new(), ..apt.layout.clone() };
    let placed = SiteFrame::new(Placement { origin: [5.0, 3.0], yaw: 0.0 }).unwrap().to_site_layout(&dot, "apt-1");
    let mut several = replies["apt-1"].clone();
    several.document = serde_json::to_string(&placed).unwrap();
    let e = placement_from_reply(&dot, "apt-1", &several).unwrap_err();
    assert!(e.contains("apt-1") && e.contains("4 quarter turns"), "{e}");
}
