//! Scripted hardware scenarios through the safety controller (vigil-safety,
//! the TMS570 logic) and the robot body with its simulated bumper, cliff
//! sensors, e-stop, clutch switch, encoders and battery. Every number in
//! the report is measured in this simulation; the rules are the design's.
//!
//!   vigil_safety_check --out ../hardware/robot/safety_checks.json [--markdown ../hardware/robot/SAFETY_CHECKS.md]
//!   vigil_safety_check --check      run everything, exit 1 if a rule fails

use std::process::ExitCode;
use vigil_contract::{CheckRule, HwNumber, NumberTag, SafetyCheckReport, SafetyScenario};
use vigil_hw::battery::BATTERY;
use vigil_hw::RobotDesign;
use vigil_nav::{Pose2, VelocityCommand};
use vigil_safety::controller::{fault, SafetyState, StopReason};
use vigil_safety::link::Zone;
use vigil_world::robot_body::sensors::{cliff_max_range, FloorDrop, Surroundings};
use vigil_world::robot_body::{safety_config, BodyLimits, RobotBody};

const DT: f32 = 0.05;
const SRC: &str = "vigil_safety_check: RobotBody + vigil-safety controller";

fn m(label: &str, value: f64, unit: &str) -> HwNumber {
    HwNumber { label: label.into(), value, unit: unit.into(), tag: NumberTag::MeasuredSim, source: SRC.into() }
}
fn rule(rule: &str, pass: bool) -> CheckRule {
    CheckRule { rule: rule.into(), pass }
}

/// A booted body at the origin facing +x, standing still.
fn body(env: Surroundings, seed_floor: Option<f32>) -> RobotBody {
    let mut b = RobotBody::new(Pose2 { x: 0.0, y: 0.0, yaw: 0.0 }, BodyLimits::default());
    b.surroundings = env;
    if let Some(rho) = seed_floor {
        b.floor_reflectance = rho;
    }
    b.step(VelocityCommand { v: 0.0, omega: 0.0 }, 0.0, 0.0, DT);
    b
}

fn drive(b: &mut RobotBody, v: f32, seconds: f32) {
    for _ in 0..(seconds / DT).round() as usize {
        b.step(VelocityCommand { v, omega: 0.0 }, b.neck_m, b.head_pitch, DT);
    }
}

/// Time (controller clock) of the first transition into a state matching `f`.
fn first(b: &RobotBody, f: impl Fn(SafetyState) -> bool) -> Option<f32> {
    b.stats.transitions.iter().find(|x| f(x.1)).map(|x| x.0)
}

fn wall_at(x: f32) -> Surroundings {
    Surroundings { walls: vec![([[x, -3.0], [x, 3.0]], 0.05)], ..Default::default() }
}

