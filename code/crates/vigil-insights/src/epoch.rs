//! Room node, step 1: the product's outputs folded into 30 s epochs.
//!
//! Inputs, all product outputs (never the simulator's truth):
//! - every camera perception frame (vigil-perception through the room node):
//!   the resident's debounced state, the tracked people with their roles and
//!   14 keypoints, the resident's floor position;
//! - every breathing estimate of the ceiling radar (vigil-radar).
//!
//! Per epoch: where the resident was (majority of the frames' states), how
//! often their body moved between consecutive frames, whether staff were
//! seen, and the median breathing estimate.
//!
//! Body movement is the median displacement of the resident's keypoints
//! between consecutive frames of the same track, counting only keypoints
//! the network is confident about in both. A frame pair moves when that
//! median exceeds `movement_px`.

use crate::clock::NightWindow;
use vigil_contract::{ActivityEpoch, EpochPlace, PerceivedPerson, PerceptionFrame, Zone, ZoneKind, P2};
use vigil_core::state::{BreathingFlag, PersonState, Role};

/// Epoch-building parameters.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct EpochConfig {
    /// Median keypoint displacement between consecutive frames above which
    /// the body moved, pixels [M]: 9x the 99th percentile (0.11 px) of the
    /// INT8 model's frame-to-frame keypoint jitter on a still resident lying
    /// in bed (the model's perception of the earlier showcase night,
    /// fixtures/recordings/hil/night_bed_exit.json.gz: 1,314 still frame
    /// pairs, 5 Hz camera); moving frame pairs reach 4.4 px at the 90th
    /// percentile.
    pub movement_px: f32,
    /// Keypoints count only above this confidence in both frames [D].
    pub min_keypoint_conf: f32,
    /// Fewest common confident keypoints for a displacement [D].
    pub min_keypoints: usize,
    /// A resident who vanishes within this distance of a door out of the
    /// apartment (its exit zone) left it, metres [D: the perception's own bathroom
    /// door distance is of the same order].
    pub exit_zone_m: f32,
    /// Walked distance is summed over chords of the perceived track this
    /// long, seconds [M]: on the earlier showcase night
    /// (fixtures/recordings/hil/night_bed_exit.json.gz; 3 walking runs,
    /// 15.8 s perceived walking) the true path was 5.26 m; per-frame steps
    /// gave 16.3 m (+210 %, track noise), 1 s chords 6.67 m (+27 %), 2 s
    /// chords 6.09 m (+16 %). To be re-checked on the validation nights.
    pub chord_s: f64,
    /// A chord implying more than this speed is a track jump, not walking,
    /// m/s [D: well above frail-gait speeds of 0.3-0.8 m/s].
    pub max_walk_speed_m_s: f32,
    /// Longest frame gap still counted as continuous walking, s [D: 2.5
    /// frame periods of the 5 Hz camera].
    pub max_frame_gap_s: f64,
}

impl Default for EpochConfig {
    fn default() -> Self {
        EpochConfig {
            movement_px: 1.0,
            min_keypoint_conf: 0.5,
            min_keypoints: 4,
            exit_zone_m: 0.8,
            chord_s: 2.0,
            max_walk_speed_m_s: 1.5,
            max_frame_gap_s: 0.5,
        }
    }
}

/// One epoch's features (the sleep model adds whether it was asleep).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct EpochFeatures {
    pub index: usize,
    pub start_s: f64,
    pub place: EpochPlace,
    pub frames: u16,
    pub movement: u16,
    pub carer: bool,
    pub breathing_bpm: Option<f32>,
    pub walked_m: f32,
    pub walking_s: f32,
    pub aid_walking_s: f32,
    pub sit_to_stand: u16,
    pub radar_motion: u16,
}

/// The features of epochs as the room node reported them (its
/// `ActivityEpoch`s), in order: what a sleep model scores and is fitted on.
pub fn features_of(epochs: &[ActivityEpoch]) -> Vec<EpochFeatures> {
    epochs
        .iter()
        .enumerate()
        .map(|(i, e)| EpochFeatures {
            index: i,
            start_s: e.start_s as f64,
            place: e.place,
            frames: e.frames,
            movement: e.movement,
            carer: e.carer,
            breathing_bpm: e.breathing_bpm,
            walked_m: e.walked_m,
            walking_s: e.walking_s,
            aid_walking_s: e.aid_walking_s,
            sit_to_stand: e.sit_to_stand,
            radar_motion: e.radar_motion,
        })
        .collect()
}

