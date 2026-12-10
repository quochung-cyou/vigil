//! Test vectors shared with the CC1312R firmware (code/firmware/ecall/).
//!
//! The Rust code is the reference: these functions run it and write what it
//! does as plain text. The firmware's host tests read the same files and
//! must reproduce every line, and `vectors_match_the_committed_files` fails
//! when the Rust code and the committed files drift apart. So each side
//! checks the other.
//!
//! Format: one record per line, fields separated by one space, numbers in
//! decimal, byte strings in lower-case hex; `#` starts a comment line.
//!
//!   vigil_ecall_vectors --out code/firmware/ecall/vectors     write
//!   vigil_ecall_vectors --check code/firmware/ecall/vectors   compare, exit 1 on a difference

use crate::calibration::{apply_correction, carrier_word, MAX_STEP_PER_ACK, MAX_TOTAL_STEPS};
use crate::frame::{crc16, Ack, Frame, FrameError, Kind, ACK_BODY_BYTES, BODY_BYTES};
use crate::modem::{Message, Refusal};
use crate::pendant::{Action, Pendant};
use crate::radio::TxPower;
use aes::cipher::BlockEncrypt;
use aes::Aes128;
use ccm::aead::{AeadInPlace, KeyInit};
use ccm::consts::{U13, U4};
use ccm::Ccm;
use std::fmt::Write as _;

pub const FILES: [&str; 4] = ["frames.txt", "pendant.txt", "modem.txt", "radio.txt"];

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A deterministic byte stream for the inputs (splitmix64), so the vectors never change by chance.
struct Bytes(u64);

