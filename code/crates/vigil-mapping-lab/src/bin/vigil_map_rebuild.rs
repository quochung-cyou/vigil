//! Rebuild a site map from a written mapping replay and score it: the
//! structure, furniture, zone and place steps re-run on the replay's final
//! occupancy and keyframe points, without driving the robot again.
//!
//! Usage:
//!   vigil_map_rebuild --dir DIR --name mapping_night --site night [--stored | --reproduce | --run-frame] [--plan-rotation-deg D] [--out FILE.json]
//!
//! The replay's grid gives each cell's final state; its LiDAR points, grouped
//! by keyframe time, are the keyframes (already at their final pose).
//!
//! `--stored` scores the site map the run wrote (`NAME_sitemap.json`) instead
//! of a re-extraction, which can segment the rooms differently from the run
//! (the replay's grid and millimetre points are not the run's exact inputs):
//! its surfaces come from the replay's keyframes if the map predates them,
//! and the TSDF row from the run's mesh file.
//!
//! `--run-frame` re-extracts in the run's plan frame (read from its site
//! map's walls) and scores the TSDF row on the run's mesh: the same inputs
//! as `--stored` but today's structure code, so the two compare directly.

use std::path::PathBuf;
use std::process::ExitCode;
use vigil_contract::MapReplayManifest;
use vigil_mapping::occupancy::{Occupancy, L_HIT};
use vigil_mapping::sitemap::{build_from_parts_with, RunFacts};
use vigil_mapping::Se2;
use vigil_mapping_lab::site::Site;
use vigil_mapping_lab::structure_score::{detected_from_map, score_structure};