const PLACES: [EpochPlace; 8] = [
    EpochPlace::InBed,
    EpochPlace::OnBedEdge,
    EpochPlace::UpInRoom,
    EpochPlace::OnFloor,
    EpochPlace::InBathroom,
    EpochPlace::OutOfRoom,
    EpochPlace::Unseen,
    EpochPlace::NoData,
];

fn place_slot(p: EpochPlace) -> usize {
    PLACES.iter().position(|q| *q == p).unwrap_or(7)
}

#[derive(Clone, Debug, Default)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
struct Acc {
    counts: [u16; 8],
    frames: u16,
    movement: u16,
    carer: bool,
    breathing: Vec<f32>,
    walked_m: f32,
    walking_s: f32,
    aid_walking_s: f32,
    sit_to_stand: u16,
    radar_motion: u16,
}

/// The walking run being measured: its track and the chord's start.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
struct Run {
    track: u32,
    anchor: P2,
    anchor_s: f64,
    last: P2,
    last_s: f64,
}

/// Distance from `p` to a polygon (0 inside).
fn dist_to_polygon(p: P2, poly: &[P2]) -> f32 {
    if poly.len() >= 3 && inside(p, poly) {
        return 0.0;
    }
    let mut best = f32::INFINITY;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        best = best.min(dist_to_segment(p, a, b));
    }
    best
}

fn inside(p: P2, poly: &[P2]) -> bool {
    let mut c = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            c = !c;
        }
        j = i;
    }
    c
}

fn dist_to_segment(p: P2, a: P2, b: P2) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let (x, y) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
    (x * x + y * y).sqrt()
}

fn median(v: &mut [f32]) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] } else { 0.5 * (v[n / 2 - 1] + v[n / 2]) })
}

/// The resident among the tracked people: the most confident resident track.
fn resident(frame: &PerceptionFrame) -> Option<&PerceivedPerson> {
    frame
        .people
        .iter()
        .filter(|p| p.role == Role::Resident)
        .max_by(|a, b| a.posture_confidence.total_cmp(&b.posture_confidence))
}

/// Builds epochs from the room node's outputs, in time order.
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct EpochBuilder {
    cfg: EpochConfig,
    window: NightWindow,
    exits: Vec<Vec<P2>>,
    /// Index of the epoch being filled, and its accumulator.
    current: Option<(usize, Acc)>,
    done: Vec<EpochFeatures>,
    prev: Option<(u32, Vec<[f32; 3]>)>,
    last_pos: Option<P2>,
    /// Where an OutOfView resident went (decided when they vanished).
    vanished_to: EpochPlace,
    last_state: Option<PersonState>,
    last_place: Option<EpochPlace>,
    last_frame_s: Option<f64>,
    run: Option<Run>,
}

impl EpochBuilder {
    /// `zones`: the apartment's confirmed zones (its site map); the
    /// apartment-exit zones tell leaving the apartment from being unseen.
    pub fn new(cfg: EpochConfig, window: NightWindow, zones: &[Zone]) -> Self {
        let exits = zones
            .iter()
            .filter(|z| z.kind == ZoneKind::ApartmentExit)
            .map(|z| z.polygon.clone())
            .collect();
        EpochBuilder {
            cfg,
            window,
            exits,
            current: None,
            done: Vec::new(),
            prev: None,
            last_pos: None,
            vanished_to: EpochPlace::Unseen,
            last_state: None,
            last_place: None,
            last_frame_s: None,
            run: None,
        }
    }

    pub fn window(&self) -> NightWindow {
        self.window
    }

    /// Closes every epoch before `index` (empty ones as NoData) and makes
    /// `index` the current one. Returns false outside the window.
    fn advance_to(&mut self, clock_s: f64) -> bool {
        let i = self.window.epoch_index(clock_s);
        if i < 0 || i as usize >= self.window.epochs() {
            return false;
        }
        let i = i as usize;
        match &self.current {
            Some((c, _)) if *c == i => return true,
            // Out of order (older than the epoch being filled): ignored.
            Some((c, _)) if *c > i => return false,
            None if self.done.len() > i => return false,
            _ => {}
        }
        if let Some((c, acc)) = self.current.take() {
            self.close(c, acc);
        }
        // `done` is gap-free from epoch 0, so its length is the next index.
        while self.done.len() < i {
            self.close(self.done.len(), Acc::default());
        }
        self.current = Some((i, Acc::default()));
        true
    }

