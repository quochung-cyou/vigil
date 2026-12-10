//! The installation's calibration of the room node's walker estimate at the
//! room's known aid places (perception/walker_place_bounds.json): per place,
//! the steady error of its low-confidence (centroid) estimate there, which
//! the room node takes off an estimate whose raw position lies at that
//! place, and the bound it states with the corrected estimate; elsewhere, a
//! bound only (vigil-perception `RoomContext::aid_place_at`).
//!
//! A commissioning calibration: a real installation measures it per place
//! with the walker placed there, and again whenever the camera moves. Here
//! it is measured on simulated nights with one perception model and one
//! layout (`vigil_robot_stream --place-bounds`): the correction is the mean
//! error on the fit nights, the bound the corrected error's p99 there. So a
//! bound covers 99 % on the fit nights only. Each row records what it covers
//! on two other splits, never used to set it:
//! - held-out nights, which share no frame with the fit nights
//!   (vigil-contract `split`);
//! - same-scene nights, the fit nights' scenes with fresh sensor noise.
//!
//! The table holds only for the model and the aid places it was measured
//! with (`check`). Until it is measured again after an aid place moves, a
//! commissioning run (`commissioning`, `vigil_wing_record --commissioning`)
//! runs on what of it still holds: the rows at the layout's aid places, and
//! at every other aid place the elsewhere bound with no correction, as an
//! installation does before the place is measured. It records the nights
//! that measure the table again and is never published
//! (vigil-contract `commissioning_refusal`).
//!
//! A table may also hold rows for one room only (`PlaceBounds::rooms`, D-30's
//! rule 3, candidate N: the walker's night spot, `vigil_robot_stream
//! --night-spot-rows`). The deployed table has none, and a table without them
//! gives every room the same rows as before. A room's own rows come after the
//! shared ones (`for_room`) and are held to that room (`hold_rooms`).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use vigil_contract::{UncalibratedAidPlace, UncalibratedReason};

/// Two places closer than this are the same place, m (`check`, `commissioning`).
const SAME_PLACE_M: f32 = 1e-3;

fn same_place(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) <= SAME_PLACE_M
}

/// One place's measured bound, and how it was measured.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceBound {
    pub name: String,
    /// The place on the apartment's floor plan (None: elsewhere), m.
    pub at: Option<[f32; 2]>,
    /// The estimate's mean error there on the fit nights (estimate − truth),
    /// which the room node takes off; None elsewhere (no correction), m.
    pub correction_m: Option<[f32; 2]>,
    /// The bound stated with the (corrected) estimate: the fit nights' p99,
    /// m. The p99s and the coverage below are of the corrected errors.
    pub bound_m: f32,
    pub fit_frames: usize,
    pub fit_p99_m: f32,
    /// What the bound covers on the held-out nights (no frame shared with
    /// the fit nights).
    pub held_out: Coverage,
    /// What it covers on the same-scene nights: the fit nights' world frames,
    /// rendered with fresh sensor noise.
    pub same_scenes: Coverage,
    /// What it covers where the care rule decides: the frames with the
    /// resident getting up beside the aid (robot_stream::getting_up_beside),
    /// on the fit, held-out and same-scene nights.
    pub getting_up_fit: Coverage,
    pub getting_up_held_out: Coverage,
    pub getting_up_same_scenes: Coverage,
}

/// A split's errors at a place against the place's bound.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    pub frames: usize,
    /// Their p99, m; None without frames.
    pub p99_m: Option<f32>,
    /// The share of them within the bound; None without frames.
    pub covered: Option<f64>,
}

impl Coverage {
    /// `errors` (m) against `bound` (m).
    pub fn of(errors: &[f32], bound: f32) -> Self {
        let p99_m = crate::robot_stream::quantile(errors, 0.99);
        let covered = (!errors.is_empty()).then(|| errors.iter().filter(|e| **e <= bound).count() as f64 / errors.len() as f64);
        Coverage { frames: errors.len(), p99_m, covered }
    }

    /// `errors` (m) against `bound` (m), each frame's at least its own floor
    /// (`floors`, m, one per error): the bound the room node states for a
    /// region no place's row takes, the farther of the elsewhere bound and its
    /// fragment bound (D-30's gate).
    pub fn of_floored(errors: &[f32], floors: &[f32], bound: f32) -> Self {
        assert_eq!(errors.len(), floors.len(), "one floor per error");
        let p99_m = crate::robot_stream::quantile(errors, 0.99);
        let within = errors.iter().zip(floors).filter(|(e, f)| **e <= bound.max(**f)).count();
        Coverage { frames: errors.len(), p99_m, covered: (!errors.is_empty()).then(|| within as f64 / errors.len() as f64) }
    }

    /// "N frames, p99 P m, C % within the bound", or "N frames" without any.
    pub fn describe(&self) -> String {
        match (self.p99_m, self.covered) {
            (Some(p), Some(c)) => format!("{} frames, p99 {p:.3} m, {:.1} % within the bound", self.frames, 100.0 * c),
            _ => format!("{} frames", self.frames),
        }
    }

    /// Why it does not back its bound at `min` (None: it does): no frames, or under `min` within.
    pub fn short_of(&self, min: f64) -> Option<String> {
        match self.covered {
            None => Some("no frames".into()),
            Some(c) if c < min => Some(format!("{:.1} % of {} frames within the bound", 100.0 * c, self.frames)),
            Some(_) => None,
        }
    }
}

/// One at-rest frame (robot_stream::walker_at_rest) of a run with no table,
/// as a table's rows see it (scoring only).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowFrame {
    /// The raw estimate minus the truth, and the raw estimate, m.
    pub error: [f32; 2],
    pub raw: [f32; 2],
    /// The region's fragment bound for the raw estimate
    /// (vigil_perception::walker::fragment_bound_m), m; 0 if it has none.
    pub fragment_m: f32,
    /// The row its region's evidence takes it to, the row whose fit it joins:
    /// the nearest of the places within `AID_PLACE_NEAR_M` of the raw estimate
    /// (its index), if ungated or the gate admits the region (`Gate::admits`);
    /// else the places' count, elsewhere. Which row the room node then gives
    /// it is `consistent_row`'s.
    pub row: usize,
    /// With several walker regions in the frame, how far the reported one
    /// lies from the farthest other, m (a run with no table states that as
    /// its bound: vigil-perception `covering_bounds` with no bounds); None for
    /// the frame's one region.
    pub apart_m: Option<f32>,
    /// The resident getting up beside the aid (robot_stream::getting_up_beside).
    pub up: bool,
    /// K1's rest test on the run's own walker track (D-30's rule 2: vigil-perception
    /// `walker_at_rest`, `rest_by_window`): read only where the room node gives a place's
    /// row only to a walker at rest (`given_row`, `--place-rows-at-rest`).
    pub at_rest: bool,
}

/// K1's rest test (D-30's rule 2: vigil-perception `walker_at_rest`) at each frame of a run's
/// walker track, `track` holding each frame's time and walker estimate in order (None: none
/// that frame). A run with no table reports the chosen region's raw estimate, which is what
/// the room node keeps in its track, so each frame is judged as the room node judges it: its
/// previous `state::CONFIRM_FRAMES` frames against its own estimate. A frame with no
/// estimate, or within the run's first `CONFIRM_FRAMES` frames, is not at rest.
pub fn rest_by_window(track: &[(f32, Option<[f32; 2]>)]) -> Vec<bool> {
    let n = vigil_perception::state::CONFIRM_FRAMES as usize;
    track
        .iter()
        .enumerate()
        .map(|(k, (t, now))| now.is_some_and(|now| vigil_perception::walker_at_rest(&track[k.saturating_sub(n)..k], *t, now)))
        .collect()
}

/// One recording's at-rest frames as `RowFrame`s, in order (`perc`: a run
/// with no table; `near`: `AID_PLACE_NEAR_M`), each fragment bound from the
/// recording's own ceiling camera. `moved`: the walker as `vigil_reperceive
/// --move-walker` drew it, the recorded one moved by this (m; [0, 0] as
/// recorded), which is then its truth.
pub fn row_frames(rec: &vigil_contract::Recording, perc: &vigil_contract::PerceptionRecording, places: &[[f32; 2]], near: f32, gate: Option<Gate>, moved: [f32; 2]) -> Result<Vec<RowFrame>, String> {
    let (rest, _) = crate::robot_stream::walker_at_rest_indexed(rec, perc);
    let track: Vec<(f32, Option<[f32; 2]>)> = perc.frames.iter().map(|f| (f.t, f.walker.as_ref().and_then(|w| w.position))).collect();
    let still = rest_by_window(&track);
    let calib = crate::camera_node::calibration_of(vigil_optics::ceiling_camera_spec(&rec.sensors)?);
    let w = vigil_hw::walkers::WALKER;
    let (top, reach) = (w.h_m + w.grip_r_m, vigil_perception::walker::WalkerModel::of(&w).reach_m());
    Ok(rest
        .into_iter()
        .map(|(k, i, r)| {
            let f = &perc.frames[k];
            let raw = [r.aid[0] + r.error[0], r.aid[1] + r.error[1]];
            let aid = [r.aid[0] + moved[0], r.aid[1] + moved[1]];
            let at = crate::place_frames::place_of(raw, places, near);
            let bbox = f.walker.as_ref().map_or([0.0; 4], |w| w.bbox_px);
            let fragment_m = vigil_perception::walker::fragment_bound_m(&calib, bbox, raw, top, reach).unwrap_or(0.0);
            let row = if gate.is_none_or(|g| g.admits(f)) { at } else { places.len() };
            let apart_m = f.walker.as_ref().and_then(|w| w.position_error_m);
            let up = crate::robot_stream::getting_up_beside(&rec.frames[i], aid);
            RowFrame { error: [raw[0] - aid[0], raw[1] - aid[1]], raw, fragment_m, row, apart_m, up, at_rest: still[k] }
        })
        .collect())
}

/// The row the room node gives `f` under a table whose place rows are `rows` (`for_room`'s
/// form; `rows.len()`: elsewhere), as the TABLE command counts each row's coverage on the
/// frames the room node gives it (`--gate`, `--place-rows-at-rest`). With `rows_at_rest`
/// (D-30's rule 2, K1: vigil-perception `WalkerConfig::place_rows_at_rest`) a walker not at
/// rest (`RowFrame::at_rest`) is elsewhere. Otherwise, `gated`: `consistent_row`; ungated:
/// its evidence's place row (`RowFrame::row`) for the frame's one walker region, elsewhere
/// with several (vigil-perception `Perceiver::estimate`: a place's row only for a single
/// region).
pub fn given_row(f: &RowFrame, rows: &[[f32; 5]], gated: bool, rows_at_rest: bool) -> usize {
    if rows_at_rest && !f.at_rest {
        rows.len()
    } else if gated {
        consistent_row(f, rows)
    } else if f.apart_m.is_none() {
        f.row
    } else {
        rows.len()
    }
}

/// The row the room node gives `f` under a gated table whose place rows are
/// `rows` ([x, y, bound, correction x, y], `PlaceBounds::for_room`): its
/// evidence's place row (`RowFrame::row`) only for the frame's one walker
/// region (with several, any of them may be the aid: vigil-perception
/// `covering_bounds`) whose corrected estimate lies within that row's bound
/// of the place (a row's bound is for the walker at the place: a whole walker
/// 0.6 m away, its estimate within `AID_PLACE_NEAR_M`, is not it); else
/// elsewhere (`rows.len()`).
pub fn consistent_row(f: &RowFrame, rows: &[[f32; 5]]) -> usize {
    match rows.get(f.row) {
        Some(q) if f.apart_m.is_none() && (f.raw[0] - q[3] - q[0]).hypot(f.raw[1] - q[4] - q[1]) <= q[2] => f.row,
        _ => rows.len(),
    }
}

/// The least the room node states, under a gated table whose elsewhere bound
/// is `elsewhere_m`, with a frame no place's row takes: its fragment bound, at
/// least the elsewhere bound, and with several regions also the farthest
/// other's distance plus at least the elsewhere bound (`covering_bounds`), m.
pub fn untrusted_floor_m(f: &RowFrame, elsewhere_m: f32) -> f32 {
    let own = f.fragment_m.max(elsewhere_m);
    f.apart_m.map_or(own, |d| own.max(d + elsewhere_m))
}

