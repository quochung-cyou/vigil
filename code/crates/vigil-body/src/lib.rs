//! The rigged human bodies, meant as the one body for every consumer.
//!
//! The rigged humans in `assets/humans` (CC0, `assets/humans/INTEGRATION.md`):
//! the ceiling IR camera renders them (vigil-optics), the perception labels
//! come from their skeleton, and the website draws the same files in the same
//! pose. Not yet every consumer: the LiDAR still sees people as cylinders
//! (vigil-world `lidar_scene`) and the radar as a point torso (vigil-world
//! `resident::body_points`).
//!
//! - [`asset`] loads a .glb: nodes, skin, mesh parts, clips.
//! - [`clip`] samples clips and mixes them as three.js's AnimationMixer does.
//! - [`rig`] holds the rules: which character a person is, which clip a state
//!   plays, cross-fade time, walk-cycle timing.
//! - [`breath`] shapes breathing: the chest and abdomen morph targets.
//! - [`pose`] evaluates a recorded [`vigil_contract::BodyPose`] into bone
//!   matrices, skinned triangles and joint positions in world coordinates.
//! - [`ik`] solves contacts the clips cannot know (seated feet, walker grips).
//! - [`tracker`] is the one pose function: it turns the simulator's person
//!   frames, over time, into the `BodyPose` recorded for every frame.
//! - [`library`] loads the files once per process.

pub mod asset;
pub mod bed;
pub mod breath;
pub mod clip;
pub mod duvet;
pub mod ik;
pub mod library;
pub mod math;
pub mod pose;
pub mod rig;
pub mod stature;
pub mod tracker;

pub use library::{library, Library};
pub use pose::{evaluate, Facet, Posed, SkinnedPart, KEYPOINTS};
pub use ik::Contacts;
pub use tracker::{body_of, still, still_contacts};
pub use rig::{CharacterId, Surface};
pub use tracker::PoseTracker;
