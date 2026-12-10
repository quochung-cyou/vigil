//! vigil-sitelink's command line, as a pure parser (vigil-ipc's flag reader:
//! unknown flags are refused). vigil-supervisor tests/plan_args.rs runs every
//! plan's arguments through it.
//!
//!   vigil-sitelink (--serial SERIAL | --serial-file FILE) --key FILE
//!                  (--gateway HOST:PORT | --gateway-file FILE)
//!                  (--gateway-public HEX | --gateway-public-file FILE)
//!                  --dir /data/vigil/sitelink [--ns DIR]
//!
//! It reads no file: the `-file` values and the key are read by the binary
//! after parsing. A `--gateway-public` given inline must be 32 bytes of hex.

use std::path::PathBuf;
pub use vigil_ipc::cli::{args, or_exit, Given};
use vigil_ipc::cli::{Flags, NS};

#[derive(Clone, Debug, PartialEq)]
pub struct Args {
    /// This device's serial.
    pub serial: Given,
    /// This device's Noise private key (hex, mode 0600).
    pub key: PathBuf,
    /// The site gateway's address and its pinned public key.
    pub gateway: Given,
    pub gateway_public: Given,
    /// The device's outbox and maps.
    pub dir: PathBuf,
    pub ns: Option<PathBuf>,
}

/// A gateway public key's hex: 32 bytes.
pub fn gateway_public(hex: &str) -> Result<Vec<u8>, String> {
    let k = vigil_link::secure::unhex(hex).map_err(|e| format!("--gateway-public: {e}"))?;
    if k.len() != 32 {
        return Err(format!("--gateway-public: a key is 32 bytes, got {}", k.len()));
    }
    Ok(k)
}

pub fn parse(args: &[String]) -> Result<Args, String> {
    let f = Flags::parse(
        args,
        &["--serial", "--serial-file", "--key", "--gateway", "--gateway-file", "--gateway-public", "--gateway-public-file", "--dir", NS],
        &[],
    )?;
    let gateway_public_given = f.given("--gateway-public", "--gateway-public-file")?;
    if let Given::Inline(hex) = &gateway_public_given {
        gateway_public(hex)?;
    }
    Ok(Args {
        serial: f.given("--serial", "--serial-file")?,
        key: f.need_path("--key")?,
        gateway: f.given("--gateway", "--gateway-file")?,
        gateway_public: gateway_public_given,
        dir: f.need_path("--dir")?,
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
    fn identity_comes_inline_or_from_files_and_other_flags_are_refused() {
        let files = a(&[
            "--serial-file", "/data/vigil/identity/serial",
            "--key", "/data/vigil/identity/sitelink.key",
            "--gateway-file", "/data/vigil/identity/site-gateway",
            "--gateway-public-file", "/data/vigil/identity/site-gateway.pub",
            "--dir", "/data/vigil/sitelink",
        ]);
        assert_eq!(
            parse(&files),
            Ok(Args {
                serial: Given::File("/data/vigil/identity/serial".into()),
                key: "/data/vigil/identity/sitelink.key".into(),
                gateway: Given::File("/data/vigil/identity/site-gateway".into()),
                gateway_public: Given::File("/data/vigil/identity/site-gateway.pub".into()),
                dir: "/data/vigil/sitelink".into(),
                ns: None,
            })
        );
        let key = "ab".repeat(32);
        let inline = |public: &str| {
            parse(&a(&["--serial", "VRN-1", "--key", "/k", "--gateway", "10.0.0.1:7720", "--gateway-public", public, "--dir", "/d"]))
        };
        assert_eq!(inline(&key).unwrap().gateway_public, Given::Inline(key.clone()));
        assert!(inline(&"ab".repeat(31)).unwrap_err().contains("32 bytes, got 31"));
        assert!(inline("xyz0").is_err());
        let mut both = files.clone();
        both.extend(a(&["--serial", "VRN-1"]));
        assert!(parse(&both).unwrap_err().contains("give one, not both"));
        let mut no_dir = files.clone();
        no_dir.truncate(8);
        assert_eq!(parse(&no_dir).unwrap_err(), "--dir is required");
        let mut typo = files.clone();
        typo.extend(a(&["--gateway-pub", "/x"]));
        assert!(parse(&typo).unwrap_err().contains("unknown flag --gateway-pub"));
    }
}