impl Bytes {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn fill(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
    fn key(&mut self) -> [u8; 16] {
        self.fill(16).try_into().unwrap()
    }
}

/// AES-128 blocks, CCM tags (4-byte, 13-byte nonce, no payload), frames, acks and refusals.
pub fn frames() -> String {
    let mut s = String::from("# vigil_ecall_vectors: AES-128, CCM tags and frames (vigil-ecall frame.rs). Do not edit by hand.\n");
    s += "# crc16 <data> <crc>: CRC-16/CCITT-FALSE\n";
    for data in [&b"123456789"[..], &[], &[0x00], &[0xFF; 17]] {
        let _ = writeln!(s, "crc16 {} {:04x}", if data.is_empty() { "-".into() } else { hex(data) }, crc16(data));
    }
    s += "# aes <key> <plaintext> <ciphertext>: FIPS 197 AES-128, one block (the first is FIPS 197 Appendix C.1)\n";
    let mut r = Bytes(0x5643_414C_4C31);
    let mut blocks = vec![((0u8..16).collect::<Vec<_>>(), (0u8..16).map(|i| i * 0x11).collect::<Vec<_>>())];
    for _ in 0..8 {
        blocks.push((r.fill(16), r.fill(16)));
    }
    for (k, p) in blocks {
        let aes = Aes128::new_from_slice(&k).unwrap();
        let mut b = aes::Block::clone_from_slice(&p);
        aes.encrypt_block(&mut b);
        let _ = writeln!(s, "aes {} {} {}", hex(&k), hex(&p), hex(&b));
    }
    s += "# ccm <key> <nonce> <aad> <tag>: NIST SP 800-38C, 13-byte nonce, 4-byte tag, no payload\n";
    for aad_len in [0usize, 1, 8, 10, 13, 14, 15, 16, 17, 30, 31, 32, 33, 48] {
        let k = r.key();
        let n = r.fill(13);
        let a = r.fill(aad_len);
        let aead = Ccm::<Aes128, U4, U13>::new((&k).into());
        let mut empty: [u8; 0] = [];
        let t = aead.encrypt_in_place_detached(ccm::aead::generic_array::GenericArray::from_slice(&n), &a, &mut empty).unwrap();
        let _ = writeln!(s, "ccm {} {} {} {}", hex(&k), hex(&n), if a.is_empty() { "-".into() } else { hex(&a) }, hex(&t));
    }
    s += "# frame <key> <pendant> <counter> <kind> <battery> <body>: Frame::encode, bytes after the sync word\n";
    let mut cases = vec![(*b"pendant-key-0001", 0x0101_0001u32, 42u32, Kind::Alarm, 195u8)];
    for (i, kind) in [Kind::Alarm, Kind::Cancel, Kind::Supervision].into_iter().enumerate() {
        for counter in [1u32, 0x00C0_DBC0, u32::MAX] {
            cases.push((r.key(), r.next() as u32, counter, kind, ((i * 100) as u8).wrapping_add(counter as u8)));
        }
    }
    for (k, p, c, kind, b) in &cases {
        let f = Frame { pendant: *p, counter: *c, kind: *kind, battery: *b };
        let _ = writeln!(s, "frame {} {} {} {} {} {}", hex(k), p, c, *kind as u8, b, hex(&f.encode(k)));
    }
    s += "# ack <key> <pendant> <counter> <correction> <body>: Ack::encode, layout version 1 (frame.rs)\n";
    let corrections = [0i16, 1, -1, 32, -114, 0x00C0, -0x2425, i16::MAX, i16::MIN, 0x7EDB];
    for (i, (k, p, c, _, _)) in cases.iter().enumerate() {
        let a = Ack { pendant: *p, counter: *c, correction: corrections[i % corrections.len()] };
        let _ = writeln!(s, "ack {} {} {} {} {}", hex(k), p, c, a.correction, hex(&a.encode(k)));
    }
    s += "# bad <frame|ack> <key> <body> <error>: decode must refuse with this error\n";
    let (k, p, c, kind, b) = cases[0];
    let good = Frame { pendant: p, counter: c, kind, battery: b }.encode(&k);
    let refit = |mut v: Vec<u8>| {
        let n = v.len();
        let crc = crc16(&v[..n - 2]);
        v[n - 2..].copy_from_slice(&crc.to_be_bytes());
        v
    };
    let mut bad: Vec<(&str, Vec<u8>)> = Vec::new();
    bad.push(("frame", good[..BODY_BYTES - 1].to_vec()));
    bad.push(("frame", refit({ let mut v = good.clone(); v[0] = 13; v })));
    bad.push(("frame", { let mut v = good.clone(); v[4] ^= 0x01; v }));
    bad.push(("frame", refit({ let mut v = good.clone(); v[9] = Kind::Cancel as u8; v })));
    bad.push(("frame", refit({ let mut v = good.clone(); v[12] ^= 0x80; v })));
    bad.push(("frame", refit({ let mut v = good.clone(); v[10] = 0; v })));
    let ack = Ack { pendant: p, counter: c, correction: -114 }.encode(&k);
    bad.push(("ack", ack[..ACK_BODY_BYTES - 1].to_vec()));
    bad.push(("ack", refit({ let mut v = ack.clone(); v[0] = 14; v })));
    bad.push(("ack", { let mut v = ack.clone(); v[6] ^= 0x10; v }));
    bad.push(("ack", refit({ let mut v = ack.clone(); v[8] ^= 0x01; v })));
    // A forged correction (any CRC is easy to recompute; the MIC is not), and noise on it.
    for forged in [32i16, -32, 0, i16::MAX] {
        bad.push(("ack", refit({ let mut v = ack.clone(); v[10..12].copy_from_slice(&forged.to_be_bytes()); v })));
    }
    bad.push(("ack", { let mut v = ack.clone(); v[11] ^= 0x04; v }));
    bad.push(("ack", refit({ let mut v = ack.clone(); v[9] = 2; v })));
    for (what, v) in bad {
        let e = if what == "frame" { Frame::decode(&v, &k).err() } else { Ack::decode(&v, &k).err() };
        let e = e.expect("a refused input");
        let _ = writeln!(s, "bad {what} {} {} {}", hex(&k), hex(&v), error_name(e));
    }
    // An ack of another layout version whose MIC is right (only the key's holder could make it):
    // decode still refuses it.
    let mut v = ack.clone();
    v[9] = 2;
    let aead = Ccm::<Aes128, U4, U13>::new((&k).into());
    let mut nonce = [0u8; 13];
    nonce[..4].copy_from_slice(&p.to_be_bytes());
    nonce[4..8].copy_from_slice(&c.to_be_bytes());
    nonce[8] = 1;
    let mut empty: [u8; 0] = [];
    let t = aead.encrypt_in_place_detached((&nonce).into(), &v[1..12], &mut empty).unwrap();
    v[12..16].copy_from_slice(&t);
    let v = refit(v);
    assert_eq!(Ack::decode(&v, &k), Err(FrameError::Version));
    let _ = writeln!(s, "bad ack {} {} version", hex(&k), hex(&v));
    // A frame with an unknown kind whose MIC is right: the MIC covers the kind byte, so only a
    // pendant with the key could send it; decode still refuses it.
    let mut v = good.clone();
    v[9] = 9;
    let aead = Ccm::<Aes128, U4, U13>::new((&k).into());
    let mut nonce = [0u8; 13];
    nonce[..4].copy_from_slice(&p.to_be_bytes());
    nonce[4..8].copy_from_slice(&c.to_be_bytes());
    let mut empty: [u8; 0] = [];
    let t = aead.encrypt_in_place_detached((&nonce).into(), &v[1..11], &mut empty).unwrap();
    v[11..15].copy_from_slice(&t);
    let v = refit(v);
    assert_eq!(Frame::decode(&v, &k), Err(FrameError::Kind));
    let _ = writeln!(s, "bad frame {} {} kind", hex(&k), hex(&v));
    s
}

fn error_name(e: FrameError) -> &'static str {
    match e {
        FrameError::Length => "length",
        FrameError::Crc => "crc",
        FrameError::Mic => "mic",
        FrameError::Kind => "kind",
        FrameError::Version => "version",
    }
}

