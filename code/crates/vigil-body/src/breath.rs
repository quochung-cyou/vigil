//! Breathing on the shared body: two glTF morph targets in every human file,
//! `breath_chest` (the rib cage wall) and `breath_abdomen` (the abdominal
//! wall), so the IR camera, the depth sensors, the radar's facet model and
//! the website move one surface by one rule.
//!
//! A recorded excursion `e` (m, VITALS' respiration model) is applied as the
//! target weight `e / (BREATH_REF_M × stature scale)`, before skinning (glTF
//! morph semantics): the region's peak moves outward by exactly `e` and the
//! deformation follows the pose. It is linear in both excursions.
//!
//! The deformation is one smooth field over the body in the bind pose
//! (glTF frame: +Y up, the figure faces +Z), so every layer at a place
//! (skin, a tucked-in shirt, the jumper over it) gets the same displacement
//! and the layers cannot cut through each other [D]:
//! - direction: horizontal, outward from the trunk's axis: the line from the
//!   pelvis joint to the neck joint, moved to the middle of the trunk's
//!   cross-section (`trunk_middle`; the joints run nearer the back), so
//!   front, flank and back are those of the surface;
//! - around the trunk, by the direction's forward component c (cosine from
//!   straight ahead):
//!   - rib cage: front and flanks. 1 above c = FRONT_FULL (25° from forward),
//!     falling smoothly to K_LAT on the flank line (c = 0) and to 0 by
//!     30° behind it: the rib cage widens sideways as well as forward (the
//!     "bucket-handle" and "pump-handle" motions, De Troyer & Boriek,
//!     Compr Physiol 2011;1:1273, PMID 23733642). K_LAT = 0.5 is [D]: no
//!     published lateral-to-anterior amplitude ratio was found, so the flank
//!     moves visibly but less than the front;
//!   - abdomen: front only, 0 below c = FRONT_FROM (60°) and 1 above FRONT_FULL;
//!   - the back does not move [D] (the dependent surface supine);
//!   - where the mattress is under a flank (side-lying) or an arm rests on it,
//!     the flank's skin may pass under that surface by at most K_LAT × the
//!     excursion [D]: a morph cannot depend on the pose, and those places face
//!     the mattress or lie under the arm, hidden from the camera and radars;
//! - bands by height, from the rig's own joints: the rib cage rises from the
//!   `spine_02` joint to the `spine_03` joint and fades out over the upper
//!   half of the way to the neck; the abdomen rises over 8 cm above the hip
//!   joints and hands over to the rib cage between `spine_02` and `spine_03`;
//! - torso only: × the vertex's skin weight on the torso bones (`pelvis`,
//!   `spine_01..03`, and `clavicle_l/r`, which carry the upper front of the
//!   chest in this rig), so arms, legs and head stay still;
//! - normalised so the torso's peak, over every opaque layer (a body mesh may
//!   be cut away under its clothes), is 1 in each region. Parts that do
//!   not move (hair, eyes, shoes) get no targets.
//!
//! The regional split between rib cage and abdomen is VITALS' (per posture,
//! from Verschakelen & Demedts 1995); this module only shapes each region.

use crate::asset::{Character, Part};
use crate::library::rest_world;
use crate::math::{norm, translation, Vec3};

/// Morph target names.
pub const CHEST: &str = "breath_chest";
pub const ABDOMEN: &str = "breath_abdomen";
/// Surface displacement of a weight-1 vertex at target weight 1, m.
pub const BREATH_REF_M: f32 = 0.01;
/// Height over which the abdomen rises above the hip joints, m [D].
const HIP_RAMP_M: f32 = 0.08;
/// Forward component (cosine from straight ahead) where the breathing front starts and is full [D].
const FRONT_FROM: f32 = 0.5;
const FRONT_FULL: f32 = 0.9;
/// Rib-cage motion on the flank line relative to the front [D] (no published ratio).
pub const K_LAT: f32 = 0.5;
/// Behind the flank line the rib-cage motion is gone by this backward component (30°) [D].
pub const BACK_FADE: f32 = 0.5;

