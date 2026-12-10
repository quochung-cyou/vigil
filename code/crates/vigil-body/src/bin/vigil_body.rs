//! vigil_body: inspect and check the human assets and the pose function.
//!
//!   vigil_body describe <file.glb>     nodes, skin, parts, materials, clips
//!   vigil_body clips                   every clip of every character: extent, joint heights
//!   vigil_body fixture --out <f.json> [--check]   poses + skinned vertices for the website test
//!   vigil_body compare <a.glb> <b.glb> [--tol M]  one character in two files (build output vs packed): worst skinned vertex distance
//!   vigil_body breath --dir <assets/humans> [--check]   write (or check) the breathing morph targets
//!   vigil_body joints <file.glb> <clip>   one file, one clip (first key): main joints in the
//!                                          clip's own frame, height above its support (no manifest)
use std::path::PathBuf;

/// The joints `joints` prints, trunk first.
const JOINTS: [&str; 17] = [
    "pelvis", "spine_03", "neck_01", "head", "upperarm_l", "upperarm_r", "lowerarm_l", "lowerarm_r", "hand_l", "hand_r",
    "thigh_l", "thigh_r", "calf_l", "calf_r", "foot_l", "foot_r", "ball_l",
];

/// Joint heads of one clip of one file. The build places every clip's lowest
/// point on the support (glTF y = 0), so `up` is the height above the floor or
/// mattress; `fwd` and `side` are the glTF z and x of the figure's own frame.
fn joints(path: &PathBuf, clip: &str) -> Result<(), Box<dyn std::error::Error>> {
    let c = Character::load(path)?;
    let i = *c.clip_by_name.get(clip).ok_or_else(|| format!("{}: no clip {clip}", path.display()))?;
    let (t0, _) = vigil_body::clip::key_span(&c.clips[i]);
    let local = vigil_body::clip::mix(&c, &[vigil_body::clip::Layer { clip: i, time: t0, weight: 1.0 }]);
    let mut world: Vec<math::Mat4> = Vec::with_capacity(c.nodes.len());
    for (k, n) in c.nodes.iter().enumerate() {
        let m = math::compose(local.t[k], local.r[k], local.s[k]);
        world.push(match n.parent {
            Some(p) => math::mul(&world[p], &m),
            None => m,
        });
    }
    println!("{} {clip}: joint heads, m (glTF frame: up = y)", path.display());
    println!("  {:<12} {:>7} {:>7} {:>7}", "joint", "side x", "up y", "fwd z");
    for name in JOINTS {
        let k = c.node(name).ok_or_else(|| format!("{}: no joint {name}", path.display()))?;
        let t = math::translation(&world[k]);
        println!("  {:<12} {:>7.3} {:>7.3} {:>7.3}", name, t[0], t[1], t[2]);
    }
    // What the clip rests on: the lowest skin point of each body region.
    let skin: Vec<math::Mat4> = c.joints.iter().zip(&c.inverse_bind).map(|(&j, ibm)| math::mul(&world[j], ibm)).collect();
    println!("  lowest skin point by region, m above the support:");
    for (region, y) in vigil_body::pose::lowest_by_region(&c, &skin, 1) {
        println!("  {region:<12} {y:>7.3}");
    }
    Ok(())
}
use vigil_body::asset::Character;
use vigil_body::math;

