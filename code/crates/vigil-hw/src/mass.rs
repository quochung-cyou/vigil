//! Parts, masses and inertia tensors (standard solid-body formulas), and the
//! composite model by the parallel-axis theorem.
//!
//! Where each part is and how big it is comes from the layout (`layout.rs`);
//! this module adds the masses. Part masses are a design budget [D]; values
//! marked `allocation` are budget slots until the chosen part's datasheet
//! mass replaces them. The two decks weigh what their plates weigh (density
//! × plan area × thickness), and the steel lower deck's thickness is solved
//! so the robot meets its mass target.

use crate::design::RobotDesign;
use crate::layout::{self, Prim, ALUMINIUM_KG_M3, UPPER_DECK_THICKNESS_M};

#[derive(Clone, Copy, Debug)]
pub enum Shape {
    /// Solid cylinder, axis along local z.
    Cylinder {
        r: f64,
        h: f64,
    },
    /// Solid cylinder with its axis along y (wheels, motors).
    CylinderY {
        r: f64,
        h: f64,
    },
    /// Thin cylindrical shell (open), axis z.
    Shell {
        r: f64,
        h: f64,
    },
    Box {
        x: f64,
        y: f64,
        z: f64,
    },
    Sphere {
        r: f64,
    },
}

#[derive(Clone, Debug)]
pub struct Part {
    /// The layout part it is (`layout::parts` id; the budget item's own name otherwise).
    pub id: &'static str,
    pub name: &'static str,
    /// Which rigid body it belongs to: "base", "left_wheel", "right_wheel", "neck", "head", "caster_N".
    pub body: &'static str,
    pub mass: f64,
    pub shape: Shape,
    /// Centre of mass, robot frame.
    pub pos: [f64; 3],
    /// Where the number comes from.
    pub source: &'static str,
}

impl Part {
    /// Principal inertia [Ixx, Iyy, Izz] about the part's own centre of mass.
    pub fn inertia(&self) -> [f64; 3] {
        let m = self.mass;
        match self.shape {
            Shape::Cylinder { r, h } => {
                let t = m * (3.0 * r * r + h * h) / 12.0;
                [t, t, 0.5 * m * r * r]
            }
            Shape::CylinderY { r, h } => {
                let t = m * (3.0 * r * r + h * h) / 12.0;
                [t, 0.5 * m * r * r, t]
            }
            Shape::Shell { r, h } => {
                let t = m * (r * r / 2.0 + h * h / 12.0);
                [t, t, m * r * r]
            }
            Shape::Box { x, y, z } => [
                m * (y * y + z * z) / 12.0,
                m * (x * x + z * z) / 12.0,
                m * (x * x + y * y) / 12.0,
            ],
            Shape::Sphere { r } => {
                let i = 0.4 * m * r * r;
                [i, i, i]
            }
        }
    }
}

/// Allocations for the suspension's small parts [D]: each pivot bracket (two 6 × 20 × 30 mm
/// aluminium lugs ≈ 19 g, a Ø8 × 32 mm steel shaft ≈ 13 g, two plain bearings and two stops),
/// and each spring's two seats.
pub const PIVOT_KG: f64 = 0.040;
pub const SPRING_SEATS_KG: f64 = 0.010;

/// Body names of the four ball casters, in `RobotDesign::caster_positions` order.
pub const CASTER_BODIES: [&str; 4] = ["caster_1", "caster_2", "caster_3", "caster_4"];

