//! The website export: everything the Hardware page and the 3D robot model
//! show, built from the design source plus the two simulation reports
//! (MuJoCo contact checks, safety-controller scenarios), with a manifest of
//! input and output hashes.

use crate::battery::BATTERY;
use crate::datasheets::INDEX;
use crate::design::{RobotDesign, DEPTH_POSTURES_M, LOOK_PAUSE_M};
use crate::layout;
use crate::links;
use crate::docs::{BOM, WIRES, WIRE_NODES, WIRING_RULES};
use crate::inventory::COMPONENTS;
use crate::mass::MassModel;
use crate::power::{self, LINES};
use crate::stability::analyse;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use vigil_contract::*;

pub const ROBOT_NAME: &str = "Vigil care robot";

fn num(label: &str, value: f64, unit: &str, tag: NumberTag, source: &str) -> HwNumber {
    HwNumber { label: label.into(), value, unit: unit.into(), tag, source: source.into() }
}

fn tag_of(src: power::Source) -> NumberTag {
    match src {
        power::Source::Datasheet(_) => NumberTag::Datasheet,
        power::Source::Design => NumberTag::Design,
        power::Source::Allocation => NumberTag::Allocation,
        power::Source::Computed => NumberTag::Computed,
    }
}

pub fn geometry(d: &RobotDesign) -> RobotGeometry {
    let estop = [
        d.estop_radius * d.estop_angle_deg.to_radians().cos(),
        d.estop_radius * d.estop_angle_deg.to_radians().sin(),
    ];
    RobotGeometry {
        base_radius_m: d.base_radius,
        base_height_m: d.base_height,
        dome_rise_m: d.dome_rise,
        shell_thickness_m: d.shell_thickness,
        wheel_radius_m: d.wheel_radius,
        wheel_width_m: d.wheel_width,
        wheel_offset_m: d.wheel_offset,
        caster_radius_m: d.caster_radius,
        casters: d.caster_positions(),
        neck_radius_m: d.neck_radius,
        neck_max_m: d.neck_max,
        head_radius_m: d.head_radius,
        head_height_m: d.head_height,
        lidar_height_m: d.lidar_height,
        depth_camera_height_m: d.depth_camera_height,
        bumper_radius_m: d.bumper_radius,
        bumper_z0_m: d.bumper_z0,
        bumper_z1_m: d.bumper_z1,
        bumper_segments: d.bumper_segments as u32,
        cliff_sensors: d.cliff_positions().to_vec(),
        cliff_spots: d.cliff_spots().to_vec(),
        cliff_height_m: d.cliff_height,
        cliff_tilt_deg: d.cliff_tilt_deg,
        estop,
        overall_height_m: [d.overall_height(0.0), d.overall_height(d.neck_max)],
    }
}

fn limits(d: &RobotDesign) -> Vec<HwNumber> {
    let p = "PLAN §5.4";
    vec![
        num("Speed limit in rooms", d.max_speed_room, "m/s", NumberTag::Design, p),
        num("Speed limit in empty corridors", d.max_speed_corridor, "m/s", NumberTag::Design, p),
        num("Braking limit", d.max_brake, "m/s²", NumberTag::Design, p),
        num("Acceleration limit", d.max_accel, "m/s²", NumberTag::Design, "drive limit"),
        num("Yaw acceleration limit", d.max_alpha, "rad/s²", NumberTag::Design, "drive limit"),
        num("Reaction time in the stopping budget", d.reaction_time, "s", NumberTag::Design, p),
        num("Neck rate", d.neck_rate, "m/s", NumberTag::Design, "actuator"),
        num("Head pitch rate", d.head_rate, "rad/s", NumberTag::Design, "actuator"),
        num(
            "Contact speed the bumper band absorbs",
            d.contact_absorb_speed(),
            "m/s",
            NumberTag::Computed,
            "v·(debounce + 1 tick) + v²/2a = band travel − pretravel",
        ),
        num(
            "Contact-safe speed near obstacles",
            d.contact_safe_speed_m_s(),
            "m/s",
            NumberTag::Computed,
            &format!("{:.2} × the absorbable speed [D margin]; RobotDesign::contact_safe_speed_m_s()", d.contact_speed_margin),
        ),
        num("D435 upward tilt", d.depth_camera_tilt_deg, "°", NumberTag::Design, "DESIGN.md › D435 mount"),
        num("LiDAR ahead of the base centre", d.lidar_x, "m", NumberTag::Design, "layout: in front of the neck's fixed tube"),
        num("LiDAR rear blind sector (the neck's fixed tube)", layout::lidar_blind_sector_deg(d).1, "°", NumberTag::Computed, "2·asin(neck radius / LiDAR offset), centred behind"),
    ]
}

fn mass(d: &RobotDesign) -> MassBudget {
    let m = MassModel::new(d, 0.0);
    let ballast = m.parts.iter().find(|p| p.name.starts_with("ballast")).map(|p| p.mass).unwrap_or(0.0);
    let parts = m
        .parts
        .iter()
        .map(|p| {
            let (tag, source) = if p.source.starts_with("allocation") {
                (NumberTag::Allocation, p.source.to_string())
            } else if p.source.starts_with("design budget") {
                (NumberTag::Design, p.source.to_string())
            } else if p.source.contains("datasheet") {
                (NumberTag::Datasheet, p.source.to_string())
            } else {
                (NumberTag::Computed, p.source.to_string())
            };
            MassPart { name: p.name.into(), body: p.body.into(), mass_kg: p.mass, tag, source }
        })
        .collect();
    MassBudget { target_kg: d.total_mass, ballast_kg: ballast, parts }
}

