//! Truth firewall: the cloud service is product code, so no simulator crate
//! may be anywhere in its dependency tree (`cargo tree`, every edge kind).
//! The Demo reaches it only through published files and the device protocol.

use std::process::Command;

const SIMULATOR_CRATES: [&str; 4] = ["vigil-wing", "vigil-world", "vigil-sim", "vigil-optics"];

fn tree(package: &str) -> Vec<String> {
    let out = Command::new(env!("CARGO"))
        .args(["tree", "--offline", "--package", package, "--prefix", "none", "--format", "{p}"])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .output()
        .expect("cargo tree runs");
    assert!(out.status.success(), "cargo tree --package {package}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_whitespace().next().map(str::to_string))
        .collect()
}

#[test]
fn no_simulator_crate_in_the_cloud_dependency_tree() {
    for package in ["vigil-cloud", "vigil-cloud-vercel"] {
        let names = tree(package);
        assert!(names.iter().any(|n| n == package), "{package} is in its own tree");
        for c in SIMULATOR_CRATES {
            assert!(!names.iter().any(|n| n == c), "{package} depends on the simulator crate {c}");
        }
    }
}