fn describe(path: &PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    let c = Character::load(path)?;
    println!("{}: {} nodes, {} joints, {} parts, {} triangles, {} clips", path.display(), c.nodes.len(), c.joints.len(), c.parts.len(), c.triangles(), c.clips.len());
    for (i, n) in c.nodes.iter().enumerate() {
        if c.joints.contains(&i) && n.parent.map(|p| c.joints.contains(&p)).unwrap_or(false) {
            continue;
        }
        println!("  node {i} {:?} parent {:?} t {:?} r {:?} s {:?}", n.name, n.parent, n.t, n.r, n.s);
    }
    for p in &c.parts {
        println!("  part mesh {:?} material {:?} mask {} verts {} tris {}", p.mesh, p.material, p.alpha_mask, p.positions.len(), p.triangles());
    }
    for clip in &c.clips {
        let props: std::collections::BTreeSet<String> = clip.channels.iter().map(|ch| format!("{:?}/{:?}", ch.property, ch.interpolation)).collect();
        let nodes: std::collections::BTreeSet<&str> = clip.channels.iter().filter(|ch| ch.property != vigil_body::asset::Property::Rotation).map(|ch| c.nodes[ch.node].name.as_str()).collect();
        println!("  clip {:?} {:.3} s, {} channels {:?}; non-rotation on {} nodes", clip.name, clip.duration, clip.channels.len(), props, nodes.len());
        let mut spans: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for ch in &clip.channels {
            let key = format!("{:?} {} keys {:.3}..{:.3} s", ch.interpolation, ch.times.len(), ch.times.first().unwrap_or(&0.0), ch.times.last().unwrap_or(&0.0));
            *spans.entry(key).or_default() += 1;
        }
        for (k, n) in spans {
            println!("      {n:3} channels: {k}");
        }
        // Channels whose first and last keys differ (a clip that moves).
        let moving: Vec<String> = clip
            .channels
            .iter()
            .filter(|ch| {
                let w = ch.width();
                let n = ch.times.len();
                n > 1 && ch.values[..w].iter().zip(&ch.values[(n - 1) * w..n * w]).any(|(a, b)| (a - b).abs() > 1e-4)
            })
            .map(|ch| format!("{}.{:?}", c.nodes[ch.node].name, ch.property))
            .collect();
        println!("      first key != last key on {} channels: {:?}", moving.len(), &moving[..moving.len().min(8)]);
    }
    let ibm0 = c.inverse_bind[0];
    println!("  ibm[0] translation {:?}", math::translation(&ibm0));
    Ok(())
}

/// Every clip of every character in its still pose on a support at z = 0:
/// the figure's extent and its joints' heights (what the clips put where).
fn clips() -> Result<(), Box<dyn std::error::Error>> {
    use vigil_body::rig::{CharacterId, Lod, CLIPS};
    use vigil_contract::{BodyPose, ClipLayer, PersonFrame, Posture};
    let lib = vigil_body::library();
    for c in CharacterId::ALL {
        let fig = lib.figure(c, Lod::Lod0);
        println!("{} (manifest height {:.3} m)", c.name(), fig.height_m);
        println!("  {:<17} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7}", "clip", "zmin", "zmax", "zmax+h", "xmin", "xmax", "hips", "ankles", "head");
        for clip in CLIPS {
            let p = PersonFrame {
                id: "x".into(),
                role: vigil_core::state::Role::Resident,
                position: [0.0, 0.0],
                yaw_rad: 0.0,
                support_height_m: 0.0,
                posture: Posture::Standing,
                truth_state: vigil_core::state::PersonState::Standing,
                breath_m: 0.0,
                breath_abdomen_m: 0.0,
                lying_side: Default::default(),
                duvet: Default::default(),
                body: None,
            };
            let (lo_t, _) = vigil_body::clip::key_span(fig.asset.clip(clip).ok_or("clip")?);
            let body = BodyPose {
                character: c.name().into(),
                yaw_rad: 0.0,
                layers: vec![ClipLayer { clip: clip.into(), time_s: lo_t, weight: 1.0 }],
                overrides: vec![],
                breath_chest_m: 0.0,
                breath_abdomen_m: 0.0,
                scale: 1.0,
            };
            let posed = vigil_body::evaluate(lib, Lod::Lod0, &p, &body)?;
            let mut lo = [f64::INFINITY; 3];
            let mut hi = [f64::NEG_INFINITY; 3];
            let mut hi_all = f64::NEG_INFINITY;
            for (i, part) in fig.asset.parts.iter().enumerate() {
                for v in posed.skin_part(i).positions {
                    hi_all = hi_all.max(v[2]);
                    if part.alpha_mask {
                        continue;
                    }
                    for k in 0..3 {
                        lo[k] = lo[k].min(v[k]);
                        hi[k] = hi[k].max(v[k]);
                    }
                }
            }
            let k = posed.keypoints();
            println!(
                "  {:<17} {:>7.3} {:>7.3} {:>7.3} {:>7.3} {:>7.3} {:>7.3} {:>7.3} {:>7.3}",
                clip, lo[2], hi[2], hi_all, lo[0], hi[0], (k[8][2] + k[9][2]) / 2.0, (k[12][2] + k[13][2]) / 2.0, k[0][2]
            );
        }
    }
    Ok(())
}

