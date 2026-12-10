//! The onboarding mapping mission: frontier exploration (B. Yamauchi, "A
//! frontier-based approach for autonomous exploration", CIRA 1997) on the
//! live SLAM map, then back to the dock.
//!
//! - Frontier: a free cell next to an unknown one; clusters smaller than
//!   `min_frontier_cells` are noise at wall corners and are ignored.
//! - Goal: the nearest frontier view point by travel distance (breadth-first
//!   over the robot's free space), planned with vigil-nav's A* on the map
//!   inflated by the planning radius, with unknown cells blocked.
//! - At every goal the robot turns once on the spot, so the forward depth
//!   camera (87° wide) sweeps the room around it.
//! - A goal whose frontier survives the visit is blacklisted, so a pocket
//!   the robot cannot see into (under a bed, behind a closed door) ends the
//!   search instead of looping on it.
//! - The mission ends at the dock when no frontier is reachable, or when the
//!   time budget runs out (reported, not hidden).
//!
//! Before starting, the installer closes the apartment's entry door: the
//! robot lives inside its apartment and must not map the corridor [D].

use crate::geom::{wrap, Se2};
use crate::occupancy::{Cell, Occupancy};
use std::collections::VecDeque;
use vigil_nav::{plan, smooth, Grid, Pose2, Pursuit, PursuitConfig, VelocityCommand};

#[derive(Clone, Debug)]
pub struct ExploreConfig {
    /// Clearance from seen obstacles: base radius 0.23 m plus 7 cm for
    /// path-following error [D].
    pub planning_radius_m: f32,
    /// Clearance from unknown space: the base radius, so an obstacle not
    /// yet seen (around a corner, below the scan plane's view) cannot be
    /// touched before it is seen [D].
    pub unknown_radius_m: f32,
    pub min_frontier_cells: usize,
    /// A free cell within this distance of a frontier cell views it, metres
    /// (the LiDAR sees past the frontier from here).
    pub view_dist_m: f32,
    /// Pure-pursuit lookahead while mapping [D: tight rooms].
    pub lookahead_m: f32,
    /// Protective field: base radius, and the clearance kept around the
    /// footprint swept over the next `field_horizon_s` [D].
    pub base_radius_m: f64,
    pub field_margin_m: f64,
    pub field_horizon_s: f64,
    /// Speed allowed when the nearest return ahead is `field_slow_m` from
    /// the base: contact, if any, below HARDWARE's 0.17 m/s limit [D: 0.10].
    pub field_slow_m: f64,
    pub field_slow_speed_m_s: f64,
    /// Mapping speed [D: half the room speed limit, 3 cm per LiDAR scan].
    pub speed_m_s: f32,
    pub turn_rad_s: f32,
    /// Spin rate at a goal [D: 10.5 s per turn; at the D435's 15 fps depth
    /// rate one frame every 2.3°, far under its 87° width].
    pub spin_rad_s: f32,
    pub time_budget_s: f64,
    /// Blacklist radius around a goal whose frontier survived a visit, metres.
    pub blacklist_m: f32,
}

impl Default for ExploreConfig {
    fn default() -> Self {
        ExploreConfig {
            planning_radius_m: 0.30,
            unknown_radius_m: 0.23,
            min_frontier_cells: 6,
            view_dist_m: 0.40,
            lookahead_m: 0.20,
            base_radius_m: 0.23,
            field_margin_m: 0.04,
            field_horizon_s: 0.6,
            field_slow_m: 0.30,
            field_slow_speed_m_s: 0.10,
            speed_m_s: 0.3,
            turn_rad_s: 0.8,
            spin_rad_s: 0.6,
            time_budget_s: 1500.0,
            blacklist_m: 0.5,
        }
    }
}

