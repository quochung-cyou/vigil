//! Render the labelled IR dataset for the room-node perception model.
//!
//! vigil_perception_data --out ../perception/data [--train 16000 --val 2000 --test 2000]
//!   [--seed 11] [--preview 12]
//!   [--scatter 0.5] [--test-layout v1|v2] [--classes v1|v2] [--check] [--manifest PATH]
//!   [--overlap [--held NAME=FILE]... [--fit NAME=FILE]...]
//!   [--door-random 0.3333333333333333] [--walker v1|v2] [--install v1|rv1]
//!
//! `--install rv1` installs the camera as the real-video plan's data does
//! (docs/results/perception_realvideo_preregistration.md RV-A,
//! sampler::InstallDraw::Rv1): half the frames today's installation
//! (`Variation`: mount, axis, LED, moon), the other half the spread: the
//! room built to a ceiling H in 2.30-2.70 m with the lens 0.04 m under it in
//! the same corner, the nominal axis turned by ±3° pitch and yaw, the image
//! rolled by ±2°, the lens blended between the equidistant and the
//! brief-matched Kannala–Brandt mapping (w in 0-1), its focal length scaled
//! by 0.97-1.03, the LED and the moon as today. Drawn from each frame's own
//! rng after its scene, so every draw v1 makes is the same. The labels come
//! from the camera drawn. In every split; each frame's draw is in
//! meta.jsonl (`install`), and `--check` reports the draw's shares and
//! ranges. v1, the default, is today's draw: its renders and files are as
//! before, byte for byte. M3 (RV.1.5):
//!   vigil_perception_data --out D3 --scatter 0.5 --test-layout v2 --classes v2 --seed 27 --door-random 0.3333333333333333 --install rv1
//!
//! `--walker v2` places the walking aid as M2's data does
//! (docs/results/perception_m2_preregistration.md W.1.2-W.1.3,
//! sampler::WalkerDraw::V2): on the product's rest poses
//! (walker_poses::rest_poses) half the time, at their places at any heading
//! a quarter, anywhere free at any heading a quarter, pushed 0.40 m ahead;
//! every pose clear of every item and wall, every person and the robot clear
//! of it, a third of the carers beside it. v1, the default, is M1's draw. In
//! every split; each frame's draw is in meta.jsonl (`walker_draw`). M2:
//!   vigil_perception_data --out D2 --scatter 0.5 --test-layout v2 --classes v2 --seed 23 --door-random 0.3333333333333333 --walker v2
//!
//! `--door-random p` turns the bathroom door's leaf to a random angle on
//! [0, π/2] in a share p of train and val frames, whoever is in the room
//! but clear of them, an angle that meets someone refused and drawn again
//! (sampler::sample_with_door_random); test keeps the residents' door. The
//! leaf retrain renders with p = 1/3
//! (docs/results/perception_leaf_retrain_preregistration.md §2.1):
//!   vigil_perception_data --out D --scatter 0.5 --test-layout v2 --classes v2 --seed 12 --door-random 0.3333333333333333
//! Each frame's door is in meta.jsonl: its angle, whether it was turned,
//! how many angles were refused, and whether every try was.
//!
//! `--manifest PATH` validates an existing dataset like `--check` and writes
//! PATH: dataset.json plus the size and sha256 of every split file (the
//! evidence a trained model is traced to).
//!
//! The apartment is the World's (`Lab::world`: vigil-world `apartment::build`).
//! Train and val use the apartment's furniture slightly moved per frame, and
//! with `--scatter p` (VigilNet v2: 0.5) a share p of their frames has the
//! room's armchair, lamp and plant anywhere free (sampler::scatter_layout);
//! test uses a held-out arrangement (`--test-layout`: v1's, or v2's, fixed
//! before v2 was trained) and its own seeds. `--classes v2` labels the
//! segmentation with v2's eight classes (floor, wall and chair apart). Every
//! dataset gets `dataset.json` (its segmentation classes and the arguments
//! it was made with). `--check` validates an existing dataset (file sizes
//! against meta.jsonl) and renders nothing.
//!
//! `--overlap` renders nothing either: it reports whether the held-out sets
//! share frames with the sets the model was fitted or chosen on
//! (vigil_perception_lab::overlap), exactly (the same pixels) or nearly (the
//! same scene up to sensor noise): test against train and val, the test
//! episodes (`episodes_test/frames.u8`, if cached) against train, val and
//! the validation episodes, and val against train. It fails on any exact
//! or near-identical held-out frame.
//!
//! `--overlap` with `--held NAME=FILE` and `--fit NAME=FILE` (each
//! repeatable; FILE is whole 320 × 180 frames back to back, a split's
//! images.u8 or an episode set's frames.u8) is the real-video plan's
//! overlap proof (RV.2.3) instead: the sets fitted or chosen on are `--out`'s
//! train and val (where present) and every `--fit`; each `--held` set is
//! checked against each of them, exactly and within 2, 4 and 8 grey levels.
//! It fails if any held-out frame is within 8 levels of a frame fitted or
//! chosen on ("nothing is scored").

