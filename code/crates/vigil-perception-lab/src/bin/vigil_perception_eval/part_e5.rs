//! Part E5 on the product path (docs/results/perception_part_e5_preregistration.md;
//! `vigil_perception_lab::e5`): `--part-e5-render E-M|E-N|E-O|E-P` renders one
//! set into a new cache, and `--part-e5-check SET` (E5.6 step 4) checks a
//! rendered set against this build. E5's scorer joins this tool row before
//! it lands (E5.6 step 3), fixed by the frozen text.
//!
//! A render runs at a commit with no tracked changes, or from a scratch tree
//! named by `--part-e5-scratch-base TREE --part-e5-base-commit COMMIT`: the
//! index must be TREE (COMMIT's tree), nothing under it untracked, and its
//! worktree that tree plus one patch, whose sha256 the render records
//! (`provenance`): "commit COMMIT (tree TREE) + patch sha256 P".

use super::*;
use vigil_perception_lab::e5::{self, E5Set};
use vigil_perception_lab::{detections, e4};

/// A set's cache directory under --data.
fn dir(a: &Args, set: E5Set) -> PathBuf {
    a.data.join(set.dir_name())
}

/// A set's visits or episodes, and its seed base. E-M, E-N and E-P: the
/// visits of `e5::visits`, their bodies tracked as E2's sets'. E-O: Part E's
/// E-A episodes as Part E2 builds E2-A (`part_e::episodes` under
/// `--part-e2`), from E-O's seed base, the bathroom door with no leaf
/// (`e5::EO_DOOR`, E-A's "no leaf" condition).
fn visits(lab: &Lab, set: E5Set) -> Result<(Vec<Episode>, u64), String> {
    let base = set.seed_base();
    if set == E5Set::O {
        let eps = episodes_of(lab, set.len(), base, &set_spec(lab, "v2", "v1")?)?;
        return Ok((door_leaf::with_door(&eps, e5::EO_DOOR), base));
    }
    let mut v = e5::visits(lab, set)?;
    track_bodies(&mut v);
    Ok((v, base))
}

fn hex40(what: &str, v: &str) -> Result<(), String> {
    if v.len() != 40 || !v.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("{what} {v}: 40 hex digits"));
    }
    Ok(())
}

/// Where a render comes from. At a commit with no tracked changes: "commit
/// C". From a scratch tree (`--part-e5-scratch-base TREE` with
/// `--part-e5-base-commit COMMIT`, COMMIT's tree TREE, checked by the operator
/// against the repository): the checkout's index must be TREE, no file may
/// be untracked, and the worktree's difference from it (`git diff --binary`)
/// is the patch, whose bytes' sha256 it records: "commit COMMIT (tree TREE) +
/// patch sha256 P". Refused otherwise.
fn provenance(scratch_base: Option<&str>, base_commit: Option<&str>) -> Result<String, String> {
    let (tree, commit) = match (scratch_base, base_commit) {
        (None, None) => {
            let (commit, dirty) = checkout();
            if dirty {
                return Err("--part-e5-render renders at a commit, and this checkout has tracked changes (or name its base with --part-e5-scratch-base and --part-e5-base-commit)".into());
            }
            return Ok(format!("commit {commit}"));
        }
        (Some(t), Some(c)) => (t, c),
        _ => return Err("--part-e5-scratch-base TREE and --part-e5-base-commit COMMIT go together".into()),
    };
    hex40("--part-e5-scratch-base", tree)?;
    hex40("--part-e5-base-commit", commit)?;
    Ok(format!("commit {commit} (tree {tree}) + patch sha256 {}", part_e4::scratch_patch_sha256(tree)?))
}

/// `--part-e5-render SET`: the set into a new cache, never over one, from a
/// commit or a named scratch tree (`provenance`). With `--part-e-plan` it only
/// lists what it would write, with the scripts.tsv sha256, built without rendering.
pub(super) fn render(lab: &Lab, a: &Args, set: E5Set) -> Result<(), String> {
    let d = dir(a, set);
    let (eps, seed_base) = visits(lab, set)?;
    let (_, total) = offsets_of(&eps);
    if a.part_e_plan {
        println!("{} {}: {} visits, {total} frames, {:.2} GB into {}, scripts sha256 {}", set.name(), e5::condition(set), eps.len(), (total * PX) as f64 / 1e9, d.display(), door_leaf::scripts_sha256(&eps));
        return Ok(());
    }
    let from = provenance(a.part_e5_scratch_base.as_deref(), a.part_e5_base_commit.as_deref())?;
    eprintln!("Part E5 {}: rendering from {from}", set.name());
    if d.exists() {
        return Err(format!("{}: exists; Part E5 renders into new caches only", d.display()));
    }
    let what = format!("Part E5 {}", set.name());
    eprintln!("{what}: rendering {} visits, {total} frames from {from} (load average {})", eps.len(), load_average());
    let frames = render_frames(lab, &eps, &(0..eps.len()).collect::<Vec<_>>(), seed_base)?;
    part_e4::write_cache(&d, &eps, &format!("{} episodes, {total} frames, seeds from {seed_base}, {what} {}, rendered from {from}\n", eps.len(), e5::condition(set)), &frames)?;
    println!("| {} | {} | {total} | {} | {} |   rendered from {from}", set.name(), e5::condition(set), sha256_hex(&frames), door_leaf::scripts_sha256(&eps));
    Ok(())
}

/// `--part-e5-check SET` (E5.6 step 4): a rendered set against this build,
/// before its pin exists: the scripts, the frame count, and the first visit
/// of each kind rendered again here, byte-identical. Prints the set's pins
/// line. Runs no model.
pub(super) fn check(lab: &Lab, a: &Args, set: E5Set) -> Result<(), String> {
    let (eps, seed_base) = visits(lab, set)?;
    let (es, sha) = part_e4::checked_cache(lab, &dir(a, set), eps, seed_base, |_, _, _| Ok(()))?;
    let (_, total) = offsets_of(&es.episodes);
    let scripts_sha = door_leaf::scripts_sha256(&es.episodes);
    let (commit, dirty) = checkout();
    println!("| {} | {} | {total} | {sha} | {scripts_sha} |   checked at commit {commit}{}: the first visit of each kind rendered again, byte-identical", set.name(), e5::condition(set), if dirty { " with tracked changes" } else { "" });
    Ok(())
}

/// E5's configurations, in order (E5.1): R, R+K, R+P, R+K+P.
const NAMES: [&str; 4] = ["R", "R+K", "R+P", "R+K+P"];

/// The configurations: R the shipped default, and the candidates from it.
fn configs() -> [PerceptionConfig; 4] {
    let r = PerceptionConfig::default();
    let k = PerceptionConfig { decode: vigil_perception::decode::DecodeConfig { exclusive_keypoints: true, ..r.decode }, ..r };
    let p = PerceptionConfig { joint_check_m: e5::JOINT_CHECK_M, ..r };
    let kp = PerceptionConfig { joint_check_m: e5::JOINT_CHECK_M, ..k };
    [r, k, p, kp]
}

/// Which R this is (E5.1): the cell, or C1 if E4's product row made it the default.
fn which_r(r: &PerceptionConfig, h: f32) -> &'static str {
    if *r == part_e2::cell(h) {
        "the cell"
    } else if *r == vigil_perception::companion_fix(h) {
        "C1"
    } else {
        "neither the cell nor C1"
    }
}

/// (K0)'s pairs (Amendment 1): (candidate, its reference): R+K against R, R+K+P against R+P.
const K0_PAIRS: [(usize, usize); 2] = [(1, 0), (3, 2)];

/// What every E5 cache's episodes.txt must say it was rendered from (r3, E5.2).
const RENDERED_FROM: &str = "rendered from commit 08c650b644666b84ed5a4628a05d5e7e7f9780c0 (tree 96ea95b24dede5d6ea2de378d03f12702c9ca801) + patch sha256 be3c7dd200593147617695154564b35f6419dd000638ab253c8685cd91c07efe";

