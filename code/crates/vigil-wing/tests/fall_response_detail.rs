//! What a run keeps must not change what happens in it, in the real World
//! and apartment: apt-1's installation of the scored night (vigil-wing
//! `apartment::setup`, `plan::tonight`), the resident lying in bed and then
//! on the floor, the robot docked, responding to the fall.
//!
//! The room node's camera output is scripted (`World::perceive_scripted`):
//! the resident's state and position, and the walker where the room node
//! puts it, off the true walker by the bound it states there (the parking
//! place's, perception/walker_place_bounds.json, along the measured mean). No
//! ceiling camera frame is rendered, so the test is fast. Everything else
//! runs as in a night: the care rules raise the alarm, the robot node
//! responds on its own localisation, LiDAR and D435, and the safety
//! controller runs.
//!
//! (Until the 2026-11-15 descope of walker delivery this file also ran the
//! robot's walking-aid errand: docs/results/walker_delivery_descoped.md.)

use std::time::Duration;
use vigil_contract::{BreathingSample, CareEvent, EpisodeUpdate, PersonFrame, Posture, RobotLeg, RobotMode};
use vigil_core::care::EventKind;
use vigil_core::state::{PersonState, Role};
use vigil_wing::{apartment, layout, plan, sim::WingConfig};
use vigil_world::apartment::Places;
use vigil_world::breathing::BreathingState;
use vigil_world::resident::body_points;
use vigil_world::robot_sensors::DepthVerdictScore;
use vigil_world::world::Detail;
use vigil_world::{AidMove, AptNow, ResidentNow, World};

/// When the resident is on the floor, s.
const FALLS_AT_S: f32 = 1.0;
/// Where apt-1's resident lay on the floor on the showcase night (its
/// recording at 169.0 s): position and yaw [D: a floor spot the robot reaches
/// from its dock].
const FELL_AT: ([f32; 2], f32) = ([3.613, 2.560], -1.212);
/// How long the detail-level runs last, s [D]: a fall response reaches its
/// breathing check about 48 s after its dispatch (216.95 − 169.1 s on the
/// showcase night).
const FALL_RUN_S: f32 = 60.0;

/// The resident's scripted truth at one moment.
#[derive(Clone, Copy)]
struct Body {
    pos: [f32; 2],
    yaw: f32,
    posture: Posture,
    state: PersonState,
    support_m: f32,
    on_floor: bool,
}

/// Lying in bed, then on the floor where apt-1's resident fell on the showcase night.
fn falls(p: &Places, t: f32) -> Body {
    if t < FALLS_AT_S {
        return Body { pos: p.in_bed, yaw: 0.0, posture: Posture::Lying, state: PersonState::LyingInBed, support_m: p.mattress_m, on_floor: false };
    }
    let (pos, yaw) = FELL_AT;
    Body { pos, yaw, posture: Posture::OnFloor, state: PersonState::LyingOnFloor, support_m: 0.0, on_floor: true }
}

/// The room node's walker estimate at the parking place, off the truth by
/// the bound it states there (perception/walker_place_bounds.json), and that
/// bound: along the place's correction, the error the estimate would keep if
/// the commissioning calibration had drifted.
fn off_by_stated_bound() -> ([f32; 2], f32) {
    let table = vigil_world::place_bounds::PlaceBounds::load(&vigil_world::place_bounds::PlaceBounds::path()).expect("the place bounds table");
    let parking = vigil_world::place_bounds::aid_places(&vigil_world::apartment::build().places)[0];
    let place = table.places.iter().find(|p| p.at == Some(parking)).expect("the parking place's bound");
    let c = place.correction_m.expect("the parking place's correction");
    let n = c[0].hypot(c[1]);
    let b = place.bound_m;
    ([b * c[0] / n, b * c[1] / n], b)
}

