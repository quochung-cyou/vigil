//! The robot's wiring harness in 3D: every cable at its real cross-section,
//! routed through the free space the layout leaves, bundled where cables run
//! together, held by clips, passed through the upper deck at grommets, with
//! its plugs, its bend radius checked and the length to cut.
//!
//! Method (rules are design decisions [D] unless a datasheet is named):
//! - free space is layout.rs's solids at the published neck extension on a
//!   5 mm grid, inside the shell's inner surface, with a keep-out round the
//!   drive wheels and the telescope; a distance field gives every cell its
//!   clearance to the nearest solid;
//! - each cable is routed end to end by A* on the grid's six directions, longest
//!   first, with a cost per turn (harness runs are straight with few bends), a
//!   lower cost on cells an earlier cable uses (cables share runs and form
//!   bundles) and a higher cost away from the decks (bundles lie on them);
//! - the upper deck is crossed only at grommets: a first pass may cross it
//!   anywhere at a high cost, its crossings are clustered into holes, and the
//!   second pass routes through those holes only;
//! - each run shared by the same cables is straightened (a short jog becomes a
//!   slanted line where the free space allows), its bends rounded at the
//!   bundle's radius, and its cables packed in its cross-section at their real
//!   diameters; every cable's path is then rounded at its own routing radius
//!   and its tightest bend checked against its minimum;
//! - a sampled check of every finished cable against the layout's solids
//!   reports any cable that touches a part, as a finding.

use crate::design::RobotDesign;
use crate::layout::{self, LayoutPart, Prim, Role, Solid};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::sync::Mutex;
use vigil_contract::*;

/// Routing grid step [D].
pub const GRID_M: f64 = 0.005;
/// Keep-out round the drive wheels: no cable near a turning tyre [D].
pub const WHEEL_KEEPOUT_M: f64 = 0.010;
/// Minimum bend radius of a round cable: this many outer diameters [D: harness rule].
pub const MIN_BEND_PER_OD: f64 = 6.0;
/// Bends are routed at no less than this radius [D].
pub const ROUTE_BEND_MIN_M: f64 = 0.010;
/// Conductor insulation wall: thin-wall for 24 AWG and finer, standard for heavier gauges [D].
pub const INSULATION_THIN_M: f64 = 0.000_25;
pub const INSULATION_POWER_M: f64 = 0.000_40;
/// Outer jacket wall of a multi-conductor cable [D].
pub const JACKET_M: f64 = 0.000_5;
/// Clip pitch along a bundle, and how far a clip reaches to a deck [D].
pub const CLIP_PITCH_M: f64 = 0.10;
pub const CLIP_REACH_M: f64 = 0.015;
/// Grommet wall round the bundle in a deck hole [D].
pub const GROMMET_WALL_M: f64 = 0.002;
/// Surfaces a clip may be fixed to: the decks and the bay plate (the shell is removable) [D].
pub const MOUNTS: [&str; 3] = ["ballast", "chassis", "bay_plate"];
/// The deck the harness crosses at grommets.
pub const DECK: &str = "chassis";

const MERGE_M: f64 = 0.070;
/// Tolerance of the path simplification before the bends are rounded [D].
const SIMPLIFY_M: f64 = 0.002;
/// A cable is simplified only to drop numerical noise: more would move it out of its place in its bundle [D].
const CABLE_SIMPLIFY_M: f64 = 0.0001;
const REUSE: f64 = 0.5;
const FAR: f64 = 1.3;
const TIGHT: f64 = 8.0;
const PLATE_FIRST: f64 = 6.0;
const TURN_M: f64 = 0.010;
const ARC_STEP: f64 = 15.0 * std::f64::consts::PI / 180.0;

type V3 = [f64; 3];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: V3) -> V3 {
    let l = len(a);
    if l < 1e-15 {
        [0.0, 0.0, 0.0]
    } else {
        mul(a, 1.0 / l)
    }
}
fn round4(a: V3) -> V3 {
    a.map(|v| (v * 1e4).round() / 1e4)
}

/// Rodrigues rotation of `v` taking unit `a` onto unit `b`.
fn transport(v: V3, a: V3, b: V3) -> V3 {
    let k = cross(a, b);
    let s = len(k);
    let c = dot(a, b).clamp(-1.0, 1.0);
    if s < 1e-12 {
        return v;
    }
    let k = mul(k, 1.0 / s);
    add(add(mul(v, c), mul(cross(k, v), s)), mul(k, dot(k, v) * (1.0 - c)))
}

