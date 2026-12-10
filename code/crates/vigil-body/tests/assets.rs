//! The pose function on the real assets (assets/humans): rest pose and bind
//! matrices agree, figures stand on their support facing their yaw at their
//! stature, cross-fades conserve weight and walk cycles keep pace.

use vigil_body::library::{default_dir, skeleton_head_error};
use vigil_body::math::{dot, norm, sub};
use vigil_body::pose::evaluate;
use vigil_body::rig::{CharacterId, Lod};
use vigil_body::tracker::{still, PoseTracker};
use vigil_body::{library, Posed};
use vigil_contract::{BodyPose, ClipLayer, PersonFrame, Posture};
use vigil_core::state::{PersonState, Role};

fn person(id: &str, role: Role, state: PersonState, pos: [f32; 2], yaw: f32, support: f32) -> PersonFrame {
    PersonFrame {
        id: id.into(),
        role,
        position: pos,
        yaw_rad: yaw,
        support_height_m: support,
        posture: Posture::Standing,
        truth_state: state,
        breath_m: 0.0,
        breath_abdomen_m: 0.0,
        lying_side: Default::default(),
        duvet: Default::default(),
        body: None,
    }
}

/// All skinned vertices of a posed figure (opaque parts only).
fn vertices(posed: &Posed) -> Vec<[f64; 3]> {
    let mut out = Vec::new();
    for (i, part) in posed.figure.asset.parts.iter().enumerate() {
        if part.alpha_mask {
            continue;
        }
        out.extend(posed.skin_part(i).positions);
    }
    out
}

