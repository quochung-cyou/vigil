//! Frame-level scores of a model on a labelled split, computed with the
//! product's own inference and decoding (vigil-perception), not the trainer's:
//! segmentation IoU per class at camera resolution, keypoint PCK, posture
//! accuracy and confusion per labelled person, and per-frame latency.

use std::time::Instant;
use vigil_contract::PerceivedPosture;
use vigil_perception::decode::{decode, labels as cell_labels};
use vigil_perception::model::Model;
use vigil_perception::spec::{
    seg_classes, v1_class, CAMERA_H, CAMERA_W, DEPTH_GRID_H, DEPTH_GRID_W, DEPTH_STRIDE, GRID_W,
    PAD_TOP, SEG_CLASSES, SEG_PERSON, STRIDE,
};

/// A labelled person is scored if at least this many joints are visible.
pub const MIN_VISIBLE_JOINTS: usize = 4;

/// A perceived figure farther than this from a true person, on the floor,
/// is someone else, m [D]: the night-fall regression's (tests/night_fall.rs)
/// and the door-leaf check's matching distance (`door_leaf`). No product
/// constant matches people to the truth.
pub const SAME_PERSON_M: f32 = 1.0;

pub struct FramePerson {
    pub posture: PerceivedPosture,
    /// [u, v, visibility] per joint, camera pixels.
    pub joints: [[f32; 3]; 14],
}

pub struct LabelledFrame<'a> {
    pub pixels: &'a [u8],
    pub seg: &'a [u8],
    /// Classes of `seg`: 6 (v1) or 8 (v2, spec::SEG_CLASSES_V2).
    pub seg_classes: usize,
    pub people: Vec<FramePerson>,
    /// Exact range per camera pixel, mm (0: no surface); v2 datasets only.
    pub depth_mm: Option<&'a [u16]>,
}

/// Most segmentation classes scored (v2).
pub const MAX_CLASSES: usize = 8;

/// Sums for depth scores: cells, Σ|d − d*|/d*, Σ(d − d*)², cells within 1.25.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct DepthSums {
    pub cells: u64,
    pub rel: f64,
    pub sq: f64,
    pub within: u64,
}

impl DepthSums {
    pub fn add(&mut self, pred: f32, truth: f32) {
        let (p, t) = (pred as f64, truth as f64);
        self.cells += 1;
        self.rel += (p - t).abs() / t;
        self.sq += (p - t) * (p - t);
        self.within += ((p / t).max(t / p) < 1.25) as u64;
    }
    pub fn merge(&mut self, o: &DepthSums) {
        self.cells += o.cells;
        self.rel += o.rel;
        self.sq += o.sq;
        self.within += o.within;
    }
    pub fn abs_rel(&self) -> f32 {
        (self.rel / self.cells.max(1) as f64) as f32
    }
    pub fn rmse_m(&self) -> f32 {
        (self.sq / self.cells.max(1) as f64).sqrt() as f32
    }
    pub fn delta1(&self) -> f32 {
        self.within as f32 / self.cells.max(1) as f32
    }
}

/// Frame-level scores. Segmentation is scored in v2's eight classes when
/// both the model and the labels have them, otherwise in v1's six (v2
/// classes folded with spec::v1_class), so v1 and v2 models compare on one
/// test split.
#[derive(Default, Clone)]
pub struct Scores {
    /// Classes scored (6 or 8; 0 until the first frame).
    pub classes: usize,
    pub inter: [u64; MAX_CLASSES],
    pub union: [u64; MAX_CLASSES],
    pub pck_005: (u64, u64),
    pub pck_010: (u64, u64),
    /// [true][predicted], plus a final "missed" column.
    pub confusion: [[u32; 9]; 8],
    pub latency_ms: Vec<f32>,
    /// Depth over all valid cells, over person cells, and per true class
    /// (in the scored classes; v2 models on v2 data).
    pub depth: DepthSums,
    pub depth_person: DepthSums,
    pub depth_class: [DepthSums; MAX_CLASSES],
}