/// The planning grid over the observed part of the map (plus a margin): a
/// cell is blocked within `radius_m` of a seen obstacle or within
/// `unknown_m` of unknown space. Distances by exact distance transform.
pub fn planning_grid(occ: &Occupancy, radius_m: f32, unknown_m: f32) -> Grid {
    let m = (0.6 / occ.res).ceil() as usize;
    let b = occ.observed_bounds().unwrap_or([0, 0, occ.w, occ.h]);
    let (x0, y0) = (b[0].saturating_sub(m), b[1].saturating_sub(m));
    let (x1, y1) = ((b[2] + m).min(occ.w), (b[3] + m).min(occ.h));
    let (w, h) = (x1 - x0, y1 - y0);
    let origin = [occ.origin[0] + x0 as f64 * occ.res, occ.origin[1] + y0 as f64 * occ.res];
    let mut g = Grid::new(
        [origin[0] as f32, origin[1] as f32],
        [(origin[0] + w as f64 * occ.res) as f32, (origin[1] + h as f64 * occ.res) as f32],
        occ.res as f32,
    );
    let mut occupied = vec![false; w * h];
    let mut unknown = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            match occ.state((x0 + x, y0 + y)) {
                Cell::Occupied => occupied[y * w + x] = true,
                Cell::Unknown => unknown[y * w + x] = true,
                Cell::Free => {}
            }
        }
    }
    let d_occ = crate::raster::edt_squared(&occupied, w, h);
    let d_unk = crate::raster::edt_squared(&unknown, w, h);
    let (ro, ru) = ((radius_m as f64 / occ.res).powi(2), (unknown_m as f64 / occ.res).powi(2));
    for y in 0..h.min(g.h) {
        for x in 0..w.min(g.w) {
            let i = y * w + x;
            g.set((x, y), d_occ[i] <= ro || d_unk[i] <= ru);
        }
    }
    g
}

/// Frontier cells grouped into 8-connected clusters of at least `min` cells.
pub fn frontiers(occ: &Occupancy, min: usize) -> Vec<Vec<(usize, usize)>> {
    let (w, h) = (occ.w, occ.h);
    let is_frontier = |x: usize, y: usize| -> bool {
        if occ.state((x, y)) != Cell::Free {
            return false;
        }
        [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dy)| {
            let (nx, ny) = (x as i64 + dx, y as i64 + dy);
            nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h && occ.state((nx as usize, ny as usize)) == Cell::Unknown
        })
    };
    let mut mark = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            mark[y * w + x] = is_frontier(x, y);
        }
    }
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if !mark[y * w + x] || seen[y * w + x] {
                continue;
            }
            let mut cluster = Vec::new();
            let mut q = VecDeque::from([(x, y)]);
            seen[y * w + x] = true;
            while let Some((cx, cy)) = q.pop_front() {
                cluster.push((cx, cy));
                for dy in -1i64..=1 {
                    for dx in -1i64..=1 {
                        let (nx, ny) = (cx as i64 + dx, cy as i64 + dy);
                        if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                            continue;
                        }
                        let i = ny as usize * w + nx as usize;
                        if mark[i] && !seen[i] {
                            seen[i] = true;
                            q.push_back((nx as usize, ny as usize));
                        }
                    }
                }
            }
            if cluster.len() >= min {
                out.push(cluster);
            }
        }
    }
    out
}

/// Nearest reachable view point of any frontier: breadth-first over free
/// cells of `grid` from `start`; the first cell within `view_m` of a
/// frontier point (and outside every blacklisted disc) wins.
pub fn nearest_view_point(
    grid: &Grid,
    frontier: &[[f32; 2]],
    start: [f32; 2],
    view_m: f32,
    blacklist: &[([f32; 2], f32)],
) -> Option<[f32; 2]> {
    let (w, h) = (grid.w, grid.h);
    let mut seed = vec![false; w * h];
    for p in frontier {
        if let Some((x, y)) = grid.cell_of(*p) {
            seed[y * w + x] = true;
        }
    }
    let d = crate::raster::edt_squared(&seed, w, h);
    let rv = (view_m / grid.res).powi(2) as f64;
    let near: Vec<bool> = d.iter().map(|&v| v <= rv).collect();
    let s = grid.cell_of(start)?;
    let s = if grid.occupied(s) {
        grid.cell_of(grid.nearest_free(start)?)?
    } else {
        s
    };
    let mut seen = vec![false; w * h];
    let mut q = VecDeque::from([s]);
    seen[s.1 * w + s.0] = true;
    while let Some((x, y)) = q.pop_front() {
        let p = grid.centre_of((x, y));
        let banned = blacklist.iter().any(|(b, r)| vigil_nav::geom::dist(*b, p) < *r);
        if near[y * w + x] && !banned {
            return Some(p);
        }
        for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (x as i64 + dx, y as i64 + dy);
            if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                continue;
            }
            let i = ny as usize * w + nx as usize;
            if !seen[i] && !grid.occupied((nx as usize, ny as usize)) {
                seen[i] = true;
                q.push_back((nx as usize, ny as usize));
            }
        }
    }
    None
}

