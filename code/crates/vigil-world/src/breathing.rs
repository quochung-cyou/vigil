//! A resident's breathing and heartbeat for the radar scene: the
//! breath-by-breath respiration model of vigil-sim (rate and depth
//! variability, sleep stages, apnoeas and hypopnoeas, sighs, coughs, speech,
//! movements) driven by what the behaviour model says the person is doing.
//!
//! The behaviour model keeps writing `rate_bpm` (the person's mean awake rate
//! now, e.g. raised after a fall) and may set `asleep`, `talking` and
//! `position`. The radar's truth is the exact number of breaths in a window
//! (`mean_rate_bpm`), so apnoeas and pauses lower it as a clinician counting
//! would.

use vigil_sim::respiration::{Activity, BodyPosition, RespContext, Respiration, RespirationProfile, Sex};

#[derive(Clone, Debug)]
pub struct BreathingState {
    /// Mean awake rate the behaviour model asks for, breaths per minute.
    pub rate_bpm: f64,
    /// Chest excursion awake supine, peak to peak, metres [M].
    pub amplitude_m: f64,
    /// Kept for callers; the inspiratory fraction now comes from the profile.
    pub inhale_fraction: f64,
    pub heart_bpm: f64,
    pub heart_amplitude_m: f64,
    /// What the behaviour model says the person is doing.
    pub asleep: bool,
    pub talking: bool,
    pub position: BodyPosition,
    resp: Respiration,
    heart_cycles: f64,
    t: f64,
}

/// Everything a `BreathingState` has become, for the simulator's checkpoint.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct BreathingStateState {
    rate_bpm: f64,
    amplitude_m: f64,
    inhale_fraction: f64,
    heart_bpm: f64,
    heart_amplitude_m: f64,
    asleep: bool,
    talking: bool,
    position: BodyPosition,
    resp: vigil_sim::respiration::RespirationState,
    heart_cycles: f64,
    t: f64,
}

impl serde::Serialize for BreathingState {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let BreathingState { rate_bpm, amplitude_m, inhale_fraction, heart_bpm, heart_amplitude_m, asleep, talking, position, resp, heart_cycles, t } =
            self;
        BreathingStateState {
            rate_bpm: *rate_bpm,
            amplitude_m: *amplitude_m,
            inhale_fraction: *inhale_fraction,
            heart_bpm: *heart_bpm,
            heart_amplitude_m: *heart_amplitude_m,
            asleep: *asleep,
            talking: *talking,
            position: *position,
            resp: resp.state(),
            heart_cycles: *heart_cycles,
            t: *t,
        }
        .serialize(s)
    }
}

impl<'de> serde::Deserialize<'de> for BreathingState {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let BreathingStateState { rate_bpm, amplitude_m, inhale_fraction, heart_bpm, heart_amplitude_m, asleep, talking, position, resp, heart_cycles, t } =
            BreathingStateState::deserialize(d)?;
        Ok(BreathingState {
            rate_bpm,
            amplitude_m,
            inhale_fraction,
            heart_bpm,
            heart_amplitude_m,
            asleep,
            talking,
            position,
            resp: Respiration::from_state(resp),
            heart_cycles,
            t,
        })
    }
}

impl BreathingState {
    /// A resident with this awake rate and excursion; the rest of the profile
    /// (variability, sleep apnoea, sighs) is drawn for an adult aged 60+ with
    /// a seed from the two values (use [`BreathingState::with_profile`] to seed it).
    pub fn new(rate_bpm: f64, amplitude_m: f64) -> Self {
        let seed = rate_bpm.to_bits() ^ amplitude_m.to_bits().rotate_left(17);
        let mut p = RespirationProfile::sample_population(seed, None);
        p.awake_rate_bpm = rate_bpm;
        p.excursion_m = amplitude_m;
        Self::with_profile(p, seed)
    }

    /// A resident with a given profile and seed.
    pub fn with_profile(profile: RespirationProfile, seed: u64) -> Self {
        BreathingState {
            rate_bpm: profile.awake_rate_bpm,
            amplitude_m: profile.excursion_m,
            inhale_fraction: profile.ti_ttot,
            heart_bpm: 68.0,
            heart_amplitude_m: 0.0002,
            asleep: false,
            talking: false,
            position: BodyPosition::Supine,
            resp: Respiration::new(profile, seed),
            heart_cycles: 0.0,
            t: f64::NAN,
        }
    }

    /// A resident drawn from the published distributions (vigil_sim::respiration).
    pub fn sampled(seed: u64, sex: Option<Sex>) -> Self {
        Self::with_profile(RespirationProfile::sample_population(seed, sex), seed)
    }

    /// The respiration model (truth: breaths, events, sleep stage).
    pub fn respiration(&self) -> &Respiration {
        &self.resp
    }

    /// Advance by dt seconds at time t (end of step).
    pub fn step(&mut self, t: f64, dt: f64) {
        let activity = if self.asleep {
            Activity::Asleep
        } else if self.talking {
            Activity::Talking
        } else {
            Activity::Awake
        };
        let ctx = RespContext { activity, position: self.position, target_rate_bpm: Some(self.rate_bpm) };
        if self.resp.context() != ctx {
            self.resp.set_context(t, ctx);
        }
        self.resp.profile_mut().excursion_m = self.amplitude_m;
        self.resp.advance_to(t);
        self.heart_cycles += self.heart_bpm / 60.0 * dt;
        self.t = t;
    }

    fn now(&self) -> f64 {
        if self.t.is_nan() {
            0.0
        } else {
            self.t
        }
    }

    /// Chest displacement along its surface normal, `ahead_s` after the last step.
    pub fn chest_m(&self, ahead_s: f64) -> f64 {
        let h = self.heart_cycles + self.heart_bpm / 60.0 * ahead_s;
        self.resp.chest_m(self.now() + ahead_s)
            + 0.5 * self.heart_amplitude_m * (1.0 - (2.0 * core::f64::consts::PI * h).cos())
    }

    pub fn abdomen_m(&self, ahead_s: f64) -> f64 {
        self.resp.abdomen_m(self.now() + ahead_s)
    }

    /// True breathing rate over [t0, t1]: breaths in the window, per minute.
    pub fn mean_rate_bpm(&self, t0: f64, t1: f64) -> f64 {
        self.resp.true_rate_bpm(t0, t1)
    }

    /// The respiration events (apnoeas, hypopnoeas, sighs, coughs,
    /// movements, speech) overlapping [t0, t1]: what shaped the truth there
    /// (diagnostics; vigil-day's --verbose prints them per breathing sample).
    pub fn events_in(&self, t0: f64, t1: f64) -> Vec<vigil_sim::respiration::RespEvent> {
        self.resp.events_in(t0, t1).copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_change_keeps_chest_continuous_and_truth_follows() {
        let mut p = RespirationProfile::reference();
        p.sighs_per_h_awake = 0.0;
        p.rate_cv = 0.05;
        let mut b = BreathingState::with_profile(p, 1);
        b.rate_bpm = 14.0;
        let dt = 0.01;
        let mut prev = f64::NAN;
        for i in 1..12_000 {
            if i == 6000 {
                b.rate_bpm = 22.0;
            }
            b.step(i as f64 * dt, dt);
            let c = b.chest_m(0.0);
            if prev.is_finite() {
                assert!((c - prev).abs() < 2e-4, "jump at step {i}");
            }
            prev = c;
        }
        let m = b.mean_rate_bpm(90.0, 119.0);
        assert!((m - 22.0).abs() < 2.0, "{m}");
    }
}
