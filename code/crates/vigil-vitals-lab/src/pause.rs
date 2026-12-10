//! The breath-pause selection, mechanical, as
//! docs/results/breathing_pause_preregistration.md fixes it (ledger N-56).
//!
//! - Every estimate's record keeps the product's members unchanged and gains
//!   the candidates' measures of its window ([`PauseMeasures`], read through
//!   the product's own functions in vigil-radar breathing.rs, after the frozen
//!   gate, which is not re-chosen).
//! - The candidates (section 3): a rate method (Count, the product's, or
//!   CountAdv, extrema-based counting) and two window-internal withholding
//!   tests, the amplitude contrast (c) and the autocorrelation peak (a): 2 x
//!   4 x 3 = 24, K0 the product as it is.
//! - The objective (section 5): constraints (a) to (e) on the validation
//!   records, the choice, and none when none meets all five ([`choose`]).
//! - The test split, scored once with the chosen candidate and K0, after the
//!   choice is written (section 6, [`test_report`]).
//! - The integrity check of section 4 step 2 ([`integrity`]): records with
//!   their pause member removed are byte-identical to B57 stage 2's.
//! - The seeds of the run (section 4 step 3), disjoint from every other seed
//!   range (the test at the end).

use crate::bland_altman::{agreement, Agreement};
use crate::gate::{validated_loa_bpm, MAE_TARGET_BPM, MIN_REPORTED};
use crate::night::{event_name, night_loop, EstimateRecord, NightStats};
use crate::provenance::sha256_hex;
use crate::scene::{Antenna, NightSetup};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use vigil_radar::acceptance::{self, breathing_power, RadarSource, OUTSIDE_LOA_SHARE, POWER_AT_LOA_MULTIPLE, WEAK_POWER};
use vigil_radar::breathing::{amplitude_contrast, autocorrelation_peak, count_extrema, quarter_rms, BreathingConfig, BreathingProcessor, RateMethod, ACF_LAGS_S};
use vigil_sim::respiration::Respiration;

/// The pre-registration this module implements.
pub const PREREGISTRATION: &str = "docs/results/breathing_pause_preregistration.md";

/// L of constraint (b) and of the test bar: VALIDATED_LOA_BPM in force when
/// the pre-registration was frozen (4.1, section 5 (b)). A number here, not
/// that constant, so a later re-derivation does not move this selection's bar.
pub const SELECTION_LOA_BPM: f32 = 4.1;
/// (c): the event-free MAE may exceed K0's by at most this, /min.
pub const EVENT_FREE_MAE_MARGIN_BPM: f64 = 0.05;
/// (c): the larger limit-of-agreement magnitude may exceed K0's by at most this, /min.
pub const LOA_MARGIN_BPM: f64 = 0.1;
/// (d): the share of event-free windows reported may fall below K0's by at most this:
/// 2.5 percentage points since the pre-registration's Amendment 1 (2026-11-23, post-hoc
/// [D], after the first run chose no candidate); 2.0 before it.
pub const EVENT_FREE_SHARE_MARGIN: f64 = 0.025;
/// (d) and (e): the share of asleep windows reported may fall below K0's by at most this.
pub const ASLEEP_SHARE_MARGIN: f64 = 0.15;
/// The amplitude-contrast tests (c): off, or withhold below 0.1, 0.3 or 0.5.
pub const CONTRASTS: [Option<f64>; 4] = [None, Some(0.1), Some(0.3), Some(0.5)];
/// The periodicity tests (a): off, or withhold an autocorrelation peak below 0.3 or 0.5.
pub const ACF_PEAKS: [Option<f64>; 3] = [None, Some(0.3), Some(0.5)];
/// The exploratory baseline's span, s (recorded, not selected on).
pub const BASELINE_S: f64 = 120.0;
/// Section 6 scores the windows of truth events at least this long, s.
pub const EVENT_MIN_S: f64 = 10.0;

/// The run's seeds (section 4 step 3): 16 validation nights from 1200 and 16
/// test nights from 9200, 7 h asleep.
pub const PAUSE_VAL_SEED_BASE: u64 = 1200;
pub const PAUSE_TEST_SEED_BASE: u64 = 9200;
pub const PAUSE_NIGHTS: u64 = 16;
pub const PAUSE_ASLEEP_H: f64 = 7.0;

/// B57 stage 2's record files (run-983ccdfe, at 983ccdfe), by their sha256:
/// the earlier side of the integrity check (section 4 step 2).
pub const B57_RECORDS_SHA256: [(&str, &str); 2] = [
    ("records_val.jsonl", "6e7dd76523d8b5042630ab0c99dcb75b9b316c782c1d982ba6c51548f50f027b"),
    ("records_test.jsonl", "f632bc904b11c0cda7d18837cea67352f25700b95868d1b7fffa95933511796e"),
];

/// A truth event overlapping an estimate's window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventSpan {
    pub kind: String,
    pub t0: f64,
    pub t1: f64,
    /// Seconds of the event inside the window.
    pub overlap_s: f64,
}

/// The candidates' measures of one estimate's window, from the counted
/// channel's band-passed displacement (vigil-radar `RateEstimator::counted_series`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PauseMeasures {
    /// CountAdv's rate (`RateEstimator::counted_adv_rate_bpm`), /min.
    pub count_adv_rate_bpm: Option<f64>,
    /// The maxima `count_extrema` kept.
    pub count_adv_breaths: usize,
    /// The window's PSD peak, /min.
    pub spectral_rate_bpm: Option<f64>,
    /// `quarter_rms`, m.
    pub quarter_rms_m: [f64; 4],
    /// `amplitude_contrast` of the quarters.
    pub amplitude_contrast: f64,
    /// `autocorrelation_peak` at `ACF_LAGS_S`.
    pub acf_peak: f64,
    /// Exploratory, recorded and not selected on (section 3): the window's
    /// RMS over the median window RMS of the reportable estimates in the
    /// preceding `BASELINE_S` since the last restart; None without that span.
    pub baseline_ratio: Option<f64>,
    /// The truth events overlapping the window.
    pub events: Vec<EventSpan>,
}

/// An estimate's record with its pause measures, written as the record's
/// JSON with one member, `pause`, appended.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PauseRecord {
    #[serde(flatten)]
    pub base: EstimateRecord,
    pub pause: PauseMeasures,
}

/// The exploratory baseline's history (one night).
#[derive(Default)]
struct Baseline {
    /// When the history began: the night's start, or the estimate that first saw a restart.
    since: f64,
    restarts: u64,
    rms: Vec<(f64, f64)>,
}

impl Baseline {
    fn ratio(&mut self, proc: &BreathingProcessor, t: f64, rms: f64, reportable: bool) -> Option<f64> {
        let st = proc.stats();
        let restarts = st.large_motion_restarts as u64 + st.presence_lost as u64 + st.no_presence as u64;
        if restarts != self.restarts {
            self.restarts = restarts;
            self.rms.clear();
            self.since = t;
        }
        self.rms.retain(|&(ti, _)| ti > t - BASELINE_S);
        let ratio = if t - self.since >= BASELINE_S && !self.rms.is_empty() {
            let mut prior: Vec<f64> = self.rms.iter().map(|x| x.1).collect();
            prior.sort_by(|a, b| a.total_cmp(b));
            let median = prior[prior.len() / 2];
            (median > 0.0).then(|| rms / median)
        } else {
            None
        };
        if reportable {
            self.rms.push((t, rms));
        }
        ratio
    }
}