/// Rib-cage weight around the trunk for forward component `c` (see the module doc).
fn rib_around(c: f32) -> f32 {
    if c >= 0.0 {
        K_LAT + (1.0 - K_LAT) * smoothstep(0.0, FRONT_FULL, c)
    } else {
        K_LAT * (1.0 - smoothstep(0.0, BACK_FADE, -c))
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The rig's joints that shape the field (bind pose).
struct Frame {
    pelvis: Vec3,
    neck: Vec3,
    hip_y: f32,
    s2_y: f32,
    s3_y: f32,
    trunk: Vec<u16>,
    /// Horizontal (x, z) offset from the spine's pelvis–neck line to the
    /// middle of the trunk: see [`trunk_middle`].
    middle: [f32; 2],
}

impl Frame {
    /// The spine's pelvis–neck line at height `y` (x, z).
    fn spine_at(&self, y: f32) -> [f32; 2] {
        let u = ((y - self.pelvis[1]) / (self.neck[1] - self.pelvis[1])).clamp(0.0, 1.0);
        [self.pelvis[0] + (self.neck[0] - self.pelvis[0]) * u, self.pelvis[2] + (self.neck[2] - self.pelvis[2]) * u]
    }

    /// Share of a vertex's skin weight on the trunk bones.
    fn trunk_weight(&self, part: &Part, v: usize) -> f32 {
        let w = crate::pose::normalized_weights(part.weights[v]);
        let j = part.joints[v];
        (0..4).filter(|&k| self.trunk.contains(&j[k])).map(|k| w[k]).sum()
    }
}

/// A character's torso gate: the share of a part's vertex's skin weight on
/// the torso bones (pelvis, spine, clavicles), the weight the breathing
/// field is gated by. `None` if the rig lacks those bones.
pub fn torso_gate(c: &Character) -> Option<impl Fn(&Part, usize) -> f32> {
    let f = frame(c)?;
    Some(move |part: &Part, v: usize| f.trunk_weight(part, v))
}

fn frame(c: &Character) -> Option<Frame> {
    let world = rest_world(c);
    let at = |name: &str| c.node(name).map(|i| translation(&world[i]));
    let joint_of = |name: &str| -> Option<u16> {
        let node = c.node(name)?;
        c.joints.iter().position(|&j| j == node).map(|j| j as u16)
    };
    let mut f = Frame {
        pelvis: at("pelvis")?,
        neck: at("neck_01")?,
        hip_y: at("thigh_l")?[1].max(at("thigh_r")?[1]),
        s2_y: at("spine_02")?[1],
        s3_y: at("spine_03")?[1],
        // The torso's skin: the spine's bones and the clavicles, which carry the
        // upper front of the chest in this rig (over the upper ribs, which move
        // with breathing); the shoulders above fade out with the chest band.
        trunk: ["pelvis", "spine_01", "spine_02", "spine_03", "clavicle_l", "clavicle_r"].iter().filter_map(|b| joint_of(b)).collect(),
        middle: [0.0; 2],
    };
    f.middle = trunk_middle(c, &f)?;
    Some(f)
}

/// Where "around the trunk" is measured from. The spine's joints run near
/// the back of the trunk, so seen from them the side of the chest still
/// faces partly forward and the back's outer part reads as flank. The field
/// is measured from the middle of the trunk's cross-section instead: the
/// midpoint of the torso's surface (torso weight ≥ 0.5, every opaque layer:
/// a body mesh may be cut away under its clothes), front to back and side
/// to side, over the rib cage band (spine_02 to spine_03), as one
/// horizontal offset from the spine line (the midpoint of the extent, so
/// the mesh's vertex density does not weigh in).
fn trunk_middle(c: &Character, f: &Frame) -> Option<[f32; 2]> {
    let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for part in c.parts.iter().filter(|p| !p.alpha_mask) {
        for (v, x) in part.positions.iter().enumerate() {
            if x[1] < f.s2_y || x[1] > f.s3_y || f.trunk_weight(part, v) < 0.5 {
                continue;
            }
            let s = f.spine_at(x[1]);
            for (k, d) in [x[0] - s[0], x[2] - s[1]].into_iter().enumerate() {
                lo[k] = lo[k].min(d);
                hi[k] = hi[k].max(d);
            }
        }
    }
    (lo[0] <= hi[0]).then(|| [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0])
}

/// Per-vertex field of one part: the horizontal outward unit direction and
/// the unnormalised (rib cage, abdomen) weights.
pub fn raw_field(c: &Character, part: &Part) -> Vec<(Vec3, [f32; 2])> {
    let Some(f) = frame(c) else {
        return vec![([0.0; 3], [0.0; 2]); part.positions.len()];
    };
    (0..part.positions.len())
        .map(|v| {
            let x = part.positions[v];
            // The trunk's middle at this height.
            let s = f.spine_at(x[1]);
            let (rx, rz) = (x[0] - s[0] - f.middle[0], x[2] - s[1] - f.middle[1]);
            let r = (rx * rx + rz * rz).sqrt();
            if r < 1e-6 {
                return ([0.0; 3], [0.0; 2]);
            }
            let dir = [rx / r, 0.0, rz / r];
            let front = smoothstep(FRONT_FROM, FRONT_FULL, dir[2]);
            let trunk = f.trunk_weight(part, v);
            let y = x[1];
            let chest = smoothstep(f.s2_y, f.s3_y, y) * (1.0 - smoothstep(f.s3_y + 0.5 * (f.neck[1] - f.s3_y), f.neck[1], y));
            let abdomen = smoothstep(f.hip_y, f.hip_y + HIP_RAMP_M, y) * (1.0 - smoothstep(f.s2_y, f.s3_y, y));
            (dir, [chest * rib_around(dir[2]) * trunk, abdomen * front * trunk])
        })
        .collect()
}

/// The two targets' deltas for every part of a character file:
/// `None` for parts that do not move.
pub fn targets(c: &Character) -> Vec<Option<[Vec<Vec3>; 2]>> {
    let raw: Vec<Vec<(Vec3, [f32; 2])>> = c.parts.iter().map(|p| raw_field(c, p)).collect();
    // The peak over every opaque layer: the raw field depends on direction,
    // height and skin weight, not on depth, so skin and the clothes over it
    // share it, and a body mesh cut away under its clothes still has one.
    let mut peak = [0.0f32; 2];
    for (_, w) in c.parts.iter().zip(&raw).filter(|(p, _)| !p.alpha_mask).flat_map(|(_, r)| r) {
        peak[0] = peak[0].max(w[0]);
        peak[1] = peak[1].max(w[1]);
    }
    raw.iter()
        .map(|field| {
            if peak[0] <= 0.0 || peak[1] <= 0.0 || field.iter().all(|(_, w)| w[0] <= 0.0 && w[1] <= 0.0) {
                return None;
            }
            let delta = |k: usize| -> Vec<Vec3> {
                field
                    .iter()
                    .map(|(d, w)| {
                        let s = (w[k] / peak[k]).min(1.0) * BREATH_REF_M;
                        [d[0] * s, d[1] * s, d[2] * s]
                    })
                    .collect()
            };
            Some([delta(0), delta(1)])
        })
        .collect()
}

#[derive(Debug)]
pub struct GlbError(pub String);

impl std::fmt::Display for GlbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for GlbError {}

fn e(m: impl Into<String>) -> GlbError {
    GlbError(m.into())
}

/// Split a .glb into its JSON and BIN chunks.
fn chunks(glb: &[u8]) -> Result<(serde_json::Value, Vec<u8>), GlbError> {
    let u32_at = |o: usize| -> Result<u32, GlbError> {
        glb.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(|| e("truncated glb"))
    };
    if glb.get(0..4) != Some(b"glTF") {
        return Err(e("not a glb"));
    }
    let json_len = u32_at(12)? as usize;
    let json: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len]).map_err(|x| e(format!("glb json: {x}")))?;
    let bin_off = 20 + json_len;
    let bin_len = u32_at(bin_off)? as usize;
    Ok((json, glb[bin_off + 8..bin_off + 8 + bin_len].to_vec()))
}

