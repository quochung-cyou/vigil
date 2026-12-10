//! The place-bounds table's frames, one by one (scoring only;
//! `vigil_robot_stream --place-frames`): every perception frame with a walker
//! estimate and the true aid at rest, as `vigil_robot_stream --place-bounds`
//! counts it (robot_stream::walker_at_rest), with what explains its error:
//! where the aid truly stands (at one of the aid places, or away from them),
//! the aid place its raw estimate lies at (the room node's choice,
//! vigil-perception `RoomContext::aid_place_at`), the walker region's size
//! and box in the image, the robot and the resident beside it. Grouped by
//! (estimate's place, truth's place), each group's errors against a table's
//! row (`PlaceBounds`): the corrected error's p99 and its coverage, so a
//! row's held-out shortfall can be traced to the frames that make it.

use crate::place_bounds::PlaceBounds;
use crate::robot_stream::{quantile, walker_at_rest_indexed};
use vigil_contract::{PerceptionRecording, Recording};
use vigil_core::state::{PersonState, Role};

/// A true aid this close to an aid place stands at it, m [D: the recorder
/// sets the aid down at the place itself; 5 cm leaves room for a walker
/// nudged by the robot's bumper or a hand].
pub const AT_PLACE_M: f32 = 0.05;

/// One at-rest frame as the table sees it (scoring only).
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceFrame {
    pub t: f32,
    /// The true aid's centre and heading.
    pub aid: [f32; 2],
    pub aid_yaw: f32,
    /// The raw (uncorrected) estimate, as the perception file reports it
    /// when no table is provisioned (`vigil_reperceive --walker-estimator centroid`).
    pub raw: [f32; 2],
    /// The bound the perception file states with it (None without a table).
    pub stated_bound: Option<f32>,
    /// The aid place the raw estimate lies at (index into the places; their
    /// count: elsewhere), as the room node picks it.
    pub est_place: usize,
    /// The aid place the true aid stands at (within `AT_PLACE_M`; their count: away).
    pub true_place: usize,
    /// The walker region's area and box in the image, px.
    pub area_px: u32,
    pub bbox_px: [f32; 4],
    /// The robot's true position and its distance from the aid, m.
    pub robot: [f32; 2],
    pub robot_m: f32,
    /// The resident's true state and position (None: no resident in the frame).
    pub resident: Option<(PersonState, [f32; 2])>,
    pub up_beside: bool,
    /// What the room node made of the resident.
    pub perceived_state: PersonState,
    /// The perceived people nearest the walker: the smallest gap between
    /// their boxes and the walker's in the image, px (0: touching or
    /// overlapping), and the smallest floor distance from the raw estimate to
    /// their positions, m (None: no person perceived, or none placed).
    pub person_gap_px: Option<f32>,
    pub person_m: Option<f32>,
}

/// The gap between two image boxes [x0, y0, x1, y1], px (0 when they touch
/// or overlap), as vigil-perception measures "the walker touches the person".
pub fn box_gap(a: [f32; 4], b: [f32; 4]) -> f32 {
    let dx = (b[0] - a[2]).max(a[0] - b[2]).max(0.0);
    let dy = (b[1] - a[3]).max(a[1] - b[3]).max(0.0);
    dx.hypot(dy)
}

impl PlaceFrame {
    /// The raw estimate minus the truth, m.
    pub fn error(&self) -> [f32; 2] {
        [self.raw[0] - self.aid[0], self.raw[1] - self.aid[1]]
    }
}

/// The nearest of `places` within `within` of `p` (index), else their count.
pub fn place_of(p: [f32; 2], places: &[[f32; 2]], within: f32) -> usize {
    let d = |q: &[f32; 2]| (q[0] - p[0]).hypot(q[1] - p[1]);
    (0..places.len()).filter(|&i| d(&places[i]) <= within).min_by(|&a, &b| d(&places[a]).total_cmp(&d(&places[b]))).unwrap_or(places.len())
}

