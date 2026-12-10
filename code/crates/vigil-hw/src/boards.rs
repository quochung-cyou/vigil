//! Boards and modules from their vendors' drawings: envelope, mounting
//! holes, connectors and chips, as assembly features in the part frame
//! (origin at the envelope centre, x along the drawing's horizontal, y
//! along its vertical, z up from the board). Drawing positions are given
//! from the drawing's lower-left corner and converted here. Every number
//! cites its document; envelope heights the drawings do not give are [D].

use vigil_contract::{AsmDim, AsmFeature, FeatureForm, FeatureKind, NumberTag, PartModel};

/// A board or module record.
#[derive(Clone, Debug)]
pub struct Board {
    pub model: PartModel,
    /// Envelope [x, y, z], metres.
    pub size_m: [f64; 3],
    pub datasheet: Option<&'static str>,
    pub drawing: &'static str,
    pub features: Vec<AsmFeature>,
    pub dims: Vec<AsmDim>,
}

fn feat(kind: FeatureKind, id: &str, c_mm: [f64; 3], size_mm: [f64; 3], tag: NumberTag, source: &str) -> AsmFeature {
    AsmFeature { kind, id: id.into(), pos_m: c_mm.map(|v| v / 1000.0), size_m: size_mm.map(|v| v / 1000.0), shape: None, depth_m: None, tag, source: source.into(), rpy_rad: None, label: None, form: None, mate: None }
}

fn dim(q: &str, mm: f64, tag: NumberTag, source: &str) -> AsmDim {
    AsmDim { quantity: q.into(), value_mm: mm, tag, source: source.into() }
}

/// Drawing (lower-left origin) to part frame (envelope centre).
fn at(l: f64, w: f64, x: f64, y: f64, z: f64) -> [f64; 3] {
    [x - l / 2.0, y - w / 2.0, z]
}

