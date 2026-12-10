//! The drive-wheel suspension (docs/PLAN.md §5.4): one trailing swing arm per drive wheel.
//!
//! Why: a rigid base on two drive wheels and four casters is statically indeterminate. The
//! contact solver, not the chassis, decides how the weight splits, and ±1 mm of caster height
//! moves the drive wheels' share from 0 % to 91 % (hardware/robot/MUJOCO_CHECKS.md, share
//! sensitivity). With each drive wheel on a sprung arm, the wheel load is the spring's
//! (nearly whatever the casters do), and the four casters carry the rest.
//!
//! Geometry [D] is in `RobotDesign` (pivot, spring lever, travel, spring, installed length);
//! layout.rs places the arm parts and checks their swept volume at both stops; mjcf.rs makes
//! each arm a body on a hinge with the spring's stiffness and preload.
//!
//! Statics [P], per wheel, in the x-z plane, small angles. The pivot P is at (x_p, z_p), the
//! axle at x = 0 and the tyre's floor contact at (0, 0). The arm assembly (wheel, holding
//! brake, gearmotor, carrier plate, arm beam) weighs m_a·g at x_a. The spring pushes the arm
//! down at the lever L_s behind P with F_s = k·(L0 − L), L = L_i − δ·L_s/x_p for a wheel bump
//! δ (wheel up, + ) from nominal. Moments about P with a floor traction force T on the tyre
//! (+ forward):
//!
//!   N·x_p = m_a·g·(x_p − x_a) + F_s·L_s + T·z_p
//!
//! so the wheel rate is k·(L_s/x_p)², and a = z_p/x_p is the anti-squat: driving forward
//! loads the wheel, braking unloads it (the motor and brake ride on the arm, so their torque
//! reaction stays inside it).

use crate::design::RobotDesign;
use crate::mass::MassModel;

const G: f64 = 9.81;

/// Layout parts that ride on each arm's body (left, right); the wheel is its own body on the arm.
pub const ARM_PARTS: [[&str; 4]; 2] = [["carrier_l", "arm_l", "brake_l", "motor_l"], ["carrier_r", "arm_r", "brake_r", "motor_r"]];
pub const WHEEL_PARTS: [&str; 2] = ["wheel_l", "wheel_r"];

/// Mass and centre of mass (robot frame) of one side's arm body (without its wheel).
pub fn arm_body(d: &RobotDesign, side: usize) -> (f64, [f64; 3], [f64; 3]) {
    MassModel::new(d, 0.0).body_split("base", &ARM_PARTS[side]).1
}

/// Mass and x of the centre of mass of everything that moves with one wheel (arm body + wheel).
pub fn arm_assembly(d: &RobotDesign) -> (f64, f64) {
    let m = MassModel::new(d, 0.0);
    let ps: Vec<_> = m.parts.iter().filter(|p| ARM_PARTS[0].contains(&p.id) || p.id == WHEEL_PARTS[0]).collect();
    let mass: f64 = ps.iter().map(|p| p.mass).sum();
    let x = ps.iter().map(|p| p.mass * p.pos[0]).sum::<f64>() / mass;
    (mass, x)
}

/// The spring's lever over the wheel's: how far the spring moves per unit of wheel travel.
pub fn lever_ratio(d: &RobotDesign) -> f64 {
    d.spring_lever / d.arm_pivot_x
}

/// Spring length at a wheel bump δ (m, + up) from nominal.
pub fn spring_len_m(d: &RobotDesign, bump: f64) -> f64 {
    d.spring_installed_len - bump * lever_ratio(d)
}

/// Spring force at a wheel bump δ, N.
pub fn spring_force_n(d: &RobotDesign, bump: f64) -> f64 {
    d.susp_spring.rate_n_m * (d.susp_spring.free_len - spring_len_m(d, bump))
}

