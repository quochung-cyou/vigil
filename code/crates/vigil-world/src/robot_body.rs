//! Robot body: the hardware below the main computer.
//!
//! - Differential drive with the motor drivers following the safety
//!   controller's allowed command; when torque is removed the base coasts
//!   on rolling resistance.
//! - Rate-limited neck and head actuators.
//! - Battery: two 6S1P Molicel P42A packs with a BMS. It discharges by the
//!   power budget (docked night watch, or awake plus drive power) and
//!   charges CC-CV at the dock when the charging contacts mate.
//! - The safety controller (vigil-safety, the TMS570 logic) with its own
//!   sensors: bumper band, cliff ToF, e-stop contacts, neck clutch switch,
//!   wheel encoders. The main computer's command reaches the controller as
//!   an encoded link frame every control period (`step`); the controller
//!   runs at its own tick rate inside it.
//!
//! Every number comes from vigil-hw (`RobotDesign`, `power`, `battery`).
//! Physics level: planar unicycle kinematics with first-order actuators [D].
//! Contact forces, slip and threshold climbing are in the MuJoCo checks
//! (hardware/robot/MUJOCO_CHECKS.md), not here.

pub mod sensors;

use sensors::{CliffSensorModel, Noise, Surroundings, CLIFF_PERIOD_S};
use vigil_hw::battery::BATTERY;
use vigil_hw::{power, RobotDesign};
use vigil_nav::geom::wrap;
use vigil_nav::{Pose2, VelocityCommand};
use vigil_safety::controller::{Inputs, Outputs, SafetyController, SafetyState};
use vigil_safety::link::{Frame, FrameParser, Zone, MAX_FRAME};
use vigil_safety::{MainLink, SafetyConfig};

const G: f32 = 9.81;

#[derive(Clone, Copy, Debug)]
pub struct BodyLimits {
    pub max_accel_m_s2: f32,
    pub max_alpha_rad_s2: f32,
    pub neck_rate_m_s: f32,
    pub head_rate_rad_s: f32,
    /// Battery energy (vigil-hw battery: 2 × 6S1P Molicel P42A).
    pub battery_wh: f32,
    /// Battery-side power awake at standstill (vigil-hw power budget).
    pub idle_power_w: f32,
    /// Battery-side power docked on night watch (vigil-hw power budget).
    pub docked_power_w: f32,
    /// Extra battery-side power per m/s (rolling resistance / drivetrain).
    pub drive_power_w_per_m_s: f32,
}

impl Default for BodyLimits {
    fn default() -> Self {
        let d = RobotDesign::DEFAULT;
        let p = power::totals(&d);
        BodyLimits {
            max_accel_m_s2: d.max_accel as f32,
            max_alpha_rad_s2: d.max_alpha as f32,
            neck_rate_m_s: d.neck_rate as f32,
            head_rate_rad_s: d.head_rate as f32,
            battery_wh: BATTERY.energy_wh() as f32,
            idle_power_w: p.awake_w as f32,
            docked_power_w: p.docked_w as f32,
            drive_power_w_per_m_s: p.drive_w_per_m_s as f32,
        }
    }
}

/// The safety controller's configuration, from the design.
pub fn safety_config(d: &RobotDesign) -> SafetyConfig {
    SafetyConfig {
        tick_hz: d.safety_tick_hz as f32,
        v_room: d.max_speed_room as f32,
        v_corridor: d.max_speed_corridor as f32,
        omega_max: d.max_omega as f32,
        accel: d.max_accel as f32,
        brake: d.max_brake as f32,
        alpha: d.max_alpha as f32,
        overspeed_factor: 1.1,
        overspeed_time_s: 0.05,
        heartbeat_timeout_s: 0.15,
        bumper_debounce_s: d.bumper_debounce_s as f32,
        cliff_floor_range_m: d.cliff_floor_range() as f32,
        cliff_trip_m: d.cliff_trip_range() as f32,
        cliff_confirm: 2,
        estop_discrepancy_s: 0.05,
        // Long enough to brake from the corridor limit, then 0.2 s margin [D].
        // The safety relay's off-delay (Omron G9SE-221-T05 set to 1.5 s).
        estop_power_delay_s: d.estop_relay_delay_s as f32,
        standstill_m_s: 0.01,
        wheel_offset_m: d.wheel_offset as f32,
        stop_monitor_margin_m_s: 0.1,
        stop_monitor_time_s: 0.1,
        brake_release_s: d.brake_release_s as f32,
        brake_idle_s: 1.0,
    }
}

