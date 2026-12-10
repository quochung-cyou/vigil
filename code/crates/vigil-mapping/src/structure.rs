//! Walls, doors, rooms and furniture from the robot's map.
//!
//! 1. Plan frame: the map turned to its dominant wall direction (raster.rs).
//! 2. Rooms: morphological segmentation (R. Bormann et al., "Room
//!    segmentation: survey, implementation, and analysis", ICRA 2016, §III-A):
//!    free floor farther than `door_radius_m` from any non-free cell splits
//!    into one core per room, because doorways are narrower than 2 × that
//!    radius; cores grow back over the free floor by a breadth-first
//!    wavefront. Two neighbouring cores stay two rooms only if the passage
//!    between them is a doorway: an axis-aligned opening of door width
//!    whose jambs on both sides are wall, solid and 4–40 cm thin with floor
//!    on both sides (`find_doorway`); a squeeze beside furniture is merged.
//! 3. Faces: each room is taken as a rectangle in the plan frame; each side
//!    is placed from the LiDAR points just beyond the room's free-floor edge
//!    (sub-centimetre, where the 4 cm map alone would be ±2 cm), over the
//!    lines where that floor ends at a wall: a doorway's floor runs on into
//!    the next room and would carry the face through the wall.
//! 4. Walls: facing sides of two rooms 4–40 cm apart are one wall, its
//!    thickness measured; unpaired sides are outer walls, given the median
//!    measured thickness.
//! 5. Doors: along a shared wall, where the floor is free through the wall
//!    for at least `min_door_m`; jambs from the wall-face points beside the
//!    gap. Along outer walls, a door leaf recessed 2–7 cm behind the face
//!    over 0.6–1.25 m is a closed door.
//! 6. Furniture: inside each room, what is not free floor (seen surfaces
//!    and the unknown space behind them) splits into connected blobs, each
//!    cut into axis-aligned rectangles (largest first); a rectangle needs
//!    LiDAR returns on it to count.

use crate::occupancy::{Cell, Occupancy};
use crate::raster::{dominant_direction, edt_squared, PlanFrame, Raster};
use crate::geom::Se2;
use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub struct StructureConfig {
    /// Erosion radius that closes every doorway up to twice its size [D:
    /// 0.55 m closes doors up to 1.10 m clear, above the widest single
    /// leaf in care homes (ADA §404.2.3 asks ≥ 0.815 m)].
    pub door_radius_m: f64,
    /// Smallest room core kept, m² [D].
    pub min_core_m2: f64,
    /// Rooms sharing a boundary longer than this are one room [D: wider than any door].
    pub max_door_m: f64,
    pub min_door_m: f64,
    pub max_wall_m: f64,
    pub min_wall_m: f64,
    /// Smallest furniture rectangle: side and area [D].
    pub min_item_side_m: f64,
    pub min_item_m2: f64,
    /// LiDAR-occupied cells a rectangle needs to be furniture, not shadow.
    pub min_item_hits: usize,
    /// The plan frame's rotation, radians, when it is known (a rebuild of a
    /// run's replay takes the run's): otherwise estimated from the scan
    /// (`dominant_direction`). The estimate needs full-precision points:
    /// millimetre points 4 cm apart snap segment angles to 0° or ±1.4°.
    pub plan_rotation_rad: Option<f64>,
}

impl Default for StructureConfig {
    fn default() -> Self {
        StructureConfig {
            door_radius_m: 0.55,
            min_core_m2: 0.10,
            max_door_m: 1.30,
            min_door_m: 0.55,
            max_wall_m: 0.40,
            min_wall_m: 0.04,
            min_item_side_m: 0.14,
            min_item_m2: 0.03,
            min_item_hits: 3,
            plan_rotation_rad: None,
        }
    }
}

/// An axis-aligned rectangle in the plan frame: [x0, y0, x1, y1].
pub type Rect = [f64; 4];

#[derive(Clone, Debug)]
pub struct RoomShape {
    pub index: usize,
    /// Wall faces in the plan frame (left, bottom, right, top).
    pub rect: Rect,
    /// Free-floor cells of the room in the plan raster.
    pub cells: usize,
    pub free_m2: f64,
    /// How many LiDAR points fixed each side (0: from the map edge).
    pub side_points: [usize; 4],
}

/// One wall face: a room side.
#[derive(Clone, Copy, Debug)]
struct Face {
    room: usize,
    /// true: the face is perpendicular to plan x (a "vertical" side at x = c).
    vertical: bool,
    c: f64,
    lo: f64,
    hi: f64,
    /// +1: the room lies on the + side of the face.
    inward: f64,
}

#[derive(Clone, Debug)]
pub struct WallLine {
    /// Plan frame: centre line from a to b.
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub thickness_m: f64,
    /// Thickness measured (both faces seen) or the median of the measured walls.
    pub measured: bool,
    pub rooms: Vec<usize>,
}

#[derive(Clone, Debug)]
pub struct DoorShape {
    pub wall: usize,
    /// Plan frame centre on the wall's centre line.
    pub centre: [f64; 2],
    pub width_m: f64,
    pub closed: bool,
    pub rooms: Vec<usize>,
    /// Distance from the wall's `a` end to the door's near jamb, metres.
    pub offset_m: f64,
}

#[derive(Clone, Debug)]
pub struct ItemShape {
    pub room: usize,
    /// Plan frame rectangle.
    pub rect: Rect,
    /// LiDAR-occupied cells inside it.
    pub hits: usize,
}

#[derive(Clone, Debug)]
pub struct Structure {
    pub frame: PlanFrame,
    pub raster: Raster,
    pub labels: Vec<Option<usize>>,
    pub rooms: Vec<RoomShape>,
    pub walls: Vec<WallLine>,
    pub doors: Vec<DoorShape>,
    pub items: Vec<ItemShape>,
    /// How the rooms were decided (cores, each boundary and its verdict).
    pub notes: Vec<String>,
}

