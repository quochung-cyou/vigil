//! The device's outbox and its forwarding to the site gateway.
//!
//! Policy [D]:
//! - one message per request, strictly in the device's sequence order;
//! - a robot's map goes when no alert or alarm is waiting;
//! - the gateway's answers: `Stored` / `Duplicate` drop the message here;
//!   `Full` keeps a care event (and retries) but drops a heartbeat, status
//!   card, breathing or robot-status message, so it can never hold an alarm
//!   behind it; `Refused` moves it to `deadletter.jsonl` (kept, not resent);
//!   `Retry` and a lost link back off from 1 s to 30 s with jitter;
//! - the device's heartbeat every `vigil_contract::HEARTBEAT_S`, never a
//!   second one while one waits;
//! - with nothing to send, the staff commands the gateway holds for this device
//!   every `command_poll_ms` (1 s [D]: one small request on the site network),
//!   kept in `CommandInbox` for the room-node runtime.

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vigil_contract::{MonoS, NodeCommand, Uplink, UplinkBody};
use vigil_link::secure::SecureStream;
use vigil_link::site::{SiteRep, SiteReq};
use vigil_uplink::outbox::{class_of, Class, EnqueueError};
use vigil_uplink::{Limits, MapSlot, Outbox, PendingMap};

/// Who this device is: its serial and its Noise static key (hex file, mode 0600).
#[derive(Clone)]
pub struct DeviceIdentity {
    pub serial: String,
    pub private: Vec<u8>,
}

/// The site gateway: where its site link listens and its pinned public key.
#[derive(Clone, Debug)]
pub struct Gateway {
    pub addr: String,
    pub public: Vec<u8>,
}

/// The commands the gateway last handed this device, and the cloud's clock with them.
#[derive(Clone, Default)]
pub struct CommandInbox(Arc<Mutex<Option<(Vec<NodeCommand>, Option<i64>, Instant)>>>);

/// How long the cloud time from the gateway stays good on the device [D]: as on the
/// gateway (vigil_uplink::commands::CLOUD_TIME_FRESH), the monotonic clock carries it.
pub const CLOUD_TIME_FRESH: Duration = vigil_uplink::commands::CLOUD_TIME_FRESH;

impl CommandInbox {
    fn put(&self, commands: Vec<NodeCommand>, cloud_ms: Option<i64>) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = Some((commands, cloud_ms, Instant::now()));
    }

    /// The last commands heard, and the cloud's clock now (carried by this device's
    /// monotonic clock since then), if it is fresh.
    pub fn get(&self) -> (Vec<NodeCommand>, Option<i64>) {
        match &*self.0.lock().unwrap_or_else(|p| p.into_inner()) {
            None => (Vec::new(), None),
            Some((c, cloud, at)) => {
                let since = at.elapsed();
                (c.clone(), cloud.filter(|_| since <= CLOUD_TIME_FRESH).map(|ms| ms + since.as_millis() as i64))
            }
        }
    }
}

/// [D] 1 s (see the module's policy).
pub const COMMAND_POLL_MS: i64 = 1_000;
/// [D] A failing poll is retried at most this far apart (as the gateway's own send back-off cap).
pub const COMMAND_POLL_CAP_MS: i64 = 60_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Idle,
    /// The gateway stored message `seq`.
    Sent { seq: u64 },
    /// The gateway already had `seq` (a resend).
    Duplicate { seq: u64 },
    MapSent,
    /// The gateway refused it; kept in `deadletter.jsonl` (or `maps/rejected/`).
    Refused { seq: Option<u64>, reason: String },
    /// The gateway was full and the message was a droppable kind.
    Dropped { seq: u64 },
    Failed { error: String, retry_in_ms: i64 },
    /// The gateway handed over the staff commands it holds for this device.
    Commands { commands: usize },
}

const BACKOFF_BASE_MS: i64 = 1_000;
const BACKOFF_CAP_MS: i64 = 30_000;

pub struct Forwarder {
    id: DeviceIdentity,
    gateway: Gateway,
    dir: PathBuf,
    outbox: Arc<Mutex<Outbox>>,
    maps: MapSlot,
    link: Option<SecureStream<TcpStream>>,
    failures: u32,
    next_attempt_ms: i64,
    rng: u64,
    /// The device's heartbeat period; `None` sends none.
    pub heartbeat_ms: Option<i64>,
    last_heartbeat_ms: Option<i64>,
    started_ms: Option<i64>,
    /// The staff-command poll period; `None` asks for none.
    pub command_poll_ms: Option<i64>,
    last_command_poll_ms: Option<i64>,
    command_failures: u32,
    commands: CommandInbox,
}