fn assemble(json: &serde_json::Value, bin: &[u8]) -> Vec<u8> {
    let mut j = serde_json::to_vec(json).expect("json");
    while j.len() % 4 != 0 {
        j.push(b' ');
    }
    let mut b = bin.to_vec();
    while b.len() % 4 != 0 {
        b.push(0);
    }
    let total = 12 + 8 + j.len() + 8 + b.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(j.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&j);
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&b);
    out
}

/// The .glb with the breathing targets added to every moving primitive.
/// Refuses a file that already has morph targets.
pub fn add_targets(glb: &[u8]) -> Result<Vec<u8>, GlbError> {
    let c = Character::from_glb(glb).map_err(|x| e(x.0))?;
    if c.parts.iter().any(|p| !p.morphs.is_empty()) {
        return Err(e("the file already has morph targets (add them to a fresh export)"));
    }
    let deltas = targets(&c);
    let (mut json, mut bin) = chunks(glb)?;
    // Parts come in node order, one per primitive; match them by mesh name.
    let mut by_mesh: std::collections::HashMap<String, Vec<usize>> = std::collections::HashMap::new();
    for (i, p) in c.parts.iter().enumerate() {
        by_mesh.entry(p.mesh.clone()).or_default().push(i);
    }
    let meshes = json["meshes"].as_array().cloned().ok_or_else(|| e("no meshes"))?;
    let mut views = json["bufferViews"].as_array().cloned().unwrap_or_default();
    let mut accessors = json["accessors"].as_array().cloned().unwrap_or_default();
    // A packed file (KHR_mesh_quantization) stores each mesh in quantized units
    // and puts the dequantization (uniform scale, offset) on its node: deltas,
    // computed in metres, are written in those units (the scale only). A plain
    // file's mesh nodes have scale 1.
    let mut mesh_scale: std::collections::HashMap<u64, f32> = std::collections::HashMap::new();
    for n in json["nodes"].as_array().into_iter().flatten() {
        if let Some(m) = n["mesh"].as_u64() {
            let s = n["scale"].as_array().and_then(|s| s.first()).and_then(|x| x.as_f64()).unwrap_or(1.0) as f32;
            mesh_scale.insert(m, s);
        }
    }
    let mut new_meshes = Vec::new();
    for (mi, mut mesh) in meshes.into_iter().enumerate() {
        let unit = mesh_scale.get(&(mi as u64)).copied().unwrap_or(1.0);
        if !(unit > 0.0) {
            return Err(e(format!("mesh {mi}: its node's scale {unit} is not a dequantization")));
        }
        let name = mesh["name"].as_str().unwrap_or("").to_string();
        let parts = by_mesh.get(&name).cloned().unwrap_or_default();
        let prims = mesh["primitives"].as_array().cloned().unwrap_or_default();
        if prims.len() != parts.len() {
            return Err(e(format!("mesh {name}: {} primitives but {} parts", prims.len(), parts.len())));
        }
        let mut moved = false;
        let mut new_prims = Vec::new();
        for (mut prim, &pi) in prims.into_iter().zip(&parts) {
            if let Some(d) = &deltas[pi] {
                let mut targets = Vec::new();
                for field in d {
                    accessors.push(sparse_vec3(field, unit, &mut bin, &mut views));
                    targets.push(serde_json::json!({"POSITION": accessors.len() - 1}));
                }
                prim["targets"] = serde_json::Value::Array(targets);
                moved = true;
            }
            new_prims.push(prim);
        }
        if moved {
            mesh["primitives"] = serde_json::Value::Array(new_prims);
            mesh["weights"] = serde_json::json!([0.0, 0.0]);
            let mut extras = mesh.get("extras").cloned().unwrap_or_else(|| serde_json::json!({}));
            extras["targetNames"] = serde_json::json!([CHEST, ABDOMEN]);
            mesh["extras"] = extras;
        }
        new_meshes.push(mesh);
    }
    json["meshes"] = serde_json::Value::Array(new_meshes);
    json["bufferViews"] = serde_json::Value::Array(views);
    json["accessors"] = serde_json::Value::Array(accessors);
    let padded = bin.len().div_ceil(4) * 4;
    json["buffers"][0]["byteLength"] = serde_json::json!(padded);
    Ok(assemble(&json, &bin))
}

