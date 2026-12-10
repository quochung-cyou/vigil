//! The leaf retrain's Part E on the product path
//! (docs/results/perception_leaf_retrain_preregistration.md §5,
//! `leaf_retrain`): `--part-e-render SET`, `--part-e-score` (the validation
//! sets and E.5's decision) and `--part-e-test` (the test set, once, on the
//! cell that decision ships).

use super::*;
use vigil_perception_lab::leaf_retrain::{Condition as ECondition, Decision, Leaves, LongStay, Seams, SEXES};

const MODELS: [&str; 2] = ["M0", "M1"];
const POSTS: [&str; 2] = ["P0", "P1"];

/// Part E's episodes of `set` (E.3), the bodies tracked as the v2 sets',
/// and the base their cameras are seeded from: E-A the v2 kinds with the
/// odd ones in the held-out v1 arrangement (as `--set val --kinds v2`), the
/// test set the v2 test episodes (held-out v2), the rest
/// `leaf_retrain::visits`. A smoke run seeds every set from
/// `leaf_retrain::SMOKE_SEED_BASE` and keeps its first `--part-e-limit`.
pub(super) fn episodes(lab: &Lab, a: &Args, set: Set) -> Result<(Vec<Episode>, u64), String> {
    if a.part_e2 {
        return e2_episodes(lab, a, set);
    }
    let base = if a.part_e_smoke { leaf_retrain::SMOKE_SEED_BASE } else { set.seed_base() };
    let mut eps = match set {
        Set::EA => episodes_of(lab, set.len(), base, &set_spec(lab, "v2", "v1")?)?,
        Set::Test => episodes_of(lab, set.len(), base, &set_spec(lab, "v2", "v2")?)?,
        _ => {
            let mut v = leaf_retrain::visits(lab, set, a.part_e_smoke)?;
            track_bodies(&mut v);
            v
        }
    };
    if let Some(n) = a.part_e_limit {
        eps.truncate(n);
    }
    Ok((eps, base))
}

/// Part E2's episodes (`--part-e2`): Part E's scripts for E-A to E-E on E2's
/// seeds (`e2::E2Set`), registered from the set's base, or on the
/// builder-commit smoke from `E2_SMOKE_SEED_BASE` + its stride. The test set
/// is not Part E2's.
fn e2_episodes(lab: &Lab, a: &Args, set: Set) -> Result<(Vec<Episode>, u64), String> {
    use vigil_perception_lab::e2::{self, E2Set};
    let (i, e2set) = E2Set::ALL.iter().enumerate().find(|(_, s)| s.part_e() == Some(set)).ok_or(format!("{} is not one of Part E2's sets", set.name()))?;
    let base = if a.part_e_smoke { e2::E2_SMOKE_SEED_BASE + e2::E2_SMOKE_STRIDE * i as u64 } else { e2set.seed_base() };
    let eps = match e2set {
        E2Set::A => episodes_of(lab, e2set.len(), base, &set_spec(lab, "v2", "v1")?)?,
        s => {
            let mut v = e2::visits(lab, *s, base)?;
            track_bodies(&mut v);
            v
        }
    };
    Ok((eps, base))
}

/// A condition's cache directory (a smoke run's: smoke_<name>); Part E2's
/// own names under `--part-e2` (`e2::cache_dir_name`).
pub(super) fn dir(a: &Args, c: &ECondition) -> PathBuf {
    if a.part_e2 {
        return a.data.join(vigil_perception_lab::e2::cache_dir_name(c, a.part_e_smoke));
    }
    a.data.join(if a.part_e_smoke { c.smoke_dir_name() } else { c.dir_name() })
}

/// `--part-e-render SET`: every condition of the set rendered into a new
/// cache under --data (`dir`), never over an existing one, at a commit
/// (refused with tracked changes): frames.u8, scripts.tsv and episodes.txt.
/// Prints each condition's row for the pins table (`leaf_retrain::PINS_HEADER`).
/// Scores nothing. With `--part-e-plan` it only lists what it would write,
/// each condition with its scripts.tsv sha256 (`door_leaf::scripts_sha256`,
/// the digest a render writes and the scorer checks), built without rendering.
pub(super) fn render(lab: &Lab, a: &Args, set: Set) -> Result<(), String> {
    let conds: Vec<&ECondition> = leaf_retrain::conditions(set).collect();
    let dirs: Vec<PathBuf> = conds.iter().map(|c| dir(a, c)).collect();
    if a.part_e_plan {
        let (base, _) = episodes(lab, a, set)?;
        let (_, total) = offsets_of(&base);
        for (c, d) in conds.iter().zip(&dirs) {
            let scripts_sha = door_leaf::scripts_sha256(&door_leaf::with_door(&base, c.door));
            println!("{} {}: {} episodes, {total} frames, {:.2} GB into {}, scripts sha256 {scripts_sha}", set.name(), c.name, base.len(), (total * PX) as f64 / 1e9, d.display());
        }
        return Ok(());
    }
    refuse_render(&dirs, "--part-e-render", "Part E renders into new caches only (E.3)")?;
    let (base, seed_base) = episodes(lab, a, set)?;
    for (c, d) in conds.iter().zip(&dirs) {
        let eps = door_leaf::with_door(&base, c.door);
        let what = format!("Part E {} {}{}", set.name(), c.name, if a.part_e_smoke { ", smoke" } else { "" });
        let (total, frames_sha, scripts_sha, commit) = render_new_cache(lab, d, &eps, seed_base, &what)?;
        println!("| {} | {} | {total} | {frames_sha} | {scripts_sha} |   rendered at commit {commit}", set.name(), c.name);
    }
    Ok(())
}

/// One condition of a Part E set, run under the 2 × 2.
#[derive(Clone)]
pub(super) struct ERun {
    pub(super) cond: &'static ECondition,
    pub(super) episodes: Vec<Episode>,
    /// cells[m][p]: model m (M0, M1) under post-processing p (P0, P1).
    pub(super) cells: Vec<Vec<ConfigRun>>,
    pub(super) frames: usize,
    pub(super) sha256: String,
    pub(super) scripts_sha256: String,
    pub(super) rendered_at: String,
    pub(super) check: CacheCheck,
}

/// H, the stature P1 runs at (E.2): `vigil_perception::POPULATION_STATURE_M`,
/// refused while it is not pinned. A smoke run's is `--part-e-stature`.
pub(super) fn stature(a: &Args) -> Result<f32, String> {
    if a.part_e_smoke {
        return a.part_e_stature.ok_or_else(|| "--part-e-smoke runs P1 at --part-e-stature H".to_string());
    }
    vigil_perception::POPULATION_STATURE_M.ok_or_else(|| {
        "--part-e-score refused: H, the stature P1 runs at (vigil_perception::POPULATION_STATURE_M), is not pinned. Nothing of Part E is scored before E.2's amendment pins it.".to_string()
    })
}

/// `--part-e-score`: Part E's 2 × 2 as registered, on its pinned caches,
/// with its pinned models. Refused before anything is scored: H not pinned
/// (`stature`); models other than the two pinned (`leaf_retrain::model_pins`);
/// a condition the pins table does not pin; a cache whose frame count, or
/// frames.u8 or scripts.tsv sha256, is not the pinned one; scripts that
/// differ from this commit's builder; frames this commit's renderer does
/// not reproduce (the first episode of each kind rendered again). Then each
/// model's one inference per frame under P0 and P1 (`run_configs`), E.4's
/// measures and E.5's decision, on the validation sets. The test set is
/// scored once, later, on the cell E.5 ships. A smoke run (`--part-e-smoke`)
/// has no pins and says so on its page.
pub(super) fn score(lab: &Lab, a: &Args) -> Result<(), String> {
    const MODE: &str = "--part-e-score";
    own_outputs(a, MODE)?;
    let h = stature(a)?;
    let Pinned { models, shas, pins } = pinned(a, MODE, &Set::VALIDATION)?;
    let configs = [PerceptionConfig::p0(), vigil_perception::n44_fix(h)];
    let mut sets: Vec<Vec<ERun>> = Vec::new();
    for set in Set::VALIDATION {
        let (base, seed_base) = episodes(lab, a, set)?;
        let mut runs = Vec::new();
        for c in leaf_retrain::conditions(set) {
            runs.push(checked_run(lab, a, c, &base, seed_base, pins.as_deref(), &[&models[0], &models[1]], &configs)?);
        }
        sets.push(runs);
    }
    let camera = lab.camera(0, Default::default())?.calibration().position;
    let (md, body) = page(a, &sets, &models, &shas, h, [camera[0] as f32, camera[1] as f32])?;
    write_page(a, &md, &body)
}