/// Poses for the website's cross-check (web/src/scene/people/human/bodyPose.test.ts):
/// every character in each kind of pose (still clips, seated IK, a walk past
/// one cycle, walker IK, a cross-fade), with vigil-body's skinned positions of
/// sampled body vertices and the keypoints, all in the simulator frame.
fn fixture_json() -> Result<String, Box<dyn std::error::Error>> {
    use serde_json::json;
    use vigil_body::rig::{CharacterId, Lod};
    use vigil_contract::{BodyPose, ClipLayer, PersonFrame, Posture};
    use vigil_core::state::{PersonState, Role};
    let lib = vigil_body::library();
    let mut entries = Vec::new();
    for c in CharacterId::ALL {
        let role = if c.is_staff() { Role::Staff } else { Role::Resident };
        let id = (0..100).map(|i| format!("r{i}")).find(|s| vigil_body::rig::character_for(s, role) == c).ok_or("no id")?;
        let frame = |state: PersonState, pos: [f32; 2], yaw: f32, support: f32, breath: f32| PersonFrame {
            id: id.clone(),
            role,
            position: pos,
            yaw_rad: yaw,
            support_height_m: support,
            posture: Posture::Standing,
            truth_state: state,
            breath_m: breath,
            breath_abdomen_m: 0.6 * breath,
            lying_side: Default::default(),
            duvet: Default::default(),
            body: None,
        };
        let grips = vigil_body::Contacts { grips: Some([[1.18, 0.26, 0.85], [1.18, -0.26, 0.85]]) };
        let mut cases: Vec<(&str, PersonFrame, BodyPose)> = Vec::new();
        let p = frame(PersonState::Standing, [1.2, -0.4], 0.7, 0.0, 0.004);
        cases.push(("standing", p.clone(), vigil_body::still(&p, 0.0)));
        let p = frame(PersonState::SittingOnBedEdge, [0.5, 1.0], -1.2, 0.55, 0.0);
        cases.push(("bed edge (leg IK)", p.clone(), vigil_body::still(&p, 0.0)));
        let p = frame(PersonState::LyingInBed, [2.0, 1.5], 2.0, 0.55, 0.006);
        cases.push(("lying in bed", p.clone(), vigil_body::still(&p, 0.0)));
        let mut p = frame(PersonState::LyingInBed, [2.0, 1.5], 2.0, 0.55, 0.004);
        p.lying_side = vigil_contract::LyingSide::Left;
        cases.push(("asleep on the left side", p.clone(), vigil_body::still(&p, 0.0)));
        let mut p = frame(PersonState::LyingInBed, [2.0, 1.5], 2.0, 0.55, 0.005);
        p.lying_side = vigil_contract::LyingSide::Prone;
        // Breathing prone: the support lift raises the figure (breath::support_lift).
        cases.push(("asleep prone, breathing", p.clone(), vigil_body::still(&p, 0.0)));
        let p = frame(PersonState::LyingOnFloor, [2.5, 0.5], -2.6, 0.0, 0.0);
        cases.push(("on the floor", p.clone(), vigil_body::still(&p, 0.0)));
        let p = frame(PersonState::Walking, [0.3, 0.2], 1.1, 0.0, 0.0);
        let mut b = vigil_body::still(&p, 0.0);
        b.layers[0].time_s += 3.7; // past one cycle: recorded times are unwrapped
        cases.push(("walking, 3.7 s in", p.clone(), b));
        let p = frame(PersonState::WalkingWithAid, [1.0, 0.0], 0.0, 0.0, 0.0);
        cases.push(("walker (arm IK)", p.clone(), vigil_body::still_contacts(&p, 0.4, &grips)));
        let p = frame(PersonState::Standing, [0.0, 0.0], 0.3, 0.0, 0.0);
        let stand = vigil_body::rig::clip_for(PersonState::Standing, role);
        let walk = vigil_body::rig::clip_for(PersonState::Walking, role);
        let b = BodyPose {
            character: c.name().into(),
            yaw_rad: 0.3,
            layers: vec![
                ClipLayer { clip: stand.into(), time_s: 0.0, weight: 0.6 },
                ClipLayer { clip: walk.into(), time_s: 0.45, weight: 0.4 },
            ],
            overrides: vec![],
            breath_chest_m: 0.0,
            breath_abdomen_m: 0.0,
            scale: vigil_body::tracker::stature_scale(lib, c, &id),
        };
        cases.push(("cross-fade", p, b));
        // Breathing, exaggerated here only so a missing deformation on either
        // side cannot hide below the 1 mm tolerance.
        let p = frame(PersonState::LyingInBed, [1.0, 1.0], 0.4, 0.55, 0.0);
        let mut b = vigil_body::still(&p, 0.0);
        b.breath_chest_m = 0.03;
        b.breath_abdomen_m = 0.02;
        cases.push(("breathing (chest 3 cm, abdomen 2 cm)", p, b));
        for (name, mut p, body) in cases {
            let posed = vigil_body::evaluate(lib, Lod::Lod0, &p, &body)?;
            let part = posed.figure.asset.parts.iter().position(|q| q.mesh == "base").ok_or("no base part")?;
            let n = posed.figure.asset.parts[part].positions.len();
            let step = (n / 48).max(1);
            let mut idx: Vec<usize> = (0..n).step_by(step).collect();
            // And the vertices breathing moves most.
            let base_part = &posed.figure.asset.parts[part];
            let moved = |v: usize| {
                [vigil_body::breath::CHEST, vigil_body::breath::ABDOMEN].iter().map(|t| base_part.morph(t).map_or(0.0, |d| vigil_body::math::norm(d[v]))).sum::<f32>()
            };
            let mut by_motion: Vec<usize> = (0..n).collect();
            by_motion.sort_by(|a, b| moved(*b).total_cmp(&moved(*a)));
            idx.extend(by_motion.into_iter().take(16));
            let verts: Vec<[f32; 3]> = idx.iter().map(|&v| posed.vertex(part, v)).collect();
            let r6 = |x: f32| (x * 1e6).round() / 1e6;
            // In bed: the duvet over them on a bed around them (the head toward the
            // headboard at the bed's local −x), sampled at grid nodes.
            let duvet = if matches!(p.truth_state, PersonState::LyingInBed | PersonState::SittingInBed) {
                let (s, c) = p.yaw_rad.sin_cos();
                let length = 2.05f32;
                // The pelvis 0.85 m from the head end.
                // The head points along the yaw, toward the bed head, so the bed centre
                // is (length/2 − 0.85) m from the pelvis toward the feet (against the yaw).
                let back = length / 2.0 - 0.85;
                let center = [p.position[0] - c * back, p.position[1] - s * back];
                let bed = vigil_body::duvet::Bed { center, yaw_rad: p.yaw_rad + std::f32::consts::PI, length_m: length, width_m: 0.95, top_m: p.support_height_m };
                let d = vigil_body::duvet::drape(lib, &bed, Some((&p, &body))).ok_or("duvet")?;
                let total = d.positions.len();
                let mut nodes: Vec<usize> = (0..total).step_by((total / 200).max(1)).collect();
                let mut by_field: Vec<usize> = (0..total).collect();
                by_field.sort_by(|a, b| d.fields[0][*b][2].abs().total_cmp(&d.fields[0][*a][2].abs()));
                nodes.extend(by_field.into_iter().take(24));
                Some(json!({
                    "bed": {"center": bed.center.map(r6), "yawRad": r6(bed.yaw_rad), "lengthM": bed.length_m, "widthM": bed.width_m, "topM": bed.top_m},
                    "cover": format!("{:?}", vigil_body::duvet::cover_of(&p)),
                    "u0": r6(d.u0), "nu": d.nu, "nv": d.nv,
                    "nodes": nodes,
                    "heights": nodes.iter().map(|&i| r6(d.positions[i][2])).collect::<Vec<_>>(),
                    "fieldChest": nodes.iter().map(|&i| r6(d.fields[0][i][2])).collect::<Vec<_>>(),
                    "fieldAbdomen": nodes.iter().map(|&i| r6(d.fields[1][i][2])).collect::<Vec<_>>(),
                }))
            } else {
                None
            };
            p.body = Some(body);
            let mut entry = json!({
                "case": name,
                "character": c.name(),
                "person": p,
                "baseVertexCount": n,
                "vertexIndices": idx,
                "vertices": verts.iter().map(|v| v.map(r6)).collect::<Vec<_>>(),
                "keypoints": posed.keypoints().iter().map(|v| v.map(r6)).collect::<Vec<_>>(),
            });
            if let Some(d) = duvet {
                entry["duvet"] = d;
            }
            entries.push(entry);
        }
    }
    let doc = json!({
        "about": "vigil-body poses and skinned positions (simulator frame, m) for the website cross-check; regenerate with `vigil_body fixture --out <this file>`",
        "breathRefM": vigil_body::breath::BREATH_REF_M,
        "entries": entries,
    });
    Ok(serde_json::to_string(&doc)? + "\n")
}