enum Phase {
    /// Turning once on the spot (remaining angle, radians).
    Spin { remaining: f32 },
    Travel { pursuit: Pursuit, goal: [f32; 2], since: f64 },
    /// Reversing off a stall, then re-planning (home: back to returning).
    BackOff { until: f64, home: bool },
    ReturnHome { pursuit: Pursuit },
    AlignAtDock,
    Done,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Every reachable frontier visited; back on the dock.
    Complete,
    /// The time budget ran out first.
    TimeBudget,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MissionEvent {
    pub t: f64,
    pub what: String,
}

pub struct MappingMission {
    pub cfg: ExploreConfig,
    phase: Phase,
    last_heading: f32,
    blacklist: Vec<([f32; 2], f32)>,
    /// Goals started but not reached, with how often.
    attempts: Vec<([f32; 2], u32)>,
    pub goals: Vec<[f32; 2]>,
    pub events: Vec<MissionEvent>,
    pub outcome: Option<Outcome>,
    started: f64,
    /// Last time the pose changed while driving, and that pose.
    progress: (f64, Se2),
    pub stalls: usize,
    /// Latest LiDAR returns, robot frame.
    scan: Vec<[f64; 2]>,
    /// Commands the protective field slowed or stopped.
    pub field_stops: usize,
}

/// A goal started this many times without being reached is given up [D].
const MAX_ATTEMPTS: u32 = 3;

fn pose2(p: &Se2) -> Pose2 {
    Pose2 {
        x: p.x as f32,
        y: p.y as f32,
        yaw: p.th as f32,
    }
}

impl MappingMission {
    pub fn new(cfg: ExploreConfig, t: f64) -> Self {
        MappingMission {
            cfg,
            phase: Phase::Spin {
                remaining: 2.0 * core::f32::consts::PI,
            },
            last_heading: 0.0,
            blacklist: Vec::new(),
            attempts: Vec::new(),
            goals: Vec::new(),
            events: vec![MissionEvent {
                t,
                what: "mapping started on the dock".into(),
            }],
            outcome: None,
            started: t,
            progress: (t, Se2::IDENTITY),
            stalls: 0,
            scan: Vec::new(),
            field_stops: 0,
        }
    }

    pub fn done(&self) -> bool {
        matches!(self.phase, Phase::Done)
    }

    fn pursuit(&self, grid: &Grid, from: [f32; 2], to: [f32; 2]) -> Option<Pursuit> {
        // The robot may stand inside the inflation margin (it was planned
        // there on an older map, or turned near a wall): start from the
        // nearest free cell, which the path's first segment leads to.
        let start = grid.nearest_free(from)?;
        let goal = grid.nearest_free(to)?;
        let mut path = plan(grid, start, goal)?;
        if start != from {
            path.insert(0, from);
        }
        let path = smooth(grid, &path);
        Some(Pursuit::new(
            PursuitConfig {
                lookahead_m: self.cfg.lookahead_m,
                max_speed_m_s: self.cfg.speed_m_s,
                max_turn_rad_s: self.cfg.turn_rad_s,
                goal_tolerance_m: 0.08,
                ..PursuitConfig::default()
            },
            path,
        ))
    }

    fn grid(&self, occ: &Occupancy) -> Grid {
        planning_grid(occ, self.cfg.planning_radius_m, self.cfg.unknown_radius_m)
    }

    /// Frontier clusters and all their cells as points.
    fn frontier_points(&self, occ: &Occupancy) -> (usize, Vec<[f32; 2]>) {
        let clusters = frontiers(occ, self.cfg.min_frontier_cells);
        let pts = clusters
            .iter()
            .flatten()
            .map(|&c| {
                let p = occ.centre_of(c);
                [p[0] as f32, p[1] as f32]
            })
            .collect();
        (clusters.len(), pts)
    }

