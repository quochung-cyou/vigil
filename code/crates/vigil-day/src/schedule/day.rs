//! Daytime: from the morning wake-up to falling asleep in the evening.

use super::planner::Planner;
use crate::places::Place;
use crate::timeline::{hm, DAY_S};
use rand::Rng;
use vigil_contract::VisitKind;
use vigil_core::state::PersonState as S;

/// Lying awake after waking before sitting up in bed, minutes [D].
const LIE_AWAKE_MORNING_MIN: (u32, u32) = (5, 15);
/// Morning care: staff come at 07:30 +/- 15 min (a staggered round) [D].
const MORNING_CARE_S: (u32, u32) = (hm(7, 15), hm(7, 45));
/// On the bed edge with staff before standing, minutes [D].
const CARE_EDGE_MIN: (u32, u32) = (1, 2);
/// Washing and toilet in the bathroom with staff, minutes [D]. Kept under
/// the 20 min long-bathroom alert: dressing happens on the bed edge.
const MORNING_BATHROOM_MIN: (u32, u32) = (10, 18);
/// Dressing on the bed edge with staff, minutes [D].
const DRESSING_MIN: (u32, u32) = (5, 10);

/// Medication rounds [D]: 08:00 and 20:00, up to 10 min late, 3-6 min per room.
const MED_MORNING_S: u32 = hm(8, 0);
const MED_EVENING_S: u32 = hm(20, 0);
const MED_LATE_MAX_MIN: u32 = 10;
const MED_VISIT_MIN: (u32, u32) = (3, 6);

/// A meal at the living/dining-room table.
struct Meal {
    /// Serving time, seconds after midnight.
    at_s: u32,
    /// How long the resident sits at the table, minutes [D].
    dur_min: (u32, u32),
}
const BREAKFAST: Meal = Meal {
    at_s: hm(8, 15),
    dur_min: (25, 40),
};
const LUNCH: Meal = Meal {
    at_s: hm(12, 30),
    dur_min: (30, 45),
};
const DINNER: Meal = Meal {
    at_s: hm(18, 0),
    dur_min: (30, 45),
};
/// Meals are served up to 10 min late, minutes [D].
const MEAL_LATE_MAX_MIN: u32 = 10;
/// Staff serving and setting up the meal, minutes [D].
const MEAL_SERVE_MIN: (u32, u32) = (8, 12);

/// Morning chair time on the sofa rather than in the bedroom armchair [D].
const MORNING_ON_SOFA_P: f64 = 0.5;
/// Daytime toilet visits [D]: mid-morning and late afternoon, each as long as
/// a night's (`super::TOILET_VISIT_S`, from Nakano 2024's daytime data).
const TOILET_MORNING_S: (u32, u32) = (hm(10, 0), hm(11, 30));
const TOILET_AFTERNOON_S: (u32, u32) = (hm(16, 0), hm(17, 0));
/// Routine staff checks [D]: mid-morning and mid-afternoon, 2-5 min.
const ROUTINE_MORNING_S: (u32, u32) = (hm(10, 0), hm(11, 0));
const ROUTINE_AFTERNOON_S: (u32, u32) = (hm(15, 0), hm(16, 0));
const ROUTINE_MIN: (u32, u32) = (2, 5);

/// Nap after lunch in bed rather than in the armchair [D].
const NAP_IN_BED_P: f64 = 0.5;
/// Settling before falling asleep, minutes [D].
const NAP_SETTLE_MIN: (u32, u32) = (3, 10);
/// Nap length in bed and in the armchair, minutes [D].
const NAP_BED_MIN: (u32, u32) = (30, 60);
const NAP_CHAIR_MIN: (u32, u32) = (20, 45);
/// Lying awake after the nap before getting up, minutes [D].
const NAP_WAKE_MIN: (u32, u32) = (2, 5);

/// Family visit in the living room [D]: starts 14:30-15:30, 45-90 min.
const FAMILY_START_S: (u32, u32) = (hm(14, 30), hm(15, 30));
const FAMILY_MIN: (u32, u32) = (45, 90);

/// Dozing off in front of the TV after the evening medication [D].
const DOZE_P: f64 = 0.5;
const DOZE_START_S: (u32, u32) = (hm(20, 15), hm(20, 45));
const DOZE_MIN: (u32, u32) = (10, 25);

/// Evening care starts 21:30-22:30 [D] ...
const BEDTIME_S: (u32, u32) = (hm(21, 30), hm(22, 30));
/// ... with the bathroom 8-15 min, undressing on the bed edge 2-4 min,
/// sitting up in bed (radio, reading) 2-10 min and falling asleep 10-30 min [D].
const EVENING_BATHROOM_MIN: (u32, u32) = (8, 15);
const UNDRESS_MIN: (u32, u32) = (2, 4);
const SIT_IN_BED_MIN: (u32, u32) = (2, 10);
const SLEEP_LATENCY_MIN: (u32, u32) = (10, 30);

/// The resident's day from the morning wake-up (the cursor) to sleep at 24:00.
pub fn from_wake_to_bed(pl: &mut Planner) {
    morning_care(pl);
    medication(pl, MED_MORNING_S);
    meal(pl, &BREAKFAST);
    late_morning(pl);
    meal(pl, &LUNCH);
    nap(pl);
    afternoon(pl);
    meal(pl, &DINNER);
    evening(pl);
    bedtime(pl);
}

fn routine_check(pl: &mut Planner, window: (u32, u32)) {
    let at = pl.between(window.0, window.1);
    let d = pl.mins(ROUTINE_MIN);
    pl.staff_visit(VisitKind::Routine, at, at + d);
}

