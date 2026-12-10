//! The walking aid at the poses the product meets it in, rendered in the
//! camera's room of the World's apartment, and a model's walker on them
//! through the product's perceiver (PERCEPTION-W: M1's walker misses found
//! by ROBOTSENS-D30, and M2's evaluation).
//!
//!   vigil_walker_poses --render rest|sweep|random --out DIR [--scenes N] [--repeat K]
//!                      [--seed S] [--sweep-deg D] [--variation nominal|drawn]
//!   vigil_walker_poses --score rest|sweep|random --out DIR --models A[,B...] [--out-json J]
//!   vigil_walker_poses --bars REST.json,RANDOM.json,SWEEP.json [--out-json J]
//!   vigil_walker_poses --list     the poses, nothing rendered
//!   vigil_walker_poses --refused rest|sweep|random --out DIR --seed S [--scenes N] [--repeat K]
//!                      [--sweep-deg D] [--variation nominal|drawn] [--out-json J]
//!
//! `--refused` replays a render's draws, with the arguments it was rendered
//! with, and renders nothing and runs no model: each scene the render
//! refused (no place for its people clear of the walker), with its index,
//! pose, company, the number of people the company places, the rule that
//! refused it (`walker_poses::Refusal`) and the clearances (the walker
//! centre's and the rule's own, `walker_poses::clearance`). It checks the
//! replay against the rendered set DIR/SET scene by scene (every kept
//! scene's rows: their count, the walker's place, heading and pose name, the
//! people's ids and floor positions; no row for a refused scene) and
//! against DIR/SET/provenance.json's counts, and fails on any difference.
//!
//! `--bars` reads three `--score` outputs (W-A, W-B, W-C, each scored with
//! --models M1,M2) and judges the second model by the M2 registration's
//! W.3.1 bars (W1-W7), the first as the reference: one line per bar, pass
//! or FAIL, and "W.3.1: every bar passes" or not.
//!
//! `--render` writes DIR/SET as a labelled split (vigil_perception_lab::dataset,
//! v2 classes; perception/walker_audit.py and dataset.py read it) and
//! DIR/dataset.json. Each meta.jsonl row carries `walker_pose` (the pose's
//! name and who is in the room), `walker_yaw` and `scene`:
//! - `rest`: every rest pose and probe pose (walker_poses) and the Bedside
//!   habit's slide (scene k at the fraction (k + ½) / N of the way,
//!   `walker_poses::slide_pose`) with every company (walker_poses::Company),
//!   N scenes each, each scene captured K times (fresh sensor noise per
//!   capture, the scene still);
//! - `sweep`: each rest and probe place turned through every heading in
//!   steps of D degrees (headings whose footprint meets an item or a wall
//!   are refused and counted), the resident in bed, N scenes each, K captures;
//! - `random`: the walker anywhere free in the room at any heading, clear of
//!   everything, with a company drawn uniformly, N scenes, K captures.
//! Scene j of a set is drawn from ChaCha8Rng seeded S × 1,000,003 + j; capture
//! i of the set is noise-seeded (S, i). A scene that finds no place for its
//! people clear of the walker is refused and counted, never nudged.
//!
//! `--score` runs each model's perceiver (`Lab::perceiver`: the product's,
//! `PerceptionConfig::default()`) over each scene's captures in order, a
//! fresh perceiver per scene at the camera period (vigil_perception::spec
//! rate), and reports per pose (and per pose and company): the captures
//! where the render shows the walker; where the network marks it as exactly
//! one walker region (decode, the product's region rule) holding its pixels
//! (the render's class, seg.u8), and where as two or more (one walker in
//! pieces); the network's walker regions holding none of its pixels (false
//! walkers); where the perceiver reports a walker, within `HIT_M` of the
//! truth, and that report's distance from the truth (p50, p95, max). Its
//! output records the configuration it ran, by name and Debug string
//! (`config_record`).

use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use vigil_nav::Pose2;
use vigil_perception_lab::dataset::SplitWriter;
use vigil_perception_lab::stage::Lab;
use vigil_perception_lab::walker_poses::{self, Company, RestPose};

/// A network region or a reported walker counts as on the true walker
/// within this distance of its centre on the walker plane, m [D: about the
/// walker's half diagonal, (0.60² + 0.55²)^½ / 2 = 0.41 m].
const HIT_M: f32 = 0.41;

struct Args {
    render: Option<String>,
    /// `--refused SET`: the render's refused scenes, replayed (nothing rendered).
    refused: Option<String>,
    score: Option<String>,
    out: PathBuf,
    scenes: usize,
    repeat: usize,
    seed: u64,
    sweep_deg: f32,
    drawn: bool,
    models: Vec<PathBuf>,
    out_json: Option<PathBuf>,
    list: bool,
    bars: Vec<PathBuf>,
    /// Where a render comes from when not from a clean commit: an export tree,
    /// "BASE_SHA+PATCH_SHA256" (the M2 registration's W.5), into dataset.json.
    provenance: Option<String>,
}

