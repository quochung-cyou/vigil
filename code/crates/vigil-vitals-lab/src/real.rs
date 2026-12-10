//! The public clinical radar dataset: Schellenberger et al., "A dataset of
//! clinically recorded radar vital signs with synchronised reference sensor
//! signals", Sci Data 2020;7:291 (PMID 32901032), figshare
//! 10.6084/m9.figshare.12186516.v2, CC BY 4.0. Thirty healthy subjects lying
//! on a tilt table; a 24 GHz six-port continuous-wave radar focused on the
//! chest at about 40 cm (I and Q at 2000 Hz); a Task Force Monitor reference
//! that includes the thoracic impedance Z0 (`tfm_z0`). Scenarios: Resting
//! (≥ 10 min calm breathing), Valsalva, Apnea (breath holds), TiltUp, TiltDown.
//!
//! What this validates: the product's displacement-to-rate stage
//! (vigil_radar::breathing::RateEstimator, the code the room node runs) and
//! its peak-quality gate, on real human breathing.
//! What it does not validate: the A121's pulsed front end, distance
//! determination, the sweep-based SNR gate, older residents, duvets, sleep,
//! or the 1.6 m ceiling geometry.

use crate::matv5::{read, MatError};
use std::path::Path;
use vigil_radar::breathing::{BreathingConfig, RateEstimator};

/// Six-port radar carrier (24 GHz ISM band, Schellenberger 2020) [P].
pub const CW_CARRIER_HZ: f64 = 24.0e9;
/// Rate the product's stage runs at (the A121 frame rate in the product) [D].
pub const PRODUCT_FRAME_HZ: f64 = 20.0;

pub struct Recording {
    pub name: String,
    pub fs_radar: f64,
    pub i: Vec<f64>,
    pub q: Vec<f64>,
    pub fs_z0: f64,
    pub z0: Vec<f64>,
    /// What was unusual about reading the file (crate::matv5::MatFile::notes).
    pub notes: Vec<String>,
}

fn scalar(m: &std::collections::BTreeMap<String, Vec<f64>>, k: &str) -> Result<f64, MatError> {
    m.get(k).and_then(|v| v.first().copied()).ok_or_else(|| MatError::Format(format!("missing {k}")))
}

pub fn load(path: &Path) -> Result<Recording, MatError> {
    let bytes = std::fs::read(path).map_err(MatError::Io)?;
    let file = read(&bytes)?;
    let notes = file.notes;
    let mut m = file.doubles;
    let take = |m: &mut std::collections::BTreeMap<String, Vec<f64>>, k: &str| m.remove(k).ok_or_else(|| MatError::Format(format!("missing {k}")));
    Ok(Recording {
        name: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        fs_radar: scalar(&m, "fs_radar")?,
        fs_z0: scalar(&m, "fs_z0")?,
        i: take(&mut m, "radar_i")?,
        q: take(&mut m, "radar_q")?,
        z0: take(&mut m, "tfm_z0")?,
        notes,
    })
}

/// Algebraic circle fit (Kåsa, IEEE Trans Instrum Meas 1976;25:8): the IQ
/// arc's centre is the receiver's DC offset. Returns (cx, cy, r).
pub fn circle_fit(x: &[f64], y: &[f64]) -> (f64, f64, f64) {
    let n = x.len() as f64;
    let (mx, my) = (x.iter().sum::<f64>() / n, y.iter().sum::<f64>() / n);
    let (mut suu, mut svv, mut suv, mut suuu, mut svvv, mut suvv, mut svuu) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for (&a, &b) in x.iter().zip(y) {
        let (u, v) = (a - mx, b - my);
        suu += u * u;
        svv += v * v;
        suv += u * v;
        suuu += u * u * u;
        svvv += v * v * v;
        suvv += u * v * v;
        svuu += v * u * u;
    }
    let (b1, b2) = (0.5 * (suuu + suvv), 0.5 * (svvv + svuu));
    let det = suu * svv - suv * suv;
    if det.abs() < 1e-30 {
        return (mx, my, 0.0);
    }
    let uc = (b1 * svv - b2 * suv) / det;
    let vc = (suu * b2 - suv * b1) / det;
    let r = (uc * uc + vc * vc + (suu + svv) / n).sqrt();
    (uc + mx, vc + my, r)
}