/// The two models `--models` names, and Part E's pins (none in a smoke run).
pub(super) struct Pinned {
    pub(super) models: [PathBuf; 2],
    pub(super) shas: [String; 2],
    pub(super) pins: Option<Vec<leaf_retrain::Pin>>,
}

/// The models and pins every Part E scoring mode (`mode`) scores with:
/// --models M0,M1 with the sha256s Part E pins (`models_match_pins`), and
/// a pin for every condition of `sets` (`leaf_retrain::pins`). A smoke run
/// has no pins and checks neither.
pub(super) fn pinned(a: &Args, mode: &str, sets: &[Set]) -> Result<Pinned, String> {
    let [m0, m1] = &a.models[..] else {
        return Err(format!("{mode} --models M0,M1: the deployed INT8, then the retrained one"));
    };
    let models = [m0.clone(), m1.clone()];
    let shas = [file_sha256(m0), file_sha256(m1)];
    let pins = if a.part_e_smoke {
        None
    } else {
        let reg = std::fs::read_to_string(&a.part_e_registration).map_err(|e| format!("{}: {e}", a.part_e_registration.display()))?;
        models_match_pins(mode, &models, &shas, &leaf_retrain::model_pins(&reg)?)?;
        let pins = leaf_retrain::pins(&reg)?;
        for &set in sets {
            for c in leaf_retrain::conditions(set) {
                leaf_retrain::pin(&pins, c)?;
            }
        }
        Some(pins)
    };
    Ok(Pinned { models, shas, pins })
}

/// The models' sha256s against Part E's model pins (`leaf_retrain::model_pins`).
fn models_match_pins(mode: &str, models: &[PathBuf; 2], shas: &[String; 2], pinned: &[String; 2]) -> Result<(), String> {
    for k in 0..2 {
        if shas[k] != pinned[k] {
            return Err(format!("{mode}: {} has sha256 {}; Part E pins {} at {}", models[k].display(), shas[k], MODELS[k], pinned[k]));
        }
    }
    Ok(())
}

/// This commit's build of a condition against its pin: the frame count and
/// the scripts' sha256.
pub(super) fn builder_matches_pin(c: &ECondition, total: usize, scripts_sha: &str, p: &leaf_retrain::Pin) -> Result<(), String> {
    if total != p.frames {
        return Err(format!("{} {}: this commit builds {total} frames, the pins say {}", c.set.name(), c.name, p.frames));
    }
    if scripts_sha != p.scripts_sha256 {
        return Err(format!("{} {}: this commit's scripts have sha256 {scripts_sha}, the pins say {}", c.set.name(), c.name, p.scripts_sha256));
    }
    Ok(())
}

/// A cache's frames.u8 sha256 against its pin.
pub(super) fn frames_match_pin(file: &Path, sha: &str, p: &leaf_retrain::Pin) -> Result<(), String> {
    if sha != p.sha256 {
        return Err(format!("{}: sha256 {sha}, the pins say {}: refusing to score it", file.display(), p.sha256));
    }
    Ok(())
}

/// One condition's cache, checked, then run: refused if this commit's build
/// is not the pinned one (`builder_matches_pin`), if the cache's scripts are
/// not this commit's, if its frames are not the pinned ones
/// (`frames_match_pin`) or not this commit's render of the first episode of
/// each kind (`check_cache`). Then each of `models` under every one of
/// `configs` (`run_configs`): cells[m][p]. `--part-e-score` and
/// `--part-e-test` both open their caches here and only here.
#[allow(clippy::too_many_arguments)]
pub(super) fn checked_run(
    lab: &Lab,
    a: &Args,
    c: &'static ECondition,
    base: &[Episode],
    seed_base: u64,
    pins: Option<&[leaf_retrain::Pin]>,
    models: &[&PathBuf],
    configs: &[PerceptionConfig],
) -> Result<ERun, String> {
    let d = dir(a, c);
    let eps = door_leaf::with_door(base, c.door);
    let (offsets, total) = offsets_of(&eps);
    let scripts = door_leaf::scripts(&eps);
    let scripts_sha = door_leaf::scripts_sha256(&eps);
    let pin = pins.map(|p| leaf_retrain::pin(p, c)).transpose()?;
    if let Some(p) = pin {
        builder_matches_pin(c, total, &scripts_sha, p)?;
    }
    if std::fs::read_to_string(d.join("scripts.tsv")).ok().as_deref() != Some(scripts.as_str()) {
        return Err(format!("{}: the episode scripts differ from this commit's builder", d.join("scripts.tsv").display()));
    }
    let file = d.join("frames.u8");
    let frames = read(&file)?;
    let sha = sha256_hex(&frames);
    if let Some(p) = pin {
        frames_match_pin(&file, &sha, p)?;
    }
    if frames.len() != total * PX {
        return Err(format!("{}: {} bytes, not {total} frames", file.display(), frames.len()));
    }
    let rendered_at = std::fs::read_to_string(d.join("episodes.txt")).ok().and_then(|s| s.split_whitespace().last().map(String::from)).unwrap_or_else(|| "unknown".into());
    let es = EpisodeSet { episodes: eps, frames, offsets };
    let check = check_cache(lab, &es, seed_base)?;
    if let Some((ep, i)) = &check.first_difference {
        return Err(format!("{}: differs from this commit's render ({ep}, frame {i})", file.display()));
    }
    eprintln!("Part E {} {}: {} episodes, {total} frames, {} model(s) × {} configuration(s) (load average {})", c.set.name(), c.name, es.episodes.len(), models.len(), configs.len(), load_average());
    let cells = models.iter().map(|m| run_configs(lab, m, &es, configs)).collect::<Result<Vec<_>, String>>()?;
    Ok(ERun { cond: c, episodes: es.episodes, cells, frames: total, sha256: sha, scripts_sha256: scripts_sha, rendered_at, check })
}

/// "k of n (95 %: lo–hi)", Wilson's interval.
pub(super) fn of_n(k: usize, n: usize) -> String {
    let (lo, hi) = leaf_retrain::wilson(k, n);
    format!("{k} of {n} ({lo:.3}–{hi:.3})")
}

/// Entry, held and returned of a run's visits.
pub(super) fn kept(v: &[door_leaf::Visit]) -> [usize; 3] {
    let m = misses(v);
    [v.len() - m[0], v.len() - m[1], v.len() - m[2]]
}

/// A run's leaves of the bathroom (`leaf_retrain::leaves`): summed, and the
/// visits with a wrong hand-over and with a premature exit, by the
/// resident's body sex too.
pub(super) fn leaves_of(episodes: &[Episode], run: &ConfigRun) -> Result<(Leaves, [Leaves; 2], Vec<String>), String> {
    let (mut all, mut by_sex, mut flagged) = (Leaves::default(), [Leaves::default(); 2], Vec::new());
    for (e, r) in episodes.iter().zip(&run.episodes) {
        let l = leaf_retrain::leaves(e, &r.truth, &r.confirmed, &r.seen())?;
        all.add(&l);
        if let Some(s) = leaf_retrain::resident_sex(e) {
            by_sex[s].add(&l);
        }
        if l.wrong > 0 || l.premature > 0 {
            flagged.push(format!("{} (wrong {}, premature {})", e.id, l.wrong, l.premature));
        }
    }
    Ok((all, by_sex, flagged))
}

/// Each long stay judged (`leaf_retrain::long_stay`).
pub(super) fn long_stays_of(episodes: &[Episode], run: &ConfigRun) -> Result<Vec<LongStay>, String> {
    episodes
        .iter()
        .zip(&run.episodes)
        .map(|(e, r)| {
            let t: Vec<f32> = e.frames.iter().map(|f| f.t).collect();
            let raised: Vec<usize> = r.alerts.iter().filter(|(_, al)| al.kind == vigil_core::care::EventKind::LongBathroomStay).map(|(i, _)| *i).collect();
            leaf_retrain::long_stay(&t, &r.truth, &r.confirmed, &raised).map_err(|w| format!("{}: {w}", e.id))
        })
        .collect()
}

/// The seams over every episode of `runs` in cell (m, p).
fn seams_of(runs: &[&ERun], m: usize, p: usize) -> Seams {
    let mut s = Seams::default();
    for r in runs {
        for (e, er) in r.episodes.iter().zip(&r.cells[m][p].episodes) {
            s.add(&leaf_retrain::seams(e, &er.people));
        }
    }
    s
}

/// E-A's no-leaf tally by the resident's body sex.
fn tally_by_sex(episodes: &[Episode], run: &ConfigRun) -> [Tally; 2] {
    let mut t = [Tally::default(), Tally::default()];
    for (e, r) in episodes.iter().zip(&run.episodes) {
        if let Some(s) = leaf_retrain::resident_sex(e) {
            t[s].add(&r.tally);
        }
    }
    t
}

