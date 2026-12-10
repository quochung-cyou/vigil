//! The site link's device end (docs/devices/UPLINK.md).
//!
//! A site device (a robot, a room node) has no route to the cloud. Its
//! processes hand their outputs to the `vigil-sitelink` process
//! ([`SiteLink::enqueue`]); it keeps them in the device's own outbox (durable,
//! with the device's own sequence numbers) and forwards them, in order, to the
//! site gateway over Noise IK (vigil_link::site). It also sends the device's
//! heartbeat every `vigil_contract::HEARTBEAT_S` and a robot's map.
//!
//! Order matters: the gateway stores a message under its (source, seq) and
//! treats a number at or below the highest it has as a resend, so the device
//! sends strictly in sequence. The site network is local, so nothing waits for
//! a batch; an alarm goes out as soon as what is ahead of it has.

pub mod cli;
pub mod forwarder;
pub mod service;

pub use forwarder::{DeviceIdentity, Forwarder, Gateway, Step};
pub use service::{SiteLink, SiteLinkError, SERVICE};
