//! What the product is provisioned with when it runs on the robot's own map
//! instead of the hand-authored layout (the product switch).
//!
//! The room node's perception, the care rules and the robot's mission all
//! work in the site frame (the floor plan's), so everything here is taken
//! there through the map's registration (register.rs): the robot's
//! navigation grid, its dock (the map's own docking pose), its localisation
//! surfaces, and the mattress height. A map that was not placed on the plan
//! cannot be provisioned. The robot's other places are the care places staff
//! enter and its route places the zones staff confirmed (vigil-nodes
//! commissioned.rs and robot.rs), never the map's own (ledger N-35).

use crate::geom::Se2;
use vigil_contract::{OccupancyGrid, OccupancyState, SiteMap, SiteRegistration};
use vigil_nav::Grid;

/// The provisioned values, site frame.
#[derive(Clone, Debug)]
pub struct Provisioned {
    /// The robot's navigation map: what the LiDAR saw occupied, and every
    /// cell it never saw (not known to be free), as occupied.
    pub nav: Grid,
    /// Dock pose [x, y, yaw].
    pub dock: [f32; 3],
    pub mattress_m: Option<f32>,
    pub registration: SiteRegistration,
    /// The localisation surfaces (`SiteMap::surfaces`) in the site frame,
    /// metres: what the robot's localiser matches against (`Localizer::on_surfaces`).
    pub surfaces: Vec<[f32; 2]>,
}

fn se2(r: &SiteRegistration) -> Se2 {
    Se2::new(r.map_to_site[0] as f64, r.map_to_site[1] as f64, r.map_to_site[2] as f64)
}

fn to_site(t: &Se2, p: [f32; 2]) -> [f32; 2] {
    let q = t.apply([p[0] as f64, p[1] as f64]);
    [q[0] as f32, q[1] as f32]
}

/// The occupancy grid (map frame) resampled into the site frame at its own
/// resolution: each site cell takes the state of the map cell under its
/// centre; outside the map is unknown, so occupied.
pub fn grid_in_site(occ: &OccupancyGrid, reg: &SiteRegistration) -> Result<Grid, String> {
    let cells = occ.decode()?;
    let t = se2(reg);
    let inv = t.inverse();
    let (w, h, res) = (occ.w as usize, occ.h as usize, occ.res as f64);
    let corners = [[0.0, 0.0], [w as f64, 0.0], [0.0, h as f64], [w as f64, h as f64]]
        .map(|[i, j]| t.apply([occ.origin[0] as f64 + i * res, occ.origin[1] as f64 + j * res]));
    let lo = [corners.iter().map(|c| c[0]).fold(f64::MAX, f64::min), corners.iter().map(|c| c[1]).fold(f64::MAX, f64::min)];
    let hi = [corners.iter().map(|c| c[0]).fold(f64::MIN, f64::max), corners.iter().map(|c| c[1]).fold(f64::MIN, f64::max)];
    let mut g = Grid::new([lo[0] as f32, lo[1] as f32], [hi[0] as f32, hi[1] as f32], occ.res);
    for y in 0..g.h {
        for x in 0..g.w {
            let c = g.centre_of((x, y));
            let m = inv.apply([c[0] as f64, c[1] as f64]);
            let i = ((m[0] - occ.origin[0] as f64) / res).floor();
            let j = ((m[1] - occ.origin[1] as f64) / res).floor();
            let free = i >= 0.0 && j >= 0.0 && (i as usize) < w && (j as usize) < h && cells[j as usize * w + i as usize] == OccupancyState::Free;
            g.set((x, y), !free);
        }
    }
    Ok(g)
}