fn parse() -> Result<Args, String> {
    let mut a = Args {
        render: None,
        refused: None,
        score: None,
        out: PathBuf::new(),
        scenes: 20,
        repeat: 5,
        seed: 0,
        sweep_deg: 5.0,
        drawn: false,
        models: Vec::new(),
        out_json: None,
        list: false,
        bars: Vec::new(),
        provenance: None,
    };
    let mut it = std::env::args().skip(1);
    let mut seed_given = false;
    while let Some(k) = it.next() {
        let mut val = || it.next().ok_or_else(|| format!("{k} needs a value"));
        match k.as_str() {
            "--render" => a.render = Some(val()?),
            "--refused" => a.refused = Some(val()?),
            "--score" => a.score = Some(val()?),
            "--out" => a.out = PathBuf::from(val()?),
            "--scenes" => a.scenes = val()?.parse().map_err(|e| format!("--scenes: {e}"))?,
            "--repeat" => a.repeat = val()?.parse().map_err(|e| format!("--repeat: {e}"))?,
            "--seed" => {
                a.seed = val()?.parse().map_err(|e| format!("--seed: {e}"))?;
                seed_given = true;
            }
            "--sweep-deg" => a.sweep_deg = val()?.parse().map_err(|e| format!("--sweep-deg: {e}"))?,
            "--variation" => {
                a.drawn = match val()?.as_str() {
                    "nominal" => false,
                    "drawn" => true,
                    o => return Err(format!("--variation {o}: nominal or drawn")),
                }
            }
            "--models" => a.models = val()?.split(',').map(PathBuf::from).collect(),
            "--out-json" => a.out_json = Some(PathBuf::from(val()?)),
            "--list" => a.list = true,
            "--bars" => a.bars = val()?.split(',').map(PathBuf::from).collect(),
            "--provenance" => {
                let p = val()?;
                let hex = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
                if !p.split_once('+').is_some_and(|(b, s)| hex(b, 40) && hex(s, 64)) {
                    return Err(format!("--provenance {p}: BASE_SHA+PATCH_SHA256"));
                }
                a.provenance = Some(p)
            }
            o => return Err(format!("unknown argument {o}")),
        }
    }
    if (a.render.is_some() || a.refused.is_some()) && !seed_given {
        return Err("--render needs --seed (a seed disjoint from every set it is compared with)".into());
    }
    if a.repeat == 0 || a.scenes == 0 {
        return Err("--scenes and --repeat take at least 1".into());
    }
    Ok(a)
}

/// One scene to draw: the walker's pose, its name, the company.
struct Job {
    name: String,
    pose: Pose2,
    company: Company,
}

fn jobs(lab: &Lab, set: &str, a: &Args) -> Result<(Vec<Job>, usize), String> {
    let apt = vigil_world::apartment::build();
    let mut places: Vec<RestPose> = walker_poses::rest_poses(&apt, &lab.stage.room);
    places.extend(walker_poses::probe_poses(&apt));
    let mut out = Vec::new();
    let mut refused = 0;
    match set {
        "rest" => {
            for p in &places {
                for c in Company::ALL {
                    for _ in 0..a.scenes {
                        out.push(Job { name: format!("{} / {}", p.name, c.name()), pose: p.pose, company: c });
                    }
                }
            }
            // The Bedside habit's slide: scene k of a company at the fraction (k + ½) / N of the way.
            for c in Company::ALL {
                for k in 0..a.scenes {
                    let f = (k as f32 + 0.5) / a.scenes as f32;
                    let Some(pose) = walker_poses::slide_pose(&places, f) else { break };
                    if !walker_poses::walker_clear(&lab.layout, pose) {
                        refused += 1;
                        continue;
                    }
                    out.push(Job { name: format!("the Bedside slide / {}", c.name()), pose, company: c });
                }
            }
        }
        "sweep" => {
            if !(a.sweep_deg > 0.0 && a.sweep_deg <= 90.0) {
                return Err("--sweep-deg takes (0, 90]".into());
            }
            // Distinct places only (the bedside's two headings are one place).
            let mut seen: Vec<[f32; 2]> = Vec::new();
            for p in &places {
                let xy = [p.pose.x, p.pose.y];
                if seen.iter().any(|q| (q[0] - xy[0]).hypot(q[1] - xy[1]) < 0.01) {
                    continue;
                }
                seen.push(xy);
                let place = p.name.split(" (").next().unwrap_or(&p.name).replace("left at the bedside", "at the bedside");
                let steps = (360.0 / a.sweep_deg).round() as i32;
                for k in 0..steps {
                    let deg = -180.0 + k as f32 * a.sweep_deg;
                    let pose = Pose2 { x: xy[0], y: xy[1], yaw: deg.to_radians() };
                    if !walker_poses::walker_clear(&lab.layout, pose) {
                        refused += 1;
                        continue;
                    }
                    for _ in 0..a.scenes {
                        out.push(Job { name: format!("{place} @ {deg:+.0}°"), pose, company: Company::InBed });
                    }
                }
            }
        }
        "random" => {
            let mut rng = ChaCha8Rng::seed_from_u64(a.seed.wrapping_mul(1_000_003).wrapping_sub(1));
            while out.len() < a.scenes {
                let xy = lab.stage.free_point(&mut rng, 0.35);
                let pose = Pose2 { x: xy[0], y: xy[1], yaw: rng.gen_range(-std::f32::consts::PI..std::f32::consts::PI) };
                if !walker_poses::walker_clear(&lab.layout, pose) {
                    refused += 1;
                    continue;
                }
                let c = Company::ALL[rng.gen_range(0..Company::ALL.len())];
                out.push(Job { name: format!("random / {}", c.name()), pose, company: c });
            }
        }
        o => return Err(format!("set {o}: rest, sweep or random")),
    }
    Ok((out, refused))
}

/// Scene j of a set seeded S: its own rng, ChaCha8Rng seeded S × 1,000,003 + j.
fn scene_rng(seed: u64, j: usize) -> ChaCha8Rng {
    ChaCha8Rng::seed_from_u64(seed.wrapping_mul(1_000_003).wrapping_add(j as u64))
}

