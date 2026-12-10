//! A121-class 60 GHz pulsed coherent radar, simulated at the signal level.
//!
//! Physics level: coherent point-scatterer model (asymptotic, single bounce).
//! For each scatterer i at range R_i the receiver sample at range point d_k is
//!
//!   z_k = sqrt(SNR_i) * env(d_k - R_i) * exp(-j 4 pi R_i / lambda) + n_k
//!
//! - exp(-j 4 pi R / lambda): two-way carrier phase of the 60.5 GHz wavelet.
//!   This is what makes millimetre chest motion visible (2.5 rad per mm).
//! - env: wavelet envelope in range. Gaussian amplitude whose power FWHM equals
//!   the datasheet radial resolution of the profile (A121 datasheet Table 10).
//! - SNR_i = RLG * HWAAS * sigma_i * gamma_i * g(theta)^2 / R_i^4 * L_cover:
//!   Acconeer's radar-loop-gain form of the radar equation (Acconeer docs,
//!   glossary "SNR"; base RLG from datasheet Table 11).
//! - g(theta): one-way power pattern, Gaussian main lobe matched to the
//!   datasheet TX half-power beam widths (Table 8). The RX pattern is taken
//!   equal to TX [D: the datasheet gives TX only].
//! - n_k: complex white Gaussian noise of unit power (the SNR reference).
//!
//! Multipath through large flat surfaces (floor, walls) by the image method
//! ([`Mirror`]): for every scatterer S and mirror, the path that leaves the
//! radar directly and returns via the mirror (and its reverse, same length)
//! has range (|R-S| + |R'-S|)/2 with R' the radar's image, and power
//! RLG·HWAAS·σ·γ·L·g(RS)·g(R'S)·Γ² / (|R-S|²|R'-S|²) per ordering; the path
//! via the mirror both ways has range |R'-S| and the factor Γ⁴. Γ² is the
//! surface's power reflection coefficient at 60 GHz [M].
//!
//! Not modelled at this level (planned in docs/PLAN.md §5.4: local full-wave
//! FDTD around the body): creeping waves, near-field effects, bounces
//! between two surfaces, and blanket scattering beyond a two-way loss factor.

use crate::vec3::V3;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use rand_distr::{Distribution, Normal};
use vigil_core::iq::Iq;
use vigil_core::radar::{
    wavelength_m, RadarConfig, RadarFrame, HPBW_E_PLANE_DEG, HPBW_H_PLANE_DEG,
};
use vigil_core::time::Nanos;

/// A reflecting point.
#[derive(Clone, Copy, Debug)]
pub struct Scatterer {
    pub pos: V3,
    /// Radar cross section at 60 GHz, m^2.
    pub rcs_m2: f64,
    /// Material reflectivity factor gamma (Acconeer SNR formula), 0..1.
    pub reflectivity: f64,
    /// Extra two-way power loss on the path (blanket, radome), linear factor 0..1.
    pub path_loss: f64,
}

/// Anything that can list its scatterers at a given time.
pub trait RadarScene {
    fn scatterers_at(&self, t_s: f64, out: &mut Vec<Scatterer>);
}

/// Position and orientation of the radar.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct RadarPose {
    pub pos: V3,
    /// Unit vector along the antenna boresight.
    pub boresight: V3,
    /// Unit vector in the E-plane, perpendicular to the boresight [D: E-plane vertical].
    pub e_plane: V3,
}

impl RadarPose {
    /// Pose looking from `pos` towards `target`, E-plane as close to world-up as possible.
    pub fn looking_at(pos: V3, target: V3) -> Self {
        let b = (target - pos).normalized();
        let up = if b.z.abs() > 0.99 {
            V3::new(1.0, 0.0, 0.0)
        } else {
            V3::new(0.0, 0.0, 1.0)
        };
        let h = b.cross(up).normalized();
        let e = h.cross(b).normalized();
        RadarPose {
            pos,
            boresight: b,
            e_plane: e,
        }
    }

    /// One-way power pattern of the bare A121 (datasheet beam widths).
    pub fn pattern(&self, dir: V3) -> f64 {
        self.pattern_with(dir, &Beam::on_chip())
    }

