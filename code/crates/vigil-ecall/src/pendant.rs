//! Pendant firmware logic (runs on the CC1312R's Cortex-M4F) and its energy use.
//!
//! Behaviour [D] (docs/devices/ECALL.md):
//! - Press: send `Alarm`, listen 30 ms for the acknowledgement, retry the same
//!   frame up to 5 times (`BURST_ATTEMPTS`, 6 transmissions in all) at 0.5-1.5 s
//!   random intervals, then once every 30 s until acknowledged (at most 10 min).
//!   One buzz on press, two on the acknowledgement, so the wearer knows a carer
//!   was alerted.
//! - Hold 3 s while an alarm is open: send `Cancel` (same retry rules).
//! - Every 10 min: a `Supervision` frame with the cell voltage, so the
//!   receiver can report a pendant that has gone silent.
//! - All transmissions of one alarm reuse its frame counter (the receiver
//!   de-duplicates on it); a new event takes the next counter.
//! - The carrier (calibration.rs): the pendant runs on its correction from flash
//!   (the dock's, or the last one it took). An acknowledgement of the frame it has
//!   just sent may carry a change; the pendant takes it once per counter, clamped to
//!   ±32 steps and ±456 in total, and asks for it to be kept in flash and the
//!   synthesiser retuned (`Action::Retune`). An ack for any other counter is ignored.
//!
//! The energy model uses only CC1312R datasheet currents (radio.rs); the
//! vibration motor is not included (part not chosen, [DS pending]).

use crate::calibration::apply_correction;
use crate::frame::{battery_byte, Ack, Frame, Kind};
use crate::radio::{airtime_s, TxPower, RX_CURRENT_MA, STANDBY_CURRENT_UA, WAKE_S};
use serde::{Deserialize, Serialize};

pub const ACK_WINDOW_S: f64 = 0.030;
pub const BURST_ATTEMPTS: u32 = 6;
/// The burst's gaps, whole milliseconds: the firmware schedules on a 1 ms tick
/// (code/firmware/ecall/ecall_pendant.c draws the same gaps from the same generator).
pub const BURST_GAP_MIN_MS: u64 = 500;
pub const BURST_GAP_SPAN_MS: u64 = 1_000;
pub const BURST_GAP_MIN_S: f64 = BURST_GAP_MIN_MS as f64 / 1000.0;
pub const BURST_GAP_MAX_S: f64 = (BURST_GAP_MIN_MS + BURST_GAP_SPAN_MS) as f64 / 1000.0;
pub const SLOW_RETRY_S: f64 = 30.0;
pub const GIVE_UP_S: f64 = 600.0;
pub const SUPERVISION_S: f64 = 600.0;
/// CPU active current during wake-up: 60 µA/MHz × 48 MHz (datasheet section 8.4) [DS].
pub const MCU_ACTIVE_MA: f64 = 0.060 * 48.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Energy {
    /// Charge used, millicoulombs (mA·s).
    pub mc: f64,
    pub tx_s: f64,
    pub rx_s: f64,
}