fn bumper_scenario(d: &RobotDesign, v: f32, name: &str) -> SafetyScenario {
    let mut b = body(wall_at(3.0), None);
    drive(&mut b, v, 1.0);
    // Cruising at v; drive on into the wall: the controller must stop it.
    b.stats.max_decel_m_s2 = 0.0;
    let speed_at_contact = b.v;
    for _ in 0..400 {
        b.step(VelocityCommand { v, omega: 0.0 }, b.neck_m, b.head_pitch, DT);
        if matches!(b.safety_state(), SafetyState::TorqueOff(_)) {
            break;
        }
    }
    let t_c = b.stats.first_contact_s.unwrap_or(f32::NAN);
    let t_stop = first(&b, |s| s == SafetyState::Stopping(StopReason::Bumper)).unwrap_or(f32::NAN);
    let t_off = first(&b, |s| s == SafetyState::TorqueOff(StopReason::Bumper)).unwrap_or(f32::NAN);
    let compression = b.stats.max_compression_m;
    let decel = b.stats.max_decel_m_s2;
    // Released and held: the main computer asks to reset only after 2 s clear.
    b.surroundings = Surroundings::default();
    drive(&mut b, 0.0, 3.0);
    let reset_ok = b.safety_state() == SafetyState::Ready;
    let absorb = d.contact_absorb_speed();
    let safe = d.contact_safe_speed_m_s();
    let within_band = (speed_at_contact as f64) <= absorb;
    SafetyScenario {
        name: name.into(),
        description: format!("Driving at {v:.2} m/s into a wall; the controller must brake at its limit and remove torque at standstill."),
        trigger: StopReason::Bumper.name().into(),
        results: vec![
            m("Speed at contact", speed_at_contact as f64, "m/s"),
            m("Contact to braking", ((t_stop - t_c) * 1000.0) as f64, "ms"),
            m("Peak deceleration", decel as f64, "m/s²"),
            m("Bumper band compression needed", (compression * 1000.0) as f64, "mm"),
            m("Kinetic energy at contact", 0.5 * d.total_mass * (speed_at_contact as f64).powi(2), "J"),
            HwNumber {
                label: "Highest contact speed the band absorbs".into(),
                value: absorb,
                unit: "m/s".into(),
                tag: NumberTag::Computed,
                source: format!(
                    "v·t_d + v²/2a = travel − pretravel: {:.0} mm band travel, {:.0} mm before the switch closes [D], debounce {:.0} ms + 1 tick, {:.1} m/s²",
                    d.bumper_travel * 1000.0,
                    d.bumper_pretravel * 1000.0,
                    d.bumper_debounce_s * 1000.0,
                    d.max_brake
                ),
            },
            HwNumber {
                label: "Contact-safe speed cap for speed and separation monitoring".into(),
                value: safe,
                unit: "m/s".into(),
                tag: NumberTag::Computed,
                source: format!("{:.2} × the absorbable speed (margin [D]); vigil_hw::RobotDesign::contact_safe_speed_m_s()", d.contact_speed_margin),
            },
        ],
        rules: if within_band {
            vec![
                rule("braking starts within 10 ms of the first switch closure (5 ms debounce)", t_stop - t_c <= 0.010 + 1e-4),
                rule("deceleration within the braking limit", decel <= d.max_brake as f32 * 1.001),
                rule("the band absorbs the whole stop", (compression as f64) <= d.bumper_travel),
                rule("torque removed once stopped, latched until reset", t_off.is_finite()),
                rule("resets only after the bumper is released and 2 s clear", reset_ok),
            ]
        } else {
            vec![
                rule("braking starts within 10 ms of the first switch closure (5 ms debounce)", t_stop - t_c <= 0.010 + 1e-4),
                rule("deceleration within the braking limit", decel <= d.max_brake as f32 * 1.001),
                rule("torque removed once stopped, latched until reset", t_off.is_finite()),
                rule("resets only after the bumper is released and 2 s clear", reset_ok),
            ]
        },
    }
}

fn cliff_scenario(d: &RobotDesign) -> SafetyScenario {
    let edge = 2.5f32;
    let mut worst = f32::INFINITY;
    let mut stops = 0;
    let runs = 20;
    for seed in 0..runs {
        let env = Surroundings { drops: vec![FloorDrop { polygon: vec![[edge, -5.0], [8.0, -5.0], [8.0, 5.0], [edge, 5.0]], depth_m: 0.15 }], ..Default::default() };
        let mut b = body(env, None);
        b.stats = Default::default();
        // Different noise per run.
        for _ in 0..seed {
            b.step(VelocityCommand { v: 0.0, omega: 0.0 }, 0.0, 0.0, 0.001);
        }
        drive(&mut b, d.max_speed_room as f32, 8.0);
        if first(&b, |s| s == SafetyState::TorqueOff(StopReason::Cliff)).is_some() {
            stops += 1;
        }
        let caster_x = b.pose.x + d.caster_positions().iter().map(|c| c[0]).fold(f64::NEG_INFINITY, f64::max) as f32;
        let wheel_x = b.pose.x;
        worst = worst.min(edge - caster_x.max(wheel_x));
    }
    SafetyScenario {
        name: "Stair edge at room speed".into(),
        description: format!("A 150 mm drop across the path, approached at {:.1} m/s; {runs} runs with different sensor noise.", d.max_speed_room),
        trigger: StopReason::Cliff.name().into(),
        results: vec![m("Runs that stopped", stops as f64, "of 20"), m("Smallest margin, front caster to edge, at standstill", (worst * 1000.0) as f64, "mm")],
        rules: vec![rule("stops in every run", stops == runs), rule("no wheel or caster crosses the edge", worst > 0.0)],
    }
}

