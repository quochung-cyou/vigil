//! Part E3 on the product path (docs/results/perception_part_e3_preregistration.md;
//! `vigil_perception_lab::e3`): `--part-e3-render E-G|E-H` renders one set
//! into a new cache, and `--part-e3-score` is E3's one scoring run: on E-G,
//! E-F's three bar lines for the cell under M1 (part_e2's code), and on E-H,
//! bar (c) by non-inferiority to M0 under P0 (`leaf_retrain::leaves`). Both
//! sets are checked first as E2's scorer checks E-F: the scripts against this
//! commit's builder, the pin (`e3::E3_PINS`), and the first visit of each kind
//! rendered again, byte-identical (E3.6 step 5).

use super::*;
use vigil_core::state::PersonState;
use vigil_perception_lab::e2;
use vigil_perception_lab::e3::{self, E3Set};

/// A set's cache directory under --data.
fn dir(a: &Args, set: E3Set) -> PathBuf {
    a.data.join(set.dir_name())
}

/// A set's visits, the bodies tracked as E2's sets', and their seed base.
fn visits(lab: &Lab, set: E3Set) -> Result<(Vec<Episode>, u64), String> {
    let mut v = e3::visits(lab, set)?;
    track_bodies(&mut v);
    Ok((v, set.seed_base()))
}

/// `--part-e3-render E-G|E-H`: the set into a new cache, never over one, at a
/// commit (refused with tracked changes). With `--part-e-plan` it only lists
/// what it would write, with the scripts.tsv sha256, built without rendering.
pub(super) fn render(lab: &Lab, a: &Args, set: E3Set) -> Result<(), String> {
    let d = dir(a, set);
    let (eps, seed_base) = visits(lab, set)?;
    if a.part_e_plan {
        let (_, total) = offsets_of(&eps);
        println!("{} as scripted: {} visits, {total} frames, {:.2} GB into {}, scripts sha256 {}", set.name(), eps.len(), (total * PX) as f64 / 1e9, d.display(), door_leaf::scripts_sha256(&eps));
        return Ok(());
    }
    refuse_render(std::slice::from_ref(&d), "--part-e3-render", "Part E3 renders into new caches only")?;
    let (total, frames_sha, scripts_sha, commit) = render_new_cache(lab, &d, &eps, seed_base, &format!("Part E3 {}", set.name()))?;
    println!("| {} | as scripted | {total} | {frames_sha} | {scripts_sha} |   rendered at commit {commit}", set.name());
    Ok(())
}

/// One set's cache, checked as E3.6 step 5 has it: the scripts against this
/// commit's builder, the frame count, the pin, and the first visit of each
/// kind rendered again, byte-identical. Refused on any difference, before any
/// model runs.
fn checked_set(lab: &Lab, a: &Args, set: E3Set) -> Result<(EpisodeSet, String), String> {
    let d = dir(a, set);
    let (eps, seed_base) = visits(lab, set)?;
    let (offsets, total) = offsets_of(&eps);
    let scripts = door_leaf::scripts(&eps);
    if std::fs::read_to_string(d.join("scripts.tsv")).ok().as_deref() != Some(scripts.as_str()) {
        return Err(format!("{}: the visit scripts differ from this commit's builder", d.join("scripts.tsv").display()));
    }
    let frames = read(&d.join("frames.u8"))?;
    if frames.len() != total * PX {
        return Err(format!("{}: not {total} frames", d.display()));
    }
    let sha = sha256_hex(&frames);
    let pins = e3::pins();
    e2::check_pin(e3::pin_for(&pins, set)?, total, &sha, &door_leaf::scripts_sha256(&eps))?;
    let es = EpisodeSet { episodes: eps, frames, offsets };
    if let Some((ep, i)) = &check_cache(lab, &es, seed_base)?.first_difference {
        return Err(format!("{}: differs from this commit's render ({ep}, frame {i})", d.display()));
    }
    Ok((es, sha))
}

