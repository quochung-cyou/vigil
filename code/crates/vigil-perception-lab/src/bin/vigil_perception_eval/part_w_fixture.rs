//! Part W's scoring run on a small fixture, for the test that holds its
//! outputs to the bytes the code before REALVIDEO's row R1 (656cc724) wrote
//! (part_w.rs `tests::the_scorer_writes_what_it_wrote_before_r1`).
//!
//! The fixture is Part W's six sets as `--part-w-score` reads them, drawn
//! by Part W's own builders on seeds of their own
//! (`wsets::score_fixture_base`, inside `wsets::SCORE_FIXTURE_SEEDS`, clear
//! of every registered range), and cut small by `cut`: W-NA's first
//! `NA_EPISODES` episodes, each to `NA_FRAMES` frames from `NA_LEAD` before
//! the resident first stands up (else their first change of state), so the
//! posture seam has switches; every other set's first visit, to
//! three windows of `VISIT_FRAMES` frames, from `VISIT_LEAD` before the
//! resident's first frame in the bathroom, before their first frame out of
//! it and before they next sit down (so every scorer finds an entry and an
//! exit, and the seam a switch; time jumps between them). No registered
//! set, cache or seed is read, rendered or scored, and M2 never runs.
//!
//! `child` is the run, in a process of its own (this test binary again,
//! `outputs` starts it), so its stdout is the process's: every cache
//! rendered by the code's own render (`--part-w-render`'s, at a fixed
//! provenance); the pins read from what it wrote; then one scoring run,
//! `--models M1,M2` with the shipped INT8 (Part E's M1 pin) as M1 and, in
//! M2's place, a stand-in pinned for the run (`stand_in`: the shipped FP32,
//! M1 at fp32, one weight tensor halved, so the two columns differ; the
//! shipped FP32 alone agrees with the INT8 on every number the fixture's
//! page prints). `outputs` returns the lines the test compares: the two
//! models' sha256; each cache's frames and its three files' sha256; the
//! scorer's stdout, its two files (--out-md, --out-json)
//! and its exit status with the error line main prints; and every stderr
//! line, its load average cut off. The progress line row R1 rewrote is
//! compared without its last clause (", M1 and M2" before, ", 2 models"
//! after): the one difference the row has.

use super::*;
use std::io::Write as _;
use vigil_core::state::{PersonState, Role};
use vigil_perception_lab::wsets;

/// The environment variable that makes the test binary the child: the
/// fixture's folder.
pub(super) const CHILD: &str = "VIGIL_PART_W_FIXTURE_DIR";
/// W-NA's episodes kept (two kinds, both arrangements), and their frames.
const NA_EPISODES: usize = 2;
const NA_FRAMES: usize = 30;
const NA_LEAD: usize = 6;
/// Each other set's one visit: three windows of this many frames, from
/// `VISIT_LEAD` before the entry, the exit and the sitting down after it.
const VISIT_FRAMES: usize = 20;
const VISIT_LEAD: usize = 6;
/// The renders' provenance (`--part-w-provenance`), as an export tree's.
const PROVENANCE: &str = "0000000000000000000000000000000000000000+0000000000000000000000000000000000000000000000000000000000000000";
const BEGIN: &str = "\u{1}part-w-score begins\n";
const END: &str = "\u{1}part-w-score ends\n";
/// The scorer's two files.
const FILES: [&str; 2] = ["w32.md", "w32.json"];

fn repo(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").join(rel)
}

/// M1, the shipped INT8 (Part E's M1 pin); and the shipped FP32 (M1 at
/// fp32), the source of the stand-in for M2 (`stand_in`).
fn models() -> [PathBuf; 2] {
    [repo("perception/models/vigilnet_int8.onnx"), repo("perception/models/vigilnet_fp32.onnx")]
}

/// The stand-in's weights: its largest float initializer scaled by this.
const STAND_IN_SCALE: f32 = 0.5;
/// The stand-in for M2, written into the fixture's folder with its sidecar.
const STAND_IN: &str = "stand_in.onnx";

