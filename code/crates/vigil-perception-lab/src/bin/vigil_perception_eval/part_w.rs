//! Part W's non-inferiority sets on the product path
//! (docs/results/perception_m2_preregistration.md W.3.2;
//! `vigil_perception_lab::wsets`): `--part-w-render W-NA..W-NF` renders one
//! set into new caches, each of its Part E conditions (W-NA's four leaf
//! conditions, W-NB's two) or W-NF's one, as Part E2 renders E2-A to E2-E
//! and E-F, from the set's own seeds. From an export tree it takes
//! `--part-w-provenance BASE_SHA+PATCH_SHA256` (the registration's W.5),
//! written where the commit would be. Scores nothing.
//!
//! The render, the cache check, the runs and W.3.2's bars are built on
//! `wsets::Drawn`, so a later part that draws the same scripts on its own
//! seeds (the real-video plan's R-NA to R-NF, `part_rv`) renders, checks and
//! scores them by the same code.

use super::*;
use vigil_perception_lab::e2;
use vigil_perception_lab::leaf_retrain::{LongStay, Seams};
use vigil_perception_lab::wsets::{Drawn, WSet};

/// The scorer's fixture for the test against the code before REALVIDEO's row R1.
#[cfg(test)]
#[path = "part_w_fixture.rs"]
mod fixture;

/// The set's episodes or visits, the bodies tracked as E2's sets', and their
/// seed base: W-NA's script as E2-A's (the v2 kinds, odd ones in the
/// held-out v1 arrangement), the rest by E2's builder (`e2::visits`) at the
/// set's own base, the ids its own.
pub(super) fn episodes(lab: &Lab, set: Drawn) -> Result<(Vec<Episode>, u64), String> {
    let base = set.seed_base;
    let eps = match set.script {
        WSet::NA => episodes_of(lab, set.len(), base, &set_spec(lab, "v2", "v1")?)?,
        s => {
            let mut v = e2::visits(lab, s.e2(), base)?;
            // E2's builder names visits by its tag; the set's carry their own.
            for e in v.iter_mut() {
                e.id = e.id.replacen(s.e2().tag(), set.tag, 1);
            }
            track_bodies(&mut v);
            v
        }
    };
    if eps.len() != set.len() {
        return Err(format!("{}: {} episodes built, not {}", set.name, eps.len(), set.len()));
    }
    // Test builds only: a set drawn on the fixture's seeds (never a registered set's) cut to the fixture's size.
    #[cfg(test)]
    let eps = fixture::cut(base, eps);
    Ok((eps, base))
}

/// The caches a set renders into, with what each holds: (directory, the
/// condition's name, its episodes), in `Drawn::condition_names`' order.
pub(super) fn caches(a: &Args, set: Drawn, base: &[Episode]) -> Vec<(PathBuf, &'static str, Vec<Episode>)> {
    if set.script == WSet::NF {
        return vec![(a.data.join(set.nf_dir()), "as scripted", base.to_vec())];
    }
    set.conditions().into_iter().map(|c| (a.data.join(set.cache_dir_name(c)), c.name, door_leaf::with_door(base, c.door))).collect()
}

/// One new cache as its render wrote it.
pub(super) struct Rendered {
    pub cond: &'static str,
    pub frames: usize,
    pub frames_sha256: String,
    pub scripts_sha256: String,
    /// Where it was rendered from: the commit, or an export tree's provenance.
    pub from: String,
}

/// The set's caches, new ones only, never over one (`mode`, the flag that
/// asks): from a clean commit, or with `provenance` from an export tree.
/// Prints `line` of each cache as it is written: its row for the set's pins.
/// With `--part-e-plan` it only lists what it would write, with each
/// scripts.tsv sha256, built without rendering.
pub(super) fn render_caches(lab: &Lab, a: &Args, set: Drawn, mode: &str, provenance: Option<&str>, line: &dyn Fn(&Rendered) -> String) -> Result<(), String> {
    let (base, seed_base) = episodes(lab, set)?;
    let caches = caches(a, set, &base);
    if a.part_e_plan {
        for (d, cond, eps) in &caches {
            let (_, total) = offsets_of(eps);
            println!("{} {cond}: {} episodes, {total} frames, {:.2} GB into {}, scripts sha256 {}", set.name, eps.len(), (total * PX) as f64 / 1e9, d.display(), door_leaf::scripts_sha256(eps));
        }
        return Ok(());
    }
    let why = format!("{} renders into new caches only", set.part);
    if let Some(d) = caches.iter().map(|c| &c.0).find(|d| d.exists()) {
        return Err(format!("{}: exists; {why}", d.display()));
    }
    if provenance.is_none() {
        refuse_render(&caches.iter().map(|c| c.0.clone()).collect::<Vec<_>>(), mode, &why)?;
    }
    for (d, cond, eps) in &caches {
        let what = format!("{} {} {cond}", set.part, set.name);
        let (frames, frames_sha256, scripts_sha256, from) = render_new_cache_from(lab, d, eps, seed_base, &what, provenance)?;
        println!("{}", line(&Rendered { cond: *cond, frames, frames_sha256, scripts_sha256, from }));
    }
    Ok(())
}

/// `--part-w-render SET`: the set's caches, new ones only, never over one.
/// From a clean commit, or with `--part-w-provenance` from an export tree.
/// Prints each cache's row for Part W's pins (as Part E's pins table). With
/// `--part-e-plan` it only lists what it would write, with each scripts.tsv
/// sha256, built without rendering.
pub(super) fn render(lab: &Lab, a: &Args, set: WSet) -> Result<(), String> {
    let line = |r: &Rendered| format!("| {} | {} | {} | {} | {} |   rendered from {}", set.name(), r.cond, r.frames, r.frames_sha256, r.scripts_sha256, r.from);
    render_caches(lab, a, set.drawn(), "--part-w-render", a.part_w_provenance.as_deref(), &line)
}

