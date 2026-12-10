//! Every wall the simulator authors states its construction, by its function
//! [D] (docs/RESIDENTS.md, "Wall construction"), and the models of wall
//! build-up take that construction and nothing else: the apartment
//! (`vigil_world::apartment::build` and the N-07 record's layouts) and the
//! wing (`vigil_wing::layout`).
//!
//!   cargo test --release -p vigil-wing --test wall_construction -- --nocapture
//!
//! prints the per-wall list (id, function, construction) of the apartment
//! and the wing.

use vigil_contract::{check_constructions, Layout, P2040Material, Wall};
use vigil_scene::shell::{self, wall_layers, BOARD_M, CONCRETE, PAINT};
use vigil_scene::{Layer, Radar, Scene};
use vigil_world::apartment::{self, n07, WallFunction};
use WallFunction::{Envelope, FireSeparating, SuiteInternal};

/// The function of every wall [D] (docs/RESIDENTS.md, "Wall construction"):
/// the apartment's walls (`apt-N/<id>` in the wing, the same in every
/// apartment; `notch` last, the apartment's own since CAREHOME's (c)), then
/// the wing's own.
const FUNCTIONS: [(&str, WallFunction); 30] = [
    ("w-south", FireSeparating),
    ("w-east", FireSeparating),
    ("w-living-north", FireSeparating),
    ("w-north", FireSeparating),
    ("w-west", Envelope),
    ("w-bed-east", SuiteInternal),
    ("w-bath-south", SuiteInternal),
    ("w-bath-east", FireSeparating),
    ("w-bath-duct", SuiteInternal),
    ("w-bath-cistern", SuiteInternal),
    ("notch", FireSeparating),
    ("gap-w-0", FireSeparating),
    ("gap-w-1", FireSeparating),
    ("gap-w-2", FireSeparating),
    ("gap-e-0", FireSeparating),
    ("gap-e-1", FireSeparating),
    ("gap-e-2", FireSeparating),
    // The compartment walls closing the corridor at its ends (layout.rs `compartment_walls`).
    ("c-south", FireSeparating),
    ("c-north", FireSeparating),
    ("s-south", Envelope),
    ("s-west", Envelope),
    ("s-east", Envelope),
    ("s-utility", FireSeparating),
    ("s-staff", FireSeparating),
    ("n-north", Envelope),
    ("n-west", Envelope),
    ("n-east", Envelope),
    ("n-dining", FireSeparating),
    ("n-nurse-west", FireSeparating),
    ("n-nurse-north", FireSeparating),
];

/// A wall's function from the record above (`apt-N/<id>` is the apartment's `<id>`).
fn function_of(id: &str) -> WallFunction {
    let own = id.split_once('/').map_or(id, |(_, w)| w);
    FUNCTIONS.iter().find(|(w, _)| *w == own).unwrap_or_else(|| panic!("{id}: no function recorded")).1
}

/// Every layout the simulator authors: the apartment, the N-07 record's, and
/// the wing of each.
fn layouts() -> Vec<(String, Layout)> {
    let apartments = [
        ("B".to_string(), apartment::build()),
        ("A1NoSofa".into(), n07::build_option(n07::EnsuiteOption::A1NoSofa)),
        ("A1ShallowSofa".into(), n07::build_option(n07::EnsuiteOption::A1ShallowSofa)),
        ("before N-07".into(), n07::pre_n07()),
    ];
    let mut out = Vec::new();
    for (name, apt) in apartments {
        out.push((format!("apartment {name}"), apt.layout.clone()));
        out.push((format!("wing {name}"), vigil_wing::layout::build_with(apt).layout));
    }
    out
}

fn scene_shell(layout: &Layout) -> Vec<vigil_scene::Part> {
    let scene = Scene::shared();
    shell::shell(layout, |m| scene.material(m).and_then(|x| x.layer_m.as_ref()).map_or(0.0, |v| v.value)).unwrap_or_else(|e| panic!("{e}"))
}

/// Every simulated wall states the construction of its function; a solid
/// wall is one layer of exactly its own thickness. Prints the per-wall list.
#[test]
fn every_simulated_wall_states_the_construction_of_its_function() {
    for (name, layout) in layouts() {
        check_constructions(&layout).unwrap_or_else(|e| panic!("{name}: {e}"));
        for w in &layout.walls {
            let f = function_of(&w.id);
            let c = w.construction.unwrap_or_else(|| panic!("{name} {}: no construction", w.id));
            assert_eq!(c, f.construction(w.thickness_m), "{name} {}: not its function's ({f:?})", w.id);
            if c.material == P2040Material::Concrete {
                assert!(c.layers == 1 && c.layer_thickness_m == w.thickness_m, "{name} {}: a solid wall is one layer of its thickness: {c:?}", w.id);
            }
        }
    }
    let apt = apartment::build().layout;
    let wing = vigil_wing::layout::build().layout;
    // The apartment's 11 include its notch wall (CAREHOME's (c)); the wing's 107 are unchanged by it.
    assert_eq!((apt.walls.len(), wing.walls.len()), (11, 107), "the walls of the apartment and the wing");
    for (name, layout) in [("apartment", &apt), ("wing", &wing)] {
        println!("== {name}: {} walls (id | function | material | layers | layer m | wall m)", layout.walls.len());
        for w in &layout.walls {
            let c = w.construction.unwrap();
            println!("{} | {:?} | {:?} | {} | {} | {}", w.id, function_of(&w.id), c.material, c.layers, c.layer_thickness_m, w.thickness_m);
        }
    }
}