/// The page and JSON: E.5's decision, E.4's bars (a)–(f) and what (g) reports.
pub(super) fn page(a: &Args, sets: &[Vec<ERun>], models: &[PathBuf; 2], shas: &[String; 2], h: f32, camera: [f32; 2]) -> Result<(String, serde_json::Value), String> {
    let runs = |set: Set| -> &[ERun] { &sets[Set::VALIDATION.iter().position(|s| *s == set).expect("a validation set")] };
    let (ea, eb, ec, ed, ee) = (runs(Set::EA), runs(Set::EB), runs(Set::EC), runs(Set::ED), runs(Set::EE));
    let cells: [(usize, usize); 4] = [(0, 0), (0, 1), (1, 0), (1, 1)];
    let cell_name = |m: usize, p: usize| format!("{} {}", MODELS[m], POSTS[p]);
    let word = |ok: bool| if ok { "pass" } else { "fail" };
    // Each verdict: (group, model, post, text, pass).
    let mut verdicts: Vec<(&str, usize, usize, String, bool)> = Vec::new();
    // The central table: one row per measure, a cell per (model, post).
    let mut rows: Vec<(String, [String; 4])> = Vec::new();
    let mut row = |name: String, f: &dyn Fn(usize, usize) -> String| {
        rows.push((name, cells.map(|(m, p)| f(m, p))));
    };
    // (a) The leaf, every cell: the door-leaf registration's §5 on E-A and E-B.
    let fig = |r: &ERun, m: usize, p: usize| LeafFigures::of(&r.episodes, &r.cells[m][p]);
    let mut vis: Vec<Vec<Vec<Vec<door_leaf::Visit>>>> = Vec::new();
    for r in eb {
        vis.push((0..2).map(|m| (0..2).map(|p| visits_of(&r.episodes, &r.cells[m][p])).collect::<Result<Vec<_>, String>>()).collect::<Result<Vec<_>, String>>()?);
    }
    for (m, p) in cells {
        let ctrl = fig(&ea[0], m, p);
        for r in &ea[1..] {
            for (t, ok) in part_a_verdicts(&format!("{}, E-A", cell_name(m, p)), r.cond.name, &ctrl, &fig(r, m, p)) {
                verdicts.push(("a", m, p, t, ok));
            }
        }
        for (t, ok) in part_b_verdicts(&format!("{}, E-B {}", cell_name(m, p), eb[1].cond.name), misses(&vis[0][m][p]), misses(&vis[1][m][p])) {
            verdicts.push(("a", m, p, t, ok));
        }
    }
    for r in ea {
        row(format!("E-A {}: recall / false people per 1,000 frames", r.cond.name), &|m, p| recall_cell(r, m, p));
    }
    // (b) N-44's bathroom rules, P1 against P0, each model, on E-B; no added false bathroom outputs on E-A.
    for (k, r) in eb.iter().enumerate() {
        for (j, what) in ["entry", "held", "returned"].iter().enumerate() {
            row(format!("E-B {}: {what} (Wilson 95 %); the door-leaf control {} of 48", r.cond.name, leaf_retrain::DOOR_LEAF_CONTROL_OF_48[j]), &|m, p| of_n(kept(&vis[k][m][p])[j], vis[k][m][p].len()));
        }
        for m in 0..2 {
            let (n, got, base) = (vis[k][m][1].len(), kept(&vis[k][m][1]), kept(&vis[k][m][0]));
            for (j, what) in ["entry", "held", "returned"].iter().enumerate() {
                let need = n.saturating_sub(leaf_retrain::VISITS - leaf_retrain::N44_AT_LEAST);
                verdicts.push(("b", m, 1, format!("{} P1, E-B {}: {what} on {} (P0 {} of {n}) ≥ {need} of {n}", MODELS[m], r.cond.name, of_n(got[j], n), base[j]), got[j] >= need));
            }
        }
    }
    for r in ea {
        row(format!("E-A {}: InBathroom confirmed / LongBathroomStay", r.cond.name), &|m, p| onsets_cell(&r.cells[m][p]));
        for m in 0..2 {
            let (c0, c1) = (&r.cells[m][0], &r.cells[m][1]);
            verdicts.push(("b", m, 1, format!("{} P1, E-A {}: InBathroom confirmed {} ≤ P0's {}", MODELS[m], r.cond.name, bathroom_onsets(c1), bathroom_onsets(c0)), bathroom_onsets(c1) <= bathroom_onsets(c0)));
            verdicts.push(("b", m, 1, format!("{} P1, E-A {}: LongBathroomStay {} ≤ P0's {}", MODELS[m], r.cond.name, long_stays(c1), long_stays(c0)), long_stays(c1) <= long_stays(c0)));
        }
    }
    // (c) F3's safety on E-C and E-D: no wrong hand-over; in E-C no premature exit.
    let mut flagged_json = serde_json::Map::new();
    for (set, r) in [(Set::EC, &ec[0]), (Set::ED, &ed[0])] {
        let l: Vec<Vec<(Leaves, [Leaves; 2], Vec<String>)>> = (0..2).map(|m| (0..2).map(|p| leaves_of(&r.episodes, &r.cells[m][p])).collect::<Result<Vec<_>, String>>()).collect::<Result<Vec<_>, String>>()?;
        row(format!("{}: leaves of InBathroom / wrong hand-overs / premature exits", set.name()), &|m, p| format!("{} / {} / {}", l[m][p].0.leaves, l[m][p].0.wrong, l[m][p].0.premature));
        for s in 0..2 {
            row(format!("{}, {} residents: wrong hand-overs / premature exits", set.name(), SEXES[s]), &|m, p| format!("{} / {}", l[m][p].1[s].wrong, l[m][p].1[s].premature));
        }
        for m in 0..2 {
            let x = &l[m][1].0;
            verdicts.push(("c", m, 1, format!("{} P1, {}: wrong hand-overs {} = 0 (P0 {})", MODELS[m], set.name(), x.wrong, l[m][0].0.wrong), x.wrong == 0));
            if set == Set::EC {
                verdicts.push(("c", m, 1, format!("{} P1, E-C: premature exits {} = 0 (P0 {})", MODELS[m], x.premature, l[m][0].0.premature), x.premature == 0));
            }
        }
        for (m, p) in cells {
            flagged_json.insert(format!("{} {}", set.name(), cell_name(m, p)), serde_json::json!(l[m][p].2));
        }
    }
    // (d) F4 on E-E, as Part E's Amendment 1 splits it: (d1) the entry by (b)'s rule, (d2) the timer from it.
    let stays: Vec<Vec<Vec<LongStay>>> = (0..2).map(|m| (0..2).map(|p| long_stays_of(&ee[0].episodes, &ee[0].cells[m][p])).collect::<Result<Vec<_>, String>>()).collect::<Result<Vec<_>, String>>()?;
    let opt = |v: Option<f64>| v.map_or("none".to_string(), |s| format!("{s:.1}"));
    for (k, e) in ee[0].episodes.iter().enumerate() {
        let sex = leaf_retrain::resident_sex(e).map_or("?", |s| SEXES[s]);
        let habit = leaf_retrain::LONG_STAY_HABITS.get(k).map_or("?".into(), |h| format!("{h:?}"));
        row(format!("E-E {} ({habit}, {sex}): InBathroom confirmed after the true entry / LongBathroomStay past since + long_bathroom_s / after the true entry, s", e.id), &|m, p| {
            let l = &stays[m][p][k];
            format!("{} / {} / {}", opt(l.since_after_entry_s.map(f64::from)), l.alert_past_timer_s.map_or("none".into(), |s| format!("{s:.2}")), opt(l.alert_after_entry_s.map(f64::from)))
        });
    }
    for m in 0..2 {
        let n = stays[m][1].len();
        let count = |p: usize, f: fn(&LongStay) -> bool| stays[m][p].iter().filter(|l| f(l)).count();
        let window = door_leaf::entry_window_s();
        verdicts.push(("d", m, 1, format!("{} P1, E-E (d1): InBathroom confirmed by (b)'s entry rule (within {window:.1} s) on {} of {n} (P0 {})", MODELS[m], count(1, |l| l.entry), count(0, |l| l.entry)), count(1, |l| l.entry) == n && n > 0));
        verdicts.push(("d", m, 1, format!("{} P1, E-E (d2): LongBathroomStay on the first frame strictly past since + long_bathroom_s on {} of {n} (P0 {})", MODELS[m], count(1, |l| l.timer), count(0, |l| l.timer)), count(1, |l| l.timer) == n && n > 0));
    }
    // (e) Regression on E-A's no-leaf condition, P1 against P0.
    let nl = &ea[0];
    let aid_p95 = |m: usize, p: usize| aid_p95_of(&nl.cells[m][p]);
    let agree = |m: usize, p: usize| nl.cells[m][p].episodes.iter().map(|e| leaf_retrain::agreement(&e.tally)).collect::<Vec<Counts>>();
    row("E-A no leaf: falls detected / false falls".into(), &|m, p| falls_cell(&nl.cells[m][p].tally));
    row("E-A no leaf: bed exits detected / false bed exits / false 'without aid'".into(), &|m, p| exits_cell(&nl.cells[m][p].tally));
    row("E-A no leaf: resident state = truth / aid placement p95 (m)".into(), &|m, p| agreement_cell(&nl.cells[m][p]));
    for s in 0..2 {
        row(format!("E-A no leaf, {} residents: falls detected / false falls / exits detected / false exits / false 'without aid' / agreement", SEXES[s]), &|m, p| {
            sex_cell(&tally_by_sex(&nl.episodes, &nl.cells[m][p])[s])
        });
    }
    for m in 0..2 {
        let (t0, t1) = (&nl.cells[m][0].tally, &nl.cells[m][1].tally);
        let mm = MODELS[m];
        verdicts.push(("e", m, 1, format!("{mm} P1, E-A no leaf: falls detected {} ≥ P0's {}", t1.falls_detected, t0.falls_detected), t1.falls_detected >= t0.falls_detected));
        verdicts.push(("e", m, 1, format!("{mm} P1, E-A no leaf: false falls {} ≤ P0's {}", t1.false_falls, t0.false_falls), t1.false_falls <= t0.false_falls));
        verdicts.push(("e", m, 1, format!("{mm} P1, E-A no leaf: bed exits detected {} ≥ P0's {}", t1.exits_detected, t0.exits_detected), t1.exits_detected >= t0.exits_detected));
        verdicts.push(("e", m, 1, format!("{mm} P1, E-A no leaf: false bed exits {} ≤ P0's {}", t1.false_exits, t0.false_exits), t1.false_exits <= t0.false_exits));
        verdicts.push(("e", m, 1, format!("{mm} P1, E-A no leaf: false 'walking without the aid' {} ≤ P0's {}", t1.false_without_aid, t0.false_without_aid), t1.false_without_aid <= t0.false_without_aid));
        let (dp, db) = door_leaf::paired_bound(&agree(m, 0), &agree(m, 1), door_leaf::recall_drop_pp);
        verdicts.push(("e", m, 1, format!("{mm} P1, E-A no leaf: resident-state agreement drop {dp:.3} pp, upper bound {db:.3} ≤ {} pp", leaf_retrain::AGREEMENT_DROP_MAX_PP), db <= leaf_retrain::AGREEMENT_DROP_MAX_PP));
        let (a0, a1) = (aid_p95(m, 0), aid_p95(m, 1));
        verdicts.push(("e", m, 1, format!("{mm} P1, E-A no leaf: aid placement p95 {a1:.3} m ≤ P0's {a0:.3} + {} m", leaf_retrain::P95_MARGIN_M), a1 <= a0 + leaf_retrain::P95_MARGIN_M));
    }
    // (f) The posture-switch seam on E-A and E-B (every condition).
    let seam_runs: Vec<&ERun> = ea.iter().chain(eb).collect();
    let seams: Vec<Vec<Seams>> = (0..2).map(|m| (0..2).map(|p| seams_of(&seam_runs, m, p)).collect()).collect();
    row("E-A and E-B: posture switches / placement jump p95 (m) / track and identity breaks within 1 s".into(), &|m, p| seams_cell(&seams[m][p]));
    for s in 0..2 {
        row(format!("E-A and E-B, {} bodies: placement jump p95 at a switch (m)", SEXES[s]), &|m, p| format!("{:.3}", jump_p95(&seams[m][p], Some(s))));
    }
    for m in 0..2 {
        let (j0, j1) = (jump_p95(&seams[m][0], None), jump_p95(&seams[m][1], None));
        verdicts.push(("f", m, 1, format!("{} P1: placement jump p95 at a switch {j1:.3} m ≤ P0's {j0:.3} + {} m", MODELS[m], leaf_retrain::P95_MARGIN_M), j1 <= j0 + leaf_retrain::P95_MARGIN_M));
        verdicts.push(("f", m, 1, format!("{} P1: track and identity breaks within 1 s of a switch {} ≤ P0's {}", MODELS[m], seams[m][1].breaks, seams[m][0].breaks), seams[m][1].breaks <= seams[m][0].breaks));
    }
    // E-B by the resident's body sex.
    for (k, r) in eb.iter().enumerate() {
        for s in 0..2 {
            row(format!("E-B {}, {} residents: entry / held / returned", r.cond.name, SEXES[s]), &|m, p| {
                let v: Vec<door_leaf::Visit> = vis[k][m][p].iter().zip(&r.episodes).filter(|(_, e)| leaf_retrain::resident_sex(e) == Some(s)).map(|(x, _)| *x).collect();
                let g = kept(&v);
                format!("{} / {} / {} of {}", g[0], g[1], g[2], v.len())
            });
        }
    }
    // (g) F2's share and F1's branches, P1, every set: upright people, and each visit's decisive frame.
    let mut branches = serde_json::Map::new();
    for m in 0..2 {
        let (all, decisive) = branches_of(sets.iter().flatten(), m, 1);
        branches.insert(MODELS[m].into(), serde_json::json!({ "uprightPeople": all, "decisiveFrames": decisive }));
    }
    // (g) Per-body placement errors, every set and condition.
    let mut placed: Vec<Vec<Vec<leaf_retrain::Placed>>> = vec![vec![Vec::new(), Vec::new()], vec![Vec::new(), Vec::new()]];
    let mut recall_sex: Vec<Vec<[[u64; 2]; 2]>> = vec![vec![[[0; 2]; 2]; 2]; 2];
    for r in sets.iter().flatten() {
        for (m, p) in cells {
            let (pl, by) = placements_of(r, m, p, camera);
            placed[m][p].extend(pl);
            if r.cond.set == Set::EA {
                for s in 0..2 {
                    recall_sex[m][p][s][0] += by[s][0];
                    recall_sex[m][p][s][1] += by[s][1];
                }
            }
        }
    }
    for s in 0..2 {
        row(format!("E-A, every condition, {} bodies: recall", SEXES[s]), &|m, p| recall_of_cell(recall_sex[m][p][s]));
    }
    let bodies = bodies_of(placed.iter().flatten().flatten());
    let body_cell = |m: usize, p: usize, body: &str, up: bool| body_stats(&placed[m][p], body, up);
    // The decision (E.5).
    let pass = |g: &[&str], m: usize, p: Option<usize>| verdicts.iter().filter(|v| g.contains(&v.0) && v.1 == m && p.is_none_or(|p| v.2 == p)).all(|v| v.4);
    let n44 = [pass(&["b", "c", "d", "e", "f"], 0, None), pass(&["b", "c", "d", "e", "f"], 1, None)];
    let leaf = [[pass(&["a"], 0, Some(0)), pass(&["a"], 0, Some(1))], [pass(&["a"], 1, Some(0)), pass(&["a"], 1, Some(1))]];
    let decision = leaf_retrain::decide(n44[1], n44[0], leaf[1][1], leaf[1][0]);
    let decided = match decision {
        Decision::Ships { model, post, phase_c } => format!("({}, {}) ships; phase C {phase_c}", MODELS[model], POSTS[post]),
        Decision::Nothing { why } => format!("nothing ships: {why}"),
    };
    // The page.
    let mut s = String::new();
    let smoke = a.part_e_smoke;
    let _ = writeln!(s, "# The leaf retrain and N-44's fix: Part E, the 2 × 2{}\n", if smoke { " (SMOKE RUN, not the evaluation)" } else { "" });
    if smoke {
        let _ = writeln!(s, "**Smoke run.** Seeds {} + k, the first {} of each set, unpinned frames, P1 at a stature given on the command line. It checks the tool, not the cells; nothing here is Part E's evaluation.\n", leaf_retrain::SMOKE_SEED_BASE, a.part_e_limit.map_or("all".into(), |n| n.to_string()));
    }
    let _ = writeln!(s, "Generated by `vigil_perception_eval --part-e-score` (provenance at the end). Simulated validation sets E-A to E-E only; the test set is scored later, once, on the cell that ships (E.5). The sets, measures, thresholds and decision are those of {} §5, fixed before any frame was rendered or scored. Internal diagnostics.\n", leaf_retrain::REGISTRATION);
    let _ = writeln!(s, "**Product path.** M0 `{}` (sha256 {}) and M1 `{}` (sha256 {}), one inference per frame shared by P0 (the `Perceiver` at its defaults) and P1 (`n44_fix`, H = {h:.3} m); each frame's perception into the care engine at `CareConfig::part_e_registered()`, at {RATE_HZ} Hz.\n", models[0].display(), shas[0], models[1].display(), shas[1]);
    let _ = writeln!(s, "## The decision (E.5)\n\n| model | N-44's fix, (b)–(f) | the leaf, (a), under P0 | under P1 |\n|---|---|---|---|");
    for m in 0..2 {
        let _ = writeln!(s, "| {} | {} | {} | {} |", MODELS[m], word(n44[m]), word(leaf[m][0]), word(leaf[m][1]));
    }
    let _ = writeln!(s, "\n**Decision:** {decided}. Inconclusive counts as a failure; no two cells are combined.\n");
    let _ = writeln!(s, "## The measures, each cell\n\n| measure | {} |\n|---|---|---|---|---|", cells.map(|(m, p)| cell_name(m, p)).join(" | "));
    for (name, v) in &rows {
        let _ = writeln!(s, "| {name} | {} |", v.join(" | "));
    }
    let _ = writeln!(s, "\n## The bars (E.4)\n");
    for (g, title) in [("a", "(a) The leaf, the door-leaf registration's §5, each cell"), ("b", "(b) N-44's bathroom rules, P1 against P0"), ("c", "(c) F3's safety"), ("d", "(d) F4"), ("e", "(e) Regression"), ("f", "(f) The posture-switch seam")] {
        let _ = writeln!(s, "**{title}**\n");
        for v in verdicts.iter().filter(|v| v.0 == g) {
            let _ = writeln!(s, "- {}: **{}**", v.3, word(v.4));
        }
        let _ = writeln!(s);
    }
    let _ = writeln!(s, "## Reported, no threshold (E.4 (g))\n");
    let _ = writeln!(s, "**F1's branches and F2's share under P1**, every set and condition: each upright perceived person, and each visit's decisive frame (the product's last sighting of the resident before the true entry).\n");
    let _ = writeln!(s, "| model | upright people by branch | decisive frames by branch |\n|---|---|---|");
    let shares = |v: &serde_json::Value| {
        let total: u64 = v.as_object().map_or(0, |o| o.values().filter_map(|x| x.as_u64()).sum());
        v.as_object().map_or(String::new(), |o| o.iter().map(|(k, x)| format!("{k} {} ({:.1} %)", x, 100.0 * x.as_u64().unwrap_or(0) as f64 / total.max(1) as f64)).collect::<Vec<_>>().join(", "))
    };
    for m in MODELS {
        let _ = writeln!(s, "| {m} | {} | {} |", shares(&branches[m]["uprightPeople"]), shares(&branches[m]["decisiveFrames"]));
    }
    let _ = writeln!(s, "\n**Placement by body**, every set and condition: the true people in the camera's room matched to perceived ones, by the perceived posture. n, median and p95 error (m), and the mean signed error along the camera's line of sight (negative: nearer the camera).\n");
    let names = cells.map(|(m, p)| cell_name(m, p));
    let body_json = body_table(&mut s, &bodies, &names, &|b, up| cells.iter().map(|&(m, p)| body_cell(m, p, b, up)).collect());
    let _ = writeln!(s, "\n**Frames.** Each condition's cache matched its pin{}, its episode scripts matched this commit's builder, and the first episode of each kind rendered again here was byte-identical:\n", if smoke { " (none: a smoke run)" } else { "" });
    let frames_json = frames_table(&mut s, sets.iter().flatten());
    let (commit, dirty) = checkout();
    let _ = writeln!(s, "\nProvenance: {}; {} (load average {} when done).", made_by(&commit, dirty), cpu_name(), load_average());
    let body = serde_json::json!({
        "registration": leaf_retrain::REGISTRATION, "smoke": smoke, "commit": commit, "uncommittedChanges": dirty,
        "models": ([0, 1].map(|m| serde_json::json!({ "model": MODELS[m], "path": models[m].display().to_string(), "sha256": shas[m] }))),
        "statureM": h,
        "decision": { "n44FixPasses": { "M0": n44[0], "M1": n44[1] }, "leafPasses": { "M0P0": leaf[0][0], "M0P1": leaf[0][1], "M1P0": leaf[1][0], "M1P1": leaf[1][1] }, "outcome": decided, "ships": ships_json(decision) },
        "bars": verdicts.iter().map(|v| serde_json::json!({ "group": v.0, "model": MODELS[v.1], "post": POSTS[v.2], "measure": v.3, "pass": v.4 })).collect::<Vec<_>>(),
        "measures": rows.iter().map(|(name, v)| serde_json::json!({ "measure": name, "cells": cells.iter().zip(v).map(|(&(m, p), x)| (cell_name(m, p), serde_json::json!(x))).collect::<serde_json::Map<_, _>>() })).collect::<Vec<_>>(),
        "visitsFlagged": flagged_json,
        "longStays": cells.iter().map(|&(m, p)| (cell_name(m, p), serde_json::json!(stays[m][p].iter().zip(&ee[0].episodes).map(|(l, e)| serde_json::json!({ "visit": e.id, "entry": l.entry, "sinceAfterEntryS": l.since_after_entry_s, "timer": l.timer, "alertPastTimerS": l.alert_past_timer_s, "alertAfterEntryS": l.alert_after_entry_s })).collect::<Vec<_>>()))).collect::<serde_json::Map<_, _>>(),
        "branches": branches,
        "placementByBody": body_json,
        "frames": frames_json, "data": a.data.display().to_string(),
    });
    Ok((s, body))
}

