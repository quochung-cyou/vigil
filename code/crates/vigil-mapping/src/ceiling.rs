//! The ceiling from the fused depth (tsdf.rs).
//!
//! Measured where the depth camera saw a downward surface as wide as a
//! ceiling. Door lintels and window heads face down too, but as strips no
//! deeper than their wall: the highest downward surface wide enough in both
//! directions is the ceiling. Where the camera saw none, the ceiling is only
//! bounded from below: it lies above the highest free space it saw.
//!
//! The robot's D435 sits 0.275 m up, tilted 12° up (vigil-hw design.rs
//! `depth_camera_height`, `depth_camera_tilt_deg`), and its 424 × 240 image
//! has fy = 220.5 px (vigil-optics depth.rs `D435::left`), so the image's top
//! edge is atan(120 / 220.5) = 28.56° above its axis (`Tsdf::integrate`).
//! `tsdf::MAX_DEPTH_M` (3.0 m) bounds the depth along that axis, not the
//! range along the ray (`fuse_voxel`), so at 3.0 m the top edge is 0.275 +
//! 3.0 · (sin 12° + tan 28.56° · cos 12°) ≈ 2.50 m above the floor, and a
//! frame sees a 2.40 m ceiling between 2.48 and 2.62 m ahead of the camera.

use crate::tsdf::Tsdf;
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ceiling {
    /// The ceiling's height, metres above the floor.
    Measured(f64),
    /// Not seen: free space was seen up to this height.
    AtLeast(f64),
}

/// Lowest a downward surface counts as a ceiling, metres [D: 1.9 m, above
/// the underside of any furniture the camera can see; wall cabinets hang
/// from about 1.4 m].
pub const CEILING_MIN_HEIGHT_M: f64 = 1.9;

/// Narrowest a downward surface can be and be a ceiling, metres [D: 0.6 m;
/// a lintel or a window head is as deep as its wall, at most 0.40 m
/// (`StructureConfig::max_wall_m`)].
pub const CEILING_MIN_WIDTH_M: f64 = 0.6;

/// Fewest free voxels in a layer for it to bound the ceiling [D: 20, a
/// 0.6 m strip in front of a wall at 3 cm; one stray ray cannot set it].
///
/// Both reasons were written for tsdf-01, which fused only the band
/// (|d − z| ≤ `trunc`). Since Amendment 12 the fusion also writes +1 into
/// the voxels a frame sees through, out to the edges of the blocks it
/// touches (tsdf.rs module doc, `BLOCK`), and neither reason holds as
/// written: 20 free voxels can now be a narrower strip seen deeper than the
/// band, and a ray close to level with a layer fuses its whole run through
/// those blocks into it, where its band held at most 2·`trunc` of it, so
/// one ray can set a layer. A ray that crosses the layer steeply still
/// cannot. The robot's D435 (0.275 m up, tilted 12°; module doc) reaches a
/// layer above 1.5 m within its 3 m only on rays at least about 17° up (at
/// the image's side edges, xn = ±cx/fx ≈ ±0.96; 23.6° on its centre column;
/// brute force over the 424 × 240 pixel edges gives 17.08°), which cross a
/// 3 cm layer within about 10 cm (0.03 / tan 17°), a few voxels. The value
/// is unchanged (Amendment 12 changes no threshold); its cost is measured
/// on the sim sites.
pub const FREE_LAYER_MIN_VOXELS: usize = 20;