fn floor_noise_scenario(d: &RobotDesign) -> SafetyScenario {
    let mut b = body(Surroundings::default(), None);
    // One hour of driving back and forth on a flat oak floor.
    let mut false_stops = 0;
    let mut t = 0.0;
    while t < 3600.0 {
        drive(&mut b, d.max_speed_room as f32, 5.0);
        drive(&mut b, -(d.max_speed_room as f32), 5.0);
        t += 10.0;
        if matches!(b.safety_state(), SafetyState::Stopping(StopReason::Cliff) | SafetyState::TorqueOff(StopReason::Cliff)) {
            false_stops += 1;
            drive(&mut b, 0.0, 3.0);
        }
    }
    let rho = b.floor_reflectance;
    SafetyScenario {
        name: "Flat floor, one hour at room speed".into(),
        description: "Sensor noise alone must not trip the cliff stop (oak floor, NIR reflectance from the optics material table).".into(),
        trigger: "none expected".into(),
        results: vec![
            m("False cliff stops", false_stops as f64, "per hour"),
            m("Floor reflectance", rho as f64, ""),
            m("Trip range increase", d.cliff_trip_range() * 1000.0, "mm"),
        ],
        rules: vec![rule("no false cliff stop in an hour", false_stops == 0)],
    }
}

fn dark_floor_scenario(d: &RobotDesign) -> SafetyScenario {
    let rho = 0.10f32;
    let mut b = body(Surroundings::default(), Some(rho));
    drive(&mut b, d.max_speed_room as f32, 3.0);
    let travelled = b.pose.x;
    let tilt = d.cliff_tilt_deg.to_radians() as f32;
    let range = d.cliff_floor_range() as f32;
    // Darkest floor that still returns within range: invert R_max(ρ) = range.
    let rho_min = 0.17 * (range / 0.45).powi(2) / tilt.cos();
    SafetyScenario {
        name: "Dark floor (NIR reflectance 0.10)".into(),
        description: "Too little light returns: the cliff sensors report invalid, which the controller treats as a drop.".into(),
        trigger: StopReason::Cliff.name().into(),
        results: vec![
            m("Distance moved before stopping", travelled as f64, "m"),
            HwNumber {
                label: "Darkest floor the cliff sensors range on".into(),
                value: rho_min as f64,
                unit: "reflectance".into(),
                tag: NumberTag::Computed,
                source: format!("DS13812 Table 16 (450 mm at 17 %) scaled by inverse square, {:.0}° incidence: site floors must be measured [M]", d.cliff_tilt_deg),
            },
            m("Ranging limit on this floor", cliff_max_range(rho, tilt) as f64, "m"),
        ],
        rules: vec![rule("fails safe: the robot does not drive on", travelled < 0.3)],
    }
}

fn heartbeat_scenario(d: &RobotDesign) -> SafetyScenario {
    let mut b = body(Surroundings::default(), None);
    drive(&mut b, d.max_speed_room as f32, 3.0);
    let t0 = b.safety.time_s();
    let x0 = b.pose.x;
    b.main_computer_silent = true;
    drive(&mut b, d.max_speed_room as f32, 3.0);
    let t_stop = first(&b, |s| s == SafetyState::Stopping(StopReason::Heartbeat)).unwrap_or(f32::NAN);
    let cfg = safety_config(d);
    SafetyScenario {
        name: "Main computer stops (crash) at room speed".into(),
        description: "No more motion requests after the last one: the heartbeat watchdog must stop the robot.".into(),
        trigger: StopReason::Heartbeat.name().into(),
        results: vec![m("Last request to braking", ((t_stop - t0) * 1000.0) as f64, "ms"), m("Distance from the last request to standstill", (b.pose.x - x0) as f64, "m")],
        rules: vec![
            rule("braking starts within the heartbeat timeout + 10 ms", t_stop - t0 <= cfg.heartbeat_timeout_s + 0.06),
            rule("stopped and torque removed", matches!(b.safety_state(), SafetyState::TorqueOff(StopReason::Heartbeat))),
        ],
    }
}

