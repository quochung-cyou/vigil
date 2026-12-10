//! The hardware as a 3D assembly, for the website and the CAD pipeline.
//!
//! The robot's parts and bodies are HARDWARE's layout (`asm.rs` over
//! `layout.rs`, the one source of envelopes, positions, cut-outs, supply,
//! mass and material). This module adds the harness and the sensors: every
//! row of the rated wiring list (`docs::WIRES`) as a cable routed by one
//! harness rule [D], with its conductors and gauge [D], its rate from the
//! wiring list and its current from the power budget (`power.rs`); and every
//! sensor's field of view. The findings published with it are the layout's
//! clearance checks and the camera run's (`links.rs`), as they are.
//!
//! The room node and the pendant are drawn here until their device records
//! move into vigil-hw (hardware-8).

use crate::battery::BATTERY;
use crate::datasheets::find;
use crate::design::RobotDesign;
use crate::docs::{WIRES, WIRE_NODES};
use crate::{asm, harness, layout, links};
use crate::power::{DCDC_EFFICIENCY, LINES};
use std::f64::consts::PI;
use vigil_contract::*;

pub const SCHEMA: &str = "vigil-assembly/1";

/// Neck extension the published head poses assume: half the stroke [D].
pub fn display_neck(d: &RobotDesign) -> f64 {
    d.neck_max / 2.0
}

// ----- dimension and feature helpers ---------------------------------------

/// A dimension read from the datasheet index: `quantity` must be one of the
/// entry's `numbers` (checked by `every_datasheet_dimension_is_indexed`).
fn ds(label: &str, mm: f64, id: &str, quantity: &str) -> AsmDim {
    let location = find(id)
        .and_then(|e| e.numbers.iter().find(|n| n.quantity == quantity))
        .map(|n| n.location)
        .unwrap_or("NOT INDEXED");
    AsmDim { quantity: label.into(), value_mm: mm, tag: NumberTag::Datasheet, source: format!("{id}: {quantity} ({location})") }
}

fn design(label: &str, mm: f64, rule: &str) -> AsmDim {
    AsmDim { quantity: label.into(), value_mm: mm, tag: NumberTag::Design, source: rule.into() }
}

fn alloc(label: &str, mm: f64, note: &str) -> AsmDim {
    AsmDim { quantity: label.into(), value_mm: mm, tag: NumberTag::Allocation, source: note.into() }
}

fn rank(t: NumberTag) -> u8 {
    match t {
        NumberTag::Datasheet => 0,
        NumberTag::MeasuredSim => 1,
        NumberTag::Computed => 2,
        NumberTag::Design => 3,
        NumberTag::Allocation => 4,
    }
}

fn weakest(dims: &[AsmDim]) -> NumberTag {
    dims.iter().map(|d| d.tag).max_by_key(|t| rank(*t)).unwrap_or(NumberTag::Allocation)
}

/// Feature with position and size in millimetres (part frame, origin at the envelope centre).
fn feat(kind: FeatureKind, id: &str, pos_mm: [f64; 3], size_mm: [f64; 3], tag: NumberTag, source: &str) -> AsmFeature {
    AsmFeature { kind, id: id.into(), pos_m: pos_mm.map(|v| v / 1000.0), size_m: size_mm.map(|v| v / 1000.0), shape: None, depth_m: None, tag, source: source.into(), rpy_rad: None, label: None, form: None, mate: None }
}

/// The LAUNCHXL-CC1312R1's board centre in TI's board coordinates (SWRR160 rev D, mm): the centre
/// of its 58.50 × 119.80 mm edge (ti-launchxl-cc1312r1 "board edge").
const LAUNCHPAD_CENTRE_MM: [f64; 2] = [229.3017, 235.9];

/// A top-side package of the receiver's LaunchPad, from TI's board coordinates (mm) to the
/// receiver part's frame (room.rs: the board centre at the part centre, its top side on the
/// envelope's front face +x with the components behind it): board x along +y, board y along
/// +z (the antenna end, low board y, down). Returns the package centre `height_mm` tall, in mm.
fn launchpad_top(board_mm: [f64; 2], height_mm: f64) -> [f64; 3] {
    let front_mm = crate::room::LAUNCHPAD_DEPTH_M * 1000.0 / 2.0;
    [front_mm + height_mm / 2.0, board_mm[0] - LAUNCHPAD_CENTRE_MM[0], board_mm[1] - LAUNCHPAD_CENTRE_MM[1]]
}

/// The turn (rpy, R = Rz·Ry·Rx) of a top-side package TI's placement rotates by `deg`
/// (counter-clockwise seen from the top): its z out of the board (+x), its x along board x
/// turned by `deg`. Rz(π/2)·Ry(−deg)·Rx(π/2) is that frame for every angle.
fn launchpad_turn(deg: f64) -> [f64; 3] {
    [PI / 2.0, -deg.to_radians(), PI / 2.0]
}

fn connector(id: &str, pos_mm: [f64; 3], source: &str) -> AsmFeature {
    feat(FeatureKind::Connector, id, pos_mm, [6.0, 6.0, 4.0], NumberTag::Design, source)
}

/// Whether a cable can end on a feature: a connector or a header, or a feature built as one.
pub fn mates(f: &AsmFeature) -> bool {
    matches!(f.kind, FeatureKind::Connector | FeatureKind::Header)
        || matches!(
            f.form,
            Some(FeatureForm::UsbC | FeatureForm::MicroHdmi | FeatureForm::MicroUsb | FeatureForm::UsbStack | FeatureForm::Rj45 | FeatureForm::DcJack | FeatureForm::PinHeader | FeatureForm::FpcConnector)
        )
}

/// The side a cable leaves a connector feature by, on a part of envelope `size_m`: a unit
/// vector along a part axis in the part frame (AsmFeature.mate). By the feature's form where
/// its record gives one:
/// - a pin header's housings plug on from above;
/// - a flat-flex connector's cable inserts across the connector's short side and folds up off
///   the board within millimetres (an FPC bends at a few times its thickness); the router keeps
///   a board's whole envelope solid, so the cable starts at the envelope's top, above the
///   connector [D];
/// - a jack opens out of the board edge it sits on: the x/y edge its outer side is nearest.
///
/// Otherwise the face the feature sits nearest to, relative to the part's size.
pub fn mate(size_m: [f64; 3], f: &AsmFeature) -> [f64; 3] {
    let along = |k: usize, sign: f64| {
        let mut v = [0.0; 3];
        v[k] = sign;
        v
    };
    if f.kind == FeatureKind::Header || matches!(f.form, Some(FeatureForm::PinHeader | FeatureForm::FpcConnector)) {
        return along(2, 1.0);
    }
    if matches!(f.form, Some(FeatureForm::UsbC | FeatureForm::MicroHdmi | FeatureForm::MicroUsb | FeatureForm::UsbStack | FeatureForm::Rj45 | FeatureForm::DcJack)) {
        let gap = |k: usize, sign: f64| size_m[k] / 2.0 - sign * f.pos_m[k] - f.size_m[k] / 2.0;
        let (k, sign) = [(0, 1.0), (0, -1.0), (1, 1.0), (1, -1.0)].into_iter().min_by(|a, b| gap(a.0, a.1).total_cmp(&gap(b.0, b.1))).expect("a board has four edges");
        return along(k, sign);
    }
    let mut best = (2usize, 1.0f64, f64::NEG_INFINITY);
    for k in 0..3 {
        let s = size_m[k] / 2.0;
        if s <= 0.0 {
            continue;
        }
        let q = f.pos_m[k].abs() / s;
        if q > best.2 + 1e-9 {
            best = (k, if f.pos_m[k] >= 0.0 { 1.0 } else { -1.0 }, q);
        }
    }
    along(best.0, best.1)
}

/// Each feature's `mate` on a part of envelope `size_m`: set on every feature a cable can end
/// on ([`mates`]), None on the rest.
pub fn set_mates(size_m: [f64; 3], features: &mut [AsmFeature]) {
    for f in features.iter_mut() {
        let m = mates(f).then(|| mate(size_m, f));
        f.mate = m;
    }
}