/// How many people a company places (the resident, a holder, a carer).
fn people_of(c: Company) -> usize {
    match c {
        Company::Away => 0,
        Company::InBed | Company::OnEdge | Company::InChair | Company::Holding => 1,
        Company::CarerBeside => 2,
    }
}

/// `--refused SET`: the render's draws replayed (nothing rendered, no model
/// run), each refused scene listed, and the replay checked against the
/// rendered set scene by scene and against its provenance.json.
fn refused(lab: &mut Lab, set: &str, a: &Args) -> Result<(), String> {
    use rayon::prelude::*;
    lab.v2_classes = true;
    let (jobs, refused_poses) = jobs(lab, set, a)?;
    let dir = a.out.join(set);
    let meta = read_meta(&dir)?;
    let mut rows: BTreeMap<u64, Vec<&serde_json::Value>> = BTreeMap::new();
    for m in &meta {
        rows.entry(m["scene"].as_u64().ok_or("a meta row without its scene")?).or_default().push(m);
    }
    let draws: Vec<(usize, Result<vigil_perception_lab::sampler::Sample, walker_poses::Refusal>)> = (0..jobs.len())
        .into_par_iter()
        .map(|j| (j, walker_poses::scene_or_refusal(&lab.stage, &lab.layout, jobs[j].pose, jobs[j].company, a.drawn, &mut scene_rng(a.seed, j))))
        .collect();
    let f = |v: &serde_json::Value| v.as_f64().unwrap_or(f64::NAN);
    let mut list = Vec::new();
    for (j, d) in &draws {
        let job = &jobs[*j];
        let got = rows.get(&(*j as u64)).map_or(&[][..], |v| &v[..]);
        match d {
            Ok(s) => {
                if got.len() != a.repeat {
                    return Err(format!("scene {j} ({}): the replay keeps it, the render has {} rows, not {}", job.name, got.len(), a.repeat));
                }
                for m in got {
                    let same_walker = (f(&m["walker"][0]) - job.pose.x as f64).abs() < 1e-6
                        && (f(&m["walker"][1]) - job.pose.y as f64).abs() < 1e-6
                        && (f(&m["walker_yaw"]) - job.pose.yaw as f64).abs() < 1e-6
                        && m["walker_pose"].as_str() == Some(job.name.as_str());
                    let people = m["people"].as_array().map_or(&[][..], |v| &v[..]);
                    let same_people = people.len() == s.frame.people.len()
                        && people.iter().zip(&s.frame.people).all(|(r, p)| {
                            r["id"].as_str() == Some(p.id.as_str()) && (f(&r["position"][0]) - p.position[0] as f64).abs() < 1e-6 && (f(&r["position"][1]) - p.position[1] as f64).abs() < 1e-6
                        });
                    if !(same_walker && same_people) {
                        return Err(format!("scene {j} ({}): the replay differs from the render's row {}", job.name, m["i"]));
                    }
                }
            }
            Err(r) => {
                if !got.is_empty() {
                    return Err(format!("scene {j} ({}): the replay refuses it, the render has {} rows", job.name, got.len()));
                }
                let detail = match r {
                    walker_poses::Refusal::GripNotFree { grip, clearance_m } => serde_json::json!({ "grip": grip, "gripClearanceM": clearance_m }),
                    walker_poses::Refusal::ResidentNotClear { posture, placed, best_gap_m } => {
                        serde_json::json!({ "posture": format!("{posture:?}"), "drawsPlaced": placed, "draws": walker_poses::PERSON_TRIES, "bestGapToWalkerM": best_gap_m })
                    }
                    walker_poses::Refusal::CarerNotPlaced { best_spot_clearance_m } => serde_json::json!({ "bestCarerSpotClearanceM": best_spot_clearance_m, "draws": walker_poses::PERSON_TRIES }),
                    walker_poses::Refusal::LeafMeetsPeople => serde_json::json!({}),
                };
                list.push(serde_json::json!({
                    "scene": j,
                    "name": job.name,
                    "room": vigil_perception_lab::stage::CAMERA_ROOM,
                    "walker": { "x": job.pose.x, "y": job.pose.y, "yaw": job.pose.yaw },
                    "company": job.company.name(),
                    "people": people_of(job.company),
                    "walkerCentreClearanceM": walker_poses::clearance(&lab.stage, [job.pose.x, job.pose.y]),
                    "rule": r.rule(),
                    "detail": detail,
                }));
            }
        }
    }
    if let Some(j) = rows.keys().find(|&&j| j as usize >= jobs.len()) {
        return Err(format!("the render has rows of scene {j}, beyond the replay's {} scenes", jobs.len()));
    }
    let kept = draws.iter().filter(|d| d.1.is_ok()).count();
    if kept * a.repeat != meta.len() {
        return Err(format!("the replay keeps {kept} scenes ({} frames), the render has {} frames", kept * a.repeat, meta.len()));
    }
    let prov: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("provenance.json")).map_err(|e| format!("{}: {e}", dir.display()))?).map_err(|e| e.to_string())?;
    let counts = (prov["frames"].as_u64(), prov["scenesRefused"].as_u64(), prov["posesRefused"].as_u64(), prov["seed"].as_u64());
    if counts != (Some(meta.len() as u64), Some(list.len() as u64), Some(refused_poses as u64), Some(a.seed)) {
        return Err(format!("provenance.json's frames, scenes refused, poses refused and seed {counts:?}; the replay's {}, {}, {refused_poses}, {}", meta.len(), list.len(), a.seed));
    }
    let doc = serde_json::json!({
        "set": set,
        "dir": dir.display().to_string(),
        "seed": a.seed,
        "scenes": jobs.len(),
        "kept": kept,
        "refused": list.len(),
        "posesRefused": refused_poses,
        "frames": meta.len(),
        "imagesSha256": prov["imagesSha256"],
        "metaSha256": sha256_file(&dir.join("meta.jsonl"))?,
        "check": "every kept scene's rows equal the replay's draw (count, walker place, heading and pose name, people's ids and floor positions); no row for a refused scene; provenance.json's counts equal the replay's",
        "refusedScenes": list,
    });
    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())? + "\n";
    eprintln!("{set}: {} scenes replayed, {kept} kept, {} refused, {refused_poses} poses refused; the render agrees scene by scene", jobs.len(), doc["refused"]);
    match &a.out_json {
        Some(p) if p.exists() => Err(format!("{}: exists", p.display())),
        Some(p) => std::fs::write(p, &text).map_err(|e| e.to_string()),
        None => {
            print!("{text}");
            Ok(())
        }
    }
}

