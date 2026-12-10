//! The layout's footprints as exact shapes (#79): the walking aid's
//! rectangle, the furniture's, and the walls (thick segments, their door
//! openings cut out), as vigil-nav `shape`s, the one geometry the residents'
//! giving way, the night check and the layout tests use. This module turns
//! layout and walker types into shapes, and checks a layout with them (#139):
//! nothing overlaps (`overlapping`), and the floor in front of every item
//! with a front is free (`blocked_fronts`).

use crate::world::AID_SIZE;
use vigil_contract::door::{leaf_frame, passable, LeafBox, DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
use vigil_contract::{Furniture, FurnitureKind, Layout, OpeningKind, Wall};
use vigil_nav::shape::Rect;
use vigil_nav::Pose2;

/// How far an item or the walker may sit into a wall and still count as
/// against it, flush, m [D: 1 mm, f32 rounding of positions a few metres out].
pub const WALL_TOL_M: f32 = 0.001;

/// The walking aid's footprint at pose `w`: `AID_SIZE`, its length along its heading.
pub fn aid_rect(w: Pose2) -> Rect {
    Rect { c: [w.x, w.y], yaw: w.yaw, half: [AID_SIZE[0] / 2.0, AID_SIZE[1] / 2.0] }
}

/// The gap between the walking aid's footprint at pose `w` and a disc at
/// `centre` of `radius`, m: negative when they overlap.
pub fn aid_disc_gap(w: Pose2, centre: [f32; 2], radius: f32) -> f32 {
    aid_rect(w).disc_gap(centre, radius)
}

/// A piece of furniture's footprint (`size_m` [along its local x, along its local y]).
pub fn furniture_rect(f: &Furniture) -> Rect {
    Rect { c: f.position, yaw: f.yaw_rad, half: [f.size_m[0] / 2.0, f.size_m[1] / 2.0] }
}

/// The walls of `layout`: each wall's pieces between its door openings, as
/// thick segments. A latched door's opening is not cut: nobody passes it
/// (vigil-contract `door::passable`), as in the occupancy grids.
pub fn wall_pieces(layout: &Layout) -> Vec<Rect> {
    layout.walls.iter().flat_map(|w| pieces_of(layout, w)).collect()
}

/// Wall `w`'s pieces between its door openings in `layout`, as thick segments.
fn pieces_of(layout: &Layout, w: &Wall) -> Vec<Rect> {
    let len = (w.b[0] - w.a[0]).hypot(w.b[1] - w.a[1]);
    if len <= 0.0 {
        return Vec::new();
    }
    let at = |s: f32| [w.a[0] + (w.b[0] - w.a[0]) * s / len, w.a[1] + (w.b[1] - w.a[1]) * s / len];
    wall_solid_spans(layout, w, len).into_iter().map(|(s0, s1)| Rect::segment(at(s0), at(s1), w.thickness_m)).collect()
}

/// Wall `w`'s solid spans in `layout` between the doorways people pass: the
/// one rule for a wall's pieces between its doors, which the product's
/// floor-plan rasteriser (vigil-mapping floor_plan.rs) owns and the occupancy
/// grids use too.
pub use vigil_mapping::floor_plan::wall_solid_spans;

/// The door openings of `layout` out of place on their wall, in offset
/// order: as (id, id), one without a positive width or starting before its
/// wall does; as (earlier, later) ids, one starting before the one before it
/// ends (they overlap). A NaN is out of place. Empty for every layout the
/// code builds (the tests here and in vigil-wing's layout): then each
/// opening ends at or past the wall's start and every earlier opening's end,
/// so advancing to each opening's own end, as vigil-wing's occupancy grid
/// did, gives the same spans as `wall_solid_spans`' advance to the
/// furthest end.
pub fn misplaced_doors(layout: &Layout) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for w in &layout.walls {
        let mut doors: Vec<_> = layout.openings.iter().filter(|o| o.wall_id == w.id && o.kind == OpeningKind::Door).collect();
        doors.sort_by(|a, b| a.offset_m.total_cmp(&b.offset_m));
        out.extend(doors.iter().filter(|o| !(o.width_m > 0.0 && o.offset_m >= 0.0)).map(|o| (o.id.clone(), o.id.clone())));
        out.extend(doors.windows(2).filter(|p| !(p[1].offset_m >= p[0].offset_m + p[0].width_m)).map(|p| (p[0].id.clone(), p[1].id.clone())));
    }
    out
}

/// What the walking aid keeps out of in `layout`: its walls between their
/// doors, and its furniture but the walkers and the robot's dock, a low
/// plate the robot drives onto (as the occupancy grids have them).
pub fn obstacles(layout: &Layout) -> Vec<Rect> {
    let mut out = wall_pieces(layout);
    out.extend(layout.furniture.iter().filter(|f| !matches!(f.kind, FurnitureKind::Walker | FurnitureKind::RobotDock)).map(furniture_rect));
    out
}

/// `obstacles(layout)` for the people's lattice planner (vigil-nav
/// `obstacles`, gait.rs) over `grid`: in 0.5 m buckets, the clearance field
/// capped at 1.5 m, beyond the walker user's reach (0.75 m) [D].
pub fn lattice_obstacles(layout: &Layout, grid: vigil_nav::obstacles::LatticeGrid) -> vigil_nav::obstacles::Obstacles {
    let shapes = obstacles(layout).into_iter().map(vigil_nav::shape::Shape::Rect).collect();
    vigil_nav::obstacles::Obstacles::new(grid, shapes, 0.5, 1.5)
}

