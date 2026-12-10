//! Run a node behind a service name: receive, handle, reply, forever.
//!
//! Every received message gets a reply, also when it cannot be decoded, so
//! a sender is never left blocked (on QNX a sender stays REPLY-blocked until
//! the server replies).

use crate::node::{Envelope, EnvelopeRep, Node};
use std::io;
use std::path::Path;
use std::time::Instant;
use vigil_ipc::{decode, encode, Server};

/// The reply sent for a message that is not a valid request for this node.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BadRequest(pub String);

/// Handle one decoded envelope; returns the encoded reply.
pub fn handle_envelope<N: Node>(node: &mut N, payload: &[u8]) -> io::Result<Vec<u8>> {
    match decode::<Envelope<N::Req>>(payload) {
        Ok(Envelope::Work(req)) => {
            let t0 = Instant::now();
            let rep = node.handle(req);
            let node_ns = t0.elapsed().as_nanos() as u64;
            encode(&Ok::<_, BadRequest>(EnvelopeRep::Work { rep, node_ns }))
        }
        Ok(Envelope::Echo(bytes)) => encode(&Ok::<EnvelopeRep<N::Rep>, BadRequest>(EnvelopeRep::Echo(bytes))),
        Err(e) => encode(&Err::<EnvelopeRep<N::Rep>, _>(BadRequest(e.to_string()))),
    }
}

/// Attach `name` (in `dir` on Linux when given) and serve `node` until an IPC error.
pub fn serve<N: Node>(name: &str, dir: Option<&Path>, node: &mut N) -> io::Result<()> {
    let mut server = match dir {
        Some(d) => Server::attach_in(d, name)?,
        None => Server::attach(name)?,
    };
    let mut buf = Vec::new();
    loop {
        let receipt = match server.receive(&mut buf) {
            Ok(r) => r,
            // A foreign or malformed message was already rejected by the backend.
            Err(e) if e.kind() == io::ErrorKind::InvalidData => continue,
            Err(e) => return Err(e),
        };
        let reply = handle_envelope(node, &buf)?;
        server.reply(receipt, &reply)?;
    }
}
