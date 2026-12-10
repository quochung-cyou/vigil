//! UART link between the main computer and the safety controller
//! (hardware/robot/WIRING.md: UART1 / SCI). Little-endian frames:
//!
//! ```text
//! 0xA5 | type | seq | len | payload[len] | crc16 (lo, hi)
//! ```
//!
//! The CRC is CRC-16/CCITT-FALSE (poly 0x1021, init 0xFFFF) over type, seq,
//! len and payload. Speeds travel as mm/s and mrad/s in i16.
//!
//! - type 0x01, main computer to controller, 6 bytes: v (i16 mm/s),
//!   omega (i16 mrad/s), zone (u8: 0 room, 1 corridor), flags (u8: bit 0
//!   reset). Every request is also the heartbeat.
//! - type 0x81, controller to main computer, 14 bytes: state, reason,
//!   faults (u16), flags (u8: bit 0 torque, 1 motor power, 2 e-stop pressed, 3 brakes released),
//!   v (i16), omega (i16), bumper mask, cliff mask, crc errors seen (u16,
//!   saturating), reserved (u8, sent as 0 and ignored: it carried the walker
//!   hitch mask, removed with the controller's hitch inputs after walker
//!   delivery was descoped on 2026-11-15; kept so the frame length, which
//!   decoding checks, is unchanged).

