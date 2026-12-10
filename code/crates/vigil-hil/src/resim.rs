//! Open-loop resimulation of a recorded episode: the care and robot inputs
//! the in-process run's product code received are rebuilt from the recording
//! and fed, in the same order and at the same rates, to the care and robot
//! nodes through a ProductBus. The nodes' outputs (alerts, robot events and
//! modes, the care node's alarm episodes) are compared with the recording's
//! and between buses.
//!
//! Call order per vigil_world::World::run (dt 10 ms): care every 0.1 s on the
//! frame steps (state after the people step = the recorded frame), alerts to
//! the mission, then the mission every 0.05 s; between frames the mission
//! sees the room half-way between the two recorded frames. LiDAR scans arrive
//! at the recorded scan rate.
//!
//! The robot node is commissioned as a World commissions it (`Setup`, then
//! `Commissioned` from apartment 1's device map reply, ledger N-32), in the
//! site frame: the recording's positions (the apartment's frame) go out
//! through apartment 1's site frame, given explicitly (the pinned night names
//! no apartment). No message carries the robot's pose (ledger N-33): the
//! node localises from its commissioned dock on the recorded scans and on
//! odometry made from the recorded poses, noise-free (the wheel travel
//! between the poses of two control ticks, by the node's own midpoint model
//! and track). This is a simulator replay, not a product path: open loop,
//! the nodes' commands do not move the robot. Closing the loop is the World's
//! (vigil-hil closed_loop).

use serde::{Deserialize, Serialize};
use std::io;
use vigil_contract::{DeviceMapReply, PersonFrame, Recording, WorldFrame, STAFF_APP};
use vigil_core::state::Role;
use vigil_core::care::{EventKind, Severity};
use vigil_core::robot::RobotMode;
use vigil_nav::Pose2;
use vigil_nodes::bus::ProductBus;
use vigil_nodes::msg::{
    CarePlanMsg, CareReq, CommissionState, CommissionedMsg, EpisodeKeyMsg, EpisodeMsg, EpisodeResponseMsg, MonoS,
    ObservationMsg, OdometryMsg, RobotRep, RobotReq, RobotSetupMsg, StaffActionKind, StaffActionMsg, ViewMsg,
};
use vigil_world::apartment::Apartment;
use vigil_world::site_frame::{Placement, SiteFrame};

/// The resident whose episode is resimulated (vigil-world's single apartment).
pub const RESIDENT: &str = "resident-1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventOut {
    pub t: f32,
    pub kind: EventKind,
    pub severity: Severity,
    pub source: String,
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResimRun {
    pub frames: usize,
    pub events: Vec<EventOut>,
    /// Robot mode changes (t, mode).
    pub modes: Vec<(f32, RobotMode)>,
    /// The care node's alarm episodes at the end, with the recording's
    /// staff-app actions replayed to it (runs from before episodes: none).
    #[serde(default)]
    pub episodes: Vec<EpisodeMsg>,
    pub care_node_ns: Vec<u64>,
    pub care_ipc_ns: Vec<u64>,
    pub robot_node_ns: Vec<u64>,
    pub robot_ipc_ns: Vec<u64>,
    pub total_ns: Vec<u64>,
}

/// The apartment the pinned night replays as (the night names none).
pub const APARTMENT: &str = "apt-1";

/// The pinned night's commissioning: apartment 1 as its World builds it for
/// its resident (the entry door's closer is theirs, vigil-wing
/// `plan::tonight`), its site frame (its placement, the identity: the site's
/// origin, unturned) and its device map reply from the committed file
/// (vigil_world `WorldConfig::device_map_replies`).
pub fn apartment_1() -> (Apartment, SiteFrame, DeviceMapReply) {
    let apt = vigil_world::apartment::build_for(vigil_wing::plan::tonight()[0].profile.uses_walking_aid);
    let site = SiteFrame::new(Placement::identity()).expect("the identity is a quarter-turn placement");
    (apt, site, vigil_world::world::commissioning_reply(&vigil_world::WorldConfig::default(), APARTMENT))
}

/// The robot's own constants and room view: World::new's own (vigil-world
/// `world::robot_setup`, the one Setup wiring).
pub fn robot_setup(apt: &Apartment, site: &SiteFrame) -> RobotSetupMsg {
    vigil_world::world::robot_setup(apt, site)
}

