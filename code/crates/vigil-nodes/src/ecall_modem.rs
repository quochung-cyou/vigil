//! The E-Call modem bridge on the Room Compute Unit (`ecall-modem`): the
//! receiver LaunchPad on its UART (vigil_ecall::modem, ::serial) to the
//! `vigil-ecall` service, and that service's events to the care rules.
//!
//! - Every packet the modem hears goes to `vigil-ecall` (`EcallReq::Heard`)
//!   with its RSSI and the Pi's monotonic time. The acknowledgement it returns
//!   goes straight back to the modem, before anything else, which transmits it
//!   if it is still inside the pendant's listen window (modem::ACK_DEADLINE_MS).
//! - Every product event (press, cancel, not heard, low battery) then goes to
//!   `vigil-care` (`CareReq::Device`), where it opens or updates an episode,
//!   and the care rules' reply (the alarm, the episode's record) to the site
//!   link for the staff phone ([`CareUplink`]).
//! - Every `TICK_S` the receiver's supervision check runs (`EcallReq::Tick`)
//!   and its events go the same way.
//! - The radio's calibration (vigil_ecall::calibration, ledger N-08): each packet
//!   goes as `EcallReq::Heard` with the modem's reading (its clock stamp and
//!   DEMMAFC0); after every `Hello` the modem gets the receiver's setting
//!   (`RadioReq::ModemReset`), and after an acknowledgement any new setting the
//!   receiver's discipline chose.
//!
//! The RCU's pairings are its own apartment's pendants (the receiver refuses
//! any other), so every event is for the local care rules. The site network,
//! in which other RCUs also hear a pendant, is not built (docs/devices/ECALL.md).
//!
//! [`handle`], [`modem_reset`] and [`supervise`] take the receiver's time from
//! their caller and reach `vigil-ecall` through an [`EcallLink`]. On the RCU,
//! [`run`] gives them the Pi's monotonic clock and the service over vigil-ipc.
//! The simulation's World gives them its own clock and the service in its
//! process (`EcallService`, the receiver with its radio's calibration), so a
//! simulated press goes through this same bridge (docs/devices/ECALL.md, "In
//! the World").

use crate::bus::{IpcBus, ProductBus};
use crate::msg::{CareRep, CareReq, MonoS};
use crate::runtime::Uplink;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use vigil_ecall::modem::Bridge;
use vigil_ecall::receiver::ECallEvent;
use vigil_ecall::serial::monotonic_s;
use vigil_ecall::service::{EcallRep, EcallReq, EcallService, ModemFrame, RadioReq, SERVICE as ECALL};
use vigil_ipc::Client;

/// Where the bridge's requests reach the receiver (`vigil-ecall`): the service
/// over vigil-ipc on the RCU, or the service in the caller's own process (the
/// simulation's World, which holds the other nodes in process too: `bus::LocalBus`).
pub trait EcallLink {
    fn request(&mut self, req: &EcallReq) -> io::Result<EcallRep>;
}

impl EcallLink for Client {
    fn request(&mut self, req: &EcallReq) -> io::Result<EcallRep> {
        self.call(req)
    }
}

impl EcallLink for EcallService {
    fn request(&mut self, req: &EcallReq) -> io::Result<EcallRep> {
        Ok(self.handle(req.clone()))
    }
}

/// How often the supervision check runs, s [D]: a pendant is reported silent
/// 32 min after it was last heard (receiver::MISSING_AFTER_S), so 10 s adds at most 0.5 %.
pub const TICK_S: f64 = 10.0;

fn open(ns: Option<&Path>, name: &str) -> io::Result<Client> {
    match ns {
        Some(d) => Client::open_in(d, name),
        None => Client::open(name),
    }
}

/// How the bridge opens its uplink (on the device: the site link, vigil_room::SiteLinkUplink).
pub type OpenUplink = Arc<dyn Fn() -> io::Result<Box<dyn Uplink>> + Send + Sync>;

/// How often the care worker retries what could not go on yet (the care node or the
/// site link restarting, a full outbox) [D].
pub const RETRY_S: f64 = 1.0;
/// Events held for the care rules while the care node is unreachable, and replies
/// held for the site link while it is [D]: far more than a pendant raises in the few
/// seconds a restart takes. Beyond it the oldest goes (logged).
pub const HELD: usize = 256;

/// The bridge's uplink for the care rules' replies: opened on first use and again
/// after a failure, so the site link starting later or restarting never stops an
/// acknowledgement or the local care rules. A reply it could not hand on is held and
/// sent with the next one or the next retry. A reply cut in half by a site-link
/// restart is sent whole again (its alarm then stored twice, never lost).
pub struct CareUplink {
    open: OpenUplink,
    up: Option<Box<dyn Uplink>>,
    held: VecDeque<(MonoS, CareRep)>,
    failing: bool,
}

