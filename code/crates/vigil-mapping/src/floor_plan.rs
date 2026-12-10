//! A floor plan's occupancy for the robot's planner (`vigil-layout/1`, the
//! contract's `Layout`): the walls with the doorways people pass cut out
//! (vigil-contract `door::passable`: every door but a latched one), and the
//! fixed furniture. This is the one implementation. The device builds a
//! floor-plan map's grid with [`grid`]; the simulator's apartment
//! (vigil-world apartment.rs) and wing (vigil-wing grid.rs) call
//! [`rasterise_in`] with their own bounds, both the walls' extent and
//! FLOOR_PLAN_PAD_M around it. A wall's pieces between its doors are
//! [`wall_solid_spans`], the one rule (vigil-world footprint.rs's shapes use
//! it too).

use vigil_contract::door::passable;
use vigil_contract::{FurnitureKind, Layout, Wall};
use vigil_nav::Grid;

/// A floor plan's cell size, m [D]. It is the 4 cm the robot's planner has
/// run on since the start (vigil-world apartment.rs, vigil-wing grid.rs).
/// `Navigator::keep_out_inflation`'s res·√2 term is computed from it.
pub const FLOOR_PLAN_RES_M: f32 = 0.04;

/// How far a floor plan's grid reaches beyond its outermost wall points, m
/// [D]. It is the simulator's 0.3 m (vigil-world apartment.rs, vigil-wing
/// grid.rs): more than half a wall's thickness plus the robot's radius, so
/// a wall's inflation stays inside the grid.
pub const FLOOR_PLAN_PAD_M: f32 = 0.3;

/// How close to a wall's or a piece of furniture's edge a cell centre still
/// counts as inside it, m [D].
/// - A plan's round numbers put door ends and wall faces exactly on cell
///   centres. f32 rounding then decides that tie differently in a frame
///   turned by half a turn: 9 cells of the wing's east-row apartment, at its
///   door ends.
/// - 0.1 mm is three orders above the rounding of coordinates up to 30 m
///   (about 2e-6 m) and three below the 4 cm cell.
/// - So a tie counts as wall in every frame, conservatively, and the grid of
///   a placed plan is the same grid with its cells moved (design 8.4 R3).
pub const TIE_M: f32 = 1e-4;

/// sin and cos with exact values at multiples of π/2 (an axis-aligned box
/// stays axis-aligned in a frame turned by a quarter or half turn).
fn sin_cos_snapped(yaw: f32) -> (f32, f32) {
    let snap = |v: f32| {
        if v.abs() < 1e-6 {
            0.0
        } else if (v.abs() - 1.0).abs() < 1e-6 {
            v.signum()
        } else {
            v
        }
    };
    let (s, c) = yaw.sin_cos();
    (snap(s), snap(c))
}

/// Mark the cells whose centre lies in the rotated box (centre, [width x,
/// depth y], yaw), grown by TIE_M on every side.
fn fill_box(g: &mut Grid, centre: [f32; 2], size: [f32; 2], yaw: f32) {
    let (s, c) = sin_cos_snapped(yaw);
    let (hx, hy) = (size[0] / 2.0 + TIE_M, size[1] / 2.0 + TIE_M);
    let r = (hx * hx + hy * hy).sqrt();
    let index = |v: f32, o: f32| ((v - o) / g.res).floor();
    let x0 = index(centre[0] - r, g.origin[0]).max(0.0) as usize;
    let y0 = index(centre[1] - r, g.origin[1]).max(0.0) as usize;
    let x1 = (index(centre[0] + r, g.origin[0]) + 1.0).max(0.0).min(g.w as f32) as usize;
    let y1 = (index(centre[1] + r, g.origin[1]) + 1.0).max(0.0).min(g.h as f32) as usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = g.centre_of((x, y));
            let (dx, dy) = (p[0] - centre[0], p[1] - centre[1]);
            if (c * dx + s * dy).abs() <= hx && (-s * dx + c * dy).abs() <= hy {
                g.set((x, y), true);
            }
        }
    }
}

/// Mark a thick segment (a wall piece) the way `fill_box` marks a box.
fn fill_segment(g: &mut Grid, a: [f32; 2], b: [f32; 2], thickness: f32) {
    let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    fill_box(g, mid, [len, thickness], (b[1] - a[1]).atan2(b[0] - a[0]));
}

/// The walls' extent: the lowest and highest wall end points, or None for a
/// plan without walls or with a non-finite point.
pub fn wall_extent(layout: &Layout) -> Option<([f32; 2], [f32; 2])> {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for w in &layout.walls {
        for p in [w.a, w.b] {
            if !p.iter().all(|v| v.is_finite()) {
                return None;
            }
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }
    }
    (!layout.walls.is_empty()).then_some((lo, hi))
}

