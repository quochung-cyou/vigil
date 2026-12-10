//! Electrical power budget of the robot per operating mode.
//!
//! Each line is one load with the power it draws while docked on night watch
//! and while awake and driving, plus where the number comes from. Datasheet
//! values cite the index id in `datasheets.rs`; allocations are budget slots
//! until a chosen part's datasheet replaces them. Rail conversion losses are
//! one DC-DC efficiency [D]. Drive power per m/s comes from rolling
//! resistance and the drivetrain efficiency (both [D], to be measured [M]).

use crate::design::RobotDesign;

/// Where a number comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Read from a vendor datasheet or official documentation (index id).
    Datasheet(&'static str),
    /// A design decision.
    Design,
    /// A budget slot until the part is chosen or measured.
    Allocation,
    /// Computed from other tagged numbers.
    Computed,
}

impl Source {
    pub fn tag(self) -> &'static str {
        match self {
            Source::Datasheet(_) => "datasheet",
            Source::Design => "design",
            Source::Allocation => "allocation",
            Source::Computed => "computed",
        }
    }
    pub fn reference(self) -> Option<&'static str> {
        match self {
            Source::Datasheet(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PowerLine {
    pub load: &'static str,
    /// Docked on night watch: main computer and mics on, motion sensors off [D].
    pub docked_w: f64,
    /// Awake and moving: every sensor on.
    pub awake_w: f64,
    pub source: Source,
    pub note: &'static str,
}

/// DC-DC conversion efficiency from the battery bus to the loads [D].
pub const DCDC_EFFICIENCY: f64 = 0.90;
/// Rolling-resistance coefficient, rubber tyres on vinyl or wood [D, M per site].
pub const ROLLING_RESISTANCE: f64 = 0.015;
/// Motor + gearbox + driver efficiency at cruise [D].
pub const DRIVETRAIN_EFFICIENCY: f64 = 0.70;
const G: f64 = 9.81;
/// SFH 4715AS forward voltage, typical, at 1000 mA (datasheet characteristics).
pub const SFH4715AS_VF_1A: f64 = 3.05;
/// Average electrical power of the head illuminator while it strobes.
pub const HEAD_IR_W: f64 = RobotDesign::DEFAULT.head_ir_leds as f64
    * RobotDesign::DEFAULT.head_ir_current_a
    * SFH4715AS_VF_1A
    * RobotDesign::DEFAULT.head_ir_duty;

pub const LINES: &[PowerLine] = &[
    PowerLine { load: "Main computer (Raspberry Pi 5)", docked_w: 4.0, awake_w: 4.0, source: Source::Datasheet("rpi-docs-power"), note: "typical bare-board active current 800 mA at 5 V" },
    PowerLine { load: "Camera serializer (MAX96717, head)", docked_w: 0.0, awake_w: 0.18, source: Source::Datasheet("adi-max96717"), note: "46 mA × 1.8 V + 98 mA × 1.0 V typical (p.14); off with the head camera" },
    PowerLine { load: "Camera deserializer (MAX96714, bay)", docked_w: 0.0, awake_w: 0.34, source: Source::Datasheet("adi-max96714"), note: "120 mA VDD + 115 mA VDD18 + 14 mA VTERM typical (p.9); off with the head camera" },
    PowerLine { load: "LiDAR (RPLIDAR C1)", docked_w: 0.0, awake_w: 1.15, source: Source::Datasheet("slamtec-c1"), note: "5 V × 230 mA typical at 10 Hz scanning (Fig. 2-7); stopped while docked" },
    PowerLine { load: "Depth camera (RealSense D435)", docked_w: 0.0, awake_w: 3.5, source: Source::Datasheet("realsense-d400"), note: "D4 board supply 5 V × 700 mA maximum (Table 3-46); off while docked" },
    PowerLine { load: "Head radar (Acconeer A121)", docked_w: 0.0, awake_w: 0.14, source: Source::Datasheet("acconeer-a121"), note: "MEASURE, profile 1, all terminals at 1.8 V (Table 7)" },
    PowerLine { load: "Head camera (Camera Module 3)", docked_w: 0.0, awake_w: 0.5, source: Source::Allocation, note: "the product brief gives no power figure" },
    PowerLine { load: "Head IR illuminator (2× SFH 4715AS)", docked_w: 0.0, awake_w: HEAD_IR_W, source: Source::Datasheet("osram-sfh4715as"), note: "1 A × 3.05 V typ (characteristics at 1000 mA, 10 ms) × 10 % strobe duty [D] × 2 LEDs, while the head camera runs" },
    PowerLine { load: "Mic array (ReSpeaker Mic Array v3.0)", docked_w: 0.85, awake_w: 0.9, source: Source::Datasheet("seeed-respeaker-v3"), note: "5 V × 170 mA with its LEDs off (docked) / 180 mA on (p.4)" },
    PowerLine { load: "Safety controller (TMS570LC4357)", docked_w: 0.66, awake_w: 0.66, source: Source::Datasheet("ti-tms570lc4357"), note: "ICC 510 mA typ at 1.2 V + ICCIO 15 mA at 3.3 V (§5.7)" },
    PowerLine { load: "Cliff ToF sensors (4× VL53L4CD)", docked_w: 0.0, awake_w: 0.25, source: Source::Datasheet("st-vl53l4cd"), note: "22 mA typ active ranging at 2.8 V each (Table 14)" },
    PowerLine { load: "Amber light ring (24× LO T67F.01 + TLC5947)", docked_w: 0.3, awake_w: 1.03, source: Source::Datasheet("osram-lo-t67f"), note: "24 × 20 mA × 2.15 V typ (p.5) at full brightness while moving; dimmed at the dock [D]" },
    PowerLine { load: "Motor drivers (3× EPOS4 Compact 60/20, idle)", docked_w: 0.0, awake_w: 1.5, source: Source::Allocation, note: "idle power not stated (logic supply must provide 3.5 W, Table 3-45); motor power off while docked" },
    PowerLine { load: "Safety relay (G9SE-221-T05) + STO inputs", docked_w: 0.0, awake_w: 4.0 + 6.0 * 2.3e-3 * 24.0, source: Source::Datasheet("omron-g9se"), note: "relay 4 W max at 24 V (p.9) + 6 STO inputs (3 EPOS4 × 2 channels) × 2.3 mA × 24 V (maxon-sto-card Table 6-11); off while docked (brakes hold)" },
    PowerLine { load: "Holding brakes (2× ROBA-stop-M size 2), released", docked_w: 0.0, awake_w: BRAKES_RELEASED_W, source: Source::Datasheet("mayr-roba-stop-m"), note: "19 W each at nominal voltage, held at half voltage after release [D] (power ∝ U²) = 4.75 W each; applied (no power) while docked or at rest" },
];

/// Both brakes released at the reduced holding voltage.
pub const BRAKES_RELEASED_W: f64 = 2.0
    * RobotDesign::DEFAULT.brake_power_w
    * RobotDesign::DEFAULT.brake_hold_ratio
    * RobotDesign::DEFAULT.brake_hold_ratio;

#[derive(Clone, Copy, Debug)]
pub struct PowerTotals {
    /// Battery-side power while docked (loads / DC-DC efficiency).
    pub docked_w: f64,
    /// Battery-side power awake at standstill.
    pub awake_w: f64,
    /// Extra battery-side power per m/s of driving speed.
    pub drive_w_per_m_s: f64,
}

pub fn totals(d: &RobotDesign) -> PowerTotals {
    let docked: f64 = LINES.iter().map(|l| l.docked_w).sum();
    let awake: f64 = LINES.iter().map(|l| l.awake_w).sum();
    PowerTotals {
        docked_w: docked / DCDC_EFFICIENCY,
        awake_w: awake / DCDC_EFFICIENCY,
        drive_w_per_m_s: ROLLING_RESISTANCE * d.total_mass * G / DRIVETRAIN_EFFICIENCY,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totals_add_up() {
        let t = totals(&RobotDesign::DEFAULT);
        let docked: f64 = LINES.iter().map(|l| l.docked_w).sum();
        assert!((t.docked_w * DCDC_EFFICIENCY - docked).abs() < 1e-9);
        assert!(t.awake_w > t.docked_w);
        // 0.015 × 22 kg × 9.81 / 0.7 = 4.62 W per m/s.
        assert!((t.drive_w_per_m_s - 4.625).abs() < 0.01, "{}", t.drive_w_per_m_s);
    }

    #[test]
    fn every_datasheet_line_names_an_index_entry() {
        for l in LINES {
            if let Source::Datasheet(id) = l.source {
                assert!(crate::datasheets::find(id).is_some(), "{} cites unknown datasheet {id}", l.load);
            }
        }
    }
}
