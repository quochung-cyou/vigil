//! The drives' speed loop: the maxon EPOS4's PI velocity controller as one law, run by
//! vigil-world (its MuJoCo robot, `MujocoBody::drive`) and by hardware/tools/mjcf_check.py,
//! and the step and ramp responses both check it against (`table_json`,
//! hardware/robot/drive_loop.json).
//!
//! What maxon documents (datasheets.rs `maxon-epos4-appnotes`, `maxon-epos4-firmware`):
//! - "Velocity regulation is implemented with a digital PI controller" (Firmware Specification
//!   §6.2.63), C(s) = K_P + K_I / s (Application Notes §2.3.2), sampled at Ts = 0.4 ms (§2.3.2;
//!   the 60/20's hardware reference: "PI speed controller 2.5 kHz (400 µs)"). Velocity and
//!   acceleration feed-forward are added after the PI (Figure 2-4); in «Cyclic Velocity Mode»
//!   the velocity feed-forward acts only with the setpoint interpolator on (§2.3.4), and both
//!   gains default to 0 (Firmware Specification §6.2.63.3-4). The model has none [D].
//! - Anti-windup: "An anti-windup algorithm is implemented to prevent integration wind-up in
//!   PI controller, when the actuators are saturated" (§2.3.2). maxon's simulation model of
//!   the loop (Figure 2-8) is a limited integrator: the integral of K_I·error is held within
//!   ±Imax (the block marked "Anti-windup"), and the sum with K_P·error and the feed-forwards
//!   within ±Imax again ("Current Limits"), Imax being the motor's nominal current or the
//!   output current limit "depending on I2t level motor" (§2.5.1.2).
//! - Gains: set by EPOS Studio's regulation tuning, which identifies the drive train (§2.4);
//!   maxon publishes the tuned results of four systems (Tables 2-14, 2-15, 2-17, 2-19) but no
//!   rule. So `kp` keeps its derivation and `ti_s` is [D] (below).
//!
//! The law, at the physics step h (`mjcf::TIMESTEP_S`, 1 ms; the EPOS4 samples 2.5 times as
//! often, which the 42 ms integral cannot tell apart), per wheel, ω_c the commanded and ω_k
//! the measured wheel speed at the step's start, τ_max the cap (`RobotDesign::wheel_torque_max_nm`):
//!   I_k   = clamp(I_{k-1} + ki·h·(ω_c − ω_k), ±τ_max)     the limited integrator (Figure 2-8)
//!   ctrl  = kp·ω_c + I_k                                   what the MJCF's drive actuator takes
//!   τ(ω)  = clamp(ctrl − kp·ω, ±τ_max)                     the torque, at the wheel's speed ω
//! The actuator (`mjcf::robot`) is a torque source whose bias is −kp·ω, so MuJoCo evaluates
//! τ(ω) at every RK4 stage: the proportional term acts on the wheel's speed within the step,
//! as the 2.5 kHz loop does, not on the speed sampled at its start. A torque held over the
//! step (a `motor` set to τ(ω_k)) is unstable on a wheel the floor does not hold (skidding or
//! lifted: h·kp/J_free = 2.5, a sampled loop needs < 2); in the RK4 stages it stays inside
//! RK4's bound (about 2.8; hardware/tools/mjcf_check.py --stability shows both).

use crate::design::RobotDesign;
use crate::mass::MassModel;

/// The high-load turn, a test load for the table [D]: 2.3 N·m opposing each wheel at a 0.03 m/s
/// wheel command (m/s at the tyre). The value is the load SIM-PHYS measured on 2026-11-15 in a
/// turn with a walker coupled, a case since descoped. It is the load a P-only loop could not
/// carry: its error, load / kp ≈ 0.33 rad/s, is 88 % of the 0.375 rad/s command.
pub const HIGH_LOAD_TEST_NM: f64 = 2.3;
pub const HIGH_LOAD_TEST_WHEEL_M_S: f64 = 0.03;

/// The drive motor's nominal (max. continuous) torque, N·m (maxon EC-i 40 50 W 24 V, catalogue
/// p.306 motor data line 5: 53.6 mNm), the current the EPOS4's I²t limit falls back to.
pub const MOTOR_NOMINAL_TORQUE_NM: f64 = 0.0536;

