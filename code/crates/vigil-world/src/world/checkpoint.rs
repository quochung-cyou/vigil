//! An apartment's World for the simulator's checkpoint (vigil-wing): what it
//! has become, exported from and imported into a World built as the run
//! built it ("construct, then restore": `World::new` makes everything that is
//! configuration, then only this is overwritten).
//!
//! Every field of `World` is named in `export_state`, so a field added to it
//! does not compile until it is classified as state (carried here) or as what
//! the World was built with. The product behind the bus is carried as its
//! nodes' own bytes (vigil-nodes `LocalBus::export_state`); a World whose
//! product runs in other processes cannot be checkpointed.

use super::{AidMove, StaffCall, World};
use crate::localisation::LocalisationState;
use crate::pendant::WornPendantState;
use crate::radar_link::RadarChannelState;
use crate::recorder::Recorder;
use crate::robot_body::RobotBodyState;
use crate::robot_sensors::DepthVerdictScore;
use serde::{Deserialize, Serialize};
use vigil_body::tracker::PoseTrackerState;
use vigil_contract::{AidMover, FrameTiming, PerceptionFrame, RobotLeg};
use vigil_core::robot::RobotMode;
use vigil_core::state::PersonState;
use vigil_core::time::MonoS;
use vigil_nav::Pose2;
use vigil_nodes::msg::{DepthMsg, EpisodeKeyMsg, EpisodeMsg};
use vigil_robot::MissionOutput;
use vigil_sim::rng_state::RngState;

/// Everything a World has become (see the module). Its perceived positions
/// (`perceived_resident_pos`, `perceived_resident_now`, `perceived_walker`)
/// are in the site frame since B48 (ledger N-32); a checkpoint never crosses
/// commits (no file checkpoint exists on main; A1b's resume gate will refuse
/// a checkpoint written at another commit), so none written before is read
/// with them.
#[derive(Clone, Serialize, Deserialize)]
pub struct WorldState {
    robot: RobotBodyState,
    /// The product nodes' state (`LocalBus::export_state`).
    bus: Vec<u8>,
    care_confirmed: Option<PersonState>,
    staff_on_site: bool,
    episode_key: Option<EpisodeKeyMsg>,
    episode_updates: Vec<(MonoS, EpisodeMsg)>,
    called: Vec<(EpisodeKeyMsg, bool)>,
    calls: Vec<StaffCall>,
    walker: [f32; 2],
    walker_yaw: f32,
    ceiling_radar: RadarChannelState,
    robot_radar: RadarChannelState,
    last_out: Option<MissionOutput>,
    #[serde(with = "vigil_contract::checkpoint_json")]
    rec: Recorder,
    aid_hands: AidMove,
    walker_mover: Option<AidMover>,
    lidar: RngState,
    camera_index: u32,
    bodies: PoseTrackerState,
    perceived_state: PersonState,
    perceived_aid_m: Option<f32>,
    perceived_aid_bound_m: Option<f32>,
    perceived_resident_pos: [f32; 2],
    perceived_resident_head: Option<[f32; 2]>,
    perceived_resident_now: Option<[f32; 2]>,
    perception: Vec<PerceptionFrame>,
    perception_timing: Vec<FrameTiming>,
    perceived_changes: Vec<(f32, PersonState)>,
    robot_modes: Vec<(f32, RobotMode, String)>,
    localisation: LocalisationState,
    pending_depth: Option<DepthMsg>,
    perceived_walker: [f32; 2],
    perceived_walker_bound: f32,
    last_scan_pose: Option<Pose2>,
    latest_scan_mm: Vec<u16>,
    depth_verdicts: Vec<DepthVerdictScore>,
    #[serde(with = "vigil_contract::checkpoint_json")]
    robot_legs: Vec<RobotLeg>,
    pendant: Option<WornPendantState>,
}

/// Which of the states a checkpoint must carry are live in a World now, for
/// the equivalence test's pre-registered snapshot points (vigil-wing
/// tests/checkpoint_resume.rs): a snapshot taken where none of them is live
/// would prove little. Each care timer is named by its state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Liveness {
    /// The robot is on its way to a fall (`Responding`, never an errand's
    /// mode) and moving.
    pub robot_mid_leg: bool,
    /// The care rules: a state change waits out the debounce.
    pub debounce_candidate: bool,
    /// The care rules: a bathroom stay, its long-stay alert still ahead.
    pub bathroom_timer: bool,
    /// The care rules: a fall alarm latched until the person is seen off the floor.
    pub fall_latch: bool,
    /// The care rules: the resident at the apartment door, the dwell running.
    pub door_dwell: bool,
    /// The ceiling radar's trace has an open segment (its pipeline mid-window).
    pub ceiling_trace_open: bool,
    /// The robot's head radar's trace has an open segment.
    pub head_trace_open: bool,
    /// A pendant press or check-in waits for its acknowledgement.
    pub pendant_in_flight: bool,
}

