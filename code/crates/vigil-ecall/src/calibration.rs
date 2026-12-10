//! Per-unit carrier calibration of the pendant and the receiver (ledger N-08).
//!
//! Both CC1312Rs run TI's narrowband PHY from an Epson TG2016SMN 48 MHz TCXO
//! (vigil_hw::radio::TCXO, Epson spec ver. 2.0). Its offset after reflow (±1.5 ppm)
//! and its ageing (±1.5 ppm in year 1, ±5 ppm at 10 years) do not fit the ±0.777 ppm
//! per unit that TI SWRA682 eq. 2 leaves in the 17.1 kHz receive filter, and a TCXO
//! has no cap-array trim (TI SWRA640H §7.2: the internal load capacitors are reduced
//! to the TCXO's load, not used to pull it). So each unit's error is removed in the
//! synthesiser's frequency word:
//!
//! - **The word.** CMD_FS (0x0803, SWCU185G §25.3.3.1.5 Table 25-25) tunes to
//!   frequency + fractFreq / 65536 MHz, 15.26 Hz (0.0176 ppm) per step; CMD_MODIFY_FS
//!   (0x0013, §25.3.3.2.19) changes it without recalibrating the synthesiser. A unit's
//!   correction is a signed number of those steps added to the PHY's nominal word
//!   (869 MHz + 0x399A, TI's generated setting for 869.225 MHz), on TX and RX alike.
//! - **The readout.** After a packet, the demodulator's frequency-offset estimate
//!   DEMMAFC0[7:0] (signed) / 64 × fdev, read with CMD_READ_RFREG (0x0601): 37.5 Hz
//!   per LSB (0.043 ppm) at the PHY's 2.4 kHz deviation, about ±4.8 kHz of range
//!   (SimpleLink CC13xx/CC26xx SDK 8.33.00.16, Proprietary RF User's Guide,
//!   "Migrating from CC1101" §14.1). Its address is not settled: the guide's text
//!   gives 0x4004_51C0 for this family, its code reads 0x5154 (the CC13x0 address);
//!   see `DEMMAFC0_RFREG`. **To be checked on a radio.**
//!
//! Who corrects what:
//!
//! 1. **Factory** (`FACTORY_*`): each unit, pendant and receiver, transmits a carrier
//!    after reflow, at +25 °C, and a counter referenced to a disciplined 10 MHz
//!    measures it; the correction is written with the unit's record [D].
//! 2. **Dock** (`DockCalibration`): when a pendant is paired, the receiver modem
//!    listens with a wide filter (49 kHz, SWCU185G Table 25-183 setting 78) so it hears
//!    a pendant that is outside the 17.1 kHz one, averages DEMMAFC0 over
//!    `DOCK_FRAMES` frames, and the dock writes the correction with the key.
//! 3. **Over the air** (`OffsetTracker`): the receiver estimates each pendant's
//!    offset from every frame it hears, smooths it, and once it passes
//!    `TRACK_THRESHOLD_HZ` sends a correction in the acknowledgement (frame.rs,
//!    authenticated). The pendant applies it, clamped (`apply_correction`), and keeps
//!    it in flash like its counter. Ageing between corrections is removed this way.
//! 4. **The receiver's own reference** (`Discipline`): the modem stamps every packet
//!    with its own millisecond clock, which runs from the same TCXO; against the RCU's
//!    NTP-disciplined monotonic clock over hours that gives the TCXO's error
//!    (1 ms over 24 h is 0.012 ppm), and the Pi sets the modem's correction
//!    (`RadioSetting`). The pendants follow the receiver through 3.
//!
//! Nothing here has run on a radio. The register address, the sign of DEMMAFC0, its
//! noise, the wide-filter setting and the modem clock's source are bench items
//! (docs/devices/ECALL.md, "Bench checks (first boards)").

use crate::radio::hz_per_ppm;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use vigil_hw::radio::PHY;

// ---------------------------------------------------------------- the frequency word

/// One fractFreq step: 1/65536 MHz (SWCU185G Table 25-25, "frequency + fractFreq / 65536").
pub const FRACT_STEP_HZ: f64 = 1e6 / 65536.0;
/// CMD_FS, radio operation (SWCU185G §25.3.3.1.5).
pub const CMD_FS: u16 = 0x0803;
/// CMD_MODIFY_FS, immediate: a new word without recalibration (SWCU185G §25.3.3.2.19).
pub const CMD_MODIFY_FS: u16 = 0x0013;
/// CMD_READ_RFREG, immediate: read an RF core register (driverlib rf_common_cmd.h).
pub const CMD_READ_RFREG: u16 = 0x0601;