fn fixture(out: &PathBuf, check: bool) -> Result<(), Box<dyn std::error::Error>> {
    let text = fixture_json()?;
    if check {
        let old = std::fs::read_to_string(out)?;
        if old != text {
            return Err(format!("{} differs from vigil-body now: regenerate with `vigil_body fixture --out {}`", out.display(), out.display()).into());
        }
        println!("fixture: {} matches vigil-body", out.display());
    } else {
        std::fs::write(out, text)?;
        println!("fixture: wrote {}", out.display());
    }
    Ok(())
}

/// Skinned positions of every vertex of every part, root at the origin.
fn skinned(c: &Character, pose: &vigil_body::clip::LocalPose) -> Vec<Vec<[f32; 3]>> {
    let mut world: Vec<math::Mat4> = Vec::with_capacity(c.nodes.len());
    for (i, n) in c.nodes.iter().enumerate() {
        let m = math::compose(pose.t[i], pose.r[i], pose.s[i]);
        world.push(match n.parent {
            Some(p) => math::mul(&world[p], &m),
            None => m,
        });
    }
    let skin: Vec<math::Mat4> = c.joints.iter().zip(&c.inverse_bind).map(|(&j, ibm)| math::mul(&world[j], ibm)).collect();
    c.parts
        .iter()
        .map(|p| {
            (0..p.positions.len())
                .map(|v| {
                    let w = vigil_body::pose::normalized_weights(p.weights[v]);
                    let mut m = [0.0f32; 16];
                    for k in 0..4 {
                        if w[k] != 0.0 {
                            math::add_scaled(&mut m, &skin[p.joints[v][k] as usize], w[k]);
                        }
                    }
                    math::transform_point(&m, p.positions[v])
                })
                .collect()
        })
        .collect()
}