/// Wheel rate, N/m at the tyre: k·(L_s/x_p)².
pub fn wheel_rate_n_m(d: &RobotDesign) -> f64 {
    d.susp_spring.rate_n_m * lever_ratio(d).powi(2)
}

/// Anti-squat a = z_p / x_p: wheel load per newton of forward traction on the tyre.
pub fn anti_squat(d: &RobotDesign) -> f64 {
    d.arm_pivot_z / d.arm_pivot_x
}

/// Load on one drive wheel at a bump δ with a traction force T on its tyre (+ forward), N.
pub fn wheel_load_n(d: &RobotDesign, bump: f64, traction: f64) -> f64 {
    let (ma, xa) = arm_assembly(d);
    let xp = d.arm_pivot_x;
    (ma * G * (xp - xa) + spring_force_n(d, bump) * d.spring_lever + traction * d.arm_pivot_z) / xp
}

/// The robot's weight, N.
pub fn weight_n(d: &RobotDesign) -> f64 {
    d.total_mass * G
}

/// Share of the robot's weight on both drive wheels at a bump δ (both wheels) with traction T per wheel.
pub fn share_at(d: &RobotDesign, bump: f64, traction: f64) -> f64 {
    2.0 * wheel_load_n(d, bump, traction) / weight_n(d)
}

/// The derived share at nominal (wheels at nominal, no traction): what the checks use.
pub fn nominal_share(d: &RobotDesign) -> f64 {
    share_at(d, 0.0, 0.0)
}

/// The design with its springs' installed length moved so the static share is `share`
/// (the share is linear in the installed length: k·L_s/x_p per wheel per metre).
pub fn at_share(d: &RobotDesign, share: f64) -> RobotDesign {
    let per_m = 2.0 * d.susp_spring.rate_n_m * lever_ratio(d) / weight_n(d);
    RobotDesign { spring_installed_len: d.spring_installed_len - (share - nominal_share(d)) / per_m, ..*d }
}

/// Nominal load on one drive wheel, N.
pub fn nominal_wheel_load_n(d: &RobotDesign) -> f64 {
    wheel_load_n(d, 0.0, 0.0)
}

/// Highest deceleration the drive wheels transmit without skidding, m/s² [P]: each wheel's
/// braking force m·a/2 unloads it by a·m·a/2, so m·a/2 = μ·(N0 − a·m·a/2).
pub fn braking_decel_limit(d: &RobotDesign) -> f64 {
    let mu = d.floor_friction;
    2.0 * mu * nominal_wheel_load_n(d) / (d.total_mass * (1.0 + mu * anti_squat(d)))
}

/// Most forward traction both drive wheels give together, N [P]: T = μ·(N0 + a·T) per wheel.
pub fn drive_traction_n(d: &RobotDesign) -> f64 {
    let mu = d.floor_friction;
    2.0 * mu * nominal_wheel_load_n(d) / (1.0 - mu * anti_squat(d))
}

/// Most braking traction both drive wheels give together, N [P]: T = μ·(N0 − a·T) per wheel.
pub fn braking_traction_n(d: &RobotDesign) -> f64 {
    let mu = d.floor_friction;
    2.0 * mu * nominal_wheel_load_n(d) / (1.0 + mu * anti_squat(d))
}

/// x of the front casters' contacts (30° and 330° on the contact circle); the rear pair is at −x_c.
fn caster_x(d: &RobotDesign) -> f64 {
    d.caster_positions()[0][0]
}

/// Load on each front and each rear caster while the robot's speed changes at `accel_m_s2`
/// (+ forward) with the neck out `neck_m`, N [P]. The drive wheels' traction m·a (shared by
/// the two) loads them through the anti-squat, and the robot's own inertia m·a acts the other
/// way at its centre of gravity (x_g, h_g from `MassModel`). Moments about the drive wheels'
/// contact line: 2·x_c·(N_rear − N_front) = h_g·m·a − x_g·W, and N_front + N_rear =
/// (W − 2·N_wheel)/2.
pub fn caster_loads_n(d: &RobotDesign, accel_m_s2: f64, neck_m: f64) -> [f64; 2] {
    let w = weight_n(d);
    let [xg, _, hg] = MassModel::new(d, neck_m).centre_of_mass();
    let f = d.total_mass * accel_m_s2;
    let pair = (w - 2.0 * wheel_load_n(d, 0.0, f / 2.0)) / 4.0;
    let couple = (hg * f - xg * w) / (4.0 * caster_x(d));
    [pair - couple, pair + couple]
}