pub fn cliff_models(d: &RobotDesign) -> [CliffSensorModel; 4] {
    let mounts = d.cliff_positions();
    let mut out = [CliffSensorModel { mount: [0.0; 2], azimuth: 0.0, height: 0.0, tilt: 0.0 }; 4];
    for (i, m) in mounts.iter().enumerate() {
        out[i] = CliffSensorModel {
            mount: [m[0] as f32, m[1] as f32],
            azimuth: d.cliff_angles_deg[i].to_radians() as f32,
            height: d.cliff_height as f32,
            tilt: d.cliff_tilt_deg.to_radians() as f32,
        };
    }
    out
}

/// The holding brakes' torque as a fraction of nominal, from the datasheet
/// switching times (catalogue K.891 Table 6, DC-side switching):
/// - engaging: no torque for the response delay t11, then a linear rise to
///   full torque at the connection time t1;
/// - releasing: the torque falls linearly to zero over the separation time t2.
///
/// Starts applied: a powered-down robot is braked.
#[derive(Clone, Copy, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Brakes {
    released_cmd: bool,
    since_s: f32,
    /// Torque fraction when the last command change happened.
    from: f32,
    pub fraction: f32,
}

impl Default for Brakes {
    fn default() -> Self {
        Brakes { released_cmd: false, since_s: f32::INFINITY, from: 1.0, fraction: 1.0 }
    }
}

impl Brakes {
    /// Advance by `dt` with the controller's release command; returns the torque fraction.
    pub fn step(&mut self, released: bool, dt: f32, d: &RobotDesign) -> f32 {
        if released != self.released_cmd {
            self.released_cmd = released;
            self.since_s = 0.0;
            self.from = self.fraction;
        } else {
            self.since_s += dt;
        }
        let t = self.since_s;
        self.fraction = if released {
            let t2 = d.brake_release_s as f32;
            (self.from * (1.0 - t / t2)).max(0.0)
        } else {
            let (t11, t1) = (d.brake_response_s as f32, d.brake_connect_s as f32);
            if t < t11 {
                self.from
            } else {
                (self.from + (1.0 - self.from) * ((t - t11) / (t1 - t11))).min(1.0)
            }
        };
        self.fraction
    }
}

/// Counters for the safety scenarios and the recordings.
#[derive(Clone, Debug, Default)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct BodyStats {
    /// (time s, state) every time the controller's state changes.
    pub transitions: Vec<(f32, SafetyState)>,
    /// Deepest bumper compression seen, metres.
    pub max_compression_m: f32,
    /// Controller time of the first raw bumper switch closure.
    pub first_contact_s: Option<f32>,
    /// Largest per-tick deceleration while the drive had torque, m/s².
    pub max_decel_m_s2: f32,
}

#[derive(Clone, Debug)]
pub struct RobotBody {
    pub pose: Pose2,
    pub v: f32,
    pub omega: f32,
    pub neck_m: f32,
    pub head_pitch: f32,
    pub energy_wh: f32,
    pub limits: BodyLimits,
    pub design: RobotDesign,
    /// Speed zone the main computer reports (room unless told otherwise).
    pub zone: Zone,
    /// What the bumper and cliff sensors can meet.
    pub surroundings: Surroundings,
    /// NIR reflectance of the floor under the cliff sensors (vigil-optics material table).
    pub floor_reflectance: f32,
    /// Where the charging contacts are, if this body has a dock.
    pub dock: Option<Pose2>,
    /// Scenario inputs: the e-stop button, a stuck contact, the neck clutch,
    /// and a failed motor driver that holds this speed whatever it is told.
    pub estop_pressed: bool,
    pub estop_stuck_closed: bool,
    pub clutch_slip: bool,
    pub driver_fault_v: Option<f32>,
    /// Failed motor drivers that hold these wheel speeds, [left, right] m/s,
    /// whatever they are told (a one-wheel runaway, a spin).
    pub driver_fault_wheels: Option<[f32; 2]>,
    /// The main computer stops sending requests (crashed process).
    pub main_computer_silent: bool,
    pub safety: SafetyController,
    pub link: MainLink,
    pub last_safety: Option<Outputs>,
    /// Charge current into the battery, A (0 when not charging).
    pub charge_a: f32,
    /// The two spring-applied holding brakes (mayr ROBA-stop-M size 2).
    pub brakes: Brakes,
    pub stats: BodyStats,
    /// The cliff noise check (vigil_cliff_noise): when set, each fresh cliff reading k is `cliff_script[k]` (the
    /// last entry repeating) instead of the sensor model's noisy measurement.
    pub cliff_script: Option<Vec<[Option<u16>; 4]>>,
    /// When set, every fresh cliff reading appends the pose and the four sensors' true slant ranges (m).
    pub cliff_record: Option<Vec<(Pose2, [f32; 4])>>,
    cliff: [CliffSensorModel; 4],
    cliff_last: [Option<u16>; 4],
    cliff_timer: f32,
    cliff_readings: usize,
    noise: Noise,
    rx_mcu: FrameParser,
    rx_main: FrameParser,
}

