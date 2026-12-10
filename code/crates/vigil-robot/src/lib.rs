//! Care-robot mission logic (runs on the robot, QNX).
//!
//! The mission manager turns care alerts (from the room node) and its own
//! perception of the room into goals, motion, light, voice and sensing.

pub mod body;
pub mod depth;
pub mod lidar;
pub mod mission;
pub mod navigator;
pub mod safety_status;
pub mod separation;
pub mod view;

pub use body::BodyTargets;
pub use mission::{Clearance, MissionManager, MissionOutput, MissionPlaces};
pub use navigator::{Navigator, Obstacle};
pub use safety_status::SafetyStatus;
pub use view::WorldView;
/// The docking pose at a floor plan's dock item (vigil-hw `charge`), for the
/// commissioning's dock rule (vigil-nodes commissioned.rs).
pub use vigil_hw::charge::docking_pose_of;