fn bounds(v: &[[f64; 3]]) -> ([f64; 3], [f64; 3]) {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in v {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

#[test]
fn every_character_carries_the_shared_rig() {
    // skeleton.json describes the one rig at a reference size: every bone it
    // names is in every file; joint positions differ with each stature.
    for c in CharacterId::ALL {
        let err = skeleton_head_error(&default_dir(), &library().figure(c, Lod::Lod0).asset).unwrap();
        assert!(err < 0.15, "{}: skeleton.json heads off by {err} m", c.name());
    }
}

#[test]
fn bind_pose_reproduces_the_mesh() {
    // With every node at its rest transform, skinning returns the file's
    // vertices (the inverse bind matrices invert the rest pose).
    let lib = library();
    for c in CharacterId::ALL {
        let fig = lib.figure(c, Lod::Lod0);
        let rest = vigil_body::library::rest_world(&fig.asset);
        let mut worst = 0.0f32;
        for (part_i, part) in fig.asset.parts.iter().enumerate() {
            for v in (0..part.positions.len()).step_by(7) {
                let w = vigil_body::pose::normalized_weights(part.weights[v]);
                let mut m = [0.0f32; 16];
                for k in 0..4 {
                    let j = part.joints[v][k] as usize;
                    let s = vigil_body::math::mul(&rest[fig.asset.joints[j]], &fig.asset.inverse_bind[j]);
                    vigil_body::math::add_scaled(&mut m, &s, w[k]);
                }
                let x = vigil_body::math::transform_point(&m, part.positions[v]);
                worst = worst.max(norm(sub(x, part.positions[v])));
            }
            let _ = part_i;
        }
        assert!(worst < 2e-3, "{}: bind pose moves vertices by {worst} m", c.name());
    }
}

#[test]
fn standing_figures_stand_on_the_floor_at_their_height_facing_their_yaw() {
    let lib = library();
    for c in CharacterId::ALL {
        let role = if c.is_staff() { Role::Staff } else { Role::Resident };
        let mut p = person("", role, PersonState::Standing, [1.0, 2.0], 0.7, 0.0);
        // Find an id that maps to the character under test.
        p.id = (0..2000).map(|i| format!("r{i}")).find(|s| vigil_body::rig::character_for(s, role) == c).unwrap();
        let body = still(&p, 0.0);
        assert_eq!(body.character, c.name());
        let posed = evaluate(lib, Lod::Lod0, &p, &body).unwrap();
        let (lo, hi) = bounds(&vertices(&posed));
        // The person's stature (published percentiles for the character's age and sex).
        let height = vigil_body::stature::stature_of(&p.id, c) as f64;
        assert!((body.scale as f64 - height / lib.figure(c, Lod::Lod0).height_m as f64).abs() < 1e-6);
        assert!(lo[2].abs() < 0.02, "{}: lowest point {} m", c.name(), lo[2]);
        // The stature is measured upright; Standing stoops slightly.
        assert!(hi[2] > 0.95 * height && hi[2] < 1.01 * height, "{}: top {} m vs {height}", c.name(), hi[2]);
        // The pelvis is over the position; the toes point along the yaw.
        let pelvis = posed.bone_head("pelvis").unwrap();
        assert!(((pelvis[0] - 1.0).powi(2) + (pelvis[1] - 2.0).powi(2)).sqrt() < 0.08, "pelvis {pelvis:?}");
        let toe = posed.bone_tail("ball_l").unwrap();
        let heel = posed.bone_head("foot_l").unwrap();
        let fwd = sub(toe, heel);
        let facing = [0.7f32.cos(), 0.7f32.sin(), 0.0];
        assert!(dot(fwd, facing) / norm(fwd) > 0.8, "{}: feet point {fwd:?}", c.name());
        // Keypoints in a standing order: head over neck over hips over knees over ankles.
        let k = posed.keypoints();
        assert!(k[0][2] > k[1][2] && k[1][2] > k[8][2] && k[8][2] > k[10][2] && k[10][2] > k[12][2], "{k:?}");
        // Left is the person's left: with yaw θ, left = (−sin θ, cos θ).
        let left = [-(0.7f32.sin()), 0.7f32.cos(), 0.0];
        assert!(dot(sub(k[2], k[3]), left) > 0.2, "left shoulder is not on the left");
    }
}

#[test]
fn lying_and_sitting_rest_on_their_support() {
    let lib = library();
    let id = (0..2000).map(|i| format!("r{i}")).find(|s| vigil_body::rig::character_for(s, Role::Resident) == CharacterId::ResidentMale).unwrap();
    // Lying in bed: lowest point on the mattress, head toward the yaw (+x).
    let p = person(&id, Role::Resident, PersonState::LyingInBed, [0.0, 0.0], 0.0, 0.55);
    let posed = evaluate(lib, Lod::Lod0, &p, &still(&p, 0.0)).unwrap();
    let (lo, hi) = bounds(&vertices(&posed));
    assert!((lo[2] - 0.55).abs() < 0.02, "lying: lowest {}", lo[2]);
    assert!(hi[2] - 0.55 < 0.40, "lying: {} m tall", hi[2] - 0.55);
    let k = posed.keypoints();
    assert!(k[0][0] > k[12][0] + 1.0, "lying: head not toward +x: head {:?} ankle {:?}", k[0], k[12]);
}

#[test]
fn seated_feet_rest_on_the_floor() {
    // On the 0.55 m bed edge (vigil-world apartment) and a 0.46 m chair, every
    // character's hips are on the seat and the soles on the floor.
    let lib = library();
    for c in CharacterId::ALL {
        let role = if c.is_staff() { Role::Staff } else { Role::Resident };
        let id = (0..2000).map(|i| format!("r{i}")).find(|s| vigil_body::rig::character_for(s, role) == c).unwrap();
        for (state, seat) in [(PersonState::SittingOnBedEdge, 0.55), (PersonState::SittingInChair, 0.46)] {
            let p = person(&id, role, state, [0.0, 0.0], 0.0, seat);
            let body = still(&p, 0.0);
            assert!(!body.overrides.is_empty(), "{}: no leg IK", c.name());
            let posed = evaluate(lib, Lod::Lod0, &p, &body).unwrap();
            let k = posed.keypoints();
            let hip_z = (k[8][2] + k[9][2]) / 2.0;
            assert!(hip_z > seat && hip_z < seat + 0.20, "{} {state:?}: hips at {hip_z}", c.name());
            let (lo, _) = bounds(&vertices(&posed));
            assert!(lo[2].abs() < 0.03, "{} {state:?}: lowest point {} m above the floor", c.name(), lo[2]);
        }
    }
}

#[test]
fn hands_hold_the_walker_grips() {
    let lib = library();
    let p = person("r1", Role::Resident, PersonState::WalkingWithAid, [0.0, 0.0], 0.0, 0.0);
    // Grips 0.18 m ahead of the pelvis, 0.26 m to each side, 0.85 m up.
    let grips = [[0.18, 0.26, 0.85], [0.18, -0.26, 0.85]];
    let body = vigil_body::still_contacts(&p, 0.3, &vigil_body::Contacts { grips: Some(grips) });
    let posed = evaluate(lib, Lod::Lod0, &p, &body).unwrap();
    for (i, s) in ["l", "r"].into_iter().enumerate() {
        let knuckle = posed.bone_head(&format!("middle_01_{s}")).unwrap();
        let wrist = posed.bone_head(&format!("hand_{s}")).unwrap();
        let mid = [(knuckle[0] + wrist[0]) / 2.0, (knuckle[1] + wrist[1]) / 2.0, (knuckle[2] + wrist[2]) / 2.0];
        let d = norm(sub(mid, grips[i]));
        assert!(d < 0.06, "{s} hand {d} m from its grip (wrist {wrist:?}, knuckle {knuckle:?})");
    }
}

#[test]
fn cross_fade_conserves_weight_and_settles() {
    let mut tr = PoseTracker::new();
    let mut people = vec![person("r1", Role::Resident, PersonState::Standing, [0.0, 0.0], 0.0, 0.0)];
    tr.track(0.0, &mut people);
    people[0].truth_state = PersonState::Walking;
    let mut t = 0.0;
    for _ in 0..10 {
        t += 0.05;
        people[0].position[0] += 0.03;
        tr.track(t, &mut people);
        let b = people[0].body.as_ref().unwrap();
        let sum: f32 = b.layers.iter().map(|l| l.weight).sum();
        assert!((sum - 1.0).abs() < 1e-4, "weights sum to {sum} at {t}: {b:?}");
    }
    let b = people[0].body.as_ref().unwrap();
    assert_eq!(b.layers.len(), 1, "{b:?}");
    assert_eq!(b.layers[0].clip, "Walking");
}

#[test]
fn walk_cycle_keeps_pace_with_the_ground() {
    // Walking at the clip's natural speed advances the cycle in real time.
    let lib = library();
    let id = "r1";
    let c = vigil_body::rig::character_for(id, Role::Resident);
    let natural = lib.figure(c, Lod::Lod0).natural_speed["Walking"];
    let mut tr = PoseTracker::new();
    let mut people = vec![person(id, Role::Resident, PersonState::Walking, [0.0, 0.0], 0.0, 0.0)];
    let dt = 0.02;
    let mut times = Vec::new();
    for i in 0..300 {
        people[0].position[0] = natural * (i as f32 * dt);
        tr.track(i as f32 * dt, &mut people);
        times.push(people[0].body.as_ref().unwrap().layers[0].time_s);
    }
    // After the speed has settled (5 time constants), the clip time advances
    // by dt per step (recorded times are not wrapped).
    let adv: f32 = (250..299).map(|i| times[i + 1] - times[i]).sum::<f32>() / 49.0;
    assert!((adv - dt).abs() < 0.001, "advance per step {adv} vs {dt}");
}

#[test]
fn bodies_serialise_compactly() {
    let b = BodyPose {
        character: "resident_male".into(),
        yaw_rad: 1.25,
        layers: vec![ClipLayer {
            clip: "Walking".into(),
            time_s: 0.6,
            weight: 1.0,
        }],
        overrides: vec![],
        breath_chest_m: 0.004,
        breath_abdomen_m: 0.003,
        scale: 0.97,
    };
    let s = serde_json::to_string(&b).unwrap();
    assert!(!s.contains("overrides"), "{s}");
    assert!(s.len() < 170, "{} bytes: {s}", s.len());
}

#[test]
fn statures_follow_the_published_percentiles() {
    // Many residents: heights spread over the tabulated 5th..95th of their
    // age and sex (NCHS Vital Health Stat 3(46) Tables 9 and 11), drawn on the
    // figure (the StandingUpright top is within 3 % of the stature).
    let lib = library();
    let mut tops = Vec::new();
    for i in 0..40 {
        let id = format!("resident-{i}");
        let c = vigil_body::rig::character_for(&id, Role::Resident);
        let t = vigil_body::stature::table(c);
        let h = vigil_body::stature::stature_of(&id, c);
        assert!(h >= t[0] / 100.0 - 1e-6 && h <= t[8] / 100.0 + 1e-6, "{id}: {h}");
        let p = person(&id, Role::Resident, PersonState::Standing, [0.0, 0.0], 0.0, 0.0);
        let mut body = still(&p, 0.0);
        body.layers[0].clip = "StandingUpright".into();
        let posed = evaluate(lib, Lod::Lod0, &p, &body).unwrap();
        let (_, hi) = bounds(&vertices(&posed));
        assert!((hi[2] / h as f64 - 1.0).abs() < 0.03, "{id}: top {} vs stature {h}", hi[2]);
        tops.push(hi[2]);
    }
    let max = tops.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let min = tops.iter().cloned().fold(f64::INFINITY, f64::min);
    assert!(max - min > 0.10, "statures barely vary: {} m", max - min);
}

/// Skinned body-mesh positions for a standing person facing +x, breathing `chest`, `abdomen` (m).
fn breathing_body(c: CharacterId, chest: f32, abdomen: f32) -> (Vec<[f64; 3]>, Vec<[f64; 3]>, [vigil_body::math::Vec3; 14]) {
    let lib = library();
    let role = if matches!(c, CharacterId::Caregiver) { Role::Staff } else { Role::Resident };
    let id = (0..400).map(|i| format!("r{i}")).find(|s| vigil_body::rig::character_for(s, role) == c).unwrap();
    let p = person(&id, role, PersonState::Standing, [0.0, 0.0], 0.0, 0.0);
    let mut body = still(&p, 0.0);
    body.breath_chest_m = chest;
    body.breath_abdomen_m = abdomen;
    let posed = evaluate(lib, Lod::Lod0, &p, &body).unwrap();
    let base = posed.figure.asset.parts.iter().position(|q| q.mesh == "base").unwrap();
    let s = posed.skin_part(base);
    (s.positions, s.normals, posed.keypoints())
}

/// Where each body-mesh vertex lies around the trunk, as the breathing field
/// measures it: the forward component c of its horizontal direction from
/// the trunk's middle (1 front, 0 flank, −1 back; bind pose).
fn around_the_trunk(c: CharacterId) -> Vec<f32> {
    let asset = &library().figure(c, Lod::Lod0).asset;
    let base = asset.parts.iter().find(|q| q.mesh == "base").unwrap();
    vigil_body::breath::raw_field(asset, base).iter().map(|(dir, _)| dir[2]).collect()
}

#[test]
fn breathing_moves_the_front_of_the_torso_by_the_excursion() {
    for c in [CharacterId::ResidentFemale, CharacterId::ResidentMale, CharacterId::Caregiver] {
        let (rest, normals, k) = breathing_body(c, 0.0, 0.0);
        let hips_z = (k[8][2] + k[9][2]) as f64 / 2.0;
        let shoulders_z = (k[2][2] + k[3][2]) as f64 / 2.0;
        for (which, chest, abdomen) in [("rib cage", 0.005f32, 0.0f32), ("abdomen", 0.0, 0.005)] {
            let (moved, _, _) = breathing_body(c, chest, abdomen);
            let d: Vec<f64> = rest.iter().zip(&moved).map(|(a, b)| ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt()).collect();
            let (i, &peak) = d.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
            // The region's peak moves by the excursion, outward (the figure faces +x).
            assert!((peak - 0.005).abs() < 2e-4, "{} {which}: peak displacement {peak}", c.name());
            assert!(moved[i][0] > rest[i][0] && normals[i][0] > 0.0, "{} {which}: peak not on the front", c.name());
            // Between the hips and the shoulders: the torso.
            assert!(rest[i][2] > hips_z - 0.05 && rest[i][2] < shoulders_z + 0.05, "{} {which}: peak at z {}", c.name(), rest[i][2]);
            // The back does not move: past the flank's fade (c < −BACK_FADE around the
            // trunk), under 2 % of the excursion. Normals do not mark the back here:
            // skin behind the flank can face sideways and still be the back's edge.
            let around = around_the_trunk(c);
            for (j, &cj) in around.iter().enumerate() {
                if cj < -vigil_body::breath::BACK_FADE {
                    assert!(d[j] < 1e-4, "{} {which}: back vertex {j} (c {cj}) moved {} at {:?} normal {:?} (neck {:?}, hips z {hips_z})", c.name(), d[j], rest[j], normals[j], k[1]);
                }
            }
        }
        // The rib cage peaks above the abdomen.
        let (chest_only, _, _) = breathing_body(c, 0.005, 0.0);
        let (abd_only, _, _) = breathing_body(c, 0.0, 0.005);
        let peak_z = |m: &[[f64; 3]]| {
            let (i, _) = rest.iter().zip(m).map(|(a, b)| (b[0] - a[0]).abs()).enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            rest[i][2]
        };
        assert!(peak_z(&chest_only) > peak_z(&abd_only) + 0.08, "{}: rib cage not above the abdomen", c.name());
    }
}

#[test]
fn breathing_is_linear_in_both_excursions() {
    // Skinned positions are affine in the excursions: x(c, a) = x0 + c·dx_c + a·dx_a.
    let c = CharacterId::ResidentMale;
    let (x0, _, _) = breathing_body(c, 0.0, 0.0);
    let (xc, _, _) = breathing_body(c, 0.004, 0.0);
    let (xa, _, _) = breathing_body(c, 0.0, 0.003);
    let (xb, _, _) = breathing_body(c, 0.008, -0.006);
    for v in 0..x0.len() {
        for k in 0..3 {
            let want = x0[v][k] + 2.0 * (xc[v][k] - x0[v][k]) - 2.0 * (xa[v][k] - x0[v][k]);
            assert!((xb[v][k] - want).abs() < 2e-6, "vertex {v}: {} vs {want}", xb[v][k]);
        }
    }
}

#[test]
fn facets_cover_the_skinned_surface() {
    let lib = library();
    let p = person("r1", Role::Resident, PersonState::LyingInBed, [1.0, 2.0], 0.3, 0.55);
    let posed = evaluate(lib, Lod::Lod0, &p, &still(&p, 0.0)).unwrap();
    let mut area = 0.0;
    let mut tris = 0;
    for i in 0..posed.figure.asset.parts.len() {
        let s = posed.skin_part(i);
        assert_eq!(s.surface, posed.figure.surfaces[i]);
        for f in s.facets() {
            assert!(f.area >= 0.0);
            if f.area > 1e-12 {
                assert!((norm([f.normal[0] as f32, f.normal[1] as f32, f.normal[2] as f32]) - 1.0).abs() < 1e-4);
            }
            area += f.area;
            tris += 1;
        }
    }
    assert_eq!(tris, posed.figure.asset.triangles());
    // A body with its clothes: well above the bare skin's ≈ 1.6 m² and below 6 m².
    assert!(area > 1.5 && area < 6.0, "{area} m²");
}

/// The breathing targets ship as glTF sparse accessors (implicit zeros, only
/// the moving vertices stored) and read back exactly: every file of every
/// character and level of detail, through the same reader the library uses.
#[test]
fn breathing_targets_are_sparse_and_read_back_exactly() {
    use vigil_body::rig::Lod;
    let dir = default_dir();
    let (mut stored, mut total) = (0u64, 0u64);
    for c in CharacterId::ALL {
        for lod in [Lod::Lod0, Lod::Lod1, Lod::Lod2] {
            let file = lod.file(c);
            let bytes = std::fs::read(dir.join(&file)).unwrap();
            let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
            let doc: serde_json::Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
            let mut targets = 0;
            for mesh in doc["meshes"].as_array().unwrap() {
                for prim in mesh["primitives"].as_array().unwrap() {
                    for t in prim["targets"].as_array().into_iter().flatten() {
                        let a = &doc["accessors"][t["POSITION"].as_u64().unwrap() as usize];
                        targets += 1;
                        assert!(a.get("bufferView").is_none(), "{file}: a dense breathing target {a}");
                        assert!(t.get("NORMAL").is_none(), "{file}: a NORMAL delta nothing reads");
                        let n = a["count"].as_u64().unwrap();
                        let s = a["sparse"]["count"].as_u64().unwrap_or(0);
                        assert!(s < n, "{file}: every vertex stored ({s} of {n})");
                        stored += s;
                        total += n;
                    }
                }
            }
            assert!(targets > 0, "{file}: no breathing targets");
            let ch = vigil_body::asset::Character::load(&dir.join(&file)).unwrap();
            let err = vigil_body::breath::target_error(&ch).unwrap();
            assert!(err <= 1e-6, "{file}: sparse targets read back {err} m off the field");
            // Taking them off and writing them again gives the same file.
            let bare = vigil_body::breath::strip_targets(&bytes).unwrap();
            assert!(bare.len() < bytes.len(), "{file}: nothing stripped");
            assert!(vigil_body::asset::Character::from_glb(&bare).unwrap().parts.iter().all(|p| p.morphs.is_empty()));
            assert!(vigil_body::breath::add_targets(&bare).unwrap() == bytes, "{file}: strip and add is not the identity");
        }
    }
    eprintln!("breathing targets: {stored} of {total} vertex deltas stored ({:.0}%)", 100.0 * stored as f64 / total as f64);
}

#[test]
fn the_rib_cage_widens_at_the_flanks() {
    // Standing: on the flank line (c ≈ 0 around the trunk) the rib cage's
    // surface moves outward by K_LAT of the front's motion; the abdomen's
    // does not. (Selected by the field's own around-the-trunk coordinate:
    // a sideways normal also sits on the front-to-flank slope, where the
    // motion's sideways part peaks at about 0.7 of the front's.)
    for c in [CharacterId::ResidentFemale, CharacterId::ResidentMale, CharacterId::Caregiver] {
        let (rest, _, _) = breathing_body(c, 0.0, 0.0);
        let (chest, _, _) = breathing_body(c, 0.005, 0.0);
        let (abd, _, _) = breathing_body(c, 0.0, 0.005);
        let around = around_the_trunk(c);
        let lateral = |m: &[[f64; 3]]| -> f64 {
            rest.iter()
                .zip(m)
                .zip(&around)
                .filter(|(_, cj)| cj.abs() < 0.05)
                .map(|((a, b), _)| ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt())
                .fold(0.0, f64::max)
        };
        let flank = lateral(&chest);
        let want = vigil_body::breath::K_LAT as f64 * 0.005;
        assert!(flank > 0.8 * want && flank < 1.2 * want, "{}: flank moves {flank} m, want ≈ {want}", c.name());
        assert!(lateral(&abd) < 0.1 * want, "{}: the abdomen moves the flank {} m", c.name(), lateral(&abd));
    }
}

#[test]
fn side_lying_sleepers_rest_on_their_side_with_hips_and_knees_bent() {
    use vigil_contract::LyingSide;
    let lib = library();
    for (side, clip) in [(LyingSide::Left, "LyingLeft"), (LyingSide::Right, "LyingRight")] {
        for c in [CharacterId::ResidentFemale, CharacterId::ResidentMale] {
            let id = (0..400).map(|i| format!("r{i}")).find(|s| vigil_body::rig::character_for(s, Role::Resident) == c).unwrap();
            // In bed at 0.55 m, the head toward +x (yaw 0).
            let mut p = person(&id, Role::Resident, PersonState::LyingInBed, [0.0, 0.0], 0.0, 0.55);
            p.lying_side = side;
            let body = still(&p, 0.0);
            assert_eq!(body.layers[0].clip, clip);
            let posed = evaluate(lib, Lod::Lod0, &p, &body).unwrap();
            let (lo, hi) = bounds(&vertices(&posed));
            assert!((lo[2] - 0.55).abs() < 0.02, "{} {clip}: lowest point {} above the floor", c.name(), lo[2]);
            // On its side: the body is narrow side to side, so it stands tall off the mattress.
            assert!(hi[2] - 0.55 > 0.30 && hi[2] - 0.55 < 0.60, "{} {clip}: {} m tall off the mattress", c.name(), hi[2] - 0.55);
            let k = posed.keypoints();
            // The lower shoulder is the side lain on (yaw 0: the person's left is +y).
            let (left, right) = (k[2], k[3]);
            let lower_is_left = left[2] < right[2];
            assert_eq!(lower_is_left, side == LyingSide::Left, "{} {clip}: shoulders L {left:?} R {right:?}", c.name());
            assert!((left[2] - right[2]).abs() > 0.20, "{} {clip}: shoulders not stacked: {left:?} {right:?}", c.name());
            // Head toward +x, the long axis level.
            let pelvis = posed.bone_head("pelvis").unwrap();
            assert!(k[0][0] > pelvis[0] + 0.4, "{} {clip}: head {:?} pelvis {pelvis:?}", c.name(), k[0]);
            assert!((k[0][2] - pelvis[2]).abs() < 0.15, "{} {clip}: axis not level", c.name());
            // Hips and knees flexed: the knees ahead of the hip line (+y or −y = the front), the ankles behind the knees.
            for (hip, knee, ankle) in [(k[8], k[10], k[12]), (k[9], k[11], k[13])] {
                let thigh = vigil_body::math::norm(sub(knee, hip));
                // The knee is well off the hip-head line (flexed), not straight down the body.
                let along = (knee[0] - hip[0]) / thigh;
                assert!(along > -0.95, "{} {clip}: hip not flexed ({along})", c.name());
                let shank = vigil_body::math::norm(sub(ankle, knee));
                assert!(vigil_body::math::norm(sub(ankle, hip)) < thigh + shank - 0.05, "{} {clip}: knee not bent", c.name());
            }
        }
    }
}

/// Every in-bed posture rests on the mattress the way a body does, judged by
/// what touches it (the lowest skin point of each body region above the
/// lowest point of the whole body; bounds [D]). The figure is rigid and the
/// mattress is not: a real mattress lets the heavy pelvis sink deeper than
/// the shoulder, calves or heels, so a rigid figure resting on those shows
/// some daylight under its trunk (the supine clip on its calves and heels,
/// a broad-shouldered man on his side). The bounds allow that, ≤ 7 cm, and
/// catch what no mattress explains: a limb through it (the trunk then hangs
/// 15 cm or more above the lowest point) or a body propped on a hand.
/// - all: the trunk ≤ 7 cm;
/// - on a side: it rests on its lower side (the lowest point is the lower
///   arm, the trunk, the lower leg or the lower ankle, a classic side-lying
///   pressure point, within 1 cm), not on the upper hand; the lower leg
///   ≤ 7 cm and its foot ≤ 8 cm, the upper knee on the lower leg (within a
///   knee's breadth, 15 cm, of the lower leg's lowest point) and the upper
///   hand on the mattress, ≤ 2 cm (each body's arm reaches it: the "reach"
///   pose op rests the hand's lowest skin 5 mm above the support);
/// - prone: both hands ≤ 5 cm and both feet ≤ 8 cm (toes on the mattress).
#[test]
fn every_lying_clip_rests_on_the_mattress() {
    use vigil_contract::LyingSide;
    let lib = library();
    for side in [LyingSide::Supine, LyingSide::Left, LyingSide::Right, LyingSide::Prone] {
        for c in CharacterId::ALL {
            let role = if vigil_body::rig::STAFF.contains(&c) { Role::Staff } else { Role::Resident };
            let id = (0..400).map(|i| format!("p{i}")).find(|s| vigil_body::rig::character_for(s, role) == c).unwrap();
            let mut p = person(&id, role, PersonState::LyingInBed, [0.0, 0.0], 0.0, 0.55);
            p.lying_side = side;
            let body = still(&p, 0.0);
            let posed = evaluate(lib, Lod::Lod0, &p, &body).unwrap();
            let low = posed.lowest_by_region();
            let floor = low.values().copied().fold(f32::INFINITY, f32::min);
            let h = |region: &str| low[region] - floor;
            let clip = &body.layers[0].clip;
            let at = |region: &str, max: f32| {
                assert!(h(region) <= max, "{} {clip}: {region} rests {:.3} m above the mattress (max {max}): {low:?}", c.name(), h(region));
            };
            at("trunk", 0.07);
            match side {
                LyingSide::Left | LyingSide::Right => {
                    let (down, up) = if side == LyingSide::Left { ("l", "r") } else { ("r", "l") };
                    let lower_side = [format!("arm_{down}"), "trunk".to_string(), format!("leg_{down}"), format!("foot_{down}")];
                    let rest = lower_side.iter().map(|r| h(r)).fold(f32::INFINITY, f32::min);
                    assert!(rest <= 0.01, "{} {clip}: propped on something else, its lower side {rest:.3} m up: {low:?}", c.name());
                    at(&format!("leg_{down}"), 0.07);
                    at(&format!("foot_{down}"), 0.08);
                    at(&format!("hand_{up}"), 0.02);
                    let knee_gap = h(&format!("leg_{up}")) - h(&format!("leg_{down}"));
                    assert!(knee_gap <= 0.15, "{} {clip}: the upper leg floats {knee_gap:.3} m above the lower: {low:?}", c.name());
                }
                LyingSide::Prone => {
                    for s in ["l", "r"] {
                        at(&format!("hand_{s}"), 0.05);
                        at(&format!("foot_{s}"), 0.08);
                    }
                }
                LyingSide::Supine => {}
            }
        }
    }
}

/// Breathing never presses a lying body's resting skin into the support:
/// the figure rises by its clip's support lift (`breath::support_lift`,
/// applied in `pose::evaluate`), so the radar, the camera and the web see
/// the free surface move. Prone the back rises by about the excursion, on a
/// side by about the flank's share, supine (the still back resting) not at
/// all, standing not at all; and the posed surface stays linear in the
/// two excursions.
#[test]
fn breathing_lifts_a_body_off_the_support_it_cannot_press_into() {
    use vigil_contract::LyingSide;
    let lib = library();
    let (c_m, a_m) = (0.006f32, 0.004f32);
    for c in CharacterId::ALL {
        let role = if vigil_body::rig::STAFF.contains(&c) { Role::Staff } else { Role::Resident };
        let id = (0..400).map(|i| format!("p{i}")).find(|s| vigil_body::rig::character_for(s, role) == c).unwrap();
        for (side, lo, hi) in [
            (Some(LyingSide::Prone), 0.6, 1.05),
            (Some(LyingSide::Left), 0.3, 0.8),
            (Some(LyingSide::Right), 0.3, 0.8),
            (Some(LyingSide::Supine), 0.0, 0.05),
            (None, 0.0, 1e-6),
        ] {
            let mut p = match side {
                Some(_) => person(&id, role, PersonState::LyingInBed, [0.0, 0.0], 0.0, 0.55),
                None => person(&id, role, PersonState::Standing, [0.0, 0.0], 0.0, 0.0),
            };
            p.lying_side = side.unwrap_or_default();
            let at = |chest: f32, abd: f32| {
                let mut body = still(&p, 0.0);
                body.breath_chest_m = chest;
                body.breath_abdomen_m = abd;
                let posed = evaluate(lib, Lod::Lod0, &p, &body).unwrap();
                (vertices(&posed), posed.keypoints(), body.layers[0].clip.clone())
            };
            let (rest, k0, clip) = at(0.0, 0.0);
            let (both, _, _) = at(c_m, a_m);
            let (chest_only, kc, _) = at(c_m, 0.0);
            let (abd_only, _, _) = at(0.0, a_m);
            // The head is far from the breathing field: its rise is the rib cage's lift.
            let lift = (kc[0][2] - k0[0][2]) as f64;
            let share = lift / f64::from(c_m);
            assert!(share >= lo && share <= hi, "{} {clip}: rib cage lift {lift:.5} m = {share:.2} of the excursion, want {lo}..{hi}", c.name());
            // Nothing sinks below where the body rested.
            let (rest_lo, _) = bounds(&rest);
            let (both_lo, _) = bounds(&both);
            assert!(both_lo[2] >= rest_lo[2] - 1e-4, "{} {clip}: breathing presses the body {:.5} m into the support", c.name(), rest_lo[2] - both_lo[2]);
            // Linear: x(c, a) = x0 + (x(c,0) − x0) + (x(0,a) − x0).
            let worst = rest
                .iter()
                .zip(&both)
                .zip(chest_only.iter().zip(&abd_only))
                .map(|((x0, x), (xc, xa))| (0..3).map(|i| (x[i] - (xc[i] + xa[i] - x0[i])).abs()).fold(0.0, f64::max))
                .fold(0.0, f64::max);
            assert!(worst < 2e-6, "{} {clip}: not linear in the excursions ({worst} m)", c.name());
        }
    }
}

#[test]
fn prone_and_supine_pick_their_clips() {
    use vigil_contract::LyingSide;
    let mut p = person("r1", Role::Resident, PersonState::LyingInBed, [0.0, 0.0], 0.0, 0.55);
    assert_eq!(vigil_body::rig::clip_for_person(&p), "LyingInBed");
    p.lying_side = LyingSide::Prone;
    assert_eq!(vigil_body::rig::clip_for_person(&p), "LyingProne");
    // Outside bed the side is not read.
    p.truth_state = PersonState::Standing;
    assert_eq!(vigil_body::rig::clip_for_person(&p), "Standing");
}
