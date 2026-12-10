//! Breathing during in-bed sleep: the A121 signal model (vigil-sim) through
//! the on-device breathing pipeline (vigil-radar, product code), using
//! vigil-world's `RadarChannel` with the night episode's ceiling-radar set-up.
//!
//! A 40 s radar window is measured every 20 minutes while the resident is
//! asleep in bed. Each window restarts the pipeline (distance determination,
//! filter settling, 20 s time series), so the first estimate comes ~30 s in.
//! The truth is the simulator's exact mean rate over the pipeline's 20 s
//! analysis window, as in the episode.

use crate::residents::Profile;
use crate::timeline::{Span, DAY_S};
use rand::Rng;
use rand_chacha::ChaCha8Rng;
use vigil_contract::{BreathingSample, Posture};
use vigil_core::radar::ceiling_radar_config;
use vigil_core::state::PersonState;
use vigil_radar::breathing::BreathingConfig;
use vigil_sim::radar::{RadarPose, Scatterer};
use vigil_sim::vec3::V3;
use vigil_world::apartment::Places;
use vigil_world::breathing::BreathingState;

use vigil_world::radar_link::{RadarChannel, RadarDsp, WorldRadarScene};
use vigil_world::resident::body_points::{torso, TorsoPoints};

/// A window is measured every 20 minutes of in-bed sleep, seconds.
pub const WINDOW_EVERY_S: u32 = 20 * 60;
/// Length of one measurement window, seconds.
pub const WINDOW_S: u32 = 40;
/// Simulation step for breathing and radar frames, seconds (vigil-world's physics step).
const DT_S: f64 = 0.01;

/// Sleeping-rate model [D]: a seeded base rate of 12.5-16.5 bpm plus two slow
/// swings with seeded phases, +/-1 bpm over the 90 min sleep cycle and
/// +/-0.5 bpm over 250 min (so the 20-minute samples do not repeat every
/// 3 h). The rate stays in 11-18 bpm.
const BASE_BPM: (f64, f64) = (12.5, 16.5);
const SWING_BPM: f64 = 1.0;
const SWING_PERIOD_S: f64 = 90.0 * 60.0;
const DRIFT_BPM: f64 = 0.5;
const DRIFT_PERIOD_S: f64 = 250.0 * 60.0;
/// Chest excursion amplitude, metres [D: around the 5 mm of the night episode].
const AMPLITUDE_M: (f64, f64) = (0.004, 0.006);

/// Two-way loss through the duvet (vigil-world's in-bed value).
const DUVET_LOSS: f64 = 0.5;
/// Fixed scatterers of the episode's radar scene [M]: the floor below the
/// chest and the mattress (rcs m^2, reflectivity), as vigil-world uses.
const FLOOR_RCS_M2: f64 = 0.5;
const MATTRESS_RCS_M2: f64 = 0.05;
const MATTRESS_XY_M: [f64; 2] = [1.0, 2.6];
const FIXED_REFLECTIVITY: f64 = 0.3;

/// A resident's sleeping breathing rate over the day.
#[derive(Clone, Copy, Debug)]
pub struct SleepBreathing {
    pub base_bpm: f64,
    /// Phases of the sleep-cycle swing and the slower drift, radians.
    pub swing_phase_rad: f64,
    pub drift_phase_rad: f64,
    /// Chest excursion, metres.
    pub amplitude_m: f64,
}

impl SleepBreathing {
    pub fn seeded(rng: &mut ChaCha8Rng) -> SleepBreathing {
        let tau = core::f64::consts::TAU;
        SleepBreathing {
            base_bpm: rng.gen_range(BASE_BPM.0..=BASE_BPM.1),
            swing_phase_rad: rng.gen_range(0.0..tau),
            drift_phase_rad: rng.gen_range(0.0..tau),
            amplitude_m: rng.gen_range(AMPLITUDE_M.0..=AMPLITUDE_M.1),
        }
    }

    /// Shift the base so the rate is `bpm` at `t_s` (resident 1 meets the
    /// episode's sleeping rate at 02:10).
    pub fn passing_through(mut self, t_s: f64, bpm: f64) -> SleepBreathing {
        self.base_bpm += bpm - self.rate_bpm(t_s);
        self
    }

    pub fn rate_bpm(&self, t_s: f64) -> f64 {
        let tau = core::f64::consts::TAU;
        self.base_bpm
            + SWING_BPM * (tau * t_s / SWING_PERIOD_S + self.swing_phase_rad).sin()
            + DRIFT_BPM * (tau * t_s / DRIFT_PERIOD_S + self.drift_phase_rad).sin()
    }
}

