//! The product's report gate, chosen on the validation split only.
//!
//! The objective was fixed before the first run and amended before the
//! re-selection run, for ledger N-36 (docs/results/breathing_gate_preregistration.md
//! section 3) [D]. The gates of the grid below with at least
//! [`MIN_REPORTED`] reported validation estimates are the candidates. A
//! candidate must meet both constraints on its reported estimates:
//! - (a) the respiration target of docs/PLAN.md G4: MAE ≤ 1 breath/min;
//! - (b) the day's acceptance check's own test (vigil_radar::acceptance):
//!   k of n more than L from truth, with P(Binomial(n, 0.05) ≥ k) at least
//!   BREATHING_ALPHA split over the day's radar sources.
//!
//! Of those, the one that reports the most estimates; ties go to the lower
//! 95th percentile error. If none meets both, no gate is chosen (before the
//! amendment the lowest MAE was taken). The chosen gate is then applied once
//! to the test split.

use crate::bland_altman::{agreement, Agreement};
use crate::night::EstimateRecord;
use serde::Serialize;
use vigil_radar::acceptance::{self, RadarSource};

/// The pre-registration of the objective and its amendments.
pub const PREREGISTRATION: &str = "docs/results/breathing_gate_preregistration.md";

/// PLAN G4 respiration target, breaths per minute (MAE against belts).
pub const MAE_TARGET_BPM: f64 = 1.0;

/// Fewest reported validation estimates for a candidate gate.
pub const MIN_REPORTED: usize = 20;

/// L of constraint (b) in the ceiling radar's selection, breaths per minute:
/// VALIDATED_LOA_BPM at e2a35653, at which the day check failed
/// (docs/results/breathing_gate_preregistration.md section 3). It stays 4.0
/// for this selection whatever VALIDATED_LOA_BPM is re-derived to (section 4
/// step 5) [D], so it is a number here, not that constant.
pub const CEILING_SELECTION_LOA_BPM: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gate {
    pub min_motion_snr_db: f64,
    pub min_quality: f64,
    pub max_fast_share: f64,
}

impl Gate {
    /// Same order as the product (vigil-radar finish()).
    pub fn passes(&self, r: &EstimateRecord) -> bool {
        r.fast_share <= self.max_fast_share && r.motion_snr_db >= self.min_motion_snr_db && r.quality >= self.min_quality
    }
    pub const OPEN: Gate = Gate { min_motion_snr_db: f64::NEG_INFINITY, min_quality: 0.0, max_fast_share: 1.0 };
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GateScore {
    pub gate: Gate,
    pub produced: usize,
    pub reported: usize,
    /// Reported / produced.
    pub share_reported: f64,
    pub agreement: Agreement,
}

pub fn score(records: &[EstimateRecord], gate: Gate) -> GateScore {
    let pairs: Vec<(f64, f64)> = records.iter().filter(|r| gate.passes(r)).map(|r| (r.rate_bpm, r.truth_bpm)).collect();
    let produced = records.len();
    GateScore { gate, produced, reported: pairs.len(), share_reported: pairs.len() as f64 / produced.max(1) as f64, agreement: agreement(&pairs) }
}

pub fn grid() -> Vec<Gate> {
    let snr = [f64::NEG_INFINITY, 0.0, 3.0, 6.0, 9.0, 12.0, 15.0, 20.0];
    let quality = [0.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0, 12.0, 15.0];
    let fast = [1.0, 0.1, 0.05, 0.02, 0.0];
    let mut v = Vec::new();
    for &s in &snr {
        for &q in &quality {
            for &f in &fast {
                v.push(Gate { min_motion_snr_db: s, min_quality: q, max_fast_share: f });
            }
        }
    }
    v
}

/// The objective's parameters (the module comment has it in words).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Objective {
    /// Constraint (a): the reported estimates' MAE at most this, bpm.
    pub mae_target_bpm: f64,
    /// Constraint (b)'s limit L, bpm.
    pub loa_bpm: f32,
    /// The radar sources constraint (b)'s alpha is split over: the day check's
    /// (vigil_radar::acceptance::RadarSource::ALL).
    pub sources: usize,
    /// Fewest reported validation estimates for a candidate.
    pub min_reported: usize,
}