/// The .glb without its breathing targets: the inverse of [`add_targets`],
/// so a file whose targets an older field or writer made can be given new
/// ones. `add_targets` appends its accessors, buffer views and bytes after
/// the file's own, so they come off the end. Refuses morph targets with
/// other names, and target data that is not that suffix of the file.
pub fn strip_targets(glb: &[u8]) -> Result<Vec<u8>, GlbError> {
    let (mut json, mut bin) = chunks(glb)?;
    let mut target_accessors = std::collections::BTreeSet::new();
    for mesh in json["meshes"].as_array_mut().into_iter().flatten() {
        let named = mesh["extras"]["targetNames"].clone();
        let prims = mesh["primitives"].as_array_mut().ok_or_else(|| e("a mesh without primitives"))?;
        if !prims.iter().any(|p| p.get("targets").is_some()) {
            continue;
        }
        if named != serde_json::json!([CHEST, ABDOMEN]) {
            return Err(e(format!("morph targets {named} are not the breathing targets")));
        }
        for p in prims.iter_mut() {
            for t in p["targets"].as_array().into_iter().flatten() {
                for a in t.as_object().into_iter().flatten().map(|(_, a)| a) {
                    target_accessors.insert(a.as_u64().ok_or_else(|| e("a target accessor index"))? as usize);
                }
            }
            if let Some(o) = p.as_object_mut() {
                o.remove("targets");
            }
        }
        let m = mesh.as_object_mut().expect("a mesh is an object");
        m.remove("weights");
        if let Some(x) = m.get_mut("extras").and_then(|x| x.as_object_mut()) {
            x.remove("targetNames");
            if x.is_empty() {
                m.remove("extras");
            }
        }
    }
    let Some(&first) = target_accessors.first() else {
        return Ok(glb.to_vec());
    };
    let accessors = json["accessors"].as_array().cloned().unwrap_or_default();
    if target_accessors.len() != accessors.len() - first {
        return Err(e("the breathing targets are not the file's last accessors"));
    }
    let view_of = |v: &serde_json::Value| v.as_u64().map(|x| x as usize);
    let mut target_views = std::collections::BTreeSet::new();
    for a in &accessors[first..] {
        for v in [&a["bufferView"], &a["sparse"]["indices"]["bufferView"], &a["sparse"]["values"]["bufferView"]] {
            target_views.extend(view_of(v));
        }
    }
    let views = json["bufferViews"].as_array().cloned().unwrap_or_default();
    let first_view = target_views.first().copied().unwrap_or(views.len());
    if target_views.len() != views.len() - first_view {
        return Err(e("the breathing targets' buffer views are not the file's last"));
    }
    // Nothing else may point into what comes off.
    let mut others: Vec<&serde_json::Value> = accessors[..first].iter().flat_map(|a| [&a["bufferView"], &a["sparse"]["indices"]["bufferView"], &a["sparse"]["values"]["bufferView"]]).collect();
    others.extend(json["images"].as_array().into_iter().flatten().map(|i| &i["bufferView"]));
    if others.into_iter().filter_map(view_of).any(|v| v >= first_view) {
        return Err(e("a buffer view the breathing targets use is shared"));
    }
    let mut cut = bin.len();
    for v in &views[first_view..] {
        if v["buffer"].as_u64() != Some(0) {
            return Err(e("a breathing target outside the binary chunk"));
        }
        cut = cut.min(v["byteOffset"].as_u64().unwrap_or(0) as usize);
    }
    json["accessors"] = serde_json::Value::Array(accessors[..first].to_vec());
    json["bufferViews"] = serde_json::Value::Array(views[..first_view].to_vec());
    bin.truncate(cut);
    json["buffers"][0]["byteLength"] = serde_json::json!(bin.len().div_ceil(4) * 4);
    Ok(assemble(&json, &bin))
}

