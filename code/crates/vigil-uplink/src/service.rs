//! The uplink as a site process: other processes hand it their outputs over
//! native message passing (service name `vigil-uplink`); a sender thread
//! drains the outbox to the cloud.
//!
//! Enqueueing is synchronous and durable: the reply comes after the message is
//! on storage, so a node that got `Queued` knows the output will reach the
//! cloud even if the gateway restarts. An urgent message wakes the sender at once.

use crate::maps::MapSlot;
use crate::site::SiteInbox;
use crate::outbox::{class_of, Class, EnqueueError, Outbox};
use crate::sender::{DeadLetters, Step, Uplinker};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use vigil_contract::{MonoS, UplinkBody};
use vigil_ipc::Server;

pub const SERVICE: &str = "vigil-uplink";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum UplinkReq {
    Enqueue { source: String, device_t: MonoS, body: UplinkBody },
    Status,
    /// A robot's SiteMap for `POST /device/v1/maps`; a newer one from the same robot replaces an unsent one.
    Map { source: String, document: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum UplinkRep {
    Queued { seq: u64 },
    /// The map is on storage and will be sent.
    MapQueued,
    /// The outbox is at its hard limit: raise the local alarm path.
    Full,
    /// `dead_letters`: what the cloud refused, by reason (kept in `deadletter.jsonl`).
    Status { pending: u64, pending_bytes: u64, dropped: u64, claimed: bool, last: String, dead_letters: DeadLetters },
    Error(String),
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

struct Shared {
    outbox: Arc<Mutex<Outbox>>,
    wake: Arc<Condvar>,
    last: Mutex<String>,
    claimed: Mutex<bool>,
    dead_letters: Mutex<DeadLetters>,
    maps: MapSlot,
}

/// Handle one request against the outbox.
fn handle(shared: &Shared, req: UplinkReq) -> UplinkRep {
    match req {
        UplinkReq::Enqueue { source, device_t, body } => {
            let urgent = class_of(&body) == Class::Urgent;
            let r = shared.outbox.lock().unwrap().enqueue(&source, device_t, now_ms(), body);
            match r {
                Ok(seq) => {
                    if urgent {
                        shared.wake.notify_all();
                    }
                    UplinkRep::Queued { seq }
                }
                Err(EnqueueError::Full) => UplinkRep::Full,
                Err(EnqueueError::Io(e)) => UplinkRep::Error(e.to_string()),
            }
        }
        UplinkReq::Status => {
            let ob = shared.outbox.lock().unwrap();
            UplinkRep::Status {
                pending: ob.pending_len() as u64,
                pending_bytes: ob.pending_bytes(),
                dropped: ob.dropped(),
                claimed: *shared.claimed.lock().unwrap(),
                last: shared.last.lock().unwrap().clone(),
                dead_letters: *shared.dead_letters.lock().unwrap(),
            }
        }
        UplinkReq::Map { source, document } => match shared.maps.put(&source, &document, now_ms()) {
            Ok(()) => {
                shared.wake.notify_all();
                UplinkRep::MapQueued
            }
            Err(e) => UplinkRep::Error(e.to_string()),
        },
    }
}

/// The site link's listening end (crate::site): where the site's devices
/// connect, this gateway's Noise private key, and the site allow-list.
pub struct SiteConfig {
    pub listen: String,
    pub private: Vec<u8>,
    pub allow: Vec<(String, Vec<u8>)>,
}

/// Run the service: attach `SERVICE` (in `ns` on Linux when given), start the
/// sender thread, serve requests forever.
pub fn run(outbox: Outbox, uplinker: Uplinker, ns: Option<&Path>) -> io::Result<()> {
    run_with_site(outbox, uplinker, ns, None)
}

/// [`run`], and the site link's listener on its own thread when `site` is given.
pub fn run_with_site(outbox: Outbox, mut uplinker: Uplinker, ns: Option<&Path>, site: Option<SiteConfig>) -> io::Result<()> {
    let shared = Arc::new(Shared {
        outbox: Arc::new(Mutex::new(outbox)),
        wake: Arc::new(Condvar::new()),
        last: Mutex::new(String::from("starting")),
        claimed: Mutex::new(uplinker.has_credential()),
        dead_letters: Mutex::new(uplinker.dead_letters()),
        maps: uplinker.map_slot(),
    });
    if let Some(site) = site {
        let listener = std::net::TcpListener::bind(&site.listen)?;
        eprintln!("vigil-uplink: site link on {} for {} devices", site.listen, site.allow.len());
        let inbox = Arc::new(SiteInbox::new(Arc::clone(&shared.outbox), Arc::clone(&shared.wake), shared.maps.clone(), uplinker.command_box()));
        std::thread::Builder::new().name("site-link".into()).spawn(move || {
            if let Err(e) = crate::site::serve(listener, site.private, site.allow, inbox) {
                eprintln!("vigil-uplink: site link stopped: {e}");
            }
        })?;
    }
    let s2 = Arc::clone(&shared);
    std::thread::Builder::new().name("uplink-sender".into()).spawn(move || loop {
        // The outbox's lock is never held across the call to the cloud (step_shared).
        let step = uplinker.step_shared(&s2.outbox, now_ms());
        let idle = match &step {
            Ok(Step::Idle) | Ok(Step::Unclaimed) | Ok(Step::Retired) | Ok(Step::Polled { .. }) => true,
            Ok(Step::Failed { .. }) => true,
            Ok(_) => false,
            Err(_) => true,
        };
        match step {
            Ok(Step::Idle) | Ok(Step::Polled { commands: 0 }) => {}
            Ok(s) => {
                *s2.last.lock().unwrap() = format!("{s:?}");
                eprintln!("vigil-uplink: {s:?}");
            }
            Err(e) => {
                *s2.last.lock().unwrap() = format!("i/o: {e}");
                eprintln!("vigil-uplink: outbox i/o: {e}");
            }
        }
        *s2.claimed.lock().unwrap() = uplinker.has_credential();
        *s2.dead_letters.lock().unwrap() = uplinker.dead_letters();
        if idle {
            // Wake for an urgent enqueue, or poll for the flush interval / backoff expiry.
            let ob = s2.outbox.lock().unwrap();
            let _ = s2.wake.wait_timeout(ob, Duration::from_millis(200)).unwrap();
        }
    })?;
    let mut server = match ns {
        Some(d) => Server::attach_in(d, SERVICE)?,
        None => Server::attach(SERVICE)?,
    };
    server.serve(|req: UplinkReq| handle(&shared, req), UplinkRep::Error)
}