/// Run apt-1's World at `detail` for `limit_s`, the resident following
/// `body`, the room node's walker estimate `offset` from the true walker with
/// its stated `bound`. At full detail a frame is recorded every recording
/// period, as the wing does; at log detail none (vigil-wing sim.rs). `each`
/// sees the World after every tick.
fn run(detail: Detail, body: fn(&Places, f32) -> Body, (offset, bound): ([f32; 2], f32), limit_s: f32, mut each: impl FnMut(&World)) -> World {
    let c = WingConfig { detail, ..WingConfig::default() };
    let wing = layout::build();
    let plans = plan::tonight();
    let setup = apartment::setup(0, &wing, &plans[0], None, c.apartment_seed(0));
    let mut world = World::new(&c.world(), setup);
    let p = world.apartment().places;
    let mut breathing = BreathingState::new(14.0, 0.005);
    let every = |period: f32| (period / c.dt).round().max(1.0) as usize;
    let (n_cam, n_care, n_ctrl, n_frame) = (every(c.camera_dt), every(c.care_dt), every(c.control_dt), every(c.apt_frame_dt));
    for i in 0..((limit_s / c.dt) as usize) {
        let t = i as f32 * c.dt;
        // The resident breathes on (the wing steps each resident's breathing the same way).
        breathing.step(t as f64, c.dt as f64);
        let b = body(&p, t);
        let frame = PersonFrame {
            id: "resident-1".into(),
            role: Role::Resident,
            position: b.pos,
            yaw_rad: b.yaw,
            support_height_m: b.support_m,
            posture: b.posture,
            truth_state: b.state,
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
                pos: b.pos,
                yaw: b.yaw,
                state: b.state,
                // Nobody touches the walking aid here.
                aid: AidMove::Rest,
                walk_speed_m_s: plans[0].profile.walk_speed_m_s,
                on_floor: b.on_floor,
                torso: body_points::torso(b.pos, b.yaw, b.posture, b.support_m),
                breathing: &breathing,
            },
            // The bathroom door as a night starts, open (nobody uses it here).
            doors: vec![vigil_wing::door::BathDoor::new().frame()],
        };
        if i % n_cam == 0 {
            let (w, _) = world.walker();
            let aid_m = (w[0] - b.pos[0]).hypot(w[1] - b.pos[1]);
            world.perceive_scripted(t, b.state, b.pos, [w[0] + offset[0], w[1] + offset[1]], bound, aid_m);
        }
        if i % n_care == 0 {
            world.step_care(t);
        }
        if i % n_ctrl == 0 {
            world.step_mission(i as u64, &now);
        }
        world.step_physics(i as u64, &now);
        if detail == Detail::Full && i % n_frame == 0 {
            world.record_frame(i as u64, &now);
        }
        each(&world);
    }
    // Where the wall time went (the World's own accounting), for keeping this test fast.
    let cost = world.cost();
    eprintln!("cost: {:?}", cost.parts().iter().map(|(n, d)| format!("{n} {:.1} s", d.as_secs_f64())).collect::<Vec<_>>());
    world
}

/// Everything a run produced that the product, the care home or the night's
/// scoring sees, and the true poses of the robot and the walker after every tick.
#[derive(Debug, PartialEq)]
struct Outputs {
    events: Vec<CareEvent>,
    modes: Vec<(f32, RobotMode, String)>,
    legs: Vec<RobotLeg>,
    depth_verdicts: Vec<DepthVerdictScore>,
    breathing: Vec<BreathingSample>,
    episodes: Vec<EpisodeUpdate>,
    path: Vec<([f32; 3], [f32; 3])>,
}

/// A run's outputs, and the time its D435 frames took to render.
fn outputs(detail: Detail, limit_s: f32) -> (Outputs, Duration) {
    let mut path = Vec::new();
    let world = run(detail, falls, off_by_stated_bound(), limit_s, |w| {
        let (r, (a, a_yaw)) = (w.robot_pose(), w.walker());
        path.push(([r.x, r.y, r.yaw], [a[0], a[1], a_yaw]));
    });
    let out = Outputs {
        events: world.events().to_vec(),
        modes: world.robot_modes().to_vec(),
        legs: world.robot_legs().to_vec(),
        depth_verdicts: world.depth_verdicts().to_vec(),
        breathing: world.breathing().to_vec(),
        episodes: world.episode_updates(),
        path,
    };
    (out, world.cost().depth_render)
}

