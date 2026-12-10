//! The real-video plan's simulated sets R-NA to R-NF on the product path
//! (docs/results/perception_realvideo_preregistration.md RV.2.3 and S-1;
//! `vigil_perception_lab::rv`), by Part W's code on RV's seeds (`part_w`):
//! - `--rv-render SET` renders one set once into new caches, from a clean
//!   worktree only, writing "rendered at commit C" into each cache's
//!   episodes.txt and its printed pins line. With `--part-e-plan` it builds
//!   the set's plan without rendering and prints each cache's frames count
//!   and scripts.tsv sha256.
//! - `--rv-check SET` (a later commit) compares the cache's scripts with
//!   this build's, checks the frame count, renders the first visit of each
//!   kind again, byte-compares it with the cache, and prints the pins line.
//! - `--rv-score SET[,SET...] --models COMPARATOR,M3[,M1]` is S-1's W.3.2
//!   rows: M3 in M2's place and the comparator in M1's, both under the
//!   comparator's configuration (`--config NAME`, else
//!   `PerceptionConfig::default()`). It refuses every set without its pin
//!   (`rv::RV_PINS`), and checks the pin and the first visit of each kind,
//!   rendered again byte-identical, before any model runs. A third model,
//!   M1 by Part E's pin, is scored beside a comparator that is not M1,
//!   reported only (RV.3).

use super::*;
use vigil_perception_lab::rv::{self, RvSet};
use vigil_perception_lab::wsets::Drawn;

/// A set name for `flag`: R-NA to R-NF, refused otherwise; a set another
/// tool renders is refused with that tool's command (`rv::rendered_elsewhere`).
pub(super) fn parse_set(flag: &str, v: &str) -> Result<RvSet, String> {
    RvSet::named(v).ok_or_else(|| match rv::rendered_elsewhere(v) {
        Some(w) => format!("{flag} {v}: {w}"),
        None => format!("{flag} {v}: use R-NA, R-NB, R-NC, R-ND, R-NE or R-NF"),
    })
}

/// `--rv-score`'s sets: one or more, comma-separated, each once.
pub(super) fn parse_sets(v: &str) -> Result<Vec<RvSet>, String> {
    let sets = v.split(',').map(|s| parse_set("--rv-score", s)).collect::<Result<Vec<_>, _>>()?;
    match sets.iter().enumerate().find(|(i, s)| sets[..*i].contains(s)) {
        Some((_, s)) => Err(format!("--rv-score {v}: {} named twice", s.name())),
        None => Ok(sets),
    }
}

/// `--rv-render SET`: the set's caches, new ones only, never over one, from
/// a clean commit (`part_w::render_caches`). Prints each cache's row for
/// `rv::RV_PINS`, "rendered at commit C".
pub(super) fn render(lab: &Lab, a: &Args, set: RvSet) -> Result<(), String> {
    let line = |r: &part_w::Rendered| format!("| {} | {} | {} | {} | {} |   rendered at commit {}", set.name(), r.cond, r.frames, r.frames_sha256, r.scripts_sha256, r.from);
    part_w::render_caches(lab, a, set.drawn(), "--rv-render", None, &line)
}

/// `--rv-check SET`: every cache of the set against this build, before its
/// pin exists (`part_w::checked_cache` without a pin). Prints each cache's
/// pins line. Runs no model.
pub(super) fn check(lab: &Lab, a: &Args, set: RvSet) -> Result<(), String> {
    let d = set.drawn();
    let (base, seed_base) = part_w::episodes(lab, d)?;
    let (commit, dirty) = checkout();
    for (dir, cond, eps) in part_w::caches(a, d, &base) {
        let (es, sha) = part_w::checked_cache(lab, d, &dir, cond, eps, seed_base, None)?;
        let total = offsets_of(&es.episodes).1;
        let at = format!("checked at commit {commit}{}", if dirty { " with tracked changes" } else { "" });
        println!("| {} | {cond} | {total} | {sha} | {} |   {at}: the first visit of each kind rendered again, byte-identical", set.name(), door_leaf::scripts_sha256(&es.episodes));
    }
    Ok(())
}