fn render(lab: &mut Lab, set: &str, a: &Args) -> Result<(), String> {
    use rayon::prelude::*;
    lab.v2_classes = true;
    let (jobs, refused_poses) = jobs(lab, set, a)?;
    std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
    let info = serde_json::json!({
        "segClasses": vigil_perception::spec::SEG_CLASSES_V2,
        "depth": "depth.u16: range along each pixel's ray, mm, 0 = no surface",
        "instance": "instance.u8: index of the person (meta.jsonl order) on person pixels, 255 elsewhere",
        "layout": "vigil-world apartment::build() (the World's apartment)",
        "tool": "vigil_walker_poses",
        "classes": "v2",
    });
    let ds = a.out.join("dataset.json");
    if !ds.exists() {
        std::fs::write(&ds, serde_json::to_string_pretty(&info).map_err(|e| e.to_string())? + "\n").map_err(|e| e.to_string())?;
    }
    // A set renders into a new directory only, never over one.
    if a.out.join(set).exists() {
        return Err(format!("{}: exists; a set renders into a new directory only", a.out.join(set).display()));
    }
    let mut w = SplitWriter::create(&a.out, set)?;
    let mut refused_scenes = 0usize;
    let start = std::time::Instant::now();
    const CHUNK: usize = 64;
    for c0 in (0..jobs.len()).step_by(CHUNK) {
        let items: Vec<_> = (c0..(c0 + CHUNK).min(jobs.len()))
            .into_par_iter()
            .map(|j| {
                let job = &jobs[j];
                let mut rng = scene_rng(a.seed, j);
                let Some(s) = walker_poses::scene(&lab.stage, &lab.layout, job.pose, job.company, a.drawn, &mut rng) else {
                    return Ok((j, None));
                };
                let caps = (0..a.repeat)
                    .map(|k| lab.capture(&s, a.seed, (j * a.repeat + k) as u32))
                    .collect::<Result<Vec<_>, String>>()?;
                Ok((j, Some((s, caps))))
            })
            .collect::<Result<Vec<_>, String>>()?;
        for (j, item) in items {
            let Some((s, caps)) = item else {
                refused_scenes += 1;
                continue;
            };
            for (k, (cap, labels)) in caps.into_iter().enumerate() {
                let tag = serde_json::json!({ "walker_pose": jobs[j].name, "scene": j, "noise_index": j * a.repeat + k });
                w.write_tagged(&cap.pixels, &labels, &s, "world", Some(&tag))?;
            }
        }
        eprint!("\r{set}: {}/{} scenes", (c0 + CHUNK).min(jobs.len()), jobs.len());
    }
    let n = w.finish()?;
    eprintln!(
        "\r{set}: {n} frames of {} scenes in {:.0} s; {refused_scenes} scenes refused (no place for their people clear of the walker), {refused_poses} poses refused (the walker's footprint meets an item or a wall)",
        jobs.len() - refused_scenes,
        start.elapsed().as_secs_f64()
    );
    // The set's record for its pin: how it was drawn, from what, and its files' sha256.
    let dir = a.out.join(set);
    let sha = |f: &str| sha256_file(&dir.join(f));
    let record = serde_json::json!({
        "set": set,
        "seed": a.seed,
        "scenes": a.scenes,
        "repeat": a.repeat,
        "sweepDeg": a.sweep_deg,
        "variation": if a.drawn { "drawn" } else { "nominal" },
        "frames": n,
        "scenesRefused": refused_scenes,
        "posesRefused": refused_poses,
        "renderedFrom": a.provenance.clone().map_or_else(|| "unrecorded (no --provenance)".to_string(), |p| format!("{p} (an export tree)")),
        "imagesSha256": sha("images.u8")?,
        "segSha256": sha("seg.u8")?,
        "metaSha256": sha("meta.jsonl")?,
    });
    std::fs::write(dir.join("provenance.json"), serde_json::to_string_pretty(&record).map_err(|e| e.to_string())? + "\n").map_err(|e| e.to_string())?;
    println!("| {set} | {n} | {} | {} |   rendered from {}", record["imagesSha256"].as_str().unwrap_or(""), record["metaSha256"].as_str().unwrap_or(""), record["renderedFrom"].as_str().unwrap_or(""));
    Ok(())
}

#[derive(Default, Clone)]
struct Tally {
    frames: usize,
    /// Frames where the render shows walker pixels.
    visible: usize,
    /// Frames with exactly one network walker region holding the true walker's pixels.
    one_region: usize,
    /// Frames with two or more such regions: one walker in pieces.
    pieces: usize,
    /// Network walker regions holding none of the true walker's pixels.
    false_regions: usize,
    /// Frames where the network marks the walker (a region on its pixels).
    marked: usize,
    /// Of those, where the perceiver's join (`walker::join`) made exactly one
    /// walker, and where it made two or more: one walker, one object, at the
    /// pipeline's level (`Perceiver::walker_joined`).
    joined_one: usize,
    joined_many: usize,
    reported: usize,
    reported_on_walker: usize,
    err: Vec<f32>,
}