/// The static share above which that change of speed lifts the caster pair it unloads [P]:
/// the front pair when the robot gains speed forward or brakes while backing (a > 0), the rear
/// pair when it brakes going forward or gains speed backing (a < 0). `caster_loads_n` = 0
/// solved for the share s, with 2·N_wheel = s·W + a_s·m·a.
pub fn caster_lift_share(d: &RobotDesign, accel_m_s2: f64, neck_m: f64) -> f64 {
    let w = weight_n(d);
    let [xg, _, hg] = MassModel::new(d, neck_m).centre_of_mass();
    let f = d.total_mass * accel_m_s2;
    1.0 - anti_squat(d) * f / w - accel_m_s2.signum() * (hg * f - xg * w) / (caster_x(d) * w)
}

/// One of the robot's own loads on its casters and the static share at which it lifts a pair.
#[derive(Clone, Debug)]
pub struct OwnLoad {
    pub name: &'static str,
    /// The change of speed, m/s² (+ forward), and the neck's extension, m.
    pub accel_m_s2: f64,
    pub neck_m: f64,
    /// The pair it unloads ("front" or "rear"), that pair's load at the design's share, N, and
    /// the static share above which the pair lifts.
    pub pair: &'static str,
    pub load_n: f64,
    pub lift_share: f64,
    /// Whether the band's top must stay under `lift_share` (the findings hold it): every row
    /// but the holding brakes' stop while backing, which is a requirement on the dock approach
    /// (`BACKING_E_STOP`, the open item "Front casters in an e-stop while backing").
    pub bounds_band_top: bool,
}

/// The row the band's top does not bound: an e-stop (the holding brakes alone) while the robot
/// backs. Quasi-static, it lifts the front casters above a share the springs' ~70 % reaches with
/// the neck out; the dock approach's back-on carries it (the open item).
pub const BACKING_E_STOP: &str = "the holding brakes' stop while backing";

/// The robot's own loads on its casters [P], at the neck down and fully out (the centre of
/// gravity at its lowest and highest): gaining speed at `max_accel`; the safety controller's
/// stop at `max_brake` and the holding brakes' stop on their own (`RobotDesign::brake_decel`,
/// which the findings keep under the wheels' skid limit), each going forward and while backing
/// (the dock approach backs on, vigil-hw `charge`). Quasi-static: a stop from the dock's
/// 10 mm/s creep is over in a few ms, so the backing rows overstate it there.
pub fn own_loads(d: &RobotDesign) -> Vec<OwnLoad> {
    let mut v = Vec::new();
    for (name, a) in [
        ("gaining speed forward at max_accel", d.max_accel),
        ("the controlled stop (max_brake) going forward", -d.max_brake),
        ("the holding brakes' stop going forward", -d.brake_decel()),
        ("the controlled stop (max_brake) while backing", d.max_brake),
        (BACKING_E_STOP, d.brake_decel()),
    ] {
        for neck in [0.0, d.neck_max] {
            let [front, rear] = caster_loads_n(d, a, neck);
            let (pair, load_n) = if a > 0.0 { ("front", front) } else { ("rear", rear) };
            v.push(OwnLoad { name, accel_m_s2: a, neck_m: neck, pair, load_n, lift_share: caster_lift_share(d, a, neck), bounds_band_top: name != BACKING_E_STOP });
        }
    }
    v
}

