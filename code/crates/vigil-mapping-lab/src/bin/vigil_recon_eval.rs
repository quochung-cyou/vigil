//! The product's onboarding map from a public dataset's frames
//! (docs/results/recon_eval_preregistration.md; vigil_mapping_lab::recon).
//!
//! Usage:
//!   vigil_recon_eval --manifest MANIFEST.json --out DIR [--frames keyframes|all]
//!   vigil_recon_eval --rig          the robot's depth rig as JSON (sensor-gap renders)
//!   vigil_recon_eval --classify BOXES.json   the product's furniture kind of each box
//!                                   ([{long, short, height, room}], metres; Amendment 2, A2.2)
//!
//! MANIFEST is a frame manifest (format vigil-recon-frames/1, written by
//! tools/recon/manifest.py). `--frames keyframes` (the default) keeps the
//! frames the product's keyframe spacing would; `all` fuses every frame.
//! Writes into DIR (which must not exist yet):
//!
//! - frames_used.json: the manifest with only the frames fused, which every
//!   baseline reads so it fuses the same frames;
//! - ours_mesh_3cm.ply: marching cubes of the full 3 cm volume
//!   (`MESH_MIN_WEIGHT`), and ours_mesh_6cm.ply: the published mesh
//!   (`Tsdf::downsampled`);
//! - ours_sitemap.json: the product's SiteMap (map frame = evaluation frame);
//! - ours_occupancy.pgm: the LiDAR-plane occupancy made by the depth band;
//! - ours_run.json: frames, volume bounds, timings, the structure step's
//!   notes, and the code it was built from.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use vigil_mapping::classify::{classify, Height};
use vigil_mapping::mesh::marching_cubes;
use vigil_mapping::SlamConfig;
use vigil_mapping_lab::recon::{keyframes, ply_bytes, robot_rig, run, Manifest, BAND_M};
use vigil_mapping_lab::run::{occupancy_pgm, MESH_MIN_WEIGHT};

/// One box for `--classify`: its footprint's sides and height, metres, and
/// the room kind it stands in, if known.
#[derive(serde::Deserialize)]
struct BoxIn {
    long: f64,
    short: f64,
    height: f64,
    #[serde(default)]
    room: Option<vigil_contract::RoomKind>,
}

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn json<T: serde::Serialize>(v: &T) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(v).map_err(|e| e.to_string())
}

fn main_inner(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| a == "--rig") {
        println!("{}", String::from_utf8(json(&robot_rig())?).map_err(|e| e.to_string())?);
        return Ok(());
    }
    if let Some(path) = arg(args, "--classify") {
        // Amendment 2, A2.2: the product's size priors on boxes given from outside.
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let boxes: Vec<BoxIn> = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
        let out: Vec<serde_json::Value> = boxes
            .iter()
            .map(|b| {
                let c = classify(b.long, b.short, Some(Height::Measured(b.height)), b.room);
                serde_json::json!({ "kind": c.kind, "score": c.score, "alternative": c.alternative })
            })
            .collect();
        println!("{}", String::from_utf8(json(&out)?).map_err(|e| e.to_string())?);
        return Ok(());
    }
    let manifest = PathBuf::from(arg(args, "--manifest").ok_or("--manifest MANIFEST.json")?);
    let out = PathBuf::from(arg(args, "--out").ok_or("--out DIR")?);
    let which = arg(args, "--frames").unwrap_or("keyframes");
    if out.exists() {
        return Err(format!("{} exists: each run writes a new directory", out.display()));
    }
    let m = Manifest::read(&manifest)?;
    let kept: Vec<usize> = match which {
        "keyframes" => keyframes(&m.frames, &SlamConfig::default()),
        "all" => (0..m.frames.len()).collect(),
        other => return Err(format!("--frames {other}: keyframes or all")),
    };
    eprintln!("{}/{}: {} of {} frames ({which})", m.dataset, m.sequence, kept.len(), m.frames.len());
    let r = run(&m, &kept)?;
    let t_mesh = std::time::Instant::now();
    let mesh = marching_cubes(&r.tsdf, MESH_MIN_WEIGHT);
    let mesh6 = marching_cubes(&r.tsdf.downsampled(), MESH_MIN_WEIGHT);
    let mesh_s = t_mesh.elapsed().as_secs_f64();
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    write(&out.join("frames_used.json"), &json(&m.subset(&kept))?)?;
    write(&out.join("ours_mesh_3cm.ply"), &ply_bytes(&mesh))?;
    write(&out.join("ours_mesh_6cm.ply"), &ply_bytes(&mesh6))?;
    write(&out.join("ours_sitemap.json"), &json(&r.built.map)?)?;
    write(&out.join("ours_occupancy.pgm"), &occupancy_pgm(&r.occupancy))?;
    let (commit, code_inputs) = vigil_mapping_lab::provenance::code_state();
    let s = &r.built.structure;
    let report = serde_json::json!({
        "format": "vigil-recon-run/1",
        "manifest": manifest.display().to_string(),
        "manifestSha256": vigil_mapping::replay::sha256_hex(&std::fs::read(&manifest).map_err(|e| e.to_string())?),
        "dataset": m.dataset,
        "sequence": m.sequence,
        "frames": which,
        "framesUsed": kept.len(),
        "framesTotal": m.frames.len(),
        "boundsM": r.bounds,
        "voxelM": r.tsdf.voxel,
        "truncM": r.tsdf.trunc,
        "meshMinWeight": MESH_MIN_WEIGHT,
        "bandM": BAND_M,
        "fusedPixels": r.fused_pixels,
        "structureInput": r.structure_input,
        "meshVertices3cm": mesh.positions.len(),
        "meshTriangles3cm": mesh.triangles.len(),
        "meshTriangles6cm": mesh6.triangles.len(),
        "secondsFuseAndStructure": r.seconds,
        "secondsMesh": mesh_s,
        "rooms": s.rooms.len(),
        "walls": s.walls.len(),
        "doors": s.doors.len(),
        "items": s.items.len(),
        "ceilingHeightM": r.built.map.ceiling_height_m,
        "ceilingLowerBoundM": r.built.map.ceiling_lower_bound_m,
        "structureNotes": s.notes,
        "commit": commit,
        "codeInputs": code_inputs,
    });
    write(&out.join("ours_run.json"), &json(&report)?)?;
    eprintln!(
        "{}: {} rooms, {} walls, {} doors, {} items; mesh {} triangles; {:.1} s",
        out.display(),
        s.rooms.len(),
        s.walls.len(),
        s.doors.len(),
        s.items.len(),
        mesh.triangles.len(),
        r.seconds + mesh_s
    );
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match main_inner(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vigil_recon_eval: {e}");
            ExitCode::FAILURE
        }
    }
}