impl Tally {
    fn json(&self) -> serde_json::Value {
        let mut e = self.err.clone();
        e.sort_by(f32::total_cmp);
        let q = |p: f64| (!e.is_empty()).then(|| e[((e.len() - 1) as f64 * p).round() as usize]);
        serde_json::json!({
            "frames": self.frames,
            "walkerVisible": self.visible,
            "oneRegionOnWalker": self.one_region,
            "walkerInPieces": self.pieces,
            "falseRegions": self.false_regions,
            "networkMarksWalker": self.marked,
            "joinedOne": self.joined_one,
            "joinedMany": self.joined_many,
            "reported": self.reported,
            "reportedOnWalker": self.reported_on_walker,
            "reportedErrP50M": q(0.5),
            "reportedErrP95M": q(0.95),
            "reportedErrMaxM": q(1.0),
        })
    }
}

/// The network cells (decode's grid, the image padded by PAD_TOP) that hold
/// pixels of class `class` in a per-pixel label image.
fn class_cells(seg: &[u8], class: u8) -> Vec<bool> {
    use vigil_perception::spec::{CAMERA_H, CAMERA_W, GRID_H, GRID_W, PAD_TOP, STRIDE};
    let mut cells = vec![false; GRID_W * GRID_H];
    for v in 0..CAMERA_H {
        for u in 0..CAMERA_W {
            if seg[v * CAMERA_W + u] == class {
                cells[((v + PAD_TOP) / STRIDE) * GRID_W + u / STRIDE] = true;
            }
        }
    }
    cells
}

/// What `--score` records of the configuration it runs (`Lab::perceiver`'s,
/// `PerceptionConfig::default()`): its name and Debug string
/// (`configs::record`; the M2 registration's Amendment 7).
fn config_record() -> serde_json::Value {
    use vigil_perception_lab::configs;
    let config = vigil_perception::PerceptionConfig::default();
    let (name, debug) = configs::record(configs::default_name().unwrap_or("PerceptionConfig::default()"), &config);
    serde_json::json!({ "name": name, "debug": debug })
}

fn score(lab: &Lab, set: &str, a: &Args) -> Result<(), String> {
    use vigil_perception::spec::{CAMERA_H, CAMERA_W};
    if a.models.is_empty() {
        return Err("--score needs --models".into());
    }
    let dir = a.out.join(set);
    let meta = read_meta(&dir)?;
    let px = CAMERA_W * CAMERA_H;
    let images = std::fs::read(dir.join("images.u8")).map_err(|e| e.to_string())?;
    let seg = std::fs::read(dir.join("seg.u8")).map_err(|e| e.to_string())?;
    if images.len() != meta.len() * px || seg.len() != images.len() {
        return Err(format!("{}: {} image and {} label bytes for {} frames", dir.display(), images.len(), seg.len(), meta.len()));
    }
    let walker_class = vigil_perception::spec::SEG_WALKER as u8;
    let mut report = serde_json::Map::new();
    for model in &a.models {
        let mut by_pose: BTreeMap<String, Tally> = BTreeMap::new();
        let mut by_place: BTreeMap<String, Tally> = BTreeMap::new();
        let mut i = 0;
        while i < meta.len() {
            let scene = meta[i]["scene"].as_u64();
            let mut p = lab.perceiver(model)?;
            let period = 1.0 / p.rate_hz;
            let mut k = 0;
            while i < meta.len() && meta[i]["scene"].as_u64() == scene {
                let m = &meta[i];
                let truth = [m["walker"][0].as_f64().unwrap_or(0.0) as f32, m["walker"][1].as_f64().unwrap_or(0.0) as f32];
                let name = m["walker_pose"].as_str().unwrap_or("?").to_string();
                let place = name.split(" / ").next().unwrap_or(&name).to_string();
                let pixels = &images[i * px..(i + 1) * px];
                let out = p.model().run(pixels)?;
                let dec = vigil_perception::decode::decode_with(&out, &p.config().decode);
                let on = |c: [f32; 2]| (c[0] - truth[0]).hypot(c[1] - truth[1]) <= HIT_M;
                let truth_cells = class_cells(&seg[i * px..(i + 1) * px], walker_class);
                let visible = truth_cells.iter().any(|&c| c);
                let on_walker = dec.walkers.iter().filter(|r| r.cells.iter().any(|&c| truth_cells[c])).count();
                let false_regions = dec.walkers.len() - on_walker;
                let pf = p.perceive_outputs(k as f32 * period, &out);
                let rep = pf.walker.as_ref().and_then(|w| w.position);
                let joined = p.walker_joined();
                for t in [by_pose.entry(name.clone()).or_default(), by_place.entry(place.clone()).or_default()] {
                    t.frames += 1;
                    t.visible += usize::from(visible);
                    t.one_region += usize::from(on_walker == 1);
                    t.pieces += usize::from(on_walker >= 2);
                    t.false_regions += false_regions;
                    if on_walker >= 1 {
                        t.marked += 1;
                        t.joined_one += usize::from(joined == 1);
                        t.joined_many += usize::from(joined >= 2);
                    }
                    if let Some(r) = rep {
                        t.reported += 1;
                        t.reported_on_walker += usize::from(on(r));
                        t.err.push((r[0] - truth[0]).hypot(r[1] - truth[1]));
                    }
                }
                i += 1;
                k += 1;
            }
        }
        let table = |m: &BTreeMap<String, Tally>| serde_json::Value::Object(m.iter().map(|(k, t)| (k.clone(), t.json())).collect());
        eprintln!("{}:", model.display());
        let pc = |n: usize, d: usize| 100.0 * n as f64 / d.max(1) as f64;
        for (k, t) in &by_place {
            eprintln!(
                "  {k:<40} {:>5} frames  net: marks {:>5.1} % one region {:>5.1} % in pieces {:>5.1} % false regions {:>4}  joined (of marked): one {:>5.1} % two+ {:>5.1} %  reported on the walker {:>5.1} %  err p50/p95 {:?}/{:?} m",
                t.frames,
                pc(t.marked, t.frames),
                pc(t.one_region, t.frames),
                pc(t.pieces, t.frames),
                t.false_regions,
                pc(t.joined_one, t.marked),
                pc(t.joined_many, t.marked),
                pc(t.reported_on_walker, t.frames),
                t.json()["reportedErrP50M"],
                t.json()["reportedErrP95M"]
            );
        }
        report.insert(
            model.display().to_string(),
            serde_json::json!({ "sha256": sha256_file(model)?, "byPlace": table(&by_place), "byPoseAndCompany": table(&by_pose) }),
        );
    }
    let doc = serde_json::json!({
        "set": set,
        "dir": dir.display().to_string(),
        "frames": meta.len(),
        "imagesSha256": sha256_bytes(&images),
        "hitM": HIT_M,
        "config": config_record(),
        "modelOrder": a.models.iter().map(|m| m.display().to_string()).collect::<Vec<_>>(),
        "models": report,
    });
    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())? + "\n";
    match &a.out_json {
        Some(p) => std::fs::write(p, &text).map_err(|e| e.to_string())?,
        None => print!("{text}"),
    }
    Ok(())
}