pub const SOF: u8 = 0xA5;
pub const TYPE_REQUEST: u8 = 0x01;
pub const TYPE_STATUS: u8 = 0x81;
const REQUEST_LEN: usize = 6;
const STATUS_LEN: usize = 14;
/// Largest frame on the wire.
pub const MAX_FRAME: usize = 4 + STATUS_LEN + 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum Zone {
    Room,
    Corridor,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct MotionRequest {
    pub seq: u8,
    pub v_m_s: f32,
    pub omega_rad_s: f32,
    pub zone: Zone,
    pub reset: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Status {
    pub seq: u8,
    pub state: u8,
    pub reason: u8,
    pub faults: u16,
    pub torque: bool,
    pub motor_power: bool,
    pub estop_pressed: bool,
    pub brake_released: bool,
    pub v_m_s: f32,
    pub omega_rad_s: f32,
    pub bumper: u8,
    pub cliff: u8,
    pub crc_errors: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum Frame {
    Request(MotionRequest),
    Status(Status),
}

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

/// Quantise to i16 steps of 1/scale, rounding half away from zero. Written
/// without `f32::round`, which `core` lacks (the MCU build is no_std).
fn q(x: f32, scale: f32) -> i16 {
    let y = (x * scale).clamp(i16::MIN as f32, i16::MAX as f32);
    (if y >= 0.0 { y + 0.5 } else { y - 0.5 }) as i16
}

impl Frame {
    /// Write the frame into `out`; returns its length.
    pub fn encode(&self, out: &mut [u8; MAX_FRAME]) -> usize {
        let (ty, seq, len) = match self {
            Frame::Request(r) => (TYPE_REQUEST, r.seq, REQUEST_LEN),
            Frame::Status(s) => (TYPE_STATUS, s.seq, STATUS_LEN),
        };
        out[0] = SOF;
        out[1] = ty;
        out[2] = seq;
        out[3] = len as u8;
        let p = &mut out[4..4 + len];
        match self {
            Frame::Request(r) => {
                p[0..2].copy_from_slice(&q(r.v_m_s, 1000.0).to_le_bytes());
                p[2..4].copy_from_slice(&q(r.omega_rad_s, 1000.0).to_le_bytes());
                p[4] = match r.zone {
                    Zone::Room => 0,
                    Zone::Corridor => 1,
                };
                p[5] = r.reset as u8;
            }
            Frame::Status(s) => {
                p[0] = s.state;
                p[1] = s.reason;
                p[2..4].copy_from_slice(&s.faults.to_le_bytes());
                p[4] = (s.torque as u8) | ((s.motor_power as u8) << 1) | ((s.estop_pressed as u8) << 2) | ((s.brake_released as u8) << 3);
                p[5..7].copy_from_slice(&q(s.v_m_s, 1000.0).to_le_bytes());
                p[7..9].copy_from_slice(&q(s.omega_rad_s, 1000.0).to_le_bytes());
                p[9] = s.bumper;
                p[10] = s.cliff;
                p[11..13].copy_from_slice(&s.crc_errors.to_le_bytes());
                p[13] = 0; // reserved (was the walker hitch mask)
            }
        }
        let crc = crc16(&out[1..4 + len]);
        out[4 + len..6 + len].copy_from_slice(&crc.to_le_bytes());
        6 + len
    }

    fn decode(ty: u8, seq: u8, p: &[u8]) -> Option<Frame> {
        let i16_at = |k: usize| i16::from_le_bytes([p[k], p[k + 1]]) as f32 / 1000.0;
        match (ty, p.len()) {
            (TYPE_REQUEST, REQUEST_LEN) => Some(Frame::Request(MotionRequest {
                seq,
                v_m_s: i16_at(0),
                omega_rad_s: i16_at(2),
                zone: if p[4] == 1 { Zone::Corridor } else { Zone::Room },
                reset: p[5] & 1 != 0,
            })),
            (TYPE_STATUS, STATUS_LEN) => Some(Frame::Status(Status {
                seq,
                state: p[0],
                reason: p[1],
                faults: u16::from_le_bytes([p[2], p[3]]),
                torque: p[4] & 1 != 0,
                motor_power: p[4] & 2 != 0,
                estop_pressed: p[4] & 4 != 0,
                brake_released: p[4] & 8 != 0,
                v_m_s: i16_at(5),
                omega_rad_s: i16_at(7),
                bumper: p[9],
                cliff: p[10],
                crc_errors: u16::from_le_bytes([p[11], p[12]]),
            })),
            _ => None,
        }
    }
}

/// Byte-at-a-time receiver: resynchronises on the start byte after noise.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct FrameParser {
    buf: [u8; MAX_FRAME],
    len: usize,
    pub crc_errors: u32,
    pub bad_frames: u32,
}

impl Default for FrameParser {
    fn default() -> Self {
        FrameParser { buf: [0; MAX_FRAME], len: 0, crc_errors: 0, bad_frames: 0 }
    }
}

impl FrameParser {
    pub fn push(&mut self, byte: u8) -> Option<Frame> {
        if self.len == 0 && byte != SOF {
            return None;
        }
        self.buf[self.len] = byte;
        self.len += 1;
        if self.len < 4 {
            return None;
        }
        let plen = self.buf[3] as usize;
        if 6 + plen > MAX_FRAME {
            self.bad_frames += 1;
            return self.resync();
        }
        if self.len < 6 + plen {
            return None;
        }
        let crc = u16::from_le_bytes([self.buf[4 + plen], self.buf[5 + plen]]);
        if crc != crc16(&self.buf[1..4 + plen]) {
            self.crc_errors += 1;
            return self.resync();
        }
        self.len = 0;
        let f = Frame::decode(self.buf[1], self.buf[2], &self.buf[4..4 + plen]);
        if f.is_none() {
            self.bad_frames += 1;
        }
        f
    }

    /// The buffered start byte was false: drop it and re-scan the rest for
    /// the next start byte, so a real frame behind the noise is not lost.
    fn resync(&mut self) -> Option<Frame> {
        let mut rest = [0u8; MAX_FRAME];
        let n = self.len - 1;
        rest[..n].copy_from_slice(&self.buf[1..self.len]);
        self.len = 0;
        let mut found = None;
        for &b in &rest[..n] {
            if let Some(f) = self.push(b) {
                found = Some(f);
            }
        }
        found
    }
}

/// Bits on the wire for a frame of `len` bytes at 8N1.
pub fn wire_time_s(len: usize, baud: u32) -> f32 {
    (len as f32 * 10.0) / baud as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_the_standard_check_value() {
        // CRC-16/CCITT-FALSE of "123456789" is 0x29B1.
        assert_eq!(crc16(b"123456789"), 0x29B1);
    }

    #[test]
    fn frames_round_trip_and_resync_after_noise() {
        let req = Frame::Request(MotionRequest { seq: 7, v_m_s: -0.345, omega_rad_s: 0.5, zone: Zone::Corridor, reset: true });
        let st = Frame::Status(Status {
            seq: 9,
            state: 2,
            reason: 3,
            faults: 0x0102,
            torque: true,
            motor_power: true,
            estop_pressed: false,
            brake_released: true,
            v_m_s: 0.6,
            omega_rad_s: -0.25,
            bumper: 0b0101,
            cliff: 0b0010,
            crc_errors: 4,
        });
        let mut p = FrameParser::default();
        let mut out = [0u8; MAX_FRAME];
        let mut got = [None, None];
        for b in [0x00u8, 0x13, SOF, 0x55] {
            // noise, including a false start byte
            p.push(b);
        }
        for (k, f) in [req, st].iter().enumerate() {
            let n = f.encode(&mut out);
            for &b in &out[..n] {
                if let Some(x) = p.push(b) {
                    got[k] = Some(x);
                }
            }
        }
        assert_eq!(got[0], Some(req));
        assert_eq!(got[1], Some(st));
    }

    #[test]
    fn the_reserved_status_byte_is_sent_as_zero_and_ignored() {
        // Byte 13 of the status payload carried the walker hitch mask: it is
        // sent as 0, and a frame with anything there (an older peer's mask)
        // still decodes, to the same status.
        let s = Status { seq: 3, state: 1, reason: 0, faults: 0, torque: true, motor_power: true, estop_pressed: false, brake_released: true, v_m_s: 0.1, omega_rad_s: 0.0, bumper: 0, cliff: 0, crc_errors: 0 };
        let mut out = [0u8; MAX_FRAME];
        let n = Frame::Status(s).encode(&mut out);
        assert_eq!(n, 4 + STATUS_LEN + 2, "the frame length is unchanged");
        assert_eq!(out[4 + 13], 0);
        out[4 + 13] = 0b11;
        let crc = crc16(&out[1..4 + STATUS_LEN]);
        out[n - 2..n].copy_from_slice(&crc.to_le_bytes());
        let mut p = FrameParser::default();
        assert_eq!(out[..n].iter().find_map(|&b| p.push(b)), Some(Frame::Status(s)));
    }

    #[test]
    fn corrupted_frame_is_rejected() {
        let mut out = [0u8; MAX_FRAME];
        let n = Frame::Request(MotionRequest { seq: 1, v_m_s: 0.1, omega_rad_s: 0.0, zone: Zone::Room, reset: false }).encode(&mut out);
        out[5] ^= 0x40;
        let mut p = FrameParser::default();
        assert!(out[..n].iter().all(|&b| p.push(b).is_none()));
        assert_eq!(p.crc_errors, 1);
    }
}
