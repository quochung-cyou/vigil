//! One apartment of the care home: its devices in simulation (the robot
//! body, the room node's ceiling IR camera and 60 GHz radar, the robot's
//! LiDAR and head radar, the walking aid) and the real product behind a
//! ProductBus (crate::product): camera perception and the breathing pipeline
//! on the room node, the care rules, the robot's mission, planner and head
//! radar, in this process by default or in the node processes on QNX
//! (`World::with_bus`).
//!
//! People are not modelled here. The home (vigil-wing) moves its residents
//! and staff through the building and hands each apartment, every step, who
//! is inside it (in the apartment's frame, `AptNow`) and the physical state
//! of its own resident (`ResidentNow`). The product sees the people only
//! through the simulated sensors and the staff app; what it decides comes
//! back through the bus.
//!
//! The apartment works in its own frame: the standard apartment's layout,
//! map and places (crate::apartment), the frame of the camera calibration
//! and of the robot's site map.

use crate::apartment::{self, Apartment};
use crate::breathing::BreathingState;
use crate::camera_node::{CeilingCamera, Variation};
use crate::devices;
use crate::lidar_scene::{self, LidarScene, LIDAR_SCAN_INTERVAL_S};
use crate::nav_map::{self, ROBOT_PLANNING_RADIUS_M};
use crate::product::{link, BusRadar, RadarUnit};
use crate::radar_link::{RadarChannel, WorldRadarScene};
use crate::recorder::{physics_notes, Recorder};
use crate::resident::body_points::{torso, TorsoPoints};
use crate::robot_body::{BodyLimits, RobotBody};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use vigil_care::Alert;
use vigil_contract::*;
use vigil_core::care::{EventKind, Severity};
use vigil_core::radar::ceiling_radar_config;
use vigil_core::robot::RobotMode;
use vigil_core::state::PersonState;
use vigil_nav::geom::dist;
use vigil_nav::{Grid, Pose2, VelocityCommand};
use vigil_optics::render::Image;
use vigil_optics::scene::Scene;
use vigil_nodes::bus::{LocalBus, ProductBus};
use vigil_nodes::insights_node::InsightsSleepModel;
use vigil_nodes::msg::{
    CarePlanMsg, CareReq, CeilingRep, CeilingReq, CommandOutcome, CommissionState, CommissionedMsg, EpisodeCallMsg, EpisodeKeyMsg,
    EpisodeMsg, EpisodeResponseMsg, GridMsg, InsightsReportMsg, InsightsSetupMsg, MonoS, ObservationMsg, PerceptionSetup,
    PostFallChecks, RobotRep, RobotReq, RobotSetupMsg, StaffActionKind, StaffActionMsg, ViewMsg,
};
use crate::site_frame::{Placement, SiteFrame};

// The room node's clock in the simulator is the World's simulated seconds, f32,
// stamped on every node message with MonoS::from_f32: the f32's shortest decimal
// in the node's f64, the one conversion resim and scoring use too, and read back
// for the recorder (`.secs() as f32`) as the same f32.
//
// The World's clock is still f32, so node times are no more precise than it.
// The home steps it as `i as f32 * dt` with dt 0.01 s (vigil-wing sim.rs,
// WingSim::run), not by adding, so a step's time is within half an f32 spacing
// of i·dt. That spacing is what breaks, well before a day:
// - from 8192 s (2.3 h) one f32 step (2^-10 s) reaches the millisecond the
//   recordings round to, and equality and ordering between times fail;
// - past 16384 s, CAREHOME's clock audit measured the robot skipping 48 % of
//   LiDAR scans and the radar dropping 999 of 1439 epoch-edge estimates on a
//   12 h night.
// The World's clock becomes a counted tick (an integer, time derived from it)
// in regen-2; until then, runs past 8192 s are not to be trusted on timing.
use vigil_perception::RoomContext;
use vigil_robot::{MissionOutput, MissionPlaces};
use vigil_sim::lidar::{self as lidar_model, LidarSim};
use vigil_sim::radar::{Beam, RadarPose, Scatterer};
use vigil_sim::vec3::V3;

/// The care plan an apartment's room node is provisioned with, through the
/// product's mapping of the commissioned values (`CarePlanMsg::from_commissioned`):
/// the resident's alarm thresholds and the home's dispatch policy (the demo
/// home's file, crate::demo_home), the resident's walking aid, and the door
/// rule's exit zones from the apartment's confirmed map (`commissioned`: its
/// `ApartmentExit` zones, one per door out, in the site frame). A map the
/// room node cannot use is refused whole (FC-1's room-node half).
pub fn care_plan(setup: &AptSetup, commissioned: &CommissionedMsg) -> Result<CarePlanMsg, String> {
    CarePlanMsg::from_commissioned(&setup.thresholds, &setup.dispatch, setup.resident.uses_walking_aid, commissioned)
}

/// The polygons of the apartment's exit zones (`exit_zones`), in the
/// apartment's own frame: for the apartment-frame paths outside a World (the
/// scoring-only replays, through `demo_home::care_plan`, vigil-wing
/// exit_strips.rs; vigil-wing staff.rs's demo-policy test), never what a room
/// node is provisioned with (`care_plan`).
pub fn exit_zone_polygons(apt: &Apartment) -> Vec<Vec<[f32; 2]>> {
    exit_zones(apt).into_iter().map(|z| z.polygon).collect()
}

/// An episode of the room node that called staff, as its record says
/// (`World::take_calls`).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StaffCall {
    pub episode: EpisodeKeyMsg,
    /// When it called, for which alert, and who is called (the policy's assignment).
    pub call: EpisodeCallMsg,
    /// The episode raised a fall: its resolution needs the post-fall checks.
    pub fell: bool,
}

/// The apartment's exit zones from its site map (`ApartmentExit`, one per
/// door out, `vigil_perception::exit_zones`), apartment frame, in the map's
/// order; none if the map has none.
pub fn exit_zones(apt: &Apartment) -> Vec<Zone> {
    apt.layout.zones.iter().filter(|z| z.kind == ZoneKind::ApartmentExit).cloned().collect()
}

/// The height a node must see the exit zone at for the door rule (a person
/// standing there, chest height), metres [D].
pub const EXIT_ZONE_VIEW_HEIGHT_M: f64 = 1.0;

/// A room-node camera frame, part 2: every apartment's ceiling-camera image
/// of its scene (`World::camera_scene`), in one batch (one dispatch on the
/// GPU backend, the CPU reference one camera after another), in the order
/// given. The images are the same as one render per camera.
pub fn render_cameras(cams: &[(&World, &Scene)]) -> Vec<Image> {
    let jobs: Vec<_> = cams.iter().map(|(w, s)| w.camera.render_job(s)).collect();
    vigil_optics::render::render_many(&jobs)
}

/// The renderer `render_cameras` uses in this process ("cpu" or "gpu").
pub fn camera_backend() -> &'static str {
    vigil_optics::backend::get().name()
}

/// Where an apartment's simulation time goes: thread time per part, summed
/// over the run (the apartments run in parallel, so wall time is less).
#[derive(Clone, Copy, Debug, Default)]
pub struct StepCost {
    /// The ceiling camera's scene and sensor model (vigil-optics); the
    /// radiometric render itself is the home's batch (`render_cameras`).
    pub camera_render: Duration,
    /// The room node's perception: INT8 network, decoding, tracking (bus call).
    pub perception: Duration,
    /// The care rules (bus call).
    pub care: Duration,
    /// The robot's control tick: LiDAR ray casting, the depth frame's
    /// analysis, mission and planner (bus calls).
    pub mission: Duration,
    /// Both radars: the A121 signal model and the breathing pipelines (bus calls).
    pub radar: Duration,
    /// The robot body's dynamics and the walking aid.
    pub robot_and_objects: Duration,
    /// Recording frames (and their LiDAR scans), full detail only.
    pub record: Duration,
    /// The robot's D435 frames (crate::robot_sensors), rendered at every
    /// detail level while the robot is out of its dock.
    pub depth_render: Duration,
    /// Everyone's body (vigil-body) following every physics step: walk phase, cross-fades, IK.
    pub bodies: Duration,
    /// Thread CPU time of the perception calls: on an in-process bus the
    /// inference runs on the calling thread, so this is its cost without
    /// the time spent waiting for a core. About zero when the node runs
    /// elsewhere (QNX).
    pub perception_cpu: Duration,
    /// Thread CPU time of the camera's scene and sensor model.
    pub camera_cpu: Duration,
    /// Camera frames perceived.
    pub inferences: u64,
}

/// CPU time used by the calling thread (Linux `CLOCK_THREAD_CPUTIME_ID`):
/// unlike wall time it does not grow while the thread waits for a core.
pub fn thread_cpu_time() -> Duration {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime writes one timespec through a valid pointer.
    let r = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    assert_eq!(r, 0, "clock_gettime(CLOCK_THREAD_CPUTIME_ID) failed");
    Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)
}

impl StepCost {
    /// The parts, named, in a fixed order.
    pub fn parts(&self) -> [(&'static str, Duration); 9] {
        [
            ("camera scene + sensor model", self.camera_render),
            ("perception inference", self.perception),
            ("care rules", self.care),
            ("robot mission (LiDAR, depth, planner)", self.mission),
            ("radar sim + pipelines", self.radar),
            ("robot body + aid", self.robot_and_objects),
            ("recording", self.record),
            ("robot D435 render", self.depth_render),
            ("bodies (vigil-body)", self.bodies),
        ]
    }

    pub fn total(&self) -> Duration {
        self.parts().iter().map(|p| p.1).sum()
    }

    /// Add another apartment's cost.
    pub fn add(&mut self, o: &StepCost) {
        self.camera_render += o.camera_render;
        self.perception += o.perception;
        self.care += o.care;
        self.mission += o.mission;
        self.radar += o.radar;
        self.robot_and_objects += o.robot_and_objects;
        self.record += o.record;
        self.depth_render += o.depth_render;
        self.bodies += o.bodies;
        self.perception_cpu += o.perception_cpu;
        self.camera_cpu += o.camera_cpu;
        self.inferences += o.inferences;
    }
}

/// The room node's deployed camera model in this repository (perception/README.md).
pub fn default_perception_model() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../perception/models/vigilnet_int8.onnx"))
}

/// The model path the room node opens: where this process sees it when the
/// node runs in this process (`ProductBus::in_process`), else the node's own
/// path when one is given (QNX's /data/vigil/...).
fn node_model_path(cfg: &WorldConfig, in_process: bool) -> &std::path::Path {
    match &cfg.perception_model_on_node {
        Some(on_node) if !in_process => on_node,
        _ => &cfg.perception_model,
    }
}

/// How much of the night an apartment keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    /// Everything the Twin shows: frames, every camera frame's perception,
    /// the radar pipelines' internal traces.
    Full,
    /// Only what the night's analytics need: events, breathing estimates, the
    /// perceived state and the robot mode at every change (long nights).
    Log,
}

/// Timing and models shared by every apartment of a home run.
#[derive(Clone, Debug)]
pub struct WorldConfig {
    pub detail: Detail,
    /// Physics step.
    pub dt: f32,
    /// Frame period of the apartment's own recording (the Twin's frames).
    pub frame_dt: f32,
    /// Wall clock at t = 0, seconds after midnight.
    pub start_clock_s: f32,
    /// The room node's perception model (ONNX, with its sidecar .json). Required:
    /// the care engine and the robot know the resident only through it.
    pub perception_model: PathBuf,
    /// The same model's path as the room node sees it, when the node runs
    /// elsewhere (e.g. /data/vigil/... on QNX); None = `perception_model`.
    /// A bus whose nodes run in this process never gets it.
    pub perception_model_on_node: Option<PathBuf>,
    /// The room node's night insights for this run (vigil-insights on the
    /// node, over the bus); None = not configured.
    pub insights: Option<InsightsRun>,
    /// The installation's walker place bounds (commissioning data, like the
    /// model): the deployed table, perception/walker_place_bounds.json
    /// (`place_bounds::PlaceBounds::path`).
    pub place_bounds: PathBuf,
    /// Commissioning (`vigil_wing_record --commissioning`): run on what of
    /// the place bounds still holds at the layout's aid places
    /// (`PlaceBounds::commissioning`) instead of refusing a table measured at
    /// other places, and list every aid place left uncalibrated
    /// (`World::uncalibrated_aid_places`). For the nights that measure the
    /// table again; a table measured with another model is refused as ever.
    pub commissioning: bool,
    /// The cloud's device map replies, one per apartment (commissioning data,
    /// like the place bounds): what each apartment's devices are commissioned
    /// from, through the product's one constructor
    /// (`CommissionedMsg::from_reply`). The committed file,
    /// vigil-contract `fixtures::DEVICE_MAP_REPLIES`, is generated by the
    /// cloud's own onboarding (vigil-cloud `replies`).
    pub device_map_replies: PathBuf,
}

/// The committed device map replies (`WorldConfig::device_map_replies`).
pub fn default_device_map_replies() -> PathBuf {
    vigil_contract::fixtures::path(env!("CARGO_MANIFEST_DIR"), vigil_contract::fixtures::DEVICE_MAP_REPLIES)
}

/// What the room node's insights are configured with for one run.
#[derive(Clone, Debug)]
pub struct InsightsRun {
    /// The night's name: the date of its evening ("YYYY-MM-DD", `RunCalendar.date`).
    pub night: String,
    /// The run's span on the night clock (seconds after the evening's midnight).
    pub window_start_s: f64,
    pub window_end_s: f64,
    /// ANALYTICS' frozen sleep model, when one has been fitted.
    pub model: Option<InsightsSleepModel>,
    /// What the insights are computed from beyond the run itself (the model file).
    pub inputs: Vec<InputDigest>,
}

