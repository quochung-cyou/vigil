//! The gateway's end of the site link (vigil_link::site): the site's other
//! devices (robots, room nodes) hand their outputs and maps to this gateway's
//! outbox over Noise IK, and this process is the only one that talks to the
//! cloud.
//!
//! Each device is known by its Noise static key, from the site allow-list
//! (`SERIAL HEXKEY` lines). A message must name the serial of the key that
//! sent it as its source. It is stored under the device's own sequence number
//! (`Outbox::enqueue_as`), so a resend is answered `Duplicate` and stored once.
//! Devices are served concurrently, one thread per connection.

use crate::commands::CommandBox;
use crate::maps::MapSlot;
use crate::outbox::{class_of, Class, EnqueueError, Outbox};
use std::io;
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use vigil_link::secure::{hex, SecureStream};
use vigil_link::site::{SiteRep, SiteReq};

/// What the site link writes into: the gateway's outbox and map slots, and the
/// sender's wake-up for an urgent message; and what it reads: the staff commands
/// the cloud holds for the site's room nodes.
pub struct SiteInbox {
    outbox: Arc<Mutex<Outbox>>,
    wake: Arc<Condvar>,
    maps: MapSlot,
    commands: CommandBox,
}

impl SiteInbox {
    pub fn new(outbox: Arc<Mutex<Outbox>>, wake: Arc<Condvar>, maps: MapSlot, commands: CommandBox) -> SiteInbox {
        SiteInbox { outbox, wake, maps, commands }
    }

    /// One request from the device whose key belongs to `serial`.
    pub fn handle(&self, serial: &str, req: SiteReq, now_ms: i64) -> SiteRep {
        match req {
            SiteReq::Uplink(m) => {
                if m.source != serial {
                    return SiteRep::Refused(format!("{serial} may send only as itself, not as {}", m.source));
                }
                let urgent = class_of(&m.body) == Class::Urgent;
                let seq = m.seq;
                let r = self.outbox.lock().unwrap_or_else(|p| p.into_inner()).enqueue_as(m);
                match r {
                    Ok(true) => {
                        if urgent {
                            self.wake.notify_all();
                        }
                        SiteRep::Stored { seq }
                    }
                    Ok(false) => SiteRep::Duplicate { seq },
                    Err(EnqueueError::Full) => SiteRep::Full,
                    Err(EnqueueError::Io(e)) if e.kind() == io::ErrorKind::InvalidInput => SiteRep::Refused(e.to_string()),
                    Err(EnqueueError::Io(e)) => SiteRep::Retry(e.to_string()),
                }
            }
            SiteReq::Map { document } => match self.maps.put(serial, &document, now_ms) {
                Ok(()) => {
                    self.wake.notify_all();
                    SiteRep::MapStored
                }
                Err(e) if e.kind() == io::ErrorKind::InvalidInput => SiteRep::Refused(e.to_string()),
                Err(e) => SiteRep::Retry(e.to_string()),
            },
            // Only the asking device's own: the serial of the key that asked.
            SiteReq::Commands => {
                let (commands, cloud_ms) = self.commands.for_target(serial);
                SiteRep::Commands { commands, cloud_ms }
            }
        }
    }
}

fn serve_device(inbox: &SiteInbox, stream: TcpStream, private: &[u8], allow: &[(String, Vec<u8>)]) -> io::Result<()> {
    stream.set_nodelay(true)?;
    vigil_link::keepalive::enable_or_warn(&stream, "vigil-uplink site");
    let keys: Vec<Vec<u8>> = allow.iter().map(|(_, k)| k.clone()).collect();
    let mut s = SecureStream::respond(stream, private, &keys)?;
    let serial = allow
        .iter()
        .find(|(_, k)| *k == s.remote_static)
        .map(|(serial, _)| serial.clone())
        .ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "key not on the site allow-list"))?;
    eprintln!("vigil-uplink: site device {serial} connected ({})", hex(&s.remote_static));
    loop {
        let req: SiteReq = match s.read_json() {
            Ok(r) => r,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e),
        };
        let rep = inbox.handle(&serial, req, crate::service::now_ms());
        s.write_json(&rep)?;
    }
}

/// Accept the site's devices on `listener` forever, each on its own thread.
pub fn serve(listener: TcpListener, private: Vec<u8>, allow: Vec<(String, Vec<u8>)>, inbox: Arc<SiteInbox>) -> io::Result<()> {
    let private = Arc::new(private);
    let allow = Arc::new(allow);
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(s) => s,
            Err(e) => {
                eprintln!("vigil-uplink: site accept: {e}");
                continue;
            }
        };
        let (inbox, private, allow) = (Arc::clone(&inbox), Arc::clone(&private), Arc::clone(&allow));
        std::thread::Builder::new().name("site-device".into()).spawn(move || {
            if let Err(e) = serve_device(&inbox, stream, &private, &allow) {
                eprintln!("vigil-uplink: site device link ended: {e}");
            }
        })?;
    }
    Ok(())
}
