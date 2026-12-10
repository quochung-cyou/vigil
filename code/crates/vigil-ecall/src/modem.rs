//! The link between the Room Compute Unit and the receiver LaunchPad
//! (CC1312R radio modem) on RP1 UART2, `/dev/ser3`, 115200 8N1
//! (vigil_hw::room's wiring; docs/devices/ECALL.md).
//!
//! The modem is a radio front end. It hands every frame it hears to the
//! Pi with its RSSI and its receive time, and transmits the acknowledgement
//! the Pi returns. The pairing keys and the product logic (`Receiver`) stay
//! on the Pi. The modem refuses on its own an acknowledgement that comes too
//! late for the pendant's listen window, and any transmission over the
//! band's 0.1 %/hour duty cycle (code/firmware/ecall/ecall_guard.c), so the
//! regulatory limit holds whatever the Pi does.
//!
//! Wire format [D]: one message per SLIP frame (RFC 1055: END 0xC0, ESC
//! 0xDB, ESC_END 0xDC, ESC_ESC 0xDD), each frame `type | payload |
//! CRC-16/CCITT-FALSE over type and payload, big-endian`, multi-byte fields
//! big-endian. code/firmware/ecall/ecall_link.c is the modem's side; both
//! are checked against code/firmware/ecall/vectors/modem.txt.
//!
//! Protocol 2 (ledger N-08, calibration.rs) adds the modem's reading of each
//! packet, `RxFrameAfc` (DEMMAFC0 after the packet; its millisecond clock runs
//! from the receiver's TCXO), and the radio's setting: the Pi sends `Radio` (the
//! carrier correction in fractFreq steps, the receive filter) after every `Hello`
//! and whenever the receiver retunes; the modem applies it and answers `RadioSet`.

use crate::calibration::RadioSetting;
use crate::frame::crc16;
use serde::{Deserialize, Serialize};

pub const SLIP_END: u8 = 0xC0;
pub const SLIP_ESC: u8 = 0xDB;
pub const SLIP_ESC_END: u8 = 0xDC;
pub const SLIP_ESC_ESC: u8 = 0xDD;

/// The protocol both sides speak; the modem says it in `Hello`.
pub const PROTOCOL: u8 = 2;
/// The longest message body (type + payload, before CRC and escaping): an `RxFrameAfc` of a
/// 64-byte radio packet, far above the 17-byte frame and 18-byte ack.
pub const MAX_MESSAGE: usize = 1 + 4 + 1 + 1 + 64;
/// The latest an acknowledgement may start after the frame it answers ends, ms [D]. The
/// pendant listens for 30 ms (pendant::ACK_WINDOW_S); the ack's preamble and sync word
/// (8 bytes, 6.7 ms at 9.6 kbps) must arrive inside it, and the modem needs time to turn
/// the radio from receive to transmit: 30 - 6.7 leaves 23.3 ms, and 20 ms keeps 3.3 ms of it.
pub const ACK_DEADLINE_MS: u32 = 20;

const T_HELLO: u8 = 0x01;
const T_RX_FRAME: u8 = 0x02;
const T_TX_DONE: u8 = 0x03;
const T_TX_REFUSED: u8 = 0x04;
const T_RX_FRAME_AFC: u8 = 0x05;
const T_RADIO_SET: u8 = 0x06;
const T_TX_ACK: u8 = 0x81;
const T_RADIO: u8 = 0x82;

/// Why the modem did not transmit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    /// Later than `ACK_DEADLINE_MS` after the frame it answers: the pendant has stopped listening.
    Late = 1,
    /// It would take the modem's own airtime over 0.1 % of the last hour.
    DutyCycle = 2,
    /// The radio is already transmitting.
    Busy = 3,
    /// Not a radio packet the modem can send (empty or too long).
    Malformed = 4,
}

