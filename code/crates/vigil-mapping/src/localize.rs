//! Where the robot is during operation: wheel odometry predicts, each
//! LiDAR scan corrects by correlative matching (matcher.rs) against the
//! robot's provisioned map. Runs in the robot node; the mission drives on
//! this estimate, never on the simulator's pose.
//!
//! - Start: the dock pose the robot was provisioned with (it boots docked).
//! - De-skew: the C1 turns once per 0.1 s while the base moves; each ray is
//!   placed from the base pose at its own instant, interpolated along the
//!   odometry over the revolution (`correct_moving`).
//! - Tracking window ±12 cm, ±6° around the odometry prediction [D: 10 Hz
//!   scans at ≤ 1 m/s move the base ≤ 10 cm between scans].
//! - A scan matching worse than `min_quality` (people around the robot, a
//!   moved table) keeps the odometry prediction for that scan.
//! - After `lost_after` such scans in a row the robot widens the search
//!   (±0.5 m, ±25°) once to re-acquire, and counts a relocalisation.

use crate::geom::Se2;
use crate::matcher::{match_scan, LikelihoodField, Window};
use crate::scan::LaserScan;

#[derive(Clone, Debug)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct LocalizerConfig {
    pub window: Window,
    pub wide: Window,
    pub min_quality: f64,
    pub lost_after: usize,
    pub point_spacing_m: f64,
    /// After the match, refine once more on the inliers only
    /// (`matcher::inliers`): returns the map does not explain stop pulling.
    pub refine_on_inliers: bool,
}