impl Energy {
    pub fn add_tx(&mut self, power: TxPower, bytes: usize) {
        let t = airtime_s(bytes);
        self.mc += t * power.current_ma() + WAKE_S * MCU_ACTIVE_MA;
        self.tx_s += t;
    }
    pub fn add_rx(&mut self, seconds: f64) {
        self.mc += seconds * RX_CURRENT_MA;
        self.rx_s += seconds;
    }
    pub fn add_standby(&mut self, seconds: f64) {
        self.mc += seconds * STANDBY_CURRENT_UA / 1000.0;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Pending {
    frame: Frame,
    first_t: f64,
    attempts: u32,
    next_t: f64,
}

/// What the pendant does at one instant.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Transmit these frame bytes, then listen for `ACK_WINDOW_S`.
    Transmit(Frame),
    /// Vibrate `n` times.
    Buzz(u8),
    /// Gave up on an unacknowledged event (the local alarm path is the receiver's job).
    GaveUp(Frame),
    /// Keep this total carrier correction (fractFreq steps) in flash, then retune the
    /// synthesiser to it (CMD_MODIFY_FS). If it cannot be kept, the firmware puts the
    /// previous one back (`set_carrier_correction`), so flash and radio agree.
    Retune(i32),
}

#[cfg_attr(feature = "sim-checkpoint", derive(Clone, serde::Serialize, serde::Deserialize))]
pub struct Pendant {
    pub id: u32,
    pub power: TxPower,
    counter: u32,
    pending: Option<Pending>,
    next_supervision_t: f64,
    pub energy: Energy,
    last_t: f64,
    rng: u64,
    pub cell_volts: f64,
    /// The carrier correction the radio runs on, fractFreq steps (calibration.rs).
    carrier_steps: i32,
    /// The counter of the frame last sent: the only one whose ack is taken.
    last_tx_counter: Option<u32>,
    /// The counter whose ack's correction was taken (once per counter).
    corrected_counter: Option<u32>,
}

impl Pendant {
    pub fn new(id: u32, power: TxPower, counter_from_flash: u32, t0: f64) -> Pendant {
        Pendant {
            id,
            power,
            counter: counter_from_flash,
            pending: None,
            next_supervision_t: t0 + SUPERVISION_S,
            energy: Energy::default(),
            last_t: t0,
            rng: (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            cell_volts: 3.0,
            carrier_steps: 0,
            last_tx_counter: None,
            corrected_counter: None,
        }
    }

    pub fn counter(&self) -> u32 {
        self.counter
    }

    /// The carrier correction from flash at boot (the dock's, or the last one taken).
    pub fn set_carrier_correction(&mut self, steps: i32) {
        self.carrier_steps = steps;
    }

    pub fn carrier_correction(&self) -> i32 {
        self.carrier_steps
    }

    /// A valid acknowledgement (MIC verified) arrived in the listen window after a
    /// transmission. Only the ack of the frame just sent counts: its correction is
    /// taken once, clamped, then it acknowledges the pending event as `acked` does.
    pub fn on_ack(&mut self, ack: &Ack) -> Vec<Action> {
        if ack.pendant != self.id || self.last_tx_counter != Some(ack.counter) {
            return Vec::new();
        }
        let mut out = Vec::new();
        if ack.correction != 0 && self.corrected_counter != Some(ack.counter) {
            self.corrected_counter = Some(ack.counter);
            let total = apply_correction(self.carrier_steps, ack.correction);
            if total != self.carrier_steps {
                self.carrier_steps = total;
                out.push(Action::Retune(total));
            }
        }
        out.extend(self.acked(ack.counter));
        out
    }

    /// xorshift64* (Marsaglia's xorshift, Vigna's multiplier): 53 uniform bits.
    fn next_u53(&mut self) -> u64 {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11
    }

    /// A burst gap, uniform over [0.5, 1.5) s in whole milliseconds.
    fn burst_gap_s(&mut self) -> f64 {
        let ms = BURST_GAP_MIN_MS + ((self.next_u53() * BURST_GAP_SPAN_MS) >> 53);
        ms as f64 / 1000.0
    }

    fn new_frame(&mut self, kind: Kind) -> Frame {
        self.counter = self.counter.wrapping_add(1);
        Frame { pendant: self.id, counter: self.counter, kind, battery: battery_byte(self.cell_volts) }
    }

    fn standby_to(&mut self, t: f64) {
        if t > self.last_t {
            self.energy.add_standby(t - self.last_t);
            self.last_t = t;
        }
    }

    pub fn press(&mut self, t: f64) -> Vec<Action> {
        self.standby_to(t);
        let f = self.new_frame(Kind::Alarm);
        self.pending = Some(Pending { frame: f, first_t: t, attempts: 0, next_t: t });
        let mut out = vec![Action::Buzz(1)];
        out.extend(self.tick(t));
        out
    }

    pub fn hold_cancel(&mut self, t: f64) -> Vec<Action> {
        self.standby_to(t);
        let f = self.new_frame(Kind::Cancel);
        self.pending = Some(Pending { frame: f, first_t: t, attempts: 0, next_t: t });
        self.tick(t)
    }

    /// Time of the next scheduled action. While an event is pending its retries are the
    /// schedule: supervision waits (the alarm traffic itself shows the pendant is alive)
    /// and resumes one period after the event ends.
    /// A press or check-in is waiting for its acknowledgement (its retries are on the clock).
    pub fn awaiting_ack(&self) -> bool {
        self.pending.is_some()
    }

    pub fn next_wake(&self) -> f64 {
        match &self.pending {
            Some(p) => p.next_t,
            None => self.next_supervision_t,
        }
    }

    pub fn tick(&mut self, t: f64) -> Vec<Action> {
        self.standby_to(t);
        let mut out = Vec::new();
        let mut gap = None;
        if let Some(p) = self.pending.as_mut() {
            if t + 1e-9 >= p.next_t {
                if t - p.first_t > GIVE_UP_S {
                    let f = p.frame;
                    self.pending = None;
                    self.next_supervision_t = t + SUPERVISION_S;
                    out.push(Action::GaveUp(f));
                } else {
                    p.attempts += 1;
                    out.push(Action::Transmit(p.frame));
                    self.last_tx_counter = Some(p.frame.counter);
                    gap = Some(p.attempts);
                }
            }
        }
        if let Some(n) = gap {
            self.energy.add_tx(self.power, crate::frame::AIR_BYTES);
            self.energy.add_rx(ACK_WINDOW_S);
            let wait = if n < BURST_ATTEMPTS {
                self.burst_gap_s()
            } else {
                SLOW_RETRY_S
            };
            if let Some(p) = self.pending.as_mut() {
                p.next_t = t + wait;
            }
        }
        if self.pending.is_none() && t + 1e-9 >= self.next_supervision_t {
            let f = self.new_frame(Kind::Supervision);
            self.energy.add_tx(self.power, crate::frame::AIR_BYTES);
            self.energy.add_rx(ACK_WINDOW_S);
            self.next_supervision_t = t + SUPERVISION_S;
            self.last_tx_counter = Some(f.counter);
            out.push(Action::Transmit(f));
        }
        out
    }

    /// An acknowledgement for `counter` arrived inside the listen window.
    pub fn acked(&mut self, counter: u32) -> Vec<Action> {
        match &self.pending {
            Some(p) if p.frame.counter == counter => {
                let kind = p.frame.kind;
                self.pending = None;
                self.next_supervision_t = self.last_t + SUPERVISION_S;
                if kind == Kind::Alarm {
                    vec![Action::Buzz(2)]
                } else {
                    vec![Action::Buzz(1)]
                }
            }
            _ => Vec::new(),
        }
    }
}

/// Average current of a pendant that only checks in (no alarms), µA [P].
pub fn idle_average_current_ua(power: TxPower) -> f64 {
    let mut e = Energy::default();
    e.add_tx(power, crate::frame::AIR_BYTES);
    e.add_rx(ACK_WINDOW_S);
    let per_period_mc = e.mc;
    STANDBY_CURRENT_UA + per_period_mc / SUPERVISION_S * 1000.0
}

/// Hours of life per 100 mAh of usable cell capacity, for a given average current.
pub fn hours_per_100mah(avg_ua: f64) -> f64 {
    100.0 * 1000.0 / avg_ua
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alarm_retries_reuse_the_counter_until_acknowledged() {
        let mut p = Pendant::new(7, TxPower::Dbm10, 100, 0.0);
        let a = p.press(10.0);
        assert_eq!(a[0], Action::Buzz(1));
        let Action::Transmit(f) = a[1] else { panic!() };
        assert_eq!((f.kind, f.counter), (Kind::Alarm, 101));
        let mut sent = vec![f];
        let mut t = 10.0;
        for _ in 0..8 {
            t = p.next_wake();
            for act in p.tick(t) {
                if let Action::Transmit(g) = act {
                    sent.push(g);
                }
            }
        }
        assert!(sent.iter().all(|g| g.counter == 101), "retries are the same frame");
        assert!(t - 10.0 > 30.0, "after the fast burst the pendant falls back to 30 s retries");
        assert_eq!(p.acked(101), vec![Action::Buzz(2)]);
        assert!(p.next_wake() > t + 100.0, "only supervision is scheduled after the ack");
    }

    #[test]
    fn duty_cycle_of_a_worst_case_hour_is_within_etsi() {
        // One alarm that is never acknowledged for 10 minutes, plus supervision, in one hour.
        let mut p = Pendant::new(1, TxPower::Dbm10, 0, 0.0);
        p.press(0.0);
        let mut t = 0.0;
        while t < 3600.0 {
            t = p.next_wake().min(3600.0);
            p.tick(t);
        }
        let dc = p.energy.tx_s / 3600.0;
        assert!(dc < crate::radio::MAX_DUTY_CYCLE, "duty cycle {dc}");
    }

    #[test]
    fn an_ack_correction_is_taken_once_from_the_frame_just_sent_and_clamped() {
        let mut p = Pendant::new(7, TxPower::Dbm10, 0, 0.0);
        p.set_carrier_correction(-100);
        let t = p.next_wake();
        let Action::Transmit(f) = p.tick(t)[0] else { panic!() };
        assert_eq!(f.kind, Kind::Supervision);
        // Another pendant's ack, or one for an older counter (a recording), is ignored.
        assert!(p.on_ack(&Ack { pendant: 8, counter: f.counter, correction: 5 }).is_empty());
        assert!(p.on_ack(&Ack { pendant: 7, counter: f.counter - 1, correction: 5 }).is_empty());
        assert_eq!(p.carrier_correction(), -100);
        // The ack of the frame just sent: taken, clamped to ±32 steps.
        assert_eq!(p.on_ack(&Ack { pendant: 7, counter: f.counter, correction: 1000 }), vec![Action::Retune(-68)]);
        // The same ack again (heard twice): not taken twice.
        assert!(p.on_ack(&Ack { pendant: 7, counter: f.counter, correction: 1000 }).is_empty());
        assert_eq!(p.carrier_correction(), -68);
        // An alarm's ack takes its correction and buzzes twice; the total is clamped at ±456.
        p.set_carrier_correction(450);
        let Action::Transmit(a) = p.press(t + 10.0)[1] else { panic!() };
        assert_eq!(p.on_ack(&Ack { pendant: 7, counter: a.counter, correction: 20 }), vec![Action::Retune(456), Action::Buzz(2)]);
        // A plain ack only acknowledges.
        let Action::Transmit(b) = p.press(t + 20.0)[1] else { panic!() };
        assert_eq!(p.on_ack(&Ack::plain(7, b.counter)), vec![Action::Buzz(2)]);
        assert_eq!(p.carrier_correction(), 456);
    }

    #[test]
    fn idle_current_is_dominated_by_standby_and_checkins() {
        let ua = idle_average_current_ua(TxPower::Dbm10);
        assert!(ua > 0.85 && ua < 2.0, "{ua} µA");
    }

    /// The simulator's checkpoint (sim-checkpoint): a pendant restored between
    /// two supervision check-ins, and one restored mid-alarm with retries
    /// pending, keep their timers on the clock they were set on: driven on with
    /// the original's inputs, they do and transmit exactly what it does.
    #[cfg(feature = "sim-checkpoint")]
    #[test]
    fn a_restored_pendant_keeps_its_supervision_and_retry_clocks() {
        let restored = |p: &Pendant| -> Pendant { postcard::from_bytes(&postcard::to_allocvec(p).unwrap()).unwrap() };
        // Between check-ins: restored 250 s after the last one, driven over three more.
        let mut a = Pendant::new(7, TxPower::Dbm10, 100, 0.0);
        while a.next_wake() < SUPERVISION_S + 250.0 {
            let t = a.next_wake();
            a.tick(t);
        }
        let mut b = restored(&a);
        for _ in 0..3 {
            let t = a.next_wake();
            assert_eq!(b.next_wake(), t);
            assert_eq!(a.tick(t), b.tick(t), "t = {t} s");
        }
        // Mid-alarm: the press is pending (no acknowledgement), its retries on their schedule.
        let mut a = Pendant::new(9, TxPower::Dbm10, 40, 0.0);
        a.press(10.0);
        let t = a.next_wake();
        a.tick(t);
        let mut b = restored(&a);
        assert_eq!(postcard::to_allocvec(&b).unwrap(), postcard::to_allocvec(&a).unwrap());
        for _ in 0..20 {
            let t = a.next_wake();
            assert_eq!(b.next_wake(), t);
            assert_eq!(a.tick(t), b.tick(t), "t = {t} s");
        }
        assert_eq!(a.acked(41), b.acked(41));
        assert_eq!(a.next_wake(), b.next_wake());
    }
}