/// Raspberry Pi 5 (drawing "Raspberry Pi 5", RP-008347-DS, index id rpi5-mech).
pub fn pi5() -> Board {
    let (l, w, h) = (85.0, 56.0, 17.0);
    let top = -h / 2.0 + 1.6;
    let d = NumberTag::Datasheet;
    let mut f = Vec::new();
    for (k, (x, y)) in [(3.5, 3.5), (61.5, 3.5), (3.5, 52.5), (61.5, 52.5)].into_iter().enumerate() {
        f.push(feat(FeatureKind::Hole, &format!("hole_{}", k + 1), at(l, w, x, y, -h / 2.0 + 0.8), [2.7, 2.7, 1.6], d, "rpi5-mech: Ø2.7 holes on 58 × 49 at 3.5 mm"));
    }
    // Edge jacks: centres along the edge and heights from the drawing (side view); each jack's
    // depth into the board [D], its centre half that depth in from the edge.
    f.push(feat(FeatureKind::Connector, "usbc", at(l, w, 11.2, 3.65, top + 1.6), [9.0, 7.3, 3.2], d, "rpi5-mech: USB-C centre 11.2 mm, 3.2 mm tall (side view); depth 7.3 mm [D]"));
    for (id, x) in [("hdmi0", 25.8), ("hdmi1", 39.2)] {
        f.push(feat(FeatureKind::Connector, id, at(l, w, x, 3.65, top + 1.7), [6.6, 7.3, 3.4], d, "rpi5-mech: micro-HDMI centre on the edge, 3.4 mm tall (side view); depth 7.3 mm [D]"));
    }
    // The USB and Ethernet jacks overhang the board edge by 3 mm (side view). Which stack is
    // USB 3.0 is not stated in rpi5-brief or rpi5-mech: the 47 mm stack [D] (as the System page reads it).
    for (id, y, what) in [("usb1", 47.0, "USB 3.0 stack [D]"), ("usb0", 29.1, "USB 2.0 stack [D]")] {
        f.push(feat(FeatureKind::Connector, id, at(l, w, l - 17.5 / 2.0 + 3.0, y, top + 7.8), [17.5, 13.2, 15.6], d, &format!("rpi5-mech: {what}, centre {y} mm, 3 mm overhang; envelope [D]")));
    }
    f.push(feat(FeatureKind::Connector, "eth", at(l, w, l - 21.0 / 2.0 + 3.0, 10.2, top + 6.75), [21.0, 16.0, 13.5], d, "rpi5-mech: Ethernet centre 10.2 mm, 3 mm overhang; envelope [D]"));
    f.push(feat(FeatureKind::Header, "gpio", at(l, w, 32.5, w - 3.5, top + 4.25), [50.8, 5.08, 8.5], NumberTag::Design, "rpi5-mech: 40-pin header on the hole line, 3.5 + 29 mm from the left edge; 20 × 2 pins at 2.54 mm, 8.5 mm tall [D]"));
    // The camera/display FPC connectors, measured on the 1:1 drawing (SYSTEM-3D).
    for (id, x) in [("csi0", 48.73), ("csi1", 54.95)] {
        f.push(feat(FeatureKind::Connector, id, at(l, w, x, 8.38, top + 0.6), [3.2, 15.75, 1.2], d, "rpi5-mech 1:1 drawing: FPC connector outline 3.2 × 15.75 mm, measured (SYSTEM-3D); height [D]"));
    }
    // Chips: centres and outlines measured on the 1:1 drawing (SYSTEM-3D); identities and heights [D]
    // (the SoC's lid over its die 2.4 mm; the wireless module's shield 1.5 mm).
    for (id, x, y, sx, sy, h) in [
        ("soc", 33.15, 22.73, 17.27, 17.19, 2.4),
        ("sdram", 33.19, 38.98, 14.82, 10.24, 1.0),
        ("rp1", 58.42, 34.92, 12.28, 12.28, 0.9),
        ("pmic", 11.22, 15.15, 6.27, 6.27, 0.9),
        ("wireless", 12.49, 42.29, 10.67, 13.29, 1.5),
    ] {
        f.push(feat(FeatureKind::Chip, id, at(l, w, x, y, top + h / 2.0), [sx, sy, h], NumberTag::Design, "measured on the 1:1 drawing (rpi5-mech); chip identity and height [D]"));
    }
    for x in f.iter_mut() {
        x.label = pi5_label(&x.id).map(Into::into);
        x.form = pi5_form(&x.id);
    }
    Board {
        model: PartModel::Board,
        size_m: [l / 1000.0, w / 1000.0, h / 1000.0],
        datasheet: Some("rpi5-mech"),
        drawing: "rpi5-mech: drawing (85 × 56 mm)",
        features: f,
        dims: vec![
            dim("board", 85.0, NumberTag::Datasheet, "rpi5-mech: outline 85 × 56 mm from the mechanical drawing; the library holds no Pi 5 board outline file (Gerber, ODB++ or STEP) to read it from"),
            dim("envelope height", h, NumberTag::Design, "PCB + USB/Ethernet stack [D], not dimensioned"),
            dim("pcb", 1.6, NumberTag::Design, "1.6 mm FR-4 [D]: the drawing does not dimension the board's thickness"),
        ],
    }
}

/// What each Pi 5 feature is. The drawing does not name the chips: their identities are
/// readings [D]; the SoC's cores and the memory size are rpi5-brief p.1's.
fn pi5_label(id: &str) -> Option<&'static str> {
    Some(match id {
        "soc" => "SoC: Broadcom BCM2712, 4× Arm Cortex-A76 at 2.4 GHz",
        "sdram" => "Memory: LPDDR4X SDRAM, 8 GB",
        "rp1" => "I/O controller: RP1 (USB, Ethernet, GPIO, MIPI)",
        "pmic" => "Power management IC",
        "wireless" => "Wi-Fi / Bluetooth module (shielded)",
        "usbc" => "USB-C power (5 V / 5 A)",
        "hdmi0" => "micro-HDMI 0",
        "hdmi1" => "micro-HDMI 1",
        "usb1" => "USB 3.0 ×2",
        "usb0" => "USB 2.0 ×2",
        "eth" => "Gigabit Ethernet",
        "gpio" => "40-pin GPIO header: RP1 UARTs, SPI, I²C",
        "csi0" => "MIPI camera / display connector 0",
        "csi1" => "MIPI camera / display connector 1",
        _ => return None,
    })
}

