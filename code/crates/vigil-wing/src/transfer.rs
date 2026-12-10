//! The pelvis between two settled places (in bed, sitting up in bed, the
//! bed edge, the standing point by the bed, a seat and the spot in front of
//! it): moved over the posture change's time, never in one step (#79).
//!
//! A posture change takes the behaviour model's time for it (vigil-world
//! `Script`, [D]): sitting up in bed `sit_up_s`, moving to the bed edge or
//! lying back down from it `to_edge_s`, standing up `stand_up_s`. Sitting
//! down takes `stand_up_s` too [D: no separate timing; standing up and
//! sitting down are taken as equally long]. Between standing and lying the
//! pelvis goes by the bed edge (sit down, then lie back; or the reverse).
//! Each leg is at least as long as walking it would take, so the pelvis is
//! never faster than the resident walks, which is the night check's bound
//! (`motion::pelvis_faults`).
//!
//! The drawn body: vigil-body cross-fades the old state's clip into the
//! new one over `CROSSFADE_S` while the pelvis moves. There is no
//! sit-to-stand clip yet (no owner), so the figure takes its new posture
//! early and slides the rest of the way (docs/RESIDENTS.md).

use vigil_core::state::PersonState;
use vigil_world::apartment::Places;
use vigil_world::resident::script::Script;

/// A pelvis path started at `t0`: from `from`, each leg to its point over its seconds.
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Transfer {
    t0: f32,
    from: [f32; 2],
    legs: Vec<([f32; 2], f32)>,
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

impl Transfer {
    /// The path for a change from `state` at `from` to `to_state` at `to`.
    /// `places`: the resident's bed places; `walk_speed_m_s`: no leg is faster.
    pub fn new(t0: f32, from: [f32; 2], state: PersonState, to: [f32; 2], to_state: PersonState, places: &Places, s: &Script, walk_speed_m_s: f32) -> Transfer {
        use PersonState::*;
        let lying = |x: PersonState| x == LyingInBed;
        let up = |x: PersonState| matches!(x, Standing | Walking | WalkingWithAid);
        let seated = |x: PersonState| matches!(x, SittingOnBedEdge | SittingInChair);
        let mut pts: Vec<([f32; 2], f32)> = match (state, to_state) {
            (a, b) if (lying(a) && b == SittingInBed) || (a == SittingInBed && lying(b)) => vec![(to, s.sit_up_s)],
            (a, b) if (lying(a) || a == SittingInBed) && b == SittingOnBedEdge => vec![(to, s.to_edge_s)],
            (a, b) if a == SittingOnBedEdge && (lying(b) || b == SittingInBed) => vec![(to, s.to_edge_s)],
            (a, b) if up(a) && lying(b) => vec![(places.bed_edge, s.stand_up_s), (to, s.to_edge_s)],
            (a, b) if (lying(a) || a == SittingInBed) && up(b) => vec![(places.bed_edge, s.to_edge_s), (to, s.stand_up_s)],
            (a, b) if seated(a) && up(b) => vec![(to, s.stand_up_s)],
            (a, b) if up(a) && (seated(b) || b == SittingInBed) => vec![(to, s.stand_up_s)],
            // Any other change of place: no faster than walking.
            _ => vec![(to, 0.0)],
        };
        let mut at = from;
        for (p, secs) in pts.iter_mut() {
            *secs = secs.max(dist(at, *p) / walk_speed_m_s);
            at = *p;
        }
        Transfer { t0, from, legs: pts }
    }

    /// Where the pelvis is at `t`.
    pub fn at(&self, t: f32) -> [f32; 2] {
        let mut start = self.t0;
        let mut a = self.from;
        for &(b, secs) in &self.legs {
            if t < start + secs {
                let u = ((t - start) / secs).clamp(0.0, 1.0);
                return [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u];
            }
            start += secs;
            a = b;
        }
        a
    }

    /// Where it ends.
    pub fn to(&self) -> [f32; 2] {
        self.legs.last().map_or(self.from, |l| l.0)
    }

    /// When it ends, seconds.
    pub fn end_t(&self) -> f32 {
        self.t0 + self.legs.iter().map(|l| l.1).sum::<f32>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PersonState::*;

    fn places() -> Places {
        vigil_world::apartment::build().places
    }

    #[test]
    fn standing_up_takes_the_stand_up_time_and_moves_steadily() {
        let (p, s) = (places(), Script::default());
        let tr = Transfer::new(10.0, p.bed_edge, SittingOnBedEdge, p.standing_at_bed, Standing, &p, &s, 0.30);
        assert!((tr.end_t() - 12.5).abs() < 1e-5, "{}", tr.end_t());
        assert_eq!(tr.at(10.0), p.bed_edge);
        assert_eq!(tr.at(12.5), p.standing_at_bed);
        let mid = tr.at(11.25);
        assert!((dist(mid, p.bed_edge) - dist(p.bed_edge, p.standing_at_bed) / 2.0).abs() < 1e-4);
    }

    #[test]
    fn standing_to_lying_goes_by_the_bed_edge() {
        let (p, s) = (places(), Script::default());
        let tr = Transfer::new(0.0, p.standing_at_bed, Standing, p.in_bed, LyingInBed, &p, &s, 0.30);
        assert_eq!(tr.at(s.stand_up_s), p.bed_edge);
        assert_eq!(tr.at(tr.end_t()), p.in_bed);
        assert!((tr.end_t() - (s.stand_up_s + s.to_edge_s)).abs() < 1e-5);
    }

    #[test]
    fn no_leg_is_faster_than_walking() {
        let (p, s) = (places(), Script::default());
        // A slow walker: 0.05 m/s makes every leg take at least its walk.
        let tr = Transfer::new(0.0, p.bed_edge, SittingOnBedEdge, p.standing_at_bed, Standing, &p, &s, 0.05);
        assert!((tr.end_t() - dist(p.bed_edge, p.standing_at_bed) / 0.05).abs() < 1e-3);
        // An unlisted change still moves at walking speed, not in a step.
        let tr = Transfer::new(0.0, [0.0, 0.0], Kneeling, [0.3, 0.4], Standing, &p, &s, 0.25);
        assert!((tr.end_t() - 2.0).abs() < 1e-5);
    }
}
