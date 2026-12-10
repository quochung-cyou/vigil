//! Generated documents: design summary, bill of materials, wiring, datasheet
//! index. The BOM and the wiring are structured data here; the markdown and
//! the website export are both written from them.

use crate::battery::BATTERY;
use crate::datasheets::{self, INDEX};
use crate::design::{RobotDesign, DEPTH_POSTURES_M, LOOK_PAUSE_M};
use crate::mass::MassModel;
use crate::power;
use crate::stability::analyse;
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug)]
pub struct BomLine {
    pub subsystem: &'static str,
    pub prototype: &'static str,
    pub product: &'static str,
    pub key_spec: &'static str,
    pub status: &'static str,
    /// Datasheet index ids behind the key specification (datasheets.rs).
    pub datasheets: &'static [&'static str],
}

pub const BOM: &[BomLine] = &[
    BomLine { subsystem: "Main computer", prototype: "Raspberry Pi 5, 8 GB", product: "same", key_spec: "4× Cortex-A76 2.4 GHz; 5 V / 5 A; 800 mA typical bare board; two 4-lane MIPI ports at 1.5 Gbps per lane; UART0/2 for the LiDAR and the safety link", status: "verified", datasheets: &["rpi5-brief", "rpi-docs-power", "rpi-rp1"] },
    BomLine { subsystem: "Operating system", prototype: "QNX OS 8.0 (QNX Everywhere)", product: "QNX OS for Safety 8.0.4", key_spec: "product release certified by TÜV Rheinland 968/FSP 2999.02/26: SEooC up to ASIL D, SIL 3, IEC 62304 Class C; the certificate covers the OS, not the board support or drivers", status: "verified", datasheets: &["qnx-safety-certificate-804", "qnx-safety-certificate-802"] },
    BomLine { subsystem: "Safety controller", prototype: "TI TMS570LC4357 (TMS5704357BZWTQQ1) on a LAUNCHXL2-570LC43 LaunchPad", product: "TI TMS5704357BZWTQQ1 on the robot board", key_spec: "lockstep Cortex-R5F 300 MHz; ESM, windowed watchdog, 2 eQEP, 4 DCAN (CAN 2.0B), LIN/SCI, I2C 400 kHz; TÜV SÜD Z10 088989 0025: SIL 3 / ASIL D capable, valid to 2027-04-19", status: "verified", datasheets: &["ti-tms570lc4357", "ti-spnu563", "ti-tms570-certificate", "ti-tms570-safety-manual"] },
    BomLine { subsystem: "LiDAR", prototype: "Slamtec RPLIDAR C1 behind a 360° window in SABIC LEXAN SLX2271T", product: "same", key_spec: "0.05-12 m, 10 Hz, 0.72°, ±30 mm, 905 nm Class 1, UART 460800, 5 V 230 mA, 110 g; window PC 90.5 % at 905 nm (1 mm)", status: "verified", datasheets: &["slamtec-c1", "sabic-slx2271t"] },
    BomLine { subsystem: "Depth camera", prototype: "Intel RealSense D435", product: "same", key_spec: "D430 module: 50 mm baseline, depth FoV 87° × 58° (HD); USB 3.1 Gen 1; D4 board 5 V, 700 mA max", status: "verified", datasheets: &["realsense-d400"] },
    BomLine { subsystem: "Head radar", prototype: "Acconeer A121 on an XE121 carrier", product: "Acconeer A121", key_spec: "57-64 GHz pulsed coherent, SPI 20 MHz (≤ 50 MHz), HPBW 65° × 53°", status: "verified", datasheets: &["acconeer-a121"] },
    BomLine { subsystem: "Head camera", prototype: "Raspberry Pi Camera Module 3 Wide NoIR over GMSL2: ADI MAX96717 (head) + MAX96714 (bay), Times XF-178 coax through the neck", product: "same", key_spec: "IMX708, 2 × 900 Mb/s CSI-2 (≤ 2.5 Gb/s); GMSL2 6 Gb/s over 1.6 m of coax, 5.5 dB at 3 GHz (≤ 18 dB); Pi 5 input 2 × 1.2 Gb/s (≤ 1.5 Gb/s)", status: "verified", datasheets: &["rpi-cm3-brief", "rpi-cm3-mech", "rpi-imx708-driver", "adi-max96717", "adi-max96714", "times-xf178", "rpi-camera-cable"] },
    BomLine { subsystem: "Head IR illuminator", prototype: "2× ams OSRAM SFH 4715AS beside the head camera, tilted 30° down", product: "same", key_spec: "850 nm, half angle 40°, 1530 mW at 1 A; strobed at 1 A, 10 % duty, while the head camera runs", status: "verified", datasheets: &["osram-sfh4715as"] },
    BomLine { subsystem: "Mic array + speaker", prototype: "Seeed ReSpeaker Mic Array v3.0 (SKU 107990053) + PUI Audio AS04008PR-6", product: "same", key_spec: "4 mics, USB Audio Class 1.0, 16 kHz, 5 V 180 mA; speaker Ø40 mm, 8 Ω, 3 W rated", status: "verified", datasheets: &["seeed-respeaker-v3", "pui-as04008pr"] },
    BomLine { subsystem: "Drive", prototype: "2× maxon EC-i 40 50 W 24 V (449464) + GP 42 C 26:1 (203119) + 16 EASY 1024 CPT (499361); 2× maxon EPOS4 Compact 60/20 CAN STO (833726)", product: "same", key_spec: "steady 1:12 climb at 75 % of continuous torque, 2.1× speed margin at a 15 V pack; STO SIL 3 / PL e Cat. 3 (CertX 097-003-25); CAN 2.0B 500 kbit/s", status: "verified", datasheets: &["maxon-eci40", "maxon-gp42c", "maxon-enx16", "maxon-epos4-6020-sto", "maxon-sto-card", "maxon-sto-certificate"] },
    BomLine { subsystem: "Holding brakes", prototype: "2× mayr ROBA-stop-M size 2 (Type 891.0, 24 VDC) on the wheel axles, switched by a TI TPS272C45", product: "same", key_spec: "spring-applied, power-off: 2 N·m each (2.8× the 1:12 ramp); full torque 10 ms after switch-off, released in 33 ms; 19 W at 24 V, held at half voltage; coil feed through the safety relay's delayed contact", status: "verified", datasheets: &["mayr-roba-stop-m", "ti-tps272c45"] },
    BomLine { subsystem: "Battery", prototype: "2× 6S1P Molicel INR-21700-P42A packs, each with a TI BQ76942 BMS inside a Bopla Euromas M 226-V0 enclosure (PC Lexan 945U, UL 94 V-0), its cables out through two HUMMEL HSK-K M20 glands with HSK-ME multiple seal inserts, and a TI BQ25756 charger", product: "same", key_spec: "93 Wh per pack (< 100 Wh), 186 Wh total, 15.0-25.2 V; CC-CV 4.2 A per string; the chargers' input limit 3.20 A each (IAC_DPM 0x40, 5 mΩ sense), so the two draw at most 247 W of the dock's 250 W with the robot awake on it; cell trips at 4.250 V / 2.530 V; glands polyamide UL 94 V0, IP68 with their O-rings, 2 × 4.5 mm and 3 × 4 mm holes for the pack's Ø4.2 and Ø3.6 mm cables in its 3.0 mm wall", status: "verified", datasheets: &["molicel-p42a", "ti-bq76942", "ti-bq25756", "bopla-m226-v0", "sabic-lexan-945u-ul", "hummel-cg-2025"] },
    BomLine { subsystem: "Power conversion", prototype: "TI TPSM63610 (5 V), RECOM RPMB12-3.0 (12 V), ADI LTM8056 (24 V buck-boost)", product: "same", key_spec: "5 V 8 A from 3-36 V (93 %); 12 V 3 A from 12.8-36 V (93 %); 24 V ≈ 2.5 A from a 15 V pack for the relay, STO inputs and brake coils", status: "verified", datasheets: &["ti-tpsm63610", "recom-rpmb12", "adi-ltm8056"] },
    BomLine { subsystem: "Amber light ring", prototype: "24× ams OSRAM LO T67F.01 (Q65113A5211) on a TI TLC5947", product: "same", key_spec: "dominant 600-609 nm (≥ 590 nm for a low melanopic effect at night), 1120-2240 mcd at 20 mA; 24 × 12-bit PWM, SPI 10 MHz (≤ 15 MHz)", status: "verified", datasheets: &["osram-lo-t67f", "ti-tlc5947"] },
    BomLine { subsystem: "Bumper and cliff sensors", prototype: "4× Mayser SK EKS/W 011 TPE safety edges in the TPU band + 4× ST VL53L4CD cliff ToF", product: "same", key_spec: "edge trips within 2 mm, B10D 2 × 10⁶ (ISO 13856-2), read as a resistance (1k2); VL53L4CD 1-1200 mm on I2C 400 kHz, re-addressed at boot with XSHUT (UM2931)", status: "verified", datasheets: &["mayser-sk-eks", "st-vl53l4cd", "st-um2931"] },
    BomLine { subsystem: "Emergency stop", prototype: "Omron A22NE-M-PD02-N (2NC) into an Omron G9SE-221-T05 safety relay, off-delay 1.5 s", product: "same", key_spec: "direct-opening contacts, EN 60947-5-5 (TÜV); relay PL e / Cat. 4, SIL 3; off-delay 1.35-1.65 s (±10 %) drops STO and the brake feed after the controlled stop", status: "verified", datasheets: &["omron-a22ne", "omron-g9se"] },
    BomLine { subsystem: "Casters", prototype: "4× Omnitrack OC50 ball casters", product: "same", key_spec: "Ø50.8 mm phenolic ball in a Ø75 mm housing, 60 kg each, 1 m/s", status: "verified", datasheets: &["omnitrack-oc50"] },
    BomLine { subsystem: "Drive suspension", prototype: "2× trailing swing arms (6082-T6 aluminium: 3 mm carrier plate for the brake and gearmotor, 10 × 20 mm beam) on Ø8 steel pivots in two plain bearings each, on lugs on the ballast plate; 2× Gutekunst Federn D-276 compression springs under the upper deck", product: "same", key_spec: "pivot 98 mm ahead of the axle, 54 mm up; spring lever 35 mm; D-276 d 2.5, De 22.5, L0 81.5 mm, 5.852 N/mm, installed at 53.4 mm (164 N); wheel rate 0.75 N/mm; 10 mm down and 10 mm up to elastomer stops; 70 % of the weight on the drive wheels", status: "spring verified; the pivot bearings and the stops are not chosen", datasheets: &["gutekunst-d276"] },
    BomLine { subsystem: "Harness grommets", prototype: "1× STRG 750-4, 2× STRG 875-7, 5× STRG 1093-10 Heyco pass-through TPE grommets in the 3 mm upper deck", product: "same", key_spec: "panel 0.8-3.2 mm; holes 19.1 / 22.2 / 27.8 mm; bores 6.4 / 11.2 / 16.0 mm, each at least 1 mm over its bundle (the coax's 12.7 mm plug through a 16.0 mm bore); TPE 80 Shore A, UL 94 V-0, −60 to +135 °C", status: "verified", datasheets: &["heyco-strg"] },
    BomLine { subsystem: "Neck", prototype: "maxon EC-i 40 + GP 42 C + EPOS4 (the drive's parts) on a 5-tube telescope; Omron D2F-01L2-D3 clutch switch", product: "same", key_spec: "0.70 m stroke at 0.12 m/s, 1.9 kg lifted at about 21 % of the motor's continuous torque; clutch switch gold contacts, 0.1 A at 30 VDC", status: "verified", datasheets: &["maxon-eci40", "maxon-gp42c", "maxon-epos4-6020-sto", "omron-d2f"] },
    BomLine { subsystem: "Charging contacts", prototype: "2× Preci-Dip 90738-AS spring-loaded contacts, (−) 110 mm and (+) 125 mm up on the shell's rear centre line, pressed into a printed ASA boss above the bumper band; the robot backs onto the dock's two strips (vigil-hw `charge`). Source: Digi-Key 1212-90738-AS-ND, US$1.14922 each at 25 000, not stocked, 30-week lead (read 2026-11-14)", product: "same", key_spec: "12 A per contact (Preci-Dip's rated current), carrying at most 6.94 A (the dock's 250 W at 36 V). What the charging needs of each contact [D] (vigil-hw `charge`): travel 0-2.6 mm from the touch at 1.0-5.0 N (stopped at 1.58-2.08 mm, docked at 1.0 mm), 3.1 mm proud of the boss face; ≥ 18250 dockings (ten a day for five years); a Ø3.5 mm allocation in the boss", status: "12 A rating verified; travel, force, life and size [M] against the needs until the part's datasheet is public", datasheets: &["precidip-90738-as", "ti-bq25756"] },
];

