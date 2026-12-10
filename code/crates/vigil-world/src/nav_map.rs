//! The robot's planning map: the raw apartment grid inflated by the
//! Navigator's planning radius, and its contract (run-length) form.

use vigil_contract::NavMap;
use vigil_nav::Grid;

/// Planning radius the robot's Navigator inflates the map by, metres
/// (robot base radius 0.23 m plus a margin).
pub const ROBOT_PLANNING_RADIUS_M: f32 = 0.27;

/// The grid the on-robot Navigator plans on (free = free for the robot centre).
pub fn robot_planning_grid(raw: &Grid) -> Grid {
    raw.inflated(ROBOT_PLANNING_RADIUS_M)
}

/// Contract form of a grid (row-major from the origin cell, run-length encoded).
pub fn nav_map(grid: &Grid) -> NavMap {
    NavMap::encode(
        grid.origin,
        grid.res,
        grid.w as u32,
        grid.h as u32,
        (0..grid.h).flat_map(|y| (0..grid.w).map(move |x| grid.occupied((x, y)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apartment;

    #[test]
    fn recorded_map_decodes_to_the_planning_grid() {
        let apt = apartment::build();
        let grid = robot_planning_grid(&apt.map);
        let m = nav_map(&grid);
        let cells = m.decode().unwrap();
        assert_eq!(cells.len(), grid.w * grid.h);
        for y in 0..grid.h {
            for x in 0..grid.w {
                assert_eq!(
                    m.occupied_in(&cells, x as u32, y as u32),
                    grid.occupied((x, y))
                );
            }
        }
        // The dock pose is free for the robot, the bed centre is not.
        let d = apt.places.robot_dock;
        assert!(grid.free_at([d.x, d.y]));
        assert!(!grid.free_at(apt.places.in_bed));
    }
}
