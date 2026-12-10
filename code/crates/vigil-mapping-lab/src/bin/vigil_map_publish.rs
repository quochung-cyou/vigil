//! Publish the robot's maps for the website, or check what is published.
//!
//! Usage:
//!   vigil_map_publish --from DIR --to web/public/mapping/run-2 --repo REPO [--replay SITE]... SITE...
//!   vigil_map_publish --to web/public/mapping/run-2 --check
//!
//! DIR holds one directory per site as vigil_map_run writes them. Every SITE
//! gets its site map (`<to>/<site>/mapping_<site>_sitemap.json`: what the
//! apartment view draws). A site also named with --replay gets its whole
//! onboarding replay too (manifest, payload and the mesh the site map names),
//! for the onboarding view; the others stay light. Everything is checked in
//! DIR against the hashes the run wrote, copied, and checked again where it
//! landed. `<to>/index.json` lists each site's map (and replay) with sha256
//! and the run's provenance. Nothing published is overwritten unless the
//! bytes are identical (re-publishing the same run is a no-op). --check
//! verifies every file the index names. `<to>/manifest.json` is the gate's
//! provenance record (generator, commit, inputs, outputs with sha256); it is
//! written only if every map comes from one clean commit whose map inputs
//! (`INPUTS`) have not changed since.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use vigil_contract::{MapReplayManifest, ReplayProvenance, SiteMap};
use vigil_mapping_lab::replay::{check, sha256_hex};

const INDEX_FORMAT: &str = "vigil-mapping-index/2";

/// What produces the published maps, relative to the repository root (the
/// gate's provenance inputs): the product's mapping crate, the lab that
/// drives it, the sites' layouts and the sensor and robot models. A file
/// under a directory counts if it is a Rust source.
const INPUTS: &[&str] = &[
    "code/crates/vigil-mapping/src",
    "code/crates/vigil-mapping-lab/src",
    "code/crates/vigil-world/src/apartment.rs",
    "code/crates/vigil-world/src/lidar_scene.rs",
    "code/crates/vigil-wing/src/layout.rs",
    "code/crates/vigil-wing/src/placement.rs",
    "code/crates/vigil-sim/src/lidar.rs",
    "code/crates/vigil-sim/src/wheels.rs",
    "code/crates/vigil-optics/src/depth.rs",
    "code/crates/vigil-optics/src/furniture.rs",
    "code/crates/vigil-optics/src/scene.rs",
    "code/crates/vigil-optics/src/rig.rs",
    "code/crates/vigil-robot/src/depth.rs",
    "code/crates/vigil-robot/src/lidar.rs",
    "code/crates/vigil-hw/src/design.rs",
];

/// The gate's provenance record for the published directory
/// (tools/provenance/data_checks.py): generator, commit, inputs and outputs
/// with their sha256.
#[derive(Serialize)]
struct GateManifest {
    generator: String,
    commit: String,
    inputs: std::collections::BTreeMap<String, String>,
    outputs: std::collections::BTreeMap<String, String>,
}

fn git(repo: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    std::process::Command::new("git").arg("-C").arg(repo).args(args).output().map_err(|e| format!("git {args:?}: {e}"))
}