fn no_reply() -> CareRep {
    CareRep { alerts: vec![], confirmed: None, episodes: vec![], open_episode: None, command: None, changed_episodes: vec![] }
}

impl CareUplink {
    pub fn new(open: OpenUplink) -> CareUplink {
        CareUplink { open, up: None, held: VecDeque::new(), failing: false }
    }

    /// Replies waiting for the site link.
    pub fn held(&self) -> usize {
        self.held.len()
    }

    fn care(&mut self, t: MonoS, rep: CareRep) {
        if self.held.len() == HELD {
            self.held.pop_front();
            eprintln!("ecall-modem: more than {HELD} care replies waiting for the site link; the oldest is dropped");
        }
        self.held.push_back((t, rep));
        self.flush();
    }

    fn failed(&mut self, e: io::Error) {
        self.up = None;
        if !self.failing {
            eprintln!("ecall-modem: site link: {e}; {} care replies held, retried every {RETRY_S} s", self.held.len());
        }
        self.failing = true;
    }

    /// Everything held, in order; then the uplink's own held outputs (a full outbox).
    fn flush(&mut self) {
        while !self.held.is_empty() {
            if self.up.is_none() {
                match (self.open)() {
                    Ok(up) => self.up = Some(up),
                    Err(e) => return self.failed(e),
                }
            }
            let (t, rep) = self.held.front().expect("not empty");
            match self.up.as_mut().expect("opened above").care(*t, rep) {
                Ok(()) => drop(self.held.pop_front()),
                Err(e) => return self.failed(e),
            }
        }
        if let Some(up) = self.up.as_mut() {
            if let Err(e) = up.care(MonoS::default(), &no_reply()) {
                return self.failed(e);
            }
        }
        if std::mem::take(&mut self.failing) {
            eprintln!("ecall-modem: site link back");
        }
    }
}

/// The bridge's care work, off the UART thread: each event to the care rules, in
/// order, and each reply (the alarm it raised, the episode's record) to `up`. An
/// event the care node could not take (it is restarting) stays first in `queue`;
/// the next round sends it again on a new connection.
fn deliver(care: &mut Option<IpcBus>, ns: Option<&Path>, up: &mut CareUplink, queue: &mut VecDeque<ECallEvent>) -> io::Result<()> {
    while let Some(e) = queue.front() {
        let event = e.device_event();
        let t = event.t();
        let bus = care.get_or_insert_with(|| IpcBus::new(ns));
        match bus.care(CareReq::Device(event)) {
            Ok(r) => {
                queue.pop_front();
                up.care(t, r.rep);
            }
            Err(e) => {
                *care = None;
                return Err(e);
            }
        }
    }
    Ok(())
}

fn care_worker(ns: Option<PathBuf>, events: mpsc::Receiver<Vec<ECallEvent>>, open_up: OpenUplink) {
    let mut up = CareUplink::new(open_up);
    let (mut care, mut queue, mut failing) = (None, VecDeque::new(), false);
    loop {
        match events.recv_timeout(Duration::from_secs_f64(RETRY_S)) {
            Ok(ev) => queue.extend(ev),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        while queue.len() > HELD {
            queue.pop_front();
            eprintln!("ecall-modem: more than {HELD} events waiting for the care rules; the oldest is dropped");
        }
        match deliver(&mut care, ns.as_deref(), &mut up, &mut queue) {
            Ok(()) if std::mem::take(&mut failing) => eprintln!("ecall-modem: care rules back"),
            Ok(()) => {}
            Err(e) if !failing => {
                eprintln!("ecall-modem: care rules: {e}; {} events held, retried every {RETRY_S} s", queue.len());
                failing = true;
            }
            Err(_) => {}
        }
        up.flush();
    }
}

/// What one received packet came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Accepted: an acknowledgement went to the modem (or none, within the duty-cycle
    /// rules), and these many events went to care.
    Accepted { acked: bool, events: usize },
    /// The receiver refused it (noise, a stranger's pendant, a replay): nothing sent.
    Refused(String),
}

