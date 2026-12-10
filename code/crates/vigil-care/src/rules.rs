//! Pure rules: which alerts a confirmed state transition raises.

use crate::config::CareConfig;
use vigil_core::care::{EventKind, Severity};
use vigil_core::state::PersonState as S;

/// What the rules need to know about one confirmed transition.
pub struct Transition {
    pub from: Option<S>,
    pub to: S,
    pub night: bool,
    pub aid_distance_m: Option<f32>,
    /// How far the true aid distance may be from `aid_distance_m`, m (the
    /// perceived walker position's error bound). None: no bound is known
    /// and the distance is taken as it is.
    pub aid_distance_bound_m: Option<f32>,
}

/// The aid may be out of reach: the distance is beyond the reach, or short of
/// it by less than the estimate's error bound. A low-confidence estimate can
/// raise the alert but cannot clear one within its bound.
pub fn aid_may_be_out_of_reach(cfg: &CareConfig, d: f32, bound_m: Option<f32>) -> bool {
    d + bound_m.unwrap_or(0.0).max(0.0) > cfg.aid_reach_m
}

pub fn in_bed(s: S) -> bool {
    matches!(s, S::LyingInBed | S::SittingInBed | S::SittingOnBedEdge)
}

pub fn on_floor(s: S) -> bool {
    matches!(s, S::LyingOnFloor | S::SittingOnFloor)
}

/// The camera has seen the person in a posture off the floor. Out of view,
/// in the bathroom or in a common area (states inferred from where the
/// person was last seen) say nothing about whether a fallen person got up,
/// and kneeling is still at floor level.
pub fn seen_off_floor(s: S) -> bool {
    matches!(
        s,
        S::LyingInBed
            | S::SittingInBed
            | S::SittingOnBedEdge
            | S::SittingInChair
            | S::SittingInWheelchair
            | S::Standing
            | S::WalkingWithAid
            | S::Walking
    )
}

