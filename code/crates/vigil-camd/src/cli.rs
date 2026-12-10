//! camd's command line, as a pure parser (vigil-ipc's flag reader: unknown
//! flags are refused). It builds everywhere, unlike the capture path, so
//! vigil-supervisor tests/plan_args.rs runs every plan's arguments through it
//! on Linux.
//!
//!   camd [--device 1] [--source 0] [--width 640] [--height 360] [--buffers 4]
//!        [--timeout-ms 2000] [--frames N] [--publish] [--ns DIR]
//!
//! A number that does not parse, or a size, buffer count or timeout of 0, is
//! refused: it never becomes the default.

use std::path::PathBuf;
pub use vigil_nodes::cli::{args, or_exit};
use vigil_nodes::cli::{Flags, NS};

#[derive(Clone, Debug, PartialEq)]
pub struct Args {
    /// The capture device (the SDP's sample program uses 1) and its input.
    pub device: i32,
    pub source: i32,
    /// The frame size the driver delivers.
    pub width: usize,
    pub height: usize,
    pub buffers: i32,
    pub timeout_ms: u64,
    /// Capture this many frames and report them (the capture path's own check).
    pub frames: Option<u64>,
    /// Push every frame into the room-node runtime's feed.
    pub publish: bool,
    pub ns: Option<PathBuf>,
}

fn positive<T: PartialOrd + Default + std::fmt::Display>(flag: &str, v: T) -> Result<T, String> {
    if v > T::default() {
        Ok(v)
    } else {
        Err(format!("{flag}: {v} must be above 0"))
    }
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let f = Flags::parse(
        args,
        &["--device", "--source", "--width", "--height", "--buffers", "--timeout-ms", "--frames", NS],
        &["--publish"],
    )?;
    Ok(Args {
        device: f.num("--device", 1)?,
        source: f.num("--source", 0)?,
        width: positive("--width", f.num("--width", 640)?)?,
        height: positive("--height", f.num("--height", 360)?)?,
        buffers: positive("--buffers", f.num("--buffers", 4)?)?,
        timeout_ms: positive("--timeout-ms", f.num("--timeout-ms", 2000)?)?,
        frames: f.num_opt("--frames")?,
        publish: f.has("--publish"),
        ns: f.ns(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn bad_numbers_are_refused_not_defaulted() {
        let plan = parse(&a(&["--publish", "--device", "1", "--width", "640", "--height", "360"])).unwrap();
        assert_eq!(
            plan,
            Args { device: 1, source: 0, width: 640, height: 360, buffers: 4, timeout_ms: 2000, frames: None, publish: true, ns: None }
        );
        assert!(parse(&a(&["--width", "640px"])).unwrap_err().contains("--width: \"640px\""));
        assert!(parse(&a(&["--height", "-360"])).is_err());
        assert!(parse(&a(&["--width", "0"])).unwrap_err().contains("must be above 0"));
        assert!(parse(&a(&["--buffers", "0"])).is_err());
        assert!(parse(&a(&["--timeout-ms", "2s"])).is_err());
        assert!(parse(&a(&["--frames", "ten"])).is_err(), "before, a bad count became 0 frames");
        assert_eq!(parse(&a(&["--frames", "10"])).unwrap().frames, Some(10));
        assert!(parse(&a(&["--device", "/dev/video0"])).is_err());
        assert!(parse(&a(&["--fps", "5"])).unwrap_err().contains("unknown flag --fps"));
    }
}