/// How deep the floor in front of an item must be free, m [D], by kind. The
/// front is at local -y (`Furniture::seat_facing_rad`); a bed's is its
/// sitting side, its local -y long side, and its foot end (+x) is checked
/// too. None: the kind has no front.
/// - armchair, sofa: 0.6 (the feet, and standing up and turning to sit);
/// - dining chair: 0.45, its table not counted (it stands at the table,
///   pulled out to sit);
/// - toilet: 0.6 (standing up and turning; a wheelchair transfer, which
///   needs more, is not modelled);
/// - sink: 0.5 (standing at it);
/// - wardrobe: 0.5 (a door's swing: the apartment's 1.0 m wardrobe has two);
/// - robot dock: 0.6 (the robot's 0.46 m base and room to line up on it);
/// - nightstand: 0.4 (a drawer pulled out, and a hand);
/// - bed: 0.6 at the sitting side and the foot end (sitting on the edge,
///   standing up, a carer at the foot).
pub fn front_depth_m(kind: FurnitureKind) -> Option<f32> {
    use FurnitureKind::*;
    match kind {
        Armchair | Sofa | Toilet | RobotDock | Bed => Some(0.6),
        DiningChair => Some(0.45),
        Sink | Wardrobe => Some(0.5),
        Nightstand => Some(0.4),
        Wheelchair | Walker | Table | Plant | FloorLamp => None,
    }
}

/// The strips of floor in front of `f` that must be free (`front_depth_m`):
/// (which, strip). Each is as wide as the item's side it lies along.
pub fn fronts(f: &Furniture) -> Vec<(&'static str, Rect)> {
    let Some(depth) = front_depth_m(f.kind) else { return Vec::new() };
    let r = furniture_rect(f);
    let [u, v] = r.axes();
    let at = |dir: [f32; 2], out: f32| [r.c[0] + dir[0] * out, r.c[1] + dir[1] * out];
    let mut strips = vec![("front", Rect { c: at([-v[0], -v[1]], r.half[1] + depth / 2.0), yaw: r.yaw, half: [r.half[0], depth / 2.0] })];
    if f.kind == FurnitureKind::Bed {
        strips.push(("foot end", Rect { c: at(u, r.half[0] + depth / 2.0), yaw: r.yaw, half: [depth / 2.0, r.half[1]] }));
    }
    strips
}

/// Every front in `layout` that a wall or another item's footprint comes
/// into, by how much: walls, and items but walkers (they move) and the
/// robot's dock (a low plate, as in `obstacles`), and for a dining chair its
/// table. Empty when every front is free.
pub fn blocked_fronts(layout: &Layout) -> Vec<String> {
    let walls = wall_pieces(layout);
    let mut out = Vec::new();
    for f in &layout.furniture {
        for (which, strip) in fronts(f) {
            let items = layout.furniture.iter().filter(|o| {
                o.id != f.id && !matches!(o.kind, FurnitureKind::Walker | FurnitureKind::RobotDock) && !(f.kind == FurnitureKind::DiningChair && o.kind == FurnitureKind::Table)
            });
            let hits = walls.iter().map(|w| ("a wall".to_string(), strip.gap(w) + WALL_TOL_M)).chain(items.map(|o| (o.id.clone(), strip.gap(&furniture_rect(o)))));
            for (what, gap) in hits.filter(|h| h.1 < 0.0) {
                out.push(format!("{} {which} ({:.2} m): {what} {:.3} m into it", f.id, front_depth_m(f.kind).unwrap_or(0.0), -gap));
            }
        }
    }
    out
}

/// Every pair of items in `layout` whose footprints overlap; every item set
/// into a wall (more than `WALL_TOL_M`: flush is allowed); and every aid
/// pose in `aids` (which, the walker's pose) whose footprint overlaps an
/// item's other than a walker's, or a wall. By how much (separating axes,
/// exact; touching is no overlap). Empty when nothing overlaps.
pub fn overlapping(layout: &Layout, aids: &[(String, Pose2)]) -> Vec<String> {
    let mut out = Vec::new();
    let walls = wall_pieces(layout);
    let into_wall = |r: &Rect| walls.iter().map(|w| -r.gap(w) - WALL_TOL_M).fold(0.0f32, f32::max);
    let items: Vec<(&Furniture, Rect)> = layout.furniture.iter().map(|f| (f, furniture_rect(f))).collect();
    for (k, (a, ra)) in items.iter().enumerate() {
        for (b, rb) in &items[k + 1..] {
            let gap = ra.gap(rb);
            if gap < 0.0 {
                out.push(format!("{} and {}: {:.3} m", a.id, b.id, -gap));
            }
        }
        let wall = into_wall(ra);
        if wall > 0.0 {
            out.push(format!("{} into a wall: {:.3} m", a.id, wall + WALL_TOL_M));
        }
    }
    for (which, w) in aids {
        let r = aid_rect(*w);
        let at = format!("the walker {which} ({:.2}, {:.2}, {:.3} rad)", w.x, w.y, w.yaw);
        for (f, rf) in items.iter().filter(|(f, _)| f.kind != FurnitureKind::Walker) {
            let gap = r.gap(rf);
            if gap < 0.0 {
                out.push(format!("{at} and {}: {:.3} m", f.id, -gap));
            }
        }
        let wall = into_wall(&r);
        if wall > 0.0 {
            out.push(format!("{at} into a wall: {:.3} m", wall + WALL_TOL_M));
        }
    }
    out
}

