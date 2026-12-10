//! The room-node runtime over real IPC: a producer pushes the simulator's
//! radar frames into the feed service, the runtime's radar loop sends each to
//! the ceiling-node process, and every breathing estimate reaches the uplink,
//! the same as the frames give in-process.

mod common;

use common::{frames, ns_dir, spawn_nodes};
use std::any::Any;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use vigil_nodes::bus::{IpcBus, LocalBus, ProductBus};
use vigil_nodes::msg::{CareRep, CeilingRep, CeilingReq, MonoS};
use vigil_nodes::radar_dsp::RadarDspOut;
use vigil_nodes::runtime::{self, Uplink};
use vigil_nodes::sources::{serve_feed, FeedClient, RadarSample, SensorFrame};

/// What the runtime handed to its uplink, in order.
#[derive(Clone, Default)]
struct Recorded(Arc<Mutex<Vec<(MonoS, String)>>>);

impl Uplink for Recorded {
    fn care(&mut self, t: MonoS, rep: &CareRep) -> io::Result<()> {
        self.0.lock().unwrap().push((t, format!("care {rep:?}")));
        Ok(())
    }
    fn breathing(&mut self, t: MonoS, out: &RadarDspOut) -> io::Result<()> {
        self.0.lock().unwrap().push((t, format!("breathing {:?}", out.estimate)));
        Ok(())
    }
    fn answer(&mut self, t: MonoS, a: &vigil_nodes::command::Answer) -> io::Result<()> {
        self.0.lock().unwrap().push((t, format!("answer {a:?}")));
        Ok(())
    }
}

#[test]
fn radar_frames_through_the_feed_reach_the_uplink_as_in_process() {
    let (cfg, frames) = frames();
    let rate = cfg.frame_rate_hz;
    // In-process: the same frames straight into a ceiling node.
    let mut local = LocalBus::default();
    local.ceiling(CeilingReq::Configure(cfg.clone())).unwrap();
    let want: Vec<(MonoS, String)> = frames
        .iter()
        .enumerate()
        .filter_map(|(k, f)| match local.ceiling(CeilingReq::Radar(f.clone())).unwrap().rep {
            CeilingRep::Radar(out) if out.estimate.is_some() => Some((MonoS::new(k as f64 / rate), format!("breathing {:?}", out.estimate))),
            _ => None,
        })
        .collect();
    assert!(!want.is_empty(), "the frames give breathing estimates");

    // The runtime: node processes, the feed service, a producer thread.
    let dir = ns_dir();
    spawn_nodes(&dir);
    IpcBus::new(Some(&dir)).ceiling(CeilingReq::Configure(cfg)).unwrap();
    let (camera, radar) = serve_feed(Some(&dir));
    let producer_dir = dir.clone();
    let producer = move || {
        let mut feed = common::wait_connect(|| FeedClient::open(Some(&producer_dir)));
        for (k, frame) in frames.into_iter().enumerate() {
            feed.push(SensorFrame::Radar(RadarSample { t: MonoS::new(k as f64 / rate), frame })).unwrap();
        }
        feed.push(SensorFrame::End).unwrap();
    };
    let recorded = Recorded::default();
    let (bus_dir, up) = (dir.clone(), recorded.clone());
    let stats = common::fed::run(producer, move || runtime::run(camera, Some(radar), move || Box::new(IpcBus::new(Some(&bus_dir))), Box::new(up))).unwrap();

    assert_eq!(*recorded.0.lock().unwrap(), want, "the runtime's breathing estimates differ from in-process");
    assert_eq!(stats.camera_frames, 0);
    assert_eq!(stats.breathing_estimates, want.len() as u64);
}

/// A feed whose producer pushes 1 s of radar frames and then calls `stop`
/// instead of pushing End, and the runtime on it (its frames to a ceiling
/// node in this process), waited for within `bound` (common/fed.rs) on a
/// thread of its own, so that a wait that hangs fails the test at `limit`
/// instead of hanging it. Returns the panic the wait failed with, and when.
fn stops_before_end(bound: Duration, limit: Duration, stop: impl FnOnce() + Send + 'static) -> (Box<dyn Any + Send>, Duration) {
    let (cfg, frames) = common::frames_for(1.0);
    let rate = cfg.frame_rate_hz;
    let dir = ns_dir();
    let (camera, radar) = serve_feed(Some(&dir));
    let producer = move || {
        let mut feed = common::wait_connect(|| FeedClient::open(Some(&dir)));
        for (k, frame) in frames.into_iter().enumerate() {
            feed.push(SensorFrame::Radar(RadarSample { t: MonoS::new(k as f64 / rate), frame })).unwrap();
        }
        stop();
    };
    let bus = move || -> Box<dyn ProductBus + Send> {
        let mut local = LocalBus::default();
        local.ceiling(CeilingReq::Configure(cfg.clone())).unwrap();
        Box::new(local)
    };
    let run = move || runtime::run(camera, Some(radar), bus, Box::new(Recorded::default()));
    let (tx, rx) = mpsc::channel();
    let t0 = Instant::now();
    thread::spawn(move || drop(tx.send(panic::catch_unwind(AssertUnwindSafe(move || common::fed::run_within(bound, producer, run))))));
    let ended = rx.recv_timeout(limit).unwrap_or_else(|_| panic!("the wait did not end within {limit:?}"));
    (ended.expect_err("the run ended although its producer did not push End"), t0.elapsed())
}

/// A producer that fails before End (here a planted panic after its frames,
/// in place of a connect that gave up or a push that failed) fails the run
/// with its own panic at once: the runtime still waits on the feed, but the
/// test no longer does.
#[test]
fn a_producer_that_panics_before_end_fails_the_run_with_its_panic() {
    const PLANTED: &str = "the producer stops before End";
    let (failed, took) = stops_before_end(common::fed::BOUND, 2 * common::fed::BOUND, || panic::panic_any(PLANTED));
    assert_eq!(failed.downcast_ref::<&str>(), Some(&PLANTED), "the run failed, but not with the producer's panic");
    assert!(took < common::fed::BOUND, "the producer's panic failed the run only after {took:?}");
}

/// A producer that never ends (here it waits, after its frames, on a channel
/// this test keeps open) fails the run at its bound, naming the producer.
#[test]
fn a_producer_that_never_ends_fails_the_run_at_the_bound() {
    let bound = Duration::from_secs(2);
    let (_open, never) = mpsc::channel::<()>();
    let (failed, took) = stops_before_end(bound, Duration::from_secs(120), move || {
        let _ = never.recv();
    });
    assert_eq!(failed.downcast_ref::<String>().map(String::as_str), Some("the producer did not end within 2s"), "the run failed, but not at its bound");
    assert!(took >= bound, "the run failed after {took:?}, before its bound");
}