/// The connected components of the `mask` cells of a `w` × `h` grid (row-major),
/// 8-connected when `eight`, else 4-connected; each a list of (x, y) cells,
/// breadth-first, the components in the raster order of their first cell.
pub fn components(mask: &[bool], w: usize, h: usize, eight: bool) -> Vec<Vec<(usize, usize)>> {
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if !mask[y * w + x] || seen[y * w + x] {
                continue;
            }
            let mut comp = Vec::new();
            let mut q = VecDeque::from([(x, y)]);
            seen[y * w + x] = true;
            while let Some((cx, cy)) = q.pop_front() {
                comp.push((cx, cy));
                for dy in -1i64..=1 {
                    for dx in -1i64..=1 {
                        if (dx == 0 && dy == 0) || (!eight && dx != 0 && dy != 0) {
                            continue;
                        }
                        let (nx, ny) = (cx as i64 + dx, cy as i64 + dy);
                        if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                            continue;
                        }
                        let i = ny as usize * w + nx as usize;
                        if mask[i] && !seen[i] {
                            seen[i] = true;
                            q.push_back((nx as usize, ny as usize));
                        }
                    }
                }
            }
            out.push(comp);
        }
    }
    out
}

fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some(v[v.len() / 2])
}

/// Multi-source breadth-first growth: every `open` cell takes the label of
/// the nearest seed (4-connected path length), never crossing `cut` cells.
fn grow(seeds: &[(Vec<(usize, usize)>, usize)], open: &[bool], cut: &[bool], w: usize, h: usize) -> Vec<Option<usize>> {
    let mut label: Vec<Option<usize>> = vec![None; w * h];
    let mut q = VecDeque::new();
    for (cells, l) in seeds {
        for &(x, y) in cells {
            label[y * w + x] = Some(*l);
            q.push_back((x, y));
        }
    }
    while let Some((cx, cy)) = q.pop_front() {
        let l = label[cy * w + cx];
        for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (cx as i64 + dx, cy as i64 + dy);
            if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                continue;
            }
            let i = ny as usize * w + nx as usize;
            if open[i] && !cut[i] && label[i].is_none() {
                label[i] = l;
                q.push_back((nx as usize, ny as usize));
            }
        }
    }
    label
}

/// The passage between cores `a` and `b`: the bottleneck of the widest free
/// path between them (cells switched on from the most to the least
/// clearance, union-find; the cell that first joins the two is the
/// bottleneck). Returns (cell, crossing direction, half the passage width
/// in m). The crossing direction is perpendicular to the way to the
/// cell's nearest obstacle (a jamb, for a doorway).
fn passage(
    a: &[(usize, usize)],
    b: &[(usize, usize)],
    order: &[usize],
    open: &[bool],
    d2: &[f64],
    w: usize,
    h: usize,
    res: f64,
) -> Option<((usize, usize), [f64; 2], f64)> {
    fn find(p: &mut [usize], i: usize) -> usize {
        let mut r = i;
        while p[r] != r {
            p[r] = p[p[r]];
            r = p[r];
        }
        r
    }
    let mut tag = vec![0u8; w * h];
    for &(x, y) in a {
        tag[y * w + x] |= 1;
    }
    for &(x, y) in b {
        tag[y * w + x] |= 2;
    }
    let mut parent: Vec<usize> = (0..w * h).collect();
    let mut on = vec![false; w * h];
    let mut found = None;
    'outer: for &i in order {
        on[i] = true;
        let (x, y) = (i % w, i / w);
        for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (x as i64 + dx, y as i64 + dy);
            if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                continue;
            }
            let j = ny as usize * w + nx as usize;
            if !on[j] {
                continue;
            }
            let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
            if ri != rj {
                parent[ri] = rj;
                tag[rj] |= tag[ri];
            }
        }
        let r = find(&mut parent, i);
        if tag[r] == 3 {
            found = Some(i);
            break 'outer;
        }
    }
    let c = found?;
    let (cx, cy) = ((c % w) as i64, (c / w) as i64);
    let reach = (d2[c].sqrt().ceil() as i64) + 2;
    let mut best = (f64::INFINITY, [0.0, 0.0]);
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let (x, y) = (cx + dx, cy + dy);
            if x < 0 || y < 0 || x as usize >= w || y as usize >= h || open[y as usize * w + x as usize] {
                continue;
            }
            let dd = (dx * dx + dy * dy) as f64;
            if dd < best.0 {
                best = (dd, [dx as f64, dy as f64]);
            }
        }
    }
    let n = best.0.sqrt().max(1e-9);
    let to_jamb = [best.1[0] / n, best.1[1] / n];
    Some(((c % w, c / w), [-to_jamb[1], to_jamb[0]], d2[c].sqrt() * res))
}

/// A doorway: the passage at `p` (crossing direction `t`, half width `hw`)
/// sits in a wall. From both jambs the line across the passage runs on
/// solid for 0.3 m (the wall), and on at least one side that wall is thin:
/// free floor 0.22 m either side of it at two or more places (furniture
/// against a wall next to a door can hide one side; a bed, wardrobe or
/// walker beside a squeeze is thicker than 0.44 m on both).
/// How far beyond each side of an opening its jambs are measured [D: 0.30
/// m; a door's maneuvering clearance keeps furniture away from beside it,
/// ADA 2010 §404.2.4.1 asks 455 mm beyond the latch side].
const JAMB_REACH_M: f64 = 0.30;
/// How far along the passage direction the doorway test looks for the wall
/// line [D: the bottleneck of the widest path can sit in front of the door
/// when furniture there is as narrow as the door, measured up to 0.24 m].
const DOOR_SLIDE_M: f64 = 0.30;

/// A doorway found near a passage: its centre on the wall line, half-width
/// and the direction through it (a plan axis).
#[derive(Clone, Copy, Debug)]
struct Doorway {
    centre: [f64; 2],
    hw: f64,
    t: [f64; 2],
}

/// A jamb is wall: solid beyond the opening (≥ 80% of samples) and thin as a
/// wall on at least half of them, with floor on both sides. A squeeze beside
/// furniture fails this on the furniture side (deep, or not bounded by floor).
fn is_wall_jamb(j: &JambProfile, cfg: &StructureConfig) -> bool {
    j.solid_share() >= 0.8 && 2 * j.thin(cfg.min_wall_m, cfg.max_wall_m) >= j.samples
}

