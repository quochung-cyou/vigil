//! The C2 development set's render (`vigil_perception_lab::c2`; the C2 development plan's P.2):
//! `--c2-render` renders C2-F's 192 visits once into a new cache, from a clean checkout of a commit, and
//! prints its pins line. With `--part-e-plan` it prints what it would write and the scripts' sha256,
//! without rendering. It runs no model.

use super::*;
use vigil_perception_lab::c2;

/// C2-F's visits, the bodies tracked as E-F's (`part_e2::ef_visits`).
fn visits(lab: &Lab) -> Result<Vec<Episode>, String> {
    let mut v = c2::visits(lab)?;
    track_bodies(&mut v);
    Ok(v)
}

/// `--c2-render`: C2-F into the new cache `--data`/`c2::C2_DIR`, never over one, at a commit with no
/// tracked changes ("rendered from commit C").
pub(super) fn render(lab: &Lab, a: &Args) -> Result<(), String> {
    let d = a.data.join(c2::C2_DIR);
    let eps = visits(lab)?;
    let (_, total) = offsets_of(&eps);
    let scripts_sha = door_leaf::scripts_sha256(&eps);
    if a.part_e_plan {
        println!("{} as scripted: {} visits, {total} frames, {:.2} GB into {}, scripts sha256 {scripts_sha}", c2::C2_NAME, eps.len(), (total * PX) as f64 / 1e9, d.display());
        return Ok(());
    }
    let (commit, dirty) = checkout();
    if dirty {
        return Err("--c2-render renders at a commit, and this checkout has tracked changes".into());
    }
    if d.exists() {
        return Err(format!("{}: exists; C2-F renders into a new cache only", d.display()));
    }
    let from = format!("commit {commit}");
    eprintln!("{}: rendering {} visits, {total} frames from {from} (load average {})", c2::C2_NAME, eps.len(), load_average());
    let frames = render_frames(lab, &eps, &(0..eps.len()).collect::<Vec<_>>(), c2::C2_SEED_BASE)?;
    let line = format!("{} episodes, {total} frames, seeds from {}, the C2 development set {}, rendered from {from}\n", eps.len(), c2::C2_SEED_BASE, c2::C2_NAME);
    part_e4::write_cache(&d, &eps, &line, &frames)?;
    println!("| {} | as scripted | {total} | {} | {scripts_sha} |   rendered from {from}", c2::C2_NAME, sha256_hex(&frames));
    Ok(())
}
