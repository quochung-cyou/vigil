//! The decoder against gltfpack's own output: Poly Haven's CC0
//! `wooden_table_02` packed three ways by gltfpack 1.3 (tests/fixtures):
//! `-noq` (no quantization, plain), `-c` (meshopt, no filters) and `-cc`
//! (meshopt with the octahedral filter on normals). Decoding a packed file
//! must give back the plain one's geometry to within its quantization step.

use super::*;

const PLAIN: &[u8] = include_bytes!("../tests/fixtures/table_plain.glb");
const PACKED: &[u8] = include_bytes!("../tests/fixtures/table_packed.glb");
const PACKED_CC: &[u8] = include_bytes!("../tests/fixtures/table_packed_cc.glb");

/// Float vectors of accessor `a` (the decoded file has only f32 vertex data).
fn floats(g: &Glb, a: usize) -> Vec<Vec<f32>> {
    let acc = &g.json["accessors"][a];
    assert_eq!(acc["componentType"], 5126, "accessor {a} is not f32 after decoding");
    let n = components(acc["type"].as_str().unwrap()).unwrap();
    let bv = &g.json["bufferViews"][acc["bufferView"].as_u64().unwrap() as usize];
    let stride = usize_or(bv, "byteStride", n * 4);
    let base = usize_or(bv, "byteOffset", 0) + usize_or(acc, "byteOffset", 0);
    (0..usize_of(acc, "count").unwrap())
        .map(|e| {
            (0..n)
                .map(|c| {
                    let o = base + e * stride + c * 4;
                    f32::from_le_bytes(g.bin[o..o + 4].try_into().unwrap())
                })
                .collect()
        })
        .collect()
}

fn indices(g: &Glb, a: usize) -> Vec<u32> {
    let acc = &g.json["accessors"][a];
    let (size, read, _) = component(acc["componentType"].as_u64().unwrap()).unwrap();
    let bv = &g.json["bufferViews"][acc["bufferView"].as_u64().unwrap() as usize];
    let base = usize_or(bv, "byteOffset", 0) + usize_or(acc, "byteOffset", 0);
    (0..usize_of(acc, "count").unwrap())
        .map(|e| read(&g.bin[base + e * size..base + (e + 1) * size]) as u32)
        .collect()
}