/// Look for a doorway at a passage between two room cores. Walls run along
/// the plan axes, so the passage direction is snapped to the nearest axis;
/// the test line slides along it up to `DOOR_SLIDE_M` either way (nearest
/// first), the opening is re-measured on each line, and the first line whose
/// opening is door-sized with wall on both jambs is the doorway. Returns the
/// doorway (if any) and what was measured on the passage's own line.
fn find_doorway(r: &Raster, p: [f64; 2], t: [f64; 2], cfg: &StructureConfig) -> (Option<Doorway>, String) {
    let t = if t[0].abs() >= t[1].abs() { [t[0].signum(), 0.0] } else { [0.0, t[1].signum()] };
    let d = [-t[1], t[0]];
    let step = r.res * 0.5;
    // Free floor from `c` along ±d before the first non-free cell.
    let free_run = |c: [f64; 2], sign: f64| -> f64 {
        let mut s = step;
        while s <= cfg.max_door_m + step {
            if r.state_at([c[0] + d[0] * sign * s, c[1] + d[1] * sign * s]) != Cell::Free {
                return s - step * 0.5;
            }
            s += step;
        }
        f64::INFINITY
    };
    let n = (DOOR_SLIDE_M / step).round() as i64;
    let mut note = String::from("no door-sized opening on the passage line");
    for k in (0..=n).flat_map(|k| if k == 0 { vec![0] } else { vec![k, -k] }) {
        let u = k as f64 * step;
        let c = [p[0] + t[0] * u, p[1] + t[1] * u];
        if r.state_at(c) != Cell::Free {
            continue;
        }
        let (a, b) = (free_run(c, 1.0), free_run(c, -1.0));
        let w = a + b;
        if !(w >= cfg.min_door_m && w <= cfg.max_door_m) {
            continue;
        }
        let centre = [c[0] + d[0] * (a - b) / 2.0, c[1] + d[1] * (a - b) / 2.0];
        let hw = w / 2.0;
        let ja = jamb_profile(r, centre, t, hw, 1.0, JAMB_REACH_M);
        let jb = jamb_profile(r, centre, t, hw, -1.0, JAMB_REACH_M);
        let described = format!(
            "{:.2} m opening {:+.2} m along ({:.0}, {:.0}), jambs [{}] [{}]",
            w,
            u,
            t[0],
            t[1],
            ja.describe(cfg.min_wall_m, cfg.max_wall_m),
            jb.describe(cfg.min_wall_m, cfg.max_wall_m)
        );
        if is_wall_jamb(&ja, cfg) && is_wall_jamb(&jb, cfg) {
            return (Some(Doorway { centre, hw, t }), described);
        }
        if k == 0 || note.starts_with("no door-sized") {
            note = described;
        }
    }
    (None, note)
}

/// One side of an opening, measured across the wall line: at each sample
/// along the line beyond the opening, the solid run through the line (the
/// non-free cells along the passage direction, found within ±10 cm of the
/// line so it does not matter where in the wall's thickness the passage
/// point fell) and the floor on either end of it.
#[derive(Clone, Debug, Default)]
struct JambProfile {
    samples: usize,
    /// Samples with a solid run on the line.
    solid: usize,
    /// Solid runs bounded by free floor on both ends, `(near, far)` along
    /// the passage direction, metres from the passage point.
    bounded: Vec<(f64, f64)>,
}

impl JambProfile {
    fn solid_share(&self) -> f64 {
        self.solid as f64 / self.samples.max(1) as f64
    }

    /// Bounded runs as thin as a wall (`min..=max` metres).
    fn thin(&self, min: f64, max: f64) -> usize {
        self.bounded.iter().filter(|(a, b)| (b - a) >= min && (b - a) <= max).count()
    }

    fn describe(&self, min: f64, max: f64) -> String {
        let runs: Vec<String> = self.bounded.iter().map(|(a, b)| format!("{:.0}", (b - a) * 100.0)).collect();
        format!("solid {:.2}, thin {}/{} (runs cm: {})", self.solid_share(), self.thin(min, max), self.samples, runs.join(" "))
    }
}

fn jamb_profile(r: &Raster, p: [f64; 2], t: [f64; 2], hw: f64, sign: f64, reach_m: f64) -> JambProfile {
    let d = [-t[1], t[0]];
    let step = r.res * 0.5;
    let kmax = (0.6 / step).round() as i64;
    let near = (0.10 / step).round() as i64;
    let mut out = JambProfile::default();
    let mut s = hw + 0.06;
    while s <= hw + reach_m + 1e-9 {
        out.samples += 1;
        let q = [p[0] + d[0] * sign * s, p[1] + d[1] * sign * s];
        let free = |k: i64| r.state_at([q[0] + t[0] * k as f64 * step, q[1] + t[1] * k as f64 * step]) == Cell::Free;
        // The solid cell nearest the line, within ±10 cm.
        if let Some(k0) = (0..=near).flat_map(|k| [k, -k]).find(|&k| !free(k)) {
            out.solid += 1;
            let hi = (k0..=kmax).find(|&k| free(k));
            let lo = (-kmax..=k0).rev().find(|&k| free(k));
            if let (Some(lo), Some(hi)) = (lo, hi) {
                out.bounded.push(((lo as f64 + 0.5) * step, (hi as f64 - 0.5) * step));
            }
        }
        s += 0.04;
    }
    out
}