/// What the design cannot yet verify, with the reason. One list, kept short;
/// every BOM line above is a chosen part with indexed datasheets.
pub const OPEN: &[(&str, &str)] = &[
    ("Door thresholds", "a commissioning requirement, not a robot capability (DESIGN.md › Routes and the cliff stop): every robot route (parking → delivery places → dock) is threshold-free and has no step-down, and the robot works only inside the suite, never through the entry door; the route survey at commissioning checks it. AD M vol. 2 cl. 2.7(e) allows a raised threshold of up to 15 mm. The robot does not climb one: head-on its drive wheels lift themselves over {WHEEL_STEP} mm only at μ 0.5 (a Ø246 mm wheel would be needed for 13 mm, which does not fit), and on a raised threshold its base rises and pitches while its cliff beams see the floor beyond (the {CLIFF} mm cliff trip; hardware/robot/MUJOCO_CHECKS.md, pass rule fixed before the runs). {RAMP} Open: the commissioning item that records the survey (the cloud's commissioning list has none yet); tyre friction on site floors (μ 0.5 assumed; [M])."),
    ("Drive suspension details", "the sprung arms hold the drive wheels' share at {SHARE} % (DESIGN.md, drive-wheel suspension; MuJoCo share sweep in hardware/robot/MUJOCO_CHECKS.md). Not yet chosen or analysed: the pivots' plain bearings and the arms' elastomer stops; the arm's strength and stiffness (a 3 mm carrier plate carries the brake and the gearmotor); the springs' preload, set at assembly by shimming the upper seat (L0 ±1.65 mm is ±9.7 N, ±3 % of the share). On its springs the base rolls onto the far casters under a {ROLL} N push at the shell top, and the four casters alone set its attitude on a step (Door thresholds)."),
    ("Front casters in an e-stop while backing", "a requirement on the docking last stretch (audit ledger N-43), found when the suspension band's top moved to the robot's own loads (2026-11-15; the walker-push basis it had did not look at backing, so the robot never met it before). The back-on is the robot's only planned reverse (vigil-hw `charge`). Quasi-static, an e-stop while backing (the holding brakes alone, {BRAKE_DECEL} m/s²) lifts the front casters above a {BACK0} % share with the neck down and {BACK1} % with it out, against the springs' {SHARE} % (DESIGN.md › Drive-wheel suspension, `suspension::own_loads`): with the neck out they lift. A lift is not a tip: the robot rests on its rear casters and drive wheels, and tipping it back over the rear casters takes {TIP0} m/s² with the neck down and {TIP1} m/s² with it out, {M0}× and {M1}× the e-stop, at the band's edges as at the springs' share (`stability::tip_accel_backward_m_s2`). The quasi-static figure overstates a stop this short: from the dock's {CREEP} m/s creep it is over in {CREEP_MS} ms. So the neck is down while backing; the back-on before the creep has a speed bound derived from the e-stop's duration (v / {BRAKE_DECEL} m/s² against the time the base takes to pitch onto its rear casters), to be derived by the last-stretch code; and a pre-registered MuJoCo check of an e-stop during the back-on, at the chosen speed, lands with that code (SIM-PHYS)."),
    ("Speaker amplifier", "the ReSpeaker v3.0 datasheet states no amplifier for an external speaker; the amplifier part (robot head and room node) is not chosen."),
    ("IR strobe drivers", "the 1 A pulse drivers behind DEVICES' /dev/irled channel (robot head and room node) are not chosen."),
    ("E-stop B10d", "Omron's A22NE datasheet gives no B10d and no ISO 13850 statement; to be asked of Omron."),
    ("Brake clamp energy", "mayr's K.891 gives no coil inductance, so the TPS272C45's clamp energy (½·L·I²) cannot be checked; to be asked of mayr."),
    ("Neck lift mechanism", "no catalogue telescope lift fits; the 5-tube mechanism and its gravity holding brake are custom."),
    ("Battery pack tests", "our packs need UN 38.3 and IEC 62133 testing before they ship; the BQ76942's temperature thresholds are in its technical reference manual, not yet indexed. The Bopla enclosure's UL 94 V-0 is a flammability rating of its polycarbonate, not containment of a cell in thermal runaway, and its IP65 seal traps vent gas: a pressure-equalising vent is not chosen yet."),
    ("LiDAR window colour", "SABIC's 90.5 % at 905 nm is for 1 mm with no colour stated; the black grade's transmission is unconfirmed."),
    ("Camera link bring-up", "the IMX708's embedded-data stream through the MAX96717/14 and the Pi 5's I2C clock stretching are unverified until bring-up."),
    ("Deck plate thickness", "the 3 mm upper deck is 0.2 mm under the top of Heyco STRG's 0.8-3.2 mm panel range: no open-bore grommet series found puts 3.0 mm mid-range (Takachi NG -30 tops at exactly 3.0), so the laser-cut drawing must hold the sheet at or under 3.2 mm, and Heyco states no hole tolerance (cut at the stated diameter until asked)."),
    ("Coax service loop", "the base space for the coax's rolling loop (0.35 m travel, R 38 mm) is not yet laid out."),
    ("Printed lap inserts", "the shell's and skirt's lap seams count on PEM's IUT M3 pull-out of 730 N, measured with ultrasonic insertion into moulded ABS; heat-set into printed ASA bosses the value is unmeasured, so a printed coupon is pulled before the joint is relied on (two per seam carry 2 × the 410 N tip load with 730 N each)."),
    ("Printing on the Max4", "QIDI's ASA data sheet asks for a 60-80 °C chamber and the Max4 reaches 65 °C, the low end: the 90° shell and skirt segments may warp; a first segment is printed and checked before the set. The Max4 lists no PC/ABS, so the shell, skirt, dome and head print in ASA (HDT 93 °C at 0.45 MPa)."),
    ("Butt seams", "the bumper's four segments butt at the ends of its Mayser edges, each riding its own edge, and the light-ring diffuser's segments butt in the shell; how each is retained (the bumper on its edge carrier, the diffuser in a shell groove) is not drawn yet."),
    ("Carrier boards", "the charger, DC-DC, BMS, camera deserializer and brake driver boards, and the light ring's LED board (24 LEDs + TLC5947), are allocated envelopes around their chosen chips until their PCBs are laid out."),
    ("Room node on QNX", "the RP1 UART recipes (radar on /dev/ser2, E-Call on /dev/ser3) and the Camera Module 3 driver are read from the QNX image, not run on silicon; the MSI-X vectors 185 and 203 and RP1's 48 MHz UART clock are inferred."),
    ("Radar on the module", "whether Acconeer's Exploration Server on the XM125 accepts the vitals config (1000 Hz sweeps at HWAAS 32 × 39 points), and its UART rate and parity, are bench checks (Metadata.max_sweep_rate, ServerInfo.max_baudrate). Acconeer's Exploration Tool defaults to 2 Mbps auto-baud, which it warns exceeds some XM125 carriers (acconeer-exptool-faq); the link opens at 115200 and is pinned at 921600, the PL011's maximum, across 6.3 m of RS-485, whose signal integrity at that rate is also a bench check."),
    ("Radar supply current", "the XM125 datasheet gives power only for its low-rate detector modes; 150 mA at 5 V for continuous IQ streaming is an allocation."),
    ("Window pod stray light", "the camera and the IR ring now look through separate windows square to the camera axis, with a black baffle ring between the two plates, so light trapped in the IR window cannot reach the lens; what remains is about 4 % reflected at each face of the camera window (n 1.484 at 850 nm) and scatter off the baffle's edge, which the renderer does not model."),
    ("Camera lens aperture", "the camera window is sized from the Wide lens's 120° diagonal field and a 4 mm front aperture radius [D]: Raspberry Pi's drawing gives the lens axis, not the barrel, so the aperture is a bench measurement."),
    ("Active Cooler drawing", "Raspberry Pi publishes no Active Cooler drawing we could index; its 70 × 50 × 12 mm envelope in the room node is an allocation."),
    ("E-Call frequency offset", "TI's narrowband PHY (17.1 kHz RX bandwidth around a {ECALL_SBW_KHZ} kHz signal) leaves each device ±{ECALL_ALLOWED_PPM} ppm at 869.225 MHz (SWRA682 eq. 2). The TG2016SMN's temperature, load and supply terms are ±{ECALL_CAL_PPM} ppm, so it fits once each unit's static offset is calibrated out; uncalibrated, its offset after reflow (±1.5 ppm) and first year's ageing (±1.5 ppm) make ±{ECALL_UNCAL_PPM} ppm. The calibration that removes it is designed in vigil-ecall calibration.rs: a factory measurement [D], a measurement at the dock at pairing, tracking in the receiver's acknowledgements, and the receiver disciplined to the Room Compute Unit's clock. In the simulated 200 000-pair draw (vigil_ecall_coverage), every calibrated pair stays inside the filter, and the loop's residual between pendant and receiver stays within the ±{ECALL_RESIDUAL_PPM} ppm left for the calibration's own error and the ageing between corrections; the draw includes the receiver's own discipline residual (calibration.rs DISCIPLINE_RESIDUAL_PPM [D]) as the carrier each pendant is corrected to, so it is in both carriers' absolute error, not in the pair's offset. It is not built end to end: nothing yet writes a pendant's pairing record or the dock's correction into it (the dock's writer), the Room Compute Unit has no clock-status source for the discipline yet, and nothing has run on a radio (the bench checks in code/firmware/ecall/README.md)."),
    ("Pendant cell", "the pendant's coin cell is not chosen: the Energizer CR2032 data sheet (data.energizer.com) is not indexed, so its capacity and its voltage under the CC1312R's TX burst (14.3 mA typical at +10 dBm and 3.6 V, more at a lower VDDS, plus the TCXO's 2.0 mA) are not checked, and the pendant's battery life stays per 100 mAh (DEVICES). The TG2016SMN's supply no longer follows the cell: the pendant board feeds the 1.8 V ECGNNM from a TI TLV75718P (vigil-hw `radio::PENDANT_TCXO_SUPPLY`; MCGNNM from a CC1312R DIO, as on TI's LaunchPad, would need VDDS ≥ {ECALL_VDDS_MIN_V} V)."),
    ("E-Call first on-air boards", "two LAUNCHXL-CC1312R1 rev D with their fitted TG2016SMN (Y7) selected: remove R5, R6 and R9 and place 0 Ω at R7 and R8 (the schematic's note; SWRA640H §7.3 lists R5-R8), CCFG with the TCXO as HF source, clipped sine, TCXO_MAX_START 0x14 and cap-array delta 0xE7. The X48M_P swing must measure 0.8-1.7 Vpp (Epson states only the 0.8 Vpp minimum), with a low-load probe and the DC/DC converter off (SWRS210H §8.20.3.1 note 1). The firmware (DEVICES 13) builds for both boards but has not run on a radio."),
    ("Certification", "the TMS570LC43x certificate expires 2027-04-19 and its FMEDA (SPNU542) is on request from TI; the robot as a whole is not certified (ISO 13482 is the standard for its class)."),
    // The charging contacts (vigil-hw `charge`).
    ("Dock asset", "the scene's dock (tools/scene/parametric.py `robot_dock`) is built from `charge::dock_blocks` (hardware/robot/dock.json), and the apartment's dock item and docking pose from the same constants (vigil-world apartment.rs); the committed asset (assets/scene/robot_dock.glb) is still the earlier dock, two 30 mm pads side by side at 40-70 mm inside the bumper band's height, until the scene is rebuilt (tools/scene/build_scene.sh, CAREHOME regen-2)."),
    ("Docking approach", "the mission drives to the dock point and turns in place (vigil-robot `go_home`, `align_to_dock`); it never drives onto the contacts. It needs a last stretch: from a pre-dock point {DOCK_APPROACH_M} m out on the dock's axis (vigil-hw `charge::approach_m`: the navigator's 0.06 m arrival tolerance, plus taking that offset down to the dock's 0.03 m at its 8° heading), turn in place to face out, back on, steering the offset out, the last {DOCK_CREEP_FROM_M} m at 0.01 m/s, and stop at the fourth 20 Hz tick that reads the contacts closed, holding on the brakes, which needs a contact-sense input that nothing models yet (vigil-robot, vigil-safety, vigil-world)."),
    ("Dock supply and switching", "the dock's 36 V, 250 W supply is not chosen, and neither is how the dock keeps its strips dead (or current-limited for the robot's sense) until the robot is on them, nor how the chargers stop drawing before the robot drives off so the contacts never part under load."),
    ("Charging contacts", "Preci-Dip publishes the 90738-AS's rating (12 A) and no public travel, force, life, size or off-axis rating; the drawing its page links is marked proprietary and confidential, so none of its figures is used. The contact is modelled by what the charging needs of it [D] (vigil-hw `charge`: travel 0-2.6 mm from the touch at 1.0-5.0 N, at least 18250 dockings, the pistons meeting the strips up to the 8° dock tolerance off their axis). The part is checked against these once a public datasheet is indexed (a download: Preci-Dip's spring-pin catalogue or a distributor's datasheet), and the MuJoCo dock check reruns on the model's springs (hardware/tools/mjcf_check.py)."),
    ("Dock cable", "the harness still ends the dock's cable at the skirt's rear, just below the charging contacts' boss: routed to the boss it no longer needs the deck grommet at (−0.076, −0.034), so the grommet table (layout `DECK_GROMMETS_M`) is re-solved before the cable moves (HARDWARE)."),
    ("Contact price", "Digi-Key lists the 90738-AS at US$1.14922 only for 25 000 (not stocked, 30 weeks); no prototype-quantity price is published, and the Mouser listing Preci-Dip links refused automated reads."),
];

/// Options evaluated against the design and not chosen: (option, why, the documents it rests on).
pub const EVALUATED: &[(&str, &str, &[&str])] = &[
    (
        "Arducam B0305 UVC camera (12 MP IMX708, 102°) as the room node's night camera",
        "rejected: it has an integral 650 nm IR-cut filter and outputs MJPG only, and no NoIR UVC variant is listed; our 850 nm illuminators need a camera without an IR-cut filter. The Camera Module 3 Wide NoIR on CSI-2, which the QNX image supports through its Sensor Framework, stays the product camera.",
        &["arducam-b0305", "arducam-imx708-wiki", "qnx-rpi5-quickstart"],
    ),
    (
        "Bosch Sensortec BMI088 IMU for a pitch-corrected cliff reading",
        "not chosen: the robot's routes are level or ramped (a commissioning requirement, DESIGN.md › Routes and the cliff stop), so the cliff stop needs no tilt correction. It is the hardware alternative for a site that cannot ramp a threshold on a route; its error budget is in DESIGN.md.",
        &["bosch-bmi088"],
    ),
];

