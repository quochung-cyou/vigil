//! Breathing-rate estimation from sparse IQ frames.
//!
//! Follows the steps Acconeer documents for its breathing reference
//! application (docs.acconeer.com, applications/a121/breathing):
//! 1. determine the distance to the person for a fixed duration;
//! 2. analyse a few range points centred on that distance;
//! 3. turn phase differences between consecutive frames into distance
//!    changes and accumulate them (chest motion);
//! 4. band-pass to the breathing band;
//! 5. take the PSD peak (with interpolation) as the rate, recomputed when
//!    half of the time series is new;
//! 6. pause and re-determine the distance on large motion.
//!
//! Step 1 is our own simple detector [D]: the point with the largest
//! slow-time variance of the frame-mean IQ, relative to the median over all
//! points, must exceed `presence_ratio`.
//!
//! Step 5 differs from the reference application: the product counts the
//! breaths in the window, the PSD peak only when too few breaths are clear.
//! The ceiling radar counts them from the window's extrema
//! ([`RateMethod::CountAdv`], frozen by the breath-pause selection,
//! docs/results/breathing_pause_preregistration.md); the robot's head radar
//! counts zero crossings ([`RateMethod::Count`], validated on held-out real
//! people).
//!
//! Steps 4–5 are the [`RateEstimator`], a stage of its own so that the same
//! code can be validated on displacement from other radars (vigil-vitals-lab).
//!
//! Every estimate carries what the product measured about its own signal,
//! from the IQ alone: the echo SNR at the analysed range (noise floor from
//! the differences between consecutive sweeps of a frame, where the chest
//! moves by micrometres) and the SNR of the breathing modulation (slow-time
//! variance over the window above that floor). An estimate is flagged, and
//! not reported, when the body moved inside the window, when the modulation
//! is too weak, when the breathing motion collapses inside the window (a
//! breath pause; the ceiling radar only), or when no breathing peak
//! dominates the band. The thresholds are chosen on the validation split of
//! vigil-vitals-lab and frozen here [D].

use std::collections::VecDeque;
use vigil_core::iq::Iq;
use vigil_core::radar::{wavelength_m, RadarConfig, RadarFrame};
use vigil_core::state::{BreathingEstimate, BreathingFlag};
use vigil_core::time::Nanos;
use vigil_dsp::biquad::BandPass;
use vigil_dsp::spectrum::{peak_in_band, periodogram};

#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct BreathingConfig {
    pub lowest_rate_bpm: f64,
    pub highest_rate_bpm: f64,
    pub time_series_length_s: f64,
    pub num_distances_to_analyze: usize,
    pub distance_determination_duration_s: f64,
    /// Peak/median slow-time variance ratio that counts as presence [D].
    pub presence_ratio: f64,
    /// Radial speed above which the motion is "large" and analysis pauses [D].
    /// The phase method itself cannot follow more than lambda/4 per frame.
    pub max_speed_m_s: f64,
    /// How long the step must stay above `max_speed_m_s`, in consecutive
    /// frames, before analysis pauses, s [D: 3 frames at 20 Hz].
    /// One frame is not enough: near an interference null between echoes the
    /// summed phasor rotates fast even though the body barely moves.
    pub large_motion_s: f64,
    /// Band-pass output discarded after each (re)start while the filter settles [D].
    /// The 0.1 Hz high-pass has a time constant of about 1.6 s.
    pub filter_settle_s: f64,
    /// Extra margin on the presence window, in breathing periods [D].
    /// The window is `presence_periods` periods of the lowest tracked rate
    /// (10 s at 6 bpm): a shorter window can fall entirely inside the pause
    /// at the end of an exhale and wrongly report that the person left.
    /// If the tracked point's slow-time variance over the window falls to the
    /// noise floor, the person has left the beam and the distance is determined again.
    pub presence_periods: f64,
    /// The slow-time variance measures (the presence detector, its check and
    /// the modulation SNR) average the frame means over blocks this long, s
    /// [D: one frame of the breathing defaults' 20 Hz]. A variance ratio
    /// against the noise of one frame means loses SNR with fewer sweeps per
    /// frame however many frames there are; over a fixed time it does not.
    pub variance_block_s: f64,
    /// Bin width of the PSD the rate is read from, Hz: the FFT length is the
    /// frame rate over it (zero padding gives a finer peak search), so the
    /// band holds the same bins at any frame rate [D: 20 Hz / 4096].
    pub psd_bin_hz: f64,
    /// Below this breathing-modulation SNR an estimate is flagged LowSignal, dB
    /// [D, chosen on the vigil-vitals-lab validation split].
    pub min_motion_snr_db: f64,
    /// Below this peak-to-band-mean ratio an estimate is flagged Irregular
    /// [D, chosen on the vigil-vitals-lab validation split].
    pub min_quality: f64,
    /// Share of frames in the window with a step above `max_speed_m_s` that
    /// flags the estimate Motion [D, chosen on the validation split].
    pub max_fast_share: f64,
    /// How the window's displacement becomes a rate ([`RateMethod`]).
    pub rate_method: RateMethod,
    /// Below this amplitude contrast of the window ([`amplitude_contrast`] of
    /// the counted channel's quarters) an estimate is flagged Pause; `None`:
    /// no such test [D, chosen on the vigil-vitals-lab validation split].
    pub min_amplitude_contrast: Option<f64>,
}

/// How a window of band-passed displacement becomes a rate.
///
/// The truth a rate is scored against, and what a carer counts, is the
/// breaths taken in the window. Breath-to-breath variability is large
/// (rate CV about 20 % awake, Tobin 1988), and over 20 s of irregular
/// breaths the spectral peak can sit well away from the mean rate even when
/// every breath is clear in the signal; counting breaths does not (Schäfer &
/// Kratky, Ann Biomed Eng 2008;36:476, DOI 10.1007/s10439-007-9428-1,
/// compare counting with spectral methods on respiratory signals).
///
/// The product counts: on the 15 held-out subjects of the public clinical
/// radar dataset, against the dataset authors' zero-crossing reference, the
/// counted rate's MAE was 0.88 /min against the spectral peak's 1.04 (ΔMAE
/// −0.16, 95 % subject-bootstrap CI −0.25 to −0.08), its limits of agreement
/// narrower (width 7.37 against 10.98), and not worse against the monitor's
/// own rate: the three pre-registered rules of
/// docs/results/vitals_real_preregistration.md held (docs/results/radar_vitals.md).
/// This is VITALS-C's vitals-4 counting (vitals-4e-wip.patch, sha256
/// 90ad3294…), unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum RateMethod {
    /// The peak of the window's PSD in the breathing band (Acconeer's reference application).
    PsdPeak,
    /// The breaths counted in the window ([`RateEstimator::counted_rate_bpm`]),
    /// the PSD peak when too few are clear.
    Count,
    /// The breaths counted from the window's extrema
    /// ([`RateEstimator::counted_adv_rate_bpm`]), the PSD peak when fewer
    /// than [`COUNT_ADV_MIN_CYCLES`] whole cycles are clear: the ceiling
    /// radar's since the breath-pause selection ([`CEILING_RATE_METHOD`]).
    CountAdv,
}

/// Hysteresis of the breath count, as a fraction of the window's 75th
/// percentile of |displacement| [D] (a relative amplitude threshold, as in
/// Schäfer & Kratky's advanced counting).
pub const COUNT_HYSTERESIS: f64 = 0.3;
/// Fewest counted breaths (two whole intervals) for a counted rate [D].
pub const COUNT_MIN_BREATHS: usize = 3;

// The breath-pause selection's window measures and its extrema count
// (docs/results/breathing_pause_preregistration.md section 3). Pure functions
// of a window's band-passed displacement. The ceiling radar uses the extrema
// count and the amplitude contrast since that selection's freeze
// (CEILING_RATE_METHOD, CEILING_MIN_AMPLITUDE_CONTRAST); the autocorrelation
// peak is the lab's measure only.

/// The ceiling radar's rate method (`BreathingConfig::default`), frozen from
/// the breath-pause selection (docs/results/breathing_pause_preregistration.md
/// with its Amendment 1; ledger N-56): chosen mechanically on 16 whole
/// validation nights, seeds 1200–1215, the only one of the 24 candidates to
/// meet all five constraints, at 43d1e514; the test split, seeds 9200–9215,
/// scored once afterwards met the pre-registered test bar
/// (docs/results/breathing_pause_results.md). Its third test, the
/// autocorrelation peak, was chosen off, so the product has none.
pub const CEILING_RATE_METHOD: RateMethod = RateMethod::CountAdv;
/// The ceiling radar's amplitude-contrast test, from the same selection: an
/// estimate whose window's smallest quarter RMS is below 0.3 of its largest
/// (a drop of more than 70 % inside the window) is flagged Pause.
pub const CEILING_MIN_AMPLITUDE_CONTRAST: f64 = 0.3;

/// [`count_extrema`]'s thresholds: an excursion counts when it is at least
/// this share of the window's median excursion [D] ...
pub const COUNT_ADV_MEDIAN_SHARE: f64 = 0.25;
/// ... and at least this share of its largest one [D].
pub const COUNT_ADV_LARGEST_SHARE: f64 = 0.10;
/// Fewest whole cycles (maximum–minimum–maximum) for an extrema-counted
/// rate: the pre-registration's "fewer than 3 cycles: the PSD peak", so 4
/// maxima at least. Count's own fallback (COUNT_MIN_BREATHS) is not this.
pub const COUNT_ADV_MIN_CYCLES: usize = 3;
/// The lags the window's autocorrelation peak is sought over, s: the
/// periods of the breathing band, 60 to 6 /min.
pub const ACF_LAGS_S: (f64, f64) = (1.0, 10.0);

