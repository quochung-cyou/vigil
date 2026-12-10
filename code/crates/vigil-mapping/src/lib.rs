//! The robot's onboarding map of an apartment (product code, runs on the
//! robot under QNX).
//!
//! A real apartment has no authored layout file. On installation the robot
//! drives itself through the apartment once (explore.rs), builds a 2D map by
//! LiDAR SLAM (slam.rs: correlative scan matching + pose graph with loop
//! closure), fuses its depth camera into a 3D surface (tsdf.rs, mesh.rs), and
//! derives what the product needs from that: walls, doors and rooms, the
//! furniture, proposed care zones and named places for staff to confirm
//! (structure.rs, zones.rs). The result is a `vigil_contract::SiteMap`, from
//! which the robot's navigation grid, its mission places and the room node's
//! room context are provisioned (sitemap.rs).
//!
//! Not yet: the ceiling camera's pose. `SiteMap.sensors` stays empty until
//! the room camera can report where it sees the robot (registration by PnP
//! on the robot's head at known map poses needs that detection).
//!
//! The map frame is the robot's pose on its dock when mapping starts.

pub mod ceiling;
pub mod classify;
pub mod explore;
pub mod floor_plan;
pub mod geom;
pub mod graph;
pub mod localize;
pub mod matcher;
pub mod mesh;
pub mod occupancy;
pub mod odom;
pub mod provision;
pub mod raster;
pub mod register;
pub mod replay;
pub mod scan;
pub mod sitemap;
pub mod slam;
pub mod structure;
pub mod surfaces;
#[cfg(test)]
mod testing;
pub mod tsdf;
pub mod zones;

pub use explore::{ExploreConfig, MappingMission, Outcome};
pub use geom::Se2;
pub use occupancy::{Cell, Occupancy};
pub use odom::WheelOdometry;
pub use scan::LaserScan;
pub use slam::{Slam, SlamConfig};