    /// One-way power pattern for a direction (unit vector from the radar).
    pub fn pattern_with(&self, dir: V3, beam: &Beam) -> f64 {
        let fwd = dir.dot(self.boresight);
        if fwd <= 0.0 {
            return 0.0;
        }
        let h_axis = self.boresight.cross(self.e_plane);
        let th_e = dir.dot(self.e_plane).atan2(fwd).to_degrees();
        let th_h = dir.dot(h_axis).atan2(fwd).to_degrees();
        let k = 4.0 * core::f64::consts::LN_2;
        let (e, h) = (beam.hpbw_e_deg, beam.hpbw_h_deg);
        (-k * (th_e * th_e / (e * e) + th_h * th_h / (h * h))).exp()
    }
}

/// Antenna beam: half-power widths and on-axis gain relative to the bare A121.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beam {
    pub hpbw_e_deg: f64,
    pub hpbw_h_deg: f64,
    /// One-way on-axis power gain relative to the bare A121 antenna.
    pub gain_ratio: f64,
}

impl Beam {
    /// Bare A121, datasheet Table 8 beam widths. The datasheet RLG already includes this gain.
    pub fn on_chip() -> Self {
        Beam {
            hpbw_e_deg: HPBW_E_PLANE_DEG,
            hpbw_h_deg: HPBW_H_PLANE_DEG,
            gain_ratio: 1.0,
        }
    }

    /// A lens as its maker measured it with the radar itself: the maximum
    /// radar loop gain over the bare sensor's free-space boresight, dB, and
    /// the two-way (loop) half-power beam widths in the E and H planes,
    /// degrees (Acconeer's Max RLG and RLGHPBW). This beam is one-way and
    /// Gaussian, so the loop pattern is its square: the one-way width is √2
    /// times the two-way one, and the one-way gain is half the loop gain in dB.
    pub fn measured_loop(max_rlg_db: f64, rlg_hpbw_e_deg: f64, rlg_hpbw_h_deg: f64) -> Self {
        Beam {
            hpbw_e_deg: core::f64::consts::SQRT_2 * rlg_hpbw_e_deg,
            hpbw_h_deg: core::f64::consts::SQRT_2 * rlg_hpbw_h_deg,
            gain_ratio: 10f64.powf(max_rlg_db / 20.0),
        }
    }

    /// Dielectric lens of diameter `d_m` with aperture efficiency `eta` [M].
    ///
    /// Aperture physics (textbook approximations, [P approx]):
    /// - lens gain G = eta * (pi D / lambda)^2 (Acconeer docs, hw_integration/a121/lens_design;
    ///   here lambda is the free-space wavelength because the aperture radiates into air);
    /// - uniform circular aperture half-power width about 58.4 deg * lambda / D;
    /// - bare-chip directivity from its beam widths by Kraus' formula 41253 / (HPBW_E * HPBW_H).
    pub fn lens(d_m: f64, eta: f64) -> Self {
        let lambda = wavelength_m();
        let g_lens = eta * (core::f64::consts::PI * d_m / lambda).powi(2);
        let g_chip = 41253.0 / (HPBW_E_PLANE_DEG * HPBW_H_PLANE_DEG);
        let hpbw = 58.4 * lambda / d_m;
        Beam {
            hpbw_e_deg: hpbw,
            hpbw_h_deg: hpbw,
            gain_ratio: g_lens / g_chip,
        }
    }
}

/// A large flat surface that reflects specularly (floor, wall) [image method].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mirror {
    /// Any point on the plane.
    pub point: V3,
    /// Unit normal of the plane.
    pub normal: V3,
    /// Power reflection coefficient Γ² at 60 GHz, 0..1 [M].
    pub power_reflection: f64,
}

impl Mirror {
    /// Image of `p` across the plane.
    pub fn image(&self, p: V3) -> V3 {
        let d = (p - self.point).dot(self.normal);
        p - self.normal * (2.0 * d)
    }
}

