//! The robot's head radar measures an awake person's breathing after a fall,
//! through the product's own path: the World's radar channel (the vigil-sim
//! signal model, the head radar's configuration, the World's lying torso and
//! breathing, the apartment's floor and walls) into the robot node's
//! head-radar pipeline (vigil-nodes RobotNode, vigil-radar
//! `BreathingConfig::head_radar`), stepped at the World's tick.
//!
//! The poses are the ones the robot has measured from: share 0.94 at 0.39 m
//! (ROBOT-SENSORS' standoff-fix night, d764992) and 0.37 at 0.54 m (the
//! rehearsal, 45b6af6), as range and radial share (CAREHOME's measurements),
//! and square on (share 1.0), where an awake breath after a fall gives the
//! robot its check within the mission's BREATHING_CHECK_TIMEOUT_S and the
//! respiration model's fastest awake breath is the head radar's stated limit.

use vigil_contract::Posture;
use vigil_core::radar::{head_radar_config, BREATHING_PEAK_SURFACE_SPEED_M_S};
use vigil_core::state::{BreathingEstimate, BreathingFlag};
use vigil_nodes::msg::{RobotRep, RobotReq};
use vigil_nodes::node::Node;
use vigil_nodes::radar_dsp::RadarDspOut;
use vigil_nodes::robot::RobotNode;
use vigil_robot::mission::BREATHING_CHECK_TIMEOUT_S;
use vigil_sim::radar::{Beam, RadarPose};
use vigil_sim::respiration::BodyPosition;
use vigil_sim::vec3::V3;
use vigil_world::breathing::BreathingState;
use vigil_world::radar_link::{room_mirrors, RadarChannel, RadarDspPort, WorldRadarScene};
use vigil_world::resident::body_points::torso;

/// The robot node as the head radar's pipeline (what the World's bus reaches).
struct RobotHead(RobotNode);

impl RadarDspPort for RobotHead {
    fn configure(&mut self, cfg: vigil_core::radar::RadarConfig) {
        assert!(matches!(self.0.handle(RobotReq::RadarConfigure(cfg)), RobotRep::Configured));
    }
    fn push(&mut self, frame: vigil_core::radar::RadarFrame) -> RadarDspOut {
        match self.0.handle(RobotReq::Radar(frame)) {
            RobotRep::Radar(out) => out,
            other => panic!("robot node: {other:?}"),
        }
    }
}

/// The World's tick, s (vigil-wing's nights step the World at 0.01 s).
const TICK_S: f64 = 0.01;
/// The resident breathes this long before the robot's radar starts, s.
const BEFORE_S: f64 = 60.0;

/// A resident lying on the apartment's floor beside the bed, breathing with
/// `b`, seen by the head radar from `range` at radial share `share` (the line
/// to the chest at depression asin(share): the World's lying torso moves
/// straight up), from the bearing `bearing_deg` (resident to robot), aimed at
/// the chest. Returns every estimate within the mission's timeout, with its
/// time since the radar started and the truth over its window.
fn check_from(range: f64, share: f64, bearing_deg: f64, mut b: BreathingState) -> Vec<(f64, BreathingEstimate, f64)> {
    let apt = vigil_world::apartment::build();
    let p = apt.places.standing_at_bed;
    let body = torso(p, 0.0, Posture::OnFloor, 0.0);
    let a = bearing_deg.to_radians();
    let horiz = range * (1.0 - share * share).max(0.0).sqrt();
    let at = body.chest + V3::new(horiz * a.cos(), horiz * a.sin(), range * share);
    let mut ch = RadarChannel::new("robot-head", head_radar_config(), Beam::on_chip(), RadarPose::looking_at(at, body.chest), 11);
    ch.set_mirrors(room_mirrors(&apt.layout));
    let mut head = RobotHead(RobotNode::default());
    ch.set_active(false, 0.0, &mut head);
    let mut out = Vec::new();
    let steps = ((BEFORE_S + BREATHING_CHECK_TIMEOUT_S as f64) / TICK_S).round() as u32;
    for i in 1..=steps {
        let t = i as f64 * TICK_S;
        b.step(t, TICK_S);
        if t < BEFORE_S {
            continue;
        }
        ch.set_active(true, t, &mut head);
        let scene = WorldRadarScene { torso: body, breathing: &b, t_ref: t, cover_loss: 1.0, fixed: vec![], person_present: true };
        if let Some(e) = ch.step(t, &scene, &mut head) {
            out.push((t - BEFORE_S, e, b.mean_rate_bpm(t - 20.0, t)));
        }
    }
    out
}

/// A resident after a fall as the wing breathes them: 22 /min, 6 mm.
fn after_a_fall(seed: u64, position: BodyPosition) -> BreathingState {
    let mut b = BreathingState::sampled(seed, None);
    b.rate_bpm = 22.0;
    b.amplitude_m = 0.006;
    b.position = position;
    b
}

/// The robot's check: the first estimate the head radar's gate passes.
fn first_ok(est: &[(f64, BreathingEstimate, f64)]) -> Option<&(f64, BreathingEstimate, f64)> {
    est.iter().find(|(_, e, _)| e.reportable())
}