/// A line counts as verified only if it cites indexed datasheets.
pub fn bom_is_backed() -> Result<(), String> {
    for b in BOM {
        if b.status.starts_with("verified") || b.status.contains(" verified") {
            if b.datasheets.is_empty() {
                return Err(format!("BOM line '{}' says verified but cites no datasheet", b.subsystem));
            }
        }
        for id in b.datasheets {
            if datasheets::find(id).is_none() {
                return Err(format!("BOM line '{}' cites unknown datasheet {id}", b.subsystem));
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub struct WireNode {
    pub id: &'static str,
    pub label: &'static str,
    pub part: &'static str,
    pub kind: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct Wire {
    pub from: &'static str,
    pub to: &'static str,
    pub bus: &'static str,
    pub kind: &'static str,
    pub note: &'static str,
    pub datasheets: &'static [&'static str],
    /// Signalling rate of a data link, with what each end is rated for.
    /// None for power, level lines (GIO / GPIO / ADC / STO) and the radio.
    pub rate: Option<Rate>,
}

/// A data link's rate (per lane where the link has lanes) and its ratings.
#[derive(Clone, Copy, Debug)]
pub struct Rate {
    pub value: f64,
    /// "bit/s", "bit/s per lane", "Hz" (clock or encoder channel frequency).
    pub unit: &'static str,
    /// Why the link runs at this rate.
    pub source: &'static str,
    pub limits: &'static [Limit],
}

/// What one end is rated for: node, maximum (same unit as the rate) and the
/// datasheet location it comes from ("index-id: location").
#[derive(Clone, Copy, Debug)]
pub struct Limit {
    pub node: &'static str,
    pub max: f64,
    pub source: &'static str,
}

/// Data links that carry a level or analog signal, not a bit stream.
pub fn is_level_line(w: &Wire) -> bool {
    ["GIO", "GPIO", "ADC", "STO", "Hall"].iter().any(|p| w.bus.starts_with(p))
}

/// Every data cable has a rate; the rate is within every rated end; each
/// rating cites an indexed datasheet.
pub fn rates_are_backed() -> Result<(), String> {
    wire_rates_are_backed(WIRES)
}

/// The same rule for any device's wiring list (the robot's, the room node's).
pub fn wire_rates_are_backed(wires: &[Wire]) -> Result<(), String> {
    for w in wires.iter().filter(|w| w.kind == "data" && !is_level_line(w) && w.to != "network") {
        let r = w.rate.ok_or_else(|| format!("{} -> {} ({}) has no rate", w.from, w.to, w.bus))?;
        if r.limits.is_empty() {
            return Err(format!("{} -> {} ({}) has no rated end", w.from, w.to, w.bus));
        }
        for l in r.limits {
            let id = l.source.split(':').next().unwrap_or("");
            if datasheets::find(id).is_none() {
                return Err(format!("{} -> {}: rating cites unknown datasheet {id}", w.from, w.to));
            }
            if r.value > l.max * (1.0 + 1e-9) {
                return Err(format!("{} -> {} ({}) runs at {} {}, above {}'s {} ({})", w.from, w.to, w.bus, r.value, r.unit, l.node, l.max, l.source));
            }
        }
    }
    Ok(())
}

pub const WIRE_NODES: &[WireNode] = &[
    WireNode { id: "battery", label: "Battery packs A + B", part: "2 × 6S1P Molicel P42A", kind: "power" },
    WireNode { id: "bms", label: "BMS", part: "TI BQ76942, one per pack", kind: "power" },
    WireNode { id: "dock", label: "Dock contacts", part: "dock supply; TI BQ25756 charger per pack on the robot", kind: "external" },
    WireNode { id: "estop", label: "E-stop", part: "Omron A22NE-M-PD02-N (2NC)", kind: "safety" },
    WireNode { id: "relay", label: "Safety relay", part: "Omron G9SE-221-T05, off-delay 1.5 s", kind: "safety" },
    WireNode { id: "dcdc5", label: "DC-DC 5 V", part: "TI TPSM63610", kind: "power" },
    WireNode { id: "dcdc12", label: "DC-DC 12 V", part: "RECOM RPMB12-3.0", kind: "power" },
    WireNode { id: "dcdc24", label: "DC-DC 24 V", part: "ADI LTM8056 buck-boost", kind: "power" },
    WireNode { id: "main", label: "Main computer", part: "Raspberry Pi 5", kind: "compute" },
    WireNode { id: "safety", label: "Safety controller", part: "TI TMS570LC4357", kind: "safety" },
    WireNode { id: "lidar", label: "LiDAR", part: "Slamtec RPLIDAR C1", kind: "sensor" },
    WireNode { id: "depth", label: "Depth camera", part: "Intel RealSense D435", kind: "sensor" },
    WireNode { id: "radar", label: "Head radar", part: "Acconeer A121", kind: "sensor" },
    WireNode { id: "camera", label: "Head camera", part: "Camera Module 3 Wide NoIR (IMX708)", kind: "sensor" },
    WireNode { id: "ser", label: "Camera serializer (head)", part: "ADI MAX96717 GMSL2", kind: "compute" },
    WireNode { id: "des", label: "Camera deserializer (bay)", part: "ADI MAX96714 GMSL2", kind: "compute" },
    WireNode { id: "headir", label: "Head IR LEDs × 2", part: "ams OSRAM SFH 4715AS + strobe driver", kind: "actuator" },
    WireNode { id: "mics", label: "Mic array + speaker", part: "Seeed ReSpeaker Mic Array v3.0 + PUI AS04008PR-6", kind: "sensor" },
    WireNode { id: "cliff", label: "Cliff ToF × 4", part: "ST VL53L4CD", kind: "sensor" },
    WireNode { id: "bumper", label: "Bumper safety edges × 4", part: "Mayser SK EKS/W 011 TPE", kind: "sensor" },
    WireNode { id: "clutch", label: "Neck clutch switch", part: "Omron D2F-01L2-D3", kind: "sensor" },
    WireNode { id: "encoders", label: "Wheel encoders", part: "maxon 16 EASY, 1024 CPT, on the gearmotors", kind: "sensor" },
    WireNode { id: "drivers", label: "Motor drivers L + R", part: "maxon EPOS4 Compact 60/20 CAN STO", kind: "actuator" },
    WireNode { id: "motors", label: "Drive motors L + R", part: "maxon EC-i 40 50 W 24 V with Hall sensors (449464) + GP 42 C 26:1", kind: "actuator" },
    WireNode { id: "brake_driver", label: "Brake driver", part: "TI TPS272C45 dual high-side switch", kind: "power" },
    WireNode { id: "brakes", label: "Holding brakes L + R", part: "mayr ROBA-stop-M size 2", kind: "actuator" },
    WireNode { id: "neck", label: "Neck actuator", part: "maxon EC-i 40 + GP 42 C on its own EPOS4 Compact 60/20 CAN STO, custom telescope lift", kind: "actuator" },
    WireNode { id: "lift", label: "Neck lift motor", part: "maxon EC-i 40 with Hall sensors + GP 42 C (the drive's parts), standing", kind: "actuator" },
    WireNode { id: "ring", label: "Amber light ring", part: "24 × ams OSRAM LO T67F + TI TLC5947", kind: "actuator" },
    WireNode { id: "network", label: "Care-home network", part: "Wi-Fi (Raspberry Pi 5 radio)", kind: "external" },
];

pub const WIRES: &[Wire] = &[
    Wire { from: "battery", to: "bms", bus: "pack bus 15.0-25.2 V", kind: "power", note: "6S per pack (2.5-4.2 V per cell)", datasheets: &["molicel-p42a", "ti-bq76942"], rate: None },
    Wire { from: "dock", to: "bms", bus: "charge input", kind: "power", note: "CC-CV through one BQ25756 per pack, 4.2 A per string, charge only at 0-45 °C", datasheets: &["molicel-p42a", "ti-bq25756"], rate: None },
    Wire { from: "bms", to: "drivers", bus: "motor power, fused", kind: "power", note: "15.0-25.2 V to the EPOS4 power stages; torque only with both STO channels high", datasheets: &["maxon-epos4-6020-sto"], rate: None },
    Wire { from: "estop", to: "relay", bus: "2 × NC to T11-T12 and T21-T22", kind: "safety", note: "the e-stop opens the relay's inputs, never the motor power directly (that would skip the controlled stop)", datasheets: &["omron-a22ne", "omron-g9se"], rate: None },
    Wire { from: "relay", to: "drivers", bus: "STO via 2 off-delayed contacts (1.5 s)", kind: "safety", note: "category-1 stop: the drive brakes first, then torque is removed in hardware; in series with the safety controller's STO outputs", datasheets: &["omron-g9se", "maxon-sto-card"], rate: None },
    Wire { from: "relay", to: "neck", bus: "STO via the same 2 off-delayed contacts (1.5 s)", kind: "safety", note: "the e-stop stops the neck too; with torque off its gravity holding brake holds the head (open: Neck lift mechanism)", datasheets: &["omron-g9se", "maxon-sto-card"], rate: None },
    Wire { from: "dcdc24", to: "brake_driver", bus: "24 V via the relay's off-delayed contact to the TPS272C45", kind: "power", note: "released only with motor power enabled; the e-stop (after the delay) and safe torque off drop it and the springs brake", datasheets: &["ti-tps272c45", "omron-g9se"], rate: None },
    Wire { from: "brake_driver", to: "brakes", bus: "24 V brake coils from the TPS272C45's two outputs", kind: "power", note: "one output per wheel brake; released at full voltage, then held at the hold ratio by PWM", datasheets: &["mayr-roba-stop-m", "ti-tps272c45"], rate: None },
    Wire { from: "bms", to: "dcdc5", bus: "battery bus", kind: "power", note: "", datasheets: &["ti-tpsm63610"], rate: None },
    Wire { from: "bms", to: "dcdc12", bus: "battery bus", kind: "power", note: "", datasheets: &["recom-rpmb12"], rate: None },
    Wire { from: "bms", to: "dcdc24", bus: "battery bus", kind: "power", note: "", datasheets: &["adi-ltm8056"], rate: None },
    Wire { from: "dcdc24", to: "relay", bus: "24 V (the relay needs 20.4-26.4 V)", kind: "power", note: "the pack alone falls below the relay's 20.4 V", datasheets: &["adi-ltm8056", "omron-g9se"], rate: None },
    Wire { from: "dcdc5", to: "main", bus: "5 V 5 A", kind: "power", note: "Pi 5 needs 5 V / 5 A", datasheets: &["rpi5-brief", "ti-tpsm63610"], rate: None },
    Wire { from: "dcdc12", to: "neck", bus: "12 V", kind: "power", note: "to the neck's EPOS4 (supply 10-60 V); also the speaker amplifier", datasheets: &["recom-rpmb12", "maxon-epos4-6020-sto"], rate: None },
    Wire { from: "main", to: "lidar", bus: "UART0 (GPIO14/15) 460800 baud", kind: "data", note: "3.3 V TTL, 8N1", datasheets: &["slamtec-c1", "rpi-rp1", "arm-pl011"], rate: Some(Rate { value: 460_800.0, unit: "bit/s", source: "slamtec-c1: the C1's fixed rate", limits: &[Limit { node: "lidar", max: 460_800.0, source: "slamtec-c1: Fig. 2-8 serial port interface, p.14 (460800, 8N1)" }, Limit { node: "main", max: 921_600.0, source: "arm-pl011: maximum 921600 bps in UART mode, §2.1 p.2-2 (UARTCLK/16 = 3 Mbaud at RP1 clk_uart 48 MHz is the looser bound)" }] }) },
    Wire { from: "main", to: "radar", bus: "SPI0, mode 0, 20 MHz", kind: "data", note: "VIO 3.3 V (RP1 timings are specified at 3.3 V)", datasheets: &["acconeer-a121", "rpi-rp1"], rate: Some(Rate { value: 20e6, unit: "Hz", source: "[D] clk_sys 200 MHz ÷ 10 (rpi-rp1 §2.5.2)", limits: &[Limit { node: "radar", max: 50e6, source: "acconeer-a121: Table 12 SPI timing, §5.1 p.17" }] }) },
    Wire { from: "main", to: "depth", bus: "USB 3.0 (5 Gbit/s)", kind: "data", note: "a dedicated USB 3.1 Gen 1 root port, as the D435 requires", datasheets: &["rpi5-brief", "realsense-d400"], rate: Some(Rate { value: 5e9, unit: "bit/s", source: "USB 3.0 / 3.1 Gen 1 SuperSpeed", limits: &[Limit { node: "main", max: 5e9, source: "rpi5-brief: 2 × USB 3.0, simultaneous 5 Gbps, p.2" }, Limit { node: "depth", max: 5e9, source: "realsense-d400: §3.2 p.23 USB 3.1 Gen 1 root port" }] }) },
    Wire { from: "main", to: "mics", bus: "USB 2.0", kind: "data", note: "USB Audio Class 1.0, 16 kHz", datasheets: &["rpi-rp1", "seeed-respeaker-v3"], rate: Some(Rate { value: 480e6, unit: "bit/s", source: "USB 2.0 high speed", limits: &[Limit { node: "main", max: 480e6, source: "rpi-rp1: Ch.5 p.62 two USB 2.0 HS/FS/LS bus instances" }] }) },
    Wire { from: "camera", to: "ser", bus: "CSI-2, 2 lanes, 200 mm FPC", kind: "data", note: "the camera's own ribbon to the serializer board in the head", datasheets: &["rpi-cm3-brief", "rpi-imx708-driver", "adi-max96717"], rate: Some(Rate { value: 900e6, unit: "bit/s per lane", source: "rpi-imx708-driver: link frequency 450 MHz, DDR", limits: &[Limit { node: "ser", max: 2.5e9, source: "adi-max96717: CSI-2 input 108 Mbps-2.5 Gbps per lane, p.1 / p.35" }] }) },
    Wire { from: "ser", to: "des", bus: "GMSL2 6 Gbit/s, 50 Ω coax, power over coax", kind: "data", note: "Times XF-178 coax straight through the neck tubes; the 0.70 m stroke is taken up in a service loop (R ≥ 38 mm) in the base; I2C back channel to the sensor", datasheets: &["adi-max96717", "adi-max96714", "times-xf178"], rate: Some(Rate { value: 6e9, unit: "bit/s", source: "GMSL2 fixed forward rate", limits: &[Limit { node: "ser", max: 6e9, source: "adi-max96717: 3 or 6 Gbps forward, p.1" }, Limit { node: "des", max: 6e9, source: "adi-max96714: 6 Gbps with the MAX96717, p.1" }] }) },
    Wire { from: "des", to: "main", bus: "CSI-2, 2 lanes, 200 mm FPC", kind: "data", note: "official Pi 5 camera cable; the deserializer sits by the Pi's connector", datasheets: &["adi-max96714", "rpi5-brief", "rpi-camera-cable"], rate: Some(Rate { value: 1.2e9, unit: "bit/s per lane", source: "[D] MAX96714 output, 100 Mbps steps: 2 × 1.2 ≥ 2 × 0.9 Gbps in", limits: &[Limit { node: "des", max: 2.5e9, source: "adi-max96714: CSI-2 output 80 Mbps-2.5 Gbps per lane, p.1 / p.31" }, Limit { node: "main", max: 1.5e9, source: "rpi5-brief: four-lane 1.5 Gbps MIPI transceivers, p.1" }] }) },
    Wire { from: "main", to: "headir", bus: "GPIO strobe", kind: "data", note: "LED current pulse during each head-camera exposure (driver: DEVICES)", datasheets: &["osram-sfh4715as"], rate: None },
    Wire { from: "dcdc5", to: "headir", bus: "5 V LED supply", kind: "power", note: "1 A per LED during the pulse", datasheets: &["osram-sfh4715as"], rate: None },
    Wire { from: "main", to: "ring", bus: "SPI1 (GPIO18-21) 10 MHz, + XLAT and BLANK on GPIO", kind: "data", note: "TLC5947 at VCC 3.3 V so the Pi's 3.3 V logic meets VIH", datasheets: &["ti-tlc5947", "rpi-rp1"], rate: Some(Rate { value: 10e6, unit: "Hz", source: "[D] clk_sys 200 MHz ÷ 20", limits: &[Limit { node: "ring", max: 15e6, source: "ti-tlc5947: SCLK 15 MHz cascaded, §6.3 p.5" }] }) },
    Wire { from: "main", to: "safety", bus: "UART2 (GPIO4/5) to LIN1/SCI1, 460800 baud", kind: "data", note: "motion requests, status, heartbeat (vigil-safety link); not UART1 (GPIO0/1 are the HAT ID EEPROM pins); SCI at VCLK 75 MHz: P = 9, M = 2, U = 6 gives 460688 baud (−0.024 %)", datasheets: &["ti-tms570lc4357", "ti-spnu563", "rpi-rp1", "arm-pl011"], rate: Some(Rate { value: 460_800.0, unit: "bit/s", source: "[D] request 12 B + status 19 B well inside a 20 ms control period", limits: &[Limit { node: "main", max: 921_600.0, source: "arm-pl011: maximum 921600 bps in UART mode, §2.1 p.2-2" }, Limit { node: "safety", max: 2_343_750.0, source: "ti-spnu563: LIN/SCI max baud VCLK/32 (§29.1.1 p.1622), at VCLK 75 MHz [D]" }] }) },
    Wire { from: "safety", to: "drivers", bus: "CAN 2.0B 500 kbit/s", kind: "data", note: "allowed commands (CANopen, 11-bit base frames)", datasheets: &["ti-tms570lc4357", "maxon-epos4-6020-sto"], rate: Some(Rate { value: 500e3, unit: "bit/s", source: "[D] one of the EPOS4's fixed rates", limits: &[Limit { node: "safety", max: 1e6, source: "ti-tms570lc4357: DCAN bit rates up to 1 Mbit/s, §7.8.1 p.187" }, Limit { node: "drivers", max: 1e6, source: "maxon-epos4-6020-sto: CAN max 1 Mbit/s, Table 2-5" }] }) },
    Wire { from: "safety", to: "neck", bus: "CAN 2.0B 500 kbit/s", kind: "data", note: "the same bus as the drive drivers (a third CANopen node)", datasheets: &["ti-tms570lc4357", "maxon-epos4-6020-sto"], rate: Some(Rate { value: 500e3, unit: "bit/s", source: "[D] the drive bus's rate", limits: &[Limit { node: "safety", max: 1e6, source: "ti-tms570lc4357: DCAN bit rates up to 1 Mbit/s, §7.8.1 p.187" }, Limit { node: "neck", max: 1e6, source: "maxon-epos4-6020-sto: CAN max 1 Mbit/s, Table 2-5" }] }) },
    Wire { from: "safety", to: "drivers", bus: "STO, 2 channels, 24 V", kind: "safety", note: "safe torque off, in series with the relay's off-delayed contacts; logic 1 > 15 V needs the regulated 24 V rail, not the pack", datasheets: &["maxon-sto-card", "ti-tms570lc4357"], rate: None },
    Wire { from: "safety", to: "brake_driver", bus: "GIO enable to the TPS272C45, PWM hold ≤ 1 kHz", kind: "safety", note: "release on motor power + motion (vigil-safety brake output); hold at half voltage", datasheets: &["ti-tps272c45", "ti-tms570lc4357"], rate: None },
    Wire { from: "encoders", to: "safety", bus: "eQEP 1, 2 via RS422 receivers", kind: "data", note: "independent speed monitoring", datasheets: &["ti-tms570lc4357", "maxon-enx16"], rate: Some(Rate { value: 52_966.0, unit: "Hz", source: "encoder channel frequency at 12.5 rad/s wheel: 1024 CPT × 26 × 12.5 / 2π (links.rs)", limits: &[Limit { node: "encoders", max: 1.6e6, source: "maxon-enx16: max operating frequency 1600 kHz, p.464" }, Limit { node: "safety", max: 18.75e6, source: "ti-tms570lc4357: QEP input period ≥ 2 tc(VCLK3) + 6-cycle filter, Table 7-13, at VCLK3 150 MHz (Table 5-2)" }] }) },
    Wire { from: "encoders", to: "drivers", bus: "encoder X5: channels A, B, I differential (RS422)", kind: "data", note: "the drive's own position and speed loop; the same line driver feeds the safety controller's RS422 receivers", datasheets: &["maxon-epos4-6020-sto", "maxon-enx16"], rate: Some(Rate { value: 52_966.0, unit: "Hz", source: "encoder channel frequency at 12.5 rad/s wheel: 1024 CPT × 26 × 12.5 / 2π (links.rs)", limits: &[Limit { node: "encoders", max: 1.6e6, source: "maxon-enx16: max operating frequency 1600 kHz, p.464" }, Limit { node: "drivers", max: 6.25e6, source: "maxon-epos4-6020-sto: encoder input RS422, max 6.25 MHz, Table 2-5" }] }) },
    Wire { from: "drivers", to: "motors", bus: "EC motor windings 1-3 (X3a / X3b)", kind: "power", note: "each EPOS4 commutates its own wheel motor", datasheets: &["maxon-epos4-6020-sto", "maxon-eci40"], rate: None },
    Wire { from: "motors", to: "drivers", bus: "Hall sensors 1-3 (X4)", kind: "data", note: "block commutation from the motor's Hall sensors, powered from the drive", datasheets: &["maxon-epos4-6020-sto", "maxon-eci40"], rate: None },
    Wire { from: "neck", to: "lift", bus: "EC motor windings 1-3 (X3a / X3b)", kind: "power", note: "the neck's EPOS4 commutates the lift motor", datasheets: &["maxon-epos4-6020-sto", "maxon-eci40"], rate: None },
    Wire { from: "lift", to: "neck", bus: "Hall sensors 1-3 (X4)", kind: "data", note: "the lift motor's Hall sensors to the neck's EPOS4", datasheets: &["maxon-epos4-6020-sto", "maxon-eci40"], rate: None },
    Wire { from: "cliff", to: "safety", bus: "I2C 400 kHz", kind: "data", note: "all four start at 0x52 (7-bit 0x29): at boot all XSHUT low, then each raised in turn and given its own address with VL53L4CD_SetI2CAddress(); 4 XSHUT lines on safety-controller GIOs", datasheets: &["st-vl53l4cd", "st-um2931", "ti-tms570lc4357"], rate: Some(Rate { value: 400e3, unit: "Hz", source: "I2C fast mode, the safety controller's maximum", limits: &[Limit { node: "cliff", max: 1e6, source: "st-vl53l4cd: Table 5 p.13, fast mode plus 1000 kHz" }, Limit { node: "safety", max: 400e3, source: "ti-tms570lc4357: f(SCL) 400 kHz max, Table 7-30 p.191 (no fast mode plus)" }] }) },
    Wire { from: "bumper", to: "safety", bus: "ADC × 4 (1k2 end resistor, window)", kind: "data", note: "each safety edge read as a resistance: rest ≈ 1.2 kΩ, pressed < 400 Ω, open circuit = fault", datasheets: &["mayser-sk-eks", "ti-tms570lc4357"], rate: None },
    Wire { from: "relay", to: "safety", bus: "GIO × 2 (instantaneous safety contacts)", kind: "safety", note: "both channels monitored: the controller sees the e-stop at once and brakes before the relay's delayed contacts open", datasheets: &["omron-g9se", "ti-tms570lc4357"], rate: None },
    Wire { from: "clutch", to: "safety", bus: "GIO", kind: "data", note: "gold-contact microswitch", datasheets: &["ti-tms570lc4357", "omron-d2f"], rate: None },
    Wire { from: "main", to: "network", bus: "Wi-Fi", kind: "data", note: "HTTPS with rustls to /device/v1 (vigil-uplink to vigil-cloud)", datasheets: &[], rate: None },
];

pub const WIRING_RULES: &[&str] = &[
    "The safety controller alone enables motor torque; the main computer can only request motion.",
    "Bumpers, cliff sensors, wheel encoders, the e-stop contacts and the neck clutch switch go to the safety controller, so a crash of the main computer still stops the robot.",
    "The e-stop opens the safety relay's inputs: the safety controller brakes at once, and after the 1.5 s off-delay the relay removes safe torque off and the brake feed in hardware, independent of both computers.",
    "The motor bus is CAN 2.0B: the TMS570LC4357's DCAN modules are CAN 2.0B, not CAN FD (SPNS195C §1.1).",
];

pub fn wiring_is_consistent() -> Result<(), String> {
    for w in WIRES {
        for end in [w.from, w.to] {
            if !WIRE_NODES.iter().any(|n| n.id == end) {
                return Err(format!("wire {} -> {} names unknown node {end}", w.from, w.to));
            }
        }
        for id in w.datasheets {
            if datasheets::find(id).is_none() {
                return Err(format!("wire {} -> {} cites unknown datasheet {id}", w.from, w.to));
            }
        }
    }
    Ok(())
}

pub fn bom() -> String {
    let mut s = String::from("# Care robot: bill of materials\n\nGenerated by `vigil_robot_files` (crate vigil-hw). Prototype = the planned hackathon build on QNX Everywhere; product = the planned medical-grade build on QNX OS for Safety. No part has been bought, built or bench-tested. \"Verified\" = every vendor figure in the key specification is read from an indexed vendor datasheet (hardware/DATASHEETS.md); figures computed from them (margins, shares, forces) are vigil-hw's [P]. \"Partly verified\" = some figures rest on inputs without a datasheet [M], or some of the line's parts are not chosen yet (each named under Open).\n\n| subsystem | prototype | product | key specification | status | datasheets |\n|---|---|---|---|---|---|\n");
    for b in BOM {
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} | {} |",
            b.subsystem,
            b.prototype,
            b.product,
            b.key_spec,
            b.status,
            if b.datasheets.is_empty() { "–".to_string() } else { b.datasheets.join(", ") }
        );
    }
    s.push_str("\n## Open\n\nWhat the design cannot yet verify, and why:\n\n");
    for (item, reason) in open_items(&RobotDesign::DEFAULT) {
        let _ = writeln!(s, "- **{item}**: {reason}");
    }
    s.push_str("\n## Evaluated and not chosen\n\n");
    for (option, why, ids) in EVALUATED {
        let _ = writeln!(s, "- **{option}**: {why} ({})", ids.join(", "));
    }
    s
}

/// Every evaluated option rests on indexed documents.
pub fn evaluated_is_backed() -> Result<(), String> {
    for (option, _, ids) in EVALUATED {
        for id in *ids {
            if datasheets::find(id).is_none() {
                return Err(format!("{option}: {id} is not indexed"));
            }
        }
    }
    Ok(())
}

/// The open list with its computed numbers filled in.
pub fn open_items(d: &RobotDesign) -> Vec<(String, String)> {
    let step_mm = crate::stability::caster_step_limit_m(d) * 1000.0;
    let mut fill = vec![
        ("{STEP}", format!("{step_mm:.0}")),
        ("{WHEEL_STEP}", format!("{:.1}", crate::stability::drive_wheel_step_limit_m(d) * 1000.0)),
        ("{SHARE}", format!("{:.0}", crate::suspension::nominal_share(d) * 100.0)),
        ("{ROLL}", format!("{:.0}", crate::stability::roll_onset_push_n(d))),
    ];
    // The e-stop while backing: its lift shares at the neck down and out, and the least tip
    // acceleration over the band's edges and the springs' share at each neck.
    let backing: Vec<f64> = crate::suspension::own_loads(d).iter().filter(|l| l.name == crate::suspension::BACKING_E_STOP).map(|l| l.lift_share).collect();
    let tips = crate::suspension::backing_e_stop_tips(d);
    let tip_at = |neck: f64| tips.iter().filter(|t| t.0 == neck).map(|t| t.2).fold(f64::INFINITY, f64::min);
    let (tip0, tip1) = (tip_at(0.0), tip_at(d.neck_max));
    fill.extend([
        ("{BRAKE_DECEL}", format!("{:.2}", d.brake_decel())),
        ("{BACK0}", format!("{:.0}", backing[0] * 100.0)),
        ("{BACK1}", format!("{:.0}", backing[1] * 100.0)),
        ("{TIP0}", format!("{tip0:.1}")),
        ("{TIP1}", format!("{tip1:.1}")),
        ("{M0}", format!("{:.1}", tip0 / d.brake_decel())),
        ("{M1}", format!("{:.1}", tip1 / d.brake_decel())),
        ("{CREEP}", format!("{:.2}", crate::charge::CREEP_M_S)),
        ("{CREEP_MS}", format!("{:.1}", 1e3 * crate::charge::CREEP_M_S / d.brake_decel())),
    ]);
    fill.extend([
        ("{CLIFF}", format!("{:.0}", d.cliff_drop * 1e3)),
        ("{RAMP}", {
            let r = crate::routes::ROUTE_RAMP;
            format!("The requirement (`routes::ROUTE_RAMP`): {} The noise-free rule (MuJoCo, the trip less the cliff ToF's ± {:.0} %, DS13812 Table 17) allows a {:.1} mm feathered ramp at 1:{:.0} to 1:{:.0} (`rise_max_margin_m`), but the pre-registered cliff noise check (docs/results/cliff_noise.md) fails on all 18 crossings it registered (6.4 mm at 1:8, 1:12 and 1:20; the 12 at 1:12 and 1:20, the gradients this requirement now uses, fail alike). False stops come in 0.55-25 % of crossings with independent noise, a per-unit offset or all offset, and in 67-100 % for a unit reading 4 % long with noise, against its 0.1 % rule (Clopper-Pearson 95 % upper bound), so no ramp until one passes it. The same check finds the cliff stop missing its design drop at the room speed, and a unit reading 4 % short missing it at every speed with noise-free readings and in 54-99.9 % of approaches with noise (audit ledger N-31): the robot does not operate where a step-down exists on its routes, the installer confirms none in its zones at commissioning, and real drops are keep-out in the commissioned map. The sourced lipped mats (EZ-ACCESS TRANSITIONS, 1/2 in and 3/4 in) are excluded; no maker's sheet found states a feathered edge.", r.requirement(), crate::routes::CLIFF_TOF_ACCURACY_FRAC * 100.0, r.rise_max_margin_m * 1e3, r.run_per_rise, r.run_per_rise_gentlest)
        }),
    ]);
    fill.extend(crate::radio::open_placeholders());
    fill.extend(crate::charge::open_placeholders(d));
    OPEN.iter().map(|(i, r)| (i.to_string(), fill.iter().fold(r.to_string(), |t, (k, v)| t.replace(k, v)))).collect()
}

pub fn wiring() -> String {
    let mut s = String::from("# Care robot: power and data wiring\n\nGenerated by `vigil_robot_files` (crate vigil-hw) from the structured wiring list that the website also draws. Every data link's rate is checked against what each end is rated for.\n\n| from | to | bus | kind | rate (rated ends) | note | datasheets |\n|---|---|---|---|---|---|---|\n");
    let label = |id: &str| WIRE_NODES.iter().find(|n| n.id == id).map(|n| n.label).unwrap_or(id).to_string();
    let si = |v: f64| {
        if v >= 1e9 {
            format!("{:.2} G", v / 1e9)
        } else if v >= 1e6 {
            format!("{:.2} M", v / 1e6)
        } else if v >= 1e3 {
            format!("{:.1} k", v / 1e3)
        } else {
            format!("{v:.0} ")
        }
    };
    for w in WIRES {
        let rate = match (&w.rate, w.kind, is_level_line(w)) {
            (Some(r), _, _) => format!(
                "{}{} ({})",
                si(r.value),
                r.unit,
                r.limits.iter().map(|l| format!("{} ≤ {}{}", label(l.node), si(l.max), r.unit)).collect::<Vec<_>>().join("; ")
            ),
            (None, "data", true) | (None, "safety", _) => "level line".into(),
            (None, "data", false) => "radio".into(),
            _ => "–".into(),
        };
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} | {} | {} |",
            label(w.from),
            label(w.to),
            w.bus,
            w.kind,
            rate,
            w.note,
            if w.datasheets.is_empty() { "–".to_string() } else { w.datasheets.join(", ") }
        );
    }
    s.push_str("\nRules:\n");
    for r in WIRING_RULES {
        let _ = writeln!(s, "- {r}");
    }
    s
}