impl Default for WorldConfig {
    fn default() -> Self {
        WorldConfig {
            detail: Detail::Full,
            dt: 0.01,
            frame_dt: 0.1,
            start_clock_s: 2.0 * 3600.0,
            perception_model: default_perception_model(),
            perception_model_on_node: None,
            insights: None,
            place_bounds: crate::place_bounds::PlaceBounds::path(),
            commissioning: false,
            device_map_replies: default_device_map_replies(),
        }
    }
}

/// One apartment's installation: its number and id in the home, the resident
/// it is provisioned for (their care plan) and where the walking aid stands.
#[derive(Clone, Debug)]
pub struct AptSetup {
    /// 1-based apartment number; device ids are `ceiling-node-N` and `robot-N`.
    pub number: u32,
    /// Apartment id in the home ("apt-3").
    pub id: String,
    pub resident: ResidentInfo,
    /// The resident's commissioned alarm thresholds (the demo home's file, crate::demo_home).
    pub thresholds: AlarmThresholdsValue,
    /// The home's commissioned dispatch policy (the same file).
    pub dispatch: DispatchPolicyValue,
    /// The care plan's consent record: may the robot's head camera open to
    /// the responding carer in an emergency (docs/PLAN.md §1a #7)? Without
    /// it the carer gets the depth silhouette only.
    pub emergency_video: bool,
    /// Where the walking aid stands at the start, and its heading (apartment frame).
    pub walker_start: Pose2,
    /// Seed of this apartment's sensor noise (radars, LiDAR, camera).
    pub seed: u64,
    /// Where the apartment stands in its site (ledger N-32, R1): the placement
    /// that puts the standard apartment's layout in the site plan its confirmed
    /// map is drawn in, exactly as the wing places it (vigil-wing
    /// `layout::placement`). Always the caller's, with no default:
    /// a standalone World or a replay passes apartment 1's, the identity
    /// (`Placement::identity`), explicitly. The World maps through it
    /// (`site_frame::SiteFrame`) and checks it against the confirmed floor plan.
    pub site_from_apartment: Placement,
}

impl AptSetup {
    pub fn node_id(&self) -> String {
        format!("ceiling-node-{}", self.number)
    }

    pub fn robot_id(&self) -> String {
        format!("robot-{}", self.number)
    }
}

/// The apartment's own resident now, in the apartment's frame. Positions are
/// meaningful only while `inside`.
#[derive(Clone, Copy, Debug)]
pub struct ResidentNow<'a> {
    /// In the apartment (bedroom, living room or bathroom).
    pub inside: bool,
    pub pos: [f32; 2],
    pub yaw: f32,
    pub state: PersonState,
    /// What moves the walking aid this tick (`AidMove`).
    pub aid: AidMove,
    /// The resident's own walking speed, m/s: what bounds their carrying it (`v_carry`).
    pub walk_speed_m_s: f32,
    pub on_floor: bool,
    /// Chest and abdomen as the radar sees them.
    pub torso: TorsoPoints,
    pub breathing: &'a BreathingState,
}

/// What moves the walking aid in one tick, as the home hands it over (#79).
/// The walker moves only while someone carries it, never faster than its
/// mover's bound, and it is put down where it is let go: there are no jumps.
/// (The robot never moves it: walker delivery was descoped on 2026-11-15.)
#[derive(Clone, Copy, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum AidMove {
    /// Nobody touches it. It stays put.
    Rest,
    /// The resident, standing or walking, hands on its grips: it goes to the
    /// grip pose, `GRIP_OFFSET_M` ahead of the pelvis at their yaw.
    Grip,
    /// The resident, seated, slides it toward `to` at `speed_m_s`, at most `v_carry`.
    Hand { to: Pose2, speed_m_s: f32 },
    /// A carer carries it toward `grip`, where their hands hold it this tick;
    /// `carer` is their pelvis.
    Carer { carer: [f32; 2], grip: Pose2 },
}

/// The walking aid's centre ahead of the pelvis while its grips are held, m
/// [D]: the offset the World has always carried it at. vigil-body's IK puts
/// the hands on the grips themselves (vigil_optics::furniture::walker_grips).
pub const GRIP_OFFSET_M: f32 = 0.4;

/// The fastest the walking aid moves when carried by someone walking at
/// `walk_speed_m_s`, m/s: their walk plus its sweep round them as they turn
/// (`GRIP_OFFSET_M` at walk::TURN_RATE_RAD_S). The World's clamp and the
/// night check use this one bound.
pub fn v_carry(walk_speed_m_s: f32) -> f32 {
    walk_speed_m_s + GRIP_OFFSET_M * crate::walk::TURN_RATE_RAD_S
}

/// The fastest a carer carries it, m/s: `v_carry` at the staff walking speed
/// (staff::StaffTiming).
pub fn v_staff_carry() -> f32 {
    v_carry(crate::staff::StaffTiming::default().walk_speed_m_s)
}

/// The fastest the robot turns, rad/s: the safety controller's cap
/// (robot_body::safety_config, the design's max_omega).
pub fn hitch_turn_rate() -> f32 {
    crate::robot_body::safety_config(&vigil_hw::RobotDesign::DEFAULT).omega_max
}

/// Within these the walking aid is at a pose [D]: f32 rounding of positions
/// near the apartment's few metres, and of headings.
pub const AID_AT_M: f32 = 1e-3;
pub const AID_AT_RAD: f32 = 1e-3;

/// `pos`/`yaw` moved toward `to` by at most `v_m_s · dt` and its heading by at
/// most `w_rad_s · dt`: one tick of a bounded move, landing exactly on `to`
/// once within a step of it.
fn step_toward_at(pos: [f32; 2], yaw: f32, to: Pose2, v_m_s: f32, w_rad_s: f32, dt: f32) -> ([f32; 2], f32) {
    let (dx, dy) = (to.x - pos[0], to.y - pos[1]);
    let d = dx.hypot(dy);
    let step = v_m_s * dt;
    let p = if d <= step { [to.x, to.y] } else { [pos[0] + dx / d * step, pos[1] + dy / d * step] };
    let turn = w_rad_s * dt;
    let dyaw = vigil_nav::geom::wrap(to.yaw - yaw);
    let y = if dyaw.abs() <= turn { to.yaw } else { vigil_nav::geom::wrap(yaw + turn.copysign(dyaw)) };
    (p, y)
}

/// One tick of a person carrying it: their heading turns at most at walk::TURN_RATE_RAD_S.
fn step_toward(pos: [f32; 2], yaw: f32, to: Pose2, v_m_s: f32, dt: f32) -> ([f32; 2], f32) {
    step_toward_at(pos, yaw, to, v_m_s, crate::walk::TURN_RATE_RAD_S, dt)
}

/// Who is in the apartment now, as the home hands it over every step.
#[derive(Clone, Debug)]
pub struct AptNow<'a> {
    /// Everyone inside (the resident, staff, anyone else), in the apartment's frame.
    pub people: Vec<PersonFrame>,
    pub resident: ResidentNow<'a>,
    /// The door leaves people move, at their angles (the bathroom door and
    /// the entry door, vigil-wing door.rs); the World adds every other leaf
    /// with a rest angle at it (`World::doors_now`) for every frame, the
    /// camera's scene and the LiDAR's.
    pub doors: Vec<DoorFrame>,
}

/// `handed` (door leaves at the angles people set), then every other leaf of
/// `layout` that has a rest angle, at it by day or at `night` (vigil-contract
/// `door::rest_rad`; `World::doors_now`).
pub fn doors_at_rest(layout: &Layout, handed: &[DoorFrame], night: bool) -> Vec<DoorFrame> {
    let mut out = handed.to_vec();
    for o in &layout.openings {
        let Some(rest) = o.leaf.as_ref().and_then(|l| vigil_contract::door::rest_rad(l, night)) else { continue };
        if !handed.iter().any(|d| d.id == o.id) {
            out.push(DoorFrame { id: o.id.clone(), open_rad: rest });
        }
    }
    out
}

impl AptNow<'_> {
    /// The resident's true state as this room node's camera could see it
    /// (scoring only): OutOfView when they are not in the apartment.
    pub fn truth_state(&self) -> PersonState {
        if self.resident.inside {
            self.resident.state
        } else {
            PersonState::OutOfView
        }
    }
}

/// Walking-aid footprint [x, y] in its own frame: the reference walker,
/// vigil-hw `walkers::WALKER` (len, wid; a test holds them equal).
pub const AID_SIZE: [f32; 2] = [0.6, 0.55];
/// Robot centre to the walker's centre were its tongue seated in the robot's
/// hitch socket, m: a recorded literal, vigil-hw `hitch::hitch_m` for the
/// default design, before vigil-hw removed the hitch (walker delivery descoped
/// 2026-11-15). The World no longer couples; only the night checks of recorded
/// frames (vigil-wing motion.rs, a walker moved by `AidMover::Hitch` in nights
/// recorded before then) still use it, with `hitch_turn_rate`, until phase C
/// regenerates the recordings.
pub const HITCH_M: f32 = 0.573;
/// The aid counts as within the resident's reach within this distance [T: 1 m rule].
pub const AID_REACH_M: f32 = 1.0;

/// The robot's mission places in the apartment's own frame: its places, and
/// the centres of its layout's bathroom-door zone and of every
/// apartment-exit zone (the care zones the room node uses), where the
/// resident's routes lead. The demo's commissioning enters the places from
/// here (vigil-wing layout.rs `care_places`, the layout fixture's care
/// places); the robot gets them only from its confirmed map's care places
/// and zones (vigil-nodes robot.rs), never from here.
pub fn mission_places(apt: &Apartment) -> MissionPlaces {
    let centres = |kind: ZoneKind| -> Vec<[f32; 2]> {
        apt.layout
            .zones
            .iter()
            .filter(|z| z.kind == kind && !z.polygon.is_empty())
            .map(|z| {
                let n = z.polygon.len() as f32;
                let sum = z.polygon.iter().fold([0.0f32; 2], |s, p| [s[0] + p[0], s[1] + p[1]]);
                [sum[0] / n, sum[1] / n]
            })
            .collect()
    };
    MissionPlaces {
        bathroom_door: centres(ZoneKind::BathroomDoor).first().copied(),
        apartment_exits: centres(ZoneKind::ApartmentExit),
        ..places_alone(&apt.places)
    }
}

/// Where the apartment's ceiling camera sees the robot whole: commissioning
/// data for the robot (`RobotSetupMsg::room_view`, moved into the site frame
/// by the World's `SiteFrame`, R3), on the apartment map's
/// cells, free where the robot standing at the cell's centre (vigil-robot
/// `robot_extent`) lies wholly inside the room node's image, at least
/// `ROOM_VIEW_MARGIN_PX` from its edges, by the installation's calibration of
/// the camera node (`camera_node::calibration_of`, what the room node is given).
pub fn robot_room_view(apt: &Apartment) -> Grid {
    let mount = crate::radar_link::commissioned_ceiling_radar(&apt.layout).expect("the apartment layout has a bed");
    let sensors = devices::sensors(&mount);
    let spec = vigil_optics::ceiling_camera_spec(&sensors).expect("the apartment has a ceiling camera");
    let calib = crate::camera_node::calibration_of(spec);
    let (radius, height) = vigil_robot::mission::robot_extent();
    let mut view = apt.map.clone();
    for y in 0..view.h {
        for x in 0..view.w {
            let at = view.centre_of((x, y));
            view.set((x, y), !calib.sees_upright(at, radius, height, vigil_robot::mission::ROOM_VIEW_MARGIN_PX));
        }
    }
    view
}

/// The mission's stand-off from the resident it responds to, m (the robot's
/// own constant, `RobotSetupMsg::standoff_m`).
pub const ROBOT_STANDOFF_M: f32 = 0.6;

/// What the robot node in apartment `apt` is set up with (`RobotReq::Setup`),
/// in the site frame `site`: its own constants (the planning radius, the
/// stand-off, the walking aid's size) and the room camera's view of it, the
/// World's own grid moved into the site frame (R3). Its map and places come
/// after, from its confirmed map (`RobotReq::Commissioned`). The one Setup
/// wiring: `World::new` sends it, and `first_waiting_place` sets its node up
/// with it before commissioning it.
pub fn robot_setup(apt: &Apartment, site: &SiteFrame) -> RobotSetupMsg {
    RobotSetupMsg {
        robot_radius_m: ROBOT_PLANNING_RADIUS_M,
        standoff_m: ROBOT_STANDOFF_M,
        aid_size: AID_SIZE,
        room_view: Some(GridMsg::from(&site.to_site_grid(&robot_room_view(apt)))),
    }
}

