//! The duvet on a bed: one surface for the IR camera, the depth sensors,
//! the radar and the website, draped over the posed body in it.
//!
//! The duvet is a heightfield over the bed: a grid of [`GRID_M`] in the
//! bed's frame whose height is the higher of a flat duvet lying on the
//! mattress and the duvet resting on the body. Resting on the body means
//! the body's top surface plus the loft, falling away beside it at
//! [`DRAPE_SLOPE`] (the upper envelope of cones over the body; a cloth
//! draped over a shape). Beyond the mattress it hangs as a skirt. The body
//! is the one `pose::evaluate` poses, support lift included, so the duvet
//! follows every lying side.
//!
//! Breathing: the drape is `base + c·fields[0] + a·fields[1]` for rib-cage
//! and abdomen excursions `c`, `a` (m). The fields are the drape's change
//! per metre at a [`PROBE_M`] probe, so the surface is exactly linear in
//! the two excursions, as the body is (the radar's facet model relies on
//! it). Where it rests on the body the duvet carries the body's motion in
//! full [D]: no measured displacement ratio through a covering was found,
//! but a depth camera tracks "the movement of the blanket" over sleepers
//! (Veauthier et al., Sci Rep 2019;9:16812, PMID 31727918) and laser
//! speckle sees breathing and even the heartbeat through two or three
//! duvet layers (Que et al., Sensors 2024;24:6374, PMID 39409414).
//!
//! How far it covers: [`DuvetCover`], resolved by [`cover_of`] (shoulders
//! lying, hips sitting up in bed; out of bed the duvet lies folded on the
//! foot half). Changes switch at once.
//!
//! Material: [`LAYERS`], the stack the radar's multilayer reflection and
//! transmission are computed from (vigil-sim `dielectric`); the IR camera
//! uses the bedding's 850 nm reflectance (vigil-optics `Material::Bedding`).

use crate::library::Library;
use crate::math::Vec3;
use crate::pose::evaluate;
use crate::rig::Lod;
use vigil_contract::{BodyPose, DuvetCover, Furniture, PersonFrame};
use vigil_core::state::PersonState;

/// A single duvet, 135 × 200 cm (the common European single size) [D].
pub const WIDTH_M: f32 = 1.35;
pub const LENGTH_M: f32 = 2.0;
/// Grid spacing of the drape, m [D] (finer than any sensor's footprint at the bed).
pub const GRID_M: f32 = 0.02;
/// The duvet's top above what it rests on: loft, m [D]. Duvets vary; the
/// radar's validation draws it from [`LOFT_RANGE_M`].
pub const LOFT_M: f32 = 0.03;
pub const LOFT_RANGE_M: (f32, f32) = (0.015, 0.05);
/// Slope at which the cloth falls away beside the body (45°) [D].
pub const DRAPE_SLOPE: f32 = 1.0;
/// Beyond the mattress the duvet hangs down this far, steeply, m [D].
pub const SKIRT_M: f32 = 0.25;
const SKIRT_SLOPE: f32 = 3.0;
/// Clearance kept between the drape and the skin under it, m.
pub const CLEAR_M: f32 = 0.005;
/// Excursion at which the breathing fields are measured, m.
pub const PROBE_M: f32 = 0.01;
/// Folded or pushed down, the duvet lies doubled and bunched [D].
const FOLDED_LOFT: f32 = 2.0;
/// The top edge sits this far above the shoulder line, toward the head, m [D].
const SHOULDER_TUCK_M: f32 = 0.03;

/// One layer of the duvet's stack for the radar: thickness and complex
/// permittivity ε = ε′ − jε″ at 60 GHz, with its source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    pub what: &'static str,
    pub thickness_m: f64,
    /// (ε′, ε″).
    pub eps: (f64, f64),
    pub source: &'static str,
}

/// Cotton cover at 60 GHz: ε = 2 − j0.04, 0.2 mm [M] (Sacco, Pisa, Zhadobov,
/// IEEE J Electromagn RF Microw Med Biol 2021;5:262, doi:10.1109/JERM.2020.3042390,
/// Table I, after Guraliuc et al., IEEE Trans Antennas Propag 2014;62:1489).
pub const COTTON: Layer = Layer {
    what: "cotton cover",
    thickness_m: 0.0002,
    eps: (2.0, 0.04),
    source: "[M] Sacco, Pisa, Zhadobov 2021, doi:10.1109/JERM.2020.3042390, Table I (60 GHz)",
};