/// Breaths counted from a window's extrema (CountAdv), and how many maxima
/// were left: the extrema family of Schäfer & Kratky's advanced counting
/// (Ann Biomed Eng 2008;36:476), with our thresholds [D]. A breath is a
/// maximum–minimum–maximum cycle (the pre-registration's words).
/// - The turning points of `s`, alternating maximum and minimum, each at
///   its parabolic sub-sample position (a flat run at its middle, and only
///   where the signal turns there: a run to the window's end is none); a run
///   of one kind keeps its most extreme.
/// - The excursions between consecutive turning points; the threshold is
///   [`COUNT_ADV_MEDIAN_SHARE`] of their median and at least
///   [`COUNT_ADV_LARGEST_SHARE`] of their largest, both from the window's
///   own turning points.
/// - While the smallest excursion is below the threshold, its pair goes; the
///   neighbours keep the more extreme of the values merged into them.
/// - The breaths are the cycles between the maxima left: n maxima bound
///   n − 1 whole cycles. The rate is those cycles, plus the parts cut by the
///   window's ends, each against its neighbouring interval, as Count does.
///   `None` with fewer than [`COUNT_ADV_MIN_CYCLES`] whole cycles (fewer than
///   4 maxima; the caller then takes the PSD peak) or outside the band.
pub fn count_extrema(s: &[f64], fs: f64, lowest_bpm: f64, highest_bpm: f64) -> (Option<f64>, usize) {
    // (position, value, is a maximum). A turning point is where the signal
    // turns: a sample, or a run of equal samples (at its middle), above (or
    // below) both neighbours. A run to the window's end never turns, so a
    // stillness after the last trough is not a breath.
    let mut ext: Vec<(f64, f64, bool)> = Vec::new();
    let mut k = 1;
    while k + 1 < s.len() {
        let (a, b) = (s[k - 1], s[k]);
        let mut j = k;
        while j + 1 < s.len() && s[j + 1] == b {
            j += 1;
        }
        let Some(&c) = s.get(j + 1) else { break };
        let is_max = b > a && b > c;
        if is_max || (b < a && b < c) {
            let pos = if j > k {
                (k + j) as f64 / 2.0
            } else {
                let den = a - 2.0 * b + c;
                k as f64 + if den.abs() > f64::EPSILON { (0.5 * (a - c) / den).clamp(-0.5, 0.5) } else { 0.0 }
            };
            let p = (pos, b, is_max);
            match ext.last_mut() {
                Some(last) if last.2 == is_max => {
                    if (is_max && b > last.1) || (!is_max && b < last.1) {
                        *last = p;
                    }
                }
                _ => ext.push(p),
            }
        }
        k = j + 1;
    }
    let excursions = |e: &[(f64, f64, bool)]| e.windows(2).map(|w| (w[1].1 - w[0].1).abs()).collect::<Vec<f64>>();
    let mut first = excursions(&ext);
    if first.is_empty() {
        return (None, ext.iter().filter(|e| e.2).count());
    }
    first.sort_by(|a, b| a.total_cmp(b));
    let threshold = (COUNT_ADV_MEDIAN_SHARE * first[first.len() / 2]).max(COUNT_ADV_LARGEST_SHARE * first[first.len() - 1]);
    while ext.len() >= 2 {
        let exc = excursions(&ext);
        let (i, small) = exc.iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1)).map(|(i, &v)| (i, v)).expect("two turning points");
        if small >= threshold {
            break;
        }
        let more = |x: (f64, f64, bool), y: (f64, f64, bool)| if (x.2 && x.1 > y.1) || (!x.2 && x.1 < y.1) { x } else { y };
        if i >= 1 {
            ext[i - 1] = more(ext[i + 1], ext[i - 1]);
        }
        if i + 2 < ext.len() {
            ext[i + 2] = more(ext[i], ext[i + 2]);
        }
        ext.drain(i..=i + 1);
    }
    let maxima: Vec<f64> = ext.iter().filter(|e| e.2).map(|e| e.0).collect();
    let n = maxima.len();
    if n < COUNT_ADV_MIN_CYCLES + 1 {
        return (None, n);
    }
    let window = s.len() as f64;
    let (first_iv, last_iv) = (maxima[1] - maxima[0], maxima[n - 1] - maxima[n - 2]);
    let before = (maxima[0] / first_iv).min(1.0);
    let after = ((window - 1.0 - maxima[n - 1]) / last_iv).min(1.0);
    let rate = 60.0 * ((n - 1) as f64 + before + after) / (window / fs);
    ((lowest_bpm..=highest_bpm).contains(&rate).then_some(rate), n)
}

/// The RMS of a window's four quarters (`s` split at n/4, n/2 and 3n/4).
pub fn quarter_rms(s: &[f64]) -> [f64; 4] {
    let n = s.len();
    core::array::from_fn(|k| {
        let q = &s[k * n / 4..(k + 1) * n / 4];
        if q.is_empty() {
            0.0
        } else {
            (q.iter().map(|x| x * x).sum::<f64>() / q.len() as f64).sqrt()
        }
    })
}

/// The window's amplitude contrast: its smallest quarter RMS over its
/// largest (near 0 where the motion collapses inside the window), 0 for a
/// window without motion.
pub fn amplitude_contrast(q: &[f64; 4]) -> f64 {
    let max = q.iter().copied().fold(0.0, f64::max);
    let min = q.iter().copied().fold(f64::INFINITY, f64::min);
    if max > 0.0 {
        min / max
    } else {
        0.0
    }
}

/// The largest local peak of the window's normalised autocorrelation
/// (biased estimate, mean removed) at lags `lags_s` (s), 0 when it has none
/// there: a periodicity measure [D].
pub fn autocorrelation_peak(s: &[f64], fs: f64, lags_s: (f64, f64)) -> f64 {
    let n = s.len();
    let m = s.iter().sum::<f64>() / n.max(1) as f64;
    let x: Vec<f64> = s.iter().map(|v| v - m).collect();
    let r0: f64 = x.iter().map(|v| v * v).sum();
    if n < 3 || r0 <= 0.0 {
        return 0.0;
    }
    let r = |lag: usize| x[..n - lag].iter().zip(&x[lag..]).map(|(a, b)| a * b).sum::<f64>() / r0;
    let lo = ((lags_s.0 * fs).round() as usize).max(1);
    let hi = ((lags_s.1 * fs).round() as usize).min(n - 2);
    let mut best = 0.0f64;
    for lag in lo..=hi {
        let v = r(lag);
        if v > r(lag - 1) && v >= r(lag + 1) {
            best = best.max(v);
        }
    }
    best
}

impl Default for BreathingConfig {
    fn default() -> Self {
        BreathingConfig {
            lowest_rate_bpm: 6.0,
            highest_rate_bpm: 60.0,
            time_series_length_s: 20.0,
            num_distances_to_analyze: 3,
            distance_determination_duration_s: 5.0,
            presence_ratio: 4.0,
            max_speed_m_s: 0.02,
            large_motion_s: 0.15,
            filter_settle_s: 5.0,
            presence_periods: 1.0,
            variance_block_s: 0.05,
            psd_bin_hz: 20.0 / 4096.0,
            min_motion_snr_db: GATE_MIN_MOTION_SNR_DB,
            min_quality: GATE_MIN_QUALITY,
            max_fast_share: GATE_MAX_FAST_SHARE,
            rate_method: CEILING_RATE_METHOD,
            min_amplitude_contrast: Some(CEILING_MIN_AMPLITUDE_CONTRAST),
        }
    }
}

impl BreathingConfig {
    /// The robot's head radar's pipeline (vigil-core `head_radar_config`,
    /// run by the robot node): the defaults' steps, windows and large-motion
    /// speed, with the report gate chosen on the head radar's own validation
    /// (`HEAD_GATE_*`), not the ceiling's, which was chosen for a radar above
    /// a bed. It counts zero crossings and has no amplitude-contrast test, set
    /// here and not taken from the ceiling's defaults: its gate and
    /// HEAD_VALIDATED_LOA_BPM were frozen on its own validation, which the
    /// breath-pause selection did not run
    /// (docs/results/breathing_pause_preregistration.md section 3).
    pub fn head_radar() -> Self {
        BreathingConfig {
            min_motion_snr_db: HEAD_GATE_MIN_MOTION_SNR_DB,
            min_quality: HEAD_GATE_MIN_QUALITY,
            max_fast_share: HEAD_GATE_MAX_FAST_SHARE,
            rate_method: RateMethod::Count,
            min_amplitude_contrast: None,
            ..BreathingConfig::default()
        }
    }

    /// Every length the pipeline counts in frames, at `frame_rate_hz`: the one
    /// place they are derived from the configuration's seconds and hertz, so
    /// they follow the radar's frame rate (RadarConfig).
    pub fn frame_counts(&self, frame_rate_hz: f64) -> FrameCounts {
        let fs = frame_rate_hz;
        FrameCounts {
            series: (self.time_series_length_s * fs).round() as usize,
            determination: (self.distance_determination_duration_s * fs).round() as usize,
            filter_settle: (self.filter_settle_s * fs).round() as usize,
            presence: (self.presence_periods * 60.0 / self.lowest_rate_bpm * fs).round() as usize,
            large_motion: (self.large_motion_s * fs).round() as usize,
            block: ((self.variance_block_s * fs).round() as usize).max(1),
            nfft: (fs / self.psd_bin_hz).round() as usize,
        }
    }
}

/// The pipeline's lengths in frames at one frame rate
/// ([`BreathingConfig::frame_counts`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct FrameCounts {
    /// The analysis window (`time_series_length_s`).
    pub series: usize,
    /// Distance determination (`distance_determination_duration_s`).
    pub determination: usize,
    /// Band-pass output dropped after a (re)start (`filter_settle_s`).
    pub filter_settle: usize,
    /// The presence check's window (`presence_periods` of the lowest rate).
    pub presence: usize,
    /// Consecutive fast frames before analysis pauses (`large_motion_s`).
    pub large_motion: usize,
    /// Frames averaged into one block of the variance measures (`variance_block_s`).
    pub block: usize,
    /// FFT length (`psd_bin_hz`).
    pub nfft: usize,
}