/// W.3.1's bars (the M2 registration), the second model of each score
/// against the first: (bar, pass). `rest`, `random` and `sweep` are
/// `--score` outputs of W-A, W-B and W-C with the same two models in order.
fn bars(rest: &serde_json::Value, random: &serde_json::Value, sweep: &serde_json::Value) -> Result<Vec<(String, bool)>, String> {
    use serde_json::Value;
    let models = |doc: &Value| -> Result<[Value; 2], String> {
        let order: Vec<&str> = doc["modelOrder"].as_array().ok_or("a score without modelOrder")?.iter().filter_map(Value::as_str).collect();
        let [m1, m2] = order[..] else { return Err(format!("{} models scored, not two", order.len())) };
        Ok([doc["models"][m1].clone(), doc["models"][m2].clone()])
    };
    let n = |t: &Value, k: &str| t[k].as_u64().unwrap_or(0) as f64;
    let rate = |t: &Value| n(t, "reportedOnWalker") / n(t, "frames").max(1.0);
    let mut out = Vec::new();
    let [r1, r2] = models(rest)?;
    let places = r2["byPlace"].as_object().ok_or("W-A: no byPlace")?;
    for (p, t) in places {
        out.push((format!("(W1) W-A {p}: found {:.3} ≥ 0.95", rate(t)), rate(t) >= 0.95));
        let marked = n(t, "networkMarksWalker");
        let (one, many) = (n(t, "joinedOne") / marked.max(1.0), n(t, "joinedMany") / marked.max(1.0));
        out.push((format!("(W2) W-A {p}: one joined walker {one:.3} ≥ 0.98 and two or more {many:.3} ≤ 0.01 of {marked} marked frames"), marked > 0.0 && one >= 0.98 && many <= 0.01));
        let p95 = t["reportedErrP95M"].as_f64();
        out.push((format!("(W3) W-A {p}: error p95 {} ≤ 0.25 m", p95.map_or("none".into(), |v| format!("{v:.3}"))), p95.is_some_and(|v| v <= 0.25)));
    }
    for (pc, t) in r2["byPoseAndCompany"].as_object().ok_or("W-A: no byPoseAndCompany")? {
        out.push((format!("(W1) W-A {pc}: found {:.3} ≥ 0.80", rate(t)), rate(t) >= 0.80));
    }
    for p in [walker_poses::REST_PARKED, "let go at the Armchair"] {
        let (a, b) = (rate(&r1["byPlace"][p]), rate(&r2["byPlace"][p]));
        out.push((format!("(W7) W-A {p}: found {b:.3} ≥ M1's {a:.3} − 0.02"), r2["byPlace"].get(p).is_some() && b >= a - 0.02));
    }
    // W4: every place's 30° heading bins on W-C (names "PLACE @ ±D°").
    let [_, s2] = models(sweep)?;
    let mut bins: BTreeMap<(String, i32), (f64, f64)> = BTreeMap::new();
    for (name, t) in s2["byPlace"].as_object().ok_or("W-C: no byPlace")? {
        let (place, deg) = name.rsplit_once(" @ ").ok_or(format!("W-C: {name} has no heading"))?;
        let deg: f64 = deg.trim_end_matches('°').parse().map_err(|e| format!("W-C: {name}: {e}"))?;
        let bin = (((deg + 180.0).rem_euclid(360.0)) / 30.0).floor() as i32 * 30 - 180;
        let e = bins.entry((place.to_string(), bin)).or_default();
        e.0 += n(t, "reportedOnWalker");
        e.1 += n(t, "frames");
    }
    for ((place, bin), (hit, frames)) in &bins {
        let r = hit / frames.max(1.0);
        out.push((format!("(W4) W-C {place} heading [{bin:+}°, {:+}°): found {r:.3} ≥ 0.85", bin + 30), r >= 0.85));
    }
    // W5: anywhere, pooled over W-B.
    let [_, b2] = models(random)?;
    let (hit, frames) = b2["byPlace"].as_object().ok_or("W-B: no byPlace")?.values().fold((0.0, 0.0), |s, t| (s.0 + n(t, "reportedOnWalker"), s.1 + n(t, "frames")));
    out.push((format!("(W5) W-B: found {:.3} ≥ 0.90", hit / frames.max(1.0)), frames > 0.0 && hit / frames >= 0.90));
    // W6: false walker regions per 1,000 frames over the three sets.
    let per_1000 = |k: usize| -> Result<f64, String> {
        let (mut fr, mut frames) = (0.0, 0.0);
        for doc in [rest, random, sweep] {
            let m = &models(doc)?[k];
            for t in m["byPlace"].as_object().ok_or("no byPlace")?.values() {
                fr += n(t, "falseRegions");
                frames += n(t, "frames");
            }
        }
        Ok(1000.0 * fr / frames.max(1.0))
    };
    let (f1, f2) = (per_1000(0)?, per_1000(1)?);
    out.push((format!("(W6) false walker regions {f2:.2} per 1,000 frames ≤ M1's {f1:.2} + 1.0"), f2 <= f1 + 1.0));
    Ok(out)
}