/// One cache, checked and run: (set, condition), its episodes, each model's
/// run under one configuration, its frames' sha256.
pub(super) struct WRun {
    pub set: Drawn,
    pub cond: &'static str,
    pub episodes: Vec<Episode>,
    /// One run per model, in the order the models were given.
    pub runs: Vec<ConfigRun>,
    pub sha256: String,
}

/// The pin of (set, condition) in `pins`, the set's part pinning it: refused if none, or two.
fn pin_of<'p>(pins: &'p [leaf_retrain::Pin], set: &Drawn, cond: &str) -> Result<&'p leaf_retrain::Pin, String> {
    vigil_perception_lab::wsets::pin_of(pins, set.part, set.name, cond)
}

/// One cache of `set` against this build, before any model runs on it:
/// with its pin, this build's frames and scripts against the pin first;
/// then the cache's scripts against this build's, its frames.u8 (the frame
/// count, and with the pin its sha256), and the first episode of each kind
/// rendered again, byte-identical (`check_cache`). Its frames and their sha256.
pub(super) fn checked_cache(lab: &Lab, set: Drawn, dir: &Path, cond: &str, eps: Vec<Episode>, seed_base: u64, pin: Option<&leaf_retrain::Pin>) -> Result<(EpisodeSet, String), String> {
    let (offsets, total) = offsets_of(&eps);
    if let Some(p) = pin {
        let scripts_sha = door_leaf::scripts_sha256(&eps);
        if (total, scripts_sha.as_str()) != (p.frames, p.scripts_sha256.as_str()) {
            return Err(format!("{} {cond}: this build has {total} frames and scripts {scripts_sha}; the pin {} and {}", set.name, p.frames, p.scripts_sha256));
        }
    }
    if std::fs::read_to_string(dir.join("scripts.tsv")).ok().as_deref() != Some(door_leaf::scripts(&eps).as_str()) {
        return Err(format!("{}: the scripts differ from this build's", dir.join("scripts.tsv").display()));
    }
    let frames = read(&dir.join("frames.u8"))?;
    let sha = sha256_hex(&frames);
    if frames.len() != total * PX || pin.is_some_and(|p| sha != p.sha256) {
        let want = pin.map_or(format!("this build {total} frames"), |p| format!("the pin {total} frames, {}", p.sha256));
        return Err(format!("{}: {} bytes, sha256 {sha}; {want}", dir.display(), frames.len()));
    }
    let es = EpisodeSet { episodes: eps, frames, offsets };
    if let Some((ep, i)) = &check_cache(lab, &es, seed_base)?.first_difference {
        return Err(format!("{}: differs from this build's render ({ep}, frame {i})", dir.display()));
    }
    Ok((es, sha))
}

/// Every cache of `sets`, checked and run. Every cache's pin is found
/// first (`pin`, by set and condition), before anything is read. Then per
/// cache, before any model runs on it, `checked_cache` with its pin; then
/// each model, one inference per frame, under `config`.
pub(super) fn run_sets(lab: &Lab, a: &Args, sets: &[Drawn], pin: &dyn Fn(&Drawn, &str) -> Result<leaf_retrain::Pin, String>, models: &[PathBuf], config: PerceptionConfig) -> Result<Vec<WRun>, String> {
    let pins: Vec<Vec<leaf_retrain::Pin>> = sets.iter().map(|d| d.condition_names().into_iter().map(|c| pin(d, c)).collect::<Result<Vec<_>, String>>()).collect::<Result<_, String>>()?;
    let mut out = Vec::new();
    for (set, set_pins) in sets.iter().zip(&pins) {
        let (base, seed_base) = episodes(lab, *set)?;
        for ((d, cond, eps), p) in caches(a, *set, &base).into_iter().zip(set_pins) {
            if p.condition != cond {
                return Err(format!("{} {cond}: the pin found is {}'s", set.name, p.condition));
            }
            let (es, sha) = checked_cache(lab, *set, &d, cond, eps, seed_base, Some(p))?;
            eprintln!("{} {} {cond}: {} episodes, {} frames, {} models (load average {})", set.part, set.name, es.episodes.len(), offsets_of(&es.episodes).1, models.len(), load_average());
            let mut runs = Vec::new();
            for m in models {
                runs.push(run_configs(lab, m, &es, &[config])?.remove(0));
            }
            out.push(WRun { set: *set, cond, episodes: es.episodes, runs, sha256: sha });
        }
    }
    Ok(out)
}

/// W.3.2's bars by the scripts of the sets each reads, in the scorer's order.
const BAR_SETS: [(&str, &[WSet]); 8] = [
    ("(a) the door leaf, Part A,", &[WSet::NA]),
    ("(a, b) the door leaf, Part B,", &[WSet::NB]),
    ("(c) wrong hand-overs and premature exits", &[WSet::NC]),
    ("(c) wrong hand-overs and premature exits", &[WSet::ND]),
    ("(d) long stays raised on time", &[WSet::NE]),
    ("(e) the regression bars", &[WSet::NA]),
    ("(f) the posture seam", &[WSet::NA, WSet::NB]),
    ("E-G's bars", &[WSet::NF]),
];

/// The bars of `BAR_SETS` not judged on a run holding the sets of the
/// scripts `present`: each with the sets it needs, by their names (`name`).
pub(super) fn unjudged(present: &[WSet], name: &dyn Fn(WSet) -> &'static str) -> Vec<String> {
    BAR_SETS
        .iter()
        .filter(|(_, need)| !need.iter().all(|s| present.contains(s)))
        .map(|(bar, need)| format!("{bar} on {}", need.iter().map(|s| name(*s)).collect::<Vec<_>>().join(" and ")))
        .collect()
}

