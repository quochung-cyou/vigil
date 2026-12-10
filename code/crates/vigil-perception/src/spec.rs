//! The model's interface, shared with the trainer (perception/vigil_net.py):
//! input 1×1×INPUT_H×INPUT_W, the camera's 8-bit IR image scaled to 0-1 and
//! padded with black rows (PAD_TOP above and below); three outputs on the
//! stride-4 grid, logits: `seg` (SEG_CLASSES), `posture` (one per
//! `PerceivedPosture`, meaningful on person cells) and `heat` (one keypoint
//! heatmap per KEYPOINTS entry). v2 models add `depth` (see DEPTH_STRIDE).

use vigil_contract::PerceivedPosture;

/// Camera image delivered by the room node: the IMX708 16:9 frame binned to 320 × 180.
pub const CAMERA_W: usize = 320;
pub const CAMERA_H: usize = 180;
/// The network input is the camera image padded with PAD_TOP black rows above and below.
pub const PAD_TOP: usize = 6;
pub const INPUT_W: usize = CAMERA_W;
pub const INPUT_H: usize = CAMERA_H + 2 * PAD_TOP;
/// Output cell size, input pixels.
pub const STRIDE: usize = 4;
pub const GRID_W: usize = INPUT_W / STRIDE;
pub const GRID_H: usize = INPUT_H / STRIDE;

/// v2 models only: the fourth output, `depth`, on a stride-2 grid: the
/// natural log of the range in metres from the lens along each cell's ray
/// (perception/vigil_net.py, VigilNet2).
pub const DEPTH_STRIDE: usize = 2;
pub const DEPTH_GRID_W: usize = INPUT_W / DEPTH_STRIDE;
pub const DEPTH_GRID_H: usize = INPUT_H / DEPTH_STRIDE;
/// Ranges the depth head is trained on, m (vigil_net.py DEPTH_MIN_M, DEPTH_MAX_M).
pub const DEPTH_MIN_M: f32 = 0.2;
pub const DEPTH_MAX_M: f32 = 12.0;

/// Segmentation classes, output-channel order.
pub const SEG_CLASSES: [&str; 6] = [
    "background",
    "bed",
    "furniture",
    "person",
    "walker",
    "robot",
];
pub const SEG_BACKGROUND: usize = 0;
pub const SEG_BED: usize = 1;
pub const SEG_FURNITURE: usize = 2;
pub const SEG_PERSON: usize = 3;
pub const SEG_WALKER: usize = 4;
pub const SEG_ROBOT: usize = 5;

/// v2 models segment the room for its point cloud: v1's classes keep their
/// indices (v1's "background" becomes the floor), walls and chairs are
/// appended, so every rule that looks for people, the walker, the robot or
/// the bed reads the same channels in both.
pub const SEG_CLASSES_V2: [&str; 8] = [
    "floor",
    "bed",
    "furniture",
    "person",
    "walker",
    "robot",
    "wall",
    "chair",
];
pub const SEG_WALL: usize = 6;
pub const SEG_CHAIR: usize = 7;

/// Class names of a segmentation output with `channels` channels (6: v1, 8: v2).
pub fn seg_classes(channels: usize) -> Option<&'static [&'static str]> {
    match channels {
        6 => Some(&SEG_CLASSES),
        8 => Some(&SEG_CLASSES_V2),
        _ => None,
    }
}

/// A v2 class in v1's classes: walls are background, chairs furniture.
pub fn v1_class(c: u8) -> u8 {
    match c as usize {
        SEG_WALL => SEG_BACKGROUND as u8,
        SEG_CHAIR => SEG_FURNITURE as u8,
        _ => c,
    }
}

pub const POSTURES: [PerceivedPosture; 8] = PerceivedPosture::ALL;

/// Keypoints, heatmap-channel order (left/right are the person's own sides).
pub const KEYPOINTS: [&str; 14] = [
    "head",
    "neck",
    "left_shoulder",
    "right_shoulder",
    "left_elbow",
    "right_elbow",
    "left_wrist",
    "right_wrist",
    "left_hip",
    "right_hip",
    "left_knee",
    "right_knee",
    "left_ankle",
    "right_ankle",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keypoints_match_the_simulator_mannequin() {
        assert_eq!(KEYPOINTS, vigil_optics::mannequin::KEYPOINTS);
    }

    #[test]
    fn v2_classes_extend_v1_at_the_same_indices() {
        for (i, c) in SEG_CLASSES.iter().enumerate().skip(1) {
            assert_eq!(SEG_CLASSES_V2[i], *c);
        }
        assert_eq!(SEG_CLASSES_V2[SEG_WALL], "wall");
        assert_eq!(SEG_CLASSES_V2[SEG_CHAIR], "chair");
        assert_eq!(v1_class(SEG_WALL as u8) as usize, SEG_BACKGROUND);
        assert_eq!(v1_class(SEG_CHAIR as u8) as usize, SEG_FURNITURE);
        assert_eq!(v1_class(SEG_PERSON as u8) as usize, SEG_PERSON);
        assert_eq!(seg_classes(8).map(|c| c.len()), Some(8));
        assert!(seg_classes(7).is_none());
    }

    #[test]
    fn input_is_the_padded_camera_image() {
        assert_eq!(INPUT_H, 192);
        assert_eq!(CAMERA_W * 9, CAMERA_H * 16);
    }

    #[test]
    fn grid_divides_the_input() {
        assert_eq!(GRID_W * STRIDE, INPUT_W);
        assert_eq!(GRID_H * STRIDE, INPUT_H);
        assert_eq!(DEPTH_GRID_W * DEPTH_STRIDE, INPUT_W);
        assert_eq!(DEPTH_GRID_H * DEPTH_STRIDE, INPUT_H);
        assert_eq!(STRIDE % DEPTH_STRIDE, 0);
    }
}