fn bars_run(a: &Args) -> Result<(), String> {
    let [rest, random, sweep] = &a.bars[..] else { return Err("--bars REST.json,RANDOM.json,SWEEP.json".into()) };
    let read = |p: &PathBuf| -> Result<serde_json::Value, String> { serde_json::from_str(&std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?).map_err(|e| format!("{}: {e}", p.display())) };
    let out = bars(&read(rest)?, &read(random)?, &read(sweep)?)?;
    let pass = out.iter().all(|b| b.1);
    for (t, ok) in &out {
        println!("{}: {t}", if *ok { "pass" } else { "FAIL" });
    }
    println!("W.3.1: {}", if pass { "every bar passes" } else { "a bar fails" });
    if let Some(p) = &a.out_json {
        let doc = serde_json::json!({ "inputs": a.bars.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(), "bars": out.iter().map(|(t, ok)| serde_json::json!({ "bar": t, "pass": ok })).collect::<Vec<_>>(), "passes": pass });
        std::fs::write(p, serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())? + "\n").map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// A rendered set's meta.jsonl, one JSON row per frame (`--score` and `--refused` read it alike).
fn read_meta(dir: &Path) -> Result<Vec<serde_json::Value>, String> {
    std::fs::read_to_string(dir.join("meta.jsonl"))
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .lines()
        .map(|l| serde_json::from_str(l).map_err(|e| e.to_string()))
        .collect()
}

fn sha256_bytes(b: &[u8]) -> String {
    use sha2::Digest;
    format!("{:x}", sha2::Sha256::digest(b))
}

fn sha256_file(p: &Path) -> Result<String, String> {
    Ok(sha256_bytes(&std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?))
}

fn main() -> Result<(), String> {
    let a = parse()?;
    if !a.bars.is_empty() {
        return bars_run(&a);
    }
    let mut lab = Lab::world()?;
    if a.list {
        let apt = vigil_world::apartment::build();
        for p in walker_poses::rest_poses(&apt, &lab.stage.room).iter().chain(&walker_poses::probe_poses(&apt)) {
            println!("{:<32} ({:.3}, {:.3}) heading {:+.4} rad ({:+.1}°)", p.name, p.pose.x, p.pose.y, p.pose.yaw, p.pose.yaw.to_degrees());
        }
        return Ok(());
    }
    if let Some(set) = a.render.clone() {
        return render(&mut lab, &set, &a);
    }
    if let Some(set) = a.refused.clone() {
        return refused(&mut lab, &set, &a);
    }
    if let Some(set) = a.score.clone() {
        return score(&lab, &set, &a);
    }
    Err("nothing to do: --render SET, --refused SET, --score SET, --bars or --list".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tally(frames: u64, on: u64, marked: u64, one: u64, many: u64, p95: Option<f64>, false_regions: u64) -> serde_json::Value {
        json!({ "frames": frames, "reportedOnWalker": on, "networkMarksWalker": marked, "joinedOne": one, "joinedMany": many, "reportedErrP95M": p95, "falseRegions": false_regions })
    }

    fn doc(by_place: serde_json::Value, by_pc: serde_json::Value, m1: serde_json::Value) -> serde_json::Value {
        json!({ "modelOrder": ["m1.onnx", "m2.onnx"], "models": { "m1.onnx": m1, "m2.onnx": { "byPlace": by_place, "byPoseAndCompany": by_pc } } })
    }

    /// The bars on documents built to pass, then one fail each: W1 found,
    /// W2 joined, W3 error, W4 a heading bin, W5 anywhere, W6 false regions,
    /// W7 against M1; and a score without the model order is refused.
    #[test]
    fn the_bars_pass_and_fail_on_their_lines() {
        let good = tally(100, 99, 99, 99, 0, Some(0.1), 0);
        let m1 = json!({ "byPlace": { "parked": tally(100, 96, 100, 0, 100, Some(0.03), 0), "let go at the Armchair": tally(100, 92, 100, 18, 77, Some(0.05), 0) } });
        let rest = doc(json!({ "parked": good, "let go at the Armchair": good }), json!({ "parked / nobody in the room": good }), m1.clone());
        let sweep_m1 = json!({ "byPlace": { "parked @ +0°": tally(2, 2, 2, 2, 0, None, 0) } });
        let sweep = doc(json!({ "parked @ +0°": tally(2, 2, 2, 2, 0, None, 0), "parked @ +5°": tally(2, 2, 2, 2, 0, None, 0), "parked @ -180°": tally(2, 2, 2, 2, 0, None, 0) }), json!({}), sweep_m1);
        let random = doc(json!({ "random": tally(100, 95, 95, 95, 0, Some(0.1), 0) }), json!({}), json!({ "byPlace": { "random": tally(100, 50, 50, 50, 0, None, 0) } }));
        let all = bars(&rest, &random, &sweep).unwrap();
        assert!(all.iter().all(|b| b.1), "{all:#?}");
        // Two bins of W-C: [0°, 30°) holds +0 and +5, [-180°, -150°) holds -180.
        assert_eq!(all.iter().filter(|b| b.0.starts_with("(W4)")).count(), 2, "{all:#?}");
        let fails_with = |rest: &serde_json::Value, random: &serde_json::Value, sweep: &serde_json::Value, tag: &str| {
            let b = bars(rest, random, sweep).unwrap();
            assert!(b.iter().any(|x| !x.1 && x.0.starts_with(tag)), "{tag}: {b:#?}");
        };
        let rest_w1 = doc(json!({ "parked": tally(100, 90, 99, 99, 0, Some(0.1), 0), "let go at the Armchair": good }), json!({}), m1.clone());
        fails_with(&rest_w1, &random, &sweep, "(W1)");
        let rest_w2 = doc(json!({ "parked": tally(100, 99, 99, 95, 4, Some(0.1), 0), "let go at the Armchair": good }), json!({}), m1.clone());
        fails_with(&rest_w2, &random, &sweep, "(W2)");
        let rest_w3 = doc(json!({ "parked": tally(100, 99, 99, 99, 0, Some(0.3), 0), "let go at the Armchair": good }), json!({}), m1.clone());
        fails_with(&rest_w3, &random, &sweep, "(W3)");
        let sweep_w4 = doc(json!({ "parked @ +0°": tally(2, 0, 2, 2, 0, None, 0) }), json!({}), json!({ "byPlace": {} }));
        fails_with(&rest, &random, &sweep_w4, "(W4)");
        let random_w5 = doc(json!({ "random": tally(100, 80, 95, 95, 0, Some(0.1), 0) }), json!({}), json!({ "byPlace": {} }));
        fails_with(&rest, &random_w5, &sweep, "(W5)");
        let random_w6 = doc(json!({ "random": tally(100, 95, 95, 95, 0, Some(0.1), 5) }), json!({}), json!({ "byPlace": {} }));
        fails_with(&rest, &random_w6, &sweep, "(W6)");
        let m1_better = json!({ "byPlace": { "parked": tally(100, 100, 100, 100, 0, Some(0.03), 0), "let go at the Armchair": tally(100, 100, 100, 100, 0, Some(0.05), 0) } });
        let rest_w7 = doc(json!({ "parked": tally(100, 97, 99, 99, 0, Some(0.1), 0), "let go at the Armchair": good }), json!({}), m1_better);
        fails_with(&rest_w7, &random, &sweep, "(W7)");
        assert!(bars(&json!({ "models": {} }), &random, &sweep).is_err());
    }

    /// `--refused`'s people count is what each company's scene places, and a
    /// scene's rng is the render's (S × 1,000,003 + j).
    #[test]
    fn the_refused_replay_counts_each_companys_people_and_seeds_as_the_render() {
        let lab = Lab::world().unwrap();
        let apt = vigil_world::apartment::build();
        let p = walker_poses::rest_poses(&apt, &lab.stage.room).into_iter().find(|p| p.name == walker_poses::REST_PARKED).unwrap().pose;
        for (k, c) in Company::ALL.into_iter().enumerate() {
            let s = (0..32).find_map(|j| walker_poses::scene(&lab.stage, &lab.layout, p, c, false, &mut scene_rng(24_200 + k as u64, j))).expect("a scene");
            assert_eq!(s.frame.people.len(), people_of(c), "{}", c.name());
        }
        use rand::Rng;
        assert_eq!(scene_rng(24_200, 3).gen::<u64>(), ChaCha8Rng::seed_from_u64(24_200u64 * 1_000_003 + 3).gen::<u64>());
    }

    /// `--score`'s output records the configuration it ran, the default, by
    /// name and Debug string (the M2 registration's Amendment 7): `score` on a
    /// set of no frames, which renders nothing and runs no model.
    #[test]
    fn a_score_records_the_configuration_it_ran() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("vigil-walker-poses-config-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(dir.join("rest")).unwrap();
        for f in ["meta.jsonl", "images.u8", "seg.u8"] {
            std::fs::write(dir.join("rest").join(f), b"").unwrap();
        }
        std::fs::write(dir.join("m.onnx"), b"no frames, so never loaded").unwrap();
        let a = Args {
            render: None,
            refused: None,
            score: Some("rest".into()),
            out: dir.clone(),
            scenes: 20,
            repeat: 5,
            seed: 0,
            sweep_deg: 5.0,
            drawn: false,
            models: vec![dir.join("m.onnx")],
            out_json: Some(dir.join("score.json")),
            list: false,
            bars: Vec::new(),
            provenance: None,
        };
        score(&Lab::world().unwrap(), "rest", &a).unwrap();
        let doc: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("score.json")).unwrap()).unwrap();
        let name = vigil_perception_lab::configs::default_name().expect("the default has a name");
        assert_eq!(doc["config"], json!({ "name": name, "debug": format!("{:?}", vigil_perception::PerceptionConfig::default()) }));
        assert_eq!((doc["frames"].as_u64(), doc["modelOrder"].as_array().map(Vec::len)), (Some(0), Some(1)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