use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::time::Instant;
use vigil_perception::spec::{CAMERA_H, CAMERA_W};
use vigil_perception_lab::dataset::SplitWriter;
use vigil_perception_lab::labels::MAX_PEOPLE;
use rand::Rng;
use vigil_perception_lab::sampler::{
    held_out_layout, held_out_layout_v2, install_meta, jitter_layout, sample_installed, scatter_layout, Draws, InstallDraw, WalkerDraw,
};
use vigil_perception_lab::stage::Lab;
use vigil_perception_lab::walker_poses;

struct Args {
    out: PathBuf,
    counts: [usize; 3],
    seed: u64,
    preview: usize,
    check: bool,
    /// Share of train/val frames with scattered furniture.
    scatter: f64,
    /// "v1" or "v2" held-out test arrangement.
    test_layout: String,
    /// "v1" or "v2" segmentation classes.
    classes: String,
    manifest: Option<PathBuf>,
    overlap: bool,
    /// Share of train/val frames with the bathroom leaf at a random angle
    /// (sampler::sample_with_door_random; the leaf retrain: 1/3).
    door_random: f64,
    /// "v1" (M1's) or "v2" (M2's) walker draw (sampler::WalkerDraw).
    walker: String,
    /// "v1" (today's) or "rv1" (the real-video plan's) install draw (sampler::InstallDraw).
    install: String,
    /// `--overlap`'s named held-out and fit sets (RV.2.3), NAME and FILE.
    held: Vec<(String, PathBuf)>,
    fit: Vec<(String, PathBuf)>,
}

/// One frame set from `path`, its size and read time printed (`file`: how it is shown).
fn read_set(name: &str, path: &Path, file: &str) -> Result<vigil_perception_lab::overlap::FrameSet, String> {
    let start = Instant::now();
    let s = vigil_perception_lab::overlap::FrameSet::read(name, path)?;
    println!("{name}: {} frames ({file}, {:.0} s)", s.len(), start.elapsed().as_secs_f64());
    Ok(s)
}

/// Held-out sets against the sets fitted or chosen on (`--overlap`).
fn overlap(out: &Path) -> Result<(), String> {
    use vigil_perception_lab::overlap::{block_order, consecutive_differences, shared, FrameSet, NEAR_DN, TOLERANCES_DN};
    let mut sets: Vec<FrameSet> = Vec::new();
    for (name, file) in [
        ("train", "train/images.u8"),
        ("val", "val/images.u8"),
        ("test", "test/images.u8"),
        ("episodes_val", "episodes_val/frames.u8"),
        ("episodes_test", "episodes_test/frames.u8"),
    ] {
        let p = out.join(file);
        if p.exists() {
            sets.push(read_set(name, &p, file)?);
        }
    }
    let get = |n: &str| sets.iter().find(|s| s.name == n);
    let order = block_order(&sets.iter().collect::<Vec<_>>());
    for name in ["episodes_val", "episodes_test"] {
        if let Some(s) = get(name) {
            let c = consecutive_differences(s);
            let q = |p: f64| c[((c.len() - 1) as f64 * p) as usize];
            println!(
                "{name}: consecutive frames' largest block difference p1 {:.2}, p10 {:.2}, p50 {:.2} levels (held poses: the noise floor; near = within {NEAR_DN})",
                q(0.01),
                q(0.10),
                q(0.50)
            );
        }
    }
    let mut leaks = 0usize;
    for (held, fit) in [
        ("test", "train"),
        ("test", "val"),
        ("episodes_test", "train"),
        ("episodes_test", "val"),
        ("episodes_test", "episodes_val"),
        ("val", "train"),
    ] {
        let (Some(h), Some(f)) = (get(held), get(fit)) else { continue };
        let start = Instant::now();
        let s = shared(f, h, &order);
        let (exact, (near, pairs)) = (s.exact, &s.within[0]);
        // The margin: how many would count at looser tolerances (reported, not failed on).
        let looser: Vec<String> = s.within[1..].iter().zip(&TOLERANCES_DN[1..]).map(|((n, _), t)| format!("{n} within {t}")).collect();
        println!(
            "{held} against {fit}: {exact} exact, {near} near-identical of {} frames{} ({}; {:.0} s)",
            h.len(),
            if pairs.is_empty() { String::new() } else { format!(", e.g. (held, fit) {pairs:?}") },
            looser.join(", "),
            start.elapsed().as_secs_f64()
        );
        leaks += exact + near;
    }
    if leaks > 0 {
        return Err(format!("{leaks} held-out frames are (nearly) frames fitted or chosen on"));
    }
    println!("overlap: no held-out frame is (nearly) a frame fitted or chosen on");
    Ok(())
}

