//! The 3D assembly of the hardware, as published to the website and read by
//! the CAD pipeline: every part as a dimensioned body placed where the design
//! puts it (with its supply, cut-outs, mass and material), every cable routed
//! through the chassis with its bus, conductors and rated rate or current,
//! and every sensor's field of view. Written by `vigil_robot_files --web-out`
//! (crate vigil-hw) from the design source, the structured wiring list, the
//! power budget and the datasheet index. Every dimension and rate carries
//! where it comes from.

use crate::hardware::NumberTag;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssemblyExport {
    /// "vigil-assembly/1".
    pub schema: String,
    pub generator: String,
    pub devices: Vec<DeviceAssembly>,
    /// Design questions the assembly check found (clashes, cable lengths,
    /// unspecified rates); shown on the page, never hidden.
    pub findings: Vec<AssemblyFinding>,
    /// The printer the printed parts are designed for (vigil-hw print.rs): its bed (x, y, z, m),
    /// the margin kept at each bed edge (m), and its source. The CAD's print check reads these.
    pub print_bed_m: [f64; 3],
    pub print_bed_margin_m: f64,
    pub print_bed_source: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DeviceAssembly {
    /// "robot", "room-node", "pendant".
    pub id: String,
    pub label: String,
    /// Frame the poses are in, e.g. "robot frame: x forward, y left, z up, origin on the floor under the base centre".
    pub frame: String,
    /// Neck extension the head poses assume (robot only), metres.
    pub neck_m: f64,
    /// Rigid bodies: where each body's frame sits at `neck_m`.
    pub bodies: Vec<AsmBody>,
    pub parts: Vec<AsmPart>,
    pub cables: Vec<AsmCable>,
    /// The harness's clips and grommets (where bundles are held and pass through plates).
    pub clips: Vec<AsmClip>,
    pub grommets: Vec<AsmGrommet>,
    pub fields: Vec<AsmField>,
}

/// A rigid body's frame origin in the device frame at the published neck
/// extension. A body rises by neck_travel × (neck − neck_m): 0 for the base
/// and anything fixed to it, 1 for the head, and each telescope section its
/// share of the stroke.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AsmBody {
    pub id: String,
    pub origin_m: [f64; 3],
    pub neck_travel: f64,
}

/// Where a part comes from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum PartSupply {
    /// Bought: modelled from the vendor's official drawing (datasheet index id
    /// and figure), or a budget envelope until that drawing is indexed.
    Bought { drawing: String },
    /// Made by us.
    Made { process: MakeProcess },
}

/// How a part we make is made; print checks (bed, wall, overhang) apply to `Print`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum MakeProcess {
    Print { material: String },
    LaserCut {
        material: String,
        #[serde(rename = "thicknessM")]
        thickness_m: f64,
    },
    Cnc { material: String },
}

/// How a part is drawn; the size is its datasheet (or budget) envelope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum PartModel {
    Board,
    Hat,
    Module,
    Lidar,
    DepthCamera,
    CameraModule,
    RadarChip,
    CellPack,
    Motor,
    /// Spring-applied holding brake on a drive-wheel axle.
    Brake,
    Wheel,
    Caster,
    /// The housing a caster is bolted into (stem bore and mounting flange).
    CasterHousing,
    /// A DIN-rail or PCB safety relay module.
    Relay,
    EStop,
    BumperBand,
    BumperSwitch,
    TofSensor,
    LedRing,
    IrLed,
    MicArray,
    Speaker,
    Neck,
    Head,
    Shell,
    Dome,
    Plate,
    Ballast,
    Enclosure,
    Lens,
    Dock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum AsmShape {
    /// Box; size = [x, y, z].
    Box,
    /// Cylinder with its axis along the part's z; size = [diameter, diameter, height].
    CylinderZ,
    /// Cylinder with its axis along the part's y; size = [diameter, length, diameter].
    CylinderY,
    /// Open cylindrical band, axis z; size = [outer diameter, outer diameter, height].
    Band,
    Sphere,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum FeatureKind {
    Hole,
    Connector,
    Header,
    Lens,
    Window,
    Chip,
    Emitter,
    /// A battery cell; size = [length, diameter, diameter], axis along x.
    Cell,
    /// Material removed from the part (wheel well, caster hole, neck bore,
    /// window band): `shape` and `size_m` give its outline, `depth_m` how deep
    /// it goes from the face it starts on (None: through).
    Cutout,
    /// A cylinder standing on a face (size [d, d, h]), its axis along the feature's z after
    /// `rpy_rad`; its insert or screw hole is a separate Hole feature.
    Boss,
}

/// Which edge of a round part's segment a lap is on: Start = −sweep/2, End = +sweep/2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum LapEnd {
    Start,
    End,
}

