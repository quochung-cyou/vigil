//! Score the room-node perception models, end to end through the product code.
//!
//! vigil_perception_eval --models ../perception/models/vigilnet_fp32.onnx,../perception/models/vigilnet_int8.onnx
//!   [--data ../perception/data] [--episodes 32] [--curves ../perception/runs/vigilnet/curves.json]
//!   [--real ../perception/real/urfall/prepared]
//!   [--out-json ../perception/models/perception_eval.json] [--out-md ../docs/results/perception.md]
//!
//! 1. Held-out test split (held-out furniture arrangement and seeds): segmentation
//!    IoU, PCK, posture accuracy and confusion, single-thread latency.
//! 2. Held-out episodes (rendered once, cached under <data>/episodes): falls
//!    detected, time to detect, false alarms, with the full perceiver
//!    (tracking and state filter) at the camera rate.
//! 3. UR Fall Detection Dataset, ceiling camera (real Kinect RGB, grey):
//!    per-frame "on the floor" and per-sequence fall detection.
//!
//! The last model listed is the deployed one (its fall scores head the report).
//! The apartment is the World's (`Lab::world`: vigil-world `apartment::build`).
//!
//! `--real-trace out.jsonl` (with `--real`) only writes the UR Fall sequences
//! step by step through the last model's perceiver (people seen, postures,
//! resident state, label), to explain the sequence-level result.
//!
//! Episodes are rendered once and cached under <data>/episodes_<set>. A run
//! whose episodes no longer match an existing cache (its episodes.txt
//! signature) refuses rather than overwrite it; `--rerender` renders the set
//! and replaces the cache.
//!
//! `--floor-exit-on-off --frames-rendered-at C --out-md M --out-json J
//! [--published P]` only scores the set's cached episodes (rendered at commit
//! C; the first episode of each kind is rendered again first and must match
//! the cache byte for byte) (`--set test` or `val`) with the floor-exit rules
//! (StateConfig::floor_exit, added after validation) off and on, one
//! inference per frame shared by both, for every model, beside the published
//! numbers (P: web/public/perception/report.json for the test set, a
//! validation round's JSON for the validation set), and frame by frame where
//! the two readings differ: which is right, the floor states the rules hold
//! while the resident is up (floorHeld) and the floor states they misread
//! (floorMisread). A disclosure, not a choice: it chooses nothing; the
//! validation round at the same commit (`--validate`) says whether the
//! protocol keeps the rules.
//!
//! `--floor-exit-trace OUT.jsonl` (cached episodes only, the last model) lists
//! every run of those two patterns and writes the frames around each, the
//! truth beside both readings, to see what drives them.
//!
//! `--walker-warmstart --frames-rendered-at C --out-md M --out-json J` only
//! scores the set's cached episodes (checked as for `--floor-exit-on-off`)
//! as docs/results/perception_walker_warmstart_preregistration.md registers
//! (§3–5, Amendment 1): HEAD's arm (the full search every frame) against the
//! warm start, both with the fit memo off (`warmstart::arms`), one inference
//! per frame shared by both, with the last model. Per arm: the aid placement
//! error, and the care engine's AidOutOfReach decisions against those of the
//! care engine fed the episode truth, missed and false within 30 s; then the
//! §4 thresholds; reported beside them, the warm path's share and fallback
//! reasons, each warm fit against the full search on the same region, and
//! the tally by episode kind.
//!
//! The bathroom door leaf's robustness check
//! (docs/results/perception_door_leaf_preregistration.md, `door_leaf`):
//! `--door-leaf-render A|B --data D` renders the part's conditions into new
//! caches D/door_leaf_<part>_<condition> at a commit and prints each one's
//! row for the registration's §4; it scores nothing. `--door-leaf-score
//! --data D --models M --out-md P --out-json J [--registration R]` scores
//! them with the registered model only on the caches §4 pins, and reports
//! §5's measures, thresholds and decision and what §6 lists.
//!
//! The leaf retrain's Part E
//! (docs/results/perception_leaf_retrain_preregistration.md §5,
//! `leaf_retrain`, the `part_e` module): `--part-e-render SET --data D`
//! renders the set's conditions into new caches D/part_e_<set>_<condition>
//! at a commit and prints each one's pin row; `--part-e-score --data D
//! --models M0,M1 --out-md P --out-json J` scores the 2 × 2 on the pinned
//! caches with the pinned models, P1 at H (`vigil_perception::POPULATION_STATURE_M`,
//! refused while unpinned), and reports E.4's measures and E.5's decision.
//! `--part-e-test --data D --models M0,M1 --part-e-decision F
//! --part-e-decision-sha256 S --part-e-cell M,P --out-md P --out-json J`
//! scores the pinned test set once, on the cell that decision (F, the
//! score's JSON, whose sha256 the committed decision row records as S) ships.
//!
//! The real-video plan's simulated sets
//! (docs/results/perception_realvideo_preregistration.md RV.2.3, the
//! `part_rv` module): `--rv-render SET [--part-e-plan]`, `--rv-check SET`
//! and `--rv-score SET[,SET...] --models COMPARATOR,M3[,M1]` on R-NA to R-NF.
//!
//! `--config NAME` (RV.3's names, `vigil_perception_lab::configs`: cell,
//! companion) runs the episode scorer and `--rv-score` under that
//! configuration in place of `PerceptionConfig::default()`; their outputs
//! record its name and Debug string. Every other mode runs under its own
//! registered configuration and refuses it.

// Beside the binary, not in src/bin/ (where cargo would take it for a binary of its own).
#[path = "vigil_perception_eval/part_e.rs"]
mod part_e;
#[path = "vigil_perception_eval/part_e2.rs"]
mod part_e2;
#[path = "vigil_perception_eval/part_e3.rs"]
mod part_e3;
#[path = "vigil_perception_eval/part_e4.rs"]
mod part_e4;
#[path = "vigil_perception_eval/part_e5.rs"]
mod part_e5;
#[path = "vigil_perception_eval/part_w.rs"]
mod part_w;
#[path = "vigil_perception_eval/part_rv.rs"]
mod part_rv;
#[path = "vigil_perception_eval/part_c2.rs"]
mod part_c2;
#[path = "vigil_perception_eval/part_g.rs"]
mod part_g;
#[path = "vigil_perception_eval/n44_dev.rs"]
mod n44_dev;

use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use vigil_contract::{
    ClassDepth, ClassScore, DepthScores, FallScores, PerceivedPosture, PerceptionReport,
    RealDatasetResult, VariantScores,
};
use vigil_perception::decode::decode;
use vigil_perception::spec::{CAMERA_H, CAMERA_W};
use vigil_perception::PerceptionConfig;
use vigil_perception::{room_exits, walker, IrFrame, Model, ModelInfo, Perceiver, RoomContext, WalkerSource};
use vigil_perception_lab::cloud_file::sha256_hex;
use vigil_perception_lab::configs;
use vigil_perception_lab::door_leaf::{self, Condition, Counts, Part};
use vigil_perception_lab::episodes::{episode, Episode, Transitions, KINDS, KINDS_V2, RATE_HZ, TEST_SEED_BASE, VALIDATION_SEED_BASE};
use vigil_perception_lab::fall::{self, Outcome};
use vigil_perception_lab::leaf_retrain::{self, Set};
use vigil_perception_lab::labels::MAX_PEOPLE;
use vigil_perception_lab::metrics::{score_frame, FramePerson, LabelledFrame, Scores};
use vigil_contract::Layout;
use vigil_perception_lab::sampler::{held_out_layout, held_out_layout_v2};
use vigil_perception_lab::stage::Lab;
use vigil_perception_lab::validation::{self, Tally};
use vigil_perception_lab::warmstart;
use vigil_world::camera_node::CeilingCamera;

const PX: usize = CAMERA_W * CAMERA_H;

struct Args {
    data: PathBuf,
    models: Vec<PathBuf>,
    episodes: usize,
    curves: Option<PathBuf>,
    real: Option<PathBuf>,
    out_json: PathBuf,
    out_md: PathBuf,
    test_limit: Option<usize>,
    /// Only render (and cache) the episodes, then exit.
    prepare_episodes: bool,
    /// "val" (choose rules) or "test" (report).
    set: String,
    /// With `--set test`: seed the test episodes from this base, not from
    /// `TEST_SEED_BASE` (a fresh test set; their cache's signature names it).
    test_seed_base: Option<u64>,
    /// Compare post-processing configurations on the validation episodes, then exit.
    validate: bool,
    /// Write the per-step UR Fall trace of the last model here (JSON lines), then exit.
    real_trace: Option<PathBuf>,
    /// Score the episodes with the floor-exit rules off and on, then exit.
    floor_exit_on_off: bool,
    /// Render and overwrite an existing episode cache whose signature differs
    /// (without it the run refuses: `cache_use`).
    rerender: bool,
    /// The commit the cached frames were rendered at (the rendering run's
    /// provenance), for the on/off mode, which scores cached frames only.
    frames_rendered_at: Option<String>,
    /// Write the frames around every run of the floor-exit rules' two state
    /// patterns here (JSON lines), then exit.
    floor_exit_trace: Option<PathBuf>,
    /// Score the walker fit warm start's pre-registered evaluation, then exit.
    walker_warmstart: bool,
    /// The published numbers the "off" run is checked against.
    published: Option<PathBuf>,
    /// Episode kinds: "v1" (episodes::KINDS) or "v2" (KINDS_V2).
    kinds: String,
    /// Held-out arrangement of the odd test episodes: "v1" or "v2".
    test_layout: String,
    /// How the episodes' steps are joined (#257): "snapped", as every set before it was built, or "moved"
    /// (`episodes::Transitions`), for new sets.
    transitions: String,
    /// Validation round files: docs/results/<rounds>_round<n>.md beside
    /// <rounds-json-dir>/<rounds>_round<n>.json (repository-relative). The
    /// page prints the rounds only when `--rounds` is given (`rounds_given`).
    rounds: String,
    rounds_json_dir: String,
    rounds_given: bool,
    /// What scene the images come from, printed under the title (e.g. a
    /// simplified scene the model will be retrained on a richer one of).
    scene_note: Option<String>,
    /// Render the door-leaf check's conditions of this part into new caches, then exit.
    door_leaf_render: Option<Part>,
    /// Only list what that render would write (episodes, frames, bytes).
    door_leaf_plan: bool,
    /// Score the door-leaf check on its pinned caches, then exit.
    door_leaf_score: bool,
    /// The door-leaf registration, read for its pins (§4).
    registration: PathBuf,
    /// Render Part E's conditions of this set into new caches, then exit.
    part_e_render: Option<Set>,
    /// Only list what that render would write (episodes, frames, bytes).
    part_e_plan: bool,
    /// Score Part E's 2 × 2 on its pinned caches, then exit.
    part_e_score: bool,
    /// Part E2 (docs/results/perception_part_e2_preregistration.md): `--part-e-render` and `--part-e-plan`
    /// build E2's sets on E2's seeds (`e2::E2Set`), smoke or registered.
    part_e2: bool,
    /// Part E2's one scoring run on E2-A to E2-E (the cell, the 2 × 2 and the fallback), then exit.
    part_e2_score: bool,
    /// Render E-F into a new cache (`part_e2_ef` under --data), then exit.
    part_e2_ef_render: bool,
    /// Score E-F's bars (1a), (1b) and (2), then exit.
    part_e2_ef_score: bool,
    /// The builder-commit smoke: trace F7's reaches (comma-separated, m) on E2's smoke caches, then exit.
    part_e2_f7_grid: Option<Vec<f32>>,
    /// N-44 cycle 2's diagnosis: class every failing leave of E2-C or E2-D (M1 under P0 and the cell), then exit.
    part_e2_classify: Option<Set>,
    /// A post-hoc diagnosis of the named E-F visits (comma-separated ids) under M1 and P0, then exit.
    part_e2_ef_diagnose: Option<Vec<String>>,
    /// Part E3 (docs/results/perception_part_e3_preregistration.md): render E-G or E-H into a new cache, then exit.
    part_e3_render: Option<vigil_perception_lab::e3::E3Set>,
    /// Part E3's one scoring run: E-G's bar lines for the cell and E-H's bar (c), then exit.
    part_e3_score: bool,
    /// Part E4: render E-I, E-J, E-K or E-L into a new cache, then exit.
    part_e4_render: Option<vigil_perception_lab::e4::E4Set>,
    /// Part E4's one scoring run, then exit.
    part_e4_score: bool,
    /// Part E4: a rendered set against this build before its pin (E4.6 step 4), then exit.
    part_e4_check: Option<vigil_perception_lab::e4::E4Set>,
    /// A Part E4 render from a scratch tree: the tree its index must be (`part_e4::provenance`).
    part_e4_scratch_base: Option<String>,
    /// Part E5: render E-M, E-N, E-O or E-P into a new cache, then exit.
    part_e5_render: Option<vigil_perception_lab::e5::E5Set>,
    /// Part E5: a rendered set against this build before its pin (E5.6 step 4), then exit.
    part_e5_check: Option<vigil_perception_lab::e5::E5Set>,
    /// Part E5's one scoring run, then exit.
    part_e5_score: bool,
    /// The commit that landed E5's pins: `--part-e5-score` runs only at it, from a clean worktree.
    part_e5_pins_commit: Option<String>,
    /// A Part E5 render from a scratch tree: the tree its index must be, and
    /// the commit whose tree it is (`part_e5::provenance`).
    part_e5_scratch_base: Option<String>,
    part_e5_base_commit: Option<String>,
    /// Part W (docs/results/perception_m2_preregistration.md W.3.2): render one of its
    /// non-inferiority sets into new caches, then exit.
    part_w_render: Option<vigil_perception_lab::wsets::WSet>,
    /// Where a Part W render comes from when not from a clean commit: an export
    /// tree, as "BASE_SHA+PATCH_SHA256" (the registration's W.5), written in place
    /// of the commit.
    part_w_provenance: Option<String>,
    /// Part W's W.3.2 scoring run (M2 against M1 under the cell on every set), then exit.
    part_w_score: bool,
    /// The real-video plan (RV.2.3): render one of R-NA to R-NF into new caches, then exit.
    rv_render: Option<vigil_perception_lab::rv::RvSet>,
    /// The real-video plan: a rendered set against this build, before its pin, then exit.
    rv_check: Option<vigil_perception_lab::rv::RvSet>,
    /// The real-video plan: S-1's W.3.2 rows on these sets, then exit.
    rv_score: Option<Vec<vigil_perception_lab::rv::RvSet>>,
    /// `--config NAME`: the configuration the episode scorer and `--rv-score`
    /// run under, by RV.3's name, in place of `PerceptionConfig::default()`.
    config: Option<(String, PerceptionConfig)>,
    /// The C2 development set (`vigil_perception_lab::c2`): render C2-F into a new cache, then exit.
    c2_render: bool,
    /// The G development sets (`vigil_perception_lab::g`): render G-F and G-N into new caches, then exit.
    g_render: bool,
    /// N-44's development loop (`n44_dev`): each visit's detections of a development set, kept under --n44-dev-dir.
    n44_dev_detect: Option<String>,
    /// The named configurations (--n44-dev-configs) over those detections, then exit.
    n44_dev_replay: Option<String>,
    /// Every track born around each stay under one configuration, then exit.
    n44_dev_births: Option<String>,
    /// N-49: every reported track's frame-to-frame step under one configuration, then exit.
    n44_dev_steps: Option<String>,
    /// N-49: two people placed at one floor point, from the detections, then exit.
    n44_dev_collisions: Option<String>,
    /// N-64: each joint placement against its region's centre on the torso plane, then exit.
    n44_dev_placements: Option<String>,
    /// The replay against the network on the named visits, then exit.
    n44_dev_check: Option<String>,
    /// Part E's bars on E2's sets replayed, each named configuration as P1, then exit.
    n44_dev_e2_page: bool,
    /// Each visit's walker fits beside its detections, then exit.
    n44_dev_fits: Option<String>,
    n44_dev_configs: Option<Vec<String>>,
    n44_dev_dir: Option<PathBuf>,
    /// N-49: the detections decoded with exclusive keypoint peaks (`n44_dev::Held`), and detect into it (`k`).
    n44_dev_k_dir: Option<PathBuf>,
    n44_dev_decode: Option<String>,
    /// Only these visits (detect), or these visits reported in full (replay).
    n44_dev_visits: Option<Vec<String>>,
    /// Replay: dump the named visits frame by frame, this many frames before and after each failure.
    n44_dev_dump: bool,
    /// Detect: a long stay's empty middle by probes only (`n44_dev::skip_plan`).
    n44_dev_skip: bool,
    /// Detect under another decoding: the network only on the frames the shipped cache found someone on (`n44_dev::detect_other_visit`).
    n44_dev_occupied: bool,
    n44_dev_before: usize,
    n44_dev_after: usize,
    /// Replay: every frame's output digest of every configuration, written here (`n44_dev::frame_digests`).
    n44_dev_frames: Option<PathBuf>,
    /// Score Part E's test set once, on the cell the validation decision ships, then exit.
    part_e_test: bool,
    /// The validation decision (`--part-e-score`'s JSON) the test set is scored on.
    part_e_decision: Option<PathBuf>,
    /// That decision's sha256 as its committed results row records it.
    part_e_decision_sha256: Option<String>,
    /// The cell the test set is scored on, "M1,P1" for example: the shipped one.
    part_e_cell: Option<String>,
    /// The leaf retrain's registration, read for Part E's pins.
    part_e_registration: PathBuf,
    /// A smoke run of Part E's tool: seeds `leaf_retrain::SMOKE_SEED_BASE` + k,
    /// caches smoke_<dir>, no pins, P1 at `part_e_stature`; not its evaluation.
    part_e_smoke: bool,
    /// Smoke runs only: the first this many episodes of each set.
    part_e_limit: Option<usize>,
    /// Smoke runs only: the stature P1 runs at, m.
    part_e_stature: Option<f32>,
}

/// The run's scene note (set once from the arguments).
static SCENE_NOTE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn parse() -> Result<Args, String> {
    parse_from(std::env::args().skip(1))
}