/// Where the robot in apartment `apt` first waits, in the apartment's frame:
/// the first of its mission's own waiting places (vigil-robot
/// `MissionManager::waiting_places`: the provisioned wait point if it is clear
/// of the resident's routes and seen whole by the room camera, else the
/// nearest place that is), from a robot node set up and commissioned as
/// `World::new` does it (`robot_setup` in the site frame `site`, then the
/// apartment's confirmed map from `reply`), mapped back from the site frame
/// (R5). None: the mission found no clear waiting place.
pub fn first_waiting_place(apt: &Apartment, site: &SiteFrame, reply: &DeviceMapReply) -> Option<[f32; 2]> {
    use vigil_nodes::node::Node;
    let mut node = vigil_nodes::robot::RobotNode::default();
    match node.handle(RobotReq::Setup(robot_setup(apt, site))) {
        RobotRep::Configured => {}
        other => panic!("{}: robot setup: {other:?}", apt.layout.name),
    }
    match node.handle(RobotReq::Commissioned(CommissionedMsg::from_reply(reply))) {
        RobotRep::Commissioned(CommissionState::Applied { .. }) => {}
        other => panic!("{}: the robot does not apply map {} v{}: {other:?}", apt.layout.name, reply.map.id, reply.map.version),
    }
    node.mission().and_then(|m| m.waiting_places().first().copied()).map(|p| site.to_apartment(p))
}

/// `mission_places` from the places alone (no zones: no routes).
fn places_alone(p: &apartment::Places) -> MissionPlaces {
    MissionPlaces {
        dock: p.robot_dock,
        wait_point: p.robot_wait,
        standoff_m: ROBOT_STANDOFF_M,
        aid_size: AID_SIZE,
        aid_parked_yaw: AID_PARKED_YAW,
        stand_up: p.standing_at_bed,
        bathroom_door: None,
        apartment_exits: Vec::new(),
    }
}

/// The walking aid's heading at its bedside place, where the resident (or
/// staff) put it back by the bed, rad [D]: its front points from where the
/// resident stands up to the place, so its grips (at its rear) face them.
pub fn aid_bedside_yaw(p: &apartment::Places) -> f32 {
    (p.aid_bedside[1] - p.standing_at_bed[1]).atan2(p.aid_bedside[0] - p.standing_at_bed[0])
}

/// What the robot's bumper band (vigil-hw `bumper_z0`..`bumper_z1`, 0.04 to
/// 0.10 m) can meet of the walking aid at `centre`, turned `yaw`: the
/// reference walker's (vigil-hw `walkers::WALKER`) rear legs, tubes to the
/// floor (circles), and under its front legs, which start at the wheels'
/// tops above the band, the front wheels (boxes along its heading); a frame
/// on four ferrules has its front legs to the floor instead. Its rails and
/// grips are above the band.
pub fn walker_bumper_parts(centre: [f32; 2], yaw: f32) -> (Vec<([f32; 2], f32)>, Vec<crate::robot_body::sensors::ObstacleBox>) {
    let w = vigil_hw::walkers::WALKER;
    let (x, y, r) = (w.leg_x() as f32, w.leg_y() as f32, w.tube_r_m as f32);
    let (s, c) = yaw.sin_cos();
    let at = |p: [f32; 2]| [centre[0] + c * p[0] - s * p[1], centre[1] + s * p[0] + c * p[1]];
    let mut legs: Vec<([f32; 2], f32)> = [[-x, y], [-x, -y]].iter().map(|p| (at(*p), r)).collect();
    let mut wheels = Vec::new();
    for side in [y, -y] {
        if w.has_front_wheels() {
            let half = [w.wheel_r_m as f32, w.wheel_width_m as f32 / 2.0];
            wheels.push(crate::robot_body::sensors::ObstacleBox { centre: at([x, side]), yaw, half });
        } else {
            legs.push((at([x, side]), r));
        }
    }
    (legs, wheels)
}

/// The walking aid's heading at its parking place in the site map (the
/// layout's walker item, `apartment::build`), rad: the product's heading for
/// a walking aid no map parks (vigil-robot `UNMAPPED_AID_PARKED_YAW`), one
/// source for both.
pub const AID_PARKED_YAW: f32 = vigil_robot::mission::UNMAPPED_AID_PARKED_YAW;

/// The standard installation's device ids renamed for apartment `number`
/// (`ceiling-node-1` → `ceiling-node-N`, `robot` → `robot-N`).
fn device_id(number: u32, id: &str) -> String {
    match id {
        "ceiling-node-1" => format!("ceiling-node-{number}"),
        "robot" => format!("robot-{number}"),
        other => other.to_string(),
    }
}

/// This apartment's devices (crate::devices, with the apartment's ids).
pub fn apartment_devices(number: u32) -> Vec<DeviceSpec> {
    devices::devices().into_iter().map(|d| DeviceSpec { id: device_id(number, &d.id), ..d }).collect()
}

/// This apartment's sensors (crate::devices, on the apartment's devices),
/// with the ceiling radar at its commissioned mount.
pub fn apartment_sensors(number: u32, ceiling_radar: &vigil_sim::radar_mount::CeilingRadarMount) -> Vec<SensorSpec> {
    devices::sensors(ceiling_radar).into_iter().map(|s| SensorSpec { device: device_id(number, &s.device), ..s }).collect()
}

/// The robot's mode before its mission has run [D]: it powers on docked.
pub const REST_MODE: RobotMode = RobotMode::Docked;
/// The robot's light before its mission has run [D].
pub const REST_LIGHT: vigil_core::robot::LightMode = vigil_core::robot::LightMode::Off;

/// The robot's state from its body and its mission's last output (None:
/// the mission has not run yet, so the robot is at rest: `REST_MODE`,
/// `REST_LIGHT`, no path, its shutter closed), with `lidar`
/// (mm per ray, or empty). The one mapping `World` and `robot_at_rest` use.
fn robot_state_of(body: &RobotBody, out: Option<&MissionOutput>, lidar: Vec<u16>) -> RobotState {
    RobotState {
        position: [body.pose.x, body.pose.y],
        yaw_rad: body.pose.yaw,
        linear_speed_m_s: body.v,
        neck_m: body.neck_m,
        head_pitch_rad: body.head_pitch,
        mode: out.map(|o| o.mode).unwrap_or(REST_MODE),
        light: out.map(|o| o.body.light).unwrap_or(REST_LIGHT),
        path: out.map(|o| o.path.clone()).unwrap_or_default(),
        battery_pct: body.battery_pct(),
        // The robot tows nothing (walker delivery descoped 2026-11-15): the
        // contract field is deprecated and kept, never dropped (ledger N-41).
        towing: None,
        shutter_open: out.is_some_and(|o| o.body.shutter_open),
        lidar,
    }
}

/// The robot at rest at `pose` as a `World` starts it: a fresh body
/// (`RobotBody::new` with the World's `BodyLimits::default()`: still, its
/// neck at `robot_body::START_NECK_M`, its head at
/// `robot_body::START_HEAD_PITCH_RAD`, its battery at
/// `robot_body::START_CHARGE`) before its mission has run. The state a
/// World reports until its robot's first tick, for those that draw the
/// apartment without running a World (the perception lab).
pub fn robot_at_rest(pose: vigil_nav::Pose2) -> RobotState {
    robot_state_of(&RobotBody::new(pose, BodyLimits::default()), None, Vec::new())
}

/// Where the robot's head radar is before it first measures, from the dock and
/// never a literal: on the robot at rest on its dock (`robot_at_rest`), through
/// the rig the radar follows every step it measures (`World::step_radar`). Its
/// position only; the World aims it at the bed's chest.
pub fn head_radar_start(p: &apartment::Places) -> V3 {
    let pose = vigil_optics::rig::head_radar_pose(&vigil_optics::rig::Mounts::default(), &robot_at_rest(p.robot_dock));
    V3::new(pose.position.x, pose.position.y, pose.position.z)
}

/// The chest of a resident lying in bed at the nominal sleeping place.
pub fn bed_chest(p: &apartment::Places) -> V3 {
    torso(p.in_bed, core::f32::consts::PI, Posture::Lying, p.mattress_m).chest
}

pub struct World {
    setup: AptSetup,
    node_id: String,
    robot_id: String,
    cfg: WorldConfig,
    apt: Apartment,
    robot: RobotBody,
    /// The product: camera perception and radar on the room node, care rules,
    /// the robot's mission and head radar (crate::product).
    bus: Box<dyn ProductBus + Send>,
    /// The care rules' debounced state, as their last reply gave it.
    care_confirmed: Option<PersonState>,
    /// A carer checked in with the resident on the staff app (StaffArrived)
    /// and has not closed the call (Resolved): what the robot knows of staff.
    staff_on_site: bool,
    /// The alarm episode the room node last announced open (kept once it
    /// closes): the one the staff app's commands name.
    episode_key: Option<EpisodeKeyMsg>,
    /// Every record the room node uplinked after a change (CareRep.changed_episodes), at the request's time.
    episode_updates: Vec<(MonoS, EpisodeMsg)>,
    /// Every episode whose call was handed to the home, and whether its fall was too.
    called: Vec<(EpisodeKeyMsg, bool)>,
    /// Calls the room node's records made since `take_calls`.
    calls: Vec<StaffCall>,
    walker: [f32; 2],
    walker_yaw: f32,
    ceiling_radar: RadarChannel,
    robot_radar: RadarChannel,
    /// Fixed radar reflections: the floor beside the bed and the mattress.
    fixed: Vec<Scatterer>,
    last_out: Option<MissionOutput>,
    rec: Recorder,
    /// What moved the walking aid at the previous step (a new kind of move
    /// starts the hands: the reach check), and who moved it this step (the
    /// recording's truth, `ObjectFrame::moved_by`).
    aid_hands: AidMove,
    walker_mover: Option<AidMover>,
    lidar: LidarSim,
    lidar_scene: LidarScene,
    /// The room node's ceiling IR camera (sensor simulation).
    camera: CeilingCamera,
    camera_index: u32,
    /// Everyone's body (vigil-body): what the camera renders and the recording carries.
    bodies: vigil_body::PoseTracker,
    /// The room node's perception (product code, on the bus): its spec and what it last reported.
    perception_spec: PerceptionSpec,
    perceived_state: PersonState,
    perceived_aid_m: Option<f32>,
    /// Its error bound (the walker estimate's), m; None: none known.
    perceived_aid_bound_m: Option<f32>,
    /// Last perceived floor position of the resident, site frame (what the robot is told).
    perceived_resident_pos: [f32; 2],
    /// The resident's head from the same frame as `perceived_resident_pos`,
    /// when it saw them lying on the floor (`PerceptionOut::resident_head_m`),
    /// site frame: the body axis the robot is told.
    perceived_resident_head: Option<[f32; 2]>,
    /// The resident's position in the latest camera frame, site frame; None: not seen in it.
    perceived_resident_now: Option<[f32; 2]>,
    /// The care plan this apartment's room node was provisioned with.
    care_plan: CarePlanMsg,
    perception: Vec<PerceptionFrame>,
    /// How long the node took on each of `perception`'s frames (its measurement, kept apart).
    perception_timing: Vec<FrameTiming>,
    /// The perceived resident state at every change (kept at every detail level).
    perceived_changes: Vec<(f32, PersonState)>,
    /// Robot mode at every change, with the mission's message of that tick.
    robot_modes: Vec<(f32, RobotMode, String)>,
    cost: StepCost,
    sensors: Vec<SensorSpec>,
    /// Wheel encoders to the robot node; its pose estimate back, scored
    /// against the truth (crate::localisation).
    localisation: crate::localisation::LocalisationLink,
    /// The robot's D435 and head camera (crate::robot_sensors), and the
    /// latest depth frame, for the robot node at the next control tick.
    robot_cameras: crate::robot_sensors::RobotCameras,
    pending_depth: Option<vigil_nodes::msg::DepthMsg>,
    /// When the LiDAR scans and the D435 frames are due, on the tick count.
    sensor_ticks: crate::robot_sensors::SensorTicks,
    /// The walking aid where the room node's camera last saw it, site frame (what the robot is told).
    perceived_walker: [f32; 2],
    /// The bound the room node stated with it, m (what the robot is told too).
    perceived_walker_bound: f32,
    /// Robot pose when the last LiDAR scan ended (the start of the next
    /// rotation), and that scan in mm as the product got it (what the
    /// recording keeps).
    last_scan_pose: Option<vigil_nav::Pose2>,
    latest_scan_mm: Vec<u16>,
    /// Every depth verdict the robot gave, with the truth beside it (scoring only).
    depth_verdicts: Vec<crate::robot_sensors::DepthVerdictScore>,
    /// Every errand leg the robot's mission started, with its planned path.
    robot_legs: Vec<RobotLeg>,
    /// The resident's E-Call pendant and the RCU's receiver, once fitted (`fit_pendant`).
    pendant: Option<crate::pendant::WornPendant>,
    /// The aid places the room node was provisioned without their
    /// calibration (a commissioning run only).
    uncalibrated_aid_places: Vec<vigil_contract::UncalibratedAidPlace>,
    /// The site frame the product runs in (`AptSetup::site_from_apartment`):
    /// what the World builds for the product goes out through it, what comes
    /// back for the World's recording and scoring is mapped back.
    site: SiteFrame,
    /// The commissioning message the product was given, as the product's one
    /// constructor made it from the cloud's reply; never changed (R2).
    commissioned: CommissionedMsg,
}

/// The World runs only a layout whose every wall states a construction that
/// fits it (vigil-contract `check_constructions`): its models of wall
/// build-up read nothing else. Panics with the check's message, which names
/// each wall.
pub(crate) fn require_constructions(who: &str, layout: &Layout) {
    if let Err(e) = check_constructions(layout) {
        panic!("{who}: {e}");
    }
}

