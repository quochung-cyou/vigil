//! Data contract between the Vigil simulator/gateway and the website.
//!
//! Units: metres, seconds, radians; world frame x east, y north, z up.
//! Floor-plan points are `[x, y]`. JSON field names are camelCase.
//! TypeScript bindings: `cargo test -p vigil-contract` writes them to
//! `web/src/data/contract/generated` (see `code/.cargo/config.toml`).

pub mod assembly;
pub mod calendar;
/// The simulator's checkpoint only (feature `checkpoint`, never in a product build).
#[cfg(feature = "checkpoint")]
pub mod checkpoint_json;
pub mod cloud;
pub mod day;
pub mod door;
pub mod episodes;
pub mod fixtures;
pub mod events;
pub mod frame;
pub mod hardware;
pub mod insights;
pub mod layout;
pub mod mapreplay;
pub mod navmap;
pub mod night_log;
pub mod perception;
pub mod pointcloud;
pub mod radar_trace;
pub mod recording;
pub mod robot;
pub mod robotcams;
pub mod sensors;
pub mod site_files;
pub mod sitemap;
pub mod split;
pub mod vitals;
pub mod wing;

pub use assembly::*;
pub use calendar::RunCalendar;
pub use cloud::*;
pub use day::*;
pub use episodes::*;
pub use events::*;
pub use frame::*;
pub use hardware::*;
pub use insights::*;
pub use layout::*;
pub use mapreplay::*;
pub use navmap::*;
pub use night_log::*;
pub use perception::*;
pub use pointcloud::*;
pub use radar_trace::*;
pub use recording::*;
pub use robot::*;
pub use robotcams::*;
pub use sensors::*;
pub use site_files::*;
pub use sitemap::*;
pub use vitals::*;
pub use wing::*;

/// A time on a node's monotonic clock, seconds (vigil-core's, shared with the node).
pub use vigil_core::time::MonoS;

/// A point on the floor plan, metres.
pub type P2 = [f32; 2];
/// A point in the world, metres.
pub type P3 = [f32; 3];
