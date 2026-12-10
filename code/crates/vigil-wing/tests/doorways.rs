//! Doorway widths on the occupancy grids, before and after the floor-plan
//! rasteriser's tie rule (vigil-mapping floor_plan.rs `TIE_M`: a cell centre
//! on a wall's edge counts as wall), for every door of every apartment.
//!
//! The grids:
//! - the World's apartment grid (vigil-world apartment.rs `rasterise`);
//! - the wing's grid (vigil-wing grid.rs);
//! - each apartment's floor-plan grid, as the robot gets it from the demo's
//!   plan (vigil-mapping `floor_plan::grid`).
//!
//! "Before" is the rule both simulator rasterisers used before the product
//! rasteriser (at 4221bc5d), vigil-nav's `Grid::fill_segment` and
//! `fill_box` over the doorways people pass (`door::passable`, the wall's
//! solid spans), rebuilt here with the same bounds. A door's width is the
//! fewest free cells across the doorway in any row of the wall's band. A
//! door passes for the robot (or a person) when that width is at least one
//! cell on the grid inflated by the robot's planning radius (or the 0.22 m
//! person clearance of the route tests, layout.rs and apartment.rs). A
//! latched door is no doorway on either side (`door::passable`): it is
//! listed, and held closed on every grid, not measured as one.
//!
//! It asserts what the engineering review decided on 2026-11-15, ruling (A), which
//! waived "no narrowing" because no passage is lost:
//! - no door that passed before fails after;
//! - no door narrows by more than one cell, in free cells, robot-centre
//!   cells or person-centre cells. The exceptions are apt-5's entry on the
//!   floor-plan grid and, at this geometry, on the wing's grid
//!   (`TWO_CELL_DOORS`; engineering review, 2026-11-20), whose old raster freed both
//!   of their tie cells: they are allowed two;
//! - every door's robot-centre width is at least `MIN_ROBOT_CELLS`.
//!
//! The physical doorways are unchanged; only the raster's tie-break is.
//! `--nocapture` prints the table.
//!
//! The geometry: the apartment's `notch` wall is the apartment's own since
//! CAREHOME's (c) (vigil-world apartment.rs `build`), on all three grids.

use std::collections::BTreeMap;
use std::rc::Rc;
use vigil_contract::door::passable;
use vigil_contract::{FurnitureKind, Layout, OpeningKind};
use vigil_mapping::floor_plan::{self, wall_extent, wall_solid_spans, FLOOR_PLAN_PAD_M, FLOOR_PLAN_RES_M, TIE_M};
use vigil_nav::Grid;
use vigil_wing::layout::build;
use vigil_world::nav_map::ROBOT_PLANNING_RADIUS_M;

/// The route tests' person clearance, m (layout.rs `staff_reach_...`, apartment.rs `bathroom_is_reachable_on_foot`).
const PERSON_M: f32 = 0.22;

/// The narrowest robot-centre doorway width allowed, in cells: the
/// bathroom door's 9 (0.36 m), the narrowest on the grids when this was
/// decided (engineering review's ruling (A), 2026-11-15).
const MIN_ROBOT_CELLS: usize = 9;

/// The rasterisation before the tie rule (vigil-world apartment.rs
/// `rasterise` and vigil-wing grid.rs at 4221bc5d): the walls' solid spans
/// between the doorways people pass, by vigil-nav's own fill.
fn before(layout: &Layout, min: [f32; 2], max: [f32; 2], res: f32) -> Grid {
    let mut g = Grid::new(min, max, res);
    for w in &layout.walls {
        let len = ((w.b[0] - w.a[0]).powi(2) + (w.b[1] - w.a[1]).powi(2)).sqrt();
        if len <= 0.0 {
            continue;
        }
        let dir = [(w.b[0] - w.a[0]) / len, (w.b[1] - w.a[1]) / len];
        for (s0, s1) in wall_solid_spans(layout, w, len) {
            g.fill_segment([w.a[0] + dir[0] * s0, w.a[1] + dir[1] * s0], [w.a[0] + dir[0] * s1, w.a[1] + dir[1] * s1], w.thickness_m);
        }
    }
    for f in &layout.furniture {
        if !matches!(f.kind, FurnitureKind::Walker | FurnitureKind::RobotDock) {
            g.fill_box(f.position, [f.size_m[0], f.size_m[1]], f.yaw_rad);
        }
    }
    g
}