/// The robot's check from these estimates: its first reportable one, `ok`, within
/// the timeout and within the head radar's own validated agreement of the truth
/// (`HEAD_VALIDATED_LOA_BPM`, its gate's test LoA); with
/// `no_motion`, no window of the minute flagged motion either.
fn assert_checked(label: &str, est: &[(f64, BreathingEstimate, f64)], no_motion: bool) {
    let flags: Vec<_> = est.iter().map(|(s, e, truth)| format!("{s:.1} s {:?} {:.1}/{truth:.1}", e.flag, e.rate_bpm)).collect();
    let (s, e, truth) = first_ok(est).unwrap_or_else(|| panic!("{label}: no reportable estimate in {BREATHING_CHECK_TIMEOUT_S} s: {flags:?}"));
    assert_eq!(e.flag, BreathingFlag::Ok, "{label}");
    assert!(*s <= BREATHING_CHECK_TIMEOUT_S as f64, "{label}: {s} s");
    assert!((e.rate_bpm as f64 - truth).abs() <= vigil_radar::breathing::HEAD_VALIDATED_LOA_BPM as f64, "{label}: {} vs {truth}: {flags:?}", e.rate_bpm);
    assert!(!no_motion || est.iter().all(|(_, e, _)| e.flag != BreathingFlag::Motion), "{label}: {flags:?}");
    eprintln!("{label}: {flags:?}");
}

/// The standoff-fix night's pose: nearly square on (share 0.94 at 0.39 m).
/// That night's flags came from the head re-aiming (CAREHOME's probe); held
/// still, the head radar checks.
#[test]
fn the_head_radar_checks_breathing_at_the_nearly_square_recorded_pose() {
    assert_checked("share 0.94, 0.39 m", &check_from(0.39, 0.94, -67.7, after_a_fall(1, BodyPosition::Supine)), true);
}

/// The rehearsal's pose: oblique (share 0.37 at 0.54 m).
#[test]
fn the_head_radar_checks_breathing_at_the_oblique_recorded_pose() {
    assert_checked("share 0.37, 0.54 m", &check_from(0.54, 0.37, -101.5, after_a_fall(1, BodyPosition::Supine)), true);
}

/// An awake breath after a fall, as the wing breathes it, seen square on
/// (all of the chest's motion along the beam): the robot has its check
/// within its timeout.
#[test]
fn an_awake_breath_square_on_is_checked_within_the_timeout() {
    assert_checked("share 1.0, 0.45 m", &check_from(0.45, 1.0, -90.0, after_a_fall(1, BodyPosition::Supine)), false);
}

/// The stated limit: the respiration model's fastest awake breath (vigil-world
/// tests/head_radar_gate.rs, the awake maximum `BREATHING_PEAK_SURFACE_SPEED_M_S`)
/// is faster along the beam, square on, than the head radar's 20 Hz frames
/// follow (vigil-core `radial_speed_limit_m_s`), and the robot gets no check
/// from it within the timeout. 80 Hz frames would follow it, and were not
/// adopted (docs/results/head_radar_vitals.md). The day the head radar
/// follows it, this test must change.
#[test]
fn the_fastest_awake_breath_square_on_is_beyond_the_head_radar() {
    let (seed, position) = FASTEST_AWAKE;
    let b = || {
        let mut b = BreathingState::sampled(seed, None);
        b.rate_bpm = 22.0;
        b.position = position;
        b
    };
    // This is the breath the constant comes from: its peak surface speed
    // over the derivation's run, sampled every millisecond as there.
    let fs = 1000.0;
    let mut probe = b();
    let (mut prev, mut peak) = (f64::NAN, 0.0f64);
    for i in 1..=((60.0 + 300.0) * fs) as usize {
        let t = i as f64 / fs;
        probe.step(t, 1.0 / fs);
        let c = probe.chest_m(0.0);
        let r = probe.respiration();
        if t > 60.0 && prev.is_finite() && !r.moving_at(t) && !r.moving_at(t - 1.0 / fs) {
            peak = peak.max(((c - prev) * fs).abs());
        }
        prev = c;
    }
    assert!(peak >= 0.99 * BREATHING_PEAK_SURFACE_SPEED_M_S && peak <= BREATHING_PEAK_SURFACE_SPEED_M_S, "{peak} m/s");
    assert!(vigil_core::radar::radial_speed_limit_m_s(&head_radar_config()) < peak);
    let est = check_from(0.45, 1.0, -90.0, b());
    let flags: Vec<_> = est.iter().map(|(s, e, truth)| format!("{s:.1} s {:?} {:.1}/{truth:.1}", e.flag, e.rate_bpm)).collect();
    assert!(first_ok(&est).is_none(), "the limit no longer holds: {flags:?}");
    assert_eq!(est.first().map(|(_, e, _)| e.flag), Some(BreathingFlag::Motion), "{flags:?}");
    eprintln!("the fastest awake breather, share 1.0, 0.45 m: {flags:?}");
}

/// The derivation's fastest awake case (vigil-world tests/head_radar_gate.rs
/// prints it): population profile 10 at its own excursion, 22 /min, supine.
const FASTEST_AWAKE: (u64, BodyPosition) = (10, BodyPosition::Supine);
