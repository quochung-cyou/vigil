//! Event and state scores of a perceiver over episodes, the measure used to
//! choose every post-processing rule (on the validation episodes only) and to
//! report the frozen configuration (on the held-out test episodes).
//!
//! - state agreement: perceived resident state equal to the truth, per frame;
//! - falls: detected within the window, time to detect, false fall alarms;
//! - bed exits: perceived in-bed → upright transitions matched to true ones
//!   within ±EXIT_MATCH_S (missed and false ones counted);
//! - "walking without the aid": perceived onsets of unaided walking while
//!   the resident is not really walking unaided (within ±1 s): the false
//!   alarm the care rule would raise.

use crate::fall;
use vigil_core::state::PersonState;

/// Perceived and true bed exits match within this, s [D].
pub const EXIT_MATCH_S: f32 = 3.0;

fn in_bed(s: PersonState) -> bool {
    matches!(
        s,
        PersonState::LyingInBed | PersonState::SittingInBed | PersonState::SittingOnBedEdge
    )
}
fn upright(s: PersonState) -> bool {
    matches!(
        s,
        PersonState::Standing | PersonState::Walking | PersonState::WalkingWithAid
    )
}

/// Times of in-bed → upright transitions in a state sequence.
fn exits(seq: &[(f32, PersonState)]) -> Vec<f32> {
    seq.windows(2)
        .filter(|w| in_bed(w[0].1) && upright(w[1].1))
        .map(|w| w[1].0)
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    pub frames: u32,
    pub agree: u32,
    pub falls: u32,
    pub falls_detected: u32,
    pub time_to_detect_s: Vec<f32>,
    pub false_falls: u32,
    pub quiet_s: f32,
    pub true_exits: u32,
    pub exits_detected: u32,
    pub false_exits: u32,
    pub false_without_aid: u32,
}

impl Tally {
    pub fn add(&mut self, o: &Tally) {
        self.frames += o.frames;
        self.agree += o.agree;
        self.falls += o.falls;
        self.falls_detected += o.falls_detected;
        self.time_to_detect_s.extend_from_slice(&o.time_to_detect_s);
        self.false_falls += o.false_falls;
        self.quiet_s += o.quiet_s;
        self.true_exits += o.true_exits;
        self.exits_detected += o.exits_detected;
        self.false_exits += o.false_exits;
        self.false_without_aid += o.false_without_aid;
    }
    pub fn agreement(&self) -> f32 {
        self.agree as f32 / self.frames.max(1) as f32
    }
    pub fn fall_recall(&self) -> f32 {
        self.falls_detected as f32 / self.falls.max(1) as f32
    }
    pub fn median_ttd_s(&self) -> f32 {
        let mut v = self.time_to_detect_s.clone();
        v.sort_by(|a, b| a.total_cmp(b));
        if v.is_empty() {
            f32::NAN
        } else {
            v[v.len() / 2]
        }
    }
    /// False events a carer would be bothered by.
    pub fn false_events(&self) -> u32 {
        self.false_falls + self.false_exits + self.false_without_aid
    }

    /// The selection objective, declared before choosing [D]: a missed fall
    /// costs 10, a missed bed exit 3, every false event 1.
    pub fn cost(&self) -> u32 {
        10 * (self.falls - self.falls_detected)
            + 3 * (self.true_exits - self.exits_detected)
            + self.false_events()
    }
}

