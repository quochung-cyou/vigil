//! The two rules every planning grid keeps now that one product rasteriser
//! makes them (vigil-mapping floor_plan.rs; B41's re-cut conditions (a) and
//! (b), engineering review, 2026-11-19), on the three grids the robot and the
//! people plan on, in all 8 apartments:
//! - the World's apartment grid (vigil-world `apartment::rasterise` of the
//!   layout each apartment's World runs, `apartment::build_for` its
//!   resident);
//! - the wing's grid (vigil-wing `grid::rasterise`);
//! - each apartment's floor-plan grid, as the robot gets it from the demo's
//!   plan (vigil-mapping `floor_plan::grid`).
//!
//! (a) The grid covers the apartment's whole extent, taken from the layout:
//! every point of every room's floor, and every wall's end points, is inside
//! it. (A fixed extent, [−0.3, −0.3] to [8.8, 4.3], dropped the rows above
//! y 4.3, where the en-suite and its door (y 3.62–4.47) are.)
//!
//! (b) A latched door stays closed to routing (vigil-contract
//! `door::passable`; its release on the fire alarm is not modelled, and the
//! contract has no other held-shut state): its doorway is wall, and no route
//! between its two sides goes through it. Every door people pass is cut.
//!
//! The last test shows both checks fail on the stale cut's two rules (the
//! fixed extent, and every door cut, latched or not).

use vigil_contract::door::passable;
use vigil_contract::{DoorCloser, Layout, Opening, OpeningKind, Room, Wall};
use vigil_mapping::floor_plan::{self, FLOOR_PLAN_RES_M};
use vigil_nav::Grid;
use vigil_wing::layout::build;

/// One apartment's floor plan cut from the wing layout by its id prefix (the
/// demo's import, vigil-cloud demo.rs `floor_plan`).
fn plan_of(wing: &Layout, id: &str) -> Layout {
    let p = format!("{id}/");
    Layout {
        name: id.into(),
        ceiling_height_m: wing.ceiling_height_m,
        rooms: wing.rooms.iter().filter(|r| r.id.starts_with(&p)).cloned().collect(),
        walls: wing.walls.iter().filter(|w| w.id.starts_with(&p)).cloned().collect(),
        openings: wing.openings.iter().filter(|o| o.id.starts_with(&p)).cloned().collect(),
        furniture: wing.furniture.iter().filter(|f| f.id.starts_with(&p)).cloned().collect(),
        zones: vec![],
    }
}

/// The layout each of the 8 apartments' Worlds runs (its resident's, in order).
fn world_layouts() -> Vec<Layout> {
    let roster = vigil_day::residents::roster();
    assert_eq!(roster.len(), 8, "8 apartments, one resident each");
    roster.iter().map(|r| vigil_world::apartment::build_for(r.uses_walking_aid).layout).collect()
}

/// Each grid with the layout it was rasterised from and the apartment's
/// prefix in that layout ("" for the World's own frame), for all 8
/// apartments.
fn grids() -> Vec<(String, Layout, String, Grid)> {
    let wing = build();
    assert_eq!(wing.slots.len(), 8);
    let mut out = Vec::new();
    let wing_grid = vigil_wing::grid::rasterise(&wing.layout);
    for (s, world) in wing.slots.iter().zip(world_layouts()) {
        let world_grid = vigil_world::apartment::rasterise(&world);
        out.push((format!("{} World", s.id), world, String::new(), world_grid));
        out.push((format!("{} wing", s.id), wing.layout.clone(), format!("{}/", s.id), wing_grid.clone()));
        let plan = plan_of(&wing.layout, &s.id);
        let plan_grid = floor_plan::grid(&plan).expect("the plan rasterises");
        out.push((format!("{} floor plan", s.id), plan, format!("{}/", s.id), plan_grid));
    }
    out
}

