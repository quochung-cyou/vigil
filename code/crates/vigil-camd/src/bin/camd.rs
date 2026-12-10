//! camd: the room node's camera process (QNX Video Capture → room-node feed).
//!
//!   camd [--device 1] [--source 0] [--width 640] [--height 360] [--buffers 4]
//!        [--timeout-ms 2000] [--frames N] [--publish] [--ns DIR]
//!
//! --frames N captures N frames and reports them (the capture path's own
//! check), --publish pushes every frame into the room-node runtime's feed
//! (vigil-nodes sources.rs), and both together do both. The driver is
//! whichever libcapture.so.1 the image installs (see the crate docs). A bad
//! number or an unknown flag is refused (vigil_camd::cli).

#[cfg(vigil_qnx)]
fn main() -> std::io::Result<()> {
    use std::time::Instant;
    use vigil_camd::{cli, CaptureCamera};
    use vigil_nodes::sources::{CameraSource, FeedClient, SensorFrame};

    let a = cli::or_exit("camd", cli::parse(&cli::args()));
    let (device, source, width, height) = (a.device, a.source, a.width, a.height);
    let mut cam = CaptureCamera::open(device, source, width, height, a.buffers, a.timeout_ms.saturating_mul(1_000_000))?;
    eprintln!("camd: device {device} source {source}, {width}×{height} YUY2: {}", cam.device_info());
    let mut feed = if a.publish { Some(FeedClient::open(a.ns.as_deref())?) } else { None };
    let frames = a.frames;
    let t0 = Instant::now();
    let mut n = 0u64;
    while frames.map_or(true, |limit| n < limit) {
        let Some(frame) = cam.next_frame()? else { break };
        n += 1;
        if frames.is_some() {
            let mean = frame.pixels.iter().map(|&p| p as u64).sum::<u64>() as f64 / frame.pixels.len() as f64;
            let (lo, hi) = frame.pixels.iter().fold((u8::MAX, 0u8), |(lo, hi), &p| (lo.min(p), hi.max(p)));
            println!("camd: frame {n} t {:.3} s, {} px, luma mean {mean:.1} min {lo} max {hi}", frame.t, frame.pixels.len());
        }
        if let Some(feed) = feed.as_mut() {
            feed.push(SensorFrame::Camera(frame))?;
        }
    }
    let s = t0.elapsed().as_secs_f64();
    println!("camd: {n} frames in {s:.2} s ({:.2} fps)", n as f64 / s.max(1e-9));
    Ok(())
}

#[cfg(not(vigil_qnx))]
fn main() {
    eprintln!("camd captures with QNX Video Capture (libcapture), so it runs on QNX only: build it with code/tools/qnx/build.sh -p vigil-camd");
    std::process::exit(2);
}
