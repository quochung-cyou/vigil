//! vigil_perception_data's overlap flags on small synthetic frame sets: the
//! real-video plan's proof (RV.2.3, `--overlap --held NAME=FILE --fit
//! NAME=FILE`) and today's `--overlap`, unchanged when neither is given.
//!
//! Each frame is 320 × 180: a graded room with a little noise and a bright
//! box whose place names the scene (as overlap.rs's own test frames).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const W: usize = 320;
const H: usize = 180;

/// Scene `box_at` (the box's left edge, px) with noise `seed`.
fn frame(seed: u32, box_at: usize) -> Vec<u8> {
    (0..W * H)
        .map(|i| {
            let (x, y) = (i % W, i / W);
            let noise = (((i as u32) ^ seed.wrapping_mul(0x9e37_79b9)).wrapping_mul(2_654_435_761) >> 29) as u8;
            if (box_at..box_at + 30).contains(&x) && (60..120).contains(&y) {
                200
            } else {
                60 + (y / 30) as u8 * 5 + noise
            }
        })
        .collect()
}

fn write(path: &Path, frames: &[Vec<u8>]) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, frames.concat()).unwrap();
    path.to_path_buf()
}

fn run(args: &[&str]) -> (Output, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_vigil_perception_data")).args(args).output().expect("vigil_perception_data runs");
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out, text)
}

#[test]
fn the_overlap_flags_on_small_frame_sets() {
    let dir = std::env::temp_dir().join(format!("vigil-overlap-flags-{}", std::process::id()));
    let out = dir.join("data");
    write(&out.join("train/images.u8"), &[frame(1, 20), frame(1, 60)]);
    write(&out.join("val/images.u8"), &[frame(1, 100)]);
    write(&out.join("test/images.u8"), &[frame(1, 140)]);
    // Held A: train's first frame exactly, train's second 3 levels brighter, a new scene.
    let brighter: Vec<u8> = frame(1, 60).iter().map(|p| p + 3).collect();
    let a = write(&dir.join("a.u8"), &[frame(1, 20), brighter, frame(1, 180)]);
    let b = write(&dir.join("b.u8"), &[frame(2, 220)]);
    let x = write(&dir.join("x.u8"), &[frame(1, 260)]);
    let (o, s) = (out.to_str().unwrap(), |p: &PathBuf| p.to_str().unwrap().to_string());
    let (held_a, held_b, fit_x) = (format!("A={}", s(&a)), format!("B={}", s(&b)), format!("X={}", s(&x)));

    // The proof fails on A: an exact frame and one within 4 and 8 of train's.
    let (r, text) = run(&["--out", o, "--overlap", "--held", &held_a, "--fit", &fit_x]);
    assert!(!r.status.success(), "{text}");
    for line in [
        "A against train: 1 exact, 1 within 2, 2 within 4, 2 within 8 of 3 frames, e.g. (held, fit) within 8 [(0, 0), (1, 1)]",
        "A against val: 0 exact, 0 within 2, 0 within 4, 0 within 8 of 3 frames",
        "A against X: 0 exact, 0 within 2, 0 within 4, 0 within 8 of 3 frames",
        "2 held-out frames are within 8 levels of a frame fitted or chosen on",
    ] {
        assert!(text.contains(line), "{line:?} not in:\n{text}");
    }
    // B shares nothing with train, val or X: it passes.
    let (r, text) = run(&["--out", o, "--overlap", "--held", &held_b, "--fit", &fit_x]);
    assert!(r.status.success(), "{text}");
    assert!(text.contains("overlap: no held-out frame is within 8 levels of a frame fitted or chosen on (1 held-out sets, 3 fit sets"), "{text}");
    // Names are unique, --out's train and val among them; the flags need --overlap.
    let (r, text) = run(&["--out", o, "--overlap", "--held", &format!("train={}", s(&b))]);
    assert!(!r.status.success() && text.contains("two sets are named train"), "{text}");
    let (r, text) = run(&["--out", o, "--held", &held_b]);
    assert!(!r.status.success() && text.contains("--held and --fit name sets for --overlap"), "{text}");
    let (r, text) = run(&["--out", o, "--overlap", "--held", "A"]);
    assert!(!r.status.success() && text.contains("--held A: give NAME=FILE"), "{text}");

    // Today's --overlap, neither flag given: its own pairs and lines, passing here.
    let (r, text) = run(&["--out", o, "--overlap"]);
    assert!(r.status.success(), "{text}");
    for line in ["test against train: 0 exact, 0 near-identical of 1 frames (0 within 4, 0 within 8;", "val against train: 0 exact, 0 near-identical of 1 frames (0 within 4, 0 within 8;", "overlap: no held-out frame is (nearly) a frame fitted or chosen on"] {
        assert!(text.contains(line), "{line:?} not in:\n{text}");
    }
    assert!(!text.contains("A against"), "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
}
