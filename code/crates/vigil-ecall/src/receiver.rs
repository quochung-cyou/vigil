//! The E-Call receiver on the Room Compute Unit: verifies frames, refuses
//! replays, de-duplicates retries, acknowledges, and turns pendant traffic
//! into product events.
//!
//! Rules [D] (docs/devices/ECALL.md):
//! - A frame is accepted only with a valid CRC and MIC, from a paired
//!   pendant, with a counter above the last accepted one, or equal to it
//!   (a retry of the frame just accepted, acknowledged again, no new event).
//! - Every accepted frame is acknowledged.
//! - `Alarm` raises an E-Call alarm for the pendant's resident; `Cancel`
//!   reports the wearer's cancellation (staff still see the alarm, which
//!   only staff can resolve).
//! - A pendant not heard for 3 supervision periods plus 2 minutes raises a
//!   "pendant not heard" alert; it clears when the pendant is heard again.
//! - Battery below the configured threshold raises a low-battery alert once
//!   per day.
//! - The receiver's own transmissions (acknowledgements) are counted against
//!   the 0.1 %/hour duty cycle. Supervision frames are acknowledged only while
//!   the hour's airtime stays below `1 - ALARM_RESERVE` of the budget; the rest
//!   is kept for alarms and cancels. The modem enforces the limit itself
//!   (modem.rs) and cannot tell an alarm's ack from a check-in's, so without
//!   the reserve, check-ins could spend the hour and an alarm's ack would be
//!   refused on air.

use crate::frame::{battery_volts, Ack, Frame, FrameError, Kind, ACK_AIR_BYTES};
use crate::pendant::SUPERVISION_S;
use crate::radio::{airtime_s, DUTY_WINDOW_S, MAX_DUTY_CYCLE};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