/// Every at-rest frame of one recording (robot_stream::walker_at_rest's
/// frames, in its order), with the places of its estimate (`near`, the room
/// node's `AID_PLACE_NEAR_M`) and of its truth (`AT_PLACE_M`).
pub fn place_frames(rec: &Recording, perc: &PerceptionRecording, places: &[[f32; 2]], near: f32) -> Vec<PlaceFrame> {
    let (rest, _) = walker_at_rest_indexed(rec, perc);
    let mut out = Vec::with_capacity(rest.len());
    for (k, i, r) in rest {
        let (f, frame) = (&perc.frames[k], &rec.frames[i]);
        let Some(w) = f.walker.as_ref() else { continue };
        let Some(est) = w.position else { continue };
        let Some(obj) = frame.objects.iter().find(|o| o.id == "walker") else { continue };
        let resident = frame.people.iter().find(|p| p.role == Role::Resident).map(|p| (p.truth_state, p.position));
        let min = |v: Vec<f32>| v.into_iter().reduce(f32::min);
        let person_gap_px = min(f.people.iter().map(|p| box_gap(w.bbox_px, p.bbox_px)).collect());
        let person_m = min(f.people.iter().filter_map(|p| p.position).map(|p| (p[0] - est[0]).hypot(p[1] - est[1])).collect());
        out.push(PlaceFrame {
            t: f.t,
            aid: r.aid,
            aid_yaw: obj.yaw_rad,
            raw: est,
            stated_bound: w.position_error_m,
            est_place: place_of(est, places, near),
            true_place: place_of(r.aid, places, AT_PLACE_M),
            area_px: w.area_px,
            bbox_px: w.bbox_px,
            robot: frame.robot.position,
            robot_m: r.robot_m,
            resident,
            up_beside: r.resident_up_beside,
            perceived_state: f.resident_state,
            person_gap_px,
            person_m,
        });
    }
    out
}

/// One row of a table as `PlaceFrame::est_place` indexes it: the table's
/// places in order, then elsewhere. (correction, bound), m.
pub fn table_rows(t: &PlaceBounds) -> Vec<([f32; 2], f32)> {
    t.places.iter().chain(std::iter::once(&t.elsewhere)).map(|p| (p.correction_m.unwrap_or([0.0, 0.0]), p.bound_m)).collect()
}

/// A group of frames' errors against their row: frames, raw error p50 and
/// p99 and max, mean raw error vector, the corrected error's p99 and max,
/// and how many lie within the row's bound.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupStats {
    pub frames: usize,
    pub raw_p50_m: f32,
    pub raw_p99_m: f32,
    pub raw_max_m: f32,
    pub mean_error: [f32; 2],
    pub corrected_p99_m: f32,
    pub corrected_max_m: f32,
    pub within: usize,
}

/// `frames` (all of one estimate's place) against `row` (correction, bound).
pub fn group_stats(frames: &[&PlaceFrame], row: ([f32; 2], f32)) -> GroupStats {
    let raw: Vec<f32> = frames.iter().map(|f| f.error()[0].hypot(f.error()[1])).collect();
    let corrected: Vec<f32> = frames.iter().map(|f| (f.error()[0] - row.0[0]).hypot(f.error()[1] - row.0[1])).collect();
    let n = frames.len().max(1) as f32;
    let q = |v: &[f32], p| quantile(v, p).unwrap_or(f32::NAN);
    GroupStats {
        frames: frames.len(),
        raw_p50_m: q(&raw, 0.5),
        raw_p99_m: q(&raw, 0.99),
        raw_max_m: q(&raw, 1.0),
        mean_error: [frames.iter().map(|f| f.error()[0]).sum::<f32>() / n, frames.iter().map(|f| f.error()[1]).sum::<f32>() / n],
        corrected_p99_m: q(&corrected, 0.99),
        corrected_max_m: q(&corrected, 1.0),
        within: corrected.iter().filter(|e| **e <= row.1).count(),
    }
}