/// The PHY's carrier in fractFreq steps: 869 · 65536 + 0x399A = 56 965 530, the word
/// TI's SysConfig generates for 869.225 MHz (frequency 0x0365, fractFreq 0x399A).
pub fn nominal_steps() -> i64 {
    (PHY.carrier_hz / FRACT_STEP_HZ).round() as i64
}

/// Steps per ppm of reference error at the carrier: 56.97.
pub fn steps_per_ppm() -> f64 {
    nominal_steps() as f64 * 1e-6
}

/// CMD_FS's (frequency, fractFreq) for a total word in steps.
pub fn synth_word(total_steps: i64) -> (u16, u16) {
    ((total_steps >> 16) as u16, (total_steps & 0xFFFF) as u16)
}

/// CMD_FS's (frequency, fractFreq) for a unit corrected by `correction_steps`.
pub fn carrier_word(correction_steps: i32) -> (u16, u16) {
    synth_word(nominal_steps() + correction_steps as i64)
}

/// A correction in ppm of the carrier.
pub fn correction_ppm(steps: i32) -> f64 {
    steps as f64 / steps_per_ppm()
}

/// The correction (steps, rounded) that removes `error_ppm` of reference error.
pub fn correction_for_ppm(error_ppm: f64) -> i32 {
    (-error_ppm * steps_per_ppm()).round() as i32
}

/// The carrier a unit synthesises, Hz: its word through its reference's fractional
/// error (the synthesiser multiplies the TCXO, so the word's error scales with it).
pub fn carrier_hz(correction_steps: i32, reference_error_ppm: f64) -> f64 {
    (nominal_steps() + correction_steps as i64) as f64 * FRACT_STEP_HZ * (1.0 + reference_error_ppm * 1e-6)
}

// ---------------------------------------------------------------- DEMMAFC0

/// One DEMMAFC0 LSB: fdev / 64 = 37.5 Hz (SDK 8.33.00.16 Prop RF UG §14.1).
pub const DEMMAFC0_LSB_HZ: f64 = PHY.deviation_hz / 64.0;
/// CMD_READ_RFREG's `address` (an offset into the RF core register bank 0x4004_0000)
/// for DEMMAFC0. **Unverified: to be checked on a radio.** The guide's text for
/// CC13xx/CC26xx gives 0x4004_51C0; its code snippet reads 0x5154, the CC13x0 address
/// (`DEMMAFC0_RFREG_CC13X0`). This build reads 0x51C0.
pub const DEMMAFC0_RFREG: u16 = 0x51C0;
pub const DEMMAFC0_RFREG_CC13X0: u16 = 0x5154;
/// The estimate's sign: +1 if a positive reading means the received carrier is above
/// the receiver's [D]. TI does not say; unverified, a bench item (a pendant set
/// +1 kHz off by its word must read about +27 LSB).
pub const DEMMAFC0_SIGN: f64 = 1.0;
/// The estimate's noise per packet, in LSB, one standard deviation [D]: TI publishes
/// none for this PHY, so one LSB is assumed; a bench item (the spread of readings
/// from a fixed pendant).
pub const DEMMAFC0_NOISE_LSB: f64 = 1.0;

/// A reading in Hz of carrier offset (the transmitter minus this receiver).
pub fn demmafc0_hz(raw: i8) -> f64 {
    DEMMAFC0_SIGN * raw as f64 * DEMMAFC0_LSB_HZ
}

/// At the end of its range the register says only "at least this far".
pub fn demmafc0_saturated(raw: i8) -> bool {
    raw == i8::MIN || raw == i8::MAX
}

/// What the register reads for a carrier `offset_hz` above this receiver's, with
/// `noise_lsb` of estimate noise already drawn: rounded to the LSB and clamped to
/// its 8 signed bits.
pub fn demmafc0_reading(offset_hz: f64, noise_lsb: f64) -> i8 {
    (DEMMAFC0_SIGN * offset_hz / DEMMAFC0_LSB_HZ + noise_lsb).round().clamp(i8::MIN as f64, i8::MAX as f64) as i8
}

// ---------------------------------------------------------------- the pendant's bounds