impl Default for LocalizerConfig {
    fn default() -> Self {
        LocalizerConfig {
            window: Window {
                xy_m: 0.12,
                th_rad: 6f64.to_radians(),
            },
            wide: Window {
                xy_m: 0.5,
                th_rad: 25f64.to_radians(),
            },
            min_quality: 0.35,
            lost_after: 10,
            point_spacing_m: 0.04,
            refine_on_inliers: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct LocalizerStats {
    pub scans: usize,
    pub matched: usize,
    pub odometry_only: usize,
    pub relocalisations: usize,
}

#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Localizer {
    pub cfg: LocalizerConfig,
    field: LikelihoodField,
    pose: Se2,
    last_odom: Option<Se2>,
    misses: usize,
    pub last_quality: f64,
    pub stats: LocalizerStats,
}

impl Localizer {
    /// On a map given as the world points of its occupied surfaces.
    pub fn new(map_points: &[[f64; 2]], start: Se2, cfg: LocalizerConfig) -> Self {
        Localizer {
            cfg,
            field: LikelihoodField::build(map_points, 0.6),
            pose: start,
            last_odom: None,
            misses: 0,
            last_quality: 0.0,
            stats: LocalizerStats::default(),
        }
    }

    /// On a map's localisation surfaces (`vigil_contract::MapSurfaces`,
    /// provisioned into the frame the robot drives in): the reference the
    /// robot localises against. No surfaces, no localiser.
    pub fn on_surfaces(points: &[[f32; 2]], start: Se2, cfg: LocalizerConfig) -> Result<Self, String> {
        if points.is_empty() {
            return Err("the map has no localisation surfaces (written before they existed): map the apartment again".into());
        }
        let pts: Vec<[f64; 2]> = points.iter().map(|p| [p[0] as f64, p[1] as f64]).collect();
        Ok(Localizer::new(&pts, start, cfg))
    }

    /// On an occupancy grid (occupied cells as surface points). About 1 cm
    /// off almost everywhere (the cells put surfaces 0–4 cm from where they
    /// are; surfaces.rs). The robot node still uses it until it is
    /// configured with the provisioned surfaces (`on_surfaces`).
    pub fn on_grid(grid: &vigil_nav::Grid, start: Se2, cfg: LocalizerConfig) -> Self {
        let mut pts = Vec::new();
        for y in 0..grid.h {
            for x in 0..grid.w {
                if grid.occupied((x, y)) {
                    // Only cells on a surface (a free 4-neighbour): wall interiors
                    // would pull points into the wall.
                    let edge = [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dy)| {
                        let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                        nx >= 0 && ny >= 0 && (nx as usize) < grid.w && (ny as usize) < grid.h && !grid.occupied((nx as usize, ny as usize))
                    });
                    if edge {
                        let c = grid.centre_of((x, y));
                        pts.push([c[0] as f64, c[1] as f64]);
                    }
                }
            }
        }
        Localizer::new(&pts, start, cfg)
    }

    pub fn pose(&self) -> Se2 {
        self.pose
    }

    /// Advance by odometry (the integrated wheel-odometry pose now).
    pub fn predict(&mut self, odom: Se2) {
        if let Some(o) = self.last_odom {
            self.pose = self.pose.compose(&o.between(&odom));
        }
        self.last_odom = Some(odom);
    }

    /// Correct with a scan taken now (after `predict` with the odometry of
    /// the same instant).
    pub fn correct(&mut self, scan: &LaserScan) -> Se2 {
        let pts = scan.thinned_points(self.cfg.point_spacing_m);
        self.correct_points(&pts)
    }

    /// As `correct`, for a scan taken while the base moved: its points are
    /// de-skewed first (`LaserScan::deskewed_points`), with the base pose at
    /// the start of the revolution in the frame of its end (`start_in_end`,
    /// from odometry) and the driver's ray timing (`ray_fraction`).
    pub fn correct_moving(&mut self, scan: &LaserScan, start_in_end: Se2, ray_fraction: impl Fn(usize, usize) -> f64) -> Se2 {
        let pts = crate::scan::thin(scan.deskewed_points(start_in_end, ray_fraction), self.cfg.point_spacing_m);
        self.correct_points(&pts)
    }

    /// Match points (robot frame, at the current predicted pose) to the map.
    fn correct_points(&mut self, pts: &[[f64; 2]]) -> Se2 {
        self.stats.scans += 1;
        let window = if self.misses >= self.cfg.lost_after { self.cfg.wide } else { self.cfg.window };
        match match_scan(&self.field, pts, self.pose, window).filter(|m| m.quality >= self.cfg.min_quality) {
            Some(m) => {
                if self.misses >= self.cfg.lost_after {
                    self.stats.relocalisations += 1;
                }
                self.misses = 0;
                self.pose = m.pose;
                if self.cfg.refine_on_inliers {
                    let inl = crate::matcher::inliers(&self.field, pts, &m.pose);
                    // Only with most of the scan explained: otherwise the gate
                    // would hand the pose to a few points.
                    if inl.len() * 2 >= pts.len() {
                        self.pose = crate::matcher::refine(&self.field, &inl, m.pose, 8);
                    }
                }
                self.last_quality = m.quality;
                self.stats.matched += 1;
            }
            None => {
                self.misses += 1;
                self.stats.odometry_only += 1;
                self.last_quality = 0.0;
            }
        }
        self.pose
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{box_scan, box_scan_moving, box_wall};

    /// The C1 sits 0.135 m ahead of the base centre (vigil-hw lidar_x): a scan
    /// that says so matches at the true pose; one that claims the centre
    /// puts every point 0.135 m short and the estimate off by that much.
    #[test]
    fn the_scan_origin_is_where_the_scanner_is() {
        let wall = box_wall();
        let mount = [0.135, 0.0];
        let truth = Se2::new(1.6, 1.3, 0.4);
        let mut right = Localizer::new(&wall, truth, LocalizerConfig::default());
        right.correct(&box_scan(truth, mount, mount));
        assert!(right.stats.matched == 1 && right.pose().dist(&truth) < 0.01, "{:?}", right.pose());
        // Claiming the centre: from the true pose it no longer matches there…
        let mut wrong = Localizer::new(&wall, truth, LocalizerConfig::default());
        wrong.correct(&box_scan(truth, mount, [0.0, 0.0]));
        assert!(wrong.stats.matched == 0 || wrong.pose().dist(&truth) > 0.05, "{:?}", wrong.pose());
        // …and it does match 0.135 m ahead of the truth, along the heading.
        let ahead = truth.compose(&Se2::new(0.135, 0.0, 0.0));
        let mut biased = Localizer::new(&wall, ahead, LocalizerConfig::default());
        biased.correct(&box_scan(truth, mount, [0.0, 0.0]));
        assert!(biased.stats.matched == 1 && biased.pose().dist(&ahead) < 0.01, "{:?}", biased.pose());
    }

    /// Turning at 1.2 rad/s while the scanner sweeps (0.12 rad over one 0.1 s
    /// revolution): matching the raw scan at its end pose is off by the
    /// skew; de-skewed with the motion over the scan it lands on the truth.
    #[test]
    fn a_scan_taken_while_turning_is_deskewed_by_the_motion_over_it() {
        let wall = box_wall();
        let mount = [0.135, 0.0];
        let from = Se2::new(1.6, 1.3, 0.4);
        let to = from.compose(&Se2::new(0.03, 0.0, 0.12));
        let scan = box_scan_moving(from, to, mount);
        let mut raw = Localizer::new(&wall, to, LocalizerConfig::default());
        raw.correct(&scan);
        let raw_heading = crate::geom::wrap(raw.pose().th - to.th).abs();
        let mut fixed = Localizer::new(&wall, to, LocalizerConfig::default());
        fixed.correct_moving(&scan, to.between(&from), crate::scan::c1_ray_fraction);
        let fixed_heading = crate::geom::wrap(fixed.pose().th - to.th).abs();
        assert!(fixed.stats.matched == 1 && fixed.pose().dist(&to) < 0.01 && fixed_heading < 0.3f64.to_radians(), "{:?}", fixed.pose());
        assert!(raw.stats.matched == 0 || raw_heading > 2.0 * fixed_heading + 0.5f64.to_radians(), "raw {raw_heading} fixed {fixed_heading}");
    }

    /// A box room; the robot drives with biased odometry; scans keep the
    /// estimate on the truth.
    #[test]
    fn scans_cancel_odometry_drift() {
        let wall = box_wall();
        // Scans from the base centre (the scanner offset is its own test).
        let scan_at = |p: Se2| box_scan(p, [0.0, 0.0], [0.0, 0.0]);
        let start = Se2::new(1.0, 1.0, 0.3);
        let mut loc = Localizer::new(&wall, start, LocalizerConfig::default());
        let mut truth = start;
        let mut odom = Se2::IDENTITY;
        for _ in 0..100 {
            let step = Se2::new(0.02, 0.0, 0.01);
            truth = truth.compose(&step);
            // Odometry over-reads distance by 3 % and turn by 10 %.
            odom = odom.compose(&Se2::new(0.0206, 0.0, 0.011));
            loc.predict(odom);
            loc.correct(&scan_at(truth));
        }
        assert!(loc.pose().dist(&truth) < 0.01, "{:?} vs {:?}", loc.pose(), truth);
        assert_eq!(loc.stats.odometry_only, 0);
    }
}
