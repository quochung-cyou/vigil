//! The seam between the simulator and the product: the simulator produces
//! sensor data and calls the product only through a [`ProductBus`].
//!
//! - [`LocalBus`]: the nodes in this process (what vigil-world does today).
//! - [`IpcBus`]: vigil-ipc clients to the node services on the same machine
//!   (QNX native message passing on QNX); the gateway uses it.
//! - [`TcpBus`]: the host talking to the gateway inside the QNX VM, so every
//!   call crosses TCP, then MsgSend to a separate QNX process and back.
//!
//! All three run the same node code, so a run's outputs can be compared
//! one-for-one between them.

use crate::care::CareNode;
use crate::ceiling::CeilingNode;
use crate::msg::{CareRep, CareReq, CeilingRep, CeilingReq, HostRep, HostReq, RobotRep, RobotReq};
use crate::names;
use crate::node::{Envelope, EnvelopeRep, Node};
use crate::robot::RobotNode;
use crate::serve::BadRequest;
use crate::wire::{read_frame, write_frame};
use std::io;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use vigil_ipc::Client;

/// A reply and where its time went.
#[derive(Clone, Debug, PartialEq)]
pub struct Timed<T> {
    pub rep: T,
    /// Inside the node's handler.
    pub node_ns: u64,
    /// Around the native send/receive/reply round trip (None in-process).
    pub ipc_ns: Option<u64>,
    /// Around the whole call as the caller saw it.
    pub total_ns: u64,
}

pub trait ProductBus {
    fn ceiling(&mut self, req: CeilingReq) -> io::Result<Timed<CeilingRep>>;
    fn care(&mut self, req: CareReq) -> io::Result<Timed<CareRep>>;
    fn robot(&mut self, req: RobotReq) -> io::Result<Timed<RobotRep>>;

    /// The nodes run in this process (`LocalBus`): they open files where this
    /// process sees them, never at a remote node's own path
    /// (vigil-world's `WorldConfig::perception_model_on_node`).
    fn in_process(&self) -> bool;

    /// Several ceiling-node requests in order (one transport round trip where
    /// the bus supports it; each is still its own call on the node).
    fn ceiling_batch(&mut self, reqs: Vec<CeilingReq>) -> io::Result<Vec<Timed<CeilingRep>>> {
        reqs.into_iter().map(|r| self.ceiling(r)).collect()
    }

    /// Several robot-node requests in order (see `ceiling_batch`).
    fn robot_batch(&mut self, reqs: Vec<RobotReq>) -> io::Result<Vec<Timed<RobotRep>>> {
        reqs.into_iter().map(|r| self.robot(r)).collect()
    }

    /// The nodes themselves, when they run in this process (`LocalBus`), for
    /// the simulator's checkpoint (crate::checkpoint). A bus to other
    /// processes answers None, and a run on it cannot be checkpointed: no
    /// wire message asks a node for its state.
    #[cfg(feature = "sim-checkpoint")]
    fn local_nodes(&mut self) -> Option<&mut LocalBus> {
        None
    }
}

// ---- in-process -----------------------------------------------------------

#[derive(Default)]
pub struct LocalBus {
    pub(crate) ceiling: CeilingNode,
    pub(crate) care: CareNode,
    pub(crate) robot: RobotNode,
}

fn local<N: Node>(node: &mut N, req: N::Req) -> Timed<N::Rep> {
    let t0 = Instant::now();
    let rep = node.handle(req);
    let ns = t0.elapsed().as_nanos() as u64;
    Timed { rep, node_ns: ns, ipc_ns: None, total_ns: ns }
}

impl ProductBus for LocalBus {
    fn in_process(&self) -> bool {
        true
    }
    #[cfg(feature = "sim-checkpoint")]
    fn local_nodes(&mut self) -> Option<&mut LocalBus> {
        Some(self)
    }
    fn ceiling(&mut self, req: CeilingReq) -> io::Result<Timed<CeilingRep>> {
        Ok(local(&mut self.ceiling, req))
    }
    fn care(&mut self, req: CareReq) -> io::Result<Timed<CareRep>> {
        Ok(local(&mut self.care, req))
    }
    fn robot(&mut self, req: RobotReq) -> io::Result<Timed<RobotRep>> {
        Ok(local(&mut self.robot, req))
    }
}

// ---- native IPC to node processes -----------------------------------------