/// Mass of each layout part (by layout id), with its source. The lower deck
/// (`ballast`) is not here: it takes what is left of the mass target.
pub fn part_masses(d: &RobotDesign) -> Vec<(&'static str, &'static str, f64, &'static str)> {
    let chassis = ALUMINIUM_KG_M3 * layout::upper_deck_area(d) * UPPER_DECK_THICKNESS_M;
    let bay_plate = ALUMINIUM_KG_M3 * layout::bay_plate_area(d) * layout::BAY_PLATE_THICKNESS_M;
    let mut v = vec![
        ("chassis", "upper deck: aluminium chassis plate", chassis, "computed: aluminium 2700 kg/m³ × plan area × 3 mm"),
        ("battery_a", "battery pack A (<100 Wh)", 1.1, "allocation"),
        ("battery_b", "battery pack B (<100 Wh)", 1.1, "allocation"),
        ("motor_l", "left gearmotor (maxon EC-i 40 + GP 42 C + ENX 16)", 0.539, "maxon datasheets: 170 g + 360 g + 9 g"),
        ("motor_r", "right gearmotor (maxon EC-i 40 + GP 42 C + ENX 16)", 0.539, "maxon datasheets: 170 g + 360 g + 9 g"),
        ("brake_l", "left holding brake (ROBA-stop-M size 2)", d.brake_mass_kg, "mayr K.891 datasheet: 0.76 kg"),
        ("brake_r", "right holding brake (ROBA-stop-M size 2)", d.brake_mass_kg, "mayr K.891 datasheet: 0.76 kg"),
        ("wheel_l", "left wheel", 0.35, "design budget"),
        ("wheel_r", "right wheel", 0.35, "design budget"),
        ("skirt", "shell skirt (ASA)", 0.5, "design budget"),
        ("shell", "shell wall (ASA)", 1.5, "design budget"),
        ("dome", "dome top with LiDAR window", 0.5, "design budget"),
        ("bumper", "bumper ring (TPU) + 4 switch segments", 0.8, "design budget"),
        ("estop", "emergency stop button (latching)", 0.06, "allocation"),
        ("epos4_l", "left drive driver (EPOS4 Compact 60/20)", 0.171, "maxon EPOS4 hardware reference: ≈171 g, Table 2-5"),
        ("epos4_r", "right drive driver (EPOS4 Compact 60/20)", 0.171, "maxon EPOS4 hardware reference: ≈171 g, Table 2-5"),
        ("epos4_neck", "neck driver (EPOS4 Compact 60/20)", 0.171, "maxon EPOS4 hardware reference: ≈171 g, Table 2-5"),
        ("relay", "safety relay (Omron G9SE-221-T05)", 0.18, "Omron G9SE datasheet: ≈180 g, p.9"),
        ("charger_a", "charger A (BQ25756 + power stage)", 0.06, "allocation"),
        ("charger_b", "charger B (BQ25756 + power stage)", 0.06, "allocation"),
        ("dcdc5", "DC-DC 5 V board (TPSM63610)", 0.01, "allocation"),
        ("dcdc12", "DC-DC 12 V board (RPMB12-3.0)", 0.008, "allocation"),
        ("dcdc24", "DC-DC 24 V board (LTM8056)", 0.015, "allocation"),
        ("lift_drive", "neck drive (maxon EC-i 40 + GP 42 C + 16 EASY)", 0.539, "maxon datasheets: 170 g + 360 g + 9 g"),
        ("bay_plate", "bay upper level plate (aluminium)", bay_plate, "computed: aluminium 2700 kg/m³ × plan area × 2 mm"),
        ("tms570", "safety controller LaunchPad (LAUNCHXL2-570LC43)", 0.12, "allocation"),
        ("pi5", "main computer (Raspberry Pi 5)", 0.05, "allocation"),
        ("des", "camera deserializer board (MAX96714)", 0.015, "allocation"),
        ("brake_driver", "brake driver board (TPS272C45)", 0.008, "allocation"),
        ("bms_a", "BMS board A (BQ76942)", 0.03, "allocation"),
        ("bms_b", "BMS board B (BQ76942)", 0.03, "allocation"),
        ("lidar", "RPLIDAR C1", 0.110, "Slamtec C1 datasheet: 110 g"),
        ("d435", "depth camera", 0.10, "allocation"),
        ("ring", "amber light ring (24 LEDs and the TLC5947 on its LED board, PC diffuser)", 0.05, "allocation"),
        ("head", "head (camera, IR LEDs, radar, mics, speaker, screen)", 1.2, "allocation"),
    ];
    // The drive-wheel suspension (layout.rs, suspension.rs), per side.
    let carrier = ALUMINIUM_KG_M3 * d.brake_diameter * d.brake_diameter * layout::CARRIER_THICKNESS_M;
    let beam = match layout::arm_beam(d, 1.0).prim {
        Prim::Box(b) => ALUMINIUM_KG_M3 * b[0] * b[1] * b[2],
        _ => unreachable!(),
    };
    let spring = d.susp_spring.mass_kg + SPRING_SEATS_KG;
    v.extend([
        ("carrier_l", "left drive carrier plate (aluminium, 3 mm)", carrier, "computed: aluminium 2700 kg/m³ × 81 × 81 × 3 mm"),
        ("carrier_r", "right drive carrier plate (aluminium, 3 mm)", carrier, "computed: aluminium 2700 kg/m³ × 81 × 81 × 3 mm"),
        ("arm_l", "left swing arm beam (aluminium 10 × 20 mm)", beam, "computed: aluminium 2700 kg/m³ × the beam's envelope"),
        ("arm_r", "right swing arm beam (aluminium 10 × 20 mm)", beam, "computed: aluminium 2700 kg/m³ × the beam's envelope"),
        ("pivot_l", "left arm pivot: lugs, Ø8 steel shaft, two plain bearings, end stops", PIVOT_KG, "allocation"),
        ("pivot_r", "right arm pivot: lugs, Ø8 steel shaft, two plain bearings, end stops", PIVOT_KG, "allocation"),
        ("spring_l", "left suspension spring (Gutekunst D-276) with its seats", spring, "gutekunst-d276: 25.6 g; seats 10 g allocation"),
        ("spring_r", "right suspension spring (Gutekunst D-276) with its seats", spring, "gutekunst-d276: 25.6 g; seats 10 g allocation"),
    ]);
    // The charging contacts and their boss (vigil-hw `charge`).
    let boss = crate::mjcf::ASA_KG_M3 * (crate::charge::BOSS_FACE_R_M - crate::charge::BOSS_INNER_R_M) * crate::charge::BOSS_W_M * (crate::charge::BOSS_Z_M[1] - crate::charge::BOSS_Z_M[0]);
    v.push((crate::charge::BOSS_ID, "charging contact boss (ASA)", boss, "computed: ASA 1070 kg/m³ (qidi-asa p.2) × the boss envelope"));
    for id in crate::charge::PIN_IDS {
        v.push((id, "charging contact (Preci-Dip 90738-AS)", crate::charge::PIN_MASS_KG, "allocation"));
    }
    for (i, id) in ["cliff_1", "cliff_2", "cliff_3", "cliff_4"].into_iter().enumerate() {
        let _ = i;
        v.push((id, "cliff ToF sensor (VL53L4CD on its carrier)", 0.005, "allocation"));
    }
    for id in ["caster_1", "caster_2", "caster_3", "caster_4"] {
        v.push((id, "caster ball (OC50)", 0.09, "computed: phenolic resin ≈1.3 g/cm³ × Ø50.8 mm sphere"));
    }
    for id in ["caster_1_cup", "caster_2_cup", "caster_3_cup", "caster_4_cup"] {
        v.push((id, "caster housing (OC50)", 0.02, "omnitrack OC50 0.11 kg (vendor product data) less the ball"));
    }
    // Neck: the fixed tube (its drive is its own part); the moving sections share the rest.
    let (n, len, _) = layout::neck_tubes(d);
    let tube = ALUMINIUM_KG_M3 * std::f64::consts::TAU * d.neck_radius * layout::NECK_WALL_M * len;
    v.push(("neck_1", "neck: fixed outer tube (aluminium)", tube, "computed: aluminium 2700 kg/m³ × 2π·r·wall·length"));
    let ids = ["neck_2", "neck_3", "neck_4", "neck_5", "neck_6", "neck_7", "neck_8"];
    for id in ids.iter().take(n - 1) {
        v.push((id, "neck: telescope section", 0.7 / (n - 1) as f64, "allocation"));
    }
    v
}

