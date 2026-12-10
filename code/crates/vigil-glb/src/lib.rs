//! Read the asset pipeline's compressed GLBs as plain glTF 2.0.
//!
//! Every GLB the simulator and the website share (people in
//! `assets/humans`, rooms and furniture in `assets/scene`) is packed once by
//! `tools/assets/pack_glb.py` (gltfpack 1.3): geometry and animation buffers
//! with `EXT_meshopt_compression`, vertex attributes quantized with
//! `KHR_mesh_quantization`. The website decodes them with three.js's
//! MeshoptDecoder (meshoptimizer compiled to WebAssembly); [`decode`] does
//! the same with meshoptimizer 1.3 itself (the `meshopt` crate vendors the
//! same version gltfpack 1.3 encodes with), so both read the same numbers.
//!
//! [`decode`] returns an equivalent GLB without either extension, so any
//! glTF reader (vigil-body's, via the `gltf` crate) can load it:
//! - meshopt buffer views are decoded (vertex, triangle and index-sequence
//!   modes; octahedral, quaternion, exponential and colour filters) into one
//!   plain binary buffer;
//! - quantized POSITION, NORMAL, TANGENT and TEXCOORD accessors are expanded
//!   to 32-bit floats with the glTF 2.0 normalization rules (§3.11), so each
//!   value is exactly the one the spec defines. JOINTS, WEIGHTS, COLOR,
//!   indices and normalized animation rotations stay as stored: core glTF
//!   allows them and readers handle them.
//!
//! Node transforms (which carry KHR_mesh_quantization's dequantization
//! scale and offset) and images are not touched.

use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fmt;

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;
const MESHOPT: &str = "EXT_meshopt_compression";
const QUANT: &str = "KHR_mesh_quantization";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlbError(pub String);

impl fmt::Display for GlbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GLB: {}", self.0)
    }
}

impl std::error::Error for GlbError {}

fn err<T>(msg: impl Into<String>) -> Result<T, GlbError> {
    Err(GlbError(msg.into()))
}

/// A GLB split into its JSON document and binary chunk.
pub struct Glb {
    pub json: Value,
    pub bin: Vec<u8>,
}

