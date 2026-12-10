//! vigil-scene: the one scene geometry.
//!
//! Built for every consumer of the apartment's geometry (the IR camera
//! renderer, the D435 and head cameras, the LiDAR, the radar and the website).
//! None uses it yet: no other crate depends on vigil-scene, the renderer still
//! builds furniture from boxes, cylinders and tubes and the LiDAR from
//! footprint boxes, and the website does not load assets/scene. What it provides: the room shell built
//! from the layout (`shell`), and each furniture item as the mesh of a real or parametric asset from the asset pipeline
//! (assets/scene, tools/scene/build_scene.sh), placed by its layout pose and
//! fitted to its footprint (`place`). Every triangle names a physical
//! material (`Material`): its NIR 850 nm albedo, emissivity, ITU-R P.2040-4
//! radio properties and look, each with its source or a marked design value.
//!
//! Frames: world metres, z up, the layout's x and y. Asset files are glTF
//! (Y up); `glb` turns them into the canonical asset frame (manifest `frame`).

pub mod glb;
pub mod manifest;
pub mod place;
pub mod shell;
/// The door leaf's cases and material for the website (a test that writes them).
#[cfg(test)]
mod door_web;

use manifest::{Manifest, FORMAT};
use place::{FitShape, Placement};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use vigil_contract::{Furniture, FurnitureKind, Layout};

pub use manifest::{Material, P2040Row, Value};

#[derive(Debug)]
pub struct SceneError(pub String);

impl std::fmt::Display for SceneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SceneError {}

fn err<T>(msg: impl Into<String>) -> Result<T, SceneError> {
    Err(SceneError(msg.into()))
}

/// An axis-aligned box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Bounds {
    pub const EMPTY: Bounds = Bounds { min: [f64::INFINITY; 3], max: [f64::NEG_INFINITY; 3] };

    pub fn add(&mut self, p: [f64; 3]) {
        for i in 0..3 {
            self.min[i] = self.min[i].min(p[i]);
            self.max[i] = self.max[i].max(p[i]);
        }
    }

    pub fn of<'a>(points: impl IntoIterator<Item = &'a [f64; 3]>) -> Bounds {
        let mut b = Bounds::EMPTY;
        for p in points {
            b.add(*p);
        }
        b
    }

    pub fn is_empty(&self) -> bool {
        self.min[0] > self.max[0]
    }
}

/// What a part is.
#[derive(Clone, Debug, PartialEq)]
pub enum PartKind {
    Floor,
    Ceiling,
    Wall,
    Window,
    /// A layout item's mesh part.
    Furniture { item: String, kind: FurnitureKind },
}

/// One layer a radio ray crosses: a material (None: air) and its thickness.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub material: Option<String>,
    pub thickness_m: f64,
}

