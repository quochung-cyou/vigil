//! Timing summaries (nanosecond samples to microsecond percentiles).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub n: usize,
    pub p50_us: f64,
    pub p90_us: f64,
    pub p99_us: f64,
    pub max_us: f64,
    pub mean_us: f64,
}

/// Nearest-rank percentiles of `ns` samples, in microseconds.
pub fn summarize(ns: &[u64]) -> Summary {
    if ns.is_empty() {
        return Summary::default();
    }
    let mut v: Vec<u64> = ns.to_vec();
    v.sort_unstable();
    let pct = |p: f64| {
        let rank = ((p / 100.0) * v.len() as f64).ceil() as usize;
        v[rank.clamp(1, v.len()) - 1] as f64 / 1000.0
    };
    Summary {
        n: v.len(),
        p50_us: pct(50.0),
        p90_us: pct(90.0),
        p99_us: pct(99.0),
        max_us: *v.last().expect("non-empty") as f64 / 1000.0,
        mean_us: v.iter().sum::<u64>() as f64 / v.len() as f64 / 1000.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_by_nearest_rank() {
        let ns: Vec<u64> = (1..=100).map(|i| i * 1000).collect();
        let s = summarize(&ns);
        assert_eq!(s.n, 100);
        assert_eq!(s.p50_us, 50.0);
        assert_eq!(s.p99_us, 99.0);
        assert_eq!(s.max_us, 100.0);
        assert!((s.mean_us - 50.5).abs() < 1e-9);
        assert_eq!(summarize(&[]), Summary::default());
    }
}