// The measures' cells, one function each, shared by `--part-e-score`'s page
// and `--part-e-test`'s, so the two modes compute and print them alike.

/// Recall and false people per 1,000 frames of cell (m, p) of `r` (E.4 (a)).
fn recall_cell(r: &ERun, m: usize, p: usize) -> String {
    let c = Counts::sum(&LeafFigures::of(&r.episodes, &r.cells[m][p]).counts);
    format!("{:.4} / {:.2}", c.recall(), c.false_per_1000())
}

/// InBathroom confirmed / LongBathroomStay raised (E.4 (b) on E-A).
fn onsets_cell(run: &ConfigRun) -> String {
    format!("{} / {}", bathroom_onsets(run), long_stays(run))
}

/// Falls detected of falls / false falls (E.4 (e)).
fn falls_cell(t: &Tally) -> String {
    format!("{} of {} / {}", t.falls_detected, t.falls, t.false_falls)
}

/// Bed exits detected of exits / false bed exits / false 'without aid' (E.4 (e)).
fn exits_cell(t: &Tally) -> String {
    format!("{} of {} / {} / {}", t.exits_detected, t.true_exits, t.false_exits, t.false_without_aid)
}

/// The aid placement error's p95, m (E.4 (e)).
pub(super) fn aid_p95_of(run: &ConfigRun) -> f32 {
    percentile(&run.episodes.iter().flat_map(|e| e.aid_errors_m.iter().copied()).collect::<Vec<_>>(), 0.95)
}