/// The depth target of stride-2 cell (x, y) of the padded input, and
/// whether the cell is a person, from per-pixel labels: the median of the
/// cell's pixels that see a surface (fewer than two: no target), and the
/// cell's majority class (ties to the lower class index), exactly as
/// perception/dataset.py builds them for training.
pub fn depth_cell_target(depth_mm: &[u16], seg: &[u8], x: usize, y: usize) -> (Option<f32>, u8) {
    let mut vals = [0u16; DEPTH_STRIDE * DEPTH_STRIDE];
    let mut n = 0;
    let mut counts = [0u32; MAX_CLASSES];
    for dy in 0..DEPTH_STRIDE {
        let py = (y * DEPTH_STRIDE + dy) as isize - PAD_TOP as isize;
        for dx in 0..DEPTH_STRIDE {
            let px = x * DEPTH_STRIDE + dx;
            if py < 0 || py >= CAMERA_H as isize {
                counts[0] += 1; // padding is background
                continue;
            }
            let k = py as usize * CAMERA_W + px;
            counts[(seg[k] as usize).min(MAX_CLASSES - 1)] += 1;
            if depth_mm[k] > 0 {
                vals[n] = depth_mm[k];
                n += 1;
            }
        }
    }
    let class = (0..MAX_CLASSES)
        .max_by(|&a, &b| counts[a].cmp(&counts[b]).then(b.cmp(&a)))
        .unwrap_or(0) as u8;
    if n < 2 {
        return (None, class);
    }
    let v = &mut vals[..n];
    v.sort_unstable();
    let median = if n % 2 == 1 {
        v[n / 2] as f32
    } else {
        (v[n / 2 - 1] as f32 + v[n / 2] as f32) / 2.0
    };
    (Some(median / 1000.0), class)
}

impl Scores {
    /// Add another worker's counts (latencies are measured separately).
    pub fn merge(&mut self, o: &Scores) {
        self.classes = self.classes.max(o.classes);
        self.depth.merge(&o.depth);
        self.depth_person.merge(&o.depth_person);
        for c in 0..MAX_CLASSES {
            self.inter[c] += o.inter[c];
            self.union[c] += o.union[c];
            self.depth_class[c].merge(&o.depth_class[c]);
        }
        self.pck_005 = (self.pck_005.0 + o.pck_005.0, self.pck_005.1 + o.pck_005.1);
        self.pck_010 = (self.pck_010.0 + o.pck_010.0, self.pck_010.1 + o.pck_010.1);
        for (a, b) in self.confusion.iter_mut().zip(&o.confusion) {
            for (x, y) in a.iter_mut().zip(b) {
                *x += y;
            }
        }
    }

    /// Names of the scored classes.
    pub fn class_names(&self) -> &'static [&'static str] {
        seg_classes(self.classes).unwrap_or(&SEG_CLASSES)
    }

    pub fn iou(&self) -> Vec<(String, f32)> {
        self.class_names()
            .iter()
            .enumerate()
            .map(|(c, n)| {
                (
                    n.to_string(),
                    self.inter[c] as f32 / self.union[c].max(1) as f32,
                )
            })
            .collect()
    }
    pub fn mean_iou(&self) -> f32 {
        let v = self.iou();
        v.iter().map(|x| x.1).sum::<f32>() / v.len() as f32
    }
    pub fn posture_accuracy(&self) -> f32 {
        let ok: u32 = (0..8).map(|i| self.confusion[i][i]).sum();
        let all: u32 = self.confusion.iter().flatten().sum();
        ok as f32 / all.max(1) as f32
    }
    pub fn latency_percentile(&self, q: f32) -> f32 {
        let mut v = self.latency_ms.clone();
        v.sort_by(|a, b| a.total_cmp(b));
        if v.is_empty() {
            return f32::NAN;
        }
        v[((q * v.len() as f32).ceil() as usize).clamp(1, v.len()) - 1]
    }
}

