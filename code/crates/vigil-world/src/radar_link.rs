//! Radar channels: the vigil-sim signal model (sensor simulation, here) with
//! the world as the scene, feeding the product's vigil-radar breathing
//! pipeline through a [`RadarDspPort`]: in-process, or on the node the radar
//! belongs to (the room node, the robot) over the product bus.

use crate::breathing::BreathingState;
use crate::radar_trace::{TraceRecorder, TRACE_DT_S};
use crate::resident::body_points::TorsoPoints;
use vigil_contract::RadarTrace;
use vigil_core::radar::{RadarConfig, RadarFrame};
use vigil_core::state::BreathingEstimate;
use vigil_nodes::radar_dsp::RadarDspOut;
use vigil_sim::radar::{Beam, RadarPose, RadarScene, RadarSim, Scatterer};
use vigil_sim::vec3::V3;

/// The product's breathing pipeline in this process (a [`RadarDspPort`]).
pub use vigil_nodes::radar_dsp::RadarDsp;
/// Measured agreement of reported estimates with truth (vigil-radar), for recording checks.
pub use vigil_radar::breathing::VALIDATED_LOA_BPM;

/// Where a channel's frames are processed: the product's breathing pipeline.
pub trait RadarDspPort {
    /// (Re)start the pipeline for this radar configuration.
    fn configure(&mut self, cfg: RadarConfig);
    /// One frame through the pipeline.
    fn push(&mut self, frame: RadarFrame) -> RadarDspOut;
}

impl RadarDspPort for vigil_nodes::radar_dsp::RadarDsp {
    fn configure(&mut self, cfg: RadarConfig) {
        vigil_nodes::radar_dsp::RadarDsp::configure(self, cfg);
    }
    fn push(&mut self, frame: RadarFrame) -> RadarDspOut {
        vigil_nodes::radar_dsp::RadarDsp::push(self, &frame)
    }
}

/// Body and material values for the radar scene [M]; the same mid-range set
/// the sweep report uses (docs/results/radar_breathing_sweep.md).
const BODY_RCS_M2: f64 = 0.01;
const BODY_REFLECTIVITY: f64 = 0.5;

/// The world as the radar sees it during one frame.
pub struct WorldRadarScene<'a> {
    pub torso: TorsoPoints,
    pub breathing: &'a BreathingState,
    /// Simulation time the breathing state refers to.
    pub t_ref: f64,
    /// Two-way loss through bedding (1 = none).
    pub cover_loss: f64,
    pub fixed: Vec<Scatterer>,
    pub person_present: bool,
}

impl RadarScene for WorldRadarScene<'_> {
    fn scatterers_at(&self, t: f64, out: &mut Vec<Scatterer>) {
        out.extend_from_slice(&self.fixed);
        if !self.person_present {
            return;
        }
        let ahead = t - self.t_ref;
        let n = self.torso.normal;
        out.push(Scatterer {
            pos: self.torso.chest + n * self.breathing.chest_m(ahead),
            rcs_m2: BODY_RCS_M2,
            reflectivity: BODY_REFLECTIVITY,
            path_loss: self.cover_loss,
        });
        out.push(Scatterer {
            pos: self.torso.abdomen + n * self.breathing.abdomen_m(ahead),
            rcs_m2: BODY_RCS_M2,
            reflectivity: BODY_REFLECTIVITY,
            path_loss: self.cover_loss,
        });
    }
}

pub struct RadarChannel {
    pub id: String,
    sim: RadarSim,
    next_frame_s: f64,
    active: bool,
    trace: TraceRecorder,
}

/// Everything a `RadarChannel` has become, for the simulator's checkpoint: the
/// radar's own state, its sweep schedule, whether it runs, and its trace so far.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct RadarChannelState {
    sim: vigil_sim::radar::RadarSimState,
    next_frame_s: f64,
    active: bool,
    trace: TraceRecorder,
}

impl RadarChannel {
    /// Its trace has an open segment.
    pub fn trace_segment_open(&self) -> bool {
        self.trace.segment_open()
    }
}

impl RadarChannel {
    pub fn state(&self) -> RadarChannelState {
        let RadarChannel { id: _, sim, next_frame_s, active, trace } = self;
        RadarChannelState { sim: sim.state(), next_frame_s: *next_frame_s, active: *active, trace: trace.clone() }
    }

    /// Continue from `s` (`state` of a channel built as this one was).
    pub fn set_state(&mut self, s: RadarChannelState) {
        let RadarChannelState { sim, next_frame_s, active, trace } = s;
        self.sim.set_state(sim);
        self.next_frame_s = next_frame_s;
        self.active = active;
        self.trace = trace;
    }

    /// The channel starts active; its pipeline must be configured with
    /// [`RadarChannel::config`] before the first step.
    pub fn new(id: &str, cfg: RadarConfig, beam: Beam, pose: RadarPose, seed: u64) -> Self {
        let mut sim = RadarSim::new(cfg.clone(), pose, seed);
        sim.beam = beam;
        // With the room's mirrors each scatterer has several echo paths; skip the
        // terms below 1e-13 of an echo (vigil_sim::radar) to keep nights fast.
        sim.envelope_cutoff_sigmas = 8.0;
        RadarChannel {
            trace: TraceRecorder::new(id, cfg.frame_rate_hz, TRACE_DT_S),
            id: id.into(),
            sim,
            next_frame_s: 0.0,
            active: true,
        }
    }

