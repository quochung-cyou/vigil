//! vigil_scene: the scene assets and how every layout takes them.
//!
//!   vigil_scene check [RECORDING.json ...]
//!       place every furniture item of every layout in the recordings (by
//!       default every web/public/recordings/*.json and *.json.gz) and check its mesh
//!       against its footprint (sizeM, within the manifest's tolerance) and
//!       its scale against the fit bounds; prints item, asset, turn, scale.
//!       Exit 1 on any item that does not fit.
//!   vigil_scene info
//!       the assets and materials in assets/scene/manifest.json.
//!
//! The assets are read from assets/scene (or $VIGIL_SCENE_DIR).
use std::path::PathBuf;
use std::process::ExitCode;
use vigil_scene::{layouts_in, Scene};

fn recordings(args: &[String]) -> Vec<PathBuf> {
    if !args.is_empty() {
        return args.iter().map(PathBuf::from).collect();
    }
    let dir = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../web/public/recordings"));
    vigil_scene::recording_files(&dir).unwrap_or_default()
}

fn check(args: &[String]) -> Result<bool, String> {
    let scene = Scene::load(&Scene::default_dir()).map_err(|e| e.to_string())?;
    let tol = scene.manifest.fit.tolerance_m;
    let mut ok = true;
    let mut items = 0;
    for path in recordings(args) {
        let bytes = vigil_contract::fixtures::read_json_bytes(&path).map_err(|e| e.to_string())?;
        let doc: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        for layout in layouts_in(&doc).map_err(|e| e.to_string())? {
            println!("{} — {}", path.file_name().unwrap().to_string_lossy(), layout.name);
            for f in &layout.furniture {
                items += 1;
                match scene.agreement(&layout, f) {
                    Ok(a) => {
                        let good = a.error_m <= tol;
                        ok &= good;
                        let p = &a.placement;
                        println!(
                            "  {:22} {:11} {:>16} turn {:>4.0}°  scale {:.3} {:.3} {:.3}  footprint error {:.2} mm{}",
                            f.id,
                            format!("{:?}", f.kind),
                            p.asset,
                            p.turn_rad.to_degrees(),
                            p.scale[0],
                            p.scale[1],
                            p.scale[2],
                            a.error_m * 1000.0,
                            if good { "" } else { "  <- disagrees with sizeM" }
                        );
                    }
                    Err(e) => {
                        ok = false;
                        println!("  {:22} {e}", f.id);
                    }
                }
            }
        }
    }
    println!("vigil_scene check: {items} items, {}", if ok { "all fit" } else { "FAILED" });
    Ok(ok)
}

fn info() -> Result<bool, String> {
    let scene = Scene::load(&Scene::default_dir()).map_err(|e| e.to_string())?;
    for a in &scene.manifest.assets {
        println!(
            "{:16} {:11} {:7} triangles {:8} bytes  real {:.3} x {:.3} x {:.3} m",
            a.id,
            format!("{:?}", a.kind),
            a.file.triangles,
            a.file.bytes,
            a.real_dimensions_m[0],
            a.real_dimensions_m[1],
            a.real_dimensions_m[2]
        );
    }
    for (id, m) in &scene.manifest.materials {
        println!("{id:24} nir850 {:.3}{}", m.nir850.value, if m.nir850.design.is_some() { " [D]" } else { "" });
    }
    Ok(true)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("check") => check(&args[1..]),
        Some("info") => info(),
        _ => Err("usage: vigil_scene check [RECORDING.json ...] | vigil_scene info".into()),
    };
    match r {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("vigil_scene: {e}");
            ExitCode::FAILURE
        }
    }
}