/// The most one acknowledgement may move a pendant's carrier, steps: ±32, ±488 Hz,
/// ±0.56 ppm [D]. A pendant the receiver hears is at most 1.35 kHz off, so two or
/// three corrections bring it in; a correction that passed the MIC by chance
/// (2^-32) moves it at most this far.
pub const MAX_STEP_PER_ACK: i32 = 32;
/// The most a pendant's total correction may be, steps: ±456, ±8.0 ppm [D]: the
/// TG2016SMN's reflow offset (±1.5) and 10-year ageing (±5) are ±6.5 ppm, with
/// margin for the receiver's own error, which the pendant follows.
pub const MAX_TOTAL_STEPS: i32 = 456;

/// A pendant's new total correction after an acknowledgement's `step`: the step
/// clamped to ±`MAX_STEP_PER_ACK`, the total to ±`MAX_TOTAL_STEPS`.
pub fn apply_correction(total: i32, step: i16) -> i32 {
    (total + (step as i32).clamp(-MAX_STEP_PER_ACK, MAX_STEP_PER_ACK)).clamp(-MAX_TOTAL_STEPS, MAX_TOTAL_STEPS)
}

// ---------------------------------------------------------------- factory

/// The factory measurement's accuracy, ± ppm [D]: a counter referenced to a
/// disciplined 10 MHz (±0.01 ppm) reading the unit's carrier at +25 ± 2 °C
/// (the TCXO's ±0.5 ppm over −40…+85 °C is far flatter over 4 °C), one reading.
pub const FACTORY_ACCURACY_PPM: f64 = 0.05;

// ---------------------------------------------------------------- over the air

/// The receiver's smoothing of each pendant's readings [D]: a running mean over the
/// first 8 frames, then an EWMA of weight 1/8 (time constant 8 frames, 80 min of
/// check-ins), so one noisy reading moves it 1/8 of its error.
pub const TRACK_ALPHA: f64 = 1.0 / 8.0;
/// Frames in an estimate before it may lead to a correction [D].
pub const TRACK_MIN_FRAMES: u32 = 8;
/// A correction is sent once the smoothed offset passes this, Hz [D]: 1.33 LSB.
/// What a corrected pair keeps (this, plus the estimate's noise and the half-step
/// rounding) is under 110 Hz, which leaves the TCXO's temperature, load and supply
/// terms (±0.7 ppm each unit, 1217 Hz between two) inside the 1350 Hz filter.
pub const TRACK_THRESHOLD_HZ: f64 = 50.0;
/// The least time between two corrections to one pendant, s [D]: 6 h. Ageing is
/// slow (year 1: 3.6 Hz a day), so this costs nothing, keeps the loop from chasing
/// the temperature, and bounds the pendant's flash writes to 4 a day.
pub const TRACK_HOLDOFF_S: f64 = 6.0 * 3600.0;

/// The receiver's estimate of one pendant's carrier offset, and the correction
/// it has decided, carried by every acknowledgement of that frame.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OffsetTracker {
    estimate_hz: f64,
    frames: u32,
    /// (counter, steps, t): the correction sent in the ack of `counter`. Every ack of
    /// that counter (a retry's) carries it; the pendant takes it once.
    sent: Option<(u32, i16, f64)>,
    pub corrections: u32,
}

impl OffsetTracker {
    /// The smoothed offset (pendant minus receiver), Hz, and how many frames made it.
    pub fn estimate(&self) -> Option<(f64, u32)> {
        (self.frames > 0).then_some((self.estimate_hz, self.frames))
    }

    /// The receiver's own carrier moved by `hz`: every pendant now reads `hz` lower.
    pub fn shift(&mut self, hz: f64) {
        if self.frames > 0 {
            self.estimate_hz -= hz;
        }
    }

    /// A frame with `counter` was accepted at `t`; `fresh` unless it repeats the last
    /// counter (a retry); `demmafc0` the modem's reading, if it gave one. Returns the
    /// correction to put in this frame's acknowledgement (0 for none).
    pub fn observe(&mut self, counter: u32, fresh: bool, demmafc0: Option<i8>, t: f64) -> i16 {
        if let Some((c, steps, _)) = self.sent {
            if c == counter {
                return steps;
            }
        }
        let Some(raw) = demmafc0 else { return 0 };
        if !fresh || demmafc0_saturated(raw) {
            return 0;
        }
        self.frames += 1;
        let w = (1.0 / self.frames as f64).max(TRACK_ALPHA);
        self.estimate_hz += w * (demmafc0_hz(raw) - self.estimate_hz);
        let held = self.sent.is_some_and(|(_, _, t0)| t - t0 < TRACK_HOLDOFF_S);
        if self.frames < TRACK_MIN_FRAMES || held || self.estimate_hz.abs() <= TRACK_THRESHOLD_HZ {
            return 0;
        }
        let steps = ((-self.estimate_hz / FRACT_STEP_HZ).round() as i32).clamp(-MAX_STEP_PER_ACK, MAX_STEP_PER_ACK) as i16;
        if steps == 0 {
            return 0;
        }
        // Whether the pendant takes it shows in the next frames: start a fresh estimate.
        self.sent = Some((counter, steps, t));
        self.corrections += 1;
        self.estimate_hz = 0.0;
        self.frames = 0;
        steps
    }
}