/// Supply and material by kind of part, until layout.rs owns them per part:
/// the shells, the bumper and the enclosures are printed [D: prototype
/// process; the product shell is moulded PC/ABS], the decks laser-cut, the
/// radar lens machined; everything else is bought, modelled from its indexed
/// drawing or held at a budget envelope until that drawing is indexed.
fn supply_for(model: PartModel, size_m: [f64; 3], datasheet: Option<&str>) -> (PartSupply, Option<String>) {
    let print = |m: &str| (PartSupply::Made { process: MakeProcess::Print { material: m.into() } }, Some(m.to_string()));
    match model {
        PartModel::Shell | PartModel::Dome | PartModel::Head | PartModel::Enclosure => print("ASA"),
        PartModel::BumperBand => print("TPU 95A"),
        PartModel::Plate => (
            PartSupply::Made { process: MakeProcess::LaserCut { material: "5052-H32 aluminium".into(), thickness_m: size_m[2] } },
            Some("5052-H32 aluminium".into()),
        ),
        PartModel::Ballast => (
            PartSupply::Made { process: MakeProcess::LaserCut { material: "S235 steel".into(), thickness_m: size_m[2] } },
            Some("S235 steel".into()),
        ),
        PartModel::Lens => (PartSupply::Made { process: MakeProcess::Cnc { material: "HDPE".into() } }, Some("HDPE".into())),
        _ => (
            PartSupply::Bought {
                drawing: match datasheet {
                    Some(id) => format!("{id}: dimensions as cited per number; envelope for the rest"),
                    None => "budget envelope: no drawing indexed".into(),
                },
            },
            None,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn part(
    id: &str,
    label: &str,
    node: Option<&str>,
    model: PartModel,
    body: &str,
    pos_m: [f64; 3],
    rpy_rad: [f64; 3],
    shape: AsmShape,
    size_m: [f64; 3],
    mut features: Vec<AsmFeature>,
    dims: Vec<AsmDim>,
    datasheet: Option<&str>,
) -> AsmPart {
    set_mates(size_m, &mut features);
    let (supply, material) = supply_for(model, size_m, datasheet);
    AsmPart {
        supply,
        material,
        mass_kg: None,
        id: id.into(),
        label: label.into(),
        node: node.map(Into::into),
        model,
        body: body.into(),
        pos_m,
        rpy_rad,
        shape,
        size_m,
        sweep_deg: None,
        joints: vec![],
        features,
        tag: weakest(&dims),
        dims,
        datasheet: datasheet.map(Into::into),
    }
}

// ----- the robot ------------------------------------------------------------
//
// Parts and bodies are HARDWARE's layout (asm.rs over layout.rs, the one
// source of envelopes, positions and cut-outs). This module adds what the
// harness and the sensors need: where each wire's cable leaves its part, how
// it is routed, and every sensor's field of view.

fn body_origin(bodies: &[AsmBody], body: &str) -> [f64; 3] {
    bodies.iter().find(|b| b.id == body).map(|b| b.origin_m).unwrap_or([0.0; 3])
}

pub fn rotate(rpy: [f64; 3], p: [f64; 3]) -> [f64; 3] {
    let (sr, cr) = rpy[0].sin_cos();
    let (sp, cp) = rpy[1].sin_cos();
    let (sy, cy) = rpy[2].sin_cos();
    // R = Rz(yaw) · Ry(pitch) · Rx(roll)
    let x = [p[0], cr * p[1] - sr * p[2], sr * p[1] + cr * p[2]];
    let y = [cp * x[0] + sp * x[2], x[1], -sp * x[0] + cp * x[2]];
    [cy * y[0] - sy * y[1], sy * y[0] + cy * y[1], y[2]]
}

pub fn feature_world(bodies: &[AsmBody], p: &AsmPart, f: &AsmFeature) -> [f64; 3] {
    let o = body_origin(bodies, &p.body);
    let r = rotate(p.rpy_rad, f.pos_m);
    [o[0] + p.pos_m[0] + r[0], o[1] + p.pos_m[1] + r[1], o[2] + p.pos_m[2] + r[2]]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn norm(a: [f64; 3]) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

// ----- harness --------------------------------------------------------------

/// Conductors, gauge and colour of each bus [D: harness convention]. Rates
/// are not here: they are the wiring list's (docs::WIRES, rated per row).
struct Bus {
    conductors: u32,
    gauge: Option<u32>,
    colour: &'static str,
}

fn bus(b: &str, kind: &str) -> Bus {
    let has = |s: &str| b.contains(s);
    let (conductors, gauge, colour) = if kind == "power" {
        if has("pack") || has("charge") || has("motor") {
            (2, Some(16), "#e0403a")
        } else if has("brake") {
            (2, Some(20), "#ff7a5c")
        } else if has("LED") {
            (2, Some(22), "#ff9b7a")
        } else {
            (2, Some(18), "#ff6f61")
        }
    } else if has("GMSL2") {
        (2, None, "#e8e2d0") // 50 Ω coax: centre and shield
    } else if has("CSI-2") {
        (15, None, "#cfd6e0") // 15-way FPC
    } else if has("USB 3") {
        (9, Some(28), "#3d8bff") // USB 3: 2 SuperSpeed pairs, D±, power, drain [D 28 AWG]
    } else if has("USB 2") {
        (4, Some(28), "#6fb4ff") // USB 2 [D 28 AWG]
    } else if has("SPI0") {
        (6, Some(28), "#9b6dff")
    } else if has("SPI1") {
        (7, Some(28), "#ffb35c")
    } else if has("UART2") {
        (3, Some(26), "#ffd84d")
    } else if has("UART") {
        (4, Some(26), "#3fbf7f")
    } else if has("I2C") {
        (4, Some(28), "#2fd0d0")
    } else if has("CAN") {
        (4, Some(24), "#ffb020")
    } else if has("STO") {
        (4, Some(24), "#ff8a3d")
    } else if has("eQEP") {
        (8, Some(26), "#ffd84d")
    } else if has("ADC") {
        (8, Some(26), "#ffd84d")
    } else {
        (2, Some(26), "#aab4c3") // GIO, GPIO: level lines
    };
    Bus { conductors, gauge, colour }
}

/// Signalling rate of a wire (bit/s; per-lane rates times the lanes) and where it comes from.
fn rate_of(w: &crate::docs::Wire) -> Option<(f64, NumberTag, String)> {
    let r = w.rate.as_ref()?;
    let lanes = if r.unit.contains("per lane") { links::CAMERA_LANES } else { 1.0 };
    let limits: Vec<String> = r.limits.iter().map(|l| format!("{} ≤ {} ({})", l.node, l.max, l.source)).collect();
    Some((r.value * lanes, NumberTag::Design, format!("{} [{}]; rated: {}", r.source, r.unit, limits.join("; "))))
}

/// The parts a wiring-list node is drawn as: each board where layout.rs puts
/// it (a pack's BMS on its pack, the drive drivers L and R, the neck's own
/// EPOS4 for the neck actuator), the head's sensors in the head; the dock's
/// cable still ends at the skirt's rear, just below the charging contacts'
/// boss (vigil-hw `charge`): ending it at the boss leaves the deck grommet at
/// (−0.076, −0.034) unused, so the grommet table is re-solved first (docs `OPEN`).
fn end_parts(node: &str) -> Vec<&'static str> {
    match node {
        "battery" => vec!["battery_a", "battery_b"],
        "bms" => vec!["bms_a", "bms_b"],
        "drivers" => vec!["epos4_l", "epos4_r"],
        "main" => vec!["pi5"],
        "safety" => vec!["tms570"],
        "relay" => vec!["relay"],
        "des" => vec!["des"],
        "dcdc5" => vec!["dcdc5"],
        "dcdc12" => vec!["dcdc12"],
        "dcdc24" => vec!["dcdc24"],
        "camera" | "ser" | "radar" | "mics" | "headir" => vec!["head"],
        "brakes" => vec!["brake_l", "brake_r"],
        "encoders" => vec!["motor_l", "motor_r"],
        "motors" => vec!["motor_l", "motor_r"],
        "lift" => vec!["lift_drive"],
        "brake_driver" => vec!["brake_driver"],
        "cliff" => vec!["cliff_1", "cliff_2", "cliff_3", "cliff_4"],
        "bumper" => vec!["bumper"; 4],
        "estop" => vec!["estop"],
        "lidar" => vec!["lidar"],
        "depth" => vec!["d435"],
        "ring" => vec!["ring"],
        "neck" => vec!["epos4_neck"],
        "clutch" => vec!["neck_1"],
        "dock" => vec!["skirt"],
        _ => vec![],
    }
}

fn world_of(bodies: &[AsmBody], w: &AsmWaypoint) -> [f64; 3] {
    let o = body_origin(bodies, &w.body);
    [o[0] + w.pos_m[0], o[1] + w.pos_m[1], o[2] + w.pos_m[2]]
}

pub fn route_length(bodies: &[AsmBody], r: &[AsmWaypoint]) -> f64 {
    r.windows(2).map(|w| norm(sub(world_of(bodies, &w[1]), world_of(bodies, &w[0])))).sum()
}

/// Brake coil voltage (mayr-roba-stop-m: coil voltage option 24 VDC).
const BRAKE_COIL_V: f64 = 24.0;

/// The G9SE's supply power at most (omron-g9se: supply "24 VDC ..., 4 W max", p.9; tested against the index).
const G9SE_SUPPLY_MAX_W: f64 = 4.0;

/// Awake power through the 5 V feed into the main computer: the loads it
/// powers over USB, CSI, the header and the camera link (power budget).
fn five_volt_loads_w() -> f64 {
    LINES
        .iter()
        .filter(|l| ["Main computer", "LiDAR", "Depth camera", "Head radar", "Head camera", "Mic array"].iter().any(|k| l.load.starts_with(k)))
        .map(|l| l.awake_w)
        .sum()
}

// ----- cable sections, plugs and connectors ------------------------------------

/// Times XF-178 outer diameter (times-xf178: size "OD 3.05 mm, minimum bend radius 16.9 mm", p.1).
pub const XF178_OD_M: f64 = 0.00305;
/// Flat camera cable [D]: 15 contacts at 1 mm pitch, 16 mm wide, 0.2 mm thick, and its static bend radius.
pub const FPC_WIDTH_M: f64 = 0.016;
pub const FPC_THICKNESS_M: f64 = 0.0002;
pub const FPC_MIN_BEND_M: f64 = 0.003;
/// Strip, crimp and strain relief at each end of a cut cable [D].
pub const TERMINATION_M: f64 = 0.02;

fn round_m(v: f64) -> f64 {
    (v * 1e5).round() / 1e5
}

/// What a cable through the neck needs beyond its taut run at full extension: the
/// rolling loop's travel (half the stroke) and its half turn, as links.rs counts the coax.
pub fn loop_allowance_m(d: &RobotDesign) -> f64 {
    d.neck_max / 2.0 + PI * links::LOOP_RADIUS_M
}

struct Section {
    section: CableSection,
    source: String,
    min_bend_m: f64,
    bend_source: String,
}

fn section_of(bus_name: &str, b: &Bus) -> Section {
    if bus_name.contains("GMSL2") {
        Section {
            section: CableSection::Round { diameter_m: XF178_OD_M },
            source: "times-xf178: OD 3.05 mm (p.1)".into(),
            min_bend_m: links::XF178_MIN_BEND_M,
            bend_source: "times-xf178: minimum bend radius 16.9 mm (p.1)".into(),
        }
    } else if bus_name.contains("CSI-2") {
        Section {
            section: CableSection::Flat { width_m: FPC_WIDTH_M, thickness_m: FPC_THICKNESS_M },
            source: "[D] 15-way flat flexible cable at 1 mm pitch: 16 × 0.2 mm".into(),
            min_bend_m: FPC_MIN_BEND_M,
            bend_source: "[D] flat cable, static bend".into(),
        }
    } else {
        let g = b.gauge.expect("a round cable has a gauge");
        let wall = if g <= 22 { harness::INSULATION_POWER_M } else { harness::INSULATION_THIN_M };
        if b.conductors <= 2 {
            let wire = harness::wire_od_m(g);
            return Section {
                section: CableSection::Round { diameter_m: round_m(harness::pair_od_m(g)) },
                source: format!(
                    "twisted pair of {g} AWG wires [D]: Ø{:.3} mm copper (the gauge's definition, ASTM B258) + {:.2} mm insulation [D] = Ø{:.2} mm each",
                    harness::awg_diameter_m(g) * 1000.0,
                    wall * 1000.0,
                    wire * 1000.0
                ),
                min_bend_m: round_m(harness::MIN_BEND_PER_WIRE_OD * wire),
                bend_source: format!("[D] {} × a wire's diameter", harness::MIN_BEND_PER_WIRE_OD),
            };
        }
        let od = harness::cable_od_m(b.conductors, g);
        Section {
            section: CableSection::Round { diameter_m: round_m(od) },
            source: format!(
                "{} × {g} AWG: Ø{:.3} mm copper (the gauge's definition, ASTM B258) + {:.2} mm insulation [D], packed, + {:.1} mm jacket [D]",
                b.conductors,
                harness::awg_diameter_m(g) * 1000.0,
                wall * 1000.0,
                harness::JACKET_M * 1000.0
            ),
            min_bend_m: round_m(harness::MIN_BEND_PER_OD * od),
            bend_source: format!("[D] {} × the outer diameter", harness::MIN_BEND_PER_OD),
        }
    }
}

/// The connector feature a wire lands on, where the part's record has one
/// (the Pi 5's USB 3.0 stack is boards::pi5's usb1 [D]; the LaunchPad header per signal is [D]).
fn connector_for(part: &str, bus_name: &str, kind: &str) -> Option<&'static str> {
    let has = |s: &str| bus_name.contains(s);
    match part {
        "pi5" => Some(if kind == "power" {
            "usbc"
        } else if has("USB 3") {
            "usb1"
        } else if has("USB 2") {
            "usb0"
        } else if has("CSI-2") {
            "csi0"
        } else {
            "gpio"
        }),
        "tms570" => Some(if has("UART2") || has("ADC") { "J9" } else { "J10" }),
        "epos4_l" | "epos4_r" | "epos4_neck" if has("CAN") => Some("can"),
        "epos4_l" | "epos4_r" | "epos4_neck" if has("STO") => Some("sto"),
        "relay" => Some(if has("NC") || kind == "power" { "inputs" } else { "outputs" }),
        _ => None,
    }
}

/// What terminates a cable at a part [D: envelopes until each mating plug's drawing is indexed].
fn plug_for(bus_name: &str, kind: &str, b: &Bus, part: &str, feature: Option<&str>) -> AsmPlug {
    let mk = |what: &str, l: f64, w: f64, h: f64, after: bool, src: &str| AsmPlug {
        kind: what.into(),
        size_m: [l / 1000.0, w / 1000.0, h / 1000.0],
        after_routing: after,
        tag: NumberTag::Allocation,
        source: src.into(),
    };
    let n = b.conductors as f64;
    if bus_name.contains("CSI-2") {
        return mk("flat cable end (stiffened)", 10.0, FPC_WIDTH_M * 1000.0, 0.3, false, "envelope [D]: the cable's own stiffened contact end");
    }
    if bus_name.contains("GMSL2") {
        return mk("coax plug (pre-terminated)", 20.0, 9.0, 9.0, false, "envelope [D]: FAKRA-size coax plug on a pre-terminated cable");
    }
    match feature {
        Some("usbc") => mk("USB-C plug", 21.0, 12.4, 6.5, false, "envelope [D]: moulded USB-C plug"),
        Some("usb0" | "usb1") => mk("USB-A plug", 30.0, 16.0, 8.0, false, "envelope [D]: moulded USB-A plug"),
        Some("inputs" | "outputs") => mk("wire-end ferrules", 10.0, n * 2.0 + 1.0, 2.0, true, "envelope [D]: ferrules into the relay's terminal row"),
        _ if part == "d435" => mk("USB-C plug", 21.0, 12.4, 6.5, false, "envelope [D]: moulded USB-C plug into the D435's USB-C receptacle"),
        _ if kind == "power" => mk("2-way power crimp housing", 15.0, 2.0 * 4.2 + 2.0, 9.6, true, "envelope [D]: 4.2 mm-pitch crimp housing, contacts crimped after routing"),
        _ => {
            let rows = if n > 6.0 { 2.0 } else { 1.0 };
            let pitch = if feature.is_some_and(|f| f == "gpio" || f.starts_with('J')) { 2.54 } else { 2.0 };
            mk(
                &format!("{}-way crimp housing", b.conductors),
                12.0,
                (n / rows).ceil() * pitch + 2.0,
                rows * pitch + 1.0,
                true,
                &format!("envelope [D]: {pitch} mm-pitch crimp housing, contacts crimped after routing"),
            )
        }
    }
}

fn harness_end(w_bus: &str, kind: &str, b: &Bus, part: &str) -> harness::EndIn {
    let f = connector_for(part, w_bus, kind);
    harness::EndIn { part: part.into(), feature: f.map(Into::into), plug: plug_for(w_bus, kind, b, part, f) }
}

// ----- what a line without a rate is -------------------------------------------

/// A number of the datasheet index (value, location); a quantity it does not have is a bug.
fn ix(id: &str, quantity: &str) -> (&'static str, &'static str) {
    let e = find(id).unwrap_or_else(|| panic!("datasheet {id} not indexed"));
    let n = e.numbers.iter().find(|n| n.quantity == quantity).unwrap_or_else(|| panic!("{id} has no number '{quantity}'"));
    (n.value, n.location)
}

fn cite(parts: &[(&str, &str)]) -> String {
    parts.iter().map(|(id, q)| format!("{id}: {q} ({})", ix(id, q).1)).collect::<Vec<_>>().join("; ")
}

fn signal(summary: &str, detail: String, source: String) -> AsmSignal {
    AsmSignal { summary: summary.into(), detail, tag: NumberTag::Datasheet, source }
}

/// The pack's range (the cells' cut-off to full charge, in series).
fn pack_range() -> (f64, f64) {
    let s = BATTERY.series as f64;
    (BATTERY.cell.cutoff_v * s, BATTERY.cell.charge_v * s)
}

/// Supply rail of a converter node [D: each converter's set output], with where its rating comes from.
fn rail_v(node: &str) -> Option<(f64, &'static str)> {
    match node {
        "dcdc5" => Some((5.0, "ti-tpsm63610")),
        "dcdc12" => Some((12.0, "recom-rpmb12")),
        "dcdc24" => Some((24.0, "adi-ltm8056")),
        _ => None,
    }
}

/// What a line is when a signalling rate does not apply: discrete safety lines, logic
/// lines, the bumper's analog edges, supplies and the speaker line, from their datasheets.
/// None for a data link (it has a rate).
pub fn signal_of(d: Option<&RobotDesign>, w: &crate::docs::Wire) -> Option<AsmSignal> {
    if w.rate.is_some() {
        return None;
    }
    let b = w.bus;
    let has = |s: &str| b.contains(s);
    let vccio = ix("ti-tms570lc4357", "I/O supply").0;
    let sto = |how: &str| {
        let (reaction, _) = ix("maxon-sto-card", "reaction time");
        signal(
            &format!("24 V STO, 2 ch, {reaction}"),
            format!("two-channel safe torque off {how}; STO inputs {}; drive reaction {reaction}", ix("maxon-sto-card", "STO inputs").0),
            cite(&[("maxon-sto-card", "STO inputs"), ("maxon-sto-card", "reaction time")]),
        )
    };
    if w.kind == "power" {
        let (lo, hi) = pack_range();
        let pack = || {
            signal(
                &format!("{lo:.1}-{hi:.1} V pack"),
                format!(
                    "{}S pack, {lo:.1}-{hi:.1} V ({:.1} V nominal); cells {:.2}-{:.2} V",
                    BATTERY.series,
                    BATTERY.cell.nominal_v * BATTERY.series as f64,
                    BATTERY.cell.cutoff_v,
                    BATTERY.cell.charge_v
                ),
                cite(&[("molicel-p42a", "voltage")]),
            )
        };
        return Some(match (w.from, w.to) {
            ("battery", _) | ("bms", _) => pack(),
            ("dock", _) => signal(
                &format!("CC-CV {:.1} A per pack", BATTERY.cell.std_charge_a),
                format!("each pack charged CC-CV at {:.1} A through its BQ25756 (charger input {})", BATTERY.cell.std_charge_a, ix("ti-bq25756", "input / battery").0),
                cite(&[("molicel-p42a", "standard charge"), ("ti-bq25756", "input / battery")]),
            ),
            ("drivers", "motors") | ("neck", "lift") => signal(
                &format!("EC windings, {}", ix("maxon-epos4-6020-sto", "current").0),
                format!("three EC motor windings on the EPOS4's {} at the drive's current ({})", ix("maxon-epos4-6020-sto", "motor connector").0, ix("maxon-epos4-6020-sto", "current").0),
                cite(&[("maxon-epos4-6020-sto", "motor connector"), ("maxon-epos4-6020-sto", "current")]),
            ),
            ("brake_driver", "brakes") => {
                let d = d.expect("the brake line is the robot's");
                signal(
                    &format!("24 V coils, held at {:.0} V", BRAKE_COIL_V * d.brake_hold_ratio),
                    format!(
                        "brake coils released at {} ({}), then held at {:.0} V: {} (hold ratio [D])",
                        ix("mayr-roba-stop-m", "coil voltage option").0,
                        ix("mayr-roba-stop-m", "electrical power, size 2").0,
                        BRAKE_COIL_V * d.brake_hold_ratio,
                        ix("mayr-roba-stop-m", "holding voltage").0
                    ),
                    cite(&[("mayr-roba-stop-m", "coil voltage option"), ("mayr-roba-stop-m", "electrical power, size 2"), ("mayr-roba-stop-m", "holding voltage")]),
                )
            }
            ("dcdc24", "relay") => signal(
                "24 V, 4 W max",
                format!("the relay's supply: {}", ix("omron-g9se", "supply").0),
                cite(&[("omron-g9se", "supply")]),
            ),
            ("power", _) | ("dcdc5", "main") => signal("5 V / 5 A", format!("the Pi 5's input: {}", ix("rpi5-brief", "power input").0), cite(&[("rpi5-brief", "power input")])),
            (from, _) if rail_v(from).is_some() => {
                let (v, sheet) = rail_v(from).unwrap();
                signal(&format!("{v:.0} V rail"), format!("{v:.0} V from {from} ({})", ix(sheet, "input / output").0), cite(&[(sheet, "input / output")]))
            }
            ("main", "radar") => signal("5 V supply", "5 V to the radar end, regulated there to 3.3 V and 1.8 V".into(), "vigil-hw room: ROOM_WIRES (TLV757P at the radar end)".into()),
            ("mics", "speaker") => signal(
                "8 Ω speaker line, 3 W",
                format!("the speaker: {}", ix("pui-as04008pr", "rating").0),
                cite(&[("pui-as04008pr", "rating")]),
            ),
            _ => panic!("power line {} → {} ({b}) has no description", w.from, w.to),
        });
    }
    Some(if has("STO via") {
        sto("through the relay's off-delayed contacts")
    } else if has("STO") {
        sto("from the safety controller, in series with the relay's contacts")
    } else if has("NC") {
        signal(
            "2 NC, 24 V circuits",
            format!("two normally closed e-stop contacts in the relay's input circuits, which it powers: {}", ix("omron-g9se", "supply").0),
            cite(&[("omron-g9se", "supply")]),
        )
    } else if has("ADC") {
        signal(
            "12-bit ADC, 0.6 µs",
            format!(
                "each safety edge read as a resistance on the TMS570's MibADC ({}); edges {}",
                ix("ti-tms570lc4357", "ADC").0,
                ix("mayser-sk-eks", "terminating resistor").0
            ),
            cite(&[("ti-tms570lc4357", "ADC"), ("mayser-sk-eks", "terminating resistor")]),
        )
    } else if has("Hall sensors") {
        signal(
            "3 Hall inputs, 5 V supply",
            format!("the motor's three Hall sensors into the EPOS4's {}", ix("maxon-epos4-6020-sto", "Hall sensor connector").0),
            cite(&[("maxon-epos4-6020-sto", "Hall sensor connector"), ("maxon-eci40", "Hall sensors")]),
        )
    } else if has("GIO enable") {
        let (pwm, _) = ix("ti-tps272c45", "PWM");
        signal(
            &format!("3.3 V logic, PWM {pwm}"),
            format!("TMS570 GIO ({vccio}) into the TPS272C45 (logic input {}); hold PWM {pwm}", ix("ti-tps272c45", "logic input").0),
            cite(&[("ti-tms570lc4357", "I/O supply"), ("ti-tps272c45", "logic input"), ("ti-tps272c45", "PWM")]),
        )
    } else if has("GIO ×") {
        signal(
            "2 relay contacts → 3.3 V GIO",
            format!("the relay's instantaneous safety contacts ({}) read on TMS570 GIO ({vccio})", ix("omron-g9se", "contacts").0),
            cite(&[("omron-g9se", "contacts"), ("ti-tms570lc4357", "I/O supply")]),
        )
    } else if b == "GIO" {
        signal(
            "microswitch → 3.3 V GIO",
            format!("a gold-contact microswitch ({}) read on TMS570 GIO ({vccio})", ix("omron-d2f", "D2F-01L2-D3").0),
            cite(&[("omron-d2f", "D2F-01L2-D3"), ("ti-tms570lc4357", "I/O supply")]),
        )
    } else if has("GPIO") {
        signal("3.3 V logic", format!("a Pi 5 GPIO (RP1 {})", ix("rpi-rp1", "GPIO bank").0), cite(&[("rpi-rp1", "GPIO bank")]))
    } else if has("audio") {
        signal("8 Ω speaker line, 3 W", format!("the speaker: {}", ix("pui-as04008pr", "rating").0), cite(&[("pui-as04008pr", "rating")]))
    } else {
        panic!("line {} → {} ({b}) has neither a rate nor a description", w.from, w.to)
    })
}

/// Every row of the wiring list as cables, end to end (a node drawn as several
/// parts gets one cable per part), routed by the harness router.
fn robot_cables(d: &RobotDesign, neck: f64, parts: &[AsmPart], bodies: &[AsmBody]) -> (Vec<AsmCable>, harness::Harness) {
    let pack_v = BATTERY.cell.nominal_v * BATTERY.series as f64;
    let awake_total: f64 = LINES.iter().map(|l| l.awake_w).sum::<f64>() / DCDC_EFFICIENCY;
    struct Row {
        i: usize,
        k: usize,
        n: f64,
        fp: &'static str,
        tp: &'static str,
    }
    let mut rows = Vec::new();
    for (i, w) in WIRES.iter().enumerate() {
        if w.to == "network" {
            continue; // Wi-Fi: a radio link, not a cable
        }
        let from = end_parts(w.from);
        let to = end_parts(w.to);
        assert!(!from.is_empty() && !to.is_empty(), "wire {i} {}→{}: no part for an end", w.from, w.to);
        let pairs: Vec<(usize, &'static str, &'static str)> = if from.len() == to.len() {
            from.iter().zip(&to).enumerate().map(|(k, (a, b))| (k, *a, *b)).collect()
        } else if from.len() == 1 {
            to.iter().enumerate().map(|(k, b)| (k, from[0], *b)).collect()
        } else if to.len() == 1 {
            from.iter().enumerate().map(|(k, a)| (k, *a, to[0])).collect()
        } else {
            panic!("wire {i} {}→{}: cannot pair {} with {} ends", w.from, w.to, from.len(), to.len())
        };
        let n = pairs.len() as f64;
        for (k, fp, tp) in pairs {
            rows.push(Row { i, k, n, fp, tp });
        }
    }
    let azimuth = |node: &str, k: usize| match node {
        "bumper" => Some((k as f64 + 0.5) * PI / 2.0),
        "dock" => Some(PI),
        _ => None,
    };
    let specs: Vec<harness::CableIn> = rows
        .iter()
        .map(|r| {
            let w = &WIRES[r.i];
            let b = bus(w.bus, w.kind);
            let s = section_of(w.bus, &b);
            harness::CableIn {
                id: format!("w{}-{}", r.i, r.k),
                ends: [harness_end(w.bus, w.kind, &b, r.fp), harness_end(w.bus, w.kind, &b, r.tp)],
                section: s.section,
                min_bend_m: s.min_bend_m,
                azimuth: [azimuth(w.from, r.k), azimuth(w.to, r.k)],
            }
        })
        .collect();
    let h = harness::robot(d, neck, parts, bodies, &specs);
    let mut out = Vec::new();
    for ((r, spec), routed) in rows.iter().zip(&specs).zip(&h.cables) {
        let (i, w) = (r.i, &WIRES[r.i]);
        let b = bus(w.bus, w.kind);
        let s = section_of(w.bus, &b);
        let rate = rate_of(w);
        let (current, voltage, csrc) = match (w.from, w.to) {
            ("dcdc5", "main") => (Some(five_volt_loads_w() / 5.0), Some(5.0), Some("power budget, awake: Pi 5 and everything it powers, / 5 V".to_string())),
            ("bms", "dcdc5") => (Some(five_volt_loads_w() / DCDC_EFFICIENCY / pack_v), Some(pack_v), Some("5 V loads / DC-DC efficiency / pack nominal voltage".to_string())),
            ("battery", "bms") => (Some(awake_total / pack_v / r.n), Some(pack_v), Some("power budget, awake at standstill / pack nominal voltage, per pack".to_string())),
            ("dcdc24", "brake_driver") => (
                Some(2.0 * d.brake_power_w / BRAKE_COIL_V),
                Some(BRAKE_COIL_V),
                Some("mayr-roba-stop-m: both brakes at release, 2 × 19 W at 24 VDC nominal, into the TPS272C45".to_string()),
            ),
            ("brake_driver", "brakes") => (
                Some(d.brake_power_w / BRAKE_COIL_V * d.brake_hold_ratio),
                Some(BRAKE_COIL_V * d.brake_hold_ratio),
                Some("mayr-roba-stop-m: 19 W at 24 VDC nominal; held at the design's reduced voltage (current ∝ U), per brake".to_string()),
            ),
            ("dcdc24", "relay") => (
                Some(G9SE_SUPPLY_MAX_W / 24.0),
                Some(24.0),
                Some(format!("omron-g9se: supply {} ({}), at most, / 24 V", ix("omron-g9se", "supply").0, ix("omron-g9se", "supply").1)),
            ),
            ("dcdc5", "headir") => (
                Some(d.head_ir_current_a * d.head_ir_duty),
                Some(5.0),
                Some("design: LED current during the exposure × strobe duty, average (pulses at the full current)".to_string()),
            ),
            // A supply's voltage is its source's: the pack, or the converter's rail; none for logic lines.
            (from, _) if w.kind == "power" => (None, if from == "battery" || from == "bms" { Some(pack_v) } else { rail_v(from).map(|r| r.0) }, None),
            _ => (None, None, None),
        };
        let kind = if w.kind == "power" {
            CableKind::Power
        } else if w.to == "safety" || w.from == "safety" {
            CableKind::Safety
        } else {
            CableKind::Data
        };
        let neck_extra = if routed.through_neck { loop_allowance_m(d) } else { 0.0 };
        let bom = routed.length_full_m + neck_extra + 2.0 * TERMINATION_M;
        let bom_source = if routed.through_neck {
            format!(
                "routed {:.3} m at full extension + {:.3} m rolling loop (half the stroke + its half turn at R {:.0} mm, links.rs) + 2 × {:.0} mm terminations [D]",
                routed.length_full_m,
                neck_extra,
                links::LOOP_RADIUS_M * 1000.0,
                TERMINATION_M * 1000.0
            )
        } else {
            format!("routed {:.3} m + 2 × {:.0} mm terminations [D]", routed.length_full_m, TERMINATION_M * 1000.0)
        };
        let end = |e: &harness::EndIn, node: &str| AsmEnd { part: e.part.clone(), connector: e.feature.clone().unwrap_or_else(|| node.into()), plug: e.plug.clone() };
        out.push(AsmCable {
            id: spec.id.clone(),
            wire: Some(i as u32),
            from: end(&spec.ends[0], w.from),
            to: end(&spec.ends[1], w.to),
            bus: w.bus.into(),
            kind,
            conductors: b.conductors,
            gauge_awg: b.gauge,
            colour: b.colour.into(),
            rate_bps: rate.as_ref().map(|r| r.0),
            rate_tag: rate.as_ref().map(|r| r.1),
            rate_source: rate.as_ref().map(|r| r.2.clone()),
            signal: signal_of(Some(d), w),
            current_a: current,
            voltage_v: voltage,
            current_source: csrc,
            route: routed.route.clone(),
            length_m: round_m(routed.length_m),
            source: format!("WIRING row {i}: {} → {} ({}); routed by the harness router [D]", w.from, w.to, w.bus),
            section: s.section,
            section_source: s.source,
            min_bend_m: s.min_bend_m,
            bend_source: s.bend_source,
            tightest_bend_m: round_m(routed.tightest_bend_m.min(1.0)),
            bom_length_m: round_m(bom),
            bom_source,
        });
    }
    (out, h)
}

/// Where the routed harness disagrees with the lengths links.rs checks the
/// camera run with, and the parts of the harness not laid out yet.
/// The head camera's three cables as routed, for links.rs's checks: the flat cables connector to
/// connector, the coax as cut (routed, its service loop and terminations).
pub fn camera_route(cables: &[AsmCable]) -> links::CameraRoute {
    let end_to_end = |c: &AsmCable| c.length_m + c.from.plug.size_m[0] + c.to.plug.size_m[0];
    // Each cable by its wiring-list row (the camera module sits on the head body, so not by part).
    let wire = |from: &str, to: &str| {
        cables
            .iter()
            .find(|c| c.wire.map(|i| (WIRES[i as usize].from, WIRES[i as usize].to)) == Some((from, to)))
            .unwrap_or_else(|| panic!("no routed cable for the {from} → {to} line"))
    };
    let (head, coax, bay) = (wire("camera", "ser"), wire("ser", "des"), wire("des", "main"));
    links::CameraRoute {
        head_fpc_m: end_to_end(head),
        coax_m: coax.bom_length_m,
        bay_fpc_m: end_to_end(bay),
        source: format!("harness router: {} and {} connector to connector, {} as cut", head.id, bay.id, coax.id),
    }
}

fn harness_findings(d: &RobotDesign, cables: &[AsmCable]) -> Vec<AssemblyFinding> {
    let mut f = Vec::new();
    for (k, text) in links::camera_findings(&camera_route(cables)).into_iter().enumerate() {
        f.push(AssemblyFinding { id: format!("camera-run-{}", k + 1), severity: FindingSeverity::Clash, text, parts: vec!["head".into(), "des".into(), "pi5".into()] });
    }
    f.push(AssemblyFinding {
        id: "harness-service-loop".into(),
        severity: FindingSeverity::Open,
        text: format!(
            "The head cables' rolling service loop ({:.2} m travel at R {:.0} mm, links.rs) is in their cut lengths but not laid out in the base; they are drawn straight up the neck.",
            d.neck_max / 2.0,
            links::LOOP_RADIUS_M * 1000.0
        ),
        parts: vec!["neck_1".into()],
    });
    f
}

fn robot_fields(d: &RobotDesign, parts: &[AsmPart]) -> Vec<AsmField> {
    let find = |id: &str| parts.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("layout has no part {id}"));
    let lidar = find("lidar");
    // Laser plane: slamtec-c1 Figure 4-1, 29.8 mm above the C1's base.
    let plane_z = lidar.pos_m[2] - lidar.size_m[2] / 2.0 + 0.0298;
    let mut f = vec![AsmField {
        id: "lidar_plane".into(),
        part: "lidar".into(),
        label: "LiDAR scan plane".into(),
        kind: FieldKind::Plane,
        body: lidar.body.clone(),
        origin_m: [lidar.pos_m[0], lidar.pos_m[1], plane_z],
        axis: [0.0, 0.0, 1.0],
        h_fov_deg: 360.0,
        v_fov_deg: 0.0,
        range_m: 12.0,
        tag: NumberTag::Datasheet,
        source: "slamtec-c1: range (0.05-12 m white), laser plane 29.8 mm above the base; rear blind sector in layout".into(),
    }];
    let dc = find("d435");
    let front = rotate(dc.rpy_rad, [dc.size_m[0] / 2.0, 0.0, 0.0]);
    f.push(AsmField {
        id: "depth_fov".into(),
        part: "d435".into(),
        label: "Depth camera field of view".into(),
        kind: FieldKind::Frustum,
        body: dc.body.clone(),
        origin_m: [dc.pos_m[0] + front[0], dc.pos_m[1] + front[1], dc.pos_m[2] + front[2]],
        axis: rotate(dc.rpy_rad, [1.0, 0.0, 0.0]),
        h_fov_deg: 87.0,
        v_fov_deg: 58.0,
        range_m: 3.0,
        tag: NumberTag::Datasheet,
        source: "realsense-d400: D430 depth FoV HD; display range 3 m [D]".into(),
    });
    for (i, a) in d.cliff_angles_deg.iter().enumerate() {
        let c = find(&format!("cliff_{}", i + 1));
        let t = d.cliff_tilt_deg.to_radians();
        let ar = a.to_radians();
        f.push(AsmField {
            id: format!("cliff_{}_beam", i + 1),
            part: c.id.clone(),
            label: format!("Cliff ToF {} beam", i + 1),
            kind: FieldKind::Cone,
            body: c.body.clone(),
            origin_m: c.pos_m,
            axis: [t.sin() * ar.cos(), t.sin() * ar.sin(), -t.cos()],
            h_fov_deg: 18.0,
            v_fov_deg: 18.0,
            range_m: d.cliff_floor_range(),
            tag: NumberTag::Datasheet,
            source: "st-vl53l4cd: field of view 18°; tilt and floor range from the design".into(),
        });
    }
    // The head's sensors are not laid out yet: their fields start at the head's front face [D].
    let head = find("head");
    let face = [head.pos_m[0] + head.size_m[0] / 2.0, head.pos_m[1], head.pos_m[2]];
    let at = |dz: f64, dy: f64| [face[0], face[1] + dy, face[2] + dz];
    let pending = "position on the head's front face [D] until layout places the head boards";
    f.push(AsmField {
        id: "head_camera_fov".into(),
        part: "head".into(),
        label: "Head camera field of view".into(),
        kind: FieldKind::Frustum,
        body: head.body.clone(),
        origin_m: at(0.025, 0.0),
        axis: [1.0, 0.0, 0.0],
        h_fov_deg: 102.0,
        v_fov_deg: 67.0,
        range_m: 2.0,
        tag: NumberTag::Datasheet,
        source: format!("rpi-cm3-brief: Wide field of view, H × V; display range 2 m [D]; {pending}"),
    });
    f.push(AsmField {
        id: "head_radar_beam".into(),
        part: "head".into(),
        label: "Head radar beam (half power)".into(),
        kind: FieldKind::Frustum,
        body: head.body.clone(),
        origin_m: at(-0.02, 0.0),
        axis: [1.0, 0.0, 0.0],
        h_fov_deg: 65.0,
        v_fov_deg: 53.0,
        range_m: 1.0,
        tag: NumberTag::Datasheet,
        source: format!("acconeer-a121: half-power beam width; display range 1 m [D]; {pending}"),
    });
    let tilt = d.head_ir_tilt_deg.to_radians();
    for (k, dy) in [0.022, -0.022].into_iter().enumerate().take(d.head_ir_leds as usize) {
        f.push(AsmField {
            id: format!("head_ir_{}_cone", k + 1),
            part: "head".into(),
            label: format!("Head IR LED {} (half angle)", k + 1),
            kind: FieldKind::Cone,
            body: head.body.clone(),
            origin_m: at(0.025, dy),
            axis: [tilt.cos(), 0.0, -tilt.sin()],
            h_fov_deg: 80.0,
            v_fov_deg: 80.0,
            range_m: 1.5,
            tag: NumberTag::Datasheet,
            source: format!("osram-sfh4715as: half angle 40°; tilt from the design; display range 1.5 m [D]; {pending}"),
        });
    }
    f
}

// ----- findings: the layout's clearance checks and the camera run's, as published

fn robot_findings(d: &RobotDesign, parts: &[AsmPart]) -> Vec<AssemblyFinding> {
    let mut f: Vec<AssemblyFinding> = layout::findings(d)
        .into_iter()
        .map(|x| AssemblyFinding { id: x.id, severity: FindingSeverity::Clash, text: x.text, parts: x.parts })
        .collect();
    let pending: Vec<String> = parts.iter().filter(|p| p.tag == NumberTag::Allocation).map(|p| p.id.clone()).collect();
    if !pending.is_empty() {
        f.push(AssemblyFinding {
            id: "envelopes-pending".into(),
            severity: FindingSeverity::Open,
            text: format!("{} parts are still budget envelopes until their drawings are laid out: {}.", pending.len(), pending.join(", ")),
            parts: pending,
        });
    }
    f
}

// ----- room node and pendant -------------------------------------------------

/// The published ceiling radar config (repo-relative), written from the
/// product's commissioned RadarConfig by `vigil_radar_config_json`.
pub const RADAR_CONFIG: &str = "web/public/radar/ceiling_radar.json";

/// Beam width of the ceiling radar lens, from the published radar config;
/// read by [`room_inputs`] so the room node's beam has one source.
pub struct RoomNodeInputs {
    pub radar_beam_deg: f64,
    pub radar_source: String,
    /// How far below the ceiling the A121 sits (the commissioned mount).
    pub radar_drop_m: f64,
}

/// Read the room node's inputs from [`RADAR_CONFIG`] under `repo`.
pub fn room_inputs(repo: &std::path::Path) -> Result<RoomNodeInputs, String> {
    let path = repo.join(RADAR_CONFIG);
    let text = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let j: serde_json::Value = serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let beam = j["lens"]["hpbwDeg"].as_f64().ok_or_else(|| format!("{}: no lens.hpbwDeg", path.display()))?;
    let dia = j["lens"]["diameterM"].as_f64().ok_or_else(|| format!("{}: no lens.diameterM", path.display()))?;
    let mount_z = j["mount"]["position"][2].as_f64().ok_or_else(|| format!("{}: no mount.position", path.display()))?;
    Ok(RoomNodeInputs {
        radar_beam_deg: beam,
        radar_source: format!("published radar config ({RADAR_CONFIG}): lens Ø{:.0} mm, half-power beam width", dia * 1000.0),
        radar_drop_m: crate::room::INSTALL.ceiling_z - mount_z,
    })
}

/// Names of a room part's cut-outs, in the order vigil-hw room adds them. The hole a cable passes
/// is `cable_hole`; the connector its cable ends on there is `cable_entry` (room_connectors): one
/// id, one feature.
fn room_cut_names(id: &str) -> &'static [&'static str] {
    match id {
        "enclosure" => &["chamfer", "cavity", "mic_port", "speaker_port", "intake_vent", "cable_hole"],
        "bezel" => &["led_window", "exhaust_vent", "pod_hole"],
        "housing" => &["cavity", "lens_bore", "cable_hole"],
        _ => &[],
    }
}

