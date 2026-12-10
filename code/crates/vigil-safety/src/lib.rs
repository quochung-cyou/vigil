//! The care robot's safety controller.
//!
//! On the robot this logic runs on the TI TMS570LC4357 (lockstep Cortex-R5F,
//! SPNS195C), between the main computer and the motor drivers. It alone
//! enables motor torque (hardware/robot/WIRING.md). The main computer only
//! sends motion requests over a UART link (`link`). The controller shapes
//! them to the speed and acceleration limits and watches a heartbeat. It
//! also reads its own sensors through input conditioning (`sensors`): the
//! bumper segments, the cliff ToF sensors, both e-stop contacts, the neck
//! clutch switch and the wheel encoders. On any stop condition it brakes at
//! the braking limit, then removes torque (stop category 1, IEC 60204-1
//! terms), and latches until a reset request arrives with the cause cleared.
//!
//! Speed and separation monitoring against people (the LiDAR protective
//! field) stays on the main computer, in vigil-robot's `separation`. It needs
//! the LiDAR scan processing, which the MCU does not do. Its failure is
//! caught here: a dead main computer stops sending heartbeats, and the robot
//! brakes. The controller is the backstop for contact, drops, overspeed and
//! loss of control. The main computer reduces how often the backstop has to
//! act.
//!
//! The core is `no_std` and allocation-free, for the MCU's Rust target
//! `armebv7r-none-eabihf` (bare Armv7-R, big-endian, hardfloat; the
//! TMS570LC4357 "supports the big-endian [BE32] format", SPNS195C §1.1).
//! That target is Tier 3: the stable toolchain ships no prebuilt `core` for
//! it, so the crate has not yet been built for it (2026-11-15: error E0463,
//! can't find crate for `core`). It is checked as `no_std` on the host with
//! `--no-default-features`. A BE32 firmware image also needs the GNU linker
//! with `-mbe32` (the Rust target page). The `std` feature adds the
//! `vigil-safety-link` bring-up tool for the main computer side.

#![cfg_attr(not(feature = "std"), no_std)]

pub mod config;
pub mod controller;
pub mod driver;
pub mod link;
pub mod sensors;

pub use config::SafetyConfig;
pub use controller::{Inputs, Outputs, SafetyController, SafetyState, StopReason};
pub use driver::MainLink;
pub use link::{Frame, FrameParser, MotionRequest, Status, Zone};
