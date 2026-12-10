//! Placing the robot's map on the care home's floor plan (onboarding): the
//! plan's wall faces (the architect's drawing, uploaded at onboarding; walls
//! only, no furniture) against the map's LiDAR points.
//!
//! The installer picks the apartment on the plan, which gives its outline.
//! Search: the map is centred on the outline's centre and turned in 5° steps
//! all the way round; at each turn the best shift on a ±1.5 m, 0.1 m grid
//! (field lookup only), then a correlative match (matcher.rs, ±0.6 m, ±4°)
//! refines the pose; the best-scoring pose wins [D]. Furniture and people cover parts of the walls, so the score uses
//! the likelihood of every point and the residual is reported, not hidden.

use crate::geom::Se2;
use crate::matcher::{match_scan, quality, LikelihoodField, Window};
use vigil_contract::{SiteRegistration, Wall};

/// Wall-face points of the plan (2 cm apart, both faces).
pub fn plan_points(walls: &[&Wall]) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for w in walls {
        let (a, b) = ([w.a[0] as f64, w.a[1] as f64], [w.b[0] as f64, w.b[1] as f64]);
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        if len < 1e-6 {
            continue;
        }
        let dir = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
        let nrm = [-dir[1], dir[0]];
        let half = w.thickness_m as f64 / 2.0;
        let mut s = 0.0;
        while s <= len {
            for side in [-1.0, 1.0] {
                out.push([a[0] + dir[0] * s + nrm[0] * side * half, a[1] + dir[1] * s + nrm[1] * side * half]);
            }
            s += 0.02;
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Registration {
    /// site = map_to_site ⊕ map point.
    pub map_to_site: Se2,
    /// Mean field value of the map's points on the plan, 0–1.
    pub quality: f64,
    /// Share of map points within about 1.2σ of a plan wall.
    pub inlier_share: f64,
}

/// Translation searched around each turn's prior before the fine match [D:
/// ±1.5 m in 0.1 m steps; the map's free-floor centroid and the plan's
/// room-area centroid differ by what furniture covers, well under 1.5 m].
const COARSE_XY_M: f64 = 1.5;
const COARSE_STEP_M: f64 = 0.1;

/// Register the map's points (map frame) to the plan's walls, the apartment's
/// outline centre `centre` on the plan as the starting position (the map's
/// points' centroid is put on it).
pub fn register(map_points: &[[f64; 2]], plan: &[[f64; 2]], centre: [f64; 2]) -> Option<Registration> {
    let n = map_points.len().max(1) as f64;
    let mc = map_points.iter().fold([0.0, 0.0], |s, p| [s[0] + p[0] / n, s[1] + p[1] / n]);
    register_about(map_points, mc, plan, centre)
}

/// As `register`, turning the map about `map_centre` (the centroid of its
/// free floor is the steadier choice: wall points crowd where the robot
/// drove) and putting that on the plan's `centre` (its rooms' area centroid).
pub fn register_about(map_points: &[[f64; 2]], map_centre: [f64; 2], plan: &[[f64; 2]], centre: [f64; 2]) -> Option<Registration> {
    if map_points.len() < 50 || plan.is_empty() {
        return None;
    }
    let field = LikelihoodField::build(plan, COARSE_XY_M + 1.0);
    let mc = map_centre;
    // Thin the points (the matcher's cost grows with them).
    let step = (map_points.len() / 1500).max(1);
    let pts: Vec<[f64; 2]> = map_points.iter().step_by(step).copied().collect();
    let coarse = |pose: &Se2| pts.iter().map(|p| field.sample(pose.apply(*p)).0).sum::<f64>();
    let half = (COARSE_XY_M / COARSE_STEP_M).round() as i64;
    let mut best: Option<Registration> = None;
    for k in 0..72 {
        let th = k as f64 * 5f64.to_radians();
        // Rotate about the map centre, then put it on the plan centre.
        let (s, c) = th.sin_cos();
        let t = [centre[0] - (c * mc[0] - s * mc[1]), centre[1] - (s * mc[0] + c * mc[1])];
        // Coarse: the best shift on a grid around it.
        let mut prior = Se2::new(t[0], t[1], th);
        let mut score = coarse(&prior);
        for iy in -half..=half {
            for ix in -half..=half {
                let cand = Se2::new(t[0] + ix as f64 * COARSE_STEP_M, t[1] + iy as f64 * COARSE_STEP_M, th);
                let v = coarse(&cand);
                if v > score {
                    (prior, score) = (cand, v);
                }
            }
        }
        let Some(m) = match_scan(&field, &pts, prior, Window { xy_m: 0.6, th_rad: 4f64.to_radians() }) else {
            continue;
        };
        if best.is_none_or(|b| m.quality > b.quality) {
            best = Some(Registration {
                map_to_site: m.pose,
                quality: m.quality,
                inlier_share: m.inlier_share,
            });
        }
    }
    let b = best?;
    let (q, inl) = quality(&field, &pts, &b.map_to_site);
    Some(Registration { quality: q, inlier_share: inl, ..b })
}

/// The contract form.
pub fn to_contract(r: &Registration, plan_id: &str) -> SiteRegistration {
    SiteRegistration {
        site_plan_id: plan_id.into(),
        map_to_site: [r.map_to_site.x as f32, r.map_to_site.y as f32, r.map_to_site.th as f32],
        method: format!(
            "LiDAR map points matched to the floor plan's wall faces (72 turns × correlative match); {:.0} % of points on a plan wall",
            100.0 * r.inlier_share
        ),
        residual_m: ((1.0 - r.quality).max(0.0) * crate::matcher::FIELD_SIGMA_M) as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An L-shaped plan; the map is the same walls seen from a turned,
    /// shifted frame (minus a stretch hidden by furniture).
    #[test]
    fn finds_the_turn_and_shift() {
        let wall = |a: [f32; 2], b: [f32; 2]| Wall { id: String::new(), a, b, thickness_m: 0.12, height_m: 2.4, construction: None };
        let walls = [wall([0.0, 0.0], [6.0, 0.0]), wall([6.0, 0.0], [6.0, 3.0]), wall([6.0, 3.0], [2.5, 3.0]), wall([2.5, 3.0], [2.5, 4.5]), wall([2.5, 4.5], [0.0, 4.5]), wall([0.0, 4.5], [0.0, 0.0])];
        let refs: Vec<&Wall> = walls.iter().collect();
        let plan = plan_points(&refs);
        let truth = Se2::new(2.3, 1.7, 1.2);
        let inv = truth.inverse();
        // Inner faces only, as a robot inside sees them; drop 1 m of the long wall.
        let map: Vec<[f64; 2]> = plan
            .iter()
            .filter(|p| p[0] > 0.03 && p[0] < 5.97 && p[1] > 0.03 && p[1] < 4.47 && !(p[1] < 0.1 && p[0] > 2.0 && p[0] < 3.0))
            // A point every 10 cm, as a thinned scan (keeps the test quick).
            .step_by(5)
            .map(|p| inv.apply(*p))
            .collect();
        let r = register(&map, &plan, [2.6, 2.0]).expect("registered");
        assert!(r.map_to_site.dist(&truth) < 0.02, "{:?}", r.map_to_site);
        assert!(crate::geom::wrap(r.map_to_site.th - truth.th).abs() < 0.5f64.to_radians());
    }
}