impl Forwarder {
    /// Open the device's store under `dir` (`outbox/`, `maps/`, `deadletter.jsonl`).
    pub fn open(id: DeviceIdentity, gateway: Gateway, dir: &Path, limits: Limits) -> io::Result<Forwarder> {
        std::fs::create_dir_all(dir)?;
        let outbox = Outbox::open(&dir.join("outbox"), limits)?;
        let maps = MapSlot::open(dir)?;
        let rng = id.serial.bytes().fold(0x9E37_79B9_7F4A_7C15u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3)) | 1;
        Ok(Forwarder {
            id,
            gateway,
            dir: dir.to_path_buf(),
            outbox: Arc::new(Mutex::new(outbox)),
            maps,
            link: None,
            failures: 0,
            next_attempt_ms: 0,
            rng,
            heartbeat_ms: Some(vigil_contract::HEARTBEAT_S * 1000),
            last_heartbeat_ms: None,
            started_ms: None,
            command_poll_ms: Some(COMMAND_POLL_MS),
            last_command_poll_ms: None,
            command_failures: 0,
            commands: CommandInbox::default(),
        })
    }

    pub fn serial(&self) -> &str {
        &self.id.serial
    }

    /// The staff commands this forwarder fetches, for the service to hand out.
    pub fn command_inbox(&self) -> CommandInbox {
        self.commands.clone()
    }

    /// A failed poll drops the link and puts off the next poll (1 s doubling to
    /// `COMMAND_POLL_CAP_MS`), never the device's messages: a gateway that does not
    /// answer polls (one not yet updated, say) must not hold an alarm back.
    fn poll_commands(&mut self, now_ms: i64) -> io::Result<Step> {
        self.last_command_poll_ms = Some(now_ms);
        let error = match self.exchange(&SiteReq::Commands) {
            Ok(SiteRep::Commands { commands, cloud_ms }) => {
                self.command_failures = 0;
                let n = commands.len();
                self.commands.put(commands, cloud_ms);
                return Ok(Step::Commands { commands: n });
            }
            Ok(other) => format!("unexpected answer to a command poll: {other:?}"),
            Err(e) => format!("gateway {}: {e}", self.gateway.addr),
        };
        self.link = None;
        self.command_failures = self.command_failures.saturating_add(1);
        let delay = BACKOFF_BASE_MS.saturating_mul(1i64 << self.command_failures.min(20).saturating_sub(1)).min(COMMAND_POLL_CAP_MS);
        self.last_command_poll_ms = Some(now_ms + delay - self.command_poll_ms.unwrap_or(0));
        Ok(Step::Failed { error: format!("command poll: {error}"), retry_in_ms: delay })
    }

    pub fn outbox(&self) -> Arc<Mutex<Outbox>> {
        Arc::clone(&self.outbox)
    }

    pub fn map_slot(&self) -> MapSlot {
        self.maps.clone()
    }

    pub fn connected(&self) -> bool {
        self.link.is_some()
    }

    /// Keep one of this device's outputs; it goes to the gateway in order.
    pub fn enqueue(&self, device_t: MonoS, at_unix_ms: i64, body: UplinkBody) -> Result<u64, EnqueueError> {
        self.outbox.lock().unwrap_or_else(|p| p.into_inner()).enqueue(&self.id.serial, device_t, at_unix_ms, body)
    }

    fn jitter(&mut self) -> f64 {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        let x = self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D);
        0.5 + 0.5 * ((x >> 11) as f64 / (1u64 << 53) as f64)
    }

    fn back_off(&mut self, now_ms: i64, error: String) -> Step {
        self.link = None;
        self.failures = self.failures.saturating_add(1);
        let exp = BACKOFF_BASE_MS.saturating_mul(1i64 << self.failures.min(20).saturating_sub(1));
        let delay = (exp.min(BACKOFF_CAP_MS) as f64 * self.jitter()) as i64;
        self.next_attempt_ms = now_ms + delay;
        Step::Failed { error, retry_in_ms: delay }
    }

    fn heartbeat(&mut self, now_ms: i64) -> io::Result<()> {
        let Some(period) = self.heartbeat_ms else { return Ok(()) };
        if self.last_heartbeat_ms.is_some_and(|t| now_ms - t < period) {
            return Ok(());
        }
        self.last_heartbeat_ms = Some(now_ms);
        let mut ob = self.outbox.lock().unwrap_or_else(|p| p.into_inner());
        if ob.has_pending(&self.id.serial, Class::Heartbeat) {
            return Ok(());
        }
        let uptime_s = (now_ms - self.started_ms.unwrap_or(now_ms)).max(0) as f64 / 1000.0;
        let body = UplinkBody::Heartbeat {
            firmware: format!("vigil-sitelink {}", env!("CARGO_PKG_VERSION")),
            uptime_s,
            os: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        };
        match ob.enqueue(&self.id.serial, MonoS::new(uptime_s), now_ms, body) {
            Ok(_) | Err(EnqueueError::Full) => Ok(()),
            Err(EnqueueError::Io(e)) => Err(e),
        }
    }

    fn dial(&self) -> io::Result<SecureStream<TcpStream>> {
        let stream = TcpStream::connect(&self.gateway.addr)?;
        stream.set_nodelay(true)?;
        vigil_link::keepalive::enable_or_warn(&stream, "vigil-sitelink");
        SecureStream::initiate(stream, &self.id.private, &self.gateway.public)
    }

    fn exchange(&mut self, req: &SiteReq) -> io::Result<SiteRep> {
        if self.link.is_none() {
            self.link = Some(self.dial()?);
        }
        let link = self.link.as_mut().ok_or_else(|| io::Error::other("no link"))?;
        link.write_json(req)?;
        link.read_json()
    }

    fn dead_letter(&self, msg: &Uplink, reason: &str) -> io::Result<()> {
        let mut f = OpenOptions::new().create(true).append(true).open(self.dir.join("deadletter.jsonl"))?;
        let mut line = serde_json::to_vec(&serde_json::json!({ "reason": reason, "message": msg }))
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        line.push(b'\n');
        f.write_all(&line)?;
        f.sync_data()
    }

    fn send_map(&mut self, map: PendingMap, now_ms: i64) -> io::Result<Step> {
        match self.exchange(&SiteReq::Map { document: map.document.clone() }) {
            Ok(SiteRep::MapStored) => {
                self.failures = 0;
                self.maps.done(&map)?;
                Ok(Step::MapSent)
            }
            Ok(SiteRep::Refused(reason)) => {
                self.maps.reject(&map, &reason)?;
                Ok(Step::Refused { seq: None, reason })
            }
            Ok(SiteRep::Retry(e)) => Ok(self.back_off(now_ms, format!("gateway: {e}"))),
            Ok(other) => Ok(self.back_off(now_ms, format!("unexpected answer to a map: {other:?}"))),
            Err(e) => Ok(self.back_off(now_ms, format!("gateway {}: {e}", self.gateway.addr))),
        }
    }

    fn send_next(&mut self, msg: Uplink, now_ms: i64) -> io::Result<Step> {
        let seq = msg.seq;
        let class = class_of(&msg.body);
        let rep = match self.exchange(&SiteReq::Uplink(msg.clone())) {
            Ok(r) => r,
            Err(e) => return Ok(self.back_off(now_ms, format!("gateway {}: {e}", self.gateway.addr))),
        };
        let mut ob = self.outbox.lock().unwrap_or_else(|p| p.into_inner());
        let step = match rep {
            SiteRep::Stored { seq: s } if s == seq => Step::Sent { seq },
            SiteRep::Duplicate { seq: s } if s == seq => Step::Duplicate { seq },
            SiteRep::Full if class < Class::Event => Step::Dropped { seq },
            SiteRep::Full => {
                drop(ob);
                return Ok(self.back_off(now_ms, "the gateway's outbox is full".into()));
            }
            SiteRep::Refused(reason) => {
                self.dead_letter(&msg, &reason)?;
                Step::Refused { seq: Some(seq), reason }
            }
            SiteRep::Retry(e) => {
                drop(ob);
                return Ok(self.back_off(now_ms, format!("gateway: {e}")));
            }
            other => {
                drop(ob);
                return Ok(self.back_off(now_ms, format!("unexpected answer to seq {seq}: {other:?}")));
            }
        };
        ob.ack(std::slice::from_ref(&msg))?;
        self.failures = 0;
        Ok(step)
    }

    /// One unit of work: the heartbeat when due, then one message or map to the gateway.
    pub fn step(&mut self, now_ms: i64) -> io::Result<Step> {
        self.started_ms.get_or_insert(now_ms);
        self.heartbeat(now_ms)?;
        if now_ms < self.next_attempt_ms {
            return Ok(Step::Idle);
        }
        let (urgent, next) = {
            let ob = self.outbox.lock().unwrap_or_else(|p| p.into_inner());
            (matches!(ob.urgency(), Some((Class::Urgent, _))), ob.batch(1, u64::MAX).into_iter().next())
        };
        if !urgent {
            if let Some(map) = self.maps.next()? {
                return self.send_map(map, now_ms);
            }
        }
        match next {
            Some(msg) => self.send_next(msg, now_ms),
            // A wall clock stepped back past the last poll's time never holds polls back,
            // except while a failed poll's back-off runs (that time is in the future by design).
            None => match self.command_poll_ms {
                Some(p) if self.last_command_poll_ms.is_none_or(|t| now_ms - t >= p || (self.command_failures == 0 && now_ms < t)) => {
                    self.poll_commands(now_ms)
                }
                _ => Ok(Step::Idle),
            },
        }
    }
}