/// The arguments from `args` (the command line without the program's name).
fn parse_from<I: IntoIterator<Item = String>>(args: I) -> Result<Args, String> {
    let mut a = Args {
        data: "../perception/data".into(),
        models: vec![],
        episodes: 32,
        curves: None,
        real: None,
        out_json: "../perception/models/perception_eval.json".into(),
        out_md: "../docs/results/perception.md".into(),
        test_limit: None,
        prepare_episodes: false,
        set: "test".into(),
        test_seed_base: None,
        validate: false,
        real_trace: None,
        floor_exit_on_off: false,
        rerender: false,
        frames_rendered_at: None,
        floor_exit_trace: None,
        walker_warmstart: false,
        published: None,
        kinds: "v1".into(),
        test_layout: "v1".into(),
        transitions: "snapped".into(),
        rounds: "perception_validation".into(),
        rounds_json_dir: "perception/models".into(),
        rounds_given: false,
        scene_note: None,
        door_leaf_render: None,
        door_leaf_plan: false,
        door_leaf_score: false,
        registration: PathBuf::from("..").join(door_leaf::REGISTRATION),
        part_e_render: None,
        part_e_plan: false,
        part_e_score: false,
        part_e2: false,
        part_e2_score: false,
        part_e2_ef_render: false,
        part_e2_ef_score: false,
        part_e2_f7_grid: None,
        part_e2_classify: None,
        part_e2_ef_diagnose: None,
        part_e3_render: None,
        part_e3_score: false,
        part_e4_render: None,
        part_e4_score: false,
        part_e4_check: None,
        part_e4_scratch_base: None,
        part_e5_render: None,
        part_e5_check: None,
        part_e5_score: false,
        part_e5_pins_commit: None,
        part_e5_scratch_base: None,
        part_e5_base_commit: None,
        part_w_render: None,
        part_w_provenance: None,
        part_w_score: false,
        rv_render: None,
        rv_check: None,
        rv_score: None,
        config: None,
        c2_render: false,
        g_render: false,
        n44_dev_detect: None,
        n44_dev_replay: None,
        n44_dev_births: None,
        n44_dev_steps: None,
        n44_dev_collisions: None,
        n44_dev_placements: None,
        n44_dev_check: None,
        n44_dev_e2_page: false,
        n44_dev_fits: None,
        n44_dev_configs: None,
        n44_dev_dir: None,
        n44_dev_k_dir: None,
        n44_dev_decode: None,
        n44_dev_visits: None,
        n44_dev_dump: false,
        n44_dev_skip: false,
        n44_dev_occupied: false,
        n44_dev_before: 10,
        n44_dev_after: 5,
        n44_dev_frames: None,
        part_e_test: false,
        part_e_decision: None,
        part_e_decision_sha256: None,
        part_e_cell: None,
        part_e_registration: PathBuf::from("..").join(leaf_retrain::REGISTRATION),
        part_e_smoke: false,
        part_e_limit: None,
        part_e_stature: None,
    };
    let mut it = args.into_iter();
    while let Some(k) = it.next() {
        let mut val = || it.next().ok_or(format!("{k} needs a value"));
        match k.as_str() {
            "--data" => a.data = val()?.into(),
            "--models" => a.models = val()?.split(',').map(PathBuf::from).collect(),
            "--episodes" => a.episodes = val()?.parse().map_err(|e| format!("--episodes: {e}"))?,
            "--curves" => a.curves = Some(val()?.into()),
            "--real" => a.real = Some(val()?.into()),
            "--out-json" => a.out_json = val()?.into(),
            "--out-md" => a.out_md = val()?.into(),
            "--prepare-episodes" => a.prepare_episodes = true,
            "--set" => a.set = val()?,
            "--test-seed-base" => a.test_seed_base = Some(val()?.parse().map_err(|e| format!("--test-seed-base: {e}"))?),
            "--validate" => a.validate = true,
            "--real-trace" => a.real_trace = Some(val()?.into()),
            "--floor-exit-on-off" => a.floor_exit_on_off = true,
            "--rerender" => a.rerender = true,
            "--frames-rendered-at" => a.frames_rendered_at = Some(val()?),
            "--floor-exit-trace" => a.floor_exit_trace = Some(val()?.into()),
            "--walker-warmstart" => a.walker_warmstart = true,
            "--published" => a.published = Some(val()?.into()),
            "--kinds" => a.kinds = val()?,
            "--test-layout" => a.test_layout = val()?,
            "--transitions" => a.transitions = val()?,
            "--rounds" => {
                a.rounds = val()?;
                a.rounds_given = true;
            }
            "--rounds-json-dir" => a.rounds_json_dir = val()?,
            "--scene-note" => a.scene_note = Some(val()?),
            "--door-leaf-render" => {
                a.door_leaf_render = Some(match val()?.as_str() {
                    "A" => Part::A,
                    "B" => Part::B,
                    o => return Err(format!("--door-leaf-render {o}: use A or B")),
                })
            }
            "--door-leaf-plan" => a.door_leaf_plan = true,
            "--door-leaf-score" => a.door_leaf_score = true,
            "--registration" => a.registration = val()?.into(),
            "--part-e-render" => {
                let v = val()?;
                a.part_e_render = Some(Set::named(&v).ok_or(format!("--part-e-render {v}: use one of {}", Set::ALL.map(Set::name).join(", ")))?)
            }
            "--part-e-plan" => a.part_e_plan = true,
            "--part-e-score" => a.part_e_score = true,
            "--part-e2" => a.part_e2 = true,
            "--part-e2-score" => a.part_e2_score = true,
            "--part-e2-ef-render" => a.part_e2_ef_render = true,
            "--part-e2-ef-score" => a.part_e2_ef_score = true,
            "--part-e2-f7-grid" => {
                let v = val()?;
                let grid = v.split(',').map(|x| x.parse::<f32>().map_err(|e| format!("--part-e2-f7-grid {v}: {e}"))).collect::<Result<Vec<_>, _>>()?;
                a.part_e2_f7_grid = Some(grid);
            }
            "--part-e2-classify" => {
                let v = val()?;
                a.part_e2_classify = Some(Set::named(&v).ok_or(format!("--part-e2-classify {v}: use E-C or E-D"))?)
            }
            "--part-e2-ef-diagnose" => a.part_e2_ef_diagnose = Some(val()?.split(',').map(String::from).collect()),
            "--part-e3-render" => {
                let v = val()?;
                let set = vigil_perception_lab::e3::E3Set::ALL.into_iter().find(|s| s.name() == v);
                a.part_e3_render = Some(set.ok_or(format!("--part-e3-render {v}: use E-G or E-H"))?)
            }
            "--part-e3-score" => a.part_e3_score = true,
            "--part-e4-render" => {
                let v = val()?;
                let set = vigil_perception_lab::e4::E4Set::ALL.into_iter().find(|s| s.name() == v);
                a.part_e4_render = Some(set.ok_or(format!("--part-e4-render {v}: use E-I, E-J, E-K or E-L"))?)
            }
            "--part-e4-score" => a.part_e4_score = true,
            "--part-e4-check" => {
                let v = val()?;
                let set = vigil_perception_lab::e4::E4Set::ALL.into_iter().find(|s| s.name() == v);
                a.part_e4_check = Some(set.ok_or(format!("--part-e4-check {v}: use E-I, E-J, E-K or E-L"))?)
            }
            "--part-e4-scratch-base" => a.part_e4_scratch_base = Some(val()?),
            "--part-e5-render" | "--part-e5-check" => {
                let v = val()?;
                let set = vigil_perception_lab::e5::E5Set::ALL.into_iter().find(|s| s.name() == v).ok_or(format!("{k} {v}: use E-M, E-N, E-O or E-P"))?;
                if k == "--part-e5-render" {
                    a.part_e5_render = Some(set);
                } else {
                    a.part_e5_check = Some(set);
                }
            }
            "--part-e5-score" => a.part_e5_score = true,
            "--part-e5-pins-commit" => a.part_e5_pins_commit = Some(val()?),
            "--part-e5-scratch-base" => a.part_e5_scratch_base = Some(val()?),
            "--part-e5-base-commit" => a.part_e5_base_commit = Some(val()?),
            "--part-w-render" => {
                let v = val()?;
                a.part_w_render = Some(vigil_perception_lab::wsets::WSet::named(&v).ok_or(format!("--part-w-render {v}: use W-NA to W-NF"))?)
            }
            "--part-w-provenance" => a.part_w_provenance = Some(val()?),
            "--part-w-score" => a.part_w_score = true,
            "--rv-render" => a.rv_render = Some(part_rv::parse_set("--rv-render", &val()?)?),
            "--rv-check" => a.rv_check = Some(part_rv::parse_set("--rv-check", &val()?)?),
            "--rv-score" => a.rv_score = Some(part_rv::parse_sets(&val()?)?),
            "--config" => {
                let name = val()?;
                a.config = Some((name.clone(), configs::parse(&name)?));
            }
            "--c2-render" => a.c2_render = true,
            "--g-render" => a.g_render = true,
            "--n44-dev-detect" => a.n44_dev_detect = Some(val()?),
            "--n44-dev-replay" => a.n44_dev_replay = Some(val()?),
            "--n44-dev-births" => a.n44_dev_births = Some(val()?),
            "--n44-dev-steps" => a.n44_dev_steps = Some(val()?),
            "--n44-dev-collisions" => a.n44_dev_collisions = Some(val()?),
            "--n44-dev-placements" => a.n44_dev_placements = Some(val()?),
            "--n44-dev-check" => a.n44_dev_check = Some(val()?),
            "--n44-dev-e2-page" => a.n44_dev_e2_page = true,
            "--n44-dev-fits" => a.n44_dev_fits = Some(val()?),
            "--n44-dev-configs" => a.n44_dev_configs = Some(val()?.split(',').map(String::from).collect()),
            "--n44-dev-dir" => a.n44_dev_dir = Some(val()?.into()),
            "--n44-dev-k-dir" => a.n44_dev_k_dir = Some(val()?.into()),
            "--n44-dev-decode" => a.n44_dev_decode = Some(val()?),
            "--n44-dev-visits" => a.n44_dev_visits = Some(val()?.split(',').map(String::from).collect()),
            "--n44-dev-dump" => a.n44_dev_dump = true,
            "--n44-dev-skip" => a.n44_dev_skip = true,
            "--n44-dev-occupied" => a.n44_dev_occupied = true,
            "--n44-dev-before" => a.n44_dev_before = val()?.parse().map_err(|e| format!("--n44-dev-before: {e}"))?,
            "--n44-dev-after" => a.n44_dev_after = val()?.parse().map_err(|e| format!("--n44-dev-after: {e}"))?,
            "--n44-dev-frames" => a.n44_dev_frames = Some(val()?.into()),
            "--part-e-test" => a.part_e_test = true,
            "--part-e-decision" => a.part_e_decision = Some(val()?.into()),
            "--part-e-decision-sha256" => a.part_e_decision_sha256 = Some(val()?),
            "--part-e-cell" => a.part_e_cell = Some(val()?),
            "--part-e-registration" => a.part_e_registration = val()?.into(),
            "--part-e-smoke" => a.part_e_smoke = true,
            "--part-e-limit" => a.part_e_limit = Some(val()?.parse().map_err(|e| format!("--part-e-limit: {e}"))?),
            "--part-e-stature" => a.part_e_stature = Some(val()?.parse().map_err(|e| format!("--part-e-stature: {e}"))?),
            "--test-limit" => {
                a.test_limit = Some(val()?.parse().map_err(|e| format!("--test-limit: {e}"))?)
            }
            o => return Err(format!("unknown argument {o}")),
        }
    }
    if a.validate {
        a.set = "val".into();
    }
    if a.models.is_empty() && !a.prepare_episodes && a.door_leaf_render.is_none() && a.part_e_render.is_none() && !a.part_e2_ef_render && a.part_e3_render.is_none() && a.part_e4_render.is_none() && a.part_e4_check.is_none() && a.part_e5_render.is_none() && a.part_e5_check.is_none() && a.part_w_render.is_none() && a.rv_render.is_none() && a.rv_check.is_none() && !a.c2_render && !a.g_render {
        return Err("--models a.onnx[,b.onnx]".into());
    }
    if !a.part_e_smoke && (a.part_e_limit.is_some() || a.part_e_stature.is_some()) {
        return Err("--part-e-limit and --part-e-stature are for smoke runs only (--part-e-smoke)".into());
    }
    if a.config.is_some() {
        if let Some(mode) = modes_without_config(&a).first() {
            return Err(format!("--config applies to the episode scorer and --rv-score only, not to {mode}: that mode runs under its own registered configuration, or runs no perceiver"));
        }
    }
    Ok(a)
}

/// The modes given that `--config` does not apply to, by flag: each runs
/// under its own registered configuration (or none, as a render does), or,
/// for `--real`, reads UR Fall's frames with the network's own decode
/// (vigil_realdata scores UR Fall under `--config`, RV.2.2).
fn modes_without_config(a: &Args) -> Vec<&'static str> {
    let n44 = a.n44_dev_detect.is_some() || a.n44_dev_replay.is_some() || a.n44_dev_births.is_some() || a.n44_dev_steps.is_some() || a.n44_dev_collisions.is_some() || a.n44_dev_placements.is_some() || a.n44_dev_check.is_some() || a.n44_dev_e2_page || a.n44_dev_fits.is_some();
    [
        ("--prepare-episodes", a.prepare_episodes),
        ("--real", a.real.is_some()),
        ("--real-trace", a.real_trace.is_some()),
        ("--validate", a.validate),
        ("--floor-exit-on-off", a.floor_exit_on_off),
        ("--floor-exit-trace", a.floor_exit_trace.is_some()),
        ("--walker-warmstart", a.walker_warmstart),
        ("--door-leaf-render", a.door_leaf_render.is_some()),
        ("--door-leaf-score", a.door_leaf_score),
        ("--part-e-render", a.part_e_render.is_some()),
        ("--part-e-score", a.part_e_score),
        ("--part-e-test", a.part_e_test),
        ("--part-e2-score", a.part_e2_score),
        ("--part-e2-ef-render", a.part_e2_ef_render),
        ("--part-e2-ef-score", a.part_e2_ef_score),
        ("--part-e2-f7-grid", a.part_e2_f7_grid.is_some()),
        ("--part-e2-classify", a.part_e2_classify.is_some()),
        ("--part-e2-ef-diagnose", a.part_e2_ef_diagnose.is_some()),
        ("--part-e3-render", a.part_e3_render.is_some()),
        ("--part-e3-score", a.part_e3_score),
        ("--part-e4-render", a.part_e4_render.is_some()),
        ("--part-e4-score", a.part_e4_score),
        ("--part-e4-check", a.part_e4_check.is_some()),
        ("--part-e5-render", a.part_e5_render.is_some()),
        ("--part-e5-check", a.part_e5_check.is_some()),
        ("--part-e5-score", a.part_e5_score),
        ("--part-w-render", a.part_w_render.is_some()),
        ("--part-w-score", a.part_w_score),
        ("--c2-render", a.c2_render),
        ("--g-render", a.g_render),
        ("--n44-dev-*", n44),
        ("--rv-render", a.rv_render.is_some()),
        ("--rv-check", a.rv_check.is_some()),
    ]
    .into_iter()
    .filter(|m| m.1)
    .map(|m| m.0)
    .collect()
}

/// The configuration a scorer runs under, with its name: `--config NAME`,
/// else `PerceptionConfig::default()` under the name RV.3 gives it
/// (`configs::default_name`).
fn run_config(a: &Args) -> (String, PerceptionConfig) {
    a.config.clone().unwrap_or_else(|| (configs::default_name().unwrap_or("PerceptionConfig::default()").to_string(), PerceptionConfig::default()))
}

fn posture_named(s: &str) -> Option<PerceivedPosture> {
    PerceivedPosture::ALL
        .into_iter()
        .find(|p| format!("{p:?}") == s)
}

#[derive(Deserialize)]
struct MetaPerson {
    posture: String,
}
#[derive(Deserialize)]
struct Meta {
    people: Vec<MetaPerson>,
}

struct TestSplit {
    images: Vec<u8>,
    seg: Vec<u8>,
    kps: Vec<f32>,
    meta: Vec<Meta>,
    /// Exact ranges, mm (v2 datasets).
    depth: Option<Vec<u16>>,
    /// Segmentation classes of the labels (dataset.json; 6 without it).
    seg_classes: usize,
}

fn read(p: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))
}

