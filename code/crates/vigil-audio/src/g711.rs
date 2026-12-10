//! ITU-T G.711 (11/1988) µ-law PCM: 8 kHz, 8 bits per sample, 64 kbit/s,
//! the telephone codec every nurse-call and SIP intercom supports.
//!
//! Encoder and decoder follow the standard's segment law (bias 0x84, 8
//! segments, sign bit, bits inverted on the line). The decoder output is the
//! standard's reconstruction value for each code word.

const BIAS: i32 = 0x84;
const CLIP: i32 = 32635;

pub fn encode(sample: i16) -> u8 {
    let mut s = sample as i32;
    let sign = if s < 0 {
        s = -s;
        0x80
    } else {
        0x00
    };
    if s > CLIP {
        s = CLIP;
    }
    s += BIAS;
    let mut exponent = 7;
    let mut mask = 0x4000;
    while exponent > 0 && s & mask == 0 {
        exponent -= 1;
        mask >>= 1;
    }
    let mantissa = (s >> (exponent + 3)) & 0x0F;
    !((sign | (exponent << 4) | mantissa) as u8)
}

pub fn decode(code: u8) -> i16 {
    let u = !code as i32;
    let sign = u & 0x80;
    let exponent = (u >> 4) & 0x07;
    let mantissa = u & 0x0F;
    let magnitude = (((mantissa << 3) + BIAS) << exponent) - BIAS;
    (if sign != 0 { -magnitude } else { magnitude }) as i16
}

/// 20 ms frames at 8 kHz [D]: the RTP packetisation interval of RFC 3551 for PCMU.
pub const FRAME_SAMPLES: usize = 160;
pub const SAMPLE_RATE_HZ: u32 = 8000;
/// Passband of a G.711 channel per ITU-T G.712 (300-3400 Hz).
pub const PASSBAND_HZ: (f64, f64) = (300.0, 3400.0);

pub fn encode_frame(pcm: &[i16]) -> Vec<u8> {
    pcm.iter().map(|&s| encode(s)).collect()
}

pub fn decode_frame(bytes: &[u8]) -> Vec<i16> {
    bytes.iter().map(|&b| decode(b)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_words_of_the_standard() {
        // Silence encodes to 0xFF; full scale to 0x80 / 0x00 (sign bit, inverted line code).
        assert_eq!(encode(0), 0xFF);
        assert_eq!(encode(32767), 0x80);
        assert_eq!(encode(-32768), 0x00);
        assert_eq!(decode(0xFF), 0);
        assert_eq!(decode(0x80), 32124);
        assert_eq!(decode(0x00), -32124);
    }

    #[test]
    fn every_code_word_round_trips_and_the_quantisation_error_is_logarithmic() {
        for c in 0..=255u8 {
            if c == 0x7F {
                continue; // "negative zero" decodes to 0, which encodes as 0xFF
            }
            assert_eq!(encode(decode(c)), c, "code {c:#x}");
        }
        // Relative error stays within one segment step (about 1/16 of the value) above the first segment.
        for s in [500i16, 2000, 8000, 20000] {
            let e = (decode(encode(s)) as f64 - s as f64).abs() / s as f64;
            assert!(e < 0.07, "{s}: {e}");
        }
    }
}
