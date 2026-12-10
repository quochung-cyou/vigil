//! room-node: the room-node runtime process (vigil-nodes runtime.rs), started
//! by vigil-supervisor (plans/rcu.json).
//!
//!   room-node --commands FILE [--ns DIR]
//!
//! It serves the feed (`vigil-room-feed`) that camd (camera) and xm125d
//! (radar), or the gateway in the HIL, push frames into. It drives the
//! ceiling and care nodes with them and hands the outputs to the site link.
//! It runs until its sources end (the HIL's last frame); on a device, never.
//! Without a radar producer the radar loop simply waits.
//!
//! The staff commands from the site take a thread of their own
//! (vigil_room::command_path): `--commands` is the command gate's state (the
//! product image: /data/vigil/room/commands.json), the keys are the image's.
//! Any other flag is refused (vigil_room::cli::room_node).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use vigil_nodes::bus::{IpcBus, ProductBus};
use vigil_nodes::command::COMMAND_KEYS;
use vigil_nodes::{cli, runtime, sources};
use vigil_room::cli::room_node;
use vigil_room::SiteLinkUplink;

fn main() -> std::io::Result<()> {
    let room_node::Args { commands: state, ns } = cli::or_exit("room-node", room_node::parse(&cli::args()));
    let (camera, radar) = sources::serve_feed(ns.as_deref());
    let uplink = SiteLinkUplink::open(ns.as_deref())?;
    eprintln!("room-node: serving vigil-room-feed; outputs to the site link");
    let stop = Arc::new(AtomicBool::new(false));
    {
        let (ns, stop) = (ns.clone(), Arc::clone(&stop));
        std::thread::Builder::new().name("staff-commands".into()).spawn(move || {
            match vigil_room::command_path(ns, state, COMMAND_KEYS.to_vec(), stop) {
                Ok(s) => eprintln!("room-node: staff commands: {} applied, {} answered at the gate", s.applied, s.answered),
                Err(e) => eprintln!("room-node: staff commands stopped: {e}; the care rules go on, commands wait unanswered"),
            }
        })?;
    }
    let bus_ns = ns.clone();
    let stats = runtime::run(
        camera,
        Some(radar),
        move || Box::new(IpcBus::new(bus_ns.as_deref())) as Box<dyn ProductBus + Send>,
        Box::new(uplink),
    )?;
    stop.store(true, Ordering::Relaxed);
    eprintln!(
        "room-node: sources ended: {} camera frames ({} care alerts), {} radar frames ({} breathing estimates)",
        stats.camera_frames, stats.care_alerts, stats.radar_frames, stats.breathing_estimates
    );
    Ok(())
}
