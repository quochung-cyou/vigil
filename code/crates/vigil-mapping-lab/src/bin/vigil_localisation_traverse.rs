//! The robot's localisation driven through every apartment (D-22 coverage):
//! a test run, outside the showcase story.
//!
//! For each of the wing's apartments, with that apartment's own seeds as
//! vigil-wing gives them (`WingConfig::apartment_seed`), the robot drives a
//! scripted traverse dock → bedroom → bathroom door → living room → dock.
//! The product's robot node (vigil-nodes, in process) is fed exactly as an
//! apartment's World feeds it: set up and commissioned from the apartment's
//! device map reply in its site frame (`Setup`, `Commissioned`, ledger N-32;
//! the placement is the wing's, `vigil_wing::layout::placement`, given
//! explicitly), wheel-encoder odometry every physics step
//! (vigil_world::localisation::LocalisationLink, slip and scale errors from
//! vigil_sim::wheels; the estimate scored back in the apartment's frame) and
//! a 10 Hz LiDAR scan cast from the true body pose
//! (vigil_world::robot_sensors::moving_scan on the apartment's LidarScene).
//! The body follows the planned route on its true pose: the route is the
//! test's script, planned in the apartment's own frame, and the node under
//! test only ever sees odometry and scans. Every apartment World is the
//! standard apartment in its own frame (the wing only rotates the east row);
//! the robot node runs in the site frame, so the runs differ in their seeds
//! and in where their site frame puts the apartment.
//!
//! Usage:
//!   vigil_localisation_traverse [--out FILE.json]
//!
//! Prints one line per apartment; exit 1 if any robot drifted past 0.25 m
//! (the report's "lost" line) or did not finish the route.

use serde::Serialize;
use std::process::ExitCode;
use vigil_contract::ObjectFrame;
use vigil_nav::{plan, smooth, Grid, Pose2, Pursuit, PursuitConfig, VelocityCommand};
use vigil_nodes::bus::{LocalBus, ProductBus};
use vigil_nodes::msg::{CommissionState, CommissionedMsg, RobotRep, RobotReq};
use vigil_sim::lidar::LidarSim;
use vigil_world::lidar_scene::LidarScene;
use vigil_world::localisation::LocalisationLink;
use vigil_world::nav_map::ROBOT_PLANNING_RADIUS_M;
use vigil_world::robot_body::{BodyLimits, RobotBody};
use vigil_world::robot_sensors::{moving_scan, SensorTicks};
use vigil_world::site_frame::SiteFrame;
use vigil_world::world::WorldConfig;

/// A robot this far off its true pose is lost [D: the localisation report's line].
const LOST_M: f64 = 0.25;
/// Time allowed per leg of the route, s [D: well over the longest leg at walking pace].
const LEG_BUDGET_S: f32 = 180.0;

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

/// The free cell of `g` nearest to `p` (a place can sit inside the inflated margin).
fn nearest_free(g: &Grid, p: [f32; 2]) -> Option<[f32; 2]> {
    let (cx, cy) = g.cell_of(p)?;
    for r in 0..40i64 {
        let mut best: Option<([f32; 2], f32)> = None;
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs().max(dy.abs()) != r {
                    continue;
                }
                let (x, y) = (cx as i64 + dx, cy as i64 + dy);
                if x < 0 || y < 0 || x as usize >= g.w || y as usize >= g.h || g.occupied((x as usize, y as usize)) {
                    continue;
                }
                let c = g.centre_of((x as usize, y as usize));
                let d = (c[0] - p[0]).hypot(c[1] - p[1]);
                if best.is_none_or(|b| d < b.1) {
                    best = Some((c, d));
                }
            }
        }
        if let Some((c, _)) = best {
            return Some(c);
        }
    }
    None
}

