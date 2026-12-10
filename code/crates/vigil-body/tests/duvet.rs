//! The duvet (vigil-body `duvet`) over the real bodies of assets/humans.

use vigil_body::bed::Bed;
use vigil_body::duvet::{self, Drape, GRID_M, LOFT_M, WIDTH_M};
use vigil_body::pose::evaluate;
use vigil_body::rig::{CharacterId, Lod};
use vigil_body::{library, still};
use vigil_contract::{DuvetCover, LyingSide, PersonFrame, Posture};
use vigil_core::state::{PersonState, Role};

/// A bed with its headboard at −x (yaw 0), mattress top 0.55 m.
const BED: Bed = Bed { center: [0.0, 0.0], yaw_rad: 0.0, length_m: 2.05, width_m: 0.95, top_m: 0.55 };

fn sleeper(c: CharacterId, state: PersonState, side: LyingSide) -> PersonFrame {
    let role = if vigil_body::rig::STAFF.contains(&c) { Role::Staff } else { Role::Resident };
    let id = (0..400).map(|i| format!("p{i}")).find(|s| vigil_body::rig::character_for(s, role) == c).unwrap();
    PersonFrame {
        id,
        role,
        // The head toward the headboard: lying, the head points along the yaw.
        position: [0.1, 0.0],
        yaw_rad: std::f32::consts::PI,
        support_height_m: BED.top_m,
        posture: if state == PersonState::SittingInBed { Posture::Sitting } else { Posture::Lying },
        truth_state: state,
        breath_m: 0.0,
        breath_abdomen_m: 0.0,
        lying_side: side,
        duvet: DuvetCover::Auto,
        body: None,
    }
}

fn drape_over(p: &PersonFrame) -> (Drape, vigil_body::Posed<'static>) {
    let body = still(p, 0.0);
    let posed = evaluate(library(), Lod::Lod0, p, &body).unwrap();
    (duvet::drape(library(), &BED, Some((p, &body))).unwrap(), posed)
}

/// The drape's height at the grid node nearest a bed-frame point, if the duvet covers it.
fn height_at(d: &Drape, u: f32, v: f32) -> Option<f32> {
    let (u0, u1) = d.positions.iter().map(|x| BED.local([x[0], x[1]]).0).fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), u| (a.min(u), b.max(u)));
    if u < u0 - GRID_M / 2.0 || u > u1 + GRID_M / 2.0 || v.abs() > WIDTH_M / 2.0 {
        return None;
    }
    let nv = (WIDTH_M / GRID_M).round() as usize + 1;
    let i = ((u - u0) / GRID_M).round() as usize;
    let j = ((v + WIDTH_M / 2.0) / GRID_M).round() as usize;
    d.positions.get(i * nv + j).map(|x| x[2])
}

fn top_edge(d: &Drape) -> f32 {
    d.positions.iter().map(|x| BED.local([x[0], x[1]]).0).fold(f32::INFINITY, f32::min)
}

#[test]
fn the_duvet_covers_a_sleeper_to_the_shoulders_without_touching_the_skin() {
    for c in [CharacterId::ResidentFemale, CharacterId::ResidentMale, CharacterId::ResidentFemale3] {
        for side in [LyingSide::Supine, LyingSide::Left, LyingSide::Right, LyingSide::Prone] {
            let p = sleeper(c, PersonState::LyingInBed, side);
            let (d, posed) = drape_over(&p);
            let k = posed.keypoints();
            let along = |x: [f32; 3]| BED.local([x[0], x[1]]).0;
            let shoulders = along(k[2]).min(along(k[3]));
            let edge = top_edge(&d);
            assert!((edge - shoulders).abs() < 0.08, "{} {side:?}: top edge at {edge:.3}, shoulders at {shoulders:.3}", c.name());
            assert!(along(k[0]) < edge, "{} {side:?}: the head is under the duvet", c.name());
            // Every covered skin point is under the cloth.
            for (i, part) in posed.figure.asset.parts.iter().enumerate() {
                if part.alpha_mask {
                    continue;
                }
                for x in posed.skin_part(i).positions {
                    let (u, v) = BED.local([x[0] as f32, x[1] as f32]);
                    if let Some(h) = height_at(&d, u, v) {
                        assert!(h >= x[2] as f32 + 0.002, "{} {side:?}: skin at {:.3} pokes through the duvet at {h:.3} (u {u:.2}, v {v:.2})", c.name(), x[2]);
                    }
                }
            }
            // It rests on the body: over the trunk it is the loft above the skin, not floating.
            let mid = (along(k[2]) + along(k[8])) / 2.0;
            let top_body = posed
                .figure
                .asset
                .parts
                .iter()
                .enumerate()
                .filter(|(_, p)| !p.alpha_mask)
                .flat_map(|(i, _)| posed.skin_part(i).positions)
                .filter(|x| (BED.local([x[0] as f32, x[1] as f32]).0 - mid).abs() < GRID_M)
                .map(|x| x[2] as f32)
                .fold(f32::NEG_INFINITY, f32::max);
            let top_duvet = d.positions.iter().filter(|x| (BED.local([x[0], x[1]]).0 - mid).abs() < GRID_M).map(|x| x[2]).fold(f32::NEG_INFINITY, f32::max);
            let gap = top_duvet - top_body;
            assert!(gap >= 0.49 * LOFT_M && gap < 2.0 * LOFT_M, "{} {side:?}: duvet {gap:.3} m above the trunk", c.name());
        }
    }
}