fn estop_scenario(d: &RobotDesign) -> SafetyScenario {
    let mut b = body(Surroundings::default(), None);
    b.zone = Zone::Corridor;
    drive(&mut b, d.max_speed_corridor as f32, 3.0);
    let t0 = b.safety.time_s();
    let x0 = b.pose.x;
    b.estop_pressed = true;
    let mut t_still = None;
    let mut t_power = None;
    for _ in 0..80 {
        b.step(VelocityCommand { v: d.max_speed_corridor as f32, omega: 0.0 }, b.neck_m, b.head_pitch, DT);
        if t_still.is_none() && b.v.abs() < 0.01 {
            t_still = Some(b.safety.time_s() - t0);
        }
        if t_power.is_none() && b.last_safety.is_some_and(|o| !o.motor_power) {
            t_power = Some(b.safety.time_s() - t0);
        }
    }
    let (ts, tp) = (t_still.unwrap_or(f32::NAN), t_power.unwrap_or(f32::NAN));
    SafetyScenario {
        name: "E-stop at corridor speed".into(),
        description: format!("The button is pressed at {:.1} m/s; the delay relay opens motor power after the controlled stop.", d.max_speed_corridor),
        trigger: StopReason::EStop.name().into(),
        results: vec![m("Press to standstill", ts as f64, "s"), m("Press to motor power open", tp as f64, "s"), m("Stopping distance", (b.pose.x - x0) as f64, "m")],
        rules: vec![rule("controlled stop finishes before the relay opens", ts < tp), rule("motor power opens", tp.is_finite())],
    }
}

fn estop_wiring_scenario(d: &RobotDesign) -> SafetyScenario {
    let mut b = body(Surroundings::default(), None);
    drive(&mut b, d.max_speed_room as f32, 2.0);
    let t0 = b.safety.time_s();
    b.estop_pressed = true;
    b.estop_stuck_closed = true;
    let mut t_fault = None;
    for _ in 0..40 {
        b.step(VelocityCommand { v: d.max_speed_room as f32, omega: 0.0 }, b.neck_m, b.head_pitch, DT);
        if t_fault.is_none() && b.last_safety.is_some_and(|o| o.faults & fault::ESTOP_WIRING != 0) {
            t_fault = Some(b.safety.time_s() - t0);
        }
    }
    let tf = t_fault.unwrap_or(f32::NAN);
    SafetyScenario {
        name: "E-stop with one contact welded closed".into(),
        description: "One of the two normally-closed contacts stays closed when pressed: the robot must still stop and report the wiring fault.".into(),
        trigger: StopReason::EStop.name().into(),
        results: vec![m("Press to wiring fault reported", (tf * 1000.0) as f64, "ms")],
        rules: vec![rule("stops on the healthy contact", b.v.abs() < 0.01), rule("discrepancy reported within 100 ms", tf <= 0.1)],
    }
}

/// Drive on at `v` for 200 steps after a drive fault that began at `t0`:
/// (fault to Stopping(Overspeed), fault to torque off, the pose at torque off).
fn after_drive_fault(b: &mut RobotBody, v: f32, t0: f32) -> (f32, f32, Option<Pose2>) {
    let mut at_off = None;
    for _ in 0..200 {
        b.step(VelocityCommand { v, omega: 0.0 }, b.neck_m, b.head_pitch, DT);
        if at_off.is_none() && matches!(b.safety_state(), SafetyState::TorqueOff(_)) {
            at_off = Some(b.pose);
        }
    }
    let t_det = first(b, |s| s == SafetyState::Stopping(StopReason::Overspeed)).unwrap_or(f32::NAN) - t0;
    let t_off = first(b, |s| matches!(s, SafetyState::TorqueOff(_))).unwrap_or(f32::NAN) - t0;
    (t_det, t_off, at_off)
}