/// The motor winding's thermal time constant, s (the same catalogue page, thermal data line 19:
/// 17.7 s): the time constant of the EPOS4's I²t model of the winding (Firmware Specification
/// §3.11.2). hardware/tools/mjcf_check.py tracks each wheel's I²t state with it.
pub const MOTOR_WINDING_TIME_CONSTANT_S: f64 = 17.7;

/// The wheel torque the drive gives continuously, N·m [P]: the nominal torque through the
/// gearhead at its best efficiency. The model's cap is the peak (`RobotDesign::wheel_torque_max_nm`);
/// the EPOS4 limits the current by I²t to the nominal current (Firmware Specification §3.11.2).
/// The model does not limit it: hardware/tools/mjcf_check.py reports, for each robot-alone
/// driving case, the longest stretch above this torque and the winding's I²t state.
pub fn continuous_wheel_torque_nm(d: &RobotDesign) -> f64 {
    MOTOR_NOMINAL_TORQUE_NM * d.drive_gear_ratio * d.gear_efficiency
}

/// A drive's inertia at its wheel joint, kg·m²: the wheel's own about its axle and the
/// gearmotor's (`RobotDesign::drive_armature_kgm2`), what the MJCF's wheel joint carries. A
/// wheel the floor does not hold (skidding, lifted) has only this.
pub fn wheel_inertia_kgm2(d: &RobotDesign) -> f64 {
    let (_, _, wheel) = MassModel::new(d, 0.0).body("left_wheel");
    wheel[1] + d.drive_armature_kgm2()
}

/// The robot's own mass at one drive wheel rolling straight, kg·m² [P]: m·R²/2 (each wheel
/// carries half) plus `wheel_inertia_kgm2`.
pub fn robot_inertia_kgm2(d: &RobotDesign) -> f64 {
    MassModel::new(d, 0.0).total() * d.wheel_radius * d.wheel_radius / 2.0 + wheel_inertia_kgm2(d)
}

/// Proportional gain, N·m per rad/s at the wheel [P]: kp = (J_wheel + J_armature) / Ts, so a
/// wheel the floor does not hold answers in one speed-loop sample (Ts =
/// `RobotDesign::speed_loop_sample_s`, 400 µs), rounded to the nearest whole N·m·s/rad (7 for
/// the design). maxon's documents give no gain rule to replace it (the regulation tuning
/// identifies the drive train, Application Notes §2.4). It settles a rolling wheel under the
/// robot's mass in J_robot/kp ≈ 10 ms. (It is stiffer than any loop maxon's tuning produced in
/// its four published examples: there J/(K_P·k_m·Ts) is 3.4 to 19 samples; see `tests`.) The 20
/// used before (as `mjcf::drive_kv`, a P-only velocity servo) was a 0.14 ms time constant on the
/// free wheel, under one controller sample, and RK4 at 1 ms could not carry it (h·kv/I = 7.2
/// past its bound of about 2.8): a skidding wheel chattered and hopped (hardware/tools/mjcf_check.py --stability).
pub fn kp(d: &RobotDesign) -> f64 {
    (wheel_inertia_kgm2(d) / d.speed_loop_sample_s).round()
}

/// Integral time constant, s [D]: Ti = 4·J_robot/kp, rounded to the ms (42 ms for the design).
///
/// Derivation. On an inertia J the loop J·ω' = kp·e + (kp/Ti)·∫e dt (e = ω_c − ω) has the
/// characteristic J·s² + kp·s + kp/Ti, damping ζ = ½·√(kp·Ti/J). Ti = 4·J/kp makes it
/// critically damped (ζ = 1, no overshoot) at J = J_robot (`robot_inertia_kgm2`), the drive's
/// commonest load; a lighter load (a turn on the spot, a skidding or lifted wheel, down to
/// J_free = `wheel_inertia_kgm2`) is overdamped (ζ = 5.1 at J_free), a heavier one (a walker
/// coupled) stays near 1 (0.95 with the 2.5 kg Drive frame).
///
/// One-sample stability of the discrete loop at Ts: sampled with the torque held over each
/// sample (no transport delay), e_{k+1} = (1 − g)·e_k − (Ts/J)·I_k with I_k = I_{k−1} + ki·Ts·e_k,
/// g = kp·Ts/J and q = ki·Ts²/J = g·Ts/Ti; its characteristic z² − (2 − g − q)·z + (1 − g) is
/// stable iff 0 < g < 2 and 0 < q < 4 − 2g (Jury). At J_free, the stiffest case, g = 1.006 and
/// q = 0.0096 against its bound 1.99, so the integral takes a hundredth of what one sample
/// could carry; at the physics step, with the proportional term in RK4's stages, the tests
/// compute the loop's eigenvalues from J_free to 100 J_robot.
///
/// For comparison only: the EPOS4's default gains (Firmware Specification §6.2.63.1-2, P
/// 20 000 µA·s/rad, I 500 000 µA/rad) have Ti = 40 ms; maxon's tuned examples 13 to 121 ms.
pub fn ti_s(d: &RobotDesign) -> f64 {
    (4.0 * robot_inertia_kgm2(d) / kp(d) * 1000.0).round() / 1000.0
}