/// Chest displacement from the CW IQ, m, at the radar rate: DC removed by a
/// circle fit per 30 s block, phase unwrapped, scaled by λ/(4π).
pub fn displacement(rec: &Recording) -> Vec<f64> {
    let lambda = 299_792_458.0 / CW_CARRIER_HZ;
    let block = (30.0 * rec.fs_radar) as usize;
    let n = rec.i.len().min(rec.q.len());
    let mut out = Vec::with_capacity(n);
    let mut prev_phase: Option<f64> = None;
    let mut acc = 0.0;
    let mut start = 0;
    while start < n {
        let end = (start + block).min(n);
        let (cx, cy, _) = circle_fit(&rec.i[start..end], &rec.q[start..end]);
        for k in start..end {
            let ph = (rec.q[k] - cy).atan2(rec.i[k] - cx);
            if let Some(p) = prev_phase {
                let mut d = ph - p;
                while d > core::f64::consts::PI {
                    d -= 2.0 * core::f64::consts::PI;
                }
                while d < -core::f64::consts::PI {
                    d += 2.0 * core::f64::consts::PI;
                }
                acc += d;
            }
            prev_phase = Some(ph);
            out.push(acc * lambda / (4.0 * core::f64::consts::PI));
        }
        start = end;
    }
    out
}

/// Block mean down-sampling by an integer factor.
pub fn decimate_mean(x: &[f64], factor: usize) -> Vec<f64> {
    x.chunks_exact(factor).map(|c| c.iter().sum::<f64>() / factor as f64).collect()
}

/// Reference breath detector on the thoracic impedance [D, fixed before
/// scoring; it never sees the radar]:
/// 1. remove the base impedance (median) and drift (2nd-order high-pass at 0.05 Hz, 3 /min);
/// 2. remove the cardiac component: 4th-order Butterworth low-pass at
///    0.67 Hz (40 /min), two biquads with Q 0.5412 and 1.3066; resting heart
///    rates of 50 /min and above are attenuated by more than 6 dB;
/// 3. a breath is a peak whose prominence on both sides is at least 0.25 of
///    the recording's median peak-to-trough swing, at least 1.5 s after the
///    previous breath (40 /min at most).
///
/// Returns breath (peak) times, s.
pub fn reference_breaths(z0: &[f64], fs: f64, _cfg: &BreathingConfig) -> Vec<f64> {
    use vigil_dsp::biquad::Biquad;
    let mut sorted: Vec<f64> = z0.iter().copied().filter(|v| v.is_finite()).collect();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
    let mut hp = Biquad::highpass(0.05, fs, core::f64::consts::FRAC_1_SQRT_2);
    let mut lp1 = Biquad::lowpass(40.0 / 60.0, fs, 0.5412);
    let mut lp2 = Biquad::lowpass(40.0 / 60.0, fs, 1.3066);
    let y: Vec<f64> = z0
        .iter()
        .map(|&v| {
            let x = if v.is_finite() { v - median } else { 0.0 };
            lp2.process(lp1.process(hp.process(x)))
        })
        .collect();
    // Skip the filters' start-up (10 s: the 0.05 Hz high-pass settles slowest).
    let skip = ((10.0 * fs) as usize).min(y.len());
    // Turning points after the start-up.
    let mut ext: Vec<(usize, f64, bool)> = Vec::new(); // (index, value, is_peak)
    for k in (skip + 1)..y.len().saturating_sub(1) {
        if y[k] > y[k - 1] && y[k] >= y[k + 1] {
            ext.push((k, y[k], true));
        } else if y[k] < y[k - 1] && y[k] <= y[k + 1] {
            ext.push((k, y[k], false));
        }
    }
    // Median swing between consecutive turning points.
    let mut swings: Vec<f64> = ext.windows(2).map(|w| (w[1].1 - w[0].1).abs()).collect();
    if swings.is_empty() {
        return Vec::new();
    }
    swings.sort_by(|a, b| a.partial_cmp(b).unwrap());
    // The breath swing: the upper half of the swings (ripple adds many small ones).
    let breath_swing = swings[(swings.len() * 3) / 4];
    let need = 0.25 * breath_swing;
    let min_gap = (1.5 * fs) as usize;
    let mut out: Vec<f64> = Vec::new();
    let mut last: Option<usize> = None;
    for (j, &(k, v, is_peak)) in ext.iter().enumerate() {
        if !is_peak {
            continue;
        }
        // Lowest point to each side up to the next higher peak.
        let left = ext[..j].iter().rev().take_while(|e| e.1 <= v).filter(|e| !e.2).map(|e| e.1).fold(f64::INFINITY, f64::min);
        let right = ext[j + 1..].iter().take_while(|e| e.1 <= v).filter(|e| !e.2).map(|e| e.1).fold(f64::INFINITY, f64::min);
        if !left.is_finite() || !right.is_finite() || v - left < need || v - right < need {
            continue;
        }
        if last.is_some_and(|l| k - l < min_gap) {
            continue;
        }
        out.push(k as f64 / fs);
        last = Some(k);
    }
    out
}