/// `compare <a.glb> <b.glb>`: the same character in two files (a build
/// output and its packed copy). Vertices are matched per part (by mesh name)
/// through their skinned rest positions, then every clip is posed at five
/// times in both files; prints the worst vertex distance, fails above `--tol`
/// (m, default 1e-3).
fn compare(a: &PathBuf, b: &PathBuf, tol: f32) -> Result<(), Box<dyn std::error::Error>> {
    let (ca, cb) = (Character::load(a)?, Character::load(b)?);
    let dist = |p: [f32; 3], q: [f32; 3]| math::norm(math::sub(p, q));
    let rest_a = skinned(&ca, &vigil_body::clip::LocalPose::rest(&ca));
    let rest_b = skinned(&cb, &vigil_body::clip::LocalPose::rest(&cb));
    // map[part_b][v_b] = (part_a, v_a)
    let mut map: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut worst_rest = 0f32;
    for (ib, pb) in cb.parts.iter().enumerate() {
        let ia = ca.parts.iter().position(|pa| pa.mesh == pb.mesh && pa.material == pb.material).ok_or(format!("{}: part {:?} not in {}", b.display(), pb.mesh, a.display()))?;
        // Nearly coincident vertices (stacked garment layers, seams) can
        // differ in their skin: among the rest-pose candidates within twice
        // the nearest distance (and 0.3 mm), take the one whose joints and
        // weights match best.
        let pa = &ca.parts[ia];
        let skin_diff = |va: usize, vb: usize| -> f32 {
            let (wa, wb) = (vigil_body::pose::normalized_weights(pa.weights[va]), vigil_body::pose::normalized_weights(pb.weights[vb]));
            let mut d = 0.0;
            for k in 0..4 {
                let wa_k = (0..4).filter(|&l| pa.joints[va][l] == pb.joints[vb][k]).map(|l| wa[l]).sum::<f32>();
                d += (wb[k] - wa_k).abs();
            }
            d
        };
        let m: Vec<(usize, usize)> = rest_b[ib]
            .iter()
            .enumerate()
            .map(|(vb, &q)| {
                let near = rest_a[ia].iter().map(|&p| dist(p, q)).fold(f32::INFINITY, f32::min);
                let reach = (2.0 * near).max(near + 3e-4);
                let va = (0..rest_a[ia].len())
                    .filter(|&i| dist(rest_a[ia][i], q) <= reach)
                    .min_by(|&x, &y| skin_diff(x, vb).total_cmp(&skin_diff(y, vb)).then(dist(rest_a[ia][x], q).total_cmp(&dist(rest_a[ia][y], q))))
                    .unwrap_or(0);
                worst_rest = worst_rest.max(dist(rest_a[ia][va], q));
                (ia, va)
            })
            .collect();
        map.push(m);
    }
    if ca.parts.len() != cb.parts.len() {
        return Err(format!("{} parts in {}, {} in {}", ca.parts.len(), a.display(), cb.parts.len(), b.display()).into());
    }
    let mut worst = (worst_rest, "rest".to_string());
    for (ka, clip) in ca.clips.iter().enumerate() {
        let kb = cb.clips.iter().position(|c| c.name == clip.name).ok_or(format!("clip {:?} missing in {}", clip.name, b.display()))?;
        for f in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let t = clip.duration * f;
            let la = [vigil_body::clip::Layer { clip: ka, time: t, weight: 1.0 }];
            let lb = [vigil_body::clip::Layer { clip: kb, time: t, weight: 1.0 }];
            let (sa, sb) = (skinned(&ca, &vigil_body::clip::mix(&ca, &la)), skinned(&cb, &vigil_body::clip::mix(&cb, &lb)));
            for (ib, m) in map.iter().enumerate() {
                for (vb, &(ia, va)) in m.iter().enumerate() {
                    let d = dist(sa[ia][va], sb[ib][vb]);
                    if d > worst.0 {
                        worst = (d, format!("{} at {t:.2} s, part {:?}", clip.name, cb.parts[ib].mesh));
                    }
                }
            }
        }
    }
    println!("compare {} vs {}: worst vertex distance {:.2e} m ({}); rest-pose match {:.2e} m", a.display(), b.display(), worst.0, worst.1, worst_rest);
    if worst.0 > tol {
        return Err(format!("worst vertex distance {:.2e} m > {tol:.1e} m", worst.0).into());
    }
    Ok(())
}

