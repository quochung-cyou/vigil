//! Run the robot's onboarding mapping mission in one simulated apartment and
//! score its map.
//!
//! Usage:
//!   vigil_map_run --site night [--seed 1] [--out DIR]
//!   vigil_map_run --site wing-3 --out ../code/target-mapping/out/wing-3
//!   vigil_map_run --list            the sites
//!
//! Writes `score.json` and `map.pgm` (the occupancy map: white free, black
//! occupied, grey unknown) into DIR when given; prints the score.

use std::path::PathBuf;
use std::process::ExitCode;
use vigil_mapping::{ExploreConfig, SlamConfig};
use vigil_mapping_lab::run::{occupancy_pgm, run_mapping, MESH_MIN_WEIGHT};
use vigil_mapping_lab::score::score_run;
use vigil_mapping_lab::site::{site_names, Site};

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--list") {
        for s in site_names() {
            println!("{s}");
        }
        return ExitCode::SUCCESS;
    }
    let name = arg(&args, "--site").unwrap_or("night");
    let seed: u64 = arg(&args, "--seed").and_then(|s| s.parse().ok()).unwrap_or(1);
    let site = match Site::by_name(name) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let run = run_mapping(site, seed, SlamConfig::default(), ExploreConfig::default());
    let score = score_run(&run);
    let json = serde_json::to_string_pretty(&score).expect("score serialises");
    println!("{json}");
    let facts = vigil_mapping::sitemap::RunFacts {
        space_id: run.site.name.clone(),
        robot_id: "robot".into(),
        outcome: format!("{:?}", run.outcome.clone().unwrap_or(vigil_mapping::Outcome::TimeBudget)),
        duration_s: run.duration_s,
        distance_m: run.distance_m,
        back_on_dock: run.finished_on_dock,
    };
    let mut built = vigil_mapping::sitemap::build(&run.slam, run.tsdf.as_ref(), &facts);
    eprintln!("depth: {} D435 frames fused (one per keyframe)", run.depth_frames);
    // Onboarding: place the map on the care home's floor plan (walls only),
    // starting from the apartment's outline centre the installer picks.
    // The apartment the installer picks on the plan: its walls and outline
    // (the plan of a wing site holds every apartment), in the apartment's
    // own frame, the one its room node, robot and care plan work in.
    let site = &run.site;
    let plan_walls: Vec<vigil_contract::Wall> = site
        .walls()
        .into_iter()
        .map(|w| vigil_contract::Wall { a: site.to_apartment(w.a), b: site.to_apartment(w.b), ..w.clone() })
        .collect();
    let plan = vigil_mapping::register::plan_points(&plan_walls.iter().collect::<Vec<_>>());
    // Plan side: the area centroid of the apartment's rooms. Map side: the
    // centroid of the free floor the robot mapped.
    let (mut area, mut cx, mut cy) = (0.0f64, 0.0f64, 0.0f64);
    for r in site.rooms() {
        let p: Vec<[f32; 2]> = r.polygon.iter().map(|q| site.to_apartment(*q)).collect();
        for i in 0..p.len() {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            let cross = a[0] as f64 * b[1] as f64 - b[0] as f64 * a[1] as f64;
            area += cross / 2.0;
            cx += (a[0] as f64 + b[0] as f64) * cross / 6.0;
            cy += (a[1] as f64 + b[1] as f64) * cross / 6.0;
        }
    }
    let plan_centre = [cx / area, cy / area];
    let occ = &run.slam.occupancy;
    let free: Vec<[f64; 2]> = (0..occ.h)
        .flat_map(|y| (0..occ.w).map(move |x| (x, y)))
        .filter(|&c| occ.state(c) == vigil_mapping::Cell::Free)
        .map(|c| occ.centre_of(c))
        .collect();
    let nf = free.len().max(1) as f64;
    let map_centre = free.iter().fold([0.0, 0.0], |s, p| [s[0] + p[0] / nf, s[1] + p[1] / nf]);
    let map_points: Vec<[f64; 2]> = run.slam.keyframes.iter().flat_map(|k| k.points.iter().map(move |p| k.pose.apply(*p))).collect();
    let registration = vigil_mapping::register::register_about(&map_points, map_centre, &plan, plan_centre);
    if let Some(r) = &registration {
        built.map.registration = Some(vigil_mapping::register::to_contract(r, &format!("{}-apartment-plan", run.site.name)));
    }
    // The 3D model for the website: the volume at twice the voxel, meshed.
    let mesh = run.tsdf.as_ref().map(|t| vigil_mapping::mesh::marching_cubes(&t.downsampled(), MESH_MIN_WEIGHT));
    let detected = vigil_mapping_lab::structure_score::detected_from_map(&built.map, &run.site.dock);
    let mut structure = vigil_mapping_lab::structure_score::score_structure(&run.site, &detected);
    structure.registration = registration.map(|r| vigil_mapping_lab::structure_score::registration_score(&r, &run.site.dock_in_apartment()));
    structure.quality = Some(vigil_mapping_lab::map_quality::score_map_quality(&run.site, &built.map, &detected, mesh.as_ref(), vigil_world::devices::LIDAR_MOUNT_M as f64));
    let structure_json = serde_json::to_string_pretty(&structure).expect("structure score serialises");
    eprintln!("{structure_json}");
    let mesh_file = format!("mapping_{}_mesh.bin", run.site.name);
    let mesh_data = match mesh.as_ref().filter(|m| !m.triangles.is_empty()).map(vigil_mapping::replay::mesh_bytes).transpose() {
        Ok(m) => m,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    if let (Some(m), Some(b)) = (&mesh, &mesh_data) {
        built.map.mesh = Some(vigil_contract::MeshRef {
            file: mesh_file.clone(),
            sha256: vigil_mapping_lab::replay::sha256_hex(b),
            vertices: m.positions.len() as u32,
            triangles: m.triangles.len() as u32,
            voxel_m: (2.0 * vigil_mapping::tsdf::VOXEL_M) as f32,
        });
        eprintln!("mesh: {} vertices, {} triangles, {} bytes", m.positions.len(), m.triangles.len(), b.len());
    }
    let map_json = serde_json::to_string_pretty(&built.map).expect("site map serialises");
    for e in &run.events {
        eprintln!("{:7.1} s  {}", e.t, e.what);
    }
    eprintln!("loop closures: {}", run.slam.loops.len());
    for b in &run.bump_at {
        eprintln!("bump at world ({:.2}, {:.2}) heading {:.0}°", b[0], b[1], b[2].to_degrees());
    }
    let here = run.slam.pose;
    for (c, n, reach) in vigil_mapping::explore::frontier_report(&run.slam.occupancy, [here.x as f32, here.y as f32], &ExploreConfig::default()) {
        eprintln!("frontier at ({:6.2}, {:6.2}) map frame, {n:4} cells, reachable: {reach}", c[0], c[1]);
    }
    if let Some(dir) = arg(&args, "--out") {
        let dir = PathBuf::from(dir);
        if let Err(e) = std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(dir.join("score.json"), &json))
            .and_then(|_| std::fs::write(dir.join("structure.json"), &structure_json))
            .and_then(|_| std::fs::write(dir.join("sitemap.json"), &map_json))
            .and_then(|_| std::fs::write(dir.join("map.pgm"), occupancy_pgm(&run.slam.occupancy)))
            .and_then(|_| mesh_data.as_ref().map_or(Ok(()), |b| std::fs::write(dir.join(&mesh_file), b)))
        {
            eprintln!("writing {}: {e}", dir.display());
            return ExitCode::FAILURE;
        }
        let layout_json = serde_json::to_vec(&run.site.layout).expect("layout serialises");
        let mut inputs = vec![["site layout (simulation ground truth, used for physics only)".into(), vigil_mapping_lab::replay::sha256_hex(&layout_json)]];
        // Code not yet committed is named by the hash of its diff, so the
        // replay never claims a commit it was not built from.
        let (commit, code) = vigil_mapping_lab::provenance::code_state();
        inputs.extend(code);
        let provenance = vigil_contract::ReplayProvenance {
            command: args.join(" "),
            commit,
            inputs,
            tag: "measured (simulation): the product's mapping output on simulated sensors".into(),
        };
        let name = format!("mapping_{}", run.site.name);
        let objects = vigil_mapping::replay::objects(&built.map, &run.slam.occupancy, run.duration_s as f32, &built.front_measured);
        match vigil_mapping_lab::replay::write(&run, &dir, &name, map_json.as_bytes(), provenance, objects, Some(built.structure.frame.rot)) {
            Ok(m) => eprintln!("replay: {} ({} bytes)", dir.join(format!("{name}.json")).display(), m.payload_bytes),
            Err(e) => {
                eprintln!("writing the replay: {e}");
                return ExitCode::FAILURE;
            }
        }
        let problems = vigil_mapping_lab::replay::check(&dir, &name);
        if !problems.is_empty() {
            eprintln!("replay check failed: {problems:?}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