fn load_test(data: &Path, limit: Option<usize>) -> Result<TestSplit, String> {
    let d = data.join("test");
    let mut meta: Vec<Meta> = read(&d.join("meta.jsonl"))
        .map(|b| String::from_utf8_lossy(&b).into_owned())?
        .lines()
        .map(|l| serde_json::from_str(l).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    let n = limit.unwrap_or(meta.len()).min(meta.len());
    meta.truncate(n);
    let kp_bytes = read(&d.join("keypoints.f32"))?;
    let kps = kp_bytes
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    let depth_file = d.join("depth.u16");
    let depth = if depth_file.exists() {
        Some(
            read(&depth_file)?
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect(),
        )
    } else {
        None
    };
    let seg_classes = std::fs::read_to_string(data.join("dataset.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["segClasses"].as_array().map(|a| a.len()))
        .unwrap_or(6);
    Ok(TestSplit {
        images: read(&d.join("images.u8"))?,
        seg: read(&d.join("seg.u8"))?,
        kps,
        meta,
        depth,
        seg_classes,
    })
}

/// Frames timed one after another on one thread, for the latency figures.
const LATENCY_FRAMES: usize = 200;

fn test_scores(model: &Model, t: &TestSplit) -> Result<Scores, String> {
    let parts: Vec<Scores> = (0..t.meta.len())
        .collect::<Vec<_>>()
        .par_chunks(32)
        .map(|chunk| {
            let mut s = Scores::default();
            for &i in chunk {
                score_one(model, t, i, &mut s)?;
            }
            Ok(s)
        })
        .collect::<Result<_, String>>()?;
    let mut s = Scores::default();
    for p in &parts {
        s.merge(p);
    }
    // Latency: sequential, single-threaded inference plus decoding.
    let mut timing = Scores::default();
    for i in 0..LATENCY_FRAMES.min(t.meta.len()) {
        score_one(model, t, i, &mut timing)?;
    }
    s.latency_ms = timing.latency_ms;
    Ok(s)
}

fn score_one(model: &Model, t: &TestSplit, i: usize, s: &mut Scores) -> Result<(), String> {
    {
        let m = &t.meta[i];
        let people = m
            .people
            .iter()
            .enumerate()
            .take(MAX_PEOPLE)
            .filter_map(|(pi, p)| {
                let posture = posture_named(&p.posture)?;
                let mut joints = [[0f32; 3]; 14];
                for (j, joint) in joints.iter_mut().enumerate() {
                    let o = ((i * MAX_PEOPLE + pi) * 14 + j) * 3;
                    *joint = [t.kps[o], t.kps[o + 1], t.kps[o + 2]];
                }
                Some(FramePerson { posture, joints })
            })
            .collect();
        let f = LabelledFrame {
            pixels: &t.images[i * PX..(i + 1) * PX],
            seg: &t.seg[i * PX..(i + 1) * PX],
            seg_classes: t.seg_classes,
            people,
            depth_mm: t.depth.as_ref().map(|d| &d[i * PX..(i + 1) * PX]),
        };
        score_frame(model, &f, s)?;
    }
    Ok(())
}

/// Rendered episodes: frames and their truth, cached on disk.
struct EpisodeSet {
    episodes: Vec<Episode>,
    frames: Vec<u8>,
    /// Frame offset of each episode in `frames`.
    offsets: Vec<usize>,
}

/// Which episodes a set holds: the kinds it cycles through and the held-out
/// arrangement of its odd episodes.
struct SetSpec {
    kinds: &'static [&'static str],
    held_out: Layout,
    /// Part of the cache signature (v1 sets keep v1's signature).
    tag: String,
    /// v2 sets: every person's body over time from vigil-body's pose tracker
    /// (the world's own), so a fall is the tracked motion into the floor
    /// pose, not a one-frame swap.
    track_bodies: bool,
    /// How its episodes' steps are joined (#257): every set before it is snapped (`set_spec`).
    transitions: Transitions,
}

/// `set_spec` with its steps joined as `transitions` ("snapped" or "moved", `--transitions`) joins them: a moved
/// set's cache signature says so, so no snapped set's cache is taken for it, nor its for a snapped one.
fn set_spec_joined(lab: &Lab, kinds: &str, layout: &str, transitions: &str) -> Result<SetSpec, String> {
    let mut spec = set_spec(lab, kinds, layout)?;
    match transitions {
        "snapped" => {}
        "moved" => {
            spec.transitions = Transitions::Moved;
            spec.tag.push_str(", moved transitions (#257)");
        }
        o => return Err(format!("--transitions {o}: use snapped or moved")),
    }
    Ok(spec)
}

fn set_spec(lab: &Lab, kinds: &str, layout: &str) -> Result<SetSpec, String> {
    let k: &'static [&'static str] = match kinds {
        "v1" => &KINDS,
        "v2" => &KINDS_V2,
        o => return Err(format!("--kinds {o}: use v1 or v2")),
    };
    let held_out = match layout {
        "v1" => held_out_layout(&lab.layout)?,
        "v2" => held_out_layout_v2(&lab.layout)?,
        o => return Err(format!("--test-layout {o}: use v1 or v2")),
    };
    let v1 = kinds == "v1" && layout == "v1";
    let tag = if v1 {
        "v2".to_string() // the v1 sets' existing cache signature
    } else {
        format!("kinds {kinds}, held-out {layout}, tracked bodies")
    };
    Ok(SetSpec {
        kinds: k,
        held_out,
        tag,
        track_bodies: !v1,
        transitions: Transitions::Snapped,
    })
}

/// Every frame of episodes `which`, in that order, rendered as the set renders
/// them: episode k's camera seeded `seed_base * 20 + k`, frame i its index.
/// Each frame depends on its episode and index only, so a subset renders the
/// same bytes as the whole set.
fn render_frames(lab: &Lab, episodes: &[Episode], which: &[usize], seed_base: u64) -> Result<Vec<u8>, String> {
    let cams = which
        .iter()
        .map(|&k| {
            let e = &episodes[k];
            Ok((k, CeilingCamera::new(&e.layout, &lab.robot, &lab.sensors, seed_base * 20 + k as u64, e.variation)?))
        })
        .collect::<Result<BTreeMap<usize, CeilingCamera>, String>>()?;
    let jobs: Vec<(usize, usize)> = which.iter().flat_map(|&k| (0..episodes[k].frames.len()).map(move |i| (k, i))).collect();
    let mut frames = vec![0u8; jobs.len() * PX];
    frames.par_chunks_mut(PX).zip(jobs.par_iter()).for_each(|(out, &(k, i))| {
        out.copy_from_slice(&cams[&k].capture(&episodes[k].frames[i], i as u32).pixels);
    });
    Ok(frames)
}

/// The cached frames against this commit's renderer: the first episode of
/// each kind rendered again and compared byte for byte with the cache.
#[derive(Clone)]
struct CacheCheck {
    episodes: Vec<String>,
    frames: usize,
    /// The first frame that differs (episode, frame index), if any.
    first_difference: Option<(String, usize)>,
}

fn check_cache(lab: &Lab, set: &EpisodeSet, seed_base: u64) -> Result<CacheCheck, String> {
    let mut kinds = std::collections::BTreeSet::new();
    let which: Vec<usize> = (0..set.episodes.len()).filter(|&k| kinds.insert(set.episodes[k].kind)).collect();
    let fresh = render_frames(lab, &set.episodes, &which, seed_base)?;
    let (mut at, mut first_difference) = (0, None);
    for &k in &which {
        let n = set.episodes[k].frames.len();
        let cached = &set.frames[set.offsets[k] * PX..(set.offsets[k] + n) * PX];
        if first_difference.is_none() {
            first_difference = (0..n)
                .find(|&i| cached[i * PX..(i + 1) * PX] != fresh[(at + i) * PX..(at + i + 1) * PX])
                .map(|i| (set.episodes[k].id.clone(), i));
        }
        at += n;
    }
    Ok(CacheCheck { episodes: which.iter().map(|&k| set.episodes[k].id.clone()).collect(), frames: at, first_difference })
}

/// The episodes of a set, rendered once and cached under `cache`. With
/// `render` false a set that is not cached (or whose cache signature does
/// not match) is an error: a comparison on the same frames never re-renders.
/// What `build_episodes` does with an episode cache directory.
#[derive(Debug, PartialEq)]
enum CacheUse {
    Cached,
    Render,
    Refuse(String),
}

/// The cache rule: a cache whose episodes.txt matches the set's signature,
/// with frames.u8 holding exactly its frames, is used. With no cache, the
/// set is rendered (when rendering is allowed). An existing cache that
/// differs, or whose frames are wrong, is never replaced silently: that
/// needs `--rerender`. The modes that score cached frames only
/// (`render` false) never render.
fn cache_use(dir: &Path, existing: Option<&str>, signature: &str, frames_ok: bool, render: bool, rerender: bool) -> CacheUse {
    match existing {
        Some(s) if s == signature && frames_ok => CacheUse::Cached,
        _ if !render => CacheUse::Refuse(format!(
            "{}: no cached set matching '{}' (the comparison scores cached frames only)",
            dir.display(),
            signature.trim()
        )),
        Some(s) if !rerender => CacheUse::Refuse(if s == signature {
            format!(
                "{}: the cache's episodes.txt matches '{}' but its frames.u8 does not hold those frames; refusing to replace it (pass --rerender to render and overwrite it)",
                dir.display(),
                signature.trim()
            )
        } else {
            format!(
                "{}: the cache holds '{}' but these episodes are '{}'; refusing to replace it (pass --rerender to render and overwrite it)",
                dir.display(),
                s.trim(),
                signature.trim()
            )
        }),
        _ => CacheUse::Render,
    }
}

/// The set's `n` episodes: episode k built seeded `seed_base + k`, of kind
/// k mod the kinds, the odd ones in the held-out arrangement; the bodies
/// tracked where the set tracks them; their steps joined as the set joins them (`SetSpec::transitions`; a moved
/// episode with no draw that routes every walk refuses the set).
fn episodes_of(lab: &Lab, n: usize, seed_base: u64, spec: &SetSpec) -> Result<Vec<Episode>, String> {
    let held = spec.held_out.clone();
    let kinds = spec.kinds;
    let mut episodes: Vec<Episode> = (0..n)
        .map(|k| {
            let mut rng = ChaCha8Rng::seed_from_u64(seed_base + k as u64);
            let layout = if k % 2 == 0 {
                lab.layout.clone()
            } else {
                held.clone()
            };
            let stage = lab.stage.for_layout(&layout);
            episode(
                &stage,
                &layout,
                kinds[k % kinds.len()],
                format!("ep{k:02}"),
                &mut rng,
                spec.transitions,
            )
        })
        .collect::<Result<_, String>>()?;
    if spec.track_bodies {
        track_bodies(&mut episodes);
    }
    Ok(episodes)
}

/// Every person's body over time from vigil-body's pose tracker (the
/// world's own), the hands on the walker's grips while walking with it
/// (`episodes::track_bodies`, which the G builders check their frames by).
fn track_bodies(episodes: &mut [Episode]) {
    vigil_perception_lab::episodes::track_bodies(episodes);
}

fn offsets_of(episodes: &[Episode]) -> (Vec<usize>, usize) {
    let mut offsets = Vec::new();
    let mut total = 0;
    for e in episodes {
        offsets.push(total);
        total += e.frames.len();
    }
    (offsets, total)
}

fn build_episodes(
    lab: &Lab,
    n: usize,
    cache: &Path,
    seed_base: u64,
    spec: &SetSpec,
    render: bool,
    rerender: bool,
) -> Result<EpisodeSet, String> {
    let episodes = episodes_of(lab, n, seed_base, spec)?;
    let (offsets, total) = offsets_of(&episodes);
    let file = cache.join("frames.u8");
    let tag = cache.join("episodes.txt");
    let signature = format!("{n} episodes, {total} frames, seeds from {seed_base}, {}\n", spec.tag);
    let existing = std::fs::read_to_string(&tag).ok();
    // The frames are read only for a matching signature (a cache is about 1 GB).
    let frames = if existing.as_deref() == Some(signature.as_str()) {
        read(&file).ok().filter(|f| f.len() == total * PX)
    } else {
        None
    };
    match cache_use(cache, existing.as_deref(), &signature, frames.is_some(), render, rerender) {
        CacheUse::Cached => {
            eprintln!("episodes: {n} cached ({total} frames)");
            return Ok(EpisodeSet {
                episodes,
                frames: frames.expect("checked"),
                offsets,
            });
        }
        CacheUse::Refuse(why) => return Err(why),
        CacheUse::Render => {}
    }
    eprintln!("episodes: rendering {n} episodes, {total} frames");
    let frames = render_frames(lab, &episodes, &(0..n).collect::<Vec<_>>(), seed_base)?;
    std::fs::create_dir_all(cache).map_err(|e| e.to_string())?;
    std::fs::write(&file, &frames).map_err(|e| e.to_string())?;
    std::fs::write(&tag, signature).map_err(|e| e.to_string())?;
    Ok(EpisodeSet {
        episodes,
        frames,
        offsets,
    })
}

fn perceiver(lab: &Lab, model_path: &Path) -> Result<Perceiver, String> {
    lab.perceiver(model_path)
}

fn run_episodes(lab: &Lab, model_path: &Path, set: &EpisodeSet, config: PerceptionConfig) -> Result<ConfigRun, String> {
    let mut r = run_configs(lab, model_path, set, &[config])?;
    r.pop().ok_or_else(|| "no result".to_string())
}

/// Wall clock of the episodes (the care rules' night window applies), s after midnight.
const EPISODE_CLOCK_S: f32 = 2.0 * 3600.0;

/// One episode under one configuration.
#[derive(Clone)]
struct EpisodeRun {
    kind: &'static str,
    /// Played in the set's held-out arrangement (odd episodes), else the training one.
    held_out: bool,
    tally: Tally,
    /// The care engine's fall alarm after the resident reached the floor, s
    /// (the whole product path: perception, state filter, care rules).
    alarm_after_s: Option<f32>,
    /// |perceived − true| distance from the walking aid to the bed-side
    /// standing point, m, on every frame the aid was seen (audit B-26).
    aid_errors_m: Vec<f32>,
    /// The perceived resident state per frame.
    states: Vec<vigil_core::state::PersonState>,
    /// The true resident state per frame (None: no resident in the scene).
    truth: Vec<Option<vigil_core::state::PersonState>>,
    /// Every alert of the care engine, with the index of the frame that raised it.
    alerts: Vec<(usize, vigil_care::Alert)>,
    /// With the warm start on (`WalkerConfig::warm_start`): every frame
    /// whose walker fit took the warm path, beside the full search on the
    /// same region (`warm_frame`).
    warm: Vec<WarmFrame>,
    /// Frames with at least one walker fit (warm start on).
    fit_frames: usize,
    /// How many walker fits took each path (`Perceiver::walker_fit_paths`; warm start on).
    fit_paths: [(walker::FitPath, u32); 7],
    /// Per frame, the perceived people and how each was placed.
    people: Vec<Vec<leaf_retrain::Person>>,
    /// Per frame, the care engine's confirmed state after the frame.
    confirmed: Vec<Option<vigil_core::state::PersonState>>,
}

impl EpisodeRun {
    /// Per frame, what door_leaf scores of the perceived people.
    fn seen(&self) -> Vec<door_leaf::Seen> {
        self.people.iter().map(|f| leaf_retrain::seen(f)).collect()
    }
}

/// A frame whose walker fit took the warm path, against the full search on
/// the same region (the warm-start pre-registration's §3.4).
#[derive(Clone)]
struct WarmFrame {
    frame: usize,
    /// The two fits' centres apart (m), and their headings apart over a
    /// half turn and over a full turn (degrees); None where the full
    /// search found no pose.
    pose: Option<(f32, f32, f32)>,
    /// The walker estimator's choice (fit or centroid) given the warm fit,
    /// and given the full search's.
    source_warm: Option<WalkerSource>,
    source_full: Option<WalkerSource>,
}

/// This frame's warm fit, if `p` (warm start on) made one, against the full
/// search on its region. At most one region a frame is offered the warm
/// start (Amendment 1, point 2).
fn warm_frame(p: &Perceiver, frame: usize) -> Option<WarmFrame> {
    let single = p.walker_joined() == 1;
    let (r, fit, _) = p.walker_fits().iter().find(|f| f.2 == walker::FitPath::Warm)?;
    let full = p.walker_full_fit(r);
    let source = |f: Option<walker::WalkerFit>| p.walker_estimate(r, single, f).map(|e| e.source);
    Some(WarmFrame {
        frame,
        pose: full.map(|g| {
            (
                (fit.centre[0] - g.centre[0]).hypot(fit.centre[1] - g.centre[1]),
                warmstart::heading_difference_deg(fit.yaw, g.yaw),
                warmstart::heading_difference_full_turn_deg(fit.yaw, g.yaw),
            )
        }),
        source_warm: source(Some(*fit)),
        source_full: source(full),
    })
}

/// Every episode under one configuration.
#[derive(Clone)]
struct ConfigRun {
    outcomes: Vec<Outcome>,
    tally: Tally,
    episodes: Vec<EpisodeRun>,
}

/// The network, the ceiling camera's calibration and the room as every
/// episode's perceivers see them.
struct EpisodeScene {
    model: Model,
    info: ModelInfo,
    cam: CeilingCamera,
    room: RoomContext,
}

impl EpisodeScene {
    fn new(lab: &Lab, model_path: &Path) -> Result<Self, String> {
        Ok(Self {
            model: Model::load(model_path)?,
            info: ModelInfo::for_model(model_path)?,
            cam: lab.camera(0, Default::default())?,
            room: RoomContext::from_layout(&lab.layout, lab.stage.places.standing_at_bed, lab.stage.places.mattress_m),
        })
    }

    /// One product perceiver per configuration for episode `e`, with the room's exits.
    fn perceivers(&self, lab: &Lab, e: &Episode, configs: &[PerceptionConfig]) -> Vec<Perceiver> {
        let exits = room_exits(&e.layout, lab.stage.places.standing_at_bed);
        configs
            .iter()
            .map(|c| {
                let mut p = Perceiver::with_config(self.model.clone(), self.info.clone(), self.cam.calibration(), self.room.clone(), *c);
                p.set_exits(exits.clone());
                p
            })
            .collect()
    }
}

/// The walking aid's true distance from the bed-side standing point `stand`
/// in frame `f` (its first object is the walker), m.
fn true_aid_distance(f: &vigil_contract::WorldFrame, stand: [f32; 2]) -> Option<f32> {
    f.objects.first().map(|w| ((w.position[0] - stand[0]).powi(2) + (w.position[1] - stand[1]).powi(2)).sqrt())
}

/// Run every configuration over every episode, sharing one inference per
/// frame; the perceived state feeds the product's care engine (vigil-care,
/// default rules) whose fall alarm is timed against the true fall. A
/// configuration with the warm start on also has each warm fit compared
/// with the full search (`warm_frame`).
fn run_configs(
    lab: &Lab,
    model_path: &Path,
    set: &EpisodeSet,
    configs: &[PerceptionConfig],
) -> Result<Vec<ConfigRun>, String> {
    let scene = EpisodeScene::new(lab, model_path)?;
    let model = &scene.model;
    // One inference per frame, decoded and placed by each configuration's perceiver.
    let source = |k: usize, i: usize, ps: &mut [Perceiver]| -> Result<Vec<vigil_perception::FrameDetections>, String> {
        let o = (set.offsets[k] + i) * PX;
        let out = model.run(&set.frames[o..o + PX])?;
        Ok(ps.iter().map(|p| p.detections(&out)).collect())
    };
    run_configs_from(lab, &scene, &set.episodes, configs, &source)
}

/// `run_configs`'s body for any source of each frame's detections
/// (`source(episode, frame, perceivers)`: one per configuration, in
/// `configs` order): the network's (`run_configs`) or a detections cache
/// made from it (`n44_dev`). Each perceiver takes its detections through
/// `Perceiver::perceive_detections`, the second stage of `perceive_outputs`.
type DetectionSource<'a> = dyn Fn(usize, usize, &mut [Perceiver]) -> Result<Vec<vigil_perception::FrameDetections>, String> + Sync + 'a;

fn run_configs_from(lab: &Lab, scene: &EpisodeScene, episodes: &[Episode], configs: &[PerceptionConfig], source: &DetectionSource) -> Result<Vec<ConfigRun>, String> {
    let per_episode: Vec<Vec<(Outcome, EpisodeRun)>> = episodes
        .par_iter()
        .enumerate()
        .map(|(k, e)| {
            let mut cares: Vec<vigil_care::CareEngine> = configs
                .iter()
                .map(|_| vigil_care::CareEngine::new(vigil_care::CareConfig::part_e_registered()))
                .collect();
            let mut alarm_t: Vec<Option<f32>> = vec![None; configs.len()];
            let mut aid_err: Vec<Vec<f32>> = vec![Vec::new(); configs.len()];
            let mut raised: Vec<Vec<(usize, vigil_care::Alert)>> = vec![Vec::new(); configs.len()];
            let mut warm: Vec<Vec<WarmFrame>> = vec![Vec::new(); configs.len()];
            let mut fit_frames = vec![0usize; configs.len()];
            let stand = lab.stage.places.standing_at_bed;
            let mut ps = scene.perceivers(lab, e, configs);
            let mut states: Vec<Vec<(f32, vigil_core::state::PersonState)>> =
                vec![Vec::new(); configs.len()];
            let mut seen: Vec<Vec<Vec<leaf_retrain::Person>>> = vec![Vec::new(); configs.len()];
            let mut confirmed: Vec<Vec<Option<vigil_core::state::PersonState>>> = vec![Vec::new(); configs.len()];
            let mut truth = Vec::new();
            for (i, f) in e.frames.iter().enumerate() {
                let dets = source(k, i, &mut ps)?;
                if dets.len() != ps.len() {
                    return Err(format!("{}: frame {i}: {} detections for {} configurations", e.id, dets.len(), ps.len()));
                }
                for (c, (p, s)) in ps.iter_mut().zip(states.iter_mut()).enumerate() {
                    let frame = p.perceive_detections(f.t, &dets[c]);
                    let state = frame.resident_state;
                    seen[c].push(
                        frame
                            .people
                            .iter()
                            .zip(p.placed_by())
                            .map(|(q, by)| leaf_retrain::Person {
                                track: q.track_id,
                                resident: q.role == vigil_core::state::Role::Resident,
                                posture: q.posture,
                                position: q.position,
                                placed: *by,
                                first_position: p.track_first_position(q.track_id),
                            })
                            .collect(),
                    );
                    s.push((f.t, state));
                    let alerts = cares[c].observe(&vigil_care::Observation {
                        t: vigil_care::MonoS::from_f32(f.t),
                        clock_s: EPISODE_CLOCK_S + f.t,
                        state,
                        aid_distance_m: p.aid_distance_m(),
                        aid_distance_bound_m: p.aid_distance_bound_m(),
                    });
                    if let (Some(seen), Some(truth)) = (p.aid_distance_m(), true_aid_distance(f, stand)) {
                        aid_err[c].push((seen - truth).abs());
                    }
                    let after_fall = e.fall_t.is_some_and(|ft| f.t >= ft);
                    if alarm_t[c].is_none()
                        && after_fall
                        && alerts.iter().any(|a| a.kind == vigil_core::care::EventKind::Fall)
                    {
                        alarm_t[c] = Some(f.t);
                    }
                    raised[c].extend(alerts.into_iter().map(|a| (i, a)));
                    confirmed[c].push(cares[c].confirmed_state());
                    if configs[c].walker.warm_start {
                        fit_frames[c] += usize::from(!p.walker_fits().is_empty());
                        warm[c].extend(warm_frame(p, i));
                    }
                }
                truth.push((
                    f.t,
                    f.people
                        .iter()
                        .find(|p| p.role == vigil_core::state::Role::Resident)
                        .map(|p| p.truth_state),
                ));
            }
            Ok((0..configs.len())
                .map(|c| {
                    let s = &states[c];
                    (
                        fall::score(s, e.fall_t),
                        EpisodeRun {
                            kind: e.kind,
                            held_out: k % 2 == 1,
                            tally: validation::score(s, &truth, e.fall_t),
                            alarm_after_s: alarm_t[c].zip(e.fall_t).map(|(a, ft)| a - ft),
                            aid_errors_m: std::mem::take(&mut aid_err[c]),
                            states: s.iter().map(|(_, st)| *st).collect(),
                            truth: truth.iter().map(|(_, st)| *st).collect(),
                            alerts: std::mem::take(&mut raised[c]),
                            warm: std::mem::take(&mut warm[c]),
                            fit_frames: fit_frames[c],
                            fit_paths: ps[c].walker_fit_paths(),
                            people: std::mem::take(&mut seen[c]),
                            confirmed: std::mem::take(&mut confirmed[c]),
                        },
                    )
                })
                .collect())
        })
        .collect::<Result<_, String>>()?;
    Ok((0..configs.len())
        .map(|c| {
            let mut tally = Tally::default();
            let mut episodes = Vec::new();
            let outcomes = per_episode
                .iter()
                .map(|ep| {
                    tally.add(&ep[c].1.tally);
                    episodes.push(ep[c].1.clone());
                    ep[c].0.clone()
                })
                .collect();
            ConfigRun {
                outcomes,
                tally,
                episodes,
            }
        })
        .collect())
}

/// Latency of the whole product call (`Perceiver::perceive_timed`: inference,
/// decoding, tracking, state filter) on one thread, frame after frame as
/// the room node runs it, over the first `n` frames of the set, under `config`.
fn product_latency(lab: &Lab, model_path: &Path, set: &EpisodeSet, n: usize, config: PerceptionConfig) -> Result<Vec<f32>, String> {
    let mut out = Vec::new();
    for (k, e) in set.episodes.iter().enumerate() {
        let mut p = lab.perceiver_with(model_path, config)?;
        for (i, f) in e.frames.iter().enumerate() {
            if out.len() >= n {
                return Ok(out);
            }
            let o = (set.offsets[k] + i) * PX;
            let (_, latency_ms) = p.perceive_timed(&IrFrame {
                t: f.t,
                pixels: &set.frames[o..o + PX],
            })?;
            out.push(latency_ms);
        }
    }
    Ok(out)
}

/// Where the validation rounds are: document prefix (docs/results/<prefix>_round<n>.md)
/// and the directory of their JSON (<dir>/<prefix>_round<n>.json; v1's round 1
/// is perception/models/perception_validation.json). Set once from the arguments.
static ROUNDS: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();

/// Whether `--rounds` was given, so the page prints the validation rounds.
fn rounds_given() -> bool {
    ROUNDS.get().is_some()
}

fn rounds_where() -> (String, String) {
    ROUNDS
        .get()
        .cloned()
        .unwrap_or_else(|| ("perception_validation".into(), "perception/models".into()))
}

/// The validation round documents that exist, in round order (repository-relative).
fn round_docs() -> Vec<String> {
    let (prefix, _) = rounds_where();
    (1..=99)
        .map(|n| format!("docs/results/{prefix}_round{n}.md"))
        .take_while(|p| Path::new("..").join(p).exists())
        .collect()
}

/// One line per validation round, computed from its JSON (audit E-22): the
/// candidate's cost under the declared objective and the best single change.
fn round_summaries() -> Vec<String> {
    let (prefix, dir) = rounds_where();
    let json = |n: usize| {
        let p = if n == 1 && prefix == "perception_validation" {
            "../perception/models/perception_validation.json".to_string()
        } else {
            format!("../{dir}/{prefix}_round{n}.json")
        };
        std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).map(|v| (p, v))
    };
    let cost = |c: &serde_json::Value| -> Option<i64> {
        let g = |k: &str| c[k].as_i64();
        Some(10 * (g("falls")? - g("fallsDetected")?) + 3 * (g("trueBedExits")? - g("bedExitsDetected")?) + g("falseFalls")? + g("falseBedExits")? + g("falseWithoutAid")?)
    };
    round_docs()
        .iter()
        .enumerate()
        .filter_map(|(i, doc)| {
            let (src, v) = json(i + 1)?;
            let rows = v.as_array()?;
            let cand = rows.iter().find(|c| c["configuration"].as_str().is_some_and(|n| n.starts_with("candidate")))?;
            let c0 = cost(cand)?;
            let best = rows
                .iter()
                .filter(|c| !std::ptr::eq(*c, cand))
                .filter_map(|c| Some((cost(c)?, c["configuration"].as_str()?.to_string())))
                .min_by_key(|(k, _)| *k)?;
            Some(format!(
                "{doc} ({src}): candidate cost {c0}; best single change '{}' at {}{}",
                best.1,
                best.0,
                if best.0 < c0 { ", kept" } else { ", no single change is cheaper" }
            ))
        })
        .collect()
}

/// Frames timed on the product path for the latency headline.
const PRODUCT_LATENCY_FRAMES: usize = 600;
/// PLAN §4.5 [design]: 10 frames a second, at most 100 ms per frame.
const BUDGET_10HZ_MS: f32 = 100.0;
/// PLAN §3 [design]: walking-aid distance error at most 0.1 m.
const AID_TARGET_M: f32 = 0.1;

fn git(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The commit this run is at and whether tracked files differ from it, for
/// the provenance lines ("at commit X", "... with uncommitted changes").
fn checkout() -> (String, bool) {
    (
        git(&["rev-parse", "--short", "HEAD"]).unwrap_or_else(|| "unknown".into()),
        git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|o| !o.is_empty()),
    )
}

/// `command` at commit X[ with uncommitted changes]: how a page was made. The command as a
/// record keeps it (vigil-provenance): the program's file name, tree-relative paths, the last
/// component of a path outside the tree, never a machine's folders.
fn made_by(commit: &str, dirty: bool) -> String {
    format!(
        "`{}` at commit {commit}{}",
        vigil_provenance::recorded_command(std::env::args()),
        if dirty { " with uncommitted changes" } else { "" }
    )
}

fn file_sha256(p: &Path) -> String {
    use sha2::Digest;
    std::fs::read(p)
        .map(|b| format!("{:x}", sha2::Sha256::digest(&b)))
        .unwrap_or_else(|_| "missing".into())
}

/// The product-path section: provenance, latency against the budget, the
/// care engine's fall alarms, and every episode score split by furniture
/// arrangement (audit E-03, E-05, E-06, E-09, E-11). Numbers are tagged
/// [measured], [design], [scripted] or [truth].
fn product_markdown(runs: &[(String, Vec<EpisodeRun>)], latency: &[f32], info: &ModelInfo, a: &Args) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "\n## On the product path\n");
    let (commit, dirty) = checkout();
    let _ = writeln!(s, "Provenance: {}; model `{}` sha256 {}; dataset.json sha256 {}.\n",
        made_by(&commit, dirty),
        info.name, info.sha256, file_sha256(&a.data.join("dataset.json")));
    let over = |b: f32| latency.iter().filter(|&&x| x > b).count() as f32 / latency.len().max(1) as f32;
    let _ = writeln!(s, "### Latency [measured]\n");
    let _ = writeln!(s, "`Perceiver::perceive` (inference, decoding, tracking, state filter) on one thread, {} consecutive episode frames, {} (load average {} when done):\n", latency.len(), cpu_name(), load_average());
    let _ = writeln!(s, "| p50 (ms) | p95 (ms) | max (ms) | over the 10 Hz budget of {BUDGET_10HZ_MS:.0} ms [design] | over the 5 Hz period of {:.0} ms |", 1000.0 / RATE_HZ);
    let _ = writeln!(s, "|---|---|---|---|---|");
    let _ = writeln!(s, "| {:.1} | {:.1} | {:.1} | {:.1} % | {:.1} % |\n",
        percentile(latency, 0.5), percentile(latency, 0.95), percentile(latency, 1.0),
        100.0 * over(BUDGET_10HZ_MS), 100.0 * over(1000.0 / RATE_HZ));
    let _ = writeln!(s, "The room node analyses {RATE_HZ} frames a second [design]; PLAN §4.5 plans 10. Measured on the host CPU, not the room node's (no ARM or NPU measurement exists yet).\n");
    let _ = writeln!(s, "### Fall alarm through the care engine [measured]\n");
    let _ = writeln!(s, "The perceived state goes, frame by frame, into the product's care engine (vigil-care, default rules) as on the room node; the time is from the resident reaching the floor [truth] to the engine's fall alarm. The falls themselves are scripted episodes [scripted]; with tracked bodies the figure moves into the floor pose through vigil-body's pose tracker.\n");
    let _ = writeln!(s, "| Variant | falls | alarms | median (s) | max (s) |");
    let _ = writeln!(s, "|---|---|---|---|---|");
    for (name, eps) in runs {
        let falls: Vec<&EpisodeRun> = eps.iter().filter(|e| e.tally.falls > 0).collect();
        let t: Vec<f32> = falls.iter().filter_map(|e| e.alarm_after_s).collect();
        let _ = writeln!(s, "| {name} | {} | {} | {:.2} | {:.2} |", falls.len(), t.len(), percentile(&t, 0.5), percentile(&t, 1.0));
    }
    let _ = writeln!(s, "\n### Walking-aid distance [measured]\n");
    let _ = writeln!(s, "The care rules use the aid's distance to the bed-side standing point. Error of the perceived distance against the truth on every episode frame the aid was seen; PLAN §3 targets ≤ {AID_TARGET_M} m [design].\n");
    let _ = writeln!(s, "| Variant | frames | median (m) | p95 (m) | max (m) | within target |");
    let _ = writeln!(s, "|---|---|---|---|---|---|");
    for (name, eps) in runs {
        let e: Vec<f32> = eps.iter().flat_map(|x| x.aid_errors_m.iter().copied()).collect();
        let within = e.iter().filter(|&&x| x <= AID_TARGET_M).count() as f32 / e.len().max(1) as f32;
        let _ = writeln!(s, "| {name} | {} | {:.3} | {:.3} | {:.3} | {:.1} % |", e.len(), percentile(&e, 0.5), percentile(&e, 0.95), percentile(&e, 1.0), 100.0 * within);
    }
    let _ = writeln!(s, "\n### By furniture arrangement [measured]\n");
    let _ = writeln!(s, "Even episodes play in the training arrangement (the one training jitters), odd ones in the set's held-out arrangement.\n");
    let _ = writeln!(s, "| Variant | arrangement | episodes | falls detected | bed exits detected | false falls | false bed exits | false 'without aid' | state agreement |");
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|");
    for (name, eps) in runs {
        for (held, label) in [(false, "training"), (true, "held-out")] {
            let mut t = Tally::default();
            let mut n = 0;
            for e in eps.iter().filter(|e| e.held_out == held) {
                t.add(&e.tally);
                n += 1;
            }
            let _ = writeln!(s, "| {name} | {label} | {n} | {}/{} | {}/{} | {} | {} | {} | {:.3} |",
                t.falls_detected, t.falls, t.exits_detected, t.true_exits, t.false_falls, t.false_exits, t.false_without_aid, t.agreement());
        }
    }
    let kinds: BTreeMap<&str, (Tally, usize)> = runs.last().map(|(_, eps)| {
        eps.iter().fold(BTreeMap::new(), |mut m, e| {
            let entry = m.entry(e.kind).or_insert((Tally::default(), 0));
            entry.0.add(&e.tally);
            entry.1 += 1;
            m
        })
    }).unwrap_or_default();
    if let Some((name, _)) = runs.last() {
        let _ = writeln!(s, "\nBy episode kind ({name}):\n");
        let _ = writeln!(s, "| kind | episodes | falls detected | bed exits detected | false events | state agreement |");
        let _ = writeln!(s, "|---|---|---|---|---|---|");
        for (k, (t, n)) in &kinds {
            let _ = writeln!(s, "| {k} | {n} | {}/{} | {}/{} | {} | {:.3} |", t.falls_detected, t.falls, t.exits_detected, t.true_exits, t.false_events(), t.agreement());
        }
    }
    s
}

fn percentile(v: &[f32], q: f32) -> f32 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    if s.is_empty() {
        return f32::NAN;
    }
    s[((q * s.len() as f32).ceil() as usize).clamp(1, s.len()) - 1]
}

fn load_average() -> String {
    std::fs::read_to_string("/proc/loadavg")
        .map(|s| s.split_whitespace().take(3).collect::<Vec<_>>().join(" "))
        .unwrap_or_else(|_| "unknown".into())
}

/// Ablations on the validation episodes: the table the defaults are chosen from.
fn validate(
    lab: &Lab,
    model_path: &Path,
    set: &EpisodeSet,
    data: &Path,
    cache: &Path,
    out_md: &Path,
    out_json: &Path,
) -> Result<(), String> {
    let ab = validation::ablations();
    let configs: Vec<PerceptionConfig> = ab.iter().map(|(_, c)| *c).collect();
    let results = run_configs(lab, model_path, set, &configs)?;
    let mut s = String::new();
    let kinds: BTreeMap<&str, usize> = set.episodes.iter().fold(BTreeMap::new(), |mut m, e| {
        *m.entry(e.kind).or_default() += 1;
        m
    });
    let _ = writeln!(s, "# Perception post-processing: validation\n");
    let _ = writeln!(s, "Generated by `vigil_perception_eval --validate`. Model: {}. Validation episodes only ({} episodes: {}; seeds from 5000, never used for testing), rendered at {RATE_HZ} Hz. Each row changes one rule of the candidate configuration; the last turns every rule off.\n", model_path.display(), set.episodes.len(), kinds.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", "));
    let _ = writeln!(s, "| configuration | cost | state agreement | falls detected | median time to detect (s) | false falls | bed exits detected | false bed exits | false 'without aid' | false events |");
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|");
    let mut json = Vec::new();
    for ((name, _), run) in ab.iter().zip(&results) {
        let t = &run.tally;
        let _ = writeln!(
            s,
            "| {name} | {} | {:.3} | {}/{} | {:.2} | {} | {}/{} | {} | {} | {} |",
            t.cost(),
            t.agreement(),
            t.falls_detected,
            t.falls,
            t.median_ttd_s(),
            t.false_falls,
            t.exits_detected,
            t.true_exits,
            t.false_exits,
            t.false_without_aid,
            t.false_events()
        );
        json.push(serde_json::json!({
            "configuration": name, "cost": t.cost(), "stateAgreement": t.agreement(), "falls": t.falls, "fallsDetected": t.falls_detected,
            "medianTimeToDetectS": t.median_ttd_s(), "falseFalls": t.false_falls, "trueBedExits": t.true_exits,
            "bedExitsDetected": t.exits_detected, "falseBedExits": t.false_exits, "falseWithoutAid": t.false_without_aid,
        }));
    }
    let (commit, dirty) = checkout();
    let _ = writeln!(
        s,
        "\nProvenance: {}; model `{}` sha256 {}; episode frames sha256 {}; dataset.json sha256 {}.",
        made_by(&commit, dirty),
        model_path.display(),
        file_sha256(model_path),
        file_sha256(&cache.join("frames.u8")),
        file_sha256(&data.join("dataset.json"))
    );
    for (p, body) in [
        (out_md, s.clone()),
        (
            out_json,
            serde_json::to_string_pretty(&json).map_err(|e| e.to_string())?,
        ),
    ] {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(p, body).map_err(|e| e.to_string())?;
    }
    print!("{s}");
    Ok(())
}

