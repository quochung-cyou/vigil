//! Scoring for the real-data gate (#104), as pre-registered in
//! docs/results/perception_realdata_preregistration.md: the exact bounds and
//! sample sizes of its section 5, the bootstrap over sequences of its
//! section 4, the paired F-against-V test of its section 7, and rule R of its
//! section 2.1 (keypoints to "on the floor", one rule for every keypoint arm).

use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use std::collections::BTreeMap;

/// One-sided level of every bound (the pre-registration's section 4).
pub const ALPHA: f64 = 0.05;
/// Bootstrap resamples over sequences or subjects [D].
pub const RESAMPLES: usize = 2000;
/// Lower bound fall sensitivity must reach (criterion (ii)).
pub const SENSITIVITY_BOUND: f64 = 0.80;
/// Point estimate fall sensitivity must reach (criterion (ii)).
pub const SENSITIVITY_POINT: f64 = 0.90;
/// The user's false-alarm bar of 2026-11-14: false fall alarms per hour.
pub const FALSE_ALARMS_PER_H: f64 = 0.1;

fn ln_factorials(n: u32) -> Vec<f64> {
    let mut v = vec![0.0; n as usize + 1];
    for i in 1..=n as usize {
        v[i] = v[i - 1] + (i as f64).ln();
    }
    v
}

/// P(Binomial(n, p) >= m).
pub fn binomial_upper_tail(n: u32, p: f64, m: u32) -> f64 {
    if m == 0 {
        return 1.0;
    }
    if m > n {
        return 0.0;
    }
    if p <= 0.0 {
        return 0.0;
    }
    if p >= 1.0 {
        return 1.0;
    }
    let lf = ln_factorials(n);
    (m..=n)
        .map(|j| {
            let (j, n) = (j as usize, n as usize);
            (lf[n] - lf[j] - lf[n - j] + j as f64 * p.ln() + (n - j) as f64 * (1.0 - p).ln()).exp()
        })
        .sum::<f64>()
        .min(1.0)
}

/// P(Poisson(mu) <= k).
pub fn poisson_cdf(k: u32, mu: f64) -> f64 {
    let mut term = (-mu).exp();
    let mut sum = term;
    for j in 1..=k {
        term *= mu / j as f64;
        sum += term;
    }
    sum.min(1.0)
}

