//! The room node's point cloud: what the ceiling camera measures in 3D, the
//! whole room segmented (v2 classes: floor, wall, bed, chair, furniture,
//! person, walker, robot), every camera frame.
//!
//! Back-projection, exactly (what a map alignment must invert):
//! - Depth cell (x, y) of the stride-2 output covers padded-input pixels
//!   [2x, 2x+2) × [2y, 2y+2); its centre is camera-image pixel
//!   u = 2x + 1, v = 2y + 1 − PAD_TOP (continuous pixel coordinates, the
//!   image's top-left corner at (0, 0); cells whose centre falls in the
//!   padding rows are skipped).
//! - Its ray is the installation calibration's (`calib::Calibration::ray`):
//!   equidistant fisheye, r = f·θ with f = (W/2) / (hfov/2), principal point
//!   at the image centre, axis/right/down from the mount survey; for the
//!   room node these are the sensor spec's nominal mount and axis, so any
//!   mounting error of the unit shows up as a rigid offset of the cloud.
//! - The network's output is ln(range in metres along that ray), clamped to
//!   [DEPTH_MIN_M, DEPTH_MAX_M]; the point is `position + ray × range` in
//!   the world frame (x east, y north, z up, metres), the frame of the
//!   calibration's mount position.
//! - Class: the segmentation argmax of the stride-4 cell holding the depth
//!   cell (x/2, y/2); intensity: the camera's own 8-bit IR value at pixel
//!   (floor u, floor v).
//! Nothing here sees the simulator: the input is the IR image and the
//! network's outputs.
//!
//! Records follow `vigil_contract::pointcloud` (`vigil-pointcloud/1`), with
//! the model's segmentation classes (spec::seg_classes) as class names.

use crate::calib::Calibration;
use crate::model::Outputs;
use crate::spec::{
    seg_classes, CAMERA_H, CAMERA_W, DEPTH_GRID_H, DEPTH_GRID_W, DEPTH_STRIDE, GRID_W, PAD_TOP,
    SEG_CLASSES, STRIDE,
};

/// One measured point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudPoint {
    /// World frame, m.
    pub p: [f32; 3],
    /// Index into the model's classes (spec::seg_classes).
    pub class: u8,
    /// The camera's IR value at the point's pixel.
    pub intensity: u8,
}

/// What the cloud's class bytes mean for a model with `channels`
/// segmentation channels (for the manifest).
pub fn class_names(channels: usize) -> Vec<String> {
    seg_classes(channels)
        .unwrap_or(&SEG_CLASSES)
        .iter()
        .map(|s| s.to_string())
        .collect()
}
pub const INTENSITY: &str = "the ceiling camera's 8-bit IR value (850 nm) at the point's pixel";

/// Camera-image pixel at the centre of stride-2 depth cell (x, y), or
/// `None` for cells in the padding rows.
pub fn cell_pixel(x: usize, y: usize) -> Option<(f64, f64)> {
    let u = (x * DEPTH_STRIDE) as f64 + DEPTH_STRIDE as f64 / 2.0;
    let v = (y * DEPTH_STRIDE) as f64 + DEPTH_STRIDE as f64 / 2.0 - PAD_TOP as f64;
    (v >= 0.0 && v < CAMERA_H as f64).then_some((u, v))
}