/// Connectors a room part's cables end on, in its part frame (mm) [D positions].
fn room_connectors(p: &crate::layout::LayoutPart) -> Vec<AsmFeature> {
    let at = |s: &crate::layout::Solid, w: [f64; 3]| crate::layout::rotate([0.0, 0.0, -s.rpy[2]], sub(w, s.pos)).map(|v| v * 1000.0);
    match p.id {
        "pi5" => crate::boards::pi5().features,
        "camera" => vec![connector("csi", [0.0, -12.0, -6.2], "camera FPC connector (rpi-cm3-mech)")],
        "mics" => vec![connector("usb", [35.0, 0.0, 0.0], "USB lead [D]"), connector("audio", [-35.0, 0.0, 0.0], "audio out [D]")],
        "receiver" => vec![
            connector("uart", [0.0, 0.0, 55.0], "UART pins at the XDS110 end [D]"),
            // The radio MCU where TI's design files place it (U1), turned so the package's pin-1
            // mark sits at pad 1 (the footprint's lower-left in board coordinates).
            AsmFeature {
                rpy_rad: Some(launchpad_turn(90.0)),
                label: Some("E-Call receiver radio: TI CC1312R (VQFN48)".into()),
                form: Some(FeatureForm::Qfn),
                ..feat(FeatureKind::Chip, "cc1312r", launchpad_top([229.475, 228.200], 1.0), [7.0, 7.0, 1.0], NumberTag::Datasheet, "ti-launchxl-cc1312r1: U1 body centre (229.475, 228.200) mm, pad 1 at its lower-left; ti-cc1312r: VQFN48 (RGZ) 7.00 × 7.00 mm, 1.00 mm max")
            },
            // The 48 MHz TCXO (vigil_hw::radio::TCXO) where TI's design files place Y7, its 2.0 mm length along board y.
            AsmFeature {
                rpy_rad: Some(launchpad_turn(270.0)),
                label: Some("Y7: Epson TG2016SMN 48 MHz TCXO".into()),
                ..feat(FeatureKind::Chip, "y7", launchpad_top([217.715, 225.525], 0.73), [2.0, 1.6, 0.73], NumberTag::Datasheet, "ti-launchxl-cc1312r1: Y7 position; epson-tg2016smn: package")
            },
        ],
        "mic_led" | "irled_1" | "irled_2" | "irled_3" | "irled_4" => vec![connector("pins", [0.0, 0.0, 0.0], "LED pads [D]")],
        "speaker" => vec![connector("terminals", [0.0, 0.0, 9.5], "speaker terminals [D]")],
        "enclosure" => vec![connector("cable_entry", at(&p.solid, p.cutouts[5].pos), "cable entry from the wall [D]")],
        "housing" => vec![connector("cable_entry", at(&p.solid, p.cutouts[2].pos), "cable entry through the ceiling [D]")],
        "carrier" => vec![connector("cable", [-15.0, 0.0, 0.8], "radar cable connector [D]")],
        _ => vec![],
    }
}

