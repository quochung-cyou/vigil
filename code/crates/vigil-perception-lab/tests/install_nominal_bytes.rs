//! Nominal renders stay byte-identical (the real-video plan,
//! docs/results/perception_realvideo_preregistration.md RV-A: "a test
//! renders the first frames of each split of M1's data command and of one
//! E2 visit before and after the row, and compares their bytes").
//!
//! "Before" is the commit row R1 was written on (a20cbbc7): the sha256s in
//! `PINS` were printed by this file run there. "After" is this build.
//!
//! - M1's data command (vigil_perception_data's header, the leaf retrain
//!   §2.1): `--scatter 0.5 --test-layout v2 --classes v2 --seed 12
//!   --door-random 0.3333333333333333`, with `--train 2 --val 2 --test 2`
//!   [D: few, as the test renders on the CPU; frame i is seeded by its split
//!   and i alone, so these are the full render's first two of each split].
//!   Every file it writes is pinned: the seven files of each split and
//!   dataset.json. It runs as the commit before ran it, and again with
//!   `--install v1` (the default, named).
//! - One E2 visit: E2-B's visit 0 (`e2::visits`), its camera built and seeded
//!   as vigil_perception_eval's `render_frames` builds it (`CeilingCamera::new`
//!   with the visit's variation, seed base × 20 + k), frames 0 to 2.
//! - `--install rv1` beside the same command without it: its nominal frames
//!   are v1's frames byte for byte, its spread frames' images are not.
//!
//! On a mismatch the test prints every line it computed: the pins are
//! copied from those lines, at the commit before.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use vigil_perception_lab::e2::{self, E2Set};
use vigil_perception_lab::stage::Lab;
use vigil_world::camera_node::CeilingCamera;

/// M1's data command, its counts cut to the first two frames of each split.
const M1_DATA: [&str; 16] = [
    "--train", "2", "--val", "2", "--test", "2", "--scatter", "0.5", "--test-layout", "v2", "--classes", "v2", "--seed", "12", "--door-random",
    "0.3333333333333333",
];
/// The files a split holds (dataset.rs).
const SPLIT_FILES: [&str; 7] = ["images.u8", "seg.u8", "posture.u8", "instance.u8", "depth.u16", "keypoints.f32", "meta.jsonl"];
/// E2-B's visit 0, its first frames.
const E2_FRAMES: usize = 3;