/// Report gate thresholds, frozen from the validation split of
/// `vigil_breathing_validate` (vigil-vitals-lab: 16 validation nights,
/// seeds 1000–1015, objective fixed before the first run: the largest share
/// reported with validation MAE ≤ 1.0 /min, PLAN G4; the test split was
/// scored once afterwards). Chosen at the product as it is: the ceiling
/// radar at 650 Hz (D-29) counting breaths (RateMethod::Count), run at
/// 34f8b1c. docs/results/radar_vitals.md has the run, the test agreement and
/// what the gate does not catch (obstructive apnoeas).
///
/// Re-selected at 983ccdfe for ledger N-36 under the objective as amended
/// before that run: a gate must also pass the day acceptance check's test
/// at 4.0 /min on its validation estimates
/// (docs/results/breathing_gate_preregistration.md section 3). The
/// re-selection chose these same values, so the gate is unchanged from
/// e2a35653's.
pub const GATE_MIN_MOTION_SNR_DB: f64 = 15.0;
pub const GATE_MIN_QUALITY: f64 = 2.0;
pub const GATE_MAX_FAST_SHARE: f64 = 0.10;

/// The robot's head radar's report gate (`BreathingConfig::head_radar`),
/// frozen from the validation split of `vigil_head_radar_validate`
/// (vigil-vitals-lab: 96 scenes of a person lying on the floor at robot-like
/// geometries, seeds 1000–1095, the objective above fixed before the run; the
/// test split, seeds 9000–9095, scored once afterwards).
/// docs/results/head_radar_vitals.md has the run and its test agreement.
pub const HEAD_GATE_MIN_MOTION_SNR_DB: f64 = 6.0;
pub const HEAD_GATE_MIN_QUALITY: f64 = 8.0;
pub const HEAD_GATE_MAX_FAST_SHARE: f64 = 0.0;
/// The head radar's 95 % limits of agreement under its gate, measured on the
/// test split of the same run (−5.15 to +5.00 /min;
/// docs/results/head_radar_vitals.md), the larger magnitude rounded up as
/// `VALIDATED_LOA_BPM` is for the ceiling. Checks of the robot's estimates
/// against truth use this one.
pub const HEAD_VALIDATED_LOA_BPM: f32 = 5.2;

/// The 95 % limits of agreement of reported estimates against the
/// simulator's breaths under the frozen gate above, measured on the test
/// split of the re-selection run at 983ccdfe (−4.00036 to +3.55101 /min,
/// 9818 estimates; −4.00 to +3.55 in docs/results/radar_vitals.md), the
/// larger magnitude rounded up to 0.1 /min. Checks that compare a
/// recording's estimates with truth use this, not a guess.
///
/// 4.1 is a knife edge. The larger magnitude, 4.00036, is 0.00036 /min
/// above 4.0, and the rule as frozen says rounded up
/// (docs/results/breathing_gate_preregistration.md section 4 step 5).
/// e2a35653 had set 4.0 from the regen-2 run's limits printed to two
/// decimals (−4.00 to +3.55). The re-derived value differs from that 4.0, so
/// the day's acceptance check judges the ceiling radar at 4.1 from the
/// re-derivation on. L in the gate's constraint (b) stays 4.0
/// (vigil-vitals-lab CEILING_SELECTION_LOA_BPM).
///
/// The breath-pause selection re-derived it by the same rule on its test
/// split under the frozen candidate above (CEILING_RATE_METHOD,
/// CEILING_MIN_AMPLITUDE_CONTRAST; docs/results/breathing_pause_results.md):
/// limits −4.119 to +4.670 /min (37230 estimates), the larger magnitude
/// rounded up to 4.7. That is above 4.1, so it was not adopted
/// (docs/results/breathing_pause_preregistration.md section 6), and 4.1
/// stays by the engineering review's ruling of 2026-11-23. Both facts hold on that
/// split. 4.1 bounds the errors empirically: 3.95 % of the asleep test
/// estimates are beyond it (1380 of 34894), inside the day check's 5 %
/// test. The parametric limits (bias ± 1.96 SD) are wider because the
/// errors' tails are heavy (95th percentile of |error| 3.22 /min). The
/// product before the freeze (K0) re-derives to 5.3 on the same split
/// (−5.232 to +4.438).
pub const VALIDATED_LOA_BPM: f32 = 4.1;

/// Event counters, for diagnostics and the sweep tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct BreathingStats {
    pub frames: u64,
    pub no_presence: u32,
    pub large_motion_restarts: u32,
    pub presence_lost: u32,
    pub estimates: u32,
    /// Estimates flagged (not reportable), by reason.
    pub flagged_low_signal: u32,
    pub flagged_irregular: u32,
    pub flagged_motion: u32,
    pub flagged_pause: u32,
}

/// The PSD over the breathing band that one estimate's peak search used
/// (read-only trace for display; it does not feed back into processing).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct BandPsd {
    /// Frequency of `psd[0]`, Hz (the lowest-rate bin).
    pub f0_hz: f64,
    /// Bin spacing, Hz (frame rate / `nfft`).
    pub df_hz: f64,
    /// Unnormalised one-sided periodogram (Hann window, zero-padded to `nfft`)
    /// summed over the analysed points, m² per bin; bins `lo..=hi` of the band.
    pub psd: Vec<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum AppState {
    NoPresence,
    DetermineDistance,
    EstimateBreathing,
    /// Large motion seen; distance will be re-determined.
    IntraPresence,
}

/// One rate from the [`RateEstimator`].
#[derive(Clone, Debug, PartialEq)]
pub struct RateOut {
    pub rate_bpm: f64,
    /// Peak power over the mean power in the band.
    pub quality: f64,
    /// [`amplitude_contrast`] of the counted channel's window
    /// ([`RateEstimator::counted_series`]).
    pub amplitude_contrast: f64,
    pub psd: BandPsd,
}

/// The gate on one estimate, in order: too much fast motion, too little
/// modulation, the breathing motion collapsing inside the window (only with
/// `min_amplitude_contrast` set), then a peak that does not stand out. Each
/// refuses a value that is not finite (`x > max` and `x < min` alone would
/// pass a NaN): a non-finite motion share is Motion, a non-finite modulation
/// SNR LowSignal, a non-finite contrast Pause (when tested), a non-finite
/// quality Irregular.
pub fn gate_flag(cfg: &BreathingConfig, fast_share: f64, motion_snr_db: f64, amplitude_contrast: f64, quality: f64) -> BreathingFlag {
    if !fast_share.is_finite() || fast_share > cfg.max_fast_share {
        BreathingFlag::Motion
    } else if !motion_snr_db.is_finite() || motion_snr_db < cfg.min_motion_snr_db {
        BreathingFlag::LowSignal
    } else if cfg.min_amplitude_contrast.is_some_and(|c| !(amplitude_contrast >= c)) {
        BreathingFlag::Pause
    } else if !quality.is_finite() || quality < cfg.min_quality {
        BreathingFlag::Irregular
    } else {
        BreathingFlag::Ok
    }
}

/// Steps 4–5: band-pass each displacement channel, keep the last
/// `time_series_length_s`, and every half window take a rate: the breaths
/// counted ([`RateMethod::Count`], the default) or the PSD peak in the
/// breathing band (summed over channels), which also gives the quality.
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct RateEstimator {
    fs: f64,
    method: RateMethod,
    lowest_rate_bpm: f64,
    highest_rate_bpm: f64,
    nfft: usize,
    cap: usize,
    filters: Vec<BandPass>,
    series: Vec<Vec<f64>>,
    new_since_estimate: usize,
    settle_left: usize,
    /// Samples the band-pass settles for after a (re)start.
    settle: usize,
    last_psd: Option<BandPsd>,
}

impl RateEstimator {
    pub fn new(channels: usize, fs: f64, cfg: &BreathingConfig) -> Self {
        let (fl, fh) = (cfg.lowest_rate_bpm / 60.0, cfg.highest_rate_bpm / 60.0);
        let counts = cfg.frame_counts(fs);
        RateEstimator {
            fs,
            method: cfg.rate_method,
            lowest_rate_bpm: cfg.lowest_rate_bpm,
            highest_rate_bpm: cfg.highest_rate_bpm,
            nfft: counts.nfft,
            cap: counts.series,
            filters: (0..channels).map(|_| BandPass::new(fl, fh, fs)).collect(),
            series: vec![Vec::new(); channels],
            new_since_estimate: 0,
            settle_left: counts.filter_settle,
            settle: counts.filter_settle,
            last_psd: None,
        }
    }

    /// Start afresh, as at construction: new filters, an empty window, the
    /// settling time again.
    fn restart(&mut self) {
        let (fl, fh) = (self.lowest_rate_bpm / 60.0, self.highest_rate_bpm / 60.0);
        let fs = self.fs;
        self.filters.iter_mut().for_each(|f| *f = BandPass::new(fl, fh, fs));
        self.series.iter_mut().for_each(Vec::clear);
        self.new_since_estimate = 0;
        self.settle_left = self.settle;
        self.last_psd = None;
    }

    /// One sample per channel of accumulated displacement, m. Returns a rate
    /// when half of the window is new since the last one. A sample that is
    /// not finite gives no estimate: it would carry through the band-pass
    /// into every later window (a band-floor rate with a NaN quality), so the
    /// stage restarts and estimates again only once a window of finite
    /// samples has filled.
    pub fn push(&mut self, displacement: &[f64]) -> Option<RateOut> {
        if displacement.iter().any(|d| !d.is_finite()) {
            self.restart();
            return None;
        }
        let settling = self.settle_left > 0;
        self.settle_left = self.settle_left.saturating_sub(1);
        for (i, &d) in displacement.iter().enumerate() {
            let y = self.filters[i].process(d);
            if settling {
                continue;
            }
            self.series[i].push(y);
            if self.series[i].len() > self.cap {
                let excess = self.series[i].len() - self.cap;
                self.series[i].drain(..excess);
            }
        }
        self.new_since_estimate += 1;
        if self.series[0].len() < self.cap || self.new_since_estimate < self.cap / 2 {
            return None;
        }
        self.new_since_estimate = 0;
        self.estimate()
    }