fn measure(rec: &EstimateRecord, proc: &BreathingProcessor, resp: &Respiration, cfg: &BreathingConfig, baseline: &mut Baseline) -> PauseMeasures {
    let stage = proc.rate_stage().expect("an estimate is made while estimating");
    let s = stage.counted_series().unwrap_or(&[]);
    let fs = stage.sample_rate_hz();
    let q = quarter_rms(s);
    let rms = (s.iter().map(|x| x * x).sum::<f64>() / s.len().max(1) as f64).sqrt();
    let (t0, t) = (rec.t - cfg.time_series_length_s, rec.t);
    PauseMeasures {
        count_adv_rate_bpm: stage.counted_adv_rate_bpm(),
        count_adv_breaths: count_extrema(s, fs, cfg.lowest_rate_bpm, cfg.highest_rate_bpm).1,
        spectral_rate_bpm: stage.spectral_rate_bpm(),
        quarter_rms_m: q,
        amplitude_contrast: amplitude_contrast(&q),
        acf_peak: autocorrelation_peak(s, fs, ACF_LAGS_S),
        baseline_ratio: baseline.ratio(proc, t, rms, rec.flag == "ok"),
        events: resp
            .events_in(t0, t)
            .map(|e| EventSpan { kind: event_name(e.kind).into(), t0: e.t0, t1: e.t1, overlap_s: (e.t1.min(t) - e.t0.max(t0)).max(0.0) })
            .collect(),
    }
}

/// One night with every estimate's pause measures (night.rs `night_loop`):
/// its records are `run_night`'s with the measures appended.
pub fn run_night_pause(setup: &NightSetup, antenna: Antenna, cfg: &BreathingConfig) -> (Vec<PauseRecord>, NightStats) {
    let mut baseline = Baseline::default();
    let mut measures = Vec::new();
    let (base, stats) = night_loop(setup, antenna, cfg, |rec, proc, resp| measures.push(measure(rec, proc, resp, cfg, &mut baseline)));
    (base.into_iter().zip(measures).map(|(base, pause)| PauseRecord { base, pause }).collect(), stats)
}

/// K0's pipeline, the one every record of the selection is made with: the
/// ceiling's configuration as the selection ran it, counting zero crossings
/// with no amplitude-contrast test. The frozen ceiling defaults differ from
/// it in those two only (vigil-radar CEILING_RATE_METHOD and
/// CEILING_MIN_AMPLITUDE_CONTRAST), so the run makes the same records after
/// the freeze as before it.
pub fn k0_config() -> BreathingConfig {
    BreathingConfig { rate_method: RateMethod::Count, min_amplitude_contrast: None, ..BreathingConfig::default() }
}

/// The rate method of a candidate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RateChoice {
    /// The product's (RateMethod::Count): the record's rate.
    Count,
    /// Extrema-based counting (`counted_adv_rate_bpm`).
    CountAdv,
}

/// One candidate of section 3.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PauseCandidate {
    pub rate: RateChoice,
    /// c: withhold an estimate whose amplitude contrast is below this.
    pub min_contrast: Option<f64>,
    /// a: withhold an estimate whose autocorrelation peak is below this.
    pub min_acf_peak: Option<f64>,
}

impl PauseCandidate {
    /// K0: the product as it is.
    pub const K0: PauseCandidate = PauseCandidate { rate: RateChoice::Count, min_contrast: None, min_acf_peak: None };

    /// Its tests withhold the window (a measure that is not a number fails its test).
    pub fn withholds(&self, m: &PauseMeasures) -> bool {
        self.min_contrast.is_some_and(|c| !(m.amplitude_contrast >= c)) || self.min_acf_peak.is_some_and(|a| !(m.acf_peak >= a))
    }

    /// The rate it reports for a record: none when the frozen gate refused
    /// it (the product's flag), when its tests withhold it, or when its rate
    /// method has none.
    pub fn reported_rate(&self, r: &PauseRecord) -> Option<f64> {
        if r.base.flag != "ok" || self.withholds(&r.pause) {
            return None;
        }
        match self.rate {
            RateChoice::Count => Some(r.base.rate_bpm),
            RateChoice::CountAdv => r.pause.count_adv_rate_bpm,
        }
    }
}

/// The 24 candidates in grid order: Count then CountAdv; c off, 0.1, 0.3,
/// 0.5; a off, 0.3, 0.5. K0 is the first.
pub fn grid() -> Vec<PauseCandidate> {
    let mut v = Vec::new();
    for rate in [RateChoice::Count, RateChoice::CountAdv] {
        for min_contrast in CONTRASTS {
            for min_acf_peak in ACF_PEAKS {
                v.push(PauseCandidate { rate, min_contrast, min_acf_peak });
            }
        }
    }
    v
}

/// The window was taken asleep (the day's population).
pub fn asleep(r: &EstimateRecord) -> bool {
    r.stage.is_some()
}

/// No truth event and no position shift in the window.
pub fn event_free(r: &EstimateRecord) -> bool {
    r.events.is_empty() && !r.shift_in_window
}

/// The window's truth class, the first that applies: still (a central or
/// post-sigh pause), effort (an obstructive apnoea), hypo (a hypopnoea),
/// motion (a movement, cough, speech or position shift), sigh, none.
pub fn truth_class(r: &EstimateRecord) -> &'static str {
    let has = |k: &str| r.events.iter().any(|e| e == k);
    if has("centralApnoea") || has("postSighPause") {
        "still"
    } else if has("obstructiveApnoea") {
        "effort"
    } else if has("centralHypopnoea") || has("obstructiveHypopnoea") {
        "hypo"
    } else if r.shift_in_window || has("movement") || has("cough") || has("speech") {
        "motion"
    } else if has("sigh") {
        "sigh"
    } else {
        "none"
    }
}

/// The day check's threshold: BREATHING_ALPHA split over the day's radar sources.
pub fn threshold() -> f64 {
    acceptance::threshold(RadarSource::ALL.len())
}

/// (b)'s test on some reported estimates, with its power at their n.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitTested {
    pub n: usize,
    /// More than SELECTION_LOA_BPM from truth, counted in f32 as the day check counts.
    pub outside: usize,
    pub p_value: f64,
    /// breathing_power(n, threshold, POWER_AT_LOA_MULTIPLE): the day check's power line.
    pub power: f64,
}

fn limit_tested(pairs: &[(f64, f64)]) -> LimitTested {
    let (n, outside) = acceptance::count_outside(pairs.iter().map(|&(rate, truth)| (rate as f32, truth as f32)), SELECTION_LOA_BPM);
    LimitTested { n, outside, p_value: acceptance::p_value(n, outside), power: breathing_power(n, threshold(), POWER_AT_LOA_MULTIPLE) }
}

/// One truth class's windows: produced, passed by the frozen gate, and of
/// those, withheld by the candidate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassCount {
    pub produced: usize,
    pub gate_ok: usize,
    pub withheld: usize,
}

/// A candidate on a split's records.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PauseScore {
    pub candidate: PauseCandidate,
    pub produced: usize,
    pub reported: usize,
    /// The reported estimates against truth (bias, SD, limits, MAE, p95).
    pub agreement: Agreement,
    /// (b) on every reported estimate.
    pub all: LimitTested,
    /// The asleep windows produced, and (b) on the asleep reported ones.
    pub asleep_produced: usize,
    pub asleep: LimitTested,
    pub event_free_produced: usize,
    pub event_free_reported: usize,
    pub event_free_mae: f64,
    pub by_class: BTreeMap<String, ClassCount>,
}

fn share(k: usize, n: usize) -> f64 {
    if n == 0 {
        0.0
    } else {
        k as f64 / n as f64
    }
}

