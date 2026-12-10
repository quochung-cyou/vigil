//! A packed scene GLB as triangle lists in the canonical asset frame.
//!
//! vigil-glb decodes the file (meshopt and quantization undone, with
//! meshoptimizer 1.3 itself); this walks the node tree, applies each node's
//! transform (gltfpack puts the dequantization there) and turns glTF Y up
//! into the canonical Z up frame: canonical (x, y, z) = glTF (x, -z, y).

use serde_json::Value;

/// One primitive: a node's triangles of one material.
#[derive(Clone, Debug)]
pub struct Prim {
    pub node: String,
    pub gltf_material: String,
    pub positions: Vec<[f64; 3]>,
    pub normals: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

type M4 = [[f64; 4]; 4];

const ID: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

fn mul(a: &M4, b: &M4) -> M4 {
    let mut m = [[0.0; 4]; 4];
    for (r, row) in m.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    m
}

fn f(v: &Value) -> Result<f64, String> {
    v.as_f64().ok_or_else(|| format!("expected a number, got {v}"))
}

/// A node's local matrix (row-major), from `matrix` or TRS.
fn local(n: &Value) -> Result<M4, String> {
    if let Some(m) = n.get("matrix").and_then(Value::as_array) {
        let m: Vec<f64> = m.iter().map(f).collect::<Result<_, _>>()?;
        if m.len() != 16 {
            return Err("node matrix is not 4x4".into());
        }
        // glTF stores column-major.
        let mut out = [[0.0; 4]; 4];
        for (c, col) in m.chunks(4).enumerate() {
            for (r, v) in col.iter().enumerate() {
                out[r][c] = *v;
            }
        }
        return Ok(out);
    }
    let vec = |k: &str, d: &[f64]| -> Result<Vec<f64>, String> {
        match n.get(k).and_then(Value::as_array) {
            Some(a) => a.iter().map(f).collect(),
            None => Ok(d.to_vec()),
        }
    };
    let t = vec("translation", &[0.0, 0.0, 0.0])?;
    let q = vec("rotation", &[0.0, 0.0, 0.0, 1.0])?;
    let s = vec("scale", &[1.0, 1.0, 1.0])?;
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let r = [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ];
    let mut m = ID;
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = r[i][j] * s[j];
        }
        m[i][3] = t[i];
    }
    Ok(m)
}

struct Doc<'a> {
    js: &'a Value,
    bin: &'a [u8],
}

impl Doc<'_> {
    fn get(&self, k: &str, i: usize) -> Result<&Value, String> {
        self.js.get(k).and_then(|a| a.get(i)).ok_or_else(|| format!("{k}[{i}] missing"))
    }

    fn uint(v: &Value, k: &str) -> Option<usize> {
        v.get(k).and_then(Value::as_u64).map(|x| x as usize)
    }

    /// (bytes of the accessor's elements, element stride, count, component type, components)
    fn accessor(&self, i: usize) -> Result<(&[u8], usize, usize, u64, usize), String> {
        let a = self.get("accessors", i)?;
        let count = Self::uint(a, "count").ok_or("accessor without count")?;
        let ct = a.get("componentType").and_then(Value::as_u64).ok_or("accessor without componentType")?;
        let comps = match a.get("type").and_then(Value::as_str) {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            t => return Err(format!("accessor type {t:?}")),
        };
        let size = match ct {
            5126 | 5125 => 4,
            5123 | 5122 => 2,
            5121 | 5120 => 1,
            _ => return Err(format!("component type {ct}")),
        };
        let vi = Self::uint(a, "bufferView").ok_or("sparse or empty accessors are not read")?;
        let v = self.get("bufferViews", vi)?;
        if Self::uint(v, "buffer").unwrap_or(0) != 0 {
            return Err("only the GLB's own buffer is read".into());
        }
        let start = Self::uint(v, "byteOffset").unwrap_or(0) + Self::uint(a, "byteOffset").unwrap_or(0);
        let stride = Self::uint(v, "byteStride").unwrap_or(size * comps);
        let end = start + stride * count.saturating_sub(1) + size * comps;
        let bytes = self.bin.get(start..end).ok_or("accessor outside the binary chunk")?;
        Ok((bytes, stride, count, ct, comps))
    }

    fn vec3_f32(&self, i: usize) -> Result<Vec<[f64; 3]>, String> {
        let (b, stride, count, ct, comps) = self.accessor(i)?;
        if ct != 5126 || comps != 3 {
            return Err(format!("accessor {i}: expected float VEC3 after decoding, got type {ct} x{comps}"));
        }
        Ok((0..count)
            .map(|k| {
                let o = k * stride;
                let c = |j: usize| f32::from_le_bytes(b[o + 4 * j..o + 4 * j + 4].try_into().unwrap()) as f64;
                [c(0), c(1), c(2)]
            })
            .collect())
    }

    fn indices(&self, i: usize) -> Result<Vec<u32>, String> {
        let (b, stride, count, ct, comps) = self.accessor(i)?;
        if comps != 1 {
            return Err("indices are not scalar".into());
        }
        Ok((0..count)
            .map(|k| {
                let o = k * stride;
                match ct {
                    5125 => u32::from_le_bytes(b[o..o + 4].try_into().unwrap()),
                    5123 => u16::from_le_bytes(b[o..o + 2].try_into().unwrap()) as u32,
                    _ => b[o] as u32,
                }
            })
            .collect())
    }
}