/// The points of `room`'s floor on a lattice at half a cell of `res`, and its corners.
fn floor_points(room: &Room, res: f32) -> Vec<[f32; 2]> {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in &room.polygon {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    let step = res / 2.0;
    let (nx, ny) = (((hi[0] - lo[0]) / step).ceil() as usize, ((hi[1] - lo[1]) / step).ceil() as usize);
    let mut out: Vec<[f32; 2]> = (0..=ny)
        .flat_map(|j| (0..=nx).map(move |i| [(lo[0] + i as f32 * step).min(hi[0]), (lo[1] + j as f32 * step).min(hi[1])]))
        .filter(|&p| room.contains(p))
        .collect();
    out.extend(room.polygon.iter().copied());
    out
}

/// (a)'s findings for `g` against the rooms and walls of `layout` under
/// `prefix`, and how many rooms were checked.
fn extent_problems(name: &str, layout: &Layout, prefix: &str, g: &Grid) -> (Vec<String>, usize) {
    let mut problems = Vec::new();
    let rooms: Vec<&Room> = layout.rooms.iter().filter(|r| r.id.starts_with(prefix)).collect();
    assert!(rooms.len() >= 3, "{name}: its bedroom, bathroom and living room");
    for room in &rooms {
        let outside: Vec<[f32; 2]> = floor_points(room, g.res).into_iter().filter(|&p| g.cell_of(p).is_none()).collect();
        if !outside.is_empty() {
            problems.push(format!("{name}: {} points of {} lie outside the grid (origin {:?}, {}x{} cells), first {:?}", outside.len(), room.id, g.origin, g.w, g.h, outside[0]));
        }
    }
    let walls: Vec<&Wall> = layout.walls.iter().filter(|w| w.id.starts_with(prefix)).collect();
    assert!(!walls.is_empty(), "{name}");
    for w in walls {
        for p in [w.a, w.b] {
            if g.cell_of(p).is_none() {
                problems.push(format!("{name}: wall {} end {p:?} outside the grid", w.id));
            }
        }
    }
    (problems, rooms.len())
}

/// (a): every room's floor and every wall's end points are inside each grid.
#[test]
fn every_room_cell_is_inside_every_planning_grid_in_all_8_apartments() {
    let mut checked = 0;
    for (name, layout, prefix, g) in grids() {
        let (problems, rooms) = extent_problems(&name, &layout, &prefix, &g);
        assert!(problems.is_empty(), "{problems:#?}");
        checked += rooms;
    }
    assert!(checked >= 8 * 3 * 3, "{checked} rooms checked");
}

/// The wall `o` is cut into, with its unit direction.
fn wall_of<'a>(layout: &'a Layout, o: &Opening) -> (&'a Wall, [f32; 2]) {
    let w = layout.walls.iter().find(|w| w.id == o.wall_id).expect("a door's wall");
    let len = (w.b[0] - w.a[0]).hypot(w.b[1] - w.a[1]);
    (w, [(w.b[0] - w.a[0]) / len, (w.b[1] - w.a[1]) / len])
}

/// Whether `p` lies in `o`'s doorway: across its wall's thickness, between its jambs.
fn in_doorway(w: &Wall, dir: [f32; 2], o: &Opening, p: [f32; 2]) -> bool {
    let q = [p[0] - w.a[0], p[1] - w.a[1]];
    let (s, u) = (q[0] * dir[0] + q[1] * dir[1], -q[0] * dir[1] + q[1] * dir[0]);
    u.abs() <= w.thickness_m / 2.0 && s > o.offset_m && s < o.offset_m + o.width_m
}

/// What (b) counted on one grid.
#[derive(Default)]
struct Doors {
    latched: usize,
    cut: usize,
    routed: usize,
}

/// (b)'s findings for `g` against the doors of `layout` under `prefix`
/// (whether each is latched is the layout's), and what was counted.
fn door_problems(name: &str, layout: &Layout, prefix: &str, g: &Grid) -> (Vec<String>, Doors) {
    let (mut problems, mut n) = (Vec::new(), Doors::default());
    for o in layout.openings.iter().filter(|o| o.kind == OpeningKind::Door && o.id.starts_with(prefix)) {
        let (w, dir) = wall_of(layout, o);
        let nrm = [-dir[1], dir[0]];
        let s_mid = o.offset_m + o.width_m / 2.0;
        let at = |s: f32, u: f32| [w.a[0] + dir[0] * s + nrm[0] * u, w.a[1] + dir[1] * s + nrm[1] * u];
        // The doorway's cells: their centres across the wall between the jambs.
        let doorway: Vec<(usize, usize)> = (0..g.h).flat_map(|y| (0..g.w).map(move |x| (x, y))).filter(|&c| in_doorway(w, dir, o, g.centre_of(c))).collect();
        assert!(!doorway.is_empty(), "{name} {}: no cell centre in its doorway", o.id);
        if passable(o) {
            // Cut: straight across the wall at the doorway's middle, every cell is free.
            if !(-4..=4).all(|k| g.free_at(at(s_mid, k as f32 * w.thickness_m / 8.0))) {
                problems.push(format!("{name} {}: the doorway is not cut at its middle", o.id));
            }
            n.cut += 1;
            continue;
        }
        // Closed: the doorway is wall, and a route from one side of it to the
        // other (on the grid's own free cells) never goes through it.
        let free = doorway.iter().filter(|&&c| !g.occupied(c)).count();
        if free > 0 {
            problems.push(format!("{name} {}: {free} of its {} doorway cells are free", o.id, doorway.len()));
        }
        let off = w.thickness_m / 2.0 + 0.2;
        let (a, b) = (at(s_mid, off), at(s_mid, -off));
        if g.free_at(a) && g.free_at(b) {
            if let Some(path) = vigil_nav::plan(g, a, b) {
                let crosses = path.windows(2).any(|s| {
                    (0..=8).any(|k| {
                        let t = k as f32 / 8.0;
                        in_doorway(w, dir, o, [s[0][0] + (s[1][0] - s[0][0]) * t, s[0][1] + (s[1][1] - s[0][1]) * t])
                    })
                });
                if crosses {
                    problems.push(format!("{name} {}: a route goes through the latched door", o.id));
                }
                n.routed += 1;
            }
        }
        n.latched += 1;
    }
    (problems, n)
}