pub fn datasheet_index() -> String {
    let mut s = String::from("# Datasheet index\n\nGenerated by `vigil_robot_files` (crate vigil-hw, `src/datasheets.rs`). The PDFs are in the planning repository's `reference/datasheets/` (vendor copyright, not committed); `vigil_robot_files --check --datasheets DIR` re-hashes them. A URL is listed only where a download from it was checked byte-identical with the indexed file, or for web pages, the page that was read.\n\n");
    for d in INDEX {
        let _ = writeln!(s, "## {} ({})\n", d.title, d.id);
        let _ = writeln!(s, "- vendor: {}\n- document: {}", d.vendor, d.document);
        if let Some(f) = d.file {
            let _ = writeln!(s, "- file: `{f}`\n- sha256: `{}`", d.sha256.unwrap_or(""));
        }
        if let Some(u) = d.url {
            let _ = writeln!(s, "- url: {u}");
        }
        if !d.numbers.is_empty() {
            s.push_str("\n| quantity | value | where |\n|---|---|---|\n");
            for n in d.numbers {
                let _ = writeln!(s, "| {} | {} | {} |", n.quantity, n.value, n.location);
            }
        }
        s.push('\n');
    }
    s
}

/// DESIGN.md › Layout: where the parts are (layout.rs) and what the clearance checks found.
fn layout_section(s: &mut String, d: &RobotDesign) {
    use crate::layout as l;
    let t = l::lower_deck_thickness(d, MassModel::others_than_ballast(d, 0.0));
    let (n, len, foot) = l::neck_tubes(d);
    let (_, blind) = l::lidar_blind_sector_deg(d);
    let band = l::lidar_band(d);
    let ps = l::pack_size(d);
    s.push_str("\n## Layout (computed, layout.rs)\n\n| item | where |\n|---|---|\n");
    let _ = writeln!(s, "| shell | skirt Ø {:.0} mm behind the bumper (band thickness {:.0} mm + {:.0} mm travel), wall Ø {:.0} mm to {:.0} mm, dome to {:.0} mm |", 2000.0 * l::skirt_outer_radius(d), 1000.0 * l::BUMPER_BAND_THICKNESS_M, 1000.0 * d.bumper_travel, 2000.0 * d.base_radius, 1000.0 * l::wall_top(d), 1000.0 * d.base_height);
    let _ = writeln!(s, "| lower deck (ballast) | steel Ø {:.0} mm × {:.1} mm at {:.0} mm ground clearance, under the drivetrain; thickness solved for the mass target |", 2000.0 * l::lower_deck_radius(d), 1000.0 * t, 1000.0 * l::LOWER_DECK_BOTTOM_M);
    let _ = writeln!(s, "| upper deck (chassis) | aluminium Ø {:.0} mm × {:.0} mm at {:.0} mm, wheel wells and the neck bore |", 2000.0 * l::upper_deck_radius(d), 1000.0 * l::UPPER_DECK_THICKNESS_M, 1000.0 * l::UPPER_DECK_Z_M);
    let _ = writeln!(s, "| drive, per side | wheel at ±{:.0} mm, holding brake on the axle, gearmotor inboard (Ø {:.0} × {:.0} mm) |", 1000.0 * d.wheel_offset, 1000.0 * d.motor_diameter, 1000.0 * d.motor_length);
    let _ = writeln!(s, "| casters | 4 × Ø {:.0} mm on a {:.0} mm circle at ±30°/±150°, housings Ø {:.0} mm on the lower deck |", 2000.0 * d.caster_radius, 1000.0 * d.contact_radius, 2000.0 * d.caster_housing_radius);
    let _ = writeln!(s, "| battery packs | {:.0} × {:.0} × {:.0} mm each (cells {}×{}×{}), at x = ±{:.0} mm on the lower deck |", 1000.0 * ps[0], 1000.0 * ps[1], 1000.0 * ps[2], l::PACK_GRID[0], l::PACK_GRID[1], l::PACK_GRID[2], 1000.0 * l::pack_x(d));
    let _ = writeln!(s, "| neck | telescope of {n} tubes × {:.0} mm (overlap {:.0} mm); the fixed tube stands at the centre from {:.0} mm; head cables run inside it |", 1000.0 * len, 1000.0 * d.neck_overlap, 1000.0 * foot);
    let _ = writeln!(s, "| LiDAR | {:.0} mm ahead of the centre; the dome's 360° window spans its optical band {:.1}-{:.1} mm; the neck hides {:.1}° behind it |", 1000.0 * d.lidar_x, 1000.0 * band[0], 1000.0 * band[1], blind);
    let f = l::findings(d);
    if f.is_empty() {
        s.push_str("\nClearance checks (every part inside the shell, no two parts overlapping, nothing in the LiDAR band outside the blind sector; neck retracted, half and fully out): no findings.\n");
    } else {
        s.push_str("\nClearance findings:\n\n");
        for x in &f {
            let _ = writeln!(s, "- {}", x.text);
        }
    }
}

