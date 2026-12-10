//! The pendant radio: TI CC1312R (SWRS210H, Nov 2020) in the EU social-alarm
//! band, ETSI EN 300 220-3-1 V2.1.1 (2016-12).
//!
//! Band [S] (EN 300 220-3-1, Table 1 and Table 3):
//! - 869.200-869.250 MHz, 10 mW e.r.p., occupied channel width at most 25 kHz;
//! - duty cycle at most 0.1 % over one hour.
//!
//! Radio [DS] (CC1312R datasheet):
//! - PHY "Narrowband, 9.6 kbps, ±2.4 kHz deviation, 2-GFSK, 17.1 kHz RX
//!   bandwidth", sensitivity -118 dBm at BER 1e-2, 868 MHz (section 8.10).
//!   Its bit rate, deviation, receive filter and carrier are read from
//!   `vigil_hw::radio::PHY`, their one home; the constants below are that PHY.
//!   Carson bandwidth 2·(2.4 + 4.8) = 14.4 kHz < 25 kHz [P].
//! - Frequency [S/DS]: the receive filter holds a pendant only while
//!   SBW + 2·|Δf| ≤ RX BW (TI SWRA682 eq. 2 for one pair), |Δf| ≤ 1.35 kHz
//!   between the two carriers (`inside_filter`); EN 300 220-3-1 §4.2.6.2 limits
//!   each transmitter's frequency error to ±10 % of the 25 kHz channel, ±2.5 kHz.
//! - TX currents at 868 MHz (section 8.6): 8.0 mA at 0 dBm, 14.3 mA at +10 dBm,
//!   24.9 mA at +14 dBm (boost); RX 5.8 mA.
//! - Standby 0.85 µA (RTC on, RAM retained); standby → active 160 µs.
//!
//! Bit errors [P]: non-coherent binary FSK in AWGN, BER = ½·exp(-Eb/N0 / 2).
//! The datasheet sensitivity fixes the receiver's effective noise level: BER
//! 1e-2 needs Eb/N0 = 2·ln(50) = 7.82 (8.93 dB), reached at -118 dBm, so
//! N0·Rb (noise plus implementation loss, referred to the input) = -118 dBm -
//! 8.93 dB. This calibrates the model to the part rather than to theory.

use serde::{Deserialize, Serialize};
use vigil_hw::radio::PHY;

pub const BAND_LOW_HZ: f64 = 869.200e6;
pub const BAND_HIGH_HZ: f64 = 869.250e6;
/// The carrier: vigil_hw::radio::PHY's, the centre of the band.
pub const CENTRE_HZ: f64 = PHY.carrier_hz;
/// EN 300 220-3-1 Table 1: 10 mW e.r.p. = +10 dBm e.r.p. = +12.15 dBm e.i.r.p.
pub const MAX_ERP_DBM: f64 = 10.0;
pub const DIPOLE_GAIN_DBI: f64 = 2.15;
/// EN 300 220-3-1 Table 3: 0.1 % over 1 hour.
pub const MAX_DUTY_CYCLE: f64 = 0.001;
pub const DUTY_WINDOW_S: f64 = 3600.0;
/// EN 300 220-3-1 Table 1: the channel (operating channel width) is at most 25 kHz.
pub const CHANNEL_WIDTH_HZ: f64 = 25e3;
/// EN 300 220-3-1 §4.2.6.2: a transmitter's frequency error is at most ±10 % of the
/// operating channel width, ±2.5 kHz (±2.88 ppm at 869.225 MHz), under normal and
/// extreme conditions [S].
pub const MAX_FREQUENCY_ERROR_HZ: f64 = 0.1 * CHANNEL_WIDTH_HZ;

/// CC1312R narrowband PHY: vigil_hw::radio::PHY.
pub const BIT_RATE: f64 = PHY.bit_rate_hz;
pub const DEVIATION_HZ: f64 = PHY.deviation_hz;
/// The receiver's channel filter (the PHY's "17.1 kHz RX bandwidth").
pub const RX_BW_HZ: f64 = PHY.rx_bw_hz;
pub const SENSITIVITY_DBM: f64 = -118.0;
pub const SENSITIVITY_BER: f64 = 1e-2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TxPower {
    Dbm0,
    Dbm10,
    Dbm14,
}

impl TxPower {
    pub fn dbm(self) -> f64 {
        match self {
            TxPower::Dbm0 => 0.0,
            TxPower::Dbm10 => 10.0,
            TxPower::Dbm14 => 14.0,
        }
    }
    /// Supply current while transmitting, mA (datasheet section 8.6, 868 MHz).
    pub fn current_ma(self) -> f64 {
        match self {
            TxPower::Dbm0 => 8.0,
            TxPower::Dbm10 => 14.3,
            TxPower::Dbm14 => 24.9,
        }
    }
}

pub const RX_CURRENT_MA: f64 = 5.8;
pub const STANDBY_CURRENT_UA: f64 = 0.85;
pub const WAKE_S: f64 = 160e-6;

/// The highest TX setting whose e.r.p. stays within 10 mW for an antenna of
/// peak gain `antenna_gain_dbi`.
pub fn max_compliant_power(antenna_gain_dbi: f64) -> Option<TxPower> {
    [TxPower::Dbm14, TxPower::Dbm10, TxPower::Dbm0]
        .into_iter()
        .find(|p| p.dbm() + antenna_gain_dbi - DIPOLE_GAIN_DBI <= MAX_ERP_DBM + 1e-9)
}

/// Carson's rule occupied bandwidth of 2-GFSK, Hz (SWRA682 eq. 1, vigil_hw::radio::Phy::signal_bw_hz).
pub fn carson_bandwidth_hz() -> f64 {
    PHY.signal_bw_hz()
}

