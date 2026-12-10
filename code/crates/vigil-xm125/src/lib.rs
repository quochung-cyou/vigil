//! The room node's radar device: an Acconeer XM125 running Acconeer's
//! Exploration Server firmware, on a serial line (on the Pi 5: RP1 UART0,
//! GPIO14-17, brought up with QNX's own devc-serpl011-rpi5; see
//! docs/qnx/DRIVERS.md). The protocol client is libxm125 in
//! code/qnx-drivers/xm125 (C, Apache-2.0, published on its own); this crate
//! maps Vigil's [`RadarConfig`] to the server's sparse-IQ session and the
//! server's frames to [`RadarFrame`], so the ceiling node's radar DSP takes
//! them as it takes the simulator's.
//!
//! What the server delivers: per frame, `sweeps_per_frame x num_points`
//! complex samples as int16 (real, imag); they become `Iq { re, im }` as f32
//! without scaling. The simulator's IQ has unit noise power instead; the
//! breathing DSP's gates are SNR ratios measured from the IQ itself
//! (vigil-radar breathing.rs), so the scale does not matter to it.
//! An [`Xm125Frame`]'s time is the server's tick (unwrapped across its 2^32
//! wrap) over ticks_per_second: monotonic, on the sensor's clock. The room
//! node's radar source, [`Xm125Radar`], stamps the device's clock instead.
//! xm125d's command line is [`cli`].

pub mod cli;

use std::ffi::{c_char, c_int, CStr, CString};
use std::io;
use std::os::fd::RawFd;

use vigil_core::iq::Iq;
use vigil_core::radar::{Profile, RadarConfig, RadarFrame};
use vigil_core::time::Nanos;

/// Acconeer's SubsweepConfig default receiver gain (subsweep_config.py); RadarConfig does not carry one.
pub const DEFAULT_RECEIVER_GAIN: u8 = 16;
/// PRF 15.6 MHz, Acconeer's default (maximum measurable distance 5.1 m), as libxm125's enum value.
pub const PRF_15_6_MHZ: u8 = 1;
/// The rate the Exploration Server starts at, before set_uart_baudrate.
pub const BOOT_BAUD: u32 = 115_200;

#[repr(C)]
struct Raw {
    _p: [u8; 0],
}

extern "C" {
    fn xm125_rs_open_serial(
        dev: *const c_char,
        boot_baud: u32,
        want_baud: u32,
        rtscts: c_int,
        brk: c_int,
        timeout_ms: c_int,
        err: *mut c_char,
        cap: usize,
    ) -> *mut Raw;
    fn xm125_rs_open_fd(fd: c_int, want_baud: u32, timeout_ms: c_int, err: *mut c_char, cap: usize) -> *mut Raw;
    fn xm125_rs_setup(
        h: *mut Raw,
        start_point: i32,
        num_points: u16,
        step_length: u16,
        profile: u8,
        hwaas: u16,
        receiver_gain: u8,
        prf: u8,
        sweeps_per_frame: u16,
        sweep_rate_hz: f64,
        frame_rate_hz: f64,
        timeout_ms: c_int,
    ) -> c_int;
    fn xm125_rs_start(h: *mut Raw, timeout_ms: c_int) -> c_int;
    fn xm125_rs_next(
        h: *mut Raw,
        iq: *mut i16,
        cap_pairs: u32,
        n_pairs: *mut u32,
        sweeps: *mut u32,
        points: *mut u32,
        time_s: *mut f64,
        seq: *mut u64,
        flags: *mut u8,
        timeout_ms: c_int,
    ) -> c_int;
    fn xm125_rs_stop(h: *mut Raw, timeout_ms: c_int) -> c_int;
    fn xm125_rs_error(h: *const Raw) -> *const c_char;
    fn xm125_rs_baud(h: *const Raw) -> u32;
    fn xm125_rs_rss_version(h: *const Raw) -> *const c_char;
    fn xm125_rs_crc32(h: *const Raw) -> u32;
    fn xm125_rs_close(h: *mut Raw);
    fn xm125_rs_emu_serve(fd: c_int, max_frames: u64, frames: *mut u64, crc: *mut u32) -> c_int;
}

/// The sparse-IQ session sent to the server, from a [`RadarConfig`]; fields the
/// config does not carry take Acconeer's defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub start_point: i32,
    pub num_points: u16,
    pub step_length: u16,
    pub profile: u8,
    pub hwaas: u16,
    pub receiver_gain: u8,
    pub prf: u8,
    pub sweeps_per_frame: u16,
    pub sweep_rate_hz: f64,
    pub frame_rate_hz: f64,
}