/// What a run keeps must not change what happens in it: the detail level
/// decides only what is saved. A fall response at full detail (a frame
/// recorded every 0.1 s, as the wing's windows) and at log detail (none, as
/// routine nights) gives the same events, robot modes, errand legs, depth
/// verdicts, breathing estimates and episode updates, and the same true
/// robot and walker poses at every tick, compared field by field. Both
/// render the D435 while the robot is out of its dock. Before #83b, log
/// detail rendered none: the fall response never paused to look and gave no
/// depth verdict.
#[test]
fn a_fall_response_at_log_detail_does_what_it_does_at_full_detail() {
    let (full, full_d435) = outputs(Detail::Full, FALL_RUN_S);
    let (log, log_d435) = outputs(Detail::Log, FALL_RUN_S);
    eprintln!("D435 render {:.3} s at full detail, {:.3} s at log detail", full_d435.as_secs_f64(), log_d435.as_secs_f64());
    assert!(full_d435 > Duration::ZERO && log_d435 > Duration::ZERO, "the D435 renders at both detail levels");
    assert_eq!(log.events, full.events, "events");
    assert_eq!(log.modes, full.modes, "robot modes");
    assert_eq!(log.legs, full.legs, "errand legs");
    assert_eq!(log.depth_verdicts, full.depth_verdicts, "depth verdicts");
    assert_eq!(log.breathing, full.breathing, "breathing estimates");
    assert_eq!(log.episodes, full.episodes, "episode updates");
    assert_eq!(log.path.len(), full.path.len(), "ticks");
    if let Some(i) = (0..full.path.len()).find(|&i| log.path[i] != full.path[i]) {
        panic!("tick {i}: robot and walker {:?} at log detail, {:?} at full detail", log.path[i], full.path[i]);
    }
    assert_eq!(log, full);
    // The run did what it is here for.
    assert!(
        !full.depth_verdicts.is_empty() && full.events.iter().any(|e| e.kind == EventKind::RobotDepthCheck),
        "no depth verdict in {FALL_RUN_S} s"
    );
}

/// Apartment `number`'s ceiling camera node, as World::new builds it.
fn ceiling_camera(number: u32) -> vigil_optics::camera::Fisheye {
    let apt = vigil_world::apartment::build();
    let mount = vigil_world::radar_link::commissioned_ceiling_radar(&apt.layout).expect("a bed");
    let sensors = vigil_world::world::apartment_sensors(number, &mount);
    let camera = vigil_world::camera_node::CeilingCamera::new(&apt.layout, &vigil_world::devices::robot_spec(), &sensors, 1, vigil_world::camera_node::Variation::default())
        .unwrap_or_else(|e| panic!("ceiling camera: {e}"));
    *camera.fisheye()
}

/// How far inside the camera node's image the robot standing at `at` lies,
/// px: the least distance from an edge of its outline (vigil-robot
/// `robot_extent`, its rim every 15° at five heights), by the camera node's
/// own fisheye; negative outside, and -infinity behind the lens.
fn image_margin(cam: &vigil_optics::camera::Fisheye, at: [f32; 2]) -> f64 {
    let (r, h) = vigil_robot::mission::robot_extent();
    let (w, hh) = (cam.width as f64, cam.height as f64);
    (0..24)
        .flat_map(|k| (0..=4).map(move |j| (k, j)))
        .map(|(k, j)| {
            let a = k as f64 * std::f64::consts::TAU / 24.0;
            let p = vigil_optics::geometry::V3::new(at[0] as f64 + r * a.cos(), at[1] as f64 + r * a.sin(), h * j as f64 / 4.0);
            cam.project(p - cam.position).map_or(f64::NEG_INFINITY, |(u, v)| u.min(w - u).min(v).min(hh - v))
        })
        .fold(f64::INFINITY, f64::min)
}

/// Why the mission takes or passes over the provisioned wait point `wait`, a
/// diagnostic, printed only: its two checks as the mission makes them
/// (vigil-robot mission.rs `clear_places`): clear of where the resident
/// stands up and of every route by the robot's shell plus `ROUTE_CLEARANCE_M`
/// plus the goal tolerance `tol` (`clear_of_routes_by`), and seen whole by the
/// room camera at it and `tol` round it, all 9 points free in the room view
/// `view` (`seen_whole`); each with its measured value and its threshold.
fn wait_point_checks(id: &str, wait: [f32; 2], m: &vigil_robot::MissionManager, view: &vigil_nav::Grid, tol: f32) {
    let d = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let seg = |p: [f32; 2], a: [f32; 2], b: [f32; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
        d(p, [a[0] + t * dx, a[1] + t * dy])
    };
    let need = vigil_robot::separation::SHELL_RADIUS_M + vigil_robot::mission::ROUTE_CLEARANCE_M + tol;
    let to_stand = d(wait, m.places().stand_up);
    let (to_route, route) = m
        .routes()
        .iter()
        .enumerate()
        .flat_map(|(k, r)| r.windows(2).map(move |s| (seg(wait, s[0], s[1]), k)))
        .fold((f32::INFINITY, usize::MAX), |a, b| if b.0 < a.0 { b } else { a });
    let seen = (0..=8)
        .filter(|&k| {
            let (r, a) = if k == 0 { (0.0, 0.0) } else { (tol, k as f32 * std::f32::consts::FRAC_PI_4) };
            view.free_at([wait[0] + r * a.cos(), wait[1] + r * a.sin()])
        })
        .count();
    let verdict = |ok: bool| if ok { "passes" } else { "REFUSES" };
    eprintln!(
        "{id}: the provisioned wait point {wait:?}: clear_of_routes_by needs {need:.3} m, has {to_stand:.3} m to the stand-up point and {to_route:.3} m to route {route} of {}: {}; seen_whole needs 9 of 9 points free in the room view, has {seen}: {}; the first waiting place {:?}",
        m.routes().len(),
        verdict(to_stand >= need && to_route >= need),
        verdict(seen == 9),
        m.waiting_places().first()
    );
}

