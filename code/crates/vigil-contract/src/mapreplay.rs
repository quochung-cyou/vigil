//! `vigil-mapreplay/2`: the robot's onboarding mapping run, for the
//! website's onboarding reconstruction. A manifest (`<name>.json`, these
//! types) beside a little-endian binary payload (`<name>.bin`) of named
//! sections, and the run's `SiteMap` (`sitemapFile`), whose `mesh` names
//! the 3D surface file. Everything is in the robot's map frame (metres; the
//! dock at the start is the origin).
//!
//! Every element carries the time it was first measured, so the view
//! reveals the map as the robot built it. Sections (`ReplaySection.name`):
//! - `poses`: every other LiDAR scan, `f32 t, f32 x, f32 y, f32 yaw` (16 B):
//!   the robot's own pose estimate at that moment.
//! - `keyframes`: the batches. Per SLAM keyframe `f32 t, f32 x, f32 y,
//!   f32 yaw` (its final, loop-closed pose), `u32 lidar_first, u32
//!   lidar_count, u32 depth_first, u32 depth_count` (32 B).
//! - `lidar`: the keyframes' scan points at their final pose, `i16 x_mm,
//!   i16 y_mm` (4 B), in keyframe order; z = the scanner height.
//! - `depth` (when the depth camera ran): new surface only, the D435 points
//!   of the keyframe that first saw each `DEPTH_VOXEL_M` voxel, `i16 x_mm,
//!   i16 y_mm, i16 z_mm` (6 B), in keyframe order.
//! - `grid`: the final occupancy, row-major (`grid` header), per cell
//!   `u8 state (0 unknown, 1 free, 2 occupied), u16 first_seen_ds` (3 B,
//!   tenths of a second; 65535 = never seen).
//!
//! The mesh file (`SiteMap.mesh.file`): `u32 vertices, u32 triangles`, then
//! per vertex `i16 x_mm, i16 y_mm, i16 z_mm, u16 first_seen_ds` (8 B), then
//! per triangle three indices, `u16` if there are at most 65 535 vertices,
//! else `u32`.

use crate::{RobotSpec, P2};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const MAP_REPLAY_FORMAT: &str = "vigil-mapreplay/2";
/// The voxel that thins the replay's depth points to new surface, metres [D].
pub const DEPTH_VOXEL_M: f32 = 0.05;

/// The largest buffers of a run's upload, bytes [D, agreed with PLATFORM and
/// DEVICES: about twice their expected sizes]. The robot's encoder
/// (vigil_mapping::replay) refuses a run over any of them, and the bulk
/// channel (vigil-uplink) refuses them again at the gateway.
pub const MAX_PAYLOAD_BYTES: usize = 4_000_000;
pub const MAX_MESH_BYTES: usize = 2_000_000;
pub const MAX_SITEMAP_BYTES: usize = 256 * 1024;
pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;

/// One object of the run's site map (matched by `id` to `SiteMap.furniture`)
/// as the replay shows it appear.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReplayObject {
    pub id: String,
    /// When the robot had seen it: the median first-seen time of the map
    /// cells under its footprint, s.
    pub first_seen_s: f32,
    /// When the product classified it: the end of the mapping run, s.
    pub classified_s: f32,
    /// The classifier's fit of its size and height to its kind, 0–1.
    pub confidence: f32,
    /// For the manager to confirm: a low fit or a close runner-up kind.
    pub needs_confirmation: bool,
    /// The depth camera showed which side is the front (a seat's backrest,
    /// a bed's headboard), so the site map's yaw follows the Furniture
    /// convention (seats face local −y, a bed's head at local −x). False:
    /// the yaw gives only the long axis.
    pub front_measured: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MapReplayManifest {
    /// [`MAP_REPLAY_FORMAT`].
    pub format: String,
    pub space_id: String,
    /// The robot that mapped (drawn to scale in the view).
    pub robot: RobotSpec,
    pub duration_s: f32,
    /// The scanner's height above the floor, metres (z of the `lidar` points).
    pub lidar_height_m: f32,
    /// The run's site map, next to this file, and its sha256.
    pub sitemap_file: String,
    pub sitemap_sha256: String,
    pub payload: String,
    pub payload_sha256: String,
    #[ts(type = "number")]
    pub payload_bytes: u64,
    pub sections: Vec<ReplaySection>,
    pub grid: ReplayGrid,
    /// How the files were made: command, commit and the inputs' sha256.
    pub provenance: ReplayProvenance,
    /// The site map's objects as they appear in the run.
    #[serde(default)]
    pub objects: Vec<ReplayObject>,
    /// The plan frame the run's structure was found in, radians. Its
    /// estimate from the millimetre points here can differ from the run's,
    /// and the rooms with it; a rebuild uses this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub plan_rotation_rad: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReplaySection {
    pub name: String,
    #[ts(type = "number")]
    pub offset: u64,
    #[ts(type = "number")]
    pub bytes: u64,
    /// Records in the section (vertices + triangles for `mesh`: see the module notes).
    pub count: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReplayGrid {
    /// Corner of cell (0, 0), map frame, metres.
    pub origin: P2,
    pub res: f32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReplayProvenance {
    pub command: String,
    pub commit: String,
    /// (file or model name, sha256) of every input.
    pub inputs: Vec<[String; 2]>,
    /// What kind of numbers the replay holds ("measured (simulation)", ...).
    pub tag: String,
}
