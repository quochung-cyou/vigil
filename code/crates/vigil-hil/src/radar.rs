//! Identical-IQ radar runs: vigil-sim synthesises the 60 GHz frames of a
//! person breathing in bed (the same scenario builder as vigil-bench), the
//! ceiling node's breathing pipeline turns them into estimates. Run through
//! two buses, the inputs are bit-identical, so any output difference comes
//! from where the product ran.

use serde::{Deserialize, Serialize};
use std::io;
use vigil_nodes::bus::ProductBus;
use vigil_nodes::msg::{CeilingRep, CeilingReq};
use vigil_radar::breathing::BreathingConfig;
use vigil_sim::radar::Beam;
use vigil_sim::scenario::BedsideBreathing;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RadarCase {
    pub rate_bpm: f64,
    pub distance_m: f64,
    /// A 30 mm lens (the room node's earlier antenna; vigil-world now uses a 20 mm lens,
    /// `radar_link::ceiling_radar_beam`), else the bare chip. The QNX open-loop cases use these.
    pub lens: bool,
}

impl RadarCase {
    pub fn scenario(&self) -> BedsideBreathing {
        BedsideBreathing {
            rate_bpm: self.rate_bpm,
            distance_m: self.distance_m,
            beam: if self.lens { Beam::lens(0.030, 0.5) } else { Beam::on_chip() },
            seed: (self.rate_bpm * 7.0 + self.distance_m * 101.0) as u64 + if self.lens { 1 } else { 0 },
            ..BedsideBreathing::default()
        }
    }
}

/// A spread of rates and distances across the room node's working range.
pub fn default_cases() -> Vec<RadarCase> {
    let mut v = Vec::new();
    for rate_bpm in [8.0, 15.0, 24.0] {
        for distance_m in [1.0, 1.8, 2.4] {
            v.push(RadarCase { rate_bpm, distance_m, lens: true });
        }
    }
    v
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EstimateOut {
    pub t: f64,
    pub rate_bpm: f32,
    pub quality: f32,
    pub distance_m: f32,
    pub truth_bpm: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RadarRun {
    pub case: RadarCase,
    pub frames: usize,
    /// Encoded size of one radar frame on the wire.
    pub frame_bytes: usize,
    pub estimates: Vec<EstimateOut>,
    pub node_ns: Vec<u64>,
    pub ipc_ns: Vec<u64>,
    pub total_ns: Vec<u64>,
}

pub fn run_case(bus: &mut dyn ProductBus, case: RadarCase, duration_s: f64) -> io::Result<RadarRun> {
    let sc = case.scenario();
    let (mut radar, scene) = sc.build();
    let rcfg = radar.cfg.clone();
    let person = scene.people[0].clone();
    let window = BreathingConfig::default().time_series_length_s;
    match bus.ceiling(CeilingReq::Configure(rcfg.clone()))?.rep {
        CeilingRep::Configured => {}
        other => return Err(io::Error::other(format!("configure: {other:?}"))),
    }
    let frames = (duration_s * rcfg.frame_rate_hz) as usize;
    let mut out = RadarRun {
        case,
        frames,
        frame_bytes: 0,
        estimates: Vec::new(),
        node_ns: Vec::with_capacity(frames),
        ipc_ns: Vec::with_capacity(frames),
        total_ns: Vec::with_capacity(frames),
    };
    let times: Vec<f64> = (0..frames).map(|f| f as f64 / rcfg.frame_rate_hz).collect();
    for chunk in times.chunks(RADAR_BATCH) {
        let reqs: Vec<CeilingReq> = chunk
            .iter()
            .map(|&t| {
                let frame = radar.frame(t, &scene);
                if out.frame_bytes == 0 {
                    out.frame_bytes = postcard::to_allocvec(&frame).map(|b| b.len()).unwrap_or(0);
                }
                CeilingReq::Radar(frame)
            })
            .collect();
        for (&t, r) in chunk.iter().zip(bus.ceiling_batch(reqs)?) {
            out.node_ns.push(r.node_ns);
            if let Some(ns) = r.ipc_ns {
                out.ipc_ns.push(ns);
            }
            out.total_ns.push(r.total_ns);
            match r.rep {
                CeilingRep::Radar(step) => {
                    if let Some(e) = step.estimate {
                        out.estimates.push(EstimateOut {
                            t,
                            rate_bpm: e.rate_bpm,
                            quality: e.quality,
                            distance_m: e.distance_m,
                            truth_bpm: person.breathing.mean_rate_bpm(t - window, t),
                        });
                    }
                }
                other => return Err(io::Error::other(format!("radar frame: {other:?}"))),
            }
        }
    }
    Ok(out)
}

/// Radar frames per transport round trip (each still its own call on the node).
pub const RADAR_BATCH: usize = 100;
