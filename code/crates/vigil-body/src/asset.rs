//! Loading a rigged human (.glb) with the `gltf` crate: the node hierarchy,
//! the skin (joints and inverse bind matrices), every mesh part with its
//! skin attributes, and every animation clip.

use crate::math::{Mat4, Quat, Vec3};
use std::collections::HashMap;
use std::path::Path;

/// One node of the glTF scene (bones and the nodes above them).
#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    /// Rest transform (the file's node TRS).
    pub t: Vec3,
    pub r: Quat,
    pub s: Vec3,
}

/// Which node property a channel animates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    Translation,
    Rotation,
    Scale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpolation {
    Step,
    Linear,
    /// Hermite spline: each key stores (in-tangent, value, out-tangent).
    CubicSpline,
}

/// One animated property of one node.
#[derive(Clone, Debug)]
pub struct Channel {
    /// Index into `Character::nodes`.
    pub node: usize,
    pub property: Property,
    pub interpolation: Interpolation,
    pub times: Vec<f32>,
    /// Flattened values: 3 (translation, scale) or 4 (rotation) per element;
    /// three elements per key for cubic splines.
    pub values: Vec<f32>,
}

impl Channel {
    pub fn width(&self) -> usize {
        match self.property {
            Property::Rotation => 4,
            _ => 3,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub name: String,
    /// Last key time over all channels, s (0 for one-frame poses).
    pub duration: f32,
    pub channels: Vec<Channel>,
}

/// One mesh primitive: one material, skinned to the character's skin.
#[derive(Clone, Debug)]
pub struct Part {
    /// Mesh name in the file (body, hair, eyes, clothes...).
    pub mesh: String,
    pub material: String,
    /// Alpha-masked (hair cards, brows, lashes): only partly opaque.
    pub alpha_mask: bool,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    /// Triangle list.
    pub indices: Vec<u32>,
    /// Index into `Character::nodes` of the node that draws this part
    /// (identity after loading: `Character::to_model_space`).
    pub node: usize,
    /// Morph targets (glTF: position deltas added before skinning), e.g. the
    /// breathing targets written by `breath`; in model space after loading.
    pub morphs: Vec<Morph>,
}

/// One morph target of a part.
#[derive(Clone, Debug)]
pub struct Morph {
    pub name: String,
    pub deltas: Vec<Vec3>,
}

impl Part {
    /// The deltas of the target named `name`, if the part has it.
    pub fn morph(&self, name: &str) -> Option<&[Vec3]> {
        self.morphs.iter().find(|m| m.name == name).map(|m| m.deltas.as_slice())
    }
}

impl Part {
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
}

/// A rigged human as loaded from one .glb file.
#[derive(Clone, Debug)]
pub struct Character {
    pub nodes: Vec<Node>,
    /// The skin's joints, as node indices, in skin order (JOINTS_0 indexes this).
    pub joints: Vec<usize>,
    pub inverse_bind: Vec<Mat4>,
    pub parts: Vec<Part>,
    pub clips: Vec<Clip>,
    pub node_by_name: HashMap<String, usize>,
    pub clip_by_name: HashMap<String, usize>,
}

#[derive(Debug)]
pub struct AssetError(pub String);

impl std::fmt::Display for AssetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for AssetError {}

fn err(msg: impl Into<String>) -> AssetError {
    AssetError(msg.into())
}

impl Character {
    pub fn load(path: &Path) -> Result<Character, AssetError> {
        let bytes = std::fs::read(path).map_err(|e| err(format!("{}: {e}", path.display())))?;
        Character::from_glb(&bytes).map_err(|e| err(format!("{}: {e}", path.display())))
    }

    /// A character from GLB bytes, packed (tools/assets/pack_glb.py:
    /// meshopt and quantized, decoded with vigil-glb, the decoder the
    /// website's MeshoptDecoder matches) or plain. Either way the result is
    /// in model space (`to_model_space`).
    pub fn from_glb(bytes: &[u8]) -> Result<Character, AssetError> {
        let plain = vigil_glb::decode(bytes).map_err(|e| err(e.to_string()))?;
        let mut c = Character::from_plain_glb(&plain)?;
        c.to_model_space()?;
        Ok(c)
    }

    /// Positions in model space and the inverse bind matrices that go with
    /// them. A packed file stores quantized positions and puts their
    /// dequantization D (uniform scale and offset, KHR_mesh_quantization) on
    /// each skinned mesh node and into the inverse binds (IBM' = IBM · D):
    /// skinning with IBM' and raw positions is already right (glTF ignores
    /// a skinned mesh node's transform), but anything that reads positions
    /// as the rest-pose mesh (the head centre, tree building) would not be.
    /// So positions become D · p, the inverse binds IBM' · D⁻¹ and the mesh
    /// nodes identity: the same skinning, in model space. A plain file's
    /// mesh nodes are identity, so nothing changes.
    fn to_model_space(&mut self) -> Result<(), AssetError> {
        let mut d: Option<Mat4> = None;
        for p in &self.parts {
            let n = &self.nodes[p.node];
            // KHR_mesh_quantization's dequantization is a uniform scale and an
            // offset: normals stay as they are only then.
            let rotated = (n.r[3].abs() - 1.0).abs() > 1e-6;
            let uneven = (n.s[0] - n.s[1]).abs() > 1e-9 * n.s[0].abs() || (n.s[0] - n.s[2]).abs() > 1e-9 * n.s[0].abs();
            if rotated || uneven {
                return Err(err(format!("mesh node {:?} rotates or scales unevenly; only a dequantization (uniform scale, offset) is supported", n.name)));
            }
            let m = crate::math::compose(n.t, n.r, n.s);
            match d {
                None => d = Some(m),
                Some(prev) if prev.iter().zip(&m).all(|(a, b)| (a - b).abs() <= 1e-9 * (1.0 + a.abs())) => {}
                Some(_) => return Err(err("skinned mesh nodes carry different transforms (one skin needs one dequantization)")),
            }
        }
        let Some(d) = d else { return Ok(()) };
        if d == crate::math::IDENTITY {
            return Ok(());
        }
        let inv = crate::math::invert_affine(&d);
        for p in &mut self.parts {
            for x in &mut p.positions {
                *x = crate::math::transform_point(&d, *x);
            }
            // Morph deltas are displacements: D's scale only, no offset.
            for m in &mut p.morphs {
                for x in &mut m.deltas {
                    *x = crate::math::transform_dir(&d, *x);
                }
            }
        }
        for ibm in &mut self.inverse_bind {
            *ibm = crate::math::mul(ibm, &inv);
        }
        let mesh_nodes: Vec<usize> = self.parts.iter().map(|p| p.node).collect();
        for i in mesh_nodes {
            let n = &mut self.nodes[i];
            n.t = [0.0; 3];
            n.r = crate::math::QUAT_IDENTITY;
            n.s = [1.0; 3];
        }
        Ok(())
    }

    fn from_plain_glb(bytes: &[u8]) -> Result<Character, AssetError> {
        let gltf = gltf::Gltf::from_slice_without_validation(bytes).map_err(|e| err(format!("glTF: {e}")))?;
        let blob = gltf.blob.clone();
        let doc = &gltf.document;
        let get = |b: gltf::Buffer| match b.source() {
            gltf::buffer::Source::Bin => blob.as_deref(),
            gltf::buffer::Source::Uri(_) => None,
        };
        let scene = doc
            .default_scene()
            .or_else(|| doc.scenes().next())
            .ok_or_else(|| err("no scene"))?;

        // The scene's node tree, depth first, parents before children.
        let mut nodes = Vec::new();
        let mut by_gltf: HashMap<usize, usize> = HashMap::new();
        let mut stack: Vec<(gltf::Node, Option<usize>)> = scene.nodes().map(|n| (n, None)).collect();
        stack.reverse();
        let mut meshes: Vec<(gltf::Node, usize)> = Vec::new();
        while let Some((n, parent)) = stack.pop() {
            let (t, r, s) = n.transform().decomposed();
            let i = nodes.len();
            nodes.push(Node {
                name: n.name().unwrap_or("").to_string(),
                parent,
                t,
                r,
                s,
            });
            by_gltf.insert(n.index(), i);
            if n.mesh().is_some() {
                meshes.push((n.clone(), i));
            }
            for c in n.children().collect::<Vec<_>>().into_iter().rev() {
                stack.push((c, Some(i)));
            }
        }

        // One skin for the whole figure (every part is skinned to the same rig).
        let skin = meshes
            .iter()
            .find_map(|(n, _)| n.skin())
            .ok_or_else(|| err("no skinned mesh"))?;
        if meshes.iter().any(|(n, _)| n.skin().map(|s| s.index()) != Some(skin.index())) {
            return Err(err("every mesh must be skinned to the same skin"));
        }
        let joints = skin
            .joints()
            .map(|j| by_gltf.get(&j.index()).copied().ok_or_else(|| err("skin joint outside the scene")))
            .collect::<Result<Vec<_>, _>>()?;
        let inverse_bind: Vec<Mat4> = skin
            .reader(get)
            .read_inverse_bind_matrices()
            .ok_or_else(|| err("skin without inverse bind matrices"))?
            .map(|cols| {
                let mut m = [0.0f32; 16];
                for (c, col) in cols.iter().enumerate() {
                    m[c * 4..c * 4 + 4].copy_from_slice(col);
                }
                m
            })
            .collect();
        if inverse_bind.len() != joints.len() {
            return Err(err("inverse bind matrix count differs from the joint count"));
        }

        let mut parts = Vec::new();
        for (n, node) in &meshes {
            let mesh = n.mesh().expect("mesh node");
            for prim in mesh.primitives() {
                if prim.mode() != gltf::mesh::Mode::Triangles {
                    return Err(err("only triangle meshes"));
                }
                let r = prim.reader(get);
                let positions: Vec<Vec3> = r.read_positions().ok_or_else(|| err("no POSITION"))?.collect();
                let normals: Vec<Vec3> = r.read_normals().ok_or_else(|| err("no NORMAL"))?.collect();
                let joints: Vec<[u16; 4]> = r.read_joints(0).ok_or_else(|| err("no JOINTS_0"))?.into_u16().collect();
                let weights: Vec<[f32; 4]> = r.read_weights(0).ok_or_else(|| err("no WEIGHTS_0"))?.into_f32().collect();
                let indices: Vec<u32> = match r.read_indices() {
                    Some(ix) => ix.into_u32().collect(),
                    None => (0..positions.len() as u32).collect(),
                };
                let n_v = positions.len();
                if normals.len() != n_v || joints.len() != n_v || weights.len() != n_v {
                    return Err(err("vertex attribute counts differ"));
                }
                let material = prim.material();
                // Morph targets (position deltas), named by the mesh's `extras.targetNames`.
                let names: Vec<String> = mesh
                    .extras()
                    .as_ref()
                    .and_then(|x| serde_json::from_str::<serde_json::Value>(x.get()).ok())
                    .and_then(|v| v.get("targetNames").cloned())
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let mut morphs = Vec::new();
                for (k, (pos, _, _)) in r.read_morph_targets().enumerate() {
                    let deltas: Vec<Vec3> = match pos {
                        Some(p) => p.collect(),
                        None => continue,
                    };
                    if deltas.len() != n_v {
                        return Err(err("morph target vertex count differs"));
                    }
                    let name = names.get(k).cloned().ok_or_else(|| err("morph target without a name in extras.targetNames"))?;
                    morphs.push(Morph { name, deltas });
                }
                parts.push(Part {
                    mesh: mesh.name().unwrap_or("").to_string(),
                    material: material.name().unwrap_or("").to_string(),
                    alpha_mask: material.alpha_mode() == gltf::material::AlphaMode::Mask,
                    positions,
                    normals,
                    joints,
                    weights,
                    indices,
                    node: *node,
                    morphs,
                });
            }
        }

        let mut clips = Vec::new();
        for a in doc.animations() {
            let mut channels = Vec::new();
            let mut duration = 0.0f32;
            for ch in a.channels() {
                let target = ch.target();
                let Some(&node) = by_gltf.get(&target.node().index()) else {
                    continue;
                };
                let property = match target.property() {
                    gltf::animation::Property::Translation => Property::Translation,
                    gltf::animation::Property::Rotation => Property::Rotation,
                    gltf::animation::Property::Scale => Property::Scale,
                    gltf::animation::Property::MorphTargetWeights => continue,
                };
                let interpolation = match ch.sampler().interpolation() {
                    gltf::animation::Interpolation::Step => Interpolation::Step,
                    gltf::animation::Interpolation::Linear => Interpolation::Linear,
                    gltf::animation::Interpolation::CubicSpline => Interpolation::CubicSpline,
                };
                let reader = ch.reader(get);
                let times: Vec<f32> = reader.read_inputs().ok_or_else(|| err("channel without times"))?.collect();
                let values: Vec<f32> = match reader.read_outputs().ok_or_else(|| err("channel without values"))? {
                    gltf::animation::util::ReadOutputs::Translations(it) => it.flatten().collect(),
                    gltf::animation::util::ReadOutputs::Scales(it) => it.flatten().collect(),
                    gltf::animation::util::ReadOutputs::Rotations(rot) => rot.into_f32().flatten().collect(),
                    gltf::animation::util::ReadOutputs::MorphTargetWeights(_) => continue,
                };
                duration = duration.max(times.last().copied().unwrap_or(0.0));
                channels.push(Channel {
                    node,
                    property,
                    interpolation,
                    times,
                    values,
                });
            }
            clips.push(Clip {
                name: a.name().unwrap_or("").to_string(),
                duration,
                channels,
            });
        }

        let node_by_name = nodes.iter().enumerate().map(|(i, n)| (n.name.clone(), i)).collect();
        let clip_by_name = clips.iter().enumerate().map(|(i, c)| (c.name.clone(), i)).collect();
        Ok(Character {
            nodes,
            joints,
            inverse_bind,
            parts,
            clips,
            node_by_name,
            clip_by_name,
        })
    }

    pub fn clip(&self, name: &str) -> Option<&Clip> {
        self.clip_by_name.get(name).map(|&i| &self.clips[i])
    }

    pub fn node(&self, name: &str) -> Option<usize> {
        self.node_by_name.get(name).copied()
    }

    pub fn triangles(&self) -> usize {
        self.parts.iter().map(Part::triangles).sum()
    }
}
