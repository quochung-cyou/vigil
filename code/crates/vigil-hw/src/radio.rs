//! The E-Call radio's 48 MHz reference: the TCXO both CC1312Rs (the pendant
//! and the room node's receiver) run TI's narrowband PHY on, the CCFG that
//! selects it, and the frequency budget that PHY sets.
//!
//! The PHY [DS] is TI's "Narrowband, 9.6 kbps, ±2.4 kHz deviation, 2-GFSK,
//! 17.1 kHz RX bandwidth" (CC1312R SWRS210H §8.10) on 869.225 MHz, the centre
//! of EN 300 220-3-1's 869.200-869.250 MHz social-alarm band. [`PHY`] is its
//! one home: vigil-ecall reads the bit rate, deviation and carrier from here;
//! the band edges, duty cycle and e.r.p. are vigil-ecall's.
//!
//! The budget is TI SWRA682 §4 [DS]. The signal is about as wide as Carson's
//! rule, SBW = 2·fm + 2·fdev with 2·fm the symbol rate (eq. 1; GFSK shaping
//! makes it narrower), and the receiver's channel filter must hold it with
//! both ends' frequency errors of opposite sign:
//!
//! ```text
//! RX BW > SBW + 4·XTALppm·f_RF                                  (eq. 2)
//! ```
//!
//! where XTALppm is each device's total error: initial tolerance, temperature
//! drift, loading and ageing. For this PHY, (17.1 − 14.4) kHz / (4 · 869.225
//! MHz) = ±0.777 ppm per device.
//!
//! The TCXO [DS] is Epson's TG2016SMN at 48 MHz (spec ver. 2.0), the part TI
//! fits as Y7 on the LAUNCHXL-CC1312R1 rev D. Its temperature (±0.5), load
//! (±0.1) and supply (±0.1) terms total ±0.7 ppm and fit; its offset after
//! reflow (±1.5) and its first year's ageing (±1.5) do not, so each unit's
//! static offset must be calibrated out. vigil-ecall calibration.rs designs
//! that correction (a factory measurement [D], a measurement at the dock at
//! pairing, tracking in the receiver's acknowledgements, and the receiver
//! disciplined to the Room Compute Unit's clock). It is not built end to end:
//! nothing yet writes a pendant's pairing record or the dock's correction into
//! it (the dock's writer, ledger N-34), the Room Compute Unit has no
//! clock-status source for the discipline yet, and nothing has run on a radio.
//! [`budget`] states the budget with and without that calibration.
//!
//! Supply: TI's circuit powers the TCXO from a DIO (LaunchPad DIO30 through
//! R8; SWRA640H §7.2's `enableTCXOFxn` switches it off in standby). The DIO's
//! drop comes from the datasheet's typical VOH, so the VDDS floor it sets is a
//! design value [D] and a bench item. The pendant board does not depend on that
//! floor: it fits the 1.8 V ECGNNM behind a TI TLV75718P LDO enabled from a DIO
//! ([`PENDANT_TCXO_SUPPLY`]), in its supply range over the CC1312R's whole VDDS
//! range, so the TCXO no longer follows the pendant's cell.

/// A radio PHY's frequency plan: what the reference clock is chosen against.
#[derive(Clone, Copy, Debug)]
pub struct Phy {
    pub name: &'static str,
    /// Bit rate; for 2-GFSK one bit per symbol, so also the symbol rate.
    pub bit_rate_hz: f64,
    pub deviation_hz: f64,
    /// The receiver's channel filter.
    pub rx_bw_hz: f64,
    pub carrier_hz: f64,
    pub source: &'static str,
}

pub const PHY: Phy = Phy {
    name: "Narrowband, 9.6 kbps, ±2.4 kHz deviation, 2-GFSK, 17.1 kHz RX bandwidth",
    bit_rate_hz: 9_600.0,
    deviation_hz: 2_400.0,
    rx_bw_hz: 17_100.0,
    carrier_hz: 869.225e6,
    source: "ti-cc1312r: narrowband PHY (§8.10); the carrier is the centre of EN 300 220-3-1's 869.200-869.250 MHz band (vigil-ecall)",
};