/// A cache's episodes.txt names E5.2's source (refused otherwise).
fn rendered_from_ok(set: E5Set, episodes_txt: &str) -> Result<(), String> {
    if episodes_txt.contains(RENDERED_FROM) {
        Ok(())
    } else {
        Err(format!("{}: its episodes.txt does not say \"{RENDERED_FROM}\" (E5.2): {}", set.name(), episodes_txt.trim()))
    }
}

/// One set's cache, checked as E5.6 step 6 has it, before any model runs:
/// its source (episodes.txt), the scripts against this build, the frame
/// count, the pin, and the first visit of each kind rendered again,
/// byte-identical.
fn checked_set(lab: &Lab, a: &Args, set: E5Set) -> Result<(EpisodeSet, String), String> {
    let d = dir(a, set);
    rendered_from_ok(set, &std::fs::read_to_string(d.join("episodes.txt")).map_err(|e| format!("{}: {e}", d.join("episodes.txt").display()))?)?;
    let (eps, seed_base) = visits(lab, set)?;
    part_e4::checked_cache(lab, &d, eps, seed_base, |total, sha, eps| {
        let pins = e5::pins();
        vigil_perception_lab::e2::check_pin(e5::pin_for(&pins, set)?, total, sha, &door_leaf::scripts_sha256(eps))
    })
}

/// The run's own provenance (E5.6 step 6): a clean worktree whose HEAD is
/// the pins commit (`--part-e5-pins-commit`). Returns HEAD's sha.
fn pins_commit_checkout(a: &Args) -> Result<String, String> {
    let want = a.part_e5_pins_commit.as_deref().ok_or("--part-e5-score --part-e5-pins-commit SHA: the commit that landed E5's pins")?;
    let head = git(&["rev-parse", "HEAD"]).ok_or("git rev-parse HEAD failed")?;
    // Clean: no tracked change and no untracked file (.gitignore respected).
    let status = git(&["status", "--porcelain"]).ok_or("git status failed")?;
    if let Some(line) = status.lines().next() {
        return Err(format!("--part-e5-score runs from a clean worktree, and this one is not: {line}"));
    }
    if head != want {
        return Err(format!("--part-e5-score: HEAD is {head}, not the pins commit {want}"));
    }
    Ok(head)
}

/// (K0)'s decoding test: the same people regions, postures, posture
/// confidences, walker, walkers and robot.
fn same_decoding(a: &vigil_perception::FrameDetections, b: &vigil_perception::FrameDetections) -> bool {
    let (x, y) = (&a.decoded, &b.decoded);
    x.people.len() == y.people.len()
        && x.people.iter().zip(&y.people).all(|(p, q)| p.region == q.region && p.posture == q.posture && p.posture_confidence == q.posture_confidence)
        && x.walker == y.walker
        && x.walkers == y.walkers
        && x.robot == y.robot
}

/// A frame's `detections::encode_frame` bytes (its decoded outputs and its placement's positions).
fn encoded(d: &vigil_perception::FrameDetections) -> Result<Vec<u8>, String> {
    let mut v = Vec::new();
    detections::encode_frame(&mut v, &detections::CachedFrame { decoded: d.decoded.clone(), placed: vec![(d.positions.clone(), d.placed.clone())] })?;
    Ok(v)
}

/// (K0) on one frame: the same decoding, and byte-identical where fewer than two people.
fn k0_holds(reference: &vigil_perception::FrameDetections, candidate: &vigil_perception::FrameDetections) -> Result<bool, String> {
    Ok(same_decoding(reference, candidate) && (reference.decoded.people.len() >= 2 || encoded(reference)? == encoded(candidate)?))
}

/// (K1) on one frame: two people placed within 1 mm of each other, both by
/// the same joint, with that keypoint's [u, v] equal.
fn shared_point(d: &vigil_perception::FrameDetections) -> bool {
    let n = d.positions.len();
    (0..n).any(|x| {
        (x + 1..n).any(|y| {
            let (Some(p), Some(q)) = (d.positions[x], d.positions[y]) else { return false };
            if (p[0] - q[0]).hypot(p[1] - q[1]) > 1e-3 {
                return false;
            }
            match (d.placed[x], d.placed[y]) {
                (vigil_perception::PlacedBy::Joint(j), vigil_perception::PlacedBy::Joint(l)) if j == l => {
                    let (s, t) = (d.decoded.people[x].keypoints.get(j), d.decoded.people[y].keypoints.get(j));
                    s.zip(t).is_some_and(|(s, t)| s[0] == t[0] && s[1] == t[1])
                }
                _ => false,
            }
        })
    })
}

/// Two people placed within 0.3 m (reported, not a bar).
fn within_0_3(d: &vigil_perception::FrameDetections) -> bool {
    let n = d.positions.len();
    (0..n).any(|x| (x + 1..n).any(|y| matches!((d.positions[x], d.positions[y]), (Some(p), Some(q)) if (p[0] - q[0]).hypot(p[1] - q[1]) <= 0.3)))
}

/// The people whose placement differs between two detections of one frame
/// with the same decoding (reported: the placements P moves).
fn moved_placements(a: &vigil_perception::FrameDetections, b: &vigil_perception::FrameDetections) -> usize {
    a.positions.iter().zip(&b.positions).filter(|(p, q)| p != q).count()
}

/// What one set's run records frame by frame, beside each configuration's run.
#[derive(Default)]
struct FrameStats {
    frames: std::sync::atomic::AtomicUsize,
    /// (K0) frames failing, per pair of `K0_PAIRS`.
    k0_fail: [std::sync::atomic::AtomicUsize; 2],
    /// (K1) frames, per configuration.
    k1: [std::sync::atomic::AtomicUsize; 4],
    /// Reported: frames with two people within 0.3 m, per configuration.
    near: [std::sync::atomic::AtomicUsize; 4],
    /// Reported: frames each configuration's detections differ from R's, by R's people count (0, 1, 2 or more).
    changed: [[std::sync::atomic::AtomicUsize; 3]; 4],
    /// Reported: the placements P moves (people, frames): R+P against R, and R+K+P against R+K.
    p_moved: [[std::sync::atomic::AtomicUsize; 2]; 2],
    /// (K0) failures: (episode id, frame, pair), sorted before the first 20 are reported.
    k0_failures: std::sync::Mutex<Vec<(String, usize, usize)>>,
}

fn load(x: &std::sync::atomic::AtomicUsize) -> usize {
    x.load(std::sync::atomic::Ordering::Relaxed)
}

/// The first 20 (K0) failures in (episode, frame) order within the set.
fn k0_examples(stats: &FrameStats, pair: usize) -> Result<Vec<String>, String> {
    let mut v: Vec<(String, usize)> = stats.k0_failures.lock().map_err(|e| e.to_string())?.iter().filter(|x| x.2 == pair).map(|x| (x.0.clone(), x.1)).collect();
    v.sort();
    let (cand, refr) = K0_PAIRS[pair];
    Ok(v.into_iter().take(20).map(|(e, i)| format!("{e} frame {i} ({} against {})", NAMES[cand], NAMES[refr])).collect())
}

/// `run_configs` (one inference per frame, each configuration's perceiver
/// decoding and placing it), recording (K0), (K1) and what E5.3 reports.
fn run_checked(lab: &Lab, model_path: &Path, set: &EpisodeSet, configs: &[PerceptionConfig; 4], stats: &FrameStats) -> Result<Vec<ConfigRun>, String> {
    use std::sync::atomic::Ordering::Relaxed;
    let scene = EpisodeScene::new(lab, model_path)?;
    let model = &scene.model;
    let source = |k: usize, i: usize, ps: &mut [Perceiver]| -> Result<Vec<vigil_perception::FrameDetections>, String> {
        let o = (set.offsets[k] + i) * PX;
        let out = model.run(&set.frames[o..o + PX])?;
        let d: Vec<vigil_perception::FrameDetections> = ps.iter().map(|p| p.detections(&out)).collect();
        stats.frames.fetch_add(1, Relaxed);
        for (j, &(cand, refr)) in K0_PAIRS.iter().enumerate() {
            if !k0_holds(&d[refr], &d[cand])? {
                stats.k0_fail[j].fetch_add(1, Relaxed);
                stats.k0_failures.lock().map_err(|e| e.to_string())?.push((set.episodes[k].id.clone(), i, j));
            }
        }
        let class = d[0].decoded.people.len().min(2);
        for c in 0..4 {
            stats.k1[c].fetch_add(usize::from(shared_point(&d[c])), Relaxed);
            stats.near[c].fetch_add(usize::from(within_0_3(&d[c])), Relaxed);
            stats.changed[c][class].fetch_add(usize::from(d[c] != d[0]), Relaxed);
        }
        for (j, &(with_p, without)) in [(2usize, 0usize), (3, 1)].iter().enumerate() {
            let m = moved_placements(&d[without], &d[with_p]);
            stats.p_moved[j][0].fetch_add(m, Relaxed);
            stats.p_moved[j][1].fetch_add(usize::from(m > 0), Relaxed);
        }
        Ok(d)
    };
    run_configs_from(lab, &scene, &set.episodes, configs, &source)
}