impl Session {
    pub fn from_config(cfg: &RadarConfig) -> Self {
        let profile = match cfg.profile {
            Profile::P1 => 1,
            Profile::P2 => 2,
            Profile::P3 => 3,
            Profile::P4 => 4,
            Profile::P5 => 5,
        };
        Session {
            start_point: cfg.start_point,
            num_points: cfg.num_points,
            step_length: cfg.step_length,
            profile,
            hwaas: cfg.hwaas,
            receiver_gain: DEFAULT_RECEIVER_GAIN,
            prf: PRF_15_6_MHZ,
            sweeps_per_frame: cfg.sweeps_per_frame,
            sweep_rate_hz: cfg.sweep_rate_hz,
            frame_rate_hz: cfg.frame_rate_hz,
        }
    }

    /// Complex samples per frame.
    pub fn frame_points(&self) -> usize {
        self.num_points as usize * self.sweeps_per_frame as usize
    }

    /// Share of a serial line (8N1) the stream takes, with `header_bytes` per result header.
    pub fn link_load(&self, baud: u32, header_bytes: f64) -> f64 {
        vigil_core::radar::uart_link_load(self.frame_points(), self.frame_rate_hz, baud, header_bytes)
    }
}

/// How the serial line is opened.
#[derive(Clone, Debug)]
pub struct Link {
    /// Rate the server starts at.
    pub boot_baud: u32,
    /// Rate after the handshake (set_uart_baudrate); 0 = the server's max_baudrate.
    pub baud: u32,
    /// Hardware flow control (the Exploration Tool's default).
    pub rtscts: bool,
    /// Break + 1 s + flush before the first command, as the Exploration Tool does.
    pub send_break: bool,
    pub timeout_ms: i32,
}

impl Default for Link {
    fn default() -> Self {
        Link { boot_baud: BOOT_BAUD, baud: 921_600, rtscts: true, send_break: true, timeout_ms: 3000 }
    }
}

/// One frame and what the server said about it.
#[derive(Clone, Debug)]
pub struct Xm125Frame {
    pub frame: RadarFrame,
    /// Server time, seconds (unwrapped tick / ticks_per_second).
    pub time_s: f64,
    pub data_saturated: bool,
    pub frame_delayed: bool,
    pub calibration_needed: bool,
}

/// A connected XM125.
pub struct Xm125 {
    h: *mut Raw,
    buf: Vec<i16>,
    timeout_ms: i32,
}

// The handle is used from one thread at a time (&mut self); libxm125 keeps no global state
// apart from a thread-local parse buffer.
unsafe impl Send for Xm125 {}

fn code_err(code: c_int, msg: String) -> io::Error {
    let kind = match code {
        -1 => io::ErrorKind::InvalidInput,
        -2 => io::ErrorKind::BrokenPipe,
        -3 => io::ErrorKind::TimedOut,
        -4 => io::ErrorKind::InvalidData,
        -6 => io::ErrorKind::Unsupported,
        -7 => io::ErrorKind::OutOfMemory,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, format!("xm125: {msg} (code {code})"))
}

