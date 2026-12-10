//! Write the robot's hardware files from the single design source.
//!
//! Usage:
//!   vigil_robot_files --out ../hardware/robot [--index ../hardware/DATASHEETS.md]
//!       write URDF, MJCF, BOM, wiring, design summary, the drives' speed-loop table
//!       (drive_loop.json) and the dock's blocks for the scene asset (dock.json)
//!       (and the datasheet index)
//!   vigil_robot_files --web-out ../web/public/hardware --mujoco F --safety F --repo ..
//!       write the website export (robot.json, assembly.json + one
//!       manifest.json); F are the MuJoCo report (hardware/tools/mjcf_check.py
//!       --json) and the safety scenario report (vigil-world vigil_safety_check);
//!       the room node's radar beam is read from web/public/radar/ceiling_radar.json
//!   vigil_robot_files --check [--out DIR] [--index FILE] [--datasheets DIR] [--web-out DIR --mujoco F --safety F --repo DIR] [--manifest FILE --repo DIR] [--strays --repo DIR]
//!       verify design checks, stability margins, BOM and wiring backing;
//!       with --out / --index / --web-out, that the committed files equal a fresh write;
//!       with --manifest, that the web export was written with no untracked
//!       files, its inputs are unchanged and every inventory evidence path it
//!       recorded still exists (evidence digests are recorded for audit only);
//!       with --strays, that no tracked file in web/public/hardware/ or
//!       hardware/robot/*.mjcf.xml is one no generator writes (this binary's
//!       outputs and the CAD manifest's), and that every file those write is
//!       tracked (export::stray_findings, its own cases run first);
//!       with --datasheets, that every indexed PDF still has its sha256

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use vigil_contract::{MujocoReport, SafetyCheckReport};
use vigil_hw::export::{self, sha256_hex};
use vigil_hw::{assembly, datasheets, docs, mjcf, urdf, RobotDesign};

fn arg(args: &[String], name: &str) -> Option<PathBuf> {
    args.iter().position(|x| x == name).and_then(|i| args.get(i + 1)).map(PathBuf::from)
}

fn hardware_files(d: &RobotDesign) -> Vec<(&'static str, String)> {
    let mut v = vec![
        ("vigil_robot.urdf", urdf::write(d)),
        ("vigil_robot.mjcf.xml", mjcf::write(d)),
        ("BOM.md", docs::bom()),
        ("WIRING.md", docs::wiring()),
        ("DESIGN.md", docs::design_summary(d)),
        ("HARNESS.md", assembly::harness_md(d)),
        // The drives' speed loop: step and ramp responses hardware/tools/mjcf_check.py reproduces.
        ("drive_loop.json", vigil_hw::drive::table_json(d)),
    ];
    // The robot backing onto its dock (vigil-hw `charge`), for mjcf_check.py's dock check.
    v.push(("dock.mjcf.xml", mjcf::write_dock(d)));
    // The dock's blocks, which the scene asset is built from (tools/scene/sources.json `robot_dock`).
    v.push(("dock.json", vigil_hw::charge::dock_json()));
    v
}

fn design_ok(d: &RobotDesign) -> Vec<String> {
    let mut failures = Vec::new();
    if let Err(e) = docs::bom_is_backed() {
        failures.push(e);
    }
    if let Err(e) = docs::wiring_is_consistent() {
        failures.push(e);
    }
    if let Err(e) = docs::evaluated_is_backed() {
        failures.push(e);
    }
    // The room node and the ceiling radar unit (vigil-hw room).
    if let Err(e) = vigil_hw::room::room_wiring_is_consistent() {
        failures.push(e);
    }
    for f in vigil_hw::room::findings(&vigil_hw::room::INSTALL) {
        failures.push(format!("room node: {}", f.text));
    }
    for (id, text) in vigil_hw::radio::findings() {
        failures.push(format!("E-Call radio clock ({id}): {text}"));
    }
    for (id, text) in vigil_hw::charge::findings(d) {
        failures.push(format!("charging contacts ({id}): {text}"));
    }
    for c in export::export_checks(d, &assembly::robot_camera_route(d)) {
        if !c.pass {
            failures.push(format!("design check failed: {} ({} {}; rule {})", c.name, c.value.value, c.value.unit, c.rule));
        }
    }
    failures
}

fn write(path: &Path, body: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    std::fs::write(path, body).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    println!("wrote {}", path.display());
    Ok(())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let s = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&s).map_err(|e| format!("{}: {e}", path.display()))
}

