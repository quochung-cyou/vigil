//! The care robot's hardware design, in one place.
//!
//! `design` holds the dimensions and motion limits, `routes` the level-route
//! requirement and the ramp a threshold on a route needs, `suspension` the drive
//! wheels' sprung arms, `drive` their speed loop (the EPOS4's PI), `mass` the parts and
//! their inertia, `stability` the tipping and sliding checks, `power` and
//! `battery` the electrical budget and the dock charge model, `datasheets`
//! the index of vendor documents behind the numbers, `inventory` the designed
//! components, `walkers` the reference walking aid in the residents' rooms,
//! `charge` the charging contacts, the dock they meet and the docking pose.
//! The writers generate the files a build team needs (URDF for ROS 2, MJCF
//! for MuJoCo, BOM, wiring, datasheet index) and the website
//! export from that single source, so the simulation, the drawings and the
//! website never disagree.

pub mod asm;
pub mod assembly;
pub mod battery;
pub mod boards;
pub mod charge;
pub mod datasheets;
pub mod devices;
pub mod harness;
pub mod design;
pub mod docs;
pub mod drive;
pub mod export;
pub mod inventory;
pub mod layout;
pub mod links;
pub mod mass;
pub mod mjcf;
pub mod power;
pub mod print;
pub mod radio;
pub mod room;
pub mod routes;
pub mod stability;
pub mod suspension;
pub mod urdf;
pub mod walkers;
mod xml;

pub use design::RobotDesign;
pub use mass::{MassModel, Part, Shape};