/// A unit vector perpendicular to unit `t`, as near "up" as possible (x when `t` is vertical).
fn perp_up(t: V3) -> V3 {
    let r = if t[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    unit(sub(r, mul(t, dot(r, t))))
}

// ----- cables: sections and packing -------------------------------------------

/// Copper diameter of an AWG gauge (the gauge's definition, ASTM B258): 0.127 mm × 92^((36 − n)/39).
pub fn awg_diameter_m(awg: u32) -> f64 {
    0.127e-3 * 92f64.powf((36.0 - awg as f64) / 39.0)
}

/// Outer diameter of one insulated conductor of gauge `awg` [D insulation wall].
pub fn wire_od_m(awg: u32) -> f64 {
    let wall = if awg <= 22 { INSULATION_POWER_M } else { INSULATION_THIN_M };
    awg_diameter_m(awg) + 2.0 * wall
}

/// Outer diameter of a jacketed cable of `n` insulated conductors of gauge `awg`, packed by [`pack`].
pub fn cable_od_m(n: u32, awg: u32) -> f64 {
    let (_, rr) = pack(&vec![wire_od_m(awg) / 2.0; n.max(1) as usize]);
    2.0 * (rr + JACKET_M)
}

/// A two-wire run is a twisted pair of insulated wires, no jacket [D]: twice a wire across,
/// and it bends like its wires: MIN_BEND_PER_WIRE_OD × the wire's diameter.
pub fn pair_od_m(awg: u32) -> f64 {
    2.0 * wire_od_m(awg)
}

/// Minimum bend radius of a single insulated wire, in its diameters [D: harness rule].
pub const MIN_BEND_PER_WIRE_OD: f64 = 3.0;

/// Circles of radii `r` (place the largest first) packed round the origin:
/// each goes to the position nearest the centre, tangent to two placed
/// circles, that overlaps none. Returns the centres and the enclosing radius.
pub fn pack(r: &[f64]) -> (Vec<[f64; 2]>, f64) {
    let mut p: Vec<[f64; 2]> = Vec::with_capacity(r.len());
    let d2 = |a: [f64; 2], b: [f64; 2]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
    for (k, &rk) in r.iter().enumerate() {
        let c = match k {
            0 => [0.0, 0.0],
            1 => [r[0] + rk, 0.0],
            _ => {
                let mut best: Option<([f64; 2], f64)> = None;
                for i in 0..k {
                    for j in (i + 1)..k {
                        let (a, b) = (p[i], p[j]);
                        let (ra, rb) = (r[i] + rk, r[j] + rk);
                        let dd = d2(a, b);
                        if dd < 1e-12 || dd > ra + rb || dd < (ra - rb).abs() {
                            continue;
                        }
                        let x = (dd * dd + ra * ra - rb * rb) / (2.0 * dd);
                        let h = (ra * ra - x * x).max(0.0).sqrt();
                        let e = [(b[0] - a[0]) / dd, (b[1] - a[1]) / dd];
                        for s in [1.0, -1.0] {
                            let q = [a[0] + e[0] * x - s * e[1] * h, a[1] + e[1] * x + s * e[0] * h];
                            if (0..k).all(|m| d2(q, p[m]) >= r[m] + rk - 1e-9) {
                                let score = q[0].hypot(q[1]) + rk;
                                if best.is_none_or(|b| score < b.1 - 1e-12) {
                                    best = Some((q, score));
                                }
                            }
                        }
                    }
                }
                match best {
                    Some((q, _)) => q,
                    None => {
                        let out = p.iter().zip(r).map(|(q, ri)| q[0].hypot(q[1]) + ri).fold(0.0, f64::max);
                        [out + rk, 0.0]
                    }
                }
            }
        };
        p.push(c);
    }
    // Centre the bundle on its smallest enclosing circle (Bădoiu–Clarkson: step toward the
    // farthest circle's outer point by 1/(k+1)), so its radius is the bundle's, not about circle 0.
    let reach = |c: [f64; 2], i: usize| (p[i][0] - c[0]).hypot(p[i][1] - c[1]) + r[i];
    let mut c = [0.0, 0.0];
    for k in 1..=2000 {
        let far = (0..p.len()).max_by(|&a, &b| reach(c, a).total_cmp(&reach(c, b))).unwrap_or(0);
        let d = [p[far][0] - c[0], p[far][1] - c[1]];
        let l = d[0].hypot(d[1]);
        let q = if l > 1e-15 { [p[far][0] + d[0] / l * r[far], p[far][1] + d[1] / l * r[far]] } else { p[far] };
        let s = 1.0 / (k as f64 + 1.0);
        c = [c[0] + (q[0] - c[0]) * s, c[1] + (q[1] - c[1]) * s];
    }
    let rr = (0..p.len()).map(|i| reach(c, i)).fold(0.0, f64::max);
    (p.iter().map(|q| [q[0] - c[0], q[1] - c[1]]).collect(), rr)
}

/// Half the widest dimension of a section: the radius it needs to pass.
pub fn section_radius(s: &CableSection) -> f64 {
    match *s {
        CableSection::Round { diameter_m } => diameter_m / 2.0,
        CableSection::Flat { width_m, .. } => width_m / 2.0,
    }
}

fn section_area(s: &CableSection) -> f64 {
    match *s {
        CableSection::Round { diameter_m } => std::f64::consts::PI * diameter_m * diameter_m / 4.0,
        CableSection::Flat { width_m, thickness_m } => width_m * thickness_m,
    }
}

// ----- the grid ---------------------------------------------------------------

const FREE: u16 = u16::MAX;
const WALL: u16 = u16::MAX - 1;

struct Grid {
    lo: V3,
    h: f64,
    n: [usize; 3],
    /// Index into the layout parts of the solid occupying the cell, WALL, or FREE.
    owner: Vec<u16>,
    /// Distance (m) from the cell centre to the nearest occupied cell centre.
    dist: Vec<f32>,
    /// Distance (m) to the nearest mount surface (decks, bay plate).
    mount_dist: Vec<f32>,
}

impl Grid {
    fn idx(&self, i: [usize; 3]) -> usize {
        (i[2] * self.n[1] + i[1]) * self.n[0] + i[0]
    }
    fn ijk(&self, c: usize) -> [usize; 3] {
        let (nx, ny) = (self.n[0], self.n[1]);
        [c % nx, (c / nx) % ny, c / (nx * ny)]
    }
    fn centre(&self, c: usize) -> V3 {
        let i = self.ijk(c);
        [0, 1, 2].map(|k| self.lo[k] + (i[k] as f64 + 0.5) * self.h)
    }
    fn cell_of(&self, p: V3) -> Option<usize> {
        let mut i = [0usize; 3];
        for k in 0..3 {
            let f = ((p[k] - self.lo[k]) / self.h).floor();
            if f < 0.0 || f >= self.n[k] as f64 {
                return None;
            }
            i[k] = f as usize;
        }
        Some(self.idx(i))
    }
    fn cells(&self) -> usize {
        self.n[0] * self.n[1] * self.n[2]
    }
    /// Mark every cell an `inside` test hits with `who`, sampling each cell finely enough
    /// that a solid thinner than the grid (a plate) is not missed.
    fn raster(&mut self, who: u16, (lo, hi): (V3, V3), inside: impl Fn(V3) -> bool) {
        let ext = sub(hi, lo);
        let m: [usize; 3] = [0, 1, 2].map(|k| {
            let s = (self.h / 2.0).min((ext[k] / 2.0).max(1e-4));
            ((self.h / s).ceil() as usize + 1).min(12)
        });
        let first = |k: usize| (((lo[k] - self.lo[k]) / self.h).floor().max(0.0)) as usize;
        let last = |k: usize| ((((hi[k] - self.lo[k]) / self.h).floor()) as isize).clamp(-1, self.n[k] as isize - 1);
        let (i0, j0, k0) = (first(0), first(1), first(2));
        let (i1, j1, k1) = (last(0), last(1), last(2));
        if i1 < 0 || j1 < 0 || k1 < 0 {
            return;
        }
        for kz in k0..=(k1 as usize) {
            for jy in j0..=(j1 as usize) {
                for ix in i0..=(i1 as usize) {
                    let c = self.idx([ix, jy, kz]);
                    if self.owner[c] != FREE {
                        continue;
                    }
                    let base = [self.lo[0] + ix as f64 * self.h, self.lo[1] + jy as f64 * self.h, self.lo[2] + kz as f64 * self.h];
                    'cell: for a in 0..m[0] {
                        for b in 0..m[1] {
                            for e in 0..m[2] {
                                let q = [
                                    base[0] + self.h * a as f64 / (m[0] - 1) as f64,
                                    base[1] + self.h * b as f64 / (m[1] - 1) as f64,
                                    base[2] + self.h * e as f64 / (m[2] - 1) as f64,
                                ];
                                if inside(q) {
                                    self.owner[c] = who;
                                    break 'cell;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// 1D squared distance transform (Felzenszwalb and Huttenlocher) of `f` into `out`.
fn edt_1d(f: &[f64], out: &mut [f64], v: &mut [usize], z: &mut [f64]) {
    let n = f.len();
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        let qf = q as f64;
        loop {
            let p = v[k] as f64;
            let s = ((f[q] + qf * qf) - (f[v[k]] + p * p)) / (2.0 * qf - 2.0 * p);
            if s <= z[k] {
                k -= 1;
                continue;
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f64::INFINITY;
            break;
        }
    }
    k = 0;
    for (q, o) in out.iter_mut().enumerate().take(n) {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let dq = q as f64 - v[k] as f64;
        *o = dq * dq + f[v[k]];
    }
}

const BIG: f64 = 1e10;

/// Exact Euclidean distance (in cells) from every cell to the nearest `blocked` one.
fn edt(n: [usize; 3], blocked: impl Fn(usize) -> bool) -> Vec<f64> {
    let total = n[0] * n[1] * n[2];
    let mut g: Vec<f64> = (0..total).map(|c| if blocked(c) { 0.0 } else { BIG }).collect();
    let longest = n[0].max(n[1]).max(n[2]);
    let (mut f, mut out, mut v, mut z) = (vec![0.0; longest], vec![0.0; longest], vec![0usize; longest], vec![0.0; longest + 1]);
    let strides = [1, n[0], n[0] * n[1]];
    for axis in 0..3 {
        let m = n[axis];
        let others: Vec<usize> = (0..3).filter(|&a| a != axis).collect();
        for b in 0..n[others[1]] {
            for a in 0..n[others[0]] {
                let start = a * strides[others[0]] + b * strides[others[1]];
                for i in 0..m {
                    f[i] = g[start + i * strides[axis]];
                }
                edt_1d(&f[..m], &mut out[..m], &mut v, &mut z);
                for i in 0..m {
                    g[start + i * strides[axis]] = out[i].min(BIG);
                }
            }
        }
    }
    g.into_iter().map(|s| s.sqrt()).collect()
}

/// The routing grid over the base at the published neck extension.
fn build_grid(d: &RobotDesign, lay: &[LayoutPart], holes: &[(V3, f64)]) -> Grid {
    let h = GRID_M;
    let r = d.base_radius;
    let lo = [-r, -r, layout::LOWER_DECK_BOTTOM_M];
    let n = [((2.0 * r) / h).ceil() as usize, ((2.0 * r) / h).ceil() as usize, ((d.base_height - lo[2]) / h).ceil() as usize];
    let mut g = Grid { lo, h, n, owner: vec![FREE; n[0] * n[1] * n[2]], dist: vec![], mount_dist: vec![] };
    for c in 0..g.cells() {
        let p = g.centre(c);
        if p[0].hypot(p[1]) > layout::shell_inner_radius(d, p[2]) {
            g.owner[c] = WALL;
        }
    }
    let (_, _, foot) = layout::neck_tubes(d);
    for (k, p) in lay.iter().enumerate() {
        if p.role == Role::Outside {
            continue;
        }
        let who = k as u16;
        if p.id.starts_with("wheel_") {
            if let Prim::CylY { d: dw, len: lw } = p.solid.prim {
                let s = Solid { prim: Prim::CylY { d: dw + 2.0 * WHEEL_KEEPOUT_M, len: lw + 2.0 * WHEEL_KEEPOUT_M }, ..p.solid };
                g.raster(who, s.aabb(), |q| s.contains(q));
                continue;
            }
        }
        if p.id == "neck_1" {
            // The telescope and its bore: the head's cables run up it on their own path.
            let top = d.base_height;
            let s = Solid::at(Prim::CylZ { d: 2.0 * (d.neck_radius + layout::CLEARANCE_M), h: top - foot }, [0.0, 0.0, (top + foot) / 2.0]);
            g.raster(who, s.aabb(), |q| s.contains(q));
            continue;
        }
        if p.body.starts_with("neck_") {
            continue;
        }
        let (alo, ahi) = p.solid.aabb();
        g.raster(who, (alo, ahi), |q| p.contains(q));
    }
    let deck = lay.iter().position(|p| p.id == DECK).map(|k| k as u16);
    for &(c, rad) in holes {
        for cell in 0..g.cells() {
            if Some(g.owner[cell]) == deck {
                let p = g.centre(cell);
                if (p[0] - c[0]).hypot(p[1] - c[1]) <= rad {
                    g.owner[cell] = FREE;
                }
            }
        }
    }
    let dist = edt(n, |c| g.owner[c] != FREE);
    g.dist = dist.iter().map(|&x| (x * h) as f32).collect();
    let mounts: Vec<u16> = MOUNTS.iter().filter_map(|m| lay.iter().position(|p| p.id == *m)).map(|k| k as u16).collect();
    let md = edt(n, |c| mounts.contains(&g.owner[c]));
    g.mount_dist = md.iter().map(|&x| (x * h) as f32).collect();
    g
}

// ----- A* ---------------------------------------------------------------------

#[derive(Copy, Clone, PartialEq)]
struct Node {
    f: f64,
    s: u32,
}
impl Eq for Node {}
impl Ord for Node {
    fn cmp(&self, o: &Self) -> Ordering {
        o.f.total_cmp(&self.f).then_with(|| o.s.cmp(&self.s))
    }
}
impl PartialOrd for Node {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

struct Search {
    g: Vec<f64>,
    from: Vec<u32>,
    /// Direction each cell was reached from (index into DIRS; 6 = the start).
    dir: Vec<u8>,
    stamp: Vec<u32>,
    gen: u32,
}

impl Search {
    fn new(cells: usize) -> Self {
        Search { g: vec![0.0; cells], from: vec![0; cells], dir: vec![6; cells], stamp: vec![0; cells], gen: 0 }
    }
}

/// Weight of the A* heuristic (Manhattan distance × grid step): below 1 for the
/// cheaper reused cells to stay findable, near 1 for speed [D].
const HEUR_W: f64 = 1.0;

/// What the router knows about the cables already laid.
struct Laid {
    /// Cross-section area of round cables already through each cell (m²).
    area: Vec<f32>,
    /// Grid steps an earlier cable takes (a cable that takes the same step joins its bundle).
    edges: BTreeSet<(usize, usize)>,
    /// Cells within NEAR_CELLS of an earlier cable's path: a cable runs in a bundle or clear of it,
    /// never alongside it a cell away (two bundles packed round centrelines one cell apart would cross).
    near: Vec<bool>,
}

/// How far (grid cells) a laid path keeps other paths off unless they join it [D].
const NEAR_CELLS: isize = 2;

impl Laid {
    fn new(cells: usize) -> Self {
        Laid { area: vec![0.0; cells], edges: BTreeSet::new(), near: vec![false; cells] }
    }
    fn lay(&mut self, grid: &Grid, path: &[usize], area: f64) {
        for &cell in path {
            self.area[cell] += area as f32;
            let i = grid.ijk(cell);
            for dz in -NEAR_CELLS..=NEAR_CELLS {
                for dy in -NEAR_CELLS..=NEAR_CELLS {
                    for dx in -NEAR_CELLS..=NEAR_CELLS {
                        let j = [i[0] as isize + dx, i[1] as isize + dy, i[2] as isize + dz];
                        if (0..3).all(|k| j[k] >= 0 && j[k] < grid.n[k] as isize) {
                            self.near[grid.idx([j[0] as usize, j[1] as usize, j[2] as usize])] = true;
                        }
                    }
                }
            }
        }
        for w in path.windows(2) {
            self.edges.insert((w[0].min(w[1]), w[0].max(w[1])));
        }
    }
}

struct Want {
    radius: f64,
    area: f64,
    solo: bool,
    /// Cost per cell of crossing the deck (first pass), None: impassable.
    deck_cost: Option<f64>,
    deck: Option<u16>,
    /// Cost of each turn: the cable's routing radius (a bend needs that much straight run).
    turn: f64,
    /// Direction (index into DIRS) the path leaves its start in and arrives at its goal in.
    start_dir: Option<usize>,
    /// Cells this cable may not enter: its own leads (a path reaches a lead from outside, never back along it).
    forbid: Vec<usize>,
    goal_dir: Option<usize>,
    /// The deck's grommet openings (centre, radius) and the deck's mid-plane z: a cable that bends
    /// tighter than a grommet is tall runs straight through its bore for its bend radius each side of
    /// the deck, so a turn into or out of the vertical there costs two turns more.
    openings: Vec<(V3, f64)>,
    deck_z: f64,
}

impl Want {
    /// Whether a turn between the vertical and the horizontal at `q` is within a bend radius of a
    /// grommet's bore (each side of the deck), for a cable whose bend radius is under the grommets'
    /// height (heyco-strg C): one that bends at a few cells' radius anyway leaves the bore by its
    /// own curve.
    fn at_grommet(&self, q: V3) -> bool {
        self.turn < layout::DECK_GROMMET_SIZES[0].height_m
            && (q[2] - self.deck_z).abs() < layout::UPPER_DECK_THICKNESS_M / 2.0 + self.turn
            && self.openings.iter().any(|(c, r)| (q[0] - c[0]).hypot(q[1] - c[1]) < r + self.turn)
    }
}

/// The grid direction nearest a unit vector, when it is that axis (within ~25°).
fn axis_dir(v: V3) -> Option<usize> {
    DIRS.iter().position(|d| dot(v, [d[0] as f64, d[1] as f64, d[2] as f64]) > 0.9)
}

const DIRS: [[isize; 3]; 6] = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]];

fn astar(grid: &Grid, laid: &Laid, want: &Want, start: usize, goal: usize, sr: &mut Search) -> Option<Vec<usize>> {
    sr.gen += 1;
    let gen = sr.gen;
    let h = grid.h;
    let need = want.radius + layout::CLEARANCE_M + h / 2.0;
    let gi = grid.ijk(goal);
    let heur = |c: usize| {
        let i = grid.ijk(c);
        let m: usize = (0..3).map(|k| i[k].abs_diff(gi[k])).sum();
        m as f64 * h * HEUR_W
    };
    let mult = |c: usize| -> Option<f64> {
        let o = grid.owner[c];
        let mut m = 1.0;
        if c != goal && c != start && want.forbid.contains(&c) {
            return None;
        }
        if o != FREE && c != goal && c != start {
            match (want.deck_cost, want.deck) {
                (Some(dc), Some(dk)) if o == dk => m = dc,
                _ => return None,
            }
        }
        let dist = grid.dist[c] as f64;
        let shared = laid.area[c] as f64;
        let bundle_need = if shared > 0.0 && !want.solo { ((shared + want.area) / (std::f64::consts::PI * 0.7)).sqrt() + layout::CLEARANCE_M + h / 2.0 } else { need };
        if o == FREE && dist < bundle_need.max(need) {
            m *= TIGHT;
        } else if (grid.mount_dist[c] as f64) > need + 2.0 * h {
            m *= FAR;
        }
        Some(m)
    };
    // Joining a bundle (taking a step an earlier cable takes) is cheaper; running next to one is not.
    let step = |from: usize, to: usize| -> f64 {
        if want.solo {
            return 1.0;
        }
        if laid.edges.contains(&(from.min(to), from.max(to))) {
            REUSE
        } else if laid.near[to] && to != goal && to != start {
            TIGHT
        } else {
            1.0
        }
    };
    // One state per cell; the turn cost reads the direction the cell was reached from.
    let mut open = BinaryHeap::new();
    sr.g[start] = 0.0;
    sr.stamp[start] = gen;
    sr.from[start] = u32::MAX;
    sr.dir[start] = want.start_dir.map(|d| d as u8).unwrap_or(6);
    open.push(Node { f: heur(start), s: start as u32 });
    while let Some(Node { s, f }) = open.pop() {
        let cell = s as usize;
        let gcur = sr.g[cell];
        if f > gcur + heur(cell) + 1e-12 {
            continue; // a stale entry: the cell was reached cheaper since
        }
        let dir = sr.dir[cell] as usize;
        if cell == goal {
            let mut out = vec![cell];
            let mut cur = cell;
            while sr.from[cur] != u32::MAX {
                cur = sr.from[cur] as usize;
                out.push(cur);
            }
            out.reverse();
            return Some(out);
        }
        let i = grid.ijk(cell);
        for (nd, dv) in DIRS.iter().enumerate() {
            let mut j = [0usize; 3];
            let mut ok = true;
            for k in 0..3 {
                let v = i[k] as isize + dv[k];
                if v < 0 || v >= grid.n[k] as isize {
                    ok = false;
                    break;
                }
                j[k] = v as usize;
            }
            if !ok {
                continue;
            }
            let nc = grid.idx(j);
            let Some(m) = mult(nc) else { continue };
            let m = m * step(cell, nc);
            let mut turn = if dir != 6 && dir != nd { want.turn } else { 0.0 };
            if turn > 0.0 && (dir >= 4) != (nd >= 4) && want.at_grommet(grid.centre(cell)) {
                turn += 2.0 * want.turn;
            }
            if nc == goal && want.goal_dir.is_some_and(|g| g != nd) {
                turn += want.turn;
            }
            let ng = gcur + h * m + turn;
            if sr.stamp[nc] != gen || ng < sr.g[nc] - 1e-12 {
                sr.stamp[nc] = gen;
                sr.g[nc] = ng;
                sr.from[nc] = s;
                sr.dir[nc] = nd as u8;
                open.push(Node { f: ng + heur(nc), s: nc as u32 });
            }
        }
    }
    None
}

// ----- inputs and outputs -----------------------------------------------------

/// A cable to route: its two ends (part, connector feature if the part's
/// record has it, plug) and its section.
#[derive(Clone, Debug)]
pub struct CableIn {
    pub id: String,
    pub ends: [EndIn; 2],
    pub section: CableSection,
    pub min_bend_m: f64,
    /// Azimuth (rad) to leave a band part at (the bumper's k-th edge), if fixed.
    pub azimuth: [Option<f64>; 2],
}

#[derive(Clone, Debug)]
pub struct EndIn {
    pub part: String,
    pub feature: Option<String>,
    pub plug: AsmPlug,
}

#[derive(Clone, Debug)]
pub struct CableOut {
    pub route: Vec<AsmWaypoint>,
    pub tightest_bend_m: f64,
    /// Where the tightest bend is: the nearer end (index into the cable's ends) and the
    /// distance from it along the cable (m); None where it is not measured on a laid line.
    pub bend_at: Option<(usize, f64)>,
    /// The tightest radius of the route as rounded, before the laying (m).
    pub routed_bend_m: f64,
    pub length_m: f64,
    /// Route length at the neck's full extension.
    pub length_full_m: f64,
    pub through_neck: bool,
}

#[derive(Clone, Debug)]
pub struct NeckRun {
    pub cables: Vec<String>,
    pub bundle_diameter_m: f64,
    pub bore_diameter_m: f64,
}

#[derive(Clone, Debug)]
pub struct Harness {
    pub cables: Vec<CableOut>,
    pub clips: Vec<AsmClip>,
    pub grommets: Vec<AsmGrommet>,
    pub findings: Vec<AssemblyFinding>,
    pub neck: NeckRun,
}

/// The radius each cable is routed and rounded at.
pub fn route_bend(c: &CableIn) -> f64 {
    c.min_bend_m.max(ROUTE_BEND_MIN_M)
}

/// Straight run out of a plug before the first bend: room for that bend to turn
/// past a right angle at the routing radius [D: 1.2 radii].
pub fn lead_len(c: &CableIn) -> f64 {
    1.2 * route_bend(c)
}

// ----- cable ends ---------------------------------------------------------------

#[derive(Clone, Debug)]
struct EndGeo {
    /// Plug back (the route's end point) and the lead's end, robot frame.
    s: V3,
    s2: V3,
    /// Outward direction of the lead (away from the part).
    n: V3,
    /// The face's long axis the ends on it are spread along: a flat cable's width there (the
    /// connector's length).
    w: V3,
    head: bool,
    /// The enclosure the end's part sits inside and the lead leaves through (a BMS in its pack's
    /// box): its id and the distance from the plug back to the enclosure's outer face along `n`
    /// (through a gland: along the run to the gland's outer end).
    wall: Option<(String, f64)>,
    /// Through a cable gland in the enclosure's wall (layout::PACK_GLANDS): the run's points from
    /// the plug back, a straight run up to the wall, the hole on the wall's inner face and the
    /// gland's outer end (the lead goes on from there along `n`).
    via: Option<[V3; 3]>,
}

/// The id the router gives every pack's cable gland body (layout::PACK_GLANDS).
pub const PACK_GLAND: &str = "pack_gland";
/// The id the router gives every deck grommet's body (its TPE round the bore), and its ring
/// in the deck's hole (where a cable through it is held in the bore).
pub const GROMMET: &str = "grommet";
pub const GROMMET_BORE: &str = "grommet_bore";

/// A cable's own grommets as touch-check exceptions (id, centre, reach): it lies against the head
/// and the barrel of each grommet it passes, within the head's radius and its own of the centre.
fn grommet_own(holes: &[DeckHole], carries: &[&'static layout::Grommet], through: &[BTreeSet<usize>], ci: usize, r: f64) -> Vec<(String, V3, f64)> {
    holes
        .iter()
        .zip(carries)
        .zip(through)
        .filter(|(_, m)| m.contains(&ci))
        .map(|((h, g), _)| (GROMMET.to_string(), h.c, g.head_m / 2.0 + r + 0.005))
        .collect()
}

/// Each pack's cable glands' bodies outside its end wall (a hexagon's corners round), as solids
/// the router keeps the other cables clear of.
fn gland_solids(lay: &[LayoutPart]) -> Vec<LayoutPart> {
    lay.iter()
        .filter(|p| p.id.starts_with("battery_"))
        .flat_map(|p| layout::pack_gland_places(&p.solid))
        .map(|(_, c, n)| {
            let across = layout::PACK_GLAND_AF_M / (std::f64::consts::PI / 6.0).cos();
            LayoutPart {
                id: PACK_GLAND,
                label: "Cable gland (HUMMEL HSK-K M20) on a pack's end wall",
                body: "base".into(),
                solid: Solid { prim: Prim::CylZ { d: across, h: layout::PACK_GLAND_HEIGHT_M }, pos: add(c, mul(n, layout::PACK_GLAND_HEIGHT_M / 2.0)), rpy: [0.0, n[0] * std::f64::consts::FRAC_PI_2, 0.0] },
                cutouts: vec![],
                role: Role::Inside,
                nests: &[],
                source: "hummel-cg-2025: HSK-K M20 × 1.5, H 28 mm, 27 mm across flats (p.11)".into(),
            }
        })
        .collect()
}

/// The enclosure a part sits inside (a pack's BMS in its box): the layout part it nests with
/// whose envelope holds its whole envelope.
fn enclosure_of<'a>(lay: &'a [LayoutPart], id: &str) -> Option<&'a LayoutPart> {
    let p = lay.iter().find(|p| p.id == id)?;
    let (lo, hi) = p.solid.aabb();
    lay.iter().find(|e| {
        let (elo, ehi) = e.solid.aabb();
        e.id != id && (e.nests.contains(&id) || p.nests.contains(&e.id)) && (0..3).all(|k| lo[k] >= elo[k] && hi[k] <= ehi[k])
    })
}

/// A cable whose two ends are inside one enclosure (a pack's cells and the BMS on them): the
/// enclosure's own wiring, not laid in the harness.
fn internal(lay: &[LayoutPart], c: &CableIn) -> bool {
    let (a, b) = (c.ends[0].part.as_str(), c.ends[1].part.as_str());
    let (ea, eb) = (enclosure_of(lay, a).map(|e| e.id), enclosure_of(lay, b).map(|e| e.id));
    ea == Some(b) || eb == Some(a) || (ea.is_some() && ea == eb)
}

/// The run of a pack's own cable (cells to the BMS on them) inside its enclosure: from the cell
/// block's end face at the top cell's axis, out past the block by a bend's room (within the
/// enclosure's inside), up beside it and into the BMS's end face [D: the cells' terminal end;
/// molicel-p42a cells lie along the enclosure's length]. On the end away from where the board's
/// other cables leave through the enclosure's wall (`exit_x`: the summed x of their leads'
/// directions, for a board), else toward the robot's axis.
fn pack_wiring(lay: &[LayoutPart], c: &CableIn, exit_x: impl Fn(&str) -> Option<f64>) -> Vec<V3> {
    let find = |id: &str| lay.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("harness: no layout part {id}"));
    let (a, b) = (find(&c.ends[0].part), find(&c.ends[1].part));
    // The enclosure and the board inside it, whichever end is which.
    let (pack, board, board_first) = match (enclosure_of(lay, a.id), enclosure_of(lay, b.id)) {
        (Some(e), _) if e.id == b.id => (b, a, true),
        (_, Some(e)) if e.id == a.id => (a, b, false),
        _ => panic!("harness: {} is not between a pack and the board in it", c.id),
    };
    let cells = layout::pack_cells(&pack.solid);
    let Prim::Box(cb) = cells.prim else { unreachable!("the cell block is a box") };
    let (blo, bhi) = board.solid.aabb();
    let s = match exit_x(board.id) {
        Some(x) => -x.signum(),
        None if pack.solid.pos[0] > 0.0 => -1.0,
        None => 1.0,
    };
    let room = layout::PACK_INSIDE_M[0] / 2.0 - cb[0] / 2.0 - layout::CLEARANCE_M;
    let out = (route_bend(c) + 0.002).min(room);
    let x_cells = cells.pos[0] + s * cb[0] / 2.0;
    let z_cell = cells.pos[2] + cb[2] / 2.0 - layout::CELL_DIAMETER_M / 2.0;
    let x_board = if s > 0.0 { bhi[0] } else { blo[0] };
    let z_board = (blo[2] + bhi[2]) / 2.0;
    let mut pts = vec![[x_cells, cells.pos[1], z_cell], [x_cells + s * out, cells.pos[1], z_cell], [x_cells + s * out, board.solid.pos[1], z_board], [x_board, board.solid.pos[1], z_board]];
    if board_first {
        pts.reverse();
    }
    pts
}

/// Where a cable is meant to be inside or against a part: each end's part within the plug, a bend
/// and 5 mm of its plug back; and the enclosure an end's lead leaves through, up to the lead's
/// crossing of its outer face, a tube radius `r` and 5 mm past it (the drilled entry). Each is
/// (part id, the plug back, the distance from it).
fn own_parts(c: &CableIn, ends: &[EndGeo; 2], r: f64) -> Vec<(String, V3, f64)> {
    let mut v: Vec<(String, V3, f64)> = (0..2).map(|s| (c.ends[s].part.clone(), ends[s].s, c.ends[s].plug.size_m[0] + route_bend(c) + 0.005)).collect();
    for e in ends {
        if let Some((id, dist)) = &e.wall {
            v.push((id.clone(), e.s, dist + r + 0.005));
            // Through a gland the cable runs inside the gland's body too.
            if e.via.is_some() {
                v.push((PACK_GLAND.to_string(), e.s, dist + r + 0.005));
            }
        }
    }
    v
}

/// The cable entries the harness needs in its enclosures' walls (a pack's box, where its BMS's
/// cables leave): per enclosure and wall, each cable's crossing of the outer face and its Ø. A
/// cable through one of the pack's glands (layout::PACK_GLANDS, a hole that seals it, in a wall
/// the gland's thread takes) has its entry; any other is published, open until its record has one.
fn enclosure_entries(lay: &[LayoutPart], parts: &[AsmPart], cables: &[CableIn], ends: &[[EndGeo; 2]], radius: &[f64]) -> Vec<AssemblyFinding> {
    let mut by_wall: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    let wall_ok = layout::gland_takes_wall(layout::PACK_WALL_M);
    for (ci, c) in cables.iter().enumerate() {
        for e in &ends[ci] {
            let Some((id, dist)) = &e.wall else { continue };
            if e.via.is_some() && wall_ok {
                continue;
            }
            let k = (0..3).max_by(|a, b| e.n[*a].abs().total_cmp(&e.n[*b].abs())).unwrap();
            let face = match (k, e.n[k] > 0.0) {
                (2, true) => "top (lid)".to_string(),
                (2, false) => "bottom".to_string(),
                (k, s) => format!("{}{} side", if s { "+" } else { "−" }, ["x", "y", "z"][k]),
            };
            let at = add(e.s, mul(e.n, *dist));
            let why = match (e.via.is_some(), lay.iter().find(|p| p.id == *id).is_some_and(|p| !layout::pack_gland_places(&p.solid).is_empty())) {
                (true, _) => format!(" (its gland's {:.0} mm thread does not take the wall and the {:.0} mm locknut)", layout::PACK_GLAND_THREAD_M * 1e3, layout::PACK_GLAND_NUT_M * 1e3),
                (false, true) => " (no free hole of the pack's glands seals it)".to_string(),
                (false, false) => String::new(),
            };
            by_wall.entry((id.clone(), face)).or_default().push(format!("{} Ø{:.1} mm at ({:.0}, {:.0}, {:.0}) mm{why}", c.id, 2000.0 * radius[ci], at[0] * 1e3, at[1] * 1e3, at[2] * 1e3));
        }
    }
    by_wall
        .into_iter()
        .map(|((id, face), list)| {
            let label = lay.iter().find(|p| p.id == id).map(|p| p.label).unwrap_or(id.as_str());
            let wall = parts.iter().find(|p| p.id == id).and_then(|p| p.dims.iter().find(|x| x.quantity == "wall")).map(|x| x.value_mm);
            let how = "how the entry is made (a hole with its fitting, or printed in) is not chosen yet";
            let fitting = match wall {
                Some(w) => format!("its wall is {w:.1} mm, and {how} (Heyco STRG is rated to {:.1} mm panels) [D]", layout::GROMMET_PANEL_M[1] * 1e3),
                None => format!("{how} [D]"),
            };
            AssemblyFinding {
                id: format!("harness-entries-{id}"),
                severity: FindingSeverity::Open,
                text: format!("The {label} needs a cable entry for {} cable(s) leaving through its {face}, not yet in its record: {}; {fitting}.", list.len(), list.join("; ")),
                parts: vec![id],
            }
        })
        .collect()
}

/// A hole in the upper deck the harness passes: its centre, the grommet it is placed for, the
/// grommet the deck's record cuts it for (layout::DECK_GROMMETS_M; None: not in the record), and
/// the record's hole it stands in for when that one's head has no room.
#[derive(Clone, Debug)]
struct DeckHole {
    c: V3,
    g: &'static layout::Grommet,
    record: Option<&'static layout::Grommet>,
    replaces: Option<[f64; 2]>,
}

/// The deck in `lay` without the record's holes at `at` (their grommets' heads have no room, or a
/// hole moves): the router routes as if they were not cut.
fn fill_deck_holes(lay: &mut [LayoutPart], at: &[[f64; 2]]) {
    if let Some(deck) = lay.iter_mut().find(|p| p.id == DECK) {
        deck.cutouts.retain(|s| !(matches!(s.prim, Prim::CylZ { .. }) && at.iter().any(|c| (s.pos[0] - c[0]).hypot(s.pos[1] - c[1]) < 0.001)));
    }
}

/// A grommet's head on the deck as a cut-out of the head's diameter: a solid band (no bore), so
/// layout::grommet_blocked, which takes a cylindrical cut-out at its candidate for the candidate's
/// own hole, never takes a neighbour's head for it.
fn head_disc(deck: &LayoutPart, c: [f64; 2], g: &layout::Grommet) -> Solid {
    Solid::at(Prim::Band { d_out: g.head_m, d_in: 0.0, h: layout::UPPER_DECK_THICKNESS_M + 0.002 }, [c[0], c[1], deck.solid.pos[2]])
}

/// Take the head drawn at `c` off the deck (its hole moves or grows).
fn lift_head(heads: &mut [LayoutPart], c: [f64; 2]) {
    if let Some(deck) = heads.iter_mut().find(|p| p.id == DECK) {
        deck.cutouts.retain(|s| !(matches!(s.prim, Prim::Band { d_in, .. } if d_in == 0.0) && (s.pos[0] - c[0]).hypot(s.pos[1] - c[1]) < 0.001));
    }
}

/// `lay` with each of `holes` drawn as its grommet's head on the deck, so a grommet placed next to
/// them (layout::grommet_blocked keeps a head on deck material) keeps its head off theirs.
fn deck_with_heads(lay: &[LayoutPart], holes: &[([f64; 2], &layout::Grommet)]) -> Vec<LayoutPart> {
    let mut v = lay.to_vec();
    fill_deck_holes(&mut v, &holes.iter().map(|h| h.0).collect::<Vec<_>>());
    if let Some(deck) = v.iter_mut().find(|p| p.id == DECK) {
        for (c, g) in holes {
            let disc = head_disc(deck, *c, g);
            deck.cutouts.push(disc);
        }
    }
    v
}

/// Place a grommet `g` at `c` or, where its head has no room, at the nearest centre where it has
/// (layout::nearest_clear_grommet), to the mm where that stays clear; its head is then drawn on
/// `heads` for the next. None: no room within the search.
fn place_grommet(heads: &mut [LayoutPart], c: [f64; 2], g: &'static layout::Grommet) -> Option<[f64; 2]> {
    let at = if layout::grommet_blocked(heads, c, g).is_none() { c } else { layout::nearest_clear_grommet(heads, c, g)? };
    let mm = [(at[0] * 1e3).round() / 1e3, (at[1] * 1e3).round() / 1e3];
    let at = if layout::grommet_blocked(heads, mm, g).is_none() { mm } else { at };
    if let Some(deck) = heads.iter_mut().find(|p| p.id == DECK) {
        let disc = head_disc(deck, at, g);
        deck.cutouts.push(disc);
    }
    Some(at)
}

/// The grommet a bundle of `members` needs (layout::grommet_for: its bundle, as the deck hole's
/// record rounds it, and the largest of their pre-terminated plugs pulled through), or the largest
/// size and false when none takes it.
fn grommet_needed(cables: &[CableIn], members: &BTreeSet<usize>) -> (&'static layout::Grommet, bool) {
    let radius = |i: usize| section_radius(&cables[i].section);
    let mut m: Vec<usize> = members.iter().copied().collect();
    m.sort_by(|&a, &b| radius(b).total_cmp(&radius(a)).then(cables[a].id.cmp(&cables[b].id)));
    let rr = if m.is_empty() { 0.0 } else { pack(&m.iter().map(|&i| radius(i)).collect::<Vec<_>>()).1 };
    let hole = (2.0 * (rr + GROMMET_WALL_M + layout::CLEARANCE_M) * 1e4).round() / 1e4;
    let bundle = hole - 2.0 * (GROMMET_WALL_M + layout::CLEARANCE_M);
    let plug = m
        .iter()
        .map(|&i| &cables[i])
        .filter(|c| !c.ends.iter().any(|e| e.plug.after_routing))
        .map(|c| c.ends.iter().map(|e| e.plug.size_m[1].hypot(e.plug.size_m[2])).fold(f64::INFINITY, f64::min))
        .fold(0.0, f64::max);
    match layout::grommet_for(bundle, plug) {
        Some(g) => (g, true),
        None => (&layout::DECK_GROMMET_SIZES[layout::DECK_GROMMET_SIZES.len() - 1], false),
    }
}

/// The cables each deck hole carries: a path crosses the deck where two consecutive cells lie on
/// either side of its mid-plane, at the hole nearest that crossing.
fn members_through(grid: &Grid, paths: &[Option<Vec<usize>>], holes: &[V3], deck_z: f64, deck_r: f64) -> Vec<BTreeSet<usize>> {
    let mut through: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); holes.len()];
    for (ci, p) in paths.iter().enumerate() {
        let Some(p) = p else { continue };
        for w in p.windows(2) {
            let (a, b) = (grid.centre(w[0]), grid.centre(w[1]));
            if (a[2] - deck_z) * (b[2] - deck_z) >= 0.0 || a[0].hypot(a[1]) > deck_r {
                continue;
            }
            if let Some((k, _)) = holes.iter().enumerate().map(|(k, h)| (k, (h[0] - a[0]).hypot(h[1] - a[1]))).min_by(|x, y| x.1.total_cmp(&y.1)) {
                through[k].insert(ci);
            }
        }
    }
    through
}

/// Half the extent of an axis-aligned box part along the robot-frame unit vector `n`.
fn half_extent(p: &AsmPart, n: V3) -> f64 {
    (0..3).map(|k| dot(n, crate::assembly::rotate(p.rpy_rad, axis_vec(k, 1.0))).abs() * p.size_m[k] / 2.0).sum()
}

/// The grid cells a lead runs through, from the part's face to (not including) its end's cell.
fn lead_cells(grid: &Grid, e: &EndGeo, plug_len: f64) -> Vec<usize> {
    // Through a gland the lead starts at the gland's outer end.
    let face = e.via.map(|v| v[2]).unwrap_or_else(|| sub(e.s, mul(e.n, plug_len)));
    let end = grid.cell_of(e.s2);
    let l = len(sub(e.s2, face));
    let steps = (l / (grid.h / 2.0)).ceil().max(1.0) as usize;
    let mut v: Vec<usize> = (0..steps).filter_map(|k| grid.cell_of(add(face, mul(sub(e.s2, face), k as f64 / steps as f64)))).filter(|c| Some(*c) != end).collect();
    v.dedup();
    v
}

fn part_world(p: &AsmPart, local: V3) -> V3 {
    add(p.pos_m, crate::assembly::rotate(p.rpy_rad, local))
}

/// The connector feature a cable end names on its part: the feature with that id a cable can end
/// on (a cut-out may share a connector's id, as the room node's cable entry does).
fn end_feature<'a>(p: &'a AsmPart, fid: &str) -> &'a AsmFeature {
    p.features.iter().find(|f| f.id == fid && crate::assembly::mates(f)).unwrap_or_else(|| panic!("harness: {} has no connector {fid}", p.id))
}

/// The side a cable leaves a connector feature by: (axis, sign) in the part frame, the feature's
/// mating axis (`mate`, set by the export's one rule, vigil-hw `assembly::mate`). A connector
/// without one, or with one off the part's axes, is an error.
fn feature_face(p: &AsmPart, f: &AsmFeature) -> (usize, f64) {
    let m = f.mate.unwrap_or_else(|| panic!("harness: {}.{} has no mating axis", p.id, f.id));
    match (0..3).filter(|&k| m[k] != 0.0).collect::<Vec<_>>()[..] {
        [k] if m[k].abs() == 1.0 => (k, m[k]),
        _ => panic!("harness: {}.{}: mating axis {m:?} is not along a part axis", p.id, f.id),
    }
}

fn axis_vec(k: usize, s: f64) -> V3 {
    let mut v = [0.0; 3];
    v[k] = s;
    v
}

/// The envelope face (axis, sign) of `p` whose lead of length `lead` has the most clearance:
/// the share of the lead in free cells plus the clearance at its end, preferring the face toward
/// the robot's axis, then the top. A lead into a neighbour scores low but is never excluded (the
/// clearance check reports what it touches). Each face's lead starts where `origin` puts it for
/// that face's outward direction (None: the face is not allowed); `face_centre` for a part's own
/// faces. None: no face is allowed.
fn best_face(grid: &Grid, p: &AsmPart, lead: f64, origin: impl Fn(usize, f64, V3) -> Option<V3>) -> Option<(usize, f64)> {
    let toward = unit([-p.pos_m[0], -p.pos_m[1], 0.0]);
    let mut best: Option<(f64, usize, f64)> = None;
    for k in 0..3 {
        for s in [1.0, -1.0] {
            let n = crate::assembly::rotate(p.rpy_rad, axis_vec(k, s));
            let Some(e) = origin(k, s, n) else { continue };
            let samples = 8;
            let free = (1..=samples)
                .filter(|&j| {
                    let q = add(e, mul(n, lead * j as f64 / samples as f64));
                    grid.cell_of(q).is_some_and(|c| grid.owner[c] == FREE)
                })
                .count() as f64
                / samples as f64;
            let clear = grid.cell_of(add(e, mul(n, lead))).filter(|&c| grid.owner[c] == FREE).map(|c| (grid.dist[c] as f64).min(0.02)).unwrap_or(0.0);
            let pref = if n[2].abs() < 0.5 { 0.004 * dot(n, toward).max(0.0) + 0.002 } else if n[2] > 0.5 { 0.001 } else { 0.0 };
            let score = free + clear + pref;
            if best.is_none_or(|b| score > b.0 + 1e-12) {
                best = Some((score, k, s));
            }
        }
    }
    best.map(|b| (b.1, b.2))
}

/// The centre of `p`'s envelope face (axis `k`, sign `s`): where a part's own lead starts.
fn face_centre(p: &AsmPart, k: usize, s: f64) -> V3 {
    part_world(p, axis_vec(k, s * p.size_m[k] / 2.0))
}

/// Where the straight run from part `p`'s face toward `n` meets its enclosure's outer face (the
/// enclosure as an assembly part `ep` and as a layout part `en`), when that run stays in the
/// enclosure's material: a lead through the enclosure's own opening (a seat, a bore, a window)
/// would leave by a way that is something else's (None).
fn exit_through_material(p: &AsmPart, ep: &AsmPart, en: &LayoutPart, n: V3) -> Option<V3> {
    let start = add(p.pos_m, mul(n, half_extent(p, n)));
    let dist = dot(sub(add(ep.pos_m, mul(n, half_extent(ep, n))), start), n);
    let steps = (dist / 0.001).ceil().max(1.0) as usize;
    let clear = dist > 0.0 && (0..=steps).all(|j| !en.cutouts.iter().any(|c| c.contains(add(start, mul(n, dist * j as f64 / steps as f64)))));
    clear.then(|| add(start, mul(n, dist)))
}

/// Resolve every cable end to its plug back and lead end. Ends without a
/// connector feature leave from the envelope face whose lead end has the most
/// clearance (preferring the face toward the robot's axis, then the top);
/// several ends on one face or connector are spread along it by plug widths.
/// An end on a part inside an enclosure (a pack's BMS in its box) leaves by the enclosure's
/// best face: the lead runs straight from the part through the enclosure's wall (where the
/// enclosure is drilled for it) and on past it. `inside` marks the enclosures' own cables, which
/// take no place on a face.
fn resolve_ends(d: &RobotDesign, grid: &Grid, lay: &[LayoutPart], parts: &[AsmPart], cables: &[CableIn], inside: &[bool]) -> Vec<[EndGeo; 2]> {
    let find = |id: &str| parts.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("harness: no part {id}"));
    // First choose each featureless end's face, then spread ends sharing a face or feature.
    struct Pick {
        e: V3,
        n: V3,
        t: V3,
        span: f64,
        key: String,
    }
    let mut picks: Vec<[Option<Pick>; 2]> = Vec::new();
    // Per end: the enclosure the lead leaves through, and a point on its outer face there.
    let mut walls: Vec<[Option<(String, V3)>; 2]> = Vec::new();
    for c in cables {
        let mut pair: [Option<Pick>; 2] = [None, None];
        let mut wall: [Option<(String, V3)>; 2] = [None, None];
        for side in 0..2 {
            let end = &c.ends[side];
            let p = find(&end.part);
            if p.id == "head" {
                continue;
            }
            let other = find(&c.ends[1 - side].part);
            let lead = end.plug.size_m[0] + lead_len(c);
            // The enclosure this end's part sits in, when the cable leaves it (the other end is outside).
            let enc = enclosure_of(lay, &end.part).filter(|e| e.id != other.id && enclosure_of(lay, &other.id).map(|x| x.id) != Some(e.id));
            let pick = if let (Some(en), None) = (enc, &end.feature) {
                // The enclosure's best face whose run from the part stays in its material (not
                // through its own openings), its lead scored from where that run leaves the
                // enclosure; the part's own face toward it, where the lead starts.
                let ep = find(en.id);
                // A pack leaves by its glands' wall (layout::PACK_GLANDS); another enclosure by its best face.
                let gland_face = layout::pack_gland_places(&en.solid).first().map(|&(_, _, gn)| {
                    let k = (0..3).max_by(|a, b| gn[*a].abs().total_cmp(&gn[*b].abs())).unwrap();
                    (k, gn[k].signum())
                });
                let (k, s) = gland_face.or_else(|| best_face(grid, ep, lead, |_, _, n| exit_through_material(p, ep, en, n)))
                    .unwrap_or_else(|| panic!("harness: {} has no way out of {} but through its openings", p.id, en.id));
                let n = crate::assembly::rotate(ep.rpy_rad, axis_vec(k, s));
                let toward = |a: &(usize, f64)| dot(crate::assembly::rotate(p.rpy_rad, axis_vec(a.0, a.1)), n);
                let (kp, sp) = (0..3).flat_map(|a| [(a, 1.0), (a, -1.0)]).max_by(|a, b| toward(a).total_cmp(&toward(b))).unwrap();
                let e = part_world(p, axis_vec(kp, sp * p.size_m[kp] / 2.0));
                let (tk, span) = (0..3).filter(|&a| a != kp).map(|a| (a, p.size_m[a])).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
                let t = crate::assembly::rotate(p.rpy_rad, axis_vec(tk, 1.0));
                Pick { e, n, t, span, key: format!("{}:face{kp}{sp}", p.id) }
            } else if let Some(fid) = &end.feature {
                let f = end_feature(p, fid);
                let (k, s) = feature_face(p, f);
                let mut e_local = f.pos_m;
                e_local[k] += s * f.size_m[k] / 2.0;
                let n = crate::assembly::rotate(p.rpy_rad, axis_vec(k, s));
                let (tk, span) = (0..3).filter(|&a| a != k).map(|a| (a, f.size_m[a])).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
                let t = crate::assembly::rotate(p.rpy_rad, axis_vec(tk, 1.0));
                Pick { e: part_world(p, e_local), n, t, span, key: format!("{}:{fid}", p.id) }
            } else if p.shape == AsmShape::Band {
                let outer = p.size_m[0] / 2.0;
                let a = c.azimuth[side].unwrap_or_else(|| other.pos_m[1].atan2(other.pos_m[0]));
                let radial = [a.cos(), a.sin(), 0.0];
                let (r, n) = if outer > 0.1 {
                    // A shell band or the ring: leave inward, just inside its inner face.
                    let inner = (p.id == "bumper").then(|| layout::skirt_outer_radius(d) - d.shell_thickness).unwrap_or(outer - band_wall(p));
                    (inner - 0.002, mul(radial, -1.0))
                } else {
                    (outer + 0.001, radial)
                };
                let z = if p.id.starts_with("neck_") { layout::UPPER_DECK_Z_M + layout::UPPER_DECK_THICKNESS_M + 0.025 } else { p.pos_m[2] };
                let tangent = [-a.sin(), a.cos(), 0.0];
                Pick { e: [r * a.cos(), r * a.sin(), z], n, t: tangent, span: 0.03, key: format!("{}:{:.3}", p.id, a) }
            } else {
                let (k, s) = best_face(grid, p, lead, |k, s, _| Some(face_centre(p, k, s))).expect("a part has six faces");
                let n = crate::assembly::rotate(p.rpy_rad, axis_vec(k, s));
                let e = part_world(p, axis_vec(k, s * p.size_m[k] / 2.0));
                let (tk, span) = (0..3).filter(|&a| a != k).map(|a| (a, p.size_m[a])).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
                let t = crate::assembly::rotate(p.rpy_rad, axis_vec(tk, 1.0));
                Pick { e, n, t, span, key: format!("{}:face{k}{s}", p.id) }
            };
            wall[side] = enc.map(|en| {
                let ep = find(en.id);
                (en.id.to_string(), add(ep.pos_m, mul(pick.n, half_extent(ep, pick.n))))
            });
            pair[side] = Some(pick);
        }
        picks.push(pair);
        walls.push(wall);
    }
    // Spread ends that share a face or connector along it (an enclosure's own cables take no place).
    let mut groups: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    for (ci, pair) in picks.iter().enumerate().filter(|(ci, _)| !inside[*ci]) {
        for (side, p) in pair.iter().enumerate() {
            if let Some(p) = p {
                groups.entry(p.key.clone()).or_default().push((ci, side));
            }
        }
    }
    let mut shift: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    for members in groups.values() {
        let widths: Vec<f64> = members.iter().map(|&(ci, side)| cables[ci].ends[side].plug.size_m[1] + 0.001).collect();
        let total: f64 = widths.iter().sum();
        let span = picks[members[0].0][members[0].1].as_ref().unwrap().span;
        let scale = if total > span && span > 0.0 { span / total } else { 1.0 };
        let mut x = -total * scale / 2.0;
        for (m, w) in members.iter().zip(&widths) {
            shift.insert(*m, x + w * scale / 2.0);
            x += w * scale;
        }
    }
    // Each end's plug back: its place on the face, the plug's length out.
    let plug_backs: Vec<[Option<V3>; 2]> = cables
        .iter()
        .enumerate()
        .map(|(ci, c)| [0, 1].map(|side| picks[ci][side].as_ref().map(|p| add(add(p.e, mul(p.t, shift.get(&(ci, side)).copied().unwrap_or(0.0))), mul(p.n, c.ends[side].plug.size_m[0])))))
        .collect();
    let holes = gland_holes(lay, cables, &walls, inside, &plug_backs);
    cables
        .iter()
        .enumerate()
        .map(|(ci, c)| {
            [0, 1].map(|side| match &picks[ci][side] {
                None => EndGeo { s: [0.0; 3], s2: [0.0; 3], n: [0.0, 0.0, -1.0], w: [1.0, 0.0, 0.0], head: true, wall: None, via: None },
                Some(p) => {
                    let s = plug_backs[ci][side].expect("a picked end has a plug back");
                    if let Some(&(hole, n)) = holes.get(&(ci, side)) {
                        // Through its gland: from the plug back to a straight run square to the wall (a
                        // lead's length), through the hole and the gland, then the lead.
                        let inner = sub(hole, mul(n, layout::PACK_WALL_M));
                        let q = sub(inner, mul(n, lead_len(c)));
                        let out = add(hole, mul(n, layout::PACK_GLAND_HEIGHT_M));
                        let run = len(sub(q, s)) + len(sub(inner, q)) + len(sub(out, inner));
                        let id = walls[ci][side].as_ref().map(|w| w.0.clone()).expect("a gland's end leaves an enclosure");
                        return EndGeo { s, s2: add(out, mul(n, lead_len(c))), n, w: p.t, head: false, wall: Some((id, run)), via: Some([q, inner, out]) };
                    }
                    // Through an enclosure's wall the lead runs on to its outer face, then its own length.
                    let wall = walls[ci][side].as_ref().map(|(id, face)| (id.clone(), dot(sub(*face, s), p.n).max(0.0)));
                    let s2 = add(s, mul(p.n, wall.as_ref().map_or(0.0, |w| w.1) + lead_len(c)));
                    EndGeo { s, s2, n: p.n, w: p.t, head: false, wall, via: None }
                }
            })
        })
        .collect()
}

/// The gland hole each cable leaving a pack takes (layout::PACK_GLANDS): the largest cables first,
/// each the smallest free hole that seals it (layout::gland_hole_takes), in the glands' order on a
/// tie; then, among a gland's holes of one size, the cables in the order of their plug backs across
/// the wall, so their runs to the gland do not cross. Each as (cable, end) → (the hole's centre on
/// the wall's outer face, the wall's outward normal); a cable no hole seals has none
/// (enclosure_entries publishes it).
fn gland_holes(lay: &[LayoutPart], cables: &[CableIn], walls: &[[Option<(String, V3)>; 2]], inside: &[bool], plug_backs: &[[Option<V3>; 2]]) -> BTreeMap<(usize, usize), (V3, V3)> {
    let mut by_enclosure: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    for (ci, w) in walls.iter().enumerate().filter(|(ci, _)| !inside[*ci]) {
        for (side, x) in w.iter().enumerate() {
            if let Some((id, _)) = x {
                by_enclosure.entry(id.clone()).or_default().push((ci, side));
            }
        }
    }
    let dia = |ci: usize| 2.0 * section_radius(&cables[ci].section);
    let mut out = BTreeMap::new();
    for (id, mut members) in by_enclosure {
        let Some(en) = lay.iter().find(|p| p.id == id) else { continue };
        // (hole Ø, centre on the outer face, normal, the gland it is in, its offset across the wall)
        let mut holes: Vec<(f64, V3, V3, usize, f64)> = Vec::new();
        let mut across = [0.0, 1.0, 0.0];
        for (gi, (g, c, n)) in layout::pack_gland_places(&en.solid).into_iter().enumerate() {
            across = if n[0].abs() > 0.5 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
            for (&h, o) in g.holes_m.iter().zip(layout::gland_hole_offsets(g.holes_m)) {
                holes.push((h, add(c, add(mul(across, o[0]), [0.0, 0.0, o[1]])), n, gi, o[0]));
            }
        }
        members.sort_by(|a, b| dia(b.0).total_cmp(&dia(a.0)).then(cables[a.0].id.cmp(&cables[b.0].id)));
        let mut taken: Vec<Option<(usize, usize)>> = vec![None; holes.len()];
        for m in members {
            let free = holes.iter().enumerate().filter(|(k, h)| taken[*k].is_none() && layout::gland_hole_takes(h.0, dia(m.0))).min_by(|a, b| a.1 .0.total_cmp(&b.1 .0).then(a.0.cmp(&b.0)));
            if let Some((k, _)) = free {
                taken[k] = Some(m);
            }
        }
        // Within each gland and hole size: the cables across the wall in their plug backs' order.
        let mut sets: BTreeMap<(usize, i64), Vec<usize>> = BTreeMap::new();
        for (k, h) in holes.iter().enumerate().filter(|(k, _)| taken[*k].is_some()) {
            sets.entry((h.3, (h.0 * 1e6).round() as i64)).or_default().push(k);
        }
        for ks in sets.values() {
            let mut by_hole = ks.clone();
            by_hole.sort_by(|&a, &b| holes[a].4.total_cmp(&holes[b].4).then(a.cmp(&b)));
            let mut by_plug: Vec<(usize, usize)> = ks.iter().filter_map(|&k| taken[k]).collect();
            let at = |m: &(usize, usize)| plug_backs[m.0][m.1].map_or(0.0, |s| dot(s, across));
            by_plug.sort_by(|a, b| at(a).total_cmp(&at(b)).then(a.cmp(b)));
            for (&k, m) in by_hole.iter().zip(by_plug) {
                out.insert(m, (holes[k].1, holes[k].2));
            }
        }
    }
    out
}

fn band_wall(p: &AsmPart) -> f64 {
    p.dims.iter().find(|x| x.quantity == "wall").map(|x| x.value_mm / 1000.0).unwrap_or(0.006)
}

// ----- polylines ------------------------------------------------------------------

/// Round every corner of `pts` at radius `r`, less where the legs are too short: a
/// leg is shared between its two corners in proportion to what each needs (a nearly
/// straight neighbour leaves the leg to a sharp corner). Returns the points and the
/// tightest radius used.
pub fn fillet(pts: &[V3], r: f64) -> (Vec<V3>, f64) {
    fillet_in(pts, r, |_| true)
}

/// `fillet`, each corner's arc kept where `free` accepts it: a radius the legs leave room for
/// is shrunk (×0.8 at a time) until its arc lies in free space, so rounding a corner never
/// swings the cable into a solid the corner itself cleared.
pub fn fillet_in(pts: &[V3], r: f64, free: impl Fn(&[V3]) -> bool) -> (Vec<V3>, f64) {
    let pts: Vec<V3> = pts.iter().copied().fold(Vec::new(), |mut v, p| {
        if v.last().is_none_or(|l: &V3| len(sub(p, *l)) > 1e-9) {
            v.push(p);
        }
        v
    });
    let n = pts.len();
    if n < 3 {
        return (pts.to_vec(), f64::INFINITY);
    }
    let theta: Vec<f64> = (0..n)
        .map(|i| {
            if i == 0 || i == n - 1 {
                return 0.0;
            }
            let (uh, vh) = (unit(sub(pts[i], pts[i - 1])), unit(sub(pts[i + 1], pts[i])));
            let t = dot(uh, vh).clamp(-1.0, 1.0).acos();
            if t < 0.5f64.to_radians() {
                0.0
            } else {
                t
            }
        })
        .collect();
    let want: Vec<f64> = theta.iter().map(|&t| if t > 0.0 { r * (t / 2.0).tan() } else { 0.0 }).collect();
    // Each leg's share for the corner at its start and at its end.
    let share = |j: usize| -> (f64, f64) {
        let l = len(sub(pts[j + 1], pts[j]));
        let (a, b) = (want[j], want[j + 1]);
        if a + b <= l || a + b < 1e-15 {
            (a.min(l), b.min(l))
        } else {
            (l * a / (a + b), l * b / (a + b))
        }
    };
    let mut out = vec![pts[0]];
    let mut tight = f64::INFINITY;
    for i in 1..n - 1 {
        if theta[i] == 0.0 {
            out.push(pts[i]);
            continue;
        }
        let (uh, vh) = (unit(sub(pts[i], pts[i - 1])), unit(sub(pts[i + 1], pts[i])));
        let theta = theta[i];
        let avail = share(i - 1).1.min(share(i).0);
        let tan = (theta / 2.0).tan();
        let arc = |rr: f64| -> Vec<V3> {
            let t = rr * tan;
            let a = sub(pts[i], mul(uh, t));
            let b = add(pts[i], mul(vh, t));
            let bis = unit(sub(vh, uh));
            let c = add(pts[i], mul(bis, rr / (theta / 2.0).cos()));
            let (ra, rb) = (sub(a, c), sub(b, c));
            let steps = (theta / ARC_STEP).ceil().max(1.0) as usize;
            let st = theta.sin();
            (0..=steps)
                .map(|j| {
                    let ph = theta * j as f64 / steps as f64;
                    let q = if st < 1e-9 { ra } else { add(mul(ra, (theta - ph).sin() / st), mul(rb, ph.sin() / st)) };
                    add(c, q)
                })
                .collect()
        };
        // The largest radius the legs leave room for, shrunk until its arc is in free space; where
        // the corner itself is not in free space (the route runs against a solid there), a
        // smaller arc would not help and the radius stays.
        let mut rr = r.min(avail / tan);
        let mut line = if rr < 1e-6 { Vec::new() } else { arc(rr) };
        let reach = rr * tan;
        let corner_free = free(&[sub(pts[i], mul(uh, reach)), pts[i], add(pts[i], mul(vh, reach))]);
        while corner_free && rr >= 1e-4 && !line.is_empty() && !free(&line) {
            rr *= 0.8;
            line = arc(rr);
        }
        if rr < 1e-4 {
            rr = 0.0;
        }
        tight = tight.min(rr);
        if rr < 1e-6 {
            out.push(pts[i]);
            continue;
        }
        out.extend(line);
    }
    out.push(pts[n - 1]);
    (out, tight)
}

fn polyline_len(p: &[V3]) -> f64 {
    p.windows(2).map(|w| len(sub(w[1], w[0]))).sum()
}

/// Drop interior points that lie on the straight line through their neighbours.
fn merge_collinear(p: &[V3]) -> Vec<V3> {
    let mut out: Vec<V3> = Vec::new();
    for &q in p {
        if out.len() >= 2 {
            let a = out[out.len() - 2];
            let b = out[out.len() - 1];
            let u = unit(sub(b, a));
            let v = unit(sub(q, b));
            if dot(u, v) > 1.0 - 1e-9 {
                out.pop();
            }
        }
        if out.last().is_none_or(|l| len(sub(q, *l)) > 1e-9) {
            out.push(q);
        }
    }
    out
}

/// Whether the straight line a→b keeps `need` clearance on the grid (or no worse than the grid path had).
fn clear_line(grid: &Grid, a: V3, b: V3, need: f64) -> bool {
    let l = len(sub(b, a));
    let steps = (l / (grid.h / 2.0)).ceil().max(1.0) as usize;
    (0..=steps).all(|k| {
        let q = add(a, mul(sub(b, a), k as f64 / steps as f64));
        grid.cell_of(q).is_some_and(|c| grid.owner[c] == FREE && grid.dist[c] as f64 >= need)
    })
}

/// Replace short jogs (a leg shorter than two bend radii) by a straight line where it stays clear.
fn unjog(grid: &Grid, p: Vec<V3>, r: f64, need: f64) -> Vec<V3> {
    let mut p = p;
    loop {
        let mut changed = false;
        let mut i = 1;
        while i + 1 < p.len() {
            let short = len(sub(p[i], p[i - 1])).min(len(sub(p[i + 1], p[i]))) < 2.0 * r;
            if short && clear_line(grid, p[i - 1], p[i + 1], need) {
                p.remove(i);
                changed = true;
            } else {
                i += 1;
            }
        }
        if !changed {
            return p;
        }
    }
}

/// Points every `step` along a polyline (its vertices kept).
fn densify(p: &[V3], step: f64) -> Vec<V3> {
    let mut out = Vec::new();
    for w in p.windows(2) {
        let l = len(sub(w[1], w[0]));
        let n = (l / step).ceil().max(1.0) as usize;
        for k in 0..n {
            out.push(add(w[0], mul(sub(w[1], w[0]), k as f64 / n as f64)));
        }
    }
    if let Some(&last) = p.last() {
        out.push(last);
    }
    out
}

/// Douglas–Peucker: drop points within `tol` of the line through their kept neighbours.
fn simplify(p: &[V3], tol: f64) -> Vec<V3> {
    if p.len() < 3 {
        return p.to_vec();
    }
    let mut keep = vec![false; p.len()];
    keep[0] = true;
    keep[p.len() - 1] = true;
    let mut stack = vec![(0usize, p.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let ab = sub(p[b], p[a]);
        let lab = len(ab);
        let (mut far, mut dmax) = (a, 0.0);
        for i in (a + 1)..b {
            let ap = sub(p[i], p[a]);
            let d = if lab < 1e-12 { len(ap) } else { len(cross(ab, ap)) / lab };
            if d > dmax {
                dmax = d;
                far = i;
            }
        }
        if dmax > tol {
            keep[far] = true;
            stack.push((a, far));
            stack.push((far, b));
        }
    }
    p.iter().zip(keep).filter(|(_, k)| *k).map(|(q, _)| *q).collect()
}

/// Clearance at a point: the distance field trilinearly interpolated between cell centres.
/// The solids a finished cable is checked against: the base's parts, the wheels and the casters,
/// each with its bounding box.
fn cable_solids(lay: &[LayoutPart]) -> Vec<(&LayoutPart, (V3, V3))> {
    lay.iter()
        .filter(|p| p.role != Role::Outside && p.body == "base" || p.id.starts_with("wheel_") || p.id.starts_with("caster_"))
        .map(|p| (p, p.solid.aabb()))
        .collect()
}

/// The printed rings' lap bosses (print.rs, before any routing) as solids the router keeps
/// cables clear of: each a cylinder on its axis, standing inward from the ring's wall.
pub fn boss_solids(bosses: &[crate::print::BossCylinder]) -> Vec<LayoutPart> {
    bosses
        .iter()
        .map(|b| {
            let a = b.axis;
            // R = Rz(yaw)·Ry(pitch) turns the cylinder's z onto (sin p cos y, sin p sin y, cos p).
            let rpy = [0.0, a[2].clamp(-1.0, 1.0).acos(), a[1].atan2(a[0])];
            LayoutPart {
                id: LAP_BOSS,
                label: "Lap-joint insert boss (printed ring seam)",
                body: "base".into(),
                solid: Solid { prim: Prim::CylZ { d: 2.0 * b.radius_m, h: b.length_m }, pos: b.centre_m, rpy },
                cutouts: vec![],
                role: Role::Inside,
                nests: &[],
                source: "print.rs design_lap_bosses: PEM IUTx-M3 boss on a lap tongue [D]".into(),
            }
        })
        .collect()
}

/// The layout part id the router gives every lap boss.
pub const LAP_BOSS: &str = "lap_boss";

/// The solids a tube of radius `r` round the point `q` (running along `t`) enters: its centre or
/// any of 8 points on its surface inside the solid. `skip` leaves parts out at this point (a
/// cable's own end parts by its plugs, the deck at a grommet hole).
fn tube_touches<'a>(solids: &[(&'a LayoutPart, (V3, V3))], q: V3, t: V3, r: f64, skip: impl Fn(&LayoutPart) -> bool) -> Vec<&'a LayoutPart> {
    let nn = perp_up(t);
    let bb = cross(t, nn);
    let probes: Vec<V3> = std::iter::once(q)
        .chain((0..8).map(|j| {
            let a = j as f64 * std::f64::consts::FRAC_PI_4;
            add(q, add(mul(nn, r * a.cos()), mul(bb, r * a.sin())))
        }))
        .collect();
    solids
        .iter()
        .filter(|(p, (alo, ahi))| !skip(p) && (0..3).all(|k| q[k] >= alo[k] - r && q[k] <= ahi[k] + r) && probes.iter().any(|pr| p.contains(*pr)))
        .map(|(p, _)| *p)
        .collect()
}

