//! The resident's state for the care engine, from per-frame postures:
//! a posture becomes the state only after it has been seen for a sustained
//! number of frames (longer for "on the floor", which raises the fall
//! alarm), and a resident who leaves the camera's view is in the bathroom if
//! last seen at its door, otherwise out of view. Only what the camera saw
//! goes in; when nothing is seen, nothing is invented.

use vigil_contract::PerceivedPosture;
use vigil_core::state::PersonState;

/// Frames a new posture must persist before it becomes the state (1.0 s at 5 Hz).
/// Chosen on the validation episodes: 5 frames cut false "walking without the
/// aid" onsets from 10 to 5 with no missed fall or bed exit, against 3
/// (docs/results/perception_validation_round2.md).
pub const CONFIRM_FRAMES: u32 = 5;
/// Frames "on the floor" must persist before it becomes the state (0.6 s at 5 Hz).
/// Chosen on the validation episodes: 3, 5 and 8 frames found the same falls
/// with the same false alarms; 3 detects fastest (median 0.4 s)
/// (docs/results/perception_validation_round3.md).
pub const FLOOR_CONFIRM_FRAMES: u32 = 3;
/// Frames without the resident before they count as gone (0.6 s) [D].
pub const GONE_FRAMES: u32 = 3;
/// Last seen this close to the bathroom door: gone into the bathroom, m [D].
pub const BATHROOM_DOOR_M: f32 = 1.0;
/// Confidence kept per frame while the state is held (resident in the room, not seen alone) [D].
pub const HOLD_CONFIDENCE_DECAY: f32 = 0.95;
/// Frames an implausible jump (lying in bed straight to upright) must persist
/// before it is believed. Off by default (equal to CONFIRM_FRAMES): with the
/// 1 s confirmation it changed nothing on the validation episodes
/// (docs/results/perception_validation_round3.md); 10 frames (2 s) switches it on.
pub const IMPLAUSIBLE_CONFIRM_FRAMES: u32 = CONFIRM_FRAMES;
/// The fastest rise from lying on the floor to standing, s: the shortest
/// lie-to-stand transfer of 24 healthy adults who all stood up unaided
/// (14 aged 20-50, 10 aged 60 or more), 3.1 s at the L5 sensor; the older
/// adults' shortest was 4.7 s and their median 6.0 s (Schwickert et al.,
/// "Inertial sensor based analysis of lie-to-stand transfers in younger and
/// older adults", Sensors 16(8):1277, 2016, doi:10.3390/s16081277, Table 2).
pub const RISE_MIN_S: f32 = 3.1;
/// RISE_MIN_S in camera frames at 5 Hz, rounded up.
pub const RISE_MIN_FRAMES: u32 = 16;
/// An upright posture seen for this many frames on end (10 s) is believed
/// after lying on the floor even without the sitting or kneeling between
/// [D: a carer helping the resident up can hide that phase from the camera;
/// the bound keeps a missed phase from holding the state on the floor for
/// long].
pub const FLOOR_EXIT_ESCAPE_FRAMES: u32 = 50;