/// How close a door leaf may come to anything at any sampled angle of its
/// swing and still count as clear, m [D: 1 mm, as `WALL_TOL_M`]. It is
/// also the most any angle between two samples can differ from the nearer
/// one (`swing_steps`), so a leaf clear by this at every sample touches
/// nothing at any angle of its swing.
pub const LEAF_SWEEP_TOL_M: f32 = 0.001;

/// A door leaf at one angle as a floor-plan shape (`LeafBox::size_m`
/// [length, thickness] along its local x and y).
pub fn leaf_rect(b: &LeafBox) -> Rect {
    Rect { c: b.centre, yaw: b.yaw_rad, half: [b.size_m[0] / 2.0, b.size_m[1] / 2.0] }
}

/// How many equal steps a leaf of `radius_m` (`LeafFrame::sweep_radius_m`)
/// is sampled in over `span_rad`: the fewest that keep every angle between
/// two samples within `LEAF_SWEEP_TOL_M` of the nearer one.
///
/// Why that bound holds: an angle θ between neighbouring samples θk and
/// θk + Δθ is within Δθ/2 of one of them. The leaf at θ is the leaf at that
/// sample turned by at most Δθ/2 about its hinge axis, which moves a point
/// at radius r ≤ R along a chord of 2r·sin(Δθ/4) ≤ 2R·sin(Δθ/4) = δ. So its
/// gap to anything fixed is at least the sample's gap less δ. With δ ≤
/// `LEAF_SWEEP_TOL_M` and every sample's gap at least `LEAF_SWEEP_TOL_M`,
/// the gap is at least 0 at every angle: no contact. The cost: a gap under
/// 1 mm at a sample is refused.
pub fn swing_steps(radius_m: f32, span_rad: f32) -> usize {
    let max_step = 4.0 * (LEAF_SWEEP_TOL_M / (2.0 * radius_m)).min(1.0).asin();
    (span_rad / max_step).ceil().max(1.0) as usize
}

/// One door leaf's least gap to one thing over its sampled swing.
#[derive(Clone, Debug, PartialEq)]
pub struct LeafClearance {
    /// The opening's id.
    pub door: String,
    /// The item's id, the walker at an aid pose, or the wall's id.
    pub what: String,
    /// The least gap over the samples, m (negative: into it).
    pub gap_m: f32,
    /// The angle it is least at, rad from closed.
    pub at_rad: f32,
}

/// Every door leaf in `layout`, swung from closed (`DOOR_CLOSED_RAD`) to
/// its maximum opening (`DOOR_OPEN_RAD`; `DoorLeaf` has no other stop) in
/// `swing_steps` equal steps, against everything within its reach: every
/// item but walkers (they move; their places come in `aids`, as in
/// `overlapping`), every aid pose in `aids`, and every wall's pieces but
/// those of the door's own wall (the leaf meets its own jambs and wall
/// face at the hinge by design). Each with its least gap over the swing.
/// Things beyond the leaf's reach (`sweep_radius_m` and the tolerance from
/// the hinge) are left out: no angle can bring the leaf to them.
pub fn leaf_clearances(layout: &Layout, aids: &[(String, Pose2)]) -> Vec<LeafClearance> {
    let mut obstacles: Vec<(String, Option<&str>, Rect)> = layout
        .furniture
        .iter()
        .filter(|f| f.kind != FurnitureKind::Walker)
        .map(|f| (f.id.clone(), None, furniture_rect(f)))
        .chain(aids.iter().map(|(which, w)| (format!("the walker {which}"), None, aid_rect(*w))))
        .collect();
    for w in &layout.walls {
        obstacles.extend(pieces_of(layout, w).into_iter().map(|r| (format!("wall {}", w.id), Some(w.id.as_str()), r)));
    }
    let mut out = Vec::new();
    for o in layout.openings.iter().filter(|o| o.leaf.is_some()) {
        let Some(frame) = leaf_frame(layout, &o.id) else { continue };
        let reach = frame.sweep_radius_m() + LEAF_SWEEP_TOL_M;
        let span = DOOR_OPEN_RAD - DOOR_CLOSED_RAD;
        let n = swing_steps(frame.sweep_radius_m(), span);
        let leaves: Vec<(f32, Rect)> = (0..=n)
            .map(|k| DOOR_CLOSED_RAD + span * k as f32 / n as f32)
            .map(|a| (a, leaf_rect(&frame.at(a))))
            .collect();
        let near = obstacles.iter().filter(|(_, wall, r)| *wall != Some(o.wall_id.as_str()) && r.distance_to(frame.hinge) <= reach);
        for (what, _, r) in near {
            let (gap_m, at_rad) = leaves.iter().map(|(a, l)| (l.gap(r), *a)).fold((f32::INFINITY, 0.0), |m, g| if g.0 < m.0 { g } else { m });
            out.push(LeafClearance { door: o.id.clone(), what: what.clone(), gap_m, at_rad });
        }
    }
    out
}

/// Every door leaf in `layout` whose swing comes within `LEAF_SWEEP_TOL_M`
/// of something (`leaf_clearances`), by how much and at what angle. Empty
/// when every leaf swings clear: by `swing_steps`' bound, it then touches
/// nothing at any angle from closed to its maximum opening.
pub fn swept_leaves(layout: &Layout, aids: &[(String, Pose2)]) -> Vec<String> {
    leaf_clearances(layout, aids)
        .into_iter()
        .filter(|c| c.gap_m < LEAF_SWEEP_TOL_M)
        .map(|c| {
            let by = if c.gap_m < 0.0 { format!("{:.3} m into it", -c.gap_m) } else { format!("{:.4} m apart, under {LEAF_SWEEP_TOL_M} m", c.gap_m) };
            format!("{} leaf and {}: {by} at {:.1}°", c.door, c.what, c.at_rad.to_degrees())
        })
        .collect()
}