impl World {
    /// Which checkpointed states are live now (`Liveness`). Reads only; a
    /// World whose product runs in other processes has no care timers to read.
    pub fn liveness(&mut self) -> Result<Liveness, String> {
        let id = self.setup.id.clone();
        let mid_leg = self.robot_modes.last().is_some_and(|m| m.1 == RobotMode::Responding) && self.robot.v.abs() > 0.01;
        let (ceiling, head) = (self.ceiling_radar.trace_segment_open(), self.robot_radar.trace_segment_open());
        let pendant = self.pendant.as_ref().is_some_and(|p| p.awaiting_ack());
        let care = self.bus.local_nodes().ok_or_else(|| format!("{id}: the product runs in other processes"))?.care_timers();
        Ok(Liveness {
            robot_mid_leg: mid_leg,
            debounce_candidate: care.debounce_candidate,
            bathroom_timer: care.bathroom_timer,
            fall_latch: care.fall_latch,
            door_dwell: care.door_dwell,
            ceiling_trace_open: ceiling,
            head_trace_open: head,
            pendant_in_flight: pendant,
        })
    }

    /// What this World has become. `&mut`: the pendant's queued events are
    /// read and queued again, and the bus is reached through `local_nodes`.
    pub fn export_state(&mut self) -> Result<WorldState, String> {
        let id = self.setup.id.clone();
        let World {
            setup: _,
            node_id: _,
            robot_id: _,
            cfg: _,
            apt: _,
            robot,
            bus,
            care_confirmed,
            staff_on_site,
            episode_key,
            episode_updates,
            called,
            calls,
            walker,
            walker_yaw,
            ceiling_radar,
            robot_radar,
            fixed: _,
            last_out,
            rec,
            aid_hands,
            walker_mover,
            lidar,
            lidar_scene: _,
            camera: _,
            camera_index,
            bodies,
            perception_spec: _,
            perceived_state,
            perceived_aid_m,
            perceived_aid_bound_m,
            perceived_resident_pos,
            perceived_resident_head,
            perceived_resident_now,
            care_plan: _,
            perception,
            perception_timing,
            perceived_changes,
            robot_modes,
            // Wall and CPU time of this process's steps (the cost report): a resumed run counts its own.
            cost: _,
            sensors: _,
            localisation,
            robot_cameras: _,
            pending_depth,
            sensor_ticks: _,
            perceived_walker,
            perceived_walker_bound,
            last_scan_pose,
            latest_scan_mm,
            depth_verdicts,
            robot_legs,
            pendant,
            // The aid places the room node was provisioned without (World::new, a commissioning run).
            uncalibrated_aid_places: _,
            // The site frame (AptSetup::site_from_apartment) and the commissioning
            // message (the reply file, one of the run's inputs): World::new builds
            // both again; the robot node's commission state is in the nodes' bytes.
            site: _,
            commissioned: _,
        } = self;
        let nodes = bus.local_nodes().ok_or_else(|| format!("{id}: the product runs in other processes; a checkpoint needs it in this one (LocalBus)"))?;
        Ok(WorldState {
            robot: robot.state(),
            bus: nodes.export_state().map_err(|e| format!("{id}: {e}"))?,
            care_confirmed: *care_confirmed,
            staff_on_site: *staff_on_site,
            episode_key: episode_key.clone(),
            episode_updates: episode_updates.clone(),
            called: called.clone(),
            calls: calls.clone(),
            walker: *walker,
            walker_yaw: *walker_yaw,
            ceiling_radar: ceiling_radar.state(),
            robot_radar: robot_radar.state(),
            last_out: last_out.clone(),
            rec: rec.clone(),
            aid_hands: *aid_hands,
            walker_mover: *walker_mover,
            lidar: lidar.state(),
            camera_index: *camera_index,
            bodies: bodies.state(),
            perceived_state: *perceived_state,
            perceived_aid_m: *perceived_aid_m,
            perceived_aid_bound_m: *perceived_aid_bound_m,
            perceived_resident_pos: *perceived_resident_pos,
            perceived_resident_head: *perceived_resident_head,
            perceived_resident_now: *perceived_resident_now,
            perception: perception.clone(),
            perception_timing: perception_timing.clone(),
            perceived_changes: perceived_changes.clone(),
            robot_modes: robot_modes.clone(),
            localisation: localisation.state(),
            pending_depth: pending_depth.clone(),
            perceived_walker: *perceived_walker,
            perceived_walker_bound: *perceived_walker_bound,
            last_scan_pose: *last_scan_pose,
            latest_scan_mm: latest_scan_mm.clone(),
            depth_verdicts: depth_verdicts.clone(),
            robot_legs: robot_legs.clone(),
            pendant: pendant.as_mut().map(|p| p.export_state()).transpose().map_err(|e| format!("{id}: {e}"))?,
        })
    }

