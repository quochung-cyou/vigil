//! The robot end of the engineering review's frame test (ledger N-32, design T11-frame).
//!
//! A keep-out polygon drawn in the site frame must land on exactly the cells
//! of the robot's planning grid that a direct rasterisation of the same
//! polygon in that grid's frame gives. The test runs for one apartment whose
//! placement is rotated (apt-5, the east row, yaw π) and one that is not
//! (apt-1, the west row).
//!
//! The site frame is the wing's: each apartment's floor plan is the wing
//! layout's elements with its id prefix, as the demo tenant imports it
//! (vigil-cloud demo.rs `floor_plan`). The robot's grid is the product's
//! floor-plan rasteriser on that plan (vigil-mapping floor_plan.rs).
//!
//! A second check covers design 8.4's R3: in the apartment's own frame the
//! same plan and polygon give the same cells. They are moved by the
//! placement's translation, and for the half turn by an index flip.
//!
//! The demo's floor plan is `apartment::build()`'s layout placed (R1):
//! the `notch` wall is the apartment's own since CAREHOME's (c), and the wing
//! places it as `apt-N/notch` (tests/site_frame.rs T-R1 holds the equality).

use vigil_contract::{Furniture, Layout, Wall};
use vigil_mapping::floor_plan;
use vigil_nav::{Grid, PursuitConfig};
use vigil_robot::Navigator;
use vigil_wing::layout::{build, placement};

const R: f32 = 0.27;

/// One apartment's floor plan cut from the wing layout by its id prefix.
fn plan_of(wing: &Layout, id: &str) -> Layout {
    let p = format!("{id}/");
    Layout {
        name: id.into(),
        ceiling_height_m: wing.ceiling_height_m,
        rooms: wing.rooms.iter().filter(|r| r.id.starts_with(&p)).cloned().collect(),
        walls: wing.walls.iter().filter(|w| w.id.starts_with(&p)).cloned().collect(),
        openings: wing.openings.iter().filter(|o| o.id.starts_with(&p)).cloned().collect(),
        furniture: wing.furniture.iter().filter(|f| f.id.starts_with(&p)).cloned().collect(),
        zones: wing.zones.iter().filter(|z| z.id.starts_with(&p)).cloned().collect(),
    }
}

/// A keep-out an installer might draw across the bathroom threshold, in the
/// apartment's own frame (coordinates not on the cell lattice).
fn threshold() -> Vec<[f32; 2]> {
    vec![[4.13, 2.61], [4.87, 2.63], [4.85, 2.79], [4.12, 2.77]]
}

fn cells(g: &Grid) -> Vec<(usize, usize)> {
    (0..g.h).flat_map(|y| (0..g.w).map(move |x| (x, y))).filter(|&c| g.occupied(c)).collect()
}

#[test]
fn a_site_frame_keep_out_lands_on_the_cells_a_direct_rasterisation_gives() {
    let wing = build();
    let apt = vigil_world::apartment::build();
    for (index, id, yaw) in [(0, "apt-1", 0.0f32), (4, "apt-5", std::f32::consts::PI)] {
        let pl = placement(index);
        assert!((pl.yaw - yaw).abs() < 1e-6, "{id}'s placement");
        let site_plan = plan_of(&wing.layout, id);
        let grid = floor_plan::grid(&site_plan).expect("the site-frame plan rasterises");
        let keep_out: Vec<[f32; 2]> = threshold().iter().map(|p| pl.to_wing(*p)).collect();
        let mut nav = Navigator::new(&grid, R, PursuitConfig::default());
        nav.set_keep_out(vec![keep_out.clone()]);

        // The robot's keep-out cells are the direct rasterisation's, exactly.
        let mut direct = grid.empty_like();
        direct.fill_polygon_touching(&keep_out);
        assert!(!cells(&direct).is_empty());
        assert_eq!(cells(nav.keep_out_cells().unwrap()), cells(&direct), "{id}: the keep-out's cells");
        // And the planning grid is the walls inflated by the radius, with the
        // direct cells inflated by the keep-out inflation added: nothing else.
        let walls = grid.inflated(R);
        let lethal = direct.inflated(nav.keep_out_inflation(R));
        for (x, y) in (0..grid.h).flat_map(|y| (0..grid.w).map(move |x| (x, y))) {
            let expect = walls.occupied((x, y)) || lethal.occupied((x, y));
            assert_eq!(!nav.free_at(grid.centre_of((x, y))), expect, "{id}: cell {x},{y}");
        }

        // R3: the same plan in the apartment's own frame (the site plan taken
        // back by the placement) rasterises to the same cells, translated
        // (and flipped for the half turn). The site plan carries the notch
        // wall (`apt-N/notch`), and so does `apartment::build()` since
        // CAREHOME's (c): the apartment's own wall, placed (R1).
        let local = Layout {
            walls: site_plan.walls.iter().map(|w| Wall { a: pl.to_local(w.a), b: pl.to_local(w.b), ..w.clone() }).collect(),
            furniture: site_plan
                .furniture
                .iter()
                .map(|f| Furniture { position: pl.to_local(f.position), yaw_rad: pl.yaw_to_local(f.yaw_rad), ..f.clone() })
                .collect(),
            ..site_plan.clone()
        };
        assert!(site_plan.walls.iter().any(|w| w.id.ends_with("/notch")) && apt.layout.walls.iter().any(|w| w.id == "notch"));
        let own = floor_plan::grid(&local).expect("the apartment's plan rasterises");
        assert_eq!((own.w, own.h), (grid.w, grid.h), "{id}: the grid's size");
        let mut own_keep_out = own.empty_like();
        own_keep_out.fill_polygon_touching(&threshold());
        let to_site = |(x, y): (usize, usize)| if yaw == 0.0 { (x, y) } else { (own.w - 1 - x, own.h - 1 - y) };
        let mut moved: Vec<(usize, usize)> = cells(&own_keep_out).into_iter().map(to_site).collect();
        moved.sort_by_key(|&(x, y)| (y, x));
        assert_eq!(moved, cells(&direct), "{id}: the keep-out's cells in the apartment's frame, placed");
        let walls_differ: Vec<([f32; 2], bool)> = (0..own.h)
            .flat_map(|y| (0..own.w).map(move |x| (x, y)))
            .filter(|&c| own.occupied(c) != grid.occupied(to_site(c)))
            .map(|c| (own.centre_of(c), own.occupied(c)))
            .collect();
        assert!(
            walls_differ.is_empty(),
            "{id}: {} wall and furniture cells differ between the two frames (apartment-frame centre, occupied there): {walls_differ:?}",
            walls_differ.len()
        );
    }
}