/// A route's clear width, m, and where its narrowest point is: the widest
/// disc that can travel from `from` to `to` without touching `obstacles`,
/// and its centre at the route's bottleneck. Each 2 cm cell's clearance is
/// its centre's exact distance to the nearest obstacle (`Rect::distance_to`);
/// the route maximises the least clearance along it (a maximin search over
/// the cells, 8 neighbours). The bottleneck leaves out the cells within
/// `ends_m` of either end (where a walk ends beside a seat, a fixture or a
/// door) and within `door_m` of a door opening's line (`doors`: its jambs on
/// its wall's centre line), whose width is the door's own measure; the route
/// must still pass there. None when no free route joins the two, or the
/// bottleneck has nothing left to measure.
pub fn clear_width(obstacles: &[Rect], doors: &[([f32; 2], [f32; 2])], from: [f32; 2], to: [f32; 2], ends_m: f32, door_m: f32) -> Option<(f32, [f32; 2])> {
    use std::cmp::Ordering;
    use std::collections::BinaryHeap;
    const CELL_M: f32 = 0.02;
    const MARGIN_M: f32 = 0.5;
    let (mut lo, mut hi) = ([from[0].min(to[0]), from[1].min(to[1])], [from[0].max(to[0]), from[1].max(to[1])]);
    for o in obstacles {
        let r = o.reach();
        lo = [lo[0].min(o.c[0] - r), lo[1].min(o.c[1] - r)];
        hi = [hi[0].max(o.c[0] + r), hi[1].max(o.c[1] + r)];
    }
    let (x0, y0) = (lo[0] - MARGIN_M, lo[1] - MARGIN_M);
    let (nx, ny) = (((hi[0] - x0 + MARGIN_M) / CELL_M) as usize + 1, ((hi[1] - y0 + MARGIN_M) / CELL_M) as usize + 1);
    let centre = |i: usize, j: usize| [x0 + (i as f32 + 0.5) * CELL_M, y0 + (j as f32 + 0.5) * CELL_M];
    let cell = |p: [f32; 2]| (((p[0] - x0) / CELL_M) as usize, ((p[1] - y0) / CELL_M) as usize);
    let clearance: Vec<f32> = (0..nx * ny).map(|k| obstacles.iter().map(|o| o.distance_to(centre(k % nx, k / nx))).fold(f32::INFINITY, f32::min)).collect();
    let near_door = |p: [f32; 2]| doors.iter().any(|&(a, b)| Rect::segment(a, b, 0.0).distance_to(p) <= door_m);
    // What a cell counts toward the bottleneck: its clearance, or infinity where it is left out.
    let counted: Vec<f32> = (0..nx * ny)
        .map(|k| {
            let p = centre(k % nx, k / nx);
            let left_out = vigil_nav::geom::dist(p, from) <= ends_m || vigil_nav::geom::dist(p, to) <= ends_m || near_door(p);
            if clearance[k] <= 0.0 {
                f32::NEG_INFINITY
            } else if left_out {
                f32::INFINITY
            } else {
                clearance[k]
            }
        })
        .collect();
    #[derive(PartialEq)]
    struct Open(f32, usize, usize);
    impl Eq for Open {}
    impl PartialOrd for Open {
        fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
            Some(self.cmp(o))
        }
    }
    impl Ord for Open {
        fn cmp(&self, o: &Self) -> Ordering {
            self.0.total_cmp(&o.0)
        }
    }
    let (s, g) = (cell(from), cell(to));
    let k = |c: (usize, usize)| c.1 * nx + c.0;
    // best[k]: the widest bottleneck to cell k, and where it is.
    let mut best: Vec<(f32, usize)> = vec![(f32::NEG_INFINITY, usize::MAX); nx * ny];
    let mut heap = BinaryHeap::new();
    let start = counted[k(s)];
    if start == f32::NEG_INFINITY {
        return None;
    }
    best[k(s)] = (start, k(s));
    heap.push(Open(start, k(s), k(s)));
    while let Some(Open(w, at, narrowest)) = heap.pop() {
        if w < best[at].0 {
            continue;
        }
        if at == k(g) {
            break;
        }
        let (i, j) = ((at % nx) as isize, (at / nx) as isize);
        for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let (ni, nj) = (i + di, j + dj);
            if ni < 0 || nj < 0 || ni as usize >= nx || nj as usize >= ny {
                continue;
            }
            let n = nj as usize * nx + ni as usize;
            if counted[n] == f32::NEG_INFINITY {
                continue;
            }
            let (nw, nn) = if counted[n] < w { (counted[n], n) } else { (w, narrowest) };
            if nw > best[n].0 {
                best[n] = (nw, nn);
                heap.push(Open(nw, n, nn));
            }
        }
    }
    let (w, at) = best[k(g)];
    (w.is_finite()).then(|| (2.0 * w, centre(at % nx, at / nx)))
}

/// The obstacles of `layout` by name: each wall's pieces between its doors
/// (by the wall's id) and each fixed item (all but walkers and the dock).
pub fn named_obstacles(layout: &Layout) -> Vec<(String, Rect)> {
    let mut out = Vec::new();
    for w in &layout.walls {
        let one = Layout { walls: vec![w.clone()], ..layout.clone() };
        out.extend(wall_pieces(&one).into_iter().map(|r| (w.id.clone(), r)));
    }
    out.extend(layout.furniture.iter().filter(|f| !matches!(f.kind, FurnitureKind::Walker | FurnitureKind::RobotDock)).map(|f| (f.id.clone(), furniture_rect(f))));
    out
}

