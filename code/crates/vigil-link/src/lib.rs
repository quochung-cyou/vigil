//! The authenticated links between Vigil's devices.
//!
//! - [`secure`]: Noise IK over TCP, both ends authenticated by their static
//!   keys (docs/devices/SECURITY.md).
//! - [`keepalive`]: TCP keepalive, so a half-open link is noticed in 120 s.
//! - [`wire`]: u32 length + postcard framing.
//! - [`site`]: the site link's messages, a site device to its gateway
//!   (docs/devices/UPLINK.md).
//!
//! vigil-nodes re-exports `secure`, `keepalive` and `wire` under the same names.

pub mod keepalive;
pub mod secure;
pub mod site;
pub mod wire;
