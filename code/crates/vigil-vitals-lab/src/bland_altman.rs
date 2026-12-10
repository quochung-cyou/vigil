//! Agreement between a method and a reference (Bland & Altman, Lancet
//! 1986;1:307–310, PMID 2868172): bias, SD of the differences, 95 % limits
//! of agreement, their approximate 95 % confidence half-width
//! 1.96·sqrt(3·s²/n) (Bland & Altman 1986, section "precision of estimated
//! limits"), and the proportional bias (slope of difference on mean).

use serde::Serialize;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Agreement {
    pub n: usize,
    /// Mean of (method − reference).
    pub bias: f64,
    pub sd: f64,
    pub loa_low: f64,
    pub loa_high: f64,
    /// Approximate 95 % CI half-width of each limit of agreement.
    pub loa_ci_half: f64,
    pub mae: f64,
    /// 95th percentile of |method − reference|.
    pub p95_abs: f64,
    /// Least-squares slope of the difference on the pair mean.
    pub proportional_slope: f64,
}

pub fn agreement(pairs: &[(f64, f64)]) -> Agreement {
    let n = pairs.len();
    if n < 2 {
        return Agreement { n, ..Agreement::default() };
    }
    let diffs: Vec<f64> = pairs.iter().map(|(m, r)| m - r).collect();
    let means: Vec<f64> = pairs.iter().map(|(m, r)| 0.5 * (m + r)).collect();
    let nf = n as f64;
    let bias = diffs.iter().sum::<f64>() / nf;
    let sd = (diffs.iter().map(|d| (d - bias).powi(2)).sum::<f64>() / (nf - 1.0)).sqrt();
    let mut abs: Vec<f64> = diffs.iter().map(|d| d.abs()).collect();
    abs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p95 = abs[((0.95 * (nf - 1.0)).round() as usize).min(n - 1)];
    let mm = means.iter().sum::<f64>() / nf;
    let sxx: f64 = means.iter().map(|m| (m - mm).powi(2)).sum();
    let sxy: f64 = means.iter().zip(&diffs).map(|(m, d)| (m - mm) * (d - bias)).sum();
    Agreement {
        n,
        bias,
        sd,
        loa_low: bias - 1.96 * sd,
        loa_high: bias + 1.96 * sd,
        loa_ci_half: 1.96 * (3.0 * sd * sd / nf).sqrt(),
        mae: abs.iter().sum::<f64>() / nf,
        p95_abs: p95,
        proportional_slope: if sxx > 0.0 { sxy / sxx } else { 0.0 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_offset_gives_bias_and_zero_sd() {
        let pairs: Vec<(f64, f64)> = (0..50).map(|i| (i as f64 + 1.0, i as f64)).collect();
        let a = agreement(&pairs);
        assert!((a.bias - 1.0).abs() < 1e-12);
        assert!(a.sd.abs() < 1e-12);
        assert!((a.loa_low - 1.0).abs() < 1e-12 && (a.loa_high - 1.0).abs() < 1e-12);
        assert!(a.proportional_slope.abs() < 1e-12);
    }

    #[test]
    fn proportional_error_shows_in_the_slope() {
        let pairs: Vec<(f64, f64)> = (1..60).map(|i| (1.1 * i as f64, i as f64)).collect();
        let a = agreement(&pairs);
        assert!(a.proportional_slope > 0.09 && a.proportional_slope < 0.11, "{}", a.proportional_slope);
    }
}