struct Mesh {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

/// The single primitive of the fixture with its node's scale and translation
/// applied to positions and the base-colour texture transform to UVs.
fn mesh(bytes: &[u8]) -> Mesh {
    let g = Glb::parse(&decode(bytes).unwrap()).unwrap();
    let prim = &g.json["meshes"][0]["primitives"][0];
    let attr = |k: &str| prim["attributes"][k].as_u64().unwrap() as usize;
    let node = &g.json["nodes"][0];
    let s = node["scale"].as_array().map_or([1.0; 3], |v| [0, 1, 2].map(|i| v[i].as_f64().unwrap() as f32));
    let t = node["translation"].as_array().map_or([0.0; 3], |v| [0, 1, 2].map(|i| v[i].as_f64().unwrap() as f32));
    let tt = &g.json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"]["KHR_texture_transform"];
    let pair = |v: &Value, d: f32| v.as_array().map_or([d; 2], |a| [a[0].as_f64().unwrap() as f32, a[1].as_f64().unwrap() as f32]);
    let (off, sc) = (pair(&tt["offset"], 0.0), pair(&tt["scale"], 1.0));
    Mesh {
        positions: floats(&g, attr("POSITION")).iter().map(|p| [0, 1, 2].map(|i| p[i] * s[i] + t[i])).collect(),
        normals: floats(&g, attr("NORMAL")).iter().map(|n| [n[0], n[1], n[2]]).collect(),
        uvs: floats(&g, attr("TEXCOORD_0")).iter().map(|u| [off[0] + u[0] * sc[0], off[1] + u[1] * sc[1]]).collect(),
        indices: indices(&g, prim["indices"].as_u64().unwrap() as usize),
    }
}

#[test]
fn a_plain_glb_is_returned_unchanged() {
    assert!(!is_compressed(PLAIN));
    assert_eq!(decode(PLAIN).unwrap(), PLAIN);
}

#[test]
fn decoding_removes_the_compression_extensions_only() {
    for packed in [PACKED, PACKED_CC] {
        assert!(is_compressed(packed));
        let g = Glb::parse(&decode(packed).unwrap()).unwrap();
        let used: Vec<&str> = g.json["extensionsUsed"].as_array().unwrap().iter().map(|e| e.as_str().unwrap()).collect();
        assert_eq!(used, ["KHR_texture_transform"], "{used:?}");
        assert_eq!(g.json["buffers"].as_array().unwrap().len(), 1);
        assert!(!is_compressed(&g.to_bytes()));
    }
}

#[test]
fn packed_geometry_matches_the_plain_file_within_its_quantization() {
    let plain = mesh(PLAIN);
    // gltfpack may reorder vertices and meshoptimizer's index codec rotates a
    // triangle's corners (keeping its winding), so triangles are matched by
    // their corner positions, under the three cyclic rotations, one to one.
    let corner_err = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (a[k] - b[k]).abs()).fold(0f32, f32::max);
    for (name, packed) in [("-c", PACKED), ("-cc", PACKED_CC)] {
        let m = mesh(packed);
        assert_eq!(m.indices.len(), plain.indices.len(), "{name}: triangle count");
        let mut used = vec![false; plain.indices.len() / 3];
        // 14-bit positions over the table's 1.134 m: one step is 6.9e-5 m.
        let mut worst = [0f32; 3];
        for t in m.indices.chunks_exact(3) {
            let best = plain
                .indices
                .chunks_exact(3)
                .enumerate()
                .filter(|(j, _)| !used[*j])
                .flat_map(|(j, q)| (0..3).map(move |r| (j, q, r)))
                .map(|(j, q, r)| {
                    let e = (0..3)
                        .map(|k| corner_err(m.positions[t[k] as usize], plain.positions[q[(k + r) % 3] as usize]))
                        .fold(0f32, f32::max);
                    (e, j, r)
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .expect("an unmatched plain triangle is left");
            let (dp, j, r) = best;
            used[j] = true;
            let q = &plain.indices[j * 3..j * 3 + 3];
            for k in 0..3 {
                let (i, p) = (t[k] as usize, q[(k + r) % 3] as usize);
                let len = |n: [f32; 3]| (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                let (a, b) = (m.normals[i], plain.normals[p]);
                let cos = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (len(a) * len(b));
                let du = (m.uvs[i][0] - plain.uvs[p][0]).abs().max((m.uvs[i][1] - plain.uvs[p][1]).abs());
                worst = [worst[0].max(dp), worst[1].max(cos.clamp(-1.0, 1.0).acos().to_degrees()), worst[2].max(du)];
            }
        }
        eprintln!("{name}: worst position {:.2e} m, normal {:.2}°, uv {:.2e}", worst[0], worst[1], worst[2]);
        assert!(worst[0] <= 7.0e-5, "{name}: position off by {} m", worst[0]);
        assert!(worst[1] <= 2.0, "{name}: normal off by {}°", worst[1]);
        assert!(worst[2] <= 1.0e-3, "{name}: uv off by {}", worst[2]);
    }
}

#[test]
fn normalization_follows_the_gltf_rules() {
    assert_eq!(dequantize(-128.0, 5120, 127.0, true), -1.0);
    assert_eq!(dequantize(127.0, 5120, 127.0, true), 1.0);
    assert_eq!(dequantize(65535.0, 5123, 65535.0, true), 1.0);
    assert_eq!(dequantize(300.0, 5123, 65535.0, false), 300.0);
}

#[test]
fn corrupt_input_is_an_error_not_a_crash() {
    assert!(decode(b"not a glb at all").is_err());
    let mut cut = PACKED.to_vec();
    cut.truncate(PACKED.len() / 2);
    assert!(decode(&cut).is_err());
}
