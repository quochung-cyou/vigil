//! Message header and payload encoding (postcard over serde).

use std::io;

/// Application message type: above the QNX system range 0..=511.
pub const APP_MSG_TYPE: u16 = 0x1000;
/// Header: u16 type, u16 reserved (little endian).
pub const HEADER_LEN: usize = 4;
/// Largest message (header + payload) either side will accept.
pub const MAX_MSG: usize = 1 << 20;

pub fn header() -> [u8; HEADER_LEN] {
    let t = APP_MSG_TYPE.to_le_bytes();
    [t[0], t[1], 0, 0]
}

pub fn check_header(msg: &[u8]) -> io::Result<&[u8]> {
    if msg.len() < HEADER_LEN || u16::from_le_bytes([msg[0], msg[1]]) != APP_MSG_TYPE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a vigil message",
        ));
    }
    Ok(&msg[HEADER_LEN..])
}

pub fn encode<T: serde::Serialize>(v: &T) -> io::Result<Vec<u8>> {
    postcard::to_stdvec(v).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub fn decode<T: serde::de::DeserializeOwned>(b: &[u8]) -> io::Result<T> {
    postcard::from_bytes(b).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}