/// Which way a tube of radius `r` round `q` (running along `t`) must move to leave the solids it
/// enters, by `tube_touches`' probes: away from its surface points inside a solid, or up the
/// clearance's gradient where its centre is inside one; None when it enters none.
fn tube_push(solids: &[(&LayoutPart, (V3, V3))], grid: &Grid, q: V3, t: V3, r: f64, skip: impl Fn(&LayoutPart) -> bool) -> Option<V3> {
    let near: Vec<&LayoutPart> = solids.iter().filter(|(p, (lo, hi))| !skip(p) && (0..3).all(|k| q[k] >= lo[k] - r && q[k] <= hi[k] + r)).map(|(p, _)| *p).collect();
    if near.is_empty() {
        return None;
    }
    let gradient = || {
        let e = grid.h / 2.0;
        let g = [0, 1, 2].map(|k| {
            let (mut a, mut b) = (q, q);
            a[k] += e;
            b[k] -= e;
            (clearance_at(grid, a) - clearance_at(grid, b)) / (2.0 * e)
        });
        (len(g) > 1e-9).then(|| unit(g))
    };
    if let Some(p) = near.iter().find(|p| p.contains(q)) {
        // Inside an upright band (a grommet's TPE): to its nearer face, the bore or the outside.
        if let (Prim::Band { d_out, d_in, .. }, [0.0, 0.0, 0.0]) = (p.solid.prim, p.solid.rpy) {
            let (dx, dy) = (q[0] - p.solid.pos[0], q[1] - p.solid.pos[1]);
            let d = dx.hypot(dy);
            if d > 1e-9 {
                let radial = [dx / d, dy / d, 0.0];
                return Some(if d - d_in / 2.0 < d_out / 2.0 - d { mul(radial, -1.0) } else { radial });
            }
        }
        return gradient();
    }
    let nn = perp_up(t);
    let bb = cross(t, nn);
    let mut away = [0.0; 3];
    let mut hit = false;
    // Sixteen directions round it, each probed out to its surface (a thin plate between two rings is found).
    for j in 0..16 {
        let a = j as f64 * std::f64::consts::FRAC_PI_8;
        let dir = add(mul(nn, a.cos()), mul(bb, a.sin()));
        if [0.5, 0.75, 1.0].iter().any(|&f| near.iter().any(|p| p.contains(add(q, mul(dir, f * r))))) {
            away = sub(away, dir);
            hit = true;
        }
    }
    if !hit {
        return None;
    }
    if len(away) > 1e-12 { Some(unit(away)) } else { gradient() }
}

