//! Technical notices: equipment in the apartment that needs a carer, which is
//! not an alarm about the resident (#79, engineering review's decision).
//!
//! A robot response normally belongs to the alarm episode it serves
//! (`Episodes::on_response`). When none is open, a response that leaves the
//! robot needing staff would reach nobody. Such a response raises one notice
//! to staff instead:
//! - Alert severity: staff are told, without sound, as for a pendant fault
//!   (`devices`);
//! - from the room node, uplinked as its event (`CareRep::uplinks`);
//! - no episode: it is not fed to `Episodes::on_alert`, so it never opens or
//!   raises the resident's alarm, and the robot's mission is not sent it.
//!
//! Today the one such response is `RobotSafetyStop` (ledger N-30): the
//! robot's safety controller stopped it (a bumper, cliff or e-stop stop, or
//! a fault) while its mission wanted to move. A robot held so cannot reach
//! the next fall until the stop clears, and with no alarm open nobody else
//! is told, so staff must hear of it: as a staff notice, never a resident
//! alarm. During an alarm it is that episode's response, and no notice.
//!
//! The room node's care plan is told to staff the same way: a node that runs
//! on the product's default plan (crate::defaults) says so
//! (`care_not_provisioned`, or `care_plan_refused` for a plan it could not
//! run), and says so again once a commissioned plan replaces it
//! (`care_provisioned`). Neither is an alarm about the resident, and neither
//! is ever on a dispatch policy's list.

use crate::engine::Alert;
use vigil_core::care::{EventKind, Severity};
use vigil_core::time::MonoS;

/// The notice a robot response `kind` from `source` at `t` raises when no
/// alarm episode is open to record it on, if it is one that needs staff.
pub fn technical_notice(t: MonoS, kind: EventKind, source: &str) -> Option<Alert> {
    let message = match kind {
        EventKind::RobotSafetyStop => format!(
            "{source} stopped by its safety controller while it was moving: it cannot reach the resident until the stop clears. A carer must check the robot; the resident raised no alarm"
        ),
        _ => return None,
    };
    Some(Alert { t, kind, severity: Severity::Alert, message, state: None })
}

/// What a room node on the product's defaults does differently, as staff read
/// it: the trade (more calls) and the gap (no door alerts, ledger N-32).
pub const ON_DEFAULTS: &str = "Every alarm calls staff, and so does every alert but the walking aid's and a bed exit by day; a bed exit at night calls too: more calls than a commissioned care plan makes. The door alerts are off until the node is provisioned (it has no exit zones)";

/// The notice a room node raises once after it boots on the product's
/// default care plan (crate::defaults), until a Provision replaces it.
pub fn care_not_provisioned(t: MonoS) -> Alert {
    Alert {
        t,
        kind: EventKind::CareNotProvisioned,
        severity: Severity::Alert,
        message: format!("care not provisioned: running on product defaults. {ON_DEFAULTS}"),
        state: None,
    }
}

/// The notice for a care plan the node could not run (`why`): it keeps the
/// plan it had, which the notice names: the product defaults (`on_defaults`)
/// or the care plan it was provisioned with.
pub fn care_plan_refused(t: MonoS, why: &str, on_defaults: bool) -> Alert {
    let kept = if on_defaults {
        format!("keeping the product defaults. {ON_DEFAULTS}")
    } else {
        "keeping the care plan the room node was provisioned with".to_string()
    };
    Alert {
        t,
        kind: EventKind::CareNotProvisioned,
        severity: Severity::Alert,
        message: format!("care plan refused: {why}; {kept}"),
        state: None,
    }
}

/// The notice that a commissioned care plan replaced the one staff were told about.
pub fn care_provisioned(t: MonoS) -> Alert {
    Alert {
        t,
        kind: EventKind::CareProvisioned,
        severity: Severity::Info,
        message: "care provisioned: the room node runs the resident's commissioned care plan".into(),
        state: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_safety_stop_is_a_silent_notice_and_other_responses_are_not() {
        let n = technical_notice(MonoS::new(12.5), EventKind::RobotSafetyStop, "robot-3").expect("a safety stop needs staff");
        assert_eq!((n.t, n.kind, n.severity, n.state), (MonoS::new(12.5), EventKind::RobotSafetyStop, Severity::Alert, None));
        assert!(n.message.starts_with("robot-3 stopped by its safety controller"), "{}", n.message);
        for k in [EventKind::RobotDispatched, EventKind::RobotArrived, EventKind::RobotStoodDown, EventKind::RobotBreathingCheck] {
            assert_eq!(technical_notice(MonoS::new(1.0), k, "robot-3"), None, "{k:?}");
        }
    }

    #[test]
    fn the_care_plan_notices_are_silent_name_the_trade_and_the_gap_and_the_kept_plan() {
        let n = care_not_provisioned(MonoS::new(0.0));
        assert_eq!((n.kind, n.severity), (EventKind::CareNotProvisioned, Severity::Alert));
        assert!(n.message.starts_with("care not provisioned: running on product defaults"), "{}", n.message);
        assert!(n.message.contains("more calls") && n.message.contains("door alerts are off until the node is provisioned"), "{}", n.message);
        let kept = care_plan_refused(MonoS::new(3.0), "care plan: debounce_s 0 is not a positive number", false);
        assert_eq!((kept.kind, kept.severity), (EventKind::CareNotProvisioned, Severity::Alert));
        assert!(kept.message.starts_with("care plan refused: care plan: debounce_s 0") && kept.message.contains("; keeping the care plan the room node was provisioned with"));
        assert!(care_plan_refused(MonoS::new(3.0), "x", true).message.contains("; keeping the product defaults"));
        let p = care_provisioned(MonoS::new(4.0));
        assert_eq!((p.kind, p.severity), (EventKind::CareProvisioned, Severity::Info));
    }
}
