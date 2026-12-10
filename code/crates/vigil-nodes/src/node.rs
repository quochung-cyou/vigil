//! A node is a request handler around one piece of product code. The same
//! handler runs in-process (bus::LocalBus) or behind a service name
//! (serve::serve), so both paths execute identical code.

use serde::{de::DeserializeOwned, Serialize};

pub trait Node {
    type Req: Serialize + DeserializeOwned;
    type Rep: Serialize + DeserializeOwned;
    fn handle(&mut self, req: Self::Req) -> Self::Rep;
}

/// A node's request type wrapped with an empty-payload probe, so the
/// gateway can measure pure message-passing round trips on the real channel.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Envelope<R> {
    Work(R),
    /// Reply immediately with the same bytes (IPC round-trip measurement).
    Echo(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum EnvelopeRep<R> {
    Work { rep: R, node_ns: u64 },
    Echo(Vec<u8>),
}
