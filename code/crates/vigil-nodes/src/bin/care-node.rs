//! Care process: vigil-care rules behind `vigil-care`.
//! usage: care-node [--state DIR] [--ns DIR]
//!
//! `--state DIR`: where the node keeps its boot counter (BootStore::FILE_NAME),
//! created if missing; default the working directory. The RCU's plan passes
//! /data/vigil/care. Any other flag is refused (vigil_nodes::cli::care_node).

use vigil_nodes::care::{BootStore, CareNode};
use vigil_nodes::cli::{self, care_node};
use vigil_nodes::{names, serve};

fn main() -> std::io::Result<()> {
    let args = cli::or_exit("care-node", care_node::parse(&cli::args()));
    let state = match args.state {
        Some(dir) => {
            std::fs::create_dir_all(&dir)?;
            dir
        }
        None => std::env::current_dir()?,
    };
    let mut node = CareNode::new(BootStore::File(state.join(BootStore::FILE_NAME)))?;
    let boot = node.boot();
    eprintln!("care-node: boot {} (nonce {:016x}; counter in {}), serving {}", boot.counter, boot.nonce, state.display(), names::CARE);
    serve::serve(names::CARE, args.ns.as_deref(), &mut node)
}