/// A triangle mesh of one material in the world frame.
#[derive(Clone, Debug)]
pub struct Part {
    /// "floor/<room>", "ceiling/<room>", "wall/<wall>/<left|right|edges>",
    /// "window/<opening>", or "<item>/<asset part>".
    pub id: String,
    pub kind: PartKind,
    /// The surface's material (a manifest `materials` id).
    pub material: String,
    /// The construction a radio ray crosses through this surface (walls,
    /// floors, ceilings, panes); empty for furniture, whose material and
    /// geometry are the solid.
    pub layers: Vec<Layer>,
    pub positions: Vec<[f64; 3]>,
    pub normals: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

impl Part {
    pub fn bounds(&self) -> Bounds {
        Bounds::of(&self.positions)
    }
}

/// The radio properties of a material.
#[derive(Clone, Debug, PartialEq)]
pub enum Radar {
    /// ITU-R P.2040-4 Table 3 rows of one material class.
    P2040 { class: String, rows: Vec<P2040Row> },
    /// A textile or foam: Table 3 has no row (the reason).
    Textile { reason: String },
    /// Table 3 has no row for this material (the reason).
    Unlisted { reason: String },
}

impl Radar {
    /// (relative permittivity eps', conductivity sigma S/m) at f GHz, from
    /// the Table 3 row covering f; None outside every row's range or with no row.
    pub fn at(&self, f_ghz: f64) -> Option<(f64, f64)> {
        let Radar::P2040 { rows, .. } = self else { return None };
        rows.iter()
            .find(|r| r.range_ghz[0] <= f_ghz && f_ghz <= r.range_ghz[1])
            .map(|r| (r.a * f_ghz.powf(r.b), r.c * f_ghz.powf(r.d)))
    }
}

impl Material {
    pub fn radar(&self) -> Radar {
        let r = &self.radar;
        match (&r.p2040, &r.textile, &r.unlisted) {
            (Some(rows), _, _) => Radar::P2040 { class: rows.first().map(|x| x.class.clone()).unwrap_or_default(), rows: rows.clone() },
            (_, Some(reason), _) => Radar::Textile { reason: reason.clone() },
            (_, _, Some(reason)) => Radar::Unlisted { reason: reason.clone() },
            _ => Radar::Unlisted { reason: "no radio entry".into() },
        }
    }
}

struct Loaded {
    prims: Vec<glb::Prim>,
    /// materials id of each prim.
    physics: Vec<String>,
    shape: FitShape,
}

/// The scene assets: the manifest and every asset's decoded geometry.
pub struct Scene {
    pub manifest: Manifest,
    pub dir: PathBuf,
    assets: BTreeMap<String, Loaded>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

impl Scene {
    /// `assets/scene` in this repository, or `$VIGIL_SCENE_DIR`.
    pub fn default_dir() -> PathBuf {
        match std::env::var_os("VIGIL_SCENE_DIR") {
            Some(d) => PathBuf::from(d),
            None => PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../assets/scene")),
        }
    }

    /// The scene from `default_dir`, loaded once per process.
    pub fn shared() -> &'static Scene {
        static SCENE: OnceLock<Scene> = OnceLock::new();
        SCENE.get_or_init(|| {
            Scene::load(&Scene::default_dir()).unwrap_or_else(|e| panic!("vigil-scene: loading {}: {e}", Scene::default_dir().display()))
        })
    }

    /// Reads the manifest and every asset (each file's sha256 must be the manifest's).
    pub fn load(dir: &Path) -> Result<Scene, SceneError> {
        let text = std::fs::read_to_string(dir.join("manifest.json")).map_err(|e| SceneError(format!("manifest.json: {e}")))?;
        let manifest: Manifest = serde_json::from_str(&text).map_err(|e| SceneError(format!("manifest.json: {e}")))?;
        if manifest.format != FORMAT {
            return err(format!("manifest format {:?}, expected {FORMAT}", manifest.format));
        }
        let mut assets = BTreeMap::new();
        for a in &manifest.assets {
            let bytes = std::fs::read(dir.join(&a.file.file)).map_err(|e| SceneError(format!("{}: {e}", a.file.file)))?;
            if sha256_hex(&bytes) != a.file.sha256 {
                return err(format!("{}: sha256 is not the manifest's (rebuild with tools/scene/build_scene.sh)", a.file.file));
            }
            let prims = glb::read(&bytes).map_err(|e| SceneError(format!("{}: {e}", a.file.file)))?;
            let mut physics = Vec::new();
            for p in &prims {
                let part = a.parts.iter().find(|q| q.node == p.node).ok_or_else(|| SceneError(format!("{}: node {:?} is not in the manifest", a.id, p.node)))?;
                let mid = part.materials.get(&p.gltf_material).ok_or_else(|| SceneError(format!("{}: {} material {:?} has no physical material", a.id, p.node, p.gltf_material)))?;
                if !manifest.materials.contains_key(mid) {
                    return err(format!("{}: material {mid:?} is not in the manifest", a.id));
                }
                physics.push(mid.clone());
            }
            let shape = fit_shape(a, &prims)?;
            assets.insert(a.id.clone(), Loaded { prims, physics, shape });
        }
        Ok(Scene { manifest, dir: dir.to_path_buf(), assets })
    }

    pub fn material(&self, id: &str) -> Option<&Material> {
        self.manifest.materials.get(id)
    }

