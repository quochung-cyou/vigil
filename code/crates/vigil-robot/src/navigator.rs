//! Goal-level navigation: plan on the inflated map, then follow with pure pursuit.
//!
//! The static map (walls, fixed furniture) is inflated once. Movable objects
//! the robot has detected (e.g. a parked walking aid) are added as dynamic
//! obstacles; when any are set, planning uses a fresh map with them filled in
//! and inflated, as a costmap on the real robot would.
//!
//! Keep-out zones (`set_keep_out`: the confirmed map's KeepOut polygons, a
//! step-down the cliff sensors cannot be relied on for, ledger N-31) are
//! lethal on every grid it plans on: every cell a polygon touches, inflated
//! by [`Navigator::keep_out_inflation`]. They also count as what the map says
//! is ahead (`map_clearance`), so the speed limit stops the robot before an
//! edge it is heading for. They are not walls: no sensor sees a drop, so they
//! are not in the raw map that explains LiDAR and depth hits (`map`,
//! `map_occupied_near`).

use std::borrow::Cow;
use vigil_nav::geom::polygon_distance;
use vigil_nav::{plan, smooth, Grid, Pose2, Pursuit, PursuitConfig, VelocityCommand};

/// The keep-out zones on the planning grids (`Navigator::set_keep_out`).
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
struct KeepOut {
    polygons: Vec<Vec<[f32; 2]>>,
    /// Every cell a polygon touches, not inflated (`Grid::fill_polygon_touching`).
    touched: Grid,
    /// `touched` inflated for the robot (`keep_out_inflation`).
    lethal: Grid,
    /// The static free grid with the lethal cells added.
    free: Grid,
}

/// A detected movable object: centre, footprint [x, y] in its own frame, yaw.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Obstacle {
    pub centre: [f32; 2],
    pub size: [f32; 2],
    pub yaw: f32,
}

#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Navigator {
    raw: Grid,
    robot_radius: f32,
    /// Static map inflated by the robot radius (and a margin).
    free: Grid,
    obstacles: Vec<Obstacle>,
    keep_out: Option<KeepOut>,
    cfg: PursuitConfig,
    active: Option<Pursuit>,
}

/// The first of `goals` that is free on `g`, that `accept` takes and that a
/// path from `from` reaches, with that path (smoothed, starting at `from`).
fn first_route(g: &Grid, from: Pose2, goals: &[[f32; 2]], accept: impl Fn([f32; 2]) -> bool) -> Option<([f32; 2], Vec<[f32; 2]>)> {
    let start = g.nearest_free([from.x, from.y]).unwrap_or([from.x, from.y]);
    for &goal in goals {
        if !g.cell_of(goal).is_some_and(|c| !g.occupied(c)) || !accept(goal) {
            continue;
        }
        if let Some(raw) = plan(g, start, goal) {
            let mut p = smooth(g, &raw);
            p[0] = [from.x, from.y];
            return Some((goal, p));
        }
    }
    None
}

impl Navigator {
    /// `map`: raw occupancy (walls + fixed furniture). Radius in metres.
    pub fn new(map: &Grid, robot_radius: f32, cfg: PursuitConfig) -> Self {
        Navigator {
            raw: map.clone(),
            robot_radius,
            free: map.inflated(robot_radius),
            obstacles: Vec::new(),
            keep_out: None,
            cfg,
            active: None,
        }
    }

    /// The site map the navigator plans on: walls and fixed furniture, not inflated.
    pub fn map(&self) -> &Grid {
        &self.raw
    }

    /// The radius the free map is inflated by, m.
    pub fn robot_radius(&self) -> f32 {
        self.robot_radius
    }

    /// How near its goal the robot counts as arrived and stops, m (`PursuitConfig::goal_tolerance_m`).
    pub fn goal_tolerance(&self) -> f32 {
        self.cfg.goal_tolerance_m
    }

    /// Replace the set of dynamic obstacles used by the next `go_to`.
    pub fn set_obstacles(&mut self, obstacles: Vec<Obstacle>) {
        self.obstacles = obstacles;
    }