/// A measure that could not be computed for one visit: the function and its
/// message. A bar that needs it is inconclusive, and fails (E5.3).
type Measured<T> = Result<T, (&'static str, String)>;

/// One bar: its name, what it measured, its state (Some(pass), or None:
/// vacuous, left out of the AND, Amendment 1) and the visits counted against it.
#[derive(Clone, Debug, PartialEq)]
struct Bar {
    name: String,
    measure: String,
    state: Option<bool>,
    visits: Vec<String>,
}

fn bar(name: &str, measure: String, pass: bool, visits: Vec<String>) -> Bar {
    Bar { name: name.into(), measure, state: Some(pass), visits }
}

fn state_name(s: Option<bool>) -> &'static str {
    match s {
        Some(true) => "pass",
        Some(false) => "fail",
        None => "vacuous",
    }
}

/// "k of n (95 %: lo-hi)", Wilson's interval.
fn of_n(k: usize, n: usize) -> String {
    let (lo, hi) = leaf_retrain::wilson(k, n);
    format!("{k} of {n} (95 %: {lo:.3}-{hi:.3})")
}

/// One visit's measures under one configuration (E-M, E-N, E-P), each
/// recorded with its error rather than aborting the run.
#[derive(Clone, Debug, PartialEq)]
struct VisitMeasures {
    id: String,
    leaves: Measured<leaf_retrain::Leaves>,
    ret: Measured<e4::Return>,
    long_stay_frames: usize,
    visit: Option<Measured<door_leaf::Visit>>,
}

fn visit_measures(set: E5Set, e: &Episode, r: &EpisodeRun) -> VisitMeasures {
    let t: Vec<f32> = e.frames.iter().map(|f| f.t).collect();
    let ret = match door_leaf::resident_gaps(e, &r.seen()) {
        Ok(gap) => e4::return_of(&t, &r.truth, &r.confirmed, &gap).map_err(|w| ("e4::return_of", w)),
        Err(w) => Err(("door_leaf::resident_gaps", w)),
    };
    VisitMeasures {
        id: e.id.clone(),
        leaves: leaf_retrain::leaves(e, &r.truth, &r.confirmed, &r.seen()).map_err(|w| ("leaf_retrain::leaves", w)),
        ret,
        long_stay_frames: part_e2::long_stay_frames(r).len(),
        visit: (set == E5Set::P).then(|| door_leaf::visit_of(e, &r.truth, &r.confirmed, &r.seen()).map_err(|w| ("door_leaf::visit_of", w))),
    }
}

/// The visits of R's or the candidate's whose `field` errored, by id.
fn errored<T>(m: &[Vec<VisitMeasures>], c: usize, field: impl Fn(&VisitMeasures) -> Option<&Measured<T>>) -> Vec<String> {
    let mut v: Vec<String> = [0, c].iter().flat_map(|&k| m[k].iter().filter(|y| field(y).is_some_and(|x| x.is_err())).map(move |y| format!("{} ({})", y.id, NAMES[k]))).collect();
    v.dedup();
    v
}

/// An inconclusive bar (E5.3: fails), naming the visits whose measure errored.
fn inconclusive(name: &str, what: &str, visits: Vec<String>) -> Bar {
    bar(name, format!("{what}: inconclusive, the measure failed on {} visit(s)", visits.len()), false, visits)
}

/// E-M's and E-N's bars for candidate c against R (E5.3 (M1)-(M5), (N1)-(N4)).
fn leaves_bars(set: E5Set, m: &[Vec<VisitMeasures>], c: usize) -> Vec<Bar> {
    let p = if set == E5Set::M { "M" } else { "N" };
    let n = m[c].len();
    let mut b = Vec::new();
    let bad_leaves = errored(m, c, |y| Some(&y.leaves));
    if bad_leaves.is_empty() {
        let sum = |v: &[VisitMeasures]| {
            let mut s = leaf_retrain::Leaves::default();
            for y in v {
                if let Ok(l) = &y.leaves {
                    s.add(l);
                }
            }
            s
        };
        let (r, x) = (sum(&m[0]), sum(&m[c]));
        let named = |f: &dyn Fn(&leaf_retrain::Leaves) -> bool| m[c].iter().filter(|y| y.leaves.as_ref().is_ok_and(f)).map(|y| y.id.clone()).collect::<Vec<_>>();
        b.push(bar(&format!("({p}1)"), format!("wrong hand-overs {} ≤ R's {}", of_n(x.wrong, x.leaves), of_n(r.wrong, r.leaves)), x.wrong <= r.wrong, named(&|l| l.wrong > 0)));
        b.push(bar(&format!("({p}2)"), format!("premature exits {} ≤ R's {}", of_n(x.premature, x.leaves), of_n(r.premature, r.leaves)), x.premature <= r.premature, named(&|l| l.premature > 0)));
    } else {
        b.push(inconclusive(&format!("({p}1)"), "wrong hand-overs", bad_leaves.clone()));
        b.push(inconclusive(&format!("({p}2)"), "premature exits", bad_leaves));
    }
    let bad_ret = errored(m, c, |y| Some(&y.ret));
    if bad_ret.is_empty() {
        let rets = |v: &[VisitMeasures]| v.iter().filter_map(|y| y.ret.as_ref().ok().copied()).collect::<Vec<_>>();
        let (rr, xr) = (rets(&m[0]), rets(&m[c]));
        let named = |f: &dyn Fn(&e4::Return) -> bool| m[c].iter().filter(|y| y.ret.as_ref().is_ok_and(f)).map(|y| y.id.clone()).collect::<Vec<_>>();
        b.push(bar(&format!("({p}3)"), format!("blocked returns {} = 0", of_n(e4::blocked(&xr), n)), e4::blocked(&xr) == 0, named(&|r| *r == e4::Return::Blocked)));
        let late = |r: &e4::Return| matches!(r, e4::Return::Left { after_s, .. } if *after_s > e4::LATE_RETURN_S);
        b.push(bar(&format!("({p}4)"), format!("returns later than {} s {} ≤ R's {}", e4::LATE_RETURN_S, of_n(e4::late_returns(&xr), n), of_n(e4::late_returns(&rr), n)), e4::late_returns(&xr) <= e4::late_returns(&rr), named(&late)));
    } else {
        b.push(inconclusive(&format!("({p}3)"), "blocked returns", bad_ret.clone()));
        b.push(inconclusive(&format!("({p}4)"), "late returns", bad_ret));
    }
    if set == E5Set::M {
        let with: Vec<String> = m[c].iter().filter(|y| y.long_stay_frames > 0).map(|y| y.id.clone()).collect();
        b.push(bar("(M5)", format!("visits with a LongBathroomStay {} = 0", of_n(with.len(), n)), with.is_empty(), with));
    }
    b
}

