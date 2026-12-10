//! Every supervisor plan's command lines, run through each binary's own
//! parser (ledger N-21). A plan that names a binary this test does not know,
//! or passes arguments its binary refuses, fails the build: such a plan would
//! start a process that exits at once, over and over.
//!
//! On top of what the binaries accept, the product rules, from the parsed
//! arguments (never from process names):
//! - the TCP listeners a plan starts are exactly the ones named here for it;
//! - every file or device it opens is under /data/vigil/ or /dev/;
//! - nothing the lab allows: no plaintext gateway link, no --hil-feed, no
//!   inline identity (the plan stays the same on every site), no state kept in
//!   the working directory, and no E-Call receiver without `--radio` (its
//!   carrier correction would go back to the factory word at every restart,
//!   away from where its pendants follow it; vigil-ecall service.rs RadioStore).
//!
//! Each binary's Args is taken apart field by field without `..`, so a new
//! flag fails to compile here until it is classified.

use std::path::{Path, PathBuf};
use vigil_ipc::cli::Given;
use vigil_supervisor::Plan;

/// The TCP listeners each plan may start, by process name and address. A new
/// plan file fails until it is listed here.
fn named_listeners(plan: &str) -> Option<Vec<(&'static str, &'static str)>> {
    match plan {
        // The site link the site's devices reach the uplink on (docs/devices/UPLINK.md).
        // The host gateway is not in the product plan until a staff console exists
        // (docs/devices/SECURITY.md); the QNX HIL starts it itself.
        "rcu.json" => Some(vec![("vigil-uplink", "0.0.0.0:7720")]),
        _ => None,
    }
}

/// What a process's parsed command line does that the product rules look at.
#[derive(Debug, Default)]
struct Parsed {
    /// TCP addresses it listens on.
    listens: Vec<String>,
    /// Files and devices it opens.
    paths: Vec<PathBuf>,
    /// What only a lab or HIL command line may have.
    lab: Vec<String>,
}

impl Parsed {
    fn given(&mut self, flag: &str, g: Given) {
        match g {
            Given::File(f) => self.paths.push(f),
            Given::Inline(_) => self.lab.push(format!("{flag} inline")),
        }
    }
}