fn joint_box(j: &[[f32; 3]; 14]) -> Option<[f32; 4]> {
    let pts: Vec<&[f32; 3]> = j.iter().filter(|p| p[2] >= 1.0).collect();
    if pts.is_empty() {
        return None;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in pts {
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
    }
    Some([x0, y0, x1, y1])
}

/// Score one frame: run the model, decode, match labelled people to detections.
pub fn score_frame(model: &Model, f: &LabelledFrame, s: &mut Scores) -> Result<(), String> {
    let t0 = Instant::now();
    let out = model.run(f.pixels)?;
    let dec = decode(&out);
    s.latency_ms.push(t0.elapsed().as_secs_f32() * 1000.0);
    // Scored classes: v2's when model and labels both have them, else v1's.
    let v2 = out.n_seg() == 8 && f.seg_classes == 8;
    s.classes = if v2 { 8 } else { 6 };
    let fold = |c: u8| if v2 { c } else { v1_class(c) };
    if let (Some(_), Some(depth_mm)) = (&out.depth, f.depth_mm) {
        for y in 0..DEPTH_GRID_H {
            for x in 0..DEPTH_GRID_W {
                let (Some(truth), class) = depth_cell_target(depth_mm, f.seg, x, y) else {
                    continue;
                };
                let Some(pred) = out.range_m(x, y) else {
                    continue;
                };
                s.depth.add(pred, truth);
                s.depth_class[fold(class) as usize].add(pred, truth);
                if class as usize == SEG_PERSON {
                    s.depth_person.add(pred, truth);
                }
            }
        }
    }
    // Segmentation at camera resolution: each pixel takes its cell's class.
    let cells = cell_labels(&out);
    for y in 0..CAMERA_H {
        let gy = (y + PAD_TOP) / STRIDE;
        for x in 0..CAMERA_W {
            let pred = fold(cells[gy * GRID_W + x / STRIDE]) as usize;
            let truth = fold(f.seg[y * CAMERA_W + x]) as usize;
            if pred == truth {
                s.inter[pred] += 1;
                s.union[pred] += 1;
            } else {
                s.union[pred] += 1;
                s.union[truth] += 1;
            }
        }
    }
    // People: greedy match by the detection centroid lying in the labelled
    // person's joint box (grown by 8 px), nearest box centre first.
    let mut used = vec![false; dec.people.len()];
    for p in &f.people {
        let visible = p.joints.iter().filter(|j| j[2] >= 2.0).count();
        if visible < MIN_VISIBLE_JOINTS {
            continue;
        }
        let Some(b) = joint_box(&p.joints) else {
            continue;
        };
        let centre = [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
        let best = dec
            .people
            .iter()
            .enumerate()
            .filter(|(i, d)| {
                let c = d.region.centroid_px;
                !used[*i]
                    && c[0] >= b[0] - 8.0
                    && c[0] <= b[2] + 8.0
                    && c[1] >= b[1] - 8.0
                    && c[1] <= b[3] + 8.0
            })
            .min_by(|a, b2| {
                let da = (a.1.region.centroid_px[0] - centre[0])
                    .hypot(a.1.region.centroid_px[1] - centre[1]);
                let db = (b2.1.region.centroid_px[0] - centre[0])
                    .hypot(b2.1.region.centroid_px[1] - centre[1]);
                da.total_cmp(&db)
            })
            .map(|(i, _)| i);
        let row = p.posture.index();
        let Some(i) = best else {
            s.confusion[row][8] += 1;
            continue;
        };
        used[i] = true;
        let d = &dec.people[i];
        s.confusion[row][d.posture.index()] += 1;
        let diag = (b[2] - b[0]).hypot(b[3] - b[1]).max(16.0);
        for (j, gt) in p.joints.iter().enumerate() {
            if gt[2] < 1.0 {
                continue;
            }
            let k = d.keypoints[j];
            let e = (k[0] - gt[0]).hypot(k[1] - gt[1]);
            s.pck_005.1 += 1;
            s.pck_010.1 += 1;
            s.pck_005.0 += (e <= 0.05 * diag) as u64;
            s.pck_010.0 += (e <= 0.10 * diag) as u64;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_targets_are_cell_medians_like_the_trainer() {
        let n = CAMERA_W * CAMERA_H;
        let mut depth = vec![2000u16; n];
        let mut seg = vec![0u8; n];
        // Cell (10, 10): camera rows 14-15, columns 20-21.
        let px = |x: usize, y: usize| y * CAMERA_W + x;
        depth[px(20, 14)] = 1000;
        depth[px(21, 14)] = 3000;
        depth[px(20, 15)] = 0;
        depth[px(21, 15)] = 2000;
        seg[px(20, 14)] = SEG_PERSON as u8;
        seg[px(21, 14)] = SEG_PERSON as u8;
        seg[px(20, 15)] = SEG_PERSON as u8;
        let (t, c) = depth_cell_target(&depth, &seg, 10, 10);
        assert_eq!(t, Some(2.0));
        assert_eq!(c as usize, SEG_PERSON);
        // Two classes tie: the lower index wins.
        seg[px(20, 15)] = 0;
        assert_eq!(depth_cell_target(&depth, &seg, 10, 10).1, 0);
        // Padding rows have no target.
        assert_eq!(depth_cell_target(&depth, &seg, 10, 0).0, None);
    }

    #[test]
    fn depth_sums_give_the_standard_metrics() {
        let mut d = DepthSums::default();
        d.add(2.0, 2.0);
        d.add(3.0, 2.0);
        assert_eq!(d.cells, 2);
        assert!((d.abs_rel() - 0.25).abs() < 1e-6);
        assert!((d.rmse_m() - (0.5f32).sqrt()).abs() < 1e-6);
        assert!((d.delta1() - 0.5).abs() < 1e-6);
    }
}
