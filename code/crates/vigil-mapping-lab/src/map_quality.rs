//! How well a robot's map places the apartment's surfaces, by source
//! (scoring only: the truth is the site's authored layout).
//!
//! The site map's walls are fitted faces (vigil-mapping structure.rs). When
//! they are off, the question is where the error came from:
//!
//! - **LiDAR surfaces** (`SiteMap.surfaces`, the mapping run's own returns
//!   at their optimised poses): against every true surface the scan plane
//!   crosses (walls and furniture). This is SLAM, the sensor and the map
//!   frame together.
//! - **TSDF** (the fused depth mesh): its vertices between 0.5 and 2.0 m
//!   against the true wall faces and any furniture standing that high.
//! - **Fitted faces**: each room-side wall face against the true faces,
//!   with the nearest true furniture beside it, so a face pulled in by a
//!   sofa or a wardrobe along the wall shows as such.
//!
//! Plus the fitted wall thickness against the true one, and the ceiling
//! height against the layout's.

use crate::site::Site;
use crate::structure_score::{to_world, true_faces_facing, Detected, DetectedFace};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use vigil_contract::SiteMap;
use vigil_mapping::mesh::Mesh;
use vigil_sim::lidar::{Footprint, Obstacle};

/// Farthest a point is searched for a true surface, metres: beyond this it
/// is reported as this far (a surface the map has and the layout does not).
pub const SEARCH_M: f64 = 0.5;
/// A face with true furniture within this of it is furniture-lined, metres.
pub const LINED_M: f64 = 0.15;
/// Heights of the TSDF vertices compared with the walls, metres [D: above
/// skirting and most seat backs' tops, below door heads and the ceiling].
pub const TSDF_BAND_M: [f64; 2] = [0.5, 2.0];
/// A fitted-face sample within this of a door opening's centre line, and
/// beside the opening, lies in the doorway, metres [D: wider than any
/// fitted face's offset from its wall, so a face drawn a few cm into the
/// room still has its doorway samples left out].
pub const DOORWAY_BAND_M: f64 = 0.3;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourceError {
    pub points: usize,
    pub rms_m: f64,
    pub p90_m: f64,
    pub max_m: f64,
}

impl SourceError {
    fn of(mut e: Vec<f64>) -> SourceError {
        if e.is_empty() {
            return SourceError::default();
        }
        let rms = (e.iter().map(|v| v * v).sum::<f64>() / e.len() as f64).sqrt();
        e.sort_by(|a, b| a.total_cmp(b));
        SourceError { points: e.len(), rms_m: rms, p90_m: e[((e.len() - 1) as f64 * 0.9).round() as usize], max_m: e[e.len() - 1] }
    }
}

