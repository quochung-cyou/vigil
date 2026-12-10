//! Reusable scenario builders, shared by tests and tools so that both use the
//! same physical set-up.

use crate::body::{Breathing, Heartbeat, RestingPerson};
use crate::radar::{Beam, RadarPose, RadarSim, Scatterer, StaticAndPeople};
use crate::vec3::V3;
use vigil_core::radar::RadarConfig;

/// A supine person in bed with a radar looking down at the chest.
///
/// Body and material values are inputs to be measured [M]; the defaults are
/// one mid-range set used for regression, not a claim about real residents.
#[derive(Clone, Debug)]
pub struct BedsideBreathing {
    pub rate_bpm: f64,
    /// Radar-to-chest distance, metres.
    pub distance_m: f64,
    /// Peak-to-peak chest excursion, metres.
    pub amplitude_m: f64,
    pub chest_rcs_m2: f64,
    pub reflectivity: f64,
    /// Two-way power factor through bedding (1 = no loss).
    pub cover_loss: f64,
    pub beam: Beam,
    pub seed: u64,
}

impl Default for BedsideBreathing {
    fn default() -> Self {
        BedsideBreathing {
            rate_bpm: 15.0,
            distance_m: 1.0,
            amplitude_m: 0.005,
            chest_rcs_m2: 0.01,
            reflectivity: 0.5,
            cover_loss: 0.5,
            beam: Beam::on_chip(),
            seed: 1,
        }
    }
}

impl BedsideBreathing {
    pub fn person(&self) -> RestingPerson {
        RestingPerson {
            chest_rest: V3::new(0.0, 0.0, 0.75),
            abdomen_rest: V3::new(0.25, 0.0, 0.72),
            surface_normal: V3::new(0.0, 0.0, 1.0),
            breathing: Breathing {
                rate_bpm: self.rate_bpm,
                amplitude_m: self.amplitude_m,
                inhale_fraction: 0.4,
                rate_variability: 0.05,
                variability_period_s: 45.0,
            },
            heartbeat: Heartbeat {
                rate_bpm: 70.0,
                amplitude_m: 0.0002,
            },
            abdomen_ratio: 0.6,
            abdomen_lag_cycles: 0.05,
            chest_rcs_m2: self.chest_rcs_m2,
            abdomen_rcs_m2: self.chest_rcs_m2,
            reflectivity: self.reflectivity,
        }
    }

    pub fn radar_config(&self) -> RadarConfig {
        RadarConfig::breathing_default(0.3, self.distance_m + 1.0)
    }

    /// Build the radar and the scene.
    pub fn build(&self) -> (RadarSim, StaticAndPeople) {
        let p = self.person();
        let pose = RadarPose::looking_at(V3::new(0.0, 0.0, 0.75 + self.distance_m), p.chest_rest);
        let mut radar = RadarSim::new(self.radar_config(), pose, self.seed);
        radar.beam = self.beam;
        let mattress = Scatterer {
            pos: V3::new(-0.3, 0.1, 0.6),
            rcs_m2: 0.05,
            reflectivity: 0.3,
            path_loss: 1.0,
        };
        let floor = Scatterer {
            pos: V3::new(0.0, 0.0, 0.0),
            rcs_m2: 0.5,
            reflectivity: 0.3,
            path_loss: 1.0,
        };
        let scene = StaticAndPeople {
            fixed: vec![mattress, floor],
            people: vec![p],
            cover_loss: self.cover_loss,
        };
        (radar, scene)
    }

    /// SNR of the chest echo (linear) for this set-up.
    pub fn chest_snr(&self) -> f64 {
        let (radar, scene) = self.build();
        let p = &scene.people[0];
        radar.snr_linear(&Scatterer {
            pos: p.chest_rest,
            rcs_m2: p.chest_rcs_m2,
            reflectivity: p.reflectivity,
            path_loss: self.cover_loss,
        })
    }
}
