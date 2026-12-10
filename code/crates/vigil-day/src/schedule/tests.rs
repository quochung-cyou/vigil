use super::*;
use crate::places::FloorPlan;
use crate::residents::roster;
use crate::timeline::{at, coverage_error, hm, Room, DAY_S};
use std::sync::OnceLock;
use vigil_contract::VisitKind;
use vigil_core::state::PersonState as S;

fn floor_plan() -> &'static FloorPlan {
    static FP: OnceLock<FloorPlan> = OnceLock::new();
    FP.get_or_init(|| FloorPlan::new(&vigil_world::apartment::build()))
}

const EPISODE: Reserved = Reserved {
    start_s: 7800,
    end_s: 8220,
};

/// Every resident's schedule for a few seeds, resident 1 with the episode window.
fn all_schedules() -> Vec<(u32, Schedule)> {
    let mut v = Vec::new();
    for seed in [1u64, 2, 3, 42, 2026] {
        for p in roster() {
            let reserved = (p.number == 1).then_some(EPISODE);
            v.push((
                p.number,
                build(&p, floor_plan(), reserved, seed * 100 + p.number as u64),
            ));
        }
    }
    v
}

#[test]
fn covers_the_whole_day_without_gaps_or_overlaps() {
    for (n, s) in all_schedules() {
        let iv = s.spans.iter().map(|s| (s.start_s, s.end_s));
        assert_eq!(coverage_error(iv, 0.0, DAY_S as f64), None, "resident {n}");
        // Whole seconds (1 s resolution) and merged neighbours.
        for w in s.spans.windows(2) {
            assert_eq!(w[0].end_s.fract(), 0.0);
            assert_ne!(
                w[0].act, w[1].act,
                "resident {n}: unmerged spans at {}",
                w[0].end_s
            );
        }
    }
}

#[test]
fn routines_happen_at_care_home_times() {
    let in_living_chair = |s: &Schedule, t: u32| {
        let a = at(&s.spans, t as f64).act;
        a.state == S::SittingInChair && a.room == Room::Living
    };
    for (n, s) in all_schedules() {
        // Asleep in bed early in the night and just before midnight.
        for t in [hm(0, 10), hm(23, 59)] {
            let a = at(&s.spans, t as f64).act;
            assert!(
                a.asleep && a.state == S::LyingInBed,
                "resident {n} at {t}: {a:?}"
            );
        }
        // At the table during each meal: after the latest serving time (10 min
        // late, or breakfast after a late morning care) and before the
        // earliest end (served on time, shortest meal).
        for meal in [hm(8, 30), hm(12, 50), hm(18, 20)] {
            assert!(
                in_living_chair(&s, meal),
                "resident {n} not at a meal at {meal}"
            );
        }
        let visits = |k: VisitKind| s.visits.iter().filter(|v| v.kind == k).collect::<Vec<_>>();
        let meds = visits(VisitKind::Medication);
        assert_eq!(meds.len(), 2, "resident {n}");
        assert!((hm(8, 0)..hm(8, 45)).contains(&(meds[0].start_s as u32)));
        assert!((hm(20, 0)..hm(20, 15)).contains(&(meds[1].start_s as u32)));
        assert_eq!(visits(VisitKind::Meal).len(), 3);
        let hygiene = visits(VisitKind::Hygiene);
        assert_eq!(hygiene.len(), 2, "morning and evening care");
        assert!((hm(7, 15)..hm(7, 50)).contains(&(hygiene[0].start_s as u32)));
        assert!((hm(21, 30)..hm(22, 31)).contains(&(hygiene[1].start_s as u32)));
        for v in &s.visits {
            assert!(v.end_s > v.start_s && v.end_s <= DAY_S as f32);
        }
        // Up and about in the afternoon.
        assert!(!at(&s.spans, hm(17, 30) as f64).act.asleep);
    }
}

#[test]
fn walkers_always_walk_with_the_aid() {
    let people = roster();
    for (n, s) in all_schedules() {
        let aid = people[n as usize - 1].uses_walking_aid;
        for sp in &s.spans {
            if aid {
                assert_ne!(sp.act.state, S::Walking, "resident {n}");
            } else {
                assert_ne!(sp.act.state, S::WalkingWithAid, "resident {n}");
            }
        }
    }
}

#[test]
fn episode_window_is_kept_in_bed() {
    for (n, s) in all_schedules().into_iter().filter(|(n, _)| *n == 1) {
        // Asleep up to the window, in bed inside it, lying awake after it.
        let before = at(&s.spans, EPISODE.start_s as f64 - 1.0).act;
        assert!(before.asleep && before.state == S::LyingInBed, "{before:?}");
        for t in EPISODE.start_s..EPISODE.end_s + 60 {
            assert_eq!(
                at(&s.spans, t as f64).act.state,
                S::LyingInBed,
                "resident {n} at {t}"
            );
        }
        // The walker is parked away from the night round until the episode:
        // no bed-edge sitting in that time (it would see the walker away).
        let round = night_round_start_s(1) as f64;
        let away =
            |sp: &crate::timeline::Span| sp.end_s > round || sp.start_s < EPISODE.start_s as f64;
        let edge = s
            .spans
            .iter()
            .any(|sp| sp.act.state == S::SittingOnBedEdge && away(sp));
        assert!(
            !edge,
            "resident 1 sits on the bed edge while the walker is away"
        );
    }
}

#[test]
fn same_seed_same_day() {
    let p = &roster()[3];
    let a = build(p, floor_plan(), None, 9);
    let b = build(p, floor_plan(), None, 9);
    assert_eq!(a.spans, b.spans);
    assert_eq!(a.visits, b.visits);
    let c = build(p, floor_plan(), None, 10);
    assert_ne!(a.spans, c.spans);
}