/// DESIGN.md › Sensing near the robot: the contact-safe speed and the D435
/// mount decision, level against tilted, with the near-floor coverage split.
fn sensing_near_the_robot(s: &mut String, d: &RobotDesign) {
    let level = RobotDesign { depth_camera_tilt_deg: 0.0, ..*d };
    s.push_str("\n## Sensing near the robot (computed)\n\n");
    let _ = writeln!(
        s,
        "Contact-safe speed: the bumper band absorbs a contact up to {:.3} m/s (of its {:.0} mm travel, {:.0} mm go before a switch closes; the other {:.0} mm cover {:.0} ms debounce + one {:.0} ms controller tick at that speed plus braking at {:.1} m/s²). The main computer's speed and separation monitoring caps the speed near obstacles at {:.3} m/s, {:.2} × that ({}).",
        d.contact_absorb_speed(),
        d.bumper_travel * 1000.0,
        d.bumper_pretravel * 1000.0,
        d.bumper_usable_travel() * 1000.0,
        d.bumper_debounce_s * 1000.0,
        1000.0 / d.safety_tick_hz,
        d.max_brake,
        d.contact_safe_speed_m_s(),
        d.contact_speed_margin,
        "`RobotDesign::contact_safe_speed_m_s()`"
    );
    let _ = writeln!(
        s,
        "\nD435 mount: {:.0} mm high, tilted {:.0}° up (depth field {:.0}° × {:.0}°, D400 datasheet Table 3-11). Distances are from the base centre.\n",
        d.depth_camera_height * 1000.0,
        d.depth_camera_tilt_deg,
        d.depth_fov_h_deg,
        d.depth_fov_v_deg
    );
    let _ = writeln!(s, "| quantity | level | {:.0}° up |\n|---|---|---|", d.depth_camera_tilt_deg);
    for x in [0.6, 1.0, 1.4, LOOK_PAUSE_M] {
        let (a, b) = (level.depth_view_edges(x), d.depth_view_edges(x));
        let _ = writeln!(s, "| view top / bottom at {x:.1} m | {:.2} / {:.2} m | {:.2} / {:.2} m |", a[0], a[1], b[0], b[1]);
    }
    let _ = writeln!(s, "| floor in view from | {:.2} m | {:.2} m |", level.depth_visible_from(0.0), d.depth_visible_from(0.0));
    let _ = writeln!(s, "| 5 cm obstacle in view from | {:.2} m | {:.2} m |", level.depth_visible_from(0.05), d.depth_visible_from(0.05));
    for (name, h) in DEPTH_POSTURES_M {
        let _ = writeln!(s, "| person {name} ({h:.2} m) whole from | {:.2} m | {:.2} m |", level.depth_whole_from(h), d.depth_whole_from(h));
    }
    // Vertical angle a single view needs to hold the floor and a 0.9 m head at 0.6 m.
    let x = 0.6 - d.depth_camera_mount()[0];
    let z = d.depth_camera_height;
    let need = ((0.9 - z) / x).atan().to_degrees() + (z / x).atan().to_degrees();
    let _ = writeln!(
        s,
        "\nDecision [D]: tilt {:.0}° up. At the {LOOK_PAUSE_M:.1} m look pause the view runs from the floor to {:.2} m, so a person seated on a chair is whole there (the level view stops at {:.2} m). The cost is the near floor: it enters the view at {:.2} m instead of {:.2} m.",
        d.depth_camera_tilt_deg,
        d.depth_view_edges(LOOK_PAUSE_M)[0],
        level.depth_view_edges(LOOK_PAUSE_M)[0],
        d.depth_visible_from(0.0),
        level.depth_visible_from(0.0)
    );
    let _ = writeln!(
        s,
        "Inside that distance: the LiDAR plane at {:.2} m sees anything taller than it; the cliff ToF spots ({:.2} m out) see drops; the bumper band ({:.0}-{:.0} mm) closes on contact, and the contact-safe speed keeps that contact within its travel; obstacles lower than the LiDAR plane were in the depth view farther out ({:.2} m and beyond) and stay in the costmap. No second, downward depth view is needed for driving.",
        d.lidar_height,
        d.cliff_spots()[0][0].hypot(d.cliff_spots()[0][1]),
        d.bumper_z0 * 1000.0,
        d.bumper_z1 * 1000.0,
        d.depth_visible_from(0.05)
    );
    let _ = writeln!(
        s,
        "Nearer than {:.2} m the D435 no longer holds a person sitting on the floor whole, and at 0.6 m no tilt could (the floor and a 0.9 m head span {need:.0}°, the D435 has {:.0}°): there the head camera, pitched down and lit by the head IR LEDs, is the view of the person.",
        d.depth_whole_from(0.9),
        d.depth_fov_v_deg
    );
}