/// Polyester fibre as a fabric: ε = 1.22 − j0.003 (Li & Sasaki, Front Public
/// Health 2022;10:795414, PMID 35237549, Table 1, after Luo et al., IEEE
/// Trans Antennas Propag 2021, measured at 40–50 GHz; used at 60 GHz as
/// non-dispersive [D]).
pub const POLYESTER_FABRIC_EPS: (f64, f64) = (1.22, 0.003);
/// Loose fill is lighter than the fabric: its ε − 1 is the fabric's scaled by
/// the fill's density relative to it, 0.05–0.25 [D] (no batting density
/// source in hand). Fill thickness 1–5 cm [D].
pub const FILL_FRACTION_RANGE: (f64, f64) = (0.05, 0.25);
pub const FILL_M_RANGE: (f64, f64) = (0.01, 0.05);
const FILL_FRACTION: f64 = 0.15;
const FILL_M: f64 = 0.03;

/// The fill's permittivity at a fraction of the fabric's density (linear
/// mixing of ε − 1, [D]).
pub fn fill_eps(fraction: f64) -> (f64, f64) {
    (1.0 + fraction * (POLYESTER_FABRIC_EPS.0 - 1.0), fraction * POLYESTER_FABRIC_EPS.1)
}

/// The duvet's stack, outside in: cover, fill, cover.
pub fn layers(fill_m: f64, fraction: f64) -> [Layer; 3] {
    let fill = Layer {
        what: "polyester fill",
        thickness_m: fill_m,
        eps: fill_eps(fraction),
        source: "[D] Li & Sasaki 2022 (PMID 35237549) fabric ε at 40–50 GHz, scaled by the fill's density fraction",
    };
    [COTTON, fill, COTTON]
}

/// The nominal stack (3 cm fill at 0.15 of the fabric's density); the
/// radar's validation draws [`layers`] from the ranges instead.
pub const LAYERS: [Layer; 3] = [
    COTTON,
    Layer {
        what: "polyester fill",
        thickness_m: FILL_M,
        eps: (1.0 + FILL_FRACTION * 0.22, FILL_FRACTION * 0.003),
        source: "[D] Li & Sasaki 2022 (PMID 35237549) fabric ε at 40–50 GHz, scaled by the fill's density fraction",
    },
    COTTON,
];

pub use crate::bed::{beds, Bed};

/// Whether a person is in a bed (lying or sitting up in it, over its mattress).
pub fn in_bed(bed: &Bed, p: &PersonFrame) -> bool {
    matches!(p.truth_state, PersonState::LyingInBed | PersonState::SittingInBed) && bed.contains(p.position)
}

/// Whether a person is on a bed: in it, or sitting on its edge (their seat
/// within this of the mattress, m). Their body is what the duvet rests on.
const EDGE_REACH_M: f32 = 0.4;
pub fn on_bed(bed: &Bed, p: &PersonFrame) -> bool {
    if in_bed(bed, p) {
        return true;
    }
    let (u, v) = bed.local(p.position);
    p.truth_state == PersonState::SittingOnBedEdge
        && (0.0..=bed.length_m).contains(&u)
        && v.abs() <= bed.width_m / 2.0 + EDGE_REACH_M
}

/// The person a bed's duvet rests on: the first one on it.
pub fn sleeper<'a>(bed: &Bed, people: &'a [PersonFrame]) -> Option<&'a PersonFrame> {
    people.iter().find(|p| on_bed(bed, p))
}

/// The cover a person in bed has: their `duvet`, with `Auto` resolved
/// (lying → shoulders, sitting up in bed → hips, otherwise off).
pub fn cover_of(p: &PersonFrame) -> DuvetCover {
    match (p.duvet, p.truth_state) {
        (DuvetCover::Auto, PersonState::LyingInBed) => DuvetCover::Shoulders,
        (DuvetCover::Auto, PersonState::SittingInBed) => DuvetCover::Hips,
        (DuvetCover::Auto, _) => DuvetCover::Off,
        (c, _) => c,
    }
}

/// The draped duvet: triangles over a grid, positions and normals in the
/// simulator frame (z up), and the breathing fields. Node (i, j) of the grid
/// is at bed-frame (`u0` + i·GRID_M, −WIDTH_M/2 + j·GRID_M), index i·nv + j.
#[derive(Clone, Debug, PartialEq)]
pub struct Drape {
    pub u0: f32,
    pub nu: usize,
    pub nv: usize,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub indices: Vec<u32>,
    /// Per-vertex displacement per metre of rib-cage and abdomen excursion.
    pub fields: [Vec<Vec3>; 2],
}