// ---------------------------------------------------------------- the modem's radio

/// The receive filter for pairing at the dock: SWCU185G Table 25-183, setting 78
/// ("enhanced"), 49.0 kHz at 868 MHz [D: the table's 868 MHz column at 869 MHz]. It
/// holds a pendant up to (49.0 − 14.4) / 2 = 17.3 kHz off; DEMMAFC0 reads ±4.8 kHz of
/// that, so a pendant beyond it is corrected in rounds (`DockResult::saturated`).
/// Unverified: the PHY's own setting is TI's generated rxBw (0x73); a bench item.
pub const PAIRING_RX_BW_SETTING: u8 = 78;
pub const PAIRING_RX_BW_HZ: f64 = 49_000.0;

/// What the Pi asks the modem's radio to be: its carrier correction and its
/// receive filter (0: the PHY's own; else a Table 25-183 setting).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RadioSetting {
    pub correction_steps: i16,
    pub rx_bw: u8,
}

// ---------------------------------------------------------------- the dock

/// Frames averaged at the dock [D]: 16 frames, the reading's noise down to ¼ LSB.
pub const DOCK_FRAMES: usize = 16;

/// One pairing's measurement at the dock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DockCalibration {
    pub pendant: u32,
    /// The pendant's correction while it was measured (what the dock wrote last).
    pub applied_steps: i32,
    readings: Vec<i8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DockResult {
    pub pendant: u32,
    /// The total correction to write into the pendant with its key.
    pub correction_steps: i32,
    pub frames: usize,
    /// The measured offset before it, Hz.
    pub offset_hz: f64,
    /// A reading was at the end of the register's range: write this correction
    /// and measure again (the pendant was more than 4.8 kHz off).
    pub saturated: bool,
}

impl DockCalibration {
    pub fn new(pendant: u32, applied_steps: i32) -> DockCalibration {
        DockCalibration { pendant, applied_steps, readings: Vec::new() }
    }

    pub fn observe(&mut self, demmafc0: i8) {
        self.readings.push(demmafc0);
    }

    pub fn frames(&self) -> usize {
        self.readings.len()
    }

    /// The correction, once `DOCK_FRAMES` frames are in (None before).
    pub fn result(&self) -> Option<DockResult> {
        if self.readings.len() < DOCK_FRAMES {
            return None;
        }
        let saturated = self.readings.iter().any(|&r| demmafc0_saturated(r));
        let offset_hz = self.readings.iter().map(|&r| demmafc0_hz(r)).sum::<f64>() / self.readings.len() as f64;
        let steps = self.applied_steps + (-offset_hz / FRACT_STEP_HZ).round() as i32;
        Some(DockResult {
            pendant: self.pendant,
            correction_steps: steps.clamp(-MAX_TOTAL_STEPS, MAX_TOTAL_STEPS),
            frames: self.readings.len(),
            offset_hz,
            saturated,
        })
    }
}

// ---------------------------------------------------------------- the receiver's reference

/// The RCU's monotonic clock against true time [D]: NTP-disciplined, frequency error
/// within ±0.02 ppm averaged over a day, its time wandering within ±2 ms over periods
/// of 4 days or more. Not measured on the RCU; NTP to a LAN or ISP server.
pub const PI_CLOCK_FREQUENCY_PPM: f64 = 0.02;
pub const PI_CLOCK_WANDER_S: f64 = 0.002;
pub const PI_CLOCK_WANDER_PERIOD_S: f64 = 4.0 * 86400.0;
/// The fit's window and the least span before it is used, s [D].
pub const DISCIPLINE_WINDOW_S: f64 = 24.0 * 3600.0;
pub const DISCIPLINE_MIN_SPAN_S: f64 = 6.0 * 3600.0;
/// The receiver retunes when its estimate is this many steps from what it runs on,
/// at most this many steps at a time, and at most this often [D]: 2 steps (30.5 Hz)
/// per 6 h, slow enough that every pendant's tracking follows it inside the filter.
pub const RETUNE_MIN_STEPS: i32 = 2;
pub const RETUNE_MAX_STEP: i32 = 2;
pub const RETUNE_HOLDOFF_S: f64 = 6.0 * 3600.0;
/// What the discipline leaves of the receiver's own error, ± ppm [D]: the Pi clock's
/// frequency error (0.02), its wander's slope over the fit (2π · 2 ms / 4 days, 0.036),
/// the retune dead band (1 step, 0.018) and rounding (half a step, 0.009); the modem's
/// 1 ms stamps average out over a day of packets. The discipline's test holds it.
pub const DISCIPLINE_RESIDUAL_PPM: f64 = 0.085;
/// A fit outside this is refused as a fault (a jumped clock, a modem without TCXO), ppm.
pub const DISCIPLINE_PLAUSIBLE_PPM: f64 = 8.0;