/// Apartment `id`'s device map reply, from `cfg.device_map_replies`. Panics
/// naming the file when it does not read or has no reply for the apartment.
pub fn commissioning_reply(cfg: &WorldConfig, id: &str) -> DeviceMapReply {
    let path = &cfg.device_map_replies;
    let mut all = vigil_contract::fixtures::read_device_map_replies(path).unwrap_or_else(|e| panic!("{id}: device map replies: {e}"));
    all.remove(id).unwrap_or_else(|| panic!("{id}: {} has no device map reply for it", path.display()))
}

/// R1: the reply's confirmed map is a floor plan, and it is
/// the apartment's `layout` placed by `site` (`SiteFrame::to_site_layout`,
/// its ids prefixed with `id`), to 1e-6 m and 1e-6 rad
/// (`site_frame::floor_plan_difference`). Err: a map that is not a floor plan,
/// a plan that does not read, or the first difference, named.
pub fn check_floor_plan(site: &SiteFrame, layout: &Layout, id: &str, reply: &DeviceMapReply) -> Result<(), String> {
    let m = &reply.map;
    if m.format != FLOOR_PLAN_FORMAT {
        return Err(format!("its confirmed map {} v{} is {:?}, not a floor plan ({FLOOR_PLAN_FORMAT})", m.id, m.version, m.format));
    }
    let plan: Layout = serde_json::from_str(&reply.document).map_err(|e| format!("its confirmed floor plan {} v{} does not read: {e}", m.id, m.version))?;
    match crate::site_frame::floor_plan_difference(&site.to_site_layout(layout, id), &plan) {
        None => Ok(()),
        Some(d) => {
            let pl = site.placement();
            Err(format!(
                "the apartment placed at {:?}, yaw {} rad is not its confirmed floor plan (map {} v{}): the first difference is {d}",
                pl.origin, pl.yaw, m.id, m.version
            ))
        }
    }
}

impl World {
    /// The apartment with the product in this process (vigil_nodes LocalBus).
    pub fn new(cfg: &WorldConfig, setup: AptSetup) -> Self {
        Self::with_bus(cfg, setup, Box::new(LocalBus::default()))
    }

    /// The apartment with the product behind `bus` (e.g. the node processes on QNX).
    pub fn with_bus(cfg: &WorldConfig, setup: AptSetup, mut bus: Box<dyn ProductBus + Send>) -> Self {
        // The entry door's closer is its resident's (`apartment::entry_closer`).
        let apt = apartment::build_for(setup.resident.uses_walking_aid);
        require_constructions(&setup.id, &apt.layout);
        if let Err(e) = vigil_contract::door::check_leaves(&apt.layout) {
            panic!("{}: {e}", setup.id);
        }
        // A hold-open leaf rests by the home's night programme, which the
        // World does not know (`doors_now`): the apartment has none.
        let held: Vec<&str> =
            apt.layout.openings.iter().filter(|o| o.leaf.as_ref().is_some_and(|l| l.closer.rest_rad(false) != l.closer.rest_rad(true))).map(|o| o.id.as_str()).collect();
        assert!(held.is_empty(), "{}: the apartment's leaves {held:?} rest otherwise at night; its World does not know the night programme", setup.id);
        let p = apt.places;
        // The site frame the product runs in, from the caller's placement (R1:
        // no default; R3: a quarter-turn placement or a refusal).
        let site = SiteFrame::new(setup.site_from_apartment).unwrap_or_else(|e| panic!("{}: {e}", setup.id));
        let seed = setup.seed;
        let robot = RobotBody::new(p.robot_dock, BodyLimits::default());
        let chest = bed_chest(&p);
        // The ceiling radar is installed above the bed from the bed alone
        // (vigil_sim::radar_mount), never over where a person happens to lie.
        let radar_mount = crate::radar_link::commissioned_ceiling_radar(&apt.layout).expect("the apartment layout has a bed");
        let ceiling_pose = RadarPose::looking_at(radar_mount.pos, radar_mount.aim);
        let mut ceiling_radar = RadarChannel::new(
            &setup.node_id(),
            ceiling_radar_config(),
            crate::radar_link::ceiling_radar_beam(),
            ceiling_pose,
            seed,
        );
        ceiling_radar.set_mirrors(crate::radar_link::room_mirrors(&apt.layout));
        if cfg.detail == Detail::Full {
            ceiling_radar.set_trace_dt(cfg.frame_dt as f64);
        }
        let robot_pose = RadarPose::looking_at(head_radar_start(&p), chest);
        let mut robot_radar = RadarChannel::new(
            &setup.robot_id(),
            vigil_core::radar::head_radar_config(),
            Beam::on_chip(),
            robot_pose,
            seed + 1,
        );
        robot_radar.set_mirrors(crate::radar_link::room_mirrors(&apt.layout));
        if cfg.detail == Detail::Full {
            robot_radar.set_trace_dt(cfg.frame_dt as f64);
        }
        // A fixed floor reflection beside the bed. It must not follow the person:
        // a moving "floor" would look like motion and attract the presence detector.
        let fixed = vec![
            Scatterer { pos: V3::new(1.0, 1.6, 0.0), rcs_m2: 0.5, reflectivity: 0.3, path_loss: 1.0 },
            Scatterer { pos: V3::new(1.0, 2.6, p.mattress_m as f64), rcs_m2: 0.05, reflectivity: 0.3, path_loss: 1.0 },
        ];
        let lidar = LidarSim::new(seed + 2);
        let lidar_scene = LidarScene::new(&apt.layout);
        // The room node: its ceiling IR camera (sensor simulation) and its
        // perception (product code). There is no fallback without the model.
        let sensors = apartment_sensors(setup.number, &radar_mount);
        let camera = CeilingCamera::new(&apt.layout, &devices::robot_spec(), &sensors, seed + 3, Variation::default())
            .unwrap_or_else(|e| panic!("{}: ceiling camera: {e}", setup.id));
        let mut room = RoomContext::from_layout(&apt.layout, p.standing_at_bed, p.mattress_m);
        // The installation's measured walker bounds at its aid places
        // (commissioning data, like the model). No fallback: measured with
        // another model or at other places, the room node would state no
        // bound for its centroid estimate, and the care rules would take it
        // as exact. A commissioning run still states a measured bound
        // everywhere: the table's own elsewhere bound at a place without a row.
        let bounds_path = &cfg.place_bounds;
        let bounds = crate::place_bounds::PlaceBounds::load(bounds_path).unwrap_or_else(|e| panic!("{}: walker place bounds: {e}", setup.id));
        let model = std::fs::read(&cfg.perception_model).unwrap_or_else(|e| panic!("{}: {}: {e}", setup.id, cfg.perception_model.display()));
        let model_sha256 = vigil_optics::stream::sha256_hex(&model);
        // Commissioning: the rows at the layout's aid places, the elsewhere
        // bound at the others, each of those listed (still never another model's).
        // A table with the standing point's row (D-30's rule 2, K2) is held to
        // that place too (`PlaceBounds::held_places`); any other, to the aid places.
        let held = bounds.held_places(&p);
        let (bounds, uncalibrated_aid_places) = if cfg.commissioning {
            bounds.commissioning(&model_sha256, &held, &setup.id).unwrap_or_else(|problem| {
                panic!(
                    "{}: {} does not hold: {problem}; re-measure it (docs/ROBOT_SENSORS.md, walker place bounds)",
                    setup.id,
                    bounds_path.display()
                )
            })
        } else {
            let problems = bounds.check(&model_sha256, &held.iter().map(|x| x.1).collect::<Vec<_>>());
            assert!(
                problems.is_empty(),
                "{}: {} does not hold: {}; re-measure it (docs/ROBOT_SENSORS.md, walker place bounds)",
                setup.id,
                bounds_path.display(),
                problems.join("; ")
            );
            (bounds, Vec::new())
        };
        // A table's rows for this room alone (D-30's rule 3, N; the deployed table has none) are
        // held to it: each one's place nearest the room's standing point among its aid places and
        // that point. Commissioning drops and lists one that is not; any other run refuses it.
        let (bounds, dropped) = bounds.hold_rooms(&setup.id, &crate::place_bounds::aid_places(&p), p.standing_at_bed);
        let uncalibrated_aid_places = if cfg.commissioning {
            uncalibrated_aid_places.into_iter().chain(dropped).collect()
        } else {
            let places: Vec<String> = dropped.iter().map(|u| format!("{} at {:?}", u.place, u.at)).collect();
            assert!(
                places.is_empty(),
                "{}: {} does not hold: its rows for this room at {} are not nearest the room's standing point; re-measure it (docs/ROBOT_SENSORS.md, walker place bounds)",
                setup.id,
                bounds_path.display(),
                places.join(", ")
            );
            uncalibrated_aid_places
        };
        (room.aid_place_bounds, room.aid_elsewhere_bound_m) = bounds.for_room(&setup.id);
        room.aid_place_gate = bounds.room_gate();
        // Until the camera first sees it, the robot knows the aid where the site
        // map parks it, as far off as the room node's estimates at that place are.
        let site_aid = apt
            .layout
            .furniture
            .iter()
            .find(|f| f.kind == FurnitureKind::Walker)
            .map(|f| f.position)
            .expect("the site map has the walking aid");
        let site_aid_bound = room.aid_bound_at(site_aid).expect("the place bounds give every place a bound");
        // The apartment's commissioning (ledger N-32): the cloud's reply for it
        // (`WorldConfig::device_map_replies`), its floor plan held to this
        // apartment's layout placed in the site frame (R1), and the message
        // the product's one constructor makes of it, which the World never
        // changes (R2).
        let reply = commissioning_reply(cfg, &setup.id);
        check_floor_plan(&site, &apt.layout, &setup.id, &reply).unwrap_or_else(|e| panic!("{}: {e}", setup.id));
        let commissioned = CommissionedMsg::from_reply(&reply);
        // Provision the product: the care rules for this resident's care plan
        // (from power-on state), with the confirmed map's exit zones; the
        // robot's own constants and room view, then its confirmed map; both
        // radar pipelines; and the room node's perception, its setup in the
        // site frame.
        let plan = care_plan(&setup, &commissioned).unwrap_or_else(|e| panic!("{}: the care plan: {e}", setup.id));
        let care = link(bus.care(CareReq::Provision(plan.clone())), "care provision").rep;
        assert!(care.alerts.is_empty() && care.confirmed.is_none(), "product bus: care provision: {care:?}");
        match link(bus.robot(RobotReq::Setup(robot_setup(&apt, &site))), "robot setup").rep {
            RobotRep::Configured => {}
            other => panic!("product bus: robot setup: {other:?}"),
        }
        // A simulated robot never holds silently: its confirmed map is applied, or the run stops.
        match link(bus.robot(RobotReq::Commissioned(commissioned.clone())), "robot commissioned").rep {
            RobotRep::Commissioned(CommissionState::Applied { map_id, version }) if map_id == reply.map.id && version == reply.map.version => {}
            other => panic!("{}: the robot does not apply map {} v{}: {other:?}", setup.id, reply.map.id, reply.map.version),
        }
        // The care plan's consent record to the robot (its video policy).
        let consent = RobotReq::VideoConsent { emergency_video: setup.emergency_video };
        match link(bus.robot(consent), "robot video consent").rep {
            RobotRep::Ack => {}
            other => panic!("product bus: robot video consent: {other:?}"),
        }
        BusRadar { bus: bus.as_mut(), unit: RadarUnit::Ceiling }.configure_for(&ceiling_radar);
        BusRadar { bus: bus.as_mut(), unit: RadarUnit::Robot }.configure_for(&robot_radar);
        let model_on_node = node_model_path(cfg, bus.in_process());
        // Everything the World builds for the room node goes out through the
        // site frame (R2): the camera's calibration, the room context and the
        // exits (the identity rules use them), from the apartment's layout.
        let setup_msg = PerceptionSetup {
            model_path: model_on_node.display().to_string(),
            calibration: site.to_site_calibration(camera.calibration().into()),
            room: site.to_site_room(room.into()),
            exits: vigil_perception::room_exits(&apt.layout, p.standing_at_bed).into_iter().map(|q| site.to_site(q)).collect(),
            // Where the room's own frame lies in the site frame, the one its
            // walker place bounds were measured in (N-55): the placement R1
            // held to the confirmed floor plan above.
            room_frame: site.room_frame(),
        };
        let perception_spec = match link(bus.ceiling(CeilingReq::PerceptionConfigure(setup_msg)), "perception configure").rep {
            CeilingRep::PerceptionConfigured(Ok(spec)) => spec,
            CeilingRep::PerceptionConfigured(Err(e)) => panic!(
                "the room node's perception model is required ({}): {e}; see perception/README.md",
                model_on_node.display()
            ),
            other => panic!("product bus: perception configure: {other:?}"),
        };
        let robot_cameras = crate::robot_sensors::RobotCameras::new(&apt.layout, &devices::robot_spec(), &sensors)
            .unwrap_or_else(|e| panic!("{}: robot cameras: {e}", setup.id));
        let sensor_ticks = crate::robot_sensors::SensorTicks::new(cfg.dt, cfg.frame_dt)
            .unwrap_or_else(|e| panic!("{}: robot sensor schedule: {e}", setup.id));
        // The room node's night insights: its own sleep and behaviour analysis
        // over this run, fed by its perception and breathing as they happen.
        if let Some(ins) = &cfg.insights {
            let msg = InsightsSetupMsg {
                resident_id: setup.resident.id.clone(),
                apartment_id: setup.id.clone(),
                night: ins.night.clone(),
                window_start_s: ins.window_start_s,
                window_end_s: ins.window_end_s,
                clock0_s: vigil_contract::calendar::night_clock(cfg.start_clock_s as f64),
                // The zones staff confirmed, in the site frame (R2).
                zones: commissioned.map.as_ref().map(|m| m.zones.clone()).expect("the robot applied this map"),
                model: ins.model.clone(),
                node_source: setup.node_id(),
                staff_source: STAFF_APP.into(),
                inputs: ins.inputs.clone(),
                notes: Vec::new(),
            };
            match link(bus.ceiling(CeilingReq::InsightsConfigure(msg)), "insights configure").rep {
                CeilingRep::InsightsConfigured(Ok(())) => {}
                CeilingRep::InsightsConfigured(Err(e)) => panic!("{}: room-node insights: {e}", setup.id),
                other => panic!("product bus: insights configure: unexpected reply {other:?}"),
            }
        }
        World {
            robot_cameras,
            pending_depth: None,
            sensor_ticks,
            // What the robot is told of the room node's view is in the site frame (R4).
            perceived_walker: site.to_site(site_aid),
            perceived_walker_bound: site_aid_bound,
            last_scan_pose: None,
            latest_scan_mm: Vec::new(),
            depth_verdicts: Vec::new(),
            robot_legs: Vec::new(),
            pendant: None,
            node_id: setup.node_id(),
            robot_id: setup.robot_id(),
            camera,
            camera_index: 0,
            bodies: vigil_body::PoseTracker::new(),
            perception_spec,
            // The product's power-on assumption: the resident is in bed.
            perceived_state: PersonState::LyingInBed,
            perceived_aid_m: None,
            perceived_aid_bound_m: None,
            perceived_resident_pos: site.to_site(p.in_bed),
            perceived_resident_head: None,
            perceived_resident_now: None,
            care_plan: plan,
            perception: Vec::new(),
            perception_timing: Vec::new(),
            perceived_changes: vec![(0.0, PersonState::LyingInBed)],
            robot_modes: vec![(0.0, REST_MODE, "docked at power-on".into())],
            cost: StepCost::default(),
            bus,
            care_confirmed: None,
            staff_on_site: false,
            episode_key: None,
            episode_updates: Vec::new(),
            called: Vec::new(),
            calls: Vec::new(),
            walker: [setup.walker_start.x, setup.walker_start.y],
            walker_yaw: setup.walker_start.yaw,
            rec: Recorder { resident_id: setup.resident.id.clone(), ..Recorder::default() },
            cfg: cfg.clone(),
            apt,
            robot,
            ceiling_radar,
            robot_radar,
            fixed,
            last_out: None,
            aid_hands: AidMove::Rest,
            walker_mover: None,
            lidar,
            lidar_scene,
            sensors,
            setup,
            localisation: crate::localisation::LocalisationLink::new(seed + 11),
            uncalibrated_aid_places,
            site,
            commissioned,
        }
    }

