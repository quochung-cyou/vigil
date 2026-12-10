//! Part E2 on the product path (docs/results/perception_part_e2_preregistration.md;
//! `vigil_perception_lab::e2`): `--part-e2-score` (E2-A to E2-E: the cell,
//! Part E's 2 × 2 and the fallback, in one scoring run), `--part-e2-ef-render`
//! and `--part-e2-ef-score` (E-F's bars (1a), (1b) and (2), on the cell, the
//! fallback and the shipped (M1, P0) of the registration's E2.12), and
//! `--part-e2-f7-grid` (the builder-commit smoke's F7 reaches), and
//! `--part-e2-classify SET` (N-44 cycle 2's diagnosis of E2-C's or E2-D's
//! failing leaves). E2-A to E2-E are rendered by `--part-e-render SET
//! --part-e2`. Part E's bars and pages are Part E's own code (`part_e`); the
//! pins are `e2::E2_PINS`.

use super::*;
use vigil_core::state::PersonState;
use vigil_perception::IdentityConfig;
use vigil_perception_lab::e2::{self, E2Set};

/// The cell Part E2 ships if its bars pass: N-44's fix with F7's reach
/// (`n44_fix_with` at `F7_RETURN_BATHROOM_M`, 0.900 m, which the pins row
/// set as the registration's E2.2 states it).
pub(super) fn cell(h: f32) -> PerceptionConfig {
    vigil_perception::n44_fix_with(h, vigil_perception::F7_RETURN_BATHROOM_M)
}

/// The fallback (the engineering review's ruling, 2026-11-20): today's
/// post-processing with F5 only (the return rule at F5's reaches), M0's.
fn fallback() -> PerceptionConfig {
    let d = PerceptionConfig::p0();
    PerceptionConfig {
        identity: IdentityConfig { return_bathroom_m: vigil_perception::RETURN_BATHROOM_M, return_exit_m: vigil_perception::RETURN_EXIT_M, ..d.identity },
        ..d
    }
}

/// Part E's ERuns with each model's cells (P0, `p`): Part E's page then
/// scores configuration `p` as its P1.
fn as_p1(sets: &[Vec<part_e::ERun>], p: usize) -> Vec<Vec<part_e::ERun>> {
    sets.iter()
        .map(|runs| runs.iter().map(|r| part_e::ERun { cells: r.cells.iter().map(|m| vec![m[0].clone(), m[p].clone()]).collect(), ..r.clone() }).collect())
        .collect()
}

/// `--part-e2-score`: E2-A to E2-E on their pinned caches (`e2::E2_PINS`;
/// a smoke run on the builder-commit smoke), every configuration from one
/// inference per frame: P0, the cell and the fallback. Part E's page scores
/// the cell as P1, then the fallback as P1, on the same runs. The decision:
/// the cell's (E.5's table); only if it ships nothing, the fallback, M0's,
/// if it passes the same bars (N-44's (b)-(f) and the leaf (a), M0 under it).
pub(super) fn score(lab: &Lab, a: &Args) -> Result<(), String> {
    const MODE: &str = "--part-e2-score";
    if !a.part_e2 {
        return Err(format!("{MODE} scores Part E2's sets only: add --part-e2"));
    }
    own_outputs(a, MODE)?;
    let h = part_e::stature(a)?;
    // The two models are Part E's (its model pins); the caches are pinned by E2_PINS.
    let part_e::Pinned { models, shas, .. } = part_e::pinned(a, MODE, &[])?;
    let pins = if a.part_e_smoke { None } else { Some(e2::pins()) };
    let configs = [PerceptionConfig::p0(), cell(h), fallback()];
    let mut sets: Vec<Vec<part_e::ERun>> = Vec::new();
    for set in Set::VALIDATION {
        let (base, seed_base) = part_e::episodes(lab, a, set)?;
        let mut runs = Vec::new();
        for c in leaf_retrain::conditions(set) {
            runs.push(part_e::checked_run(lab, a, c, &base, seed_base, pins.as_deref(), &[&models[0], &models[1]], &configs)?);
        }
        sets.push(runs);
    }
    let camera = lab.camera(0, Default::default())?.calibration().position;
    let camera = [camera[0] as f32, camera[1] as f32];
    let (md_cell, body_cell) = part_e::page(a, &as_p1(&sets, 1), &models, &shas, h, camera)?;
    let (md_fb, body_fb) = part_e::page(a, &as_p1(&sets, 2), &models, &shas, h, camera)?;
    let cell_ships = !body_cell["decision"]["ships"].is_null();
    let fb_passes = body_fb["decision"]["n44FixPasses"]["M0"].as_bool() == Some(true) && body_fb["decision"]["leafPasses"]["M0P1"].as_bool() == Some(true);
    let decision = if cell_ships {
        serde_json::json!({ "ships": body_cell["decision"]["ships"], "which": "the cell (E.5's table, P1 = n44_fix_with at F7's reach)" })
    } else if fb_passes {
        serde_json::json!({ "ships": { "model": "M0", "post": "P0 + F5" }, "which": "the fallback: the cell ships nothing and M0 under P0 + F5 passes N-44's bars and the leaf" })
    } else {
        serde_json::json!({ "ships": null, "which": "nothing ships: neither the cell nor the fallback passes" })
    };
    let md = format!(
        "# Part E2: the validation decision\n\n{}\n\nThe order, fixed before anything was scored: the cell's decision first (E.5's table, P1 the cell); the fallback is named only if the cell ships nothing, and it faces the same bars.\n\n## The cell (P1 = n44_fix_with(H, {} m))\n\n{md_cell}\n\n## The fallback (P1 = P0 + F5, read for M0)\n\n{md_fb}\n",
        decision["which"].as_str().unwrap_or(""),
        vigil_perception::F7_RETURN_BATHROOM_M
    );
    let body = serde_json::json!({ "decision": decision, "cell": body_cell, "fallback": body_fb, "f7ReturnBathroomM": vigil_perception::F7_RETURN_BATHROOM_M });
    write_page(a, &md, &body)
}