/// A room-node or ceiling-radar layout part (vigil-hw room) as an assembly part.
fn room_part(p: &crate::layout::LayoutPart) -> AsmPart {
    use crate::layout::Prim;
    use crate::room::{BEZEL_M, WALL_M};
    let (shape, size, ring_wall) = match p.solid.prim {
        Prim::Box(s) => (AsmShape::Box, s, None),
        Prim::CylZ { d, h } => (AsmShape::CylinderZ, [d, d, h], None),
        // Rings (the window pod's tube, the baffle, the IR window): their wall is the radial width.
        Prim::Band { d_out, d_in, h } => (AsmShape::Band, [d_out, d_out, h], Some((d_out - d_in) / 2.0)),
        _ => panic!("room part {} is neither a box, a z-cylinder nor a ring", p.id),
    };
    let mm = |v: f64| v * 1000.0;
    let wall = |rule: &str| design("wall", mm(ring_wall.unwrap_or(0.0)), rule);
    let (model, node, sheet, dims): (PartModel, Option<&str>, Option<&str>, Vec<AsmDim>) = match p.id {
        "enclosure" => (PartModel::Enclosure, None, None, vec![design("enclosure", mm(size[0]), "corner unit flush to both walls [D]"), design("wall", mm(WALL_M), "printed wall [D]")]),
        "bezel" => (PartModel::Lens, None, Some("mcc-acrypet"), vec![ds("bezel", mm(BEZEL_M), "mcc-acrypet", "near-infrared filter colours")]),
        "led_window" => (PartModel::Lens, None, None, vec![design("window", 8.0, "clear PC light window [D]")]),
        "camera" => (PartModel::CameraModule, Some("camera"), Some("rpi-cm3-mech"), vec![ds("board", 25.0, "rpi-cm3-mech", "board")]),
        "mic_led" => (PartModel::IrLed, Some("mic_led"), Some("osram-lo-t67f"), vec![alloc("package", 3.5, "PLCC-2 [D]")]),
        "receiver" => (PartModel::Board, Some("receiver"), Some("ti-launchxl-cc1312r1"), vec![ds("board length", 119.8, "ti-launchxl-cc1312r1", "board"), ds("antenna feed", 34.1, "ti-launchxl-cc1312r1", "antenna feed"), ds("TCXO Y7", 2.0, "epson-tg2016smn", "package")]),
        // The same board record as the robot's Pi 5 (boards::pi5): one board, one dimension list.
        "pi5" => (PartModel::Board, Some("main"), Some("rpi5-mech"), crate::boards::pi5().dims),
        "cooler" => (PartModel::Module, None, None, vec![alloc("cooler", 70.0, "Active Cooler drawing not indexed")]),
        "mics" => (PartModel::MicArray, Some("mics"), Some("seeed-respeaker-v3"), vec![ds("board", 70.0, "seeed-respeaker-v3", "board")]),
        "speaker" => (PartModel::Speaker, Some("speaker"), Some("pui-as04008pr"), vec![ds("diameter", 40.0, "pui-as04008pr", "size")]),
        "housing" => (PartModel::Enclosure, None, None, vec![design("housing", mm(size[0]), "ceiling cylinder [D]"), design("wall", mm(WALL_M), "printed wall [D]")]),
        "lens" => (PartModel::Lens, Some("radar"), None, vec![design("lens", mm(size[0]), "vigil_hw::devices::CEILING_RADAR.lens (vitals coverage study)")]),
        "xm125" => (PartModel::RadarChip, Some("radar"), Some("acconeer-xm125"), vec![ds("module", 18.6, "acconeer-xm125", "module")]),
        "carrier" => (PartModel::Board, Some("radar"), None, vec![alloc("carrier", 40.0, "carrier board [D]")]),
        "rs485_tx" | "rs485_rx" => (PartModel::Module, Some("radar"), Some("ti-thvd1451"), vec![ds("package", 4.9, "ti-thvd1451", "package")]),
        "ldo_33" | "ldo_18" => (PartModel::Module, Some("radar"), Some("ti-tlv757p"), vec![ds("package", 2.9, "ti-tlv757p", "package")]),
        id if id.starts_with("irled") => (PartModel::IrLed, Some("irled"), Some("osram-sfh4715as"), vec![ds("half angle", 40.0, "osram-sfh4715as", "half angle")]),
        // The window pod: windows square to the camera axis, the baffle between them, the tube.
        "cam_window" => (PartModel::Lens, None, Some("mcc-acrypet"), vec![ds("window", mm(size[0]), "mcc-acrypet", "near-infrared filter colours")]),
        "ir_window" => (PartModel::Shell, None, Some("mcc-acrypet"), vec![ds("window", mm(size[0]), "mcc-acrypet", "near-infrared filter colours"), wall("room.rs: the IR window ring's radial width")]),
        "baffle" => (PartModel::Shell, None, None, vec![design("baffle", mm(size[0]), "room.rs: black ASA ring between the windows [D]"), wall("room.rs: BAFFLE_WALL_M [D]")]),
        "pod" => (PartModel::Shell, None, None, vec![design("pod", mm(size[0]), "room.rs: the windows' tube through the bezel [D]"), wall("room.rs: POD_WALL_M [D]")]),
        other => panic!("room part {other} has no assembly mapping"),
    };
    // Cut-outs in the part frame; the cavity is the printed wall, given as the wall dim.
    let names = room_cut_names(p.id);
    let mut features: Vec<AsmFeature> = p
        .cutouts
        .iter()
        .enumerate()
        .filter(|(k, _)| names.get(*k) != Some(&"cavity"))
        .map(|(k, c)| {
            assert!(p.solid.rpy[0] == 0.0 && p.solid.rpy[1] == 0.0, "{}: cut-outs on a tilted part", p.id);
            let local = crate::layout::rotate([0.0, 0.0, -p.solid.rpy[2]], sub(c.pos, p.solid.pos));
            let (cs, csz) = match c.prim {
                Prim::Box(s) => (AsmShape::Box, s),
                Prim::CylZ { d, h } => (AsmShape::CylinderZ, [d, d, h]),
                _ => panic!("{}: cut-out {k} is neither a box nor a z-cylinder", p.id),
            };
            let rel = [c.rpy[0], c.rpy[1], c.rpy[2] - p.solid.rpy[2]];
            AsmFeature { kind: FeatureKind::Cutout, id: names.get(k).map(|s| s.to_string()).unwrap_or_else(|| format!("cutout_{}", k + 1)), pos_m: local, size_m: csz, shape: Some(cs), depth_m: None, tag: NumberTag::Design, source: "vigil-hw room: opening [D]".into(), rpy_rad: (rel != [0.0; 3]).then_some(rel), label: None, form: None, mate: None }
        })
        .collect();
    features.extend(room_connectors(p));
    let mut a = part(p.id, p.label, node, model, "device", p.solid.pos, p.solid.rpy, shape, size, features, dims, sheet);
    let sheet_cut = |m: &str, t: f64| (PartSupply::Made { process: MakeProcess::LaserCut { material: m.into(), thickness_m: t } }, Some(m.to_string()));
    match p.id {
        "bezel" | "cam_window" | "ir_window" => (a.supply, a.material) = sheet_cut(crate::room::BEZEL_MATERIAL, BEZEL_M),
        "led_window" => (a.supply, a.material) = sheet_cut("clear PC sheet", BEZEL_M),
        "baffle" => (a.supply, a.material) = (PartSupply::Made { process: MakeProcess::Print { material: "ASA".into() } }, Some("ASA (black)".into())),
        _ => {}
    }
    a
}

