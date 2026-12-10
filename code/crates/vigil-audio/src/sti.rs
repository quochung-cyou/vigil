//! Speech Transmission Index from an energy impulse response, IEC 60268-16
//! (indirect method, revision 4/5 band weights for male speech).
//!
//! For each octave band k and modulation frequency F (14 values, 0.63-12.5 Hz):
//!   m_k(F) = |sum E_k(t) exp(-j 2 pi F t)| / sum E_k(t) · 1 / (1 + 10^(-SNR_k / 10))
//! (Schroeder's relation between the squared impulse response and the
//! modulation transfer function). Then SNR_eff = 10 log10(m / (1 - m)) clipped
//! to ±15 dB, TI = (SNR_eff + 15) / 30, MTI_k = mean of TI over F, and
//!   STI = sum alpha_k MTI_k - sum beta_k sqrt(MTI_k MTI_k+1).
//!
//! Not modelled: the standard's level-dependent auditory masking and absolute
//! reception threshold. They matter at high speech levels or near the hearing
//! threshold, not for a call at conversational level in a quiet room. A band
//! that carries no speech (outside a codec's passband) is given MTI = 0 [D].
//! The results are labelled "STI (no masking terms)".

use crate::acoustics::{Echogram, NB};

pub const MOD_HZ: [f64; 14] = [0.63, 0.8, 1.0, 1.25, 1.6, 2.0, 2.5, 3.15, 4.0, 5.0, 6.3, 8.0, 10.0, 12.5];
/// IEC 60268-16 male weights, octave bands 125 Hz-8 kHz. sum(alpha) - sum(beta) = 1.
pub const ALPHA: [f64; NB] = [0.085, 0.127, 0.230, 0.233, 0.309, 0.224, 0.173];
pub const BETA: [f64; NB - 1] = [0.085, 0.078, 0.065, 0.011, 0.047, 0.095];

pub fn mtf(e: &[f64], dt: f64, f_mod: f64) -> f64 {
    let (mut re, mut im, mut tot) = (0.0, 0.0, 0.0);
    for (i, v) in e.iter().enumerate() {
        let w = 2.0 * std::f64::consts::PI * f_mod * (i as f64 + 0.5) * dt;
        re += v * w.cos();
        im -= v * w.sin();
        tot += v;
    }
    if tot <= 0.0 {
        0.0
    } else {
        (re * re + im * im).sqrt() / tot
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct StiResult {
    pub sti: f64,
    pub mti: [f64; NB],
}

/// `snr_db[k]`: speech-to-noise ratio in band k; `carries_speech[k]`: false for a
/// band outside the transmission channel's passband.
pub fn sti(eg: &Echogram, snr_db: &[f64; NB], carries_speech: &[bool; NB]) -> StiResult {
    let mut mti = [0.0; NB];
    for k in 0..NB {
        if !carries_speech[k] {
            continue;
        }
        let noise = 1.0 / (1.0 + 10f64.powf(-snr_db[k] / 10.0));
        let ti: f64 = MOD_HZ
            .iter()
            .map(|&f| {
                let m = (mtf(&eg.bands[k], eg.dt, f) * noise).clamp(1e-9, 1.0 - 1e-9);
                let snr = (10.0 * (m / (1.0 - m)).log10()).clamp(-15.0, 15.0);
                (snr + 15.0) / 30.0
            })
            .sum::<f64>()
            / MOD_HZ.len() as f64;
        mti[k] = ti;
    }
    let mut s: f64 = (0..NB).map(|k| ALPHA[k] * mti[k]).sum();
    for k in 0..NB - 1 {
        s -= BETA[k] * (mti[k] * mti[k + 1]).sqrt();
    }
    StiResult { sti: s.clamp(0.0, 1.0), mti }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exp_decay(rt: f64) -> Echogram {
        let dt = 0.001;
        let n = (3.0 * rt / dt) as usize;
        let k = 6.0 * std::f64::consts::LN_10 / rt;
        let band: Vec<f64> = (0..n).map(|i| (-k * i as f64 * dt).exp()).collect();
        Echogram { dt, bands: vec![band; NB], direct_distance_m: 1.0 }
    }

    #[test]
    fn weights_sum_to_one_and_a_perfect_channel_scores_one() {
        let s: f64 = ALPHA.iter().sum::<f64>() - BETA.iter().sum::<f64>();
        assert!((s - 1.0).abs() < 1e-9);
        let eg = Echogram { dt: 0.001, bands: vec![vec![1.0]; NB], direct_distance_m: 1.0 };
        let r = sti(&eg, &[60.0; NB], &[true; NB]);
        assert!(r.sti > 0.99);
    }

    #[test]
    fn exponential_decay_matches_the_analytic_mtf() {
        // m(F) = 1 / sqrt(1 + (2 pi F RT / 13.8)^2) for an exponential decay (Houtgast and Steeneken).
        let rt = 0.6;
        let eg = exp_decay(rt);
        for &f in &[1.0, 4.0, 10.0] {
            let ana = 1.0 / (1.0 + (2.0 * std::f64::consts::PI * f * rt / 13.8).powi(2)).sqrt();
            let m = mtf(&eg.bands[0], eg.dt, f);
            assert!((m - ana).abs() < 0.01, "F={f}: {m} vs {ana}");
        }
        // Longer reverberation lowers the STI; dropping bands lowers it further.
        let a = sti(&exp_decay(0.4), &[40.0; NB], &[true; NB]).sti;
        let b = sti(&exp_decay(1.2), &[40.0; NB], &[true; NB]).sti;
        let c = sti(&exp_decay(0.4), &[40.0; NB], &[false, true, true, true, true, false, false]).sti;
        assert!(a > b && a > c, "{a} {b} {c}");
    }
}