fn bisect(mut lo: f64, mut hi: f64, below: impl Fn(f64) -> bool) -> f64 {
    // `below(x)` is true on [lo, root) and false on [root, hi].
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if below(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// Exact (Clopper–Pearson) one-sided lower bound on a proportion: the p at
/// which P(Binomial(n, p) >= successes) = alpha. Zero successes give 0.
pub fn binomial_lower(successes: u32, n: u32, alpha: f64) -> f64 {
    assert!(successes <= n && n > 0, "binomial_lower: {successes} of {n}");
    if successes == 0 {
        return 0.0;
    }
    bisect(0.0, 1.0, |p| binomial_upper_tail(n, p, successes) < alpha)
}

/// Exact one-sided upper bound on a Poisson mean after k events: the mu at
/// which P(Poisson(mu) <= k) = alpha (k = 0 gives -ln alpha, "rule of three").
pub fn poisson_upper_mean(k: u32, alpha: f64) -> f64 {
    bisect(0.0, 10.0 * (k as f64 + 10.0), |mu| poisson_cdf(k, mu) > alpha)
}

/// The fewest falls whose exact lower bound, with `misses` missed, reaches `bound`.
pub fn falls_needed(misses: u32, bound: f64, alpha: f64) -> u32 {
    (misses + 1..10_000)
        .find(|&n| binomial_lower(n - misses, n, alpha) >= bound)
        .expect("falls_needed: no n below 10000")
}

/// Hours of non-fall footage for the exact upper bound on the false-alarm
/// rate, after `false_alarms`, to reach `per_h`.
pub fn hours_needed(false_alarms: u32, per_h: f64, alpha: f64) -> f64 {
    poisson_upper_mean(false_alarms, alpha) / per_h
}

/// Upper bound on a false-alarm rate (per hour) after k alarms in `hours`.
pub fn false_alarm_rate_upper(k: u32, hours: f64, alpha: f64) -> f64 {
    poisson_upper_mean(k, alpha) / hours
}

/// Frame counts of one sequence (or subject) for one arm.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub tp: u32,
    pub fp: u32,
    pub fn_: u32,
    pub tn: u32,
}

impl Counts {
    pub fn add(&mut self, predicted: bool, truth: bool) {
        match (predicted, truth) {
            (true, true) => self.tp += 1,
            (true, false) => self.fp += 1,
            (false, true) => self.fn_ += 1,
            (false, false) => self.tn += 1,
        }
    }

    pub fn merge(&mut self, o: &Counts) {
        self.tp += o.tp;
        self.fp += o.fp;
        self.fn_ += o.fn_;
        self.tn += o.tn;
    }

    /// F1 of the positive class; 0 when nothing is predicted and nothing is true.
    pub fn f1(&self) -> f64 {
        let d = 2 * self.tp + self.fp + self.fn_;
        if d == 0 {
            0.0
        } else {
            2.0 * self.tp as f64 / d as f64
        }
    }
}

fn pooled(seqs: &[Counts], pick: impl Iterator<Item = usize>) -> Counts {
    let mut c = Counts::default();
    for i in pick {
        c.merge(&seqs[i]);
    }
    c
}

/// The q-quantile (0..1) of sorted values, by the nearest-rank rule.
fn quantile(sorted: &[f64], q: f64) -> f64 {
    let k = ((q * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    sorted[k - 1]
}

/// Pooled F1 and its one-sided lower bound, by bootstrap over sequences.
pub fn bootstrap_f1(seqs: &[Counts], resamples: usize, seed: u64) -> (f64, f64) {
    assert!(!seqs.is_empty());
    let point = pooled(seqs, 0..seqs.len()).f1();
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let mut v: Vec<f64> = (0..resamples)
        .map(|_| pooled(seqs, (0..seqs.len()).map(|_| rng.gen_range(0..seqs.len()))).f1())
        .collect();
    v.sort_by(f64::total_cmp);
    (point, quantile(&v, ALPHA))
}

/// F1(a) − F1(b) on the same sequences, paired: (point, one-sided lower
/// bound, one-sided upper bound), by bootstrap over sequences.
pub fn paired_f1_difference(a: &[Counts], b: &[Counts], resamples: usize, seed: u64) -> (f64, f64, f64) {
    assert!(!a.is_empty() && a.len() == b.len(), "paired_f1_difference: arms on different sequences");
    let all = || 0..a.len();
    let point = pooled(a, all()).f1() - pooled(b, all()).f1();
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let mut v: Vec<f64> = (0..resamples)
        .map(|_| {
            let pick: Vec<usize> = (0..a.len()).map(|_| rng.gen_range(0..a.len())).collect();
            pooled(a, pick.iter().copied()).f1() - pooled(b, pick.iter().copied()).f1()
        })
        .collect();
    v.sort_by(f64::total_cmp);
    (point, quantile(&v, ALPHA), quantile(&v, 1.0 - ALPHA))
}

/// Rule R's person must score at least this [D].
pub const PERSON_SCORE_MIN: f32 = 0.5;
/// Rule R: on the floor if the torso is more than this from the image vertical, degrees [D].
pub const TORSO_FLOOR_DEG: f32 = 60.0;

/// A keypoint model's joint order: which indices are the shoulders and hips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skeleton {
    /// COCO-17 (RTMPose body, torchvision Keypoint R-CNN).
    Coco17,
    /// MediaPipe Pose's 33 landmarks.
    MediaPipe33,
    /// VigilNet's 14 (vigil_perception::spec::KEYPOINTS).
    Vigil14,
}

impl Skeleton {
    /// (left shoulder, right shoulder, left hip, right hip).
    pub fn torso(self) -> [usize; 4] {
        match self {
            Skeleton::Coco17 => [5, 6, 11, 12],
            Skeleton::MediaPipe33 => [11, 12, 23, 24],
            Skeleton::Vigil14 => {
                let k = |name: &str| {
                    vigil_perception::spec::KEYPOINTS
                        .iter()
                        .position(|n| *n == name)
                        .expect("VigilNet keypoint name")
                };
                [k("left_shoulder"), k("right_shoulder"), k("left_hip"), k("right_hip")]
            }
        }
    }
}

/// One detected person in image pixels (x right, y down), as an arm's line
/// carries it (tools/perception/arms/arms.py).
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct Person2d {
    /// The detector's own score; 1.0 where the model gives none (MediaPipe
    /// returns only poses past its own gates; VigilNet's decoder only people).
    pub score: f32,
    /// [x0, y0, x1, y1].
    pub bbox: [f32; 4],
    /// (x, y, the model's own confidence) per joint in the skeleton's order;
    /// None where the model marks the joint absent, empty where it ran no
    /// keypoints on this person. The confidences are not on one scale across
    /// models (torchvision's are heatmap logits), so rule R does not read them.
    #[serde(default, deserialize_with = "null_as_empty")]
    pub keypoints: Vec<Option<[f32; 3]>>,
}

fn null_as_empty<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Option<[f32; 3]>>, D::Error> {
    Ok(<Option<Vec<Option<[f32; 3]>>> as serde::Deserialize>::deserialize(d)?.unwrap_or_default())
}

/// One frame's line from an arm (tools/perception/arms/arms.py).
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct ArmFrame {
    pub i: usize,
    pub ms: f32,
    pub people: Vec<Person2d>,
}

fn box_area(b: &[f32; 4]) -> f32 {
    (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0)
}

/// Rule R (pre-registration section 2.1, as amended in its section 10): is
/// the frame's person on the floor? The highest-scoring person at or above
/// PERSON_SCORE_MIN (equal scores: the larger box); none means not on the
/// floor. Its torso (mid-shoulder to mid-hip) more than TORSO_FLOOR_DEG from
/// the image vertical means on the floor; if the model reports any of the four
/// joints absent, a box wider than tall does.
pub fn rule_r(people: &[Person2d], skeleton: Skeleton) -> bool {
    let Some(p) = people
        .iter()
        .filter(|p| p.score >= PERSON_SCORE_MIN)
        .max_by(|a, b| a.score.total_cmp(&b.score).then(box_area(&a.bbox).total_cmp(&box_area(&b.bbox))))
    else {
        return false;
    };
    let [ls, rs, lh, rh] = skeleton.torso();
    let joint = |i: usize| p.keypoints.get(i).copied().flatten();
    match (joint(ls), joint(rs), joint(lh), joint(rh)) {
        (Some(a), Some(b), Some(c), Some(d)) => {
            let dx = 0.5 * (c[0] + d[0]) - 0.5 * (a[0] + b[0]);
            let dy = 0.5 * (c[1] + d[1]) - 0.5 * (a[1] + b[1]);
            if dx == 0.0 && dy == 0.0 {
                return p.bbox[2] - p.bbox[0] > p.bbox[3] - p.bbox[1];
            }
            // Angle from the image's vertical axis, 0..90°, either direction.
            dx.abs().atan2(dy.abs()).to_degrees() > TORSO_FLOOR_DEG
        }
        _ => p.bbox[2] - p.bbox[0] > p.bbox[3] - p.bbox[1],
    }
}

/// One row of a prepared set's index.jsonl (perception/real_urfall.py prepare).
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct IndexRow {
    pub sequence: String,
    pub frame: u32,
    /// -1 not lying, 0 falling (not scored), 1 lying on the ground.
    pub label: i32,
}

/// Frame rate of the prepared sets, Hz (UR Fall's Kinect: 30).
pub const FPS: f32 = 30.0;
/// Every STEP-th frame goes through the state chain: 5 Hz, as the published UR Fall row.
pub const STEP: usize = 6;
/// The sequences' wall clock for the care rules, s after midnight (as the episodes').
pub const CLOCK_S: f32 = 2.0 * 3600.0;

/// One sequence's falls, from the times of the fall alarms raised in it.
#[derive(Clone, Debug, PartialEq)]
pub struct FallOutcome {
    /// First lying frame, s (None: a sequence without a fall).
    pub fall_t: Option<f32>,
    /// Alarm time minus fall time, if an alarm came in the window.
    pub detected_after_s: Option<f32>,
    /// Alarms on non-fall footage: before the fall (less its EARLY_S tolerance), or anywhere without one.
    pub false_alarms: u32,
    /// Non-fall footage scored for false alarms, s.
    pub quiet_s: f32,
}

/// A fall is detected if an alarm comes from EARLY_S before the first lying
/// frame to DETECT_WINDOW_S after it (vigil-perception-lab fall.rs, the
/// published protocol's window); earlier alarms are false alarms.
pub fn fall_outcome(alarms: &[f32], start_t: f32, end_t: f32, fall_t: Option<f32>) -> FallOutcome {
    use crate::fall::{DETECT_WINDOW_S, EARLY_S};
    match fall_t {
        Some(ft) => FallOutcome {
            fall_t,
            detected_after_s: alarms
                .iter()
                .copied()
                .find(|&t| t >= ft - EARLY_S && t <= ft + DETECT_WINDOW_S)
                .map(|t| (t - ft).max(0.0)),
            false_alarms: alarms.iter().filter(|&&t| t < ft - EARLY_S).count() as u32,
            quiet_s: (ft - EARLY_S - start_t).max(0.0),
        },
        None => FallOutcome { fall_t, detected_after_s: None, false_alarms: alarms.len() as u32, quiet_s: (end_t - start_t).max(0.0) },
    }
}

/// The product's care engine (vigil-care, default rules) over one sequence's
/// resident states, keeping the times of its fall alarms.
pub struct CareChain {
    care: vigil_care::CareEngine,
    pub alarms: Vec<f32>,
}

impl Default for CareChain {
    fn default() -> Self {
        CareChain { care: vigil_care::CareEngine::new(vigil_care::CareConfig::part_e_registered()), alarms: Vec::new() }
    }
}

impl CareChain {
    pub fn observe(&mut self, t: f32, state: vigil_core::state::PersonState) {
        let alerts = self.care.observe(&vigil_care::Observation {
            t: vigil_care::MonoS::from_f32(t),
            clock_s: CLOCK_S + t,
            state,
            aid_distance_m: None,
            aid_distance_bound_m: None,
        });
        if alerts.iter().any(|a| a.kind == vigil_core::care::EventKind::Fall) {
            self.alarms.push(t);
        }
    }
}

/// A rule arm's state chain (pre-registration section 2.1): each step's rule-R
/// answer becomes a Sighting (LyingOnFloor or Standing, no floor position)
/// for the product's StateFilter at its defaults, starting Standing, whose
/// state feeds the care engine.
pub struct RuleChain {
    filter: vigil_perception::state::StateFilter,
    pub care: CareChain,
}

impl Default for RuleChain {
    fn default() -> Self {
        RuleChain {
            filter: vigil_perception::state::StateFilter::new(vigil_core::state::PersonState::Standing),
            care: CareChain::default(),
        }
    }
}

impl RuleChain {
    pub fn step(&mut self, t: f32, on_floor: bool, confidence: f32) -> vigil_core::state::PersonState {
        use vigil_contract::PerceivedPosture as P;
        let seen = vigil_perception::state::Sighting {
            posture: if on_floor { P::LyingOnFloor } else { P::Standing },
            confidence,
            with_aid: false,
            position: None,
            from_door: false,
        };
        let state = self.filter.update(Some(seen), |_| f32::INFINITY);
        self.care.observe(t, state);
        state
    }
}

#[derive(serde::Deserialize)]
struct MetaPerson {
    posture: String,
}

#[derive(serde::Deserialize)]
struct MetaLine {
    people: Vec<MetaPerson>,
}

/// Rule R's ceiling on the product's own view (pre-registration section 2.1):
/// rule R on a rendered split's true joints (all 14, as the models report
/// every joint, amendment A1) and true person boxes (the person's pixels in
/// the instance labels; a person with no pixel is unseen and left out).
/// Truth: someone lying on the floor, as UR Fall's label 1. Returns the
/// frame counts and, per true posture, (people, people in frames rule R calls on the floor).
pub fn rule_ceiling(meta_jsonl: &str, keypoints: &[f32], instance: &[u8]) -> Result<(Counts, BTreeMap<String, (u32, u32)>), String> {
    use crate::labels::{MAX_PEOPLE, NO_INSTANCE};
    use vigil_perception::spec::{CAMERA_H, CAMERA_W};
    let px = CAMERA_W * CAMERA_H;
    let per_frame = MAX_PEOPLE * 14 * 3;
    let metas: Vec<MetaLine> = meta_jsonl.lines().map(|l| serde_json::from_str(l).map_err(|e| e.to_string())).collect::<Result<_, _>>()?;
    if keypoints.len() != metas.len() * per_frame || instance.len() != metas.len() * px {
        return Err(format!("{} frames of meta, {} of keypoints, {} of instance labels", metas.len(), keypoints.len() / per_frame, instance.len() / px));
    }
    let mut counts = Counts::default();
    let mut by_posture: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    for (f, m) in metas.iter().enumerate() {
        let inst = &instance[f * px..(f + 1) * px];
        let mut people = Vec::new();
        for k in 0..m.people.len().min(MAX_PEOPLE) {
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for (p, &id) in inst.iter().enumerate() {
                if id != NO_INSTANCE && id as usize == k {
                    let (x, y) = ((p % CAMERA_W) as f32, (p / CAMERA_W) as f32);
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1.0), y1.max(y + 1.0));
                }
            }
            if x0 > x1 {
                continue;
            }
            let kp = &keypoints[f * per_frame + k * 42..f * per_frame + (k + 1) * 42];
            people.push(Person2d { score: 1.0, bbox: [x0, y0, x1, y1], keypoints: kp.chunks(3).map(|j| Some([j[0], j[1], j[2]])).collect() });
        }
        let said = rule_r(&people, Skeleton::Vigil14);
        counts.add(said, m.people.iter().any(|p| p.posture == "LyingOnFloor"));
        for p in &m.people {
            let e = by_posture.entry(p.posture.clone()).or_default();
            e.0 += 1;
            e.1 += said as u32;
        }
    }
    Ok((counts, by_posture))
}