    /// Continue from `s` (`export_state` of a World built as this one was).
    pub fn import_state(&mut self, s: WorldState) -> Result<(), String> {
        let id = self.setup.id.clone();
        let WorldState {
            robot,
            bus,
            care_confirmed,
            staff_on_site,
            episode_key,
            episode_updates,
            called,
            calls,
            walker,
            walker_yaw,
            ceiling_radar,
            robot_radar,
            last_out,
            rec,
            aid_hands,
            walker_mover,
            lidar,
            camera_index,
            bodies,
            perceived_state,
            perceived_aid_m,
            perceived_aid_bound_m,
            perceived_resident_pos,
            perceived_resident_head,
            perceived_resident_now,
            perception,
            perception_timing,
            perceived_changes,
            robot_modes,
            localisation,
            pending_depth,
            perceived_walker,
            perceived_walker_bound,
            last_scan_pose,
            latest_scan_mm,
            depth_verdicts,
            robot_legs,
            pendant,
        } = s;
        let nodes = self
            .bus
            .local_nodes()
            .ok_or_else(|| format!("{id}: the product runs in other processes; a checkpoint needs it in this one (LocalBus)"))?;
        nodes.import_state(&bus).map_err(|e| format!("{id}: {e}"))?;
        match (self.pendant.as_mut(), pendant) {
            (Some(p), Some(state)) => p.import_state(state).map_err(|e| format!("{id}: {e}"))?,
            (None, None) => {}
            (have, want) => {
                return Err(format!(
                    "{id}: the resident wears a pendant {} here and {} in the checkpoint",
                    if have.is_some() { "fitted" } else { "not fitted" },
                    if want.is_some() { "fitted" } else { "not fitted" },
                ))
            }
        }
        self.robot.set_state(robot);
        self.care_confirmed = care_confirmed;
        self.staff_on_site = staff_on_site;
        self.episode_key = episode_key;
        self.episode_updates = episode_updates;
        self.called = called;
        self.calls = calls;
        self.walker = walker;
        self.walker_yaw = walker_yaw;
        self.ceiling_radar.set_state(ceiling_radar);
        self.robot_radar.set_state(robot_radar);
        self.last_out = last_out;
        self.rec = rec;
        self.aid_hands = aid_hands;
        self.walker_mover = walker_mover;
        self.lidar.set_state(lidar);
        self.camera_index = camera_index;
        self.bodies = vigil_body::PoseTracker::from_state(bodies).map_err(|e| format!("{id}: {e}"))?;
        self.perceived_state = perceived_state;
        self.perceived_aid_m = perceived_aid_m;
        self.perceived_aid_bound_m = perceived_aid_bound_m;
        self.perceived_resident_pos = perceived_resident_pos;
        self.perceived_resident_head = perceived_resident_head;
        self.perceived_resident_now = perceived_resident_now;
        self.perception = perception;
        self.perception_timing = perception_timing;
        self.perceived_changes = perceived_changes;
        self.robot_modes = robot_modes;
        self.localisation.set_state(localisation);
        self.pending_depth = pending_depth;
        self.perceived_walker = perceived_walker;
        self.perceived_walker_bound = perceived_walker_bound;
        self.last_scan_pose = last_scan_pose;
        self.latest_scan_mm = latest_scan_mm;
        self.depth_verdicts = depth_verdicts;
        self.robot_legs = robot_legs;
        Ok(())
    }
}
