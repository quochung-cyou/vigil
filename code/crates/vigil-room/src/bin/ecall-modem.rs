//! The E-Call modem bridge on the Room Compute Unit (vigil_nodes::ecall_modem).
//!
//! usage: ecall-modem --serial /dev/ser3 [--ns DIR]
//!
//! `--serial`: the receiver LaunchPad's UART (RP1 UART2 is /dev/ser3 on the
//! product image, docs/devices/RCU.md). Needs `vigil-ecall` and `vigil-care`
//! running; the care rules' replies go to the site link (`vigil-sitelink`),
//! opened when it answers.
//!
//! It is built here, beside room-node, because both hand the care rules'
//! replies to the same site-link uplink (vigil_room::SiteLinkUplink). Any
//! other flag is refused (vigil_room::cli::ecall_modem).

use std::sync::Arc;
use vigil_nodes::cli;
use vigil_nodes::ecall_modem::{self, OpenUplink};
use vigil_nodes::runtime::Uplink;
use vigil_room::cli::ecall_modem as modem_cli;
use vigil_room::SiteLinkUplink;

fn main() {
    let modem_cli::Args { serial, ns } = cli::or_exit("ecall-modem", modem_cli::parse(&cli::args()));
    let port = vigil_ecall::serial::open(&serial).unwrap_or_else(|e| {
        eprintln!("ecall-modem: {}: {e}", serial.display());
        std::process::exit(1)
    });
    eprintln!("ecall-modem: modem on {}, 115200 8N1", serial.display());
    let up_ns = ns.clone();
    let open_up: OpenUplink = Arc::new(move || SiteLinkUplink::open(up_ns.as_deref()).map(|u| Box::new(u) as Box<dyn Uplink>));
    if let Err(e) = ecall_modem::run(port, ns.as_deref(), open_up) {
        eprintln!("ecall-modem: {e}");
        std::process::exit(1);
    }
}