/// The e-stop while backing (`BACKING_E_STOP`, the holding brakes alone) against a tip [P]: at
/// the neck down and fully out, and at the band's lower edge, the springs' share and the band's
/// top, (neck, share, the forward acceleration that tips the robot back over its rear casters,
/// each front caster's load in the e-stop: below 0 they lift). `stability::tip_accel_backward_m_s2`.
pub fn backing_e_stop_tips(d: &RobotDesign) -> Vec<(f64, f64, f64, f64)> {
    let [lo, hi] = d.drive_share_band;
    let mut v = Vec::new();
    for neck in [0.0, d.neck_max] {
        for share in [lo, nominal_share(d), hi] {
            let at = at_share(d, share);
            v.push((neck, share, crate::stability::tip_accel_backward_m_s2(&at, neck), caster_loads_n(&at, d.brake_decel(), neck)[0]));
        }
    }
    v
}

/// One operating condition and the share it gives.
#[derive(Clone, Debug)]
pub struct Condition {
    pub name: String,
    /// Wheel bump (both wheels), m, and traction per wheel, N.
    pub bump_m: f64,
    pub traction_n: f64,
    pub share: f64,
}

/// The conditions the share must hold across (quasi-static [P]): empty; every caster 1 mm
/// high or low (the base sits 1 mm lower or higher, both wheels bump or droop 1 mm); front
/// casters on a 13 mm step (the base pitches about the rear casters and the axle, midway,
/// rises half of it); then the drive wheels up with the rear casters still down; braking at
/// `max_brake`; gaining speed at `max_accel`.
pub fn conditions(d: &RobotDesign) -> Vec<Condition> {
    let step = 0.013;
    let brake = -d.total_mass * d.max_brake / 2.0;
    let accel = d.total_mass * d.max_accel / 2.0;
    [
        ("empty, on a level floor", 0.0, 0.0),
        ("every caster 1 mm high (base 1 mm lower)", 0.001, 0.0),
        ("every caster 1 mm low (base 1 mm higher)", -0.001, 0.0),
        ("front casters on a 13 mm step", -step / 2.0, 0.0),
        ("drive wheels on a 13 mm step, rear casters below", step / 2.0, 0.0),
        ("braking at the deceleration limit", 0.0, brake),
        ("gaining speed at the acceleration limit", 0.0, accel),
    ]
    .into_iter()
    .map(|(n, b, t)| Condition { name: n.into(), bump_m: b, traction_n: t, share: share_at(d, b, t) })
    .collect()
}