/// Which half of the wall a lap keeps (End: the tongue past the seam) or removes (Start: the
/// rebate the neighbour's tongue fits in).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum LapSide {
    Inner,
    Outer,
}

/// A lap joint at one edge of a segment: the End edge's tongue extends `overlap_deg` past the
/// edge at `depth_fraction` of the wall on `side`; the Start edge loses the same from its side.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AsmLap {
    pub end: LapEnd,
    pub overlap_deg: f64,
    pub depth_fraction: f64,
    pub side: LapSide,
    /// The wall the lap steps (m).
    pub wall_m: f64,
    pub tag: NumberTag,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AsmFeature {
    pub kind: FeatureKind,
    pub id: String,
    /// Centre in the part frame (origin at the envelope centre), metres.
    pub pos_m: [f64; 3],
    pub size_m: [f64; 3],
    /// Outline of a Cutout (None for the other kinds, drawn by kind).
    pub shape: Option<AsmShape>,
    /// Depth of a Cutout from its face (None: through, or not a cut-out).
    pub depth_m: Option<f64>,
    pub tag: NumberTag,
    pub source: String,
    /// Turn of the feature about its own centre `pos_m` in the part frame
    /// (R = Rz·Ry·Rx, as AsmPart.rpy_rad), applied before the part's own
    /// rotation; absent or zero: axis-aligned (a 45° chamfer cut, a tilted bezel).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rpy_rad: Option<[f64; 3]>,
    /// What the feature is, where its record names it ("SoC: Broadcom BCM2712, 4× Arm
    /// Cortex-A76 at 2.4 GHz"); a reader shows its id otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub label: Option<String>,
    /// How a chip or connector is built, where its record says (the CAD draws it in that
    /// form inside `size_m`); absent: drawn as its envelope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub form: Option<FeatureForm>,
    /// How a connector or header mates, on every feature a cable can end on: a unit vector in
    /// the part frame out of the connector toward where its plug or cable comes from (vigil-hw
    /// `assembly::mate`, the one rule). The harness leads a cable out along it; the CAD opens a
    /// jack's face on it. Absent: not a mating connector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mate: Option<[f64; 3]>,
}