impl Drape {
    /// The surface at rib-cage and abdomen excursions `chest_m`, `abdomen_m`.
    pub fn at(&self, chest_m: f32, abdomen_m: f32) -> Vec<Vec3> {
        self.positions
            .iter()
            .zip(self.fields[0].iter().zip(&self.fields[1]))
            .map(|(p, (fc, fa))| [0, 1, 2].map(|k| p[k] + chest_m * fc[k] + abdomen_m * fa[k]))
            .collect()
    }
}

/// One bed's duvet in a frame: the drape over whoever is on the bed, and
/// that person's current breathing excursions (zero for an empty bed).
#[derive(Clone, Debug, PartialEq)]
pub struct BedDuvet {
    pub bed: Bed,
    /// The person the duvet rests on, if any (their `PersonFrame::id`).
    pub sleeper: Option<String>,
    pub drape: Drape,
    pub chest_m: f32,
    pub abdomen_m: f32,
}

impl BedDuvet {
    /// The surface now: `drape.at(chest_m, abdomen_m)`.
    pub fn positions(&self) -> Vec<Vec3> {
        self.drape.at(self.chest_m, self.abdomen_m)
    }
}

/// The duvet of every bed in a frame's layout, each over the person on it
/// (`sleeper`), posed as `pose::evaluate` draws them (`body_of`). The one
/// rule every consumer uses (camera and depth scenes, the radar, the
/// website's fixture), so they agree on which bed, which person and which
/// breathing.
pub fn bed_duvets(lib: &Library, furniture: &[Furniture], people: &[PersonFrame]) -> Vec<BedDuvet> {
    beds(furniture)
        .into_iter()
        .filter_map(|bed| {
            let who = sleeper(&bed, people);
            let body = who.map(crate::body_of);
            let drape = drape(lib, &bed, who.zip(body.as_ref()))?;
            let (chest_m, abdomen_m) = body.as_ref().map_or((0.0, 0.0), |b| (b.breath_chest_m, b.breath_abdomen_m));
            Some(BedDuvet { bed, sleeper: who.map(|p| p.id.clone()), drape, chest_m, abdomen_m })
        })
        .collect()
}

/// Each opaque skin vertex's grid cell in the rest pose (`None`: outside).
fn cells(posed: &crate::Posed, bed: &Bed, grid: &Grid) -> Vec<Vec<Option<usize>>> {
    posed
        .figure
        .asset
        .parts
        .iter()
        .enumerate()
        .map(|(i, part)| {
            if part.alpha_mask {
                return Vec::new();
            }
            posed
                .skin_part(i)
                .positions
                .into_iter()
                .map(|x| {
                    let (u, v) = bed.local([x[0] as f32, x[1] as f32]);
                    grid.cell(u, v)
                })
                .collect()
        })
        .collect()
}

/// The body's top surface over the grid: per cell, the highest skin point
/// (opaque parts) of the posed person, or −∞. Each vertex keeps its rest
/// pose's cell (`cells`), so breathing changes heights only: the duvet's
/// top follows the vertical motion beneath it, not vertices sliding across
/// cell boundaries.
fn raster(posed: &crate::Posed, cells: &[Vec<Option<usize>>], grid: &Grid) -> Vec<f32> {
    let mut h = vec![f32::NEG_INFINITY; grid.nu * grid.nv];
    for (i, part_cells) in cells.iter().enumerate() {
        if part_cells.is_empty() {
            continue;
        }
        for (x, cell) in posed.skin_part(i).positions.into_iter().zip(part_cells) {
            if let Some(cell) = *cell {
                h[cell] = h[cell].max(x[2] as f32);
            }
        }
    }
    h
}

/// The duvet's grid in the bed frame: `nu` nodes along from `u0` to the
/// foot, `nv` across, [`GRID_M`] apart.
struct Grid {
    u0: f32,
    nu: usize,
    nv: usize,
}