/// W.3.2's rows and verdicts, and the bars not judged.
pub(super) struct Bars {
    /// (measure, the old model's value, the new model's).
    pub rows: Vec<(String, String, String)>,
    pub verdicts: Vec<(String, bool)>,
    pub not_judged: Vec<String>,
}

/// W.3.2's rows and bars on the runs `all`, as Part W's registration has
/// them: model `new` against model `old` (indices into each run's `runs`),
/// named `labels` (old's, new's: "M1" and "M2" in Part W's run). `family`
/// names the set that draws each script. Each bar reads its own sets, and a
/// bar whose sets are not all in `all` is not judged (`unjudged`).
pub(super) fn bars(all: &[WRun], family: &[Drawn], old: usize, new: usize, labels: (&str, &str)) -> Result<Bars, String> {
    let (o, n) = labels;
    let of = |script: WSet| all.iter().filter(move |r| r.set.script == script).collect::<Vec<&WRun>>();
    let name = |script: WSet| family.iter().find(|d| d.script == script).map_or(script.name(), |d| d.name);
    let present: Vec<WSet> = WSet::ALL.into_iter().filter(|s| !of(*s).is_empty()).collect();
    let mut rows: Vec<(String, String, String)> = Vec::new();
    let mut verdicts: Vec<(String, bool)> = Vec::new();
    // E2 (a) and (b), the door leaf with the old model in the control's place: Part A on NA's set, Part B on NB's.
    for r in of(WSet::NA) {
        let (f1, f2) = (LeafFigures::of(&r.episodes, &r.runs[old]), LeafFigures::of(&r.episodes, &r.runs[new]));
        verdicts.extend(part_a_verdicts(&format!("(a) {}, {n} against {o},", r.set.name), r.cond, &f1, &f2));
    }
    for r in of(WSet::NB) {
        let (v1, v2) = (visits_of(&r.episodes, &r.runs[old])?, visits_of(&r.episodes, &r.runs[new])?);
        let (k1, k2) = (part_e::kept(&v1), part_e::kept(&v2));
        rows.push((format!("{} {}: entry / held / returned", r.set.name, r.cond), format!("{} / {} / {} of {}", k1[0], k1[1], k1[2], v1.len()), format!("{} / {} / {} of {}", k2[0], k2[1], k2[2], v2.len())));
        verdicts.extend(part_b_verdicts(&format!("(a, b) {} {}, {n} against {o}", r.set.name, r.cond), misses(&v1), misses(&v2)));
    }
    // E2 (c) and E3's E-H bar: wrong hand-overs and premature exits on NC's and ND's sets.
    for r in of(WSet::NC).into_iter().chain(of(WSet::ND)) {
        let (l1, l2) = (part_e::leaves_of(&r.episodes, &r.runs[old])?.0, part_e::leaves_of(&r.episodes, &r.runs[new])?.0);
        rows.push((format!("{}: leaves / wrong hand-overs / premature exits", r.set.name), format!("{} / {} / {}", l1.leaves, l1.wrong, l1.premature), format!("{} / {} / {}", l2.leaves, l2.wrong, l2.premature)));
        verdicts.push((format!("(c) {}: {n}'s wrong hand-overs {} ≤ {o}'s {}, premature exits {} ≤ {o}'s {}", r.set.name, l2.wrong, l1.wrong, l2.premature, l1.premature), vigil_perception_lab::e3::non_inferior((l2.wrong, l2.premature), (l1.wrong, l1.premature))));
    }
    // E2 (d) and N-54: every long stay of NE's set entered and raised on time, under the new model.
    for r in of(WSet::NE) {
        let (s1, s2) = (part_e::long_stays_of(&r.episodes, &r.runs[old])?, part_e::long_stays_of(&r.episodes, &r.runs[new])?);
        let on_time = |s: &[LongStay]| s.iter().filter(|l| l.entry && l.timer).count();
        rows.push((format!("{}: long stays entered and raised on time", r.set.name), format!("{} of {}", on_time(&s1), s1.len()), format!("{} of {}", on_time(&s2), s2.len())));
        verdicts.push((format!("(d) {}: {n} raises LongBathroomStay on time in {} of {} (all, N-54's rule)", r.set.name, on_time(&s2), s2.len()), on_time(&s2) == s2.len() && !s2.is_empty()));
    }
    // E2 (e), regression on NA's set's no-leaf condition.
    if present.contains(&WSet::NA) {
        let no_leaf = of(WSet::NA).into_iter().find(|r| r.cond == "no leaf").ok_or(format!("{} has no 'no leaf' condition", name(WSet::NA)))?;
        let (t1, t2) = (&no_leaf.runs[old].tally, &no_leaf.runs[new].tally);
        let na = no_leaf.set.name;
        rows.push((format!("{na} no leaf: falls detected / false falls"), format!("{} / {}", t1.falls_detected, t1.false_falls), format!("{} / {}", t2.falls_detected, t2.false_falls)));
        rows.push((format!("{na} no leaf: bed exits detected / false bed exits / false 'without aid'"), format!("{} / {} / {}", t1.exits_detected, t1.false_exits, t1.false_without_aid), format!("{} / {} / {}", t2.exits_detected, t2.false_exits, t2.false_without_aid)));
        verdicts.push((format!("(e) falls detected {} ≥ {o}'s {}", t2.falls_detected, t1.falls_detected), t2.falls_detected >= t1.falls_detected));
        verdicts.push((format!("(e) false falls {} ≤ {o}'s {}", t2.false_falls, t1.false_falls), t2.false_falls <= t1.false_falls));
        verdicts.push((format!("(e) bed exits detected {} ≥ {o}'s {}", t2.exits_detected, t1.exits_detected), t2.exits_detected >= t1.exits_detected));
        verdicts.push((format!("(e) false bed exits {} ≤ {o}'s {}", t2.false_exits, t1.false_exits), t2.false_exits <= t1.false_exits));
        verdicts.push((format!("(e) false 'walking without the aid' {} ≤ {o}'s {}", t2.false_without_aid, t1.false_without_aid), t2.false_without_aid <= t1.false_without_aid));
        let agree = |run: &ConfigRun| run.episodes.iter().map(|e| leaf_retrain::agreement(&e.tally)).collect::<Vec<Counts>>();
        let (dp, db) = door_leaf::paired_bound(&agree(&no_leaf.runs[old]), &agree(&no_leaf.runs[new]), door_leaf::recall_drop_pp);
        verdicts.push((format!("(e) resident-state agreement drop {dp:.3} pp, upper bound {db:.3} ≤ {} pp", leaf_retrain::AGREEMENT_DROP_MAX_PP), db <= leaf_retrain::AGREEMENT_DROP_MAX_PP));
        let (a1, a2) = (part_e::aid_p95_of(&no_leaf.runs[old]), part_e::aid_p95_of(&no_leaf.runs[new]));
        rows.push((format!("{na} no leaf: resident state = truth / aid placement p95 (m)"), format!("{:.4} / {a1:.3}", t1.agreement()), format!("{:.4} / {a2:.3}", t2.agreement())));
        verdicts.push((format!("(e) aid placement p95 {a2:.3} m ≤ {o}'s {a1:.3} + {} m", leaf_retrain::P95_MARGIN_M), a2 <= a1 + leaf_retrain::P95_MARGIN_M));
    }
    // E2 (f), the posture seam over NA's and NB's sets together.
    if present.contains(&WSet::NA) && present.contains(&WSet::NB) {
        let seams = |m: usize| {
            let mut s = Seams::default();
            for r in of(WSet::NA).into_iter().chain(of(WSet::NB)) {
                for (e, er) in r.episodes.iter().zip(&r.runs[m].episodes) {
                    s.add(&leaf_retrain::seams(e, &er.people));
                }
            }
            s
        };
        let (s1, s2) = (seams(old), seams(new));
        let (j1, j2) = (part_e::jump_p95(&s1, None), part_e::jump_p95(&s2, None));
        rows.push((format!("{} and {}: posture switches / placement jump p95 (m) / breaks within 1 s", name(WSet::NA), name(WSet::NB)), format!("{} / {j1:.3} / {}", s1.switches, s1.breaks), format!("{} / {j2:.3} / {}", s2.switches, s2.breaks)));
        verdicts.push((format!("(f) placement jump p95 {j2:.3} m ≤ {o}'s {j1:.3} + {} m", leaf_retrain::P95_MARGIN_M), j2 <= j1 + leaf_retrain::P95_MARGIN_M));
        verdicts.push((format!("(f) track and identity breaks {} ≤ {o}'s {}", s2.breaks, s1.breaks), s2.breaks <= s1.breaks));
    }
    // E3's E-G bars on NF's set: no visit fails under the new model that the old one catches, no more failures, none of the new model's "Other".
    let long = vigil_care::CareConfig::part_e_registered().long_bathroom_s;
    for r in of(WSet::NF) {
        let outcomes = |run: &ConfigRun| -> Result<Vec<e2::LongStayOutcome>, String> {
            r.episodes
                .iter()
                .zip(&run.episodes)
                .map(|(e, er)| {
                    let t: Vec<f32> = e.frames.iter().map(|f| f.t).collect();
                    let inside: Vec<bool> = er.truth.iter().map(|s| *s == Some(vigil_core::state::PersonState::InBathroom)).collect();
                    e2::long_stay_outcome(&t, &inside, &part_e2::long_stay_frames(er), long).map_err(|why| format!("{}: {why}", e.id))
                })
                .collect()
        };
        let (o1, o2) = (outcomes(&r.runs[old])?, outcomes(&r.runs[new])?);
        let fails = |o: &[e2::LongStayOutcome]| o.iter().filter(|x| x.fails()).count();
        let new_failures: Vec<String> = part_e2::new_failures(&o2, &o1).iter().map(|&k| r.episodes[k].id.clone()).collect();
        let mut other = Vec::new();
        for (k, x) in o2.iter().enumerate() {
            if x.fails() {
                let er = &r.runs[new].episodes[k];
                let (views, leave) = part_e2::views_of(&r.episodes[k], er);
                let entry = er.truth.iter().position(|s| *s == Some(vigil_core::state::PersonState::InBathroom)).unwrap_or(0);
                let exit = (entry..er.truth.len()).find(|&i| er.truth[i] != Some(vigil_core::state::PersonState::InBathroom)).unwrap_or(er.truth.len());
                if leave.map_or(e2::Mechanism::Other, |l| e2::classify(&views, entry, exit, l)) == e2::Mechanism::Other {
                    other.push(r.episodes[k].id.clone());
                }
            }
        }
        rows.push((format!("{}: long stays missed or late", r.set.name), part_e::of_n(fails(&o1), o1.len()), part_e::of_n(fails(&o2), o2.len())));
        verdicts.push((format!("E-G: visits failing under {n} that {o} catches: {}", if new_failures.is_empty() { "none".into() } else { new_failures.join(", ") }), new_failures.is_empty()));
        verdicts.push((format!("E-G: {n}'s failures {} ≤ {o}'s {}", fails(&o2), fails(&o1)), fails(&o2) <= fails(&o1)));
        verdicts.push((format!("E-G: {n}'s failures classed Other: {}", if other.is_empty() { "none".into() } else { other.join(", ") }), other.is_empty()));
    }
    Ok(Bars { rows, verdicts, not_judged: unjudged(&present, &name) })
}