/// Score one episode: perceived states and true states (same frames) and the fall time.
pub fn score(
    perceived: &[(f32, PersonState)],
    truth: &[(f32, Option<PersonState>)],
    fall_t: Option<f32>,
) -> Tally {
    let mut t = Tally::default();
    for ((_, p), (_, q)) in perceived.iter().zip(truth) {
        if let Some(q) = q {
            t.frames += 1;
            t.agree += (p == q) as u32;
        }
    }
    let o = fall::score(perceived, fall_t);
    t.falls = fall_t.is_some() as u32;
    t.falls_detected = o.time_to_detect_s.is_some() as u32;
    t.time_to_detect_s.extend(o.time_to_detect_s);
    t.false_falls = o.false_alarms;
    t.quiet_s = o.quiet_s;
    let truth_seq: Vec<(f32, PersonState)> = truth
        .iter()
        .filter_map(|(t, s)| s.map(|s| (*t, s)))
        .collect();
    let true_exits = exits(&truth_seq);
    let seen_exits = exits(perceived);
    t.true_exits = true_exits.len() as u32;
    t.exits_detected = true_exits
        .iter()
        .filter(|&&te| seen_exits.iter().any(|&se| (se - te).abs() <= EXIT_MATCH_S))
        .count() as u32;
    t.false_exits = seen_exits
        .iter()
        .filter(|&&se| !true_exits.iter().any(|&te| (se - te).abs() <= EXIT_MATCH_S))
        .count() as u32;
    // Unaided-walking onsets while the resident is not walking unaided around then.
    for w in perceived.windows(2) {
        if w[1].1 == PersonState::Walking && w[0].1 != PersonState::Walking {
            let at = w[1].0;
            let really = truth_seq
                .iter()
                .any(|(tt, s)| (tt - at).abs() <= 1.0 && *s == PersonState::Walking);
            t.false_without_aid += (!really) as u32;
        }
    }
    t
}