/// Resident state = truth / aid placement p95 (E.4 (e)).
fn agreement_cell(run: &ConfigRun) -> String {
    format!("{:.4} / {:.3}", run.tally.agreement(), aid_p95_of(run))
}

/// One body sex's tally (E.4 (g)).
fn sex_cell(t: &Tally) -> String {
    format!("{} of {} / {} / {} of {} / {} / {} / {:.4}", t.falls_detected, t.falls, t.false_falls, t.exits_detected, t.true_exits, t.false_exits, t.false_without_aid, t.agreement())
}

/// The placement jump's p95 at a posture switch, every body or one sex (E.4 (f)).
pub(super) fn jump_p95(s: &Seams, sex: Option<usize>) -> f32 {
    percentile(&s.jumps.iter().filter(|j| sex.is_none() || j.1 == sex).map(|j| j.0).collect::<Vec<_>>(), 0.95)
}

/// Posture switches / placement jump p95 / track and identity breaks within 1 s (E.4 (f)).
fn seams_cell(s: &Seams) -> String {
    format!("{} / {:.3} / {}", s.switches, jump_p95(s, None), s.breaks)
}

/// F1's branches and F2's share in cell (m, p) over `runs` (E.4 (g)): each
/// upright perceived person, and each bathroom visit's decisive frame.
fn branches_of<'a>(runs: impl Iterator<Item = &'a ERun>, m: usize, p: usize) -> (BTreeMap<&'static str, usize>, BTreeMap<&'static str, usize>) {
    let mut all: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut decisive: BTreeMap<&'static str, usize> = BTreeMap::new();
    for r in runs {
        for (e, er) in r.episodes.iter().zip(&r.cells[m][p].episodes) {
            for q in er.people.iter().flatten().filter(|q| leaf_retrain::upright(q.posture)) {
                *all.entry(leaf_retrain::branch(q.placed)).or_default() += 1;
            }
            if e.kind == vigil_perception_lab::episodes::BATHROOM_VISIT {
                let at = leaf_retrain::decisive(&er.truth, &er.people).and_then(|k| er.people[k].iter().find(|q| q.resident));
                let key = match at {
                    None => "no sighting before the entry",
                    Some(q) if !leaf_retrain::upright(q.posture) => "not upright",
                    Some(q) => leaf_retrain::branch(q.placed),
                };
                *decisive.entry(key).or_default() += 1;
            }
        }
    }
    (all, decisive)
}