/// A body's footprint on the floor: a standing person's disc (centre,
/// radius), a box, or a set of square cells (an outline rasterised: the
/// cells' centres relative to `at`, each `half` on a side's half).
#[derive(Clone, Copy, Debug)]
pub enum BodyFootprint<'a> {
    Disc([f32; 2], f32),
    Box(Rect),
    Cells { cells: &'a [[f32; 2]], at: [f32; 2], half: f32 },
}

/// What of `layout` the body's footprint goes into (`named_obstacles`), by
/// name, exact; touching is not into. Empty for a physical pose.
pub fn body_clashes(layout: &Layout, body: BodyFootprint) -> Vec<String> {
    body_clashes_among(&named_obstacles(layout), body)
}

/// `body_clashes` among `obstacles` (`named_obstacles` once for many poses).
pub fn body_clashes_among(obstacles: &[(String, Rect)], body: BodyFootprint) -> Vec<String> {
    // The cells' bounds, to skip the obstacles nowhere near them.
    let bounds = match body {
        BodyFootprint::Cells { cells, at, half } => {
            let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
            for c in cells {
                lo = [lo[0].min(c[0]), lo[1].min(c[1])];
                hi = [hi[0].max(c[0]), hi[1].max(c[1])];
            }
            Some(Rect { c: [at[0] + (lo[0] + hi[0]) / 2.0, at[1] + (lo[1] + hi[1]) / 2.0], yaw: 0.0, half: [(hi[0] - lo[0]) / 2.0 + half, (hi[1] - lo[1]) / 2.0 + half] })
        }
        _ => None,
    };
    let mut out: Vec<String> = obstacles
        .iter()
        .filter(|(_, o)| match body {
            BodyFootprint::Disc(c, r) => o.disc_gap(c, r) < -1e-4,
            BodyFootprint::Box(b) => b.gap(o) < -1e-4,
            BodyFootprint::Cells { cells, at, half } => {
                bounds.is_some_and(|b| b.gap(o) < -1e-4)
                    && cells.iter().any(|c| Rect { c: [at[0] + c[0], at[1] + c[1]], yaw: 0.0, half: [half, half] }.gap(o) < -1e-4)
            }
        })
        .map(|(n, _)| n.clone())
        .collect();
    out.dedup();
    out
}

/// What of `layout` stands on the straight line from `from` to `to` (x, y,
/// z, m), by id, nearest first: the walls between their doors from the
/// floor to their height, each door's lintel above its head, and the fixed
/// furniture (all but walkers and the dock) as boxes from the floor to their
/// height. Exact against those boxes; the furniture's own shape inside its
/// box (a bed's legs, a chair's seat) is not.
pub fn sight_blockers(layout: &Layout, from: [f32; 3], to: [f32; 3]) -> Vec<String> {
    let mut boxes: Vec<(String, Rect, f32, f32)> = Vec::new();
    for w in &layout.walls {
        let one = Layout { walls: vec![w.clone()], ..layout.clone() };
        boxes.extend(wall_pieces(&one).into_iter().map(|r| (w.id.clone(), r, 0.0, w.height_m)));
        let len = (w.b[0] - w.a[0]).hypot(w.b[1] - w.a[1]);
        let at = |s: f32| [w.a[0] + (w.b[0] - w.a[0]) * s / len, w.a[1] + (w.b[1] - w.a[1]) * s / len];
        for o in layout.openings.iter().filter(|o| o.wall_id == w.id && passable(o)) {
            boxes.push((format!("{}'s lintel", o.id), Rect::segment(at(o.offset_m), at(o.offset_m + o.width_m), w.thickness_m), o.sill_m + o.height_m, w.height_m));
        }
    }
    for f in layout.furniture.iter().filter(|f| !matches!(f.kind, FurnitureKind::Walker | FurnitureKind::RobotDock)) {
        boxes.push((f.id.clone(), furniture_rect(f), 0.0, f.size_m[2]));
    }
    let (a, b) = (from.map(|v| v as f64), to.map(|v| v as f64));
    let mut hits: Vec<(f64, String)> = Vec::new();
    for (id, r, z0, z1) in boxes {
        let [u, v] = r.axes();
        let local = |p: [f64; 3]| {
            let d = [p[0] - r.c[0] as f64, p[1] - r.c[1] as f64];
            [d[0] * u[0] as f64 + d[1] * u[1] as f64, d[0] * v[0] as f64 + d[1] * v[1] as f64, p[2]]
        };
        let (la, lb) = (local(a), local(b));
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        for (k, lim) in [(0, r.half[0] as f64), (1, r.half[1] as f64), (2, f64::NAN)] {
            let (lo, hi) = if k == 2 { (z0 as f64, z1 as f64) } else { (-lim, lim) };
            let d = lb[k] - la[k];
            if d.abs() < 1e-12 {
                if la[k] < lo || la[k] > hi {
                    t1 = -1.0;
                }
                continue;
            }
            let (s0, s1) = ((lo - la[k]) / d, (hi - la[k]) / d);
            t0 = t0.max(s0.min(s1));
            t1 = t1.min(s0.max(s1));
        }
        if t0 < t1 {
            hits.push((t0, id));
        }
    }
    hits.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut ids: Vec<String> = hits.into_iter().map(|h| h.1).collect();
    ids.dedup();
    ids
}

