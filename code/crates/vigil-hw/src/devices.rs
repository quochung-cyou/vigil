//! The devices as products: what each is registered as (its model), the
//! chips it runs on, and the ceiling radar's lens. One record per device,
//! read by vigil-world's device specs (and so every new recording), by the
//! cloud's device registry and by the website's hardware export.
//!
//! The rule for chips: what runs today is the product; a production SoC
//! that is not built or measured is a planned row with its reason, and no
//! number on the site comes from it. Every fact names its official source.

use vigil_contract::DeviceKind;

/// Whether a chip is what the device runs today or a planned replacement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipState {
    Product,
    /// Not built or measured; the reason it is listed.
    Planned { reason: &'static str },
}

#[derive(Clone, Copy, Debug)]
pub struct Chip {
    pub role: &'static str,
    pub part: &'static str,
    pub vendor: &'static str,
    pub os: &'static str,
    /// Short facts, each with its official source.
    pub facts: &'static [&'static str],
    pub state: ChipState,
}

#[derive(Clone, Copy, Debug)]
pub struct Device {
    /// The id recordings and the cloud use for this device.
    pub id: &'static str,
    pub kind: DeviceKind,
    pub name: &'static str,
    /// What the factory registers the device as.
    pub model: &'static str,
    pub chips: &'static [Chip],
}

// Acconeer's own reference lenses (the LH132 holder on the XE125, with its
// hyperbolic and Fresnel-zone lenses at two heights and its flat cover) are
// not modelled as parts: their measured loop gain and beam widths are
// published only in a guide marked "PROPRIETARY AND CONFIDENTIAL", and no
// source whose terms allow their use gives them (docs.acconeer.com, the
// Acconeer GitHub documentation under the Clear BSD licence, and the public
// datasheets and product briefs have none). The ceiling radar's lens is the
// aperture model below; a real part waits for our own measurement or
// Acconeer's permission [unmodelled].

/// A radar lens: the aperture model's inputs (the beam itself is computed
/// in vigil-world's radar_link from these).
#[derive(Clone, Copy, Debug)]
pub struct Lens {
    pub diameter_m: f64,
    /// Aperture efficiency, a model value [M].
    pub aperture_efficiency: f64,
    pub source: &'static str,
}

/// The ceiling radar unit: a device of its own (on a cable to the room node)
/// plus the lens the beam is computed from.
#[derive(Clone, Copy, Debug)]
pub struct RadarUnit {
    pub device: Device,
    pub sensor: &'static str,
    /// The module that carries the sensor and bridges its frames to the room node.
    pub module: &'static str,
    pub lens: Lens,
}

const PLANNED_SOC: &str = "a QNX-supported vision SoC with on-chip accelerators, a candidate for production; not built or measured, so no number on the site comes from it";

const PI5: Chip = Chip {
    role: "Main computer",
    part: "Raspberry Pi 5 8 GB",
    vendor: "Raspberry Pi",
    os: "QNX OS 8.0 (QNX Everywhere, experimental BSP)",
    facts: &["4x Cortex-A76 at 2.4 GHz (raspberrypi.com product brief)", "perception runs here on the CPU, INT8 in tract (crate vigil-perception)"],
    state: ChipState::Product,
};

pub const ROOM_NODE: Device = Device {
    id: "ceiling-node-1",
    kind: DeviceKind::RoomNode,
    name: "Ceiling node (bedroom)",
    model: "Vigil Room Node · Raspberry Pi 5 8 GB, Camera Module 3 Wide NoIR, TI CC1312R E-Call receiver",
    chips: &[
        Chip { facts: &["4x Cortex-A76 at 2.4 GHz (raspberrypi.com product brief)", "perception runs here on the CPU, INT8 in tract (crate vigil-perception)", "Camera Module 3 tested in the QNX quick-start image (qnx.com docs)"], ..PI5 },
        Chip {
            role: "E-Call receiver",
            part: "TI CC1312R (LAUNCHXL-CC1312R1)",
            vendor: "Texas Instruments",
            os: "receiver firmware, UART to the main computer",
            facts: &["Sub-1 GHz wireless MCU, VQFN48 7.00 × 7.00 mm (ti.com CC1312R datasheet)"],
            state: ChipState::Product,
        },
        Chip {
            role: "Vision SoC",
            part: "TDA4VM (J721E)",
            vendor: "Texas Instruments",
            os: "QNX OS 8.0 (TI PROCESSOR-SDK-QNX-J721E)",
            facts: &[
                "2x Arm Cortex-A72 at 2.0 GHz (ti.com/product/TDA4VM)",
                "MMA up to 8 TOPS, 8-bit (ti.com/product/TDA4VM)",
                "VPAC with ISP (ti.com/product/TDA4VM)",
                "MCU island IEC 61508 up to SIL 3 by TÜV SÜD (ti.com/product/TDA4VM)",
            ],
            state: ChipState::Planned { reason: PLANNED_SOC },
        },
    ],
};