/// How each Pi 5 feature is built: the SoC's lid over its die (the drawing's striped outline),
/// the moulded memory and RP1 packages, the PMIC's QFN, the wireless module's can, the jacks.
fn pi5_form(id: &str) -> Option<FeatureForm> {
    Some(match id {
        "soc" => FeatureForm::LiddedFlipChip,
        "sdram" | "rp1" => FeatureForm::Bga,
        "pmic" => FeatureForm::Qfn,
        "wireless" => FeatureForm::ShieldCan,
        "usbc" => FeatureForm::UsbC,
        "hdmi0" | "hdmi1" => FeatureForm::MicroHdmi,
        "usb0" | "usb1" => FeatureForm::UsbStack,
        "eth" => FeatureForm::Rj45,
        "gpio" => FeatureForm::PinHeader,
        "csi0" | "csi1" => FeatureForm::FpcConnector,
        _ => return None,
    })
}

/// TI LAUNCHXL2-570LC43 LaunchPad (EAGLE board file in TI SPRR398, index id ti-launchxl2-570lc43).
pub fn launchpad_tms570() -> Board {
    let (l, w, h) = (130.81, 67.31, 15.0);
    let pcb = -h / 2.0 + 0.785;
    let src = "ti-launchxl2-570lc43: LAUNCHXL2_570LC43_RM57L.brd";
    let d = NumberTag::Datasheet;
    let mut f = Vec::new();
    for (k, (x, y)) in [(13.97, 6.985), (114.30, 6.985), (13.97, 60.325), (114.30, 60.325)].into_iter().enumerate() {
        f.push(feat(FeatureKind::Hole, &format!("mh{}", k + 1), at(l, w, x, y, pcb), [2.39, 2.39, 1.57], d, src));
    }
    f.push(feat(FeatureKind::Header, "J9", at(l, w, (2.54 + 127.0) / 2.0, 65.405, pcb + 4.0), [124.46, 2.54, 8.5], d, "ti-launchxl2-570lc43: 1×50 row J9 at y 65.405 (SCI / LIN pins)"));
    f.push(feat(FeatureKind::Header, "J10", at(l, w, (2.54 + 127.0) / 2.0, 1.905, pcb + 4.0), [124.46, 2.54, 8.5], d, "ti-launchxl2-570lc43: 1×50 row J10 at y 1.905 (DCAN / eQEP / GIO pins)"));
    f.push(feat(FeatureKind::Connector, "J11", at(l, w, 120.14, 38.735, pcb + 7.0), [13.8, 16.0, 13.5], d, "ti-launchxl2-570lc43: RJ45 J11 centroid"));
    f.push(feat(FeatureKind::Connector, "J16", at(l, w, 1.40, 19.05, pcb + 1.5), [5.0, 8.0, 3.0], d, "ti-launchxl2-570lc43: micro-USB J16 (XDS110 debug)"));
    f.push(feat(FeatureKind::Connector, "J17", at(l, w, 8.26, 40.26, pcb + 5.5), [14.5, 9.0, 11.0], d, "ti-launchxl2-570lc43: DC jack J17"));
    f.push(feat(FeatureKind::Chip, "tms570", at(l, w, 71.25, 33.20, pcb + 1.5), [16.0, 16.0, 1.4], d, "ti-launchxl2-570lc43: U1 centre; NFBGA337 16 × 16 × 1.4 (ti-tms570lc4357)"));
    for x in f.iter_mut() {
        let (form, label) = match x.id.as_str() {
            "tms570" => (Some(FeatureForm::Bga), Some("Safety controller: TI TMS570LC4357 (NFBGA337)")),
            "J9" => (Some(FeatureForm::PinHeader), Some("J9: 1 × 50 BoosterPack row (SCI / LIN)")),
            "J10" => (Some(FeatureForm::PinHeader), Some("J10: 1 × 50 BoosterPack row (DCAN / eQEP / GIO)")),
            "J11" => (Some(FeatureForm::Rj45), Some("J11: Ethernet")),
            "J16" => (Some(FeatureForm::MicroUsb), Some("J16: micro-USB (XDS110 debug)")),
            "J17" => (Some(FeatureForm::DcJack), Some("J17: DC jack")),
            _ => (None, None),
        };
        x.form = form;
        x.label = label.map(Into::into);
    }
    Board {
        model: PartModel::Board,
        size_m: [l / 1000.0, w / 1000.0, h / 1000.0],
        datasheet: Some("ti-launchxl2-570lc43"),
        drawing: "ti-launchxl2-570lc43: EAGLE board outline 130.81 × 67.31 mm",
        features: f,
        dims: vec![dim("board", l, NumberTag::Datasheet, src), dim("envelope height", h, NumberTag::Allocation, "[D] envelope: component heights are not in the EAGLE file")],
    }
}