/// State-filter choices (defaults: the constants above, chosen on the validation episodes).
#[derive(Clone, Copy, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct StateConfig {
    pub confirm_frames: u32,
    pub floor_confirm_frames: u32,
    /// Frames for an implausible jump (equal to `confirm_frames`: rule off).
    pub implausible_confirm_frames: u32,
    pub gone_frames: u32,
    pub bathroom_door_m: f32,
    /// Leaving the floor is a rise: from LyingOnFloor the state becomes
    /// upright (Standing, Walking, WalkingWithAid) only through
    /// SittingOnFloor, the camera's class for sitting and kneeling (people
    /// rise from the floor through such intermediate positions, the frail
    /// through the most: Ulbrich, Raheja and Alexander, "Body positions used
    /// by healthy and frail older adults to rise from the floor", J Am
    /// Geriatr Soc 48(12):1626-1632, 2000, doi:10.1111/j.1532-5415.2000.tb03874.x),
    /// and no sooner than `rise_min_frames` after the resident was last seen
    /// lying; an upright posture held `floor_exit_escape_frames` on end is
    /// believed regardless. Off: v2's filter as first chosen.
    pub floor_exit: bool,
    pub rise_min_frames: u32,
    pub floor_exit_escape_frames: u32,
    /// The bathroom-return rule (N-44's F3, docs/results/perception_leaf_retrain_preregistration.md
    /// §5): in the bathroom, the first upright sighting of the resident
    /// within `bathroom_door_m` of its door ends the stay at once, into that
    /// sighting's state, not after `confirm_frames`. Off: HEAD's filter.
    pub bathroom_return: bool,
    /// B2, a stay ends at the door (the C2 development plan's candidate,
    /// code/target-percd/out/c2-dev-plan.md P.5; development only, off in
    /// every shipped configuration): with the bathroom-return rule on,
    /// InBathroom is left only by its fast path (an upright sighting at or
    /// from the door); the general confirm path out of InBathroom is off.
    /// Its risks: a return the camera sees only away from the door is
    /// blocked, and a resident seen lying at the door after a stay stays
    /// InBathroom, so no Fall comes from that state (the plan's note 2,
    /// N2.4). Off: the filter as before it.
    #[cfg_attr(feature = "sim-checkpoint", serde(default))]
    pub stay_ends_at_door: bool,
}

impl Default for StateConfig {
    fn default() -> Self {
        StateConfig {
            confirm_frames: CONFIRM_FRAMES,
            floor_confirm_frames: FLOOR_CONFIRM_FRAMES,
            implausible_confirm_frames: IMPLAUSIBLE_CONFIRM_FRAMES,
            gone_frames: GONE_FRAMES,
            bathroom_door_m: BATHROOM_DOOR_M,
            floor_exit: true,
            rise_min_frames: RISE_MIN_FRAMES,
            floor_exit_escape_frames: FLOOR_EXIT_ESCAPE_FRAMES,
            bathroom_return: false,
            stay_ends_at_door: false,
        }
    }
}

/// The derived form, but `stay_ends_at_door` only when it is on. Off, the
/// filter is the one before it, and a configuration reads as it did then:
/// the published scores' frozen configuration (docs/results/perception_v2.md)
/// stays `PerceptionConfig::default()`'s Debug form (scores_note.rs).
impl std::fmt::Debug for StateConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let StateConfig {
            confirm_frames,
            floor_confirm_frames,
            implausible_confirm_frames,
            gone_frames,
            bathroom_door_m,
            floor_exit,
            rise_min_frames,
            floor_exit_escape_frames,
            bathroom_return,
            stay_ends_at_door,
        } = self;
        let mut d = f.debug_struct("StateConfig");
        d.field("confirm_frames", confirm_frames)
            .field("floor_confirm_frames", floor_confirm_frames)
            .field("implausible_confirm_frames", implausible_confirm_frames)
            .field("gone_frames", gone_frames)
            .field("bathroom_door_m", bathroom_door_m)
            .field("floor_exit", floor_exit)
            .field("rise_min_frames", rise_min_frames)
            .field("floor_exit_escape_frames", floor_exit_escape_frames)
            .field("bathroom_return", bathroom_return);
        if *stay_ends_at_door {
            d.field("stay_ends_at_door", stay_ends_at_door);
        }
        d.finish()
    }
}

/// Upright: standing or walking, with the aid or without.
fn upright(s: PersonState) -> bool {
    matches!(s, PersonState::Standing | PersonState::Walking | PersonState::WalkingWithAid)
}

/// Whether a body goes from `a` to `b` directly [D]: out of bed one first
/// sits up (a fall out of bed, straight to the floor, is direct).
pub fn plausible(a: PersonState, b: PersonState) -> bool {
    use PersonState as S;
    !matches!(
        (a, b),
        (
            S::LyingInBed,
            S::Standing | S::Walking | S::WalkingWithAid | S::SittingInChair
        )
    )
}