/// Rust sources under `rel` (a file or a directory), repository-relative.
fn input_files(repo: &Path, rel: &str) -> Result<Vec<String>, String> {
    let p = repo.join(rel);
    if p.is_file() {
        return Ok(vec![rel.to_string()]);
    }
    if !p.is_dir() {
        return Err(format!("input {rel} does not exist in {}", repo.display()));
    }
    let mut out = Vec::new();
    let mut stack = vec![p];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))? {
            let path = e.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|x| x == "rs") {
                out.push(path.strip_prefix(repo).map_err(|e| e.to_string())?.to_string_lossy().into_owned());
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Write `<to>/manifest.json` for what the index lists. Every published
/// replay must come from one commit with no uncommitted code ("+diff"), and
/// the inputs must not have changed since that commit: otherwise the maps
/// are not reproducible from the repository and no record is written.
fn write_gate_manifest(to: &Path, repo: &Path, index: &Index, command: &str) -> Result<(), String> {
    let commits: std::collections::BTreeSet<&str> = index.sites.iter().map(|e| e.provenance.commit.as_str()).collect();
    let [commit] = commits.iter().copied().collect::<Vec<_>>()[..] else {
        return Err(format!("the published maps come from several commits {commits:?}; publish one run"));
    };
    if commit.contains('+') || commit.starts_with("unknown") {
        return Err(format!("the maps were built from {commit}, not a commit: re-run them from a clean checkout"));
    }
    let full = git(repo, &["rev-parse", "--verify", &format!("{commit}^{{commit}}")])?;
    if !full.status.success() {
        return Err(format!("commit {commit} is not in {}", repo.display()));
    }
    let full = String::from_utf8_lossy(&full.stdout).trim().to_string();
    let mut inputs = std::collections::BTreeMap::new();
    for rel in INPUTS {
        for f in input_files(repo, rel)? {
            inputs.insert(f.clone(), sha256_hex(&read(&repo.join(&f))?));
        }
    }
    let mut diff_args = vec!["diff", "--quiet", full.as_str(), "--"];
    diff_args.extend(INPUTS.iter().copied());
    if !git(repo, &diff_args)?.status.success() {
        return Err(format!("the map inputs changed since {commit}: the maps are stale; re-run them"));
    }
    let mut outputs = std::collections::BTreeMap::new();
    let mut files = vec!["index.json".to_string()];
    for e in &index.sites {
        files.push(e.site_map.clone());
        if let Some(r) = &e.replay {
            let dir = to.join(&e.site);
            let (m, _) = manifest(&dir, &format!("mapping_{}", e.site))?;
            files.push(r.manifest.clone());
            files.push(format!("{}/{}", e.site, m.payload));
            if let Some(mesh) = mesh_of(&dir, &site_map(&dir, &m.sitemap_file)?)? {
                files.push(format!("{}/{mesh}", e.site));
            }
        }
    }
    for f in files {
        outputs.insert(f.clone(), sha256_hex(&read(&to.join(&f))?));
    }
    let record = GateManifest { generator: command.to_string(), commit: full, inputs, outputs };
    let json = serde_json::to_string_pretty(&record).expect("manifest json") + "\n";
    std::fs::write(to.join("manifest.json"), json).map_err(|e| format!("writing the manifest: {e}"))
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Replay {
    /// Manifest path relative to the index.
    manifest: String,
    manifest_sha256: String,
    duration_s: f32,
    /// Bytes published for the replay (manifest, payload, mesh).
    bytes: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Entry {
    site: String,
    /// Site map path relative to the index.
    site_map: String,
    site_map_sha256: String,
    site_map_bytes: u64,
    /// Placed on the floor plan (the apartment view draws only registered maps).
    registered: bool,
    replay: Option<Replay>,
    provenance: ReplayProvenance,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Index {
    format: String,
    sites: Vec<Entry>,
}

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

fn read_index(to: &Path) -> Result<Index, String> {
    let p = to.join("index.json");
    match std::fs::read(&p) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Index { format: INDEX_FORMAT.into(), sites: Vec::new() }),
        Err(e) => Err(format!("{}: {e}", p.display())),
    }
}

fn read(p: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))
}

fn manifest(dir: &Path, name: &str) -> Result<(MapReplayManifest, Vec<u8>), String> {
    let p = dir.join(format!("{name}.json"));
    let bytes = read(&p)?;
    let m = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok((m, bytes))
}

fn site_map(dir: &Path, file: &str) -> Result<SiteMap, String> {
    let p = dir.join(file);
    serde_json::from_slice(&read(&p)?).map_err(|e| format!("{}: {e}", p.display()))
}

/// The mesh the site map names, if any, with its sha256 checked.
fn mesh_of(dir: &Path, map: &SiteMap) -> Result<Option<String>, String> {
    let Some(mesh) = &map.mesh else { return Ok(None) };
    let q = dir.join(&mesh.file);
    if sha256_hex(&read(&q)?) != mesh.sha256 {
        return Err(format!("{}: sha256 differs from the site map", q.display()));
    }
    Ok(Some(mesh.file.clone()))
}

