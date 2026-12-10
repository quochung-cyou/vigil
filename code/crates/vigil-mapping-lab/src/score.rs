//! Scores of an onboarding map against the authored ground truth.
//!
//! Everything is compared in the world frame, with the robot's map placed
//! by the dock's known pose (how the map frame is defined), not by fitting
//! the map to the truth, so SLAM drift shows up in every number.
//!
//! - Trajectory: absolute trajectory error (RMSE and max of position, RMSE
//!   of heading) of the final SLAM estimate, of the robot's own estimate at
//!   the time, and of wheel odometry alone, at every LiDAR scan.
//! - Occupancy at the LiDAR plane, on the truth raster (4 cm):
//!   - free IoU: cells the map calls free vs the apartment's true free floor;
//!   - occupied IoU: cells the map calls occupied vs the true obstacle
//!     surface (obstacle cells next to true free floor, what a LiDAR can hit);
//!   - occupied precision / surface recall within one cell (4 cm).

use crate::run::MappingRun;
use crate::site::{Site, TRUTH_RES_M};
use serde::{Deserialize, Serialize};
use vigil_mapping::{Cell, Occupancy, Se2};
use vigil_nav::Grid;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrajectoryError {
    pub rmse_m: f64,
    pub max_m: f64,
    pub heading_rmse_deg: f64,
    pub final_m: f64,
}

