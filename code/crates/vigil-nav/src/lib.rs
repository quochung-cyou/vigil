//! Navigation for the care robot (runs on the robot, QNX).
//!
//! The map is an occupancy grid. On hardware it comes from SLAM on the LiDAR;
//! in simulation it is rasterised from the apartment's confirmed floor plan
//! (vigil-mapping `floor_plan::grid`, from the robot's commissioning message).
//!
//! The state-lattice planner (`lattice`, with `footprint`, `obstacles` and
//! `models`) plans any footprint, a union of convex parts, with a motion
//! model, checking every motion exactly: the residents' walks, with and
//! without their walkers (vigil-world `gait` sets it up for people;
//! vigil-wing walks the plans, vigil-day times its day from them). `plan`
//! and `smooth` stay for the robot's own disc.
//!
//! # Planner benchmark (#145 phase 2a)
//!
//! `tests/lattice_bench.rs` (`cargo test --release -p vigil-nav --test
//! lattice_bench -- --ignored --nocapture`): the care apartment's walls and
//! furniture as plain rectangles (copied from vigil-world's apartment.rs),
//! on 176 x 86 lattice points at 0.05 m, random start/goal pairs from fixed
//! seeds. The expansion counts are the machine-independent measure: the
//! search is deterministic, so they are the same on any machine for this
//! code. The CPU times are this host's on-CPU time per plan (Linux
//! schedstat), an AMD EPYC 7R13 shared at a load average of about 220 on
//! 16 cores; wall times there were many times longer and are not recorded.
//! The kernel accounts on-CPU time in about 1 ms ticks here, so readings
//! under a few milliseconds are coarse.
//!
//! | Case | Plans | Expansions p50 / p99 / max | CPU ms p50 / p99 / max |
//! |---|---|---|---|
//! | Walker, 72 headings, outside the bathroom | 141 | 171 / 13,948 / 15,928 | 1.0 / 32.7 / 34.3 |
//! | Walker, 72 headings, all pairs (bathroom too) | 240 | 845 / 64,141 / 91,724 | 3.0 / 139.7 / 269.2 |
//! | Disc (no walker) | 100 | 79 / 1,590 / 1,829 | 1.0 / 2.0 / 2.0 |
//!
//! The slow walker plans all start or end inside the bathroom, which has no
//! 1.5 m turning circle; the design parks the walker outside it.
//!
//! Memory: 19.8 MB for the walker planner (1.09 M states, B16′'s measure), reused from plan
//! to plan. No robot process plans on the lattice, so no robot memory or
//! timing figure applies.

pub mod astar;
pub mod footprint;
pub mod geom;
pub mod grid;
pub mod lattice;
pub mod models;
pub mod obstacles;
pub mod pursuit;
pub mod shape;
pub mod smooth;
#[cfg(test)]
mod test_rng;

pub use astar::plan;
pub use footprint::{Footprint, Part};
pub use geom::Pose2;
pub use grid::Grid;
pub use lattice::{Goal, Plan, PlanError, Planner, SearchConfig, SegKind, Segment, Suffix};
pub use models::{Holonomic2D, Model, Stepper};
pub use obstacles::{LatticeGrid, Obstacles};
pub use pursuit::{Pursuit, PursuitConfig, VelocityCommand};
pub use smooth::smooth;