/// The pendant state machine through presses, retries, acknowledgements, a cancel,
/// supervision and giving up. Times are whole milliseconds.
pub fn pendant() -> String {
    let mut s = String::from("# vigil_ecall_vectors: the pendant state machine (vigil-ecall pendant.rs). Do not edit by hand.\n");
    s += "# pendant <id> <counter from flash> <t0 ms> <cell mV> <carrier steps from flash>; then inputs\n";
    s += "# (press|cancel|tick <t ms>, ack <pendant> <counter> <correction>: an ack whose MIC verified)\n";
    s += "# each followed by the expected outputs: > retune <total steps> | > buzz <n> | > tx <counter> <kind> <battery>\n";
    s += "# | > gaveup <counter>, then > next <ms>\n";
    let ms = |t: f64| (t * 1000.0).round() as u64;
    let emit = |s: &mut String, p: &Pendant, acts: &[Action]| {
        for a in acts {
            let _ = match a {
                Action::Buzz(n) => writeln!(s, "> buzz {n}"),
                Action::Transmit(f) => writeln!(s, "> tx {} {} {}", f.counter, f.kind as u8, f.battery),
                Action::GaveUp(f) => writeln!(s, "> gaveup {}", f.counter),
                Action::Retune(total) => writeln!(s, "> retune {total}"),
            };
        }
        let _ = writeln!(s, "> next {}", ms(p.next_wake()));
    };
    let ack = |s: &mut String, p: &mut Pendant, pendant: u32, counter: u32, correction: i16| {
        let _ = writeln!(s, "ack {pendant} {counter} {correction}");
        p.on_ack(&Ack { pendant, counter, correction })
    };
    for (id, counter0, cell_mv, steps0) in [(7u32, 100u32, 3000u32, 0i32), (0x0101_0001, 0, 2550, -114), (0xFFFF_FFF0, u32::MAX - 2, 3300, 440)] {
        let t0 = 0.0;
        let mut p = Pendant::new(id, TxPower::Dbm10, counter0, t0);
        p.cell_volts = cell_mv as f64 / 1000.0;
        p.set_carrier_correction(steps0);
        let _ = writeln!(s, "pendant {id} {counter0} {} {cell_mv} {steps0}", ms(t0));
        // A press, its burst and slow retries, then the acknowledgement.
        let a = p.press(10.0);
        let _ = writeln!(s, "press {}", ms(10.0));
        emit(&mut s, &p, &a);
        for _ in 0..8 {
            let t = p.next_wake();
            let a = p.tick(t);
            let _ = writeln!(s, "tick {}", ms(t));
            emit(&mut s, &p, &a);
        }
        let c = p.counter();
        // Acks for a counter not sent, and from another pendant's id: ignored, corrections and all.
        let a = ack(&mut s, &mut p, id, c.wrapping_add(1), 5);
        emit(&mut s, &p, &a);
        let a = ack(&mut s, &mut p, id ^ 1, c, 5);
        emit(&mut s, &p, &a);
        // The alarm's ack, with a correction past the per-ack clamp.
        let a = ack(&mut s, &mut p, id, c, 1000);
        emit(&mut s, &p, &a);
        // Two check-ins: the first's ack corrects (once, even if heard twice), the second's is plain.
        for (i, correction) in [-7i16, 0].into_iter().enumerate() {
            let t = p.next_wake();
            let a = p.tick(t);
            let _ = writeln!(s, "tick {}", ms(t));
            emit(&mut s, &p, &a);
            let c = p.counter();
            for _ in 0..(2 - i) {
                let a = ack(&mut s, &mut p, id, c, correction);
                emit(&mut s, &p, &a);
            }
        }
        // A recorded ack of an earlier check-in, replayed after the next one: ignored.
        let t = p.next_wake();
        let a = p.tick(t);
        let _ = writeln!(s, "tick {}", ms(t));
        emit(&mut s, &p, &a);
        let earlier = p.counter().wrapping_sub(1);
        let a = ack(&mut s, &mut p, id, earlier, -7);
        emit(&mut s, &p, &a);
        // A press and a cancel 2 s later; the cancel is acknowledged on its third attempt.
        let t1 = p.next_wake() - 100.0;
        let a = p.press(t1);
        let _ = writeln!(s, "press {}", ms(t1));
        emit(&mut s, &p, &a);
        let a = p.hold_cancel(t1 + 2.0);
        let _ = writeln!(s, "cancel {}", ms(t1 + 2.0));
        emit(&mut s, &p, &a);
        for _ in 0..2 {
            let t = p.next_wake();
            let a = p.tick(t);
            let _ = writeln!(s, "tick {}", ms(t));
            emit(&mut s, &p, &a);
        }
        let c = p.counter();
        let a = ack(&mut s, &mut p, id, c, 25);
        emit(&mut s, &p, &a);
        // A press nobody acknowledges: retries until it gives up after 10 minutes.
        let t2 = p.next_wake() - 50.0;
        let a = p.press(t2);
        let _ = writeln!(s, "press {}", ms(t2));
        emit(&mut s, &p, &a);
        loop {
            let t = p.next_wake();
            let a = p.tick(t);
            let _ = writeln!(s, "tick {}", ms(t));
            emit(&mut s, &p, &a);
            if a.iter().any(|x| matches!(x, Action::GaveUp(_))) {
                break;
            }
        }
        let t = p.next_wake();
        let a = p.tick(t);
        let _ = writeln!(s, "tick {}", ms(t));
        emit(&mut s, &p, &a);
        s += "end\n";
    }
    s
}

