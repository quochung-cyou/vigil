//! Room segmentation of a grid map: the Voronoi graph-based segmentation of
//! R. Bormann, F. Jordan, W. Li, J. Hampp and M. Hägele, "Room Segmentation:
//! Survey, Implementation, and Analysis", IEEE ICRA 2016, §III-C (after
//! S. Thrun, "Learning metric-topological maps for indoor mobile robot
//! navigation", Artificial Intelligence 99, 1998). Reimplemented from the
//! paper's text (the record morphological.rs names), not from any code.
//! EVALUATION ONLY, NOT SHIPPED: Amendment 9's candidate for the room step
//! (docs/results/recon_eval_preregistration.md, commit 5e77876), which
//! failed its correctness check against ipa's compiled Voronoi on ipa's 40
//! maps (runs 0 and 1 under Amendment 10, fe215c5: 0 of 40 within
//! morph_check.py's tolerance). The product's room step stays
//! vigil_mapping::structure's; this module stays outside the product crates,
//! reproducing those runs through `vigil_recon_morph --method voronoi`.
//!
//! §III-C, quoted:
//!
//! > First, a generalized Voronoi graph is computed on the grid map and pruned
//! > to the major skeleton by collapsing leave edges into the node points of
//! > their origin. Any point on the resulting Voronoi graph, that has exactly
//! > two closest obstacle pixels, is a candidate for becoming a critical point
//! > that might delineate two room segments in the later stages. From the set
//! > of possible critical points those are stored in set P for further
//! > consideration which are closest to their obstacles within a certain
//! > neighborhood. Next, critical lines are drawn into the map at all critical
//! > points of set P. These critical lines connect the critical points with
//! > their two closest obstacle points. The angle between both line segments
//! > is important if there are too many critical lines within an area. Then
//! > those with the smallest angles are removed since these often lie at
//! > corners of a wall. Critical lines with a large angle occur frequently at
//! > doors. The obtained map division still has too many small Voronoi cells
//! > that need to be merged into larger structures. [...] we propose the
//! > following heuristics for merging Voronoi cells into room-like structures:
//! > 1) Areas smaller than a threshold (12.5m2) with exactly one neighbor and
//! >    less than 75% of the border touching walls (i.e. not a closed room
//! >    area) become merged with that neighbor.
//! > 2) Small regions below a threshold size (2m2) are merged with a
//! >    surrounding area that is in touch with at least 20% of the small
//! >    region's border pixels.
//! > 3) Merge regions with (i) exactly one neighbor that has maximal 2
//! >    neighbors and with (ii) at least 50% of the perimeter touching walls
//! >    (this connects two parts inside the same room).
//! > 4) Merge regions that share a significant part of their borders, i.e.
//! >    at least 20% for the smaller room and 10% for the larger room.
//! > 5) Merge regions with more than 40% of their perimeter touching another
//! >    segment (this often happens near/below tables or other ragged
//! >    obstacles).
//!
//! ipa_room_segmentation's readme adds: "The points belonging to this graph
//! are then separated into different neighborhoods and searching in this
//! neighborhood for the point with the smallest distance to the black pixels,
//! called a critical point. This critical point is connected with the two
//! closest black pixels, creating a separation of two segments."
//!
//! The parameters are ipa's documented defaults (`VoronoiConfig::IPA_DEFAULTS`)
//! and the paper's own numbers in rules 1–5 (`RULES`), nothing tuned.
//!
//! Left open by the paper, decided here, before any comparison [D]:
//! 1. Free space is the accessible cells; obstacles every other cell and the
//!    grid's outside. Each free cell's clearance and nearest obstacle cell
//!    come from the exact Euclidean feature transform (vigil_mapping::raster::edt_nearest).
//! 2. The generalized Voronoi graph on the grid: between two 4-neighbouring
//!    free cells whose nearest obstacle cells lie more than `GVG_SPLIT_CELLS`
//!    (2) apart (two sides of the free space, not one wall), the cell nearer
//!    the two obstacle cells' bisector is on the graph; the result is thinned
//!    to one cell (T. Y. Zhang, C. Y. Suen, "A fast parallel algorithm for
//!    thinning digital patterns", CACM 27, 1984). The graph is 8-connected.
//! 3. Pruning, once: every branch from an end (one neighbour) along cells of
//!    two neighbours to a node (three or more) is removed, the node kept (a
//!    "leave edge collapsed into the node of its origin"); a path with no
//!    node is the skeleton itself and stays.
//! 4. A candidate is a graph cell with exactly two graph neighbours (on an
//!    edge, not a node or an end: a node's point has three or more closest
//!    obstacles). Its two closest obstacle points: its own nearest obstacle
//!    cell, and among its 8 neighbours' nearest obstacle cells the one
//!    farthest from that (the other side).
//! 5. A candidate is a critical point when it is "closest to [its]
//!    obstacles within a certain neighborhood" (the paper; Thrun's critical
//!    points, where the Voronoi diagram's clearance is least locally): no
//!    other candidate in its neighbourhood has less clearance (equal ones all
//!    stay: a stretch of equal clearance, a corridor, keeps its points, and
//!    [D] 6 thins them, as the paper thins "too many critical lines within an
//!    area"; doors of equal width stay critical side by side). Its neighbourhood: the graph cells reached
//!    breadth-first along the graph from it, up to `neighborhood_index` cells
//!    ("Size of neighborhood on graph", 280) and `max_iterations`
//!    breadth-first levels ("Max number of Iterations for search of
//!    neighbors", 150). (The readme's summary, the graph's points "separated
//!    into different neighborhoods", is read as this: a partition would give
//!    one critical point to a stretch of graph holding two doorways.)
//! 6. Two critical points closer than `min_critical_point_distance_factor` ×
//!    the sum of their clearances (the passage's width at them, so lines
//!    within half a passage of each other are "too many critical lines within
//!    an area") lose the one with the smaller angle between its two line
//!    segments, nearest pairs first.
//! 7. Critical lines are drawn cell by cell (Bresenham) from the critical
//!    point to each of its two obstacle points; their free cells are cut.
//! 8. Voronoi cells are the 4-connected components of the free cells not cut
//!    (an 8-connected line separates 4-connected regions).
//! 9. A region's border is its cells' sides: a side onto an obstacle touches
//!    a wall; a side onto a cut, followed across the cut in its direction to
//!    the first cell not cut, touches the region found there (an obstacle
//!    there: a wall; the region itself: no border). Its perimeter is the
//!    sides that touch a wall or another region; its neighbours the regions
//!    it touches. Areas are cells × the cell area.
//! 10. The rules run in the paper's order, each until it merges no more,
//!    regions in index order; a merged region sums its parts. Rule 2's
//!    "surrounding area" is the neighbour sharing the most border; rule 5's
//!    "another segment" is one neighbour.
//! 11. Regions outside [`room_area_lower_m2`, `room_area_upper_m2`] (ipa's
//!    "max/min area that an area separated by critical lines is allowed to
//!    have") are not rooms. Cut cells and such regions' cells are given to
//!    the rooms by morphological.rs's wavefront (8-connected, breadth-first);
//!    rooms are numbered in the raster order of their first cell.

