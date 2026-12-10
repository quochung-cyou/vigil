//! The room node's uplink: the runtime's outputs (vigil-nodes runtime.rs)
//! into the device's site link (vigil-sitelink, DEVICES), which keeps them in
//! the device's durable outbox and forwards them to the site gateway.
//!
//! - care: one `UplinkBody::Event` per alert the care rules raised, then one
//!   `UplinkBody::Episode` per alarm-episode record the reply changed
//!   (`CareRep::uplinks`), from the camera loop, the E-Call bridge and the
//!   staff-command path alike;
//! - answers: one `UplinkBody::CommandResult` per answer to a staff command
//!   (vigil_nodes::command; the path itself is [`command_path`]);
//! - breathing: one `UplinkBody::Breathing` per estimate of the ceiling radar.
//!
//! A full outbox (`SiteLinkError::Full`: the gateway or cloud unreachable for
//! a long time) never stops the runtime. A restart would free nothing, and
//! the supervisor would give up on a process that keeps dying, which would
//! stop the local care rules just when the cloud path is down. Instead the
//! uplink logs the transition once, drops breathing estimates, keeps the
//! newest [`PENDING_EVENTS`] care events in memory, and retries them on every
//! tick until there is room. The local alarm for that case (the nurse-call
//! relay or the room speaker's chime) is not built (docs/QNX.md).

pub mod cli;

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use vigil_contract::{MonoS, NodeCommand, UplinkBody};
use vigil_nodes::bus::IpcBus;
use vigil_nodes::command::{self, Answer, CommandGate, CommandSource, Links, Served};
use vigil_nodes::msg::CareRep;
use vigil_nodes::radar_dsp::RadarDspOut;
use vigil_nodes::runtime::Uplink;
use vigil_sitelink::service::SiteLinkRep;
use vigil_sitelink::{SiteLink, SiteLinkError};

/// Care events held while the outbox is full [D]: about a night of alerts.
pub const PENDING_EVENTS: usize = 64;

/// Anything the site link can take, whatever process holds it (the trait lets
/// the tests drive the full-outbox path without filling 256 MiB).
pub trait Enqueue: Send {
    fn enqueue(&mut self, device_t: MonoS, body: UplinkBody) -> Result<u64, SiteLinkError>;
}

impl Enqueue for SiteLink {
    fn enqueue(&mut self, device_t: MonoS, body: UplinkBody) -> Result<u64, SiteLinkError> {
        SiteLink::enqueue(self, device_t, body)
    }
}

/// What the uplink has seen of a full outbox.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UplinkStatus {
    /// The outbox is full now: "cloud path full".
    pub cloud_path_full: bool,
    /// Times it became full.
    pub full_transitions: u64,
    pub breathing_dropped: u64,
    /// Care events dropped because more than PENDING_EVENTS were waiting.
    pub events_dropped: u64,
    pub events_pending: usize,
}

pub struct SiteLinkUplink<E: Enqueue = SiteLink> {
    link: E,
    /// The device's serial: the source its episode records name.
    serial: String,
    pending: VecDeque<(MonoS, UplinkBody)>,
    status: UplinkStatus,
}

fn io_of(e: SiteLinkError) -> io::Error {
    match e {
        SiteLinkError::Io(e) => e,
        SiteLinkError::Full => io::Error::other("the device's outbox is full"),
    }
}

/// The device's site link (`ns`: the Linux backend's namespace directory).
pub fn open_link(ns: Option<&Path>) -> io::Result<SiteLink> {
    match ns {
        Some(d) => SiteLink::open_in(d),
        None => SiteLink::open(),
    }
}

/// The device's serial, as its site link has it (the one identity of the device).
pub fn serial_of(link: &mut SiteLink) -> io::Result<String> {
    match link.status().map_err(io_of)? {
        SiteLinkRep::Status { serial, .. } => Ok(serial),
        other => Err(io::Error::other(format!("the site link answered {other:?} to a status request"))),
    }
}

impl SiteLinkUplink<SiteLink> {
    /// The device's site link (`ns`: the Linux backend's namespace directory).
    pub fn open(ns: Option<&Path>) -> io::Result<Self> {
        let mut link = open_link(ns)?;
        let serial = serial_of(&mut link)?;
        Ok(Self::new(link, serial))
    }
}

impl<E: Enqueue> SiteLinkUplink<E> {
    pub fn new(link: E, serial: impl Into<String>) -> Self {
        SiteLinkUplink { link, serial: serial.into(), pending: VecDeque::new(), status: UplinkStatus::default() }
    }

    pub fn status(&self) -> UplinkStatus {
        UplinkStatus { events_pending: self.pending.len(), ..self.status.clone() }
    }

    fn now_full(&mut self) {
        if !self.status.cloud_path_full {
            self.status.cloud_path_full = true;
            self.status.full_transitions += 1;
            eprintln!("room-node: cloud path full (the site link's outbox is at its limit); care events held, breathing dropped");
        }
    }

    fn has_room(&mut self) {
        if self.status.cloud_path_full {
            self.status.cloud_path_full = false;
            eprintln!("room-node: cloud path has room again");
        }
    }

