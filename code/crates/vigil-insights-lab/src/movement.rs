//! Can the room node's movement tell sleep from wake on these nights?
//!
//! The check before any sleep fit: among in-bed epochs, how often the
//! camera saw body movement (and the radar's report gate flagged motion)
//! while the resident was truly asleep and while truly awake. A
//! movement-based sleep model (crate::fit) can only work when awake in-bed
//! epochs move clearly more often than asleep ones.
//!
//! Separable [D]: the awake rate's Wilson 95 % lower bound lies above the
//! asleep rate's Wilson 95 % upper bound (Wilson 1927, the score interval
//! for a binomial proportion; z = 1.959964 for 95 %). Non-overlapping 95 %
//! intervals are a conservative test of a difference.

use serde::Serialize;
use vigil_contract::{ActivityEpoch, EpochPlace};

/// Two-sided 95 % normal quantile.
const Z95: f64 = 1.959964;

/// Wilson score interval for `k` of `n`, 95 %.
pub fn wilson(k: u32, n: u32) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let (k, n) = (k as f64, n as f64);
    let p = k / n;
    let z2 = Z95 * Z95;
    let centre = (p + z2 / (2.0 * n)) / (1.0 + z2 / n);
    let half = Z95 * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt() / (1.0 + z2 / n);
    ((centre - half).max(0.0), (centre + half).min(1.0))
}

/// A count and its rate with the Wilson interval.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rate {
    pub count: u32,
    pub of: u32,
    pub rate: f64,
    pub lo95: f64,
    pub hi95: f64,
}

impl Rate {
    pub fn new(count: u32, of: u32) -> Rate {
        let (lo95, hi95) = wilson(count, of);
        Rate { count, of, rate: if of > 0 { count as f64 / of as f64 } else { 0.0 }, lo95, hi95 }
    }
}

/// In-bed epochs of one class (truly asleep or truly awake).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassMovement {
    pub epochs: u32,
    /// Epochs with any camera body movement (crate vigil_insights::epoch).
    pub camera: Rate,
    /// Epochs with at least one radar estimate flagged Motion.
    pub radar: Rate,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Breakdown {
    pub asleep: ClassMovement,
    pub awake: ClassMovement,
    /// Camera movement separates the classes (see the module docs).
    pub separable: bool,
}

/// One night's epochs (the room node's) and the true asleep flag per epoch.
pub struct NightEpochs<'a> {
    pub epochs: &'a [ActivityEpoch],
    pub truth_asleep: &'a [bool],
}

pub fn breakdown(nights: &[NightEpochs]) -> Breakdown {
    // [epochs, camera moving, radar motion] for asleep (0) and awake (1).
    let mut c = [[0u32; 3]; 2];
    for n in nights {
        for (e, &asleep) in n.epochs.iter().zip(n.truth_asleep) {
            if e.place != EpochPlace::InBed {
                continue;
            }
            let k = usize::from(!asleep);
            c[k][0] += 1;
            c[k][1] += u32::from(e.movement > 0);
            c[k][2] += u32::from(e.radar_motion > 0);
        }
    }
    let class = |k: usize| ClassMovement {
        epochs: c[k][0],
        camera: Rate::new(c[k][1], c[k][0]),
        radar: Rate::new(c[k][2], c[k][0]),
    };
    let (asleep, awake) = (class(0), class(1));
    Breakdown { asleep, awake, separable: awake.epochs > 0 && asleep.epochs > 0 && awake.camera.lo95 > asleep.camera.hi95 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn epoch(movement: u16) -> ActivityEpoch {
        ActivityEpoch {
            start_s: 0.0,
            place: EpochPlace::InBed,
            frames: 150,
            movement,
            carer: false,
            breathing_bpm: None,
            asleep: None,
            walked_m: 0.0,
            walking_s: 0.0,
            aid_walking_s: 0.0,
            sit_to_stand: 0,
            radar_motion: 0,
        }
    }

    #[test]
    fn wilson_matches_its_closed_form() {
        // 5 of 124: p = 0.0403; Wilson 95 % = [0.0173, 0.0911].
        let (lo, hi) = wilson(5, 124);
        assert!((lo - 0.0173).abs() < 5e-4 && (hi - 0.0911).abs() < 5e-4, "{lo} {hi}");
        // 0 of 126: [0, 0.0296].
        let (lo, hi) = wilson(0, 126);
        assert!(lo == 0.0 && (hi - 0.0296).abs() < 5e-4, "{hi}");
    }

    #[test]
    fn the_unpublished_stage_one_night_is_not_separable() {
        // Its in-bed counts: asleep 0 of 126 moving, awake 5 of 124.
        let mut epochs = Vec::new();
        let mut truth = Vec::new();
        for _ in 0..126 {
            epochs.push(epoch(0));
            truth.push(true);
        }
        for i in 0..124 {
            epochs.push(epoch(if i < 5 { 3 } else { 0 }));
            truth.push(false);
        }
        let b = breakdown(&[NightEpochs { epochs: &epochs, truth_asleep: &truth }]);
        assert_eq!((b.asleep.camera.count, b.awake.camera.count), (0, 5));
        assert!(!b.separable);
    }

    #[test]
    fn clearly_moving_wake_is_separable() {
        let epochs: Vec<_> = (0..200).map(|i| epoch(if i >= 100 && i % 2 == 0 { 4 } else { u16::from(i == 3) })).collect();
        let truth: Vec<bool> = (0..200).map(|i| i < 100).collect();
        let b = breakdown(&[NightEpochs { epochs: &epochs, truth_asleep: &truth }]);
        assert!(b.separable, "{b:?}");
    }
}