/// Alerts for a transition, highest severity last.
pub fn alerts_for(cfg: &CareConfig, tr: &Transition) -> Vec<(EventKind, Severity, String)> {
    let mut out = vec![(
        EventKind::StateChanged,
        Severity::Info,
        format!("{:?}", tr.to),
    )];
    match tr.to {
        // Getting up: onto the edge from lying or sitting in bed. Coming to the
        // edge from standing or walking is getting into bed (bedtime, back from
        // the bathroom), which no carer needs to be told about.
        S::SittingOnBedEdge if tr.night && tr.from.is_some_and(|f| matches!(f, S::LyingInBed | S::SittingInBed)) => {
            out.push((
                EventKind::SittingOnBedEdge,
                Severity::Alert,
                "Sitting on the bed edge at night".into(),
            ));
            if cfg.uses_walking_aid {
                let bound = tr.aid_distance_bound_m;
                if let Some(d) = tr.aid_distance_m.filter(|d| aid_may_be_out_of_reach(cfg, *d, bound)) {
                    let text = match bound.filter(|b| *b > 0.0) {
                        Some(b) => format!("Walking aid {d:.1} m (± {b:.1} m) from the bed"),
                        None => format!("Walking aid {d:.1} m from the bed"),
                    };
                    out.push((EventKind::AidOutOfReach, Severity::Alert, text));
                }
            }
        }
        S::Standing | S::Walking | S::WalkingWithAid if tr.from.is_some_and(in_bed) => {
            out.push((EventKind::BedExit, Severity::Alert, "Out of bed".into()));
        }
        _ => {}
    }
    if tr.to == S::Walking && cfg.uses_walking_aid {
        out.push((
            EventKind::WalkingWithoutAid,
            Severity::Alarm,
            "Walking without the walking aid".into(),
        ));
    }
    if on_floor(tr.to) && !tr.from.is_some_and(on_floor) {
        out.push((
            EventKind::Fall,
            Severity::Alarm,
            "On the floor: possible fall".into(),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(v: &[(EventKind, Severity, String)]) -> Vec<EventKind> {
        v.iter().map(|a| a.0).collect()
    }

    #[test]
    fn bed_edge_at_night_with_far_aid() {
        let tr = Transition {
            from: Some(S::SittingInBed),
            to: S::SittingOnBedEdge,
            night: true,
            aid_distance_m: Some(1.6),
            aid_distance_bound_m: None,
        };
        let k = kinds(&alerts_for(&CareConfig::product_defaults(), &tr));
        assert_eq!(
            k,
            vec![
                EventKind::StateChanged,
                EventKind::SittingOnBedEdge,
                EventKind::AidOutOfReach
            ]
        );
    }

    #[test]
    fn getting_into_bed_is_not_a_bed_edge_alert() {
        for from in [S::Standing, S::Walking, S::WalkingWithAid] {
            let tr = Transition { from: Some(from), to: S::SittingOnBedEdge, night: true, aid_distance_m: Some(0.3), aid_distance_bound_m: None };
            assert_eq!(kinds(&alerts_for(&CareConfig::product_defaults(), &tr)), vec![EventKind::StateChanged], "from {from:?}");
        }
    }

    #[test]
    fn bed_edge_by_day_is_info_only() {
        let tr = Transition {
            from: Some(S::SittingInBed),
            to: S::SittingOnBedEdge,
            night: false,
            aid_distance_m: Some(1.6),
            aid_distance_bound_m: None,
        };
        assert_eq!(
            kinds(&alerts_for(&CareConfig::product_defaults(), &tr)),
            vec![EventKind::StateChanged]
        );
    }

    #[test]
    fn fall_and_walking_without_aid_are_alarms() {
        let c = CareConfig::product_defaults();
        let f = alerts_for(
            &c,
            &Transition {
                from: Some(S::WalkingWithAid),
                to: S::LyingOnFloor,
                night: true,
                aid_distance_m: None,
                aid_distance_bound_m: None,
            },
        );
        assert!(f
            .iter()
            .any(|a| a.0 == EventKind::Fall && a.1 == Severity::Alarm));
        let w = alerts_for(
            &c,
            &Transition {
                from: Some(S::SittingOnBedEdge),
                to: S::Walking,
                night: true,
                aid_distance_m: None,
                aid_distance_bound_m: None,
            },
        );
        assert!(w
            .iter()
            .any(|a| a.0 == EventKind::WalkingWithoutAid && a.1 == Severity::Alarm));
        assert!(w.iter().any(|a| a.0 == EventKind::BedExit));
    }

    #[test]
    fn staying_on_the_floor_does_not_repeat_the_fall() {
        let tr = Transition {
            from: Some(S::LyingOnFloor),
            to: S::SittingOnFloor,
            night: true,
            aid_distance_m: None,
            aid_distance_bound_m: None,
        };
        assert!(!kinds(&alerts_for(&CareConfig::product_defaults(), &tr)).contains(&EventKind::Fall));
    }

    /// A low-confidence aid distance just inside the reach does not clear the
    /// alert: the true distance may be beyond it. A sure estimate at the same
    /// distance, or one with no bound, is within reach; the low-confidence one
    /// stops alerting only once it is within reach by more than its bound.
    #[test]
    fn a_low_confidence_aid_just_inside_the_reach_still_alerts() {
        let c = CareConfig::product_defaults();
        let alerts = |d: f32, bound: Option<f32>| {
            let tr = Transition {
                from: Some(S::LyingInBed),
                to: S::SittingOnBedEdge,
                night: true,
                aid_distance_m: Some(d),
                aid_distance_bound_m: bound,
            };
            kinds(&alerts_for(&c, &tr)).contains(&EventKind::AidOutOfReach)
        };
        let inside = c.aid_reach_m - 0.05;
        assert!(alerts(inside, Some(0.63)), "low confidence, just inside: stands");
        assert!(!alerts(inside, Some(0.02)), "sure, just inside: within reach");
        assert!(!alerts(inside, None), "no bound: as before");
        assert!(alerts(c.aid_reach_m + 0.05, Some(0.63)), "low confidence, beyond: raises");
        assert!(!alerts(c.aid_reach_m - 0.70, Some(0.63)), "inside by more than the bound: within reach");
        let text = alerts_for(
            &c,
            &Transition {
                from: Some(S::LyingInBed),
                to: S::SittingOnBedEdge,
                night: true,
                aid_distance_m: Some(inside),
                aid_distance_bound_m: Some(0.63),
            },
        );
        assert!(text.iter().any(|a| a.2 == "Walking aid 0.9 m (± 0.6 m) from the bed"), "{text:?}");
    }
}