/// The speed loop's parameters: kp, ki = kp/Ti and the cap τ_max (`RobotDesign::wheel_torque_max_nm`,
/// both the integrator's limit and the torque's, as in maxon's Figure 2-8).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeedLoop {
    pub kp: f64,
    pub ki: f64,
    pub torque_max_nm: f64,
}

/// One wheel's controller state: its integral, N·m.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpeedLoopState {
    pub integral_nm: f64,
}

impl SpeedLoopState {
    /// Torque removed (the drive group disabled, STO): the loop restarts from zero [D: maxon
    /// does not document what the integral keeps across a disable].
    pub fn reset(&mut self) {
        self.integral_nm = 0.0;
    }
}

/// One step's output: the actuator's control (N·m) and the torque at the measured speed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveOutput {
    pub ctrl_nm: f64,
    pub torque_nm: f64,
}

impl SpeedLoop {
    pub fn of(d: &RobotDesign) -> SpeedLoop {
        let kp = kp(d);
        SpeedLoop { kp, ki: kp / ti_s(d), torque_max_nm: d.wheel_torque_max_nm() }
    }

    pub fn ti_s(&self) -> f64 {
        self.kp / self.ki
    }

    /// The torque the drive gives with control `ctrl_nm` at wheel speed `wheel_rad_s`: what the
    /// MJCF's drive actuator computes (its gain 1, bias −kp·ω, force range ±τ_max).
    pub fn torque_nm(&self, ctrl_nm: f64, wheel_rad_s: f64) -> f64 {
        (ctrl_nm - self.kp * wheel_rad_s).clamp(-self.torque_max_nm, self.torque_max_nm)
    }

    /// One controller step of `dt_s`: the commanded and the measured wheel speed (rad/s) in,
    /// the integral updated, the actuator's control and the torque at the measured speed out.
    pub fn step(&self, state: &mut SpeedLoopState, command_rad_s: f64, measured_rad_s: f64, dt_s: f64) -> DriveOutput {
        let e = command_rad_s - measured_rad_s;
        state.integral_nm = (state.integral_nm + self.ki * dt_s * e).clamp(-self.torque_max_nm, self.torque_max_nm);
        let ctrl_nm = self.kp * command_rad_s + state.integral_nm;
        DriveOutput { ctrl_nm, torque_nm: self.torque_nm(ctrl_nm, measured_rad_s) }
    }

    /// The actuator's control range for wheel commands up to `wheel_max_rad_s`: kp·ω_max + τ_max,
    /// so the law's control is never clipped.
    pub fn ctrl_max_nm(&self, wheel_max_rad_s: f64) -> f64 {
        self.kp * wheel_max_rad_s + self.torque_max_nm
    }

    /// One physics step of a wheel of inertia `inertia_kgm2` under a constant opposing
    /// `load_nm` with the control held: RK4 with τ(ω) at each stage, as MuJoCo integrates the
    /// MJCF's actuator (its Butcher tableau, mjModel option integrator RK4).
    pub fn rk4_wheel(&self, ctrl_nm: f64, omega: f64, inertia_kgm2: f64, load_nm: f64, h: f64) -> f64 {
        let f = |w: f64| (self.torque_nm(ctrl_nm, w) - load_nm) / inertia_kgm2;
        let k1 = f(omega);
        let k2 = f(omega + 0.5 * h * k1);
        let k3 = f(omega + 0.5 * h * k2);
        let k4 = f(omega + h * k3);
        omega + h * (k1 / 6.0 + k2 / 3.0 + k3 / 3.0 + k4 / 6.0)
    }
}

