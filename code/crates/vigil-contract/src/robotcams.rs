//! `vigil-robot-stream/1`: what the robot's cameras produced over a
//! recording, for the website's robot view (`<recording id>_robot.json`).
//!
//! - `depth`: the RealSense D435's depth image (what the sensor measured),
//!   colour-coded by distance, at the product's depth rate, while the D435
//!   is on (the robot out of its dock).
//! - `silhouette`: the carer's privacy view (docs/PLAN.md §1a #7, the
//!   default): the same frames as the robot's depth perception labels them,
//!   the person as a silhouette, nothing of their face or room.
//! - `head`: the head camera, only while its privacy shutter is open (an
//!   emergency with prior consent, or a call the resident started).
//! - `cloud`: the `vigil-pointcloud/1` manifest of the D435's points.
//!
//! Each video lists the recording time of every frame; a time between two
//! frames shows the earlier one, and a time more than one frame period past
//! the last frame of a run shows nothing (the sensor was off).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const ROBOT_STREAM_FORMAT: &str = "vigil-robot-stream/1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RobotVideo {
    /// File name of the H.264 video, next to the manifest.
    pub file: String,
    pub sha256: String,
    pub width: u32,
    pub height: u32,
    /// Playback rate: frame i is at i / fps in the video.
    pub fps: f32,
    /// Recording time of video frame i, s.
    pub frame_t: Vec<f32>,
    /// What the frames show and where every number comes from.
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RobotStreamManifest {
    /// [`ROBOT_STREAM_FORMAT`].
    pub format: String,
    pub recording: String,
    pub recording_sha256: String,
    /// The depth camera's own frame period, s (frames are listed in `frame_t`).
    pub depth_period_s: f32,
    /// Depth colour scale: near (red) to far (blue), m.
    pub depth_range_m: [f32; 2],
    pub depth: Option<RobotVideo>,
    pub silhouette: Option<RobotVideo>,
    pub head: Option<RobotVideo>,
    /// File name of the D435's `vigil-pointcloud/1` manifest, if written.
    pub cloud: Option<String>,
    pub notes: Vec<String>,
}

impl RobotVideo {
    /// Video frame for recording time `t`: the last frame at or before `t`,
    /// if it is less than `max_gap_s` old.
    pub fn frame_at(&self, t: f32, max_gap_s: f32) -> Option<usize> {
        let i = self.frame_t.partition_point(|&ft| ft <= t + 1e-4);
        (i > 0 && t - self.frame_t[i - 1] <= max_gap_s).then(|| i - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_found_by_time_and_gaps_show_nothing() {
        let v = RobotVideo {
            file: "d.mp4".into(),
            sha256: String::new(),
            width: 424,
            height: 240,
            fps: 5.0,
            frame_t: vec![10.0, 10.2, 10.4, 30.0],
            description: String::new(),
        };
        assert_eq!(v.frame_at(9.9, 0.25), None);
        assert_eq!(v.frame_at(10.0, 0.25), Some(0));
        assert_eq!(v.frame_at(10.3, 0.25), Some(1));
        assert_eq!(v.frame_at(10.7, 0.25), None, "the sensor was off");
        assert_eq!(v.frame_at(31.0, 1.5), Some(3));
    }
}
