//! The carrier calibration end to end (ledger N-08): vigil-ecall's own pendant
//! state machine and receiver service, their real frames and AES-CCM acks, over a
//! link that decides reception from the FDTD map's path gain (the committed
//! extract, apartment 1 beside the bed) and the two carriers' difference
//! (link::attempt_success_at). The physics here is each unit's TCXO error and the
//! demodulator's reading of the offset (calibration::demmafc0_reading, with the
//! assumed noise); everything else is the product's code.

use vigil_ecall::calibration::{
    carrier_hz, demmafc0_reading, ppm_hz, DockResult, RadioSetting, DEMMAFC0_NOISE_LSB, DOCK_FRAMES, MAX_TOTAL_STEPS, PAIRING_RX_BW_HZ,
    PAIRING_RX_BW_SETTING,
};
use vigil_ecall::frame::{crc16, Ack, FrameError, ACK_BODY_BYTES};
use vigil_ecall::link::{attempt_success, attempt_success_at, repo_root, Channel, CHANNEL_EXTRACT, EXTRACT_WINDOWS};
use vigil_ecall::pendant::{Action, Pendant, GIVE_UP_S};
use vigil_ecall::radio::{inside_filter_of, TxPower};
use vigil_ecall::receiver::{ECallEvent, Pairing};
use vigil_ecall::service::{EcallNode, EcallRep, EcallReq, EcallService, ModemFrame, RadioReq};

const KEY: [u8; 16] = *b"pendant-key-0n08";
const ID: u32 = 0x0101_0001;
/// The resident's body between the pendant and the receiver [D, the coverage's worst case].
const BODY_LOSS_DB: f64 = 10.0;