    /// The catalogue asset and fit for a layout item.
    pub fn place(&self, layout: &Layout, item: &Furniture) -> Result<Placement, SceneError> {
        let rule = &self.manifest.fit;
        let mut best: Option<Placement> = None;
        let mut tried = Vec::new();
        for a in self.manifest.assets.iter().filter(|a| a.kind == item.kind) {
            let shape = &self.assets[&a.id].shape;
            for turn in place::turns(item, layout) {
                match place::fit(item, turn, a, shape, rule) {
                    Ok(p) => {
                        let (lo, hi) = place::bounds_of(a, rule);
                        if p.scale.iter().all(|s| *s >= lo && *s <= hi) {
                            if best.as_ref().is_none_or(|b| p.stretch() < b.stretch() - 1e-12) {
                                best = Some(p);
                            }
                        } else {
                            tried.push(format!("{} scale {:.3?} outside {lo:.3}..{hi:.3}", a.id, p.scale));
                        }
                    }
                    Err(e) => tried.push(e),
                }
            }
        }
        best.ok_or_else(|| {
            SceneError(format!(
                "{} ({:?}, sizeM {:?}): no asset fits{}",
                item.id,
                item.kind,
                item.size_m,
                if tried.is_empty() { " (none of this kind in assets/scene)".to_string() } else { format!(": {}", tried.join("; ")) }
            ))
        })
    }

    /// An item's mesh at a pose (its layout pose, or a movable object's frame pose).
    pub fn furniture_mesh(&self, layout: &Layout, item: &Furniture, position: [f32; 2], yaw: f32) -> Result<Vec<Part>, SceneError> {
        let p = self.place(layout, item)?;
        Ok(self.placed_mesh(&p, item, [position[0] as f64, position[1] as f64], yaw as f64))
    }

    /// The mesh of a placement at a pose.
    pub fn placed_mesh(&self, p: &Placement, item: &Furniture, position: [f64; 2], yaw: f64) -> Vec<Part> {
        let loaded = &self.assets[&p.asset];
        loaded
            .prims
            .iter()
            .zip(&loaded.physics)
            .map(|(prim, mid)| Part {
                id: format!("{}/{}", item.id, prim.node),
                kind: PartKind::Furniture { item: item.id.clone(), kind: item.kind },
                material: mid.clone(),
                layers: Vec::new(),
                positions: prim.positions.iter().map(|v| p.to_world(*v, position, yaw)).collect(),
                normals: prim.normals.iter().map(|n| p.normal_to_world(*n, yaw)).collect(),
                triangles: prim.triangles.clone(),
            })
            .collect()
    }