/// Every episode's placements in cell (m, p) of `r` (`leaf_retrain::placements`),
/// and the matched people by body sex.
fn placements_of(r: &ERun, m: usize, p: usize, camera: [f32; 2]) -> (Vec<leaf_retrain::Placed>, [[u64; 2]; 2]) {
    let (mut placed, mut by_sex) = (Vec::new(), [[0u64; 2]; 2]);
    for (e, er) in r.episodes.iter().zip(&r.cells[m][p].episodes) {
        let (pl, by) = leaf_retrain::placements(e, &er.people, camera);
        placed.extend(pl);
        for s in 0..2 {
            by_sex[s][0] += by[s][0];
            by_sex[s][1] += by[s][1];
        }
    }
    (placed, by_sex)
}

/// Recall over one body sex's true people: k of n matched.
fn recall_of_cell(c: [u64; 2]) -> String {
    let [n, k] = c;
    format!("{:.4} ({k} of {n})", k as f64 / n.max(1) as f64)
}

/// The bodies placed, sorted, once each.
fn bodies_of<'a>(placed: impl Iterator<Item = &'a leaf_retrain::Placed>) -> Vec<String> {
    let mut bodies: Vec<String> = placed.map(|x| x.body.clone()).collect();
    bodies.sort();
    bodies.dedup();
    bodies
}

/// One body's placements, upright or not: n, median and p95 error, mean signed error.
fn body_stats(placed: &[leaf_retrain::Placed], body: &str, up: bool) -> (usize, f32, f32, f64) {
    let v: Vec<&leaf_retrain::Placed> = placed.iter().filter(|x| x.body == body && x.upright == up).collect();
    let err: Vec<f32> = v.iter().map(|x| x.error_m).collect();
    let signed = v.iter().map(|x| x.signed_m as f64).sum::<f64>() / v.len().max(1) as f64;
    (v.len(), percentile(&err, 0.5), percentile(&err, 0.95), signed)
}

/// The placement-by-body table's rows (E.4 (g)), one column per cell in
/// `names`, `stats(body, upright)` giving each column's figures; and its JSON.
fn body_table(s: &mut String, bodies: &[String], names: &[String], stats: &dyn Fn(&str, bool) -> Vec<(usize, f32, f32, f64)>) -> Vec<serde_json::Value> {
    let _ = writeln!(s, "| body | sex | posture | {} |\n|---|---|---|{}", names.join(" | "), "---|".repeat(names.len()));
    let mut body_json = Vec::new();
    for b in bodies {
        let role = if b.starts_with("staff") { vigil_core::state::Role::Staff } else if b.starts_with("visitor") { vigil_core::state::Role::Visitor } else { vigil_core::state::Role::Resident };
        let sex = SEXES[leaf_retrain::sex_of(b, role)];
        for up in [true, false] {
            let v = stats(b, up);
            let _ = writeln!(s, "| {b} | {sex} | {} | {} |", if up { "upright" } else { "other" }, v.iter().map(|(n, p50, p95, sg)| format!("{n}: {p50:.3}, {p95:.3}, {sg:+.3}")).collect::<Vec<_>>().join(" | "));
            body_json.push(serde_json::json!({ "body": b, "sex": sex, "upright": up, "cells": names.iter().zip(&v).map(|(name, (n, p50, p95, sg))| serde_json::json!({ "cell": name, "n": n, "p50M": p50, "p95M": p95, "meanSignedM": sg })).collect::<Vec<_>>() }));
        }
    }
    body_json
}

/// Each run's cache as checked (`checked_run`): its pin and its re-rendered episodes; and the JSON.
fn frames_table<'a>(s: &mut String, runs: impl Iterator<Item = &'a ERun>) -> Vec<serde_json::Value> {
    let _ = writeln!(s, "| set | condition | frames | frames.u8 sha256 | scripts.tsv sha256 | rendered at | checked episodes (frames) |\n|---|---|---|---|---|---|---|");
    let mut frames_json = Vec::new();
    for r in runs {
        let _ = writeln!(s, "| {} | {} | {} | {} | {} | {} | {} ({}) |", r.cond.set.name(), r.cond.name, r.frames, r.sha256, r.scripts_sha256, r.rendered_at, r.check.episodes.join(", "), r.check.frames);
        frames_json.push(serde_json::json!({ "set": r.cond.set.name(), "condition": r.cond.name, "frames": r.frames, "sha256": r.sha256, "scriptsSha256": r.scripts_sha256, "renderedAt": r.rendered_at, "checkedEpisodes": r.check.episodes, "checkedFrames": r.check.frames }));
    }
    frames_json
}

/// The cell a decision ships, for `--part-e-test` to read: {model, post}, or null.
fn ships_json(d: Decision) -> serde_json::Value {
    match d {
        Decision::Ships { model, post, .. } => serde_json::json!({ "model": MODELS[model], "post": POSTS[post] }),
        Decision::Nothing { .. } => serde_json::Value::Null,
    }
}

/// E.5's words for the test set, quoted on the test page (a test checks the
/// registration still says exactly this).
const E5_TEST_SET: &str = "The cell that ships is chosen on validation. The test episodes are then scored once, on that cell only, and reported (absolute numbers, beside the deployed model's published v2 test page). Nothing is re-chosen after it.";

/// The deployed model's published v2 test page, which E.5 reports the test set beside.
const PUBLISHED_V2_TEST: &str = "docs/results/perception_v2.md";

/// The validation decision `--part-e-test` scores the test set on.
#[derive(Debug)]
struct TestDecision {
    /// The shipped cell: (model, post-processing).
    cell: (usize, usize),
    /// The sha256 of the models it was scored with, M0 then M1.
    model_shas: [String; 2],
    sha256: String,
    commit: String,
    outcome: String,
}

/// Everything `--part-e-test` checks before it opens any cache: refused if
/// a test report is already in place (`outputs`; the test set is scored
/// once); with no decision file; if the file's sha256 is not
/// `decision_sha256`, the one the committed decision row records (the
/// operator copies it from that row); if it is not `--part-e-score`'s
/// decision for this registration, of the same kind (smoke or not), made
/// at this `commit`, with no uncommitted changes in either (a smoke run
/// excepted); if it ships nothing; if `cell` is not the cell it ships.
fn test_preflight(decision: &Path, decision_sha256: &str, cell: &str, outputs: [&Path; 2], smoke: bool, commit: &str, dirty: bool) -> Result<TestDecision, String> {
    const MODE: &str = "--part-e-test";
    for o in outputs {
        if o.exists() {
            return Err(format!("{MODE}: {} exists: a test report is already in place, and the test set is scored once (E.5)", o.display()));
        }
    }
    let bytes = std::fs::read(decision).map_err(|e| format!("{MODE}: no decision file {} ({e}): the test set is scored only after E.5's validation decision", decision.display()))?;
    let sha = sha256_hex(&bytes);
    if sha != decision_sha256 {
        return Err(format!("{MODE}: {} has sha256 {sha}; the committed decision row records {decision_sha256}", decision.display()));
    }
    let v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| format!("{MODE}: {}: {e}", decision.display()))?;
    if v["registration"].as_str() != Some(leaf_retrain::REGISTRATION) {
        return Err(format!("{MODE}: {} is not a decision of {}", decision.display(), leaf_retrain::REGISTRATION));
    }
    if v["smoke"].as_bool() != Some(smoke) {
        return Err(format!("{MODE}: {} is {} decision, and this is {} run", decision.display(), if smoke { "not a smoke" } else { "a smoke" }, if smoke { "a smoke" } else { "not a smoke" }));
    }
    let decided_at = v["commit"].as_str().unwrap_or("unknown");
    if decided_at != commit {
        return Err(format!("{MODE}: the decision was made at commit {decided_at}, this checkout is at {commit}: the test set is scored from the same commit's worktree"));
    }
    if !smoke && (dirty || v["uncommittedChanges"].as_bool() != Some(false)) {
        return Err(format!("{MODE}: uncommitted changes in this checkout or in the decision's: the test set is scored from a clean worktree"));
    }
    let outcome = v["decision"]["outcome"].as_str().unwrap_or("").to_string();
    let ships = v["decision"].get("ships").ok_or(format!("{MODE}: {} records no decision.ships: not --part-e-score's decision", decision.display()))?;
    if ships.is_null() {
        return Err(format!("{MODE}: E.5's decision ships nothing ({outcome}): the test set is never scored"));
    }
    let index = |x: Option<&str>, of: &[&str; 2]| x.and_then(|x| of.iter().position(|y| *y == x));
    let shipped = match (index(ships["model"].as_str(), &MODELS), index(ships["post"].as_str(), &POSTS)) {
        (Some(m), Some(p)) => (m, p),
        _ => return Err(format!("{MODE}: {}: decision.ships is not a cell: {ships}", decision.display())),
    };
    let asked = match cell.split_once(',') {
        Some((m, p)) => match (index(Some(m), &MODELS), index(Some(p), &POSTS)) {
            (Some(m), Some(p)) => (m, p),
            _ => return Err(format!("--part-e-cell {cell}: use M0 or M1, then P0 or P1 (e.g. M1,P1)")),
        },
        None => return Err(format!("--part-e-cell {cell}: use M0 or M1, then P0 or P1 (e.g. M1,P1)")),
    };
    if asked != shipped {
        return Err(format!("{MODE}: --part-e-cell {cell}: E.5 ships {} {}; the test set is scored on that cell only", MODELS[shipped.0], POSTS[shipped.1]));
    }
    let model_shas = [0, 1].map(|k| v["models"][k]["sha256"].as_str().unwrap_or("").to_string());
    Ok(TestDecision { cell: shipped, model_shas, sha256: sha, commit: decided_at.to_string(), outcome })
}