impl Grid {
    fn new(u0: f32, bed: &Bed) -> Grid {
        let u_end = bed.length_m;
        let nu = (((u_end - u0) / GRID_M).round() as usize).max(1) + 1;
        let nv = ((WIDTH_M / GRID_M).round() as usize) + 1;
        Grid { u0, nu, nv }
    }
    fn uv(&self, i: usize, j: usize) -> (f32, f32) {
        (self.u0 + i as f32 * GRID_M, -WIDTH_M / 2.0 + j as f32 * GRID_M)
    }
    fn cell(&self, u: f32, v: f32) -> Option<usize> {
        let i = ((u - self.u0) / GRID_M).round();
        let j = ((v + WIDTH_M / 2.0) / GRID_M).round();
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.nu && (j as usize) < self.nv).then(|| i as usize * self.nv + j as usize)
    }
}

/// Heights of the drape over the grid from the body's raster (or none).
fn heights(grid: &Grid, bed: &Bed, body: Option<&[f32]>, loft: f32) -> Vec<f32> {
    let (nu, nv) = (grid.nu, grid.nv);
    let at = |i: usize, j: usize| i * nv + j;
    // Resting on the body: its top plus the loft, falling away at the drape
    // slope (chamfer max-plus dilation, two sweeps).
    let mut h: Vec<f32> = match body {
        Some(b) => b.iter().map(|&z| z + loft).collect(),
        None => vec![f32::NEG_INFINITY; nu * nv],
    };
    let (d1, d2) = (DRAPE_SLOPE * GRID_M, DRAPE_SLOPE * GRID_M * std::f32::consts::SQRT_2);
    for i in 0..nu {
        for j in 0..nv {
            let mut best = h[at(i, j)];
            if i > 0 {
                best = best.max(h[at(i - 1, j)] - d1);
                if j > 0 {
                    best = best.max(h[at(i - 1, j - 1)] - d2);
                }
                if j + 1 < nv {
                    best = best.max(h[at(i - 1, j + 1)] - d2);
                }
            }
            if j > 0 {
                best = best.max(h[at(i, j - 1)] - d1);
            }
            h[at(i, j)] = best;
        }
    }
    for i in (0..nu).rev() {
        for j in (0..nv).rev() {
            let mut best = h[at(i, j)];
            if i + 1 < nu {
                best = best.max(h[at(i + 1, j)] - d1);
                if j > 0 {
                    best = best.max(h[at(i + 1, j - 1)] - d2);
                }
                if j + 1 < nv {
                    best = best.max(h[at(i + 1, j + 1)] - d2);
                }
            }
            if j + 1 < nv {
                best = best.max(h[at(i, j + 1)] - d1);
            }
            h[at(i, j)] = best;
        }
    }
    // Lying flat on the mattress; hanging over its sides.
    let flat = bed.top_m + loft;
    for i in 0..nu {
        for j in 0..nv {
            let (_, v) = grid.uv(i, j);
            let out = v.abs() - bed.width_m / 2.0;
            let mut z = h[at(i, j)].max(flat);
            if out > 0.0 {
                z = z.min(flat - SKIRT_SLOPE * out).max(bed.top_m - SKIRT_M);
            }
            h[at(i, j)] = z;
        }
    }
    // Cloth does not crease at the grid: two 3×3 box passes, then kept at
    // least half its loft above the skin it rests on (the fill compresses
    // under its own weight on a ridge, [D]).
    for _ in 0..2 {
        let src = h.clone();
        for i in 0..nu {
            for j in 0..nv {
                let (mut sum, mut n) = (0.0, 0.0);
                for di in i.saturating_sub(1)..=(i + 1).min(nu - 1) {
                    for dj in j.saturating_sub(1)..=(j + 1).min(nv - 1) {
                        sum += src[at(di, dj)];
                        n += 1.0;
                    }
                }
                h[at(i, j)] = sum / n;
            }
        }
    }
    if let Some(b) = body {
        for (z, &top) in h.iter_mut().zip(b) {
            *z = z.max(top + (0.5 * loft).max(CLEAR_M));
        }
    }
    h
}