/// The score rule R's chosen person carries (its confidence in the Sighting), if any.
pub fn rule_r_score(people: &[Person2d]) -> f32 {
    people.iter().map(|p| p.score).filter(|&s| s >= PERSON_SCORE_MIN).fold(0.0, f32::max)
}

// RV's arms on CAUCAFall (docs/results/perception_realvideo_preregistration.md
// RV.2.1 and RV.3; row R1 of RV.7). UR Fall's sets keep the arms above.

/// The frame rule's posture confidence: "any person with an on-the-floor
/// posture at confidence ≥ 0.5" (the UR Fall row's frame rule, RV.0.3; RV.3 C-1).
pub const FRAME_RULE_CONFIDENCE: f32 = 0.5;

/// The frame rule (RV.3 C-1) on one frame's decoded people: on the floor if
/// any person has an on-the-floor posture at FRAME_RULE_CONFIDENCE or more.
/// Its confidence, the chain's Sighting's, is the largest posture confidence
/// of the people it counts, else 0 (RV.3 C-3). The state filter keeps it only
/// as the state's confidence and the care engine is not given it, so it
/// changes no state or alarm.
pub fn frame_rule(people: &[vigil_perception::decode::PersonDetection]) -> (bool, f32) {
    people
        .iter()
        .filter(|q| q.posture.on_floor() && q.posture_confidence >= FRAME_RULE_CONFIDENCE)
        .fold((false, 0.0), |(_, c), q| (true, c.max(q.posture_confidence)))
}

/// The state chain's tick on a set timed by its rows' "t" (CAUCAFall), s:
/// "the state chain runs at 5 Hz, on the frame nearest each tick t = 0, 0.2,
/// 0.4 … s" (RV.2.1 "Steps").
pub const TICK_S: f64 = 0.2;
/// A tick this little past the last frame still counts, s [D: float error
/// only: (k − k0) / f and n · TICK_S round apart, as 6 / 5 and 6 · 0.2 do].
const TICK_EPS_S: f64 = 1e-9;

/// The steps of a video timed by its frames' t (rising): for each tick
/// n · TICK_S from 0 to the last frame's t, the frame nearest it (on a tie,
/// the earlier frame). A frame nearest two ticks steps once [D: the filter
/// counts steps (state.rs FLOOR_CONFIRM_FRAMES), so a frame given twice would
/// count twice]. Frames before t = 0 never step. Places in `t`.
pub fn tick_steps(t: &[f64]) -> Vec<usize> {
    let Some(&last) = t.last() else { return Vec::new() };
    let (mut steps, mut k) = (Vec::new(), 0usize);
    for n in 0u64.. {
        let tick = n as f64 * TICK_S;
        if tick > last + TICK_EPS_S {
            break;
        }
        while k + 1 < t.len() && (t[k + 1] - tick).abs() < (t[k] - tick).abs() {
            k += 1;
        }
        if steps.last() != Some(&k) {
            steps.push(k);
        }
    }
    steps
}

/// `num`/`den` of `of`, rounded up: RV.3's thresholds, "a fraction (a half,
/// or three quarters) of the videos scored, rounded up" (RV.2.1).
pub fn fraction_up(of: u64, num: u64, den: u64) -> u64 {
    (of as u128 * num as u128).div_ceil(den as u128) as u64
}

/// A CAUCAFall video's kind, by C1's two activity-folder patterns (RV.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Fall,
    Activity,
    Kneeling,
}

/// A frame's light: ir when its three channels agree, else colour (RV.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Lighting {
    Ir,
    Colour,
}