#[test]
fn breathing_moves_the_duvet_where_it_rests_on_the_body() {
    let c = CharacterId::ResidentMale;
    // Supine the chest rises by about the excursion; prone the whole body by
    // the support lift (1.0); on a side the upper flank by the lift (about
    // 0.6) plus its own outward motion, which on a side points up (0.5–0.7).
    for (side, lo, hi) in [(LyingSide::Supine, 0.6, 1.15), (LyingSide::Prone, 0.9, 1.15), (LyingSide::Left, 0.8, 1.45)] {
        let p = sleeper(c, PersonState::LyingInBed, side);
        let (d, _) = drape_over(&p);
        let peak = d.fields[0].iter().map(|f| f[2]).fold(f32::NEG_INFINITY, f32::max);
        assert!(peak >= lo && peak <= hi, "{side:?}: the duvet's peak rise per metre of rib cage {peak:.2}, want {lo}..{hi}");
        // Where it lies flat on the mattress well clear of the body (15 cm from
        // where it leaves the mattress, which moves as the body rises), it does
        // not breathe.
        let flat = BED.top_m + LOFT_M;
        let is_flat = |x: &[f32; 3]| (x[2] - flat).abs() < 1e-4;
        let raised: Vec<[f32; 3]> = d.positions.iter().filter(|x| !is_flat(x) && BED.local([x[0], x[1]]).1.abs() < BED.width_m / 2.0).copied().collect();
        let still = d
            .positions
            .iter()
            .zip(&d.fields[0])
            .filter(|(x, _)| is_flat(x) && BED.local([x[0], x[1]]).1.abs() < BED.width_m / 2.0)
            .filter(|(x, _)| raised.iter().all(|r| (r[0] - x[0]).hypot(r[1] - x[1]) > 0.15))
            .map(|(_, f)| f[2].abs())
            .fold(0.0, f32::max);
        assert!(still < 1e-3, "{side:?}: the duvet lying flat on the mattress moves {still:.4} per metre");
        // Linear: the surface at an excursion is the base plus the fields.
        let at = d.at(0.004, 0.003);
        for ((x, y), (fc, fa)) in d.positions.iter().zip(&at).zip(d.fields[0].iter().zip(&d.fields[1])) {
            assert!((y[2] - (x[2] + 0.004 * fc[2] + 0.003 * fa[2])).abs() < 1e-6);
        }
    }
}

#[test]
fn sitting_up_in_bed_folds_it_to_the_hips_and_an_empty_bed_has_it_folded() {
    let p = sleeper(CharacterId::ResidentFemale, PersonState::SittingInBed, LyingSide::Supine);
    assert_eq!(duvet::cover_of(&p), DuvetCover::Hips);
    let (d, posed) = drape_over(&p);
    let k = posed.keypoints();
    let hips = BED.local([k[8][0], k[8][1]]).0.min(BED.local([k[9][0], k[9][1]]).0);
    assert!((top_edge(&d) - hips).abs() < 0.08, "sitting: edge {:.3}, hips {hips:.3}", top_edge(&d));

    let empty = duvet::drape(library(), &BED, None).unwrap();
    let edge = top_edge(&empty);
    assert!((edge - BED.length_m / 2.0).abs() < GRID_M, "empty bed: folded from {edge:.3}");
    let over = empty.positions.iter().filter(|x| BED.local([x[0], x[1]]).1.abs() < BED.width_m / 2.0 - 0.1);
    for x in over {
        assert!((x[2] - (BED.top_m + 2.0 * LOFT_M)).abs() < 1e-4, "empty bed: folded duvet at {:.4}", x[2]);
    }
    assert!(empty.fields.iter().flatten().all(|f| f[2] == 0.0));

    // Off the sleeper: folded at the foot even with someone in bed.
    let mut p = sleeper(CharacterId::ResidentFemale, PersonState::LyingInBed, LyingSide::Supine);
    p.duvet = DuvetCover::Off;
    let (d, _) = drape_over(&p);
    assert!((top_edge(&d) - BED.length_m / 2.0).abs() < GRID_M);
}

#[test]
fn the_drape_is_a_clean_mesh() {
    let p = sleeper(CharacterId::Caregiver, PersonState::LyingInBed, LyingSide::Left);
    let (d, _) = drape_over(&p);
    assert_eq!(d.indices.len() % 3, 0);
    assert!(d.indices.iter().all(|&i| (i as usize) < d.positions.len()));
    for n in &d.normals {
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!((len - 1.0).abs() < 1e-4 && n[2] > 0.0, "normal {n:?}");
    }
    // Triangles face up (counter-clockwise from above), like the normals.
    for t in d.indices.chunks_exact(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| d.positions[i as usize]);
        let cross_z = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        assert!(cross_z > 0.0);
    }
    // Under the budget the scope stated (about 13k triangles per bed).
    assert!(d.indices.len() / 3 < 14_000, "{} triangles", d.indices.len() / 3);
}
