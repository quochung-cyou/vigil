//! Power spectral density with a Hann window and parabolic peak refinement.

use rustfft::num_complex::Complex;
use rustfft::FftPlanner;

/// Hann window of length `n` (periodic=false, i.e. symmetric).
pub fn hann(n: usize) -> Vec<f64> {
    if n == 1 {
        return vec![1.0];
    }
    (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * core::f64::consts::PI * i as f64 / (n - 1) as f64).cos())
        .collect()
}

/// One-sided periodogram of `x` (mean removed, Hann window, zero-padded to
/// `nfft`). Returns power per bin; bin `i` is at frequency `i * fs / nfft`.
pub fn periodogram(x: &[f64], nfft: usize) -> Vec<f64> {
    assert!(nfft >= x.len(), "nfft must be >= signal length");
    let mean = x.iter().sum::<f64>() / x.len().max(1) as f64;
    let w = hann(x.len());
    let mut buf: Vec<Complex<f64>> = (0..nfft)
        .map(|i| {
            if i < x.len() {
                Complex::new((x[i] - mean) * w[i], 0.0)
            } else {
                Complex::new(0.0, 0.0)
            }
        })
        .collect();
    let mut planner = FftPlanner::new();
    planner.plan_fft_forward(nfft).process(&mut buf);
    buf[..nfft / 2 + 1].iter().map(|c| c.norm_sqr()).collect()
}

/// Location of the maximum of `p` within bins `[lo, hi]`, refined by fitting
/// a parabola through the peak and its neighbours. Returns (fractional bin, value).
pub fn peak_in_band(p: &[f64], lo: usize, hi: usize) -> Option<(f64, f64)> {
    if lo > hi || hi >= p.len() {
        return None;
    }
    let (mut k, mut best) = (lo, f64::MIN);
    for (i, &v) in p.iter().enumerate().take(hi + 1).skip(lo) {
        if v > best {
            best = v;
            k = i;
        }
    }
    if k == 0 || k + 1 >= p.len() {
        return Some((k as f64, best));
    }
    let (a, b, c) = (p[k - 1], p[k], p[k + 1]);
    let denom = a - 2.0 * b + c;
    let delta = if denom.abs() > f64::EPSILON {
        0.5 * (a - c) / denom
    } else {
        0.0
    };
    Some((
        k as f64 + delta.clamp(-0.5, 0.5),
        b - 0.25 * (a - c) * delta,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_sine_frequency_between_bins() {
        let fs = 20.0;
        let n = 400; // 20 s
        let f = 0.2833; // 17 breaths/min, not on a bin
        let x: Vec<f64> = (0..n)
            .map(|i| (2.0 * core::f64::consts::PI * f * i as f64 / fs).sin())
            .collect();
        let nfft = 4096;
        let p = periodogram(&x, nfft);
        let lo = (0.1 * nfft as f64 / fs).floor() as usize;
        let hi = (1.0 * nfft as f64 / fs).ceil() as usize;
        let (bin, _) = peak_in_band(&p, lo, hi).unwrap();
        let est = bin * fs / nfft as f64;
        assert!((est - f).abs() < 0.002, "estimated {est} Hz, true {f} Hz");
    }
}
