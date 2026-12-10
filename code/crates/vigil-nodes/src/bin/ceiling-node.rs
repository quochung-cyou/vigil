//! Room node process: the 60 GHz radar breathing pipeline behind `vigil-ceiling-1`.
//! usage: ceiling-node [--ns DIR]   (DIR: Linux backend namespace; ignored on QNX)

use vigil_nodes::ceiling::CeilingNode;
use vigil_nodes::cli::{self, ceiling_node};
use vigil_nodes::{names, serve};

fn main() -> std::io::Result<()> {
    let args = cli::or_exit("ceiling-node", ceiling_node::parse(&cli::args()));
    eprintln!("ceiling-node: serving {}", names::CEILING);
    serve::serve(names::CEILING, args.ns.as_deref(), &mut CeilingNode::default())
}
