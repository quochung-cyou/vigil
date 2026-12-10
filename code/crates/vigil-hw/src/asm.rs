//! The layout as the website's 3D assembly parts (vigil-contract `AsmPart`):
//! one record per part for the CAD pipeline, with its supply (bought from a
//! vendor drawing, or made by a process from a material), mass and cut-outs.
//!
//! Frames: every body's origin is the robot frame at the published neck
//! extension `neck`; a body rises by `neck_travel × (neck' − neck)` for
//! another extension `neck'` (the head 1, each telescope section its share,
//! everything else 0). Part positions are envelope centres in that frame.

use crate::design::RobotDesign;
use crate::boards;
use crate::layout::{self, LayoutPart, Prim, Solid};
use crate::mass::{part_masses, MassModel};
use vigil_contract::*;

/// What each layout part is bought as or made from.
fn supply_of(p: &LayoutPart, lower_deck_m: f64) -> (PartSupply, Option<String>, Option<&'static str>) {
    let bought = |drawing: &str, id: &'static str| (PartSupply::Bought { drawing: drawing.into() }, None, Some(id));
    if let Some(b) = board_of(p.id) {
        return bought(b.drawing, b.datasheet.expect("a board record cites its drawing"));
    }
    if let Some(chip) = carrier_chip(p.id) {
        // Our carrier board around the chosen chip: the envelope is an allocation (layout.rs source).
        return bought(&p.source, chip);
    }
    let print = |m: &str| (PartSupply::Made { process: MakeProcess::Print { material: m.into() } }, Some(m.to_string()), None);
    match p.id {
        "lidar" => bought("slamtec-c1: Fig. 4-1 mechanical dimensions", "slamtec-c1"),
        "d435" => bought("realsense-d400: D43x camera dimensions", "realsense-d400"),
        "brake_l" | "brake_r" => bought("mayr-roba-stop-m: K.891 size 2 dimensions, pp.4-5", "mayr-roba-stop-m"),
        "motor_l" | "motor_r" => bought("maxon-gp42c: EC-i 40 + GP 42 C + 16 EASY combination, p.441", "maxon-gp42c"),
        id if id.starts_with("caster_") => bought("omnitrack-oc50: OC50_2D drawing", "omnitrack-oc50"),
        id if id.starts_with("cliff_") => bought("st-vl53l4cd: package outline (carrier envelope [D])", "st-vl53l4cd"),
        "estop" | "estop_head" => bought("omron-a22ne: dimensions p.15", "omron-a22ne"),
        "battery_a" | "battery_b" => bought("bopla-m226-v0: Euromas M 226-V0 (02226094) drawing", "bopla-m226-v0"),
        "skirt" | "shell" | "dome" | "head" => print("ASA"),
        "bumper" => print("TPU 95A"),
        "ring" => print("PC diffuser over an LED strip"),
        "ballast" => (PartSupply::Made { process: MakeProcess::LaserCut { material: "S235 steel".into(), thickness_m: lower_deck_m } }, Some("S235 steel".into()), None),
        "chassis" => (PartSupply::Made { process: MakeProcess::LaserCut { material: "5052-H32 aluminium".into(), thickness_m: layout::UPPER_DECK_THICKNESS_M } }, Some("5052-H32 aluminium".into()), None),
        id if id.starts_with("neck_") => (PartSupply::Made { process: MakeProcess::Cnc { material: "6061-T6 aluminium tube".into() } }, Some("6061-T6 aluminium tube".into()), None),
        "wheel_l" | "wheel_r" => (PartSupply::Made { process: MakeProcess::Cnc { material: "aluminium hub, polyurethane tyre".into() } }, Some("aluminium hub, polyurethane tyre".into()), None),
        "lift_drive" => bought("maxon-gp42c: EC-i 40 + GP 42 C + 16 EASY combination, p.441", "maxon-gp42c"),
        "bay_plate" => (PartSupply::Made { process: MakeProcess::LaserCut { material: "5052-H32 aluminium".into(), thickness_m: layout::BAY_PLATE_THICKNESS_M } }, Some("5052-H32 aluminium".into()), None),
        // The drive-wheel suspension.
        "carrier_l" | "carrier_r" | "arm_l" | "arm_r" | "pivot_l" | "pivot_r" => (PartSupply::Made { process: MakeProcess::Cnc { material: "6082-T6 aluminium".into() } }, Some("6082-T6 aluminium".into()), None),
        "spring_l" | "spring_r" => bought("gutekunst-d276: D-276 product page (d 2.5, De 22.5, L0 81.5 mm)", "gutekunst-d276"),
        // The charging contacts (vigil-hw `charge`).
        "charge_boss" => print("ASA"),
        "charge_pin_minus" | "charge_pin_plus" => bought("precidip-90738-as: product page (rated 12 A); its envelope an allocation [D] (charge.rs) until its drawing is public", "precidip-90738-as"),
        // Every layout part is mapped (test `every_part_has_a_supply`).
        _ => (PartSupply::Bought { drawing: p.source.clone() }, None, None),
    }
}