/// E-F's cache directory under --data (`e2::ef_dir_name`).
fn ef_dir(a: &Args) -> PathBuf {
    a.data.join(e2::ef_dir_name(a.part_e_smoke))
}

/// E-F's visits and their seed base (registered, or the smoke's).
pub(super) fn ef_visits(lab: &Lab, a: &Args) -> Result<(Vec<Episode>, u64), String> {
    let i = E2Set::ALL.iter().position(|s| *s == E2Set::F).expect("E-F");
    let base = if a.part_e_smoke { e2::E2_SMOKE_SEED_BASE + e2::E2_SMOKE_STRIDE * i as u64 } else { E2Set::F.seed_base() };
    let mut v = e2::visits(lab, E2Set::F, base)?;
    track_bodies(&mut v);
    Ok((v, base))
}

/// `--part-e2-ef-render`: E-F into a new cache, never over one, at a commit.
pub(super) fn ef_render(lab: &Lab, a: &Args) -> Result<(), String> {
    let d = ef_dir(a);
    let (eps, seed_base) = ef_visits(lab, a)?;
    if a.part_e_plan {
        let (_, total) = offsets_of(&eps);
        println!("E-F as scripted: {} visits, {total} frames, {:.2} GB into {}, scripts sha256 {}", eps.len(), (total * PX) as f64 / 1e9, d.display(), door_leaf::scripts_sha256(&eps));
        return Ok(());
    }
    refuse_render(std::slice::from_ref(&d), "--part-e2-ef-render", "Part E2 renders into new caches only")?;
    let (total, frames_sha, scripts_sha, commit) = render_new_cache(lab, &d, &eps, seed_base, &format!("Part E2 E-F{}", if a.part_e_smoke { ", smoke" } else { "" }))?;
    println!("| E-F | as scripted | {total} | {frames_sha} | {scripts_sha} |   rendered at commit {commit}");
    Ok(())
}

/// One visit's frames as bar (2) reads them, and the frame the care engine
/// first left InBathroom while the truth was still InBathroom.
pub(super) fn views_of(e: &Episode, r: &EpisodeRun) -> (Vec<e2::View>, Option<usize>) {
    let views = e
        .frames
        .iter()
        .zip(&r.people)
        .map(|(f, seen)| e2::View {
            truth: f.people.iter().map(|q| (q.id.clone(), q.role == vigil_core::state::Role::Resident, q.position)).collect(),
            seen: seen.iter().map(|q| (q.track, q.resident, q.position)).collect(),
        })
        .collect();
    let inside = |s: &Option<PersonState>| *s == Some(PersonState::InBathroom);
    let leave = (1..r.confirmed.len()).find(|&i| inside(&r.confirmed[i - 1]) && !inside(&r.confirmed[i]) && inside(&r.truth[i]));
    (views, leave)
}

/// E-F's configurations, in `ef_score`'s order.
const EF_NAMES: [&str; 4] = ["deployed (P0)", "P1′ (n44_fix)", "the cell", "the fallback (P0 + F5)"];

/// One line of E-F's bars: a model (0 M0, 1 M1) under a configuration
/// (`EF_NAMES`), and whether it is the shipped configuration's line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EfLine {
    model: usize,
    config: usize,
    shipped: bool,
}

/// E-F's bar lines, in the page's order within each model:
/// - the cell and the fallback under each model, all three bars gating, as
///   the registration's E2.4 states them;
/// - the shipped configuration, M1 under P0 ("deployed (P0)" with M1), as
///   the E2 decision record's Amendment 1 and the registration's E2.12 have
///   it: (1a) and (2) gate the data step, and (1b), the visits P1′ catches
///   and it misses or raises late, is reported as N-44's measure. Its bar (2)
///   is `e2::classify_shipped`'s.
const EF_LINES: [EfLine; 5] = [
    EfLine { model: 0, config: 2, shipped: false },
    EfLine { model: 0, config: 3, shipped: false },
    EfLine { model: 1, config: 0, shipped: true },
    EfLine { model: 1, config: 2, shipped: false },
    EfLine { model: 1, config: 3, shipped: false },
];

impl EfLine {
    /// The bars that decide the line's verdict.
    fn gates(&self) -> &'static [&'static str] {
        if self.shipped {
            &["1a", "2"]
        } else {
            &["1a", "1b", "2"]
        }
    }

    /// The verdict: (1a) and (2) always gate, (1b) except on the shipped line.
    fn pass(&self, a1: &[usize], b1: &[usize], other: usize) -> bool {
        a1.is_empty() && (self.shipped || b1.is_empty()) && other == 0
    }
}

/// Bars (1a) and (1b): the visits, by index, that `x` misses or raises late
/// and `reference` catches.
pub(super) fn new_failures(x: &[e2::LongStayOutcome], reference: &[e2::LongStayOutcome]) -> Vec<usize> {
    x.iter().zip(reference).enumerate().filter(|(_, (x, r))| x.fails() && !r.fails()).map(|(k, _)| k).collect()
}