/// A delta smaller than this (m, at the 1 cm reference) is stored as zero:
/// a tenth of a micrometre, far under any sensor's resolution and under
/// `vigil_body breath --check`'s 1 µm tolerance [D].
pub const SPARSE_EPS_M: f32 = 1e-7;

/// One morph target as a glTF sparse accessor: implicit zeros (no base
/// buffer view) with only the vertices that move stored, as their indices
/// (u16, or u32 past 65 535 vertices) and float deltas in the mesh's units.
/// The breathing field is zero off the trunk, so this keeps a fraction of
/// the vertices. With none moving it stores vertex 0 alone (its delta is
/// below `SPARSE_EPS_M`): an accessor with neither a buffer view nor
/// `sparse` is valid glTF, but the gltf crate reads it as absent and some
/// three.js versions as null.
fn sparse_vec3(field: &[Vec3], unit: f32, bin: &mut Vec<u8>, views: &mut Vec<serde_json::Value>) -> serde_json::Value {
    let align = |bin: &mut Vec<u8>| {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
    };
    let mut moving: Vec<usize> = (0..field.len()).filter(|&i| field[i].iter().any(|x| x.abs() > SPARSE_EPS_M)).collect();
    if moving.is_empty() && !field.is_empty() {
        moving.push(0);
    }
    // min and max over every element, the implicit zeros included.
    let (mut lo, mut hi) = ([0.0f32; 3], [0.0f32; 3]);
    let mut acc = serde_json::json!({"componentType": 5126, "count": field.len(), "type": "VEC3"});
    if !moving.is_empty() {
        let wide = field.len() > usize::from(u16::MAX);
        align(bin);
        let at = bin.len();
        for &i in &moving {
            if wide {
                bin.extend_from_slice(&(i as u32).to_le_bytes());
            } else {
                bin.extend_from_slice(&(i as u16).to_le_bytes());
            }
        }
        views.push(serde_json::json!({"buffer": 0, "byteOffset": at, "byteLength": bin.len() - at}));
        let indices = views.len() - 1;
        align(bin);
        let at = bin.len();
        for &i in &moving {
            for k in 0..3 {
                let x = field[i][k] / unit;
                bin.extend_from_slice(&x.to_le_bytes());
                lo[k] = lo[k].min(x);
                hi[k] = hi[k].max(x);
            }
        }
        views.push(serde_json::json!({"buffer": 0, "byteOffset": at, "byteLength": bin.len() - at}));
        acc["sparse"] = serde_json::json!({
            "count": moving.len(),
            "indices": {"bufferView": indices, "componentType": if wide { 5125 } else { 5123 }},
            "values": {"bufferView": views.len() - 1}
        });
    }
    acc["min"] = serde_json::json!(lo);
    acc["max"] = serde_json::json!(hi);
    acc
}