/// The solids a flat cable's ribbon at `q` (running along unit `t`) enters: its width `w_half`
/// either side along `w` (made square to `t`) and its thickness `t_half` either side across it,
/// probed at nine points across the width on each face. `skip` as for `tube_touches`.
fn ribbon_touches<'a>(solids: &[(&'a LayoutPart, (V3, V3))], q: V3, t: V3, w: V3, w_half: f64, t_half: f64, skip: impl Fn(&LayoutPart) -> bool) -> Vec<&'a LayoutPart> {
    let wd = sub(w, mul(t, dot(w, t)));
    let wd = if len(wd) > 1e-9 { unit(wd) } else { perp_up(t) };
    let nd = cross(t, wd);
    let probes: Vec<V3> = (-4..=4).flat_map(|k| [-1.0, 1.0].map(|s| add(q, add(mul(wd, w_half * k as f64 / 4.0), mul(nd, t_half * s))))).collect();
    solids
        .iter()
        .filter(|(p, (alo, ahi))| !skip(p) && (0..3).all(|k| q[k] >= alo[k] - w_half && q[k] <= ahi[k] + w_half) && probes.iter().any(|pr| p.contains(*pr)))
        .map(|(p, _)| *p)
        .collect()
}

/// How far from a flat cable's end its ribbon keeps the end connector's orientation: the lead
/// and a quarter turn of its first bend, which a ribbon can only make about its width [D].
fn ribbon_window(c: &CableIn) -> f64 {
    lead_len(c) + route_bend(c) * std::f64::consts::FRAC_PI_2
}

/// The radius `fillet` can give each corner of `p` at routing radius `r`: `r` where the legs
/// leave room, less where two corners share a short leg (0 at the ends and on straight points).
fn corner_room(p: &[V3], r: f64) -> Vec<f64> {
    let n = p.len();
    let theta: Vec<f64> = (0..n)
        .map(|i| {
            if i == 0 || i + 1 >= n {
                return 0.0;
            }
            let t = dot(unit(sub(p[i], p[i - 1])), unit(sub(p[i + 1], p[i]))).clamp(-1.0, 1.0).acos();
            if t < 0.5f64.to_radians() {
                0.0
            } else {
                t
            }
        })
        .collect();
    let want: Vec<f64> = theta.iter().map(|&t| if t > 0.0 { r * (t / 2.0).tan() } else { 0.0 }).collect();
    let share = |j: usize| -> (f64, f64) {
        let l = len(sub(p[j + 1], p[j]));
        let (a, b) = (want[j], want[j + 1]);
        if a + b <= l || a + b < 1e-15 {
            (a.min(l), b.min(l))
        } else {
            (l * a / (a + b), l * b / (a + b))
        }
    };
    (0..n)
        .map(|i| {
            if theta[i] == 0.0 {
                return f64::INFINITY;
            }
            let avail = share(i - 1).1.min(share(i).0);
            r.min(avail / (theta[i] / 2.0).tan())
        })
        .collect()
}

/// Make room for a cable's bend radius `r` along its assembled line `p`: while a corner would have
/// to be rounded tighter than `r` (it shares a short leg with the next corner, typically a jog
/// between a plug's lead and the bundle it joins), drop that corner, or a neighbour on its short
/// leg, wherever `clear` accepts the straight line past it. The first and last `keep` points
/// (the plug backs and the lead ends, or a neck run) stay as routed.
fn ease_corners(mut p: Vec<V3>, r: f64, keep: usize, clear: impl Fn(V3, V3) -> bool) -> Vec<V3> {
    loop {
        let n = p.len();
        if n < 2 * keep + 1 {
            return p;
        }
        let room = corner_room(&p, r);
        let mut starved: Vec<usize> = (1..n - 1).filter(|&i| room[i] < r * 0.999).collect();
        starved.sort_by(|&a, &b| room[a].total_cmp(&room[b]));
        let removable = |k: usize| k >= keep && k + keep < n;
        let pick = starved.iter().find_map(|&i| {
            [i, i - 1, i + 1].into_iter().find(|&k| removable(k) && clear(p[k - 1], p[k + 1]))
        });
        match pick {
            Some(k) => {
                p.remove(k);
            }
            None => return p,
        }
    }
}

fn clearance_at(grid: &Grid, p: V3) -> f64 {
    let f: [f64; 3] = [0, 1, 2].map(|k| ((p[k] - grid.lo[k]) / grid.h - 0.5).clamp(0.0, grid.n[k] as f64 - 1.000_001));
    let i: [usize; 3] = f.map(|v| v.floor() as usize);
    let t: [f64; 3] = [0, 1, 2].map(|k| f[k] - i[k] as f64);
    let mut acc = 0.0;
    for dz in 0..2 {
        for dy in 0..2 {
            for dx in 0..2 {
                let j = [(i[0] + dx).min(grid.n[0] - 1), (i[1] + dy).min(grid.n[1] - 1), (i[2] + dz).min(grid.n[2] - 1)];
                let w = (if dx == 1 { t[0] } else { 1.0 - t[0] }) * (if dy == 1 { t[1] } else { 1.0 - t[1] }) * (if dz == 1 { t[2] } else { 1.0 - t[2] });
                acc += w * grid.dist[grid.idx(j)] as f64;
            }
        }
    }
    acc
}

/// Move each interior point of a run out along the clearance gradient until it keeps
/// `need` from every solid (or a few grid steps have been taken): a run laid on a deck
/// lifts by the bundle's radius plus the clearance.
fn relax(grid: &Grid, p: &[V3], need: f64) -> Vec<V3> {
    let mut out = p.to_vec();
    let e = grid.h / 2.0;
    let n = out.len();
    for q in out.iter_mut().take(n.saturating_sub(1)).skip(1) {
        for _ in 0..8 {
            let d = clearance_at(grid, *q);
            if d >= need {
                break;
            }
            let g = [0, 1, 2].map(|k| {
                let mut a = *q;
                let mut b = *q;
                a[k] += e;
                b[k] -= e;
                (clearance_at(grid, a) - clearance_at(grid, b)) / (2.0 * e)
            });
            if len(g) < 1e-6 {
                break;
            }
            *q = add(*q, mul(unit(g), (need - d).min(grid.h / 2.0)));
        }
    }
    out
}

/// Frames (normal, binormal) along a polyline by parallel transport.
/// Every ordering of `items` (Heap's algorithm), the given order first.
fn permutations(items: &[usize]) -> Vec<Vec<usize>> {
    let mut a = items.to_vec();
    let mut out = vec![a.clone()];
    let mut c = vec![0usize; a.len()];
    let mut i = 1;
    while i < a.len() {
        if c[i] < i {
            if i % 2 == 0 {
                a.swap(0, i);
            } else {
                a.swap(c[i], i);
            }
            out.push(a.clone());
            c[i] += 1;
            i = 1;
        } else {
            c[i] = 0;
            i += 1;
        }
    }
    out
}

/// Most cables whose every packing order the bore's search tries (7! = 5040 packings); a larger
/// set keeps the size order [D].
const NECK_ORDER_SEARCH_MAX: usize = 7;

/// The cables' places in the neck's bore: circles packed (`pack`) in an order, turned and if
/// need be mirrored, chosen so each place is nearest where its cable arrives (`arriving`, the
/// offsets in the bore's plane), so none passes through another on its way in. Every order of
/// up to NECK_ORDER_SEARCH_MAX cables is tried; an order is taken only if its bundle fits `fit`
/// (the bore less its clearance), or packs no wider than the size order where even that does
/// not fit. Ties go to the tighter bundle, then the earlier order (largest first).
fn neck_packing(members: &[usize], radius: &[f64], arriving: &BTreeMap<usize, [f64; 2]>, fit: f64) -> (BTreeMap<usize, [f64; 2]>, f64) {
    let mut sorted = members.to_vec();
    sorted.sort_by(|&a, &b| radius[b].total_cmp(&radius[a]).then(a.cmp(&b)));
    let (_, size_rr) = pack(&sorted.iter().map(|&i| radius[i]).collect::<Vec<_>>());
    let limit = fit.max(size_rr) + 1e-12;
    let orders = if sorted.len() <= NECK_ORDER_SEARCH_MAX { permutations(&sorted) } else { vec![sorted.clone()] };
    let place = |p: [f64; 2], a: f64, m: bool| -> [f64; 2] {
        let y = if m { -p[1] } else { p[1] };
        [p[0] * a.cos() - y * a.sin(), p[0] * a.sin() + y * a.cos()]
    };
    let mut best: Option<(f64, f64, Vec<usize>, Vec<[f64; 2]>, f64, bool)> = None;
    for order in orders {
        let (pos, rr) = pack(&order.iter().map(|&i| radius[i]).collect::<Vec<_>>());
        if rr > limit {
            continue;
        }
        for m in [false, true] {
            for k in 0..72 {
                let a = k as f64 * 5f64.to_radians();
                let cost: f64 = order
                    .iter()
                    .zip(&pos)
                    .filter_map(|(ci, &p)| arriving.get(ci).map(|d| {
                        let q = place(p, a, m);
                        (q[0] - d[0]).powi(2) + (q[1] - d[1]).powi(2)
                    }))
                    .sum();
                let better = match &best {
                    None => true,
                    Some(b) => cost < b.0 - 1e-15 || (cost < b.0 + 1e-15 && rr < b.1 - 1e-12),
                };
                if better {
                    best = Some((cost, rr, order.clone(), pos.clone(), a, m));
                }
            }
        }
    }
    let (_, rr, order, pos, a, m) = best.expect("the size order always fits its own width");
    (order.into_iter().zip(pos).map(|(ci, p)| (ci, place(p, a, m))).collect(), rr)
}

fn frames(p: &[V3]) -> Vec<(V3, V3)> {
    let n = p.len();
    let tan = |i: usize| -> V3 {
        let a = if i == 0 { p[0] } else { p[i - 1] };
        let b = if i + 1 >= n { p[n - 1] } else { p[i + 1] };
        unit(sub(b, a))
    };
    let mut out = Vec::with_capacity(n);
    let mut t = tan(0);
    let mut nn = perp_up(t);
    for i in 0..n {
        let ti = tan(i);
        if i > 0 {
            nn = unit(transport(nn, t, ti));
            nn = unit(sub(nn, mul(ti, dot(nn, ti))));
            t = ti;
        }
        out.push((nn, cross(ti, nn)));
    }
    out
}

// ----- the router ------------------------------------------------------------------

struct Segment {
    cells: Vec<usize>,
    cables: Vec<usize>,
}

/// Route the robot's harness. Cached per design and neck extension (the
/// router is deterministic and every export of a process asks for the same).
pub fn robot(d: &RobotDesign, neck: f64, parts: &[AsmPart], bodies: &[AsmBody], cables: &[CableIn]) -> Harness {
    static CACHE: Mutex<Vec<(RobotDesign, u64, Vec<String>, Harness)>> = Mutex::new(Vec::new());
    let ids: Vec<String> = cables.iter().map(|c| format!("{c:?}")).collect();
    // Held while routing, so concurrent callers wait for the one result.
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(h) = cache.iter().find(|e| e.0 == *d && e.1 == neck.to_bits() && e.2 == ids).map(|e| e.3.clone()) {
        return h;
    }
    let h = route_robot(d, neck, parts, bodies, cables);
    cache.push((*d, neck.to_bits(), ids, h.clone()));
    h
}