/// Clients to the three node services (opened lazily, kept open).
pub struct IpcBus {
    dir: Option<PathBuf>,
    ceiling: Option<Client>,
    care: Option<Client>,
    robot: Option<Client>,
}

impl IpcBus {
    /// `dir`: the Linux backend's namespace directory (None = the default; ignored on QNX).
    pub fn new(dir: Option<&Path>) -> Self {
        IpcBus { dir: dir.map(Path::to_path_buf), ceiling: None, care: None, robot: None }
    }

    /// The namespace directory this bus's services are in (Linux backend).
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    fn open(dir: Option<&Path>, name: &str) -> io::Result<Client> {
        match dir {
            Some(d) => Client::open_in(d, name),
            None => Client::open(name),
        }
    }

    /// One typed request over an open (or newly opened) connection.
    fn call<Req: serde::Serialize, Rep: serde::de::DeserializeOwned>(
        slot: &mut Option<Client>,
        dir: Option<&Path>,
        name: &str,
        req: Req,
    ) -> io::Result<Timed<Rep>> {
        if slot.is_none() {
            *slot = Some(Self::open(dir, name)?);
        }
        let client = slot.as_mut().expect("opened above");
        let t0 = Instant::now();
        let rep: Result<EnvelopeRep<Rep>, BadRequest> = client.call(&Envelope::Work(req))?;
        let ipc_ns = t0.elapsed().as_nanos() as u64;
        match rep {
            Ok(EnvelopeRep::Work { rep, node_ns }) => Ok(Timed { rep, node_ns, ipc_ns: Some(ipc_ns), total_ns: ipc_ns }),
            Ok(EnvelopeRep::Echo(_)) => Err(io::Error::new(io::ErrorKind::InvalidData, format!("{name}: echo reply to a work request"))),
            Err(BadRequest(e)) => Err(io::Error::new(io::ErrorKind::InvalidData, format!("{name} rejected the request: {e}"))),
        }
    }

    /// `count` round trips of a `payload`-byte echo to `name`, in ns.
    pub fn echo_bench(&mut self, name: &str, payload: usize, count: usize) -> io::Result<Vec<u64>> {
        let mut client = Self::open(self.dir.as_deref(), name)?;
        let bytes = vec![0xA5u8; payload];
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let t0 = Instant::now();
            // The node type does not matter for an echo; decode as an echo of unit work.
            let rep: Result<EnvelopeRep<()>, BadRequest> = client.call(&Envelope::<()>::Echo(bytes.clone()))?;
            out.push(t0.elapsed().as_nanos() as u64);
            match rep {
                Ok(EnvelopeRep::Echo(b)) if b.len() == payload => {}
                _ => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{name}: bad echo"))),
            }
        }
        Ok(out)
    }
}

impl ProductBus for IpcBus {
    fn in_process(&self) -> bool {
        false
    }
    fn ceiling(&mut self, req: CeilingReq) -> io::Result<Timed<CeilingRep>> {
        Self::call(&mut self.ceiling, self.dir.as_deref(), names::CEILING, req)
    }
    fn care(&mut self, req: CareReq) -> io::Result<Timed<CareRep>> {
        Self::call(&mut self.care, self.dir.as_deref(), names::CARE, req)
    }
    fn robot(&mut self, req: RobotReq) -> io::Result<Timed<RobotRep>> {
        Self::call(&mut self.robot, self.dir.as_deref(), names::ROBOT, req)
    }
}

// ---- host to the gateway in the QNX VM ------------------------------------

enum Link {
    Plain(TcpStream),
    /// Noise IK (secure.rs): the gateway's pinned key, this host's allowed key.
    Secure(Box<crate::secure::SecureStream<TcpStream>>),
}

/// How the link is (re)made: what a reconnect needs to repeat.
enum Endpoint {
    Plain,
    Secure { host_private: Vec<u8>, gateway_public: Vec<u8> },
}

/// The host's end of the gateway link. Every request goes as
/// `HostReq::Once` (this bus's session, seq 1, 2, …). If the link drops before
/// the reply arrives, the bus reconnects (a fresh Noise IK handshake on a
/// secure link) and resends the same envelope; the gateway answers a resend
/// with the reply it kept, so no request runs twice. It keeps trying for
/// `VIGIL_GATEWAY_RECONNECT_S` (default 1800 s), backing off to 30 s.
pub struct TcpBus {
    addr: String,
    endpoint: Endpoint,
    link: Option<Link>,
    session: u64,
    seq: u64,
    window: Duration,
    reply_timeout: Duration,
    idle_reopen: Duration,
    /// When the link last carried a reply (or was made).
    last_used: Instant,
    reconnects: Arc<AtomicU64>,
}