/// Budget items with no envelope of their own in the layout: (name, mass, centre).
fn budget_items(_d: &RobotDesign) -> Vec<(&'static str, f64, [f64; 3], &'static str)> {
    vec![("cabling", 0.6, [0.0, 0.0, 0.15], "allocation (harness, spread through the base)")]
}

pub struct MassModel {
    pub parts: Vec<Part>,
}

fn shape_of(p: &Prim) -> Shape {
    match *p {
        Prim::Box(s) => Shape::Box { x: s[0], y: s[1], z: s[2] },
        Prim::CylZ { d, h } => Shape::Cylinder { r: d / 2.0, h },
        Prim::CylY { d, len } => Shape::CylinderY { r: d / 2.0, h: len },
        Prim::Band { d_out, h, .. } => Shape::Shell { r: d_out / 2.0, h },
        Prim::Sphere { d } => Shape::Sphere { r: d / 2.0 },
        Prim::Cap { r, rise, .. } => Shape::Cylinder { r, h: rise },
    }
}

/// URDF/MJCF rigid body a layout body belongs to: the telescope's moving
/// sections ride on the one prismatic neck joint.
fn rigid_body(b: &str) -> &'static str {
    match b {
        "base" => "base",
        "head" => "head",
        "left_wheel" => "left_wheel",
        "right_wheel" => "right_wheel",
        "caster_1" => "caster_1",
        "caster_2" => "caster_2",
        "caster_3" => "caster_3",
        "caster_4" => "caster_4",
        _ if b.starts_with("neck") => "neck",
        _ => "base",
    }
}

