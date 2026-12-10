//! Part E4 on the product path (docs/results/perception_part_e4_preregistration.md;
//! `vigil_perception_lab::e4`): `--part-e4-render E-I|E-J|E-K|E-L` renders one
//! set into a new cache, and `--part-e4-score` is E4's one scoring run: each
//! set under the cell and under C1 (`vigil_perception::companion_fix`), M1,
//! one inference per frame (`run_configs`), with E4.3's bars. Every set is
//! checked first as E3's scorer checks its sets: the scripts against this
//! build, the pin (`e4::E4_PINS`), and the first visit of each kind rendered
//! again, byte-identical.
//!
//! A render runs at a commit with no tracked changes, or (E4.6 step 2) from
//! a scratch tree named by `--part-e4-scratch-base TREE`: its index must be
//! that tree, nothing under it untracked, and its worktree that tree plus
//! one patch, whose sha256 the render records (`provenance`).

use super::*;
use vigil_core::state::PersonState;
use vigil_perception_lab::e2;
use vigil_perception_lab::e4::{self, E4Set, Measure, Return};

/// A set's cache directory under --data.
fn dir(a: &Args, set: E4Set) -> PathBuf {
    a.data.join(set.dir_name())
}

/// A set's visits, the bodies tracked as E2's sets', and their seed base.
fn visits(lab: &Lab, set: E4Set) -> Result<(Vec<Episode>, u64), String> {
    let mut v = e4::visits(lab, set)?;
    track_bodies(&mut v);
    Ok((v, set.seed_base()))
}

