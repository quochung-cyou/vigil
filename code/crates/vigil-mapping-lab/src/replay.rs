//! The website's mapping replay (`vigil-mapreplay/2`) from a simulated
//! mapping run: the run handed to the robot's own replay writer
//! (vigil_mapping::replay, the same code a real robot runs), then written to
//! disk and checked.

use crate::run::MappingRun;
use std::path::Path;
use vigil_contract::{MapReplayManifest, ReplayObject, ReplayProvenance, MAP_REPLAY_FORMAT};
pub use vigil_mapping::replay::sha256_hex;
use vigil_mapping::replay::{encode, ReplayInputs};
use vigil_world::devices::LIDAR_MOUNT_M;

/// Write `<name>.json`, `<name>.bin` and the site map into `dir`;
/// `plan_rotation_rad` is the structure's plan frame (`Structure::frame.rot`).
pub fn write(
    run: &MappingRun,
    dir: &Path,
    name: &str,
    sitemap_json: &[u8],
    provenance: ReplayProvenance,
    objects: Vec<ReplayObject>,
    plan_rotation_rad: Option<f64>,
) -> std::io::Result<MapReplayManifest> {
    let sitemap_file = format!("{name}_sitemap.json");
    let payload_name = format!("{name}.bin");
    // The robot's own estimate at every other scan (5 Hz).
    let poses: Vec<(f64, vigil_mapping::Se2)> = run.online.iter().step_by(2).copied().collect();
    let inputs = ReplayInputs {
        space_id: &run.site.name,
        robot: vigil_world::devices::robot_spec(),
        duration_s: run.duration_s as f32,
        lidar_height_m: LIDAR_MOUNT_M,
        poses: &poses,
        keyframes: &run.slam.keyframes,
        depth_batches: (run.depth_frames > 0).then_some(&run.depth_batches[..]),
        occupancy: &run.slam.occupancy,
        plan_rotation_rad,
    };
    let (m, payload) = encode(&inputs, &sitemap_file, sitemap_json, &payload_name, provenance, objects).map_err(std::io::Error::other)?;
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(&sitemap_file), sitemap_json)?;
    std::fs::write(dir.join(&payload_name), &payload)?;
    std::fs::write(dir.join(format!("{name}.json")), serde_json::to_string_pretty(&m).expect("manifest serialises"))?;
    Ok(m)
}

/// Problems with a written replay: sha256 of payload and site map, section
/// bounds and record sizes.
pub fn check(dir: &Path, name: &str) -> Vec<String> {
    let mut p = Vec::new();
    let read = |f: &str| std::fs::read(dir.join(f));
    let m: MapReplayManifest = match read(&format!("{name}.json")).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string())) {
        Ok(m) => m,
        Err(e) => return vec![format!("manifest: {e}")],
    };
    if m.format != MAP_REPLAY_FORMAT {
        p.push(format!("format {}", m.format));
    }
    match read(&m.payload) {
        Ok(b) => {
            if sha256_hex(&b) != m.payload_sha256 {
                p.push("payload sha256 differs".into());
            }
            if b.len() as u64 != m.payload_bytes {
                p.push("payload size differs".into());
            }
            for s in &m.sections {
                if s.offset + s.bytes > b.len() as u64 {
                    p.push(format!("section {} past the payload", s.name));
                }
                let rec = match s.name.as_str() {
                    "poses" => 16,
                    "keyframes" => 32,
                    "lidar" => 4,
                    "grid" => 3,
                    "depth" => 6,
                    _ => 0,
                };
                if rec > 0 && s.bytes != s.count as u64 * rec {
                    p.push(format!("section {}: {} bytes for {} records of {rec}", s.name, s.bytes, s.count));
                }
            }
            if let Some(g) = m.sections.iter().find(|s| s.name == "grid") {
                if g.count != m.grid.w * m.grid.h {
                    p.push("grid count is not w·h".into());
                }
            }
        }
        Err(e) => p.push(format!("payload: {e}")),
    }
    match read(&m.sitemap_file) {
        Ok(b) => {
            if sha256_hex(&b) != m.sitemap_sha256 {
                p.push("site map sha256 differs".into());
            }
        }
        Err(e) => p.push(format!("site map: {e}")),
    }
    p
}
