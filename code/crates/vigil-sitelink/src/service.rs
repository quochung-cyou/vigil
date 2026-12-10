//! The `vigil-sitelink` process on a site device, and the API its other
//! processes use: [`SiteLink::enqueue`] keeps an output in the device's outbox
//! (the reply comes after it is on storage) and the forwarder thread takes it
//! to the gateway. The source is always this device's own serial.

use crate::forwarder::{Forwarder, Step};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use vigil_contract::{MonoS, UplinkBody};
use vigil_ipc::{Client, Server};
use vigil_uplink::outbox::{class_of, Class, EnqueueError};

pub const SERVICE: &str = "vigil-sitelink";

/// A contract value carried as its JSON text. The contract's types are internally
/// tagged (`#[serde(tag = "type")]`, as the cloud's API has them), and postcard,
/// vigil-ipc's encoding, cannot read those back; their JSON is the form both ends
/// already agree on (the outbox, the gateway and the cloud all store it).
#[derive(Clone, Debug, PartialEq)]
pub struct AsJson<T>(pub T);

impl<T: Serialize> Serialize for AsJson<T> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&serde_json::to_string(&self.0).map_err(serde::ser::Error::custom)?)
    }
}

impl<'de, T: serde::de::DeserializeOwned> Deserialize<'de> for AsJson<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        serde_json::from_str(&String::deserialize(d)?).map(AsJson).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SiteLinkReq {
    Enqueue { device_t: MonoS, body: AsJson<UplinkBody> },
    /// A robot's SiteMap.
    Map { document: String },
    Status,
    /// The staff commands the gateway holds for this device, and the cloud's clock now.
    Commands,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SiteLinkRep {
    Queued { seq: u64 },
    MapQueued,
    /// The device's outbox is at its hard limit: raise the local alarm path.
    Full,
    Status { serial: String, pending: u64, dropped: u64, connected: bool, last: String },
    /// `cloud_ms`: the cloud's clock now, if the gateway passed a fresh one (forwarder.rs).
    Commands { commands: AsJson<Vec<vigil_contract::NodeCommand>>, cloud_ms: Option<i64> },
    Error(String),
}

/// What a caller can act on.
#[derive(Debug)]
pub enum SiteLinkError {
    /// The outbox is full: an alarm must take the local path.
    Full,
    Io(io::Error),
}

impl std::fmt::Display for SiteLinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SiteLinkError::Full => write!(f, "the device's outbox is full"),
            SiteLinkError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for SiteLinkError {}

/// A process's handle on its device's site link.
pub struct SiteLink(Client);

impl SiteLink {
    pub fn open() -> io::Result<SiteLink> {
        Client::open(SERVICE).map(SiteLink)
    }

    pub fn open_in(ns: &Path) -> io::Result<SiteLink> {
        Client::open_in(ns, SERVICE).map(SiteLink)
    }

    fn call(&mut self, req: &SiteLinkReq) -> Result<SiteLinkRep, SiteLinkError> {
        match self.0.call::<_, SiteLinkRep>(req).map_err(SiteLinkError::Io)? {
            SiteLinkRep::Full => Err(SiteLinkError::Full),
            SiteLinkRep::Error(e) => Err(SiteLinkError::Io(io::Error::other(e))),
            rep => Ok(rep),
        }
    }

    /// Keep one of this device's outputs for the cloud; returns its sequence number.
    pub fn enqueue(&mut self, device_t: MonoS, body: UplinkBody) -> Result<u64, SiteLinkError> {
        match self.call(&SiteLinkReq::Enqueue { device_t, body: AsJson(body) })? {
            SiteLinkRep::Queued { seq } => Ok(seq),
            other => Err(SiteLinkError::Io(io::Error::other(format!("unexpected reply {other:?}")))),
        }
    }

    /// A robot's SiteMap for the cloud.
    pub fn map(&mut self, document: String) -> Result<(), SiteLinkError> {
        match self.call(&SiteLinkReq::Map { document })? {
            SiteLinkRep::MapQueued => Ok(()),
            other => Err(SiteLinkError::Io(io::Error::other(format!("unexpected reply {other:?}")))),
        }
    }

    pub fn status(&mut self) -> Result<SiteLinkRep, SiteLinkError> {
        self.call(&SiteLinkReq::Status)
    }