/// The ceiling, measured or bounded; None if the camera saw no free space.
///
/// The bound is `Tsdf::free_space_top`. Since Amendment 12 its free voxels
/// include space seen through, in front of the band (tsdf.rs). That is
/// still space the camera saw open, no higher than the camera or the patch
/// of surface its pixel saw, whichever is higher (`Tsdf::free_space_top`),
/// so it still bounds the ceiling from below; with more free
/// voxels in each layer, the bound can sit higher than tsdf-01's, nearer
/// the top of the space seen.
pub fn read(t: &Tsdf) -> Option<Ceiling> {
    let down: Vec<(usize, usize, f64)> = t.downward_surfaces().into_iter().filter(|s| s.2 > CEILING_MIN_HEIGHT_M).collect();
    let layer = |z: f64| ((z - t.origin[2]) / t.voxel).floor() as i64;
    let mut layers: Vec<i64> = down.iter().map(|s| layer(s.2)).collect();
    layers.sort_unstable();
    layers.dedup();
    // From the top: each layer with the crossings within a voxel of it.
    for &k in layers.iter().rev() {
        let band: Vec<(usize, usize, f64)> = down.iter().copied().filter(|s| (layer(s.2) - k).abs() <= 1).collect();
        if let Some(z) = widest_patch(t, &band) {
            return Some(Ceiling::Measured(z));
        }
    }
    t.free_space_top(FREE_LAYER_MIN_VOXELS).map(Ceiling::AtLeast)
}

/// Of the band's 8-connected patches of columns, those at least
/// `CEILING_MIN_WIDTH_M` across their narrower principal axis: the largest
/// one's median height.
fn widest_patch(t: &Tsdf, band: &[(usize, usize, f64)]) -> Option<f64> {
    let mut cols: HashMap<(usize, usize), Vec<f64>> = HashMap::new();
    for &(i, j, z) in band {
        cols.entry((i, j)).or_default().push(z);
    }
    let mut seen: HashMap<(usize, usize), bool> = cols.keys().map(|c| (*c, false)).collect();
    let mut keys: Vec<(usize, usize)> = cols.keys().copied().collect();
    keys.sort_unstable();
    let mut best: Option<(usize, f64)> = None;
    for start in keys {
        if seen[&start] {
            continue;
        }
        let mut patch = Vec::new();
        let mut queue = VecDeque::from([start]);
        seen.insert(start, true);
        while let Some((i, j)) = queue.pop_front() {
            patch.push((i, j));
            for (di, dj) in [(-1i64, -1i64), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1)] {
                let (ni, nj) = (i as i64 + di, j as i64 + dj);
                if ni < 0 || nj < 0 {
                    continue;
                }
                let c = (ni as usize, nj as usize);
                if seen.get(&c) == Some(&false) {
                    seen.insert(c, true);
                    queue.push_back(c);
                }
            }
        }
        if narrower_width(&patch, t.voxel) >= CEILING_MIN_WIDTH_M && best.is_none_or(|(n, _)| patch.len() > n) {
            let mut zs: Vec<f64> = patch.iter().flat_map(|c| cols[c].iter().copied()).collect();
            zs.sort_by(|a, b| a.total_cmp(b));
            best = Some((patch.len(), zs[zs.len() / 2]));
        }
    }
    best.map(|(_, z)| z)
}