impl PauseScore {
    pub fn share_reported(&self) -> f64 {
        share(self.reported, self.produced)
    }
    pub fn asleep_share(&self) -> f64 {
        share(self.asleep.n, self.asleep_produced)
    }
    pub fn event_free_share(&self) -> f64 {
        share(self.event_free_reported, self.event_free_produced)
    }
    /// The larger magnitude of the 95 % limits of agreement.
    pub fn loa_magnitude(&self) -> f64 {
        self.agreement.loa_low.abs().max(self.agreement.loa_high.abs())
    }
}

/// A candidate's score on records.
pub fn score(records: &[PauseRecord], candidate: PauseCandidate) -> PauseScore {
    let (mut all, mut asleep_pairs, mut free) = (Vec::new(), Vec::new(), Vec::new());
    let (mut asleep_produced, mut event_free_produced) = (0, 0);
    let mut by_class: BTreeMap<String, ClassCount> = BTreeMap::new();
    for r in records {
        let rate = candidate.reported_rate(r);
        let class = by_class.entry(truth_class(&r.base).into()).or_default();
        class.produced += 1;
        if r.base.flag == "ok" {
            class.gate_ok += 1;
            class.withheld += usize::from(rate.is_none());
        }
        let (is_asleep, is_free) = (asleep(&r.base), event_free(&r.base));
        asleep_produced += usize::from(is_asleep);
        event_free_produced += usize::from(is_free);
        if let Some(v) = rate {
            let pair = (v, r.base.truth_bpm);
            all.push(pair);
            if is_asleep {
                asleep_pairs.push(pair);
            }
            if is_free {
                free.push(pair);
            }
        }
    }
    PauseScore {
        candidate,
        produced: records.len(),
        reported: all.len(),
        agreement: agreement(&all),
        all: limit_tested(&all),
        asleep_produced,
        asleep: limit_tested(&asleep_pairs),
        event_free_produced,
        event_free_reported: free.len(),
        event_free_mae: agreement(&free).mae,
        by_class,
    }
}

/// A candidate against section 5's constraints, K0 on the same records.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    #[serde(flatten)]
    pub score: PauseScore,
    pub a: bool,
    pub b: bool,
    pub c: bool,
    pub d: bool,
    pub e: bool,
    /// (e)'s bound on the asleep reported n: ⌈(s₀ − 0.15) × N⌉.
    pub asleep_n_bound: usize,
}

impl Verdict {
    pub fn meets_all(&self) -> bool {
        self.a && self.b && self.c && self.d && self.e
    }
}

/// Section 5's constraints on `score`, with `k0` K0's score on the same records.
pub fn verdict(score: PauseScore, k0: &PauseScore) -> Verdict {
    let t = threshold();
    let a = score.agreement.mae <= MAE_TARGET_BPM;
    let b = score.asleep.p_value >= t && score.all.p_value >= t;
    let c = score.event_free_mae <= k0.event_free_mae + EVENT_FREE_MAE_MARGIN_BPM && score.loa_magnitude() <= k0.loa_magnitude() + LOA_MARGIN_BPM;
    let d = score.event_free_share() >= k0.event_free_share() - EVENT_FREE_SHARE_MARGIN && score.asleep_share() >= k0.asleep_share() - ASLEEP_SHARE_MARGIN;
    let asleep_n_bound = ((k0.asleep_share() - ASLEEP_SHARE_MARGIN) * score.asleep_produced as f64).ceil().max(0.0) as usize;
    let e = score.asleep.n >= asleep_n_bound && score.asleep.power >= WEAK_POWER;
    Verdict { score, a, b, c, d, e, asleep_n_bound }
}

/// Section 5's objective in words, every number its own constant.
pub fn objective_text() -> String {
    format!(
        "among the candidates with at least {} reported validation estimates, the one that reports the most and meets all five: (a) MAE <= {:.1} breath/min (docs/PLAN.md G4); (b) the day check's test at the in-force limit: k of n more than {:.1} breath/min from truth, P(Binomial(n, {}) >= k) >= {}, on the asleep estimates and on all; (c) no regression against K0 (the product as it is): event-free MAE <= K0's + {} breath/min, and the larger 95 % limit-of-agreement magnitude <= K0's + {} breath/min; (d) event-free windows reported >= K0's share - {:.1} percentage points, and asleep windows reported >= K0's share - {:.0} percentage points; (e) the asleep reported n >= ceil((s0 - {}) x N) and the power of (b)'s test at that n >= {:.2} against errors at {} x the limit; ties: lower 95th percentile error, then the first in grid order; if none meets all five, none is chosen ({PREREGISTRATION})",
        MIN_REPORTED,
        MAE_TARGET_BPM,
        SELECTION_LOA_BPM,
        OUTSIDE_LOA_SHARE,
        threshold(),
        EVENT_FREE_MAE_MARGIN_BPM,
        LOA_MARGIN_BPM,
        100.0 * EVENT_FREE_SHARE_MARGIN,
        100.0 * ASLEEP_SHARE_MARGIN,
        ASLEEP_SHARE_MARGIN,
        WEAK_POWER,
        POWER_AT_LOA_MULTIPLE
    )
}

/// The validation split's records, the only input [`choose`] takes: every
/// record's night seed lies in the validation seeds, which do not meet the
/// test seeds. A test record cannot be one.
#[derive(Clone, Debug)]
pub struct ValidationSplit {
    records: Vec<PauseRecord>,
}

impl ValidationSplit {
    pub fn new(records: Vec<PauseRecord>, validation_seeds: std::ops::Range<u64>, test_seeds: std::ops::Range<u64>) -> Result<Self, String> {
        if validation_seeds.start < test_seeds.end && test_seeds.start < validation_seeds.end {
            return Err(format!("the validation seeds {validation_seeds:?} meet the test seeds {test_seeds:?}"));
        }
        if let Some(r) = records.iter().find(|r| !validation_seeds.contains(&r.base.night_seed)) {
            return Err(format!("a record of night {} is not a validation night ({validation_seeds:?})", r.base.night_seed));
        }
        Ok(ValidationSplit { records })
    }

    pub fn records(&self) -> &[PauseRecord] {
        &self.records
    }
}

/// What the objective chose on validation.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PauseChoice {
    pub objective: String,
    pub k0: PauseScore,
    /// Every candidate with at least MIN_REPORTED reported, in grid order.
    pub candidates: Vec<Verdict>,
    /// The most reported among those meeting all five; None if none does.
    pub chosen: Option<PauseCandidate>,
}

/// Choose on the validation records (section 5). Ties on the count go to the
/// lower 95th percentile error, and remaining ties to the first in grid order
/// (the pre-registration names no further tie; this one is fixed here, before
/// the run).
pub fn choose(val: &ValidationSplit) -> PauseChoice {
    let val = val.records();
    let k0 = score(val, PauseCandidate::K0);
    let candidates: Vec<Verdict> = grid().into_iter().map(|c| score(val, c)).filter(|s| s.reported >= MIN_REPORTED).map(|s| verdict(s, &k0)).collect();
    let chosen = candidates
        .iter()
        .filter(|v| v.meets_all())
        .min_by(|x, y| y.score.reported.cmp(&x.score.reported).then(x.score.agreement.p95_abs.total_cmp(&y.score.agreement.p95_abs)))
        .map(|v| v.score.candidate);
    PauseChoice { objective: objective_text(), k0, candidates, chosen }
}

/// The windows of one kind of truth event (at least EVENT_MIN_S long) that a
/// candidate withholds, over the events.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventWithholding {
    pub kind: String,
    pub events: usize,
    /// The mean over events of the share of its gate-passed windows withheld.
    pub mean_share_withheld: f64,
    /// Events with at least one window withheld.
    pub with_a_window_withheld: usize,
}