/// The build of a chip package or a board connector. Thickness is along the feature's z; a
/// jack opens on its side that the feature's `mate` points out of (the board edge it sits on).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum FeatureForm {
    /// A flip-chip die on an organic substrate under a metal lid (a SoC); the lid lifts off.
    LiddedFlipChip,
    /// A moulded ball-grid-array package.
    Bga,
    /// A quad flat no-lead package: pads along its four edges.
    Qfn,
    /// A metal shield can over a module.
    ShieldCan,
    UsbC,
    MicroHdmi,
    MicroUsb,
    /// Two USB-A ports, one above the other.
    UsbStack,
    Rj45,
    DcJack,
    /// Square pins at 2.54 mm on a plastic base.
    PinHeader,
    /// A flat-flex (camera / display) connector: housing and latch.
    FpcConnector,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AsmDim {
    pub quantity: String,
    pub value_mm: f64,
    pub tag: NumberTag,
    /// Datasheet id and location, or the design rule.
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AsmPart {
    pub id: String,
    pub label: String,
    /// Node id in the structured wiring list, when the part is one.
    pub node: Option<String>,
    pub model: PartModel,
    /// Rigid body it rides on: "base", "neck", "head", "left_wheel", "right_wheel", "caster_N", or "device".
    pub body: String,
    /// Envelope centre and orientation (roll, pitch, yaw) in the body's frame; see DeviceAssembly.frame.
    pub pos_m: [f64; 3],
    pub rpy_rad: [f64; 3],
    pub shape: AsmShape,
    pub size_m: [f64; 3],
    /// Angular extent (degrees) of a segment of a round part (Band, CylinderZ, Dome):
    /// the segment spans ±sweep/2 about the part's +x. None: the whole circle.
    pub sweep_deg: Option<f64>,
    /// The laps at a segment's edges (empty: no lap).
    #[serde(default)]
    pub joints: Vec<AsmLap>,
    pub features: Vec<AsmFeature>,
    pub dims: Vec<AsmDim>,
    /// Weakest tag among the envelope's dimensions.
    pub tag: NumberTag,
    pub datasheet: Option<String>,
    pub supply: PartSupply,
    /// Mass (kg) when the design or a datasheet gives it; the mass model reads the same record.
    pub mass_kg: Option<f64>,
    pub material: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum CableKind {
    Power,
    Data,
    Safety,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AsmEnd {
    pub part: String,
    pub connector: String,
    /// What terminates the cable here, drawn at its envelope.
    pub plug: AsmPlug,
}

/// A point of a cable route on a body (head points move with the neck).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AsmWaypoint {
    pub body: String,
    pub pos_m: [f64; 3],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AsmCable {
    pub id: String,
    /// Index of the row in the structured wiring list it implements.
    pub wire: Option<u32>,
    pub from: AsmEnd,
    pub to: AsmEnd,
    pub bus: String,
    pub kind: CableKind,
    pub conductors: u32,
    pub gauge_awg: Option<u32>,
    /// Harness colour, CSS hex.
    pub colour: String,
    /// Rated signalling rate of the bus, bit/s; None when the design does not specify it.
    pub rate_bps: Option<f64>,
    pub rate_tag: Option<NumberTag>,
    pub rate_source: Option<String>,
    /// What the line is when a signalling rate does not apply (a discrete, analog or
    /// supply line), from its datasheets; None for a data link with a rate.
    pub signal: Option<AsmSignal>,
    /// Current the cable carries awake, amperes (power cables).
    pub current_a: Option<f64>,
    pub voltage_v: Option<f64>,
    pub current_source: Option<String>,
    /// The routed path at the published neck extension, its bends rounded to the cable's
    /// bend radius where the space allows (points sampled along each bend).
    pub route: Vec<AsmWaypoint>,
    /// Length along the route at the published neck extension, metres.
    pub length_m: f64,
    pub source: String,
    /// The cable's cross-section, drawn and swept at its real size.
    pub section: CableSection,
    pub section_source: String,
    /// Minimum bend radius (m) and where it comes from.
    pub min_bend_m: f64,
    pub bend_source: String,
    /// Tightest bend radius on the routed path (m); under `min_bend_m` it is a finding.
    pub tightest_bend_m: f64,
    /// Length to cut: the routed length at the neck's full extension, the service loop
    /// where the cable runs through the neck, and the termination allowance (m).
    pub bom_length_m: f64,
    pub bom_source: String,
}

/// A clip holding a bundle of cables: a tie mount fixed to a part's surface,
/// or a tie around the bundle alone where no surface is near.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AsmClip {
    pub id: String,
    pub body: String,
    pub pos_m: [f64; 3],
    /// Unit direction of the bundle through the clip (body frame).
    pub axis: [f64; 3],
    /// Outward normal of the surface it is fixed to (body frame); None for a tie.
    pub mount_normal: Option<[f64; 3]>,
    /// Part the mount is fixed to; None for a tie around the bundle only.
    pub mount: Option<String>,
    pub cables: Vec<String>,
    pub bundle_diameter_m: f64,
    pub kind: String,
    pub tag: NumberTag,
    pub source: String,
}

/// A grommeted hole a bundle passes through (a deck or plate).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AsmGrommet {
    pub id: String,
    /// The part the hole is in.
    pub part: String,
    pub body: String,
    pub pos_m: [f64; 3],
    /// Unit axis of the hole (body frame).
    pub axis: [f64; 3],
    pub hole_diameter_m: f64,
    pub cables: Vec<String>,
    /// Whether the part's record already has this hole as a cut-out.
    pub cut_in_part: bool,
    pub tag: NumberTag,
    pub source: String,
}

/// A cable's cross-section.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum CableSection {
    /// A round cable or bundle of outer diameter `diameter_m`.
    Round {
        #[serde(rename = "diameterM")]
        diameter_m: f64,
    },
    /// A flat cable (FPC) of width × thickness.
    Flat {
        #[serde(rename = "widthM")]
        width_m: f64,
        #[serde(rename = "thicknessM")]
        thickness_m: f64,
    },
}