/// The published event scores of one variant, as the published file states
/// them (web/public/perception/report.json for the test episodes, a
/// validation round's JSON for the validation episodes).
#[derive(Clone, Debug)]
struct PublishedScores {
    source: String,
    falls: u32,
    falls_detected: u32,
    false_falls: u32,
    median_ttd_s: f32,
    true_exits: u32,
    exits_detected: u32,
    false_exits: u32,
    false_without_aid: u32,
    agreement: f32,
    /// Decimals the file rounds the state agreement to (None: full precision).
    agreement_decimals: Option<i32>,
}

/// Every variant's published scores in `path`, by variant name.
fn published_scores(path: &Path, last_variant: &str) -> Result<BTreeMap<String, PublishedScores>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let source = path.display().to_string();
    let u = |o: &serde_json::Value, k: &str| -> Result<u32, String> {
        o[k].as_u64().map(|x| x as u32).ok_or(format!("{source}: no {k}"))
    };
    let f = |o: &serde_json::Value, k: &str| -> Result<f32, String> {
        o[k].as_f64().map(|x| x as f32).ok_or(format!("{source}: no {k}"))
    };
    let mut out = BTreeMap::new();
    if let Some(rows) = v.as_array() {
        // A validation round: its candidate is the last model's configuration.
        let c = rows
            .iter()
            .find(|c| c["configuration"].as_str().is_some_and(|n| n.starts_with("candidate")))
            .ok_or(format!("{source}: no candidate row"))?;
        out.insert(
            last_variant.to_string(),
            PublishedScores {
                source: source.clone(),
                falls: u(c, "falls")?,
                falls_detected: u(c, "fallsDetected")?,
                false_falls: u(c, "falseFalls")?,
                median_ttd_s: f(c, "medianTimeToDetectS")?,
                true_exits: u(c, "trueBedExits")?,
                exits_detected: u(c, "bedExitsDetected")?,
                false_exits: u(c, "falseBedExits")?,
                false_without_aid: u(c, "falseWithoutAid")?,
                agreement: f(c, "stateAgreement")?,
                agreement_decimals: None,
            },
        );
        return Ok(out);
    }
    // The site's report: falls and events per variant, agreement to 3 decimals (sync_web.py).
    let list = |k: &str| v[k].as_array().cloned().ok_or(format!("{source}: no {k}"));
    let events = list("events")?;
    for fl in list("falls")? {
        let name = fl["variant"].as_str().ok_or(format!("{source}: a falls row has no variant"))?;
        let ev = events
            .iter()
            .find(|e| e["variant"].as_str() == Some(name))
            .ok_or(format!("{source}: no events for {name}"))?;
        out.insert(
            name.to_string(),
            PublishedScores {
                source: source.clone(),
                falls: u(&fl, "falls")?,
                falls_detected: u(&fl, "detected")?,
                false_falls: u(&fl, "falseAlarms")?,
                median_ttd_s: f(&fl, "medianTimeToDetectS")?,
                true_exits: u(ev, "trueBedExits")?,
                exits_detected: u(ev, "bedExitsDetected")?,
                false_exits: u(ev, "falseBedExits")?,
                false_without_aid: u(ev, "falseWithoutAid")?,
                agreement: f(ev, "stateAgreement")?,
                agreement_decimals: Some(3),
            },
        );
    }
    Ok(out)
}

/// The fields in which a re-run differs from the published scores (empty: reproduced).
fn mismatches(t: &Tally, p: &PublishedScores) -> Vec<String> {
    let mut m = Vec::new();
    let mut eq = |name: &str, a: u32, b: u32| {
        if a != b {
            m.push(format!("{name} {a} (published {b})"));
        }
    };
    eq("falls", t.falls, p.falls);
    eq("falls detected", t.falls_detected, p.falls_detected);
    eq("false falls", t.false_falls, p.false_falls);
    eq("true bed exits", t.true_exits, p.true_exits);
    eq("bed exits detected", t.exits_detected, p.exits_detected);
    eq("false bed exits", t.false_exits, p.false_exits);
    eq("false 'without aid'", t.false_without_aid, p.false_without_aid);
    if (t.median_ttd_s() - p.median_ttd_s).abs() > 1e-3 {
        m.push(format!(
            "median time to detect {:.3} s (published {:.3} s)",
            t.median_ttd_s(),
            p.median_ttd_s
        ));
    }
    let agree = match p.agreement_decimals {
        Some(d) => {
            let k = 10f32.powi(d);
            (t.agreement() * k).round() == (p.agreement * k).round()
        }
        None => (t.agreement() - p.agreement).abs() < 1e-6,
    };
    if !agree {
        m.push(format!("state agreement {:.4} (published {})", t.agreement(), p.agreement));
    }
    m
}

/// What changed in one episode's tally between two configurations.
fn tally_changes(a: &Tally, b: &Tally) -> Vec<String> {
    let mut v = Vec::new();
    let mut d = |name: &str, x: u32, y: u32| {
        if x != y {
            v.push(format!("{name} {x} → {y}"));
        }
    };
    d("falls detected", a.falls_detected, b.falls_detected);
    d("false falls", a.false_falls, b.false_falls);
    d("bed exits detected", a.exits_detected, b.exits_detected);
    d("false bed exits", a.false_exits, b.false_exits);
    d("false 'without aid'", a.false_without_aid, b.false_without_aid);
    if a.time_to_detect_s != b.time_to_detect_s {
        v.push(format!("time to detect {:?} → {:?} s", a.time_to_detect_s, b.time_to_detect_s));
    }
    if a.agree != b.agree {
        v.push(format!("frames = truth {} → {} of {}", a.agree, b.agree, a.frames));
    }
    v
}

/// One configuration's row in the on/off table.
fn on_off_row(name: &str, label: &str, r: &ConfigRun) -> (String, serde_json::Value) {
    let t = &r.tally;
    let falls = r.episodes.iter().filter(|e| e.tally.falls > 0).count();
    let al: Vec<f32> = r.episodes.iter().filter_map(|e| e.alarm_after_s).collect();
    let row = format!(
        "| {name} | {label} | {}/{} | {:.2} | {} | {}/{} | {} | {} | {} | {:.3} ({} of {}) | {}/{falls} alarms, {:.2} / {:.2} |",
        t.falls_detected,
        t.falls,
        t.median_ttd_s(),
        t.false_falls,
        t.exits_detected,
        t.true_exits,
        t.false_exits,
        t.false_without_aid,
        t.false_events(),
        t.agreement(),
        t.agree,
        t.frames,
        al.len(),
        percentile(&al, 0.5),
        percentile(&al, 1.0)
    );
    let json = serde_json::json!({
        "falls": t.falls, "fallsDetected": t.falls_detected, "medianTimeToDetectS": t.median_ttd_s(),
        "falseFalls": t.false_falls, "trueBedExits": t.true_exits, "bedExitsDetected": t.exits_detected,
        "falseBedExits": t.false_exits, "falseWithoutAid": t.false_without_aid, "falseEvents": t.false_events(),
        "stateAgreement": t.agreement(), "stateFrames": t.frames, "stateAgree": t.agree,
        "fallEpisodes": falls, "fallAlarms": al.len(),
        "alarmAfterFallMedianS": percentile(&al, 0.5), "alarmAfterFallMaxS": percentile(&al, 1.0),
    });
    (row, json)
}

/// The floor-exit rules (StateConfig::floor_exit, commit dc0778b) came after
/// validation round 6, designed on the care-home nights. Score the set's
/// episodes with them off (the published configuration) and on (the deployed
/// perceiver), one inference per frame shared by both, for every model,
/// beside the published numbers. It discloses; it chooses nothing.
fn floor_exit_on_off(lab: &Lab, a: &Args, set: &EpisodeSet, seed_base: u64, cache: &Path) -> Result<(), String> {
    own_outputs(a, "--floor-exit-on-off")?;
    let on = PerceptionConfig::default();
    if !on.state.floor_exit {
        return Err("the defaults have the floor-exit rules off: nothing to compare".into());
    }
    let mut off = on;
    off.state.floor_exit = false;
    let src = cached_frames(lab, a, set, seed_base, cache, "--floor-exit-on-off")?;
    let last = a.models.last().map(|m| variant_name(m)).ok_or("--models")?;
    let published = match &a.published {
        Some(p) => published_scores(p, &last)?,
        None => BTreeMap::new(),
    };
    let set_name = if a.set == "val" { "validation" } else { "test" };
    let kinds: BTreeMap<&str, usize> = set.episodes.iter().fold(BTreeMap::new(), |mut m, e| {
        *m.entry(e.kind).or_default() += 1;
        m
    });
    let frames: usize = set.episodes.iter().map(|e| e.frames.len()).sum();
    let mut s = String::new();
    let _ = writeln!(s, "# Floor-exit rules off and on: the {set_name} episodes\n");
    let _ = writeln!(s, "Generated by `vigil_perception_eval --floor-exit-on-off` (provenance at the end).\n");
    let _ = writeln!(
        s,
        "**Disclosure.** The floor-exit rules (vigil-perception `StateConfig::floor_exit`: the identity gate, the floor hold and the rise-time exit rule) were added on 2026-11-13 in commit dc0778b, after validation round 6, to stop a fallen resident being read as walking when a carer came to them on a care-home night. They were designed on the care-home nights and were not chosen on validation episodes. This page scores the same {} {set_name} episodes ({}; seeds from {seed_base}) with the rules off, the configuration the published scores were measured with, and on, the perceiver now deployed. Both share one network inference per frame, so they see the same frames and the same network outputs; only the state filter and the identity rules differ. It reports and chooses nothing: whether validation keeps the rules is for the validation round at the same commit (`--validate`, every single change against the current defaults) to say.\n",
        set.episodes.len(),
        kinds.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ")
    );
    let _ = writeln!(s, "{}", src.paragraph());
    let _ = writeln!(s, "{}", on_off_header("variant"));
    let mut lines = Vec::new();
    let mut json = Vec::new();
    for m in &a.models {
        let name = variant_name(m);
        let info = ModelInfo::for_model(m)?;
        eprintln!("{name}: {} {set_name} episodes, floor-exit rules off and on", set.episodes.len());
        let runs = run_configs(lab, m, set, &[off, on])?;
        let (r_off, r_on) = (&runs[0], &runs[1]);
        let pubd = published.get(&name);
        if let Some(p) = pubd {
            let agreement = match p.agreement_decimals {
                Some(d) => format!("{:.*}", d as usize, p.agreement),
                None => format!("{:.3}", p.agreement),
            };
            let _ = writeln!(
                s,
                "| {name} | published ({}) | {}/{} | {:.2} | {} | {}/{} | {} | {} | {} | {agreement} | |",
                p.source,
                p.falls_detected,
                p.falls,
                p.median_ttd_s,
                p.false_falls,
                p.exits_detected,
                p.true_exits,
                p.false_exits,
                p.false_without_aid,
                p.false_falls + p.false_exits + p.false_without_aid
            );
            let mm = mismatches(&r_off.tally, p);
            lines.push(if mm.is_empty() {
                format!("Check, {name}: the 'rules off' run reproduces every published number above.")
            } else {
                format!("Check, {name}: the 'rules off' run differs from the published numbers in {}.", mm.join(", "))
            });
        }
        let (row_off, json_off) = on_off_row(&name, "floor-exit rules off (the published configuration, re-run)", r_off);
        let (row_on, json_on) = on_off_row(&name, "floor-exit rules on (deployed)", r_on);
        let _ = writeln!(s, "{row_off}\n{row_on}");
        // Frame by frame: where the two disagree and which is right; where the
        // rules hold a floor state while the resident is truly up and the
        // rules-off reading says so (a rise held back), with each such run's
        // length; and where they read the other floor state than the true one
        // while the rules-off reading is right (a floor misread).
        let (mut differ, mut on_right, mut off_right, mut both_wrong, mut scored) = (0u32, 0u32, 0u32, 0u32, 0u32);
        let mut misread = 0u32;
        let mut changed = Vec::new();
        let floor = |s: vigil_core::state::PersonState| {
            matches!(s, vigil_core::state::PersonState::LyingOnFloor | vigil_core::state::PersonState::SittingOnFloor)
        };
        let (mut held_frames, mut held_runs, mut held_longest) = (0u32, 0u32, 0u32);
        let mut held_by_kind: BTreeMap<&str, u32> = BTreeMap::new();
        // Where 'off' is right and 'on' wrong: what 'on' read against the truth, frames.
        let mut off_right_reads: BTreeMap<String, u32> = BTreeMap::new();
        let mut lost_by_kind: BTreeMap<&str, i64> = BTreeMap::new();
        for (k, (eo, en)) in r_off.episodes.iter().zip(&r_on.episodes).enumerate() {
            let mut run = 0u32;
            for ((so, sn), tr) in eo.states.iter().zip(&en.states).zip(&eo.truth) {
                let Some(tr) = tr else { continue };
                scored += 1;
                if so != sn {
                    differ += 1;
                    match (sn == tr, so == tr) {
                        (true, false) => on_right += 1,
                        (false, true) => {
                            off_right += 1;
                            misread += u32::from(floor(*sn) && floor(*tr));
                            *off_right_reads.entry(format!("{sn:?} for {tr:?}")).or_default() += 1;
                        }
                        _ => both_wrong += 1,
                    }
                }
                let held = floor(*sn) && !floor(*tr) && !floor(*so) && so == tr;
                if held {
                    held_frames += 1;
                    *held_by_kind.entry(eo.kind).or_default() += 1;
                    if run == 0 {
                        held_runs += 1;
                    }
                    run += 1;
                    held_longest = held_longest.max(run);
                } else {
                    run = 0;
                }
            }
            *lost_by_kind.entry(eo.kind).or_default() += eo.tally.agree as i64 - en.tally.agree as i64;
            let c = tally_changes(&eo.tally, &en.tally);
            if !c.is_empty() {
                let arrangement = if eo.held_out { "held-out arrangement" } else { "training arrangement" };
                changed.push((format!("{} ({}, {arrangement})", set.episodes[k].id, eo.kind), c));
            }
        }
        lines.push(format!("{name}: the resident state differs between off and on on {differ} of {scored} scored frames; 'on' is right where 'off' is wrong on {on_right}, 'off' is right where 'on' is wrong on {off_right}, both are wrong on {both_wrong}."));
        lines.push(format!(
            "{name}: with the rules on, a floor state is held while the resident is truly up (and the rules-off reading is right) on {held_frames} frames in {held_runs} run(s), the longest {:.1} s; by episode kind {:?}. It reads the other floor state than the true one (and the rules-off reading is right) on {misread} frames. Frames read right, off minus on, by kind: {:?}. Where 'off' is right and 'on' wrong, 'on' read: {:?}.",
            held_longest as f32 / RATE_HZ,
            held_by_kind,
            lost_by_kind,
            off_right_reads
        ));
        lines.push(if changed.is_empty() {
            format!("{name}: no episode's event or state score changes.")
        } else {
            format!(
                "{name}: episodes whose event or state score changes, off → on: {}.",
                changed.iter().map(|(e, c)| format!("{e}: {}", c.join(", "))).collect::<Vec<_>>().join("; ")
            )
        });
        json.push(serde_json::json!({
            "variant": name, "model": info.name, "modelSha256": info.sha256,
            "published": pubd.map(|p| serde_json::json!({
                "source": p.source, "falls": p.falls, "fallsDetected": p.falls_detected, "falseFalls": p.false_falls,
                "medianTimeToDetectS": p.median_ttd_s, "trueBedExits": p.true_exits, "bedExitsDetected": p.exits_detected,
                "falseBedExits": p.false_exits, "falseWithoutAid": p.false_without_aid, "stateAgreement": p.agreement,
            })),
            "reproduced": pubd.map(|p| mismatches(&r_off.tally, p).is_empty()),
            "off": json_off, "on": json_on,
            "framesScored": scored, "framesDiffer": differ,
            "floorHeld": { "frames": held_frames, "runs": held_runs, "longestS": held_longest as f32 / RATE_HZ, "byKind": held_by_kind },
            "floorMisread": { "frames": misread },
            "agreeLostByKind": lost_by_kind,
            "offRightReads": off_right_reads,
            "onRightOffWrong": on_right, "offRightOnWrong": off_right, "bothWrong": both_wrong,
            "episodesChanged": changed.iter().map(|(e, c)| serde_json::json!({ "episode": e, "changes": c })).collect::<Vec<_>>(),
        }));
    }
    let _ = writeln!(s);
    for l in &lines {
        let _ = writeln!(s, "- {l}");
    }
    let _ = writeln!(s, "\nA fall is detected if the floor state starts within 30 s after the resident reaches the floor; bed exits match within ±{} s; the last column is the product's fall alarm (vigil-care, default rules) after the true fall. Even episodes play in the training arrangement, odd ones in the set's held-out arrangement.\n", validation::EXIT_MATCH_S);
    let _ = writeln!(s, "Configurations: off `{off:?}`; on `{on:?}`.\n");
    let _ = writeln!(s, "{}", src.provenance(a, &a.models, set));
    let body = serde_json::json!({
        "set": a.set, "episodes": set.episodes.len(), "frames": frames, "seedBase": seed_base,
        "commit": src.commit, "uncommittedChanges": src.dirty,
        "frameSource": src.json(),
        "configurations": { "off": format!("{off:?}"), "on": format!("{on:?}") },
        "variants": json,
    });
    write_page(a, &s, &body)
}

/// A mode that writes its own files refuses to write over the main report's.
fn own_outputs(a: &Args, mode: &str) -> Result<(), String> {
    for p in [&a.out_md, &a.out_json] {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if ["perception.", "perception_v2.", "perception_eval"].iter().any(|x| name.starts_with(x)) {
            return Err(format!("{mode} writes its own files, not {}", p.display()));
        }
    }
    Ok(())
}

/// Where a mode's cached frames come from (`cached_frames`).
struct FrameSource {
    rendered_at: String,
    commit: String,
    dirty: bool,
    check: CacheCheck,
    sha256: String,
}

/// The frames of a mode that scores cached frames only (`mode`, its flag):
/// where they were rendered (--frames-rendered-at), checked against this
/// commit's renderer before anything is scored.
fn cached_frames(lab: &Lab, a: &Args, set: &EpisodeSet, seed_base: u64, cache: &Path, mode: &str) -> Result<FrameSource, String> {
    let rendered_at = a
        .frames_rendered_at
        .clone()
        .ok_or(format!("{mode} scores cached frames: --frames-rendered-at COMMIT, the commit they were rendered at"))?;
    let (commit, dirty) = checkout();
    let check = check_cache(lab, set, seed_base)?;
    if let Some((ep, i)) = &check.first_difference {
        return Err(format!("the cached frames differ from this commit's render ({ep}, frame {i}): render the set again"));
    }
    Ok(FrameSource { rendered_at, commit, dirty, check, sha256: file_sha256(&cache.join("frames.u8")) })
}

impl FrameSource {
    /// The page's paragraph on its frames.
    fn paragraph(&self) -> String {
        format!(
            "**Frames.** Rendered at commit {} and cached (frames.u8 sha256 {}); the first episode of each kind ({}; {} frames) rendered again at commit {}{}: byte-identical.\n",
            self.rendered_at,
            self.sha256,
            self.check.episodes.join(", "),
            self.check.frames,
            self.commit,
            if self.dirty { " with uncommitted changes" } else { "" }
        )
    }

    /// The page's provenance line, `models` the models it scored.
    fn provenance(&self, a: &Args, models: &[PathBuf], set: &EpisodeSet) -> String {
        format!(
            "Provenance: {}; {}; {} episodes, {} frames, rendered at commit {} and cached, episode frames sha256 {}; dataset.json sha256 {}; {} (load average {} when done).",
            made_by(&self.commit, self.dirty),
            models.iter().map(|m| format!("model `{}` sha256 {}", m.display(), file_sha256(m))).collect::<Vec<_>>().join(", "),
            set.episodes.len(),
            set.episodes.iter().map(|e| e.frames.len()).sum::<usize>(),
            self.rendered_at,
            self.sha256,
            file_sha256(&a.data.join("dataset.json")),
            cpu_name(),
            load_average()
        )
    }

    fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "renderedAt": self.rendered_at, "sha256": self.sha256,
            "checkedAt": self.commit, "checkedEpisodes": self.check.episodes, "checkedFrames": self.check.frames, "identical": true,
        })
    }
}

/// The on/off table's header, its first column `first`.
fn on_off_header(first: &str) -> String {
    format!("| {first} | configuration | falls detected | median time to detect (s) | false falls | bed exits detected | false bed exits | false 'without aid' | false events | resident state = truth (frames) | care-engine fall alarm after the fall, median / max (s) |\n|---|---|---|---|---|---|---|---|---|---|---|")
}

/// A mode's page: the Markdown to --out-md (and stdout), the JSON to --out-json.
fn write_page(a: &Args, md: &str, body: &serde_json::Value) -> Result<(), String> {
    write_files(a, md, body)?;
    print!("{md}");
    Ok(())
}