/// Copy `file` from `src` to `dst`; an existing file must be identical.
/// Returns its size.
fn copy_once(src: &Path, dst: &Path, file: &str) -> Result<u64, String> {
    let bytes = read(&src.join(file))?;
    let target = dst.join(file);
    match std::fs::read(&target) {
        Ok(old) if old == bytes => {}
        Ok(_) => return Err(format!("{} is already published with different content; not overwriting", target.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::write(&target, &bytes).map_err(|e| format!("{}: {e}", target.display()))?,
        Err(e) => return Err(format!("{}: {e}", target.display())),
    }
    Ok(bytes.len() as u64)
}

fn publish(from: &Path, to: &Path, site: &str, with_replay: bool, index: &mut Index) -> Result<(), String> {
    let name = format!("mapping_{site}");
    let src: PathBuf = from.join(site);
    // The run's own check first: payload, site map and their hashes.
    let problems = check(&src, &name);
    if !problems.is_empty() {
        return Err(format!("{site}: the replay in {} fails its check: {problems:?}", src.display()));
    }
    let (m, manifest_bytes) = manifest(&src, &name)?;
    let map = site_map(&src, &m.sitemap_file)?;
    let dst = to.join(site);
    std::fs::create_dir_all(&dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    let site_map_bytes = copy_once(&src, &dst, &m.sitemap_file)?;
    let replay = if with_replay {
        let mut bytes = 0;
        for f in [format!("{name}.json"), m.payload.clone()].into_iter().chain(mesh_of(&src, &map)?) {
            bytes += copy_once(&src, &dst, &f)?;
        }
        let problems = check(&dst, &name);
        if !problems.is_empty() {
            return Err(format!("{site}: published replay fails its check: {problems:?}"));
        }
        mesh_of(&dst, &map).map_err(|e| format!("{site}: published mesh: {e}"))?;
        Some(Replay { manifest: format!("{site}/{name}.json"), manifest_sha256: sha256_hex(&manifest_bytes), duration_s: m.duration_s, bytes })
    } else {
        None
    };
    let entry = Entry {
        site: site.into(),
        site_map: format!("{site}/{}", m.sitemap_file),
        site_map_sha256: m.sitemap_sha256.clone(),
        site_map_bytes,
        registered: map.registration.is_some(),
        replay,
        provenance: m.provenance.clone(),
    };
    match index.sites.iter_mut().find(|e| e.site == site) {
        Some(e) if *e == entry => {}
        Some(e) => return Err(format!("{site}: the index lists another publication ({}); not overwriting", e.site_map_sha256)),
        None => index.sites.push(entry.clone()),
    }
    let total = entry.site_map_bytes + entry.replay.as_ref().map_or(0, |r| r.bytes);
    println!("published {site}: {} bytes ({})", total, if entry.replay.is_some() { "map + replay" } else { "map" });
    Ok(())
}

fn check_all(to: &Path) -> Vec<String> {
    let index = match read_index(to) {
        Ok(i) => i,
        Err(e) => return vec![e],
    };
    let mut problems = Vec::new();
    if index.format != INDEX_FORMAT {
        problems.push(format!("index format {}", index.format));
    }
    if index.sites.is_empty() {
        problems.push("the index lists no sites".into());
    }
    for e in &index.sites {
        let p = to.join(&e.site_map);
        match read(&p) {
            Ok(b) if sha256_hex(&b) == e.site_map_sha256 => {}
            Ok(_) => problems.push(format!("{}: site map sha256 differs from the index", e.site)),
            Err(err) => problems.push(err),
        }
        let Some(r) = &e.replay else { continue };
        let path = to.join(&r.manifest);
        match read(&path) {
            Ok(b) if sha256_hex(&b) == r.manifest_sha256 => {}
            Ok(_) => problems.push(format!("{}: manifest sha256 differs from the index", e.site)),
            Err(err) => problems.push(err),
        }
        let dir = path.parent().unwrap_or(to);
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        problems.extend(check(dir, name).into_iter().map(|p| format!("{}: {p}", e.site)));
        if let Some(Err(err)) = manifest(dir, name).ok().map(|(m, _)| site_map(dir, &m.sitemap_file).and_then(|map| mesh_of(dir, &map))) {
            problems.push(format!("{}: {err}", e.site));
        }
    }
    problems
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let Some(to) = arg(&args, "--to") else {
        eprintln!("usage: vigil_map_publish --from DIR --to OUT --repo REPO [--replay SITE]... SITE... | --to OUT --check");
        return ExitCode::from(2);
    };
    let to = Path::new(to);
    if args.iter().any(|a| a == "--check") {
        let problems = check_all(to);
        if problems.is_empty() {
            println!("check: every file in {} matches its hash", to.join("index.json").display());
            return ExitCode::SUCCESS;
        }
        for p in &problems {
            eprintln!("check: {p}");
        }
        return ExitCode::FAILURE;
    }
    let (Some(from), Some(repo)) = (arg(&args, "--from"), arg(&args, "--repo")) else {
        eprintln!("--from DIR and --repo REPO_ROOT are needed to publish");
        return ExitCode::from(2);
    };
    let with_replay: Vec<&str> = args.windows(2).filter(|w| w[0] == "--replay").map(|w| w[1].as_str()).collect();
    let sites: Vec<&str> = args
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(i, a)| !a.starts_with("--") && !matches!(args[i - 1].as_str(), "--from" | "--to" | "--replay" | "--repo"))
        .map(|(_, a)| a.as_str())
        .chain(with_replay.iter().copied())
        .fold(Vec::new(), |mut v, s| {
            if !v.contains(&s) {
                v.push(s);
            }
            v
        });
    if sites.is_empty() {
        eprintln!("name at least one site");
        return ExitCode::from(2);
    }
    let mut index = match read_index(to) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    for s in sites {
        if let Err(e) = publish(Path::new(from), to, s, with_replay.contains(&s), &mut index) {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    }
    index.sites.sort_by(|a, b| a.site.cmp(&b.site));
    let json = serde_json::to_string_pretty(&index).expect("index json") + "\n";
    if let Err(e) = std::fs::write(to.join("index.json"), &json) {
        eprintln!("writing the index: {e}");
        return ExitCode::FAILURE;
    }
    let problems = check_all(to);
    if !problems.is_empty() {
        eprintln!("after publishing: {problems:?}");
        return ExitCode::FAILURE;
    }
    let total: u64 = index.sites.iter().map(|e| e.site_map_bytes + e.replay.as_ref().map_or(0, |r| r.bytes)).sum::<u64>() + json.len() as u64;
    println!("index: {} sites, {} bytes in all, every hash checks", index.sites.len(), total);
    // The gate's provenance record for everything published here.
    if let Err(e) = write_gate_manifest(to, Path::new(repo), &index, &args.join(" ")) {
        eprintln!("manifest.json not written: {e}");
        return ExitCode::FAILURE;
    }
    println!("manifest: {}", to.join("manifest.json").display());
    ExitCode::SUCCESS
}