/// The fields of one protobuf message `b`: (field number, wire type, the
/// value's bytes; a length-delimited value's without its length).
fn fields(b: &[u8]) -> Result<Vec<(u64, u64, std::ops::Range<usize>)>, String> {
    fn varint(b: &[u8], i: &mut usize) -> Result<u64, String> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *b.get(*i).ok_or("a truncated varint")?;
            *i += 1;
            v |= u64::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Ok(v);
            }
        }
        Err("a varint over 10 bytes".into())
    }
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let key = varint(b, &mut i)?;
        let start = i;
        match key & 7 {
            0 => {
                varint(b, &mut i)?;
            }
            1 => i += 8,
            2 => {
                let n = varint(b, &mut i)? as usize;
                let s = i;
                i += n;
                out.push((key >> 3, 2, s..i));
                continue;
            }
            5 => i += 4,
            w => return Err(format!("wire type {w}")),
        }
        out.push((key >> 3, key & 7, start..i));
    }
    if i != b.len() {
        return Err("a field past the message's end".into());
    }
    Ok(out)
}

/// M1 at fp32 with its largest float initializer's weights (ONNX
/// ModelProto.graph = 7, GraphProto.initializer = 5, TensorProto.data_type
/// = 2 being FLOAT = 1, raw_data = 9) scaled by `STAND_IN_SCALE`: a model
/// whose runs differ from M1's, so the page's M1 and M2 columns differ and a
/// model swapped for the other shows. The file keeps its every length.
fn stand_in(fp32: &[u8]) -> Result<Vec<u8>, String> {
    let at = |r: &std::ops::Range<usize>, base: usize| base + r.start..base + r.end;
    let graph = fields(fp32)?.into_iter().find(|f| f.0 == 7 && f.1 == 2).ok_or("no graph")?.2;
    let mut largest: Option<std::ops::Range<usize>> = None;
    for (field, wire, r) in fields(&fp32[graph.clone()])? {
        if (field, wire) != (5, 2) {
            continue;
        }
        let t = at(&r, graph.start);
        let tf = fields(&fp32[t.clone()])?;
        let float = tf.iter().any(|f| f.0 == 2 && f.1 == 0 && fp32[at(&f.2, t.start)] == [1]);
        if let Some(raw) = tf.iter().find(|f| f.0 == 9 && f.1 == 2).filter(|_| float) {
            let raw = at(&raw.2, t.start);
            if largest.as_ref().is_none_or(|l| raw.len() > l.len()) {
                largest = Some(raw);
            }
        }
    }
    let raw = largest.ok_or("no float initializer with raw data")?;
    let mut out = fp32.to_vec();
    for c in out[raw].chunks_exact_mut(4) {
        let v = f32::from_le_bytes([c[0], c[1], c[2], c[3]]) * STAND_IN_SCALE;
        c.copy_from_slice(&v.to_le_bytes());
    }
    Ok(out)
}

/// The resident's true state in a frame.
fn resident(f: &vigil_contract::WorldFrame) -> Option<PersonState> {
    f.people.iter().find(|p| p.role == Role::Resident).map(|p| p.truth_state)
}

/// The frames of `e` in the windows `(first, count)` (as many as it has, in
/// order, a frame in two windows once), its truth with them. Between two
/// windows apart the episode's time jumps, as it would across a gap.
fn windows(e: Episode, ws: &[(usize, usize)]) -> Episode {
    let keep: std::collections::BTreeSet<usize> = ws.iter().flat_map(|&(first, n)| first..(first + n).min(e.frames.len())).collect();
    let frames = keep.iter().map(|&i| e.frames[i].clone()).collect();
    let truth = keep.iter().map(|&i| e.truth[i]).collect();
    Episode { frames, truth, ..e }
}

/// Whether the resident is upright in frame `i` of `e`.
fn upright(e: &Episode, i: usize) -> bool {
    matches!(resident(&e.frames[i]), Some(PersonState::Standing | PersonState::Walking | PersonState::WalkingWithAid))
}

/// The first frame the resident stands up in (upright after a frame not),
/// else their first change of state, else 0.
fn stands_up(e: &Episode) -> usize {
    let up = (1..e.frames.len()).find(|&i| upright(e, i) && !upright(e, i - 1));
    up.or_else(|| (1..e.frames.len()).find(|&i| resident(&e.frames[i]) != resident(&e.frames[0]))).unwrap_or(0)
}