/// Dominant frequency of the impedance in [t0, t1] (a second, independent
/// reference used only to check the breath detector), breaths per minute.
pub fn reference_dominant_bpm(z0: &[f64], fs: f64, t0: f64, t1: f64, cfg: &BreathingConfig) -> Option<f64> {
    let (a, b) = ((t0 * fs).max(0.0) as usize, ((t1 * fs) as usize).min(z0.len()));
    if b <= a + 16 {
        return None;
    }
    let x: Vec<f64> = z0[a..b].iter().map(|v| if v.is_finite() { *v } else { 0.0 }).collect();
    let nfft = (x.len() * 8).next_power_of_two();
    let p = vigil_dsp::spectrum::periodogram(&x, nfft);
    let lo = (cfg.lowest_rate_bpm / 60.0 * nfft as f64 / fs).floor() as usize;
    let hi = ((40.0 / 60.0) * nfft as f64 / fs).ceil() as usize;
    vigil_dsp::spectrum::peak_in_band(&p, lo, hi.min(p.len() - 1)).map(|(bin, _)| bin * fs / nfft as f64 * 60.0)
}

/// Reference rate over [t0, t1] from breath times: (breaths − 1) over the
/// time between the first and the last breath in the window, per minute;
/// 0 when fewer than two breaths fall in it (a breath hold).
pub fn reference_rate(breaths: &[f64], t0: f64, t1: f64) -> f64 {
    let inside: Vec<f64> = breaths.iter().copied().filter(|&t| t >= t0 && t <= t1).collect();
    if inside.len() < 2 {
        return 0.0;
    }
    (inside.len() - 1) as f64 * 60.0 / (inside[inside.len() - 1] - inside[0])
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RealEstimate {
    pub recording: String,
    pub t: f64,
    pub rate_bpm: f64,
    pub quality: f64,
    pub reference_bpm: f64,
    /// The impedance's dominant frequency over the window (detector check only).
    pub reference_dominant_bpm: Option<f64>,
}

/// The references computed outside the lab for the same windows, by
/// established libraries (tools/vitals/real_rate_methods.py `windows`: SciPy
/// and NeuroKit2), keyed by recording and window end.
/// docs/results/vitals_real_preregistration.md section 5 makes `ref_zc` the
/// primary one; [`reference_breaths`] (`ref_prod` there) is reported beside it.
#[derive(Debug, Default)]
pub struct WindowReferences {
    by: std::collections::HashMap<(String, i64), std::collections::BTreeMap<String, f64>>,
}

/// The references the lab scores against, in the order reported: key in the
/// windows file, the key in real.json, and what it is.
pub const WINDOW_REFERENCES: [(&str, &str, &str); 3] = [
    ("ref_zc", "zeroCrossings", "zero crossings of the impedance after a 4th-order Butterworth 0.05–0.5 Hz band-pass, zero phase (the dataset authors' method: Michler et al., Sensors 2019;19:2492, sec. 4.2)"),
    ("ref_nkm", "neurokitPeaks", "NeuroKit2 khodadad2018 breath peaks on the same band-passed impedance"),
    ("ref_tfm", "monitorRate", "the Task Force Monitor's own breathing rate (tfm_param.BR, the maker's algorithm; not in the dataset for every subject)"),
];

fn t_key(t: f64) -> i64 {
    (t * 1000.0).round() as i64
}

impl WindowReferences {
    /// Parse a windows.jsonl: every line needs "recording" and "t"; the
    /// reference keys may be missing or null (no value for that window).
    /// The file is strict JSON (tools/vitals/real_rate_methods.py writes no
    /// NaN); a line that is not is refused.
    pub fn parse(jsonl: &str) -> Result<Self, String> {
        let mut by = std::collections::HashMap::new();
        for (n, line) in jsonl.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            let v: serde_json::Value = serde_json::from_str(line).map_err(|e| format!("line {}: {e}", n + 1))?;
            let rec = v["recording"].as_str().ok_or_else(|| format!("line {}: no recording", n + 1))?.to_string();
            let t = v["t"].as_f64().ok_or_else(|| format!("line {}: no t", n + 1))?;
            let refs = WINDOW_REFERENCES.iter().filter_map(|(k, _, _)| v[*k].as_f64().filter(|x| x.is_finite()).map(|x| (k.to_string(), x))).collect();
            by.insert((rec, t_key(t)), refs);
        }
        Ok(WindowReferences { by })
    }

    /// The window's value of reference `key` (a key of [`WINDOW_REFERENCES`]).
    pub fn get(&self, recording: &str, t: f64, key: &str) -> Option<f64> {
        self.by.get(&(recording.to_string(), t_key(t)))?.get(key).copied()
    }

    /// Whether the file has this window at all.
    pub fn has(&self, recording: &str, t: f64) -> bool {
        self.by.contains_key(&(recording.to_string(), t_key(t)))
    }
}