impl Xm125 {
    /// Open a serial device (QNX: /dev/serN) and do the Exploration Server handshake.
    pub fn open(dev: &str, link: &Link) -> io::Result<Self> {
        let dev_c = CString::new(dev).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "device path has a NUL"))?;
        let mut err = [0 as c_char; 320];
        let h = unsafe {
            xm125_rs_open_serial(
                dev_c.as_ptr(),
                link.boot_baud,
                link.baud,
                link.rtscts as c_int,
                link.send_break as c_int,
                link.timeout_ms,
                err.as_mut_ptr(),
                err.len(),
            )
        };
        Self::wrap(h, &err, link.timeout_ms)
    }

    /// The handshake over an already-connected stream (a socket in tests); the fd stays the caller's.
    pub fn open_fd(fd: RawFd, baud: u32, timeout_ms: i32) -> io::Result<Self> {
        let mut err = [0 as c_char; 320];
        let h = unsafe { xm125_rs_open_fd(fd, baud, timeout_ms, err.as_mut_ptr(), err.len()) };
        Self::wrap(h, &err, timeout_ms)
    }

    fn wrap(h: *mut Raw, err: &[c_char], timeout_ms: i32) -> io::Result<Self> {
        if h.is_null() {
            let msg = unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy().into_owned();
            return Err(code_err(-2, msg));
        }
        Ok(Xm125 { h, buf: Vec::new(), timeout_ms })
    }

    fn check(&self, code: c_int) -> io::Result<()> {
        if code == 0 {
            return Ok(());
        }
        let msg = unsafe { CStr::from_ptr(xm125_rs_error(self.h)) }.to_string_lossy().into_owned();
        Err(code_err(code, msg))
    }

    /// Set up the sparse-IQ session for this radar configuration.
    pub fn configure(&mut self, cfg: &RadarConfig) -> io::Result<Session> {
        let s = Session::from_config(cfg);
        let r = unsafe {
            xm125_rs_setup(
                self.h,
                s.start_point,
                s.num_points,
                s.step_length,
                s.profile,
                s.hwaas,
                s.receiver_gain,
                s.prf,
                s.sweeps_per_frame,
                s.sweep_rate_hz,
                s.frame_rate_hz,
                self.timeout_ms,
            )
        };
        self.check(r)?;
        self.buf = vec![0; 2 * s.frame_points()];
        Ok(s)
    }

    pub fn start(&mut self) -> io::Result<()> {
        let r = unsafe { xm125_rs_start(self.h, self.timeout_ms) };
        self.check(r)
    }

    /// The next frame (blocks up to the timeout).
    pub fn next_frame(&mut self) -> io::Result<Xm125Frame> {
        let (mut n, mut sweeps, mut points, mut time_s, mut seq, mut flags) = (0u32, 0u32, 0u32, 0f64, 0u64, 0u8);
        let r = unsafe {
            xm125_rs_next(
                self.h,
                self.buf.as_mut_ptr(),
                (self.buf.len() / 2) as u32,
                &mut n,
                &mut sweeps,
                &mut points,
                &mut time_s,
                &mut seq,
                &mut flags,
                self.timeout_ms,
            )
        };
        self.check(r)?;
        let iq = self.buf[..2 * n as usize].chunks_exact(2).map(|p| Iq::new(p[0] as f32, p[1] as f32)).collect();
        Ok(Xm125Frame {
            frame: RadarFrame { t: Nanos::from_secs_f64(time_s), seq, num_points: points as u16, iq },
            time_s,
            data_saturated: flags & 1 != 0,
            frame_delayed: flags & 2 != 0,
            calibration_needed: flags & 4 != 0,
        })
    }

    pub fn stop(&mut self) -> io::Result<()> {
        let r = unsafe { xm125_rs_stop(self.h, self.timeout_ms) };
        self.check(r)
    }

    /// Line rate after the handshake.
    pub fn baud(&self) -> u32 {
        unsafe { xm125_rs_baud(self.h) }
    }

    pub fn rss_version(&self) -> String {
        unsafe { CStr::from_ptr(xm125_rs_rss_version(self.h)) }.to_string_lossy().into_owned()
    }

    /// CRC-32 over every frame payload received since start (compare with the far end).
    pub fn payload_crc32(&self) -> u32 {
        unsafe { xm125_rs_crc32(self.h) }
    }
}

impl Drop for Xm125 {
    fn drop(&mut self) {
        unsafe { xm125_rs_close(self.h) }
    }
}

/// The XM125 as the room-node runtime's radar source (vigil-nodes sources.rs).
///
/// Each frame is stamped with the device's frame time when xm125d reads it
/// (`vigil_nodes::sources::device_clock_s`, CLOCK_MONOTONIC): the clock camd and
/// the E-Call bridge use, which a restart of xm125d or of the sensor does not
/// reset. The sensor's own tick (`Xm125Frame::time_s`) is not used for it: it
/// restarts with the sensor, and its crystal drifts against the device's clock,
/// so radar and camera times would part over weeks of uptime.
/// - The stamp is late by the frame's transfer on the UART (about 30 ms for the
///   ceiling session at 921,600 baud: `Session::link_load`).
/// - The breathing DSP does not read frame times: its sample spacing is the
///   configured frame rate (vigil-radar breathing.rs). The times only label
///   its estimates for the care rules and the uplink.
pub struct Xm125Radar {
    x: Xm125,
}

impl Xm125Radar {
    /// Configure the session for `cfg` (the ceiling node's RadarConfig) and start streaming.
    pub fn start(mut x: Xm125, cfg: &RadarConfig) -> io::Result<Self> {
        x.configure(cfg)?;
        x.start()?;
        Ok(Xm125Radar { x })
    }

    pub fn device(&self) -> &Xm125 {
        &self.x
    }

    /// Stop streaming and hand the device back.
    pub fn stop(mut self) -> io::Result<Xm125> {
        self.x.stop()?;
        Ok(self.x)
    }
}