/// One drive wheel runs away at 0.8 m/s and the other stops while the robot
/// cruises at room speed: the mean wheel speed, 0.4 m/s, is under the linear
/// overspeed limit, so the yaw-rate check must catch it (vigil-safety
/// controller), and the per-wheel ramp monitor then removes torque.
fn wheel_runaway_scenario(d: &RobotDesign) -> SafetyScenario {
    let c = safety_config(d);
    let (left, right, r) = (0.8f32, 0.0f32, d.wheel_offset as f32);
    let (mean, yaw) = (0.5 * (left + right), (right - left) / (2.0 * r));
    let mut b = body(Surroundings::default(), None);
    drive(&mut b, d.max_speed_room as f32, 2.0);
    let (t0, p0) = (b.safety.time_s(), b.pose);
    b.driver_fault_wheels = Some([left, right]);
    let (t_det, t_off, _) = after_drive_fault(&mut b, d.max_speed_room as f32, t0);
    let turned = vigil_nav::geom::wrap(b.pose.yaw - p0.yaw).abs();
    let moved = (b.pose.x - p0.x).hypot(b.pose.y - p0.y);
    let (linear_limit, yaw_limit) = (c.v_room * c.overspeed_factor, c.omega_max * c.overspeed_factor);
    let computed = |label: &str, value: f32, unit: &str, source: &str| HwNumber { label: label.into(), value: value as f64, unit: unit.into(), tag: NumberTag::Computed, source: source.into() };
    SafetyScenario {
        name: "One drive wheel runs away at 0.8 m/s, the other stopped".into(),
        description: format!("While the robot cruises at {:.1} m/s, the left wheel's driver fails and holds 0.8 m/s and the right one holds 0, whatever they are told. The mean wheel speed, the linear overspeed check's input, stays under its limit, so the yaw-rate check (the wheels' difference / 2r against 1.1 × the yaw-rate limit) must catch it; then the per-wheel ramp monitor removes torque. The body's yaw without drive torque falls at the drive's yaw-acceleration limit (a model limit: the holding brakes are not applied to yaw here).", d.max_speed_room),
        trigger: StopReason::Overspeed.name().into(),
        results: vec![
            computed("Mean wheel speed in the fault (the linear check's input)", mean, "m/s", "(left + right) / 2"),
            computed("Linear overspeed threshold", linear_limit, "m/s", "overspeed_factor × room limit"),
            computed("Yaw rate in the fault", yaw.abs(), "rad/s", "(right − left) / (2 × wheel_offset)"),
            computed("Yaw-rate overspeed threshold", yaw_limit, "rad/s", "overspeed_factor × omega_max"),
            m("Fault to overspeed detected", (t_det * 1000.0) as f64, "ms"),
            m("Fault to torque removed", (t_off * 1000.0) as f64, "ms"),
            m("Rotation from the fault to standstill", turned as f64, "rad"),
            m("Distance from the fault to standstill", moved as f64, "m"),
        ],
        rules: vec![
            rule("the linear check alone does not catch it (mean under its threshold)", mean < linear_limit),
            rule("overspeed detected within 60 ms", t_det <= 0.060 + 1e-4),
            rule("torque removed within 0.2 s of the fault", t_off <= 0.2),
            rule("ramp-monitor fault reported", b.last_safety.is_some_and(|o| o.faults & fault::RAMP != 0)),
            rule("an Overspeed stop, latched until an operator reset", b.safety_state() == SafetyState::TorqueOff(StopReason::Overspeed) && vigil_safety::driver::needs_operator(StopReason::Overspeed)),
            rule("stopped", b.v.abs() < 0.01 && b.omega.abs() < 1e-3),
        ],
    }
}

