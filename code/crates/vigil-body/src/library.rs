//! The human assets, loaded once per process from `assets/humans`: every
//! character at every level of detail, the NIR surface of each mesh part
//! with its albedo from `manifest.json`, the bones' rest tails from
//! `skeleton.json`, and each walk clip's natural ground speed.

use crate::asset::{AssetError, Character};
use crate::clip::key_span;
use crate::math::{invert_affine, mul, transform_point, Mat4, Vec3, IDENTITY};
use crate::rig::{CharacterId, Lod, Surface, CLIPS};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// `assets/humans` in this repository, or `$VIGIL_HUMANS_DIR` (a candidate
/// asset build to check before it replaces them).
pub fn default_dir() -> PathBuf {
    match std::env::var_os("VIGIL_HUMANS_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../assets/humans")),
    }
}

#[derive(Deserialize)]
struct ManifestFile {
    characters: HashMap<String, ManifestCharacter>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestCharacter {
    height_m: f32,
    gait: HashMap<String, ManifestGait>,
    nir_albedo: HashMap<String, f64>,
    /// glTF mesh name → `nirAlbedo` key (tools/humans/surfaces.py).
    surfaces: HashMap<String, String>,
}

/// assets/humans/breath_lift.json (`breath::LIFT_FILE`, written by `vigil_body breath`).
#[derive(Deserialize)]
struct LiftFile {
    characters: HashMap<String, HashMap<String, [f32; 2]>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestGait {
    stride_m: f32,
}

#[derive(Deserialize)]
struct SkeletonFile {
    bones: Vec<SkeletonBone>,
}

#[derive(Deserialize)]
struct SkeletonBone {
    name: String,
    head: Vec3,
    tail: Vec3,
}

/// One loaded character file with its part surfaces.
#[derive(Debug)]
pub struct Figure {
    pub id: CharacterId,
    pub lod: Lod,
    pub asset: Character,
    /// NIR surface of each part (same order as `asset.parts`).
    pub surfaces: Vec<Surface>,
    /// Bone tail in the bone's own frame, by node index (bones only).
    pub local_tail: HashMap<usize, Vec3>,
    /// Centre of the head in the `head` bone's frame (`head_centre`).
    pub head_centre: Vec3,
    /// Height of the ankle joint (`foot_l` head) above the floor in the
    /// Standing clip, m: where a foot flat on the floor puts the ankle.
    pub standing_ankle_m: f32,
    /// Walk clips' natural ground speed, m/s: stride (manifest, measured from
    /// the clip geometry) over the clip's cycle (its key span).
    pub natural_speed: HashMap<&'static str, f32>,
    pub height_m: f32,
    /// Per clip, how far the figure rises per metre of each breathing
    /// excursion (rib cage, abdomen) so the skin on the support is not pushed
    /// into it (`breath::support_lift`, `breath::LIFT_FILE`).
    pub breath_lift: HashMap<String, [f32; 2]>,
}

#[derive(Debug)]
pub struct Library {
    pub dir: PathBuf,
    figures: HashMap<(CharacterId, Lod), Figure>,
    /// NIR albedo by surface, from manifest.json (identical for every character).
    pub albedo: HashMap<Surface, f64>,
}

fn err(msg: String) -> AssetError {
    AssetError(msg)
}

impl Library {
    /// Load every character at `lods` from `dir`.
    pub fn load(dir: &Path, lods: &[Lod]) -> Result<Library, AssetError> {
        let read = |name: &str| std::fs::read(dir.join(name)).map_err(|e| err(format!("{}/{name}: {e}", dir.display())));
        let manifest: ManifestFile =
            serde_json::from_slice(&read("manifest.json")?).map_err(|e| err(format!("manifest.json: {e}")))?;
        let skeleton: SkeletonFile =
            serde_json::from_slice(&read("skeleton.json")?).map_err(|e| err(format!("skeleton.json: {e}")))?;
        let lifts: LiftFile = serde_json::from_slice(&read(crate::breath::LIFT_FILE)?)
            .map_err(|e| err(format!("{}: {e}", crate::breath::LIFT_FILE)))?;

        let mut albedo = HashMap::new();
        let mut figures = HashMap::new();
        for id in CharacterId::ALL {
            let m = manifest
                .characters
                .get(id.name())
                .ok_or_else(|| err(format!("manifest.json: no character {}", id.name())))?;
            let lift = lifts.characters.get(id.name()).ok_or_else(|| {
                err(format!("{}: no character {} (run `vigil_body breath --dir {}`)", crate::breath::LIFT_FILE, id.name(), dir.display()))
            })?;
            for s in Surface::ALL {
                let v = *m.nir_albedo.get(s.key()).ok_or_else(|| err(format!("manifest.json: {} has no nirAlbedo.{}", id.name(), s.key())))?;
                if let Some(prev) = albedo.insert(s, v) {
                    if prev != v {
                        return Err(err(format!("manifest.json: nirAlbedo.{} differs between characters", s.key())));
                    }
                }
            }
            for &lod in lods {
                let file = lod.file(id);
                let asset = Character::load(&dir.join(&file))?;
                let surfaces = asset
                    .parts
                    .iter()
                    .map(|p| {
                        m.surfaces.get(&p.mesh).and_then(|k| Surface::from_key(k)).ok_or_else(|| {
                            err(format!(
                                "{file}: part {:?} has no NIR surface (manifest.json characters.{}.surfaces; run tools/humans/surfaces.py)",
                                p.mesh,
                                id.name()
                            ))
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                for clip in CLIPS {
                    if asset.clip(clip).is_none() {
                        return Err(err(format!("{file}: no clip {clip}")));
                    }
                    if !lift.contains_key(clip) {
                        return Err(err(format!(
                            "{}: {} has no lift for {clip} (run `vigil_body breath --dir {}`)",
                            crate::breath::LIFT_FILE,
                            id.name(),
                            dir.display()
                        )));
                    }
                }
                let local_tail = local_tails(&asset, &skeleton);
                let head_centre = head_centre(&asset).ok_or_else(|| err(format!("{file}: no head vertices")))?;
                let standing_ankle_m = {
                    let clip = asset.clip_by_name["Standing"];
                    let (t0, _) = key_span(&asset.clips[clip]);
                    let local = crate::clip::mix(&asset, &[crate::clip::Layer { clip, time: t0, weight: 1.0 }]);
                    let mut world: Vec<Mat4> = Vec::with_capacity(asset.nodes.len());
                    for (i, n) in asset.nodes.iter().enumerate() {
                        let m = crate::math::compose(local.t[i], local.r[i], local.s[i]);
                        world.push(match n.parent {
                            Some(p) => mul(&world[p], &m),
                            None => m,
                        });
                    }
                    let foot = asset.node("foot_l").ok_or_else(|| err(format!("{file}: no foot_l")))?;
                    // glTF is +Y up; the Standing clip rests its lowest point on y = 0.
                    crate::math::translation(&world[foot])[1]
                };
                let mut natural_speed = HashMap::new();
                for clip in ["Walking", "WalkingBrisk", "WalkingWithAid"] {
                    let gait = m.gait.get(clip).ok_or_else(|| err(format!("manifest.json: {} has no gait.{clip}", id.name())))?;
                    let (lo, hi) = key_span(asset.clip(clip).expect("checked"));
                    let cycle = hi - lo;
                    if !(cycle > 0.0) {
                        return Err(err(format!("{file}: walk clip {clip} has no cycle")));
                    }
                    natural_speed.insert(clip, gait.stride_m / cycle);
                }
                figures.insert(
                    (id, lod),
                    Figure {
                        id,
                        lod,
                        asset,
                        surfaces,
                        local_tail,
                        head_centre,
                        standing_ankle_m,
                        natural_speed,
                        height_m: m.height_m,
                        breath_lift: lift.clone(),
                    },
                );
            }
        }
        Ok(Library {
            dir: dir.to_path_buf(),
            figures,
            albedo,
        })
    }

    pub fn figure(&self, id: CharacterId, lod: Lod) -> &Figure {
        self.figures.get(&(id, lod)).unwrap_or_else(|| panic!("vigil-body: {} {lod:?} not loaded", id.name()))
    }
}

/// World matrices of the file's rest pose (glTF scene coordinates).
pub fn rest_world(c: &Character) -> Vec<Mat4> {
    let mut world: Vec<Mat4> = Vec::with_capacity(c.nodes.len());
    for n in &c.nodes {
        let local = crate::math::compose(n.t, n.r, n.s);
        let m = match n.parent {
            Some(p) => mul(&world[p], &local),
            None => mul(&IDENTITY, &local),
        };
        world.push(m);
    }
    world
}

/// Each bone's tail in the bone's own frame. skeleton.json describes the
/// shared rig at one reference size, so the tail is taken from it only as a
/// direction and length in the bone's frame, scaled to this file's bone
/// chain (the bone's head-to-parent-head distance over the reference's).
fn local_tails(c: &Character, skeleton: &SkeletonFile) -> HashMap<usize, Vec3> {
    let world = rest_world(c);
    let by_name: HashMap<&str, &SkeletonBone> = skeleton.bones.iter().map(|b| (b.name.as_str(), b)).collect();
    skeleton
        .bones
        .iter()
        .filter_map(|b| {
            let i = c.node(&b.name)?;
            let parent = c.nodes[i].parent?;
            let parent_ref = by_name.get(c.nodes[parent].name.as_str())?;
            let ref_seg = crate::math::norm(crate::math::sub(b.head, parent_ref.head));
            let file_seg = crate::math::norm(crate::math::sub(
                crate::math::translation(&world[i]),
                crate::math::translation(&world[parent]),
            ));
            let k = if ref_seg > 1e-4 { file_seg / ref_seg } else { 1.0 };
            // The reference bone's head-to-tail vector, in the reference bone frame
            // (rest rotations are shared by the rig), scaled.
            let ref_offset = crate::math::sub(b.tail, b.head);
            let dir_world = crate::math::scale(ref_offset, k);
            let inv = invert_affine(&world[i]);
            let local = crate::math::transform_dir(&inv, dir_world);
            Some((i, local))
        })
        .collect()
}

/// The centre of the head: the mean rest position of the vertices skinned
/// mostly to the `head` bone (the body mesh), in the head bone's frame.
fn head_centre(c: &Character) -> Option<Vec3> {
    let world = rest_world(c);
    let head = c.node("head")?;
    let joint = c.joints.iter().position(|&j| j == head)? as u16;
    let body = c.parts.iter().find(|p| p.mesh == "base")?;
    let (mut sum, mut n) = ([0.0f32; 3], 0u32);
    for v in 0..body.positions.len() {
        let w = body.weights[v];
        let j = body.joints[v];
        let k = (0..4).max_by(|&a, &b| w[a].total_cmp(&w[b]))?;
        if j[k] == joint && w[k] > 0.5 {
            sum = crate::math::add(sum, body.positions[v]);
            n += 1;
        }
    }
    if n == 0 {
        return None;
    }
    let mean = crate::math::scale(sum, 1.0 / n as f32);
    Some(transform_point(&invert_affine(&world[head]), mean))
}

/// Largest distance between a bone's rest head in skeleton.json and in the
/// file's rest pose, m (the two describe the same rig).
pub fn skeleton_head_error(dir: &Path, c: &Character) -> Result<f32, AssetError> {
    let bytes = std::fs::read(dir.join("skeleton.json")).map_err(|e| err(format!("skeleton.json: {e}")))?;
    let skeleton: SkeletonFile = serde_json::from_slice(&bytes).map_err(|e| err(format!("skeleton.json: {e}")))?;
    let world = rest_world(c);
    let mut worst = 0.0f32;
    for b in &skeleton.bones {
        let i = c.node(&b.name).ok_or_else(|| err(format!("skeleton.json bone {} is not in the file", b.name)))?;
        let t = crate::math::translation(&world[i]);
        worst = worst.max(crate::math::norm(crate::math::sub(t, b.head)));
    }
    Ok(worst)
}

static LIBRARY: OnceLock<Library> = OnceLock::new();

/// The repository's humans at LOD0 (what the IR renderer draws), loaded on first use.
pub fn library() -> &'static Library {
    LIBRARY.get_or_init(|| {
        Library::load(&default_dir(), &[Lod::Lod0]).unwrap_or_else(|e| panic!("vigil-body: loading assets/humans: {e}"))
    })
}