/// One fitted room-side wall face (apartment frame) against the true faces
/// facing the same way (its room's side).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FaceRow {
    pub a: [f64; 2],
    pub b: [f64; 2],
    pub length_m: f64,
    pub rms_m: f64,
    pub max_m: f64,
    /// The true furniture nearest the face, if within `LINED_M`: (id, metres).
    pub lined_by: Option<(String, f64)>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ThicknessRow {
    pub fitted_m: f64,
    pub true_m: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CeilingScore {
    pub true_m: f64,
    /// `SiteMap.ceiling_height_m`: published as measured.
    pub published_m: Option<f64>,
    pub error_m: Option<f64>,
    /// `SiteMap.ceiling_lower_bound_m`, when the ceiling was not seen.
    #[serde(default)]
    pub lower_bound_m: Option<f64>,
    /// Whether that bound lies at or below the true ceiling.
    #[serde(default)]
    pub bound_holds: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MapQualityScore {
    pub lidar_surfaces: SourceError,
    /// Absent where no depth camera ran (a map rebuilt from its replay).
    pub tsdf_walls: Option<SourceError>,
    pub fitted_faces: SourceError,
    /// Fitted-face samples (2 cm) left out because they lie in a true door opening.
    pub doorway_samples_excluded: usize,
    pub faces: Vec<FaceRow>,
    pub thickness: Vec<ThicknessRow>,
    pub ceiling: CeilingScore,
}

/// Points in `BUCKET_M` buckets, for nearest-distance queries within `SEARCH_M`.
struct Index {
    buckets: HashMap<(i64, i64), Vec<[f64; 2]>>,
}

const BUCKET_M: f64 = 0.1;

impl Index {
    fn new(points: &[[f64; 2]]) -> Index {
        let mut buckets: HashMap<(i64, i64), Vec<[f64; 2]>> = HashMap::new();
        for p in points {
            buckets.entry(key(*p)).or_default().push(*p);
        }
        Index { buckets }
    }

    /// Distance from `p` to the nearest indexed point, at most `SEARCH_M`.
    fn nearest(&self, p: [f64; 2]) -> f64 {
        let (kx, ky) = key(p);
        let r = (SEARCH_M / BUCKET_M).ceil() as i64;
        let mut best = SEARCH_M;
        for dy in -r..=r {
            for dx in -r..=r {
                if let Some(v) = self.buckets.get(&(kx + dx, ky + dy)) {
                    for q in v {
                        best = best.min((p[0] - q[0]).hypot(p[1] - q[1]));
                    }
                }
            }
        }
        best
    }
}

/// True wall-face samples with the direction of their room. A fitted face
/// is scored against the true faces facing the same way: inside a 12 cm
/// wall, a face that crossed to the far side is otherwise 2 cm from the
/// wrong face and reads as right.
struct FaceIndex {
    buckets: HashMap<(i64, i64), Vec<([f64; 2], [f64; 2])>>,
}

/// Facing the same way: normals within 60°.
const SAME_FACING_COS: f64 = 0.5;

impl FaceIndex {
    fn new(faces: &[([f64; 2], [f64; 2])]) -> FaceIndex {
        let mut buckets: HashMap<(i64, i64), Vec<([f64; 2], [f64; 2])>> = HashMap::new();
        for f in faces {
            buckets.entry(key(f.0)).or_default().push(*f);
        }
        FaceIndex { buckets }
    }

    /// Distance from `p` to the nearest true face whose room lies towards
    /// `into_room`, at most `SEARCH_M`.
    fn nearest_facing(&self, p: [f64; 2], into_room: [f64; 2]) -> f64 {
        let (kx, ky) = key(p);
        let r = (SEARCH_M / BUCKET_M).ceil() as i64;
        let mut best = SEARCH_M;
        for dy in -r..=r {
            for dx in -r..=r {
                for (q, n) in self.buckets.get(&(kx + dx, ky + dy)).into_iter().flatten() {
                    if n[0] * into_room[0] + n[1] * into_room[1] >= SAME_FACING_COS {
                        best = best.min((p[0] - q[0]).hypot(p[1] - q[1]));
                    }
                }
            }
        }
        best
    }
}

fn key(p: [f64; 2]) -> (i64, i64) {
    ((p[0] / BUCKET_M).floor() as i64, (p[1] / BUCKET_M).floor() as i64)
}

/// The outline of every obstacle that crosses height `z_m`, sampled every
/// centimetre (apartment frame): the surfaces a scan plane at that height meets.
pub fn true_surfaces_at(obstacles: &[Obstacle], z_m: f64) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for o in obstacles.iter().filter(|o| o.crosses(z_m)) {
        match o.footprint {
            Footprint::Box { centre, size, yaw } => {
                let (s, c) = yaw.sin_cos();
                let (hx, hy) = (size[0] / 2.0, size[1] / 2.0);
                let corners = [[-hx, -hy], [hx, -hy], [hx, hy], [-hx, hy]];
                for k in 0..4 {
                    let (a, b) = (corners[k], corners[(k + 1) % 4]);
                    let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / 0.01).ceil().max(1.0) as usize;
                    for i in 0..n {
                        let t = i as f64 / n as f64;
                        let (lx, ly) = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
                        out.push([centre[0] + c * lx - s * ly, centre[1] + s * lx + c * ly]);
                    }
                }
            }
            Footprint::Circle { centre, radius } => {
                let n = (2.0 * core::f64::consts::PI * radius / 0.01).ceil().max(8.0) as usize;
                for i in 0..n {
                    let a = 2.0 * core::f64::consts::PI * i as f64 / n as f64;
                    out.push([centre[0] + radius * a.cos(), centre[1] + radius * a.sin()]);
                }
            }
        }
    }
    out
}