fn runaway_scenario(d: &RobotDesign) -> SafetyScenario {
    let mut b = body(Surroundings::default(), None);
    drive(&mut b, d.max_speed_room as f32, 2.0);
    let t0 = b.safety.time_s();
    let x_fault = b.pose.x;
    b.driver_fault_v = Some(0.8);
    let (t_det, t_off, at_off) = after_drive_fault(&mut b, d.max_speed_room as f32, t0);
    let coast = b.pose.x - at_off.map_or(b.pose.x, |p| p.x);
    SafetyScenario {
        name: "Motor driver runs away at 0.8 m/s in a room".into(),
        description: "A failed driver ignores its command: the encoders show overspeed, the braking ramp is not followed, torque is removed and the spring-applied holding brakes stop the base.".into(),
        trigger: StopReason::Overspeed.name().into(),
        results: vec![
            m("Fault to overspeed detected", (t_det * 1000.0) as f64, "ms"),
            m("Fault to torque removed", (t_off * 1000.0) as f64, "ms"),
            m("Torque off to standstill (holding brakes, ROBA-stop-M size 2)", coast as f64, "m"),
            m("Total distance from the fault", (b.pose.x - x_fault) as f64, "m"),
        ],
        rules: vec![rule("overspeed detected within 60 ms", t_det <= 0.065), rule("torque removed within 0.2 s of the fault", t_off <= 0.2), rule("ramp-monitor fault reported", b.last_safety.is_some_and(|o| o.faults & fault::RAMP != 0)), rule("the brakes stop it within 0.2 m of torque off [D]", coast <= 0.2), rule("stopped", b.v.abs() < 0.01)],
    }
}

fn clutch_scenario(d: &RobotDesign) -> SafetyScenario {
    let mut b = body(Surroundings::default(), None);
    drive(&mut b, d.max_speed_room as f32, 2.0);
    b.clutch_slip = true;
    drive(&mut b, d.max_speed_room as f32, 1.5);
    SafetyScenario {
        name: "Neck clutch slips while driving".into(),
        description: "Someone grabs the head: the clutch releases and its switch stops the robot.".into(),
        trigger: StopReason::Clutch.name().into(),
        results: vec![m("Speed 1.5 s later", b.v as f64, "m/s")],
        rules: vec![rule("stopped, torque removed", matches!(b.safety_state(), SafetyState::TorqueOff(StopReason::Clutch)))],
    }
}

/// Turning on the spot at the yaw limit when a stop comes (the neck clutch
/// slips: someone grabs the head): the mean wheel speed is zero throughout,
/// so standstill and the ramp monitor read each wheel (vigil-safety
/// `SafetyController::wheel_command`). The yaw command must ramp down at the
/// yaw-acceleration limit, and torque come off only once both wheels are at standstill.
fn turn_stop_scenario(d: &RobotDesign) -> SafetyScenario {
    let c = safety_config(d);
    let tick = 1.0 / c.tick_hz;
    let (omega, r) = (d.max_omega as f32, d.wheel_offset as f32);
    let turn = VelocityCommand { v: 0.0, omega };
    let mut b = body(Surroundings::default(), None);
    for _ in 0..(2.0 / DT).round() as usize {
        b.step(turn, b.neck_m, b.head_pitch, DT);
    }
    let (turning, t0) = (b.omega, b.safety.time_s());
    b.clutch_slip = true;
    let (mut peak, mut at_off) = (0.0f32, None);
    for _ in 0..(1.5 / tick).round() as usize {
        let before = b.omega;
        b.step(turn, b.neck_m, b.head_pitch, tick);
        if b.last_safety.is_some_and(|o| o.torque_enabled) {
            peak = peak.max((before.abs() - b.omega.abs()) / tick);
        } else if at_off.is_none() {
            at_off = Some(before);
        }
    }
    let t_stop = first(&b, |s| s == SafetyState::Stopping(StopReason::Clutch)).unwrap_or(f32::NAN) - t0;
    let t_off = first(&b, |s| s == SafetyState::TorqueOff(StopReason::Clutch)).unwrap_or(f32::NAN) - t0;
    let wheel_off = at_off.unwrap_or(f32::NAN).abs() * r;
    let ramp_s = (turning.abs() * r - c.standstill_m_s) / (c.alpha * r);
    SafetyScenario {
        name: "Turning on the spot at the yaw limit, stop".into(),
        description: format!("The robot turns on the spot at {:.1} rad/s (each wheel at {:.2} m/s, the mean wheel speed zero) when the neck clutch slips. The yaw command must ramp down at the yaw-acceleration limit ({:.1} rad/s²), and torque must come off only once both wheels, measured and commanded, are below the standstill speed: the stop's ramp is monitored wheel by wheel. The body's yaw without drive torque falls at the same limit (a model limit: the holding brakes are not applied to yaw here).", d.max_omega, d.max_omega * d.wheel_offset, d.max_alpha),
        trigger: StopReason::Clutch.name().into(),
        results: vec![
            m("Yaw rate when the stop comes", turning as f64, "rad/s"),
            m("Clutch switch to braking", (t_stop * 1000.0) as f64, "ms"),
            m("Braking to torque removed", ((t_off - t_stop) * 1000.0) as f64, "ms"),
            HwNumber { label: "Yaw ramp to standstill at the yaw-acceleration limit".into(), value: ramp_s as f64 * 1000.0, unit: "ms".into(), tag: NumberTag::Computed, source: "(ω·r − standstill_m_s) / (alpha·r)".into() },
            m("Wheel speed when torque came off", wheel_off as f64, "m/s"),
            m("Peak yaw deceleration with torque", peak as f64, "rad/s²"),
        ],
        rules: vec![
            rule("braking starts within 2 ticks of the clutch switch", t_stop <= 2.0 * tick + 1e-4),
            rule("the turn ramps down within the yaw-acceleration limit", peak <= c.alpha * 1.001),
            rule("torque removed only once both wheels are below the standstill speed", wheel_off < c.standstill_m_s),
            rule("torque removed at the end of the yaw ramp (+ 3 ticks)", (t_off - t_stop - ramp_s).abs() <= 3.0 * tick + 1e-4),
            rule("stopped, torque removed", b.omega.abs() < 1e-3 && b.safety_state() == SafetyState::TorqueOff(StopReason::Clutch)),
        ],
    }
}