    /// How far around a keep-out polygon's touched cells no cell is free for
    /// the robot's centre, for a robot of `radius`: `radius + res·√2`.
    ///
    /// The `res·√2` term is the grid's own error, derived and not chosen: a
    /// point of the polygon lies within res/√2 of the centre of a cell it
    /// touches, and the robot's centre on a free cell lies within res/√2 of
    /// that cell's centre. So no free cell's centre comes within
    /// `radius + res/√2` of the polygon, and a robot centred anywhere in a free
    /// cell does not overlap it. On a planned path, whose free segments the
    /// planner checks every res/2 (vigil-nav `Grid::line_free`), the centre
    /// keeps at least `radius - res/4`.
    ///
    /// This covers rasterisation ONLY. It holds no margin for path tracking
    /// error (pure pursuit) or localisation error. That margin waits for N-26,
    /// which derives the robot's radius from vigil-hw (ledger N-32, design
    /// D-5). The speed limit (`map_clearance`) and the mission's overlap guard
    /// are the layers behind it.
    pub fn keep_out_inflation(&self, radius: f32) -> f32 {
        radius + self.raw.res * core::f32::consts::SQRT_2
    }

    /// Set the keep-out zones (polygons on this map's frame). They replace
    /// any set before; none clears them.
    pub fn set_keep_out(&mut self, polygons: Vec<Vec<[f32; 2]>>) {
        if polygons.is_empty() {
            self.keep_out = None;
            return;
        }
        let mut touched = self.raw.empty_like();
        for p in &polygons {
            touched.fill_polygon_touching(p);
        }
        let lethal = touched.inflated(self.keep_out_inflation(self.robot_radius));
        let mut free = self.free.clone();
        free.union(&lethal);
        self.keep_out = Some(KeepOut { polygons, touched, lethal, free });
    }

    /// The keep-out polygons set, if any.
    pub fn keep_out(&self) -> &[Vec<[f32; 2]>] {
        self.keep_out.as_ref().map_or(&[], |k| &k.polygons)
    }

    /// The cells the keep-out polygons touch on this map, not inflated (what
    /// is lethal before the robot's radius is added).
    pub fn keep_out_cells(&self) -> Option<&Grid> {
        self.keep_out.as_ref().map(|k| &k.touched)
    }

    /// Whether a robot of `radius` centred at `p` overlaps a keep-out polygon
    /// (its area or its boundary, by geometry, not by cells).
    pub fn keep_out_overlaps(&self, p: [f32; 2], radius: f32) -> bool {
        self.keep_out().iter().any(|poly| polygon_distance(poly, p) < radius)
    }

