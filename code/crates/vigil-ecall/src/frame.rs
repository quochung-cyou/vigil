//! Over-the-air frames between pendant and receiver.
//!
//! Layout on air [D]: the radio sends the preamble and sync word of TI's
//! narrowband PHY, then these bytes as a fixed-length packet. The radio's own
//! length field and CRC are off; the firmware writes the length byte and the
//! CRC-16 itself (code/firmware/ecall/ecall_frame.c), so the format does not
//! depend on the radio's CRC settings:
//!
//! | field | bytes |
//! |---|---|
//! | preamble 0x55… | 4 |
//! | sync word | 4 |
//! | length | 1 |
//! | pendant id | 4 |
//! | frame counter | 4 |
//! | kind | 1 |
//! | battery, 10 mV steps | 1 |
//! | MIC (AES-128-CCM, 4 bytes) | 4 |
//! | CRC-16/CCITT-FALSE | 2 |
//!
//! 25 bytes, 20.8 ms at 9.6 kbps. Authentication [D]: AES-128-CCM (NIST SP
//! 800-38C) with a key per pendant set at pairing, nonce = pendant id ‖ frame
//! counter ‖ direction ‖ zero padding to 13 bytes, header (id, counter, kind,
//! battery) as associated data, 32-bit tag. The CC1312R has an AES-128
//! accelerator (datasheet section 6). The counter never repeats (kept in flash),
//! so a recorded alarm cannot be replayed and a stranger cannot raise or cancel one.
//!
//! The acknowledgement, layout version 1 [D] (after the sync word):
//!
//! | field | bytes |
//! |---|---|
//! | length (15) | 1 |
//! | pendant id | 4 |
//! | counter acknowledged | 4 |
//! | layout version (1) | 1 |
//! | carrier correction, signed fractFreq steps, big-endian | 2 |
//! | MIC (AES-128-CCM, 4 bytes) | 4 |
//! | CRC-16/CCITT-FALSE | 2 |
//!
//! 18 bytes, 26 on air, 21.7 ms. The correction is a relative change of the
//! pendant's synthesiser word in steps of 1/65536 MHz (15.26 Hz; calibration.rs),
//! 0 for none. Id, counter, version and correction are the MIC's associated data,
//! so a forged or corrupted correction fails the MIC like a forged ack; a pendant
//! takes it only from the ack of the frame it has just sent, once per counter, and
//! clamps it per step and in total (pendant.rs). A valid MIC over another version
//! is refused (`FrameError::Version`): that ack is from a build with another layout.

use aes::Aes128;
use ccm::aead::{AeadInPlace, KeyInit};
use ccm::consts::{U13, U4};
use ccm::Ccm;
use serde::{Deserialize, Serialize};

pub const PREAMBLE_BYTES: usize = 4;
pub const SYNC_BYTES: usize = 4;
/// Bytes after the sync word that the CRC covers and that must arrive without error.
pub const BODY_BYTES: usize = 1 + 4 + 4 + 1 + 1 + 4 + 2;
pub const AIR_BYTES: usize = PREAMBLE_BYTES + SYNC_BYTES + BODY_BYTES;
/// An acknowledgement: length, pendant id, counter acknowledged, layout version,
/// carrier correction, MIC, CRC (layout version 1, module doc).
pub const ACK_BODY_BYTES: usize = 1 + 4 + 4 + 1 + 2 + 4 + 2;
pub const ACK_AIR_BYTES: usize = PREAMBLE_BYTES + SYNC_BYTES + ACK_BODY_BYTES;
/// The acknowledgement layout this build writes and reads.
pub const ACK_VERSION: u8 = 1;

type Aead = Ccm<Aes128, U4, U13>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    /// The button was pressed.
    Alarm = 1,
    /// Held for 3 s while an alarm is open: the wearer cancels a false press [D].
    Cancel = 2,
    /// Periodic check-in, so the receiver knows the pendant works.
    Supervision = 3,
}