/// Segment free floor into rooms; returns per-cell labels and the room count
/// (and its reasoning in `notes`).
fn segment_rooms(r: &Raster, cfg: &StructureConfig, start: [f64; 2], notes: &mut Vec<String>) -> (Vec<Option<usize>>, usize) {
    let (w, h) = (r.w, r.h);
    // Free floor reachable from where mapping started (drops free cells seen
    // through gaps into spaces the robot never entered).
    let free: Vec<bool> = r.cells.iter().map(|c| *c == Cell::Free).collect();
    let mut reach = vec![false; w * h];
    if let Some((sx, sy)) = r.cell_of(start) {
        let s = (0..=3)
            .flat_map(|d: i64| (-d..=d).flat_map(move |dx| (-d..=d).map(move |dy| (dx, dy))))
            .map(|(dx, dy)| (sx as i64 + dx, sy as i64 + dy))
            .find(|&(x, y)| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && free[y as usize * w + x as usize]);
        if let Some((x, y)) = s {
            let mut q = VecDeque::from([(x as usize, y as usize)]);
            reach[y as usize * w + x as usize] = true;
            while let Some((cx, cy)) = q.pop_front() {
                for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, ny) = (cx as i64 + dx, cy as i64 + dy);
                    if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                        continue;
                    }
                    let i = ny as usize * w + nx as usize;
                    if free[i] && !reach[i] {
                        reach[i] = true;
                        q.push_back((nx as usize, ny as usize));
                    }
                }
            }
        }
    }
    let blocked: Vec<bool> = reach.iter().map(|f| !f).collect();
    let d2 = edt_squared(&blocked, w, h);
    let rr = (cfg.door_radius_m / r.res).powi(2);
    let core: Vec<bool> = (0..w * h).map(|i| reach[i] && d2[i] > rr).collect();
    let cell_m2 = r.res * r.res;
    let cores: Vec<Vec<(usize, usize)>> = components(&core, w, h, true)
        .into_iter()
        .filter(|c| c.len() as f64 * cell_m2 >= cfg.min_core_m2)
        .collect();
    let no_cut = vec![false; w * h];
    let seeds: Vec<(Vec<(usize, usize)>, usize)> = cores.iter().cloned().enumerate().map(|(k, c)| (c, k)).collect();
    let label = grow(&seeds, &reach, &no_cut, w, h);
    // Cores whose growth touches are neighbours. Between two neighbours the
    // narrowest point of the shortest path is the passage that closed under
    // erosion; they stay two rooms only if that passage is a doorway in a
    // thin wall (is_doorway). A squeeze between furniture is not, and the
    // room is merged back together. Doorway lines are then cut, and the
    // rooms regrown so each stops at its doors.
    let n = cores.len();
    let mut boundary: Vec<Vec<Vec<[f64; 2]>>> = vec![vec![Vec::new(); n]; n];
    for y in 0..h {
        for x in 0..w {
            let Some(a) = label[y * w + x] else { continue };
            let mut touched = [false; 64];
            for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                    continue;
                }
                if let Some(b) = label[ny as usize * w + nx as usize] {
                    if b > a && !(b < 64 && touched[b]) {
                        if b < 64 {
                            touched[b] = true;
                        }
                        boundary[a][b].push(r.centre(x, y));
                    }
                }
            }
        }
    }
    let mut parent: Vec<usize> = (0..n).collect();
    let mut cut = vec![false; w * h];
    // Free cells from the most to the least clearance (for the bottlenecks).
    let mut order: Vec<usize> = (0..w * h).filter(|&i| reach[i]).collect();
    order.sort_by(|&i, &j| d2[j].total_cmp(&d2[i]));
    fn root(p: &mut [usize], i: usize) -> usize {
        let mut r = i;
        while p[r] != r {
            r = p[r];
        }
        p[i] = r;
        r
    }
    for (k, c) in cores.iter().enumerate() {
        let p = r.centre(c[0].0, c[0].1);
        notes.push(format!("core {k}: {:.2} m² of core, first cell ({:.2}, {:.2}) plan", c.len() as f64 * cell_m2, p[0], p[1]));
    }
    for a in 0..n {
        for b in a + 1..n {
            if boundary[a][b].is_empty() {
                continue;
            }
            let Some(((px, py), t, hw)) = passage(&cores[a], &cores[b], &order, &reach, &d2, w, h, r.res) else {
                continue;
            };
            let p = r.centre(px, py);
            let (door, measured) = if 2.0 * hw <= cfg.max_door_m { find_doorway(r, p, t, cfg) } else { (None, "wider than a door".into()) };
            notes.push(format!(
                "between cores {a} and {b}: narrowest {:.2} m wide at ({:.2}, {:.2}) plan, across ({:.2}, {:.2}): {}; {measured}",
                2.0 * hw,
                p[0],
                p[1],
                t[0],
                t[1],
                if door.is_some() { "doorway, kept apart" } else { "not a doorway, merged" },
            ));
            if let Some(dw) = door {
                // Cut the doorway line from jamb to jamb (and a cell beyond).
                let d = [-dw.t[1], dw.t[0]];
                let mut s = -(dw.hw + 0.06);
                while s <= dw.hw + 0.06 {
                    if let Some((x, y)) = r.cell_of([dw.centre[0] + d[0] * s, dw.centre[1] + d[1] * s]) {
                        cut[y * w + x] = true;
                    }
                    s += r.res * 0.5;
                }
            } else {
                let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                parent[ra.max(rb)] = ra.min(rb);
            }
        }
    }
    let mut remap = vec![usize::MAX; n];
    let mut count = 0;
    for k in 0..n {
        let rk = root(&mut parent, k);
        if remap[rk] == usize::MAX {
            remap[rk] = count;
            count += 1;
        }
        remap[k] = remap[rk];
    }
    // Regrow the merged rooms with the doorways cut, then give each cut cell
    // to a room beside it.
    let seeds: Vec<(Vec<(usize, usize)>, usize)> = cores.iter().cloned().enumerate().map(|(k, c)| (c, remap[k])).collect();
    let mut label = grow(&seeds, &reach, &cut, w, h);
    for y in 0..h {
        for x in 0..w {
            if !(cut[y * w + x] && reach[y * w + x]) || label[y * w + x].is_some() {
                continue;
            }
            label[y * w + x] = [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)].iter().find_map(|(dx, dy)| {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                (nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h).then(|| label[ny as usize * w + nx as usize]).flatten()
            });
        }
    }
    (label, count)
}

/// Extract the structure from the final map and every keyframe's points.
/// Where one side of a room's free floor ends against a wall, line by line:
/// raster rows for the x sides (0, 2), columns for the y sides (1, 3).
struct WallBacking {
    /// Lines whose outermost room cell has an occupied cell beyond it (a
    /// wall, or furniture against it), not another room's floor or unseen space.
    backed: Vec<bool>,
    /// The side's free edge [plan m]: the outermost cell boundary reached by
    /// `MIN_BACKING_LINES` (or a tenth) of the backed lines, so one stray
    /// free cell in a wall cannot set it; None when fewer lines are backed.
    edge: Option<f64>,
    n_backed: usize,
    /// Lines the room reaches at all.
    n_lines: usize,
    /// (edge, lines ending there), outermost first.
    histogram: Vec<(f64, usize)>,
}