/// The frames of one visit's run that raised LongBathroomStay.
pub(super) fn long_stay_frames(r: &EpisodeRun) -> Vec<usize> {
    r.alerts.iter().filter(|(_, al)| al.kind == vigil_core::care::EventKind::LongBathroomStay).map(|(i, _)| *i).collect()
}

/// E-F's cache, checked before any model runs on it (`--part-e2-ef-score`,
/// `--part-e2-ef-diagnose`): the scripts against this commit's builder, the
/// frame count, the pin (not on the smoke), and the first visit of each kind
/// rendered again, byte-identical. Refused on any difference.
fn ef_checked(lab: &Lab, a: &Args) -> Result<EpisodeSet, String> {
    let d = ef_dir(a);
    let (eps, seed_base) = ef_visits(lab, a)?;
    let (offsets, total) = offsets_of(&eps);
    let scripts = door_leaf::scripts(&eps);
    if std::fs::read_to_string(d.join("scripts.tsv")).ok().as_deref() != Some(scripts.as_str()) {
        return Err(format!("{}: the episode scripts differ from this commit's builder", d.join("scripts.tsv").display()));
    }
    let frames = read(&d.join("frames.u8"))?;
    if frames.len() != total * PX {
        return Err(format!("{}: not {total} frames", d.display()));
    }
    if !a.part_e_smoke {
        let pins = e2::pins();
        e2::check_pin(e2::pin_for(&pins, "E-F", "as scripted")?, total, &sha256_hex(&frames), &door_leaf::scripts_sha256(&eps))?;
    }
    let es = EpisodeSet { episodes: eps, frames, offsets };
    if let Some((ep, i)) = &check_cache(lab, &es, seed_base)?.first_difference {
        return Err(format!("{}: differs from this commit's render ({ep}, frame {i})", d.display()));
    }
    Ok(es)
}

/// `--part-e2-ef-score`: E-F under the deployed configuration (M0 under P0:
/// bar (1a)'s reference), P1′ (`n44_fix`, the same model: (1b)'s), the cell
/// and the fallback, each visit's long stay against its deadline
/// (`CareConfig::part_e_registered().long_bathroom_s`); then E-F's bar lines
/// (`EF_LINES`): the cell's and the fallback's under each model, and the
/// shipped configuration's, M1 under P0 (E2.12), each with bar (2)'s class
/// of every missed or late visit.
pub(super) fn ef_score(lab: &Lab, a: &Args) -> Result<(), String> {
    const MODE: &str = "--part-e2-ef-score";
    own_outputs(a, MODE)?;
    let h = part_e::stature(a)?;
    let part_e::Pinned { models, shas, .. } = part_e::pinned(a, MODE, &[])?;
    let es = ef_checked(lab, a)?;
    let configs = [PerceptionConfig::p0(), vigil_perception::n44_fix(h), cell(h), fallback()];
    let long = vigil_care::CareConfig::part_e_registered().long_bathroom_s;
    // The shipped line's bar (2) reads the state filter's door rule as P0 runs it.
    let room = RoomContext::from_layout(&lab.layout, lab.stage.places.standing_at_bed, lab.stage.places.mattress_m);
    let door_m = configs[0].state.bathroom_door_m;
    let mut out: Vec<Vec<Vec<e2::LongStayOutcome>>> = Vec::new();
    let mut runs = Vec::new();
    for m in &models {
        let cr = run_configs(lab, m, &es, &configs)?;
        let mut per_config = Vec::new();
        for run in &cr {
            let mut v = Vec::new();
            for (e, r) in es.episodes.iter().zip(&run.episodes) {
                let t: Vec<f32> = e.frames.iter().map(|f| f.t).collect();
                let inside: Vec<bool> = r.truth.iter().map(|s| *s == Some(PersonState::InBathroom)).collect();
                v.push(e2::long_stay_outcome(&t, &inside, &long_stay_frames(r), long).map_err(|why| format!("{}: {why}", e.id))?);
            }
            per_config.push(v);
        }
        out.push(per_config);
        runs.push(cr);
    }
    let mut md = format!("# Part E2: E-F\n\n{} visits, deadline {long} s after the true entry; late beyond {} s; early (reported only) before -{} s.\n\n", es.episodes.len(), e2::EF_LATE_AFTER_S, e2::EF_EARLY_BEFORE_S);
    let mut body = serde_json::Map::new();
    for (mi, mname) in ["M0", "M1"].iter().enumerate() {
        md += &format!("## {mname}\n\n| configuration | missed | late | early | false alerts |\n|---|---|---|---|---|\n");
        for (ci, cname) in EF_NAMES.iter().enumerate() {
            let o = &out[mi][ci];
            let n = o.len();
            let c = |f: &dyn Fn(&e2::LongStayOutcome) -> bool| o.iter().filter(|x| f(x)).count();
            let (missed, late, early) = (c(&|x| x.missed), c(&|x| x.late), c(&|x| x.early));
            let falses: usize = o.iter().map(|x| x.false_alerts).sum();
            let wil = |k: usize| {
                let (lo, hi) = leaf_retrain::wilson(k, n);
                format!("{k} of {n} (95 %: {:.3}-{:.3})", lo, hi)
            };
            md += &format!("| {cname} | {} | {} | {} | {falses} |\n", wil(missed), wil(late), wil(early));
        }
        // E-F's bar lines for this model (EF_LINES): (1a), (1b) and (2).
        for line in EF_LINES.iter().filter(|l| l.model == mi) {
            let ci = line.config;
            let ids = |ks: &[usize]| -> Vec<String> { ks.iter().map(|&k| es.episodes[k].id.clone()).collect() };
            let a1 = new_failures(&out[mi][ci], &out[0][0]);
            let b1 = new_failures(&out[mi][ci], &out[mi][1]);
            let mut classes = Vec::new();
            let mut other = 0usize;
            for (k, (x, e)) in out[mi][ci].iter().zip(&es.episodes).enumerate() {
                if !x.fails() {
                    continue;
                }
                let r = &runs[mi][ci].episodes[k];
                let (views, leave) = views_of(e, r);
                let entry = r.truth.iter().position(|s| *s == Some(PersonState::InBathroom)).unwrap_or(0);
                let exit = (entry..r.truth.len()).find(|&i| r.truth[i] != Some(PersonState::InBathroom)).unwrap_or(r.truth.len());
                let (class, at) = if line.shipped {
                    let t: Vec<f32> = e.frames.iter().map(|f| f.t).collect();
                    let door = |p: [f32; 2]| room.dist_to_bathroom_door(p);
                    let (class, cause, at) =
                        e2::classify_shipped(&views, &t, &r.states, &r.confirmed, &long_stay_frames(r), entry, exit, door_m, &door).map_err(|why| format!("{}: {why}", e.id))?;
                    let by = if cause == e2::Cause::Start { "start" } else { "end" };
                    (class, format!("by its {by}, at frame {}", at.map_or("none".into(), |f| f.to_string())))
                } else {
                    (leave.map_or(e2::Mechanism::Other, |l| e2::classify(&views, entry, exit, l)), format!("first leave at frame {}", leave.map_or("none".into(), |l| l.to_string())))
                };
                other += usize::from(class == e2::Mechanism::Other);
                classes.push(format!("{} ({:?}, {at})", e.id, class));
            }
            let pass = line.pass(&a1, &b1, other);
            let (a1, b1) = (ids(&a1), ids(&b1));
            let list = |v: &[String]| if v.is_empty() { "none".to_string() } else { v.join(", ") };
            let verdict = if line.shipped {
                format!(
                    "\n{} under {}, the shipped configuration (the E2 decision record's Amendment 1; registration E2.12): (1a) new misses against the deployed configuration: {}; (1b) against P1′, reported as N-44's measure, not a bar: {}; (2) every missed or late visit classed: {}. Bars (1a) and (2): {}.\n",
                    EF_NAMES[ci],
                    mname,
                    list(&a1),
                    list(&b1),
                    if classes.is_empty() { "none".into() } else { classes.join("; ") },
                    if pass { "pass" } else { "fail" }
                )
            } else {
                format!(
                    "\n{} under {}: (1a) new misses against the deployed configuration: {}; (1b) against P1′: {}; (2) every missed or late visit classed: {}. Bars: {}.\n",
                    EF_NAMES[ci],
                    mname,
                    list(&a1),
                    list(&b1),
                    if classes.is_empty() { "none".into() } else { classes.join("; ") },
                    if pass { "pass" } else { "fail" }
                )
            };
            md += &verdict;
            body.insert(format!("{mname} {}", EF_NAMES[ci]), serde_json::json!({ "1a": a1, "1b": b1, "2": classes, "other": other, "pass": pass, "gates": line.gates() }));
        }
        md += "\n";
    }
    let shipped = EF_LINES.iter().find(|l| l.shipped).map(|l| format!("{} {}", ["M0", "M1"][l.model], EF_NAMES[l.config]));
    let body = serde_json::json!({ "set": "E-F", "models": { "M0": shas[0], "M1": shas[1] }, "shipped": shipped, "bars": body, "deadlineS": long, "lateAfterS": e2::EF_LATE_AFTER_S, "earlyBeforeS (reported only)": e2::EF_EARLY_BEFORE_S });
    write_page(a, &md, &body)
}