/// The receiver's own TCXO error from the modem's packet stamps against the RCU's clock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Discipline {
    /// (RCU time, modem time) pairs, s, the modem's stamps unwrapped.
    samples: VecDeque<(f64, f64)>,
    last_rx_ms: Option<(u32, f64, f64)>,
    /// The correction the modem runs on, steps.
    pub applied_steps: i32,
    reference_ok: bool,
    last_retune_t: Option<f64>,
    pub restarts: u32,
}

impl Discipline {
    /// A receiver whose modem runs on `applied_steps` (its factory record, or what was kept).
    pub fn new(applied_steps: i32) -> Discipline {
        Discipline { samples: VecDeque::new(), last_rx_ms: None, applied_steps, reference_ok: false, last_retune_t: None, restarts: 0 }
    }

    /// The RCU's clock is (or is no longer) NTP-synchronised. Losing it holds the last
    /// correction (holdover) and drops the window: samples across the gap would put the
    /// free-running RCU clock into the receiver. Regaining it starts a fresh window.
    pub fn set_reference(&mut self, synchronised: bool) {
        if synchronised != self.reference_ok {
            self.reference_ok = synchronised;
            self.restart();
        }
    }

    pub fn synchronised(&self) -> bool {
        self.reference_ok
    }

    fn restart(&mut self) {
        self.samples.clear();
        self.last_rx_ms = None;
        self.restarts += 1;
    }

    /// The modem reset (its clock restarted from 0).
    pub fn modem_reset(&mut self) {
        self.restart();
    }

    /// A packet the modem stamped `rx_ms` (its clock at the packet's end) reached the RCU at `t`.
    pub fn observe(&mut self, rx_ms: u32, t: f64) {
        if !self.reference_ok {
            return;
        }
        let modem_s = match self.last_rx_ms {
            None => rx_ms as f64 / 1000.0,
            Some((prev, prev_modem_s, prev_t)) => {
                // Unwrap the 32-bit ms clock with the RCU's elapsed time; a step that disagrees
                // with it by more than a second (plus 100 ppm) is a modem reset not announced.
                let dt = t - prev_t;
                let d = rx_ms.wrapping_sub(prev) as f64 / 1000.0;
                let wraps = ((dt - d) / 4_294_967.296).round();
                let step = d + wraps * 4_294_967.296;
                if (step - dt).abs() > 1.0 + 1e-4 * dt.abs() {
                    self.restart();
                    rx_ms as f64 / 1000.0
                } else {
                    prev_modem_s + step
                }
            }
        };
        self.last_rx_ms = Some((rx_ms, modem_s, t));
        self.samples.push_back((t, modem_s));
        while self.samples.front().is_some_and(|&(t0, _)| t - t0 > DISCIPLINE_WINDOW_S) {
            self.samples.pop_front();
        }
    }

    /// The modem clock's rate error (its TCXO's error, the RCU clock's included), ppm:
    /// the least-squares slope of (modem − RCU) time against RCU time, once the window
    /// spans `DISCIPLINE_MIN_SPAN_S`.
    pub fn estimate_ppm(&self) -> Option<f64> {
        let (&(t0, _), &(t1, _)) = (self.samples.front()?, self.samples.back()?);
        if t1 - t0 < DISCIPLINE_MIN_SPAN_S || self.samples.len() < 3 {
            return None;
        }
        let n = self.samples.len() as f64;
        let (mx, my) = self.samples.iter().fold((0.0, 0.0), |(a, b), &(t, m)| (a + (t - t0), b + (m - t))) ;
        let (mx, my) = (mx / n, my / n);
        let (mut sxy, mut sxx) = (0.0, 0.0);
        for &(t, m) in &self.samples {
            let x = t - t0 - mx;
            sxy += x * (m - t - my);
            sxx += x * x;
        }
        let ppm = sxy / sxx * 1e6;
        (ppm.abs() <= DISCIPLINE_PLAUSIBLE_PPM).then_some(ppm)
    }

