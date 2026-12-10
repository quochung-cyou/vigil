//! 2D LiDAR SLAM front end and back end.
//!
//! - Tracking: every scan is matched (matcher.rs) against a likelihood field
//!   of the most recent keyframes, starting from the wheel-odometry
//!   prediction. A scan that matches poorly falls back to odometry for that
//!   step and is counted.
//! - Keyframes: one every 0.25 m or 45° of turn [D: 4 per metre keeps
//!   neighbouring keyframes overlapping by most of their points; the
//!   scanner sees all round, so turning on the spot adds little new and
//!   each keyframe grows the graph the closures re-optimise].
//! - Loop closure: each new keyframe is matched against the neighbourhood
//!   of older keyframes (at least `loop_min_gap` keyframes back) within
//!   `loop_radius_m`, over a wider window. An accepted match adds a
//!   Huber-weighted edge and the graph (graph.rs) is re-optimised; the map
//!   is then rebuilt from every stored scan at its corrected pose.
//! - De-skew: the C1 turns once per 0.1 s while the base moves. Each scan's
//!   rays are placed from the base pose at their own instant, along the
//!   odometry since the previous scan (`LaserScan::deskewed_rays`), both for
//!   matching and for the map, and again when the map is rebuilt.
//!
//! The map frame is the robot's pose when mapping starts (on its dock).

use crate::geom::{wrap, Se2};
use crate::graph::{info_of, optimise, Edge};
use crate::matcher::{match_scan, LikelihoodField, Window};
use crate::occupancy::Occupancy;
use crate::scan::LaserScan;

#[derive(Clone, Debug)]
pub struct SlamConfig {
    pub keyframe_dist_m: f64,
    pub keyframe_angle_rad: f64,
    /// Keyframes in the tracking reference.
    pub local_keyframes: usize,
    /// Minimum spacing of matched points, metres.
    pub point_spacing_m: f64,
    pub track_window: Window,
    /// A tracked scan below this quality falls back to odometry [D].
    pub track_min_quality: f64,
    pub loop_radius_m: f64,
    pub loop_min_gap: usize,
    pub loop_window: Window,
    /// Acceptance of a loop closure [D, tuned on the authored night
    /// apartment only; the wing apartments are scored with it unchanged].
    pub loop_min_quality: f64,
    pub loop_min_inliers: f64,
    /// Path driven between accepted closures, metres [D: closures while the
    /// robot turns on one spot add nothing; each costs a full re-optimisation].
    pub loop_min_travel_m: f64,
    /// The live map is rebuilt after closures at most this often, from every
    /// `rebuild_stride`-th scan (10 Hz scans: every 4th = 2.5 Hz) [D].
    pub rebuild_every_s: f64,
    pub rebuild_stride: usize,
    /// Map cell size and extent around the start, metres.
    pub map_res_m: f64,
    pub map_half_extent_m: f64,
    /// Information ceiling for an edge: σ no smaller than 1 cm, 0.3° [D].
    pub min_sigma_xy_m: f64,
    pub min_sigma_th_rad: f64,
}