impl Objective {
    /// The ceiling radar's selection (the pre-registration's section 3).
    pub const CEILING: Objective = Objective { mae_target_bpm: MAE_TARGET_BPM, loa_bpm: CEILING_SELECTION_LOA_BPM, sources: RadarSource::ALL.len(), min_reported: MIN_REPORTED };

    /// The same objective with another L: the robot's head radar's own
    /// re-validation takes HEAD_VALIDATED_LOA_BPM (section 3's last point).
    pub fn with_limit(loa_bpm: f32) -> Objective {
        Objective { loa_bpm, ..Objective::CEILING }
    }

    /// Constraint (b)'s bar on P.
    pub fn threshold(&self) -> f64 {
        acceptance::threshold(self.sources)
    }

    /// The objective in words, every number its own.
    pub fn text(&self) -> String {
        format!(
            "maximise the share of estimates reported, among the gates with at least {} reported validation estimates that meet both (a) MAE <= {:.1} breath/min (docs/PLAN.md G4) and (b) the day acceptance check's test: k of the n reported estimates more than {:.1} breath/min from truth, with P(Binomial(n, {}) >= k) >= {}; ties: lower 95th percentile error; if no gate meets both, none is chosen; fixed before the first run, amended before the re-selection run ({PREREGISTRATION})",
            self.min_reported,
            self.mae_target_bpm,
            self.loa_bpm,
            acceptance::OUTSIDE_LOA_SHARE,
            self.threshold()
        )
    }
}

/// A gate on a split's records: its score, and constraint (b)'s count and test.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    #[serde(flatten)]
    pub score: GateScore,
    /// Reported estimates more than the objective's L from truth, counted in
    /// f32 as the day check counts (vigil_radar::acceptance::outside_limit).
    pub outside: usize,
    /// P(Binomial(reported, OUTSIDE_LOA_SHARE) >= outside). In `choose`, only
    /// where constraint (a) holds (only there can (b) decide); `evaluate`
    /// always gives it.
    pub p_value: Option<f64>,
    /// Constraint (a).
    pub meets_mae: bool,
    /// Constraint (b), where P was computed.
    pub meets_limit: Option<bool>,
}

impl Candidate {
    pub fn meets_both(&self) -> bool {
        self.meets_mae && self.meets_limit == Some(true)
    }
}

fn candidate(records: &[EstimateRecord], score: GateScore, obj: &Objective, p_always: bool) -> Candidate {
    let gate = score.gate;
    // The records hold the product's f32 rate exactly and the simulator's f64
    // truth: as f32 they are the numbers a recorded day's samples hold.
    let (n, outside) = acceptance::count_outside(records.iter().filter(|r| gate.passes(r)).map(|r| (r.rate_bpm as f32, r.truth_bpm as f32)), obj.loa_bpm);
    assert_eq!(n, score.reported, "the same reported estimates");
    let meets_mae = score.agreement.mae <= obj.mae_target_bpm;
    let p_value = (meets_mae || p_always).then(|| acceptance::p_value(n, outside));
    let meets_limit = p_value.map(|p| p >= obj.threshold());
    Candidate { score, outside, p_value, meets_mae, meets_limit }
}

/// A gate on a split, with constraint (b)'s P always (the test split at the chosen gate).
pub fn evaluate(records: &[EstimateRecord], gate: Gate, obj: &Objective) -> Candidate {
    candidate(records, score(records, gate), obj, true)
}

/// What the objective chose on validation.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    /// The most reported among the candidates that meet (a) and (b); None if none meets both.
    pub chosen: Option<Candidate>,
    /// The gate constraint (a) alone would choose: the objective before the
    /// amendment, without its fallback; None if none meets (a).
    pub mae_only: Option<Candidate>,
    /// Every candidate, in grid order.
    pub candidates: Vec<Candidate>,
}

/// The most reported; ties to the lower 95th percentile error (the order the
/// objective had before the amendment, unchanged).
fn best<'a>(candidates: impl Iterator<Item = &'a Candidate>) -> Option<Candidate> {
    candidates
        .max_by(|a, b| a.score.reported.cmp(&b.score.reported).then(b.score.agreement.p95_abs.partial_cmp(&a.score.agreement.p95_abs).unwrap()))
        .cloned()
}