    /// The correction the receiver should run on now, if it should change: toward the
    /// estimate by at most `RETUNE_MAX_STEP`, once it is `RETUNE_MIN_STEPS` away and
    /// `RETUNE_HOLDOFF_S` after the last change. Returns the change in steps.
    pub fn retune(&mut self, t: f64) -> Option<i32> {
        let target = correction_for_ppm(self.estimate_ppm()?);
        let gap = target - self.applied_steps;
        if gap.abs() < RETUNE_MIN_STEPS || self.last_retune_t.is_some_and(|t0| t - t0 < RETUNE_HOLDOFF_S) {
            return None;
        }
        let step = gap.clamp(-RETUNE_MAX_STEP, RETUNE_MAX_STEP);
        let total = (self.applied_steps + step).clamp(-MAX_TOTAL_STEPS, MAX_TOTAL_STEPS);
        let step = total - self.applied_steps;
        if step == 0 {
            return None;
        }
        self.applied_steps = total;
        self.last_retune_t = Some(t);
        Some(step)
    }

    /// The modem's setting for this correction and the normal filter.
    pub fn setting(&self) -> RadioSetting {
        RadioSetting { correction_steps: self.applied_steps as i16, rx_bw: 0 }
    }
}

/// Hz of carrier the receiver moves for `steps` of its correction.
pub fn steps_hz(steps: i32) -> f64 {
    steps as f64 * FRACT_STEP_HZ
}

