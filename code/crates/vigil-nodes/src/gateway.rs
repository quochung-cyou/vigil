//! The gateway process: TCP from the host (simulator / recorder) in, native
//! message passing to the node processes out. One host connection at a time;
//! requests are handled in order, as the nodes' state machines need.

use crate::bus::{IpcBus, ProductBus, Timed};
use crate::msg::{HostRep, HostReq};
use crate::names;
use crate::wire::{read_frame, write_frame};
use std::collections::HashMap;
use std::io;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Who sent a request: a host's authenticated Noise static key (secure.rs,
/// checked against the allow-list), or the one plaintext host (loopback, or
/// --insecure-plaintext on a lab VM).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Peer {
    Plain,
    Key(Vec<u8>),
}

/// Exactly-once bookkeeping, readable while the gateway serves (tests, diagnostics).
#[derive(Debug, Default)]
pub struct GatewayCounters {
    /// `HostReq::Once` requests run on the nodes.
    pub executed: AtomicU64,
    /// Resends answered with the kept reply, without running anything.
    pub resent: AtomicU64,
    /// Connections closed because no request byte came for the idle timeout.
    pub idle_closes: AtomicU64,
    /// Connections closed because a reply could not be written for the idle
    /// timeout (the reply stays kept for the host's resend).
    pub stalled_writes: AtomicU64,
}

/// Seconds a connection may go without a request byte (or without taking a
/// reply) before the gateway closes it and serves the next host connection.
pub const IDLE_ENV: &str = "VIGIL_GATEWAY_IDLE_S";
/// [D] 120 s. The gateway serves one connection at a time, so a connection
/// that the network stalls without closing would otherwise hold it until the
/// TCP stack gives up: 15-75 min under QEMU's user-mode network in the f6b47c4
/// run. A real site network can stall the same way. TCP keepalive (idle 60 s,
/// 6 × 10 s) does not catch it when whoever stalls still answers the probes,
/// as QEMU's network does. 120 s is longer than any gap between a host's
/// requests on one link, because the host reopens a link idle for 60 s itself
/// (bus.rs, IDLE_REOPEN). A host idle longer than this just reconnects on its
/// next request, and exactly once makes that safe.
const IDLE_DEFAULT_S: u64 = 120;

/// Why a connection ended, for the log and the counters.
fn ended(counters: &GatewayCounters, e: &io::Error, writing: bool, idle: Duration) -> String {
    match (e.kind(), writing) {
        (io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut, false) => {
            counters.idle_closes.fetch_add(1, Ordering::Relaxed);
            format!("no request byte for {} s, closing", idle.as_secs())
        }
        (io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut, true) => {
            counters.stalled_writes.fetch_add(1, Ordering::Relaxed);
            format!("reply not taken for {} s, closing (the reply is kept for the resend)", idle.as_secs())
        }
        _ => format!("connection ended: {e}"),
    }
}

pub struct Gateway {
    bus: IpcBus,
    /// Per host: its session, the last `seq` run, and that request's reply.
    /// One reply per allowed key; it outlives the connections, so a host that
    /// reconnects after a dropped link gets its reply instead of a second run.
    /// A restart of the gateway process loses it (docs/devices/SECURITY.md).
    last: HashMap<Peer, (u64, u64, HostRep)>,
    counters: Arc<GatewayCounters>,
    /// HIL: the room-node runtime's feed, opened on the first `HostReq::Feed`.
    feed: Option<crate::sources::FeedClient>,
    /// Whether `HostReq::Feed` is taken (`--hil-feed`); off, it is refused.
    hil_feed: bool,
    /// Read and write timeout of every host connection.
    idle: Duration,
}

/// The reply to `HostReq::Feed` from a gateway started without `--hil-feed`.
pub const FEED_REFUSED: &str = "room feed: gateway started without --hil-feed";

fn ipc(t: &Timed<impl Sized>) -> u64 {
    t.ipc_ns.unwrap_or(t.total_ns)
}

