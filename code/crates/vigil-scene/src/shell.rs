//! The room shell from the layout: floors, ceilings, walls cut by their
//! openings, and window panes. Built here and only here.
//!
//! - Floors are the room polygons at z = 0 in the room's floor material,
//!   ceilings the same polygons at the layout's ceiling height.
//! - A wall is a box along its segment (thickness, height) with every door
//!   and window opening cut through it, jambs, sill and head included. Its
//!   radio layers are its construction (vigil-contract `WallConstruction`,
//!   checked by `check_constructions`; a layout with a wall that states none
//!   is refused): a solid wall is one layer of its material, a stud
//!   partition its boards with the air cavity between them (`wall_layers`).
//!   A face with a room on its side is painted; a face with no room on its
//!   side is the construction's own material.
//! - A window opening holds a 4 mm pane in the wall's centre plane. A door
//!   opening is left open: the layout has no door state, and the robot and
//!   the residents pass through [D].

use crate::{Layer, Part, PartKind};
use vigil_contract::{check_constructions, FloorMaterial, Layout, OpeningKind, P2040Material, WallConstruction};

pub const PAINT: &str = "wall_paint_plasterboard";
pub const CONCRETE: &str = "envelope_concrete";
pub const CEILING: &str = "ceiling_board";
pub const GLASS: &str = "window_glass";
/// Gypsum board thickness in a stud partition, m (EN 520 standard board):
/// the board the simulator's suite-internal walls state (vigil-world
/// `WallFunction::SuiteInternal`).
pub const BOARD_M: f64 = 0.0125;
pub const PANE_M: f64 = 0.004;

/// The scene material of a wall construction's material.
pub fn wall_material(m: P2040Material) -> &'static str {
    match m {
        P2040Material::Concrete => CONCRETE,
        P2040Material::Plasterboard => PAINT,
    }
}

/// A wall's radio layers, from one face to the other, from its construction
/// in a wall `thickness_m` thick: a solid wall is one layer of its
/// construction's thickness; a stud partition's boards are split between the
/// two faces (the extra one, for an odd count, on the first) with the air
/// cavity, the rest of the thickness, between them.
pub fn wall_layers(c: &WallConstruction, thickness_m: f64) -> Vec<Layer> {
    let (mat, d) = (wall_material(c.material), c.layer_thickness_m as f64);
    let board = || Layer { material: Some(mat.to_string()), thickness_m: d };
    match c.material {
        P2040Material::Concrete => vec![board()],
        P2040Material::Plasterboard => {
            let n = c.layers as usize;
            let first = n.div_ceil(2);
            let mut out: Vec<Layer> = (0..first).map(|_| board()).collect();
            out.push(Layer { material: None, thickness_m: (thickness_m - n as f64 * d).max(0.0) });
            out.extend((first..n).map(|_| board()));
            out
        }
    }
}

pub fn floor_material(f: FloorMaterial) -> &'static str {
    match f {
        FloorMaterial::Oak => "floor_oak",
        FloorMaterial::Vinyl => "floor_vinyl",
        FloorMaterial::Tile => "floor_tile",
    }
}