/// Waking, waiting in bed, then washing and dressing with staff; ends in the armchair.
fn morning_care(pl: &mut Planner) {
    let lie = pl.mins(LIE_AWAKE_MORNING_MIN);
    pl.hold(S::LyingInBed, false, lie);
    let care_at = pl.between(MORNING_CARE_S.0, MORNING_CARE_S.1);
    pl.hold_until(S::SittingInBed, false, care_at);
    let start = pl.b.now();
    let edge = pl.mins(CARE_EDGE_MIN);
    pl.hold(S::SittingOnBedEdge, false, edge);
    let wash = pl.mins(MORNING_BATHROOM_MIN);
    pl.bathroom_visit(wash);
    pl.walk_to(Place::Bed);
    let dress = pl.mins(DRESSING_MIN);
    pl.stay(dress);
    pl.walk_to(Place::Armchair);
    pl.staff_visit(VisitKind::Hygiene, start, pl.b.now());
}

/// Medication at the resident's seat, never before the round time.
fn medication(pl: &mut Planner, round_s: u32) {
    let late = pl.mins((0, MED_LATE_MAX_MIN));
    let at = (round_s + late).max(pl.b.now());
    pl.stay_until(at);
    let d = pl.mins(MED_VISIT_MIN);
    pl.staff_visit(VisitKind::Medication, at, at + d);
    pl.stay(d);
}

/// Walk to the table to arrive by serving time, eat, and stay seated.
fn meal(pl: &mut Planner, m: &Meal) {
    let serve = m.at_s + pl.mins((0, MEAL_LATE_MAX_MIN));
    let leave = serve.saturating_sub(pl.walk_s(pl.at(), Place::DiningChair));
    pl.stay_until(leave);
    pl.walk_to(Place::DiningChair);
    pl.stay_until(serve);
    let start = pl.b.now();
    let help = pl.mins(MEAL_SERVE_MIN);
    pl.staff_visit(VisitKind::Meal, start, start + help);
    let eat = pl.mins(m.dur_min);
    pl.stay(eat);
}

/// Chair time after breakfast with a toilet visit; a routine staff check.
fn late_morning(pl: &mut Planner) {
    let sofa = pl.rng.gen_bool(MORNING_ON_SOFA_P);
    let seat = if sofa && !pl.p.armchair_by_day {
        Place::Sofa
    } else {
        Place::Armchair
    };
    pl.walk_to(seat);
    routine_check(pl, ROUTINE_MORNING_S);
    let at = pl.between(TOILET_MORNING_S.0, TOILET_MORNING_S.1);
    pl.stay_until(at);
    let d = pl.secs(super::TOILET_VISIT_S);
    pl.toilet(d);
}

/// A short nap after lunch, in bed or in the armchair.
fn nap(pl: &mut Planner) {
    let settle = pl.mins(NAP_SETTLE_MIN);
    if pl.rng.gen_bool(NAP_IN_BED_P) {
        pl.walk_to(Place::Bed);
        pl.lie_down(settle);
        let sleep = pl.mins(NAP_BED_MIN);
        pl.hold(S::LyingInBed, true, sleep);
        let wake = pl.mins(NAP_WAKE_MIN);
        pl.hold(S::LyingInBed, false, wake);
    } else {
        pl.walk_to(Place::Armchair);
        pl.stay(settle);
        let sleep = pl.mins(NAP_CHAIR_MIN);
        pl.hold(S::SittingInChair, true, sleep);
    }
}

/// Afternoon in a chair (the sofa, or the armchair for those who keep to the
/// bedroom): a family visit for some, a toilet visit, a staff check.
fn afternoon(pl: &mut Planner) {
    pl.walk_to(if pl.p.armchair_by_day {
        Place::Armchair
    } else {
        Place::Sofa
    });
    routine_check(pl, ROUTINE_AFTERNOON_S);
    if pl.p.family_visit {
        let at = pl
            .between(FAMILY_START_S.0, FAMILY_START_S.1)
            .max(pl.b.now());
        pl.stay_until(at);
        let d = pl.mins(FAMILY_MIN);
        let who = format!("family-{}", pl.p.number);
        pl.visit(VisitKind::Family, at, at + d, who);
        pl.stay(d);
    }
    let at = pl.between(TOILET_AFTERNOON_S.0, TOILET_AFTERNOON_S.1);
    pl.stay_until(at);
    let d = pl.secs(super::TOILET_VISIT_S);
    pl.toilet(d);
}

/// TV on the sofa after dinner, the evening medication, maybe a doze.
fn evening(pl: &mut Planner) {
    pl.walk_to(Place::Sofa);
    medication(pl, MED_EVENING_S);
    if pl.rng.gen_bool(DOZE_P) {
        let at = pl.between(DOZE_START_S.0, DOZE_START_S.1);
        pl.stay_until(at);
        let d = pl.mins(DOZE_MIN);
        pl.hold(S::SittingInChair, true, d);
    }
}

/// Evening care with staff, into bed, asleep until midnight.
fn bedtime(pl: &mut Planner) {
    let at = pl.between(BEDTIME_S.0, BEDTIME_S.1).max(pl.b.now());
    pl.stay_until(at);
    let wash = pl.mins(EVENING_BATHROOM_MIN);
    pl.bathroom_visit(wash);
    pl.walk_to(Place::Bed);
    let undress = pl.mins(UNDRESS_MIN);
    pl.stay(undress);
    pl.staff_visit(VisitKind::Hygiene, at, pl.b.now());
    let sit = pl.mins(SIT_IN_BED_MIN);
    pl.hold(S::SittingInBed, false, sit);
    let latency = pl.mins(SLEEP_LATENCY_MIN);
    pl.hold(S::LyingInBed, false, latency);
    pl.hold_until(S::LyingInBed, true, DAY_S);
}