impl Phy {
    /// SWRA682 eq. 1 (Carson's rule): 2·fm + 2·fdev, 2·fm being the symbol rate.
    pub fn signal_bw_hz(&self) -> f64 {
        self.bit_rate_hz + 2.0 * self.deviation_hz
    }

    /// SWRA682 eq. 2 solved for each device's allowed total error, ± ppm.
    pub fn allowed_ppm(&self) -> f64 {
        (self.rx_bw_hz - self.signal_bw_hz()) / (4.0 * self.carrier_hz) * 1e6
    }
}

/// One orderable supply variant of the TCXO.
#[derive(Clone, Copy, Debug)]
pub struct TcxoVariant {
    pub suffix: &'static str,
    pub ordering_code: &'static str,
    pub vcc_min_v: f64,
    pub vcc_max_v: f64,
}

/// A 48 MHz TCXO, every number from its datasheet (index id `datasheet`).
#[derive(Clone, Copy, Debug)]
pub struct Tcxo {
    pub part: &'static str,
    pub datasheet: &'static str,
    pub frequency_hz: f64,
    pub variants: &'static [TcxoVariant],
    /// Frequency tolerance at +25 °C after reflow (24 h after soldering), ± ppm.
    pub after_reflow_ppm: f64,
    /// Frequency / temperature, −40 to +85 °C against +25 °C, ± ppm.
    pub temperature_ppm: f64,
    /// Frequency / load coefficient for load ± 10 %, ± ppm.
    pub load_ppm: f64,
    /// Frequency / voltage coefficient for VCC ± 5 %, ± ppm.
    pub supply_ppm: f64,
    /// Ageing (years, ± ppm), estimated by the maker from reliability tests.
    pub ageing_ppm: &'static [(f64, f64)],
    pub current_max_a: f64,
    /// Clipped-sine output into the rated load (10 kΩ // 10 pF), minimum.
    pub output_vpp_min: f64,
    /// Start-up until the frequency is within ±0.5 ppm of final.
    pub start_up_s: f64,
    /// Length × width × height.
    pub size_m: [f64; 3],
    /// The external DC-cut capacitor on OUT, minimum.
    pub dc_cut_min_f: f64,
}

pub const TCXO: Tcxo = Tcxo {
    part: "Epson TG2016SMN 48 MHz",
    datasheet: "epson-tg2016smn",
    frequency_hz: 48e6,
    variants: &[
        TcxoVariant { suffix: "MCGNNM", ordering_code: "X1G005441031625", vcc_min_v: 2.66, vcc_max_v: 3.465 },
        TcxoVariant { suffix: "ECGNNM", ordering_code: "X1G005441021625", vcc_min_v: 1.7, vcc_max_v: 1.9 },
    ],
    after_reflow_ppm: 1.5,
    temperature_ppm: 0.5,
    load_ppm: 0.1,
    supply_ppm: 0.1,
    ageing_ppm: &[(1.0, 1.5), (3.0, 2.5), (5.0, 3.0), (10.0, 5.0)],
    current_max_a: 2.0e-3,
    output_vpp_min: 0.8,
    start_up_s: 2.0e-3,
    size_m: [0.0020, 0.0016, 0.00073],
    dc_cut_min_f: 0.01e-6,
};

/// The CC1312R's 48 MHz clock input and the DIO that powers the TCXO.
#[derive(Clone, Copy, Debug)]
pub struct ClockInput {
    pub frequency_hz: f64,
    /// Clipped sine on X48M_P through a series capacitor, peak to peak.
    pub vpp_min: f64,
    pub vpp_max: f64,
    /// GPIO VOH at `gpio_load_a` with VDDS `gpio_vdds_v` (25 °C, typical).
    pub gpio_voh_v: f64,
    pub gpio_vdds_v: f64,
    pub gpio_load_a: f64,
}