pub const ROBOT: Device = Device {
    id: "robot",
    kind: DeviceKind::Robot,
    name: "Care robot",
    model: "Vigil Robot · Raspberry Pi 5 8 GB + TI TMS570LC4357, RPLIDAR C1, RealSense D435, A121 head radar",
    chips: &[
        PI5,
        Chip {
            role: "Safety controller",
            part: "TMS570LC4357",
            vendor: "Texas Instruments",
            os: "Safety RTOS (motor enable, speed and force limits, watchdog)",
            facts: &["Lockstep Cortex-R5F, 300 MHz; TÜV SÜD: capable of IEC 61508 SIL 3 (ti.com/product/TMS570LC4357)"],
            state: ChipState::Product,
        },
        Chip {
            role: "Main computer",
            part: "TDA4VH-Q1 (J784S4)",
            vendor: "Texas Instruments",
            os: "QNX OS 8.0 (TI PROCESSOR-SDK-QNX-J784S4)",
            facts: &[
                "8x Arm Cortex-A72 at 2.0 GHz (ti.com/product/TDA4VH-Q1)",
                "Deep-learning accelerators up to 32 TOPS, 8-bit (ti.com/product/TDA4VH-Q1)",
                "TIDL on C7x in QNX+RTOS mode (TI vision_apps docs)",
                "ASIL D / SIL 3 MCU domain (ti.com/product/TDA4VH-Q1)",
            ],
            state: ChipState::Planned { reason: PLANNED_SOC },
        },
    ],
};

pub const GATEWAY: Device = Device {
    id: "gateway",
    kind: DeviceKind::Gateway,
    name: "Site gateway",
    model: "Vigil Gateway · Raspberry Pi 5 8 GB on QNX 8.0 (vigil-nodes gateway)",
    chips: &[Chip {
        role: "Gateway computer",
        part: "Raspberry Pi 5 8 GB",
        vendor: "Raspberry Pi",
        os: "QNX OS 8.0 (QNX Everywhere, experimental BSP)",
        facts: &["4x Cortex-A76 at 2.4 GHz (raspberrypi.com product brief)"],
        state: ChipState::Product,
    }],
};

/// The ceiling radar unit above the bed (lens chosen by the vitals coverage study).
pub const CEILING_RADAR: RadarUnit = RadarUnit {
    device: Device {
        id: "ceiling-radar",
        kind: DeviceKind::CeilingRadar,
        name: "Ceiling radar (above the bed)",
        model: "Vigil Ceiling Radar · Acconeer A121 + 20 mm lens on an Acconeer XM125, cabled to the room node",
        chips: &[
            Chip {
                role: "Breathing radar",
                part: "Acconeer A121 + 20 mm lens",
                vendor: "Acconeer",
                os: "SPI peripheral of the module's MCU",
                facts: &["57-64 GHz pulsed coherent radar, 60.5 GHz carrier (Acconeer A121 datasheet v1.8)", "Base RLG profile 3: 19 dB at 25 °C (datasheet Table 11)"],
                state: ChipState::Product,
            },
            Chip {
                role: "Radar bridge",
                part: "STM32L431CBY6 on the Acconeer XM125",
                vendor: "Acconeer / STMicroelectronics",
                os: "Acconeer Exploration Server firmware: drives the A121 and streams its raw IQ over UART to the room node",
                facts: &["Cortex-M4 at 80 MHz, 128 kB flash, 64 kB RAM (Acconeer XM125 datasheet)", "per-frame tick and quality flags in the protocol (Acconeer exptool a121 API)"],
                state: ChipState::Product,
            },
        ],
    },
    sensor: "Acconeer A121",
    module: "Acconeer XM125",
    lens: Lens {
        diameter_m: 0.020,
        aperture_efficiency: 0.5,
        source: "vigil-vitals coverage study: highest 5th-percentile chest SNR over drawn lying positions (20 mm: 14.5 dB, 30 mm: 13.0 dB); efficiency [M]",
    },
};