    /// The planning grid for the current obstacles, with the keep-out zones
    /// lethal on it (`keep_out`), or without them (a diagnostic only:
    /// nothing is ever planned on that grid to drive).
    fn planning_grid_with(&self, keep_out: bool) -> Cow<'_, Grid> {
        let k = self.keep_out.as_ref().filter(|_| keep_out);
        if self.obstacles.is_empty() {
            return Cow::Borrowed(k.map_or(&self.free, |k| &k.free));
        }
        let mut g = self.raw.clone();
        for o in &self.obstacles {
            g.fill_box(o.centre, o.size, o.yaw);
        }
        let mut g = g.inflated(self.robot_radius);
        if let Some(k) = k {
            g.union(&k.lethal);
        }
        Cow::Owned(g)
    }

    /// The planning grid for the current obstacles, keep-outs lethal.
    fn planning_grid(&self) -> Cow<'_, Grid> {
        self.planning_grid_with(true)
    }

    /// Whether the robot can stand at `p`: free on the planning grid of the
    /// current obstacles (inflated by the robot's radius), keep-outs lethal.
    pub fn free_at(&self, p: [f32; 2]) -> bool {
        let g = self.planning_grid();
        g.cell_of(p).is_some_and(|c| !g.occupied(c))
    }

    /// Plan to the first of `goals` that the robot can stand at (`free_at`),
    /// `accept` takes, and a path reaches: that goal itself, never moved.
    /// None, and nothing planned, when there is none. (One planning grid for
    /// all of them.)
    pub fn go_to_first(&mut self, from: Pose2, goals: &[[f32; 2]], accept: impl Fn([f32; 2]) -> bool) -> Option<[f32; 2]> {
        let g = self.planning_grid().into_owned();
        let (goal, p) = first_route(&g, from, goals, accept)?;
        self.active = Some(Pursuit::new(self.cfg, p));
        Some(goal)
    }

    /// Whether `go_to_first` would have found a route had the keep-out zones
    /// not been there: true only when keep-outs are set and they alone block
    /// every goal. A diagnostic for what the robot says; it plans nothing.
    pub fn only_keep_out_blocks(&self, from: Pose2, goals: &[[f32; 2]], accept: impl Fn([f32; 2]) -> bool) -> bool {
        self.keep_out.is_some()
            && first_route(&self.planning_grid(), from, goals, &accept).is_none()
            && first_route(&self.planning_grid_with(false), from, goals, &accept).is_some()
    }

    /// Plan to `goal`. A goal inside an obstacle is moved to the nearest free cell
    /// (`go_to_first` refuses it instead). Returns false when no path exists.
    pub fn go_to(&mut self, from: Pose2, goal: [f32; 2]) -> bool {
        let g = self.planning_grid();
        let start = g.nearest_free([from.x, from.y]).unwrap_or([from.x, from.y]);
        let Some(goal) = g.nearest_free(goal) else {
            return false;
        };
        let Some(raw) = plan(&g, start, goal) else {
            return false;
        };
        let mut p = smooth(&g, &raw);
        p[0] = [from.x, from.y];
        self.active = Some(Pursuit::new(self.cfg, p));
        true
    }

    pub fn stop(&mut self) {
        self.active = None;
    }

    pub fn active(&self) -> bool {
        self.active.is_some()
    }

    pub fn arrived(&self, pose: Pose2) -> bool {
        self.active.as_ref().is_some_and(|p| p.reached(pose))
    }

    /// Nearest wall, fixed furniture or keep-out zone (its touched cells, not
    /// inflated) of the site map within ±`half_angle_deg` of the heading,
    /// from the robot centre (rays every 2°, steps of half a cell); infinite
    /// if none within `max_m`. What the map says is there even where the
    /// sensors see nothing (glass, a dark surface, a blind spot, a drop).
    pub fn map_clearance(&self, pose: Pose2, half_angle_deg: f32, max_m: f32) -> f32 {
        let step = self.raw.res * 0.5;
        let keep_out = self.keep_out_cells();
        let mut best = f32::INFINITY;
        let mut a = -half_angle_deg;
        while a <= half_angle_deg + 1e-3 {
            let th = pose.yaw + a.to_radians();
            let (s, c) = th.sin_cos();
            let mut r = step;
            while r <= max_m.min(best) {
                let p = [pose.x + r * c, pose.y + r * s];
                if self.raw.cell_of(p).is_none_or(|cell| self.raw.occupied(cell) || keep_out.is_some_and(|k| k.occupied(cell))) {
                    best = best.min(r);
                    break;
                }
                r += step;
            }
            a += 2.0;
        }
        best
    }

    /// Is `p` (world) within `margin` of a wall or fixed furniture of the
    /// site map (outside the map counts as occupied)? Keep-out zones do not
    /// count: this explains LiDAR and depth hits, and a drop returns none.
    pub fn map_occupied_near(&self, p: [f32; 2], margin: f32) -> bool {
        // Every cell within the margin (a one-cell wall must not slip between samples).
        let k = (margin / self.raw.res).ceil() as i64;
        let Some((cx, cy)) = self.raw.cell_of(p) else { return true };
        (-k..=k).any(|dx| {
            (-k..=k).any(|dy| {
                let (x, y) = (cx as i64 + dx, cy as i64 + dy);
                x < 0 || y < 0 || x as usize >= self.raw.w || y as usize >= self.raw.h || self.raw.occupied((x as usize, y as usize))
            })
        })
    }

    pub fn command(&mut self, pose: Pose2) -> VelocityCommand {
        self.active
            .as_mut()
            .map(|p| p.command(pose))
            .unwrap_or_default()
    }

    pub fn path(&self, pose: Pose2) -> Vec<[f32; 2]> {
        self.active
            .as_ref()
            .map(|p| p.remaining_path(pose))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_around_a_dynamic_obstacle() {
        let map = Grid::new([0.0, 0.0], [4.0, 2.0], 0.04);
        let mut nav = Navigator::new(&map, 0.27, PursuitConfig::default());
        let from = Pose2 {
            x: 0.5,
            y: 1.0,
            yaw: 0.0,
        };
        nav.set_obstacles(vec![Obstacle {
            centre: [2.0, 1.0],
            size: [0.6, 0.55],
            yaw: 0.0,
        }]);
        assert!(nav.go_to(from, [3.5, 1.0]));
        let path = nav.path(from);
        // No waypoint may come within robot radius + half the walker depth of its centre.
        let clear = path.windows(2).all(|w| {
            (0..=20).all(|i| {
                let t = i as f32 / 20.0;
                let p = [
                    w[0][0] + (w[1][0] - w[0][0]) * t,
                    w[0][1] + (w[1][1] - w[0][1]) * t,
                ];
                ((p[0] - 2.0).powi(2) + (p[1] - 1.0).powi(2)).sqrt() > 0.27 + 0.27
            })
        });
        assert!(clear, "path {path:?} passes through the obstacle");
    }

    const R: f32 = 0.27;

    /// A strip across the room from the south wall, with a gap to the north.
    fn strip() -> Vec<[f32; 2]> {
        vec![[2.9, 0.0], [3.1, 0.0], [3.1, 2.6], [2.9, 2.6]]
    }

    fn room() -> Navigator {
        let mut nav = Navigator::new(&Grid::new([0.0, 0.0], [6.0, 4.0], 0.04), R, PursuitConfig::default());
        nav.set_keep_out(vec![strip()]);
        nav
    }

    fn pose(x: f32, y: f32) -> Pose2 {
        Pose2 { x, y, yaw: 0.0 }
    }

    /// Every point of `path`, sampled every `step`.
    fn samples(path: &[[f32; 2]], step: f32) -> Vec<[f32; 2]> {
        let mut out = Vec::new();
        for w in path.windows(2) {
            let n = (vigil_nav::geom::dist(w[0], w[1]) / step).ceil().max(1.0) as usize;
            for i in 0..=n {
                let t = i as f32 / n as f32;
                out.push([w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t]);
            }
        }
        out
    }

    /// T2: no free cell lies within the keep-out inflation less the grid's
    /// res/√2 of the polygon, and a route whose straight line crosses it goes
    /// around, its centre never nearer than the radius less res/4 (the
    /// planner's line check, `keep_out_inflation`).
    #[test]
    fn a_keep_out_is_lethal_to_its_inflation_and_a_route_goes_around_it() {
        let mut nav = room();
        let res = nav.map().res;
        let poly = strip();
        assert!((nav.keep_out_inflation(R) - (R + res * std::f32::consts::SQRT_2)).abs() < 1e-6);
        let g = nav.planning_grid().into_owned();
        for y in 0..g.h {
            for x in 0..g.w {
                let c = g.centre_of((x, y));
                if !g.occupied((x, y)) {
                    let d = polygon_distance(&poly, c);
                    assert!(d > R + res / std::f32::consts::SQRT_2 - 1e-4, "free cell at {c:?} is {d} m from the keep-out");
                }
            }
        }
        assert!(nav.go_to(pose(1.0, 1.0), [5.0, 1.0]), "a route around the strip exists");
        let path = nav.path(pose(1.0, 1.0));
        let nearest = samples(&path, res / 4.0).into_iter().map(|p| polygon_distance(&poly, p)).fold(f32::INFINITY, f32::min);
        assert!(nearest >= R - res / 4.0, "the path comes within {nearest} m of the keep-out");
        assert!(path.iter().any(|p| p[1] > 2.6), "it goes around the strip's north end");
    }

    #[test]
    fn no_goal_inside_a_keep_out_s_margin_and_obstacles_apply_with_it() {
        let mut nav = room();
        // In the strip, and just outside it but within the margin: refused.
        assert!(nav.go_to_first(pose(1.0, 1.0), &[[3.0, 1.0], [3.3, 1.0]], |_| true).is_none());
        // Beyond the margin it is accepted.
        assert_eq!(nav.go_to_first(pose(1.0, 1.0), &[[3.0, 1.0], [3.6, 1.0]], |_| true), Some([3.6, 1.0]));
        // go_to moves a goal in the margin out of it.
        assert!(nav.go_to(pose(1.0, 1.0), [3.0, 1.0]));
        let end = *nav.path(pose(1.0, 1.0)).last().unwrap();
        assert!(polygon_distance(&strip(), end) > R, "the goal was moved to {end:?}");
        // 0.4 m from the strip: beyond the robot's inflation (0.33 m).
        assert!(nav.free_at([3.5, 1.0]));
        // Dynamic obstacles and the keep-out apply together.
        nav.set_obstacles(vec![Obstacle { centre: [1.5, 3.0], size: [0.4, 0.4], yaw: 0.0 }]);
        assert!(!nav.free_at([3.3, 1.0]), "the keep-out with an obstacle set");
        assert!(!nav.free_at([1.5, 3.0]), "the obstacle");
        assert!(nav.free_at([4.5, 1.0]));
    }

    #[test]
    fn the_speed_limit_sees_a_keep_out_ahead_and_the_raw_map_does_not() {
        let nav = room();
        // Facing the strip from 0.9 m (its face at x = 2.9, in the cell from 2.88 m).
        let c = nav.map_clearance(pose(2.0, 2.0), 30.0, 3.0);
        assert!((0.8..0.95).contains(&c), "{c}");
        let open = Navigator::new(&Grid::new([0.0, 0.0], [6.0, 4.0], 0.04), R, PursuitConfig::default());
        assert!(open.map_clearance(pose(2.0, 2.0), 30.0, 3.0).is_infinite(), "no keep-out: nothing within 3 m");
        // Not a wall: scan hits are not explained by it.
        assert!(!nav.map_occupied_near([3.0, 1.0], 0.05));
    }

    #[test]
    fn overlap_is_by_geometry_and_a_route_cut_only_by_keep_outs_is_told_apart() {
        let mut nav = room();
        assert!(nav.keep_out_overlaps([2.7, 1.0], R), "0.2 m from the strip");
        assert!(!nav.keep_out_overlaps([2.6, 1.0], R), "0.3 m from it");
        // A second strip closes the gap: no route, and only the keep-outs block it.
        nav.set_keep_out(vec![strip(), vec![[2.9, 2.6], [3.1, 2.6], [3.1, 4.0], [2.9, 4.0]]]);
        assert!(nav.go_to_first(pose(1.0, 1.0), &[[5.0, 1.0]], |_| true).is_none());
        assert!(nav.only_keep_out_blocks(pose(1.0, 1.0), &[[5.0, 1.0]], |_| true));
        // A goal the map itself shuts off is not the keep-outs' doing.
        let mut walled = Grid::new([0.0, 0.0], [6.0, 4.0], 0.04);
        walled.fill_box([4.5, 2.0], [0.1, 4.0], 0.0);
        let mut w = Navigator::new(&walled, R, PursuitConfig::default());
        w.set_keep_out(vec![strip()]);
        assert!(!w.only_keep_out_blocks(pose(1.0, 1.0), &[[5.0, 1.0]], |_| true));
        // Cleared, planning is as without them.
        nav.set_keep_out(Vec::new());
        assert!(nav.keep_out().is_empty() && nav.keep_out_cells().is_none());
        assert!(nav.free_at([3.0, 1.0]));
    }

    /// With no keep-out set the planning grid is the same as before keep-outs
    /// existed (the recorded nights do not change through this alone).
    #[test]
    fn without_keep_outs_the_planning_grid_is_unchanged() {
        let mut g = Grid::new([0.0, 0.0], [6.0, 4.0], 0.04);
        g.fill_box([3.0, 2.0], [0.4, 0.4], 0.3);
        let mut nav = Navigator::new(&g, R, PursuitConfig::default());
        nav.set_keep_out(Vec::new());
        let inflated = g.inflated(R);
        let p = nav.planning_grid();
        assert!((0..g.h).all(|y| (0..g.w).all(|x| p.occupied((x, y)) == inflated.occupied((x, y)))));
    }

    #[test]
    fn map_clearance_sees_walls_and_furniture_ahead() {
        let mut g = Grid::new([0.0, 0.0], [6.0, 4.0], 0.04);
        g.fill_box([3.0, 2.0], [0.4, 0.4], 0.0);
        let nav = Navigator::new(&g, 0.27, PursuitConfig::default());
        // Facing the box from 1 m (its face at x = 2.8): about 0.8 m.
        let c = nav.map_clearance(Pose2 { x: 2.0, y: 2.0, yaw: 0.0 }, 30.0, 3.0);
        assert!((c - 0.8).abs() < 0.05, "{c}");
        // Facing away, the map edge 2 m behind counts as a wall.
        let c = nav.map_clearance(Pose2 { x: 2.0, y: 2.0, yaw: std::f32::consts::PI }, 30.0, 3.0);
        assert!((c - 2.0).abs() < 0.05, "{c}");
        assert!(nav.map_clearance(Pose2 { x: 2.0, y: 2.0, yaw: 0.0 }, 30.0, 0.5).is_infinite());
    }
}