/// The real-video plan's overlap proof (RV.2.3; `--overlap` with `--held`
/// and `--fit`): the sets fitted or chosen on are `out`'s train and val
/// (where present) and every `fit`; each `held` set against each, exactly
/// and within each of `TOLERANCES_DN` (2, 4 and 8 levels). An error if any
/// held-out frame is within the widest of a frame fitted or chosen on ("If
/// any held-out frame is within 8 levels of a frame fitted or chosen on,
/// nothing is scored"), or if two sets share a name.
fn overlap_named(out: &Path, held: &[(String, PathBuf)], fit: &[(String, PathBuf)]) -> Result<(), String> {
    use vigil_perception_lab::overlap::{proof, proof_leaks, FrameSet, TOLERANCES_DN};
    let own = ["train", "val"].into_iter().map(|s| (s.to_string(), out.join(s).join("images.u8"))).filter(|(_, p)| p.exists());
    let fit: Vec<(String, PathBuf)> = own.chain(fit.iter().cloned()).collect();
    let read = |sets: &[(String, PathBuf)]| sets.iter().map(|(n, p)| read_set(n, p, &p.display().to_string())).collect::<Result<Vec<FrameSet>, String>>();
    let (fit, held) = (read(&fit)?, read(held)?);
    let start = Instant::now();
    let pairs = proof(&fit, &held)?;
    let widest = TOLERANCES_DN[TOLERANCES_DN.len() - 1];
    for (h, f, s) in &pairs {
        let at: Vec<String> = s.within.iter().zip(TOLERANCES_DN).map(|((n, _), t)| format!("{n} within {t}")).collect();
        let e = &s.within[TOLERANCES_DN.len() - 1].1;
        let frames = held.iter().find(|x| &x.name == h).map_or(0, FrameSet::len);
        let example = if e.is_empty() { String::new() } else { format!(", e.g. (held, fit) within {widest} {e:?}") };
        println!("{h} against {f}: {} exact, {} of {frames} frames{example}", s.exact, at.join(", "));
    }
    let leaks = proof_leaks(&pairs);
    if leaks > 0 {
        return Err(format!("{leaks} held-out frames are within {widest} levels of a frame fitted or chosen on (counted per pair of sets): nothing is scored"));
    }
    println!(
        "overlap: no held-out frame is within {widest} levels of a frame fitted or chosen on ({} held-out sets, {} fit sets, {:.0} s)",
        held.len(),
        fit.len(),
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

fn parse() -> Result<Args, String> {
    let mut a = Args {
        out: "../perception/data".into(),
        counts: [16000, 2000, 2000],
        seed: 11,
        preview: 0,
        check: false,
        scatter: 0.0,
        test_layout: "v1".into(),
        classes: "v1".into(),
        manifest: None,
        overlap: false,
        door_random: 0.0,
        walker: "v1".into(),
        install: "v1".into(),
        held: Vec::new(),
        fit: Vec::new(),
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut val = || it.next().ok_or(format!("{k} needs a value"));
        match k.as_str() {
            "--out" => a.out = val()?.into(),
            "--train" => a.counts[0] = val()?.parse().map_err(|e| format!("--train: {e}"))?,
            "--val" => a.counts[1] = val()?.parse().map_err(|e| format!("--val: {e}"))?,
            "--test" => a.counts[2] = val()?.parse().map_err(|e| format!("--test: {e}"))?,
            "--seed" => a.seed = val()?.parse().map_err(|e| format!("--seed: {e}"))?,
            "--preview" => a.preview = val()?.parse().map_err(|e| format!("--preview: {e}"))?,
            "--scatter" => a.scatter = val()?.parse().map_err(|e| format!("--scatter: {e}"))?,
            "--test-layout" => a.test_layout = val()?,
            "--classes" => a.classes = val()?,
            "--manifest" => a.manifest = Some(val()?.into()),
            "--check" => a.check = true,
            "--overlap" => a.overlap = true,
            "--door-random" => a.door_random = val()?.parse().map_err(|e| format!("--door-random: {e}"))?,
            "--walker" => a.walker = val()?,
            "--install" => a.install = val()?,
            "--held" => a.held.push(vigil_perception_lab::overlap::named_file(&val()?).map_err(|e| format!("--held {e}"))?),
            "--fit" => a.fit.push(vigil_perception_lab::overlap::named_file(&val()?).map_err(|e| format!("--fit {e}"))?),
            "-h" | "--help" => return Err("see the header of vigil_perception_data.rs".into()),
            o => return Err(format!("unknown argument {o}")),
        }
    }
    if !a.overlap && !(a.held.is_empty() && a.fit.is_empty()) {
        return Err("--held and --fit name sets for --overlap".into());
    }
    InstallDraw::parse(&a.install)?;
    Ok(a)
}

const SPLITS: [&str; 3] = ["train", "val", "test"];

fn check(out: &Path) -> Result<(), String> {
    let px = CAMERA_W * CAMERA_H;
    for split in SPLITS {
        let dir = out.join(split);
        let meta = std::fs::read_to_string(dir.join("meta.jsonl"))
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        let n = meta.lines().count();
        for (file, per) in [
            ("images.u8", px),
            ("seg.u8", px),
            ("posture.u8", px),
            ("keypoints.f32", MAX_PEOPLE * 14 * 3 * 4),
        ] {
            let len = std::fs::metadata(dir.join(file))
                .map_err(|e| format!("{split}/{file}: {e}"))?
                .len() as usize;
            if len != n * per {
                return Err(format!("{split}/{file}: {len} bytes, expected {n} × {per}"));
            }
        }
        // v2 files: both or neither (datasets written before v2 have neither).
        let v2: Vec<bool> = ["instance.u8", "depth.u16"]
            .iter()
            .map(|f| dir.join(f).exists())
            .collect();
        if v2[0] != v2[1] {
            return Err(format!("{split}: has only one of instance.u8 and depth.u16"));
        }
        if v2[0] {
            for (file, per) in [("instance.u8", px), ("depth.u16", 2 * px)] {
                let len = std::fs::metadata(dir.join(file))
                    .map_err(|e| format!("{split}/{file}: {e}"))?
                    .len() as usize;
                if len != n * per {
                    return Err(format!("{split}/{file}: {len} bytes, expected {n} × {per}"));
                }
            }
        }
        println!("{split}: {n} frames OK");
        // The install draw's shares and ranges (RV.1.5's audit), when the frames have one (`--install rv1`).
        if let Some(line) = vigil_perception_lab::sampler::install_audit(&meta).map_err(|e| format!("{split}: {e}"))? {
            println!("{split}: {line}");
        }
    }
    Ok(())
}

fn write_preview(dir: &Path, i: usize, pixels: &[u8], seg: &[u8]) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    // IR on the left, segmentation (scaled grey levels) on the right.
    let (w, h) = (CAMERA_W, CAMERA_H);
    let mut both = vec![0u8; 2 * w * h];
    for y in 0..h {
        both[y * 2 * w..y * 2 * w + w].copy_from_slice(&pixels[y * w..(y + 1) * w]);
        for x in 0..w {
            // Eight classes at most (v2): class k at grey k × 36.
            both[y * 2 * w + w + x] = seg[y * w + x].min(7) * 36;
        }
    }
    vigil_optics::outputs::write_png(
        &dir.join(format!("{i:03}.png")),
        2 * w,
        h,
        png::ColorType::Grayscale,
        png::BitDepth::Eight,
        None,
        &both,
    )
    .map_err(|e| e.to_string())
}

/// Validate the dataset and write its manifest: dataset.json and each file's size and sha256.
fn manifest(out: &Path, path: &Path) -> Result<(), String> {
    use sha2::Digest;
    check(out)?;
    let info: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(out.join("dataset.json")).map_err(|e| format!("dataset.json: {e}"))?,
    )
    .map_err(|e| format!("dataset.json: {e}"))?;
    let mut files = serde_json::Map::new();
    for split in SPLITS {
        for f in ["images.u8", "seg.u8", "posture.u8", "instance.u8", "depth.u16", "keypoints.f32", "meta.jsonl"] {
            let p = out.join(split).join(f);
            if let Ok(bytes) = std::fs::read(&p) {
                files.insert(
                    format!("{split}/{f}"),
                    serde_json::json!({"bytes": bytes.len(), "sha256": format!("{:x}", sha2::Sha256::digest(&bytes))}),
                );
            }
        }
    }
    let m = serde_json::json!({"dataset": info, "files": files});
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, serde_json::to_string_pretty(&m).map_err(|e| e.to_string())? + "\n")
        .map_err(|e| e.to_string())?;
    println!("wrote {} ({} files)", path.display(), files.len());
    Ok(())
}