/// The largest carrier difference between a pendant and its receiver that a receive
/// filter of `rx_bw_hz` holds: SWRA682 eq. 2 for one pair, SBW + 2·|Δf| ≤ RX BW.
pub fn offset_limit_for_hz(rx_bw_hz: f64) -> f64 {
    (rx_bw_hz - PHY.signal_bw_hz()) / 2.0
}

/// `offset_limit_for_hz` of the PHY's own 17.1 kHz filter: 1.35 kHz.
pub fn offset_limit_hz() -> f64 {
    offset_limit_for_hz(PHY.rx_bw_hz)
}

/// The signal of a transmitter `offset_hz` off the receiver's carrier lies inside a
/// receive filter of `rx_bw_hz`; outside, nothing is decoded at any power.
pub fn inside_filter_of(offset_hz: f64, rx_bw_hz: f64) -> bool {
    PHY.signal_bw_hz() + 2.0 * offset_hz.abs() <= rx_bw_hz
}

/// `inside_filter_of` the PHY's own filter.
pub fn inside_filter(offset_hz: f64) -> bool {
    inside_filter_of(offset_hz, PHY.rx_bw_hz)
}

/// Hz of carrier per ppm of reference error at the carrier.
pub fn hz_per_ppm() -> f64 {
    PHY.carrier_hz * 1e-6
}

fn eb_n0_for_ber(ber: f64) -> f64 {
    // BER = 0.5 exp(-x/2) → x = 2 ln(0.5 / BER)
    2.0 * (0.5 / ber).ln()
}

/// Input-referred N0·Rb of the CC1312R in this PHY, dBm (see module doc).
pub fn noise_dbm() -> f64 {
    SENSITIVITY_DBM - 10.0 * eb_n0_for_ber(SENSITIVITY_BER).log10()
}

pub fn ber(rx_dbm: f64) -> f64 {
    let ebn0 = 10f64.powf((rx_dbm - noise_dbm()) / 10.0);
    (0.5 * (-ebn0 / 2.0).exp()).min(0.5)
}

/// Probability that a frame of `bits` (after the sync word) arrives with no bit
/// error, so its CRC and MIC verify. Independent bit errors (AWGN).
pub fn frame_success(rx_dbm: f64, bits: usize) -> f64 {
    (1.0 - ber(rx_dbm)).powi(bits as i32)
}

/// Air time of a frame of `bytes` on the air (preamble, sync, header, payload, CRC), seconds.
pub fn airtime_s(bytes: usize) -> f64 {
    (bytes * 8) as f64 / BIT_RATE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibration_reproduces_the_datasheet_sensitivity() {
        assert!((ber(SENSITIVITY_DBM) - 1e-2).abs() < 1e-9);
        assert!(ber(SENSITIVITY_DBM + 3.0) < 1e-3, "3 dB more power gives a much lower BER");
        assert!((noise_dbm() - (-126.93)).abs() < 0.01);
    }

    #[test]
    fn modulation_fits_the_social_alarm_channel() {
        assert!(carson_bandwidth_hz() <= 25e3);
        assert!(BAND_HIGH_HZ - BAND_LOW_HZ >= 25e3);
    }

    #[test]
    fn the_phy_is_vigil_hws_and_its_carrier_and_carson_bandwidth_lie_in_the_band() {
        // One PHY: what this crate runs on is vigil_hw::radio::PHY, field for field.
        assert_eq!((BIT_RATE, DEVIATION_HZ, RX_BW_HZ, CENTRE_HZ), (PHY.bit_rate_hz, PHY.deviation_hz, PHY.rx_bw_hz, PHY.carrier_hz));
        assert_eq!(carson_bandwidth_hz(), PHY.signal_bw_hz());
        assert_eq!(carson_bandwidth_hz(), 14_400.0);
        // The carrier ± the Carson bandwidth (wider than the occupied ± SBW/2) is inside
        // 869.200-869.250 MHz, and so is the occupied band at ETSI's ±2.5 kHz frequency error.
        let sbw = PHY.signal_bw_hz();
        assert!(PHY.carrier_hz - sbw >= BAND_LOW_HZ && PHY.carrier_hz + sbw <= BAND_HIGH_HZ);
        assert!(PHY.carrier_hz - sbw / 2.0 - MAX_FREQUENCY_ERROR_HZ >= BAND_LOW_HZ);
        assert!(PHY.carrier_hz + sbw / 2.0 + MAX_FREQUENCY_ERROR_HZ <= BAND_HIGH_HZ);
        assert!((MAX_FREQUENCY_ERROR_HZ / hz_per_ppm() - 2.876).abs() < 1e-3);
    }

    #[test]
    fn the_receive_filter_holds_1_35_khz_between_the_two_carriers() {
        assert!((offset_limit_hz() - 1_350.0).abs() < 1e-9);
        assert!(inside_filter(1_350.0) && inside_filter(-1_350.0) && !inside_filter(1_350.1));
        // vigil_hw's budget is the same equation per device: 2 × ±0.7766 ppm between the two.
        assert!((offset_limit_hz() / hz_per_ppm() - 2.0 * PHY.allowed_ppm()).abs() < 1e-12);
        // A pendant 2 ppm off (1.74 kHz) is outside it.
        assert!(!inside_filter(2.0 * hz_per_ppm()));
    }

    #[test]
    fn erp_limit_picks_the_power_setting() {
        // A half-wave dipole (2.15 dBi) may only use +10 dBm; a lossy body-worn antenna may use +14 dBm.
        assert_eq!(max_compliant_power(2.15), Some(TxPower::Dbm10));
        assert_eq!(max_compliant_power(-5.0), Some(TxPower::Dbm14));
    }
}