/// Problems with the suspension design; empty when it holds.
pub fn findings(d: &RobotDesign) -> Vec<(String, String)> {
    let mut f = Vec::new();
    let s = &d.susp_spring;
    let mut need = |ok: bool, id: &str, text: String| {
        if !ok {
            f.push((format!("suspension-{id}"), text));
        }
    };
    let [lo, hi] = d.drive_share_band;
    let n = nominal_share(d);
    need((n - d.drive_share_target).abs() <= 0.005, "target", format!("the springs give {:.1} % at nominal, not the {:.0} % target", n * 100.0, d.drive_share_target * 100.0));
    for c in conditions(d).iter().filter(|c| c.traction_n == 0.0) {
        need(c.share >= lo && c.share <= hi, "band", format!("{}: {:.1} % is outside the {:.0}-{:.0} % band", c.name, c.share * 100.0, lo * 100.0, hi * 100.0));
    }
    for l in own_loads(d).into_iter().filter(|l| l.bounds_band_top) {
        need(l.lift_share >= hi, "band-top", format!("{} (neck {:.2} m) lifts the {} casters above a {:.1} % share, under the band's {:.0} % top", l.name, l.neck_m, l.pair, l.lift_share * 100.0, hi * 100.0));
    }
    let short = spring_len_m(d, d.wheel_bump_max);
    let long = spring_len_m(d, -d.wheel_droop_max);
    need(short >= s.min_dyn_len && spring_force_n(d, d.wheel_bump_max) <= s.max_dyn_n, "spring-dynamic", format!("at full bump the spring is {:.1} mm / {:.0} N, past its dynamic {:.0} mm / {:.0} N", short * 1e3, spring_force_n(d, d.wheel_bump_max), s.min_dyn_len * 1e3, s.max_dyn_n));
    need(long < s.free_len, "spring-preload", format!("at full droop the spring is {:.1} mm, at or over its {:.1} mm free length", long * 1e3, s.free_len * 1e3));
    need(wheel_load_n(d, -d.wheel_droop_max, 0.0) > 0.0, "droop-load", "at full droop the wheel carries nothing".into());
    need(d.brake_decel() <= braking_decel_limit(d), "brake-skid", format!("the holding brakes' {:.2} m/s² skid the wheels (limit {:.2} m/s²)", d.brake_decel(), braking_decel_limit(d)));
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_design_has_no_suspension_findings() {
        let d = RobotDesign::DEFAULT;
        assert!(findings(&d).is_empty(), "{:#?}", findings(&d));
    }

    /// The statics balance: the moments about the pivot of the wheel load, the arm's weight,
    /// the spring and the traction sum to zero, and the wheel rate is the slope of the load.
    #[test]
    fn wheel_load_is_the_arms_moment_balance() {
        let d = RobotDesign::DEFAULT;
        let (ma, xa) = arm_assembly(&d);
        for (b, t) in [(0.0, 0.0), (0.004, 0.0), (-0.006, 10.0), (0.0, -11.0)] {
            let nw = wheel_load_n(&d, b, t);
            let m = nw * d.arm_pivot_x - ma * G * (d.arm_pivot_x - xa) - spring_force_n(&d, b) * d.spring_lever - t * d.arm_pivot_z;
            assert!(m.abs() < 1e-9, "{b} {t}: {m}");
        }
        let slope = (wheel_load_n(&d, 0.001, 0.0) - wheel_load_n(&d, -0.001, 0.0)) / 0.002;
        assert!((slope - wheel_rate_n_m(&d)).abs() < 1e-6, "{slope}");
        // The arm carries the wheel, brake and gearmotor: about 1.75 kg moves with each wheel.
        assert!(ma > 1.6 && ma < 1.9, "{ma}");
    }

    /// The share follows the installed length linearly: 1 mm shorter adds k·1 mm·L_s/x_p per wheel.
    #[test]
    fn a_stiffer_preload_raises_the_share() {
        let d = RobotDesign::DEFAULT;
        let shorter = RobotDesign { spring_installed_len: d.spring_installed_len - 0.001, ..d };
        let ds = nominal_share(&shorter) - nominal_share(&d);
        let expect = 2.0 * d.susp_spring.rate_n_m * 0.001 * lever_ratio(&d) / weight_n(&d);
        assert!((ds - expect).abs() < 1e-9, "{ds} vs {expect}");
    }

    /// Traction limits: driving gains from the anti-squat, braking loses to it, and the plain
    /// μ·share·W lies between.
    #[test]
    fn anti_squat_splits_the_traction_limits() {
        let d = RobotDesign::DEFAULT;
        let plain = d.floor_friction * nominal_share(&d) * weight_n(&d);
        assert!(braking_traction_n(&d) < plain && plain < drive_traction_n(&d));
        // The braking limit is self-consistent: at it, each wheel's force is μ times its load.
        let a = braking_decel_limit(&d);
        let fb = d.total_mass * a / 2.0;
        assert!((fb - d.floor_friction * wheel_load_n(&d, 0.0, -fb)).abs() < 1e-9);
    }

    /// A front-caster lift in the e-stop while backing is not a tip: at the neck down and out, and
    /// at the band's edges and the springs' share, tipping the robot back over its rear casters
    /// takes at least 1.5× the e-stop's deceleration (the engineering review's floor for calling it settled).
    #[test]
    fn the_backing_e_stop_does_not_tip_the_robot() {
        let d = RobotDesign::DEFAULT;
        let rows = backing_e_stop_tips(&d);
        assert_eq!(rows.len(), 6);
        for (neck, share, a_tip, front) in &rows {
            println!("neck {neck:.2} m | share {:.1} % | front caster {front:+.2} N | tips back at {a_tip:.2} m/s² | {:.2}×", share * 100.0, a_tip / d.brake_decel());
        }
        for (_, _, a_tip, _) in &rows {
            assert!(a_tip / d.brake_decel() >= 1.5, "{rows:?}");
        }
        // The share does not enter the tip: the rows at one neck agree to the springs' seats' microns.
        for k in [0, 3] {
            assert!((rows[k].2 - rows[k + 2].2).abs() < 1e-3 * rows[k].2, "{rows:?}");
        }
    }

    /// Each own load's lift share is where the pair it unloads carries nothing: with the preload
    /// moved so the static share is that share, the pair's load is zero (to 10 mN: moving the
    /// springs' seats moves the centre of gravity by microns); the other pair keeps load.
    #[test]
    fn caster_lift_share_is_where_the_pair_load_crosses_zero() {
        let d = RobotDesign::DEFAULT;
        for l in own_loads(&d) {
            let at = at_share(&d, l.lift_share);
            assert!((nominal_share(&at) - l.lift_share).abs() < 1e-12);
            let [front, rear] = caster_loads_n(&at, l.accel_m_s2, l.neck_m);
            let (lifted, other) = if l.pair == "front" { (front, rear) } else { (rear, front) };
            assert!(lifted.abs() < 1e-2 && other > 0.0, "{l:?}: {front} {rear}");
        }
        // At rest the four casters share what the drive wheels leave, front and rear by the weight's x.
        let [f0, r0] = caster_loads_n(&d, 0.0, 0.0);
        assert!(((f0 + r0) * 2.0 - weight_n(&d) * (1.0 - nominal_share(&d))).abs() < 1e-9);
    }

    /// The band's top (80 %, fixed before the MuJoCo sweep [D]) stays under every share at which
    /// the robot's own changes of speed lift a caster pair, but the holding brakes' stop while
    /// backing: that one lifts the front casters at about the springs' share (an open item on the
    /// dock approach). Gaining speed at max_accel puts m·a = 13.2 N on the casters at the centre
    /// of gravity; the front pair lifts only above about 92 %.
    #[test]
    fn the_band_top_is_under_the_robots_own_caster_lift() {
        let d = RobotDesign::DEFAULT;
        assert!((d.total_mass * d.max_accel - 13.2).abs() < 1e-9);
        let loads = own_loads(&d);
        for l in &loads {
            println!("{} | neck {:.2} m | {:+.2} m/s² | {} casters {:.2} N each | lift above {:.1} %", l.name, l.neck_m, l.accel_m_s2, l.pair, l.load_n, l.lift_share * 100.0);
        }
        for l in loads.iter().filter(|l| l.bounds_band_top) {
            assert!(l.lift_share >= d.drive_share_band[1], "{l:?}");
            assert!(l.load_n > 0.0, "{l:?}");
        }
        // The e-stop while backing: under the band's top, and with the neck out under the springs' share.
        assert!(BACKING_E_STOP == "the holding brakes' stop while backing");
        let backing: Vec<&OwnLoad> = loads.iter().filter(|l| !l.bounds_band_top).collect();
        assert!(backing.len() == 2 && backing.iter().all(|l| l.name == BACKING_E_STOP && l.pair == "front" && l.lift_share < d.drive_share_band[1]));
        assert!(backing[1].lift_share < nominal_share(&d) && backing[1].load_n < 0.0, "{:?}", backing[1]);
        let accel = loads.iter().filter(|l| l.accel_m_s2 == d.max_accel).map(|l| l.lift_share).fold(f64::INFINITY, f64::min);
        assert!((accel - 0.92).abs() < 0.02, "{accel}");
    }
}