/// A git command's raw output in the current directory, refused on failure.
pub(super) fn git_raw(args: &[&str]) -> Result<Vec<u8>, String> {
    let out = std::process::Command::new("git").args(args).output().map_err(|e| format!("git {}: {e}", args.join(" ")))?;
    if !out.status.success() {
        return Err(format!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(out.stdout)
}

/// Where a render comes from. At a commit with no tracked changes: "commit C".
/// With `scratch_base` (a tree id): the checkout's index must be that tree
/// (`git diff --cached --quiet TREE`), no file may be untracked, and the
/// worktree's difference from it (`git diff --binary`) is the patch, whose
/// bytes' sha256 it records: "tree TREE + patch sha256 P". Refused otherwise.
fn provenance(scratch_base: Option<&str>) -> Result<String, String> {
    let Some(tree) = scratch_base else {
        let (commit, dirty) = checkout();
        if dirty {
            return Err("--part-e4-render renders at a commit, and this checkout has tracked changes (or name its base with --part-e4-scratch-base)".into());
        }
        return Ok(format!("commit {commit}"));
    };
    if !tree.chars().all(|c| c.is_ascii_hexdigit()) || tree.len() != 40 {
        return Err(format!("--part-e4-scratch-base {tree}: a tree id, 40 hex digits"));
    }
    Ok(format!("tree {tree} + patch sha256 {}", scratch_patch_sha256(tree)?))
}

/// A scratch tree's patch, as a render's provenance records it (Part E4's
/// and Part E5's): the checkout's index must be `tree` (`git diff --cached
/// --quiet TREE`), no file may be untracked, and the worktree's difference
/// from it (`git diff --binary`) is the patch. Its bytes' sha256, refused
/// otherwise.
pub(super) fn scratch_patch_sha256(tree: &str) -> Result<String, String> {
    let same = std::process::Command::new("git").args(["diff", "--cached", "--quiet", tree]).status().map_err(|e| e.to_string())?;
    if !same.success() {
        return Err(format!("the checkout's index is not tree {tree}"));
    }
    let untracked = String::from_utf8_lossy(&git_raw(&["ls-files", "--others", "--exclude-standard", "--full-name", ":/"])?).to_string();
    if let Some(f) = untracked.lines().next() {
        return Err(format!("{f}: untracked, so not in the patch (add it with git add -N)"));
    }
    let patch = git_raw(&["diff", "--binary"])?;
    Ok(sha256_hex(&patch))
}

/// `--part-e4-render SET`: the set into a new cache, never over one, from a
/// commit or a named scratch tree (`provenance`). With `--part-e-plan` it only
/// lists what it would write, with the scripts.tsv sha256, built without rendering.
pub(super) fn render(lab: &Lab, a: &Args, set: E4Set) -> Result<(), String> {
    let d = dir(a, set);
    let (eps, seed_base) = visits(lab, set)?;
    let (_, total) = offsets_of(&eps);
    if a.part_e_plan {
        println!("{} as scripted: {} visits, {total} frames, {:.2} GB into {}, scripts sha256 {}", set.name(), eps.len(), (total * PX) as f64 / 1e9, d.display(), door_leaf::scripts_sha256(&eps));
        return Ok(());
    }
    let from = provenance(a.part_e4_scratch_base.as_deref())?;
    eprintln!("Part E4 {}: rendering from {from}", set.name());
    if d.exists() {
        return Err(format!("{}: exists; Part E4 renders into new caches only", d.display()));
    }
    let what = format!("Part E4 {}", set.name());
    eprintln!("{what}: rendering {} visits, {total} frames from {from} (load average {})", eps.len(), load_average());
    let frames = render_frames(lab, &eps, &(0..eps.len()).collect::<Vec<_>>(), seed_base)?;
    write_cache(&d, &eps, &format!("{} episodes, {total} frames, seeds from {seed_base}, {what}, rendered from {from}\n", eps.len()), &frames)?;
    println!("| {} | as scripted | {total} | {} | {} |   rendered from {from}", set.name(), sha256_hex(&frames), door_leaf::scripts_sha256(&eps));
    Ok(())
}

/// A rendered set into its new cache `d` (Part E4's and Part E5's renders):
/// the visit scripts (scripts.tsv), `episodes_txt` (episodes.txt), and the
/// frames, written whole as frames.u8.partial and then renamed to frames.u8.
pub(super) fn write_cache(d: &Path, eps: &[Episode], episodes_txt: &str, frames: &[u8]) -> Result<(), String> {
    let io = |e: std::io::Error| format!("{}: {e}", d.display());
    std::fs::create_dir_all(d).map_err(io)?;
    std::fs::write(d.join("scripts.tsv"), door_leaf::scripts(eps)).map_err(io)?;
    std::fs::write(d.join("episodes.txt"), episodes_txt).map_err(io)?;
    let partial = d.join("frames.u8.partial");
    std::fs::write(&partial, frames).map_err(io)?;
    std::fs::rename(&partial, d.join("frames.u8")).map_err(io)
}

/// One set's cache, checked as E3.6 step 5 has it: the scripts against this
/// build, the frame count, the pin, and the first visit of each kind rendered
/// again, byte-identical. Refused on any difference, before any model runs.
fn checked_set(lab: &Lab, a: &Args, set: E4Set) -> Result<(EpisodeSet, String), String> {
    checked(lab, a, set, true)
}

/// `checked_set`, the pin included or not: E4.6 step 4 checks a rendered
/// set at the landing commit before its pins row exists.
fn checked(lab: &Lab, a: &Args, set: E4Set, pinned: bool) -> Result<(EpisodeSet, String), String> {
    let (eps, seed_base) = visits(lab, set)?;
    checked_cache(lab, &dir(a, set), eps, seed_base, |total, sha, eps| {
        if pinned {
            let pins = e4::pins();
            e2::check_pin(e4::pin_for(&pins, set)?, total, sha, &door_leaf::scripts_sha256(eps))?;
        }
        Ok(())
    })
}

/// A rendered cache `d` of `eps` (visit k seeded `seed_base` + k) against
/// this build, before any model runs (Part E4's and Part E5's checks): the
/// visit scripts, the frame count, `pin` (given the frame count, the
/// frames' sha256 and the visits), and the first visit of each kind
/// rendered again, byte-identical. Refused on any difference; the set and
/// its frames' sha256 otherwise.
pub(super) fn checked_cache(lab: &Lab, d: &Path, eps: Vec<Episode>, seed_base: u64, pin: impl FnOnce(usize, &str, &[Episode]) -> Result<(), String>) -> Result<(EpisodeSet, String), String> {
    let (offsets, total) = offsets_of(&eps);
    if std::fs::read_to_string(d.join("scripts.tsv")).ok().as_deref() != Some(door_leaf::scripts(&eps).as_str()) {
        return Err(format!("{}: the visit scripts differ from this build", d.join("scripts.tsv").display()));
    }
    let frames = read(&d.join("frames.u8"))?;
    if frames.len() != total * PX {
        return Err(format!("{}: not {total} frames", d.display()));
    }
    let sha = sha256_hex(&frames);
    pin(total, &sha, &eps)?;
    let es = EpisodeSet { episodes: eps, frames, offsets };
    if let Some((ep, i)) = &check_cache(lab, &es, seed_base)?.first_difference {
        return Err(format!("{}: differs from this build's render ({ep}, frame {i})", d.display()));
    }
    Ok((es, sha))
}

/// `--part-e4-check SET` (E4.6 step 4): a rendered set against this build,
/// before its pin exists: the scripts, the frame count, and the first visit
/// of each kind rendered again here, byte-identical. Prints the set's pins
/// line. Runs no model.
pub(super) fn check(lab: &Lab, a: &Args, set: E4Set) -> Result<(), String> {
    let (es, sha) = checked(lab, a, set, false)?;
    let (_, total) = offsets_of(&es.episodes);
    let (commit, dirty) = checkout();
    println!("| {} | as scripted | {total} | {sha} | {} |   checked at commit {commit}{}: the first visit of each kind rendered again, byte-identical", set.name(), door_leaf::scripts_sha256(&es.episodes), if dirty { " with tracked changes" } else { "" });
    Ok(())
}

/// The configurations, in order: the cell (the reference) and C1.
const NAMES: [&str; 2] = ["the cell", "C1"];

/// One visit under one configuration, as E4.3 reads it.
#[derive(Clone)]
struct Judged {
    id: String,
    /// E-I: missed or late; E-J, E-K: a wrong hand-over or a premature exit; E-L: entry, held or return missed.
    fails: bool,
    ret: Return,
    alerts: Vec<String>,
    long_stays: usize,
    outcome: Option<e2::LongStayOutcome>,
    class: Option<e2::Mechanism>,
    leaves: leaf_retrain::Leaves,
    visit: Option<door_leaf::Visit>,
}

fn judge(set: E4Set, e: &Episode, r: &EpisodeRun) -> Result<Judged, String> {
    let t: Vec<f32> = e.frames.iter().map(|f| f.t).collect();
    let gap = door_leaf::resident_gaps(e, &r.seen())?;
    let ret = e4::return_of(&t, &r.truth, &r.confirmed, &gap).map_err(|w| format!("{}: {w}", e.id))?;
    let raised = part_e2::long_stay_frames(r);
    let alerts = r.alerts.iter().map(|(i, al)| format!("{:?}@{i}", al.kind)).collect();
    let leaves = leaf_retrain::leaves(e, &r.truth, &r.confirmed, &r.seen())?;
    let mut j = Judged { id: e.id.clone(), fails: false, ret, alerts, long_stays: raised.len(), outcome: None, class: None, leaves, visit: None };
    match set.measure() {
        Measure::LongStay => {
            let long = vigil_care::CareConfig::part_e_registered().long_bathroom_s;
            let inside: Vec<bool> = r.truth.iter().map(|s| *s == Some(PersonState::InBathroom)).collect();
            let o = e2::long_stay_outcome(&t, &inside, &raised, long).map_err(|w| format!("{}: {w}", e.id))?;
            if o.fails() {
                let (views, leave) = part_e2::views_of(e, r);
                let entry = r.truth.iter().position(|s| *s == Some(PersonState::InBathroom)).unwrap_or(0);
                let exit = (entry..r.truth.len()).find(|&i| r.truth[i] != Some(PersonState::InBathroom)).unwrap_or(r.truth.len());
                j.class = Some(leave.map_or(e2::Mechanism::Other, |l| e2::classify(&views, entry, exit, l)));
            }
            j.fails = o.fails();
            j.outcome = Some(o);
        }
        Measure::Leaves => j.fails = j.leaves.wrong > 0 || j.leaves.premature > 0,
        Measure::Visit => {
            let v = door_leaf::visit_of(e, &r.truth, &r.confirmed, &r.seen())?;
            j.fails = !(v.entry && v.held && v.returned());
            j.visit = Some(v);
        }
    }
    Ok(j)
}

/// "k of n (95 %: lo-hi)", Wilson's interval.
fn of_n(k: usize, n: usize) -> String {
    let (lo, hi) = leaf_retrain::wilson(k, n);
    format!("{k} of {n} (95 %: {lo:.3}-{hi:.3})")
}

/// One set's bars (E4.3): each (name, text, pass).
fn bars(set: E4Set, j: &[Vec<Judged>]) -> Vec<(String, String, bool)> {
    let (cell, c1) = (&j[0], &j[1]);
    let n = c1.len();
    let rets = |v: &[Judged]| v.iter().map(|x| x.ret).collect::<Vec<_>>();
    let sum = |v: &[Judged]| v.iter().fold(leaf_retrain::Leaves::default(), |mut s, x| {
        s.add(&x.leaves);
        s
    });
    let ids = |ks: &[usize]| ks.iter().map(|&k| c1[k].id.clone()).collect::<Vec<_>>().join(", ");
    let mut out = Vec::new();
    let mut push = |name: &str, text: String, pass: bool| out.push((format!("({name})"), text, pass));
    match set {
        E4Set::I => {
            let new = e4::no_new(&c1.iter().map(|x| x.fails).collect::<Vec<_>>(), &cell.iter().map(|x| x.fails).collect::<Vec<_>>());
            push("I1", format!("visits failing under C1 that the cell catches: {}", if new.is_empty() { "none".into() } else { ids(&new) }), new.is_empty());
            let failing: Vec<String> = c1.iter().filter(|x| x.fails).map(|x| format!("{} ({:?})", x.id, x.class.unwrap_or(e2::Mechanism::Other))).collect();
            let other = c1.iter().any(|x| x.fails && x.class == Some(e2::Mechanism::Other));
            push("I2", format!("C1's failing visits, classed: {}", if failing.is_empty() { "none".into() } else { failing.join(", ") }), !other);
            let b = e4::blocked(&rets(c1));
            push("I3", format!("blocked returns under C1: {b}"), b == 0);
        }
        E4Set::J | E4Set::K => {
            let (s0, s1) = (sum(cell), sum(c1));
            let k = if set == E4Set::J { "J" } else { "K" };
            push(&format!("{k}1"), format!("wrong hand-overs: C1 {} ≤ the cell's {}", of_n(s1.wrong, s1.leaves), of_n(s0.wrong, s0.leaves)), e4::at_most(s1.wrong, s0.wrong));
            if set == E4Set::J {
                push("J2", format!("premature exits: C1 {} ≤ the cell's {}", of_n(s1.premature, s1.leaves), of_n(s0.premature, s0.leaves)), e4::at_most(s1.premature, s0.premature));
            }
            let b = e4::blocked(&rets(c1));
            push(&format!("{k}{}", if set == E4Set::J { 3 } else { 2 }), format!("blocked returns under C1: {b}"), b == 0);
            let (l0, l1) = (e4::late_returns(&rets(cell)), e4::late_returns(&rets(c1)));
            push(&format!("{k}{}", if set == E4Set::J { 4 } else { 3 }), format!("returns later than {} s: C1 {l1} ≤ the cell's {l0}", e4::LATE_RETURN_S), e4::at_most(l1, l0));
            if set == E4Set::J {
                let with: Vec<String> = c1.iter().filter(|x| x.long_stays > 0).map(|x| x.id.clone()).collect();
                push("J5", format!("visits with a LongBathroomStay under C1: {}", if with.is_empty() { "none".into() } else { with.join(", ") }), with.is_empty());
            }
        }
        E4Set::L => {
            let count = |v: &[Judged], f: fn(&door_leaf::Visit) -> bool| v.iter().filter(|x| x.visit.as_ref().is_some_and(f)).count();
            let measures: [(&str, fn(&door_leaf::Visit) -> bool); 3] = [("entry", |v| v.entry), ("held", |v| v.held), ("return within 1.5 s, the resident kept", |v| v.returned())];
            for (what, f) in measures {
                let (k0, k1) = (count(cell, f), count(c1, f));
                push("L1", format!("{what}: C1 {} ≥ {}", of_n(k1, n), e4::L1_AT_LEAST), k1 >= e4::L1_AT_LEAST);
                push("L2", format!("{what}: C1 {k1} ≥ the cell's {k0}"), k1 >= k0);
            }
        }
    }
    out
}

/// The returns, as reported (E4.3): ≤1.5 s, ≤5 s, later, blocked, not in the
/// bathroom at the exit, and the maximum.
fn returns_line(v: &[Judged]) -> String {
    let (mut a, mut b, mut c, mut blocked, mut not, mut max) = (0, 0, 0, 0, 0, 0f32);
    for x in v {
        match x.ret {
            Return::Left { after_s, .. } => {
                max = max.max(after_s);
                if after_s <= door_leaf::return_window_s() {
                    a += 1;
                } else if after_s <= e4::LATE_RETURN_S {
                    b += 1;
                } else {
                    c += 1;
                }
            }
            Return::Blocked => blocked += 1,
            Return::NotInBathroom => not += 1,
        }
    }
    format!("{a} / {b} / {c} / {blocked} / {not}, max {max:.1} s")
}

/// The one model `models` names, refused unless it is Part E's M1, the
/// model whose sha256 `registration` (Part E's) pins second
/// (`leaf_retrain::model_pins`), as Part E4's and Part E5's scorers take it
/// (`mode` names the scorer in the refusals). The model and its sha256.
pub(super) fn m1_model<'a>(models: &'a [PathBuf], registration: &Path, mode: &str) -> Result<(&'a PathBuf, String), String> {
    let [model] = models else { return Err(format!("{mode} --models M1: the shipped model, Part E's M1")) };
    let reg = std::fs::read_to_string(registration).map_err(|e| format!("{}: {e}", registration.display()))?;
    let m1 = leaf_retrain::model_pins(&reg)?[1].clone();
    let sha = file_sha256(model);
    if sha != m1 {
        return Err(format!("{mode}: {} has sha256 {sha}; Part E pins M1 at {m1}", model.display()));
    }
    Ok((model, sha))
}

/// `--part-e4-score`: Part E4's one scoring run, all four sets, the cell and
/// C1 from one inference per frame of M1. Refused before anything is scored:
/// H not pinned, a model other than Part E's M1, or a set unlike its pin or
/// this build's render (`checked_set`, every set checked before any runs).
pub(super) fn score(lab: &Lab, a: &Args) -> Result<(), String> {
    const MODE: &str = "--part-e4-score";
    own_outputs(a, MODE)?;
    let h = part_e::stature(a)?;
    let (model, sha) = m1_model(&a.models, &a.part_e_registration, MODE)?;
    let checked: Vec<(E4Set, EpisodeSet, String)> = E4Set::ALL.iter().map(|&s| checked_set(lab, a, s).map(|(es, f)| (s, es, f))).collect::<Result<_, _>>()?;
    let configs = [part_e2::cell(h), vigil_perception::companion_fix(h)];
    let mut md = format!("# Part E4: C1 against the cell under M1 on E-I, E-J, E-K and E-L\n\nOne scoring run (docs/results/perception_part_e4_preregistration.md). M1 {sha}; every set's pin, scripts and first visit of each kind checked before any inference. Returns: within {:.1} s / within {} s / later / blocked / not InBathroom at the true exit.\n\n", door_leaf::return_window_s(), e4::LATE_RETURN_S);
    let mut body = serde_json::Map::new();
    let mut all_pass = true;
    for (set, es, frames_sha) in &checked {
        let runs = run_configs(lab, model, es, &configs)?;
        let judged: Vec<Vec<Judged>> = runs.iter().map(|run| es.episodes.iter().zip(&run.episodes).map(|(e, r)| judge(*set, e, r)).collect::<Result<Vec<_>, _>>()).collect::<Result<_, _>>()?;
        let b = bars(*set, &judged);
        let pass = b.iter().all(|x| x.2);
        all_pass &= pass;
        let _ = writeln!(md, "## {} ({} visits)\n\n| configuration | failing visits | returns |\n|---|---|---|", set.name(), es.episodes.len());
        for (c, name) in NAMES.iter().enumerate() {
            let failing: Vec<&str> = judged[c].iter().filter(|x| x.fails).map(|x| x.id.as_str()).collect();
            let _ = writeln!(md, "| {name} | {} {} | {} |", of_n(failing.len(), judged[c].len()), failing.join(" "), returns_line(&judged[c]));
        }
        let _ = writeln!(md, "\n**Bars:**\n");
        for (name, text, ok) in &b {
            let _ = writeln!(md, "- {name} {text}: **{}**", if *ok { "pass" } else { "fail" });
        }
        // Reported: each visit whose C1 return is later than the cell's, and each return leave not hers.
        let later: Vec<String> = judged[0]
            .iter()
            .zip(&judged[1])
            .filter_map(|(x, y)| match (x.ret, y.ret) {
                (Return::Left { after_s: a0, .. }, Return::Left { after_s: a1, .. }) if a1 > a0 => Some(format!("{} {a0:.1} → {a1:.1} s", y.id)),
                (Return::Left { after_s: a0, .. }, other) if other != x.ret => Some(format!("{} {a0:.1} s → {other:?}", y.id)),
                _ => None,
            })
            .collect();
        let not_hers: Vec<String> = judged[0]
            .iter()
            .zip(&judged[1])
            .filter(|(x, y)| matches!(x.ret, Return::Left { hers: false, .. }) || matches!(y.ret, Return::Left { hers: false, .. }))
            .map(|(x, y)| {
                let h = |r: Return| matches!(r, Return::Left { hers: true, .. });
                format!("{} (the cell {}, C1 {}; alerts {})", y.id, if h(x.ret) { "hers" } else { "not hers" }, if h(y.ret) { "hers" } else { "not hers" }, if x.alerts == y.alerts { "the same" } else { "differ" })
            })
            .collect();
        let _ = writeln!(md, "\nReported: C1's returns later than the cell's: {}. Return leaves not hers: {}.\n", if later.is_empty() { "none".into() } else { later.join("; ") }, if not_hers.is_empty() { "none".into() } else { not_hers.join("; ") });
        body.insert(
            set.name().into(),
            serde_json::json!({
                "frames": frames_sha,
                "bars": b.iter().map(|(n, t, ok)| serde_json::json!({ "bar": n, "measure": t, "pass": ok })).collect::<Vec<_>>(),
                "failing": NAMES.iter().enumerate().map(|(c, n)| (n.to_string(), serde_json::json!(judged[c].iter().filter(|x| x.fails).map(|x| x.id.clone()).collect::<Vec<_>>()))).collect::<serde_json::Map<_, _>>(),
                "returns": NAMES.iter().enumerate().map(|(c, n)| (n.to_string(), serde_json::json!(returns_line(&judged[c])))).collect::<serde_json::Map<_, _>>(),
                "laterReturns": later,
                "notHers": not_hers,
                "pass": pass,
            }),
        );
    }
    let _ = writeln!(md, "## The decision (E4.4)\n\n{}\n", if all_pass { "Every bar passes on all four sets: C1 under M1 ships (E4.4)." } else { "A bar fails: nothing ships, and the cell stays (E4.4)." });
    write_page(a, &md, &serde_json::json!({ "registration": "docs/results/perception_part_e4_preregistration.md", "model": { "M1": sha }, "sets": body, "ships": all_pass }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn judged(id: &str, fails: bool, ret: Return, wrong: usize, premature: usize, long_stays: usize) -> Judged {
        Judged { id: id.into(), fails, ret, alerts: Vec::new(), long_stays, outcome: None, class: None, leaves: leaf_retrain::Leaves { leaves: 1, wrong, premature }, visit: None }
    }

    /// E-J's bars: wrong hand-overs and premature exits at most the cell's,
    /// no blocked return, late returns at most the cell's, and no
    /// LongBathroomStay; each fails on its own.
    #[test]
    fn e_j_s_bars_each_fail_on_their_own() {
        let ok = Return::Left { after_s: 0.8, hers: true };
        let late = Return::Left { after_s: 5.2, hers: true };
        let cell = vec![judged("ej00", true, ok, 1, 1, 0), judged("ej01", false, late, 0, 0, 0)];
        let pass = vec![judged("ej00", false, ok, 0, 0, 0), judged("ej01", false, late, 0, 0, 0)];
        assert!(bars(E4Set::J, &[cell.clone(), pass]).iter().all(|b| b.2));
        let fails = |c1: Vec<Judged>| bars(E4Set::J, &[cell.clone(), c1]).iter().filter(|b| !b.2).map(|b| b.0.clone()).collect::<Vec<_>>();
        assert_eq!(fails(vec![judged("ej00", true, ok, 2, 0, 0), judged("ej01", false, late, 0, 0, 0)]), ["(J1)"]);
        assert_eq!(fails(vec![judged("ej00", true, ok, 0, 2, 0), judged("ej01", false, late, 0, 0, 0)]), ["(J2)"]);
        assert_eq!(fails(vec![judged("ej00", false, Return::Blocked, 0, 0, 0), judged("ej01", false, late, 0, 0, 0)]), ["(J3)"]);
        assert_eq!(fails(vec![judged("ej00", false, late, 0, 0, 0), judged("ej01", false, late, 0, 0, 0)]), ["(J4)"]);
        assert_eq!(fails(vec![judged("ej00", false, ok, 0, 0, 1), judged("ej01", false, late, 0, 0, 0)]), ["(J5)"]);
    }

    /// E-I's bars: a visit C1 fails and the cell catches fails (I1), an
    /// unclassed failure fails (I2), and a blocked return fails (I3).
    #[test]
    fn e_i_s_bars_compare_with_the_cell_on_the_same_visits() {
        let ok = Return::Left { after_s: 0.8, hers: true };
        let cell = vec![judged("ei00", true, Return::NotInBathroom, 0, 0, 1), judged("ei01", false, ok, 0, 0, 1)];
        let mut c1 = vec![judged("ei00", true, Return::NotInBathroom, 0, 0, 0), judged("ei01", false, ok, 0, 0, 1)];
        c1[0].class = Some(e2::Mechanism::Split);
        assert!(bars(E4Set::I, &[cell.clone(), c1]).iter().all(|b| b.2), "a failure the cell shares, classed: passes");
        let mut new = vec![judged("ei00", false, ok, 0, 0, 1), judged("ei01", true, Return::NotInBathroom, 0, 0, 0)];
        new[1].class = Some(e2::Mechanism::Other);
        let failed: Vec<String> = bars(E4Set::I, &[cell.clone(), new]).into_iter().filter(|b| !b.2).map(|b| b.0).collect();
        assert_eq!(failed, ["(I1)", "(I2)"]);
        let blocked = vec![judged("ei00", false, Return::Blocked, 0, 0, 1), judged("ei01", false, ok, 0, 0, 1)];
        assert_eq!(bars(E4Set::I, &[cell, blocked]).into_iter().filter(|b| !b.2).map(|b| b.0).collect::<Vec<_>>(), ["(I3)"]);
    }

    /// A scratch base must be a tree id.
    #[test]
    fn a_scratch_base_is_a_tree_id() {
        assert!(provenance(Some("not a tree")).is_err());
        assert!(provenance(Some(&"g".repeat(40))).is_err());
    }
}