fn git(repo: &Path, args: &[&str]) -> String {
    std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// The website export in memory: robot.json (design, checks, power, BOM,
/// wiring) and assembly.json (every part, cable and field in 3D), and the one
/// manifest that records both outputs and every input.
/// The web files (name, body) and the manifest text.
type WebFiles = (Vec<(&'static str, String)>, String);

fn web_files(d: &RobotDesign, mujoco: &Path, safety: &Path, repo: &Path, argv: &[String]) -> Result<WebFiles, String> {
    let mj: MujocoReport = read_json(mujoco)?;
    let sc: SafetyCheckReport = read_json(safety)?;
    let mjcf_sha = sha256_hex(mjcf::write(d).as_bytes());
    if mj.model_sha256 != mjcf_sha {
        return Err(format!("{} was run on another MJCF (sha {}), not the current design (sha {mjcf_sha}); rerun hardware/tools/mjcf_check.py", mujoco.display(), mj.model_sha256));
    }
    // The assembly first: its routed harness gives the camera link's lengths to the robot export's checks.
    let asm = assembly::export(d, &assembly::room_inputs(repo)?);
    let route = assembly::camera_route(&asm.devices[0].cables);
    let robot = serde_json::to_string_pretty(&export::export(d, &route, mj, sc, repo)).map_err(|e| e.to_string())?;
    // Compact: it ships to the site inside the hardware area budget (docs/DEPLOY_BUDGET.md).
    let parts = serde_json::to_string(&asm).map_err(|e| e.to_string())?;
    let [robot_json, assembly_json, _] = export::WEB_EXPORT_FILES;
    let files = vec![(robot_json, robot), (assembly_json, parts)];
    let inputs: serde_json::Map<String, serde_json::Value> = export::input_digests(repo).into_iter().map(|(p, h)| (p, serde_json::Value::String(h))).collect();
    let outputs: serde_json::Map<String, serde_json::Value> =
        files.iter().map(|(name, body)| ((*name).to_string(), serde_json::Value::String(sha256_hex(body.as_bytes())))).collect();
    let dirty = git(
        repo,
        &["status", "--porcelain", "--", "code/crates/vigil-hw", "code/crates/vigil-safety", "code/crates/vigil-world/src/robot_body.rs", "code/crates/vigil-contract/src/assembly.rs", assembly::RADAR_CONFIG, "hardware"],
    );
    // Untracked files would make the inventory cite evidence the commit does not have.
    let untracked = git(repo, &["status", "--porcelain", "--untracked-files=all"]).lines().filter(|l| l.starts_with("??")).count();
    let evidence: serde_json::Map<String, serde_json::Value> = export::evidence_inputs(repo).into_iter().map(|(p, h)| (p, serde_json::Value::String(h))).collect();
    let manifest = serde_json::json!({
        "generator": format!("vigil_robot_files {}", argv[1..].join(" ")),
        "commit": git(repo, &["rev-parse", "HEAD"]),
        "inputsCommitted": dirty.is_empty(),
        "untrackedFiles": untracked,
        "inputs": inputs,
        "evidence": evidence,
        "outputs": outputs,
    });
    Ok((files, serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?))
}

fn web_out(d: &RobotDesign, dir: &Path, mujoco: &Path, safety: &Path, repo: &Path, argv: &[String]) -> Result<(), String> {
    let (files, manifest) = web_files(d, mujoco, safety, repo, argv)?;
    for (name, body) in &files {
        write(&dir.join(name), body.as_bytes())?;
    }
    write(&dir.join(export::WEB_EXPORT_FILES[2]), manifest.as_bytes())
}

/// The tree against the generators (export::stray_findings): every tracked file in
/// web/public/hardware/ and every tracked hardware/robot/*.mjcf.xml is one a generator writes
/// (this binary's --out and --web-out files, and the CAD builder's own record, its manifest's
/// outputs), and every file those write is tracked. The --out list is `hardware_files`, taken
/// here at run time, never copied. The check runs its own cases first.
fn strays(d: &RobotDesign, repo: &Path) -> Vec<String> {
    if let Err(e) = export::stray_self_test() {
        return vec![e];
    }
    let cad: serde_json::Value = match read_json(&repo.join(export::CAD_DIR).join("manifest.json")) {
        Ok(v) => v,
        Err(e) => return vec![e],
    };
    let out: Vec<&str> = hardware_files(d).into_iter().map(|(n, _)| n).collect();
    let written = match export::written_hardware_files(&out, &cad) {
        Ok(w) => w,
        Err(e) => return vec![e],
    };
    let tracked = match std::process::Command::new("git").arg("-C").arg(repo).args(["ls-files", "--", export::WEB_HARDWARE_DIR, export::ROBOT_DIR]).output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect::<Vec<_>>(),
        _ => return vec![format!("git ls-files failed in {}", repo.display())],
    };
    export::stray_findings(&written, &tracked).into_iter().map(|f| format!("stray check: {f}")).collect()
}

/// The committed website export equals a fresh write, and its manifest names those outputs.
fn web_check(d: &RobotDesign, dir: &Path, args: &[String]) -> Vec<String> {
    let (Some(mj), Some(sc), Some(repo)) = (arg(args, "--mujoco"), arg(args, "--safety"), arg(args, "--repo")) else {
        return vec!["--web-out needs --mujoco FILE --safety FILE --repo DIR".into()];
    };
    let files = match web_files(d, &mj, &sc, &repo, args) {
        Ok((files, _)) => files,
        Err(e) => return vec![e],
    };
    let manifest: Option<serde_json::Value> = std::fs::read_to_string(dir.join("manifest.json")).ok().and_then(|s| serde_json::from_str(&s).ok());
    let mut failures = Vec::new();
    for (name, body) in files {
        let path = dir.join(name);
        match std::fs::read_to_string(&path) {
            Ok(s) if s == body => {}
            Ok(_) => failures.push(format!("{} differs from a fresh write: rerun vigil_robot_files --web-out", path.display())),
            Err(e) => failures.push(format!("{}: {e}", path.display())),
        }
        let want = sha256_hex(body.as_bytes());
        if manifest.as_ref().and_then(|m| m["outputs"][name].as_str()) != Some(want.as_str()) {
            failures.push(format!("{}: outputs[\"{name}\"] is not the sha256 of a fresh write", dir.join("manifest.json").display()));
        }
    }
    failures
}

fn check(d: &RobotDesign, args: &[String]) -> Vec<String> {
    let mut failures = design_ok(d);
    if let Some(dir) = arg(args, "--out") {
        for (name, body) in hardware_files(d) {
            match std::fs::read_to_string(dir.join(name)) {
                Ok(s) if s == body => {}
                Ok(_) => failures.push(format!("{} differs from a fresh write: rerun vigil_robot_files --out", dir.join(name).display())),
                Err(e) => failures.push(format!("{}: {e}", dir.join(name).display())),
            }
        }
    }
    if let Some(f) = arg(args, "--index") {
        match std::fs::read_to_string(&f) {
            Ok(s) if s == docs::datasheet_index() => {}
            Ok(_) => failures.push(format!("{} differs from a fresh write", f.display())),
            Err(e) => failures.push(format!("{}: {e}", f.display())),
        }
    }
    if let Some(dir) = arg(args, "--web-out") {
        failures.extend(web_check(d, &dir, args));
    }
    // The web export's manifest (export::manifest_findings): no untracked
    // files, inputs unchanged, every recorded evidence path still present.
    if let (Some(m), Some(repo)) = (arg(args, "--manifest"), arg(args, "--repo")) {
        match read_json::<serde_json::Value>(&m) {
            Ok(man) => failures.extend(export::manifest_findings(&man, &repo).into_iter().map(|e| format!("{}: {e}", m.display()))),
            Err(e) => failures.push(e),
        }
    }
    if args.iter().any(|x| x == "--strays") {
        match arg(args, "--repo") {
            Some(repo) => failures.extend(strays(d, &repo)),
            None => failures.push("--strays needs --repo DIR".into()),
        }
    }
    if let Some(lib) = arg(args, "--datasheets") {
        for ds in datasheets::INDEX {
            if let (Some(file), Some(sha)) = (ds.file, ds.sha256) {
                match std::fs::read(lib.join(file)) {
                    Ok(b) if sha256_hex(&b) == sha => {}
                    Ok(_) => failures.push(format!("{file}: sha256 changed since indexing")),
                    Err(e) => failures.push(format!("{file}: {e}")),
                }
            }
        }
    }
    failures
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let d = RobotDesign::default();
    let (a, b) = (vigil_hw::stability::analyse(&d, 0.0), vigil_hw::stability::analyse(&d, d.neck_max));
    println!(
        "mass {:.1} kg; CoG {:.3}/{:.3} m; tip accel {:.1}/{:.1} m/s²; slide-before-tip μ < {:.2}; clutch {:.1} N·m; rim load to tip {:.0} N; cliff look-ahead {:.3} m",
        a.mass_kg, a.cog_height_m, b.cog_height_m, a.tip_accel_m_s2, b.tip_accel_m_s2, a.slide_before_tip_friction, a.neck_clutch_nm, a.rim_tip_load_n, d.cliff_look_ahead()
    );
    if args.iter().any(|x| x == "--check") {
        let failures = check(&d, &args);
        for f in &failures {
            println!("FAIL {f}");
        }
        println!("check: {}", if failures.is_empty() { "OK" } else { "FAILED" });
        return if failures.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    let failures = design_ok(&d);
    let mut result = Ok(());
    if let Some(dir) = arg(&args, "--out") {
        for (name, body) in hardware_files(&d) {
            result = result.and(write(&dir.join(name), body.as_bytes()));
        }
    }
    if let Some(f) = arg(&args, "--index") {
        result = result.and(write(&f, docs::datasheet_index().as_bytes()));
    }
    if let Some(dir) = arg(&args, "--web-out") {
        let (Some(mj), Some(sc), Some(repo)) = (arg(&args, "--mujoco"), arg(&args, "--safety"), arg(&args, "--repo")) else {
            eprintln!("--web-out needs --mujoco FILE --safety FILE --repo DIR");
            return ExitCode::FAILURE;
        };
        result = result.and(web_out(&d, &dir, &mj, &sc, &repo, &args));
    }
    if arg(&args, "--out").is_none() && arg(&args, "--index").is_none() && arg(&args, "--web-out").is_none() {
        eprintln!("usage: vigil_robot_files --out DIR [--index FILE] | --web-out DIR --mujoco F --safety F --repo DIR | --check [...]");
        return ExitCode::FAILURE;
    }
    if let Err(e) = result {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }
    for f in &failures {
        eprintln!("FAIL {f}");
    }
    if failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