/// A table case's command, rad/s at the wheel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    /// `rad_s` from t = 0.
    Step { rad_s: f64 },
    /// From 0 at `rate_rad_s2`, held at `to_rad_s`.
    Ramp { rate_rad_s2: f64, to_rad_s: f64 },
}

impl Command {
    pub fn at(&self, t_s: f64) -> f64 {
        match *self {
            Command::Step { rad_s } => rad_s,
            Command::Ramp { rate_rad_s2, to_rad_s } => (rate_rad_s2 * t_s).min(to_rad_s),
        }
    }
}

/// One step or ramp response: a wheel of `inertia_kgm2` from rest under a constant
/// `load_nm`, `steps` physics steps long.
#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    pub name: &'static str,
    pub inertia_kgm2: f64,
    pub load_nm: f64,
    pub command: Command,
    pub steps: usize,
}

/// The cases the table holds [D]: the high-load turn (a test load) on the free wheel and on the
/// robot's mass; a ramp at `RobotDesign::max_accel` under that load; and a step to the room
/// speed that saturates the loop (the cap and the anti-windup).
pub fn cases(d: &RobotDesign) -> Vec<Case> {
    let r = d.wheel_radius;
    let turn = Command::Step { rad_s: HIGH_LOAD_TEST_WHEEL_M_S / r };
    vec![
        Case { name: "high-load turn (test load): free wheel", inertia_kgm2: wheel_inertia_kgm2(d), load_nm: HIGH_LOAD_TEST_NM, command: turn, steps: 500 },
        Case { name: "high-load turn (test load): the robot's mass", inertia_kgm2: robot_inertia_kgm2(d), load_nm: HIGH_LOAD_TEST_NM, command: turn, steps: 500 },
        Case {
            name: "ramp at the acceleration limit under the test load: the robot's mass",
            inertia_kgm2: robot_inertia_kgm2(d),
            load_nm: HIGH_LOAD_TEST_NM,
            command: Command::Ramp { rate_rad_s2: d.max_accel / r, to_rad_s: 0.3 * d.max_accel / r },
            steps: 600,
        },
        Case { name: "step to the room speed at the cap: the robot's mass", inertia_kgm2: robot_inertia_kgm2(d), load_nm: 0.0, command: Command::Step { rad_s: d.max_speed_room / r }, steps: 500 },
    ]
}

/// The steps the table records: every step to 10, then every 10th, and the last.
pub fn recorded(step: usize, steps: usize) -> bool {
    step <= 10 || step % 10 == 0 || step == steps
}

/// One recorded step: the law evaluated at the step's start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub step: usize,
    pub command_rad_s: f64,
    pub speed_rad_s: f64,
    pub integral_nm: f64,
    pub torque_nm: f64,
}

/// A case run at step `dt_s`: at each step k (t = k·dt) the law reads the speed ω_k and the
/// command at t, and the wheel is integrated over the step; step `steps` is the law evaluated
/// at the end. Every step is computed; `recorded` ones are returned.
pub fn simulate(law: &SpeedLoop, case: &Case, dt_s: f64) -> Vec<Sample> {
    let mut s = SpeedLoopState::default();
    let mut omega = 0.0;
    let mut out = Vec::new();
    for k in 0..=case.steps {
        let c = case.command.at(k as f64 * dt_s);
        let o = law.step(&mut s, c, omega, dt_s);
        if recorded(k, case.steps) {
            out.push(Sample { step: k, command_rad_s: c, speed_rad_s: omega, integral_nm: s.integral_nm, torque_nm: o.torque_nm });
        }
        if k < case.steps {
            omega = law.rk4_wheel(o.ctrl_nm, omega, case.inertia_kgm2, case.load_nm, dt_s);
        }
    }
    out
}