/// One room cable between two connectors: its real section and plugs, a lead
/// straight out of each connector and one run between, bends rounded (harness::direct).
fn room_cable(parts: &[AsmPart], id: &str, w: &crate::docs::Wire, from: (&str, &str), to: (&str, &str)) -> AsmCable {
    let bb = bus(w.bus, w.kind);
    let s = section_of(w.bus, &bb);
    let end = |(part, f): (&str, &str)| harness::EndIn { part: part.into(), feature: Some(f.into()), plug: plug_for(w.bus, w.kind, &bb, part, Some(f)) };
    let spec = harness::CableIn { id: id.into(), ends: [end(from), end(to)], section: s.section.clone(), min_bend_m: s.min_bend_m, azimuth: [None, None] };
    let routed = harness::direct(parts, "device", &spec);
    let [ea, eb] = spec.ends;
    let (rate_bps, rate_tag, rate_source) = match w.rate {
        Some(rt) => (Some(rt.value), Some(if rt.source.starts_with("[D]") { NumberTag::Design } else { NumberTag::Datasheet }), Some(rt.source.to_string())),
        None => (None, None, None),
    };
    AsmCable {
        id: id.into(),
        wire: None,
        from: AsmEnd { part: from.0.into(), connector: from.1.into(), plug: ea.plug },
        to: AsmEnd { part: to.0.into(), connector: to.1.into(), plug: eb.plug },
        bus: w.bus.into(),
        kind: if w.kind == "power" { CableKind::Power } else { CableKind::Data },
        conductors: bb.conductors,
        gauge_awg: bb.gauge,
        colour: bb.colour.into(),
        rate_bps,
        rate_tag,
        rate_source,
        signal: signal_of(None, w),
        current_a: None,
        voltage_v: None,
        current_source: None,
        length_m: round_m(routed.length_m),
        route: routed.route,
        source: "vigil-hw room: ROOM_WIRES; routed by the harness rule [D]: a lead out of each connector, one run between".into(),
        section: s.section,
        section_source: s.source,
        min_bend_m: s.min_bend_m,
        bend_source: s.bend_source,
        tightest_bend_m: round_m(routed.tightest_bend_m.min(1.0)),
        bom_length_m: round_m(routed.length_m + 2.0 * TERMINATION_M),
        bom_source: format!("routed {:.3} m + 2 × {:.0} mm terminations [D]", routed.length_m, TERMINATION_M * 1000.0),
    }
}

fn room_node(inp: &RoomNodeInputs) -> DeviceAssembly {
    let _ = inp;
    let i = crate::room::INSTALL;
    let dev = "device";
    let parts: Vec<AsmPart> = crate::room::parts(&i).iter().map(room_part).collect();
    let bodies = vec![AsmBody { id: dev.into(), origin_m: [0.0; 3], neck_travel: 0.0 }];
    let w = |from: &str, to: &str, bus_has: &str| crate::room::ROOM_WIRES.iter().find(|w| w.from == from && w.to == to && w.bus.contains(bus_has)).unwrap_or_else(|| panic!("no room wire {from} -> {to} ({bus_has})"));
    let mut cables = vec![
        room_cable(&parts, "rn-power", w("power", "main", "USB-C"), ("enclosure", "cable_entry"), ("pi5", "usbc")),
        room_cable(&parts, "rn-radar", w("main", "radar", "UART0"), ("pi5", "gpio"), ("enclosure", "cable_entry")),
        room_cable(&parts, "rn-radar-5v", w("main", "radar", "5 V"), ("pi5", "gpio"), ("enclosure", "cable_entry")),
        room_cable(&parts, "rn-ecall", w("receiver", "main", "UART2"), ("receiver", "uart"), ("pi5", "gpio")),
        room_cable(&parts, "rn-csi", w("camera", "main", "CSI-2"), ("camera", "csi"), ("pi5", "csi0")),
        room_cable(&parts, "rn-usb", w("mics", "main", "USB"), ("mics", "usb"), ("pi5", "usb0")),
        room_cable(&parts, "rn-speaker", w("mics", "speaker", "audio"), ("mics", "audio"), ("speaker", "terminals")),
        room_cable(&parts, "rn-mic-led", w("main", "mic_led", "GPIO"), ("pi5", "gpio"), ("mic_led", "pins")),
    ];
    for k in 1..=4 {
        cables.push(room_cable(&parts, &format!("rn-irled-{k}"), w("main", "irled", "GPIO"), ("pi5", "gpio"), (["irled_1", "irled_2", "irled_3", "irled_4"][k - 1], "pins")));
    }
    let a = {
        let v = i.camera_axis;
        let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / n, v[1] / n, v[2] / n]
    };
    let o = crate::room::origin(&i);
    let mount = [i.camera_mount[0] - o[0], i.camera_mount[1] - o[1], i.camera_mount[2] - o[2]];
    let mut fields = vec![AsmField { id: "camera_fov".into(), part: "camera".into(), label: "Camera field of view".into(), kind: FieldKind::Frustum, body: dev.into(), origin_m: mount, axis: a, h_fov_deg: 102.0, v_fov_deg: 67.0, range_m: 3.0, tag: NumberTag::Datasheet, source: "rpi-cm3-brief: Wide field of view, H × V; axis from the ceiling camera's sensor spec; range 3 m [D]".into() }];
    for p in parts.iter().filter(|p| p.id.starts_with("irled")) {
        // Along the LED's own axis (its package x), which the layout aims along the camera axis.
        let axis = crate::layout::rotate(p.rpy_rad, [1.0, 0.0, 0.0]);
        fields.push(AsmField { id: format!("{}_cone", p.id), part: p.id.clone(), label: format!("{} (half angle)", p.label), kind: FieldKind::Cone, body: dev.into(), origin_m: p.pos_m, axis, h_fov_deg: 80.0, v_fov_deg: 80.0, range_m: 3.0, tag: NumberTag::Datasheet, source: "osram-sfh4715as: half angle 40° (full 80°)".into() });
    }
    if let Some(p) = parts.iter().find(|p| p.id == "mic_led") {
        let full = 2.0 * crate::room::LED_HALF_ANGLE_DEG;
        fields.push(AsmField { id: "mic_led_cone".into(), part: p.id.clone(), label: "Mic-live LED (50 % intensity)".into(), kind: FieldKind::Cone, body: dev.into(), origin_m: p.pos_m, axis: crate::room::FACE_N, h_fov_deg: full, v_fov_deg: full, range_m: 2.0, tag: NumberTag::Datasheet, source: "osram-lo-t67f: viewing angle 120° at 50 % intensity".into() });
    }
    DeviceAssembly {
        id: "room-node".into(),
        label: "Room node (bedroom corner unit)".into(),
        frame: "room node frame: origin on the ceiling above the ceiling camera's mount, world axes (x east, y north, z up); the unit hangs below (−z) in the room's south-east corner".into(),
        neck_m: 0.0,
        bodies,
        parts,
        cables,
        clips: vec![],
        grommets: vec![],
        fields,
    }
}

fn ceiling_radar(inp: &RoomNodeInputs) -> DeviceAssembly {
    let dev = "device";
    let parts: Vec<AsmPart> = crate::room::radar_parts(inp.radar_drop_m).iter().map(room_part).collect();
    let bodies = vec![AsmBody { id: dev.into(), origin_m: [0.0; 3], neck_travel: 0.0 }];
    let w = crate::room::ROOM_WIRES.iter().find(|w| w.from == "main" && w.to == "radar" && w.bus.contains("UART0")).expect("radar wire");
    let cables = vec![room_cable(&parts, "cr-cable", w, ("housing", "cable_entry"), ("carrier", "cable"))];
    let lens_z = -crate::room::RADAR_HOUSING_M[1];
    let fields = vec![AsmField { id: "radar_beam".into(), part: "lens".into(), label: "Radar beam through the lens".into(), kind: FieldKind::Cone, body: dev.into(), origin_m: [0.0, 0.0, lens_z], axis: [0.0, 0.0, -1.0], h_fov_deg: inp.radar_beam_deg, v_fov_deg: inp.radar_beam_deg, range_m: 2.4, tag: NumberTag::Computed, source: inp.radar_source.clone() }];
    DeviceAssembly {
        id: "ceiling-radar".into(),
        label: "Ceiling radar (above the bed)".into(),
        frame: "ceiling radar frame: origin on the ceiling above the commissioned mount, world axes; the bed is below (−z)".into(),
        neck_m: 0.0,
        bodies,
        parts,
        cables,
        clips: vec![],
        grommets: vec![],
        fields,
    }
}