impl Kind {
    fn from_u8(b: u8) -> Option<Kind> {
        match b {
            1 => Some(Kind::Alarm),
            2 => Some(Kind::Cancel),
            3 => Some(Kind::Supervision),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    pub pendant: u32,
    pub counter: u32,
    pub kind: Kind,
    /// Cell voltage in 10 mV steps (0..2.55 V offset by 1.0 V: 0 = 1.00 V).
    pub battery: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ack {
    pub pendant: u32,
    pub counter: u32,
    /// Change the pendant's carrier by this many fractFreq steps (15.26 Hz each); 0: none.
    pub correction: i16,
}

impl Ack {
    /// An acknowledgement with no carrier correction.
    pub fn plain(pendant: u32, counter: u32) -> Ack {
        Ack { pendant, counter, correction: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    Length,
    Crc,
    Mic,
    Kind,
    /// An acknowledgement of another layout version (its MIC verified).
    Version,
}

/// CRC-16/CCITT-FALSE (poly 0x1021, init 0xFFFF), computed by the firmware (the radio's CRC is off).
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    crc
}

fn nonce(pendant: u32, counter: u32, dir: u8) -> [u8; 13] {
    let mut n = [0u8; 13];
    n[..4].copy_from_slice(&pendant.to_be_bytes());
    n[4..8].copy_from_slice(&counter.to_be_bytes());
    n[8] = dir;
    n
}

const UP: u8 = 0;
const DOWN: u8 = 1;

fn tag(key: &[u8; 16], pendant: u32, counter: u32, dir: u8, aad: &[u8]) -> [u8; 4] {
    let aead = Aead::new(key.into());
    let mut empty: [u8; 0] = [];
    let t = aead.encrypt_in_place_detached(&nonce(pendant, counter, dir).into(), aad, &mut empty).expect("ccm");
    let mut out = [0u8; 4];
    out.copy_from_slice(&t);
    out
}

impl Frame {
    /// Encode the bytes after the sync word: length, header, MIC, CRC.
    pub fn encode(&self, key: &[u8; 16]) -> Vec<u8> {
        let mut b = Vec::with_capacity(BODY_BYTES);
        b.push((BODY_BYTES - 1 - 2) as u8);
        b.extend_from_slice(&self.pendant.to_be_bytes());
        b.extend_from_slice(&self.counter.to_be_bytes());
        b.push(self.kind as u8);
        b.push(self.battery);
        let t = tag(key, self.pendant, self.counter, UP, &b[1..]);
        b.extend_from_slice(&t);
        let c = crc16(&b);
        b.extend_from_slice(&c.to_be_bytes());
        b
    }

    /// The pendant id without verifying anything, to look up its key.
    pub fn peek_pendant(bytes: &[u8]) -> Option<u32> {
        bytes.get(1..5).map(|s| u32::from_be_bytes(s.try_into().unwrap()))
    }

    pub fn decode(bytes: &[u8], key: &[u8; 16]) -> Result<Frame, FrameError> {
        if bytes.len() != BODY_BYTES || bytes[0] as usize != BODY_BYTES - 3 {
            return Err(FrameError::Length);
        }
        let (body, crc) = bytes.split_at(BODY_BYTES - 2);
        if crc16(body) != u16::from_be_bytes([crc[0], crc[1]]) {
            return Err(FrameError::Crc);
        }
        let pendant = u32::from_be_bytes(body[1..5].try_into().unwrap());
        let counter = u32::from_be_bytes(body[5..9].try_into().unwrap());
        let t = tag(key, pendant, counter, UP, &body[1..11]);
        if t != body[11..15] {
            return Err(FrameError::Mic);
        }
        let kind = Kind::from_u8(body[9]).ok_or(FrameError::Kind)?;
        Ok(Frame { pendant, counter, kind, battery: body[10] })
    }
}

impl Ack {
    pub fn encode(&self, key: &[u8; 16]) -> Vec<u8> {
        let mut b = Vec::with_capacity(ACK_BODY_BYTES);
        b.push((ACK_BODY_BYTES - 3) as u8);
        b.extend_from_slice(&self.pendant.to_be_bytes());
        b.extend_from_slice(&self.counter.to_be_bytes());
        b.push(ACK_VERSION);
        b.extend_from_slice(&self.correction.to_be_bytes());
        let t = tag(key, self.pendant, self.counter, DOWN, &b[1..]);
        b.extend_from_slice(&t);
        let c = crc16(&b);
        b.extend_from_slice(&c.to_be_bytes());
        b
    }

    pub fn decode(bytes: &[u8], key: &[u8; 16]) -> Result<Ack, FrameError> {
        if bytes.len() != ACK_BODY_BYTES || bytes[0] as usize != ACK_BODY_BYTES - 3 {
            return Err(FrameError::Length);
        }
        let (body, crc) = bytes.split_at(ACK_BODY_BYTES - 2);
        if crc16(body) != u16::from_be_bytes([crc[0], crc[1]]) {
            return Err(FrameError::Crc);
        }
        let pendant = u32::from_be_bytes(body[1..5].try_into().unwrap());
        let counter = u32::from_be_bytes(body[5..9].try_into().unwrap());
        if tag(key, pendant, counter, DOWN, &body[1..12]) != body[12..16] {
            return Err(FrameError::Mic);
        }
        if body[9] != ACK_VERSION {
            return Err(FrameError::Version);
        }
        Ok(Ack { pendant, counter, correction: i16::from_be_bytes([body[10], body[11]]) })
    }
}

/// Battery byte from a cell voltage.
pub fn battery_byte(volts: f64) -> u8 {
    (((volts - 1.0) * 100.0).round().clamp(0.0, 255.0)) as u8
}

pub fn battery_volts(b: u8) -> f64 {
    1.0 + b as f64 / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 16] = *b"pendant-key-0001";

    #[test]
    fn crc_matches_the_ccitt_false_check_value() {
        // The standard check value of CRC-16/CCITT-FALSE over "123456789".
        assert_eq!(crc16(b"123456789"), 0x29B1);
    }

    #[test]
    fn frames_round_trip_and_reject_tampering_and_wrong_keys() {
        let f = Frame { pendant: 0x0101_0001, counter: 42, kind: Kind::Alarm, battery: battery_byte(2.95) };
        let b = f.encode(&KEY);
        assert_eq!(b.len(), BODY_BYTES);
        assert_eq!(Frame::decode(&b, &KEY), Ok(f));
        let mut t = b.clone();
        t[9] = Kind::Cancel as u8;
        let c = crc16(&t[..BODY_BYTES - 2]);
        t[BODY_BYTES - 2..].copy_from_slice(&c.to_be_bytes());
        assert_eq!(Frame::decode(&t, &KEY), Err(FrameError::Mic), "a cancel cannot be forged from an alarm");
        assert_eq!(Frame::decode(&b, b"another-key-0002"), Err(FrameError::Mic));
        let mut flip = b.clone();
        flip[3] ^= 1;
        assert_eq!(Frame::decode(&flip, &KEY), Err(FrameError::Crc));
        let a = Ack::plain(f.pendant, 42);
        assert_eq!(Ack::decode(&a.encode(&KEY), &KEY), Ok(a));
    }

    #[test]
    fn a_forged_or_corrupted_ack_correction_is_refused() {
        let a = Ack { pendant: 0x0101_0001, counter: 42, correction: -114 };
        let b = a.encode(&KEY);
        assert_eq!(b.len(), ACK_BODY_BYTES);
        assert_eq!((b[9], i16::from_be_bytes([b[10], b[11]])), (ACK_VERSION, -114), "the documented layout");
        assert_eq!(Ack::decode(&b, &KEY), Ok(a));
        let refit = |mut v: Vec<u8>| {
            let c = crc16(&v[..ACK_BODY_BYTES - 2]);
            v[ACK_BODY_BYTES - 2..].copy_from_slice(&c.to_be_bytes());
            v
        };
        // A stranger rewrites the correction (and the CRC, which anyone can compute): the MIC fails.
        for forged in [i16::MAX, 32, 1, -1, 0, i16::MIN] {
            let mut v = b.clone();
            v[10..12].copy_from_slice(&forged.to_be_bytes());
            assert_eq!(Ack::decode(&refit(v), &KEY), Err(FrameError::Mic), "correction {forged}");
        }
        // Noise on the correction without a matching CRC fails the CRC.
        let mut v = b.clone();
        v[11] ^= 0x04;
        assert_eq!(Ack::decode(&v, &KEY), Err(FrameError::Crc));
        // The right correction under another key, or another version byte, is refused.
        assert_eq!(Ack::decode(&b, b"another-key-0002"), Err(FrameError::Mic));
        let mut v = b.clone();
        v[9] = 2;
        assert_eq!(Ack::decode(&refit(v), &KEY), Err(FrameError::Mic), "the version byte is under the MIC too");
    }

    #[test]
    fn frame_sizes_and_airtime() {
        assert_eq!(AIR_BYTES, 25);
        let t = crate::radio::airtime_s(AIR_BYTES);
        assert!((t - 0.020833).abs() < 1e-5);
        assert_eq!(ACK_AIR_BYTES, 26);
        assert!((crate::radio::airtime_s(ACK_AIR_BYTES) - 0.021667).abs() < 1e-5);
    }
}
