//! What the room node's camera model perceived, frame by frame, and how well
//! it scored. Written next to a recording (`<id>_perception.json`, the
//! report as `<id>_perception_eval.json`); the website can show the model's
//! detections, keypoints and states over the simulated IR video. The truth
//! is recorded beside every frame for scoring only: the care engine and the
//! robot only ever receive the perceived state.

use crate::P2;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vigil_core::state::{PersonState, Role};

/// Postures the camera model classifies (per pixel, then voted per person).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum PerceivedPosture {
    LyingInBed,
    SittingInBed,
    SittingOnBedEdge,
    Standing,
    Walking,
    SittingInChair,
    LyingOnFloor,
    SittingOnFloor,
}

impl PerceivedPosture {
    /// In the order of the model's posture classes.
    pub const ALL: [PerceivedPosture; 8] = [
        PerceivedPosture::LyingInBed,
        PerceivedPosture::SittingInBed,
        PerceivedPosture::SittingOnBedEdge,
        PerceivedPosture::Standing,
        PerceivedPosture::Walking,
        PerceivedPosture::SittingInChair,
        PerceivedPosture::LyingOnFloor,
        PerceivedPosture::SittingOnFloor,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }

    pub fn on_floor(self) -> bool {
        matches!(self, PerceivedPosture::LyingOnFloor | PerceivedPosture::SittingOnFloor)
    }

    /// The posture a true person state looks like to the camera, or `None`
    /// for states the camera cannot see (bathroom, out of view).
    pub fn of_state(s: PersonState) -> Option<PerceivedPosture> {
        use PersonState as S;
        Some(match s {
            S::LyingInBed => PerceivedPosture::LyingInBed,
            S::SittingInBed => PerceivedPosture::SittingInBed,
            S::SittingOnBedEdge => PerceivedPosture::SittingOnBedEdge,
            S::SittingInChair | S::SittingInWheelchair => PerceivedPosture::SittingInChair,
            S::Standing => PerceivedPosture::Standing,
            S::WalkingWithAid | S::Walking => PerceivedPosture::Walking,
            S::Kneeling | S::SittingOnFloor => PerceivedPosture::SittingOnFloor,
            S::LyingOnFloor => PerceivedPosture::LyingOnFloor,
            S::OutOfView | S::InBathroom | S::InCommonArea => return None,
        })
    }
}

/// A person the model found in one frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PerceivedPerson {
    /// Tracker id, stable while the person stays in view.
    pub track_id: u32,
    /// Resident (the track that started in, or returned to, the bed) or Staff.
    pub role: Role,
    /// Box around the person's pixels, camera-image pixels (320 × 180): [x0, y0, x1, y1].
    pub bbox_px: [f32; 4],
    pub area_px: u32,
    /// [u, v, confidence] per keypoint, camera-image pixels, in
    /// `PerceptionSpec.keypoints` order.
    pub keypoints: Vec<[f32; 3]>,
    pub posture: PerceivedPosture,
    /// Share of the person's pixels voting for `posture`, 0-1.
    pub posture_confidence: f32,
    /// Floor-plan position back-projected through the fisheye calibration.
    pub position: Option<P2>,
    /// The walking aid was found at the person's side.
    pub with_aid: bool,
}

/// A non-person object the model segments (the walking aid, the robot).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PerceivedObject {
    pub bbox_px: [f32; 4],
    pub area_px: u32,
    pub position: Option<P2>,
    /// How far the position can be off, m, where the room node states it
    /// (the walking aid: its estimate's error bound); None: not stated.
    /// Always written, null when not stated: this frame crosses the node bus
    /// (CeilingRep::Camera, postcard), where a skipped field shifts every byte
    /// after it (tests/perception_postcard.rs). Files written before the field
    /// read as None (the TS type says both: absent, or null).
    #[serde(default)]
    #[ts(optional = nullable)]
    pub position_error_m: Option<f32>,
}

/// The model's output for one camera frame: the same on every run of the
/// same frames. How long it took is measured apart (`FrameTiming`), so a
/// perception file is the same bytes on every run of the same inputs. Files
/// written before that carry `latencyMs` here; it reads past it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PerceptionFrame {
    /// Seconds since the start of the recording.
    pub t: f32,
    pub people: Vec<PerceivedPerson>,
    pub walker: Option<PerceivedObject>,
    pub robot: Option<PerceivedObject>,
    /// The resident's state as handed to the care engine (temporally smoothed).
    pub resident_state: PersonState,
    /// The state filter's confidence in it, from the posture votes that
    /// confirmed it. 0 for a state inferred without a sighting (InBathroom or
    /// OutOfView: gone from view, by where they were last seen).
    pub resident_confidence: f32,
    /// Ground truth at the same instant: scoring only, never fed to the engine.
    pub truth_state: Option<PersonState>,
}