/// The E-Call pendant (its cell and vibration motor are not chosen yet: DEVICES; its enclosure is a
/// printed ASA design, vigil-hw assembly `pendant`).
pub const PENDANT: Device = Device {
    id: "pendant",
    kind: DeviceKind::Pendant,
    name: "E-Call pendant",
    model: "Vigil E-Call Pendant · TI CC1312R",
    chips: &[Chip {
        role: "Radio MCU",
        part: "TI CC1312R (on its LaunchPad until the pendant board is laid out)",
        vendor: "Texas Instruments",
        os: "pendant firmware",
        facts: &["Sub-1 GHz wireless MCU, VQFN48 7.00 × 7.00 mm (ti.com CC1312R datasheet)"],
        state: ChipState::Product,
    }],
};

/// Every device record, in display order.
pub const DEVICES: &[Device] = &[ROOM_NODE, CEILING_RADAR.device, ROBOT, GATEWAY, PENDANT];

impl Chip {
    /// The chip's role as shown: a planned chip says so.
    pub fn shown_role(&self) -> String {
        match self.state {
            ChipState::Product => self.role.to_string(),
            ChipState::Planned { .. } => format!("{} (planned)", self.role),
        }
    }

    pub fn view(&self) -> vigil_contract::HwChip {
        vigil_contract::HwChip {
            role: self.shown_role(),
            part: self.part.into(),
            vendor: self.vendor.into(),
            os: self.os.into(),
            facts: self.facts.iter().map(|f| f.to_string()).collect(),
            planned: match self.state {
                ChipState::Product => None,
                ChipState::Planned { reason } => Some(reason.into()),
            },
        }
    }
}

/// The device records as the hardware export publishes them.
pub fn views() -> Vec<vigil_contract::HwDevice> {
    DEVICES
        .iter()
        .map(|d| vigil_contract::HwDevice { id: d.id.into(), name: d.name.into(), kind: d.kind, model: d.model.into(), chips: d.chips.iter().map(Chip::view).collect() })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every device has a product chip, and every planned chip says why it
    /// is listed; the published view keeps the state.
    #[test]
    fn product_is_what_runs_and_planned_rows_give_a_reason() {
        for d in DEVICES {
            let product: Vec<&Chip> = d.chips.iter().filter(|c| c.state == ChipState::Product).collect();
            assert!(!product.is_empty(), "{} has no product chip", d.id);
            for c in d.chips {
                if let ChipState::Planned { reason } = c.state {
                    assert!(!reason.is_empty(), "{} {}: planned without a reason", d.id, c.part);
                }
                for f in c.facts {
                    assert!(f.contains('(') && f.contains(')'), "{} {}: fact without a source: {f}", d.id, c.part);
                }
            }
        }
        assert!(ROOM_NODE.chips.iter().any(|c| c.part.starts_with("Raspberry Pi 5") && c.state == ChipState::Product));
        assert!(ROOM_NODE.chips.iter().any(|c| c.part.starts_with("TDA4VM") && c.state != ChipState::Product));
        assert!(ROBOT.chips.iter().any(|c| c.part.starts_with("TDA4VH") && c.state != ChipState::Product));
    }

    /// No device claims an accelerator it does not use.
    #[test]
    fn no_model_or_chip_names_an_unused_accelerator() {
        for d in DEVICES {
            assert!(!d.model.contains("Hailo"), "{}", d.model);
            assert!(d.chips.iter().all(|c| !c.part.contains("Hailo") && c.facts.iter().all(|f| !f.contains("Hailo"))), "{}", d.id);
        }
    }
}