fn stability(d: &RobotDesign) -> Vec<HwNumber> {
    let (a, b) = (analyse(d, 0.0), analyse(d, d.neck_max));
    let c = NumberTag::Computed;
    vec![
        num("Centre of gravity, neck retracted", a.cog_height_m, "m", c, "mass model"),
        num("Centre of gravity, neck extended", b.cog_height_m, "m", c, "mass model"),
        num("Support polygon inradius", a.support_inradius_m, "m", c, "contact hexagon"),
        num("Acceleration to tip, neck retracted", a.tip_accel_m_s2, "m/s²", c, "g·r_in / h_cog"),
        num("Acceleration to tip, neck extended", b.tip_accel_m_s2, "m/s²", c, "g·r_in / h_cog"),
        num("Slides before tipping below floor friction", a.slide_before_tip_friction, "μ", c, "r_in / (the springs' drive-wheel share × shell height); the casters roll"),
        num("Drive-wheel share of the weight (springs, nominal)", 100.0 * crate::suspension::nominal_share(d), "%", c, "suspension: arm statics, Gutekunst D-276 at its installed length"),
        num("Drive-wheel rate (each wheel)", crate::suspension::wheel_rate_n_m(d) / 1000.0, "N/mm", c, "suspension: k·(L_s / x_p)²"),
        num("Step the front casters climb head-on (quasi-static)", crate::stability::caster_step_limit_m(d) * 1000.0, "mm", c, "stability: edge force through the ball, the arms' anti-squat, μ floor friction"),
        num("Step both drive wheels climb head-on (quasi-static)", crate::stability::drive_wheel_step_limit_m(d) * 1000.0, "mm", c, "stability: tan θ ≤ μ, nothing pushes them"),
        num("Restoring moment", a.restoring_moment_nm, "N·m", c, "m·g·r_in"),
        num("Neck clutch release torque", a.neck_clutch_nm, "N·m", c, "2/3 of the restoring moment [D]"),
        num("Push at head height that tips a rigid neck", a.head_tip_force_n, "N", c, "restoring moment / head height"),
        num("Vertical load on the dome rim that tips it", a.rim_tip_load_n, "N", c, "m·g·r_in / (r_rim − r_in)"),
    ]
}