    /// The radar's configuration (what its pipeline is configured with).
    pub fn config(&self) -> &RadarConfig {
        &self.sim.cfg
    }

    pub fn set_pose(&mut self, pos: V3, look_at: V3) {
        self.sim.pose = RadarPose::looking_at(pos, look_at);
    }

    /// The room's large reflecting planes (image-method multipath; see [`room_mirrors`]).
    pub fn set_mirrors(&mut self, mirrors: Vec<vigil_sim::radar::Mirror>) {
        self.sim.mirrors = mirrors;
    }

    pub fn snr_db(&self, chest: V3, cover_loss: f64) -> f64 {
        let s = Scatterer {
            pos: chest,
            rcs_m2: BODY_RCS_M2,
            reflectivity: BODY_REFLECTIVITY,
            path_loss: cover_loss,
        };
        10.0 * self.sim.snr_linear(&s).max(1e-12).log10()
    }

    /// Switch measuring on or off. Turning it on restarts the pipeline cleanly.
    pub fn set_active(&mut self, on: bool, t: f64, dsp: &mut dyn RadarDspPort) {
        if on && !self.active {
            dsp.configure(self.sim.cfg.clone());
            self.next_frame_s = t;
        }
        if on != self.active {
            self.trace.close();
        }
        self.active = on;
    }

    /// Sample period of the recorded pipeline trace (default 0.1 s), seconds.
    pub fn set_trace_dt(&mut self, dt_s: f64) {
        self.trace = TraceRecorder::new(&self.id, self.sim.cfg.frame_rate_hz, dt_s);
    }

    /// The pipeline's internal signals recorded so far (resets the trace).
    pub fn take_trace(&mut self) -> RadarTrace {
        self.trace.take()
    }

    /// Produce every frame due by time `t` (sensor simulation), each through
    /// the pipeline `dsp`; returns a new estimate if one appears.
    pub fn step(&mut self, t: f64, scene: &WorldRadarScene, dsp: &mut dyn RadarDspPort) -> Option<BreathingEstimate> {
        if !self.active {
            return None;
        }
        let mut out = None;
        while self.next_frame_s <= t {
            let frame = self.sim.frame(self.next_frame_s, scene);
            let step = dsp.push(frame);
            self.trace.after_push(self.next_frame_s, step.series_last, step.centre_distance_m);
            if let Some(e) = step.estimate {
                if let Some(psd) = step.psd {
                    self.trace.on_estimate(t as f32, &psd.into(), Some(&e));
                }
                out = Some(e);
            }
            self.next_frame_s += 1.0 / self.sim.cfg.frame_rate_hz;
        }
        out
    }
}

/// The ceiling breathing radar's antenna: a 20 mm lens, the option with the
/// highest 5th-percentile chest SNR over lying positions (vigil-vitals-lab
/// `vigil_radar_coverage`; docs/results/radar_vitals.md). Aperture efficiency [M].
pub fn ceiling_radar_beam() -> Beam {
    Beam::lens(0.020, 0.5)
}

fn segment_distance(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let u = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let (qx, qy) = (a[0] + u * dx, a[1] + u * dy);
    ((p[0] - qx).powi(2) + (p[1] - qy).powi(2)).sqrt()
}

/// The bed as an installer measures it: footprint and mattress height from
/// the layout, the head end taken as the end nearer a wall (beds stand with
/// the headboard against one) [D].
pub fn bed_footprint(layout: &vigil_contract::Layout) -> Option<vigil_sim::radar_mount::BedFootprint> {
    let bed = layout.furniture.iter().find(|f| f.kind == vigil_contract::FurnitureKind::Bed)?;
    let (sx, sy) = (bed.size_m[0] as f64, bed.size_m[1] as f64);
    let yaw = bed.yaw_rad as f64 + if sx >= sy { 0.0 } else { core::f64::consts::FRAC_PI_2 };
    let (length, width) = (sx.max(sy), sx.min(sy));
    let axis = [yaw.cos(), yaw.sin()];
    let c = [bed.position[0] as f64, bed.position[1] as f64];
    let end = |s: f64| [c[0] + s * axis[0] * length / 2.0, c[1] + s * axis[1] * length / 2.0];
    let wall_gap = |p: [f64; 2]| {
        layout
            .walls
            .iter()
            .map(|w| segment_distance(p, [w.a[0] as f64, w.a[1] as f64], [w.b[0] as f64, w.b[1] as f64]))
            .fold(f64::INFINITY, f64::min)
    };
    let head_sign = if wall_gap(end(-1.0)) <= wall_gap(end(1.0)) { -1.0 } else { 1.0 };
    Some(vigil_sim::radar_mount::BedFootprint {
        centre: c,
        head_to_foot: [-head_sign * axis[0], -head_sign * axis[1]],
        length_m: length,
        width_m: width,
        mattress_m: bed.size_m[2] as f64,
    })
}

