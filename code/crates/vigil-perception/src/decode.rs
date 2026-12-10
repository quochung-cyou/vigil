//! From the network's grids to detections: per-cell segmentation argmax,
//! connected person regions (split where two heads are far apart, e.g. a
//! carer kneeling beside a resident), a probability-weighted posture vote
//! per person, and keypoints as heatmap peaks inside each person's box.

use crate::model::Outputs;
use crate::spec::{
    GRID_H, GRID_W, KEYPOINTS, PAD_TOP, POSTURES, SEG_PERSON, SEG_ROBOT, SEG_WALKER,
    STRIDE,
};
use vigil_contract::PerceivedPosture;

/// Smallest person region kept, cells (one cell = 4 × 4 input pixels) [D].
pub const MIN_PERSON_CELLS: usize = 6;
/// Smallest walker / robot region kept, cells [D].
pub const MIN_OBJECT_CELLS: usize = 4;
/// Head peaks this far apart (cells, 4 px each) inside one region mean two
/// people [D]: one head gives a single peak (heatmap sigma 1.5 cells).
pub const SPLIT_HEAD_CELLS: f32 = 4.0;
/// A posture family holding at least this share of a region (and
/// MIN_PERSON_CELLS cells) is a separate person: one body cannot be on the
/// floor and upright at once, e.g. a carer standing over a fallen resident [D].
pub const SPLIT_FAMILY_SHARE: f32 = 0.2;
/// A head peak counts for splitting above this probability [D].
pub const SPLIT_HEAD_PROB: f32 = 0.4;

/// Decoding choices (defaults: the constants above, chosen on the validation episodes).
#[derive(Clone, Copy, PartialEq)]
pub struct DecodeConfig {
    /// Head peaks at least this far apart split a region, cells.
    pub split_head_cells: f32,
    /// Posture-family share that splits a region; above 1 never splits.
    pub split_family_share: f32,
    /// Exclusive keypoint peaks (N-49, candidate K; off: each person takes
    /// each keypoint's peak in their own window, shared or not). Two people
    /// close together search overlapping windows, so both can take the same
    /// peak, and are then placed at one floor point. With this on, a peak two
    /// people took goes to the one whose region holds it (else whose region
    /// centroid is nearer), and the other searches again without that peak's
    /// cell and its neighbours. A person whose window shares no peak with
    /// anyone's is decoded as before.
    pub exclusive_keypoints: bool,
}

impl Default for DecodeConfig {
    fn default() -> Self {
        DecodeConfig {
            split_head_cells: SPLIT_HEAD_CELLS,
            split_family_share: SPLIT_FAMILY_SHARE,
            exclusive_keypoints: false,
        }
    }
}

/// The derived form, but `exclusive_keypoints` only when it is on. Off, the
/// decoder is the one before it, and a configuration reads as it did then:
/// the published scores' frozen configuration
/// (docs/results/perception_v2.md) stays `PerceptionConfig::default()`'s
/// Debug form (vigil-perception-lab scores_note.rs).
impl std::fmt::Debug for DecodeConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let DecodeConfig { split_head_cells, split_family_share, exclusive_keypoints } = self;
        let mut d = f.debug_struct("DecodeConfig");
        d.field("split_head_cells", split_head_cells).field("split_family_share", split_family_share);
        if *exclusive_keypoints {
            d.field("exclusive_keypoints", exclusive_keypoints);
        }
        d.finish()
    }
}

/// Keypoint search margin around a person's box, cells.
const KP_MARGIN: usize = 2;

/// One connected region on the grid.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Region {
    /// Cell indices (y·GRID_W + x).
    pub cells: Vec<usize>,
    /// [x0, y0, x1, y1] in camera-image pixels (the padding removed).
    pub bbox_px: [f32; 4],
    /// Centroid, camera-image pixels.
    pub centroid_px: [f32; 2],
}

impl Region {
    pub(crate) fn new(cells: Vec<usize>) -> Self {
        let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
        let (mut sx, mut sy) = (0.0f32, 0.0f32);
        for &c in &cells {
            let (x, y) = (c % GRID_W, c / GRID_W);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
            sx += x as f32 + 0.5;
            sy += y as f32 + 0.5;
        }
        let n = cells.len().max(1) as f32;
        let (s, pad) = (STRIDE as f32, PAD_TOP as f32);
        Region {
            bbox_px: [
                x0 as f32 * s,
                y0 as f32 * s - pad,
                (x1 + 1) as f32 * s,
                (y1 + 1) as f32 * s - pad,
            ],
            centroid_px: [sx / n * s, sy / n * s - pad],
            cells,
        }
    }
    pub fn area_px(&self) -> u32 {
        (self.cells.len() * STRIDE * STRIDE) as u32
    }
}