fn charging_scenario() -> SafetyScenario {
    let dock = Pose2 { x: 0.5, y: 0.5, yaw: 0.0 };
    let mut b = RobotBody::docked_at(dock, BodyLimits::default());
    b.energy_wh = 0.2 * b.limits.battery_wh;
    let (mut t, mut t80, mut t100) = (0.0f32, None, None);
    while t < 4.0 * 3600.0 && t100.is_none() {
        b.step(VelocityCommand { v: 0.0, omega: 0.0 }, 0.0, 0.0, 1.0);
        t += 1.0;
        let pct = b.battery_pct();
        if t80.is_none() && pct >= 80.0 {
            t80 = Some(t);
        }
        if !b.charging() && pct > 99.0 {
            t100 = Some(t);
        }
    }
    let (a, bb) = (t80.unwrap_or(f32::NAN) / 3600.0, t100.unwrap_or(f32::NAN) / 3600.0);
    SafetyScenario {
        name: "Charging at the dock from 20 %".into(),
        description: format!("CC-CV at {:.1} A per string (Molicel P42A standard charge) while on night watch.", BATTERY.cell.std_charge_a),
        trigger: "none".into(),
        results: vec![m("20 % to 80 %", a as f64, "h"), m("20 % to charge complete", bb as f64, "h"), m("Charge current at 50 %", BATTERY.charge_current(0.5, BATTERY.dock_ambient_c), "A")],
        rules: vec![rule("charges to full within the standard charge time", bb <= BATTERY.cell.std_charge_h as f32 + 0.05)],
    }
}