/// `--part-e-test`: the test set (E.3's last row, its one pinned cache "the
/// residents' door"), once, on the cell E.5's validation decision ships, as
/// E.5 registers it (`E5_TEST_SET`): E.4's measures on that cell in
/// absolute numbers, with Wilson 95 % intervals where a measure counts k of
/// n events, and no bar; nothing is re-chosen, and no validation figure
/// changes. Refused before any cache is opened by `test_preflight`, then,
/// as `--part-e-score` is, on the model pins (`pinned`; and the decision's
/// own models must be these), and on the test cache's pin, its scripts and
/// its first episode of each kind rendered again (`checked_run`, the one
/// place either mode opens a cache).
pub(super) fn test(lab: &Lab, a: &Args) -> Result<(), String> {
    const MODE: &str = "--part-e-test";
    own_outputs(a, MODE)?;
    let decision = a.part_e_decision.as_ref().ok_or(format!("{MODE} --part-e-decision FILE: E.5's validation decision, --part-e-score's JSON"))?;
    let decision_sha = a.part_e_decision_sha256.as_deref().ok_or(format!("{MODE} --part-e-decision-sha256 S: the sha256 the committed decision row records"))?;
    let cell = a.part_e_cell.as_deref().ok_or(format!("{MODE} --part-e-cell M,P: the cell E.5 ships"))?;
    let (commit, dirty) = checkout();
    let d = test_preflight(decision, decision_sha, cell, [&a.out_md, &a.out_json], a.part_e_smoke, &commit, dirty)?;
    let h = stature(a)?;
    let Pinned { models, shas, pins } = pinned(a, MODE, &[Set::Test])?;
    for k in 0..2 {
        if d.model_shas[k] != shas[k] {
            return Err(format!("{MODE}: the decision was scored with {} at sha256 {}, this run's is {}", MODELS[k], d.model_shas[k], shas[k]));
        }
    }
    let (m, p) = d.cell;
    let configs = [PerceptionConfig::p0(), vigil_perception::n44_fix(h)];
    let (base, seed_base) = episodes(lab, a, Set::Test)?;
    let c = leaf_retrain::conditions(Set::Test).next().ok_or("the test set has no condition")?;
    let r = checked_run(lab, a, c, &base, seed_base, pins.as_deref(), &[&models[m]], &[configs[p]])?;
    let camera = lab.camera(0, Default::default())?.calibration().position;
    let (md, body) = test_page(a, &r, &d, decision, &models[m], &shas[m], h, [camera[0] as f32, camera[1] as f32]);
    write_page(a, &md, &body)
}