    /// Choose what to do next from the current map.
    fn next(&mut self, t: f64, occ: &Occupancy, pose: &Se2) {
        let grid = self.grid(occ);
        let here = [pose.x as f32, pose.y as f32];
        if t - self.started > self.cfg.time_budget_s {
            self.outcome = Some(Outcome::TimeBudget);
            self.events.push(MissionEvent {
                t,
                what: "time budget reached: returning to the dock".into(),
            });
            self.go_home(t, &grid, here);
            return;
        }
        let (n_clusters, fpts) = self.frontier_points(occ);
        let target = nearest_view_point(&grid, &fpts, here, self.cfg.view_dist_m, &self.blacklist);
        if let Some(goal) = target {
            let tries = match self.attempts.iter_mut().find(|(g, _)| vigil_nav::geom::dist(*g, goal) < 0.25) {
                Some((_, n)) => {
                    *n += 1;
                    *n
                }
                None => {
                    self.attempts.push((goal, 1));
                    1
                }
            };
            if tries > MAX_ATTEMPTS {
                self.events.push(MissionEvent {
                    t,
                    what: format!("goal at ({:.2}, {:.2}) not reached in {MAX_ATTEMPTS} tries: given up", goal[0], goal[1]),
                });
                self.blacklist.push((goal, self.cfg.blacklist_m));
                self.phase = Phase::Spin { remaining: 0.0 };
                return;
            }
            if let Some(p) = self.pursuit(&grid, here, goal) {
                self.events.push(MissionEvent {
                    t,
                    what: format!("goal {} at ({:.2}, {:.2}); {n_clusters} frontier clusters", self.goals.len() + 1, goal[0], goal[1]),
                });
                self.goals.push(goal);
                self.phase = Phase::Travel { pursuit: p, goal, since: t };
                return;
            }
            // Reachable by the 4-connected search but not by A* on the
            // 8-connected grid (a diagonal squeeze): give it up.
            self.blacklist.push((goal, self.cfg.blacklist_m));
            self.phase = Phase::Spin { remaining: 0.0 };
            return;
        }
        if self.outcome.is_none() {
            self.outcome = Some(Outcome::Complete);
        }
        self.events.push(MissionEvent {
            t,
            what: format!(
                "no reachable frontier left ({n_clusters} clusters, {} cells, remain out of reach; {} areas given up): returning to the dock",
                fpts.len(),
                self.blacklist.len()
            ),
        });
        self.go_home(t, &grid, here);
    }

    fn go_home(&mut self, t: f64, grid: &Grid, here: [f32; 2]) {
        let home = grid.nearest_free([0.0, 0.0]).unwrap_or([0.0, 0.0]);
        match self.pursuit(grid, here, home) {
            Some(p) => self.phase = Phase::ReturnHome { pursuit: p },
            None => {
                self.events.push(MissionEvent {
                    t,
                    what: "no path back to the dock".into(),
                });
                self.phase = Phase::Done;
            }
        }
    }

    /// The latest LiDAR returns, robot frame (the protective field's input).
    pub fn observe_scan(&mut self, points: Vec<[f64; 2]>) {
        self.scan = points;
    }

    /// Velocity command at time `t` from the current pose estimate and map,
    /// through the protective field on the latest scan.
    pub fn command(&mut self, t: f64, dt: f64, occ: &Occupancy, pose: &Se2) -> VelocityCommand {
        let raw = self.command_raw(t, dt, occ, pose);
        let safe = protect(raw, &self.scan, &self.cfg);
        if safe.v != raw.v {
            self.field_stops += 1;
        }
        safe
    }

    fn command_raw(&mut self, t: f64, dt: f64, occ: &Occupancy, pose: &Se2) -> VelocityCommand {
        let cmd = self.command_inner(t, dt, occ, pose);
        // Stall: driving is commanded but the pose has not moved for 2.5 s
        // (wheels against something the map does not show): back off, re-plan.
        let moving = matches!(self.phase, Phase::Travel { .. } | Phase::ReturnHome { .. });
        if !moving || pose.dist(&self.progress.1) > 0.04 || wrap(pose.th - self.progress.1.th).abs() > 0.15 {
            self.progress = (t, *pose);
        } else if t - self.progress.0 > 2.5 && cmd.v.abs() > 0.03 {
            self.stalls += 1;
            self.events.push(MissionEvent {
                t,
                what: format!("stalled at ({:.2}, {:.2}): backing off", pose.x, pose.y),
            });
            let home = matches!(self.phase, Phase::ReturnHome { .. });
            self.phase = Phase::BackOff { until: t + 1.2, home };
            self.progress = (t, *pose);
            return VelocityCommand { v: -0.1, omega: 0.0 };
        }
        cmd
    }

