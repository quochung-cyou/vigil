//! The G development sets' render (`vigil_perception_lab::g`; the G development plan's P.1, its Amendment 1's
//! A1.3): `--g-render` renders G-F's 256 visits and G-N's 96 once, each into a new cache, from a clean checkout
//! of a commit, and prints their pins lines. With `--part-e-plan` it prints what it would write, the scripts'
//! sha256, every visit the builders refuse and each cell's kneel record (`g::kneel_record`), without rendering.
//! It runs no model.

use super::*;
use vigil_perception_lab::g::{self, GSet};

/// Visits rendered between two progress lines.
const CHUNK_VISITS: usize = 16;

/// A set's visits, the bodies tracked as E-F's (`track_bodies`): as rendered, and as the development tool
/// replays them (`n44_dev::dev_conds`).
pub(super) fn visits(lab: &Lab, set: GSet) -> Result<Vec<Episode>, String> {
    let mut eps = set.visits(lab)?;
    track_bodies(&mut eps);
    Ok(eps)
}

/// The `--part-e-plan` report of one set: its line if every visit builds; each refusal; each cell's kneel
/// record, least / median / greatest over the visits built, and how its visits were built (their walks, those
/// routed round something, and the draws given up, by cause; Amendment 2, A2.4).
fn plan(lab: &Lab, a: &Args, set: GSet) -> Result<usize, String> {
    let held = vigil_perception_lab::sampler::held_out_layout(&lab.layout)?;
    let mut built = Vec::new();
    let mut refused = Vec::new();
    let mut how: BTreeMap<usize, Vec<vigil_perception_lab::episodes::Draws>> = BTreeMap::new();
    for k in 0..set.len() {
        match set.visit_draws(lab, &held, k) {
            Ok((e, d)) => {
                how.entry(g::slot(k, set.cells()).1).or_default().push(d);
                built.push((k, e));
            }
            Err(why) => refused.push((k, why)),
        }
    }
    let mut eps: Vec<Episode> = built.iter().map(|(_, e)| e.clone()).collect();
    track_bodies(&mut eps);
    let (_, total) = offsets_of(&eps);
    if refused.is_empty() {
        println!("{} as scripted: {} visits, {total} frames, {:.2} GB into {}, scripts sha256 {}", set.name(), eps.len(), (total * PX) as f64 / 1e9, a.data.join(set.dir_name()).display(), door_leaf::scripts_sha256(&eps));
    } else {
        println!("{}: {} of {} visits refused, {total} frames in the {} built, scripts sha256 of those {}", set.name(), refused.len(), set.len(), eps.len(), door_leaf::scripts_sha256(&eps));
        for (_, why) in &refused {
            println!("  refused {why}");
        }
    }
    let ks: Vec<usize> = refused.iter().map(|(k, _)| *k).collect();
    let (holds, lines) = g::freeze_rule(set, &ks);
    println!("  freeze rule (every cell keeps {} of {}, no resident loses more than a tenth): {}", g::CELL_MIN_KEPT, set.len() / set.cells(), if holds { "holds" } else { "FAILS" });
    println!("  refused as listed (g::GSet::refused, {:?}): {}", set.refused(), if ks == set.refused() { "yes" } else { "NO" });
    for l in lines {
        println!("    {l}");
    }
    let mut by: BTreeMap<usize, Vec<g::KneelRecord>> = BTreeMap::new();
    for ((k, _), e) in built.iter().zip(&eps) {
        let (_, c, _) = g::slot(*k, set.cells());
        by.entry(c).or_default().push(g::kneel_record(e).ok_or(format!("{}: no carer kneels", e.id))?);
    }
    let fmt = |xs: Vec<f32>| g::spread(&xs).map(|[a, m, b]| format!("{a:.2} / {m:.2} / {b:.2}")).unwrap_or_default();
    for (c, r) in by {
        let of = |f: fn(&g::KneelRecord) -> f32| fmt(r.iter().map(f).collect());
        let under = |f: fn(&g::KneelRecord) -> f32| r.iter().filter(|x| f(x) < vigil_perception_lab::episodes::BODY_CLEAR_M).count();
        println!(
            "  {} {} ({} visits, {} with the walker): wrists to her shoulders {} m; angle off her axis {}°; turn off facing her {}°; bodies apart before the kneel {} m ({} under), kneeling {} m ({} under), after {} m ({} under); keypoints to the walker while kneeling {} m ({} within its margin); in the walker's margin as rendered, the carer on {} frames ({} visits), she on {} frames ({} visits)",
            set.name(),
            set.cell_name(c),
            r.len(),
            r.iter().filter(|x| x.with_aid).count(),
            of(|x| x.reach_m),
            of(|x| x.angle_deg),
            of(|x| x.turn_deg),
            of(|x| x.before_m),
            under(|x| x.before_m),
            of(|x| x.kneel_m),
            under(|x| x.kneel_m),
            of(|x| x.after_m),
            under(|x| x.after_m),
            of(|x| x.walker_gap_m),
            r.iter().filter(|x| x.walker_gap_m < vigil_perception_lab::episodes::WALKER_MARGIN_M).count(),
            r.iter().map(|x| x.carer_in_walker).sum::<usize>(),
            r.iter().filter(|x| x.carer_in_walker > 0).count(),
            r.iter().map(|x| x.her_in_walker).sum::<usize>(),
            r.iter().filter(|x| x.her_in_walker > 0).count()
        );
        let d = &how[&c];
        let mut misses = vigil_perception_lab::episodes::Misses::default();
        d.iter().for_each(|x| misses.add(&x.misses));
        println!(
            "    built: {} walks, {} routed round something through a waypoint (on {} visits), {} with the carer following her single file; {} draws given up ({} visits redrawn), with no route {}: {}",
            d.iter().map(|x| x.walks).sum::<usize>(),
            d.iter().map(|x| x.routed).sum::<usize>(),
            d.iter().filter(|x| x.routed > 0).count(),
            d.iter().map(|x| x.followed).sum::<usize>(),
            misses.total(),
            d.iter().filter(|x| x.draws > 1).count(),
            misses.no_route.values().sum::<usize>(),
            misses.line()
        );
    }
    Ok(total)
}