/// The models of an `--rv-score` run, by role: the comparator, M3, and M1
/// beside a comparator that is not M1. Refused: fewer than two or more
/// than three; a third that is not Part E's M1 by sha256, or beside M1.
fn roles(a: &Args) -> Result<Vec<(&'static str, PathBuf, String)>, String> {
    let names = ["the comparator", "M3", "M1"];
    if !(2..=3).contains(&a.models.len()) {
        return Err("--rv-score --models COMPARATOR,M3[,M1]: the comparator's INT8, M3's, and M1's beside a comparator that is not M1".into());
    }
    let models: Vec<(&'static str, PathBuf, String)> = a.models.iter().zip(names).map(|(m, n)| (n, m.clone(), file_sha256(m))).collect();
    if let Some((_, path, sha)) = models.get(2) {
        let reg = std::fs::read_to_string(&a.part_e_registration).map_err(|e| format!("{}: {e}", a.part_e_registration.display()))?;
        let m1 = leaf_retrain::model_pins(&reg)?[1].clone();
        if *sha != m1 {
            return Err(format!("--rv-score: the third model {} has sha256 {sha}, not Part E's M1 {m1}", path.display()));
        }
        if models[0].2 == m1 {
            return Err("--rv-score: the comparator is M1, so nothing is scored beside it".into());
        }
    }
    Ok(models)
}

/// `--rv-score SETS --models COMPARATOR,M3[,M1]`: S-1's W.3.2 rows on the
/// named sets, from one inference per frame per model, under one
/// configuration (`run_config`). Refused before anything is read: the
/// models' roles (`roles`), and any set without its pin. Each cache is then
/// checked against its pin and this build's render before any model runs
/// on it. Then W.3.2's bars (`part_w::bars`), M3 against the comparator;
/// with M1 beside, M3 against M1 too, reported only. A bar whose sets are
/// not in the run is listed as not judged.
pub(super) fn score(lab: &Lab, a: &Args, sets: &[RvSet]) -> Result<(), String> {
    const MODE: &str = "--rv-score";
    own_outputs(a, MODE)?;
    let models = roles(a)?;
    let (cname, config) = run_config(a);
    let (_, cdebug) = configs::record(&cname, &config);
    let pins = rv::pins();
    let drawn: Vec<Drawn> = sets.iter().map(|s| s.drawn()).collect();
    let pin = |d: &Drawn, c: &str| RvSet::named(d.name).ok_or(format!("{}: not an RV set", d.name)).and_then(|s| rv::pin_for(&pins, s, c).cloned());
    let paths: Vec<PathBuf> = models.iter().map(|m| m.1.clone()).collect();
    let all = part_w::run_sets(lab, a, &drawn, &pin, &paths, config)?;
    let family: Vec<Drawn> = RvSet::ALL.iter().map(|s| s.drawn()).collect();
    let gate = part_w::bars(&all, &family, 0, 1, ("the comparator", "M3"))?;
    let beside = if models.len() == 3 { Some(part_w::bars(&all, &family, 2, 1, ("M1", "M3"))?) } else { None };
    let judged_pass = gate.verdicts.iter().all(|v| v.1);
    let passes = judged_pass && gate.not_judged.is_empty();
    let names: Vec<&str> = sets.iter().map(|s| s.name()).collect();
    let mut md = format!(
        "# The real-video plan, S-1's W.3.2 rows: M3 against the comparator on {}\n\nOne scoring run (docs/results/perception_realvideo_preregistration.md RV.2.3, RV.3 S-1). {}; both under the configuration `{cname}`: `{cdebug}`. Every cache checked against its pin and its first visit of each kind rendered again before any inference.\n\n",
        names.join(", "),
        models.iter().map(|(n, _, sha)| format!("{n} {sha}")).collect::<Vec<_>>().join(", ")
    );
    md += &format!("| measure | the comparator | M3 |{}\n|---|---|---|{}\n", if beside.is_some() { " M1 (beside) |" } else { "" }, if beside.is_some() { "---|" } else { "" });
    for (k, (name, x, y)) in gate.rows.iter().enumerate() {
        let m1 = beside.as_ref().map_or(String::new(), |b| format!(" {} |", b.rows[k].1));
        md += &format!("| {name} | {x} | {y} |{m1}\n");
    }
    md += "\n## The bars\n\n";
    for (t, ok) in &gate.verdicts {
        md += &format!("- {}: {t}\n", if *ok { "pass" } else { "FAIL" });
    }
    if !gate.not_judged.is_empty() {
        md += &format!("\nNot judged in this run (its sets are not all here): {}.\n", gate.not_judged.join("; "));
    }
    if let Some(b) = &beside {
        md += "\n## M3 against M1, reported beside, not a bar\n\n";
        for (t, ok) in &b.verdicts {
            md += &format!("- {}: {t}\n", if *ok { "holds" } else { "does not hold" });
        }
    }
    md += &format!(
        "\nS-1's W.3.2 rows (the dock ghost is vigil_perception_trace's): {}.\n",
        match (judged_pass, passes) {
            (true, true) => "every bar passes",
            (true, false) => "every bar judged here passes; the rest are not judged by this run",
            _ => "a bar fails: M3 does not pass S-1 (RV.4)",
        }
    );
    let body = serde_json::json!({
        "registration": "docs/results/perception_realvideo_preregistration.md",
        "sets": names,
        "models": models.iter().map(|(n, p, sha)| serde_json::json!({ "role": n, "path": p.display().to_string(), "sha256": sha })).collect::<Vec<_>>(),
        "configuration": { "name": cname, "debug": cdebug },
        "frames": all.iter().map(|r| serde_json::json!({ "set": r.set.name, "condition": r.cond, "sha256": r.sha256 })).collect::<Vec<_>>(),
        "rows": gate.rows.iter().enumerate().map(|(k, (n, x, y))| serde_json::json!({ "measure": n, "comparator": x, "M3": y, "M1": beside.as_ref().map(|b| b.rows[k].1.clone()) })).collect::<Vec<_>>(),
        "verdicts": gate.verdicts.iter().map(|(t, ok)| serde_json::json!({ "bar": t, "pass": ok })).collect::<Vec<_>>(),
        "notJudged": gate.not_judged,
        "besideM1": beside.as_ref().map(|b| b.verdicts.iter().map(|(t, ok)| serde_json::json!({ "bar": t, "holds": ok })).collect::<Vec<_>>()),
        "passes": passes,
    });
    write_page(a, &md, &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Result<Args, String> {
        parse_from(v.iter().map(|s| s.to_string()))
    }

    /// `--config` takes RV.3's names: the name whose constructor is
    /// `PerceptionConfig::default()` gives the default, and no `--config`
    /// runs the default under that name; another name gives its own
    /// configuration, an unknown one is refused, and so is `--config` with
    /// a mode that runs under its own registered configuration.
    #[test]
    fn the_config_flag_gives_rv3s_configurations_and_the_defaults_name_gives_the_default() {
        use vigil_perception_lab::configs;
        let default = configs::default_name().expect("the default has a name");
        let named = args(&["--rv-score", "R-NC", "--models", "c.onnx,m3.onnx", "--config", default]).unwrap();
        assert_eq!(run_config(&named), (default.to_string(), PerceptionConfig::default()));
        let unnamed = args(&["--rv-score", "R-NC", "--models", "c.onnx,m3.onnx"]).unwrap();
        assert_eq!(run_config(&unnamed), run_config(&named));
        let companion = args(&["--models", "a.onnx", "--config", "companion"]).unwrap();
        assert_eq!(run_config(&companion), ("companion".to_string(), configs::by_name("companion").unwrap()));
        assert!(args(&["--models", "a.onnx", "--config", "p0"]).err().unwrap().contains("not a configuration name"));
        for mode in [
            &["--part-w-score"][..],
            &["--part-e5-render", "E-M"][..],
            &["--part-e5-render", "E-M", "--part-e-plan"][..],
            &["--part-e5-check", "E-M"][..],
            &["--part-e5-score"][..],
            &["--c2-render"][..],
            &["--c2-render", "--part-e-plan"][..],
            &["--real", "u"][..],
            &["--validate"][..],
            &["--rv-check", "R-NA"][..],
            &["--prepare-episodes"][..],
        ] {
            let mut v = vec!["--models", "a.onnx,b.onnx", "--config", "cell"];
            v.extend_from_slice(mode);
            assert!(args(&v).err().is_some_and(|e| e.contains(mode[0])), "{mode:?}");
        }
        // N-44's development modes, E5's N-49 and N-64 ones among them, are refused as one family.
        for mode in ["--n44-dev-steps", "--n44-dev-collisions", "--n44-dev-placements", "--n44-dev-replay"] {
            let v = vec!["--models", "a.onnx,b.onnx", "--config", "cell", mode, "E-F"];
            assert!(args(&v).err().is_some_and(|e| e.contains("--n44-dev-*")), "{mode}");
        }
    }

    /// A set another tool renders is refused with that tool's command; an
    /// unknown set, and a set named twice, are refused.
    #[test]
    fn an_rv_set_rendered_elsewhere_is_refused_with_its_tool() {
        assert!(args(&["--rv-render", "R-T"]).err().unwrap().contains("--test-seed-base 28100"));
        assert!(args(&["--rv-render", "R-A"]).err().unwrap().contains("vigil_walker_poses --render rest --scenes 40 --repeat 5 --seed 27700"));
        assert!(args(&["--rv-check", "R-X"]).err().unwrap().contains("use R-NA"));
        assert_eq!(parse_sets("R-NA,R-NB").unwrap(), [RvSet::NA, RvSet::NB]);
        assert!(parse_sets("R-NA,R-NA").unwrap_err().contains("named twice"));
        assert_eq!(args(&["--rv-render", "R-NF", "--part-e-plan"]).unwrap().rv_render, Some(RvSet::NF));
    }

    /// R-NC's visits are W-NC's script (E2-C's builder) at 27300 + k, ids
    /// rnc, and not W-NC's visits: RV's seeds make the set fresh.
    #[test]
    fn rv_sets_are_part_ws_scripts_on_rvs_own_seeds() {
        let lab = Lab::world().unwrap();
        let (r, base) = part_w::episodes(&lab, RvSet::NC.drawn()).unwrap();
        let built = vigil_perception_lab::e2::visits(&lab, vigil_perception_lab::e2::E2Set::C, 27_300).unwrap();
        assert_eq!((r.len(), base, built.len()), (48, 27_300, 48));
        assert!(r.iter().zip(&built).all(|(x, y)| x.id == y.id.replacen("e2c", "rnc", 1) && x.frames.len() == y.frames.len()));
        let (w, _) = part_w::episodes(&lab, vigil_perception_lab::wsets::WSet::NC.drawn()).unwrap();
        let first = |v: &[Episode]| serde_json::to_string(&v[0].frames[..5]).unwrap();
        assert_ne!(first(&r), first(&w), "R-NC is not W-NC");
    }

    /// `--rv-render SET --part-e-plan` builds the plan and renders nothing:
    /// no cache is written.
    #[test]
    fn a_plan_is_built_without_rendering() {
        let data = std::env::temp_dir().join(format!("rv-plan-{}", std::process::id()));
        let a = args(&["--rv-render", "R-NE", "--part-e-plan", "--data", data.to_str().unwrap()]).unwrap();
        render(&Lab::world().unwrap(), &a, RvSet::NE).unwrap();
        assert!(!data.exists(), "nothing written");
    }

    /// The scorer refuses a set without its pin before it reads anything
    /// (`rv::RV_PINS` is empty), and refuses a third model that is not
    /// Part E's M1.
    #[test]
    fn the_score_refuses_a_set_without_its_pin_before_reading_anything() {
        let dir = std::env::temp_dir().join(format!("rv-score-{}", std::process::id()));
        let reg = format!("{}/../../../docs/results/perception_leaf_retrain_preregistration.md", env!("CARGO_MANIFEST_DIR"));
        let base = |models: &str| {
            let v = ["--rv-score", "R-NC,R-NF", "--models", models, "--data", dir.to_str().unwrap(), "--out-md", "rv.md", "--out-json", "rv.json", "--part-e-registration", reg.as_str()];
            args(&v).unwrap()
        };
        let lab = Lab::world().unwrap();
        let a = base("c.onnx,m3.onnx");
        assert_eq!(score(&lab, &a, a.rv_score.as_deref().unwrap()).unwrap_err(), "RV pins nothing for R-NC as scripted: no pin, no scoring");
        let three = base("c.onnx,m3.onnx,m1.onnx");
        assert!(score(&lab, &three, &[RvSet::NC]).unwrap_err().contains("not Part E's M1"));
        assert!(score(&lab, &base("c.onnx"), &[RvSet::NC]).unwrap_err().contains("COMPARATOR,M3"));
        assert!(!dir.exists() && !Path::new("rv.md").exists());
    }
}