fn approach(x: f32, target: f32, max_step: f32) -> f32 {
    x + (target - x).clamp(-max_step, max_step)
}

/// A body's neck extension when it starts, m [D].
pub const START_NECK_M: f32 = 0.7;
/// A body's head pitch when it starts, rad [D] (negative looks down).
pub const START_HEAD_PITCH_RAD: f32 = -0.3;
/// A body's battery charge when it starts, a share of `BodyLimits::battery_wh` [D].
pub const START_CHARGE: f32 = 0.9;

/// Everything a `RobotBody` has become, for the simulator's checkpoint: its
/// motion, energy, the safety controller and its link, the brakes, the cliff
/// sensors and their noise, every fault a test set, and the cliff noise
/// check's script, record and reading count. Its limits, its design
/// (vigil-hw, the one source of the hardware) and the floor's reflectance
/// are what it was built with.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct RobotBodyState {
    pose: Pose2,
    v: f32,
    omega: f32,
    neck_m: f32,
    head_pitch: f32,
    energy_wh: f32,
    zone: Zone,
    surroundings: Surroundings,
    dock: Option<Pose2>,
    estop_pressed: bool,
    estop_stuck_closed: bool,
    clutch_slip: bool,
    driver_fault_v: Option<f32>,
    driver_fault_wheels: Option<[f32; 2]>,
    main_computer_silent: bool,
    safety: SafetyController,
    link: MainLink,
    last_safety: Option<Outputs>,
    charge_a: f32,
    brakes: Brakes,
    stats: BodyStats,
    cliff_script: Option<Vec<[Option<u16>; 4]>>,
    cliff_record: Option<Vec<(Pose2, [f32; 4])>>,
    cliff: [CliffSensorModel; 4],
    cliff_last: [Option<u16>; 4],
    cliff_timer: f32,
    cliff_readings: usize,
    noise: Noise,
    rx_mcu: FrameParser,
    rx_main: FrameParser,
}

impl RobotBody {
    pub fn state(&self) -> RobotBodyState {
        let RobotBody {
            pose,
            v,
            omega,
            neck_m,
            head_pitch,
            energy_wh,
            limits: _,
            design: _,
            zone,
            surroundings,
            floor_reflectance: _,
            dock,
            estop_pressed,
            estop_stuck_closed,
            clutch_slip,
            driver_fault_v,
            driver_fault_wheels,
            main_computer_silent,
            safety,
            link,
            last_safety,
            charge_a,
            brakes,
            stats,
            cliff_script,
            cliff_record,
            cliff,
            cliff_last,
            cliff_timer,
            cliff_readings,
            noise,
            rx_mcu,
            rx_main,
        } = self;
        RobotBodyState {
            pose: *pose,
            v: *v,
            omega: *omega,
            neck_m: *neck_m,
            head_pitch: *head_pitch,
            energy_wh: *energy_wh,
            zone: *zone,
            surroundings: surroundings.clone(),
            dock: *dock,
            estop_pressed: *estop_pressed,
            estop_stuck_closed: *estop_stuck_closed,
            clutch_slip: *clutch_slip,
            driver_fault_v: *driver_fault_v,
            driver_fault_wheels: *driver_fault_wheels,
            main_computer_silent: *main_computer_silent,
            safety: safety.clone(),
            link: link.clone(),
            last_safety: *last_safety,
            charge_a: *charge_a,
            brakes: *brakes,
            stats: stats.clone(),
            cliff_script: cliff_script.clone(),
            cliff_record: cliff_record.clone(),
            cliff: *cliff,
            cliff_last: *cliff_last,
            cliff_timer: *cliff_timer,
            cliff_readings: *cliff_readings,
            noise: noise.clone(),
            rx_mcu: rx_mcu.clone(),
            rx_main: rx_main.clone(),
        }
    }