struct Door {
    apartment: String,
    id: String,
    a: [f32; 2],
    dir: [f32; 2],
    offset: f32,
    width: f32,
    thickness: f32,
    /// People and the robot pass it (`door::passable`): not a latched door.
    passable: bool,
}

/// The doors of the walls whose id starts with `prefix`.
fn doors(layout: &Layout, prefix: &str, apartment: &str) -> Vec<Door> {
    layout
        .openings
        .iter()
        .filter(|o| o.kind == OpeningKind::Door && o.id.starts_with(prefix))
        .map(|o| {
            let w = layout.walls.iter().find(|w| w.id == o.wall_id).expect("a door's wall");
            let len = ((w.b[0] - w.a[0]).powi(2) + (w.b[1] - w.a[1]).powi(2)).sqrt();
            Door {
                apartment: apartment.into(),
                id: o.id.trim_start_matches(prefix).into(),
                a: w.a,
                dir: [(w.b[0] - w.a[0]) / len, (w.b[1] - w.a[1]) / len],
                offset: o.offset_m,
                width: o.width_m,
                thickness: w.thickness_m,
                passable: passable(o),
            }
        })
        .collect()
}

/// The fewest free cells across `d`'s doorway in any row of its wall's band on `g`.
fn width_cells(g: &Grid, d: &Door) -> usize {
    assert!(d.dir[0].abs() < 1e-6 || d.dir[1].abs() < 1e-6, "{} {}: the measure needs an axis-aligned wall", d.apartment, d.id);
    let n = [-d.dir[1], d.dir[0]];
    let (s0, s1) = (d.offset - 2.0 * g.res, d.offset + d.width + 2.0 * g.res);
    let corners = [s0, s1].into_iter().flat_map(|s| {
        [-1.0, 1.0].map(|k| [d.a[0] + d.dir[0] * s + n[0] * k * d.thickness, d.a[1] + d.dir[1] * s + n[1] * k * d.thickness])
    });
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in corners {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    let idx = |v: f32, o: f32, n: usize| (((v - o) / g.res).floor().max(0.0) as usize).min(n - 1);
    let mut rows: BTreeMap<usize, Vec<(f32, bool)>> = BTreeMap::new();
    for y in idx(lo[1], g.origin[1], g.h)..=idx(hi[1], g.origin[1], g.h) {
        for x in idx(lo[0], g.origin[0], g.w)..=idx(hi[0], g.origin[0], g.w) {
            let p = g.centre_of((x, y));
            let q = [p[0] - d.a[0], p[1] - d.a[1]];
            let (s, u) = (q[0] * d.dir[0] + q[1] * d.dir[1], q[0] * n[0] + q[1] * n[1]);
            if u.abs() <= d.thickness / 2.0 && (s0..=s1).contains(&s) {
                let row = if d.dir[0].abs() > 0.5 { y } else { x };
                rows.entry(row).or_default().push((s, !g.occupied((x, y))));
            }
        }
    }
    assert!(!rows.is_empty(), "{} {}: no cells in the wall's band", d.apartment, d.id);
    rows.values_mut()
        .map(|r| {
            r.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (mut best, mut run) = (0, 0);
            for &(_, free) in r.iter() {
                run = if free { run + 1 } else { 0 };
                best = best.max(run);
            }
            best
        })
        .min()
        .unwrap()
}

struct Row {
    grid: &'static str,
    apartment: String,
    door: String,
    cells: (usize, usize),
    robot: (usize, usize),
    person: (usize, usize),
    passable: bool,
}

fn measure(grid: &'static str, old: &Grid, new: &Grid, doors: &[Door], out: &mut Vec<Row>) {
    let (old_r, new_r) = (old.inflated(ROBOT_PLANNING_RADIUS_M), new.inflated(ROBOT_PLANNING_RADIUS_M));
    let (old_p, new_p) = (old.inflated(PERSON_M), new.inflated(PERSON_M));
    for d in doors {
        out.push(Row {
            grid,
            apartment: d.apartment.clone(),
            door: d.id.clone(),
            cells: (width_cells(old, d), width_cells(new, d)),
            robot: (width_cells(&old_r, d), width_cells(&new_r, d)),
            person: (width_cells(&old_p, d), width_cells(&new_p, d)),
            passable: d.passable,
        });
    }
}

/// One grid's doors with its raster before the tie rule and after.
struct Raster {
    grid: &'static str,
    doors: Vec<Door>,
    old: Rc<Grid>,
    new: Rc<Grid>,
}

/// The three grids, each apartment's doors on them, before and after.
fn rasters() -> Vec<Raster> {
    let res = FLOOR_PLAN_RES_M;
    let mut out = Vec::new();
    // The World's apartment grid, its own frame and bounds (apartment.rs:
    // the walls' extent and FLOOR_PLAN_PAD_M around it).
    let apt = vigil_world::apartment::build();
    let (lo, hi) = vigil_world::apartment::walls_extent(&apt.layout);
    let (min, max) = ([lo[0] - FLOOR_PLAN_PAD_M, lo[1] - FLOOR_PLAN_PAD_M], [hi[0] + FLOOR_PLAN_PAD_M, hi[1] + FLOOR_PLAN_PAD_M]);
    let (old, new) = (Rc::new(before(&apt.layout, min, max, res)), Rc::new(vigil_world::apartment::rasterise(&apt.layout)));
    out.push(Raster { grid: "apartment", doors: doors(&apt.layout, "", "(each)"), old, new });
    // The wing's grid (grid.rs bounds), every apartment's doors.
    let wing = build();
    let (lo, hi) = wall_extent(&wing.layout).unwrap();
    let (min, max) = ([lo[0] - FLOOR_PLAN_PAD_M, lo[1] - FLOOR_PLAN_PAD_M], [hi[0] + FLOOR_PLAN_PAD_M, hi[1] + FLOOR_PLAN_PAD_M]);
    let (old, new) = (Rc::new(before(&wing.layout, min, max, res)), Rc::new(vigil_wing::grid::rasterise(&wing.layout)));
    for s in &wing.slots {
        out.push(Raster { grid: "wing", doors: doors(&wing.layout, &format!("{}/", s.id), &s.id), old: old.clone(), new: new.clone() });
    }
    // Each apartment's floor-plan grid from its plan in the wing (the demo's), same bounds before and after.
    for s in &wing.slots {
        let p = format!("{}/", s.id);
        let l = &wing.layout;
        let plan = Layout {
            name: s.id.clone(),
            ceiling_height_m: l.ceiling_height_m,
            rooms: vec![],
            walls: l.walls.iter().filter(|w| w.id.starts_with(&p)).cloned().collect(),
            openings: l.openings.iter().filter(|o| o.id.starts_with(&p)).cloned().collect(),
            furniture: l.furniture.iter().filter(|f| f.id.starts_with(&p)).cloned().collect(),
            zones: vec![],
        };
        let new = floor_plan::grid(&plan).unwrap();
        let max = [new.origin[0] + (new.w as f32 - 0.5) * res, new.origin[1] + (new.h as f32 - 0.5) * res];
        out.push(Raster { grid: "floor plan", doors: doors(&plan, &p, &s.id), old: Rc::new(before(&plan, new.origin, max, res)), new: Rc::new(new) });
    }
    out
}

/// A door end (jamb) of `d`, `s` along its wall: where it is, its place on
/// `g`'s lattice along the wall (in cells from the first cell centre: a whole
/// number is a cell centre on the jamb line), and the cells of the wall's
/// band whose centre lies on the jamb line within `TIE_M` (the ties ruling
/// (A)'s tie rule turns to wall).
struct Jamb {
    s: f32,
    at: [f32; 2],
    lattice: f32,
    ties: Vec<(usize, usize)>,
}

fn jambs(g: &Grid, d: &Door) -> [Jamb; 2] {
    let n = [-d.dir[1], d.dir[0]];
    let along = if d.dir[0].abs() > 0.5 { 0 } else { 1 };
    [d.offset, d.offset + d.width].map(|s| {
        let at = [d.a[0] + d.dir[0] * s, d.a[1] + d.dir[1] * s];
        let lattice = (at[along] - g.origin[along]) / g.res - 0.5;
        let reach = d.thickness + 2.0 * g.res;
        let idx = |v: f32, o: f32, n: usize| (((v - o) / g.res).floor().max(0.0) as usize).min(n - 1);
        let (x0, x1) = (idx(at[0] - reach, g.origin[0], g.w), idx(at[0] + reach, g.origin[0], g.w));
        let (y0, y1) = (idx(at[1] - reach, g.origin[1], g.h), idx(at[1] + reach, g.origin[1], g.h));
        let ties = (y0..=y1)
            .flat_map(|y| (x0..=x1).map(move |x| (x, y)))
            .filter(|&c| {
                let p = g.centre_of(c);
                let q = [p[0] - d.a[0], p[1] - d.a[1]];
                let (sc, u) = (q[0] * d.dir[0] + q[1] * d.dir[1], q[0] * n[0] + q[1] * n[1]);
                u.abs() <= d.thickness / 2.0 && (sc - s).abs() <= TIE_M
            })
            .collect();
        Jamb { s, at, lattice, ties }
    })
}

/// The doors ruling (A) lets narrow by two cells are the doors whose two
/// ends are both ties on that grid: each end's line passes through cell
/// centres (within `TIE_M`), the raster before the tie rule left every one
/// of those cells free, and the tie rule makes every one wall. Printed with
/// `--nocapture`: each end's place on the lattice and its cells' states.
#[test]
fn a_door_allowed_two_cells_has_both_its_ends_on_tie_cells() {
    let rasters = rasters();
    for (grid, apartment, door) in TWO_CELL_DOORS {
        let r = rasters.iter().find(|r| r.grid == grid && r.doors.iter().any(|d| d.apartment == apartment && d.id == door)).expect("the door's grid");
        let d = r.doors.iter().find(|d| d.apartment == apartment && d.id == door).unwrap();
        println!("{grid} {apartment} {door}: grid origin {:?}, {} m cells, wall from {:?} along {:?}, thickness {} m", r.new.origin, r.new.res, d.a, d.dir, d.thickness);
        for j in jambs(&r.new, d) {
            let states: Vec<String> = j.ties.iter().map(|&c| format!("{c:?} before {} after {}", state(&r.old, c), state(&r.new, c))).collect();
            println!("  end at {} m along the wall = {:?}: lattice {:.6} cells (off a cell centre by {:.2e} m); tie cells {}", j.s, j.at, j.lattice, (j.lattice - j.lattice.round()).abs() * r.new.res, states.join(", "));
            assert!(!j.ties.is_empty(), "{grid} {apartment} {door}: the end at {} m is not a tie (lattice {})", j.s, j.lattice);
            assert!(j.ties.iter().all(|&c| !r.old.occupied(c) && r.new.occupied(c)), "{grid} {apartment} {door}: {}", states.join(", "));
        }
    }
}

fn state(g: &Grid, c: (usize, usize)) -> &'static str {
    if g.occupied(c) {
        "wall"
    } else {
        "free"
    }
}

