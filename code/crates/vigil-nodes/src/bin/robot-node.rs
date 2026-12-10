//! Robot process: vigil-robot's mission behind `vigil-robot`.
//! usage: robot-node [--ns DIR]

use vigil_nodes::cli::{self, robot_node};
use vigil_nodes::robot::RobotNode;
use vigil_nodes::{names, serve};

fn main() -> std::io::Result<()> {
    let args = cli::or_exit("robot-node", robot_node::parse(&cli::args()));
    eprintln!("robot-node: serving {}", names::ROBOT);
    serve::serve(names::ROBOT, args.ns.as_deref(), &mut RobotNode::default())
}