/// `write_page`'s two files (--out-md, --out-json), without printing the page.
fn write_files(a: &Args, md: &str, body: &serde_json::Value) -> Result<(), String> {
    let json_text = serde_json::to_string_pretty(body).map_err(|e| e.to_string())?;
    for (p, text) in [(&a.out_md, md.to_string()), (&a.out_json, json_text)] {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(p, text).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The care engine (default rules) fed each episode's truth, the warm-start
/// pre-registration's §3.2 (b): the resident's true state and the walker's
/// true distance from the bed-side standing point, with no bound. Frames
/// with no resident in the scene are not fed (the tally leaves them out
/// too). Its AidOutOfReach decisions per episode, s.
fn truth_aid_decisions(lab: &Lab, set: &EpisodeSet) -> Vec<Vec<f32>> {
    let stand = lab.stage.places.standing_at_bed;
    set.episodes
        .iter()
        .map(|e| {
            let mut care = vigil_care::CareEngine::new(vigil_care::CareConfig::part_e_registered());
            let mut out = Vec::new();
            for f in &e.frames {
                let resident = f.people.iter().find(|p| p.role == vigil_core::state::Role::Resident);
                let Some(state) = resident.map(|p| p.truth_state) else { continue };
                let alerts = care.observe(&vigil_care::Observation {
                    t: vigil_care::MonoS::from_f32(f.t),
                    clock_s: EPISODE_CLOCK_S + f.t,
                    state,
                    aid_distance_m: true_aid_distance(f, stand),
                    aid_distance_bound_m: None,
                });
                out.extend(alerts.iter().filter(|a| a.kind == vigil_core::care::EventKind::AidOutOfReach).map(|_| f.t));
            }
            out
        })
        .collect()
}

/// One arm's AidOutOfReach decisions against the truth-fed engine's, and its
/// aid placement errors, over the episodes of the kinds `keep` takes.
#[derive(Default)]
struct AidScore {
    truth: usize,
    seen: usize,
    matched: usize,
    /// (episode, s) of each missed and each false decision.
    missed: Vec<(String, f32)>,
    false_: Vec<(String, f32)>,
    placement_m: Vec<f32>,
}

fn aid_score(set: &EpisodeSet, run: &ConfigRun, truth: &[Vec<f32>], keep: &dyn Fn(&str) -> bool) -> AidScore {
    let mut s = AidScore::default();
    for ((e, r), tr) in set.episodes.iter().zip(&run.episodes).zip(truth) {
        if !keep(e.kind) {
            continue;
        }
        let seen: Vec<f32> = r
            .alerts
            .iter()
            .filter(|(_, a)| a.kind == vigil_core::care::EventKind::AidOutOfReach)
            .map(|(i, _)| e.frames[*i].t)
            .collect();
        let m = warmstart::match_decisions(tr, &seen, warmstart::AID_DECISION_WINDOW_S);
        s.truth += tr.len();
        s.seen += seen.len();
        s.matched += m.matched;
        s.missed.extend(m.missed.iter().map(|t| (e.id.clone(), *t)));
        s.false_.extend(m.false_.iter().map(|t| (e.id.clone(), *t)));
        s.placement_m.extend(&r.aid_errors_m);
    }
    s
}

impl AidScore {
    fn figures(&self) -> warmstart::ArmFigures {
        warmstart::ArmFigures { missed: self.missed.len(), false_: self.false_.len(), placement_p95_m: percentile(&self.placement_m, 0.95) }
    }

    fn json(&self) -> serde_json::Value {
        let at = |v: &[(String, f32)]| v.iter().map(|(e, t)| serde_json::json!({ "episode": e, "s": t })).collect::<Vec<_>>();
        serde_json::json!({
            "truthFed": self.truth, "perceptionFed": self.seen, "matched": self.matched,
            "missed": self.missed.len(), "false": self.false_.len(), "missedAt": at(&self.missed), "falseAt": at(&self.false_),
            "placementFrames": self.placement_m.len(),
            "placementP50M": percentile(&self.placement_m, 0.5), "placementP95M": percentile(&self.placement_m, 0.95),
        })
    }
}

/// The episodes of `run` of the kinds `keep` takes, as a run of their own.
fn kinds_run(run: &ConfigRun, keep: &dyn Fn(&str) -> bool) -> ConfigRun {
    let mut sub = ConfigRun { outcomes: Vec::new(), tally: Tally::default(), episodes: Vec::new() };
    for (o, e) in run.outcomes.iter().zip(&run.episodes).filter(|(_, e)| keep(e.kind)) {
        sub.tally.add(&e.tally);
        sub.outcomes.push(o.clone());
        sub.episodes.push(e.clone());
    }
    sub
}

/// The care engine's decisions on frame `i` of an episode run: each alert's
/// kind, severity and state, in the order raised (the messages, which carry
/// the measured distances, are left out).
fn decisions_at(r: &EpisodeRun, i: usize) -> Vec<(vigil_core::care::EventKind, vigil_core::care::Severity, Option<vigil_core::state::PersonState>)> {
    r.alerts.iter().filter(|(j, _)| *j == i).map(|(_, a)| (a.kind, a.severity, a.state)).collect()
}

/// p50, p95 and max of `v`.
fn spread3(v: &[f32]) -> [f32; 3] {
    [percentile(v, 0.5), percentile(v, 0.95), percentile(v, 1.0)]
}

/// The walker fit warm start's pre-registered evaluation on the set's cached
/// episodes (docs/results/perception_walker_warmstart_preregistration.md
/// §3–5 and Amendment 1), with the last model: `warmstart::arms` (HEAD with
/// the full search every frame, and the warm start; both with the fit memo
/// off), one inference per frame shared by both, through the care engine at
/// its default rules; then §4's episode thresholds.
fn walker_warmstart(lab: &Lab, a: &Args, set: &EpisodeSet, seed_base: u64, cache: &Path) -> Result<(), String> {
    const MODE: &str = "--walker-warmstart";
    own_outputs(a, MODE)?;
    let model = a.models.last().ok_or("--models")?;
    let src = cached_frames(lab, a, set, seed_base, cache, MODE)?;
    let arms = warmstart::arms();
    let names = ["HEAD (full search every frame)", "warm start"];
    let info = ModelInfo::for_model(model)?;
    let set_name = if a.set == "val" { "validation" } else { "test" };
    eprintln!("{}: {} {set_name} episodes, HEAD's arm and the warm start, the fit memo off in both", info.name, set.episodes.len());
    let runs = run_configs(lab, model, set, &arms)?;
    let truth = truth_aid_decisions(lab, set);
    let frames: usize = set.episodes.iter().map(|e| e.frames.len()).sum();
    let kinds: Vec<&str> = set.episodes.iter().fold(Vec::new(), |mut v, e| {
        if !v.contains(&e.kind) {
            v.push(e.kind);
        }
        v
    });
    let count = |kind: &str| set.episodes.iter().filter(|e| e.kind == kind).count();
    let mut s = String::new();
    let _ = writeln!(s, "# Walker fit warm start: the pre-registered evaluation, {set_name} episodes\n");
    let _ = writeln!(s, "Generated by `vigil_perception_eval {MODE}` (provenance at the end). Simulated episodes. The rule, the measures and the thresholds were fixed in docs/results/perception_walker_warmstart_preregistration.md (581c42b0; Amendment 1, 6e96abd3) before this tool was written or run.\n");
    let _ = writeln!(
        s,
        "**Arms.** HEAD's arm is the perceiver with the full search every frame (`warm_start` off); the warm arm differs from it only by the warm start (`warm_start` on). Both run with the fit memo off (`fit_memo = false`), set explicitly in both configurations (`warmstart::arms`): §3 defines HEAD's arm as HEAD with the full search every frame. Everything else is vigil-perception's defaults. Both arms share one network inference per frame, model {} (`{}`), and each feeds its own care engine at the default rules. The {} episodes: {}; seeds from {seed_base}.\n",
        info.name,
        model.display(),
        set.episodes.len(),
        kinds.iter().map(|k| format!("{} {k}", count(k))).collect::<Vec<_>>().join(", ")
    );
    let _ = writeln!(s, "{}", src.paragraph());
    let _ = writeln!(
        s,
        "**AidOutOfReach decisions (§3.2).** Per episode, the care engine fed an arm's perceived states, aid distances and bounds, against the care engine fed the episode truth: the resident's true state and the walker's true distance from the bed-side standing point, with no bound (frames with no resident in the scene are not fed). Decisions match one to one within {:.0} s either way, in time order, each truth-fed decision taking the earliest unmatched perception-fed one in its window. Missed: a truth-fed decision left unmatched. False: a perception-fed decision left unmatched.\n",
        warmstart::AID_DECISION_WINDOW_S
    );
    let _ = writeln!(s, "**Aid placement error (§3.1).** |perceived − true| distance from the walking aid to the bed-side standing point, on every frame the aid is seen, pooled over the episodes; p50 and p95 by rank (the ⌈q·n⌉-th smallest).\n");
    // The registered run (9e7a5edf) also reported its towing kind apart
    // (§5); that kind is retired with walker delivery (episodes::KINDS_V2).
    let groups: [(&str, &dyn Fn(&str) -> bool); 1] = [("all (the §4 thresholds)", &|_| true)];
    let _ = writeln!(s, "| episodes | arm | AidOutOfReach, truth-fed | perception-fed | matched | missed | false | aid placement p50 / p95 (m) | frames with the aid seen |\n|---|---|---|---|---|---|---|---|---|");
    let mut group_json = Vec::new();
    let mut thresholded = Vec::new();
    for (g, keep) in groups {
        let scores: Vec<AidScore> = runs.iter().map(|r| aid_score(set, r, &truth, keep)).collect();
        for (name, sc) in names.iter().zip(&scores) {
            let _ = writeln!(
                s,
                "| {g} | {name} | {} | {} | {} | {} | {} | {:.3} / {:.3} | {} |",
                sc.truth,
                sc.seen,
                sc.matched,
                sc.missed.len(),
                sc.false_.len(),
                percentile(&sc.placement_m, 0.5),
                percentile(&sc.placement_m, 0.95),
                sc.placement_m.len()
            );
        }
        group_json.push(serde_json::json!({ "episodes": g, "head": scores[0].json(), "warm": scores[1].json() }));
        if thresholded.is_empty() {
            thresholded = scores;
        }
    }
    let (fh, fw) = (thresholded[0].figures(), thresholded[1].figures());
    let v = warmstart::verdict(&fh, &fw);
    let word = |ok: bool| if ok { "pass" } else { "fail" };
    let _ = writeln!(s, "\n**§4 on these episodes** (warm arm against HEAD's, all episodes):\n");
    let _ = writeln!(s, "- No added missed AidOutOfReach decision: {} against {}: **{}**.", fw.missed, fh.missed, word(v.missed));
    let _ = writeln!(s, "- No added false AidOutOfReach decision: {} against {}: **{}**.", fw.false_, fh.false_, word(v.false_));
    let _ = writeln!(
        s,
        "- Aid placement p95 at most HEAD's + {:.2} m: {:.3} m against {:.3} + {:.2} m: **{}**.",
        warmstart::PLACEMENT_P95_MARGIN_M,
        fw.placement_p95_m,
        fh.placement_p95_m,
        warmstart::PLACEMENT_P95_MARGIN_M,
        word(v.placement)
    );
    let _ = writeln!(s, "- All three: **{}**. (The latency threshold is the latency run's, `vigil_realdata --latency --warm-start`. A run that fails any threshold is not adopted; on validation, the test episodes are scored once only after a pass, §5.)\n", word(v.passes()));
    for (name, sc) in names.iter().zip(&thresholded) {
        let at = |v: &[(String, f32)]| if v.is_empty() { "none".to_string() } else { v.iter().map(|(e, t)| format!("{e} at {t:.1} s")).collect::<Vec<_>>().join(", ") };
        let _ = writeln!(s, "- {name}: missed {}; false {}.", at(&sc.missed), at(&sc.false_));
    }
    // Reported beside them (§3.4): the warm path's share and fallback reasons.
    let warm_run = &runs[1];
    let mut paths = [0u32; 7];
    for e in &warm_run.episodes {
        for (n, (_, k)) in paths.iter_mut().zip(e.fit_paths) {
            *n += k;
        }
    }
    let fits: u32 = paths.iter().sum();
    let fit_frames: usize = warm_run.episodes.iter().map(|e| e.fit_frames).sum();
    let warm_frames: Vec<(usize, &WarmFrame)> =
        warm_run.episodes.iter().enumerate().flat_map(|(k, e)| e.warm.iter().map(move |w| (k, w))).collect();
    let pct = |n: usize, of: usize| 100.0 * n as f64 / of.max(1) as f64;
    let _ = writeln!(s, "\n**The warm path (§3.4, reported, no threshold).** Of {frames} frames, {fit_frames} have a walker fit in the warm arm; {} of them ({:.1} %) took the warm path. Fits by path ({fits} in all; a frame with several walker regions has several):\n", warm_frames.len(), pct(warm_frames.len(), fit_frames));
    let _ = writeln!(s, "| path | fits | share |\n|---|---|---|");
    for (p, n) in walker::FitPath::ALL.iter().zip(paths) {
        let _ = writeln!(s, "| {p:?} | {n} | {:.1} % |", pct(n as usize, fits as usize));
    }
    // Each warm fit against the full search on the same region.
    let posed: Vec<(f32, f32, f32)> = warm_frames.iter().filter_map(|(_, w)| w.pose).collect();
    let col = |f: fn(&(f32, f32, f32)) -> f32| posed.iter().map(f).collect::<Vec<f32>>();
    let (centre, heading, full_turn) = (spread3(&col(|p| p.0)), spread3(&col(|p| p.1)), col(|p| p.2));
    let turned = full_turn.iter().filter(|&&d| d > 90.0).count();
    let source_differs = warm_frames.iter().filter(|(_, w)| w.source_warm != w.source_full).count();
    let decisions_differ = warm_frames
        .iter()
        .filter(|(k, w)| decisions_at(&runs[0].episodes[*k], w.frame) != decisions_at(&warm_run.episodes[*k], w.frame))
        .count();
    let n = warm_frames.len();
    let _ = writeln!(
        s,
        "\n**Warm fits against the full search (§3.4, reported, no threshold).** On each of the {n} warm-path frames the full search ran on the same region (`Perceiver::walker_full_fit`); it found no pose on {}. Centre apart: p50 {:.3}, p95 {:.3}, max {:.3} m. Heading apart over a half turn (the fit's search spans a half turn, front and back differ only in the cross bar and grips, and the heading is not reported): p50 {:.1}, p95 {:.1}, max {:.1}°; over a full turn more than 90° apart on {turned}. The Auto estimator's choice between the fit and the centroid (`Perceiver::walker_estimate`, given each fit) differs on {source_differs} ({:.2} %). Any care decision on the frame (each alert's kind, severity and state, HEAD's arm against the warm arm) differs on {decisions_differ} ({:.2} %).\n",
        n - posed.len(),
        centre[0],
        centre[1],
        centre[2],
        heading[0],
        heading[1],
        heading[2],
        pct(source_differs, n),
        pct(decisions_differ, n)
    );
    // The rest of the tally by episode kind (§3.4).
    let _ = writeln!(s, "**The tally by episode kind (§3.4, reported, no threshold).** A fall is detected if the floor state starts within 30 s after the resident reaches the floor; bed exits match within ±{} s; the last column is the care engine's fall alarm after the true fall.\n", validation::EXIT_MATCH_S);
    let _ = writeln!(s, "{}", on_off_header("episodes"));
    let mut tally_json = serde_json::Map::new();
    for kind in kinds.iter().copied().chain(["all"]) {
        let keep = |k: &str| kind == "all" || k == kind;
        let rows: Vec<(String, serde_json::Value)> = runs.iter().zip(names).map(|(r, name)| on_off_row(kind, name, &kinds_run(r, &keep))).collect();
        for (row, _) in &rows {
            let _ = writeln!(s, "{row}");
        }
        tally_json.insert(kind.to_string(), serde_json::json!({ "head": rows[0].1, "warm": rows[1].1 }));
    }
    let _ = writeln!(s, "\nConfigurations: HEAD `{:?}`; warm `{:?}`.\n", arms[0], arms[1]);
    let _ = writeln!(s, "{}", src.provenance(a, std::slice::from_ref(model), set));
    let config_json = |c: &PerceptionConfig| serde_json::json!({ "warmStart": c.walker.warm_start, "fitMemo": c.walker.fit_memo, "debug": format!("{c:?}") });
    let body = serde_json::json!({
        "preregistration": "docs/results/perception_walker_warmstart_preregistration.md (581c42b0; Amendment 1, 6e96abd3)",
        "set": a.set, "episodes": set.episodes.len(), "frames": frames, "seedBase": seed_base,
        "commit": src.commit, "uncommittedChanges": src.dirty,
        "frameSource": src.json(),
        "model": { "name": info.name, "path": vigil_provenance::recorded_path(&model.display().to_string()), "sha256": info.sha256 },
        "arms": { "head": config_json(&arms[0]), "warm": config_json(&arms[1]) },
        "aidDecisionWindowS": warmstart::AID_DECISION_WINDOW_S,
        "aidOutOfReach": group_json,
        "thresholds": {
            "noAddedMissed": v.missed, "noAddedFalse": v.false_, "placementP95": v.placement, "pass": v.passes(),
            "placementMarginM": warmstart::PLACEMENT_P95_MARGIN_M,
        },
        "warmPath": {
            "frames": frames, "fitFrames": fit_frames, "warmFrames": n, "warmShareOfFitFrames": pct(n, fit_frames) / 100.0,
            "fits": fits,
            "byPath": walker::FitPath::ALL.iter().zip(paths).map(|(p, k)| (format!("{p:?}"), serde_json::json!(k))).collect::<serde_json::Map<_, _>>(),
        },
        "warmAgainstFull": {
            "frames": n, "noFullPose": n - posed.len(),
            "centreM": { "p50": centre[0], "p95": centre[1], "max": centre[2] },
            "headingHalfTurnDeg": { "p50": heading[0], "p95": heading[1], "max": heading[2] },
            "headingFullTurnOver90": turned,
            "autoChoiceDiffers": source_differs, "careDecisionsDiffer": decisions_differ,
        },
        "tallyByKind": tally_json,
    });
    write_page(a, &s, &body)
}

/// The door-leaf check's episodes of `part` (its registration's §3), the
/// bodies tracked as the v2 sets', and the base their cameras are seeded
/// from: Part A is the validation set (`--set val --kinds v2`), Part B the
/// scripted visits (`door_leaf::visits`).
fn door_leaf_episodes(lab: &Lab, part: Part) -> Result<(Vec<Episode>, u64), String> {
    Ok(match part {
        Part::A => (episodes_of(lab, door_leaf::PART_A_EPISODES, VALIDATION_SEED_BASE, &set_spec(lab, "v2", "v1")?)?, VALIDATION_SEED_BASE),
        Part::B => {
            let mut v = door_leaf::visits(lab)?;
            track_bodies(&mut v);
            (v, door_leaf::VISIT_SEED_BASE)
        }
    })
}

/// `--door-leaf-render A|B`: every condition of the part rendered into a
/// new cache under --data (`Condition::dir_name`), never over an existing
/// one, at a commit (refused with tracked changes): frames.u8, the episode
/// scripts (scripts.tsv, `door_leaf::scripts`) and episodes.txt. Prints
/// each condition's row for the registration's §4. Scores nothing. With
/// `--door-leaf-plan` it only lists what it would write.
fn door_leaf_render(lab: &Lab, a: &Args, part: Part) -> Result<(), String> {
    let conds: Vec<&Condition> = door_leaf::conditions(part).collect();
    if a.door_leaf_plan {
        let (base, _) = door_leaf_episodes(lab, part)?;
        let (_, total) = offsets_of(&base);
        for c in &conds {
            println!("part {} {}: {} episodes, {total} frames, {:.2} GB into {}", c.part.name(), c.name, base.len(), (total * PX) as f64 / 1e9, a.data.join(c.dir_name()).display());
        }
        return Ok(());
    }
    let dirs: Vec<PathBuf> = conds.iter().map(|c| a.data.join(c.dir_name())).collect();
    refuse_render(&dirs, "--door-leaf-render", "the check renders into new caches only (registration §4)")?;
    let (base, seed_base) = door_leaf_episodes(lab, part)?;
    for (c, dir) in conds.iter().zip(&dirs) {
        let eps = door_leaf::with_door(&base, c.door);
        let what = format!("door-leaf part {} {}", c.part.name(), c.name);
        let (total, frames_sha, scripts_sha, commit) = render_new_cache(lab, dir, &eps, seed_base, &what)?;
        println!("| {} | {} | {total} | {frames_sha} |   scripts.tsv sha256 {scripts_sha}, rendered at commit {commit}", c.part.name(), c.name);
    }
    Ok(())
}

/// A render into new caches (`mode`, its flag) is refused, before anything
/// is built, at a checkout with tracked changes or when any of `dirs`
/// exists (`why`).
fn refuse_render(dirs: &[PathBuf], mode: &str, why: &str) -> Result<(), String> {
    if checkout().1 {
        return Err(format!("{mode} renders at a commit: this checkout has tracked changes"));
    }
    match dirs.iter().find(|d| d.exists()) {
        Some(d) => Err(format!("{}: exists; {why}", d.display())),
        None => Ok(()),
    }
}

/// Render `eps` into the new cache `dir` (`what` it holds, for its
/// signature): frames.u8 (written whole, then renamed), the episode scripts
/// (scripts.tsv, `door_leaf::scripts`) and episodes.txt. Returns its frames,
/// the sha256 of frames.u8 and of scripts.tsv, and the commit.
fn render_new_cache(lab: &Lab, dir: &Path, eps: &[Episode], seed_base: u64, what: &str) -> Result<(usize, String, String, String), String> {
    render_new_cache_from(lab, dir, eps, seed_base, what, None)
}

/// A provenance in place of the commit (`--part-w-provenance`): an export
/// tree's base commit and its patch's sha256, "BASE_SHA+PATCH_SHA256" (40 and
/// 64 lowercase hex digits).
fn provenance_ok(p: &str) -> bool {
    let hex = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    p.split_once('+').is_some_and(|(base, patch)| hex(base, 40) && hex(patch, 64))
}

/// `render_new_cache`, or with `provenance` (an export tree's
/// "BASE_SHA+PATCH_SHA256", `provenance_ok`) rendered from that tree: the
/// provenance is written where the commit would be, and the checkout's state
/// is not read (an export tree is not a checkout).
fn render_new_cache_from(lab: &Lab, dir: &Path, eps: &[Episode], seed_base: u64, what: &str, provenance: Option<&str>) -> Result<(usize, String, String, String), String> {
    let commit = match provenance {
        Some(p) if provenance_ok(p) => format!("{p} (an export tree)"),
        Some(p) => return Err(format!("{what}: provenance {p} is not BASE_SHA+PATCH_SHA256")),
        None => {
            let (commit, dirty) = checkout();
            if dirty {
                return Err(format!("{what}: renders at a commit, and this checkout has tracked changes"));
            }
            commit
        }
    };
    let (_, total) = offsets_of(eps);
    eprintln!("{what}: rendering {} episodes, {total} frames (load average {})", eps.len(), load_average());
    let frames = render_frames(lab, eps, &(0..eps.len()).collect::<Vec<_>>(), seed_base)?;
    let io = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(io)?;
    let scripts = door_leaf::scripts(eps);
    std::fs::write(dir.join("scripts.tsv"), &scripts).map_err(io)?;
    let signature = format!("{} episodes, {total} frames, seeds from {seed_base}, {what}, rendered at commit {commit}\n", eps.len());
    std::fs::write(dir.join("episodes.txt"), signature).map_err(io)?;
    let partial = dir.join("frames.u8.partial");
    std::fs::write(&partial, &frames).map_err(io)?;
    std::fs::rename(&partial, dir.join("frames.u8")).map_err(io)?;
    Ok((total, sha256_hex(&frames), door_leaf::scripts_sha256(eps), commit))
}

/// One condition of the door-leaf check, run and counted.
struct LeafRun {
    cond: &'static Condition,
    episodes: Vec<Episode>,
    run: ConfigRun,
    /// Per episode, Part A's people counts (`door_leaf::frame_match`).
    counts: Vec<Counts>,
    frames: usize,
    /// Frames whose image differs from the control's at all: the leaf, or
    /// its light, in the camera's view (the control: 0).
    differ: usize,
    /// Frames in which a true person stands within the World's body radius
    /// (vigil-day `places::PERSON_CLEARANCES_M`, the first) of the leaf.
    in_leaf: usize,
    sha256: String,
    rendered_at: String,
    check: CacheCheck,
}

impl LeafRun {
    fn care_false_falls(&self) -> usize {
        care_false_falls(&self.episodes, &self.run)
    }

    fn bathroom_onsets(&self) -> u32 {
        bathroom_onsets(&self.run)
    }

    fn long_stays(&self) -> usize {
        long_stays(&self.run)
    }

    fn visits(&self) -> Result<Vec<door_leaf::Visit>, String> {
        visits_of(&self.episodes, &self.run)
    }

    fn figures(&self) -> LeafFigures {
        LeafFigures::of(&self.episodes, &self.run)
    }
}

/// The care engine's Fall alarms with no fall: none in the episode, or
/// more than `fall::EARLY_S` before it.
fn care_false_falls(episodes: &[Episode], run: &ConfigRun) -> usize {
    episodes
        .iter()
        .zip(&run.episodes)
        .map(|(e, r)| {
            r.alerts
                .iter()
                .filter(|(i, al)| al.kind == vigil_core::care::EventKind::Fall && e.fall_t.is_none_or(|ft| e.frames[*i].t < ft - fall::EARLY_S))
                .count()
        })
        .sum()
}

/// How many times the care engine's confirmed state became InBathroom.
fn bathroom_onsets(run: &ConfigRun) -> u32 {
    run.episodes.iter().map(|r| door_leaf::onsets(&r.confirmed, vigil_core::state::PersonState::InBathroom)).sum()
}

/// The care engine's LongBathroomStay alerts.
fn long_stays(run: &ConfigRun) -> usize {
    run.episodes.iter().map(|r| r.alerts.iter().filter(|(_, al)| al.kind == vigil_core::care::EventKind::LongBathroomStay).count()).sum()
}

/// Each visit of a run scored (`door_leaf::visit_of`).
fn visits_of(episodes: &[Episode], run: &ConfigRun) -> Result<Vec<door_leaf::Visit>, String> {
    episodes.iter().zip(&run.episodes).map(|(e, r)| door_leaf::visit_of(e, &r.truth, &r.confirmed, &r.seen())).collect()
}

/// What the door-leaf check's §5 bars read from one condition's run: Part
/// A's people counts per episode and its false outputs.
struct LeafFigures {
    counts: Vec<Counts>,
    false_falls: u32,
    care_false_falls: usize,
    onsets: u32,
    long_stays: usize,
}

impl LeafFigures {
    fn of(episodes: &[Episode], run: &ConfigRun) -> Self {
        LeafFigures {
            counts: episodes.iter().zip(&run.episodes).map(|(e, r)| door_leaf::people_counts(e, &r.seen())).collect(),
            false_falls: run.tally.false_falls,
            care_false_falls: care_false_falls(episodes, run),
            onsets: bathroom_onsets(run),
            long_stays: long_stays(run),
        }
    }
}

/// The door-leaf registration's §5 Part A bars on condition `name` against
/// its control, each line led by `label`.
fn part_a_verdicts(label: &str, name: &str, ctrl: &LeafFigures, r: &LeafFigures) -> Vec<(String, bool)> {
    use door_leaf::{false_increase_per_1000, paired_bound, recall_drop_pp, FALSE_PEOPLE_INCREASE_MAX, RECALL_DROP_MAX_PP};
    let (_, rb) = paired_bound(&ctrl.counts, &r.counts, recall_drop_pp);
    let (_, fb) = paired_bound(&ctrl.counts, &r.counts, false_increase_per_1000);
    vec![
        (format!("{label} {name}: recall drop upper bound {rb:.3} pp ≤ {RECALL_DROP_MAX_PP}"), rb <= RECALL_DROP_MAX_PP),
        (format!("{label} {name}: false people increase upper bound {fb:.3} ≤ {FALSE_PEOPLE_INCREASE_MAX} per 1,000 frames"), fb <= FALSE_PEOPLE_INCREASE_MAX),
        (format!("{label} {name}: false falls (tally) {} ≤ the control's {}", r.false_falls, ctrl.false_falls), r.false_falls <= ctrl.false_falls),
        (format!("{label} {name}: care-engine Fall alarms with no fall {} ≤ the control's {}", r.care_false_falls, ctrl.care_false_falls), r.care_false_falls <= ctrl.care_false_falls),
        (format!("{label} {name}: InBathroom confirmed {} ≤ the control's {}", r.onsets, ctrl.onsets), r.onsets <= ctrl.onsets),
        (format!("{label} {name}: LongBathroomStay {} ≤ the control's {}", r.long_stays, ctrl.long_stays), r.long_stays <= ctrl.long_stays),
    ]
}

/// Entry, held and return missed, of a run's visits.
fn misses(v: &[door_leaf::Visit]) -> [usize; 3] {
    let miss = |f: fn(&door_leaf::Visit) -> bool| v.iter().filter(|x| !f(x)).count();
    [miss(|x| x.entry), miss(|x| x.held), miss(door_leaf::Visit::returned)]
}

/// The door-leaf registration's §5 Part B bars: entry, held and return
/// missed no more than the control's, each line led by `label`.
fn part_b_verdicts(label: &str, ctrl: [usize; 3], m: [usize; 3]) -> Vec<(String, bool)> {
    ["entry", "held", "return"].iter().enumerate().map(|(k, what)| (format!("{label}: {what} missed {} ≤ the control's {}", m[k], ctrl[k]), m[k] <= ctrl[k])).collect()
}

/// `--door-leaf-score`: the door-leaf check as registered, on its pinned
/// caches only. Refused, before anything is scored: a model other than the
/// registered one; a condition §4 does not pin; a cache whose frames.u8
/// sha256 or frame count is not the pinned one; episode scripts that differ
/// from this commit's builder; frames that this commit's renderer does not
/// reproduce (the first episode of each kind rendered again). Then the
/// product path per condition (`run_configs`, `p0()` as registered: the
/// validation episodes' choice with the floor-exit rules), §5's measures
/// and thresholds, and everything §6 reports.
fn door_leaf_score(lab: &Lab, a: &Args) -> Result<(), String> {
    const MODE: &str = "--door-leaf-score";
    own_outputs(a, MODE)?;
    let model = a.models.last().ok_or("--models")?;
    let model_sha = file_sha256(model);
    if !model_sha.starts_with(door_leaf::MODEL_SHA256_PREFIX) {
        return Err(format!("{MODE}: {} has sha256 {model_sha}; the check is registered for the deployed model ({}…)", model.display(), door_leaf::MODEL_SHA256_PREFIX));
    }
    let reg = std::fs::read_to_string(&a.registration).map_err(|e| format!("{}: {e}", a.registration.display()))?;
    let pins = door_leaf::pins(&reg)?;
    for c in &door_leaf::CONDITIONS {
        door_leaf::pin(&pins, c)?;
    }
    let (commit, dirty) = checkout();
    let mut parts: Vec<Vec<LeafRun>> = Vec::new();
    for part in [Part::A, Part::B] {
        let (base, seed_base) = door_leaf_episodes(lab, part)?;
        let mut runs: Vec<LeafRun> = Vec::new();
        let mut control: Option<Vec<u8>> = None;
        for c in door_leaf::conditions(part) {
            let pin = door_leaf::pin(&pins, c)?;
            let dir = a.data.join(c.dir_name());
            let eps = door_leaf::with_door(&base, c.door);
            let (offsets, total) = offsets_of(&eps);
            let file = dir.join("frames.u8");
            if total != pin.frames {
                return Err(format!("part {} {}: this commit builds {total} frames, §4 pins {}", c.part.name(), c.name, pin.frames));
            }
            let sha = file_sha256(&file);
            if sha != pin.sha256 {
                return Err(format!("{}: sha256 {sha}, §4 pins {}: refusing to score it", file.display(), pin.sha256));
            }
            if std::fs::read_to_string(dir.join("scripts.tsv")).ok().as_deref() != Some(door_leaf::scripts(&eps).as_str()) {
                return Err(format!("{}: the episode scripts differ from this commit's builder", dir.join("scripts.tsv").display()));
            }
            let rendered_at = std::fs::read_to_string(dir.join("episodes.txt"))
                .ok()
                .and_then(|s| s.split_whitespace().last().map(String::from))
                .unwrap_or_else(|| "unknown".into());
            let frames = read(&file)?;
            let set = EpisodeSet { episodes: eps, frames, offsets };
            let check = check_cache(lab, &set, seed_base)?;
            if let Some((ep, i)) = &check.first_difference {
                return Err(format!("{}: differs from this commit's render ({ep}, frame {i})", file.display()));
            }
            eprintln!("door leaf, part {} {}: {} episodes, {total} frames", c.part.name(), c.name, set.episodes.len());
            let run = run_configs(lab, model, &set, &[PerceptionConfig::p0()])?.pop().ok_or("no run")?;
            let counts = set.episodes.iter().zip(&run.episodes).map(|(e, r)| door_leaf::people_counts(e, &r.seen())).collect();
            let differ = control.as_ref().map_or(0, |cf| cf.chunks(PX).zip(set.frames.chunks(PX)).filter(|(x, y)| x != y).count());
            let in_leaf = door_leaf::frames_near_leaf(&set.episodes);
            let EpisodeSet { episodes, frames, .. } = set;
            if c.is_control() {
                control = Some(frames);
            }
            runs.push(LeafRun { cond: c, episodes, run, counts, frames: total, differ, in_leaf, sha256: sha, rendered_at, check });
        }
        parts.push(runs);
    }
    let (s, body) = door_leaf_page(a, &parts, model, &model_sha, &commit, dirty)?;
    write_page(a, &s, &body)
}

/// The door-leaf check's page and JSON (§5 and §6), `parts` each control first.
fn door_leaf_page(a: &Args, parts: &[Vec<LeafRun>], model: &Path, model_sha: &str, commit: &str, dirty: bool) -> Result<(String, serde_json::Value), String> {
    use door_leaf::{false_increase_per_1000, paired_bound, recall_drop_pp};
    let word = |ok: bool| if ok { "pass" } else { "fail" };
    let mut verdicts: Vec<(String, bool)> = Vec::new();
    let mut s = String::new();
    let _ = writeln!(s, "# Bathroom door leaf: robustness of the deployed model, the pre-registered check\n");
    let _ = writeln!(s, "Generated by `vigil_perception_eval {}` (provenance at the end). Simulated validation episodes only. The episodes, conditions, measures and thresholds are those of {} (§3–5), fixed before any frame was rendered or scored; the frames are the ones its §4 pins. Internal diagnostics.\n", "--door-leaf-score", door_leaf::REGISTRATION);
    let _ = writeln!(s, "**Product path.** Model `{}` (sha256 {model_sha}), the `Perceiver` at its defaults, each frame's perception into the care engine (vigil-care) at `CareConfig::part_e_registered()`, at {RATE_HZ} Hz.\n", model.display());
    // Part A.
    let a_runs = &parts[0];
    let ctrl = &a_runs[0];
    let _ = writeln!(s, "## Part A: the validation episodes, the leaf standing still\n");
    let _ = writeln!(s, "{} episodes ({}), each rendered once per condition on identical scenes. Recall: the true people in the camera's room matched to perceived people within {} m on the floor, one to one, nearest first, pooled over frames. False people: perceived people matched to no true person (also those without a floor position), per 1,000 frames. Bounds: one-sided {:.0} %, a bootstrap over episodes paired on the same frames, {} resamples, seed {}.\n",
        ctrl.episodes.len(), kinds_count(&ctrl.episodes), vigil_perception_lab::metrics::SAME_PERSON_M, 100.0 * door_leaf::BOUND_LEVEL, door_leaf::RESAMPLES, door_leaf::BOOTSTRAP_SEED);
    let _ = writeln!(s, "| condition | frames | true people | recall | recall drop (pp), point / upper bound | false people per 1,000 frames | increase, point / upper bound | false falls (tally) | care-engine Fall alarms with no fall | InBathroom confirmed (all false) | LongBathroomStay (all false) | frames whose image differs from the control's | frames with a person within {:.2} m of the leaf |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|", vigil_day::places::PERSON_CLEARANCES_M[0]);
    let mut a_json = Vec::new();
    for r in a_runs {
        let sum = Counts::sum(&r.counts);
        let (rd, rb) = paired_bound(&ctrl.counts, &r.counts, recall_drop_pp);
        let (fd, fb) = paired_bound(&ctrl.counts, &r.counts, false_increase_per_1000);
        let control = r.cond.is_control();
        let dash = |v: String| if control { "—".to_string() } else { v };
        let _ = writeln!(
            s,
            "| {} | {} | {} | {:.4} | {} | {:.2} | {} | {} | {} | {} | {} | {} | {} |",
            r.cond.name,
            r.frames,
            sum.truth,
            sum.recall(),
            dash(format!("{rd:.3} / {rb:.3}")),
            sum.false_per_1000(),
            dash(format!("{fd:.3} / {fb:.3}")),
            r.run.tally.false_falls,
            r.care_false_falls(),
            r.bathroom_onsets(),
            r.long_stays(),
            r.differ,
            r.in_leaf
        );
        if !control {
            verdicts.extend(part_a_verdicts("A", r.cond.name, &ctrl.figures(), &r.figures()));
        }
        a_json.push(serde_json::json!({
            "condition": r.cond.name, "frames": r.frames, "truePeople": sum.truth, "matched": sum.matched, "recall": sum.recall(),
            "recallDropPp": rd, "recallDropUpperPp": rb, "falsePeople": sum.false_people, "falsePer1000": sum.false_per_1000(),
            "falseIncreasePer1000": fd, "falseIncreaseUpperPer1000": fb,
            "falseFallsTally": r.run.tally.false_falls, "careFalseFallAlarms": r.care_false_falls(),
            "inBathroomConfirmed": r.bathroom_onsets(), "longBathroomStay": r.long_stays(),
            "framesDifferFromControl": r.differ, "framesPersonNearLeaf": r.in_leaf,
        }));
    }
    // Part B.
    let b_runs = &parts[1];
    let _ = writeln!(s, "\n## Part B: scripted bathroom visits\n");
    let _ = writeln!(s, "{}", part_b_paragraph(b_runs[0].episodes.len()));
    let _ = writeln!(s, "| condition | visits | frames | entry detected | held | returned | not returned: left late or not | not returned: the resident not kept where judged | entry after the true entry, median / max (s) | left after the true exit, median / max (s) | frames whose image differs from the control's | frames with a person within {:.2} m of the leaf |\n|---|---|---|---|---|---|---|---|---|---|---|---|", vigil_day::places::PERSON_CLEARANCES_M[0]);
    let mut b_json = Vec::new();
    let mut missed = Vec::new();
    for r in b_runs {
        let v = r.visits()?;
        let miss = |f: fn(&door_leaf::Visit) -> bool| v.iter().filter(|x| !f(x)).count();
        let m = misses(&v);
        let entry: Vec<f32> = v.iter().filter_map(|x| x.entry_after_s).collect();
        let back: Vec<f32> = v.iter().filter_map(|x| x.return_after_s).collect();
        let n = v.len();
        let _ = writeln!(
            s,
            "| {} | {n} | {} | {} of {n} | {} of {n} | {} of {n} | {} | {} | {:.1} / {:.1} | {:.1} / {:.1} | {} | {} |",
            r.cond.name, r.frames, n - m[0], n - m[1], n - m[2], miss(|x| x.left), not_kept(&v),
            percentile(&entry, 0.5), percentile(&entry, 1.0), percentile(&back, 0.5), percentile(&back, 1.0), r.differ, r.in_leaf
        );
        b_json.push(serde_json::json!({
            "condition": r.cond.name, "visits": n, "frames": r.frames,
            "entryDetected": n - m[0], "heldDetected": n - m[1], "returned": n - m[2],
            "entryMissed": m[0], "heldMissed": m[1], "returnMissed": m[2], "leftLateOrNot": miss(|x| x.left), "residentNotKept": not_kept(&v), "identityJudged": v.iter().filter(|x| x.identity_judged()).count(),
            "entryAfterS": entry, "returnAfterS": back,
            "missedVisits": v.iter().zip(&r.episodes).filter(|(x, _)| !(x.entry && x.held && x.returned())).map(|(x, e)| serde_json::json!({ "visit": e.id, "entry": x.entry, "held": x.held, "left": x.left, "identity": x.identity })).collect::<Vec<_>>(),
            "framesDifferFromControl": r.differ, "framesPersonNearLeaf": r.in_leaf,
        }));
        missed.push(m);
    }
    verdicts.extend(part_b_verdicts(&format!("B {}", b_runs[1].cond.name), missed[0], missed[1]));
    let pass = verdicts.iter().all(|v| v.1);
    let _ = writeln!(s, "\n## Thresholds (§5) and the decision (§2)\n");
    for (what, ok) in &verdicts {
        let _ = writeln!(s, "- {what}: **{}**", word(*ok));
    }
    let _ = writeln!(s, "\n**Decision:** {}. Inconclusive counts as a failure; no multiple-comparison correction (§2).\n", if pass { "no degradation on every threshold, so no retrain before phase C" } else { "degradation (a threshold fails), so the model is retrained with the leaf in its data before phase C, with its own pre-registered evaluation" });
    // Reported beside them (§6).
    let _ = writeln!(s, "## The tally by episode kind (§6, reported, no threshold)\n");
    let _ = writeln!(s, "{}", on_off_header("episodes"));
    let mut tally_json = serde_json::Map::new();
    for r in parts.iter().flatten() {
        let mut kinds: Vec<&str> = Vec::new();
        for e in &r.episodes {
            if !kinds.contains(&e.kind) {
                kinds.push(e.kind);
            }
        }
        for kind in kinds.iter().copied().chain(["all"]) {
            let keep = |k: &str| kind == "all" || k == kind;
            let (row, json) = on_off_row(kind, &format!("{} {}", r.cond.part.name(), r.cond.name), &kinds_run(&r.run, &keep));
            let _ = writeln!(s, "{row}");
            tally_json.insert(format!("{} {} {kind}", r.cond.part.name(), r.cond.name), json);
        }
    }
    let _ = writeln!(s, "\n**Frames.** Each condition's cache matched its §4 pin, its episode scripts matched this commit's builder, and the first episode of each kind rendered again at commit {commit}{} was byte-identical:\n", if dirty { " with uncommitted changes" } else { "" });
    let _ = writeln!(s, "| part | condition | frames.u8 sha256 | rendered at | checked episodes (frames) |\n|---|---|---|---|---|");
    let mut frames_json = Vec::new();
    for r in parts.iter().flatten() {
        let _ = writeln!(s, "| {} | {} | {} | {} | {} ({}) |", r.cond.part.name(), r.cond.name, r.sha256, r.rendered_at, r.check.episodes.join(", "), r.check.frames);
        frames_json.push(serde_json::json!({ "part": r.cond.part.name(), "condition": r.cond.name, "sha256": r.sha256, "renderedAt": r.rendered_at, "checkedEpisodes": r.check.episodes, "checkedFrames": r.check.frames }));
    }
    let _ = writeln!(s, "\nProvenance: {}; model `{}` sha256 {model_sha}; {} (load average {} when done).", made_by(commit, dirty), vigil_provenance::recorded_path(&model.display().to_string()), cpu_name(), load_average());
    let body = serde_json::json!({
        "registration": door_leaf::REGISTRATION, "commit": commit, "uncommittedChanges": dirty,
        "model": { "path": vigil_provenance::recorded_path(&model.display().to_string()), "sha256": model_sha },
        "bootstrap": { "resamples": door_leaf::RESAMPLES, "seed": door_leaf::BOOTSTRAP_SEED, "level": door_leaf::BOUND_LEVEL },
        "windowsS": { "entry": door_leaf::entry_window_s(), "return": door_leaf::return_window_s() },
        "partA": a_json, "partB": b_json,
        "partBExcludedAndReplaced": door_leaf::EXCLUDED_VISITS.iter().map(|k| serde_json::json!({
            "excluded": format!("visit{k:02}"), "excludedSeed": door_leaf::VISIT_SEED_BASE + k,
            "replacement": format!("visit{k:02}r"), "replacementSeed": door_leaf::REPLACEMENT_SEED_BASE + k,
        })).collect::<Vec<_>>(),
        "thresholds": verdicts.iter().map(|(w, ok)| serde_json::json!({ "measure": w, "pass": ok })).collect::<Vec<_>>(),
        "noDegradation": pass,
        "tallyByKind": tally_json, "frames": frames_json, "data": vigil_provenance::recorded_path(&a.data.display().to_string()),
    });
    Ok((s, body))
}

/// Part B's opening paragraph on the page, for `visits` visits. Every value
/// is a named argument, so none can take another's place.
fn part_b_paragraph(visits: usize) -> String {
    let excluded: Vec<String> = door_leaf::EXCLUDED_VISITS.iter().map(|k| format!("visit{k:02}")).collect();
    let replacements: Vec<String> = excluded.iter().map(|v| format!("{v}r")).collect();
    format!(
        "{visits} visits (8 residents × {seeds} seeds × the training and held-out v1 arrangements), the door as each resident sets it against no leaf. Visits {excluded} ran in the tool's smoke test before the registration's r2, so they are excluded and replaced by the same resident and arrangement on a fresh seed ({replacements}). The truth is `InBathroom` while the resident's floor position is in the bathroom. Entry: the care engine's `InBathroom` within {entry:.1} s of the first such frame (`GONE_FRAMES` + `debounce_s`). Held: without interruption until the true exit. Return: left within {ret:.1} s of the true exit (`CONFIRM_FRAMES` + `debounce_s`), the perceived resident within {same} m of the true one there. Each is given as detected of the visits, the control's as well as the leaf's (§5: the control's own rates are reported, with no threshold). The resident's identity is judged only where the return is reached: the care engine in `InBathroom` at the true exit and leaving it.\n",
        seeds = door_leaf::VISIT_SEEDS,
        excluded = excluded.join(", "),
        replacements = replacements.join(", "),
        entry = door_leaf::entry_window_s(),
        ret = door_leaf::return_window_s(),
        same = vigil_perception_lab::metrics::SAME_PERSON_M,
    )
}

/// Visits where the resident's identity was judged and not kept.
fn not_kept(v: &[door_leaf::Visit]) -> usize {
    v.iter().filter(|x| x.identity_judged() && !x.identity).count()
}

/// "12 fall, 12 up-and-back, …": the episodes by kind, in order of appearance.
fn kinds_count(episodes: &[Episode]) -> String {
    let mut kinds: Vec<(&str, usize)> = Vec::new();
    for e in episodes {
        match kinds.iter_mut().find(|k| k.0 == e.kind) {
            Some(k) => k.1 += 1,
            None => kinds.push((e.kind, 1)),
        }
    }
    kinds.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ")
}

/// [D] The trace's frames before a run: the 3.1 s rise rule
/// (StateConfig::rise_min_frames) plus about a second, so the frames that
/// set the rule going are in it.
const TRACE_BEFORE_S: f32 = 4.0;
/// [D] And after it: about a second, to see how the run ends.
const TRACE_AFTER_S: f32 = 1.0;

/// Which of the floor-exit rules' two state patterns a frame is in, if any
/// (the on/off mode's floorHeld and floorMisread): the reading without the
/// rules is right and theirs wrong, and theirs is a floor state while the
/// resident is up ("floorHeld") or the other floor state than hers ("floorMisread").
fn floor_pattern(
    off: vigil_core::state::PersonState,
    on: vigil_core::state::PersonState,
    truth: Option<vigil_core::state::PersonState>,
) -> Option<&'static str> {
    use vigil_core::state::PersonState::{LyingOnFloor, SittingOnFloor};
    let floor = |s| matches!(s, LyingOnFloor | SittingOnFloor);
    let tr = truth?;
    if off != tr || on == tr || !floor(on) {
        return None;
    }
    Some(if floor(tr) { "floorMisread" } else { "floorHeld" })
}

/// One reading of a frame for the trace: the resident state and every person reported.
fn reading_json(f: &vigil_contract::PerceptionFrame) -> serde_json::Value {
    serde_json::json!({
        "state": format!("{:?}", f.resident_state),
        "confidence": f.resident_confidence,
        "people": f.people.iter().map(|q| serde_json::json!({
            "track": q.track_id, "role": format!("{:?}", q.role), "posture": format!("{:?}", q.posture),
            "confidence": q.posture_confidence, "position": q.position, "areaPx": q.area_px, "withAid": q.with_aid,
        })).collect::<Vec<_>>(),
    })
}

/// `--floor-exit-trace OUT`: the frames behind the state match the
/// floor-exit rules cost. The set's episodes go through the deployed
/// perceiver with the rules off and on side by side, one inference per
/// frame; every run of the two patterns ([`floor_pattern`]) is listed
/// (episode, kind, span) and, for each, every frame from TRACE_BEFORE_S
/// before it to TRACE_AFTER_S after it is written as a JSON line: the truth
/// (each person's role, state, posture, floor position) and both readings
/// (resident state and every person reported: track, role, posture and its
/// confidence, floor position, area, aid). Development only: it chooses nothing.
fn floor_exit_trace(lab: &Lab, a: &Args, set: &EpisodeSet, out: &Path) -> Result<(), String> {
    let model_path = a.models.last().ok_or("--models")?;
    let on = PerceptionConfig::default();
    if !on.state.floor_exit {
        return Err("the defaults have the floor-exit rules off: nothing to trace".into());
    }
    let mut off = on;
    off.state.floor_exit = false;
    let scene = EpisodeScene::new(lab, model_path)?;
    let per_episode: Vec<(Vec<String>, Vec<String>)> = set
        .episodes
        .par_iter()
        .enumerate()
        .map(|(k, e)| {
            let mut ps = scene.perceivers(lab, e, &[off, on]);
            let mut read = Vec::with_capacity(e.frames.len());
            for (i, f) in e.frames.iter().enumerate() {
                let o = (set.offsets[k] + i) * PX;
                let outputs = scene.model.run(&set.frames[o..o + PX])?;
                read.push((ps[0].perceive_outputs(f.t, &outputs), ps[1].perceive_outputs(f.t, &outputs)));
            }
            let truth = |f: &vigil_contract::WorldFrame| {
                f.people.iter().find(|p| p.role == vigil_core::state::Role::Resident).map(|p| p.truth_state)
            };
            let pattern: Vec<Option<&str>> = e
                .frames
                .iter()
                .zip(&read)
                .map(|(f, (ro, rn))| floor_pattern(ro.resident_state, rn.resident_state, truth(f)))
                .collect();
            let (mut runs, mut lines) = (Vec::new(), Vec::new());
            let mut i = 0;
            while i < pattern.len() {
                let Some(p) = pattern[i] else {
                    i += 1;
                    continue;
                };
                let end = (i..pattern.len()).take_while(|&j| pattern[j] == Some(p)).last().unwrap_or(i);
                let (t0, t1) = (e.frames[i].t, e.frames[end].t);
                runs.push(format!("{p} {} ({}) {t0:.1}–{t1:.1} s ({} frames)", e.id, e.kind, end - i + 1));
                for (j, f) in e.frames.iter().enumerate().filter(|(_, f)| f.t >= t0 - TRACE_BEFORE_S && f.t <= t1 + TRACE_AFTER_S) {
                    lines.push(
                        serde_json::json!({
                            "episode": e.id, "kind": e.kind, "pattern": p, "runFromS": t0, "runToS": t1, "t": f.t, "inRun": (i..=end).contains(&j),
                            "truth": f.people.iter().map(|q| serde_json::json!({
                                "role": format!("{:?}", q.role), "state": format!("{:?}", q.truth_state),
                                "posture": format!("{:?}", q.posture), "position": q.position,
                            })).collect::<Vec<_>>(),
                            "off": reading_json(&read[j].0),
                            "on": reading_json(&read[j].1),
                        })
                        .to_string(),
                    );
                }
                i = end + 1;
            }
            Ok((runs, lines))
        })
        .collect::<Result<_, String>>()?;
    let (runs, lines): (Vec<_>, Vec<_>) = per_episode.into_iter().unzip();
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(out, lines.concat().join("\n") + "\n").map_err(|e| e.to_string())?;
    let (commit, dirty) = checkout();
    let runs = runs.concat();
    println!("{} run(s), {} frame line(s) in {}; {}", runs.len(), lines.iter().map(Vec::len).sum::<usize>(), out.display(), made_by(&commit, dirty));
    for r in &runs {
        println!("  {r}");
    }
    Ok(())
}

fn fall_scores(o: &[Outcome]) -> FallScores {
    let falls = o.iter().filter(|x| x.fall_t.is_some()).count() as u32;
    let detected: Vec<f32> = o.iter().filter_map(|x| x.time_to_detect_s).collect();
    let false_alarms: u32 = o.iter().map(|x| x.false_alarms).sum();
    let hours: f32 = o.iter().map(|x| x.quiet_s).sum::<f32>() / 3600.0;
    let mut sorted = detected.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let median = if sorted.is_empty() {
        f32::NAN
    } else {
        sorted[sorted.len() / 2]
    };
    let tp = detected.len() as f32;
    FallScores {
        episodes: o.len() as u32,
        falls,
        detected: detected.len() as u32,
        false_alarms,
        precision: tp / (tp + false_alarms as f32).max(1.0),
        recall: tp / (falls as f32).max(1.0),
        median_time_to_detect_s: median,
        activity_hours: hours,
        false_alarms_per_night: if hours > 0.0 {
            false_alarms as f32 / hours * 10.0
        } else {
            f32::NAN
        },
    }
}

#[derive(Deserialize)]
struct RealIndex {
    sequence: String,
    frame: u32,
    label: i32,
}

/// UR Fall ceiling camera: frame-level and sequence-level scores of one model.
fn real_scores(lab: &Lab, model_path: &Path, dir: &Path) -> Result<Vec<ClassScore>, String> {
    let frames = read(&dir.join("frames.u8"))?;
    let index: Vec<RealIndex> = String::from_utf8_lossy(&read(&dir.join("index.jsonl"))?)
        .lines()
        .map(|l| serde_json::from_str(l).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    let model = Model::load(model_path)?;
    let mut by_seq: BTreeMap<&str, Vec<(usize, &RealIndex)>> = BTreeMap::new();
    for (i, r) in index.iter().enumerate() {
        by_seq.entry(&r.sequence).or_default().push((i, r));
    }
    // [tp, fp, tn, fn] of "someone is on the floor", per frame: the model's
    // answer, and the trivial baselines it has to beat (audit E-04): always
    // "on the floor", and "on the floor whenever anyone is detected".
    let cell = |said: bool, truth: bool| match (said, truth) {
        (true, true) => [1u32, 0, 0, 0],
        (true, false) => [0, 1, 0, 0],
        (false, false) => [0, 0, 1, 0],
        (false, true) => [0, 0, 0, 1],
    };
    let add = |a: [u32; 4], b: [u32; 4]| [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]];
    let per_frame = index
        .par_iter()
        .enumerate()
        .filter(|(_, r)| r.label != 0)
        .map(|(i, r)| {
            let out = model.run(&frames[i * PX..(i + 1) * PX])?;
            let people = decode(&out).people;
            let floor = people
                .iter()
                .any(|p| p.posture.on_floor() && p.posture_confidence >= 0.5);
            let lying = r.label == 1;
            Ok([cell(floor, lying), cell(true, lying), cell(!people.is_empty(), lying)])
        })
        .collect::<Result<Vec<_>, String>>()?;
    let total = |k: usize| per_frame.iter().fold([0u32; 4], |a, b| add(a, b[k]));
    let [tp, fp, tn, fneg] = total(0);
    let prf = |c: [u32; 4]| {
        let p = c[0] as f32 / (c[0] + c[1]).max(1) as f32;
        let r = c[0] as f32 / (c[0] + c[3]).max(1) as f32;
        (p, r, 2.0 * p * r / (p + r).max(1e-6))
    };
    let (bp_always, br_always, bf_always) = prf(total(1));
    let (bp_any, br_any, bf_any) = prf(total(2));
    // Sequences through the full perceiver at the camera rate (every 6th of 30 Hz).
    let outcomes = by_seq
        .values()
        .collect::<Vec<_>>()
        .par_iter()
        .map(|rows| {
            let mut p = perceiver(lab, model_path)?;
            let mut states = Vec::new();
            let first_lying = rows
                .iter()
                .find(|(_, r)| r.label == 1)
                .map(|(_, r)| r.frame as f32 / 30.0);
            // The same states through the product's care engine (default rules): its fall
            // alarms, beside the floor-state starts (vigil-perception-lab realdata.rs, #104).
            let mut care = vigil_perception_lab::realdata::CareChain::default();
            for (i, r) in rows.iter().step_by(6) {
                let t = r.frame as f32 / 30.0;
                let pf = p.perceive(&IrFrame {
                    t,
                    pixels: &frames[*i * PX..(*i + 1) * PX],
                })?;
                states.push((t, pf.resident_state));
                care.observe(t, pf.resident_state);
            }
            let start = states.first().map_or(0.0, |s| s.0);
            let end = states.last().map_or(0.0, |s| s.0);
            let alarm = vigil_perception_lab::realdata::fall_outcome(&care.alarms, start, end, first_lying);
            Ok((fall::score(&states, first_lying), alarm.detected_after_s.is_some()))
        })
        .collect::<Result<Vec<(Outcome, bool)>, String>>()?;
    let alarmed = outcomes.iter().filter(|o| o.1).count() as u32;
    let outcomes: Vec<Outcome> = outcomes.into_iter().map(|o| o.0).collect();
    let detected = outcomes
        .iter()
        .filter(|o| o.time_to_detect_s.is_some())
        .count() as u32;
    let seq_false: u32 = outcomes.iter().map(|o| o.false_alarms).sum();
    let f = |x: u32| x as f32;
    let precision = f(tp) / f(tp + fp).max(1.0);
    let recall = f(tp) / f(tp + fneg).max(1.0);
    Ok(vec![
        ClassScore {
            class: "frames scored".into(),
            value: f(tp + fp + tn + fneg),
        },
        ClassScore {
            class: "frame precision (on the floor)".into(),
            value: precision,
        },
        ClassScore {
            class: "frame recall (on the floor)".into(),
            value: recall,
        },
        ClassScore {
            class: "frame F1".into(),
            value: 2.0 * precision * recall / (precision + recall).max(1e-6),
        },
        ClassScore {
            class: "frame accuracy".into(),
            value: f(tp + tn) / f(tp + fp + tn + fneg).max(1.0),
        },
        ClassScore {
            class: "sequences".into(),
            value: by_seq.len() as f32,
        },
        ClassScore {
            class: "sequences with the fall detected".into(),
            value: f(detected),
        },
        // A floor-state start is not an alarm: the care engine's 0.5 s debounce drops
        // one-step floor states (the #104 trace), so the alarm count is reported beside it.
        ClassScore {
            class: "sequences with a fall alarm within 30 s (care engine)".into(),
            value: f(alarmed),
        },
        ClassScore {
            class: "false alarms before the fall".into(),
            value: f(seq_false),
        },
        ClassScore {
            class: "share of scored frames lying (base rate)".into(),
            value: f(tp + fneg) / f(tp + fp + tn + fneg).max(1.0),
        },
        ClassScore {
            class: "baseline 'always on the floor': precision".into(),
            value: bp_always,
        },
        ClassScore {
            class: "baseline 'always on the floor': recall".into(),
            value: br_always,
        },
        ClassScore {
            class: "baseline 'always on the floor': F1".into(),
            value: bf_always,
        },
        ClassScore {
            class: "baseline 'anyone detected': precision".into(),
            value: bp_any,
        },
        ClassScore {
            class: "baseline 'anyone detected': recall".into(),
            value: br_any,
        },
        ClassScore {
            class: "baseline 'anyone detected': F1".into(),
            value: bf_any,
        },
    ])
}

/// One step of the UR Fall trace as its JSON line, naming the model that ran
/// (`model_sha256`: the .onnx file's sha256, as `ModelInfo` reads it and
/// perception_eval.json's `spec.modelSha256` has it), so that
/// tools/perception/sync_web.py binds the trace to the shipped int8
/// (finding E-18).
fn trace_row(sequence: &str, frame: u32, t: f32, label: i32, people: Vec<serde_json::Value>, resident_state: String, model_sha256: &str) -> String {
    serde_json::json!({
        "sequence": sequence,
        "frame": frame,
        "t": t,
        "label": label,
        "people": people,
        "resident_state": resident_state,
        "model_sha256": model_sha256,
    })
    .to_string()
}

/// UR Fall, per perceiver step (same path and rate as `real_scores`): what the
/// model saw and what the resident state became, one JSON line per step
/// (`trace_row`).
fn real_trace(lab: &Lab, model_path: &Path, dir: &Path, out: &Path) -> Result<(), String> {
    let model_sha256 = ModelInfo::for_model(model_path)?.sha256;
    let frames = read(&dir.join("frames.u8"))?;
    let index: Vec<RealIndex> = String::from_utf8_lossy(&read(&dir.join("index.jsonl"))?)
        .lines()
        .map(|l| serde_json::from_str(l).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    let mut by_seq: BTreeMap<&str, Vec<(usize, &RealIndex)>> = BTreeMap::new();
    for (i, r) in index.iter().enumerate() {
        by_seq.entry(&r.sequence).or_default().push((i, r));
    }
    let lines = by_seq
        .iter()
        .collect::<Vec<_>>()
        .par_iter()
        .map(|(seq, rows)| {
            let mut p = perceiver(lab, model_path)?;
            let mut v = Vec::new();
            for (i, r) in rows.iter().step_by(6) {
                let pf = p.perceive(&IrFrame {
                    t: r.frame as f32 / 30.0,
                    pixels: &frames[*i * PX..(*i + 1) * PX],
                })?;
                let people: Vec<_> = pf
                    .people
                    .iter()
                    .map(|q| {
                        serde_json::json!({
                            "track": q.track_id,
                            "role": format!("{:?}", q.role),
                            "posture": format!("{:?}", q.posture),
                            "confidence": q.posture_confidence,
                            "area_px": q.area_px,
                        })
                    })
                    .collect();
                v.push(trace_row(seq, r.frame, pf.t, r.label, people, format!("{:?}", pf.resident_state), &model_sha256));
            }
            Ok(v)
        })
        .collect::<Result<Vec<_>, String>>()?;
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(out, lines.concat().join("\n") + "\n").map_err(|e| e.to_string())?;
    eprintln!("wrote {}", out.display());
    Ok(())
}

fn variant_name(path: &Path) -> String {
    ModelInfo::for_model(path)
        .map(|i| {
            if i.int8 {
                "int8".to_string()
            } else {
                "fp32".to_string()
            }
        })
        .unwrap_or_else(|_| path.display().to_string())
}

fn cpu_name() -> String {
    std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("model name"))
                .map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string())
        })
        .unwrap_or_else(|| "unknown".into())
}