/// The support lift of every character's clips, beside manifest.json in the
/// humans directory: `{"characters": {name: {clip: [rib cage, abdomen]}}}`,
/// metres of lift per metre of excursion, from the character's lod0 file
/// (`vigil_body breath` writes it, `--check` recomputes it).
pub const LIFT_FILE: &str = "breath_lift.json";

/// The stored lifts are rounded to 1e-4 m/m: 1 µm at a 1 cm excursion.
pub fn round_lift(x: f32) -> f64 {
    (f64::from(x) * 1e4).round() / 1e4
}

/// The lift file's text for these characters (sorted, so the same assets
/// always give the same bytes).
pub fn lift_json(lifts: &std::collections::BTreeMap<String, std::collections::BTreeMap<String, [f32; 2]>>) -> String {
    let doc = serde_json::json!({
        "about": "Breathing support lift per clip (vigil-body breath::support_lift): metres the figure rises per metre of rib-cage and abdomen excursion so the skin resting on the support is not pushed into it. Written by `vigil_body breath`.",
        "characters": lifts.iter().map(|(c, clips)| {
            (c.clone(), serde_json::Value::Object(clips.iter().map(|(k, v)| (k.clone(), serde_json::json!([round_lift(v[0]), round_lift(v[1])]))).collect()))
        }).collect::<serde_json::Map<String, serde_json::Value>>(),
    });
    serde_json::to_string_pretty(&doc).expect("json") + "\n"
}

/// Torso skin rests on the support when it faces it (its outward normal
/// within 60° of straight down) [D]: a mattress conforms to the side lain
/// on, not only to the lowest points of a rigid figure.
pub const FACING_DOWN: f32 = 0.5;

/// ... and lies within this of the torso's lowest skin: how far a mattress
/// sinks under the heavy torso and conforms to the side lain on, which the
/// rigid figure cannot press [D] (on a side the lower flank's skin is 3–7 cm
/// above the rigid hip and shoulder). The same bound decides whether the
/// torso rests at all: its lowest skin within this of the clip's lowest
/// point, the trunk bound of tests/assets.rs `every_lying_clip_rests_on_the_mattress`.
pub const TORSO_REST_M: f32 = 0.07;

