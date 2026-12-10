//! The mapping scores over a batch of sites, per site and summarised.
//!
//! Usage:
//!   vigil_map_scores --sites DIR [--structure FILE] [--out OUT.json]
//!   vigil_map_scores --sites DIR [--structure FILE] --check OUT.json
//!
//! DIR holds one directory per site as vigil_map_run writes them:
//! `score.json` (trajectory, occupancy), the structure score (`structure.json`
//! from the run, or another file named by --structure, e.g. the
//! `rebuild-score.json` vigil_map_rebuild writes) and the replay manifest
//! `mapping_<site>.json` (provenance). The table goes to stdout; --out writes
//! it as JSON; --check recomputes it from DIR and fails if OUT differs.

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use vigil_contract::{MapReplayManifest, ZoneKind};
use vigil_mapping_lab::score::RunScore;
use vigil_mapping_lab::structure_score::StructureScore;

const FORMAT: &str = "vigil-mapscores/1";

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SiteRow {
    site: String,
    commit: String,
    tag: String,
    complete: bool,
    back_on_dock: bool,
    duration_s: f64,
    distance_m: f64,
    bumps: usize,
    loop_closures: usize,
    /// SLAM trajectory after the final optimisation / as it ran / wheels only.
    ate_rmse_m: f64,
    ate_max_m: f64,
    online_rmse_m: f64,
    odometry_only_rmse_m: f64,
    heading_rmse_deg: f64,
    free_iou: f64,
    occupied_iou: f64,
    floor_coverage: f64,
    surface_recall: f64,
    rooms_detected: usize,
    rooms_true: usize,
    room_iou_mean: f64,
    room_iou_min: f64,
    wall_rmse_m: f64,
    wall_coverage_5cm: f64,
    interior_doors_found: usize,
    interior_doors: usize,
    entry_door_found: bool,
    door_centre_error_mean_m: Option<f64>,
    door_width_error_mean_abs_m: Option<f64>,
    furniture_precision: f64,
    furniture_recall: f64,
    furniture_kind_accuracy: f64,
    furniture_centre_error_mean_m: Option<f64>,
    furniture_size_error_mean_abs_m: Option<f64>,
    zone_iou: Vec<(ZoneKind, Option<f64>)>,
    places_error_m: Vec<(String, Option<f64>)>,
    /// Measured furniture heights against the physical top (absent without the depth camera).
    furniture_height_error_mean_abs_m: Option<f64>,
    furniture_heights_measured: usize,
    /// The map on the floor plan, against the truth (absent where not registered).
    registration_position_error_m: Option<f64>,
    registration_heading_error_deg: Option<f64>,
    /// Where the wall error comes from (map_quality.rs; absent in older scores):
    /// the LiDAR surfaces, the TSDF mesh, and the fitted faces split into those
    /// with furniture along them and the rest.
    lidar_surface_rms_m: Option<f64>,
    tsdf_wall_rms_m: Option<f64>,
    wall_max_m: f64,
    wall_rms_lined_m: Option<f64>,
    wall_rms_clear_m: Option<f64>,
    faces_lined: Option<usize>,
    thickness_error_mean_abs_m: Option<f64>,
    ceiling_error_m: Option<f64>,
}