/// One row of a prepared CAUCAFall set's index.jsonl (RV.2.1,
/// perception/real_caucafall.py prepare): the fields vigil_realdata reads.
/// Its "boxes" and "raw_label" are the battery's and the record's.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct CaucaRow {
    pub subject: String,
    /// The subject and the activity folder.
    pub sequence: String,
    /// The activity folder's name.
    pub activity: String,
    pub kind: Kind,
    /// The frame number k, by C1's numbering.
    pub frame: u64,
    /// (k − k0) / f, s, by C1's k0 and f.
    pub t: f64,
    /// 1 on the floor, −1 not, 0 not scored.
    pub label: i32,
    /// label ≠ 0.
    pub scored: bool,
    /// The video's first on-the-floor time by C1's rule, s: fall videos only, else null.
    #[serde(deserialize_with = "crate::c1::nullable")]
    pub first_floor_t: Option<f64>,
    pub lighting: Lighting,
}

/// One video (a sequence) of a prepared set as the arms read it.
#[derive(Clone, Debug, PartialEq)]
pub struct Video {
    pub sequence: String,
    /// The video's frames: their places in frames.u8 and index.jsonl, in time order.
    pub idx: Vec<usize>,
    pub t: Vec<f32>,
    /// 1 on the floor, −1 not, 0 not scored (UR Fall's 0 is 'falling').
    pub label: Vec<i32>,
    /// Places in `idx` of the frames the state chain steps on, rising.
    pub steps: Vec<usize>,
    /// CAUCAFall's; None on UR Fall.
    pub cauca: Option<VideoInfo>,
}

/// What a CAUCAFall video's rows say of it.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoInfo {
    pub subject: String,
    pub activity: String,
    pub kind: Kind,
    pub first_floor_t: Option<f32>,
    /// Each frame's.
    pub lighting: Vec<Lighting>,
}

/// RV.2.1's rules that leave a video unscored, by their names there.
pub const NO_SCORED_FRAME: &str = "no scored frame";
pub const NO_FIRST_FLOOR: &str = "no first on-the-floor frame";

impl Video {
    /// The CAUCAFall rows' facts (a UR Fall video has none).
    pub fn info(&self) -> &VideoInfo {
        self.cauca.as_ref().expect("a CAUCAFall video")
    }

    /// Each frame: does the chain step on it?
    pub fn step_mask(&self) -> Vec<bool> {
        let mut m = vec![false; self.idx.len()];
        self.steps.iter().for_each(|&k| m[k] = true);
        m
    }

    /// The fall's time the window is timed from: a CAUCAFall fall video's
    /// first on-the-floor time; on UR Fall the first frame labelled lying.
    pub fn fall_t(&self) -> Option<f32> {
        match &self.cauca {
            Some(info) => info.first_floor_t,
            None => self.label.iter().position(|&l| l == 1).map(|k| self.t[k]),
        }
    }

    /// The rule that leaves a CAUCAFall video unscored, None if it is scored
    /// (RV.2.1 "Scored videos"): a video needs a scored frame, and a fall video
    /// a first on-the-floor frame. A kneeling video is scored as an activity is, apart.
    pub fn not_scored(&self) -> Option<&'static str> {
        if !self.label.iter().any(|&l| l != 0) {
            Some(NO_SCORED_FRAME)
        } else if self.info().kind == Kind::Fall && self.info().first_floor_t.is_none() {
            Some(NO_FIRST_FLOOR)
        } else {
            None
        }
    }
}

/// Each sequence's rows, by name, each in file order.
fn by_sequence<'a>(names: impl Iterator<Item = &'a str>) -> BTreeMap<&'a str, Vec<usize>> {
    let mut by: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, s) in names.enumerate() {
        by.entry(s).or_default().push(i);
    }
    by
}

/// A UR Fall set's videos (perception/real_urfall.py prepare): its sequences
/// in name order, t = frame / FPS and every STEP-th frame a step ("UR Fall's
/// steps stay vigil_realdata's", RV.2.2).
pub fn urfall_videos(index: &[IndexRow]) -> Vec<Video> {
    by_sequence(index.iter().map(|r| r.sequence.as_str()))
        .into_iter()
        .map(|(seq, idx)| Video {
            sequence: seq.to_string(),
            t: idx.iter().map(|&i| index[i].frame as f32 / FPS).collect(),
            label: idx.iter().map(|&i| index[i].label).collect(),
            steps: (0..idx.len()).step_by(STEP).collect(),
            idx,
            cauca: None,
        })
        .collect()
}

/// A CAUCAFall set's videos (RV.2.1): its sequences in name order, each
/// stepped on the frame nearest each tick (`tick_steps`). Refused: a label
/// that is not 1, −1 or 0, or "scored" not label ≠ 0; a video whose rows
/// differ in subject, activity, kind or first_floor_t; times that do not
/// rise in file order; a first on-the-floor time on a video that is not a
/// fall ("An activity video is never a fall", RV.2.1).
pub fn caucafall_videos(rows: &[CaucaRow]) -> Result<Vec<Video>, String> {
    if let Some((i, r)) = rows.iter().enumerate().find(|(_, r)| !(-1..=1).contains(&r.label) || r.scored != (r.label != 0)) {
        return Err(format!("index row {i}: label {} with scored {}", r.label, r.scored));
    }
    by_sequence(rows.iter().map(|r| r.sequence.as_str()))
        .into_iter()
        .map(|(seq, idx)| {
            let r0 = &rows[idx[0]];
            let key = |r: &CaucaRow| (r.subject.clone(), r.activity.clone(), r.kind, r.first_floor_t.map(f64::to_bits));
            if let Some(&i) = idx.iter().find(|&&i| key(&rows[i]) != key(r0)) {
                return Err(format!("index row {i}: {seq}'s rows differ in subject, activity, kind or first_floor_t"));
            }
            if r0.kind != Kind::Fall && r0.first_floor_t.is_some() {
                return Err(format!("{seq}: a {:?} video with a first on-the-floor time; only a fall video has one (RV.2.1)", r0.kind));
            }
            let t: Vec<f64> = idx.iter().map(|&i| rows[i].t).collect();
            if let Some(w) = t.windows(2).position(|w| w[1] <= w[0]) {
                return Err(format!("index row {}: {seq}'s times do not rise ({} after {})", idx[w + 1], t[w + 1], t[w]));
            }
            Ok(Video {
                sequence: seq.to_string(),
                steps: tick_steps(&t),
                t: t.iter().map(|&x| x as f32).collect(),
                label: idx.iter().map(|&i| rows[i].label).collect(),
                cauca: Some(VideoInfo {
                    subject: r0.subject.clone(),
                    activity: r0.activity.clone(),
                    kind: r0.kind,
                    first_floor_t: r0.first_floor_t.map(|x| x as f32),
                    lighting: idx.iter().map(|&i| rows[i].lighting).collect(),
                }),
                idx,
            })
        })
        .collect()
}

/// A state chain's trace over one video: the resident state at each step,
/// and the times of the fall alarms.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChainTrace {
    pub states: Vec<(f32, vigil_core::state::PersonState)>,
    pub alarms: Vec<f32>,
}

/// An arm through `RuleChain` on a video's steps: `answer(k)` is frame k's
/// (on the floor, confidence). The oracle's is the label (1: on the floor),
/// B0's always on the floor, V-F's the frame rule (RV.3 C-3).
pub fn chain_trace(v: &Video, answer: impl Fn(usize) -> (bool, f32)) -> ChainTrace {
    let mut chain = RuleChain::default();
    let states = v
        .steps
        .iter()
        .map(|&k| {
            let (floor, confidence) = answer(k);
            (v.t[k], chain.step(v.t[k], floor, confidence))
        })
        .collect();
    ChainTrace { states, alarms: chain.care.alarms }
}

