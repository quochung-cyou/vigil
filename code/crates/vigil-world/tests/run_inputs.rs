//! The one input list (vigil_world::inputs, ledger N-29 (3)) is the loaders' own, file for file
//! (ruling R4, exact files): a copy holding only the listed files loads (the humans at LOD0, the
//! scene, the model with its sidecar, the place bounds, the device map replies), and with any one of them missing it does
//! not, naming the file. No home is built.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use vigil_body::rig::Lod;
use vigil_world::{inputs, WorldConfig};

/// The tree this crate is in.
fn tree() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap()
}

fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("vigil-world-run-inputs-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `path`, a file of this tree, by its tree-relative path.
fn relative(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|e| panic!("{}: {e}", path.display())).strip_prefix(tree()).unwrap().to_path_buf()
}

/// `files` (of this tree) copied into `copy` at their tree-relative paths: the copies.
fn copy_into(copy: &Path, files: &[PathBuf]) -> Vec<PathBuf> {
    files
        .iter()
        .map(|f| {
            let to = copy.join(relative(f));
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(f, &to).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
            to
        })
        .collect()
}

/// `load` succeeds on `files` as they are, and with each of them moved aside in turn fails with a
/// message naming it.
fn each_is_needed(files: &[PathBuf], load: impl Fn() -> Result<(), String>) {
    load().unwrap_or_else(|e| panic!("the listed files alone: {e}"));
    for f in files {
        let aside = f.with_extension("aside");
        std::fs::rename(f, &aside).unwrap();
        let got = load();
        std::fs::rename(&aside, f).unwrap();
        let name = f.file_name().unwrap().to_str().unwrap();
        match got {
            Ok(()) => panic!("loads without {}", f.display()),
            Err(e) => assert!(e.contains(name), "without {name}, refused for another reason: {e}"),
        }
    }
}