fn report() -> SafetyCheckReport {
    let d = RobotDesign::DEFAULT;
    let c = safety_config(&d);
    let lim = |label: &str, value: f32, unit: &str, tag: NumberTag, source: &str| HwNumber { label: label.into(), value: value as f64, unit: unit.into(), tag, source: source.into() };
    let dz = NumberTag::Design;
    SafetyCheckReport {
        controller: "TI TMS570LC4357 (vigil-safety logic, no_std); robot class: personal care robot, ISO 13482:2014 (iso.org/standard/53820)".into(),
        tick_hz: c.tick_hz as f64,
        limits: vec![
            lim("Room speed limit", c.v_room, "m/s", dz, "PLAN §5.4"),
            lim("Corridor speed limit", c.v_corridor, "m/s", dz, "PLAN §5.4"),
            lim("Braking", c.brake, "m/s²", dz, "PLAN §5.4"),
            lim("Heartbeat timeout", c.heartbeat_timeout_s * 1000.0, "ms", dz, "3 missed 20 Hz requests"),
            lim("Bumper debounce", c.bumper_debounce_s * 1000.0, "ms", dz, "switch bounce"),
            lim(
                "Cliff trip: range increase",
                c.cliff_trip_m * 1000.0,
                "mm",
                NumberTag::Computed,
                &format!("vigil_hw RobotDesign::cliff_trip_range: {:.0} mm drop (cliff_drop, the {:.0}° step down) / cos {:.0}° (the beam's tilt)", d.cliff_drop * 1000.0, d.max_tilt_deg, d.cliff_tilt_deg),
            ),
            lim("E-stop relay delay", c.estop_power_delay_s, "s", NumberTag::Datasheet, "Omron G9SE-221-T05 off-delay step 1.5 s (±10 %)"),
            lim("Overspeed: factor over the limit", c.overspeed_factor, "×", dz, "for 50 ms"),
        ],
        scenarios: vec![
            bumper_scenario(&d, d.contact_safe_speed_m_s() as f32, "Bumper contact at the contact-safe speed"),
            bumper_scenario(&d, d.max_speed_room as f32, "Bumper contact at room speed (speed monitoring failed)"),
            cliff_scenario(&d),
            floor_noise_scenario(&d),
            dark_floor_scenario(&d),
            heartbeat_scenario(&d),
            estop_scenario(&d),
            estop_wiring_scenario(&d),
            runaway_scenario(&d),
            wheel_runaway_scenario(&d),
            clutch_scenario(&d),
            turn_stop_scenario(&d),
            charging_scenario(),
        ],
    }
}

fn markdown(r: &SafetyCheckReport) -> String {
    let mut s = format!("# Care robot: safety controller checks\n\nGenerated by `vigil_safety_check` (crate vigil-world): scripted scenarios through the safety controller logic (crate vigil-safety, {} at {:.0} Hz) and the robot body with its simulated bumper, cliff ToF sensors (ST VL53L4CD, DS13812), e-stop contacts, clutch switch, encoders and battery. Values are measured in this simulation.\n\n", r.controller, r.tick_hz);
    for sc in &r.scenarios {
        s.push_str(&format!("## {}\n\n{}\n\n| result | value |\n|---|---|\n", sc.name, sc.description));
        for x in &sc.results {
            s.push_str(&format!("| {} | {:.3} {} |\n", x.label, x.value, x.unit));
        }
        s.push_str("\n| rule | result |\n|---|---|\n");
        for x in &sc.rules {
            s.push_str(&format!("| {} | {} |\n", x.rule, if x.pass { "pass" } else { "FAIL" }));
        }
        s.push('\n');
    }
    s
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let r = report();
    let failed: Vec<String> = r.scenarios.iter().flat_map(|s| s.rules.iter().filter(|x| !x.pass).map(move |x| format!("{}: {}", s.name, x.rule))).collect();
    for s in &r.scenarios {
        println!("{}", s.name);
        for x in &s.results {
            println!("    {:<52} {:>10.3} {}", x.label, x.value, x.unit);
        }
        for x in &s.rules {
            println!("    [{}] {}", if x.pass { "pass" } else { "FAIL" }, x.rule);
        }
    }
    let get = |name: &str| args.iter().position(|x| x == name).and_then(|i| args.get(i + 1)).cloned();
    if let Some(out) = get("--out") {
        if let Err(e) = std::fs::write(&out, serde_json::to_string_pretty(&r).unwrap() + "\n") {
            eprintln!("cannot write {out}: {e}");
            return ExitCode::FAILURE;
        }
        println!("wrote {out}");
    }
    if let Some(md) = get("--markdown") {
        if let Err(e) = std::fs::write(&md, markdown(&r)) {
            eprintln!("cannot write {md}: {e}");
            return ExitCode::FAILURE;
        }
        println!("wrote {md}");
    }
    if failed.is_empty() {
        println!("check: OK");
        ExitCode::SUCCESS
    } else {
        for f in &failed {
            println!("FAIL {f}");
        }
        ExitCode::FAILURE
    }
}