    /// Send the held events, oldest first; false while the outbox is still full.
    fn flush(&mut self) -> io::Result<bool> {
        while let Some((t, body)) = self.pending.front().cloned() {
            match self.link.enqueue(t, body) {
                Ok(_) => drop(self.pending.pop_front()),
                Err(SiteLinkError::Full) => {
                    self.now_full();
                    return Ok(false);
                }
                Err(SiteLinkError::Io(e)) => return Err(e),
            }
        }
        Ok(true)
    }

    fn hold(&mut self, t: MonoS, body: UplinkBody) {
        if self.pending.len() == PENDING_EVENTS {
            self.pending.pop_front();
            self.status.events_dropped += 1;
        }
        self.pending.push_back((t, body));
    }

    /// One care output, after what is held; held itself while the outbox is full.
    fn send(&mut self, t: MonoS, body: UplinkBody) -> io::Result<()> {
        if self.flush()? {
            match self.link.enqueue(t, body.clone()) {
                Ok(_) => self.has_room(),
                Err(SiteLinkError::Full) => {
                    self.now_full();
                    self.hold(t, body);
                }
                Err(SiteLinkError::Io(e)) => return Err(e),
            }
        } else {
            self.hold(t, body);
        }
        Ok(())
    }
}

impl<E: Enqueue> Uplink for SiteLinkUplink<E> {
    fn care(&mut self, t: MonoS, rep: &CareRep) -> io::Result<()> {
        let bodies = rep.uplinks(&self.serial);
        // Every camera tick retries what is held, alerts or not.
        if bodies.is_empty() && !self.pending.is_empty() && self.flush()? {
            self.has_room();
        }
        for body in bodies {
            self.send(t, body)?;
        }
        Ok(())
    }

    fn answer(&mut self, t: MonoS, a: &Answer) -> io::Result<()> {
        self.send(t, UplinkBody::CommandResult { id: a.id.clone(), seq: a.seq, outcome: a.outcome.clone() })
    }

    fn breathing(&mut self, t: MonoS, out: &RadarDspOut) -> io::Result<()> {
        let Some(e) = &out.estimate else { return Ok(()) };
        // Held care events go first; while the outbox is full, breathing is dropped.
        if !self.flush()? {
            self.status.breathing_dropped += 1;
            return Ok(());
        }
        let body = UplinkBody::Breathing { rate_bpm: e.rate_bpm, quality: e.quality, distance_m: e.distance_m };
        match self.link.enqueue(t, body) {
            Ok(_) => self.has_room(),
            Err(SiteLinkError::Full) => {
                self.now_full();
                self.status.breathing_dropped += 1;
            }
            Err(SiteLinkError::Io(e)) => return Err(e),
        }
        Ok(())
    }
}

/// The staff commands the site link fetched from the gateway for this device.
pub struct SiteCommands(pub SiteLink);

impl CommandSource for SiteCommands {
    fn commands(&mut self) -> io::Result<(Vec<NodeCommand>, Option<i64>)> {
        self.0.commands().map_err(io_of)
    }
}

/// The room node's care time for a staff command: the device's clock
/// (vigil_nodes::sources::device_clock_s), the time base camd and xm125d stamp
/// frames with and the E-Call bridge gives the receiver and the care rules.
pub fn care_clock() -> MonoS {
    vigil_nodes::sources::device_clock_s()
}

/// The room node's staff-command path (vigil_nodes::command) until `stop`.
/// - Its serial is the one its site link has (asked until the site link answers).
/// - Its gate keeps its state in `state`, and accepts commands signed by one of
///   `keys` (on the device: the image's, `command::COMMAND_KEYS`).
/// - A pass runs every `command::POLL_EVERY`, with its own connections to the site
///   link and the care node, at care time [`care_clock`].
///
/// A gate state that does not parse is an error: it stops this path, not the room
/// node, so the care rules go on and the commands wait unanswered.
pub fn command_path(ns: Option<PathBuf>, state: PathBuf, keys: Vec<[u8; 32]>, stop: Arc<AtomicBool>) -> io::Result<Served> {
    let mut asked = false;
    let serial = loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(Served::default());
        }
        match open_link(ns.as_deref()).and_then(|mut l| serial_of(&mut l)) {
            Ok(s) => break s,
            Err(e) if !asked => {
                eprintln!("room-node: staff commands wait for the site link: {e}");
                asked = true;
            }
            Err(_) => {}
        }
        std::thread::sleep(command::POLL_EVERY);
    };
    let mut gate = CommandGate::with_keys(&serial, &state, keys)?;
    eprintln!("room-node: staff commands for {serial}, gate state in {}", state.display());
    let open = || -> io::Result<Links> {
        Ok(Links {
            source: Box::new(SiteCommands(open_link(ns.as_deref())?)),
            care: Box::new(IpcBus::new(ns.as_deref())),
            up: Box::new(SiteLinkUplink::open(ns.as_deref())?),
        })
    };
    Ok(command::serve_forever(&mut gate, open, care_clock, command::POLL_EVERY, &stop))
}