impl GroupStats {
    pub fn describe(&self, bound_m: f32) -> String {
        format!(
            "{} frames: raw error p50 {:.3}, p99 {:.3}, max {:.3} m, mean ({:+.3}, {:+.3}) m; corrected p99 {:.3}, max {:.3} m; within the bound {:.3} m: {} ({:.1} %)",
            self.frames,
            self.raw_p50_m,
            self.raw_p99_m,
            self.raw_max_m,
            self.mean_error[0],
            self.mean_error[1],
            self.corrected_p99_m,
            self.corrected_max_m,
            bound_m,
            self.within,
            100.0 * self.within as f64 / self.frames.max(1) as f64
        )
    }
}

/// The frames' (estimate's place, truth's place) groups, each key once, in
/// key order, with their frames.
pub fn groups<'a>(frames: &'a [PlaceFrame]) -> Vec<((usize, usize), Vec<&'a PlaceFrame>)> {
    let mut by: std::collections::BTreeMap<(usize, usize), Vec<&PlaceFrame>> = std::collections::BTreeMap::new();
    for f in frames {
        by.entry((f.est_place, f.true_place)).or_default().push(f);
    }
    by.into_iter().collect()
}

/// One frame as a tab-separated line (`FRAME_HEADER`'s columns), after the
/// split's and the recording's names.
pub fn frame_line(split: &str, recording: &str, f: &PlaceFrame, row: ([f32; 2], f32), names: &[&str]) -> String {
    let e = f.error();
    let c = (e[0] - row.0[0]).hypot(e[1] - row.0[1]);
    let name = |k: usize| names.get(k).copied().unwrap_or("?");
    let (rs, rp) = f.resident.map_or(("none".to_string(), [f32::NAN; 2]), |(s, p)| (format!("{s:?}"), p));
    let opt = |v: Option<f32>, digits: usize| v.map_or("-".to_string(), |x| format!("{x:.digits$}"));
    format!(
        "{split}\t{recording}\t{:.1}\t{}\t{}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{}\t{}\t{:.0},{:.0},{:.0},{:.0}\t{:.2}\t{:.2}\t{:.2}\t{rs}\t{:.2}\t{:.2}\t{}\t{:?}\t{}\t{}\t{}",
        f.t,
        name(f.est_place),
        name(f.true_place),
        f.aid[0],
        f.aid[1],
        f.aid_yaw,
        f.raw[0],
        f.raw[1],
        e[0],
        e[1],
        e[0].hypot(e[1]),
        c,
        u8::from(c <= row.1),
        f.area_px,
        f.bbox_px[0],
        f.bbox_px[1],
        f.bbox_px[2],
        f.bbox_px[3],
        f.robot[0],
        f.robot[1],
        f.robot_m,
        rp[0],
        rp[1],
        u8::from(f.up_beside),
        f.perceived_state,
        opt(f.person_gap_px, 0),
        opt(f.person_m, 2),
        opt(f.stated_bound, 3),
    )
}

