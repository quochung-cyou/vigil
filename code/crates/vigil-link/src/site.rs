//! The site link: a site device (robot, room node) to its site gateway, over
//! Noise IK ([`crate::secure`]). The gateway is the only device that talks to
//! the cloud; every other device hands it its outputs here.
//!
//! The device owns its messages' sequence numbers: it keeps its own durable
//! outbox and sends each message with the (source, seq) the cloud will see.
//! The gateway stores a message under exactly that pair, and answers a repeat
//! with `Duplicate`, so a resend after a dropped link or a restart of either end
//! never doubles anything; no reply cache is needed.
//!
//! The gateway knows each device by its Noise static key (an allow-list of
//! serial and key): a message whose `source` is not the serial of the key that
//! sent it is refused, so no device can speak for another.
//!
//! Frames are JSON inside the Noise session (`SecureStream::write_json`): the
//! contract's `UplinkBody` is an internally tagged enum, which postcard cannot
//! decode, and the cloud receives the same JSON.
//!
//! Staff commands come down the same way, asked for by the device: the gateway
//! keeps what the cloud lists for each room node (`UplinkAck.commands`) and
//! hands a node its own when it asks (`Commands`). The gateway cannot forge,
//! redirect or replay one; the node checks each (vigil-nodes command.rs). With
//! them comes the cloud's clock as the gateway last read it, so the node can
//! tell an expired command without trusting a clock of its own.

use serde::{Deserialize, Serialize};
use vigil_contract::{NodeCommand, Uplink};

/// A device to its gateway.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SiteReq {
    /// One output, with the device's own sequence number.
    Uplink(Uplink),
    /// The device's SiteMap (a robot): the newest replaces one not yet sent.
    Map { document: String },
    /// The staff commands the cloud holds for this device (a room node).
    Commands,
}

/// The gateway's answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SiteRep {
    /// Stored on the gateway; it will reach the cloud.
    Stored { seq: u64 },
    /// Already stored or delivered: the device may drop it.
    Duplicate { seq: u64 },
    MapStored,
    /// The gateway's outbox is at its hard limit: keep it and raise the local alarm path.
    Full,
    /// The gateway could not store it now (its storage failed): keep it and try again later.
    Retry(String),
    /// Not accepted (wrong source, not a site device's message); kept by the device, not resent.
    Refused(String),
    /// The cloud's unanswered staff commands for this device, as the gateway last
    /// heard them, in (claim, seq) order. `cloud_ms`: the cloud's clock now, as the
    /// gateway estimates it from the last answer's `Date` plus the time since, or
    /// `None` if the gateway has not heard from the cloud since it started.
    Commands { commands: Vec<NodeCommand>, cloud_ms: Option<i64> },
}

/// One line of the gateway's site allow-list: `SERIAL HEXKEY` (`#` starts a comment).
pub fn parse_allow_list(text: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut it = line.split_whitespace();
        let (Some(serial), Some(key), None) = (it.next(), it.next(), it.next()) else {
            return Err(format!("line {}: expected `SERIAL HEXKEY`", n + 1));
        };
        let key = crate::secure::unhex(key).map_err(|e| format!("line {}: {e}", n + 1))?;
        if key.len() != 32 {
            return Err(format!("line {}: a key is 32 bytes, got {}", n + 1, key.len()));
        }
        if out.iter().any(|(s, k)| s == serial || *k == key) {
            return Err(format!("line {}: {serial} or its key is listed twice", n + 1));
        }
        out.push((serial.to_string(), key));
    }
    if out.is_empty() {
        return Err("the site allow-list names no device".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_lists_need_one_serial_per_key() {
        let k1 = "11".repeat(32);
        let k2 = "22".repeat(32);
        let ok = parse_allow_list(&format!("# site devices\nVRB-0001 {k1}\nVRN-0002 {k2}  # bedroom\n")).unwrap();
        assert_eq!(ok.len(), 2);
        assert_eq!(ok[1].0, "VRN-0002");
        assert!(parse_allow_list(&format!("VRB-0001 {k1}\nVRB-0001 {k2}\n")).is_err(), "a serial twice");
        assert!(parse_allow_list(&format!("VRB-0001 {k1}\nVRN-0002 {k1}\n")).is_err(), "a key twice");
        assert!(parse_allow_list("VRB-0001 abcd\n").is_err(), "a short key");
        assert!(parse_allow_list("# nothing\n").is_err(), "an empty list");
    }
}
