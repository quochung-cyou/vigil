//! Night: sleep from midnight to the morning wake-up with brief awakenings
//! and toilet trips, the reserved episode window, and the staff night round.

use super::planner::Planner;
use super::Reserved;
use crate::places::Place;
use crate::timeline::{hm, Act, Room};
use rand::Rng;
use vigil_contract::VisitKind;
use vigil_core::state::PersonState as S;

/// Morning wake-up time [D].
const WAKE_S: (u32, u32) = (hm(6, 30), hm(7, 15));
/// Night events happen from 00:30 [D] ...
const EVENTS_FROM_S: u32 = hm(0, 30);
/// ... and end at least this long before the morning wake-up, seconds [D].
const EVENTS_END_BEFORE_WAKE_S: u32 = 30 * 60;
/// Minimum time asleep between two night events, seconds [D].
const MIN_GAP_S: u32 = 40 * 60;
/// Toilet trips per night as a cumulative distribution [D: nocturia, one or
/// more voids a night, is common past 70]: 0 (20 %), 1 (50 %), 2 (30 %).
const TRIP_COUNT_CDF: [(f64, u32); 3] = [(0.2, 0), (0.7, 1), (1.0, 2)];
/// Brief awakenings in bed without getting up, per night [D].
const AWAKENINGS: (u32, u32) = (1, 3);
/// Awake time of a brief awakening, minutes [D].
const AWAKENING_MIN: (u32, u32) = (2, 12);
/// Lying awake after a toilet trip before sleep resumes, minutes [D].
const AWAKE_AFTER_TRIP_MIN: (u32, u32) = (5, 20);
/// Lying awake after the 02:10 episode (fall, staff help), minutes [D].
const AWAKE_AFTER_EPISODE_MIN: (u32, u32) = (15, 25);
/// Upper bound of the getting-up and lying-down pauses around a trip,
/// seconds: sit up 30 + bed edge 90 + stand 6 + bed edge on return 60
/// (the maxima in planner.rs).
const TRIP_TRANSFERS_MAX_S: u32 = 30 + 90 + 6 + 60;
/// Staff night round: one look-in per room from 23:00, rooms 2 min apart [D].
const NIGHT_ROUND_S: u32 = hm(23, 0);
const NIGHT_ROUND_STAGGER_S: u32 = 120;
/// Length of a night-round look-in, seconds [D].
const NIGHT_ROUND_LOOK_S: (u32, u32) = (40, 90);

const ASLEEP: Act = Act::asleep(S::LyingInBed, Room::Bedroom);

#[derive(Clone, Copy, Debug)]
enum Event {
    /// Awake in bed, then asleep again.
    Awakening { awake_s: u32 },
    /// To the bathroom and back, then lying awake.
    Trip { toilet_s: u32, awake_after_s: u32 },
}

/// Sleep from 00:00 to the morning wake-up, with the night's events. The
/// timeline ends asleep in bed at the wake-up time.
pub fn sleep_until_wake(pl: &mut Planner, reserved: Option<Reserved>) {
    let wake = pl.between(WAKE_S.0, WAKE_S.1);
    let end = wake - EVENTS_END_BEFORE_WAKE_S;
    let events = draw_events(pl, end);
    let mut reserved = reserved;
    let mut last_end: Option<u32> = None;
    for (at, ev) in events {
        if let Some(r) = reserved.filter(|r| r.start_s <= at) {
            hold_reserved(pl, r);
            reserved = None;
            last_end = Some(pl.b.now());
        }
        // A trip before the episode would leave the walker by the bed, but the
        // episode starts with it out of reach: trips come after the episode.
        if matches!(ev, Event::Trip { .. }) && reserved.is_some() {
            continue;
        }
        let start = last_end.map_or(at, |e| at.max(e + MIN_GAP_S));
        let limit = reserved.map_or(end, |r| r.start_s.saturating_sub(MIN_GAP_S));
        if start + max_duration_s(pl, ev) > limit {
            continue;
        }
        pl.b.hold_until(ASLEEP, start);
        perform(pl, ev);
        last_end = Some(pl.b.now());
    }
    if let Some(r) = reserved {
        hold_reserved(pl, r);
    }
    pl.b.hold_until(ASLEEP, wake);
}

fn draw_events(pl: &mut Planner, end: u32) -> Vec<(u32, Event)> {
    let u: f64 = pl.rng.gen();
    let trips = TRIP_COUNT_CDF
        .iter()
        .find(|(p, _)| u < *p)
        .map_or(0, |(_, n)| *n);
    let awakenings = pl.count(AWAKENINGS);
    let mut events = Vec::new();
    for i in 0..trips + awakenings {
        let at = pl.between(EVENTS_FROM_S, end);
        let ev = if i < trips {
            Event::Trip {
                toilet_s: pl.secs(super::TOILET_VISIT_S),
                awake_after_s: pl.mins(AWAKE_AFTER_TRIP_MIN),
            }
        } else {
            Event::Awakening {
                awake_s: pl.mins(AWAKENING_MIN),
            }
        };
        events.push((at, ev));
    }
    events.sort_by_key(|e| e.0);
    events
}

/// Longest time an event can take (the transfers are drawn when performed).
fn max_duration_s(pl: &Planner, ev: Event) -> u32 {
    match ev {
        Event::Awakening { awake_s } => awake_s,
        Event::Trip {
            toilet_s,
            awake_after_s,
        } => {
            // Without a walker the return may start at the basin
            // (`Planner::bathroom_visit`); a walker user leaves from the toilet.
            let back = if pl.p.uses_walking_aid {
                pl.walk_s(Place::Bathroom, Place::Bed)
            } else {
                pl.walk_s(Place::Bathroom, Place::Basin) + pl.walk_s(Place::Bathroom, Place::Bed).max(pl.walk_s(Place::Basin, Place::Bed))
            };
            TRIP_TRANSFERS_MAX_S + pl.walk_s(Place::Bed, Place::Bathroom) + toilet_s + back + awake_after_s
        }
    }
}

fn perform(pl: &mut Planner, ev: Event) {
    match ev {
        Event::Awakening { awake_s } => pl.hold(S::LyingInBed, false, awake_s),
        Event::Trip {
            toilet_s,
            awake_after_s,
        } => {
            pl.bathroom_visit(toilet_s);
            pl.walk_to(Place::Bed);
            pl.lie_down(awake_after_s);
        }
    }
}

/// Asleep until the window, a placeholder inside it (replaced by the
/// episode's own states), then lying awake after it.
fn hold_reserved(pl: &mut Planner, r: Reserved) {
    pl.b.hold_until(ASLEEP, r.start_s);
    pl.hold_until(S::LyingInBed, false, r.end_s);
    let awake = pl.mins(AWAKE_AFTER_EPISODE_MIN);
    pl.hold(S::LyingInBed, false, awake);
}

/// The night carer looks in on each room once from 23:00 (a visit record;
/// the resident is in bed and does not change state).
pub fn night_round(pl: &mut Planner) {
    let start = night_round_start_s(pl.p.number);
    let d = pl.secs(NIGHT_ROUND_LOOK_S);
    pl.staff_visit(VisitKind::Routine, start, start + d);
}

/// When the night round looks in on a room (1-based).
pub fn night_round_start_s(room: u32) -> u32 {
    NIGHT_ROUND_S + room.saturating_sub(1) * NIGHT_ROUND_STAGGER_S
}