/// Window starts on the 20-minute grid where the resident is asleep lying in
/// bed for the whole window and the window does not touch `skip`.
pub fn window_starts(spans: &[Span], skip: Option<(f64, f64)>) -> Vec<u32> {
    let sleeping = |s: &Span| s.act.state == PersonState::LyingInBed && s.act.asleep;
    (0..DAY_S / WINDOW_EVERY_S)
        .map(|k| k * WINDOW_EVERY_S)
        .filter(|&t0| {
            let (a, b) = (t0 as f64, (t0 + WINDOW_S) as f64);
            let clear = skip.is_none_or(|(s, e)| b <= s || a >= e);
            let asleep = spans
                .iter()
                .filter(|s| s.end_s > a && s.start_s < b)
                .all(sleeping);
            clear && asleep
        })
        .collect()
}

/// The ceiling node above one resident's bed.
pub struct CeilingRadar {
    node: String,
    resident: String,
    channel: RadarChannel,
    /// The product's breathing pipeline for this radar (vigil-nodes), in process.
    dsp: RadarDsp,
    torso: TorsoPoints,
    fixed: Vec<Scatterer>,
    /// Every sample's respiration events over its truth window, in sample order (diagnostics).
    events: Vec<SampleEvents>,
}

impl CeilingRadar {
    pub fn new(p: &Profile, places: &Places, seed: u64) -> CeilingRadar {
        let torso = torso(
            places.in_bed,
            core::f32::consts::PI,
            Posture::Lying,
            places.mattress_m,
        );
        let chest = torso.chest;
        let apt = vigil_world::apartment::build();
        let mount = vigil_world::radar_link::commissioned_ceiling_radar(&apt.layout).expect("the apartment layout has a bed");
        let pose = RadarPose::looking_at(mount.pos, mount.aim);
        // The ceiling radar exactly as vigil-world's apartment engine installs it
        // (vigil_world::radar_link: commissioned above the bed from the bed alone,
        // its lens, the room's reflectors), at the ceiling radar's configuration.
        let mut channel = RadarChannel::new(
            &p.node_id(),
            ceiling_radar_config(),
            vigil_world::radar_link::ceiling_radar_beam(),
            pose,
            seed,
        );
        channel.set_mirrors(vigil_world::radar_link::room_mirrors(&apt.layout));
        let fixed = vec![
            Scatterer {
                pos: V3::new(chest.x, chest.y, 0.0),
                rcs_m2: FLOOR_RCS_M2,
                reflectivity: FIXED_REFLECTIVITY,
                path_loss: 1.0,
            },
            Scatterer {
                pos: V3::new(MATTRESS_XY_M[0], MATTRESS_XY_M[1], places.mattress_m as f64),
                rcs_m2: MATTRESS_RCS_M2,
                reflectivity: FIXED_REFLECTIVITY,
                path_loss: 1.0,
            },
        ];
        let mut dsp = RadarDsp::default();
        dsp.configure(channel.config().clone());
        CeilingRadar {
            node: p.node_id(),
            resident: p.id(),
            channel,
            dsp,
            torso,
            fixed,
            events: Vec::new(),
        }
    }

    /// Measure one window starting at `t0_s` and return every estimate the
    /// pipeline produces in it, each with the simulator's truth.
    pub fn window(
        &mut self,
        t0_s: u32,
        model: &SleepBreathing,
        breathing: &mut BreathingState,
    ) -> Vec<BreathingSample> {
        let t0 = t0_s as f64;
        // A fresh pipeline per window (the node measures in windows).
        self.channel.set_active(false, t0, &mut self.dsp);
        self.channel.set_active(true, t0, &mut self.dsp);
        breathing.amplitude_m = model.amplitude_m;
        let truth_window_s = BreathingConfig::default().time_series_length_s;
        let steps = (WINDOW_S as f64 / DT_S).round() as usize;
        let mut out = Vec::new();
        for i in 0..steps {
            let t = t0 + i as f64 * DT_S;
            breathing.rate_bpm = model.rate_bpm(t);
            // Windows are only taken in uninterrupted sleep (window_starts).
            breathing.asleep = true;
            breathing.step(t, DT_S);
            let scene = WorldRadarScene {
                torso: self.torso,
                breathing,
                t_ref: t,
                cover_loss: DUVET_LOSS,
                fixed: self.fixed.clone(),
                person_present: true,
            };
            // The product reports only what its gate passes (vigil-radar).
            if let Some(e) = self.channel.step(t, &scene, &mut self.dsp).filter(|e| e.reportable()) {
                out.push(BreathingSample {
                    t: e.t.as_secs_f64() as f32,
                    resident_id: self.resident.clone(),
                    source: self.node.clone(),
                    rate_bpm: e.rate_bpm,
                    truth_bpm: breathing.mean_rate_bpm(t - truth_window_s, t) as f32,
                    quality: e.quality,
                    distance_m: e.distance_m,
                    snr_db: self.channel.snr_db(self.torso.chest, DUVET_LOSS) as f32,
                });
                let sample_t = e.t.as_secs_f64() as f32;
                self.events.push(SampleEvents { resident_id: self.resident.clone(), t: sample_t, events: breathing.events_in(t - truth_window_s, t) });
            }
        }
        out
    }
}