fn pendant() -> DeviceAssembly {
    let dev = "device";
    let parts = vec![
        part("enclosure", "Pendant enclosure: printed ASA, Ø40 × 12 mm", None, PartModel::Enclosure, dev, [0.0, 0.0, 0.0], [0.0; 3], AsmShape::CylinderZ, [0.040, 0.040, 0.012], vec![],
            vec![
                design("enclosure", 40.0, "printed ASA [D]: the Ø34 mm board, 1.4 mm clearance round it and a 1.6 mm wall; 12 mm tall for the board, its parts and a coin-cell holder below it (the cell is an open item)"),
                design("wall", 1.6, "printed ASA wall [D]: four 0.4 mm perimeters"),
            ], None),
        part("cc1312r", "Pendant board: Ø34 mm round PCB carrying the CC1312R [D]", Some("pendant"), PartModel::Board, dev, [0.0, 0.0, -0.002], [0.0; 3], AsmShape::CylinderZ, [0.034, 0.034, 0.0016],
            vec![
                AsmFeature {
                    label: Some("Radio MCU: TI CC1312R (VQFN48)".into()),
                    form: Some(FeatureForm::Qfn),
                    ..feat(FeatureKind::Chip, "cc1312r", [0.0, 0.0, 1.3], [7.0, 7.0, 0.9], NumberTag::Datasheet, "ti-cc1312r: package")
                },
                // The 48 MHz reference (vigil_hw::radio::TCXO) standing on the board's top face (z 0.8 mm),
                // beside the CC1312R's X48M pins; no package form fits a 4-pad ceramic SMD, so it draws its envelope.
                // Its 1.8 V supply (vigil_hw::radio::PENDANT_TCXO_SUPPLY) across the CC1312R from it.
                AsmFeature {
                    label: Some("TCXO supply: TI TLV75718P 1.8 V LDO (SOT-23-5), EN on a DIO".into()),
                    ..feat(FeatureKind::Chip, "tcxo_ldo", [-5.5, 0.0, 0.8 + 0.725], [2.9, 2.8, 1.45], NumberTag::Datasheet, "ti-tlv757p: package SOT-23-5 (DBV) 2.9 × 2.8 mm; height 1.45 mm and position across the CC1312R from the TCXO [D]")
                },
                AsmFeature {
                    label: Some("TCXO: Epson TG2016SMN ECGNNM 48 MHz (1.7-1.9 V)".into()),
                    ..feat(
                        FeatureKind::Chip,
                        "tcxo",
                        [5.5, 0.0, 0.8 + crate::radio::TCXO.size_m[2] * 1000.0 / 2.0],
                        [crate::radio::TCXO.size_m[1] * 1000.0, crate::radio::TCXO.size_m[0] * 1000.0, crate::radio::TCXO.size_m[2] * 1000.0],
                        NumberTag::Allocation,
                        "epson-tg2016smn: package; position beside the CC1312R's X48M pins until the pendant board is laid out [D]",
                    )
                },
            ],
            vec![
                ds("MCU package", 7.0, "ti-cc1312r", "package"),
                design("PCB", 34.0, "round PCB inside the enclosure [D]"),
                ds("TCXO", 2.0, "epson-tg2016smn", "package"),
                alloc("TCXO position", 5.5, "beside the CC1312R's X48M pins until the pendant board is laid out [D]"),
            ],
            Some("ti-cc1312r")),
    ];
    DeviceAssembly {
        id: "pendant".into(),
        label: "E-Call pendant".into(),
        frame: "pendant frame: z up, origin at the enclosure centre".into(),
        neck_m: 0.0,
        bodies: vec![AsmBody { id: dev.into(), origin_m: [0.0; 3], neck_travel: 0.0 }],
        parts,
        cables: vec![],
        clips: vec![],
        grommets: vec![],
        fields: vec![],
    }
}

// ----- the export -----------------------------------------------------------

/// The head camera's routed cable lengths for a design (routes the robot's harness).
pub fn robot_camera_route(d: &RobotDesign) -> links::CameraRoute {
    camera_route(&robot(d).0.cables)
}

pub fn robot(d: &RobotDesign) -> (DeviceAssembly, Vec<AssemblyFinding>) {
    let neck = display_neck(d);
    let bodies = asm::bodies(d);
    let mut parts = asm::robot_parts(d, neck);
    // The head is printed but its record has no wall yet (asm adds walls to bands
    // and caps); the design's shell thickness until it does.
    for p in parts.iter_mut().filter(|p| p.id == "head" && !p.dims.iter().any(|x| x.quantity == "wall")) {
        p.dims.push(design("wall", d.shell_thickness * 1000.0, "design: shell thickness (head as the base shell)"));
    }
    let (cables, h) = robot_cables(d, neck, &parts, &bodies);
    let fields = robot_fields(d, &parts);
    let mut findings = robot_findings(d, &parts);
    findings.extend(h.findings);
    findings.extend(harness_findings(d, &cables));
    // A grommet's head (Heyco STRG) needs deck material under it and room above and below.
    let lp = layout::parts(d, neck);
    let blocked: Vec<String> = layout::DECK_GROMMETS_M
        .iter()
        .filter_map(|(c, cut)| {
            let g = layout::deck_grommet(*cut);
            layout::grommet_blocked(&lp, *c, g).map(|why| {
                let to = layout::nearest_clear_grommet(&lp, *c, g).map(|q| format!(" (nearest clear centre ({:.0}, {:.0}) mm)", q[0] * 1e3, q[1] * 1e3)).unwrap_or_default();
                format!("{} at ({:.0}, {:.0}) mm: {why}{to}", g.part, c[0] * 1e3, c[1] * 1e3)
            })
        })
        .collect();
    if !blocked.is_empty() {
        findings.push(AssemblyFinding {
            id: "harness-grommet-heads".into(),
            severity: FindingSeverity::Clash,
            text: format!("{} of the deck's grommets have no room for their heads where the harness crosses: {}.", blocked.len(), blocked.join("; ")),
            parts: vec![harness::DECK.into()],
        });
    }
    // The printed rings wider than the bed as their segments (print.rs); a cable ending on one ends on
    // the segment under its end. The router and the checks above saw the whole parts.
    let rim_load = crate::print::rim_load_n(d);
    let parts = crate::print::segment_rings(parts, &layout::parts(d, neck), rim_load);
    let mut cables = cables;
    for c in cables.iter_mut() {
        for (end, wp) in [(&mut c.from, c.route.first().cloned()), (&mut c.to, c.route.last().cloned())] {
            if crate::print::ring(&end.part).is_some() {
                let p = wp.map(|w| w.pos_m).unwrap_or([1.0, 0.0, 0.0]);
                end.part = crate::print::segment_at(&parts, &end.part, p[0], p[1]).unwrap_or_else(|| panic!("no segment of {} under {}'s end", end.part, c.id));
            }
        }
    }
    (
        DeviceAssembly {
            id: "robot".into(),
            label: "Vigil care robot".into(),
            frame: "robot frame: x forward, y left, z up, origin on the floor under the base centre".into(),
            neck_m: neck,
            bodies,
            parts,
            cables,
            clips: h.clips,
            grommets: h.grommets,
            fields,
        },
        findings,
    )
}

/// The robot's harness cut list (hardware/robot/HARNESS.md): every cable with its section,
/// bend radius, routed and cut length and plugs, the grommets the deck needs, and the
/// harness findings, from the same routed harness the website draws.
pub fn harness_md(d: &RobotDesign) -> String {
    let (r, findings) = robot(d);
    let mm = |m: f64| format!("{:.0}", m * 1000.0);
    let section = |c: &AsmCable| match c.section {
        CableSection::Round { diameter_m } => format!("Ø{:.1} mm", diameter_m * 1000.0),
        CableSection::Flat { width_m, thickness_m } => format!("{:.0} × {:.1} mm flat", width_m * 1000.0, thickness_m * 1000.0),
    };
    let plug = |e: &AsmEnd| format!("{} · {}{}", e.part, e.plug.kind, if e.plug.after_routing { " (after routing)" } else { "" });
    let mut s = String::new();
    s.push_str("# Robot harness cut list\n\n");
    s.push_str("Generated by `vigil_robot_files --out` from the routed harness (vigil-hw `harness`, the same routes the website draws); do not edit.\n\n");
    s.push_str(&format!(
        "Cut length = routed length at the neck's full extension ({:.2} m) + the rolling loop for cables through the neck ({:.3} m, links.rs) + {:.0} mm termination per end [D]. Sections: AWG copper by the gauge's definition; insulation, jacket and twisted-pair rules [D]; XF-178 from its datasheet. Plugs are envelopes [D] until each mating plug's drawing is indexed.\n\n",
        d.neck_max,
        loop_allowance_m(d),
        TERMINATION_M * 1000.0
    ));
    s.push_str("| Cable | Row | From → to | Bus | Section | Bend min / tightest (mm) | Routed (mm) | Cut (mm) | Plug at from | Plug at to |\n");
    s.push_str("|---|---|---|---|---|---|---|---|---|---|\n");
    for c in &r.cables {
        s.push_str(&format!(
            "| {} | {} | {} → {} | {} | {} | {:.1} / {:.1} | {} | {} | {} | {} |\n",
            c.id,
            c.wire.map(|w| w.to_string()).unwrap_or_default(),
            c.from.part,
            c.to.part,
            c.bus.replace('|', "/"),
            section(c),
            c.min_bend_m * 1000.0,
            c.tightest_bend_m * 1000.0,
            mm(c.length_m),
            mm(c.bom_length_m),
            plug(&c.from),
            plug(&c.to)
        ));
    }
    let total: f64 = r.cables.iter().map(|c| c.bom_length_m).sum();
    s.push_str(&format!("\n**{} cables, {:.2} m to cut; {} clips; {} grommets.**\n\n", r.cables.len(), total, r.clips.len(), r.grommets.len()));
    s.push_str("## Grommets in the upper deck\n\n| Grommet | Centre x, y (mm) | Hole Ø (mm) | Cables | Cut in the deck's record | Sizing |\n|---|---|---|---|---|---|\n");
    for g in &r.grommets {
        s.push_str(&format!(
            "| {} | {}, {} | {:.1} | {} | {} | {} |\n",
            g.id,
            mm(g.pos_m[0]),
            mm(g.pos_m[1]),
            g.hole_diameter_m * 1000.0,
            g.cables.join(", "),
            if g.cut_in_part { "yes" } else { "not yet" },
            g.source
        ));
    }
    s.push_str("\n## Harness findings\n\n");
    for f in findings.iter().filter(|f| f.id.starts_with("harness")) {
        s.push_str(&format!("- **{:?}** `{}`: {}\n", f.severity, f.id, f.text));
    }
    s
}

