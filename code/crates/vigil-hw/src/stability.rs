//! Static stability of the robot (docs/PLAN.md §5.4 physics checks).

use crate::design::RobotDesign;
use crate::mass::MassModel;

const G: f64 = 9.81;

#[derive(Clone, Debug)]
pub struct Stability {
    pub mass_kg: f64,
    pub cog_height_m: f64,
    /// Shortest distance from the centre to an edge of the support polygon.
    pub support_inradius_m: f64,
    /// Horizontal acceleration that would tip the robot (any direction).
    pub tip_accel_m_s2: f64,
    /// A push at the shell top slides the robot before tipping it when friction is below this.
    pub slide_before_tip_friction: f64,
    /// Restoring moment about the support edge, N·m.
    pub restoring_moment_nm: f64,
    /// Neck clutch release torque: two thirds of the restoring moment [D].
    pub neck_clutch_nm: f64,
    /// Lateral force at head height that would tip the robot if the neck were rigid.
    pub head_tip_force_n: f64,
    /// Vertical load on the dome rim (base radius), over the nearest
    /// support edge, that tips the robot: m·g·r_in / (r_rim − r_in).
    pub rim_tip_load_n: f64,
}

/// Inradius of a regular polygon given its vertices (convex, centred).
fn inradius(contacts: &[[f64; 2]]) -> f64 {
    let n = contacts.len();
    (0..n)
        .map(|i| {
            let a = contacts[i];
            let b = contacts[(i + 1) % n];
            // Distance from the origin to the line a-b.
            ((a[0] * b[1] - a[1] * b[0]) / ((b[0] - a[0]).hypot(b[1] - a[1]))).abs()
        })
        .fold(f64::INFINITY, f64::min)
}