use crate::morphological::{wavefront, FoundRoom, Segmentation};
use vigil_mapping::raster::edt_nearest;
use vigil_mapping::structure::components;

/// ipa_room_segmentation's documented Voronoi parameters
/// (github.com/ipa320/ipa_coverage_planning at commit
/// 986c18384ed884dadd3bc857cd0c47c13b7d4716,
/// ipa_room_segmentation/ros/launch/room_segmentation_action_server_params.yaml
/// and cfg/RoomSegmentation.cfg, the values ipa's own evaluation sets).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoronoiConfig {
    /// `voronoi_neighborhood_index`: 280, "Size of neighborhood on graph for
    /// Voronoi segmentation, larger value sets a larger neighborhood for
    /// searching critical points".
    pub neighborhood_index: usize,
    /// `max_iterations`: 150, "Max number of Iterations for search of neighbors".
    pub max_iterations: usize,
    /// `min_critical_point_distance_factor`: 0.5, "Minimal distance factor
    /// between two critical points before one of it gets eliminated".
    pub min_critical_point_distance_factor: f64,
    /// `max_area_for_merging`: 12.5 m², "Maximal area [m^2] of a room that
    /// should be merged with its surrounding rooms" (the paper's rule 1 threshold).
    pub max_area_for_merging_m2: f64,
    /// `room_area_factor_lower_limit_voronoi`: 0.1 m² and
    /// `room_area_factor_upper_limit_voronoi`: 1000000.0 m², "the max/min area
    /// that an area separated by critical lines is allowed to have".
    pub room_area_lower_m2: f64,
    pub room_area_upper_m2: f64,
}

impl VoronoiConfig {
    /// ipa's documented defaults, frozen by Amendment 9 (commit 5e77876).
    pub const IPA_DEFAULTS: VoronoiConfig = VoronoiConfig {
        neighborhood_index: 280,
        max_iterations: 150,
        min_critical_point_distance_factor: 0.5,
        max_area_for_merging_m2: 12.5,
        room_area_lower_m2: 0.1,
        room_area_upper_m2: 1_000_000.0,
    };
}