/// Seconds a request keeps reconnecting before it fails.
pub const RECONNECT_ENV: &str = "VIGIL_GATEWAY_RECONNECT_S";
const RECONNECT_DEFAULT_S: u64 = 1800;
const BACKOFF_MAX: Duration = Duration::from_secs(30);

/// Seconds without a byte from the gateway, while a reply is due, after which
/// the link counts as lost (reconnect, resend; exactly once, so safe).
pub const REPLY_TIMEOUT_ENV: &str = "VIGIL_GATEWAY_REPLY_TIMEOUT_S";
/// [D] 300 s. The longest requests measured on QNX are a 100-frame radar
/// batch, 44.5 s, at host load 85-90 (docs/results/qnx/qnx_run.json, run
/// 1ee7209), and one camera inference under TCG, 23.2 s, at load about 90 (the
/// 2026-11-11 closed-loop probe). At load 114-122 QEMU got half the CPU it had
/// then, about 75 s for that batch, so 300 s is a margin of 4 or more.
/// Without a timeout, a link that a starved emulator (or a real site network)
/// stalls without closing blocks until the TCP stack gives up: 15-75 min in
/// the f6b47c4 run. A request that really runs longer than this stays correct,
/// only slower: the resend waits for the gateway to finish, then gets the kept
/// reply.
const REPLY_TIMEOUT_DEFAULT_S: u64 = 300;

/// [D] A link idle this long is reopened before the next request instead of
/// reused: half the gateway's default idle timeout (gateway.rs,
/// VIGIL_GATEWAY_IDLE_S = 120 s), so the gateway's idle close is never met
/// mid-request and the reconnect count counts link faults only.
const IDLE_REOPEN_DEFAULT: Duration = Duration::from_secs(60);

/// A session id for this client: random (std's per-process random hash keys)
/// mixed with the time and the process id, so a restarted client is a new session.
fn new_session() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    h.write_u32(std::process::id());
    h.finish()
}

/// The link is gone (or not up yet); reconnecting may help.
fn is_link_error(e: &io::Error) -> bool {
    use io::ErrorKind::*;
    // WouldBlock: a read past the reply timeout (a handshake's, on reconnect).
    matches!(
        e.kind(),
        UnexpectedEof | ConnectionReset | ConnectionAborted | BrokenPipe | TimedOut | WouldBlock | NotConnected | ConnectionRefused
    )
}

impl TcpBus {
    /// Plaintext (a loopback or lab-VM gateway started without --key).
    pub fn connect(addr: &str) -> io::Result<Self> {
        Self::open(addr, Endpoint::Plain)
    }

    /// Authenticated and encrypted: `host_private` is this host's static key,
    /// `gateway_public` the key pinned for the gateway at commissioning.
    pub fn connect_secure(addr: &str, host_private: &[u8], gateway_public: &[u8]) -> io::Result<Self> {
        Self::open(addr, Endpoint::Secure { host_private: host_private.to_vec(), gateway_public: gateway_public.to_vec() })
    }

    fn open(addr: &str, endpoint: Endpoint) -> io::Result<Self> {
        let secs = |var: &str, default: u64| std::env::var(var).ok().and_then(|v| v.parse().ok()).unwrap_or(default);
        let reply_timeout = Duration::from_secs(secs(REPLY_TIMEOUT_ENV, REPLY_TIMEOUT_DEFAULT_S));
        let link = Self::dial(addr, &endpoint, reply_timeout)?;
        Ok(TcpBus {
            addr: addr.to_string(),
            endpoint,
            link: Some(link),
            session: new_session(),
            seq: 0,
            window: Duration::from_secs(secs(RECONNECT_ENV, RECONNECT_DEFAULT_S)),
            reply_timeout,
            idle_reopen: IDLE_REOPEN_DEFAULT,
            last_used: Instant::now(),
            reconnects: Arc::default(),
        })
    }

    fn dial(addr: &str, endpoint: &Endpoint, reply_timeout: Duration) -> io::Result<Link> {
        let stream = TcpStream::connect(addr)?;
        stream.set_nodelay(true)?;
        crate::keepalive::enable_or_warn(&stream, "vigil-nodes");
        // Bounds every read, the handshake's included: a stalled link fails
        // in `reply_timeout` instead of whenever the TCP stack gives up.
        stream.set_read_timeout(Some(reply_timeout))?;
        Ok(match endpoint {
            Endpoint::Plain => Link::Plain(stream),
            Endpoint::Secure { host_private, gateway_public } => {
                Link::Secure(Box::new(crate::secure::SecureStream::initiate(stream, host_private, gateway_public)?))
            }
        })
    }

