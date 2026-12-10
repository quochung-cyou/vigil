//! Care alarm rules (runs on the room node, QNX).
//!
//! Input: one `Observation` per perception frame (the person's state, the
//! walking-aid distance). Output: `Alert`s. State changes are debounced so a
//! single misclassified frame never raises an alarm.

pub mod config;
pub mod defaults;
pub mod devices;
pub mod dispatch;
pub mod door;
pub mod engine;
pub mod episode;
pub mod notices;
pub mod rules;

pub use config::CareConfig;
pub use defaults::{AUTO_RESOLVE_S, DEFAULT_AID_REACH_M, DEFAULT_DEBOUNCE_S, DEFAULT_EXIT_DWELL_S};
pub use devices::DeviceEvent;
pub use dispatch::{calls_staff, Assignment, DispatchPolicy, ResidentAt};
pub use door::DoorPlan;
pub use engine::{Alert, CareEngine, Observation, RobotDepthObservation};
pub use notices::{care_not_provisioned, care_plan_refused, care_provisioned, technical_notice};
pub use episode::{
    is_response, resolve_refusal, Boot, Call, Episode, EpisodeChange, EpisodeConfig, EpisodeKey, Episodes, Outcome, Refusal, Resolution,
    Response, StaffCommand,
};
pub use vigil_core::care::{MoveMethod, PostFallChecks, StaffActionKind};
/// Every time the rules take and give, on the node's monotonic clock.
pub use vigil_core::time::MonoS;