/// The first frame after `from` the resident sits or lies down in (not
/// upright after a frame upright), else the episode's end.
fn sits_down(e: &Episode, from: usize) -> usize {
    (from.max(1)..e.frames.len()).find(|&i| !upright(e, i) && upright(e, i - 1)).unwrap_or(e.frames.len())
}

/// A set drawn on the fixture's seeds, cut to the fixture's size; any other
/// set as built. Called by `episodes` (test builds only) on every set.
pub(super) fn cut(seed_base: u64, eps: Vec<Episode>) -> Vec<Episode> {
    let Some(set) = WSet::ALL.into_iter().find(|s| wsets::score_fixture_base(*s) == seed_base) else {
        return eps;
    };
    if set == WSet::NA {
        return eps
            .into_iter()
            .take(NA_EPISODES)
            .map(|e| {
                let up = stands_up(&e);
                windows(e, &[(up.saturating_sub(NA_LEAD), NA_FRAMES)])
            })
            .collect();
    }
    eps.into_iter()
        .take(1)
        .map(|e| {
            let inside = |i: usize| resident(&e.frames[i]) == Some(PersonState::InBathroom);
            let entry = (0..e.frames.len()).find(|&i| inside(i)).unwrap_or(0);
            let exit = (entry..e.frames.len()).find(|&i| !inside(i)).unwrap_or(e.frames.len());
            let down = sits_down(&e, exit);
            windows(e, &[entry, exit, down].map(|i| (i.saturating_sub(VISIT_LEAD), VISIT_FRAMES)))
        })
        .collect()
}

/// Each cache of `set` under --data, with its condition, in the scorer's order.
fn caches(set: WSet) -> Vec<(String, &'static str)> {
    if set == WSet::NF {
        return vec![(WSet::NF_DIR.to_string(), "as scripted")];
    }
    set.conditions().into_iter().map(|c| (WSet::cache_dir_name(c), c.name)).collect()
}

/// The fixture's arguments, as the command line gives them: M1, then the
/// stand-in for M2 in the fixture's folder.
fn args(dir: &Path) -> Result<Args, String> {
    let s = |p: PathBuf| p.to_str().expect("a UTF-8 path").to_string();
    let (m1, m2) = (s(models()[0].clone()), s(dir.join(STAND_IN)));
    parse_from(
        [
            "--part-w-score",
            "--data",
            &s(dir.join("data")),
            "--models",
            &format!("{m1},{m2}"),
            "--part-e-registration",
            &s(repo(leaf_retrain::REGISTRATION)),
            "--part-w-provenance",
            PROVENANCE,
            "--out-md",
            &s(dir.join(FILES[0])),
            "--out-json",
            &s(dir.join(FILES[1])),
        ]
        .map(String::from),
    )
}

/// Every cache's pin, read from what the render wrote.
fn pins(data: &Path) -> Result<Vec<leaf_retrain::Pin>, String> {
    let mut out = Vec::new();
    for set in WSet::ALL {
        for (d, cond) in caches(set) {
            let frames = read(&data.join(&d).join("frames.u8"))?;
            let scripts = read(&data.join(&d).join("scripts.tsv"))?;
            out.push(leaf_retrain::Pin { set: set.name().into(), condition: cond.into(), frames: frames.len() / PX, sha256: sha256_hex(&frames), scripts_sha256: sha256_hex(&scripts) });
        }
    }
    Ok(out)
}