    fn command_inner(&mut self, t: f64, dt: f64, occ: &Occupancy, pose: &Se2) -> VelocityCommand {
        let p2 = pose2(pose);
        match &mut self.phase {
            Phase::BackOff { until, home } => {
                if t < *until {
                    return VelocityCommand { v: -0.1, omega: 0.0 };
                }
                if *home {
                    let grid = self.grid(occ);
                    self.go_home(t, &grid, [p2.x, p2.y]);
                } else {
                    self.phase = Phase::Spin { remaining: 0.0 };
                }
                VelocityCommand::default()
            }
            Phase::Spin { remaining } => {
                if *remaining <= 0.0 {
                    self.next(t, occ, pose);
                    return VelocityCommand::default();
                }
                let turned = wrap(pose.th - self.last_heading as f64).abs() as f32;
                self.last_heading = pose.th as f32;
                *remaining -= turned;
                VelocityCommand {
                    v: 0.0,
                    omega: self.cfg.spin_rad_s,
                }
            }
            Phase::Travel { pursuit, goal, since } => {
                let goal = *goal;
                let since = *since;
                if pursuit.reached(p2) {
                    self.attempts.retain(|(g, _)| vigil_nav::geom::dist(*g, goal) >= 0.25);
                    // Check whether the frontier we came for is still there.
                    let grid = self.grid(occ);
                    let (_, fpts) = self.frontier_points(occ);
                    if let Some(again) = nearest_view_point(&grid, &fpts, [p2.x, p2.y], self.cfg.view_dist_m, &self.blacklist) {
                        if vigil_nav::geom::dist(again, goal) < 0.25 {
                            self.blacklist.push((goal, self.cfg.blacklist_m));
                        }
                    }
                    self.last_heading = pose.th as f32;
                    self.phase = Phase::Spin {
                        remaining: 2.0 * core::f32::consts::PI,
                    };
                    return VelocityCommand::default();
                }
                // Replan every 4 s on the newer map; give up a goal after 60 s.
                if t - since > 60.0 {
                    self.blacklist.push((goal, self.cfg.blacklist_m));
                    self.phase = Phase::Spin { remaining: 0.0 };
                    return VelocityCommand::default();
                }
                if ((t - since) / 4.0).fract() < dt / 4.0 && t - since > 1.0 {
                    // The newer map may close the goal (it was a view of
                    // unknown space that turned out to be furniture) or the path.
                    let grid = self.grid(occ);
                    match (grid.free_at(goal), self.pursuit(&grid, [p2.x, p2.y], goal)) {
                        (true, Some(p)) => self.phase = Phase::Travel { pursuit: p, goal, since },
                        _ => {
                            self.phase = Phase::Spin { remaining: 0.0 };
                            return VelocityCommand::default();
                        }
                    }
                }
                match &mut self.phase {
                    Phase::Travel { pursuit, .. } => pursuit.command(p2),
                    _ => VelocityCommand::default(),
                }
            }
            Phase::ReturnHome { pursuit } => {
                if pursuit.reached(p2) {
                    self.phase = Phase::AlignAtDock;
                    return VelocityCommand::default();
                }
                pursuit.command(p2)
            }
            Phase::AlignAtDock => {
                // Face the dock heading (the map frame's +x).
                let e = wrap(-pose.th) as f32;
                if e.abs() < 2f32.to_radians() {
                    self.events.push(MissionEvent {
                        t,
                        what: "back on the dock".into(),
                    });
                    self.phase = Phase::Done;
                    return VelocityCommand::default();
                }
                VelocityCommand {
                    v: 0.0,
                    omega: (2.0 * e).clamp(-self.cfg.turn_rad_s, self.cfg.turn_rad_s),
                }
            }
            Phase::Done => VelocityCommand::default(),
        }
    }
}

/// The protective field (as on industrial mobile robots): the base's
/// footprint swept over the next `field_horizon_s` at the commanded speed
/// and turn rate, grown by `field_margin_m`, must hold no LiDAR return, or
/// the base stops (turning on the spot stays allowed: a round base sweeps
/// no new area). Near a return ahead the speed is capped, so a contact the
/// scan could not see (below its plane) stays under the contact-speed limit.
/// Returns nearer than the scan's minimum range are the robot's own shell.
pub fn protect(cmd: VelocityCommand, scan: &[[f64; 2]], cfg: &ExploreConfig) -> VelocityCommand {
    if cmd.v == 0.0 || scan.is_empty() {
        return cmd;
    }
    let (v, w) = (cmd.v as f64, cmd.omega as f64);
    let r = cfg.base_radius_m + cfg.field_margin_m;
    let steps = 12;
    let dt = cfg.field_horizon_s / steps as f64;
    let mut centres = Vec::with_capacity(steps + 1);
    let (mut x, mut y, mut th) = (0.0f64, 0.0f64, 0.0f64);
    for _ in 0..steps {
        let mid = th + 0.5 * w * dt;
        x += v * dt * mid.cos();
        y += v * dt * mid.sin();
        th += w * dt;
        centres.push([x, y]);
    }
    let blocked = scan
        .iter()
        .any(|p| centres.iter().any(|c| (p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2) < r * r));
    if blocked {
        return VelocityCommand { v: 0.0, omega: cmd.omega };
    }
    // Nearest return in the direction of travel, from the base's edge.
    let ahead = scan
        .iter()
        .filter(|p| p[0] * v.signum() > 0.0 && p[1].abs() < r)
        .map(|p| (p[0] * p[0] + p[1] * p[1]).sqrt() - cfg.base_radius_m)
        .fold(f64::INFINITY, f64::min);
    if ahead < cfg.field_slow_m && v.abs() > cfg.field_slow_speed_m_s {
        return VelocityCommand {
            v: (cfg.field_slow_speed_m_s * v.signum()) as f32,
            omega: (w * cfg.field_slow_speed_m_s / v.abs()) as f32,
        };
    }
    cmd
}

/// Every frontier cluster with its centroid, size and whether a view point
/// of it is reachable from `from` (for the mission log and debugging).
pub fn frontier_report(occ: &Occupancy, from: [f32; 2], cfg: &ExploreConfig) -> Vec<([f32; 2], usize, bool)> {
    let grid = planning_grid(occ, cfg.planning_radius_m, cfg.unknown_radius_m);
    frontiers(occ, cfg.min_frontier_cells)
        .into_iter()
        .map(|c| {
            let pts: Vec<[f32; 2]> = c
                .iter()
                .map(|&cell| {
                    let p = occ.centre_of(cell);
                    [p[0] as f32, p[1] as f32]
                })
                .collect();
            let n = pts.len() as f32;
            let m = pts.iter().fold([0.0f32; 2], |s, p| [s[0] + p[0], s[1] + p[1]]);
            let reachable = nearest_view_point(&grid, &pts, from, cfg.view_dist_m, &[]).is_some();
            ([m[0] / n, m[1] / n], c.len(), reachable)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protective_field_stops_short_of_a_wall_and_slows_near_it() {
        let cfg = ExploreConfig::default();
        let wall = |x: f64| -> Vec<[f64; 2]> { (0..40).map(|i| [x, -0.4 + i as f64 * 0.02]).collect() };
        let go = VelocityCommand { v: 0.3, omega: 0.0 };
        // 0.3 m/s for 0.6 s reaches 0.18 m; the field (0.27 m) then touches a wall at 0.42 m.
        assert_eq!(protect(go, &wall(0.42), &cfg).v, 0.0);
        // Farther, but closer than 0.30 m from the base edge: slowed to 0.10 m/s.
        let slowed = protect(go, &wall(0.52), &cfg);
        assert!((slowed.v - 0.10).abs() < 1e-6, "{slowed:?}");
        assert_eq!(protect(go, &wall(2.0), &cfg).v, 0.3);
        // Turning on the spot is always allowed; reversing away is free.
        assert_eq!(protect(VelocityCommand { v: 0.0, omega: 0.8 }, &wall(0.3), &cfg).omega, 0.8);
        assert_eq!(protect(VelocityCommand { v: -0.1, omega: 0.0 }, &wall(0.3), &cfg).v, -0.1);
    }

    #[test]
    fn frontier_between_free_and_unknown() {
        let mut occ = Occupancy::new([0.0, 0.0], [2.0, 2.0], 0.05);
        // Free a 1 m square by rays ending on a wall at x = 1.0.
        for k in 0..20 {
            let y = 0.025 + k as f64 * 0.05;
            for _ in 0..3 {
                occ.integrate_ray([0.025, y], [1.0, y], 0.0);
            }
        }
        let f = frontiers(&occ, 4);
        assert!(!f.is_empty());
        // Frontier cells lie along y ≈ 1.0 (above the freed strip), not at the wall.
        for c in f.iter().flatten() {
            let p = occ.centre_of(*c);
            assert!(p[0] < 0.98, "{p:?}");
        }
        let g = planning_grid(&occ, 0.1, 0.1);
        let pts: Vec<[f32; 2]> = f
            .iter()
            .flatten()
            .map(|&c| {
                let p = occ.centre_of(c);
                [p[0] as f32, p[1] as f32]
            })
            .collect();
        assert!(nearest_view_point(&g, &pts, [0.5, 0.5], 0.3, &[]).is_some());
    }
}
