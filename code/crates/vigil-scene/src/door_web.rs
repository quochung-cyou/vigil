//! The door leaf for the website (web/src/scene/apartment/doorLeaf.ts): the
//! cases its port of `vigil_contract::door::leaf_box` is held to, and the
//! leaf's material as the scene manifest gives it. Written into
//! `TS_RS_EXPORT_DIR` (web/src/data/contract/generated), and kept current
//! by tools/contract/ts_sync.py --check like every generated file.

use crate::Scene;
use serde_json::{json, Value};
use vigil_contract::door::{leaf_box, DOOR_LEAF_MATERIAL, DOOR_OPEN_RAD};
use vigil_contract::*;

/// One wall from `a` to `b` (0.12 m thick), a room either side of it, and a
/// 0.85 m door from 0.6 m along it whose leaf (0.04 m) hangs on `hinge` and
/// swings into the room on the wall's left (`left`) or right.
fn one_door(a: P2, b: P2, hinge: HingeEnd, left: bool) -> Layout {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let n = dx.hypot(dy);
    let off = [-dy / n * 2.0, dx / n * 2.0];
    let quad = |s: f32| vec![a, b, [b[0] + s * off[0], b[1] + s * off[1]], [a[0] + s * off[0], a[1] + s * off[1]]];
    let room = |id: &str, polygon: Vec<P2>| Room { id: id.into(), name: id.into(), kind: RoomKind::Bedroom, polygon, floor: FloorMaterial::Oak };
    Layout {
        name: "door".into(),
        ceiling_height_m: 2.4,
        rooms: vec![room("left", quad(1.0)), room("right", quad(-1.0))],
        walls: vec![Wall { id: "w".into(), a, b, thickness_m: 0.12, height_m: 2.4, construction: None }],
        openings: vec![Opening {
            id: "d".into(),
            wall_id: "w".into(),
            kind: OpeningKind::Door,
            offset_m: 0.6,
            width_m: 0.85,
            sill_m: 0.0,
            height_m: 2.05,
            leaf: Some(DoorLeaf { hinge, swings_into: if left { "left" } else { "right" }.into(), thickness_m: 0.04, closer: DoorCloser::None }),
        }],
        furniture: vec![],
        zones: vec![],
    }
}

#[test]
fn write_the_door_leaf_for_the_web() {
    let Ok(dir) = std::env::var("TS_RS_EXPORT_DIR") else {
        panic!("TS_RS_EXPORT_DIR is set by code/.cargo/config.toml");
    };
    let dir = std::path::Path::new(&dir);
    let (c30, s30) = (30f32.to_radians().cos(), 30f32.to_radians().sin());
    let mut no_leaf = one_door([0.0, 0.0], [0.0, 3.0], HingeEnd::End, true);
    no_leaf.openings[0].leaf = None;
    // A final exit's door: one room, the leaf opening away from it (door::OUTSIDE).
    let mut outside = one_door([0.0, 0.0], [0.0, 3.0], HingeEnd::Start, true);
    outside.rooms.retain(|r| r.id == "left");
    if let Some(l) = outside.openings[0].leaf.as_mut() {
        l.swings_into = vigil_contract::door::OUTSIDE.into();
        l.closer = DoorCloser::Latched;
    }
    let layouts: Vec<(&str, Layout)> = vec![
        ("north-end-left", one_door([0.0, 0.0], [0.0, 3.0], HingeEnd::End, true)),
        ("north-start-left", one_door([0.0, 0.0], [0.0, 3.0], HingeEnd::Start, true)),
        ("north-end-right", one_door([0.0, 0.0], [0.0, 3.0], HingeEnd::End, false)),
        ("oblique-start-right", one_door([1.0, 1.0], [1.0 + 3.0 * c30, 1.0 + 3.0 * s30], HingeEnd::Start, false)),
        ("west-end-left", one_door([3.0, 2.0], [0.0, 2.0], HingeEnd::End, true)),
        ("start-outside", outside),
        ("no-leaf", no_leaf),
    ];
    let angles = [0.0, 0.123, DOOR_OPEN_RAD / 6.0, DOOR_OPEN_RAD / 3.0, 0.5, DOOR_OPEN_RAD / 2.0, 1.0, DOOR_OPEN_RAD * 5.0 / 6.0, 1.5, DOOR_OPEN_RAD];
    let mut cases: Vec<Value> = Vec::new();
    for (name, lay) in &layouts {
        for (id, a) in angles.iter().map(|a| ("d", *a)).chain([("nowhere", 0.0)]) {
            let leaf = leaf_box(lay, id, a).map(|b| json!({ "centre": b.centre, "zM": b.z_m, "sizeM": b.size_m, "yawRad": b.yaw_rad, "hinge": b.hinge }));
            cases.push(json!({ "layout": name, "openingId": id, "openRad": a, "leaf": leaf }));
        }
    }
    let layouts: serde_json::Map<String, Value> = layouts.iter().map(|(n, l)| (n.to_string(), serde_json::to_value(l).unwrap())).collect();
    let write = |file: &str, v: &Value| {
        let path = dir.join(file);
        std::fs::write(&path, serde_json::to_string_pretty(v).unwrap() + "\n").unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    };
    write("doorLeafCases.json", &json!({ "layouts": layouts, "cases": cases }));
    let m = Scene::shared().material(DOOR_LEAF_MATERIAL).unwrap_or_else(|| panic!("{DOOR_LEAF_MATERIAL} is not in the scene manifest"));
    write(
        "doorLeafMaterial.json",
        &json!({
            "id": DOOR_LEAF_MATERIAL,
            "what": m.what,
            "nir850": m.nir850.value,
            "pbr": { "baseColor": m.pbr.base_color, "roughness": m.pbr.roughness, "metallic": m.pbr.metallic },
        }),
    );
}
