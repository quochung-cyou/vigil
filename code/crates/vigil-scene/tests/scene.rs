//! The scene against every published layout, and the reader and shell on
//! known inputs.

use std::f64::consts::FRAC_PI_2;
use std::path::{Path, PathBuf};
use vigil_contract::{fixtures, FurnitureKind, Layout, OpeningKind};
use vigil_scene::{glb, layouts_in, recording_files, shell, PartKind, Radar, Scene};

fn recordings() -> Vec<PathBuf> {
    let dir = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../web/public/recordings"));
    recording_files(&dir).expect("web/public/recordings")
}

/// The layouts in one recording file, plain or gzip.
fn layouts_of(p: &Path) -> Vec<Layout> {
    let doc: serde_json::Value = serde_json::from_slice(&fixtures::read_json_bytes(p).unwrap()).unwrap();
    layouts_in(&doc).unwrap()
}

fn layouts() -> Vec<(String, Layout)> {
    let mut out = Vec::new();
    for p in recordings() {
        for l in layouts_of(&p) {
            out.push((p.file_name().unwrap().to_string_lossy().into_owned(), l));
        }
    }
    assert!(!out.is_empty(), "no layouts in web/public/recordings");
    out
}

#[test]
fn every_item_of_every_published_layout_gets_a_mesh_that_fills_its_footprint() {
    let scene = Scene::shared();
    let tol = scene.manifest.fit.tolerance_m;
    let mut n = 0;
    for (file, layout) in layouts() {
        for f in &layout.furniture {
            let a = scene.agreement(&layout, f).unwrap_or_else(|e| panic!("{file} {}: {e}", layout.name));
            assert!(a.error_m <= tol, "{file} {}: {} mesh disagrees with sizeM {:?} by {:.2} mm ({a:?})", layout.name, f.id, f.size_m, a.error_m * 1e3);
            let asset = scene.manifest.assets.iter().find(|x| x.id == a.placement.asset).unwrap();
            assert_eq!(asset.kind, f.kind, "{}: an asset of another kind", f.id);
            n += 1;
        }
    }
    assert!(n > 100, "only {n} items checked");
}