/// The support lift of every clip of a file: per metre of each breathing
/// excursion (rib cage, abdomen), how far the posed figure rises so the skin
/// resting on the support is not pushed into it.
///
/// The targets are defined in the body's frame and keep its back still,
/// which is the support constraint lying supine (the back rests on the
/// mattress). In any other posture the same field would drive the resting
/// skin into the support: prone, the front. A supported trunk cannot push
/// its volume change into the mattress, so the body rises instead: the
/// figure is lifted rigidly by the most any resting vertex would sink.
/// Prone on a rigid support the back alone carries the whole tidal volume
/// (optoelectronic plethysmography with back markers only, −1.7 ± 7.0 %
/// against a spirometer in 10 healthy adults; on a soft mattress about a
/// fifth went unseen at the back: Aliverti et al., Ann Biomed Eng
/// 2001;29:60–70, PMID 11219508); lying on a side the upper flank moves
/// about four times more than supine while the front abdomen keeps its
/// motion (Takashima et al., J Phys Ther Sci 2017;29:29–34, PMID 28210033).
/// The rigid lift (mattress incompressible against the breathing push) is
/// [D]: it is the rigid-support case, an upper bound on the back's share.
/// Linear in the excursions: each target's lift is its own worst resting
/// vertex's push, and the two add, which is the larger (no-penetration)
/// side of the true lift when their worst vertices differ.
///
/// Measured at each clip's first key, in the file's frame (glTF +Y up), on
/// the opaque parts. The figure is rigid and a mattress is not: it lets the
/// heavy torso sink and conforms to the side lain on, so a rigid lying
/// figure shows its torso a few centimetres above its lowest point. The
/// resting skin is the torso's ([`FACING_DOWN`], within [`TORSO_REST_M`] of
/// the clip's lowest point): prone the front, on a side the lower flank,
/// supine the back (which the field holds still). A torso farther up
/// (standing, sitting, kneeling) rests on nothing and gets no lift.
pub fn support_lift(c: &Character) -> std::collections::BTreeMap<String, [f32; 2]> {
    use crate::math::{compose, mul, transform_dir, transform_point};
    let mut out = std::collections::BTreeMap::new();
    let Some(f) = frame(c) else {
        return out;
    };
    for (i, clip) in c.clips.iter().enumerate() {
        let (t0, _) = crate::clip::key_span(clip);
        let local = crate::clip::mix(c, &[crate::clip::Layer { clip: i, time: t0, weight: 1.0 }]);
        let mut world: Vec<crate::math::Mat4> = Vec::with_capacity(c.nodes.len());
        for (k, n) in c.nodes.iter().enumerate() {
            let m = compose(local.t[k], local.r[k], local.s[k]);
            world.push(match n.parent {
                Some(p) => mul(&world[p], &m),
                None => m,
            });
        }
        let skin: Vec<crate::math::Mat4> = c.joints.iter().zip(&c.inverse_bind).map(|(&j, ibm)| mul(&world[j], ibm)).collect();
        let skinned = |part: &Part, v: usize, f: &dyn Fn(&crate::math::Mat4, Vec3) -> Vec3, x: Vec3| -> Vec3 {
            let w = crate::pose::normalized_weights(part.weights[v]);
            let j = part.joints[v];
            let mut o = [0.0f32; 3];
            for k in 0..4 {
                let y = f(&skin[j[k] as usize], x);
                for a in 0..3 {
                    o[a] += w[k] * y[a];
                }
            }
            o
        };
        let opaque: Vec<&Part> = c.parts.iter().filter(|p| !p.alpha_mask).collect();
        let heights: Vec<Vec<f32>> = opaque
            .iter()
            .map(|p| (0..p.positions.len()).map(|v| skinned(p, v, &|m, x| transform_point(m, x), p.positions[v])[1]).collect())
            .collect();
        let lowest = heights.iter().flatten().copied().fold(f32::INFINITY, f32::min);
        let torso = |p: &Part, v: usize| f.trunk_weight(p, v) >= 0.5;
        let torso_lowest = opaque
            .iter()
            .zip(&heights)
            .flat_map(|(p, h)| (0..p.positions.len()).filter(|&v| torso(p, v)).map(move |v| h[v]))
            .fold(f32::INFINITY, f32::min);
        let mut push = [0.0f32; 2];
        if torso_lowest - lowest > TORSO_REST_M {
            out.insert(clip.name.clone(), push);
            continue;
        }
        for (p, h) in opaque.iter().zip(&heights) {
            for (k, name) in [CHEST, ABDOMEN].into_iter().enumerate() {
                let Some(d) = p.morph(name) else { continue };
                for v in 0..p.positions.len() {
                    if !torso(p, v) || h[v] > torso_lowest + TORSO_REST_M {
                        continue;
                    }
                    let n = skinned(p, v, &|m, x| transform_dir(m, x), p.normals[v]);
                    let len = norm(n);
                    if !(len > 0.0) || n[1] / len > -FACING_DOWN {
                        continue;
                    }
                    // Weight 1 moves the region's peak by BREATH_REF_M; skinning is linear.
                    let dy = skinned(p, v, &|m, x| transform_dir(m, x), d[v])[1];
                    push[k] = push[k].max(-dy);
                }
            }
        }
        out.insert(clip.name.clone(), [push[0] / BREATH_REF_M, push[1] / BREATH_REF_M]);
    }
    out
}