/// Noise-free odometry from `from` to `to` (two recorded poses), as the
/// node's wheel odometry integrates it (vigil-mapping odom.rs: midpoint,
/// the 0.40 m track): the heading change, and the travel along the mid heading.
fn odometry(t: f32, from: Pose2, to: Pose2) -> OdometryMsg {
    let dth = vigil_nav::geom::wrap(to.yaw - from.yaw) as f64;
    let mid = from.yaw as f64 + 0.5 * dth;
    let d = (to.x - from.x) as f64 * mid.cos() + (to.y - from.y) as f64 * mid.sin();
    let half_turn = 0.5 * dth * vigil_mapping::odom::TRACK_M;
    OdometryMsg { t, left_m: (d - half_turn) as f32, right_m: (d + half_turn) as f32 }
}

fn resident<'a>(f: &'a WorldFrame, id: &str) -> Option<&'a PersonFrame> {
    f.people.iter().find(|p| p.id == id)
}

/// The recording's resident (an apartment recording has exactly one).
fn resident_id(rec: &Recording) -> &str {
    rec.residents.first().map(|r| r.id.as_str()).unwrap_or(RESIDENT)
}

/// The care rules as the recording's room node is provisioned: its
/// resident's commissioned alarm thresholds and the home's dispatch policy
/// (the demo home's file, vigil_world::demo_home) through the product's
/// mapping (`CarePlanMsg::from_commissioned`), with the resident's walking
/// aid and the confirmed map's exit zones (`commissioned`, site frame). There
/// is no plan-less start: a recording whose resident the file does not hold
/// is refused, and so is one whose apartment's care plan (bathroom check,
/// wander risk) is not the file's.
fn care_start(rec: &Recording, commissioned: &CommissionedMsg) -> io::Result<CareReq> {
    let r = rec.residents.first().ok_or_else(|| io::Error::other("the recording names no resident to provision the care rules for"))?;
    let home = vigil_world::demo_home::home();
    let thresholds = home.thresholds(&r.id).map_err(io::Error::other)?;
    let plan = CarePlanMsg::from_commissioned(thresholds, &home.dispatch_policy, r.uses_walking_aid, commissioned)
        .map_err(|e| io::Error::other(format!("{}: {e}", r.id)))?;
    if let Some(a) = &rec.meta.apartment {
        if (a.long_bathroom_s, a.wander_risk) != (plan.long_bathroom_s, plan.wander_risk) {
            return Err(io::Error::other(format!(
                "{}: the recording's care plan (bathroom {} s, wander risk {}) is not the demo home's (bathroom {} s, wander risk {})",
                r.id, a.long_bathroom_s, a.wander_risk, plan.long_bathroom_s, plan.wander_risk
            )));
        }
    }
    Ok(CareReq::Provision(plan))
}

fn walker(f: &WorldFrame) -> Option<([f32; 2], f32)> {
    f.objects.iter().find(|o| o.id == "walker").map(|o| (o.position, o.yaw_rad))
}

fn staff_present(f: &WorldFrame) -> bool {
    f.people.iter().any(|p| p.role == Role::Staff)
}

fn lerp2(a: [f32; 2], b: [f32; 2], s: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s]
}

fn lerp_angle(a: f32, b: f32, s: f32) -> f32 {
    let d = (b - a + std::f32::consts::PI).rem_euclid(2.0 * std::f32::consts::PI) - std::f32::consts::PI;
    a + d * s
}

/// The mission's view at fraction `s` between frames `a` and `b` (the
/// recording's positions moved into the site frame), and the recorded robot
/// pose there (apartment frame), which only the odometry is made from.
fn view(a: &WorldFrame, b: &WorldFrame, s: f32, confirmed: Option<vigil_core::state::PersonState>, rid: &str, site: &SiteFrame) -> Option<(ViewMsg, Pose2)> {
    let (ra, rb) = (resident(a, rid)?, resident(b, rid)?);
    let ((wa, _), (wb, _)) = (walker(a)?, walker(b)?);
    let pose = Pose2 {
        x: a.robot.position[0] + (b.robot.position[0] - a.robot.position[0]) * s,
        y: a.robot.position[1] + (b.robot.position[1] - a.robot.position[1]) * s,
        yaw: lerp_angle(a.robot.yaw_rad, b.robot.yaw_rad, s),
    };
    let view = ViewMsg {
        t: a.t + (b.t - a.t) * s,
        resident_pos: site.to_site(lerp2(ra.position, rb.position, s)),
        resident_state: confirmed,
        walker_pos: site.to_site(lerp2(wa, wb, s)),
        // The recording's true aid, exact: the bound is zero.
        walker_bound_m: 0.0,
        staff_present: if s < 0.5 { staff_present(a) } else { staff_present(b) },
        // The recording's resident is its truth, which carries no head: the
        // resim plans the standoff without a body axis, as before the field.
        resident_head_pos: None,
    };
    Some((view, pose))
}

