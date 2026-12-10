//! Send / receive / reply messaging with the same semantics everywhere.
//!
//! - QNX (`target_os = "nto"` for 7.x, `"qnx"` for 8.0; build cfg `vigil_qnx`): native message passing (name_attach,
//!   MsgReceive, MsgReply, MsgSend) through a small C shim (`src/qnx`).
//! - Linux and others: Unix stream sockets that reproduce the QNX model.
//!   A client blocks in `send` until the server replies; the server may hold
//!   a `Receipt` and reply later (reply-driven scheduling, as on QNX).
//!
//! Every message carries a 4-byte header whose first u16 is `APP_MSG_TYPE`,
//! above the QNX system range 0..=511.

pub mod cli;
mod codec;
#[cfg(vigil_qnx)]
mod qnx;
#[cfg(not(vigil_qnx))]
mod unix;

pub use codec::{decode, encode, APP_MSG_TYPE, HEADER_LEN, MAX_MSG};

#[cfg(vigil_qnx)]
use qnx as imp;
#[cfg(not(vigil_qnx))]
use unix as imp;

use std::io;

/// Identifies a received message that still needs a reply.
#[derive(Debug)]
pub struct Receipt(imp::ReceiptInner);

/// Server side of a named endpoint.
pub struct Server(imp::ServerInner);

impl Server {
    /// Attach `name` (e.g. "vigil/radar0") in the default namespace.
    pub fn attach(name: &str) -> io::Result<Server> {
        imp::ServerInner::attach(name, None).map(Server)
    }

    /// Attach inside an explicit namespace directory (Linux backend; tests).
    pub fn attach_in(dir: &std::path::Path, name: &str) -> io::Result<Server> {
        imp::ServerInner::attach(name, Some(dir)).map(Server)
    }

    /// Block until a message arrives. The payload (header removed) is placed in `buf`.
    pub fn receive(&mut self, buf: &mut Vec<u8>) -> io::Result<Receipt> {
        self.0.receive(buf).map(Receipt)
    }

    /// Reply to a received message, unblocking its sender.
    pub fn reply(&mut self, receipt: Receipt, payload: &[u8]) -> io::Result<()> {
        self.0.reply(receipt.0, payload)
    }

    /// Serve typed requests forever, the server side of `Client::call`. Every
    /// decoded request gets `handle`'s reply and every undecodable one gets
    /// `bad`'s, so a sender is never left blocked (on QNX it stays
    /// REPLY-blocked until the server replies). A message whose header is not
    /// ours is dropped; any other receive or reply error ends the loop.
    pub fn serve<Req, Rep>(&mut self, mut handle: impl FnMut(Req) -> Rep, bad: impl Fn(String) -> Rep) -> io::Result<()>
    where
        Req: serde::de::DeserializeOwned,
        Rep: serde::Serialize,
    {
        let mut buf = Vec::new();
        loop {
            let receipt = match self.receive(&mut buf) {
                Ok(r) => r,
                Err(e) if e.kind() == io::ErrorKind::InvalidData => continue,
                Err(e) => return Err(e),
            };
            let rep = match decode::<Req>(&buf) {
                Ok(req) => handle(req),
                Err(e) => bad(format!("bad request: {e}")),
            };
            self.reply(receipt, &encode(&rep)?)?;
        }
    }
}

/// Client side: a connection to a named endpoint.
pub struct Client(imp::ClientInner);

impl Client {
    pub fn open(name: &str) -> io::Result<Client> {
        imp::ClientInner::open(name, None).map(Client)
    }

    pub fn open_in(dir: &std::path::Path, name: &str) -> io::Result<Client> {
        imp::ClientInner::open(name, Some(dir)).map(Client)
    }

    /// Send `payload` and block until the reply arrives in `reply`.
    pub fn send(&mut self, payload: &[u8], reply: &mut Vec<u8>) -> io::Result<()> {
        self.0.send(payload, reply)
    }

    /// Typed request/reply using the shared codec.
    pub fn call<Req: serde::Serialize, Rep: serde::de::DeserializeOwned>(
        &mut self,
        req: &Req,
    ) -> io::Result<Rep> {
        let mut out = Vec::new();
        self.send(&encode(req)?, &mut out)?;
        decode(&out)
    }
}
