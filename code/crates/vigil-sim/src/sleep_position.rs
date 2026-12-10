//! How a person lies in bed through the night: position and place on the mattress.
//!
//! - Position shifts: 2.1 per hour at age 65–80 (De Koninck et al., Sleep
//!   1992;15:143, PMID 1579788) [P], as a Poisson process [D].
//! - Prone positions all but disappear with age and the right side is
//!   preferred, "very marked in the elderly" (same study) [P direction];
//!   the shares below are [D].
//! - Place on the mattress: across ±0.20 m and along ±0.10 m of the
//!   nominal sleeping place, uniform [D] (a 0.95 m wide bed).
//! - A shift is a gross body movement lasting 3–8 s [D].

use crate::respiration::BodyPosition;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use rand_distr::{Distribution, Exp};

/// Position shifts per hour at age 65–80 (De Koninck 1992) [P].
pub const SHIFTS_PER_H: f64 = 2.1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BedPose {
    pub position: BodyPosition,
    /// Offset of the chest from the nominal sleeping place, across the bed, m.
    pub across_m: f64,
    /// Offset along the bed (towards the foot end positive), m.
    pub along_m: f64,
}

impl BedPose {
    pub const NOMINAL: BedPose = BedPose { position: BodyPosition::Supine, across_m: 0.0, along_m: 0.0 };
}

/// The pose now and whether a shift is under way (with the pose it ends in).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoseNow {
    pub pose: BedPose,
    /// Fraction of the way through a shift (None when still).
    pub shifting: Option<f64>,
    pub from: BedPose,
}

pub struct SleepPositions {
    rng: ChaCha8Rng,
    current: BedPose,
    from: BedPose,
    shift_t0: f64,
    shift_t1: f64,
    next_shift: f64,
    last_t: f64,
}

impl SleepPositions {
    pub fn new(seed: u64, t0: f64) -> Self {
        let mut rng = ChaCha8Rng::seed_from_u64(seed ^ 0x706f_7365);
        let first = draw_pose(&mut rng);
        let next = t0 + Exp::new(SHIFTS_PER_H / 3600.0).unwrap().sample(&mut rng);
        SleepPositions { rng, current: first, from: first, shift_t0: f64::NEG_INFINITY, shift_t1: f64::NEG_INFINITY, next_shift: next, last_t: t0 }
    }

    /// Advance to `t` (non-decreasing) and return the pose now.
    pub fn at(&mut self, t: f64) -> PoseNow {
        assert!(t >= self.last_t - 1e-9, "time went backwards");
        self.last_t = t;
        while t >= self.next_shift {
            let start = self.next_shift;
            let dur = self.rng.gen_range(3.0..8.0);
            self.from = self.current;
            self.current = draw_pose(&mut self.rng);
            self.shift_t0 = start;
            self.shift_t1 = start + dur;
            self.next_shift = self.shift_t1 + Exp::new(SHIFTS_PER_H / 3600.0).unwrap().sample(&mut self.rng);
        }
        let shifting = (t >= self.shift_t0 && t < self.shift_t1).then(|| (t - self.shift_t0) / (self.shift_t1 - self.shift_t0));
        PoseNow { pose: self.current, shifting, from: self.from }
    }
}

fn draw_pose(rng: &mut ChaCha8Rng) -> BedPose {
    // Right preferred, prone rare (De Koninck direction) [P]; shares [D].
    let u: f64 = rng.gen();
    let position = if u < 0.45 {
        BodyPosition::RightLateral
    } else if u < 0.70 {
        BodyPosition::LeftLateral
    } else if u < 0.97 {
        BodyPosition::Supine
    } else {
        BodyPosition::Prone
    };
    BedPose { position, across_m: rng.gen_range(-0.20..0.20), along_m: rng.gen_range(-0.10..0.10) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_rate_matches_the_source() {
        let mut s = SleepPositions::new(1, 0.0);
        let mut shifts = 0;
        let mut was = false;
        let hours = 200.0;
        let mut t = 0.0;
        while t < hours * 3600.0 {
            let now = s.at(t);
            let sh = now.shifting.is_some();
            if sh && !was {
                shifts += 1;
            }
            was = sh;
            t += 1.0;
        }
        let per_h = shifts as f64 / hours;
        assert!((per_h - SHIFTS_PER_H).abs() < 0.3, "{per_h}");
    }
}