pub const CC1312R_INPUT: ClockInput = ClockInput {
    frequency_hz: 48e6,
    vpp_min: 0.8,
    vpp_max: 1.7,
    gpio_voh_v: 2.63,
    gpio_vdds_v: 3.0,
    gpio_load_a: 0.004,
};

impl ClockInput {
    /// The DIO's source resistance implied by its typical VOH [D].
    pub fn gpio_source_ohm(&self) -> f64 {
        (self.gpio_vdds_v - self.gpio_voh_v) / self.gpio_load_a
    }
}

/// The VDDS range over which a TCXO variant fed from a CC1312R DIO stays in
/// its supply range at the TCXO's maximum current (None if there is none) [D].
pub fn dio_vdds_window_v(t: &Tcxo, v: &TcxoVariant) -> Option<(f64, f64)> {
    let lo = v.vcc_min_v + CC1312R_INPUT.gpio_source_ohm() * t.current_max_a;
    (lo < v.vcc_max_v).then_some((lo, v.vcc_max_v))
}

/// The CCFG fields that select the TCXO (SWCU185G §11.2.1, SWRA640H §7.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ccfg {
    /// MODE_CONF.XOSC_FREQ: 0 = external 48 MHz TCXO.
    pub xosc_freq: u8,
    /// MODE_CONF_1.TCXO_TYPE: 1 = clipped sine (internal common-mode bias).
    pub tcxo_type: u8,
    /// MODE_CONF_1.TCXO_MAX_START, in units of [`TCXO_MAX_START_UNIT_S`].
    pub tcxo_max_start: u8,
    /// The XOSC cap-array delta TI gives for the LaunchPad's TG2016SMN.
    pub cap_array_delta: u8,
}

pub const TCXO_MAX_START_UNIT_S: f64 = 100e-6;
/// SWRA640H §7.3's cap-array delta for the TG2016SMN on the LaunchPad; the
/// X48M_P swing it gives is a bench check.
pub const CAP_ARRAY_DELTA: u8 = 0xE7;

pub fn ccfg(t: &Tcxo) -> Ccfg {
    let units = (t.start_up_s / TCXO_MAX_START_UNIT_S - 1e-9).ceil();
    Ccfg { xosc_freq: 0, tcxo_type: 1, tcxo_max_start: units as u8, cap_array_delta: CAP_ARRAY_DELTA }
}

/// One term of a device's frequency error, ± ppm.
#[derive(Clone, Debug)]
pub struct Term {
    pub name: &'static str,
    pub ppm: f64,
    /// Removed by a per-unit offset calibration.
    pub calibrated_out: bool,
}

pub fn terms(t: &Tcxo) -> Vec<Term> {
    let year = t.ageing_ppm.iter().find(|(y, _)| *y == 1.0).map(|a| a.1).expect("the datasheet gives the first year's ageing");
    vec![
        Term { name: "offset after reflow", ppm: t.after_reflow_ppm, calibrated_out: true },
        Term { name: "temperature, −40 to +85 °C", ppm: t.temperature_ppm, calibrated_out: false },
        Term { name: "load ± 10 %", ppm: t.load_ppm, calibrated_out: false },
        Term { name: "supply ± 5 %", ppm: t.supply_ppm, calibrated_out: false },
        Term { name: "ageing, first year", ppm: year, calibrated_out: true },
    ]
}

/// SWRA682 eq. 2 for one PHY and one TCXO, worst case (terms add).
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    /// Each device's allowed total error.
    pub allowed_ppm: f64,
    /// With each unit's static offset calibrated out: what stays.
    pub calibrated_ppm: f64,
    /// Without calibration, over the first year.
    pub uncalibrated_ppm: f64,
    /// Left for the calibration's own error and the ageing between calibrations.
    pub residual_ppm: f64,
}