/// The model and how it runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PerceptionSpec {
    pub model: String,
    /// Model input [width, height], pixels.
    pub input_size: [u32; 2],
    /// Camera frames analysed per second.
    pub rate_hz: f32,
    /// Weights and activations quantised to INT8.
    pub int8: bool,
    pub params: u64,
    /// Multiply-accumulates per frame.
    pub macs: u64,
    /// Segmentation classes in output-channel order.
    pub classes: Vec<String>,
    pub keypoints: Vec<String>,
    /// Inference engine, e.g. "tract-onnx 0.23 (pure Rust, CPU)".
    pub runtime: String,
    /// sha256 of the deployed model file (provenance of every output).
    /// Always serialised (no skip): the spec crosses the QNX bus in postcard,
    /// which is not self-describing; `default` reads older JSON without it.
    #[serde(default)]
    pub model_sha256: Option<String>,
}

/// Perception outputs over one recording.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PerceptionRecording {
    /// The recording these frames belong to (`RecordingMeta.id`).
    pub recording: String,
    pub spec: PerceptionSpec,
    pub frames: Vec<PerceptionFrame>,
}

/// How long the perception of one camera frame took (vigil-perception
/// `Perceiver::perceive_timed`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FrameTiming {
    /// The frame's time, s: `PerceptionFrame::t` of the frame at the same index.
    pub t: f32,
    /// Inference, decoding, tracking and the state filter, ms, on the CPU
    /// that ran them: the host in-process, the node's on a remote bus.
    pub latency_ms: f32,
}

/// The measured timing of a perception recording, frame for frame
/// (`<recording id>_perception_timing.json` beside its
/// `<recording id>_perception.json`). Wall-clock time depends on the host
/// and its load, so it lives here, not in the perception file, which is the
/// same bytes on every run of the same inputs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PerceptionTiming {
    /// The recording (`PerceptionRecording::recording`).
    pub recording: String,
    /// One per perception frame, in the same order.
    pub frames: Vec<FrameTiming>,
}

/// One class's score.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClassScore {
    pub class: String,
    pub value: f32,
}

/// Event-level fall detection over held-out episodes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FallScores {
    pub episodes: u32,
    pub falls: u32,
    pub detected: u32,
    /// Fall alarms with no fall within the matching window.
    pub false_alarms: u32,
    pub precision: f32,
    pub recall: f32,
    /// Median time from the person reaching the floor to the alarm, seconds.
    pub median_time_to_detect_s: f32,
    /// Simulated activity the false alarms were counted over, hours.
    pub activity_hours: f32,
    /// False alarms scaled to a 10-hour night of the same activity mix.
    pub false_alarms_per_night: f32,
}

/// Scores of one model variant on the held-out test split.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VariantScores {
    /// "fp32" or "int8".
    pub variant: String,
    pub segmentation_iou: Vec<ClassScore>,
    pub mean_iou: f32,
    pub pck_005: f32,
    pub pck_010: f32,
    pub posture_accuracy: f32,
    /// Rows: true posture; columns: predicted posture, then "missed".
    pub posture_confusion: Vec<Vec<u32>>,
    pub latency_ms_p50: f32,
    pub latency_ms_p95: f32,
    /// Metric depth on the test split (models with a depth head only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub depth: Option<DepthScores>,
}

/// Monocular metric depth against the renderer's exact ranges, on the
/// depth grid's cells that see a surface (Eigen et al., NeurIPS 2014):
/// mean |d - d*| / d*, root-mean-square error, and the share of cells with
/// max(d / d*, d* / d) < 1.25; over all cells and over person cells.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DepthScores {
    pub abs_rel: f32,
    pub rmse_m: f32,
    pub delta1: f32,
    pub cells: u32,
    pub person_abs_rel: f32,
    pub person_rmse_m: f32,
    pub person_delta1: f32,
    pub person_cells: u32,
    /// The same per true class (floor, wall, bed, chair, ...).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<ClassDepth>>")]
    pub per_class: Vec<ClassDepth>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClassDepth {
    pub class: String,
    pub cells: u32,
    pub abs_rel: f32,
    pub rmse_m: f32,
    pub delta1: f32,
}

/// A result on a public real-world dataset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RealDatasetResult {
    pub name: String,
    /// The dataset's official page.
    pub url: String,
    /// What was evaluated and how (subset, labels, transfer).
    pub protocol: String,
    pub metrics: Vec<ClassScore>,
    /// The domain gap and other caveats, plainly.
    pub notes: String,
}

/// The evaluation report written by `vigil_perception_eval`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PerceptionReport {
    pub spec: PerceptionSpec,
    pub posture_classes: Vec<String>,
    /// Frames per split: train, val, test.
    pub dataset_frames: [u32; 3],
    /// How the test split differs from training.
    pub test_split: String,
    pub variants: Vec<VariantScores>,
    pub falls: FallScores,
    /// CPU the latencies were measured on (single thread).
    pub cpu: String,
    pub real_dataset: Vec<RealDatasetResult>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_visible_state_has_a_posture_and_back() {
        use PersonState as S;
        for s in [S::LyingInBed, S::SittingOnBedEdge, S::Walking, S::LyingOnFloor] {
            assert!(PerceivedPosture::of_state(s).is_some(), "{s:?}");
        }
        assert_eq!(PerceivedPosture::of_state(S::InBathroom), None);
        for (i, p) in PerceivedPosture::ALL.iter().enumerate() {
            assert_eq!(p.index(), i);
        }
        assert!(PerceivedPosture::LyingOnFloor.on_floor());
        assert!(!PerceivedPosture::LyingInBed.on_floor());
    }
}