impl Gateway {
    pub fn new(bus: IpcBus) -> Self {
        let idle = std::env::var(IDLE_ENV).ok().and_then(|v| v.parse().ok()).unwrap_or(IDLE_DEFAULT_S);
        Gateway { bus, last: HashMap::new(), counters: Arc::default(), feed: None, hil_feed: false, idle: Duration::from_secs(idle) }
    }

    /// Read and write timeout of every host connection (default
    /// `VIGIL_GATEWAY_IDLE_S`, or 120 s).
    pub fn idle_timeout(mut self, idle: Duration) -> Self {
        self.idle = idle;
        self
    }

    /// Take `HostReq::Feed`, the HIL's sensor frames into the room-node
    /// runtime's feed (`--hil-feed`). Off by default: a host could otherwise
    /// push camera frames into the product's runtime, so a gateway without it
    /// answers Feed with [`FEED_REFUSED`] and pushes nothing.
    pub fn hil_feed(mut self, on: bool) -> Self {
        self.hil_feed = on;
        self
    }

    /// Keepalive, no delay, and the idle timeouts on an accepted connection.
    fn tune(&self, stream: &TcpStream) -> io::Result<()> {
        stream.set_nodelay(true)?;
        crate::keepalive::enable_or_warn(stream, "gateway");
        stream.set_read_timeout(Some(self.idle))?;
        stream.set_write_timeout(Some(self.idle))
    }

    /// Push one simulator frame into the room-node runtime's feed (HIL).
    fn feed(&mut self, frame: crate::sources::SensorFrame) -> io::Result<HostRep> {
        if self.feed.is_none() {
            self.feed = Some(crate::sources::FeedClient::open(self.bus.dir())?);
        }
        let pushed = self.feed.as_mut().expect("opened above").push(frame);
        if pushed.is_err() {
            // The runtime restarted (the supervisor's job): reopen on the next frame.
            self.feed = None;
        }
        pushed.map(|()| HostRep::Fed)
    }

    pub fn counters(&self) -> Arc<GatewayCounters> {
        self.counters.clone()
    }

    /// A request from the plaintext host (and in-process callers).
    pub fn handle(&mut self, req: HostReq) -> HostRep {
        self.handle_from(&Peer::Plain, req)
    }

    /// A request from `peer`: `HostReq::Once` runs at most once per (peer,
    /// session, seq); anything else runs as it comes.
    pub fn handle_from(&mut self, peer: &Peer, req: HostReq) -> HostRep {
        match req {
            HostReq::Once { session, seq, req } => self.once(peer, session, seq, *req),
            other => self.execute(other),
        }
    }

    fn once(&mut self, peer: &Peer, session: u64, seq: u64, req: HostReq) -> HostRep {
        if matches!(req, HostReq::Once { .. }) {
            return HostRep::Error("nested Once".into());
        }
        match self.last.get(peer) {
            Some((s, q, rep)) if *s == session && *q == seq => {
                self.counters.resent.fetch_add(1, Ordering::Relaxed);
                return HostRep::Once { seq, rep: Box::new(rep.clone()) };
            }
            Some((s, q, _)) if *s == session && seq != q + 1 => {
                return HostRep::Error(format!("{}: out of order, the last request run was seq {q}", req.label()));
            }
            // seq == last + 1, or a new session: the client restarted.
            _ => {}
        }
        let rep = self.execute(req);
        self.counters.executed.fetch_add(1, Ordering::Relaxed);
        self.last.insert(peer.clone(), (session, seq, rep.clone()));
        HostRep::Once { seq, rep: Box::new(rep) }
    }