/// The carrier offset (Hz) of `ppm` at the PHY's carrier.
pub fn ppm_hz(ppm: f64) -> f64 {
    ppm * hz_per_ppm()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_word_is_tis_generated_setting_and_a_step_is_15_26_hz() {
        // TI SysConfig's CMD_FS for 869.225 MHz: frequency 0x0365, fractFreq 0x399A.
        assert_eq!(carrier_word(0), (0x0365, 0x399A));
        assert!((FRACT_STEP_HZ - 15.2587890625).abs() < 1e-12);
        assert!((FRACT_STEP_HZ / hz_per_ppm() - 0.017555).abs() < 1e-5);
        assert!((DEMMAFC0_LSB_HZ - 37.5).abs() < 1e-12);
        assert!((DEMMAFC0_LSB_HZ / hz_per_ppm() - 0.04314).abs() < 1e-5);
        assert!((demmafc0_hz(i8::MIN) + 4800.0).abs() < 1e-9 && (demmafc0_hz(i8::MAX) - 4762.5).abs() < 1e-9);
        // A correction crosses the fractFreq word's carry into the MHz word.
        assert_eq!(carrier_word(0x10000 - 0x399A), (0x0366, 0x0000));
        assert_eq!(carrier_word(-0x399A - 1), (0x0364, 0xFFFF));
        // −2 ppm worth of steps puts a +2 ppm unit back on its carrier within half a step.
        let c = correction_for_ppm(2.0);
        assert_eq!(c, -114);
        assert!((carrier_hz(c, 2.0) - PHY.carrier_hz).abs() <= FRACT_STEP_HZ / 2.0 + 0.1);
    }

    #[test]
    fn a_correction_is_clamped_per_step_and_in_total() {
        assert_eq!(apply_correction(0, 5), 5);
        assert_eq!(apply_correction(0, i16::MAX), MAX_STEP_PER_ACK);
        assert_eq!(apply_correction(0, i16::MIN), -MAX_STEP_PER_ACK);
        assert_eq!(apply_correction(MAX_TOTAL_STEPS - 3, 32), MAX_TOTAL_STEPS);
        assert_eq!(apply_correction(-MAX_TOTAL_STEPS, -1), -MAX_TOTAL_STEPS);
        assert!((correction_ppm(MAX_TOTAL_STEPS) - 8.0).abs() < 0.01);
        assert!((steps_hz(MAX_STEP_PER_ACK) - 488.3).abs() < 0.1);
    }

    #[test]
    fn the_dock_measures_a_pendant_outside_the_filter_and_flags_one_beyond_the_register() {
        // +2 ppm (+1738 Hz) is outside the 17.1 kHz filter but inside the 49 kHz one.
        let off = ppm_hz(2.0);
        assert!(!crate::radio::inside_filter(off) && crate::radio::inside_filter_of(off, PAIRING_RX_BW_HZ));
        let mut d = DockCalibration::new(7, 0);
        let noise = [0.3, -0.8, 1.1, -0.2, 0.5, -1.4, 0.9, 0.0, -0.6, 0.7, -1.0, 0.2, 1.3, -0.4, 0.1, -0.7];
        for n in noise {
            assert!(d.result().is_none());
            d.observe(demmafc0_reading(off, n));
        }
        let r = d.result().unwrap();
        assert!(!r.saturated && r.frames == DOCK_FRAMES);
        assert!((carrier_hz(r.correction_steps, 2.0) - PHY.carrier_hz).abs() < 25.0, "{r:?}");
        // 6 kHz off: the register ends at 4.8 kHz, so the dock writes that much and measures again.
        let mut d = DockCalibration::new(7, 0);
        for _ in 0..DOCK_FRAMES {
            d.observe(demmafc0_reading(6_000.0, 0.0));
        }
        let first = d.result().unwrap();
        assert!(first.saturated);
        let mut d = DockCalibration::new(7, first.correction_steps);
        for _ in 0..DOCK_FRAMES {
            d.observe(demmafc0_reading(6_000.0 + steps_hz(first.correction_steps), 0.0));
        }
        let second = d.result().unwrap();
        assert!(!second.saturated && (6_000.0 + steps_hz(second.correction_steps)).abs() < 25.0, "{second:?}");
    }

    /// A deterministic normal deviate stream for the tests (Box-Muller on splitmix64).
    pub(crate) struct Gauss(u64);
    impl Gauss {
        pub(crate) fn new(seed: u64) -> Gauss {
            Gauss(seed)
        }
        fn u(&mut self) -> f64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
        }
        pub(crate) fn uniform(&mut self, a: f64) -> f64 {
            (2.0 * self.u() - 1.0) * a
        }
        pub(crate) fn next(&mut self) -> f64 {
            let (a, b) = (self.u().max(1e-300), self.u());
            (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
        }
    }

    #[test]
    fn the_tracking_converges_from_1_khz_under_first_year_ageing() {
        // A pendant 1 kHz above its receiver (inside the filter), ageing +1.5 ppm a year,
        // checking in every 10 min for 30 days; DEMMAFC0 with 1 LSB of noise.
        let mut g = Gauss::new(11);
        let mut tr = OffsetTracker::default();
        let (mut total, mut counter) = (0i32, 0u32);
        let start_hz = 1_000.0;
        let ageing_hz_per_s = ppm_hz(1.5) / (365.25 * 86400.0);
        let mut worst_after_day2: f64 = 0.0;
        for k in 0..(30 * 144) {
            let t = k as f64 * 600.0;
            counter += 1;
            let off = start_hz + ageing_hz_per_s * t + steps_hz(total);
            assert!(crate::radio::inside_filter(off), "frame {k}: {off} Hz");
            let step = tr.observe(counter, true, Some(demmafc0_reading(off, DEMMAFC0_NOISE_LSB * g.next())), t);
            total = apply_correction(total, step);
            if t > 2.0 * 86400.0 {
                worst_after_day2 = worst_after_day2.max(off.abs());
            }
        }
        // From day 2 on the pair stays within the threshold, the noise and half a step.
        assert!(worst_after_day2 < 110.0, "{worst_after_day2} Hz");
        assert!(tr.corrections >= 3 && tr.corrections <= 12, "{} corrections", tr.corrections);
    }

    #[test]
    fn a_lost_ack_is_corrected_again_and_a_retry_carries_the_same_correction() {
        let mut tr = OffsetTracker::default();
        let mut sent = None;
        for c in 1..=TRACK_MIN_FRAMES {
            sent = Some(tr.observe(c, true, Some(demmafc0_reading(400.0, 0.0)), c as f64 * 600.0));
        }
        let step = sent.unwrap();
        assert_eq!(step, -27, "400 Hz reads 11 LSB, 412.5 Hz, 27 steps");
        // The ack was lost: the pendant retries the same counter and the ack carries it again.
        assert_eq!(tr.observe(TRACK_MIN_FRAMES, false, Some(demmafc0_reading(400.0, 0.0)), 4900.0), step);
        // Lost again: the pendant still reads 400 Hz; after the hold-off the receiver corrects again.
        let mut again = 0;
        for c in TRACK_MIN_FRAMES + 1..TRACK_MIN_FRAMES + 60 {
            let t = c as f64 * 600.0;
            again = tr.observe(c, true, Some(demmafc0_reading(400.0, 0.0)), t);
            if again != 0 {
                assert!(t - TRACK_MIN_FRAMES as f64 * 600.0 >= TRACK_HOLDOFF_S, "not before the hold-off");
                break;
            }
        }
        assert_eq!(again, -27);
    }

    /// The modem's stamps against the RCU's clock: the receiver at `ppm`, the RCU clock
    /// `pi_ppm` off true time and wandering ±2 ms, 1152 packets a day arriving 2-7 ms after
    /// their stamp. Returns the discipline after `hours`, retuning as it goes.
    fn run_discipline(d: &mut Discipline, ppm: f64, pi_ppm: f64, from_h: f64, hours: f64, g: &mut Gauss) -> Vec<i32> {
        let mut steps = Vec::new();
        let n = (hours * 48.0) as usize;
        for k in 0..n {
            let true_t = from_h * 3600.0 + k as f64 * 75.0;
            let modem_ms = ((true_t * (1.0 + ppm * 1e-6)) * 1000.0).floor() as u64 as u32;
            let wander = PI_CLOCK_WANDER_S * (std::f64::consts::TAU * true_t / PI_CLOCK_WANDER_PERIOD_S).sin();
            let pi_t = true_t * (1.0 + pi_ppm * 1e-6) + wander + 0.002 + 0.005 * g.uniform(1.0).abs();
            d.observe(modem_ms, pi_t);
            if let Some(s) = d.retune(pi_t) {
                steps.push(s);
            }
        }
        steps
    }

    #[test]
    fn the_receivers_discipline_converges_holds_over_and_resumes() {
        let mut g = Gauss::new(5);
        // A receiver 1.2 ppm fast, factory-corrected to −0.4 ppm's worth (its ageing since).
        let mut d = Discipline::new(correction_for_ppm(0.8));
        assert!(run_discipline(&mut d, 1.2, PI_CLOCK_FREQUENCY_PPM, 0.0, 24.0, &mut g).is_empty(), "no reference yet: holds");
        d.set_reference(true);
        run_discipline(&mut d, 1.2, PI_CLOCK_FREQUENCY_PPM, 24.0, 6.0 * 24.0, &mut g);
        let err = |d: &Discipline, ppm: f64| (ppm + correction_ppm(d.applied_steps)).abs();
        assert!(err(&d, 1.2) <= DISCIPLINE_RESIDUAL_PPM, "converged to {} ppm", err(&d, 1.2));
        // The reference is lost: the correction holds whatever the RCU clock does meanwhile.
        let held = d.applied_steps;
        d.set_reference(false);
        assert!(run_discipline(&mut d, 1.2, 15.0, 7.0 * 24.0, 72.0, &mut g).is_empty());
        assert_eq!(d.applied_steps, held);
        // Back: a fresh window (no sample from the gap), and it follows the unit's ageing to 1.3 ppm.
        d.set_reference(true);
        assert!(d.estimate_ppm().is_none(), "the window restarts");
        run_discipline(&mut d, 1.3, -PI_CLOCK_FREQUENCY_PPM, 10.0 * 24.0, 4.0 * 24.0, &mut g);
        assert!(err(&d, 1.3) <= DISCIPLINE_RESIDUAL_PPM, "{} ppm", err(&d, 1.3));
        // A modem clock 20 ppm off (no TCXO) is refused, not applied.
        let mut bad = Discipline::new(0);
        bad.set_reference(true);
        assert!(run_discipline(&mut bad, 20.0, 0.0, 0.0, 48.0, &mut g).is_empty() && bad.estimate_ppm().is_none());
    }

    #[test]
    fn the_discipline_survives_a_modem_reset_and_the_ms_clock_wrapping() {
        let mut d = Discipline::new(0);
        d.set_reference(true);
        // Stamps start 10 s before the 32-bit ms clock wraps.
        let base = u32::MAX - 10_000;
        for k in 0..2_000u32 {
            let t = k as f64 * 15.0;
            d.observe(base.wrapping_add(((t * (1.0 + 0.5e-6)) * 1000.0) as u32), t);
        }
        let e = d.estimate_ppm().unwrap();
        assert!((e - 0.5).abs() < 0.01, "{e}");
        let restarts = d.restarts;
        // The modem restarts from 0 without a Hello reaching the Pi: detected, window restarted.
        d.observe(1_000, 30_015.0);
        assert_eq!(d.restarts, restarts + 1);
        assert!(d.estimate_ppm().is_none());
    }
}
