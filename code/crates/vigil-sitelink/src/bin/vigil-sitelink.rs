//! The site link process on a site device (robot, room node).
//!
//! usage: vigil-sitelink (--serial SERIAL | --serial-file FILE) --key FILE
//!                       (--gateway HOST:PORT | --gateway-file FILE)
//!                       (--gateway-public HEX | --gateway-public-file FILE)
//!                       --dir /data/vigil/sitelink [--ns DIR]
//!
//! `--key` is this device's Noise private key (hex, mode 0600; its public half
//! is on the gateway's site allow-list); the gateway's address and public key
//! are written at commissioning (the `-file` forms, so the supervisor's plan
//! stays the same on every site). The device's outbox and maps live under `--dir`.
//! Any other flag is refused (vigil_sitelink::cli).

use std::path::Path;
use vigil_sitelink::cli;
use vigil_sitelink::{service, DeviceIdentity, Forwarder, Gateway};
use vigil_uplink::Limits;

fn fail(m: String) -> ! {
    eprintln!("vigil-sitelink: {m}");
    std::process::exit(2)
}

fn main() {
    let a = cli::or_exit("vigil-sitelink", cli::parse(&cli::args()));
    let read = |g: &cli::Given| g.read().unwrap_or_else(|e| fail(e.to_string()));
    let serial = read(&a.serial);
    let private = vigil_link::secure::load_private(Path::new(&a.key)).unwrap_or_else(|e| fail(format!("{}: {e}", a.key.display())));
    let public = cli::gateway_public(&read(&a.gateway_public)).unwrap_or_else(|e| fail(e));
    let gateway = Gateway { addr: read(&a.gateway), public };
    let fwd = Forwarder::open(DeviceIdentity { serial: serial.clone(), private }, gateway.clone(), &a.dir, Limits::default())
        .unwrap_or_else(|e| fail(format!("{}: {e}", a.dir.display())));
    eprintln!("vigil-sitelink: {serial} to the gateway at {} as {}", gateway.addr, service::SERVICE);
    if let Err(e) = service::run(fwd, a.ns.as_deref()) {
        eprintln!("vigil-sitelink: {e}");
        std::process::exit(1);
    }
}