fn route_robot(d: &RobotDesign, neck: f64, parts: &[AsmPart], bodies: &[AsmBody], cables: &[CableIn]) -> Harness {
    // The layout's parts and the printed rings' lap bosses, which stand inward from the shell wall.
    let mut lay = layout::parts(d, neck);
    lay.extend(boss_solids(&crate::print::design_lap_bosses(d, neck)));
    // And the packs' cable glands, outside their end walls.
    let glands = gland_solids(&lay);
    lay.extend(glands);
    // The record's grommet holes whose heads have no room (layout::grommet_blocked) are not used: the
    // router routes as if they were not cut and places their cables' holes where a head fits.
    let blocked_cut: Vec<[f64; 2]> = layout::DECK_GROMMETS_M.iter().filter(|(c, cut)| layout::grommet_blocked(&lay, *c, layout::deck_grommet(*cut)).is_some()).map(|(c, _)| *c).collect();
    fill_deck_holes(&mut lay, &blocked_cut);
    let lay = lay;
    let deck_idx = lay.iter().position(|p| p.id == DECK).map(|k| k as u16);
    let deck = lay.iter().find(|p| p.id == DECK).expect("layout has the upper deck");
    let deck_z = deck.solid.pos[2];
    // Both passes see a grommet hole as its bore (at least a grid cell's reach, so a cell centre lies
    // in it) on the deck without the record's holes: the holes kept (their heads have room) are open
    // in the first pass as in the second.
    let kept: Vec<([f64; 2], &'static layout::Grommet)> = layout::DECK_GROMMETS_M.iter().filter(|(c, _)| !blocked_cut.contains(c)).map(|(c, cut)| (*c, layout::deck_grommet(*cut))).collect();
    let bore_of = |g: &layout::Grommet| (g.bore_m / 2.0).max(GRID_M * 0.72);
    let mut plain = lay.clone();
    fill_deck_holes(&mut plain, &layout::DECK_GROMMETS_M.iter().map(|(c, _)| *c).collect::<Vec<_>>());
    let kept_openings: Vec<(V3, f64)> = kept.iter().map(|(c, g)| ([c[0], c[1], deck_z], bore_of(g))).collect();
    let mut grid1 = build_grid(d, &plain, &kept_openings);
    // A pack's cells-to-BMS cable is the pack's own wiring, inside its enclosure.
    let inside: Vec<bool> = cables.iter().map(|c| internal(&lay, c)).collect();
    let ends = resolve_ends(d, &grid1, &lay, parts, cables, &inside);
    let (_, _, foot) = layout::neck_tubes(d);
    let entry = [0.0, 0.0, foot - 0.02];
    let solo: Vec<bool> = cables.iter().map(|c| matches!(c.section, CableSection::Flat { .. })).collect();
    let to_head: Vec<Option<usize>> = ends.iter().map(|e| e.iter().position(|x| x.head)).collect();
    let both_head: Vec<bool> = ends.iter().map(|e| e[0].head && e[1].head).collect();
    let goal_point = |ci: usize, side: usize| -> V3 { if ends[ci][side].head { entry } else { ends[ci][side].s2 } };
    // Longest first: the trunks form, the short runs join them.
    let mut order: Vec<usize> = (0..cables.len()).filter(|&i| !both_head[i] && !inside[i]).collect();
    order.sort_by(|&a, &b| {
        let la = len(sub(goal_point(a, 0), goal_point(a, 1)));
        let lb = len(sub(goal_point(b, 0), goal_point(b, 1)));
        lb.total_cmp(&la).then(a.cmp(&b))
    });
    let mut sr = Search::new(grid1.cells());
    let run = |grid: &Grid, deck_cost: Option<f64>, openings: &[(V3, f64)], sr: &mut Search| -> Vec<Option<Vec<usize>>> {
        let mut laid = Laid::new(grid.cells());
        let mut paths: Vec<Option<Vec<usize>>> = vec![None; cables.len()];
        for &ci in &order {
            let c = &cables[ci];
            let (a, b) = (goal_point(ci, 0), goal_point(ci, 1));
            let (Some(sa), Some(sb)) = (grid.cell_of(a), grid.cell_of(b)) else { continue };
            // Leave along the first lead, arrive along the last (a head end's lead is the neck: down).
            let want = Want {
                radius: section_radius(&c.section),
                area: section_area(&c.section),
                solo: solo[ci],
                deck_cost,
                deck: deck_idx,
                turn: route_bend(c).max(TURN_M),
                forbid: (0..2).filter(|&s| !ends[ci][s].head).flat_map(|s| lead_cells(grid, &ends[ci][s], c.ends[s].plug.size_m[0])).collect(),
                start_dir: axis_dir(ends[ci][0].n),
                goal_dir: axis_dir(mul(ends[ci][1].n, -1.0)),
                openings: openings.to_vec(),
                deck_z,
            };
            let p = astar(grid, &laid, &want, sa, sb, sr);
            if let Some(p) = &p {
                if !solo[ci] {
                    laid.lay(grid, p, want.area);
                }
            }
            paths[ci] = p;
        }
        paths
    };
    // Pass 1: the deck may be crossed at a high cost wherever the smallest grommet's head has room
    // (layout::grommet_blocked, its head kept off the heads of the holes kept); its crossings become
    // the grommets.
    let mut findings = Vec::new();
    let mut heads = deck_with_heads(&lay, &kept);
    let unmasked = grid1.owner.clone();
    for cell in 0..grid1.cells() {
        if Some(grid1.owner[cell]) == deck_idx {
            let q = grid1.centre(cell);
            if layout::grommet_blocked(&heads, [q[0], q[1]], &layout::DECK_GROMMET_SIZES[0]).is_some() {
                grid1.owner[cell] = WALL;
            }
        }
    }
    let mut first = run(&grid1, Some(PLATE_FIRST), &kept_openings, &mut sr);
    let no_room: Vec<String> = order.iter().filter(|&&ci| first[ci].is_none()).map(|&ci| cables[ci].id.clone()).collect();
    if !no_room.is_empty() {
        // Where no crossing has room for a grommet's head, the deck anywhere, as drawn.
        grid1.owner = unmasked;
        first = run(&grid1, Some(PLATE_FIRST), &kept_openings, &mut sr);
        findings.push(AssemblyFinding {
            id: "harness-grommet-room".into(),
            severity: FindingSeverity::Clash,
            text: format!("{} cables find no deck crossing with room for a grommet's head (Heyco STRG) and cross where there is none: {}.", no_room.len(), no_room.join(", ")),
            parts: vec![DECK.into()],
        });
    }
    let mut deck_hits: Vec<(V3, usize, BTreeSet<usize>)> = Vec::new();
    for (ci, p) in first.iter().enumerate() {
        let Some(p) = p else { continue };
        for &cell in p {
            if Some(grid1.owner[cell]) == deck_idx {
                let q = grid1.centre(cell);
                if let Some(e) = deck_hits.iter_mut().find(|e| (e.0[0] - q[0]).hypot(e.0[1] - q[1]) < 1e-9) {
                    e.1 += 1;
                    e.2.insert(ci);
                } else {
                    deck_hits.push((q, 1, BTreeSet::from([ci])));
                }
            }
        }
    }
    deck_hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0[0].total_cmp(&b.0[0])).then(a.0[1].total_cmp(&b.0[1])));
    // The holes cut in the deck's record (with room for their heads) come first and stay where they
    // are cut: a path through one crosses free cells (no deck hit), and a crossing within MERGE_M of
    // one belongs to it. Crossings farther from every kept hole cluster into new, pending holes, each
    // placed for the grommet its bundle needs where that grommet's head has room.
    let mut new: Vec<(V3, f64, BTreeSet<usize>)> = Vec::new(); // centre, weight, cables
    for (q, w, m) in deck_hits {
        if kept.iter().any(|(c, _)| (c[0] - q[0]).hypot(c[1] - q[1]) < MERGE_M) {
            continue;
        }
        if let Some(h) = new.iter_mut().find(|h| (h.0[0] - q[0]).hypot(h.0[1] - q[1]) < MERGE_M) {
            let tw = h.1 + w as f64;
            h.0 = [(h.0[0] * h.1 + q[0] * w as f64) / tw, (h.0[1] * h.1 + q[1] * w as f64) / tw, deck_z];
            h.1 = tw;
            h.2.extend(m);
        } else {
            new.push(([q[0], q[1], deck_z], w as f64, m));
        }
    }
    let mut holes: Vec<DeckHole> = kept.iter().map(|(c, g)| DeckHole { c: [c[0], c[1], deck_z], g, record: Some(*g), replaces: None }).collect();
    let mut roomless: Vec<String> = Vec::new();
    let mut oversize: Vec<String> = Vec::new();
    let near_blocked = |at: [f64; 2]| blocked_cut.iter().copied().filter(|b| (b[0] - at[0]).hypot(b[1] - at[1]) < MERGE_M).min_by(|a, b| (a[0] - at[0]).hypot(a[1] - at[1]).total_cmp(&(b[0] - at[0]).hypot(b[1] - at[1])));
    for (c, _, members) in new {
        let (g, fits) = grommet_needed(cables, &members);
        if !fits {
            oversize.push(format!("{} cables near ({:.0}, {:.0}) mm", members.len(), c[0] * 1e3, c[1] * 1e3));
        }
        let at = place_grommet(&mut heads, [c[0], c[1]], g).unwrap_or_else(|| {
            roomless.push(format!("{} at ({:.0}, {:.0}) mm", g.part, c[0] * 1e3, c[1] * 1e3));
            [(c[0] * 1e3).round() / 1e3, (c[1] * 1e3).round() / 1e3]
        });
        holes.push(DeckHole { c: [at[0], at[1], deck_z], g, record: None, replaces: near_blocked(at) });
    }
    // Pass 2: through the grommets' bores only (each at least a grid cell's reach, so a cell centre
    // lies in it), on the deck without the record's holes. A hole whose bundle grows past the
    // grommet it was placed for takes the larger one, moving where that one's head has room; the
    // pass reruns when a hole moved (at most 3 passes).
    let deck_r = deck.solid.aabb().1[0];
    let bore = |h: &DeckHole| bore_of(h.g);
    let mut pass = 0;
    let (grid, second) = loop {
        let openings: Vec<(V3, f64)> = holes.iter().map(|h| (h.c, bore(h))).collect();
        let grid = build_grid(d, &plain, &openings);
        let second = run(&grid, None, &openings, &mut sr);
        pass += 1;
        if pass >= 3 {
            break (grid, second);
        }
        let through = members_through(&grid, &second, &holes.iter().map(|h| h.c).collect::<Vec<_>>(), deck_z, deck_r);
        let mut moved = false;
        for (k, h) in holes.iter_mut().enumerate() {
            let (need, _) = grommet_needed(cables, &through[k]);
            if through[k].is_empty() || need.bore_m <= h.g.bore_m + 1e-12 {
                continue;
            }
            let c = [h.c[0], h.c[1]];
            lift_head(&mut heads, c);
            match place_grommet(&mut heads, c, need) {
                Some(at) => {
                    if (at[0] - c[0]).hypot(at[1] - c[1]) > 1e-9 {
                        moved = true;
                        if h.record.is_some() {
                            h.replaces = Some(c);
                            h.record = None;
                        }
                        h.c = [at[0], at[1], deck_z];
                    }
                    h.g = need;
                }
                None => {
                    let disc = head_disc(heads.iter().find(|p| p.id == DECK).expect("the deck"), c, h.g);
                    if let Some(dk) = heads.iter_mut().find(|p| p.id == DECK) {
                        dk.cutouts.push(disc);
                    }
                    roomless.push(format!("{} at ({:.0}, {:.0}) mm", need.part, c[0] * 1e3, c[1] * 1e3));
                }
            }
        }
        if !moved {
            break (grid, second);
        }
    };
    if !roomless.is_empty() || !oversize.is_empty() {
        let mut why = Vec::new();
        if !roomless.is_empty() {
            why.push(format!("no head room within 120 mm for {}", roomless.join("; ")));
        }
        if !oversize.is_empty() {
            why.push(format!("bundles over the largest grommet's bore ({}): {}", layout::DECK_GROMMET_SIZES[layout::DECK_GROMMET_SIZES.len() - 1].part, oversize.join("; ")));
        }
        findings.push(AssemblyFinding {
            id: "harness-grommet-room".into(),
            severity: FindingSeverity::Clash,
            text: format!("The harness's deck crossings: {}.", why.join("; ")),
            parts: vec![DECK.into()],
        });
    }
    let mut unrouted = Vec::new();
    let paths: Vec<Option<Vec<usize>>> = second
        .into_iter()
        .enumerate()
        .map(|(ci, p)| {
            if p.is_none() && first[ci].is_some() {
                unrouted.push(cables[ci].id.clone());
                first[ci].clone()
            } else {
                p
            }
        })
        .collect();
    if !unrouted.is_empty() {
        findings.push(AssemblyFinding {
            id: "harness-no-route".into(),
            severity: FindingSeverity::Clash,
            text: format!("{} cables find no way through the grommets and are drawn crossing the upper deck: {}.", unrouted.len(), unrouted.join(", ")),
            parts: vec![DECK.into()],
        });
    }
    // The holes the cables pass and the grommet each carries (a hole cut in the record keeps its cut
    // where that is larger). The finished cables lie against the deck as it will be: cut for those
    // grommets and nowhere else.
    let hole_c: Vec<V3> = holes.iter().map(|h| h.c).collect();
    let through = members_through(&grid, &paths, &hole_c, deck_z, deck_r);
    let carries: Vec<&'static layout::Grommet> = holes
        .iter()
        .zip(&through)
        .map(|(h, m)| {
            let (need, _) = grommet_needed(cables, m);
            match h.record {
                Some(r) if r.bore_m + 1e-12 >= need.bore_m => r,
                _ => need,
            }
        })
        .collect();
    let mut lay_cut = plain.clone();
    if let Some(dk) = lay_cut.iter_mut().find(|p| p.id == DECK) {
        for ((h, g), m) in holes.iter().zip(&carries).zip(&through) {
            if !m.is_empty() {
                dk.cutouts.push(Solid::at(Prim::CylZ { d: g.hole_m, h: layout::UPPER_DECK_THICKNESS_M + 0.002 }, h.c));
            }
        }
    }
    // Each grommet in its hole: its TPE round the bore, as layout::grommet_blocked holds it (the head's
    // diameter, the overall height split about the deck), and its ring in the deck's hole. Its own
    // cables lie against its head and barrel as they turn (grommet_own) and pass the deck in its bore.
    for ((h, g), m) in holes.iter().zip(&carries).zip(&through) {
        if !m.is_empty() {
            let band = |id: &'static str, label: &'static str, d_out: f64, height: f64| LayoutPart {
                id,
                label,
                body: "base".into(),
                solid: Solid::at(Prim::Band { d_out, d_in: g.bore_m, h: height }, h.c),
                cutouts: vec![],
                role: Role::Inside,
                nests: &[],
                source: "heyco-strg: head A, inner B, overall height C; mounting hole".into(),
            };
            lay_cut.push(band(GROMMET, "Deck grommet (Heyco STRG)", g.head_m, g.height_m));
            lay_cut.push(band(GROMMET_BORE, "Deck grommet's bore in the deck (Heyco STRG)", g.hole_m, layout::UPPER_DECK_THICKNESS_M));
        }
    }
    let solids = cable_solids(&lay_cut);

    // Bundles: runs of grid edges shared by the same cables.
    let bundled: Vec<usize> = (0..cables.len()).filter(|&i| paths[i].is_some() && !solo[i]).collect();
    let mut edges: BTreeMap<(usize, usize), BTreeSet<usize>> = BTreeMap::new();
    let mut ends_cells: BTreeSet<usize> = BTreeSet::new();
    for &ci in &bundled {
        let p = paths[ci].as_ref().unwrap();
        ends_cells.insert(p[0]);
        ends_cells.insert(*p.last().unwrap());
        for w in p.windows(2) {
            edges.entry((w[0].min(w[1]), w[0].max(w[1]))).or_default().insert(ci);
        }
    }
    let mut inc: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    for &k in edges.keys() {
        inc.entry(k.0).or_default().push(k);
        inc.entry(k.1).or_default().push(k);
    }
    let is_node = |c: usize| -> bool {
        if ends_cells.contains(&c) {
            return true;
        }
        let e = &inc[&c];
        e.len() != 2 || edges[&e[0]] != edges[&e[1]]
    };
    let mut seg_of_edge: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut segs: Vec<Segment> = Vec::new();
    for (&node, es) in &inc {
        if !is_node(node) {
            continue;
        }
        for &e0 in es {
            if seg_of_edge.contains_key(&e0) {
                continue;
            }
            let id = segs.len();
            let mut cells = vec![node];
            let mut cur = node;
            let mut e = e0;
            loop {
                seg_of_edge.insert(e, id);
                let next = if e.0 == cur { e.1 } else { e.0 };
                cells.push(next);
                if is_node(next) {
                    break;
                }
                let ne = inc[&next].iter().copied().find(|x| *x != e).unwrap();
                cur = next;
                e = ne;
            }
            segs.push(Segment { cells, cables: edges[&e0].iter().copied().collect() });
        }
    }
    // Each segment's centreline: grid run, jogs straightened, bends rounded at the bundle's radius.
    let radius: Vec<f64> = cables.iter().map(|c| section_radius(&c.section)).collect();
    struct SegGeo {
        line: Vec<V3>,
        frames: Vec<(V3, V3)>,
        offset: BTreeMap<usize, [f64; 2]>,
        bundle_r: f64,
    }
    let packing = |members: &[usize]| -> (BTreeMap<usize, [f64; 2]>, f64) {
        let mut m: Vec<usize> = members.to_vec();
        m.sort_by(|&a, &b| radius[b].total_cmp(&radius[a]).then(cables[a].id.cmp(&cables[b].id)));
        let (pos, rr) = pack(&m.iter().map(|&i| radius[i]).collect::<Vec<_>>());
        (m.into_iter().zip(pos).collect(), rr)
    };
    let mut seg_geo: Vec<SegGeo> = segs
        .iter()
        .map(|s| {
            let (offset, bundle_r) = packing(&s.cables);
            let r_route = s.cables.iter().map(|&c| route_bend(&cables[c])).fold(0.0, f64::max) + bundle_r;
            let need = bundle_r + layout::CLEARANCE_M;
            let pts: Vec<V3> = s.cells.iter().map(|&c| grid.centre(c)).collect();
            let pts = unjog(&grid, merge_collinear(&pts), r_route, need);
            let pts = simplify(&relax(&grid, &densify(&pts, grid.h), need + 0.0005), SIMPLIFY_M.max(0.25 * r_route));
            let (line, _) = fillet(&pts, r_route);
            let fr = frames(&line);
            SegGeo { line, frames: fr, offset, bundle_r }
        })
        .collect();

    // Each bundled cable's runs in order from its base end (a head cable's path is searched from the neck).
    let reversed: Vec<bool> = (0..cables.len()).map(|ci| to_head[ci] == Some(0)).collect();
    let oriented: Vec<Option<Vec<usize>>> = (0..cables.len())
        .map(|ci| paths[ci].as_ref().map(|p| if reversed[ci] { p.iter().rev().copied().collect() } else { p.clone() }))
        .collect();
    let walks: Vec<Vec<(usize, bool)>> = (0..cables.len())
        .map(|ci| {
            let Some(path) = &oriented[ci] else { return vec![] };
            if solo[ci] {
                return vec![];
            }
            let mut walk: Vec<(usize, bool)> = Vec::new();
            for w in path.windows(2) {
                let key = (w[0].min(w[1]), w[0].max(w[1]));
                let sid = seg_of_edge[&key];
                let fwd = segs[sid].cells.windows(2).any(|x| x[0] == w[0] && x[1] == w[1]);
                if walk.last().map(|l| l.0) != Some(sid) {
                    walk.push((sid, fwd));
                }
            }
            walk
        })
        .collect();
    // Keep each cable in its place from run to run: largest runs first, a run's slots go,
    // among cables of one size, to the cable that was nearest each slot where it came from
    // (the run before or after it, or its lead), so cables do not cross at a junction.
    let mut order: Vec<usize> = (0..segs.len()).collect();
    order.sort_by(|&a, &b| segs[b].cables.len().cmp(&segs[a].cables.len()).then(a.cmp(&b)));
    let mut placed = vec![false; segs.len()];
    let start_of = |ci: usize| if reversed[ci] { 1 } else { 0 };
    for &sid in &order {
        let mut desired: BTreeMap<usize, [f64; 2]> = BTreeMap::new();
        for &ci in &segs[sid].cables {
            let walk = &walks[ci];
            let Some(k) = walk.iter().position(|w| w.0 == sid) else { continue };
            let g = &seg_geo[sid];
            let last = g.line.len() - 1;
            let (head_idx, tail_idx) = if walk[k].1 { (0, last) } else { (last, 0) };
            let mut acc = [0.0, 0.0];
            let mut n = 0.0;
            let mut want_at = |v: V3, idx: usize| {
                let (sn, sb) = g.frames[idx];
                acc[0] += dot(v, sn);
                acc[1] += dot(v, sb);
                n += 1.0;
            };
            if k == 0 {
                want_at(sub(ends[ci][start_of(ci)].s2, g.line[head_idx]), head_idx);
            }
            for (j, at_head) in [(k.checked_sub(1), true), (Some(k + 1).filter(|&j| j < walk.len()), false)] {
                let Some(j) = j else { continue };
                let (tid, tfwd) = walk[j];
                if !placed[tid] {
                    continue;
                }
                let t = &seg_geo[tid];
                let tl = t.line.len() - 1;
                let t_idx = match (at_head, tfwd) {
                    (true, true) | (false, false) => tl,
                    _ => 0,
                };
                let o = t.offset[&ci];
                let (tn, tb) = t.frames[t_idx];
                want_at(add(mul(tn, o[0]), mul(tb, o[1])), if at_head { head_idx } else { tail_idx });
            }
            if n > 0.0 {
                desired.insert(ci, [acc[0] / n, acc[1] / n]);
            }
        }
        let g = &mut seg_geo[sid];
        let mut groups: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
        for &ci in &segs[sid].cables {
            groups.entry((radius[ci] * 1e7).round() as i64).or_default().push(ci);
        }
        for members in groups.values().filter(|m| m.len() > 1) {
            let slots: Vec<[f64; 2]> = members.iter().map(|ci| g.offset[ci]).collect();
            let mut free: Vec<usize> = (0..slots.len()).collect();
            let mut pending: Vec<usize> = members.iter().copied().filter(|ci| desired.contains_key(ci)).collect();
            let mut assign: BTreeMap<usize, [f64; 2]> = BTreeMap::new();
            while !pending.is_empty() {
                let mut best = (f64::INFINITY, 0, 0);
                for (pi, ci) in pending.iter().enumerate() {
                    let d = desired[ci];
                    for (si, &sl) in free.iter().enumerate() {
                        let cost = (slots[sl][0] - d[0]).powi(2) + (slots[sl][1] - d[1]).powi(2);
                        if cost < best.0 {
                            best = (cost, pi, si);
                        }
                    }
                }
                let ci = pending.remove(best.1);
                let sl = free.remove(best.2);
                assign.insert(ci, slots[sl]);
            }
            for ci in members {
                if !assign.contains_key(ci) {
                    let sl = free.remove(0);
                    assign.insert(*ci, slots[sl]);
                }
            }
            g.offset.extend(assign);
        }
        placed[sid] = true;
    }

    // The neck run: the head's cables packed in the innermost tube's bore.
    let secs = layout::neck_sections(d, neck);
    let inner = secs.last().map(|s| s.0 - layout::NECK_WALL_M).unwrap_or(d.neck_radius);
    let head_cables: Vec<usize> = (0..cables.len()).filter(|&i| to_head[i].is_some() && !both_head[i]).collect();
    // Where each cable arrives at the bore: its place at the end of its last run (the run's line
    // and its packed offset there), relative to the arriving cables' centroid and across the run,
    // carried round the turn from the run's direction up into the bore (+z). The bore's packing
    // is chosen to match it, so no cable has to pass through another to reach its place there.
    let arrival: Vec<(usize, V3, V3)> = head_cables
        .iter()
        .filter_map(|&ci| {
            let &(sid, fwd) = walks[ci].last()?;
            let g = &seg_geo[sid];
            let last = g.line.len() - 1;
            let (idx, before) = if fwd { (last, last.saturating_sub(1)) } else { (0, last.min(1)) };
            let o = g.offset[&ci];
            let (nn, bb) = g.frames[idx];
            let at = add(g.line[idx], add(mul(nn, o[0]), mul(bb, o[1])));
            let t = sub(g.line[idx], g.line[before]);
            Some((ci, at, if len(t) > 1e-12 { unit(t) } else { [0.0, 0.0, 1.0] }))
        })
        .collect();
    let centroid = mul(arrival.iter().fold([0.0; 3], |a, x| add(a, x.1)), 1.0 / arrival.len().max(1) as f64);
    let arriving: BTreeMap<usize, [f64; 2]> = arrival
        .iter()
        .map(|&(ci, at, t)| {
            let v = sub(at, centroid);
            let w = transport(sub(v, mul(t, dot(v, t))), t, [0.0, 0.0, 1.0]);
            (ci, [w[0], w[1]])
        })
        .collect();
    let (neck_packed, neck_r) = neck_packing(&head_cables, &radius, &arriving, inner - layout::CLEARANCE_M);
    let neck_off = neck_packed;
    let head = parts.iter().find(|p| p.id == "head").expect("head part");
    let head_bottom = head.pos_m[2] - head.size_m[2] / 2.0;
    if neck_r + layout::CLEARANCE_M > inner {
        findings.push(AssemblyFinding {
            id: "harness-neck-bore".into(),
            severity: FindingSeverity::Clash,
            text: format!(
                "The head's {} cables pack to Ø{:.1} mm; the innermost telescope tube's bore is Ø{:.1} mm (with {:.0} mm clearance they do not fit).",
                head_cables.len(),
                2000.0 * neck_r,
                2000.0 * inner,
                layout::CLEARANCE_M * 1000.0
            ),
            parts: vec!["neck_1".into(), "head".into()],
        });
    }

    // Each grommet's cables in its bore: packed (neck_packing) in the order they come up from below
    // the deck (their grid paths where they leave the grommet's head), each passing the deck
    // straight up its own place (grommet_run).
    let bore_places: Vec<BTreeMap<usize, [f64; 2]>> = holes
        .iter()
        .zip(&carries)
        .zip(&through)
        .map(|((h, g), m)| {
            let members: Vec<usize> = m.iter().copied().filter(|&ci| !solo[ci]).collect();
            if members.is_empty() {
                return BTreeMap::new();
            }
            let arriving: BTreeMap<usize, [f64; 2]> = members
                .iter()
                .filter_map(|&ci| {
                    let p = paths[ci].as_ref()?;
                    let at = |k: usize| grid.centre(p[k]);
                    let off = |q: V3| (q[0] - h.c[0]).hypot(q[1] - h.c[1]);
                    // The path's cell in the hole nearest its centre, then back along the side below the deck.
                    let k = (0..p.len()).filter(|&k| (at(k)[2] - deck_z).abs() <= grid.h).min_by(|&a, &b| off(at(a)).total_cmp(&off(at(b))))?;
                    let down: i64 = if k + 1 < p.len() && at(k + 1)[2] < at(k)[2] { 1 } else { -1 };
                    let mut j = k as i64;
                    while j + down >= 0 && ((j + down) as usize) < p.len() && off(at(j as usize)) <= g.head_m / 2.0 && at(j as usize)[2] > deck_z - 0.03 {
                        j += down;
                    }
                    let q = at(j as usize);
                    Some((ci, [q[0] - h.c[0], q[1] - h.c[1]]))
                })
                .collect();
            // Within the bore less the margin the grommet was sized with (layout::grommet_for), each cable
            // with the laying's gap round it (the runs are held, so they keep it as packed).
            let spaced: Vec<f64> = radius.iter().map(|r| r + LAY_GAP_M / 2.0).collect();
            neck_packing(&members, &spaced, &arriving, (g.bore_m - layout::GROMMET_BORE_MARGIN_M) / 2.0).0
        })
        .collect();

    // Each cable: lead, its segments with their offsets, lead (or the neck run).
    let mut outs: Vec<Option<CableOut>> = vec![None; cables.len()];
    let mut laying: Vec<Laying> = Vec::new();
    let body_travel = |b: &str| bodies.iter().find(|x| x.id == b).map(|x| x.neck_travel).unwrap_or(0.0);
    let wp = |b: &str, p: V3| AsmWaypoint { body: b.into(), pos_m: round4(p) };
    for (ci, c) in cables.iter().enumerate() {
        let r_c = route_bend(c);
        if both_head[ci] {
            // Inside the head (its internals are not laid out): camera at the front, serializer behind [D].
            let hb = head.body.as_str();
            let a = add(head.pos_m, [d.head_radius - 0.02, 0.0, 0.0]);
            let b = add(head.pos_m, [d.head_radius - 0.065, 0.0, -0.01]);
            let pts = vec![a, add(a, [-0.012, 0.0, 0.0]), add(b, [0.012, 0.0, 0.0]), b];
            let (line, tight) = fillet(&pts, r_c);
            let l = polyline_len(&line);
            outs[ci] = Some(CableOut { route: line.into_iter().map(|p| wp(hb, p)).collect(), tightest_bend_m: tight, bend_at: None, routed_bend_m: tight, length_m: l, length_full_m: l, through_neck: false });
            continue;
        }
        if inside[ci] {
            // A pack's own cable, inside its enclosure (the enclosure's inside is not laid out).
            let exit_x = |board: &str| -> Option<f64> {
                let x: f64 = cables.iter().zip(&ends).flat_map(|(cc, e)| (0..2).filter(move |&k| cc.ends[k].part == board && e[k].wall.is_some()).map(move |k| e[k].n[0])).sum();
                (x.abs() > 1e-9).then_some(x)
            };
            let (line, tight) = fillet(&pack_wiring(&lay, c, exit_x), r_c);
            let route: Vec<AsmWaypoint> = line.into_iter().map(|p| wp("base", p)).collect();
            let l = crate::assembly::route_length(bodies, &route);
            outs[ci] = Some(CableOut { route, tightest_bend_m: tight, bend_at: None, routed_bend_m: tight, length_m: l, length_full_m: l, through_neck: false });
            continue;
        }
        let Some(path) = &oriented[ci] else { panic!("harness: cable {} has no route", c.id) };
        let reversed = reversed[ci];
        let (start, finish) = if reversed { (1, 0) } else { (0, 1) };
        let mut pts: Vec<V3> = vec![ends[ci][start].s];
        pts.extend(ends[ci][start].via.iter().flatten());
        pts.push(ends[ci][start].s2);
        if solo[ci] {
            let raw: Vec<V3> = path.iter().map(|&cell| grid.centre(cell)).collect();
            let need = radius[ci] + layout::CLEARANCE_M;
            let raw = unjog(&grid, merge_collinear(&raw), r_c, need);
            let raw = simplify(&relax(&grid, &densify(&raw, grid.h), layout::CLEARANCE_M + 0.002), SIMPLIFY_M);
            let trimmed = raw.len().saturating_sub(2);
            pts.extend(raw.into_iter().skip(1).take(trimmed));
        } else {
            let walk = walks[ci].clone();
            // Each run in its packed place; within `lb` of a junction the cable moves from
            // its place in one run to its place in the next, through the junction itself.
            let mut prev: Option<(V3, V3, usize)> = None; // junction, offset there in the run before, its size
            for (sid, fwd) in walk {
                let g = &seg_geo[sid];
                let o = g.offset[&ci];
                let mut line: Vec<(V3, V3)> = g.line.iter().zip(&g.frames).map(|(&p, &(nn, bb))| (p, add(mul(nn, o[0]), mul(bb, o[1])))).collect();
                if !fwd {
                    line.reverse();
                }
                let lb = (2.0 * g.bundle_r).max(0.008).max(1.05 * r_c);
                let total: f64 = line.windows(2).map(|w| len(sub(w[1].0, w[0].0))).sum();
                let at = |s: f64| -> V3 {
                    let mut acc = 0.0;
                    for w in line.windows(2) {
                        let l = len(sub(w[1].0, w[0].0));
                        if acc + l >= s && l > 1e-12 {
                            let t = (s - acc) / l;
                            let p = add(w[0].0, mul(sub(w[1].0, w[0].0), t));
                            let off = add(w[0].1, mul(sub(w[1].1, w[0].1), t));
                            return add(p, off);
                        }
                        acc += l;
                    }
                    let last = line[line.len() - 1];
                    add(last.0, last.1)
                };
                // At a junction the cable sits in its slot of the larger run there (the merged
                // bundle), where every cable through the junction has a place of its own.
                if let Some((node, poff, pcount)) = prev {
                    let off = if segs[sid].cables.len() >= pcount { line[0].1 } else { poff };
                    pts.push(add(node, off));
                }
                if total > 2.0 * lb {
                    pts.push(at(lb));
                    let mut acc = 0.0;
                    for i in 1..line.len() - 1 {
                        acc += len(sub(line[i].0, line[i - 1].0));
                        if acc > lb && acc < total - lb {
                            pts.push(add(line[i].0, line[i].1));
                        }
                    }
                    pts.push(at(total - lb));
                } else {
                    pts.push(at(total / 2.0));
                }
                let last = line[line.len() - 1];
                prev = Some((last.0, last.1, segs[sid].cables.len()));
            }
        }
        let through_neck = to_head[ci].is_some();
        let mut neck_tail: Vec<AsmWaypoint> = Vec::new();
        if through_neck {
            let o = neck_off[&ci];
            pts.push([o[0], o[1], entry[2]]);
            pts.push([o[0], o[1], secs[0].2]);
            for (k, s) in secs.iter().enumerate().skip(1) {
                neck_tail.push(wp(&format!("neck_{}", k + 1), [o[0], o[1], s.2]));
            }
            neck_tail.push(wp(&head.body, [o[0], o[1], head_bottom + 0.005]));
        } else {
            pts.push(ends[ci][finish].s2);
            pts.extend(ends[ci][finish].via.iter().flatten().rev());
            pts.push(ends[ci][finish].s);
        }
        // Through each grommet it passes: straight up its place in the bore (bore_places), from below
        // the grommet to above it; the route's points in that run's reach are replaced by it.
        let mut runs: Vec<(V3, V3)> = Vec::new();
        for (k, (h, g)) in holes.iter().zip(&carries).enumerate() {
            let Some(o) = bore_places[k].get(&ci) else { continue };
            // Each side of the grommet the run goes on for the rounded turn into or out of it (its
            // tangent, R·tan(θ/2) for the turn θ toward the route's next point there), so the turn
            // ends outside the grommet; less where the space is not clear.
            let need_run = section_radius(&c.section) + layout::CLEARANCE_M;
            let axis = |z: f64| [h.c[0] + o[0], h.c[1] + o[1], z];
            let reach = g.head_m / 2.0;
            let most = g.height_m / 2.0 + r_c.max(GROMMET_RUN_M);
            let within = |q: &V3, lo_z: f64, hi_z: f64| q[2] >= lo_z && q[2] <= hi_z && (q[0] - h.c[0]).hypot(q[1] - h.c[1]) <= reach;
            let reach_side = |s: f64, next: Option<V3>| {
                let from = axis(deck_z + s * g.height_m / 2.0);
                let turn = next.map_or(std::f64::consts::FRAC_PI_2, |q| {
                    let v = sub(q, from);
                    (dot(v, [0.0, 0.0, s]) / len(v).max(1e-12)).clamp(-1.0, 1.0).acos()
                });
                let mut ext = (r_c * (turn / 2.0).tan()).clamp(GROMMET_RUN_M, r_c.max(GROMMET_RUN_M));
                while ext > GROMMET_RUN_M && !clear_line(&grid, from, axis(deck_z + s * (g.height_m / 2.0 + ext)), need_run) {
                    ext /= 2.0;
                }
                g.height_m / 2.0 + ext.max(GROMMET_RUN_M)
            };
            // Where the route crosses the deck nearest this grommet.
            let Some(j) = (0..pts.len() - 1)
                .filter(|&j| (pts[j][2] - deck_z) * (pts[j + 1][2] - deck_z) <= 0.0 && pts[j][2] != pts[j + 1][2])
                .min_by(|&a, &b| {
                    let at = |j: usize| {
                        let t = (deck_z - pts[j][2]) / (pts[j + 1][2] - pts[j][2]);
                        (pts[j][0] + t * (pts[j + 1][0] - pts[j][0]) - h.c[0]).hypot(pts[j][1] + t * (pts[j + 1][1] - pts[j][1]) - h.c[1])
                    };
                    at(a).total_cmp(&at(b))
                })
            else {
                continue;
            };
            let up = pts[j + 1][2] > pts[j][2];
            // The route's points in the longest run's reach go; the run's ends follow the points left either side.
            let inside = |q: &V3| within(q, deck_z - most, deck_z + most);
            let (mut a, mut b) = (j, j + 1);
            while a > 0 && inside(&pts[a]) {
                a -= 1;
            }
            while b + 1 < pts.len() && inside(&pts[b]) {
                b += 1;
            }
            let (below, above) = if up { (pts[a], pts[b]) } else { (pts[b], pts[a]) };
            let (down, up_len) = (reach_side(-1.0, Some(below)), reach_side(1.0, Some(above)));
            let (lo, hi) = (axis(deck_z - down), axis(deck_z + up_len));
            let run = if up { [lo, hi] } else { [hi, lo] };
            pts.splice(a + 1..b, run);
            runs.push((lo, hi));
        }
        // Simplify between the two plug backs (the leads' directions stay the plugs'), then round.
        let n = pts.len();
        let mut core = vec![pts[0]];
        core.extend(simplify(&pts[1..n - 1], CABLE_SIMPLIFY_M));
        core.push(pts[n - 1]);
        // The cable's tube against the solids, exactly (the grid's distances are 5 mm samples):
        // its own end parts are where it is meant to be within the touch check's window of each plug
        // (the plug, a bend and 5 mm), and the deck's cut holes are not in its solid.
        let r_tube = radius[ci];
        let mut own = own_parts(c, &ends[ci], r_tube);
        // A cable through a grommet lies against its head and barrel (its bore in the deck holds it: GROMMET_BORE).
        own.extend(grommet_own(&holes, &carries, &through, ci, r_tube));
        let tube_free = |a: V3, b: V3, rr: f64| {
            let l = len(sub(b, a));
            let t = if l > 1e-12 { mul(sub(b, a), 1.0 / l) } else { [1.0, 0.0, 0.0] };
            let steps = (l / 0.002).ceil().max(1.0) as usize;
            (0..=steps).all(|k| {
                let q = add(a, mul(sub(b, a), k as f64 / steps as f64));
                let skip = |p: &LayoutPart| own.iter().any(|(id, at, win)| p.id == id && len(sub(q, *at)) < *win);
                tube_touches(&solids, q, t, rr, skip).is_empty()
            })
        };
        // Room for the cable's radius: drop corners too close together where the straight line past
        // them is clear (the router's clearance on the grid, and the tube with half that, exactly).
        let need = r_tube + layout::CLEARANCE_M;
        // A shortcut never crosses the deck at a grommet but up the cable's run there.
        let keeps_runs = |a: V3, b: V3| {
            runs.iter().all(|&(lo, hi)| {
                if (a[2] - deck_z) * (b[2] - deck_z) >= 0.0 || (a == lo && b == hi) || (a == hi && b == lo) {
                    return true;
                }
                let t = (deck_z - a[2]) / (b[2] - a[2]);
                (a[0] + t * (b[0] - a[0]) - lo[0]).hypot(a[1] + t * (b[1] - a[1]) - lo[1]) > layout::DECK_GROMMET_SIZES[layout::DECK_GROMMET_SIZES.len() - 1].head_m / 2.0
            })
        };
        let eased = ease_corners(merge_collinear(&core), r_c, 2, |a, b| keeps_runs(a, b) && clear_line(&grid, a, b, need) && tube_free(a, b, r_tube + layout::CLEARANCE_M / 2.0));
        // Round each corner as wide as the cable wants and the space allows: an arc that would
        // enter a solid is drawn tighter.
        let (line, routed_bend) = fillet_in(&eased, r_c, |arc: &[V3]| arc.windows(2).all(|w| tube_free(w[0], w[1], r_tube)));
        // Only the plug backs stay where routed (leads lie like the rest of the cable); a head cable keeps
        // its run up the neck's fixed tube, from the tube's foot (below it, the turn into the bore lies
        // like the rest of the cable).
        // An end through a gland keeps its run from the plug back out of the gland as routed.
        let gland_run = |e: &EndGeo| if e.via.is_some() { e.wall.as_ref().map_or(0.0, |w| w.1) } else { 0.0 };
        let fix_head = gland_run(&ends[ci][start]);
        let fix_tail = if through_neck { secs[0].2 - foot } else { gland_run(&ends[ci][finish]) };
        laying.push(Laying { ci, line, tail: neck_tail, reversed, through_neck, fix_head, fix_tail, routed_bend, own, runs });
    }

    // Lay the cables: push apart wherever two pass through each other, keep each smooth and clear of the solids.
    lay_cables(&grid, &solids, &mut laying, &radius_of_tube(cables), &cables.iter().map(route_bend).collect::<Vec<_>>());
    for l in laying {
        let c = &cables[l.ci];
        let (tight, at, total) = tightest_bend(&l.line, route_bend(c), l.fix_head, l.fix_tail);
        // The laid line starts at the cable's first end unless the route was reversed.
        let first = usize::from(l.reversed);
        let bend_at = if at <= total / 2.0 { (first, at) } else { (1 - first, total - at) };
        let line = simplify(&l.line, CABLE_SIMPLIFY_M);
        let mut route: Vec<AsmWaypoint> = line.iter().map(|&p| wp("base", p)).collect();
        route.extend(l.tail);
        if l.reversed {
            route.reverse();
        }
        let length_m = crate::assembly::route_length(bodies, &route);
        let full: Vec<AsmWaypoint> =
            route.iter().map(|w| AsmWaypoint { body: w.body.clone(), pos_m: add(w.pos_m, [0.0, 0.0, body_travel(&w.body) * (d.neck_max - neck)]) }).collect();
        let length_full_m = crate::assembly::route_length(bodies, &full);
        outs[l.ci] = Some(CableOut { route, tightest_bend_m: tight, bend_at: tight.is_finite().then_some(bend_at), routed_bend_m: l.routed_bend, length_m, length_full_m, through_neck: l.through_neck });
    }
    let outs: Vec<CableOut> = outs.into_iter().enumerate().map(|(ci, o)| o.unwrap_or_else(|| panic!("harness: cable {} was not laid", cables[ci].id))).collect();

    // Clips along every bundle run on a base body, fixed to a deck within reach or tied round the bundle.
    let mounts: Vec<&LayoutPart> = MOUNTS.iter().filter_map(|m| lay.iter().find(|p| p.id == *m)).collect();
    let mut clips: Vec<AsmClip> = Vec::new();
    for (sid, g) in seg_geo.iter().enumerate() {
        let total = polyline_len(&g.line);
        if total < 0.04 {
            continue;
        }
        let n = ((total / CLIP_PITCH_M).floor() as usize).max(1);
        let ids: Vec<String> = segs[sid].cables.iter().map(|&c| cables[c].id.clone()).collect();
        for k in 0..n {
            let s_at = (k as f64 + 0.5) * total / n as f64;
            let (p, t) = point_at(&g.line, s_at);
            let mut best: Option<(f64, &LayoutPart, V3)> = None;
            for m in &mounts {
                let (lo, hi) = m.solid.aabb();
                let r = (hi[0] - lo[0]) / 2.0;
                if p[0].hypot(p[1]) > r - 0.005 || !m.contains([p[0], p[1], (lo[2] + hi[2]) / 2.0]) {
                    continue;
                }
                for (face, nrm) in [(hi[2], [0.0, 0.0, 1.0]), (lo[2], [0.0, 0.0, -1.0])] {
                    let gap = (p[2] - face) * nrm[2];
                    if gap > 0.0 && gap <= g.bundle_r + CLIP_REACH_M && best.as_ref().is_none_or(|b| gap < b.0) {
                        best = Some((gap, *m, nrm));
                    }
                }
            }
            let (mount, normal, kind) = match best {
                Some((_, m, nrm)) => (Some(m.id.to_string()), Some(nrm), "tie mount screwed to the plate + cable tie"),
                None => (None, None, "cable tie round the bundle"),
            };
            clips.push(AsmClip {
                id: format!("clip-{}", clips.len() + 1),
                body: "base".into(),
                pos_m: round4(p),
                axis: round4(t),
                mount_normal: normal,
                mount,
                cables: ids.clone(),
                bundle_diameter_m: (2e4 * g.bundle_r).round() / 1e4,
                kind: kind.into(),
                tag: NumberTag::Design,
                source: format!("harness rule [D]: a clip every ≤ {:.0} mm of bundle, fixed to a deck within {:.0} mm", CLIP_PITCH_M * 1000.0, CLIP_REACH_M * 1000.0),
            });
        }
    }

    // Grommets: the holes the second pass crossed the deck at, each carrying its grommet (above).
    let mut grommets = Vec::new();
    let mut pending: Vec<String> = Vec::new();
    let mut recut: Vec<String> = Vec::new();
    for (k, (h, c)) in holes.iter().zip(&hole_c).enumerate() {
        let members: Vec<usize> = through[k].iter().copied().collect();
        if members.is_empty() {
            continue;
        }
        let (_, rr) = packing(&members);
        let hole_d = 2.0 * (rr + GROMMET_WALL_M + layout::CLEARANCE_M);
        let mut largest: Option<(f64, String)> = None;
        for &ci in &members {
            let pl = &cables[ci].ends;
            if pl.iter().any(|e| e.plug.after_routing) {
                continue;
            }
            let smaller = pl.iter().map(|e| (e.plug.size_m[1].hypot(e.plug.size_m[2]), e.plug.kind.clone())).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
            if largest.as_ref().is_none_or(|l| smaller.0 > l.0) {
                largest = Some((smaller.0, format!("{} ({})", smaller.1, cables[ci].id)));
            }
        }
        let cut = !deck.contains(*c);
        let (need, _) = grommet_needed(cables, &through[k]);
        let carries = carries[k];
        let id = format!("grommet-{}", grommets.len() + 1);
        let at = format!("({:.0}, {:.0}) mm", c[0] * 1e3, c[1] * 1e3);
        if !cut {
            let instead = h.replaces.map(|r| format!(", in place of the cut hole at ({:.0}, {:.0}) mm, whose head has no room", r[0] * 1e3, r[1] * 1e3)).unwrap_or_default();
            pending.push(format!("{id} {} at {at} for {} cables{instead}", carries.part, members.len()));
        } else if h.record.is_some_and(|r| r.bore_m + 1e-12 < need.bore_m) {
            recut.push(format!("{id} at {at}, cut for {} and needing {}", h.record.map(|r| r.part).unwrap_or_default(), need.part));
        }
        grommets.push(AsmGrommet {
            id,
            part: DECK.into(),
            body: "base".into(),
            pos_m: round4(*c),
            axis: [0.0, 0.0, 1.0],
            hole_diameter_m: (hole_d * 1e4).round() / 1e4,
            cables: members.iter().map(|&i| cables[i].id.clone()).collect(),
            cut_in_part: cut,
            tag: NumberTag::Design,
            source: format!(
                "harness router [D]: bundle Ø{:.1} mm + {:.0} mm grommet wall + {:.0} mm clearance; largest pre-terminated plug that must pass: {}; carries a {} (layout::grommet_for, its head clear: layout::grommet_blocked)",
                2000.0 * rr,
                GROMMET_WALL_M * 1000.0,
                layout::CLEARANCE_M * 1000.0,
                largest.map(|l| format!("{:.1} mm across, {}", l.0 * 1000.0, l.1)).unwrap_or_else(|| "none (every cable through has a crimp end fitted after routing)".into()),
                carries.part
            ),
        });
    }
    // The record's holes the harness does not pass (their heads have no room; their cables cross elsewhere).
    let unused: Vec<String> = layout::DECK_GROMMETS_M
        .iter()
        .filter(|(c, _)| !grommets.iter().any(|g| (g.pos_m[0] - c[0]).hypot(g.pos_m[1] - c[1]) < 1e-6))
        .map(|(c, _)| format!("({:.0}, {:.0}) mm", c[0] * 1e3, c[1] * 1e3))
        .collect();
    if !pending.is_empty() || !recut.is_empty() || !unused.is_empty() {
        let mut text = Vec::new();
        if !pending.is_empty() {
            text.push(format!("The upper deck needs {} grommeted holes for the harness, not yet cut in its record: {}.", pending.len(), pending.join("; ")));
        }
        if !recut.is_empty() {
            text.push(format!("Holes cut too small for their bundles: {}.", recut.join("; ")));
        }
        if !unused.is_empty() {
            text.push(format!("The record's holes at {} carry no cable (filled in the router's deck).", unused.join(", ")));
        }
        findings.push(AssemblyFinding { id: "harness-grommets-pending".into(), severity: FindingSeverity::Open, text: text.join(" "), parts: vec![DECK.into()] });
    }
    findings.extend(enclosure_entries(&lay, parts, cables, &ends, &radius));

    // Every finished cable against the layout's solids.
    let mut touch: BTreeMap<String, (BTreeSet<String>, f64)> = BTreeMap::new();
    for (ci, (c, out)) in cables.iter().zip(&outs).enumerate() {
        // A pack's own cable is inside its enclosure, whose inside is not laid out.
        if both_head[ci] || inside[ci] {
            continue;
        }
        let pts: Vec<V3> = out.route.iter().filter(|w| w.body == "base").map(|w| w.pos_m).collect();
        let r = radius[ci];
        let total = polyline_len(&pts);
        let own_grommets = grommet_own(&holes, &carries, &through, ci, r);
        // The route runs from end 0 to end 1 (a head cable's base points end at its base end either way):
        // each own part's window (own_parts) along the cable from the end it belongs to.
        let own: Vec<(String, f64, bool)> = (0..2)
            .flat_map(|s| {
                let mut v = vec![(c.ends[s].part.clone(), c.ends[s].plug.size_m[0] + route_bend(c) + 0.005, s == 0)];
                if let Some((id, dist)) = &ends[ci][s].wall {
                    v.push((id.clone(), dist + r + 0.005, s == 0));
                    if ends[ci][s].via.is_some() {
                        v.push((PACK_GLAND.to_string(), dist + r + 0.005, s == 0));
                    }
                }
                v
            })
            .collect();
        let mut s_acc = 0.0;
        for w in pts.windows(2) {
            let seg = sub(w[1], w[0]);
            let l = len(seg);
            if l < 1e-9 {
                continue;
            }
            let t = mul(seg, 1.0 / l);
            let steps = (l / 0.002).ceil() as usize;
            for k in 0..=steps {
                let s_here = s_acc + l * k as f64 / steps as f64;
                let q = add(w[0], mul(seg, k as f64 / steps as f64));
                // The deck is cut for its grommets (lay_cut): a cable through a grommet is in its hole.
                let skip = |p: &LayoutPart| {
                    own.iter().any(|(id, win, first)| p.id == id && if *first { s_here < *win } else { total - s_here < *win })
                        || own_grommets.iter().any(|(id, at, win)| p.id == id && len(sub(q, *at)) < *win)
                };
                // A flat cable near an end is a ribbon in its connector's orientation (ribbon_window);
                // elsewhere its width is a tube's diameter, whatever way it lies.
                let ribbon = match c.section {
                    CableSection::Flat { width_m, thickness_m } => {
                        let win = ribbon_window(c);
                        let side = if s_here < win { Some(0) } else if total - s_here < win { Some(1) } else { None };
                        side.map(|k| (ends[ci][k].w, width_m / 2.0, thickness_m / 2.0))
                    }
                    CableSection::Round { .. } => None,
                };
                let hits = match ribbon {
                    Some((wdir, wh, th)) => ribbon_touches(&solids, q, t, wdir, wh, th, skip),
                    None => tube_touches(&solids, q, t, r, skip),
                };
                for p in hits {
                    let e = touch.entry(p.id.to_string()).or_insert((BTreeSet::new(), 0.0));
                    e.0.insert(c.id.clone());
                }
            }
            s_acc += l;
        }
    }
    for (part, (ids, _)) in &touch {
        let label = lay_cut.iter().find(|p| p.id == part).map(|p| p.label).unwrap_or(part.as_str());
        findings.push(AssemblyFinding {
            id: format!("harness-touches-{part}"),
            severity: FindingSeverity::Clash,
            text: format!("{} cable(s) touch the {} as routed (the router keeps {:.0} mm where the space allows): {}.", ids.len(), label, layout::CLEARANCE_M * 1000.0, ids.iter().cloned().collect::<Vec<_>>().join(", ")),
            parts: vec![part.clone()],
        });
    }
    let tight: Vec<String> = cables
        .iter()
        .zip(&outs)
        .filter(|(c, o)| o.tightest_bend_m < c.min_bend_m - 1e-6)
        .map(|(c, o)| {
            // Where: the end it is nearest and how far along; and whether the route itself or the laying made it.
            let at = o.bend_at.map(|(e, s)| format!(", {:.0} mm from its {} end", s * 1000.0, c.ends[e].part)).unwrap_or_default();
            let cause = if o.routed_bend_m < c.min_bend_m - 1e-6 { format!("routed R {:.1} mm", o.routed_bend_m * 1000.0) } else { "routed at its radius, tightened by the laying".to_string() };
            format!("{} R {:.1} mm < {:.1} mm{} ({})", c.id, o.tightest_bend_m * 1000.0, c.min_bend_m * 1000.0, at, cause)
        })
        .collect();
    if !tight.is_empty() {
        // Where the router could not keep a cable's radius in the space it found: a harness
        // drawing lays these by hand, so it is a number to settle, not a clash of the layout.
        findings.push(AssemblyFinding {
            id: "harness-bends".into(),
            severity: FindingSeverity::Open,
            text: format!(
                "{} cables bend tighter than their minimum at their tightest corner as the router lays them (to lay by hand in the harness drawing): {}.",
                tight.len(),
                tight.join("; ")
            ),
            parts: vec![],
        });
    }
    // Cables crossing each other (a flat cable counted by its thickness: it lies flat), outside the
    // enclosures their ends sit in (crossing_route).
    let base_routes: Vec<Vec<V3>> = outs
        .iter()
        .zip(cables)
        .map(|(o, c)| crossing_route(&o.route.iter().filter(|w| w.body == "base").map(|w| w.pos_m).collect::<Vec<_>>(), [c.ends[0].part.as_str(), c.ends[1].part.as_str()], &lay))
        .collect();
    let crossed = crossings(&base_routes, &radius_of_tube(cables));
    if !crossed.is_empty() {
        let deepest = crossed.iter().map(|x| x.2).fold(0.0, f64::max);
        let list: Vec<String> = crossed.iter().map(|&(a, b, p)| format!("{}/{} {:.1} mm", cables[a].id, cables[b].id, p * 1000.0)).collect();
        findings.push(AssemblyFinding {
            id: "harness-crossings".into(),
            severity: FindingSeverity::Clash,
            text: format!(
                "{} cable pairs pass through each other as routed (deepest {:.1} mm; cables in one bundle touch, which is no crossing): {}.",
                crossed.len(),
                deepest * 1000.0,
                list.join(", ")
            ),
            parts: vec![],
        });
    }
    Harness {
        cables: outs,
        clips,
        grommets,
        findings,
        neck: NeckRun { cables: head_cables.iter().map(|&i| cables[i].id.clone()).collect(), bundle_diameter_m: 2.0 * neck_r, bore_diameter_m: 2.0 * inner },
    }
}