/// The simulated radar device.
pub struct RadarSim {
    pub cfg: RadarConfig,
    pub pose: RadarPose,
    pub beam: Beam,
    /// Reflecting planes for multipath (empty: direct paths only).
    pub mirrors: Vec<Mirror>,
    /// Skip an echo's contribution at range points more than this many
    /// envelope widths away (infinite by default: the exact sum). At 8 the
    /// skipped terms are below 1e-13 of the echo amplitude; long validation
    /// runs use that for speed.
    pub envelope_cutoff_sigmas: f64,
    rng: ChaCha8Rng,
    noise: Normal<f64>,
    seq: u64,
    scratch: Vec<Scatterer>,
}

/// What a `RadarSim` changes as it runs, for the simulator's checkpoint: its
/// pose, where its noise stream stands and its sweep counter. The rest is
/// what it was built with (and `scratch` is only a buffer).
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct RadarSimState {
    pose: RadarPose,
    rng: crate::rng_state::RngState,
    seq: u64,
}

impl RadarSim {
    pub fn state(&self) -> RadarSimState {
        // Every field named: a new one does not compile until it is classified.
        let RadarSim { cfg: _, pose, beam: _, mirrors: _, envelope_cutoff_sigmas: _, rng, noise: _, seq, scratch: _ } = self;
        RadarSimState { pose: *pose, rng: crate::rng_state::RngState::of(rng), seq: *seq }
    }

    /// Continue from `s` (`state` of a radar built as this one was).
    pub fn set_state(&mut self, s: RadarSimState) {
        self.pose = s.pose;
        self.rng = s.rng.rng();
        self.seq = s.seq;
    }

    pub fn new(cfg: RadarConfig, pose: RadarPose, seed: u64) -> Self {
        RadarSim {
            cfg,
            pose,
            beam: Beam::on_chip(),
            mirrors: Vec::new(),
            envelope_cutoff_sigmas: f64::INFINITY,
            rng: ChaCha8Rng::seed_from_u64(seed),
            // Unit total noise power: each of I and Q has variance 1/2.
            noise: Normal::new(0.0, core::f64::consts::FRAC_1_SQRT_2).unwrap(),
            seq: 0,
            scratch: Vec::new(),
        }
    }

    /// Linear SNR of one scatterer for the current configuration.
    pub fn snr_linear(&self, s: &Scatterer) -> f64 {
        let v = s.pos - self.pose.pos;
        let r = v.norm();
        if r <= 0.0 {
            return 0.0;
        }
        let g = self.pose.pattern_with(v * (1.0 / r), &self.beam) * self.beam.gain_ratio;
        let rlg = 10f64.powf(self.cfg.profile.base_rlg_db_25c() / 10.0) * self.cfg.hwaas as f64;
        rlg * s.rcs_m2 * s.reflectivity * g * g * s.path_loss / r.powi(4)
    }

    /// One-way power gain towards `p` (pattern times lens gain), and the distance.
    fn gain_to(&self, p: V3) -> (f64, f64) {
        let v = p - self.pose.pos;
        let r = v.norm();
        if r <= 0.0 {
            return (0.0, 0.0);
        }
        (self.pose.pattern_with(v * (1.0 / r), &self.beam) * self.beam.gain_ratio, r)
    }

    /// Echoes of one scatterer as (linear SNR, range): the direct path, then the
    /// mirror paths (one bounce each way counted twice, and the double bounce).
    pub fn echo_paths(&self, s: &Scatterer, out: &mut Vec<(f64, f64)>) {
        let rlg = 10f64.powf(self.cfg.profile.base_rlg_db_25c() / 10.0) * self.cfg.hwaas as f64;
        let k = rlg * s.rcs_m2 * s.reflectivity * s.path_loss;
        let (g, r) = self.gain_to(s.pos);
        if r <= 0.0 {
            return;
        }
        // Direct path: exactly `snr_linear` (same arithmetic, same bits).
        out.push((self.snr_linear(s), r));
        for m in &self.mirrors {
            // The radar's image sees S along the reflected path; equivalently
            // the radar sees the image of S. Use the image of S from the real radar.
            let si = m.image(s.pos);
            // Only paths whose specular point lies on the radar's side of the plane.
            if (self.pose.pos - m.point).dot(m.normal) <= 0.0 || (s.pos - m.point).dot(m.normal) <= 0.0 {
                continue;
            }
            let (gi, ri) = self.gain_to(si);
            if ri <= 0.0 {
                continue;
            }
            let g2 = m.power_reflection;
            // Out direct, back via the mirror, and the reverse: equal lengths, coherent (amplitude x2).
            let single = 4.0 * k * g * gi * g2 / (r * r * ri * ri);
            out.push((single, 0.5 * (r + ri)));
            out.push((k * gi * gi * g2 * g2 / ri.powi(4), ri));
        }
    }

