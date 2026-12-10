//! audio-node's command line, as a pure parser (vigil-ipc's flag reader:
//! unknown flags are refused). vigil-supervisor tests/plan_args.rs runs every
//! plan's arguments through it.
//!
//!   audio-node [--family-calls] [--ns DIR]

use std::path::PathBuf;
pub use vigil_ipc::cli::{args, or_exit};
use vigil_ipc::cli::{Flags, NS};

#[derive(Clone, Debug, PartialEq)]
pub struct Args {
    /// The resident's care plan consents to family calls.
    pub family_calls: bool,
    pub ns: Option<PathBuf>,
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let f = Flags::parse(args, &[NS], &["--family-calls"])?;
    Ok(Args { family_calls: f.has("--family-calls"), ns: f.ns() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn consent_is_a_switch_and_other_flags_are_refused() {
        assert_eq!(parse(&a(&[])), Ok(Args { family_calls: false, ns: None }));
        assert_eq!(parse(&a(&["--family-calls", "--ns", "/tmp/n"])), Ok(Args { family_calls: true, ns: Some("/tmp/n".into()) }));
        assert!(parse(&a(&["--family-call"])).unwrap_err().contains("unknown flag --family-call"), "a misspelt consent");
    }
}