/// E-G's configurations, in order: M0 under P0 is (1a)'s reference, P1′
/// under M1 (1b)'s, and the cell under M1 the candidate.
const EG_NAMES: [&str; 3] = ["deployed (P0)", "P1′ (n44_fix)", "the cell"];

/// E-H's (wrong hand-overs, premature exits, leaves) under one configuration,
/// counted as E.4 (c) counts them.
fn leaves_of(es: &EpisodeSet, run: &ConfigRun) -> Result<leaf_retrain::Leaves, String> {
    let mut total = leaf_retrain::Leaves::default();
    for (e, r) in es.episodes.iter().zip(&run.episodes) {
        total.add(&leaf_retrain::leaves(e, &r.truth, &r.confirmed, &r.seen())?);
    }
    Ok(total)
}

/// `--part-e3-score`: Part E3's one scoring run, both sets, from one inference
/// per frame per model. Refused before anything is scored: H not pinned, the
/// models other than Part E's two, or either set unlike its pin or its
/// commit's render (`checked_set`). Then E3.3's bars and E3.4's decision.
pub(super) fn score(lab: &Lab, a: &Args) -> Result<(), String> {
    const MODE: &str = "--part-e3-score";
    own_outputs(a, MODE)?;
    let h = part_e::stature(a)?;
    let part_e::Pinned { models, shas, .. } = part_e::pinned(a, MODE, &[])?;
    // Both sets are checked before any model runs on either.
    let (eg, eg_sha) = checked_set(lab, a, E3Set::G)?;
    let (eh, eh_sha) = checked_set(lab, a, E3Set::H)?;
    let long = vigil_care::CareConfig::part_e_registered().long_bathroom_s;
    let outcomes = |es: &EpisodeSet, run: &ConfigRun| -> Result<Vec<e2::LongStayOutcome>, String> {
        es.episodes
            .iter()
            .zip(&run.episodes)
            .map(|(e, r)| {
                let t: Vec<f32> = e.frames.iter().map(|f| f.t).collect();
                let inside: Vec<bool> = r.truth.iter().map(|s| *s == Some(PersonState::InBathroom)).collect();
                e2::long_stay_outcome(&t, &inside, &part_e2::long_stay_frames(r), long).map_err(|why| format!("{}: {why}", e.id))
            })
            .collect()
    };
    // E-G: M0 under P0; M1 under P1′ and under the cell.
    let m0 = run_configs(lab, &models[0], &eg, &[PerceptionConfig::p0()])?;
    let m1 = run_configs(lab, &models[1], &eg, &[vigil_perception::n44_fix(h), part_e2::cell(h)])?;
    let (deployed, p1, cell) = (outcomes(&eg, &m0[0])?, outcomes(&eg, &m1[0])?, outcomes(&eg, &m1[1])?);
    let ids = |ks: &[usize]| -> Vec<String> { ks.iter().map(|&k| eg.episodes[k].id.clone()).collect() };
    let (a1, b1) = (ids(&part_e2::new_failures(&cell, &deployed)), ids(&part_e2::new_failures(&cell, &p1)));
    let mut classes = Vec::new();
    let mut other = 0usize;
    for (k, (x, e)) in cell.iter().zip(&eg.episodes).enumerate() {
        if !x.fails() {
            continue;
        }
        let r = &m1[1].episodes[k];
        let (views, leave) = part_e2::views_of(e, r);
        let entry = r.truth.iter().position(|s| *s == Some(PersonState::InBathroom)).unwrap_or(0);
        let exit = (entry..r.truth.len()).find(|&i| r.truth[i] != Some(PersonState::InBathroom)).unwrap_or(r.truth.len());
        let class = leave.map_or(e2::Mechanism::Other, |l| e2::classify(&views, entry, exit, l));
        other += usize::from(class == e2::Mechanism::Other);
        classes.push(format!("{} ({:?}, first leave at frame {})", e.id, class, leave.map_or("none".into(), |l| l.to_string())));
    }
    let eg_pass = a1.is_empty() && b1.is_empty() && other == 0;
    // E-H: M0 under P0 and the cell under M1, each leave counted as E.4 (c) counts it.
    let h0 = run_configs(lab, &models[0], &eh, &[PerceptionConfig::p0()])?;
    let h1 = run_configs(lab, &models[1], &eh, &[part_e2::cell(h)])?;
    let (shipped_c, cell_c) = (leaves_of(&eh, &h0[0])?, leaves_of(&eh, &h1[0])?);
    let eh_pass = e3::non_inferior((cell_c.wrong, cell_c.premature), (shipped_c.wrong, shipped_c.premature));
    let ships = eg_pass && eh_pass;
    let wil = |k: usize, n: usize| {
        let (lo, hi) = leaf_retrain::wilson(k, n);
        format!("{k} of {n} (95 %: {lo:.3}-{hi:.3})")
    };
    let list = |v: &[String]| if v.is_empty() { "none".to_string() } else { v.join(", ") };
    let n = eg.episodes.len();
    let mut md = format!("# Part E3: the cell under M1 on E-G and E-H\n\nOne scoring run (docs/results/perception_part_e3_preregistration.md). M0 {} and M1 {}; both sets' pins and first visits checked before any inference.\n\n## E-G\n\n{n} visits, deadline {long} s after the true entry; late beyond {} s; early (reported only) before -{} s.\n\n| configuration | missed | late | early | false alerts |\n|---|---|---|---|---|\n", shas[0], shas[1], e2::EF_LATE_AFTER_S, e2::EF_EARLY_BEFORE_S);
    for (name, model, o) in [(EG_NAMES[0], "M0", &deployed), (EG_NAMES[1], "M1", &p1), (EG_NAMES[2], "M1", &cell)] {
        let c = |f: &dyn Fn(&e2::LongStayOutcome) -> bool| o.iter().filter(|x| f(x)).count();
        let falses: usize = o.iter().map(|x| x.false_alerts).sum();
        md += &format!("| {name} under {model} | {} | {} | {} | {falses} |\n", wil(c(&|x| x.missed), n), wil(c(&|x| x.late), n), wil(c(&|x| x.early), n));
    }
    md += &format!(
        "\nThe cell under M1: (1a) new misses against M0 under P0: {}; (1b) against P1′ under M1: {}; (2) every missed or late visit classed: {}. Bars on E-G: {}.\n\n## E-H\n\n{} visits; bar (c) by non-inferiority to M0 under P0 (E3.3); the zero target reported.\n\n| configuration | leaves of InBathroom | wrong hand-overs | premature exits |\n|---|---|---|---|\n| M0 under P0 | {} | {} | {} |\n| the cell under M1 | {} | {} | {} |\n\nBar (c) on E-H: {}.\n\n## The decision (E3.4)\n\n{}\n",
        list(&a1),
        list(&b1),
        if classes.is_empty() { "none".into() } else { classes.join("; ") },
        if eg_pass { "pass" } else { "fail" },
        eh.episodes.len(),
        shipped_c.leaves,
        wil(shipped_c.wrong, shipped_c.leaves),
        wil(shipped_c.premature, shipped_c.leaves),
        cell_c.leaves,
        wil(cell_c.wrong, cell_c.leaves),
        wil(cell_c.premature, cell_c.leaves),
        if eh_pass { "pass" } else { "fail" },
        if ships { "The cell under M1 ships (E3.4)." } else { "Nothing ships; M0 stays under P0 (E3.4)." }
    );
    let body = serde_json::json!({
        "registration": "docs/results/perception_part_e3_preregistration.md",
        "models": { "M0": shas[0], "M1": shas[1] },
        "frames": { "E-G": eg_sha, "E-H": eh_sha },
        "eg": { "1a": a1, "1b": b1, "2": classes, "other": other, "pass": eg_pass },
        "eh": {
            "shipped": { "leaves": shipped_c.leaves, "wrong": shipped_c.wrong, "premature": shipped_c.premature },
            "cell": { "leaves": cell_c.leaves, "wrong": cell_c.wrong, "premature": cell_c.premature },
            "pass": eh_pass,
        },
        "ships": ships,
    });
    write_page(a, &md, &body)
}