/// One packet, handled at `t` on the receiver's clock: to the receiver, its ack to
/// the modem, its events to the care worker (which never holds up the next
/// packet's acknowledgement).
pub fn handle(
    bridge: &mut Bridge,
    modem: &mut impl Write,
    ecall: &mut impl EcallLink,
    to_care: &mpsc::Sender<Vec<ECallEvent>>,
    heard: vigil_ecall::modem::Heard,
    t: f64,
) -> io::Result<Outcome> {
    let req = EcallReq::Heard(ModemFrame {
        bytes: heard.body,
        rssi_dbm: heard.rssi_dbm as f32,
        t,
        rx_ms: heard.rx_ms,
        demmafc0: heard.demmafc0,
    });
    let (ack, events, radio) = match ecall.request(&req)? {
        EcallRep::Heard { ack, events, radio } => (ack, events, radio),
        EcallRep::Handled { ack, events } => (ack, events, None),
        EcallRep::Rejected(why) => return Ok(Outcome::Refused(why)),
        other => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("vigil-ecall answered {other:?} to a frame"))),
    };
    let acked = ack.is_some();
    if let Some(a) = ack {
        modem.write_all(&bridge.ack(heard.rx_ms, a))?;
        modem.flush()?;
    }
    // The ack first (the pendant's listen window), then the receiver's new setting, if any.
    if let Some(s) = radio {
        modem.write_all(&bridge.radio(s))?;
        modem.flush()?;
    }
    let n = events.len();
    if n > 0 {
        to_care.send(events).map_err(|_| io::Error::other("the care worker stopped"))?;
    }
    Ok(Outcome::Accepted { acked, events: n })
}

/// The modem reset (said `Hello`) at `t` on the receiver's clock: give it the
/// receiver's radio setting before anything else.
pub fn modem_reset(bridge: &mut Bridge, modem: &mut impl Write, ecall: &mut impl EcallLink, t: f64) -> io::Result<()> {
    match ecall.request(&EcallReq::Radio(RadioReq::ModemReset { t }))? {
        EcallRep::Radio(s) => {
            modem.write_all(&bridge.radio(s))?;
            modem.flush()
        }
        other => Err(io::Error::new(io::ErrorKind::InvalidData, format!("vigil-ecall answered {other:?} to a modem reset"))),
    }
}

/// The receiver's supervision check at `t` on its clock; its events go to the care
/// worker like the UART's.
pub fn supervise(ecall: &mut impl EcallLink, to_care: &mpsc::Sender<Vec<ECallEvent>>, t: f64) -> io::Result<()> {
    match ecall.request(&EcallReq::Tick { t })? {
        EcallRep::Events(ev) if ev.is_empty() => {}
        EcallRep::Events(ev) => to_care.send(ev).map_err(|_| io::Error::other("the care worker stopped"))?,
        other => eprintln!("ecall-modem: vigil-ecall answered {other:?} to a tick"),
    }
    Ok(())
}

/// The supervision check every `TICK_S`, forever, on its own connection.
fn tick_loop(ns: Option<PathBuf>, to_care: mpsc::Sender<Vec<ECallEvent>>) {
    loop {
        let r = (|| -> io::Result<()> {
            let mut ecall = open(ns.as_deref(), ECALL)?;
            loop {
                std::thread::sleep(Duration::from_secs_f64(TICK_S));
                supervise(&mut ecall, &to_care, monotonic_s())?;
            }
        })();
        if let Err(e) = r {
            eprintln!("ecall-modem: supervision check: {e}; reconnecting");
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

/// Serve the modem on `port` until the UART fails or the modem speaks another
/// protocol (the supervisor restarts the process). The UART thread only
/// acknowledges; the care work and the uplink (from `open_up`) run on a worker
/// thread of their own.
pub fn run(port: File, ns: Option<&Path>, open_up: OpenUplink) -> io::Result<()> {
    let mut uart_in = port.try_clone()?;
    let mut uart_out = port;
    let (to_care, events) = mpsc::channel();
    let ns_owned = ns.map(Path::to_path_buf);
    std::thread::Builder::new().name("ecall-care".into()).spawn(move || care_worker(ns_owned, events, open_up))?;
    let (ns_owned, tick_tx) = (ns.map(Path::to_path_buf), to_care.clone());
    std::thread::Builder::new().name("ecall-tick".into()).spawn(move || tick_loop(ns_owned, tick_tx))?;
    let mut ecall = open(ns, ECALL)?;
    let mut bridge = Bridge::new();
    let mut refused = 0u64;
    let mut buf = [0u8; 256];
    loop {
        let n = uart_in.read(&mut buf)?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the modem UART closed"));
        }
        let heard = bridge.push(&buf[..n]).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if bridge.take_reset() {
            modem_reset(&mut bridge, &mut uart_out, &mut ecall, monotonic_s())?;
        }
        for h in heard {
            if let Outcome::Refused(why) = handle(&mut bridge, &mut uart_out, &mut ecall, &to_care, h, monotonic_s())? {
                refused += 1;
                // Strangers' pendants and noise are routine: log the first and then every 100th.
                if refused % 100 == 1 {
                    eprintln!("ecall-modem: refused {why} ({refused} so far; link {:?})", bridge.stats);
                }
            }
        }
    }
}