/// Bay parts built from a vendor drawing (boards.rs): envelope, holes, connectors, chips.
fn board_of(id: &str) -> Option<boards::Board> {
    Some(match id {
        "epos4_l" | "epos4_r" | "epos4_neck" => boards::epos4(),
        "relay" => boards::g9se(),
        "tms570" => boards::launchpad_tms570(),
        "pi5" => boards::pi5(),
        _ => return None,
    })
}

/// Bay parts that are our carrier boards around a chosen chip: the chip's index id.
fn carrier_chip(id: &str) -> Option<&'static str> {
    Some(match id {
        "charger_a" | "charger_b" => "ti-bq25756",
        "dcdc5" => "ti-tpsm63610",
        "dcdc12" => "recom-rpmb12",
        "dcdc24" => "adi-ltm8056",
        "des" => "adi-max96714",
        "brake_driver" => "ti-tps272c45",
        "bms_a" | "bms_b" => "ti-bq76942",
        _ => return None,
    })
}

fn model_of(id: &str) -> PartModel {
    match id {
        "skirt" | "shell" => PartModel::Shell,
        "dome" => PartModel::Dome,
        "bumper" => PartModel::BumperBand,
        "ballast" => PartModel::Ballast,
        "chassis" => PartModel::Plate,
        "head" => PartModel::Head,
        "bay_plate" => PartModel::Plate,
        "lift_drive" => PartModel::Motor,
        id if id.ends_with("_cup") => PartModel::CasterHousing,
        id if board_of(id).is_some() => board_of(id).map(|b| b.model).unwrap_or(PartModel::Module),
        id if carrier_chip(id).is_some() => PartModel::Module,
        "lidar" => PartModel::Lidar,
        "d435" => PartModel::DepthCamera,
        "ring" => PartModel::LedRing,
        "estop" | "estop_head" => PartModel::EStop,
        "battery_a" | "battery_b" => PartModel::CellPack,
        id if id.starts_with("wheel_") => PartModel::Wheel,
        id if id.starts_with("brake_") => PartModel::Brake,
        id if id.starts_with("motor_") => PartModel::Motor,
        id if id.starts_with("caster_") => PartModel::Caster,
        id if id.starts_with("cliff_") => PartModel::TofSensor,
        id if id.starts_with("neck_") => PartModel::Neck,
        // Solid plates (too thin to be drawn as hollow enclosures).
        "carrier_l" | "carrier_r" | "arm_l" | "arm_r" => PartModel::Plate,
        "pivot_l" | "pivot_r" | "spring_l" | "spring_r" => PartModel::Module,
        // The charging contacts' boss is a solid printed block with the contacts' holes; the contacts are bought pins.
        "charge_boss" => PartModel::Plate,
        "charge_pin_minus" | "charge_pin_plus" => PartModel::Module,
        _ => PartModel::Enclosure,
    }
}

/// Wiring-list node a part stands for.
fn node_of(id: &str) -> Option<&'static str> {
    Some(match id {
        "battery_a" | "battery_b" => "battery",
        "motor_l" | "motor_r" => "motors",
        "brake_l" | "brake_r" => "brakes",
        "lidar" => "lidar",
        "d435" => "depth",
        "bumper" => "bumper",
        "estop" => "estop",
        "ring" => "ring",
        "neck_1" | "epos4_neck" => "neck",
        "lift_drive" => "lift",
        "epos4_l" | "epos4_r" => "drivers",
        "relay" => "relay",
        "tms570" => "safety",
        "pi5" => "main",
        "des" => "des",
        "dcdc5" => "dcdc5",
        "dcdc12" => "dcdc12",
        "dcdc24" => "dcdc24",
        "bms_a" | "bms_b" => "bms",
        "charger_a" | "charger_b" => "dock",
        "brake_driver" => "brake_driver",
        id if id.starts_with("cliff_") => "cliff",
        _ => return None,
    })
}