fn main() -> Result<(), String> {
    let a = parse()?;
    if a.rounds_given {
        let _ = ROUNDS.set((a.rounds.clone(), a.rounds_json_dir.clone()));
    }
    if let Some(n) = &a.scene_note {
        let _ = SCENE_NOTE.set(n.clone());
    }
    let lab = Lab::world()?;
    if let Some(out) = &a.real_trace {
        let model = a.models.last().ok_or("--models")?;
        let dir = a.real.as_ref().ok_or("--real-trace needs --real")?;
        return real_trace(&lab, model, dir, out);
    }
    if let Some(part) = a.door_leaf_render {
        return door_leaf_render(&lab, &a, part);
    }
    if a.door_leaf_score {
        return door_leaf_score(&lab, &a);
    }
    if let Some(set) = a.part_e_render {
        return part_e::render(&lab, &a, set);
    }
    if a.part_e2 && (a.part_e_score || a.part_e_test) {
        return Err("--part-e2 with --part-e-score or --part-e-test: Part E2 is scored by --part-e2-score, never by Part E's scorer".into());
    }
    if a.part_e_score {
        return part_e::score(&lab, &a);
    }
    if a.part_e_test {
        return part_e::test(&lab, &a);
    }
    if a.part_e2_score {
        return part_e2::score(&lab, &a);
    }
    if a.part_e2_ef_render {
        return part_e2::ef_render(&lab, &a);
    }
    if a.part_e2_ef_score {
        return part_e2::ef_score(&lab, &a);
    }
    if a.part_e2_f7_grid.is_some() {
        return part_e2::f7_grid(&lab, &a);
    }
    if let Some(set) = a.part_e2_classify {
        return part_e2::classify_run(&lab, &a, set);
    }
    if let Some(ids) = &a.part_e2_ef_diagnose {
        return part_e2::ef_diagnose(&lab, &a, ids);
    }
    if let Some(set) = a.part_e3_render {
        return part_e3::render(&lab, &a, set);
    }
    if let Some(set) = &a.n44_dev_detect {
        return n44_dev::detect(&lab, &a, set);
    }
    if let Some(set) = &a.n44_dev_fits {
        return n44_dev::fits(&lab, &a, set);
    }
    if a.n44_dev_e2_page {
        return n44_dev::e2_page(&lab, &a);
    }
    if let Some(set) = &a.n44_dev_check {
        return n44_dev::check(&lab, &a, set);
    }
    if let Some(set) = &a.n44_dev_collisions {
        return n44_dev::collisions_report(&lab, &a, set);
    }
    if let Some(set) = &a.n44_dev_placements {
        return n44_dev::placements_report(&lab, &a, set);
    }
    if let Some(set) = &a.n44_dev_steps {
        return n44_dev::steps_report(&lab, &a, set);
    }
    if let Some(set) = &a.n44_dev_births {
        return n44_dev::births_report(&lab, &a, set);
    }
    if let Some(set) = &a.n44_dev_replay {
        return n44_dev::replay_report(&lab, &a, set);
    }
    if let Some(set) = a.part_e4_render {
        return part_e4::render(&lab, &a, set);
    }
    if let Some(set) = a.part_e4_check {
        return part_e4::check(&lab, &a, set);
    }
    if a.part_e4_score {
        return part_e4::score(&lab, &a);
    }
    if let Some(set) = a.part_e5_render {
        return part_e5::render(&lab, &a, set);
    }
    if let Some(set) = a.part_e5_check {
        return part_e5::check(&lab, &a, set);
    }
    if a.part_e5_score {
        return part_e5::score(&lab, &a);
    }
    if a.part_e3_score {
        return part_e3::score(&lab, &a);
    }
    if let Some(set) = a.part_w_render {
        return part_w::render(&lab, &a, set);
    }
    if a.part_w_score {
        return part_w::score(&lab, &a);
    }
    if let Some(set) = a.rv_render {
        return part_rv::render(&lab, &a, set);
    }
    if let Some(set) = a.rv_check {
        return part_rv::check(&lab, &a, set);
    }
    if let Some(sets) = &a.rv_score {
        return part_rv::score(&lab, &a, sets);
    }
    if a.c2_render {
        return part_c2::render(&lab, &a);
    }
    if a.g_render {
        return part_g::render(&lab, &a);
    }
    let (seed_base, cache) = match (a.set.as_str(), a.test_seed_base) {
        ("val", None) => (VALIDATION_SEED_BASE, a.data.join("episodes_val")),
        ("val", Some(_)) => return Err("--test-seed-base seeds the test episodes only (--set test)".into()),
        ("test", base) => (base.unwrap_or(TEST_SEED_BASE), a.data.join("episodes_test")),
        (o, _) => return Err(format!("--set {o}: use val or test")),
    };
    // Validation episodes keep v1's held-out arrangement as their second
    // layout (it is no longer a test layout once v2 tests on its own).
    let layout = if a.set == "val" { "v1" } else { a.test_layout.as_str() };
    let spec = set_spec_joined(&lab, &a.kinds, layout, &a.transitions)?;
    let cached_only = a.floor_exit_on_off || a.floor_exit_trace.is_some() || a.walker_warmstart;
    let set = build_episodes(&lab, a.episodes, &cache, seed_base, &spec, !cached_only, a.rerender)?;
    if a.floor_exit_on_off {
        return floor_exit_on_off(&lab, &a, &set, seed_base, &cache);
    }
    if a.walker_warmstart {
        return walker_warmstart(&lab, &a, &set, seed_base, &cache);
    }
    if let Some(out) = &a.floor_exit_trace {
        return floor_exit_trace(&lab, &a, &set, out);
    }
    if a.validate {
        let model = a.models.last().ok_or("--models")?;
        return validate(&lab, model, &set, &a.data, &cache, &a.out_md, &a.out_json);
    }
    if a.prepare_episodes {
        println!("episodes ready: {}", set.episodes.len());
        return Ok(());
    }
    let config = run_config(&a);
    let test = load_test(&a.data, a.test_limit)?;
    let mut variants = Vec::new();
    let mut falls = Vec::new();
    let mut runs: Vec<(String, Vec<EpisodeRun>)> = Vec::new();
    let mut real = Vec::new();
    for m in &a.models {
        let name = variant_name(m);
        eprintln!("{name}: test split ({} frames)", test.meta.len());
        let model = Model::load(m)?;
        let s = test_scores(&model, &test)?;
        let conf: Vec<Vec<u32>> = s.confusion.iter().map(|r| r.to_vec()).collect();
        variants.push(VariantScores {
            variant: name.clone(),
            segmentation_iou: s
                .iou()
                .into_iter()
                .map(|(class, value)| ClassScore { class, value })
                .collect(),
            mean_iou: s.mean_iou(),
            pck_005: s.pck_005.0 as f32 / s.pck_005.1.max(1) as f32,
            pck_010: s.pck_010.0 as f32 / s.pck_010.1.max(1) as f32,
            posture_accuracy: s.posture_accuracy(),
            posture_confusion: conf,
            latency_ms_p50: s.latency_percentile(0.5),
            latency_ms_p95: s.latency_percentile(0.95),
            depth: (s.depth.cells > 0).then(|| DepthScores {
                abs_rel: s.depth.abs_rel(),
                rmse_m: s.depth.rmse_m(),
                delta1: s.depth.delta1(),
                cells: s.depth.cells as u32,
                person_abs_rel: s.depth_person.abs_rel(),
                person_rmse_m: s.depth_person.rmse_m(),
                person_delta1: s.depth_person.delta1(),
                person_cells: s.depth_person.cells as u32,
                per_class: s
                    .class_names()
                    .iter()
                    .enumerate()
                    .filter(|(c, _)| s.depth_class[*c].cells > 0)
                    .map(|(c, name)| {
                        let d = &s.depth_class[c];
                        ClassDepth {
                            class: name.to_string(),
                            cells: d.cells as u32,
                            abs_rel: d.abs_rel(),
                            rmse_m: d.rmse_m(),
                            delta1: d.delta1(),
                        }
                    })
                    .collect(),
            }),
        });
        eprintln!("{name}: episodes");
        let run = run_episodes(&lab, m, &set, config.1)?;
        falls.push((name.clone(), fall_scores(&run.outcomes), run.tally.clone()));
        runs.push((name.clone(), run.episodes));
        if let Some(dir) = &a.real {
            if dir.join("frames.u8").exists() {
                eprintln!("{name}: UR Fall ceiling camera");
                real.push((name.clone(), real_scores(&lab, m, dir)?));
            }
        }
    }
    let deployed = a.models.last().ok_or("no model")?;
    let info = ModelInfo::for_model(deployed)?;
    let spec = perceiver(&lab, deployed)?.spec();
    let count = |split: &str| {
        std::fs::read_to_string(a.data.join(split).join("meta.jsonl"))
            .map_or(0, |s| s.lines().count() as u32)
    };
    let real_results = real
        .iter()
        .map(|(name, metrics)| RealDatasetResult {
            name: format!("UR Fall Detection Dataset, ceiling camera ({name})"),
            url: "http://fenix.ur.edu.pl/~mkepski/ds/uf.html".into(),
            protocol: "30 fall sequences, camera 1 (ceiling-mounted Kinect) RGB converted to grey, central 16:9 band resized to 320x180; per-frame labels of camera 0 by frame index (-1 not lying, 1 lying on the ground; 0 'falling' frames excluded). Frame level: any detected person with an on-the-floor posture (confidence >= 0.5). Sequence level: the full perceiver at 5 Hz (every 6th frame); detected if the floor state starts within 30 s of the first 'lying' frame. No training or tuning on this data.".into(),
            metrics: metrics.clone(),
            notes: "Zero-shot transfer from simulated 850 nm active-IR fisheye images of rigged human meshes to real visible-light Kinect RGB (57 degree rectilinear lens) of real people: a large domain gap in modality, optics, viewpoint and appearance. ADL sequences have no ceiling camera, so false alarms are only counted before the fall within fall sequences. The dataset's two cameras are not strictly synchronized (its documentation) and camera 1 has no timestamps, so camera 1 frames take camera 0's labels by frame number; the offset near the fall onset is unknown. The trivial baselines ('always on the floor', 'anyone detected') are scored on the same frames.".into(),
        })
        .collect();
    let report = PerceptionReport {
        spec,
        posture_classes: PerceivedPosture::ALL.iter().map(|p| format!("{p:?}")).collect(),
        dataset_frames: [count("train"), count("val"), count("test")],
        test_split: if a.test_layout == "v2" {
            "Held-out furniture arrangement v2 (armchair against the east wall between the doors, lamp by the south wall, plant beside the wardrobe; fixed before v2 was trained) and its own random seeds for people, robot, walker, camera mount, LED and moonlight.".into()
        } else {
            "Held-out furniture arrangement (armchair, lamp and plant moved to places never seen in training) and its own random seeds for people, robot, walker, camera mount, LED and moonlight.".into()
        },
        variants,
        falls: falls.last().map(|f| f.1.clone()).ok_or("no fall scores")?,
        cpu: cpu_name(),
        real_dataset: real_results,
    };
    if let Some(dir) = a.out_json.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(
        &a.out_json,
        serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let curves = a
        .curves
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok());
    let mut md = markdown(&report, &falls, &info, curves.as_deref(), a.episodes, &set, &config);
    eprintln!("product-path latency (one thread, {PRODUCT_LATENCY_FRAMES} frames)");
    let latency = product_latency(&lab, deployed, &set, PRODUCT_LATENCY_FRAMES, config.1)?;
    md.push_str(&product_markdown(&runs, &latency, &info, &a));
    if let Some(dir) = a.out_md.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&a.out_md, md).map_err(|e| e.to_string())?;
    println!("wrote {} and {}", a.out_json.display(), a.out_md.display());
    Ok(())
}

