//! Respiration of an older adult, breath by breath.
//!
//! Physics level: kinematic surface model of the chest and abdomen wall
//! (the airflow itself is not simulated). Every breath has its own period,
//! inspiratory fraction and depth, drawn with the breath-to-breath
//! variability measured in healthy adults. Sleep changes depth, rate and
//! variability by stage. The breathing events of older sleepers are point
//! processes: apnoeas and hypopnoeas (an obstructive event keeps a
//! paradoxical chest/abdomen effort, a central one is still), sighs
//! (sometimes followed by a pause), coughs, the breathing of speech, and
//! body movements on arousal. The truth record keeps every breath and every
//! event, so a reference rate is the exact number of breaths in a window.
//!
//! Sources. [P] published value, [S] standard, [D] our decision, [M] to be
//! measured (docs/PLAN.md G4: belts on real residents).
//! - Awake resting rate: the NEWS2 normal band is 12–20 /min (Royal College
//!   of Physicians, National Early Warning Score 2, 2017) [S]. Each
//!   resident's rate is drawn inside it [D].
//! - Breath-to-breath coefficient of variation, awake: rate 20.8 ± 11.5 %,
//!   tidal volume 33 ± 14.9 %, Ti/Ttot 17.9 ± 6.5 %, larger in subjects aged
//!   60–81 (Tobin et al., J Appl Physiol 1988;65:309, PMID 3403474) [P].
//!   Each resident's CVs are drawn from those means and SDs [D].
//! - Variability is lower in deep sleep and higher in REM (Mador & Tobin,
//!   Am Rev Respir Dis 1991;144:481, PMID 1892283); the stage factors are [D].
//! - Sleep: minute ventilation 7.66 l/min awake, 7.18 NREM, 6.46 REM; REM
//!   tidal volume 73 % of awake; breathing more rapid and shallow in every
//!   stage (Douglas et al., Thorax 1982;37:840, PMID 7164002) [P]. REM rate
//!   factor = 6.46 / 7.66 / 0.73 = 1.155 [P derived]; NREM rate factor 1.05
//!   [D], so NREM depth = 7.18 / 7.66 / 1.05 = 0.893 [P derived from D].
//! - Apnoea–hypopnoea index at age ≥ 60: median 21.1 /h (IQR 9.4–35.6) in
//!   men, 10.8 /h (5.5–20.0) in women (HypnoLaus, Heinzer et al., Lancet
//!   Respir Med 2015;3:310, PMID 25682233) [P]. Drawn per resident from a
//!   log-normal with that median and IQR [D].
//! - Event definitions: apnoeas and hypopnoeas last at least 10 s, and a
//!   hypopnoea reduces flow by at least 30 % (AASM Manual for the Scoring of
//!   Sleep and Associated Events) [S]. Durations, depths and the obstructive
//!   share inside those definitions are [D].
//! - Sighs in sleep: 1.66 /h on average, 1–25 a night between subjects, at
//!   least twice the tidal volume, a larger inspiratory fraction, sometimes
//!   followed by a central apnoea (Perez-Padilla et al., Sleep 1983;6:234,
//!   PMID 6622880) [P].
//! - Chest excursion 5 mm peak to peak awake and supine, abdomen 0.6 of the
//!   chest [M]. The validation (vigil-vitals-lab) sweeps both.
//! - Position: thoracic motion is larger and abdominal motion smaller when
//!   sitting than supine (Kaneko & Horie, Respir Care 2012;57:1442,
//!   PMID 22348414) [P direction]; the factors are [D].