/// Distance from `p` to a furniture item's footprint (0 inside it).
fn to_box(f: &vigil_contract::Furniture, p: [f64; 2]) -> f64 {
    let (s, c) = (f.yaw_rad as f64).sin_cos();
    let (dx, dy) = (p[0] - f.position[0] as f64, p[1] - f.position[1] as f64);
    let (lx, ly) = (c * dx + s * dy, -s * dx + c * dy);
    let ex = (lx.abs() - f.size_m[0] as f64 / 2.0).max(0.0);
    let ey = (ly.abs() - f.size_m[1] as f64 / 2.0).max(0.0);
    ex.hypot(ey)
}

/// Every door opening of the site: (start, end) along its wall's centre
/// line, and the half-width of the band it cuts (`DOORWAY_BAND_M`).
fn door_openings(site: &Site) -> Vec<([f64; 2], [f64; 2], f64)> {
    let walls = site.walls();
    site.layout
        .openings
        .iter()
        .filter(|o| o.kind == vigil_contract::OpeningKind::Door)
        .filter_map(|o| {
            let w = walls.iter().find(|w| w.id == o.wall_id)?;
            let (a, b) = ([w.a[0] as f64, w.a[1] as f64], [w.b[0] as f64, w.b[1] as f64]);
            let len = (b[0] - a[0]).hypot(b[1] - a[1]);
            let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
            let (s, e) = (o.offset_m as f64, (o.offset_m + o.width_m) as f64);
            Some(([a[0] + d[0] * s, a[1] + d[1] * s], [a[0] + d[0] * e, a[1] + d[1] * e], DOORWAY_BAND_M))
        })
        .collect()
}

fn distance_to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

fn samples(a: [f64; 2], b: [f64; 2]) -> Vec<[f64; 2]> {
    let len = (b[0] - a[0]).hypot(b[1] - a[1]);
    let n = (len / 0.02).ceil().max(1.0) as usize;
    (0..=n).map(|k| k as f64 / n as f64).map(|t| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]).collect()
}