impl Default for VoronoiConfig {
    fn default() -> Self {
        VoronoiConfig::IPA_DEFAULTS
    }
}

/// The paper's own numbers in its merging rules (§III-C, rules 1–5).
pub struct Rules {
    /// Rule 1: "less than 75% of the border touching walls".
    pub r1_wall_share: f64,
    /// Rule 2: "below a threshold size (2m2)", "at least 20% of the small region's border".
    pub r2_area_m2: f64,
    pub r2_share: f64,
    /// Rule 3: a neighbour with "maximal 2 neighbors", "at least 50% of the perimeter touching walls".
    pub r3_max_neighbours: usize,
    pub r3_wall_share: f64,
    /// Rule 4: "at least 20% for the smaller room and 10% for the larger room".
    pub r4_smaller: f64,
    pub r4_larger: f64,
    /// Rule 5: "more than 40% of their perimeter touching another segment".
    pub r5_share: f64,
}

pub const RULES: Rules = Rules {
    r1_wall_share: 0.75,
    r2_area_m2: 2.0,
    r2_share: 0.20,
    r3_max_neighbours: 2,
    r3_wall_share: 0.50,
    r4_smaller: 0.20,
    r4_larger: 0.10,
    r5_share: 0.40,
};

/// [D] 2: two nearest obstacle cells farther apart than this are two sides.
pub const GVG_SPLIT_CELLS: f64 = 2.0;

fn dist(w: usize, a: usize, b: usize) -> f64 {
    let (ax, ay, bx, by) = ((a % w) as f64, (a / w) as f64, (b % w) as f64, (b / w) as f64);
    ((ax - bx).powi(2) + (ay - by).powi(2)).sqrt()
}

/// The 8 neighbours of cell `i` inside the grid.
fn around(i: usize, w: usize, h: usize) -> impl Iterator<Item = usize> {
    let (x, y) = ((i % w) as i64, (i / w) as i64);
    (-1i64..=1).flat_map(move |dy| (-1i64..=1).map(move |dx| (dx, dy))).filter_map(move |(dx, dy)| {
        let (nx, ny) = (x + dx, y + dy);
        ((dx, dy) != (0, 0) && nx >= 0 && ny >= 0 && nx < w as i64 && ny < h as i64).then(|| ny as usize * w + nx as usize)
    })
}

/// [D] 2: the raw graph cells (the bisector side of each split pair).
fn graph_cells(free: &[bool], near: &[usize], w: usize, h: usize) -> Vec<bool> {
    let mut g = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let c = y * w + x;
            if !free[c] {
                continue;
            }
            for n in [(x + 1 < w).then(|| c + 1), (y + 1 < h).then(|| c + w)].into_iter().flatten() {
                if !free[n] || dist(w, near[c], near[n]) <= GVG_SPLIT_CELLS {
                    continue;
                }
                let (p, q) = (near[c], near[n]);
                let off = |i: usize| (dist(w, i, p) - dist(w, i, q)).abs();
                g[if off(c) <= off(n) { c } else { n }] = true;
            }
        }
    }
    g
}

/// Zhang–Suen thinning of `g` (in place), to one-cell-wide 8-connected lines.
fn thin(g: &mut [bool], w: usize, h: usize) {
    let at = |g: &[bool], x: i64, y: i64| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && g[y as usize * w + x as usize];
    loop {
        let mut changed = false;
        for pass in 0..2 {
            let mut drop = Vec::new();
            for i in 0..w * h {
                if !g[i] {
                    continue;
                }
                let (x, y) = ((i % w) as i64, (i / w) as i64);
                // P2..P9 clockwise from north (y up the grid is "north" here; the rule is symmetric).
                let p = [at(g, x, y + 1), at(g, x + 1, y + 1), at(g, x + 1, y), at(g, x + 1, y - 1), at(g, x, y - 1), at(g, x - 1, y - 1), at(g, x - 1, y), at(g, x - 1, y + 1)];
                let b = p.iter().filter(|&&v| v).count();
                let a = (0..8).filter(|&k| !p[k] && p[(k + 1) % 8]).count();
                let (c1, c2) = if pass == 0 { (p[0] && p[2] && p[4], p[2] && p[4] && p[6]) } else { (p[0] && p[2] && p[6], p[0] && p[4] && p[6]) };
                if (2..=6).contains(&b) && a == 1 && !c1 && !c2 {
                    drop.push(i);
                }
            }
            for i in &drop {
                g[*i] = false;
            }
            changed |= !drop.is_empty();
        }
        if !changed {
            return;
        }
    }
}