impl Refusal {
    fn from_u8(b: u8) -> Option<Refusal> {
        Some(match b {
            1 => Refusal::Late,
            2 => Refusal::DutyCycle,
            3 => Refusal::Busy,
            4 => Refusal::Malformed,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Message {
    /// Modem → Pi, after reset: the protocol it speaks.
    Hello { protocol: u8 },
    /// Modem → Pi: a packet heard. `rx_ms` is the modem's clock (ms since its reset) at the
    /// end of the packet; `body` is the bytes after the sync word, the radio's CRC included.
    RxFrame { rx_ms: u32, rssi_dbm: i8, body: Vec<u8> },
    /// Pi → modem: transmit `body` (an acknowledgement) answering the packet received at `rx_ms`.
    TxAck { tag: u8, rx_ms: u32, body: Vec<u8> },
    /// Modem → Pi: sent; `duty_ms` is the modem's own airtime over the last hour, after it.
    TxDone { tag: u8, duty_ms: u32 },
    /// Modem → Pi: not sent.
    TxRefused { tag: u8, reason: Refusal },
    /// Modem → Pi: a packet heard, as `RxFrame`, with DEMMAFC0 read after it (signed,
    /// fdev/64 per LSB; calibration.rs). A modem that could not read it sends `RxFrame`.
    RxFrameAfc { rx_ms: u32, rssi_dbm: i8, demmafc0: i8, body: Vec<u8> },
    /// Pi → modem: run on this carrier correction (fractFreq steps) and receive filter
    /// (0: the PHY's own; else a SWCU185G Table 25-183 setting).
    Radio { correction_steps: i16, rx_bw: u8 },
    /// Modem → Pi: the radio now runs on this setting.
    RadioSet { correction_steps: i16, rx_bw: u8 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum LinkError {
    Empty,
    TooLong,
    Crc,
    BadEscape,
    UnknownType(u8),
    Length,
    UnknownRefusal(u8),
}

impl Message {
    /// Type and payload, before the CRC.
    fn body(&self) -> Vec<u8> {
        let mut b = Vec::new();
        match self {
            Message::Hello { protocol } => b.extend([T_HELLO, *protocol]),
            Message::RxFrame { rx_ms, rssi_dbm, body } => {
                b.push(T_RX_FRAME);
                b.extend(rx_ms.to_be_bytes());
                b.push(*rssi_dbm as u8);
                b.extend(body);
            }
            Message::TxAck { tag, rx_ms, body } => {
                b.extend([T_TX_ACK, *tag]);
                b.extend(rx_ms.to_be_bytes());
                b.extend(body);
            }
            Message::TxDone { tag, duty_ms } => {
                b.extend([T_TX_DONE, *tag]);
                b.extend(duty_ms.to_be_bytes());
            }
            Message::TxRefused { tag, reason } => b.extend([T_TX_REFUSED, *tag, *reason as u8]),
            Message::RxFrameAfc { rx_ms, rssi_dbm, demmafc0, body } => {
                b.push(T_RX_FRAME_AFC);
                b.extend(rx_ms.to_be_bytes());
                b.extend([*rssi_dbm as u8, *demmafc0 as u8]);
                b.extend(body);
            }
            Message::Radio { correction_steps, rx_bw } => {
                b.push(T_RADIO);
                b.extend(correction_steps.to_be_bytes());
                b.push(*rx_bw);
            }
            Message::RadioSet { correction_steps, rx_bw } => {
                b.push(T_RADIO_SET);
                b.extend(correction_steps.to_be_bytes());
                b.push(*rx_bw);
            }
        }
        b
    }

    /// The bytes on the UART: the SLIP frame, with an END before it (RFC 1055 recommends
    /// one, flushing any line noise into an empty frame the receiver drops) and after it.
    pub fn encode(&self) -> Vec<u8> {
        let mut raw = self.body();
        let c = crc16(&raw);
        raw.extend(c.to_be_bytes());
        let mut out = Vec::with_capacity(raw.len() + 4);
        out.push(SLIP_END);
        for b in raw {
            match b {
                SLIP_END => out.extend([SLIP_ESC, SLIP_ESC_END]),
                SLIP_ESC => out.extend([SLIP_ESC, SLIP_ESC_ESC]),
                _ => out.push(b),
            }
        }
        out.push(SLIP_END);
        out
    }

    /// One unescaped frame (between two ENDs): check the CRC, parse the message.
    pub fn decode(frame: &[u8]) -> Result<Message, LinkError> {
        if frame.len() < 3 {
            return Err(if frame.is_empty() { LinkError::Empty } else { LinkError::Length });
        }
        let (body, crc) = frame.split_at(frame.len() - 2);
        if crc16(body) != u16::from_be_bytes([crc[0], crc[1]]) {
            return Err(LinkError::Crc);
        }
        let p = &body[1..];
        let u32_at = |i: usize| u32::from_be_bytes(p[i..i + 4].try_into().unwrap());
        Ok(match body[0] {
            T_HELLO if p.len() == 1 => Message::Hello { protocol: p[0] },
            T_RX_FRAME if p.len() >= 5 => Message::RxFrame { rx_ms: u32_at(0), rssi_dbm: p[4] as i8, body: p[5..].to_vec() },
            T_TX_ACK if p.len() >= 5 => Message::TxAck { tag: p[0], rx_ms: u32::from_be_bytes(p[1..5].try_into().unwrap()), body: p[5..].to_vec() },
            T_TX_DONE if p.len() == 5 => Message::TxDone { tag: p[0], duty_ms: u32::from_be_bytes(p[1..5].try_into().unwrap()) },
            T_TX_REFUSED if p.len() == 2 => {
                Message::TxRefused { tag: p[0], reason: Refusal::from_u8(p[1]).ok_or(LinkError::UnknownRefusal(p[1]))? }
            }
            T_RX_FRAME_AFC if p.len() >= 6 => {
                Message::RxFrameAfc { rx_ms: u32_at(0), rssi_dbm: p[4] as i8, demmafc0: p[5] as i8, body: p[6..].to_vec() }
            }
            T_RADIO if p.len() == 3 => Message::Radio { correction_steps: i16::from_be_bytes([p[0], p[1]]), rx_bw: p[2] },
            T_RADIO_SET if p.len() == 3 => Message::RadioSet { correction_steps: i16::from_be_bytes([p[0], p[1]]), rx_bw: p[2] },
            T_HELLO | T_RX_FRAME | T_TX_ACK | T_TX_DONE | T_TX_REFUSED | T_RX_FRAME_AFC | T_RADIO | T_RADIO_SET => {
                return Err(LinkError::Length)
            }
            t => return Err(LinkError::UnknownType(t)),
        })
    }
}

/// Reassembles SLIP frames from UART bytes, whatever the read sizes.
#[derive(Default)]
#[cfg_attr(feature = "sim-checkpoint", derive(Clone, serde::Serialize, serde::Deserialize))]
pub struct Deframer {
    buf: Vec<u8>,
    escaped: bool,
    /// The current frame broke a rule (bad escape, too long): drop it at the next END.
    broken: Option<LinkError>,
}

impl Deframer {
    pub fn new() -> Deframer {
        Deframer::default()
    }

    /// Feed bytes; every complete frame comes out decoded (or as the reason it was dropped).
    /// Empty frames (back-to-back ENDs) are line-idle, not errors, and are skipped.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Result<Message, LinkError>> {
        let mut out = Vec::new();
        for &b in bytes {
            if b == SLIP_END {
                if let Some(e) = self.broken.take() {
                    out.push(Err(e));
                } else if !self.buf.is_empty() {
                    out.push(Message::decode(&self.buf));
                }
                self.buf.clear();
                self.escaped = false;
                continue;
            }
            if self.broken.is_some() {
                continue;
            }
            let v = if self.escaped {
                self.escaped = false;
                match b {
                    SLIP_ESC_END => SLIP_END,
                    SLIP_ESC_ESC => SLIP_ESC,
                    _ => {
                        self.broken = Some(LinkError::BadEscape);
                        continue;
                    }
                }
            } else if b == SLIP_ESC {
                self.escaped = true;
                continue;
            } else {
                b
            };
            if self.buf.len() >= MAX_MESSAGE + 2 {
                self.broken = Some(LinkError::TooLong);
                continue;
            }
            self.buf.push(v);
        }
        out
    }
}

/// A packet the modem heard, for the receiver (`EcallReq::Heard`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    pub rx_ms: u32,
    pub rssi_dbm: i8,
    pub body: Vec<u8>,
    /// DEMMAFC0 after the packet (`RxFrameAfc`); None from a plain `RxFrame`.
    pub demmafc0: Option<i8>,
}

/// What the bridge has seen on the link, for its status and log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkStats {
    /// The protocol the modem announced in its last `Hello` (after each reset).
    pub modem_protocol: Option<u8>,
    pub modem_resets: u64,
    pub heard: u64,
    pub acks_requested: u64,
    pub acks_sent: u64,
    pub refused_late: u64,
    pub refused_duty_cycle: u64,
    pub refused_busy: u64,
    pub refused_malformed: u64,
    /// Frames dropped on the UART (CRC, escape, length, unknown type).
    pub link_errors: u64,
    /// The modem's airtime over the last hour, from its last `TxDone`, ms.
    pub duty_ms: u32,
    /// The radio setting the modem last confirmed (`RadioSet`).
    pub radio: Option<RadioSetting>,
}

/// The Pi's end of the link: modem bytes in, heard packets out; acknowledgements in, wire bytes out.
#[derive(Default)]
#[cfg_attr(feature = "sim-checkpoint", derive(Clone, serde::Serialize, serde::Deserialize))]
pub struct Bridge {
    deframer: Deframer,
    next_tag: u8,
    pub stats: LinkStats,
    /// A `Hello` came in since `take_reset` was last asked: the modem needs its setting.
    reset: bool,
}

impl Bridge {
    pub fn new() -> Bridge {
        Bridge::default()
    }

    /// Bytes read from the UART. Returns the packets heard; the modem's other messages
    /// update `stats`. A `Hello` with another protocol is an error: the firmware and this
    /// build disagree, and nothing they exchange can be trusted.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Heard>, String> {
        let mut heard = Vec::new();
        for m in self.deframer.push(bytes) {
            match m {
                Ok(Message::RxFrame { rx_ms, rssi_dbm, body }) => {
                    self.stats.heard += 1;
                    heard.push(Heard { rx_ms, rssi_dbm, body, demmafc0: None });
                }
                Ok(Message::RxFrameAfc { rx_ms, rssi_dbm, demmafc0, body }) => {
                    self.stats.heard += 1;
                    heard.push(Heard { rx_ms, rssi_dbm, body, demmafc0: Some(demmafc0) });
                }
                Ok(Message::RadioSet { correction_steps, rx_bw }) => self.stats.radio = Some(RadioSetting { correction_steps, rx_bw }),
                Ok(Message::Hello { protocol }) => {
                    self.stats.modem_protocol = Some(protocol);
                    self.stats.modem_resets += 1;
                    self.stats.radio = None;
                    self.reset = true;
                    if protocol != PROTOCOL {
                        return Err(format!("the modem speaks protocol {protocol}, this bridge {PROTOCOL}"));
                    }
                }
                Ok(Message::TxDone { duty_ms, .. }) => {
                    self.stats.acks_sent += 1;
                    self.stats.duty_ms = duty_ms;
                }
                Ok(Message::TxRefused { reason, .. }) => match reason {
                    Refusal::Late => self.stats.refused_late += 1,
                    Refusal::DutyCycle => self.stats.refused_duty_cycle += 1,
                    Refusal::Busy => self.stats.refused_busy += 1,
                    Refusal::Malformed => self.stats.refused_malformed += 1,
                },
                // Only the modem sends; a TxAck or Radio coming back is line noise that passed the CRC.
                Ok(Message::TxAck { .. } | Message::Radio { .. }) | Err(_) => self.stats.link_errors += 1,
            }
        }
        Ok(heard)
    }

    /// The UART bytes asking the modem to transmit `ack`, answering the packet heard at `rx_ms`.
    pub fn ack(&mut self, rx_ms: u32, ack: Vec<u8>) -> Vec<u8> {
        let tag = self.next_tag;
        self.next_tag = self.next_tag.wrapping_add(1);
        self.stats.acks_requested += 1;
        Message::TxAck { tag, rx_ms, body: ack }.encode()
    }

    /// Whether the modem has reset (said `Hello`) since the last call: then it needs
    /// `radio` with the receiver's setting before anything else.
    pub fn take_reset(&mut self) -> bool {
        std::mem::take(&mut self.reset)
    }

    /// The UART bytes giving the modem its radio `setting`.
    pub fn radio(&mut self, setting: RadioSetting) -> Vec<u8> {
        Message::Radio { correction_steps: setting.correction_steps, rx_bw: setting.rx_bw }.encode()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bridge_hands_on_heard_packets_and_counts_the_modems_answers() {
        let mut b = Bridge::new();
        let mut wire = Message::Hello { protocol: PROTOCOL }.encode();
        wire.extend(Message::RxFrame { rx_ms: 5, rssi_dbm: -90, body: vec![1, 2, 3] }.encode());
        wire.extend(Message::TxDone { tag: 0, duty_ms: 19 }.encode());
        wire.extend(Message::TxRefused { tag: 1, reason: Refusal::Late }.encode());
        wire.extend([0x55, SLIP_END]);
        wire.extend(Message::RxFrameAfc { rx_ms: 6, rssi_dbm: -91, demmafc0: -3, body: vec![4] }.encode());
        wire.extend(Message::RadioSet { correction_steps: -114, rx_bw: 0 }.encode());
        let heard = b.push(&wire).unwrap();
        assert_eq!(
            heard,
            vec![
                Heard { rx_ms: 5, rssi_dbm: -90, body: vec![1, 2, 3], demmafc0: None },
                Heard { rx_ms: 6, rssi_dbm: -91, body: vec![4], demmafc0: Some(-3) }
            ]
        );
        assert_eq!((b.stats.modem_resets, b.stats.acks_sent, b.stats.duty_ms, b.stats.refused_late, b.stats.link_errors), (1, 1, 19, 1, 1));
        assert_eq!(b.stats.radio, Some(RadioSetting { correction_steps: -114, rx_bw: 0 }));
        assert!(b.take_reset() && !b.take_reset(), "one Hello, one reset to answer");
        let w = b.ack(5, vec![9; 18]);
        assert_eq!(Message::decode(&w[1..w.len() - 1]), Ok(Message::TxAck { tag: 0, rx_ms: 5, body: vec![9; 18] }));
        let w = b.radio(RadioSetting { correction_steps: 7, rx_bw: 78 });
        assert_eq!(Message::decode(&w[1..w.len() - 1]), Ok(Message::Radio { correction_steps: 7, rx_bw: 78 }));
        assert!(b.push(&Message::Hello { protocol: PROTOCOL - 1 }.encode()).is_err(), "a firmware of another protocol");
    }

    #[test]
    fn every_message_round_trips_through_the_deframer_in_any_chunking() {
        let msgs = vec![
            Message::Hello { protocol: PROTOCOL },
            Message::RxFrame { rx_ms: 0xC0DB_00C0, rssi_dbm: -97, body: vec![0x0E, 0xC0, 0xDB, 0x01, 0xFF] },
            Message::TxAck { tag: 7, rx_ms: 123_456, body: vec![0x0C; 15] },
            Message::TxDone { tag: 7, duty_ms: 19 },
            Message::TxRefused { tag: 8, reason: Refusal::Late },
            Message::RxFrameAfc { rx_ms: 0xDBC0_0001, rssi_dbm: -64, demmafc0: -64, body: vec![0x0E, 0xC0, 0xDB] },
            Message::Radio { correction_steps: -0x3F25, rx_bw: 78 },
            Message::RadioSet { correction_steps: 0x00C0, rx_bw: 0xDB },
        ];
        let wire: Vec<u8> = msgs.iter().flat_map(|m| m.encode()).collect();
        for chunk in [1, 2, 3, 7, wire.len()] {
            let mut d = Deframer::new();
            let got: Vec<Message> = wire.chunks(chunk).flat_map(|c| d.push(c)).map(|r| r.unwrap()).collect();
            assert_eq!(got, msgs, "chunk {chunk}");
        }
    }

    #[test]
    fn noise_a_bad_crc_and_a_bad_escape_are_dropped_and_the_next_frame_still_decodes() {
        let good = Message::TxDone { tag: 1, duty_ms: 5 }.encode();
        let mut bad = good.clone();
        bad[3] ^= 0x01;
        let mut wire = vec![0x11, 0x22];
        wire.extend(&bad);
        wire.extend([SLIP_ESC, 0x00, SLIP_END]);
        wire.extend(&good);
        let mut d = Deframer::new();
        let got = d.push(&wire);
        assert_eq!(got.len(), 4, "{got:?}");
        assert_eq!(got[0], Err(LinkError::Length), "line noise before the first END");
        assert_eq!(got[1], Err(LinkError::Crc));
        assert_eq!(got[2], Err(LinkError::BadEscape));
        assert_eq!(got[3], Ok(Message::TxDone { tag: 1, duty_ms: 5 }));
    }

    #[test]
    fn an_endless_frame_is_cut_off() {
        let mut d = Deframer::new();
        let mut wire = vec![0x01; MAX_MESSAGE + 10];
        wire.push(SLIP_END);
        assert_eq!(d.push(&wire), vec![Err(LinkError::TooLong)]);
    }
}
