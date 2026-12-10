//! Simulator-side tools for the room-node camera perception
//! (vigil-perception): labelled IR datasets rendered with the radiometric
//! camera model, held-out episodes, and scoring. Nothing here ships; it
//! produces the data the product model is trained on and the numbers it is
//! judged by.

pub mod c1;
pub mod c2;
pub mod cloud_file;
pub mod configs;
pub mod dataset;
pub mod detections;
pub mod door_leaf;
pub mod e2;
pub mod e3;
pub mod e4;
pub mod e5;
pub mod episodes;
pub mod fall;
pub mod g;
pub mod jumps;
pub mod labels;
pub mod leaf_retrain;
pub mod metrics;
pub mod overlap;
pub mod realdata;
pub mod rv;
pub mod sampler;
pub mod scores_note;
pub mod stage;
pub mod validation;
pub mod walker_poses;
pub mod warmstart;
pub mod wsets;