/// `--g-render`: G-F into the new cache `--data`/`g::GF_DIR`, then G-N into `--data`/`g::GN_DIR`, never over
/// one, at a commit with no tracked changes ("rendered from commit C"). A progress line goes to stderr every
/// `CHUNK_VISITS` visits; each frame is its episode's camera's (seeded `seed_base` × 20 + k), as one
/// `render_frames` call over the set renders it.
pub(super) fn render(lab: &Lab, a: &Args) -> Result<(), String> {
    if a.part_e_plan {
        println!(
            "kneel records (least / median / greatest over each cell's visits, the rendered pose's keypoints; a record, not a gate): the reach on the floor plan; the angle off her axis in her still pose, as drawn; the bodies apart in space (episodes::bodies_clear_m), each with how many visits come under episodes::BODY_CLEAR_M ({} m); the keypoints' gap to the walker's footprint on the floor plan, and the frames within episodes::WALKER_MARGIN_M ({} m) of it",
            vigil_perception_lab::episodes::BODY_CLEAR_M,
            vigil_perception_lab::episodes::WALKER_MARGIN_M
        );
        let mut all = 0;
        for set in GSet::ALL {
            all += plan(lab, a, set)?;
        }
        println!("both: {all} frames, {:.2} GB", (all * PX) as f64 / 1e9);
        return Ok(());
    }
    let (commit, dirty) = checkout();
    if dirty {
        return Err("--g-render renders at a commit, and this checkout has tracked changes".into());
    }
    for set in GSet::ALL {
        let d = a.data.join(set.dir_name());
        if d.exists() {
            return Err(format!("{}: exists; {} renders into a new cache only", d.display(), set.name()));
        }
    }
    let sets = GSet::ALL.map(|s| visits(lab, s).map(|eps| (s, eps)));
    let from = format!("commit {commit}");
    for got in sets {
        let (set, eps) = got?;
        let (_, total) = offsets_of(&eps);
        let started = std::time::Instant::now();
        eprintln!("{}: rendering {} visits, {total} frames from {from} (load average {})", set.name(), eps.len(), load_average());
        let mut frames = Vec::with_capacity(total * PX);
        for chunk in (0..eps.len()).collect::<Vec<_>>().chunks(CHUNK_VISITS) {
            frames.extend(render_frames(lab, &eps, chunk, set.seed_base())?);
            eprintln!("{}: {} of {} visits, {} of {total} frames, {:.0} s (load average {})", set.name(), chunk[chunk.len() - 1] + 1, eps.len(), frames.len() / PX, started.elapsed().as_secs_f64(), load_average());
        }
        let line = format!("{} episodes, {total} frames, seeds from {}, the G development set {}, rendered from {from}\n", eps.len(), set.seed_base(), set.name());
        part_e4::write_cache(&a.data.join(set.dir_name()), &eps, &line, &frames)?;
        println!("| {} | as scripted | {total} | {} | {} |   rendered from {from}", set.name(), sha256_hex(&frames), door_leaf::scripts_sha256(&eps));
    }
    Ok(())
}