/// RMS over faces, each weighted by its length.
fn faces_rms<'a>(faces: impl Iterator<Item = &'a vigil_mapping_lab::map_quality::FaceRow>) -> Option<f64> {
    let (s, l) = faces.fold((0.0, 0.0), |(s, l), f| (s + f.rms_m * f.rms_m * f.length_m, l + f.length_m));
    (l > 0.0).then(|| (s / l).sqrt())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Stat {
    mean: f64,
    min: f64,
    max: f64,
    /// Sites with a value.
    n: usize,
}

fn stat(v: impl Iterator<Item = Option<f64>>) -> Option<Stat> {
    let v: Vec<f64> = v.flatten().collect();
    (!v.is_empty()).then(|| Stat {
        mean: v.iter().sum::<f64>() / v.len() as f64,
        min: v.iter().copied().fold(f64::INFINITY, f64::min),
        max: v.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        n: v.len(),
    })
}

fn mean(v: impl Iterator<Item = f64>) -> Option<f64> {
    let v: Vec<f64> = v.collect();
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    sites: usize,
    complete_and_docked: usize,
    bumps_total: usize,
    rooms_count_correct: usize,
    interior_doors_found: usize,
    interior_doors: usize,
    entry_doors_found: usize,
    stats: Vec<(String, Option<Stat>)>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    format: String,
    structure_file: String,
    sites: Vec<SiteRow>,
    summary: Summary,
}

fn read<T: serde::de::DeserializeOwned>(p: &Path) -> Result<T, String> {
    let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", p.display()))
}

fn row(dir: &Path, structure_file: &str) -> Result<SiteRow, String> {
    let s: RunScore = read(&dir.join("score.json"))?;
    let st: StructureScore = read(&dir.join(structure_file))?;
    let m: MapReplayManifest = read(&dir.join(format!("mapping_{}.json", s.site)))?;
    let interior: Vec<_> = st.doors.iter().filter(|d| !d.entry).collect();
    let found: Vec<_> = st.doors.iter().filter(|d| d.found).collect();
    let matched: Vec<_> = st.furniture.iter().filter(|f| f.detected_kind.is_some()).collect();
    Ok(SiteRow {
        site: s.site.clone(),
        commit: m.provenance.commit.clone(),
        tag: m.provenance.tag.clone(),
        complete: s.outcome == "Some(Complete)",
        back_on_dock: s.finished_on_dock,
        duration_s: s.duration_s,
        distance_m: s.distance_m,
        bumps: s.bump_events,
        loop_closures: s.loop_closures,
        ate_rmse_m: s.slam.rmse_m,
        ate_max_m: s.slam.max_m,
        online_rmse_m: s.online.rmse_m,
        odometry_only_rmse_m: s.odometry_only.rmse_m,
        heading_rmse_deg: s.slam.heading_rmse_deg,
        free_iou: s.occupancy.free_iou,
        occupied_iou: s.occupancy.occupied_iou,
        floor_coverage: s.occupancy.floor_coverage,
        surface_recall: s.occupancy.surface_recall_1cell,
        rooms_detected: st.rooms_detected,
        rooms_true: st.rooms_true,
        room_iou_mean: mean(st.room_iou.iter().map(|r| r.1)).unwrap_or(0.0),
        room_iou_min: st.room_iou.iter().map(|r| r.1).fold(f64::INFINITY, f64::min).min(1.0),
        wall_rmse_m: st.walls.rmse_m,
        wall_coverage_5cm: st.walls.coverage_5cm,
        interior_doors_found: interior.iter().filter(|d| d.found).count(),
        interior_doors: interior.len(),
        entry_door_found: st.doors.iter().any(|d| d.entry && d.found),
        door_centre_error_mean_m: mean(found.iter().filter_map(|d| d.centre_error_m)),
        door_width_error_mean_abs_m: mean(found.iter().filter_map(|d| d.width_error_m.map(f64::abs))),
        furniture_precision: st.furniture_precision,
        furniture_recall: st.furniture_recall,
        furniture_kind_accuracy: st.furniture_kind_accuracy,
        furniture_centre_error_mean_m: mean(matched.iter().filter_map(|f| f.centre_error_m)),
        furniture_size_error_mean_abs_m: mean(matched.iter().filter_map(|f| f.size_error_m).flat_map(|e| [e[0].abs(), e[1].abs()])),
        zone_iou: st.zones.clone(),
        places_error_m: st.places_error_m.clone(),
        furniture_height_error_mean_abs_m: mean(matched.iter().filter_map(|f| f.height_error_m.map(f64::abs))),
        furniture_heights_measured: matched.iter().filter(|f| f.height_error_m.is_some()).count(),
        registration_position_error_m: st.registration.as_ref().map(|r| r.position_error_m),
        registration_heading_error_deg: st.registration.as_ref().map(|r| r.heading_error_deg),
        lidar_surface_rms_m: st.quality.as_ref().filter(|q| q.lidar_surfaces.points > 0).map(|q| q.lidar_surfaces.rms_m),
        tsdf_wall_rms_m: st.quality.as_ref().and_then(|q| q.tsdf_walls.as_ref()).filter(|t| t.points > 0).map(|t| t.rms_m),
        wall_max_m: st.walls.max_m,
        wall_rms_lined_m: st.quality.as_ref().and_then(|q| faces_rms(q.faces.iter().filter(|f| f.lined_by.is_some()))),
        wall_rms_clear_m: st.quality.as_ref().and_then(|q| faces_rms(q.faces.iter().filter(|f| f.lined_by.is_none()))),
        faces_lined: st.quality.as_ref().map(|q| q.faces.iter().filter(|f| f.lined_by.is_some()).count()),
        thickness_error_mean_abs_m: st.quality.as_ref().and_then(|q| mean(q.thickness.iter().map(|t| (t.fitted_m - t.true_m).abs()))),
        ceiling_error_m: st.quality.as_ref().and_then(|q| q.ceiling.error_m),
    })
}

fn report(sites: &Path, structure_file: &str) -> Result<Report, String> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(sites)
        .map_err(|e| format!("{}: {e}", sites.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("score.json").is_file())
        .collect();
    dirs.sort();
    if dirs.is_empty() {
        return Err(format!("{}: no site directories with score.json", sites.display()));
    }
    let rows = dirs.iter().map(|d| row(d, structure_file)).collect::<Result<Vec<_>, _>>()?;
    let zone_kinds: Vec<ZoneKind> = rows.iter().flat_map(|r| r.zone_iou.iter().map(|z| z.0)).fold(Vec::new(), |mut v, k| {
        if !v.contains(&k) {
            v.push(k);
        }
        v
    });
    let place_names: Vec<String> = rows.iter().flat_map(|r| r.places_error_m.iter().map(|p| p.0.clone())).fold(Vec::new(), |mut v, k| {
        if !v.contains(&k) {
            v.push(k);
        }
        v
    });
    let mut stats: Vec<(String, Option<Stat>)> = vec![
        ("ateRmseM".into(), stat(rows.iter().map(|r| Some(r.ate_rmse_m)))),
        ("ateMaxM".into(), stat(rows.iter().map(|r| Some(r.ate_max_m)))),
        ("odometryOnlyRmseM".into(), stat(rows.iter().map(|r| Some(r.odometry_only_rmse_m)))),
        ("headingRmseDeg".into(), stat(rows.iter().map(|r| Some(r.heading_rmse_deg)))),
        ("durationS".into(), stat(rows.iter().map(|r| Some(r.duration_s)))),
        ("freeIou".into(), stat(rows.iter().map(|r| Some(r.free_iou)))),
        ("occupiedIou".into(), stat(rows.iter().map(|r| Some(r.occupied_iou)))),
        ("floorCoverage".into(), stat(rows.iter().map(|r| Some(r.floor_coverage)))),
        ("roomIouMean".into(), stat(rows.iter().map(|r| Some(r.room_iou_mean)))),
        ("wallRmseM".into(), stat(rows.iter().map(|r| Some(r.wall_rmse_m)))),
        ("wallMaxM".into(), stat(rows.iter().map(|r| Some(r.wall_max_m)))),
        ("wallRmsLinedM".into(), stat(rows.iter().map(|r| r.wall_rms_lined_m))),
        ("wallRmsClearM".into(), stat(rows.iter().map(|r| r.wall_rms_clear_m))),
        ("facesLined".into(), stat(rows.iter().map(|r| r.faces_lined.map(|n| n as f64)))),
        ("lidarSurfaceRmsM".into(), stat(rows.iter().map(|r| r.lidar_surface_rms_m))),
        ("tsdfWallRmsM".into(), stat(rows.iter().map(|r| r.tsdf_wall_rms_m))),
        ("thicknessErrorM".into(), stat(rows.iter().map(|r| r.thickness_error_mean_abs_m))),
        ("ceilingErrorM".into(), stat(rows.iter().map(|r| r.ceiling_error_m))),
        ("doorCentreErrorM".into(), stat(rows.iter().map(|r| r.door_centre_error_mean_m))),
        ("furniturePrecision".into(), stat(rows.iter().map(|r| Some(r.furniture_precision)))),
        ("furnitureRecall".into(), stat(rows.iter().map(|r| Some(r.furniture_recall)))),
        ("furnitureKindAccuracy".into(), stat(rows.iter().map(|r| Some(r.furniture_kind_accuracy)))),
        ("furnitureCentreErrorM".into(), stat(rows.iter().map(|r| r.furniture_centre_error_mean_m))),
        ("furnitureHeightErrorM".into(), stat(rows.iter().map(|r| r.furniture_height_error_mean_abs_m))),
        ("registrationPositionErrorM".into(), stat(rows.iter().map(|r| r.registration_position_error_m))),
        ("registrationHeadingErrorDeg".into(), stat(rows.iter().map(|r| r.registration_heading_error_deg))),
    ];
    for k in &zone_kinds {
        let v = rows.iter().map(|r| r.zone_iou.iter().find(|z| z.0 == *k).and_then(|z| z.1));
        stats.push((format!("zoneIou{k:?}"), stat(v)));
    }
    for p in &place_names {
        let v = rows.iter().map(|r| r.places_error_m.iter().find(|z| z.0 == *p).and_then(|z| z.1));
        stats.push((format!("placeErrorM.{p}"), stat(v)));
    }
    let summary = Summary {
        sites: rows.len(),
        complete_and_docked: rows.iter().filter(|r| r.complete && r.back_on_dock).count(),
        bumps_total: rows.iter().map(|r| r.bumps).sum(),
        rooms_count_correct: rows.iter().filter(|r| r.rooms_detected == r.rooms_true).count(),
        interior_doors_found: rows.iter().map(|r| r.interior_doors_found).sum(),
        interior_doors: rows.iter().map(|r| r.interior_doors).sum(),
        entry_doors_found: rows.iter().filter(|r| r.entry_door_found).count(),
        stats,
    };
    Ok(Report { format: FORMAT.into(), structure_file: structure_file.into(), sites: rows, summary })
}

fn opt(v: Option<f64>, scale: f64) -> String {
    v.map(|x| format!("{:.0}", x * scale)).unwrap_or_else(|| "-".into())
}

fn print(r: &Report) {
    println!("structure from {} (lengths in cm unless marked)", r.structure_file);
    println!(
        "{:<8} {:>7} {:>5} {:>5} {:>4} {:>4} {:>6} {:>5} {:>5} {:>5} {:>5} {:>5} {:>5} {:>5} {:>6} {:>5} {:>5} {:>4} {:>4}  {:<14} {}",
        "site", "commit", "done", "s", "bump", "ATE", "odomM", "free", "rooms", "rIoU", "wall", "doors", "entry", "dErr", "furnPR", "kind", "fErr", "hErr", "reg", "zones IoU", "places err"
    );
    for s in &r.sites {
        println!(
            "{:<8} {:>7} {:>5} {:>5.0} {:>4} {:>4.1} {:>6.2} {:>5.2} {:>2}/{:<2} {:>5.2} {:>5.0} {:>2}/{:<2} {:>5} {:>5} {:.2}/{:.2} {:>5.2} {:>5} {:>4} {:>4}  {:<14} {}",
            s.site,
            s.commit,
            if s.complete && s.back_on_dock { "yes" } else { "NO" },
            s.duration_s,
            s.bumps,
            s.ate_rmse_m * 100.0,
            s.odometry_only_rmse_m,
            s.free_iou,
            s.rooms_detected,
            s.rooms_true,
            s.room_iou_mean,
            s.wall_rmse_m * 100.0,
            s.interior_doors_found,
            s.interior_doors,
            if s.entry_door_found { "yes" } else { "no" },
            opt(s.door_centre_error_mean_m, 100.0),
            s.furniture_precision,
            s.furniture_recall,
            s.furniture_kind_accuracy,
            opt(s.furniture_centre_error_mean_m, 100.0),
            opt(s.furniture_height_error_mean_abs_m, 100.0),
            opt(s.registration_position_error_m, 100.0),
            s.zone_iou.iter().map(|z| z.1.map(|v| format!("{v:.2}")).unwrap_or_else(|| "-".into())).collect::<Vec<_>>().join(","),
            s.places_error_m.iter().map(|p| opt(p.1, 100.0)).collect::<Vec<_>>().join(","),
        );
    }
    let m = &r.summary;
    println!(
        "{} sites: {} complete and back on the dock, {} bumps, room count right on {}, interior doors {}/{}, entry door {}/{}",
        m.sites, m.complete_and_docked, m.bumps_total, m.rooms_count_correct, m.interior_doors_found, m.interior_doors, m.entry_doors_found, m.sites
    );
    for (name, s) in &m.stats {
        if let Some(s) = s {
            println!("  {name:<28} mean {:>8.3}  min {:>8.3}  max {:>8.3}  (n {})", s.mean, s.min, s.max, s.n);
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(sites) = arg(&args, "--sites") else {
        eprintln!("usage: vigil_map_scores --sites DIR [--structure FILE] [--out OUT.json | --check OUT.json]");
        return ExitCode::from(2);
    };
    let structure_file = arg(&args, "--structure").unwrap_or("structure.json");
    let r = match report(Path::new(sites), structure_file) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    print(&r);
    let json = serde_json::to_string_pretty(&r).expect("report json") + "\n";
    if let Some(check) = arg(&args, "--check") {
        return match std::fs::read_to_string(check) {
            Ok(old) if old == json => {
                println!("check: {check} matches {sites}");
                ExitCode::SUCCESS
            }
            Ok(_) => {
                eprintln!("check: {check} differs from the scores in {sites}");
                ExitCode::FAILURE
            }
            Err(e) => {
                eprintln!("check: {check}: {e}");
                ExitCode::FAILURE
            }
        };
    }
    if let Some(out) = arg(&args, "--out") {
        if let Err(e) = std::fs::write(out, json) {
            eprintln!("writing {out}: {e}");
            return ExitCode::FAILURE;
        }
        println!("wrote {out}");
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_skips_missing_values() {
        let s = stat([Some(1.0), None, Some(3.0)].into_iter()).expect("two values");
        assert_eq!((s.mean, s.min, s.max, s.n), (2.0, 1.0, 3.0, 2));
        assert!(stat([None, None].into_iter()).is_none());
    }
}