/// The lines this file printed at a20cbbc7, the commit before row R1
/// (2026-12-01). There the six images.u8 frames were also M1's data's
/// first two of each split byte for byte
/// (code/target-percv4/leaf-data-0b2522c1, rendered at 0b2522c1).
const PINS: &str = "
PIN data dataset.json 8aced1567f8c6d06718292cfe980895044bdb3dec2c28776e803851c4c71f142
PIN data train/images.u8 0b8a4e1ae0de86d8f97c738d7d54603a2c5169c8060e62cd69266b8243f14ae5
PIN data train/seg.u8 b34d4cf719f5c9a6e381e588862b0ab015b4c1d8a4426d599bc6fc9ba136ff12
PIN data train/posture.u8 3ac2196eb8e581d53c56499fc3b037116b57e8b0afb5b4a8ef7e79bde26bf485
PIN data train/instance.u8 ef362fe756e0d61d69f590eb38783d6286a320009b2856a8186daf4f4c265af6
PIN data train/depth.u16 09c5b0994e329f8f768fac537e7892f478e0fb0947c691f8402a53e211ed95b9
PIN data train/keypoints.f32 d235412728c6afdeedbf5304844c3b05fcd740e4e4b9d9242130cfb07e2e567b
PIN data train/meta.jsonl e90f3feaa5c32602d4b2075a672eb05571765daaedcd2c6c62f6621ecb121bc7
PIN data val/images.u8 ddc4da371721992bd91a1abe13cad897b3554e408498f8391eb047a6b77777e8
PIN data val/seg.u8 4d93bf487f6337f753a822f91bcdadad4f981ce6f46f2932059ca0eb54f70bea
PIN data val/posture.u8 66dd5be26a90ce96d870c1d4104cf88014e5820466adf6966a00da70982e89e9
PIN data val/instance.u8 55caf6b5576361c00a3369d44bf8933960ddeae924d96118dc5eed3f451f136a
PIN data val/depth.u16 b6651aa144ec1b08fa6e9bd88279a9aded994da415333c2d87b55501b8b0dc30
PIN data val/keypoints.f32 bc0f599ceb1771292f5f86393a8bd1a21064a616402cc836b9deb4971c9375d8
PIN data val/meta.jsonl 85030132944aca9da24acf4360f4f2e44dfc41607cc52c584f6a1cd0ce7a2aeb
PIN data test/images.u8 50180a500d9139a233752fe899cc1daf04baafde5d11429529eca4d08f7d843f
PIN data test/seg.u8 75179ff589d19cd5d20ee8c41e015645d69e94616353d625d7e97fd58a877caf
PIN data test/posture.u8 0d9f32612b32d265b4daef05909e00d423a3078e52231c15e99a3b3f86543458
PIN data test/instance.u8 cecae4ea40a730da18a8271f34283d029f27cad7dfd4fb7f15ab959abbd4d7af
PIN data test/depth.u16 1391d8854af300d8ef62a6f6abbd8fc3d84771e5c0c371bd0d3b1c9b1336eaa5
PIN data test/keypoints.f32 5b368a34f8bade91cbb25ea720f4de184dbe311b37afbfa9e0e00d95da8ee7cb
PIN data test/meta.jsonl c6b2e83d226f3c33ba91e0cdb0e1f65418a742acf47958fe68323541231f13d5
PIN e2 e2b00 0 5fadb825bc370965d89dbd935f37994f71044abf175d8c3f668b2f0522964c3c
PIN e2 e2b00 1 d51fbf5eac27c67a0b1efa4e06976c4c34a7e98e0b26f5f769e78b487381fc03
PIN e2 e2b00 2 481f1d70630fca8bba5df0c3ee028205cf68d8d6e6dfbdd4942ed0241588db24
";

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn scratch(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("vigil-install-nominal-{}-{tag}", std::process::id()))
}

/// The data command's files, one `PIN data FILE SHA256` line each.
fn data_lines(extra: &[&str], tag: &str) -> Vec<String> {
    let out = scratch(tag);
    let run = Command::new(env!("CARGO_BIN_EXE_vigil_perception_data"))
        .arg("--out")
        .arg(&out)
        .args(M1_DATA)
        .args(extra)
        .env_remove("VIGIL_OPTICS_BACKEND")
        .output()
        .expect("vigil_perception_data runs");
    assert!(run.status.success(), "vigil_perception_data {extra:?}: {}", String::from_utf8_lossy(&run.stderr));
    let read = |p: &Path| std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    let mut lines = vec![format!("PIN data dataset.json {}", sha(&read(&out.join("dataset.json"))))];
    for split in ["train", "val", "test"] {
        for f in SPLIT_FILES {
            lines.push(format!("PIN data {split}/{f} {}", sha(&read(&out.join(split).join(f)))));
        }
    }
    lines
}

/// E2-B's visit 0, frames 0 to `E2_FRAMES` - 1, one `PIN e2 ID FRAME SHA256` line each.
fn e2_lines() -> Vec<String> {
    let lab = Lab::world().expect("the lab of the World's apartment");
    let base = E2Set::B.seed_base();
    let visits = e2::visits(&lab, E2Set::B, base).expect("E2-B's visits");
    let (k, e) = (0usize, &visits[0]);
    let cam = CeilingCamera::new(&e.layout, &lab.robot, &lab.sensors, base * 20 + k as u64, e.variation).expect("the visit's camera");
    (0..E2_FRAMES).map(|i| format!("PIN e2 {} {i} {}", e.id, sha(&cam.capture(&e.frames[i], i as u32).pixels))).collect()
}

/// The computed lines against the pinned lines that start with `prefix`.
fn check(prefix: &str, lines: &[String]) {
    let want: Vec<&str> = PINS.lines().map(str::trim).filter(|l| l.starts_with(prefix)).collect();
    let got: Vec<&str> = lines.iter().map(String::as_str).collect();
    if got != want {
        for l in lines {
            println!("{l}");
        }
        panic!("the renders differ from the commit before (or are not pinned yet): {} lines computed, {} pinned", got.len(), want.len());
    }
}