/// Messages on the UART between the Pi and the modem, as SLIP frames.
pub fn modem() -> String {
    let mut s = String::from("# vigil_ecall_vectors: the Pi-modem link (vigil-ecall modem.rs). Do not edit by hand.\n");
    s += "# hello <protocol> <wire> | rxframe <rx ms> <rssi dBm> <body> <wire> | txack <tag> <rx ms> <body> <wire>\n";
    s += "# | txdone <tag> <duty ms> <wire> | txrefused <tag> <reason> <wire>\n";
    s += "# | rxframeafc <rx ms> <rssi dBm> <demmafc0> <body> <wire> | radio <correction> <rx bw> <wire> | radioset <correction> <rx bw> <wire>\n";
    s += "# <wire> is the SLIP frame with both ENDs\n";
    let k = *b"pendant-key-0001";
    let f = Frame { pendant: 0x0101_0001, counter: 42, kind: Kind::Alarm, battery: 195 }.encode(&k);
    let a = Ack { pendant: 0x0101_0001, counter: 42, correction: -27 }.encode(&k);
    let msgs = vec![
        Message::Hello { protocol: crate::modem::PROTOCOL },
        Message::RxFrame { rx_ms: 1_234_567, rssi_dbm: -97, body: f.clone() },
        Message::RxFrame { rx_ms: 0xC0DB_C0DB, rssi_dbm: -64, body: vec![0x0E, 0xC0, 0xDB, 0xDC, 0xDD, 0xC0, 0xC0] },
        Message::RxFrame { rx_ms: 0, rssi_dbm: 127, body: vec![] },
        Message::TxAck { tag: 0, rx_ms: 1_234_567, body: a.clone() },
        Message::TxAck { tag: 0xC0, rx_ms: u32::MAX, body: vec![0xDB; 3] },
        Message::TxDone { tag: 0, duty_ms: 19 },
        Message::TxDone { tag: 0xDB, duty_ms: 3_600 },
        Message::TxRefused { tag: 1, reason: Refusal::Late },
        Message::TxRefused { tag: 2, reason: Refusal::DutyCycle },
        Message::TxRefused { tag: 3, reason: Refusal::Busy },
        Message::TxRefused { tag: 4, reason: Refusal::Malformed },
        Message::RxFrameAfc { rx_ms: 1_234_890, rssi_dbm: -97, demmafc0: -27, body: f.clone() },
        Message::RxFrameAfc { rx_ms: 0xDBC0_C0DB, rssi_dbm: -64, demmafc0: -64, body: vec![0xDB, 0xC0] },
        Message::RxFrameAfc { rx_ms: 0, rssi_dbm: 0, demmafc0: 127, body: vec![] },
        Message::Radio { correction_steps: -114, rx_bw: 0 },
        Message::Radio { correction_steps: -0x3F25, rx_bw: crate::calibration::PAIRING_RX_BW_SETTING },
        Message::Radio { correction_steps: 0x00C0, rx_bw: 0xDB },
        Message::RadioSet { correction_steps: i16::MIN, rx_bw: 0 },
        Message::RadioSet { correction_steps: 0x7FDB, rx_bw: 0xC0 },
    ];
    let hx = |b: &[u8]| if b.is_empty() { "-".to_string() } else { hex(b) };
    for m in msgs {
        let w = hex(&m.encode());
        let _ = match m {
            Message::Hello { protocol } => writeln!(s, "hello {protocol} {w}"),
            Message::RxFrame { rx_ms, rssi_dbm, body } => writeln!(s, "rxframe {rx_ms} {rssi_dbm} {} {w}", hx(&body)),
            Message::TxAck { tag, rx_ms, body } => writeln!(s, "txack {tag} {rx_ms} {} {w}", hx(&body)),
            Message::TxDone { tag, duty_ms } => writeln!(s, "txdone {tag} {duty_ms} {w}"),
            Message::TxRefused { tag, reason } => writeln!(s, "txrefused {tag} {} {w}", reason as u8),
            Message::RxFrameAfc { rx_ms, rssi_dbm, demmafc0, body } => writeln!(s, "rxframeafc {rx_ms} {rssi_dbm} {demmafc0} {} {w}", hx(&body)),
            Message::Radio { correction_steps, rx_bw } => writeln!(s, "radio {correction_steps} {rx_bw} {w}"),
            Message::RadioSet { correction_steps, rx_bw } => writeln!(s, "radioset {correction_steps} {rx_bw} {w}"),
        };
    }
    s
}