    /// The window's PSD (summed over channels) in the breathing band: the
    /// peak's rate, its quality (peak over band mean) and the band, exactly as
    /// the estimate reads them.
    fn band_peak(&self) -> Option<(f64, f64, BandPsd)> {
        let (fs, nfft) = (self.fs, self.nfft);
        let mut psd = vec![0.0f64; nfft / 2 + 1];
        for s in &self.series {
            for (acc, p) in psd.iter_mut().zip(periodogram(s, nfft)) {
                *acc += p;
            }
        }
        let lo = (self.lowest_rate_bpm / 60.0 * nfft as f64 / fs).floor() as usize;
        let hi = ((self.highest_rate_bpm / 60.0 * nfft as f64 / fs).ceil() as usize).min(psd.len() - 1);
        let (bin, peak) = peak_in_band(&psd, lo, hi)?;
        let band = BandPsd { f0_hz: lo as f64 * fs / nfft as f64, df_hz: fs / nfft as f64, psd: psd[lo..=hi].to_vec() };
        let band_mean = psd[lo..=hi].iter().sum::<f64>() / (hi - lo + 1) as f64;
        Some((bin * fs / nfft as f64 * 60.0, peak / band_mean.max(f64::MIN_POSITIVE), band))
    }

    fn estimate(&mut self) -> Option<RateOut> {
        let (spectral, quality, band) = self.band_peak()?;
        self.last_psd = Some(band.clone());
        let rate_bpm = match self.method {
            RateMethod::PsdPeak => spectral,
            RateMethod::Count => self.counted_rate_bpm().unwrap_or(spectral),
            RateMethod::CountAdv => self.counted_adv_rate_bpm().unwrap_or(spectral),
        };
        let amplitude_contrast = amplitude_contrast(&quarter_rms(self.counted_series().unwrap_or(&[])));
        Some(RateOut { rate_bpm, quality, amplitude_contrast, psd: band })
    }

    /// Trace accessor (read-only, no effect on processing): the PSD peak's
    /// rate of the current window, the rate the estimate falls back to when
    /// too few breaths are clear. On the window an estimate was just made
    /// from it is that estimate's spectral rate.
    pub fn spectral_rate_bpm(&self) -> Option<f64> {
        self.band_peak().map(|(rate, _, _)| rate)
    }

    /// The window's sample rate, Hz (the radar's frame rate).
    pub fn sample_rate_hz(&self) -> f64 {
        self.fs
    }

    /// Trace accessor (read-only): the channel the breaths are counted on,
    /// the one with the most breathing power ([`RateEstimator::counted_rate_bpm`]).
    pub fn counted_series(&self) -> Option<&[f64]> {
        self.series.iter().max_by(|a, b| a.iter().map(|x| x * x).sum::<f64>().total_cmp(&b.iter().map(|x| x * x).sum::<f64>())).map(|s| s.as_slice())
    }

    /// The breaths in the window counted from its extrema
    /// ([`count_extrema`]) on the counted channel, with the PSD peak when
    /// fewer than [`COUNT_ADV_MIN_CYCLES`] whole cycles are clear (the
    /// fallback Count has, at its own threshold): [`RateMethod::CountAdv`],
    /// the ceiling radar's rate since the breath-pause selection
    /// (docs/results/breathing_pause_preregistration.md, CountAdv).
    pub fn counted_adv_rate_bpm(&self) -> Option<f64> {
        let s = self.counted_series()?;
        count_extrema(s, self.fs, self.lowest_rate_bpm, self.highest_rate_bpm).0.or_else(|| self.spectral_rate_bpm())
    }

    /// The breaths in the window, counted ([`RateMethod::Count`]) on the
    /// channel with the most breathing power: a breath is an upward zero
    /// crossing of the band-passed displacement after it has been below
    /// −h, and it reaches +h before the next one counts, with h =
    /// [`COUNT_HYSTERESIS`] of the 75th percentile of |x| [D]. The rate is
    /// the cycles in the window over its length: the whole ones between the
    /// first and the last counted crossing (times interpolated between
    /// samples), plus the parts cut by the window's ends, each against its
    /// neighbouring interval [D], so it counts the breaths taken in the
    /// window as the truth does (test
    /// `counting_follows_the_breaths_taken_in_irregular_breathing`). `None`
    /// with fewer than [`COUNT_MIN_BREATHS`] crossings, or outside the breathing band.
    pub fn counted_rate_bpm(&self) -> Option<f64> {
        let s = self.counted_series()?;
        let mut mags: Vec<f64> = s.iter().map(|x| x.abs()).collect();
        if mags.len() < 3 {
            return None;
        }
        mags.sort_by(|a, b| a.total_cmp(b));
        let h = COUNT_HYSTERESIS * mags[(3 * mags.len()) / 4];
        if h <= 0.0 {
            return None;
        }
        let mut crossings: Vec<f64> = Vec::new();
        let (mut armed, mut reached) = (false, true);
        for k in 1..s.len() {
            let (a, b) = (s[k - 1], s[k]);
            if b < -h && reached {
                armed = true;
            }
            if armed && a < 0.0 && b >= 0.0 {
                crossings.push((k - 1) as f64 + a / (a - b));
                armed = false;
                reached = false;
            }
            if b > h {
                reached = true;
            }
        }
        let n = crossings.len();
        if n < COUNT_MIN_BREATHS {
            return None;
        }
        // Whole cycles between the first and last crossing, plus the parts of
        // the cycles cut by the window's ends, each measured against its
        // neighbouring interval.
        let window = s.len() as f64;
        let (first, last) = (crossings[1] - crossings[0], crossings[n - 1] - crossings[n - 2]);
        let before = (crossings[0] / first).min(1.0);
        let after = ((window - 1.0 - crossings[n - 1]) / last).min(1.0);
        let rate = 60.0 * ((n - 1) as f64 + before + after) / (window / self.fs);
        (self.lowest_rate_bpm..=self.highest_rate_bpm).contains(&rate).then_some(rate)
    }

    /// The band-passed series of channel `i`, oldest first.
    pub fn series(&self, i: usize) -> Option<&[f64]> {
        self.series.get(i).map(|s| s.as_slice())
    }

    pub fn last_psd(&self) -> Option<&BandPsd> {
        self.last_psd.as_ref()
    }
}

/// Per-frame signal measures at the centre analysed point.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
struct FrameSignal {
    /// Frame-mean IQ.
    z: Iq,
    /// Per-sweep noise power from sweep-to-sweep differences.
    noise: f64,
    /// The frame's step exceeded the large-motion speed.
    fast: bool,
}

#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct BreathingProcessor {
    radar: RadarConfig,
    cfg: BreathingConfig,
    state: AppState,
    /// Block means (`FrameCounts::block` frames each) of every point during
    /// distance determination.
    determination: Vec<Vec<Iq>>,
    /// The block being summed for `determination`, and its frame count.
    block_sum: Vec<Iq>,
    block_frames: usize,
    points: Vec<usize>,
    prev: Vec<Iq>,
    cumulative: Vec<f64>,
    rate: Option<RateEstimator>,
    last: Option<BreathingEstimate>,
    fast_frames: usize,
    /// The configuration's lengths in frames at the radar's frame rate.
    counts: FrameCounts,
    /// The frame number (`stats.frames`) and power-weighted mean step, m, of
    /// the last frame the tracker measured a step on (trace only).
    last_step: Option<(u64, f64)>,
    stats: BreathingStats,
    /// Median slow-time variance over all points at distance determination (noise floor).
    noise_var: f64,
    /// Recent block means of the centre point, for the presence check, and
    /// the block being summed (sum, frames).
    recent: VecDeque<Iq>,
    recent_block: (Iq, usize),
    /// Signal measures over the analysis window, centre point.
    window: VecDeque<FrameSignal>,
}

/// Slow-time (complex) variance of a set of samples.
fn complex_variance<'a>(it: impl Iterator<Item = &'a Iq> + Clone) -> f64 {
    let n = it.clone().count().max(1) as f64;
    let (mr, mi) = it.clone().fold((0.0, 0.0), |(r, i), z| (r + z.re as f64, i + z.im as f64));
    let (mr, mi) = (mr / n, mi / n);
    it.map(|z| (z.re as f64 - mr).powi(2) + (z.im as f64 - mi).powi(2)).sum::<f64>() / n
}

/// Per-sweep noise power of a frame: half the median over points of the mean
/// squared difference between consecutive sweeps. Within one frame (1 ms
/// apart at the ceiling's 1 kHz, 1.25 ms at the head radar's 800 Hz) a chest
/// moves by micrometres, so the difference is noise;
/// the median keeps a fast-moving point from inflating it.
pub fn sweep_noise_power(frame: &RadarFrame) -> f64 {
    let n = frame.num_points as usize;
    let s = frame.sweeps();
    if n == 0 || s < 2 {
        return f64::NAN;
    }
    let mut per_point: Vec<f64> = (0..n)
        .map(|k| {
            (1..s)
                .map(|sw| {
                    let a = frame.sample(sw, k);
                    let b = frame.sample(sw - 1, k);
                    ((a.re - b.re) as f64).powi(2) + ((a.im - b.im) as f64).powi(2)
                })
                .sum::<f64>()
                / (s - 1) as f64
        })
        .collect();
    per_point.sort_by(|a, b| a.partial_cmp(b).unwrap());
    0.5 * per_point[n / 2]
}

impl BreathingProcessor {
    pub fn new(radar: RadarConfig, cfg: BreathingConfig) -> Self {
        let counts = cfg.frame_counts(radar.frame_rate_hz);
        assert!(counts.nfft >= counts.series, "the FFT must hold the analysis window: {counts:?}");
        BreathingProcessor {
            radar,
            cfg,
            state: AppState::DetermineDistance,
            determination: Vec::new(),
            block_sum: Vec::new(),
            block_frames: 0,
            points: Vec::new(),
            prev: Vec::new(),
            cumulative: Vec::new(),
            rate: None,
            last: None,
            fast_frames: 0,
            counts,
            last_step: None,
            stats: BreathingStats::default(),
            noise_var: 0.0,
            recent: VecDeque::new(),
            recent_block: (Iq::ZERO, 0),
            window: VecDeque::new(),
        }
    }