/// A person found in one frame, before tracking.
#[derive(Clone, Debug, PartialEq)]
pub struct PersonDetection {
    pub region: Region,
    pub posture: PerceivedPosture,
    /// Share of the probability mass of the person's cells on `posture`.
    pub posture_confidence: f32,
    /// [u, v, confidence] per keypoint, camera-image pixels.
    pub keypoints: Vec<[f32; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Decoded {
    pub people: Vec<PersonDetection>,
    /// The largest walker region.
    pub walker: Option<Region>,
    /// Every walker region, largest first (for the perceiver's walker track).
    pub walkers: Vec<Region>,
    pub robot: Option<Region>,
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// Per-cell argmax of the segmentation logits.
pub fn labels(out: &Outputs) -> Vec<u8> {
    (0..Outputs::cells())
        .map(|i| {
            let (x, y) = (i % GRID_W, i / GRID_W);
            (0..out.n_seg())
                .max_by(|&a, &b| {
                    Outputs::at(&out.seg, a, x, y).total_cmp(&Outputs::at(&out.seg, b, x, y))
                })
                .unwrap_or(0) as u8
        })
        .collect()
}

/// 4-connected regions of `class` with at least `min_cells` cells, largest first.
pub fn regions(labels: &[u8], class: usize, min_cells: usize) -> Vec<Region> {
    let mut seen = vec![false; labels.len()];
    let mut out = Vec::new();
    for start in 0..labels.len() {
        if seen[start] || labels[start] as usize != class {
            continue;
        }
        let mut stack = vec![start];
        seen[start] = true;
        let mut cells = Vec::new();
        while let Some(c) = stack.pop() {
            cells.push(c);
            let (x, y) = (c % GRID_W, c / GRID_W);
            let mut push = |n: usize| {
                if !seen[n] && labels[n] as usize == class {
                    seen[n] = true;
                    stack.push(n);
                }
            };
            if x > 0 {
                push(c - 1);
            }
            if x + 1 < GRID_W {
                push(c + 1);
            }
            if y > 0 {
                push(c - GRID_W);
            }
            if y + 1 < GRID_H {
                push(c + GRID_W);
            }
        }
        if cells.len() >= min_cells {
            out.push(Region::new(cells));
        }
    }
    out.sort_by_key(|r| std::cmp::Reverse(r.cells.len()));
    out
}

/// Local maxima of the head heatmap inside a region, strongest first.
fn head_peaks(out: &Outputs, region: &Region, cfg: &DecodeConfig) -> Vec<(f32, f32, f32)> {
    let head = 0;
    let mut peaks = Vec::new();
    for &c in &region.cells {
        let (x, y) = (c % GRID_W, c / GRID_W);
        let v = Outputs::at(&out.heat, head, x, y);
        let p = sigmoid(v);
        if p < SPLIT_HEAD_PROB {
            continue;
        }
        let mut is_max = true;
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if (dx != 0 || dy != 0)
                    && nx >= 0
                    && ny >= 0
                    && (nx as usize) < GRID_W
                    && (ny as usize) < GRID_H
                    && Outputs::at(&out.heat, head, nx as usize, ny as usize) > v
                {
                    is_max = false;
                }
            }
        }
        if is_max {
            peaks.push((x as f32 + 0.5, y as f32 + 0.5, p));
        }
    }
    peaks.sort_by(|a, b| b.2.total_cmp(&a.2));
    // Keep peaks at least SPLIT_HEAD_CELLS from every stronger kept peak.
    let mut kept: Vec<(f32, f32, f32)> = Vec::new();
    for p in peaks {
        if kept
            .iter()
            .all(|k| ((k.0 - p.0).powi(2) + (k.1 - p.1).powi(2)).sqrt() >= cfg.split_head_cells)
        {
            kept.push(p);
        }
    }
    kept
}

/// Posture families no single body can show at once.
fn family(p: PerceivedPosture) -> u8 {
    use PerceivedPosture as P;
    match p {
        P::LyingInBed | P::SittingInBed | P::SittingOnBedEdge => 0,
        P::Standing | P::Walking => 1,
        P::SittingInChair => 2,
        P::LyingOnFloor | P::SittingOnFloor => 3,
    }
}

fn cell_posture(out: &Outputs, c: usize) -> PerceivedPosture {
    let (x, y) = (c % GRID_W, c / GRID_W);
    let best = (0..POSTURES.len())
        .max_by(|&a, &b| {
            Outputs::at(&out.posture, a, x, y).total_cmp(&Outputs::at(&out.posture, b, x, y))
        })
        .unwrap_or(0);
    POSTURES[best]
}

/// Split a region whose cells vote for incompatible posture families into one
/// region per major family (cells of minor families join the nearest major
/// cell), each then split into its connected parts.
fn split_families(out: &Outputs, region: Region, cfg: &DecodeConfig) -> Vec<Region> {
    let fam: Vec<u8> = region
        .cells
        .iter()
        .map(|&c| family(cell_posture(out, c)))
        .collect();
    let mut count = [0usize; 4];
    for &f in &fam {
        count[f as usize] += 1;
    }
    let n = region.cells.len() as f32;
    let major: Vec<u8> = (0..4u8)
        .filter(|&f| {
            count[f as usize] >= MIN_PERSON_CELLS
                && count[f as usize] as f32 >= cfg.split_family_share * n
        })
        .collect();
    if major.len() < 2 {
        return vec![region];
    }
    let mut lab = vec![u8::MAX; GRID_W * GRID_H];
    let anchors: Vec<(usize, u8)> = region
        .cells
        .iter()
        .zip(&fam)
        .filter(|(_, f)| major.contains(f))
        .map(|(&c, &f)| (c, f))
        .collect();
    for (&c, &f) in region.cells.iter().zip(&fam) {
        lab[c] = if major.contains(&f) {
            f
        } else {
            let (x, y) = ((c % GRID_W) as i64, (c / GRID_W) as i64);
            anchors
                .iter()
                .min_by_key(|(a, _)| {
                    ((*a % GRID_W) as i64 - x).pow(2) + ((*a / GRID_W) as i64 - y).pow(2)
                })
                .map_or(f, |(_, af)| *af)
        };
    }
    major
        .iter()
        .flat_map(|&f| regions(&lab, f as usize, MIN_PERSON_CELLS))
        .collect()
}

/// Split a person region between distant head peaks (nearest-peak assignment).
fn split(out: &Outputs, region: Region, cfg: &DecodeConfig) -> Vec<Region> {
    let peaks = head_peaks(out, &region, cfg);
    if peaks.len() < 2 {
        return vec![region];
    }
    let mut parts: Vec<Vec<usize>> = vec![Vec::new(); peaks.len()];
    for &c in &region.cells {
        let (x, y) = ((c % GRID_W) as f32 + 0.5, (c / GRID_W) as f32 + 0.5);
        let k = (0..peaks.len())
            .min_by(|&a, &b| {
                let da = (peaks[a].0 - x).powi(2) + (peaks[a].1 - y).powi(2);
                let db = (peaks[b].0 - x).powi(2) + (peaks[b].1 - y).powi(2);
                da.total_cmp(&db)
            })
            .unwrap_or(0);
        parts[k].push(c);
    }
    parts
        .into_iter()
        .filter(|p| p.len() >= MIN_PERSON_CELLS)
        .map(Region::new)
        .collect()
}

/// The region's posture vote: the per-cell posture softmax summed over the
/// region, divided by its cells (one share per `POSTURES` entry, summing
/// to 1 for a region with cells).
pub fn posture_shares(out: &Outputs, region: &Region) -> Vec<f32> {
    let n = region.cells.len().max(1) as f32;
    posture_sums(out, region).iter().map(|s| s / n).collect()
}

/// The per-cell posture softmax summed over the region.
fn posture_sums(out: &Outputs, region: &Region) -> Vec<f32> {
    let k = POSTURES.len();
    let mut sum = vec![0f32; k];
    for &c in &region.cells {
        let (x, y) = (c % GRID_W, c / GRID_W);
        let logits: Vec<f32> = (0..k).map(|i| Outputs::at(&out.posture, i, x, y)).collect();
        let m = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let e: Vec<f32> = logits.iter().map(|l| (l - m).exp()).collect();
        let z: f32 = e.iter().sum();
        for i in 0..k {
            sum[i] += e[i] / z;
        }
    }
    sum
}

/// Posture by summing the per-cell posture softmax over the region.
fn vote(out: &Outputs, region: &Region) -> (PerceivedPosture, f32) {
    let sum = posture_sums(out, region);
    let best = (0..sum.len())
        .max_by(|&a, &b| sum[a].total_cmp(&sum[b]))
        .unwrap_or(0);
    (POSTURES[best], sum[best] / region.cells.len().max(1) as f32)
}

/// Keypoint `k` of the person of `region`: the heat peak in their window
/// (their box and `KP_MARGIN` cells), no cell within one cell of any of
/// `exclude` (the peaks others hold, `decode_with`'s exclusive peaks);
/// refined to a fraction of a cell. Returns the keypoint and its peak cell.
fn keypoint(out: &Outputs, region: &Region, k: usize, exclude: &[(usize, usize)]) -> ([f32; 3], (usize, usize)) {
    let (s, pad) = (STRIDE as f32, PAD_TOP as f32);
    let x0 = ((region.bbox_px[0] / s) as usize).saturating_sub(KP_MARGIN);
    let y0 = (((region.bbox_px[1] + pad) / s) as usize).saturating_sub(KP_MARGIN);
    let x1 = (((region.bbox_px[2] / s) as usize) + KP_MARGIN).min(GRID_W);
    let y1 = ((((region.bbox_px[3] + pad) / s) as usize) + KP_MARGIN).min(GRID_H);
    let excluded = |x: usize, y: usize| exclude.iter().any(|&(ex, ey)| x.abs_diff(ex) <= 1 && y.abs_diff(ey) <= 1);
    let (mut bx, mut by, mut bv) = (x0, y0, f32::NEG_INFINITY);
    for y in y0..y1 {
        for x in x0..x1 {
            if excluded(x, y) {
                continue;
            }
            let v = Outputs::at(&out.heat, k, x, y);
            if v > bv {
                (bx, by, bv) = (x, y, v);
            }
        }
    }
    let refine = |a: f32, c: f32, b: f32| {
        let d = a - 2.0 * c + b;
        if d.abs() < 1e-6 {
            0.0
        } else {
            (0.5 * (a - b) / d).clamp(-0.5, 0.5)
        }
    };
    let at = |x: usize, y: usize| Outputs::at(&out.heat, k, x, y);
    let ox = if bx > 0 && bx + 1 < GRID_W { refine(at(bx - 1, by), bv, at(bx + 1, by)) } else { 0.0 };
    let oy = if by > 0 && by + 1 < GRID_H { refine(at(bx, by - 1), bv, at(bx, by + 1)) } else { 0.0 };
    ([(bx as f32 + 0.5 + ox) * s, (by as f32 + 0.5 + oy) * s - pad, sigmoid(bv)], (bx, by))
}

/// Exclusive keypoint peaks (`DecodeConfig::exclusive_keypoints`): while two
/// people hold one keypoint's peak cell, it stays with the one whose region
/// holds the cell (else whose region centroid is nearer it, else the first),
/// and the other searches again without it (`keypoint`). Each round settles
/// at least one person's keypoint, so it ends.
fn exclusive_keypoints(out: &Outputs, people: &mut [PersonDetection], peaks: &[Vec<(usize, usize)>]) {
    let n = people.len();
    if n < 2 {
        return;
    }
    let (s, pad) = (STRIDE as f32, PAD_TOP as f32);
    for k in 0..KEYPOINTS.len() {
        let mut cells: Vec<(usize, usize)> = peaks.iter().map(|p| p[k]).collect();
        let mut exclude: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
        for _ in 0..n * n {
            let clash = (0..n).flat_map(|i| (i + 1..n).map(move |j| (i, j))).find(|&(i, j)| cells[i] == cells[j]);
            let Some((i, j)) = clash else { break };
            let c = cells[i];
            let holds = |d: &PersonDetection| d.region.cells.contains(&(c.1 * GRID_W + c.0));
            let near = |d: &PersonDetection| {
                let (px, py) = ((c.0 as f32 + 0.5) * s, (c.1 as f32 + 0.5) * s - pad);
                (d.region.centroid_px[0] - px).hypot(d.region.centroid_px[1] - py)
            };
            let keep_i = match (holds(&people[i]), holds(&people[j])) {
                (true, false) => true,
                (false, true) => false,
                _ => near(&people[i]) <= near(&people[j]),
            };
            let loser = if keep_i { j } else { i };
            exclude[loser].push(c);
            let (kp, cell) = keypoint(out, &people[loser].region, k, &exclude[loser]);
            people[loser].keypoints[k] = kp;
            cells[loser] = cell;
        }
    }
}

/// Decode one frame's outputs with the default choices.
pub fn decode(out: &Outputs) -> Decoded {
    decode_with(out, &DecodeConfig::default())
}

/// Decode one frame's outputs.
pub fn decode_with(out: &Outputs, cfg: &DecodeConfig) -> Decoded {
    let lab = labels(out);
    let (mut people, peaks): (Vec<PersonDetection>, Vec<Vec<(usize, usize)>>) = regions(&lab, SEG_PERSON, MIN_PERSON_CELLS)
        .into_iter()
        .flat_map(|r| split_families(out, r, cfg))
        .flat_map(|r| split(out, r, cfg))
        .map(|region| {
            let (posture, posture_confidence) = vote(out, &region);
            let (keypoints, peaks): (Vec<[f32; 3]>, Vec<(usize, usize)>) = (0..KEYPOINTS.len()).map(|k| keypoint(out, &region, k, &[])).unzip();
            (PersonDetection { region, posture, posture_confidence, keypoints }, peaks)
        })
        .unzip();
    if cfg.exclusive_keypoints {
        exclusive_keypoints(out, &mut people, &peaks);
    }
    let walkers = regions(&lab, SEG_WALKER, MIN_OBJECT_CELLS);
    Decoded {
        people,
        walker: walkers.first().cloned(),
        walkers,
        robot: regions(&lab, SEG_ROBOT, MIN_OBJECT_CELLS)
            .into_iter()
            .next(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{SEG_BACKGROUND, SEG_CLASSES};

    fn blank() -> Outputs {
        let n = Outputs::cells();
        let mut seg = vec![0.0; SEG_CLASSES.len() * n];
        for i in 0..n {
            seg[SEG_BACKGROUND * n + i] = 5.0;
        }
        Outputs {
            seg,
            posture: vec![0.0; POSTURES.len() * n],
            heat: vec![-8.0; KEYPOINTS.len() * n],
            depth: None,
        }
    }

    fn paint(o: &mut Outputs, class: usize, x0: usize, y0: usize, x1: usize, y1: usize) {
        let n = Outputs::cells();
        for y in y0..y1 {
            for x in x0..x1 {
                o.seg[class * n + y * GRID_W + x] = 10.0;
            }
        }
    }

    /// Two standing people side by side, one cell apart, and one strong
    /// left-hip peak inside the left person's region with a weaker one inside
    /// the right person's. Without exclusive peaks both windows reach the
    /// strong peak and both take it (one joint, one floor point). With them,
    /// the left person keeps it (their region holds it) and the right one
    /// takes their own. Every other keypoint is as before.
    #[test]
    fn two_people_side_by_side_do_not_share_a_keypoint_peak() {
        let mut o = blank();
        let n = Outputs::cells();
        paint(&mut o, SEG_PERSON, 20, 20, 24, 32);
        paint(&mut o, SEG_PERSON, 25, 20, 29, 32);
        let stand = PerceivedPosture::Standing.index();
        for y in 20..32 {
            for x in (20..24).chain(25..29) {
                o.posture[stand * n + y * GRID_W + x] = 5.0;
            }
        }
        let hip = 8;
        o.heat[hip * n + 26 * GRID_W + 23] = 4.0;
        o.heat[hip * n + 26 * GRID_W + 27] = 2.0;
        let off = decode(&o);
        let on = decode_with(&o, &DecodeConfig { exclusive_keypoints: true, ..DecodeConfig::default() });
        assert_eq!(off.people.len(), 2);
        let left = |d: &Decoded| d.people.iter().position(|p| p.region.bbox_px[0] < 90.0).unwrap();
        let (l, r) = (left(&off), 1 - left(&off));
        assert_eq!(off.people[l].keypoints[hip], off.people[r].keypoints[hip], "without: one peak for both");
        let (l2, r2) = (left(&on), 1 - left(&on));
        assert_eq!(on.people[l2].keypoints[hip], off.people[l].keypoints[hip], "the left person keeps the peak");
        assert_ne!(on.people[r2].keypoints[hip], on.people[l2].keypoints[hip]);
        assert!((on.people[r2].keypoints[hip][0] - (27.5 * STRIDE as f32)).abs() < STRIDE as f32, "the right person's own peak: {:?}", on.people[r2].keypoints[hip]);
        for k in (0..KEYPOINTS.len()).filter(|&k| k != hip) {
            assert_eq!(on.people[r2].keypoints[k], off.people[r].keypoints[k], "keypoint {k}");
        }
    }

    /// The decoder's Debug form names exclusive peaks only when they are on:
    /// the default reads as the derived form of the choices before them, and
    /// with them on as that form and `exclusive_keypoints: true`.
    #[test]
    fn exclusive_peaks_show_in_a_decode_configuration_only_when_on() {
        let off = DecodeConfig::default();
        let before = format!("DecodeConfig {{ split_head_cells: {:?}, split_family_share: {:?} }}", off.split_head_cells, off.split_family_share);
        assert_eq!(format!("{off:?}"), before);
        let on = DecodeConfig { exclusive_keypoints: true, ..off };
        let head = before.strip_suffix(" }").unwrap();
        assert_eq!(format!("{on:?}"), format!("{head}, exclusive_keypoints: true }}"));
    }

    /// With exclusive peaks on, a frame of one person, and of two people far
    /// apart, decodes exactly as with them off.
    #[test]
    fn exclusive_peaks_change_nothing_without_a_shared_peak() {
        let on = DecodeConfig { exclusive_keypoints: true, ..DecodeConfig::default() };
        let mut one = blank();
        let n = Outputs::cells();
        paint(&mut one, SEG_PERSON, 20, 20, 24, 32);
        for k in 0..KEYPOINTS.len() {
            one.heat[k * n + (21 + k % 10) * GRID_W + 21 + k % 3] = 3.0;
        }
        assert_eq!(decode_with(&one, &on), decode(&one));
        let mut two = one.clone();
        paint(&mut two, SEG_PERSON, 50, 20, 54, 32);
        assert_eq!(decode(&two).people.len(), 2);
        assert_eq!(decode_with(&two, &on), decode(&two));
        assert!(!DecodeConfig::default().exclusive_keypoints);
    }

    /// Exclusive peaks change keypoints and nothing else: on frames of two
    /// to four people side by side (one cell apart, so their keypoint
    /// windows overlap), with noisy heat and each person's own peaks,
    /// every person's region, posture and posture confidence, and the
    /// walker, the walkers and the robot, are the same with them on and off.
    /// The people found, and how many, do not depend on the keypoint
    /// decoding (the regions are found and split before any keypoint is
    /// searched, and `exclusive_keypoints` writes keypoints only), so a
    /// frame with no one decodes the same either way. With them on, no two
    /// people hold the same keypoint; some frames do share one with them off
    /// (the frames exercise the rule).
    #[test]
    fn exclusive_peaks_change_keypoints_only() {
        let on = DecodeConfig { exclusive_keypoints: true, ..DecodeConfig::default() };
        let n = Outputs::cells();
        let mut s: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut unit = move || {
            s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (s >> 40) as f32 / (1u64 << 24) as f32
        };
        let stand = PerceivedPosture::Standing.index();
        let mut shared_off = 0;
        for frame in 0..24 {
            let mut o = blank();
            for v in o.heat.iter_mut() {
                *v = -8.0 + 4.0 * unit();
            }
            let people = 2 + frame % 3;
            for p in 0..people {
                let (x0, y0) = (10 + 5 * p, 16 + frame % 4);
                paint(&mut o, SEG_PERSON, x0, y0, x0 + 4, y0 + 14);
                for y in y0..y0 + 14 {
                    for x in x0..x0 + 4 {
                        o.posture[stand * n + y * GRID_W + x] = 5.0;
                    }
                }
                for k in 0..KEYPOINTS.len() {
                    let (px, py) = (x0 + (unit() * 4.0) as usize, y0 + (unit() * 14.0) as usize);
                    let peak = 1.0 + 4.0 * unit();
                    for (dx, dy, f) in [(0i32, 0i32, 1.0f32), (-1, 0, 0.5), (1, 0, 0.5), (0, -1, 0.5), (0, 1, 0.5)] {
                        let (x, y) = ((px as i32 + dx) as usize, (py as i32 + dy) as usize);
                        let c = &mut o.heat[k * n + y * GRID_W + x];
                        *c = c.max(peak * f);
                    }
                }
            }
            if frame % 2 == 0 {
                paint(&mut o, SEG_WALKER, 40, 30, 46, 36);
            }
            let (a, b) = (decode(&o), decode_with(&o, &on));
            assert_eq!(a.people.len(), people, "frame {frame}");
            assert_eq!(b.people.len(), a.people.len(), "frame {frame}: the people found");
            for (p, q) in a.people.iter().zip(&b.people) {
                assert_eq!((&p.region, p.posture, p.posture_confidence), (&q.region, q.posture, q.posture_confidence), "frame {frame}");
            }
            assert_eq!((&a.walker, &a.walkers, &a.robot), (&b.walker, &b.walkers, &b.robot), "frame {frame}");
            let shares = |d: &Decoded| (0..KEYPOINTS.len()).any(|k| (0..d.people.len()).any(|i| (i + 1..d.people.len()).any(|j| d.people[i].keypoints[k][..2] == d.people[j].keypoints[k][..2])));
            shared_off += usize::from(shares(&a));
            assert!(!shares(&b), "frame {frame}: two people hold one keypoint with exclusive peaks");
        }
        assert!(shared_off > 0, "no frame shares a keypoint with exclusive peaks off");
    }

    #[test]
    fn finds_a_person_with_its_posture_and_keypoints() {
        let mut o = blank();
        let n = Outputs::cells();
        paint(&mut o, SEG_PERSON, 10, 10, 14, 20);
        let floor = PerceivedPosture::LyingOnFloor.index();
        for y in 10..20 {
            for x in 10..14 {
                o.posture[floor * n + y * GRID_W + x] = 4.0;
            }
        }
        o.heat[11 * GRID_W + 12] = 3.0; // head (channel 0)
        let d = decode(&o);
        assert_eq!(d.people.len(), 1);
        let p = &d.people[0];
        assert_eq!(p.posture, PerceivedPosture::LyingOnFloor);
        assert!(p.posture_confidence > 0.8);
        assert_eq!(p.region.bbox_px, [40.0, 34.0, 56.0, 74.0]);
        let head = p.keypoints[0];
        assert!(
            (head[0] - 50.0).abs() < 2.1 && (head[1] - 40.0).abs() < 2.1 && head[2] > 0.9,
            "{head:?}"
        );
        assert!(d.walker.is_none() && d.robot.is_none());
    }

    #[test]
    fn splits_two_people_touching_and_drops_specks() {
        let mut o = blank();
        let n = Outputs::cells();
        paint(&mut o, SEG_PERSON, 10, 10, 30, 14);
        paint(&mut o, SEG_PERSON, 60, 40, 62, 42); // 4 cells: below the minimum
        o.heat[11 * GRID_W + 11] = 3.0;
        o.heat[11 * GRID_W + 28] = 3.0;
        let _ = n;
        let d = decode(&o);
        assert_eq!(
            d.people.len(),
            2,
            "{:?}",
            d.people
                .iter()
                .map(|p| p.region.bbox_px)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_carer_standing_over_a_fallen_resident_is_two_people() {
        let mut o = blank();
        let n = Outputs::cells();
        // One connected region: floor-posture cells on the left, upright on the right.
        paint(&mut o, SEG_PERSON, 20, 20, 32, 26);
        let (floor, stand) = (
            PerceivedPosture::LyingOnFloor.index(),
            PerceivedPosture::Standing.index(),
        );
        for y in 20..26 {
            for x in 20..32 {
                let p = if x < 26 { floor } else { stand };
                o.posture[p * n + y * GRID_W + x] = 5.0;
            }
        }
        let d = decode(&o);
        let mut postures: Vec<_> = d.people.iter().map(|p| p.posture).collect();
        postures.sort_by_key(|p| p.index());
        assert_eq!(
            postures,
            vec![PerceivedPosture::Standing, PerceivedPosture::LyingOnFloor]
        );
    }

    #[test]
    fn keeps_the_largest_walker_region() {
        let mut o = blank();
        paint(&mut o, SEG_WALKER, 1, 1, 3, 3);
        paint(&mut o, SEG_WALKER, 40, 30, 44, 34);
        paint(&mut o, SEG_ROBOT, 50, 20, 53, 23);
        let d = decode(&o);
        assert_eq!(d.walker.unwrap().cells.len(), 16);
        assert_eq!(d.robot.unwrap().cells.len(), 9);
    }
}
