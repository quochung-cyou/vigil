//! Site gateway to Vigil Cloud (docs/devices/UPLINK.md).
//!
//! The room nodes and robots have no internet route; the site's gateway
//! (on the Room Compute Unit, docs/devices/RCU.md) is the only device that
//! talks to the cloud. This crate is that path:
//! - [`outbox`]: durable store-and-forward with per-source sequence numbers;
//! - [`client`]: HTTPS (rustls) calls of the cloud's device protocol;
//! - [`sender`]: when to send, backoff, credential bootstrap, the gateway's own heartbeat;
//! - [`maps`]: the robots' SiteMaps waiting for `POST /device/v1/maps`;
//! - [`service`]: the `vigil-uplink` process other processes enqueue into, and [`cli`] its command line.

pub mod cli;
pub mod client;
pub mod commands;
pub mod maps;
pub mod outbox;
pub mod sender;
pub mod service;
pub mod site;

pub use client::CloudClient;
pub use commands::CommandBox;
pub use maps::{MapSlot, PendingMap};
pub use outbox::{Limits, Outbox};
pub use sender::{check_ack, DeadLetters, Identity, Policy, Step, Uplinker};