    pub fn state(&self) -> AppState {
        self.state
    }

    pub fn stats(&self) -> BreathingStats {
        self.stats
    }

    pub fn analysed_points(&self) -> &[usize] {
        &self.points
    }

    fn series_len(&self) -> usize {
        self.counts.series
    }

    fn restart_determination(&mut self, state: AppState) {
        self.state = state;
        self.determination.clear();
        self.points.clear();
        self.rate = None;
        self.cumulative.clear();
        self.prev.clear();
        self.fast_frames = 0;
        self.recent.clear();
        self.recent_block = (Iq::ZERO, 0);
        self.block_frames = 0;
        self.window.clear();
    }

    /// Feed one frame. Returns a new estimate when one is produced (flagged
    /// estimates included; [`BreathingEstimate::reportable`] says which count).
    pub fn push(&mut self, frame: &RadarFrame) -> Option<BreathingEstimate> {
        self.stats.frames += 1;
        let z = frame.mean_sweep();
        match self.state {
            AppState::NoPresence | AppState::DetermineDistance | AppState::IntraPresence => {
                if self.counts.block == 1 {
                    self.determination.push(z);
                } else if let Some(mean) = self.determination_block(z) {
                    self.determination.push(mean);
                }
                let need = (self.counts.determination / self.counts.block).max(1);
                if self.determination.len() >= need {
                    self.choose_points();
                }
                None
            }
            AppState::EstimateBreathing => {
                let noise = sweep_noise_power(frame);
                self.track(frame.t, &z, noise, frame.sweeps())
            }
        }
    }

    /// Adds a frame's means to the determination block; the block's means
    /// once it holds `FrameCounts::block` frames.
    fn determination_block(&mut self, z: Vec<Iq>) -> Option<Vec<Iq>> {
        if self.block_frames == 0 {
            self.block_sum = z;
        } else {
            for (s, v) in self.block_sum.iter_mut().zip(&z) {
                *s = *s + *v;
            }
        }
        self.block_frames += 1;
        if self.block_frames < self.counts.block {
            return None;
        }
        self.block_frames = 0;
        let inv = 1.0 / self.counts.block as f32;
        Some(std::mem::take(&mut self.block_sum).into_iter().map(|s| s.scale(inv)).collect())
    }

    fn choose_points(&mut self) {
        let n_pts = self.determination[0].len();
        let frames = self.determination.len();
        let mut var = vec![0.0f64; n_pts];
        for (k, v) in var.iter_mut().enumerate() {
            let (mut mr, mut mi) = (0.0, 0.0);
            for f in &self.determination {
                mr += f[k].re as f64;
                mi += f[k].im as f64;
            }
            mr /= frames as f64;
            mi /= frames as f64;
            *v = self
                .determination
                .iter()
                .map(|f| (f[k].re as f64 - mr).powi(2) + (f[k].im as f64 - mi).powi(2))
                .sum::<f64>()
                / frames as f64;
        }
        let mut sorted = var.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let median = sorted[n_pts / 2].max(f64::MIN_POSITIVE);
        let (best, &peak) = var.iter().enumerate().max_by(|a, b| a.1.partial_cmp(b.1).unwrap()).unwrap();
        self.determination.clear();
        if peak / median < self.cfg.presence_ratio {
            self.state = AppState::NoPresence;
            self.stats.no_presence += 1;
            return;
        }
        let half = self.cfg.num_distances_to_analyze / 2;
        let lo = best.saturating_sub(half);
        let hi = (lo + self.cfg.num_distances_to_analyze).min(n_pts);
        let lo = hi.saturating_sub(self.cfg.num_distances_to_analyze);
        self.points = (lo..hi).collect();
        self.rate = Some(RateEstimator::new(self.points.len(), self.radar.frame_rate_hz, &self.cfg));
        self.cumulative = vec![0.0; self.points.len()];
        self.prev.clear();
        self.noise_var = median;
        self.recent.clear();
        self.recent_block = (Iq::ZERO, 0);
        self.window.clear();
        self.state = AppState::EstimateBreathing;
    }

    /// True while the centre point still shows motion above the noise floor
    /// (in block means, as the noise floor was measured; between a block's
    /// frames nothing new is known, and the last answer was yes).
    fn still_present(&mut self, centre: Iq) -> bool {
        let b = self.counts.block;
        let centre = if b == 1 {
            centre
        } else {
            let (sum, n) = &mut self.recent_block;
            *sum = *sum + centre;
            *n += 1;
            if *n < b {
                return true;
            }
            let mean = sum.scale(1.0 / b as f32);
            self.recent_block = (Iq::ZERO, 0);
            mean
        };
        let window = (self.counts.presence / b).max(1);
        self.recent.push_back(centre);
        if self.recent.len() > window {
            self.recent.pop_front();
        }
        if self.recent.len() < window {
            return true;
        }
        complex_variance(self.recent.iter()) >= self.cfg.presence_ratio * self.noise_var
    }

    fn track(&mut self, t: Nanos, z: &[Iq], noise: f64, sweeps: usize) -> Option<BreathingEstimate> {
        let lambda = wavelength_m();
        let cur: Vec<Iq> = self.points.iter().map(|&k| z[k]).collect();
        if !self.still_present(cur[cur.len() / 2]) {
            self.stats.presence_lost += 1;
            self.restart_determination(AppState::DetermineDistance);
            return None;
        }
        if self.prev.is_empty() {
            self.prev = cur;
            return None;
        }
        let max_step = self.cfg.max_speed_m_s / self.radar.frame_rate_hz;
        // phase = -4 pi R / lambda, so dR = -dphi * lambda / (4 pi).
        let drs: Vec<f64> = (0..cur.len())
            .map(|i| -((cur[i] * self.prev[i].conj()).arg() as f64) * lambda / (4.0 * core::f64::consts::PI))
            .collect();
        // Large-motion test on the power-weighted mean step, sustained over frames.
        let w: Vec<f64> = cur.iter().map(|z| z.norm_sqr() as f64).collect();
        let wsum: f64 = w.iter().sum::<f64>().max(f64::MIN_POSITIVE);
        let mean_step = drs.iter().zip(&w).map(|(d, wi)| d * wi).sum::<f64>() / wsum;
        self.last_step = Some((self.stats.frames, mean_step));
        let fast = mean_step.abs() > max_step;
        if fast {
            self.fast_frames += 1;
            if self.fast_frames >= self.counts.large_motion {
                self.stats.large_motion_restarts += 1;
                self.restart_determination(AppState::IntraPresence);
                return None;
            }
        } else {
            self.fast_frames = 0;
        }
        for (i, dr) in drs.into_iter().enumerate() {
            self.cumulative[i] += dr;
        }
        let centre = cur[cur.len() / 2];
        self.prev = cur;
        let cap = self.series_len();
        self.window.push_back(FrameSignal { z: centre, noise, fast });
        if self.window.len() > cap {
            self.window.pop_front();
        }
        let out = self.rate.as_mut()?.push(&self.cumulative)?;
        Some(self.finish(t, out, sweeps))
    }

    /// Attach the IQ-measured signal levels and the gate decision.
    fn finish(&mut self, t: Nanos, out: RateOut, sweeps: usize) -> BreathingEstimate {
        let n = self.window.len().max(1) as f64;
        let noise = self.window.iter().map(|f| f.noise).sum::<f64>() / n;
        let echo_p = self.window.iter().map(|f| f.z.norm_sqr() as f64).sum::<f64>() / n;
        let mean_noise = noise / sweeps.max(1) as f64;
        let echo_snr = ((echo_p - mean_noise) / noise).max(1e-6);
        // The modulation over block means, against a block mean's noise.
        let b = self.counts.block;
        let (var, block_noise) = if b == 1 {
            (complex_variance(self.window.iter().map(|f| &f.z)), mean_noise)
        } else {
            let z: Vec<Iq> = self.window.iter().map(|f| f.z).collect();
            let inv = 1.0 / b as f32;
            let blocks: Vec<Iq> = z.rchunks_exact(b).map(|c| c.iter().fold(Iq::ZERO, |a, v| a + *v).scale(inv)).collect();
            (complex_variance(blocks.iter()), mean_noise / b as f64)
        };
        let motion_snr = ((var - block_noise) / block_noise).max(1e-6);
        let fast_share = self.window.iter().filter(|f| f.fast).count() as f64 / n;
        let motion_snr_db = 10.0 * motion_snr.log10();
        let flag = gate_flag(&self.cfg, fast_share, motion_snr_db, out.amplitude_contrast, out.quality);
        match flag {
            BreathingFlag::Ok => {}
            BreathingFlag::LowSignal => self.stats.flagged_low_signal += 1,
            BreathingFlag::Irregular => self.stats.flagged_irregular += 1,
            BreathingFlag::Motion => self.stats.flagged_motion += 1,
            BreathingFlag::Pause => self.stats.flagged_pause += 1,
        }
        let centre = self.points[self.points.len() / 2];
        let est = BreathingEstimate {
            t,
            rate_bpm: out.rate_bpm as f32,
            quality: out.quality as f32,
            distance_m: self.radar.point_distance_m(centre) as f32,
            echo_snr_db: (10.0 * echo_snr.log10()) as f32,
            motion_snr_db: motion_snr_db as f32,
            flag,
        };
        self.last = Some(est);
        self.stats.estimates += 1;
        est
    }

    pub fn last_estimate(&self) -> Option<BreathingEstimate> {
        self.last
    }

    /// Share of frames in the current analysis window whose step exceeded the
    /// large-motion speed (the Motion gate's measure; diagnostics and validation).
    pub fn window_fast_share(&self) -> f64 {
        let n = self.window.len();
        if n == 0 {
            return 0.0;
        }
        self.window.iter().filter(|f| f.fast).count() as f64 / n as f64
    }

    /// The gate thresholds in force.
    pub fn config(&self) -> &BreathingConfig {
        &self.cfg
    }

