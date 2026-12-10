//! The care home at night: one simulation for the whole home.
//!
//! - Every apartment runs the apartment engine, `vigil_world::World`: its
//!   devices in simulation (robot body, ceiling IR camera, radars, LiDAR,
//!   walking aid) and the real product behind the apartment's product bus
//!   (camera perception, care rules, breathing pipelines, the robot's
//!   mission and planner), in process or on the QNX nodes.
//! - Simulated here: the wing (eight standard apartments along a corridor,
//!   lounge, dining room, nurse station, staff room, utility room,
//!   entrance), each resident's night (a behaviour model, [D]) and the night
//!   staff who walk between the apartments.
//! - One run writes the wing's overview and every apartment's own
//!   recording (`sim::HomeRun`); `output` names, hashes and writes them,
//!   and `run_diff` compares two runs' written files (`vigil_run_diff`).

pub mod aid;
pub mod apartment;
pub mod camera;
pub mod checkpoint;
pub mod door;
pub mod errands;
pub mod exit_strips;
pub mod give_way;
pub mod grid;
pub mod layout;
pub mod motion;
pub mod net_outputs;
pub mod output;
pub mod placement;
pub mod plan;
pub mod posture;
pub mod recorder;
pub mod resident;
pub mod routine;
pub mod run_diff;
pub mod scoring;
pub mod sim;
pub mod site;
pub mod staff;
pub mod story;
#[doc(hidden)]
pub mod test_support;
pub mod transfer;
pub mod walks;

pub use sim::{HomeRun, WingConfig, WingSim};
