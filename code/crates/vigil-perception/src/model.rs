//! The network, run with tract (pure-Rust ONNX inference: no CUDA, no C++
//! runtime, so the same code builds for QNX). FP32 and INT8 (QDQ) models
//! load the same way.

use crate::spec::{
    seg_classes, CAMERA_H, CAMERA_W, DEPTH_GRID_H, DEPTH_GRID_W, DEPTH_MAX_M, DEPTH_MIN_M, GRID_H,
    GRID_W, INPUT_H, INPUT_W, KEYPOINTS, PAD_TOP, POSTURES, SEG_CLASSES,
};
use std::path::Path;
use tract_onnx::prelude::*;

type Plan = std::sync::Arc<TypedSimplePlan>;

/// Raw outputs on the stride-4 grid, channel-major (c, y, x).
#[derive(Clone, Debug)]
pub struct Outputs {
    pub seg: Vec<f32>,
    pub posture: Vec<f32>,
    pub heat: Vec<f32>,
    /// v2 models: log range per stride-2 cell (DEPTH_GRID_H × DEPTH_GRID_W,
    /// row-major); `None` for a model without the depth head.
    pub depth: Option<Vec<f32>>,
}

impl Outputs {
    pub fn cells() -> usize {
        GRID_W * GRID_H
    }

    /// Segmentation channels (6: v1 classes, 8: v2, spec::seg_classes).
    pub fn n_seg(&self) -> usize {
        self.seg.len() / Self::cells()
    }
    pub fn at(v: &[f32], c: usize, x: usize, y: usize) -> f32 {
        v[c * GRID_W * GRID_H + y * GRID_W + x]
    }

    /// Range along the ray of stride-2 cell (x, y), m, clamped to the
    /// trained span; `None` without a depth head.
    pub fn range_m(&self, x: usize, y: usize) -> Option<f32> {
        let d = self.depth.as_ref()?;
        Some(d[y * DEPTH_GRID_W + x].exp().clamp(DEPTH_MIN_M, DEPTH_MAX_M))
    }
}

/// The network input: the camera image scaled to 0-1, black rows above and below.
pub fn input_tensor(pixels: &[u8]) -> Vec<f32> {
    let mut data = vec![0f32; INPUT_W * INPUT_H];
    for (i, &p) in pixels.iter().enumerate() {
        data[PAD_TOP * INPUT_W + i] = p as f32 / 255.0;
    }
    data
}

#[derive(Clone)]
pub struct Model {
    plan: Plan,
    /// File the model was loaded from.
    pub path: String,
}

impl Model {
    /// Load and optimise an ONNX model with the `spec` interface.
    pub fn load(path: &Path) -> Result<Self, String> {
        let plan = tract_onnx::onnx()
            .model_for_path(path)
            .map_err(|e| format!("{}: {e:#}", path.display()))?
            .with_input_fact(0, f32::fact([1, 1, INPUT_H, INPUT_W]).into())
            .map_err(|e| format!("{e:#}"))?
            .into_optimized()
            .map_err(|e| format!("optimising {}: {e:#}", path.display()))?
            .into_runnable()
            .map_err(|e| format!("{e:#}"))?;
        Ok(Model {
            plan,
            path: path.display().to_string(),
        })
    }

    /// Run on a CAMERA_W × CAMERA_H camera image of 8-bit IR values.
    pub fn run(&self, pixels: &[u8]) -> Result<Outputs, String> {
        if pixels.len() != CAMERA_W * CAMERA_H {
            return Err(format!(
                "image has {} pixels, the camera delivers {CAMERA_W}×{CAMERA_H}",
                pixels.len()
            ));
        }
        let data = input_tensor(pixels);
        let input = tract_ndarray::Array4::from_shape_vec((1, 1, INPUT_H, INPUT_W), data)
            .map_err(|e| e.to_string())?;
        let out = self
            .plan
            .run(tvec!(Tensor::from(input).into()))
            .map_err(|e| e.to_string())?;
        let take = |i: usize, cells: usize, what: &str| -> Result<Vec<f32>, String> {
            let t = out
                .get(i)
                .ok_or_else(|| format!("model has no output {i}"))?;
            let v = t.to_plain_array_view::<f32>().map_err(|e| e.to_string())?;
            let flat: Vec<f32> = v.iter().copied().collect();
            if flat.len() != cells {
                return Err(format!(
                    "output {i}: {} values, expected {what}",
                    flat.len()
                ));
            }
            Ok(flat)
        };
        let grid = |c: usize| (c * GRID_W * GRID_H, format!("{c}×{GRID_H}×{GRID_W}"));
        // v1 models segment SEG_CLASSES, v2 models SEG_CLASSES_V2.
        let seg_channels = out
            .first()
            .map(|t| t.len() / (GRID_W * GRID_H))
            .filter(|&c| seg_classes(c).is_some())
            .unwrap_or(SEG_CLASSES.len());
        let (seg_n, seg_w) = grid(seg_channels);
        let (post_n, post_w) = grid(POSTURES.len());
        let (heat_n, heat_w) = grid(KEYPOINTS.len());
        let depth = if out.len() > 3 {
            Some(take(
                3,
                DEPTH_GRID_W * DEPTH_GRID_H,
                &format!("1×{DEPTH_GRID_H}×{DEPTH_GRID_W}"),
            )?)
        } else {
            None
        };
        Ok(Outputs {
            seg: take(0, seg_n, &seg_w)?,
            posture: take(1, post_n, &post_w)?,
            heat: take(2, heat_n, &heat_w)?,
            depth,
        })
    }

    /// Whether the model has the v2 depth head.
    pub fn has_depth(&self) -> bool {
        self.plan.model().outputs.len() > 3
    }

    /// Segmentation channels of the model (6: v1 classes, 8: v2).
    pub fn seg_channels(&self) -> usize {
        self.plan
            .model()
            .output_fact(0)
            .ok()
            .and_then(|f| f.shape.as_concrete().map(|s| s[1]))
            .unwrap_or(SEG_CLASSES.len())
    }

    /// The model's segmentation class names.
    pub fn classes(&self) -> &'static [&'static str] {
        seg_classes(self.seg_channels()).unwrap_or(&SEG_CLASSES)
    }
}