/// The ramp a threshold on a route needs, from `routes::ROUTE_RAMP` and the MuJoCo runs behind it.
fn route_ramp_text(d: &RobotDesign) -> String {
    let r = crate::routes::ROUTE_RAMP;
    let hm = r.rise_max_margin_m;
    let trip = d.cliff_trip_range() * 1e3;
    let frac = crate::routes::CLIFF_TOF_ACCURACY_FRAC;
    // The excess that leaves no margin: e = trip − frac·(floor range + e).
    let e_max = (trip - frac * d.cliff_floor_range() * 1e3) / (1.0 + frac);
    format!(
        "**Requirement [P]: {}** (`routes::ROUTE_RAMP`.) The noise-free rule gives a ramp: {:.1} mm at 1:{:.0} to 1:{:.0} (`rise_max_margin_m`; a feathered wedge each side of a {:.0} mm strip [D], {:.0} mm long). Its rule, fixed before the value was chosen: the largest tested rise at which, at every gradient stated, all 6 of the robot alone's runs pass (head-on and at 30°, at the creep and slow test speeds and the room speed) and the worst cliff excess stays below the {trip:.1} mm trip less the cliff ToF's accuracy at that reading, ± {:.0} % of it (DS13812 §6.4 Table 17, gray 17 %, indoor, 33 ms timing budget, `routes::CLIFF_TOF_ACCURACY_FRAC`): about {e_max:.1} mm of excess at the flat-floor range of {:.1} mm; every lower tested rise too (ramp trip margin, hardware/robot/MUJOCO_CHECKS.md). 6.4 mm reads 19-21 mm (margin −0.0 to +1.9 mm: at 1:8 its worst reading, 21.2 mm against a 21.2 mm limit, fails the strict test, so the gradients that pass at 6.4 mm are 1:12 and 1:20); 8.0 mm reads 25-28 mm, past it, though every run passes up to 11 mm at 1:8 (12 mm fails at the room speed, 37 mm; 12.7 mm whatever the gradient). That rule's trip is mjcf_check's single reading every 10 ms. The noise check (docs/results/cliff_noise.md, pre-registered in docs/results/CLIFF_NOISE_PREREG.txt) replays DS13812's noise through the product's own filter (2 consecutive readings past the trip, 33 ms apart). It ran on the 18 crossings it registered: 6.4 mm at 1:8, 1:12 and 1:20, head-on and at 30°, at the creep and slow test speeds and the room speed. It fails on every one against its ≤ 0.1 % false-stop rule (Clopper-Pearson 95 % upper bound). False stops come in 0.55-12.7 % of crossings with independent noise, 3.65-25.3 % with a per-unit offset (50/50), 7.4-11.4 % all offset, and 67.3-100 % for a unit reading 4 % long with noise. With noise-free readings that unit false-stops on none, but at 1:8 head-on at the room speed its highest reading, 404.466 mm, is 0.034 mm below the 404.5 mm at which it rounds to 405 mm and trips. The 12 crossings at 1:12 and 1:20, the gradients this requirement now uses, read the same, except all offset at 7.4-9.1 % (its 11.4 % is at 1:8). So no ramp is allowed until a ramp passes that check. AD M's 15 mm, the building norm, is far beyond what the robot crosses. As its front casters top a threshold the base is raised and pitched while the forward cliff spots, {:.0} mm ahead of them, already see the original floor beyond it: in MuJoCo the excess is the base's pitch and heave at the beam (the ray-geometry term is 0, roll adds up to 5 mm at 30°), so the rise sets the reading and the gradient changes it little. The sourced lipped mats are excluded either way: the EZ-ACCESS TRANSITIONS Angled Entry Mat [DS ezaccess-transitions-mat], which \"tapers to approximately .125\\\" at the bottom\", comes at 1/2 in and 3/4 in (12.7 and 19.05 mm); no maker's sheet found states a feathered edge (EZ-ACCESS's threshold line states none; PVI's and Schlüter's pages could not be read).",
        r.requirement(),
        hm * 1e3,
        r.run_per_rise,
        r.run_per_rise_gentlest,
        r.strip_m * 1e3,
        r.length_m(hm) * 1e3,
        frac * 100.0,
        d.cliff_floor_range() * 1e3,
        d.cliff_look_ahead() * 1e3
    )
}

/// The cliff noise check's outcome (vigil-world vigil_cliff_noise, docs/results/cliff_noise.md, generated at ffc5453a,
/// pre-registered in docs/results/CLIFF_NOISE_PREREG.txt, sha256 061c3f64…), as it reported; the audit ledger's N-31.
const CLIFF_NOISE_VERDICT: &str = "it fails (outcome (b), audit ledger N-31). The cliff stop does not reliably detect its 30 mm / 45° design drop at the room speed under DS13812's ± 4 %: head-on 164 of 10 000 approaches missed with independent noise (290 at 30°), 437 with a per-unit offset (50/50) and 779 all offset; the 5° step-down (26.4 mm) 1445. At the slow test speed independent noise misses none, but a per-unit offset misses 3-133 and all offset about 830-2420. A unit reading 4 % short with noise-free readings never detects the 30 mm drop at any speed (10 000 of 10 000 missed): its reading is 26 mm of excess against the 36.8 mm trip. With noise the same unit misses 5425-9993 of 10 000: the 30 mm drop 9713 / 9740 at the room speed (head-on / 30°) and 5425 / 6014 at the slow test speed, the 26.4 mm step-down 9987 / 9993 and 9780 / 9806. No speed cap fixes that unit, so none is used as the safeguard. Interim limit: the robot does not operate where a step-down exists on its routes (below). Candidates, each to be pre-registered under the same rule: a lower trip (possible now that no ramp is allowed; its added gate a flat-floor false-stop rate under hard braking and acceleration, on carpet and over floor flatness), a per-unit offset calibration at commissioning (its residual is [M], so it passes only on a bench measurement), an IMU (pitch only: it does nothing for a drop seen with the base level), a steeper beam, k-of-n filtering, or a second ToF per corner. It still improves on the earlier 30 mm drop / 42.4 mm trip, which detects worse.";

/// Bosch Sensortec BMI088 accelerometer [DS bosch-bmi088, technical data]: "zero offset (typ.
/// over life-time) ± 20 mg", "TCO ± 0.2 mg/K", "noise density (typ.) 175 μg/√Hz".
const BMI088_OFFSET_G: f64 = 0.020;
const BMI088_TCO_G_PER_K: f64 = 0.0002;
const BMI088_NOISE_G_RT_HZ: f64 = 175e-6;
/// The pitch-correction error budget's conditions [D]: a 20 K swing from the commissioning
/// calibration (on the level dock), and a 10 Hz pitch filter for the 100 Hz cliff loop.
const IMU_TEMP_SWING_K: f64 = 20.0;
const IMU_BAND_HZ: f64 = 10.0;

/// The robot's routes (a commissioning requirement), the cliff stop's trip and the hardware
/// alternative for a site that cannot ramp.
fn routes_section(s: &mut String, d: &RobotDesign) {
    use crate::stability;
    let xc = d.caster_positions()[0][0];
    s.push_str("\n## Routes and the cliff stop (commissioning requirement)\n\n");
    let _ = writeln!(s, "Requirement [D]: every route the robot drives (its parking place → each delivery place → the dock) is threshold-free (a ramp is allowed only once one passes the cliff noise check, below), it has no step-down, and the robot works only inside the suite, never through the entry door. This is an installation and commissioning requirement on the site, checked at commissioning (the route survey), not a capability of the robot.\n");
    let _ = writeln!(s, "Why: the building norm lets a dwelling's threshold be raised. UK Approved Document M vol. 2 (2024 amendments), cl. 2.7(e): \"{}\" ({}).", crate::routes::ADM_THRESHOLD_QUOTE, crate::routes::ADM_V2_URL);
    let _ = writeln!(s, "The robot needs better than that: head-on its drive wheels lift themselves over {:.1} mm only at μ {:.2} (quasi-static, drive-wheel suspension above), and in MuJoCo it climbs a square step in 4 of 24 runs (the chamfered one in none), never at every speed and approach (threshold table, hardware/robot/MUJOCO_CHECKS.md).\n", stability::drive_wheel_step_limit_m(d) * 1e3, d.floor_friction);
    let _ = writeln!(s, "{}\n", route_ramp_text(d));
    s.push_str("The sim's routes meet it: every door in vigil-world's apartment (`apartment.rs`) and in vigil-wing's wing (`layout.rs`) has `sill_m` 0.0, and the MuJoCo floor is one plane.\n\n");
    let _ = writeln!(s, "Test speeds [D], not product behaviour: the robot-alone threshold, ramp, step-down and cliff-noise runs drive at {:.4} m/s (`test_speed_creep_m_s`) and {:.4} m/s (`test_speed_slow_m_s`) besides the room speed. Both are kept at their recorded values: vigil-hw `hitch::dock_speed_m_s` and `hitch::push_speed_m_s` for the default design, the walker hitch's dock and push speeds, before vigil-hw removed the hitch (walker delivery descoped 2026-11-15), so the pre-registered rules and the recorded results stay reproducible.\n", d.test_speed_creep_m_s, d.test_speed_slow_m_s);
    let _ = writeln!(s, "Cliff trip [P]: the shallowest step down the robot must not take is the one that tilts its base past {:.0}° (`max_tilt_deg` [D]). The front casters roll off the edge while the rear casters stay up, and the base, set by its casters (the drive wheels follow on their springs), pitches by atan(d / 2·x_c), x_c = {:.1} mm the casters ahead of the axle; so d = 2·x_c·tan {:.0}° = {:.1} mm (`step_down_limit_m`), and the trip is {:.0} mm (`cliff_drop`, rounded down to the millimetre). Along the {:.0}° beams that is a range {:.1} mm over the floor's {:.1} mm (`cliff_trip_range`), which the safety configuration reads from here (vigil-world's robot body, hardware/robot/SAFETY_CHECKS.md). A stair step is far deeper. An unramped threshold can trip it, on the climb (the base tilts on its casters) or over the far edge: that is a safe stop, and the route requirement keeps it off the robot's routes.\n",
        d.max_tilt_deg, xc * 1e3, d.max_tilt_deg, d.step_down_limit_m() * 1e3, d.cliff_drop * 1e3, d.cliff_tilt_deg, d.cliff_trip_range() * 1e3, d.cliff_floor_range() * 1e3);
    let v = d.max_speed_room;
    let _ = writeln!(s, "The stop fits the look-ahead: from the room speed {v:.1} m/s, {:.1} s reaction and braking at {:.1} m/s² take {:.3} m, inside the {:.3} m from the cliff spots to the front casters. MuJoCo drives the robot off a drop 1 mm past the trip and a 150 mm one, at the slow test speed and the room speed (step-down table, hardware/robot/MUJOCO_CHECKS.md); the ramped thresholds' runs check the trip does not stop it on a ramped route.",
        d.reaction_time, d.max_brake, d.stopping_distance(v), d.cliff_look_ahead());
    // The cliff ToF's noise against the trip [P]: DS13812 Table 17's ± 4 % holds for 90 % of readings, at the 33 ms
    // timing budget its tables use; the look-ahead's slack at the room speed in readings.
    let frac = crate::routes::CLIFF_TOF_ACCURACY_FRAC;
    let drop_reading = d.cliff_floor_range() + d.cliff_trip_range();
    let slack = d.cliff_look_ahead() - d.stopping_distance(v);
    let _ = writeln!(s, "That run is noise-free, and its trip is mjcf_check's: one ray reading past the trip, cast every 10 ms. The product's is vigil-safety's CliffFilter: 2 consecutive readings past it (vigil-world `safety_config`, cliff_confirm 2), one every 33 ms per sensor. So mjcf_check is stricter than the product on false stops (the ramp tables) and less strict on detection. The cliff ToF's ± {:.0} % (DS13812 §6.4 Table 17, 90 % of readings, 33 ms timing budget) is ± {:.1} mm at a drop's {:.0} mm reading, so a drop at the trip reads past it only about half the time, and the look-ahead's slack at the room speed, {:.0} mm, is {:.1} readings of 33 ms.\n",
        frac * 100.0, frac * drop_reading * 1e3, drop_reading * 1e3, slack * 1e3, slack / (v * 0.033));
    let _ = writeln!(s, "The reaction time in that budget, `RobotDesign::reaction_time` = {:.1} s, is a [D] figure never derived. The product's chain from a drop's first reading: 33 ms per reading × the 2-reading confirm + the controller's 1 ms tick + the drive's 0.4 ms speed loop (maxon EPOS4), about 67 ms. The noise check (docs/results/cliff_noise.md, pre-registered in docs/results/CLIFF_NOISE_PREREG.txt) replays the noise through the product's own filter and stops the robot with the real controller from each possible confirm: {CLIFF_NOISE_VERDICT}\n", d.reaction_time);
    s.push_str("**Interim limit [D], a commissioning requirement:** the robot does not operate where a step-down exists on its routes. The installer confirms there are no drops in the robot's zones (the commissioning line \"No step-downs in robot zones confirmed\", beside \"Exits confirmed\"), and real drops (stairs, sunken floors, shower steps) are marked keep-out in the commissioned map. The cliff stop stays the last line, not the safeguard: no speed cap is used as one, because a unit reading 4 % short with noise-free readings misses the drop at every speed.\n\n");
    // dr/dα of a beam at α from the vertical, h high: h·sin α / cos² α (the pitch in the beam's plane, the worst case).
    let a = d.cliff_tilt_deg.to_radians();
    let per_rad = d.cliff_height * a.sin() / (a.cos() * a.cos());
    let pitch = |g: f64| g.asin();
    let rows = [
        ("zero offset ±20 mg, uncalibrated", BMI088_OFFSET_G),
        ("after a level calibration at commissioning: TCO ±0.2 mg/K over 20 K [D]", BMI088_TCO_G_PER_K * IMU_TEMP_SWING_K),
        ("noise, 175 μg/√Hz in a 10 Hz band [D]", BMI088_NOISE_G_RT_HZ * IMU_BAND_HZ.sqrt()),
    ];
    let _ = writeln!(s, "Hardware alternative for a site that cannot ramp [D, not in the BOM]: a cliff reading corrected for the base's pitch, the reading less the range the pitch adds (up to h·sin α / cos² α = {:.3} m/rad for a pitch in the beam's plane). Candidate: Bosch Sensortec BMI088 [DS bosch-bmi088], accelerometer ±3 to ±24 g, noise density 175 μg/√Hz, zero offset ±20 mg, TCO ±0.2 mg/K; gyroscope ±125 to ±2000 °/s, 0.014 °/s/√Hz; 2.4-3.6 V, 5.15 mA, SPI or I²C (https://www.bosch-sensortec.com/products/motion-sensors/imus/bmi088/). Its pitch error, as range on a beam:\n", per_rad);
    let _ = writeln!(s, "| error | pitch | range |\n|---|---|---|");
    for (name, g) in rows {
        let _ = writeln!(s, "| {name} | {:.2}° | {:.1} mm |", pitch(g).to_degrees(), pitch(g) * per_rad * 1e3);
    }
    let calibrated = (pitch(rows[1].1) + pitch(rows[2].1)) * per_rad;
    let _ = write!(s, "\nCalibrated, it would hold the trip's reading to {:.1} mm.", calibrated * 1e3);
    s.push_str(" The pitch it removes is the base's own tilt, which on a raised threshold also tells a climb from a drop; how a corrected trip treats a climb's far edge (a real step down of the threshold's height) is not designed. An IMU reads the pitch, not the heave: on the ramps MuJoCo splits the excess into the two (ramp trip margin table), the heave about 60 % of it at every rise (at 6.4 mm, 1:8: 12.5 mm of heave, 8.7 mm of pitch), so an IMU would remove only about 40 %; the heave part could be removed only through a model of the base on its casters [D, not designed]. A real drop is seen with the base still level, so the correction leaves its reading as it is: it would let ramps pass, not catch a drop sooner. Not in the BOM, which has no IMU today.\n");
}

