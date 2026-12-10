//! The command lines of this crate's node binaries, as pure parsers
//! (vigil-ipc's flag reader: unknown flags are refused). Each binary's main
//! calls its `parse` and exits 2 on a refusal; vigil-supervisor
//! tests/plan_args.rs runs every plan's arguments through them.

pub use vigil_ipc::cli::{args, or_exit, Flags, Given, NS};

/// `care-node [--state DIR] [--ns DIR]`
pub mod care_node {
    use super::{Flags, NS};
    use std::path::PathBuf;

    #[derive(Clone, Debug, PartialEq)]
    pub struct Args {
        /// Where the node keeps its boot counter; `None`: the working directory.
        pub state: Option<PathBuf>,
        pub ns: Option<PathBuf>,
    }

    pub fn parse(args: &[String]) -> Result<Args, String> {
        let f = Flags::parse(args, &["--state", NS], &[])?;
        Ok(Args { state: f.path("--state"), ns: f.ns() })
    }
}

/// `ceiling-node [--ns DIR]`
pub mod ceiling_node {
    use super::{Flags, NS};
    use std::path::PathBuf;

    #[derive(Clone, Debug, PartialEq)]
    pub struct Args {
        pub ns: Option<PathBuf>,
    }

    pub fn parse(args: &[String]) -> Result<Args, String> {
        Ok(Args { ns: Flags::parse(args, &[NS], &[])?.ns() })
    }
}

/// `robot-node [--ns DIR]`
pub mod robot_node {
    use super::{Flags, NS};
    use std::path::PathBuf;

    #[derive(Clone, Debug, PartialEq)]
    pub struct Args {
        pub ns: Option<PathBuf>,
    }

    pub fn parse(args: &[String]) -> Result<Args, String> {
        Ok(Args { ns: Flags::parse(args, &[NS], &[])?.ns() })
    }
}

/// The gateway's command line (usage in its binary's header).
pub mod gateway {
    use super::{Flags, NS};
    use std::net::{IpAddr, SocketAddr};
    use std::path::PathBuf;

    #[derive(Clone, Debug, PartialEq)]
    pub enum Args {
        /// `--gen-key FILE`: write a new static key, print its public half.
        GenKey(PathBuf),
        Serve {
            /// The TCP address it listens on (default `0.0.0.0:GATEWAY_PORT`).
            listen: String,
            link: Link,
            /// `--hil-feed`: take `HostReq::Feed` (the HIL's frames into the
            /// room-node feed); without it Feed is refused.
            hil_feed: bool,
            ns: Option<PathBuf>,
        },
    }

    #[derive(Clone, Debug, PartialEq)]
    pub enum Link {
        /// Noise IK (secure.rs): this gateway's key, the allowed host keys.
        Secure { key: PathBuf, allow: PathBuf },
        /// Plaintext: on loopback, or off it with `--insecure-plaintext` (`insecure`).
        Plain { insecure: bool },
    }

    /// Whether `listen` is a loopback address (an IP or IP:port; a host name is not).
    pub fn is_loopback(listen: &str) -> bool {
        listen.parse::<SocketAddr>().map(|a| a.ip().is_loopback()).unwrap_or(false)
            || listen.parse::<IpAddr>().map(|a| a.is_loopback()).unwrap_or(false)
    }