    /// The staff commands the gateway holds for this device, and the cloud's clock now
    /// (`None`: no fresh cloud time on this device).
    pub fn commands(&mut self) -> Result<(Vec<vigil_contract::NodeCommand>, Option<i64>), SiteLinkError> {
        match self.call(&SiteLinkReq::Commands)? {
            SiteLinkRep::Commands { commands: AsJson(commands), cloud_ms } => Ok((commands, cloud_ms)),
            other => Err(SiteLinkError::Io(io::Error::other(format!("unexpected reply {other:?}")))),
        }
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Run the process: the forwarder on its own thread, the service in this one.
pub fn run(mut fwd: Forwarder, ns: Option<&Path>) -> io::Result<()> {
    let serial = fwd.serial().to_string();
    let outbox = fwd.outbox();
    let maps = fwd.map_slot();
    let inbox = fwd.command_inbox();
    let wake = Arc::new(Condvar::new());
    let last = Arc::new(Mutex::new(String::from("starting")));
    let connected = Arc::new(Mutex::new(false));
    {
        let (outbox, wake, last, connected) = (Arc::clone(&outbox), Arc::clone(&wake), Arc::clone(&last), Arc::clone(&connected));
        std::thread::Builder::new().name("sitelink-forwarder".into()).spawn(move || loop {
            let step = fwd.step(now_ms());
            let idle = matches!(step, Ok(Step::Idle) | Ok(Step::Failed { .. }) | Ok(Step::Commands { .. }) | Err(_));
            match &step {
                Ok(Step::Idle) | Ok(Step::Commands { .. }) => {}
                Ok(s) => {
                    *last.lock().unwrap_or_else(|p| p.into_inner()) = format!("{s:?}");
                    if !matches!(s, Step::Sent { .. }) {
                        eprintln!("vigil-sitelink: {s:?}");
                    }
                }
                Err(e) => {
                    *last.lock().unwrap_or_else(|p| p.into_inner()) = format!("i/o: {e}");
                    eprintln!("vigil-sitelink: i/o: {e}");
                }
            }
            *connected.lock().unwrap_or_else(|p| p.into_inner()) = fwd.connected();
            if idle {
                let ob = outbox.lock().unwrap_or_else(|p| p.into_inner());
                let _ = wake.wait_timeout(ob, Duration::from_millis(200));
            }
        })?;
    }
    let handle = |req: SiteLinkReq| -> SiteLinkRep {
        match req {
            SiteLinkReq::Enqueue { device_t, body: AsJson(body) } => {
                let urgent = class_of(&body) == Class::Urgent;
                let r = outbox.lock().unwrap_or_else(|p| p.into_inner()).enqueue(&serial, device_t, now_ms(), body);
                match r {
                    Ok(seq) => {
                        if urgent {
                            wake.notify_all();
                        }
                        SiteLinkRep::Queued { seq }
                    }
                    Err(EnqueueError::Full) => SiteLinkRep::Full,
                    Err(EnqueueError::Io(e)) => SiteLinkRep::Error(e.to_string()),
                }
            }
            SiteLinkReq::Map { document } => match maps.put(&serial, &document, now_ms()) {
                Ok(()) => {
                    wake.notify_all();
                    SiteLinkRep::MapQueued
                }
                Err(e) => SiteLinkRep::Error(e.to_string()),
            },
            SiteLinkReq::Status => {
                let ob = outbox.lock().unwrap_or_else(|p| p.into_inner());
                SiteLinkRep::Status {
                    serial: serial.clone(),
                    pending: ob.pending_len() as u64,
                    dropped: ob.dropped(),
                    connected: *connected.lock().unwrap_or_else(|p| p.into_inner()),
                    last: last.lock().unwrap_or_else(|p| p.into_inner()).clone(),
                }
            }
            SiteLinkReq::Commands => {
                let (commands, cloud_ms) = inbox.get();
                SiteLinkRep::Commands { commands: AsJson(commands), cloud_ms }
            }
        }
    };
    let mut server = match ns {
        Some(d) => Server::attach_in(d, SERVICE)?,
        None => Server::attach(SERVICE)?,
    };
    server.serve(handle, SiteLinkRep::Error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::node_command_vector as v;
    use vigil_contract::{CommandOutcome, EventKind, NodeCommand, Severity};

    fn round_trip<T: Serialize + serde::de::DeserializeOwned>(x: &T) -> T {
        vigil_ipc::decode(&vigil_ipc::encode(x).unwrap()).unwrap()
    }

    #[test]
    fn every_body_and_command_survives_the_ipc_encoding() {
        // The contract's internally tagged bodies, which postcard alone cannot read back.
        let bodies = [
            UplinkBody::Event { kind: EventKind::ECall, severity: Severity::Alarm, message: "E-Call".into(), state: None },
            UplinkBody::Breathing { rate_bpm: 14.5, quality: 0.8, distance_m: 2.1 },
            UplinkBody::CommandResult { id: "apt-1/1/ack/12000".into(), seq: 1, outcome: CommandOutcome::Rejected { reason: "post-fall checks".into() } },
            UplinkBody::Heartbeat { firmware: "vigil-sitelink".into(), uptime_s: 1.0, os: "nto aarch64".into() },
        ];
        for body in bodies {
            let req = SiteLinkReq::Enqueue { device_t: MonoS::new(3.5), body: AsJson(body) };
            assert_eq!(round_trip(&req), req);
        }
        let rep = SiteLinkRep::Commands { commands: AsJson(vec![NodeCommand { body: v::body(), sig: v::SIG_B64.into() }]), cloud_ms: Some(1) };
        assert_eq!(round_trip(&rep), rep);
    }
}