/// Wall `w`'s solid spans in `layout`, [start, end] in metres from `w.a`
/// along its `len` (the caller's own measure of its length): the stretches
/// between the door openings people pass (vigil-contract `door::passable`:
/// every door but a latched one), taken in order of their offset. A span ends
/// where an opening starts, and the next starts where the furthest-reaching
/// opening so far ends. The one rule for a wall's pieces between its doors
/// (this rasteriser's, and vigil-world footprint.rs's shapes); each caller
/// turns the spans into points with its own arithmetic.
pub fn wall_solid_spans(layout: &Layout, w: &Wall, len: f32) -> Vec<(f32, f32)> {
    let mut cuts: Vec<(f32, f32)> =
        layout.openings.iter().filter(|o| o.wall_id == w.id && passable(o)).map(|o| (o.offset_m, o.offset_m + o.width_m)).collect();
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut spans = Vec::new();
    let mut s = 0.0f32;
    for (c0, c1) in cuts.into_iter().chain([(len, len)]) {
        if c0 > s {
            spans.push((s, c0));
        }
        s = s.max(c1);
    }
    spans
}

/// Wall `w`'s length and its unit direction from `a` to `b`; None for a wall
/// of no length (`len <= 0`), which marks nothing.
fn length_and_direction(w: &Wall) -> Option<(f32, [f32; 2])> {
    let len = ((w.b[0] - w.a[0]).powi(2) + (w.b[1] - w.a[1]).powi(2)).sqrt();
    if len <= 0.0 {
        None
    } else {
        Some((len, [(w.b[0] - w.a[0]) / len, (w.b[1] - w.a[1]) / len]))
    }
}

/// The plan's walls (the doorways people pass cut out, `wall_solid_spans`)
/// and fixed furniture on a grid over [min, max] at `res`.
/// - A cell is marked when its centre lies in a wall piece or a piece of
///   furniture, ties included (TIE_M).
/// - A latched door's doorway stays wall: nobody passes it (vigil-contract
///   `door::passable`; its release on the fire alarm is not modelled).
/// - The walking aid moves (it is tracked per frame), and the dock is a low
///   plate the robot drives onto: neither is an obstacle.
/// - A parked wheelchair is one.
/// - A wall of no length marks nothing.
pub fn rasterise_in(layout: &Layout, min: [f32; 2], max: [f32; 2], res: f32) -> Grid {
    let mut g = Grid::new(min, max, res);
    for w in &layout.walls {
        let Some((len, dir)) = length_and_direction(w) else { continue };
        for (s0, s1) in wall_solid_spans(layout, w, len) {
            let a = [w.a[0] + dir[0] * s0, w.a[1] + dir[1] * s0];
            let b = [w.a[0] + dir[0] * s1, w.a[1] + dir[1] * s1];
            fill_segment(&mut g, a, b, w.thickness_m);
        }
    }
    for f in &layout.furniture {
        if matches!(f.kind, FurnitureKind::Walker | FurnitureKind::RobotDock) {
            continue;
        }
        fill_box(&mut g, f.position, [f.size_m[0], f.size_m[1]], f.yaw_rad);
    }
    g
}

