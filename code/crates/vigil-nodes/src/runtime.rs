//! The room-node runtime: what drives the room node's product processes on a
//! device. In the HIL closed loop vigil-world drives them through the product
//! bus; on a real room node nothing else would, so this process does, with
//! the same product calls:
//!
//! - camera loop: [`CameraSource`] → ceiling node (perception) → care node
//!   (observe, with what the camera perceived) → [`Uplink`];
//! - radar loop: [`RadarSource`] → ceiling node (radar DSP) → [`Uplink`]
//!   (each breathing estimate).
//!
//! Each loop has its own connections to the node processes (vigil-ipc on QNX:
//! MsgSend), so the 20 Hz radar never waits behind a 5 Hz inference. Staff
//! commands from the site take a path of their own in the same process
//! (command.rs `serve_forever`, started by room-node): the site link, the
//! command gate, the care node, and the answers to the same [`Uplink`].

use crate::bus::ProductBus;
use crate::msg::{CareRep, CareReq, CeilingRep, CeilingReq, ObservationMsg};
use crate::radar_dsp::RadarDspOut;
use crate::sources::{CameraSource, RadarSource};
use serde::Serialize;
use std::io;
use std::sync::{Arc, Mutex};
use std::thread;
use vigil_core::state::Role;
use vigil_core::time::MonoS;

/// Where the room node's outputs go, each at its time on the node's clock. On
/// the device: the site link (vigil-sitelink: enqueue into the durable uplink outbox).
pub trait Uplink: Send {
    /// One care reply: its alerts and episode changes.
    fn care(&mut self, t: MonoS, rep: &CareRep) -> io::Result<()>;
    /// One breathing estimate of the ceiling radar.
    fn breathing(&mut self, t: MonoS, out: &RadarDspOut) -> io::Result<()>;
    /// The node's answer to a staff command (`UplinkBody::CommandResult`, command.rs).
    fn answer(&mut self, t: MonoS, a: &crate::command::Answer) -> io::Result<()>;
}

/// What a run handled (printed by room-node when its sources end).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RuntimeStats {
    pub camera_frames: u64,
    pub care_alerts: u64,
    pub radar_frames: u64,
    pub breathing_estimates: u64,
}

fn product(what: &str, e: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("room-node: {what}: {e}"))
}

/// Camera frames until the source ends: perception, then the care rules on
/// what was perceived (the same observation vigil-world's care tick builds).
pub fn camera_loop(src: &mut dyn CameraSource, bus: &mut dyn ProductBus, up: &Mutex<Box<dyn Uplink>>) -> io::Result<RuntimeStats> {
    let mut stats = RuntimeStats::default();
    while let Some(frame) = src.next_frame()? {
        // Perception keeps its own f32 frame time (vigil-perception's tracker).
        let out = match bus.ceiling(CeilingReq::Camera { t: frame.t.secs() as f32, pixels: frame.pixels })?.rep {
            CeilingRep::Camera(Ok(out)) => out,
            CeilingRep::Camera(Err(e)) => return Err(product(&format!("perception at t = {:.2} s", frame.t), e)),
            other => return Err(product("camera frame", format!("unexpected reply {other:?}"))),
        };
        let resident_pos = out.frame.people.iter().find(|p| p.role == Role::Resident).and_then(|p| p.position);
        let obs = ObservationMsg {
            t: frame.t,
            clock_s: frame.clock_s,
            state: out.frame.resident_state,
            aid_distance_m: out.aid_distance_m,
            aid_distance_bound_m: out.aid_distance_bound_m,
            resident_pos,
        };
        let rep = bus.care(CareReq::Observe(obs))?.rep;
        stats.camera_frames += 1;
        stats.care_alerts += rep.alerts.len() as u64;
        up.lock().map_err(|_| product("uplink", "poisoned"))?.care(frame.t, &rep)?;
    }
    Ok(stats)
}

/// Radar frames until the source ends: the breathing pipeline, and each
/// estimate it gives to the uplink.
pub fn radar_loop(src: &mut dyn RadarSource, bus: &mut dyn ProductBus, up: &Mutex<Box<dyn Uplink>>) -> io::Result<RuntimeStats> {
    let mut stats = RuntimeStats::default();
    while let Some(sample) = src.next_frame()? {
        let out = match bus.ceiling(CeilingReq::Radar(sample.frame))?.rep {
            CeilingRep::Radar(out) => out,
            other => return Err(product("radar frame", format!("unexpected reply {other:?}"))),
        };
        stats.radar_frames += 1;
        if out.estimate.is_some() {
            stats.breathing_estimates += 1;
            up.lock().map_err(|_| product("uplink", "poisoned"))?.breathing(sample.t, &out)?;
        }
    }
    Ok(stats)
}

/// Both loops until their sources end; `bus` makes one product bus per loop.
/// Without a radar source (a device whose radar source is not built), only
/// the camera loop runs.
pub fn run<C, R>(
    mut camera: C,
    radar: Option<R>,
    bus: impl Fn() -> Box<dyn ProductBus + Send>,
    up: Box<dyn Uplink>,
) -> io::Result<RuntimeStats>
where
    C: CameraSource,
    R: RadarSource + Send + 'static,
{
    let up = Arc::new(Mutex::new(up));
    let radar_thread = radar.map(|mut r| {
        let (mut b, u) = (bus(), up.clone());
        thread::spawn(move || radar_loop(&mut r, b.as_mut(), &u))
    });
    let mut cam = camera_loop(&mut camera, bus().as_mut(), &up)?;
    if let Some(t) = radar_thread {
        let r = t.join().map_err(|_| product("radar loop", "panicked"))??;
        cam.radar_frames = r.radar_frames;
        cam.breathing_estimates = r.breathing_estimates;
    }
    Ok(cam)
}