/// Highest step the two front casters can be pushed over by the drive wheels, head-on and
/// quasi-static [P], with the wheel load `n0` per drive wheel and the arms' anti-squat `a`.
///
/// Each front ball (radius r, centre at (x_c, r)) meets the edge at θ from vertical, cos θ =
/// (r − h)/r; it turns freely in its housing, so the edge pushes it through its centre with
/// N_e. The rear casters carry N_r, each drive wheel N_w = n0 + a·T with traction T. Forces
/// and moments about the drive wheels' contact line (CoG at x_g):
///   T = N_e·sin θ;  2N_w + 2N_e·cos θ + 2N_r = W;
///   2·x_c·N_r + x_g·W = 2·N_e·(r·sin θ + x_c·cos θ),
/// so N_e = (W·(1 + x_g/x_c) − 2·n0) / (2·((a + r/x_c)·sin θ + 2·cos θ)), and the drive
/// climbs while N_e·sin θ·(1 − μ·a) ≤ μ·n0. With a = 0, r → 0 and x_g = 0 this is the
/// textbook tan θ ≤ 2μ·S/(1 − S). Capped at the housings' underside (they meet the step).
pub fn caster_step_limit_for(d: &RobotDesign, n0: f64, a: f64) -> f64 {
    let w = d.total_mass * G;
    let xc = d.caster_positions()[0][0];
    let r = d.caster_radius;
    let xg = MassModel::new(d, 0.0).centre_of_mass()[0];
    let mu = d.floor_friction;
    let climbs = |theta: f64| {
        let ne = (w * (1.0 + xg / xc) - 2.0 * n0) / (2.0 * ((a + r / xc) * theta.sin() + 2.0 * theta.cos()));
        ne * theta.sin() * (1.0 - mu * a) <= mu * n0
    };
    let (mut lo, mut hi) = (0.0f64, std::f64::consts::FRAC_PI_2 - 1e-6);
    if climbs(hi) {
        lo = hi;
    }
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        if climbs(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (r * (1.0 - lo.cos())).min(d.caster_housing_bottom)
}

/// `caster_step_limit_for` at the suspension's nominal wheel load and anti-squat: the step
/// the design's front casters climb head-on at the floor friction.
pub fn caster_step_limit_m(d: &RobotDesign) -> f64 {
    caster_step_limit_for(d, crate::suspension::nominal_wheel_load_n(d), crate::suspension::anti_squat(d))
}

/// The same without crediting the anti-squat (a = 0): what the band's lower edge is set from.
pub fn caster_step_limit_no_squat_m(d: &RobotDesign) -> f64 {
    caster_step_limit_for(d, crate::suspension::nominal_wheel_load_n(d), 0.0)
}

/// Highest step both drive wheels climb together, head-on and quasi-static [P]: nothing
/// pushes them, so the edge's friction alone must lift each wheel, tan θ ≤ μ, cos θ =
/// (R − h)/R. (At an angle one wheel meets the edge first and the other, still on the floor,
/// pushes it: tan(θ − atan μ) ≤ μ.)
pub fn drive_wheel_step_limit_m(d: &RobotDesign) -> f64 {
    let theta = d.floor_friction.atan();
    d.wheel_radius * (1.0 - theta.cos())
}

/// The same with one wheel pushed by the other (an angled approach) [P]: θ ≤ 2·atan μ.
pub fn drive_wheel_step_limit_angled_m(d: &RobotDesign) -> f64 {
    let theta = 2.0 * d.floor_friction.atan();
    d.wheel_radius * (1.0 - theta.cos())
}

/// Sideways push at the shell top at which the base starts to roll on its springs [P]: the
/// casters on the pushed side unload. Their share of the weight, (W − 2·N0)/2, times the
/// caster track 2·y_c, over the push height: F = (W − 2·N0)·y_c / h. Beyond it the base rolls
/// about the far casters against the wheel rate until an arm reaches a stop.
pub fn roll_onset_push_n(d: &RobotDesign) -> f64 {
    let w = d.total_mass * G;
    let yc = d.caster_positions()[0][1];
    (w - 2.0 * crate::suspension::nominal_wheel_load_n(d)) * yc / d.base_height
}

/// The forward acceleration (a stop while backing) that tips the robot back over its rear
/// casters, m/s² [P]: static, the whole robot about the rear casters' contact line (x_r, the
/// rearmost support), the weight at the centre of gravity (x_g, h_g from `MassModel` at the neck
/// `neck`) against the inertia there; the tyres' traction acts at the floor and has no moment
/// about that line: a = g·(x_g − x_r)/h_g. The drive wheels' share does not enter, only the
/// centre of gravity (which the springs' seats move by microns). `analyse`'s `tip_accel_m_s2` is
/// the any-direction bound with the centre of gravity over the centre.
pub fn tip_accel_backward_m_s2(d: &RobotDesign, neck: f64) -> f64 {
    let [xg, _, hg] = MassModel::new(d, neck).centre_of_mass();
    let x_rear = d.caster_positions().iter().map(|c| c[0]).fold(f64::INFINITY, f64::min);
    G * (xg - x_rear) / hg
}

pub fn analyse(d: &RobotDesign, neck: f64) -> Stability {
    let m = MassModel::new(d, neck);
    let mass = m.total();
    let h = m.centre_of_mass()[2];
    let r = inradius(&d.contacts());
    let restoring = mass * G * r;
    Stability {
        mass_kg: mass,
        cog_height_m: h,
        support_inradius_m: r,
        tip_accel_m_s2: G * r / h,
        // A push at the shell top tips the robot about a support edge at
        // F·h = m·g·r; it slides once F exceeds the friction at the drive
        // wheels, μ·share·m·g (the ball casters roll in every direction and
        // resist nothing). Sliding wins below μ = r / (share · h), with the
        // springs' share. (On its springs the base first rolls onto the outer
        // casters at a smaller push, `roll_onset_push_n`; the outer arm's bump
        // stop then makes the edge rigid again.)
        slide_before_tip_friction: r / (crate::suspension::nominal_share(d) * d.base_height),
        restoring_moment_nm: restoring,
        neck_clutch_nm: restoring * 2.0 / 3.0,
        head_tip_force_n: restoring / d.head_z(d.neck_max),
        rim_tip_load_n: if d.base_radius > r { restoring / (d.base_radius - r) } else { f64::INFINITY },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The caster climb reduces to the textbook form with no anti-squat, a point ball and the
    /// CoG over the axle: tan θ = 2μ·S/(1 − S); 70 % at μ 0.5 gives 15.4 mm. The design's CoG is
    /// not over the axle, so the point-ball limit is checked against the form with its offset,
    /// tan θ = 2μ·S/(1 + x_g/x_c − S) (the doc of `caster_step_limit_for` with a = 0, r → 0).
    #[test]
    fn caster_climb_reduces_to_the_textbook_form() {
        let d = RobotDesign { caster_radius: 0.0254, ..RobotDesign::DEFAULT };
        let w = d.total_mass * G;
        let (s, mu) = (0.7, d.floor_friction);
        let tan = 2.0 * mu * s / (1.0 - s);
        let textbook = d.caster_radius * (1.0 - 1.0 / (1.0 + tan * tan).sqrt());
        assert!((textbook - 0.0154).abs() < 0.0001, "{textbook}");
        // A point-like ball (0.1 mm): the climb angle is the offset form's, the height r·(1 − cos θ).
        let point = RobotDesign { caster_radius: 1e-4, ..d };
        let (xg, xc) = (MassModel::new(&point, 0.0).centre_of_mass()[0], point.caster_positions()[0][0]);
        let tan_g = 2.0 * mu * s / (1.0 + xg / xc - s);
        let offset_form = point.caster_radius * (1.0 - 1.0 / (1.0 + tan_g * tan_g).sqrt());
        let at_point = caster_step_limit_for(&point, s * w / 2.0, 0.0);
        assert!((at_point - offset_form).abs() < 0.01 * offset_form, "{at_point} vs {offset_form}");
        // A real ball's height adds the pitch couple r·sin θ (the edge pushes through its centre): it climbs higher.
        let ours = caster_step_limit_for(&d, s * w / 2.0, 0.0);
        let real_offset_form = d.caster_radius * (1.0 - 1.0 / (1.0 + tan_g * tan_g).sqrt());
        assert!(ours > real_offset_form, "{ours} vs {real_offset_form} (textbook {textbook})");
        // The anti-squat moves load from the casters to the wheels as they push: it climbs higher.
        assert!(caster_step_limit_for(&d, s * w / 2.0, 0.5) > ours);
    }

    /// Head-on, both drive wheels meet the edge together and nothing pushes them: at μ 0.5 a
    /// Ø160 wheel lifts itself over 8.4 mm only; one wheel pushed by the other takes 32 mm.
    #[test]
    fn drive_wheels_climb_by_edge_friction_head_on() {
        let d = RobotDesign::DEFAULT;
        let h = drive_wheel_step_limit_m(&d);
        assert!((h - 0.00845).abs() < 0.0001, "{h}");
        let cos = (d.wheel_radius - h) / d.wheel_radius;
        assert!(((1.0 - cos * cos).sqrt() / cos - d.floor_friction).abs() < 1e-9);
        assert!((drive_wheel_step_limit_angled_m(&d) - 0.032).abs() < 0.0001);
    }

    #[test]
    fn support_polygon_inradius() {
        // Casters at ±30°/±150° on the contact radius, wheels at (0, ±offset):
        // the nearest edge is the front/rear caster pair or a caster-wheel edge.
        let d = RobotDesign::default();
        let r = inradius(&d.contacts());
        let c = d.caster_positions()[0];
        let front = c[0];
        let side = (d.wheel_offset * c[0]).abs() / (c[0] * c[0] + (d.wheel_offset - c[1]).powi(2)).sqrt();
        assert!((r - front.min(side)).abs() < 1e-9, "{r} vs {front} / {side}");
        // A regular hexagon still gives its textbook inradius.
        let hex = RobotDesign { wheel_offset: d.contact_radius, ..d };
        assert!((inradius(&hex.contacts()) - d.contact_radius * 30f64.to_radians().cos()).abs() < 1e-9);
    }

    #[test]
    fn design_is_stable_under_braking_and_slides_before_tipping() {
        let d = RobotDesign::default();
        for neck in [0.0, d.neck_max] {
            let s = analyse(&d, neck);
            // Braking is limited to 1.0 m/s² (PLAN §5.4); tipping must need far more.
            assert!(
                s.tip_accel_m_s2 > 5.0,
                "tip accel {} at neck {neck}",
                s.tip_accel_m_s2
            );
        }
        let s = analyse(&d, 0.0);
        assert!(s.slide_before_tip_friction >= d.floor_friction, "{s:?}");
    }
}