/// The computed design checks with their acceptance rules.
pub fn export_checks(d: &RobotDesign, route: &links::CameraRoute) -> Vec<DesignCheck> {
    let (a, b) = (analyse(d, 0.0), analyse(d, d.neck_max));
    let tip = a.tip_accel_m_s2.min(b.tip_accel_m_s2);
    let stop_room = d.stopping_distance(d.max_speed_room);
    let look = d.cliff_look_ahead();
    let t = power::totals(d);
    let dock_w = t.docked_w + BATTERY.dock_supply_w(0.5);
    let (absorb, safe) = (d.contact_absorb_speed(), d.contact_safe_speed_m_s());
    let whole = DEPTH_POSTURES_M.iter().map(|p| d.depth_whole_from(p.1)).fold(0.0, f64::max);
    let level = RobotDesign { depth_camera_tilt_deg: 0.0, ..*d };
    let whole_level = DEPTH_POSTURES_M.iter().map(|p| level.depth_whole_from(p.1)).fold(0.0, f64::max);
    let clear = layout::findings(d);
    let (_, blind) = layout::lidar_blind_sector_deg(d);
    let rates = crate::docs::rates_are_backed();
    let camera = links::camera_findings(route);
    let coax_m = route.coax_m;
    let relay_margin = d.estop_relay_delay_s * (1.0 - d.estop_relay_tolerance) - (d.reaction_time + d.max_speed_corridor / d.max_brake);
    vec![
        DesignCheck {
            name: "Every part fits inside the shell and no two parts overlap".into(),
            value: num("clearance findings (neck retracted, half, fully out)", clear.len() as f64, "", NumberTag::Computed, "layout.rs: solid sampling at 2 mm"),
            rule: if clear.is_empty() { "0 findings".into() } else { format!("0 findings; found: {}", clear.iter().map(|f| f.text.as_str()).collect::<Vec<_>>().join(" ")) },
            pass: clear.is_empty(),
        },
        DesignCheck {
            name: "The LiDAR sees all round except the sector behind the neck".into(),
            value: num("rear blind sector", blind, "°", NumberTag::Computed, "layout: the neck's fixed tube seen from the LiDAR; nothing else crosses the C1 optical band"),
            rule: format!("≤ {:.0}° [D], centred behind the robot; the dome window spans the C1 optical window (slamtec-c1 Fig. 4-1)", d.lidar_blind_max_deg),
            pass: blind <= d.lidar_blind_max_deg,
        },
        DesignCheck {
            name: "Every data link runs within what both ends are rated for".into(),
            value: num("data links with a rate", WIRES.iter().filter(|w| w.rate.is_some()).count() as f64, "", NumberTag::Computed, "docs.rs WIRES: rate and each end's datasheet rating"),
            rule: match &rates {
                Ok(()) => "every bit-stream link has a rate ≤ each rated end (level lines and the radio excepted)".into(),
                Err(e) => format!("every bit-stream link has a rate ≤ each rated end; found: {e}"),
            },
            pass: rates.is_ok(),
        },
        DesignCheck {
            name: "The head camera reaches the main computer within its cables' ratings".into(),
            value: num("GMSL2 coax through the neck, as cut", coax_m, "m", NumberTag::Computed, &route.source),
            rule: if camera.is_empty() {
                format!("flat cables as routed + {:.0} mm slack ≤ 200 mm (rpi-cm3-brief, rpi-camera-cable); coax as cut ≤ {:.0} m (adi-max96714, solid coax at 6 Gbps); CSI-2 out ≥ in", links::FPC_SLACK_M * 1000.0, links::GMSL2_SOLID_COAX_REACH_M)
            } else {
                format!("every segment within its rating; found: {}", camera.join("; "))
            },
            pass: camera.is_empty(),
        },
        DesignCheck {
            name: "The safety relay removes torque only after the robot has stopped".into(),
            value: num("shortest relay off-delay − stop time from the corridor limit", relay_margin, "s", NumberTag::Computed, "omron-g9se 1.5 s −10 % against reaction + v/a"),
            rule: format!(
                "> 0: relay ≥ {:.2} s (1.5 s −10 %), stop ≤ {:.2} s ({:.1} s reaction + {:.1} m/s at {:.1} m/s²)",
                d.estop_relay_delay_s * (1.0 - d.estop_relay_tolerance),
                d.reaction_time + d.max_speed_corridor / d.max_brake,
                d.reaction_time,
                d.max_speed_corridor,
                d.max_brake
            ),
            pass: relay_margin > 0.0,
        },
        DesignCheck {
            name: "The bumper band absorbs a contact at the contact-safe speed".into(),
            value: num("contact-safe speed", safe, "m/s", NumberTag::Computed, "RobotDesign::contact_safe_speed_m_s()"),
            rule: format!(
                "≤ {absorb:.3} m/s the band absorbs ({:.0} mm travel less {:.0} mm pretravel, {:.0} ms debounce + 1 ms tick, {:.1} m/s²); margin {:.2} [D]",
                d.bumper_travel * 1000.0,
                d.bumper_pretravel * 1000.0,
                d.bumper_debounce_s * 1000.0,
                d.max_brake,
                d.contact_speed_margin
            ),
            pass: safe <= absorb,
        },
        DesignCheck {
            name: "At the look pause the D435 sees a person whole, floor to head".into(),
            value: num("nearest distance every posture is whole in view", whole, "m", NumberTag::Computed, "depth view geometry"),
            rule: format!(
                "≤ {LOOK_PAUSE_M:.1} m look pause (lying 0.25 m, sitting on the floor 0.90 m, seated on a chair 1.35 m [D]); level mount: {whole_level:.2} m"
            ),
            pass: whole <= LOOK_PAUSE_M,
        },
        DesignCheck {
            name: "Braking cannot tip the robot".into(),
            value: num("tip acceleration / braking limit", tip / d.max_brake, "×", NumberTag::Computed, "stability"),
            rule: "≥ 5× margin".into(),
            pass: tip / d.max_brake >= 5.0,
        },
        DesignCheck {
            name: "A push at the shell top slides it before it tips".into(),
            value: num("friction where sliding wins", a.slide_before_tip_friction, "μ", NumberTag::Computed, "stability: only the drive wheels resist a push (the ball casters roll)"),
            rule: format!("≥ floor friction {:.2} [M per site]", d.floor_friction),
            pass: a.slide_before_tip_friction >= d.floor_friction,
        },
        DesignCheck {
            name: "Neck clutch releases before the robot tips".into(),
            value: num("clutch release torque", a.neck_clutch_nm, "N·m", NumberTag::Computed, "stability"),
            rule: "≤ 25 N·m (PLAN §5.4)".into(),
            pass: a.neck_clutch_nm <= 25.0,
        },
        DesignCheck {
            name: "A hand leaning on the dome does not tip it (the dome is not a seat)".into(),
            value: num("rim load that tips it", a.rim_tip_load_n, "N", NumberTag::Computed, "stability"),
            rule: "> 200 N leaning load [D]; a seated adult (≈ 700 N) would tip it, so the dome must not be sat on".into(),
            pass: a.rim_tip_load_n > 200.0,
        },
        DesignCheck {
            name: "Cliff sensors see a drop before the casters reach it at room speed".into(),
            value: num("cliff look-ahead − stopping distance at room speed", look - stop_room, "m", NumberTag::Computed, "design + PLAN §5.4 stopping budget"),
            rule: format!("> 0 (look-ahead {:.3} m, stopping {:.3} m from {:.1} m/s)", look, stop_room, d.max_speed_room),
            pass: look > stop_room,
        },
        DesignCheck {
            name: "The holding brakes hold the robot on the steepest ramp".into(),
            value: num("brake torque / torque needed per wheel", d.brake_torque_nm / d.ramp_holding_torque(), "×", NumberTag::Computed, "mayr-roba-stop-m 2 N·m vs m·g·sin θ·r / 2 on 1:12"),
            rule: format!("≥ 2× margin [D] (needs {:.2} N·m per wheel on a 1:12 ramp)", d.ramp_holding_torque()),
            pass: d.brake_torque_nm / d.ramp_holding_torque() >= 2.0,
        },
        DesignCheck {
            name: "Braking on the springs cannot skid the wheels".into(),
            value: num("brake deceleration", d.brake_decel(), "m/s²", NumberTag::Computed, "2 × 2 N·m / (r · m)"),
            rule: format!("≤ traction limit {:.2} m/s² (μ {:.2}, the springs' {:.0} % on the drive wheels less the arms' anti-lift {:.2})", d.traction_decel_limit(), d.floor_friction, crate::suspension::nominal_share(d) * 100.0, crate::suspension::anti_squat(d)),
            pass: d.brake_decel() <= d.traction_decel_limit(),
        },
        DesignCheck {
            name: "A brake stop cannot tip the robot".into(),
            value: num("tip acceleration / brake deceleration", tip / d.brake_decel(), "×", NumberTag::Computed, "stability + brakes"),
            rule: "≥ 2×".into(),
            pass: tip / d.brake_decel() >= 2.0,
        },
        DesignCheck {
            name: "The dock supply carries night watch and the CC charge".into(),
            value: num("dock supply at CC (loads + charge)", dock_w, "W", NumberTag::Computed, "power budget + battery"),
            rule: format!("≤ {:.0} W dock rating [D]", BATTERY.dock_supply_rating_w),
            pass: dock_w <= BATTERY.dock_supply_rating_w,
        },
        DesignCheck {
            name: "Each pack stays under the 100 Wh air-shipping threshold".into(),
            value: num("pack energy", BATTERY.pack_energy_wh(), "Wh", NumberTag::Computed, "molicel-p42a × 6S1P"),
            rule: "< 100 Wh (PLAN §5.4, UN 38.3)".into(),
            pass: BATTERY.pack_energy_wh() < 100.0,
        },
    ]
}