/// The door openings of `layout` as their two jambs on their wall's centre line.
pub fn door_jambs(layout: &Layout) -> Vec<([f32; 2], [f32; 2])> {
    layout
        .openings
        .iter()
        .filter(|o| o.kind == OpeningKind::Door)
        .filter_map(|o| {
            let w = layout.walls.iter().find(|w| w.id == o.wall_id)?;
            let len = (w.b[0] - w.a[0]).hypot(w.b[1] - w.a[1]);
            let at = |s: f32| [w.a[0] + (w.b[0] - w.a[0]) * s / len, w.a[1] + (w.b[1] - w.a[1]) * s / len];
            Some((at(o.offset_m), at(o.offset_m + o.width_m)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A corridor 0.9 m wide between two walls, closed at its ends, and a
    /// box from one wall 0.3 m across it: the route's clear width is the
    /// 0.6 m beside the box, found there, to the 2 cm cells; with the box's
    /// stretch left out (near an end, or by a door) it is the corridor's.
    /// Across a wall there is no route.
    #[test]
    fn a_routes_clear_width_is_its_widest_discs_at_its_bottleneck() {
        let walls = vec![
            Rect::segment([0.0, -0.06], [6.0, -0.06], 0.12),
            Rect::segment([0.0, 0.96], [6.0, 0.96], 0.12),
            Rect::segment([-0.06, -0.12], [-0.06, 1.02], 0.12),
            Rect::segment([6.06, -0.12], [6.06, 1.02], 0.12),
        ];
        let (from, to) = ([0.6, 0.45], [5.4, 0.45]);
        let (w, _) = clear_width(&walls, &[], from, to, 0.0, 0.0).unwrap();
        assert!((w - 0.9).abs() <= 0.03, "{w}");
        let mut with_box = walls.clone();
        with_box.push(Rect { c: [2.0, 0.15], yaw: 0.0, half: [0.2, 0.15] });
        let (w, at) = clear_width(&with_box, &[], from, to, 0.0, 0.0).unwrap();
        assert!((w - 0.6).abs() <= 0.03 && (at[0] - 2.0).abs() <= 0.25 && (at[1] - 0.6).abs() <= 0.03, "{w} at {at:?}");
        // The box narrows the corridor below 0.9 m from x 1.38 to 2.62 (its
        // corners' distance): left out within 0.8 m of a start above it, or
        // within 0.65 m of a door's line at x 2.0, the corridor's width remains.
        let (w, _) = clear_width(&with_box, &[], [1.9, 0.6], to, 0.8, 0.0).unwrap();
        assert!((w - 0.9).abs() <= 0.03, "the box's stretch near the start is left out: {w}");
        let (w, _) = clear_width(&with_box, &[([2.0, 0.0], [2.0, 0.9])], from, to, 0.0, 0.65).unwrap();
        assert!((w - 0.9).abs() <= 0.03, "the box's stretch by the door is left out: {w}");
        let mut closed = walls;
        closed.push(Rect::segment([2.0, 0.0], [2.0, 0.9], 0.12));
        assert!(clear_width(&closed, &[], from, to, 0.0, 0.0).is_none(), "a wall across it");
    }

    /// A body's footprint clashes with the wall or the item it goes into,
    /// touching is no clash, and a disc in the open clashes with nothing.
    #[test]
    fn a_body_clashes_with_what_its_footprint_goes_into() {
        let apt = crate::apartment::build();
        let bed = apt.layout.furniture.iter().find(|f| f.id == "bed").unwrap();
        assert!(body_clashes(&apt.layout, BodyFootprint::Disc([2.2, 1.6], 0.22)).is_empty());
        assert_eq!(body_clashes(&apt.layout, BodyFootprint::Disc(bed.position, 0.22)), vec!["bed".to_string()]);
        // A lying body's box across the south wall, and one touching it.
        let across = Rect { c: [2.2, 0.2], yaw: 0.0, half: [0.3, 0.8] };
        assert_eq!(body_clashes(&apt.layout, BodyFootprint::Box(across)), vec!["w-south".to_string(), "armchair".to_string()]);
        let touching = Rect { c: [3.2, 1.0], yaw: 0.0, half: [0.2, 0.94] };
        assert!(body_clashes(&apt.layout, BodyFootprint::Box(touching)).is_empty(), "{:?}", body_clashes(&apt.layout, BodyFootprint::Box(touching)));
    }

    /// A line of sight meets a table below its top, passes over it, goes
    /// through a doorway below its head and meets the lintel above it.
    #[test]
    fn a_line_of_sight_meets_what_stands_on_it() {
        use vigil_contract::{Furniture, Opening, Wall};
        let layout = Layout {
            name: "test".into(),
            ceiling_height_m: 2.4,
            rooms: vec![],
            walls: vec![Wall { id: "w".into(), a: [3.0, -1.0], b: [3.0, 1.0], thickness_m: 0.12, height_m: 2.4, construction: None }],
            openings: vec![Opening { id: "door".into(), wall_id: "w".into(), kind: OpeningKind::Door, offset_m: 0.5, width_m: 1.0, sill_m: 0.0, height_m: 2.05, leaf: None }],
            furniture: vec![Furniture { id: "table".into(), kind: FurnitureKind::Table, position: [1.5, 0.0], yaw_rad: 0.3, size_m: [1.0, 1.0, 0.75], movable: false }],
            zones: vec![],
        };
        assert_eq!(sight_blockers(&layout, [0.0, 0.0, 0.5], [4.0, 0.0, 0.5]), vec!["table".to_string()]);
        assert!(sight_blockers(&layout, [0.0, 0.0, 1.0], [4.0, 0.0, 1.0]).is_empty(), "over the table, through the doorway");
        assert_eq!(sight_blockers(&layout, [0.0, 0.0, 2.2], [4.0, 0.0, 2.2]), vec!["door's lintel".to_string()]);
        assert_eq!(sight_blockers(&layout, [0.0, 0.8, 1.0], [4.0, 0.8, 1.0]), vec!["w".to_string()], "beside the doorway");
    }

    /// The walker's footprint is `AID_SIZE` at its pose: against the robot's
    /// disc 1 m ahead of its centre, 0.7 m from its front side less the radius.
    #[test]
    fn the_walkers_footprint_is_its_size_at_its_pose() {
        let w = Pose2 { x: 1.0, y: 2.0, yaw: core::f32::consts::FRAC_PI_2 };
        assert!((aid_disc_gap(w, [1.0, 3.0], 0.23) - 0.47).abs() < 1e-5);
        assert_eq!(aid_rect(w).half, [AID_SIZE[0] / 2.0, AID_SIZE[1] / 2.0]);
    }

    /// The apartment's walls come in pieces between the door openings it
    /// cuts (all but the latched patio door's, which is solid), and the
    /// walkers and the robot's dock plate are no obstacles.
    #[test]
    fn the_obstacles_are_the_walls_between_their_doors_and_the_furniture() {
        let apt = crate::apartment::build();
        let obs = obstacles(&apt.layout);
        let patio = apt.layout.openings.iter().find(|o| o.id == crate::apartment::PATIO_DOOR_ID).expect("the patio door");
        assert!(!passable(patio));
        let mid = [0.0, (crate::apartment::PATIO_Y_M[0] + crate::apartment::PATIO_Y_M[1]) / 2.0];
        assert!(obs.iter().any(|r| r.distance_to(mid) < 0.0), "the latched doorway is open");
        let furniture = apt.layout.furniture.iter().filter(|f| !matches!(f.kind, FurnitureKind::Walker | FurnitureKind::RobotDock)).count();
        let doors = apt.layout.openings.iter().filter(|o| passable(o)).count();
        assert_eq!(obs.len(), apt.layout.walls.len() + doors + furniture);
        // Along every wall's line, every 5 cm between its ends: open in its
        // doorways, solid elsewhere (1 cm clear of a doorway's edges).
        for w in &apt.layout.walls {
            let len = (w.b[0] - w.a[0]).hypot(w.b[1] - w.a[1]);
            let doors: Vec<(f32, f32)> = apt.layout.openings.iter().filter(|o| o.wall_id == w.id && passable(o)).map(|o| (o.offset_m, o.offset_m + o.width_m)).collect();
            for k in 0..((len - 0.05) / 0.05) as usize {
                let s = 0.025 + k as f32 * 0.05;
                let p = [w.a[0] + (w.b[0] - w.a[0]) * s / len, w.a[1] + (w.b[1] - w.a[1]) * s / len];
                let solid = obs.iter().any(|r| r.distance_to(p) < 0.0);
                if doors.iter().any(|&(a, b)| s > a + 0.01 && s < b - 0.01) {
                    assert!(!solid, "{} is closed {s:.2} m along", w.id);
                } else if doors.iter().all(|&(a, b)| s < a - 0.01 || s > b + 0.01) {
                    assert!(solid, "{} is open {s:.2} m along", w.id);
                }
            }
        }
    }

    /// Two door openings on one wall, the second inside the first: one gap,
    /// from the first's start to the furthest end, and the wall solid again
    /// only after it (not from the inner opening's end). An opening starting
    /// before the wall leaves it solid from its start; that opening and one
    /// without a width are out of place.
    #[test]
    fn overlapping_door_openings_leave_one_gap_to_the_furthest_end() {
        let mut layout = crate::apartment::build().layout;
        let door = layout.openings.iter().find(|o| o.kind == OpeningKind::Door).expect("a door").clone();
        let w = Wall { id: "w".into(), a: [0.0, 0.0], b: [4.0, 0.0], thickness_m: 0.1, height_m: 2.5, construction: None };
        layout.walls.push(w.clone());
        let outer = vigil_contract::Opening { id: "outer".into(), wall_id: "w".into(), offset_m: 1.0, width_m: 1.0, ..door.clone() };
        let inner = vigil_contract::Opening { id: "inner".into(), wall_id: "w".into(), offset_m: 1.2, width_m: 0.4, ..door };
        layout.openings = vec![inner, outer.clone()];
        assert_eq!(wall_solid_spans(&layout, &w, 4.0), vec![(0.0, 1.0), (2.0, 4.0)]);
        assert_eq!(misplaced_doors(&layout), vec![("outer".to_string(), "inner".to_string())]);
        let before = vigil_contract::Opening { id: "before".into(), offset_m: -0.2, width_m: 0.1, ..outer.clone() };
        let flat = vigil_contract::Opening { id: "flat".into(), offset_m: 3.0, width_m: 0.0, ..outer };
        layout.openings = vec![flat, before];
        assert_eq!(wall_solid_spans(&layout, &w, 4.0), vec![(0.0, 3.0), (3.0, 4.0)]);
        assert_eq!(misplaced_doors(&layout), vec![("before".to_string(), "before".to_string()), ("flat".to_string(), "flat".to_string())]);
    }

    /// Every door opening of the apartment lies in order along its wall
    /// (the wing's layout is checked in vigil-wing).
    #[test]
    fn the_apartments_door_openings_lie_in_order_along_their_walls() {
        assert_eq!(misplaced_doors(&crate::apartment::build().layout), Vec::<(String, String)>::new());
    }

    /// The strips in front: a seat's along its front side, a bed's at its
    /// sitting side and foot end, none for a table.
    #[test]
    fn an_items_fronts_lie_along_its_front_side() {
        let apt = crate::apartment::build();
        let item = |id: &str| apt.layout.furniture.iter().find(|f| f.id == id).unwrap();
        // The armchair (yaw pi) faces +y: its strip from its front edge, 0.6 m deep.
        let a = item("armchair");
        let [(_, s)] = fronts(a)[..] else { panic!("one front") };
        assert!((s.c[1] - (a.position[1] + a.size_m[1] / 2.0 + 0.3)).abs() < 1e-5 && (s.half[1] - 0.3).abs() < 1e-6);
        let bed = fronts(item("bed"));
        assert_eq!(bed.iter().map(|b| b.0).collect::<Vec<_>>(), vec!["front", "foot end"]);
        assert!(fronts(item("table")).is_empty());
    }

    /// A box `size` across, centred at `c`, square to the floor plan's axes.
    fn a_box(id: &str, c: [f32; 2], size: [f32; 2]) -> Furniture {
        Furniture { id: id.into(), kind: FurnitureKind::Nightstand, position: c, yaw_rad: 0.0, size_m: [size[0], size[1], 0.5], movable: false }
    }

    /// The sampling keeps every angle between two samples within the
    /// tolerance of the nearer one: 2R·sin(Δθ/4) ≤ `LEAF_SWEEP_TOL_M`, with
    /// the fewest steps that do (the bathroom door's leaf, R 0.851 m).
    #[test]
    fn a_leafs_swing_is_sampled_finely_enough_for_its_tolerance() {
        let frame = leaf_frame(&crate::apartment::build().layout, crate::apartment::BATH_DOOR_ID).unwrap();
        let (r, span) = (frame.sweep_radius_m(), DOOR_OPEN_RAD - DOOR_CLOSED_RAD);
        let n = swing_steps(r, span);
        let between = |n: usize| 2.0 * r * (span / n as f32 / 4.0).sin();
        assert!(between(n) <= LEAF_SWEEP_TOL_M, "{n} steps: {} m", between(n));
        assert!(between(n - 1) > LEAF_SWEEP_TOL_M, "{} steps would do", n - 1);
        println!("the bathroom door's leaf (R {r:.3} m): {n} steps over its swing, {:.5} m at most between samples", between(n));
    }

    /// The apartment's door leaf swings clear of everything, and the check
    /// finds what stands in its swing: an item, and the walker at an aid
    /// pose, each named with the door and how far into it.
    #[test]
    fn a_door_leafs_swing_is_refused_where_something_stands_in_it() {
        use crate::apartment::BATH_DOOR_ID;
        let apt = crate::apartment::build();
        assert_eq!(swept_leaves(&apt.layout, &[]), Vec::<String>::new());
        let frame = leaf_frame(&apt.layout, BATH_DOOR_ID).unwrap();
        // Inside the quarter circle the leaf sweeps, off both its closed and open places.
        let inside = frame.point(0.4, 0.4);
        let mut with_box = apt.layout.clone();
        with_box.furniture.push(a_box("box in the swing", inside, [0.2, 0.2]));
        let found = swept_leaves(&with_box, &[]);
        assert!(found.len() == 1 && found[0].starts_with(&format!("{BATH_DOOR_ID} leaf and box in the swing: ")) && found[0].contains("m into it"), "{found:?}");
        let walker = Pose2 { x: inside[0], y: inside[1], yaw: 0.0 };
        let found = swept_leaves(&apt.layout, &[("at a place in the swing".into(), walker)]);
        assert!(found.iter().any(|f| f.starts_with(&format!("{BATH_DOOR_ID} leaf and the walker at a place in the swing: "))), "{found:?}");
    }

    /// The swing ends at the leaf's maximum opening: an item just past the
    /// open leaf, 2 mm beyond the hinge on the wall's side, passes, though
    /// the leaf turned 5° further would go into it.
    #[test]
    fn an_item_just_past_the_leafs_maximum_opening_passes() {
        use crate::apartment::BATH_DOOR_ID;
        let apt = crate::apartment::build();
        let frame = leaf_frame(&apt.layout, BATH_DOOR_ID).unwrap();
        // Along the wall beyond the hinge (away from the latch), 0.30-0.50 m into the room.
        let (gap, deep) = (0.002, 0.10);
        let past = a_box("box past the open leaf", frame.point(-(gap + deep / 2.0), 0.4), [0.0, 0.0]);
        // Its sides along the wall and into the room, whatever the wall's direction.
        let e = frame.to_latch;
        let past = Furniture { yaw_rad: e[1].atan2(e[0]), size_m: [deep, 0.2, 0.5], ..past };
        let mut layout = apt.layout.clone();
        layout.furniture.push(past.clone());
        assert_eq!(swept_leaves(&layout, &[]), Vec::<String>::new());
        let open = leaf_rect(&frame.at(DOOR_OPEN_RAD)).gap(&furniture_rect(&past));
        assert!((open - gap).abs() < 1e-4, "{open}");
        let further = leaf_rect(&frame.at(DOOR_OPEN_RAD + 5f32.to_radians())).gap(&furniture_rect(&past));
        assert!(further < 0.0, "5° past open: {further}");
    }
}
