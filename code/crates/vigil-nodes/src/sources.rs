//! Sensor sources for the room-node runtime (runtime.rs).
//!
//! The runtime reads camera frames and radar frames through two traits and
//! never knows where they come from. On a device, camd (vigil-camd: QNX
//! Video Capture) produces the camera frames; in the HIL, the simulator does,
//! through the gateway (`HostReq::Feed`). Both push into the runtime's feed
//! service ([`names::ROOM_FEED`]), so the same runtime and the same product
//! processes run downstream in either case.
//!
//! The radar's device source is xm125d (vigil-xm125): an Acconeer XM125
//! running Acconeer's Exploration Server on RP1 UART0, through libxm125
//! (code/qnx-drivers/xm125, docs/qnx/DRIVERS.md); no Acconeer RSS library on
//! the host. In the HIL the simulator's IQ frames arrive through the same feed.

use crate::names;
use crate::node::{Envelope, EnvelopeRep, Node};
use crate::serve::{self, BadRequest};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::thread;
use vigil_core::radar::RadarFrame;
use vigil_core::time::MonoS;
use vigil_ipc::Client;

/// The device's frame time: seconds on CLOCK_MONOTONIC (since boot, on QNX
/// and Linux), read when a producer (camd, xm125d) takes a frame. It is the
/// E-Call bridge's time base (vigil_ecall::serial::monotonic_s), and it does
/// not restart with the producer, so when the supervisor restarts camd or
/// xm125d the care rules' time keeps running instead of going back to 0.
/// MonoS: f64 seconds, so the stamp stays exact over the device's uptime.
pub fn device_clock_s() -> MonoS {
    MonoS::new(vigil_ecall::serial::monotonic_s())
}

/// One camera frame: 8-bit IR intensity, `vigil_perception::spec::CAMERA_W`
/// × `CAMERA_H`, row-major.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraFrame {
    /// When the frame was taken: on the device, `device_clock_s`; in the HIL,
    /// seconds since the episode start.
    pub t: MonoS,
    /// Seconds since local midnight when the frame was taken (the care rules' night window).
    pub clock_s: f32,
    pub pixels: Vec<u8>,
}

/// One radar frame (vigil-core's IQ sweep) and when it was taken.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RadarSample {
    /// When the frame was taken: on the device, `device_clock_s`; in the HIL,
    /// seconds since the episode start.
    pub t: MonoS,
    pub frame: RadarFrame,
}

/// What a producer pushes into the feed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SensorFrame {
    Camera(CameraFrame),
    Radar(RadarSample),
    /// The producer has no more frames (the HIL episode ended).
    End,
}

pub trait CameraSource {
    /// The next frame; `None` once the source has ended.
    fn next_frame(&mut self) -> io::Result<Option<CameraFrame>>;
}

pub trait RadarSource {
    /// The next frame; `None` once the source has ended.
    fn next_frame(&mut self) -> io::Result<Option<RadarSample>>;
}

/// Frames queued between a producer's MsgSend and the runtime. When full, the
/// producer's send waits, so a slow runtime slows its producer instead of
/// dropping frames.
const FEED_DEPTH: usize = 64;

struct FeedNode {
    camera: SyncSender<Option<CameraFrame>>,
    radar: SyncSender<Option<RadarSample>>,
}

impl Node for FeedNode {
    type Req = SensorFrame;
    type Rep = ();

    fn handle(&mut self, frame: SensorFrame) {
        // A send fails only once the runtime's loops have ended; the frame is
        // then not needed.
        match frame {
            SensorFrame::Camera(f) => drop(self.camera.send(Some(f))),
            SensorFrame::Radar(r) => drop(self.radar.send(Some(r))),
            SensorFrame::End => {
                let _ = self.camera.send(None);
                let _ = self.radar.send(None);
            }
        }
    }
}

/// The runtime's camera input from the feed.
pub struct FeedCamera(Receiver<Option<CameraFrame>>);
/// The runtime's radar input from the feed.
pub struct FeedRadar(Receiver<Option<RadarSample>>);

impl CameraSource for FeedCamera {
    fn next_frame(&mut self) -> io::Result<Option<CameraFrame>> {
        Ok(self.0.recv().ok().flatten())
    }
}

impl RadarSource for FeedRadar {
    fn next_frame(&mut self) -> io::Result<Option<RadarSample>> {
        Ok(self.0.recv().ok().flatten())
    }
}

/// Serve the feed under [`names::ROOM_FEED`] (in `dir` on Linux) on its own
/// thread; returns the runtime's two inputs.
pub fn serve_feed(dir: Option<&Path>) -> (FeedCamera, FeedRadar) {
    let (camera_tx, camera_rx) = sync_channel(FEED_DEPTH);
    let (radar_tx, radar_rx) = sync_channel(FEED_DEPTH);
    let dir: Option<PathBuf> = dir.map(Path::to_path_buf);
    thread::spawn(move || {
        let mut node = FeedNode { camera: camera_tx, radar: radar_tx };
        if let Err(e) = serve::serve(names::ROOM_FEED, dir.as_deref(), &mut node) {
            eprintln!("room feed: {e}");
        }
    });
    (FeedCamera(camera_rx), FeedRadar(radar_rx))
}

/// A producer's end of the feed (camd, or the gateway in the HIL).
pub struct FeedClient {
    client: Client,
}

impl FeedClient {
    pub fn open(dir: Option<&Path>) -> io::Result<Self> {
        let client = match dir {
            Some(d) => Client::open_in(d, names::ROOM_FEED)?,
            None => Client::open(names::ROOM_FEED)?,
        };
        Ok(FeedClient { client })
    }

    /// Hand one frame to the runtime (returns once it is queued).
    pub fn push(&mut self, frame: SensorFrame) -> io::Result<()> {
        let rep: Result<EnvelopeRep<()>, BadRequest> = self.client.call(&Envelope::Work(frame))?;
        match rep {
            Ok(EnvelopeRep::Work { .. }) => Ok(()),
            Ok(EnvelopeRep::Echo(_)) => Err(io::Error::new(io::ErrorKind::InvalidData, "room feed: echo reply to a frame")),
            Err(e) => Err(io::Error::new(io::ErrorKind::InvalidData, format!("room feed refused the frame: {e:?}"))),
        }
    }
}