pub fn budget(phy: &Phy, t: &Tcxo) -> Budget {
    let ts = terms(t);
    let calibrated: f64 = ts.iter().filter(|x| !x.calibrated_out).map(|x| x.ppm).sum();
    let uncalibrated: f64 = ts.iter().map(|x| x.ppm).sum();
    let allowed = phy.allowed_ppm();
    Budget { allowed_ppm: allowed, calibrated_ppm: calibrated, uncalibrated_ppm: uncalibrated, residual_ppm: allowed - calibrated }
}

/// Design checks for one PHY, TCXO and input: (id, what fails). The
/// uncalibrated budget failing is not a finding: it is the open item the
/// calibration answers.
pub fn findings_for(phy: &Phy, t: &Tcxo, input: &ClockInput) -> Vec<(String, String)> {
    let mut f = Vec::new();
    let mut need = |ok: bool, id: &str, text: String| {
        if !ok {
            f.push((format!("radio-{id}"), text));
        }
    };
    let b = budget(phy, t);
    need(
        b.calibrated_ppm < b.allowed_ppm,
        "budget",
        format!("{}: temperature, load and supply alone are ±{:.3} ppm, at or above the ±{:.3} ppm the {} allows (SWRA682 eq. 2)", t.part, b.calibrated_ppm, b.allowed_ppm, phy.name),
    );
    need(t.frequency_hz == input.frequency_hz, "frequency", format!("{} is not the CC1312R's {} MHz", t.part, input.frequency_hz / 1e6));
    need(t.output_vpp_min >= input.vpp_min, "swing", format!("{} gives {:.2} Vpp, under the CC1312R's {:.2} Vpp", t.part, t.output_vpp_min, input.vpp_min));
    need(t.current_max_a <= input.gpio_load_a, "dio", format!("{} draws {:.1} mA, more than the DIO's rated {:.0} mA", t.part, t.current_max_a * 1e3, input.gpio_load_a * 1e3));
    let c = ccfg(t);
    need(
        c.tcxo_max_start as f64 * TCXO_MAX_START_UNIT_S >= t.start_up_s - 1e-12,
        "start",
        format!("TCXO_MAX_START {:#04x} is shorter than the {:.1} ms {} needs to settle", c.tcxo_max_start, t.start_up_s * 1e3, t.part),
    );
    need(t.variants.iter().any(|v| dio_vdds_window_v(t, v).is_some()), "supply", format!("no {} variant can be fed from a CC1312R DIO", t.part));
    f
}

pub fn findings() -> Vec<(String, String)> {
    let mut f = findings_for(&PHY, &TCXO, &CC1312R_INPUT);
    let s = &PENDANT_TCXO_SUPPLY;
    let v = &TCXO.variants[s.variant];
    let (lo, hi) = pendant_tcxo_vcc_v(&TCXO, s);
    if lo < v.vcc_min_v - 1e-12 || hi > v.vcc_max_v + 1e-12 {
        f.push(("radio-pendant-supply".into(), format!("the pendant's {} gives the {} {:.3}-{:.3} V over the CC1312R's VDDS range, outside its {:.2}-{:.2} V", s.regulator, v.suffix, lo, hi, v.vcc_min_v, v.vcc_max_v)));
    }
    f
}

/// The pendant board's TCXO supply (the LaunchPads keep TI's MCGNNM from DIO30): the 1.8 V
/// ECGNNM fed from VDDS by a TI TLV75718P LDO whose EN is a CC1312R DIO, so the TCXO and the LDO
/// are off in standby. MCGNNM fed from a DIO needs VDDS ≥ 2.85 V ([`dio_vdds_window_v`]), above
/// the 2.6 V low-battery threshold the pendant runs down to; the regulated 1.8 V keeps ECGNNM in
/// its 1.7-1.9 V over the CC1312R's whole VDDS range, whatever the cell (still to choose).
#[derive(Clone, Copy, Debug)]
pub struct TcxoSupply {
    /// Index into the TCXO's variants.
    pub variant: usize,
    pub regulator: &'static str,
    pub datasheet: &'static str,
    pub vout_v: f64,
    /// Output accuracy, ±, over −40 to 125 °C (TLV757P §5.5: ±1.5 % for VOUT ≥ 1 V).
    pub vout_tol: f64,
    /// Dropout at 1 A, maximum over −40 to 125 °C (§5.5, 1.8 V ≤ VOUT < 2.5 V); it scales
    /// linearly with the load (§7.1.2: the PMOS pass transistor is a resistor in dropout).
    pub dropout_at_1a_v: f64,
    /// Start-up time, typical (§5.5; no maximum stated).
    pub start_up_s: f64,
}