/// One video's chain measures (RV.3 C-3, C-4). On a fall video: did the fall
/// alarm, and did a floor state's start, come from EARLY_S before its first
/// on-the-floor frame to DETECT_WINDOW_S after it (fall.rs); its alarms
/// before that window, on its footage up to there. On any other video every
/// alarm is on footage without a fall, the whole video.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VideoScore {
    pub caught_alarm: bool,
    pub caught_floor_state: bool,
    pub false_alarms: u32,
    pub quiet_s: f32,
}

pub fn video_score(v: &Video, trace: &ChainTrace) -> VideoScore {
    let (start, end) = (v.t.first().copied().unwrap_or(0.0), v.t.last().copied().unwrap_or(0.0));
    let o = fall_outcome(&trace.alarms, start, end, v.fall_t());
    VideoScore {
        caught_alarm: o.detected_after_s.is_some(),
        caught_floor_state: crate::fall::score(&trace.states, v.fall_t()).time_to_detect_s.is_some(),
        false_alarms: o.false_alarms,
        quiet_s: o.quiet_s,
    }
}

/// One chain arm's counts over a set's scored videos (RV.3 C-3 and C-4, kneeling apart).
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChainCounts {
    /// Fall videos scored, and those whose fall alarm, or floor-state start, came in the window (C-3).
    pub falls_scored: u32,
    pub caught_alarm: u32,
    pub caught_floor_state: u32,
    /// Activity videos scored, and those with a fall alarm (C-4's B0 check).
    pub activity_scored: u32,
    pub activity_alarmed: u32,
    /// Fall alarms on C-4's footage, the activity videos and the fall videos
    /// up to EARLY_S before their first on-the-floor frame, and its length, s.
    pub false_alarms: u32,
    pub footage_s: f64,
    /// Kneeling videos scored, those with a fall alarm, their alarms and their length, s: reported apart.
    pub kneeling_scored: u32,
    pub kneeling_alarmed: u32,
    pub kneeling_alarms: u32,
    pub kneeling_s: f64,
}

/// The counts over the scored videos among `videos`, each with its score.
pub fn chain_counts<'a>(videos: impl IntoIterator<Item = (&'a Video, &'a VideoScore)>) -> ChainCounts {
    let mut c = ChainCounts::default();
    for (v, s) in videos.into_iter().filter(|(v, _)| v.not_scored().is_none()) {
        let alarmed = (s.false_alarms > 0) as u32;
        match v.info().kind {
            Kind::Fall => {
                c.falls_scored += 1;
                c.caught_alarm += s.caught_alarm as u32;
                c.caught_floor_state += s.caught_floor_state as u32;
            }
            Kind::Activity => {
                c.activity_scored += 1;
                c.activity_alarmed += alarmed;
            }
            Kind::Kneeling => {
                c.kneeling_scored += 1;
                c.kneeling_alarmed += alarmed;
                c.kneeling_alarms += s.false_alarms;
                c.kneeling_s += s.quiet_s as f64;
                continue;
            }
        }
        c.false_alarms += s.false_alarms;
        c.footage_s += s.quiet_s as f64;
    }
    c
}

/// An arm's frame counts on a video's scored frames that `keep` keeps; `answers` holds its answer on each frame.
pub fn frame_counts(v: &Video, answers: &[bool], keep: impl Fn(usize) -> bool) -> Counts {
    let mut c = Counts::default();
    for (k, (&said, &label)) in answers.iter().zip(&v.label).enumerate() {
        if label != 0 && keep(k) {
            c.add(said, label == 1);
        }
    }
    c
}

