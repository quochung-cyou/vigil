//! The apartment as surfaces: classes, NIR materials, and the per-frame scene.
//!
//! - Floor and ceiling: horizontal planes clipped to the room polygons.
//! - Walls: boxes along the centre line with the layout thickness, extended
//!   by half a thickness at each end so corners close, and split around
//!   openings (door: open from the floor to its head; window: wall below the
//!   sill and above the head). The shell's openings are empty gaps, no
//!   glass (glazing at 850 nm is ≈92% transmissive and specular) [D].
//! - Door leaves: a box per door the frame lists (`WorldFrame::doors`), at
//!   its angle (`door_leaf`, placed by vigil_contract::door::leaf_box); a
//!   door the frame does not list has none.
//! - Furniture and the walker: `furniture`; people: `people` (the rigged humans).
//! - Robot: base cylinder Ø0.46 × 0.34 m, a neck of the frame's `neckM`, and a
//!   Ø0.18 × 0.18 m head cylinder pitched by `headPitchRad` (contract).

use crate::geometry::{Aabb, Ray, Shape, V3};
use vigil_contract::door::{LeafBox, DOOR_LEAF_MATERIAL};
use vigil_contract::{Layout, RobotSpec, RobotState, Wall};

/// Segmentation class ids written to `seg_<t>.png`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Class {
    /// No surface (through a window, or outside the apartment).
    None = 0,
    Floor = 1,
    /// Walls, ceiling, door leaves, door and window reveals.
    Wall = 2,
    Bed = 3,
    Furniture = 4,
    Person = 5,
    Robot = 6,
    Walker = 7,
}

impl Class {
    pub const ALL: [Class; 8] = [
        Class::None,
        Class::Floor,
        Class::Wall,
        Class::Bed,
        Class::Furniture,
        Class::Person,
        Class::Robot,
        Class::Walker,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Class::None => "none",
            Class::Floor => "floor",
            Class::Wall => "wall",
            Class::Bed => "bed",
            Class::Furniture => "furniture",
            Class::Person => "person",
            Class::Robot => "robot",
            Class::Walker => "walker",
        }
    }
}

/// Lambertian surfaces with their 850 nm reflectance. The room's values are
/// [M]: starting guesses to be replaced by spectrophotometer readings of the
/// real room materials. People are the rigged humans of assets/humans; their
/// surfaces carry the asset manifest's NIR albedo (`nirAlbedo`, [D]). A
/// `Scene` material is one of the scene manifest's (assets/scene/manifest.json,
/// `scene_material`) with its NIR albedo there: the door leaves'.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Material {
    WhiteWall,
    OakFloor,
    Bedding,
    /// A person's surface: skin, clothes, hair, eyes (vigil-body).
    Body(vigil_body::Surface),
    DarkFurniture,
    RobotShell,
    MetalFrame,
    Foliage,
    /// A scene material (id in the scene manifest) and its NIR 850 nm albedo.
    Scene { id: &'static str, rho: f64, what: &'static str },
}

/// The renderer's material for a scene manifest material id (vigil-scene,
/// loaded once per process from assets/scene or `$VIGIL_SCENE_DIR`).
pub fn scene_material(id: &str) -> Material {
    let (k, m) = vigil_scene::Scene::shared()
        .manifest
        .materials
        .get_key_value(id)
        .unwrap_or_else(|| panic!("vigil-optics: material {id:?} is not in assets/scene/manifest.json"));
    Material::Scene { id: k.as_str(), rho: m.nir850.value, what: m.what.as_str() }
}

impl Material {
    pub const ALL: [Material; 15] = [
        Material::WhiteWall,
        Material::OakFloor,
        Material::Bedding,
        Material::Body(vigil_body::Surface::SkinLight),
        Material::Body(vigil_body::Surface::SkinDark),
        Material::Body(vigil_body::Surface::Cotton),
        Material::Body(vigil_body::Surface::Felt),
        Material::Body(vigil_body::Surface::Leather),
        Material::Body(vigil_body::Surface::HairSilver),
        Material::Body(vigil_body::Surface::HairDark),
        Material::Body(vigil_body::Surface::Eyes),
        Material::DarkFurniture,
        Material::RobotShell,
        Material::MetalFrame,
        Material::Foliage,
    ];

