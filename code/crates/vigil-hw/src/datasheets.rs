//! Index of the vendor datasheets behind the robot's numbers.
//!
//! The PDFs live in the planning repository's library
//! (`reference/datasheets/`, not committed: vendor copyright). Each entry
//! records the file, its sha256 at indexing time, the document number and
//! revision, the official URL where one was confirmed (byte-identical
//! download), and the numbers this repository takes from it with the page or
//! table. `vigil_robot_files --check --datasheets DIR` re-hashes the files.
//! A BOM line may say "verified" only if it cites an entry here.

#[derive(Clone, Copy, Debug)]
pub struct Number {
    pub quantity: &'static str,
    pub value: &'static str,
    /// Page, section or table in the document.
    pub location: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct Datasheet {
    pub id: &'static str,
    pub vendor: &'static str,
    pub title: &'static str,
    /// Document number and revision as printed on the document.
    pub document: &'static str,
    /// Path inside `reference/datasheets/`, or None for an official web page.
    pub file: Option<&'static str>,
    pub sha256: Option<&'static str>,
    /// Official URL, given only where a download was checked byte-identical
    /// (or for web pages, the page read).
    pub url: Option<&'static str>,
    pub numbers: &'static [Number],
}

const fn n(quantity: &'static str, value: &'static str, location: &'static str) -> Number {
    Number { quantity, value, location }
}

pub const INDEX: &[Datasheet] = &[
    Datasheet {
        id: "rpi5-brief",
        vendor: "Raspberry Pi",
        title: "Raspberry Pi 5 product brief",
        document: "product brief",
        file: Some("raspberrypi/raspberry-pi-5-product-brief.pdf"),
        sha256: Some("f1ca525452e6fa4e9592a6705e41fb811bf12709d0605fd7cc2099c1b25534f3"),
        url: Some("https://datasheets.raspberrypi.com/rpi5/raspberry-pi-5-product-brief.pdf"),
        numbers: &[
            n("CPU", "4× Arm Cortex-A76 at 2.4 GHz", "p.1 specification"),
            n("power input", "5 V / 5 A DC via USB-C with Power Delivery", "p.1 specification"),
            n("USB 3.0", "2 × USB 3.0 ports, simultaneous 5 Gbps", "p.1 specification"),
            n("MIPI", "2 × four-lane 1.5 Gbps MIPI transceivers", "p.1 introduction"),
        ],
    },
    Datasheet {
        id: "rpi5-mech",
        vendor: "Raspberry Pi",
        title: "Raspberry Pi 5 mechanical drawing",
        document: "mechanical drawing, 1 page",
        file: Some("raspberrypi/raspberry-pi-5-mechanical-drawing.pdf"),
        sha256: Some("5dd680d6c1f5e7aa9c7b020695e315d04aac862df82ff01d4e9041cd0668d7f2"),
        url: Some("https://datasheets.raspberrypi.com/rpi5/raspberry-pi-5-mechanical-drawing.pdf"),
        numbers: &[
            n("board", "85 × 56 mm", "drawing, plan view"),
            n("mounting holes", "4 × Ø2.7 mm on 58 × 49 mm, 3.5 mm from the edges", "drawing, plan view"),
            n("USB-C power", "11.2 mm from the left edge", "drawing, plan view"),
            n("micro-HDMI", "25.8 mm and 39.2 mm from the left edge", "drawing, plan view"),
            n("USB stacks", "29.1 mm and 47 mm from the bottom edge", "drawing, plan view"),
            n("Ethernet", "10.2 mm from the bottom edge", "drawing, plan view"),
        ],
    },
    Datasheet {
        id: "rpi-docs-power",
        vendor: "Raspberry Pi",
        title: "Raspberry Pi hardware documentation, Power supply",
        document: "raspberrypi.com documentation, 'Typical power requirements' table (read 2026-11-12)",
        file: None,
        sha256: None,
        url: Some("https://www.raspberrypi.com/documentation/computers/raspberry-pi.html#power-supply"),
        numbers: &[n("Pi 5 typical bare-board active current", "800 mA", "Typical power requirements table"), n("Pi 5 recommended PSU", "5.0 A", "Typical power requirements table")],
    },
    Datasheet {
        id: "rpi-ai-hat-plus",
        vendor: "Raspberry Pi",
        title: "Raspberry Pi AI HAT+ product brief",
        document: "product brief, published October 2024",
        file: Some("raspberrypi/raspberry-pi-ai-hat-plus-product-brief.pdf"),
        sha256: Some("433d7494ec6d1c8396f991fc74bea7080a7cade398a67420a0adf9efbb6008af"),
        url: Some("https://datasheets.raspberrypi.com/ai-hat-plus/raspberry-pi-ai-hat-plus-product-brief.pdf"),
        numbers: &[
            n("accelerator", "Hailo-8 (26 TOPS) or Hailo-8L (13 TOPS)", "p.1 features"),
            n("board", "65 × 56.5 mm (47.5 + 10 + 7.5 along the long edge)", "p.2 drawing"),
            n("stacking header", "16 mm, supplied with spacers", "p.1"),
        ],
    },
    Datasheet {
        id: "rpi-cm3-brief",
        vendor: "Raspberry Pi",
        title: "Camera Module 3 product brief",
        document: "product brief",
        file: Some("raspberrypi/camera-module-3-product-brief.pdf"),
        sha256: Some("578efcad6337696a29b9c068815a01d63ddcf7beacf584051d61cf1cddeeaf0a"),
        url: Some("https://datasheets.raspberrypi.com/camera/camera-module-3-product-brief.pdf"),
        numbers: &[
            n("sensor", "Sony IMX708, 12 MP, 4608 × 2592, 1.4 µm pixels", "specification"),
            n("Wide field of view", "120° diagonal", "specification"),
            n("dimensions", "25 × 24 × 11.5 mm (12.4 mm height for Wide variants)", "specification"),
            n("ribbon cable", "200 mm, 15 × 1 mm FPC", "specification"),
            n("Wide field of view, H × V", "102° × 67°", "field of view drawing"),
        ],
    },
    Datasheet {
        id: "rpi4-datasheet",
        vendor: "Raspberry Pi",
        title: "Raspberry Pi 4 Model B datasheet",
        document: "datasheet",
        file: Some("raspberrypi/raspberry-pi-4-datasheet.pdf"),
        sha256: Some("8febd042d004c7a2897a60fe6e1b2c007a941c3c4119f4fb791dc0afb669a860"),
        url: Some("https://datasheets.raspberrypi.com/rpi4/raspberry-pi-4-datasheet.pdf"),
        numbers: &[],
    },
    Datasheet {
        id: "ti-tms570lc4357",
        vendor: "Texas Instruments",
        title: "TMS570LC4357 Hercules microcontroller datasheet",
        document: "SPNS195C, February 2014, revised June 2016",
        file: Some("ti/tms570lc4357.pdf"),
        sha256: Some("c4dfd5bc6848a42f492a82bb9411135f7075ffd23ca13ba415516c48afb9feeb"),
        url: Some("https://www.ti.com/lit/ds/symlink/tms570lc4357.pdf"),
        numbers: &[
            n("CPU", "dual-core lockstep Arm Cortex-R5F, up to 300 MHz", "§1.1 features"),
            n("supervision", "Error Signaling Module with error pin; digital windowed watchdog", "§1.1, §6.21"),
            n("encoder inputs", "2 eQEP modules", "§1.1, §7.3"),
            n("interfaces", "4 DCAN, 4 SCI (UART), 5 MibSPI", "§1.1 features"),
            n("VCC current, operating", "510 mA typ, 990 mA max at 300 MHz", "§5.7 power consumption summary"),
            n("VCCIO current", "15 mA max", "§5.7 power consumption summary"),
            n("I/O supply", "VCCIO 3.0-3.6 V, 3.3 V nominal", "§5.4 p.56"),
            n("ADC", "two 12-bit MibADCs, 0.6 µs sample/hold + conversion (12-bit mode, minimum)", "Table 7-21 p.174"),
        ],
    },
    Datasheet {
        id: "st-vl53l4cd",
        vendor: "STMicroelectronics",
        title: "VL53L4CD Time-of-Flight high accuracy low power proximity sensor",
        document: "DS13812 Rev 8, July 2024",
        file: Some("st/vl53l4cd.pdf"),
        sha256: Some("0beb3bb5e958f6e463d919c3ac9226e5f3bdfa15fd09b009208a24d791e7707c"),
        url: Some("https://www.st.com/resource/en/datasheet/vl53l4cd.pdf"),
        numbers: &[
            n("range", "0 to 1200 mm, linear from 1 mm", "p.1, §6.2"),
            n("field of view", "18° diagonal", "p.1"),
            n("ranging frequency", "up to 100 Hz; tables at 33 ms timing budget", "p.1, Table 16-17"),
            n("emitter", "940 nm VCSEL", "Table 1"),
            n("accuracy, gray 17 %, indoor", "±6 mm (1-100 mm), ±8 mm (101-200 mm), ±4 % (>200 mm); ≥ 90 % of values within", "§6.4 Table 17"),
            n("accuracy, white 88 %, indoor", "±7 mm (1-100 mm), ±8 mm (101-200 mm), ±3 % (>200 mm)", "§6.4 Table 17"),
            n("detection rate, gray 17 %", "450 mm at 90 % min", "§6.3 Table 16"),
            n("active ranging current", "22 mA typ, 24 mA max at 2.8 V", "§5.4 Table 14"),
            n("package", "4.4 × 2.4 × 1 mm optical LGA12", "p.1 features; §2 package"),
            n("I2C", "up to 1 MHz (fast mode plus)", "p.1 features; §2"),
        ],
    },
    Datasheet {
        id: "mayr-roba-stop-m",
        vendor: "mayr power transmission",
        title: "ROBA-stop-M spring-applied safety brake catalogue",
        document: "K.891 V18 EN, 14.04.2021",
        file: Some("mayr/k_891_v18_en_14_04_2021.pdf"),
        sha256: Some("2f934f21bd5b68949da2fddd9197dec55d028c432cc36a3c2014ca44aaeeb81f"),
        url: Some("https://www.mayr.com/produkte/dokumentationen/bremsen/roba-stop-m/k_891_v18_en_14_04_2021.pdf"),
        numbers: &[
            n("nominal braking torque, size 2, standard brake Type 891.0", "2 N·m", "technical data table"),
            n("electrical power, size 2", "19 W", "technical data table"),
            n("weight, size 2", "0.76 kg", "technical data table"),
            n("maximum speed, size 2", "6000 rpm", "technical data table"),
            n("switching times, size 2, DC-side switching", "t11 response delay 6 ms, t1 connection time 10 ms, t2 separation time 33 ms", "Table 6, switching times"),
            n("holding voltage", "may be lower than the nominal voltage on power reduction", "switching behaviour, diagram 7"),
            n("coil voltage option", "24 VDC", "supply and control modules"),
        ],
    },
    Datasheet {
        id: "iso-13482",
        vendor: "ISO",
        title: "ISO 13482:2014 Robots and robotic devices: safety requirements for personal care robots",
        document: "ISO 13482:2014 (official page blocked automated fetches on 2026-11-12; status not re-verified)",
        file: None,
        sha256: None,
        url: Some("https://www.iso.org/standard/53820.html"),
        numbers: &[],
    },
    Datasheet {
        id: "molicel-p42a",
        vendor: "Molicel",
        title: "Molicel INR-21700-P42A product data sheet",
        document: "INR21700P42A-V4-80092",
        file: Some("molicel/INR21700P42A-V4-80092.pdf"),
        sha256: Some("600e26325f00e1398eafb1aa56951bcac952586efb310f2679f14f982b4677d1"),
        url: Some("https://www.molicel.com/wp-content/uploads/INR21700P42A-V4-80092.pdf"),
        numbers: &[
            n("capacity", "4200 mAh typ, 4000 mAh min", "cell characteristics"),
            n("energy", "15.5 Wh typ, 14.7 Wh min", "cell characteristics"),
            n("voltage", "3.6 V nominal, 4.2 V charge, 2.5 V discharge", "cell characteristics"),
            n("standard charge", "4.2 A, 1.5 h, CC-CV to 4.2 V, 50 mA cut", "cell characteristics, charge curve"),
            n("continuous discharge", "45 A", "cell characteristics"),
            n("DC impedance", "16 mΩ (10 A / 1 s)", "cell characteristics"),
            n("charge temperature", "0 °C to 45 °C", "cell characteristics"),
            n("gravimetric energy density", "230 Wh/kg", "cell characteristics"),
            n("cell size", "Ø 21.7 mm max, 70.2 mm max height", "cell characteristics"),
        ],
    },
    Datasheet {
        id: "slamtec-c1",
        vendor: "Slamtec",
        title: "RPLIDAR C1 datasheet",
        document: "rev 1.2, 2026-03-12",
        file: Some("slamtec/rplidar-c1-datasheet.pdf"),
        sha256: Some("4827193c17d8f1718719163fca90a37885bb9b102145330a4d57a36badde5dab"),
        url: None,
        numbers: &[
            n("range", "0.05-12 m white (70 %), 0.05-6 m black (10 %)", "measurement performance table"),
            n("sample rate", "5 kHz", "measurement performance table"),
            n("angular resolution", "0.72° typical at 10 Hz", "measurement performance table"),
            n("accuracy", "±30 mm", "measurement performance table"),
            n("scan field flatness", "0°-1.5°; resolution 15 mm", "Figure 2-1 p.9"),
            n("power", "5 V; 230 mA typ, 260 mA max at 10 Hz; 800 mA start", "Fig. 2-7"),
            n("UART", "460800 baud, 3.3 V TTL", "data communication interface table"),
            n("footprint", "55.6 × 55.6 mm base, 4 × M2.5 on 43 × 43 mm", "Figure 4-1 p.18"),
            n("height", "41.3 mm (base 23.1 + optical enclosure 18.2)", "Figure 4-1 p.18"),
            n("laser plane", "29.8 mm above the base bottom", "Figure 4-1 p.18"),
        ],
    },
    Datasheet {
        id: "realsense-d400",
        vendor: "RealSense",
        title: "RealSense D400 Series product family datasheet",
        document: "337029-017 (revision 023, March 2026)",
        file: Some("realsense/RealSense-D400-Series-Datasheet-Mar-2026.pdf"),
        sha256: Some("96cb5706bd879479bab36648bd3ec67f6338b4616d696dda55007f898182454f"),
        url: None,
        numbers: &[
            n("D4 board supply", "4.75-5.25 V, 700 mA max", "Table 3-46"),
            n("D43x camera size", "90 × 25 × 25 mm nominal, 75 g", "Table 3-52"),
            n("D430 baseline", "50 mm", "Table 3-11"),
            n("D430 depth FoV HD", "H 87° / V 58° / D 95°", "Table 3-11"),
        ],
    },
    Datasheet {
        id: "acconeer-a121",
        vendor: "Acconeer",
        title: "A121 pulsed coherent radar datasheet",
        document: "Datasheet v1.8",
        file: Some("acconeer/a121-datasheet.pdf"),
        sha256: Some("63b0dd38091c5f1d5921872370d53b8ef231cb6c0045655af25b5bac1b55976c"),
        url: None,
        numbers: &[
            n("band", "57-64 GHz pulsed coherent, 60.5 GHz carrier", "p.1, §3"),
            n("half-power beam width", "65° H-plane, 53° E-plane", "Table 8"),
            n("RLG profile 3", "19 dB at 25 °C", "Table 11"),
            n("current, MEASURE profile 1", "VDIG 64.1 mA, VRX 5.31 mA, VTX 5.12 mA at 1.8 V", "§4.5 Table 7"),
            n("package", "5.5 × 5.2 × 0.88 mm fcCSP, 0.5 mm pitch", "p.1 features; ordering table"),
            n("SPI clock", "50 MHz max", "SPI timing table"),
        ],
    },
    Datasheet { id: "acconeer-xm125", vendor: "Acconeer", title: "XM125 module datasheet", document: "datasheet", file: Some("acconeer/xm125-datasheet.pdf"), sha256: Some("45f4e33c329edb05527179386600c294dfe53153c396e26ea701dfc7dea40016"), url: None, numbers: &[n("module", "18.6 × 15 mm; A121 radar with an STM32L431CBY6 Cortex-M4 at 80 MHz, 128 kB flash, 64 kB RAM", "p.2, p.6"), n("supply", "1.8 V analog and digital; VIN 1.8 V or 3.3 V for IO and the MCU", "p.6"), n("host interface", "up to two UARTs (the main one with flow control), I2C, GPIO", "p.11")] },
    Datasheet { id: "acconeer-exptool-api", vendor: "Acconeer", title: "Exploration Tool a121 Python API (the Exploration Server protocol's client)", document: "docs.acconeer.com snapshot 2026-11-12", file: Some("acconeer/exptool-a121-api.html"), sha256: Some("7bb72a2d66288173419d30fc783e7608c98b42703cb2cd40c803f5abd28073c6"), url: Some("https://docs.acconeer.com/en/latest/exploration_tool/api/a121.html"), numbers: &[n("serial client", "Client.open(serial_port, override_baudrate, flow_control=True); the server reports ServerInfo.max_baudrate", "Client, ServerInfo"), n("per frame", "Result.tick (server tick at the sensor interrupt), frame_delayed, data_saturated, calibration_needed", "Result"), n("per session", "Metadata.frame_data_length, tick_period, max_sweep_rate", "Metadata")] },
    Datasheet {
        id: "osram-sfh4715as",
        vendor: "ams OSRAM",
        title: "SFH 4715AS IR LED datasheet",
        document: "version 1.13, 2026-01-09",
        file: Some("ams-osram/SFH-4715AS.pdf"),
        sha256: Some("26b166d558c8f77474801eca830288141acd53739581e0a80a80e1c9cbccaa07"),
        url: None,
        numbers: &[
            n("centroid wavelength", "850 nm (peak 860 nm, FWHM 30 nm)", "characteristics, IF = 1000 mA, tp = 10 ms"),
            n("half angle", "40°", "characteristics"),
            n("forward voltage", "3.05 V typ, 3.35 V max at 1000 mA; 3.2 V typ at 1.5 A, 100 µs", "characteristics"),
            n("total radiant flux", "1530 mW typ at 1 A, 10 ms; 2250 mW at 1.5 A, 100 µs", "characteristics"),
            n("radiant intensity", "1330 mW/sr typ at 1.5 A, 100 µs", "characteristics"),
            n("forward current", "1500 mA max DC; 3 A pulsed (tp ≤ 800 µs, D ≤ 0.005)", "maximum ratings"),
            n("power consumption", "5.8 W max", "maximum ratings"),
        ],
    },
    Datasheet { id: "osram-sfh4725as", vendor: "ams OSRAM", title: "SFH 4725AS IR LED datasheet", document: "datasheet", file: Some("ams-osram/SFH-4725AS.pdf"), sha256: Some("dec1a18dd07c8ccd4d94a9e1871438867b54570b4f26dd96287c883406941ec3"), url: None, numbers: &[] },
    Datasheet { id: "osram-sfh4725cs", vendor: "ams OSRAM", title: "SFH 4725CS A01 IR LED datasheet", document: "datasheet", file: Some("ams-osram/SFH-4725CS-A01.pdf"), sha256: Some("54de0d08d8e43a63321f4bad87868602487026bf990792eb79313c27f1e4fbf7"), url: None, numbers: &[] },
    Datasheet { id: "ti-cc1312r", vendor: "Texas Instruments", title: "CC1312R SimpleLink Sub-1 GHz wireless MCU datasheet", document: "Rev. H", file: Some("ti/cc1312r.pdf"), sha256: Some("fd928f38933cf37bc5034c778391565dd98920788a21113810c96a7d91ddb535"), url: None, numbers: &[n("package", "VQFN48 (RGZ) 7.00 × 7.00 mm", "device information table"), n("UART", "up to 3 MBaud", "§8.20.5.1 UART characteristics"), n("narrowband PHY", "Narrowband, 9.6 kbps, ±2.4 kHz deviation, 2-GFSK, 17.1 kHz RX bandwidth: −118 dBm at BER 10⁻², 868 MHz", "§8.10 861-1054 MHz receive"), n("TCXO input", "48 MHz; clipped sine 0.8-1.7 Vpp on X48M_P through a series capacitor; probing or stopping the TCXO while the DC/DC converter is enabled may permanently damage the device", "§8.20.3.1 48 MHz clock input (TCXO), p.27, note 1"), n("crystal pins", "X48M_N, X48M_P: −0.3 V to VDDR + 0.3 V, max 2.25 V", "§8.1 absolute maximum ratings"), n("GPIO drive", "VOH 2.63 V at a 4 mA load (IOCURR = 1), VDDS 3.0 V, 25 °C, typical", "§8.21.6.1 GPIO DC characteristics"), n("supply", "VDDS 1.8 V to 3.8 V; a 22 µF VDDS capacitor with small coin cells", "§8.3 recommended operating conditions, p.10, note 1"), n("TX current", "+10 dBm at 868 MHz: 14.3 mA typical at VDDS 3.6 V, DC/DC on", "§8.6 p.13")] },
    Datasheet { id: "ti-launchxl-cc1312r1", vendor: "Texas Instruments", title: "LAUNCHXL-CC1312R1 LaunchPad design files, rev D", document: "SWRR160", file: Some("ti/swrr160d.zip"), sha256: Some("4a60ba6e9415ae3f227240f825748cade4f5358fb3b6d8d0fad8f53c9aff1feb"), url: Some("https://www.ti.com/lit/zip/swrr160"), numbers: &[n("board", "58.50 × 119.80 mm", "ODB/odbjob/steps/stp/profile"), n("antenna feed", "A1 pad 1 at (229.150, 201.800) mm, 34.1 mm from the board centre toward the antenna end", "Gerbers/LAUNCHXL-CC1312R1.ipc"), n("antenna", "meander line of 2 mm traces in 38.0 × 24.0 mm; feed to tip (−1.6, −23.5) mm", "ODB/odbjob/steps/stp/layers/top/features"), n("UART", "the CC1312R's UART on nets WMCU_TXD / WMCU_RXD, jumpered to the XDS110 backchannel", "Gerbers/LAUNCHXL-CC1312R1.ipc"), n("TCXO", "Y7 Epson TG2016SMN 48.000000MHz TCGNNM (a suffix not in Epson's spec ver. 2.0), fitted but not selected: VCC from DIO30 through R8 (not fitted) with C24 0.1 µF, OUT through C25 1 nF and R7 (not fitted) to X48M_P; crystal Y2 on R5 / R6 (0 Ω)", "BOMs/20181010 LAUNCHXL-CC1312R1_BOM_RevD.pdf item 125; PDFs/LAUNCHXL-CC1312R1_D_Schematic.pdf; Gerbers/LAUNCHXL-CC1312R1.ipc nets"), n("TCXO rework", "remove R5, R6 and R9 (R9 ties DIO30/TCXO_VCC to header J1.16), place 0 Ω at R7 and R8", "PDFs/LAUNCHXL-CC1312R1_D_Schematic.pdf note 'To use TCXO'; SWRA640H §7.3 lists R5-R8"), n("Y7 position", "pads at x 217.150-218.280, y 224.700-226.350 mm: centre (217.715, 225.525) mm, 2.0 mm length along y", "Gerbers/LAUNCHXL-CC1312R1.ipc"), n("board edge", "x 200.050-258.553, y 176.000-295.800 mm (centre 229.302, 235.900): the profile's 58.50 × 119.80 mm", "Gerbers/LAUNCHXL-CC1312R1_D_assembly_top.art, BOARD GEOMETRY/OUTLINE, sha256 565dd8f4db4467b5e341cd8d38a2605db88558685acb98221e119b29464969b0 (tools/cad/gerber_outline.py)"), n("U1", "CC1312R body centre (229.475, 228.200) mm, rotation 0, top side; pad 1 at its lower-left (pad 2 at 227.225, 224.750)", "Reports/place_txt_BodyCenter.txt; Gerbers/LAUNCHXL-CC1312R1.ipc")] },
    Datasheet { id: "ti-thvd1451", vendor: "Texas Instruments", title: "THVD14xx 3.3-V to 5-V RS-485 transceivers (THVD1451: full duplex)", document: "THVD1410, THVD1450, THVD1451, THVD1452 datasheet", file: Some("ti/thvd1450.pdf"), sha256: Some("58ecc4cc07dd1d3206c2e67ffa734ad21a6d3a9e3c8c307068e6385bd79ee897"), url: Some("https://www.ti.com/lit/ds/symlink/thvd1450.pdf"), numbers: &[n("signalling", "50 Mbps (THVD1450 / THVD1451)", "p.1"), n("supply", "3 V to 5.5 V", "p.1"), n("protection", "±18 kV IEC 61000-4-2 ESD", "p.1"), n("package", "SOIC (8) 4.90 × 3.91 mm", "p.1"), n("THVD1451", "full duplex, fully enabled with no enable pins", "§9.1 p.18")] },
    Datasheet { id: "ti-tlv757p", vendor: "Texas Instruments", title: "TLV757P 1-A low-dropout regulator", document: "TLV757P datasheet", file: Some("ti/tlv757p.pdf"), sha256: Some("239d1f1e9bce270377e9af29bd06a5f99fe45f489878612d249d88cf9f2dd7a1"), url: Some("https://www.ti.com/lit/ds/symlink/tlv757p.pdf"), numbers: &[n("input", "1.45 V to 5.5 V; 1 A; fixed outputs 0.6 V to 5 V in 50 mV steps", "p.1"), n("PSRR", "45 dB at 100 kHz", "p.1"), n("package", "SOT-23-5 (DBV) 2.9 × 2.8 mm", "p.1"), n("output accuracy", "±1.5 % for VOUT ≥ 1 V, TJ −40 to 125 °C (±1 % to 85 °C)", "§5.5 Electrical Characteristics"), n("dropout", "800 mV maximum at IOUT 1 A for 1.8 V ≤ VOUT < 2.5 V, TJ −40 to 125 °C; it scales linearly with the output current (the PMOS pass transistor is a resistor in dropout)", "§5.5; §7.1.2"), n("start-up", "tSTR 550 µs typical", "§5.5"), n("1.8 V part", "TLV75718PDBVR, SOT-23 (DBV) 5, active", "package option addendum")] },
    Datasheet { id: "qnx-rpi5-quickstart", vendor: "QNX", title: "QNX SDP 8.0 Quick Start Target Image for RPi5 (com.qnx.qnx800.quickstart.rpi5 0.5.0.00050T202609021847L, 8.0 Build 50)", document: "rpi5.img, through QNX Software Center (myQNX account; no public download)", file: None, sha256: None, url: Some("https://www.qnx.com/developers/docs/qnxeverywhere/index.html"), numbers: &[n("image", "rpi5.img 12 556 199 936 B, sha256 66ba622976ccc69112f389c9b51eee91b5295e7f7da28844d49e7b0bdae5175c; qnx_sdp.ifs sha256 75e66eee32617f114e5a91227779a4650d012f40f9c0cd6cf552579ffcec226f", "QNX-DRIVERS: mounted read-only, dumpifs"), n("serial", "devc-serpl011-rpi5 (sha256 705ac186…1af0) in the image, not started; UART0 is RP1 IRQ 25, UART1-5 are 42-46; post_startup.sh configures the UART2/UART4 MSI-X (43, 45)", "qnx_sdp.ifs; bcm2712-rpi-5-b.dtb (sha256 98538e8f…5d12)"), n("camera", "Camera Module 3 through the Sensor Framework: libimx708_external_camera.so, rpi5_camera_module3.conf", "qnx_sdp.ifs"), n("[D] not run on silicon", "MSI-X vectors 185 (UART0) and 203 (UART2) by the image's own 160 + IRQ rule; clk_uart 48 MHz is RP1's \"typically\"", "QNX-DRIVERS; rpi-rp1 §2.5.5")] },
    Datasheet { id: "arducam-b0305", vendor: "Arducam", title: "12MP IMX708 USB UVC 102° Wide Angle Fixed-Focus Camera Module 3 (B0305), product page", document: "product page, printed 2026-11-12 by the owner", file: Some("arducam/b0305-product-page.pdf"), sha256: Some("4d8be29581d1ce94ddb8ae330e54d2844fcc433f6cceecc1dd80183488d67378"), url: Some("https://www.arducam.com/12mp-imx708-usb-uvc-102-wide-angle-fixed-focus-camera-module-3.html"), numbers: &[n("filter", "integral 650 nm IR-cut filter", "p.1"), n("output", "MJPG only: 4608 × 2592 at 10 fps; 2304 × 1296, 1920 × 1080, 1600 × 1200, 1280 × 720 at 30 fps", "p.2"), n("lens", "FoV 120° (D) × 102° (H) × 67° (V), fixed focus 1.5 m to ∞", "p.2")] },
    Datasheet { id: "arducam-imx708-wiki", vendor: "Arducam", title: "12MP IMX708 camera wiki", document: "docs.arducam.com page, printed 2026-11-12 by the owner", file: Some("arducam/imx708-wiki.pdf"), sha256: Some("5e51da6f4f21a70b1393f7e69db0ee32152f7aa44384913bd5508e36e0c355c5"), url: Some("https://docs.arducam.com/Raspberry-Pi-Camera/Native-camera/12MP-IMX708/"), numbers: &[n("NoIR", "NoIR versions are listed for the standard and 102° CSI modules only", "p.2")] },
    Datasheet { id: "ti-cc1352p", vendor: "Texas Instruments", title: "CC1352P SimpleLink multi-band wireless MCU datasheet", document: "datasheet", file: Some("ti/cc1352p.pdf"), sha256: Some("35fd9de008b4b1e8d07ba35ef9a3444068a209ef1c34e4ea9aaa8628fb3fe146"), url: None, numbers: &[] },
    Datasheet { id: "ti-cc1352r", vendor: "Texas Instruments", title: "CC1352R SimpleLink multi-band wireless MCU datasheet", document: "Rev. I", file: Some("ti/cc1352r.pdf"), sha256: Some("d477d5873939ff66ad61baa58af71a8985305b1684be8b085348633d7cf98b93"), url: None, numbers: &[] },
    Datasheet { id: "ti-iwr6843aop", vendor: "Texas Instruments", title: "IWR6843AOP 60-64 GHz mmWave sensor datasheet", document: "datasheet", file: Some("ti/iwr6843aop.pdf"), sha256: Some("c83dde22c2e94e631709fb8fe918ee8c99fefa44dc2c24fb93c90cab0f923061"), url: None, numbers: &[] },
    Datasheet { id: "ti-slyt836", vendor: "Texas Instruments", title: "Multipatient contactless vital signs sensor with mmWave (SLYT836)", document: "SLYT836", file: Some("ti/slyt836.pdf"), sha256: Some("6f6cbaac6424c1ed7f70c138283ac7b2e74bf4e90653836e739baaaf55942598"), url: None, numbers: &[] },
    Datasheet { id: "ti-swra810", vendor: "Texas Instruments", title: "mmWave for healthcare (SWRA810)", document: "SWRA810", file: Some("ti/swra810.pdf"), sha256: Some("bcf0f86a1d776d0681fcff205bc656d8abfe3c13923e15480c3416588f41278d"), url: None, numbers: &[] },
    Datasheet { id: "ti-swru546", vendor: "Texas Instruments", title: "60 GHz mmWave sensor EVMs user guide (SWRU546)", document: "Rev. E", file: Some("ti/swru546.pdf"), sha256: Some("5bbe8c836521fda796f207e71fd78a39c7505403ae9536b7bf1d031a9a031c3b"), url: None, numbers: &[] },
    Datasheet { id: "st-stm32wl55", vendor: "STMicroelectronics", title: "STM32WL55xx/54xx datasheet", document: "datasheet", file: Some("st/stm32wl55jc.pdf"), sha256: Some("22b710f5d7d8929fa423bf3e1ef2afabbbd7712b31acf1bed108ed98f05d902a"), url: None, numbers: &[] },
    Datasheet { id: "st-nucleo-wl55jc", vendor: "STMicroelectronics", title: "NUCLEO-WL55JC data brief", document: "data brief", file: Some("st/nucleo-wl55jc.pdf"), sha256: Some("c357ecd330371b8a108f585e487bddea3ccf67cac495a8c0e48b8657e46cfad9"), url: None, numbers: &[] },
    Datasheet { id: "infineon-bgt60tr13c", vendor: "Infineon", title: "BGT60TR13C 60 GHz radar datasheet", document: "datasheet", file: Some("infineon/infineon-bgt60tr13c-datasheet-en.pdf"), sha256: Some("73ca26134fae1bf734e029404526d919d0e31ab025fc656761fe214020ddee0e"), url: None, numbers: &[] },
    Datasheet { id: "infineon-vital-signs", vendor: "Infineon", title: "Contactless measurement of vital signs with radar sensors (EE Times article)", document: "article", file: Some("infineon/infineon-ee-times-contactless-measurement-of-vital-signs-with-radar-sensors-article-en.pdf"), sha256: Some("0fa1a1338fe07d75d95290f95b2660a5d15cced236e2671fff0572bb091079fa"), url: None, numbers: &[] },
    Datasheet { id: "infineon-ug091519", vendor: "Infineon", title: "Radar baseboard MCU7 user manual (UG091519)", document: "UG091519", file: Some("infineon/infineon-ug091519-radar-baseboard-mcu7-usermanual-en.pdf"), sha256: Some("f634189f3f21c29472df071e2ee5f1bf384d5126e3211884e70ae1c32291654f"), url: None, numbers: &[] },
    Datasheet { id: "infineon-bgt60-brief", vendor: "Infineon", title: "XENSIV BGT60TR13C radar board offerings product brief", document: "product brief", file: Some("infineon/infineon-xensiv-bgt60tr13c-60ghz-radar-board-offerings-productbrief-en.pdf"), sha256: Some("e9f0defd986b3dbcdff9b51a89829c8cac8cc7a52213d311709b82581d980b63"), url: None, numbers: &[] },
    Datasheet { id: "rpi-ai-camera", vendor: "Raspberry Pi", title: "AI Camera product brief", document: "product brief", file: Some("raspberrypi/ai-camera-product-brief.pdf"), sha256: Some("aa1d70c5d6ed7f30c55ec7d959948d6aededb83b44eb3092af2dec4b769e4e9a"), url: None, numbers: &[] },
    Datasheet { id: "rpi-poe-plus-hat", vendor: "Raspberry Pi", title: "PoE+ HAT product brief", document: "product brief", file: Some("raspberrypi/poe-plus-hat-product-brief.pdf"), sha256: Some("9bb12666ac250a649a4245356ef734be5b8a077ea270a757325bbefaf0a6dedc"), url: None, numbers: &[] },
    Datasheet { id: "rpi4-brief", vendor: "Raspberry Pi", title: "Raspberry Pi 4 Model B product brief", document: "product brief", file: Some("raspberrypi/raspberry-pi-4-product-brief.pdf"), sha256: Some("7e18898418a47cdbab2f6184ae93fbe6e4943c45475cecbe1db8eb11d32f4328"), url: None, numbers: &[] },
    Datasheet { id: "rpi-rp1", vendor: "Raspberry Pi", title: "RP1 peripherals", document: "RP1 peripherals", file: Some("raspberrypi/rp1-peripherals.pdf"), sha256: Some("87fb7b24e8d9add075b849d095a107827610c0409ea194785af624c1ea986c3d"), url: Some("https://datasheets.raspberrypi.com/rp1/rp1-peripherals.pdf"), numbers: &[n("USB", "two XHCI controllers, each with one USB 3.0 and one USB 2.0 PHY", "§1 p.4"), n("core clock", "clk_sys typically 200 MHz", "§2.5.2 p.12"), n("UART", "six PL011-based UART instances, five on GPIO bank 0", "§3.2 p.34"), n("USB 2.0", "two USB 2.0 HS/FS/LS bus instances per controller", "Ch.5 p.62"), n("GPIO bank", "IO_BANK0 at 1.8 V or 3.3 V; interface timings specified at 3.3 V", "§3.1 p.14")] },
    Datasheet { id: "slamtec-a1m8", vendor: "Slamtec", title: "RPLIDAR A1M8 datasheet", document: "datasheet", file: Some("slamtec/rplidar-a1m8-datasheet.pdf"), sha256: Some("b6938125e1778b1ddce3a9b35a50fa10b0af4a923fd1a52e538dc8b275a46834"), url: None, numbers: &[] },
    Datasheet { id: "slamtec-a2m12", vendor: "Slamtec", title: "RPLIDAR A2M12 datasheet", document: "datasheet", file: Some("slamtec/rplidar-a2m12-datasheet.pdf"), sha256: Some("0db66600d23096d447b4e9623aaefe157463c0ad726893fdb3aa975ba5265a27"), url: None, numbers: &[] },
    Datasheet { id: "slamtec-s2m1", vendor: "Slamtec", title: "RPLIDAR S2M1-Rx datasheet", document: "datasheet", file: Some("slamtec/rplidar-s2m1-Rx-datasheet.pdf"), sha256: Some("a584aec0c3854ed589a4949b5647b8305b8a25e84f523541cd66fa40c2584687"), url: None, numbers: &[] },
    Datasheet { id: "vishay-vsmy2940rg", vendor: "Vishay", title: "VSMY2940RG IR emitter datasheet", document: "datasheet", file: Some("vishay/vsmy2940rg.pdf"), sha256: Some("a90663c2af4cb4fa09f6f0024a7761070c705a7c5a0d9cc5c018cdd3931c2b9b"), url: None, numbers: &[] },
    Datasheet { id: "vishay-vsmy98545", vendor: "Vishay", title: "VSMY98545 IR emitter datasheet", document: "datasheet", file: Some("vishay/vsmy98545.pdf"), sha256: Some("218c033460deea8aa81610eae2a3f31cd1c1989e1666ffb1a23f6e97726dce34"), url: None, numbers: &[] },
    Datasheet { id: "vishay-vsmy98545ads", vendor: "Vishay", title: "VSMY98545ADS IR emitter datasheet", document: "datasheet", file: Some("vishay/vsmy98545ads.pdf"), sha256: Some("b8fcfb4e15b3610311b682e693ec3d88e22f7fe480452cb55bbe382ada5d9dc7"), url: None, numbers: &[] },
    // ----- Head camera link (GMSL2) ------------------------------------------------
    Datasheet { id: "adi-max96717", vendor: "Analog Devices", title: "MAX96717 GMSL2 serializer, CSI-2 input", document: "Rev 7, 7/25", file: Some("adi/max96717.pdf"), sha256: Some("ff2882d680dc397bf646c3ec0a3742e43b94b8e703c29cb65d63094994b57214"), url: Some("https://www.analog.com/media/en/technical-documentation/data-sheets/max96717.pdf"), numbers: &[n("CSI-2 input", "1-4 lanes, 108 Mbps to 2.5 Gbps per lane", "p.1, p.35"), n("forward link", "3 or 6 Gbps; 187.5 Mbps reverse", "p.1"), n("cable", "50 Ω coax or 100 Ω STP; power over coax with a bias-tee", "p.1, p.63"), n("supply current", "46 mA VDD18 + 98 mA VDD typical (≈ 0.18 W)", "p.14"), n("I2C", "two I2C/UART pass-through channels", "p.1, p.66")] },
    Datasheet { id: "adi-max96714", vendor: "Analog Devices", title: "MAX96714 GMSL2 deserializer, CSI-2 output", document: "Rev 3, 10/25", file: Some("adi/max96714.pdf"), sha256: Some("51fc4d62cdc4e20f47237327e772a1d404395f85c24d1909520d73c1b5aca7fb"), url: Some("https://www.analog.com/media/en/technical-documentation/data-sheets/max96714.pdf"), numbers: &[n("CSI-2 output", "1×4 lanes, 80 Mbps to 2.5 Gbps per lane, set in 100 Mbps steps", "p.1, p.31, p.111"), n("reach with MAX96717 at 6 Gbps", "13 m foam coax / 7 m solid coax / 6.3 m STP (typical)", "p.1"), n("supply", "120 mA VDD + 115 mA VDD18 + 14 mA VTERM typical (≈ 0.34 W)", "p.9")] },
    Datasheet { id: "ti-ds90ub953", vendor: "Texas Instruments", title: "DS90UB953-Q1 FPD-Link III serializer (evaluated, not chosen)", document: "SNLS552E", file: Some("ti/ds90ub953-q1.pdf"), sha256: Some("8840d3a37ab6a179b6f0a4fa70161d345853fc2d6d405c95c66e87383d7159ec"), url: Some("https://www.ti.com/lit/ds/symlink/ds90ub953-q1.pdf"), numbers: &[n("CSI-2 data rate per lane", "80-832 Mbps", "§5.3 recommended operating conditions, p.6")] },
    Datasheet { id: "rpi-imx708-driver", vendor: "Raspberry Pi", title: "IMX708 sensor driver, Raspberry Pi Linux kernel (rpi-6.18.y)", document: "drivers/media/i2c/imx708.c at commit aa0d68f0", file: Some("raspberrypi/imx708.c"), sha256: Some("a14e309670dc19176150e18dc831d1c75dcf23a45875ab8e4a24124664dd2ad0"), url: Some("https://raw.githubusercontent.com/raspberrypi/linux/aa0d68f034d176c4d352b99fb24b7e8d067db6b7/drivers/media/i2c/imx708.c"), numbers: &[n("link frequency", "450 MHz nominal (447 / 453 allowed): 900 Mbps per lane, DDR", "line 210-215"), n("data lanes", "2 only", "line 1965")] },
    Datasheet { id: "rpi-cm3-mech", vendor: "Raspberry Pi", title: "Camera Module 3 Wide mechanical drawing", document: "mechanical drawing", file: Some("raspberrypi/camera-module-3-wide-mechanical-drawing.pdf"), sha256: Some("c5f87a9b48d63857fb3d9c0a3deeec797325c56d198c80bcb77a2062e6925b92"), url: Some("https://datasheets.raspberrypi.com/camera/camera-module-3-wide-mechanical-drawing.pdf"), numbers: &[n("board", "25 × 23.862 mm, PCB 1.12 mm; holes Ø2.2 at (2, 2), (23, 2), (2, 14.5), (23, 14.5)", "drawing"), n("lens axis", "(12.5, 14.4); depth lens front to back of FPC connector 12.0 mm", "drawing")] },
    Datasheet { id: "rpi-camera-cable", vendor: "Raspberry Pi", title: "Camera Cable for Raspberry Pi 5 (Standard-Mini)", document: "raspberrypi.com product page (read 2026-11-12 with WebFetch; curl blocked)", file: None, sha256: None, url: Some("https://www.raspberrypi.com/products/camera-cable/"), numbers: &[n("lengths", "200, 300 and 500 mm", "product page")] },
    // ----- Drive (maxon) -------------------------------------------------------------
    Datasheet { id: "maxon-eci40", vendor: "maxon", title: "EC-i 40 Ø40 mm brushless 50 W, 24 V (449464)", document: "catalogue page 306", file: Some("maxon/EC-i-40-50W-Cataloge-Page-EN-306.pdf"), sha256: Some("8523414858e1bbf58303973cfc59522c4e75b8637d6e211cfe1ae734d0336ad6"), url: Some("https://www.maxongroup.com/medias/sys_master/root/9402695352350/Cataloge-Page-EN-306.pdf"), numbers: &[n("nominal voltage", "24 V", "p.306 motor data"), n("nominal torque", "53.6 mNm", "p.306 motor data"), n("stall torque", "423 mNm", "p.306 motor data"), n("no-load speed", "13200 rpm; kn 565 rpm/V; gradient 16.5 rpm/mNm", "p.306 motor data"), n("mass", "170 g", "p.306"), n("rotor inertia", "16 Rotor inertia gcm2 15.5 (both windings)", "p.306 motor data line 16"), n("thermal time constant winding", "19 Thermal time constant winding 17.7 s", "p.306 thermal data line 19"), n("shafts", "Ø6 mm front and B-side", "p.306 drawing"), n("Hall sensors", "part numbers 449463 and 449464, both with Hall sensors", "p.306 part numbers")] },
    Datasheet { id: "maxon-gp42c", vendor: "maxon", title: "Planetary gearhead GP 42 C, 26:1 (203119)", document: "catalogue pp.439-441", file: Some("maxon/GP-42-C.pdf"), sha256: Some("0832c4ce461161cd136f7bcd65e7395bb465db231c7fcc1bc676250ae896391a"), url: Some("https://www.maxongroup.com/medias/sys_master/root/9406824972318/GP-42-C.pdf"), numbers: &[n("ratio", "26:1, 2 stages, max efficiency 81 %", "p.439 table"), n("output torque", "7.5 Nm continuous, 11.3 Nm intermittent", "p.439 table"), n("max input speed", "8000 rpm continuous", "p.439 table"), n("mass", "360 g", "p.439 table"), n("mass inertia", "10 Mass inertia gcm2 9.1 for 26 : 1 (203119)", "p.439 table line 10"), n("output shaft", "Ø12 mm × 29.5 mm, key DIN 6885-A4x4x20", "p.439 drawing"), n("combination length", "EC-i 40 50 W + GP 42 C 2-stage + 16 EASY: 93.3 mm", "p.441")] },
    Datasheet { id: "maxon-enx16", vendor: "maxon", title: "Encoder 16 EASY, 1024 CPT, RS422 (499361)", document: "catalogue pp.464-465", file: Some("maxon/EN-21-464-465.pdf"), sha256: Some("878230597da3c78f102587706809d781f0c0cd9dbff286c7de0fcb599faa0f28"), url: Some("https://www.maxongroup.com/medias/sys_master/root/8883962413086/EN-21-464-465.pdf"), numbers: &[n("counts per turn", "1024 (4096 quadrature edges)", "p.464"), n("max operating frequency", "1600 kHz", "p.464"), n("supply", "5 V ±10 %, 22 mA typical", "p.464")] },
    Datasheet { id: "maxon-epos4-6020-sto", vendor: "maxon", title: "EPOS4 Compact 60/20 CAN STO (833726) hardware reference", document: "hardware reference", file: Some("maxon/EPOS4-Module-Compact-60-20-Hardware-Reference-En.pdf"), sha256: Some("f05e9c09799bbd7cf78d25e6f46911e85b8079d6ea181acbd4d4215dc6638f6d"), url: Some("https://www.maxongroup.com/medias/sys_master/root/9567256215582/EPOS4-Module-Compact-60-20-Hardware-Reference-En.pdf"), numbers: &[n("speed controller", "Sampling rate PI speed controller 2.5 kHz (400 µs)", "§2.1 Technical Data, Electrical Rating, p.11"), n("supply", "+VCC 10-60 V, logic +VC 10-60 V", "Table 2-5"), n("current", "20 A continuous, 40 A < 15 s", "Table 2-5"), n("CAN", "max 1 Mbit/s, ISO 11898-2, CiA 301", "Table 2-5, Table 3-80"), n("encoder input", "RS422, max 6.25 MHz", "Table 2-5"), n("size and mass", "80 × 69 × 35 mm, ≈171 g", "Table 2-5"), n("motor connector", "X3a / X3b: EC motor windings 1, 2, 3", "Table 3-18"), n("Hall sensor connector", "X4: Hall sensors 1-3, GND, sensor supply +5 VDC (100 mA)", "Table 3-21"), n("encoder connector", "X5: channels A, B, I and their complements (differential), sensor supply +5 VDC (100 mA)", "Table 3-23")] },
    // The EPOS4's speed loop (vigil-hw `drive`): both documents are linked from the 60/20 CAN STO's product page
    // (maxongroup.com/maxon/view/product/control/Positionierung/833726, read 2026-11-15).
    Datasheet {
        id: "maxon-epos4-appnotes",
        vendor: "maxon",
        title: "EPOS4 Application Notes collection, chapter 2 Controller Architecture",
        document: "EPOS4 Application Notes, CCMC | 2026-05 | rel13581",
        file: Some("maxon/EPOS4-Application-Notes-Collection-En.pdf"),
        sha256: Some("2a91bec665168824ed22d4c1d85eea7f2f21a41cd5e4d26c83a609f096ca5a6a"),
        url: Some("https://www.maxongroup.com/medias/sys_master/root/9567255887902/EPOS4-Application-Notes-Collection-En.pdf"),
        numbers: &[
            n("velocity regulator", "Velocity demand value less Estimated motor velocity into a 'PI Controller with antiwindup'; 'Velocity Feedforward' and 'Acceleration Feedforward' added to its output give the Current demand value", "§2.3.2 Velocity Regulation (with Feedforward), Figure 2-4, p.2-14"),
            n("velocity sampling period", "Sampling period: Ts = 0.4ms", "§2.3.2 CONSTANTS, p.2-14"),
            n("velocity gains", "K_Pω in mA·s/rad (0x30A2-01), K_Iω in mA/rad (0x30A2-02); K_Pω_SI = 0.001 · K_Pω_EPOS4, K_Iω_SI = 0.001 · K_Iω_EPOS4", "Table 2-8 and conversion, p.2-14"),
            n("velocity PI transfer function", "C_velocity(s) = K_Pω_SI + K_Iω_SI / s", "§2.3.2, p.2-15"),
            n("velocity anti-windup", "An anti-windup algorithm is implemented to prevent integration wind-up in PI controller, when the actuators are saturated.", "§2.3.2 ANTI-WINDUP, p.2-15"),
            n("velocity loop transport delay", "Total transport delay of the velocity regulation loop is always smaller than 0.4 ms.", "§2.3.2, p.2-17"),
            n("current loop", "Sampling period: Ts = 0.04ms; the system uses a back-calculation anti-windup algorithm", "§2.3.1 Current Regulation, p.2-13"),
            n("feedforward in CSV", "The velocity feedforward is effective in «Cyclic Position Mode» (CSP) and «Cyclic Velocity Mode» (CSV), if the setpoint interpolator is activated (via 0x60C2-01 «Interpolation time period»).", "§2.3.4, p.2-19"),
            n("regulation tuning", "maxon's «EPOS Studio» features regulation tuning as a powerful wizard allowing to automatically tune all controller, estimator, and feedforward parameters described above for most drive systems within a few minutes. (No gain rule is given.)", "§2.4 Regulation Tuning, p.2-19"),
            n("velocity anti-windup model", "read from the simulation model: the integrator 1/s of K_Iω_SI · control_error has limits up = Imax, lo = −Imax (Imax through a −1 gain), labelled 'Anti-windup', i.e. ±Imax; its sum with K_Pω_SI · control_error and the two feedforwards (I_ctrl) is limited to up = Imax, lo = −Imax again ('Current Limits') before I_set", "§2.5.1.2, Figure 2-8, p.2-22"),
            n("Imax", "Imax corresponds to the motor's nominal current (0x3001-01) or output current limit (0x3001-02) depending on I2t level motor (0x3200-01).", "§2.5.1.2 model parameters of velocity control, p.2-22"),
            n("tuned velocity loop, Case 1, filter", "DCX 35 L, ENX16 EASY 256 CPT, disc, after the regulation tuning: torque constant 14.452 mNm/A; P gain 324.927 mA·s/rad; I gain 2675.916 mA/rad; filter 395 Hz; velocity observer inertia 357.503 g·cm²", "Table 2-14, p.2-27"),
            n("tuned velocity loop, Case 1, observer", "the same system, 'a more aggressive PI controller': torque constant 14.452 mNm/A; P gain 1127.098 mA·s/rad; I gain 12838.180 mA/rad; velocity observer inertia 357.503 g·cm²", "Table 2-15, p.2-28 to 2-29"),
            n("tuned velocity loop, Case 2", "EC-i 40 (496660), Hall sensors, belt drive: torque constant 38.120 mNm/A; P gain 138.551 mA·s/rad; I gain 10494.003 mA/rad; velocity observer inertia 402.538 g·cm²", "Table 2-17, p.2-31 to 2-32"),
            n("tuned velocity loop, Case 3", "EC 4pole 30, AEDL-5810 5000 CPT, belt drive, 'obtained from auto tuning': torque constant 26.518 mNm/A; P gain 968.601 mA·s/rad; I gain 16748.581 mA/rad; velocity observer inertia 348.148 g·cm²", "Table 2-19, p.2-33"),
        ],
    },
    Datasheet {
        id: "maxon-epos4-firmware",
        vendor: "maxon",
        title: "EPOS4 Firmware Specification",
        document: "EPOS4 Firmware Specification, CCMC | 2026-07 | rel13740",
        file: Some("maxon/EPOS4-Firmware-Specification-En.pdf"),
        sha256: Some("66fe32f15ab0bcbf9a008d0d0da8ffe395064c6716edcb3f3b28907f7160e64f"),
        url: Some("https://www.maxongroup.com/medias/sys_master/root/9579215585310/EPOS4-Firmware-Specification-En.pdf"),
        numbers: &[
            n("velocity regulation", "Velocity regulation is implemented with a digital PI controller. The object holds all parameters of the velocity controller.", "§6.2.63 Velocity control parameter set (0x30A2), p.6-171"),
            n("velocity controller default gains", "P gain (0x30A2-01) in µA·s/rad, default value 20'000; I gain (0x30A2-02) in µA/rad, default value 500'000", "§6.2.63.1-2, p.6-171"),
            n("velocity feedforward defaults", "FF velocity gain (0x30A2-03) and FF acceleration gain (0x30A2-04): default value 0", "§6.2.63.3-4, p.6-172"),
            n("velocity filter default", "Velocity controller filter cut-off frequency (0x30A2-05) in Hz: default value 600, value range 1 to 10'000", "§6.2.63.5, p.6-172"),
            n("velocity control structure", "Velocity Control Structure: 1 PI velocity controller (low pass filter); 2 PI velocity controller (observer)", "Table 6-104 Control structure bits 7…4, p.6-136"),
            n("I2t current limitation", "With properly setup Motor data, the device will limit the output current according to I2t method with the parameters «Nominal current», «Output current limit», and «Thermal time constant winding».", "§3.11.2, p.3-52"),
        ],
    },
    Datasheet { id: "maxon-sto-card", vendor: "maxon", title: "Safety Card STO user manual", document: "user manual", file: Some("maxon/Safety-Card-STO-User-Manual-En.pdf"), sha256: Some("32a71970840cc7b92e254bda4f1a5329615d05e8bc8c726338392373a9ae11c9"), url: Some("https://www.maxongroup.com/medias/sys_master/root/9567256281118/Safety-Card-STO-User-Manual-En.pdf"), numbers: &[n("safety function", "two-channel STO to IEC 61800-5-2, SIL 3, PL e Cat. 3, PFHd 3.17e-9/h", "Table 2-4"), n("reaction time", "≤ 10 ms", "Table 2-4"), n("STO inputs", "IEC 61131-2 type 1: logic 0 < 5 V, logic 1 > 15 V, 2.3 mA at 24 V", "Table 6-11")] },
    Datasheet { id: "maxon-sto-certificate", vendor: "maxon / CertX", title: "Safety Card STO EU type-examination certificate 097-003-25", document: "valid 17.12.2025-16.12.2030", file: Some("maxon/Safety-Card-STO-EU-Type-Approval-En.pdf"), sha256: Some("62eda9b2de8053c1cdd6e2289d7e9debbaf0c4c42b2f5318db1ee1357e1d90a2"), url: Some("https://www.maxongroup.com/medias/sys_master/root/9578789994526/Safety-Card-STO-EU-Type-Approval-En.pdf"), numbers: &[n("certificate", "097-003-25, valid to 2030-12-16", "p.1")] },
    // ----- Power ---------------------------------------------------------------------
    Datasheet { id: "ti-bq76942", vendor: "Texas Instruments", title: "BQ76942 3-10S battery monitor and protector", document: "SLUSE14B", file: Some("ti/bq76942.pdf"), sha256: Some("d2980068bacb6de2c69988f576bfef7fcbfda3a896fa747a2973b1995034dcb2"), url: Some("https://www.ti.com/lit/ds/symlink/bq76942.pdf"), numbers: &[n("cells", "3-10 series; BAT 4.7-55 V", "p.1, §7.3"), n("cell voltage accuracy", "±10 mV 0-60 °C", "§7.3 p.9"), n("COV / CUV range", "1.012-5.566 V / 1.012-4.048 V in 50.6 mV steps", "§7.26 p.19-20"), n("interface", "400 kHz I2C, SPI, HDQ", "p.1")] },
    Datasheet { id: "ti-tpsm63610", vendor: "Texas Instruments", title: "TPSM63610 3-36 V, 8 A buck module", document: "SLVSGU1A", file: Some("ti/tpsm63610.pdf"), sha256: Some("5f50a5e943156726c4f0111028bce41e7641535a4339ea4d2bdd5c2b685baca1"), url: Some("https://www.ti.com/lit/ds/symlink/tpsm63610.pdf"), numbers: &[n("input / output", "3-36 V in, 8 A continuous, 1-20 V out", "§6.3 p.5"), n("efficiency", "93 % at 24 V in, 5 V, 4 A", "§6.6 p.9"), n("size", "7.5 × 6.5 × 4 mm", "p.1")] },
    Datasheet { id: "recom-rpmb12", vendor: "RECOM", title: "RPMB12-3.0 buck module, 12 V 3 A", document: "RPMB-3.0 datasheet", file: Some("recom/RPMB-3_0.pdf"), sha256: Some("744d3c66258cb585453e0a87cbc59f343b3b3d74b03acbc8702c3e37d3f4efe3"), url: Some("https://g.recomcdn.com/media/Datasheet/pdf/.fyoe8a5Y/.td1e76d41b0f92d99d152/Datasheet-323/RPMB-3_0.pdf"), numbers: &[n("input / output", "12.8-36 V in, 12 V 3.0 A max", "p.1-2"), n("efficiency", "93 % typ at 24 V in, full load", "p.1")] },
    Datasheet { id: "ti-bq25756", vendor: "Texas Instruments", title: "BQ25756 bidirectional buck-boost charge controller", document: "SLUSEN5A", file: Some("ti/bq25756.pdf"), sha256: Some("75faf67e43da19bb009862ce2f33909600b9aed4e2a521134d8be52686583b0e"), url: Some("https://www.ti.com/lit/ds/symlink/bq25756.pdf"), numbers: &[n("input / battery", "4.2-70 V in, 1-14 Li-ion cells", "p.1, §5.3"), n("charge current", "0.4-20 A in 50 mA steps (5 mΩ sense), ±3 %", "p.8, p.24"), n("charge voltage accuracy", "±0.5 % 0-85 °C", "p.8"), n("input current limit", "IAC_DPM, REG0x06 bits 10:2: 400-20000 mA, 50 mA a step with a 5 mΩ RAC_SNS; the actual limit is the lower of IAC_DPM and the ILIM_HIZ pin", "p.40 Table 6-11"), n("input current accuracy", "±3 % at 20 A, ±4 % at 10 A, ±7 % at 5 A (RAC_SNS 2 mΩ, forward mode)", "p.9 §5.5")] },
    Datasheet { id: "omron-g9se", vendor: "Omron", title: "G9SE-221-T05 safety relay unit with off-delay outputs", document: "J198 datasheet", file: Some("omron/j198_g9se_safety_relay_unit_datasheet_en.pdf"), sha256: Some("f6c7b523577c2c3eb6e6348d49572d0bc41d8ecd6fb088acc9da704cdc12dfda"), url: Some("https://files.omron.eu/downloads/latest/datasheet/en/j198_g9se_safety_relay_unit_datasheet_en.pdf"), numbers: &[n("rating", "PL e / Cat. 4 (EN ISO 13849-1), SIL 3 (IEC 62061)", "p.2, p.18"), n("off-delay steps", "0, 0.1-0.8 (0.1 steps), 1, 1.5, 2, 2.5, 3, 4, 5 s; ±10 %", "p.8-9"), n("supply", "24 VDC −15/+10 % (20.4-26.4 V), 4 W max", "p.9"), n("contacts", "2 instantaneous + 2 off-delayed NO; 30 VDC 5 A resistive", "p.9")] },
    // ----- Switches, light ring, audio, casters ---------------------------------------
    Datasheet { id: "mayser-sk-eks", vendor: "Mayser", title: "Miniature safety edge SK EKS/W 011 TPE", document: "PI-SK-MSL v2.04 (2025)", file: Some("mayser/PI-SK-MSL_EN-metric.pdf"), sha256: Some("9823c7d7c14ff76790761107ef71b957ab2bd79045a8e7246653ef05fd54a449"), url: Some("https://www.mayser.com/media/1815/download/PI-SK-MSL_EN-metric.pdf?v=4"), numbers: &[n("actuation distance", "< 2.0 mm (Ø80 test cylinder)", "p.18 technical data"), n("actuation force", "< 25 N (Ø200 rod, 23 °C)", "p.18"), n("B10D", "2 × 10⁶; ISO 13856-2", "p.18"), n("terminating resistor", "1k2 / 2k2 / 5k6 / 8k2 ±1 %; pressed < 400 Ω; 1-10 mA, ≤ 24 VDC", "p.18, p.6")] },
    Datasheet { id: "omron-a22ne", vendor: "Omron", title: "A22NE emergency stop push-button switches", document: "A263 datasheet", file: Some("omron/a263_a22ne_emergency_stop_push_button_switches_datasheet_en.pdf"), sha256: Some("1cca916da3d6a95169de6a61e3b3eaf418217ab50ec2666fd566ec967da25bc7"), url: Some("https://files.omron.eu/downloads/latest/datasheet/en/a263_a22ne_emergency_stop_push_button_switches_datasheet_en.pdf"), numbers: &[n("type", "A22NE-M-PD02-N: push-lock, turn-reset, Ø40 red head, 2NC", "p.8"), n("panel hole", "Ø22.3 +0.4/0 mm, panel 1-5 mm", "p.16"), n("depth behind panel", "55 mm; head 32 mm in front", "p.15"), n("certification", "TÜV: EN 60947-5-1 direct opening, EN 60947-5-5", "p.11"), n("minimum load", "1 mA at 5 VDC", "p.11")] },
    Datasheet { id: "omron-d2f", vendor: "Omron", title: "D2F subminiature basic switch", document: "en-d2f", file: Some("omron/en-d2f.pdf"), sha256: Some("d3f2ed08101cf7ec6f57577643225f73faa5475026dda0072bcddf2d99fb04db"), url: Some("https://omronfs.omron.com/en_US/ecb/products/pdf/en-d2f.pdf"), numbers: &[n("D2F-01L2-D3", "hinge roller lever, gold contacts, 0.1 A at 30 VDC, min 1 mA at 5 VDC", "p.2"), n("travel", "OT ≥ 0.55 mm, OP 13 ± 2 mm (lever)", "p.5")] },
    Datasheet { id: "acconeer-exptool-faq", vendor: "Acconeer", title: "Exploration Tool FAQ (docs/exploration_tool/faq.rst)", document: "acconeer/acconeer-python-exploration at 92ae53aaeb2468bca7c67c8a0434c910e08b84bf", file: Some("acconeer/exploration-tool-faq-92ae53a.rst"), sha256: Some("6458adbe0ed5f7577810edde1aded658e06e8ca931e508b1aede90e963e64454"), url: Some("https://raw.githubusercontent.com/acconeer/acconeer-python-exploration/92ae53aaeb2468bca7c67c8a0434c910e08b84bf/docs/exploration_tool/faq.rst"), numbers: &[n("default rate", "the Exploration Tool defaults to auto-baud at 2 Mbps, beyond the practical limit of some XM125 carriers (SparkFun board); start at 115,200 bps", "\"Streaming fails with parsing errors on the SparkFun XM125 board\", lines 162-172")] },
    Datasheet { id: "sultanova2009", vendor: "Acta Physica Polonica A (peer-reviewed)", title: "N. Sultanova, S. Kasarova, I. Nikolov, Dispersion Properties of Optical Polymers, Acta Phys. Pol. A 116(4), 585-587 (2009), doi:10.12693/APhysPolA.116.585", document: "Proceedings of PHOTONICA09", file: Some("actaphyspol/sultanova2009-a116z442.pdf"), sha256: Some("0863cb590d89cd93efe1916786c85858c61510f5de45f8fb53f82656cb927089"), url: Some("https://doi.org/10.12693/APhysPolA.116.585"), numbers: &[n("PMMA refractive index", "1.484 at 833 nm, 1.483 at 879 nm (measured)", "Table, p.586"), n("PMMA Abbe numbers", "νd 59.2, ν879 96.7", "Table, p.586")] },
    Datasheet { id: "mcc-acrypet", vendor: "Mitsubishi Chemical", title: "Acrylic Molding Material ACRYPET catalogue", document: "printed 2023.5 (MCC)", file: Some("mitsubishi-chemical/acrypet_catalog_en.pdf"), sha256: Some("10584be9d751d04a0e4ac77d3fc6eb949dba20063adf7265cd31a16d7dfeb5fe"), url: Some("https://www.m-chemical.co.jp/en/products/departments/mcc/mma_pmma/product/acrypet_catalog_en.pdf"), numbers: &[n("near-infrared filter colours", "VH PF076A trans limit 760 nm; ≈ 91.5 % at 850 nm, 91 % flat 820-880 nm, < 1 % at 720 nm and below (t = 2 mm, read from the curve, ±1 %)", "p.9 near-infrared radiation penetration filter colour"), n("refractive index", "nD 1.49 (VH 001, ISO 489)", "p.5 general properties")] },
    // ----- The light ring, the audio parts and the casters ----------------------
    Datasheet { id: "osram-lo-t67f", vendor: "ams OSRAM", title: "LO T67F.01 amber TOPLED (Q65113A5211)", document: "V1.4, 2025-06-12", file: Some("ams-osram/LO-T67F-01.pdf"), sha256: Some("a3fed237481c9c3ce634e2ab8112508aff50965719046524fbe870634d1fdb79"), url: Some("https://look.ams-osram.com/m/39c411f4ca65ad77/original/LO-T67F-01.pdf"), numbers: &[n("dominant wavelength", "600 / 606 / 609 nm (min/typ/max)", "p.5"), n("luminous intensity", "1120-2240 mcd at 20 mA (AABA)", "p.3"), n("forward voltage", "1.90 / 2.15 / 2.50 V at 20 mA", "p.5"), n("viewing angle", "120° at 50 % intensity (2φ, typ.)", "p.5")] },
    Datasheet { id: "ti-tlc5947", vendor: "Texas Instruments", title: "TLC5947 24-channel 12-bit PWM LED driver", document: "SBVS114B", file: Some("ti/tlc5947.pdf"), sha256: Some("5212c127bb5e5230ac9eadecbe356afb17a533dcca5649e4a376a3f5f73f416b"), url: Some("https://www.ti.com/lit/ds/symlink/tlc5947.pdf"), numbers: &[n("channels", "24 constant-current sinks, 2-30 mA, outputs to 30 V", "p.1, §6.3 p.5"), n("SCLK", "30 MHz standalone, 15 MHz cascaded", "p.5"), n("VCC", "3.0-5.5 V, VIH ≥ 0.7 VCC", "p.5")] },
    Datasheet { id: "seeed-respeaker-v3", vendor: "Seeed Studio", title: "ReSpeaker Mic Array v3.0 (XVF3000) product datasheet, SKU 107990053", document: "product datasheet (Seeed CDN)", file: Some("seeed/respeaker-mic-array-v3-xvf3000-product-datasheet-107990053.pdf"), sha256: Some("167c5421a9a93edbf6c7e638887a538f8148b62519177eb20a0a70bf00094802"), url: Some("https://files.seeedstudio.com/Bazaar/product_pdf/107990053.pdf"), numbers: &[n("microphones", "4", "p.3"), n("interface", "USB Audio Class 1.0, max 16 kHz", "p.2-4"), n("supply", "5 V, 180 mA (LEDs on)", "p.4"), n("board", "70 × 70 × 13.3 mm", "p.4")] },
    Datasheet { id: "pui-as04008pr", vendor: "PUI Audio", title: "AS04008PR-6 Ø40 mm speaker, 8 Ω 3 W", document: "Rev A, 2024-03-25", file: Some("pui-audio/AS04008PR-6.pdf"), sha256: Some("536a8edc7d55ea88c1cd3153d4fda826ada0e0c4d452c356de6924c4eef3e24a"), url: Some("https://api.puiaudio.com/filename/AS04008PR-6.pdf"), numbers: &[n("rating", "8 Ω ± 15 %, 3.0 W rated, 4.0 W max", "p.1"), n("size", "Ø40 ± 0.3 × 19 mm, 13.5 g", "p.1, p.4")] },
    Datasheet { id: "omnitrack-oc50", vendor: "Omnitrack", title: "OC50 Omnicaster ball caster", document: "OC50_2D drawing, revision 01", file: Some("omnitrack/OC50_2D.pdf"), sha256: Some("600b55f4c9f5966721c49ae519db3ba34ccf6c0b8efe14e777d57506c5457fab"), url: Some("https://resources.omnitrack.com/files/pdf/OC50_2D.pdf"), numbers: &[n("ball", "Ø50.8 mm, phenolic resin", "drawing"), n("housing", "Ø75 mm, polypropylene; 77 mm floor to mounting face; ball 17.8 mm below the housing", "drawing"), n("load", "60 kg; 1 m/s max (catalogue p.17)", "drawing; Omnitrack_UK.pdf p.17")] },
    // ----- The drive suspension, the route thresholds and the cliff IMU candidate
    Datasheet { id: "gutekunst-d276", vendor: "Gutekunst Federn", title: "Compression spring D-276 (spring steel, Ø 2.5 x 20 x 81.5 mm)", document: "federnshop.com product page (read 2026-11-14 with WebFetch)", file: None, sha256: None, url: Some("https://www.federnshop.com/en/products/compression_springs/d-276.html"), numbers: &[n("geometry", "d 2.5 mm; De 22.5 mm (Detol ±0.35 mm); mean D 20 mm; L0 81.5 mm (L0tol ±1.65 mm); n 8.5 active coils; closed and ground", "product table"), n("rate", "R 5.852 N/mm (no tolerance listed)", "product table"), n("static use", "Fn 292.61 N (±14.11 N) 'maximum force in static use'; Ln 31.5 mm 'Minimum length in static use'; sn 50 mm", "product table"), n("dynamic use", "Fndyn 242.866 N (±13.93 N) 'maximum force in dynamic use'; Lndyn 40 mm 'Minimum length in dynamic use'; shdyn 15.58 mm 'Maximum stroke in dynamic use'", "product table"), n("guides", "Dd 16.8 mm 'maximum diameter of mandrel'; Dh 23.3 mm 'minimum diameter of bush'; buckling length Lk not given", "product table"), n("material and mass", "EN 10270-1; 25.5988 g per piece; 5.11 EUR for 1 piece", "product table")] },
    Datasheet { id: "ezaccess-transitions-mat", vendor: "EZ-ACCESS", title: "TRANSITIONS® Angled Entry Mat (recycled rubber threshold ramp)", document: "ezaccess.com product page (read 2026-11-15 with WebFetch)", file: None, sha256: None, url: Some("https://ezaccess.com/products/transitions-angled-entry-mat-home"), numbers: &[n("1/2\" size", "Usable Size (H x L x W) 1/2\" x 3\" x 36-1/16\"; Overall 1/2\" x 3\" x 36-7/8\"; 2 lbs.", "size table"), n("3/4\" size", "Usable Size (H x L x W) 3/4\" x 5-3/4\" x 36-1/16\"; Overall 3/4\" x 5-3/4\" x 37-5/8\"; 4 lbs.", "size table"), n("taper", "The mat tapers to approximately .125\" at the bottom", "specifications"), n("edge", "the edge that meets the threshold is straight (no bevel) and perpendicular to the ground", "description"), n("material and load", "Made From Recycled Rubber; 850 lbs.", "specifications"), n("slope", "not stated: follow the mobility equipment owner guide for acceptable slope", "description")] },
    Datasheet { id: "bosch-bmi088", vendor: "Bosch Sensortec", title: "BMI088 6-axis IMU (evaluated, not chosen: the cliff stop's tilt correction for a site that cannot ramp)", document: "bosch-sensortec.com product page (read 2026-11-15 with WebFetch); datasheet BST-BMI088-DS001 linked there", file: None, sha256: None, url: Some("https://www.bosch-sensortec.com/products/motion-sensors/imus/bmi088/"), numbers: &[n("accelerometer ranges", "± 3 g: 10920 LSB/g; ± 6 g: 5460 LSB/g; ± 12 g: 2730 LSB/g; ± 24 g: 1365 LSB/g", "technical data"), n("accelerometer noise and offset", "noise density (typ.) 175 μg/√Hz; zero offset (typ. over life-time) ± 20 mg; TCO ± 0.2 mg/K", "technical data"), n("gyroscope", "± 125 to ± 2000°/s; noise density (typ.) 0.014 °/s/√Hz; zero offset ± 1°/s", "technical data"), n("electrical", "VDD 2.4 … 3.6 V; 5.15 mA full operation; SPI, I²C, 4x digital interrupts; -40 … +85°C; LGA 3 x 4.5 x 0.95 mm³", "technical data")] },
    // ----- Certificates and the product computer ----------------------------------------
    Datasheet { id: "ti-tms570-certificate", vendor: "Texas Instruments / TÜV SÜD", title: "TMS570LC43x functional safety certificate Z10 088989 0025 Rev. 00", document: "TI SPNQ012A", file: Some("ti/spnq012a.pdf"), sha256: Some("e0390b931ffdbe982fabc1632c4853362c565ac3f9a9be128cfdce2a178249db"), url: Some("https://www.ti.com/lit/cr/spnq012a/spnq012a.pdf"), numbers: &[n("scope", "up to SIL 3 / up to ASIL D (IEC 61508, ISO 26262), listed ZWT orderables, e.g. TMS5704357BZWTQQ1", "p.1-2"), n("validity", "issued 2022-04-21, valid until 2027-04-19", "p.1")] },
    Datasheet { id: "ti-tms570-safety-manual", vendor: "Texas Instruments", title: "Safety manual for TMS570LC43x Hercules MCUs", document: "SPNU540A", file: Some("ti/spnu540a.pdf"), sha256: Some("5fc8971d265c3f856a59c179f3b01cbf1fe153ddb5866ffa0c5f9d75258db268"), url: Some("https://www.ti.com/lit/fs/spnu540a/spnu540a.pdf"), numbers: &[n("FMEDA", "in the detailed safety analysis report SPNU542 (on request from TI)", "§2.1")] },
    Datasheet { id: "ti-launchxl2-570lc43", vendor: "Texas Instruments", title: "LAUNCHXL2-570LC43 LaunchPad design files (EAGLE)", document: "SPRR398", file: Some("ti/sprr398.zip"), sha256: Some("109f182a6598ee30546d56033832c9cf1c21aea3a06ece3b4cf2bb5388322642"), url: Some("https://www.ti.com/lit/zip/sprr398"), numbers: &[n("board", "130.81 × 67.31 mm; mounting holes Ø2.39 at (13.97, 6.985), (114.30, 6.985), (13.97, 60.325), (114.30, 60.325)", "LAUNCHXL2_570LC43_RM57L.brd"), n("headers", "1×50 rows J9 at y 65.405 and J10 at y 1.905; RJ45 J11, micro-USB J16, DC jack J17", "LAUNCHXL2_570LC43_RM57L.brd")] },
    Datasheet { id: "qnx-safety-certificate-802", vendor: "BlackBerry QNX / TÜV Rheinland", title: "QNX OS for Safety 8.0.2 certificate 968/FSP 2999.00/25", document: "2025-08-15, revision list 2026-03-25", file: Some("qnx/968_FSP_2999_00_25_en_el.pdf"), sha256: Some("3d88f71a857ab3e5d6c2bdd4cc8345bca21b473cfadccb06a712ddb73d6b2190"), url: Some("https://fs-products.tuvasi.com/files/certificates/certificates_asi/2025/FSP/968_FSP_2999_00_25/968_FSP_2999_00_25_en_el.pdf"), numbers: &[n("scope", "IEC 61508-1/-3 SC 3, ISO 26262 ASIL D, IEC 62304 Class C", "p.1")] },
    Datasheet { id: "qnx-safety-certificate-804", vendor: "BlackBerry QNX / TÜV Rheinland", title: "QNX OS for Safety 8.0.4 certificate 968/FSP 2999.02/26", document: "2026-03-16", file: Some("qnx/968_FSP_2999_02_26_en_el.pdf"), sha256: Some("7c82da9ffc93cf5cebd96de3eb316d1da17da7ebdb12390243109e405fe31268"), url: Some("https://fs-products.tuvasi.com/files/certificates/certificates_asi/2026/FSP/968_FSP_2999_02_26/968_FSP_2999_02_26_en_el.pdf"), numbers: &[n("scope", "SEooC up to ASIL D; SIL 3; IEC 62304 Class C", "p.1")] },
    // ----- Integration: UART, SCI, re-addressing, coax, 24 V rail, brake driver, window ----
    Datasheet { id: "arm-pl011", vendor: "Arm", title: "PrimeCell UART (PL011) Technical Reference Manual", document: "DDI 0183G, r1p5", file: Some("arm/pl011-ddi0183g.pdf"), sha256: Some("9cfe1a296ebe7accd905fb569e4c545ed9ca01d8341603568017319abe7e51e7"), url: Some("https://documentation-service.arm.com/static/5e8e36c2fd977155116a90b5"), numbers: &[n("maximum baud", "921600 bps in UART mode", "§2.1 p.2-2"), n("baud generator", "dc up to UARTCLK/16", "p.1-3, §2.4.2 p.2-10")] },
    Datasheet { id: "ti-spnu563", vendor: "Texas Instruments", title: "TMS570LC43x Technical Reference Manual", document: "SPNU563A, March 2018", file: Some("ti/spnu563a.pdf"), sha256: Some("59f49864aa5a1ddef91ddd4847d4d414765548eea8193dcb9a4e8dafa248aee1"), url: Some("https://www.ti.com/lit/ug/spnu563a/spnu563a.pdf"), numbers: &[n("LIN/SCI baud", "VCLK / (16 (P + 1 + M/16)); max VCLK/32 (3.125 Mbit/s at 100 MHz)", "§29.1.1 p.1622, §29.2.1.3 p.1629"), n("DCAN bit time", "8-25 time quanta, prescaler 1-1024", "§27.3.2.1 p.1423")] },
    Datasheet { id: "st-um2931", vendor: "STMicroelectronics", title: "UM2931 A guide to using the VL53L4CD ultra lite driver (ULD)", document: "UM2931 Rev 3, Nov 2022", file: Some("st/um2931.pdf"), sha256: Some("fe3d7994b03a78f622063a37ac6eba8d53d7e64a98be453eda25210aab3b5b13"), url: Some("https://www.st.com/resource/en/user_manual/um2931-a-guide-to-using-the-vl53l4cd-ultra-lite-driver-uld-stmicroelectronics.pdf"), numbers: &[n("address change", "VL53L4CD_SetI2CAddress(); all XSHUT low, raise one, set its address, repeat; each XSHUT on a host GPIO", "§1.2 p.2, p.3")] },
    Datasheet { id: "times-xf178", vendor: "Times Microwave Systems", title: "XtendedFlex XF-178 flexible coax", document: "datasheet v2", file: Some("timesmicrowave/times-xtendedflex-178-datasheet-v2.pdf"), sha256: Some("1d6f15fc1969b8cd50597d6eb4e854f231ac34182b292f563feaeeeb46d2b913"), url: Some("https://timesmicrowave.com/wp-content/uploads/2023/03/times-xtendedflex-178-datasheet-v2.pdf"), numbers: &[n("size", "OD 3.05 mm, minimum bend radius 16.9 mm", "p.1"), n("flex life", "> 7 million cycles, drag chain at R = 1.5 in (38 mm)", "p.1"), n("attenuation at 3 GHz", "3.32 dB/m from the maker's formula (K1 4.78038, K2 0.02352)", "p.1")] },
    Datasheet { id: "adi-ltm8056", vendor: "Analog Devices", title: "LTM8056 58 VIN buck-boost µModule regulator", document: "8056fa", file: Some("adi/ltm8056.pdf"), sha256: Some("5759577ff6410e7e444abf04c1c1e7d96ff1bfecc66df2964077f35ceb350eaa"), url: Some("https://www.analog.com/media/en/technical-documentation/data-sheets/8056fa.pdf"), numbers: &[n("input / output", "5-58 V in, 1.2-48 V out; 24 V row 7-58 V in", "p.1, Table 1 p.11"), n("output current at 24 V out", "≈ 2.5 A at 15 V in (graph)", "p.5"), n("package", "BGA 15 × 15 × 4.92 mm", "p.1")] },
    Datasheet { id: "ti-tps272c45", vendor: "Texas Instruments", title: "TPS272C45 dual 45 mΩ 24 V industrial high-side switch", document: "SLVSF24C", file: Some("ti/tps272c45.pdf"), sha256: Some("25a33436d2ff9bd4bbe10ff01648dd33f1fb7b9b385b73e8decf682bbbb031b2"), url: Some("https://www.ti.com/lit/ds/symlink/tps272c45.pdf"), numbers: &[n("supply", "6-36 V", "p.1"), n("logic input", "VIH ≥ 2 V, VIL ≤ 0.8 V", "p.11"), n("current limit", "0.7-4 A adjustable; RILIM 10 kΩ: 1.58 / 2.05 / 2.3 A", "p.1, p.10"), n("clamp", "VDS,clamp 49 / 53 / 61 V at 24 V", "p.8"), n("PWM", "≤ 1 kHz", "p.12")] },
    Datasheet { id: "sabic-slx2271t", vendor: "SABIC", title: "LEXAN SLX2271T IR-transparent polycarbonate copolymer", document: "TDS rev 2025-06-06; LiDAR flyer 2020", file: Some("sabic/SABIC_LEXAN_SLX2271T_Global_TDS_rev20250606.pdf"), sha256: Some("72fbeb630d3b2e54beb84e522a97923deb7f805909a6479cd92fe593c3ad5f71"), url: Some("https://www.sabic.com/en/products/documents/lexan-copolymer_slx2271t_global_technical_data_sheet/en"), numbers: &[n("transmission at 905 nm", "90.46 % at 1 mm (SABIC LiDAR flyer 2020, p.1; colour not stated)", "flyer p.1"), n("refractive index", "1.59 (ISO 489)", "TDS p.2")] },
    Datasheet { id: "ti-tda4vh", vendor: "Texas Instruments", title: "TDA4VH-Q1 (J784S4) processor datasheet", document: "SPRSP79D", file: Some("ti/tda4vh-q1.pdf"), sha256: Some("b9dc9ba346a534ab11e7d96cc59ca50d0a592e6cf1d5b6ea759bdbfc15cfdaa4"), url: Some("https://www.ti.com/lit/ds/symlink/tda4vh-q1.pdf"), numbers: &[n("cores", "8× Cortex-A72 2.0 GHz, 8× Cortex-R5F, 4× C7x + MMAv2 (32 TOPS)", "p.1"), n("CSI-2", "3× 4-lane RX up to 2.5 Gbps per lane", "p.1"), n("package", "31 × 31 mm FCBGA-1414", "p.1")] },
    Datasheet { id: "epson-tg2016smn", vendor: "Seiko Epson", title: "TG2016SMN / TG2520SMN TCXO specification", document: "TG2016/2520SMN_EN ver. 2.0", file: Some("epson/TG2016SMN_en.pdf"), sha256: Some("5d84ec22ffecb22393646dee45ba27b75451d30a803d5b9fd14cac7beaf790f6"), url: Some("https://download.epsondevice.com/td/pdf/app/TG2016SMN_en.pdf"), numbers: &[n("package", "2.0 × 1.6 × 0.73 mm (TG2016SMN)", "outline dimensions, p.1"), n("48 MHz ordering codes", "TG2016SMN MCGNNM X1G005441031625 (VCC 2.8-3.63 V), ECGNNM X1G005441021625 (VCC 1.8 V); ±0.5 ppm, no VC", "[1] (2) product number table, p.2"), n("supply voltage", "1.7-1.9 V (1.8 V ± 0.1 V); 2.66-2.94, 2.85-3.15, 3.135-3.465 V (2.8 / 3.0 / 3.3 V ± 5 %)", "[3] recommended operating conditions, p.3"), n("output load", "10 kΩ // 10 pF ± 10 %; external DC-cut capacitor ≥ 0.01 µF on OUT", "[3] recommended operating conditions, p.3"), n("frequency tolerance", "±0.5 ppm before reflow, ±1.5 ppm after reflow (+25 °C, 24 h after soldering)", "[4-1] frequency characteristics, p.3"), n("frequency / temperature", "±0.5 ppm, −40 to +85 °C, against +25 °C", "[4-1] frequency characteristics, p.3"), n("frequency / load and supply", "±0.1 ppm for load ± 10 %, ±0.1 ppm for VCC ± 5 %", "[4-1] frequency characteristics, p.3"), n("ageing", "40-55 MHz: ±1.5 ppm 1 year, ±2.5 ppm 3 years, ±3 ppm 5 years, ±5 ppm 10 years (estimated from reliability tests, not guaranteed)", "[4-1] frequency characteristics, p.3"), n("current", "2.0 mA max at 40-50 MHz", "[5] electrical characteristics, p.4"), n("output", "clipped sine, ≥ 0.8 Vpp", "[5] electrical characteristics, p.4"), n("start-up", "1.0 ms to 90 % amplitude; 2.0 ms to within ±0.5 ppm of the final frequency", "[5] electrical characteristics, p.4")] },
    Datasheet { id: "ti-swra640", vendor: "Texas Instruments", title: "CC13xx/CC26xx Hardware Configuration and PCB Design Considerations", document: "SWRA640H, May 2024", file: Some("ti/swra640h.pdf"), sha256: Some("a2fcd2c4cb2074ea4e6eaac63f14c53d50b107d4fa2b2d0e60cfb452837ee6f6"), url: Some("https://www.ti.com/lit/swra640"), numbers: &[n("TCXO input", "TCXO output on X48M_P; a clipped-sine TCXO through a series capacitor (internal common-mode bias)", "§7 TCXO support, p.28"), n("TCXO software", "HF clock source External 48 MHz TCXO with its type and max start-up time; reduced XOSC cap array; PowerCC26X2_Config.enableTCXOFxn powers the TCXO from a DIO and off in standby", "§7.2 software, p.29"), n("LaunchPad TCXO", "remove R5 and R6, mount 0 Ω at R7 and R8; XOSC cap array delta 0xE7, clipped sine, TCXO max start-up 0x14", "§7.3 usage of TCXO on CC1312R LaunchPad, p.29")] },
    Datasheet { id: "ti-swra682", vendor: "Texas Instruments", title: "Finding Settings for new PHYs for the CC13xx Family", document: "SWRA682, December 2020", file: Some("ti/swra682.pdf"), sha256: Some("b7d6c069d1608fe8676e629c85890674131f2a399a82123e32eb2d7ef33c68ed"), url: Some("https://www.ti.com/lit/swra682"), numbers: &[n("signal bandwidth", "SBW = 2·fm + 2·fdev, 2·fm = symbol rate (Carson's rule; GFSK is narrower)", "§4 eq. 1, p.3"), n("RX bandwidth", "RX BW > SBW + 4·XTALppm·fRF, XTALppm the total accuracy including initial tolerance, temperature drift, loading and ageing", "§4 eq. 2, p.3"), n("frequency offset tolerance", "Feedback to NCO1 (FB2NCO) widens the effective RX BW without widening the noise bandwidth", "§13.1")] },
    Datasheet { id: "ti-swcu185", vendor: "Texas Instruments", title: "CC13x2, CC26x2 SimpleLink Wireless MCU Technical Reference Manual", document: "SWCU185G, June 2024", file: Some("ti/swcu185g.pdf"), sha256: Some("0a7d5db1a2a75a61f9942661e1417f4c7735045456037e12c599d9ed6533bf0e"), url: Some("https://www.ti.com/lit/pdf/swcu185"), numbers: &[n("CCFG TCXO", "MODE_CONF_1.TCXO_TYPE bit 31 (1 = clipped sine); TCXO_MAX_START bits 30-24 in units of 100 µs", "§11.2.1.2 Table 11-4, p.816"), n("CCFG clock source", "MODE_CONF.XOSC_FREQ bits 19-18: 0 = external 48 MHz TCXO", "§11.2.1.4 Table 11-6")] },
    Datasheet { id: "heyco-strg", vendor: "Heyco (Penn Engineering)", title: "Pass-Through Thermoplastic Rubber Grommets (STRG)", document: "catalogue page 6-SBTRG, file r3", file: Some("heyco/6_SBTRG-r3.pdf"), sha256: Some("b656752ce523e0530030d5f04f536d6424d4fe42c4dbdee4e0c0679efb89c6fe"), url: Some("https://www.heyco.com/wp-content/uploads/2025/12/6_SBTRG-r3.pdf"), numbers: &[n("material", "TPE, hardness 80 Shore A, UL 94 V-0, −60 °C to +135 °C", "Quick Specs"), n("panel thickness", "0.8 to 3.2 mm for mounting holes 19.1 mm and up (0.8 to 2.4 mm below)", "table group headers; drawing note"), n("STRG 750-4", "13918: mounting hole 19.1 mm; head A 27.9, inner B 6.4, overall height C 10.7 mm", "product table"), n("STRG 875-7", "13920: mounting hole 22.2 mm; head A 31.0, inner B 11.2, overall height C 10.7 mm", "product table"), n("STRG 1093-10", "13924: mounting hole 27.8 mm; head A 36.6, inner B 16.0, overall height C 10.7 mm", "product table"), n("hole tolerance", "not stated", "product table")] },
    Datasheet { id: "takachi-ng", vendor: "Takachi Electronics Enclosure", title: "NG series rubber grommet (evaluated, not chosen)", document: "catalogue p.386 (NG_catalog, no revision printed)", file: Some("takachi/ng_catalog.pdf"), sha256: Some("80951650089b188afceae98ee663c68d08e0fe5c112478309dab88586a8a21c4"), url: Some("https://www.takachi-enclosure.com/assets/attachments/images/ng_catalog.pdf"), numbers: &[n("material", "EPDM, hardness A50 ± 5°, black, −30 °C to +100 °C (the -30 sizes); UL 94 not stated", "p.386 product table"), n("panel thickness", "2.8 ~ 3.0 mm for the -30 sizes", "p.386 product table")] },
    Datasheet { id: "bopla-m226-v0", vendor: "Bopla", title: "Euromas M 226-V0 enclosure (02226094) and the Euromas ABS / PC / F05 catalogue", document: "drawing 02226094; catalogue euromas-abs-pc-f05_en p.11", file: Some("bopla/02226094_M-226-V0.pdf"), sha256: Some("f89ce26f76e10c1f438496eb117f07ac77d00015a15d0cbc83c1f82208377dbe"), url: Some("https://www.bopla.de/en/enclosure-technology/euromas-abs-pc-f05/pc-ul-94-v0-single-coloured-1/enclosures-polycarbonate-v0/m-226-v0"), numbers: &[n("size", "outer A 120 × B 80 × C 85 mm; inside a1 113 × b1 73 mm; a2 94 / b2 36 mm between the corner pillars; assembly height c2 79.5 mm; IP65", "catalogue p.11 table 'Enclosures, polycarbonate V0' (sha256 6faa3846…, bopla/euromas-abs-pc-f05_en.pdf)"), n("material", "PC UL 94 V0: 'V0 = version in UL 94 V0 enclosure material'", "catalogue p.11 heading and notes"), n("walls", "outer 120/119 × 80/79 mm, inside 114/113 × 74/73 mm (rim/floor): side walls 3.0 mm at the same height; floor 3, lid 2.5 mm", "drawing 2K 226.007.03 (M/T 226 mit Nocken), section")] },
    Datasheet { id: "hummel-cg-2025", vendor: "HUMMEL", title: "Cable glands catalogue (HSK-K, HSK-ME multiple seal inserts, GM-FS locknuts, O-rings)", document: "Kat-CG-Katalog-en, 2025-12, 176 pp", file: Some("hummel/2025-12_Kat-CG-Katalog-en.pdf"), sha256: Some("18c7a49e34c234aeaa219725f55b244571ad1120f5eb03042cdccc93c8d21cb4"), url: Some("https://www.hummel.com/fileadmin/user_upload/hummel_com/Kabelverschraubungen/Print/2025-12_Kat-CG-Katalog-en.pdf"), numbers: &[n("HSK-K M20 × 1.5", "1.219.2001.50 (black): clamping 10-14 mm, thread GL 9 mm, height H 28 mm, across flats 27/27 mm, 4.5 N·m; polyamide V0 to UL 94; IP 54, IP 68 with the additional O-ring", "p.11"), n("HSK-ME, M20 × 1.5 / 16", "1.089.1601.19: 3 × 4 mm; 1.089.1614.19: 2 × 4.5 mm", "p.93"), n("multiple seal insert", "the cable diameter may be 20 % less than the hole, at most 1 mm less", "p.6"), n("GM-FS M20 × 1.5", "1.262.2001.50: height 6 mm, across flats 27 mm", "p.66"), n("O-ring M20", "1.321.2000.57: 17 × 1.8 mm NBR", "p.94"), n("through hole M20 × 1.5", "20.2 mm", "p.174")] },
    Datasheet { id: "sabic-lexan-945u-ul", vendor: "UL (SABIC Innovative Plastics)", title: "UL iQ card: Lexan 945U polycarbonate", document: "UL file E45329 (as published by Bopla)", file: Some("bopla/PC_UL_Lexan945U.pdf"), sha256: Some("d3dbb3544356bee56b6461092f16ef6016df670dabd0a3c5c6060fc950401a7a"), url: Some("https://www.bopla.de/fileadmin/product_data/00_Materialdatenblaetter/PC_Lexan945U/PC_UL_Lexan945U.pdf"), numbers: &[n("flame class", "V-0 at 1.5, 3.0 and 6.0 mm minimum thickness", "card table")] },
    Datasheet { id: "qidi-max4", vendor: "QIDI Technology", title: "QIDI Max4 3D printer technical data sheet", document: "Max4-TDS (the Download button on qidi3d.com/products/max4)", file: Some("qidi/Max4-TDS.pdf"), sha256: Some("ab5f567298e2c0091115b07d9c6966b5a9add716eef62a04f3aa22515b549edc"), url: Some("https://qidi3d.com/products/max4"), numbers: &[n("build volume", "390 × 390 × 340 mm", "print size"), n("chamber", "up to 65 °C, independent chamber heating (PTC heater, 500 W on the product page)", "chamber temperature"), n("nozzle and bed", "print head ≤ 370 °C; hot bed ≤ 120 °C", "print head; hot bed"), n("filaments", "PLA, PETG, ABS, ASA, TPU, PET, PA, PC, PVA and CF/GF grades; TPU 95A recommended (product page FAQ); no PC/ABS or flame-retardant grade listed", "supported filament")] },
    Datasheet { id: "qidi-asa", vendor: "QIDI Technology", title: "QIDI ASA filament technical data sheet", document: "Version 5.1, revised 07.2023 (linked as View TDS from qidi3d.com/pages/choose-the-right-filament-3d-filaments-guide-for-qidi-printers)", file: Some("qidi/QIDI-ASA-TDS.pdf"), sha256: Some("a25213876b47e652fe09ed983f6130faa28e316ad76362637ccc395792bafdf4"), url: Some("https://qidi3d.com/pages/choose-the-right-filament-3d-filaments-guide-for-qidi-printers"), numbers: &[n("density", "1.07 g/cm³ (ISO 1183)", "p.2"), n("HDT", "83 °C at 1.8 MPa; 93 °C at 0.45 MPa (ISO 75 A/B)", "p.2"), n("tensile Z", "breaking strength Z 27.87 ± 0.42 MPa; Young's modulus Z 2037 ± 64 MPa", "p.3"), n("tensile XY", "yield 38.5 ± 1.60 MPa; breaking 32.23 ± 1.13 MPa; modulus 2317 ± 246 MPa (ISO 527)", "p.3"), n("bending", "64.49 ± 1.3 MPa; modulus 2399 ± 147 MPa (ISO 178)", "p.3"), n("printing", "nozzle 240-260 °C; bed 100-110 °C; chamber 60-80 °C", "p.4")] },
    Datasheet { id: "qidi-tpu95a", vendor: "QIDI Technology", title: "QIDI TPU95A-HF filament technical data sheet", document: "Version 5.0, revised 07.2023 (linked from the same qidi3d.com filament guide)", file: Some("qidi/QIDI-TPU95A-HF-TDS.pdf"), sha256: Some("aecae6b621183444eb359d8e08099d6f30519e191342392b6b7a7e597b5bb196"), url: Some("https://qidi3d.com/pages/choose-the-right-filament-3d-filaments-guide-for-qidi-printers"), numbers: &[n("hardness", "95A (ISO 7619)", "p.2"), n("tensile XY", "breaking 31.81 ± 3.26 MPa; elongation at break 471 ± 81 %", "p.2"), n("printing", "nozzle 210-230 °C; bed 20-50 °C", "p.3")] },
    Datasheet { id: "pem-si", vendor: "PennEngineering (PEM)", title: "SI inserts for plastics", document: "SI-28 (7/16/26)", file: Some("pem/sidata.pdf"), sha256: Some("de450ebbf4d9c18a698e479c60e853f2fd5dead720a527dcfd7dfca35e05865d"), url: Some("https://www.pemnet.com/wp-content/uploads/sites/2/2022/06/sidata.pdf"), numbers: &[n("IUT M3", "IUTx-M3: length 5.74, outer knurl Ø4.55, pilot Ø3.86 mm; hole Ø4.01 (+0.08), minimum hole depth 6.5 mm", "p.6 metric table"), n("IUT M3 performance", "pull-out 730 N, torque-out 1.6 N·m in ABS (823 N, 1.8 N·m in PC); averages for ultrasonically inserted inserts", "p.10 IUT table"), n("boss", "boss diameter 2 × insert diameter; thinner walls reduce performance", "p.25"), n("installation", "flush or at most 0.13 mm above the surface; the mating part's clearance hole larger than the screw and smaller than the pilot", "p.26")] },
    // ----- Charging contacts (vigil-hw `charge`) -----------------------------------------
    Datasheet {
        id: "precidip-90738-as",
        vendor: "Preci-Dip",
        title: "90738-AS spring loaded contact, clip design: public product page",
        document: "precidip.com product page, saved 2026-11-14 (the drawing it links is marked proprietary and confidential and is not used)",
        file: Some("precidip/90738-AS-product-page.html"),
        sha256: Some("86a5b20cc888999cc33d4bc941cf3cbf647f5742af4fca40f21c6891b9b50502"),
        url: Some("https://precidip.com/product/90738-as/"),
        numbers: &[n("current", "Rated Current 12 Amps", "product page, specifications"), n("type", "Spring Loaded Contact, Clip Design", "product page, description")],
    },
];

pub fn find(id: &str) -> Option<&'static Datasheet> {
    INDEX.iter().find(|d| d.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_files_have_hashes() {
        for (i, a) in INDEX.iter().enumerate() {
            assert!(INDEX[i + 1..].iter().all(|b| b.id != a.id), "duplicate id {}", a.id);
            assert_eq!(a.file.is_some(), a.sha256.is_some(), "{}", a.id);
            if let Some(h) = a.sha256 {
                assert!(h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()), "{}", a.id);
            }
        }
    }
}