/// The drive-wheel suspension: its design numbers, the share across the operating conditions,
/// the traction limits and the steps it climbs quasi-statically (crate `suspension`, `stability`).
/// The drives' speed loop (`drive`): the law, its numbers and where each comes from.
fn drive_loop_section(s: &mut String, d: &RobotDesign) {
    use crate::drive;
    let law = drive::SpeedLoop::of(d);
    s.push_str("\n## Drive speed loop (computed, drive.rs)\n\n");
    s.push_str("Each EPOS4 runs a PI speed loop on its wheel (\"Velocity regulation is implemented with a digital PI controller\", EPOS4 Firmware Specification §6.2.63), sampled at 0.4 ms, with an anti-windup on the saturated output (Application Notes §2.3.2; the integrator limited to ±Imax, Figure 2-8). The MuJoCo model runs the same law each physics step (hardware/robot/drive_loop.json, checked by hardware/tools/mjcf_check.py). maxon's regulation tuning sets the real gains on the built drive; until then they are these.\n\n");
    let _ = writeln!(s, "| item | value | label |\n|---|---|---|");
    let _ = writeln!(s, "| speed-loop sample Ts | {:.0} µs | [DS] maxon-epos4-6020-sto, maxon-epos4-appnotes |", d.speed_loop_sample_s * 1e6);
    let _ = writeln!(s, "| inertia at the wheel joint (wheel + gearmotor through 26²) | {:.3e} kg·m² | [P] |", drive::wheel_inertia_kgm2(d));
    let _ = writeln!(s, "| the robot's own mass at one wheel, rolling straight | {:.4} kg·m² | [P] m·R²/2 + the above |", drive::robot_inertia_kgm2(d));
    let _ = writeln!(s, "| kp | {:.0} N·m·s/rad at the wheel (a free wheel answers in one sample) | [P] (J_wheel + J_armature)/Ts, rounded |", law.kp);
    let _ = writeln!(s, "| Ti / ki | {:.0} ms / {:.1} N·m/rad (critically damped on the robot's own mass) | [D] 4·J_robot/kp to the ms |", law.ti_s() * 1e3, law.ki);
    let _ = writeln!(s, "| cap: torque and integral | ±{:.2} N·m at the wheel | [P] `wheel_torque_max_nm` |", law.torque_max_nm);
    let cont = drive::continuous_wheel_torque_nm(d);
    let _ = writeln!(s, "| continuous torque at the wheel | {cont:.2} N·m (the motor's nominal torque through the gearhead; the EPOS4's I²t limit falls back to its current; the model does not limit it, and hardware/robot/MUJOCO_CHECKS.md reports each driving case against it) | [P] maxon-eci40 p.306, maxon-epos4-firmware §3.11.2 |");
    let _ = writeln!(s, "| winding thermal time constant (the I²t model's) | {:.1} s | [DS] maxon-eci40 p.306 line 19 |", drive::MOTOR_WINDING_TIME_CONSTANT_S);
    let _ = writeln!(s, "| high-load turn (test load), per wheel | {:.1} N·m at a {:.2} m/s wheel command ({:.0} % of the continuous torque) | [D] the drive table's high load |", drive::HIGH_LOAD_TEST_NM, drive::HIGH_LOAD_TEST_WHEEL_M_S, 100.0 * drive::HIGH_LOAD_TEST_NM / cont);
}

fn suspension_section(s: &mut String, d: &RobotDesign) {
    use crate::{stability, suspension as su};
    let sp = &d.susp_spring;
    let (ma, _) = su::arm_assembly(d);
    let g = 9.81;
    s.push_str("\n## Drive-wheel suspension (computed)\n\n");
    s.push_str("A rigid base on two drive wheels and four casters is statically indeterminate: the contacts, not the chassis, decide the drive wheels' share, and ±1 mm of caster height moves it from nothing to nearly all of the weight (hardware/robot/MUJOCO_CHECKS.md, share sweep). Each drive wheel therefore rides on a trailing swing arm: the arm pivots on the ballast plate ahead of the axle, the wheel, its holding brake and its gearmotor bolt to the arm's carrier plate, and a catalogue compression spring between the arm and the upper deck presses the wheel down. The wheel load is then the spring's, and the casters carry the rest.\n\n");
    let _ = writeln!(s, "| item | value | label |\n|---|---|---|");
    let _ = writeln!(s, "| arm pivot | {:.0} mm ahead of the axle, {:.0} mm above the floor (the arm's underside {:.1} mm over the ballast plate there) | [D] |", d.arm_pivot_x * 1e3, d.arm_pivot_z * 1e3, (d.arm_pivot_z - crate::layout::ARM_BEAM_M[1] / 2.0 - (crate::layout::LOWER_DECK_BOTTOM_M + crate::layout::lower_deck_thickness(d, MassModel::others_than_ballast(d, 0.0)))) * 1e3);
    let _ = writeln!(s, "| spring lever behind the pivot | {:.0} mm (ratio {:.3} to the wheel's) | [D] |", d.spring_lever * 1e3, su::lever_ratio(d));
    let _ = writeln!(s, "| spring | {}: d {:.1} mm, De {:.1} mm, L0 {:.1} mm, R {:.3} N/mm; dynamic use to {:.0} N at {:.0} mm | [DS] {} |", sp.part, sp.wire_d * 1e3, sp.outer_d * 1e3, sp.free_len * 1e3, sp.rate_n_m / 1e3, sp.max_dyn_n, sp.min_dyn_len * 1e3, sp.datasheet);
    let _ = writeln!(s, "| installed length / preload | {:.1} mm / {:.0} N (set at assembly by shimming the upper seat) | [D] / [P] |", d.spring_installed_len * 1e3, su::spring_force_n(d, 0.0));
    let _ = writeln!(s, "| travel at the wheel | {:.0} mm down, {:.0} mm up, to elastomer stops | [D] |", d.wheel_droop_max * 1e3, d.wheel_bump_max * 1e3);
    let _ = writeln!(s, "| spring at the stops | {:.1} mm / {:.0} N at full bump, {:.1} mm / {:.0} N at full droop | [P] |", su::spring_len_m(d, d.wheel_bump_max) * 1e3, su::spring_force_n(d, d.wheel_bump_max), su::spring_len_m(d, -d.wheel_droop_max) * 1e3, su::spring_force_n(d, -d.wheel_droop_max));
    let _ = writeln!(s, "| mass moving with each wheel | {ma:.3} kg (wheel, brake, gearmotor, carrier, beam) | [P] mass model |");
    let _ = writeln!(s, "| wheel rate | {:.2} N/mm | [P] k·(L_s/x_p)² |", su::wheel_rate_n_m(d) / 1e3);
    let _ = writeln!(s, "| anti-squat | {:.3} N of wheel load per N of forward traction | [P] z_p / x_p |", su::anti_squat(d));
    let _ = writeln!(s, "| load on each drive wheel / share at nominal | {:.1} N / {:.1} % (target {:.0} %) | [P] / [D] |", su::nominal_wheel_load_n(d), su::nominal_share(d) * 100.0, d.drive_share_target * 100.0);
    let [lo, hi] = d.drive_share_band;
    let _ = writeln!(s, "| band for the static share | {:.0}-{:.0} % | [D from P] |", lo * 100.0, hi * 100.0);
    let _ = writeln!(s, "\nThe band's lower edge is the 13 mm caster climb at μ {:.2} without crediting the anti-squat (tan φ / (tan φ + 2μ) = {:.3}). Its upper edge, {:.0} %, is a design decision [D] fixed before the MuJoCo sweep and kept. It was set to keep the front casters loaded under the walker hitch's push, which went with the walker-delivery descope (2026-11-15); the robot's own changes of speed lift a caster pair only above a higher share (the table below, `suspension::own_loads`; the findings hold the band's top under every row).\n", d.floor_friction, {
        let c = (d.caster_radius - 0.013) / d.caster_radius;
        let t = (1.0 - c * c).sqrt() / c;
        t / (t + 2.0 * d.floor_friction)
    }, hi * 100.0);
    let _ = writeln!(s, "| condition (quasi-static) | wheel bump | traction per wheel | share | |\n|---|---|---|---|---|");
    for c in su::conditions(d) {
        let mark = if c.traction_n != 0.0 { "traction case: see the limits below" } else if c.share >= lo && c.share <= hi { "in band" } else { "**outside the band**" };
        let _ = writeln!(s, "| {} | {:+.1} mm | {:+.1} N | {:.1} % | {mark} |", c.name, c.bump_m * 1e3, c.traction_n, c.share * 100.0);
    }
    let _ = writeln!(s, "\nThe robot's own changes of speed on its casters, quasi-static [P]: the drive wheels' traction m·a loads them through the anti-squat, and the inertia m·a acts the other way at the centre of gravity (from the mass model, the neck down and fully out). The stops are the safety controller's at `max_brake` and the holding brakes' alone ({:.2} m/s², an e-stop), going forward and while backing (the dock approach backs on; a stop from its {:.2} m/s creep is over in {:.1} ms, so the backing rows overstate it there). The band's top must stay under every row but the e-stop while backing, which is a requirement on the dock approach (open item \"Front casters in an e-stop while backing\").\n", d.brake_decel(), crate::charge::CREEP_M_S, 1e3 * crate::charge::CREEP_M_S / d.brake_decel());
    let _ = writeln!(s, "| load | neck | change of speed | pair it unloads | each caster of that pair | lifts above a static share of | the band's top stays under it |\n|---|---|---|---|---|---|---|");
    for l in su::own_loads(d) {
        let held = if l.bounds_band_top { "yes" } else { "no: the open item" };
        let caster = if l.load_n < 0.0 { format!("lifted ({:.1} N short)", -l.load_n) } else { format!("{:.1} N", l.load_n) };
        let _ = writeln!(s, "| {} | {:.2} m | {:+.2} m/s² ({:+.1} N) | {} | {caster} | {:.1} % | {held} |", l.name, l.neck_m, l.accel_m_s2, d.total_mass * l.accel_m_s2, l.pair, l.lift_share * 100.0);
    }
    let _ = writeln!(s, "\nA caster lift is not a tip. The e-stop while backing against tipping the robot back over its rear casters (`stability::tip_accel_backward_m_s2` [P]: static, the whole robot about the rear casters' contact line; the share does not enter, only the centre of gravity, so the rows at the band's edges and the springs' share agree):\n");
    let _ = writeln!(s, "| neck | static share | each front caster in the e-stop | tips back at | margin over the e-stop's {:.2} m/s² |\n|---|---|---|---|---|", d.brake_decel());
    for (neck, share, a_tip, front) in su::backing_e_stop_tips(d) {
        let caster = if front < 0.0 { format!("lifted ({:.1} N short)", -front) } else { format!("{front:.1} N") };
        let _ = writeln!(s, "| {neck:.2} m | {:.1} % | {caster} | {a_tip:.2} m/s² | {:.2}× |", share * 100.0, a_tip / d.brake_decel());
    }
    let _ = writeln!(s, "\nTraction at μ {:.2}: {:.1} N driving forward (the anti-squat adds load), {:.1} N braking (it takes load off); μ·share·W alone would be {:.1} N. The braking limit is {:.2} m/s², over the holding brakes' {:.2} m/s².", d.floor_friction, su::drive_traction_n(d), su::braking_traction_n(d), d.floor_friction * su::nominal_share(d) * d.total_mass * g, su::braking_decel_limit(d), d.brake_decel());
    let _ = writeln!(s, "Steps, quasi-static at μ {:.2}: the front casters climb {:.1} mm head-on ({:.1} mm without the anti-squat; the housings' underside at {:.1} mm caps it). Both drive wheels meeting an edge together, with nothing to push them, lift themselves over {:.1} mm only (tan φ ≤ μ); one wheel pushed by the other, as in an angled approach, over {:.1} mm. What the robot really climbs is the MuJoCo threshold table (hardware/robot/MUJOCO_CHECKS.md).", d.floor_friction, stability::caster_step_limit_m(d) * 1e3, stability::caster_step_limit_no_squat_m(d) * 1e3, d.caster_housing_bottom * 1e3, stability::drive_wheel_step_limit_m(d) * 1e3, stability::drive_wheel_step_limit_angled_m(d) * 1e3);
    let _ = writeln!(s, "On its springs the base rolls onto the far casters under a sideways push at the shell top of {:.0} N (the near casters' load × the caster track / the push height); before that the drive wheels' load is the springs' alone.", stability::roll_onset_push_n(d));
}