/// The columns of `frame_line`.
pub const FRAME_HEADER: &str = "split\trecording\tt\test_place\ttrue_place\taid_x\taid_y\taid_yaw\traw_x\traw_y\terr_x\terr_y\terr_m\tcorrected_m\twithin\tarea_px\tbbox_px\trobot_x\trobot_y\trobot_m\tresident_state\tresident_x\tresident_y\tup_beside\tperceived_state\tperson_gap_px\tperson_m\tstated_bound_m";

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(aid: [f32; 2], raw: [f32; 2], est_place: usize, true_place: usize) -> PlaceFrame {
        PlaceFrame {
            t: 1.0,
            aid,
            aid_yaw: 0.0,
            raw,
            stated_bound: None,
            est_place,
            true_place,
            area_px: 64,
            bbox_px: [0.0, 0.0, 8.0, 8.0],
            robot: [0.0, 0.0],
            robot_m: 2.0,
            resident: Some((PersonState::LyingInBed, [1.0, 2.8])),
            up_beside: false,
            perceived_state: PersonState::LyingInBed,
            person_gap_px: Some(12.0),
            person_m: None,
        }
    }

    /// Boxes apart by a gap on one axis, on both, and touching.
    #[test]
    fn the_box_gap_is_the_distance_between_boxes() {
        assert_eq!(box_gap([0.0, 0.0, 4.0, 4.0], [7.0, 0.0, 9.0, 4.0]), 3.0);
        assert_eq!(box_gap([0.0, 0.0, 4.0, 4.0], [7.0, 8.0, 9.0, 9.0]), 5.0);
        assert_eq!(box_gap([0.0, 0.0, 4.0, 4.0], [2.0, 2.0, 9.0, 9.0]), 0.0);
    }

    /// The nearest place within reach; none within it is the places' count.
    #[test]
    fn a_point_takes_the_nearest_place_within_reach() {
        let places = [[2.95, 1.15], [1.85, 1.9]];
        assert_eq!(place_of([1.9, 1.9], &places, 0.6), 1);
        assert_eq!(place_of([2.5, 1.5], &places, 0.6), 0, "0.57 m from parking, 0.73 m from the bedside");
        assert_eq!(place_of([0.5, 0.5], &places, 0.6), 2);
        assert_eq!(place_of([1.85, 1.94], &places, AT_PLACE_M), 1);
        assert_eq!(place_of([1.85, 1.96], &places, AT_PLACE_M), 2);
    }

    /// A group's raw errors, their mean, and what the row's correction
    /// leaves against its bound (the edge counts as within, as `Coverage::of`).
    #[test]
    fn a_group_is_measured_against_its_row() {
        let at = [1.85, 1.9];
        let f = [frame(at, [2.05, 1.9], 1, 1), frame(at, [2.00, 1.9], 1, 1), frame(at, [1.85, 2.5], 1, 2)];
        let refs: Vec<&PlaceFrame> = f.iter().collect();
        let s = group_stats(&refs, ([0.15, 0.0], 0.05));
        assert_eq!(s.frames, 3);
        assert!((s.raw_p50_m - 0.2).abs() < 1e-5 && (s.raw_max_m - 0.6).abs() < 1e-5, "{s:?}");
        assert!((s.mean_error[0] - 0.1167).abs() < 1e-3 && (s.mean_error[1] - 0.2).abs() < 1e-5, "{s:?}");
        // Corrected: 0.05 (within, at the edge), 0.0 (within), hypot(0.15, 0.6) (not).
        assert_eq!(s.within, 2, "{s:?}");
        assert!((s.corrected_max_m - 0.15f32.hypot(0.6)).abs() < 1e-5, "{s:?}");
    }

    /// Groups are keyed by (estimate's place, truth's place), each once, in key order.
    #[test]
    fn frames_are_grouped_by_where_the_estimate_and_the_truth_lie() {
        let f = [frame([0.0; 2], [0.0; 2], 1, 2), frame([0.0; 2], [0.0; 2], 0, 0), frame([0.0; 2], [0.0; 2], 1, 2), frame([0.0; 2], [0.0; 2], 1, 1)];
        let g = groups(&f);
        let keys: Vec<(usize, usize)> = g.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys, [(0, 0), (1, 1), (1, 2)]);
        assert_eq!(g[2].1.len(), 2);
    }

    /// A frame's line has one field per header column.
    #[test]
    fn a_frame_line_has_the_headers_columns() {
        let f = frame([1.85, 1.9], [2.0, 1.9], 1, 1);
        let line = frame_line("held-out", "r.json", &f, ([0.1, 0.0], 0.2), &["parking", "bedside", "elsewhere"]);
        assert_eq!(line.split('\t').count(), FRAME_HEADER.split('\t').count(), "{line}");
        assert!(line.starts_with("held-out\tr.json\t1.0\tbedside\tbedside\t"), "{line}");
        let cols: Vec<&str> = line.split('\t').collect();
        assert_eq!((cols[12], cols[13], cols[14]), ("0.150", "0.050", "1"));
    }
}