/// Every triangle primitive of a (packed or plain) GLB, in the canonical frame.
pub fn read(bytes: &[u8]) -> Result<Vec<Prim>, String> {
    let plain = vigil_glb::decode(bytes).map_err(|e| e.to_string())?;
    let glb = vigil_glb::Glb::parse(&plain).map_err(|e| e.to_string())?;
    let doc = Doc { js: &glb.json, bin: &glb.bin };
    let scene = Doc::uint(doc.js, "scene").unwrap_or(0);
    let roots: Vec<usize> = doc
        .get("scenes", scene)?
        .get("nodes")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_u64().map(|x| x as usize)).collect())
        .unwrap_or_default();
    // Y up to Z up: canonical = (x, -z, y).
    let yup: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]];
    let mut stack: Vec<(usize, M4)> = roots.into_iter().map(|n| (n, yup)).collect();
    let mut out = Vec::new();
    while let Some((ni, parent)) = stack.pop() {
        let node = doc.get("nodes", ni)?;
        let world = mul(&parent, &local(node)?);
        for c in node.get("children").and_then(Value::as_array).into_iter().flatten() {
            stack.push((c.as_u64().ok_or("bad child index")? as usize, world));
        }
        let Some(mi) = Doc::uint(node, "mesh") else { continue };
        let name = node.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let normal_m = normal_matrix(&world)?;
        for p in doc.get("meshes", mi)?.get("primitives").and_then(Value::as_array).into_iter().flatten() {
            if Doc::uint(p, "mode").unwrap_or(4) != 4 {
                return Err(format!("node {name}: only triangle primitives are read"));
            }
            let attrs = p.get("attributes").ok_or("primitive without attributes")?;
            let pos = doc.vec3_f32(Doc::uint(attrs, "POSITION").ok_or("primitive without POSITION")?)?;
            let nrm = doc.vec3_f32(Doc::uint(attrs, "NORMAL").ok_or_else(|| format!("node {name}: primitive without NORMAL"))?)?;
            let idx = match Doc::uint(p, "indices") {
                Some(i) => doc.indices(i)?,
                None => (0..pos.len() as u32).collect(),
            };
            if idx.len() % 3 != 0 || idx.iter().any(|&i| i as usize >= pos.len()) {
                return Err(format!("node {name}: bad index list"));
            }
            let material = match Doc::uint(p, "material") {
                Some(m) => doc.get("materials", m)?.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                None => String::new(),
            };
            out.push(Prim {
                node: name.clone(),
                gltf_material: material,
                positions: pos.iter().map(|v| apply(&world, v)).collect(),
                normals: nrm.iter().map(|v| unit(apply3(&normal_m, v))).collect(),
                triangles: idx.chunks(3).map(|t| [t[0], t[1], t[2]]).collect(),
            });
        }
    }
    Ok(out)
}

fn apply(m: &M4, v: &[f64; 3]) -> [f64; 3] {
    let r = |i: usize| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2] + m[i][3];
    [r(0), r(1), r(2)]
}

fn apply3(m: &[[f64; 3]; 3], v: &[f64; 3]) -> [f64; 3] {
    let r = |i: usize| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2];
    [r(0), r(1), r(2)]
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 0.0 { [v[0] / l, v[1] / l, v[2] / l] } else { v }
}

/// Inverse transpose of the upper 3x3 (normals under non-uniform scale).
fn normal_matrix(m: &M4) -> Result<[[f64; 3]; 3], String> {
    let a = |r: usize, c: usize| m[r][c];
    let det = a(0, 0) * (a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1)) - a(0, 1) * (a(1, 0) * a(2, 2) - a(1, 2) * a(2, 0))
        + a(0, 2) * (a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0));
    if det.abs() < 1e-18 {
        return Err("singular node transform".into());
    }
    // cofactor matrix / det = inverse transpose
    let cof = [
        [a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1), a(1, 2) * a(2, 0) - a(1, 0) * a(2, 2), a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0)],
        [a(0, 2) * a(2, 1) - a(0, 1) * a(2, 2), a(0, 0) * a(2, 2) - a(0, 2) * a(2, 0), a(0, 1) * a(2, 0) - a(0, 0) * a(2, 1)],
        [a(0, 1) * a(1, 2) - a(0, 2) * a(1, 1), a(0, 2) * a(1, 0) - a(0, 0) * a(1, 2), a(0, 0) * a(1, 1) - a(0, 1) * a(1, 0)],
    ];
    Ok(cof.map(|r| r.map(|v| v / det)))
}