fn push_tick(run: &mut ResimRun, t: f32, rep: RobotRep) -> io::Result<()> {
    match rep {
        RobotRep::Tick(tick) => {
            for (kind, severity, message) in tick.events {
                run.events.push(EventOut { t, kind, severity, source: "robot".into(), message });
            }
            if run.modes.last().map(|m| m.1) != Some(tick.mode) {
                run.modes.push((t, tick.mode));
            }
            Ok(())
        }
        other => Err(io::Error::other(format!("robot tick: {other:?}"))),
    }
}

/// Replay `rec` (apartment `id`'s night, `apt`, its own frame) to the nodes
/// behind `bus`, commissioned from `reply` in the site frame `site` (see the
/// module). Err first if the reply's floor plan is not `apt` placed by `site`
/// (R1), naming the apartment.
pub fn run(bus: &mut dyn ProductBus, rec: &Recording, apt: &Apartment, id: &str, site: &SiteFrame, reply: &DeviceMapReply, step_deg: f32) -> io::Result<ResimRun> {
    let mut out = ResimRun { frames: rec.frames.len(), ..ResimRun::default() };
    // The reply's floor plan held to the apartment placed in its site frame,
    // as a World and the traverse hold it (R1).
    vigil_world::world::check_floor_plan(site, &apt.layout, id, reply).map_err(|e| io::Error::other(format!("{id}: {e}")))?;
    // Both nodes from their start state, as the recording's world began, and
    // commissioned as a World commissions them.
    let rid = resident_id(rec);
    let commissioned = CommissionedMsg::from_reply(reply);
    let care = bus.care(care_start(rec, &commissioned)?)?.rep;
    if !care.alerts.is_empty() || care.confirmed.is_some() {
        return Err(io::Error::other(format!("care provision: {care:?}")));
    }
    match bus.robot(RobotReq::Setup(robot_setup(apt, site)))?.rep {
        RobotRep::Configured => {}
        other => return Err(io::Error::other(format!("robot setup: {other:?}"))),
    }
    match bus.robot(RobotReq::Commissioned(commissioned))?.rep {
        RobotRep::Commissioned(CommissionState::Applied { map_id, version }) if map_id == reply.map.id && version == reply.map.version => {}
        other => return Err(io::Error::other(format!("robot commissioned: map {} v{} not applied: {other:?}", reply.map.id, reply.map.version))),
    }
    // The recorded pose the odometry last reached.
    let mut odom_at: Option<Pose2> = None;
    let start_clock = rec.meta.start_clock_s;
    let bed = apt.places.standing_at_bed;
    // The staff app's applied actions, as recorded, reach the care node
    // before the first frame at or after them (the alarm episodes'
    // lifecycle), each on the episode the node announced (`open`), a fall's
    // resolution with the post-fall checks the recorded episode closed with.
    let staff: Vec<(f32, StaffActionKind)> = rec
        .events
        .iter()
        .filter(|e| e.source == STAFF_APP)
        .filter_map(|e| StaffActionKind::of_event(e.kind).map(|action| (e.t, action)))
        .collect();
    let mut open: Option<EpisodeKeyMsg> = None;
    let send_staff = |bus: &mut dyn ProductBus, open: Option<EpisodeKeyMsg>, (t, action): (f32, StaffActionKind)| {
        let episode = open.ok_or_else(|| io::Error::other(format!("staff {action:?} at {t} s with no episode open")))?;
        // The recording's times are f32 (a node time read from it compares as one).
        let post_fall = match action {
            StaffActionKind::Resolve => {
                rec.episodes.iter().find(|e| e.resolved_t.is_some_and(|r| r.secs() as f32 == t)).and_then(|e| e.post_fall.clone())
            }
            _ => None,
        };
        let node_t = MonoS::from_f32(t);
        // The staff app's command id names the apartment; a recording made
        // before apartments were named (the HIL's pinned night) carries no
        // command ids, and the node applies commands without one.
        let command_id = rec.meta.apartment.as_ref().map(|apt| StaffActionMsg::command_id(&apt.id, episode.id, action, node_t));
        let msg = StaffActionMsg { t: node_t, episode, action, post_fall, by: None, command_id };
        bus.care(CareReq::Staff(msg)).map(|_| ())
    };
    let mut staff_sent = 0;
    for k in 0..rec.frames.len() {
        let f = &rec.frames[k];
        let next = rec.frames.get(k + 1).unwrap_or(f);
        while staff.get(staff_sent).is_some_and(|s| s.0 <= f.t) {
            send_staff(bus, open, staff[staff_sent])?;
            staff_sent += 1;
        }
        let (Some(r), Some((wpos, _))) = (resident(f, rid), walker(f)) else { continue };
        let aid = ((wpos[0] - bed[0]).powi(2) + (wpos[1] - bed[1]).powi(2)).sqrt();
        let obs = ObservationMsg {
            t: MonoS::from_f32(f.t),
            clock_s: start_clock + f.t,
            state: r.truth_state,
            aid_distance_m: Some(aid),
            aid_distance_bound_m: None,
            resident_pos: Some(site.to_site(r.position)),
        };
        let care = bus.care(CareReq::Observe(obs))?;
        if care.rep.open_episode.is_some() {
            open = care.rep.open_episode;
        }
        out.care_node_ns.push(care.node_ns);
        out.care_ipc_ns.extend(care.ipc_ns);
        out.total_ns.push(care.total_ns);
        // The robot's requests for this frame, in World's order, in one batch:
        // alerts, the scan (when recorded), then for each of the two control
        // ticks the odometry to its recorded pose and the tick.
        let mut reqs = Vec::new();
        for a in &care.rep.alerts {
            out.events.push(EventOut {
                t: a.t.secs() as f32,
                kind: a.kind,
                severity: a.severity,
                source: "ceiling-node-1".into(),
                message: a.message.clone(),
            });
            reqs.push(RobotReq::Alert(a.clone()));
        }
        if !f.robot.lidar.is_empty() {
            let ranges_m = f.robot.lidar.iter().map(|&mm| (mm > 0).then(|| mm as f32 / 1000.0)).collect();
            reqs.push(RobotReq::Scan { ranges_m, step_deg });
        }
        let n_acks = reqs.len();
        let mut tick_times = Vec::new();
        for s in [0.0f32, 0.5] {
            if let Some((v, pose)) = view(f, next, s, care.rep.confirmed, rid, site) {
                reqs.push(RobotReq::Odometry(odometry(v.t, odom_at.unwrap_or(pose), pose)));
                odom_at = Some(pose);
                tick_times.push(v.t);
                reqs.push(RobotReq::Tick(v));
            }
        }
        let reps = bus.robot_batch(reqs)?;
        for r in &reps[..n_acks] {
            if r.rep != RobotRep::Ack {
                return Err(io::Error::other(format!("robot alert/scan: {:?}", r.rep)));
            }
        }
        let n_events = out.events.len();
        for (t, pair) in tick_times.into_iter().zip(reps[n_acks..].chunks(2)) {
            let [odom, tick] = pair else { return Err(io::Error::other("robot: an odometry without its tick")) };
            if !matches!(odom.rep, RobotRep::Pose(_)) {
                return Err(io::Error::other(format!("robot odometry: {:?}", odom.rep)));
            }
            out.robot_node_ns.push(tick.node_ns);
            out.robot_ipc_ns.extend(tick.ipc_ns.iter().copied());
            out.total_ns.push(tick.total_ns);
            push_tick(&mut out, t, tick.rep.clone())?;
        }
        // The robot's responses reach the open episode, as World forwards them.
        let responses: Vec<EpisodeResponseMsg> = out.events[n_events..]
            .iter()
            .filter(|e| vigil_care::is_response(e.kind))
            .map(|e| EpisodeResponseMsg { t: MonoS::from_f32(e.t), kind: e.kind, source: e.source.clone() })
            .collect();
        for r in responses {
            bus.care(CareReq::Response(r))?;
        }
    }
    for &s in &staff[staff_sent..] {
        send_staff(bus, open, s)?;
    }
    out.episodes = bus.care(CareReq::Episodes)?.rep.episodes;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The HIL replays its pinned night, made before apartments and command
    /// ids were recorded: its staff actions still reach the care node.
    #[test]
    fn the_hils_night_replays_with_its_staff_actions() {
        use vigil_contract::fixtures;
        let rec = fixtures::read_recording(&fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::HIL_INPUT)).unwrap();
        assert!(rec.meta.apartment.is_none(), "the pinned night names no apartment");
        let staff = rec.events.iter().filter(|e| e.source == STAFF_APP && StaffActionKind::of_event(e.kind).is_some()).count();
        assert!(staff > 0, "it has staff actions to replay");
        let step = rec.lidar_spec.as_ref().map(|s| s.lidar_angle_step_deg).unwrap();
        let mut bus = vigil_nodes::bus::LocalBus::default();
        let (apt, site, reply) = apartment_1();
        let out = run(&mut bus, &rec, &apt, APARTMENT, &site, &reply, step).expect("the night replays");
        assert!(!out.episodes.is_empty());
        assert!(out.episodes.iter().all(|e| e.applied_commands.is_empty()), "no command ids in a night that predates them");
        // The replayed night's episodes are the recorded ones, every time equal as a
        // MonoS bit for bit: the World and resim stamp a node time the same one way
        // (MonoS::from_f32), and the recording's f32 text reads back as that value.
        let replayed: Vec<vigil_contract::AlarmEpisode> = out
            .episodes
            .iter()
            .zip(&rec.episodes)
            .map(|(e, r)| e.recorded(&r.apartment_id, &r.resident_id, &r.source))
            .collect();
        assert!(
            vigil_contract::AlarmEpisode::same_lifecycles(&replayed, &rec.episodes),
            "replayed {replayed:#?}\nrecorded {:#?}",
            rec.episodes
        );
        // Provisioned from the demo home (the door rule on, the bathroom check
        // at 10 min) where the night was recorded with the product's defaults:
        // the resident never goes to the door and the night is 420 s, so
        // neither rule the plan adds raises anything.
        let added = [EventKind::AtApartmentDoor, EventKind::LeftApartment, EventKind::LongBathroomStay];
        assert!(out.events.iter().all(|e| !added.contains(&e.kind)), "{:?}", out.events.iter().map(|e| e.kind).collect::<Vec<_>>());
        assert!(rec.events.iter().all(|e| !added.contains(&e.kind)), "nor did the recorded night");
    }

    /// The care node is provisioned from the demo home's commissioned values,
    /// never a default: a recording that says its room node ran another care
    /// plan, or whose resident the home does not hold, does not replay.
    #[test]
    fn the_care_rules_start_from_the_demo_home_s_commissioned_plan_and_nothing_else() {
        use vigil_contract::{fixtures, ApartmentRef};
        let rec = fixtures::read_recording(&fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::HIL_INPUT)).unwrap();
        let apt = CommissionedMsg::from_reply(&apartment_1().2);
        let CareReq::Provision(plan) = care_start(&rec, &apt).unwrap() else { panic!("a Provision") };
        let home = vigil_world::demo_home::home();
        assert_eq!(plan.long_bathroom_s, home.thresholds("resident-1").unwrap().long_bathroom_min * 60.0);
        assert_eq!(plan.dispatch, home.dispatch_policy);
        let other = |long_bathroom_s: f32| {
            let mut r = rec.clone();
            let a = ApartmentRef { home_id: "h".into(), id: "apt-1".into(), number: 1, name: "1".into(), long_bathroom_s, wander_risk: false, world_seed: None };
            r.meta.apartment = Some(a);
            care_start(&r, &apt)
        };
        assert!(other(plan.long_bathroom_s).is_ok(), "the same plan");
        assert!(other(1200.0).unwrap_err().to_string().contains("not the demo home's"));
        let mut stranger = rec.clone();
        stranger.residents[0].id = "resident-99".into();
        assert!(care_start(&stranger, &apt).is_err());
    }

    /// The replay holds the reply's floor plan to the apartment placed in its
    /// site frame, as a World and the traverse hold it (R1): another
    /// apartment's reply, or apartment 1 not built for its resident (its
    /// entry door's closer), is refused, naming the apartment.
    #[test]
    fn a_reply_that_is_not_the_apartments_floor_plan_does_not_replay() {
        use vigil_contract::fixtures;
        let rec = fixtures::read_recording(&fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::HIL_INPUT)).unwrap();
        let step = rec.lidar_spec.as_ref().map(|s| s.lidar_angle_step_deg).unwrap();
        let (apt, site, reply) = apartment_1();
        let refused = |apt: &Apartment, reply: &DeviceMapReply| {
            let mut bus = vigil_nodes::bus::LocalBus::default();
            run(&mut bus, &rec, apt, APARTMENT, &site, reply, step).expect_err("refused").to_string()
        };
        let other = vigil_world::world::commissioning_reply(&vigil_world::WorldConfig::default(), "apt-2");
        let e = refused(&apt, &other);
        assert!(e.starts_with("apt-1: ") && e.contains("is not its confirmed floor plan"), "{e}");
        let unbuilt = vigil_world::apartment::build_for(!vigil_wing::plan::tonight()[0].profile.uses_walking_aid);
        let e = refused(&unbuilt, &reply);
        assert!(e.starts_with("apt-1: ") && e.contains("door-entry"), "{e}");
    }

    #[test]
    fn angles_interpolate_the_short_way() {
        let pi = std::f32::consts::PI;
        assert!((lerp_angle(pi - 0.1, -pi + 0.1, 0.5).abs() - pi).abs() < 1e-5);
        assert!((lerp_angle(0.0, 1.0, 0.25) - 0.25).abs() < 1e-6);
    }
}