#[test]
fn seats_face_local_minus_y_and_dining_chairs_face_their_table() {
    // The contract's seat rule: the mesh's front is local -y, so a chair
    // set at a table by its layout yaw faces the table.
    let scene = Scene::shared();
    let mut checked = 0;
    for (file, layout) in layouts() {
        for f in layout.furniture.iter().filter(|f| f.kind == FurnitureKind::DiningChair) {
            assert_eq!(scene.place(&layout, f).unwrap().turn_rad, 0.0);
            let Some(table) = layout
                .furniture
                .iter()
                .filter(|t| t.kind == FurnitureKind::Table)
                .min_by(|a, b| dist(a.position, f.position).total_cmp(&dist(b.position, f.position)))
            else {
                continue;
            };
            if dist(table.position, f.position) > 1.3 {
                continue;
            }
            let facing = f.seat_facing_rad() as f64;
            let d = [(table.position[0] - f.position[0]) as f64, (table.position[1] - f.position[1]) as f64];
            let cos = (facing.cos() * d[0] + facing.sin() * d[1]) / (d[0].hypot(d[1]));
            assert!(cos > 0.5, "{file}: {} faces {:.0}° away from table {}", f.id, cos.acos().to_degrees(), table.id);
            checked += 1;
        }
    }
    assert!(checked > 5, "only {checked} chairs at tables");
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f64 {
    ((a[0] - b[0]) as f64).hypot((a[1] - b[1]) as f64)
}

#[test]
fn the_bed_head_is_at_the_wall_end_as_the_radar_measures_it() {
    let scene = Scene::shared();
    for (_, layout) in layouts() {
        for bed in layout.furniture.iter().filter(|f| f.kind == FurnitureKind::Bed) {
            let p = scene.place(&layout, bed).unwrap();
            // The head end (canonical -x of the asset) in the world:
            let head = p.to_world([-1.0, 0.0, 0.0], [bed.position[0] as f64, bed.position[1] as f64], bed.yaw_rad as f64);
            let foot = p.to_world([1.0, 0.0, 0.0], [bed.position[0] as f64, bed.position[1] as f64], bed.yaw_rad as f64);
            let gap = |q: [f64; 3]| {
                layout
                    .walls
                    .iter()
                    .map(|w| seg(q, w.a, w.b) - w.thickness_m as f64 / 2.0)
                    .fold(f64::INFINITY, f64::min)
            };
            assert!(gap(head) <= gap(foot), "{}: head end is not the wall end", bed.id);
        }
    }
}

fn seg(p: [f64; 3], a: [f32; 2], b: [f32; 2]) -> f64 {
    let (ax, ay, bx, by) = (a[0] as f64, a[1] as f64, b[0] as f64, b[1] as f64);
    let (dx, dy) = (bx - ax, by - ay);
    let l2 = dx * dx + dy * dy;
    let u = if l2 > 0.0 { (((p[0] - ax) * dx + (p[1] - ay) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - ax - u * dx).hypot(p[1] - ay - u * dy)
}

#[test]
fn every_part_names_a_material_with_its_values() {
    let scene = Scene::shared();
    let (_, layout) = layouts().into_iter().next().unwrap();
    let parts = scene.layout_mesh(&layout).unwrap();
    for p in &parts {
        let m = scene.material(&p.material).unwrap_or_else(|| panic!("{}: material {} not in the manifest", p.id, p.material));
        assert!((0.0..=1.0).contains(&m.nir850.value), "{}", p.material);
        assert!(m.nir850.source.is_some() || m.nir850.design.is_some(), "{}: nir850 without source or D", p.material);
        assert_eq!(p.positions.len(), p.normals.len());
        for l in &p.layers {
            if let Some(lm) = &l.material {
                assert!(scene.material(lm).is_some(), "{}: layer material {lm}", p.id);
            }
        }
    }
    // ITU-R P.2040-4 Table 3, concrete at 60 GHz: eps' = 5.24, sigma = 0.0462 * 60^0.7822.
    let (eps, sigma) = scene.material("envelope_concrete").unwrap().radar().at(60.0).unwrap();
    assert!((eps - 5.24).abs() < 1e-12 && (sigma - 0.0462 * 60f64.powf(0.7822)).abs() < 1e-12);
    assert!(matches!(scene.material("upholstery_fabric").unwrap().radar(), Radar::Textile { .. }));
}

#[test]
fn the_shell_has_every_room_wall_and_window_and_its_floor_area() {
    // A known input: the first published layout (it was the QNX HIL's pinned
    // night, retired at regen-2: it predates the walls' construction).
    let (_, layout) = layouts().into_iter().next().unwrap();
    let parts = shell::shell(&layout, |_| 0.01).unwrap();
    let count = |k: PartKind| parts.iter().filter(|p| p.kind == k).count();
    assert_eq!(count(PartKind::Floor), layout.rooms.len());
    assert_eq!(count(PartKind::Ceiling), layout.rooms.len());
    assert_eq!(count(PartKind::Wall), 3 * layout.walls.len());
    assert_eq!(count(PartKind::Window), layout.openings.iter().filter(|o| o.kind == OpeningKind::Window).count());
    for (room, part) in layout.rooms.iter().zip(parts.iter().filter(|p| p.kind == PartKind::Floor)) {
        let area: f64 = part
            .triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| part.positions[i as usize]);
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) / 2.0
            })
            .sum();
        // The shoelace in f64, as the shell's floor is: an f32 product misses
        // 1e-6 m² on wing coordinates.
        let poly: f64 = (0..room.polygon.len())
            .map(|i| {
                let (p, q) = (room.polygon[i], room.polygon[(i + 1) % room.polygon.len()]);
                (p[0] as f64 * q[1] as f64 - q[0] as f64 * p[1] as f64) / 2.0
            })
            .sum();
        assert!((area - poly.abs()).abs() < 1e-6, "{}: floor {area} m², polygon {poly} m²", room.id);
    }
    // A wall face area is the wall's minus its openings.
    for w in &layout.walls {
        let len = ((w.b[0] - w.a[0]) as f64).hypot((w.b[1] - w.a[1]) as f64);
        let holes: f64 = layout.openings.iter().filter(|o| o.wall_id == w.id).map(|o| o.width_m as f64 * o.height_m as f64).sum();
        let face = parts.iter().find(|p| p.id == format!("wall/{}/left", w.id)).unwrap();
        let area: f64 = face
            .triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| face.positions[i as usize]);
                let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                let x = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt() / 2.0
            })
            .sum();
        assert!((area - (len * w.height_m as f64 - holes)).abs() < 1e-6, "{}: face {area} m²", w.id);
    }
}

const PLAIN: &[u8] = include_bytes!("../../vigil-glb/tests/fixtures/table_plain.glb");
const PACKED: &[u8] = include_bytes!("../../vigil-glb/tests/fixtures/table_packed.glb");

