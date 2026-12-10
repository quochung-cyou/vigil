//! Score the room node's nights against the truth of the same nights.
//!
//! Each night's product figures come from the node's epochs; the truth's
//! from the simulator's true states, asleep and in-apartment flags on the
//! same epochs. Both go through the same definitions
//! (vigil_insights::night::sleep_figures), so a difference is the product's
//! error, not a difference of definitions.

use crate::truth;
use serde::Serialize;
use crate::truth::NightTruth;
use vigil_contract::{ActivityEpoch, EpochPlace};
use vigil_insights::clock::{NightWindow, EPOCH_S};
use vigil_insights::night::{sleep_figures, NightConfig, SleepFigures};

/// One night's product-vs-truth comparison.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NightScore {
    pub night: String,
    pub resident_id: String,
    /// In-bed epochs where both had a sleep flag, and the agreement on them.
    pub in_bed_epochs: u32,
    pub sleep_agreement: Option<f32>,
    pub sleep_sensitivity: Option<f32>,
    pub wake_sensitivity: Option<f32>,
    pub onset_error_min: Option<f32>,
    pub final_wake_error_min: Option<f32>,
    pub total_sleep_error_min: Option<f32>,
    pub wake_ups: (u32, u32),
    pub bed_exits: (u32, u32),
    pub bathroom_visits: (u32, u32),
    /// Bathroom and bed-exit events matched within `match_epochs`.
    pub bathroom_matched: u32,
    pub bed_exits_matched: u32,
}

/// Start epochs of events: runs of a place (bathroom) or exits from bed.
fn starts(place: &[EpochPlace], f: &SleepFigures, bathroom: bool) -> Vec<usize> {
    let Some(p) = f.period else { return Vec::new() };
    let mut out = Vec::new();
    for i in p.first + 1..=p.last {
        let hit = if bathroom {
            place[i] == EpochPlace::InBathroom && place[i - 1] != EpochPlace::InBathroom
        } else {
            let bedside = |q: EpochPlace| matches!(q, EpochPlace::InBed | EpochPlace::OnBedEdge);
            !bedside(place[i]) && !matches!(place[i], EpochPlace::NoData | EpochPlace::Unseen) && bedside(place[i - 1])
        };
        if hit {
            out.push(i);
        }
    }
    out
}

/// Greedy one-to-one matches within `tol` epochs.
fn matched(a: &[usize], b: &[usize], tol: usize) -> u32 {
    let mut used = vec![false; b.len()];
    let mut n = 0;
    for &x in a {
        if let Some(j) = (0..b.len()).find(|&j| !used[j] && x.abs_diff(b[j]) <= tol) {
            used[j] = true;
            n += 1;
        }
    }
    n
}

pub fn score_night(
    night: &str,
    resident_id: &str,
    epochs: &[ActivityEpoch],
    truth: &NightTruth,
    window: NightWindow,
    clock0_s: f64,
    duration_s: f64,
    cfg: &NightConfig,
) -> NightScore {
    let t = truth::epochs(window, clock0_s, duration_s, &truth.states, &truth.asleep, &truth.in_apartment, 1.0);
    let place: Vec<EpochPlace> = epochs.iter().map(|e| e.place).collect();
    let asleep: Vec<bool> = epochs.iter().map(|e| e.asleep == Some(true)).collect();
    let scored = epochs.iter().all(|e| e.asleep.is_some());
    let pf = if scored { sleep_figures(&place, &asleep, cfg) } else { SleepFigures::default() };
    let tf = sleep_figures(&t.place, &t.asleep, cfg);
    let (mut n, mut agree, mut ts, mut tsh, mut tw, mut twh) = (0u32, 0u32, 0u32, 0u32, 0u32, 0u32);
    if scored {
        for i in 0..epochs.len().min(t.place.len()) {
            if t.place[i] != EpochPlace::InBed || place[i] != EpochPlace::InBed {
                continue;
            }
            n += 1;
            agree += (asleep[i] == t.asleep[i]) as u32;
            if t.asleep[i] {
                ts += 1;
                tsh += asleep[i] as u32;
            } else {
                tw += 1;
                twh += (!asleep[i]) as u32;
            }
        }
    }
    let frac = |a: u32, b: u32| (b > 0).then(|| a as f32 / b as f32);
    let min = |a: Option<usize>, b: Option<usize>| match (a, b) {
        (Some(a), Some(b)) => Some((a as f32 - b as f32) * EPOCH_S as f32 / 60.0),
        _ => None,
    };
    let tol = 4; // 2 min [D]
    let (pb, tb) = (starts(&place, &pf, true), starts(&t.place, &tf, true));
    let (pe, te) = (starts(&place, &pf, false), starts(&t.place, &tf, false));
    NightScore {
        night: night.into(),
        resident_id: resident_id.into(),
        in_bed_epochs: n,
        sleep_agreement: frac(agree, n),
        sleep_sensitivity: frac(tsh, ts),
        wake_sensitivity: frac(twh, tw),
        onset_error_min: min(pf.onset, tf.onset),
        final_wake_error_min: min(pf.final_sleep, tf.final_sleep),
        total_sleep_error_min: (scored && tf.period.is_some())
            .then(|| (pf.total_sleep_epochs as f32 - tf.total_sleep_epochs as f32) * EPOCH_S as f32 / 60.0),
        wake_ups: (pf.wake_ups, tf.wake_ups),
        bed_exits: (pf.bed_exits, tf.bed_exits),
        bathroom_visits: (pf.bathroom_visits, tf.bathroom_visits),
        bathroom_matched: matched(&pb, &tb, tol),
        bed_exits_matched: matched(&pe, &te, tol),
    }
}