pub fn export(d: &RobotDesign, room: &RoomNodeInputs) -> AssemblyExport {
    let (r, mut findings) = robot(d);
    // The room node's and the ceiling radar's checks, as published findings (none today).
    for f in crate::room::findings(&crate::room::INSTALL).into_iter().chain(crate::room::radar_findings(&crate::room::radar_parts(room.radar_drop_m), room.radar_drop_m)) {
        findings.push(AssemblyFinding { id: f.id, severity: FindingSeverity::Clash, text: f.text, parts: vec![] });
    }
    let _ = WIRE_NODES;
    AssemblyExport {
        schema: SCHEMA.into(),
        generator: format!("vigil_robot_files --web-out (vigil-hw {})", env!("CARGO_PKG_VERSION")),
        devices: vec![r, room_node(room), ceiling_radar(room), pendant()],
        findings,
        print_bed_m: crate::print::PRINTER.bed_m,
        print_bed_margin_m: crate::print::BED_MARGIN_M,
        print_bed_source: format!(
            "{}: build volume, {}; enclosed, chamber heated to {:.0} °C (qidi3d.com/products/max4); {:.0} mm kept at each edge [D]",
            crate::print::PRINTER.name,
            ix("qidi-max4", "build volume").0,
            crate::print::PRINTER.chamber_max_c,
            crate::print::BED_MARGIN_M * 1000.0
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exp() -> AssemblyExport {
        export(&RobotDesign::DEFAULT, &RoomNodeInputs { radar_beam_deg: 14.47, radar_drop_m: 0.020, radar_source: "test".into() })
    }

    /// The room node and the ceiling radar come from vigil-hw room: the
    /// chamfered front as a turned cut-out, the radar as its own device with
    /// the vitals record's lens, the PoE HAT gone, and every room cable on
    /// real connectors.
    #[test]
    fn the_room_devices_are_the_room_layout() {
        let e = exp();
        let rn = e.devices.iter().find(|d| d.id == "room-node").unwrap();
        let enc = rn.parts.iter().find(|p| p.id == "enclosure").unwrap();
        let chamfer = enc.features.iter().find(|f| f.id == "chamfer").unwrap();
        assert!(chamfer.rpy_rad.is_some_and(|r| (r[2] - crate::room::FACE_YAW).abs() < 1e-9));
        assert!(enc.features.iter().all(|f| f.id != "cavity"), "the cavity is the wall dim");
        assert!(rn.parts.iter().all(|p| p.id != "poe" && p.id != "radar"), "no PoE HAT; the radar is its own unit");
        assert_eq!(rn.parts.len(), crate::room::parts(&crate::room::INSTALL).len());
        assert!(!rn.cables.is_empty());
        let cr = e.devices.iter().find(|d| d.id == "ceiling-radar").unwrap();
        let lens = cr.parts.iter().find(|p| p.id == "lens").unwrap();
        assert!((lens.size_m[0] - crate::devices::CEILING_RADAR.lens.diameter_m).abs() < 1e-12);
        assert!(e.findings.iter().all(|f| !f.id.starts_with("outside-") && !f.id.starts_with("radar-")), "{:?}", e.findings);
    }

    #[test]
    fn the_robot_is_the_layout() {
        let d = RobotDesign::DEFAULT;
        let (r, _) = robot(&d);
        let whole = asm::robot_parts(&d, display_neck(&d));
        let ids: Vec<String> = whole.iter().map(|p| p.id.clone()).collect();
        // Every export part is a layout part, or a segment of a printed ring (print.rs) …
        let base = |id: &str| crate::print::RINGS.iter().find(|g| id.strip_prefix(g.id).is_some_and(|s| s.starts_with('_'))).map(|g| g.id.to_string()).unwrap_or_else(|| id.to_string());
        let mut seen: Vec<String> = r.parts.iter().map(|p| base(&p.id)).collect();
        seen.dedup();
        assert_eq!(seen, ids);
        // … whose segments cover the whole circle and share its mass.
        for g in crate::print::RINGS {
            let segs: Vec<&AsmPart> = r.parts.iter().filter(|p| base(&p.id) == g.id && p.id != g.id).collect();
            if segs.is_empty() {
                continue;
            }
            let sweep: f64 = segs.iter().map(|p| p.sweep_deg.unwrap()).sum();
            assert!((sweep - 360.0).abs() < 1e-9, "{}: segments sweep {sweep}°", g.id);
            let whole_kg = whole.iter().find(|p| p.id == g.id).unwrap().mass_kg.unwrap_or(0.0);
            let kg: f64 = segs.iter().map(|p| p.mass_kg.unwrap_or(0.0)).sum();
            assert!((kg - whole_kg).abs() < 1e-9, "{}: mass {kg} vs {whole_kg}", g.id);
        }
        assert_eq!(r.bodies, asm::bodies(&d));
    }

    /// Every printed ring's segment fits the printer's bed, no cut-out straddles a seam (every
    /// non-central cut-out of the whole ring lands in exactly one segment), the lap rings carry
    /// their laps, bosses and screw holes, and the shell's, skirt's and dome's seams are staggered.
    #[test]
    fn printed_ring_segments_fit_the_bed_and_keep_cut_outs_whole() {
        let d = RobotDesign::DEFAULT;
        let (r, _) = robot(&d);
        let whole = asm::robot_parts(&d, display_neck(&d));
        let mut seams: Vec<(String, f64)> = Vec::new();
        for g in crate::print::RINGS {
            let segs: Vec<&AsmPart> = r.parts.iter().filter(|p| p.id.strip_prefix(g.id).is_some_and(|s| s.starts_with('_'))).collect();
            let w = whole.iter().find(|p| p.id == g.id).unwrap();
            let r_out = w.size_m[0] / 2.0;
            for s in &segs {
                let span = s.sweep_deg.unwrap() + s.joints.iter().filter(|j| j.end == LapEnd::End).map(|j| j.overlap_deg).sum::<f64>();
                assert!(crate::print::chord_m(r_out, span) <= crate::print::usable_bed_m() + 1e-9, "{} does not fit the bed", s.id);
                seams.push((g.id.to_string(), s.rpy_rad[2].to_degrees() - s.sweep_deg.unwrap() / 2.0));
                if g.joint == crate::print::Joint::Lap {
                    assert_eq!(s.joints.len(), 2, "{}", s.id);
                    let n = |kind: FeatureKind, pre: &str| s.features.iter().filter(|f| f.kind == kind && f.id.starts_with(pre)).count();
                    assert_eq!(n(FeatureKind::Boss, "lap_boss"), crate::print::INSERTS_PER_SEAM as usize, "{}", s.id);
                    assert_eq!(n(FeatureKind::Hole, "lap_screw"), crate::print::INSERTS_PER_SEAM as usize, "{}", s.id);
                }
            }
            if segs.is_empty() {
                assert!(2.0 * crate::print::printed_radius(w) <= crate::print::usable_bed_m(), "{} is wider than the bed but not split", g.id);
                continue;
            }
            for f in w.features.iter().filter(|f| f.pos_m[0].hypot(f.pos_m[1]) > 0.001) {
                let holders = segs.iter().filter(|s| s.features.iter().any(|x| x.id == f.id)).count();
                assert_eq!(holders, 1, "{}'s {} is in {holders} segments", g.id, f.id);
            }
        }
        let gap = |a: &str, b: &str| {
            let (sa, sb): (Vec<f64>, Vec<f64>) = (seams.iter().filter(|s| s.0 == a).map(|s| s.1).collect(), seams.iter().filter(|s| s.0 == b).map(|s| s.1).collect());
            sa.iter().flat_map(|x| sb.iter().map(move |y| ((x - y + 540.0).rem_euclid(360.0) - 180.0).abs())).fold(f64::INFINITY, f64::min)
        };
        for (a, b) in [("skirt", "shell"), ("shell", "dome")] {
            assert!(gap(a, b) > 5.0, "{a} and {b} seams line up ({:.1}°)", gap(a, b));
        }
    }

    #[test]
    fn every_datasheet_dimension_is_indexed() {
        for dev in exp().devices {
            for p in &dev.parts {
                for dim in &p.dims {
                    assert!(!dim.source.contains("NOT INDEXED"), "{}: {} cites a number the index does not have: {}", p.id, dim.quantity, dim.source);
                }
                if let Some(id) = &p.datasheet {
                    assert!(find(id).is_some(), "{}: datasheet {id} not in the index", p.id);
                }
            }
        }
    }

    #[test]
    fn every_wire_is_a_cable_from_its_part_to_its_part() {
        let d = RobotDesign::DEFAULT;
        let (r, _) = robot(&d);
        for (i, w) in WIRES.iter().enumerate() {
            if w.to == "network" {
                continue;
            }
            assert!(r.cables.iter().any(|c| c.wire == Some(i as u32)), "wire {i} {}→{} has no cable", w.from, w.to);
        }
        for c in &r.cables {
            let a = r.parts.iter().find(|p| p.id == c.from.part).expect("from part");
            let b = r.parts.iter().find(|p| p.id == c.to.part).expect("to part");
            assert_eq!(c.route.first().unwrap().body, a.body, "{} starts off its part's body", c.id);
            assert_eq!(c.route.last().unwrap().body, b.body, "{} ends off its part's body", c.id);
            assert!(c.length_m > 0.0 && c.route.len() >= 2, "{}", c.id);
        }
    }

    #[test]
    fn head_cables_run_up_every_telescope_section() {
        let d = RobotDesign::DEFAULT;
        let (r, _) = robot(&d);
        let n = layout::neck_tubes(&d).0;
        let c = r.cables.iter().find(|c| c.to.part == "head" || c.from.part == "head").expect("a head cable");
        for k in 2..=n {
            assert!(c.route.iter().any(|w| w.body == format!("neck_{k}")), "{} misses neck_{k}", c.id);
        }
    }

    #[test]
    fn rates_come_from_the_wiring_list() {
        let (r, _) = robot(&RobotDesign::DEFAULT);
        for c in &r.cables {
            let w = &WIRES[c.wire.unwrap() as usize];
            assert_eq!(c.rate_bps.is_some(), w.rate.is_some(), "{} ({})", c.id, c.bus);
        }
    }

    #[test]
    fn the_layout_findings_are_published_as_they_are() {
        let d = RobotDesign::DEFAULT;
        let e = exp();
        for f in layout::findings(&d) {
            assert!(e.findings.iter().any(|x| x.id == f.id && x.text == f.text), "missing layout finding {}", f.id);
        }
    }

    /// TI's board coordinates land on the receiver as room.rs stands the board (board x along the
    /// part's +y, board y along +z, the top side facing +x), and the CC1312R's pin-1 mark is at pad 1.
    #[test]
    fn launchpad_packages_sit_where_ti_places_them() {
        let close = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9);
        let r0 = launchpad_turn(0.0);
        assert!(close(rotate(r0, [1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]));
        assert!(close(rotate(r0, [0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]));
        assert!(close(rotate(r0, [0.0, 0.0, 1.0]), [1.0, 0.0, 0.0]));
        // A quarter turn counter-clockwise seen from the top: the package's x along board +y.
        assert!(close(rotate(launchpad_turn(90.0), [1.0, 0.0, 0.0]), [0.0, 0.0, 1.0]));
        // The Qfn form marks pin 1 at the package's (−x, +y) corner; TI's pad 1 is U1's lower-left.
        let pin1 = rotate(launchpad_turn(90.0), [-1.0, 1.0, 0.0]);
        assert!(pin1[1] < -0.99 && pin1[2] < -0.99, "{pin1:?}");
        // The board edge's corners are the part's ±29.25 × ±59.9 mm; U1 is 7.7 mm toward the antenna end.
        let lo = launchpad_top([200.05, 176.0], 0.0);
        let hi = launchpad_top([258.55339, 295.8], 0.0);
        assert!((lo[1] + 29.25).abs() < 0.01 && (hi[1] - 29.25).abs() < 0.01);
        assert!((lo[2] + 59.9).abs() < 1e-9 && (hi[2] - 59.9).abs() < 1e-9);
        assert!((launchpad_top([229.475, 228.2], 1.0)[2] + 7.7).abs() < 1e-9);
        let size = crate::room::LAUNCHPAD_SIZE_M;
        assert!(((hi[1] - lo[1]) / 1000.0 - size[0]).abs() < 1e-4 && ((hi[2] - lo[2]) / 1000.0 - size[1]).abs() < 1e-9);
    }

    #[test]
    fn rotation_keeps_length() {
        let p = rotate([0.3, -0.7, 1.9], [0.1, 0.2, 0.3]);
        assert!((norm(p) - norm([0.1, 0.2, 0.3])).abs() < 1e-12);
    }

    #[test]
    fn the_coax_diameter_is_the_indexed_number() {
        let e = find("times-xf178").expect("times-xf178 indexed");
        let size = e.numbers.iter().find(|n| n.quantity == "size").expect("size number");
        assert!(size.value.contains(&format!("OD {:.2} mm", XF178_OD_M * 1000.0)), "{}", size.value);
        assert!(size.value.contains(&format!("minimum bend radius {:.1} mm", links::XF178_MIN_BEND_M * 1000.0)), "{}", size.value);
    }

    /// The head camera link fits its ratings as the harness routes it: both flat cables (with their slack)
    /// within the official cables, the coax as cut within GMSL2's reach and loss; and the route is the router's.
    #[test]
    fn camera_link_fits_its_ratings_as_routed() {
        let e = exp();
        let r = &e.devices[0];
        let route = camera_route(&r.cables);
        assert!(links::camera_findings(&route).is_empty(), "{:?} ({route:?})", links::camera_findings(&route));
        let coax = r.cables.iter().find(|c| c.bus.contains("GMSL2")).unwrap();
        assert_eq!(route.coax_m, coax.bom_length_m);
        // The cut length counts the rolling loop the cable takes through the neck.
        assert!(coax.bom_length_m >= coax.length_m + loop_allowance_m(&RobotDesign::DEFAULT) - 1e-9);
    }

    #[test]
    fn every_cable_has_its_real_section_and_plugs() {
        let (r, _) = robot(&RobotDesign::DEFAULT);
        for c in &r.cables {
            let w = &WIRES[c.wire.unwrap() as usize];
            let b = bus(w.bus, w.kind);
            match &c.section {
                CableSection::Round { diameter_m } if c.bus.contains("GMSL2") => {
                    assert_eq!(*diameter_m, XF178_OD_M);
                    assert_eq!(c.min_bend_m, links::XF178_MIN_BEND_M);
                }
                CableSection::Flat { width_m, .. } => assert!(c.bus.contains("CSI-2") && *width_m == FPC_WIDTH_M, "{}", c.id),
                CableSection::Round { diameter_m } => {
                    let g = b.gauge.unwrap();
                    let want = if b.conductors <= 2 { harness::pair_od_m(g) } else { harness::cable_od_m(b.conductors, g) };
                    assert!((diameter_m - want).abs() < 1e-5, "{}: Ø{diameter_m} vs {want}", c.id);
                    assert!(c.min_bend_m > *diameter_m, "{}: bend radius under the diameter", c.id);
                }
            }
            for e in [&c.from, &c.to] {
                assert!(e.plug.size_m.iter().all(|v| *v > 0.0), "{}: plug {} has no size", c.id, e.plug.kind);
            }
            assert!(c.tightest_bend_m > 0.0, "{}", c.id);
        }
    }

    #[test]
    fn cut_lengths_cover_the_route_at_full_extension() {
        let d = RobotDesign::DEFAULT;
        let (r, _) = robot(&d);
        for c in &r.cables {
            let neck = c.route.iter().any(|w| w.body == "head") && c.from.part != c.to.part;
            let floor = c.length_m + 2.0 * TERMINATION_M + if neck { loop_allowance_m(&d) + (d.neck_max - r.neck_m) * 0.99 } else { 0.0 };
            assert!(c.bom_length_m >= floor - 1e-4, "{}: cut {} under {}", c.id, c.bom_length_m, floor);
        }
    }

    #[test]
    fn grommets_and_clips_name_real_cables_and_pending_holes_are_published() {
        let e = exp();
        let r = &e.devices[0];
        let ids: Vec<&str> = r.cables.iter().map(|c| c.id.as_str()).collect();
        assert!(!r.grommets.is_empty(), "the harness crosses the upper deck somewhere");
        for g in &r.grommets {
            assert!(!g.cables.is_empty() && g.cables.iter().all(|c| ids.contains(&c.as_str())), "{}", g.id);
            assert!(g.hole_diameter_m > 0.0);
        }
        for c in &r.clips {
            assert!(!c.cables.is_empty() && c.cables.iter().all(|x| ids.contains(&x.as_str())), "{}", c.id);
        }
        let pending = r.grommets.iter().filter(|g| !g.cut_in_part).count();
        let published = e.findings.iter().any(|f| f.id == "harness-grommets-pending");
        assert_eq!(pending > 0, published);
    }

    /// A grommet whose head (heyco-strg: head Ø and overall height, split about the deck) has no deck
    /// material under it or hits a part is published, with the nearest clear centre; a clear one is not;
    /// and the check catches a head over a board.
    #[test]
    fn grommet_heads_without_room_are_published() {
        let d = RobotDesign::DEFAULT;
        let ps = layout::parts(&d, display_neck(&d));
        let blocked = layout::DECK_GROMMETS_M.iter().filter(|(c, cut)| layout::grommet_blocked(&ps, *c, layout::deck_grommet(*cut)).is_some()).count();
        let e = exp();
        let f = e.findings.iter().find(|f| f.id == "harness-grommet-heads");
        assert_eq!(blocked > 0, f.is_some());
        if let Some(f) = f {
            assert!(f.text.starts_with(&format!("{blocked} of")), "{}", f.text);
        }
        let dc = ps.iter().find(|p| p.id == "dcdc24").unwrap().solid.pos;
        assert!(layout::grommet_blocked(&ps, [dc[0], dc[1]], &layout::STRG_875_7).is_some(), "a grommet under the 24 V converter is caught");
    }

    /// The grommet holes are cut in the chassis record (layout::DECK_GROMMETS_M) for Heyco STRG grommets:
    /// every router grommet is one of them and every hole is used; the deck is within STRG's rated panel; the
    /// grommet's bore takes the router's bundle with GROMMET_BORE_MARGIN_M; and the smaller pre-terminated
    /// plug of every cable through it (the end that is pulled through) passes the bore.
    #[test]
    fn every_grommet_is_cut_and_fits_its_bundle_and_plugs() {
        let e = exp();
        let r = &e.devices[0];
        let [lo, hi] = layout::GROMMET_PANEL_M;
        assert!(layout::UPPER_DECK_THICKNESS_M >= lo - 1e-12 && layout::UPPER_DECK_THICKNESS_M <= hi + 1e-12, "the deck is outside the grommets' panel range");
        for (c, _) in layout::DECK_GROMMETS_M {
            assert!(r.grommets.iter().any(|g| (c[0] - g.pos_m[0]).hypot(c[1] - g.pos_m[1]) < 1e-6), "no cable passes the hole at {c:?}");
        }
        for g in &r.grommets {
            assert!(g.cut_in_part, "{} at {:?} is not cut in the chassis", g.id, g.pos_m);
            let (_, cut_d) = layout::DECK_GROMMETS_M
                .iter()
                .find(|(c, _)| (c[0] - g.pos_m[0]).hypot(c[1] - g.pos_m[1]) < 1e-6)
                .unwrap_or_else(|| panic!("{} at {:?} is not at a cut hole", g.id, g.pos_m));
            let part = layout::deck_grommet(*cut_d);
            // The router's hole is its bundle + 2 × (grommet wall + clearance).
            let bundle = g.hole_diameter_m - 2.0 * (harness::GROMMET_WALL_M + layout::CLEARANCE_M);
            assert!(bundle + layout::GROMMET_BORE_MARGIN_M <= part.bore_m + 1e-9, "{}: the Ø{:.1} mm bundle does not fit {}'s {:.0} mm bore", g.id, bundle * 1e3, part.part, part.bore_m * 1e3);
            let pass = part.bore_m;
            for id in &g.cables {
                let c = r.cables.iter().find(|c| &c.id == id).unwrap();
                if c.from.plug.after_routing || c.to.plug.after_routing {
                    continue;
                }
                let across = [&c.from.plug, &c.to.plug].iter().map(|p| p.size_m[1].hypot(p.size_m[2])).fold(f64::INFINITY, f64::min);
                assert!(across < pass, "{}: {}'s {:.1} mm plug does not pass {}'s {:.0} mm bore", g.id, c.id, across * 1e3, part.part, pass * 1e3);
            }
            // The shared size choice (layout::grommet_for) takes this bundle and plug in a bore no
            // larger than the cut's (a larger cut can be kept: the hole's size shapes which cables the
            // router sends through it).
            let plug = g
                .cables
                .iter()
                .filter_map(|id| r.cables.iter().find(|c| &c.id == id))
                .filter(|c| !c.from.plug.after_routing && !c.to.plug.after_routing)
                .map(|c| [&c.from.plug, &c.to.plug].iter().map(|p| p.size_m[1].hypot(p.size_m[2])).fold(f64::INFINITY, f64::min))
                .fold(0.0, f64::max);
            let need = layout::grommet_for(bundle, plug).unwrap_or_else(|| panic!("{}: no grommet takes a Ø{:.1} mm bundle and a {:.1} mm plug", g.id, bundle * 1e3, plug * 1e3));
            assert!(need.bore_m <= part.bore_m + 1e-12, "{}: needs {}, cut for {}", g.id, need.part, part.part);
        }
        assert!(r.grommets.iter().any(|g| g.cables.iter().any(|id| r.cables.iter().any(|c| &c.id == id && c.bus.contains("GMSL2")))), "the coax passes a grommet");
    }

    /// Every feature id names one feature of its part, in every device: a cable, a dimension or
    /// the CAD that names a feature gets that one, never another of the same name.
    #[test]
    fn every_feature_id_is_unique_in_its_part() {
        for dev in exp().devices {
            for p in &dev.parts {
                let mut seen = std::collections::BTreeSet::new();
                for f in &p.features {
                    assert!(seen.insert(f.id.as_str()), "{}/{}: two features are named {}", dev.id, p.id, f.id);
                }
            }
        }
    }

    /// A pack's BMS sits inside the pack's bought box: every cable from it to the rest of the robot
    /// leaves through its own hole of one of the pack's HUMMEL glands (layout::PACK_GLANDS), a hole
    /// that seals it, in a wall the gland's thread takes, so no entry is left open (the cells-to-BMS
    /// cable stays inside); the glands stand on the pack as published features; no cable touches a
    /// pack's box, a gland or a printed ring's lap boss.
    #[test]
    fn the_bms_cables_leave_their_packs_through_their_glands() {
        let e = exp();
        let r = &e.devices[0];
        let lay = layout::parts(&RobotDesign::DEFAULT, r.neck_m);
        let dist = |a: [f64; 3], b: [f64; 3]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        assert!(layout::gland_takes_wall(layout::PACK_WALL_M));
        for (pack, bms) in [("battery_a", "bms_a"), ("battery_b", "bms_b")] {
            assert!(!e.findings.iter().any(|f| f.id == format!("harness-entries-{pack}")), "an entry is open in {pack}");
            let part = r.parts.iter().find(|p| p.id == pack).unwrap();
            assert_eq!(part.features.iter().filter(|f| f.kind == FeatureKind::Boss && f.id.starts_with("gland_")).count(), layout::PACK_GLANDS.len());
            assert_eq!(part.features.iter().filter(|f| f.kind == FeatureKind::Cutout && f.id.starts_with("gland_hole_")).count(), layout::PACK_GLANDS.len());
            let solid = lay.iter().find(|p| p.id == pack).unwrap().solid;
            let places = layout::pack_gland_places(&solid);
            let holes: Vec<(f64, [f64; 3])> = places
                .iter()
                .flat_map(|(g, c, _)| g.holes_m.iter().zip(layout::gland_hole_offsets(g.holes_m)).map(move |(&h, o)| (h, [c[0], c[1] + o[0], c[2] + o[1]])))
                .collect();
            let leaving: Vec<&AsmCable> = r.cables.iter().filter(|c| (c.from.part == bms) != (c.to.part == bms) && c.from.part != pack && c.to.part != pack).collect();
            assert_eq!(leaving.len(), holes.len(), "a hole for each cable leaving {pack}");
            let face_x = places[0].1[0];
            let mut used = std::collections::BTreeSet::new();
            for c in leaving {
                let CableSection::Round { diameter_m: d } = c.section else { panic!("{} is not round", c.id) };
                let pts: Vec<[f64; 3]> = c.route.iter().filter(|w| w.body == "base").map(|w| w.pos_m).collect();
                // Where it crosses the wall's outer face by the glands (it may cross that plane elsewhere too).
                let at = pts
                    .windows(2)
                    .filter_map(|w| {
                        ((w[0][0] - face_x) * (w[1][0] - face_x) <= 0.0 && w[0][0] != w[1][0]).then(|| {
                            let t = (face_x - w[0][0]) / (w[1][0] - w[0][0]);
                            [face_x, w[0][1] + t * (w[1][1] - w[0][1]), w[0][2] + t * (w[1][2] - w[0][2])]
                        })
                    })
                    .min_by(|a, b| {
                        let near = |q: [f64; 3]| holes.iter().map(|h| dist(h.1, q)).fold(f64::INFINITY, f64::min);
                        near(*a).total_cmp(&near(*b))
                    })
                    .unwrap_or_else(|| panic!("{} does not cross {pack}'s wall", c.id));
                let (k, &(h, centre)) = holes.iter().enumerate().min_by(|a, b| dist(a.1 .1, at).total_cmp(&dist(b.1 .1, at))).unwrap();
                assert!(dist(centre, at) + d / 2.0 <= h / 2.0 + 2e-4, "{} crosses {pack}'s wall {:.2} mm off its hole's centre", c.id, dist(centre, at) * 1e3);
                assert!(layout::gland_hole_takes(h, d), "{} (Ø{:.2} mm) in a {:.1} mm hole", c.id, d * 1e3, h * 1e3);
                assert!(used.insert(k), "two cables in one hole of {pack}");
            }
            assert!(!e.findings.iter().any(|f| f.id == format!("harness-touches-{pack}")), "a cable touches {pack}");
        }
        for id in [harness::LAP_BOSS, harness::PACK_GLAND] {
            assert!(!e.findings.iter().any(|f| f.id == format!("harness-touches-{id}")), "a cable touches a {id}");
        }
    }

    /// The assembly check finds no clash: no two parts overlap, no cable runs through a part, a
    /// grommet's body or another cable, and every deck crossing has its grommet's head room.
    #[test]
    fn the_assembly_check_reports_no_clash() {
        let clashes: Vec<(String, String)> = exp().findings.into_iter().filter(|f| f.severity == FindingSeverity::Clash).map(|f| (f.id, f.text)).collect();
        assert!(clashes.is_empty(), "{clashes:?}");
    }

    /// A line without a signalling rate says what it is (from its datasheets); nothing reads as a placeholder.
    #[test]
    fn every_line_without_a_rate_says_what_it_is() {
        for dev in exp().devices {
            for c in &dev.cables {
                assert!(c.rate_bps.is_some() || c.signal.is_some(), "{}/{} ({}) says nothing", dev.id, c.id, c.bus);
                let text = serde_json::to_string(c).unwrap();
                assert!(!text.contains("not specified") && !text.contains("not rated"), "{}/{}: a placeholder", dev.id, c.id);
                if let Some(s) = &c.signal {
                    // Every number in the short summary is in the datasheet reading it shortens.
                    for tok in s.summary.split(|ch: char| !(ch.is_ascii_digit() || ch == '.')).filter(|t| t.chars().any(|ch| ch.is_ascii_digit())) {
                        let tok = tok.trim_matches('.');
                        assert!(s.detail.contains(tok), "{}/{}: '{}' not in '{}'", dev.id, c.id, tok, s.detail);
                    }
                    assert!(!s.source.is_empty());
                }
            }
        }
    }

    #[test]
    fn the_relay_supply_power_is_the_indexed_number() {
        assert!(ix("omron-g9se", "supply").0.contains(&format!("{G9SE_SUPPLY_MAX_W:.0} W max")));
    }

    /// A supply carries its source's voltage: the pack's, or the converter's rail (never the pack by default).
    #[test]
    fn supplies_carry_their_sources_voltage() {
        let d = RobotDesign::DEFAULT;
        let (r, _) = robot(&d);
        for c in r.cables.iter().filter(|c| c.kind == CableKind::Power) {
            let w = &WIRES[c.wire.unwrap() as usize];
            if let Some((v, _)) = rail_v(w.from) {
                let want = if w.to == "brakes" { BRAKE_COIL_V * d.brake_hold_ratio } else { v };
                assert_eq!(c.voltage_v, Some(want), "{} from {}", c.id, w.from);
            }
        }
        // The brake coil current is on the coil cable, not on the GIO enable line.
        assert!(r.cables.iter().filter(|c| c.bus.contains("GIO enable")).all(|c| c.current_a.is_none()));
        assert!(r.cables.iter().filter(|c| c.bus.contains("brake coils")).all(|c| c.current_a.is_some()));
    }

    /// Every pair the crossing rule finds is published; none is hidden.
    #[test]
    fn crossings_are_published_as_found() {
        let e = exp();
        let r = &e.devices[0];
        let lay = layout::parts(&RobotDesign::DEFAULT, r.neck_m);
        let base: Vec<Vec<[f64; 3]>> = r
            .cables
            .iter()
            .map(|c| harness::crossing_route(&c.route.iter().filter(|w| w.body == "base").map(|w| w.pos_m).collect::<Vec<_>>(), [c.from.part.as_str(), c.to.part.as_str()], &lay))
            .collect();
        let tube: Vec<f64> = r.cables.iter().map(|c| match c.section {
            CableSection::Round { diameter_m } => diameter_m / 2.0,
            CableSection::Flat { thickness_m, .. } => thickness_m / 2.0,
        }).collect();
        let found = harness::crossings(&base, &tube);
        let f = e.findings.iter().find(|f| f.id == "harness-crossings");
        assert_eq!(found.is_empty(), f.is_none());
        if let Some(f) = f {
            for (a, b, _) in &found {
                assert!(f.text.contains(&format!("{}/{}", r.cables[*a].id, r.cables[*b].id)), "{}/{} not published", r.cables[*a].id, r.cables[*b].id);
            }
        }
    }
}
