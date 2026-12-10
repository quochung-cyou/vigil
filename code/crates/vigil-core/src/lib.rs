//! Shared types for every Vigil process, on QNX and in the simulator.
//!
//! Nothing in this crate may depend on the operating system: it is the
//! contract between the product code (QNX) and the simulator (Linux).

pub mod care;
pub mod hex_u64;
pub mod iq;
pub mod radar;
pub mod robot;
pub mod state;
pub mod tick;
pub mod time;

/// Speed of light in vacuum, m/s (exact, SI definition).
pub const SPEED_OF_LIGHT: f64 = 299_792_458.0;