/// Envelope shape, size and centre of a primitive (a cap is drawn as its
/// bounding cylinder, centred half its rise above its base circle).
fn envelope(s: &Solid) -> (AsmShape, [f64; 3], [f64; 3]) {
    let p = s.pos;
    match s.prim {
        Prim::Box(b) => (AsmShape::Box, b, p),
        Prim::CylZ { d, h } => (AsmShape::CylinderZ, [d, d, h], p),
        Prim::CylY { d, len } => (AsmShape::CylinderY, [d, len, d], p),
        Prim::Band { d_out, h, .. } => (AsmShape::Band, [d_out, d_out, h], p),
        Prim::Sphere { d } => (AsmShape::Sphere, [d, d, d], p),
        Prim::Cap { r, rise, .. } => (AsmShape::CylinderZ, [2.0 * r, 2.0 * r, rise], [p[0], p[1], p[2] + rise / 2.0]),
    }
}

fn wall_mm(s: &Solid) -> Option<f64> {
    match s.prim {
        Prim::Band { d_out, d_in, .. } => Some((d_out - d_in) / 2.0 * 1000.0),
        Prim::Cap { wall, .. } => Some(wall * 1000.0),
        _ => None,
    }
}

fn tag_of(source: &str) -> NumberTag {
    let s = source.to_lowercase();
    if s.contains("allocation") || s.contains("envelope [d]") && !s.contains(':') {
        NumberTag::Allocation
    } else if ["slamtec-c1", "realsense-d400", "mayr", "maxon", "omnitrack", "molicel", "st-vl53l4cd", "omron"].iter().any(|k| s.contains(k)) {
        NumberTag::Datasheet
    } else if s.contains("solved") || s.contains("computed") {
        NumberTag::Computed
    } else {
        NumberTag::Design
    }
}

/// Cut-out ids, in the order layout.rs adds them.
fn cutout_ids(id: &str, n: usize) -> Vec<String> {
    let named: &[&str] = match id {
        "dome" => &["lidar_window", "neck_bore", "estop_hole"],
        "ballast" => &["wheel_well_l", "wheel_well_r", "caster_hole_1", "caster_hole_2", "caster_hole_3", "caster_hole_4"],
        // Then layout::DECK_GROMMETS_M in order: grommet_1 … (below).
        "chassis" => &["wheel_well_l", "wheel_well_r", "neck_bore"],
        "bay_plate" => &["neck_bore", "drive_bore"],
        // layout::PACK_GLANDS in order.
        "battery_a" | "battery_b" => &["gland_hole_1", "gland_hole_2"],
        _ => &[],
    };
    (0..n)
        .map(|k| match named.get(k) {
            Some(s) => s.to_string(),
            None if id == "chassis" => format!("grommet_{}", k - named.len() + 1),
            None => format!("cutout_{}", k + 1),
        })
        .collect()
}

/// The robot's bodies at the published extension (see the module comment).
pub fn bodies(d: &RobotDesign) -> Vec<AsmBody> {
    let mut v = vec![
        AsmBody { id: "base".into(), origin_m: [0.0; 3], neck_travel: 0.0 },
        AsmBody { id: "left_wheel".into(), origin_m: [0.0; 3], neck_travel: 0.0 },
        AsmBody { id: "right_wheel".into(), origin_m: [0.0; 3], neck_travel: 0.0 },
        AsmBody { id: "head".into(), origin_m: [0.0; 3], neck_travel: 1.0 },
    ];
    for k in 1..=4 {
        v.push(AsmBody { id: format!("caster_{k}"), origin_m: [0.0; 3], neck_travel: 0.0 });
    }
    for (k, s) in layout::neck_sections(d, 0.0).iter().enumerate().skip(1) {
        v.push(AsmBody { id: format!("neck_{}", k + 1), origin_m: [0.0; 3], neck_travel: s.3 });
    }
    v
}

