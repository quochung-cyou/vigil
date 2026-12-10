//! Software-in-the-loop runs of the Vigil product against the simulator (the
//! name "hil" is historical: no hardware is in the loop; the QNX runs are QNX
//! SDP 8.0 x86_64 in a QEMU VM, emulated).
//!
//! The same driver code talks to any [`vigil_nodes::bus::ProductBus`]: the
//! nodes in this process, node processes over vigil-ipc on Linux, or the
//! gateway inside the QNX VM. Each run writes its outputs and timings, and
//! [`compare`] checks two runs one-for-one.

pub mod carer_distance;
pub mod closed_loop;
pub mod compare;
pub mod radar;
pub mod resim;
pub mod standoff;
pub mod stats;