/// E-P's bars for candidate c against R (E5.3 (P1), (P2)).
fn visit_bars(m: &[Vec<VisitMeasures>], c: usize) -> Vec<Bar> {
    let names = ["entry", "held", "returned"];
    let bad = errored(m, c, |y| y.visit.as_ref());
    if !bad.is_empty() {
        return names.iter().flat_map(|n| [inconclusive("(P1)", n, bad.clone()), inconclusive("(P2)", n, bad.clone())]).collect();
    }
    let n = m[c].len();
    let tests: [fn(&door_leaf::Visit) -> bool; 3] = [|v| v.entry, |v| v.held, |v| v.returned()];
    let mut b = Vec::new();
    for (name, f) in names.iter().zip(tests) {
        let holds = |v: &[VisitMeasures]| v.iter().filter(|y| matches!(&y.visit, Some(Ok(x)) if f(x))).count();
        let (x, r) = (holds(&m[c]), holds(&m[0]));
        let missing: Vec<String> = m[c].iter().filter(|y| !matches!(&y.visit, Some(Ok(v)) if f(v))).map(|y| y.id.clone()).collect();
        b.push(bar("(P1)", format!("{name} on {} ≥ {} of {n}", of_n(x, n), e4::L1_AT_LEAST), x >= e4::L1_AT_LEAST, missing.clone()));
        b.push(bar("(P2)", format!("{name} {} ≥ R's {}", of_n(x, n), of_n(r, n)), x >= r, missing));
    }
    b
}

/// One configuration's E-O measures (E5.3 (O1)-(O5), (O7)), and per
/// episode what each counting bar counts (its failing visits).
#[derive(Clone, Debug)]
struct EpisodeMeasures {
    tally: Tally,
    agreement: Vec<door_leaf::Counts>,
    aid_p95: f32,
    care_false_falls: usize,
    bathroom_onsets: u32,
    long_stays: usize,
    /// Per episode: id, its tally, and its care-engine Fall alarms with no
    /// fall, InBathroom onsets and LongBathroomStays (the same functions on
    /// that episode alone).
    per_episode: Vec<(String, Tally, usize, u32, usize)>,
}

fn episode_measures(episodes: &[Episode], run: &ConfigRun) -> EpisodeMeasures {
    let per_episode = episodes
        .iter()
        .zip(run.outcomes.iter().zip(&run.episodes))
        .map(|(e, (o, er))| {
            let one = ConfigRun { outcomes: vec![o.clone()], tally: er.tally.clone(), episodes: vec![er.clone()] };
            (e.id.clone(), er.tally.clone(), care_false_falls(std::slice::from_ref(e), &one), bathroom_onsets(&one), long_stays(&one))
        })
        .collect();
    EpisodeMeasures {
        tally: run.tally.clone(),
        agreement: run.episodes.iter().map(|e| leaf_retrain::agreement(&e.tally)).collect(),
        aid_p95: part_e::aid_p95_of(run),
        care_false_falls: care_false_falls(episodes, run),
        bathroom_onsets: bathroom_onsets(run),
        long_stays: long_stays(run),
        per_episode,
    }
}

/// E-O's bars for candidate c against R; (O6) with the seams over E-O and E-P (`seams`).
fn episode_bars(m: &[EpisodeMeasures], seams: &[leaf_retrain::Seams], c: usize) -> Vec<Bar> {
    let (r, x) = (&m[0], &m[c]);
    let (rt, xt) = (&r.tally, &x.tally);
    let n = x.per_episode.len();
    let (_, db) = door_leaf::paired_bound(&r.agreement, &x.agreement, door_leaf::recall_drop_pp);
    let margin = leaf_retrain::P95_MARGIN_M;
    let (j0, j1) = (part_e::jump_p95(&seams[0], None), part_e::jump_p95(&seams[c], None));
    let named = |f: &dyn Fn(&(String, Tally, usize, u32, usize)) -> bool| x.per_episode.iter().filter(|e| f(e)).map(|e| e.0.clone()).collect::<Vec<_>>();
    // An event count with its Wilson interval on the episodes it falls in.
    let events = |k: usize, episodes: usize| format!("{k} (in {})", of_n(episodes, n));
    let in_eps = |f: &dyn Fn(&(String, Tally, usize, u32, usize)) -> bool| x.per_episode.iter().filter(|e| f(e)).count();
    let in_eps_r = |f: &dyn Fn(&(String, Tally, usize, u32, usize)) -> bool| r.per_episode.iter().filter(|e| f(e)).count();
    vec![
        bar("(O1)", format!("falls detected {} ≥ R's {}", of_n(xt.falls_detected as usize, xt.falls as usize), of_n(rt.falls_detected as usize, rt.falls as usize)), xt.falls_detected >= rt.falls_detected, named(&|e| e.1.falls_detected < e.1.falls)),
        bar("(O1)", format!("false falls {} ≤ R's {}", events(xt.false_falls as usize, in_eps(&|e| e.1.false_falls > 0)), events(rt.false_falls as usize, in_eps_r(&|e| e.1.false_falls > 0))), xt.false_falls <= rt.false_falls, named(&|e| e.1.false_falls > 0)),
        bar("(O2)", format!("bed exits detected {} ≥ R's {}", of_n(xt.exits_detected as usize, xt.true_exits as usize), of_n(rt.exits_detected as usize, rt.true_exits as usize)), xt.exits_detected >= rt.exits_detected, named(&|e| e.1.exits_detected < e.1.true_exits)),
        bar("(O2)", format!("false bed exits {} ≤ R's {}", events(xt.false_exits as usize, in_eps(&|e| e.1.false_exits > 0)), events(rt.false_exits as usize, in_eps_r(&|e| e.1.false_exits > 0))), xt.false_exits <= rt.false_exits, named(&|e| e.1.false_exits > 0)),
        bar("(O3)", format!("false 'walking without the aid' {} ≤ R's {}", events(xt.false_without_aid as usize, in_eps(&|e| e.1.false_without_aid > 0)), events(rt.false_without_aid as usize, in_eps_r(&|e| e.1.false_without_aid > 0))), xt.false_without_aid <= rt.false_without_aid, named(&|e| e.1.false_without_aid > 0)),
        bar("(O4)", format!("resident-state agreement drop upper bound {db:.3} ≤ {} pp ({} of {} frames agree, R {} of {})", leaf_retrain::AGREEMENT_DROP_MAX_PP, xt.agree, xt.frames, rt.agree, rt.frames), db <= leaf_retrain::AGREEMENT_DROP_MAX_PP, Vec::new()),
        bar("(O5)", format!("aid placement p95 {:.3} m ≤ R's {:.3} + {margin} m", x.aid_p95, r.aid_p95), x.aid_p95 <= r.aid_p95 + margin, Vec::new()),
        bar("(O6)", format!("placement jump p95 at a switch {j1:.3} m ≤ R's {j0:.3} + {margin} m (E-O and E-P, {} switches)", seams[c].switches), j1 <= j0 + margin, Vec::new()),
        bar("(O6)", format!("track and identity breaks within 1 s of a switch {} ≤ R's {} (E-O and E-P)", of_n(seams[c].breaks, seams[c].switches), of_n(seams[0].breaks, seams[0].switches)), seams[c].breaks <= seams[0].breaks, Vec::new()),
        bar("(O7)", format!("care-engine Fall alarms with no fall {} ≤ R's {}", events(x.care_false_falls, in_eps(&|e| e.2 > 0)), events(r.care_false_falls, in_eps_r(&|e| e.2 > 0))), x.care_false_falls <= r.care_false_falls, named(&|e| e.2 > 0)),
        bar("(O7)", format!("InBathroom confirmed {} ≤ R's {}", events(x.bathroom_onsets as usize, in_eps(&|e| e.3 > 0)), events(r.bathroom_onsets as usize, in_eps_r(&|e| e.3 > 0))), x.bathroom_onsets <= r.bathroom_onsets, named(&|e| e.3 > 0)),
        bar("(O7)", format!("LongBathroomStay {} ≤ R's {}", events(x.long_stays, in_eps(&|e| e.4 > 0)), events(r.long_stays, in_eps_r(&|e| e.4 > 0))), x.long_stays <= r.long_stays, named(&|e| e.4 > 0)),
    ]
}

/// One episode's alarms under one configuration ((A1)-(A3)).
#[derive(Clone, Debug, Default, PartialEq)]
struct Alarms {
    id: String,
    /// A true fall (`fall::score`'s outcome has a fall time).
    fall: bool,
    /// (A1): `fall::score` detects it (its window).
    fall_detected: bool,
    /// (A2): a care-engine Fall alert inside the same window.
    fall_alert: bool,
    /// (A3), Amendment 1: None unless the visit is eligible (a true
    /// InBathroom stay reaching long_bathroom_s); then whether that stay's
    /// LongBathroomStay is on time (neither missed nor late), or its error.
    long_on_time: Option<Measured<bool>>,
}

