//! Fit the room node's sleep model on validation nights only.
//!
//! Logistic regression of the true "awake" flag of every in-bed epoch on
//! ln(1 + movement) of the epochs in the model's window, by iteratively
//! reweighted least squares with a small ridge penalty on the weights (not
//! the bias) for stability when movement is rare [D: lambda = 1e-3 x the
//! number of samples]. The threshold stays 0.5 (equal costs) [D].

use vigil_contract::{ActivityEpoch, EpochPlace};
use vigil_insights::epoch::features_of;
use vigil_insights::SleepModel;

/// Fewest in-bed epochs of each class (truly asleep, truly awake) a fit
/// needs [D]: with fewer, a logistic fit on one class learns only its bias
/// ("always asleep") and the agreement it reports measures the class
/// balance, not the model.
pub const MIN_CLASS_EPOCHS: usize = 10;

/// One night's training material: the node's epochs and the true asleep flags.
pub struct NightSamples<'a> {
    pub id: String,
    pub epochs: &'a [ActivityEpoch],
    pub truth_asleep: &'a [bool],
}


/// Solve A x = b (A symmetric positive definite, small) by Gaussian elimination with pivoting.
fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for c in 0..n {
        let p = (c..n).max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs()))?;
        if a[p][c].abs() < 1e-12 {
            return None;
        }
        a.swap(c, p);
        b.swap(c, p);
        for r in c + 1..n {
            let f = a[r][c] / a[c][c];
            for k in c..n {
                a[r][k] -= f * a[c][k];
            }
            b[r] -= f * b[c];
        }
    }
    let mut x = vec![0.0; n];
    for r in (0..n).rev() {
        let s: f64 = (r + 1..n).map(|k| a[r][k] * x[k]).sum();
        x[r] = (b[r] - s) / a[r][r];
    }
    Some(x)
}

/// Fit on `nights`; returns the model and its in-sample (validation) accuracy.
pub fn fit(id: &str, nights: &[NightSamples], before: usize, after: usize, inputs: Vec<String>) -> Result<SleepModel, String> {
    let w = before + after + 1;
    let mut xs: Vec<Vec<f64>> = Vec::new();
    let mut ys: Vec<f64> = Vec::new();
    for n in nights {
        if n.epochs.len() != n.truth_asleep.len() {
            return Err(format!("{}: {} epochs but {} truth flags", n.id, n.epochs.len(), n.truth_asleep.len()));
        }
        let f = features_of(n.epochs);
        for i in 0..f.len() {
            if f[i].place != EpochPlace::InBed {
                continue;
            }
            let mut x = vec![1.0];
            for k in 0..w {
                let j = i as i64 + k as i64 - before as i64;
                x.push(SleepModel::activity((j >= 0).then(|| f.get(j as usize)).flatten()));
            }
            xs.push(x);
            ys.push(if n.truth_asleep[i] { 0.0 } else { 1.0 });
        }
    }
    let awake = ys.iter().filter(|y| **y > 0.5).count();
    let asleep = ys.len() - awake;
    if awake < MIN_CLASS_EPOCHS || asleep < MIN_CLASS_EPOCHS {
        return Err(format!(
            "not enough of both classes to fit: {} in-bed epochs, {asleep} truly asleep and {awake} truly awake \
             (each needs at least {MIN_CLASS_EPOCHS})",
            ys.len()
        ));
    }
    let d = w + 1;
    let lambda = 1e-3 * xs.len() as f64;
    let mut beta = vec![0.0; d];
    for _ in 0..50 {
        let mut a = vec![vec![0.0; d]; d];
        let mut b = vec![0.0; d];
        for (x, y) in xs.iter().zip(&ys) {
            let z: f64 = x.iter().zip(&beta).map(|(a, b)| a * b).sum();
            let p = 1.0 / (1.0 + (-z).exp());
            let wt = (p * (1.0 - p)).max(1e-9);
            for r in 0..d {
                b[r] += x[r] * (wt * z + (y - p));
                for c in 0..d {
                    a[r][c] += wt * x[r] * x[c];
                }
            }
        }
        for (r, row) in a.iter_mut().enumerate().skip(1) {
            row[r] += lambda;
        }
        let next = solve(a, b).ok_or("singular normal equations")?;
        let delta: f64 = next.iter().zip(&beta).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        beta = next;
        if delta < 1e-8 {
            break;
        }
    }
    let mut model = SleepModel {
        id: id.into(),
        before,
        after,
        bias: beta[0],
        weights: beta[1..].to_vec(),
        threshold: 0.5,
        fitted_on: inputs,
        validation_accuracy: 0.0,
        samples: ys.len() as u32,
        awake_samples: awake as u32,
    };
    let correct = xs
        .iter()
        .zip(&ys)
        .filter(|(x, y)| {
            let z: f64 = model.bias + x[1..].iter().zip(&model.weights).map(|(a, b)| a * b).sum::<f64>();
            let wake = 1.0 / (1.0 + (-z).exp()) >= model.threshold;
            wake == (**y > 0.5)
        })
        .count();
    model.validation_accuracy = correct as f64 / xs.len() as f64;
    model.validate()?;
    Ok(model)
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
    fn learns_that_movement_means_awake() {
        // Alternating 20-epoch blocks: asleep and still, awake and moving.
        let mut epochs = Vec::new();
        let mut truth = Vec::new();
        for b in 0..20 {
            for _ in 0..20 {
                let awake = b % 2 == 1;
                epochs.push(epoch(if awake { 12 } else { 0 }));
                truth.push(!awake);
            }
        }
        let m = fit("t", &[NightSamples { id: "n".into(), epochs: &epochs, truth_asleep: &truth }], 4, 2, vec![]).unwrap();
        assert!(m.validation_accuracy > 0.9, "accuracy {}", m.validation_accuracy);
        assert!(m.weights[4] > 0.0, "the scored epoch's movement raises P(wake)");
        assert_eq!((m.samples, m.awake_samples), (400, 200));
    }

    #[test]
    fn refuses_a_fit_without_both_classes() {
        // 36 epochs asleep in bed and 3 awake: an 18-minute night of a resident who sleeps through.
        let epochs: Vec<_> = (0..39).map(|i| epoch(if i >= 36 { 12 } else { 0 })).collect();
        let truth: Vec<bool> = (0..39).map(|i| i < 36).collect();
        let e = fit("t", &[NightSamples { id: "n".into(), epochs: &epochs, truth_asleep: &truth }], 4, 2, vec![]);
        assert!(e.unwrap_err().contains("36 truly asleep and 3 truly awake"));
    }
}