/// The ceiling radar commissioned over the layout's bed (vigil_sim::radar_mount).
pub fn commissioned_ceiling_radar(layout: &vigil_contract::Layout) -> Option<vigil_sim::radar_mount::CeilingRadarMount> {
    bed_footprint(layout).map(|b| vigil_sim::radar_mount::above_bed(&b, layout.ceiling_height_m as f64))
}

/// Large reflecting planes near the bed for the radar's image-method
/// multipath: the floor, and walls within 1.5 m of the bed's centre [D].
/// Power reflection coefficients at 60 GHz: floor 0.15, walls 0.10 [M].
pub fn room_mirrors(layout: &vigil_contract::Layout) -> Vec<vigil_sim::radar::Mirror> {
    let mut m = vec![vigil_sim::radar::Mirror { point: V3::new(0.0, 0.0, 0.0), normal: V3::new(0.0, 0.0, 1.0), power_reflection: 0.15 }];
    if let Some(b) = bed_footprint(layout) {
        for w in &layout.walls {
            let (a, e) = ([w.a[0] as f64, w.a[1] as f64], [w.b[0] as f64, w.b[1] as f64]);
            if segment_distance(b.centre, a, e) > 1.5 {
                continue;
            }
            let (dx, dy) = (e[0] - a[0], e[1] - a[1]);
            let l = (dx * dx + dy * dy).sqrt();
            if l <= 0.0 {
                continue;
            }
            // Normal pointing towards the bed.
            let mut n = V3::new(-dy / l, dx / l, 0.0);
            if (b.centre[0] - a[0]) * n.x + (b.centre[1] - a[1]) * n.y < 0.0 {
                n = n * -1.0;
            }
            m.push(vigil_sim::radar::Mirror { point: V3::new(a[0], a[1], 0.0), normal: n, power_reflection: 0.10 });
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resident::body_points::torso;
    use vigil_contract::Posture;

    /// The night apartment's bed: head at the x = 0 wall, so the radar goes
    /// 0.576 m along the bed from x = 0.125, over the bed's centre line.
    #[test]
    fn commissioning_uses_the_bed_and_its_head_wall() {
        let apt = crate::apartment::build();
        let b = bed_footprint(&apt.layout).expect("bed");
        assert!((b.head_to_foot[0] - 1.0).abs() < 1e-9, "{:?}", b.head_to_foot);
        let m = commissioned_ceiling_radar(&apt.layout).unwrap();
        let from_head = m.pos.x - (b.centre[0] - b.length_m / 2.0);
        assert!((from_head - vigil_sim::radar_mount::nominal_chest_from_head_end_m()).abs() < 1e-6);
        assert!((m.pos.y - b.centre[1]).abs() < 1e-9);
        assert!(!room_mirrors(&apt.layout).is_empty());
    }

    /// The recorded trace is the pipeline's own band-passed series, decimated:
    /// the open segment ends with exactly the processor's current window.
    #[test]
    fn trace_is_the_pipelines_series_decimated() {
        let body = torso([1.0, 1.0], 0.0, Posture::Lying, 0.55);
        let mut breathing = BreathingState::new(15.0, 0.005);
        let above = body.chest + V3::new(0.0, 0.0, 1.0);
        let mut ch = RadarChannel::new(
            "test",
            RadarConfig::breathing_default(0.3, 2.0),
            Beam::lens(0.030, 0.5),
            RadarPose::looking_at(above, body.chest),
            3,
        );
        let mut dsp = vigil_nodes::radar_dsp::RadarDsp::default();
        dsp.configure(ch.config().clone());
        let (dt, steps) = (0.01, 4000);
        let mut estimates = 0;
        for i in 0..steps {
            let t = i as f64 * dt;
            breathing.step(t, dt);
            let scene = WorldRadarScene {
                torso: body,
                breathing: &breathing,
                t_ref: t,
                cover_loss: 1.0,
                fixed: vec![],
                person_present: true,
            };
            estimates += ch.step(t, &scene, &mut dsp).is_some() as usize;
        }
        assert!(estimates >= 1, "no estimate in {} s", steps as f64 * dt);
        let window = dsp.last_series().expect("estimating").to_vec();
        let n = ch.trace.open_samples().expect("open segment");
        let trace = ch.take_trace();
        assert_eq!(trace.spectra.len(), estimates);
        let seg = trace.segments.last().unwrap();
        assert_eq!(seg.displacement_mm.len(), n.div_ceil(2));
        let mut compared = 0;
        for (k, y) in window.iter().enumerate() {
            let idx = n - window.len() + k;
            if idx.is_multiple_of(2) {
                let mm = (y * 1e3 / 1e-3).round() * 1e-3;
                assert_eq!(seg.displacement_mm[idx / 2], mm as f32, "sample {idx}");
                compared += 1;
            }
        }
        assert!(compared >= window.len() / 2);
    }
}