impl MassModel {
    /// Mass of everything but the lower deck.
    pub fn others_than_ballast(d: &RobotDesign, _neck: f64) -> f64 {
        part_masses(d).iter().map(|x| x.2).sum::<f64>() + budget_items(d).iter().map(|x| x.1).sum::<f64>()
    }

    /// The design's parts, placed by the layout. The steel lower deck takes
    /// the remainder of `total_mass`.
    pub fn new(d: &RobotDesign, neck: f64) -> Self {
        let masses = part_masses(d);
        let others = Self::others_than_ballast(d, neck);
        let mut parts = Vec::new();
        for lp in layout::parts(d, neck) {
            let (name, mass, source) = if lp.id == "ballast" {
                ("ballast plate (steel)", d.total_mass - others, "sized to reach the mass target and lower the centre of gravity")
            } else if let Some(m) = masses.iter().find(|m| m.0 == lp.id) {
                (m.1, m.2, m.3)
            } else {
                continue; // massless envelope (the e-stop head is in the e-stop mass)
            };
            parts.push(Part { id: lp.id, name, body: rigid_body(&lp.body), mass, shape: shape_of(&lp.solid.prim), pos: lp.solid.pos, source });
        }
        for (name, mass, pos, source) in budget_items(d) {
            parts.push(Part { id: name, name, body: "base", mass, shape: Shape::Cylinder { r: 0.15, h: 0.15 }, pos, source });
        }
        MassModel { parts }
    }

    pub fn total(&self) -> f64 {
        self.parts.iter().map(|p| p.mass).sum()
    }

    pub fn centre_of_mass(&self) -> [f64; 3] {
        let m = self.total();
        let mut c = [0.0; 3];
        for p in &self.parts {
            for (k, ck) in c.iter_mut().enumerate() {
                *ck += p.mass * p.pos[k] / m;
            }
        }
        c
    }

    /// Mass, centre of mass and inertia [Ixx, Iyy, Izz] of one rigid body
    /// about its own centre of mass (parallel-axis theorem; off-diagonal terms
    /// neglected: parts are placed symmetrically).
    pub fn body(&self, body: &str) -> (f64, [f64; 3], [f64; 3]) {
        self.body_split(body, &[]).0
    }