/// A cable's base-body centreline while the harness is laid.
struct Laying {
    ci: usize,
    /// From the base end; for a head cable it ends at the top of the fixed neck tube.
    line: Vec<V3>,
    /// The rest of a head cable's route (the moving neck sections and the head).
    tail: Vec<AsmWaypoint>,
    reversed: bool,
    through_neck: bool,
    /// Arc length held fixed at the start (the lead) and at the end (the far lead or the neck run).
    fix_head: f64,
    fix_tail: f64,
    /// Tightest radius of the line as rounded, before the laying moved it.
    routed_bend: f64,
    /// Its own end parts, each with its plug back and the window by it where the cable may touch the part.
    own: Vec<(String, V3, f64)>,
    /// Its straight runs up the grommets' bores, held as routed.
    runs: Vec<(V3, V3)>,
}

/// How far past each end of its grommet a cable runs straight up the bore [D].
const GROMMET_RUN_M: f64 = 0.002;

/// Sample spacing of the laying [D].
const LAY_STEP_M: f64 = 0.002;
/// Iterations of the laying, and the gap it leaves between touching cables [D].
const LAY_ITERS: usize = 200;
const LAY_GAP_M: f64 = 0.0003;
/// The settling after the laying: rounds of the contacts and the exact solids alone (no
/// smoothing, no stiffness), each solid push LAY_PUSH_STEP_M at a time, at most LAY_PUSH_STEPS
/// a round [D].
const LAY_SETTLE_ITERS: usize = 60;
const LAY_PUSH_STEP_M: f64 = 0.000_25;
const LAY_PUSH_STEPS: usize = 8;
/// The settling keeps each tube this much further off the solids than its radius: the room the
/// chord between two samples takes round a solid's edge (2 mm samples on a 2 mm radius sag
/// 0.25 mm), the route's simplification (CABLE_SIMPLIFY_M) and its rounding to 0.1 mm [D].
const LAY_ROUND_MARGIN_M: f64 = 0.000_5;
/// In a grommet's bore, where the cable runs straight, only the simplification's and the
/// rounding's [D].
const LAY_BORE_MARGIN_M: f64 = 0.000_2;