    pub fn setup(&self) -> &AptSetup {
        &self.setup
    }

    /// The aid places the room node runs without their calibration
    /// (`WorldConfig::commissioning`; empty for every other run).
    pub fn uncalibrated_aid_places(&self) -> &[vigil_contract::UncalibratedAidPlace] {
        &self.uncalibrated_aid_places
    }

    /// The care plan the room node was provisioned with (`care_plan`), in the site frame.
    pub fn provisioned_plan(&self) -> &CarePlanMsg {
        &self.care_plan
    }

    /// The commissioning message the product was given:
    /// `CommissionedMsg::from_reply` on the apartment's reply.
    pub fn commissioned(&self) -> &CommissionedMsg {
        &self.commissioned
    }

    /// The site frame the World maps the product's data through.
    pub fn site_frame(&self) -> &SiteFrame {
        &self.site
    }

    /// The standard apartment this world runs in (its own frame).
    pub fn apartment(&self) -> &Apartment {
        &self.apt
    }

    /// Every door leaf's angle now: the ones `now` hands over (the bathroom
    /// door, the entry door, which people move), then every other leaf of
    /// the layout with a rest angle at it (vigil-contract `door::rest_rad`:
    /// the latched patio door closed). A leaf without one that `now` does
    /// not hand over has no angle, and so no leaf in the frame. The
    /// apartment has no hold-open leaf (refused at load: the home's night
    /// programme is not the World's to know), so its rests are the same by
    /// day and at night.
    pub fn doors_now(&self, now: &AptNow) -> Vec<DoorFrame> {
        doors_at_rest(&self.apt.layout, &now.doors, false)
    }

    /// The robot's LiDAR spins only while the robot is out of its dock [D]:
    /// the mission uses scans for speed and separation while it moves, and
    /// a docked robot saves the motor and the C1's 230 mA (hardware/robot/BOM.md).
    fn lidar_on(&self) -> bool {
        self.last_out.as_ref().is_some_and(|o| o.mode != RobotMode::Docked)
    }

    /// Walking aid to the standing point at the bed, metres.
    pub fn aid_distance(&self) -> f32 {
        dist(self.walker, self.apt.places.standing_at_bed)
    }

    /// The aid is within the resident's reach of the bed edge.
    pub fn aid_within_reach(&self) -> bool {
        self.aid_distance() <= AID_REACH_M
    }

    /// The aid is within reach of someone standing up at `p` (apartment frame).
    pub fn aid_within_reach_from(&self, p: [f32; 2]) -> bool {
        dist(self.walker, p) <= AID_REACH_M
    }

    /// What the room node's perception last reported for the resident.
    pub fn perceived_state(&self) -> PersonState {
        self.perceived_state
    }

    /// The walking aid's pose (apartment frame).
    pub fn walker(&self) -> ([f32; 2], f32) {
        (self.walker, self.walker_yaw)
    }

    /// The walking aid's pose (apartment frame).
    pub fn walker_pose(&self) -> Pose2 {
        Pose2 { x: self.walker[0], y: self.walker[1], yaw: self.walker_yaw }
    }

    /// Who moved the walking aid in the last physics step (None: at rest), as
    /// the recording keeps it (`ObjectFrame::moved_by`).
    pub fn walker_mover(&self) -> Option<AidMover> {
        self.walker_mover
    }

    /// Is the walking aid at `target`, within `tol_m` and `tol_rad` (a
    /// resident or carer waits on it before the next move: `AID_AT_M`,
    /// `AID_AT_RAD`)?
    pub fn aid_at(&self, target: Pose2, tol_m: f32, tol_rad: f32) -> bool {
        dist(self.walker, [target.x, target.y]) <= tol_m && vigil_nav::geom::wrap(self.walker_yaw - target.yaw).abs() <= tol_rad
    }

    /// Events recorded so far (care rules, robot, staff app).
    pub fn events(&self) -> &[CareEvent] {
        &self.rec.events
    }

    /// Breathing estimates so far (both radars).
    pub fn breathing(&self) -> &[BreathingSample] {
        &self.rec.breathing
    }

    /// The room node's perceived resident state at every change, (t, state),
    /// from its power-on assumption (in bed) at t = 0.
    pub fn perceived_changes(&self) -> &[(f32, PersonState)] {
        &self.perceived_changes
    }

    /// The robot's mode at every change: (t, mode, the mission's message).
    pub fn robot_modes(&self) -> &[(f32, RobotMode, String)] {
        &self.robot_modes
    }

    /// Where this apartment's simulation time went so far (thread time).
    pub fn cost(&self) -> &StepCost {
        &self.cost
    }

    /// A room-node camera frame, part 1: the scene the ceiling camera sees
    /// now. Part 2 renders every apartment's scene in one batch
    /// (`render_cameras`); part 3 is `camera_frame`.
    pub fn camera_scene(&mut self, t: f32, now: &AptNow) -> Scene {
        let (t0, c0) = (Instant::now(), thread_cpu_time());
        let frame = WorldFrame {
            t,
            people: self.people_now(t, now),
            robot: self.robot_state(Vec::new()),
            objects: self.object_frames(),
            room_light: 0.0,
            doors: self.doors_now(now),
        };
        let scene = self.camera.frame_scene(&frame);
        self.cost.camera_render += t0.elapsed();
        self.cost.camera_cpu += thread_cpu_time() - c0;
        scene
    }

    /// A room-node camera frame, part 3, from the rendered image: the
    /// camera's sensor (noise, exposure, ADC), then the product's perception
    /// on the room node, over the bus.
    pub fn camera_frame(&mut self, t: f32, now: &AptNow, image: Image) {
        let (t0, c0) = (Instant::now(), thread_cpu_time());
        let capture = self.camera.expose(image, self.camera_index);
        self.camera_index += 1;
        let (t1, c1) = (Instant::now(), thread_cpu_time());
        self.cost.camera_render += t1 - t0;
        self.cost.camera_cpu += c1 - c0;
        let req = CeilingReq::Camera { t, pixels: capture.pixels };
        let out = match link(self.bus.ceiling(req), "camera frame").rep {
            CeilingRep::Camera(r) => {
                r.unwrap_or_else(|e| panic!("{}: room-node perception failed at t = {t:.1} s: {e}", self.setup.id))
            }
            other => panic!("product bus: camera frame: unexpected reply {other:?}"),
        };
        self.cost.perception += t1.elapsed();
        self.cost.perception_cpu += thread_cpu_time() - c1;
        self.cost.inferences += 1;
        let mut estimate = out.frame;
        if estimate.resident_state != self.perceived_state {
            self.perceived_changes.push((t, estimate.resident_state));
        }
        self.perceived_state = estimate.resident_state;
        self.perceived_aid_m = out.aid_distance_m;
        self.perceived_aid_bound_m = out.aid_distance_bound_m;
        self.perceived_resident_now =
            estimate.people.iter().find(|p| p.role == vigil_core::state::Role::Resident).and_then(|p| p.position);
        if let Some(pos) = self.perceived_resident_now {
            self.perceived_resident_pos = pos;
            self.perceived_resident_head = out.resident_head_m;
        }
        if let Some((pos, bound)) = estimate.walker.as_ref().and_then(|w| w.position.map(|p| (p, w.position_error_m))) {
            self.perceived_walker = pos;
            // A position stated without a bound is unbounded, as far as the robot knows.
            self.perceived_walker_bound = bound.unwrap_or(f32::INFINITY);
        }
        if self.cfg.detail == Detail::Full {
            // Scoring only: the truth is recorded beside the estimate, never fed back.
            estimate.truth_state = Some(now.truth_state());
            self.perception_timing.push(FrameTiming { t: estimate.t, latency_ms: out.latency_ms });
            // Recorded in the apartment's frame, as every recording is (R5).
            self.perception.push(self.site.to_apartment_perception(estimate));
        }
    }

    /// For world-level tests that start at a moment (vigil-wing
    /// tests/fall_response_detail.rs): the room node's camera output scripted, in place
    /// of rendering its camera and running its perception (`camera_frame`).
    /// What it sets is what `camera_frame` sets from the perception's reply,
    /// so the care rules and the robot get it over the bus as in a night;
    /// everything else (the robot's LiDAR and D435, its localisation, the
    /// safety controller) runs as in a night. `resident` and `walker` are in
    /// the apartment's frame; the room node's output is the site frame's, so
    /// they go out through it (R4). A scripted frame reports no head (no body
    /// axis: the robot plans its standoff without one).
    pub fn perceive_scripted(&mut self, t: f32, state: PersonState, resident: [f32; 2], walker: [f32; 2], walker_bound_m: f32, aid_distance_m: f32) {
        if state != self.perceived_state {
            self.perceived_changes.push((t, state));
        }
        let (resident, walker) = (self.site.to_site(resident), self.site.to_site(walker));
        self.perceived_state = state;
        self.perceived_aid_m = Some(aid_distance_m);
        self.perceived_aid_bound_m = Some(walker_bound_m);
        self.perceived_resident_now = Some(resident);
        self.perceived_resident_pos = resident;
        self.perceived_resident_head = None;
        self.perceived_walker = walker;
        self.perceived_walker_bound = walker_bound_m;
    }

    /// The room node's care rules on what its camera perceived. Returns the
    /// alerts raised (already recorded and sent to the robot); the calls to
    /// staff their episodes made are in `take_calls`.
    pub fn step_care(&mut self, t: f32) -> Vec<Alert> {
        let t0 = Instant::now();
        let alerts = self.care_tick(t);
        self.cost.care += t0.elapsed();
        alerts
    }

    fn care_tick(&mut self, t: f32) -> Vec<Alert> {
        let obs = ObservationMsg {
            t: MonoS::from_f32(t),
            clock_s: self.cfg.start_clock_s + t,
            // What the room node's camera perceived, never the simulator's truth.
            state: self.perceived_state,
            aid_distance_m: self.perceived_aid_m,
            aid_distance_bound_m: self.perceived_aid_bound_m,
            resident_pos: self.perceived_resident_now,
        };
        let care = link(self.bus.care(CareReq::Observe(obs)), "care observe").rep;
        self.care_confirmed = care.confirmed;
        if care.open_episode.is_some() {
            self.episode_key = care.open_episode;
        }
        self.records(MonoS::from_f32(t), care.changed_episodes);
        let mut raised = Vec::new();
        for msg in care.alerts {
            let a = Alert::from(msg.clone());
            match link(self.bus.robot(RobotReq::Alert(msg)), "robot alert").rep {
                RobotRep::Ack => {}
                other => panic!("product bus: robot alert: {other:?}"),
            }
            let node = self.node_id.clone();
            self.rec.event(a.t.secs() as f32, a.kind, a.severity, &node, &a.message, a.state);
            raised.push(a);
        }
        raised
    }