    /// `body` for the parts of `body` whose ids are not in `apart`, and the
    /// same for those that are (for a physics model that moves them on their
    /// own joint, as the MJCF does the drive arms and the charging contacts).
    pub fn body_split(&self, body: &str, apart: &[&str]) -> ((f64, [f64; 3], [f64; 3]), (f64, [f64; 3], [f64; 3])) {
        let rest: Vec<&Part> = self.parts.iter().filter(|p| p.body == body && !apart.contains(&p.id)).collect();
        let own: Vec<&Part> = self.parts.iter().filter(|p| p.body == body && apart.contains(&p.id)).collect();
        (Self::lump(&rest), Self::lump(&own))
    }

    fn lump(ps: &[&Part]) -> (f64, [f64; 3], [f64; 3]) {
        let m: f64 = ps.iter().map(|p| p.mass).sum();
        if m <= 0.0 {
            return (0.0, [0.0; 3], [0.0; 3]);
        }
        let mut c = [0.0; 3];
        for p in ps {
            for (ck, pk) in c.iter_mut().zip(p.pos) {
                *ck += p.mass * pk / m;
            }
        }
        let mut i = [0.0; 3];
        for p in ps {
            let pi = p.inertia();
            let d = [p.pos[0] - c[0], p.pos[1] - c[1], p.pos[2] - c[2]];
            i[0] += pi[0] + p.mass * (d[1] * d[1] + d[2] * d[2]);
            i[1] += pi[1] + p.mass * (d[0] * d[0] + d[2] * d[2]);
            i[2] += pi[2] + p.mass * (d[0] * d[0] + d[1] * d[1]);
        }
        (m, c, i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mass_target_is_met_and_ballast_positive() {
        let d = RobotDesign::default();
        let m = MassModel::new(&d, 0.0);
        assert!((m.total() - d.total_mass).abs() < 1e-9);
        let ballast = m.parts.iter().find(|p| p.name.starts_with("ballast")).unwrap();
        assert!(ballast.mass > 0.0, "parts exceed the mass target");
    }

    /// The lower deck's thickness follows from its mass and fits under the drivetrain.
    #[test]
    fn ballast_plate_is_as_thick_as_its_steel_needs() {
        let d = RobotDesign::default();
        let m = MassModel::new(&d, 0.0);
        let ballast = m.parts.iter().find(|p| p.name.starts_with("ballast")).unwrap();
        let t = layout::lower_deck_thickness(&d, MassModel::others_than_ballast(&d, 0.0));
        assert!((ballast.mass - layout::STEEL_KG_M3 * layout::lower_deck_area(&d) * t).abs() < 1e-9);
        let top = layout::LOWER_DECK_BOTTOM_M + t;
        assert!(top + layout::CLEARANCE_M <= d.wheel_radius - d.brake_diameter.max(d.motor_diameter) / 2.0, "deck top {top}");
    }

    #[test]
    fn every_layout_part_with_mass_is_in_the_model() {
        let d = RobotDesign::default();
        let ids: Vec<&str> = layout::parts(&d, 0.0).iter().map(|p| p.id).collect();
        for (id, ..) in part_masses(&d) {
            assert!(ids.contains(&id), "mass for {id} but no layout part");
        }
    }

    #[test]
    fn cylinder_inertia_matches_formula() {
        let p = Part {
            id: "t",
            name: "t",
            body: "base",
            mass: 2.0,
            shape: Shape::Cylinder { r: 0.1, h: 0.2 },
            pos: [0.0; 3],
            source: "",
        };
        let i = p.inertia();
        assert!((i[2] - 0.5 * 2.0 * 0.01).abs() < 1e-12);
        assert!((i[0] - 2.0 * (3.0 * 0.01 + 0.04) / 12.0).abs() < 1e-12);
    }
}