fn markdown(
    r: &PerceptionReport,
    falls: &[(String, FallScores, Tally)],
    info: &ModelInfo,
    curves: Option<&str>,
    n_episodes: usize,
    set: &EpisodeSet,
    config: &(String, PerceptionConfig),
) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# Room-node camera perception: results\n");
    if let Some(note) = SCENE_NOTE.get() {
        let _ = writeln!(s, "> **Scene.** {note}\n");
    }
    let _ = writeln!(s, "Generated by `vigil_perception_eval` (code/crates/vigil-perception-lab). Every number below comes from the product code path: the ONNX model run in tract (`vigil-perception`), its decoding, tracking and state filter. Ground truth is used only to score.\n");
    let _ = writeln!(s, "## Model\n");
    let _ = writeln!(s, "| | |\n|---|---|");
    let _ = writeln!(
        s,
        "| Network | VigilNet (plain conv/BN/ReLU encoder, FPN decoder, three stride-4 heads) |"
    );
    let _ = writeln!(
        s,
        "| Input | {}×{} 8-bit IR (camera 320×180, padded) |",
        r.spec.input_size[0], r.spec.input_size[1]
    );
    let _ = writeln!(s, "| Parameters | {} |", info.params);
    let _ = writeln!(s, "| MACs per frame | {:.2} G |", info.macs as f64 / 1e9);
    let _ = writeln!(s, "| Runtime | {} |", r.spec.runtime);
    let _ = writeln!(s, "| Latency measured on | {} |", r.cpu);
    let _ = writeln!(
        s,
        "| Dataset frames (train / val / test) | {} / {} / {} |",
        r.dataset_frames[0], r.dataset_frames[1], r.dataset_frames[2]
    );
    let _ = writeln!(s, "| Test split | {} |\n", r.test_split);
    let _ = writeln!(s, "## Frame-level scores on the held-out test split\n");
    let _ = writeln!(s, "| Variant | mIoU | person IoU | walker IoU | robot IoU | PCK@0.05 | PCK@0.10 | posture accuracy | latency p50 / p95 (ms) |");
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|");
    for v in &r.variants {
        let iou = |c: &str| {
            v.segmentation_iou
                .iter()
                .find(|x| x.class == c)
                .map_or(f32::NAN, |x| x.value)
        };
        let _ = writeln!(
            s,
            "| {} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.1} / {:.1} |",
            v.variant,
            v.mean_iou,
            iou("person"),
            iou("walker"),
            iou("robot"),
            v.pck_005,
            v.pck_010,
            v.posture_accuracy,
            v.latency_ms_p50,
            v.latency_ms_p95
        );
    }
    if r.variants.len() == 2 {
        let (a, b) = (&r.variants[0], &r.variants[1]);
        let _ = writeln!(
            s,
            "\n{} vs {}: mIoU {:+.3}, PCK@0.10 {:+.3}, posture accuracy {:+.3}, latency p50 {:+.1} ms.",
            b.variant,
            a.variant,
            b.mean_iou - a.mean_iou,
            b.pck_010 - a.pck_010,
            b.posture_accuracy - a.posture_accuracy,
            b.latency_ms_p50 - a.latency_ms_p50
        );
    }
    if r.variants.iter().any(|v| v.depth.is_some()) {
        let _ = writeln!(s, "\n### Metric depth (stride-2 cells against the renderer's exact range; AbsRel, RMSE, share within a factor 1.25)\n");
        let _ = writeln!(s, "| Variant | cells | AbsRel | RMSE (m) | δ<1.25 | person cells | person AbsRel | person RMSE (m) | person δ<1.25 |");
        let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|");
        for v in &r.variants {
            if let Some(d) = &v.depth {
                let _ = writeln!(
                    s,
                    "| {} | {} | {:.3} | {:.3} | {:.3} | {} | {:.3} | {:.3} | {:.3} |",
                    v.variant, d.cells, d.abs_rel, d.rmse_m, d.delta1, d.person_cells, d.person_abs_rel, d.person_rmse_m, d.person_delta1
                );
            }
        }
        if let Some((v, d)) = r.variants.iter().rev().find_map(|v| v.depth.as_ref().map(|d| (v, d))) {
            let _ = writeln!(s, "\nPer true class ({}):\n", v.variant);
            let _ = writeln!(s, "| class | cells | AbsRel | RMSE (m) | δ<1.25 |");
            let _ = writeln!(s, "|---|---|---|---|---|");
            for c in &d.per_class {
                let _ = writeln!(s, "| {} | {} | {:.3} | {:.3} | {:.3} |", c.class, c.cells, c.abs_rel, c.rmse_m, c.delta1);
            }
        }
    }
    if let Some(v) = r.variants.last() {
        let _ = writeln!(
            s,
            "\n### Posture confusion ({}; rows true, columns predicted, last column missed)\n",
            v.variant
        );
        let short: Vec<String> = r
            .posture_classes
            .iter()
            .map(|c| c.chars().filter(|ch| ch.is_uppercase()).collect())
            .collect();
        let _ = writeln!(s, "| true \\ pred | {} | missed |", short.join(" | "));
        let _ = writeln!(s, "|---|{}---|", "---|".repeat(short.len()));
        for (i, row) in v.posture_confusion.iter().enumerate() {
            let cells: Vec<String> = row.iter().map(|x| x.to_string()).collect();
            let _ = writeln!(s, "| {} | {} |", r.posture_classes[i], cells.join(" | "));
        }
        let _ = writeln!(
            s,
            "\nAbbreviations: {}.",
            r.posture_classes
                .iter()
                .zip(&short)
                .map(|(c, a)| format!("{a} = {c}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let _ = writeln!(
            s,
            "\nSegmentation IoU per class ({}): {}.",
            v.variant,
            v.segmentation_iou
                .iter()
                .map(|c| format!("{} {:.3}", c.class, c.value))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    let _ = writeln!(
        s,
        "\n## Falls, event level, on {n_episodes} held-out test episodes\n"
    );
    let kinds: BTreeMap<&str, usize> = set.episodes.iter().fold(BTreeMap::new(), |mut m, e| {
        *m.entry(e.kind).or_default() += 1;
        m
    });
    let _ = writeln!(s, "Episodes: {} (half on the training arrangement, half on the held-out one), rendered at {RATE_HZ} Hz and run through the full perceiver (tracking, sustained-posture state filter). A fall is detected if the floor state starts within {} s after the resident reaches the floor.\n", kinds.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", "), fall::DETECT_WINDOW_S);
    let _ = writeln!(s, "| Variant | falls | detected | recall | false alarms | precision | median time to detect (s) | false alarms per 10 h of this activity |");
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|");
    for (name, f, _) in falls {
        let _ = writeln!(
            s,
            "| {name} | {} | {} | {:.3} | {} | {:.3} | {:.2} | {:.2} |",
            f.falls,
            f.detected,
            f.recall,
            f.false_alarms,
            f.precision,
            f.median_time_to_detect_s,
            f.false_alarms_per_night
        );
    }
    let _ = writeln!(s, "\nThe false-alarm rate is extrapolated from {:.2} h of simulated activity (getting up, walking, sitting, carers coming and going) to 10 h; a real night is mostly sleep, which is the easiest state.", r.falls.activity_hours);
    let _ = writeln!(s, "\n### State and care events on the same episodes\n");
    let _ = writeln!(s, "| Variant | resident state = truth (frames) | bed exits detected | false bed exits | false 'walking without the aid' |");
    let _ = writeln!(s, "|---|---|---|---|---|");
    for (name, _, t) in falls {
        let _ = writeln!(
            s,
            "| {name} | {:.3} ({} frames) | {}/{} | {} | {} |",
            t.agreement(),
            t.frames,
            t.exits_detected,
            t.true_exits,
            t.false_exits,
            t.false_without_aid
        );
    }
    let _ = writeln!(s, "\nThe configuration was fixed before these episodes were rendered, and nothing was chosen on them.");
    if !r.real_dataset.is_empty() {
        let _ = writeln!(
            s,
            "\n## Real data: UR Fall Detection Dataset, ceiling camera\n"
        );
        let _ = writeln!(s, "Source: {} (University of Rzeszow; CC BY-NC-SA 4.0, non-commercial academic use; B. Kwolek, M. Kepski, Computer Methods and Programs in Biomedicine 117(3), 2014).\n", r.real_dataset[0].url);
        let _ = writeln!(s, "Protocol: {}\n", r.real_dataset[0].protocol);
        let names: Vec<&str> = r.real_dataset[0]
            .metrics
            .iter()
            .map(|m| m.class.as_str())
            .collect();
        let _ = writeln!(s, "| Variant | {} |", names.join(" | "));
        let _ = writeln!(s, "|---|{}", "---|".repeat(names.len()));
        for d in &r.real_dataset {
            let vals: Vec<String> = d
                .metrics
                .iter()
                .map(|m| {
                    if m.value.fract() == 0.0 {
                        format!("{}", m.value)
                    } else {
                        format!("{:.3}", m.value)
                    }
                })
                .collect();
            let _ = writeln!(s, "| {} | {} |", d.name, vals.join(" | "));
        }
        let _ = writeln!(s, "\n{}", r.real_dataset[0].notes);
    }
    if let Some(c) = curves {
        if let Ok(rows) = serde_json::from_str::<Vec<serde_json::Value>>(c) {
            let _ = writeln!(s, "\n## Learning curves (validation split, every epoch logged)\n");
            let _ = writeln!(s, "| epoch | train loss | val seg loss | val posture loss | val heat loss | val mIoU | val person IoU | val posture acc | val PCK@0.1 |");
            let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|");
            let step = (rows.len() / 10).max(1);
            for (i, row) in rows.iter().enumerate() {
                if i % step != 0 && i + 1 != rows.len() {
                    continue;
                }
                let g = |k: &str| row.get(k).and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
                let train = g("train_loss_seg") + g("train_loss_posture") + g("train_loss_heat");
                let person = row
                    .get("val_iou")
                    .and_then(|v| v.get("person"))
                    .and_then(|v| v.as_f64())
                    .unwrap_or(f64::NAN);
                let _ = writeln!(
                    s,
                    "| {} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} |",
                    g("epoch"),
                    train,
                    g("val_loss_seg"),
                    g("val_loss_posture"),
                    g("val_loss_heat"),
                    g("val_miou"),
                    person,
                    g("val_posture_acc"),
                    g("val_pck_010")
                );
            }
        }
    }
    let _ = writeln!(s, "\n## Configuration\n");
    let _ = writeln!(s, "**Disclosure.** An earlier run of the night recording showed false 'walking without the aid' alarms and lost identities when a carer stood next to the resident. Five rules were then added while looking at that recording: posture-family splitting of merged people, a smaller head-split distance, joint-based floor placement, walker association by image adjacency with a hold, and a floor-distance tracking gate (later also a lying-to-upright plausibility rule). Looking at the night made it a development scenario for those rules, so they were not kept on that basis.\n");
    let _ = writeln!(s, "**Identity rules (v2).** VigilNet v2's identity rules (state hold, hand-over, door staff) and the episode kind 'assisted-return-aid' were designed after looking at the care-home night's two missed bed-edge events and the night's fall (audit B-12), so those nights are development scenarios for them too. Their settings are those of `PerceptionConfig::default()`, fixed before these episodes were rendered.\n");
    let _ = writeln!(s, "**Validation objective.** On separate validation episodes (seeds from 5000), a configuration's cost = 10 × missed falls + 3 × missed bed exits + 1 × false events (false falls, false bed exits, false 'walking without the aid') (validation::Tally::cost); ties go to higher state agreement.\n");
    // The validation rounds are printed only when asked for (`--rounds`): the
    // published v2 page leaves them out, as they chose other rules than the
    // shipped ones (docs/results/perception_m1_test_registration.md F.3).
    if rounds_given() {
        for line in round_summaries() {
            let _ = writeln!(s, "- {line}");
        }
    }
    let _ = writeln!(s, "\n**Frozen configuration**, chosen without reading these test episodes and used unchanged for every episode and UR Fall result on this page (the frame-level scores come from the network alone): `{}`, the configuration named `{}` (RV.3's names, `--config`).\n", configs::record(&config.0, &config.1).1, config.0);
    if rounds_given() {
        if let Some(last) = round_docs().last() {
            if let Ok(round) = std::fs::read_to_string(format!("../{last}")) {
                let table: String = round.lines().filter(|l| l.starts_with('|')).map(|l| format!("{l}\n")).collect();
                let _ = writeln!(s, "Last validation round ({last}):\n\n{table}");
            }
        }
    }
    let _ = writeln!(s, "\n## What is simulated and what is not\n");
    let _ = writeln!(s, "- Training and test images come from the radiometric IR camera simulation (vigil-optics: LED and moonlight, camera equation, shot and read noise, auto-exposure, 10-bit ADC). People are the rigged human meshes of assets/humans (vigil-body: three figures, one stature each, no duvet); the gap to real people, materials and rooms is what the UR Fall numbers above measure.");
    let _ = writeln!(s, "- Labels are exact (renderer classes, projected joints, ranges), so the synthetic scores carry no annotation noise; real annotations would.");
    let _ = writeln!(s, "- Latency is measured on the host CPU in one thread; no measurement on the room node's ARM cores or an NPU exists yet.");
    s
}

#[cfg(test)]
mod cache_tests {
    use super::{cache_use, CacheUse};
    use std::path::Path;

    const OLD: &str = "70 episodes, 18634 frames, seeds from 9000, kinds v2, held-out v2, tracked bodies\n";
    const NEW: &str = "70 episodes, 18644 frames, seeds from 9000, kinds v2, held-out v2, tracked bodies\n";

    /// A matching cache is used; with none, the set renders: as before.
    #[test]
    fn a_matching_cache_is_used_and_a_missing_one_renders() {
        let d = Path::new("data/episodes_test");
        assert_eq!(cache_use(d, Some(NEW), NEW, true, true, false), CacheUse::Cached);
        assert_eq!(cache_use(d, Some(NEW), NEW, true, false, false), CacheUse::Cached, "cached-only modes too");
        assert_eq!(cache_use(d, None, NEW, false, true, false), CacheUse::Render);
    }

    /// An existing cache that no longer matches is refused, naming both
    /// signatures, unless --rerender (2026-11-16: an eval silently replaced
    /// the d6e42e6 test cache).
    #[test]
    fn a_differing_cache_is_refused_unless_rerender() {
        let d = Path::new("data/episodes_test");
        match cache_use(d, Some(OLD), NEW, false, true, false) {
            CacheUse::Refuse(why) => {
                assert!(why.contains("18634 frames") && why.contains("18644 frames"), "{why}");
                assert!(why.contains("--rerender") && why.contains("data/episodes_test"), "{why}");
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
        assert_eq!(cache_use(d, Some(OLD), NEW, false, true, true), CacheUse::Render);
        // A matching tag over the wrong frames is not replaced silently either.
        assert!(matches!(cache_use(d, Some(NEW), NEW, false, true, false), CacheUse::Refuse(_)));
        assert_eq!(cache_use(d, Some(NEW), NEW, false, true, true), CacheUse::Render);
        // The modes that score cached frames only never render, --rerender or not.
        assert!(matches!(cache_use(d, Some(OLD), NEW, false, false, true), CacheUse::Refuse(_)));
        assert!(matches!(cache_use(d, None, NEW, false, false, false), CacheUse::Refuse(_)));
    }
}

#[cfg(test)]
mod tests {
    use super::floor_pattern;
    use vigil_core::state::PersonState::{LyingInBed, LyingOnFloor, SittingOnFloor, Standing, WalkingWithAid};

    /// `--real-trace` names its model on every line (`model_sha256`), beside
    /// the keys tools/perception/sync_web.py reads, so that the report's
    /// urFallTrace is bound to the shipped int8 (finding E-18).
    #[test]
    fn a_trace_line_names_its_model() {
        let sha = "ab".repeat(32);
        let line = super::trace_row("fall-01", 7, 0.25, -1, vec![serde_json::json!({ "track": 0 })], "LyingInBed".into(), &sha);
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        let keys: Vec<&str> = v.as_object().unwrap().keys().map(|k| k.as_str()).collect();
        assert_eq!(keys, ["frame", "label", "model_sha256", "people", "resident_state", "sequence", "t"]);
        assert_eq!((v["model_sha256"].as_str(), v["sequence"].as_str(), v["frame"].as_u64()), (Some(sha.as_str()), Some("fall-01"), Some(7)));
        assert!(!line.contains('\n'), "one JSON line");
    }

    /// The trace's two patterns are the on/off mode's floorHeld and
    /// floorMisread: the reading without the rules right, theirs a wrong floor state.
    #[test]
    fn the_two_patterns() {
        assert_eq!(floor_pattern(WalkingWithAid, LyingOnFloor, Some(WalkingWithAid)), Some("floorHeld"));
        assert_eq!(floor_pattern(LyingOnFloor, SittingOnFloor, Some(LyingOnFloor)), Some("floorMisread"));
        assert_eq!(floor_pattern(Standing, LyingOnFloor, Some(WalkingWithAid)), None, "both wrong");
        assert_eq!(floor_pattern(LyingOnFloor, LyingOnFloor, Some(LyingOnFloor)), None, "both right");
        assert_eq!(floor_pattern(Standing, LyingInBed, Some(Standing)), None, "not a floor state");
        assert_eq!(floor_pattern(Standing, LyingOnFloor, None), None, "no resident");
    }

    /// Part B's paragraph has each value in its own place: the excluded and
    /// replacement visits by name, the 1.1 s and 1.5 s windows, the 1 m
    /// match (79919f90's page printed "(1.1r)" and "within v s").
    #[test]
    fn the_part_b_paragraph_puts_each_value_in_its_place() {
        let p = super::part_b_paragraph(48);
        for want in [
            "48 visits (8 residents × 3 seeds",
            "Visits visit00, visit01, visit06, visit19 ran in the tool's smoke test",
            "on a fresh seed (visit00r, visit01r, visit06r, visit19r)",
            "`InBathroom` within 1.1 s of the first such frame",
            "left within 1.5 s of the true exit",
            "within 1 m of the true one",
        ] {
            assert!(p.contains(want), "missing {want:?} in {p}");
        }
        assert!(!p.contains("1.1r") && !p.contains("within v s"), "{p}");
    }

    /// The page's not-kept column counts only visits whose identity was
    /// judged: one judged and kept, one judged and lost, one never judged
    /// (InBathroom not on at the true exit) give 1.
    #[test]
    fn the_not_kept_column_counts_only_judged_visits() {
        use vigil_perception_lab::door_leaf::Visit;
        let kept = Visit { left: true, identity: true, return_after_s: Some(1.2), ..Visit::default() };
        let lost = Visit { left: true, identity: false, return_after_s: Some(1.2), ..Visit::default() };
        let unjudged = Visit::default();
        assert_eq!(super::not_kept(&[kept, lost, unjudged]), 1);
        assert_eq!(super::not_kept(&[unjudged; 10]), 0);
    }

    /// The door-leaf check's path on real frames: one of the smoke tests'
    /// visits (`door_leaf::smoke_visits`, in no registered set; VIGIL_VISIT,
    /// default 0) rendered in one of Part B's conditions (VIGIL_CONDITION,
    /// default "as scripted"), through the product path (`run_configs`, the
    /// defaults), counted and scored, with the visit's states and positions
    /// printed to read it by. It checks that the path runs and keeps every
    /// frame, not what the model reads.
    #[test]
    #[ignore = "renders a visit and runs the model: VIGIL_MODEL=<VigilNet2 INT8> cargo test --release -p vigil-perception-lab --bin vigil_perception_eval -- --ignored --nocapture"]
    fn a_rendered_visit_runs_through_the_product_path_and_is_scored() {
        use super::*;
        let model = PathBuf::from(std::env::var("VIGIL_MODEL").expect("VIGIL_MODEL: the model to run"));
        let k: usize = std::env::var("VIGIL_VISIT").map_or(0, |v| v.parse().expect("VIGIL_VISIT: a visit number"));
        let name = std::env::var("VIGIL_CONDITION").unwrap_or_else(|_| "as scripted".into());
        let cond = door_leaf::conditions(Part::B).find(|c| c.name == name).expect("VIGIL_CONDITION: a Part B condition");
        let lab = Lab::world().unwrap();
        let mut base = door_leaf::smoke_visits(&lab).unwrap();
        track_bodies(&mut base[k..k + 1]);
        let seed_base = door_leaf::SMOKE_SEED_BASE;
        let eps = door_leaf::with_door(&base[k..k + 1], cond.door);
        let (offsets, total) = offsets_of(&eps);
        let frames = render_frames(&lab, &eps, &[0], seed_base).unwrap();
        assert_eq!(frames.len(), total * PX);
        let set = EpisodeSet { episodes: eps, frames, offsets };
        let run = run_configs(&lab, &model, &set, &[PerceptionConfig::default()]).unwrap().pop().unwrap();
        let r = &run.episodes[0];
        assert!(r.people.len() == total && r.confirmed.len() == total && r.truth.len() == total);
        let c = door_leaf::people_counts(&set.episodes[0], &r.seen());
        assert_eq!(c.frames as usize, total);
        let v = door_leaf::visit_of(&set.episodes[0], &r.truth, &r.confirmed, &r.seen()).unwrap();
        eprintln!("{total} frames, {c:?}, {v:?}, near the leaf {}", door_leaf::frames_near_leaf(&set.episodes));
        // The three state series as runs (first frame, state), to read the visit by.
        let runs = |v: Vec<String>| {
            let mut out: Vec<(usize, String)> = Vec::new();
            for (i, s) in v.into_iter().enumerate() {
                if out.last().is_none_or(|l| l.1 != s) {
                    out.push((i, s));
                }
            }
            out.iter().map(|(i, s)| format!("{i}:{s}")).collect::<Vec<_>>().join(" ")
        };
        eprintln!("truth     {}", runs(r.truth.iter().map(|s| format!("{s:?}")).collect()));
        eprintln!("perceived {}", runs(r.states.iter().map(|s| format!("{s:?}")).collect()));
        eprintln!("confirmed {}", runs(r.confirmed.iter().map(|s| format!("{s:?}")).collect()));
        eprintln!("people    {}", runs(r.people.iter().map(|s| format!("{}", s.len())).collect()));
        // Around the true entry and exit: the true resident against what is perceived.
        let inside = |s: &Option<vigil_core::state::PersonState>| *s == Some(vigil_core::state::PersonState::InBathroom);
        let e = r.truth.iter().position(inside).unwrap();
        let x = e + r.truth[e..].iter().position(|s| !inside(s)).unwrap();
        let room = RoomContext::from_layout(&lab.layout, lab.stage.places.standing_at_bed, lab.stage.places.mattress_m);
        for i in (e.saturating_sub(12)..e + 3).chain(x.saturating_sub(2)..(x + 10).min(total)) {
            let f = &set.episodes[0].frames[i];
            let p = f.people.iter().find(|q| q.role == vigil_core::state::Role::Resident).unwrap().position;
            let seen: Vec<String> = r.people[i].iter().map(|q| format!("{}{}", if q.resident { "R" } else { "S" }, q.position.map_or("-".into(), |a| format!("({:.2},{:.2}) door {:.2}", a[0], a[1], room.dist_to_bathroom_door(a))))).collect();
            eprintln!("{i:4} truth ({:.2},{:.2}) door {:.2} {:?} | {:?} | {}", p[0], p[1], room.dist_to_bathroom_door(p), r.truth[i], r.states[i], seen.join(" "));
        }
    }
}