/// Every apartment's waiting place, as its robot node chooses it from what
/// it is commissioned with (`Setup` with the room view, then `Commissioned`
/// from the apartment's reply, both as its World sends them, in its site
/// frame), lies where the apartment's ceiling camera node sees the robot
/// whole: its outline, taken back to the apartment's frame, projects inside
/// the camera node's own image, at least `ROOM_VIEW_MARGIN_PX` from every
/// edge, by the camera node's fisheye (not the calibration the room view was
/// built from), from where it stands and wherever it may stop on arriving
/// (the navigator's goal tolerance round it); and it is clear of the
/// resident's routes. The eight apartments share the standard layout and
/// camera mount, so they are expected to choose the same place in their own
/// frames (printed, not asserted); each is checked with its own sensors. The
/// place #79's night 79b waited at, (3.47, 0.64), is not seen whole: the
/// regression case. (Moved here from
/// tests/aid_fetch.rs, which the walker errand's descope removes; it builds
/// no World.)
#[test]
fn every_apartment_s_waiting_place_is_seen_whole_by_its_ceiling_camera() {
    use vigil_nodes::msg::{CommissionState, CommissionedMsg, RobotRep, RobotReq};
    use vigil_nodes::node::Node;
    use vigil_robot::mission::{clear_of_routes, ROOM_VIEW_MARGIN_PX};
    let (wing, plans, c) = (layout::build(), plan::tonight(), WingConfig::default());
    let tol = vigil_nav::PursuitConfig::default().goal_tolerance_m;
    for (slot, night) in plans.iter().enumerate() {
        let setup = apartment::setup(slot, &wing, night, None, c.apartment_seed(slot));
        let apt = vigil_world::apartment::build_for(night.profile.uses_walking_aid);
        let site = vigil_world::site_frame::SiteFrame::new(setup.site_from_apartment).unwrap();
        // The mission World::new sets up: a robot node given its Setup (`world::robot_setup`), then its reply.
        let mut node = vigil_nodes::robot::RobotNode::default();
        assert_eq!(node.handle(RobotReq::Setup(vigil_world::world::robot_setup(&apt, &site))), RobotRep::Configured);
        let reply = vigil_world::world::commissioning_reply(&c.world(), &setup.id);
        let applied = node.handle(RobotReq::Commissioned(CommissionedMsg::from_reply(&reply)));
        assert!(matches!(applied, RobotRep::Commissioned(CommissionState::Applied { .. })), "{}: {applied:?}", setup.id);
        let m = node.mission().unwrap();
        wait_point_checks(&setup.id, site.to_site(apt.places.robot_wait), m, &site.to_site_grid(&vigil_world::world::robot_room_view(&apt)), tol);
        let in_site = *m.waiting_places().first().unwrap_or_else(|| panic!("{}: no waiting place", setup.id));
        let at = site.to_apartment(in_site);
        let cam = ceiling_camera(setup.number);
        let margin = (0..=8)
            .map(|k| if k == 0 { at } else { let a = k as f32 * std::f32::consts::FRAC_PI_4; [at[0] + tol * a.cos(), at[1] + tol * a.sin()] })
            .map(|p| image_margin(&cam, p))
            .fold(f64::INFINITY, f64::min);
        eprintln!("{}: waits at ({:.2}, {:.2}) in its frame, {margin:.1} px inside the image", setup.id, at[0], at[1]);
        assert!(margin >= ROOM_VIEW_MARGIN_PX, "{}: the waiting place ({:.2}, {:.2}) is {margin:.1} px inside the image", setup.id, at[0], at[1]);
        assert!(clear_of_routes(in_site, m.places(), m.routes()), "{}: the waiting place is on a route", setup.id);
    }
    let night_79b = image_margin(&ceiling_camera(1), [3.47, 0.64]);
    eprintln!("night 79b's waiting place (3.47, 0.64): {night_79b:.1} px inside the image");
    assert!(night_79b < ROOM_VIEW_MARGIN_PX, "night 79b's waiting place is {night_79b:.1} px inside the image");
}