    /// The room shell and every fixed item at its layout pose. Movable items
    /// (walker, wheelchair) are drawn per frame with `furniture_mesh`.
    pub fn layout_mesh(&self, layout: &Layout) -> Result<Vec<Part>, SceneError> {
        let mut parts = shell::shell(layout, |m| self.material(m).and_then(|x| x.layer_m.as_ref()).map(|v| v.value).unwrap_or(0.0)).map_err(SceneError)?;
        for f in layout.furniture.iter().filter(|f| !f.movable) {
            parts.extend(self.furniture_mesh(layout, f, f.position, f.yaw_rad)?);
        }
        Ok(parts)
    }
}

/// How an item's placed mesh agrees with its layout footprint, measured on
/// the world-frame mesh brought back into the item's local frame.
#[derive(Clone, Debug)]
pub struct Agreement {
    pub placement: Placement,
    /// Extent of the footprint parts along local x and y, m.
    pub footprint_m: [f64; 2],
    /// Their centre in the local frame (should be the item's position), m.
    pub centre_m: [f64; 2],
    /// Top of the height part (or the mesh), and the mesh's lowest point, m.
    pub height_m: f64,
    pub floor_m: f64,
    /// The largest disagreement with sizeM (extents, centre, height, floor), m.
    pub error_m: f64,
}

impl Scene {
    pub fn agreement(&self, layout: &Layout, item: &Furniture) -> Result<Agreement, SceneError> {
        let p = self.place(layout, item)?;
        let asset = self.manifest.assets.iter().find(|a| a.id == p.asset).expect("placed asset is in the manifest");
        let pos = [item.position[0] as f64, item.position[1] as f64];
        let yaw = item.yaw_rad as f64;
        let parts = self.placed_mesh(&p, item, pos, yaw);
        let (s, c) = yaw.sin_cos();
        let local = |v: &[f64; 3]| {
            let (dx, dy) = (v[0] - pos[0], v[1] - pos[1]);
            [c * dx + s * dy, -s * dx + c * dy, v[2]]
        };
        let node = |part: &Part| part.id[item.id.len() + 1..].to_string();
        let pick = |names: &Option<Vec<String>>| {
            Bounds::of(
                parts
                    .iter()
                    .filter(|q| names.as_ref().is_none_or(|n| n.contains(&node(q))))
                    .flat_map(|q| q.positions.iter().map(local))
                    .collect::<Vec<_>>()
                    .iter(),
            )
        };
        let foot = pick(&asset.footprint_parts);
        let all = pick(&None);
        let top = match &asset.height_part {
            Some(n) => pick(&Some(vec![n.clone()])).max[2],
            None => all.max[2],
        };
        let footprint_m = [foot.max[0] - foot.min[0], foot.max[1] - foot.min[1]];
        let centre_m = [(foot.max[0] + foot.min[0]) / 2.0, (foot.max[1] + foot.min[1]) / 2.0];
        let [sx, sy, sz] = item.size_m.map(|v| v as f64);
        let error_m = [
            (footprint_m[0] - sx).abs(),
            (footprint_m[1] - sy).abs(),
            centre_m[0].abs(),
            centre_m[1].abs(),
            (top - sz).abs(),
            all.min[2].abs(),
        ]
        .into_iter()
        .fold(0.0, f64::max);
        Ok(Agreement { placement: p, footprint_m, centre_m, height_m: top, floor_m: all.min[2], error_m })
    }
}

/// The site's recordings in `dir` (web/public/recordings): every plain
/// `*.json` and every gzip site copy `*.json.gz` (the apartments of a home
/// run), sorted. Read them with `vigil_contract::fixtures::read_json_bytes`.
pub fn recording_files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(".json") || n.to_string_lossy().ends_with(".json.gz")))
        .collect();
    v.sort();
    Ok(v)
}

/// Every layout inside a JSON document (a recording carries one per
/// apartment or wing): objects with rooms, walls and furniture.
pub fn layouts_in(doc: &serde_json::Value) -> Result<Vec<Layout>, SceneError> {
    let mut out = Vec::new();
    let mut stack = vec![doc];
    while let Some(v) = stack.pop() {
        match v {
            serde_json::Value::Object(m) => {
                if m.contains_key("rooms") && m.contains_key("walls") && m.contains_key("furniture") {
                    out.push(serde_json::from_value(v.clone()).map_err(|e| SceneError(format!("layout: {e}")))?);
                } else {
                    stack.extend(m.values());
                }
            }
            serde_json::Value::Array(a) => stack.extend(a.iter()),
            _ => {}
        }
    }
    Ok(out)
}

/// Footprint and fit height of an asset, from its decoded geometry.
fn fit_shape(a: &manifest::Asset, prims: &[glb::Prim]) -> Result<FitShape, SceneError> {
    let all = Bounds::of(prims.iter().flat_map(|p| &p.positions));
    let footprint = match &a.footprint_parts {
        Some(names) => Bounds::of(prims.iter().filter(|p| names.contains(&p.node)).flat_map(|p| &p.positions)),
        None => all,
    };
    if footprint.is_empty() {
        return err(format!("{}: footprintParts {:?} have no geometry", a.id, a.footprint_parts));
    }
    let height_top = match &a.height_part {
        Some(n) => {
            let b = Bounds::of(prims.iter().filter(|p| &p.node == n).flat_map(|p| &p.positions));
            if b.is_empty() {
                return err(format!("{}: heightPart {n:?} has no geometry", a.id));
            }
            b.max[2]
        }
        None => all.max[2],
    };
    Ok(FitShape { footprint, height_top, floor: all.min[2] })
}
