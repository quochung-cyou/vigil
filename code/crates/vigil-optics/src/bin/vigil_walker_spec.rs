//! vigil_walker_spec: the walking aid's geometry for the website.
//!
//!   vigil_walker_spec --out ../web/src/scene/furniture/walkerSpec.json
//!   vigil_walker_spec --check ../web/src/scene/furniture/walkerSpec.json
//!
//! The IR renderer and the website must draw the same walker, and a person
//! pushing it must hold its grips in both. The one definition is
//! `vigil_optics::furniture::walker_parts` (and `walker_grips_local`). This
//! writes its constants plus the parts and grip centres for reference
//! footprints; the website builds its walker with the same formulas and its
//! test (web/src/scene/furniture/walkerParts.test.ts) compares them.
//! `--check` exits 1 if the file differs byte for byte from what this
//! version writes.
use serde::Serialize;
use std::path::PathBuf;
use vigil_optics::furniture::{self as f, WalkerPart};

/// Footprints written as reference cases: the apartment layout's walker
/// (vigil-world apartment.rs, [0.6, 0.55, 0.85]) and two others so the
/// formulas, not one size, are compared [D].
const CASES: [[f64; 3]; 3] = [[0.6, 0.55, 0.85], [0.66, 0.6, 0.93], [0.52, 0.5, 0.8]];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Constants {
    tube_radius_m: f64,
    wheel_radius_m: f64,
    wheel_width_m: f64,
    grip_length_m: f64,
    grip_radius_m: f64,
    rail_drop_m: f64,
    low_rail_m: f64,
    cross_bar_m: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    size_m: [f64; 3],
    parts: Vec<WalkerPart>,
    grips: [[f64; 3]; 2],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Spec {
    format: &'static str,
    generator: &'static str,
    frame: &'static str,
    constants: Constants,
    cases: Vec<Case>,
}

fn spec() -> Spec {
    Spec {
        format: "vigil-walker-spec/1",
        generator: "vigil_walker_spec (code/crates/vigil-optics, furniture::walker_parts); --check compares byte for byte",
        frame: "walker local frame: x forward (away from its user, who stands at -x), y left, z up, metres; \
                sizeM = [length along x (the heading), width across (y), height]; grips are (left = +y, right = -y)",
        constants: Constants {
            tube_radius_m: f::WALKER_TUBE_R_M,
            wheel_radius_m: f::WALKER_WHEEL_R_M,
            wheel_width_m: f::WALKER_WHEEL_WIDTH_M,
            grip_length_m: f::WALKER_GRIP_LENGTH_M,
            grip_radius_m: f::WALKER_GRIP_R_M,
            rail_drop_m: f::WALKER_RAIL_DROP_M,
            low_rail_m: f::WALKER_LOW_RAIL_M,
            cross_bar_m: f::WALKER_CROSS_BAR_M,
        },
        cases: CASES
            .iter()
            .map(|&[len, wid, h]| Case {
                size_m: [len, wid, h],
                parts: f::walker_parts(len, wid, h),
                grips: f::walker_grips_local(len, wid, h),
            })
            .collect(),
    }
}

fn render() -> String {
    let mut s = serde_json::to_string_pretty(&spec()).expect("walker spec serialises");
    s.push('\n');
    s
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: vigil_walker_spec (--out PATH | --check PATH)";
    let (mode, path) = match args.as_slice() {
        [m, p] if m == "--out" || m == "--check" => (m.as_str(), PathBuf::from(p)),
        _ => {
            eprintln!("{usage}");
            std::process::exit(2);
        }
    };
    let text = render();
    if mode == "--out" {
        std::fs::write(&path, &text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        println!("wrote {} ({} cases)", path.display(), CASES.len());
    } else {
        let have = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        if have != text {
            eprintln!("{}: differs from what this version writes (run --out)", path.display());
            std::process::exit(1);
        }
        println!("check: OK ({})", path.display());
    }
}