    /// How long a request keeps reconnecting before it fails (default
    /// `VIGIL_GATEWAY_RECONNECT_S`, or 1800 s).
    pub fn reconnect_window(mut self, window: Duration) -> Self {
        self.window = window;
        self
    }

    /// A link idle this long is closed and made again before the next request
    /// (default 60 s; keep it under the gateway's idle timeout).
    pub fn idle_reopen(mut self, idle: Duration) -> Self {
        self.idle_reopen = idle;
        self
    }

    /// How long a reply may go without a byte before the link counts as lost
    /// (default `VIGIL_GATEWAY_REPLY_TIMEOUT_S`, or 300 s).
    pub fn reply_timeout(mut self, timeout: Duration) -> io::Result<Self> {
        self.reply_timeout = timeout;
        match self.link.as_ref() {
            Some(Link::Plain(s)) => s.set_read_timeout(Some(timeout))?,
            Some(Link::Secure(s)) => s.get_ref().set_read_timeout(Some(timeout))?,
            None => {}
        }
        Ok(self)
    }

    /// How many times this bus has reconnected after a dropped link (shared, so
    /// it can still be read after the bus is handed to a world).
    pub fn reconnect_counter(&self) -> Arc<AtomicU64> {
        self.reconnects.clone()
    }

    pub fn request(&mut self, req: &HostReq) -> io::Result<(HostRep, u64)> {
        self.call(req.clone())
    }

    fn call(&mut self, req: HostReq) -> io::Result<(HostRep, u64)> {
        let t0 = Instant::now();
        self.seq += 1;
        let seq = self.seq;
        let env = HostReq::Once { session: self.session, seq, req: Box::new(req) };
        let mut attempts = 0u32;
        // The reconnect window runs from the first lost link, not from the
        // request: on a starved VM a request can wait minutes for its reply
        // before the link drops, and that wait is not reconnecting time.
        let mut lost_at: Option<Instant> = None;
        loop {
            let lost = match self.exchange(&env) {
                Ok(HostRep::Once { seq: s, rep }) if s == seq => return Ok((*rep, t0.elapsed().as_nanos() as u64)),
                Ok(HostRep::Error(e)) => return Err(io::Error::other(format!("gateway {}: {} refused: {e}", self.addr, env.label()))),
                Ok(other) => {
                    let text: String = format!("{other:?}").chars().take(200).collect();
                    return Err(io::Error::new(io::ErrorKind::InvalidData, format!("gateway {}: reply to {} is not its Once: {text}", self.addr, env.label())));
                }
                Err(e) if is_link_error(&e) => e,
                Err(e) => return Err(io::Error::new(e.kind(), format!("gateway {}: {}: {e}", self.addr, env.label()))),
            };
            self.link = None;
            let since = *lost_at.get_or_insert_with(Instant::now);
            if since.elapsed() >= self.window {
                return Err(io::Error::new(
                    lost.kind(),
                    format!(
                        "gateway {} closed the link during {}: {lost}; {attempts} reconnect attempts over {} s failed",
                        self.addr,
                        env.label(),
                        since.elapsed().as_secs()
                    ),
                ));
            }
            attempts += 1;
            let wait = (Duration::from_millis(100) * 2u32.pow(attempts.min(9))).min(BACKOFF_MAX);
            eprintln!(
                "vigil-nodes: gateway {} link lost during {} (attempt {attempts}): {lost}; reconnecting in {:.1} s",
                self.addr,
                env.label(),
                wait.as_secs_f32()
            );
            std::thread::sleep(wait);
        }
    }