/// One candidate on the test split (section 6).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestSide {
    #[serde(flatten)]
    pub score: PauseScore,
    /// Reported estimates x the estimate period over the time in bed.
    pub time_coverage: f64,
    pub events: Vec<EventWithholding>,
    /// Gate-passed event-free asleep windows the candidate withholds, per hour of event-free sleep.
    pub withheld_per_event_free_sleep_h: f64,
}

pub fn test_side(test: &[PauseRecord], candidate: PauseCandidate, in_bed_s: f64, period_s: f64) -> TestSide {
    let score = score(test, candidate);
    let mut per_event: BTreeMap<(String, u64, u64, u64), (usize, usize)> = BTreeMap::new();
    for r in test.iter().filter(|r| r.base.flag == "ok") {
        let withheld = candidate.reported_rate(r).is_none();
        for e in r.pause.events.iter().filter(|e| e.t1 - e.t0 >= EVENT_MIN_S) {
            let x = per_event.entry((e.kind.clone(), r.base.night_seed, e.t0.to_bits(), e.t1.to_bits())).or_default();
            x.0 += 1;
            x.1 += usize::from(withheld);
        }
    }
    let mut by_kind: BTreeMap<String, (usize, f64, usize)> = BTreeMap::new();
    for ((kind, ..), (windows, withheld)) in per_event {
        let k = by_kind.entry(kind).or_default();
        k.0 += 1;
        k.1 += share(withheld, windows);
        k.2 += usize::from(withheld > 0);
    }
    let events = by_kind
        .into_iter()
        .map(|(kind, (n, sum, any))| EventWithholding { kind, events: n, mean_share_withheld: sum / n as f64, with_a_window_withheld: any })
        .collect();
    let free_sleep: Vec<&PauseRecord> = test.iter().filter(|r| asleep(&r.base) && event_free(&r.base)).collect();
    let withheld = free_sleep.iter().filter(|r| r.base.flag == "ok" && candidate.reported_rate(r).is_none()).count();
    let hours = free_sleep.len() as f64 * period_s / 3600.0;
    TestSide {
        time_coverage: if in_bed_s > 0.0 { score.reported as f64 * period_s / in_bed_s } else { 0.0 },
        withheld_per_event_free_sleep_h: if hours > 0.0 { withheld as f64 / hours } else { 0.0 },
        events,
        score,
    }
}

/// The test split, scored once (section 6).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PauseTestReport {
    pub k0: TestSide,
    /// The chosen candidate; None when none was chosen.
    pub chosen: Option<TestSide>,
    /// The test bar, stated before the run: P >= threshold at SELECTION_LOA_BPM on
    /// the asleep test estimates, and MAE <= 1.0. A finding if missed.
    pub meets_test_bar: Option<bool>,
    /// VALIDATED_LOA_BPM by its rule on the chosen candidate's test estimates.
    pub rederived_loa_bpm: Option<f64>,
    /// Adopted only if at most SELECTION_LOA_BPM; above it, a ruling is needed.
    pub rederived_adopted: Option<bool>,
}

/// Section 6 at `chosen` and K0. `period_s` is the time between estimates.
pub fn test_report(test: &[PauseRecord], chosen: Option<PauseCandidate>, in_bed_s: f64, period_s: f64) -> PauseTestReport {
    let chosen = chosen.map(|c| test_side(test, c, in_bed_s, period_s));
    let rederived = chosen.as_ref().map(|s| validated_loa_bpm(&s.score.agreement));
    PauseTestReport {
        k0: test_side(test, PauseCandidate::K0, in_bed_s, period_s),
        meets_test_bar: chosen.as_ref().map(|s| s.score.asleep.p_value >= threshold() && s.score.agreement.mae <= MAE_TARGET_BPM),
        rederived_adopted: rederived.map(|r| (r * 10.0).round() <= (SELECTION_LOA_BPM as f64 * 10.0).round()),
        rederived_loa_bpm: rederived,
        chosen,
    }
}

/// The member a pause record's line has after its record's members.
const PAUSE_KEY: &str = ",\"pause\":";

/// A pause record's line without its `pause` member: the record's own JSON
/// line, byte for byte (a text cut; the member must parse as pause measures).
pub fn strip_pause_member(line: &str) -> Result<String, String> {
    let i = line.rfind(PAUSE_KEY).ok_or("no pause member")?;
    let body = line[i + PAUSE_KEY.len()..].strip_suffix('}').ok_or("the line does not end its record")?;
    serde_json::from_str::<PauseMeasures>(body).map_err(|e| format!("the pause member is not pause measures: {e}"))?;
    Ok(format!("{}}}", &line[..i]))
}

/// One record file of the integrity check.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrityFile {
    pub name: String,
    pub earlier_sha256: String,
    /// The earlier file is B57 stage 2's (B57_RECORDS_SHA256).
    pub earlier_is_b57: bool,
    pub later_sha256: String,
    /// The later file with every pause member cut.
    pub later_stripped_sha256: String,
    pub lines: usize,
    pub problems: Vec<String>,
}

impl IntegrityFile {
    /// Byte-identical once cut, and the earlier file is B57's.
    pub fn holds(&self) -> bool {
        self.earlier_is_b57 && self.problems.is_empty() && self.earlier_sha256 == self.later_stripped_sha256
    }
}