/// How many branches meet at graph cell `i`: the runs of graph cells around
/// its ring of 8 neighbours (N, NE, E, SE, S, SW, W, NW, cyclically), the
/// crossing number. Ring neighbours next to each other are 4-adjacent, one
/// branch (a line turning at the cell); neighbours apart on the ring are
/// separate branches even where they touch diagonally (the bar and stem of
/// a T). An end has one, a point on an edge two, a node three or more
/// ([D] 3–4); a cell with all 8 neighbours on the graph counts as one.
fn degree(g: &[bool], i: usize, w: usize, h: usize) -> usize {
    let (x, y) = ((i % w) as i64, (i / w) as i64);
    let on = |dx: i64, dy: i64| {
        let (nx, ny) = (x + dx, y + dy);
        nx >= 0 && ny >= 0 && nx < w as i64 && ny < h as i64 && g[ny as usize * w + nx as usize]
    };
    let ring = [on(0, -1), on(1, -1), on(1, 0), on(1, 1), on(0, 1), on(-1, 1), on(-1, 0), on(-1, -1)];
    let runs = (0..8).filter(|&k| ring[k] && !ring[(k + 7) % 8]).count();
    if runs == 0 && ring[0] {
        1
    } else {
        runs
    }
}

/// [D] 3: one pass of collapsing every leaf branch into its node. From each
/// end the branch is walked cell by cell (a 4-neighbour before a diagonal one)
/// until a node is next to the walk; the cells walked go, the node stays.
fn prune(g: &mut [bool], w: usize, h: usize) {
    let ends: Vec<usize> = (0..w * h).filter(|&i| g[i] && degree(g, i, w, h) == 1).collect();
    let mut remove = Vec::new();
    for e in ends {
        let mut path = vec![e];
        let mut cur = e;
        let reached_node = loop {
            let next: Vec<usize> = around(cur, w, h).filter(|&n| g[n] && !path.contains(&n)).collect();
            if next.iter().any(|&n| degree(g, n, w, h) >= 3) {
                break true;
            }
            let diagonal = |n: usize| n % w != cur % w && n / w != cur / w;
            match next.iter().copied().min_by_key(|&n| diagonal(n)) {
                None => break false, // another end: a path with no node stays
                Some(n) => {
                    path.push(n);
                    cur = n;
                }
            }
        };
        if reached_node {
            remove.extend(path);
        }
    }
    for i in remove {
        g[i] = false;
    }
}