    /// Trace accessor (read-only, no effect on processing): the band-passed
    /// chest displacement of the centre analysed point, metres, oldest first,
    /// one sample per radar frame, at most `time_series_length_s` long.
    ///
    /// `None` unless estimating. Empty while the band-pass settles. Once it
    /// is non-empty, every `push` that leaves the processor estimating has
    /// appended exactly one sample, so the last element belongs to that frame.
    pub fn last_series(&self) -> Option<&[f64]> {
        if self.state != AppState::EstimateBreathing {
            return None;
        }
        self.rate.as_ref().and_then(|r| r.series(self.points.len() / 2))
    }

    /// Trace accessor (read-only): the breathing-band PSD of the last estimate.
    pub fn last_psd(&self) -> Option<&BandPsd> {
        self.rate.as_ref().and_then(|r| r.last_psd())
    }

    /// Trace accessor (read-only, no effect on processing): the rate stage
    /// while estimating. Right after a `push` that returned an estimate, its
    /// series are the window that estimate was made from.
    pub fn rate_stage(&self) -> Option<&RateEstimator> {
        if self.state != AppState::EstimateBreathing {
            return None;
        }
        self.rate.as_ref()
    }

    /// Trace accessor (read-only, no effect on processing): the power-weighted
    /// mean step of the analysed points over the frame just pushed, metres
    /// (positive away from the radar), the measure the large-motion test
    /// compares with `max_speed_m_s` / frame rate. `None` when that frame
    /// measured no step (not estimating, or the first frame after a restart).
    pub fn last_step_m(&self) -> Option<f64> {
        self.last_step.filter(|&(frame, _)| frame == self.stats.frames).map(|(_, step)| step)
    }

    /// The configuration's lengths in frames at this radar's frame rate.
    pub fn frame_counts(&self) -> FrameCounts {
        self.counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_core::radar::head_radar_config;

    /// Irregular breaths (period CV 25 %, raised-cosine cycles): counting
    /// follows the breaths actually taken in each window, as the truth does.
    /// (vitals-4's test, with its code, unchanged.)
    #[test]
    fn counting_follows_the_breaths_taken_in_irregular_breathing() {
        let fs = 20.0;
        let mut state = 7u64;
        let mut unit = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        // Breath start times: mean period 4 s (15 /min), uniform ±43 % (CV 25 %).
        let mut starts = vec![0.0];
        while *starts.last().unwrap() < 400.0 {
            let p = 4.0 * (1.0 + 0.866 * (2.0 * unit() - 1.0));
            starts.push(starts.last().unwrap() + p);
        }
        let wave = |t: f64| {
            let k = starts.partition_point(|&s| s <= t).saturating_sub(1);
            let (a, b) = (starts[k], starts[k + 1]);
            0.0025 * (1.0 - (2.0 * core::f64::consts::PI * (t - a) / (b - a)).cos())
        };
        let truth = |t0: f64, t1: f64| {
            let mut cycles = 0.0;
            for w in starts.windows(2) {
                let (a, b) = (w[0].max(t0), w[1].min(t1));
                if b > a {
                    cycles += (b - a) / (w[1] - w[0]);
                }
            }
            cycles * 60.0 / (t1 - t0)
        };
        let mae = |method: RateMethod| {
            let cfg = BreathingConfig { rate_method: method, ..BreathingConfig::default() };
            let mut est = RateEstimator::new(1, fs, &cfg);
            let mut errs = Vec::new();
            for k in 0..(400.0 * fs) as usize {
                let t = k as f64 / fs;
                if let Some(o) = est.push(&[wave(t)]) {
                    errs.push((o.rate_bpm - truth(t - 20.0, t)).abs());
                }
            }
            assert!(errs.len() >= 30, "{} estimates", errs.len());
            errs.iter().sum::<f64>() / errs.len() as f64
        };
        let (count, psd) = (mae(RateMethod::Count), mae(RateMethod::PsdPeak));
        eprintln!("irregular breathing: MAE counted {count:.2} /min, PSD peak {psd:.2} /min");
        assert!(count < 0.7 * psd, "counted {count:.2} vs PSD peak {psd:.2} /min");
        assert!(count < 1.5, "counted MAE {count:.2} /min");
    }

    /// The product counts: the ceiling radar from the window's extrema (the
    /// breath-pause selection), the head radar zero crossings (the held-out
    /// real-data result). The spectral peak still gives every estimate its
    /// quality, and the rate when too few breaths are clear: a steady
    /// 15 /min sine reads the same all three ways.
    #[test]
    fn the_product_counts_and_falls_back_to_the_spectral_peak() {
        assert_eq!(BreathingConfig::default().rate_method, RateMethod::CountAdv);
        assert_eq!(BreathingConfig::head_radar().rate_method, RateMethod::Count);
        let fs = 20.0;
        let run = |method: RateMethod| {
            let cfg = BreathingConfig { rate_method: method, ..BreathingConfig::default() };
            let mut est = RateEstimator::new(1, fs, &cfg);
            (0..(120.0 * fs) as usize).filter_map(|k| est.push(&[0.002 * (2.0 * core::f64::consts::PI * 0.25 * k as f64 / fs).sin()])).collect::<Vec<_>>()
        };
        let (a, c, p) = (run(RateMethod::CountAdv), run(RateMethod::Count), run(RateMethod::PsdPeak));
        assert_eq!((a.len(), c.len()), (p.len(), p.len()));
        for ((x, y), z) in a.iter().zip(&c).zip(&p) {
            assert!([x, y, z].iter().all(|o| (o.rate_bpm - 15.0).abs() < 0.3), "{} {} {}", x.rate_bpm, y.rate_bpm, z.rate_bpm);
            assert_eq!((x.quality, x.amplitude_contrast), (z.quality, z.amplitude_contrast));
            assert_eq!((y.quality, y.amplitude_contrast), (z.quality, z.amplitude_contrast));
        }
    }

    /// The ceiling's defaults are the breath-pause selection's frozen
    /// candidate (CountAdv, contrast 0.3, the autocorrelation test off): the
    /// estimate's rate is the extrema count, and its contrast is the one the
    /// lab measured, from the counted channel's four quarters.
    #[test]
    fn the_ceiling_defaults_are_the_frozen_breath_pause_candidate() {
        assert_eq!((CEILING_RATE_METHOD, CEILING_MIN_AMPLITUDE_CONTRAST), (RateMethod::CountAdv, 0.3));
        let cfg = BreathingConfig::default();
        assert_eq!((cfg.rate_method, cfg.min_amplitude_contrast), (CEILING_RATE_METHOD, Some(CEILING_MIN_AMPLITUDE_CONTRAST)));
        let fs = 20.0;
        let mut est = RateEstimator::new(2, fs, &cfg);
        let mut n = 0;
        for k in 0..(120.0 * fs) as usize {
            let t = k as f64 / fs;
            // Breaths at 13 /min whose depth swings by half over 40 s.
            let x = 0.002 * (1.0 + 0.5 * (2.0 * core::f64::consts::PI * t / 40.0).sin()) * (2.0 * core::f64::consts::PI * 13.0 / 60.0 * t).sin();
            if let Some(o) = est.push(&[x, 0.3 * x]) {
                assert_eq!(Some(o.rate_bpm), est.counted_adv_rate_bpm(), "at {t} s");
                let s = est.counted_series().unwrap();
                assert_eq!(o.amplitude_contrast, amplitude_contrast(&quarter_rms(s)), "at {t} s");
                assert!((o.rate_bpm - 13.0).abs() < 1.0, "{o:?}");
                n += 1;
            }
        }
        assert!(n >= 8, "{n} estimates");
    }

    /// A sample that is not finite gives no estimate: the stage restarts, so
    /// no window that held it is estimated, and the next estimate comes one
    /// settling time and one full window after it, finite and on the rate.
    /// Before, a NaN carried through the band-pass into every later window as
    /// a band-floor rate with a NaN quality (seen on a public overnight
    /// dataset whose recordings end in NaN frames).
    #[test]
    fn a_non_finite_sample_gives_no_estimate_and_the_stage_starts_again() {
        let fs = 10.0;
        let cfg = BreathingConfig::default();
        let counts = cfg.frame_counts(fs);
        let x = |k: usize| 0.002 * (2.0 * core::f64::consts::PI * 0.25 * k as f64 / fs).sin();
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut est = RateEstimator::new(1, fs, &cfg);
            let k_bad = 600;
            let mut out = Vec::new();
            for k in 0..1200 {
                let v = if k == k_bad { bad } else { x(k) };
                if let Some(o) = est.push(&[v]) {
                    out.push((k, o));
                }
            }
            assert!(out.iter().any(|(k, _)| *k < k_bad), "estimates before the bad sample");
            let first_after = out.iter().find(|(k, _)| *k > k_bad).map(|(k, _)| *k).expect("estimates again after it");
            assert_eq!(first_after, k_bad + counts.filter_settle + counts.series, "{bad}: one settling time and one window later");
            for (k, o) in &out {
                assert!(o.rate_bpm.is_finite() && o.quality.is_finite() && (o.rate_bpm - 15.0).abs() < 0.3, "{bad} at {k}: {} /min, quality {}", o.rate_bpm, o.quality);
            }
        }
    }

