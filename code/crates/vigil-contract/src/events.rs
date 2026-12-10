//! Care events: what the product reports to staff, and what the robot does.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
pub use vigil_core::care::{EventKind, Severity};
use vigil_core::state::PersonState;

/// `CareEvent::source` of the staff app's events (acknowledged, arrived, resolved).
pub const STAFF_APP: &str = "staff-app";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CareEvent {
    pub t: f32,
    pub kind: EventKind,
    pub severity: Severity,
    pub resident_id: String,
    /// Which part of the system produced it ("ceiling-node-1", "robot", "staff-app").
    pub source: String,
    pub message: String,
    pub state: Option<PersonState>,
}