/// The run in the child: the stand-in for M2 written, every cache rendered
/// by `render`, the pins read, then `score` (pins, the stand-in's sha256)
/// between the markers; main's exit status and error line into result.txt.
pub(super) fn child(dir: &Path, render: &dyn Fn(&Lab, &Args, WSet) -> Result<(), String>, score: &dyn Fn(&Lab, &Args, &[leaf_retrain::Pin], &str) -> Result<(), String>) {
    let fp32 = models()[1].clone();
    std::fs::write(dir.join(STAND_IN), stand_in(&read(&fp32).unwrap()).unwrap()).unwrap();
    std::fs::copy(fp32.with_extension("json"), dir.join(STAND_IN).with_extension("json")).unwrap();
    let lab = Lab::world().unwrap();
    let a = args(dir).unwrap();
    for set in WSet::ALL {
        render(&lab, &a, set).unwrap();
    }
    let pins = pins(&a.data).unwrap();
    let m2 = file_sha256(&a.models[1]);
    let flush = || {
        std::io::stdout().flush().unwrap();
        std::io::stderr().flush().unwrap();
    };
    flush();
    print!("{BEGIN}");
    eprint!("{BEGIN}");
    flush();
    let r = score(&lab, &a, &pins, &m2);
    flush();
    print!("{END}");
    eprint!("{END}");
    flush();
    // As `fn main() -> Result<(), String>` ends: exit 0, or "Error: {e:?}" on stderr and exit 1.
    let status = match &r {
        Ok(()) => "EXIT 0\n".to_string(),
        Err(e) => format!("EXIT 1\nERROR Error: {e:?}\n"),
    };
    std::fs::write(dir.join("result.txt"), status).unwrap();
}

/// The text between the markers.
fn between(s: &str) -> Result<&str, String> {
    s.split_once(BEGIN).and_then(|(_, rest)| rest.split_once(END)).map(|(m, _)| m).ok_or_else(|| "the markers are missing".to_string())
}

/// Stderr's lines as compared: the load average cut off, the folder named
/// DIR; the progress line without its model clause, as PROGRESS.
fn stderr_lines(s: &str, dir: &str, what: &str) -> Vec<String> {
    s.lines()
        .map(|l| {
            let l = l.split(" (load average ").next().unwrap_or(l).replace(dir, "DIR");
            match l.strip_suffix(", M1 and M2").or_else(|| l.strip_suffix(", 2 models")) {
                Some(p) => format!("PROGRESS {p}"),
                None => format!("{what} {l}"),
            }
        })
        .collect()
}

/// Starts the child (`test`, this binary's test that calls `child` when
/// `CHILD` is set) in a new folder below the temporary folder, and returns
/// the lines the test compares, with the folder.
pub(super) fn outputs(test: &str) -> (Vec<String>, PathBuf) {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("vigil-part-w-fixture-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let started = std::time::Instant::now();
    let out = std::process::Command::new(std::env::current_exe().unwrap()).args([test, "--exact", "--include-ignored", "--nocapture", "--test-threads=1"]).env(CHILD, &dir).output().unwrap();
    let (so, se) = (String::from_utf8_lossy(&out.stdout).to_string(), String::from_utf8_lossy(&out.stderr).to_string());
    eprintln!("the fixture's child ran {:.0} s in {}", started.elapsed().as_secs_f64(), dir.display());
    assert!(out.status.success(), "the fixture's child failed ({}):\n{so}\n{se}", out.status);
    let d = dir.to_str().unwrap();
    let mut lines = vec![format!("MODEL M1 {}", file_sha256(&models()[0])), format!("MODEL M2 {STAND_IN} {}", file_sha256(&dir.join(STAND_IN)))];
    for set in WSet::ALL {
        for (c, cond) in caches(set) {
            let at = dir.join("data").join(&c);
            let sha = |f: &str| file_sha256(&at.join(f));
            let frames = std::fs::metadata(at.join("frames.u8")).map_or(0, |m| m.len() as usize) / PX;
            lines.push(format!("CACHE {} {cond} {c}: {frames} frames, frames.u8 {}, scripts.tsv {}, episodes.txt {}", set.name(), sha("frames.u8"), sha("scripts.tsv"), sha("episodes.txt")));
        }
    }
    let stdout = between(&so).unwrap();
    lines.push(format!("STDOUT {} bytes, sha256 {}", stdout.len(), sha256_hex(stdout.as_bytes())));
    for f in FILES {
        lines.push(format!("FILE {f} {}", file_sha256(&dir.join(f))));
    }
    lines.extend(std::fs::read_to_string(dir.join("result.txt")).unwrap().lines().map(|l| l.replace(d, "DIR")));
    let (render_err, rest) = se.split_once(BEGIN).unwrap();
    lines.extend(stderr_lines(render_err, d, "RENDER-STDERR"));
    lines.extend(stderr_lines(between(&format!("{BEGIN}{rest}")).unwrap(), d, "SCORE-STDERR"));
    (lines, dir)
}