/// Every part of the robot at neck extension `neck`, as assembly parts.
pub fn robot_parts(d: &RobotDesign, neck: f64) -> Vec<AsmPart> {
    let masses = part_masses(d);
    let mm = MassModel::new(d, neck);
    let ballast_kg = mm.parts.iter().find(|p| p.name.starts_with("ballast")).map(|p| p.mass);
    let t_low = layout::lower_deck_thickness(d, MassModel::others_than_ballast(d, neck));
    layout::parts(d, neck)
        .into_iter()
        .map(|p| {
            let (shape, size, pos) = envelope(&p.solid);
            let tag = tag_of(&p.source);
            let mut dims = vec![AsmDim { quantity: "envelope".into(), value_mm: size[0] * 1000.0, tag, source: p.source.clone() }];
            if let Some(w) = wall_mm(&p.solid) {
                dims.push(AsmDim { quantity: "wall".into(), value_mm: w, tag: NumberTag::Design, source: "design: shell thickness / band wall".into() });
            } else if p.id == "head" {
                dims.push(AsmDim { quantity: "wall".into(), value_mm: d.shell_thickness * 1000.0, tag: NumberTag::Design, source: "design: shell thickness (the head is printed like the shell)".into() });
            } else if p.id.starts_with("battery_") {
                dims.push(AsmDim { quantity: "wall".into(), value_mm: layout::PACK_WALL_M * 1000.0, tag: NumberTag::Datasheet, source: "bopla-m226-v0: (120 − 114) / 2 mm, outer less inside at the same height (drawing 2K 226.007.03)".into() });
            } else if let Some(w) = crate::charge::printed_wall_m(p.id) {
                dims.push(AsmDim { quantity: "wall".into(), value_mm: w * 1000.0, tag: NumberTag::Design, source: "charge.rs: the boss's wall beside each contact's hole [D]".into() });
            }
            let board = board_of(p.id);
            if let Some(b) = &board {
                dims.extend(b.dims.iter().cloned());
            }
            let ids = cutout_ids(p.id, p.cutouts.len());
            let mut features: Vec<AsmFeature> = p
                .cutouts
                .iter()
                .zip(ids)
                .map(|(c, id)| {
                    let (cs, csize, cpos) = envelope(c);
                    // A cut-out wider than its part is a band cut through the wall.
                    let shape = if matches!(c.prim, Prim::CylZ { .. }) && csize[0] > size[0] { AsmShape::Band } else { cs };
                    // Parts with cut-outs (shell, decks, bay) are not rotated: part frame = offset.
                    let local = [cpos[0] - pos[0], cpos[1] - pos[1], cpos[2] - pos[2]];
                    AsmFeature { kind: FeatureKind::Cutout, id, pos_m: local, size_m: csize, shape: Some(shape), depth_m: None, tag: NumberTag::Design, source: "layout.rs cut-out".into(), rpy_rad: (c.rpy != [0.0; 3]).then_some(c.rpy), label: None, form: None, mate: None }
                })
                .collect();
            // Board features are already in the part frame (envelope centre, unrotated).
            if let Some(b) = board {
                features.extend(b.features);
            }
            // A pack's cable glands, standing on its end wall over their holes (layout::PACK_GLANDS).
            if p.id.starts_with("battery_") {
                for (k, (g, c, n)) in layout::pack_gland_places(&p.solid).into_iter().enumerate() {
                    let across = layout::PACK_GLAND_AF_M / (std::f64::consts::PI / 6.0).cos();
                    let mid = [c[0] + n[0] * layout::PACK_GLAND_HEIGHT_M / 2.0 - pos[0], c[1] - pos[1], c[2] - pos[2]];
                    features.push(AsmFeature {
                        kind: FeatureKind::Boss,
                        id: format!("gland_{}", k + 1),
                        pos_m: mid,
                        size_m: [across, across, layout::PACK_GLAND_HEIGHT_M],
                        shape: Some(AsmShape::CylinderZ),
                        depth_m: None,
                        tag: NumberTag::Datasheet,
                        source: format!("hummel-cg-2025: HSK-K M20 × 1.5 1.219.2001.50, H 28 mm, 27 mm across flats (p.11); {} (p.93); its locknut inside the box (p.66)", g.insert),
                        rpy_rad: Some([0.0, n[0] * std::f64::consts::FRAC_PI_2, 0.0]),
                        label: Some(format!("Cable gland: HUMMEL HSK-K M20 + {}", g.insert)),
                        form: None,
                        mate: None,
                    });
                }
            }
            crate::assembly::set_mates(size, &mut features);
            let (supply, material, datasheet) = supply_of(&p, t_low);
            let mass_kg = if p.id == "ballast" { ballast_kg } else { masses.iter().find(|m| m.0 == p.id).map(|m| m.2) };
            AsmPart {
                id: p.id.into(),
                label: p.label.into(),
                node: node_of(p.id).map(Into::into),
                model: model_of(p.id),
                body: p.body.clone(),
                pos_m: pos,
                rpy_rad: p.solid.rpy,
                shape,
                size_m: size,
                sweep_deg: None,
                joints: vec![],
                features,
                dims,
                tag,
                datasheet: datasheet.map(Into::into),
                supply,
                mass_kg,
                material,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_layout_part_becomes_one_assembly_part() {
        let d = RobotDesign::DEFAULT;
        let lp = layout::parts(&d, d.neck_max / 2.0);
        let ap = robot_parts(&d, d.neck_max / 2.0);
        assert_eq!(lp.len(), ap.len());
        let bodies: Vec<String> = bodies(&d).into_iter().map(|b| b.id).collect();
        for p in &ap {
            assert!(bodies.contains(&p.body), "{} rides on unknown body {}", p.id, p.body);
            // Every printed part carries its wall (the CAD builders refuse it otherwise).
            if matches!(p.supply, PartSupply::Made { process: MakeProcess::Print { .. } }) {
                assert!(p.dims.iter().any(|x| x.quantity == "wall"), "{} has no wall", p.id);
            }
            // Every bought part is modelled from an indexed document (no fallback envelope).
            if matches!(p.supply, PartSupply::Bought { .. }) {
                let id = p.datasheet.as_deref().unwrap_or_else(|| panic!("{} is bought from no indexed document", p.id));
                assert!(crate::datasheets::find(id).is_some(), "{}: {id} not in the index", p.id);
            }
        }
        // The bay boards carry their drawings' features.
        let pi = ap.iter().find(|p| p.id == "pi5").unwrap();
        assert_eq!(pi.features.iter().filter(|f| f.kind == FeatureKind::Hole).count(), 4);
        assert!(ap.iter().find(|p| p.id == "tms570").unwrap().features.iter().any(|f| f.id == "J9"));
        assert!(ap.iter().all(|p| p.id != "bay"), "the bay envelope is gone");
        // "neck_k" ids are the telescope's tubes only (the web and the cable router read them so);
        // the lift's gearmotor is a bought motor.
        for p in ap.iter().filter(|p| p.id.starts_with("neck_")) {
            assert_eq!(p.model, PartModel::Neck, "{} carries a neck_ id but is not a tube", p.id);
        }
        let lift = ap.iter().find(|p| p.id == "lift_drive").unwrap();
        assert!(lift.model == PartModel::Motor && matches!(lift.supply, PartSupply::Bought { .. }), "{lift:?}");
        // The dome's LiDAR window is a band cut through the wall.
        let dome = ap.iter().find(|p| p.id == "dome").unwrap();
        let w = dome.features.iter().find(|f| f.id == "lidar_window").unwrap();
        assert_eq!(w.shape, Some(AsmShape::Band));
    }

    #[test]
    fn masses_sum_to_the_target_less_the_budget_items() {
        let d = RobotDesign::DEFAULT;
        let ap = robot_parts(&d, 0.0);
        let sum: f64 = ap.iter().filter_map(|p| p.mass_kg).sum();
        let budget_only = 0.6; // cabling (mass.rs budget item, no envelope)
        assert!((sum + budget_only - d.total_mass).abs() < 1e-6, "{sum}");
    }

    #[test]
    fn telescope_sections_rise_by_their_share() {
        let d = RobotDesign::DEFAULT;
        let b = bodies(&d);
        let n = layout::neck_tubes(&d).0;
        let last = b.iter().find(|x| x.id == format!("neck_{n}")).unwrap();
        assert!((last.neck_travel - 1.0).abs() < 1e-12);
        assert!(b.iter().find(|x| x.id == "base").unwrap().neck_travel == 0.0);
    }
}