/// What a row covers on `frames` (all given to it): at a place, each
/// corrected error against the row's bound; elsewhere (`elsewhere`), each
/// raw error against `untrusted_floor_m` with the row's bound, the least the
/// room node states then under a gate.
pub fn row_coverage(frames: &[&RowFrame], correction: [f32; 2], bound: f32, elsewhere: bool) -> Coverage {
    given_coverage(frames, correction, bound, elsewhere, true)
}

/// The least the room node states, under an ungated table whose elsewhere bound is
/// `elsewhere_m`, with a frame no place's row takes: the elsewhere bound, and with several
/// regions the farthest other's distance plus it (vigil-perception `covering_bounds`, every
/// region stating the elsewhere bound), m.
pub fn ungated_floor_m(f: &RowFrame, elsewhere_m: f32) -> f32 {
    f.apart_m.map_or(elsewhere_m, |d| elsewhere_m.max(d + elsewhere_m))
}

/// What a row covers on `frames`, the frames the room node gives it (`given_row`): at a
/// place, each corrected error against the row's bound; elsewhere (`elsewhere`), each raw
/// error against the least the room node states then with the row's bound
/// (`untrusted_floor_m` if `gated`, else `ungated_floor_m`).
pub fn given_coverage(frames: &[&RowFrame], correction: [f32; 2], bound: f32, elsewhere: bool, gated: bool) -> Coverage {
    let errors: Vec<f32> = frames.iter().map(|f| (f.error[0] - correction[0]).hypot(f.error[1] - correction[1])).collect();
    let floor = |f: &RowFrame| match (elsewhere, gated) {
        (false, _) => 0.0,
        (true, true) => untrusted_floor_m(f, bound),
        (true, false) => ungated_floor_m(f, bound),
    };
    let floors: Vec<f32> = frames.iter().map(|f| floor(f)).collect();
    Coverage::of_floored(&errors, &floors, bound)
}

/// One row of a table to fit (`fit_rows`): its name, its place (None:
/// elsewhere), whether its steady error is taken off (a place named in
/// `--correct`), and its walker error vectors (estimate − truth), m, on each
/// split, by where the estimate lies (robot_stream::walker_error_vectors_by_place).
/// Each split's frames with the aid at rest, and apart those of them with the
/// resident getting up beside the aid (`_up`; robot_stream::getting_up_beside):
/// the resident on the bed edge or standing within `UP_BESIDE_M` of it, where
/// the care rule decides.
#[derive(Clone, Copy, Debug)]
pub struct RowToFit<'a> {
    pub name: &'a str,
    pub at: Option<[f32; 2]>,
    pub corrected: bool,
    pub fit: &'a [[f32; 2]],
    pub fit_up: &'a [[f32; 2]],
    pub held_out: &'a [[f32; 2]],
    pub held_out_up: &'a [[f32; 2]],
    pub same_scenes: &'a [[f32; 2]],
    pub same_scenes_up: &'a [[f32; 2]],
}

/// The table's rows, fitted (`vigil_robot_stream --place-bounds`), in the
/// order of `rows`. At a corrected place, the fit nights' mean error is the
/// correction and the bound is of what it leaves. Elsewhere, and at a place
/// not corrected, none: the bound is of the raw errors. The bound is the fit
/// nights' p99. What it covers on each split is measured, not used to set it
/// (the table's own rule, docs/ROBOT_SENSORS.md's commissioning calibration: no widening by held-out nights).
///
/// Err, naming them, when the fit nights have no frames for a row or more: a
/// bound from no frames would be NaN, which the table's JSON writes as null
/// and `PlaceBounds::load` refuses, and its correction the mean of nothing.
pub fn fit_rows(rows: &[RowToFit]) -> Result<Vec<PlaceBound>, String> {
    use crate::robot_stream::{mean_error, quantile, residuals};
    let (mut fitted, mut unfitted) = (Vec::new(), Vec::new());
    for r in rows {
        let correction = r.at.filter(|_| r.corrected).map(|_| mean_error(r.fit));
        let c = correction.unwrap_or([0.0, 0.0]);
        let Some(bound) = quantile(&residuals(r.fit, c), 0.99) else {
            unfitted.push(r.name);
            continue;
        };
        // What the bound covers on a split's errors, corrected likewise.
        let cover = |v: &[[f32; 2]]| Coverage::of(&residuals(v, c), bound);
        fitted.push(PlaceBound {
            name: r.name.into(),
            at: r.at,
            correction_m: correction,
            bound_m: bound,
            fit_frames: r.fit.len(),
            fit_p99_m: bound,
            held_out: cover(r.held_out),
            same_scenes: cover(r.same_scenes),
            getting_up_fit: cover(r.fit_up),
            getting_up_held_out: cover(r.held_out_up),
            getting_up_same_scenes: cover(r.same_scenes_up),
        });
    }
    if unfitted.is_empty() {
        Ok(fitted)
    } else {
        Err(format!(
            "the fit nights (--fit) have no frames for {}: a row's bound is the p99 of the errors of its fit frames (the walker at rest, its estimate at the row's place), so none can be stated",
            unfitted.join(", ")
        ))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceBounds {
    pub about: String,
    /// sha256 of the perception model the errors were measured with.
    pub model_sha256: String,
    pub places: Vec<PlaceBound>,
    pub elsewhere: PlaceBound,
    pub fit_nights: Vec<NightRef>,
    pub held_out_nights: Vec<NightRef>,
    /// Nights of the fit nights' scenes with fresh sensor noise: they share
    /// world frames with the fit nights, so they test the noise only.
    pub same_scenes_nights: Vec<NightRef>,
    pub rule: String,
    pub generator: String,
    /// The evidence a walker region needs to take a place's row, as the rows
    /// were fitted with it (vigil-perception `PlaceGate`; D-30). None:
    /// robotsens-21's rule, any region whose estimate lies at a place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<Gate>,
    /// Rows for one room each (D-30's rule 3, candidate N), given to that room
    /// only, after the shared rows (`for_room`). Empty: every room gets the
    /// same rows (the deployed table; written without the field).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<RoomRows>,
}

/// One room's own rows (`PlaceBounds::rooms`), and how they were measured.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomRows {
    /// The apartment the rows are for ("apt-3": vigil-contract `ApartmentRef::id`,
    /// the wing's apartment id).
    pub apartment_id: String,
    pub places: Vec<PlaceBound>,
    /// The night (that apartment's recording) they were fitted on.
    pub fit_nights: Vec<NightRef>,
    pub rule: String,
    pub generator: String,
}

/// A table's `PlaceGate`: a place's row only for a region of at least
/// `min_cells` cells with no reported person's box within `person_gap_px`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gate {
    pub min_cells: usize,
    pub person_gap_px: f32,
}

impl Gate {
    pub fn for_room(&self) -> vigil_perception::PlaceGate {
        vigil_perception::PlaceGate { min_cells: self.min_cells, person_gap_px: self.person_gap_px }
    }

    /// Whether the gate admits the walker region of `f` (a frame of a run with
    /// no table: the centroid estimate as it is) to a place's row: its cells
    /// and its box against the people the frame reports (the room node's gate
    /// looks at those). A region the gate admits joins its place row's fit,
    /// whether or not it was the frame's only one; the room node gives the
    /// row only to a lone region at the place (`consistent_row`).
    pub fn admits(&self, f: &vigil_contract::PerceptionFrame) -> bool {
        let Some(w) = f.walker.as_ref() else { return false };
        let cells = w.area_px as usize / (vigil_perception::spec::STRIDE * vigil_perception::spec::STRIDE);
        let people: Vec<[f32; 4]> = f.people.iter().map(|p| p.bbox_px).collect();
        self.for_room().admits(cells, w.bbox_px, &people)
    }
}

/// One apartment's recording a table was measured on, as the night's
/// manifest.json names it: what made it and its content hash.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NightRef {
    /// The night's folder name (the recorder's `--out-dir`).
    pub night: String,
    pub recording: String,
    pub sha256: String,
    pub commit: String,
    pub command: String,
}

impl NightRef {
    /// `recording` and the manifest.json beside it, whose entry for it must
    /// carry the file's own sha256.
    pub fn of(recording: &Path) -> Result<Self, String> {
        let name = recording.file_name().and_then(|n| n.to_str()).ok_or_else(|| format!("{}: no file name", recording.display()))?;
        let dir = recording.parent().ok_or_else(|| format!("{}: no folder", recording.display()))?;
        let manifest_path = dir.join("manifest.json");
        let m: serde_json::Value = serde_json::from_slice(&std::fs::read(&manifest_path).map_err(|e| format!("{}: {e}", manifest_path.display()))?)
            .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
        let entry = &m["files"][name];
        let field = |k: &str| entry[k].as_str().map(str::to_string).ok_or_else(|| format!("{}: no {k} for {name}", manifest_path.display()));
        let sha256 = vigil_optics::stream::sha256_hex(&std::fs::read(recording).map_err(|e| format!("{}: {e}", recording.display()))?);
        if field("sha256")? != sha256 {
            return Err(format!("{}: {name} is not the file the manifest describes", manifest_path.display()));
        }
        Ok(NightRef {
            night: dir.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string(),
            recording: name.to_string(),
            sha256,
            commit: field("commit")?,
            command: field("command")?,
        })
    }
}

/// Held-out recordings whose files are fitted ones (by sha256), each as
/// "held = fitted": what the deployed table's test can check from the table
/// alone. The tool that measures a table (`vigil_robot_stream
/// --place-bounds`) refuses a split frame by frame (vigil-contract
/// `split::shared_frames`), which also catches a held-out night that is the
/// prefix of a fitted one.
pub fn shared_recordings(fit: &[NightRef], held: &[NightRef]) -> Vec<String> {
    held.iter()
        .filter_map(|h| fit.iter().find(|f| f.sha256 == h.sha256).map(|f| format!("{}/{} = {}/{}", h.night, h.recording, f.night, f.recording)))
        .collect()
}

