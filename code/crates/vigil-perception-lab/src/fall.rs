//! Event-level fall scoring of the perceiver's resident state over episodes.

use vigil_core::state::PersonState;

/// A fall counts as detected if the alarm state starts within this window
/// after the resident reached the floor, s [D].
pub const DETECT_WINDOW_S: f32 = 30.0;
/// Tolerance for an alarm a little before the labelled floor time (a fall
/// takes about a second), s [D].
pub const EARLY_S: f32 = 1.0;

pub fn on_floor(s: PersonState) -> bool {
    matches!(s, PersonState::LyingOnFloor | PersonState::SittingOnFloor)
}

/// One episode's outcome.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub fall_t: Option<f32>,
    /// Time from reaching the floor to the alarm state, if detected.
    pub time_to_detect_s: Option<f32>,
    pub false_alarms: u32,
    /// Time the episode was scored for false alarms (no fall happening), s.
    pub quiet_s: f32,
}

/// Score a sequence of (t, perceived state) against the true fall time.
pub fn score(states: &[(f32, PersonState)], fall_t: Option<f32>) -> Outcome {
    let mut onsets = Vec::new();
    let mut prev = false;
    for &(t, s) in states {
        let f = on_floor(s);
        if f && !prev {
            onsets.push(t);
        }
        prev = f;
    }
    let end = states.last().map_or(0.0, |x| x.0);
    let start = states.first().map_or(0.0, |x| x.0);
    match fall_t {
        Some(ft) => {
            let hit = onsets
                .iter()
                .copied()
                .find(|&t| t >= ft - EARLY_S && t <= ft + DETECT_WINDOW_S);
            Outcome {
                fall_t,
                time_to_detect_s: hit.map(|t| (t - ft).max(0.0)),
                false_alarms: onsets.iter().filter(|&&t| t < ft - EARLY_S).count() as u32,
                quiet_s: (ft - start).max(0.0),
            }
        }
        None => Outcome {
            fall_t,
            time_to_detect_s: None,
            false_alarms: onsets.len() as u32,
            quiet_s: end - start,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PersonState as S;

    fn seq(v: &[(f32, S)]) -> Vec<(f32, S)> {
        v.to_vec()
    }

    #[test]
    fn a_fall_is_detected_with_its_delay() {
        let s = seq(&[
            (0.0, S::Walking),
            (10.0, S::Walking),
            (11.2, S::LyingOnFloor),
            (20.0, S::LyingOnFloor),
        ]);
        let o = score(&s, Some(10.0));
        assert!((o.time_to_detect_s.unwrap() - 1.2).abs() < 1e-5, "{o:?}");
        assert_eq!(o.false_alarms, 0);
        assert_eq!(o.quiet_s, 10.0);
    }

    #[test]
    fn floor_states_without_a_fall_are_false_alarms() {
        let s = seq(&[
            (0.0, S::Walking),
            (1.0, S::SittingOnFloor),
            (2.0, S::Standing),
            (3.0, S::LyingOnFloor),
        ]);
        let o = score(&s, None);
        assert_eq!(o.false_alarms, 2);
        assert_eq!(o.time_to_detect_s, None);
    }

    #[test]
    fn a_late_alarm_is_a_miss() {
        let s = seq(&[(0.0, S::Walking), (45.0, S::LyingOnFloor)]);
        assert_eq!(score(&s, Some(10.0)).time_to_detect_s, None);
    }
}
