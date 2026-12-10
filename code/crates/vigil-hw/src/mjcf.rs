//! MuJoCo models (MJCF) generated from the design: the robot, and the robot at
//! its charging dock.
//!
//! - `write` is the robot alone on a floor at the design's friction, the file
//!   hardware/tools/mjcf_check.py runs its contact checks on.
//! - `robot` is the body fragment a scene composes (vigil-world builds the
//!   apartment around it); `floor_pairs` gives every contact between a floor
//!   surface and a wheel or foot its own friction.
//!
//! Contact model [D]:
//! - Floors never collide by geom type (`contype` 0): each floor and each
//!   wheel or foot meet only through an explicit `<pair>` with the pair's
//!   friction. Friction is a property of the pair of materials, not of each
//!   geom; MuJoCo's default would take the larger of the two geoms'.
//! - Bit `SOLID` (1): bodies against bodies (the shell, the bumper band,
//!   walls, furniture, people).
//! - Bit 2 is unused: it was the walker hitch's tongue and socket, removed
//!   with the walker-delivery descope (2026-11-15).
//! - Drive actuators are in actuator group `DRIVE_GROUP`, so the simulator
//!   removes their torque when the safety controller does (MuJoCo's
//!   `disableactuator`), and they coast. Each is the EPOS4's speed loop as a
//!   torque source (`drive`): its control is kp·ω_c + the loop's integral, which
//!   the simulator computes each step from the joint's measured speed
//!   (`drive::SpeedLoop::step`); its bias −kp·ω and force range ±τ_max are the
//!   rest of the law, evaluated at every RK4 stage.

use crate::design::RobotDesign;
use crate::drive;
use crate::layout::{self, Prim};
use crate::mass::MassModel;
use crate::suspension;
use crate::xml::{v3, Xml};

/// Collision bits (MuJoCo `contype` / `conaffinity`).
pub const SOLID: u32 = 1;
/// Actuator group of the two drive wheels.
pub const DRIVE_GROUP: u32 = 1;
/// Physics step, s [D]: the safety controller's tick (`RobotDesign::safety_tick_hz`
/// is 1 kHz), so each controller tick reads the encoders after one step.
pub const TIMESTEP_S: f64 = 0.001;
/// Constraint softness of the stiff contacts [D]: the charging contacts' pistons on their
/// stops and their tips on the dock's strips (vigil-hw `charge`, `charge_contacts`, `write_dock`).
/// MuJoCo's soft constraints sink in by about a·(1 − d)·timeconst² at rest (a = the
/// unconstrained acceleration), which the default (0.02 s, d ≈ 0.9) turns into centimetres for
/// a light part on a stiff spring. Two time steps and d → 0.99 keep it to hundredths of a mm.
/// The values were set first for the walker hitch's 27 g carriage under its 24 N preload
/// (a ≈ 900 m/s²), removed with the walker-delivery descope (2026-11-15).
pub const STIFF_SOLREF: &str = "0.002 1";
pub const STIFF_SOLIMP: &str = "0.99 0.999 0.001";
/// Softness of every wheel joint's dry friction [D]: the robot's holding brakes and the
/// rolling resistance of its wheels are joint frictionloss
/// (vigil-world sets the robot's to the brake's rated torque, `MujocoBody::brakes`). Under
/// MuJoCo's default friction softness (0.02 s, d 0.9) a braked robot creeps under a push well
/// below that torque (47.8 mm/s at 60 % of the holding force on the rigid model,
/// hardware/tools/mjcf_check.py --brake-hold); a spring-applied brake does not slip below its
/// torque. Two time steps (MuJoCo's floor for timeconst) and the stiffest impedance that
/// stays stable.
pub const WHEEL_FRICTION_SOLREF: &str = "0.002 1";
pub const WHEEL_FRICTION_SOLIMP: &str = "0.999 0.9999 0.001";
/// The drive arms' end stops (elastomer buffers on the pivot bracket) [D]: firm, a few
/// tenths of a mm of give at the wheel under the robot's weight.
pub const ARM_STOP_SOLREF: &str = "0.004 1";
pub const ARM_STOP_SOLIMP: &str = "0.95 0.99 0.001";

/// A stiff contact's softness on a geom (see STIFF_SOLREF); its friction is the geom's or its pair's own.
fn stiff() -> [(&'static str, String); 2] {
    [("solref", STIFF_SOLREF.into()), ("solimp", STIFF_SOLIMP.into())]
}

/// Velocity loop of the neck and head drives [D] (unchanged).
const NECK_KP: f64 = 800.0;
const HEAD_KP: f64 = 30.0;

/// Density of printed ASA, kg/m³: 1.07 g/cm³ (qidi-asa p.2, ISO 1183).
pub const ASA_KG_M3: f64 = 1070.0;

/// What touches a floor, for its pairs with each floor surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    /// The robot's drive tyres.
    RobotTyre,
    /// The OC50 casters' phenolic balls.
    CasterBall,
    /// An OC50 housing's underside (17.8 mm up): meets thresholds, not a flat floor.
    CasterHousing,
}

impl Surface {
    /// Whether the surface can touch a flat floor at all (a housing only meets a step).
    pub fn on_flat_floor(self) -> bool {
        self != Surface::CasterHousing
    }
}

/// Friction of one floor-surface pair: its sliding μ. Rolling resistance is not a
/// contact property here: it is each wheel joint's frictionloss (`rolling_frictionloss_nm`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PairFriction {
    pub slide: f64,
}