/// The synthesiser word for a carrier correction, and the pendant's clamp on a correction
/// (calibration.rs), for the firmware's `ecall_carrier_word` and `ecall_carrier_apply`.
pub fn radio() -> String {
    let mut s = String::from("# vigil_ecall_vectors: the carrier correction (vigil-ecall calibration.rs). Do not edit by hand.\n");
    s += "# word <correction steps> <frequency MHz> <fractFreq>: CMD_FS's word for 869.225 MHz plus the correction\n";
    for c in [0, 1, -1, -114, 114, MAX_TOTAL_STEPS, -MAX_TOTAL_STEPS, 0x10000 - 0x399A, -0x399A, -0x399A - 1, 50_000, -50_000] {
        let (f, x) = carrier_word(c);
        let _ = writeln!(s, "word {c} {f} {x}");
    }
    s += "# apply <total> <ack correction> <new total>: one ack's step clamped to ±32, the total to ±456\n";
    let steps: [i16; 9] = [0, 5, -5, 32, -32, 33, -33, i16::MAX, i16::MIN];
    for total in [0, 100, -100, MAX_TOTAL_STEPS - 10, -MAX_TOTAL_STEPS + 10, MAX_TOTAL_STEPS, -MAX_TOTAL_STEPS] {
        for st in steps {
            let _ = writeln!(s, "apply {total} {st} {}", apply_correction(total, st));
        }
    }
    let _ = writeln!(s, "# limits {MAX_STEP_PER_ACK} {MAX_TOTAL_STEPS}");
    s
}

/// Every file's name and content, in `FILES` order.
pub fn all() -> Vec<(&'static str, String)> {
    vec![(FILES[0], frames()), (FILES[1], pendant()), (FILES[2], modem()), (FILES[3], radio())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectors_match_the_committed_files() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/ecall/vectors");
        for (name, want) in all() {
            let have = std::fs::read_to_string(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(have == want, "{name} differs from the Rust code: run vigil_ecall_vectors --out code/firmware/ecall/vectors");
        }
    }

    #[test]
    fn the_first_aes_vector_is_fips_197_appendix_c1() {
        assert!(frames().contains("aes 000102030405060708090a0b0c0d0e0f 00112233445566778899aabbccddeeff 69c4e0d86a7b0430d8cdb78070b4c55a\n"));
    }
}
