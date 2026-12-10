//! Sleep, behaviour and fall-risk insights, computed by the product from
//! its own outputs and never from the simulator's truth.
//!
//! On the room node (QNX), per night:
//! 1. [`epoch`]: camera perception frames and radar breathing estimates
//!    folded into 30 s epochs (place, body movement, staff present,
//!    breathing, walking from the perceived track);
//! 2. [`sleep`]: each epoch scored asleep or awake by a frozen model;
//! 3. [`night`]: the night's summary and sleep timeline;
//!
//! Alarm episodes and staff responses are not computed here: they are the
//! room node's own records (vigil_care::episode, logged as `AlarmEpisode`).
//!
//! [`node::NodeInsights`] ties them together and answers live status cards.
//! Only the epochs, the summary and the timeline leave the device.
//!
//! In the cloud, over nights: [`behaviour`] (common behaviours and changes
//! from the resident's own baseline) and [`risk`] (care-plan suggestions for
//! staff to accept or reject). [`evidence`] lists the published findings
//! they rest on.
//!
//! Every output carries a `Provenance` and the constants it used.

pub mod behaviour;
pub mod clock;
pub mod epoch;
pub mod evidence;
pub mod night;
pub mod node;
pub mod risk;
pub mod sleep;

pub use node::{NightReport, NodeInsights, NodeSetup};
pub use sleep::SleepModel;