fn power_view(d: &RobotDesign) -> PowerBudgetView {
    let t = power::totals(d);
    PowerBudgetView {
        loads: LINES
            .iter()
            .map(|l| PowerLoad {
                load: l.load.into(),
                docked_w: l.docked_w,
                awake_w: l.awake_w,
                tag: tag_of(l.source),
                source: match l.source.reference() {
                    Some(id) => format!("{id}: {}", l.note),
                    None => l.note.into(),
                },
            })
            .collect(),
        totals: vec![
            num("Docked night watch", t.docked_w, "W", NumberTag::Computed, &format!("loads / DC-DC efficiency {:.2} [D]", power::DCDC_EFFICIENCY)),
            num("Awake, standing", t.awake_w, "W", NumberTag::Computed, "loads / DC-DC efficiency"),
            num("Driving, extra per m/s", t.drive_w_per_m_s, "W per m/s", NumberTag::Computed, &format!("rolling resistance {:.3} [D] × m·g / drivetrain {:.2} [D]", power::ROLLING_RESISTANCE, power::DRIVETRAIN_EFFICIENCY)),
            num("Run time awake, standing, full to empty", BATTERY.energy_wh() / t.awake_w, "h", NumberTag::Computed, "battery energy / awake power"),
        ],
    }
}

fn battery_view() -> BatteryView {
    let b = &BATTERY;
    let c = &b.cell;
    let p = b.profile();
    let ds = "molicel-p42a";
    let curve = (0..=100)
        .map(|k| {
            let soc = k as f64 / 100.0;
            [soc, b.charge_current(soc, b.dock_ambient_c)]
        })
        .collect();
    BatteryView {
        cell: c.name.into(),
        layout: format!("{} packs of {}S{}P", b.packs, b.series, b.parallel),
        numbers: vec![
            num("Cell capacity", c.capacity_ah, "Ah", NumberTag::Datasheet, ds),
            num("Cell energy", c.energy_wh, "Wh", NumberTag::Datasheet, ds),
            num("Pack energy", b.pack_energy_wh(), "Wh", NumberTag::Computed, "cell energy × 6"),
            num("Battery energy", b.energy_wh(), "Wh", NumberTag::Computed, "two packs"),
            num("Battery energy, minimum cells", b.energy_min_wh(), "Wh", NumberTag::Computed, "cell minimum × 12"),
            num("Bus voltage, empty", b.bus_v()[0], "V", NumberTag::Computed, "2.5 V cut-off × 6"),
            num("Bus voltage, nominal", b.bus_v()[1], "V", NumberTag::Computed, "3.6 V × 6"),
            num("Bus voltage, full", b.bus_v()[2], "V", NumberTag::Computed, "4.2 V × 6"),
            num("Charge current per string (CC)", c.std_charge_a, "A", NumberTag::Datasheet, ds),
            num("Charge cut-off current", c.charge_cut_a, "A", NumberTag::Datasheet, ds),
            num("Standard charge time", c.std_charge_h, "h", NumberTag::Datasheet, ds),
            num("CC phase ends at", p.cc_until_soc * 100.0, "% SoC", NumberTag::Computed, "fitted to the 1.5 h standard charge and the 50 mA cut-off"),
            num("CV current time constant", p.cv_tau_h * 60.0, "min", NumberTag::Computed, "fitted to the 1.5 h standard charge and the 50 mA cut-off"),
            num("Dock supply power at CC", b.dock_supply_w(0.5), "W", NumberTag::Computed, &format!("8.4 A × 25.2 V / charger efficiency {:.2} [D]", b.charger_efficiency)),
            num("Charge temperature window", c.charge_temp_c[1], "°C max", NumberTag::Datasheet, ds),
            num("Return to the dock below", b.return_soc * 100.0, "% SoC", NumberTag::Design, "energy policy"),
            num("Cell mass", b.cell_mass_kg(), "kg", NumberTag::Computed, "energy / 230 Wh/kg"),
        ],
        charge_curve: curve,
    }
}