    /// Continue from `s` (`state` of a body built as this one was).
    pub fn set_state(&mut self, s: RobotBodyState) {
        let RobotBodyState {
            pose,
            v,
            omega,
            neck_m,
            head_pitch,
            energy_wh,
            zone,
            surroundings,
            dock,
            estop_pressed,
            estop_stuck_closed,
            clutch_slip,
            driver_fault_v,
            driver_fault_wheels,
            main_computer_silent,
            safety,
            link,
            last_safety,
            charge_a,
            brakes,
            stats,
            cliff_script,
            cliff_record,
            cliff,
            cliff_last,
            cliff_timer,
            cliff_readings,
            noise,
            rx_mcu,
            rx_main,
        } = s;
        self.pose = pose;
        self.v = v;
        self.omega = omega;
        self.neck_m = neck_m;
        self.head_pitch = head_pitch;
        self.energy_wh = energy_wh;
        self.zone = zone;
        self.surroundings = surroundings;
        self.dock = dock;
        self.estop_pressed = estop_pressed;
        self.estop_stuck_closed = estop_stuck_closed;
        self.clutch_slip = clutch_slip;
        self.driver_fault_v = driver_fault_v;
        self.driver_fault_wheels = driver_fault_wheels;
        self.main_computer_silent = main_computer_silent;
        self.safety = safety;
        self.link = link;
        self.last_safety = last_safety;
        self.charge_a = charge_a;
        self.brakes = brakes;
        self.stats = stats;
        self.cliff_script = cliff_script;
        self.cliff_record = cliff_record;
        self.cliff = cliff;
        self.cliff_last = cliff_last;
        self.cliff_timer = cliff_timer;
        self.cliff_readings = cliff_readings;
        self.noise = noise;
        self.rx_mcu = rx_mcu;
        self.rx_main = rx_main;
    }

    pub fn new(pose: Pose2, limits: BodyLimits) -> Self {
        let design = RobotDesign::DEFAULT;
        RobotBody {
            pose,
            v: 0.0,
            omega: 0.0,
            neck_m: START_NECK_M,
            head_pitch: START_HEAD_PITCH_RAD,
            energy_wh: limits.battery_wh * START_CHARGE,
            limits,
            design,
            zone: Zone::Room,
            surroundings: Surroundings::default(),
            floor_reflectance: vigil_optics::scene::Material::OakFloor.reflectance() as f32,
            dock: None,
            estop_pressed: false,
            estop_stuck_closed: false,
            clutch_slip: false,
            driver_fault_v: None,
            driver_fault_wheels: None,
            main_computer_silent: false,
            safety: SafetyController::new(safety_config(&design)),
            link: MainLink::new(),
            last_safety: None,
            charge_a: 0.0,
            brakes: Brakes::default(),
            stats: BodyStats::default(),
            cliff_script: None,
            cliff_record: None,
            cliff: cliff_models(&design),
            cliff_last: [None; 4],
            cliff_timer: 0.0,
            cliff_readings: 0,
            noise: Noise::new(0x5AFE),
            rx_mcu: FrameParser::default(),
            rx_main: FrameParser::default(),
        }
    }

    /// A body that starts on its charging dock.
    pub fn docked_at(pose: Pose2, limits: BodyLimits) -> Self {
        let mut b = Self::new(pose, limits);
        b.dock = Some(pose);
        b
    }

    pub fn safety_state(&self) -> SafetyState {
        self.safety.state()
    }

    /// The charging contacts mate: within the design tolerance of the dock, at rest.
    pub fn on_dock(&self) -> bool {
        self.dock.is_some_and(|d| {
            let dist = (self.pose.x - d.x).hypot(self.pose.y - d.y);
            let dyaw = wrap(self.pose.yaw - d.yaw).abs();
            dist <= self.design.dock_tolerance_m as f32 && dyaw <= (self.design.dock_tolerance_deg as f32).to_radians() && self.v.abs() < 0.01
        })
    }