/// The respiration events overlapping one day-window sample's truth window,
/// events_in(t - 20 s, t): what shaped that sample's truth (diagnostics;
/// vigil_day --verbose prints them beside the sample).
#[derive(Clone, Debug)]
pub struct SampleEvents {
    pub resident_id: String,
    /// The sample's time, as its BreathingSample has it.
    pub t: f32,
    pub events: Vec<vigil_sim::respiration::RespEvent>,
}

/// All windows of one resident's day, and each sample's respiration events.
pub fn sample_day(
    p: &Profile,
    places: &Places,
    spans: &[Span],
    model: &SleepBreathing,
    skip: Option<(f64, f64)>,
    seed: u64,
) -> (Vec<BreathingSample>, Vec<SampleEvents>) {
    let mut radar = CeilingRadar::new(p, places, seed);
    let mut breathing = BreathingState::new(model.rate_bpm(0.0), model.amplitude_m);
    let samples = window_starts(spans, skip)
        .into_iter()
        .flat_map(|t0| radar.window(t0, model, &mut breathing))
        .collect();
    (samples, radar.events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::residents::roster;
    use crate::timeline::{hm, Act, Builder, Room};
    use rand::SeedableRng;

    #[test]
    fn rate_model_stays_in_the_sleeping_range() {
        let mut rng = ChaCha8Rng::seed_from_u64(3);
        for _ in 0..50 {
            let m = SleepBreathing::seeded(&mut rng);
            for t in (0..DAY_S).step_by(600) {
                let r = m.rate_bpm(t as f64);
                assert!((11.0..=18.0).contains(&r), "{r}");
            }
        }
        let m = SleepBreathing::seeded(&mut rng).passing_through(7800.0, 13.5);
        assert!((m.rate_bpm(7800.0) - 13.5).abs() < 1e-9);
    }

    #[test]
    fn windows_only_in_uninterrupted_sleep() {
        let mut b = Builder::new();
        b.hold_until(
            Act::asleep(PersonState::LyingInBed, Room::Bedroom),
            hm(1, 0) + 20,
        );
        b.hold(Act::awake(PersonState::LyingInBed, Room::Bedroom), 600);
        b.hold_until(
            Act::asleep(PersonState::LyingInBed, Room::Bedroom),
            hm(2, 0),
        );
        b.hold_until(Act::awake(PersonState::SittingInChair, Room::Living), DAY_S);
        let w = window_starts(&b.finish(), Some((2400.0, 2500.0)));
        // 00:00, 00:20 kept; 00:40 skipped; 01:00 cut by the awakening; 01:20, 01:40 kept.
        assert_eq!(w, vec![0, 1200, hm(1, 20), hm(1, 40)]);
    }

    /// One real window: the product pipeline must give an estimate within its
    /// measured 95 % limits of agreement (vigil-radar VALIDATED_LOA_BPM).
    #[test]
    fn one_window_through_the_pipeline() {
        let apt = vigil_world::apartment::build();
        let p = &roster()[1];
        let mut rng = ChaCha8Rng::seed_from_u64(11);
        let model = SleepBreathing::seeded(&mut rng);
        let mut radar = CeilingRadar::new(p, &apt.places, 5);
        let mut b = BreathingState::new(model.rate_bpm(0.0), model.amplitude_m);
        let s = radar.window(hm(3, 0), &model, &mut b);
        assert!(!s.is_empty(), "no estimate in a 40 s window");
        for x in &s {
            assert!((x.rate_bpm - x.truth_bpm).abs() <= vigil_world::radar_link::VALIDATED_LOA_BPM, "{x:?}");
            assert_eq!(x.source, "ceiling-node-2");
        }
    }
}