/// The scene shell (the scene meshes, and M4's radar wall loss, which reads
/// its layers) builds every wall from its construction: its layers are the
/// construction's, each layer's ITU-R P.2040 class (the scene manifest, the
/// radar's and the radio's material) is the construction's material, and a
/// face with no room beyond shows the construction's material.
#[test]
fn every_model_of_wall_build_up_reads_the_construction() {
    let scene = Scene::shared();
    for (name, layout) in layouts() {
        let parts = scene_shell(&layout);
        for w in &layout.walls {
            let c = w.construction.unwrap();
            let want = wall_layers(&c, w.thickness_m as f64);
            for side in ["left", "right", "edges"] {
                let id = format!("wall/{}/{side}", w.id);
                let p = parts.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("{name}: no {id}"));
                assert_eq!(p.layers, want, "{name} {id}");
                if side != "edges" && p.material != PAINT {
                    assert_eq!(p.material, shell::wall_material(c.material), "{name} {id}: a face with no room beyond");
                }
            }
            for l in want.iter().filter_map(|l| l.material.as_ref()) {
                let Radar::P2040 { class, .. } = scene.material(l).unwrap().radar() else { panic!("{l}: no P.2040 row") };
                assert_eq!(class, format!("{:?}", c.material), "{name} {}: layer {l}", w.id);
            }
        }
    }
}

/// The shell's wall build-up before the walls stated a construction
/// (vigil-scene shell.rs at tree 7c2f9620), kept here as the record the
/// new layers are compared with: a wall with a room on both sides was two
/// 12.5 mm boards around air, any other a concrete core of its thickness;
/// a face with no room beyond was concrete.
fn shell_before(layout: &Layout, w: &Wall) -> (Vec<Layer>, [&'static str; 2]) {
    let in_room = |p: [f64; 2]| layout.rooms.iter().any(|r| r.contains([p[0] as f32, p[1] as f32]));
    let (a, b) = ([w.a[0] as f64, w.a[1] as f64], [w.b[0] as f64, w.b[1] as f64]);
    let len = (b[0] - a[0]).hypot(b[1] - a[1]);
    let t = w.thickness_m as f64;
    let u = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    let n = [-u[1], u[0]];
    let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let probe = |side: f64| in_room([mid[0] + n[0] * side * (t / 2.0 + 0.05), mid[1] + n[1] * side * (t / 2.0 + 0.05)]);
    let (left, right) = (probe(1.0), probe(-1.0));
    let layers = if !(left && right) {
        vec![Layer { material: Some(CONCRETE.into()), thickness_m: t }]
    } else {
        let board = Layer { material: Some(PAINT.into()), thickness_m: BOARD_M };
        vec![board.clone(), Layer { material: None, thickness_m: (t - 2.0 * BOARD_M).max(0.0) }, board]
    };
    let face = |room: bool| if room { PAINT } else { CONCRETE };
    (layers, [face(left), face(right)])
}

/// The scene shell's layers are unchanged (to the f32 board, 1.9e-10 m) for
/// every wall where the old rule and the decided construction agree; they
/// change exactly on the walls the old rule took for stud partitions because
/// a room lay on both sides, which are fire-separating concrete. Every face
/// keeps its material.
#[test]
fn the_shell_is_unchanged_but_for_the_walls_the_old_rule_took_for_partitions() {
    let same = |x: &[Layer], y: &[Layer]| x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.material == q.material && (p.thickness_m - q.thickness_m).abs() < 1e-9);
    let changed_in_wing: Vec<String> = (1..=8)
        .map(|n| format!("apt-{n}/w-east"))
        .chain(["apt-1/w-south", "apt-8/w-south", "apt-4/w-north", "apt-5/w-north"].map(String::from))
        .chain(["s-utility", "s-staff", "n-dining", "n-nurse-west", "n-nurse-north", "c-south", "c-north"].map(String::from))
        .collect();
    for (name, layout, expected) in [("apartment", apartment::build().layout, Vec::new()), ("wing", vigil_wing::layout::build().layout, changed_in_wing)] {
        let parts = scene_shell(&layout);
        let mut changed = Vec::new();
        for w in &layout.walls {
            let (before, faces) = shell_before(&layout, w);
            let left = parts.iter().find(|p| p.id == format!("wall/{}/left", w.id)).unwrap();
            let right = parts.iter().find(|p| p.id == format!("wall/{}/right", w.id)).unwrap();
            assert_eq!([left.material.as_str(), right.material.as_str()], faces, "{name} {}: face materials", w.id);
            if !same(&left.layers, &before) {
                assert_eq!(w.construction.unwrap().material, P2040Material::Concrete, "{name} {}", w.id);
                changed.push(w.id.clone());
            }
        }
        changed.sort();
        let mut expected = expected;
        expected.sort();
        assert_eq!(changed, expected, "{name}: the walls whose layers changed");
        println!("{name}: {} of {} walls' layers changed: {changed:?}", changed.len(), layout.walls.len());
    }
}

/// DEVICES' radio check, as plain arithmetic on the constructions: the
/// solver gives a wall max(1, round(total / dx)) cells at dx 0.025 m, its
/// total the boards' for a stud wall and the wall's for a solid one. The
/// partitions' 2 x 12.5 mm is 1 cell, 0.12 m concrete 5.
#[test]
fn the_radio_solvers_cells_from_each_construction() {
    let dx = 0.025f64;
    let cells = |total: f64| ((total / dx).round() as i64).max(1);
    assert_eq!((cells(2.0 * 0.0125), cells(0.12)), (1, 5));
    for (name, layout) in layouts() {
        for w in &layout.walls {
            let c = w.construction.unwrap();
            let (total, want) = match c.material {
                P2040Material::Plasterboard => (c.layers as f64 * c.layer_thickness_m as f64, 1),
                P2040Material::Concrete => (w.thickness_m as f64, 5),
            };
            assert_eq!(cells(total), want, "{name} {}: {total} m", w.id);
        }
    }
}