/// Provision the product from the robot's map.
pub fn provision(map: &SiteMap) -> Result<Provisioned, String> {
    let reg = map.registration.clone().ok_or_else(|| format!("{}: the map is not registered on the floor plan", map.space_id))?;
    if map.surfaces.is_empty() {
        return Err(format!("{}: the map has no localisation surfaces (written before they existed): map the apartment again", map.space_id));
    }
    map.check_ceiling()?;
    let t = se2(&reg);
    let d = map.places.dock;
    let dock = t.compose(&Se2::new(d[0] as f64, d[1] as f64, d[2] as f64));
    Ok(Provisioned {
        nav: grid_in_site(&map.occupancy, &reg)?,
        dock: [dock.x as f32, dock.y as f32, crate::geom::wrap(dock.th) as f32],
        mattress_m: map.places.mattress_m,
        registration: reg,
        surfaces: map.surfaces.decode().map_err(|e| format!("{}: {e}", map.space_id))?.into_iter().map(|p| to_site(&t, p)).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_turns_onto_the_plan() {
        // A 4 × 2 map (1 m cells): free except the far-right column.
        let cells = (0..8).map(|k| if k % 4 == 3 { OccupancyState::Occupied } else { OccupancyState::Free });
        let occ = OccupancyGrid::encode([0.0, 0.0], 1.0, 4, 2, cells);
        // Turned a quarter turn and shifted: map x runs along site y.
        let reg = SiteRegistration { site_plan_id: "p".into(), map_to_site: [10.0, 5.0, std::f32::consts::FRAC_PI_2], method: String::new(), residual_m: 0.0 };
        let g = grid_in_site(&occ, &reg).expect("grid");
        let at = |p: [f32; 2]| g.occupied(g.cell_of(p).expect("inside"));
        // Map (0.5, 0.5) → site (9.5, 5.5): free. Map (3.5, 0.5) → site (9.5, 8.5): occupied.
        assert!(!at([9.5, 5.5]));
        assert!(at([9.5, 8.5]));
        assert_eq!((g.w, g.h), (2, 4));
    }

    fn registered_map(surfaces: vigil_contract::MapSurfaces) -> SiteMap {
        use vigil_contract::{MappedPlaces, MappingQuality, OccupancyState, SITE_MAP_FORMAT};
        SiteMap {
            format: SITE_MAP_FORMAT.into(),
            space_id: "apt-1".into(),
            robot_id: "robot".into(),
            occupancy: OccupancyGrid::encode([0.0, 0.0], 1.0, 2, 2, [OccupancyState::Free; 4]),
            ceiling_height_m: None,
            ceiling_lower_bound_m: None,
            rooms: vec![],
            walls: vec![],
            doors: vec![],
            furniture: vec![],
            zones: vec![],
            places: MappedPlaces { dock: [0.0; 3], bed_id: None, standing_at_bed: None, aid_bedside: None, wait_point: None, mattress_m: None },
            sensors: vec![],
            registration: Some(SiteRegistration { site_plan_id: "p".into(), map_to_site: [10.0, 5.0, std::f32::consts::FRAC_PI_2], method: String::new(), residual_m: 0.0 }),
            mesh: None,
            quality: MappingQuality { outcome: "Complete".into(), duration_s: 0.0, distance_m: 0.0, keyframes: 0, loop_closures: 0, odometry_fallbacks: 0, free_m2: 0.0, back_on_dock: true },
            surfaces,
        }
    }

    /// The surfaces go onto the plan with everything else; a map without
    /// them is refused, saying why.
    #[test]
    fn surfaces_turn_onto_the_plan_and_a_map_without_them_is_refused() {
        let s = vigil_contract::MapSurfaces::encode(&[[1.0, 0.0]], 0.02, 0.005).unwrap();
        let p = provision(&registered_map(s)).expect("provisioned");
        // Map (1, 0) → site (10, 6) after the quarter turn.
        assert_eq!(p.surfaces.len(), 1);
        assert!((p.surfaces[0][0] - 10.0).abs() < 1e-4 && (p.surfaces[0][1] - 6.0).abs() < 1e-4, "{:?}", p.surfaces);
        let err = provision(&registered_map(Default::default())).map(|_| ()).unwrap_err();
        assert!(err.contains("no localisation surfaces"), "{err}");
    }

    /// A map that both measures and bounds its ceiling is refused.
    #[test]
    fn a_map_with_two_ceilings_is_refused() {
        let s = vigil_contract::MapSurfaces::encode(&[[1.0, 0.0]], 0.02, 0.005).unwrap();
        let both = SiteMap { ceiling_height_m: Some(2.4), ceiling_lower_bound_m: Some(2.3), ..registered_map(s.clone()) };
        assert!(provision(&both).map(|_| ()).unwrap_err().contains("bounded below"));
        assert!(provision(&SiteMap { ceiling_lower_bound_m: Some(2.3), ..registered_map(s) }).is_ok());
    }
}