#[derive(Default)]
struct Mesh {
    positions: Vec<[f64; 3]>,
    normals: Vec<[f64; 3]>,
    triangles: Vec<[u32; 3]>,
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Mesh {
    /// A planar quad p0..p3 (in order around it) facing `n`, wound
    /// counter-clockwise seen from that side.
    fn quad(&mut self, p: [[f64; 3]; 4], n: [f64; 3]) {
        let base = self.positions.len() as u32;
        let ccw = dot(cross(sub(p[1], p[0]), sub(p[2], p[0])), n) > 0.0;
        self.positions.extend_from_slice(&p);
        self.normals.extend_from_slice(&[n; 4]);
        if ccw {
            self.triangles.push([base, base + 1, base + 2]);
            self.triangles.push([base, base + 2, base + 3]);
        } else {
            self.triangles.push([base, base + 2, base + 1]);
            self.triangles.push([base, base + 3, base + 2]);
        }
    }

    fn polygon(&mut self, poly: &[[f64; 2]], z: f64, up: bool) {
        let base = self.positions.len() as u32;
        let n = [0.0, 0.0, if up { 1.0 } else { -1.0 }];
        for p in poly {
            self.positions.push([p[0], p[1], z]);
            self.normals.push(n);
        }
        for t in triangulate(poly) {
            let t = t.map(|i| base + i as u32);
            self.triangles.push(if up { t } else { [t[0], t[2], t[1]] });
        }
    }

    fn part(self, id: String, kind: PartKind, material: &str, layers: Vec<Layer>) -> Part {
        Part { id, kind, material: material.to_string(), layers, positions: self.positions, normals: self.normals, triangles: self.triangles }
    }
}

/// Ear-clipping triangulation of a simple polygon (either winding); the
/// triangles are counter-clockwise.
pub fn triangulate(poly: &[[f64; 2]]) -> Vec<[usize; 3]> {
    let area: f64 = (0..poly.len()).map(|i| {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        p[0] * q[1] - q[0] * p[1]
    }).sum();
    let mut idx: Vec<usize> = (0..poly.len()).collect();
    if area < 0.0 {
        idx.reverse();
    }
    let cr = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let mut out = Vec::new();
    while idx.len() > 3 {
        let n = idx.len();
        let ear = (0..n).find(|&i| {
            let (a, b, c) = (poly[idx[(i + n - 1) % n]], poly[idx[i]], poly[idx[(i + 1) % n]]);
            if cr(a, b, c) <= 1e-12 {
                return false;
            }
            !idx.iter().any(|&j| {
                let p = poly[j];
                if p == a || p == b || p == c {
                    return false;
                }
                cr(a, b, p) >= 0.0 && cr(b, c, p) >= 0.0 && cr(c, a, p) >= 0.0
            })
        });
        let Some(i) = ear else { break };
        out.push([idx[(i + n - 1) % n], idx[i], idx[(i + 1) % n]]);
        idx.remove(i);
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

fn p2(v: [f32; 2]) -> [f64; 2] {
    [v[0] as f64, v[1] as f64]
}

/// The room shell's parts, world frame (metres, z up).
/// `layer_m` gives a material's layer thickness (its manifest `layerM`).
/// Refuses a layout whose walls do not all state a construction that fits
/// them (`check_constructions`'s message).
pub fn shell(layout: &Layout, layer_m: impl Fn(&str) -> f64) -> Result<Vec<Part>, String> {
    check_constructions(layout)?;
    let layer = |mat: &str| Layer { material: Some(mat.to_string()), thickness_m: layer_m(mat) };
    let h_ceil = layout.ceiling_height_m as f64;
    let rooms: Vec<Vec<[f64; 2]>> = layout.rooms.iter().map(|r| r.polygon.iter().map(|v| p2(*v)).collect()).collect();
    let in_room = |p: [f64; 2]| layout.rooms.iter().any(|r| r.contains([p[0] as f32, p[1] as f32]));
    let mut parts = Vec::new();
    for (room, poly) in layout.rooms.iter().zip(&rooms) {
        let mat = floor_material(room.floor);
        let mut m = Mesh::default();
        m.polygon(poly, 0.0, true);
        parts.push(m.part(format!("floor/{}", room.id), PartKind::Floor, mat, vec![layer(mat)]));
        let mut c = Mesh::default();
        c.polygon(poly, h_ceil, false);
        parts.push(c.part(format!("ceiling/{}", room.id), PartKind::Ceiling, CEILING, vec![layer(CEILING)]));
    }
    for w in &layout.walls {
        let (a, b) = (p2(w.a), p2(w.b));
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        if len <= 0.0 {
            continue;
        }
        let (t, h) = (w.thickness_m as f64, w.height_m as f64);
        let u = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
        let n = [-u[1], u[0]];
        let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let probe = |side: f64| in_room([mid[0] + n[0] * side * (t / 2.0 + 0.05), mid[1] + n[1] * side * (t / 2.0 + 0.05)]);
        let (left_room, right_room) = (probe(1.0), probe(-1.0));
        let c = w.construction.as_ref().expect("check_constructions: every wall states one");
        let layers = wall_layers(c, t);
        let at = |s: f64, side: f64, z: f64| [a[0] + u[0] * s + n[0] * side * t / 2.0, a[1] + u[1] * s + n[1] * side * t / 2.0, z];
        let mut openings: Vec<_> = layout
            .openings
            .iter()
            .filter(|o| o.wall_id == w.id)
            .map(|o| {
                let s0 = (o.offset_m as f64).clamp(0.0, len);
                let s1 = (o.offset_m as f64 + o.width_m as f64).clamp(0.0, len);
                let z0 = (o.sill_m as f64).clamp(0.0, h);
                let z1 = (o.sill_m as f64 + o.height_m as f64).clamp(0.0, h);
                (o, s0, s1, z0, z1)
            })
            .collect();
        openings.sort_by(|x, y| x.1.total_cmp(&y.1));
        // Breakpoints along the wall; between two, the wall face is the
        // height range minus the openings covering that stretch.
        let mut cuts = vec![0.0, len];
        for o in &openings {
            cuts.push(o.1);
            cuts.push(o.2);
        }
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|x, y| (*x - *y).abs() < 1e-9);
        let mut rects = Vec::new();
        for s in cuts.windows(2) {
            let (s0, s1) = (s[0], s[1]);
            let mut holes: Vec<(f64, f64)> = openings
                .iter()
                .filter(|o| o.1 <= s0 + 1e-9 && o.2 >= s1 - 1e-9)
                .map(|o| (o.3, o.4))
                .collect();
            holes.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut z = 0.0;
            for (z0, z1) in holes {
                if z0 > z + 1e-9 {
                    rects.push((s0, s1, z, z0));
                }
                z = z.max(z1);
            }
            if h > z + 1e-9 {
                rects.push((s0, s1, z, h));
            }
        }
        for (side, has_room, name) in [(1.0, left_room, "left"), (-1.0, right_room, "right")] {
            let mut m = Mesh::default();
            let nn = [n[0] * side, n[1] * side, 0.0];
            for &(s0, s1, z0, z1) in &rects {
                m.quad([at(s0, side, z0), at(s1, side, z0), at(s1, side, z1), at(s0, side, z1)], nn);
            }
            let mat = if has_room { PAINT } else { wall_material(c.material) };
            parts.push(m.part(format!("wall/{}/{name}", w.id), PartKind::Wall, mat, layers.clone()));
        }
        // Ends, top, and the reveals of every opening (painted).
        let mut e = Mesh::default();
        let uu = [u[0], u[1], 0.0];
        let neg = |v: [f64; 3]| [-v[0], -v[1], -v[2]];
        e.quad([at(0.0, -1.0, 0.0), at(0.0, 1.0, 0.0), at(0.0, 1.0, h), at(0.0, -1.0, h)], neg(uu));
        e.quad([at(len, -1.0, 0.0), at(len, 1.0, 0.0), at(len, 1.0, h), at(len, -1.0, h)], uu);
        e.quad([at(0.0, -1.0, h), at(len, -1.0, h), at(len, 1.0, h), at(0.0, 1.0, h)], [0.0, 0.0, 1.0]);
        for &(_, s0, s1, z0, z1) in &openings {
            e.quad([at(s0, -1.0, z0), at(s0, 1.0, z0), at(s0, 1.0, z1), at(s0, -1.0, z1)], uu);
            e.quad([at(s1, -1.0, z0), at(s1, 1.0, z0), at(s1, 1.0, z1), at(s1, -1.0, z1)], neg(uu));
            if z0 > 1e-9 {
                e.quad([at(s0, -1.0, z0), at(s1, -1.0, z0), at(s1, 1.0, z0), at(s0, 1.0, z0)], [0.0, 0.0, 1.0]);
            }
            if z1 < h - 1e-9 {
                e.quad([at(s0, -1.0, z1), at(s1, -1.0, z1), at(s1, 1.0, z1), at(s0, 1.0, z1)], [0.0, 0.0, -1.0]);
            }
        }
        parts.push(e.part(format!("wall/{}/edges", w.id), PartKind::Wall, PAINT, layers.clone()));
        for &(o, s0, s1, z0, z1) in &openings {
            if o.kind != OpeningKind::Window {
                continue;
            }
            let pane = |s: f64, side: f64, z: f64| {
                let off = side * PANE_M / 2.0;
                [a[0] + u[0] * s + n[0] * off, a[1] + u[1] * s + n[1] * off, z]
            };
            let mut g = Mesh::default();
            for side in [1.0, -1.0] {
                g.quad([pane(s0, side, z0), pane(s1, side, z0), pane(s1, side, z1), pane(s0, side, z1)], [n[0] * side, n[1] * side, 0.0]);
            }
            parts.push(g.part(format!("window/{}", o.id), PartKind::Window, GLASS, vec![Layer { material: Some(GLASS.into()), thickness_m: PANE_M }]));
        }
    }
    Ok(parts)
}