    fn inputs(&mut self, dt: f32) -> Inputs {
        let d = &self.design;
        let (bumper, compression) = self.surroundings.bumper(&self.pose, d.bumper_radius as f32, d.bumper_pretravel as f32, d.bumper_segments);
        self.stats.max_compression_m = self.stats.max_compression_m.max(compression);
        if bumper.iter().any(|&b| b) && self.stats.first_contact_s.is_none() {
            self.stats.first_contact_s = Some(self.safety.time_s());
        }
        self.cliff_timer += dt;
        let fresh = self.cliff_timer >= CLIFF_PERIOD_S;
        if fresh {
            self.cliff_timer -= CLIFF_PERIOD_S;
            let k = self.cliff_readings;
            self.cliff_readings += 1;
            if let Some(log) = self.cliff_record.as_mut() {
                let pose = self.pose;
                log.push((pose, std::array::from_fn(|i| self.cliff[i].true_range(&pose, &self.surroundings))));
            }
            match &self.cliff_script {
                Some(s) if !s.is_empty() => self.cliff_last = s[k.min(s.len() - 1)],
                _ => {
                    for i in 0..4 {
                        let g = self.noise.gauss();
                        self.cliff_last[i] = self.cliff[i].measure(&self.pose, &self.surroundings, self.floor_reflectance, g);
                    }
                }
            }
        }
        let w = d.wheel_offset as f32;
        Inputs {
            bumper,
            cliff_mm: self.cliff_last,
            cliff_fresh: [fresh; 4],
            estop_closed: [!self.estop_pressed, !self.estop_pressed || self.estop_stuck_closed],
            clutch_slip: self.clutch_slip,
            wheel_m_s: [self.v - self.omega * w, self.v + self.omega * w],
        }
    }

    pub fn step(&mut self, cmd: VelocityCommand, neck_target: f32, pitch_target: f32, dt: f32) {
        // Main computer → controller: one request per control period, through the codec.
        let mut buf = [0u8; MAX_FRAME];
        if !self.main_computer_silent {
            let req = self.link.request(cmd.v, cmd.omega, self.zone, dt);
            let n = Frame::Request(req).encode(&mut buf);
            for &b in &buf[..n] {
                if let Some(Frame::Request(r)) = self.rx_mcu.push(b) {
                    self.safety.on_request(r);
                }
            }
        }
        let tick = 1.0 / self.safety.config().tick_hz;
        let ticks = (dt / tick).round().max(1.0) as usize;
        let sub = dt / ticks as f32;
        let coast = power::ROLLING_RESISTANCE as f32 * G;
        let mut out = None;
        for _ in 0..ticks {
            let inp = self.inputs(sub);
            let o = self.safety.tick(&inp);
            if self.stats.transitions.last().map(|x| x.1) != Some(o.state) {
                self.stats.transitions.push((self.safety.time_s(), o.state));
            }
            let brake = self.brakes.step(o.brake_released, sub, &self.design);
            if let Some(vf) = self.driver_fault_v.filter(|_| o.torque_enabled) {
                self.v = vf;
            } else if let Some([l, r]) = self.driver_fault_wheels.filter(|_| o.torque_enabled) {
                let w = self.design.wheel_offset as f32;
                self.v = 0.5 * (l + r);
                self.omega = (r - l) / (2.0 * w);
            } else if o.torque_enabled {
                let decel = (self.v.abs() - o.v_m_s.abs()) / sub;
                if self.v * o.v_m_s >= 0.0 {
                    self.stats.max_decel_m_s2 = self.stats.max_decel_m_s2.max(decel);
                }
                self.v = o.v_m_s;
                self.omega = o.omega_rad_s;
            } else {
                // No drive torque: rolling resistance plus the spring brakes (wheel-axle).
                let decel = coast + brake * self.design.brake_decel() as f32;
                self.v = approach(self.v, 0.0, decel * sub);
                self.omega = approach(self.omega, 0.0, self.limits.max_alpha_rad_s2 * sub);
            }
            let mid = self.pose.yaw + 0.5 * self.omega * sub;
            self.pose.x += self.v * mid.cos() * sub;
            self.pose.y += self.v * mid.sin() * sub;
            self.pose.yaw = wrap(self.pose.yaw + self.omega * sub);
            out = Some(o);
        }
        // Controller → main computer: the status frame.
        if let Some(o) = out {
            let st = self.safety.status(&o);
            let n = Frame::Status(st).encode(&mut buf);
            for &b in &buf[..n] {
                if let Some(Frame::Status(s)) = self.rx_main.push(b) {
                    self.link.on_status(s);
                }
            }
            self.last_safety = Some(o);
        }
        self.neck_m = approach(self.neck_m, neck_target, self.limits.neck_rate_m_s * dt);
        self.head_pitch = approach(self.head_pitch, pitch_target, self.limits.head_rate_rad_s * dt);
        self.step_energy(dt);
    }