/// Every character file listed in `dir/manifest.json` (`characters.*.files.*.file`).
fn listed_files(dir: &std::path::Path) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    let m: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("manifest.json"))?)?;
    let mut out = Vec::new();
    for c in m["characters"].as_object().ok_or("manifest.json: no characters")?.values() {
        for f in c["files"].as_object().ok_or("manifest.json: character without files")?.values() {
            out.push(dir.join(f["file"].as_str().ok_or("manifest.json: file without a name")?));
        }
    }
    out.sort();
    Ok(out)
}

/// Set `"bytes"` of the manifest entry whose `"file"` is `name`, editing the
/// text in place (the manifest keeps its layout and key order).
fn set_manifest_bytes(dir: &std::path::Path, name: &str, bytes: usize) -> Result<(), Box<dyn std::error::Error>> {
    let path = dir.join("manifest.json");
    let text = std::fs::read_to_string(&path)?;
    let key = format!("\"file\": \"{name}\"");
    let at = text.find(&key).ok_or_else(|| format!("manifest.json: no entry for {name}"))?;
    let rest = &text[at..];
    let entry_end = rest.find('}').ok_or("manifest.json: unterminated file entry")?;
    let b = rest[..entry_end].find("\"bytes\": ").ok_or_else(|| format!("manifest.json: {name} has no bytes"))?;
    let num_start = at + b + "\"bytes\": ".len();
    let num_len = text[num_start..].find(|ch: char| !ch.is_ascii_digit()).unwrap_or(0);
    let out = format!("{}{}{}", &text[..num_start], bytes, &text[num_start + num_len..]);
    std::fs::write(&path, out)?;
    Ok(())
}

