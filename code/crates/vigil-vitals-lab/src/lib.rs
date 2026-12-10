//! Breathing-radar validation for Vigil (Linux only).
//!
//! - [`scene`]: the bedroom the ceiling radar sees, with the commissioned
//!   mount, the resident's lying positions and the unmeasured materials [M].
//! - [`night`]: one validation night through the product's pipeline.
//! - [`head`]: the robot's head radar over a person lying on the floor
//!   (robot-like geometries, the same respiration model and pipeline).
//! - [`gate`]: choosing the product's report gate on the validation split.
//! - [`pause`]: the breath-pause selection (ledger N-56): the candidates'
//!   measures, the objective, the test split scored once, the integrity check.
//! - [`record_compare`]: a validation run's records against an earlier run's.
//! - [`bland_altman`]: agreement statistics.
//! - [`matv5`] and [`real`]: the public clinical radar dataset.
//! - [`provenance`]: what every output file records about how it was made.

pub mod bland_altman;
pub mod gate;
pub mod head;
pub mod matv5;
pub mod night;
pub mod pause;
pub mod provenance;
pub mod real;
pub mod record_compare;
pub mod scene;
