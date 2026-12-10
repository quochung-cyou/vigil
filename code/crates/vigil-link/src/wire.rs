//! Framing on the gateway's TCP link: u32 little-endian length, then postcard.

use serde::{de::DeserializeOwned, Serialize};
use std::io::{self, Read, Write};

/// Largest frame accepted (a radar frame is a few tens of kB; a site map below 1 MB).
pub const MAX_FRAME: usize = 8 << 20;

pub fn write_frame<T: Serialize>(w: &mut impl Write, v: &T) -> io::Result<()> {
    let bytes = postcard::to_allocvec(v).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if bytes.len() > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "frame too large"));
    }
    w.write_all(&(bytes.len() as u32).to_le_bytes())?;
    w.write_all(&bytes)?;
    w.flush()
}

pub fn read_frame<T: DeserializeOwned>(r: &mut impl Read) -> io::Result<T> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    if n > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("frame of {n} bytes")));
    }
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf)?;
    postcard::from_bytes(&buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_and_reject_oversize_lengths() {
        let mut buf = Vec::new();
        write_frame(&mut buf, &("radar", 42u32, vec![1.5f32, 2.5])).unwrap();
        write_frame(&mut buf, &7u8).unwrap();
        let mut r = buf.as_slice();
        let a: (String, u32, Vec<f32>) = read_frame(&mut r).unwrap();
        assert_eq!(a, ("radar".to_string(), 42, vec![1.5, 2.5]));
        assert_eq!(read_frame::<u8>(&mut r).unwrap(), 7);
        let bad = ((MAX_FRAME + 1) as u32).to_le_bytes();
        assert_eq!(read_frame::<u8>(&mut bad.as_slice()).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }
}
