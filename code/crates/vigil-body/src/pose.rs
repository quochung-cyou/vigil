//! Evaluating a recorded `BodyPose`: bone matrices, skinned surfaces and
//! joint positions in the simulator's world frame (x east, y north, z up,
//! metres).
//!
//! The figure is placed exactly as the website places it: the file's root at
//! scene position (x, support height, −y), turned about scene +Y by
//! `rig::figure_yaw(yaw)`; scene and simulator frames are related by
//! scene (x, y, z) = simulator (x, z, −y) (web/src/scene/coords).

use crate::clip::{mix, Layer};
use crate::library::{Figure, Library};
use crate::math::{
    compose, mul, quat_axis_angle, transform_dir, transform_point, translation, Mat4, Vec3,
};
use crate::rig::{figure_yaw, CharacterId, Lod};
use vigil_contract::{BodyPose, PersonFrame};

/// Simulator frame from the website's scene frame.
pub const SIM_FROM_SCENE: Mat4 = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, -1.0, 0.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];

/// Simulator-frame matrix of a figure's root.
pub fn figure_matrix(position: [f32; 2], support_m: f32, yaw: f32) -> Mat4 {
    let scene = compose(
        [position[0], support_m, -position[1]],
        quat_axis_angle([0.0, 1.0, 0.0], figure_yaw(yaw)),
        [1.0, 1.0, 1.0],
    );
    mul(&SIM_FROM_SCENE, &scene)
}

#[derive(Debug)]
pub struct PoseError(pub String);

impl std::fmt::Display for PoseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for PoseError {}

/// A figure in a pose.
pub struct Posed<'a> {
    pub figure: &'a Figure,
    /// Simulator-frame matrix of every node of the file.
    pub node_world: Vec<Mat4>,
    /// Skinning matrix per skin joint (joint world · inverse bind).
    pub skin: Vec<Mat4>,
    /// Local rotation of every node in this pose (after overrides).
    pub local_r: Vec<crate::math::Quat>,
    /// Breathing target weights (rib cage, abdomen): excursion / (`breath::BREATH_REF_M` × the
    /// figure scale), so the surface moves by the excursion in world metres whatever the stature.
    pub breath: [f32; 2],
}

/// One mesh part skinned into the simulator frame, breathing included: the
/// surface every sensor sees (positions and normals are computed; the
/// triangle list is the asset's own, borrowed).
pub struct SkinnedPart<'a> {
    pub positions: Vec<[f64; 3]>,
    pub normals: Vec<[f64; 3]>,
    /// Triangle list (indices into `positions`), the asset's.
    pub indices: &'a [u32],
    /// What the part is made of (skin, cotton, hair...): reflectance and
    /// permittivity are looked up by it.
    pub surface: crate::rig::Surface,
}

/// One triangle of a skinned part.
#[derive(Clone, Copy, Debug)]
pub struct Facet {
    /// Centroid, simulator frame, m.
    pub centroid: [f64; 3],
    /// Unit normal of the triangle, outward (glTF front-face winding).
    pub normal: [f64; 3],
    /// Area, m².
    pub area: f64,
}

impl SkinnedPart<'_> {
    /// Every triangle as a facet (for the radar's facet echo model).
    pub fn facets(&self) -> impl Iterator<Item = Facet> + '_ {
        self.indices.chunks_exact(3).map(|t| {
            let (a, b, c) = (self.positions[t[0] as usize], self.positions[t[1] as usize], self.positions[t[2] as usize]);
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let unit = if len > 0.0 { [n[0] / len, n[1] / len, n[2] / len] } else { [0.0; 3] };
            Facet {
                centroid: [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0, (a[2] + b[2] + c[2]) / 3.0],
                normal: unit,
                area: 0.5 * len,
            }
        })
    }
}