/// The configurations compared on the validation episodes: the current
/// defaults (the candidate), every other value of each choice changed alone
/// (one coordinate-descent step), and the first design with every rule off.
pub fn ablations() -> Vec<(String, vigil_perception::PerceptionConfig)> {
    use vigil_perception::{PerceptionConfig, Placement};
    let base = PerceptionConfig::default();
    let mut v: Vec<(String, PerceptionConfig)> =
        vec![("candidate (current defaults)".into(), base)];
    let mut alt = |name: String, c: PerceptionConfig| {
        if c != base {
            v.push((name, c));
        }
    };
    for x in [0.2f32, 1.1] {
        let mut c = base;
        c.decode.split_family_share = x;
        alt(
            if x > 1.0 {
                "posture-family split off".into()
            } else {
                format!("posture-family split at {x}")
            },
            c,
        );
    }
    for x in [4.0f32, 7.0] {
        let mut c = base;
        c.decode.split_head_cells = x;
        alt(format!("head split at {x} cells"), c);
    }
    for p in [Placement::Joints, Placement::TorsoPlane] {
        let mut c = base;
        c.placement = p;
        alt(format!("placement {p:?}"), c);
    }
    for x in [12.0f32, -1.0] {
        let mut c = base;
        c.aid_adjacent_px = x;
        alt(
            if x < 0.0 {
                "walker adjacency off".into()
            } else {
                format!("walker adjacency {x} px")
            },
            c,
        );
    }
    for x in [1.5f32, 0.0] {
        let mut c = base;
        c.aid_hold_s = x;
        alt(
            if x == 0.0 {
                "aid hold off".into()
            } else {
                format!("aid hold {x} s")
            },
            c,
        );
    }
    for x in [0.6f32, 0.9, f32::INFINITY] {
        let mut c = base;
        c.gate_m = x;
        alt(
            if x.is_infinite() {
                "floor gate off".into()
            } else {
                format!("floor gate {x} m")
            },
            c,
        );
    }
    for x in [base.state.confirm_frames, 10] {
        let mut c = base;
        c.state.implausible_confirm_frames = x;
        alt(
            if x <= c.state.confirm_frames {
                "plausibility rule off".into()
            } else {
                format!("plausibility rule {x} frames")
            },
            c,
        );
    }
    for x in [3u32, 5, 8] {
        let mut c = base;
        c.state.floor_confirm_frames = x;
        alt(format!("fall after {x} frames"), c);
    }
    for x in [2u32, 3, 5] {
        let mut c = base;
        c.state.confirm_frames = x;
        alt(format!("confirm after {x} frames"), c);
    }
    // v2 identity rules (vigil_perception::IdentityConfig), each alone and together.
    for x in [2.0f32, 5.0, 10.0] {
        let mut c = base;
        c.identity.hold_s = x;
        c.identity.handover_px = 0.0;
        alt(format!("state hold {x} s"), c);
    }
    for (x, px) in [(5.0f32, 40.0f32), (5.0, 64.0), (10.0, 64.0)] {
        let mut c = base;
        c.identity.hold_s = x;
        c.identity.handover_px = px;
        alt(format!("hold {x} s with hand-over within {px} px"), c);
    }
    for m in [0.8f32, 1.2, -1.0] {
        let mut c = base;
        c.identity.door_staff_m = m;
        alt(
            if m < 0.0 {
                "door staff off".into()
            } else {
                format!("door staff within {m} m")
            },
            c,
        );
    }
    {
        let mut c = base;
        c.identity.hold_s = 5.0;
        c.identity.handover_px = 64.0;
        c.identity.door_staff_m = 1.0;
        alt("identity rules on (hold 5 s, hand-over 64 px, door staff 1 m)".into(), c);
    }
    {
        let mut c = base;
        c.identity = vigil_perception::IdentityConfig::OFF;
        alt("identity rules off (v1)".into(), c);
    }
    // The walking aid tracked over time (vigil_perception::WalkerConfig).
    for (m, hold) in [(0.5f32, false), (0.5, true), (0.8, true), (1.2, true), (0.8, false), (-1.0, false)] {
        let mut c = base;
        c.walker = vigil_perception::WalkerConfig { continuity_m: m, hold, ..base.walker };
        alt(
            if m < 0.0 {
                "walker track off".into()
            } else if hold {
                format!("walker track within {m} m, held while nothing is near it")
            } else {
                format!("walker track within {m} m")
            },
            c,
        );
    }
    // The floor-exit rule added after the stage-1 night (apt-1, 218.6 s): its
    // identity gate, floor hold and state rule, off.
    {
        let mut c = base;
        c.state.floor_exit = false;
        alt("floor-exit rule off".into(), c);
    }
    let mut first = base;
    first.identity = vigil_perception::IdentityConfig::OFF;
    first.walker = vigil_perception::WalkerConfig::OFF;
    first.decode.split_family_share = 1.1;
    first.decode.split_head_cells = 7.0;
    first.placement = Placement::TorsoPlane;
    first.aid_adjacent_px = -1.0;
    first.aid_hold_s = 0.0;
    first.gate_m = f32::INFINITY;
    first.state.implausible_confirm_frames = first.state.confirm_frames;
    first.state.floor_exit = false;
    first.state.floor_confirm_frames = 5;
    first.state.confirm_frames = 3;
    alt("first design (every rule off)".into(), first);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use PersonState as S;

    #[test]
    fn each_ablation_differs_from_the_candidate() {
        let a = ablations();
        let base = a[0].1;
        for (name, c) in &a[1..] {
            assert_ne!(*c, base, "{name}");
        }
    }

    fn seq(v: &[(f32, S)]) -> Vec<(f32, S)> {
        v.to_vec()
    }

    #[test]
    fn a_false_bed_exit_and_a_false_unaided_walk_are_counted() {
        let truth: Vec<(f32, Option<S>)> =
            (0..10).map(|i| (i as f32, Some(S::LyingInBed))).collect();
        let seen = seq(&[
            (0.0, S::LyingInBed),
            (1.0, S::LyingInBed),
            (2.0, S::Walking),
            (3.0, S::Walking),
            (4.0, S::LyingInBed),
        ]);
        let t = score(&seen, &truth[..5], None);
        assert_eq!(t.false_exits, 1);
        assert_eq!(t.false_without_aid, 1);
        assert_eq!(t.true_exits, 0);
        assert_eq!(t.agree, 3);
    }

    #[test]
    fn a_true_exit_seen_late_within_the_window_counts() {
        let truth: Vec<(f32, Option<S>)> = vec![
            (0.0, Some(S::SittingOnBedEdge)),
            (1.0, Some(S::Standing)),
            (2.0, Some(S::WalkingWithAid)),
        ];
        let seen = seq(&[
            (0.0, S::SittingOnBedEdge),
            (1.0, S::SittingOnBedEdge),
            (2.0, S::WalkingWithAid),
        ]);
        let t = score(&seen, &truth, None);
        assert_eq!((t.true_exits, t.exits_detected, t.false_exits), (1, 1, 0));
        assert_eq!(t.false_without_aid, 0);
    }
}