fn bom() -> Vec<BomLineView> {
    BOM.iter()
        .map(|b| BomLineView {
            subsystem: b.subsystem.into(),
            prototype: b.prototype.into(),
            product: b.product.into(),
            key_spec: b.key_spec.into(),
            status: b.status.into(),
            datasheets: b.datasheets.iter().map(|s| s.to_string()).collect(),
        })
        .collect()
}

fn wiring() -> WiringView {
    WiringView {
        nodes: WIRE_NODES
            .iter()
            .map(|n| WiringNodeView { id: n.id.into(), label: n.label.into(), part: n.part.into(), kind: n.kind.into() })
            .collect(),
        links: WIRES
            .iter()
            .map(|w| WiringLinkView {
                from: w.from.into(),
                to: w.to.into(),
                bus: w.bus.into(),
                kind: w.kind.into(),
                note: w.note.into(),
                datasheets: w.datasheets.iter().map(|s| s.to_string()).collect(),
            })
            .collect(),
        rules: WIRING_RULES.iter().map(|s| s.to_string()).collect(),
    }
}

fn datasheets() -> Vec<DatasheetView> {
    INDEX
        .iter()
        .map(|d| DatasheetView {
            id: d.id.into(),
            vendor: d.vendor.into(),
            title: d.title.into(),
            document: d.document.into(),
            file: d.file.map(Into::into),
            sha256: d.sha256.map(Into::into),
            url: d.url.map(Into::into),
            numbers: d
                .numbers
                .iter()
                .map(|n| DatasheetNumberView { quantity: n.quantity.into(), value: n.value.into(), location: n.location.into() })
                .collect(),
        })
        .collect()
}

/// Build state of each designed component, from the paths present under `repo`.
pub fn inventory(repo: &Path) -> Vec<InventoryItem> {
    COMPONENTS
        .iter()
        .map(|c| {
            let present = |ps: &[&str]| -> Vec<String> { ps.iter().filter(|p| repo.join(p).exists()).map(|p| p.to_string()).collect() };
            let product = present(c.product);
            let sim = present(c.sim);
            let state = if !product.is_empty() {
                BuildState::Built
            } else if !sim.is_empty() {
                BuildState::Simulated
            } else {
                BuildState::Planned
            };
            InventoryItem {
                component: c.component.into(),
                device: c.device.into(),
                design_ref: c.design_ref.into(),
                state,
                evidence: product.into_iter().chain(sim).collect(),
            }
        })
        .collect()
}