/// Each cable's tube radius for the laying and the crossing check (a flat cable by its thickness: it lies flat).
fn radius_of_tube(cables: &[CableIn]) -> Vec<f64> {
    cables
        .iter()
        .map(|c| match c.section {
            CableSection::Round { diameter_m } => diameter_m / 2.0,
            CableSection::Flat { thickness_m, .. } => thickness_m / 2.0,
        })
        .collect()
}

/// Lay the routed cables as they would lie (position-based relaxation): wherever two
/// cables' tubes overlap they are pushed apart until they just touch; each cable is
/// smoothed along its length; a cable pushed toward a solid is moved back out along the
/// clearance gradient (a grommet's body among the solids: a cable through it keeps to its
/// bore). The leads and the neck run stay as routed.
fn lay_cables(grid: &Grid, solids: &[(&LayoutPart, (V3, V3))], laying: &mut [Laying], radius: &[f64], bend: &[f64]) {
    // Resample every line at LAY_STEP_M; mark the fixed samples.
    struct S {
        p: Vec<V3>,
        fixed: Vec<bool>,
        r: f64,
        /// The radius it is routed at: the laying does not bend it tighter where it can help it.
        bend: f64,
        own: Vec<(String, V3, f64)>,
    }
    let mut s: Vec<S> = laying
        .iter()
        .map(|l| {
            let p = densify(&l.line, LAY_STEP_M);
            let total = polyline_len(&p);
            let mut acc = 0.0;
            let mut fixed: Vec<bool> = (0..p.len())
                .map(|i| {
                    if i > 0 {
                        acc += len(sub(p[i], p[i - 1]));
                    }
                    acc <= l.fix_head + 1e-9 || total - acc <= l.fix_tail + 1e-9
                })
                .collect();
            // Up each grommet's bore: the samples on its straight run are held as routed.
            for (q, f) in p.iter().zip(fixed.iter_mut()) {
                if l.runs.iter().any(|&(a, b)| q[2] >= a[2].min(b[2]) && q[2] <= a[2].max(b[2]) && (q[0] - a[0]).hypot(q[1] - a[1]) < 1e-6) {
                    *f = true;
                }
            }
            S { p, fixed, r: radius[l.ci], bend: bend[l.ci], own: l.own.clone() }
        })
        .collect();
    let rmax = s.iter().map(|x| x.r).fold(0.001, f64::max);
    let cell = 2.0 * rmax + LAY_GAP_M;
    // Every pair of samples (cable a, sample i; cable b > a, sample j) in neighbouring cells of a grid of
    // `cell`, hashed from the positions as they are when it is called, in one fixed order.
    fn near_pairs(s: &[S], cell: f64) -> Vec<(usize, usize, usize, usize)> {
        let key = |q: V3| -> [i64; 3] { q.map(|v| (v / cell).floor() as i64) };
        let mut hash: BTreeMap<[i64; 3], Vec<(usize, usize)>> = BTreeMap::new();
        for (a, x) in s.iter().enumerate() {
            for (i, &q) in x.p.iter().enumerate() {
                hash.entry(key(q)).or_default().push((a, i));
            }
        }
        let mut pairs = Vec::new();
        for (k, list) in &hash {
            for dz in -1..=1 {
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let Some(other) = hash.get(&[k[0] + dx, k[1] + dy, k[2] + dz]) else { continue };
                        for &(a, i) in list {
                            pairs.extend(other.iter().filter(|&&(b, _)| b > a).map(|&(b, j)| (a, i, b, j)));
                        }
                    }
                }
            }
        }
        pairs
    }
    // Two samples' overlap at their positions now: (a's sample, b's sample, the gap to close, the direction
    // from b to a), or None when their tubes (with the laying gap) do not overlap.
    fn overlap(s: &[S], a: usize, i: usize, b: usize, j: usize) -> Option<(V3, V3, f64, V3)> {
        let (pa, pb) = (s[a].p[i], s[b].p[j]);
        let want = s[a].r + s[b].r + LAY_GAP_M;
        let v = sub(pa, pb);
        let dd = len(v);
        if dd >= want {
            return None;
        }
        let dir = if dd > 1e-9 { mul(v, 1.0 / dd) } else { perp_up(unit(sub(s[a].p[(i + 1).min(s[a].p.len() - 1)], pa))) };
        Some((pa, pb, want - dd, dir))
    }
    // Every sample's push out of the other cables' tubes (summed, with the count of contacts).
    fn contacts(s: &[S], cell: f64) -> Vec<Vec<(V3, f64)>> {
        let mut push: Vec<Vec<(V3, f64)>> = s.iter().map(|x| vec![([0.0; 3], 0.0); x.p.len()]).collect();
        for (a, i, b, j) in near_pairs(s, cell) {
            let Some((_, _, gap, dir)) = overlap(s, a, i, b, j) else { continue };
            // Shared between two free samples; all of it to the free one against a fixed one.
            let (fa, fb) = (s[a].fixed[i], s[b].fixed[j]);
            let share = if fa || fb { 1.0 } else { 0.5 };
            let corr = gap * share;
            if !fa {
                push[a][i].0 = add(push[a][i].0, mul(dir, corr));
                push[a][i].1 += 1.0;
            }
            if !fb {
                push[b][j].0 = add(push[b][j].0, mul(dir, -corr));
                push[b][j].1 += 1.0;
            }
        }
        push
    }
    // The settling's contacts: each overlap resolved as it is found (Gauss-Seidel), shared between two
    // free samples, all of it to the free one against a fixed one.
    fn settle_contacts(s: &mut [S], cell: f64) {
        for (a, i, b, j) in near_pairs(s, cell) {
            let (fa, fb) = (s[a].fixed[i], s[b].fixed[j]);
            if fa && fb {
                continue;
            }
            let Some((pa, pb, gap, dir)) = overlap(s, a, i, b, j) else { continue };
            let (wa, wb) = match (fa, fb) {
                (true, _) => (0.0, 1.0),
                (_, true) => (1.0, 0.0),
                _ => (0.5, 0.5),
            };
            s[a].p[i] = add(pa, mul(dir, gap * wa));
            s[b].p[j] = add(pb, mul(dir, -gap * wb));
        }
    }
    for iter in 0..LAY_ITERS {
        // The exact tube test (costly) every few iterations, and at each of the last ones, where the cables settle.
        let exact = iter % 5 == 0 || iter + 50 >= LAY_ITERS;
        let push = contacts(&s, cell);
        for (x, pu) in s.iter_mut().zip(&push) {
            for i in 0..x.p.len() {
                if !x.fixed[i] && pu[i].1 > 0.0 {
                    x.p[i] = add(x.p[i], mul(pu[i].0, 1.0 / pu[i].1));
                }
            }
            // Smooth along the cable (it is a cable, not a chain of beads), then keep it off the solids.
            let old = x.p.clone();
            for i in 1..x.p.len().saturating_sub(1) {
                if !x.fixed[i] {
                    let mid = mul(add(old[i - 1], old[i + 1]), 0.5);
                    x.p[i] = add(old[i], mul(sub(mid, old[i]), 0.25));
                }
            }
            // Its stiffness: where the circle through the samples half a routing radius either side
            // (the bends finding's measure) is tighter than that radius, the sample is drawn toward
            // the chord between them, in proportion to the shortfall; not in the last iterations, where
            // the contacts and the solids settle the cables.
            let k = ((0.5 * x.bend / LAY_STEP_M).round() as usize).max(2);
            let old = x.p.clone();
            let stiff_end = if iter + 20 >= LAY_ITERS { 0 } else { x.p.len().saturating_sub(k) };
            for i in k..stiff_end {
                if x.fixed[i] {
                    continue;
                }
                let (a, b, c) = (old[i - k], old[i], old[i + k]);
                let area = len(cross(sub(b, a), sub(c, a))) / 2.0;
                if area < 1e-14 {
                    continue;
                }
                let r = len(sub(b, a)) * len(sub(c, b)) * len(sub(c, a)) / (4.0 * area);
                if r < x.bend {
                    let mid = mul(add(a, c), 0.5);
                    let q = add(b, mul(sub(mid, b), 0.25 * (1.0 - r / x.bend)));
                    // Only where the straighter place keeps the tube out of the solids (a bend
                    // round a solid's edge stays where the solid is).
                    let near = clearance_at(grid, q) < x.r + layout::CLEARANCE_M * 1.5;
                    let skip = |p: &LayoutPart| x.own.iter().any(|(id, at, win)| p.id == *id && len(sub(q, *at)) < *win);
                    if !near || tube_touches(solids, q, unit(sub(c, a)), x.r + LAY_GAP_M, skip).is_empty() {
                        x.p[i] = q;
                    }
                }
            }
            let need = x.r + layout::CLEARANCE_M / 2.0;
            let n = x.p.len();
            for i in 0..n {
                if x.fixed[i] {
                    continue;
                }
                let d = clearance_at(grid, x.p[i]);
                // Within reach of a solid the grid's 5 mm distances are not exact: the tube itself is
                // tested against the solids (its own end parts by its plugs aside).
                let touching = exact && d < need + layout::CLEARANCE_M && {
                    let t = unit(sub(x.p[(i + 1).min(n - 1)], x.p[i.saturating_sub(1)]));
                    let q = x.p[i];
                    let skip = |p: &LayoutPart| x.own.iter().any(|(id, at, win)| p.id == *id && len(sub(q, *at)) < *win);
                    !tube_touches(solids, q, t, x.r, skip).is_empty()
                };
                let e = grid.h / 2.0;
                if touching {
                    // Out of the solids it is in, the way the exact test finds (a grommet's body is not on the grid).
                    let t = unit(sub(x.p[(i + 1).min(n - 1)], x.p[i.saturating_sub(1)]));
                    let q = x.p[i];
                    let skip = |p: &LayoutPart| x.own.iter().any(|(id, at, win)| p.id == *id && len(sub(q, *at)) < *win);
                    if let Some(dir) = tube_push(solids, grid, q, t, x.r, skip) {
                        x.p[i] = add(q, mul(dir, e / 4.0));
                    }
                } else if d < need {
                    let g = [0, 1, 2].map(|k| {
                        let (mut a, mut b) = (x.p[i], x.p[i]);
                        a[k] += e;
                        b[k] -= e;
                        (clearance_at(grid, a) - clearance_at(grid, b)) / (2.0 * e)
                    });
                    if len(g) > 1e-6 {
                        x.p[i] = add(x.p[i], mul(unit(g), (need - d).min(e)));
                    }
                }
            }
        }
    }
    // Settle: the contacts, then each tube out of the solids it enters, tested exactly with the
    // rounding's margin (tube_push); no smoothing, so the cables end where these leave them.
    for _ in 0..LAY_SETTLE_ITERS {
        settle_contacts(&mut s, cell);
        for x in s.iter_mut() {
            let n = x.p.len();
            for i in 0..n {
                if x.fixed[i] {
                    continue;
                }
                let t = unit(sub(x.p[(i + 1).min(n - 1)], x.p[i.saturating_sub(1)]));
                for _ in 0..LAY_PUSH_STEPS {
                    let q = x.p[i];
                    let own = |p: &LayoutPart| x.own.iter().any(|(id, at, win)| p.id == *id && len(sub(q, *at)) < *win);
                    // The solids at the sampling's margin; a grommet's ring in the deck, where the cable
                    // runs straight up its bore, at the rounding's.
                    let push = tube_push(solids, grid, q, t, x.r + LAY_ROUND_MARGIN_M, |p| own(p) || p.id == GROMMET_BORE)
                        .or_else(|| tube_push(solids, grid, q, t, x.r + LAY_BORE_MARGIN_M, |p| own(p) || p.id != GROMMET_BORE));
                    match push {
                        Some(dir) => x.p[i] = add(q, mul(dir, LAY_PUSH_STEP_M)),
                        None => break,
                    }
                }
            }
        }
    }
    // Last, the solids alone, until no free sample's tube is within the margin of one: the contacts
    // keep the gap the settling left them (LAY_GAP_M), against CROSS_TOL_M.
    for x in s.iter_mut() {
        let n = x.p.len();
        for i in 0..n {
            if x.fixed[i] {
                continue;
            }
            let t = unit(sub(x.p[(i + 1).min(n - 1)], x.p[i.saturating_sub(1)]));
            for _ in 0..4 * LAY_PUSH_STEPS {
                let q = x.p[i];
                let own = |p: &LayoutPart| x.own.iter().any(|(id, at, win)| p.id == *id && len(sub(q, *at)) < *win);
                let push = tube_push(solids, grid, q, t, x.r + LAY_ROUND_MARGIN_M, |p| own(p) || p.id == GROMMET_BORE)
                    .or_else(|| tube_push(solids, grid, q, t, x.r + LAY_BORE_MARGIN_M, |p| own(p) || p.id != GROMMET_BORE));
                match push {
                    Some(dir) => x.p[i] = add(q, mul(dir, LAY_PUSH_STEP_M / 2.0)),
                    None => break,
                }
            }
        }
    }
    for (l, x) in laying.iter_mut().zip(s) {
        l.line = x.p;
    }
}

/// The tightest bend of a laid cable outside its fixed ends: the smallest radius of the
/// circle through three samples half a routing radius apart (wide enough that the
/// laying's sampling does not read as a bend).
fn tightest_bend(p: &[V3], r_route: f64, fix_head: f64, fix_tail: f64) -> (f64, f64, f64) {
    let n = p.len();
    let k = ((0.5 * r_route / LAY_STEP_M).round() as usize).max(2);
    let total = polyline_len(p);
    if n < 2 * k + 1 {
        return (f64::INFINITY, 0.0, total);
    }
    let mut s = vec![0.0; n];
    for i in 1..n {
        s[i] = s[i - 1] + len(sub(p[i], p[i - 1]));
    }
    let (mut tight, mut at) = (f64::INFINITY, 0.0);
    for i in k..n - k {
        if s[i] < fix_head || total - s[i] < fix_tail {
            continue;
        }
        let (a, b, c) = (p[i - k], p[i], p[i + k]);
        let area = len(cross(sub(b, a), sub(c, a))) / 2.0;
        if area > 1e-14 {
            let r = len(sub(b, a)) * len(sub(c, b)) * len(sub(c, a)) / (4.0 * area);
            if r < tight {
                (tight, at) = (r, s[i]);
            }
        }
    }
    // The radius, and where it is: arc length from the line's start, of a line `total` long.
    (tight, at, total)
}

/// The part of a cable's base route the crossing rule checks: its points outside the enclosures
/// its end parts sit in (a pack's box, whose inside, like the cells-to-BMS wiring, is not laid out:
/// its runs from the BMS to the glands are drawn straight).
pub fn crossing_route(route: &[V3], end_parts: [&str; 2], lay: &[LayoutPart]) -> Vec<V3> {
    let encl: Vec<&LayoutPart> = end_parts.iter().filter_map(|id| enclosure_of(lay, id)).collect();
    let inside = |q: V3| encl.iter().any(|e| e.solid.contains(q));
    if encl.is_empty() {
        return route.to_vec();
    }
    // Each run cut where it leaves or enters an enclosure (bisected to 1 µm).
    let edge = |a: V3, b: V3| {
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..40 {
            let m = (lo + hi) / 2.0;
            if inside(add(a, mul(sub(b, a), m))) == inside(a) {
                lo = m;
            } else {
                hi = m;
            }
        }
        add(a, mul(sub(b, a), (lo + hi) / 2.0))
    };
    let mut out: Vec<V3> = Vec::new();
    for (k, &q) in route.iter().enumerate() {
        if k > 0 && inside(route[k - 1]) != inside(q) {
            out.push(edge(route[k - 1], q));
        }
        if !inside(q) {
            out.push(q);
        }
    }
    out
}

/// How far two cables' tubes may interpenetrate before they count as crossing: cables packed
/// in one bundle touch (their centres the sum of their radii apart), which is no crossing;
/// the tolerance covers the 1 mm sampling of the check [D].
pub const CROSS_TOL_M: f64 = 0.0003;

/// Pairs of cables whose tubes interpenetrate by more than CROSS_TOL_M somewhere, with the
/// deepest interpenetration (m). `routes` are centrelines, `radius` each tube's radius.
pub fn crossings(routes: &[Vec<V3>], radius: &[f64]) -> Vec<(usize, usize, f64)> {
    let cell = 2.0 * radius.iter().copied().fold(0.001, f64::max);
    let key = |q: V3| -> [i64; 3] { q.map(|v| (v / cell).floor() as i64) };
    let mut hash: BTreeMap<[i64; 3], Vec<(usize, V3)>> = BTreeMap::new();
    for (ci, r) in routes.iter().enumerate() {
        for w in r.windows(2) {
            let l = len(sub(w[1], w[0]));
            let n = (l / 0.001).ceil().max(1.0) as usize;
            for k in 0..n {
                let q = add(w[0], mul(sub(w[1], w[0]), k as f64 / n as f64));
                hash.entry(key(q)).or_default().push((ci, q));
            }
        }
    }
    let mut worst: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    for (k, list) in &hash {
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let Some(other) = hash.get(&[k[0] + dx, k[1] + dy, k[2] + dz]) else { continue };
                    for &(a, qa) in list {
                        for &(b, qb) in other {
                            if b <= a {
                                continue;
                            }
                            let pen = radius[a] + radius[b] - len(sub(qa, qb));
                            if pen > CROSS_TOL_M {
                                let e = worst.entry((a, b)).or_insert(0.0);
                                *e = e.max(pen);
                            }
                        }
                    }
                }
            }
        }
    }
    worst.into_iter().map(|((a, b), p)| (a, b, p)).collect()
}

/// Point and unit tangent at arc length `s` along a polyline.
fn point_at(p: &[V3], s: f64) -> (V3, V3) {
    let mut acc = 0.0;
    for w in p.windows(2) {
        let l = len(sub(w[1], w[0]));
        if acc + l >= s && l > 1e-12 {
            let t = (s - acc) / l;
            return (add(w[0], mul(sub(w[1], w[0]), t)), unit(sub(w[1], w[0])));
        }
        acc += l;
    }
    let n = p.len();
    (p[n - 1], unit(sub(p[n - 1], p[n.saturating_sub(2)])))
}