    /// NIR (850 nm) diffuse reflectance.
    pub fn reflectance(self) -> f64 {
        match self {
            Material::WhiteWall => 0.80,
            Material::OakFloor => 0.35,
            Material::Bedding => 0.70,
            Material::Body(s) => body_albedo(s),
            Material::DarkFurniture => 0.15,
            Material::RobotShell => 0.75,
            Material::MetalFrame => 0.50,
            // Not in the brief's table: leaves reflect strongly past the
            // chlorophyll "red edge" (~700 nm), so they are not dark furniture.
            Material::Foliage => 0.45,
            Material::Scene { rho, .. } => rho,
        }
    }

    /// What the material is used for in this scene.
    pub fn applies_to(self) -> &'static str {
        match self {
            Material::WhiteWall => "walls, ceiling, door/window reveals, sanitary ceramics",
            Material::OakFloor => "all floors (the bathroom tile is not in view)",
            Material::Bedding => "mattress, lamp shade",
            Material::Body(s) => body_applies_to(s),
            Material::DarkFurniture => "bed frame, wardrobe, nightstand, chairs, tables, grips",
            Material::RobotShell => "robot base, neck and head; robot dock",
            Material::MetalFrame => "walker and wheelchair frames, lamp pole",
            Material::Foliage => "plant leaves (added; not in the brief's table)",
            Material::Scene { what, .. } => what,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Material::WhiteWall => "white walls",
            Material::OakFloor => "oak floor",
            Material::Bedding => "bedding",
            Material::Body(s) => body_name(s),
            Material::DarkFurniture => "dark furniture",
            Material::RobotShell => "robot shell",
            Material::MetalFrame => "metal frame",
            Material::Foliage => "plant foliage",
            Material::Scene { id, .. } => id,
        }
    }
}

/// NIR albedo of a person's surface: assets/humans/manifest.json `nirAlbedo`
/// (one table for every character), read once.
fn body_albedo(s: vigil_body::Surface) -> f64 {
    static TABLE: std::sync::OnceLock<[f64; 8]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let lib = vigil_body::library();
        vigil_body::Surface::ALL.map(|s| lib.albedo[&s])
    });
    t[vigil_body::Surface::ALL.iter().position(|&x| x == s).expect("every surface in ALL")]
}

fn body_name(s: vigil_body::Surface) -> &'static str {
    use vigil_body::Surface as S;
    match s {
        S::SkinLight => "skin (light)",
        S::SkinDark => "skin (dark)",
        S::Cotton => "cotton clothing",
        S::Felt => "felt slippers",
        S::Leather => "leather shoes",
        S::HairSilver => "hair (silver)",
        S::HairDark => "hair (dark)",
        S::Eyes => "eyes",
    }
}

fn body_applies_to(s: vigil_body::Surface) -> &'static str {
    use vigil_body::Surface as S;
    match s {
        S::SkinLight => "the residents' skin",
        S::SkinDark => "the care worker's skin",
        S::Cotton => "every garment (tools/humans/characters.py: all cotton)",
        S::Felt => "the residents' slippers",
        S::Leather => "the care worker's shoes",
        S::HairSilver => "the residents' hair, brows and lashes",
        S::HairDark => "the care worker's hair, brows and lashes",
        S::Eyes => "eyes",
    }
}

/// One primitive with its material.
#[derive(Clone, Debug)]
pub struct Prim {
    pub shape: Shape,
    pub material: Material,
}

impl Prim {
    pub fn new(shape: Shape, material: Material) -> Self {
        Prim { shape, material }
    }
}

/// A group of primitives with one class and a bounding box for culling.
#[derive(Clone, Debug)]
pub struct Object {
    pub class: Class,
    pub bounds: Aabb,
    pub prims: Vec<Prim>,
}

impl Object {
    pub fn new(class: Class, prims: Vec<Prim>) -> Self {
        let bounds = prims
            .iter()
            .fold(Aabb::EMPTY, |b, p| b.union(p.shape.aabb()));
        Object {
            class,
            bounds,
            prims,
        }
    }
}

/// The nearest surface along a ray.
#[derive(Clone, Copy, Debug)]
pub struct SurfaceHit {
    pub t: f64,
    pub p: V3,
    /// Unit normal on the side the ray came from.
    pub n: V3,
    pub rho: f64,
    pub class: Class,
}

/// All surfaces of one frame.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub objects: Vec<Object>,
}

fn inv(d: V3) -> V3 {
    V3::new(1.0 / d.x, 1.0 / d.y, 1.0 / d.z)
}

/// Rays start this far along the ray to avoid re-hitting their own surface, m.
pub const RAY_EPS_M: f64 = 1e-6;