/// A patch's width across its narrower principal axis: n whole columns
/// across have variance (n² − 1)/12 (in columns²), so n = √(12 λ + 1).
fn narrower_width(patch: &[(usize, usize)], voxel: f64) -> f64 {
    let n = patch.len() as f64;
    let (mx, my) = patch.iter().fold((0.0, 0.0), |(x, y), c| (x + c.0 as f64, y + c.1 as f64));
    let (mx, my) = (mx / n, my / n);
    let (mut a, mut b, mut c) = (0.0, 0.0, 0.0);
    for p in patch {
        let (dx, dy) = (p.0 as f64 - mx, p.1 as f64 - my);
        a += dx * dx;
        b += dx * dy;
        c += dy * dy;
    }
    let (a, b, c) = (a / n, b / n, c / n);
    let lambda_min = (a + c) / 2.0 - (((a - c) / 2.0).powi(2) + b * b).sqrt();
    (12.0 * lambda_min.max(0.0) + 1.0).sqrt() * voxel
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3 cm volume over a 3 × 2 m room: free air below `ceiling` (solid
    /// above it) where `roof` holds, everything else unobserved.
    ///
    /// Each surface is observed as the fusion now writes it (Amendment 12):
    /// its truncation band, and below that, space seen through at +1 for one
    /// 16-voxel block's depth (tsdf.rs `BLOCK`; the real reach ends where
    /// the touched blocks end). Until tsdf-02 this helper wrote the band
    /// alone, as tsdf-01 did.
    fn room(ceiling: f64, roof: impl Fn(f64, f64) -> bool, strips: &[([f64; 4], f64)]) -> Tsdf {
        let mut t = Tsdf::new([0.0, 0.0, -0.1], [3.0, 2.0, 2.8], 0.03, 0.09);
        for k in 0..t.n[2] {
            for j in 0..t.n[1] {
                for i in 0..t.n[0] {
                    let (x, y, z) = (t.origin[0] + (i as f64 + 0.5) * 0.03, t.origin[1] + (j as f64 + 0.5) * 0.03, t.origin[2] + (k as f64 + 0.5) * 0.03);
                    let idx = t.index(i, j, k);
                    // A strip (lintel): solid from its underside up to 2.3 m over its footprint.
                    let strip = strips.iter().find(|(r, _)| x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3]);
                    let surface = match strip {
                        Some((_, under)) => Some(*under),
                        None => roof(x, y).then_some(ceiling),
                    };
                    if let Some(s) = surface {
                        // Observed within the truncation band of the surface above,
                        // and seen through below the band, 16 voxels deep.
                        if (z - s).abs() <= 0.09 {
                            t.w[idx] = 1.0;
                            t.d[idx] = ((s - z) / 0.09).clamp(-1.0, 1.0) as f32;
                        } else if z < s - 0.09 && z >= s - 0.09 - 16.0 * 0.03 {
                            t.w[idx] = 1.0;
                            t.d[idx] = 1.0;
                        }
                    }
                }
            }
        }
        t
    }

    #[test]
    fn a_wide_downward_surface_is_the_ceiling_and_lintels_are_not() {
        // The ceiling at 2.4 m seen over 1.5 × 1 m, two lintels at 2.05 m.
        let lintels = [([0.2, 0.0, 1.1, 0.12], 2.05), ([2.0, 1.88, 2.9, 2.0], 2.05)];
        let t = room(2.4, |x, y| (1.0..2.5).contains(&x) && (0.5..1.5).contains(&y), &lintels);
        match read(&t) {
            Some(Ceiling::Measured(h)) => assert!((h - 2.4).abs() < 0.03, "ceiling {h}"),
            other => panic!("{other:?}"),
        }
        // Only the lintels seen: no ceiling, but a bound below it.
        let t = room(2.4, |_, _| false, &lintels);
        match read(&t) {
            Some(Ceiling::AtLeast(b)) => assert!(b > 1.9 && b < 2.4, "bound {b}"),
            other => panic!("{other:?}"),
        }
        // A strip of ceiling 0.3 m wide (seen past a wall's top) is a strip too.
        let t = room(2.4, |x, _| (1.0..1.3).contains(&x), &[]);
        assert!(matches!(read(&t), Some(Ceiling::AtLeast(_))));
    }

    #[test]
    fn nothing_seen_is_no_ceiling() {
        let t = Tsdf::new([0.0, 0.0, -0.1], [1.0, 1.0, 2.8], 0.03, 0.09);
        assert_eq!(read(&t), None);
    }

    #[test]
    fn a_strip_is_as_wide_as_it_is_across() {
        let strip: Vec<(usize, usize)> = (0..30).flat_map(|i| (0..4).map(move |j| (i, j))).collect();
        assert!((narrower_width(&strip, 0.03) - 0.12).abs() < 0.01);
        let square: Vec<(usize, usize)> = (0..30).flat_map(|i| (0..30).map(move |j| (i, j))).collect();
        assert!((narrower_width(&square, 0.03) - 0.9).abs() < 0.01);
    }
}