/// A short cable inside one rigid device (the room node): lead out of each
/// connector, a run between, bends rounded.
pub fn direct(parts: &[AsmPart], body: &str, c: &CableIn) -> CableOut {
    let find = |id: &str| parts.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("no part {id}"));
    let lead = |side: usize| -> (V3, V3) {
        let e = &c.ends[side];
        let p = find(&e.part);
        let fid = e.feature.as_ref().expect("a device cable names its connectors");
        let f = end_feature(p, fid);
        let (k, s) = feature_face(p, f);
        let mut el = f.pos_m;
        el[k] += s * f.size_m[k] / 2.0;
        let n = crate::assembly::rotate(p.rpy_rad, axis_vec(k, s));
        let a = add(part_world(p, el), mul(n, e.plug.size_m[0]));
        (a, add(a, mul(n, lead_len(c))))
    };
    let (a, a2) = lead(0);
    let (b, b2) = lead(1);
    let (line, tight) = fillet(&[a, a2, b2, b], route_bend(c));
    let route: Vec<AsmWaypoint> = line.iter().map(|&p| AsmWaypoint { body: body.into(), pos_m: round4(p) }).collect();
    let l = polyline_len(&line);
    CableOut { route, tightest_bend_m: tight, bend_at: None, routed_bend_m: tight, length_m: l, length_full_m: l, through_neck: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn awg_follows_its_definition() {
        assert!((awg_diameter_m(36) - 0.127e-3).abs() < 1e-12);
        assert!((awg_diameter_m(24) - 0.5106e-3).abs() < 1e-6);
        assert!((awg_diameter_m(16) - 1.2908e-3).abs() < 1e-6);
    }

    #[test]
    fn packed_circles_never_overlap_and_stay_compact() {
        let r = [0.003, 0.0025, 0.002, 0.0015, 0.0015, 0.0015, 0.001, 0.001, 0.0008];
        let (p, rr) = pack(&r);
        for i in 0..r.len() {
            for j in (i + 1)..r.len() {
                let d = ((p[i][0] - p[j][0]).powi(2) + (p[i][1] - p[j][1]).powi(2)).sqrt();
                assert!(d >= r[i] + r[j] - 1e-9, "{i} and {j} overlap");
            }
        }
        let area: f64 = r.iter().map(|x| x * x).sum();
        assert!(rr * rr < 2.5 * area, "enclosing radius {rr} is loose");
        // Two equal circles: diameter 4r; seven: the hexagon, 3r (to the iteration's 0.1 %).
        assert!((pack(&[1.0, 1.0]).1 - 2.0).abs() < 2e-3, "{}", pack(&[1.0, 1.0]).1);
        assert!(pack(&[1.0; 7]).1 <= 3.0 * 1.001, "{}", pack(&[1.0; 7]).1);
        // The bundle is centred: its offsets sit inside the radius.
        let (q, rr) = pack(&[1.0, 1.0]);
        assert!(q.iter().all(|c| c[0].hypot(c[1]) + 1.0 <= rr + 1e-9));
    }

    #[test]
    fn distance_transform_matches_brute_force() {
        let n = [7, 5, 4];
        let blocked = [3usize, 40, 77, 111];
        let d = edt(n, |c| blocked.contains(&c));
        for c in 0..(n[0] * n[1] * n[2]) {
            let ijk = |c: usize| [c % n[0], (c / n[0]) % n[1], c / (n[0] * n[1])];
            let a = ijk(c);
            let want = blocked
                .iter()
                .map(|&b| {
                    let q = ijk(b);
                    (0..3).map(|k| (a[k] as f64 - q[k] as f64).powi(2)).sum::<f64>().sqrt()
                })
                .fold(f64::INFINITY, f64::min);
            assert!((d[c] - want).abs() < 1e-9, "cell {c}: {} vs {want}", d[c]);
        }
    }

    #[test]
    fn fillet_rounds_a_corner_at_the_radius_it_has_room_for() {
        let (p, r) = fillet(&[[0.0, 0.0, 0.0], [0.1, 0.0, 0.0], [0.1, 0.1, 0.0]], 0.02);
        assert!((r - 0.02).abs() < 1e-12);
        let mid = p[p.len() / 2];
        let c = [0.08, 0.02, 0.0];
        assert!((len(sub(mid, c)) - 0.02).abs() < 1e-9, "arc point off its circle");
        let (_, r2) = fillet(&[[0.0, 0.0, 0.0], [0.01, 0.0, 0.0], [0.01, 0.01, 0.0], [0.02, 0.01, 0.0]], 0.02);
        assert!(r2 < 0.006, "a 10 mm jog cannot take a 20 mm radius: {r2}");
    }

    /// A jog between a lead and the run it joins starves its corners of radius; where the straight
    /// line past it is clear the jog goes and the corners get their radius, and where it is not
    /// clear the route stays as it is.
    #[test]
    fn a_jog_too_short_for_the_radius_is_eased_where_the_space_is_clear() {
        let r = 0.02;
        // Plug back, lead end, a 4 mm jog, then a long run.
        let p = vec![[0.0, 0.0, 0.0], [0.024, 0.0, 0.0], [0.028, 0.004, 0.0], [0.2, 0.004, 0.0], [0.2, 0.2, 0.0]];
        assert!(corner_room(&p, r)[1] < r * 0.5, "the jog leaves the lead's corner almost no room");
        let eased = ease_corners(p.clone(), r, 2, |_, _| true);
        assert!(eased.len() < p.len(), "the jog is dropped");
        let room = corner_room(&eased, r);
        assert!(room.iter().all(|&x| x >= r * 0.999), "every corner has its radius: {room:?}");
        // Blocked everywhere: nothing moves.
        assert_eq!(ease_corners(p.clone(), r, 2, |_, _| false), p);
        // The plug backs and lead ends are kept.
        assert_eq!(eased[..2], p[..2]);
        assert_eq!(eased[eased.len() - 2..], p[p.len() - 2..]);
    }

    /// Rounding a corner never swings the cable into a solid: an arc that would enter one is
    /// drawn tighter, and where the corner itself is against the solid the radius stays.
    #[test]
    fn a_corner_is_rounded_only_as_wide_as_the_free_space() {
        let pts = [[0.0, 0.0, 0.0], [0.1, 0.0, 0.0], [0.1, 0.1, 0.0]];
        // A solid inside the corner: points within 15 mm of (0.1, 0) on the inner side are not free.
        let solid = |q: &V3| q[0] < 0.1 && q[1] > 0.0 && len(sub(*q, [0.1, 0.0, 0.0])) > 0.004 && len(sub(*q, [0.1, 0.0, 0.0])) < 0.015 && (q[0] - 0.1).abs() > 0.004 && q[1] > 0.004;
        let (line, r) = fillet_in(&pts, 0.02, |arc: &[V3]| arc.iter().all(|q| !solid(q)));
        assert!(r < 0.02 && r > 0.0, "the arc is drawn tighter, not dropped: {r}");
        assert!(line.iter().all(|q| !solid(q)), "no point of the rounded line is in the solid");
        // A corner already against a solid: shrinking would not help, so it keeps its radius.
        let (_, r2) = fillet_in(&pts, 0.02, |_: &[V3]| false);
        assert!((r2 - 0.02).abs() < 1e-12);
        // Free space everywhere: the same as fillet.
        assert!((fillet_in(&pts, 0.02, |_: &[V3]| true).1 - fillet(&pts, 0.02).1).abs() < 1e-12);
    }

    /// A feature's form decides the side its cable leaves by: a flat-flex connector's cable folds
    /// up off the board, a jack opens out of the board edge it sits on, a header plugs on from above.
    /// The Pi 5 as the export builds it (its mating axes from assembly::mate).
    #[test]
    fn a_cable_leaves_each_pi5_connector_by_the_side_its_form_has() {
        let d = RobotDesign::DEFAULT;
        let parts = crate::asm::robot_parts(&d, crate::assembly::display_neck(&d));
        let p = parts.iter().find(|p| p.id == "pi5").unwrap();
        let face = |id: &str| feature_face(p, end_feature(p, id));
        assert_eq!(face("csi0"), (2, 1.0), "the camera FPC folds up off the board, not down through it");
        assert_eq!(face("gpio"), (2, 1.0));
        assert_eq!(face("usbc"), (1, -1.0), "USB-C opens out of the lower edge");
        assert_eq!(face("hdmi0"), (1, -1.0));
        assert_eq!(face("usb1"), (0, 1.0), "the USB stacks open out of the right edge");
        assert_eq!(face("eth"), (0, 1.0));
        // Only the connectors and the header mate; the chips and holes carry no mating axis.
        assert!(p.features.iter().all(|f| f.mate.is_some() == matches!(f.kind, FeatureKind::Connector | FeatureKind::Header)));
    }

    /// A cable end on a connector without a mating axis is an error, not a default face.
    #[test]
    #[should_panic(expected = "pi5.usbc has no mating axis")]
    fn a_connector_without_a_mating_axis_is_refused() {
        let d = RobotDesign::DEFAULT;
        let mut parts = crate::asm::robot_parts(&d, crate::assembly::display_neck(&d));
        let p = parts.iter_mut().find(|p| p.id == "pi5").unwrap();
        p.features.iter_mut().for_each(|f| f.mate = None);
        let _ = feature_face(p, end_feature(p, "usbc"));
    }

    fn cable(id: &str, a: &str, b: &str, d: f64, plug: [f64; 3]) -> CableIn {
        let end = |part: &str| EndIn { part: part.into(), feature: None, plug: AsmPlug { kind: "test".into(), size_m: plug, after_routing: false, tag: NumberTag::Design, source: "test".into() } };
        CableIn { id: id.into(), ends: [end(a), end(b)], section: CableSection::Round { diameter_m: d }, min_bend_m: 0.0055, azimuth: [None, None] }
    }

    /// A pack's BMS sits inside the pack's box: its cables leave through the box's wall, while the
    /// cells-to-BMS cable is the pack's own and runs inside it, clear of the cells. A caster ball
    /// nests in its cup but is not inside it.
    #[test]
    fn a_pack_encloses_its_bms_and_keeps_its_own_cable_inside() {
        let d = RobotDesign::DEFAULT;
        let lay = layout::parts(&d, 0.0);
        assert_eq!(enclosure_of(&lay, "bms_a").map(|e| e.id), Some("battery_a"));
        assert_eq!(enclosure_of(&lay, "caster_1").map(|e| e.id), None, "a ball half out of its cup is not enclosed");
        let own = cable("w0-0", "battery_a", "bms_a", 0.004, [0.005, 0.008, 0.004]);
        assert!(internal(&lay, &own));
        assert!(!internal(&lay, &cable("w2-0", "bms_a", "epos4_l", 0.004, [0.005, 0.008, 0.004])));
        let pack = lay.iter().find(|p| p.id == "battery_a").unwrap();
        let cells = layout::pack_cells(&pack.solid);
        let run = pack_wiring(&lay, &own, |_| None);
        // Away from an exit on the −x wall, it takes the +x end.
        assert!(pack_wiring(&lay, &own, |_| Some(-1.0))[0][0] > pack.solid.pos[0]);
        let (line, _) = fillet(&run, route_bend(&own));
        for q in densify(&line, 0.001) {
            assert!(pack.solid.contains(q), "{q:?} leaves the pack");
        }
        // From the cell block's end face (end 0 is the pack) to the board's (end 1).
        assert!(cells.contains(run[0]) && !cells.contains(add(run[0], [run[1][0] - run[0][0], 0.0, 0.0])));
        let bms = lay.iter().find(|p| p.id == "bms_a").unwrap();
        assert!(bms.solid.contains(run[run.len() - 1]));
    }

    /// A part inside an enclosure leaves through the enclosure's material: the BMS through its
    /// box's side wall. Its end wall toward the centre is drilled for the pack's glands, so a
    /// straight run that way meets a gland's hole (the router leaves a pack by its glands).
    #[test]
    fn a_nested_part_leaves_through_its_enclosures_material() {
        let d = RobotDesign::DEFAULT;
        let lay = layout::parts(&d, 0.0);
        let parts = crate::asm::robot_parts(&d, 0.0);
        let find = |id: &str| parts.iter().find(|p| p.id == id).unwrap();
        let pack = enclosure_of(&lay, "bms_a").unwrap();
        assert!(exit_through_material(find("bms_a"), find("battery_a"), pack, [0.0, 1.0, 0.0]).is_some());
        assert!(exit_through_material(find("bms_a"), find("battery_a"), pack, [-1.0, 0.0, 0.0]).is_none(), "the gland wall's hole is on the BMS's line");
    }

    /// A grommet whose head has no room where its cables cross moves to the nearest centre where it
    /// has, and the next one keeps its head off the first's.
    #[test]
    fn a_grommet_is_placed_where_its_head_has_room() {
        let d = RobotDesign::DEFAULT;
        let lay = layout::parts(&d, 0.0);
        let mut heads = deck_with_heads(&lay, &[]);
        let dc = lay.iter().find(|p| p.id == "dcdc24").unwrap().solid.pos;
        let g = &layout::STRG_1093_10;
        assert!(layout::grommet_blocked(&heads, [dc[0], dc[1]], g).is_some(), "under the 24 V converter");
        let a = place_grommet(&mut heads, [dc[0], dc[1]], g).expect("room nearby");
        assert!(layout::grommet_blocked(&deck_with_heads(&lay, &[]), a, g).is_none());
        // Another grommet aimed at the same spot keeps its head off the first's.
        let b = place_grommet(&mut heads, a, g).expect("room nearby");
        assert!((a[0] - b[0]).hypot(a[1] - b[1]) >= g.head_m + layout::CLEARANCE_M - 1e-9, "{a:?} {b:?}");
    }

    /// The grommet a bundle needs is grommet_for's: its bore takes the bundle with the margin and
    /// passes the largest plug pulled through; a plug fitted after routing does not count.
    #[test]
    fn a_bundle_takes_the_smallest_grommet_its_cables_and_plugs_pass() {
        let small = vec![cable("a", "x", "y", 0.003, [0.005, 0.004, 0.003])];
        assert_eq!(grommet_needed(&small, &BTreeSet::from([0])).0.part, layout::STRG_750_4.part);
        let coax = vec![cable("a", "x", "y", 0.005, [0.02, 0.0127, 0.0])];
        assert_eq!(grommet_needed(&coax, &BTreeSet::from([0])).0.part, layout::STRG_1093_10.part, "the 12.7 mm plug passes only the 16 mm bore");
        let mut crimped = coax.clone();
        crimped[0].ends[0].plug.after_routing = true;
        assert_eq!(grommet_needed(&crimped, &BTreeSet::from([0])).0.part, layout::STRG_750_4.part);
        let many: Vec<CableIn> = (0..12).map(|i| cable(&format!("c{i}"), "x", "y", 0.006, [0.005, 0.004, 0.003])).collect();
        let (g, fits) = grommet_needed(&many, &(0..12).collect());
        assert!(!fits && g.part == layout::STRG_1093_10.part, "twelve 6 mm cables pass no deck grommet");
    }

    /// A lap boss is a cylinder on its axis: solid along it, not beyond its radius.
    #[test]
    fn a_lap_boss_stands_on_its_axis() {
        let b = crate::print::BossCylinder { centre_m: [0.2, 0.05, 0.15], axis: unit([-0.97, -0.24, 0.0]), radius_m: 0.00455, length_m: 0.0055 };
        let s = &boss_solids(&[b])[0];
        let along = add(b.centre_m, mul(b.axis, 0.45 * b.length_m));
        assert!(s.contains(along) && s.contains(b.centre_m));
        assert!(!s.contains(add(b.centre_m, mul(b.axis, 0.55 * b.length_m))));
        let side = unit(cross(b.axis, [0.0, 0.0, 1.0]));
        assert!(s.contains(add(b.centre_m, mul(side, 0.9 * b.radius_m))) && !s.contains(add(b.centre_m, mul(side, 1.1 * b.radius_m))));
    }

    /// A cable that bends tighter than a grommet is tall is kept straight through the bore: a turn
    /// to or from the vertical within its bend radius of the deck there costs extra; elsewhere, or
    /// for a stiffer cable, it does not.
    #[test]
    fn a_thin_cable_runs_straight_through_a_grommet() {
        let mut w = Want { radius: 0.002, area: 0.0, solo: false, deck_cost: None, deck: None, turn: TURN_M, start_dir: None, forbid: vec![], goal_dir: None, openings: vec![([0.1, 0.0, 0.1415], 0.0036)], deck_z: 0.1415 };
        assert!(w.at_grommet([0.1, 0.0, 0.1415 + 0.008]));
        assert!(!w.at_grommet([0.1, 0.0, 0.1415 + 0.013]), "beyond its bend radius above the deck");
        assert!(!w.at_grommet([0.13, 0.0, 0.1415]), "away from the bore");
        w.turn = 0.0226;
        assert!(!w.at_grommet([0.1, 0.0, 0.1415 + 0.008]), "a stiff cable leaves by its own curve");
    }

    /// The neck's bore takes its cables in the order they arrive in: three like cables arriving
    /// side by side get places in the same order across the bore (none passes through another),
    /// and in the mirrored order when they arrive mirrored. Every packing order is tried.
    #[test]
    fn the_neck_bore_keeps_the_arrival_order() {
        let radius = [0.0015; 3];
        let arriving: BTreeMap<usize, [f64; 2]> = [(0, [-0.003, 0.0]), (1, [0.0, 0.0]), (2, [0.003, 0.0])].into_iter().collect();
        let (places, rr) = neck_packing(&[0, 1, 2], &radius, &arriving, 0.01);
        assert!(places[&0][0] < places[&1][0] && places[&1][0] < places[&2][0], "{places:?}");
        assert!(rr <= 0.01);
        let back: BTreeMap<usize, [f64; 2]> = arriving.iter().map(|(&k, v)| (k, [-v[0], v[1]])).collect();
        let (places, _) = neck_packing(&[0, 1, 2], &radius, &back, 0.01);
        assert!(places[&0][0] > places[&1][0] && places[&1][0] > places[&2][0], "{places:?}");
        let all: BTreeSet<Vec<usize>> = permutations(&[1, 2, 3, 4]).into_iter().collect();
        assert_eq!(all.len(), 24);
    }

    /// A flat cable lies flat by its connector: 3 mm above a block its 16 mm ribbon, flat, is
    /// clear where a tube as wide as it would touch; on edge it touches.
    #[test]
    fn a_flat_cable_is_a_ribbon_by_its_connector() {
        let plate = LayoutPart { id: "plate", label: "plate", body: "base".into(), solid: Solid::at(Prim::Box([0.2, 0.2, 0.02]), [0.0, 0.0, -0.009]), cutouts: vec![], role: Role::Inside, nests: &[], source: "test".into() };
        let parts = vec![plate];
        let solids = cable_solids(&parts);
        let (q, t) = ([0.0, 0.0, 0.004], [1.0, 0.0, 0.0]);
        assert!(!tube_touches(&solids, q, t, 0.008, |_| false).is_empty(), "as a tube of its width it touches");
        assert!(ribbon_touches(&solids, q, t, [0.0, 1.0, 0.0], 0.008, 0.0001, |_| false).is_empty(), "flat, it does not");
        assert!(!ribbon_touches(&solids, q, t, [0.0, 0.0, 1.0], 0.008, 0.0001, |_| false).is_empty(), "on edge, it does");
    }

    /// A tube that enters a solid is pushed out of it: off a block's top, up; against a grommet's
    /// bore, toward the bore's axis; clear of both, not at all.
    #[test]
    fn a_tube_is_pushed_out_of_the_solid_it_enters() {
        let grid = Grid { lo: [0.0; 3], h: GRID_M, n: [1, 1, 1], owner: vec![FREE], dist: vec![1.0], mount_dist: vec![1.0] };
        let part = |id: &'static str, solid: Solid| LayoutPart { id, label: id, body: "base".into(), solid, cutouts: vec![], role: Role::Inside, nests: &[], source: "test".into() };
        let parts = vec![
            part("block", Solid::at(Prim::Box([0.1, 0.1, 0.1]), [0.0, 0.0, -0.05])),
            part(GROMMET, Solid::at(Prim::Band { d_out: layout::STRG_1093_10.head_m, d_in: layout::STRG_1093_10.bore_m, h: layout::STRG_1093_10.height_m }, [0.5, 0.0, 0.0])),
        ];
        let solids = cable_solids(&parts);
        let up = tube_push(&solids, &grid, [0.0, 0.0, 0.001], [1.0, 0.0, 0.0], 0.002, |_| false).expect("in the block");
        assert!(up[2] > 0.9, "{up:?}");
        let inward = tube_push(&solids, &grid, [0.5065, 0.0, 0.0], [0.0, 0.0, 1.0], 0.002, |_| false).expect("in the TPE");
        assert!(inward[0] < -0.9, "{inward:?}");
        assert!(tube_push(&solids, &grid, [0.5, 0.0, 0.0], [0.0, 0.0, 1.0], 0.002, |_| false).is_none());
    }

    /// The bends finding says where a cable's tightest bend is.
    #[test]
    fn the_tightest_bend_is_found_where_it_is() {
        // A straight 100 mm, a 10 mm-radius quarter turn, a straight 100 mm.
        let (line, _) = fillet(&[[0.0, 0.0, 0.0], [0.11, 0.0, 0.0], [0.11, 0.11, 0.0]], 0.01);
        let p = densify(&line, LAY_STEP_M);
        let (r, at, total) = tightest_bend(&p, 0.01, 0.0, 0.0);
        assert!((r - 0.01).abs() < 0.002, "{r}");
        let mid = 0.1 + 0.01 * std::f64::consts::FRAC_PI_4;
        assert!((at - mid).abs() < 0.008, "at {at}, the turn's middle is {mid}");
        assert!((total - (0.2 + 0.01 * std::f64::consts::FRAC_PI_2)).abs() < 1e-3);
    }

    /// The crossing rule: two cables packed side by side in a bundle touch (their centres the
    /// sum of their radii apart) and do not count; tubes that pass through each other do,
    /// parallel or across.
    #[test]
    fn bundle_mates_touch_but_tubes_through_each_other_cross() {
        let line = |y: f64, z: f64| vec![[0.0, y, z], [0.2, y, z]];
        let r = [0.002, 0.002];
        assert!(crossings(&[line(0.0, 0.0), line(0.004, 0.0)], &r).is_empty(), "touching bundle mates");
        assert!(crossings(&[line(0.0, 0.0), line(0.0042, 0.0)], &r).is_empty(), "a gap");
        let deep = crossings(&[line(0.0, 0.0), line(0.003, 0.0)], &r);
        assert_eq!(deep.len(), 1);
        assert!((deep[0].2 - 0.001).abs() < 2e-4, "1 mm into each other: {}", deep[0].2);
        let across = vec![[0.1, -0.1, 0.002], [0.1, 0.1, 0.002]];
        assert_eq!(crossings(&[line(0.0, 0.0), across], &r).len(), 1, "a cable across another at 2 mm");
        let over = vec![[0.1, -0.1, 0.0045], [0.1, 0.1, 0.0045]];
        assert!(crossings(&[line(0.0, 0.0), over], &r).is_empty(), "a cable laid over another");
    }

    #[test]
    fn transport_keeps_the_frame_perpendicular() {
        let pts = [[0.0, 0.0, 0.0], [0.1, 0.0, 0.0], [0.1, 0.1, 0.0], [0.1, 0.1, 0.1]];
        let (line, _) = fillet(&pts, 0.03);
        for (i, (n, b)) in frames(&line).into_iter().enumerate() {
            let t = unit(sub(line[(i + 1).min(line.len() - 1)], line[i.saturating_sub(1)]));
            assert!(dot(n, t).abs() < 1e-6 && dot(b, t).abs() < 1e-6 && (len(n) - 1.0).abs() < 1e-9);
        }
    }
}
