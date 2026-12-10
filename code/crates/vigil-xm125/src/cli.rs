//! xm125d's command line, as a pure parser (vigil-ipc's flag reader: unknown
//! flags are refused). vigil-supervisor tests/plan_args.rs runs every plan's
//! arguments through it.
//!
//!   xm125d [--device /dev/ser2] [--baud 921600] [--no-rtscts] [--start-m 0.3] [--end-m 2.6]
//!          [--frames N] [--publish] [--ns DIR]
//!
//! A number that does not parse, a range that is not finite, starts below 0
//! or does not end after it starts, is refused: it never becomes the default.

use std::path::PathBuf;
use vigil_core::radar::CEILING_RADAR_RANGE_M;
pub use vigil_nodes::cli::{args, or_exit};
use vigil_nodes::cli::{Flags, NS};

#[derive(Clone, Debug, PartialEq)]
pub struct Args {
    /// The serial device (the Pi 5's RP1 UART0: /dev/ser2).
    pub device: String,
    /// The rate after the handshake (`Link::baud`; 0: the server's maximum).
    pub baud: u32,
    /// Hardware flow control (off with `--no-rtscts`).
    pub rtscts: bool,
    /// The measured range, m (RadarConfig::breathing_default); by default the ceiling
    /// radar's, vigil_core::radar::CEILING_RADAR_RANGE_M.
    pub start_m: f64,
    pub end_m: f64,
    /// Read this many frames and report each (the radar path's own check).
    pub frames: Option<u64>,
    /// Push every frame into the room-node runtime's feed.
    pub publish: bool,
    pub ns: Option<PathBuf>,
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let f = Flags::parse(
        args,
        &["--device", "--baud", "--start-m", "--end-m", "--frames", NS],
        &["--no-rtscts", "--publish"],
    )?;
    let (start_m, end_m): (f64, f64) =
        (f.num("--start-m", CEILING_RADAR_RANGE_M.0)?, f.num("--end-m", CEILING_RADAR_RANGE_M.1)?);
    if !(start_m.is_finite() && end_m.is_finite() && start_m >= 0.0 && end_m > start_m) {
        return Err(format!("--start-m {start_m} --end-m {end_m}: a range from 0 m or more that ends after it starts"));
    }
    Ok(Args {
        device: f.value("--device").unwrap_or("/dev/ser2").to_string(),
        baud: f.num("--baud", 921_600)?,
        rtscts: !f.has("--no-rtscts"),
        start_m,
        end_m,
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
        assert_eq!(
            parse(&a(&["--publish", "--device", "/dev/ser2", "--baud", "921600"])),
            Ok(Args {
                device: "/dev/ser2".into(),
                baud: 921_600,
                rtscts: true,
                start_m: CEILING_RADAR_RANGE_M.0,
                end_m: CEILING_RADAR_RANGE_M.1,
                frames: None,
                publish: true,
                ns: None
            })
        );
        assert!(parse(&a(&["--baud", "921600.5"])).unwrap_err().contains("--baud"), "before, it became 921600");
        assert!(parse(&a(&["--baud", "fast"])).is_err());
        assert!(parse(&a(&["--baud", "-1"])).is_err());
        assert_eq!(parse(&a(&["--baud", "0"])).unwrap().baud, 0, "0 is the server's maximum (Link::baud)");
        assert!(parse(&a(&["--start-m", "x"])).is_err());
        assert!(parse(&a(&["--end-m", "NaN"])).unwrap_err().contains("a range"));
        assert!(parse(&a(&["--start-m", "2.6", "--end-m", "0.3"])).is_err());
        assert!(parse(&a(&["--start-m", "-0.1"])).is_err());
        assert!(parse(&a(&["--frames", "1e3"])).is_err());
        assert!(!parse(&a(&["--no-rtscts"])).unwrap().rtscts);
        assert!(parse(&a(&["--rtscts"])).unwrap_err().contains("unknown flag"));
    }
}