/// Rolling resistance as a torque on a wheel's own joint, N·m [P]: Crr × the wheel's design
/// normal load × its radius. In MuJoCo's elliptic cone a condim-6 contact's rolling friction
/// shares one cone with the sliding friction, and a turning wheel always "slips" in roll, so
/// the rolling term saturated and took a third of the tyres' traction (traction ratio 0.326
/// at μ 0.5, hardware/tools/mjcf_check.py --traction). Rolling resistance is a hysteresis
/// loss, not a friction-cone component: the pairs are condim 3 (sliding only) and the loss
/// is the joint's dry friction. vigil-world may reset it from the live normal force.
pub fn rolling_frictionloss_nm(crr: f64, load_n: f64, radius_m: f64) -> f64 {
    crr * load_n * radius_m
}

/// Each drive tyre's rolling resistance on its joint: `power::ROLLING_RESISTANCE` at the
/// springs' nominal wheel load (`suspension::nominal_wheel_load_n`).
pub fn tyre_frictionloss_nm(d: &RobotDesign) -> f64 {
    rolling_frictionloss_nm(crate::power::ROLLING_RESISTANCE, suspension::nominal_wheel_load_n(d), d.wheel_radius)
}

/// A geom that stands on the floor: its name, what it is, and its rolling
/// radius (0 for feet that slide).
#[derive(Clone, Debug, PartialEq)]
pub struct Foot {
    pub geom: String,
    pub surface: Surface,
    pub radius_m: f64,
}

/// A model fragment: bodies for `<worldbody>` and the elements they need.
#[derive(Clone, Debug, Default)]
pub struct Fragment {
    pub bodies: String,
    pub actuators: String,
    pub sensors: String,
    pub contact: String,
    /// `<custom>` numerics: design values a check reads from the model itself.
    pub custom: String,
    pub feet: Vec<Foot>,
}

/// Pose on the floor: x, y, heading (rad).
pub type FloorPose = [f64; 3];

fn quat_yaw(yaw: f64) -> String {
    let (s, c) = (yaw / 2.0).sin_cos();
    format!("{c:.9} 0 0 {s:.9}")
}

/// MJCF quaternion of a layout solid's rotation (R = Rz·Ry·Rx, layout.rs).
fn quat_rpy(rpy: [f64; 3]) -> String {
    let (sr, cr) = (rpy[0] / 2.0).sin_cos();
    let (sp, cp) = (rpy[1] / 2.0).sin_cos();
    let (sy, cy) = (rpy[2] / 2.0).sin_cos();
    let w = cy * cp * cr + sy * sp * sr;
    let x = cy * cp * sr - sy * sp * cr;
    let y = cy * sp * cr + sy * cp * sr;
    let z = sy * cp * cr - cy * sp * sr;
    format!("{w:.9} {x:.9} {y:.9} {z:.9}")
}

