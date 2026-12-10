//! Occupancy of the wing for planning: walls minus the doorways people pass
//! (vigil-contract `door::passable`: every door but a latched one) and the
//! fixed furniture, through the product's floor-plan rasteriser
//! (vigil-mapping floor_plan.rs, which vigil-world's apartment also uses),
//! over the bounds of the whole wing.

use vigil_contract::Layout;
use vigil_mapping::floor_plan::{rasterise_in, wall_extent, FLOOR_PLAN_PAD_M, FLOOR_PLAN_RES_M};
use vigil_nav::Grid;

/// Grid resolution, metres (the apartment's).
pub const RES_M: f32 = FLOOR_PLAN_RES_M;

pub fn rasterise(layout: &Layout) -> Grid {
    let (lo, hi) = wall_extent(layout).expect("the wing layout has walls with finite end points");
    rasterise_in(
        layout,
        [lo[0] - FLOOR_PLAN_PAD_M, lo[1] - FLOOR_PLAN_PAD_M],
        [hi[0] + FLOOR_PLAN_PAD_M, hi[1] + FLOOR_PLAN_PAD_M],
        RES_M,
    )
}