impl Scene {
    /// Nearest surface hit closer than `t_max`.
    pub fn intersect(&self, ray: &Ray, t_max: f64) -> Option<SurfaceHit> {
        let inv_d = inv(ray.d);
        let mut best_t = t_max;
        let mut best = None;
        for o in &self.objects {
            if !o.bounds.hit(ray, inv_d, RAY_EPS_M, best_t) {
                continue;
            }
            for p in &o.prims {
                if let Some(h) = p.shape.intersect(ray, RAY_EPS_M, best_t) {
                    best_t = h.t;
                    best = Some((h, p.material, o.class));
                }
            }
        }
        best.map(|(h, m, class)| {
            let n = if h.n.dot(ray.d) > 0.0 { -h.n } else { h.n };
            SurfaceHit {
                t: h.t,
                p: ray.at(h.t),
                n,
                rho: m.reflectance(),
                class,
            }
        })
    }

    /// Is anything between the ray origin and `t_max`?
    pub fn occluded(&self, ray: &Ray, t_max: f64) -> bool {
        let inv_d = inv(ray.d);
        self.objects.iter().any(|o| {
            o.bounds.hit(ray, inv_d, RAY_EPS_M, t_max)
                && o.prims
                    .iter()
                    .any(|p| p.shape.intersect(ray, RAY_EPS_M, t_max).is_some())
        })
    }

    /// Floor, ceiling and walls of a layout.
    pub fn shell(layout: &Layout) -> Scene {
        let polygons: Vec<_> = layout
            .rooms
            .iter()
            .map(|r| {
                r.polygon
                    .iter()
                    .map(|p| [p[0] as f64, p[1] as f64])
                    .collect()
            })
            .collect();
        let plane = |z: f64, material, class| {
            Object::new(
                class,
                vec![Prim::new(
                    Shape::HPlane {
                        z,
                        polygons: polygons.clone(),
                    },
                    material,
                )],
            )
        };
        let mut objects = vec![
            plane(0.0, Material::OakFloor, Class::Floor),
            plane(
                layout.ceiling_height_m as f64,
                Material::WhiteWall,
                Class::Wall,
            ),
        ];
        objects.extend(
            layout
                .walls
                .iter()
                .map(|w| Object::new(Class::Wall, wall_pieces(w, layout))),
        );
        Scene { objects }
    }
}

/// Wall boxes around the wall's openings.
fn wall_pieces(w: &Wall, layout: &Layout) -> Vec<Prim> {
    let a = V3::new(w.a[0] as f64, w.a[1] as f64, 0.0);
    let b = V3::new(w.b[0] as f64, w.b[1] as f64, 0.0);
    let len = (b - a).norm();
    let dir = (b - a) * (1.0 / len);
    let yaw = dir.y.atan2(dir.x);
    let (t, top) = (w.thickness_m as f64, w.height_m as f64);
    let piece = |s0: f64, s1: f64, z0: f64, z1: f64| {
        let c = a + dir * ((s0 + s1) / 2.0) + V3::Z * ((z0 + z1) / 2.0);
        Prim::new(
            Shape::Box {
                c,
                half: V3::new((s1 - s0) / 2.0, t / 2.0, (z1 - z0) / 2.0),
                yaw,
            },
            Material::WhiteWall,
        )
    };
    let mut cuts: Vec<_> = layout
        .openings
        .iter()
        .filter(|o| o.wall_id == w.id)
        .map(|o| {
            let s = o.offset_m as f64;
            let sill = o.sill_m as f64;
            (s, s + o.width_m as f64, sill, sill + o.height_m as f64)
        })
        .collect();
    cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut out = Vec::new();
    let mut s = -t / 2.0;
    for (c0, c1, sill, head) in cuts {
        if c0 > s {
            out.push(piece(s, c0, 0.0, top));
        }
        if sill > 0.0 {
            out.push(piece(c0, c1, 0.0, sill));
        }
        if head < top {
            out.push(piece(c0, c1, head, top));
        }
        s = s.max(c1);
    }
    if len + t / 2.0 > s {
        out.push(piece(s, len + t / 2.0, 0.0, top));
    }
    out
}