    /// The World's time at physics step `tick`, s: `tick as f32 * dt`, the
    /// time its callers step it at (vigil-wing `WingSim::run`).
    pub fn tick_time(&self, tick: u64) -> f32 {
        tick as f32 * self.cfg.dt
    }

    /// One robot control tick, at physics step `tick`: the latest LiDAR scan
    /// and depth frame for speed and separation (while out of the dock), then
    /// the mission on what the robot knows. The scans are due on the tick
    /// count (crate::robot_sensors::SensorTicks), so the caller's control
    /// period must divide the scan period (vigil-wing's tests hold it).
    pub fn step_mission(&mut self, tick: u64, now: &AptNow) {
        let t0 = Instant::now();
        self.mission_tick(tick, now);
        self.cost.mission += t0.elapsed();
    }

    fn mission_tick(&mut self, tick: u64, now: &AptNow) {
        let t = self.tick_time(tick);
        // No pose: the robot drives on its own estimate (ledger N-33).
        let view = ViewMsg {
            t,
            // The resident's position as the room node last perceived it.
            resident_pos: self.perceived_resident_pos,
            resident_state: self.care_confirmed,
            // The aid where the room node's camera last saw it.
            walker_pos: self.perceived_walker,
            walker_bound_m: self.perceived_walker_bound,
            // What the staff app has told the product: a carer checked in
            // with the resident and has not closed the call yet.
            staff_present: self.staff_on_site,
            // Their head from the same frame, when it saw them lying on the floor.
            resident_head_pos: self.perceived_resident_head,
        };
        // A LiDAR scan when the C1 completes a rotation (10 Hz), each ray from
        // the robot's pose at its own instant (crate::robot_sensors::moving_scan).
        if !self.lidar_on() {
            self.last_scan_pose = None;
        } else if self.sensor_ticks.lidar_due(tick) {
            let obstacles = self.lidar_scene.obstacles_with_doors(&now.people, &self.object_frames(), &self.doors_now(now));
            let to = self.robot.pose;
            let from = self.last_scan_pose.unwrap_or(to);
            let scan = crate::robot_sensors::moving_scan(&mut self.lidar, from, to, devices::LIDAR_MOUNT_M as f64, &obstacles);
            self.last_scan_pose = Some(to);
            self.latest_scan_mm = lidar_model::to_mm(&scan.iter().map(|r| r.map(f64::from)).collect::<Vec<_>>());
            let scan = RobotReq::Scan { ranges_m: scan, step_deg: lidar_model::ANGLE_STEP_DEG as f32 };
            match link(self.bus.robot(scan), "robot scan").rep {
                RobotRep::Ack => {}
                other => panic!("product bus: robot scan: {other:?}"),
            }
        }
        // The depth camera's latest frame (crate::robot_sensors).
        if let Some(d) = self.pending_depth.take() {
            match link(self.bus.robot(RobotReq::Depth(d)), "robot depth").rep {
                RobotRep::Ack => {}
                other => panic!("product bus: robot depth: {other:?}"),
            }
        }
        // The safety controller's latest status frame (its state and stop
        // reason), as the robot node's link to it delivers it.
        if let Some(status) = self.robot.link.last_status().copied() {
            match link(self.bus.robot(RobotReq::Safety(status.into())), "robot safety").rep {
                RobotRep::Ack => {}
                other => panic!("product bus: robot safety: {other:?}"),
            }
        }
        let out: MissionOutput = match link(self.bus.robot(RobotReq::Tick(view)), "robot tick").rep {
            RobotRep::Tick(tick) => tick.into(),
            other => panic!("product bus: robot tick: {other:?}"),
        };
        let robot = self.robot_id.clone();
        for (k, s, m) in &out.events {
            self.rec.event(t, *k, *s, &robot, m, None);
            self.respond(t, *k, &robot);
        }
        if let Some(l) = out.leg_started {
            let leg = match l.leg {
                vigil_robot::mission::ErrandLeg::Fall => RobotLegKind::Fall,
            };
            self.robot_legs.push(RobotLeg { t, leg, planned_m: l.planned_m });
        }
        if self.robot_modes.last().map(|m| m.1) != Some(out.mode) {
            let note = out.events.last().map(|e| e.2.clone()).unwrap_or_else(|| format!("{:?}", out.mode));
            self.robot_modes.push((t, out.mode, note));
        }
        // The robot's depth verdict on a reported fall goes to the care rules.
        if let Some(check) = out.depth_check {
            // Scoring only: the truth is kept beside the verdict, never fed back.
            self.depth_verdicts.push(crate::robot_sensors::DepthVerdictScore {
                t: check.t,
                on_floor: check.on_floor,
                top_m: check.top_m,
                range_m: check.range_m,
                frames: check.frames,
                staff_present: check.staff_present,
                truth_state: now.truth_state(),
                truth_on_floor: now.resident.inside && now.resident.on_floor,
            });
            for a in crate::robot_sensors::forward_check(self.bus.as_mut(), check.into()) {
                let a = Alert::from(a);
                let t = a.t.secs() as f32;
                self.rec.event(t, a.kind, a.severity, &robot, &a.message, a.state);
                self.respond(t, a.kind, &robot);
            }
        }
        self.last_out = Some(out);
    }

    /// Every physics step, at tick `tick`: the robot body follows its
    /// commands, the walking aid moves with whoever has it, both radars
    /// sweep, and the robot's D435 takes its frame when one is due.
    pub fn step_physics(&mut self, tick: u64, now: &AptNow) {
        let t = self.tick_time(tick);
        let t0 = Instant::now();
        self.step_robot_body(t);
        self.step_objects(&now.resident);
        let t1 = Instant::now();
        self.step_radar(t, &now.resident);
        self.cost.robot_and_objects += t1 - t0;
        self.cost.radar += t1.elapsed();
        // Bodies follow every physics step (walk phase, cross-fades, IK).
        let t2 = Instant::now();
        let people = self.people_now(t, now);
        self.cost.bodies += t2.elapsed();
        let doors = self.doors_now(now);
        self.step_depth(tick, t, people, &doors);
    }

    /// The robot's D435 frame at `tick`, when one is due and the camera is on,
    /// for the robot node at its next control tick. It is taken at every
    /// detail level: what a run keeps must not change what the robot sees.
    /// At full detail the recording keeps this very state (`record_frame` at
    /// the same tick), so the frame renders again offline from the recording
    /// (`RobotCameras::from_recording`).
    fn step_depth(&mut self, tick: u64, t: f32, people: Vec<PersonFrame>, doors: &[DoorFrame]) {
        let Some(index) = self.sensor_ticks.depth_index(tick) else { return };
        let robot = self.robot_state(Vec::new());
        if !crate::robot_sensors::depth_on(&robot) {
            return;
        }
        let t0 = Instant::now();
        let frame = WorldFrame { t, people, robot, objects: self.object_frames(), room_light: 0.0, doors: doors.to_vec() };
        if let Some(f) = self.robot_cameras.depth(&frame, index) {
            self.pending_depth = Some(crate::robot_sensors::depth_msg(t, &f));
        }
        self.cost.depth_render += t0.elapsed();
    }

    /// Everyone inside now wearing their body (vigil-body), advanced to `t`
    /// (idempotent at one time), the resident's hands on the walker grips
    /// while they push it.
    fn people_now(&mut self, t: f32, now: &AptNow) -> Vec<PersonFrame> {
        let grips = if now.resident.aid == AidMove::Grip {
            self.apt.layout.furniture.iter().find(|f| f.kind == vigil_contract::FurnitureKind::Walker).map(|f| {
                vigil_optics::furniture::walker_grips(f, self.walker, self.walker_yaw)
                    .map(|g| [g.x as f32, g.y as f32, g.z as f32])
            })
        } else {
            None
        };
        self.bodies.advance(t, &now.people, |p| vigil_body::Contacts {
            grips: if p.role == vigil_core::state::Role::Resident { grips } else { None },
        });
        self.bodies.dressed(&now.people)
    }

    fn step_robot_body(&mut self, t: f32) {
        let (cmd, neck, pitch) = match &self.last_out {
            Some(o) => (o.cmd, o.body.neck_m, o.body.head_pitch_rad),
            None => (VelocityCommand::default(), 0.7, -0.3),
        };
        // The bumper meets the walking aid where it truly is.
        (self.robot.surroundings.circles, self.robot.surroundings.moving) = walker_bumper_parts(self.walker, self.walker_yaw);
        self.robot.step(cmd, neck, pitch, self.cfg.dt);
        // The wheel encoders' reading to the robot node, which drives on its
        // own localisation (D-22: no true pose to the mission); its estimate,
        // in the site frame, is scored in the apartment's (R5).
        self.localisation.step(self.bus.as_mut(), t, &self.robot, self.cfg.dt, &self.site);
    }

    /// The robot's localisation error so far (its estimate vs the truth; scoring only).
    /// The robot's depth verdicts so far, with the truth beside each (scoring only).
    pub fn depth_verdicts(&self) -> &[crate::robot_sensors::DepthVerdictScore] {
        &self.depth_verdicts
    }

    /// Every errand leg the robot's mission started, with its planned path.
    pub fn robot_legs(&self) -> &[RobotLeg] {
        &self.robot_legs
    }

    /// The apartment recording's frames so far (full detail; none at log detail).
    pub fn frames(&self) -> &[WorldFrame] {
        &self.rec.frames
    }

    pub fn localisation(&self) -> crate::localisation::LocalisationSummary {
        self.localisation.summary()
    }

    /// The walking aid moves only while someone carries it, by at most its
    /// mover's bound per tick, and is put down where it is let go (#79). The
    /// robot never couples to it: no hitch kit is fitted to residents'
    /// walkers since the 2026-11-15 descope, and what the robot's bumper
    /// meets of it is its own surface (`walker_bumper_parts`). A resident
    /// takes hold, or starts a seated hand move, only within `AID_REACH_M`
    /// of the walker, and a carer carries it only within that reach of it:
    /// vigil-wing issues no other move, so one is a bug and stops the run.
    fn step_objects(&mut self, r: &ResidentNow) {
        self.walker_mover = None;
        let starts = std::mem::discriminant(&r.aid) != std::mem::discriminant(&self.aid_hands);
        self.aid_hands = r.aid;
        let id = &self.setup.id;
        let away = |p: [f32; 2]| dist(self.walker, p);
        let (to, v, mover) = match r.aid {
            AidMove::Rest => return,
            AidMove::Grip => {
                assert!(!starts || away(r.pos) <= AID_REACH_M, "{id}: the resident takes hold of the walking aid {:.2} m away, beyond reach", away(r.pos));
                let (s, c) = r.yaw.sin_cos();
                let grip = Pose2 { x: r.pos[0] + GRIP_OFFSET_M * c, y: r.pos[1] + GRIP_OFFSET_M * s, yaw: r.yaw };
                (grip, v_carry(r.walk_speed_m_s), AidMover::Grip)
            }
            AidMove::Hand { to, speed_m_s } => {
                assert!(speed_m_s <= v_carry(r.walk_speed_m_s), "{id}: a seated hand move at {speed_m_s} m/s, over the resident's carrying bound");
                assert!(!starts || away(r.pos) <= AID_REACH_M, "{id}: the resident reaches for the walking aid {:.2} m away, beyond reach", away(r.pos));
                (to, speed_m_s, AidMover::Hand)
            }
            AidMove::Carer { carer, grip } => {
                assert!(away(carer) <= AID_REACH_M, "{id}: a carer carries the walking aid {:.2} m away, beyond reach", away(carer));
                (grip, v_staff_carry(), AidMover::Carer)
            }
        };
        (self.walker, self.walker_yaw) = step_toward(self.walker, self.walker_yaw, to, v, self.cfg.dt);
        self.walker_mover = Some(mover);
    }

    fn step_radar(&mut self, t: f32, r: &ResidentNow) {
        let in_bed = matches!(r.state, PersonState::LyingInBed | PersonState::SittingInBed);
        let cover = if in_bed { 0.5 } else { 1.0 };
        let scene = WorldRadarScene {
            torso: r.torso,
            breathing: r.breathing,
            t_ref: t as f64,
            cover_loss: cover,
            fixed: self.fixed.clone(),
            // Only a person in this apartment reflects here. The radar scene has
            // no walls, so a chest in the bathroom scatters too.
            person_present: r.inside,
        };
        let truth = r.breathing.mean_rate_bpm(t as f64 - 20.0, t as f64) as f32;
        let resident_id = self.setup.resident.id.clone();
        let mut ceiling_dsp = BusRadar { bus: self.bus.as_mut(), unit: RadarUnit::Ceiling };
        // The product reports only estimates its gate passes (vigil-radar); the
        // radar trace keeps every estimate with its flag and IQ-measured SNR.
        if let Some(e) = self.ceiling_radar.step(t as f64, &scene, &mut ceiling_dsp).filter(|e| e.reportable()) {
            let snr = self.ceiling_radar.snr_db(r.torso.chest, cover) as f32;
            self.rec.breathing.push(BreathingSample {
                t,
                resident_id: resident_id.clone(),
                source: self.node_id.clone(),
                rate_bpm: e.rate_bpm,
                truth_bpm: truth,
                quality: e.quality,
                distance_m: e.distance_m,
                snr_db: snr,
            });
        }
        // Head radar: measures when the mission asks for it, along the head's
        // actual boresight (the mission pitches the head at where the room node
        // sees the person; the true chest may be off-axis: the SNR shows it).
        let target = self.last_out.as_ref().and_then(|o| o.radar_target);
        // The head's pose from the robot as it is now (before the bus is borrowed below).
        let head_pose = target
            .map(|_| vigil_optics::rig::head_radar_pose(&vigil_optics::rig::Mounts::default(), &self.robot_state(Vec::new())));
        let mut head_dsp = BusRadar { bus: self.bus.as_mut(), unit: RadarUnit::Robot };
        self.robot_radar.set_active(target.is_some(), t as f64, &mut head_dsp);
        if let Some(pose) = head_pose {
            let (p, a) = (pose.position, pose.axis);
            self.robot_radar.set_pose(V3::new(p.x, p.y, p.z), V3::new(p.x + a.x, p.y + a.y, p.z + a.z));
            if let Some(e) = self.robot_radar.step(t as f64, &scene, &mut head_dsp).filter(|e| e.reportable()) {
                let snr = self.robot_radar.snr_db(r.torso.chest, cover) as f32;
                self.rec.breathing.push(BreathingSample {
                    t,
                    resident_id,
                    source: self.robot_id.clone(),
                    rate_bpm: e.rate_bpm,
                    truth_bpm: truth,
                    quality: e.quality,
                    distance_m: e.distance_m,
                    snr_db: snr,
                });
                // The breathing-check event is the robot's own (vigil-robot
                // MissionManager::observe_breathing, in the robot node).
            }
        }
    }

