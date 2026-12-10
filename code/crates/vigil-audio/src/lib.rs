//! Two-way audio for the room node and the robot (docs/devices/AUDIO.md).
//!
//! - [`acoustics`]: image-source energy responses of a room per octave band,
//!   absorption from PTB's database, ISO 9613-1 air absorption, ISO 3382-1 T30;
//! - [`sti`]: Speech Transmission Index, IEC 60268-16 indirect method;
//! - [`g711`]: ITU-T G.711 µ-law, 20 ms frames;
//! - [`session`]: call control with the consent rules;
//! - [`service`]: the `vigil-audio` process, and [`cli`] its command line.

pub mod acoustics;
pub mod cli;
pub mod g711;
pub mod service;
pub mod session;
pub mod sti;

/// The bedroom material table extracted from PTB's database (tools/audio/ptb_absorption.py).
pub const ABSORPTION_JSON: &str = include_str!("../data/absorption.json");