    fn close(&mut self, index: usize, mut acc: Acc) {
        let place = if acc.frames == 0 {
            EpochPlace::NoData
        } else {
            // Majority place; ties go to the earlier slot of PLACES (in bed first).
            let (slot, _) = acc
                .counts
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(&a.0)))
                .unwrap_or((7, &0));
            PLACES[slot]
        };
        self.done.push(EpochFeatures {
            index,
            start_s: self.window.epoch_start_s(index),
            place,
            frames: acc.frames,
            movement: acc.movement,
            carer: acc.carer,
            breathing_bpm: median(&mut acc.breathing),
            walked_m: acc.walked_m,
            walking_s: acc.walking_s,
            aid_walking_s: acc.aid_walking_s,
            sit_to_stand: acc.sit_to_stand,
            radar_motion: acc.radar_motion,
        });
    }

    fn near_exit(&self, p: P2) -> bool {
        self.exits.iter().any(|poly| dist_to_polygon(p, poly) <= self.cfg.exit_zone_m)
    }

    /// Where a frame puts the resident.
    fn place_of(&mut self, state: PersonState) -> EpochPlace {
        use PersonState as S;
        match state {
            S::LyingInBed | S::SittingInBed => EpochPlace::InBed,
            S::SittingOnBedEdge => EpochPlace::OnBedEdge,
            S::SittingInChair | S::SittingInWheelchair | S::Standing | S::WalkingWithAid | S::Walking => {
                EpochPlace::UpInRoom
            }
            S::Kneeling | S::SittingOnFloor | S::LyingOnFloor => EpochPlace::OnFloor,
            S::InBathroom => EpochPlace::InBathroom,
            S::InCommonArea => EpochPlace::OutOfRoom,
            S::OutOfView => {
                if self.last_state != Some(S::OutOfView) {
                    self.vanished_to = match self.last_pos {
                        Some(p) if self.near_exit(p) => EpochPlace::OutOfRoom,
                        _ => EpochPlace::Unseen,
                    };
                }
                self.vanished_to
            }
        }
    }

    /// One camera perception frame of the room node.
    pub fn perception(&mut self, clock_s: f64, frame: &PerceptionFrame) {
        use PersonState as S;
        let in_window = self.advance_to(clock_s);
        let state = frame.resident_state;
        let prev_state = self.last_state;
        let place = self.place_of(state);
        self.last_place = Some(place);
        self.last_state = Some(state);
        let upright = matches!(state, S::Standing | S::Walking | S::WalkingWithAid);
        let sit_to_stand = upright
            && matches!(prev_state, Some(S::SittingOnBedEdge | S::SittingInChair | S::SittingInWheelchair));
        let walking = matches!(state, S::Walking | S::WalkingWithAid);
        let gap = self.cfg.max_frame_gap_s;
        let dt = self.last_frame_s.map(|t| clock_s - t).filter(|d| *d > 0.0 && *d <= gap);
        self.last_frame_s = Some(clock_s);
        let walk_s = if walking { dt.unwrap_or(0.0) } else { 0.0 };
        let aid_s = if state == S::WalkingWithAid { walk_s } else { 0.0 };
        let res = resident(frame);
        if let Some(p) = res.and_then(|r| r.position) {
            self.last_pos = Some(p);
        }
        let moved = match (res, &self.prev) {
            (Some(r), Some((track, kp))) if r.track_id == *track => {
                let mut d: Vec<f32> = r
                    .keypoints
                    .iter()
                    .zip(kp)
                    .filter(|(a, b)| a[2] >= self.cfg.min_keypoint_conf && b[2] >= self.cfg.min_keypoint_conf)
                    .map(|(a, b)| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt())
                    .collect();
                d.len() >= self.cfg.min_keypoints && median(&mut d).is_some_and(|m| m > self.cfg.movement_px)
            }
            _ => false,
        };
        self.prev = res.map(|r| (r.track_id, r.keypoints.clone()));
        let walked = self.walk(walking, res.and_then(|r| r.position.map(|p| (r.track_id, p))), clock_s);
        if !in_window {
            return;
        }
        let carer = frame.people.iter().any(|p| p.role == Role::Staff);
        if let Some((_, acc)) = self.current.as_mut() {
            acc.counts[place_slot(place)] += 1;
            acc.frames += 1;
            acc.movement += moved as u16;
            acc.carer |= carer;
            acc.walked_m += walked;
            acc.walking_s += walk_s as f32;
            acc.aid_walking_s += aid_s as f32;
            acc.sit_to_stand += sit_to_stand as u16;
        }
    }

    /// Length of a chord of the track, or 0 for a jump faster than walking.
    fn chord(&self, a: P2, b: P2, dt_s: f64) -> f32 {
        let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
        if dt_s > 0.0 && d as f64 / dt_s > self.cfg.max_walk_speed_m_s as f64 {
            0.0
        } else {
            d
        }
    }

    /// Advance the walking run with this frame; returns the distance it adds.
    fn walk(&mut self, walking: bool, seen: Option<(u32, P2)>, clock_s: f64) -> f32 {
        let gap = self.cfg.max_frame_gap_s;
        match (walking, seen, self.run) {
            (true, Some((track, p)), Some(mut run)) if run.track == track && clock_s - run.last_s <= gap => {
                run.last = p;
                run.last_s = clock_s;
                let mut d = 0.0;
                if clock_s - run.anchor_s >= self.cfg.chord_s {
                    d = self.chord(run.anchor, p, clock_s - run.anchor_s);
                    run.anchor = p;
                    run.anchor_s = clock_s;
                }
                self.run = Some(run);
                d
            }
            (true, Some((track, p)), prev) => {
                let d = prev.map_or(0.0, |r| self.chord(r.anchor, r.last, r.last_s - r.anchor_s));
                self.run = Some(Run { track, anchor: p, anchor_s: clock_s, last: p, last_s: clock_s });
                d
            }
            (_, _, Some(r)) => {
                self.run = None;
                self.chord(r.anchor, r.last, r.last_s - r.anchor_s)
            }
            _ => 0.0,
        }
    }

    /// One breathing estimate of the ceiling radar with its report-gate
    /// flag: reportable ones (`Ok`) go into the epoch's median, `Motion`
    /// ones count as radar-detected body motion, the rest are dropped.
    pub fn breathing(&mut self, clock_s: f64, rate_bpm: f32, flag: BreathingFlag) {
        let ok = flag == BreathingFlag::Ok && rate_bpm.is_finite();
        let motion = flag == BreathingFlag::Motion;
        if !ok && !motion {
            return;
        }
        let i = self.window.epoch_index(clock_s);
        let here = matches!(self.current.as_ref(), Some((c, _)) if i >= 0 && *c == i as usize);
        if !here && !self.advance_to(clock_s) {
            return;
        }
        if let Some((_, acc)) = self.current.as_mut() {
            if ok {
                acc.breathing.push(rate_bpm);
            }
            acc.radar_motion += motion as u16;
        }
    }

    /// Epochs closed so far (in order, gap-free from the window start).
    pub fn closed(&self) -> &[EpochFeatures] {
        &self.done
    }

    /// The epoch being filled: its index and the place it holds so far.
    pub fn current_place(&self) -> Option<(usize, EpochPlace)> {
        self.current.as_ref().map(|(i, acc)| {
            let slot = acc.counts.iter().enumerate().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(&a.0))).map(|(s, _)| s);
            (*i, if acc.frames == 0 { EpochPlace::NoData } else { PLACES[slot.unwrap_or(7)] })
        })
    }

    /// Where the latest camera frame put the resident (for live status).
    pub fn last_place(&self) -> Option<EpochPlace> {
        self.last_place
    }

    /// Close the current epoch and pad with NoData to the window's end.
    pub fn finish(mut self) -> Vec<EpochFeatures> {
        if let Some((c, acc)) = self.current.take() {
            self.close(c, acc);
        }
        for k in self.done.len()..self.window.epochs() {
            self.close(k, Acc::default());
        }
        self.done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::PerceivedPosture;

    fn person(track: u32, dx: f32, role: Role, pos: P2) -> PerceivedPerson {
        PerceivedPerson {
            track_id: track,
            role,
            bbox_px: [0.0; 4],
            area_px: 100,
            keypoints: (0..14).map(|k| [100.0 + k as f32 + dx, 50.0, 0.9]).collect(),
            posture: PerceivedPosture::LyingInBed,
            posture_confidence: 0.9,
            position: Some(pos),
            with_aid: false,
        }
    }

    fn frame(t: f32, state: PersonState, people: Vec<PerceivedPerson>) -> PerceptionFrame {
        PerceptionFrame {
            t,
            people,
            walker: None,
            robot: None,
            resident_state: state,
            resident_confidence: 0.9,
            truth_state: None,
        }
    }

    fn exit_zone() -> Zone {
        Zone {
            id: "exit".into(),
            kind: ZoneKind::ApartmentExit,
            polygon: vec![[5.0, 0.0], [6.0, 0.0], [6.0, 1.0], [5.0, 1.0]],
        }
    }

    #[test]
    fn counts_movement_only_above_the_jitter() {
        let w = NightWindow::default();
        let mut b = EpochBuilder::new(EpochConfig::default(), w, &[]);
        let t0 = w.start_s;
        for i in 0..150 {
            // Still for the first 100 frames (0.1 px jitter), then 3 px steps.
            let dx = if i < 100 { (i % 2) as f32 * 0.1 } else { i as f32 * 3.0 };
            b.perception(t0 + i as f64 * 0.2, &frame(0.0, PersonState::LyingInBed, vec![person(1, dx, Role::Resident, [1.0, 1.0])]));
        }
        let e = b.finish();
        assert_eq!(e[0].place, EpochPlace::InBed);
        assert_eq!(e[0].frames, 150);
        assert_eq!(e[0].movement, 50);
        assert_eq!(e[1].place, EpochPlace::NoData);
        assert_eq!(e.len(), w.epochs());
    }

    #[test]
    fn vanishing_at_the_door_is_out_of_room_elsewhere_unseen() {
        let w = NightWindow::default();
        let mut b = EpochBuilder::new(EpochConfig::default(), w, &[exit_zone()]);
        let t0 = w.start_s;
        let walk = |b: &mut EpochBuilder, t: f64, pos: P2| {
            b.perception(t, &frame(0.0, PersonState::Walking, vec![person(1, 0.0, Role::Resident, pos)]))
        };
        walk(&mut b, t0, [5.2, 0.5]);
        b.perception(t0 + 30.0, &frame(0.0, PersonState::OutOfView, vec![]));
        walk(&mut b, t0 + 60.0, [2.0, 2.0]);
        b.perception(t0 + 90.0, &frame(0.0, PersonState::OutOfView, vec![]));
        let e = b.finish();
        assert_eq!(e[1].place, EpochPlace::OutOfRoom);
        assert_eq!(e[3].place, EpochPlace::Unseen);
    }

    #[test]
    fn breathing_and_staff_land_in_their_epoch() {
        let w = NightWindow::default();
        let mut b = EpochBuilder::new(EpochConfig::default(), w, &[]);
        let t0 = w.start_s + 300.0;
        b.perception(t0, &frame(0.0, PersonState::LyingInBed, vec![person(1, 0.0, Role::Resident, [1.0, 1.0]), person(2, 0.0, Role::Staff, [2.0, 2.0])]));
        b.breathing(t0 + 1.0, 14.0, BreathingFlag::Ok);
        b.breathing(t0 + 2.0, 16.0, BreathingFlag::Ok);
        b.breathing(t0 + 3.0, 15.0, BreathingFlag::Ok);
        b.breathing(t0 + 4.0, 30.0, BreathingFlag::Motion);
        b.breathing(t0 + 5.0, 9.0, BreathingFlag::LowSignal);
        // A window the ceiling radar withheld as a breath pause: no rate, and not body motion.
        b.breathing(t0 + 6.0, 4.0, BreathingFlag::Pause);
        let e = b.finish();
        let k = w.epoch_index(t0) as usize;
        assert!(e[k].carer);
        assert_eq!(e[k].breathing_bpm, Some(15.0), "only reportable estimates");
        assert_eq!(e[k].radar_motion, 1);
        assert!(e[..k].iter().all(|x| x.place == EpochPlace::NoData));
    }
}