/// Fewest wall-backed lines that place a free edge [D: 3 lines, 12 cm of
/// wall on the 4 cm map].
const MIN_BACKING_LINES: usize = 3;

/// How many LiDAR returns the free edge counts as when a face is placed
/// [D: one; the edge is known to a cell, ±2 cm, a single return about as
/// well].
const EDGE_WEIGHT: f64 = 1.0;

impl WallBacking {
    /// A backed line whose neighbours are backed too: one line clear of an
    /// opening's jambs and of the room's corners.
    fn interior(&self, i: usize) -> bool {
        i >= 1 && i + 1 < self.backed.len() && self.backed[i - 1] && self.backed[i] && self.backed[i + 1]
    }
}

fn wall_backing(r: &Raster, labels: &[Option<usize>], k: usize, side: usize) -> WallBacking {
    let vertical = side % 2 == 0;
    let (lines, depth) = if vertical { (r.h, r.w) } else { (r.w, r.h) };
    let cell = |line: usize, d: usize| if vertical { (d, line) } else { (line, d) };
    let lattice_origin = if vertical { r.origin[0] } else { r.origin[1] };
    let mut backed = vec![false; lines];
    let mut edges = Vec::new();
    let mut n_lines = 0;
    for line in 0..lines {
        let mine = |d: usize| {
            let (x, y) = cell(line, d);
            labels[y * r.w + x] == Some(k)
        };
        // The room's outermost cell on this line, and the one beyond it.
        let last = if side < 2 { (0..depth).find(|&d| mine(d)) } else { (0..depth).rev().find(|&d| mine(d)) };
        let Some(d) = last else { continue };
        n_lines += 1;
        let beyond = if side < 2 { d.checked_sub(1) } else { (d + 1 < depth).then_some(d + 1) };
        let Some(e) = beyond else { continue };
        let (x, y) = cell(line, e);
        if r.at(x, y) == Cell::Occupied {
            backed[line] = true;
            edges.push(lattice_origin + (if side < 2 { d } else { d + 1 }) as f64 * r.res);
        }
    }
    let n_backed = edges.len();
    let outward = if side < 2 { -1.0 } else { 1.0 };
    edges.sort_by(|a, b| (b * outward).total_cmp(&(a * outward)));
    let need = MIN_BACKING_LINES.max(n_backed / 10);
    let edge = (n_backed >= need).then(|| edges[need - 1]);
    // How many lines end at each edge, outermost first (the side note).
    let mut histogram: Vec<(f64, usize)> = Vec::new();
    for e in &edges {
        match histogram.last_mut() {
            Some((v, n)) if (*v - e).abs() < 1e-9 => *n += 1,
            _ => histogram.push((*e, 1)),
        }
    }
    WallBacking { backed, edge, n_backed, n_lines, histogram }
}