/// hardware/robot/drive_loop.json: the law's parameters and each case's recorded steps, written by
/// `vigil_robot_files --out` and held by `--check`; hardware/tools/mjcf_check.py reproduces it
/// with its own implementation of the law and with MuJoCo.
pub fn table_json(d: &RobotDesign) -> String {
    let law = SpeedLoop::of(d);
    let dt = crate::mjcf::TIMESTEP_S;
    let cases: Vec<serde_json::Value> = cases(d)
        .iter()
        .map(|c| {
            let rows = simulate(&law, c, dt);
            let command = match c.command {
                Command::Step { rad_s } => serde_json::json!({ "kind": "step", "rad_s": rad_s }),
                Command::Ramp { rate_rad_s2, to_rad_s } => serde_json::json!({ "kind": "ramp", "rate_rad_s2": rate_rad_s2, "to_rad_s": to_rad_s }),
            };
            serde_json::json!({
                "name": c.name,
                "inertia_kgm2": c.inertia_kgm2,
                "load_nm": c.load_nm,
                "command": command,
                "steps": c.steps,
                "step": rows.iter().map(|r| r.step).collect::<Vec<_>>(),
                "command_rad_s": rows.iter().map(|r| r.command_rad_s).collect::<Vec<_>>(),
                "speed_rad_s": rows.iter().map(|r| r.speed_rad_s).collect::<Vec<_>>(),
                "integral_nm": rows.iter().map(|r| r.integral_nm).collect::<Vec<_>>(),
                "torque_nm": rows.iter().map(|r| r.torque_nm).collect::<Vec<_>>(),
            })
        })
        .collect();
    let v = serde_json::json!({
        "generator": "vigil-hw drive::table_json (vigil_robot_files --out); do not edit",
        "law": "per wheel and physics step: I = clamp(I + ki·dt·(ω_c − ω), ±τ_max); ctrl = kp·ω_c + I; torque τ(ω) = clamp(ctrl − kp·ω, ±τ_max), evaluated at each RK4 stage. Each case: a wheel from rest under a constant opposing load; at step k the law reads the speed at the step's start and the command at k·dt; step = steps is the law at the end.",
        "kp_nm_s_rad": law.kp,
        "ki_nm_rad": law.ki,
        "ti_s": law.ti_s(),
        "torque_max_nm": law.torque_max_nm,
        "dt_s": dt,
        "integrator": "RK4",
        "recorded": "every step to 10, then every 10th, and the last",
        "cases": cases,
    });
    serde_json::to_string_pretty(&v).expect("json") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datasheets;

    fn quote(id: &str, quantity: &str) -> &'static str {
        datasheets::find(id).unwrap_or_else(|| panic!("{id}")).numbers.iter().find(|n| n.quantity == quantity).unwrap_or_else(|| panic!("{id}: {quantity}")).value
    }

    #[test]
    fn kp_is_the_free_wheel_over_one_speed_loop_sample() {
        let d = RobotDesign::default();
        let exact = wheel_inertia_kgm2(&d) / d.speed_loop_sample_s;
        assert_eq!(kp(&d), 7.0, "{exact}");
        assert!((exact - 7.0).abs() < 0.5);
        // The quoted lines behind Ts: the 60/20's hardware reference and the application notes.
        assert!(quote("maxon-epos4-6020-sto", "speed controller").contains("(400 µs)") && (d.speed_loop_sample_s - 400e-6).abs() < 1e-12);
        assert!(quote("maxon-epos4-appnotes", "velocity sampling period").contains("0.4ms"));
    }

    /// Ti is 4·J_robot/kp to the ms; the loop is critically damped at J_robot, overdamped at the
    /// free wheel; the quoted sources say PI with an anti-windup on the saturated actuator.
    #[test]
    fn ti_makes_the_robots_mass_critically_damped() {
        let d = RobotDesign::default();
        let law = SpeedLoop::of(&d);
        assert_eq!(ti_s(&d), 0.042);
        assert!((law.ti_s() - 0.042).abs() < 1e-15 && (law.ki - 7.0 / 0.042).abs() < 1e-12);
        let zeta = |j: f64| 0.5 * (law.kp * law.ti_s() / j).sqrt();
        assert!((zeta(robot_inertia_kgm2(&d)) - 1.0).abs() < 0.01, "{}", zeta(robot_inertia_kgm2(&d)));
        assert!(zeta(wheel_inertia_kgm2(&d)) > 5.0);
        assert_eq!(law.torque_max_nm, d.wheel_torque_max_nm());
        assert!(quote("maxon-epos4-firmware", "velocity regulation").contains("digital PI controller"));
        assert!(quote("maxon-epos4-appnotes", "velocity anti-windup").contains("when the actuators are saturated"));
        assert!(quote("maxon-epos4-appnotes", "velocity anti-windup model").contains("±Imax"));
        // The firmware's defaults, for comparison: P 20 000 µA·s/rad over I 500 000 µA/rad = 40 ms.
        let defaults = quote("maxon-epos4-firmware", "velocity controller default gains");
        assert!(defaults.contains("20'000") && defaults.contains("500'000"));
        // The continuous torque behind the I²t note: the motor's quoted nominal torque.
        assert_eq!(quote("maxon-eci40", "nominal torque"), "53.6 mNm");
        assert!((MOTOR_NOMINAL_TORQUE_NM - 53.6e-3).abs() < 1e-15);
        assert!(quote("maxon-epos4-firmware", "I2t current limitation").contains("I2t method"));
        assert!(HIGH_LOAD_TEST_NM > continuous_wheel_torque_nm(&d), "the test load exceeds the continuous torque");
        // The winding's thermal time constant behind the I²t state mjcf_check tracks.
        assert!(quote("maxon-eci40", "thermal time constant winding").ends_with("17.7 s"));
        assert_eq!(MOTOR_WINDING_TIME_CONSTANT_S, 17.7);
    }

    /// maxon's four published auto-tuned velocity loops (Application Notes Tables 2-14, 2-15,
    /// 2-17, 2-19): K_P·k_m is the torque per rad/s at the motor; J/(K_P·k_m·Ts) is how many
    /// samples the P term takes to answer the identified inertia J, and K_P/K_I is Ti. None is a
    /// one-sample loop (3.4 to 19 samples); their Ti are 13 to 121 ms.
    #[test]
    fn maxons_tuned_loops_are_softer_than_one_sample() {
        let ts = 0.4e-3;
        // (km mNm/A, P mA·s/rad, I mA/rad, J g·cm²), as quoted.
        let tuned = [(14.452, 324.927, 2675.916, 357.503), (14.452, 1127.098, 12838.180, 357.503), (38.120, 138.551, 10494.003, 402.538), (26.518, 968.601, 16748.581, 348.148)];
        for (row, (km, p, i, j)) in ["Case 1, filter", "Case 1, observer", "Case 2", "Case 3"].iter().zip(tuned) {
            assert!(quote("maxon-epos4-appnotes", &format!("tuned velocity loop, {row}")).contains(&format!("{p}")), "{row}");
            let samples = (j * 1e-7) / (p * 1e-3 * km * 1e-3 * ts);
            let ti = p / i;
            assert!((3.0..20.0).contains(&samples), "{row}: {samples}");
            assert!((0.013..0.122).contains(&ti), "{row}: {ti}");
        }
    }

    /// Stability of the sampled loop on every inertia from the free wheel to 100 × the robot's
    /// mass, unsaturated: at Ts with the torque held over the sample (the EPOS4, no delay), and
    /// at the physics step with τ(ω) in RK4's stages and the integral sampled (the model). The
    /// error map x_{k+1} = A·x_k, x = (e_k, I_{k−1}); RK4 on e' = −a·e − I/J gives
    /// e_{k+1} = R(−a·h)·e_k − (h/J)·P(−a·h)·I_k with R(z) = 1 + z·P(z), P(z) = 1 + z/2 + z²/6 + z³/24.
    #[test]
    fn the_sampled_loop_is_stable_from_the_free_wheel_to_heavy_loads() {
        let d = RobotDesign::default();
        let law = SpeedLoop::of(&d);
        let spectral = |a: [[f64; 2]; 2]| {
            let (tr, det) = (a[0][0] + a[1][1], a[0][0] * a[1][1] - a[0][1] * a[1][0]);
            let disc = tr * tr / 4.0 - det;
            if disc >= 0.0 {
                (tr / 2.0).abs() + disc.sqrt()
            } else {
                det.sqrt()
            }
        };
        let (j0, j1) = (wheel_inertia_kgm2(&d), 100.0 * robot_inertia_kgm2(&d));
        let mut j = j0;
        while j <= j1 {
            // The EPOS4 at Ts: ZOH, so R = 1 − g and P = 1.
            let ts = d.speed_loop_sample_s;
            let (g, q) = (law.kp * ts / j, law.ki * ts * ts / j);
            let at_ts = spectral([[1.0 - g - q, -ts / j], [law.ki * ts, 1.0]]);
            assert!(at_ts < 1.0, "Ts, J {j}: {at_ts}");
            // The model at h: P in the RK4 stages.
            let h = crate::mjcf::TIMESTEP_S;
            let z = -law.kp * h / j;
            let p = 1.0 + z / 2.0 + z * z / 6.0 + z * z * z / 24.0;
            let r = 1.0 + z * p;
            let qh = law.ki * h * h / j;
            let at_h = spectral([[r - qh * p, -h * p / j], [law.ki * h, 1.0]]);
            assert!(at_h < 1.0, "h, J {j}: {at_h}");
            if j == j0 {
                // A torque held over the physics step (a motor at τ(ω_k)) is unstable on the free wheel.
                let zoh = spectral([[1.0 - law.kp * h / j - qh, -h / j], [law.ki * h, 1.0]]);
                assert!(zoh > 1.0, "ZOH at h on the free wheel: {zoh}");
            }
            j *= 1.05;
        }
    }

    /// The table's cases: zero steady-state error under a constant load, for a step and through
    /// a ramp, where the P-only loop would sit at load / kp; at the cap the integral is held at
    /// τ_max (the anti-windup) and the wheel overshoots by what it holds.
    #[test]
    fn the_table_cases_settle_with_no_steady_error() {
        let d = RobotDesign::default();
        let law = SpeedLoop::of(&d);
        let h = crate::mjcf::TIMESTEP_S;
        let cs = cases(&d);
        for c in &cs[..2] {
            let rows = simulate(&law, c, h);
            let end = rows.last().unwrap();
            assert!((end.speed_rad_s - end.command_rad_s).abs() < 1e-4, "{}: {:?}", c.name, end);
            assert!((end.torque_nm - c.load_nm).abs() < 1e-3, "{}: {:?}", c.name, end);
            let p_only = simulate(&SpeedLoop { ki: 0.0, ..law }, c, h);
            let e = p_only.last().unwrap().command_rad_s - p_only.last().unwrap().speed_rad_s;
            assert!((e - c.load_nm / law.kp).abs() < 1e-6, "{}: P only {e}", c.name);
        }
        // The ramp: the error at its end (type 2: the integral carries the load and J·α, plus the
        // P term's fall over a step, kp·α·h/2 on average, as the command is held while the wheel
        // gains α·h) and after the hold.
        let ramp = simulate(&law, &cs[2], h);
        let Command::Ramp { rate_rad_s2, to_rad_s } = cs[2].command else { panic!() };
        let end_of_ramp = ramp.iter().filter(|r| (r.step as f64) * h < to_rad_s / rate_rad_s2 - 1e-9).last().unwrap();
        assert!((end_of_ramp.speed_rad_s - end_of_ramp.command_rad_s).abs() < 1e-4, "{end_of_ramp:?}");
        let carried = cs[2].load_nm + cs[2].inertia_kgm2 * rate_rad_s2;
        assert!((end_of_ramp.integral_nm - carried - law.kp * rate_rad_s2 * h / 2.0).abs() < 1e-3, "{end_of_ramp:?} against {carried} N·m");
        let end = ramp.last().unwrap();
        assert!((end.speed_rad_s - to_rad_s).abs() < 1e-4 && (end.torque_nm - cs[2].load_nm).abs() < 1e-3, "{end:?}");
        // At the cap: the torque and the integral reach τ_max, never more; the wheel overshoots, then settles.
        let cap = simulate(&law, &cs[3], h);
        assert!(cap.iter().all(|r| r.torque_nm.abs() <= law.torque_max_nm && r.integral_nm.abs() <= law.torque_max_nm));
        assert!(cap.iter().any(|r| r.integral_nm == law.torque_max_nm));
        let peak = cap.iter().map(|r| r.speed_rad_s).fold(0.0, f64::max);
        let Command::Step { rad_s } = cs[3].command else { panic!() };
        assert!(peak > rad_s && peak < rad_s + law.torque_max_nm / law.kp, "peak {peak}");
        assert!((cap.last().unwrap().speed_rad_s - rad_s).abs() < 1e-3);
    }

    #[test]
    fn the_table_is_valid_json_with_every_case() {
        let d = RobotDesign::default();
        let v: serde_json::Value = serde_json::from_str(&table_json(&d)).unwrap();
        assert_eq!(v["kp_nm_s_rad"], 7.0);
        let cases = v["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 4);
        for c in cases {
            let n = c["step"].as_array().unwrap().len();
            assert!(n > 50 && ["command_rad_s", "speed_rad_s", "integral_nm", "torque_nm"].iter().all(|k| c[k].as_array().unwrap().len() == n));
        }
    }
}
