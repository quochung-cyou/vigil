//! Movement primitives of the behaviour model: getting up, walking a route,
//! sitting, lying down, a toilet visit; plus visit bookkeeping.

use super::{mins, secs, staff, Schedule};
use crate::places::{FloorPlan, Place};
use crate::residents::Profile;
use crate::timeline::{Act, Builder};
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use vigil_contract::{Visit, VisitKind};
use vigil_core::state::PersonState as S;

/// Sitting up in bed before moving to the edge, seconds [D].
const SIT_UP_S: (u32, u32) = (10, 30);
/// Pause on the bed edge before standing, seconds [D: residents are taught to
/// sit a moment before standing to avoid dizziness].
const EDGE_BEFORE_STAND_S: (u32, u32) = (20, 90);
/// Sit-to-stand transfer, seconds [D: frail residents take 3-6 s; Teton
/// reports a 2.3 s baseline, docs/PLAN.md §3].
const STAND_UP_S: (u32, u32) = (3, 6);
/// Washing at the basin after the toilet, seconds [D: no source checked].
const BASIN_S: (u32, u32) = (20, 40);
/// On the bed edge after walking back, before lying down, seconds [D].
const EDGE_BEFORE_LYING_S: (u32, u32) = (20, 60);

pub struct Planner<'a> {
    pub b: Builder,
    pub rng: ChaCha8Rng,
    pub p: &'a Profile,
    fp: &'a FloorPlan,
    /// Where the resident is now.
    at: Place,
    /// Every arrival at a place: (seconds after midnight, place), from 00:00 in bed.
    arrivals: Vec<(u32, Place)>,
    visits: Vec<Visit>,
}