fn bits(contype: u32, conaffinity: u32) -> [(&'static str, String); 2] {
    [("contype", contype.to_string()), ("conaffinity", conaffinity.to_string())]
}

/// The robot as a fragment, its base at `at`.
///
/// Bodies: the base (free joint) with the shell, the bumper band, the sites
/// the sensors use; the charging contacts on their slide joints; the four
/// OC50 casters on ball joints; the two drive arms on their sprung hinges
/// (`suspension`), each carrying its holding brake, gearmotor and wheel; the
/// neck and head. Mass and inertia come from `MassModel` (the contacts' and
/// the arms' parts moved to their own bodies).
pub fn robot(d: &RobotDesign, at: FloorPose) -> Fragment {
    let m = MassModel::new(d, 0.0);
    let mut x = Xml::fragment(2);
    let mut feet = Vec::new();
    // The base less what moves on its own joint: each drive arm (its carrier, beam, holding brake
    // and gearmotor; the wheel is the arm's child body) and the charging contacts.
    let apart: Vec<&str> = suspension::ARM_PARTS.iter().flatten().copied().chain(crate::charge::PIN_IDS).collect();
    let (bm, bc, bi) = m.body_split("base", &apart).0;
    x.open("body", &[("name", "base".into()), ("pos", v3([at[0], at[1], 0.001])), ("quat", quat_yaw(at[2]))]);
    x.leaf("freejoint", &[("name", "root".into())]);
    x.leaf("inertial", &[("pos", v3(bc)), ("mass", format!("{bm:.4}")), ("diaginertia", v3(bi))]);
    let mut shell = vec![
        ("name", "shell".to_string()),
        ("type", "cylinder".into()),
        ("size", format!("{} {}", d.base_radius, (d.base_height - 0.06) / 2.0)),
        ("pos", v3([0.0, 0.0, 0.06 + (d.base_height - 0.06) / 2.0])),
        ("rgba", "0.93 0.91 0.86 1".into()),
    ];
    shell.extend(bits(SOLID, SOLID));
    x.leaf("geom", &shell);
    // The bumper band: its uncompressed outer surface [D: rigid; a contact closes its switch].
    let mut bumper = vec![
        ("name", "bumper".to_string()),
        ("type", "cylinder".into()),
        ("size", format!("{} {}", d.bumper_radius, (d.bumper_z1 - d.bumper_z0) / 2.0)),
        ("pos", v3([0.0, 0.0, (d.bumper_z0 + d.bumper_z1) / 2.0])),
        ("rgba", "0.25 0.25 0.25 1".into()),
    ];
    bumper.extend(bits(SOLID, SOLID));
    x.leaf("geom", &bumper);
    // The OC50 housings' undersides, for steps (they never reach a flat floor).
    for (i, c) in d.caster_positions().iter().enumerate() {
        let name = format!("{}_housing", crate::mass::CASTER_BODIES[i]);
        let h = 0.004;
        x.leaf(
            "geom",
            &[
                ("name", name.clone()),
                ("type", "cylinder".into()),
                ("size", format!("{} {}", d.caster_housing_radius, h / 2.0)),
                ("pos", v3([c[0], c[1], d.caster_housing_bottom + h / 2.0])),
                ("contype", "0".into()),
                ("conaffinity", "0".into()),
                ("mass", "0".into()),
                ("rgba", "0.4 0.4 0.4 1".into()),
            ],
        );
        feet.push(Foot { geom: name, surface: Surface::CasterHousing, radius_m: 0.0 });
    }
    x.leaf("site", &[("name", "lidar".into()), ("pos", v3(d.lidar_mount())), ("size", "0.02".into())]);
    x.leaf(
        "site",
        &[
            ("name", "depth_camera".into()),
            ("pos", v3(d.depth_camera_mount())),
            // Tilted up like the URDF's depth_camera_link: negative rotation about y raises +x.
            ("euler", format!("0 {:.6} 0", -d.depth_camera_tilt_deg.to_radians())),
            ("size", "0.02".into()),
        ],
    );
    x.leaf("site", &[("name", "push_point".into()), ("pos", v3([d.base_radius, 0.0, d.base_height])), ("size", "0.01".into())]);
    // Cliff ToF sensors: each site's +z is its beam, tilted outward from straight down.
    for (i, (p, a)) in d.cliff_positions().iter().zip(d.cliff_angles_deg).enumerate() {
        let (az, tilt) = (a.to_radians(), d.cliff_tilt_deg.to_radians());
        let dir = [tilt.sin() * az.cos(), tilt.sin() * az.sin(), -tilt.cos()];
        x.leaf("site", &[("name", format!("cliff_{}", i + 1)), ("pos", v3([p[0], p[1], d.cliff_height])), ("zaxis", v3(dir)), ("size", "0.005".into())]);
    }
    charge_contacts(&mut x, &m);
    for (i, c) in d.caster_positions().iter().enumerate() {
        // Ball casters: free-rolling spheres on ball joints [D: damping]; they
        // meet the floor only through its pairs.
        let name = crate::mass::CASTER_BODIES[i];
        let (cm, _, ci) = m.body(name);
        x.open("body", &[("name", name.into()), ("pos", v3([c[0], c[1], d.caster_radius]))]);
        x.leaf("joint", &[("name", format!("{name}_ball")), ("type", "ball".into()), ("damping", "0.0005".into())]);
        x.leaf("inertial", &[("pos", "0 0 0".into()), ("mass", format!("{cm:.4}")), ("diaginertia", v3(ci))]);
        let geom = format!("{name}_ball");
        x.leaf(
            "geom",
            &[("name", geom.clone()), ("type", "sphere".into()), ("size", format!("{}", d.caster_radius)), ("contype", "0".into()), ("conaffinity", "0".into()), ("rgba", "0.3 0.3 0.3 1".into())],
        );
        feet.push(Foot { geom, surface: Surface::CasterBall, radius_m: d.caster_radius });
        x.close("body");
    }
    // The drive arms (suspension.rs): each a body on a hinge about y at its pivot. The spring is the
    // hinge's stiffness k·L_s² with its zero where the spring would be free, so it holds the design's
    // preload at the nominal angle 0; positive angles lift the wheel; the stops are elastomer buffers.
    let k_theta = d.susp_spring.rate_n_m * d.spring_lever * d.spring_lever;
    let springref = -(d.susp_spring.free_len - d.spring_installed_len) / d.spring_lever;
    for (i, (side, sign)) in [("left", 1.0), ("right", -1.0)].into_iter().enumerate() {
        let pv = layout::arm_pivot(d, sign);
        let rel = |p: [f64; 3]| [p[0] - pv[0], p[1] - pv[1], p[2] - pv[2]];
        let (am, ac, ai) = m.body_split("base", &suspension::ARM_PARTS[i]).1;
        x.open("body", &[("name", format!("{side}_arm")), ("pos", v3(pv))]);
        x.leaf(
            "joint",
            &[
                ("name", format!("{side}_arm")),
                ("type", "hinge".into()),
                ("axis", "0 1 0".into()),
                ("range", format!("{:.6} {:.6}", -d.wheel_droop_max / d.arm_pivot_x, d.wheel_bump_max / d.arm_pivot_x)),
                ("limited", "true".into()),
                ("stiffness", format!("{k_theta:.6}")),
                ("springref", format!("{springref:.9}")),
                ("damping", format!("{}", d.arm_damping)),
                ("solreflimit", ARM_STOP_SOLREF.into()),
                ("solimplimit", ARM_STOP_SOLIMP.into()),
            ],
        );
        x.leaf("inertial", &[("pos", v3(rel(ac))), ("mass", format!("{am:.4}")), ("diaginertia", v3(ai))]);
        // What the arm is, to see it (no contacts, no mass of its own: the inertial above has it).
        for (name, s) in [(format!("{side}_arm_beam"), layout::arm_beam(d, sign)), (format!("{side}_carrier"), layout::parts(d, 0.0).into_iter().find(|p| p.id == layout::SUSPENSION_IDS[i][0]).expect("carrier").solid)] {
            let Prim::Box(b) = s.prim else { unreachable!() };
            x.leaf(
                "geom",
                &[
                    ("name", name),
                    ("type", "box".into()),
                    ("size", format!("{:.6} {:.6} {:.6}", b[0] / 2.0, b[1] / 2.0, b[2] / 2.0)),
                    ("pos", v3(rel(s.pos))),
                    ("quat", quat_rpy(s.rpy)),
                    ("contype", "0".into()),
                    ("conaffinity", "0".into()),
                    ("mass", "0".into()),
                    ("rgba", "0.6 0.62 0.66 1".into()),
                ],
            );
        }
        let (wm, _, wi) = m.body(&format!("{side}_wheel"));
        x.open("body", &[("name", format!("{side}_wheel")), ("pos", v3(rel([0.0, sign * d.wheel_offset, d.wheel_radius])))]);
        x.leaf(
            "joint",
            &[
                ("name", format!("{side}_wheel")),
                ("type", "hinge".into()),
                ("axis", "0 1 0".into()),
                ("damping", "0.05".into()),
                // The rotor and the gearhead as the wheel feels them (`RobotDesign::drive_armature_kgm2`).
                ("armature", format!("{:.6e}", d.drive_armature_kgm2())),
                ("frictionloss", format!("{:.6}", tyre_frictionloss_nm(d))),
                ("solreffriction", WHEEL_FRICTION_SOLREF.into()),
                ("solimpfriction", WHEEL_FRICTION_SOLIMP.into()),
            ],
        );
        x.leaf("inertial", &[("pos", "0 0 0".into()), ("mass", format!("{wm:.4}")), ("diaginertia", v3(wi))]);
        let geom = format!("{side}_tyre");
        x.leaf(
            "geom",
            &[
                ("name", geom.clone()),
                ("type", "cylinder".into()),
                ("size", format!("{} {}", d.wheel_radius, d.wheel_width / 2.0)),
                ("euler", "1.5707963 0 0".into()),
                ("contype", "0".into()),
                ("conaffinity", "0".into()),
                ("rgba", "0.2 0.2 0.2 1".into()),
            ],
        );
        feet.push(Foot { geom, surface: Surface::RobotTyre, radius_m: d.wheel_radius });
        x.close("body");
        x.close("body");
    }
    // The springs on the base, to see them (their mass is in the base's inertial).
    for (i, sign) in [1.0, -1.0].into_iter().enumerate() {
        let s = layout::spring_solid(d, sign, 0.0);
        let Prim::CylZ { d: dia, h } = s.prim else { unreachable!() };
        x.leaf(
            "geom",
            &[
                ("name", layout::SUSPENSION_IDS[i][3].to_string()),
                ("type", "cylinder".into()),
                ("size", format!("{:.6} {:.6}", dia / 2.0, h / 2.0)),
                ("pos", v3(s.pos)),
                ("contype", "0".into()),
                ("conaffinity", "0".into()),
                ("mass", "0".into()),
                ("rgba", "0.75 0.2 0.2 1".into()),
            ],
        );
    }
    let (nm, nc, ni) = m.body("neck");
    x.open("body", &[("name", "neck".into()), ("pos", v3([0.0, 0.0, d.base_height]))]);
    x.leaf("joint", &[("name", "neck".into()), ("type", "slide".into()), ("axis", "0 0 1".into()), ("range", format!("0 {}", d.neck_max)), ("damping", "20".into())]);
    x.leaf("inertial", &[("pos", v3([0.0, 0.0, nc[2] - d.base_height])), ("mass", format!("{nm:.4}")), ("diaginertia", v3(ni))]);
    x.leaf("geom", &[("type", "cylinder".into()), ("size", format!("{} 0.2", d.neck_radius)), ("pos", "0 0 -0.2".into()), ("contype", "0".into()), ("conaffinity", "0".into())]);
    let (hm, hc, hi) = m.body("head");
    x.open("body", &[("name", "head".into()), ("pos", "0 0 0".into())]);
    x.leaf("joint", &[("name", "head_pitch".into()), ("type", "hinge".into()), ("axis", "0 1 0".into()), ("range", "-0.8 0.8".into()), ("damping", "0.5".into())]);
    x.leaf("inertial", &[("pos", v3([0.0, 0.0, hc[2] - d.base_height])), ("mass", format!("{hm:.4}")), ("diaginertia", v3(hi))]);
    let mut head = vec![("type", "cylinder".to_string()), ("size", format!("{} {}", d.head_radius, d.head_height / 2.0)), ("pos", v3([0.0, 0.0, d.head_height / 2.0])), ("rgba", "0.93 0.91 0.86 1".into())];
    head.extend(bits(SOLID, SOLID));
    x.leaf("geom", &head);
    x.leaf("site", &[("name", "head_radar".into()), ("pos", v3([d.head_radius, 0.0, d.head_height * 0.3])), ("size", "0.01".into())]);
    x.close("body");
    x.close("body");
    x.close("body");

    let mut a = Xml::fragment(1);
    let wheel_max = d.max_speed_corridor / d.wheel_radius;
    let law = drive::SpeedLoop::of(d);
    let torque = law.torque_max_nm;
    for side in ["left", "right"] {
        // The EPOS4's speed loop as a torque source (`drive`): force = ctrl − kp·ω, within ±τ_max;
        // ctrl (N·m) = kp·ω_c + the loop's integral, from `drive::SpeedLoop::step` each step.
        a.leaf(
            "general",
            &[
                ("name", format!("{side}_drive")),
                ("joint", format!("{side}_wheel")),
                ("group", DRIVE_GROUP.to_string()),
                ("gainprm", "1".into()),
                ("biastype", "affine".into()),
                ("biasprm", format!("0 0 {}", -law.kp)),
                // Exact (shortest round-trip) values: the law's cap and the model's must be one number.
                ("ctrlrange", format!("{} {}", -law.ctrl_max_nm(wheel_max), law.ctrl_max_nm(wheel_max))),
                ("forcelimited", "true".into()),
                ("forcerange", format!("{} {}", -torque, torque)),
            ],
        );
    }
    a.leaf("position", &[("name", "neck_drive".into()), ("joint", "neck".into()), ("kp", format!("{NECK_KP}")), ("ctrlrange", format!("0 {}", d.neck_max))]);
    a.leaf("position", &[("name", "head_drive".into()), ("joint", "head_pitch".into()), ("kp", format!("{HEAD_KP}")), ("ctrlrange", "-0.8 0.8".into())]);
    let mut s = Xml::fragment(1);
    for side in ["left", "right"] {
        s.leaf("jointpos", &[("name", format!("{side}_encoder")), ("joint", format!("{side}_wheel"))]);
    }
    for side in ["left", "right"] {
        s.leaf("jointpos", &[("name", format!("{side}_arm_angle")), ("joint", format!("{side}_arm"))]);
    }
    for id in crate::charge::PIN_IDS {
        s.leaf("jointpos", &[("name", format!("{id}_travel")), ("joint", id.into())]);
    }
    // Design values, for checks that read them from the model: the drive and test speeds and the
    // cliff stop (`RobotDesign`), the suspension (`suspension`).
    let mut c = Xml::fragment(2);
    for (name, v) in [
        ("speed_creep_m_s", d.test_speed_creep_m_s),
        ("speed_slow_m_s", d.test_speed_slow_m_s),
        ("speed_room_m_s", d.max_speed_room),
        ("max_accel_m_s2", d.max_accel),
        ("max_brake_m_s2", d.max_brake),
        ("brake_torque_nm", d.brake_torque_nm),
        ("drive_armature_kgm2", d.drive_armature_kgm2()),
        ("drive_rotor_inertia_kgm2", d.motor_rotor_inertia),
        ("drive_gear_inertia_kgm2", d.gear_mass_inertia),
        ("drive_gear_ratio", d.drive_gear_ratio),
        // The speed loop (`drive`): its gains, its cap and the inertias its cases use.
        ("drive_kp_nm_s_rad", law.kp),
        ("drive_ki_nm_rad", law.ki),
        ("drive_ti_s", law.ti_s()),
        ("drive_torque_max_nm", law.torque_max_nm),
        ("drive_wheel_inertia_kgm2", drive::wheel_inertia_kgm2(d)),
        ("drive_robot_inertia_kgm2", drive::robot_inertia_kgm2(d)),
        // The continuous torque and the winding's time constant, for the checks' I²t report; the
        // yaw limits and the half-track, for its turn cases.
        ("drive_continuous_torque_nm", drive::continuous_wheel_torque_nm(d)),
        ("drive_winding_time_constant_s", drive::MOTOR_WINDING_TIME_CONSTANT_S),
        ("max_omega_rad_s", d.max_omega),
        ("max_alpha_rad_s2", d.max_alpha),
        ("wheel_offset_m", d.wheel_offset),
        ("speed_loop_sample_s", d.speed_loop_sample_s),
        ("floor_friction", d.floor_friction),
        // The tyres' rolling resistance on their joints (`tyre_frictionloss_nm`), for vigil-world.
        ("tyre_crr", crate::power::ROLLING_RESISTANCE),
        ("drive_wheel_load_n", suspension::nominal_wheel_load_n(d)),
        ("tyre_frictionloss_nm", tyre_frictionloss_nm(d)),
        ("safety_debounce_s", d.bumper_debounce_s),
        ("wheel_radius_m", d.wheel_radius),
        ("cliff_floor_range_m", d.cliff_floor_range()),
        ("cliff_trip_range_m", d.cliff_trip_range()),
        ("cliff_drop_m", d.cliff_drop),
        ("step_down_limit_m", d.step_down_limit_m()),
        ("max_tilt_deg", d.max_tilt_deg),
        ("reaction_time_s", d.reaction_time),
        ("route_ramp_rise_max_m", crate::routes::ROUTE_RAMP.rise_max_m),
        ("route_ramp_rise_max_margin_m", crate::routes::ROUTE_RAMP.rise_max_margin_m),
        ("route_ramp_run_per_rise", crate::routes::ROUTE_RAMP.run_per_rise),
        ("route_ramp_run_per_rise_gentlest", crate::routes::ROUTE_RAMP.run_per_rise_gentlest),
        ("cliff_tof_accuracy_frac", crate::routes::CLIFF_TOF_ACCURACY_FRAC),
        ("route_ramp_lip_m", crate::routes::ROUTE_RAMP.lip_m),
        ("route_ramp_strip_m", crate::routes::ROUTE_RAMP.strip_m),
        ("susp_share_target", d.drive_share_target),
        ("susp_share_band_lo", d.drive_share_band[0]),
        ("susp_share_band_hi", d.drive_share_band[1]),
        ("susp_share_nominal", suspension::nominal_share(d)),
        ("susp_wheel_rate_n_m", suspension::wheel_rate_n_m(d)),
        ("susp_pivot_x_m", d.arm_pivot_x),
    ] {
        c.leaf("numeric", &[("name", name.into()), ("data", format!("{v:.9}"))]);
    }
    Fragment { bodies: x.into_string(), actuators: a.into_string(), sensors: s.into_string(), contact: String::new(), custom: c.into_string(), feet }
}

/// One explicit contact pair per foot that can touch `floor_geom`, with that pair's sliding
/// friction, condim 3 for all [D]: wheels and caster balls turn on their joints, so their
/// rolling resistance is the joint's frictionloss (`rolling_frictionloss_nm`) or its damping
/// (the balls), not a term in the friction cone; feet slide. `step` includes the caster
/// housings (a threshold).
pub fn floor_pairs(floor_geom: &str, feet: &[Foot], step: bool, friction: impl Fn(Surface) -> PairFriction) -> String {
    let mut x = Xml::fragment(1);
    for f in feet.iter().filter(|f| step || f.surface.on_flat_floor()) {
        let pf = friction(f.surface);
        x.leaf(
            "pair",
            &[("geom1", floor_geom.into()), ("geom2", f.geom.clone()), ("condim", "3".into()), ("friction", format!("{:.4} {:.4} 0 0 0", pf.slide, pf.slide))],
        );
    }
    x.into_string()
}

/// The `<option>` every model uses [D]: the 1 kHz step, RK4, elliptic friction cones, and
/// noslip passes against the creep of soft contacts (set for a parked walker, which had to stay
/// parked, before the walker-delivery descope; kept so the models are unchanged).
///
/// RK4, not implicitfast: implicitfast applies the drives' velocity-servo damping (kv on the
/// wheel and its armature) implicitly, outside the constraint solver, so at drive-on the
/// floor pushed the tyres forward while they slid forward (hardware/tools/mjcf_check.py
/// --drive-on, from rest at the acceleration limit, at the kv of 20 then: the wheel centre
/// 184 % off ω·R after 50 ms and 40 mm of slip at 1 ms, 81 % and 20 mm at 0.5 ms; RK4 at
/// 1 ms 0 % and 1.3 mm, at 2.8× the CPU per step). The drives are still a speed feedback inside
/// the step (`drive`: the actuator's bias −kp·ω), and RK4 is stable for a wheel the floor does
/// not hold only while h·kp/I stays under about 2.8: `drive::kp` keeps it at h/T_s ≈ 2.5, and
/// the checks fail on a skid that does not stop as the friction says, or on a MuJoCo
/// bad-acceleration reset, rather than hide it.
pub fn option() -> String {
    format!("  <option timestep=\"{TIMESTEP_S}\" gravity=\"0 0 -9.81\" integrator=\"RK4\" cone=\"elliptic\" noslip_iterations=\"5\"/>\n")
}

/// A whole model: `worldbody` holds the static scene (floors, walls), then the fragments.
pub fn compose(model: &str, worldbody: &str, fragments: &[&Fragment], contact: &str) -> String {
    let mut s = String::from("<?xml version=\"1.0\"?>\n");
    s.push_str(&format!("<mujoco model=\"{model}\">\n"));
    s.push_str("  <!-- Generated by vigil-hw (code/crates/vigil-hw). Do not edit by hand. -->\n");
    s.push_str("  <compiler angle=\"radian\" inertiafromgeom=\"auto\"/>\n");
    s.push_str(&option());
    s.push_str("  <worldbody>\n");
    s.push_str(worldbody);
    for f in fragments {
        s.push_str(&f.bodies);
    }
    s.push_str("  </worldbody>\n");
    let pairs: String = fragments.iter().map(|f| f.contact.as_str()).collect::<String>() + contact;
    if !pairs.is_empty() {
        s.push_str("  <contact>\n");
        s.push_str(&pairs);
        s.push_str("  </contact>\n");
    }
    let actuators: String = fragments.iter().map(|f| f.actuators.as_str()).collect();
    if !actuators.is_empty() {
        s.push_str("  <actuator>\n");
        s.push_str(&actuators);
        s.push_str("  </actuator>\n");
    }
    let sensors: String = fragments.iter().map(|f| f.sensors.as_str()).collect();
    if !sensors.is_empty() {
        s.push_str("  <sensor>\n");
        s.push_str(&sensors);
        s.push_str("  </sensor>\n");
    }
    let custom: String = fragments.iter().map(|f| f.custom.as_str()).collect();
    if !custom.is_empty() {
        s.push_str("  <custom>\n");
        s.push_str(&custom);
        s.push_str("  </custom>\n");
    }
    s.push_str("</mujoco>\n");
    s
}

/// The robot alone on a floor at the design's friction (`floor_friction`
/// for every pair, condim 3; the tyres' rolling resistance `power::ROLLING_RESISTANCE` on their
/// joints): the model hardware/tools/mjcf_check.py checks.
pub fn write(d: &RobotDesign) -> String {
    let r = robot(d, [0.0, 0.0, 0.0]);
    let mut w = Xml::fragment(2);
    w.leaf("light", &[("pos", "0 0 3".into()), ("dir", "0 0 -1".into())]);
    w.leaf("geom", &[("name", "floor".into()), ("type", "plane".into()), ("size", "5 5 0.1".into()), ("contype", "0".into()), ("conaffinity", "0".into())]);
    let pairs = floor_pairs("floor", &r.feet, false, |_| PairFriction { slide: d.floor_friction });
    compose("vigil_robot", &w.into_string(), &[&r], &pairs)
}

// ----- The charging contacts and the dock (vigil-hw `charge`) -------------------------

/// Collision bit of the charging contacts' pistons and the dock's strips; both
/// also carry `SOLID`, so a piston meets anything solid and a strip meets the
/// shell, the boss and the bumper band.
pub const CHARGE: u32 = 4;
/// Friction of a piston on a strip [D: gold on gold, no datasheet gives it].
pub const CHARGE_FRICTION: f64 = 0.3;
/// Each contact's slide [D, numerical]: added inertia (armature) so the
/// 1000 N/m model spring (charge.rs) on the 0.5 g piston rings at about 70 Hz, not 225 Hz, on the
/// 1 ms step, and a damping that settles it within a few cycles; at the 0.01
/// m/s creep the damping adds 0.02 N.
pub const CHARGE_ARMATURE_KG: f64 = 0.005;
pub const CHARGE_DAMPING_N_S_M: f64 = 2.0;

/// The boss and the two spring contacts on the base: each piston on a slide
/// along +x (into the robot), preloaded to the model's preload against its free
/// stop (`springref`), at the model's rate, its travel the piston's 3.1 mm
/// protrusion (charge.rs requirements [D]); its tip a sphere of the piston's radius whose
/// outer point is the free tip (`charge::tip_free_r_m`).
fn charge_contacts(x: &mut Xml, m: &MassModel) {
    use crate::charge::*;
    let depth = BOSS_FACE_R_M - BOSS_INNER_R_M;
    let mut boss = vec![
        ("name", BOSS_ID.to_string()),
        ("type", "box".into()),
        ("size", format!("{:.6} {:.6} {:.6}", depth / 2.0, BOSS_W_M / 2.0, (BOSS_Z_M[1] - BOSS_Z_M[0]) / 2.0)),
        ("pos", v3([-(BOSS_FACE_R_M + BOSS_INNER_R_M) / 2.0, 0.0, (BOSS_Z_M[0] + BOSS_Z_M[1]) / 2.0])),
        ("rgba", "0.93 0.91 0.86 1".into()),
    ];
    boss.extend(bits(SOLID, SOLID));
    x.leaf("geom", &boss);
    let k = pin_rate_n_m();
    let r = PIN_PISTON_D_M / 2.0;
    for (id, z) in PIN_IDS.iter().zip(PIN_Z_M) {
        let at = [-tip_free_r_m(), 0.0, z];
        let (pm, pc, pi) = m.body_split("base", &[id]).1;
        x.open("body", &[("name", (*id).into()), ("pos", v3(at))]);
        x.leaf(
            "joint",
            &[
                ("name", (*id).into()),
                ("type", "slide".into()),
                ("axis", "1 0 0".into()),
                ("range", format!("0 {:.6}", piston_free_m())),
                ("limited", "true".into()),
                ("stiffness", format!("{k:.3}")),
                // Spring force −k(q − springref): the preload outward at the free stop (q = 0).
                ("springref", format!("{:.9}", -PIN_PRELOAD_N / k)),
                ("damping", format!("{CHARGE_DAMPING_N_S_M}")),
                ("armature", format!("{CHARGE_ARMATURE_KG}")),
                ("solreflimit", STIFF_SOLREF.into()),
                ("solimplimit", STIFF_SOLIMP.into()),
            ],
        );
        x.leaf("inertial", &[("pos", v3([pc[0] - at[0], pc[1] - at[1], pc[2] - at[2]])), ("mass", format!("{pm:.6}")), ("diaginertia", pi.map(|v| format!("{:.4e}", v.max(1e-12))).join(" "))]);
        let mut tip = vec![("name", format!("{id}_tip")), ("type", "sphere".into()), ("size", format!("{r:.6}")), ("pos", format!("{r:.6} 0 0")), ("friction", format!("{CHARGE_FRICTION} 0.005 0.0001")), ("rgba", "0.85 0.7 0.2 1".into())];
        tip.extend(bits(SOLID | CHARGE, SOLID | CHARGE));
        // The stiff constraint (STIFF_SOLREF); the friction is the strip pair's own (CHARGE_FRICTION).
        tip.extend(stiff());
        x.leaf("geom", &tip);
        x.leaf("geom", &[("type", "cylinder".into()), ("fromto", format!("{} {}", v3([r, 0.0, 0.0]), v3([piston_free_m(), 0.0, 0.0]))), ("size", format!("{r:.6}")), ("contype", "0".into()), ("conaffinity", "0".into()), ("rgba", "0.85 0.7 0.2 1".into())]);
        x.leaf("site", &[("name", format!("{id}_tip")), ("pos", "0 0 0".into()), ("size", "0.001".into())]);
        x.close("body");
    }
}

/// A dock-frame box (u from the wall face, v along the dock, z up) as a geom.
fn dock_box(x: &mut Xml, name: &str, u: [f64; 2], v: [f64; 2], z: [f64; 2], bit: u32, rgba: &str) {
    let mut g = vec![
        ("name", name.to_string()),
        ("type", "box".into()),
        ("size", format!("{:.6} {:.6} {:.6}", (u[1] - u[0]) / 2.0, (v[1] - v[0]) / 2.0, (z[1] - z[0]) / 2.0)),
        ("pos", v3([(u[0] + u[1]) / 2.0, (v[0] + v[1]) / 2.0, (z[0] + z[1]) / 2.0])),
        ("rgba", rgba.into()),
    ];
    g.extend(bits(bit, bit));
    if bit & CHARGE != 0 {
        g.push(("friction", format!("{CHARGE_FRICTION} 0.005 0.0001")));
        g.extend(stiff());
    }
    x.leaf("geom", &g);
}

/// The robot backing onto its dock (`charge`): the dock frame is the world
/// frame (the wall face on x = 0, the dock facing +x on y = 0), the robot
/// square on 15 mm before its contacts touch the strips. The model
/// hardware/tools/mjcf_check.py's dock check starts from; it sets each case's
/// pose itself. The floor and the dock's plate meet the robot's feet through
/// pairs at the design's friction.
pub fn write_dock(d: &RobotDesign) -> String {
    use crate::charge::*;
    let start = docked_u_m(0.0, 0.0) + 0.015;
    let r = robot(d, [start, 0.0, 0.0]);
    let mut w = Xml::fragment(2);
    w.leaf("light", &[("pos", "0.5 0 3".into()), ("dir", "0 0 -1".into())]);
    w.leaf("geom", &[("name", "floor".into()), ("type", "plane".into()), ("size", "3 3 0.1".into()), ("contype", "0".into()), ("conaffinity", "0".into())]);
    dock_box(&mut w, "wall", [-0.12, 0.0], [-1.0, 1.0], [0.0, 1.0], SOLID, "0.85 0.85 0.8 1");
    w.open("body", &[("name", "dock".into()), ("pos", "0 0 0".into())]);
    for b in dock_blocks() {
        let (bit, rgba) = match b.id {
            _ if b.strip => (SOLID | CHARGE, "0.9 0.75 0.3 1"),
            "plate" => (SOLID, "0.35 0.35 0.37 1"),
            _ => (SOLID, "0.3 0.3 0.32 1"),
        };
        dock_box(&mut w, &format!("dock_{}", b.id), b.u, b.v, b.z, bit, rgba);
    }
    w.close("body");
    let friction = |_: Surface| PairFriction { slide: d.floor_friction };
    let pairs = floor_pairs("floor", &r.feet, false, friction) + &floor_pairs("dock_plate", &r.feet, true, friction);
    let mut c = Xml::fragment(2);
    let [c_lo, c_hi] = working_compression_m();
    for (name, v) in [
        ("charge_working_c_min_m", c_lo),
        ("charge_working_c_max_m", c_hi),
        ("charge_f1_n", pin_force_n(c_lo)),
        ("charge_f2_n", pin_force_n(c_hi)),
        ("charge_fnom_n", pin_force_n(docking_compression_m())),
        ("charge_rate_n_m", pin_rate_n_m()),
        ("charge_tip_free_r_m", tip_free_r_m()),
        ("charge_strip_u_m", strip_u_m()),
        ("charge_docked_u_m", docking_pose_dock_frame()[0]),
        ("charge_creep_m_s", CREEP_M_S),
        ("charge_control_period_s", CONTROL_PERIOD_S),
        ("charge_stop_ticks", STOP_TICKS as f64),
        ("charge_decel_m_s2", d.max_accel),
        ("charge_stop_c_min_m", stop_compression_m(d)[0]),
        ("charge_stop_c_max_m", stop_compression_m(d)[1]),
        // `brake_torque_nm` and `wheel_radius_m` come with the robot fragment's own values.
        ("brake_connect_s", d.brake_connect_s),
        ("dock_tolerance_m", d.dock_tolerance_m),
        ("dock_tolerance_deg", d.dock_tolerance_deg),
    ] {
        c.leaf("numeric", &[("name", name.into()), ("data", format!("{v:.9}"))]);
    }
    c.leaf("text", &[("name", "dock_scene".into()), ("data", "the robot backing onto its dock (vigil-hw charge)".into())]);
    let label = Fragment { custom: c.into_string(), ..Default::default() };
    compose("vigil_robot_dock", &w.into_string(), &[&r, &label], &pairs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_foot_meets_the_floor_through_its_own_pair() {
        let d = RobotDesign::default();
        let r = robot(&d, [0.0, 0.0, 0.0]);
        let flat = floor_pairs("floor", &r.feet, false, |_| PairFriction { slide: 0.5 });
        // Two tyres, four balls; no housings on a flat floor.
        assert_eq!(flat.matches("<pair").count(), 6);
        let step = floor_pairs("step", &r.feet, true, |_| PairFriction { slide: 0.5 });
        assert_eq!(step.matches("<pair").count(), 10, "a step also meets the four housings");
        // Sliding only: rolling resistance is on the wheel joints, not in the friction cone.
        assert!(flat.contains("geom2=\"left_tyre\" condim=\"3\" friction=\"0.5000 0.5000 0 0 0\""));
    }

    /// The drive actuators are the speed loop's torque source: gain 1, bias −kp·ω, the law's
    /// cap as their force range (the same number), a control range the law never reaches; RK4
    /// at the model's step stays inside its stability bound (about 2.8) for the free wheel.
    #[test]
    fn the_drive_actuators_are_the_speed_loops_torque_source() {
        let d = RobotDesign::default();
        let law = drive::SpeedLoop::of(&d);
        let xml = write(&d);
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let acts: Vec<_> = doc.descendants().filter(|n| n.has_tag_name("general")).collect();
        assert_eq!(acts.len(), 2);
        for a in acts {
            assert_eq!(a.attribute("gainprm"), Some("1"));
            assert_eq!(a.attribute("biastype"), Some("affine"));
            assert_eq!(a.attribute("biasprm"), Some("0 0 -7"));
            let range: Vec<f64> = a.attribute("forcerange").unwrap().split(' ').map(|v| v.parse().unwrap()).collect();
            assert_eq!(range, vec![-law.torque_max_nm, law.torque_max_nm]);
            let ctrl: f64 = a.attribute("ctrlrange").unwrap().split(' ').nth(1).unwrap().parse().unwrap();
            assert!(ctrl >= law.kp * d.max_speed_corridor / d.wheel_radius + law.torque_max_nm);
        }
        assert!(TIMESTEP_S * law.kp / drive::wheel_inertia_kgm2(&d) < 2.8);
    }

    /// Rolling resistance sits on the wheel joints: Crr × the wheel's design load × its radius.
    #[test]
    fn rolling_resistance_is_on_the_wheel_joints() {
        let d = RobotDesign::default();
        let tyre = tyre_frictionloss_nm(&d);
        assert!((tyre - crate::power::ROLLING_RESISTANCE * suspension::nominal_wheel_load_n(&d) * d.wheel_radius).abs() < 1e-12);
        assert!(write(&d).contains(&format!("frictionloss=\"{tyre:.6}\"")));
    }

    /// The test speeds reach the model at their recorded values (`RobotDesign::test_speed_*`).
    #[test]
    fn the_test_speeds_are_in_the_model_at_their_recorded_values() {
        let m = write(&RobotDesign::default());
        assert!(m.contains("<numeric name=\"speed_creep_m_s\" data=\"0.044537180\""), "creep speed");
        assert!(m.contains("<numeric name=\"speed_slow_m_s\" data=\"0.101518106\""), "slow speed");
        assert!(!m.contains("hitch"), "the model still names the hitch");
    }

    #[test]
    fn quaternions_follow_the_layouts_rotation_order() {
        // Yaw only: a half-angle about z.
        assert_eq!(quat_rpy([0.0, 0.0, std::f64::consts::PI]), "0.000000000 0.000000000 0.000000000 1.000000000");
        // R = Rz·Ry·Rx: rotating x by roll then y by pitch, the quaternion product qz·qy·qx.
        let q: Vec<f64> = quat_rpy([0.3, 0.2, 0.1]).split(' ').map(|v| v.parse().unwrap()).collect();
        let n: f64 = q.iter().map(|v| v * v).sum();
        assert!((n - 1.0).abs() < 1e-8);
        let p = crate::layout::rotate([0.3, 0.2, 0.1], [1.0, 0.0, 0.0]);
        // Rotate (1,0,0) by q and compare with the layout's own rotation.
        let (w, x, y, z) = (q[0], q[1], q[2], q[3]);
        let r = [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + w * z), 2.0 * (x * z - w * y)];
        for k in 0..3 {
            assert!((r[k] - p[k]).abs() < 1e-8, "{r:?} vs {p:?}");
        }
    }
}