/// Every cell of the frame back-projected, in row order; `keep(class)`
/// chooses the classes kept. Empty for a model without the depth head.
/// `pixels` is the camera image the outputs were computed from.
pub fn back_project(
    out: &Outputs,
    calib: &Calibration,
    pixels: &[u8],
    keep: impl Fn(u8) -> bool,
) -> Vec<CloudPoint> {
    if out.depth.is_none() || pixels.len() != CAMERA_W * CAMERA_H {
        return Vec::new();
    }
    let seg = crate::decode::labels(out);
    let k = STRIDE / DEPTH_STRIDE;
    let sx = calib.width as f64 / CAMERA_W as f64;
    let sy = calib.height as f64 / CAMERA_H as f64;
    let mut pts = Vec::new();
    for y in 0..DEPTH_GRID_H {
        for x in 0..DEPTH_GRID_W {
            let Some((u, v)) = cell_pixel(x, y) else {
                continue;
            };
            let class = seg[(y / k) * GRID_W + x / k];
            if !keep(class) {
                continue;
            }
            let Some(range) = out.range_m(x, y) else {
                continue;
            };
            let ray = calib.ray(u * sx, v * sy);
            let r = range as f64;
            let p = [
                (calib.position[0] + ray[0] * r) as f32,
                (calib.position[1] + ray[1] * r) as f32,
                (calib.position[2] + ray[2] * r) as f32,
            ];
            let intensity = pixels[(v as usize).min(CAMERA_H - 1) * CAMERA_W + (u as usize).min(CAMERA_W - 1)];
            pts.push(CloudPoint {
                p,
                class,
                intensity,
            });
        }
    }
    pts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{DEPTH_GRID_W, POSTURES, KEYPOINTS, SEG_BACKGROUND, SEG_PERSON};

    fn outputs(range_m: f32) -> Outputs {
        let n = Outputs::cells();
        let mut seg = vec![0.0; SEG_CLASSES.len() * n];
        for i in 0..n {
            seg[SEG_BACKGROUND * n + i] = 5.0;
        }
        // A person in stride-4 cell (20, 12).
        seg[SEG_PERSON * n + 12 * GRID_W + 20] = 9.0;
        Outputs {
            seg,
            posture: vec![0.0; POSTURES.len() * n],
            heat: vec![-8.0; KEYPOINTS.len() * n],
            depth: Some(vec![range_m.ln(); DEPTH_GRID_W * DEPTH_GRID_H]),
        }
    }

    #[test]
    fn points_lie_on_their_rays_at_the_predicted_range() {
        let cal = Calibration::from_hfov(320, 180, 102.0, [0.2, 0.3, 2.4], [0.55, 0.45, -0.7]);
        let px = vec![100u8; CAMERA_W * CAMERA_H];
        let pts = back_project(&outputs(2.5), &cal, &px, |_| true);
        // Every cell inside the camera image (the padding rows dropped).
        assert_eq!(pts.len(), DEPTH_GRID_W * CAMERA_H / DEPTH_STRIDE);
        for q in &pts {
            let d = [
                q.p[0] as f64 - cal.position[0],
                q.p[1] as f64 - cal.position[1],
                q.p[2] as f64 - cal.position[2],
            ];
            let r = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            assert!((r - 2.5).abs() < 1e-4, "range {r}");
            assert_eq!(q.intensity, 100);
        }
        // The point of a cell projects back to that cell's pixel.
        let (u, v) = cell_pixel(40, 30).unwrap();
        let q = pts
            .iter()
            .find(|q| {
                let (pu, pv) = cal
                    .project([q.p[0] as f64, q.p[1] as f64, q.p[2] as f64])
                    .unwrap();
                (pu - u).abs() < 1e-3 && (pv - v).abs() < 1e-3
            });
        assert!(q.is_some());
    }

    #[test]
    fn classes_come_from_the_segmentation_and_can_be_filtered() {
        let cal = Calibration::from_hfov(320, 180, 102.0, [0.2, 0.3, 2.4], [0.55, 0.45, -0.7]);
        let px = vec![0u8; CAMERA_W * CAMERA_H];
        let people = back_project(&outputs(2.0), &cal, &px, |c| c as usize == SEG_PERSON);
        // One stride-4 cell holds 2 × 2 stride-2 cells.
        assert_eq!(people.len(), 4);
        assert!(people.iter().all(|q| q.class as usize == SEG_PERSON));
    }

    #[test]
    fn no_depth_head_no_points() {
        let cal = Calibration::from_hfov(320, 180, 102.0, [0.2, 0.3, 2.4], [0.55, 0.45, -0.7]);
        let mut o = outputs(2.0);
        o.depth = None;
        assert!(back_project(&o, &cal, &vec![0u8; CAMERA_W * CAMERA_H], |_| true).is_empty());
    }
}