/// Section 4 step 2: each record file of `later` (a `--pause-candidates`
/// run at the B57 configuration), every pause member cut, against the same
/// file of `earlier` (B57 stage 2's run).
pub fn integrity(earlier: &Path, later: &Path) -> Result<Vec<IntegrityFile>, String> {
    crate::record_compare::RECORD_FILES
        .iter()
        .map(|name| {
            let read = |d: &Path| std::fs::read(d.join(name)).map_err(|e| format!("{}: {e}", d.join(name).display()));
            let (old, new) = (read(earlier)?, read(later)?);
            let mut f = IntegrityFile { name: name.to_string(), earlier_sha256: sha256_hex(&old), later_sha256: sha256_hex(&new), ..Default::default() };
            f.earlier_is_b57 = B57_RECORDS_SHA256.iter().any(|&(n, sha)| n == *name && sha == f.earlier_sha256);
            let text = String::from_utf8(new).map_err(|e| format!("{name}: {e}"))?;
            let mut stripped = String::new();
            for (k, line) in text.lines().enumerate() {
                match strip_pause_member(line) {
                    Ok(s) => {
                        stripped.push_str(&s);
                        stripped.push('\n');
                    }
                    Err(e) => f.problems.push(format!("{name} line {}: {e}", k + 1)),
                }
            }
            f.lines = text.lines().count();
            f.later_stripped_sha256 = sha256_hex(stripped.as_bytes());
            let old_text = String::from_utf8_lossy(&old);
            if old_text.lines().count() != f.lines {
                f.problems.push(format!("{name}: {} lines against {}", f.lines, old_text.lines().count()));
            }
            for (k, (a, b)) in old_text.lines().zip(stripped.lines()).enumerate().filter(|(_, (a, b))| a != b).take(20) {
                f.problems.push(format!("{name} line {}: differs once cut\n    earlier {a}\n    later   {b}", k + 1));
            }
            Ok(f)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::night::{TEST_SEED_BASE, VALIDATION_SEED_BASE};

    fn base(rate: f64, truth: f64, stage: Option<&str>, events: &[&str], flag: &str) -> EstimateRecord {
        EstimateRecord {
            night_seed: 1200,
            t: 30.0,
            rate_bpm: rate as f32 as f64,
            truth_bpm: truth,
            quality: 8.0,
            motion_snr_db: 25.0,
            echo_snr_db: 10.0,
            fast_share: 0.0,
            flag: flag.into(),
            distance_m: 1.6,
            truth_chest_snr_db: 12.0,
            position: "Supine".into(),
            stage: stage.map(String::from),
            events: events.iter().map(|e| e.to_string()).collect(),
            shift_in_window: false,
        }
    }

    fn measures(contrast: f64, acf: f64, adv: Option<f64>) -> PauseMeasures {
        PauseMeasures {
            count_adv_rate_bpm: adv,
            count_adv_breaths: 5,
            spectral_rate_bpm: Some(15.0),
            quarter_rms_m: [1e-3; 4],
            amplitude_contrast: contrast,
            acf_peak: acf,
            baseline_ratio: None,
            events: Vec::new(),
        }
    }

    /// `n` asleep records of one kind: Count reads truth + `err`, CountAdv
    /// truth + `adv_err` (both rounded to f32, as an estimate's rate is).
    fn kind(n: usize, err: f64, adv_err: f64, events: &[&str], contrast: f64, acf: f64) -> Vec<PauseRecord> {
        (0..n).map(|_| PauseRecord { base: base(15.0 + err, 15.0, Some("N2"), events, "ok"), pause: measures(contrast, acf, Some((15.0 + adv_err) as f32 as f64)) }).collect()
    }

    /// 900 event-free windows read well; 120 obstructive-apnoea windows read
    /// 8 high with a collapsed contrast (11 % of the windows: no candidate
    /// that keeps them passes (b)); 60 hypopnoea windows read 6 low by Count
    /// and right by CountAdv.
    fn nights() -> Vec<PauseRecord> {
        let mut v = kind(900, 0.2, 0.2, &[], 0.8, 0.8);
        v.extend(kind(120, 8.0, 8.0, &["obstructiveApnoea"], 0.2, 0.8));
        v.extend(kind(60, -6.0, 0.1, &["obstructiveHypopnoea"], 0.6, 0.8));
        v
    }

    fn cand(rate: RateChoice, c: Option<f64>, a: Option<f64>) -> PauseCandidate {
        PauseCandidate { rate, min_contrast: c, min_acf_peak: a }
    }

    #[test]
    fn the_grid_is_section_3_s_24_with_k0_first() {
        let g = grid();
        assert_eq!(g.len(), 24);
        assert_eq!(g[0], PauseCandidate::K0);
        assert_eq!((CONTRASTS, ACF_PEAKS), ([None, Some(0.1), Some(0.3), Some(0.5)], [None, Some(0.3), Some(0.5)]));
        assert_eq!(g.iter().filter(|c| c.rate == RateChoice::CountAdv).count(), 12);
        assert_eq!(g[23], cand(RateChoice::CountAdv, Some(0.5), Some(0.5)));
    }

    fn pause_seeds() -> (std::ops::Range<u64>, std::ops::Range<u64>) {
        (PAUSE_VAL_SEED_BASE..PAUSE_VAL_SEED_BASE + PAUSE_NIGHTS, PAUSE_TEST_SEED_BASE..PAUSE_TEST_SEED_BASE + PAUSE_NIGHTS)
    }

    /// The records as the run's validation split (their nights are 1200).
    fn val_split(v: Vec<PauseRecord>) -> ValidationSplit {
        let (val, test) = pause_seeds();
        ValidationSplit::new(v, val, test).expect("validation records")
    }

    /// choose takes a validation split only: a record of a test night, or
    /// validation seeds that meet the test seeds, is refused before anything
    /// is scored.
    #[test]
    fn the_choice_cannot_be_given_a_test_record() {
        let (val, test) = pause_seeds();
        let mut recs = kind(30, 0.2, 0.2, &[], 0.8, 0.8);
        assert!(ValidationSplit::new(recs.clone(), val.clone(), test.clone()).is_ok());
        recs[7].base.night_seed = PAUSE_TEST_SEED_BASE + 3;
        let e = ValidationSplit::new(recs.clone(), val.clone(), test.clone()).unwrap_err();
        assert!(e.contains("night 9203 is not a validation night"), "{e}");
        recs[7].base.night_seed = PAUSE_VAL_SEED_BASE;
        let e = ValidationSplit::new(recs, val.start..test.start + 1, test).unwrap_err();
        assert!(e.contains("meet the test seeds"), "{e}");
    }

    /// The constants are the pre-registration's numbers; L is the limit in
    /// force when it was frozen.
    #[test]
    fn the_constants_are_section_5_s_numbers() {
        assert_eq!(SELECTION_LOA_BPM, vigil_radar::breathing::VALIDATED_LOA_BPM, "in force at this commit");
        assert_eq!(SELECTION_LOA_BPM, 4.1);
        assert_eq!((EVENT_FREE_MAE_MARGIN_BPM, LOA_MARGIN_BPM, EVENT_FREE_SHARE_MARGIN, ASLEEP_SHARE_MARGIN), (0.05, 0.1, 0.025, 0.15));
        assert_eq!((threshold(), WEAK_POWER, POWER_AT_LOA_MULTIPLE, MAE_TARGET_BPM, MIN_REPORTED), (0.025, 0.8, 1.5, 1.0, 20));
        assert_eq!((PAUSE_VAL_SEED_BASE, PAUSE_TEST_SEED_BASE, PAUSE_NIGHTS, PAUSE_ASLEEP_H), (1200, 9200, 16, 7.0));
        assert_eq!((BASELINE_S, EVENT_MIN_S, ACF_LAGS_S), (120.0, 10.0, (1.0, 10.0)));
    }

    #[test]
    fn the_objective_names_all_five_constraints_with_its_own_numbers() {
        let t = objective_text();
        for want in [
            "at least 20 reported validation estimates",
            "(a) MAE <= 1.0 breath/min",
            "(b) the day check's test at the in-force limit: k of n more than 4.1 breath/min from truth, P(Binomial(n, 0.05) >= k) >= 0.025, on the asleep estimates and on all",
            "(c) no regression against K0",
            "event-free MAE <= K0's + 0.05 breath/min",
            "larger 95 % limit-of-agreement magnitude <= K0's + 0.1 breath/min",
            "(d) event-free windows reported >= K0's share - 2.5 percentage points",
            "asleep windows reported >= K0's share - 15 percentage points",
            "(e) the asleep reported n >= ceil((s0 - 0.15) x N)",
            "power of (b)'s test at that n >= 0.80 against errors at 1.5 x the limit",
            "ties: lower 95th percentile error, then the first in grid order",
            "if none meets all five, none is chosen",
            PREREGISTRATION,
        ] {
            assert!(t.contains(want), "{want}: {t}");
        }
    }

    /// K0 fails (b) on the obstructive apnoeas; withholding them by contrast
    /// passes all five; CountAdv also reads the hypopnoeas right, so at the
    /// same count its lower 95th percentile error (0.2 against Count's 6,
    /// the hypopnoeas being 6 % of what is reported) chooses it.
    #[test]
    fn the_objective_chooses_the_most_reported_candidate_that_meets_all_five() {
        let v = nights();
        let c = choose(&val_split(v));
        let k0 = c.candidates.iter().find(|x| x.score.candidate == PauseCandidate::K0).unwrap();
        assert_eq!((k0.score.asleep.n, k0.score.asleep.outside), (1080, 180));
        // K0 fails (a) (MAE 1.39) and (b); against itself (c) and (d) hold.
        assert!(!k0.a && !k0.b && k0.c && k0.d && k0.score.agreement.mae > 1.0, "{k0:?}");
        let by_contrast = c.candidates.iter().find(|x| x.score.candidate == cand(RateChoice::Count, Some(0.3), None)).unwrap();
        assert_eq!((by_contrast.score.reported, by_contrast.score.asleep.outside), (960, 60));
        assert!(by_contrast.meets_all(), "{by_contrast:?}");
        assert_eq!(by_contrast.asleep_n_bound, 918, "ceil(0.85 x 1080)");
        // CountAdv alone reads the hypopnoeas right but keeps the apnoeas: 120 of 1080 outside fails (b).
        let adv_alone = c.candidates.iter().find(|x| x.score.candidate == cand(RateChoice::CountAdv, None, None)).unwrap();
        assert!(!adv_alone.b && adv_alone.score.asleep.outside == 120, "{adv_alone:?}");
        let adv = c.candidates.iter().find(|x| x.score.candidate == cand(RateChoice::CountAdv, Some(0.3), None)).unwrap();
        assert!(adv.meets_all() && adv.score.reported == 960 && adv.score.agreement.p95_abs < 1.0 && by_contrast.score.agreement.p95_abs > 5.0, "{adv:?}");
        // The tie on 960 reported: CountAdv's p95 is lower; among CountAdv's ties, the first in grid order.
        assert_eq!(c.chosen, Some(cand(RateChoice::CountAdv, Some(0.3), None)));
        // A contrast test that keeps the apnoeas (0.1 < 0.2) fails (b) as K0 does.
        let low = c.candidates.iter().find(|x| x.score.candidate == cand(RateChoice::Count, Some(0.1), None)).unwrap();
        assert!(!low.b && !low.meets_all());
    }

    #[test]
    fn no_candidate_is_chosen_when_none_meets_all_five() {
        // The apnoeas look like good windows to every test.
        let mut v = kind(900, 0.2, 0.2, &[], 0.8, 0.8);
        v.extend(kind(100, 8.0, 8.0, &["obstructiveApnoea"], 0.8, 0.8));
        let c = choose(&val_split(v));
        assert!(c.chosen.is_none() && c.candidates.iter().all(|x| !x.b), "{:?}", c.chosen);
        // Fewer than 20 reported: not a candidate.
        assert!(choose(&val_split(kind(19, 0.0, 0.0, &[], 0.8, 0.8))).candidates.is_empty());
    }

    /// (c): a candidate whose event-free windows read worse than K0's by more
    /// than 0.05 /min fails, even where (b) passes.
    #[test]
    fn constraint_c_refuses_a_worse_event_free_mae() {
        let mut v = kind(900, 0.2, 0.3, &[], 0.8, 0.8);
        v.extend(kind(60, 8.0, 8.0, &["obstructiveApnoea"], 0.2, 0.8));
        let k0 = score(&v, PauseCandidate::K0);
        let worse = verdict(score(&v, cand(RateChoice::CountAdv, Some(0.3), None)), &k0);
        assert!(worse.b && !worse.c, "{worse:?}");
        let same = verdict(score(&v, cand(RateChoice::Count, Some(0.3), None)), &k0);
        assert!(same.c && same.meets_all(), "{same:?}");
    }

    /// (d): withholding more than 2.5 points of the event-free windows, or more
    /// than 15 points of the asleep windows, fails.
    #[test]
    fn constraint_d_bounds_the_cost_of_withholding() {
        let mut v = kind(870, 0.2, 0.2, &[], 0.8, 0.8);
        v.extend(kind(30, 0.2, 0.2, &[], 0.8, 0.4));
        v.extend(kind(60, 8.0, 8.0, &["obstructiveApnoea"], 0.2, 0.8));
        let k0 = score(&v, PauseCandidate::K0);
        // a = 0.5 withholds 30 of 900 event-free windows (3.3 points): (d) fails.
        let acf = verdict(score(&v, cand(RateChoice::Count, Some(0.3), Some(0.5))), &k0);
        assert!(acf.b && !acf.d, "{acf:?}");
        // Without it, 0 points.
        assert!(verdict(score(&v, cand(RateChoice::Count, Some(0.3), None)), &k0).d);
        // 20 % of the asleep windows withheld, none of them event-free: (d) fails on its second part.
        let mut w = kind(800, 0.2, 0.2, &[], 0.8, 0.8);
        w.extend(kind(200, 8.0, 8.0, &["obstructiveApnoea"], 0.2, 0.8));
        let k0 = score(&w, PauseCandidate::K0);
        let wide = verdict(score(&w, cand(RateChoice::Count, Some(0.3), None)), &k0);
        assert!((wide.score.event_free_share() - 1.0).abs() < 1e-12 && !wide.d, "{wide:?}");
    }

    /// Amendment 1: (d)'s event-free clause allows 2.5 points, where it was
    /// 2.0. A candidate that withholds 2.2 points of the event-free windows,
    /// and nothing else, failed the bound before the amendment and passes it.
    #[test]
    fn amendment_1_allows_two_and_a_half_points_of_event_free_withholding() {
        assert_eq!(EVENT_FREE_SHARE_MARGIN, 0.025);
        let mut v = kind(978, 0.2, 0.2, &[], 0.8, 0.8);
        v.extend(kind(22, 0.2, 0.2, &[], 0.8, 0.1));
        let k0 = score(&v, PauseCandidate::K0);
        let acf = verdict(score(&v, cand(RateChoice::Count, None, Some(0.3))), &k0);
        let drop = k0.event_free_share() - acf.score.event_free_share();
        assert!((drop - 0.022).abs() < 1e-12, "{drop}");
        assert!(acf.score.event_free_share() < k0.event_free_share() - 0.020, "it fails the bound of 2.0 points");
        assert!(acf.score.event_free_share() >= k0.event_free_share() - EVENT_FREE_SHARE_MARGIN && acf.d, "and passes the amended one: {acf:?}");
    }

    /// (e): the asleep n bound, and the power of (b)'s test at that n.
    #[test]
    fn constraint_e_needs_enough_samples_for_the_test_to_have_power() {
        // 30 asleep estimates, all within the limit: (b) passes, but the test has no power there.
        let few = kind(30, 0.2, 0.2, &[], 0.8, 0.8);
        let k0 = score(&few, PauseCandidate::K0);
        let v = verdict(k0.clone(), &k0);
        assert!(v.b && v.power_low_for_test(), "{v:?}");
        assert!(!v.e && !v.meets_all());
        assert_eq!(v.asleep_n_bound, 26, "ceil((1.0 - 0.15) x 30)");
        // At 1000 the power is 1 and the bound is met with K0's own n.
        let many = kind(1000, 0.2, 0.2, &[], 0.8, 0.8);
        let k0 = score(&many, PauseCandidate::K0);
        let v = verdict(k0.clone(), &k0);
        assert!(v.e && v.asleep_n_bound == 850 && v.score.asleep.power > 0.99, "{v:?}");
    }

    impl Verdict {
        fn power_low_for_test(&self) -> bool {
            self.score.asleep.power < WEAK_POWER
        }
    }

    #[test]
    fn a_window_is_withheld_by_either_test_and_by_a_refused_or_missing_rate() {
        let m = |c: f64, a: f64| measures(c, a, Some(15.0));
        let k = cand(RateChoice::Count, Some(0.3), Some(0.5));
        assert!(!k.withholds(&m(0.3, 0.5)), "at the threshold it reports");
        assert!(k.withholds(&m(0.29, 0.9)) && k.withholds(&m(0.9, 0.49)));
        assert!(k.withholds(&m(f64::NAN, 0.9)) && k.withholds(&m(0.9, f64::NAN)), "a measure that is not a number fails");
        assert!(!PauseCandidate::K0.withholds(&m(0.0, 0.0)));
        let refused = PauseRecord { base: base(15.0, 15.0, None, &[], "irregular"), pause: m(0.9, 0.9) };
        assert_eq!(PauseCandidate::K0.reported_rate(&refused), None, "the frozen gate refused it");
        let no_adv = PauseRecord { base: base(15.0, 15.0, None, &[], "ok"), pause: measures(0.9, 0.9, None) };
        assert_eq!(cand(RateChoice::CountAdv, None, None).reported_rate(&no_adv), None);
        assert_eq!(PauseCandidate::K0.reported_rate(&no_adv), Some(15.0));
    }

    #[test]
    fn the_truth_classes_and_the_populations() {
        let r = |events: &[&str]| base(15.0, 15.0, Some("REM"), events, "ok");
        assert_eq!(truth_class(&r(&["centralApnoea", "obstructiveApnoea"])), "still");
        assert_eq!(truth_class(&r(&["obstructiveApnoea", "movement"])), "effort");
        assert_eq!(truth_class(&r(&["obstructiveHypopnoea", "movement"])), "hypo");
        assert_eq!(truth_class(&r(&["sigh", "cough"])), "motion");
        assert_eq!(truth_class(&r(&["sigh"])), "sigh");
        assert_eq!(truth_class(&r(&[])), "none");
        let mut shifted = r(&[]);
        shifted.shift_in_window = true;
        assert!(!event_free(&shifted) && truth_class(&shifted) == "motion");
        assert!(asleep(&r(&[])) && !asleep(&base(15.0, 15.0, None, &[], "ok")));
    }

    /// Section 6 on a planted test split: the test bar, the re-derived limit,
    /// the coverage, each event's withheld share and the withheld event-free
    /// windows per hour of sleep.
    #[test]
    fn the_test_report_scores_the_chosen_candidate_and_k0() {
        let mut test = kind(900, 0.2, 0.2, &[], 0.8, 0.8);
        let mut apnoea = kind(6, 8.0, 8.0, &["obstructiveApnoea"], 0.2, 0.8);
        for (k, r) in apnoea.iter_mut().enumerate() {
            r.pause.events = vec![EventSpan { kind: "obstructiveApnoea".into(), t0: if k < 3 { 100.0 } else { 300.0 }, t1: if k < 3 { 125.0 } else { 305.0 }, overlap_s: 10.0 }];
        }
        test.extend(apnoea);
        let chosen = cand(RateChoice::Count, Some(0.3), None);
        let rep = test_report(&test, Some(chosen), 906.0 * 10.0, 10.0);
        let side = rep.chosen.as_ref().unwrap();
        assert_eq!((side.score.reported, rep.k0.score.reported), (900, 906));
        assert!((side.time_coverage - 900.0 / 906.0).abs() < 1e-12);
        // One apnoea of at least 10 s (the 5 s one is not scored), all 3 of its windows withheld.
        assert_eq!(side.events, vec![EventWithholding { kind: "obstructiveApnoea".into(), events: 1, mean_share_withheld: 1.0, with_a_window_withheld: 1 }]);
        assert_eq!(side.withheld_per_event_free_sleep_h, 0.0);
        assert_eq!(rep.meets_test_bar, Some(true));
        // Errors of 0.2 /min: the limits are 0.2 ± 0, rounded up to 0.2; adopted (at most 4.1).
        assert_eq!((rep.rederived_loa_bpm, rep.rederived_adopted), (Some(0.2), Some(true)));
        // With none chosen, K0 alone.
        let none = test_report(&test, None, 9060.0, 10.0);
        assert!(none.chosen.is_none() && none.meets_test_bar.is_none() && none.rederived_loa_bpm.is_none());
        // An ACF test that withholds 36 of the 900 event-free asleep windows (2.5 h of 10 s windows): 14.4 an hour.
        let mut acf = test.clone();
        for r in acf.iter_mut().take(36) {
            r.pause.acf_peak = 0.1;
        }
        let s = test_side(&acf, cand(RateChoice::Count, None, Some(0.3)), 9060.0, 10.0);
        assert!((s.withheld_per_event_free_sleep_h - 36.0 / 2.5).abs() < 1e-9, "{}", s.withheld_per_event_free_sleep_h);
    }

    /// A pause record's line is its record's line with one member appended:
    /// cut, it is serde's line for the record, byte for byte.
    #[test]
    fn the_pause_member_cuts_back_to_the_record_s_own_line() {
        let mut m = measures(0.25, 0.6, Some(14.25));
        m.events = vec![EventSpan { kind: "obstructiveApnoea".into(), t0: 10.0, t1: 31.5, overlap_s: 20.0 }];
        m.baseline_ratio = Some(0.5);
        let r = PauseRecord { base: base(15.0, 14.0, Some("N2"), &["obstructiveApnoea"], "ok"), pause: m };
        let line = serde_json::to_string(&r).unwrap();
        assert_eq!(strip_pause_member(&line).unwrap(), serde_json::to_string(&r.base).unwrap());
        assert!(line.ends_with("}}") && line.matches(PAUSE_KEY).count() == 1, "{line}");
        assert!(strip_pause_member(&serde_json::to_string(&r.base).unwrap()).is_err(), "no member");
        assert!(strip_pause_member(&line.replace("\"acfPeak\":0.6", "\"acfPeak\":\"x\"")).is_err(), "not pause measures");
    }

    /// Section 4 step 2's check: a later run whose cut records equal the
    /// earlier ones holds; one changed number does not; nor does an earlier
    /// file that is not B57's.
    #[test]
    fn the_integrity_check_holds_only_byte_identical_cut_records_against_b57_s() {
        let dir = std::env::temp_dir().join(format!("vigil-pause-integrity-{}", std::process::id()));
        let (earlier, later) = (dir.join("earlier"), dir.join("later"));
        std::fs::create_dir_all(&earlier).unwrap();
        std::fs::create_dir_all(&later).unwrap();
        let recs: Vec<PauseRecord> = (0..3).map(|k| PauseRecord { base: base(15.0 + k as f64, 15.0, Some("N2"), &[], "ok"), pause: measures(0.7, 0.7, Some(15.0)) }).collect();
        let jsonl = |f: &dyn Fn(&PauseRecord) -> String| recs.iter().map(|r| f(r) + "\n").collect::<String>();
        let old = jsonl(&|r| serde_json::to_string(&r.base).unwrap());
        let new = jsonl(&|r| serde_json::to_string(r).unwrap());
        for name in crate::record_compare::RECORD_FILES {
            std::fs::write(earlier.join(name), &old).unwrap();
            std::fs::write(later.join(name), &new).unwrap();
        }
        let files = integrity(&earlier, &later).unwrap();
        assert_eq!(files.len(), 2);
        for f in &files {
            assert!(f.problems.is_empty() && f.earlier_sha256 == f.later_stripped_sha256 && f.lines == 3, "{f:?}");
            assert!(!f.earlier_is_b57 && !f.holds(), "a planted earlier file is not B57's");
        }
        std::fs::write(later.join("records_val.jsonl"), new.replacen("\"rateBpm\":16.0", "\"rateBpm\":16.5", 1)).unwrap();
        let files = integrity(&earlier, &later).unwrap();
        assert!(files[0].problems.iter().any(|p| p.contains("line 2: differs once cut")), "{:?}", files[0].problems);
        assert_eq!(B57_RECORDS_SHA256.map(|x| x.0), crate::record_compare::RECORD_FILES);
    }

    /// The run's seeds meet no other seed range (section 4 step 3, the
    /// engineering review's ruling 1(c)): every range a lab draws seeds from, by
    /// name and source, at the largest count any recorded run used. A new
    /// range belongs here.
    #[test]
    fn the_pause_run_seeds_are_disjoint_from_every_seed_range() {
        let r = |base: u64, n: u64| base..base + n;
        let ranges: Vec<(&str, std::ops::Range<u64>)> = vec![
            ("ceiling validation, vigil_breathing_validate, at most 24 nights (night.rs VALIDATION_SEED_BASE)", r(VALIDATION_SEED_BASE, 24)),
            ("ceiling test, vigil_breathing_validate, at most 24 nights (night.rs TEST_SEED_BASE)", r(TEST_SEED_BASE, 24)),
            ("head radar validation, vigil_head_radar_validate, 96 scenes", r(1000, 96)),
            ("head radar test, vigil_head_radar_validate, 96 scenes", r(9000, 96)),
            ("head radar fast-breather set (head.rs FAST_SET_SEEDS)", r(crate::head::FAST_SET_SEEDS, 192)),
            ("perception validation (episodes.rs VALIDATION_SEED_BASE)", r(5000, 72)),
            ("perception test (episodes.rs TEST_SEED_BASE)", r(9000, 70)),
            ("perception door-leaf visits", r(7000, 48)),
            ("perception door-leaf replacements", r(7100, 48)),
            ("perception smoke", r(7500, 72)),
            ("perception Part E E-B", r(7600, 48)),
            ("perception Part E E-A", r(7700, 72)),
            ("perception Part E E-C", r(7800, 48)),
            ("perception Part E E-D", r(7900, 48)),
            ("perception Part E E-E", r(8000, 3)),
            ("perception training (vigil_perception_data --seed 12)", r(12000, 3)),
            ("perception diagnosis", r(14000, 48)),
            ("perception E2 sets", r(16000, 596)),
            ("perception E2 smoke", r(17000, 596)),
            ("the wing nights' 11 + 1000 x first_day, days 0-9 (vigil-wing sim.rs)", r(11, 1)),
        ];
        let mut wing: Vec<(&str, std::ops::Range<u64>)> = (1..10).map(|d| ("the wing nights' 11 + 1000 x first_day", r(11 + 1000 * d, 1))).collect();
        let mut all = ranges;
        all.append(&mut wing);
        for (name, pause) in [("pause validation", r(PAUSE_VAL_SEED_BASE, PAUSE_NIGHTS)), ("pause test", r(PAUSE_TEST_SEED_BASE, PAUSE_NIGHTS))] {
            for (other, range) in &all {
                assert!(pause.end <= range.start || range.end <= pause.start, "{name} {pause:?} meets {other} {range:?}");
            }
        }
        assert!(r(PAUSE_VAL_SEED_BASE, PAUSE_NIGHTS).end <= r(PAUSE_TEST_SEED_BASE, PAUSE_NIGHTS).start);
        assert_eq!((VALIDATION_SEED_BASE, TEST_SEED_BASE), (1000, 9000), "the defaults stay");
    }

    /// One short night through the product's pipeline: the measures change
    /// nothing in the records (run_night's, byte for byte), and they are
    /// well formed.
    #[test]
    fn a_night_s_pause_records_are_its_records_with_the_measures_appended() {
        let mut setup = NightSetup::draw(VALIDATION_SEED_BASE, 120.0);
        setup.awake_s = 60.0;
        let cfg = k0_config();
        let antenna = Antenna::Lens { diameter_mm: 20 };
        let (plain, st) = crate::night::run_night(&setup, antenna, &cfg);
        let (pause, st2) = run_night_pause(&setup, antenna, &cfg);
        assert!(plain.len() >= 5, "{} estimates", plain.len());
        assert_eq!(plain.len(), pause.len());
        assert_eq!((st.estimates, st.in_bed_s), (st2.estimates, st2.in_bed_s));
        for (a, b) in plain.iter().zip(&pause) {
            let line = serde_json::to_string(b).unwrap();
            assert_eq!(strip_pause_member(&line).unwrap(), serde_json::to_string(a).unwrap());
            let m = &b.pause;
            assert!((0.0..=1.0).contains(&m.amplitude_contrast) && (0.0..=1.0).contains(&m.acf_peak), "{m:?}");
            assert!(m.quarter_rms_m.iter().all(|x| x.is_finite() && *x >= 0.0) && m.spectral_rate_bpm.is_some(), "{m:?}");
            if b.base.t < BASELINE_S {
                assert!(m.baseline_ratio.is_none(), "no 120 s of history yet: {m:?}");
            }
        }
    }

    /// The night of `the_frozen_ceiling_defaults_are_the_chosen_candidate`:
    /// a validation seed whose first 300 s asleep hold windows the contrast
    /// test withholds.
    const FROZEN_CHECK_SEED: u64 = VALIDATION_SEED_BASE;

    /// The frozen product is the chosen candidate. One night through the
    /// ceiling's defaults gives, estimate for estimate, what the selection
    /// scored for (CountAdv, contrast < 0.3, a off) on K0's records of the
    /// same night: the same windows and measures, CountAdv's rate, a report
    /// exactly where the candidate reports, and flag Pause where the contrast
    /// test withholds a window that the motion and modulation checks passed.
    #[test]
    fn the_frozen_ceiling_defaults_are_the_chosen_candidate() {
        use vigil_radar::breathing::{CEILING_MIN_AMPLITUDE_CONTRAST, CEILING_RATE_METHOD};
        assert_eq!((CEILING_RATE_METHOD, CEILING_MIN_AMPLITUDE_CONTRAST), (RateMethod::CountAdv, 0.3));
        let chosen = PauseCandidate { rate: RateChoice::CountAdv, min_contrast: Some(CEILING_MIN_AMPLITUDE_CONTRAST), min_acf_peak: None };
        assert!(grid().contains(&chosen));
        let d = BreathingConfig::default();
        assert_eq!((d.rate_method, d.min_amplitude_contrast), (CEILING_RATE_METHOD, Some(CEILING_MIN_AMPLITUDE_CONTRAST)));
        let as_frozen = BreathingConfig { rate_method: CEILING_RATE_METHOD, min_amplitude_contrast: Some(CEILING_MIN_AMPLITUDE_CONTRAST), ..k0_config() };
        assert_eq!(format!("{as_frozen:?}"), format!("{d:?}"), "K0's pipeline differs from the defaults in R and c only");
        let mut setup = NightSetup::draw(FROZEN_CHECK_SEED, 300.0);
        setup.awake_s = 60.0;
        let antenna = Antenna::Lens { diameter_mm: 20 };
        let (k0, _) = run_night_pause(&setup, antenna, &k0_config());
        let (frozen, _) = crate::night::run_night(&setup, antenna, &d);
        assert_eq!(k0.len(), frozen.len());
        assert!(k0.len() >= 20, "{} estimates", k0.len());
        let mut paused = 0;
        for (r, f) in k0.iter().zip(&frozen) {
            let at = f.t;
            assert_eq!((r.base.t, r.base.quality, r.base.motion_snr_db, r.base.fast_share, r.base.truth_bpm), (f.t, f.quality, f.motion_snr_db, f.fast_share, f.truth_bpm), "at {at}");
            let rate = r.pause.count_adv_rate_bpm.expect("CountAdv falls back to the PSD peak");
            assert_eq!(f.rate_bpm, rate as f32 as f64, "CountAdv's rate at {at}");
            assert_eq!(chosen.reported_rate(r).is_some(), f.flag == "ok", "at {at}: K0 {}, contrast {}", r.base.flag, r.pause.amplitude_contrast);
            let want = match r.base.flag.as_str() {
                "motion" | "lowSignal" => r.base.flag.as_str(),
                _ if !(r.pause.amplitude_contrast >= CEILING_MIN_AMPLITUDE_CONTRAST) => "pause",
                k0_flag => k0_flag,
            };
            assert_eq!(f.flag, want, "at {at}");
            paused += usize::from(f.flag == "pause");
        }
        assert!(paused >= 1, "no window of the night was withheld: pick another FROZEN_CHECK_SEED");
    }
}