    /// The robot's response events reach the room node's open episode (as
    /// the host forwards them on the device); one no alarm takes may come back
    /// as a technical notice.
    fn respond(&mut self, t: f32, kind: EventKind, source: &str) {
        if vigil_care::is_response(kind) {
            let msg = EpisodeResponseMsg { t: MonoS::from_f32(t), kind, source: source.to_string() };
            let rep = link(self.bus.care(CareReq::Response(msg)), "care robot response").rep;
            self.records(MonoS::from_f32(t), rep.changed_episodes);
            // A response no alarm takes that needs staff (a safety stop) comes back as
            // the node's technical notice (vigil_care::notices): logged as the
            // node's event, as the node uplinks it. The robot is not sent it:
            // the notice is about the robot.
            let node = self.node_id.clone();
            for a in rep.alerts.into_iter().map(Alert::from) {
                self.rec.event(a.t.secs() as f32, a.kind, a.severity, &node, &a.message, a.state);
            }
        }
    }

    /// Put the resident's E-Call pendant on at `t`, paired with the
    /// apartment's receiver at its dock before then (onboarding, with the
    /// carrier calibration: crate::pendant::WornPendant::fit). Until then the
    /// World has no pendant, and nothing below may be called.
    pub fn fit_pendant(&mut self, t: f32, install: crate::pendant::PendantInstall) {
        assert!(self.pendant.is_none(), "{}: the pendant is fitted already", self.setup.id);
        let p = crate::pendant::WornPendant::fit(&self.setup, install, t as f64).unwrap_or_else(|e| panic!("{}: E-Call pendant: {e}", self.setup.id));
        self.pendant = Some(p);
    }

    fn worn_pendant(&mut self) -> &mut crate::pendant::WornPendant {
        match self.pendant.as_mut() {
            Some(p) => p,
            None => panic!("{}: no pendant fitted (World::fit_pendant)", self.setup.id),
        }
    }

    /// The en-suite door at the step `now` describes, from the angle the home
    /// hands for the apartment's varied leaf (crate::pendant::ensuite_door_state).
    /// The home hands every leaf people move (`AptNow::doors`), so a step
    /// without that leaf's angle is a fault, not a door state.
    fn ensuite_door_now(&self, now: &AptNow) -> EnsuiteDoor {
        crate::pendant::ensuite_door_state(&self.apt.layout, &now.doors).unwrap_or_else(|| {
            panic!("{}: no angle for the en-suite's leaf at this step (AptNow::doors, the leaves people move)", self.setup.id)
        })
    }

    /// The resident presses their pendant at `t`. Its frame goes on air at
    /// once; its retries come from `step_pendant`. Each transmission goes over
    /// the channel set the en-suite door selects at its own step. Returns the
    /// alerts the care rules raised on what got through (an E-Call alarm when
    /// it did), already recorded, so the home can call staff as for `step_care`.
    pub fn press_pendant(&mut self, t: f32, now: &AptNow) -> Vec<Alert> {
        let door = self.ensuite_door_now(now);
        let p = self.worn_pendant();
        let mut events = p.step(t as f64, &now.resident, door);
        events.extend(p.press(t as f64, &now.resident, door));
        self.ecall_to_care(events)
    }

    /// The pendant's and the RCU bridge's E-Call timers up to `t`: the
    /// pendant's retries, give-up and 10-minute check-ins, each over the link
    /// from where the resident is now and the channel set the en-suite door
    /// selects now, and the bridge's supervision tick (a pendant not heard for
    /// 32 min is reported). A night that fits the pendant calls this every step
    /// from the fitting on. Returns the alerts raised, as `press_pendant`.
    pub fn step_pendant(&mut self, t: f32, now: &AptNow) -> Vec<Alert> {
        let door = self.ensuite_door_now(now);
        let events = self.worn_pendant().step(t as f64, &now.resident, door);
        self.ecall_to_care(events)
    }

    /// The fitted pendant (its pairing, units, link budget and frames on air), if any.
    pub fn pendant(&self) -> Option<&crate::pendant::WornPendant> {
        self.pendant.as_ref()
    }

    /// Every press of the pendant so far, with how each transmission fared
    /// (scoring only; the night log's NightTruth::pendant_presses).
    pub fn pendant_presses(&self) -> &[PendantPress] {
        self.pendant.as_ref().map_or(&[], |p| p.presses())
    }

    /// What the RCU's E-Call bridge hands its care worker, to the care rules
    /// over the product bus (vigil-nodes ecall_modem: on the RCU the worker
    /// sends each event as `CareReq::Device` and their reply to the site link;
    /// here the reply is recorded as the room node's). The robot is not told:
    /// the RCU's bridge does not tell it either.
    fn ecall_to_care(&mut self, events: Vec<vigil_ecall::receiver::ECallEvent>) -> Vec<Alert> {
        let t0 = Instant::now();
        let mut raised = Vec::new();
        for e in events {
            let event = e.device_event();
            let t = event.t();
            let care = link(self.bus.care(CareReq::Device(event)), "care e-call event").rep;
            if care.open_episode.is_some() {
                self.episode_key = care.open_episode;
            }
            self.records(t, care.changed_episodes);
            let node = self.node_id.clone();
            for a in care.alerts.into_iter().map(Alert::from) {
                self.rec.event(a.t.secs() as f32, a.kind, a.severity, &node, &a.message, a.state);
                raised.push(a);
            }
        }
        self.cost.care += t0.elapsed();
        raised
    }

    /// Each of the apartment's exits and whether an installed room node sees
    /// it, which the door rule (AtApartmentDoor, LeftApartment) at that exit
    /// needs, for scoring. The exit is the product's, in the site frame: its
    /// confirmed map's ApartmentExit zone (`commissioned`), the very polygon
    /// the provisioned plan's door rule runs on (`care_plan`), so a door alert
    /// of the rules on site-frame truth is at one of them by the rule's own
    /// test. It keeps its door's id, the layout's exit zone (`exit_zones`) it
    /// is, placed in the site frame within R1's tolerance; any other pairing
    /// stops the World, naming the apartment and the exit. The camera is
    /// asked on that layout zone, in the World's frame. The bedroom node does
    /// not see the entry door's (camera_node's coverage test): that takes a
    /// living-room node (N-01).
    pub fn exits_seen(&self) -> Vec<(Zone, bool)> {
        let id = &self.setup.id;
        let map = self.commissioned.map.as_ref().unwrap_or_else(|e| panic!("{id}: no confirmed map to score its exits by: {e}"));
        let confirmed: Vec<&Zone> = map.zones.iter().filter(|z| z.kind == ZoneKind::ApartmentExit).collect();
        let doors = exit_zones(&self.apt);
        let ids: Vec<&str> = doors.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(confirmed.len(), doors.len(), "{id}: its confirmed map has {} exit zones, its layout {ids:?}", confirmed.len());
        let placed = |d: &Zone, z: &Zone| {
            let p = self.site.to_site_polygon(&d.polygon);
            p.len() == z.polygon.len()
                && p.iter().zip(&z.polygon).all(|(a, b)| (0..2).all(|k| (a[k] as f64 - b[k] as f64).abs() <= crate::site_frame::R1_TOL_M))
        };
        let mut used = vec![false; confirmed.len()];
        doors
            .iter()
            .map(|d| {
                let at: Vec<usize> = (0..confirmed.len()).filter(|&k| placed(d, confirmed[k])).collect();
                let k = match at[..] {
                    [k] if !used[k] => k,
                    _ => panic!(
                        "{id}: exit {} placed in the site frame is not exactly one of its confirmed map's exit zones within {} m (matches {at:?} of {})",
                        d.id,
                        crate::site_frame::R1_TOL_M,
                        confirmed.len()
                    ),
                };
                used[k] = true;
                let seen = self.camera.sees_any(&d.polygon, EXIT_ZONE_VIEW_HEIGHT_M);
                (Zone { id: d.id.clone(), kind: ZoneKind::ApartmentExit, polygon: confirmed[k].polygon.clone() }, seen)
            })
            .collect()
    }

    /// The alarm episode the room node last announced open (it stays the
    /// latest once closed).
    pub fn episode_key(&self) -> Option<EpisodeKeyMsg> {
        self.episode_key
    }

    /// The records the room node uplinked after a request at `t`: kept, and
    /// each episode that newly called staff (or whose call newly raised a
    /// fall) handed to the home's staff (`take_calls`).
    fn records(&mut self, t: MonoS, changed: Vec<EpisodeMsg>) {
        for e in &changed {
            let Some(call) = e.call else { continue };
            let episode = EpisodeKeyMsg { boot: e.boot, nonce: e.boot_nonce, id: e.id };
            let fell = e.raised.iter().any(|r| r.kind == EventKind::Fall);
            match self.called.iter_mut().find(|(k, _)| *k == episode) {
                None => {
                    self.called.push((episode, fell));
                    self.calls.push(StaffCall { episode, call, fell });
                }
                Some((_, known)) if fell && !*known => {
                    *known = true;
                    self.calls.push(StaffCall { episode, call, fell });
                }
                Some(_) => {}
            }
        }
        self.episode_updates.extend(changed.into_iter().map(|e| (t, e)));
    }

    /// The calls the room node's episodes made since the last take, in order:
    /// what the staff app hands the carers (the product's dispatch decision,
    /// vigil_care::dispatch, from the home's commissioned policy).
    pub fn take_calls(&mut self) -> Vec<StaffCall> {
        std::mem::take(&mut self.calls)
    }

    /// A carer's command in the staff app on one of this apartment's alarm
    /// episodes, by carer `by`, with the post-fall checks for a fall's
    /// resolution. Applied: recorded as the staff app's event, and what the
    /// robot knows of staff follows it. Refused or stale: the node recorded
    /// why on the episode, nothing else changes. Returns the command id
    /// (`StaffActionMsg::command_id`) and the node's answer.
    pub fn staff_command(
        &mut self,
        t: f32,
        episode: EpisodeKeyMsg,
        action: StaffActionKind,
        by: &str,
        post_fall: Option<PostFallChecks>,
        message: &str,
    ) -> (String, CommandOutcome) {
        let command_id = StaffActionMsg::command_id(&self.setup.id, episode.id, action, MonoS::from_f32(t));
        let msg = StaffActionMsg {
            t: MonoS::from_f32(t),
            episode,
            action,
            post_fall,
            by: Some(by.to_string()),
            command_id: Some(command_id.clone()),
        };
        let rep = link(self.bus.care(CareReq::Staff(msg)), "care staff command").rep;
        self.records(MonoS::from_f32(t), rep.changed_episodes);
        let outcome = rep.command.expect("product bus: the care node answers a staff command");
        if outcome == CommandOutcome::Applied {
            match action {
                StaffActionKind::Arrive => self.staff_on_site = true,
                StaffActionKind::Resolve => self.staff_on_site = false,
                StaffActionKind::Acknowledge => {}
            }
            self.rec.event(t, action.event(), Severity::Info, STAFF_APP, message, None);
        }
        (command_id, outcome)
    }

    /// Every record the room node uplinked after a change, in order, at the
    /// time it changed, with the apartment, resident and node it belongs to.
    pub fn episode_updates(&self) -> Vec<EpisodeUpdate> {
        self.episode_updates
            .iter()
            .map(|(t, e)| EpisodeUpdate { t: *t, episode: e.recorded(&self.setup.id, &self.setup.resident.id, &self.node_id) })
            .collect()
    }

    /// End of the run for the room node's insights: every recorded event (care
    /// rules, robot, staff app) to the node, then its report: the night's
    /// epochs, summary and timeline. None when the run did not configure them.
    pub fn insights(&mut self) -> Option<InsightsReportMsg> {
        self.cfg.insights.as_ref()?;
        for e in &self.rec.events {
            match link(self.bus.ceiling(CeilingReq::InsightsEvent(e.clone())), "insights event").rep {
                CeilingRep::InsightsAck => {}
                other => panic!("product bus: insights event: unexpected reply {other:?}"),
            }
        }
        match link(self.bus.ceiling(CeilingReq::InsightsFinish), "insights finish").rep {
            CeilingRep::InsightsReport(Ok(report)) => Some(report),
            CeilingRep::InsightsReport(Err(e)) => panic!("{}: room-node insights: {e}", self.setup.id),
            other => panic!("product bus: insights finish: unexpected reply {other:?}"),
        }
    }