    /// One envelope out, its reply back, on the link (made again if it was lost).
    fn exchange(&mut self, env: &HostReq) -> io::Result<HostRep> {
        if self.link.is_some() && self.last_used.elapsed() >= self.idle_reopen {
            // Idle past half the gateway's idle timeout: start a fresh link
            // rather than meet its idle close (not a fault, not counted).
            // Close the old one first: the gateway serves one connection at a
            // time, and only the close sends it back to accepting the new one.
            self.link = None;
            self.link = Some(Self::dial(&self.addr, &self.endpoint, self.reply_timeout)?);
            self.last_used = Instant::now();
        }
        if self.link.is_none() {
            self.link = Some(Self::dial(&self.addr, &self.endpoint, self.reply_timeout)?);
            let n = self.reconnects.fetch_add(1, Ordering::Relaxed) + 1;
            eprintln!("vigil-nodes: gateway {} reconnected ({n} so far)", self.addr);
        }
        let rep = match self.link.as_mut().expect("link made above") {
            Link::Plain(s) => write_frame(s, env).and_then(|()| read_frame(s)),
            Link::Secure(s) => s.write_frame(env).and_then(|()| s.read_frame()),
        };
        let rep = rep.map_err(|e| match e.kind() {
            // A read past the reply timeout (EAGAIN on Unix, ETIMEDOUT elsewhere).
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
                io::Error::new(io::ErrorKind::TimedOut, format!("no reply byte for {} s", self.reply_timeout.as_secs()))
            }
            _ => e,
        })?;
        self.last_used = Instant::now();
        Ok(rep)
    }

    fn unexpected(rep: HostRep) -> io::Error {
        match rep {
            HostRep::Error(e) => io::Error::other(format!("gateway: {e}")),
            other => io::Error::new(io::ErrorKind::InvalidData, format!("gateway: unexpected reply {other:?}")),
        }
    }
}

impl ProductBus for TcpBus {
    fn in_process(&self) -> bool {
        false
    }
    fn ceiling(&mut self, req: CeilingReq) -> io::Result<Timed<CeilingRep>> {
        match self.call(HostReq::Ceiling(req))? {
            (HostRep::Ceiling { rep, node_ns, ipc_ns }, total_ns) => Ok(Timed { rep, node_ns, ipc_ns: Some(ipc_ns), total_ns }),
            (other, _) => Err(Self::unexpected(other)),
        }
    }
    fn care(&mut self, req: CareReq) -> io::Result<Timed<CareRep>> {
        match self.call(HostReq::Care(req))? {
            (HostRep::Care { rep, node_ns, ipc_ns }, total_ns) => Ok(Timed { rep, node_ns, ipc_ns: Some(ipc_ns), total_ns }),
            (other, _) => Err(Self::unexpected(other)),
        }
    }
    fn robot(&mut self, req: RobotReq) -> io::Result<Timed<RobotRep>> {
        match self.call(HostReq::Robot(req))? {
            (HostRep::Robot { rep, node_ns, ipc_ns }, total_ns) => Ok(Timed { rep, node_ns, ipc_ns: Some(ipc_ns), total_ns }),
            (other, _) => Err(Self::unexpected(other)),
        }
    }

    fn ceiling_batch(&mut self, reqs: Vec<CeilingReq>) -> io::Result<Vec<Timed<CeilingRep>>> {
        let n = reqs.len().max(1) as u64;
        let (reps, total_ns) = self.batch(reqs.into_iter().map(HostReq::Ceiling).collect())?;
        reps.into_iter()
            .map(|r| match r {
                HostRep::Ceiling { rep, node_ns, ipc_ns } => Ok(Timed { rep, node_ns, ipc_ns: Some(ipc_ns), total_ns: total_ns / n }),
                other => Err(Self::unexpected(other)),
            })
            .collect()
    }

    fn robot_batch(&mut self, reqs: Vec<RobotReq>) -> io::Result<Vec<Timed<RobotRep>>> {
        let n = reqs.len().max(1) as u64;
        let (reps, total_ns) = self.batch(reqs.into_iter().map(HostReq::Robot).collect())?;
        reps.into_iter()
            .map(|r| match r {
                HostRep::Robot { rep, node_ns, ipc_ns } => Ok(Timed { rep, node_ns, ipc_ns: Some(ipc_ns), total_ns: total_ns / n }),
                other => Err(Self::unexpected(other)),
            })
            .collect()
    }
}

impl TcpBus {
    /// One TCP round trip for `reqs` (each still its own MsgSend on QNX).
    /// `total_ns` per reply is the batch's time divided evenly.
    fn batch(&mut self, reqs: Vec<HostReq>) -> io::Result<(Vec<HostRep>, u64)> {
        let n = reqs.len();
        match self.call(HostReq::Batch(reqs))? {
            (HostRep::Batch(reps), total) if reps.len() == n => Ok((reps, total)),
            (other, _) => Err(Self::unexpected(other)),
        }
    }
}