/// The showcase's list: the model and its sidecar, the demo home, the place bounds, the device
/// map replies, the 11 humans files and the scene's manifest with every asset it names; each a
/// regular file of this tree, named once, and the same list on every call.
#[test]
fn the_list_names_each_file_a_run_reads_once() {
    let cfg = WorldConfig::default();
    let files = inputs::files(&cfg).unwrap();
    assert_eq!(files, inputs::files(&cfg).unwrap(), "the same list twice");
    for f in &files {
        assert!(std::fs::symlink_metadata(f).unwrap().is_file(), "{}: not a regular file", f.display());
    }
    let rel: Vec<String> = files.iter().map(|f| relative(f).to_str().unwrap().to_string()).collect();
    assert_eq!(rel.iter().collect::<BTreeSet<_>>().len(), rel.len(), "a file named twice: {rel:?}");
    assert_eq!(
        rel[..5],
        [
            "perception/models/vigilnet_int8.onnx",
            "perception/models/vigilnet_int8.json",
            "code/crates/vigil-world/demo_home.json",
            "perception/walker_place_bounds.json",
            "fixtures/wing/device_map_replies.json"
        ]
    );
    let humans = rel.iter().filter(|r| r.starts_with("assets/humans/")).count();
    let scene = rel.iter().filter(|r| r.starts_with("assets/scene/")).count();
    assert_eq!(humans, 3 + 8, "manifest, skeleton, breath lift and each character's LOD0 figure");
    assert_eq!(rel.len(), 5 + humans + scene, "{rel:?}");
    let on_disk = |d: &str| walk(&tree().join(d)).len();
    let (all_humans, all_scene) = (on_disk("assets/humans"), on_disk("assets/scene"));
    assert!(humans < all_humans && scene < all_scene, "exact files, not the directories");
    println!(
        "{} inputs: 5 + {humans} of the {all_humans} files under assets/humans + {scene} of the {all_scene} under assets/scene",
        rel.len()
    );
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

/// The environment a checkpoint is to record (A1b's `CheckpointManifest::environment`): the
/// camera's backend, the humans' directory, rayon's threads, the GPU ray cache and the scene's
/// directory, each named once.
#[test]
fn the_environment_list_names_the_variables_that_change_a_runs_outputs() {
    assert_eq!(
        inputs::ENVIRONMENT,
        ["VIGIL_OPTICS_BACKEND", "VIGIL_HUMANS_DIR", "RAYON_NUM_THREADS", "VIGIL_OPTICS_GPU_RAY_CACHE_MB", "VIGIL_SCENE_DIR"]
    );
    assert_eq!(inputs::ENVIRONMENT.iter().collect::<BTreeSet<_>>().len(), inputs::ENVIRONMENT.len());
}

/// vigil-body `library()`'s load (every character at LOD0) reads exactly the listed humans files.
#[test]
fn the_listed_humans_alone_load_and_each_is_needed() {
    let copy = scratch("humans");
    let files = copy_into(&copy, &inputs::humans(&vigil_body::library::default_dir()));
    let dir = copy.join("assets/humans");
    assert_eq!(inputs::humans(&dir), files, "the list in the copy names the copied files");
    each_is_needed(&files, || vigil_body::Library::load(&dir, &[Lod::Lod0]).map(drop).map_err(|e| e.to_string()));
}

/// vigil-scene `Scene::shared()`'s load reads exactly the listed scene files (an asset's LOD
/// files are not among them).
#[test]
fn the_listed_scene_files_alone_load_and_each_is_needed() {
    let copy = scratch("scene");
    let files = copy_into(&copy, &inputs::scene(&vigil_scene::Scene::default_dir()).unwrap());
    let dir = copy.join("assets/scene");
    assert_eq!(inputs::scene(&dir).unwrap(), files, "the list in the copy names the copied files");
    each_is_needed(&files, || vigil_scene::Scene::load(&dir).map(drop).map_err(|e| e.to_string()));
}

/// The room node's model reader takes the listed sidecar beside the listed model, and the place
/// bounds and the demo home are the files their loaders read.
#[test]
fn the_listed_model_sidecar_and_place_bounds_are_the_ones_read() {
    let cfg = WorldConfig::default();
    let copy = scratch("model");
    let model = copy_into(&copy, &[cfg.perception_model.clone(), inputs::model_sidecar(&cfg.perception_model)]);
    each_is_needed(&model, || vigil_perception::ModelInfo::for_model(&model[0]).map(drop));
    let bounds = copy_into(&copy, std::slice::from_ref(&cfg.place_bounds));
    each_is_needed(&bounds, || vigil_world::place_bounds::PlaceBounds::load(&bounds[0]).map(drop));
    assert_eq!(cfg.place_bounds, vigil_world::place_bounds::PlaceBounds::path());
    let listed = inputs::files(&cfg).unwrap();
    assert!(listed.contains(&vigil_world::demo_home::path()));
    vigil_world::demo_home::load().unwrap();
}

/// The device map replies are the file every World reads its commissioning from
/// (`world::commissioning_reply`, through vigil-contract's one reader).
#[test]
fn the_listed_device_map_replies_are_the_ones_read() {
    let cfg = WorldConfig::default();
    assert_eq!(cfg.device_map_replies, vigil_world::world::default_device_map_replies());
    assert!(inputs::files(&cfg).unwrap().contains(&cfg.device_map_replies));
    let copy = scratch("replies");
    let replies = copy_into(&copy, std::slice::from_ref(&cfg.device_map_replies));
    each_is_needed(&replies, || vigil_contract::fixtures::read_device_map_replies(&replies[0]).map(drop).map_err(|e| e.to_string()));
    let moved = WorldConfig { device_map_replies: replies[0].clone(), ..cfg.clone() };
    assert_eq!(vigil_world::world::commissioning_reply(&moved, "apt-1"), vigil_world::world::commissioning_reply(&cfg, "apt-1"), "read from the configured file");
}