    /// Every comparison of the gate refuses a value that is not finite,
    /// wherever it came from, with the flag of its own check; finite values
    /// are judged by the thresholds, in the same order, as before. The
    /// thresholds are the test's own (finite, a motion share below 1), not
    /// the frozen gate's, which the validation run may set to "off".
    #[test]
    fn every_gate_comparison_refuses_a_value_that_is_not_finite() {
        let cfg = BreathingConfig { min_motion_snr_db: 15.0, min_quality: 2.0, max_fast_share: 0.10, min_amplitude_contrast: Some(0.3), ..BreathingConfig::default() };
        let (share, snr, c, q) = (0.0, cfg.min_motion_snr_db + 10.0, 0.9, cfg.min_quality + 1.0);
        assert_eq!(gate_flag(&cfg, share, snr, c, q), BreathingFlag::Ok);
        assert_eq!(gate_flag(&cfg, cfg.max_fast_share + 0.1, snr, c, q), BreathingFlag::Motion);
        assert_eq!(gate_flag(&cfg, share, cfg.min_motion_snr_db - 0.1, c, q), BreathingFlag::LowSignal);
        assert_eq!(gate_flag(&cfg, share, snr, 0.29, q), BreathingFlag::Pause);
        assert_eq!(gate_flag(&cfg, share, snr, c, cfg.min_quality - 0.1), BreathingFlag::Irregular);
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(gate_flag(&cfg, bad, snr, c, q), BreathingFlag::Motion, "motion share {bad}");
            assert_eq!(gate_flag(&cfg, share, bad, c, q), BreathingFlag::LowSignal, "modulation SNR {bad}");
            assert_eq!(gate_flag(&cfg, share, snr, c, bad), BreathingFlag::Irregular, "quality {bad}");
        }
        assert_eq!(gate_flag(&cfg, share, snr, f64::NAN, q), BreathingFlag::Pause, "a contrast that is not a number fails its test");
        assert_eq!(gate_flag(&cfg, share, snr, f64::NEG_INFINITY, q), BreathingFlag::Pause);
        assert_eq!(gate_flag(&cfg, 1.0, f64::NAN, f64::NAN, f64::NAN), BreathingFlag::Motion, "motion is judged first, as before");
        assert_eq!(gate_flag(&cfg, share, f64::NAN, f64::NAN, f64::NAN), BreathingFlag::LowSignal, "then modulation");
    }

    /// Pause sits in the gate's order after Motion and LowSignal and before
    /// Irregular (docs/results/breathing_pause_preregistration.md section 3):
    /// a window that is both moving (or weak) and collapsed is Motion (or
    /// LowSignal), one that is collapsed and has no dominant peak is Pause.
    /// The test is its threshold's: a contrast at it passes, below it fails.
    /// Without the test (the head radar) the contrast decides nothing.
    #[test]
    fn the_pause_flag_comes_after_motion_and_low_signal_and_before_irregular() {
        let cfg = BreathingConfig::default();
        let c0 = CEILING_MIN_AMPLITUDE_CONTRAST;
        let (share, snr, q) = (0.0, cfg.min_motion_snr_db + 10.0, cfg.min_quality + 1.0);
        let (collapsed, peakless) = (0.05, cfg.min_quality - 0.5);
        assert_eq!(gate_flag(&cfg, 1.0, snr, collapsed, peakless), BreathingFlag::Motion);
        assert_eq!(gate_flag(&cfg, share, cfg.min_motion_snr_db - 1.0, collapsed, peakless), BreathingFlag::LowSignal);
        assert_eq!(gate_flag(&cfg, share, snr, collapsed, peakless), BreathingFlag::Pause);
        assert_eq!(gate_flag(&cfg, share, snr, c0, peakless), BreathingFlag::Irregular);
        assert_eq!(gate_flag(&cfg, share, snr, c0, q), BreathingFlag::Ok, "at the threshold: passes");
        assert_eq!(gate_flag(&cfg, share, snr, c0.next_down(), q), BreathingFlag::Pause, "just below it: withheld");
        let head = BreathingConfig::head_radar();
        let (snr, q) = (head.min_motion_snr_db + 10.0, head.min_quality + 1.0);
        for c in [0.0, collapsed, f64::NAN] {
            assert_eq!(gate_flag(&head, 0.0, snr, c, q), BreathingFlag::Ok, "head radar, contrast {c}");
        }
    }

    /// Frames of the ceiling radar holding one chest whose range follows
    /// `disp(t)` (m): its echo at point `k` and, at half the amplitude, at
    /// the points beside it (the pulse spans them), and pseudo-noise of
    /// ±0.5 on every sample.
    fn chest_frames(radar: &RadarConfig, k: usize, secs: f64, disp: impl Fn(f64) -> f64) -> Vec<RadarFrame> {
        let lambda = wavelength_m();
        let (n, s) = (radar.num_points as usize, radar.sweeps_per_frame as usize);
        let mut state = 4242u64;
        let mut noise = move || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((state >> 11) as f64 / (1u64 << 53) as f64 - 0.5) as f32
        };
        (0..(secs * radar.frame_rate_hz) as usize)
            .map(|f| {
                let t0 = f as f64 / radar.frame_rate_hz;
                let mut iq = Vec::with_capacity(n * s);
                for sw in 0..s {
                    let phase = -4.0 * core::f64::consts::PI * (1.6 + disp(t0 + sw as f64 / radar.sweep_rate_hz)) / lambda;
                    for p in 0..n {
                        let a = if p == k { 30.0 } else if p + 1 == k || p == k + 1 { 15.0 } else { 0.0 };
                        iq.push(Iq::new((a * phase.cos()) as f32 + noise(), (a * phase.sin()) as f32 + noise()));
                    }
                }
                RadarFrame { t: Nanos::from_secs_f64(t0), seq: f as u64, num_points: n as u16, iq }
            })
            .collect()
    }

    /// A breath pause inside the window: the chest breathes at 15 /min, and
    /// for 12 s (three breaths) its breaths fall to 5 % of their depth. The
    /// window that holds them is withheld with flag Pause, reported as no
    /// rate (`reportable` false) and counted in the stats; the windows before
    /// are reported as they were without the pause. Without the contrast test
    /// the same window passes the gate.
    #[test]
    fn a_window_whose_breathing_collapses_is_withheld_with_flag_pause() {
        let radar = vigil_core::radar::ceiling_radar_config();
        let k = radar.num_points as usize / 2;
        let breath = |t: f64| 0.0025 * (1.0 - (2.0 * core::f64::consts::PI * 0.25 * t).cos());
        let run = |cfg: BreathingConfig, shallow: Option<(f64, f64)>| {
            let disp = |t: f64| breath(t) * if shallow.is_some_and(|(a, b)| t >= a && t < b) { 0.05 } else { 1.0 };
            let mut p = BreathingProcessor::new(radar.clone(), cfg);
            let est: Vec<(f64, BreathingEstimate)> = chest_frames(&radar, k, 70.0, disp).iter().filter_map(|f| p.push(f).map(|e| (f.t.0 as f64 * 1e-9, e))).collect();
            (est, p.stats())
        };
        let (steady, _) = run(BreathingConfig::default(), None);
        assert!(steady.len() >= 4 && steady.iter().all(|(_, e)| e.reportable() && (e.rate_bpm - 15.0).abs() < 1.0), "{steady:?}");
        // The third estimate's window holds the shallow breaths, from a breath's
        // end (every 4 s) at or before its second-to-last quarter starts.
        let t_e = steady[2].0;
        let a = 4.0 * ((t_e - 10.0) / 4.0).floor();
        let (paused, stats) = run(BreathingConfig::default(), Some((a, a + 12.0)));
        assert_eq!(paused.len(), steady.len());
        for ((t, e), (ts, s)) in paused.iter().zip(&steady) {
            assert_eq!(t, ts);
            if *t <= a {
                assert_eq!(e, s, "before the pause, at {t} s");
            }
        }
        let (_, e) = paused[2];
        assert_eq!(e.flag, BreathingFlag::Pause, "{e:?}");
        assert!(!e.reportable());
        assert!(stats.flagged_pause >= 1, "{stats:?}");
        let (untested, _) = run(BreathingConfig { min_amplitude_contrast: None, ..BreathingConfig::default() }, Some((a, a + 12.0)));
        assert_ne!(untested[2].1.flag, BreathingFlag::Pause, "{:?}", untested[2].1);
    }

    /// Every length the pipeline counts in frames follows the radar's frame
    /// rate from its RadarConfig: the same seconds and hertz at the breathing
    /// defaults' 20 Hz (the ceiling and the head radar) and at 80 Hz (the
    /// head radar's validated alternative, 8 sweeps at 800 Hz), four times the
    /// frames at 80 Hz. At 20 Hz they are the counts the pipeline used before
    /// they were derived (3 frames of large motion, a 4096-point FFT, the
    /// variance measures over single frames).
    #[test]
    fn frame_counts_follow_the_radar_frame_rate() {
        let ceiling = vigil_core::radar::ceiling_radar_config();
        let p = BreathingProcessor::new(ceiling.clone(), BreathingConfig::default());
        assert_eq!(
            p.frame_counts(),
            FrameCounts { series: 400, determination: 100, filter_settle: 100, presence: 200, large_motion: 3, block: 1, nfft: 4096 }
        );
        assert_eq!(BreathingProcessor::new(head_radar_config(), BreathingConfig::head_radar()).frame_counts(), p.frame_counts());
        let head = RadarConfig { sweeps_per_frame: 8, sweep_rate_hz: 800.0, frame_rate_hz: 80.0, ..head_radar_config() };
        let h = BreathingProcessor::new(head.clone(), BreathingConfig::head_radar());
        let c20 = p.frame_counts();
        assert_eq!(
            h.frame_counts(),
            FrameCounts {
                series: 4 * c20.series,
                determination: 4 * c20.determination,
                filter_settle: 4 * c20.filter_settle,
                presence: 4 * c20.presence,
                large_motion: 4 * c20.large_motion,
                block: 4 * c20.block,
                nfft: 4 * c20.nfft,
            }
        );
        assert_eq!(h.frame_counts(), BreathingConfig::head_radar().frame_counts(head.frame_rate_hz));
        // The PSD's bin is the same width at both rates.
        let est = RateEstimator::new(1, head.frame_rate_hz, &BreathingConfig::head_radar());
        assert_eq!(est.fs / est.nfft as f64, ceiling.frame_rate_hz / c20.nfft as f64);
    }

    /// The head radar's pipeline is the defaults but for its report gate (the
    /// one its own validation chose) and its rate stage, set explicitly: it
    /// counts zero crossings and has no amplitude-contrast test, whatever the
    /// ceiling's defaults are.
    #[test]
    fn the_head_radar_counts_zero_crossings_with_its_own_gate_and_no_pause_test() {
        let head = BreathingConfig::head_radar();
        assert_eq!((head.min_motion_snr_db, head.min_quality, head.max_fast_share), (HEAD_GATE_MIN_MOTION_SNR_DB, HEAD_GATE_MIN_QUALITY, HEAD_GATE_MAX_FAST_SHARE));
        assert_eq!((head.rate_method, head.min_amplitude_contrast), (RateMethod::Count, None));
        let d = BreathingConfig::default();
        let as_default = BreathingConfig {
            min_motion_snr_db: d.min_motion_snr_db,
            min_quality: d.min_quality,
            max_fast_share: d.max_fast_share,
            rate_method: d.rate_method,
            min_amplitude_contrast: d.min_amplitude_contrast,
            ..head.clone()
        };
        assert_eq!(format!("{as_default:?}"), format!("{d:?}"));
        // Its rate stage is Count's: the same estimates as a Count stage, bit for bit.
        let fs = 20.0;
        let count = BreathingConfig { rate_method: RateMethod::Count, ..BreathingConfig::default() };
        let (mut h, mut c) = (RateEstimator::new(1, fs, &head), RateEstimator::new(1, fs, &count));
        let mut n = 0;
        for k in 0..(120.0 * fs) as usize {
            let t = k as f64 / fs;
            let x = 0.002 * (2.0 * core::f64::consts::PI * 0.27 * t).sin() + 0.0004 * (2.0 * core::f64::consts::PI * 0.6 * t).sin();
            let (a, b) = (h.push(&[x]), c.push(&[x]));
            assert_eq!(a, b, "at {t} s");
            n += usize::from(a.is_some());
        }
        assert!(n >= 8, "{n} estimates");
    }

    fn sine(fs: f64, secs: f64, hz: f64, amp: f64) -> Vec<f64> {
        (0..(secs * fs) as usize).map(|k| amp * (2.0 * core::f64::consts::PI * hz * k as f64 / fs).sin()).collect()
    }

    /// The extrema count reads a steady 15 /min, counts breaths that ride on
    /// a slow sway and never cross zero (where zero crossings see few), and
    /// counts no breath in stillness.
    #[test]
    fn the_extrema_count_follows_breaths_whether_or_not_they_cross_zero() {
        let fs = 20.0;
        let (rate, n) = count_extrema(&sine(fs, 20.0, 0.25, 1.0), fs, 6.0, 60.0);
        assert!(rate.is_some_and(|r| (r - 15.0).abs() < 0.3) && n == 5, "{rate:?} {n}");
        // 15 /min breaths of 0.3 on a 0.6 sway at 3 /min: the window crosses zero upwards at most twice.
        let sway: Vec<f64> = sine(fs, 20.0, 0.25, 0.3).iter().zip(sine(fs, 20.0, 0.05, 0.6)).map(|(b, s)| b + s).collect();
        let up = sway.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!(up <= 2, "{up} upward zero crossings");
        let (rate, n) = count_extrema(&sway, fs, 6.0, 60.0);
        assert!(rate.is_some_and(|r| (r - 15.0).abs() < 1.0), "{rate:?} ({n} breaths)");
        assert_eq!(count_extrema(&vec![0.0; 400], fs, 6.0, 60.0), (None, 0));
        // 8 s of breaths, then 12 s still: two breaths, too few for a rate.
        let pause: Vec<f64> = sine(fs, 20.0, 0.25, 1.0).into_iter().enumerate().map(|(k, x)| if k < 160 { x } else { 0.0 }).collect();
        assert_eq!(count_extrema(&pause, fs, 6.0, 60.0), (None, 2));
    }

    /// A breath is a maximum–minimum–maximum cycle, and the count needs 3
    /// whole cycles: 9 /min over 20 s has 3 maxima (2 cycles) and falls back
    /// to the PSD peak; 12 /min has 4 maxima (3 cycles) and counts.
    #[test]
    fn the_extrema_count_needs_three_whole_cycles() {
        let fs = 20.0;
        assert_eq!(COUNT_ADV_MIN_CYCLES, 3);
        assert_eq!(count_extrema(&sine(fs, 20.0, 0.15, 1.0), fs, 6.0, 60.0), (None, 3), "3 maxima: falls back");
        let (rate, n) = count_extrema(&sine(fs, 20.0, 0.2, 1.0), fs, 6.0, 60.0);
        assert!(n == 4 && rate.is_some_and(|r| (r - 12.0).abs() < 0.3), "4 maxima: {rate:?} {n}");
        // In the rate stage the fallback is the window's PSD peak.
        let cfg = BreathingConfig::default();
        let mut est = RateEstimator::new(1, fs, &cfg);
        let mut fell_back = 0;
        for x in sine(fs, 60.0, 0.15, 0.002) {
            if est.push(&[x]).is_some() {
                let s = est.counted_series().unwrap();
                assert!(count_extrema(s, fs, 6.0, 60.0).1 <= 3);
                assert_eq!(est.counted_adv_rate_bpm(), est.spectral_rate_bpm());
                fell_back += 1;
            }
        }
        assert!(fell_back >= 3, "{fell_back}");
    }

    /// A small wiggle inside a breath is not a breath: its excursion is
    /// below the window's threshold, and its pair goes.
    #[test]
    fn the_extrema_count_drops_excursions_below_its_threshold() {
        let fs = 20.0;
        let ripple: Vec<f64> = sine(fs, 20.0, 0.25, 1.0).iter().zip(sine(fs, 20.0, 2.0, 0.06)).map(|(b, r)| b + r).collect();
        let (rate, n) = count_extrema(&ripple, fs, 6.0, 60.0);
        assert!(rate.is_some_and(|r| (r - 15.0).abs() < 0.5) && n == 5, "{rate:?} {n}");
    }

    #[test]
    fn the_window_measures_see_a_collapse_and_a_period() {
        let fs = 20.0;
        let steady = sine(fs, 20.0, 0.25, 1.0);
        let q = quarter_rms(&steady);
        assert!(q.iter().all(|x| (x - core::f64::consts::FRAC_1_SQRT_2).abs() < 0.1), "{q:?}");
        assert!(amplitude_contrast(&q) > 0.85);
        // The last quarter at 5 % of the others: the contrast collapses.
        let collapse: Vec<f64> = steady.iter().enumerate().map(|(k, x)| if k < 300 { *x } else { 0.05 * x }).collect();
        assert!(amplitude_contrast(&quarter_rms(&collapse)) < 0.1);
        assert_eq!(amplitude_contrast(&quarter_rms(&[0.0; 400])), 0.0);
        assert_eq!(quarter_rms(&[1.0, 1.0]), [0.0, 1.0, 0.0, 1.0], "a window shorter than four has empty quarters");
        // A 4 s period: the autocorrelation peaks near lag 4 s (biased: about (n - lag) / n).
        let p = autocorrelation_peak(&steady, fs, ACF_LAGS_S);
        assert!(p > 0.7 && p <= 1.0, "{p}");
        // Pseudo-noise has no period.
        let mut state = 99u64;
        let noise: Vec<f64> = (0..400)
            .map(|_| {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                (state >> 11) as f64 / (1u64 << 53) as f64 - 0.5
            })
            .collect();
        assert!(autocorrelation_peak(&noise, fs, ACF_LAGS_S) < 0.3);
        assert_eq!(autocorrelation_peak(&[0.0; 400], fs, ACF_LAGS_S), 0.0);
    }

    /// The breath-pause accessors are read-only: an estimator asked for them
    /// after every sample gives the same estimates, bit for bit, as one that
    /// is not; the spectral rate is the PSD-peak method's, and the counted
    /// series is the channel with the most breathing power.
    #[test]
    fn the_breath_pause_accessors_change_nothing_the_product_reports() {
        let fs = 20.0;
        let cfg = BreathingConfig::default();
        let (mut asked, mut plain) = (RateEstimator::new(2, fs, &cfg), RateEstimator::new(2, fs, &cfg));
        let mut psd = RateEstimator::new(2, fs, &BreathingConfig { rate_method: RateMethod::PsdPeak, ..cfg.clone() });
        let x = |k: usize| {
            let t = k as f64 / fs;
            [0.002 * (2.0 * core::f64::consts::PI * 0.27 * t).sin(), 0.0005 * (2.0 * core::f64::consts::PI * 0.27 * t).cos()]
        };
        let mut n = 0;
        for k in 0..(120.0 * fs) as usize {
            let (a, b, c) = (asked.push(&x(k)), plain.push(&x(k)), psd.push(&x(k)));
            assert_eq!(a, b, "sample {k}");
            if let (Some(a), Some(c)) = (&a, &c) {
                assert_eq!(asked.spectral_rate_bpm(), Some(c.rate_bpm), "sample {k}");
                assert!((a.rate_bpm - 16.2).abs() < 0.3 && asked.counted_adv_rate_bpm().is_some_and(|r| (r - 16.2).abs() < 0.3), "{a:?}");
                n += 1;
            }
            let _ = (asked.spectral_rate_bpm(), asked.counted_adv_rate_bpm(), asked.counted_series());
        }
        assert!(n >= 8, "{n} estimates");
        assert_eq!(asked.counted_series(), asked.series(0), "the stronger channel");
        assert_eq!(asked.sample_rate_hz(), fs);
    }

    /// The sweep-difference noise estimate recovers a known noise power.
    #[test]
    fn sweep_noise_power_recovers_white_noise() {
        // Deterministic pseudo-noise: a linear congruential sequence mapped to
        // ±1 on I and Q (unit power, independent sweep to sweep), plus a
        // static echo that must cancel in the differences.
        let (n, s) = (39usize, 16usize);
        let mut state = 12345u64;
        let mut next = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            if state >> 63 == 0 { std::f32::consts::FRAC_1_SQRT_2 } else { -std::f32::consts::FRAC_1_SQRT_2 }
        };
        let mut iq = Vec::new();
        for _sw in 0..s {
            for k in 0..n {
                let echo = if k == 10 { 30.0 } else { 0.0 };
                iq.push(Iq::new(echo + next(), next()));
            }
        }
        let f = RadarFrame { t: Nanos(0), seq: 0, num_points: n as u16, iq };
        let p = sweep_noise_power(&f);
        assert!((p - 1.0).abs() < 0.25, "{p}");
    }
}
