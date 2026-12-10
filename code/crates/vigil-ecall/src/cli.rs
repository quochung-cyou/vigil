//! ecall-node's command line, as a pure parser (vigil-ipc's flag reader:
//! unknown flags are refused). vigil-supervisor tests/plan_args.rs runs every
//! plan's arguments through it.
//!
//!   ecall-node --pairings FILE --state FILE [--radio FILE] [--ns DIR]

use std::path::PathBuf;
pub use vigil_ipc::cli::{args, or_exit};
use vigil_ipc::cli::{Flags, NS};

#[derive(Clone, Debug, PartialEq)]
pub struct Args {
    /// The site's pendant pairings (JSON list of `Pairing`, mode 0600).
    pub pairings: PathBuf,
    /// Each pendant's last accepted counter (service::CounterStore).
    pub state: PathBuf,
    /// The receiver modem's kept carrier correction (service::RadioStore); without it the
    /// modem runs uncorrected until disciplined, and nothing is kept.
    pub radio: Option<PathBuf>,
    pub ns: Option<PathBuf>,
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let f = Flags::parse(args, &["--pairings", "--state", "--radio", NS], &[])?;
    let pairings = f.need_path("--pairings").map_err(|_| "--pairings FILE is required".to_string())?;
    let state = f
        .need_path("--state")
        .map_err(|_| "--state FILE is required (the pendants' counters, kept across restarts)".to_string())?;
    Ok(Args { pairings, state, radio: f.value("--radio").map(PathBuf::from), ns: f.ns() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn both_files_are_required_and_other_flags_refused() {
        assert_eq!(
            parse(&a(&["--pairings", "/data/vigil/ecall/pairings.json", "--state", "/data/vigil/ecall/counters.json"])),
            Ok(Args {
                pairings: "/data/vigil/ecall/pairings.json".into(),
                state: "/data/vigil/ecall/counters.json".into(),
                radio: None,
                ns: None
            })
        );
        assert_eq!(
            parse(&a(&["--pairings", "/p", "--state", "/s", "--radio", "/data/vigil/ecall/radio.json"])),
            Ok(Args { pairings: "/p".into(), state: "/s".into(), radio: Some("/data/vigil/ecall/radio.json".into()), ns: None })
        );
        assert_eq!(parse(&a(&["--state", "/s"])).unwrap_err(), "--pairings FILE is required");
        assert!(parse(&a(&["--pairings", "/p"])).unwrap_err().starts_with("--state FILE is required"));
        assert!(parse(&a(&["--pairings", "/p", "--state", "/s", "--pairing", "/q"])).unwrap_err().contains("unknown flag"));
    }
}