/// The test set's page and JSON: the shipped cell's E.4 measures, with the
/// same cell functions as `--part-e-score`'s page (cells[0][0] of `r`).
#[allow(clippy::too_many_arguments)]
fn test_page(a: &Args, r: &ERun, d: &TestDecision, decision: &Path, model: &Path, sha: &str, h: f32, camera: [f32; 2]) -> (String, serde_json::Value) {
    let (m, p) = d.cell;
    let cell = format!("{} {}", MODELS[m], POSTS[p]);
    let run = &r.cells[0][0];
    let t = &run.tally;
    let mut rows: Vec<(String, String)> = vec![
        ("recall / false people per 1,000 frames".into(), recall_cell(r, 0, 0)),
        ("falls detected / false falls".into(), falls_cell(t)),
        ("falls detected (Wilson 95 %)".into(), of_n(t.falls_detected as usize, t.falls as usize)),
        ("bed exits detected / false bed exits / false 'without aid'".into(), exits_cell(t)),
        ("bed exits detected (Wilson 95 %)".into(), of_n(t.exits_detected as usize, t.true_exits as usize)),
        ("resident state = truth / aid placement p95 (m)".into(), agreement_cell(run)),
        ("InBathroom confirmed / LongBathroomStay".into(), onsets_cell(run)),
    ];
    let by_sex = tally_by_sex(&r.episodes, run);
    for s in 0..2 {
        rows.push((format!("{} residents: falls detected / false falls / exits detected / false exits / false 'without aid' / agreement", SEXES[s]), sex_cell(&by_sex[s])));
    }
    let seams = seams_of(&[r], 0, 0);
    rows.push(("posture switches / placement jump p95 (m) / track and identity breaks within 1 s".into(), seams_cell(&seams)));
    for s in 0..2 {
        rows.push((format!("{} bodies: placement jump p95 at a switch (m)", SEXES[s]), format!("{:.3}", jump_p95(&seams, Some(s)))));
    }
    let (placed, recall_sex) = placements_of(r, 0, 0, camera);
    for s in 0..2 {
        rows.push((format!("{} bodies: recall", SEXES[s]), recall_of_cell(recall_sex[s])));
    }
    let (upright, decisive) = branches_of(std::iter::once(r), 0, 0);
    let smoke = a.part_e_smoke;
    let mut s = String::new();
    let _ = writeln!(s, "# The leaf retrain and N-44's fix: Part E, the test set{}\n", if smoke { " (SMOKE RUN, not the evaluation)" } else { "" });
    let _ = writeln!(s, "Generated by `vigil_perception_eval --part-e-test` (provenance at the end). The simulated test set, {} '{}' ({} episodes), scored once on {cell}, the cell E.5's validation decision ships. {} §5 E.5: \"{E5_TEST_SET}\" So these are absolute numbers, with no bar, beside the deployed model's published v2 test page ({PUBLISHED_V2_TEST}). Internal diagnostics.\n", r.cond.set.name(), r.cond.name, r.episodes.len(), leaf_retrain::REGISTRATION);
    let _ = writeln!(s, "**The decision.** {} (sha256 {}), made at commit {}: {}.\n", decision.display(), d.sha256, d.commit, d.outcome);
    let _ = writeln!(s, "**Product path.** {} `{}` (sha256 {sha}) under {} ({}), one inference per frame; each frame's perception into the care engine at `CareConfig::part_e_registered()`, at {RATE_HZ} Hz.\n", MODELS[m], model.display(), POSTS[p], if p == 0 { "the `Perceiver` at its defaults".to_string() } else { format!("`n44_fix`, H = {h:.3} m") });
    let _ = writeln!(s, "## The measures (E.4), {cell}\n\n| measure | {cell} |\n|---|---|");
    for (name, v) in &rows {
        let _ = writeln!(s, "| {name} | {v} |");
    }
    let shares = |v: &BTreeMap<&str, usize>| {
        let total: usize = v.values().sum();
        v.iter().map(|(k, x)| format!("{k} {x} ({:.1} %)", 100.0 * *x as f64 / total.max(1) as f64)).collect::<Vec<_>>().join(", ")
    };
    let _ = writeln!(s, "\n**F1's branches and F2's share**: each upright perceived person: {}. Decisive frames (bathroom visits only): {}.\n", shares(&upright), if decisive.is_empty() { "none".to_string() } else { shares(&decisive) });
    let _ = writeln!(s, "**Placement by body**: the true people in the camera's room matched to perceived ones, by the perceived posture. n, median and p95 error (m), and the mean signed error along the camera's line of sight (negative: nearer the camera).\n");
    let bodies = bodies_of(placed.iter());
    let body_json = body_table(&mut s, &bodies, std::slice::from_ref(&cell), &|b, up| vec![body_stats(&placed, b, up)]);
    let _ = writeln!(s, "\n**Frames.** The cache matched its pin{}, its episode scripts matched this commit's builder, and the first episode of each kind rendered again here was byte-identical:\n", if smoke { " (none: a smoke run)" } else { "" });
    let frames_json = frames_table(&mut s, std::iter::once(r));
    let (commit, dirty) = checkout();
    let _ = writeln!(s, "\nProvenance: {}; {} (load average {} when done).", made_by(&commit, dirty), cpu_name(), load_average());
    let body = serde_json::json!({
        "registration": leaf_retrain::REGISTRATION, "smoke": smoke, "commit": commit, "uncommittedChanges": dirty,
        "set": r.cond.set.name(), "condition": r.cond.name, "cell": cell, "statureM": h,
        "model": { "model": MODELS[m], "path": model.display().to_string(), "sha256": sha },
        "decision": { "file": decision.display().to_string(), "sha256": d.sha256, "commit": d.commit, "outcome": d.outcome },
        "rule": E5_TEST_SET, "besidePublished": PUBLISHED_V2_TEST,
        "measures": rows.iter().map(|(name, v)| serde_json::json!({ "measure": name, "value": v })).collect::<Vec<_>>(),
        "branches": { "uprightPeople": upright, "decisiveFrames": decisive },
        "placementByBody": body_json,
        "frames": frames_json, "data": a.data.display().to_string(),
    });
    (s, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    /// A scratch directory of this test's own, under the system's temp dir.
    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("part_e_test_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A synthetic decision file as `--part-e-score` writes it: its path and sha256.
    fn decision_file(dir: &Path, ships: serde_json::Value, smoke: bool, commit: &str) -> (PathBuf, String) {
        let v = serde_json::json!({
            "registration": leaf_retrain::REGISTRATION, "smoke": smoke, "commit": commit, "uncommittedChanges": false,
            "models": [{ "model": "M0", "sha256": SHA }, { "model": "M1", "sha256": SHA }],
            "decision": { "outcome": "synthetic", "ships": ships },
        });
        let p = dir.join("decision.json");
        let text = serde_json::to_string_pretty(&v).unwrap();
        std::fs::write(&p, &text).unwrap();
        (p, sha256_hex(text.as_bytes()))
    }

    fn outs(dir: &Path) -> (PathBuf, PathBuf) {
        (dir.join("test.md"), dir.join("test.json"))
    }

    /// The test set waits for E.5's decision: no file, no run; a file
    /// other than the committed one (its sha256), no run.
    #[test]
    fn the_test_set_waits_for_the_committed_decision_file() {
        let d = scratch("decision");
        let (md, js) = outs(&d);
        let e = test_preflight(&d.join("none.json"), SHA, "M1,P1", [&md, &js], false, "abc1234", false).unwrap_err();
        assert!(e.contains("no decision file"), "{e}");
        let (f, sha) = decision_file(&d, serde_json::json!({ "model": "M1", "post": "P1" }), false, "abc1234");
        let e = test_preflight(&f, SHA, "M1,P1", [&md, &js], false, "abc1234", false).unwrap_err();
        assert!(e.contains("the committed decision row records"), "{e}");
        let ok = test_preflight(&f, &sha, "M1,P1", [&md, &js], false, "abc1234", false).unwrap();
        assert_eq!((ok.cell, ok.sha256.as_str()), ((1, 1), sha.as_str()));
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// A decision that ships nothing never opens the test set.
    #[test]
    fn a_decision_that_ships_nothing_scores_no_test_set() {
        let d = scratch("nothing");
        let (md, js) = outs(&d);
        let (f, sha) = decision_file(&d, serde_json::Value::Null, false, "abc1234");
        let e = test_preflight(&f, &sha, "M1,P1", [&md, &js], false, "abc1234", false).unwrap_err();
        assert!(e.contains("ships nothing") && e.contains("never scored"), "{e}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Only the shipped cell is scored; a malformed cell is refused too.
    #[test]
    fn only_the_shipped_cell_is_scored() {
        let d = scratch("cell");
        let (md, js) = outs(&d);
        let (f, sha) = decision_file(&d, serde_json::json!({ "model": "M0", "post": "P1" }), false, "abc1234");
        for other in ["M1,P1", "M0,P0", "M1,P0"] {
            let e = test_preflight(&f, &sha, other, [&md, &js], false, "abc1234", false).unwrap_err();
            assert!(e.contains("E.5 ships M0 P1") && e.contains("on that cell only"), "{other}: {e}");
        }
        assert!(test_preflight(&f, &sha, "M2,P1", [&md, &js], false, "abc1234", false).unwrap_err().contains("use M0 or M1"));
        assert_eq!(test_preflight(&f, &sha, "M0,P1", [&md, &js], false, "abc1234", false).unwrap().cell, (0, 1));
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// The decision must be from the same commit, clean, and of the same kind as the run.
    #[test]
    fn the_decision_is_this_commits_and_of_this_kind() {
        let d = scratch("commit");
        let (md, js) = outs(&d);
        let (f, sha) = decision_file(&d, serde_json::json!({ "model": "M1", "post": "P1" }), false, "abc1234");
        assert!(test_preflight(&f, &sha, "M1,P1", [&md, &js], false, "def5678", false).unwrap_err().contains("same commit's worktree"));
        assert!(test_preflight(&f, &sha, "M1,P1", [&md, &js], false, "abc1234", true).unwrap_err().contains("clean worktree"));
        assert!(test_preflight(&f, &sha, "M1,P1", [&md, &js], true, "abc1234", false).unwrap_err().contains("not a smoke decision"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// A second run is refused while a test report is in place.
    #[test]
    fn a_second_test_run_is_refused() {
        let d = scratch("second");
        let (md, js) = outs(&d);
        let (f, sha) = decision_file(&d, serde_json::json!({ "model": "M1", "post": "P1" }), false, "abc1234");
        for (k, done) in [&md, &js].into_iter().enumerate() {
            std::fs::write(done, "a report").unwrap();
            let e = test_preflight(&f, &sha, "M1,P1", [&md, &js], false, "abc1234", false).unwrap_err();
            assert!(e.contains("already in place") && e.contains("scored once"), "{e}");
            std::fs::rename(done, d.join(format!("moved aside {k}"))).unwrap();
        }
        assert!(test_preflight(&f, &sha, "M1,P1", [&md, &js], false, "abc1234", false).is_ok());
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// A model, frame count, scripts or frames mismatch with the pins is
    /// refused, by the same checks `--part-e-score` makes.
    #[test]
    fn any_pin_mismatch_is_refused() {
        let models = [PathBuf::from("m0.onnx"), PathBuf::from("m1.onnx")];
        let pinned = [SHA.to_string(), "f".repeat(64)];
        assert!(models_match_pins("--part-e-test", &models, &pinned, &pinned).is_ok());
        let e = models_match_pins("--part-e-test", &models, &[SHA.to_string(), SHA.to_string()], &pinned).unwrap_err();
        assert!(e.contains("m1.onnx") && e.contains("Part E pins M1"), "{e}");
        let c = leaf_retrain::conditions(Set::Test).next().unwrap();
        let pin = leaf_retrain::Pin { set: "test".into(), condition: c.name.into(), frames: 100, sha256: SHA.into(), scripts_sha256: SHA.into() };
        assert!(builder_matches_pin(c, 100, SHA, &pin).is_ok());
        assert!(builder_matches_pin(c, 99, SHA, &pin).unwrap_err().contains("the pins say 100"));
        assert!(builder_matches_pin(c, 100, &"e".repeat(64), &pin).unwrap_err().contains("this commit's scripts have sha256"));
        assert!(frames_match_pin(Path::new("frames.u8"), SHA, &pin).is_ok());
        assert!(frames_match_pin(Path::new("frames.u8"), &"e".repeat(64), &pin).unwrap_err().contains("refusing to score it"));
    }

    /// The test page quotes E.5's rule for the test set as the registration
    /// states it, and the published page it is reported beside exists.
    #[test]
    fn the_test_set_rule_is_the_registrations_own_words() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../");
        let reg = std::fs::read_to_string(format!("{root}{}", leaf_retrain::REGISTRATION)).unwrap();
        let a = reg.find("### E.5 The decision").expect("E.5");
        let e5 = &reg[a..a + reg[a..].find("\n### E.6").expect("E.6 after E.5")];
        assert!(e5.contains(E5_TEST_SET), "E.5 no longer says: {E5_TEST_SET}");
        assert!(Path::new(&format!("{root}{PUBLISHED_V2_TEST}")).exists());
    }
}
