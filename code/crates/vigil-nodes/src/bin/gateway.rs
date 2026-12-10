//! Gateway process: TCP from the host to the node processes over native IPC.
//!
//! usage: gateway --listen ADDR --key KEYFILE --allow ALLOWFILE [--hil-feed] [--ns DIR]
//!        gateway --listen 127.0.0.1:7701 [--ns DIR]                 plaintext, loopback only
//!        gateway --listen ADDR --insecure-plaintext [--ns DIR]       plaintext on a lab network
//!        gateway --gen-key KEYFILE                                   new static key; prints the public key
//!
//! With --key the link is Noise IK (secure.rs): the host must pin this
//! gateway's public key and be listed (by its public key) in ALLOWFILE.
//! Plaintext off the loopback interface needs the explicit
//! --insecure-plaintext flag, for a lab VM whose forwarded port is reachable
//! only from its host; a product image never passes it. `--hil-feed` lets
//! hosts push sensor frames into the room-node feed (`HostReq::Feed`, the
//! HIL's); without it the gateway refuses Feed. Any other flag is refused
//! (vigil_nodes::cli::gateway). The gateway is not in the RCU's product plan
//! (docs/devices/SECURITY.md); the QNX HIL starts it itself.

use std::path::Path;
use vigil_nodes::bus::IpcBus;
use vigil_nodes::cli;
use vigil_nodes::cli::gateway::{self, Link};
use vigil_nodes::gateway::Gateway;
use vigil_nodes::secure;

fn main() -> std::io::Result<()> {
    let (listen, link, hil_feed, ns) = match cli::or_exit("gateway", gateway::parse(&cli::args())) {
        gateway::Args::GenKey(path) => {
            let kp = secure::generate_keypair()?;
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                o.mode(0o600);
            }
            use std::io::Write;
            o.open(&path)?.write_all(secure::hex(&kp.private).as_bytes())?;
            println!("{}", secure::hex(&kp.public));
            return Ok(());
        }
        gateway::Args::Serve { listen, link, hil_feed, ns } => (listen, link, hil_feed, ns),
    };
    let mut gw = Gateway::new(IpcBus::new(ns.as_deref())).hil_feed(hil_feed);
    if hil_feed {
        eprintln!("gateway: --hil-feed: hosts may push frames into the room-node feed");
    }
    match link {
        Link::Secure { key, allow } => {
            let private = secure::load_private(Path::new(&key))?;
            let allowed = secure::load_allow_list(Path::new(&allow))?;
            eprintln!("gateway: listening on {listen} (Noise IK, {} allowed host key(s))", allowed.len());
            gw.serve_tcp_secure(&listen, &private, &allowed)
        }
        Link::Plain { .. } => {
            eprintln!("gateway: listening on {listen} (plaintext)");
            gw.serve_tcp(&listen)
        }
    }
}