/// Bresenham's line from `a` to `b` (cell indices), both ends included.
fn line(a: usize, b: usize, w: usize) -> Vec<usize> {
    let (mut x0, mut y0, x1, y1) = ((a % w) as i64, (a / w) as i64, (b % w) as i64, (b / w) as i64);
    let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
    let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
    let mut err = dx + dy;
    let mut out = Vec::new();
    loop {
        out.push(y0 as usize * w + x0 as usize);
        if x0 == x1 && y0 == y1 {
            return out;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
}

/// One critical point: its cell, clearance (cells), two obstacle points and their angle (rad).
#[derive(Clone, Copy, Debug)]
struct Critical {
    at: usize,
    clear: f64,
    basis: [usize; 2],
    angle: f64,
}

/// [D] 4–6: the critical points of the pruned graph.
fn critical_points(g: &[bool], free: &[bool], d2: &[f64], near: &[usize], w: usize, h: usize, cfg: &VoronoiConfig) -> Vec<Critical> {
    let mut found: Vec<Critical> = Vec::new();
    let mut seen = vec![usize::MAX; w * h]; // the candidate whose neighbourhood last reached a cell
    for c in 0..w * h {
        if !g[c] || degree(g, c, w, h) != 2 {
            continue;
        }
        // Its neighbourhood, breadth-first along the graph; it is critical
        // when no candidate there is closer to its obstacles (ties all stay).
        let beats = |i: usize| i != c && degree(g, i, w, h) == 2 && d2[i] < d2[c];
        seen[c] = c;
        let (mut level, mut count, mut iterations, mut critical) = (vec![c], 1usize, 0usize, true);
        'grow: while !level.is_empty() && count < cfg.neighborhood_index && iterations < cfg.max_iterations {
            iterations += 1;
            let mut next = Vec::new();
            for &i in &level {
                for n in around(i, w, h) {
                    if g[n] && seen[n] != c && count < cfg.neighborhood_index {
                        seen[n] = c;
                        count += 1;
                        if beats(n) {
                            critical = false;
                            break 'grow;
                        }
                        next.push(n);
                    }
                }
            }
            level = next;
        }
        if !critical {
            continue;
        }
        let p1 = near[c];
        let p2 = around(c, w, h).filter(|&n| free[n]).map(|n| near[n]).max_by(|&a, &b| dist(w, a, p1).total_cmp(&dist(w, b, p1))).unwrap_or(p1);
        // The angle between the two line segments at the critical point.
        let v = |p: usize| ((p % w) as f64 - (c % w) as f64, (p / w) as f64 - (c / w) as f64);
        let (a, b) = (v(p1), v(p2));
        let cos = (a.0 * b.0 + a.1 * b.1) / ((a.0.hypot(a.1) * b.0.hypot(b.1)).max(1e-9));
        found.push(Critical { at: c, clear: d2[c].sqrt(), basis: [p1, p2], angle: cos.clamp(-1.0, 1.0).acos() });
    }
    // [D] 6: the nearest pairs first; the smaller angle of a too-close pair goes.
    // Pairs within reach of each other, found through buckets of the largest reach.
    let reach = 2.0 * cfg.min_critical_point_distance_factor * found.iter().map(|c| c.clear).fold(0.0, f64::max);
    let size = reach.max(1.0);
    let bucket = |i: usize| (((found[i].at % w) as f64 / size) as i64, ((found[i].at / w) as f64 / size) as i64);
    let mut buckets: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    for i in 0..found.len() {
        buckets.entry(bucket(i)).or_default().push(i);
    }
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for i in 0..found.len() {
        let (bx, by) = bucket(i);
        for nb in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (bx + dx, by + dy))) {
            for &j in buckets.get(&nb).map(|v| v.as_slice()).unwrap_or(&[]) {
                if j <= i {
                    continue;
                }
                let dd = dist(w, found[i].at, found[j].at);
                if dd < cfg.min_critical_point_distance_factor * (found[i].clear + found[j].clear) {
                    pairs.push((dd, i, j));
                }
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut gone = vec![false; found.len()];
    for (_, i, j) in pairs {
        if gone[i] || gone[j] {
            continue;
        }
        gone[if found[i].angle < found[j].angle { i } else { j }] = true;
    }
    found.into_iter().zip(gone).filter(|(_, g)| !g).map(|(c, _)| c).collect()
}

/// A region while merging: area (cells), sides onto walls, and sides shared per other region.
#[derive(Clone, Debug, Default)]
struct Region {
    cells: usize,
    wall: usize,
    shared: std::collections::BTreeMap<usize, usize>,
    alive: bool,
}

impl Region {
    fn perimeter(&self) -> usize {
        self.wall + self.shared.values().sum::<usize>()
    }
}

/// [D] 9: each region's cells, wall sides and shared sides.
fn regions_of(label: &[Option<usize>], free: &[bool], cut: &[bool], n: usize, w: usize, h: usize) -> Vec<Region> {
    let mut out: Vec<Region> = (0..n).map(|_| Region { alive: true, ..Region::default() }).collect();
    for y in 0..h {
        for x in 0..w {
            let Some(r) = label[y * w + x] else { continue };
            out[r].cells += 1;
            for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
                let (mut nx, mut ny) = (x as i64 + dx, y as i64 + dy);
                // Across a cut, in this side's direction.
                while nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h && cut[ny as usize * w + nx as usize] && free[ny as usize * w + nx as usize] {
                    nx += dx;
                    ny += dy;
                }
                let inside = nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h;
                let j = if inside { ny as usize * w + nx as usize } else { usize::MAX };
                match (inside && free[j]).then(|| label[j]).flatten() {
                    None => out[r].wall += 1,
                    Some(o) if o != r => *out[r].shared.entry(o).or_default() += 1,
                    Some(_) => {}
                }
            }
        }
    }
    out
}

/// Merge region `b` into `a`.
fn merge(rs: &mut [Region], parent: &mut [usize], a: usize, b: usize) {
    let rb = std::mem::take(&mut rs[b]);
    rs[a].cells += rb.cells;
    rs[a].wall += rb.wall;
    for (o, s) in rb.shared {
        if o != a {
            *rs[a].shared.entry(o).or_default() += s;
            let so = rs[o].shared.remove(&b).unwrap_or(0);
            *rs[o].shared.entry(a).or_default() += so;
        }
    }
    rs[a].shared.remove(&b);
    parent[b] = a;
}

/// [D] 10: the paper's rules 1–5, in order; the regions left after each.
fn merge_rules(rs: &mut [Region], parent: &mut [usize], cell_m2: f64, cfg: &VoronoiConfig) -> [usize; 5] {
    let n = rs.len();
    let alive = |rs: &[Region], i: usize| rs[i].alive && rs[i].cells > 0;
    let mut left = [0usize; 5];
    for rule in 1..=5 {
        loop {
            let mut merged = false;
            for i in 0..n {
                if !alive(rs, i) {
                    continue;
                }
                let r = &rs[i];
                let (area, per) = (r.cells as f64 * cell_m2, r.perimeter().max(1) as f64);
                let wall = r.wall as f64 / per;
                let target = match rule {
                    1 if area < cfg.max_area_for_merging_m2 && r.shared.len() == 1 && wall < RULES.r1_wall_share => r.shared.keys().next().copied(),
                    2 if area < RULES.r2_area_m2 => r
                        .shared
                        .iter()
                        .filter(|(_, &s)| s as f64 / per >= RULES.r2_share)
                        .max_by_key(|(_, &s)| s)
                        .map(|(&o, _)| o),
                    3 if r.shared.len() == 1 && wall >= RULES.r3_wall_share => {
                        let o = *r.shared.keys().next().expect("one neighbour");
                        (rs[o].shared.len() <= RULES.r3_max_neighbours).then_some(o)
                    }
                    4 => r.shared.iter().find_map(|(&o, &s)| {
                        let (pi, po) = (per, rs[o].perimeter().max(1) as f64);
                        let (small, large) = if rs[i].cells <= rs[o].cells { (pi, po) } else { (po, pi) };
                        (s as f64 / small >= RULES.r4_smaller && s as f64 / large >= RULES.r4_larger).then_some(o)
                    }),
                    5 => r.shared.iter().find(|(_, &s)| s as f64 / per > RULES.r5_share).map(|(&o, _)| o),
                    _ => None,
                };
                if let Some(o) = target.filter(|&o| o != i && alive(rs, o)) {
                    // The larger keeps its index (the other is merged into it).
                    let (a, b) = if rs[i].cells >= rs[o].cells { (i, o) } else { (o, i) };
                    merge(rs, parent, a, b);
                    rs[b].alive = false;
                    merged = true;
                }
            }
            if !merged {
                break;
            }
        }
        left[rule - 1] = (0..n).filter(|&i| alive(rs, i)).count();
    }
    left
}

/// The Voronoi segmentation of the `accessible` cells of a `w` × `h` grid
/// (row-major) of `res` metre cells.
pub fn segment(accessible: &[bool], w: usize, h: usize, res: f64, cfg: &VoronoiConfig) -> Segmentation {
    segment_traced(accessible, w, h, res, cfg).0
}

/// As `segment`, with what each stage left: graph cells, nodes, candidates,
/// critical points, Voronoi cells, regions after each rule, rooms.
pub fn segment_traced(accessible: &[bool], w: usize, h: usize, res: f64, cfg: &VoronoiConfig) -> (Segmentation, Vec<String>) {
    assert_eq!(accessible.len(), w * h, "the accessible mask must have w × h cells");
    let mut trace = Vec::new();
    let cell_m2 = res * res;
    // [D] 1: clearance and nearest obstacle (the grid's outside an obstacle: a one-cell frame).
    let (fw, fh) = (w + 2, h + 2);
    let framed: Vec<bool> = (0..fw * fh).map(|i| {
        let (x, y) = (i % fw, i / fw);
        x == 0 || y == 0 || x == fw - 1 || y == fh - 1 || !accessible[(y - 1) * w + (x - 1)]
    }).collect();
    let (fd2, fnear) = edt_nearest(&framed, fw, fh);
    let free: Vec<bool> = framed.iter().map(|&b| !b).collect();
    // [D] 2–3: the graph, thinned and pruned (on the framed grid).
    let mut g = graph_cells(&free, &fnear, fw, fh);
    thin(&mut g, fw, fh);
    prune(&mut g, fw, fh);
    let graph = (0..fw * fh).filter(|&i| g[i]).count();
    let nodes = (0..fw * fh).filter(|&i| g[i] && degree(&g, i, fw, fh) >= 3).count();
    let cands = (0..fw * fh).filter(|&i| g[i] && degree(&g, i, fw, fh) == 2).count();
    trace.push(format!("graph cells {graph} after pruning, nodes {nodes}, candidates {cands}"));
    // [D] 4–7: critical points and their lines.
    let crit = critical_points(&g, &free, &fd2, &fnear, fw, fh, cfg);
    let one_sided = crit.iter().filter(|c| dist(fw, c.basis[0], c.basis[1]) < c.clear).count();
    let angles: Vec<f64> = crit.iter().map(|c| c.angle.to_degrees()).collect();
    let wide = angles.iter().filter(|&&a| a >= 120.0).count();
    trace.push(format!("critical points {} ({one_sided} with both obstacle points on one side, {wide} at 120° or more)", crit.len()));
    let mut fcut = vec![false; fw * fh];
    for c in &crit {
        for b in c.basis {
            for i in line(c.at, b, fw) {
                if free[i] {
                    fcut[i] = true;
                }
            }
        }
    }
    // Back to the unframed grid.
    let un = |i: usize| (i % w + 1) + (i / w + 1) * fw;
    let cut: Vec<bool> = (0..w * h).map(|i| fcut[un(i)]).collect();
    // [D] 8: the Voronoi cells.
    let open: Vec<bool> = (0..w * h).map(|i| accessible[i] && !cut[i]).collect();
    let comps = components(&open, w, h, false);
    trace.push(format!("voronoi cells {}, cut cells {}", comps.len(), cut.iter().filter(|&&c| c).count()));
    let mut label: Vec<Option<usize>> = vec![None; w * h];
    for (k, comp) in comps.iter().enumerate() {
        for &(x, y) in comp {
            label[y * w + x] = Some(k);
        }
    }
    // [D] 9–10: merging.
    let mut rs = regions_of(&label, accessible, &cut, comps.len(), w, h);
    let mut parent: Vec<usize> = (0..comps.len()).collect();
    let left = merge_rules(&mut rs, &mut parent, cell_m2, cfg);
    trace.push(format!("regions left after rules 1-5: {left:?}"));
    let root = |mut i: usize| {
        while parent[i] != i {
            i = parent[i];
        }
        i
    };
    // [D] 11: the area limits, then the wavefront.
    let keep: Vec<bool> = (0..comps.len()).map(|k| {
        let r = &rs[root(k)];
        let a = r.cells as f64 * cell_m2;
        a >= cfg.room_area_lower_m2 && a <= cfg.room_area_upper_m2
    }).collect();
    let seeded: Vec<Option<usize>> = label.iter().map(|l| l.filter(|&k| keep[k]).map(root)).collect();
    let grown = wavefront(&seeded, accessible, w, h);
    let mut remap: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    let mut rooms: Vec<FoundRoom> = Vec::new();
    let mut labels: Vec<Option<usize>> = vec![None; w * h];
    for (i, l) in grown.iter().enumerate() {
        let Some(k) = *l else { continue };
        let next = remap.len();
        let r = *remap.entry(k).or_insert_with(|| {
            rooms.push(FoundRoom { step: 0, seed_cells: rs[k].cells, cells: 0, first: (i % w, i / w) });
            next
        });
        rooms[r].cells += 1;
        labels[i] = Some(r);
    }
    trace.push(format!("rooms {}", rooms.len()));
    (Segmentation { labels, rooms, steps: crit.len() }, trace)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(w: usize, h: usize, res: f64, open: impl Fn(f64, f64) -> bool) -> Vec<bool> {
        (0..w * h).map(|i| open(((i % w) as f64 + 0.5) * res, ((i / w) as f64 + 0.5) * res)).collect()
    }

    /// A T's centre is a node of three branches (its bar and stem cells touch
    /// diagonally, yet are three branches); pruning an H once removes its four
    /// arms and keeps the bar between its two nodes.
    #[test]
    fn branches_at_a_tee_and_pruning_an_h() {
        let (w, h) = (11, 9);
        let mut g = vec![false; w * h];
        for x in 1..=7 {
            g[2 * w + x] = true;
        }
        for y in 3..=6 {
            g[y * w + 4] = true;
        }
        assert_eq!(degree(&g, 2 * w + 4, w, h), 3, "the T's centre");
        assert_eq!([degree(&g, 2 * w + 3, w, h), degree(&g, 2 * w + 5, w, h), degree(&g, 3 * w + 4, w, h)], [2, 2, 2]);
        assert_eq!([degree(&g, 2 * w + 1, w, h), degree(&g, 2 * w + 7, w, h), degree(&g, 6 * w + 4, w, h)], [1, 1, 1]);
        // A diagonal step of a line: two branches at each of its cells.
        let mut s = vec![false; w * h];
        for (x, y) in [(1, 1), (2, 1), (3, 2), (4, 2), (5, 3)] {
            s[y * w + x] = true;
        }
        assert_eq!([degree(&s, w + 2, w, h), degree(&s, 2 * w + 3, w, h), degree(&s, 2 * w + 4, w, h)], [2, 2, 2]);
        let mut hh = vec![false; w * h];
        for y in 1..=7 {
            hh[y * w + 2] = true;
            hh[y * w + 8] = true;
        }
        for x in 3..=7 {
            hh[4 * w + x] = true;
        }
        prune(&mut hh, w, h);
        let left: Vec<(usize, usize)> = (0..w * h).filter(|&i| hh[i]).map(|i| (i % w, i / w)).collect();
        assert_eq!(left, (2..=8).map(|x| (x, 4)).collect::<Vec<_>>());
        // A path with no node is the skeleton itself and stays.
        let mut p = s.clone();
        prune(&mut p, w, h);
        assert_eq!(p, s);
    }

    #[test]
    fn bresenham_and_thinning() {
        assert_eq!(line(0, 3 * 10 + 3, 10), vec![0, 11, 22, 33]);
        assert_eq!(line(5, 5, 10), vec![5]);
        // A 3-cell-wide bar thins to a line.
        let (w, h) = (12, 5);
        let mut g = vec![false; w * h];
        for y in 1..4 {
            for x in 1..11 {
                g[y * w + x] = true;
            }
        }
        thin(&mut g, w, h);
        for x in 3..9 {
            assert_eq!((0..h).filter(|&y| g[y * w + x]).count(), 1, "column {x}");
        }
    }

    /// A 9 m × 1.2 m corridor with three 2.8 m × 3 m rooms above it, each
    /// behind a 0.2 m wall with a 0.8 m door, at 0.05 m: a critical line
    /// closes each door, and the rooms stay rooms (each touches walls over
    /// most of its border, and the corridor it opens onto has three neighbours).
    #[test]
    fn three_rooms_off_a_corridor_are_their_own_rooms() {
        let (w, h, res) = (184, 94, 0.05);
        let open = grid(w, h, res, |x, y| {
            let corridor = (0.1..9.1).contains(&x) && (0.1..1.3).contains(&y);
            let room = (0.1..9.1).contains(&x) && (1.5..4.5).contains(&y) && ![3.0, 6.1].iter().any(|&wx| (wx..wx + 0.2).contains(&x));
            let door = (1.3..1.5).contains(&y) && [1.1, 4.2, 7.3].iter().any(|&dx| (dx..dx + 0.8).contains(&x));
            corridor || room || door
        });
        let s = segment(&open, w, h, res, &VoronoiConfig::IPA_DEFAULTS);
        let at = |x: f64, y: f64| s.labels[(y / res) as usize * w + (x / res) as usize];
        let (c, r) = (at(4.5, 0.7), [at(1.5, 3.0), at(4.6, 3.0), at(7.6, 3.0)]);
        assert!(c.is_some() && r.iter().all(|l| l.is_some()), "{:?}", s.rooms);
        assert!(r.iter().all(|&l| l != c), "a room merged into the corridor: {c:?} {r:?}");
        assert!(r[0] != r[1] && r[1] != r[2] && r[0] != r[2], "{r:?}");
        for i in 0..w * h {
            assert_eq!(s.labels[i].is_some(), open[i], "cell {i}");
        }
    }

    /// Two rooms joined only to each other are merged by rule 3 as the paper
    /// states it ("exactly one neighbor that has maximal 2 neighbors and ...
    /// at least 50% of the perimeter touching walls"): each is the other's
    /// only neighbour, and both are mostly wall.
    #[test]
    fn two_rooms_alone_are_merged_by_rule_3() {
        let (w, h, res) = (172, 84, 0.05);
        let open = grid(w, h, res, |x, y| {
            let inside = (0.1..8.5).contains(&x) && (0.1..4.1).contains(&y);
            inside && !((4.2..4.4).contains(&x) && !(1.6..2.5).contains(&y))
        });
        let s = segment(&open, w, h, res, &VoronoiConfig::IPA_DEFAULTS);
        assert_eq!(s.rooms.len(), 1, "{:?}", s.rooms);
        assert!(s.steps >= 1, "a critical line was drawn (the door): {}", s.steps);
    }

    #[test]
    fn a_single_room_is_one_room() {
        let (w, h, res) = (82, 62, 0.05);
        let open = grid(w, h, res, |x, y| (0.1..4.0).contains(&x) && (0.1..3.0).contains(&y));
        let s = segment(&open, w, h, res, &VoronoiConfig::IPA_DEFAULTS);
        assert_eq!(s.rooms.len(), 1, "{:?}", s.rooms);
    }

    #[test]
    fn the_documented_defaults() {
        let c = VoronoiConfig::default();
        assert_eq!((c.neighborhood_index, c.max_iterations), (280, 150));
        assert_eq!((c.min_critical_point_distance_factor, c.max_area_for_merging_m2, c.room_area_lower_m2, c.room_area_upper_m2), (0.5, 12.5, 0.1, 1_000_000.0));
    }
}