pub const PENDANT_TCXO_SUPPLY: TcxoSupply = TcxoSupply {
    variant: 1,
    regulator: "TI TLV75718PDBVR (1.8 V, SOT-23-5)",
    datasheet: "ti-tlv757p",
    vout_v: 1.8,
    vout_tol: 0.015,
    dropout_at_1a_v: 0.8,
    start_up_s: 550e-6,
};

/// The CC1312R's VDDS operating range (SWRS210H §8.3 p.10).
pub const CC1312R_VDDS_V: (f64, f64) = (1.8, 3.8);

/// The TCXO's supply through the LDO over the CC1312R's VDDS range [P]: (lowest, highest). At
/// the bottom of the range the LDO may be in dropout, its output VDDS less the dropout at the
/// TCXO's maximum current.
pub fn pendant_tcxo_vcc_v(t: &Tcxo, s: &TcxoSupply) -> (f64, f64) {
    let (lo, hi) = (s.vout_v * (1.0 - s.vout_tol), s.vout_v * (1.0 + s.vout_tol));
    let in_dropout = CC1312R_VDDS_V.0 - s.dropout_at_1a_v * t.current_max_a;
    (lo.min(in_dropout), hi)
}

/// The pendant board's CCFG: TCXO_MAX_START covers the LDO's start-up (typical, a bench item)
/// and the TCXO's.
pub fn pendant_ccfg(t: &Tcxo, s: &TcxoSupply) -> Ccfg {
    ccfg(&Tcxo { start_up_s: t.start_up_s + s.start_up_s, ..*t })
}