impl vigil_nodes::sources::RadarSource for Xm125Radar {
    fn next_frame(&mut self) -> io::Result<Option<vigil_nodes::sources::RadarSample>> {
        let mut f = self.x.next_frame()?;
        let t = vigil_nodes::sources::device_clock_s();
        f.frame.t = Nanos::from_secs_f64(t.secs());
        Ok(Some(vigil_nodes::sources::RadarSample { t, frame: f.frame }))
    }
}

/// Test fixture: serve libxm125's XM125 emulator on fd until stop_streaming.
/// Each streaming session sends exactly `frames` frames, at the configured
/// frame rate, then waits for the stop: how many it sends does not depend on
/// how soon the client stops it.
/// Returns (frames sent, CRC-32 of their payloads).
pub fn serve_emulator(fd: RawFd, frames: u64) -> io::Result<(u64, u32)> {
    assert!(frames > 0, "the emulator streams at least one frame");
    let (max_frames, mut frames, mut crc) = (frames, 0u64, 0u32);
    let r = unsafe { xm125_rs_emu_serve(fd, max_frames, &mut frames, &mut crc) };
    if r != 0 {
        return Err(io::Error::new(io::ErrorKind::Other, "emulator session failed"));
    }
    Ok((frames, crc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;

    #[test]
    fn breathing_session_matches_the_radar_config() {
        // The ceiling radar's configuration (vigil_core::radar::ceiling_radar_config).
        let cfg = vigil_core::radar::ceiling_radar_config();
        let s = Session::from_config(&cfg);
        assert_eq!(
            s,
            Session {
                start_point: 120,
                num_points: 39,
                step_length: 24,
                profile: 3,
                hwaas: 32,
                receiver_gain: 16,
                prf: PRF_15_6_MHZ,
                sweeps_per_frame: 16,
                sweep_rate_hz: 650.0,
                frame_rate_hz: 20.0,
            }
        );
        // 16 x 39 x 4 B + ~160 B header at 20 Hz on 921600 baud: 58 % of the line
        // (VITALS-B's estimate was about 54 %).
        let load = s.link_load(921_600, 160.0);
        assert!((0.55..0.60).contains(&load), "load {load}");
    }

    #[test]
    fn frames_from_the_emulator_become_radar_frames() {
        let (a, b) = UnixStream::pair().unwrap();
        let emu = std::thread::spawn(move || serve_emulator(b.as_raw_fd(), 20));
        let mut x = Xm125::open_fd(a.as_raw_fd(), 921_600, 3000).unwrap();
        assert_eq!(x.baud(), 921_600);
        assert!(x.rss_version().starts_with("a121-v"));
        let cfg = vigil_core::radar::ceiling_radar_config();
        x.configure(&cfg).unwrap();
        x.start().unwrap();
        let mut last_t = None;
        for k in 0..20u64 {
            let f = x.next_frame().unwrap();
            assert_eq!(f.frame.seq, k);
            assert_eq!(f.frame.num_points, cfg.num_points);
            assert_eq!(f.frame.sweeps(), cfg.sweeps_per_frame as usize);
            assert!(f.frame.iq.iter().any(|z| z.norm_sqr() > 0.0));
            if let Some(t) = last_t {
                assert!(f.frame.t > t, "time goes forward across the tick wrap");
            }
            last_t = Some(f.frame.t);
        }
        x.stop().unwrap();
        let crc = x.payload_crc32();
        drop(x);
        let (frames, emu_crc) = emu.join().unwrap().unwrap();
        assert_eq!(frames, 20);
        assert_eq!(crc, emu_crc, "every payload byte arrived");
        drop(a);
    }

    #[test]
    fn radar_samples_reach_the_room_node_feed() {
        use vigil_nodes::sources::{serve_feed, FeedClient, RadarSource, SensorFrame};
        // emulator -> libxm125 -> Xm125Radar (RadarSource) -> FeedClient -> the runtime's feed -> FeedRadar
        let dir = std::env::temp_dir().join(format!("vigil-xm125-feed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (_camera, mut feed_radar) = serve_feed(Some(&dir));
        let (a, b) = UnixStream::pair().unwrap();
        let emu = std::thread::spawn(move || serve_emulator(b.as_raw_fd(), 10));
        let cfg = vigil_core::radar::ceiling_radar_config();
        let mut radar = Xm125Radar::start(Xm125::open_fd(a.as_raw_fd(), 921_600, 3000).unwrap(), &cfg).unwrap();
        let mut feed = None;
        for _ in 0..50 {
            match FeedClient::open(Some(&dir)) {
                Ok(c) => {
                    feed = Some(c);
                    break;
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
            }
        }
        let mut feed = feed.expect("the feed service is up");
        let mut sent = Vec::new();
        for _ in 0..10 {
            let s = radar.next_frame().unwrap().unwrap();
            feed.push(SensorFrame::Radar(s.clone())).unwrap();
            sent.push(s);
        }
        // Stamped with the device's clock as each frame is read, in order (the
        // emulator sends one every 1/frame_rate s, but each is stamped when the
        // node reads it, so the spacing follows the reads).
        assert!(sent.windows(2).all(|w| w[1].frame.t >= w[0].frame.t));
        for s in &sent {
            let got = feed_radar.next_frame().unwrap().unwrap();
            assert_eq!(&got, s, "the runtime receives the frame unchanged");
        }
        let crc = radar.stop().unwrap().payload_crc32();
        drop(a);
        let (frames, emu_crc) = emu.join().unwrap().unwrap();
        assert_eq!((frames, sent.len()), (10, 10), "the emulator sent 10 frames and the node read 10");
        assert_eq!(crc, emu_crc, "the frames read are the frames sent");
    }

    /// One xm125d session on a fresh emulator, a sensor whose tick starts over: `n` samples.
    fn session(n: usize) -> Vec<vigil_nodes::sources::RadarSample> {
        use vigil_nodes::sources::RadarSource;
        let (a, b) = UnixStream::pair().unwrap();
        let emu = std::thread::spawn(move || serve_emulator(b.as_raw_fd(), n as u64));
        let cfg = vigil_core::radar::ceiling_radar_config();
        let mut radar = Xm125Radar::start(Xm125::open_fd(a.as_raw_fd(), 921_600, 3000).unwrap(), &cfg).unwrap();
        let got: Vec<_> = (0..n).map(|_| radar.next_frame().unwrap().unwrap()).collect();
        let crc = radar.stop().unwrap().payload_crc32();
        drop(a);
        let (sent, emu_crc) = emu.join().unwrap().unwrap();
        assert_eq!((sent, got.len()), (n as u64, n), "the emulator sent {n} frames and the session read {n}");
        assert_eq!(crc, emu_crc, "the frames read are the frames sent");
        got
    }

    /// What this proves: the frame times of two radar sessions, one after the
    /// other on two emulators whose ticks both start from the same value (xm125d
    /// restarted, or the sensor reset), lie on the E-Call bridge's clock
    /// (vigil_ecall::serial::monotonic_s, read before and after), stay in order
    /// across the restart and move on by the time between the sessions. Times
    /// from the first frame (what Xm125Radar had before) start at 0 in each
    /// session and fail all three checks. A restart of xm125d is a new process;
    /// this runs both sessions in one, which is the same here because the
    /// stamp keeps no state in the process (the camd test, vigil-camd
    /// tests/clock.rs, runs the same clock in two processes).
    #[test]
    fn a_restarted_xm125d_keeps_its_frame_times_on_the_bridges_clock() {
        const GAP: f64 = 0.5;
        let before = vigil_ecall::serial::monotonic_s();
        let first = session(5);
        std::thread::sleep(std::time::Duration::from_secs_f64(GAP));
        let restarted = session(5);
        let after = vigil_ecall::serial::monotonic_s();

        let times: Vec<f64> = first.iter().chain(&restarted).map(|s| s.frame.t.as_secs_f64()).collect();
        assert!(times.windows(2).all(|w| w[1] >= w[0]), "in order across the restart: {times:?}");
        // Nanos holds whole nanoseconds: allow that rounding against the bridge's f64 readings.
        assert!(before - 1e-9 <= times[0] && times[9] <= after + 1e-9, "bridge {before} s, radar {times:?}, bridge {after} s");
        let moved = times[5] - times[4];
        assert!(moved >= GAP - 1e-9, "restarted {GAP} s later, but its times moved {moved} s");
        // A sample's own time is the frame's (MonoS, f64; the frame's Nanos holds whole nanoseconds).
        for s in first.iter().chain(&restarted) {
            let ft = s.frame.t.as_secs_f64();
            assert!((s.t.secs() - ft).abs() <= 1e-9, "{} vs {ft}", s.t.secs());
        }
    }

    #[test]
    fn a_missing_device_is_an_error() {
        let e = Xm125::open("/nonexistent/ser9", &Link::default()).err().unwrap();
        assert!(e.to_string().contains("/nonexistent/ser9"), "{e}");
    }
}