pub fn state_of(posture: PerceivedPosture, with_aid: bool) -> PersonState {
    use PerceivedPosture as P;
    match posture {
        P::LyingInBed => PersonState::LyingInBed,
        P::SittingInBed => PersonState::SittingInBed,
        P::SittingOnBedEdge => PersonState::SittingOnBedEdge,
        P::Standing => PersonState::Standing,
        P::Walking if with_aid => PersonState::WalkingWithAid,
        P::Walking => PersonState::Walking,
        P::SittingInChair => PersonState::SittingInChair,
        P::LyingOnFloor => PersonState::LyingOnFloor,
        P::SittingOnFloor => PersonState::SittingOnFloor,
    }
}

/// What the camera saw of the resident in one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sighting {
    pub posture: PerceivedPosture,
    pub confidence: f32,
    pub with_aid: bool,
    pub position: Option<[f32; 2]>,
    /// The identity rules know this figure has just come out of the bathroom
    /// door (the companion rule's clear path, `IdentityConfig::companion`):
    /// with the bathroom-return rule it ends a stay as a sighting at the
    /// door does.
    pub from_door: bool,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct StateFilter {
    state: PersonState,
    confidence: f32,
    candidate: Option<(PersonState, u32, f32)>,
    missing: u32,
    last_position: Option<[f32; 2]>,
    /// Frames since the resident was last seen lying on the floor (u32::MAX: never).
    since_lying: u32,
    /// Frames the current state has stood.
    in_state: u32,
    cfg: StateConfig,
}

impl StateFilter {
    /// Starts from `initial` (the installation's assumption at power-on,
    /// e.g. in bed at night) with zero confidence until the camera confirms.
    pub fn new(initial: PersonState) -> Self {
        Self::with_config(initial, StateConfig::default())
    }

    pub fn with_config(initial: PersonState, cfg: StateConfig) -> Self {
        StateFilter {
            state: initial,
            confidence: 0.0,
            candidate: None,
            missing: 0,
            last_position: None,
            since_lying: u32::MAX,
            in_state: 0,
            cfg,
        }
    }

    pub fn state(&self) -> PersonState {
        self.state
    }

    pub fn confidence(&self) -> f32 {
        self.confidence
    }

    /// One frame in which the resident is known to be in the room but not
    /// seen on their own (merged with a carer's figure, or behind the
    /// robot): the state stands, its confidence fades [D: 5 % per frame].
    pub fn hold(&mut self) -> PersonState {
        self.since_lying = self.since_lying.saturating_add(1);
        self.in_state = self.in_state.saturating_add(1);
        self.confidence *= HOLD_CONFIDENCE_DECAY;
        self.state
    }

    /// Whether the state is on the floor and has stood at least a rise time
    /// (StateConfig::rise_min_frames): a fall, not a doorway glimpse. A
    /// floor state confirmed just before the resident vanished at a door
    /// may be someone walking through it, seen low in the doorway.
    pub fn settled_on_floor(&self) -> bool {
        matches!(self.state, PersonState::LyingOnFloor | PersonState::SittingOnFloor)
            && self.in_state >= self.cfg.rise_min_frames
    }

    /// Whether the resident, in the state they are in, could show `posture`
    /// now: with the floor-exit rule (StateConfig::floor_exit) not upright
    /// straight after lying on the floor (they must rise first). The
    /// perceiver gives the resident's identity to no figure showing a
    /// posture they could not have: a carer walking in beside a fallen
    /// resident is not the resident.
    pub fn admits(&self, posture: PerceivedPosture) -> bool {
        let upright = matches!(posture, PerceivedPosture::Standing | PerceivedPosture::Walking);
        if !self.cfg.floor_exit || !upright {
            return true;
        }
        match self.state {
            PersonState::LyingOnFloor => false,
            PersonState::SittingOnFloor => self.since_lying >= self.cfg.rise_min_frames,
            _ => true,
        }
    }

    /// Whether the floor-exit rule (StateConfig::floor_exit) lets `next`
    /// follow the current state after `n` frames of it on end.
    fn rise_allows(&self, next: PersonState, n: u32) -> bool {
        let c = &self.cfg;
        if !c.floor_exit || !upright(next) || n >= c.floor_exit_escape_frames {
            return true;
        }
        match self.state {
            PersonState::LyingOnFloor => false,
            PersonState::SittingOnFloor => self.since_lying >= c.rise_min_frames,
            _ => true,
        }
    }

