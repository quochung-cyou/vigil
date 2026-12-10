//! `HostReq::Feed`, the HIL's sensor frames into the room-node runtime's feed,
//! is taken only by a gateway started with `--hil-feed` (ledger N-21). Any
//! other gateway answers it with an error and pushes nothing, so an allowed
//! host cannot put camera frames into a product runtime.

mod common;

use std::time::Duration;
use vigil_nodes::bus::IpcBus;
use vigil_nodes::gateway::{Gateway, FEED_REFUSED};
use vigil_nodes::msg::{HostRep, HostReq, MonoS};
use vigil_nodes::names;
use vigil_nodes::sources::{serve_feed, CameraFrame, CameraSource, SensorFrame};

fn frame(t: f32) -> SensorFrame {
    SensorFrame::Camera(CameraFrame { t: MonoS::from_f32(t), clock_s: 0.0, pixels: vec![t as u8; 16] })
}

#[test]
fn feed_is_refused_unless_the_gateway_was_started_with_hil_feed() {
    let ns = common::ns_dir();
    let (mut camera, _radar) = serve_feed(Some(&ns));
    for _ in 0..200 {
        if vigil_ipc::Client::open_in(&ns, names::ROOM_FEED).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let refused = || HostRep::Error(FEED_REFUSED.into());

    // Without --hil-feed: refused on its own, inside exactly once, and in a batch.
    let mut product = Gateway::new(IpcBus::new(Some(&ns)));
    assert_eq!(product.handle(HostReq::Feed(frame(1.0))), refused());
    let once = HostReq::Once { session: 7, seq: 1, req: Box::new(HostReq::Feed(frame(2.0))) };
    assert_eq!(product.handle(once), HostRep::Once { seq: 1, rep: Box::new(refused()) });
    assert_eq!(product.handle(HostReq::Batch(vec![HostReq::Feed(frame(3.0))])), HostRep::Batch(vec![refused()]));
    assert!(matches!(product.handle(HostReq::Ping), HostRep::Pong { .. }), "the rest of the gateway still answers");

    // With --hil-feed (the HIL's gateway): queued in the feed.
    let mut hil = Gateway::new(IpcBus::new(Some(&ns))).hil_feed(true);
    assert_eq!(hil.handle(HostReq::Feed(frame(4.0))), HostRep::Fed);
    // The first frame the runtime gets is that one: the refused frames were never queued.
    assert_eq!(camera.next_frame().unwrap().map(|f| f.t), Some(MonoS::new(4.0)));
}