/// The longest run of true values, as (first, last) frame indices, and its
/// duration from its first frame's time to its exit frame's (the first frame
/// after it, the end of `e2::long_stay_outcome`'s window; its last frame if
/// the run lasts to the end).
fn longest_run(inside: &[bool], t: &[f32]) -> Option<(usize, usize, f32)> {
    let mut best: Option<(usize, usize, f32)> = None;
    let mut i = 0;
    while i < inside.len() {
        if !inside[i] {
            i += 1;
            continue;
        }
        let s = i;
        while i + 1 < inside.len() && inside[i + 1] {
            i += 1;
        }
        let d = t[(i + 1).min(inside.len() - 1)] - t[s];
        if best.is_none_or(|b| d > b.2) {
            best = Some((s, i, d));
        }
        i += 1;
    }
    best
}

/// (A3)'s eligible stay (Amendment 1): the longest true InBathroom run, if
/// it reaches `long` s at its exit frame, as (first, last) frame indices.
fn eligible_stay(inside: &[bool], t: &[f32], long: f32) -> Option<(usize, usize)> {
    longest_run(inside, t).filter(|x| x.2 >= long).map(|(s, l, _)| (s, l))
}

fn alarms(e: &Episode, o: &Outcome, r: &EpisodeRun) -> Alarms {
    use vigil_perception_lab::fall::{DETECT_WINDOW_S, EARLY_S};
    let t: Vec<f32> = e.frames.iter().map(|f| f.t).collect();
    let mut a = Alarms { id: e.id.clone(), fall: o.fall_t.is_some(), fall_detected: o.time_to_detect_s.is_some(), ..Alarms::default() };
    if let Some(ft) = o.fall_t {
        a.fall_alert = r.alerts.iter().any(|(i, al)| al.kind == vigil_core::care::EventKind::Fall && t.get(*i).is_some_and(|&x| x >= ft - EARLY_S && x <= ft + DETECT_WINDOW_S));
    }
    let long = vigil_care::CareConfig::part_e_registered().long_bathroom_s;
    let inside: Vec<bool> = r.truth.iter().map(|s| *s == Some(vigil_core::state::PersonState::InBathroom)).collect();
    if let Some((s, l)) = eligible_stay(&inside, &t, long) {
        // Judge the stay that made the visit eligible, alone (Amendment 1's scope).
        let stay: Vec<bool> = (0..inside.len()).map(|i| i >= s && i <= l).collect();
        let raised = part_e2::long_stay_frames(r);
        a.long_on_time = Some(vigil_perception_lab::e2::long_stay_outcome(&t, &stay, &raised, long).map(|lo| !lo.missed && !lo.late).map_err(|w| ("e2::long_stay_outcome", w)));
    }
    a
}

/// (A1)-(A3) across the sets for candidate c against R. (A3) is vacuous with
/// no eligible visit (Amendment 1): no pass label, out of the AND.
fn alarm_bars(per_set: &[Vec<Vec<Alarms>>], c: usize) -> Vec<Bar> {
    let pairs = || per_set.iter().flat_map(|s| s[0].iter().zip(&s[c]));
    let r_detected = pairs().filter(|(r, _)| r.fall && r.fall_detected).count();
    let lost_falls: Vec<String> = pairs().filter(|(r, x)| r.fall && r.fall_detected && !x.fall_detected).map(|(_, x)| x.id.clone()).collect();
    let r_alerts = pairs().filter(|(r, _)| r.fall && r.fall_alert).count();
    let lost_alerts: Vec<String> = pairs().filter(|(r, x)| r.fall && r.fall_alert && !x.fall_alert).map(|(_, x)| x.id.clone()).collect();
    let mut b = vec![
        bar("(A1)", format!("falls R detects that the candidate misses {} = 0", of_n(lost_falls.len(), r_detected)), lost_falls.is_empty(), lost_falls),
        bar("(A2)", format!("care-engine Fall alarms R raises in the window that the candidate does not {} = 0", of_n(lost_alerts.len(), r_alerts)), lost_alerts.is_empty(), lost_alerts),
    ];
    let eligible: Vec<(&Alarms, &Alarms)> = pairs().filter(|(r, _)| r.long_on_time.is_some()).collect();
    if eligible.is_empty() {
        b.push(Bar { name: "(A3)".into(), measure: "vacuous: 0 eligible visits".into(), state: None, visits: Vec::new() });
        return b;
    }
    let errs: Vec<String> = eligible.iter().filter(|(r, x)| matches!(r.long_on_time, Some(Err(_))) || matches!(x.long_on_time, Some(Err(_)))).map(|(_, x)| x.id.clone()).collect();
    if !errs.is_empty() {
        b.push(inconclusive("(A3)", "LongBathroomStay on time", errs));
        return b;
    }
    let lost: Vec<String> = eligible.iter().filter(|(r, x)| r.long_on_time == Some(Ok(true)) && x.long_on_time != Some(Ok(true))).map(|(_, x)| x.id.clone()).collect();
    b.push(bar("(A3)", format!("of {} eligible visits, LongBathroomStays on time under R and not under the candidate {} = 0", eligible.len(), of_n(lost.len(), eligible.len())), lost.is_empty(), lost));
    b
}

/// (K0) and (K1) for candidate c on one set.
fn decode_bars(stats: &FrameStats, c: usize) -> Result<Vec<Bar>, String> {
    let mut b = Vec::new();
    if let Some(j) = K0_PAIRS.iter().position(|&(cand, _)| cand == c) {
        let (f, n) = (load(&stats.k0_fail[j]), load(&stats.frames));
        b.push(bar("(K0)", format!("frames whose decoding differs from {}'s {} = 0", NAMES[K0_PAIRS[j].1], of_n(f, n)), f == 0, k0_examples(stats, j)?));
        let k = load(&stats.k1[c]);
        b.push(bar("(K1)", format!("frames with two placed at one point by one keypoint {} = 0 (R's {})", of_n(k, n), of_n(load(&stats.k1[0]), n)), k == 0, Vec::new()));
    }
    Ok(b)
}

/// Every visit error of one set (set, episode, configuration, function, message).
fn visit_errors(set: E5Set, m: &[Vec<VisitMeasures>], alarms: &[Vec<Alarms>]) -> Vec<String> {
    let mut v = Vec::new();
    for (c, ms) in m.iter().enumerate() {
        for y in ms {
            for err in [y.leaves.as_ref().err(), y.ret.as_ref().err(), y.visit.as_ref().and_then(|x| x.as_ref().err())].into_iter().flatten() {
                v.push(format!("{} {} under {}: {}: {}", set.name(), y.id, NAMES[c], err.0, err.1));
            }
        }
    }
    for (c, al) in alarms.iter().enumerate() {
        for a in al {
            if let Some(Err(err)) = &a.long_on_time {
                v.push(format!("{} {} under {}: {}: {}", set.name(), a.id, NAMES[c], err.0, err.1));
            }
        }
    }
    v
}

/// The returns of one configuration: ≤ the return window / ≤ 5 s / later / blocked / not InBathroom.
fn returns_line(m: &[VisitMeasures]) -> String {
    let w = door_leaf::return_window_s();
    let (mut a, mut b, mut l, mut bl, mut ni, mut er) = (0, 0, 0, 0, 0, 0);
    for y in m {
        match &y.ret {
            Ok(e4::Return::Left { after_s, .. }) if *after_s <= w => a += 1,
            Ok(e4::Return::Left { after_s, .. }) if *after_s <= e4::LATE_RETURN_S => b += 1,
            Ok(e4::Return::Left { .. }) => l += 1,
            Ok(e4::Return::Blocked) => bl += 1,
            Ok(e4::Return::NotInBathroom) => ni += 1,
            Err(_) => er += 1,
        }
    }
    format!("within {w:.1} s {a} / within {} s {b} / later {l} / blocked {bl} / not InBathroom {ni}{}", e4::LATE_RETURN_S, if er > 0 { format!(" / errored {er}") } else { String::new() })
}