/// Choose on the validation records.
pub fn choose(val: &[EstimateRecord], obj: &Objective) -> Choice {
    let candidates: Vec<Candidate> = grid()
        .into_iter()
        .map(|g| score(val, g))
        .filter(|s| s.reported >= obj.min_reported)
        .map(|s| candidate(val, s, obj, false))
        .collect();
    Choice { chosen: best(candidates.iter().filter(|c| c.meets_both())), mae_only: best(candidates.iter().filter(|c| c.meets_mae)), candidates }
}

/// VALIDATED_LOA_BPM by its rule (vigil-radar breathing.rs): the larger
/// magnitude of the 95 % limits of agreement, rounded up to 0.1 breath/min.
pub fn validated_loa_bpm(a: &Agreement) -> f64 {
    (a.loa_low.abs().max(a.loa_high.abs()) * 10.0).ceil() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(err: f64, motion_snr_db: f64, quality: f64, fast_share: f64) -> EstimateRecord {
        EstimateRecord {
            night_seed: 1000,
            t: 30.0,
            rate_bpm: (15.0 + err) as f32 as f64,
            truth_bpm: 15.0,
            quality,
            motion_snr_db,
            echo_snr_db: 10.0,
            fast_share,
            flag: "ok".into(),
            distance_m: 1.6,
            truth_chest_snr_db: 12.0,
            position: "Supine".into(),
            stage: None,
            events: Vec::new(),
            shift_in_window: false,
        }
    }

    fn gate(s: f64, q: f64, f: f64) -> Gate {
        Gate { min_motion_snr_db: s, min_quality: q, max_fast_share: f }
    }

    /// 300 close estimates at a high modulation SNR and 40 five off at 10 dB.
    /// Every gate that keeps the 40 meets (a) (MAE 0.68) and fails (b): 40 of
    /// 340 outside 4.0 is far above 5 %. The objective takes the most reported
    /// gate without them; (a) alone would have kept them.
    #[test]
    fn a_gate_that_meets_the_mae_target_but_fails_the_limit_test_is_not_chosen() {
        let mut val: Vec<EstimateRecord> = (0..300).map(|_| rec(0.1, 20.0, 5.0, 0.0)).collect();
        val.extend((0..40).map(|_| rec(5.0, 10.0, 5.0, 0.0)));
        let c = choose(&val, &Objective::CEILING);
        let a = c.mae_only.expect("(a) alone chooses");
        assert_eq!((a.score.gate, a.score.reported, a.outside), (gate(9.0, 5.0, 0.0), 340, 40));
        assert!(a.meets_mae && a.meets_limit == Some(false), "{a:?}");
        let chosen = c.chosen.expect("a gate meets both");
        assert_eq!((chosen.score.gate, chosen.score.reported, chosen.outside), (gate(20.0, 5.0, 0.0), 300, 0));
        assert!(chosen.meets_both() && chosen.p_value == Some(1.0), "{chosen:?}");
        // Every candidate keeping the far ones fails (b); every one meeting both drops them.
        assert!(c.candidates.iter().filter(|x| x.score.reported == 340).all(|x| x.meets_limit == Some(false)));
        assert!(c.candidates.iter().filter(|x| x.meets_both()).all(|x| x.score.reported == 300));
    }

    /// The far estimates look like the close ones to every gate: no candidate
    /// meets both, and no gate is chosen (no fallback to the lowest MAE).
    #[test]
    fn no_gate_is_chosen_when_none_meets_both() {
        let mut val: Vec<EstimateRecord> = (0..270).map(|_| rec(0.1, 20.0, 5.0, 0.0)).collect();
        val.extend((0..30).map(|_| rec(5.0, 20.0, 5.0, 0.0)));
        let c = choose(&val, &Objective::CEILING);
        assert!(c.chosen.is_none(), "{:?}", c.chosen);
        let a = c.mae_only.expect("(a) alone chooses");
        assert_eq!((a.score.reported, a.outside), (300, 30));
        assert!(!c.candidates.is_empty() && c.candidates.iter().all(|x| !x.meets_both()));
        // No gate meets (a) either: none from (a) alone.
        let far: Vec<EstimateRecord> = (0..50).map(|_| rec(3.0, 20.0, 5.0, 0.0)).collect();
        let c = choose(&far, &Objective::CEILING);
        assert!(c.chosen.is_none() && c.mae_only.is_none() && c.candidates.iter().all(|x| x.p_value.is_none()));
    }

    /// Fewer than 20 reported: not a candidate. A gate with no estimate never is.
    #[test]
    fn a_candidate_reports_at_least_twenty() {
        let val: Vec<EstimateRecord> = (0..19).map(|_| rec(0.1, 20.0, 5.0, 0.0)).collect();
        assert!(choose(&val, &Objective::CEILING).candidates.is_empty());
        let val: Vec<EstimateRecord> = (0..20).map(|_| rec(0.1, 20.0, 5.0, 0.0)).collect();
        assert!(choose(&val, &Objective::CEILING).chosen.is_some());
    }

    /// Constraint (b) counts in f32 from the records' numbers, as the day
    /// check does on its samples: the f64 truth just below 15 is 15 as the
    /// day's f32, so an estimate of 19 is within 4.0, not outside it.
    #[test]
    fn the_limit_is_counted_in_f32_as_the_day_check_counts() {
        let mut r = rec(0.0, 20.0, 5.0, 0.0);
        r.rate_bpm = 19.0;
        r.truth_bpm = 14.999999999999998;
        assert!((r.rate_bpm - r.truth_bpm).abs() > 4.0 && (r.rate_bpm as f32 - r.truth_bpm as f32).abs() == 4.0);
        let mut far = r.clone();
        far.rate_bpm = f32::from_bits(19.0f32.to_bits() + 1) as f64;
        let val: Vec<EstimateRecord> = std::iter::repeat_n(r, 20).chain(std::iter::once(far)).collect();
        let c = evaluate(&val, Gate::OPEN, &Objective::CEILING);
        assert_eq!((c.score.reported, c.outside), (21, 1));
        assert_eq!(c.p_value, Some(acceptance::p_value(21, 1)));
    }

    /// L of the ceiling selection is 4.0 whatever VALIDATED_LOA_BPM becomes;
    /// the threshold is the day check's with both its radar sources.
    #[test]
    fn the_ceiling_selection_takes_l_4_0_and_the_day_check_s_threshold() {
        assert_eq!(CEILING_SELECTION_LOA_BPM, 4.0);
        assert_eq!(Objective::CEILING.loa_bpm, 4.0);
        assert_eq!(Objective::CEILING.sources, RadarSource::ALL.len());
        assert_eq!(Objective::CEILING.threshold(), 0.025);
        assert_eq!((Objective::CEILING.mae_target_bpm, Objective::CEILING.min_reported), (1.0, 20));
        let head = Objective::with_limit(5.2);
        assert_eq!((head.loa_bpm, head.threshold(), head.mae_target_bpm), (5.2, 0.025, 1.0));
    }

    #[test]
    fn the_objective_names_both_constraints_with_its_own_numbers() {
        let t = Objective::CEILING.text();
        for want in ["at least 20 reported", "(a) MAE <= 1.0 breath/min", "(b) the day acceptance check's test", "more than 4.0 breath/min from truth", "P(Binomial(n, 0.05) >= k) >= 0.025", "none is chosen", PREREGISTRATION] {
            assert!(t.contains(want), "{want}: {t}");
        }
        assert!(Objective::with_limit(5.2).text().contains("more than 5.2 breath/min"));
    }

    /// The rule as e2a35653 applied it (−4.00 to +3.55 gave 4.0), and rounding up.
    #[test]
    fn validated_loa_bpm_is_the_larger_magnitude_rounded_up_to_0_1() {
        let a = |lo: f64, hi: f64| Agreement { loa_low: lo, loa_high: hi, ..Agreement::default() };
        assert_eq!(validated_loa_bpm(&a(-3.996, 3.55)), 4.0);
        assert_eq!(validated_loa_bpm(&a(-4.0, 3.55)), 4.0);
        assert_eq!(validated_loa_bpm(&a(-4.01, 3.55)), 4.1);
        assert_eq!(validated_loa_bpm(&a(-3.2, 3.71)), 3.8);
    }
}
