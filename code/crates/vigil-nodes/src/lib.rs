//! The Vigil product as separate processes.
//!
//! The simulator produces physics only (sensor frames); everything after the
//! sensors is product code from vigil-radar, vigil-care and vigil-robot,
//! unchanged, wrapped here as message-driven nodes:
//!
//! - `ceiling-node`: the room node's radar breathing pipeline;
//! - `care-node`: care rules over the room node's observations, raising alerts;
//! - `robot-node`: the robot's mission (navigation, separation monitoring);
//! - `gateway`: TCP from the host (simulator, recorder) to the nodes;
//! - `ecall-modem`: the E-Call receiver LaunchPad's UART to `vigil-ecall`,
//!   and its events to the care rules ([`ecall_modem`]).
//!
//! Nodes talk send/receive/reply through vigil-ipc: QNX native message
//! passing (name_attach / MsgSend / MsgReceive / MsgReply) on QNX, Unix
//! sockets with the same semantics on Linux, so the same binaries and the
//! same [`bus::ProductBus`] run in-process, across Linux processes, or on QNX.

pub mod bus;
pub mod care;
pub mod ceiling;
#[cfg(feature = "sim-checkpoint")]
pub mod checkpoint;
pub mod ecall_modem;
pub mod cli;
pub mod command;
pub mod commissioned;
pub mod gateway;
pub mod insights_node;
pub use vigil_link::keepalive;
pub mod msg;
pub mod names;
pub mod node;
pub mod perception_node;
pub mod radar_dsp;
pub mod robot;
pub mod runtime;
pub use vigil_link::secure;
pub mod serve;
pub mod sources;
pub use vigil_link::wire;