impl Default for SlamConfig {
    fn default() -> Self {
        SlamConfig {
            keyframe_dist_m: 0.25,
            keyframe_angle_rad: 45f64.to_radians(),
            local_keyframes: 20,
            point_spacing_m: 0.04,
            track_window: Window {
                xy_m: 0.10,
                th_rad: 5f64.to_radians(),
            },
            track_min_quality: 0.35,
            loop_radius_m: 2.0,
            loop_min_gap: 30,
            loop_window: Window {
                xy_m: 0.35,
                th_rad: 12f64.to_radians(),
            },
            loop_min_quality: 0.55,
            loop_min_inliers: 0.60,
            loop_min_travel_m: 1.0,
            rebuild_every_s: 5.0,
            rebuild_stride: 4,
            map_res_m: 0.04,
            map_half_extent_m: 16.0,
            min_sigma_xy_m: 0.01,
            min_sigma_th_rad: 0.3f64.to_radians(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Keyframe {
    pub pose: Se2,
    pub t: f64,
    /// Thinned scan points, robot frame.
    pub points: Vec<[f64; 2]>,
}

/// A scan kept for rebuilding the map: its pose relative to a keyframe.
#[derive(Clone, Debug)]
pub struct StoredScan {
    pub kf: usize,
    pub rel: Se2,
    pub t: f64,
    pub scan: LaserScan,
    /// The base pose at the start of this scan's revolution in the frame of
    /// its end (odometry), so the rebuilt map de-skews it the same way.
    pub start_in_end: Se2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopClosure {
    pub from_kf: usize,
    pub to_kf: usize,
    pub t: f64,
    pub quality: f64,
    /// How far the closure moved the newest keyframe, metres.
    pub correction_m: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlamStats {
    pub scans: usize,
    pub odometry_fallbacks: usize,
    pub loop_tries: usize,
}

pub struct Slam {
    pub cfg: SlamConfig,
    pub keyframes: Vec<Keyframe>,
    pub edges: Vec<Edge>,
    pub scans: Vec<StoredScan>,
    pub loops: Vec<LoopClosure>,
    pub stats: SlamStats,
    /// Current pose estimate (map frame).
    pub pose: Se2,
    pub occupancy: Occupancy,
    last_odom: Option<Se2>,
    local: Option<LikelihoodField>,
    travel_since_loop_m: f64,
    map_stale: bool,
    last_rebuild_t: f64,
}

impl Slam {
    pub fn new(cfg: SlamConfig) -> Self {
        let e = cfg.map_half_extent_m;
        let occupancy = Occupancy::new([-e, -e], [e, e], cfg.map_res_m);
        Slam {
            cfg,
            keyframes: Vec::new(),
            edges: Vec::new(),
            scans: Vec::new(),
            loops: Vec::new(),
            stats: SlamStats::default(),
            pose: Se2::IDENTITY,
            occupancy,
            last_odom: None,
            local: None,
            travel_since_loop_m: 0.0,
            map_stale: false,
            last_rebuild_t: f64::NEG_INFINITY,
        }
    }

    /// Pose now, given the odometry pose now (between scans).
    pub fn predict(&self, odom: Se2) -> Se2 {
        match self.last_odom {
            Some(o) => self.pose.compose(&o.between(&odom)),
            None => self.pose,
        }
    }

    fn edge_info(&self, cov: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
        let mut c = *cov;
        let (sxy, sth) = (self.cfg.min_sigma_xy_m.powi(2), self.cfg.min_sigma_th_rad.powi(2));
        c[0][0] = c[0][0].max(sxy);
        c[1][1] = c[1][1].max(sxy);
        c[2][2] = c[2][2].max(sth);
        info_of(&c).unwrap_or([[1.0 / sxy, 0.0, 0.0], [0.0, 1.0 / sxy, 0.0], [0.0, 0.0, 1.0 / sth]])
    }

    fn rebuild_local(&mut self) {
        let n = self.keyframes.len();
        let from = n.saturating_sub(self.cfg.local_keyframes);
        let pts: Vec<[f64; 2]> = self.keyframes[from..]
            .iter()
            .flat_map(|k| k.points.iter().map(move |p| k.pose.apply(*p)))
            .collect();
        self.local = Some(LikelihoodField::build(&pts, 0.6));
    }

    fn integrate(&mut self, pose: Se2, scan: &LaserScan, start_in_end: Se2, t: f64) {
        integrate_scan(&mut self.occupancy, pose, scan, start_in_end, t);
    }

    /// One scan with the odometry pose at the same instant (the end of its
    /// revolution; scans arrive once per revolution). Returns the pose estimate.
    pub fn process(&mut self, t: f64, odom: Se2, scan: &LaserScan) -> Se2 {
        self.stats.scans += 1;
        // The motion over this revolution: odometry since the previous scan
        // (none before the first: the robot starts still on its dock).
        let start_in_end = self.last_odom.map_or(Se2::IDENTITY, |o| odom.between(&o));
        let pts = crate::scan::thin(scan.deskewed_points(start_in_end, crate::scan::c1_ray_fraction), self.cfg.point_spacing_m);
        if self.keyframes.is_empty() {
            self.last_odom = Some(odom);
            self.pose = Se2::IDENTITY;
            self.keyframes.push(Keyframe {
                pose: self.pose,
                t,
                points: pts,
            });
            self.scans.push(StoredScan {
                kf: 0,
                rel: Se2::IDENTITY,
                t,
                scan: scan.clone(),
                start_in_end,
            });
            self.integrate(self.pose, scan, start_in_end, t);
            self.rebuild_local();
            return self.pose;
        }
        let pred = self.predict(odom);
        self.last_odom = Some(odom);
        let matched = self
            .local
            .as_ref()
            .and_then(|f| match_scan(f, &pts, pred, self.cfg.track_window))
            .filter(|m| m.quality >= self.cfg.track_min_quality);
        let (pose, cov) = match matched {
            Some(m) => (m.pose, m.cov),
            None => {
                self.stats.odometry_fallbacks += 1;
                // Odometry only: about 2 % of the step in position, 1° (wheel slip) [D].
                let step = self.pose.dist(&pred).max(0.01);
                (pred, [[(0.02 * step).powi(2), 0.0, 0.0], [0.0, (0.02 * step).powi(2), 0.0], [0.0, 0.0, 1f64.to_radians().powi(2)]])
            }
        };
        self.pose = pose;
        let last = self.keyframes.len() - 1;
        let kf_pose = self.keyframes[last].pose;
        self.scans.push(StoredScan {
            kf: last,
            rel: kf_pose.between(&pose),
            t,
            scan: scan.clone(),
            start_in_end,
        });
        self.integrate(pose, scan, start_in_end, t);
        let moved = kf_pose.dist(&pose);
        let turned = wrap(pose.th - kf_pose.th).abs();
        if moved >= self.cfg.keyframe_dist_m || turned >= self.cfg.keyframe_angle_rad {
            let k = self.keyframes.len();
            let info = self.edge_info(&cov);
            self.edges.push(Edge {
                i: last,
                j: k,
                z: kf_pose.between(&pose),
                info,
                huber: None,
            });
            self.keyframes.push(Keyframe { pose, t, points: pts });
            // This scan now belongs to the new keyframe.
            let s = self.scans.last_mut().expect("just pushed");
            s.kf = k;
            s.rel = Se2::IDENTITY;
            self.travel_since_loop_m += moved;
            if self.travel_since_loop_m >= self.cfg.loop_min_travel_m && self.try_loop_closure(k, t) {
                self.travel_since_loop_m = 0.0;
                self.map_stale = true;
            }
            // A closure moves earlier scans; the live map follows at most every
            // `rebuild_every_s` from every `rebuild_stride`-th scan (the final
            // map uses every scan).
            if self.map_stale && t - self.last_rebuild_t >= self.cfg.rebuild_every_s {
                self.rebuild_occupancy_stride(self.cfg.rebuild_stride);
                self.last_rebuild_t = t;
                self.map_stale = false;
            }
            self.rebuild_local();
        }
        self.pose
    }

    fn try_loop_closure(&mut self, k: usize, t: f64) -> bool {
        let here = self.keyframes[k].pose;
        let mut cands: Vec<(f64, usize)> = (0..k.saturating_sub(self.cfg.loop_min_gap))
            .map(|j| (self.keyframes[j].pose.dist(&here), j))
            .filter(|(d, _)| *d < self.cfg.loop_radius_m)
            .collect();
        cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        for &(_, j) in cands.iter().take(2) {
            self.stats.loop_tries += 1;
            let lo = j.saturating_sub(5);
            let hi = (j + 6).min(k.saturating_sub(self.cfg.loop_min_gap));
            let pts: Vec<[f64; 2]> = self.keyframes[lo..hi.max(lo + 1)]
                .iter()
                .flat_map(|kf| kf.points.iter().map(move |p| kf.pose.apply(*p)))
                .collect();
            let field = LikelihoodField::build(&pts, 0.8);
            let Some(m) = match_scan(&field, &self.keyframes[k].points, here, self.cfg.loop_window) else {
                continue;
            };
            if m.quality < self.cfg.loop_min_quality || m.inlier_share < self.cfg.loop_min_inliers {
                continue;
            }
            let info = self.edge_info(&m.cov);
            self.edges.push(Edge {
                i: j,
                j: k,
                z: self.keyframes[j].pose.between(&m.pose),
                info,
                huber: Some(2.0),
            });
            let mut nodes: Vec<Se2> = self.keyframes.iter().map(|kf| kf.pose).collect();
            optimise(&mut nodes, &self.edges, 6);
            let correction = nodes[k].dist(&here);
            for (kf, n) in self.keyframes.iter_mut().zip(nodes) {
                kf.pose = n;
            }
            self.pose = self.keyframes[k].pose;
            self.loops.push(LoopClosure {
                from_kf: k,
                to_kf: j,
                t,
                quality: m.quality,
                correction_m: correction,
            });
            return true;
        }
        false
    }

    /// Final optimisation over every edge.
    pub fn finish(&mut self) {
        let mut nodes: Vec<Se2> = self.keyframes.iter().map(|kf| kf.pose).collect();
        optimise(&mut nodes, &self.edges, 30);
        for (kf, n) in self.keyframes.iter_mut().zip(nodes) {
            kf.pose = n;
        }
        self.rebuild_occupancy();
    }

    /// Pose of a stored scan at the current keyframe estimates.
    pub fn scan_pose(&self, s: &StoredScan) -> Se2 {
        self.keyframes[s.kf].pose.compose(&s.rel)
    }

    /// Rebuild the map from every stored scan at its corrected pose.
    pub fn rebuild_occupancy(&mut self) {
        self.rebuild_occupancy_stride(1);
    }

    /// Rebuild the map from every `stride`-th stored scan.
    pub fn rebuild_occupancy_stride(&mut self, stride: usize) {
        let e = self.cfg.map_half_extent_m;
        let mut occ = Occupancy::new([-e, -e], [e, e], self.cfg.map_res_m);
        for s in self.scans.iter().step_by(stride.max(1)) {
            integrate_scan(&mut occ, self.scan_pose(s), &s.scan, s.start_in_end, s.t);
        }
        self.occupancy = occ;
    }

    /// Estimated trajectory: every stored scan's (t, pose).
    pub fn trajectory(&self) -> Vec<(f64, Se2)> {
        self.scans.iter().map(|s| (s.t, self.scan_pose(s))).collect()
    }
}

/// A scan's rays into the occupancy grid with the base at `pose` (the end of
/// its revolution), each from where the scanner was when it measured it.
fn integrate_scan(occ: &mut Occupancy, pose: Se2, scan: &LaserScan, start_in_end: Se2, t: f64) {
    for (o, p) in scan.deskewed_rays(start_in_end, crate::scan::c1_ray_fraction) {
        occ.integrate_ray(pose.apply(o), pose.apply(p), t as f32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::occupancy::Cell;
    use crate::testing::{box_scan_moving, wall_distance};

    /// The box mapped while the robot turns on the spot and creeps forward
    /// (1.2 rad/s and 0.2 m/s: 0.12 rad and 2 cm per revolution), exact
    /// odometry, each scan cast ray by ray through the motion. De-skewed,
    /// the poses stay on the truth, every keyframe point lies on a wall and
    /// the rebuilt map's occupied cells sit on the walls; the same scan read
    /// as if instantaneous is smeared well off them.
    #[test]
    fn a_room_mapped_while_turning_is_sharp() {
        let mount = [0.135, 0.0];
        let start = Se2::new(1.6, 1.3, 0.4);
        let mut slam = Slam::new(SlamConfig::default());
        let (mut prev, mut truth) = (start, Vec::new());
        let mut last_scan = None;
        for k in 0..30 {
            let now = if k == 0 { start } else { prev.compose(&Se2::new(0.02, 0.0, 0.12)) };
            let scan = box_scan_moving(prev, now, mount);
            // The map frame is the start pose; odometry is exact.
            let odom = start.between(&now);
            slam.process(k as f64 * 0.1, odom, &scan);
            truth.push(odom);
            last_scan = Some((scan, odom));
            prev = now;
        }
        slam.finish();
        let err: Vec<(f64, f64)> = slam.trajectory().iter().zip(&truth).map(|((_, p), q)| (p.dist(q), wrap(p.th - q.th).to_degrees())).collect();
        // Tracking on 4 cm-thinned keyframe points scatters a few tenths of a
        // degree either way; a skew left in would bias every scan the way the
        // base turns, by about half a revolution's turn (0.06 rad, 3.4°).
        let worst_m = err.iter().map(|e| e.0).fold(0.0, f64::max);
        let worst_deg = err.iter().map(|e| e.1.abs()).fold(0.0, f64::max);
        let bias_deg = err.iter().map(|e| e.1).sum::<f64>() / err.len() as f64;
        assert!(
            worst_m < 0.015 && worst_deg < 0.6 && bias_deg.abs() < 0.1,
            "worst {worst_m} m, {worst_deg}°, bias {bias_deg}°; heading errors °: {:?}",
            err.iter().map(|e| (e.1 * 100.0).round() / 100.0).collect::<Vec<_>>()
        );
        let off_wall = |map: [f64; 2]| wall_distance(start.apply(map));
        let worst_point = slam
            .keyframes
            .iter()
            .flat_map(|kf| kf.points.iter().map(move |p| off_wall(kf.pose.apply(*p))))
            .fold(0.0, f64::max);
        assert!(worst_point < 0.015, "keyframe point {worst_point} m off the wall");
        let occ = &slam.occupancy;
        let occupied: Vec<[f64; 2]> = (0..occ.h)
            .flat_map(|y| (0..occ.w).map(move |x| (x, y)))
            .filter(|&c| occ.state(c) == Cell::Occupied)
            .map(|c| occ.centre_of(c))
            .collect();
        // The 14 m perimeter is ~350 cells at 4 cm; a cell on a diagonal wall
        // has its centre within res·√2/2 of it.
        let worst_cell = occupied.iter().map(|&c| off_wall(c)).fold(0.0, f64::max);
        assert!(occupied.len() > 250 && worst_cell < 0.75 * occ.res + 0.01, "{} occupied, worst {worst_cell} m off", occupied.len());
        // The last revolution read as if instantaneous at its end pose.
        let (scan, odom) = last_scan.expect("scanned");
        let raw = scan.points().iter().map(|p| off_wall(odom.apply(*p))).fold(0.0, f64::max);
        assert!(raw > 0.05, "raw points only {raw} m off: the test would not see skew");
    }
}