/// Write the breathing morph targets (vigil-body `breath`) into every listed
/// file of a fresh asset build, or check that every file carries the
/// targets its own geometry gives.
fn breath(dir: &std::path::Path, check: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut bad = Vec::new();
    for path in listed_files(dir)? {
        let bytes = std::fs::read(&path)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        if check {
            let c = Character::from_glb(&bytes)?;
            match vigil_body::breath::target_error(&c) {
                Some(err) if err <= 1e-6 => println!("ok      {name}: breathing targets match (max {err:.1e} m)"),
                Some(err) => bad.push(format!("{name}: breathing targets differ from the geometry's by {err} m")),
                None => bad.push(format!("{name}: no breathing targets (run `vigil_body breath --dir {}`)", dir.display())),
            }
        } else {
            // A file that already carries these exact targets is kept, so the build
            // can run in batches over one directory; breathing targets that differ
            // (an older field or writer) are replaced; other morph targets: refused.
            // A refused file is reported with the rest; the others are still written.
            let c = Character::from_glb(&bytes)?;
            let had = c.parts.iter().any(|p| !p.morphs.is_empty());
            if had && vigil_body::breath::target_error(&c).is_some_and(|err| err <= 1e-6) {
                println!("kept    {name}: breathing targets already match");
                continue;
            }
            let out = match vigil_body::breath::strip_targets(&bytes).and_then(|bare| vigil_body::breath::add_targets(&bare)) {
                Ok(out) => out,
                Err(err) => {
                    bad.push(format!("{name}: {err}"));
                    continue;
                }
            };
            std::fs::write(&path, &out)?;
            set_manifest_bytes(dir, &name, out.len())?;
            println!("{}{name}: {} -> {} bytes", if had { "replaced " } else { "wrote   " }, bytes.len(), out.len());
        }
    }
    let m: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("manifest.json"))?)?;
    if check {
        // The manifest's byte counts are the files'.
        for c in m["characters"].as_object().into_iter().flat_map(|o| o.values()) {
            for f in c["files"].as_object().into_iter().flat_map(|o| o.values()) {
                let file = f["file"].as_str().unwrap_or("");
                let size = std::fs::metadata(dir.join(file))?.len();
                if f["bytes"].as_u64() != Some(size) {
                    bad.push(format!("manifest.json: {file} bytes {} but the file has {size}", f["bytes"]));
                }
            }
        }
    }
    // The support lift of every character, from its lod0 file (with its targets).
    if bad.is_empty() {
        let mut lifts = std::collections::BTreeMap::new();
        for (name, c) in m["characters"].as_object().into_iter().flatten() {
            let file = c["files"]["lod0"]["file"].as_str().ok_or_else(|| format!("manifest.json: {name} has no lod0 file"))?;
            let ch = Character::from_glb(&std::fs::read(dir.join(file))?)?;
            lifts.insert(name.clone(), vigil_body::breath::support_lift(&ch));
        }
        let text = vigil_body::breath::lift_json(&lifts);
        let path = dir.join(vigil_body::breath::LIFT_FILE);
        if check {
            if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
                bad.push(format!("{}: stale or missing (run `vigil_body breath --dir {}`)", vigil_body::breath::LIFT_FILE, dir.display()));
            } else {
                println!("ok      {}: {} characters", vigil_body::breath::LIFT_FILE, lifts.len());
            }
        } else {
            std::fs::write(&path, text)?;
            println!("wrote   {}: {} characters", vigil_body::breath::LIFT_FILE, lifts.len());
        }
    }
    if bad.is_empty() {
        Ok(())
    } else {
        Err(bad.join("\n").into())
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("describe") if args.len() == 2 => describe(&PathBuf::from(&args[1])),
        Some("clips") => clips(),
        Some("fixture") if args.len() >= 3 && args[1] == "--out" => fixture(&PathBuf::from(&args[2]), args.get(3).map(String::as_str) == Some("--check")),
        Some("compare") if args.len() == 3 || (args.len() == 5 && args[3] == "--tol") => compare(
            &PathBuf::from(&args[1]),
            &PathBuf::from(&args[2]),
            args.get(4).map_or(Ok(1e-3), |s| s.parse::<f32>()).unwrap_or(f32::NAN),
        ),
        Some("breath") if args.len() >= 3 && args[1] == "--dir" => breath(std::path::Path::new(&args[2]), args.get(3).map(String::as_str) == Some("--check")),
        Some("joints") if args.len() == 3 => joints(&PathBuf::from(&args[1]), &args[2]),
        _ => {
            eprintln!("usage: vigil_body describe <file.glb> | clips | fixture --out <file.json> [--check] | compare <a.glb> <b.glb> [--tol M] | breath --dir <assets/humans> [--check] | joints <file.glb> <clip>");
            std::process::exit(2);
        }
    };
    if let Err(e) = result {
        eprintln!("vigil_body: {e}");
        std::process::exit(1);
    }
}