impl<'a> Planner<'a> {
    /// The day starts asleep in bed (the resident went to bed the evening before).
    pub fn new(p: &'a Profile, fp: &'a FloorPlan, seed: u64) -> Planner<'a> {
        Planner {
            b: Builder::new(),
            rng: ChaCha8Rng::seed_from_u64(seed),
            p,
            fp,
            at: Place::Bed,
            arrivals: vec![(0, Place::Bed)],
            visits: Vec::new(),
        }
    }

    pub fn finish(self) -> Schedule {
        let mut visits = self.visits;
        visits.sort_by(|a, b| a.start_s.total_cmp(&b.start_s));
        Schedule {
            spans: self.b.finish(),
            visits,
            arrivals: self.arrivals,
        }
    }

    pub fn at(&self) -> Place {
        self.at
    }

    pub fn secs(&mut self, r: (u32, u32)) -> u32 {
        secs(&mut self.rng, r.0, r.1)
    }

    pub fn mins(&mut self, r: (u32, u32)) -> u32 {
        mins(&mut self.rng, r.0, r.1)
    }

    /// Uniform count in [r.0, r.1].
    pub fn count(&mut self, r: (u32, u32)) -> u32 {
        secs(&mut self.rng, r.0, r.1)
    }

    /// Uniform time in [a_s, b_s].
    pub fn between(&mut self, a_s: u32, b_s: u32) -> u32 {
        secs(&mut self.rng, a_s, b_s)
    }

    fn walking(&self) -> S {
        if self.p.uses_walking_aid {
            S::WalkingWithAid
        } else {
            S::Walking
        }
    }

    /// What the resident does when settled at a place.
    pub fn settled(&self) -> Act {
        let room = self.at.room();
        Act::awake(
            match self.at {
                Place::Bed => S::SittingOnBedEdge,
                Place::Bathroom | Place::Basin => S::InBathroom,
                Place::Armchair | Place::Sofa | Place::DiningChair => S::SittingInChair,
                Place::RobotDock => S::Standing,
            },
            room,
        )
    }

    /// The walk between two places as this resident walks it: with their
    /// walker if they use one (a place to itself: none; a walk nobody
    /// makes fails loudly).
    fn route(&self, from: Place, to: Place) -> Option<&crate::places::WalkRoute> {
        (from != to).then(|| {
            self.fp
                .walk(self.p.uses_walking_aid, from, to)
                .unwrap_or_else(|| panic!("resident {}: no walk {from:?} -> {to:?} in the floor plan", self.p.number))
        })
    }

    /// Seconds a walk between two places takes at the resident's rates: the
    /// floor plan's walk, leg by leg, each leg to the second (vigil-wing
    /// walks the same segments at the same rates).
    pub fn walk_s(&self, from: Place, to: Place) -> u32 {
        self.route(from, to).map_or(0, |r| r.legs.iter().map(|l| self.leg_s(r, l)).sum())
    }

    fn leg_s(&self, route: &crate::places::WalkRoute, leg: &crate::places::WalkLeg) -> u32 {
        route.leg_s(leg, &self.p.rates()).round().max(1.0) as u32
    }

    /// Stay settled at the current place until `t_s`.
    pub fn stay_until(&mut self, t_s: u32) {
        let a = self.settled();
        self.b.hold_until(a, t_s);
    }

    /// Stay settled at the current place for `dur_s`.
    pub fn stay(&mut self, dur_s: u32) {
        let a = self.settled();
        self.b.hold(a, dur_s);
    }

    /// From lying or sitting to standing, through the bed edge when in bed.
    pub fn stand_up(&mut self) {
        let room = self.at.room();
        let last = self.b.last().map(|a| a.state);
        if last == Some(S::LyingInBed) {
            let d = self.secs(SIT_UP_S);
            self.b.hold(Act::awake(S::SittingInBed, room), d);
        }
        if matches!(last, Some(S::LyingInBed | S::SittingInBed)) {
            let d = self.secs(EDGE_BEFORE_STAND_S);
            self.b.hold(Act::awake(S::SittingOnBedEdge, room), d);
        }
        // In the bathroom at the toilet the resident is seated on it.
        let on_toilet = self.at == Place::Bathroom && self.b.last().map(|a| a.state) == Some(S::InBathroom);
        if on_toilet
            || matches!(
                self.b.last().map(|a| a.state),
                Some(S::SittingOnBedEdge | S::SittingInChair | S::SittingInBed)
            )
        {
            let d = self.secs(STAND_UP_S);
            self.b.hold(Act::awake(S::Standing, room), d);
        }
    }

    /// Get up if needed and walk the planned route to `to`, leg by leg.
    pub fn walk_to(&mut self, to: Place) {
        if to == self.at {
            return;
        }
        self.stand_up();
        let walking = self.walking();
        let legs: Vec<(crate::timeline::Room, u32)> = self.route(self.at, to).map_or(Vec::new(), |r| r.legs.iter().map(|l| (l.room, self.leg_s(r, l))).collect());
        for (room, d) in legs {
            self.b.hold(Act::awake(walking, room), d);
        }
        self.at = to;
        self.arrivals.push((self.b.now(), to));
    }

    /// A toilet visit from wherever the resident is, back to the same place.
    pub fn toilet(&mut self, dur_s: u32) {
        let back = self.at;
        self.bathroom_visit(dur_s);
        self.walk_to(back);
    }

    /// To the bathroom for `dur_s` there: seated on the toilet, then, for a
    /// resident without a walker, standing at the basin to wash (`BASIN_S`
    /// of the `dur_s`). A walker user stays at the toilet: the walker in
    /// front of them cannot reach the wall basin, and parking it beside them
    /// is not modelled [D] (docs/RESIDENTS.md).
    pub fn bathroom_visit(&mut self, dur_s: u32) {
        self.walk_to(Place::Bathroom);
        if self.p.uses_walking_aid {
            self.stay(dur_s);
            return;
        }
        let basin = self.secs(BASIN_S).min(dur_s / 2);
        self.stay(dur_s - basin);
        self.walk_to(Place::Basin);
        self.stay(basin);
    }

    /// At the bed: sit on the edge, then lie down (awake).
    pub fn lie_down(&mut self, awake_s: u32) {
        debug_assert_eq!(self.at, Place::Bed);
        let d = self.secs(EDGE_BEFORE_LYING_S);
        self.b
            .hold(Act::awake(S::SittingOnBedEdge, self.at.room()), d);
        self.b
            .hold(Act::awake(S::LyingInBed, self.at.room()), awake_s);
    }

    /// Hold an activity in the current place's room.
    pub fn hold(&mut self, state: S, asleep: bool, dur_s: u32) {
        let room = self.at.room();
        self.b.hold(
            Act {
                state,
                room,
                asleep,
            },
            dur_s,
        );
    }

    pub fn hold_until(&mut self, state: S, asleep: bool, t_s: u32) {
        let d = t_s.saturating_sub(self.b.now());
        self.hold(state, asleep, d);
    }

    /// Record a staff visit; the carer on duty at the start is the visitor.
    pub fn staff_visit(&mut self, kind: VisitKind, start_s: u32, end_s: u32) {
        let who = staff::on_duty(self.p.number, start_s);
        self.visit(kind, start_s, end_s, who);
    }

    pub fn visit(&mut self, kind: VisitKind, start_s: u32, end_s: u32, who: String) {
        if end_s > start_s {
            self.visits.push(Visit {
                start_s: start_s as f32,
                end_s: end_s as f32,
                resident_id: self.p.id(),
                kind,
                who,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::residents::roster;

    /// A toilet visit: seated on the toilet (InBathroom at Place::Bathroom),
    /// then up (Standing) before any walk; a resident without a walker then
    /// crosses to the basin and washes there, a walker user leaves from the
    /// toilet. The time in the bathroom is the visit's.
    #[test]
    fn a_toilet_visit_is_the_toilet_then_the_basin_for_a_resident_without_a_walker() {
        let apt = vigil_world::apartment::build();
        let fp = FloorPlan::new(&apt);
        let r = roster();
        for p in [&r[0], &r[1]] {
            let mut pl = Planner::new(p, &fp, 7);
            pl.toilet(300);
            // A day timeline must reach midnight (Builder::finish).
            pl.stay_until(crate::timeline::DAY_S);
            let sch = pl.finish();
            let places: Vec<Place> = sch.arrivals.iter().map(|a| a.1).collect();
            let want = if p.uses_walking_aid {
                vec![Place::Bed, Place::Bathroom, Place::Bed]
            } else {
                vec![Place::Bed, Place::Bathroom, Place::Basin, Place::Bed]
            };
            assert_eq!(places, want, "resident {}", p.number);
            let states: Vec<S> = sch.spans.iter().map(|s| s.act.state).collect();
            let first = states.iter().position(|&s| s == S::InBathroom).unwrap();
            assert_eq!(states[first + 1], S::Standing, "up from the toilet first: {states:?}");
            let in_bathroom: f64 = sch.spans.iter().filter(|s| s.act.state == S::InBathroom).map(|s| s.duration_s()).sum();
            assert!((in_bathroom - 300.0).abs() < 1e-9, "resident {}: {in_bathroom} s", p.number);
        }
    }
}
