//! The true site of a simulated mapping run, as JSON: the authored layout's
//! rooms, walls and doors of the apartment being mapped, in the world frame
//! and in the robot's map frame, with the dock that ties the two.
//!
//! Usage:
//!   vigil_map_truth --site wing-3 [--out FILE.json] [--commit TEXT]
//!
//! The map frame is the robot's pose on its dock when mapping starts, so a
//! map point p is the world point `dock · p` (the scorer's own transform,
//! structure_score::detected_from_map); here world → map is `dock⁻¹ · w`.
//! Each room is given as its layout polygon (wall centre lines) and at its
//! wall faces (structure_score::true_room_at_faces: the polygon the scorer
//! compares the map's rooms with). The layout is vigil-world's apartment
//! (`night`) or vigil-wing's wing (`wing-N`), as vigil_mapping_lab::site
//! builds it. `layoutSha256` is the sha256 of the whole layout's JSON, as
//! vigil_map_run records it among a run's provenance inputs ("site layout
//! (simulation ground truth ...)"), so a truth file is tied to its runs;
//! `commit` is what the caller passes as `--commit` (the bin reads no git
//! state of its own: ledger N-29), else null.

use serde_json::json;
use std::process::ExitCode;
use vigil_mapping::Se2;
use vigil_mapping_lab::site::{site_names, Site};
use vigil_mapping_lab::cli::arg;
use vigil_mapping_lab::structure_score::true_room_at_faces;

fn truth(site: &Site, commit: Option<&str>) -> serde_json::Value {
    let to_map = site.dock.inverse();
    let m = |p: [f64; 2]| to_map.apply(p);
    let f = |p: [f32; 2]| [p[0] as f64, p[1] as f64];
    let rooms: Vec<_> = site
        .rooms()
        .iter()
        .map(|r| {
            let layout: Vec<[f64; 2]> = r.polygon.iter().map(|p| f(*p)).collect();
            let faces = true_room_at_faces(site, r);
            json!({
                "id": r.id, "kind": format!("{:?}", r.kind),
                "layoutWorld": layout, "facesWorld": faces,
                "layoutMap": layout.iter().map(|p| m(*p)).collect::<Vec<_>>(),
                "facesMap": faces.iter().map(|p| m(*p)).collect::<Vec<_>>(),
            })
        })
        .collect();
    let walls: Vec<_> = site
        .walls()
        .iter()
        .map(|w| json!({ "id": w.id, "aWorld": f(w.a), "bWorld": f(w.b), "aMap": m(f(w.a)), "bMap": m(f(w.b)), "thicknessM": w.thickness_m }))
        .collect();
    let doors: Vec<_> = site
        .doors()
        .iter()
        .map(|(o, c, _)| json!({ "id": o.id, "widthM": o.width_m, "entry": o.id == site.entry_id, "centreWorld": f(*c), "centreMap": m(f(*c)) }))
        .collect();
    let d: Se2 = site.dock;
    json!({
        "format": "vigil-map-truth/1",
        "site": site.name,
        "commit": commit,
        "layoutSha256": vigil_mapping_lab::replay::sha256_hex(&serde_json::to_vec(&site.layout).expect("layout serialises")),
        "frames": "world = dock · map (map frame: the robot on its dock at the start; the scorer's detected_from_map); map = dock⁻¹ · world",
        "dockWorld": { "x": d.x, "y": d.y, "thRad": d.th },
        "rooms": rooms,
        "walls": walls,
        "doors": doors,
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(name) = arg(&args, "--site") else {
        eprintln!("usage: vigil_map_truth --site SITE [--out FILE.json] [--commit TEXT]   (sites: {})", site_names().join(", "));
        return ExitCode::FAILURE;
    };
    let site = match Site::by_name(name) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let text = serde_json::to_string_pretty(&truth(&site, arg(&args, "--commit"))).expect("json");
    match arg(&args, "--out") {
        Some(out) => {
            if let Err(e) = std::fs::write(out, text) {
                eprintln!("{out}: {e}");
                return ExitCode::FAILURE;
            }
        }
        None => println!("{text}"),
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every site's truth: its dock maps to the map origin, each room has its
    /// polygon in both frames, and a room at its faces lies inside its layout polygon.
    #[test]
    fn every_site_has_rooms_in_both_frames_and_the_dock_at_the_origin() {
        for name in site_names() {
            let site = Site::by_name(&name).unwrap();
            let t = truth(&site, Some("test"));
            let d = &t["dockWorld"];
            let at = site.dock.inverse().apply([d["x"].as_f64().unwrap(), d["y"].as_f64().unwrap()]);
            assert!(at[0].abs() < 1e-9 && at[1].abs() < 1e-9, "{name}: {at:?}");
            let rooms = t["rooms"].as_array().unwrap();
            assert_eq!(rooms.len(), site.rooms().len(), "{name}");
            assert!(rooms.len() >= 3, "{name}: {} rooms", rooms.len());
            for r in rooms {
                for k in ["layoutWorld", "facesWorld", "layoutMap", "facesMap"] {
                    assert!(r[k].as_array().unwrap().len() >= 3, "{name} {} {k}", r["id"]);
                }
                let area = |k: &str| {
                    let p: Vec<[f64; 2]> = r[k].as_array().unwrap().iter().map(|q| [q[0].as_f64().unwrap(), q[1].as_f64().unwrap()]).collect();
                    (0..p.len()).map(|i| p[i][0] * p[(i + 1) % p.len()][1] - p[(i + 1) % p.len()][0] * p[i][1]).sum::<f64>().abs() / 2.0
                };
                assert!(area("facesMap") < area("layoutMap") && (area("layoutMap") - area("layoutWorld")).abs() < 1e-6, "{name} {}", r["id"]);
            }
        }
    }
}