    pub fn parse(args: &[String]) -> Result<Args, String> {
        let f = Flags::parse(args, &["--gen-key", "--listen", "--key", "--allow", NS], &["--insecure-plaintext", "--hil-feed"])?;
        if let Some(path) = f.path("--gen-key") {
            if args.len() != 2 {
                return Err("--gen-key FILE takes no other flag".into());
            }
            return Ok(Args::GenKey(path));
        }
        let listen = f.value("--listen").map(str::to_string).unwrap_or_else(|| format!("0.0.0.0:{}", crate::names::GATEWAY_PORT));
        let link = match (f.path("--key"), f.path("--allow")) {
            (Some(key), Some(allow)) => {
                if f.has("--insecure-plaintext") {
                    return Err("--insecure-plaintext and --key/--allow: give one, not both".into());
                }
                Link::Secure { key, allow }
            }
            (Some(_), None) | (None, Some(_)) => return Err("--key and --allow go together".into()),
            (None, None) => {
                let insecure = f.has("--insecure-plaintext");
                if !insecure && !is_loopback(&listen) {
                    return Err(format!("refusing plaintext on {listen}: pass --key/--allow, or --insecure-plaintext for a lab VM"));
                }
                Link::Plain { insecure }
            }
        };
        Ok(Args::Serve { listen, link, hil_feed: f.has("--hil-feed"), ns: f.ns() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn a(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn the_gateway_refuses_plaintext_off_loopback_and_half_a_key() {
        use gateway::{parse, Args, Link};
        // The RCU plan's entry at 7deb9a4 (ledger N-21): no key, a network address.
        assert!(parse(&a(&["--listen", "0.0.0.0:7701"])).unwrap_err().contains("refusing plaintext on 0.0.0.0:7701"));
        assert!(parse(&a(&[])).is_err(), "the default address is not loopback");
        assert_eq!(
            parse(&a(&["--listen", "127.0.0.1:7701"])),
            Ok(Args::Serve { listen: "127.0.0.1:7701".into(), link: Link::Plain { insecure: false }, hil_feed: false, ns: None })
        );
        assert!(matches!(parse(&a(&["--listen", "10.0.2.15:7701", "--insecure-plaintext"])), Ok(Args::Serve { link: Link::Plain { insecure: true }, .. })));
        assert_eq!(parse(&a(&["--key", "k"])).unwrap_err(), "--key and --allow go together");
        assert_eq!(parse(&a(&["--allow", "a"])).unwrap_err(), "--key and --allow go together");
        assert!(parse(&a(&["--key", "k", "--allow", "a", "--insecure-plaintext"])).is_err());
        assert!(parse(&a(&["--listen", "0.0.0.0:7701", "--key", "k", "--allow", "a", "--hil-fed"])).unwrap_err().contains("unknown flag --hil-fed"));
        // The HIL's command line (code/tools/qnx/hil.sh).
        assert_eq!(
            parse(&a(&["--listen", "0.0.0.0:7701", "--key", "./gateway.key", "--allow", "./allow", "--hil-feed"])),
            Ok(Args::Serve {
                listen: "0.0.0.0:7701".into(),
                link: Link::Secure { key: "./gateway.key".into(), allow: "./allow".into() },
                hil_feed: true,
                ns: None,
            })
        );
        assert_eq!(parse(&a(&["--gen-key", "/tmp/k"])), Ok(Args::GenKey(PathBuf::from("/tmp/k"))));
        assert!(parse(&a(&["--gen-key", "/tmp/k", "--listen", "127.0.0.1:1"])).is_err());
    }

    #[test]
    fn the_nodes_take_only_their_own_flags() {
        assert_eq!(
            care_node::parse(&a(&["--state", "/data/vigil/care", "--ns", "/tmp/n"])),
            Ok(care_node::Args { state: Some("/data/vigil/care".into()), ns: Some("/tmp/n".into()) })
        );
        assert_eq!(care_node::parse(&a(&[])), Ok(care_node::Args { state: None, ns: None }), "the HIL starts it bare");
        assert!(care_node::parse(&a(&["--state-dir", "/data/vigil/care"])).is_err());
        assert_eq!(ceiling_node::parse(&a(&["--ns", "/tmp/n"])), Ok(ceiling_node::Args { ns: Some("/tmp/n".into()) }));
        assert!(ceiling_node::parse(&a(&["--state", "/x"])).is_err());
        assert!(robot_node::parse(&a(&["--listen", "0.0.0.0:1"])).is_err());
    }
}