    /// On the dock the dock supply powers the loads (power path) and charges
    /// the battery CC-CV; off the dock the battery carries the loads.
    fn step_energy(&mut self, dt: f32) {
        let soc = (self.energy_wh / self.limits.battery_wh) as f64;
        let net_w = if self.on_dock() {
            self.charge_a = BATTERY.charge_current(soc, BATTERY.dock_ambient_c) as f32;
            self.charge_a * BATTERY.volts_per_ah() as f32
        } else {
            self.charge_a = 0.0;
            -(self.limits.idle_power_w + self.limits.drive_power_w_per_m_s * self.v.abs())
        };
        self.energy_wh = (self.energy_wh + net_w * dt / 3600.0).clamp(0.0, self.limits.battery_wh);
    }

    /// Power the dock supplies right now: the docked loads plus the charge (W).
    pub fn dock_supply_w(&self) -> f32 {
        if self.on_dock() {
            self.limits.docked_power_w + self.charge_a * BATTERY.bus_v()[2] as f32 / BATTERY.charger_efficiency as f32
        } else {
            0.0
        }
    }

    pub fn battery_pct(&self) -> f32 {
        100.0 * self.energy_wh / self.limits.battery_wh
    }

    pub fn charging(&self) -> bool {
        self.charge_a > 0.0
    }

    /// Point `d` metres ahead of the base centre (where a pushed aid sits).
    pub fn ahead(&self, d: f32) -> [f32; 2] {
        [self.pose.x + d * self.pose.yaw.cos(), self.pose.y + d * self.pose.yaw.sin()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acceleration_is_limited() {
        let mut b = RobotBody::new(Pose2::default(), BodyLimits::default());
        // Boot: the first request carries the reset; the drive ramps at 0.6 m/s².
        b.step(VelocityCommand { v: 1.0, omega: 0.0 }, 0.7, 0.0, 0.1);
        assert!(b.v > 0.0 && b.v <= 0.06 + 1e-4, "{}", b.v);
        for _ in 0..30 {
            b.step(VelocityCommand { v: 1.0, omega: 0.0 }, 0.7, 0.0, 0.1);
        }
        assert!((b.v - 0.6).abs() < 1e-4, "clamped to the room limit by the controller: {}", b.v);
    }

    #[test]
    fn limits_come_from_the_design() {
        let l = BodyLimits::default();
        assert!((l.battery_wh - 186.0).abs() < 1e-3);
        assert!(l.docked_power_w < l.idle_power_w);
    }

    #[test]
    fn charges_on_the_dock() {
        let dock = Pose2 { x: 1.0, y: 1.0, yaw: 0.0 };
        let mut b = RobotBody::docked_at(dock, BodyLimits::default());
        b.energy_wh = 0.2 * b.limits.battery_wh;
        let e0 = b.energy_wh;
        for _ in 0..600 {
            b.step(VelocityCommand { v: 0.0, omega: 0.0 }, 0.0, 0.0, 0.1);
        }
        assert!(b.charging());
        // CC phase: 8.4 A × the pack's 22.1 V per Ah for one minute; the dock carries the loads.
        let expected = BATTERY.charge_current(0.2, BATTERY.dock_ambient_c) * BATTERY.volts_per_ah() / 60.0;
        assert!(((b.energy_wh - e0) as f64 - expected).abs() < 0.05, "{} Wh after a minute, expected {expected}", b.energy_wh - e0);
    }
}