/// The duvet on `bed`, draped over the person in it (`sleeper`: their frame
/// and the pose `pose::evaluate` draws), or folded on the foot half if the
/// bed is empty. `None` only if the person cannot be posed.
pub fn drape(lib: &Library, bed: &Bed, sleeper: Option<(&PersonFrame, &BodyPose)>) -> Option<Drape> {
    let cover = sleeper.map_or(DuvetCover::Off, |(p, _)| cover_of(p));
    // Rest pose and the two probes, each with its own support lift.
    let posed_at = |chest: f32, abdomen: f32| {
        sleeper.and_then(|(p, b)| {
            let mut b = b.clone();
            b.breath_chest_m = chest;
            b.breath_abdomen_m = abdomen;
            evaluate(lib, Lod::Lod0, p, &b).ok()
        })
    };
    let rest = posed_at(0.0, 0.0);
    if sleeper.is_some() && rest.is_none() {
        return None;
    }
    // Where the top edge is, along the bed from its head end.
    let along = |k: Vec3| bed.local([k[0], k[1]]).0;
    let (u0, loft, rests_on_body) = match (cover, rest.as_ref()) {
        (DuvetCover::Shoulders, Some(r)) => {
            let k = r.keypoints();
            (along(k[2]).min(along(k[3])) - SHOULDER_TUCK_M, LOFT_M, true)
        }
        (DuvetCover::Hips, Some(r)) => {
            let k = r.keypoints();
            (along(k[8]).min(along(k[9])), LOFT_M, true)
        }
        (DuvetCover::PushedDown, _) => (bed.length_m * 2.0 / 3.0, LOFT_M * FOLDED_LOFT, true),
        // Off the sleeper, or an empty bed: folded on the foot half.
        _ => (bed.length_m / 2.0, LOFT_M * FOLDED_LOFT, sleeper.is_some()),
    };
    let u0 = u0.clamp(bed.length_m - LENGTH_M, bed.length_m - 2.0 * GRID_M);
    let grid = Grid::new(u0, bed);
    let bins = rest.as_ref().map(|r| cells(r, bed, &grid)).unwrap_or_default();
    let surface = |posed: Option<&crate::Posed>| {
        let body = posed.filter(|_| rests_on_body).map(|p| raster(p, &bins, &grid));
        heights(&grid, bed, body.as_deref(), loft)
    };
    let h0 = surface(rest.as_ref());
    let probe = |chest: f32, abdomen: f32| -> Vec<f32> {
        match sleeper {
            Some(_) => {
                let p = posed_at(chest, abdomen);
                let h = surface(p.as_ref());
                h.iter().zip(&h0).map(|(a, b)| (a - b) / PROBE_M).collect()
            }
            None => vec![0.0; h0.len()],
        }
    };
    let (fc, fa) = (probe(PROBE_M, 0.0), probe(0.0, PROBE_M));
    let (nu, nv) = (grid.nu, grid.nv);
    let at = |i: usize, j: usize| i * nv + j;
    let (s, c) = bed.yaw_rad.sin_cos();
    let mut positions = Vec::with_capacity(nu * nv);
    let mut normals = Vec::with_capacity(nu * nv);
    for i in 0..nu {
        for j in 0..nv {
            let (u, v) = grid.uv(i, j);
            let xy = bed.world(u, v);
            positions.push([xy[0], xy[1], h0[at(i, j)]]);
            // Gradient in the bed frame, then turned to the world.
            let du = (h0[at((i + 1).min(nu - 1), j)] - h0[at(i.saturating_sub(1), j)]) / (GRID_M * ((i + 1).min(nu - 1) - i.saturating_sub(1)).max(1) as f32);
            let dv = (h0[at(i, (j + 1).min(nv - 1))] - h0[at(i, j.saturating_sub(1))]) / (GRID_M * ((j + 1).min(nv - 1) - j.saturating_sub(1)).max(1) as f32);
            let (nx, ny) = (-du, -dv);
            let wn = [c * nx - s * ny, s * nx + c * ny, 1.0];
            let len = (wn[0] * wn[0] + wn[1] * wn[1] + 1.0).sqrt();
            normals.push([wn[0] / len, wn[1] / len, wn[2] / len]);
        }
    }
    let mut indices = Vec::with_capacity((nu - 1) * (nv - 1) * 6);
    for i in 0..nu - 1 {
        for j in 0..nv - 1 {
            let (a, b, d, e) = (at(i, j) as u32, at(i + 1, j) as u32, at(i, j + 1) as u32, at(i + 1, j + 1) as u32);
            // Counter-clockwise seen from above (u, v right-handed with z up).
            indices.extend([a, b, e, a, e, d]);
        }
    }
    let up = |f: Vec<f32>| f.into_iter().map(|z| [0.0, 0.0, z]).collect();
    Some(Drape { u0: grid.u0, nu, nv, positions, normals, indices, fields: [up(fc), up(fa)] })
}