    /// Simulate the frame that starts at time `t0_s` (seconds).
    pub fn frame(&mut self, t0_s: f64, scene: &dyn RadarScene) -> RadarFrame {
        let lambda = wavelength_m();
        let fwhm = self.cfg.profile.radial_resolution_fwhm_m();
        let s_env = fwhm / (2.0 * core::f64::consts::LN_2.sqrt());
        let n_pts = self.cfg.num_points as usize;
        let n_sw = self.cfg.sweeps_per_frame as usize;
        let mut iq = Vec::with_capacity(n_pts * n_sw);
        for sw in 0..n_sw {
            let t = t0_s + sw as f64 / self.cfg.sweep_rate_hz;
            let mut scat = core::mem::take(&mut self.scratch);
            scat.clear();
            scene.scatterers_at(t, &mut scat);
            // Precompute amplitude, range and carrier phase of each echo path.
            let mut paths = Vec::with_capacity(scat.len() * (1 + 2 * self.mirrors.len()));
            for s in &scat {
                self.echo_paths(s, &mut paths);
            }
            // Carrier phasor once per echo (not per range point).
            let echoes: Vec<(f64, f64, f64, f64)> = paths
                .iter()
                .map(|&(snr, r)| {
                    let phase = -4.0 * core::f64::consts::PI * r / lambda;
                    (snr.sqrt(), r, phase.cos(), phase.sin())
                })
                .collect();
            self.scratch = scat;
            for k in 0..n_pts {
                let d_k = self.cfg.point_distance_m(k);
                let (mut re, mut im) = (0.0, 0.0);
                for &(amp, r, c, s) in &echoes {
                    let x = (d_k - r) / s_env;
                    if x.abs() > self.envelope_cutoff_sigmas {
                        continue;
                    }
                    let a = amp * (-0.5 * x * x).exp();
                    re += a * c;
                    im += a * s;
                }
                re += self.noise.sample(&mut self.rng);
                im += self.noise.sample(&mut self.rng);
                iq.push(Iq::new(re as f32, im as f32));
            }
        }
        let f = RadarFrame {
            t: Nanos::from_secs_f64(t0_s),
            seq: self.seq,
            num_points: self.cfg.num_points,
            iq,
        };
        self.seq += 1;
        f
    }
}

/// A scene made of fixed scatterers plus resting people.
pub struct StaticAndPeople {
    pub fixed: Vec<Scatterer>,
    pub people: Vec<crate::body::RestingPerson>,
    /// Two-way loss through bedding, linear factor applied to body patches [M].
    pub cover_loss: f64,
}

