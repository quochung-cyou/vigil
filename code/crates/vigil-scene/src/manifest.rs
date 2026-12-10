//! assets/scene/manifest.json (tools/scene/publish.py), read as written.

use serde::Deserialize;
use std::collections::BTreeMap;

pub const FORMAT: &str = "vigil-scene/1";

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub format: String,
    pub generator: String,
    pub frame: String,
    pub fit: FitRule,
    pub materials: BTreeMap<String, Material>,
    pub assets: Vec<Asset>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FitRule {
    pub rule: String,
    pub min_scale: f64,
    pub max_scale: f64,
    pub tolerance_m: f64,
    #[serde(rename = "D")]
    pub reason: String,
}

/// A value with where it comes from: a `source`, or a design value (`D`)
/// and the reason for it (both when a measured value stands in for another).
#[derive(Clone, Debug, Deserialize)]
pub struct Value {
    pub value: f64,
    pub source: Option<String>,
    #[serde(rename = "D")]
    pub design: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Material {
    pub what: String,
    /// Lambertian albedo under the camera's 850 nm LEDs.
    pub nir850: Value,
    /// 8-14 um emissivity.
    pub emissivity: Option<Value>,
    pub radar: RadarEntry,
    /// The thickness a radio ray crosses where the part is a layer.
    pub layer_m: Option<Value>,
    pub pbr: Pbr,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pbr {
    /// sRGB-encoded.
    pub base_color: [f64; 3],
    pub roughness: f64,
    pub metallic: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RadarEntry {
    pub p2040: Option<Vec<P2040Row>>,
    pub source: Option<String>,
    pub textile: Option<String>,
    pub unlisted: Option<String>,
}

/// One row of ITU-R P.2040-4 Table 3: eps' = a f^b, sigma = c f^d (S/m),
/// f in GHz, over `range_ghz`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct P2040Row {
    pub class: String,
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    #[serde(rename = "rangeGHz")]
    pub range_ghz: [f64; 2],
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
    pub triangles: u64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lod {
    pub lod: u32,
    #[serde(flatten)]
    pub file: FileEntry,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Fit {
    /// Scaled per axis to the layout's sizeM, within the fit rule's bounds.
    Scale,
    /// Never scaled: must equal sizeM within the tolerance.
    Exact,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    pub id: String,
    pub kind: vigil_contract::FurnitureKind,
    #[serde(flatten)]
    pub file: FileEntry,
    pub lods: Vec<Lod>,
    pub source: serde_json::Value,
    pub real_dimensions_m: [f64; 3],
    pub fit: Fit,
    pub footprint_parts: Option<Vec<String>>,
    pub height_part: Option<String>,
    /// This asset's own scale bounds, replacing the fit rule's (with the reason).
    pub scale_bounds: Option<ScaleBounds>,
    pub parts: Vec<ManifestPart>,
    pub notes: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ScaleBounds {
    pub min: f64,
    pub max: f64,
    #[serde(rename = "D")]
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestPart {
    pub node: String,
    /// glTF material name -> materials id.
    pub materials: BTreeMap<String, String>,
    pub triangles: u64,
}