/// (estimate, reference) pairs of `estimates` against `key`, every estimate
/// and those passing the peak-quality gate, and how many estimates the file
/// has no window for. A reference of 0 (fewer than two breaths) or missing is
/// not paired.
pub fn pairs_against(estimates: &[RealEstimate], refs: &WindowReferences, key: &str, min_quality: f64) -> (Vec<(f64, f64)>, Vec<(f64, f64)>, usize) {
    let (mut all, mut gated, mut unmatched) = (Vec::new(), Vec::new(), 0);
    for e in estimates {
        if !refs.has(&e.recording, e.t) {
            unmatched += 1;
            continue;
        }
        if let Some(r) = refs.get(&e.recording, e.t, key).filter(|r| *r > 0.0) {
            all.push((e.rate_bpm, r));
            if e.quality >= min_quality {
                gated.push((e.rate_bpm, r));
            }
        }
    }
    (all, gated, unmatched)
}

/// Per subject, the mean of (the lab's counted reference − the primary
/// reference) over the windows both have: where [`reference_breaths`] counts
/// breaths the zero crossings do not.
pub fn counted_reference_gap(estimates: &[RealEstimate], refs: &WindowReferences) -> std::collections::BTreeMap<String, (usize, f64)> {
    let mut acc: std::collections::BTreeMap<String, (usize, f64)> = std::collections::BTreeMap::new();
    for e in estimates {
        if e.reference_bpm <= 0.0 {
            continue;
        }
        if let Some(z) = refs.get(&e.recording, e.t, WINDOW_REFERENCES[0].0).filter(|z| *z > 0.0) {
            let s = e.recording.split('_').next().unwrap_or("").to_string();
            let a = acc.entry(s).or_insert((0, 0.0));
            a.0 += 1;
            a.1 += e.reference_bpm - z;
        }
    }
    acc.into_iter().map(|(s, (n, sum))| (s, (n, sum / n as f64))).collect()
}

/// Per subject, how far reference `key` reads from the primary one: (windows,
/// mean of `key` minus the zero crossings) over the estimates' windows where
/// both have a value above zero.
pub fn reference_gap(estimates: &[RealEstimate], refs: &WindowReferences, key: &str) -> std::collections::BTreeMap<String, (usize, f64)> {
    let mut acc: std::collections::BTreeMap<String, (usize, f64)> = std::collections::BTreeMap::new();
    for e in estimates {
        let (Some(z), Some(v)) = (refs.get(&e.recording, e.t, WINDOW_REFERENCES[0].0), refs.get(&e.recording, e.t, key)) else { continue };
        if z > 0.0 && v > 0.0 {
            let a = acc.entry(e.recording.split('_').next().unwrap_or("").to_string()).or_insert((0, 0.0));
            a.0 += 1;
            a.1 += v - z;
        }
    }
    acc.into_iter().map(|(s, (n, sum))| (s, (n, sum / n as f64))).collect()
}

