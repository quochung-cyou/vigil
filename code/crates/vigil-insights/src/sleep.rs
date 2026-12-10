//! Room node, step 2: sleep or wake for every epoch.
//!
//! The method family is movement-based sleep/wake scoring of a contactless
//! sensor on 30 s epochs (de Chazal et al. 2011; crate::evidence). Its form
//! follows Cole et al. 1992: each epoch is scored from a weighted window of
//! activity around it (here 4 epochs before to 2 after, i.e. 2 min back and
//! 1 min ahead). Our activity is the room node's own body-movement count
//! (crate::epoch); the weights are a logistic model of P(wake) fitted on
//! validation nights only (vigil-insights-lab `fit`), frozen in a model file
//! with its provenance, and applied unchanged to the test nights.
//!
//! Only epochs in bed can be asleep: out of bed, on the edge, in the
//! bathroom or out of view is awake (or no data).

use crate::epoch::EpochFeatures;
use serde::{Deserialize, Serialize};
use vigil_contract::EpochPlace;

/// A frozen sleep/wake model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepModel {
    pub id: String,
    /// Epochs of context before and after the scored one.
    pub before: usize,
    pub after: usize,
    /// Logistic P(wake) = 1 / (1 + exp(-(bias + sum w_k x_k))), x_k =
    /// ln(1 + movement) of epoch i + k - before; weights[k] for k in
    /// 0..=before+after.
    pub bias: f64,
    pub weights: Vec<f64>,
    /// Wake when P(wake) is at least this.
    pub threshold: f64,
    /// What it was fitted on: night ids, epochs, the inputs' sha256.
    pub fitted_on: Vec<String>,
    /// Agreement on the fitting epochs themselves (in-sample, fraction of
    /// in-bed epochs); the held-out score is reported with the test nights.
    pub validation_accuracy: f64,
    /// In-bed epochs fitted on, and of them truly awake.
    #[serde(default)]
    pub samples: u32,
    #[serde(default)]
    pub awake_samples: u32,
}

impl SleepModel {
    pub fn window(&self) -> usize {
        self.before + self.after + 1
    }

    /// Whether the model is well formed (weights match the window, finite).
    pub fn validate(&self) -> Result<(), String> {
        if self.weights.len() != self.window() {
            return Err(format!("{}: {} weights for a window of {}", self.id, self.weights.len(), self.window()));
        }
        if !self.bias.is_finite() || self.weights.iter().any(|w| !w.is_finite()) {
            return Err(format!("{}: non-finite parameter", self.id));
        }
        if !(0.0..=1.0).contains(&self.threshold) {
            return Err(format!("{}: threshold {} outside 0-1", self.id, self.threshold));
        }
        Ok(())
    }

    /// The model's input for an epoch (out-of-window epochs count as still).
    pub fn activity(e: Option<&EpochFeatures>) -> f64 {
        e.map_or(0.0, |e| (1.0 + e.movement as f64).ln())
    }

    /// P(wake) for epoch `i` of `epochs`.
    pub fn p_wake(&self, epochs: &[EpochFeatures], i: usize) -> f64 {
        let mut z = self.bias;
        for (k, w) in self.weights.iter().enumerate() {
            let j = i as i64 + k as i64 - self.before as i64;
            let e = (j >= 0).then(|| epochs.get(j as usize)).flatten();
            z += w * Self::activity(e);
        }
        1.0 / (1.0 + (-z).exp())
    }

    /// Asleep for epoch `i`: in bed and P(wake) below the threshold.
    pub fn asleep(&self, epochs: &[EpochFeatures], i: usize) -> bool {
        epochs[i].place == EpochPlace::InBed && self.p_wake(epochs, i) < self.threshold
    }

    /// Score every epoch.
    pub fn score(&self, epochs: &[EpochFeatures]) -> Vec<bool> {
        (0..epochs.len()).map(|i| self.asleep(epochs, i)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn epoch(i: usize, place: EpochPlace, movement: u16) -> EpochFeatures {
        EpochFeatures {
            index: i,
            start_s: i as f64 * 30.0,
            place,
            frames: 150,
            movement,
            carer: false,
            breathing_bpm: None,
            walked_m: 0.0,
            walking_s: 0.0,
            aid_walking_s: 0.0,
            sit_to_stand: 0,
            radar_motion: 0,
        }
    }

    fn model() -> SleepModel {
        SleepModel {
            id: "test".into(),
            before: 4,
            after: 2,
            bias: -3.0,
            weights: vec![0.3, 0.3, 0.4, 0.6, 1.5, 0.6, 0.4],
            threshold: 0.5,
            fitted_on: vec![],
            validation_accuracy: 0.0,
            samples: 0,
            awake_samples: 0,
        }
    }

    #[test]
    fn still_in_bed_is_asleep_moving_or_out_of_bed_is_awake() {
        let mut e: Vec<_> = (0..20).map(|i| epoch(i, EpochPlace::InBed, 0)).collect();
        e[10].movement = 40;
        e[15].place = EpochPlace::InBathroom;
        let m = model();
        m.validate().unwrap();
        let s = m.score(&e);
        assert!(s[0] && s[5]);
        assert!(!s[10], "a moving epoch is awake");
        assert!(!s[15], "out of bed is never asleep");
    }

    #[test]
    fn rejects_malformed_models() {
        let mut m = model();
        m.weights.pop();
        assert!(m.validate().is_err());
        let mut m = model();
        m.bias = f64::NAN;
        assert!(m.validate().is_err());
    }
}