/// A deterministic standard normal stream (splitmix64, Box-Muller).
struct Noise(u64);
impl Noise {
    fn u(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn normal(&mut self) -> f64 {
        let (a, b) = (self.u().max(1e-300), self.u());
        (-2.0 * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
    }
}

/// Apartment 1 beside the bed, standing: the received power from the FDTD maps of the
/// committed extract, the worse of the four door sets per cell (both interior-door states,
/// both polarisations: `DoorSets::per_cell_worse`). The link's level only: these tests check
/// the calibration, not the layout, which vigil-world's guard holds the maps to.
fn beside_the_bed_dbm() -> f64 {
    let (name, apt, [x, y], h) = EXTRACT_WINDOWS[0];
    let sets = Channel::load_extract_of_committed_runs(&repo_root().join(CHANNEL_EXTRACT)).unwrap_or_else(|e| panic!("{e}"));
    let worse = sets.per_cell_worse().unwrap_or_else(|e| panic!("{e}"));
    let map = worse.maps.iter().find(|m| m.apartment == apt).unwrap_or_else(|| panic!("the extract has no {apt}"));
    // The chest of a resident standing there facing south (vigil-world body_points: 0.10 m ahead).
    let pg = map.pg_db(h, x, y - 0.10).unwrap_or_else(|| panic!("({x}, {}) is outside the extract's window {name:?}", y - 0.10));
    TxPower::Dbm10.dbm() + pg - BODY_LOSS_DB
}

/// The air between one pendant and its receiver: each unit's reference error (ppm, ageing
/// at a rate), the receiver's correction as its modem runs it, and the RCU's clock.
struct Air {
    rx_dbm: f64,
    pendant_ppm: f64,
    pendant_ageing_ppm_per_s: f64,
    receiver_ppm: f64,
    receiver_ageing_ppm_per_s: f64,
    /// The setting the modem runs on (the bridge hands it every `Radio` the service returns).
    radio: RadioSetting,
    noise: Noise,
}

impl Air {
    fn new(pendant_ppm: f64, receiver_ppm: f64) -> Air {
        Air {
            rx_dbm: beside_the_bed_dbm(),
            pendant_ppm,
            pendant_ageing_ppm_per_s: 0.0,
            receiver_ppm,
            receiver_ageing_ppm_per_s: 0.0,
            radio: RadioSetting::default(),
            noise: Noise(0x0E08),
        }
    }

    /// The pendant's carrier minus the receiver's at `t`, Hz.
    fn offset_hz(&self, pendant: &Pendant, t: f64) -> f64 {
        carrier_hz(pendant.carrier_correction(), self.pendant_ppm + self.pendant_ageing_ppm_per_s * t)
            - carrier_hz(self.radio.correction_steps as i32, self.receiver_ppm + self.receiver_ageing_ppm_per_s * t)
    }

    /// The receiver's carrier against the nominal at `t`, Hz.
    fn receiver_error_hz(&self, t: f64) -> f64 {
        carrier_hz(self.radio.correction_steps as i32, self.receiver_ppm + self.receiver_ageing_ppm_per_s * t) - carrier_hz(0, 0.0)
    }

    /// Whether a frame (and the ack back, the same channel by reciprocity) gets through at `t`:
    /// the product's link model with the carriers' difference; at the dock, the wide filter.
    fn heard(&self, pendant: &Pendant, t: f64) -> bool {
        let df = self.offset_hz(pendant, t);
        if self.radio.rx_bw == PAIRING_RX_BW_SETTING {
            inside_filter_of(df, PAIRING_RX_BW_HZ) && attempt_success(&[self.rx_dbm]) >= 0.999
        } else {
            attempt_success_at(&[(self.rx_dbm, df)]) >= 0.999
        }
    }

    /// The modem's stamp of a packet ending at true time `t`: its ms clock runs from the receiver's TCXO.
    fn rx_ms(&self, t: f64) -> u32 {
        ((t * (1.0 + (self.receiver_ppm + self.receiver_ageing_ppm_per_s * t / 2.0) * 1e-6)) * 1000.0).floor() as u64 as u32
    }
}

/// What one transmission came to.
#[derive(Debug, Default)]
struct Sent {
    heard: bool,
    acked: bool,
    correction: i16,
    events: Vec<ECallEvent>,
    retuned: bool,
}

/// The pendant transmits `frame` at `t`: over the air to the service, and its ack back.
fn transmit(air: &mut Air, svc: &mut EcallService, p: &mut Pendant, bytes: Vec<u8>, t: f64) -> (Sent, Vec<Action>) {
    let mut out = Sent::default();
    if !air.heard(p, t) {
        return (out, Vec::new());
    }
    out.heard = true;
    let demmafc0 = Some(demmafc0_reading(air.offset_hz(p, t), DEMMAFC0_NOISE_LSB * air.noise.normal()));
    let rep = svc.handle(EcallReq::Heard(ModemFrame { bytes, rssi_dbm: air.rx_dbm as f32, t, rx_ms: air.rx_ms(t), demmafc0 }));
    let EcallRep::Heard { ack, events, radio } = rep else { return (out, Vec::new()) };
    out.events = events;
    let mut acts = Vec::new();
    if let Some(a) = ack {
        let ack = Ack::decode(&a, &KEY).expect("an ack the pendant's key verifies");
        out.acked = true;
        out.correction = ack.correction;
        acts = p.on_ack(&ack);
    }
    if let Some(s) = radio {
        air.radio = s;
        out.retuned = true;
    }
    (out, acts)
}

fn service() -> EcallService {
    let pairing = Pairing { pendant: ID, key: KEY, resident: "resident-1".into(), low_battery_volts: 2.6 };
    EcallService::from(EcallNode::new(vec![pairing], 0.0))
}

/// Run the pendant's schedule (check-ins, retries) from `t0` to `t1`, every action over the air.
fn run(air: &mut Air, svc: &mut EcallService, p: &mut Pendant, t0: f64, t1: f64, mut each: impl FnMut(&Air, &Pendant, f64, &Sent)) {
    let mut t = t0;
    loop {
        t = p.next_wake().max(t);
        if t > t1 {
            break;
        }
        for a in p.tick(t) {
            if let Action::Transmit(f) = a {
                let (s, _) = transmit(air, svc, p, f.encode(&KEY), t);
                each(air, p, t, &s);
            }
        }
    }
}

/// Pairing at the dock from `t0`: the modem on the wide filter, the pendant's next
/// `DOCK_FRAMES` check-ins measured, the correction written into the pendant with its key
/// (rounds while the reading saturates). Returns the result and the time it ended.
fn dock(air: &mut Air, svc: &mut EcallService, p: &mut Pendant, t0: f64) -> (DockResult, f64) {
    let mut t = t0;
    for _ in 0..3 {
        let start = RadioReq::DockStart { pendant: ID, applied_steps: p.carrier_correction(), t };
        let EcallRep::Radio(wide) = svc.handle(EcallReq::Radio(start)) else { panic!() };
        assert_eq!(wide.rx_bw, PAIRING_RX_BW_SETTING);
        air.radio = wide;
        let mut n = 0;
        while n < DOCK_FRAMES {
            t = p.next_wake().max(t);
            for a in p.tick(t) {
                if let Action::Transmit(f) = a {
                    let (s, _) = transmit(air, svc, p, f.encode(&KEY), t);
                    assert!(s.heard, "the wide filter hears the pendant at {:.0} Hz", air.offset_hz(p, t));
                    assert_eq!(s.correction, 0, "no tracking correction while the dock measures");
                    n += 1;
                }
            }
        }
        let EcallRep::Docked { result: Some(r), radio } = svc.handle(EcallReq::Radio(RadioReq::DockFinish { pendant: ID, t })) else { panic!() };
        assert_eq!(radio.rx_bw, 0, "back on the PHY's own filter");
        air.radio = radio;
        p.set_carrier_correction(r.correction_steps);
        if !r.saturated {
            return (r, t);
        }
    }
    panic!("the dock did not converge")
}

#[test]
fn a_pendant_at_plus_2_ppm_decodes_after_calibration_and_fails_without_it() {
    // The receiver on its nominal carrier; the pendant's TCXO 2 ppm fast (1738 Hz), beside the bed.
    let mut air = Air::new(2.0, 0.0);
    assert!(air.rx_dbm > -60.0, "beside the bed the power is not the limit: {:.1} dBm", air.rx_dbm);
    let mut svc = service();
    let mut p = Pendant::new(ID, TxPower::Dbm10, 0, 0.0);
    // Without calibration: every attempt of the press is outside the 17.1 kHz filter.
    let acts = p.press(10.0);
    let mut attempts = 0;
    let mut t = 10.0;
    let mut pressed = false;
    let mut gave_up = false;
    let mut pending: Vec<Action> = acts;
    while !gave_up && t < 10.0 + GIVE_UP_S + 60.0 {
        for a in std::mem::take(&mut pending) {
            match a {
                Action::Transmit(f) => {
                    attempts += 1;
                    let (s, acts) = transmit(&mut air, &mut svc, &mut p, f.encode(&KEY), t);
                    assert!(!s.heard);
                    pressed |= s.events.iter().any(|e| matches!(e, ECallEvent::Pressed { .. }));
                    pending.extend(acts);
                }
                Action::GaveUp(_) => gave_up = true,
                _ => {}
            }
        }
        t = p.next_wake();
        pending.extend(p.tick(t));
    }
    assert!(gave_up && !pressed && attempts > 20, "{attempts} attempts, never heard, gave up after 10 min");
    assert!((air.offset_hz(&p, t) - 1738.4).abs() < 1.0);

    // At the dock: the wide filter hears it, the receiver measures it, the dock writes the correction.
    let (r, t) = dock(&mut air, &mut svc, &mut p, t);
    assert!(!r.saturated && (r.offset_hz - 1738.4).abs() < 40.0, "{r:?}");
    assert!(air.offset_hz(&p, t).abs() < 40.0, "{:.1} Hz after the dock", air.offset_hz(&p, t));

    // The same press now: heard on its first transmission, acknowledged, the alarm raised.
    let acts = p.press(t + 10.0);
    let Action::Transmit(f) = acts[1] else { panic!() };
    let (s, acts) = transmit(&mut air, &mut svc, &mut p, f.encode(&KEY), t + 10.0);
    assert!(s.heard && s.acked, "{s:?}");
    assert!(s.events.iter().any(|e| matches!(e, ECallEvent::Pressed { .. })));
    assert_eq!(acts, vec![Action::Buzz(2)], "the wearer feels the carer was alerted");
}

#[test]
fn a_forged_or_replayed_ack_correction_is_refused() {
    let mut air = Air::new(0.0, 0.0);
    air.radio = RadioSetting::default();
    let mut svc = service();
    let mut p = Pendant::new(ID, TxPower::Dbm10, 0, 0.0);
    // The pendant reads 600 Hz high (its dock residual and some ageing, say): eight check-ins
    // in, the receiver's ack carries a correction.
    air.pendant_ppm = ppm_hz(0.0) + 600.0 / ppm_hz(1.0);
    let mut genuine = None;
    run(&mut air, &mut svc, &mut p, 0.0, 9.0 * 600.0, |_, _, _, s| {
        if s.correction != 0 {
            genuine = Some(s.correction);
        }
    });
    let step = genuine.expect("a correction was sent");
    let after = p.carrier_correction();
    assert_eq!(after, step as i32, "the pendant took it");
    // The next check-in's ack, captured on air and rewritten by someone without the key (the
    // correction and a recomputed CRC): the MIC refuses it, so the pendant never sees it.
    let t = p.next_wake();
    let Action::Transmit(f) = p.tick(t)[0] else { panic!() };
    let rep = svc.handle(EcallReq::Heard(ModemFrame { bytes: f.encode(&KEY), rssi_dbm: -60.0, t, rx_ms: air.rx_ms(t), demmafc0: Some(0) }));
    let EcallRep::Heard { ack: Some(mut bytes), .. } = rep else { panic!() };
    bytes[10..12].copy_from_slice(&(-32i16).to_be_bytes());
    let c = crc16(&bytes[..ACK_BODY_BYTES - 2]);
    bytes[ACK_BODY_BYTES - 2..].copy_from_slice(&c.to_be_bytes());
    assert_eq!(Ack::decode(&bytes, &KEY), Err(FrameError::Mic));
    assert_eq!(p.carrier_correction(), after);
    // A genuine correction ack recorded earlier and replayed into a later listen window: its
    // MIC verifies, but it is not the ack of the frame just sent, so the pendant ignores it.
    let replay = Ack { pendant: ID, counter: f.counter - 3, correction: -32 };
    let t = p.next_wake();
    let _ = p.tick(t);
    assert!(p.on_ack(&replay).is_empty());
    assert_eq!(p.carrier_correction(), after);
    // Even a correction that passed the MIC by chance moves the carrier one clamped step at most.
    let t = p.next_wake();
    let Action::Transmit(g) = p.tick(t)[0] else { panic!() };
    assert_eq!(p.on_ack(&Ack { pendant: ID, counter: g.counter, correction: i16::MIN }), vec![Action::Retune(after - 32)]);
    assert!((-MAX_TOTAL_STEPS..=MAX_TOTAL_STEPS).contains(&p.carrier_correction()));
}

#[test]
fn the_tracking_converges_under_ageing_and_after_days_without_acks() {
    // A pendant 1 kHz above its receiver after an old dock calibration, ageing at 10x the
    // TG2016SMN's first-year limit (15 ppm a year, 35.7 Hz a day) so the loop must act often.
    let mut air = Air::new(1000.0 / ppm_hz(1.0), 0.0);
    air.pendant_ageing_ppm_per_s = 15.0 / (365.25 * 86400.0);
    let mut svc = service();
    let mut p = Pendant::new(ID, TxPower::Dbm10, 0, 0.0);
    let mut worst_after_day2: f64 = 0.0;
    let mut unheard = 0;
    run(&mut air, &mut svc, &mut p, 0.0, 20.0 * 86400.0, |air, p, t, s| {
        unheard += !s.heard as u32;
        if t > 2.0 * 86400.0 {
            worst_after_day2 = worst_after_day2.max(air.offset_hz(p, t).abs());
        }
    });
    assert_eq!(unheard, 0);
    assert!(worst_after_day2 < 120.0, "{worst_after_day2:.1} Hz");
    let corrections = svc.tracker(ID).map(|t| t.corrections).unwrap_or(0);
    assert!(corrections >= 5, "{corrections}");

    // Acks lost for 3 days (the receiver hears the check-ins; the acks never arrive): the
    // pendant keeps its correction and drifts only by its own ageing.
    let kept = p.carrier_correction();
    let start = air.offset_hz(&p, 20.0 * 86400.0);
    let mut t = 20.0 * 86400.0;
    while t < 23.0 * 86400.0 {
        t = p.next_wake();
        for a in p.tick(t) {
            if let Action::Transmit(f) = a {
                let rep = svc.handle(EcallReq::Heard(ModemFrame {
                    bytes: f.encode(&KEY),
                    rssi_dbm: -60.0,
                    t,
                    rx_ms: air.rx_ms(t),
                    demmafc0: Some(demmafc0_reading(air.offset_hz(&p, t), 0.0)),
                }));
                assert!(matches!(rep, EcallRep::Heard { .. }));
            }
        }
    }
    assert_eq!(p.carrier_correction(), kept, "no ack, no change");
    let drift = air.offset_hz(&p, t) - start;
    assert!((drift - 3.0 * 35.7).abs() < 5.0, "{drift:.1} Hz in 3 days");
    // Acks back: within the hold-off and a few check-ins the pair is in again.
    let mut worst_last_day: f64 = 0.0;
    run(&mut air, &mut svc, &mut p, t, t + 3.0 * 86400.0, |air, p, tt, s| {
        assert!(s.heard);
        if tt > t + 2.0 * 86400.0 {
            worst_last_day = worst_last_day.max(air.offset_hz(p, tt).abs());
        }
    });
    assert!(worst_last_day < 120.0, "{worst_last_day:.1} Hz");
}

#[test]
fn the_receiver_disciplines_itself_and_its_pendant_follows_inside_the_filter() {
    // The receiver's TCXO 1.2 ppm fast (1043 Hz), no factory record kept; the pendant docked
    // to it, so the pair starts together and the receiver alone is off ETSI's nominal.
    let mut air = Air::new(0.0, 1.2);
    let mut svc = service();
    let mut p = Pendant::new(ID, TxPower::Dbm10, 0, 0.0);
    let (_, t) = dock(&mut air, &mut svc, &mut p, 0.0);
    assert!(air.offset_hz(&p, t).abs() < 40.0);
    let start_error = air.receiver_error_hz(t);
    assert!((start_error - 1043.1).abs() < 1.0);
    // No reference yet: the receiver holds its correction whatever its stamps say.
    run(&mut air, &mut svc, &mut p, t, 86400.0, |_, _, _, s| assert!(!s.retuned));
    // The RCU's clock is NTP-synchronised: the discipline moves the receiver 2 steps per 6 h
    // toward the nominal, and the pendant's tracking follows it, every check-in heard.
    let EcallRep::Radio(_) = svc.handle(EcallReq::Radio(RadioReq::Reference { synchronised: true, t: 86400.0 })) else { panic!() };
    let mut retunes = 0;
    let mut worst_pair: f64 = 0.0;
    run(&mut air, &mut svc, &mut p, 86400.0, 14.0 * 86400.0, |air, p, t, s| {
        assert!(s.heard, "t = {t:.0} s, pair {:.0} Hz", air.offset_hz(p, t));
        retunes += s.retuned as u32;
        worst_pair = worst_pair.max(air.offset_hz(p, t).abs());
    });
    let end = air.receiver_error_hz(14.0 * 86400.0);
    assert!(end.abs() < ppm_hz(0.05), "the receiver ends {end:.1} Hz off nominal");
    assert!(retunes >= 30, "{retunes} retunes");
    assert!(worst_pair < 150.0, "the pendant followed within {worst_pair:.1} Hz");
    let pendant_error = carrier_hz(p.carrier_correction(), 0.0) - carrier_hz(0, 0.0);
    assert!(pendant_error.abs() < ppm_hz(0.2), "and the pendant with it: {pendant_error:.1} Hz");
    // The reference is lost for 5 days: holdover, no retune; back: a fresh window, no jump.
    let held = svc.discipline().applied_steps;
    svc.handle(EcallReq::Radio(RadioReq::Reference { synchronised: false, t: 14.0 * 86400.0 }));
    run(&mut air, &mut svc, &mut p, 14.0 * 86400.0, 19.0 * 86400.0, |_, _, _, s| assert!(!s.retuned));
    assert_eq!(svc.discipline().applied_steps, held);
    svc.handle(EcallReq::Radio(RadioReq::Reference { synchronised: true, t: 19.0 * 86400.0 }));
    run(&mut air, &mut svc, &mut p, 19.0 * 86400.0, 22.0 * 86400.0, |_, _, _, s| assert!(s.heard));
    assert!((svc.discipline().applied_steps - held).abs() <= 2, "it resumes where it held");
    // A modem reset: the service hands back the setting the modem must take.
    let EcallRep::Radio(s) = svc.handle(EcallReq::Radio(RadioReq::ModemReset { t: 22.0 * 86400.0 })) else { panic!() };
    assert_eq!(s.correction_steps as i32, svc.discipline().applied_steps);
}
