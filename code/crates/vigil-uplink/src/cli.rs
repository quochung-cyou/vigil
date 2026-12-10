//! vigil-uplink's command line, as a pure parser (vigil-ipc's flag reader:
//! unknown flags are refused). vigil-supervisor tests/plan_args.rs runs every
//! plan's arguments through it.
//!
//!   vigil-uplink --cloud https://… (--serial SERIAL | --serial-file FILE) --factory-secret-file FILE
//!                --dir /data/vigil/uplink [--ns DIR]
//!                [--site-listen ADDR --site-key FILE --site-allow FILE]
//!   vigil-uplink --check
//!
//! It reads no file: the serial file, the factory secret and the site key and
//! allow-list are read by the binary after parsing. The cloud's address is
//! checked here (client::cloud_base: https, plain http only on loopback).

use std::path::PathBuf;
pub use vigil_ipc::cli::{args, or_exit, Given};
use vigil_ipc::cli::{Flags, NS};

#[derive(Clone, Debug, PartialEq)]
pub enum Args {
    /// `--check`: the self-test (outbox round trip and policy in a temp dir).
    Check,
    Run(Run),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// The cloud's origin (client::cloud_base).
    pub cloud: String,
    /// This gateway's serial, printed on it and stored at manufacture.
    pub serial: Given,
    /// The factory secret (mode 0600), provisioned at manufacture.
    pub factory_secret_file: PathBuf,
    /// The outbox and the credential the cloud issues on claim.
    pub dir: PathBuf,
    pub ns: Option<PathBuf>,
    /// The site link the site's devices connect to, if this gateway serves one.
    pub site: Option<Site>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Site {
    /// The TCP address it listens on.
    pub listen: String,
    /// This gateway's site key (hex, mode 0600) and the site's `SERIAL HEXKEY` list.
    pub key: PathBuf,
    pub allow: PathBuf,
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let f = Flags::parse(
        args,
        &["--cloud", "--serial", "--serial-file", "--factory-secret-file", "--dir", "--site-listen", "--site-key", "--site-allow", NS],
        &["--check"],
    )?;
    if f.has("--check") {
        if args.len() != 1 {
            return Err("--check takes no other flag".into());
        }
        return Ok(Args::Check);
    }
    let site = match (f.value("--site-listen"), f.path("--site-key"), f.path("--site-allow")) {
        (Some(listen), Some(key), Some(allow)) => Some(Site { listen: listen.to_string(), key, allow }),
        (None, None, None) => None,
        (Some(_), _, _) => return Err("--site-listen needs --site-key and --site-allow".into()),
        (None, _, _) => return Err("--site-key and --site-allow go with --site-listen".into()),
    };
    Ok(Args::Run(Run {
        cloud: crate::client::cloud_base(f.need("--cloud")?)?,
        serial: f.given("--serial", "--serial-file")?,
        factory_secret_file: f.need_path("--factory-secret-file")?,
        dir: f.need_path("--dir")?,
        ns: f.ns(),
        site,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    const BASE: [&str; 8] = [
        "--cloud", "https://vigil-care-blue.vercel.app/",
        "--serial-file", "/data/vigil/identity/gateway-serial",
        "--factory-secret-file", "/data/vigil/identity/gateway-factory-secret",
        "--dir", "/data/vigil/uplink",
    ];

    fn with(extra: &[&str]) -> Result<Args, String> {
        let mut v = a(&BASE);
        v.extend(a(extra));
        parse(&v)
    }

    #[test]
    fn the_cloud_identity_and_site_link_are_checked_without_reading_a_file() {
        assert_eq!(
            with(&[]),
            Ok(Args::Run(Run {
                cloud: "https://vigil-care-blue.vercel.app".into(),
                serial: Given::File("/data/vigil/identity/gateway-serial".into()),
                factory_secret_file: "/data/vigil/identity/gateway-factory-secret".into(),
                dir: "/data/vigil/uplink".into(),
                ns: None,
                site: None,
            }))
        );
        let site = with(&["--site-listen", "0.0.0.0:7720", "--site-key", "/k", "--site-allow", "/a"]).unwrap();
        assert!(matches!(site, Args::Run(Run { site: Some(Site { ref listen, .. }), .. }) if listen == "0.0.0.0:7720"));
        assert!(with(&["--site-listen", "0.0.0.0:7720", "--site-key", "/k"]).unwrap_err().contains("needs --site-key and --site-allow"));
        assert!(with(&["--site-key", "/k", "--site-allow", "/a"]).unwrap_err().contains("go with --site-listen"), "before, ignored");
        let mut plain = a(&BASE);
        plain[1] = "http://cloud.example.com".into();
        assert!(parse(&plain).unwrap_err().contains("over https"));
        plain[1] = "http://127.0.0.1:8787".into();
        assert!(parse(&plain).is_ok(), "plain http on loopback (local runs)");
        assert_eq!(parse(&a(&BASE[2..])).unwrap_err(), "--cloud is required");
        assert!(with(&["--serial", "VGW-1"]).unwrap_err().contains("not both"));
        assert!(with(&["--site-allowlist", "/a"]).unwrap_err().contains("unknown flag"));
        assert_eq!(parse(&a(&["--check"])), Ok(Args::Check));
        assert!(with(&["--check"]).is_err());
    }
}