/// A line that has no signalling rate, as it is: "24 V STO, 2 channels, ≤ 10 ms", "3.3 V logic",
/// "12-bit ADC, 0.6 µs", "15.0-25.2 V pack" (`summary`, short), with the full reading (`detail`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AsmSignal {
    pub summary: String,
    pub detail: String,
    pub tag: NumberTag,
    /// Datasheet ids and locations of every number in it.
    pub source: String,
}

/// The plug at one end of a cable: what it is and its envelope [length along the cable, width, height] (m).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AsmPlug {
    pub kind: String,
    pub size_m: [f64; 3],
    /// A crimp housing (or ferrules) fitted after the cable is pulled through the
    /// chassis; false for a moulded or pre-terminated plug that must pass every hole.
    pub after_routing: bool,
    pub tag: NumberTag,
    pub source: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum FieldKind {
    /// 360° scan plane at the origin's height.
    Plane,
    /// Rectangular frustum: h/v field of view about the axis.
    Frustum,
    /// Circular cone with the given full angle (h_fov).
    Cone,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AsmField {
    pub id: String,
    pub part: String,
    pub label: String,
    pub kind: FieldKind,
    pub body: String,
    pub origin_m: [f64; 3],
    /// Unit view axis in the body frame.
    pub axis: [f64; 3],
    pub h_fov_deg: f64,
    pub v_fov_deg: f64,
    pub range_m: f64,
    pub tag: NumberTag,
    pub source: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum FindingSeverity {
    /// Two parts occupy the same space or a cable cannot reach.
    Clash,
    /// A number the design must still choose.
    Open,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssemblyFinding {
    pub id: String,
    pub severity: FindingSeverity,
    pub text: String,
    pub parts: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The JSON the web and the CAD pipeline read: tagged by "type", camelCase.
    #[test]
    fn supply_is_tagged_for_its_readers() {
        let s = PartSupply::Made {
            process: MakeProcess::LaserCut { material: "5052-H32 aluminium".into(), thickness_m: 0.003 },
        };
        let j = serde_json::to_value(&s).unwrap();
        assert_eq!(
            j,
            serde_json::json!({"type": "made", "process": {"type": "laserCut", "material": "5052-H32 aluminium", "thicknessM": 0.003}})
        );
        assert_eq!(serde_json::from_value::<PartSupply>(j).unwrap(), s);
        let b = serde_json::to_value(PartSupply::Bought { drawing: "rpi5-mech: drawing".into() }).unwrap();
        assert_eq!(b, serde_json::json!({"type": "bought", "drawing": "rpi5-mech: drawing"}));
    }

    /// The tube the web sweeps and the CAD pipeline solidifies reads this shape.
    #[test]
    fn cable_section_is_tagged_for_its_readers() {
        let r = serde_json::to_value(CableSection::Round { diameter_m: 0.00305 }).unwrap();
        assert_eq!(r, serde_json::json!({"type": "round", "diameterM": 0.00305}));
        let f = CableSection::Flat { width_m: 0.016, thickness_m: 0.0002 };
        let j = serde_json::to_value(&f).unwrap();
        assert_eq!(j, serde_json::json!({"type": "flat", "widthM": 0.016, "thicknessM": 0.0002}));
        assert_eq!(serde_json::from_value::<CableSection>(j).unwrap(), f);
    }
}