    /// The room node's alarm episodes so far, as it recorded them (vigil_care::episode).
    pub fn episodes(&mut self) -> Vec<AlarmEpisode> {
        let rep = link(self.bus.care(CareReq::Episodes), "care episodes").rep;
        rep.episodes
            .iter()
            .map(|e| e.recorded(&self.setup.id, &self.setup.resident.id, &self.node_id))
            .collect()
    }

    /// Movable objects now (the walking aid).
    fn object_frames(&self) -> Vec<ObjectFrame> {
        vec![ObjectFrame { id: "walker".into(), position: self.walker, yaw_rad: self.walker_yaw, moved_by: self.walker_mover }]
    }

    /// One frame of the apartment's recording at physics step `tick`:
    /// everyone inside, the robot (with a LiDAR scan every
    /// `LIDAR_SCAN_INTERVAL_S` while it spins) and the aid.
    pub fn record_frame(&mut self, tick: u64, now: &AptNow) {
        let t0 = Instant::now();
        let t = self.tick_time(tick);
        let objects = self.object_frames();
        let scan_every = (LIDAR_SCAN_INTERVAL_S / self.cfg.frame_dt).round().max(1.0) as usize;
        let lidar = if self.lidar_on() && self.rec.frames.len().is_multiple_of(scan_every) {
            // The scan the product got last, not a fresh one.
            self.latest_scan_mm.clone()
        } else {
            Vec::new()
        };
        let robot = self.robot_state(lidar);
        let people = self.people_now(t, now);
        // The state the D435 frame of this tick was taken from, if one was
        // due (step_physics, crate::robot_sensors).
        self.rec.frames.push(WorldFrame { t, people, robot, objects, room_light: 0.0, doors: self.doors_now(now) });
        self.cost.record += t0.elapsed();
    }

    /// The robot as it is now (apartment frame), without a scan.
    pub fn robot_now(&self) -> RobotState {
        self.robot_state(Vec::new())
    }

    /// The robot as it is now, with `lidar` (mm per ray, or empty), in the
    /// apartment's frame: its planned path, the mission's (site frame), mapped
    /// back for the recording (R5).
    fn robot_state(&self, lidar: Vec<u16>) -> RobotState {
        let mut state = robot_state_of(&self.robot, self.last_out.as_ref(), lidar);
        state.path = self.site.to_apartment_path(&state.path);
        state
    }

    /// The robot pose (apartment frame).
    pub fn robot_pose(&self) -> vigil_nav::Pose2 {
        self.robot.pose
    }

    /// The apartment's recording (the Twin contract), what its room node's
    /// camera perception reported every frame (with the truth beside it, for
    /// scoring only), and how long each of those frames took the node.
    pub fn finish(mut self, meta: RecordingMeta) -> (Recording, PerceptionRecording, PerceptionTiming) {
        let episodes = self.episodes();
        // The grid the robot planned on: its confirmed map's (the commissioned
        // floor plan's grid, site frame), moved back into the apartment's frame
        // by the exact inverse index map (R3, R5), inflated as its navigator does.
        let robot_grid = match self.commissioned.map.as_ref().map(|m| m.robot.as_ref()) {
            Ok(Ok(robot)) => robot.grid.to_grid().unwrap_or_else(|e| panic!("{}: the commissioned grid: {e}", self.setup.id)),
            other => panic!("{}: the robot ran on its confirmed map, which has none: {other:?}", self.setup.id),
        };
        let planning = nav_map::nav_map(&nav_map::robot_planning_grid(&self.site.to_apartment_grid(&robot_grid)));
        let traces = vec![self.ceiling_radar.take_trace(), self.robot_radar.take_trace()];
        let perception = PerceptionRecording { recording: meta.id.clone(), spec: self.perception_spec, frames: self.perception };
        let timing = PerceptionTiming { recording: meta.id.clone(), frames: self.perception_timing };
        let mut rec = self.rec.finish(
            meta,
            self.apt.layout,
            vec![self.setup.resident],
            devices::robot_spec(),
            apartment_devices(self.setup.number),
            self.sensors,
        );
        rec.lidar_spec = Some(lidar_scene::lidar_spec());
        rec.nav_map = Some(planning);
        rec.radar_traces = traces;
        rec.episodes = episodes;
        (rec, perception, timing)
    }

    /// The physics notes every apartment recording carries.
    pub fn physics_notes() -> Vec<String> {
        physics_notes()
    }
}

// The simulator's checkpoint: what a World has become (world/checkpoint.rs).
mod checkpoint;
pub use checkpoint::{Liveness, WorldState};

#[cfg(test)]
mod tests {
    use super::*;

    /// The robot at rest (`robot_at_rest`) is a fresh body's state before any
    /// mission output: where it was put, still, docked, its light off, at the
    /// start neck, head and charge, no path, towing nothing, shutter closed.
    #[test]
    fn the_robot_at_rest_is_a_fresh_bodys_state() {
        use crate::robot_body::{START_CHARGE, START_HEAD_PITCH_RAD, START_NECK_M};
        let r = robot_at_rest(vigil_nav::Pose2 { x: 0.45, y: 1.7, yaw: core::f32::consts::FRAC_PI_2 });
        assert_eq!((r.position, r.yaw_rad, r.linear_speed_m_s), ([0.45, 1.7], core::f32::consts::FRAC_PI_2, 0.0));
        assert_eq!((r.neck_m, r.head_pitch_rad, r.mode, r.light), (START_NECK_M, START_HEAD_PITCH_RAD, REST_MODE, REST_LIGHT));
        assert!((r.battery_pct - 100.0 * START_CHARGE).abs() < 1e-4, "{}", r.battery_pct);
        assert!(r.path.is_empty() && r.towing.is_none() && !r.shutter_open && r.lidar.is_empty());
    }

    /// World::new refuses the apartment if one wall states no construction,
    /// naming it; the apartment as built passes.
    #[test]
    #[should_panic(expected = "apt-1: layout \"Care apartment A\": wall construction refused: w-west states no construction")]
    fn the_world_refuses_a_wall_without_construction_by_its_id() {
        let mut layout = apartment::build().layout;
        require_constructions("apt-1", &layout);
        layout.walls.iter_mut().find(|w| w.id == "w-west").unwrap().construction = None;
        require_constructions("apt-1", &layout);
    }

    /// The walker's footprint is vigil-hw's reference walker.
    #[test]
    fn the_walker_is_vigil_hws() {
        use vigil_hw::walkers::WALKER;
        assert_eq!(AID_SIZE, [WALKER.len_m as f32, WALKER.wid_m as f32]);
    }

    /// The robot's bumper meets the walking aid: driven at its rear legs, or
    /// at its front wheels, the band closes (the robot never couples to it,
    /// so nothing leaves it out); a robot clear of it meets nothing.
    #[test]
    fn the_bumper_meets_the_walking_aid() {
        let d = vigil_hw::RobotDesign::default();
        let (circles, moving) = walker_bumper_parts([2.0, 0.0], 0.0);
        assert_eq!((circles.len(), moving.len()), (2, 2), "rear legs and front wheels");
        let env = crate::robot_body::sensors::Surroundings { circles, moving, ..Default::default() };
        let w = vigil_hw::walkers::WALKER;
        let r = d.bumper_radius as f32;
        let press = |x: f32, yaw: f32| env.bumper(&vigil_nav::Pose2 { x, y: w.leg_y() as f32, yaw }, r, d.bumper_pretravel as f32, d.bumper_segments);
        // Behind the walker, facing its rear leg: the leg's surface 5 mm inside the band.
        let rear_leg = 2.0 - w.leg_x() as f32 - w.tube_r_m as f32;
        let (pressed, depth) = press(rear_leg - r + 0.005, 0.0);
        assert!(pressed.iter().any(|p| *p) && depth > 0.0, "{pressed:?} {depth}");
        // In front of it, facing its front wheel: the wheel's front 5 mm inside the band.
        let wheel_front = 2.0 + (w.leg_x() + w.wheel_r_m) as f32;
        let (pressed, _) = press(wheel_front + r - 0.005, std::f32::consts::PI);
        assert!(pressed.iter().any(|p| *p), "{pressed:?}");
        // A metre clear: nothing (no compression at all).
        let (pressed, depth) = press(rear_leg - r - 1.0, 0.0);
        assert!(!pressed.iter().any(|p| *p) && depth == 0.0, "{pressed:?} {depth}");
    }

    /// Delivered, the aid faces away from where the resident stands up: its
    /// grips (its rear) towards them.
    #[test]
    fn the_bedside_aid_turns_its_grips_to_the_resident() {
        let p = apartment::build().places;
        let yaw = aid_bedside_yaw(&p);
        let (s, c) = yaw.sin_cos();
        let to_resident = [p.standing_at_bed[0] - p.aid_bedside[0], p.standing_at_bed[1] - p.aid_bedside[1]];
        // The aid's rear (−x) points at the resident.
        assert!(-(c * to_resident[0] + s * to_resident[1]) > 0.99 * to_resident[0].hypot(to_resident[1]));
    }

    /// The robot's belief of the aid's heading starts as the site map parks
    /// it (B-05: the room node does not perceive the heading).
    #[test]
    fn the_parked_aid_yaw_is_the_site_maps() {
        let apt = apartment::build();
        let walker = apt.layout.furniture.iter().find(|f| f.kind == FurnitureKind::Walker).expect("walker");
        assert_eq!(walker.yaw_rad, AID_PARKED_YAW);
        assert_eq!(mission_places(&apt).aid_parked_yaw, AID_PARKED_YAW);
    }

    /// The robot's exits on its product path, with no World (so before
    /// `World::new`'s place-bounds check): a robot node set up with the World's
    /// own constants (`robot_setup`'s, without its room view) and commissioned
    /// from apartment 1's confirmed map (the committed reply; apartment 1
    /// stands at the site's origin, unturned) has one exit per door out, the
    /// entry's zone centre (8.25, 1.1) and the patio door's (0.25, 0.85); on
    /// its map the resident's routes (`vigil_robot::mission::resident_routes`)
    /// are the bathroom door's and then one per exit, each ending at its exit.
    #[test]
    fn the_robots_places_have_a_route_to_each_door_out() {
        use vigil_nodes::node::Node;
        let reply = commissioning_reply(&WorldConfig::default(), "apt-1");
        let mut node = vigil_nodes::robot::RobotNode::default();
        let setup = RobotSetupMsg { robot_radius_m: ROBOT_PLANNING_RADIUS_M, standoff_m: ROBOT_STANDOFF_M, aid_size: AID_SIZE, room_view: None };
        assert_eq!(node.handle(RobotReq::Setup(setup)), RobotRep::Configured);
        let applied = node.handle(RobotReq::Commissioned(CommissionedMsg::from_reply(&reply)));
        assert!(matches!(applied, RobotRep::Commissioned(CommissionState::Applied { .. })), "{applied:?}");
        let m = node.mission().expect("a mission on the confirmed map");
        let places = m.places().clone();
        let want = [[8.25, 1.1], [0.25, 0.85]];
        assert_eq!(places.apartment_exits.len(), want.len(), "the entry and the patio door: {:?}", places.apartment_exits);
        for (p, q) in places.apartment_exits.iter().zip(want) {
            assert!((p[0] - q[0]).abs() < 1e-5 && (p[1] - q[1]).abs() < 1e-5, "{:?}", places.apartment_exits);
        }
        let routes = m.routes();
        assert_eq!(routes.len(), 1 + want.len(), "the bathroom door's route, then one per door out: {routes:?}");
        let ends = [places.bathroom_door.expect("the bathroom door's zone"), places.apartment_exits[0], places.apartment_exits[1]];
        for (r, to) in routes.iter().zip(ends) {
            let end = *r.last().expect("a route has points");
            assert!((end[0] - to[0]).hypot(end[1] - to[1]) < 0.5, "a route ends at {end:?}, not by {to:?}: {r:?}");
        }
    }

    /// The node's own model path (QNX) goes only to nodes in another
    /// process; nodes in this process open the model where it is here.
    #[test]
    fn only_nodes_elsewhere_get_their_own_model_path() {
        let on_node = std::path::Path::new("/data/vigil/vigilnet_int8.onnx");
        let cfg = WorldConfig { perception_model_on_node: Some(on_node.into()), ..WorldConfig::default() };
        assert_eq!(node_model_path(&cfg, true), cfg.perception_model.as_path());
        assert_eq!(node_model_path(&cfg, false), on_node);
        let plain = WorldConfig::default();
        assert_eq!(node_model_path(&plain, false), plain.perception_model.as_path());
    }

    /// The bound in the World's clock note (top of this file); the conversion itself
    /// is tested in vigil-core (MonoS::from_f32).
    #[test]
    fn the_worlds_f32_clock_is_within_half_an_f32_spacing_of_k_dt_over_a_day() {
        // The home's step (vigil-wing sim.rs: WingSim's dt), every step of a day.
        let dt = 0.01f32;
        for k in 0..(24 * 3600 * 100) {
            let t = k as f32 * dt;
            assert!((t as f64 - k as f64 * dt as f64).abs() <= 2f64.powi(-8), "step {k}: {t}");
        }
    }
}