    /// Where the resident was last seen, floor plan.
    pub fn last_position(&self) -> Option<[f32; 2]> {
        self.last_position
    }

    /// One frame: the resident's sighting, or None. `dist_to_bathroom_door`
    /// gives the distance (m) from a floor point to the bathroom door zone.
    pub fn update(
        &mut self,
        seen: Option<Sighting>,
        dist_to_bathroom_door: impl Fn([f32; 2]) -> f32,
    ) -> PersonState {
        let reach = self.cfg.bathroom_door_m;
        self.update_with_gone_reach(seen, dist_to_bathroom_door, reach)
    }

    /// `update`, the gone rule comparing the last position with `gone_reach_m`
    /// instead of `bathroom_door_m` (the perceiver's hold allowance, A1,
    /// `IdentityConfig::hold_allowance`). Only the distance differs: the gone
    /// rule fires on the same frame (`gone_frames` unseen frames on end), and
    /// InBathroom starts on it, as with `update`.
    pub fn update_with_gone_reach(
        &mut self,
        seen: Option<Sighting>,
        dist_to_bathroom_door: impl Fn([f32; 2]) -> f32,
        gone_reach_m: f32,
    ) -> PersonState {
        let before = self.state;
        match seen {
            Some(s) => {
                self.missing = 0;
                if s.position.is_some() {
                    self.last_position = s.position;
                }
                self.since_lying = if s.posture == PerceivedPosture::LyingOnFloor {
                    0
                } else {
                    self.since_lying.saturating_add(1)
                };
                let next = state_of(s.posture, s.with_aid);
                let c = &self.cfg;
                let need = if !plausible(self.state, next) {
                    c.implausible_confirm_frames.max(c.confirm_frames)
                } else if s.posture.on_floor() {
                    c.floor_confirm_frames
                } else {
                    c.confirm_frames
                };
                let back_at_the_door = c.bathroom_return
                    && self.state == PersonState::InBathroom
                    && upright(next)
                    && (s.from_door || s.position.is_some_and(|p| dist_to_bathroom_door(p) <= c.bathroom_door_m));
                if back_at_the_door {
                    self.state = next;
                    self.confidence = s.confidence;
                    self.candidate = None;
                } else if c.stay_ends_at_door && c.bathroom_return && self.state == PersonState::InBathroom {
                    // B2: only the fast path above ends a stay.
                    self.candidate = None;
                } else if next == self.state {
                    self.candidate = None;
                    self.confidence = 0.8 * self.confidence + 0.2 * s.confidence;
                } else {
                    let (n, sum) = match self.candidate {
                        Some((c, n, sum)) if c == next => (n + 1, sum + s.confidence),
                        _ => (1, s.confidence),
                    };
                    if n >= need && self.rise_allows(next, n) {
                        self.state = next;
                        self.confidence = sum / n as f32;
                        self.candidate = None;
                    } else {
                        self.candidate = Some((next, n, sum));
                    }
                }
            }
            None => {
                self.missing += 1;
                self.since_lying = self.since_lying.saturating_add(1);
                self.candidate = None;
                if self.missing >= self.cfg.gone_frames
                    && !matches!(self.state, PersonState::InBathroom | PersonState::OutOfView)
                {
                    let near_door = self
                        .last_position
                        .is_some_and(|p| dist_to_bathroom_door(p) <= gone_reach_m);
                    self.state = if near_door {
                        PersonState::InBathroom
                    } else {
                        PersonState::OutOfView
                    };
                    // Inferred from where they were last seen, not seen: no
                    // model confidence exists for it (audit B-11).
                    self.confidence = 0.0;
                }
            }
        }
        self.in_state = if self.state == before { self.in_state.saturating_add(1) } else { 0 };
        self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(p: PerceivedPosture) -> Option<Sighting> {
        Some(Sighting {
            posture: p,
            confidence: 0.9,
            with_aid: false,
            position: Some([3.0, 2.0]),
            from_door: false,
        })
    }

    #[test]
    fn needs_sustained_frames_and_longer_for_a_fall() {
        let mut f = StateFilter::new(PersonState::LyingInBed);
        let far = |_| 9.0;
        for _ in 0..CONFIRM_FRAMES - 1 {
            f.update(seen(PerceivedPosture::SittingOnBedEdge), far);
        }
        assert_eq!(f.state(), PersonState::LyingInBed);
        f.update(seen(PerceivedPosture::SittingOnBedEdge), far);
        assert_eq!(f.state(), PersonState::SittingOnBedEdge);
        for _ in 0..FLOOR_CONFIRM_FRAMES - 1 {
            f.update(seen(PerceivedPosture::LyingOnFloor), far);
        }
        assert_eq!(f.state(), PersonState::SittingOnBedEdge);
        f.update(seen(PerceivedPosture::LyingOnFloor), far);
        assert_eq!(f.state(), PersonState::LyingOnFloor);
    }

    #[test]
    fn a_flicker_does_not_change_the_state() {
        let mut f = StateFilter::new(PersonState::LyingInBed);
        let far = |_| 9.0;
        f.update(seen(PerceivedPosture::Standing), far);
        f.update(seen(PerceivedPosture::LyingInBed), far);
        f.update(seen(PerceivedPosture::Standing), far);
        assert_eq!(f.state(), PersonState::LyingInBed);
    }

    /// The bathroom-return rule: in the bathroom, one upright sighting at
    /// the door ends the stay at once; far from the door, or not upright,
    /// the usual `confirm_frames` hold. Off (the default), one sighting at
    /// the door leaves the stay as it was.
    #[test]
    fn the_bathroom_return_rule_ends_the_stay_on_the_first_upright_sighting_at_the_door() {
        let in_bathroom = |cfg: StateConfig| {
            let mut f = StateFilter::with_config(PersonState::Walking, cfg);
            f.update(seen(PerceivedPosture::Walking), |_| 0.4);
            for _ in 0..cfg.gone_frames {
                f.update(None, |_| 0.4);
            }
            assert_eq!(f.state(), PersonState::InBathroom);
            f
        };
        let on = StateConfig { bathroom_return: true, ..StateConfig::default() };
        let mut f = in_bathroom(on);
        f.update(seen(PerceivedPosture::Standing), |_| 0.5);
        assert_eq!(f.state(), PersonState::Standing, "one sighting at the door");
        let mut far = in_bathroom(on);
        far.update(seen(PerceivedPosture::Walking), |_| 1.5);
        assert_eq!(far.state(), PersonState::InBathroom, "far from the door: the usual hold");
        for _ in 1..on.confirm_frames {
            far.update(seen(PerceivedPosture::Walking), |_| 1.5);
        }
        assert_eq!(far.state(), PersonState::Walking);
        let mut low = in_bathroom(on);
        low.update(seen(PerceivedPosture::SittingOnFloor), |_| 0.5);
        assert_eq!(low.state(), PersonState::InBathroom, "not upright: the usual hold");
        let mut off = in_bathroom(StateConfig::default());
        off.update(seen(PerceivedPosture::Standing), |_| 0.5);
        assert_eq!(off.state(), PersonState::InBathroom, "off by default");
        assert!(!StateConfig::default().bathroom_return);
    }

    /// B2 (the C2 development plan's candidate): with the bathroom-return
    /// rule, a stay ends only at the door. One upright sighting at the door
    /// ends it at once, as without B2; one far from the door does not, however
    /// long it is seen (the general confirm path is off); and a resident seen
    /// lying at the door stays InBathroom (B2's stated risk: no Fall from that
    /// state). Without the bathroom-return rule, or off (the default), the
    /// filter is as before.
    #[test]
    fn b2_ends_a_stay_only_at_the_door() {
        let in_bathroom = |cfg: StateConfig| {
            let mut f = StateFilter::with_config(PersonState::Walking, cfg);
            f.update(seen(PerceivedPosture::Walking), |_| 0.4);
            for _ in 0..cfg.gone_frames {
                f.update(None, |_| 0.4);
            }
            assert_eq!(f.state(), PersonState::InBathroom);
            f
        };
        let b2 = StateConfig { bathroom_return: true, stay_ends_at_door: true, ..StateConfig::default() };
        let mut door = in_bathroom(b2);
        door.update(seen(PerceivedPosture::Standing), |_| 0.5);
        assert_eq!(door.state(), PersonState::Standing, "at the door: at once");
        let mut far = in_bathroom(b2);
        for _ in 0..4 * b2.confirm_frames {
            far.update(seen(PerceivedPosture::Walking), |_| 1.5);
        }
        assert_eq!(far.state(), PersonState::InBathroom, "far from the door: never by the confirm path");
        let mut lying = in_bathroom(b2);
        for _ in 0..4 * b2.floor_confirm_frames {
            lying.update(seen(PerceivedPosture::LyingOnFloor), |_| 0.2);
        }
        assert_eq!(lying.state(), PersonState::InBathroom, "lying at the door: B2's risk, no Fall");
        let mut cell = in_bathroom(StateConfig { stay_ends_at_door: false, ..b2 });
        for _ in 0..b2.floor_confirm_frames {
            cell.update(seen(PerceivedPosture::LyingOnFloor), |_| 0.2);
        }
        assert_eq!(cell.state(), PersonState::LyingOnFloor, "without B2 the fall is confirmed");
        let mut no_return = in_bathroom(StateConfig { bathroom_return: false, ..b2 });
        for _ in 0..b2.confirm_frames {
            no_return.update(seen(PerceivedPosture::Walking), |_| 1.5);
        }
        assert_eq!(no_return.state(), PersonState::Walking, "B2 needs the bathroom-return rule");
        assert!(!StateConfig::default().stay_ends_at_door);
    }

    /// The gone rule's reach (`update_with_gone_reach`, the perceiver's A1):
    /// last placed 1.2 m from the door zone, the resident is InBathroom with a
    /// 1.3 m reach and OutOfView with the default 1.0 m, after the same
    /// `gone_frames` unseen frames; `update` is the default reach.
    #[test]
    fn the_gone_rule_compares_the_last_position_with_its_reach() {
        let gone = |reach: Option<f32>| {
            let mut f = StateFilter::new(PersonState::Walking);
            f.update(seen(PerceivedPosture::Walking), |_| 1.2);
            let mut states = Vec::new();
            for _ in 0..GONE_FRAMES {
                states.push(match reach {
                    Some(r) => f.update_with_gone_reach(None, |_| 1.2, r),
                    None => f.update(None, |_| 1.2),
                });
            }
            states
        };
        let walking = vec![PersonState::Walking; GONE_FRAMES as usize - 1];
        assert_eq!(gone(Some(BATHROOM_DOOR_M + 0.3)), [walking.clone(), vec![PersonState::InBathroom]].concat(), "on the same frame");
        assert_eq!(gone(None), [walking.clone(), vec![PersonState::OutOfView]].concat());
        assert_eq!(gone(Some(BATHROOM_DOOR_M)), gone(None));
        assert_eq!(gone(Some(1.1)).last(), Some(&PersonState::OutOfView));
    }

    /// The filter's Debug form names B2 only when it is on: off (the
    /// default), it is the derived form of the fields before it.
    #[test]
    fn b2_shows_in_the_state_config_only_when_on() {
        let c = StateConfig::default();
        let before = format!(
            "StateConfig {{ confirm_frames: {:?}, floor_confirm_frames: {:?}, implausible_confirm_frames: {:?}, gone_frames: {:?}, bathroom_door_m: {:?}, floor_exit: {:?}, rise_min_frames: {:?}, floor_exit_escape_frames: {:?}, bathroom_return: {:?} }}",
            c.confirm_frames, c.floor_confirm_frames, c.implausible_confirm_frames, c.gone_frames, c.bathroom_door_m, c.floor_exit, c.rise_min_frames, c.floor_exit_escape_frames, c.bathroom_return
        );
        assert_eq!(format!("{c:?}"), before);
        let on = StateConfig { stay_ends_at_door: true, ..c };
        assert_eq!(format!("{on:?}"), format!("{}, stay_ends_at_door: true }}", before.strip_suffix(" }").unwrap()));
        assert_eq!(format!("{c:#?}").lines().count(), 11, "the pretty form too");
    }

    #[test]
    fn leaving_by_the_bathroom_door_is_in_the_bathroom() {
        let mut f = StateFilter::new(PersonState::Walking);
        f.update(seen(PerceivedPosture::Walking), |_| 0.4);
        for _ in 0..GONE_FRAMES {
            f.update(None, |_| 0.4);
        }
        assert_eq!(f.state(), PersonState::InBathroom);
        let mut g = StateFilter::new(PersonState::Walking);
        g.update(seen(PerceivedPosture::Walking), |_| 4.0);
        for _ in 0..GONE_FRAMES {
            g.update(None, |_| 4.0);
        }
        assert_eq!(g.state(), PersonState::OutOfView);
        // Inferred, not seen: no confidence is claimed for either (audit B-11).
        assert_eq!(f.confidence(), 0.0);
        assert_eq!(g.confidence(), 0.0);
    }

    #[test]
    fn a_held_state_stands_and_its_confidence_fades() {
        let mut f = StateFilter::new(PersonState::Walking);
        for _ in 0..CONFIRM_FRAMES {
            f.update(seen(PerceivedPosture::Walking), |_| 9.0);
        }
        let c0 = f.confidence();
        for _ in 0..10 {
            assert_eq!(f.hold(), PersonState::Walking);
        }
        assert!(f.confidence() < c0 && f.confidence() > 0.0);
    }

    #[test]
    fn the_plausibility_rule_when_on_holds_lying_to_walking_for_two_seconds() {
        let far = |_| 9.0;
        let cfg = StateConfig {
            implausible_confirm_frames: 10,
            ..StateConfig::default()
        };
        let mut f = StateFilter::with_config(PersonState::LyingInBed, cfg);
        for _ in 0..cfg.confirm_frames {
            f.update(seen(PerceivedPosture::Walking), far);
        }
        assert_eq!(
            f.state(),
            PersonState::LyingInBed,
            "an occlusion is not a bed exit"
        );
        for _ in cfg.confirm_frames..cfg.implausible_confirm_frames {
            f.update(seen(PerceivedPosture::Walking), far);
        }
        assert_eq!(f.state(), PersonState::Walking, "a sustained one is");
        // A fall out of bed is direct, rule on or off.
        let mut g = StateFilter::with_config(PersonState::LyingInBed, cfg);
        for _ in 0..FLOOR_CONFIRM_FRAMES {
            g.update(seen(PerceivedPosture::LyingOnFloor), far);
        }
        assert_eq!(g.state(), PersonState::LyingOnFloor);
    }

    fn on_the_floor(cfg: StateConfig) -> StateFilter {
        let mut f = StateFilter::with_config(PersonState::Walking, cfg);
        for _ in 0..cfg.floor_confirm_frames {
            f.update(seen(PerceivedPosture::LyingOnFloor), |_| 9.0);
        }
        assert_eq!(f.state(), PersonState::LyingOnFloor);
        f
    }

    #[test]
    fn from_lying_on_the_floor_walking_needs_the_sitting_phase_or_ten_seconds() {
        let cfg = StateConfig::default();
        let mut f = on_the_floor(cfg);
        // Walking straight after lying: not a rise, held on the floor...
        for i in 1..cfg.floor_exit_escape_frames {
            f.update(seen(PerceivedPosture::Walking), |_| 9.0);
            assert_eq!(f.state(), PersonState::LyingOnFloor, "walking frame {i}");
        }
        // ...until upright for FLOOR_EXIT_ESCAPE_FRAMES on end.
        f.update(seen(PerceivedPosture::Walking), |_| 9.0);
        assert_eq!(f.state(), PersonState::Walking);
        // A flicker restarts the count.
        let mut g = on_the_floor(cfg);
        for _ in 0..cfg.floor_exit_escape_frames - 1 {
            g.update(seen(PerceivedPosture::Walking), |_| 9.0);
        }
        g.update(seen(PerceivedPosture::LyingOnFloor), |_| 9.0);
        g.update(seen(PerceivedPosture::Walking), |_| 9.0);
        assert_eq!(g.state(), PersonState::LyingOnFloor);
    }

    #[test]
    fn a_rise_through_sitting_is_believed_no_sooner_than_the_fastest_rise() {
        let cfg = StateConfig::default();
        assert_eq!(cfg.rise_min_frames, (RISE_MIN_S * 5.0).ceil() as u32);
        let mut f = on_the_floor(cfg);
        for _ in 0..cfg.floor_confirm_frames {
            f.update(seen(PerceivedPosture::SittingOnFloor), |_| 9.0);
        }
        assert_eq!(f.state(), PersonState::SittingOnFloor, "sitting or kneeling: still on the floor");
        // Standing from sitting: believed once RISE_MIN_FRAMES have passed since lying.
        let mut since = cfg.floor_confirm_frames;
        while since + 1 < cfg.rise_min_frames {
            f.update(seen(PerceivedPosture::Standing), |_| 9.0);
            since += 1;
            assert_eq!(f.state(), PersonState::SittingOnFloor, "{since} frames after lying");
        }
        f.update(seen(PerceivedPosture::Standing), |_| 9.0);
        assert_eq!(f.state(), PersonState::Standing, "{} frames after lying", since + 1);
        // Frames the resident is hidden (held) count as time too.
        let mut g = on_the_floor(cfg);
        for _ in 0..cfg.floor_confirm_frames {
            g.update(seen(PerceivedPosture::SittingOnFloor), |_| 9.0);
        }
        for _ in 0..cfg.rise_min_frames {
            g.hold();
        }
        for _ in 0..cfg.confirm_frames {
            g.update(seen(PerceivedPosture::Standing), |_| 9.0);
        }
        assert_eq!(g.state(), PersonState::Standing);
    }

    #[test]
    fn a_resident_on_the_floor_admits_no_upright_figure_until_they_could_have_risen() {
        let cfg = StateConfig::default();
        let mut f = on_the_floor(cfg);
        assert!(!f.admits(PerceivedPosture::Walking) && !f.admits(PerceivedPosture::Standing));
        assert!(f.admits(PerceivedPosture::SittingOnFloor) && f.admits(PerceivedPosture::LyingOnFloor));
        for _ in 0..cfg.floor_confirm_frames {
            f.update(seen(PerceivedPosture::SittingOnFloor), |_| 9.0);
        }
        assert!(!f.admits(PerceivedPosture::Standing), "sitting up, but not yet RISE_MIN_FRAMES after lying");
        for _ in cfg.floor_confirm_frames..cfg.rise_min_frames {
            f.hold();
        }
        assert!(f.admits(PerceivedPosture::Standing));
        let off = on_the_floor(StateConfig { floor_exit: false, ..cfg });
        assert!(off.admits(PerceivedPosture::Walking));
    }

    #[test]
    fn with_the_floor_exit_rule_off_it_is_v2s_filter() {
        let cfg = StateConfig { floor_exit: false, ..StateConfig::default() };
        let mut f = on_the_floor(cfg);
        for _ in 0..cfg.confirm_frames {
            f.update(seen(PerceivedPosture::Walking), |_| 9.0);
        }
        assert_eq!(f.state(), PersonState::Walking);
        // Bed and chair states are not a rise to standing: never held by the rule.
        let mut g = on_the_floor(StateConfig::default());
        for _ in 0..cfg.confirm_frames {
            g.update(seen(PerceivedPosture::SittingInChair), |_| 9.0);
        }
        assert_eq!(g.state(), PersonState::SittingInChair);
    }

    #[test]
    fn walking_with_the_aid_is_its_own_state() {
        assert_eq!(
            state_of(PerceivedPosture::Walking, true),
            PersonState::WalkingWithAid
        );
        assert_eq!(
            state_of(PerceivedPosture::Walking, false),
            PersonState::Walking
        );
    }
}