pub fn design_summary(d: &RobotDesign) -> String {
    let mut s = String::from("# Care robot: design summary\n\nGenerated by `vigil_robot_files` (crate vigil-hw) from `RobotDesign`. The URDF, the MJCF, vigil-world's robot spec and body limits, and the website's 3D model all read these numbers.\n\n## Dimensions\n\n");
    let _ = writeln!(s, "| item | value |\n|---|---|");
    let _ = writeln!(s, "| base | Ø {:.0} mm × {:.0} mm, domed top (rise {:.0} mm) |", d.base_radius * 2000.0, d.base_height * 1000.0, d.dome_rise * 1000.0);
    let _ = writeln!(s, "| drive wheels | Ø {:.0} mm, ±{:.0} mm from centre |", d.wheel_radius * 2000.0, d.wheel_offset * 1000.0);
    let _ = writeln!(s, "| casters | 4 × Ø {:.0} mm; contacts on a hexagon of radius {:.0} mm |", d.caster_radius * 2000.0, d.contact_radius * 1000.0);
    let _ = writeln!(s, "| neck | telescoping 0-{:.0} mm, torque-limiting clutch |", d.neck_max * 1000.0);
    let _ = writeln!(s, "| head | Ø {:.0} mm × {:.0} mm; overall height {:.2}-{:.2} m |", d.head_radius * 2000.0, d.head_height * 1000.0, d.overall_height(0.0), d.overall_height(d.neck_max));
    let _ = writeln!(s, "| bumper | Ø {:.0} mm band from {:.0} to {:.0} mm, {} switch segments |", d.bumper_radius * 2000.0, d.bumper_z0 * 1000.0, d.bumper_z1 * 1000.0, d.bumper_segments);
    let _ = writeln!(s, "| cliff sensors | 4 × VL53L4CD at {:.0} mm, tilted {:.0}°; floor spot {:.0} mm ahead of the front casters |", d.cliff_height * 1000.0, d.cliff_tilt_deg, d.cliff_look_ahead() * 1000.0);
    let _ = writeln!(s, "| mass target | {:.1} kg (ballast plate sized to reach it) |", d.total_mass);
    s.push_str("\n## Mass budget\n\n| part | body | mass kg | source |\n|---|---|---|---|\n");
    for p in &MassModel::new(d, 0.0).parts {
        let _ = writeln!(s, "| {} | {} | {:.3} | {} |", p.name, p.body, p.mass, p.source);
    }
    s.push_str("\n## Stability (computed)\n\n| quantity | neck retracted | neck extended |\n|---|---|---|\n");
    let (a, b) = (analyse(d, 0.0), analyse(d, d.neck_max));
    let _ = writeln!(s, "| centre of gravity height | {:.3} m | {:.3} m |", a.cog_height_m, b.cog_height_m);
    let _ = writeln!(s, "| support polygon inradius | {:.3} m | {:.3} m |", a.support_inradius_m, b.support_inradius_m);
    let _ = writeln!(s, "| horizontal acceleration to tip | {:.1} m/s² | {:.1} m/s² |", a.tip_accel_m_s2, b.tip_accel_m_s2);
    let _ = writeln!(s, "| restoring moment | {:.1} N·m | {:.1} N·m |", a.restoring_moment_nm, b.restoring_moment_nm);
    let _ = writeln!(s, "| vertical load at the dome rim that tips it | {:.0} N | {:.0} N |", a.rim_tip_load_n, b.rim_tip_load_n);
    let _ = writeln!(s, "\nA push at the shell top slides the robot before tipping it while floor friction μ < {:.2}: only the drive wheels ({:.1} % of the weight, from their springs) resist it, the ball casters roll (design check uses μ = {:.2}, to be measured per site). On its springs the base starts to roll onto the far casters at {:.0} N, before either; the arms' stops then hold it (MuJoCo push, hardware/robot/MUJOCO_CHECKS.md).", a.slide_before_tip_friction, crate::suspension::nominal_share(d) * 100.0, d.floor_friction, crate::stability::roll_onset_push_n(d));
    let _ = writeln!(s, "Neck clutch releases at {:.1} N·m (2/3 of the restoring moment). With a rigid neck, {:.0} N at head height would tip the robot: that is why the clutch is required.", a.neck_clutch_nm, a.head_tip_force_n);
    let _ = writeln!(s, "The dome is not a seat: {:.0} N (a {:.0} kg load) on its rim tips the robot.", a.rim_tip_load_n, a.rim_tip_load_n / 9.81);
    let _ = writeln!(s, "Braking is limited to {:.1} m/s² (PLAN §5.4), {:.0}× below the tipping acceleration.", d.max_brake, b.tip_accel_m_s2.min(a.tip_accel_m_s2) / d.max_brake);
    let _ = writeln!(s, "Holding brakes (2 × mayr ROBA-stop-M size 2, {:.0} N·m each) hold {:.2}× the {:.2} N·m per wheel a 1:12 ramp needs, and stop the robot at {:.2} m/s² (traction limit {:.2} m/s² with the arms' anti-lift, {:.2}× margin).", d.brake_torque_nm, d.brake_torque_nm / d.ramp_holding_torque(), d.ramp_holding_torque(), d.brake_decel(), d.traction_decel_limit(), d.traction_decel_limit() / d.brake_decel());
    s.push_str("\nRobot class: personal care robot (mobile servant robot), ISO 13482:2014, https://www.iso.org/standard/53820.html (index id iso-13482; the official page blocked automated fetches on 2026-11-12, status not re-verified).\n");
    suspension_section(&mut s, d);
    drive_loop_section(&mut s, d);
    layout_section(&mut s, d);
    sensing_near_the_robot(&mut s, d);
    routes_section(&mut s, d);
    let t = power::totals(d);
    s.push_str("\n## Power and battery (computed)\n\n");
    let _ = writeln!(s, "| quantity | value |\n|---|---|");
    let _ = writeln!(s, "| battery | {} × {} cells ({}S{}P × {}), {:.0} Wh typ / {:.0} Wh min |", BATTERY.cells(), BATTERY.cell.name, BATTERY.series, BATTERY.parallel, BATTERY.packs, BATTERY.energy_wh(), BATTERY.energy_min_wh());
    let _ = writeln!(s, "| docked night watch | {:.1} W from the battery |", t.docked_w);
    let _ = writeln!(s, "| awake, standing | {:.1} W |", t.awake_w);
    let _ = writeln!(s, "| driving | +{:.1} W per m/s |", t.drive_w_per_m_s);
    let _ = writeln!(s, "| dock charge, empty to full | {:.2} h |", BATTERY.charge_time_h(0.0, 1.0));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The grommet BOM row counts the deck's holes by size (layout::DECK_GROMMETS_M), and names no
    /// size the deck has no hole for.
    #[test]
    fn the_grommet_row_counts_the_deck_holes() {
        let row = BOM.iter().find(|b| b.subsystem == "Harness grommets").unwrap();
        for g in crate::layout::DECK_GROMMET_SIZES {
            let n = crate::layout::DECK_GROMMETS_M.iter().filter(|(_, d)| (d - g.cut_m()).abs() < 1e-9).count();
            let size = g.part.trim_start_matches("Heyco ").split(" (").next().unwrap();
            if n == 0 {
                assert!(!row.prototype.contains(size), "the BOM row names {size}, which no deck hole takes: {}", row.prototype);
            } else {
                assert!(row.prototype.contains(&format!("{n}× {size}")), "the BOM row does not say {n}× {size}: {}", row.prototype);
            }
        }
    }

    /// What a partly verified BOM line leaves unsaid, by the header's definition, or None: its
    /// status names an input without a datasheet ([M]), or a part not chosen yet that an open item
    /// starting with the line's subsystem names. A line is partly verified as the site reads it
    /// (web/src/dashboard/hardware/bom.ts `bomStatus`): "verified" in its status, but not only that.
    fn partly_verified_gap(b: &BomLine, open: &[&str]) -> Option<String> {
        let s = b.status.to_lowercase();
        if s == "verified" || !s.contains("verified") || s.contains("not used") {
            return None;
        }
        let named = open.iter().any(|item| item.starts_with(b.subsystem));
        if b.status.contains("[M]") || (b.status.contains("not chosen") && named) {
            return None;
        }
        Some(format!(
            "{}: partly verified, but its status names no [M] input and no part not chosen that an open item names: {}",
            b.subsystem, b.status
        ))
    }

    /// Every partly verified BOM line says what is missing, as the BOM's header defines it: an
    /// input without a datasheet [M], or a part not chosen yet, named under Open.
    #[test]
    fn every_partly_verified_line_says_what_is_missing() {
        let open: Vec<&str> = OPEN.iter().map(|(item, _)| *item).collect();
        for b in BOM {
            assert_eq!(partly_verified_gap(b, &open), None);
        }
        let line = |subsystem: &'static str, status: &'static str| BomLine {
            subsystem,
            prototype: "",
            product: "",
            key_spec: "",
            status,
            datasheets: &[],
        };
        // The rule's cases: [M], or not chosen with its open item, pass.
        assert_eq!(partly_verified_gap(&line("Test arm", "spring verified; the stop's rate [M]"), &[]), None);
        assert_eq!(partly_verified_gap(&line("Test arm", "spring verified; the stops are not chosen"), &["Test arm details"]), None);
        assert_eq!(partly_verified_gap(&line("Test arm", "verified"), &[]), None);
        // Neither [M] nor an open item naming the line: refused.
        assert!(partly_verified_gap(&line("Test arm", "spring verified; the stops are not chosen"), &["Other details"]).is_some());
        assert!(partly_verified_gap(&line("Test arm", "spring verified; the stops are from a guess"), &["Test arm details"]).is_some());
    }

    #[test]
    fn bom_and_wiring_are_backed() {
        bom_is_backed().unwrap();
        wiring_is_consistent().unwrap();
        rates_are_backed().unwrap();
        evaluated_is_backed().unwrap();
        assert_eq!(BOM.len(), 21);
    }

    /// The open list carries the route requirement with the route ramp's numbers, no item of the
    /// descoped walker hitch, and no unfilled placeholder.
    #[test]
    fn the_open_items_carry_the_route_findings() {
        let d = RobotDesign::DEFAULT;
        let open = open_items(&d);
        let get = |name: &str| open.iter().find(|(i, _)| i == name).map(|(_, r)| r.clone()).unwrap_or_else(|| panic!("no open item {name}"));
        let r = crate::routes::ROUTE_RAMP;
        let doors = get("Door thresholds");
        for want in ["a commissioning requirement, not a robot capability", "never through the entry door", &r.requirement(), "lipped mats", "N-31", "does not operate where a step-down exists", "keep-out"] {
            assert!(doors.contains(want), "Door thresholds lacks '{want}': {doors}");
        }
        let design = design_summary(&d);
        assert!(design.contains(&r.requirement()), "DESIGN.md does not state the requirement");
        assert!(!open.iter().any(|(i, r)| i.contains("Walker") || i.contains("Hitch") || r.contains("hitch")), "an open item names the descoped walker hitch");
        assert!(!open.iter().any(|(_, r)| r.contains('{')), "an open item has an unfilled placeholder");
    }

    /// The suspension's BOM line states the design's own numbers.
    #[test]
    fn the_suspension_row_states_the_design() {
        let d = RobotDesign::DEFAULT;
        let row = BOM.iter().find(|b| b.subsystem == "Drive suspension").unwrap();
        let su = crate::suspension::nominal_share(&d);
        for want in [
            format!("pivot {:.0} mm ahead of the axle, {:.0} mm up", d.arm_pivot_x * 1e3, d.arm_pivot_z * 1e3),
            format!("spring lever {:.0} mm", d.spring_lever * 1e3),
            format!("{:.3} N/mm, installed at {:.1} mm ({:.0} N)", d.susp_spring.rate_n_m / 1e3, d.spring_installed_len * 1e3, crate::suspension::spring_force_n(&d, 0.0)),
            format!("wheel rate {:.2} N/mm", crate::suspension::wheel_rate_n_m(&d) / 1e3),
            format!("{:.0} mm down and {:.0} mm up", d.wheel_droop_max * 1e3, d.wheel_bump_max * 1e3),
            format!("{:.0} % of the weight", su * 100.0),
        ] {
            assert!(row.key_spec.contains(&want), "the BOM row does not say '{want}': {}", row.key_spec);
        }
        assert!(row.prototype.contains(d.susp_spring.part.trim_start_matches("Gutekunst Federn ")));
    }
}