pub fn extract(occ: &Occupancy, keyframes: &[(Se2, &[[f64; 2]])], cfg: &StructureConfig) -> Structure {
    let frame = PlanFrame {
        rot: cfg.plan_rotation_rad.unwrap_or_else(|| dominant_direction(keyframes)),
    };
    let raster = Raster::from_occupancy(occ, frame);
    let (w, h) = (raster.w, raster.h);
    let res = raster.res;
    let start = frame.to_plan([0.0, 0.0]);
    let mut notes = Vec::new();
    let (labels, n_rooms) = segment_rooms(&raster, cfg, start, &mut notes);
    // LiDAR points in the plan frame, each with where the robot stood when
    // it saw the point (the base centre; the C1 sits a few cm from it, and
    // the base is never that close to a face it is looking along).
    let (pts, seen_from): (Vec<[f64; 2]>, Vec<[f64; 2]>) = keyframes
        .iter()
        .flat_map(|(pose, p)| {
            let o = frame.to_plan([pose.x, pose.y]);
            p.iter().map(move |q| (frame.to_plan(pose.apply(*q)), o))
        })
        .unzip();
    // Room rectangles.
    let mut rooms = Vec::new();
    for k in 0..n_rooms {
        let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        let mut cells = 0;
        for y in 0..h {
            for x in 0..w {
                if labels[y * w + x] == Some(k) {
                    let c = raster.centre(x, y);
                    b = [b[0].min(c[0] - res / 2.0), b[1].min(c[1] - res / 2.0), b[2].max(c[0] + res / 2.0), b[3].max(c[1] + res / 2.0)];
                    cells += 1;
                }
            }
        }
        // Refine each side from the points just beyond its free edge, over
        // the lattice lines where the room's floor ends at a wall. A doorway
        // line runs on into the next room's floor: it would carry the edge
        // through the wall to the far face, and its jambs would pull the face.
        let mut rect = b;
        let mut side_points = [0usize; 4];
        let band = 0.10;
        for side in 0..4 {
            let vertical = side % 2 == 0;
            let (lo, hi) = if vertical { (b[1], b[3]) } else { (b[0], b[2]) };
            let outward = if side < 2 { -1.0 } else { 1.0 };
            let backing = wall_backing(&raster, &labels, k, side);
            let edge = backing.edge.unwrap_or(b[side]);
            let line_origin = if vertical { raster.origin[1] } else { raster.origin[0] };
            let on_wall = |along: f64| match backing.edge {
                Some(_) => {
                    let i = ((along - line_origin) / res).floor();
                    i >= 0.0 && backing.interior(i as usize)
                }
                // No line ends at a wall: the whole side, as seen.
                None => along > lo + 0.05 && along < hi - 0.05,
            };
            // Offsets outward from the free edge, of the points the LiDAR
            // reached travelling outward (from the room's side: the far
            // face of a 12 cm wall lies inside the band, seen from the next
            // room). The wall face is the 30th percentile towards the room,
            // so points behind it (a door leaf set back in its frame, a jamb
            // seen at an angle) cannot pull it.
            let mut v: Vec<f64> = pts
                .iter()
                .zip(&seen_from)
                .filter_map(|(p, o)| {
                    let (c, along, oc) = if vertical { (p[0], p[1], o[0]) } else { (p[1], p[0], o[1]) };
                    let off = (c - edge) * outward;
                    let outward_ray = (c - oc) * outward > 0.0;
                    (outward_ray && off > -0.03 && off < band && on_wall(along)).then_some(off)
                })
                .collect();
            side_points[side] = v.len();
            // The points' face, with the free edge counted as one more
            // return (`EDGE_WEIGHT`): continuous in how many points there
            // are, so one point more or less (a 0.01° turn of the frame)
            // moves the face by a fraction of a millimetre, not to the edge.
            rect[side] = edge;
            if !v.is_empty() {
                v.sort_by(|a, b| a.total_cmp(b));
                let n = v.len() as f64;
                let from_points = v[v.len() * 3 / 10];
                rect[side] = edge + outward * (n * from_points) / (n + EDGE_WEIGHT);
            }
            let hist: Vec<String> = backing.histogram.iter().take(4).map(|(e, n)| format!("{e:.3}×{n}")).collect();
            notes.push(format!(
                "room {k} side {side}: free edge {edge:.3} ({} of {} lines end at a wall: {}; free extent {:.3}), {} points in the band, face {:.3} plan",
                backing.n_backed,
                backing.n_lines,
                hist.join(" "),
                b[side],
                v.len(),
                rect[side]
            ));
        }
        rooms.push(RoomShape {
            index: k,
            rect,
            cells,
            free_m2: cells as f64 * res * res,
            side_points,
        });
    }
    // Faces.
    let mut faces = Vec::new();
    for r in &rooms {
        let [x0, y0, x1, y1] = r.rect;
        faces.push(Face { room: r.index, vertical: true, c: x0, lo: y0, hi: y1, inward: 1.0 });
        faces.push(Face { room: r.index, vertical: false, c: y0, lo: x0, hi: x1, inward: 1.0 });
        faces.push(Face { room: r.index, vertical: true, c: x1, lo: y0, hi: y1, inward: -1.0 });
        faces.push(Face { room: r.index, vertical: false, c: y1, lo: x0, hi: x1, inward: -1.0 });
    }
    // Pair facing sides of different rooms.
    let mut pairs: Vec<(usize, usize, f64, f64, f64)> = Vec::new(); // (face a, face b, centre, lo, hi)
    for (i, a) in faces.iter().enumerate() {
        for (j, b) in faces.iter().enumerate().skip(i + 1) {
            if a.room == b.room || a.vertical != b.vertical || a.inward == b.inward {
                continue;
            }
            // The room on the − side of its face (inward −1) must lie below the other.
            let (minus, plus) = if a.inward < 0.0 { (a, b) } else { (b, a) };
            let t = plus.c - minus.c;
            let lo = a.lo.max(b.lo);
            let hi = a.hi.min(b.hi);
            if t >= cfg.min_wall_m && t <= cfg.max_wall_m && hi - lo > 0.2 {
                pairs.push((i, j, 0.5 * (plus.c + minus.c), lo, hi));
            }
        }
    }
    let mut thick: Vec<f64> = pairs
        .iter()
        .map(|&(i, j, _, _, _)| (faces[i].c - faces[j].c).abs())
        .collect();
    let t_med = median(&mut thick).unwrap_or(f64::NAN);
    // Wall lines: group by orientation and centre-line coordinate (3 cm).
    struct Line {
        vertical: bool,
        c_sum: f64,
        n: f64,
        spans: Vec<(f64, f64)>,
        rooms: Vec<usize>,
        measured: bool,
        t: f64,
    }
    let mut lines: Vec<Line> = Vec::new();
    let mut paired = vec![false; faces.len()];
    let add = |lines: &mut Vec<Line>, vertical: bool, c: f64, lo: f64, hi: f64, rooms: &[usize], measured: bool, t: f64| {
        if let Some(l) = lines.iter_mut().find(|l| l.vertical == vertical && (l.c_sum / l.n - c).abs() < 0.03) {
            l.c_sum += c;
            l.n += 1.0;
            l.spans.push((lo, hi));
            for r in rooms {
                if !l.rooms.contains(r) {
                    l.rooms.push(*r);
                }
            }
            l.measured |= measured;
            if measured {
                l.t = t;
            }
        } else {
            lines.push(Line {
                vertical,
                c_sum: c,
                n: 1.0,
                spans: vec![(lo, hi)],
                rooms: rooms.to_vec(),
                measured,
                t,
            });
        }
    };
    for &(i, j, c, _, _) in &pairs {
        let (a, b) = (faces[i], faces[j]);
        paired[i] = true;
        paired[j] = true;
        let t = (a.c - b.c).abs();
        add(&mut lines, a.vertical, c, a.lo.min(b.lo), a.hi.max(b.hi), &[a.room, b.room], true, t);
    }
    let t_out = if t_med.is_finite() { t_med } else { 0.12 };
    for (k, f) in faces.iter().enumerate() {
        if paired[k] {
            continue;
        }
        let c = f.c - f.inward * t_out / 2.0;
        add(&mut lines, f.vertical, c, f.lo, f.hi, &[f.room], false, t_out);
    }
    let mut walls = Vec::new();
    for l in &lines {
        let c = l.c_sum / l.n;
        let lo = l.spans.iter().map(|s| s.0).fold(f64::INFINITY, f64::min) - l.t / 2.0;
        let hi = l.spans.iter().map(|s| s.1).fold(f64::NEG_INFINITY, f64::max) + l.t / 2.0;
        let (a, b) = if l.vertical { ([c, lo], [c, hi]) } else { ([lo, c], [hi, c]) };
        walls.push(WallLine {
            a,
            b,
            thickness_m: l.t,
            measured: l.measured,
            rooms: l.rooms.clone(),
        });
    }
    // Doors through shared walls.
    let mut doors = Vec::new();
    for (wi, wl) in walls.iter().enumerate() {
        let vertical = (wl.a[0] - wl.b[0]).abs() < 1e-9;
        let len = ((wl.b[0] - wl.a[0]).powi(2) + (wl.b[1] - wl.a[1]).powi(2)).sqrt();
        let dir = [(wl.b[0] - wl.a[0]) / len, (wl.b[1] - wl.a[1]) / len];
        let nrm = [-dir[1], dir[0]];
        let step = 0.01;
        let n = (len / step) as usize;
        let side = wl.thickness_m / 2.0 + 0.10;
        let passable = |s: f64| -> bool {
            let p = [wl.a[0] + dir[0] * s, wl.a[1] + dir[1] * s];
            let at = |o: f64| raster.state_at([p[0] + nrm[0] * o, p[1] + nrm[1] * o]);
            at(0.0) == Cell::Free && at(side) == Cell::Free && at(-side) == Cell::Free
        };
        let mut k = 0;
        while k < n {
            if !passable(k as f64 * step) {
                k += 1;
                continue;
            }
            let s0 = k as f64 * step;
            while k < n && passable(k as f64 * step) {
                k += 1;
            }
            let s1 = k as f64 * step;
            if s1 - s0 < cfg.min_door_m || s1 - s0 > cfg.max_door_m {
                continue;
            }
            // Jambs from the wall-face points beside the gap.
            let along = |p: &[f64; 2]| (p[0] - wl.a[0]) * dir[0] + (p[1] - wl.a[1]) * dir[1];
            let across = |p: &[f64; 2]| (p[0] - wl.a[0]) * nrm[0] + (p[1] - wl.a[1]) * nrm[1];
            let near: Vec<&[f64; 2]> = pts.iter().filter(|p| across(p).abs() <= wl.thickness_m / 2.0 + 0.03).collect();
            let j0 = near.iter().map(|p| along(p)).filter(|&a| a > s0 - 0.15 && a < s0 + 0.03).fold(f64::NEG_INFINITY, f64::max);
            let j1 = near.iter().map(|p| along(p)).filter(|&a| a < s1 + 0.15 && a > s1 - 0.03).fold(f64::INFINITY, f64::min);
            let (a0, a1) = (if j0.is_finite() { j0 } else { s0 }, if j1.is_finite() { j1 } else { s1 });
            let mid = 0.5 * (a0 + a1);
            let centre = [wl.a[0] + dir[0] * mid, wl.a[1] + dir[1] * mid];
            let probe = |o: f64| raster.cell_of([centre[0] + nrm[0] * o, centre[1] + nrm[1] * o]).and_then(|(x, y)| labels[y * w + x]);
            let mut rooms_d: Vec<usize> = [probe(side + 0.05), probe(-side - 0.05)].into_iter().flatten().collect();
            rooms_d.dedup();
            let _ = vertical;
            doors.push(DoorShape {
                wall: wi,
                centre,
                width_m: a1 - a0,
                closed: false,
                rooms: rooms_d,
                offset_m: a0,
            });
        }
    }
    // One doorway seen on two parallel wall lines is one door.
    let mut kept: Vec<DoorShape> = Vec::new();
    for d in doors.drain(..) {
        if !kept.iter().any(|k| (k.centre[0] - d.centre[0]).hypot(k.centre[1] - d.centre[1]) < 0.45) {
            kept.push(d);
        }
    }
    doors = kept;
    let open: Vec<[f64; 2]> = doors.iter().map(|d| d.centre).collect();
    // Closed doors: a leaf recessed behind an outer wall's face (not where
    // an open doorway's jambs are seen at an angle).
    for (wi, wl) in walls.iter().enumerate() {
        if wl.measured || wl.rooms.len() != 1 {
            continue;
        }
        let room = &rooms[wl.rooms[0]];
        let len = ((wl.b[0] - wl.a[0]).powi(2) + (wl.b[1] - wl.a[1]).powi(2)).sqrt();
        let dir = [(wl.b[0] - wl.a[0]) / len, (wl.b[1] - wl.a[1]) / len];
        let mut nrm = [-dir[1], dir[0]];
        // Make the normal point into the room.
        let rc = [(room.rect[0] + room.rect[2]) / 2.0, (room.rect[1] + room.rect[3]) / 2.0];
        if (rc[0] - wl.a[0]) * nrm[0] + (rc[1] - wl.a[1]) * nrm[1] < 0.0 {
            nrm = [-nrm[0], -nrm[1]];
        }
        let face = wl.thickness_m / 2.0; // the face lies this far towards the room
        let bin = 0.05;
        let nb = (len / bin).ceil() as usize;
        let mut offs: Vec<Vec<f64>> = vec![Vec::new(); nb];
        for p in &pts {
            let along = (p[0] - wl.a[0]) * dir[0] + (p[1] - wl.a[1]) * dir[1];
            let into = (p[0] - wl.a[0]) * nrm[0] + (p[1] - wl.a[1]) * nrm[1];
            if along < 0.0 || along >= len {
                continue;
            }
            let behind = face - into; // > 0: behind the face
            if (-0.03..0.10).contains(&behind) {
                offs[(along / bin) as usize].push(behind);
            }
        }
        let recessed: Vec<bool> = offs
            .iter_mut()
            .map(|v| v.len() >= 2 && median(v).is_some_and(|m| (0.02..0.07).contains(&m)))
            .collect();
        let mut k = 0;
        while k < nb {
            if !recessed[k] {
                k += 1;
                continue;
            }
            let k0 = k;
            // Allow single-bin gaps (sparse points at a distance).
            while k < nb && (recessed[k] || (k + 1 < nb && recessed[k + 1])) {
                k += 1;
            }
            let (s0, s1) = (k0 as f64 * bin, k as f64 * bin);
            let mid = 0.5 * (s0 + s1);
            let centre = [wl.a[0] + dir[0] * mid, wl.a[1] + dir[1] * mid];
            let near_open = open.iter().any(|o| (o[0] - centre[0]).hypot(o[1] - centre[1]) < 0.5 + (s1 - s0) / 2.0);
            if (0.6..=1.25).contains(&(s1 - s0)) && !near_open {
                doors.push(DoorShape {
                    wall: wi,
                    centre: [wl.a[0] + dir[0] * mid, wl.a[1] + dir[1] * mid],
                    width_m: s1 - s0,
                    closed: true,
                    rooms: vec![room.index],
                    offset_m: s0,
                });
            }
        }
    }
    // Furniture: non-free blobs inside each room that border the room's own
    // free floor (space the robot never saw from inside the room is not
    // furniture of it), each cell given to one item only.
    let mut items = Vec::new();
    let mut claimed = vec![false; w * h];
    for room in &rooms {
        let [x0, y0, x1, y1] = room.rect;
        let inside = |c: [f64; 2]| c[0] > x0 + 0.01 && c[0] < x1 - 0.01 && c[1] > y0 + 0.01 && c[1] < y1 - 0.01;
        let mut mask = vec![false; w * h];
        for y in 0..h {
            for x in 0..w {
                let c = raster.centre(x, y);
                // Not this room's free floor, not another room's either.
                mask[y * w + x] = inside(c) && raster.at(x, y) != Cell::Free && labels[y * w + x].is_none() && !claimed[y * w + x];
            }
        }
        let borders_room = |blob: &[(usize, usize)]| -> usize {
            blob.iter()
                .filter(|&&(x, y)| {
                    [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dy)| {
                        let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                        nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h && labels[ny as usize * w + nx as usize] == Some(room.index)
                    })
                })
                .count()
        };
        for blob in components(&mask, w, h, true) {
            if (blob.len() as f64) * res * res < cfg.min_item_m2 || borders_room(&blob) < 5 {
                continue;
            }
            for &(x, y) in &blob {
                claimed[y * w + x] = true;
            }
            let mut sub = vec![false; w * h];
            for &(x, y) in &blob {
                sub[y * w + x] = true;
            }
            let min_side = (cfg.min_item_side_m / res).ceil() as usize;
            while let Some((rx0, ry0, rx1, ry1)) = largest_rect(&sub, w, h) {
                let (rw, rh) = (rx1 - rx0, ry1 - ry0);
                if rw < min_side || rh < min_side || (rw * rh) as f64 * res * res < cfg.min_item_m2 {
                    break;
                }
                let mut hits = 0;
                for y in ry0..ry1 {
                    for x in rx0..rx1 {
                        if raster.at(x, y) == Cell::Occupied {
                            hits += 1;
                        }
                        sub[y * w + x] = false;
                    }
                }
                if hits >= cfg.min_item_hits {
                    let o = raster.origin;
                    items.push(ItemShape {
                        room: room.index,
                        rect: [o[0] + rx0 as f64 * res, o[1] + ry0 as f64 * res, o[0] + rx1 as f64 * res, o[1] + ry1 as f64 * res],
                        hits,
                    });
                }
            }
        }
    }
    Structure {
        frame,
        raster,
        labels,
        rooms,
        walls,
        doors,
        items,
        notes,
    }
}