/// The doors allowed two cells of narrowing, and only these (grid, apartment,
/// door): ruling (A) (engineering review, 2026-11-15) for apt-5's floor-plan entry,
/// extended to apt-5's entry on the wing's grid (engineering review, 2026-11-20),
/// both on the cause `a_door_allowed_two_cells_has_both_its_ends_on_tie_cells`
/// shows: both door ends on tie cells the old raster left free.
const TWO_CELL_DOORS: [(&str, &str, &str); 2] = [("floor plan", "apt-5", "door-entry"), ("wing", "apt-5", "door-entry")];

#[test]
fn no_doorway_loses_its_passage_and_none_narrows_more_than_decided() {
    let mut rows = Vec::new();
    for r in rasters() {
        measure(r.grid, &r.old, &r.new, &r.doors, &mut rows);
    }
    println!("| grid | apartment | door | free cells before | after | robot centre cells (r = {ROBOT_PLANNING_RADIUS_M} m) before | after | person centre cells (r = {PERSON_M} m) before | after |");
    println!("|---|---|---|---|---|---|---|---|---|");
    for r in &rows {
        println!(
            "| {} | {} | {}{} | {} | {} | {} | {} | {} | {} |",
            r.grid,
            r.apartment,
            r.door,
            if r.passable { "" } else { " (latched: closed)" },
            r.cells.0,
            r.cells.1,
            r.robot.0,
            r.robot.1,
            r.person.0,
            r.person.1
        );
    }
    // A latched door is no doorway before or after, on any grid (`door::passable`).
    let open_latched: Vec<String> = rows
        .iter()
        .filter(|r| !r.passable && (r.cells, r.robot, r.person) != ((0, 0), (0, 0), (0, 0)))
        .map(|r| format!("{} {} {}: cells {:?}, robot {:?}, person {:?}", r.grid, r.apartment, r.door, r.cells, r.robot, r.person))
        .collect();
    assert!(open_latched.is_empty(), "latched doors with free cells across them: {open_latched:?}");
    let (latched, rows): (Vec<Row>, Vec<Row>) = rows.into_iter().partition(|r| !r.passable);
    let lost: Vec<String> = rows
        .iter()
        .filter(|r| (r.robot.0 > 0 && r.robot.1 == 0) || (r.person.0 > 0 && r.person.1 == 0))
        .map(|r| format!("{} {} {}", r.grid, r.apartment, r.door))
        .collect();
    assert!(lost.is_empty(), "doorways that lost their passage: {lost:?}");
    // The decided narrowing (engineering review's ruling (A), 2026-11-15): at most one
    // cell per door, the door-end tie cell turning to wall; two for the doors
    // whose old raster freed both of their tie cells (`TWO_CELL_DOORS`, each
    // proven by `a_door_allowed_two_cells_has_both_its_ends_on_tie_cells`).
    let allowed = |r: &Row| if TWO_CELL_DOORS.contains(&(r.grid, r.apartment.as_str(), r.door.as_str())) { 2 } else { 1 };
    let over: Vec<String> = rows
        .iter()
        .filter(|r| {
            let n = allowed(r);
            r.cells.0 > r.cells.1 + n || r.robot.0 > r.robot.1 + n || r.person.0 > r.person.1 + n
        })
        .map(|r| format!("{} {} {}: cells {:?}, robot {:?}, person {:?}", r.grid, r.apartment, r.door, r.cells, r.robot, r.person))
        .collect();
    assert!(over.is_empty(), "doorways narrowed more than decided (before, after): {over:?}");
    let tight: Vec<String> =
        rows.iter().filter(|r| r.robot.1 < MIN_ROBOT_CELLS).map(|r| format!("{} {} {}: {} cells", r.grid, r.apartment, r.door, r.robot.1)).collect();
    assert!(tight.is_empty(), "robot-centre doorway width under {MIN_ROBOT_CELLS} cells: {tight:?}");
    // Every door of every apartment on the three grids: three doorways and the
    // latched patio door each.
    assert_eq!((rows.len(), latched.len()), (3 + 2 * 8 * 3, 1 + 2 * 8), "every door of every apartment on the three grids");
}