#[test]
fn the_reader_gives_the_same_canonical_mesh_for_the_plain_and_the_packed_file() {
    // wooden_table_02 (Poly Haven): 1134 x 706 mm, 800 mm tall; glTF Y up
    // becomes canonical z.
    let read = |b: &[u8]| {
        let prims = glb::read(b).unwrap();
        let mut bb = vigil_scene::Bounds::EMPTY;
        let mut tris = 0;
        for p in &prims {
            tris += p.triangles.len();
            for v in &p.positions {
                bb.add(*v);
            }
            for n in &p.normals {
                assert!(((n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() - 1.0).abs() < 1e-6);
            }
        }
        (bb, tris)
    };
    let (a, ta) = read(PLAIN);
    let (b, tb) = read(PACKED);
    assert_eq!(ta, tb);
    let size = |x: &vigil_scene::Bounds| [x.max[0] - x.min[0], x.max[1] - x.min[1], x.max[2] - x.min[2]];
    let (sa, sb) = (size(&a), size(&b));
    for i in 0..3 {
        assert!((sa[i] - sb[i]).abs() < 1e-3, "axis {i}: plain {} packed {}", sa[i], sb[i]);
    }
    assert!((sa[2] - 0.7995).abs() < 2e-3 && (sa[0] - 1.1344).abs() < 2e-3 && (sa[1] - 0.706).abs() < 2e-3, "{sa:?}");
    assert!(a.min[2].abs() < 1e-3, "floor at z = 0, got {}", a.min[2]);
}

#[test]
fn turns_are_exact_quarter_turns() {
    let scene = Scene::shared();
    for (_, layout) in layouts() {
        for f in &layout.furniture {
            let t = scene.place(&layout, f).unwrap().turn_rad;
            let q = t / FRAC_PI_2;
            assert!((q - q.round()).abs() < 1e-12 && q.round().abs() <= 2.0, "{}: turn {t}", f.id);
        }
    }
}

/// Two rooms side by side: three solid walls round them and the west wall,
/// between them, of construction `west`.
fn two_rooms(west: Option<vigil_contract::WallConstruction>) -> Layout {
    use vigil_contract::{FloorMaterial, P2040Material, Room, RoomKind, Wall, WallConstruction};
    let solid = Some(WallConstruction { material: P2040Material::Concrete, layers: 1, layer_thickness_m: 0.12 });
    let room = |id: &str, x0: f32, x1: f32| Room {
        id: id.into(),
        name: id.into(),
        kind: RoomKind::Bedroom,
        polygon: vec![[x0, 0.0], [x1, 0.0], [x1, 3.0], [x0, 3.0]],
        floor: FloorMaterial::Oak,
    };
    let wall = |id: &str, a: [f32; 2], b: [f32; 2], construction| Wall { id: id.into(), a, b, thickness_m: 0.12, height_m: 2.4, construction };
    Layout {
        name: "two rooms".into(),
        ceiling_height_m: 2.4,
        rooms: vec![room("a", -3.0, 0.0), room("b", 0.0, 4.0)],
        walls: vec![
            wall("south", [-3.0, 0.0], [4.0, 0.0], solid),
            wall("east", [4.0, 0.0], [4.0, 3.0], solid),
            wall("north", [4.0, 3.0], [-3.0, 3.0], solid),
            wall("west", [0.0, 3.0], [0.0, 0.0], west),
        ],
        openings: Vec::new(),
        furniture: Vec::new(),
        zones: Vec::new(),
    }
}

/// The shell's wall layers and outer faces are the wall's construction: a
/// solid wall one layer of its material, a stud partition its boards around
/// the cavity; a face with no room beyond is the construction's material.
#[test]
fn the_shell_builds_each_wall_from_its_construction_and_refuses_a_wall_without_one() {
    use vigil_contract::{P2040Material, WallConstruction};
    use vigil_scene::Layer;
    let stud = WallConstruction { material: P2040Material::Plasterboard, layers: 2, layer_thickness_m: 0.0125 };
    let parts = shell::shell(&two_rooms(Some(stud)), |_| 0.01).unwrap();
    let face = |id: &str| parts.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("no part {id}"));
    let b = 0.0125f32 as f64;
    let board = Layer { material: Some(shell::PAINT.into()), thickness_m: b };
    assert_eq!(face("wall/west/left").layers, vec![board.clone(), Layer { material: None, thickness_m: 0.12f32 as f64 - 2.0 * b }, board.clone()]);
    assert_eq!(face("wall/south/left").layers, vec![Layer { material: Some(shell::CONCRETE.into()), thickness_m: 0.12f32 as f64 }]);
    // South's face with no room beyond is its concrete; its room face is painted.
    assert_eq!(face("wall/south/right").material, shell::CONCRETE);
    assert_eq!(face("wall/south/left").material, shell::PAINT);
    // A plasterboard wall with no room beyond shows its board, not concrete.
    let mut l = two_rooms(Some(stud));
    l.walls[1].construction = Some(stud);
    let parts = shell::shell(&l, |_| 0.01).unwrap();
    let east: Vec<_> = parts.iter().filter(|p| p.id.starts_with("wall/east/") && p.id != "wall/east/edges").map(|p| p.material.as_str()).collect();
    assert_eq!(east, vec![shell::PAINT, shell::PAINT]);
    // One board (boarded on one face) and three.
    let one = shell::wall_layers(&WallConstruction { layers: 1, ..stud }, 0.1);
    assert_eq!(one, vec![board.clone(), Layer { material: None, thickness_m: 0.1 - b }]);
    let three = shell::wall_layers(&WallConstruction { layers: 3, ..stud }, 0.1);
    assert_eq!(three, vec![board.clone(), board.clone(), Layer { material: None, thickness_m: 0.1 - 3.0 * b }, board]);
    // A wall that states no construction: refused, by its id.
    let err = shell::shell(&two_rooms(None), |_| 0.01).unwrap_err();
    assert!(err.contains("west states no construction") && !err.contains("south"), "{err}");
    let err = Scene::shared().layout_mesh(&two_rooms(None)).unwrap_err().to_string();
    assert!(err.contains("west states no construction"), "{err}");
}