/// Largest axis-aligned rectangle of true cells (maximal rectangle by the
/// row-histogram stack method), as cell ranges [x0, y0, x1, y1).
pub fn largest_rect(mask: &[bool], w: usize, h: usize) -> Option<(usize, usize, usize, usize)> {
    let mut heights = vec![0usize; w];
    let mut best: Option<(usize, (usize, usize, usize, usize))> = None;
    for y in 0..h {
        for x in 0..w {
            heights[x] = if mask[y * w + x] { heights[x] + 1 } else { 0 };
        }
        let mut stack: Vec<usize> = Vec::new();
        for x in 0..=w {
            let hx = if x < w { heights[x] } else { 0 };
            while let Some(&top) = stack.last() {
                if heights[top] <= hx {
                    break;
                }
                stack.pop();
                let height = heights[top];
                let left = stack.last().map_or(0, |&s| s + 1);
                let area = height * (x - left);
                if best.is_none_or(|(a, _)| area > a) {
                    best = Some((area, (left, y + 1 - height, x, y + 1)));
                }
            }
            stack.push(x);
        }
    }
    best.filter(|(a, _)| *a > 0).map(|(_, r)| r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn largest_rect_finds_the_block() {
        let (w, h) = (10, 8);
        let mut m = vec![false; w * h];
        for y in 2..6 {
            for x in 1..8 {
                m[y * w + x] = true;
            }
        }
        m[7 * w + 9] = true;
        assert_eq!(largest_rect(&m, w, h), Some((1, 2, 8, 6)));
    }

    /// A 3 m × 3 m plan raster at 4 cm: free floor, with `solid` cells occupied.
    fn plan(solid: impl Fn([f64; 2]) -> bool) -> Raster {
        let (res, n) = (0.04, 75);
        let mut r = Raster { frame: PlanFrame { rot: 0.0 }, origin: [0.0, 0.0], res, w: n, h: n, cells: vec![Cell::Free; n * n] };
        for y in 0..n {
            for x in 0..n {
                if solid(r.centre(x, y)) {
                    r.cells[y * n + x] = Cell::Occupied;
                }
            }
        }
        r
    }

    #[test]
    fn a_door_in_a_thin_wall_is_a_doorway_and_a_squeeze_beside_a_sofa_is_not() {
        let cfg = StructureConfig::default();
        // A 12 cm wall across y = 1.5 with a 0.88 m opening centred on x = 1.5.
        let wall = |p: [f64; 2]| (p[1] - 1.5).abs() < 0.06 && (p[0] - 1.5).abs() > 0.44;
        let r = plan(wall);
        let (door, note) = find_doorway(&r, [1.5, 1.5], [0.0, 1.0], &cfg);
        let door = door.unwrap_or_else(|| panic!("door not found: {note}"));
        assert!((2.0 * door.hw - 0.88).abs() <= 0.04 && (door.centre[0] - 1.5).abs() <= 0.04, "{door:?}");
        // The passage point in front of the door (the bottleneck can sit
        // there): the line slides onto the wall and still finds it.
        assert!(find_doorway(&r, [1.5, 1.72], [0.1, 0.99], &cfg).0.is_some());
        // The same gap between a 0.9 m deep sofa and a wall's end: the sofa
        // side is not wall, so the rooms are one.
        let squeeze = |p: [f64; 2]| ((1.0..1.9).contains(&p[1]) && p[0] < 1.06) || ((p[1] - 1.5).abs() < 0.06 && p[0] > 1.94);
        let (door, note) = find_doorway(&plan(squeeze), [1.5, 1.5], [0.0, 1.0], &cfg);
        assert!(door.is_none(), "squeeze taken for a door: {note}");
    }
}