/// One Counts per subject, merged over its videos, in subject order: the
/// unit of RV.3's bootstrap. Every subject of `videos` has one, even with
/// nothing to count.
pub fn per_subject<'a>(videos: impl IntoIterator<Item = (&'a Video, Counts)>) -> Vec<Counts> {
    let mut by: BTreeMap<&str, Counts> = BTreeMap::new();
    for (v, c) in videos {
        by.entry(v.info().subject.as_str()).or_default().merge(&c);
    }
    by.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_are_timed_against_the_first_lying_frame() {
        let o = fall_outcome(&[2.0, 10.4, 30.0], 0.0, 40.0, Some(10.0));
        assert!((o.detected_after_s.unwrap() - 0.4).abs() < 1e-5);
        assert_eq!(o.false_alarms, 1);
        assert!((o.quiet_s - 9.0).abs() < 1e-6);
        // An alarm just before the floor (within EARLY_S) is the fall's, not a false one.
        let o = fall_outcome(&[9.5], 0.0, 40.0, Some(10.0));
        assert_eq!((o.detected_after_s, o.false_alarms), (Some(0.0), 0));
        // Too late: missed, and not a false alarm either.
        assert_eq!(fall_outcome(&[41.0], 0.0, 60.0, Some(10.0)).detected_after_s, None);
        let o = fall_outcome(&[3.0, 7.0], 1.0, 21.0, None);
        assert_eq!((o.false_alarms, o.quiet_s), (2, 20.0));
    }

    #[test]
    fn rule_ceiling_reads_true_joints_and_boxes() {
        use crate::labels::{MAX_PEOPLE, NO_INSTANCE};
        use vigil_perception::spec::{CAMERA_H, CAMERA_W};
        let px = CAMERA_W * CAMERA_H;
        let [ls, rs, lh, rh] = Skeleton::Vigil14.torso();
        // Frame 0: one person lying on the floor (horizontal torso, wide box).
        // Frame 1: one person standing (vertical torso, tall box), and one with no pixel (unseen).
        let meta = "{\"people\":[{\"posture\":\"LyingOnFloor\"}]}\n{\"people\":[{\"posture\":\"Standing\"},{\"posture\":\"LyingOnFloor\"}]}\n";
        let mut kp = vec![0f32; 2 * MAX_PEOPLE * 42];
        let mut set = |f: usize, k: usize, j: usize, u: f32, v: f32| {
            let o = f * MAX_PEOPLE * 42 + k * 42 + j * 3;
            kp[o..o + 3].copy_from_slice(&[u, v, 1.0]);
        };
        for (j, u, v) in [(ls, 100.0, 50.0), (rs, 100.0, 54.0), (lh, 140.0, 50.0), (rh, 140.0, 54.0)] {
            set(0, 0, j, u, v);
        }
        for (j, u, v) in [(ls, 100.0, 50.0), (rs, 104.0, 50.0), (lh, 100.0, 90.0), (rh, 104.0, 90.0)] {
            set(1, 0, j, u, v);
        }
        for (j, u, v) in [(ls, 10.0, 10.0), (rs, 10.0, 12.0), (lh, 40.0, 10.0), (rh, 40.0, 12.0)] {
            set(1, 1, j, u, v);
        }
        let mut inst = vec![NO_INSTANCE; 2 * px];
        for y in 40..60 {
            for x in 90..160 {
                inst[y * CAMERA_W + x] = 0;
            }
        }
        for y in 40..120 {
            for x in 95..110 {
                inst[px + y * CAMERA_W + x] = 0;
            }
        }
        let (c, by) = rule_ceiling(meta, &kp, &inst).unwrap();
        // Frame 1's lying person is unseen (no pixel): the frame is a miss, not a detection.
        assert_eq!(c, Counts { tp: 1, fp: 0, fn_: 1, tn: 0 });
        assert_eq!(by["LyingOnFloor"], (2, 1));
        assert_eq!(by["Standing"], (1, 0));
        assert!(rule_ceiling(meta, &kp[..10], &inst).is_err());
    }

    #[test]
    fn the_rule_chain_raises_one_alarm_per_fall() {
        let mut c = RuleChain::default();
        let step = 1.0 / (FPS / STEP as f32);
        for k in 0..20 {
            c.step(k as f32 * step, false, 0.9);
        }
        assert!(c.care.alarms.is_empty(), "upright: no alarm");
        for k in 20..60 {
            c.step(k as f32 * step, true, 0.9);
        }
        assert_eq!(c.care.alarms.len(), 1, "one fall, one alarm: {:?}", c.care.alarms);
        assert!(c.care.alarms[0] >= 20.0 * step, "not before the floor");
    }

    fn r4(x: f64) -> String {
        format!("{x:.4}")
    }

    /// The pre-registration's section 5 tables, recomputed.
    #[test]
    fn sample_size_tables_match_the_preregistration() {
        let falls: Vec<_> = (0..3).map(|k| falls_needed(k, SENSITIVITY_BOUND, ALPHA)).collect();
        assert_eq!(falls, [14, 22, 30]);
        let at_n: Vec<_> = (0..3).map(|k| r4(binomial_lower(falls[k] - k as u32, falls[k], ALPHA))).collect();
        assert_eq!(at_n, ["0.8074", "0.8019", "0.8047"]);
        let at_n_less: Vec<_> =
            (0..3).map(|k| r4(binomial_lower(falls[k] - 1 - k as u32, falls[k] - 1, ALPHA))).collect();
        assert_eq!(at_n_less, ["0.7942", "0.7933", "0.7984"]);
        let two_sided: Vec<_> = (0..3).map(|k| falls_needed(k, SENSITIVITY_BOUND, ALPHA / 2.0)).collect();
        assert_eq!(two_sided, [17, 26, 34]);

        let mu: Vec<_> = (0..3).map(|k| r4(poisson_upper_mean(k, ALPHA))).collect();
        assert_eq!(mu, ["2.9957", "4.7439", "6.2958"]);
        let hours: Vec<_> = (0..3).map(|k| format!("{:.1}", hours_needed(k, FALSE_ALARMS_PER_H, ALPHA))).collect();
        assert_eq!(hours, ["30.0", "47.4", "63.0"]);
        let hours2: Vec<_> =
            (0..3).map(|k| format!("{:.1}", hours_needed(k, FALSE_ALARMS_PER_H, ALPHA / 2.0))).collect();
        assert_eq!(hours2, ["36.9", "55.7", "72.2"]);
    }

    /// The same numbers appear in the committed document (one source: this code).
    #[test]
    fn the_document_quotes_these_numbers() {
        let doc = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../docs/results/perception_realdata_preregistration.md");
        let text = std::fs::read_to_string(&doc).expect("pre-registration document");
        for row in [
            "| 0 | 14 | 0.8074 | 0.7942 | 17 |",
            "| 1 | 22 | 0.8019 | 0.7933 | 26 |",
            "| 2 | 30 | 0.8047 | 0.7984 | 34 |",
            "| 0 | 2.9957 (\"rule of three\") | 30.0 h | 36.9 h |",
            "| 1 | 4.7439 | 47.4 h | 55.7 h |",
            "| 2 | 6.2958 | 63.0 h | 72.2 h |",
        ] {
            assert!(text.contains(row), "the document lacks the row {row}");
        }
    }

    #[test]
    fn bounds_match_their_closed_forms() {
        // n of n: P(X = n) = p^n = alpha.
        for n in [1u32, 5, 14, 40] {
            assert!((binomial_lower(n, n, ALPHA) - ALPHA.powf(1.0 / n as f64)).abs() < 1e-9);
        }
        assert_eq!(binomial_lower(0, 10, ALPHA), 0.0);
        assert!((poisson_upper_mean(0, ALPHA) + ALPHA.ln()).abs() < 1e-9);
        // The bound is where the tail equals alpha.
        let p = binomial_lower(28, 30, ALPHA);
        assert!((binomial_upper_tail(30, p, 28) - ALPHA).abs() < 1e-9);
        let mu = poisson_upper_mean(2, ALPHA);
        assert!((poisson_cdf(2, mu) - ALPHA).abs() < 1e-9);
        assert!((false_alarm_rate_upper(0, 29.957, ALPHA) - 0.1).abs() < 1e-4);
    }

    #[test]
    fn f1_and_bootstrap() {
        let mut c = Counts::default();
        c.add(true, true);
        c.add(true, false);
        c.add(false, true);
        c.add(false, false);
        assert_eq!(c, Counts { tp: 1, fp: 1, fn_: 1, tn: 1 });
        assert!((c.f1() - 0.5).abs() < 1e-12);
        assert_eq!(Counts { tp: 0, fp: 0, fn_: 0, tn: 9 }.f1(), 0.0);

        let seqs: Vec<Counts> = (0..30).map(|i| Counts { tp: 5 + i % 3, fp: 2, fn_: 1 + i % 2, tn: 10 }).collect();
        let (point, lower) = bootstrap_f1(&seqs, RESAMPLES, 7);
        assert!(lower <= point && lower > 0.0);
        assert_eq!(bootstrap_f1(&seqs, RESAMPLES, 7), (point, lower), "seeded: the same every run");

        // An arm against itself: exactly zero, at every resample.
        assert_eq!(paired_f1_difference(&seqs, &seqs, RESAMPLES, 7), (0.0, 0.0, 0.0));
        // A better arm on every sequence: the lower bound is above zero.
        let better: Vec<Counts> = seqs.iter().map(|c| Counts { fp: 0, fn_: 0, ..*c }).collect();
        let (d, lo, hi) = paired_f1_difference(&better, &seqs, RESAMPLES, 7);
        assert!(d > 0.0 && lo > 0.0 && hi >= lo);
    }

    /// A person whose torso joints are at the given mid-shoulder and mid-hip
    /// points (low, logit-like confidences: rule R does not read them), or
    /// absent. Every other joint is reported, at the origin.
    fn person(score: f32, bbox: [f32; 4], torso: Option<([f32; 2], [f32; 2])>, skeleton: Skeleton, n: usize) -> Person2d {
        let mut keypoints = vec![Some([0.0, 0.0, -3.0]); n];
        let [ls, rs, lh, rh] = skeleton.torso();
        match torso {
            Some((shoulders, hips)) => {
                keypoints[ls] = Some([shoulders[0] - 5.0, shoulders[1], -1.0]);
                keypoints[rs] = Some([shoulders[0] + 5.0, shoulders[1], 0.1]);
                keypoints[lh] = Some([hips[0] - 4.0, hips[1], 7.5]);
                keypoints[rh] = Some([hips[0] + 4.0, hips[1], 0.2]);
            }
            None => keypoints[lh] = None,
        }
        Person2d { score, bbox, keypoints }
    }

    #[test]
    fn arm_lines_parse() {
        let line = r#"{"i": 3, "ms": 12.5, "people": [
            {"score": 0.9, "bbox": [1, 2, 3, 4], "keypoints": [null, [5.0, 6.0, -0.5]]},
            {"score": 0.2, "bbox": [0, 0, 9, 9], "keypoints": null}]}"#;
        let f: ArmFrame = serde_json::from_str(line).unwrap();
        assert_eq!((f.i, f.people.len()), (3, 2));
        assert_eq!(f.people[0].keypoints, vec![None, Some([5.0, 6.0, -0.5])]);
        assert!(f.people[1].keypoints.is_empty());
    }

    #[test]
    fn rule_r_reads_the_torso_then_the_box() {
        for (sk, n) in [(Skeleton::Coco17, 17), (Skeleton::MediaPipe33, 33), (Skeleton::Vigil14, 14)] {
            let upright = person(0.9, [0.0, 0.0, 40.0, 120.0], Some(([20.0, 20.0], [22.0, 60.0])), sk, n);
            assert!(!rule_r(&[upright.clone()], sk), "{sk:?}: upright torso");
            let lying = person(0.9, [0.0, 0.0, 120.0, 40.0], Some(([20.0, 20.0], [60.0, 24.0])), sk, n);
            assert!(rule_r(&[lying.clone()], sk), "{sk:?}: horizontal torso");
            // Upside down (head towards the image bottom) is still upright.
            let inverted = person(0.9, [0.0, 0.0, 40.0, 120.0], Some(([22.0, 60.0], [20.0, 20.0])), sk, n);
            assert!(!rule_r(&[inverted], sk), "{sk:?}: inverted torso");
            // No torso: the box decides.
            assert!(rule_r(&[person(0.9, [0.0, 0.0, 120.0, 40.0], None, sk, n)], sk));
            assert!(!rule_r(&[person(0.9, [0.0, 0.0, 40.0, 120.0], None, sk, n)], sk));
            // The highest-scoring person decides; low scores are ignored.
            assert!(!rule_r(&[Person2d { score: 0.6, ..lying.clone() }, Person2d { score: 0.8, ..upright.clone() }], sk));
            assert!(!rule_r(&[Person2d { score: 0.4, ..lying.clone() }], sk));
            assert!(!rule_r(&[], sk));
            // Equal scores (VigilNet's people, MediaPipe's pose): the larger box decides.
            let small_lying = Person2d { bbox: [0.0, 0.0, 12.0, 4.0], ..lying.clone() };
            assert!(!rule_r(&[small_lying.clone(), upright.clone()], sk));
            assert!(!rule_r(&[upright.clone(), small_lying], sk));
            // No keypoints run on the person (P1's lower boxes): the box decides.
            assert!(rule_r(&[Person2d { keypoints: vec![], ..lying.clone() }], sk));
        }
        // Either side of 60° from vertical (the box is tall, so only the torso decides).
        let a = TORSO_FLOOR_DEG.to_radians();
        let at = |dx: f32| {
            let hips = [100.0 * a.sin() + dx, 100.0 * a.cos()];
            person(0.9, [0.0, 0.0, 40.0, 120.0], Some(([0.0, 0.0], hips)), Skeleton::Coco17, 17)
        };
        assert!(!rule_r(&[at(-0.5)], Skeleton::Coco17));
        assert!(rule_r(&[at(0.5)], Skeleton::Coco17));
    }

    #[test]
    fn vigil_torso_indices_follow_the_spec() {
        assert_eq!(Skeleton::Vigil14.torso(), [2, 3, 8, 9]);
    }

    #[test]
    fn ticks_step_on_the_nearest_frame_once() {
        let t23: Vec<f64> = (0..=23).map(|k| k as f64 / 23.0).collect();
        assert_eq!(tick_steps(&t23), [0, 5, 9, 14, 18, 23]);
        // Frames 1 and 2 lie exactly as far either side of the 0.2 s tick.
        assert_eq!(tick_steps(&[0.0, 0.2 - 0.03125, 0.2 + 0.03125, 0.4]), [0, 1, 3], "a tie goes to the earlier frame");
        assert_eq!(tick_steps(&[0.0, 0.5, 1.0]), [0, 1, 2], "a frame nearest two ticks steps once");
        assert_eq!(tick_steps(&[-0.5, -0.15, 0.05, 0.25]), [2, 3], "frames before t = 0 never step");
        let fifths: Vec<f64> = (0..=6).map(|k| k as f64 / 5.0).collect();
        assert!(6.0 * TICK_S > fifths[6], "6 · 0.2 rounds past 6 / 5");
        assert_eq!(tick_steps(&fifths), [0, 1, 2, 3, 4, 5, 6], "the last frame still steps");
        assert!(tick_steps(&[]).is_empty());
    }

    #[test]
    fn fractions_of_the_videos_scored_round_up() {
        let got: Vec<u64> = [(20, 3, 4), (19, 3, 4), (30, 1, 2), (24, 1, 2), (16, 1, 2), (15, 1, 2), (0, 1, 2)].iter().map(|&(of, n, d)| fraction_up(of, n, d)).collect();
        // RV.3's bracketed counts: 15 of 20, 15 of 30, 12 of 24, 8 of 16.
        assert_eq!(got, [15, 15, 15, 12, 8, 8, 0]);
    }

    #[test]
    fn the_frame_rule_counts_floor_postures_at_half_confidence() {
        use vigil_contract::PerceivedPosture as P;
        use vigil_perception::decode::{PersonDetection, Region};
        let person = |posture, c| PersonDetection { region: Region { cells: vec![], bbox_px: [0.0; 4], centroid_px: [0.0; 2] }, posture, posture_confidence: c, keypoints: vec![] };
        assert_eq!(frame_rule(&[]), (false, 0.0));
        assert_eq!(frame_rule(&[person(P::LyingOnFloor, 0.49), person(P::Standing, 0.9)]), (false, 0.0));
        let three = [person(P::SittingOnFloor, 0.5), person(P::LyingOnFloor, 0.7), person(P::Standing, 0.95)];
        assert_eq!(frame_rule(&three), (true, 0.7), "the largest confidence of the people it counts");
    }

    /// One CAUCAFall video's rows ("subject/folder"), n frames at `fps` from
    /// t = 0, frame k labelled `label(k)`, ir and colour frames in turn.
    fn video_rows(seq: &str, kind: Kind, n: usize, fps: f64, label: impl Fn(usize) -> i32, first_floor_t: Option<f64>) -> Vec<CaucaRow> {
        let (subject, activity) = seq.split_once('/').unwrap();
        (0..n)
            .map(|k| CaucaRow {
                subject: subject.into(),
                sequence: seq.into(),
                activity: activity.into(),
                kind,
                frame: k as u64,
                t: k as f64 / fps,
                label: label(k),
                scored: label(k) != 0,
                first_floor_t,
                lighting: if k % 2 == 0 { Lighting::Ir } else { Lighting::Colour },
            })
            .collect()
    }

    #[test]
    fn caucafall_rows_become_videos_and_bad_rows_are_refused() {
        let mut rows = video_rows("subject-02/Walk", Kind::Activity, 24, 23.0, |_| -1, None);
        rows.extend(video_rows("subject-02/Fall back", Kind::Fall, 46, 23.0, |k| if k >= 23 { 1 } else { -1 }, Some(1.0)));
        let v = caucafall_videos(&rows).unwrap();
        assert_eq!(v.iter().map(|v| v.sequence.as_str()).collect::<Vec<_>>(), ["subject-02/Fall back", "subject-02/Walk"]);
        assert_eq!((v[0].idx[0], v[1].idx.clone()), (24, (0..24).collect::<Vec<_>>()));
        assert_eq!(v[1].steps, [0, 5, 9, 14, 18, 23]);
        assert_eq!((v[0].info().kind, v[0].fall_t(), v[0].info().lighting[1]), (Kind::Fall, Some(1.0), Lighting::Colour));
        let refused = |rows: Vec<CaucaRow>, what: &str| {
            let e = caucafall_videos(&rows).unwrap_err();
            assert!(e.contains(what), "{e}");
        };
        let mut bad = rows.clone();
        (bad[3].label, bad[3].scored) = (2, true);
        refused(bad, "label 2");
        let mut bad = rows.clone();
        bad[3].scored = false;
        refused(bad, "label -1 with scored false");
        let mut bad = rows.clone();
        bad[5].t = bad[4].t;
        refused(bad, "do not rise");
        let mut bad = rows.clone();
        bad[30].kind = Kind::Kneeling;
        refused(bad, "differ");
        let mut bad = rows.clone();
        bad[..24].iter_mut().for_each(|r| r.first_floor_t = Some(0.5));
        refused(bad, "only a fall video");
        // first_floor_t is written on every row, null when none; the battery's keys pass.
        let row = r#"{"subject": "subject-02", "sequence": "subject-02/Walk", "activity": "Walk", "kind": "activity", "frame": 0, "t": 0.0, "label": -1, "scored": true, "lighting": "ir""#;
        assert!(serde_json::from_str::<CaucaRow>(&format!("{row}}}")).is_err());
        let full = format!("{row}, \"first_floor_t\": null, \"boxes\": [[1, 2, 3, 4]], \"raw_label\": \"1\"}}");
        assert_eq!(serde_json::from_str::<CaucaRow>(&full).unwrap().first_floor_t, None);
    }

    #[test]
    fn a_video_is_scored_by_rv_2_1_s_rules() {
        let rows = [
            video_rows("subject-02/Walk", Kind::Activity, 5, 23.0, |_| 0, None),
            video_rows("subject-02/Fall left", Kind::Fall, 5, 23.0, |_| -1, None),
            video_rows("subject-02/Kneel", Kind::Kneeling, 5, 23.0, |_| 0, None),
            video_rows("subject-02/Fall back", Kind::Fall, 5, 23.0, |k| if k > 2 { 1 } else { -1 }, Some(3.0 / 23.0)),
            video_rows("subject-02/Fall sitting", Kind::Fall, 5, 23.0, |_| 0, None),
        ]
        .concat();
        let rules: Vec<_> = caucafall_videos(&rows).unwrap().iter().map(|v| (v.sequence.clone(), v.not_scored())).collect();
        let want = [("Fall back", None), ("Fall left", Some(NO_FIRST_FLOOR)), ("Fall sitting", Some(NO_SCORED_FRAME)), ("Kneel", Some(NO_SCORED_FRAME)), ("Walk", Some(NO_SCORED_FRAME))];
        assert_eq!(rules, want.map(|(f, r)| (format!("subject-02/{f}"), r)));
    }

    #[test]
    fn the_label_arms_through_the_chain_catch_and_alarm_as_rv_3_counts() {
        let rows = [
            video_rows("subject-02/Fall back", Kind::Fall, 23 * 8, 23.0, |k| if k >= 69 { 1 } else { -1 }, Some(3.0)),
            video_rows("subject-02/Walk", Kind::Activity, 23 * 6, 23.0, |_| -1, None),
            // 0.61 s: the floor state needs three steps, then the alarm 0.5 s more.
            video_rows("subject-05/Hop", Kind::Activity, 15, 23.0, |_| -1, None),
            video_rows("subject-05/Kneel", Kind::Kneeling, 23 * 4, 23.0, |k| if k > 46 { 1 } else { -1 }, None),
        ]
        .concat();
        let videos = caucafall_videos(&rows).unwrap();
        let scores = |answer: &dyn Fn(&Video, usize) -> (bool, f32)| videos.iter().map(|v| video_score(v, &chain_trace(v, |k| answer(v, k)))).collect::<Vec<_>>();
        let oracle = scores(&|v, k| (v.label[k] == 1, (v.label[k] == 1) as u8 as f32));
        let b0 = scores(&|_, _| (true, 1.0));
        assert!(oracle[0].caught_alarm && oracle[0].caught_floor_state, "{oracle:?}");
        assert_eq!(oracle[0].false_alarms, 0);
        assert!((oracle[0].quiet_s - 2.0).abs() < 1e-5, "the fall video's footage ends EARLY_S before the floor");
        assert!(!b0[0].caught_alarm && !b0[0].caught_floor_state && b0[0].false_alarms == 1, "B0's alarm before the window is a false one: {b0:?}");
        assert_eq!(b0[2].false_alarms, 0, "too short to alarm");
        let cb = chain_counts(videos.iter().zip(&b0));
        assert_eq!((cb.falls_scored, cb.activity_scored, cb.activity_alarmed, cb.kneeling_scored, cb.kneeling_alarmed), (1, 2, 1, 1, 1));
        assert_eq!(cb.false_alarms, 2, "the fall video's early alarm and the walk's");
        assert!((cb.footage_s - (2.0 + 137.0 / 23.0 + 14.0 / 23.0)).abs() < 1e-4, "{cb:?}");
        let co = chain_counts(videos.iter().zip(&oracle));
        assert_eq!((co.caught_alarm, co.caught_floor_state, co.false_alarms, co.activity_alarmed, co.kneeling_alarmed), (1, 1, 0, 0, 1));
        // One Counts per subject; a frame filter (the ir frames) applies within each video.
        let always: Vec<Counts> = videos.iter().map(|v| frame_counts(v, &vec![true; v.idx.len()], |_| true)).collect();
        let subjects = per_subject(videos.iter().zip(always));
        assert_eq!(subjects, [Counts { tp: 115, fp: 207, fn_: 0, tn: 0 }, Counts { tp: 45, fp: 62, fn_: 0, tn: 0 }]);
        let walk = &videos[1];
        let ir = frame_counts(walk, &vec![true; walk.idx.len()], |k| walk.info().lighting[k] == Lighting::Ir);
        assert_eq!(ir, Counts { tp: 0, fp: 69, fn_: 0, tn: 0 });
    }

    #[test]
    fn urfall_videos_keep_every_sixth_frame_at_30_fps() {
        let row = |s: &str, frame: u32, label: i32| IndexRow { sequence: s.into(), frame, label };
        let mut index: Vec<IndexRow> = (0..8).map(|k| row("fall-02", k, if k >= 5 { 1 } else { -1 })).collect();
        index.extend((0..6).map(|k| row("fall-01", k, -1)));
        let v = urfall_videos(&index);
        assert_eq!((v[0].sequence.as_str(), v[0].idx.clone(), v[0].steps.clone()), ("fall-01", (8..14).collect::<Vec<_>>(), vec![0]));
        assert_eq!((v[1].steps.clone(), v[1].t[3], v[1].fall_t()), (vec![0, 6], 3.0 / FPS, Some(5.0 / FPS)));
        assert_eq!(v[1].step_mask(), [true, false, false, false, false, false, true, false]);
    }
}
