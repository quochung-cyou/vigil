//! The files a World reads whose bytes change what a run records, as one list (ledger N-29 (3)):
//! vigil_wing_record's run manifest names each by its content (vigil-provenance `inputs`, in the
//! tree the binary was built from), and the checkpoint manifest is to name the same list (A1b).
//! Exact files, by the loaders' own names, never a whole directory: a preview image or a LOD2
//! figure that no run reads changes no run's record. tests/run_inputs.rs holds the list to the
//! loaders: a copy holding only these files loads, and fails with any one of them missing.
//!
//! - the room nodes' perception model, `WorldConfig::perception_model`, and its sidecar
//!   `<model>.json` (vigil-perception `ModelInfo::for_model`);
//! - the demo home's commissioning (`demo_home::path`);
//! - the walker place bounds, `WorldConfig::place_bounds` (`place_bounds::PlaceBounds::load`);
//! - the device map replies, `WorldConfig::device_map_replies` (`world::commissioning_reply`,
//!   vigil-contract `fixtures::read_device_map_replies`): what every apartment is commissioned from;
//! - the humans the camera draws: vigil-body `library()` loads every character at LOD0 from
//!   `library::default_dir()` (assets/humans, or `$VIGIL_HUMANS_DIR`) with the manifest, the
//!   skeleton and the breath lift file;
//! - the scene catalogue: vigil-scene `Scene::shared()` loads `Scene::default_dir()`'s manifest
//!   (assets/scene, or `$VIGIL_SCENE_DIR`) and every asset file it names, for the door leaves'
//!   material (vigil-optics scene.rs, lidar_scene.rs); an asset's LOD files are not read there.
//!
//! Not inputs: what is compiled in (the robot's URDF, the shaders), which the commit covers; the
//! E-Call channel (`pendant::EcallChannel::load_for_night`), which no run loads yet; the nodes'
//! boot store and command state, in memory in the simulation. A routine run's sleep model
//! (`vigil_wing_record --sleep-model`) is the wing's own input, added there.

use crate::world::WorldConfig;
use std::path::{Path, PathBuf};
use vigil_body::rig::{CharacterId, Lod};

/// The environment variables that change what a run records besides its files: the camera's
/// backend (vigil-optics backend.rs), the humans' directory, rayon's thread count, the GPU ray
/// cache (vigil-optics gpu/mod.rs) and the scene's directory. Its one consumer is A1b's
/// `CheckpointManifest::environment` (the checkpoint design's four variables, and the scene's
/// directory with the scene's files, ledger N-29 (3)); no record keeps it before A1b, as the site
/// manifest's entries have no environment. The two directories also move the files listed here
/// (`humans`, `scene`); one outside the tree is refused by vigil-provenance `inputs`.
pub const ENVIRONMENT: [&str; 5] =
    ["VIGIL_OPTICS_BACKEND", "VIGIL_HUMANS_DIR", "RAYON_NUM_THREADS", "VIGIL_OPTICS_GPU_RAY_CACHE_MB", "VIGIL_SCENE_DIR"];

/// The perception model's sidecar, as vigil-perception `ModelInfo::for_model` reads it.
pub fn model_sidecar(model: &Path) -> PathBuf {
    model.with_extension("json")
}

/// The humans files a run reads in `dir`, as vigil-body `library()` loads them
/// (`Library::load(dir, &[Lod::Lod0])`): manifest.json, skeleton.json, the breath lift file and
/// each character's LOD0 figure.
pub fn humans(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = ["manifest.json", "skeleton.json", vigil_body::breath::LIFT_FILE].iter().map(|f| dir.join(f)).collect();
    files.extend(CharacterId::ALL.iter().map(|&c| dir.join(Lod::Lod0.file(c))));
    files
}

/// The scene files a run reads in `dir`, as vigil-scene `Scene::load` reads them: manifest.json
/// and every asset file it names, in its order. Err: the manifest does not read.
pub fn scene(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let path = dir.join("manifest.json");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let manifest: vigil_scene::manifest::Manifest = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut files = vec![path];
    files.extend(manifest.assets.iter().map(|a| dir.join(&a.file.file)));
    Ok(files)
}

/// Every file a World of `cfg` reads that changes what it records, in this order: the model and
/// its sidecar, the demo home, the place bounds, the device map replies, the humans, the scene.
pub fn files(cfg: &WorldConfig) -> Result<Vec<PathBuf>, String> {
    let mut files = vec![
        cfg.perception_model.clone(),
        model_sidecar(&cfg.perception_model),
        crate::demo_home::path(),
        cfg.place_bounds.clone(),
        cfg.device_map_replies.clone(),
    ];
    files.extend(humans(&vigil_body::library::default_dir()));
    files.extend(scene(&vigil_scene::Scene::default_dir())?);
    Ok(files)
}
