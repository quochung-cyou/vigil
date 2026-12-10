//! Closed-loop software-in-the-loop (no hardware in the loop): the whole simulated care home
//! (vigil-wing: residents, staff, every apartment's robot body, IR camera,
//! radars and LiDAR) with one apartment's product behind a ProductBus.
//! Through the gateway, every product call of that apartment (camera
//! perception, both radar pipelines, care rules, the robot's mission) runs in
//! the node processes on QNX, and the robot's commands that come back move
//! the simulated robot, so QNX's outputs drive that apartment of the home.
//!
//! The same night run with that apartment's product in-process and on QNX
//! must give the same events, breathing estimates, robot trajectory and
//! perceived states for it.

use serde::{Deserialize, Serialize};
use std::time::Instant;
use vigil_contract::{PerceptionRecording, PerceptionTiming, Recording, RoomNodeInsights};
use vigil_nodes::bus::ProductBus;
use vigil_wing::{WingConfig, WingSim};

pub struct ClosedLoopRun {
    pub recording: Recording,
    pub perception: PerceptionRecording,
    /// How long the node took on each perception frame (on the nodes' bus,
    /// the node's own measurement). None: read back from files, where the
    /// comparison does not need it.
    pub perception_timing: Option<PerceptionTiming>,
    /// The room node's own insights report over the run (its night log).
    pub insights: Option<RoomNodeInsights>,
    pub wall_s: f64,
}

/// The home's night with apartment `slot` (0-based) on `bus`; that apartment's recording.
pub fn run(bus: Box<dyn ProductBus + Send>, cfg: WingConfig, slot: usize) -> ClosedLoopRun {
    let t0 = Instant::now();
    let mut home = WingSim::with_bus_for(cfg, slot, bus).run();
    let (recording, perception) = home.apartments.swap_remove(slot);
    let perception_timing = Some(home.perception_timing.swap_remove(slot));
    let insights = home.logs.apartments.swap_remove(slot).insights;
    ClosedLoopRun { recording, perception, perception_timing, insights, wall_s: t0.elapsed().as_secs_f64() }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ClosedLoopMatch {
    pub events_a: usize,
    pub events_b: usize,
    /// Events equal in kind, source, message and time (to 1 µs).
    pub events_equal: usize,
    pub event_mismatches: Vec<String>,
    pub breathing_a: usize,
    pub breathing_b: usize,
    pub breathing_identical: usize,
    pub breathing_max_abs_diff_bpm: f32,
    pub frames_compared: usize,
    pub robot_max_position_diff_m: f32,
    pub perception_frames: usize,
    pub perceived_state_mismatches: usize,
    /// Time of the first camera frame whose perception output differs (all of
    /// it; the measured latency is not in it), if any. Files written before
    /// the timing sidecar carry latencyMs in their frames, which reads past it.
    pub first_perception_divergence_t: Option<f32>,
    /// Time of the first frame where the robot's position differs by more than 1 mm.
    pub first_robot_divergence_t: Option<f32>,
    /// The room node's alarm episodes as each run recorded them (vigil_care::episode).
    #[serde(default)]
    pub episodes_a: usize,
    #[serde(default)]
    pub episodes_b: usize,
    /// Every episode equal, field for field but the room node's boot counter
    /// (AlarmEpisode::same_lifecycles: the QNX node may have booted more often).
    #[serde(default)]
    pub episodes_equal: bool,
    /// The room node's insights reports (epochs, summary, timeline) equal.
    #[serde(default)]
    pub insights_equal: bool,
    pub pass: bool,
}

/// Compare two closed-loop runs one-for-one.
pub fn compare(a: &ClosedLoopRun, b: &ClosedLoopRun) -> ClosedLoopMatch {
    let mut m = ClosedLoopMatch {
        events_a: a.recording.events.len(),
        events_b: b.recording.events.len(),
        breathing_a: a.recording.breathing.len(),
        breathing_b: b.recording.breathing.len(),
        episodes_a: a.recording.episodes.len(),
        episodes_b: b.recording.episodes.len(),
        episodes_equal: vigil_contract::AlarmEpisode::same_lifecycles(&a.recording.episodes, &b.recording.episodes),
        insights_equal: a.insights == b.insights,
        ..ClosedLoopMatch::default()
    };
    for (i, (ea, eb)) in a.recording.events.iter().zip(&b.recording.events).enumerate() {
        if ea.kind == eb.kind && ea.source == eb.source && ea.message == eb.message && (ea.t - eb.t).abs() <= 1e-6 {
            m.events_equal += 1;
        } else {
            m.event_mismatches.push(format!(
                "#{i}: {:.2} s {:?} {} \"{}\" vs {:.2} s {:?} {} \"{}\"",
                ea.t, ea.kind, ea.source, ea.message, eb.t, eb.kind, eb.source, eb.message
            ));
        }
    }
    for (sa, sb) in a.recording.breathing.iter().zip(&b.recording.breathing) {
        let d = (sa.rate_bpm - sb.rate_bpm).abs();
        m.breathing_max_abs_diff_bpm = m.breathing_max_abs_diff_bpm.max(d);
        if sa.t == sb.t && sa.source == sb.source && sa.rate_bpm.to_bits() == sb.rate_bpm.to_bits() {
            m.breathing_identical += 1;
        }
    }
    for (fa, fb) in a.recording.frames.iter().zip(&b.recording.frames) {
        m.frames_compared += 1;
        let (pa, pb) = (fa.robot.position, fb.robot.position);
        let d = ((pa[0] - pb[0]).powi(2) + (pa[1] - pb[1]).powi(2)).sqrt();
        m.robot_max_position_diff_m = m.robot_max_position_diff_m.max(d);
        if d > 0.001 && m.first_robot_divergence_t.is_none() {
            m.first_robot_divergence_t = Some(fa.t);
        }
    }
    for (fa, fb) in a.perception.frames.iter().zip(&b.perception.frames) {
        m.perception_frames += 1;
        if fa.resident_state != fb.resident_state {
            m.perceived_state_mismatches += 1;
        }
        // The whole frame: its latency is measured apart (PerceptionTiming), not part of it.
        if fa != fb && m.first_perception_divergence_t.is_none() {
            m.first_perception_divergence_t = Some(fa.t);
        }
    }
    m.pass = m.events_a == m.events_b
        && m.events_equal == m.events_a
        && m.breathing_a == m.breathing_b
        && m.breathing_max_abs_diff_bpm <= 0.01
        && a.recording.frames.len() == b.recording.frames.len()
        && m.robot_max_position_diff_m <= 0.001
        && a.perception.frames.len() == b.perception.frames.len()
        && m.perceived_state_mismatches == 0
        && m.episodes_equal
        && m.insights_equal;
    m
}