/// Uniform in ±0.5 mm (half the replay's millimetre quantum), from a seed
/// and a counter (SplitMix64, S. Vigna).
fn half_mm(seed: u64, k: &mut u64) -> f64 {
    *k += 1;
    let mut z = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(*k);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    ((z >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 0.001
}

/// The extraction under input changes far below what the map can resolve:
/// the grid's origin by ±1 µm, the plan frame by ±0.01°, every point by up
/// to ±0.5 mm. The rooms (1 cm), the doors (2 cm) and the fitted-face RMS
/// (1 mm: what a 0.01° turn really moves a face 6 m out) must come out the
/// same; exit 0 if they all do.
fn robustness(
    occ: &Occupancy,
    kfs: &[(Se2, Vec<[f64; 2]>)],
    facts: &RunFacts,
    cfg: &vigil_mapping::structure::StructureConfig,
    site: &Site,
    base: &vigil_mapping::sitemap::Built,
    lidar_h: f64,
) -> ExitCode {
    use vigil_mapping::structure::StructureConfig;
    let score = |map: &vigil_contract::SiteMap| {
        let d = detected_from_map(map, &site.dock);
        vigil_mapping_lab::map_quality::score_map_quality(site, map, &d, None, lidar_h).fitted_faces.rms_m
    };
    let base_rms = score(&base.map);
    let rot = base.structure.frame.rot;
    let mut cases: Vec<(String, Occupancy, Vec<(Se2, Vec<[f64; 2]>)>, StructureConfig)> = Vec::new();
    for (name, d) in [("origin x +1 µm", [1e-6, 0.0]), ("origin x −1 µm", [-1e-6, 0.0]), ("origin y +1 µm", [0.0, 1e-6]), ("origin y −1 µm", [0.0, -1e-6])] {
        let mut o = occ.clone();
        o.origin = [o.origin[0] + d[0], o.origin[1] + d[1]];
        cases.push((name.into(), o, kfs.to_vec(), cfg.clone()));
    }
    for (name, d) in [("plan +0.01°", 0.01f64), ("plan −0.01°", -0.01)] {
        cases.push((name.into(), occ.clone(), kfs.to_vec(), StructureConfig { plan_rotation_rad: Some(rot + d.to_radians()), ..cfg.clone() }));
    }
    for seed in [1u64, 2] {
        let mut k = 0u64;
        let mut jittered = Vec::with_capacity(kfs.len());
        for (pose, pts) in kfs {
            // A map-frame offset, turned into the keyframe's frame.
            let (s, c) = (-pose.th).sin_cos();
            let mut out = Vec::with_capacity(pts.len());
            for q in pts {
                let (dx, dy) = (half_mm(seed, &mut k), half_mm(seed, &mut k));
                out.push([q[0] + c * dx - s * dy, q[1] + s * dx + c * dy]);
            }
            jittered.push((*pose, out));
        }
        cases.push((format!("points ±0.5 mm (seed {seed})"), occ.clone(), jittered, cfg.clone()));
    }
    let mut all_same = true;
    for (name, o, k, c) in &cases {
        let refs: Vec<(Se2, &[[f64; 2]])> = k.iter().map(|(p, v)| (*p, v.as_slice())).collect();
        let b = build_from_parts_with(o, &refs, None, facts, k.len() as u32, 0, 0, c);
        let mut diffs = vigil_mapping_lab::structure_score::room_differences(&base.map, &b.map, 0.01);
        if b.map.doors.len() != base.map.doors.len() {
            diffs.push(format!("{} doors, not {}", b.map.doors.len(), base.map.doors.len()));
        } else {
            for (x, y) in base.map.doors.iter().zip(&b.map.doors) {
                let moved = (x.centre[0] - y.centre[0]).hypot(x.centre[1] - y.centre[1]);
                if moved > 0.02 || x.state != y.state {
                    diffs.push(format!("{} at {:?} {:?} moved {moved:.3} m, now {:?}", x.opening.id, x.centre, x.state, y.state));
                }
            }
        }
        let rms = score(&b.map);
        if (rms - base_rms).abs() > 0.001 {
            diffs.push(format!("fitted-face RMS {rms:.4} m, not {base_rms:.4}"));
        }
        println!("{name}: {}", if diffs.is_empty() { "same".to_string() } else { diffs.join("; ") });
        all_same &= diffs.is_empty();
    }
    if all_same {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let (Some(dir), Some(name), Some(site)) = (arg(&args, "--dir"), arg(&args, "--name"), arg(&args, "--site")) else {
        eprintln!("usage: vigil_map_rebuild --dir DIR --name NAME --site SITE [--out FILE]");
        return ExitCode::from(2);
    };
    let dir = PathBuf::from(dir);
    let problems = vigil_mapping_lab::replay::check(&dir, name);
    if !problems.is_empty() {
        eprintln!("replay check failed: {problems:?}");
        return ExitCode::FAILURE;
    }
    let m: MapReplayManifest = serde_json::from_slice(&std::fs::read(dir.join(format!("{name}.json"))).expect("manifest")).expect("manifest json");
    let payload = std::fs::read(dir.join(&m.payload)).expect("payload");
    let sec = |n: &str| m.sections.iter().find(|s| s.name == n).expect("section");
    // Grid.
    let g = &m.grid;
    // The manifest holds the grid's origin and cell size as f32; the run's
    // were whole micrometres in f64. Back to those, or every cell edge moves
    // by ~1e-7 m and the structure's resampling of it changes.
    let um = |v: f32| (v as f64 * 1e6).round() / 1e6;
    let (origin, res) = ([um(g.origin[0]), um(g.origin[1])], um(g.res));
    let mut occ = Occupancy::new(origin, [origin[0] + g.w as f64 * res, origin[1] + g.h as f64 * res], res);
    let gs = sec("grid");
    for i in 0..(g.w * g.h) as usize {
        let o = gs.offset as usize + 3 * i;
        let state = payload[o];
        let ds = u16::from_le_bytes([payload[o + 1], payload[o + 2]]);
        if ds != u16::MAX {
            occ.first_seen_s[i] = ds as f32 / 10.0;
        }
        occ.logodds[i] = match state {
            1 => -2.0 * L_HIT,
            2 => 2.0 * L_HIT,
            _ => 0.0,
        };
    }
    // Keyframe batches (vigil-mapreplay/2): each keyframe's final pose and
    // its LiDAR points, stored in the map frame and taken back into the
    // keyframe's frame here (the structure step needs where each was seen from).
    let (ks, ls) = (sec("keyframes"), sec("lidar"));
    let u32_at = |o: usize| u32::from_le_bytes([payload[o], payload[o + 1], payload[o + 2], payload[o + 3]]);
    let f32_at = |o: usize| f32::from_le_bytes([payload[o], payload[o + 1], payload[o + 2], payload[o + 3]]) as f64;
    let mut kfs: Vec<(Se2, Vec<[f64; 2]>)> = Vec::new();
    for k in 0..ks.count as usize {
        let o = ks.offset as usize + 32 * k;
        let pose = Se2::new(f32_at(o + 4), f32_at(o + 8), f32_at(o + 12));
        let to_kf = pose.inverse();
        let (first, count) = (u32_at(o + 16) as usize, u32_at(o + 20) as usize);
        let pts = (first..first + count)
            .map(|i| {
                let p = ls.offset as usize + 4 * i;
                to_kf.apply([
                    i16::from_le_bytes([payload[p], payload[p + 1]]) as f64 / 1000.0,
                    i16::from_le_bytes([payload[p + 2], payload[p + 3]]) as f64 / 1000.0,
                ])
            })
            .collect();
        kfs.push((pose, pts));
    }
    let kf_refs: Vec<(Se2, &[[f64; 2]])> = kfs.iter().map(|(pose, p)| (*pose, p.as_slice())).collect();
    let site = match Site::by_name(site) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let facts = RunFacts {
        space_id: site.name.clone(),
        robot_id: "robot".into(),
        outcome: "rebuilt from replay".into(),
        duration_s: m.duration_s as f64,
        distance_m: 0.0,
        back_on_dock: true,
    };
    let flag = |f: &str| args.iter().any(|a| a == f);
    let (stored, reproduce, run_frame) = (flag("--stored"), flag("--reproduce"), flag("--run-frame"));
    // The run's own site map, when it is to be scored or reproduced, or its plan frame and mesh reused.
    let stored_map: Option<vigil_contract::SiteMap> = if stored || reproduce || run_frame {
        let path = dir.join(format!("{name}_sitemap.json"));
        match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string())) {
            Ok(m) => Some(m),
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                return ExitCode::FAILURE;
            }
        }
    } else {
        None
    };
    // The plan frame: the run's as its replay records it, else from its site
    // map's walls (axis-aligned in it; replays before planRotationRad), or as given.
    let mut cfg = vigil_mapping::structure::StructureConfig::default();
    if let Some(map) = &stored_map {
        cfg.plan_rotation_rad = m.plan_rotation_rad.or_else(|| vigil_mapping_lab::structure_score::plan_rotation_of(map));
    }
    if let Some(deg) = arg(&args, "--plan-rotation-deg").and_then(|s| s.parse::<f64>().ok()) {
        cfg.plan_rotation_rad = Some(deg.to_radians());
    }
    let mut built = build_from_parts_with(&occ, &kf_refs, None, &facts, kfs.len() as u32, 0, 0, &cfg);
    if flag("--robustness") {
        return robustness(&occ, &kfs, &facts, &cfg, &site, &built, m.lidar_height_m as f64);
    }
    if reproduce {
        let run = stored_map.as_ref().expect("read above");
        // The replay's grid against the occupancy the run's map carries, cell by cell where they overlap.
        if let Ok(cells) = run.occupancy.decode() {
            let (o, res) = (run.occupancy.origin, run.occupancy.res as f64);
            let (mut same, mut differ) = (0usize, 0usize);
            for (k, s) in cells.iter().enumerate() {
                let (x, y) = (k % run.occupancy.w as usize, k / run.occupancy.w as usize);
                let p = [o[0] as f64 + (x as f64 + 0.5) * res, o[1] as f64 + (y as f64 + 0.5) * res];
                if let Some(c) = occ.cell_of(p) {
                    let ours = match occ.state(c) {
                        vigil_mapping::Cell::Free => vigil_contract::OccupancyState::Free,
                        vigil_mapping::Cell::Occupied => vigil_contract::OccupancyState::Occupied,
                        vigil_mapping::Cell::Unknown => vigil_contract::OccupancyState::Unknown,
                    };
                    if ours == *s {
                        same += 1;
                    } else {
                        differ += 1;
                    }
                }
            }
            println!("grid: {same} cells as the run's, {differ} different");
        }
        let diffs = vigil_mapping_lab::structure_score::room_differences(run, &built.map, 0.02);
        for (a, b) in vigil_mapping_lab::structure_score::room_kind_differences(run, &built.map, 0.02) {
            println!("note: a room the run named {a:?} is {b:?} here (no depth fusion in a rebuild)");
        }
        if diffs.is_empty() {
            println!("reproduced: {} rooms within 2 cm of the run's", run.rooms.len());
            return ExitCode::SUCCESS;
        }
        for d in &diffs {
            println!("differs: {d}");
        }
        return ExitCode::FAILURE;
    }
    // The run's mesh, for the TSDF row (a rebuild fuses no depth).
    let mut mesh = None;
    if let Some(r) = stored_map.as_ref().and_then(|m| m.mesh.as_ref()) {
        match std::fs::read(dir.join(&r.file)).map_err(|e| e.to_string()).and_then(|b| vigil_mapping::replay::decode_mesh(&b)) {
            Ok(m) => mesh = Some(m),
            Err(e) => {
                eprintln!("{}: {e}", r.file);
                return ExitCode::FAILURE;
            }
        }
    }
    if let Some(mut map) = stored_map.filter(|_| stored) {
        if map.surfaces.is_empty() {
            map.surfaces = vigil_mapping::surfaces::from_keyframes(&kf_refs);
        }
        built.map = map;
    }
    for n in &built.structure.notes {
        eprintln!("{n}");
    }
    eprintln!("plan frame rotation {:.2}°", built.structure.frame.rot.to_degrees());
    let detected = detected_from_map(&built.map, &site.dock);
    let mut score = score_structure(&site, &detected);
    // No depth fusion in a rebuild: the TSDF row comes only from a stored run's mesh.
    score.quality = Some(vigil_mapping_lab::map_quality::score_map_quality(&site, &built.map, &detected, mesh.as_ref(), m.lidar_height_m as f64));
    let json = serde_json::to_string_pretty(&score).expect("score");
    println!("{json}");
    if let Some(out) = arg(&args, "--out") {
        let doc = serde_json::json!({ "siteMap": built.map, "structure": score });
        if let Err(e) = std::fs::write(out, serde_json::to_string_pretty(&doc).expect("json")) {
            eprintln!("writing {out}: {e}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