pub fn trajectory_error(est: &[(f64, Se2)], truth: &[(f64, Se2)]) -> TrajectoryError {
    let n = est.len().min(truth.len()).max(1);
    let (mut se, mut mx, mut sh) = (0.0, 0.0f64, 0.0);
    for k in 0..est.len().min(truth.len()) {
        let d = est[k].1.dist(&truth[k].1);
        se += d * d;
        mx = mx.max(d);
        sh += vigil_mapping::geom::wrap(est[k].1.th - truth[k].1.th).powi(2);
    }
    let last = est.len().min(truth.len()).saturating_sub(1);
    TrajectoryError {
        rmse_m: (se / n as f64).sqrt(),
        max_m: mx,
        heading_rmse_deg: (sh / n as f64).sqrt().to_degrees(),
        final_m: est.get(last).zip(truth.get(last)).map(|(a, b)| a.1.dist(&b.1)).unwrap_or(0.0),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OccupancyScore {
    pub free_iou: f64,
    pub occupied_iou: f64,
    pub occupied_precision_1cell: f64,
    pub surface_recall_1cell: f64,
    /// Share of the true free floor the map knows as free.
    pub floor_coverage: f64,
    pub true_free_m2: f64,
    pub mapped_free_m2: f64,
}

pub fn point_in_polygon(poly: &[[f32; 2]], p: [f32; 2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if p[0] < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// The truth at the LiDAR plane over the apartment: (grid of obstacles,
/// interior mask) on the same cells.
pub struct Truth {
    pub obstacles: Grid,
    pub interior: Vec<bool>,
}

impl Truth {
    pub fn of(site: &Site) -> Truth {
        let full = site.obstacle_grid(TRUTH_RES_M);
        let (lo, hi) = site.bounds(0.3);
        let mut g = Grid::new(lo, hi, TRUTH_RES_M);
        let rooms = site.rooms();
        let mut interior = vec![false; g.w * g.h];
        for y in 0..g.h {
            for x in 0..g.w {
                let p = g.centre_of((x, y));
                g.set((x, y), !full.free_at(p));
                interior[y * g.w + x] = rooms.iter().any(|r| point_in_polygon(&r.polygon, p));
            }
        }
        Truth { obstacles: g, interior }
    }

    pub fn free(&self, x: usize, y: usize) -> bool {
        self.interior[y * self.obstacles.w + x] && !self.obstacles.occupied((x, y))
    }

    /// Obstacle cell with a 4-neighbour of true free floor.
    pub fn surface(&self, x: usize, y: usize) -> bool {
        if !self.obstacles.occupied((x, y)) {
            return false;
        }
        [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dy)| {
            let (nx, ny) = (x as i64 + dx, y as i64 + dy);
            nx >= 0 && ny >= 0 && (nx as usize) < self.obstacles.w && (ny as usize) < self.obstacles.h && self.free(nx as usize, ny as usize)
        })
    }
}

/// State of the map at a world point (map placed by the dock pose).
pub fn map_state(occ: &Occupancy, dock: &Se2, p: [f32; 2]) -> Cell {
    let m = dock.inverse().apply([p[0] as f64, p[1] as f64]);
    occ.cell_of(m).map(|c| occ.state(c)).unwrap_or(Cell::Unknown)
}

pub fn occupancy_score(occ: &Occupancy, site: &Site) -> OccupancyScore {
    let truth = Truth::of(site);
    let g = &truth.obstacles;
    let (w, h) = (g.w, g.h);
    let mut state = vec![Cell::Unknown; w * h];
    for y in 0..h {
        for x in 0..w {
            state[y * w + x] = map_state(occ, &site.dock, g.centre_of((x, y)));
        }
    }
    let near = |x: usize, y: usize, f: &dyn Fn(usize, usize) -> bool| -> bool {
        for dy in -1i64..=1 {
            for dx in -1i64..=1 {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h && f(nx as usize, ny as usize) {
                    return true;
                }
            }
        }
        false
    };
    let (mut fi, mut fu, mut oi, mut ou) = (0usize, 0usize, 0usize, 0usize);
    let (mut occ_n, mut occ_ok, mut surf_n, mut surf_ok, mut tf, mut mf, mut cov) = (0, 0, 0, 0, 0, 0, 0);
    for y in 0..h {
        for x in 0..w {
            let s = state[y * w + x];
            let tfree = truth.free(x, y);
            let tsurf = truth.surface(x, y);
            let mfree = s == Cell::Free;
            let mocc = s == Cell::Occupied;
            if tfree && mfree {
                fi += 1;
            }
            if tfree || mfree {
                fu += 1;
            }
            if tsurf && mocc {
                oi += 1;
            }
            if tsurf || mocc {
                ou += 1;
            }
            if tfree {
                tf += 1;
                if mfree {
                    cov += 1;
                }
            }
            if mfree {
                mf += 1;
            }
            if mocc {
                occ_n += 1;
                if near(x, y, &|a, b| g.occupied((a, b))) {
                    occ_ok += 1;
                }
            }
            if tsurf {
                surf_n += 1;
                if near(x, y, &|a, b| state[b * w + a] == Cell::Occupied) {
                    surf_ok += 1;
                }
            }
        }
    }
    let r = |a: usize, b: usize| if b == 0 { 0.0 } else { a as f64 / b as f64 };
    let cell_m2 = (TRUTH_RES_M as f64).powi(2);
    OccupancyScore {
        free_iou: r(fi, fu),
        occupied_iou: r(oi, ou),
        occupied_precision_1cell: r(occ_ok, occ_n),
        surface_recall_1cell: r(surf_ok, surf_n),
        floor_coverage: r(cov, tf),
        true_free_m2: tf as f64 * cell_m2,
        mapped_free_m2: mf as f64 * cell_m2,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunScore {
    pub site: String,
    pub seed: u64,
    pub outcome: String,
    pub finished_on_dock: bool,
    pub duration_s: f64,
    pub distance_m: f64,
    pub goals: usize,
    pub keyframes: usize,
    pub scans: usize,
    pub odometry_fallbacks: usize,
    pub loop_closures: usize,
    pub loop_tries: usize,
    pub bump_events: usize,
    pub slam: TrajectoryError,
    pub online: TrajectoryError,
    pub odometry_only: TrajectoryError,
    pub occupancy: OccupancyScore,
}

pub fn score_run(run: &MappingRun) -> RunScore {
    let traj = run.slam.trajectory();
    RunScore {
        site: run.site.name.clone(),
        seed: run.seed,
        outcome: format!("{:?}", run.outcome),
        finished_on_dock: run.finished_on_dock,
        duration_s: run.duration_s,
        distance_m: run.distance_m,
        goals: run.goals,
        keyframes: run.slam.keyframes.len(),
        scans: run.slam.stats.scans,
        odometry_fallbacks: run.slam.stats.odometry_fallbacks,
        loop_closures: run.slam.loops.len(),
        loop_tries: run.slam.stats.loop_tries,
        bump_events: run.bump_events,
        slam: trajectory_error(&traj, &run.truth),
        online: trajectory_error(&run.online, &run.truth),
        odometry_only: trajectory_error(&run.odometry, &run.truth),
        occupancy: occupancy_score(&run.slam.occupancy, &run.site),
    }
}