/// Evaluate `body` for person `p` with the figures of `lod`.
pub fn evaluate<'a>(lib: &'a Library, lod: Lod, p: &PersonFrame, body: &BodyPose) -> Result<Posed<'a>, PoseError> {
    let id = CharacterId::from_name(&body.character)
        .ok_or_else(|| PoseError(format!("unknown character {:?}", body.character)))?;
    let figure = lib.figure(id, lod);
    let c = &figure.asset;
    let layers = body
        .layers
        .iter()
        .map(|l| {
            let clip = *c
                .clip_by_name
                .get(&l.clip)
                .ok_or_else(|| PoseError(format!("unknown clip {:?}", l.clip)))?;
            let time = if crate::rig::is_walk(&l.clip) {
                crate::clip::clip_time(&c.clips[clip], l.time_s)
            } else {
                l.time_s
            };
            Ok(Layer {
                clip,
                time,
                weight: l.weight,
            })
        })
        .collect::<Result<Vec<_>, PoseError>>()?;
    let mut local = mix(c, &layers);
    for o in &body.overrides {
        let i = c.node(&o.bone).ok_or_else(|| PoseError(format!("unknown bone {:?}", o.bone)))?;
        local.r[i] = o.rotation;
    }
    // Breathing support lift (`breath::support_lift`): the layers' clips
    // weighted, linear in the excursions (world metres, any stature).
    let mut lift = 0.0f32;
    for l in &body.layers {
        let f = figure.breath_lift.get(&l.clip).ok_or_else(|| PoseError(format!("no breathLift for clip {:?}", l.clip)))?;
        lift += l.weight * (f[0] * body.breath_chest_m + f[1] * body.breath_abdomen_m);
    }
    // Stature: the whole figure scaled uniformly about its support point.
    let root = mul(
        &figure_matrix(p.position, p.support_height_m + lift, body.yaw_rad),
        &compose([0.0; 3], crate::math::QUAT_IDENTITY, [body.scale; 3]),
    );
    let mut node_world: Vec<Mat4> = Vec::with_capacity(c.nodes.len());
    for (i, n) in c.nodes.iter().enumerate() {
        let m = compose(local.t[i], local.r[i], local.s[i]);
        let w = match n.parent {
            Some(parent) => mul(&node_world[parent], &m),
            None => mul(&root, &m),
        };
        node_world.push(w);
    }
    let skin = c
        .joints
        .iter()
        .zip(&c.inverse_bind)
        .map(|(&j, ibm)| mul(&node_world[j], ibm))
        .collect();
    Ok(Posed {
        figure,
        node_world,
        skin,
        local_r: local.r,
        breath: [
            body.breath_chest_m / (crate::breath::BREATH_REF_M * body.scale),
            body.breath_abdomen_m / (crate::breath::BREATH_REF_M * body.scale),
        ],
    })
}

/// Lowest point of each body region ([`crate::rig::body_region`] of each
/// vertex's heaviest joint) along axis `up` of the skinning frame, over the
/// opaque parts, without breathing: what a posture rests on.
pub fn lowest_by_region(c: &crate::asset::Character, skin: &[Mat4], up: usize) -> std::collections::BTreeMap<&'static str, f32> {
    let mut lowest = std::collections::BTreeMap::new();
    for part in c.parts.iter().filter(|p| !p.alpha_mask) {
        for (v, (j, w)) in part.positions.iter().zip(part.joints.iter().zip(&part.weights)) {
            let mut h = 0.0;
            for k in 0..4 {
                h += w[k] * transform_point(&skin[j[k] as usize], *v)[up];
            }
            let heaviest = (0..4).max_by(|&a, &b| w[a].total_cmp(&w[b])).unwrap_or(0);
            let region = crate::rig::body_region(&c.nodes[c.joints[j[heaviest] as usize]].name);
            let e = lowest.entry(region).or_insert(f32::INFINITY);
            *e = e.min(h);
        }
    }
    lowest
}

/// Normalised skin weights (three.js `SkinnedMesh.normalizeSkinWeights`,
/// which the website's GLTFLoader applies to every skinned mesh).
pub fn normalized_weights(w: [f32; 4]) -> [f32; 4] {
    let sum = w[0].abs() + w[1].abs() + w[2].abs() + w[3].abs();
    if sum > 0.0 && (1.0 / sum).is_finite() {
        [w[0] / sum, w[1] / sum, w[2] / sum, w[3] / sum]
    } else {
        [1.0, 0.0, 0.0, 0.0]
    }
}