/// (b): no route crosses a latched opening, and every passable one is cut.
#[test]
fn no_route_crosses_a_latched_door_and_every_passable_door_is_cut() {
    let mut total = Doors::default();
    for (name, layout, prefix, g) in grids() {
        let (problems, n) = door_problems(&name, &layout, &prefix, &g);
        assert!(problems.is_empty(), "{problems:#?}");
        total = Doors { latched: total.latched + n.latched, cut: total.cut + n.cut, routed: total.routed + n.routed };
    }
    // The patio door, latched, in each of the 8 apartments on each of the
    // 3 grids; the other three doors of each passed.
    assert_eq!((total.latched, total.cut), (8 * 3, 8 * 3 * 3), "latched and cut doors");
    // On the World's grid the floor outside the patio door is reachable the
    // long way round (through the entry door): those routes were checked.
    assert!(total.routed >= 8, "{} routes around a latched door checked", total.routed);
}

/// The sha256 of a grid: its size, origin and cell size (as f32 bits, little
/// endian), then one byte per cell, row by row, 1 occupied.
fn grid_sha256(g: &Grid) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update((g.w as u64).to_le_bytes());
    h.update((g.h as u64).to_le_bytes());
    for v in [g.origin[0], g.origin[1], g.res] {
        h.update(v.to_bits().to_le_bytes());
    }
    let cells: Vec<u8> = (0..g.h).flat_map(|y| (0..g.w).map(move |x| (x, y))).map(|c| u8::from(g.occupied(c))).collect();
    h.update(&cells);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A measurement, not a check (ignored): one `GRID` line per planning grid,
/// its name, size and `grid_sha256`, so two commits' rasters can be compared
/// with `diff` (a rasteriser refactor that must not change a cell). Run, from
/// `code/`:
///   cargo test --offline --release -p vigil-wing --test planning_grids -- --ignored --nocapture
#[test]
#[ignore]
fn planning_grid_digests() {
    let mut seen = std::collections::BTreeSet::new();
    for (name, _, _, g) in grids() {
        let name = if name.ends_with(" wing") { "wing".to_string() } else { name };
        if seen.insert(name.clone()) {
            println!("GRID {name} {}x{} sha256 {}", g.w, g.h, grid_sha256(&g));
        }
    }
    assert_eq!(seen.len(), 1 + 8 * 2, "the wing grid and each apartment's World and floor-plan grids");
}

/// Both checks bite on the stale cut's two rules, in every apartment's
/// World grid: its fixed extent drops rooms' floor (a), and cutting every
/// door, latched or not (the same grid as the layout with its latches
/// released), opens the patio door to routes (b).
#[test]
fn the_checks_fail_on_the_stale_cut_s_extent_and_every_door_rule() {
    for (i, world) in world_layouts().into_iter().enumerate() {
        let name = format!("apartment {} World, stale", i + 1);
        let fixed = floor_plan::rasterise_in(&world, [-0.3, -0.3], [8.8, 4.3], FLOOR_PLAN_RES_M);
        let (problems, _) = extent_problems(&name, &world, "", &fixed);
        assert!(problems.iter().any(|p| p.contains("bathroom")) && problems.iter().any(|p| p.contains("bedroom")), "{problems:#?}");
        let mut every_door = world.clone();
        for o in every_door.openings.iter_mut() {
            if let Some(leaf) = o.leaf.as_mut().filter(|l| l.closer == DoorCloser::Latched) {
                leaf.closer = DoorCloser::None;
            }
        }
        let (problems, n) = door_problems(&name, &world, "", &vigil_world::apartment::rasterise(&every_door));
        assert_eq!(n.latched, 1, "the patio door");
        assert!(problems.iter().any(|p| p.contains("doorway cells are free")) && problems.iter().any(|p| p.contains("a route goes through")), "{problems:#?}");
    }
}
