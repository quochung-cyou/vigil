//! xm125d: the room node's radar process, started by vigil-supervisor (plans/rcu.json).
//!
//!   xm125d [--device /dev/ser2] [--baud 921600] [--no-rtscts] [--start-m 0.3] [--end-m 2.6]
//!          [--frames N] [--publish] [--ns DIR]
//!
//! It opens the Acconeer XM125 (Exploration Server firmware) on the serial device: on the
//! Pi 5, RP1 UART0 brought up with QNX's own devc-serpl011-rpi5 (docs/qnx/DRIVERS.md). It
//! sets up the session for vigil_core::radar::ceiling_radar_config(), the configuration the
//! ceiling node's radar DSP runs with (0.3-2.6 m at a 650 Hz sweep rate, as vigil-world
//! configures the ceiling radar; --start-m/--end-m change the range, and a range whose sweep
//! overruns its period by Acconeer's timing model is refused). Then it streams.
//! --frames N reads N frames and reports each (the radar path's own check). --publish pushes
//! every frame into the room-node runtime's feed (vigil-nodes sources.rs) as
//! SensorFrame::Radar. Both together do both. A serial or protocol error ends the process;
//! the supervisor restarts it. A bad number or an unknown flag is refused (vigil_xm125::cli).

use std::io;
use vigil_core::radar::{ceiling_radar_config, RadarConfig};
use vigil_nodes::sources::{FeedClient, RadarSource, SensorFrame};
use vigil_xm125::{cli, Link, Xm125, Xm125Radar};

fn main() -> io::Result<()> {
    let a = cli::or_exit("xm125d", cli::parse(&cli::args()));
    let device = a.device.as_str();
    let link = Link { baud: a.baud, rtscts: a.rtscts, ..Link::default() };
    let ceiling = ceiling_radar_config();
    let cfg = RadarConfig { sweep_rate_hz: ceiling.sweep_rate_hz, ..RadarConfig::breathing_default(a.start_m, a.end_m) };
    let t = cfg.a121_timing();
    if !t.fits() {
        let msg = format!("{} points: sweep {:.1} us in a {:.1} us period, frame {:.2} ms in {:.2} ms, {} samples", cfg.num_points, t.sweep_s * 1e6, t.sweep_period_s * 1e6, t.frame_s * 1e3, t.frame_period_s * 1e3, t.samples);
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("xm125d: the A121 cannot run this range ({msg})")));
    }
    let frames = a.frames;
    let x = Xm125::open(device, &link)?;
    eprintln!(
        "xm125d: {device} at {} baud, RSS {}; {} points x {} sweeps at {} Hz",
        x.baud(),
        x.rss_version(),
        cfg.num_points,
        cfg.sweeps_per_frame,
        cfg.frame_rate_hz
    );
    let mut radar = Xm125Radar::start(x, &cfg)?;
    let mut feed = if a.publish { Some(FeedClient::open(a.ns.as_deref())?) } else { None };
    let mut n = 0u64;
    while frames.map_or(true, |limit| n < limit) {
        let Some(sample) = radar.next_frame()? else { break };
        n += 1;
        if frames.is_some() {
            let peak = sample.frame.mean_sweep().iter().map(|z| z.norm_sqr()).fold(0.0f32, f32::max).sqrt();
            println!(
                "xm125d: frame {n} t {:.3} s, {} sweeps x {} points, peak |mean sweep| {peak:.0}",
                sample.t,
                sample.frame.sweeps(),
                sample.frame.num_points
            );
        }
        if let Some(feed) = feed.as_mut() {
            feed.push(SensorFrame::Radar(sample))?;
        }
    }
    let x = radar.stop()?;
    println!("xm125d: {n} frames, payload CRC-32 {:08x}", x.payload_crc32());
    Ok(())
}