impl Posed<'_> {
    /// Blended skinning matrix of vertex `v` of part `part`.
    fn vertex_matrix(&self, part: usize, v: usize) -> Mat4 {
        let p = &self.figure.asset.parts[part];
        let w = normalized_weights(p.weights[v]);
        let j = p.joints[v];
        let mut m = [0.0f32; 16];
        for k in 0..4 {
            if w[k] != 0.0 {
                crate::math::add_scaled(&mut m, &self.skin[j[k] as usize], w[k]);
            }
        }
        m
    }

    /// Bind-pose position of vertex `v` with the breathing targets applied
    /// (glTF: morph targets before skinning).
    fn morphed(&self, part: usize, v: usize) -> Vec3 {
        let p = &self.figure.asset.parts[part];
        let mut x = p.positions[v];
        for (name, w) in [(crate::breath::CHEST, self.breath[0]), (crate::breath::ABDOMEN, self.breath[1])] {
            if w != 0.0 {
                if let Some(d) = p.morph(name) {
                    x = [x[0] + d[v][0] * w, x[1] + d[v][1] * w, x[2] + d[v][2] * w];
                }
            }
        }
        x
    }

    /// Skinned position of one vertex, f32 as on the GPU.
    pub fn vertex(&self, part: usize, v: usize) -> Vec3 {
        let m = self.vertex_matrix(part, v);
        transform_point(&m, self.morphed(part, v))
    }

    /// Every vertex and normal of one part, skinned, breathing included.
    pub fn skin_part(&self, part: usize) -> SkinnedPart<'_> {
        let p = &self.figure.asset.parts[part];
        let mut positions = Vec::with_capacity(p.positions.len());
        let mut normals = Vec::with_capacity(p.positions.len());
        for v in 0..p.positions.len() {
            let m = self.vertex_matrix(part, v);
            let x = transform_point(&m, self.morphed(part, v));
            let n = crate::math::normalize(transform_dir(&m, p.normals[v]));
            positions.push([x[0] as f64, x[1] as f64, x[2] as f64]);
            normals.push([n[0] as f64, n[1] as f64, n[2] as f64]);
        }
        SkinnedPart {
            positions,
            normals,
            indices: &p.indices,
            surface: self.figure.surfaces[part],
        }
    }

    /// World position of a bone's head (its joint).
    pub fn bone_head(&self, bone: &str) -> Option<Vec3> {
        let i = self.figure.asset.node(bone)?;
        Some(translation(&self.node_world[i]))
    }

    /// World position of a bone's tail.
    pub fn bone_tail(&self, bone: &str) -> Option<Vec3> {
        let i = self.figure.asset.node(bone)?;
        let t = self.figure.local_tail.get(&i)?;
        Some(transform_point(&self.node_world[i], *t))
    }

    /// Lowest world height (z) of each body region: [`lowest_by_region`].
    pub fn lowest_by_region(&self) -> std::collections::BTreeMap<&'static str, f32> {
        lowest_by_region(&self.figure.asset, &self.skin, 2)
    }

    /// The 14 keypoints (`KEYPOINTS` order) in the simulator frame.
    pub fn keypoints(&self) -> [Vec3; 14] {
        let mut out = [[0.0f32; 3]; 14];
        for (k, (bone, at)) in KEYPOINT_BONES.iter().enumerate() {
            let head = self.bone_head(bone).expect("keypoint bone in every character");
            out[k] = match at {
                At::Head => head,
                At::Centre => {
                    let i = self.figure.asset.node(bone).expect("keypoint bone in every character");
                    transform_point(&self.node_world[i], self.figure.head_centre)
                }
            };
        }
        out
    }
}

/// Where on a bone a keypoint sits.
#[derive(Clone, Copy, Debug)]
pub enum At {
    /// The bone's head: the joint it rotates about.
    Head,
    /// The centre of the head (mean of the head's own vertices, `Figure::head_centre`).
    Centre,
}

/// Keypoint names (the perception model's 14 joints; left and right are the
/// person's own sides).
pub const KEYPOINTS: [&str; 14] = [
    "head",
    "neck",
    "left_shoulder",
    "right_shoulder",
    "left_elbow",
    "right_elbow",
    "left_wrist",
    "right_wrist",
    "left_hip",
    "right_hip",
    "left_knee",
    "right_knee",
    "left_ankle",
    "right_ankle",
];

/// The bone of each keypoint (skeleton.json `simJoints`: the rig's `_l`
/// bones are the character's left).
pub const KEYPOINT_BONES: [(&str, At); 14] = [
    ("head", At::Centre),
    ("neck_01", At::Head),
    ("upperarm_l", At::Head),
    ("upperarm_r", At::Head),
    ("lowerarm_l", At::Head),
    ("lowerarm_r", At::Head),
    ("hand_l", At::Head),
    ("hand_r", At::Head),
    ("thigh_l", At::Head),
    ("thigh_r", At::Head),
    ("calf_l", At::Head),
    ("calf_r", At::Head),
    ("foot_l", At::Head),
    ("foot_r", At::Head),
];