/// `--part-w-score --models M1,M2`: W.3.2's one scoring run, every set, from
/// one inference per frame per model, M2 against M1 under the shipped default
/// (`scored_config`, the registration's Amendment 7). Refused before anything
/// is scored: M1 other than Part E's pin, M2 other than
/// `wsets::M2_INT8_SHA256` (or that pin missing), any set unlike its pin or
/// this build's render. Then each bar of W.3.2, one central table (a row per
/// measure, M1 and M2 side by side) and the verdicts, on a page whose heading
/// names the configuration and in a JSON body that records it (`page`).
pub(super) fn score(lab: &Lab, a: &Args) -> Result<(), String> {
    use vigil_perception_lab::wsets;
    let family: Vec<Drawn> = WSet::ALL.iter().map(|w| w.drawn()).collect();
    score_on(lab, a, &family, &wsets::pins(), wsets::M2_INT8_SHA256)
}

/// `score` on the sets `family`, their caches pinned by `pins` and M2 by
/// `m2_pin`: Part W's run passes its six sets, `wsets::pins()` and
/// `wsets::M2_INT8_SHA256` (`score`); the test against the code before
/// REALVIDEO's row R1 passes its fixture's (part_w_fixture.rs).
fn score_on(lab: &Lab, a: &Args, family: &[Drawn], pins: &[leaf_retrain::Pin], m2_pin: Option<&str>) -> Result<(), String> {
    const MODE: &str = "--part-w-score";
    own_outputs(a, MODE)?;
    let [m1, m2] = &a.models[..] else {
        return Err(format!("{MODE} --models M1,M2: the shipped INT8, then M2's"));
    };
    let models = [m1.clone(), m2.clone()];
    let shas = [file_sha256(m1), file_sha256(m2)];
    let reg = std::fs::read_to_string(&a.part_e_registration).map_err(|e| format!("{}: {e}", a.part_e_registration.display()))?;
    let m1_pin = leaf_retrain::model_pins(&reg)?[1].clone();
    if shas[0] != m1_pin {
        return Err(format!("{MODE}: {} has sha256 {}; Part E pins M1 at {m1_pin}", m1.display(), shas[0]));
    }
    let m2_pin = m2_pin.ok_or("--part-w-score refused: M2 is not pinned (wsets::M2_INT8_SHA256): nothing of Part W is scored before M2's pins amendment")?;
    if shas[1] != m2_pin {
        return Err(format!("{MODE}: {} has sha256 {}; Part W pins M2 at {m2_pin}", m2.display(), shas[1]));
    }
    // Every set is checked (and run) before any bar is read.
    let (config, record) = scored_config();
    let all = run_sets(lab, a, family, &|d, c| pin_of(pins, d, c).cloned(), &models, config)?;
    let Bars { rows, verdicts, .. } = bars(&all, family, 0, 1, ("M1", "M2"))?;
    let (md, body) = page(&record, &shas, &all, &rows, &verdicts);
    write_page(a, &md, &body)
}