/// maxon EPOS4 Compact 60/20 CAN STO: 80 × 69 × 35 mm (Table 2-5).
pub fn epos4() -> Board {
    let src = "maxon-epos4-6020-sto: size 80 × 69 × 35 mm, Table 2-5";
    Board {
        model: PartModel::Module,
        size_m: [0.080, 0.069, 0.035],
        datasheet: Some("maxon-epos4-6020-sto"),
        drawing: "maxon-epos4-6020-sto: Table 2-5 dimensions",
        features: vec![
            feat(FeatureKind::Connector, "can", [-40.0, 20.0, 5.0], [6.0, 12.0, 8.0], NumberTag::Design, "CAN connector side [D]"),
            feat(FeatureKind::Connector, "sto", [-40.0, 0.0, 5.0], [6.0, 12.0, 8.0], NumberTag::Design, "STO connector side [D]"),
            feat(FeatureKind::Connector, "motor", [40.0, 0.0, 5.0], [6.0, 16.0, 8.0], NumberTag::Design, "motor power connector side [D]"),
            feat(FeatureKind::Connector, "encoder", [40.0, 22.0, 5.0], [6.0, 12.0, 8.0], NumberTag::Design, "encoder connector side [D]"),
        ],
        dims: vec![dim("envelope", 80.0, NumberTag::Datasheet, src)],
    }
}

/// Omron G9SE-221-T05: 22.5 W × 124 H × 111.6 D mm (datasheet p.12), mounted lying flat.
pub fn g9se() -> Board {
    let src = "omron-g9se: 22.5 × 124 × 111.6 mm, p.12";
    Board {
        model: PartModel::Relay,
        size_m: [0.1116, 0.124, 0.0225],
        datasheet: Some("omron-g9se"),
        drawing: "omron-g9se: dimensions p.12 (lying flat: depth along x, height along y)",
        features: vec![
            feat(FeatureKind::Connector, "inputs", [0.0, 62.0, 0.0], [80.0, 6.0, 18.0], NumberTag::Design, "T11-T12, T21-T22 terminal row [D]"),
            feat(FeatureKind::Connector, "outputs", [0.0, -62.0, 0.0], [80.0, 6.0, 18.0], NumberTag::Design, "instantaneous and off-delayed contact terminals [D]"),
        ],
        dims: vec![dim("envelope", 124.0, NumberTag::Datasheet, src)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every feature lies inside its board's envelope (drawing positions converted to the centre frame).
    #[test]
    fn features_lie_on_their_boards() {
        for b in [pi5(), launchpad_tms570(), epos4(), g9se()] {
            let half = b.size_m.map(|v| v / 2.0 + 0.004);
            for f in &b.features {
                for k in 0..2 {
                    assert!(f.pos_m[k].abs() <= half[k], "{} {}: {:?} outside {:?}", b.drawing, f.id, f.pos_m, b.size_m);
                }
            }
        }
    }

    /// The System page opens the SoC's lid and names every chip and jack it draws: each Pi 5 and
    /// LaunchPad chip, connector and header says what it is and how it is built.
    #[test]
    fn every_chip_and_jack_has_a_form_and_a_label() {
        for b in [pi5(), launchpad_tms570()] {
            for f in b.features.iter().filter(|f| matches!(f.kind, FeatureKind::Chip | FeatureKind::Connector | FeatureKind::Header)) {
                assert!(f.form.is_some(), "{} {}: no form", b.drawing, f.id);
                assert!(f.label.as_deref().is_some_and(|l| l.len() > 3), "{} {}: no label", b.drawing, f.id);
            }
        }
        let soc = pi5().features.into_iter().find(|f| f.id == "soc").unwrap();
        assert_eq!(soc.form, Some(FeatureForm::LiddedFlipChip));
        assert!(soc.label.unwrap().contains("BCM2712"));
    }

    #[test]
    fn pi5_holes_are_on_the_58_by_49_pattern() {
        let b = pi5();
        let h: Vec<&AsmFeature> = b.features.iter().filter(|f| f.kind == FeatureKind::Hole).collect();
        assert_eq!(h.len(), 4);
        assert!(((h[1].pos_m[0] - h[0].pos_m[0]) - 0.058).abs() < 1e-9);
        assert!(((h[2].pos_m[1] - h[0].pos_m[1]) - 0.049).abs() < 1e-9);
    }
}
