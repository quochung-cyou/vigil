//! Alarm rules over the day: each resident's per-second states go through the
//! on-device rules (vigil-care `CareEngine`, product code) unchanged.

use crate::residents::Profile;
use crate::timeline::{at, Span, DAY_S};
use vigil_care::{CareConfig, CareEngine, MonoS, Observation};
use vigil_contract::{CareEvent, EventKind};

/// Perception period fed to the rules over the day, seconds (the behaviour
/// model's resolution; the 0.5 s debounce then confirms a state after 1 s).
pub const STEP_S: u32 = 1;
/// Walker parked beside the bed, metres from the standing spot [D: staff
/// leave it within the 1 m rule].
pub const AID_BESIDE_BED_M: f32 = 0.5;

/// Where the resident's walking aid is, as the ceiling camera would measure it.
#[derive(Clone, Debug, Default)]
pub struct AidModel {
    /// Windows [start, end) in which the aid is parked away from the bed.
    pub away: Vec<(f64, f64)>,
    /// Distance from the bed while away, metres.
    pub away_m: f32,
}

impl AidModel {
    pub fn distance_m(&self, t_s: f64) -> f32 {
        if self.away.iter().any(|(a, b)| (*a..*b).contains(&t_s)) {
            self.away_m
        } else {
            AID_BESIDE_BED_M
        }
    }
}

/// The resident's alarm settings as their room node is provisioned: the
/// resident's commissioned alarm thresholds and the home's dispatch policy
/// (the demo home's file, vigil_world::demo_home) through the product's
/// mapping, with the resident's walking aid and the standard apartment's
/// exit zone. The day observes no positions, so the door rule never arms.
pub fn config(p: &Profile) -> CareConfig {
    vigil_world::demo_home::care_config(&p.id(), p.uses_walking_aid, &vigil_world::apartment::build())
}

/// Run the rules over [0, 86400) at `STEP_S` and return the alerts and
/// alarms (StateChanged Info events are dropped to keep the day file small).
/// Events inside `skip` are dropped: an episode supplies its own there.
pub fn run(
    p: &Profile,
    spans: &[Span],
    aid: &AidModel,
    skip: Option<(f64, f64)>,
) -> Vec<CareEvent> {
    let mut engine = CareEngine::new(config(p));
    let mut out = Vec::new();
    for t in (0..DAY_S).step_by(STEP_S as usize) {
        let t = t as f64;
        let obs = Observation {
            t: MonoS::new(t),
            clock_s: t as f32,
            state: at(spans, t).act.state,
            aid_distance_m: p.uses_walking_aid.then(|| aid.distance_m(t)),
            aid_distance_bound_m: None,
        };
        for a in engine.observe(&obs) {
            let skipped = skip.is_some_and(|(s, e)| (s..e).contains(&a.t.secs()));
            if a.kind == EventKind::StateChanged || skipped {
                continue;
            }
            out.push(CareEvent {
                // The day file keeps f32 seconds of the day.
                t: a.t.secs() as f32,
                kind: a.kind,
                severity: a.severity,
                resident_id: p.id(),
                source: p.node_id(),
                message: a.message,
                state: a.state,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::residents::roster;
    use crate::timeline::{hm, Act, Builder, Room};
    use vigil_core::care::Severity;
    use vigil_core::state::PersonState as S;

    /// The day's care rules are each resident's commissioned plan from the
    /// demo home's file, the one the wing's room nodes are provisioned with,
    /// not the product's defaults (the bathroom check was 20 min here, 10 min
    /// in the wing: audit A-07).
    #[test]
    fn the_day_runs_each_resident_s_commissioned_plan_from_the_demo_home() {
        let home = vigil_world::demo_home::home();
        for p in roster() {
            let t = home.thresholds(&p.id()).unwrap();
            let c = config(&p);
            assert_eq!(c.long_bathroom_s, t.long_bathroom_min * 60.0, "{}", p.id());
            assert_eq!((c.night_start_s, c.night_end_s), (21.0 * 3600.0, 7.0 * 3600.0), "{}", p.id());
            assert_eq!(c.uses_walking_aid, p.uses_walking_aid);
            assert_eq!(c.door.as_ref().map(|d| d.wander_risk), Some(t.wander_risk), "{}", p.id());
            assert_eq!(c.long_bathroom_s, 600.0, "{}: 10 min, as the wing's (A-07 settled in code; it was CareConfig's old 20-min default)", p.id());
        }
    }

    #[test]
    fn night_bed_exit_raises_the_product_alerts() {
        let p = &roster()[2];
        let mut b = Builder::new();
        b.hold_until(Act::asleep(S::LyingInBed, Room::Bedroom), hm(3, 0));
        b.hold(Act::awake(S::SittingOnBedEdge, Room::Bedroom), 30);
        b.hold(Act::awake(S::Standing, Room::Bedroom), 4);
        b.hold(Act::awake(S::WalkingWithAid, Room::Bedroom), 10);
        b.hold_until(Act::awake(S::InBathroom, Room::Bathroom), DAY_S);
        let spans = b.finish();
        let far = AidModel {
            away: vec![(0.0, hm(4, 0) as f64)],
            away_m: 1.7,
        };
        let ev = run(p, &spans, &far, None);
        let kinds: Vec<_> = ev.iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds[..3],
            [
                EventKind::SittingOnBedEdge,
                EventKind::AidOutOfReach,
                EventKind::BedExit
            ]
        );
        assert_eq!(ev[0].t, (hm(3, 0) + 1) as f32, "confirmed after 1 s");
        // The rest of the day in the bathroom raises the long-stay alert once.
        assert_eq!(
            ev.iter()
                .filter(|e| e.kind == EventKind::LongBathroomStay)
                .count(),
            1
        );
        assert!(ev.iter().all(|e| e.severity >= Severity::Alert));
        let skipped = run(p, &spans, &far, Some((hm(3, 0) as f64, hm(3, 1) as f64)));
        assert!(skipped
            .iter()
            .all(|e| e.kind == EventKind::LongBathroomStay));
    }
}