/// A floor plan's grid for the robot (at FLOOR_PLAN_RES_M):
/// - it covers the walls' extent plus FLOOR_PLAN_PAD_M on every side;
/// - it is a whole number of cells, centred on that extent.
///
/// Centred and whole, a plan turned by a half turn gives the same grid with
/// its cell indices flipped (design r4, 8.4 R3). So a keep-out drawn in the
/// site frame lands on the same cells however the apartment is placed.
/// Grid::new rounds its extent up, which would shift the lattice instead.
pub fn grid(layout: &Layout) -> Result<Grid, String> {
    let (lo, hi) = wall_extent(layout).ok_or_else(|| "a floor plan needs walls with finite end points".to_string())?;
    let res = FLOOR_PLAN_RES_M;
    let cells = |a: f32, b: f32| ((b - a + 2.0 * FLOOR_PLAN_PAD_M) / res).ceil();
    let (w, h) = (cells(lo[0], hi[0]), cells(lo[1], hi[1]));
    let centre = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let min = [centre[0] - w * res / 2.0, centre[1] - h * res / 2.0];
    // Half a cell inside the last cell's far edge: exactly w x h cells.
    let max = [min[0] + (w - 0.5) * res, min[1] + (h - 0.5) * res];
    let g = rasterise_in(layout, min, max, res);
    if (g.w, g.h) != (w as usize, h as usize) {
        return Err(format!("a floor plan's grid came out {}x{} cells, {w}x{h} asked", g.w, g.h));
    }
    Ok(g)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::{DoorCloser, DoorLeaf, Furniture, HingeEnd, Opening, OpeningKind};

    fn wall(id: &str, a: [f32; 2], b: [f32; 2]) -> Wall {
        Wall { id: id.into(), a, b, thickness_m: 0.12, height_m: 2.4, construction: None }
    }

    /// A 4 x 3 m room, a 0.9 m door in its south wall, a 0.9 m latched door
    /// in its north wall (from x 3.0 to 2.1), a table and a dock.
    fn plan() -> Layout {
        let door = |id: &str, wall_id: &str| Opening {
            id: id.into(),
            wall_id: wall_id.into(),
            kind: OpeningKind::Door,
            offset_m: 1.0,
            width_m: 0.9,
            sill_m: 0.0,
            height_m: 2.0,
            leaf: None,
        };
        let latched = DoorLeaf { hinge: HingeEnd::Start, swings_into: vigil_contract::door::OUTSIDE.into(), thickness_m: 0.04, closer: DoorCloser::Latched };
        Layout {
            name: "room".into(),
            ceiling_height_m: 2.4,
            rooms: vec![],
            walls: vec![
                wall("s", [0.0, 0.0], [4.0, 0.0]),
                wall("e", [4.0, 0.0], [4.0, 3.0]),
                wall("n", [4.0, 3.0], [0.0, 3.0]),
                wall("w", [0.0, 3.0], [0.0, 0.0]),
            ],
            openings: vec![door("door", "s"), Opening { leaf: Some(latched), ..door("latched", "n") }],
            furniture: vec![
                Furniture { id: "t".into(), kind: FurnitureKind::Table, position: [3.0, 2.0], yaw_rad: 0.0, size_m: [0.8, 0.6, 0.75], movable: false },
                Furniture { id: "d".into(), kind: FurnitureKind::RobotDock, position: [0.5, 1.5], yaw_rad: 0.0, size_m: [0.5, 0.5, 0.02], movable: false },
            ],
            zones: vec![],
        }
    }

    #[test]
    fn a_floor_plan_s_grid_has_its_walls_door_and_furniture_and_whole_centred_cells() {
        let g = grid(&plan()).unwrap();
        // It covers the walls' 4 x 3 m and 0.3 m around them (4.6 x 3.6 m), in
        // whole cells, centred on the walls (2.0, 1.5).
        for (n, min, cover, centre) in [(g.w, g.origin[0], 4.6f32, 2.0f32), (g.h, g.origin[1], 3.6, 1.5)] {
            let span = n as f32 * g.res;
            assert!(span >= cover - 1e-4 && span < cover + g.res, "{n} cells for {cover} m");
            assert!((min + span / 2.0 - centre).abs() < 1e-5, "centred: origin {min}, span {span}");
        }
        assert!(!g.free_at([2.5, 0.0]), "the south wall");
        assert!(g.free_at([1.45, 0.0]), "its door");
        // The door's west end (x = 1.0) is a cell centre: the tie counts as wall.
        let jamb = g.cell_of([1.0, 0.0]).unwrap();
        assert!((g.centre_of(jamb)[0] - 1.0).abs() < 1e-5, "{:?}", g.centre_of(jamb));
        assert!(g.occupied(jamb), "the jamb cell");
        assert!(g.free_at([1.04, 0.0]), "the next cell is the doorway");
        // The latched door's doorway is wall: nobody passes it (`door::passable`).
        assert!(!g.free_at([2.55, 3.0]), "the latched door");
        let mut released = plan();
        released.openings[1].leaf.as_mut().unwrap().closer = DoorCloser::None;
        assert!(grid(&released).unwrap().free_at([2.55, 3.0]), "released, it is a doorway");
        assert!(!g.free_at([3.0, 2.0]), "the table");
        assert!(g.free_at([0.5, 1.5]), "the dock is driven onto");
        assert!(grid(&Layout { walls: vec![], ..plan() }).is_err());
    }

    /// The same plan turned by a half turn (as the wing places its east row)
    /// gives the same cells with their indices flipped.
    #[test]
    fn a_plan_turned_by_a_half_turn_rasterises_to_the_flipped_grid() {
        let p = plan();
        let o = [21.3, 17.7];
        let turn = |q: [f32; 2]| [o[0] - q[0], o[1] - q[1]];
        let turned = Layout {
            walls: p.walls.iter().map(|w| Wall { a: turn(w.a), b: turn(w.b), ..w.clone() }).collect(),
            furniture: p.furniture.iter().map(|f| Furniture { position: turn(f.position), yaw_rad: f.yaw_rad + std::f32::consts::PI, ..f.clone() }).collect(),
            ..p.clone()
        };
        let (a, b) = (grid(&p).unwrap(), grid(&turned).unwrap());
        assert_eq!((a.w, a.h), (b.w, b.h));
        let differ: Vec<(usize, usize)> = (0..a.h)
            .flat_map(|y| (0..a.w).map(move |x| (x, y)))
            .filter(|&(x, y)| a.occupied((x, y)) != b.occupied((a.w - 1 - x, a.h - 1 - y)))
            .collect();
        assert!(differ.is_empty(), "{} cells differ, first {:?}", differ.len(), differ.first());
    }
}