/// The map against the site's truth. `detected` is the scorer's reading of
/// the same map (`detected_from_map`); `mesh` is the fused depth mesh in
/// the map frame, if there is one; `lidar_height_m` the scan plane.
pub fn score_map_quality(site: &Site, map: &SiteMap, detected: &Detected, mesh: Option<&Mesh>, lidar_height_m: f64) -> MapQualityScore {
    let dock = &site.dock;
    let faces_facing = true_faces_facing(site);
    let faces_true: Vec<[f64; 2]> = faces_facing.iter().map(|f| f.0).collect();
    let faces_index = Index::new(&faces_true);
    let facing_index = FaceIndex::new(&faces_facing);
    let scan_index = Index::new(&true_surfaces_at(&site.lidar_obstacles(), lidar_height_m));

    // LiDAR surfaces: the map's own returns, against what the scan plane meets.
    let lidar: Vec<f64> = map
        .surfaces
        .decode()
        .unwrap_or_default()
        .into_iter()
        .map(|p| scan_index.nearest(to_world(dock, [p[0] as f64, p[1] as f64])))
        .collect();

    // TSDF: vertices in the wall band, against the true wall faces and any
    // furniture standing that high (a wardrobe's front is a surface too).
    let tsdf_walls = mesh.map(|m| {
        let e: Vec<f64> = m
            .positions
            .iter()
            .filter(|v| (TSDF_BAND_M[0]..=TSDF_BAND_M[1]).contains(&(v[2] as f64)))
            .map(|v| {
                let p = to_world(dock, [v[0] as f64, v[1] as f64]);
                let furniture = site
                    .furniture()
                    .into_iter()
                    .filter(|f| f.size_m[2] as f64 >= v[2] as f64)
                    .map(|f| to_box(f, p))
                    .fold(SEARCH_M, f64::min);
                faces_index.nearest(p).min(furniture)
            })
            .collect();
        SourceError::of(e)
    });

    // Fitted faces, one row each. The true faces stop at door openings, and
    // a fitted face runs straight across them (the map keeps its doors
    // apart): its samples in a doorway are left out, or every door would
    // count as up to half its width of wall error.
    let doorways = door_openings(site);
    let in_doorway = |p: &[f64; 2]| doorways.iter().any(|(a, b, half)| distance_to_segment(*p, *a, *b) <= *half);
    let mut all = Vec::new();
    let mut doorway_samples = 0usize;
    let faces: Vec<FaceRow> = detected
        .faces
        .iter()
        .map(|&DetectedFace { a, b, into_room }| {
            let (a, b) = (&a, &b);
            let every = samples(*a, *b);
            let pts: Vec<[f64; 2]> = every.iter().copied().filter(|p| !in_doorway(p)).collect();
            doorway_samples += every.len() - pts.len();
            let e: Vec<f64> = pts.iter().map(|p| facing_index.nearest_facing(*p, into_room)).collect();
            all.extend(e.iter().copied());
            let lined_by = site
                .furniture()
                .into_iter()
                .filter(|f| !f.movable)
                .map(|f| (f.id.clone(), pts.iter().map(|p| to_box(f, *p)).fold(f64::INFINITY, f64::min)))
                .filter(|(_, d)| *d <= LINED_M)
                .min_by(|x, y| x.1.total_cmp(&y.1));
            let s = SourceError::of(e);
            FaceRow { a: *a, b: *b, length_m: (b[0] - a[0]).hypot(b[1] - a[1]), rms_m: s.rms_m, max_m: s.max_m, lined_by }
        })
        .collect();

    // Thickness: each map wall against the nearest true wall parallel to it.
    let thickness = map
        .walls
        .iter()
        .filter_map(|w| {
            let (a, b) = (to_world(dock, [w.a[0] as f64, w.a[1] as f64]), to_world(dock, [w.b[0] as f64, w.b[1] as f64]));
            let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            let dir = [(b[0] - a[0]), (b[1] - a[1])];
            site.walls()
                .into_iter()
                .filter(|t| {
                    let td = [(t.b[0] - t.a[0]) as f64, (t.b[1] - t.a[1]) as f64];
                    (dir[0] * td[1] - dir[1] * td[0]).abs() < 0.1 * dir[0].hypot(dir[1]) * td[0].hypot(td[1])
                })
                .map(|t| {
                    let (ta, tb) = ([t.a[0] as f64, t.a[1] as f64], [t.b[0] as f64, t.b[1] as f64]);
                    (t.thickness_m as f64, samples(ta, tb).iter().map(|q| (q[0] - mid[0]).hypot(q[1] - mid[1])).fold(f64::INFINITY, f64::min))
                })
                .filter(|(_, d)| *d < 0.3)
                .min_by(|x, y| x.1.total_cmp(&y.1))
                .map(|(t, _)| ThicknessRow { fitted_m: w.thickness_m as f64, true_m: t })
        })
        .collect();

    let true_m = site.layout.ceiling_height_m as f64;
    let published_m = map.ceiling_height_m.map(f64::from);
    let lower_bound_m = map.ceiling_lower_bound_m.map(f64::from);
    MapQualityScore {
        lidar_surfaces: SourceError::of(lidar),
        tsdf_walls,
        fitted_faces: SourceError::of(all),
        doorway_samples_excluded: doorway_samples,
        faces,
        thickness,
        ceiling: CeilingScore {
            true_m,
            published_m,
            error_m: published_m.map(|p| p - true_m),
            lower_bound_m,
            // A bound one voxel above the truth still holds (it is a voxel centre).
            bound_holds: lower_bound_m.map(|b| b <= true_m + vigil_mapping::tsdf::VOXEL_M),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_summarise_and_boxes_measure_from_their_faces() {
        let s = SourceError::of(vec![0.0, 0.03, 0.04]);
        assert_eq!(s.points, 3);
        assert!((s.rms_m - (0.0025f64 / 3.0).sqrt()).abs() < 1e-12 && s.max_m == 0.04 && s.p90_m == 0.04);
        let f = vigil_contract::Furniture { id: "sofa".into(), kind: vigil_contract::FurnitureKind::Sofa, position: [1.0, 1.0], yaw_rad: 0.0, size_m: [2.0, 0.8, 0.9], movable: false };
        assert!(to_box(&f, [1.0, 1.0]) == 0.0);
        assert!((to_box(&f, [1.0, 1.6]) - 0.2).abs() < 1e-6, "f32 sizes");
        let idx = Index::new(&[[0.0, 0.0], [1.0, 0.0]]);
        assert!((idx.nearest([0.9, 0.0]) - 0.1).abs() < 1e-12);
        assert_eq!(idx.nearest([5.0, 5.0]), SEARCH_M);
    }
}