/// The displacement the product's rate stage is fed, m, and its rate, Hz:
/// [`displacement`] reduced by [`decimate_mean`] to the product's frame rate
/// ([`PRODUCT_FRAME_HZ`]). Sample `k` is the mean of radar samples
/// `[k·factor, (k+1)·factor)`; the estimate stamped `t` ends at sample
/// `round(t·fs) − 1`.
pub fn product_displacement(rec: &Recording) -> (Vec<f64>, f64) {
    let d = displacement(rec);
    let factor = (rec.fs_radar / PRODUCT_FRAME_HZ).round() as usize;
    (decimate_mean(&d, factor), rec.fs_radar / factor as f64)
}

/// Run the product's rate stage over one recording.
pub fn run(rec: &Recording, cfg: &BreathingConfig) -> Vec<RealEstimate> {
    let (x, fs) = product_displacement(rec);
    let breaths = reference_breaths(&rec.z0, rec.fs_z0, cfg);
    let mut est = RateEstimator::new(1, fs, cfg);
    let mut out = Vec::new();
    for (k, v) in x.iter().enumerate() {
        if let Some(o) = est.push(&[*v]) {
            let t = (k + 1) as f64 / fs;
            out.push(RealEstimate {
                recording: rec.name.clone(),
                t,
                rate_bpm: o.rate_bpm,
                quality: o.quality,
                reference_bpm: reference_rate(&breaths, t - cfg.time_series_length_s, t),
                reference_dominant_bpm: reference_dominant_bpm(&rec.z0, rec.fs_z0, t - cfg.time_series_length_s, t, cfg),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circle_fit_finds_an_offset_arc() {
        let (cx, cy, r) = (3.0, -2.0, 1.5);
        let x: Vec<f64> = (0..200).map(|k| cx + r * (k as f64 * 0.02).cos()).collect();
        let y: Vec<f64> = (0..200).map(|k| cy + r * (k as f64 * 0.02).sin()).collect();
        let (fx, fy, fr) = circle_fit(&x, &y);
        assert!((fx - cx).abs() < 1e-6 && (fy - cy).abs() < 1e-6 && (fr - r).abs() < 1e-6);
    }

    #[test]
    fn synthetic_cw_breathing_gives_its_rate() {
        // 15 /min, 5 mm, offset arc, 2 kHz, 120 s; impedance reference at 100 Hz.
        let fs = 2000.0;
        let lambda = 299_792_458.0 / CW_CARRIER_HZ;
        let n = (120.0 * fs) as usize;
        let (mut i, mut q) = (Vec::with_capacity(n), Vec::with_capacity(n));
        for k in 0..n {
            let t = k as f64 / fs;
            let d = 0.0025 * (1.0 - (2.0 * core::f64::consts::PI * 0.25 * t).cos());
            let ph = 4.0 * core::f64::consts::PI * d / lambda;
            i.push(0.7 + 0.3 * ph.cos());
            q.push(-0.4 + 0.3 * ph.sin());
        }
        let z0: Vec<f64> = (0..12_000).map(|k| 30.0 + 0.2 * (2.0 * core::f64::consts::PI * 0.25 * k as f64 / 100.0).sin()).collect();
        let rec = Recording { name: "synthetic".into(), fs_radar: fs, i, q, fs_z0: 100.0, z0, notes: Vec::new() };
        let cfg = BreathingConfig::default();
        let (x, fs) = product_displacement(&rec);
        assert_eq!((x.len(), fs), (2400, PRODUCT_FRAME_HZ));
        let swing = x.iter().cloned().fold(f64::MIN, f64::max) - x.iter().cloned().fold(f64::MAX, f64::min);
        assert!((swing - 0.005).abs() < 2e-4, "peak-to-peak {swing} m");
        let e = run(&rec, &cfg);
        assert!(!e.is_empty());
        for x in &e {
            assert!((x.rate_bpm - 15.0).abs() < 0.3, "{x:?}");
            assert!((x.reference_bpm - 15.0).abs() < 0.3, "{x:?}");
        }
    }

    #[test]
    fn window_references_pair_by_recording_and_window_end() {
        let file = concat!(
            "{\"recording\":\"GDN0003_1_Resting\",\"t\":25.0,\"ref_zc\":5.5,\"ref_nkm\":5.4,\"ref_tfm\":null}\n",
            "{\"recording\":\"GDN0003_1_Resting\",\"t\":35.0,\"ref_zc\":0.0,\"ref_nkm\":5.0}\n",
            "{\"recording\":\"GDN0005_1_Resting\",\"t\":25.0,\"ref_zc\":9.0,\"ref_tfm\":8.8}\n",
        );
        let refs = WindowReferences::parse(file).unwrap();
        assert_eq!(refs.get("GDN0003_1_Resting", 25.0000001, "ref_zc"), Some(5.5));
        assert_eq!(refs.get("GDN0003_1_Resting", 25.0, "ref_tfm"), None);
        let e = |rec: &str, t: f64, rate: f64, q: f64, counted: f64| RealEstimate { recording: rec.into(), t, rate_bpm: rate, quality: q, reference_bpm: counted, reference_dominant_bpm: None };
        let est = vec![
            e("GDN0003_1_Resting", 25.0, 6.0, 3.0, 11.0),
            e("GDN0003_1_Resting", 35.0, 6.2, 1.0, 11.5),
            e("GDN0005_1_Resting", 25.0, 9.1, 3.0, 9.2),
            e("GDN0009_1_Resting", 25.0, 12.0, 3.0, 12.0),
        ];
        let (all, gated, unmatched) = pairs_against(&est, &refs, "ref_zc", 2.0);
        assert_eq!(all, vec![(6.0, 5.5), (9.1, 9.0)], "a zero reference is not paired");
        assert_eq!(gated.len(), 2);
        assert_eq!(unmatched, 1, "GDN0009 has no window in the file");
        let (all_nkm, gated_nkm, _) = pairs_against(&est, &refs, "ref_nkm", 2.0);
        assert_eq!((all_nkm.len(), gated_nkm.len()), (2, 1));
        let gap = counted_reference_gap(&est, &refs);
        assert!((gap["GDN0003"].1 - 5.5).abs() < 1e-12 && gap["GDN0003"].0 == 1);
        assert!((gap["GDN0005"].1 - 0.2).abs() < 1e-12);
        let nkm = reference_gap(&est, &refs, "ref_nkm");
        assert_eq!(nkm.len(), 1, "GDN0005 has no NeuroKit2 value and GDN0003's second window no zero crossings: {nkm:?}");
        assert!(nkm["GDN0003"].0 == 1 && (nkm["GDN0003"].1 + 0.1).abs() < 1e-12);
        let tfm = reference_gap(&est, &refs, "ref_tfm");
        assert!(tfm.len() == 1 && (tfm["GDN0005"].1 + 0.2).abs() < 1e-12, "{tfm:?}");
        assert!(WindowReferences::parse("{\"t\":1}\n").is_err());
    }

    /// The windows file is strict JSON: no value is null, and a line with a
    /// bare NaN (not JSON) is refused, never read as a number or skipped.
    #[test]
    fn the_windows_file_is_strict_json() {
        let null = "{\"recording\": \"GDN0001_1_Resting\", \"t\": 25.0, \"zc_prod\": null, \"ref_zc\": 12.5, \"ref_nkm\": null}\n";
        let refs = WindowReferences::parse(null).unwrap();
        assert_eq!((refs.get("GDN0001_1_Resting", 25.0, "ref_zc"), refs.get("GDN0001_1_Resting", 25.0, "ref_nkm")), (Some(12.5), None));
        let nan = "{\"recording\": \"GDN0001_1_Resting\", \"t\": 25.0, \"zc_prod\": NaN, \"ref_zc\": 12.5}\n";
        assert!(WindowReferences::parse(nan).unwrap_err().starts_with("line 1:"));
    }
}