/// Largest difference between a file's breathing targets and the ones this
/// module computes from its geometry now, m (`None`: the file has none).
pub fn target_error(c: &Character) -> Option<f32> {
    let want = targets(c);
    let mut worst = 0.0f32;
    let mut any = false;
    for (p, w) in c.parts.iter().zip(&want) {
        match (p.morph(CHEST), p.morph(ABDOMEN), w) {
            (Some(a), Some(b), Some(w)) => {
                any = true;
                for (have, want) in [(a, &w[0]), (b, &w[1])] {
                    for (x, y) in have.iter().zip(want.iter()) {
                        worst = worst.max(norm(crate::math::sub(*x, *y)));
                    }
                }
            }
            (None, None, None) => {}
            _ => return Some(f32::INFINITY),
        }
    }
    any.then_some(worst)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f32s(b: &[u8]) -> Vec<f32> {
        b.chunks(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect()
    }

    #[test]
    fn a_target_stores_only_the_vertices_that_move() {
        // Vertex 3 moves less than SPARSE_EPS_M: stored as zero.
        let field = [[0.0; 3], [0.0, 0.0, 0.004], [0.0; 3], [5e-8, 0.0, 0.0], [0.001, -0.002, 0.0]];
        let (mut bin, mut views) = (Vec::new(), Vec::new());
        let a = sparse_vec3(&field, 0.5, &mut bin, &mut views);
        assert!(a.get("bufferView").is_none(), "{a}");
        assert_eq!((a["count"].as_u64(), a["sparse"]["count"].as_u64()), (Some(5), Some(2)));
        assert_eq!(a["sparse"]["indices"]["componentType"].as_u64(), Some(5123));
        assert_eq!(bin[..4], [1, 0, 4, 0], "u16 indices of the moving vertices");
        // Their deltas in the mesh's units (÷ the node scale 0.5).
        assert_eq!(f32s(&bin[4..28]), [0.0, 0.0, 0.008, 0.002, -0.004, 0.0]);
        assert_eq!(views.len(), 2);
        // min and max include the implicit zeros.
        assert!(a["min"][1].as_f64().unwrap() < 0.0 && a["min"][2].as_f64() == Some(0.0), "{a}");
        // Nothing moves: still sparse, vertex 0 stored as zero (readers drop an
        // accessor with neither a buffer view nor a sparse block).
        let still = sparse_vec3(&[[0.0; 3]; 3], 1.0, &mut bin, &mut views);
        assert!(still.get("bufferView").is_none(), "{still}");
        assert_eq!(still["sparse"]["count"].as_u64(), Some(1), "{still}");
        assert_eq!(views.len(), 4);
    }

    #[test]
    fn a_large_part_indexes_with_u32() {
        let mut field = vec![[0.0f32; 3]; 70_000];
        field[69_999] = [0.0, 0.003, 0.0];
        let (mut bin, mut views) = (Vec::new(), Vec::new());
        let a = sparse_vec3(&field, 1.0, &mut bin, &mut views);
        assert_eq!(a["sparse"]["indices"]["componentType"].as_u64(), Some(5125));
        assert_eq!(u32::from_le_bytes(bin[..4].try_into().unwrap()), 69_999);
    }
}