/// Totals over nights for the write-up.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub nights: u32,
    pub nights_with_sleep_period: u32,
    pub in_bed_epochs: u32,
    pub sleep_agreement: Option<f32>,
    pub median_abs_onset_error_min: Option<f32>,
    pub median_abs_final_wake_error_min: Option<f32>,
    pub bathroom_precision: Option<f32>,
    pub bathroom_recall: Option<f32>,
    pub bed_exit_precision: Option<f32>,
    pub bed_exit_recall: Option<f32>,
}

fn median_abs(v: impl Iterator<Item = f32>) -> Option<f32> {
    let mut v: Vec<f32> = v.map(f32::abs).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some(v[v.len() / 2])
}

pub fn totals(s: &[NightScore]) -> Totals {
    let sum = |f: &dyn Fn(&NightScore) -> u32| s.iter().map(f).sum::<u32>();
    let frac = |a: u32, b: u32| (b > 0).then(|| a as f32 / b as f32);
    let agree: f32 = s.iter().filter_map(|x| x.sleep_agreement.map(|a| a * x.in_bed_epochs as f32)).sum();
    let n = sum(&|x| x.in_bed_epochs);
    Totals {
        nights: s.len() as u32,
        nights_with_sleep_period: s.iter().filter(|x| x.onset_error_min.is_some()).count() as u32,
        in_bed_epochs: n,
        sleep_agreement: (n > 0).then(|| agree / n as f32),
        median_abs_onset_error_min: median_abs(s.iter().filter_map(|x| x.onset_error_min)),
        median_abs_final_wake_error_min: median_abs(s.iter().filter_map(|x| x.final_wake_error_min)),
        bathroom_precision: frac(sum(&|x| x.bathroom_matched), sum(&|x| x.bathroom_visits.0)),
        bathroom_recall: frac(sum(&|x| x.bathroom_matched), sum(&|x| x.bathroom_visits.1)),
        bed_exit_precision: frac(sum(&|x| x.bed_exits_matched), sum(&|x| x.bed_exits.0)),
        bed_exit_recall: frac(sum(&|x| x.bed_exits_matched), sum(&|x| x.bed_exits.1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::truth::{FlagChange, StateChange};
    use vigil_core::state::PersonState as S;

    fn epoch(start: f64, place: EpochPlace, asleep: bool) -> ActivityEpoch {
        ActivityEpoch {
            start_s: start as f32,
            place,
            frames: 150,
            movement: 0,
            carer: false,
            breathing_bpm: None,
            asleep: Some(asleep),
            walked_m: 0.0,
            walking_s: 0.0,
            aid_walking_s: 0.0,
            sit_to_stand: 0,
            radar_motion: 0,
        }
    }

    #[test]
    fn a_perfect_product_scores_perfectly() {
        // 3 h window; in bed 0-170 min, asleep 10-80 and 90-160 min, bathroom 80-85 min.
        let w = NightWindow { start_s: 0.0, end_s: 3.0 * 3600.0 };
        let truth = NightTruth {
            states: vec![
                StateChange { t: 0.0, state: S::LyingInBed },
                StateChange { t: 80.0 * 60.0, state: S::InBathroom },
                StateChange { t: 85.0 * 60.0, state: S::LyingInBed },
                StateChange { t: 170.0 * 60.0, state: S::Standing },
            ],
            asleep: vec![
                FlagChange { t: 10.0 * 60.0, on: true },
                FlagChange { t: 80.0 * 60.0, on: false },
                FlagChange { t: 90.0 * 60.0, on: true },
                FlagChange { t: 160.0 * 60.0, on: false },
            ],
            in_apartment: vec![FlagChange { t: 0.0, on: true }],
            reference_alerts: vec![],
            aid_deliveries: vec![],
            pendant_presses: vec![],
        };
        let t = truth::epochs(w, 0.0, w.end_s, &truth.states, &truth.asleep, &truth.in_apartment, 1.0);
        let epochs: Vec<ActivityEpoch> =
            (0..w.epochs()).map(|i| epoch(i as f64 * 30.0, t.place[i], t.asleep[i])).collect();
        let cfg = NightConfig { min_sleep_s: 1800.0, ..NightConfig::default() };
        let s = score_night("n", "r", &epochs, &truth, w, 0.0, w.end_s, &cfg);
        assert_eq!(s.sleep_agreement, Some(1.0));
        assert_eq!(s.onset_error_min, Some(0.0));
        assert_eq!(s.bathroom_visits, (1, 1));
        assert_eq!(s.bathroom_matched, 1);
        let tot = totals(&[s]);
        assert_eq!(tot.bathroom_recall, Some(1.0));
    }
}