/// The configuration Part W scores under (the registration's Amendment 7):
/// `PerceptionConfig::default()` at this commit, never an override
/// (Amendment 5), with what the outputs record of it (`configs::record`):
/// its name (`configs::default_name`) and its Debug string.
fn scored_config() -> (PerceptionConfig, (String, String)) {
    let config = PerceptionConfig::default();
    let record = configs::record(configs::default_name().unwrap_or("PerceptionConfig::default()"), &config);
    (config, record)
}

/// W.3.2's page and JSON body. The heading names the configuration the run
/// ran under, and the body records it (`config`: its name and Debug string,
/// `record`); the rest is the run's.
fn page(record: &(String, String), shas: &[String; 2], all: &[WRun], rows: &[(String, String, String)], verdicts: &[(String, bool)]) -> (String, serde_json::Value) {
    let passes = verdicts.iter().all(|v| v.1);
    let mut md = format!(
        "# Part W, W.3.2: M2 against M1 under `{}`, on fresh seeds\n\nOne scoring run (docs/results/perception_m2_preregistration.md W.3.2). M1 {} and M2 {}, both under `PerceptionConfig::default()`; every cache checked against its pin and re-rendered before any inference.\n\n| measure | M1 | M2 |\n|---|---|---|\n",
        record.0, shas[0], shas[1]
    );
    for (name, x, y) in rows {
        md += &format!("| {name} | {x} | {y} |\n");
    }
    md += "\n## The bars\n\n";
    for (t, ok) in verdicts {
        md += &format!("- {}: {t}\n", if *ok { "pass" } else { "FAIL" });
    }
    md += &format!("\nW.3.2: {}.\n", if passes { "every bar passes" } else { "a bar fails: M2 does not ship (W.4)" });
    let body = serde_json::json!({
        "registration": "docs/results/perception_m2_preregistration.md",
        "config": { "name": record.0, "debug": record.1 },
        "models": { "M1": shas[0], "M2": shas[1] },
        "frames": all.iter().map(|r| serde_json::json!({ "set": r.set.name, "condition": r.cond, "sha256": r.sha256 })).collect::<Vec<_>>(),
        "rows": rows.iter().map(|(n, x, y)| serde_json::json!({ "measure": n, "M1": x, "M2": y })).collect::<Vec<_>>(),
        "verdicts": verdicts.iter().map(|(t, ok)| serde_json::json!({ "bar": t, "pass": ok })).collect::<Vec<_>>(),
        "passes": passes,
    });
    (md, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each set is built from its own seeds with E2's script: W-NC's visits
    /// are E2-C's builder at 24600 + k (E3's E-H script), their scripts equal
    /// E2's builder's at that base but for the ids, and the ids are Part W's.
    #[test]
    fn part_w_sets_are_e2s_scripts_on_their_own_seeds() {
        let lab = Lab::world().unwrap();
        let (w, base) = episodes(&lab, WSet::NC.drawn()).unwrap();
        assert_eq!((w.len(), base), (48, 24_600));
        let e2c = e2::visits(&lab, e2::E2Set::C, 24_600).unwrap();
        for (x, y) in w.iter().zip(&e2c) {
            assert_eq!(x.id, y.id.replacen("e2c", "wnc", 1));
            assert!(x.id.starts_with("wnc"));
            assert_eq!(x.frames.len(), y.frames.len(), "{}", x.id);
        }
        // Another base gives other visits: the seeds are what makes the set fresh.
        let other = e2::visits(&lab, e2::E2Set::C, e2::E2Set::C.seed_base()).unwrap();
        let head = |e: &Episode| serde_json::to_string(&e.frames[..e.frames.len().min(10)]).unwrap();
        let differ = w.iter().zip(&other).filter(|(x, y)| head(x) != head(y)).count();
        assert!(differ > 0, "W-NC's visits are E2-C's");
    }

    /// A pin is found by set and condition, once; none or two is refused.
    #[test]
    fn a_cache_is_scored_only_with_exactly_one_pin() {
        let pin = |set: &str, cond: &str| leaf_retrain::Pin { set: set.into(), condition: cond.into(), frames: 1, sha256: "s".into(), scripts_sha256: "t".into() };
        let pins = vec![pin("W-NC", "as scripted"), pin("W-NA", "no leaf"), pin("W-NA", "no leaf")];
        assert!(pin_of(&pins, &WSet::NC.drawn(), "as scripted").is_ok());
        assert!(pin_of(&pins, &WSet::ND.drawn(), "as scripted").unwrap_err().contains("Part W pins nothing"));
        assert!(pin_of(&pins, &WSet::NA.drawn(), "no leaf").unwrap_err().contains("twice"));
    }

    /// The provenance of an export tree: a 40-hex base and a 64-hex patch sha256.
    #[test]
    fn a_provenance_is_a_base_and_a_patch_sha256() {
        let base = "08c650b644666b84ed5a4628a05d5e7e7f9780c0";
        let patch = "75b351227862459a02907414b047d243567fb0c7e5e99779baba086edd275130";
        assert!(provenance_ok(&format!("{base}+{patch}")));
        assert!(!provenance_ok(base));
        assert!(!provenance_ok(&format!("{base}+{}", &patch[1..])));
        assert!(!provenance_ok(&format!("{}+{patch}", base.to_uppercase())));
    }

    /// Every bar is listed by the sets it reads: a run of all six judges
    /// them all; a run without a set leaves its bars, and the posture seam
    /// that pools NA's and NB's sets, not judged, by name.
    #[test]
    fn a_bar_whose_sets_are_not_in_the_run_is_not_judged() {
        let name = |s: WSet| s.name();
        assert!(unjudged(&WSet::ALL, &name).is_empty());
        let without_nb: Vec<WSet> = WSet::ALL.into_iter().filter(|s| *s != WSet::NB).collect();
        assert_eq!(unjudged(&without_nb, &name), ["(a, b) the door leaf, Part B, on W-NB", "(f) the posture seam on W-NA and W-NB"]);
        assert_eq!(unjudged(&[WSet::NF], &name).len(), 7);
    }

    /// The scorer runs under `PerceptionConfig::default()` and names it (the
    /// registration's Amendment 7): the page's heading gives the default's
    /// name, and the JSON records the name and the Debug string.
    #[test]
    fn the_scorer_names_the_configuration_it_runs_under() {
        let name = configs::default_name().expect("the default has a name");
        let debug = format!("{:?}", PerceptionConfig::default());
        let (config, record) = scored_config();
        assert_eq!(config, PerceptionConfig::default());
        assert_eq!(record, (name.to_string(), debug.clone()));
        let (md, body) = page(&record, &["1".repeat(64), "2".repeat(64)], &[], &[], &[]);
        assert_eq!(md.lines().next(), Some(format!("# Part W, W.3.2: M2 against M1 under `{name}`, on fresh seeds").as_str()));
        assert_eq!(body["config"], serde_json::json!({ "name": name, "debug": debug }));
    }

    /// What the code before REALVIDEO's row R1 wrote on the fixture
    /// (part_w_fixture.rs): the lines `fixture::outputs` returned at
    /// 656cc724 (2026-12-02, a release build, CPU), the fixture file there
    /// byte for byte this one.
    const BEFORE_R1: &str = "
        MODEL M1 e8cda22388b7288ede382bae5f04183c5dd62d419ce51d35f354e8db8caee9fc
        MODEL M2 stand_in.onnx 1d6922566689495f378fb18ed038e45796c7f3c47243e3987621b2ef4132c978
        CACHE W-NA no leaf part_w_ea_no_leaf: 60 frames, frames.u8 4401bace50b2da4f7e265b2ebf27adabb20ba9ab2c47aa3926e15df738532e36, scripts.tsv 79d17dd0794d5bf5384ed7d516449f28f04670af04b3b61622a66e0c67d5ad1e, episodes.txt bc4975259aff51ae25771a9942ef24e90ac2bb890985bb20b0c3f55507e26ed1
        CACHE W-NA closed part_w_ea_closed: 60 frames, frames.u8 5a5f155a0d7f616e2589f0a397959b670526536cafd86170db1acc7ab887e06e, scripts.tsv ee6958bf201d72af539adc2a6dca93f30c0e48c3adbaaa85c21c6ad83e2bb92c, episodes.txt 517708809edd169f1533d9fb8d23a21742fdcc5e8f72116fb6cb5763f72a6bbc
        CACHE W-NA ajar part_w_ea_ajar: 60 frames, frames.u8 1c00d72846c4e914670a5533f0d4be7d24363145691f4442ca98889ff15a5210, scripts.tsv a8868765d1140900efde5fe4f7269ac94b676bd13d6a9346a09b6835a2ed2156, episodes.txt 84f5338e4d93bb826407c779adaba559c4f1907f65471dd350dfc0de55f59f69
        CACHE W-NA open part_w_ea_open: 60 frames, frames.u8 f85b5edd2498b7f73bdae1d8ae649f921f8ee4f58879d6807a05d7eb71ea1632, scripts.tsv 1251965c15d596be9f7d94a38b31e59faeae6332cdb09503daf062ade8cc2ef5, episodes.txt 74bbe81a49f521539ab3081993f69c9e15891c3270acecdf3f5f1e1d573e9de3
        CACHE W-NB no leaf part_w_eb_no_leaf: 60 frames, frames.u8 2ee42e52ed5c30c05a48948c706430184ee23581630b80726544997ac5e1d2f0, scripts.tsv 7999e9b17e51f90ba67fddc0338a8ec87c135d67fe4e4541538adab059d6dc04, episodes.txt cd211dce587271b2a42c7cf6d307d56c18a39d6af252728bcc58361797035993
        CACHE W-NB as scripted part_w_eb_as_scripted: 60 frames, frames.u8 1eca3d77a56e86ed70a722be4f760c739b60244444ec29e1e2204e260a911771, scripts.tsv 9dc1068da306eef205dc43c0f5256fe1cd729388ebc7f13651fa5146ceeb743d, episodes.txt 12f403724338fd91c03cb6804dd49577609c8a9e2dd0f52517d98d949d51ea82
        CACHE W-NC as scripted part_w_ec_as_scripted: 60 frames, frames.u8 7a1427d3ad4171115224aa689eafebb1ba60411786949dabcb40c2e76d22166d, scripts.tsv c248fe14cc28da06327c574a846e22d79bd67d6d81d84f04fe67595969c50405, episodes.txt 042733fee881b9929ee7a4a1c212faf2c62799363307e4686bfd6b6d27f9bee6
        CACHE W-ND as scripted part_w_ed_as_scripted: 60 frames, frames.u8 32db2e2a39423e469bd1f7c0bbeee0ea361472fd88ac88424cb44099b26a0b58, scripts.tsv 805d24d197a86467468485ae00d05c45f331beb10bfd972a93ce898bacb8cea2, episodes.txt b27d9994433bbd32632ceb31f2424bfc448b83e94fd761a3592e44d21a70251d
        CACHE W-NE as scripted part_w_ee_as_scripted: 60 frames, frames.u8 43f9c4dbb22e59cbbe2dd11e2ce69b9581e235667d47870638960cd63e5dc04e, scripts.tsv a7df4599f7c0b62ed0e8339fef6a2373187685895802485104cf3912ac200f99, episodes.txt 57561471e2e14e62f59b917067e8c41d53cb34945d87ae819cae6a553588e240
        CACHE W-NF as scripted part_w_nf: 60 frames, frames.u8 8e9b24c3181a0b3f28c77999949fca9c0d10793dd2819cc8cc8d51427cf18f7a, scripts.tsv cd341fd7bfd91aba5838ee1fcaaa637fc4767cc45069250a421f3a86f1f46020, episodes.txt c5fd4e47d289d06f0d240a68ebb21fbbceeb0c916f9c46aabf559b261fac5388
        STDOUT 4790 bytes, sha256 19575518f6be8045dc03a7451de573325c4fce05a1e695a6401eb98236f866a2
        FILE w32.md 19575518f6be8045dc03a7451de573325c4fce05a1e695a6401eb98236f866a2
        FILE w32.json 00f4118945ff2add2bdb0b87435a72976649983fc8c93c5842c13c67841c653f
        EXIT 0
        RENDER-STDERR Part W W-NA no leaf: rendering 2 episodes, 60 frames
        RENDER-STDERR Part W W-NA closed: rendering 2 episodes, 60 frames
        RENDER-STDERR Part W W-NA ajar: rendering 2 episodes, 60 frames
        RENDER-STDERR Part W W-NA open: rendering 2 episodes, 60 frames
        RENDER-STDERR Part W W-NB no leaf: rendering 1 episodes, 60 frames
        RENDER-STDERR Part W W-NB as scripted: rendering 1 episodes, 60 frames
        RENDER-STDERR Part W W-NC as scripted: rendering 1 episodes, 60 frames
        RENDER-STDERR Part W W-ND as scripted: rendering 1 episodes, 60 frames
        RENDER-STDERR Part W W-NE as scripted: rendering 1 episodes, 60 frames
        RENDER-STDERR Part W W-NF as scripted: rendering 1 episodes, 60 frames
        PROGRESS Part W W-NA no leaf: 2 episodes, 60 frames
        PROGRESS Part W W-NA closed: 2 episodes, 60 frames
        PROGRESS Part W W-NA ajar: 2 episodes, 60 frames
        PROGRESS Part W W-NA open: 2 episodes, 60 frames
        PROGRESS Part W W-NB no leaf: 1 episodes, 60 frames
        PROGRESS Part W W-NB as scripted: 1 episodes, 60 frames
        PROGRESS Part W W-NC as scripted: 1 episodes, 60 frames
        PROGRESS Part W W-ND as scripted: 1 episodes, 60 frames
        PROGRESS Part W W-NE as scripted: 1 episodes, 60 frames
        PROGRESS Part W W-NF as scripted: 1 episodes, 60 frames
    ";

    /// REALVIDEO's row R1 moved Part W's render, cache check, runs and bars
    /// onto shared functions (`render_caches`, `checked_cache`, `run_sets`,
    /// `bars`). Part W's scoring run on the fixture (part_w_fixture.rs: Part
    /// W's six sets on seeds of their own, cut small; M1 and, in M2's place,
    /// a stand-in made from M1 at fp32) writes what the code before the row
    /// wrote, byte for byte:
    /// each cache as rendered, the scorer's stdout, its --out-md and
    /// --out-json files, its exit status and every stderr line, the progress
    /// line without its model clause (the row's one change), and the page and
    /// JSON without the configuration's name and record (the registration's
    /// Amendment 7, `amendment_7`). `BEFORE_R1` was
    /// printed by this file's fixture at 656cc724, the code before the row,
    /// its glue there calling that code's `render` and `score`. It renders
    /// and runs two models on the CPU (a few minutes optimised, most of an
    /// hour unoptimised), so it runs when asked, as the command says; run it
    /// at any commit that touches Part W's scoring path, and at the scoring
    /// commit before Part W scores.
    #[test]
    #[ignore = "renders the fixture and runs M1 twice: cargo test --release -p vigil-perception-lab --bin vigil_perception_eval -- --ignored --exact part_w::tests::the_scorer_writes_what_it_wrote_before_r1"]
    fn the_scorer_writes_what_it_wrote_before_r1() {
        if let Some(dir) = std::env::var_os(fixture::CHILD) {
            let drawn = |s: WSet| Drawn { seed_base: vigil_perception_lab::wsets::score_fixture_base(s), ..s.drawn() };
            let render = |lab: &Lab, a: &Args, s: WSet| {
                let line = |r: &Rendered| format!("| {} | {} | {} | {} | {} |   rendered from {}", s.name(), r.cond, r.frames, r.frames_sha256, r.scripts_sha256, r.from);
                render_caches(lab, a, drawn(s), "--part-w-render", a.part_w_provenance.as_deref(), &line)
            };
            let score = |lab: &Lab, a: &Args, pins: &[leaf_retrain::Pin], m2: &str| score_on(lab, a, &WSet::ALL.map(drawn), pins, Some(m2));
            return fixture::child(Path::new(&dir), &render, &score);
        }
        let (got, dir) = fixture::outputs("part_w::tests::the_scorer_writes_what_it_wrote_before_r1");
        let got = amendment_7(got, &dir);
        let want: Vec<&str> = BEFORE_R1.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        assert!(got == want, "the fixture's outputs (in {}) differ from the code's before R1; this build's lines:\n{}", dir.display(), got.join("\n"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The lines Amendment 7 changed, admitted exactly and put back as they
    /// were before it: the scorer's stdout is its page (w32.md) byte for byte,
    /// and the page's first line is the heading naming the default, which goes
    /// back to "under the cell"; w32.json is what `write_files` writes
    /// (`to_string_pretty` of its own parse gives its bytes), its `config` is
    /// the default's name and Debug string, and without it, serialised the
    /// same way, it is the JSON as before. The STDOUT and FILE lines are then
    /// the old page's and JSON's; every other line stays as `outputs` gave it.
    fn amendment_7(mut got: Vec<String>, dir: &Path) -> Vec<String> {
        let name = configs::default_name().expect("the default has a name");
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap_or_else(|e| panic!("{f}: {e}; this build's lines:\n{}", got.join("\n")));
        let (page, json) = (read("w32.md"), read("w32.json"));
        let at = |prefix: &str| got.iter().position(|l| l.starts_with(prefix)).unwrap_or_else(|| panic!("no {prefix}line"));
        let (stdout, md, js) = (at("STDOUT "), at("FILE w32.md "), at("FILE w32.json "));
        let sha = |s: &str| sha256_hex(s.as_bytes());
        assert_eq!(got[stdout], format!("STDOUT {} bytes, sha256 {}", page.len(), sha(&page)), "the scorer's stdout is its page");
        assert_eq!(got[md], format!("FILE w32.md {}", sha(&page)));
        assert_eq!(got[js], format!("FILE w32.json {}", sha(&json)));
        let (heading, rest) = page.split_once('\n').expect("a page with a heading");
        assert_eq!(heading, format!("# Part W, W.3.2: M2 against M1 under `{name}`, on fresh seeds"));
        let old_page = format!("# Part W, W.3.2: M2 against M1 under the cell, on fresh seeds\n{rest}");
        let mut body: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(serde_json::to_string_pretty(&body).unwrap(), json, "w32.json is its own parse, serialised as the scorer serialises");
        let record = body.as_object_mut().expect("a JSON object").remove("config");
        assert_eq!(record, Some(serde_json::json!({ "name": name, "debug": format!("{:?}", PerceptionConfig::default()) })));
        let old_json = serde_json::to_string_pretty(&body).unwrap();
        got[stdout] = format!("STDOUT {} bytes, sha256 {}", old_page.len(), sha(&old_page));
        got[md] = format!("FILE w32.md {}", sha(&old_page));
        got[js] = format!("FILE w32.json {}", sha(&old_json));
        got
    }
}