/// `bin`'s own parser on `args`.
fn parse(bin: &str, args: &[String]) -> Result<Parsed, String> {
    let mut p = Parsed::default();
    match bin {
        "ecall-node" => {
            let vigil_ecall::cli::Args { pairings, state, radio, ns: _ } = vigil_ecall::cli::parse(args)?;
            p.paths.extend([pairings, state]);
            match radio {
                Some(f) => p.paths.push(f),
                None => p.lab.push("ecall-node without --radio (the receiver's correction is not kept)".into()),
            }
        }
        "ecall-modem" => {
            let vigil_room::cli::ecall_modem::Args { serial, ns: _ } = vigil_room::cli::ecall_modem::parse(args)?;
            p.paths.push(serial);
        }
        "care-node" => {
            let vigil_nodes::cli::care_node::Args { state, ns: _ } = vigil_nodes::cli::care_node::parse(args)?;
            match state {
                Some(dir) => p.paths.push(dir),
                None => p.lab.push("care-node state in the working directory".into()),
            }
        }
        "vigil-sitelink" => {
            let vigil_sitelink::cli::Args { serial, key, gateway, gateway_public, dir, ns: _ } = vigil_sitelink::cli::parse(args)?;
            p.given("--serial", serial);
            p.given("--gateway", gateway);
            p.given("--gateway-public", gateway_public);
            p.paths.extend([key, dir]);
        }
        "audio-node" => {
            let vigil_audio::cli::Args { family_calls: _, ns: _ } = vigil_audio::cli::parse(args)?;
        }
        "room-node" => {
            let vigil_room::cli::room_node::Args { commands, ns: _ } = vigil_room::cli::room_node::parse(args)?;
            p.paths.push(commands);
        }
        "camd" => {
            let vigil_camd::cli::Args { device: _, source: _, width: _, height: _, buffers: _, timeout_ms: _, frames, publish: _, ns: _ } =
                vigil_camd::cli::parse(args)?;
            if frames.is_some() {
                p.lab.push("camd --frames (a capture check that ends)".into());
            }
        }
        "xm125d" => {
            let vigil_xm125::cli::Args { device, baud: _, rtscts: _, start_m: _, end_m: _, frames, publish: _, ns: _ } = vigil_xm125::cli::parse(args)?;
            p.paths.push(device.into());
            if frames.is_some() {
                p.lab.push("xm125d --frames (a radar check that ends)".into());
            }
        }
        "ceiling-node" => {
            let vigil_nodes::cli::ceiling_node::Args { ns: _ } = vigil_nodes::cli::ceiling_node::parse(args)?;
        }
        "robot-node" => {
            let vigil_nodes::cli::robot_node::Args { ns: _ } = vigil_nodes::cli::robot_node::parse(args)?;
        }
        "gateway" => {
            use vigil_nodes::cli::gateway::{parse, Args, Link};
            match parse(args)? {
                Args::GenKey(_) => p.lab.push("gateway --gen-key".into()),
                Args::Serve { listen, link, hil_feed, ns: _ } => {
                    p.listens.push(listen);
                    match link {
                        Link::Secure { key, allow } => p.paths.extend([key, allow]),
                        Link::Plain { insecure } => p.lab.push(format!("gateway plaintext link (--insecure-plaintext: {insecure})")),
                    }
                    if hil_feed {
                        p.lab.push("gateway --hil-feed".into());
                    }
                }
            }
        }
        "vigil-uplink" => {
            use vigil_uplink::cli::{parse, Args, Run, Site};
            match parse(args)? {
                Args::Check => p.lab.push("vigil-uplink --check".into()),
                Args::Run(Run { cloud, serial, factory_secret_file, dir, ns: _, site }) => {
                    if !cloud.starts_with("https://") {
                        p.lab.push(format!("cloud {cloud} over plain http"));
                    }
                    p.given("--serial", serial);
                    p.paths.extend([factory_secret_file, dir]);
                    if let Some(Site { listen, key, allow }) = site {
                        p.listens.push(listen);
                        p.paths.extend([key, allow]);
                    }
                }
            }
        }
        other => return Err(format!("{other} has no parser here: not a binary this workspace builds for a plan")),
    }
    Ok(p)
}

fn strings(s: &[&str]) -> Vec<String> {
    s.iter().map(|x| x.to_string()).collect()
}

fn code_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn every_plan_starts_only_what_its_binaries_accept_and_the_product_allows() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("plans");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    assert!(!files.is_empty(), "no plans in {}", dir.display());
    for file in &files {
        let name = file.file_name().unwrap().to_str().unwrap();
        let plan = Plan::load(file).unwrap_or_else(|e| panic!("{e}"));
        let named = named_listeners(name).unwrap_or_else(|| panic!("{name}: name the TCP listeners this plan may start in named_listeners"));
        let mut listens = Vec::new();
        for spec in &plan.processes {
            let bin = spec.path.file_name().and_then(|b| b.to_str()).unwrap_or_default();
            let who = format!("{name}: {} ({bin} {})", spec.name, spec.args.join(" "));
            let p = parse(bin, &spec.args).unwrap_or_else(|e| panic!("{who}: refused: {e}"));
            // The supervisor appends --ns DIR on Linux (lib.rs command_for).
            let mut with_ns = spec.args.clone();
            with_ns.extend(strings(&["--ns", "/tmp/vigil-ns"]));
            parse(bin, &with_ns).unwrap_or_else(|e| panic!("{who} --ns DIR: refused: {e}"));
            assert!(p.lab.is_empty(), "{who}: not for a product plan: {:?}", p.lab);
            for path in &p.paths {
                assert!(path.starts_with("/data/vigil/") || path.starts_with("/dev/"), "{who}: {} is outside /data/vigil and /dev", path.display());
            }
            listens.extend(p.listens.into_iter().map(|l| (spec.name.clone(), l)));
        }
        let named: Vec<(String, String)> = named.iter().map(|(n, a)| (n.to_string(), a.to_string())).collect();
        assert_eq!(listens, named, "{name}: the TCP listeners its processes' arguments start");
    }
}