    fn execute(&mut self, req: HostReq) -> HostRep {
        let out = match req {
            HostReq::Ceiling(r) => self.bus.ceiling(r).map(|t| HostRep::Ceiling { node_ns: t.node_ns, ipc_ns: ipc(&t), rep: t.rep }),
            HostReq::Care(r) => self.bus.care(r).map(|t| HostRep::Care { node_ns: t.node_ns, ipc_ns: ipc(&t), rep: t.rep }),
            HostReq::Robot(r) => self.bus.robot(r).map(|t| HostRep::Robot { node_ns: t.node_ns, ipc_ns: ipc(&t), rep: t.rep }),
            HostReq::IpcBench { payload, count } => {
                let mut results = Vec::new();
                for name in [names::CEILING, names::CARE, names::ROBOT] {
                    match self.bus.echo_bench(name, payload as usize, count as usize) {
                        Ok(rt) => results.push((name.to_string(), rt)),
                        Err(e) => return HostRep::Error(format!("{name}: {e}")),
                    }
                }
                Ok(HostRep::IpcBench { results })
            }
            HostReq::Ping => Ok(HostRep::Pong {
                os: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            }),
            HostReq::Batch(reqs) => {
                if reqs.iter().any(|r| matches!(r, HostReq::Batch(_) | HostReq::Once { .. })) {
                    return HostRep::Error("nested batch or Once inside a batch".into());
                }
                Ok(HostRep::Batch(reqs.into_iter().map(|r| self.execute(r)).collect()))
            }
            HostReq::Once { .. } => Ok(HostRep::Error("nested Once".into())),
            HostReq::Feed(frame) if self.hil_feed => self.feed(frame),
            HostReq::Feed(_) => Ok(HostRep::Error(FEED_REFUSED.into())),
        };
        out.unwrap_or_else(|e| HostRep::Error(e.to_string()))
    }

    fn serve_connection(&mut self, mut stream: TcpStream) -> io::Result<()> {
        self.tune(&stream)?;
        loop {
            let req: HostReq = match read_frame(&mut stream) {
                Ok(r) => r,
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                    eprintln!("gateway: host closed the connection");
                    return Ok(());
                }
                Err(e) => {
                    eprintln!("gateway: {}", ended(&self.counters, &e, false, self.idle));
                    return Ok(());
                }
            };
            let rep = self.handle_from(&Peer::Plain, req);
            if let Err(e) = write_frame(&mut stream, &rep) {
                eprintln!("gateway: {}", ended(&self.counters, &e, true, self.idle));
                return Ok(());
            }
        }
    }

    /// Accept authenticated, encrypted host connections (secure.rs) on `addr` forever.
    /// A host whose static key is not in `allowed` is disconnected after the handshake.
    pub fn serve_tcp_secure(&mut self, addr: &str, private: &[u8], allowed: &[Vec<u8>]) -> io::Result<()> {
        let listener = TcpListener::bind(addr)?;
        for stream in listener.incoming() {
            let stream = stream?;
            // One connection that fails its socket options (a peer that
            // connects and resets at once) must not stop the gateway.
            if let Err(e) = self.tune(&stream) {
                eprintln!("gateway: cannot set up a connection: {e}");
                continue;
            }
            let mut s = match crate::secure::SecureStream::respond(stream, private, allowed) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("gateway: refused: {e}");
                    continue;
                }
            };
            eprintln!("gateway: host {} connected", crate::secure::hex(&s.remote_static));
            let peer = Peer::Key(s.remote_static.clone());
            loop {
                let req: HostReq = match s.read_frame() {
                    Ok(r) => r,
                    Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                        eprintln!("gateway: host closed the connection");
                        break;
                    }
                    Err(e) => {
                        eprintln!("gateway: {}", ended(&self.counters, &e, false, self.idle));
                        break;
                    }
                };
                let rep = self.handle_from(&peer, req);
                if let Err(e) = s.write_frame(&rep) {
                    eprintln!("gateway: {}", ended(&self.counters, &e, true, self.idle));
                    break;
                }
            }
        }
        Ok(())
    }

    /// Accept host connections on `addr` forever (one at a time).
    pub fn serve_tcp(&mut self, addr: &str) -> io::Result<()> {
        let listener = TcpListener::bind(addr)?;
        for stream in listener.incoming() {
            if let Err(e) = self.serve_connection(stream?) {
                eprintln!("gateway: connection ended: {e}");
            }
        }
        Ok(())
    }
}
