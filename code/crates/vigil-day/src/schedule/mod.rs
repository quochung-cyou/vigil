//! Daily behaviour model: a seeded per-resident schedule over 00:00-24:00.
//!
//! This is a behaviour model, not physics. It strings together care-home
//! routines (night sleep with awakenings and toilet trips, morning care with
//! staff, medication rounds, meals in the living/dining room, chair time, a
//! nap, family visits, an evening in front of the TV, bed) at 1 s resolution.
//! Every timing is a design choice [D] written next to its constant; none is
//! fitted to care logs yet (docs/PLAN.md §7.3 plans that). Walking times come
//! from planned routes on the apartment floor plan at the resident's speed.

mod day;
mod night;
mod planner;
pub mod staff;

/// Time in the bathroom on a toilet visit, day or night, seconds: mean 408 s
/// (6.8 min), derived from Nakano 2024's daytime daily totals ÷ frequency
/// (ratio of means) for nursing-home residents who use the toilet
/// independently [D]. Nakano Y, Kubota S, Furudate T, Ann Geriatr Med Res
/// 2024;28(4):460-468, doi:10.4235/agmr.24.0085, Table 2: 34.52±35.27 min
/// in 5.04±3.73 visits from 09:00 to 17:00. The paper reports no time per
/// visit and no night data ("we did not record … at night"), so at night the
/// value is an extrapolation. Drawn uniformly ±3 min about the mean [D].
const TOILET_VISIT_S: (u32, u32) = (228, 588);

use crate::places::FloorPlan;
use crate::residents::Profile;
use crate::timeline::Span;
use planner::Planner;
use rand::Rng;
use rand_chacha::ChaCha8Rng;
use vigil_contract::Visit;

/// A window of the day that a recorded episode fills in afterwards
/// (resident 1's night at 02:10). Seconds after midnight, [start_s, end_s).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reserved {
    pub start_s: u32,
    pub end_s: u32,
}

/// One resident's planned day.
#[derive(Clone, Debug)]
pub struct Schedule {
    /// Gap-free timeline over [0, 86400).
    pub spans: Vec<Span>,
    /// Staff and family visits planned with the routine.
    pub visits: Vec<Visit>,
    /// Where the resident arrives and when (seconds after midnight, the place),
    /// from 00:00 in bed: what a walk in `spans` is heading for.
    pub arrivals: Vec<(u32, crate::places::Place)>,
}

/// Plan a resident's day. `reserved` keeps a window free for an episode:
/// the resident is in bed then and the timeline holds a placeholder there.
pub fn build(p: &Profile, fp: &FloorPlan, reserved: Option<Reserved>, seed: u64) -> Schedule {
    let mut pl = Planner::new(p, fp, seed);
    night::sleep_until_wake(&mut pl, reserved);
    day::from_wake_to_bed(&mut pl);
    night::night_round(&mut pl);
    pl.finish()
}

pub use night::night_round_start_s;

/// Uniform whole seconds in [lo_s, hi_s].
fn secs(rng: &mut ChaCha8Rng, lo_s: u32, hi_s: u32) -> u32 {
    rng.gen_range(lo_s..=hi_s)
}

/// Uniform whole seconds in [lo_min, hi_min] minutes.
fn mins(rng: &mut ChaCha8Rng, lo_min: u32, hi_min: u32) -> u32 {
    secs(rng, lo_min * 60, hi_min * 60)
}

#[cfg(test)]
mod tests;
