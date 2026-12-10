//! E-Call pendant for the care home (docs/devices/ECALL.md).
//!
//! - [`radio`]: TI CC1312R in the EU social-alarm band (ETSI EN 300 220-3-1),
//!   bit-error model calibrated to the datasheet sensitivity;
//! - [`frame`]: authenticated over-the-air frames (AES-128-CCM, CRC-16);
//! - [`calibration`]: each unit's carrier correction: the synthesiser word, the
//!   demodulator's offset readout, the dock, over-the-air tracking and the
//!   receiver's discipline against the RCU's clock (ledger N-08);
//! - [`units`]: the TCXO's datasheet terms drawn per unit, and pairs calibrated
//!   through the product's own loop (the 200 000-pair draw);
//! - [`pendant`]: the pendant's firmware logic and energy use;
//! - [`receiver`]: the receiver on the Room Compute Unit (replay protection,
//!   de-duplication, supervision, duty cycle) and its product events;
//! - [`link`]: reachability over the wing from full-wave channel maps;
//! - [`modem`]: the UART link to the receiver LaunchPad (SLIP, CRC-16);
//! - [`serial`]: that UART, raw 115200 8N1;
//! - [`service`]: the `vigil-ecall` process on the RCU, and [`cli`] its command line;
//! - [`vectors`]: test vectors shared with the CC1312R firmware.

pub mod calibration;
pub mod cli;
pub mod frame;
pub mod link;
pub mod modem;
pub mod pendant;
pub mod radio;
pub mod radio_inputs;
pub mod receiver;
pub mod serial;
pub mod service;
pub mod units;
pub mod vectors;