pub fn export(d: &RobotDesign, route: &links::CameraRoute, mujoco: MujocoReport, safety: SafetyCheckReport, repo: &Path) -> HardwareExport {
    HardwareExport {
        robot_name: ROBOT_NAME.into(),
        geometry: geometry(d),
        limits: limits(d),
        mass: mass(d),
        stability: stability(d),
        checks: export_checks(d, route),
        mujoco,
        safety,
        power: power_view(d),
        battery: battery_view(),
        bom: bom(),
        wiring: wiring(),
        datasheets: datasheets(),
        inventory: inventory(repo),
        open: crate::docs::open_items(d).into_iter().map(|(item, reason)| OpenItem { item, reason }).collect(),
        devices: crate::devices::views(),
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A directory's digest, by the rule the QNX evidence's crates use
/// (tools/web_evidence/sync.py DIGEST_RULE; both implementations are held to
/// tools/web_evidence/dir_digest_vector.json): "dir:" + the sha256 of one
/// "<sha256 of the file>  <path from the repository root>" line, newline-terminated,
/// per git-tracked file under `rel`, sorted by path. It follows content: any
/// tracked file's bytes, a file added to git or removed. None when git
/// tracks nothing there (or `repo` is not a checkout).
pub fn dir_digest(repo: &Path, rel: &str) -> Option<String> {
    let out = std::process::Command::new("git").arg("-C").arg(repo).args(["ls-files", "-z", "--", rel]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let files: Vec<String> = String::from_utf8_lossy(&out.stdout).split('\0').filter(|f| !f.is_empty()).map(String::from).collect();
    let entries = files
        .into_iter()
        .map(|f| std::fs::read(repo.join(&f)).ok().map(|b| (f, sha256_hex(&b))))
        .collect::<Option<Vec<_>>>()?;
    (!entries.is_empty()).then(|| digest_lines(entries))
}

/// The digest of (path, file sha256) entries by `dir_digest`'s rule (sorted here).
pub fn digest_lines(mut entries: Vec<(String, String)>) -> String {
    entries.sort();
    let lines: String = entries.iter().map(|(path, sha)| format!("{sha}  {path}\n")).collect();
    format!("dir:{}", sha256_hex(lines.as_bytes()))
}

/// Files whose content determines the export (repo-relative), for the manifest.
/// The inventory's evidence as manifest inputs: every product or sim path a
/// component cites that exists in `repo`, with a digest: a file by its
/// sha256, a directory by `dir_digest`, which follows the content of every
/// tracked file in it. (Until this rule, a directory was the sha256 of its
/// file names only, so an edit inside a cited crate did not move its digest.)
/// The digests are audit-only (`manifest_findings` does not gate them), so a
/// change inside a cited crate shows in a regenerated export without blocking.
/// Paths that do not exist are absent here and the component is Planned.
pub fn evidence_inputs(repo: &Path) -> Vec<(String, String)> {
    let mut paths: Vec<&str> = COMPONENTS.iter().flat_map(|c| c.product.iter().chain(c.sim.iter()).copied()).collect();
    paths.sort_unstable();
    paths.dedup();
    paths
        .into_iter()
        .filter_map(|p| {
            let full = repo.join(p);
            if full.is_file() {
                std::fs::read(&full).ok().map(|b| (p.to_string(), sha256_hex(&b)))
            } else if full.is_dir() {
                dir_digest(repo, p).map(|d| (p.to_string(), d))
            } else {
                None
            }
        })
        .collect()
}

pub fn input_files(repo: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for dir in ["code/crates/vigil-hw/src", "code/crates/vigil-safety/src"] {
        if let Ok(rd) = std::fs::read_dir(repo.join(dir)) {
            let mut files: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "rs")).collect();
            files.sort();
            v.extend(files.into_iter().map(|p| p.strip_prefix(repo).unwrap_or(&p).to_path_buf()));
        }
    }
    v.push(PathBuf::from("code/crates/vigil-world/src/robot_body.rs"));
    v.push(PathBuf::from("code/crates/vigil-contract/src/assembly.rs"));
    v.push(PathBuf::from(crate::assembly::RADAR_CONFIG));
    v.push(PathBuf::from("hardware/robot/mujoco_checks.json"));
    v.push(PathBuf::from("hardware/robot/safety_checks.json"));
    v
}

/// The export's inputs present in `repo`, path → sha256 (what the manifest records and checks).
pub fn input_digests(repo: &Path) -> std::collections::BTreeMap<String, String> {
    input_files(repo).into_iter().filter_map(|p| std::fs::read(repo.join(&p)).ok().map(|b| (p.display().to_string(), sha256_hex(&b)))).collect()
}

/// What a committed web export's manifest is held to (vigil_robot_files
/// --check --manifest, run by the gate): it was written from a tree with no
/// untracked files, every input still has the digest it was exported with,
/// and every piece of inventory evidence it recorded still exists in `repo`.
/// Evidence digests are recorded for audit only: a change inside a cited
/// crate does not force a hardware export rebuild.
pub fn manifest_findings(man: &serde_json::Value, repo: &Path) -> Vec<String> {
    let mut f = Vec::new();
    match man.get("untrackedFiles").and_then(|v| v.as_u64()) {
        Some(0) => {}
        Some(n) => f.push(format!("untrackedFiles is {n}: the export was written from a tree with untracked files; regenerate it from a clean tree")),
        None => f.push("the manifest records no untrackedFiles count".into()),
    }
    let now = input_digests(repo);
    let recorded = man.get("inputs").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    for (p, h) in &recorded {
        match now.get(p) {
            Some(x) if Some(x.as_str()) == h.as_str() => {}
            Some(_) => f.push(format!("input {p} changed since the export; rerun --web-out")),
            None => f.push(format!("input {p} is missing; rerun --web-out")),
        }
    }
    for p in now.keys().filter(|p| !recorded.contains_key(*p)) {
        f.push(format!("input {p} is not in the export; rerun --web-out"));
    }
    match man.get("evidence").and_then(|v| v.as_object()) {
        Some(ev) => {
            for p in ev.keys().filter(|p| !repo.join(p).exists()) {
                f.push(format!("evidence {p} does not exist in this tree: the inventory cites a path the commit does not have"));
            }
        }
        None => f.push("the manifest records no inventory evidence".into()),
    }
    f
}

/// The files `vigil_robot_files --web-out` writes into web/public/hardware/ (`web_out`): the two
/// exports and the manifest that records them.
pub const WEB_EXPORT_FILES: [&str; 3] = ["robot.json", "assembly.json", "manifest.json"];
/// Where the web export and the CAD builder write, from the repository root.
pub const WEB_HARDWARE_DIR: &str = "web/public/hardware";
pub const CAD_DIR: &str = "web/public/hardware/cad";
/// Where `vigil_robot_files --out` writes (its models, docs and tables).
pub const ROBOT_DIR: &str = "hardware/robot";

/// Every file the hardware generators write that the stray check holds the tree to, by path from
/// the repository root: `out_files`, every name `vigil_robot_files --out` writes (in
/// hardware/robot/; the binary passes its own list, `hardware_files`, at run time);
/// `WEB_EXPORT_FILES` (in web/public/hardware/); and the CAD builder's own record of what it
/// wrote (tools/cad/build_cad.py): its manifest, web/public/hardware/cad/manifest.json, and every
/// path in that manifest's `outputs` (relative to cad/). The web export's own manifest lists only
/// its two outputs; the CAD manifest lists every CAD file.
pub fn written_hardware_files(out_files: &[&str], cad_manifest: &serde_json::Value) -> Result<std::collections::BTreeSet<String>, String> {
    let mut w = std::collections::BTreeSet::new();
    w.extend(out_files.iter().map(|f| format!("{ROBOT_DIR}/{f}")));
    w.extend(WEB_EXPORT_FILES.iter().map(|f| format!("{WEB_HARDWARE_DIR}/{f}")));
    w.insert(format!("{CAD_DIR}/manifest.json"));
    let outputs = cad_manifest.get("outputs").and_then(|o| o.as_object()).ok_or("the CAD manifest has no outputs")?;
    w.extend(outputs.keys().map(|k| format!("{CAD_DIR}/{k}")));
    Ok(w)
}

/// Whether a tracked path must be one a generator writes: anything under web/public/hardware/, and
/// the `.mjcf.xml` files in hardware/robot/. The rest of hardware/robot/ is left out of this
/// direction because other tools write it, which this check does not list: hardware/tools/
/// mjcf_check.py writes MUJOCO_CHECKS.md and mujoco_checks.json, and vigil-world's
/// vigil_safety_check writes SAFETY_CHECKS.md and safety_checks.json. Every file `--out` writes
/// is still held the other way (it must be tracked), wherever it is.
pub fn stray_scope(path: &str) -> bool {
    path.starts_with(&format!("{WEB_HARDWARE_DIR}/")) || (path.starts_with(&format!("{ROBOT_DIR}/")) && path.ends_with(".mjcf.xml") && !path[ROBOT_DIR.len() + 1..].contains('/'))
}

/// The tree against the generators (vigil_robot_files --check --strays, run by the gate): every
/// tracked file in `stray_scope` is one a generator writes (`written`), and every file a generator
/// writes is tracked. A leftover the export no longer writes is a stray, even while a stale
/// manifest still names it in another place; a written file the commit lacks is missing.
pub fn stray_findings(written: &std::collections::BTreeSet<String>, tracked: &[String]) -> Vec<String> {
    let tracked: std::collections::BTreeSet<&str> = tracked.iter().map(|s| s.as_str()).collect();
    let mut f: Vec<String> = tracked
        .iter()
        .filter(|p| stray_scope(p) && !written.contains(**p))
        .map(|p| format!("{p} is tracked but no hardware generator writes it: remove it (git rm), or regenerate it from the code that writes it"))
        .collect();
    f.extend(
        written
            .iter()
            .filter(|p| !tracked.contains(p.as_str()))
            .map(|p| format!("{p} is written by a hardware generator but not tracked: regenerate and commit it")),
    );
    f
}

/// The stray check's own cases, run before it checks a tree (and by its unit test): a clean tree
/// passes; an extra tracked file under web/public/hardware/ and a stray hardware/robot model fail;
/// a written file the tree lacks fails, a CAD output and a `--out` file that is not a model
/// (drive_loop.json) alike; a tracked file outside the scope that no generator here writes is
/// ignored.
pub fn stray_self_test() -> Result<(), String> {
    let cad = serde_json::json!({ "outputs": { "robot.glb": "x", "robot/shell.step": "y" } });
    let written = written_hardware_files(&["vigil_robot.mjcf.xml", "BOM.md", "drive_loop.json"], &cad)?;
    let clean: Vec<String> =
        written.iter().cloned().chain(["hardware/robot/MUJOCO_CHECKS.md".to_string(), "web/public/radar/x.json".to_string()]).collect();
    let cases: [(&str, Vec<String>, usize); 5] = [
        ("a clean tree", clean.clone(), 0),
        ("an extra CAD file", clean.iter().cloned().chain(["web/public/hardware/cad/walker-kit.glb".to_string()]).collect(), 1),
        ("a stray model", clean.iter().cloned().chain(["hardware/robot/aid_drive-10284-30.mjcf.xml".to_string()]).collect(), 1),
        ("a missing output", clean.iter().filter(|p| !p.ends_with("shell.step")).cloned().collect(), 1),
        ("a written table not tracked", clean.iter().filter(|p| !p.ends_with("drive_loop.json")).cloned().collect(), 1),
    ];
    for (name, tracked, want) in cases {
        let got = stray_findings(&written, &tracked);
        if got.len() != want {
            return Err(format!("stray self-test, {name}: {} findings, not {want}: {got:?}", got.len()));
        }
    }
    if written_hardware_files(&[], &serde_json::json!({})).is_ok() {
        return Err("stray self-test: a CAD manifest with no outputs was accepted".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stray check passes a clean tree and fails an extra file, a stray model and a missing one.
    #[test]
    fn the_stray_check_fails_an_extra_and_a_missing_file() {
        stray_self_test().unwrap();
        let written = written_hardware_files(&["vigil_robot.mjcf.xml", "dock.mjcf.xml"], &serde_json::json!({ "outputs": { "pendant.glb": "z" } })).unwrap();
        assert!(written.contains("hardware/robot/dock.mjcf.xml") && written.contains("web/public/hardware/cad/pendant.glb") && written.contains("web/public/hardware/manifest.json"));
        // A file --out writes that git does not track fails by name, though it is not a model and
        // a tracked file beside it outside the scope would be ignored.
        let written = written_hardware_files(&["vigil_robot.mjcf.xml", "drive_loop.json"], &serde_json::json!({ "outputs": {} })).unwrap();
        let tracked: Vec<String> = written.iter().filter(|p| !p.ends_with("drive_loop.json")).cloned().chain(["hardware/robot/SAFETY_CHECKS.md".to_string()]).collect();
        assert_eq!(
            stray_findings(&written, &tracked),
            ["hardware/robot/drive_loop.json is written by a hardware generator but not tracked: regenerate and commit it"]
        );
        assert!(stray_scope("web/public/hardware/cad/walker-kit/bar.step") && stray_scope("hardware/robot/aid_drive-10284w-30.mjcf.xml"));
        assert!(!stray_scope("hardware/robot/BOM.md") && !stray_scope("hardware/robot/old/x.mjcf.xml") && !stray_scope("web/public/radar/ceiling_radar.json"));
    }

    /// The manifest check fails on a missing evidence path and on untracked
    /// files, and does not gate an evidence digest that changed.
    #[test]
    fn manifest_check_fails_on_a_missing_path() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let evidence: serde_json::Map<String, serde_json::Value> = evidence_inputs(&repo).into_iter().map(|(p, h)| (p, serde_json::Value::String(h))).collect();
        let inputs: serde_json::Map<String, serde_json::Value> = input_digests(&repo).into_iter().map(|(p, h)| (p, serde_json::Value::String(h))).collect();
        let good = serde_json::json!({ "untrackedFiles": 0, "inputs": inputs, "evidence": evidence });
        assert_eq!(manifest_findings(&good, &repo), Vec::<String>::new());

        let mut missing = good.clone();
        missing["evidence"]["code/crates/vigil-hw/src/asm_does_not_exist.rs"] = "0".repeat(64).into();
        let f = manifest_findings(&missing, &repo);
        assert!(f.len() == 1 && f[0].contains("asm_does_not_exist.rs"), "{f:?}");

        let mut untracked = good.clone();
        untracked["untrackedFiles"] = 2.into();
        assert!(manifest_findings(&untracked, &repo).iter().any(|x| x.contains("untrackedFiles is 2")));

        let mut stale = good.clone();
        let first = stale["evidence"].as_object().unwrap().keys().next().unwrap().clone();
        stale["evidence"][first] = "0".repeat(64).into();
        assert_eq!(manifest_findings(&stale, &repo), Vec::<String>::new(), "evidence digests are audit only");

        let mut no_input = good.clone();
        no_input["inputs"]["code/crates/vigil-hw/src/gone.rs"] = "0".repeat(64).into();
        assert!(manifest_findings(&no_input, &repo).iter().any(|x| x.contains("gone.rs is missing")));
    }

    /// Inventory evidence is hashed from the tree it is exported from: a
    /// cited file by its content, a directory by its file list, and a path
    /// the tree does not have is not evidence.
    #[test]
    fn evidence_is_hashed_from_the_tree() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let ev = evidence_inputs(&repo);
        let bat = ev.iter().find(|e| e.0 == "code/crates/vigil-hw/src/battery.rs").expect("battery.rs is cited evidence");
        assert_eq!(bat.1, sha256_hex(&std::fs::read(repo.join(&bat.0)).unwrap()));
        assert!(ev.iter().all(|e| repo.join(&e.0).exists()), "only present paths are evidence");
        assert!(ev.iter().any(|e| e.1.starts_with("dir:")), "directories are hashed by dir_digest");
        let dir = ev.iter().find(|e| e.1.starts_with("dir:")).unwrap();
        assert_eq!(Some(dir.1.clone()), dir_digest(&repo, &dir.0), "{} is hashed by dir_digest", dir.0);
        // Every inventory item's evidence is a subset of what the manifest records.
        let recorded: Vec<&str> = ev.iter().map(|e| e.0.as_str()).collect();
        for item in inventory(&repo) {
            for p in &item.evidence {
                assert!(recorded.contains(&p.as_str()), "{p} is evidence but not a manifest input");
            }
        }
    }

    /// The rule's one shared vector, which tools/web_evidence/test_sync.py holds
    /// sync.py's implementation to as well.
    #[test]
    fn the_digest_rule_is_the_shared_vector() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/web_evidence/dir_digest_vector.json");
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let entries = v["files"].as_object().unwrap().iter().map(|(p, c)| (p.clone(), sha256_hex(c.as_str().unwrap().as_bytes()))).collect();
        assert_eq!(digest_lines(entries), v["digest"].as_str().unwrap());
    }

    // dir_digest in a git repository of the test's own: tests/dir_digest.rs.

    #[test]
    fn design_checks_pass() {
        for c in export_checks(&RobotDesign::DEFAULT, &crate::assembly::robot_camera_route(&RobotDesign::DEFAULT)) {
            assert!(c.pass, "{}: {:?} {}", c.name, c.value, c.rule);
        }
    }

    #[test]
    fn geometry_matches_design() {
        let g = geometry(&RobotDesign::DEFAULT);
        assert_eq!(g.casters.len(), 4);
        assert!((g.overall_height_m[1] - 1.22).abs() < 1e-9);
    }
}
