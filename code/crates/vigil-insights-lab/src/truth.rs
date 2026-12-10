//! The simulator's truth on the same 30 s epochs as the product (scoring
//! only; the product never sees it).
//!
//! The place of an epoch is the majority, by time, of the true state's place
//! (the same mapping as the product's, crate vigil_insights::epoch), with
//! "not in the apartment" as out of room. Asleep is the majority of the
//! true asleep flag.

pub use vigil_contract::{FlagChange, NightTruth, StateChange};
use vigil_contract::EpochPlace;
use vigil_core::state::PersonState as S;
use vigil_insights::clock::{NightWindow, EPOCH_S};

/// The place a true state stands for.
pub fn place_of(s: S, in_apartment: bool) -> EpochPlace {
    if !in_apartment {
        return EpochPlace::OutOfRoom;
    }
    match s {
        S::LyingInBed | S::SittingInBed => EpochPlace::InBed,
        S::SittingOnBedEdge => EpochPlace::OnBedEdge,
        S::SittingInChair | S::SittingInWheelchair | S::Standing | S::WalkingWithAid | S::Walking => EpochPlace::UpInRoom,
        S::Kneeling | S::SittingOnFloor | S::LyingOnFloor => EpochPlace::OnFloor,
        S::InBathroom => EpochPlace::InBathroom,
        S::InCommonArea | S::OutOfView => EpochPlace::OutOfRoom,
    }
}

/// Value of a step function at time `t` (the last change at or before t).
fn at<T: Copy>(changes: &[(f64, T)], t: f64, default: T) -> T {
    match changes.partition_point(|(ct, _)| *ct <= t) {
        0 => default,
        i => changes[i - 1].1,
    }
}

/// Truth per epoch over `window`: places and asleep flags. Changes are in
/// run time; `clock0_s` is the night clock of run time 0. Sampled every
/// `step_s` within each epoch.
pub struct TruthEpochs {
    pub place: Vec<EpochPlace>,
    pub asleep: Vec<bool>,
    /// The epoch lies inside the simulated run.
    pub covered: Vec<bool>,
}

pub fn epochs(
    window: NightWindow,
    clock0_s: f64,
    duration_s: f64,
    states: &[StateChange],
    asleep: &[FlagChange],
    in_apartment: &[FlagChange],
    step_s: f64,
) -> TruthEpochs {
    let st: Vec<(f64, S)> = states.iter().map(|c| (clock0_s + c.t as f64, c.state)).collect();
    let sl: Vec<(f64, bool)> = asleep.iter().map(|c| (clock0_s + c.t as f64, c.on)).collect();
    let ap: Vec<(f64, bool)> = in_apartment.iter().map(|c| (clock0_s + c.t as f64, c.on)).collect();
    let (run0, run1) = (clock0_s, clock0_s + duration_s);
    let n = window.epochs();
    let mut out = TruthEpochs { place: Vec::with_capacity(n), asleep: Vec::with_capacity(n), covered: Vec::with_capacity(n) };
    let k = (EPOCH_S / step_s).round().max(1.0) as usize;
    for i in 0..n {
        let e0 = window.epoch_start_s(i);
        let mut counts = [0usize; 8];
        let mut sleep = 0usize;
        let mut inside = 0usize;
        for j in 0..k {
            let t = e0 + (j as f64 + 0.5) * EPOCH_S / k as f64;
            if t < run0 || t >= run1 {
                continue;
            }
            inside += 1;
            let p = place_of(at(&st, t, S::OutOfView), at(&ap, t, true));
            counts[slot(p)] += 1;
            sleep += at(&sl, t, false) as usize;
        }
        let covered = inside * 2 >= k;
        let place = if covered { PLACES[argmax(&counts)] } else { EpochPlace::NoData };
        out.place.push(place);
        out.asleep.push(covered && sleep * 2 > inside);
        out.covered.push(covered);
    }
    out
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

fn slot(p: EpochPlace) -> usize {
    PLACES.iter().position(|q| *q == p).unwrap_or(7)
}

fn argmax(c: &[usize; 8]) -> usize {
    let mut best = 0;
    for i in 1..8 {
        if c[i] > c[best] {
            best = i;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn majority_place_and_sleep_per_epoch() {
        let w = NightWindow { start_s: 0.0, end_s: 120.0 };
        let states = vec![
            StateChange { t: 0.0, state: S::LyingInBed },
            StateChange { t: 40.0, state: S::Standing },
            StateChange { t: 70.0, state: S::InBathroom },
        ];
        let asleep = vec![FlagChange { t: 0.0, on: true }, FlagChange { t: 20.0, on: false }];
        let t = epochs(w, 0.0, 100.0, &states, &asleep, &[], 0.5);
        assert_eq!(t.place, vec![EpochPlace::InBed, EpochPlace::UpInRoom, EpochPlace::InBathroom, EpochPlace::NoData]);
        assert_eq!(t.asleep, vec![true, false, false, false]);
        assert_eq!(t.covered, vec![true, true, true, false]);
    }
}
