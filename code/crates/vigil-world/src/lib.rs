//! One care-home apartment that drives the real product crates: the
//! apartment engine of the home simulation (vigil-wing runs one per
//! apartment).
//!
//! - Product code in the loop, behind a ProductBus (in process or the QNX
//!   node processes): vigil-perception (camera), vigil-radar (breathing),
//!   vigil-care (alarms), vigil-robot + vigil-nav (missions, planning,
//!   control); vigil-ecall (the resident's pendant and the RCU's E-Call
//!   receiver, through vigil-nodes' modem bridge: `pendant`).
//! - Simulated here: the apartment, the robot body, the sensors (ceiling IR
//!   camera through vigil-optics, radar signals and LiDAR through
//!   vigil-sim), and the recorder that writes the apartment's Recording.
//! - Not here: the people. The home moves residents and staff and tells
//!   each apartment who is inside it (`world::AptNow`).

pub mod apartment;
pub mod breathing;
pub mod camera_node;
pub mod demo_home;
pub mod devices;
pub mod footprint;
pub mod gait;
pub mod inputs;
pub mod kneel;
pub mod lidar_scene;
pub mod localisation;
pub mod nav_map;
pub mod pendant;
pub mod place_bounds;
pub mod place_frames;
#[cfg(any(test, feature = "n07-record"))]
pub mod pose_check;
pub mod product;
pub mod radar_link;
pub mod radar_trace;
pub mod recorder;
pub mod resident;
pub mod robot_body;
pub mod robot_sensors;
pub mod robot_stream;
pub mod site_frame;
pub mod staff;
pub mod walk;
pub mod world;

/// A rendered ceiling-camera frame (`render_cameras`).
pub use vigil_optics::render::Image as CameraImage;
pub use world::{
    camera_backend, render_cameras, thread_cpu_time, AidMove, AptNow, AptSetup, Detail, InsightsRun, ResidentNow, StaffCall, StepCost, World,
    WorldConfig,
};