impl Glb {
    pub fn parse(bytes: &[u8]) -> Result<Glb, GlbError> {
        let u32_at = |o: usize| -> Result<u32, GlbError> {
            bytes
                .get(o..o + 4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .ok_or_else(|| GlbError("truncated".into()))
        };
        if u32_at(0)? != GLB_MAGIC {
            return err("not a GLB (bad magic)");
        }
        if u32_at(4)? != 2 {
            return err(format!("GLB version {} (only 2 is supported)", u32_at(4)?));
        }
        let total = (u32_at(8)? as usize).min(bytes.len());
        let (mut json, mut bin) = (None, Vec::new());
        let mut at = 12;
        while at + 8 <= total {
            let len = u32_at(at)? as usize;
            let kind = u32_at(at + 4)?;
            let data = bytes.get(at + 8..at + 8 + len).ok_or_else(|| GlbError("chunk past the end".into()))?;
            match kind {
                CHUNK_JSON => {
                    json = Some(serde_json::from_slice(data).map_err(|e| GlbError(format!("JSON chunk: {e}")))?)
                }
                CHUNK_BIN if bin.is_empty() => bin = data.to_vec(),
                _ => {}
            }
            at += 8 + len;
        }
        Ok(Glb {
            json: json.ok_or_else(|| GlbError("no JSON chunk".into()))?,
            bin,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut json = serde_json::to_vec(&self.json).expect("a serde_json::Value always serializes");
        while json.len() % 4 != 0 {
            json.push(b' ');
        }
        let mut bin = self.bin.clone();
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let total = 12 + 8 + json.len() + if bin.is_empty() { 0 } else { 8 + bin.len() };
        let mut out = Vec::with_capacity(total);
        out.extend(GLB_MAGIC.to_le_bytes());
        out.extend(2u32.to_le_bytes());
        out.extend((total as u32).to_le_bytes());
        out.extend((json.len() as u32).to_le_bytes());
        out.extend(CHUNK_JSON.to_le_bytes());
        out.extend(json);
        if !bin.is_empty() {
            out.extend((bin.len() as u32).to_le_bytes());
            out.extend(CHUNK_BIN.to_le_bytes());
            out.extend(bin);
        }
        out
    }

    fn uses(&self, ext: &str) -> bool {
        self.json["extensionsUsed"]
            .as_array()
            .is_some_and(|a| a.iter().any(|e| e.as_str() == Some(ext)))
    }
}

/// Does this GLB use either compression extension?
pub fn is_compressed(bytes: &[u8]) -> bool {
    Glb::parse(bytes).is_ok_and(|g| g.uses(MESHOPT) || g.uses(QUANT))
}

/// The same asset as a plain GLB (see the crate docs). A GLB that uses
/// neither extension is returned unchanged.
pub fn decode(bytes: &[u8]) -> Result<Vec<u8>, GlbError> {
    let glb = Glb::parse(bytes)?;
    if !glb.uses(MESHOPT) && !glb.uses(QUANT) {
        return Ok(bytes.to_vec());
    }
    Ok(decode_glb(glb)?.to_bytes())
}

fn usize_of(v: &Value, key: &str) -> Result<usize, GlbError> {
    v[key]
        .as_u64()
        .map(|x| x as usize)
        .ok_or_else(|| GlbError(format!("missing integer {key:?}")))
}

fn usize_or(v: &Value, key: &str, default: usize) -> usize {
    v[key].as_u64().map_or(default, |x| x as usize)
}

/// Decode one EXT_meshopt_compression buffer view's data.
fn meshopt_view(ext: &Value, src: &[u8]) -> Result<Vec<u8>, GlbError> {
    let count = usize_of(ext, "count")?;
    let stride = usize_of(ext, "byteStride")?;
    let mode = ext["mode"].as_str().unwrap_or("");
    let filter = ext["filter"].as_str().unwrap_or("NONE");
    let mut out = vec![0u8; count * stride];
    let rc = match mode {
        // SAFETY: `out` holds count * stride bytes, which is what each decoder
        // writes for these arguments; the decoders bound-check their input
        // (meshoptimizer: "safe to use for untrusted input").
        "ATTRIBUTES" => unsafe {
            meshopt::ffi::meshopt_decodeVertexBuffer(out.as_mut_ptr().cast(), count, stride, src.as_ptr(), src.len())
        },
        "TRIANGLES" => unsafe {
            meshopt::ffi::meshopt_decodeIndexBuffer(out.as_mut_ptr().cast(), count, stride, src.as_ptr(), src.len())
        },
        "INDICES" => unsafe {
            meshopt::ffi::meshopt_decodeIndexSequence(out.as_mut_ptr().cast(), count, stride, src.as_ptr(), src.len())
        },
        m => return err(format!("meshopt mode {m:?}")),
    };
    if rc != 0 {
        return err(format!("meshopt {mode} decode failed ({rc})"));
    }
    let check = |ok: bool| if ok { Ok(()) } else { err(format!("{filter} filter with stride {stride}")) };
    match filter {
        "NONE" => {}
        // SAFETY: as above; the filters work in place on count * stride bytes.
        "OCTAHEDRAL" => {
            check(stride == 4 || stride == 8)?;
            unsafe { meshopt::ffi::meshopt_decodeFilterOct(out.as_mut_ptr().cast(), count, stride) }
        }
        "QUATERNION" => {
            check(stride == 8)?;
            unsafe { meshopt::ffi::meshopt_decodeFilterQuat(out.as_mut_ptr().cast(), count, stride) }
        }
        "EXPONENTIAL" => {
            check(stride % 4 == 0)?;
            unsafe { meshopt::ffi::meshopt_decodeFilterExp(out.as_mut_ptr().cast(), count, stride) }
        }
        "COLOR" => {
            check(stride == 4 || stride == 8)?;
            unsafe { meshopt::ffi::meshopt_decodeFilterColor(out.as_mut_ptr().cast(), count, stride) }
        }
        f => return err(format!("meshopt filter {f:?}")),
    }
    Ok(out)
}

fn align(bin: &mut Vec<u8>, to: usize) {
    while bin.len() % to != 0 {
        bin.push(0);
    }
}

fn components(ty: &str) -> Result<usize, GlbError> {
    Ok(match ty {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT2" => 4,
        "MAT3" => 9,
        "MAT4" => 16,
        t => return err(format!("accessor type {t:?}")),
    })
}

/// Component type → (bytes, reader of one component as f64, normalization divisor).
fn component(ct: u64) -> Result<(usize, fn(&[u8]) -> f64, f64), GlbError> {
    Ok(match ct {
        5120 => (1, |b| b[0] as i8 as f64, 127.0),
        5121 => (1, |b| b[0] as f64, 255.0),
        5122 => (2, |b| i16::from_le_bytes([b[0], b[1]]) as f64, 32767.0),
        5123 => (2, |b| u16::from_le_bytes([b[0], b[1]]) as f64, 65535.0),
        5125 => (4, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64, 4_294_967_295.0),
        5126 => (4, |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64, 1.0),
        c => return err(format!("component type {c}")),
    })
}

/// glTF 2.0 §3.11: a normalized signed value is max(c / (2^(n-1) - 1), -1),
/// an unsigned one c / (2^n - 1); an unnormalized integer is its value.
fn dequantize(raw: f64, ct: u64, divisor: f64, normalized: bool) -> f32 {
    if !normalized || ct == 5126 {
        return raw as f32;
    }
    let v = raw / divisor;
    (if matches!(ct, 5120 | 5122) { v.max(-1.0) } else { v }) as f32
}

fn decode_glb(mut glb: Glb) -> Result<Glb, GlbError> {
    let doc = &mut glb.json;
    // 1. Every buffer view's bytes, decoded where compressed, into one new buffer.
    let views = doc["bufferViews"].as_array().cloned().unwrap_or_default();
    let mut bin = Vec::new();
    let mut new_views = Vec::with_capacity(views.len());
    for (i, v) in views.iter().enumerate() {
        let data = if let Some(ext) = v["extensions"].get(MESHOPT) {
            if usize_or(ext, "buffer", 0) != 0 {
                return err(format!("bufferView {i}: meshopt data outside the GLB's binary chunk"));
            }
            let off = usize_or(ext, "byteOffset", 0);
            let len = usize_of(ext, "byteLength")?;
            let src = glb.bin.get(off..off + len).ok_or_else(|| GlbError(format!("bufferView {i}: past the binary chunk")))?;
            meshopt_view(ext, src)?
        } else {
            if usize_or(v, "buffer", 0) != 0 {
                return err(format!("bufferView {i}: data outside the GLB's binary chunk"));
            }
            let off = usize_or(v, "byteOffset", 0);
            let len = usize_of(v, "byteLength")?;
            glb.bin
                .get(off..off + len)
                .ok_or_else(|| GlbError(format!("bufferView {i}: past the binary chunk")))?
                .to_vec()
        };
        align(&mut bin, 16);
        let mut nv = v.clone();
        let obj = nv.as_object_mut().ok_or_else(|| GlbError(format!("bufferView {i} is not an object")))?;
        if let Some(ext) = v["extensions"].get(MESHOPT) {
            if ext["mode"] == "ATTRIBUTES" {
                obj.insert("byteStride".into(), ext["byteStride"].clone());
            }
        }
        if let Some(exts) = obj.get_mut("extensions").and_then(Value::as_object_mut) {
            exts.remove(MESHOPT);
            if exts.is_empty() {
                obj.remove("extensions");
            }
        }
        obj.insert("buffer".into(), json!(0));
        obj.insert("byteOffset".into(), json!(bin.len()));
        obj.insert("byteLength".into(), json!(data.len()));
        bin.extend(data);
        new_views.push(nv);
    }
    doc["bufferViews"] = Value::Array(new_views);

    // 2. Quantized vertex attributes → f32 (each accessor once).
    let mut targets: Vec<usize> = Vec::new();
    for mesh in doc["meshes"].as_array().into_iter().flatten() {
        for prim in mesh["primitives"].as_array().into_iter().flatten() {
            let sets = std::iter::once(&prim["attributes"]).chain(prim["targets"].as_array().into_iter().flatten());
            for attrs in sets {
                for (name, acc) in attrs.as_object().into_iter().flatten() {
                    let float_semantic = name == "POSITION"
                        || name == "NORMAL"
                        || name == "TANGENT"
                        || name.starts_with("TEXCOORD_");
                    if let (true, Some(a)) = (float_semantic, acc.as_u64()) {
                        targets.push(a as usize);
                    }
                }
            }
        }
    }
    targets.sort_unstable();
    targets.dedup();
    let mut converted: HashMap<usize, usize> = HashMap::new();
    for a in targets {
        let acc = doc["accessors"][a].clone();
        let ct = acc["componentType"].as_u64().unwrap_or(5126);
        if ct == 5126 {
            continue;
        }
        if acc.get("sparse").is_some() {
            return err(format!("accessor {a}: sparse quantized accessors are not supported"));
        }
        let n = components(acc["type"].as_str().unwrap_or(""))?;
        let count = usize_of(&acc, "count")?;
        let normalized = acc["normalized"].as_bool().unwrap_or(false);
        let (size, read, divisor) = component(ct)?;
        let view = usize_of(&acc, "bufferView")?;
        let bv = &doc["bufferViews"][view];
        let stride = usize_or(bv, "byteStride", n * size);
        let base = usize_or(bv, "byteOffset", 0) + usize_or(&acc, "byteOffset", 0);
        let mut floats = Vec::with_capacity(count * n * 4);
        for e in 0..count {
            for c in 0..n {
                let o = base + e * stride + c * size;
                let raw = read(bin.get(o..o + size).ok_or_else(|| GlbError(format!("accessor {a}: past its buffer view")))?);
                floats.extend(dequantize(raw, ct, divisor, normalized).to_le_bytes());
            }
        }
        align(&mut bin, 16);
        let new_view = doc["bufferViews"].as_array().map_or(0, Vec::len);
        doc["bufferViews"]
            .as_array_mut()
            .expect("bufferViews is an array")
            .push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": floats.len()}));
        bin.extend(floats);
        let mut na: Map<String, Value> = acc.as_object().cloned().unwrap_or_default();
        na.insert("bufferView".into(), json!(new_view));
        na.insert("byteOffset".into(), json!(0));
        na.insert("componentType".into(), json!(5126));
        na.remove("normalized");
        for key in ["min", "max"] {
            if let Some(vals) = na.get(key).and_then(Value::as_array).cloned() {
                let f: Vec<Value> = vals
                    .iter()
                    .map(|x| json!(dequantize(x.as_f64().unwrap_or(0.0), ct, divisor, normalized) as f64))
                    .collect();
                na.insert(key.into(), Value::Array(f));
            }
        }
        doc["accessors"][a] = Value::Object(na);
        converted.insert(a, new_view);
    }

    // 3. One buffer, no compression extensions left.
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    for key in ["extensionsUsed", "extensionsRequired"] {
        if let Some(list) = doc.get_mut(key).and_then(Value::as_array_mut) {
            list.retain(|e| e.as_str() != Some(MESHOPT) && e.as_str() != Some(QUANT));
            if list.is_empty() {
                doc.as_object_mut().expect("glTF root is an object").remove(key);
            }
        }
    }
    glb.bin = bin;
    Ok(glb)
}

#[cfg(test)]
mod tests;