impl RadarScene for StaticAndPeople {
    fn scatterers_at(&self, t: f64, out: &mut Vec<Scatterer>) {
        out.extend_from_slice(&self.fixed);
        for p in &self.people {
            out.push(Scatterer {
                pos: p.chest_at(t),
                rcs_m2: p.chest_rcs_m2,
                reflectivity: p.reflectivity,
                path_loss: self.cover_loss,
            });
            out.push(Scatterer {
                pos: p.abdomen_at(t),
                rcs_m2: p.abdomen_rcs_m2,
                reflectivity: p.reflectivity,
                path_loss: self.cover_loss,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_core::radar::RadarConfig;

    struct One(Scatterer);
    impl RadarScene for One {
        fn scatterers_at(&self, _t: f64, out: &mut Vec<Scatterer>) {
            out.push(self.0);
        }
    }

    fn radar_at_origin(cfg: RadarConfig) -> RadarSim {
        RadarSim::new(
            cfg,
            RadarPose::looking_at(V3::new(0.0, 0.0, 0.0), V3::new(1.0, 0.0, 0.0)),
            7,
        )
    }

    #[test]
    fn half_power_at_half_beamwidth() {
        let pose = RadarPose::looking_at(V3::new(0.0, 0.0, 0.0), V3::new(1.0, 0.0, 0.0));
        let a = (HPBW_H_PLANE_DEG / 2.0).to_radians();
        let dir = V3::new(a.cos(), a.sin(), 0.0);
        assert!((pose.pattern(dir) - 0.5).abs() < 1e-9);
        let e = (HPBW_E_PLANE_DEG / 2.0).to_radians();
        let dir = V3::new(e.cos(), 0.0, e.sin());
        assert!((pose.pattern(dir) - 0.5).abs() < 1e-9);
    }

    /// A measured lens gives back its numbers: the loop pattern (the
    /// one-way pattern squared) is half power at half the quoted two-way
    /// width in each plane, and the on-axis loop gain is the quoted one.
    /// Illustrative figures [D] (no licensed measured lens is in the code base).
    #[test]
    fn a_measured_lens_has_its_quoted_loop_beam_widths_and_gain() {
        let pose = RadarPose::looking_at(V3::new(0.0, 0.0, 0.0), V3::new(1.0, 0.0, 0.0));
        let beam = Beam::measured_loop(15.0, 10.0, 8.0);
        let loop_at = |dir: V3| pose.pattern_with(dir, &beam).powi(2);
        let h = (8.0f64 / 2.0).to_radians();
        assert!((loop_at(V3::new(h.cos(), h.sin(), 0.0)) - 0.5).abs() < 1e-9);
        let e = (10.0f64 / 2.0).to_radians();
        assert!((loop_at(V3::new(e.cos(), 0.0, e.sin())) - 0.5).abs() < 1e-9);
        assert!((10.0 * beam.gain_ratio.powi(2).log10() - 15.0).abs() < 1e-9);
        assert!((loop_at(V3::new(1.0, 0.0, 0.0)) - 1.0).abs() < 1e-12);
    }

    /// 1 mm of radial motion must rotate the IQ phase by 4*pi*1mm/lambda (about 2.54 rad).
    #[test]
    fn phase_per_millimetre_matches_two_way_carrier() {
        let mut cfg = RadarConfig::breathing_default(0.8, 1.2);
        cfg.sweeps_per_frame = 1;
        let mut radar = radar_at_origin(cfg.clone());
        let k = (0..cfg.num_points as usize)
            .min_by(|&a, &b| {
                (cfg.point_distance_m(a) - 1.0)
                    .abs()
                    .partial_cmp(&(cfg.point_distance_m(b) - 1.0).abs())
                    .unwrap()
            })
            .unwrap();
        let big = Scatterer {
            pos: V3::new(1.0, 0.0, 0.0),
            rcs_m2: 1e3,
            reflectivity: 1.0,
            path_loss: 1.0,
        };
        let z0 = radar.frame(0.0, &One(big)).sample(0, k);
        let moved = Scatterer {
            pos: V3::new(1.001, 0.0, 0.0),
            ..big
        };
        let z1 = radar.frame(0.05, &One(moved)).sample(0, k);
        let dphi = (z1 * z0.conj()).arg() as f64;
        let expected = -4.0 * core::f64::consts::PI * 1e-3 / wavelength_m();
        let wrapped = (expected + core::f64::consts::PI).rem_euclid(2.0 * core::f64::consts::PI)
            - core::f64::consts::PI;
        assert!(
            (dphi - wrapped).abs() < 0.01,
            "dphi {dphi}, expected {wrapped}"
        );
    }

    /// Measured SNR at the echo peak must equal RLG*HWAAS*sigma*gamma/R^4.
    #[test]
    fn snr_matches_radar_loop_gain_equation() {
        let mut cfg = RadarConfig::breathing_default(0.3, 1.5);
        cfg.sweeps_per_frame = 64;
        let mut radar = radar_at_origin(cfg.clone());
        let s = Scatterer {
            pos: V3::new(1.0, 0.0, 0.0),
            rcs_m2: 0.01,
            reflectivity: 1.0,
            path_loss: 1.0,
        };
        let expected = radar.snr_linear(&s);
        // RLG 19 dB + 10log10(32) + 10log10(0.01) - 40log10(1) = 19 + 15.05 - 20 = 14.05 dB
        assert!((10.0 * expected.log10() - 14.051).abs() < 0.01);
        let k = (0..cfg.num_points as usize)
            .min_by(|&a, &b| {
                (cfg.point_distance_m(a) - 1.0)
                    .abs()
                    .partial_cmp(&(cfg.point_distance_m(b) - 1.0).abs())
                    .unwrap()
            })
            .unwrap();
        let offset = cfg.point_distance_m(k) - 1.0;
        let s_env = cfg.profile.radial_resolution_fwhm_m() / (2.0 * core::f64::consts::LN_2.sqrt());
        let env2 = (-(offset / s_env).powi(2)).exp();
        let (mut sig, mut noise, mut n_sig, mut n_noise) = (0.0f64, 0.0f64, 0usize, 0usize);
        for f in 0..50 {
            let fr = radar.frame(f as f64 * 0.05, &One(s));
            for sw in 0..fr.sweeps() {
                sig += fr.sample(sw, k).norm_sqr() as f64;
                n_sig += 1;
                // Point 0 is at 0.3 m, 0.7 m from the echo: pure noise.
                noise += fr.sample(sw, 0).norm_sqr() as f64;
                n_noise += 1;
            }
        }
        let noise_p = noise / n_noise as f64;
        let measured = (sig / n_sig as f64 - noise_p) / noise_p / env2;
        assert!((noise_p - 1.0).abs() < 0.05, "noise power {noise_p}");
        assert!(
            (10.0 * measured.log10() - 10.0 * expected.log10()).abs() < 0.3,
            "measured {measured} expected {expected}"
        );
    }

    /// A floor mirror adds the image-method paths at the bistatic ranges.
    #[test]
    fn floor_mirror_adds_bistatic_paths() {
        let cfg = vigil_core::radar::ceiling_radar_config();
        let pose = RadarPose::looking_at(V3::new(0.0, 0.0, 1.1), V3::new(0.6, 0.0, 0.15));
        let mut radar = RadarSim::new(cfg, pose, 1);
        let s = Scatterer { pos: V3::new(0.6, 0.0, 0.15), rcs_m2: 0.01, reflectivity: 0.5, path_loss: 1.0 };
        let mut direct = Vec::new();
        radar.echo_paths(&s, &mut direct);
        assert_eq!(direct.len(), 1);
        assert_eq!(direct[0].0, radar.snr_linear(&s));
        radar.mirrors.push(Mirror { point: V3::new(0.0, 0.0, 0.0), normal: V3::new(0.0, 0.0, 1.0), power_reflection: 0.15 });
        let mut all = Vec::new();
        radar.echo_paths(&s, &mut all);
        assert_eq!(all.len(), 3);
        let r = (s.pos - radar.pose.pos).norm();
        let ri = (V3::new(0.6, 0.0, -0.15) - radar.pose.pos).norm();
        assert!((all[1].1 - 0.5 * (r + ri)).abs() < 1e-12);
        assert!((all[2].1 - ri).abs() < 1e-12);
        assert!(all[1].0 < all[0].0 && all[2].0 < all[1].0);
    }

    /// The range profile must peak at the point nearest the scatterer.
    #[test]
    fn range_peak_at_target() {
        let cfg = RadarConfig::breathing_default(0.3, 1.5);
        let mut radar = radar_at_origin(cfg.clone());
        let s = Scatterer {
            pos: V3::new(0.9, 0.0, 0.0),
            rcs_m2: 1.0,
            reflectivity: 1.0,
            path_loss: 1.0,
        };
        let fr = radar.frame(0.0, &One(s));
        let mean = fr.mean_sweep();
        let k = (0..mean.len())
            .max_by(|&a, &b| mean[a].norm_sqr().partial_cmp(&mean[b].norm_sqr()).unwrap())
            .unwrap();
        assert!(
            (cfg.point_distance_m(k) - 0.9).abs()
                <= 0.5 * cfg.step_length as f64 * vigil_core::radar::POINT_SPACING_M + 1e-9
        );
    }
}