/// The OPEN list's computed numbers (docs::open_items fills `{ECALL_*}`).
pub fn open_placeholders() -> Vec<(&'static str, String)> {
    let b = budget(&PHY, &TCXO);
    let m = dio_vdds_window_v(&TCXO, &TCXO.variants[0]).expect("MCGNNM can be fed from a DIO");
    vec![
        ("{ECALL_SBW_KHZ}", format!("{:.1}", PHY.signal_bw_hz() / 1e3)),
        ("{ECALL_ALLOWED_PPM}", format!("{:.3}", b.allowed_ppm)),
        ("{ECALL_CAL_PPM}", format!("{:.1}", b.calibrated_ppm)),
        ("{ECALL_UNCAL_PPM}", format!("{:.1}", b.uncalibrated_ppm)),
        ("{ECALL_RESIDUAL_PPM}", format!("{:.3}", b.residual_ppm)),
        // A floor, so rounded up to the next 10 mV.
        ("{ECALL_VDDS_MIN_V}", format!("{:.2}", (m.0 * 100.0 - 1e-9).ceil() / 100.0)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phy_allows_0_777_ppm_per_device() {
        assert_eq!(PHY.signal_bw_hz(), 14_400.0);
        assert!((PHY.allowed_ppm() - 0.7766).abs() < 1e-4, "{}", PHY.allowed_ppm());
    }

    #[test]
    fn the_tg2016smn_fits_only_once_calibrated() {
        let b = budget(&PHY, &TCXO);
        assert!((b.calibrated_ppm - 0.7).abs() < 1e-9);
        assert!((b.uncalibrated_ppm - 3.7).abs() < 1e-9);
        assert!(b.calibrated_ppm < b.allowed_ppm && b.uncalibrated_ppm > b.allowed_ppm);
        assert!((b.residual_ppm - 0.0766).abs() < 1e-4, "{}", b.residual_ppm);
        assert!(findings().is_empty(), "{:?}", findings());
    }

    #[test]
    fn a_crystal_is_caught() {
        // A ±10 ppm crystal, the case DEVICES started from (8.7 kHz at 869 MHz).
        let xtal = Tcxo { part: "10 ppm crystal", temperature_ppm: 10.0, ..TCXO };
        let f = findings_for(&PHY, &xtal, &CC1312R_INPUT);
        assert!(f.iter().any(|(id, _)| id == "radio-budget"), "{f:?}");
    }

    #[test]
    fn the_ccfg_is_tis_launchpad_example() {
        // SWRA640H §7.3: clipped sine, max start-up 0x14, cap-array delta 0xE7.
        assert_eq!(ccfg(&TCXO), Ccfg { xosc_freq: 0, tcxo_type: 1, tcxo_max_start: 0x14, cap_array_delta: 0xE7 });
        let slow = Tcxo { start_up_s: 2.05e-3, ..TCXO };
        assert_eq!(ccfg(&slow).tcxo_max_start, 21);
    }

    #[test]
    fn a_dio_feeds_mcgnnm_from_2_85_v_and_ecgnnm_needs_a_rail() {
        let (lo, hi) = dio_vdds_window_v(&TCXO, &TCXO.variants[0]).unwrap();
        assert!((lo - 2.845).abs() < 1e-3 && hi == 3.465, "{lo} {hi}");
        // ECGNNM: a 15 mV window, so a 1.8 V rail rather than a DIO at VDDS.
        let (lo, hi) = dio_vdds_window_v(&TCXO, &TCXO.variants[1]).unwrap();
        assert!(hi - lo < 0.02, "{lo} {hi}");
    }

    /// The pendant board feeds ECGNNM through a TLV75718P: inside 1.7-1.9 V down to the CC1312R's
    /// 1.8 V VDDS (in dropout there), and its CCFG waits for the LDO and the TCXO.
    #[test]
    fn the_pendant_feeds_ecgnnm_from_a_1_8_v_ldo() {
        let s = &PENDANT_TCXO_SUPPLY;
        assert_eq!(TCXO.variants[s.variant].suffix, "ECGNNM");
        let (lo, hi) = pendant_tcxo_vcc_v(&TCXO, s);
        assert!((lo - 1.773).abs() < 1e-9 && (hi - 1.827).abs() < 1e-9, "{lo} {hi}");
        assert!(lo >= TCXO.variants[s.variant].vcc_min_v && hi <= TCXO.variants[s.variant].vcc_max_v);
        assert_eq!(pendant_ccfg(&TCXO, s).tcxo_max_start, 26);
        assert!(crate::datasheets::find(s.datasheet).is_some());
        // A 5 % regulator would not fit: the check catches it.
        let loose = TcxoSupply { vout_tol: 0.06, ..*s };
        let (lo, hi) = pendant_tcxo_vcc_v(&TCXO, &loose);
        assert!(lo < 1.7 || hi > 1.9);
    }

    #[test]
    fn the_open_items_quote_the_computed_budget() {
        let open: String = crate::docs::open_items(&crate::design::RobotDesign::DEFAULT).into_iter().map(|o| o.1).collect();
        assert!(!open.contains("{ECALL_"), "an unfilled placeholder");
        for want in ["14.4 kHz", "±0.777 ppm", "±0.7 ppm", "±3.7 ppm", "±0.077 ppm", "VDDS ≥ 2.85 V"] {
            assert!(open.contains(want), "the open items do not say {want}");
        }
    }

    #[test]
    fn every_cited_document_is_indexed() {
        for id in [TCXO.datasheet, "ti-cc1312r", "ti-swra682", "ti-swra640", "ti-swcu185", "ti-launchxl-cc1312r1"] {
            assert!(crate::datasheets::find(id).is_some(), "{id} is not in the datasheet index");
        }
    }
}