use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use rand_distr::{Distribution, LogNormal, Normal};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sex {
    Female,
    Male,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SleepStage {
    N1,
    N2,
    N3,
    Rem,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum Activity {
    Awake,
    Talking,
    Asleep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum BodyPosition {
    Supine,
    LeftLateral,
    RightLateral,
    Prone,
    Seated,
    Upright,
}

/// What the person is doing now, as the behaviour model sets it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct RespContext {
    pub activity: Activity,
    pub position: BodyPosition,
    /// The behaviour's mean awake rate (e.g. raised after a fall), breaths
    /// per minute; `None` keeps the resident's own resting rate.
    pub target_rate_bpm: Option<f64>,
}

impl Default for RespContext {
    fn default() -> Self {
        RespContext { activity: Activity::Awake, position: BodyPosition::Supine, target_rate_bpm: None }
    }
}

/// One person's respiration traits.
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct RespirationProfile {
    /// Resting awake rate, breaths per minute (inside NEWS2 12–20 [S]).
    pub awake_rate_bpm: f64,
    /// Chest excursion along its surface normal, awake supine, peak to peak, m [M].
    pub excursion_m: f64,
    /// Abdomen excursion relative to the chest, supine [M].
    pub abdomen_ratio: f64,
    /// Breath-to-breath coefficients of variation, awake (Tobin 1988) [P].
    pub rate_cv: f64,
    pub depth_cv: f64,
    pub ti_ttot_cv: f64,
    /// Mean inspiratory fraction of a breath [D].
    pub ti_ttot: f64,
    /// Apnoea–hypopnoea index, events per hour of sleep (HypnoLaus) [P].
    pub ahi_per_h: f64,
    /// Share of events that are obstructive (effort continues) [D].
    pub obstructive_share: f64,
    /// Share of events that are apnoeas rather than hypopnoeas [D].
    pub apnoea_share: f64,
    /// Sighs per hour asleep (Perez-Padilla 1983) and awake [D].
    pub sighs_per_h_asleep: f64,
    pub sighs_per_h_awake: f64,
    /// Coughs per hour awake and asleep [D]; 0 for a resident without a cough.
    pub coughs_per_h_awake: f64,
    pub coughs_per_h_asleep: f64,
    /// Body movements per hour asleep, outside events [D].
    pub movements_per_h_asleep: f64,
}

impl RespirationProfile {
    /// One mid-range person without sleep-disordered breathing (regression set).
    pub fn reference() -> Self {
        RespirationProfile {
            awake_rate_bpm: 15.0,
            excursion_m: 0.005,
            abdomen_ratio: 0.6,
            rate_cv: 0.208,
            depth_cv: 0.33,
            ti_ttot_cv: 0.179,
            ti_ttot: 0.40,
            ahi_per_h: 0.0,
            obstructive_share: 0.9,
            apnoea_share: 0.3,
            sighs_per_h_asleep: 1.66,
            sighs_per_h_awake: 6.0,
            coughs_per_h_awake: 0.0,
            coughs_per_h_asleep: 0.0,
            movements_per_h_asleep: 2.0,
        }
    }

    /// A resident aged 60 or more, drawn from the published distributions.
    pub fn sample(seed: u64, sex: Sex) -> Self {
        Self::sample_population(seed, Some(sex))
    }

    /// As [`RespirationProfile::sample`]; with `sex` unknown the AHI comes from
    /// the pooled HypnoLaus age ≥ 60 figures: median 14.3 /h, IQR 7.0–27.2 [P].
    pub fn sample_population(seed: u64, sex: Option<Sex>) -> Self {
        let mut rng = ChaCha8Rng::seed_from_u64(seed ^ 0x7265_7370_6972_6174);
        // Resting rate: centred in the NEWS2 band, 95 % inside it [D].
        let rate = Normal::new(16.0f64, 2.0).unwrap().sample(&mut rng).clamp(12.0, 20.0);
        // Breath-to-breath CVs: Tobin 1988 means and between-subject SDs [P].
        let rate_cv = Normal::new(0.208f64, 0.115).unwrap().sample(&mut rng).clamp(0.06, 0.45);
        let depth_cv = Normal::new(0.33f64, 0.149).unwrap().sample(&mut rng).clamp(0.10, 0.60);
        let ti_cv = Normal::new(0.179f64, 0.065).unwrap().sample(&mut rng).clamp(0.05, 0.35);
        // AHI: log-normal through the HypnoLaus age ≥ 60 median and IQR [P, D].
        let (median, q1, q3): (f64, f64, f64) = match sex {
            Some(Sex::Male) => (21.1, 9.4, 35.6),
            Some(Sex::Female) => (10.8, 5.5, 20.0),
            None => (14.3, 7.0, 27.2),
        };
        let sigma = (q3 / q1).ln() / (2.0 * 0.674_49);
        let ahi = LogNormal::new(f64::ln(median), sigma).unwrap().sample(&mut rng).min(90.0);
        // Excursion: 5 mm [M] with a between-person spread [D].
        let excursion = 0.005 * LogNormal::new(0.0, 0.3).unwrap().sample(&mut rng);
        // Sighs asleep: mean 1.66 /h, 1–25 a night between subjects (Perez-Padilla) [P]:
        // a log-normal with that mean and a spread covering the range [D].
        let s = 0.8;
        let sighs = 1.66 * LogNormal::new(-s * s / 2.0, s).unwrap().sample(&mut rng);
        RespirationProfile {
            awake_rate_bpm: rate,
            excursion_m: excursion,
            abdomen_ratio: 0.6,
            rate_cv,
            depth_cv,
            ti_ttot_cv: ti_cv,
            ti_ttot: 0.40,
            ahi_per_h: ahi,
            obstructive_share: 0.9,
            apnoea_share: 0.3,
            sighs_per_h_asleep: sighs,
            sighs_per_h_awake: 6.0,
            coughs_per_h_awake: 0.0,
            coughs_per_h_asleep: 0.0,
            movements_per_h_asleep: 2.0,
        }
    }
}

/// Kinds of record in the truth log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum RespEventKind {
    ObstructiveApnoea,
    CentralApnoea,
    ObstructiveHypopnoea,
    CentralHypopnoea,
    Sigh,
    PostSighPause,
    Cough,
    Movement,
    Speech,
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct RespEvent {
    pub kind: RespEventKind,
    pub t0: f64,
    pub t1: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[derive(serde::Serialize, serde::Deserialize)]
enum Shape {
    /// Tidal breath (normal, sigh, recovery, speech, hypopnoea): ventilates.
    Tidal,
    /// Obstructive effort without airflow: chest and abdomen in antiphase.
    Effort,
    /// No movement (central apnoea, post-sigh pause).
    Still,
    /// Cough: quick inspiration, forced expiration below rest, return.
    Cough,
}

#[derive(Clone, Copy, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
struct Segment {
    t0: f64,
    period: f64,
    ti: f64,
    /// Chest peak-to-peak excursion of this breath, m.
    chest: f64,
    /// Abdomen peak-to-peak excursion of this breath, m (sign: antiphase for Effort).
    abdomen: f64,
    shape: Shape,
}

impl Segment {
    fn t1(&self) -> f64 {
        self.t0 + self.period
    }
    fn ventilates(&self) -> bool {
        self.shape == Shape::Tidal
    }
    /// Normalised wall position in [0, 1] for tidal shapes at time t.
    fn wave(&self, t: f64) -> f64 {
        let x = (t - self.t0).clamp(0.0, self.period);
        if x < self.ti {
            0.5 * (1.0 - (core::f64::consts::PI * x / self.ti).cos())
        } else {
            let te = (self.period - self.ti).max(1e-6);
            0.5 * (1.0 + (core::f64::consts::PI * (x - self.ti) / te).cos())
        }
    }
    fn chest_at(&self, t: f64) -> f64 {
        match self.shape {
            Shape::Tidal => self.chest * self.wave(t),
            Shape::Effort => -0.5 * self.chest * self.wave(t),
            Shape::Still => 0.0,
            Shape::Cough => cough_wave(t - self.t0, self.period) * self.chest,
        }
    }
    fn abdomen_at(&self, t: f64, lag_s: f64) -> f64 {
        match self.shape {
            Shape::Tidal => self.abdomen * self.wave(t - lag_s),
            Shape::Effort => self.abdomen * self.wave(t),
            Shape::Still => 0.0,
            Shape::Cough => cough_wave(t - self.t0, self.period) * self.abdomen,
        }
    }
}

/// Cough wall motion in units of the breath's excursion [D]: 0.4 s inspiration to
/// 1.5, 0.25 s forced expiration to -0.5, then back to rest over the rest of the period.
fn cough_wave(x: f64, period: f64) -> f64 {
    let (ti, te) = (0.4, 0.25);
    if x <= 0.0 {
        0.0
    } else if x < ti {
        1.5 * 0.5 * (1.0 - (core::f64::consts::PI * x / ti).cos())
    } else if x < ti + te {
        let u = (x - ti) / te;
        1.5 - 2.0 * 0.5 * (1.0 - (core::f64::consts::PI * u).cos())
    } else {
        let rest = (period - ti - te).max(1e-6);
        let u = ((x - ti - te) / rest).clamp(0.0, 1.0);
        -0.5 * 0.5 * (1.0 + (core::f64::consts::PI * u).cos())
    }
}

/// Smooth random body movement along the surface normal [D]: knots every
/// 0.4 s with ±`amp_m` uniform targets, cosine-interpolated, faded in and out.
#[derive(Clone, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
struct Movement {
    t0: f64,
    t1: f64,
    knots: Vec<(f64, f64)>,
}

impl Movement {
    fn at(&self, t: f64) -> f64 {
        if t <= self.t0 || t >= self.t1 || self.knots.len() < 2 {
            return 0.0;
        }
        let i = self.knots.iter().position(|k| k.0 > t).unwrap_or(self.knots.len() - 1).max(1);
        let (ta, a) = self.knots[i - 1];
        let (tb, b) = self.knots[i];
        let u = ((t - ta) / (tb - ta).max(1e-9)).clamp(0.0, 1.0);
        let w = 0.5 * (1.0 - (core::f64::consts::PI * u).cos());
        a + (b - a) * w
    }
}

/// Sleep stage schedule from sleep onset [D]: 90-min cycles, light sleep first,
/// slow-wave sleep shrinking and REM growing over the night (direction of the
/// age trends in Ohayon et al., Sleep 2004;27:1255, PMID 15586779: little
/// slow-wave sleep and less REM in older adults).
fn stage_at(since_onset_s: f64) -> SleepStage {
    let m = since_onset_s.max(0.0) / 60.0;
    let cycle = (m / 90.0).floor();
    let x = m - cycle * 90.0;
    let n3 = (15.0 - 5.0 * cycle).max(0.0);
    let rem = (10.0 + 5.0 * cycle).min(25.0);
    if x < 5.0 && cycle == 0.0 {
        SleepStage::N1
    } else if x < 40.0 {
        SleepStage::N2
    } else if x < 40.0 + n3 {
        SleepStage::N3
    } else if x < 90.0 - rem {
        SleepStage::N2
    } else {
        SleepStage::Rem
    }
}

struct StageEffect {
    rate: f64,
    depth: f64,
    variability: f64,
    /// Event rate factor (more events in REM) [D].
    events: f64,
}

fn stage_effect(s: SleepStage) -> StageEffect {
    match s {
        SleepStage::N1 => StageEffect { rate: 1.0, depth: 0.95, variability: 1.0, events: 1.0 },
        SleepStage::N2 => StageEffect { rate: 1.05, depth: 0.893, variability: 0.7, events: 1.0 },
        SleepStage::N3 => StageEffect { rate: 1.05, depth: 0.893, variability: 0.5, events: 0.5 },
        SleepStage::Rem => StageEffect { rate: 1.155, depth: 0.73, variability: 1.3, events: 2.0 },
    }
}

/// Excursion factors for (chest, abdomen) by position [D; Kaneko 2012 direction].
fn position_effect(p: BodyPosition) -> (f64, f64) {
    match p {
        BodyPosition::Supine => (1.0, 1.0),
        BodyPosition::LeftLateral | BodyPosition::RightLateral => (0.6, 0.6),
        BodyPosition::Prone => (0.5, 0.5),
        BodyPosition::Seated | BodyPosition::Upright => (1.1, 0.7),
    }
}

/// Positional apnoea: more events supine than lateral [D].
fn position_events(p: BodyPosition) -> f64 {
    match p {
        BodyPosition::Supine => 1.5,
        BodyPosition::Prone => 1.0,
        _ => 0.6,
    }
}

/// How long the truth log is kept, seconds.
const KEEP_S: f64 = 180.0;
/// Abdomen phase lag behind the chest, in breath cycles [M].
const ABDOMEN_LAG_CYCLES: f64 = 0.05;

#[derive(Clone, Debug)]
pub struct Respiration {
    profile: RespirationProfile,
    ctx: RespContext,
    rng: ChaCha8Rng,
    segs: VecDeque<Segment>,
    movements: VecDeque<Movement>,
    events: Vec<RespEvent>,
    /// End of the generated timeline.
    horizon: f64,
    /// Sleep onset of the current sleep bout, if asleep.
    sleep_onset: Option<f64>,
    /// Remaining queued segments (event body, recovery) to emit before free breathing.
    queue: VecDeque<Segment>,
    /// Pending movement to start with the next segment (arousal).
    pending_movement: bool,
}

/// Everything a `Respiration` has become, for the simulator's checkpoint: the
/// generator's position and every queued and drawn segment, movement and event.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct RespirationState {
    profile: RespirationProfile,
    ctx: RespContext,
    rng: crate::rng_state::RngState,
    segs: VecDeque<Segment>,
    movements: VecDeque<Movement>,
    events: Vec<RespEvent>,
    horizon: f64,
    sleep_onset: Option<f64>,
    queue: VecDeque<Segment>,
    pending_movement: bool,
}

impl Respiration {
    pub fn state(&self) -> RespirationState {
        let Respiration { profile, ctx, rng, segs, movements, events, horizon, sleep_onset, queue, pending_movement } = self;
        RespirationState {
            profile: profile.clone(),
            ctx: *ctx,
            rng: crate::rng_state::RngState::of(rng),
            segs: segs.clone(),
            movements: movements.clone(),
            events: events.clone(),
            horizon: *horizon,
            sleep_onset: *sleep_onset,
            queue: queue.clone(),
            pending_movement: *pending_movement,
        }
    }

    pub fn from_state(s: RespirationState) -> Self {
        let RespirationState { profile, ctx, rng, segs, movements, events, horizon, sleep_onset, queue, pending_movement } = s;
        Respiration { profile, ctx, rng: rng.rng(), segs, movements, events, horizon, sleep_onset, queue, pending_movement }
    }

    pub fn new(profile: RespirationProfile, seed: u64) -> Self {
        Respiration {
            profile,
            ctx: RespContext::default(),
            rng: ChaCha8Rng::seed_from_u64(seed),
            segs: VecDeque::new(),
            movements: VecDeque::new(),
            events: Vec::new(),
            horizon: f64::NAN,
            sleep_onset: None,
            queue: VecDeque::new(),
            pending_movement: false,
        }
    }

    pub fn profile(&self) -> &RespirationProfile {
        &self.profile
    }

    /// Change traits (e.g. the behaviour model's excursion); applies from the next breath.
    pub fn profile_mut(&mut self) -> &mut RespirationProfile {
        &mut self.profile
    }

    pub fn context(&self) -> RespContext {
        self.ctx
    }

    /// Change what the person is doing. Takes effect from the next breath.
    pub fn set_context(&mut self, t: f64, ctx: RespContext) {
        let was_asleep = self.ctx.activity == Activity::Asleep;
        let asleep = ctx.activity == Activity::Asleep;
        if asleep && !was_asleep {
            self.sleep_onset = Some(t);
        } else if !asleep {
            self.sleep_onset = None;
        }
        self.ctx = ctx;
    }

    /// Current sleep stage, if asleep.
    pub fn stage(&self, t: f64) -> Option<SleepStage> {
        self.sleep_onset.map(|t0| stage_at(t - t0))
    }

    /// Generate the timeline up to `t` (call before querying positions near t).
    pub fn advance_to(&mut self, t: f64) {
        if self.horizon.is_nan() {
            self.horizon = t;
        }
        while self.horizon <= t + 1.0 {
            let s = self.next_segment(self.horizon);
            self.horizon = s.t1();
            self.segs.push_back(s);
        }
        while self.segs.front().is_some_and(|s| s.t1() < t - KEEP_S) {
            self.segs.pop_front();
        }
        while self.movements.front().is_some_and(|m| m.t1 < t - KEEP_S) {
            self.movements.pop_front();
        }
        let keep_from = t - KEEP_S;
        self.events.retain(|e| e.t1 >= keep_from);
    }

    fn seg_at(&self, t: f64) -> Option<&Segment> {
        // Segments are contiguous; binary search on start time.
        let i = self.segs.partition_point(|s| s.t0 <= t);
        if i == 0 {
            return None;
        }
        self.segs.get(i - 1)
    }

    fn movement_at(&self, t: f64) -> f64 {
        self.movements.iter().map(|m| m.at(t)).sum()
    }

    /// Chest wall displacement along its outward normal at time `t`, metres.
    pub fn chest_m(&self, t: f64) -> f64 {
        self.seg_at(t).map_or(0.0, |s| s.chest_at(t)) + self.movement_at(t)
    }

    /// Abdominal wall displacement along its outward normal at time `t`, metres.
    pub fn abdomen_m(&self, t: f64) -> f64 {
        let lag = self.seg_at(t).map_or(0.0, |s| ABDOMEN_LAG_CYCLES * s.period);
        self.seg_at(t).map_or(0.0, |s| s.abdomen_at(t, lag)) + 0.7 * self.movement_at(t)
    }

    /// True breathing rate over [t0, t1]: ventilating breaths in the window
    /// (fractions at the edges), per minute. Effort without airflow, pauses and
    /// coughs do not count.
    pub fn true_rate_bpm(&self, t0: f64, t1: f64) -> f64 {
        if t1 <= t0 {
            return 0.0;
        }
        let mut cycles = 0.0;
        for s in self.segs.iter().filter(|s| s.ventilates()) {
            let a = s.t0.max(t0);
            let b = s.t1().min(t1);
            if b > a {
                cycles += (b - a) / s.period;
            }
        }
        cycles * 60.0 / (t1 - t0)
    }

    /// Events that overlap [t0, t1].
    pub fn events_in(&self, t0: f64, t1: f64) -> impl Iterator<Item = &RespEvent> {
        self.events.iter().filter(move |e| e.t1 >= t0 && e.t0 <= t1)
    }

    /// True while a body movement is in progress at `t`.
    pub fn moving_at(&self, t: f64) -> bool {
        self.movements.iter().any(|m| t > m.t0 && t < m.t1)
    }

    fn lognormal_unit(&mut self, cv: f64) -> f64 {
        let s = (1.0 + cv * cv).ln().sqrt();
        LogNormal::new(-s * s / 2.0, s).unwrap().sample(&mut self.rng)
    }

    fn effects(&self, t: f64) -> (StageEffect, f64) {
        let stage = self.stage(t);
        let eff = stage.map_or(StageEffect { rate: 1.0, depth: 1.0, variability: 1.0, events: 0.0 }, stage_effect);
        (eff, position_events(self.ctx.position))
    }

    /// A tidal breath at `t0` with the current context.
    fn tidal(&mut self, t0: f64, rate_k: f64, depth_k: f64, ti_frac: Option<f64>, var_k: f64) -> Segment {
        let (eff, _) = self.effects(t0);
        let base_rate = self.ctx.target_rate_bpm.unwrap_or(self.profile.awake_rate_bpm);
        let rate = base_rate * eff.rate * rate_k;
        let v = eff.variability * var_k;
        let period = (60.0 / rate) * self.lognormal_unit(self.profile.rate_cv * v);
        let period = period.clamp(1.0, 15.0);
        let ti_mean = ti_frac.unwrap_or(self.profile.ti_ttot);
        let ti_frac = Normal::new(ti_mean, ti_mean * self.profile.ti_ttot_cv * v)
            .unwrap()
            .sample(&mut self.rng)
            .clamp(0.12, 0.65);
        let depth = self.lognormal_unit(self.profile.depth_cv * v).clamp(0.2, 3.0);
        let (pc, pa) = position_effect(self.ctx.position);
        let chest = self.profile.excursion_m * eff.depth * depth * depth_k * pc;
        Segment {
            t0,
            period,
            ti: period * ti_frac,
            chest,
            abdomen: chest * self.profile.abdomen_ratio * pa / pc,
            shape: Shape::Tidal,
        }
    }

    fn start_movement(&mut self, t0: f64, dur_s: f64, amp_m: f64) {
        let mut knots = vec![(t0, 0.0)];
        let mut t = t0;
        while t < t0 + dur_s - 0.4 {
            t += 0.4;
            knots.push((t, self.rng.gen_range(-amp_m..amp_m)));
        }
        knots.push((t0 + dur_s, 0.0));
        self.movements.push_back(Movement { t0, t1: t0 + dur_s, knots });
        self.events.push(RespEvent { kind: RespEventKind::Movement, t0, t1: t0 + dur_s });
    }

    fn next_segment(&mut self, t: f64) -> Segment {
        if self.pending_movement {
            self.pending_movement = false;
            let dur = self.rng.gen_range(2.0..6.0);
            self.start_movement(t, dur, 0.02);
        }
        if let Some(mut s) = self.queue.pop_front() {
            s.t0 = t;
            return s;
        }
        let asleep = self.ctx.activity == Activity::Asleep;
        let (eff, pos_k) = self.effects(t);
        // Each process is memoryless, so testing an arrival within this
        // breath with probability 1 - exp(-rate * dt) is exact per breath.
        let nominal = 60.0 / self.ctx.target_rate_bpm.unwrap_or(self.profile.awake_rate_bpm);
        let p = |per_h: f64| 1.0 - (-per_h * nominal / 3600.0).exp();
        if asleep && self.rng.gen::<f64>() < p(self.profile.ahi_per_h * eff.events * pos_k) {
            return self.breathing_event(t);
        }
        let sigh_rate = if asleep { self.profile.sighs_per_h_asleep } else { self.profile.sighs_per_h_awake };
        if self.rng.gen::<f64>() < p(sigh_rate) {
            return self.sigh(t);
        }
        let cough_rate = if asleep { self.profile.coughs_per_h_asleep } else { self.profile.coughs_per_h_awake };
        if self.rng.gen::<f64>() < p(cough_rate) {
            return self.cough_bout(t);
        }
        if asleep && self.rng.gen::<f64>() < p(self.profile.movements_per_h_asleep) {
            let dur = self.rng.gen_range(2.0..8.0);
            self.start_movement(t, dur, 0.015);
        }
        if self.ctx.activity == Activity::Talking {
            // Speech breathing: a quick inspiration at a clause boundary, then a long
            // expiration while speaking; deeper and much more irregular [D].
            let s = self.tidal(t, 0.8, 1.4, Some(0.15), 2.0);
            self.events.push(RespEvent { kind: RespEventKind::Speech, t0: t, t1: s.t1() });
            return s;
        }
        self.tidal(t, 1.0, 1.0, None, 1.0)
    }

    fn breathing_event(&mut self, t: f64) -> Segment {
        let obstructive = self.rng.gen::<f64>() < self.profile.obstructive_share;
        let apnoea = self.rng.gen::<f64>() < self.profile.apnoea_share;
        // Duration: at least 10 s (AASM) [S]; median 20 s, log-normal [D].
        let dur = (LogNormal::new(f64::ln(20.0), 0.35).unwrap().sample(&mut self.rng)).clamp(10.0, 90.0);
        let kind = match (obstructive, apnoea) {
            (true, true) => RespEventKind::ObstructiveApnoea,
            (false, true) => RespEventKind::CentralApnoea,
            (true, false) => RespEventKind::ObstructiveHypopnoea,
            (false, false) => RespEventKind::CentralHypopnoea,
        };
        self.events.push(RespEvent { kind, t0: t, t1: t + dur });
        let mut segs = Vec::new();
        let mut x = t;
        let mut k = 0;
        while x < t + dur - 0.5 {
            let mut s = if apnoea && !obstructive {
                Segment { t0: x, period: (t + dur - x).min(5.0), ti: 1.0, chest: 0.0, abdomen: 0.0, shape: Shape::Still }
            } else if apnoea {
                // Obstructive apnoea: effort against a closed airway, growing over
                // the event (crescendo) [D], chest and abdomen in antiphase.
                let grow = 0.5 + (k as f64 / 6.0).min(1.0);
                let mut s = self.tidal(x, 1.0, grow, None, 1.0);
                s.shape = Shape::Effort;
                s
            } else {
                // Hypopnoea: flow reduced by 30-70 % (at least 30 % per AASM) [S, D].
                let reduce = self.rng.gen_range(0.3..0.7);
                self.tidal(x, 1.0, 1.0 - reduce, None, 1.0)
            };
            s.period = s.period.min(t + dur - x).max(0.5);
            s.ti = s.ti.min(s.period * 0.9);
            x += s.period;
            segs.push(s);
            k += 1;
        }
        // Recovery: 2–4 deep breaths on the arousal that ends the event [D], and
        // a body movement with it in 30 % of events [D].
        let n = self.rng.gen_range(2..=4);
        for _ in 0..n {
            segs.push(self.tidal(0.0, 1.1, 1.8, None, 1.0));
        }
        if self.rng.gen::<f64>() < 0.3 {
            // Starts with the first recovery breath (the queue is emitted next).
            self.pending_movement = true;
        }
        let first = segs.remove(0);
        // Queue the rest; their start times are set when emitted.
        for s in segs {
            self.queue.push_back(s);
        }
        first
    }

    fn sigh(&mut self, t: f64) -> Segment {
        // At least twice the tidal volume, larger inspiratory fraction (Perez-Padilla) [P]:
        // 2.5x and 0.5 [D].
        let mut s = self.tidal(t, 0.75, 2.5, Some(0.5), 0.5);
        s.shape = Shape::Tidal;
        self.events.push(RespEvent { kind: RespEventKind::Sigh, t0: t, t1: s.t1() });
        // "Sometimes followed by a central apnoea" (Perez-Padilla) [P]: 20 %, 5–12 s [D].
        if self.ctx.activity == Activity::Asleep && self.rng.gen::<f64>() < 0.2 {
            let d = self.rng.gen_range(5.0..12.0);
            let t1 = s.t1();
            self.events.push(RespEvent { kind: RespEventKind::PostSighPause, t0: t1, t1: t1 + d });
            self.queue.push_back(Segment { t0: 0.0, period: d, ti: 1.0, chest: 0.0, abdomen: 0.0, shape: Shape::Still });
        }
        s
    }

    fn cough_bout(&mut self, t: f64) -> Segment {
        let n = self.rng.gen_range(1..=3);
        let depth = self.profile.excursion_m * 1.2;
        let mk = |depth: f64| Segment { t0: 0.0, period: 1.2, ti: 0.4, chest: depth, abdomen: depth * 0.8, shape: Shape::Cough };
        for _ in 1..n {
            self.queue.push_back(mk(depth));
        }
        self.events.push(RespEvent { kind: RespEventKind::Cough, t0: t, t1: t + 1.2 * n as f64 });
        self.pending_movement = true;
        let mut s = mk(depth);
        s.t0 = t;
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(profile: RespirationProfile, ctx: RespContext, secs: f64, seed: u64) -> Respiration {
        let mut r = Respiration::new(profile, seed);
        r.set_context(0.0, ctx);
        let mut t = 0.0;
        while t < secs {
            r.advance_to(t);
            t += 0.05;
        }
        r
    }

    #[test]
    fn awake_rate_matches_the_profile_on_average() {
        let p = RespirationProfile::reference();
        let r = run(p.clone(), RespContext::default(), 400.0, 3);
        // Over 3 minutes the counted rate is within the breath-to-breath noise.
        let rate = r.true_rate_bpm(220.0, 400.0);
        assert!((rate - p.awake_rate_bpm).abs() < 2.0, "rate {rate}");
    }

    #[test]
    fn displacement_is_continuous_within_tidal_breathing() {
        let p = RespirationProfile { sighs_per_h_awake: 0.0, ..RespirationProfile::reference() };
        let mut r = Respiration::new(p, 9);
        r.advance_to(60.0);
        let mut prev = r.chest_m(1.0);
        for i in 1..50_000 {
            let t = 1.0 + i as f64 * 1e-3;
            let c = r.chest_m(t);
            assert!((c - prev).abs() < 2e-4, "jump at {t}: {prev} -> {c}");
            prev = c;
        }
    }

    #[test]
    fn apnoeas_appear_at_roughly_the_profile_rate_in_sleep() {
        let p = RespirationProfile { ahi_per_h: 30.0, ..RespirationProfile::reference() };
        let ctx = RespContext { activity: Activity::Asleep, position: BodyPosition::RightLateral, target_rate_bpm: None };
        let mut r = Respiration::new(p, 11);
        r.set_context(0.0, ctx);
        let mut count = 0;
        let mut seen = std::collections::HashSet::new();
        let mut t = 0.0;
        while t < 4.0 * 3600.0 {
            r.advance_to(t);
            for e in r.events_in(t - 1.0, t) {
                let k = (e.t0 * 1000.0) as i64;
                let is_event = matches!(
                    e.kind,
                    RespEventKind::ObstructiveApnoea
                        | RespEventKind::CentralApnoea
                        | RespEventKind::ObstructiveHypopnoea
                        | RespEventKind::CentralHypopnoea
                );
                if is_event && seen.insert(k) {
                    count += 1;
                }
            }
            t += 0.5;
        }
        let per_h = count as f64 / 4.0;
        // Lateral (x0.6) with stage factors averaging about 1: 30 x 0.6 x ~1.1.
        assert!(per_h > 8.0 && per_h < 40.0, "{per_h} events/h");
    }

    #[test]
    fn central_apnoea_has_no_breaths_in_the_truth() {
        let p = RespirationProfile { movements_per_h_asleep: 0.0, sighs_per_h_asleep: 0.0, ..RespirationProfile::reference() };
        let mut r = Respiration::new(p, 5);
        r.set_context(0.0, RespContext { activity: Activity::Asleep, ..RespContext::default() });
        r.advance_to(10.0);
        // Force a central apnoea now.
        r.profile.obstructive_share = 0.0;
        r.profile.apnoea_share = 1.0;
        let t0 = r.horizon;
        let first = r.breathing_event(t0);
        r.horizon = first.t1();
        r.segs.push_back(first);
        r.advance_to(t0 + 15.0);
        let ev = r.events.iter().find(|e| e.kind == RespEventKind::CentralApnoea).copied().unwrap();
        let rate = r.true_rate_bpm(ev.t0 + 0.5, ev.t1 - 0.5);
        assert_eq!(rate, 0.0);
        assert_eq!(r.chest_m((ev.t0 + ev.t1) / 2.0), 0.0);
    }

    #[test]
    fn sampled_profiles_stay_inside_their_sources() {
        for seed in 0..200 {
            let p = RespirationProfile::sample(seed, if seed % 2 == 0 { Sex::Male } else { Sex::Female });
            assert!((12.0..=20.0).contains(&p.awake_rate_bpm));
            assert!(p.ahi_per_h >= 0.0 && p.ahi_per_h <= 90.0);
            assert!(p.excursion_m > 0.0);
        }
        // Medians of the AHI draws are near the HypnoLaus medians.
        let mut m: Vec<f64> = (0..2001).map(|s| RespirationProfile::sample(s * 2, Sex::Male).ahi_per_h).collect();
        m.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert!((m[1000] - 21.1).abs() < 3.0, "male median {}", m[1000]);
    }

    #[test]
    fn stages_follow_the_cycle_schedule() {
        assert_eq!(stage_at(60.0), SleepStage::N1);
        assert_eq!(stage_at(20.0 * 60.0), SleepStage::N2);
        assert_eq!(stage_at(45.0 * 60.0), SleepStage::N3);
        assert_eq!(stage_at(85.0 * 60.0), SleepStage::Rem);
    }
}