/// A door leaf where vigil_contract::door::leaf_box puts it: one box in the
/// scene manifest's door leaf material (`DOOR_LEAF_MATERIAL`, `door_wood`:
/// its NIR albedo from a measured bare-pine spectrum, which its own [D] note
/// says stands in for painted or veneered leaves). Its class is `Wall`: the
/// classes have no door, and a leaf is part of the building, as the reveals
/// round it are, not furniture.
pub fn door_leaf(b: &LeafBox) -> Object {
    let c = V3::new(b.centre[0] as f64, b.centre[1] as f64, (b.z_m[0] as f64 + b.z_m[1] as f64) / 2.0);
    let half = V3::new(b.size_m[0] as f64 / 2.0, b.size_m[1] as f64 / 2.0, b.size_m[2] as f64 / 2.0);
    Object::new(
        Class::Wall,
        vec![Prim::new(Shape::Box { c, half, yaw: b.yaw_rad as f64 }, scene_material(DOOR_LEAF_MATERIAL))],
    )
}

/// Neck diameter, m [D] (not in the robot spec; a slim telescopic mast).
pub const ROBOT_NECK_DIAMETER_M: f64 = 0.06;

/// The robot at its frame pose.
pub fn robot(spec: &RobotSpec, s: &RobotState) -> Object {
    let base = V3::new(s.position[0] as f64, s.position[1] as f64, 0.0);
    let base_h = spec.base_height_m as f64;
    let neck_top = base + V3::Z * (base_h + s.neck_m as f64);
    // Head pitch tilts the head's top forward when looking down (pitch < 0).
    let fwd = V3::heading(s.yaw_rad as f64);
    let pitch = s.head_pitch_rad as f64;
    let head_axis = V3::Z * pitch.cos() - fwd * pitch.sin();
    let shell = Material::RobotShell;
    Object::new(
        Class::Robot,
        vec![
            Prim::new(
                Shape::Cylinder {
                    a: base,
                    b: base + V3::Z * base_h,
                    r: spec.base_diameter_m as f64 / 2.0,
                },
                shell,
            ),
            Prim::new(
                Shape::Cylinder {
                    a: base + V3::Z * (base_h - 0.01),
                    b: neck_top,
                    r: ROBOT_NECK_DIAMETER_M / 2.0,
                },
                shell,
            ),
            Prim::new(
                Shape::Cylinder {
                    a: neck_top,
                    b: neck_top + head_axis * spec.head_height_m as f64,
                    r: spec.head_diameter_m as f64 / 2.0,
                },
                shell,
            ),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::{Opening, OpeningKind, Room, RoomKind};

    fn room_with_window() -> Layout {
        Layout {
            name: "t".into(),
            ceiling_height_m: 2.4,
            rooms: vec![Room {
                id: "r".into(),
                name: "r".into(),
                kind: RoomKind::Bedroom,
                polygon: vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]],
                floor: vigil_contract::FloorMaterial::Oak,
            }],
            walls: vec![Wall {
                id: "s".into(),
                a: [0.0, 0.0],
                b: [4.0, 0.0],
                thickness_m: 0.1,
                height_m: 2.4,
                construction: None,
            }],
            openings: vec![Opening {
                id: "w".into(),
                wall_id: "s".into(),
                kind: OpeningKind::Window,
                offset_m: 1.0,
                width_m: 1.0,
                sill_m: 0.8,
                height_m: 1.2,
                leaf: None,
            }],
            furniture: vec![],
            zones: vec![],
        }
    }

    #[test]
    fn window_is_a_gap_with_wall_below_and_above() {
        let scene = Scene::shell(&room_with_window());
        let south = |x: f64, z: f64| Ray {
            o: V3::new(x, 2.0, z),
            d: V3::new(0.0, -1.0, 0.0),
        };
        let hit = |r: Ray| scene.intersect(&r, 100.0).map(|h| (h.class, h.t));
        assert_eq!(hit(south(1.5, 1.4)), None, "through the window");
        let (c, t) = hit(south(1.5, 0.4)).unwrap();
        assert_eq!(c, Class::Wall);
        assert!((t - 1.95).abs() < 1e-9, "sill face at y = 0.05: {t}");
        assert_eq!(
            hit(south(1.5, 2.2)).unwrap().0,
            Class::Wall,
            "above the head"
        );
        assert_eq!(hit(south(0.5, 1.4)).unwrap().0, Class::Wall, "beside it");
    }

    #[test]
    fn floor_hit_faces_up() {
        let scene = Scene::shell(&room_with_window());
        let r = Ray {
            o: V3::new(2.0, 2.0, 2.0),
            d: V3::new(0.0, 0.0, -1.0),
        };
        let h = scene.intersect(&r, 100.0).unwrap();
        assert_eq!(h.class, Class::Floor);
        assert!((h.n - V3::Z).norm() < 1e-12 && (h.t - 2.0).abs() < 1e-12);
        assert!((h.rho - 0.35).abs() < 1e-12);
    }
}