fn main() -> Result<(), String> {
    let a = parse()?;
    if let Some(p) = &a.manifest {
        return manifest(&a.out, p);
    }
    if a.overlap && (!a.held.is_empty() || !a.fit.is_empty()) {
        return overlap_named(&a.out, &a.held, &a.fit);
    }
    if a.overlap {
        return overlap(&a.out);
    }
    if a.check {
        return check(&a.out);
    }
    let mut lab = Lab::world()?;
    let classes: &[&str] = match a.classes.as_str() {
        "v1" => &vigil_perception::spec::SEG_CLASSES,
        "v2" => &vigil_perception::spec::SEG_CLASSES_V2,
        o => return Err(format!("--classes {o}: use v1 or v2")),
    };
    lab.v2_classes = a.classes == "v2";
    std::fs::create_dir_all(&a.out).map_err(|e| e.to_string())?;
    // The apartment the frames are drawn in: the World's layout, by the
    // sha256 of its JSON.
    let layout_sha256 = {
        use sha2::Digest;
        let json = serde_json::to_vec(&lab.layout).map_err(|e| e.to_string())?;
        format!("{:x}", sha2::Sha256::digest(&json))
    };
    let info = serde_json::json!({
        "segClasses": classes,
        "depth": "depth.u16: range along each pixel's ray, mm, 0 = no surface",
        "instance": "instance.u8: index of the person (meta.jsonl order) on person pixels, 255 elsewhere",
        "layout": "vigil-world apartment::build() (the World's apartment)",
        "layoutSha256": layout_sha256,
        "counts": a.counts,
        "seed": a.seed,
        "scatter": a.scatter,
        "doorRandom": a.door_random,
        "testLayout": a.test_layout,
        "classes": a.classes,
    });
    // M2's walker draw only when asked: v1's dataset.json stays as it was.
    let mut info = info;
    let walker = match a.walker.as_str() {
        "v1" => WalkerDraw::V1,
        "v2" => {
            info["walker"] = serde_json::json!("v2");
            // The rest poses and D-30's standing-point probe (the M2 registration W.1.2).
            let apt = vigil_world::apartment::build();
            let mut poses = walker_poses::rest_poses(&apt, &lab.stage.room);
            poses.extend(walker_poses::probe_poses(&apt));
            WalkerDraw::V2(poses)
        }
        o => return Err(format!("--walker {o}: use v1 or v2")),
    };
    // The real-video plan's install draw only when asked: v1's dataset.json stays as it was.
    let install = InstallDraw::parse(&a.install)?;
    if install == InstallDraw::Rv1 {
        info["install"] = serde_json::json!("rv1");
    }
    std::fs::write(
        a.out.join("dataset.json"),
        serde_json::to_string_pretty(&info).map_err(|e| e.to_string())? + "\n",
    )
    .map_err(|e| e.to_string())?;
    let held_out = match a.test_layout.as_str() {
        "v1" => held_out_layout(&lab.layout)?,
        "v2" => held_out_layout_v2(&lab.layout)?,
        o => return Err(format!("--test-layout {o}: use v1 or v2")),
    };
    let test_name = if a.test_layout == "v1" {
        "held-out"
    } else {
        "held-out-v2"
    };
    if !(0.0..=1.0).contains(&a.scatter) {
        return Err("--scatter takes a share in 0..1".into());
    }
    if !(0.0..=1.0).contains(&a.door_random) {
        return Err("--door-random takes a share in 0..1".into());
    }
    let mut dropped = [0usize; 3];
    for (si, split) in SPLITS.iter().enumerate() {
        let n = a.counts[si];
        let seed = a.seed * 1000 + si as u64;
        let start = Instant::now();
        let mut writer = SplitWriter::create(&a.out, split)?;
        // Draws the layouts' checks refused (sampler::arrangement_faults), by arrangement.
        let (mut scattered, mut jittered) = (Draws::default(), Draws::default());
        const CHUNK: usize = 512;
        for c0 in (0..n).step_by(CHUNK) {
            let items: Vec<_> = (c0..(c0 + CHUNK).min(n))
                .into_par_iter()
                .map(|i| {
                    let mut rng = ChaCha8Rng::seed_from_u64(
                        seed.wrapping_mul(1_000_003).wrapping_add(i as u64),
                    );
                    let mut draws = Draws::default();
                    let (layout, name) = if *split == "test" {
                        (held_out.clone(), test_name)
                    } else if a.scatter > 0.0 && rng.gen_bool(a.scatter) {
                        (
                            scatter_layout(&lab.layout, &lab.stage.room, &mut rng, &mut draws)?,
                            "scattered",
                        )
                    } else {
                        (
                            jitter_layout(&lab.layout, &lab.stage.room, &mut rng, &mut draws)?,
                            "jittered",
                        )
                    };
                    // Test keeps the residents' door: it measures the realistic one.
                    let door_random = if *split == "test" { 0.0 } else { a.door_random };
                    // A scene the sampler could not draw with its door clear of everyone is dropped.
                    // The install after the whole scene, from the same rng (v1 draws nothing).
                    let Some((s, spread)) = sample_installed(&lab.stage, &layout, &mut rng, door_random, &walker, install) else { return Ok(None) };
                    lab.capture_installed(&s, spread.as_ref(), seed, i as u32)
                        .map(|(cap, labels)| Some((s, cap.pixels, labels, name, draws, spread)))
                })
                .collect::<Result<Vec<_>, String>>()?;
            dropped[si] += items.iter().filter(|x| x.is_none()).count();
            let items: Vec<_> = items.into_iter().flatten().collect();
            for (_, _, _, name, d, _) in &items {
                if *name == "scattered" { scattered.add(d) } else { jittered.add(d) }
            }
            for (k, (s, pixels, labels, name, _, spread)) in items.iter().enumerate() {
                if c0 + k < a.preview {
                    write_preview(
                        &a.out.join("preview").join(split),
                        c0 + k,
                        pixels,
                        &labels.seg,
                    )?;
                }
                match install {
                    InstallDraw::V1 => writer.write(pixels, labels, s, name)?,
                    InstallDraw::Rv1 => writer.write_installed(pixels, labels, s, name, install_meta(spread.as_ref()))?,
                }
            }
            eprint!("\r{split}: {}/{n}", (c0 + CHUNK).min(n));
        }
        let count = writer.finish()?;
        eprintln!(
            "\r{split}: {count} frames in {:.0} s, {} dropped (no scene with the door clear of everyone in {} tries)",
            start.elapsed().as_secs_f64(),
            dropped[si],
            vigil_perception_lab::sampler::SCENE_TRIES
        );
        for (what, d) in [("scattered", scattered), ("jittered", jittered)] {
            if d.drawn > 0 {
                eprintln!(
                    "{split}, {what}: {} candidate places drawn, {} refused by the layouts' checks ({:.1} %), {} items left where they stood",
                    d.drawn,
                    d.refused,
                    100.0 * d.refused as f64 / d.drawn as f64,
                    d.kept
                );
            }
        }
    }
    // The frames dropped per split go beside the arguments (a dropped frame has no meta.jsonl row).
    let path = a.out.join("dataset.json");
    let mut info: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    info["droppedFrames"] = serde_json::json!({ "train": dropped[0], "val": dropped[1], "test": dropped[2] });
    std::fs::write(&path, serde_json::to_string_pretty(&info).map_err(|e| e.to_string())? + "\n").map_err(|e| e.to_string())?;
    check(&a.out)
}