/// M1's data command, as the commit before ran it: every file byte-identical.
#[test]
fn m1_data_commands_first_frames_are_the_commit_befores() {
    check("PIN data ", &data_lines(&[], "default"));
    std::fs::remove_dir_all(scratch("default")).unwrap();
}

/// The same with `--install v1` named: today's installs, bit for bit.
#[test]
fn install_v1_renders_the_commit_befores_bytes() {
    check("PIN data ", &data_lines(&["--install", "v1"], "v1"));
    std::fs::remove_dir_all(scratch("v1")).unwrap();
}

/// One E2 visit's first frames, byte-identical.
#[test]
fn an_e2_visits_first_frames_are_the_commit_befores() {
    check("PIN e2 ", &e2_lines());
}

/// `--install rv1` through the tool, against the same command without it
/// (RV.6 step 7's seed 28, six train frames [D: few, on the CPU]): its
/// dataset.json is v1's plus `"install": "rv1"`; each meta.jsonl row is v1's
/// plus its install draw, so every scene draw is v1's; a nominal frame's
/// seven files are v1's byte for byte and a spread frame's image is not; both
/// kinds occur; `--check` reports the draw's shares.
#[test]
fn install_rv1s_nominal_frames_are_v1s_and_its_spread_frames_are_not() {
    let args = ["--train", "6", "--val", "0", "--test", "0", "--seed", "28", "--scatter", "0.5", "--classes", "v2", "--door-random", "0.3333333333333333"];
    let render = |tag: &str, extra: &[&str]| {
        let out = scratch(tag);
        let run = Command::new(env!("CARGO_BIN_EXE_vigil_perception_data")).arg("--out").arg(&out).args(args).args(extra).env_remove("VIGIL_OPTICS_BACKEND").output().expect("vigil_perception_data runs");
        assert!(run.status.success(), "{extra:?}: {}", String::from_utf8_lossy(&run.stderr));
        (out, String::from_utf8_lossy(&run.stdout).into_owned())
    };
    let ((v1, _), (rv1, printed)) = (render("rv1-base", &[]), render("rv1", &["--install", "rv1"]));
    let json = |p: PathBuf| -> serde_json::Value { serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap() };
    let mut info = json(rv1.join("dataset.json"));
    assert_eq!(info.as_object_mut().unwrap().remove("install"), Some(serde_json::json!("rv1")));
    assert_eq!(info, json(v1.join("dataset.json")));
    let rows = |d: &Path| -> Vec<serde_json::Value> { std::fs::read_to_string(d.join("train/meta.jsonl")).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect() };
    let (a, b) = (rows(&v1), rows(&rv1));
    assert_eq!(a.len(), b.len());
    let per_frame = [("images.u8", W * H), ("seg.u8", W * H), ("posture.u8", W * H), ("instance.u8", W * H), ("depth.u16", 2 * W * H), ("keypoints.f32", 3 * 14 * 3 * 4)];
    let file = |d: &Path, f: &str| std::fs::read(d.join("train").join(f)).unwrap();
    let mut kinds = Vec::new();
    for (i, (x, mut y)) in a.into_iter().zip(b).enumerate() {
        let install = y.as_object_mut().unwrap().remove("install").expect("an install draw");
        assert_eq!(y, x, "frame {i}: the scene draws differ");
        let kind = install["kind"].as_str().unwrap().to_string();
        for (f, n) in per_frame {
            let same = file(&v1, f)[i * n..(i + 1) * n] == file(&rv1, f)[i * n..(i + 1) * n];
            match kind.as_str() {
                "nominal" => assert!(same, "frame {i}, nominal: its {f} is not v1's"),
                _ => assert!(f != "images.u8" || !same, "frame {i}, spread: its image is v1's"),
            }
        }
        kinds.push(kind);
    }
    assert!(kinds.iter().any(|k| k == "nominal") && kinds.iter().any(|k| k == "spread"), "{kinds:?}");
    let spread = kinds.iter().filter(|k| *k == "spread").count();
    assert!(printed.contains(&format!("train: install rv1: {spread} of 6 frames spread")), "{printed}");
    for d in [&v1, &rv1] {
        std::fs::remove_dir_all(d).unwrap();
    }
}

const W: usize = 320;
const H: usize = 180;