/// Frames this many before a diagnosed visit's true entry, and after its
/// first InBathroom or OutOfView, in its dump.
const DIAGNOSE_BEFORE: usize = 10;
const DIAGNOSE_AFTER: usize = 5;

/// `--part-e2-ef-diagnose VISITS`: a post-hoc diagnosis on E-F, a development
/// set since its one scoring (the E2 registration's E2.13). For the named
/// visits, M1 under P0 only:
/// - N-44's entry conditions S1-S3 (`e2::entry_conditions`, the logic
///   `classify_shipped` uses), each with what it read;
/// - the care engine's first InBathroom of the stay;
/// - and the frames around the true entry: the perceiver's and the care
///   engine's state, the true people, and the tracks (taken for the resident
///   or not, position, distance to the bathroom door zone, pairing).
/// E-F's cache is checked first by the scorer's own check (`ef_checked`).
/// It scores nothing and decides nothing.
pub(super) fn ef_diagnose(lab: &Lab, a: &Args, ids: &[String]) -> Result<(), String> {
    const MODE: &str = "--part-e2-ef-diagnose";
    own_outputs(a, MODE)?;
    let part_e::Pinned { models, shas, .. } = part_e::pinned(a, MODE, &[])?;
    let es = ef_checked(lab, a)?;
    // The named visits only, their frames as cached.
    let picks: Vec<usize> = ids.iter().map(|id| es.episodes.iter().position(|e| &e.id == id).ok_or(format!("{MODE}: E-F has no visit {id}"))).collect::<Result<_, _>>()?;
    let episodes: Vec<Episode> = picks.iter().map(|&k| es.episodes[k].clone()).collect();
    let (offsets, _) = offsets_of(&episodes);
    let mut frames = Vec::new();
    for &k in &picks {
        frames.extend_from_slice(&es.frames[es.offsets[k] * PX..(es.offsets[k] + es.episodes[k].frames.len()) * PX]);
    }
    let sub = EpisodeSet { episodes, frames, offsets };
    let p0 = PerceptionConfig::p0();
    let door_m = p0.state.bathroom_door_m;
    let run = run_configs(lab, &models[1], &sub, &[p0])?;
    let room = RoomContext::from_layout(&lab.layout, lab.stage.places.standing_at_bed, lab.stage.places.mattress_m);
    let door = |p: [f32; 2]| room.dist_to_bathroom_door(p);
    let fmt = |p: [f32; 2]| format!("({:.2}, {:.2})", p[0], p[1]);
    let mut md = format!(
        "# Part E2: post-hoc diagnosis of E-F visits {}\n\nPost-hoc diagnosis on a development set (E-F, the E2 registration's E2.13); it scores nothing and decides nothing. M1 ({}) under P0, one inference per frame; E-F's cache checked as `--part-e2-ef-score` checks it. N-44's entry conditions (E2.12): S1, the perceiver's state on the frame before the true entry is neither InBathroom nor OutOfView; S2, its first InBathroom or OutOfView from the entry on is OutOfView within {:.1} s; S3, the last placed track taken for the resident before that frame is her own and lies farther than {door_m} m from the bathroom door zone.\n\n",
        ids.join(", "),
        shas[1],
        door_leaf::entry_window_s()
    );
    let mut body = Vec::new();
    for (e, r) in sub.episodes.iter().zip(&run[0].episodes) {
        let (views, _) = views_of(e, r);
        let t: Vec<f32> = e.frames.iter().map(|f| f.t).collect();
        let entry = r.truth.iter().position(|s| *s == Some(PersonState::InBathroom)).ok_or(format!("{}: no true stay", e.id))?;
        let exit = (entry..r.truth.len()).find(|&i| r.truth[i] != Some(PersonState::InBathroom)).unwrap_or(r.truth.len());
        let c = e2::entry_conditions(&views, &t, &r.states, entry, door_m, &door);
        let (class, cause, at) = e2::classify_shipped(&views, &t, &r.states, &r.confirmed, &long_stay_frames(r), entry, exit, door_m, &door).map_err(|why| format!("{}: {why}", e.id))?;
        let confirmed_in = (entry..exit).find(|&i| r.confirmed[i] == Some(PersonState::InBathroom));
        let lo = c.last_sighting.map_or(entry, |l| l.0).min(entry).saturating_sub(DIAGNOSE_BEFORE);
        let hi = (c.first_gone.map_or(entry, |g| g.0) + DIAGNOSE_AFTER).min(e.frames.len() - 1);
        md += &format!(
            "## {}\n\n- The true entry: frame {entry} (t {:.1} s); the true exit: frame {exit}.\n- S1: the state before the entry {:?}: {}.\n- S2: the first InBathroom or OutOfView from the entry on {}: {}.\n- S3: the last placed track taken for the resident before it {}: {}.\n- `classify_shipped`: {class:?}, by its {}, at frame {}.\n- The care engine's first InBathroom in the stay: {}.\n\n```text\n",
            e.id,
            t[entry],
            c.before_entry,
            if c.s1 { "met" } else { "not met" },
            c.first_gone.map_or("none".to_string(), |(g, s, dt)| format!("frame {g}, {s:?}, {dt:.1} s after the entry")),
            if c.s2 { "met" } else { "not met" },
            c.last_sighting.map_or("none".to_string(), |(k, track, p, dist, pairing)| format!("frame {k}, track #{track} at {}, {dist:.2} m from the zone, last paired {}", fmt(p), match pairing { Some(true) => "with her", Some(false) => "with another person", None => "with no one" })),
            if c.s3 { "met" } else { "not met" },
            if cause == e2::Cause::Start { "start" } else { "end" },
            at.map_or("none".to_string(), |f| f.to_string()),
            confirmed_in.map_or("none".to_string(), |f| format!("frame {f}, {:.1} s after the entry", t[f] - t[entry]))
        );
        for i in lo..=hi {
            let truth: Vec<String> = views[i].truth.iter().map(|q| format!("{}{} {}", q.0, if q.1 { "(R)" } else { "" }, fmt(q.2))).collect();
            let seen: Vec<String> = views[i]
                .seen
                .iter()
                .map(|q| match q.2 {
                    Some(p) => format!("#{}{} {} door {:.2} paired {:?}", q.0, if q.1 { "(R)" } else { "" }, fmt(p), door(p), e2::paired_with(&views[i], q.0)),
                    None => format!("#{}{} unplaced", q.0, if q.1 { "(R)" } else { "" }),
                })
                .collect();
            md += &format!("{i} t {:.1} perceived {:?} confirmed {:?}: truth [{}] seen [{}]\n", t[i], r.states[i], r.confirmed[i], truth.join("; "), seen.join("; "));
        }
        md += "```\n\n";
        body.push(serde_json::json!({
            "visit": e.id, "entry": entry, "exit": exit,
            "s1": c.s1, "beforeEntry": c.before_entry.map(|s| format!("{s:?}")),
            "s2": c.s2, "firstGone": c.first_gone.map(|(g, s, dt)| serde_json::json!({ "frame": g, "state": format!("{s:?}"), "afterEntryS": dt })),
            "s3": c.s3, "lastSighting": c.last_sighting.map(|(k, track, p, dist, pairing)| serde_json::json!({ "frame": k, "track": track, "position": p, "doorDistanceM": dist, "pairedWithResident": pairing })),
            "classifyShipped": { "class": format!("{class:?}"), "cause": format!("{cause:?}"), "frame": at },
            "confirmedInBathroom": confirmed_in,
        }));
    }
    let body = serde_json::json!({ "diagnosis": "post hoc, on a development set (E-F, E2.13); scores nothing and decides nothing", "model": { "M1": shas[1] }, "configuration": "P0", "visits": body });
    write_page(a, &md, &body)
}

