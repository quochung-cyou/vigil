//! Which raising alerts call staff, and how: the home's commissioned
//! dispatch policy (the site's Dispatch policy item, signed off by the
//! home's admin; vigil-contract `DispatchPolicyValue`), applied per alert.
//!
//! - an Alarm always calls staff;
//! - an Alert calls staff when its kind is one the home listed
//!   (`call_staff_for`);
//! - a bed exit inside the resident's own night window also calls staff
//!   when the resident's care plan asks for it (the nurse-signed alarm
//!   thresholds' per-resident flag, `ResidentAt::bed_exit_call_at_night`);
//! - Info is logged only: it never calls (and opens no episode).
//!
//! The episode that a calling alert opens or joins records the call: when,
//! for which alert, and the policy's assignment (crate::episode). An
//! unacknowledged call escalates after the policy's `escalate_after_s`.

use vigil_core::care::{EventKind, Severity};

/// Who is called (vigil-contract `Assignment`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum Assignment {
    /// The nearest free carer (needs staff locations).
    NearestFree,
    /// Every carer on shift is notified; the first to acknowledge takes it.
    NotifyAll,
}

/// The home's dispatch policy as commissioned (vigil-contract `DispatchPolicyValue`).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct DispatchPolicy {
    /// Alert kinds that call staff (every Alarm always does).
    pub call_staff_for: Vec<EventKind>,
    pub assignment: Assignment,
    /// An unacknowledged call escalates to the next carer after this long, s.
    pub escalate_after_s: f32,
}

impl DispatchPolicy {
    /// Why the policy cannot be applied, if it cannot: the escalation time is
    /// a positive number of seconds (the cloud refuses anything else).
    pub fn problem(&self) -> Option<String> {
        (!(self.escalate_after_s.is_finite() && self.escalate_after_s > 0.0))
            .then(|| format!("dispatch policy: escalate_after_s {} is not a positive number of seconds", self.escalate_after_s))
    }
}

/// What the decision needs to know about the resident when the alert was raised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResidentAt {
    /// The resident's care plan calls staff to their bed exit at night
    /// (vigil-contract `AlarmThresholdsValue::bed_exit_call_at_night`).
    pub bed_exit_call_at_night: bool,
    /// The alert was raised inside the resident's own night window
    /// (`CareConfig::is_night` at the observation's clock).
    pub night: bool,
}

/// Does this raising alert call staff under the home's policy?
pub fn calls_staff(policy: &DispatchPolicy, kind: EventKind, severity: Severity, resident: ResidentAt) -> bool {
    match severity {
        Severity::Alarm => true,
        // Logged only (vigil_core::care::Severity::Info).
        Severity::Info => false,
        Severity::Alert => {
            policy.call_staff_for.contains(&kind)
                || (kind == EventKind::BedExit && resident.bed_exit_call_at_night && resident.night)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use EventKind as K;
    use Severity as S;

    fn policy(call_staff_for: Vec<EventKind>) -> DispatchPolicy {
        DispatchPolicy { call_staff_for, assignment: Assignment::NearestFree, escalate_after_s: 120.0 }
    }

    const PLAIN: ResidentAt = ResidentAt { bed_exit_call_at_night: false, night: true };

    #[test]
    fn a_listed_kind_calls_an_unlisted_one_does_not_and_an_alarm_always_does() {
        let p = policy(vec![K::LongBathroomStay, K::AidOutOfReach]);
        assert!(calls_staff(&p, K::LongBathroomStay, S::Alert, PLAIN));
        assert!(calls_staff(&p, K::AidOutOfReach, S::Alert, PLAIN), "listed by the home");
        assert!(!calls_staff(&p, K::SittingOnBedEdge, S::Alert, PLAIN), "not listed");
        assert!(!calls_staff(&p, K::AtApartmentDoor, S::Alert, PLAIN), "not listed");
        let none = policy(Vec::new());
        for k in [K::Fall, K::WalkingWithoutAid, K::LeftApartment, K::ECall, K::BedExit] {
            assert!(calls_staff(&none, k, S::Alarm, PLAIN), "{k:?}: an Alarm always calls, listed or not");
        }
        assert!(!calls_staff(&p, K::LongBathroomStay, S::Info, PLAIN), "Info is logged only");
    }

    #[test]
    fn a_night_bed_exit_calls_only_for_a_resident_whose_care_plan_asks_and_never_by_day() {
        let p = policy(vec![K::LongBathroomStay]);
        let flagged = |night| ResidentAt { bed_exit_call_at_night: true, night };
        let plain = |night| ResidentAt { bed_exit_call_at_night: false, night };
        assert!(calls_staff(&p, K::BedExit, S::Alert, flagged(true)), "flagged, at night");
        assert!(!calls_staff(&p, K::BedExit, S::Alert, flagged(false)), "flagged, by day");
        assert!(!calls_staff(&p, K::BedExit, S::Alert, plain(true)), "not flagged, at night");
        assert!(!calls_staff(&p, K::BedExit, S::Alert, plain(false)), "not flagged, by day");
        // The flag is about the bed exit only.
        assert!(!calls_staff(&p, K::SittingOnBedEdge, S::Alert, flagged(true)));
        // A home that lists BedExit calls staff to every resident's, day or night.
        let all = policy(vec![K::BedExit]);
        assert!(calls_staff(&all, K::BedExit, S::Alert, plain(false)));
    }

    #[test]
    fn an_escalation_time_that_is_not_a_positive_number_is_a_problem() {
        assert!(policy(Vec::new()).problem().is_none());
        for s in [0.0, -5.0, f32::NAN, f32::INFINITY] {
            assert!(DispatchPolicy { escalate_after_s: s, ..policy(Vec::new()) }.problem().is_some(), "{s}");
        }
    }
}