/// Each visit whose return under c differs from R's, by how much.
fn return_deltas(m: &[Vec<VisitMeasures>], c: usize) -> Vec<String> {
    m[0].iter()
        .zip(&m[c])
        .filter_map(|(x, y)| match (&x.ret, &y.ret) {
            (Ok(e4::Return::Left { after_s: a0, .. }), Ok(e4::Return::Left { after_s: a1, .. })) if a0 != a1 => Some(format!("{} {a0:.1} → {a1:.1} s ({:+.1} s)", y.id, a1 - a0)),
            (Ok(r), Ok(s)) if r != s => Some(format!("{} {r:?} → {s:?}", y.id)),
            _ => None,
        })
        .collect()
}

/// `--part-e5-score`: E5's one scoring run on its four pinned sets
/// (E5.6 step 6), from a clean worktree at the pins commit, after each set's
/// checks (`checked_set`), M1 only. A visit whose measure errors fails the
/// bars that need it; the page and the decision are written regardless.
pub(super) fn score(lab: &Lab, a: &Args) -> Result<(), String> {
    const MODE: &str = "--part-e5-score";
    own_outputs(a, MODE)?;
    let head = pins_commit_checkout(a)?;
    let h = part_e::stature(a)?;
    let (model, sha) = part_e4::m1_model(&a.models, &a.part_e_registration, MODE)?;
    let checked: Vec<(E5Set, EpisodeSet, String)> = E5Set::ALL.iter().map(|&s| checked_set(lab, a, s).map(|(es, f)| (s, es, f))).collect::<Result<_, _>>()?;
    let cfgs = configs();
    let r_is = which_r(&cfgs[0], h);
    let mut runs: Vec<(E5Set, Vec<ConfigRun>, FrameStats)> = Vec::new();
    for (set, es, _) in &checked {
        let stats = FrameStats::default();
        let r = run_checked(lab, model, es, &cfgs, &stats)?;
        runs.push((*set, r, stats));
    }
    let eps = |s: E5Set| &checked.iter().find(|x| x.0 == s).expect("checked").1.episodes;
    let run_of = |s: E5Set| runs.iter().find(|x| x.0 == s).expect("run");
    // (O6)'s seams over E-O and E-P, per configuration.
    let seams: Vec<leaf_retrain::Seams> = (0..4)
        .map(|c| {
            let mut s = leaf_retrain::Seams::default();
            for set in [E5Set::O, E5Set::P] {
                for (e, er) in eps(set).iter().zip(&run_of(set).1[c].episodes) {
                    s.add(&leaf_retrain::seams(e, &er.people));
                }
            }
            s
        })
        .collect();
    // Each set's alarms per configuration per episode.
    let alarms_of: Vec<Vec<Vec<Alarms>>> = runs.iter().map(|(set, r, _)| r.iter().map(|cr| eps(*set).iter().zip(&cr.outcomes).zip(&cr.episodes).map(|((e, o), er)| alarms(e, o, er)).collect()).collect()).collect();
    let mut md = format!("# Part E5: K and P on the shipped configuration under M1, on E-M, E-N, E-O and E-P\n\nOne scoring run (docs/results/perception_part_e5_preregistration.md, r3 with Amendments 1 and 2) at the pins commit {head}, from a clean worktree. M1 {sha}. R = `PerceptionConfig::default()` = {r_is}. Every set's source ({RENDERED_FROM}), pin, scripts and first visit of each kind checked before any inference.\n\n");
    let mut body = serde_json::Map::new();
    let mut passes = [true; 4];
    let mut all_errors: Vec<String> = Vec::new();
    for (si, (set, r, stats)) in runs.iter().enumerate() {
        let episodes = eps(*set);
        let _ = writeln!(md, "## {} ({} visits, {} frames)\n", set.name(), episodes.len(), load(&stats.frames));
        let mut set_json = serde_json::Map::new();
        let measures: Vec<Vec<VisitMeasures>> = if *set == E5Set::O { Vec::new() } else { r.iter().map(|cr| episodes.iter().zip(&cr.episodes).map(|(e, er)| visit_measures(*set, e, er)).collect()).collect() };
        let ep_measures: Vec<EpisodeMeasures> = if *set == E5Set::O { r.iter().map(|cr| episode_measures(episodes, cr)).collect() } else { Vec::new() };
        let errors = visit_errors(*set, &measures, &alarms_of[si]);
        for c in 1..4 {
            let mut b = decode_bars(stats, c)?;
            b.extend(match set {
                E5Set::M | E5Set::N => leaves_bars(*set, &measures, c),
                E5Set::P => visit_bars(&measures, c),
                E5Set::O => episode_bars(&ep_measures, &seams, c),
            });
            let ok = b.iter().all(|x| x.state != Some(false));
            passes[c] &= ok;
            let _ = writeln!(md, "**{}** against R: {}\n", NAMES[c], if ok { "every bar passes" } else { "a bar fails" });
            for x in &b {
                let label = match x.state {
                    Some(p) => format!(": **{}**", state_name(Some(p))),
                    None => String::new(),
                };
                let _ = writeln!(md, "- {} {}{label}{}", x.name, x.measure, if x.visits.is_empty() { String::new() } else { format!(" (visits: {})", x.visits.join(" ")) });
            }
            let _ = writeln!(md);
            set_json.insert(NAMES[c].into(), serde_json::json!(b.iter().map(|x| serde_json::json!({ "bar": x.name, "measure": x.measure, "state": state_name(x.state), "visits": x.visits })).collect::<Vec<_>>()));
        }
        // Reported, not bars (E5.3, and Amendment 2's zero targets).
        let _ = writeln!(md, "Reported:\n");
        if !measures.is_empty() {
            for c in 0..4 {
                let n = measures[c].len();
                let not_hers: Vec<String> = measures[c].iter().filter(|y| matches!(y.ret, Ok(e4::Return::Left { hers: false, .. }))).map(|y| y.id.clone()).collect();
                let _ = writeln!(md, "- {} returns: {}; return leaves not hers {} against the zero target{}", NAMES[c], returns_line(&measures[c]), of_n(not_hers.len(), n), if not_hers.is_empty() { String::new() } else { format!(" ({})", not_hers.join(" ")) });
                if *set != E5Set::P {
                    let (mut s, mut bad) = (leaf_retrain::Leaves::default(), 0);
                    for y in &measures[c] {
                        match &y.leaves {
                            Ok(l) => s.add(l),
                            Err(_) => bad += 1,
                        }
                    }
                    let _ = writeln!(md, "- {} against the zero target: wrong hand-overs {}, premature exits {}{}", NAMES[c], of_n(s.wrong, s.leaves), of_n(s.premature, s.leaves), if bad > 0 { format!(" ({bad} visits errored)") } else { String::new() });
                }
                if c > 0 {
                    let d = return_deltas(&measures, c);
                    let _ = writeln!(md, "- {}'s returns unlike R's: {}", NAMES[c], if d.is_empty() { "none".into() } else { d.join("; ") });
                }
            }
        }
        let n = load(&stats.frames);
        for c in 0..4 {
            let ch: Vec<usize> = (0..3).map(|k| load(&stats.changed[c][k])).collect();
            let _ = writeln!(md, "- {}: frames with two placed within 0.3 m {}; frames unlike R's, by R's people 0 / 1 / 2+: {} / {} / {}", NAMES[c], of_n(load(&stats.near[c]), n), ch[0], ch[1], ch[2]);
        }
        for (j, name) in ["R+P against R", "R+K+P against R+K"].iter().enumerate() {
            let _ = writeln!(md, "- The placements P moves, {name}: {} people on {} frames", load(&stats.p_moved[j][0]), of_n(load(&stats.p_moved[j][1]), n));
        }
        if !errors.is_empty() {
            let _ = writeln!(md, "- Measures that errored (their bars fail as inconclusive): {}", errors.join("; "));
        }
        let _ = writeln!(md);
        set_json.insert("errors".into(), serde_json::json!(errors));
        all_errors.extend(errors);
        body.insert(set.name().into(), serde_json::Value::Object(set_json));
    }
    let _ = writeln!(md, "## The alarms (A), across the four sets\n");
    let mut alarms_json = serde_json::Map::new();
    for c in 1..4 {
        let b = alarm_bars(&alarms_of, c);
        passes[c] &= b.iter().all(|x| x.state != Some(false));
        for x in &b {
            let label = match x.state {
                Some(p) => format!(": **{}**", state_name(Some(p))),
                None => String::new(),
            };
            let _ = writeln!(md, "- {} {} {}{label}{}", NAMES[c], x.name, x.measure, if x.visits.is_empty() { String::new() } else { format!(" (visits: {})", x.visits.join(" ")) });
        }
        alarms_json.insert(NAMES[c].into(), serde_json::json!(b.iter().map(|x| serde_json::json!({ "bar": x.name, "measure": x.measure, "state": state_name(x.state), "visits": x.visits })).collect::<Vec<_>>()));
    }
    // E5.4: R+K+P, then R+P, then R+K.
    let ships = [3usize, 2, 1].into_iter().find(|&c| passes[c]);
    let _ = writeln!(md, "\n## The decision (E5.4)\n\n{}\n", match ships {
        Some(c) => format!("{} passes every bar on all four sets: it ships (the first in E5.4's order).", NAMES[c]),
        None => "No candidate passes every bar: nothing ships, and R stays (E5.4).".into(),
    });
    println!("{md}");
    write_files(a, &md, &serde_json::json!({ "registration": "docs/results/perception_part_e5_preregistration.md", "amendments": ["Amendment 1", "Amendment 2"], "pinsCommit": head, "model": { "M1": sha }, "r": r_is, "renderedFrom": RENDERED_FROM, "sets": body, "alarms": alarms_json, "errors": all_errors, "passes": NAMES.iter().zip(passes).skip(1).map(|(n, p)| (n.to_string(), serde_json::json!(p))).collect::<serde_json::Map<_, _>>(), "ships": ships.map(|c| NAMES[c]) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_perception::decode::{Decoded, PersonDetection, Region};
    use vigil_perception::{FrameDetections, PlacedBy};

    fn region(cells: Vec<usize>) -> Region {
        Region { cells, bbox_px: [0.0; 4], centroid_px: [0.0; 2] }
    }

    fn person(cells: Vec<usize>, kp: [f32; 2]) -> PersonDetection {
        let mut keypoints = vec![[0.0, 0.0, 0.9]; 14];
        keypoints[8] = [kp[0], kp[1], 0.9];
        PersonDetection { region: region(cells), posture: PerceivedPosture::Standing, posture_confidence: 0.9, keypoints }
    }

    fn frame(people: Vec<PersonDetection>, positions: Vec<Option<[f32; 2]>>, placed: Vec<PlacedBy>) -> FrameDetections {
        FrameDetections { decoded: Decoded { people, walker: None, walkers: Vec::new(), robot: None }, positions, placed }
    }

    /// (K0): the same decoding passes; a changed region, posture or person
    /// count fails; on a frame with fewer than two people a moved placement
    /// fails (byte-identity), with two or more only the decoding counts.
    #[test]
    fn k0_compares_the_decoding_and_single_person_bytes() {
        let a = frame(vec![person(vec![100], [10.0, 20.0])], vec![Some([1.0, 1.0])], vec![PlacedBy::Joint(8)]);
        assert!(k0_holds(&a, &a.clone()).unwrap());
        let mut moved = a.clone();
        moved.positions[0] = Some([1.5, 1.0]);
        assert!(!k0_holds(&a, &moved).unwrap(), "one person: a moved placement is not byte-identical");
        assert_eq!(moved_placements(&a, &moved), 1);
        let mut other_region = a.clone();
        other_region.decoded.people[0].region = region(vec![101]);
        assert!(!k0_holds(&a, &other_region).unwrap());
        let two = frame(vec![person(vec![100], [10.0, 20.0]), person(vec![300], [40.0, 20.0])], vec![Some([1.0, 1.0]), Some([2.0, 1.0])], vec![PlacedBy::Joint(8); 2]);
        let mut two_moved = two.clone();
        two_moved.decoded.people[1].keypoints[8] = [41.0, 20.0, 0.9];
        two_moved.positions[1] = Some([2.1, 1.0]);
        assert!(k0_holds(&two, &two_moved).unwrap(), "two people: keypoints and placements may move");
        let mut one_less = two.clone();
        one_less.decoded.people.pop();
        assert!(!k0_holds(&two, &one_less).unwrap());
    }

    /// (K0)'s reported failures are in (episode, frame) order, whatever order
    /// they were found in, and each pair's go on its own candidate's line
    /// only: R+K's (against R) and R+K+P's (against R+P).
    #[test]
    fn k0_examples_are_sorted_and_split_by_pair() {
        let s = FrameStats::default();
        s.k0_failures.lock().unwrap().extend([("em03".to_string(), 7, 0), ("em01".to_string(), 9, 0), ("em01".to_string(), 2, 1), ("em00".to_string(), 4, 1)]);
        assert_eq!(k0_examples(&s, 0).unwrap(), ["em01 frame 9 (R+K against R)", "em03 frame 7 (R+K against R)"]);
        assert_eq!(k0_examples(&s, 1).unwrap(), ["em00 frame 4 (R+K+P against R+P)", "em01 frame 2 (R+K+P against R+P)"]);
        s.k0_fail[0].store(2, std::sync::atomic::Ordering::Relaxed);
        s.frames.store(10, std::sync::atomic::Ordering::Relaxed);
        let k = decode_bars(&s, 1).unwrap();
        assert_eq!((k[0].state, k[0].visits.len()), (Some(false), 2), "R+K's line: its own two");
        let kp = decode_bars(&s, 3).unwrap();
        assert_eq!(kp[0].visits, ["em00 frame 4 (R+K+P against R+P)", "em01 frame 2 (R+K+P against R+P)"], "R+K+P's line: its own only");
        assert!(decode_bars(&s, 2).unwrap().is_empty(), "R+P has no (K0) or (K1)");
    }

    /// (K1): two people within 1 mm by the same joint with the same keypoint
    /// count; the same point by other joints, or 2 mm apart, does not.
    #[test]
    fn k1_counts_one_keypoint_for_two() {
        let at = |x: f32, kp: f32, j: usize| (person(vec![100], [kp, 20.0]), Some([x, 1.0]), PlacedBy::Joint(j));
        let f = |a: (PersonDetection, Option<[f32; 2]>, PlacedBy), b: (PersonDetection, Option<[f32; 2]>, PlacedBy)| frame(vec![a.0, b.0], vec![a.1, b.1], vec![a.2, b.2]);
        assert!(shared_point(&f(at(1.0, 10.0, 8), at(1.0005, 10.0, 8))));
        assert!(!shared_point(&f(at(1.0, 10.0, 8), at(1.002, 10.0, 8))), "2 mm apart");
        assert!(!shared_point(&f(at(1.0, 10.0, 8), at(1.0, 11.0, 8))), "another keypoint");
        assert!(!shared_point(&f(at(1.0, 10.0, 8), at(1.0, 10.0, 10))), "another joint");
        assert!(within_0_3(&f(at(1.0, 10.0, 8), at(1.25, 30.0, 8))) && !within_0_3(&f(at(1.0, 10.0, 8), at(1.35, 30.0, 8))));
    }

    fn vm(id: &str, wrong: usize, premature: usize, ret: e4::Return, long: usize) -> VisitMeasures {
        VisitMeasures { id: id.into(), leaves: Ok(leaf_retrain::Leaves { leaves: 1, wrong, premature }), ret: Ok(ret), long_stay_frames: long, visit: None }
    }

    fn states(b: &[Bar]) -> Vec<Option<bool>> {
        b.iter().map(|x| x.state).collect()
    }

    /// E-M's bars: each of (M1)-(M5) fails on its own and names its visit; E-N has no (M5).
    #[test]
    fn e_m_s_bars_each_fail_on_their_own() {
        let ok = e4::Return::Left { after_s: 1.0, hers: true };
        let r = vec![vm("a", 0, 0, ok, 0), vm("b", 0, 0, ok, 0)];
        let all = |m: &[Vec<VisitMeasures>]| states(&leaves_bars(E5Set::M, m, 1));
        assert_eq!(all(&[r.clone(), r.clone()]), [Some(true); 5]);
        assert_eq!(all(&[r.clone(), vec![vm("a", 1, 0, ok, 0), r[1].clone()]])[0], Some(false), "(M1)");
        assert_eq!(leaves_bars(E5Set::M, &[r.clone(), vec![vm("a", 1, 0, ok, 0), r[1].clone()]], 1)[0].visits, ["a"], "(M1) names its visit");
        assert_eq!(all(&[r.clone(), vec![vm("a", 0, 1, ok, 0), r[1].clone()]])[1], Some(false), "(M2)");
        assert_eq!(all(&[r.clone(), vec![vm("a", 0, 0, e4::Return::Blocked, 0), r[1].clone()]])[2], Some(false), "(M3)");
        assert_eq!(all(&[r.clone(), vec![vm("a", 0, 0, e4::Return::Left { after_s: 5.2, hers: true }, 0), r[1].clone()]])[3], Some(false), "(M4)");
        assert_eq!(all(&[r.clone(), vec![vm("a", 0, 0, ok, 3), r[1].clone()]])[4], Some(false), "(M5)");
        assert_eq!(leaves_bars(E5Set::N, &[r.clone(), r], 1).len(), 4, "E-N: no (M5)");
    }

    /// A visit whose measure errors fails the bars that need it, as
    /// inconclusive, naming the visit; the other bars are still scored.
    #[test]
    fn an_erroring_visit_fails_only_its_bars() {
        let ok = e4::Return::Left { after_s: 1.0, hers: true };
        let r = vec![vm("a", 0, 0, ok, 0), vm("b", 0, 0, ok, 0)];
        let mut broken = r.clone();
        broken[1].ret = Err(("door_leaf::resident_gaps", "no frames".into()));
        let b = leaves_bars(E5Set::M, &[r.clone(), broken.clone()], 1);
        assert_eq!(states(&b), [Some(true), Some(true), Some(false), Some(false), Some(true)], "(M3) and (M4) need the return; (M1), (M2), (M5) do not");
        assert_eq!(b[2].visits, ["b (R+K)"]);
        assert!(b[2].measure.contains("inconclusive"));
        let errs = visit_errors(E5Set::M, &[r.clone(), broken], &[Vec::new(), Vec::new()]);
        assert_eq!(errs, ["E-M b under R+K: door_leaf::resident_gaps: no frames"]);
        // E-P: an erroring visit_of fails every (P1) and (P2) bar.
        let p = |v: Measured<door_leaf::Visit>| VisitMeasures { visit: Some(v), ..vm("p", 0, 0, ok, 0) };
        let good = door_leaf::Visit { entry: true, held: true, left: true, identity: true, ..door_leaf::Visit::default() };
        let pb = visit_bars(&[vec![p(Ok(good))], vec![p(Err(("door_leaf::visit_of", "x".into())))]], 1);
        assert!(pb.iter().all(|x| x.state == Some(false)) && pb.len() == 6);
    }

    /// (A1)-(A3): a fall R detects and the candidate misses fails (A1); a
    /// care-engine Fall alert R raises in the window and the candidate does
    /// not fails (A2); (A3) is vacuous with no eligible visit (no state, out
    /// of the AND), and fails on an eligible visit R raises on time and the
    /// candidate does not, or on an error.
    #[test]
    fn the_alarm_bars() {
        let fall = Alarms { id: "x".into(), fall: true, fall_detected: true, fall_alert: true, long_on_time: None };
        let quiet = Alarms { id: "y".into(), ..Alarms::default() };
        let st = |s: Vec<Vec<Vec<Alarms>>>| states(&alarm_bars(&s, 1));
        assert_eq!(st(vec![vec![vec![fall.clone(), quiet.clone()], vec![fall.clone(), quiet.clone()]]]), [Some(true), Some(true), None]);
        let vac = alarm_bars(&[vec![vec![quiet.clone()], vec![quiet.clone()]]], 1);
        assert_eq!((vac[2].measure.as_str(), vac[2].state), ("vacuous: 0 eligible visits", None));
        assert_eq!(st(vec![vec![vec![fall.clone()], vec![Alarms { fall_detected: false, ..fall.clone() }]]])[0], Some(false), "(A1)");
        assert_eq!(st(vec![vec![vec![fall.clone()], vec![Alarms { fall_alert: false, ..fall.clone() }]]])[1], Some(false), "(A2)");
        let long = Alarms { long_on_time: Some(Ok(true)), ..quiet.clone() };
        assert_eq!(st(vec![vec![vec![long.clone()], vec![Alarms { long_on_time: Some(Ok(false)), ..long.clone() }]]])[2], Some(false), "(A3)");
        assert_eq!(st(vec![vec![vec![long.clone()], vec![long.clone()]]])[2], Some(true));
        assert_eq!(st(vec![vec![vec![long.clone()], vec![Alarms { long_on_time: Some(Err(("e2::long_stay_outcome", "x".into()))), ..long }]]])[2], Some(false), "an error is inconclusive");
    }

    /// (A3) judges the longest true stay, the one that made the visit
    /// eligible, not the first.
    #[test]
    fn the_longest_stay_is_the_one_judged() {
        let t: Vec<f32> = (0..10).map(|i| i as f32).collect();
        let inside = [true, true, false, false, true, true, true, true, false, true];
        assert_eq!(longest_run(&inside, &t), Some((4, 7, 4.0)), "to its exit frame, 8");
        assert_eq!(longest_run(&[false; 3], &t[..3]), None);
        assert_eq!(longest_run(&[true, true, true], &t[..3]), Some((0, 2, 2.0)), "a stay running to the end");
        // The boundary: a stay that reaches long_bathroom_s only at its exit frame is eligible.
        let long = vigil_care::CareConfig::part_e_registered().long_bathroom_s;
        let tb = [0.0, 600.0, long - 0.2, long];
        assert_eq!(eligible_stay(&[true, true, true, false], &tb, long), Some((0, 2)));
        assert_eq!(eligible_stay(&[true, true, false, false], &tb, long), None, "its exit at 1,199.8 s");
    }

    /// An E5 cache names E5.2's source, or it is refused.
    #[test]
    fn a_cache_from_another_source_is_refused() {
        assert!(rendered_from_ok(E5Set::M, &format!("48 episodes, 70002 frames, seeds from 19000, Part E5 E-M as scripted, {RENDERED_FROM}\n")).is_ok());
        assert!(rendered_from_ok(E5Set::M, "48 episodes, rendered from commit 0123 (tree 4567) + patch sha256 89ab\n").is_err());
    }

    /// The configurations: R the default; K, P and both from it, nothing else
    /// changed. The run's R (at the pins commit) was the cell; since E5's
    /// product row (E5.4) the default is the R+P it scored, so the scorer,
    /// built at a later commit, names its R as neither.
    #[test]
    fn the_candidates_are_r_with_k_p_or_both() {
        let [r, k, p, kp] = configs();
        assert_eq!(r, PerceptionConfig::default());
        assert_eq!(PerceptionConfig { decode: r.decode, ..k }, r);
        assert_eq!(PerceptionConfig { joint_check_m: r.joint_check_m, ..p }, r);
        assert_eq!((kp.decode, kp.joint_check_m), (k.decode, p.joint_check_m));
        assert_eq!(e5::JOINT_CHECK_M, 1.0);
        assert_eq!(K0_PAIRS, [(1, 0), (3, 2)], "Amendment 1: R+K against R, R+K+P against R+P");
        let h = vigil_perception::POPULATION_STATURE_M.unwrap();
        let cell = part_e2::cell(h);
        assert!(!cell.decode.exclusive_keypoints && cell.joint_check_m.is_infinite(), "both off in the run's R, the cell");
        assert_eq!(r, PerceptionConfig { joint_check_m: e5::JOINT_CHECK_M, ..cell }, "the default is the run's R+P");
        assert_eq!(which_r(&cell, h), "the cell");
        assert_eq!(which_r(&vigil_perception::companion_fix(h), h), "C1");
        assert_eq!(which_r(&r, h), "neither the cell nor C1");
    }
}