impl PlaceBounds {
    /// The deployed table.
    pub fn path() -> PathBuf {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../perception/walker_place_bounds.json"))
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Why the table does not hold for this model and these aid places (empty: it holds).
    pub fn check(&self, model_sha256: &str, aid_places: &[[f32; 2]]) -> Vec<String> {
        let mut problems = Vec::new();
        if self.model_sha256 != model_sha256 {
            problems.push(format!("measured with model {}, deployed is {model_sha256}", self.model_sha256));
        }
        let at: Vec<[f32; 2]> = self.places.iter().filter_map(|p| p.at).collect();
        if at.len() != aid_places.len() || at.iter().zip(aid_places).any(|(a, b)| !same_place(*a, *b)) {
            problems.push(format!("measured at aid places {at:?}, the layout's are {aid_places:?}"));
        }
        problems
    }

    /// Commissioning: the table as it still holds for this model at the
    /// layout's aid places `aid_places` (name, place), and every aid place of
    /// apartment `apartment_id` left without its calibration. A row is kept
    /// only at one of the layout's aid places (the same place, as `check`
    /// compares them); any other row is dropped, so that it never applies to
    /// an estimate near it (`AID_PLACE_NEAR_M`). A layout aid place without a
    /// row then takes the elsewhere bound, uncorrected. Err: measured with
    /// another model, which no commissioning makes hold.
    pub fn commissioning(
        &self,
        model_sha256: &str,
        aid_places: &[(&str, [f32; 2])],
        apartment_id: &str,
    ) -> Result<(PlaceBounds, Vec<UncalibratedAidPlace>), String> {
        if self.model_sha256 != model_sha256 {
            return Err(format!("measured with model {}, deployed is {model_sha256}", self.model_sha256));
        }
        let mut uncalibrated = Vec::new();
        let mut kept = self.clone();
        kept.places.retain(|row| {
            let Some(at) = row.at else { return true };
            let holds = aid_places.iter().any(|(_, p)| same_place(at, *p));
            if !holds {
                uncalibrated.push(UncalibratedAidPlace {
                    apartment_id: apartment_id.into(),
                    place: row.name.clone(),
                    at,
                    reason: UncalibratedReason::RowDropped,
                });
            }
            holds
        });
        for (name, p) in aid_places {
            if !kept.places.iter().any(|row| row.at.is_some_and(|at| same_place(at, *p))) {
                uncalibrated.push(UncalibratedAidPlace {
                    apartment_id: apartment_id.into(),
                    place: (*name).into(),
                    at: *p,
                    reason: UncalibratedReason::NoRow,
                });
            }
        }
        // The layout's places first, then the dropped rows.
        uncalibrated.sort_by_key(|u| u.reason != UncalibratedReason::NoRow);
        Ok((kept, uncalibrated))
    }

    /// Whether the table has the standing point's row (`STANDING_PLACE`, K2).
    pub fn has_standing_row(&self) -> bool {
        self.places.iter().any(|r| r.name == STANDING_PLACE.1)
    }

    /// The places of layout `p` the table is held to (`check`,
    /// `commissioning`), names and positions: the aid places, and the
    /// standing point when the table has its row (`table_places`). Without
    /// that row, `named_aid_places`.
    pub fn held_places(&self, p: &crate::apartment::Places) -> Vec<(&'static str, [f32; 2])> {
        table_places(p, self.has_standing_row()).into_iter().map(|(_, name, at)| (name, at)).collect()
    }

    /// Its gate as the room node takes it (`RoomContext::aid_place_gate`).
    pub fn room_gate(&self) -> Option<vigil_perception::PlaceGate> {
        self.gate.map(|g| g.for_room())
    }

    /// As the room node of apartment `apartment_id` takes it (vigil-perception `RoomContext`):
    /// [x, y, bound, correction x, y] per place, the shared rows first and then that room's own
    /// (`rooms`), and the elsewhere bound. Without rows for the room, every room gets the
    /// shared rows alone. The room node gives the nearest row within `AID_PLACE_NEAR_M` and,
    /// on an exact tie, the first (`RoomContext::aid_place_at`), so a room's own row loses
    /// every tie with a shared one.
    pub fn for_room(&self, apartment_id: &str) -> (Vec<[f32; 5]>, Option<f32>) {
        let place = |p: &PlaceBound| {
            let c = p.correction_m.unwrap_or([0.0, 0.0]);
            p.at.map(|a| [a[0], a[1], p.bound_m, c[0], c[1]])
        };
        let own = self.rooms.iter().filter(|r| r.apartment_id == apartment_id).flat_map(|r| &r.places);
        (self.places.iter().chain(own).filter_map(place).collect(), Some(self.elsewhere.bound_m))
    }

    /// The table with apartment `apartment_id`'s own rows held to that room (D-30's rule 3),
    /// and each row dropped, listed as `UncalibratedReason::RowDropped`. A room's row holds if
    /// its place is nearest the room's standing point `standing` among the room's aid places
    /// `aid_places` and that point, within `AID_PLACE_NEAR_M` (`nearest_is_standing`). A row
    /// with no place never holds; it is listed at the standing point. The other rooms' rows
    /// are kept as they are: they are never given to this room. A table without rows for the
    /// room is returned as it is, with nothing listed.
    pub fn hold_rooms(&self, apartment_id: &str, aid_places: &[[f32; 2]], standing: [f32; 2]) -> (PlaceBounds, Vec<UncalibratedAidPlace>) {
        let mut kept = self.clone();
        let mut dropped = Vec::new();
        for room in kept.rooms.iter_mut().filter(|r| r.apartment_id == apartment_id) {
            room.places.retain(|row| {
                let holds = row.at.is_some_and(|at| nearest_is_standing(at, aid_places, standing));
                if !holds {
                    dropped.push(UncalibratedAidPlace {
                        apartment_id: apartment_id.into(),
                        place: row.name.clone(),
                        at: row.at.unwrap_or(standing),
                        reason: UncalibratedReason::RowDropped,
                    });
                }
                holds
            });
        }
        (kept, dropped)
    }
}

/// The night spot's row (D-30's rule 3, candidate N): its row name, and the
/// name `vigil_robot_stream --night-spot-rows` prints it by.
pub const NIGHT_SPOT: (&str, &str) = ("night-spot", "the walker's night spot");

/// A room with fewer fit frames at its night spot than this gets no night-spot
/// row (D-30's rule 3, section 1).
pub const NIGHT_SPOT_MIN_FIT_FRAMES: usize = 50;

/// The true walker is still between two frames where it lies within this of
/// itself, m: 1 mm, as the TABLE command's at-rest test (robot_stream::walker_at_rest_indexed).
pub const TRUE_STILL_M: f32 = 1e-3;

/// Whether `p` is nearest the standing point `standing` among the aid places
/// `aid_places` and that point, within `AID_PLACE_NEAR_M`: the nearest as the
/// room node picks a row (`place_frames::place_of`), the standing point listed
/// last, so an exact tie goes to an aid place (D-30's rule 3, decision D5).
pub fn nearest_is_standing(p: [f32; 2], aid_places: &[[f32; 2]], standing: [f32; 2]) -> bool {
    let all: Vec<[f32; 2]> = aid_places.iter().copied().chain([standing]).collect();
    crate::place_frames::place_of(p, &all, vigil_perception::AID_PLACE_NEAR_M) == aid_places.len()
}

/// The true walker at each frame of `perc` (a run over `rec`'s frames), in
/// order: where it is at the recording's frame then (`vigil_optics::frame_at`).
/// None: no recording frame or no walker then. Every frame, with an estimate or not.
pub fn walker_truth(rec: &vigil_contract::Recording, perc: &vigil_contract::PerceptionRecording) -> Vec<Option<[f32; 2]>> {
    let walker = |fr: &vigil_contract::WorldFrame| fr.objects.iter().find(|o| o.id == "walker").map(|o| o.position);
    perc.frames.iter().map(|f| vigil_optics::frame_at(rec, f.t as f64).and_then(|(_, frame)| walker(frame))).collect()
}

/// Whether the true walker is still through the room node's window at each
/// frame of `truth` (`walker_truth`; D-30's rule 3, section 1): within
/// `TRUE_STILL_M` of where it is now at each of the `state::CONFIRM_FRAMES`
/// frames before (the window K1's rest test judges, `rest_by_window`). A frame
/// with no truth, or within the run's first `CONFIRM_FRAMES` frames, or with
/// no truth at a frame of its window, is not still.
pub fn still_through_window(truth: &[Option<[f32; 2]>]) -> Vec<bool> {
    let n = vigil_perception::state::CONFIRM_FRAMES as usize;
    (0..truth.len())
        .map(|k| match truth[k] {
            Some(now) if k >= n => truth[k - n..k].iter().all(|w| w.is_some_and(|p| (p[0] - now[0]).hypot(p[1] - now[1]) <= TRUE_STILL_M)),
            _ => false,
        })
        .collect()
}

/// A room's night spot (D-30's rule 3, section 1): the mean of the true
/// walker's positions over the frames where it is still through the window
/// (`still_through_window`) and nearest the standing point (`nearest_is_standing`,
/// among `aid_places` and `standing`), and how many frames those are. None:
/// no such frame.
pub fn night_spot(truth: &[Option<[f32; 2]>], aid_places: &[[f32; 2]], standing: [f32; 2]) -> Option<([f32; 2], usize)> {
    let still = still_through_window(truth);
    let at: Vec<[f32; 2]> = truth
        .iter()
        .zip(&still)
        .filter_map(|(t, s)| t.filter(|_| *s))
        .filter(|p| nearest_is_standing(*p, aid_places, standing))
        .collect();
    if at.is_empty() {
        return None;
    }
    let n = at.len() as f64;
    let mean = |c: usize| (at.iter().map(|p| f64::from(p[c])).sum::<f64>() / n) as f32;
    Some(([mean(0), mean(1)], at.len()))
}

/// The night spot's row at `spot` (D-30's rule 3), fitted by the TABLE
/// command's rule (`fit_rows`, corrected: the mean error, and the p99 of what it
/// leaves) on `frames`, one night's at-rest frames (`row_frames` with the
/// table's places then the spot, so the spot's row index is `spot_row`): those
/// whose raw estimate's row is the spot's. No held-out or same-scene nights.
/// Err, with the count: fewer than `NIGHT_SPOT_MIN_FIT_FRAMES` such frames.
pub fn fit_night_spot(spot: [f32; 2], frames: &[RowFrame], spot_row: usize) -> Result<PlaceBound, String> {
    let (all, up) = (errors_by_row(frames, spot_row + 1, false), errors_by_row(frames, spot_row + 1, true));
    let fit = &all[spot_row];
    if fit.len() < NIGHT_SPOT_MIN_FIT_FRAMES {
        return Err(format!("{} fit frames at the night spot, under {NIGHT_SPOT_MIN_FIT_FRAMES}", fit.len()));
    }
    let row = RowToFit { name: NIGHT_SPOT.1, at: Some(spot), corrected: true, fit, fit_up: &up[spot_row], held_out: &[], held_out_up: &[], same_scenes: &[], same_scenes_up: &[] };
    Ok(fit_rows(&[row])?.remove(0))
}

/// The `rule` of a room's night-spot rows (`RoomRows::rule`).
pub fn night_spot_rule() -> String {
    let (n, min) = (vigil_perception::state::CONFIRM_FRAMES, NIGHT_SPOT_MIN_FIT_FRAMES);
    format!(
        "D-30's rule 3, candidate N: the room's night spot is the mean of the true walker's positions on the fit night where it is still through the room node's window (within 1 mm of where it is now at each of the {n} frames before) and nearest the room's standing point among the table's aid places and that point, within 0.6 m. Its row is fitted by the table's rule on that night alone: the frames at rest whose raw estimate lies within 0.6 m of the spot and nearer it than any other place (a tie goes to the shared row), corrected by their mean error, the bound the p99 of what that leaves. A room with fewer than {min} such frames gets no row. The row is given to that room only, after the shared rows, and is held to the room: its place must stay nearest the room's standing point."
    )
}

/// The installation's aid places in the standard apartment: the walker's
/// parking place and its bedside place (vigil-world `apartment::Places`).
pub fn aid_places(p: &crate::apartment::Places) -> [[f32; 2]; 2] {
    [p.walker_start, p.aid_bedside]
}

/// The aid places of `aid_places`, in its order: each one's
/// `vigil_robot_stream --place-bounds --correct` key and its row name in the
/// place-bounds table. The one list of them; the two below derive from it.
pub const AID_PLACES: [(&str, &str); 2] = [("parking", "the walker's parking place"), ("bedside", "the bedside place")];
/// The `--correct` keys of `aid_places`, in its order.
pub const PLACE_KEYS: [&str; 2] = [AID_PLACES[0].0, AID_PLACES[1].0];
/// The table's row names of `aid_places`, in its order.
pub const AID_PLACE_NAMES: [&str; 2] = [AID_PLACES[0].1, AID_PLACES[1].1];

/// Why the bedside place is not corrected, in a table that leaves it so
/// (robotsens-21, decision (iii)).
const BEDSIDE_UNCORRECTED: &str = "The bedside place is not corrected (robotsens-21, decision (iii)): a walker moved 0.6 m from it whose lone piece of mask lay at the place got the corrected place's tighter bound around a wrong position, 5 more misses in 168 decisions than uncorrected.";

/// Why the bedside place is corrected: decision (iii) reversed for the care
/// alert, chosen by the engineering review on 2026-11-15 after Stage V
/// (docs/results/aid_out_of_reach.md).
const BEDSIDE_CORRECTED: &str = "The bedside place is corrected (robotsens-21's decision (iii) reversed for the care alert, 2026-11-15, docs/results/aid_out_of_reach.md): uncorrected, its bound is the p99 of the raw errors and so carries their steady error, and that error plus the bound called a walker truly 0.55 m from the standing point possibly out of reach in 252 of 252 same-scene decisions (0 of 252 corrected). The price: a walker moved 0.6 m from the place whose estimate lies at it gets the corrected place's tighter bound, 11 of 252 same-scene and 2 of 89 held-out decisions missed at +0.6 m.";

/// The table's `rule`: how a raw estimate is given a place, a correction and a
/// bound, and whether and why the bedside place is corrected. `corrected` holds
/// `PLACE_KEYS` names in any order; the text lists them in `PLACE_KEYS` order.
pub fn rule_text(corrected: &[&str]) -> String {
    rule_text_gated(corrected, None)
}

/// `rule_text` for a table fitted with `gate` (None: `rule_text`'s own).
pub fn rule_text_gated(corrected: &[&str], gate: Option<Gate>) -> String {
    rule_text_for(corrected, gate, false, false)
}

/// `rule_text_gated` for a table that has the standing point's row too
/// (`standing`, D-30's rule 2, K2: `table_places`): the standing point named
/// among the places, how an estimate near more than one is given one, and
/// `corrected` may name `STANDING_PLACE`'s key. With `rows_at_rest` (K1,
/// `--place-rows-at-rest`), a last sentence: each row's coverage is counted on
/// the frames the room node gives it with a place's row only for a walker at
/// rest (`given_row`). Without either, `rule_text_gated`'s text.
pub fn rule_text_for(corrected: &[&str], gate: Option<Gate>, standing: bool, rows_at_rest: bool) -> String {
    let named: Vec<&str> = table_keys(standing).into_iter().filter(|k| corrected.contains(k)).collect();
    let list = if named.is_empty() { "none".to_string() } else { named.join(", ") };
    let bedside = if named.contains(&PLACE_KEYS[1]) { BEDSIDE_CORRECTED } else { BEDSIDE_UNCORRECTED };
    let base = if standing {
        "A place is the one the raw (uncorrected) estimate lies within 0.6 m of. The standing point (the room's commissioned standing_at_bed) is a place too (D-30's rule 2, K2): an estimate within 0.6 m of more than one place takes the nearest one's row, and an exact tie the place listed first in this table."
    } else {
        "A place is the one the raw (uncorrected) estimate lies within 0.6 m of."
    };
    // The last sentence states the coverage the deployed kind of table measured for a walker at the
    // standing point; a table with that point's own row has not measured it, so it does not say it.
    let inherits = if standing { "" } else { " The place's bound holds for a walker truly at the place: a walker at the standing point 0.55 m away, seen as one 4-cell piece whose estimate lies at the place, inherits it (the held-out row's coverage)." };
    // K1 (`--place-rows-at-rest`): what the recorded coverage is counted on (`given_row`).
    let rest = if rows_at_rest {
        let (n, v) = (vigil_perception::state::CONFIRM_FRAMES, vigil_perception::SEATED_HOLD_M_S);
        let (several, stated) = match gate {
            None => (", or one with several walker regions,", ": the elsewhere bound, and with several regions the farthest other's distance plus it"),
            Some(_) => ("", ""),
        };
        format!(" Each row's recorded coverage is counted on the frames the room node gives it with a place's row only for a walker at rest (D-30's rule 2, K1): each of the room node's last {n} walker estimates within {v} m/s times their span of this frame's raw estimate (vigil-perception `walker_at_rest`, taken here from the measuring run's own estimates). A frame not at rest{several} is the elsewhere row's, against the bound the room node states with it then{stated}.")
    } else {
        String::new()
    };
    match gate {
        None => format!(
            "{base} At a corrected place ({list}), the correction is the mean error (estimate − truth) on the fit nights and the bound the p99 of the corrected errors there; at any other place and elsewhere, no correction and the bound is the p99 of the raw errors. The bound is never widened by the held-out or same-scene nights: their coverage is recorded per row (robotsens-21, decision A). {bedside}{inherits}{rest}"
        ),
        Some(g) => format!(
            "{base} A place's row is only for the walker as the commissioning saw it there (D-30's gate): a region of at least {} cells with no reported person's box within {} px of its box is fitted to it; the room node gives the row only to the frame's one walker region so admitted whose corrected estimate lies within the row's bound of the place. Any other region (a fragment: one leg's foot, a top rail, whose centroid on the 0.45 m plane is off by its unseen height; a region a person touches; one of several; a whole walker beside the place) is the elsewhere row's, and the room node states with it the farther of the elsewhere bound and its own fragment bound (the farthest the walker's centre can lie given that its box shows some part of the walker: vigil-perception `walker::fragment_bound_m`), widened over the others when there are several. At a corrected place ({list}), the correction is the mean error (estimate − truth) of the frames fitted to it and the bound the p99 of the corrected errors there; at any other place and elsewhere, no correction and the bound is the p99 of the raw errors. The bound is never widened by the held-out or same-scene nights: each row's coverage there is recorded on the frames the room node gives it, against the bound it states then (robotsens-21, decision A). {bedside}{rest}",
            g.min_cells, g.person_gap_px
        ),
    }
}

/// `aid_places` with their names.
pub fn named_aid_places(p: &crate::apartment::Places) -> [(&'static str, [f32; 2]); 2] {
    let at = aid_places(p);
    [(AID_PLACE_NAMES[0], at[0]), (AID_PLACE_NAMES[1], at[1])]
}

/// The standing point's row (D-30's rule 2, candidate K2): its
/// `vigil_robot_stream --place-bounds --correct` key and its row name. The
/// place is the room's commissioned standing point (`apartment::Places::
/// standing_at_bed`, vigil-perception `RoomContext::standing_at_bed`).
pub const STANDING_PLACE: (&str, &str) = ("standing", "the standing point");

/// The places a table has rows for, in the order the TABLE command fits and
/// writes them (`vigil_robot_stream --place-bounds`): the aid places
/// (`AID_PLACES`, `aid_places`), then with `standing` (`--standing-row`, K2)
/// the standing point (`STANDING_PLACE`). Each is its `--correct` key, its
/// row name and where it is. Every row uses the one radius
/// (vigil-perception `AID_PLACE_NEAR_M`), and a raw estimate within it of
/// more than one place takes the nearest place's row, an exact tie the one
/// first in this order: the landed rule, kept (vigil-perception
/// `RoomContext::aid_place_at`, `place_frames::place_of`).
pub fn table_places(p: &crate::apartment::Places, standing: bool) -> Vec<(&'static str, &'static str, [f32; 2])> {
    let mut v: Vec<_> = AID_PLACES.iter().zip(aid_places(p)).map(|(&(key, name), at)| (key, name, at)).collect();
    if standing {
        v.push((STANDING_PLACE.0, STANDING_PLACE.1, p.standing_at_bed));
    }
    v
}

/// The `--correct` keys of `table_places`, in its order: `PLACE_KEYS`, then
/// with `standing` the standing point's.
pub fn table_keys(standing: bool) -> Vec<&'static str> {
    PLACE_KEYS.iter().copied().chain(standing.then_some(STANDING_PLACE.0)).collect()
}

/// Each row's error vectors (estimate − truth) by the row its frames'
/// evidence takes them to (`RowFrame::row`; `places` place rows, then
/// elsewhere): of all `frames`, or with `up` only those with the resident
/// getting up beside the aid. What the TABLE command fits its rows on
/// (`fit_rows`).
pub fn errors_by_row(frames: &[RowFrame], places: usize, up: bool) -> Vec<Vec<[f32; 2]>> {
    let mut by = vec![Vec::new(); places + 1];
    for x in frames.iter().filter(|x| !up || x.up) {
        by[x.row].push(x.error);
    }
    by
}

/// One split's errors by row (`errors_by_row`): of all its frames, and of
/// those with the resident getting up beside the aid.
pub type SplitErrors = (Vec<Vec<[f32; 2]>>, Vec<Vec<[f32; 2]>>);

/// The rows the TABLE command fits (`vigil_robot_stream --place-bounds`), in
/// its order: one per place of `places` (its row name and where it is, as
/// `table_places` lists them), then elsewhere. A place whose `--correct` key
/// (`keys`, in the same order) `corrected` names is corrected. Each row takes
/// its errors from the fit, held-out and same-scene splits (`SplitErrors`).
pub fn rows_to_fit<'a>(places: &[(&'a str, [f32; 2])], keys: &[&str], corrected: &[&str], fit: &'a SplitErrors, held_out: &'a SplitErrors, same_scenes: &'a SplitErrors) -> Vec<RowToFit<'a>> {
    places
        .iter()
        .map(|&(name, at)| (name, Some(at)))
        .chain(std::iter::once(("elsewhere", None)))
        .enumerate()
        .map(|(k, (name, at))| RowToFit {
            name,
            at,
            corrected: keys.get(k).is_some_and(|key| corrected.contains(key)),
            fit: &fit.0[k],
            fit_up: &fit.1[k],
            held_out: &held_out.0[k],
            held_out_up: &held_out.1[k],
            same_scenes: &same_scenes.0[k],
            same_scenes_up: &same_scenes.1[k],
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// wing-r19c's apartments without errands are byte-identical to
    /// wing-r19b's: held out against wing-r19b they are not out of sample,
    /// and the split is refused with each named. Distinct ones pass.
    #[test]
    fn a_held_out_recording_identical_to_a_fitted_one_is_refused() {
        let r = |night: &str, apt: u32, sha: &str| NightRef { night: night.into(), recording: format!("wing_night_apt-{apt}.json"), sha256: sha.repeat(64 / sha.len()), commit: "c".into(), command: "vigil_wing_record".into() };
        let fit = [r("wing-r19b", 1, "a1"), r("wing-r19b", 2, "b2")];
        let held = [r("wing-r19c", 1, "c3"), r("wing-r19c", 2, "b2")];
        assert_eq!(shared_recordings(&fit, &held), vec!["wing-r19c/wing_night_apt-2.json = wing-r19b/wing_night_apt-2.json".to_string()]);
        assert!(shared_recordings(&fit, &held[..1]).is_empty());
    }

    /// `fit_rows` on synthetic errors. Fit nights without frames at the
    /// parking place and elsewhere are refused, both rows named with the
    /// split, and no row is fitted: a NaN bound would be written as null,
    /// and no later `World::new` could load the table. With fit frames for
    /// every row, each is fitted: the parking place corrected by the mean
    /// error and bounded by the p99 of what it leaves, the others by the p99
    /// of the raw errors.
    #[test]
    fn a_place_without_fit_frames_is_refused_by_name_never_given_a_nan_bound() {
        const FIT: &[[f32; 2]] = &[[0.25, 0.0], [0.5, 0.0], [0.75, 0.0]];
        const HELD: &[[f32; 2]] = &[[0.5, 0.0]];
        const NONE: &[[f32; 2]] = &[];
        let row = |name: &'static str, at: Option<[f32; 2]>, corrected: bool, fit: &'static [[f32; 2]]| RowToFit {
            name,
            at,
            corrected,
            fit,
            fit_up: NONE,
            held_out: HELD,
            held_out_up: NONE,
            same_scenes: NONE,
            same_scenes_up: NONE,
        };
        let rows = |parking: &'static [[f32; 2]], elsewhere: &'static [[f32; 2]]| {
            [row(AID_PLACE_NAMES[0], Some([2.85, 1.15]), true, parking), row(AID_PLACE_NAMES[1], Some([1.85, 1.9]), false, FIT), row("elsewhere", None, false, elsewhere)]
        };
        assert_eq!(
            fit_rows(&rows(NONE, NONE)).unwrap_err(),
            "the fit nights (--fit) have no frames for the walker's parking place, elsewhere: a row's bound is the p99 of the errors of its fit frames (the walker at rest, its estimate at the row's place), so none can be stated"
        );
        let fitted = fit_rows(&rows(FIT, FIT)).expect("fit frames for every row");
        let got: Vec<_> = fitted.iter().map(|r| (r.name.as_str(), r.correction_m, r.bound_m, r.fit_p99_m, r.fit_frames)).collect();
        assert_eq!(got, [(AID_PLACE_NAMES[0], Some([0.5, 0.0]), 0.25, 0.25, 3), (AID_PLACE_NAMES[1], None, 0.75, 0.75, 3), ("elsewhere", None, 0.75, 0.75, 3)]);
        assert_eq!(fitted[0].held_out, Coverage { frames: 1, p99_m: Some(0.0), covered: Some(1.0) });
        assert_eq!(fitted[1].held_out, Coverage { frames: 1, p99_m: Some(0.5), covered: Some(1.0) });
        assert_eq!(fitted[0].same_scenes, Coverage { frames: 0, p99_m: None, covered: None });
    }

    /// The deployed table was measured with the deployed model and the
    /// layout's aid places; a new model or moved places make it fail here
    /// until it is measured again.
    #[test]
    fn the_place_bounds_table_matches_the_model_and_the_aid_places() {
        let path = PlaceBounds::path();
        let Ok(t) = PlaceBounds::load(&path) else {
            panic!("{} is missing: vigil_robot_stream --place-bounds --write it", path.display());
        };
        let model = crate::world::default_perception_model();
        let sha = vigil_optics::stream::sha256_hex(&std::fs::read(&model).expect("the deployed model"));
        let problems = t.check(&sha, &aid_places(&crate::apartment::build().places));
        assert!(problems.is_empty(), "{}: {problems:?}", path.display());
        assert!(t.about.contains("simulat") && t.about.contains("commissioning"), "{}", t.about);
        // Out of sample: named, hashed recordings, none both fitted and held out.
        let named = |n: &NightRef| n.sha256.len() == 64 && !n.night.is_empty() && !n.commit.is_empty() && !n.command.is_empty();
        assert!(!t.fit_nights.is_empty() && !t.held_out_nights.is_empty() && t.fit_nights.iter().chain(&t.held_out_nights).all(named));
        let shared = shared_recordings(&t.fit_nights, &t.held_out_nights);
        assert!(shared.is_empty(), "fitted and held out: {shared:?}");
        let fit_nights: std::collections::BTreeSet<_> = t.fit_nights.iter().map(|n| n.night.as_str()).collect();
        assert!(t.held_out_nights.iter().all(|h| !fit_nights.contains(h.night.as_str())), "a night is both fitted and held out");
        // The same-scene nights are no held-out nights: none of them is one.
        assert!(t.same_scenes_nights.iter().all(named));
        assert!(shared_recordings(&t.same_scenes_nights, &t.held_out_nights).is_empty(), "a same-scene night is also held out");
        // Each bound is the fit nights' p99, and what it covers is recorded for
        // every split, at rest and where the care rule decides, exactly where
        // that split has frames there.
        for p in t.places.iter().chain(std::iter::once(&t.elsewhere)) {
            assert_eq!(p.bound_m, p.fit_p99_m, "{}: the bound is not the fit nights' p99", p.name);
            for c in [&p.held_out, &p.same_scenes, &p.getting_up_fit, &p.getting_up_held_out, &p.getting_up_same_scenes] {
                assert_eq!(c.covered.is_some(), c.frames > 0, "{}: {c:?}", p.name);
                assert_eq!(c.p99_m.is_some(), c.frames > 0, "{}: {c:?}", p.name);
                assert!(c.covered.is_none_or(|v| (0.0..=1.0).contains(&v)), "{}: {c:?}", p.name);
            }
        }
    }

    /// The deployed table, and its parking and bedside rows' places. The
    /// tests below take the places from the table, not from the layout, so
    /// they hold whether or not the layout still matches it.
    fn deployed() -> (PlaceBounds, [f32; 2], [f32; 2]) {
        let t = PlaceBounds::load(&PlaceBounds::path()).expect("the deployed table");
        let at = |name: &str| t.places.iter().find(|r| r.name == name).and_then(|r| r.at).unwrap_or_else(|| panic!("no row {name}"));
        let (parking, bedside) = (at(AID_PLACE_NAMES[0]), at(AID_PLACE_NAMES[1]));
        (t, parking, bedside)
    }

    /// The layout patch ahead: the walker's parking place moves 0.10 m (from
    /// (2.85, 1.15) to (2.95, 1.15)) before the table is measured again.
    /// `check` refuses the table. Commissioning drops the old parking row and
    /// runs the moved place on the elsewhere bound, uncorrected; both are
    /// listed, the layout's place first. The bedside row still holds.
    #[test]
    fn commissioning_drops_a_stale_row_and_runs_the_moved_place_on_the_elsewhere_bound() {
        let (t, parking, bedside) = deployed();
        let sha = t.model_sha256.clone();
        let moved = [parking[0] + 0.10, parking[1]];
        let places = [(AID_PLACE_NAMES[0], moved), (AID_PLACE_NAMES[1], bedside)];
        assert!(!t.check(&sha, &[moved, bedside]).is_empty(), "the stale table must not hold");
        let (kept, uncalibrated) = t.commissioning(&sha, &places, "apt-3").expect("the same model");
        let listed: Vec<(&str, [f32; 2], UncalibratedReason)> = uncalibrated.iter().map(|u| (u.place.as_str(), u.at, u.reason)).collect();
        assert_eq!(
            listed,
            [(AID_PLACE_NAMES[0], moved, UncalibratedReason::NoRow), (AID_PLACE_NAMES[0], parking, UncalibratedReason::RowDropped)]
        );
        assert!(uncalibrated.iter().all(|u| u.apartment_id == "apt-3"));
        let bedside_row = t.places.iter().find(|r| r.at == Some(bedside)).expect("the bedside row");
        assert_eq!(kept.places, vec![bedside_row.clone()]);
        assert_eq!(kept.elsewhere, t.elsewhere);
        let c = bedside_row.correction_m.unwrap_or([0.0, 0.0]);
        assert_eq!(kept.for_room("apt-3"), (vec![[bedside[0], bedside[1], bedside_row.bound_m, c[0], c[1]]], Some(t.elsewhere.bound_m)));
    }

    /// A dropped row never applies near its old place: the moved parking
    /// place lies 0.10 m from it, well inside `AID_PLACE_NEAR_M`, so the
    /// stale table would correct an estimate there by the old place's steady
    /// error and state its bound. Commissioned, the room node takes the
    /// estimate as it is, with the elsewhere bound (`RoomContext::corrected_aid`),
    /// at the moved place and at the old one.
    #[test]
    fn a_dropped_row_never_applies_to_a_place_near_it() {
        let (t, parking, bedside) = deployed();
        let apt = crate::apartment::build();
        let moved = [parking[0] + 0.10, parking[1]];
        assert!((moved[0] - parking[0]).hypot(moved[1] - parking[1]) < vigil_perception::AID_PLACE_NEAR_M);
        let room = |b: &PlaceBounds| {
            let mut r = vigil_perception::RoomContext::from_layout(&apt.layout, apt.places.standing_at_bed, apt.places.mattress_m);
            (r.aid_place_bounds, r.aid_elsewhere_bound_m) = b.for_room("apt-1");
            r
        };
        let row = room(&t).aid_place_at(moved).expect("the stale row matches the moved place");
        assert_eq!([row[0], row[1]], parking);
        let places = [(AID_PLACE_NAMES[0], moved), (AID_PLACE_NAMES[1], bedside)];
        let (kept, _) = t.commissioning(&t.model_sha256, &places, "apt-1").unwrap();
        let commissioned = room(&kept);
        for at in [moved, parking] {
            assert_eq!(commissioned.aid_place_at(at), None, "{at:?}");
            assert_eq!(commissioned.corrected_aid(at), (at, Some(t.elsewhere.bound_m)), "{at:?}");
        }
    }

    /// A table that holds is left as it is, with nothing uncalibrated: a
    /// commissioning run on it is a normal run.
    #[test]
    fn commissioning_on_a_table_that_holds_changes_nothing() {
        let (t, parking, bedside) = deployed();
        assert!(t.check(&t.model_sha256, &[parking, bedside]).is_empty());
        let places = [(AID_PLACE_NAMES[0], parking), (AID_PLACE_NAMES[1], bedside)];
        let (kept, uncalibrated) = t.commissioning(&t.model_sha256, &places, "apt-1").unwrap();
        assert_eq!(kept, t);
        assert!(uncalibrated.is_empty());
    }

    /// The model check stays: commissioning never makes a table measured
    /// with another model hold, whether or not its places still hold.
    #[test]
    fn commissioning_still_refuses_a_table_from_another_model() {
        let (t, parking, bedside) = deployed();
        let other = "0".repeat(64);
        for first in [parking, [parking[0] + 0.10, parking[1]]] {
            let err = t.commissioning(&other, &[(AID_PLACE_NAMES[0], first), (AID_PLACE_NAMES[1], bedside)], "apt-1").unwrap_err();
            assert_eq!(err, format!("measured with model {}, deployed is {other}", t.model_sha256));
            assert_eq!(t.check(&other, &[first, bedside])[0], err);
        }
    }

    /// The table names its place rows as `AID_PLACE_NAMES` names the layout's
    /// aid places, in `aid_places`' order.
    #[test]
    fn the_aid_place_names_are_the_tables() {
        let (t, _, _) = deployed();
        let names: Vec<&str> = t.places.iter().filter(|r| r.at.is_some()).map(|r| r.name.as_str()).collect();
        assert_eq!(names, AID_PLACE_NAMES);
        let p = crate::apartment::build().places;
        assert_eq!(named_aid_places(&p).map(|(_, at)| at), aid_places(&p));
    }

    /// The commissioning refusal's examples (vigil-contract
    /// `commissioning_refusal_cases`, written to commissioningRefusalCases.json
    /// for the web and tools/fixtures) spell their place names themselves:
    /// vigil-contract cannot read `AID_PLACES`, as this crate depends on it.
    /// This crate sees both, so it holds every name an example uses to an aid
    /// place's row name, or to an example's deliberately unknown name listed
    /// here; renaming an aid place cannot leave a stale name in them.
    #[test]
    fn every_place_the_refusal_examples_name_is_an_aid_place_or_a_listed_unknown() {
        // An example's deliberately unknown place names, each with its reason: none.
        const UNKNOWN: &[(&str, &str)] = &[];
        let rows: Vec<&str> = AID_PLACES.iter().map(|&(_, row)| row).collect();
        let mut named: Vec<(String, String)> = Vec::new();
        for case in vigil_contract::commissioning_refusal_cases() {
            // An entry no reader takes names no place.
            let Ok(entry) = serde_json::from_value::<vigil_contract::SiteFileEntry>(case.entry.clone()) else {
                assert!(!case.readable, "{}: marked readable, yet it does not read as a SiteFileEntry", case.name);
                continue;
            };
            named.extend(entry.uncalibrated_aid_places.into_iter().map(|u| (case.name.clone(), u.place)));
        }
        assert!(!named.is_empty(), "no example names a place");
        let stale: Vec<String> = named
            .iter()
            .filter(|(_, place)| !rows.contains(&place.as_str()) && !UNKNOWN.iter().any(|&(name, _)| name == place.as_str()))
            .map(|(case, place)| format!("{case}: {place:?}"))
            .collect();
        assert!(
            stale.is_empty(),
            "the refusal examples name places that are neither an aid place's row name in AID_PLACES {rows:?} nor a listed unknown: {}",
            stale.join("; ")
        );
    }

    /// The deployed table's places and elsewhere row.
    fn rows(t: &PlaceBounds) -> impl Iterator<Item = &PlaceBound> {
        t.places.iter().chain(std::iter::once(&t.elsewhere))
    }

    /// [D-30] What the deployed bounds claim, out of sample: at every place,
    /// the held-out nights (no frame shared with the fit nights) have frames
    /// there, and at least 99 % of their errors lie within the place's bound.
    /// It fails while the gap stands (docs/audit/2026-11-12/open.json, D-30).
    /// On the routine-window nights the bedside bound covers 31.9 %: the walker
    /// left at the standing point, 0.55 m away, is seen as one 4-cell piece
    /// whose estimate lies at the bedside place. Those nights have no frames
    /// at the parking place.
    #[test]
    #[ignore = "audit D-30: the place bounds do not yet cover 99 % of the held-out nights at every place"]
    fn audit_d_30_place_bounds_cover_99_percent_of_the_held_out_nights_at_every_place() {
        let t = PlaceBounds::load(&PlaceBounds::path()).expect("the deployed table");
        let short: Vec<String> = rows(&t).filter_map(|p| p.held_out.short_of(0.99).map(|why| format!("{} ({:.3} m): {why}", p.name, p.bound_m))).collect();
        assert!(short.is_empty(), "bounds the held-out nights do not back: {short:?}");
    }

    /// [D-30] The same where the care rule decides: at the held-out frames with
    /// the resident getting up beside the aid (robot_stream::getting_up_beside),
    /// at least 99 % of the errors lie within each place's bound, and there are
    /// such frames at every place. It fails while the gap stands: there the
    /// bedside bound covers 54.9 % of the held-out frames (73.8 % even on the
    /// fit nights), and the parking bound none of its 10 fit frames, with no
    /// held-out frames there. The person getting up changes what the camera
    /// sees of the walker.
    #[test]
    #[ignore = "audit D-30: the place bounds do not yet cover 99 % where the care rule decides"]
    fn audit_d_30_place_bounds_cover_99_percent_where_the_care_rule_decides() {
        let t = PlaceBounds::load(&PlaceBounds::path()).expect("the deployed table");
        let short: Vec<String> = rows(&t)
            .filter_map(|p| p.getting_up_held_out.short_of(0.99).map(|why| format!("{} ({:.3} m): held out {why}; fit nights {}", p.name, p.bound_m, p.getting_up_fit.describe())))
            .collect();
        assert!(short.is_empty(), "bounds the held-out nights do not back where the care rule decides: {short:?}");
    }

    /// D-30's gated rows on synthetic frames. A frame keeps its place's row
    /// only while its corrected estimate lies within the row's bound of the
    /// place (0.095 m off is within 0.10 m); a walker 0.35 m beyond, its raw
    /// estimate still at the place's row, and a frame the evidence sent
    /// elsewhere are the elsewhere row's. A place row covers by the corrected
    /// error against its bound; the elsewhere row by the raw error against
    /// the farther of its bound and the frame's fragment bound.
    #[test]
    fn a_gated_row_keeps_only_frames_whose_corrected_estimate_is_at_the_place() {
        let rows = [[2.95, 1.15, 0.09, 0.21, -0.05], [1.85, 1.9, 0.10, 0.17, -0.02]];
        let f = |raw: [f32; 2], aid: [f32; 2], row: usize, fragment_m: f32| RowFrame { error: [raw[0] - aid[0], raw[1] - aid[1]], raw, fragment_m, row, apart_m: None, up: false, at_rest: true };
        let bedside = [1.85, 1.9];
        let at_place = f([2.02, 1.88], bedside, 1, 0.9);
        let edge = f([2.02 + 0.095, 1.88], bedside, 1, 0.9);
        let beyond = f([2.37, 1.88], [2.20, 1.90], 1, 0.9);
        let fragment = f([2.40, 1.90], bedside, 2, 1.1);
        // At the place, but one of two regions 0.7 m apart: any of them may be the aid.
        let one_of_two = RowFrame { apart_m: Some(0.7), ..at_place };
        assert_eq!([&at_place, &edge, &beyond, &fragment, &one_of_two].map(|x| consistent_row(x, &rows)), [1, 1, 2, 2, 2]);
        assert_eq!(untrusted_floor_m(&one_of_two, 0.5), 0.7 + 0.5, "the other region's distance plus at least its elsewhere bound");
        assert_eq!(untrusted_floor_m(&fragment, 0.5), 1.1);
        assert_eq!(untrusted_floor_m(&RowFrame { fragment_m: 0.2, ..fragment }, 0.5), 0.5, "never under the elsewhere bound");
        let place = row_coverage(&[&at_place, &edge], [0.17, -0.02], 0.10, false);
        assert_eq!((place.frames, place.covered), (2, Some(1.0)));
        // Elsewhere: 0.17 + 0.37 m and 0.55 m raw errors against 0.5 m, floored at 0.9 and 1.1 m.
        let elsewhere = row_coverage(&[&beyond, &fragment], [0.0, 0.0], 0.5, true);
        assert_eq!(elsewhere.covered, Some(1.0));
        assert_eq!(row_coverage(&[&beyond, &fragment], [0.0, 0.0], 0.5, false).covered, Some(0.5), "without the floors the beyond frame (0.17 m) is within, the fragment (0.55 m) not");
    }

    /// The rule names the corrected places in `PLACE_KEYS` order and gives the
    /// bedside place's reason, corrected or not.
    #[test]
    fn the_rule_states_whether_the_bedside_place_is_corrected() {
        let parking = rule_text(&["parking"]);
        assert!(parking.contains("At a corrected place (parking),") && parking.contains("The bedside place is not corrected (robotsens-21, decision (iii))"), "{parking}");
        let both = rule_text(&["bedside", "parking"]);
        assert!(both.contains("At a corrected place (parking, bedside),") && both.contains("The bedside place is corrected") && !both.contains("not corrected"), "{both}");
        assert!(rule_text(&[]).contains("At a corrected place (none),"));
    }

    /// The deployed table states the rule its rows follow, so a regenerated
    /// table says whether its bedside place is corrected.
    #[test]
    fn the_deployed_table_states_the_rule_its_rows_follow() {
        let t = PlaceBounds::load(&PlaceBounds::path()).expect("the deployed table");
        assert_eq!(t.places.len(), PLACE_KEYS.len(), "one row per aid place");
        let corrected: Vec<&str> = PLACE_KEYS.iter().zip(&t.places).filter(|(_, p)| p.correction_m.is_some()).map(|(k, _)| *k).collect();
        assert_eq!(t.rule, rule_text_gated(&corrected, t.gate), "{}", PlaceBounds::path().display());
    }

    /// AidOutOfReach for the walker at its bedside place (truly 0.55 m from the
    /// standing point), on the 252 same-scene decisions Stage V reproduced at
    /// f08abbc (docs/results/aid_out_of_reach.md). Their raw centroid estimates
    /// take three positions, 11, 82 and 159 times (the outputs in
    /// docs/results/aid_out_of_reach/runs/repro-252-outputs.sha256). Each is
    /// placed as the room node places it (vigil-perception
    /// `RoomContext::corrected_aid`) and decided by the care rule (vigil-care
    /// `aid_may_be_out_of_reach`). With the bedside row uncorrected
    /// (robotsens-21's table) all 252 alert; corrected (C1, the final-both
    /// table's row) none does.
    #[test]
    fn the_bedside_walker_is_in_reach_once_the_bedside_place_is_corrected() {
        let apt = crate::apartment::build();
        let stand = apt.places.standing_at_bed;
        let cfg = crate::demo_home::care_config("resident-1", true, &apt);
        let truly = (apt.places.aid_bedside[0] - stand[0]).hypot(apt.places.aid_bedside[1] - stand[1]);
        assert!(truly <= cfg.aid_reach_m, "the bedside place is in reach: {truly} m");
        let raw: [([f32; 2], usize); 3] = [([1.987_015_5, 1.915_777_8], 11), ([2.005_245_7, 1.878_113_4], 82), ([2.034_021, 1.839_211], 159)];
        let parking = [2.85, 1.15, 0.333_996_24, 0.277_680_5, 0.003_217_838];
        let bedside = [("uncorrected", [1.85, 1.9, 0.396_943_4, 0.0, 0.0]), ("corrected", [1.85, 1.9, 0.220_936_8, 0.180_751_49, -0.046_118_59])];
        let alerts: Vec<usize> = bedside
            .iter()
            .map(|(_, row)| {
                let mut room = vigil_perception::RoomContext::from_layout(&apt.layout, stand, apt.places.mattress_m);
                room.aid_place_bounds = vec![parking, *row];
                room.aid_elsewhere_bound_m = Some(0.700_217_96);
                raw.iter()
                    .filter(|(p, _)| {
                        let (est, bound) = room.corrected_aid(*p);
                        vigil_care::rules::aid_may_be_out_of_reach(&cfg, (est[0] - stand[0]).hypot(est[1] - stand[1]), bound)
                    })
                    .map(|(_, n)| n)
                    .sum()
            })
            .collect();
        assert_eq!(alerts, vec![252, 0], "false alerts of 252 with the bedside {bedside:?}");
    }

    /// K2's places (D-30's rule 2): a table's places are the aid places, in
    /// `AID_PLACES`' order, and with the standing point's row that point last,
    /// at the layout's `standing_at_bed`. The standing point lies within the
    /// radius of the bedside place, so the precedence decides between them.
    #[test]
    fn the_table_places_are_the_aid_places_then_with_k2_the_standing_point() {
        let p = crate::apartment::build().places;
        let aid: Vec<_> = AID_PLACES.iter().zip(aid_places(&p)).map(|(&(k, n), at)| (k, n, at)).collect();
        assert_eq!(table_places(&p, false), aid, "without the row: the aid places");
        assert_eq!(table_keys(false), PLACE_KEYS.to_vec(), "the keys without the row");
        let mut with = aid.clone();
        with.push(("standing", "the standing point", p.standing_at_bed));
        assert_eq!(table_places(&p, true), with, "with the row: the standing point last");
        assert_eq!(table_keys(true), vec!["parking", "bedside", "standing"], "the keys with the row");
        let d = (p.standing_at_bed[0] - p.aid_bedside[0]).hypot(p.standing_at_bed[1] - p.aid_bedside[1]);
        assert!(d < vigil_perception::AID_PLACE_NEAR_M, "the standing point {d} m from the bedside place");
    }

    /// K2's row through the TABLE command's own steps, on synthetic frames:
    /// each frame takes the row of the nearest place within the radius
    /// (`place_frames::place_of`, as `row_frames` does), an exact tie the
    /// place first in the table, so the bedside place's; `errors_by_row` and
    /// `rows_to_fit` give each row its frames; `fit_rows` fits the standing
    /// row by the one rule (corrected with `--correct standing`: the mean
    /// error, and the p99 of what it leaves). The table written from it gives
    /// the room node (`for_room`, `RoomContext::aid_place_at`) the same row
    /// for every frame, the tie included.
    #[test]
    fn the_standing_row_is_fitted_by_the_table_rule_and_given_as_the_room_node_gives_it() {
        let mut p = crate::apartment::build().places;
        // A bedside place and a standing point 0.5 m apart, so that their midpoint ties exactly.
        (p.aid_bedside, p.standing_at_bed) = ([1.5, 2.0], [1.0, 2.0]);
        let tp = table_places(&p, true);
        let places: Vec<(&str, [f32; 2])> = tp.iter().map(|x| (x.1, x.2)).collect();
        let at: Vec<[f32; 2]> = places.iter().map(|x| x.1).collect();
        let near = vigil_perception::AID_PLACE_NEAR_M;
        let tie = [1.25, 2.0];
        // (raw estimate, error, up): three at the standing point, the tie, one nearer the standing point, one at parking, one elsewhere.
        let frames: Vec<RowFrame> = [
            ([1.0, 2.1], [0.25, 0.0], true),
            ([0.9, 2.0], [0.5, 0.0], false),
            ([1.0, 1.9], [0.75, 0.0], false),
            (tie, [0.1, 0.0], false),
            ([1.2, 2.0], [0.4, 0.0], true),
            (p.walker_start, [0.2, 0.0], false),
            ([4.0, 0.5], [0.3, 0.0], false),
        ]
        .into_iter()
        .map(|(raw, error, up)| RowFrame { error, raw, fragment_m: 0.0, row: crate::place_frames::place_of(raw, &at, near), apart_m: None, up, at_rest: true })
        .collect();
        let row_of: Vec<usize> = frames.iter().map(|f| f.row).collect();
        assert_eq!(row_of, vec![2, 2, 2, 1, 2, 0, 3], "standing x3, the tie to the bedside place (first), the nearer, parking, elsewhere");
        let split = |up| errors_by_row(&frames, places.len(), up);
        let fit = (split(false), split(true));
        assert_eq!(fit.1[2], vec![[0.25, 0.0], [0.4, 0.0]], "the up frames only");
        let none: SplitErrors = (vec![Vec::new(); 4], vec![Vec::new(); 4]);
        let keys = table_keys(true);
        let rows = rows_to_fit(&places, &keys, &["standing"], &fit, &none, &none);
        let named: Vec<(&str, Option<[f32; 2]>, bool)> = rows.iter().map(|r| (r.name, r.at, r.corrected)).collect();
        assert_eq!(
            named,
            [(AID_PLACE_NAMES[0], Some(p.walker_start), false), (AID_PLACE_NAMES[1], Some([1.5, 2.0]), false), ("the standing point", Some([1.0, 2.0]), true), ("elsewhere", None, false)],
            "--correct standing corrects that row alone"
        );
        let fitted = fit_rows(&rows).expect("every row has fit frames");
        let standing = &fitted[2];
        assert_eq!(standing.fit_frames, 4);
        let mean = crate::robot_stream::mean_error(&fit.0[2]);
        assert_eq!(standing.correction_m, Some(mean), "the mean error");
        let left = crate::robot_stream::quantile(&crate::robot_stream::residuals(&fit.0[2], mean), 0.99).expect("frames");
        assert_eq!(standing.bound_m, left, "the p99 of what the correction leaves");
        let plain = rows_to_fit(&places, &keys, &[], &fit, &none, &none);
        let unfixed = fit_rows(&plain).expect("every row has fit frames");
        assert_eq!((unfixed[2].correction_m, unfixed[2].bound_m), (None, 0.75), "uncorrected: the p99 of the raw errors");
        assert_eq!((fitted[1].fit_frames, fitted[1].bound_m), (1, 0.1), "the tie's frame is the bedside place's");
        // The room node, given the table, gives each frame the same row.
        let mut fitted = fitted;
        let elsewhere = fitted.pop().expect("the elsewhere row");
        let t = PlaceBounds {
            about: String::new(),
            model_sha256: String::new(),
            places: fitted,
            elsewhere,
            fit_nights: Vec::new(),
            held_out_nights: Vec::new(),
            same_scenes_nights: Vec::new(),
            rule: rule_text_for(&["standing"], None, true, false),
            generator: String::new(),
            gate: None,
            rooms: Vec::new(),
        };
        assert!(t.has_standing_row());
        let apt = crate::apartment::build();
        let mut room = vigil_perception::RoomContext::from_layout(&apt.layout, p.standing_at_bed, apt.places.mattress_m);
        (room.aid_place_bounds, room.aid_elsewhere_bound_m) = t.for_room("apt-1");
        assert_eq!(room.aid_place_bounds.len(), 3);
        for f in &frames {
            let given = room.aid_place_at(f.raw).map_or(3, |q| room.aid_place_bounds.iter().position(|r| *r == q).expect("a row"));
            assert_eq!(given, f.row, "the room node's row for {:?}", f.raw);
        }
    }

    /// A table with the standing point's row is held to that place too
    /// (`held_places`): it holds where the layout's standing point is, and
    /// fails, or loses that row at commissioning, when the point moved. A
    /// table without it is held to the aid places alone, as before. Held to
    /// the aid places alone, a table with the row would fail.
    #[test]
    fn a_table_with_the_standing_row_is_held_to_the_standing_point() {
        let p = crate::apartment::build().places;
        let (t, _, bedside) = deployed();
        let sha = t.model_sha256.clone();
        assert!(!t.has_standing_row());
        assert_eq!(t.held_places(&p), named_aid_places(&p).to_vec(), "the deployed table: the aid places");
        let mut k2 = t.clone();
        let mut row = k2.places.iter().find(|r| r.at == Some(bedside)).expect("the bedside row").clone();
        (row.name, row.at) = (STANDING_PLACE.1.into(), Some(p.standing_at_bed));
        k2.places.push(row);
        assert!(k2.has_standing_row(), "the table with the row has it");
        let held = k2.held_places(&p);
        assert_eq!(held.last(), Some(&("the standing point", p.standing_at_bed)), "held to the standing point too");
        let at = |h: &[(&str, [f32; 2])]| h.iter().map(|x| x.1).collect::<Vec<_>>();
        assert!(k2.check(&sha, &at(&held)).is_empty(), "{:?}", k2.check(&sha, &at(&held)));
        assert!(!k2.check(&sha, &aid_places(&p)).is_empty(), "held to the aid places alone it fails");
        let (kept, uncalibrated) = k2.commissioning(&sha, &held, "apt-1").expect("the same model");
        assert_eq!((kept.places.len(), uncalibrated.len()), (3, 0), "{uncalibrated:?}");
        let mut moved = p;
        moved.standing_at_bed[0] += 0.10;
        let held = k2.held_places(&moved);
        assert!(!k2.check(&sha, &at(&held)).is_empty(), "the standing point moved: the table does not hold");
        let (kept, uncalibrated) = k2.commissioning(&sha, &held, "apt-1").expect("the same model");
        assert!(!kept.has_standing_row(), "the stale standing row is dropped");
        let listed: Vec<(&str, UncalibratedReason)> = uncalibrated.iter().map(|u| (u.place.as_str(), u.reason)).collect();
        assert_eq!(listed, [("the standing point", UncalibratedReason::NoRow), ("the standing point", UncalibratedReason::RowDropped)]);
    }

    /// The table's rule names the standing point, and how a raw estimate
    /// near more than one place is given one, only for a table with its row;
    /// without it, the text is `rule_text_gated`'s (the deployed table's
    /// `rule`, `the_deployed_table_states_the_rule_its_rows_follow`), and
    /// `standing` is not a place it corrects.
    #[test]
    fn the_rule_names_the_standing_point_only_with_its_row() {
        let without = rule_text_for(&["parking", "bedside", "standing"], None, false, false);
        assert!(without.contains("At a corrected place (parking, bedside),") && !without.contains("standing point (the room's"), "without the row: no standing sentence: {without}");
        assert!(without.contains("inherits it (the held-out row's coverage)."), "without the row: the inherited coverage: {without}");
        assert_eq!(without, rule_text_gated(&["parking", "bedside"], None), "without the row: rule_text_gated's text");
        let with = rule_text_for(&["standing", "parking"], None, true, false);
        assert!(with.contains("At a corrected place (parking, standing),"), "with the row: standing corrected: {with}");
        assert!(with.contains("an estimate within 0.6 m of more than one place takes the nearest one's row, and an exact tie the place listed first in this table."), "with the row: the precedence: {with}");
        assert!(!with.contains("inherits it"), "with the row: not the inherited coverage: {with}");
        let gate = Some(Gate { min_cells: 6, person_gap_px: 0.0 });
        let gated = rule_text_for(&[], gate, true, false);
        assert!(gated.contains("D-30's rule 2, K2") && gated.contains("At a corrected place (none),"), "gated, with the row: {gated}");
        assert_eq!(rule_text_for(&[], gate, false, false), rule_text_gated(&[], gate), "gated, without the row: rule_text_gated's text");
    }

    /// K1's rest test on a run's track (`rest_by_window`), at 5 Hz: each frame
    /// judged on the run's `CONFIRM_FRAMES` frames before it (vigil-perception
    /// `walker_at_rest`: each within 0.2 m/s times their span of its own
    /// estimate). The run's first 5 frames are not at rest (too few before
    /// them); a still walker then is. A frame with no estimate is not, nor any
    /// whose window holds it. A walker setting off at 0.6 m/s is at rest one
    /// frame more (0.12 m from the still ones), then not; once it stops, again
    /// when its window is within 0.2 m.
    #[test]
    fn the_rest_test_judges_each_frame_on_the_run_s_frames_before_it() {
        let t = |k: usize| k as f32 * 0.2;
        let x = |k: usize| match k {
            0..=15 => 1.0,
            16..=21 => 1.0 + 0.12 * (k - 15) as f32,
            _ => 1.0 + 0.12 * 6.0,
        };
        let track: Vec<(f32, Option<[f32; 2]>)> = (0..30).map(|k| (t(k), (k != 8).then_some([x(k), 2.0]))).collect();
        let at_rest: Vec<usize> = rest_by_window(&track).iter().enumerate().filter(|(_, r)| **r).map(|(k, _)| k).collect();
        assert_eq!(at_rest, [5, 6, 7, 14, 15, 16, 25, 26, 27, 28, 29], "still from 0, no estimate at 8, setting off at 16, stopped at 21");
        assert_eq!(vigil_perception::state::CONFIRM_FRAMES, 5, "the window this test is written for");
        assert!(rest_by_window(&[]).is_empty());
    }

    /// K2.4 (rule 2's readings, sha256 16bcf11c): what each row covers is
    /// counted on the frames the room node gives it, against the bound it
    /// states then, the standing point's row included. On synthetic frames of
    /// a table with parking, bedside and standing-point rows: with K1
    /// (`--place-rows-at-rest`), a frame whose estimate lies at the standing
    /// point keeps that row only for a walker at rest there and as the
    /// frame's one region; the moving one, one of two regions, and one whose
    /// corrected estimate lies beyond the row's bound and is not at rest, are
    /// the elsewhere row's. Without K1, ungated, the last is the standing
    /// row's by its evidence; gated, elsewhere (`consistent_row`). Ungated,
    /// elsewhere covers by the raw error against the elsewhere bound, widened
    /// by the other region's distance with two (`ungated_floor_m`); gated, by
    /// `untrusted_floor_m` as before.
    #[test]
    fn each_row_is_counted_on_the_frames_the_room_node_gives_it_with_k1() {
        let rows = [[2.95, 1.15, 0.30, 0.0, 0.0], [1.85, 1.90, 0.20, 0.10, 0.0], [1.40, 1.60, 0.15, 0.05, 0.0]];
        let f = |raw: [f32; 2], error: [f32; 2], row: usize, apart_m: Option<f32>, at_rest: bool| RowFrame { error, raw, fragment_m: 0.9, row, apart_m, up: false, at_rest };
        let still = f([1.45, 1.6], [0.08, 0.0], 2, None, true);
        let moving = f([1.45, 1.6], [0.25, 0.0], 2, None, false);
        let one_of_two = f([1.45, 1.6], [0.9, 0.0], 2, Some(0.5), true);
        // 0.30 m from the standing point, inside the radius; corrected, 0.25 m off, beyond its 0.15 m.
        let beyond = f([1.70, 1.6], [0.10, 0.0], 2, None, false);
        let bedside = f([1.95, 1.9], [0.12, 0.0], 1, None, true);
        let away = f([4.0, 0.5], [0.75, 0.0], 3, None, false);
        let all = [still, moving, one_of_two, beyond, bedside, away];
        let given = |gated: bool, at_rest: bool| all.iter().map(|x| given_row(x, &rows, gated, at_rest)).collect::<Vec<_>>();
        assert_eq!(given(false, true), [2, 3, 3, 3, 1, 3], "K1: the standing row for the walker at rest there, alone");
        assert_eq!(given(false, false), [2, 2, 3, 2, 1, 3], "ungated, no K1: by its evidence, one region only");
        assert_eq!(given(true, false), [2, 2, 3, 3, 1, 3], "gated, no K1: consistent_row");
        assert_eq!(given(true, false), all.iter().map(|x| consistent_row(x, &rows)).collect::<Vec<_>>(), "gated, no K1: consistent_row's rows");
        assert_eq!(given(true, true), [2, 3, 3, 3, 1, 3], "gated with K1");
        let e = 0.70;
        assert_eq!(ungated_floor_m(&one_of_two, e), 0.5 + e, "two regions: the other's distance plus the elsewhere bound");
        assert_eq!(ungated_floor_m(&moving, e), e, "one region: the elsewhere bound, no fragment bound ungated");
        assert_eq!(untrusted_floor_m(&moving, e), 0.9, "gated: its fragment bound");
        let cover = |row: usize, bound: f32, correction: [f32; 2], gated: bool, at_rest: bool| {
            let to: Vec<&RowFrame> = all.iter().filter(|x| given_row(x, &rows, gated, at_rest) == row).collect();
            let c = given_coverage(&to, correction, bound, row == rows.len(), gated);
            (c.frames, c.covered)
        };
        assert_eq!(cover(2, 0.15, [0.05, 0.0], false, true), (1, Some(1.0)), "K1: the standing row, 0.03 m off after its correction");
        assert_eq!(cover(2, 0.15, [0.05, 0.0], false, false), (3, Some(2.0 / 3.0)), "no K1: the moving walker too, 0.20 m off, and the one beyond, 0.05 m");
        assert_eq!(cover(3, e, [0.0, 0.0], false, true), (4, Some(0.75)), "K1 elsewhere: 0.25 m within 0.70, 0.9 within 0.5 + 0.70, 0.10 within, 0.75 not");
        assert_eq!(cover(1, 0.20, [0.10, 0.0], false, true), (1, Some(1.0)), "the bedside row");
        let gated_elsewhere: Vec<&RowFrame> = [&moving, &away].into_iter().collect();
        assert_eq!(given_coverage(&gated_elsewhere, [0.0, 0.0], e, true, true), row_coverage(&gated_elsewhere, [0.0, 0.0], e, true), "gated: row_coverage's count");
        assert_eq!(given_coverage(&gated_elsewhere, [0.0, 0.0], e, true, true).covered, Some(1.0), "gated: 0.75 m within the 0.9 m fragment bound");
        assert_eq!(given_coverage(&gated_elsewhere, [0.0, 0.0], e, true, false).covered, Some(0.5), "ungated: 0.75 m beyond the 0.70 m elsewhere bound");
    }

    /// With K1's count (`rows_at_rest`), the rule says how the recorded
    /// coverage is counted, after the text without it; without it, the text
    /// is as before, gated or not, with the standing row or not.
    #[test]
    fn the_rule_says_the_coverage_is_counted_with_k1_only_with_it() {
        let gate = Some(Gate { min_cells: 6, person_gap_px: 0.0 });
        for (g, standing) in [(None, false), (None, true), (gate, false), (gate, true)] {
            let (off, on) = (rule_text_for(&["parking", "bedside"], g, standing, false), rule_text_for(&["parking", "bedside"], g, standing, true));
            assert!(!off.contains("K1"), "without K1: {off}");
            assert_ne!(on, off, "with K1, a sentence more");
            let added = on.strip_prefix(off.as_str()).unwrap_or_else(|| panic!("with K1, the text without it first: {on}"));
            assert!(added.starts_with(" Each row's recorded coverage is counted on the frames the room node gives it with a place's row only for a walker at rest (D-30's rule 2, K1): each of the room node's last 5 walker estimates within 0.2 m/s"), "{added}");
            assert_eq!(added.contains("or one with several walker regions"), g.is_none(), "ungated, several regions are elsewhere too: {added}");
        }
    }

    /// The rows the room node took before room rows existed: `for_room`'s body as it was, the
    /// shared rows alone, whatever the room.
    fn shared_rows(t: &PlaceBounds) -> (Vec<[f32; 5]>, Option<f32>) {
        let place = |p: &PlaceBound| {
            let c = p.correction_m.unwrap_or([0.0, 0.0]);
            p.at.map(|a| [a[0], a[1], p.bound_m, c[0], c[1]])
        };
        (t.places.iter().filter_map(place).collect(), Some(t.elsewhere.bound_m))
    }

    /// A night-spot row for `apartment_id` at `at`, from the deployed bedside row's numbers.
    fn room_row(t: &PlaceBounds, apartment_id: &str, at: Option<[f32; 2]>) -> RoomRows {
        let mut row = t.places[1].clone();
        (row.name, row.at, row.correction_m, row.bound_m) = (NIGHT_SPOT.1.into(), at, Some([-0.1, -0.2]), 0.05);
        RoomRows { apartment_id: apartment_id.into(), places: vec![row], fit_nights: Vec::new(), rule: night_spot_rule(), generator: String::new() }
    }

    /// N is off by default (D-30's rule 3): the deployed table has no room rows, writes
    /// exactly its file's fields (the rooms field is left out when empty, so a table without
    /// room rows is written as before), gives every apartment's room node the rows it gave
    /// before, and is held to every room unchanged. (Not its file's bytes: serde_json's
    /// default float parser can read a decimal 1 ulp off, so a coverage share read and
    /// written again may end in another last digit, before this row as after it.)
    #[test]
    fn without_room_rows_every_room_gets_the_rows_it_got_before() {
        let (t, _, _) = deployed();
        assert!(t.rooms.is_empty(), "the deployed table has no room rows");
        let keys = |v: &serde_json::Value| v.as_object().expect("an object").keys().cloned().collect::<Vec<String>>();
        let file: serde_json::Value = serde_json::from_slice(&std::fs::read(PlaceBounds::path()).unwrap()).unwrap();
        let written = serde_json::to_value(&t).unwrap();
        assert_eq!(keys(&written), keys(&file), "the fields its file has");
        assert!(!keys(&written).iter().any(|k| k == "rooms"), "no rooms field");
        let p = crate::apartment::build().places;
        for n in 1..=8 {
            let id = format!("apt-{n}");
            assert_eq!(t.for_room(&id), shared_rows(&t), "{id}");
            assert_eq!(t.hold_rooms(&id, &aid_places(&p), p.standing_at_bed), (t.clone(), Vec::new()), "{id}");
        }
    }

    /// A room's own rows go to that room alone, after the shared rows, and every other room
    /// gets the shared rows as before. The room node gives the nearest row and, on an exact
    /// tie, the first: a shared row. With a bedside place and a night spot 0.5 m apart
    /// (binary-exact), their midpoint takes the bedside row, a point nearer the spot the spot's.
    #[test]
    fn a_room_s_own_rows_come_after_the_shared_ones_in_its_room_alone() {
        let (mut t, _, _) = deployed();
        t.places[1].at = Some([1.5, 2.0]);
        let spot = [1.0, 2.0];
        t.rooms = vec![room_row(&t, "apt-5", Some(spot))];
        let (rows, elsewhere) = t.for_room("apt-5");
        let (shared, shared_elsewhere) = shared_rows(&t);
        assert_eq!(elsewhere, shared_elsewhere);
        assert_eq!(rows[..shared.len()], shared[..], "the shared rows first");
        assert_eq!(rows[shared.len()..], [[1.0, 2.0, 0.05, -0.1, -0.2]], "then the room's own");
        for id in ["apt-1", "apt-4", "apt-6", "apt-50", ""] {
            assert_eq!(t.for_room(id), shared_rows(&t), "{id:?}: the shared rows alone");
        }
        let apt = crate::apartment::build();
        let mut room = vigil_perception::RoomContext::from_layout(&apt.layout, apt.places.standing_at_bed, apt.places.mattress_m);
        (room.aid_place_bounds, room.aid_elsewhere_bound_m) = t.for_room("apt-5");
        let bedside_row = rows[1];
        assert_eq!(room.aid_place_at([1.25, 2.0]), Some(bedside_row), "the exact tie: the shared row");
        assert_eq!(room.aid_place_at([1.2, 2.0]), Some(rows[shared.len()]), "nearer the spot: its row");
    }

    /// `hold_rooms` keeps a room's row whose place is nearest the room's standing point
    /// among its aid places and that point (within 0.6 m), and drops, listing them, a row at
    /// the bedside place, one tied exactly between the bedside place and the standing point
    /// (the tie goes to the aid place), one farther than 0.6 m from every place, and one with
    /// no place (listed at the standing point). Another room's rows are left as they are.
    #[test]
    fn a_room_s_row_is_held_to_its_room_s_standing_point() {
        let (t, _, _) = deployed();
        let (aid, standing) = ([[2.95, 1.15], [1.5, 2.0]], [1.0, 2.0]);
        let keep = [1.0, 1.6];
        assert!(nearest_is_standing(keep, &aid, standing));
        let tie = [1.25, 2.0];
        let far = [1.0, 2.7];
        for (p, why) in [(aid[1], "at the bedside place"), (tie, "the tie"), (far, "0.7 m from the standing point"), (aid[0], "at parking")] {
            assert!(!nearest_is_standing(p, &aid, standing), "{why}");
        }
        let mut n = t.clone();
        let mut mine = room_row(&t, "apt-1", Some(keep));
        for at in [Some(aid[1]), Some(tie), Some(far), None] {
            mine.places.push(room_row(&t, "apt-1", at).places.remove(0));
        }
        n.rooms = vec![mine.clone(), room_row(&t, "apt-2", Some(aid[1]))];
        let (held, dropped) = n.hold_rooms("apt-1", &aid, standing);
        assert_eq!(held.rooms[0].places, mine.places[..1], "the row nearest the standing point is kept");
        assert_eq!(held.rooms[1], n.rooms[1], "another room's rows are left as they are");
        let listed: Vec<(&str, &str, [f32; 2], UncalibratedReason)> = dropped.iter().map(|u| (u.apartment_id.as_str(), u.place.as_str(), u.at, u.reason)).collect();
        let d = |at| ("apt-1", NIGHT_SPOT.1, at, UncalibratedReason::RowDropped);
        assert_eq!(listed, [d(aid[1]), d(tie), d(far), d(standing)]);
        let (_, dropped) = n.hold_rooms("apt-2", &aid, standing);
        assert_eq!(dropped.len(), 1, "apt-2's own row at the bedside place is dropped for apt-2");
        assert_eq!(n.hold_rooms("apt-3", &aid, standing), (n.clone(), Vec::new()), "a room with no rows of its own: unchanged");
    }

    /// The walker's truth through the window (`still_through_window`) and the night spot
    /// (`night_spot`): a frame is still only after the run's first 5 frames, with each of the 5
    /// before within 1 mm of it; a frame with no truth breaks the window, and a walker moving
    /// 5 mm a frame is never still; the spot is the mean of the still frames nearest the
    /// standing point, the bedside frames left out.
    #[test]
    fn the_night_spot_is_the_mean_of_the_still_frames_nearest_the_standing_point() {
        let (aid, standing) = ([[2.95, 1.15], [1.5, 2.0]], [1.0, 2.0]);
        let (a, b) = ([1.0f32, 1.6], [1.1f32, 1.7]);
        let mut truth: Vec<Option<[f32; 2]>> = Vec::new();
        truth.extend((0..10).map(|_| Some(a)));
        truth.push(None);
        truth.extend((11..18).map(|_| Some(b)));
        truth.extend((18..25).map(|_| Some(aid[1])));
        truth.extend((25..32).map(|k| Some([a[0], a[1] + 0.005 * (k - 25) as f32])));
        let still: Vec<usize> = still_through_window(&truth).iter().enumerate().filter(|x| *x.1).map(|x| x.0).collect();
        assert_eq!(still, [5, 6, 7, 8, 9, 16, 17, 23, 24]);
        let (spot, n) = night_spot(&truth, &aid, standing).expect("a spot");
        assert_eq!(n, 7, "5 at a, 2 at b; the bedside frames are not nearest the standing point");
        let mean = |c: usize| ((5.0 * f64::from(a[c]) + 2.0 * f64::from(b[c])) / 7.0) as f32;
        assert!((spot[0] - mean(0)).abs() <= 1e-6 && (spot[1] - mean(1)).abs() <= 1e-6, "{spot:?}");
        let shifted: Vec<_> = truth.iter().map(|t| t.map(|p| [p[0], p[1] + 1e-3 * 0.5])).collect();
        assert_eq!(still_through_window(&shifted), still_through_window(&truth), "moved alike, the same frames");
        let jitter: Vec<_> = (0..12).map(|k| Some([1.0, 1.6 + if k % 2 == 0 { 0.0 } else { 0.002 }])).collect();
        assert!(still_through_window(&jitter).iter().all(|s| !s), "a 2 mm wobble is not still");
        assert_eq!(night_spot(&truth[18..25], &aid, standing), None, "at the bedside place only: no spot");
    }

    /// The night spot's row (`fit_night_spot`) is the TABLE command's corrected row on the
    /// frames whose row is the spot's: the mean error, and the p99 of what it leaves; no
    /// held-out or same-scene frames. Under 50 such frames it is refused, with the count.
    #[test]
    fn the_night_spot_row_is_fitted_by_the_table_rule_on_fifty_frames_or_more() {
        let spot = [1.3, 1.55];
        let frame = |row: usize, k: usize| RowFrame { error: [0.1 + 0.001 * k as f32, -0.2], raw: spot, fragment_m: 0.0, row, apart_m: None, up: k % 10 == 0, at_rest: true };
        let mut frames: Vec<RowFrame> = (0..60).map(|k| frame(2, k)).collect();
        frames.extend((0..7).map(|k| frame(k % 2, 100 + k)));
        frames.push(frame(3, 200));
        let row = fit_night_spot(spot, &frames, 2).expect("60 fit frames");
        let fit: Vec<[f32; 2]> = frames.iter().filter(|f| f.row == 2).map(|f| f.error).collect();
        let mean = crate::robot_stream::mean_error(&fit);
        let bound = crate::robot_stream::quantile(&crate::robot_stream::residuals(&fit, mean), 0.99).unwrap();
        assert_eq!((row.name.as_str(), row.at, row.correction_m, row.bound_m, row.fit_frames), (NIGHT_SPOT.1, Some(spot), Some(mean), bound, 60));
        assert_eq!((row.held_out.frames, row.same_scenes.frames, row.getting_up_fit.frames), (0, 0, 6));
        let few: Vec<RowFrame> = frames.iter().filter(|f| f.row != 2).copied().chain((0..49).map(|k| frame(2, k))).collect();
        assert_eq!(fit_night_spot(spot, &few, 2), Err("49 fit frames at the night spot, under 50".into()));
    }

    /// A table with room rows reads back as written, and the rule names how its rows were set.
    #[test]
    fn a_table_with_room_rows_reads_back_as_written() {
        let (mut t, _, _) = deployed();
        t.rooms = vec![room_row(&t, "apt-1", Some([1.3, 1.55]))];
        let back: PlaceBounds = serde_json::from_slice(&serde_json::to_vec_pretty(&t).unwrap()).unwrap();
        assert_eq!(back, t);
        let rule = night_spot_rule();
        assert!(rule.starts_with("D-30's rule 3, candidate N: ") && rule.contains("5 frames before") && rule.contains("fewer than 50"), "{rule}");
    }
}