fn centroid(poly: &[[f32; 2]]) -> [f32; 2] {
    let n = poly.len().max(1) as f32;
    let s = poly.iter().fold([0.0, 0.0], |s, p| [s[0] + p[0], s[1] + p[1]]);
    [s[0] / n, s[1] / n]
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Leg {
    to: String,
    goal: [f32; 2],
    reached: bool,
    duration_s: f32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ApartmentRun {
    apartment: usize,
    seed: u64,
    legs: Vec<Leg>,
    distance_m: f64,
    steps: usize,
    moving_steps: usize,
    rmse_m: f64,
    moving_rmse_m: f64,
    max_m: f64,
    heading_rmse_deg: f64,
    scans_matched: u32,
    scans_odometry_only: u32,
    relocalisations: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    format: &'static str,
    command: String,
    commit: String,
    inputs: Vec<[String; 2]>,
    tag: &'static str,
    route: &'static str,
    apartments: Vec<ApartmentRun>,
}

fn run(slot: usize, seed: u64, dt: f32) -> Result<ApartmentRun, String> {
    // The apartment as its World builds it for its resident (the entry door's closer is theirs).
    let apt = vigil_world::apartment::build_for(vigil_wing::plan::tonight()[slot].profile.uses_walking_aid);
    let p = apt.places;
    let id = format!("apt-{}", slot + 1);
    // The apartment's site frame (its placement in the wing) and its reply,
    // held to each other as a World holds them (R1).
    let site = SiteFrame::new(vigil_wing::layout::placement(slot))?;
    let reply = vigil_world::world::commissioning_reply(&WorldConfig::default(), &id);
    vigil_world::world::check_floor_plan(&site, &apt.layout, &id, &reply).map_err(|e| format!("{id}: {e}"))?;
    let mut bus = LocalBus::default();
    // The robot set up as World::new sets it up (`world::robot_setup`, the one Setup wiring).
    match bus.robot(RobotReq::Setup(vigil_world::world::robot_setup(&apt, &site))).map_err(|e| e.to_string())?.rep {
        RobotRep::Configured => {}
        other => return Err(format!("robot setup: {other:?}")),
    }
    match bus.robot(RobotReq::Commissioned(CommissionedMsg::from_reply(&reply))).map_err(|e| e.to_string())?.rep {
        RobotRep::Commissioned(CommissionState::Applied { .. }) => {}
        other => return Err(format!("{id}: robot commissioned: {other:?}")),
    }
    // The walking aid parked where the apartment starts it (by the bed).
    let walker = apt.layout.furniture.iter().find(|f| f.kind == vigil_contract::FurnitureKind::Walker);
    let objects: Vec<ObjectFrame> =
        walker.map(|w| ObjectFrame { id: w.id.clone(), position: p.aid_bedside, yaw_rad: w.yaw_rad, moved_by: None }).into_iter().collect();
    let obstacles = LidarScene::new(&apt.layout).obstacles(&[], &objects);
    let mut link = LocalisationLink::new(seed + 11);
    let mut lidar = LidarSim::new(seed + 2);
    let mut body = RobotBody::new(p.robot_dock, BodyLimits::default());
    let planning = apt.map.inflated(ROBOT_PLANNING_RADIUS_M);
    let bath = apt
        .layout
        .zones
        .iter()
        .find(|z| z.kind == vigil_contract::ZoneKind::BathroomDoor)
        .map(|z| centroid(&z.polygon))
        .ok_or("no bathroom door zone")?;
    let route = [("bedroom", p.standing_at_bed), ("bathroom door", bath), ("living room", p.robot_wait), ("dock", [p.robot_dock.x, p.robot_dock.y])];
    let mut legs = Vec::new();
    // The World's clock: a tick count, its time `tick as f32 * dt`, and the
    // LiDAR scans due on the count (vigil_world::robot_sensors::SensorTicks).
    let sensors = SensorTicks::new(dt, WorldConfig::default().frame_dt)?;
    let (mut tick, mut t) = (0u64, 0.0f32);
    let mut last_scan: Option<Pose2> = None;
    let mut distance = 0.0f64;
    for (name, place) in route {
        let goal = nearest_free(&planning, place).ok_or_else(|| format!("{name}: no free cell near {place:?}"))?;
        let start = nearest_free(&planning, [body.pose.x, body.pose.y]).ok_or("no free cell at the robot")?;
        let path = plan(&planning, start, goal).ok_or_else(|| format!("{name}: no path"))?;
        let mut pursuit = Pursuit::new(PursuitConfig::default(), smooth(&planning, &path));
        let t0 = t;
        let mut reached = false;
        while t - t0 < LEG_BUDGET_S {
            reached = pursuit.reached(body.pose);
            let cmd = if reached { VelocityCommand { v: 0.0, omega: 0.0 } } else { pursuit.command(body.pose) };
            let before = body.pose;
            body.step(cmd, 0.0, 0.0, dt);
            tick += 1;
            t = tick as f32 * dt;
            distance += ((body.pose.x - before.x) as f64).hypot((body.pose.y - before.y) as f64);
            link.step(&mut bus, t, &body, dt, &site);
            if sensors.lidar_due(tick) {
                let from = last_scan.unwrap_or(body.pose);
                let scan = moving_scan(&mut lidar, from, body.pose, vigil_world::devices::LIDAR_MOUNT_M as f64, &obstacles);
                last_scan = Some(body.pose);
                let req = RobotReq::Scan { ranges_m: scan, step_deg: vigil_sim::lidar::ANGLE_STEP_DEG as f32 };
                match bus.robot(req).map_err(|e| e.to_string())?.rep {
                    RobotRep::Ack => {}
                    other => return Err(format!("robot scan: {other:?}")),
                }
            }
            // Leave a leg once arrived and stopped.
            if reached && body.v.abs() < 1e-3 && body.omega.abs() < 1e-3 {
                break;
            }
        }
        legs.push(Leg { to: name.into(), goal, reached, duration_s: t - t0 });
    }
    let s = link.summary();
    Ok(ApartmentRun {
        apartment: slot + 1,
        seed,
        legs,
        distance_m: distance,
        steps: s.steps,
        moving_steps: s.moving_steps,
        rmse_m: s.rmse_m,
        moving_rmse_m: s.moving_rmse_m,
        max_m: s.max_m,
        heading_rmse_deg: s.heading_rmse_deg,
        scans_matched: s.scans_matched,
        scans_odometry_only: s.scans_odometry_only,
        relocalisations: s.relocalisations,
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let wing = vigil_wing::sim::WingConfig::default();
    let dt = WorldConfig::default().dt;
    let slots = vigil_wing::layout::build().slots.len();
    let mut ok = true;
    let mut apartments = Vec::new();
    for slot in 0..slots {
        let seed = wing.apartment_seed(slot);
        match run(slot, seed, dt) {
            Ok(r) => {
                let all = r.legs.iter().all(|l| l.reached);
                println!(
                    "apt-{}: {:.1} m in {} steps ({} moving), legs {}: RMSE {:.3} m (moving {:.3} m), max {:.3} m, heading RMSE {:.2}°; scans matched {}, odometry only {}, relocalisations {}",
                    r.apartment,
                    r.distance_m,
                    r.steps,
                    r.moving_steps,
                    r.legs.iter().map(|l| if l.reached { "ok" } else { "MISSED" }).collect::<Vec<_>>().join("/"),
                    r.rmse_m,
                    r.moving_rmse_m,
                    r.max_m,
                    r.heading_rmse_deg,
                    r.scans_matched,
                    r.scans_odometry_only,
                    r.relocalisations
                );
                ok &= all && r.max_m <= LOST_M;
                apartments.push(r);
            }
            Err(e) => {
                eprintln!("apt-{}: {e}", slot + 1);
                ok = false;
            }
        }
    }
    if let Some(out) = arg(&args, "--out") {
        let (commit, inputs) = vigil_mapping_lab::provenance::code_state();
        let report = Report {
            format: "vigil-localisation-traverse/1",
            command: args.join(" "),
            commit,
            inputs,
            tag: "measured (simulation): the product's robot node localising on simulated wheels and LiDAR, scored against the simulator's true pose",
            route: "dock → bedroom (standing point) → bathroom door (zone centre) → living room (robot wait point) → dock",
            apartments,
        };
        if let Err(e) = std::fs::write(out, serde_json::to_string_pretty(&report).expect("report json") + "\n") {
            eprintln!("writing {out}: {e}");
            return ExitCode::FAILURE;
        }
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