/// The RCU plan starts the E-Call receiver once, keeping its carrier correction
/// in `--radio` beside its pairings and counters (ECALL.md, "The receiver's own
/// reference"), so a restart does not put the modem back on its factory word.
#[test]
fn the_rcu_plan_keeps_the_ecall_receivers_correction() {
    let plan = Plan::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("plans/rcu.json")).unwrap_or_else(|e| panic!("{e}"));
    let ecall: Vec<_> = plan.processes.iter().filter(|s| s.path.file_name().is_some_and(|b| b == "ecall-node")).collect();
    let [spec] = &ecall[..] else { panic!("rcu.json starts ecall-node {} times", ecall.len()) };
    let args = vigil_ecall::cli::parse(&spec.args).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(args.radio.as_deref(), Some(Path::new("/data/vigil/ecall/radio.json")));
}

#[test]
fn the_rules_catch_what_n21_shipped_and_what_only_the_lab_may_pass() {
    // The RCU plan's gateway entry at 7deb9a4: plaintext on a network address, refused.
    assert!(parse("gateway", &strings(&["--listen", "0.0.0.0:7701"])).unwrap_err().contains("refusing plaintext on 0.0.0.0:7701"));
    // A binary nobody builds, and a misspelt flag.
    assert!(parse("vigil-gateway", &[]).is_err());
    assert!(parse("care-node", &strings(&["--sate", "/data/vigil/care"])).unwrap_err().contains("unknown flag --sate"));
    // Lab command lines parse, and the product rules see what makes them lab-only.
    let lab = |bin: &str, args: &[&str]| parse(bin, &strings(args)).unwrap().lab;
    assert_eq!(lab("care-node", &[]), ["care-node state in the working directory"]);
    // The RCU plan's ecall-node entry at 34f8b1c: no --radio.
    assert_eq!(
        lab("ecall-node", &["--pairings", "/data/vigil/ecall/pairings.json", "--state", "/data/vigil/ecall/counters.json"]),
        ["ecall-node without --radio (the receiver's correction is not kept)"]
    );
    assert_eq!(lab("gateway", &["--listen", "127.0.0.1:7701"]), ["gateway plaintext link (--insecure-plaintext: false)"]);
    assert_eq!(lab("vigil-sitelink", &["--serial", "VRN-1", "--key", "/data/vigil/k", "--gateway-file", "/data/vigil/g", "--gateway-public-file", "/data/vigil/p", "--dir", "/data/vigil/s"]), ["--serial inline"]);
    let uplink = parse("vigil-uplink", &strings(&["--cloud", "https://c", "--serial-file", "/s", "--factory-secret-file", "/f", "--dir", "/d", "--site-listen", "0.0.0.0:7720", "--site-key", "/k", "--site-allow", "/a"])).unwrap();
    assert_eq!(uplink.listens, ["0.0.0.0:7720"], "the site link is a listener, found from --site-listen");
}

/// The QNX HIL starts the gateway itself (hil.sh, not a plan): its command line
/// parses, is the Noise IK link, and is lab-only (--hil-feed), so no product
/// plan could carry it. The nodes it starts bare parse too.
#[test]
fn the_hil_command_lines_parse() {
    let hil = std::fs::read_to_string(code_dir().join("tools/qnx/hil.sh")).unwrap();
    let line = hil.lines().find(|l| l.trim_start().starts_with("on -d ./gateway ")).expect("hil.sh starts the gateway with `on -d ./gateway …`");
    let args: Vec<String> = line
        .split_whitespace()
        .skip(3)
        .take_while(|a| !a.starts_with('>'))
        .map(|a| a.replace("$GW_PORT", "7701"))
        .collect();
    let p = parse("gateway", &args).unwrap_or_else(|e| panic!("hil.sh's gateway ({}): refused: {e}", args.join(" ")));
    assert_eq!(p.listens, ["0.0.0.0:7701"]);
    assert_eq!(p.paths, [PathBuf::from("./gateway.key"), PathBuf::from("./allow")], "the Noise IK link");
    assert_eq!(p.lab, ["gateway --hil-feed"]);
    let nodes = hil.lines().find_map(|l| l.strip_prefix("NODES=(")).and_then(|l| l.strip_suffix(')')).expect("hil.sh's NODES=(…)");
    for node in nodes.split_whitespace() {
        parse(node, &[]).unwrap_or_else(|e| panic!("hil.sh starts {node} bare: refused: {e}"));
    }
}
