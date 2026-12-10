//! The controller's state machine and command shaping.
//!
//! ```text
//! power on
//!  │
//!  ▼
//! Boot ──reset + heartbeat──► Ready ──any stop cause──► Stopping(cause)
//!                              ▲                            │ standstill (both wheels),
//!                              │                            │ or a wheel does not follow
//!                              │                            │ its braking ramp (fault RAMP)
//!                              │                            ▼
//!                              │                        TorqueOff(cause)
//!                              │                            │
//!                              └───reset, cause cleared─────┘
//! ```
//!
//! In `Ready` the requested speed is clamped to the zone limit and reached
//! at the acceleration / braking limits. In `Stopping` the command ramps to
//! zero at the braking and yaw-acceleration limits; once both wheels,
//! measured and commanded, are below the standstill speed, torque is removed
//! (`TorqueOff`, latched). A wheel that does not follow its braking ramp has
//! torque removed at once (fault `RAMP`). The e-stop also opens motor power
//! through its delay relay after `estop_power_delay_s`, independent of this code.

use crate::config::SafetyConfig;
use crate::link::{MotionRequest, Status, Zone};
use crate::sensors::{CliffFilter, Debounce, EStopMonitor, OverspeedTimer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum StopReason {
    EStop,
    EStopWiring,
    Bumper,
    Cliff,
    Clutch,
    Overspeed,
    Heartbeat,
}

impl StopReason {
    /// The reason's code on the link. Code 8 was the walker hitch's overforce
    /// stop, removed with the hitch (walker delivery descoped 2026-11-15); it
    /// stays unassigned, so every other reason keeps its code.
    pub fn code(self) -> u8 {
        match self {
            StopReason::EStop => 1,
            StopReason::EStopWiring => 2,
            StopReason::Bumper => 3,
            StopReason::Cliff => 4,
            StopReason::Clutch => 5,
            StopReason::Overspeed => 6,
            StopReason::Heartbeat => 7,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            StopReason::EStop => "e-stop pressed",
            StopReason::EStopWiring => "e-stop contacts disagree",
            StopReason::Bumper => "bumper contact",
            StopReason::Cliff => "cliff (floor drop or no floor return)",
            StopReason::Clutch => "neck clutch slipped",
            StopReason::Overspeed => "measured speed above the limit",
            StopReason::Heartbeat => "main computer heartbeat lost",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum SafetyState {
    Boot,
    Ready,
    Stopping(StopReason),
    TorqueOff(StopReason),
}

impl SafetyState {
    pub fn code(self) -> u8 {
        match self {
            SafetyState::Boot => 0,
            SafetyState::Ready => 1,
            SafetyState::Stopping(_) => 2,
            SafetyState::TorqueOff(_) => 3,
        }
    }
    pub fn reason(self) -> Option<StopReason> {
        match self {
            SafetyState::Stopping(r) | SafetyState::TorqueOff(r) => Some(r),
            _ => None,
        }
    }
}

/// Raw inputs the controller reads each tick.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Inputs {
    /// Bumper switch segments, true = closed (pressed).
    pub bumper: [bool; 4],
    /// Latest cliff ToF results in mm (None = invalid status) and whether
    /// each one is a new measurement this tick.
    pub cliff_mm: [Option<u16>; 4],
    pub cliff_fresh: [bool; 4],
    /// Both normally-closed e-stop contacts, true = closed (not pressed).
    pub estop_closed: [bool; 2],
    pub clutch_slip: bool,
    /// Wheel ground speeds from the encoders, m/s, [left, right]: v − ω·r
    /// and v + ω·r with r = `SafetyConfig::wheel_offset_m`.
    pub wheel_m_s: [f32; 2],
}

impl Inputs {
    /// Everything clear, wheels still, no new cliff samples.
    pub const IDLE: Inputs = Inputs {
        bumper: [false; 4],
        cliff_mm: [None; 4],
        cliff_fresh: [false; 4],
        estop_closed: [true, true],
        clutch_slip: false,
        wheel_m_s: [0.0, 0.0],
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Outputs {
    pub state: SafetyState,
    /// Drivers may produce torque (STO released).
    pub torque_enabled: bool,
    /// Motor power through the e-stop path.
    pub motor_power: bool,
    /// Allowed command to the drivers.
    pub v_m_s: f32,
    pub omega_rad_s: f32,
    pub bumper_mask: u8,
    pub cliff_mask: u8,
    pub estop_pressed: bool,
    pub faults: u16,
    /// Coil power to the spring-applied holding brakes: true = released.
    /// Only with torque and motor power enabled and motion wanted (or within
    /// the idle hold after it); every stop path drops it and the springs brake.
    pub brake_released: bool,
}

/// Fault bits reported in the status frame.
pub mod fault {
    pub const ESTOP_WIRING: u16 = 1 << 0;
    pub const OVERSPEED: u16 = 1 << 1;
    pub const HEARTBEAT: u16 = 1 << 2;
    pub const LINK_CRC: u16 = 1 << 3;
    /// The drive did not follow the braking ramp; torque removed at once.
    pub const RAMP: u16 = 1 << 4;
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct SafetyController {
    cfg: SafetyConfig,
    state: SafetyState,
    t: f32,
    last_request_t: Option<f32>,
    req: MotionRequest,
    v: f32,
    omega: f32,
    bumper: [Debounce; 4],
    cliff: [CliffFilter; 4],
    estop: EStopMonitor,
    estop_since: Option<f32>,
    overspeed: OverspeedTimer,
    yaw_overspeed: OverspeedTimer,
    ramp_exceeded_for: f32,
    last_motion_t: f32,
    brake_release_t: Option<f32>,
    faults: u16,
    crc_errors: u16,
    status_seq: u8,
}

fn approach(x: f32, target: f32, max_step: f32) -> f32 {
    x + (target - x).clamp(-max_step, max_step)
}

impl SafetyController {
    pub fn new(cfg: SafetyConfig) -> Self {
        SafetyController {
            cfg,
            state: SafetyState::Boot,
            t: 0.0,
            last_request_t: None,
            req: MotionRequest { seq: 0, v_m_s: 0.0, omega_rad_s: 0.0, zone: Zone::Room, reset: false },
            v: 0.0,
            omega: 0.0,
            bumper: [Debounce::default(); 4],
            cliff: [CliffFilter::default(); 4],
            estop: EStopMonitor::default(),
            estop_since: None,
            overspeed: OverspeedTimer::default(),
            yaw_overspeed: OverspeedTimer::default(),
            ramp_exceeded_for: 0.0,
            last_motion_t: f32::NEG_INFINITY,
            brake_release_t: None,
            faults: 0,
            crc_errors: 0,
            status_seq: 0,
        }
    }

    pub fn config(&self) -> &SafetyConfig {
        &self.cfg
    }
    pub fn state(&self) -> SafetyState {
        self.state
    }
    pub fn time_s(&self) -> f32 {
        self.t
    }

    /// A valid motion request arrived over the link (it is also the heartbeat).
    pub fn on_request(&mut self, req: MotionRequest) {
        self.req = req;
        self.last_request_t = Some(self.t);
    }

    /// A frame failed its CRC.
    pub fn on_link_error(&mut self) {
        self.crc_errors = self.crc_errors.saturating_add(1);
        self.faults |= fault::LINK_CRC;
    }

    /// The speed limit now: the zone's.
    fn zone_limit(&self) -> f32 {
        match self.req.zone {
            Zone::Room => self.cfg.v_room,
            Zone::Corridor => self.cfg.v_corridor,
        }
    }

    /// The allowed command at each wheel, [left, right]: v ∓ ω·r. The
    /// overspeed checks use the base's speed and yaw rate (the wheels' mean and
    /// difference), as their limits are on those; standstill and the stop's
    /// ramp monitoring use each wheel, so a turn on the spot (mean wheel speed
    /// zero) is not read as stopped.
    fn wheel_command(&self) -> [f32; 2] {
        let w = self.omega * self.cfg.wheel_offset_m;
        [self.v - w, self.v + w]
    }

    /// One control period (1 / tick_hz).
    pub fn tick(&mut self, inp: &Inputs) -> Outputs {
        let dt = 1.0 / self.cfg.tick_hz;
        self.t += dt;
        let c = self.cfg;

        // Input conditioning.
        let mut bumper_mask = 0u8;
        for (i, d) in self.bumper.iter_mut().enumerate() {
            if d.update(inp.bumper[i], dt, c.bumper_debounce_s) {
                bumper_mask |= 1 << i;
            }
        }
        let mut cliff_mask = 0u8;
        for (i, f) in self.cliff.iter_mut().enumerate() {
            if f.update(inp.cliff_mm[i], inp.cliff_fresh[i], c.cliff_floor_range_m, c.cliff_trip_m, c.cliff_confirm) {
                cliff_mask |= 1 << i;
            }
        }
        let (estop_pressed, estop_wiring) = self.estop.update(inp.estop_closed, dt, c.estop_discrepancy_s);
        if estop_pressed {
            self.estop_since.get_or_insert(self.t);
        } else {
            self.estop_since = None;
        }
        if estop_wiring {
            self.faults |= fault::ESTOP_WIRING;
        }
        let measured = 0.5 * (inp.wheel_m_s[0] + inp.wheel_m_s[1]);
        // Overspeed: the base's speed (the mean wheel speed) against the zone
        // limit, and its yaw rate (the wheels' difference / 2r) against the
        // yaw-rate limit, each by the same factor for the same time. The mean
        // alone misses a spin or a one-wheel runaway: (0.8, 0) m/s has a mean
        // of 0.4 m/s and a yaw rate of 2.2 rad/s. Like the linear check, the yaw
        // check stops the robot from `Ready`; in `Stopping`, a wheel that does
        // not follow its ramp is the per-wheel ramp monitor's to stop.
        let yaw = (inp.wheel_m_s[1] - inp.wheel_m_s[0]) / (2.0 * c.wheel_offset_m);
        let linear = self.overspeed.update(measured, self.zone_limit() * c.overspeed_factor, dt, c.overspeed_time_s);
        let turning = self.yaw_overspeed.update(yaw, c.omega_max * c.overspeed_factor, dt, c.overspeed_time_s);
        let overspeed = linear || turning;
        if overspeed {
            self.faults |= fault::OVERSPEED;
        }
        let heartbeat_ok = self.last_request_t.is_some_and(|t0| self.t - t0 <= c.heartbeat_timeout_s);
        if self.last_request_t.is_some() && !heartbeat_ok {
            self.faults |= fault::HEARTBEAT;
        }

        let cause = if estop_wiring {
            Some(StopReason::EStopWiring)
        } else if estop_pressed {
            Some(StopReason::EStop)
        } else if bumper_mask != 0 {
            Some(StopReason::Bumper)
        } else if cliff_mask != 0 {
            Some(StopReason::Cliff)
        } else if inp.clutch_slip {
            Some(StopReason::Clutch)
        } else if overspeed {
            Some(StopReason::Overspeed)
        } else if self.last_request_t.is_some() && !heartbeat_ok {
            Some(StopReason::Heartbeat)
        } else {
            None
        };

        // State machine.
        self.state = match self.state {
            SafetyState::Boot | SafetyState::TorqueOff(_) if cause.is_none() && heartbeat_ok && self.req.reset => {
                self.faults = 0;
                SafetyState::Ready
            }
            SafetyState::Boot => SafetyState::Boot,
            SafetyState::Ready => match cause {
                Some(r) => SafetyState::Stopping(r),
                None => SafetyState::Ready,
            },
            SafetyState::Stopping(r) => {
                // Ramp monitoring and standstill wheel by wheel, against each
                // wheel's commanded ramp v ∓ ω·r: a turn on the spot has a zero
                // mean wheel speed, so the mean would read it as stopped.
                let cmd = self.wheel_command();
                let behind = (0..2).any(|i| inp.wheel_m_s[i].abs() > cmd[i].abs() + c.stop_monitor_margin_m_s);
                self.ramp_exceeded_for = if behind { self.ramp_exceeded_for + dt } else { 0.0 };
                let still = (0..2).all(|i| inp.wheel_m_s[i].abs() < c.standstill_m_s && cmd[i].abs() < c.standstill_m_s);
                if self.ramp_exceeded_for > c.stop_monitor_time_s {
                    self.faults |= fault::RAMP;
                    SafetyState::TorqueOff(r)
                } else if still {
                    SafetyState::TorqueOff(r)
                } else {
                    SafetyState::Stopping(r)
                }
            }
            s @ SafetyState::TorqueOff(_) => s,
        };

        // Holding brakes: released while motion is wanted (and for the idle
        // hold after it), only with torque and motor power; motion waits for
        // the brake's separation time after the release starts.
        let motor_power = self.estop_since.is_none_or(|t0| self.t - t0 < c.estop_power_delay_s);
        let torque_state = matches!(self.state, SafetyState::Ready | SafetyState::Stopping(_));
        let wants_motion = matches!(self.state, SafetyState::Stopping(_))
            || (self.state == SafetyState::Ready && (self.req.v_m_s != 0.0 || self.req.omega_rad_s != 0.0))
            || inp.wheel_m_s.iter().any(|w| w.abs() >= c.standstill_m_s);
        if wants_motion {
            self.last_motion_t = self.t;
        }
        let release = torque_state && motor_power && (wants_motion || self.t - self.last_motion_t < c.brake_idle_s);
        match (release, self.brake_release_t) {
            (true, None) => self.brake_release_t = Some(self.t),
            (false, Some(_)) => self.brake_release_t = None,
            _ => {}
        }
        let brake_free = self.brake_release_t.is_some_and(|t0| self.t - t0 >= c.brake_release_s);

        // Command shaping.
        let (v_target, w_target) = match self.state {
            SafetyState::Ready if brake_free => (
                self.req.v_m_s.clamp(-self.zone_limit(), self.zone_limit()),
                self.req.omega_rad_s.clamp(-c.omega_max, c.omega_max),
            ),
            _ => (0.0, 0.0),
        };
        let speeding_up = v_target.abs() > self.v.abs() && v_target * self.v >= 0.0;
        let a = if speeding_up { c.accel } else { c.brake };
        self.v = approach(self.v, v_target, a * dt);
        self.omega = approach(self.omega, w_target, c.alpha * dt);
        let torque_enabled = torque_state;
        if !torque_enabled {
            self.v = 0.0;
            self.omega = 0.0;
        }
        Outputs {
            brake_released: release,
            state: self.state,
            torque_enabled: torque_enabled && motor_power,
            motor_power,
            v_m_s: self.v,
            omega_rad_s: self.omega,
            bumper_mask,
            cliff_mask,
            estop_pressed,
            faults: self.faults,
        }
    }

    /// The status frame the controller sends back.
    pub fn status(&mut self, o: &Outputs) -> Status {
        self.status_seq = self.status_seq.wrapping_add(1);
        Status {
            seq: self.status_seq,
            state: o.state.code(),
            reason: o.state.reason().map(StopReason::code).unwrap_or(0),
            faults: o.faults,
            torque: o.torque_enabled,
            motor_power: o.motor_power,
            estop_pressed: o.estop_pressed,
            brake_released: o.brake_released,
            v_m_s: o.v_m_s,
            omega_rad_s: o.omega_rad_s,
            bumper: o.bumper_mask,
            cliff: o.cliff_mask,
            crc_errors: self.crc_errors,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The design's configuration (vigil-world tests/safety_config.rs holds it
    /// equal to `robot_body::safety_config(&RobotDesign::DEFAULT)`).
    const CFG: SafetyConfig = crate::config::DESIGN_DEFAULT;

    /// Turn on the spot at `omega` until steady, the wheels following the
    /// command one tick late; returns the wheel speeds [left, right].
    fn turning(c: &mut SafetyController, omega: f32) -> [f32; 2] {
        let r = CFG.wheel_offset_m;
        let turn = MotionRequest { seq: 0, v_m_s: 0.0, omega_rad_s: omega, zone: Zone::Room, reset: false };
        let mut wheels = [0.0f32; 2];
        for k in 0..2000 {
            if k % 50 == 0 {
                c.on_request(turn);
            }
            let mut i = Inputs::IDLE;
            i.wheel_m_s = wheels;
            let o = c.tick(&i);
            wheels = [o.v_m_s - o.omega_rad_s * r, o.v_m_s + o.omega_rad_s * r];
        }
        assert!((wheels[0] + omega * r).abs() < 1e-4 && (wheels[1] - omega * r).abs() < 1e-4, "turning on the spot at {omega} rad/s: {wheels:?}");
        wheels
    }

    fn req(v: f32, reset: bool) -> MotionRequest {
        MotionRequest { seq: 0, v_m_s: v, omega_rad_s: 0.0, zone: Zone::Room, reset }
    }

    /// Run with a simple plant that follows the allowed command exactly.
    fn run(c: &mut SafetyController, inp: &Inputs, v_req: f32, seconds: f32, wheel: &mut f32) -> Outputs {
        let mut o = c.tick(inp);
        let n = (seconds * CFG.tick_hz) as usize;
        for k in 0..n {
            if k % 50 == 0 {
                c.on_request(req(v_req, false));
            }
            let mut i = *inp;
            i.wheel_m_s = [*wheel; 2];
            o = c.tick(&i);
            *wheel = if o.torque_enabled { o.v_m_s } else { *wheel };
        }
        o
    }

    fn ready() -> SafetyController {
        let mut c = SafetyController::new(CFG);
        c.on_request(req(0.0, true));
        assert_eq!(c.tick(&Inputs::IDLE).state, SafetyState::Ready);
        c
    }

    #[test]
    fn boots_only_on_reset_with_a_heartbeat() {
        let mut c = SafetyController::new(CFG);
        assert_eq!(c.tick(&Inputs::IDLE).state, SafetyState::Boot);
        assert!(!c.tick(&Inputs::IDLE).torque_enabled);
        c.on_request(req(0.0, true));
        assert_eq!(c.tick(&Inputs::IDLE).state, SafetyState::Ready);
    }

    #[test]
    fn requests_are_clamped_to_the_zone_limit_and_ramped() {
        let mut c = ready();
        let mut w = 0.0;
        let o = run(&mut c, &Inputs::IDLE, 2.0, 0.5, &mut w);
        // The brakes release first (separation time), then the drive ramps at 0.6 m/s².
        let expected = 0.6 * (0.5 - CFG.brake_release_s);
        assert!((o.v_m_s - expected).abs() < 0.005, "0.6 m/s² for 0.5 s less the brake release: {}", o.v_m_s);
        let o = run(&mut c, &Inputs::IDLE, 2.0, 2.0, &mut w);
        assert!((o.v_m_s - 0.6).abs() < 1e-4, "clamped to the room limit: {}", o.v_m_s);
    }

    #[test]
    fn bumper_brakes_at_the_limit_then_removes_torque() {
        let mut c = ready();
        let mut w = 0.0;
        run(&mut c, &Inputs::IDLE, 0.6, 2.0, &mut w);
        let mut hit = Inputs::IDLE;
        hit.bumper[0] = true;
        let o = run(&mut c, &hit, 0.6, 0.3, &mut w);
        assert_eq!(o.state, SafetyState::Stopping(StopReason::Bumper));
        assert!((o.v_m_s - 0.305).abs() < 0.01, "1.0 m/s² after a 5 ms debounce: {}", o.v_m_s);
        let o = run(&mut c, &hit, 0.6, 0.5, &mut w);
        assert_eq!(o.state, SafetyState::TorqueOff(StopReason::Bumper));
        assert!(!o.torque_enabled);
        // Latched until a reset with the bumper released.
        c.on_request(req(0.0, true));
        assert_eq!(c.tick(&hit).state, SafetyState::TorqueOff(StopReason::Bumper));
        for _ in 0..5 {
            c.tick(&Inputs::IDLE);
        }
        c.on_request(req(0.0, true));
        assert_eq!(c.tick(&Inputs::IDLE).state, SafetyState::Ready);
    }

    /// A stop while turning on the spot (the mean wheel speed is zero
    /// throughout): the yaw command ramps down at the yaw-acceleration limit,
    /// both wheels with it, and torque comes off only once both wheels are at
    /// standstill, not on the first tick of the stop.
    #[test]
    fn a_stop_while_turning_on_the_spot_ramps_the_turn_down_then_removes_torque() {
        let (tick, r) = (1.0 / CFG.tick_hz, CFG.wheel_offset_m);
        for omega in [0.12f32, CFG.omega_max] {
            let mut c = ready();
            let mut wheels = turning(&mut c, omega);
            let turn = MotionRequest { seq: 0, v_m_s: 0.0, omega_rad_s: omega, zone: Zone::Room, reset: false };
            let mut hit = Inputs::IDLE;
            hit.bumper[0] = true;
            let (mut stop, mut off) = (None, None);
            for k in 1..=2000 {
                if k % 50 == 0 {
                    c.on_request(turn);
                }
                let mut i = hit;
                i.wheel_m_s = wheels;
                let o = c.tick(&i);
                let t = k as f32 * tick;
                if stop.is_none() && o.state == SafetyState::Stopping(StopReason::Bumper) {
                    stop = Some(t);
                }
                if matches!(o.state, SafetyState::TorqueOff(_)) {
                    off = Some((t, wheels, o.faults));
                    break;
                }
                let next = [o.v_m_s - o.omega_rad_s * r, o.v_m_s + o.omega_rad_s * r];
                for j in 0..2 {
                    assert!(wheels[j].abs() - next[j].abs() <= CFG.alpha * r * tick + 1e-6, "{omega} rad/s: wheel {j} within the yaw-acceleration limit at {t} s");
                }
                wheels = next;
            }
            let t_stop = stop.expect("braking starts");
            let (t_off, at_off, faults) = off.expect("torque comes off");
            let ramp_s = (omega * r - CFG.standstill_m_s) / (CFG.alpha * r);
            assert!((t_off - t_stop - ramp_s).abs() <= 3.0 * tick, "{omega} rad/s: torque off {} s after braking starts, the yaw ramp takes {ramp_s} s", t_off - t_stop);
            assert!(at_off.iter().all(|w| w.abs() < CFG.standstill_m_s), "{omega} rad/s: both wheels at standstill when torque comes off: {at_off:?}");
            assert_eq!(c.state(), SafetyState::TorqueOff(StopReason::Bumper));
            assert_eq!(faults & fault::RAMP, 0);
        }
    }

    /// A drive that keeps turning through a stop (each wheel holds its speed
    /// while the yaw command ramps down) fails the ramp monitor, wheel by
    /// wheel: torque off with fault RAMP once a wheel is above its ramp by the
    /// margin for longer than the monitor's time.
    #[test]
    fn a_drive_that_keeps_turning_through_a_stop_is_caught_by_the_ramp_monitor() {
        let (tick, r, omega) = (1.0 / CFG.tick_hz, CFG.wheel_offset_m, CFG.omega_max);
        let mut c = ready();
        let wheels = turning(&mut c, omega);
        let turn = MotionRequest { seq: 0, v_m_s: 0.0, omega_rad_s: omega, zone: Zone::Room, reset: false };
        let mut hit = Inputs::IDLE;
        hit.bumper[0] = true;
        hit.wheel_m_s = wheels;
        let (mut stop, mut off) = (None, None);
        for k in 1..=2000 {
            if k % 50 == 0 {
                c.on_request(turn);
            }
            let o = c.tick(&hit);
            let t = k as f32 * tick;
            if stop.is_none() && o.state == SafetyState::Stopping(StopReason::Bumper) {
                stop = Some(t);
            }
            if matches!(o.state, SafetyState::TorqueOff(_)) {
                off = Some((t, o.faults));
                break;
            }
        }
        let t_stop = stop.expect("braking starts");
        let (t_off, faults) = off.expect("torque comes off");
        let expected = CFG.stop_monitor_margin_m_s / (CFG.alpha * r) + CFG.stop_monitor_time_s;
        assert!((t_off - t_stop - expected).abs() <= 3.0 * tick, "torque off {} s after braking starts, expected {expected} s", t_off - t_stop);
        assert_ne!(faults & fault::RAMP, 0, "the ramp monitor's fault");
        assert_eq!(c.state(), SafetyState::TorqueOff(StopReason::Bumper));
    }

    #[test]
    fn lost_heartbeat_stops_the_robot() {
        let mut c = ready();
        let mut w = 0.0;
        run(&mut c, &Inputs::IDLE, 0.6, 2.0, &mut w);
        // No more requests: the main computer has died.
        let mut o = c.tick(&Inputs::IDLE);
        let mut t = 0.0;
        while o.state == SafetyState::Ready {
            let mut i = Inputs::IDLE;
            i.wheel_m_s = [w; 2];
            o = c.tick(&i);
            w = o.v_m_s;
            t += 1.0 / CFG.tick_hz;
        }
        assert_eq!(o.state, SafetyState::Stopping(StopReason::Heartbeat));
        assert!(t <= CFG.heartbeat_timeout_s + 0.05, "detected after {t} s");
    }

    #[test]
    fn estop_opens_motor_power_after_the_delay_even_if_moving() {
        let mut c = ready();
        let mut w = 0.0;
        run(&mut c, &Inputs::IDLE, 0.6, 2.0, &mut w);
        let mut press = Inputs::IDLE;
        press.estop_closed = [false, false];
        // Wheels that refuse to slow down (a failed driver): the relay still opens.
        press.wheel_m_s = [0.6, 0.6];
        let mut o = c.tick(&press);
        for _ in 0..((CFG.estop_power_delay_s + 0.1) * CFG.tick_hz) as usize {
            o = c.tick(&press);
        }
        assert!(!o.motor_power && !o.torque_enabled);
        assert_eq!(o.state.reason(), Some(StopReason::EStop));
    }

    #[test]
    fn brakes_are_released_only_with_torque_and_motor_power() {
        // Boot and Ready-at-rest: braked (the springs hold it).
        let mut c = SafetyController::new(CFG);
        assert!(!c.tick(&Inputs::IDLE).brake_released, "braked at boot");
        c.on_request(req(0.0, true));
        let o = c.tick(&Inputs::IDLE);
        assert_eq!(o.state, SafetyState::Ready);
        assert!(!o.brake_released, "braked at rest");
        // A motion request releases them; the drive waits out the separation time.
        let mut w = 0.0;
        let o = run(&mut c, &Inputs::IDLE, 0.3, 0.02, &mut w);
        assert!(o.brake_released && o.v_m_s == 0.0, "released, still waiting: {}", o.v_m_s);
        let o = run(&mut c, &Inputs::IDLE, 0.3, 0.05, &mut w);
        assert!(o.brake_released && o.v_m_s > 0.0);
        // At rest again: still released for the idle hold, then braked.
        let o = run(&mut c, &Inputs::IDLE, 0.0, 1.0, &mut w);
        assert!(o.brake_released && o.v_m_s == 0.0, "idle hold");
        let o = run(&mut c, &Inputs::IDLE, 0.0, 0.1, &mut w);
        assert!(!o.brake_released, "braked after the idle hold");
        // Torque removed (bumper stop latched): braked at once, even while rolling.
        run(&mut c, &Inputs::IDLE, 0.6, 2.0, &mut w);
        let mut hit = Inputs::IDLE;
        hit.bumper[0] = true;
        let mut o = run(&mut c, &hit, 0.6, 0.2, &mut w);
        assert!(o.brake_released, "Stopping: the drive brakes, the springs stay off");
        for _ in 0..(2.0 * CFG.tick_hz) as usize {
            if matches!(o.state, SafetyState::TorqueOff(_)) {
                break;
            }
            o = c.tick(&hit);
        }
        assert!(matches!(o.state, SafetyState::TorqueOff(_)), "{:?}", o.state);
        assert!(!o.brake_released && !o.torque_enabled);
        // E-stop: the relay opens the motor power and the brake coils with it.
        let mut c = ready();
        let mut w = 0.0;
        run(&mut c, &Inputs::IDLE, 0.6, 2.0, &mut w);
        let mut press = Inputs::IDLE;
        press.estop_closed = [false, false];
        press.wheel_m_s = [0.6, 0.6];
        let mut o = c.tick(&press);
        for _ in 0..((CFG.estop_power_delay_s + 0.1) * CFG.tick_hz) as usize {
            o = c.tick(&press);
        }
        assert!(!o.motor_power && !o.brake_released);
    }

    /// Wheels held at `wheels` [left, right] from a standstill in `Ready`:
    /// (when it left Ready, its state then, when torque came off, the faults then).
    fn held_wheels(wheels: [f32; 2]) -> (f32, SafetyState, f32, u16) {
        let tick = 1.0 / CFG.tick_hz;
        let mut c = ready();
        let mut i = Inputs::IDLE;
        i.wheel_m_s = wheels;
        let (mut left, mut off) = (None, None);
        for k in 1..=1000 {
            if k % 50 == 0 {
                c.on_request(req(0.0, false));
            }
            let o = c.tick(&i);
            let t = k as f32 * tick;
            if left.is_none() && o.state != SafetyState::Ready {
                left = Some((t, o.state));
            }
            if matches!(o.state, SafetyState::TorqueOff(_)) {
                off = Some((t, o.faults));
                break;
            }
        }
        let (t_left, state) = left.expect("leaves Ready");
        let (t_off, faults) = off.expect("torque comes off");
        (t_left, state, t_off, faults)
    }

    /// A one-wheel runaway, (0.8, 0) m/s: its mean, 0.4 m/s, is under the
    /// linear check's 1.1 × 0.6 m/s, but its yaw rate, 2.2 rad/s, is over
    /// 1.1 × omega_max. Overspeed after `overspeed_time_s`, then the per-wheel
    /// ramp monitor removes torque.
    #[test]
    fn a_one_wheel_runaway_is_caught_by_the_yaw_rate_check() {
        let (tick, wheels) = (1.0 / CFG.tick_hz, [0.8f32, 0.0]);
        let yaw = (wheels[1] - wheels[0]) / (2.0 * CFG.wheel_offset_m);
        assert!(0.5 * (wheels[0] + wheels[1]) < CFG.v_room * CFG.overspeed_factor, "the linear check alone misses it");
        assert!((yaw.abs() - 2.222).abs() < 1e-3 && yaw.abs() > CFG.omega_max * CFG.overspeed_factor, "{yaw} rad/s");
        let (t_left, state, t_off, faults) = held_wheels(wheels);
        assert_eq!(state, SafetyState::Stopping(StopReason::Overspeed));
        assert!((t_left - CFG.overspeed_time_s).abs() <= 2.0 * tick, "caught {t_left} s after the runaway");
        assert!((t_off - t_left - CFG.stop_monitor_time_s).abs() <= 3.0 * tick, "torque off {} s after braking starts", t_off - t_left);
        assert_eq!(faults & (fault::OVERSPEED | fault::RAMP), fault::OVERSPEED | fault::RAMP);
    }

    /// A pure spin above the yaw-rate limit (mean wheel speed zero) is overspeed.
    #[test]
    fn a_spin_above_the_yaw_rate_limit_is_overspeed() {
        let tick = 1.0 / CFG.tick_hz;
        let w = 1.2 * CFG.omega_max * CFG.wheel_offset_m;
        let (t_left, state, t_off, faults) = held_wheels([-w, w]);
        assert_eq!(state, SafetyState::Stopping(StopReason::Overspeed));
        assert!((t_left - CFG.overspeed_time_s).abs() <= 2.0 * tick, "caught {t_left} s after the spin starts");
        assert!((t_off - t_left - CFG.stop_monitor_time_s).abs() <= 3.0 * tick, "torque off {} s after braking starts", t_off - t_left);
        assert_eq!(faults & (fault::OVERSPEED | fault::RAMP), fault::OVERSPEED | fault::RAMP);
    }

    /// Driving at the limits trips neither overspeed check: the room and
    /// corridor limits with 1.5 rad/s, and a turn on the spot at omega_max.
    #[test]
    fn driving_at_the_speed_and_yaw_limits_is_not_overspeed() {
        let r = CFG.wheel_offset_m;
        for (v, zone) in [(CFG.v_room, Zone::Room), (CFG.v_corridor, Zone::Corridor), (0.0, Zone::Room)] {
            let mut c = ready();
            let m = MotionRequest { seq: 0, v_m_s: v, omega_rad_s: CFG.omega_max, zone, reset: false };
            let mut wheels = [0.0f32; 2];
            let mut o = c.tick(&Inputs::IDLE);
            for k in 0..3000 {
                if k % 50 == 0 {
                    c.on_request(m);
                }
                let mut i = Inputs::IDLE;
                i.wheel_m_s = wheels;
                o = c.tick(&i);
                assert_eq!(o.state, SafetyState::Ready, "{v} m/s in {zone:?}: at {k} ms");
                wheels = [o.v_m_s - o.omega_rad_s * r, o.v_m_s + o.omega_rad_s * r];
            }
            assert!((o.v_m_s - v).abs() < 1e-4 && (o.omega_rad_s - CFG.omega_max).abs() < 1e-4, "at the limits: {} m/s, {} rad/s", o.v_m_s, o.omega_rad_s);
            assert_eq!(o.faults & fault::OVERSPEED, 0);
        }
    }

    #[test]
    fn overspeed_is_detected() {
        let mut c = ready();
        let mut fast = Inputs::IDLE;
        fast.wheel_m_s = [0.8, 0.8];
        c.on_request(req(0.6, false));
        let mut o = c.tick(&fast);
        for _ in 0..100 {
            c.on_request(req(0.6, false));
            o = c.tick(&fast);
        }
        assert_eq!(o.state, SafetyState::Stopping(StopReason::Overspeed));
        assert!(o.faults & fault::OVERSPEED != 0);
    }
}
