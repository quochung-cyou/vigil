//! Robot modes and light states, shared by the mission logic and the UI.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum RobotMode {
    Docked,
    Navigating,
    /// Recorded before the 2026-11-15 descope; nothing produces it. The robot
    /// was fetching or pushing the walking aid: walker delivery is descoped
    /// (docs/results/walker_delivery_descoped.md); kept so recorded nights,
    /// the HIL's pinned input and the cloud's stored robot status still read.
    FetchingAid,
    /// Recorded before the 2026-11-15 descope; nothing produces it. The robot
    /// was beside the bed, idling after it delivered the walking aid: walker
    /// delivery is descoped (docs/results/walker_delivery_descoped.md); kept
    /// so recorded nights still read. (vigil-day's scripted day no longer
    /// uses it: its companion rounds wait at the robot's waiting place.)
    AtBedside,
    Responding,
    Waiting,
    Returning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum LightMode {
    Off,
    /// Soft amber floor light (>= 590 nm) for night walking.
    AmberPath,
    /// Pulsing attention ring during a response.
    Attention,
    /// Talking (two-way audio open).
    Talking,
}