pub const MISSING_AFTER_S: f64 = 3.0 * SUPERVISION_S + 120.0;
pub const LOW_BATTERY_REPEAT_S: f64 = 24.0 * 3600.0;
/// Share of the hour's duty-cycle budget kept for alarm and cancel acknowledgements [D]:
/// 25 % of 3.6 s is 0.9 s, 41 acknowledgements of 21.7 ms, enough for every retry of
/// several presses in one hour.
pub const ALARM_RESERVE: f64 = 0.25;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pairing {
    pub pendant: u32,
    pub key: [u8; 16],
    /// The resident who wears it (from the care plan).
    pub resident: String,
    /// Below this cell voltage the pendant is reported for charging [DS pending: cell].
    pub low_battery_volts: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ECallEvent {
    Pressed { pendant: u32, resident: String, rssi_dbm: f32, t: f64 },
    Cancelled { pendant: u32, resident: String, t: f64 },
    NotHeard { pendant: u32, resident: String, last_heard_t: f64, t: f64 },
    HeardAgain { pendant: u32, resident: String, t: f64 },
    LowBattery { pendant: u32, resident: String, volts: f64, t: f64 },
}

impl ECallEvent {
    /// The resident who wears the pendant; the care rules run per resident, so
    /// the event goes to that resident's care node.
    pub fn resident(&self) -> &str {
        match self {
            ECallEvent::Pressed { resident, .. }
            | ECallEvent::Cancelled { resident, .. }
            | ECallEvent::NotHeard { resident, .. }
            | ECallEvent::HeardAgain { resident, .. }
            | ECallEvent::LowBattery { resident, .. } => resident,
        }
    }

    /// The event as the care rules take it (vigil_care::DeviceEvent): a press
    /// is an E-Call alarm, a silent pendant or a low cell an alert. The
    /// receiver's f64 seconds are the same monotonic clock (`serial::monotonic_s`).
    pub fn device_event(&self) -> vigil_care::DeviceEvent {
        use vigil_care::{DeviceEvent as D, MonoS};
        match *self {
            ECallEvent::Pressed { pendant, rssi_dbm, t, .. } => D::ECallPressed { t: MonoS::new(t), pendant, rssi_dbm },
            ECallEvent::Cancelled { pendant, t, .. } => D::ECallCancelled { t: MonoS::new(t), pendant },
            ECallEvent::NotHeard { pendant, last_heard_t, t, .. } => {
                D::PendantNotHeard { t: MonoS::new(t), pendant, last_heard_t: MonoS::new(last_heard_t) }
            }
            ECallEvent::HeardAgain { pendant, t, .. } => D::PendantHeardAgain { t: MonoS::new(t), pendant },
            ECallEvent::LowBattery { pendant, volts, t, .. } => {
                D::PendantLowBattery { t: MonoS::new(t), pendant, volts: volts as f32 }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Rejected {
    Frame(FrameError),
    UnknownPendant(u32),
    Replay { pendant: u32, counter: u32, last: u32 },
}

#[derive(Clone, Debug, Default)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
struct Track {
    last_counter: u32,
    last_heard_t: f64,
    missing: bool,
    last_low_battery_t: Option<f64>,
}

impl Track {
    /// A pendant just paired at `t`: no counter accepted yet, counted as heard at `t`.
    fn paired_at(t: f64) -> Track {
        Track { last_counter: 0, last_heard_t: t, missing: false, last_low_battery_t: None }
    }
}

#[cfg_attr(feature = "sim-checkpoint", derive(Clone, serde::Serialize, serde::Deserialize))]
pub struct Receiver {
    pairings: BTreeMap<u32, Pairing>,
    tracks: BTreeMap<u32, Track>,
    /// (time, airtime) of our own transmissions in the last hour.
    tx_log: VecDeque<(f64, f64)>,
    /// The most recent time the receiver was given (`on_frame`, `tick`); at first its `t0`.
    now: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// Bytes to transmit back (the acknowledgement), if any.
    pub ack: Option<Vec<u8>>,
    pub events: Vec<ECallEvent>,
}

impl Receiver {
    pub fn new(pairings: Vec<Pairing>, t0: f64) -> Receiver {
        let tracks = pairings.iter().map(|p| (p.pendant, Track::paired_at(t0))).collect();
        Receiver { pairings: pairings.into_iter().map(|p| (p.pendant, p)).collect(), tracks, tx_log: VecDeque::new(), now: t0 }
    }

    /// Pair `p`: a new pendant, or a new key for one already paired. Only that
    /// pendant starts afresh: counter 0, heard at the receiver's latest time, no
    /// low-battery report yet. Every other pendant's track and the log of the
    /// hour's own transmissions stay as they are, so a re-pairing neither makes
    /// the others read "not heard" nor gives back airtime already spent.
    /// A pendant already reported "not heard" stays so until it is heard under its
    /// new key: that first frame raises `HeardAgain`, which closes the care side's
    /// alert. Pairing it is not hearing it.
    pub fn pair(&mut self, p: Pairing) {
        let missing = self.tracks.get(&p.pendant).is_some_and(|t| t.missing);
        self.tracks.insert(p.pendant, Track { missing, ..Track::paired_at(self.now) });
        self.pairings.insert(p.pendant, p);
    }

    /// Each pendant's last accepted counter: what must survive a restart, or a
    /// recorded frame would be accepted again (service.rs keeps it on storage).
    pub fn counters(&self) -> BTreeMap<u32, u32> {
        self.tracks.iter().map(|(id, t)| (*id, t.last_counter)).collect()
    }

    /// Resume the counters kept from before a restart. Only paired pendants are
    /// restored, and a counter only moves up, never down.
    pub fn restore(&mut self, counters: &BTreeMap<u32, u32>) {
        for (id, c) in counters {
            if let Some(t) = self.tracks.get_mut(id) {
                t.last_counter = t.last_counter.max(*c);
            }
        }
    }

    pub fn duty_cycle(&mut self, t: f64) -> f64 {
        while let Some(&(t0, _)) = self.tx_log.front() {
            if t - t0 > DUTY_WINDOW_S {
                self.tx_log.pop_front();
            } else {
                break;
            }
        }
        self.tx_log.iter().map(|(_, a)| a).sum::<f64>() / DUTY_WINDOW_S
    }

    /// A frame received over the air at `t` with signal strength `rssi_dbm`.
    pub fn on_frame(&mut self, bytes: &[u8], rssi_dbm: f32, t: f64) -> Result<Outcome, Rejected> {
        self.now = t;
        let id = Frame::peek_pendant(bytes).ok_or(Rejected::Frame(FrameError::Length))?;
        let pairing = self.pairings.get(&id).ok_or(Rejected::UnknownPendant(id))?.clone();
        let f = Frame::decode(bytes, &pairing.key).map_err(Rejected::Frame)?;
        let track = self.tracks.get_mut(&id).expect("track per pairing");
        if f.counter < track.last_counter || (f.counter == track.last_counter && track.last_counter == 0) {
            return Err(Rejected::Replay { pendant: id, counter: f.counter, last: track.last_counter });
        }
        let fresh = f.counter > track.last_counter;
        let mut events = Vec::new();
        if fresh {
            track.last_counter = f.counter;
            match f.kind {
                Kind::Alarm => events.push(ECallEvent::Pressed { pendant: id, resident: pairing.resident.clone(), rssi_dbm, t }),
                Kind::Cancel => events.push(ECallEvent::Cancelled { pendant: id, resident: pairing.resident.clone(), t }),
                Kind::Supervision => {}
            }
            let volts = battery_volts(f.battery);
            if volts < pairing.low_battery_volts && track.last_low_battery_t.map_or(true, |t0| t - t0 >= LOW_BATTERY_REPEAT_S) {
                track.last_low_battery_t = Some(t);
                events.push(ECallEvent::LowBattery { pendant: id, resident: pairing.resident.clone(), volts, t });
            }
        }
        track.last_heard_t = t;
        if track.missing {
            track.missing = false;
            events.push(ECallEvent::HeardAgain { pendant: id, resident: pairing.resident.clone(), t });
        }
        // Acknowledge within the duty-cycle budget; check-ins only below the alarm reserve.
        let air = airtime_s(ACK_AIR_BYTES);
        let after = self.duty_cycle(t) + air / DUTY_WINDOW_S;
        let limit = if f.kind == Kind::Supervision { (1.0 - ALARM_RESERVE) * MAX_DUTY_CYCLE } else { MAX_DUTY_CYCLE };
        let ack = if after <= limit {
            self.tx_log.push_back((t, air));
            Some(Ack::plain(id, f.counter).encode(&pairing.key))
        } else {
            None
        };
        Ok(Outcome { ack, events })
    }

    /// Periodic check for silent pendants.
    pub fn tick(&mut self, t: f64) -> Vec<ECallEvent> {
        self.now = t;
        let mut out = Vec::new();
        for (id, tr) in self.tracks.iter_mut() {
            if !tr.missing && t - tr.last_heard_t > MISSING_AFTER_S {
                tr.missing = true;
                let p = &self.pairings[id];
                out.push(ECallEvent::NotHeard { pendant: *id, resident: p.resident.clone(), last_heard_t: tr.last_heard_t, t });
            }
        }
        out
    }

    /// Pendants one receiver can supervise within the duty cycle (acknowledging every
    /// check-in), the alarm reserve kept.
    pub fn supervision_capacity() -> usize {
        let per_pendant = airtime_s(ACK_AIR_BYTES) * (DUTY_WINDOW_S / SUPERVISION_S);
        ((1.0 - ALARM_RESERVE) * MAX_DUTY_CYCLE * DUTY_WINDOW_S / per_pendant).floor() as usize
    }

    /// The acknowledgement of `pendant`'s frame `counter` carrying a carrier `correction`
    /// (frame.rs), under its key: what replaces `on_frame`'s plain ack when the radio's
    /// calibration (service::EcallService) decides one. Same length, so the airtime
    /// `on_frame` counted stands. None for a pendant not paired.
    pub fn ack_with_correction(&self, pendant: u32, counter: u32, correction: i16) -> Option<Vec<u8>> {
        self.pairings.get(&pendant).map(|p| Ack { pendant, counter, correction }.encode(&p.key))
    }

    /// The last counter accepted from `pendant` (0: none yet), None if it is not paired.
    pub fn last_counter(&self, pendant: u32) -> Option<u32> {
        self.tracks.get(&pendant).map(|t| t.last_counter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pendant::{Action, Pendant};
    use crate::radio::TxPower;

    fn pairing() -> Pairing {
        Pairing { pendant: 7, key: *b"pendant-key-0007", resident: "resident-1".into(), low_battery_volts: 2.6 }
    }

    #[test]
    fn a_press_raises_one_alarm_for_all_retries_and_the_ack_stops_the_pendant() {
        let mut rx = Receiver::new(vec![pairing()], 0.0);
        let mut p = Pendant::new(7, TxPower::Dbm10, 0, 0.0);
        let key = pairing().key;
        let mut alarms = 0;
        let acts = p.press(5.0);
        let Action::Transmit(f) = acts[1] else { panic!() };
        // The first attempt is lost, the second arrives twice (heard by the receiver, ack lost), the third is acked.
        for _ in 0..2 {
            let o = rx.on_frame(&f.encode(&key), -95.0, 6.0).unwrap();
            alarms += o.events.iter().filter(|e| matches!(e, ECallEvent::Pressed { .. })).count();
            assert!(o.ack.is_some());
        }
        let o = rx.on_frame(&f.encode(&key), -95.0, 7.0).unwrap();
        let ack = crate::frame::Ack::decode(&o.ack.unwrap(), &key).unwrap();
        assert_eq!(p.acked(ack.counter), vec![Action::Buzz(2)]);
        assert_eq!(alarms, 1, "retries of one press are one alarm");
    }

    #[test]
    fn replays_and_unknown_pendants_are_refused() {
        let mut rx = Receiver::new(vec![pairing()], 0.0);
        let key = pairing().key;
        let f = Frame { pendant: 7, counter: 5, kind: Kind::Alarm, battery: 200 };
        rx.on_frame(&f.encode(&key), -90.0, 1.0).unwrap();
        let old = Frame { counter: 4, ..f };
        assert!(matches!(rx.on_frame(&old.encode(&key), -90.0, 2.0), Err(Rejected::Replay { .. })));
        let stranger = Frame { pendant: 8, ..f };
        assert_eq!(rx.on_frame(&stranger.encode(&key), -90.0, 2.0), Err(Rejected::UnknownPendant(8)));
    }

    #[test]
    fn a_silent_pendant_is_reported_once_and_cleared_when_heard() {
        let mut rx = Receiver::new(vec![pairing()], 0.0);
        assert!(rx.tick(MISSING_AFTER_S - 1.0).is_empty());
        let e = rx.tick(MISSING_AFTER_S + 1.0);
        assert!(matches!(e[..], [ECallEvent::NotHeard { .. }]));
        assert!(rx.tick(MISSING_AFTER_S + 600.0).is_empty(), "reported once");
        let f = Frame { pendant: 7, counter: 1, kind: Kind::Supervision, battery: 200 };
        let o = rx.on_frame(&f.encode(&pairing().key), -100.0, MISSING_AFTER_S + 700.0).unwrap();
        assert!(o.events.iter().any(|e| matches!(e, ECallEvent::HeardAgain { .. })));
    }

    #[test]
    fn pairing_starts_only_that_pendants_track_afresh() {
        let a = pairing();
        let b = Pairing { pendant: 8, key: *b"pendant-key-0008", resident: "resident-2".into(), low_battery_volts: 2.6 };
        let mut rx = Receiver::new(vec![a.clone(), b.clone()], 0.0);
        // Both check in every supervision period from t = 100 s.
        for (i, t) in [100.0, 700.0, 1300.0, 1900.0, 2500.0].into_iter().enumerate() {
            for p in [&a, &b] {
                let f = Frame { pendant: p.pendant, counter: i as u32 + 1, kind: Kind::Supervision, battery: 200 };
                rx.on_frame(&f.encode(&p.key), -90.0, t).unwrap();
            }
        }
        assert!(rx.tick(3000.0).is_empty());
        let air = rx.duty_cycle(3000.0);
        let a2 = Pairing { key: *b"pendant-key-7new", ..a.clone() };
        rx.pair(a2.clone());
        assert_eq!(rx.counters(), BTreeMap::from([(7, 0), (8, 5)]), "only pendant 7's counter starts afresh");
        assert_eq!(rx.duty_cycle(3000.0), air, "the hour's airtime is kept");
        assert!(rx.tick(3100.0).is_empty(), "neither pendant reads not heard after the re-pairing");
        // Pendant 8 is silent from its last check-in at 2500 s; pendant 7 counts from its pairing at the latest time, 3000 s.
        let e = rx.tick(2500.0 + MISSING_AFTER_S + 1.0);
        assert!(matches!(e[..], [ECallEvent::NotHeard { pendant: 8, last_heard_t, .. }] if last_heard_t == 2500.0), "{e:?}");
        let e = rx.tick(3000.0 + MISSING_AFTER_S + 1.0);
        assert!(matches!(e[..], [ECallEvent::NotHeard { pendant: 7, last_heard_t, .. }] if last_heard_t == 3000.0), "{e:?}");
        // Under its new key pendant 7 starts again from counter 1; pendant 8's old counters stay refused.
        let t = 3000.0 + MISSING_AFTER_S + 10.0;
        let fresh = Frame { pendant: 7, counter: 1, kind: Kind::Supervision, battery: 200 };
        assert!(rx.on_frame(&fresh.encode(&a2.key), -90.0, t).is_ok());
        assert!(rx.on_frame(&Frame { counter: 6, ..fresh }.encode(&a.key), -90.0, t).is_err(), "the old key no longer verifies");
        let old8 = Frame { pendant: 8, counter: 4, kind: Kind::Supervision, battery: 200 };
        assert!(matches!(rx.on_frame(&old8.encode(&b.key), -90.0, t), Err(Rejected::Replay { pendant: 8, last: 5, .. })));
        // A pendant not paired before is added the same way.
        let c = Pairing { pendant: 11, key: *b"pendant-key-0011", resident: "resident-3".into(), low_battery_volts: 2.6 };
        let new11 = Frame { pendant: 11, counter: 1, kind: Kind::Supervision, battery: 200 };
        assert_eq!(rx.on_frame(&new11.encode(&c.key), -90.0, t), Err(Rejected::UnknownPendant(11)));
        rx.pair(c.clone());
        assert!(rx.on_frame(&new11.encode(&c.key), -90.0, t).is_ok());
    }

    #[test]
    fn a_pendant_reported_not_heard_stays_so_through_a_re_pairing_until_heard() {
        let a = pairing();
        let mut rx = Receiver::new(vec![a.clone()], 0.0);
        let e = rx.tick(MISSING_AFTER_S + 1.0);
        assert!(matches!(e[..], [ECallEvent::NotHeard { pendant: 7, .. }]), "{e:?}");
        // Staff re-pair it at the dock (a new key); the care side's alert is still open.
        let a2 = Pairing { key: *b"pendant-key-7new", ..a.clone() };
        rx.pair(a2.clone());
        assert_eq!(rx.counters(), BTreeMap::from([(7, 0)]));
        // No second "not heard", however long it stays silent: the first one is still open.
        assert!(rx.tick(MISSING_AFTER_S + 2.0).is_empty());
        assert!(rx.tick(3.0 * MISSING_AFTER_S).is_empty());
        // Its first frame under the new key is what closes the alert.
        let f = Frame { pendant: 7, counter: 1, kind: Kind::Supervision, battery: 200 };
        let o = rx.on_frame(&f.encode(&a2.key), -90.0, 3.0 * MISSING_AFTER_S + 5.0).unwrap();
        assert!(matches!(o.events[..], [ECallEvent::HeardAgain { pendant: 7, .. }]), "{:?}", o.events);
        // From then on it is supervised as any other pendant.
        assert!(rx.tick(3.0 * MISSING_AFTER_S + 5.0 + MISSING_AFTER_S - 1.0).is_empty());
        let e = rx.tick(3.0 * MISSING_AFTER_S + 5.0 + MISSING_AFTER_S + 1.0);
        assert!(matches!(e[..], [ECallEvent::NotHeard { pendant: 7, .. }]), "{e:?}");
    }

    #[test]
    fn one_receiver_can_supervise_the_wings_pendants_within_the_duty_cycle() {
        // 20 pendants (21.7 ms acks) with a quarter of the hour kept for alarms; the wing has 8.
        let n = Receiver::supervision_capacity();
        assert!((20..30).contains(&n), "{n}");
    }

    #[test]
    fn check_ins_cannot_spend_the_alarm_reserve() {
        // More pendants than one receiver can supervise, all checking in within the hour.
        let n = Receiver::supervision_capacity() as u32 + 5;
        let pairings: Vec<Pairing> =
            (1..=n).map(|i| Pairing { pendant: i, key: [i as u8; 16], resident: format!("r-{i}"), low_battery_volts: 2.6 }).collect();
        let mut rx = Receiver::new(pairings.clone(), 0.0);
        let mut acked = 0;
        for round in 0..6u32 {
            for p in &pairings {
                let f = Frame { pendant: p.pendant, counter: round + 1, kind: Kind::Supervision, battery: 200 };
                let t = 1.0 + round as f64 * SUPERVISION_S / 10.0 + p.pendant as f64 * 0.01;
                acked += rx.on_frame(&f.encode(&p.key), -90.0, t).unwrap().ack.is_some() as u32;
            }
        }
        assert!(acked < 6 * n, "some check-ins go unacknowledged");
        assert!(rx.duty_cycle(400.0) <= (1.0 - ALARM_RESERVE) * MAX_DUTY_CYCLE + 1e-12);
        // An alarm in the same hour is still acknowledged.
        let p = &pairings[0];
        let alarm = Frame { pendant: p.pendant, counter: 100, kind: Kind::Alarm, battery: 200 };
        assert!(rx.on_frame(&alarm.encode(&p.key), -90.0, 400.0).unwrap().ack.is_some());
        assert!(rx.duty_cycle(400.0) <= MAX_DUTY_CYCLE);
    }
}