/// `--part-e2-f7-grid R1,R2,...`: the builder-commit smoke (`--part-e-smoke
/// --part-e2`). For each reach r, n44_fix_with(H, r) beside P1′ on E2-B, E2-C
/// and E2-D's smoke caches: E.4 (b)'s entry, held and return on E2-B; E.4
/// (c)'s wrong and premature leaves on E2-C and E2-D; the returns r blocks
/// against P1′ (left within the return window by P1′, later or never by r);
/// and the return headroom, r minus the largest tracker first position, from
/// the bathroom door zone, of the resident's first new track after the true
/// exit (first reported within the return window). Measures only: the
/// choice rule is the smoke's frozen note's.
pub(super) fn f7_grid(lab: &Lab, a: &Args) -> Result<(), String> {
    let grid = a.part_e2_f7_grid.clone().unwrap_or_default();
    if !(a.part_e_smoke && a.part_e2) || grid.is_empty() {
        return Err("--part-e2-f7-grid R,...: on Part E2's smoke only (--part-e-smoke --part-e2)".into());
    }
    let h = part_e::stature(a)?;
    let mut configs = vec![vigil_perception::n44_fix(h)];
    configs.extend(grid.iter().map(|&r| vigil_perception::n44_fix_with(h, r)));
    let room = RoomContext::from_layout(&lab.layout, lab.stage.places.standing_at_bed, lab.stage.places.mattress_m);
    let window = (door_leaf::return_window_s() * RATE_HZ).round() as usize;
    let inside = |s: &Option<PersonState>| *s == Some(PersonState::InBathroom);
    // [model][config]: (E-B entry, held, returned of n), (wrong, premature), blocked, largest return first position.
    let mut rows: Vec<Vec<([usize; 4], [usize; 2], usize, f32)>> = vec![vec![([0; 4], [0; 2], 0, 0.0); configs.len()]; a.models.len()];
    for set in [Set::EB, Set::EC, Set::ED] {
        let (base, seed_base) = part_e::episodes(lab, a, set)?;
        for c in leaf_retrain::conditions(set) {
            let r = part_e::checked_run(lab, a, c, &base, seed_base, None, &a.models.iter().collect::<Vec<_>>(), &configs)?;
            for (m, cells) in r.cells.iter().enumerate() {
                for (ci, run) in cells.iter().enumerate() {
                    let row = &mut rows[m][ci];
                    for (k, (e, er)) in r.episodes.iter().zip(&run.episodes).enumerate() {
                        let truth = &er.truth;
                        let Some(en) = truth.iter().position(inside) else { continue };
                        let x = (en..truth.len()).find(|&i| !inside(&truth[i])).unwrap_or(truth.len());
                        if set == Set::EB {
                            let v = door_leaf::visit_of(e, &er.truth, &er.confirmed, &er.seen())?;
                            row.0[0] += usize::from(v.entry);
                            row.0[1] += usize::from(v.held);
                            row.0[2] += usize::from(v.left && v.identity);
                            row.0[3] += 1;
                        } else {
                            let l = leaf_retrain::leaves(e, &er.truth, &er.confirmed, &er.seen())?;
                            row.1[0] += l.wrong;
                            row.1[1] += l.premature;
                        }
                        let left_by = |run: &ConfigRun| (x.max(1)..(x + window + 1).min(run.episodes[k].confirmed.len())).any(|i| inside(&run.episodes[k].confirmed[i - 1]) && !inside(&run.episodes[k].confirmed[i]));
                        row.2 += usize::from(ci > 0 && left_by(&cells[0]) && !left_by(run));
                        // The resident's first new track after the true exit, first reported within the window.
                        let resident = e.frames.iter().flat_map(|f| &f.people).find(|q| q.role == vigil_core::state::Role::Resident).map(|q| q.id.clone());
                        let first_report = |t: u32| er.people.iter().position(|f| f.iter().any(|q| q.track == t));
                        for i in x..(x + window + 1).min(er.people.len()) {
                            let pos: Vec<[f32; 2]> = e.frames[i].people.iter().map(|q| q.position).collect();
                            let at: Vec<Option<[f32; 2]>> = er.people[i].iter().map(|q| q.position).collect();
                            for (ti, j) in door_leaf::frame_pairs(&pos, &at) {
                                let q = &er.people[i][j];
                                if Some(&e.frames[i].people[ti].id) == resident.as_ref() && first_report(q.track) == Some(i) {
                                    if let Some(fp) = q.first_position {
                                        row.3 = row.3.max(room.dist_to_bathroom_door(fp));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    println!("| model | reach | E2-B entry, held, return | E2-C + E2-D wrong, premature | returns blocked against P1′ | largest return first position | return headroom |");
    println!("|---|---|---|---|---|---|---|");
    for (m, row) in rows.iter().enumerate() {
        for (ci, (b, c, blocked, fp)) in row.iter().enumerate() {
            let reach = if ci == 0 { vigil_perception::RETURN_BATHROOM_M } else { grid[ci - 1] };
            let name = if ci == 0 { "P1′".to_string() } else { format!("{reach:.3}") };
            println!("| {} | {name} | {}, {}, {} of {} | {}, {} | {blocked} | {fp:.3} | {:.3} |", a.models[m].display(), b[0], b[1], b[2], b[3], c[0], c[1], reach - fp);
        }
    }
    Ok(())
}

/// Frames this many before a failing leave, and after it, in its dump.
const DUMP_BEFORE: usize = 10;
const DUMP_AFTER: usize = 5;

/// `--part-e2-classify SET`: N-44 cycle 2's diagnosis (the engineering review's ruling
/// of 2026-11-22), on E2-C or E2-D (registered, or the builder-commit smoke
/// with `--part-e-smoke`).
/// - The cache is checked as `--part-e2-score` checks it (`part_e::checked_run`:
///   its pin, its scripts, each kind's first episode rendered again).
/// - Then M1, the shipped model, runs under P0 and the cell, from one inference
///   per frame.
/// - Every leave F3's safety counts against a configuration
///   (`e2::failing_leaves`) is listed: its visit, frame and time, whether it
///   is wrong and premature, and `e2::classify`'s class for a premature exit.
/// - A wrong hand-over at or after the true exit is outside classify's
///   contract. It is listed as such, with the frames around it
///   (`DUMP_BEFORE`, `DUMP_AFTER`), to be classed by hand.
///
/// Diagnosis only: E2's sets decided Part E2, and nothing here selects or
/// scores a fix.
pub(super) fn classify_run(lab: &Lab, a: &Args, set: Set) -> Result<(), String> {
    const MODE: &str = "--part-e2-classify";
    classify_allowed(a.part_e2, set)?;
    own_outputs(a, MODE)?;
    let h = part_e::stature(a)?;
    let part_e::Pinned { models, shas, .. } = part_e::pinned(a, MODE, &[])?;
    let pins = if a.part_e_smoke { None } else { Some(e2::pins()) };
    const NAMES: [&str; 2] = ["P0", "the cell"];
    let configs = [PerceptionConfig::p0(), cell(h)];
    let (base, seed_base) = part_e::episodes(lab, a, set)?;
    let c = leaf_retrain::conditions(set).next().ok_or(format!("{}: no condition", set.name()))?;
    let run = part_e::checked_run(lab, a, c, &base, seed_base, pins.as_deref(), &[&models[1]], &configs)?;
    let mut md = format!(
        "# Part E2: N-44 cycle 2's diagnosis, {} {}\n\nDiagnosis only, not a scoring run. M1 ({}) under P0 and the cell (`n44_fix_with(H, {} m)`), one inference per frame, on {} visits{}. Each leave F3's safety counts (a wrong hand-over or a premature exit), with `e2::classify`'s class for a premature exit; a wrong hand-over at or after the true exit is outside classify's contract and is classed by hand from its frames.\n\n",
        set.name(),
        c.name,
        shas[1],
        vigil_perception::F7_RETURN_BATHROOM_M,
        run.episodes.len(),
        if a.part_e_smoke { " (the builder-commit smoke)" } else { " (registered, its cache matched its pin)" }
    );
    let mut body = serde_json::Map::new();
    for (ci, cname) in NAMES.iter().enumerate() {
        md += &format!("## {cname}\n\n| visit | frame | t (s) | wrong | premature | class |\n|---|---|---|---|---|---|\n");
        let (mut rows, mut dumps) = (Vec::new(), String::new());
        for (e, r) in run.episodes.iter().zip(&run.cells[0][ci].episodes) {
            let (views, _) = views_of(e, r);
            let gap = door_leaf::resident_gaps(e, &r.seen())?;
            for l in e2::failing_leaves(&views, &r.truth, &r.confirmed, &gap).map_err(|why| format!("{}: {why}", e.id))? {
                let class = l.class.map_or_else(|| "outside classify's contract (at or after the true exit)".to_string(), |m| format!("{m:?}"));
                md += &format!("| {} | {} | {:.1} | {} | {} | {class} |\n", e.id, l.frame, e.frames[l.frame].t, l.wrong, l.premature);
                rows.push(serde_json::json!({ "visit": e.id, "frame": l.frame, "t": e.frames[l.frame].t, "wrong": l.wrong, "premature": l.premature, "class": l.class.map(|m| format!("{m:?}")) }));
                dumps += &leave_dump(e, r, l.frame);
            }
        }
        if rows.is_empty() {
            md += "| none | | | | | |\n";
        }
        md += &format!("\n### {cname}: the frames around each leave\n\n```text\n{dumps}```\n\n");
        body.insert(cname.to_string(), serde_json::json!(rows));
    }
    let body = serde_json::json!({ "set": set.name(), "condition": c.name, "smoke": a.part_e_smoke, "model": { "M1": shas[1] }, "configurations": NAMES, "f7ReturnBathroomM": vigil_perception::F7_RETURN_BATHROOM_M, "leaves": body, "frames": run.frames, "framesSha256": run.sha256, "scriptsSha256": run.scripts_sha256 });
    write_page(a, &md, &body)
}

/// `--part-e2-classify`'s sets: Part E2's (`--part-e2`), and only E-C and E-D,
/// the sets F3's safety (E.4 (c)) scores.
fn classify_allowed(part_e2: bool, set: Set) -> Result<(), String> {
    if !part_e2 {
        return Err("--part-e2-classify reads Part E2's sets only: add --part-e2".into());
    }
    if !matches!(set, Set::EC | Set::ED) {
        return Err(format!("--part-e2-classify {}: use E-C or E-D (F3's safety)", set.name()));
    }
    Ok(())
}

/// The frames around a failing leave: per frame its time, the care engine's
/// confirmed state, the true people and the perceived ones (the track, R if
/// taken for the resident, its position, and where the tracker first placed it).
fn leave_dump(e: &Episode, r: &EpisodeRun, leave: usize) -> String {
    let fmt = |p: Option<[f32; 2]>| p.map_or("-".to_string(), |p| format!("({:.2}, {:.2})", p[0], p[1]));
    let mut s = format!("{} leave at frame {leave}:\n", e.id);
    for i in leave.saturating_sub(DUMP_BEFORE)..=(leave + DUMP_AFTER).min(e.frames.len() - 1) {
        let truth: Vec<String> = e.frames[i].people.iter().map(|q| format!("{}{} {}", q.id, if q.role == vigil_core::state::Role::Resident { "(R)" } else { "" }, fmt(Some(q.position)))).collect();
        let seen: Vec<String> = r.people[i].iter().map(|q| format!("#{}{} {} first {}", q.track, if q.resident { "(R)" } else { "" }, fmt(q.position), fmt(q.first_position))).collect();
        s += &format!("  {i} t {:.1} {:?}: truth [{}] seen [{}]\n", e.frames[i].t, r.confirmed[i], truth.join("; "), seen.join("; "));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `--part-e2-score`'s checks on E2's own pins (`checked_run`, the only
    /// place it opens a cache). Each of E2-A to E2-E's conditions finds its pin.
    /// That pin's own frames and hashes pass. Before any inference, the scorer
    /// refuses a cache that differs from it: one frame more, another scripts
    /// sha256 or another frames.u8 sha256. E-F has its pin, which its own row
    /// added (E2.8 step 8, E2.12).
    #[test]
    fn the_scorer_refuses_a_cache_unlike_its_e2_pin() {
        let pins = e2::pins();
        let other = "e".repeat(64);
        for set in Set::VALIDATION {
            for c in leaf_retrain::conditions(set) {
                let p = leaf_retrain::pin(&pins, c).unwrap();
                assert!(part_e::builder_matches_pin(c, p.frames, &p.scripts_sha256, p).is_ok());
                assert!(part_e::builder_matches_pin(c, p.frames + 1, &p.scripts_sha256, p).is_err(), "{} {}: a frame more", set.name(), c.name);
                assert!(part_e::builder_matches_pin(c, p.frames, &other, p).is_err(), "{} {}: other scripts", set.name(), c.name);
                assert!(part_e::frames_match_pin(Path::new("frames.u8"), &p.sha256, p).is_ok());
                assert!(part_e::frames_match_pin(Path::new("frames.u8"), &other, p).is_err(), "{} {}: other frames", set.name(), c.name);
            }
        }
        assert!(pins.iter().any(|p| p.set == "E-F") || e2::pin_for(&pins, "E-F", "as scripted").is_err());
    }

    /// E-F's bar lines (E2.4, and E2.12 for the shipped one): the cell and
    /// the fallback under each model with all three bars gating, and M1 under
    /// P0, the shipped configuration, with (1a) and (2) gating and (1b)
    /// reported. (1a) is against M0 under P0, (1b) against P1′ under the same
    /// model.
    #[test]
    fn e_f_judges_the_shipped_m1_under_p0_with_1b_reported_not_gating() {
        let lines: Vec<(usize, usize, bool)> = EF_LINES.iter().map(|l| (l.model, l.config, l.shipped)).collect();
        assert_eq!(lines, [(0, 2, false), (0, 3, false), (1, 0, true), (1, 2, false), (1, 3, false)]);
        let (shipped, cell) = (EF_LINES[2], EF_LINES[3]);
        assert_eq!((EF_NAMES[shipped.config], EF_NAMES[cell.config]), ("deployed (P0)", "the cell"));
        assert_eq!(shipped.gates(), ["1a", "2"]);
        assert!(EF_LINES.iter().filter(|l| !l.shipped).all(|l| l.gates() == ["1a", "1b", "2"]));
        // Four visits. The deployed configuration (M0 under P0) misses visit 0;
        // P1′ under M1 raises visit 2 late; M1 under P0 misses 0 and 1 and raises 2 late.
        let on = e2::LongStayOutcome::default();
        let missed = e2::LongStayOutcome { missed: true, ..on };
        let late = e2::LongStayOutcome { late: true, delay_s: Some(150.0), ..on };
        let (m0_p0, m1_p1, m1_p0) = ([missed, on, on, on], [on, on, late, on], [missed, missed, late, on]);
        assert_eq!(new_failures(&m1_p0, &m0_p0), [1, 2], "(1a): the visits M0 under P0 catches");
        assert_eq!(new_failures(&m1_p0, &m1_p1), [0, 1], "(1b): the visits P1′ catches");
        // (1b) alone passes the shipped line and fails the cell's; (1a) or an Other fails both.
        assert!(shipped.pass(&[], &[0, 1], 0) && !cell.pass(&[], &[0, 1], 0));
        assert!(!shipped.pass(&[1], &[], 0) && !cell.pass(&[1], &[], 0));
        assert!(!shipped.pass(&[], &[], 1) && !cell.pass(&[], &[], 1));
        assert!(shipped.pass(&[], &[], 0) && cell.pass(&[], &[], 0));
    }

    /// `--part-e2-classify` reads E2-C and E2-D only, and only with `--part-e2`.
    #[test]
    fn the_diagnosis_reads_e2_c_and_e2_d_only() {
        assert!(classify_allowed(true, Set::EC).is_ok() && classify_allowed(true, Set::ED).is_ok());
        for s in [Set::EA, Set::EB, Set::EE, Set::Test] {
            assert!(classify_allowed(true, s).is_err(), "{}", s.name());
        }
        assert!(classify_allowed(false, Set::EC).is_err(), "without --part-e2: Part E's own E-C, refused");
    }
}
