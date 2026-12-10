//! Vigil physics simulator.
//!
//! Each sensor model states its physics level at the top of its module.
//! The level is what the model actually solves, not a display effect.

pub mod body;
pub mod lidar;
pub mod radar;
pub mod radar_mount;
pub mod respiration;
pub mod rng_state;
pub mod scenario;
pub mod sleep_position;
pub mod vec3;
pub mod wheels;
