//! The product's default care plan: what a room node's care rules run on from
//! boot until it is provisioned with a resident's commissioned care plan
//! (vigil-nodes `CareReq::Provision`). Boot state is a documented
//! product-default care plan, not a simulation stand-in; staff are told;
//! commissioning replaces it (engineering review's ruling on N-24, 2026-11-15).
//!
//! This is the one table: every value below is [D] or [T] with its source,
//! and `SOURCES` lists them, one entry per value. vigil-nodes builds the
//! node's boot plan from it through the same function as a commissioned plan
//! (`CarePlanMsg::product_defaults`, through `CarePlanMsg::commissioned`), and
//! fills a commissioned plan's optional values (debounce, aid reach, door
//! dwell) from it, each by name.
//!
//! Where the defaults cannot know the resident they lean toward calling staff:
//! every Alarm calls; every Alert the care rules raise calls, but the walking
//! aid out of reach, which stays a silent Alert, and the bed exit; and a bed
//! exit calls inside the night window (the resident's risk is unknown, so
//! they are treated as at risk), by the bed-exit flag, not by the list.
//!
//! The trade: an unprovisioned room node calls staff more often than a
//! commissioned care plan would. It tells staff it runs on these defaults
//! (`EventKind::CareNotProvisioned`, a silent Alert) until a Provision
//! replaces them.
//!
//! The gap (ledger N-32): an unprovisioned node has no site map, so no exit
//! zones, and the door rule cannot run. The door alerts are off until the node
//! is provisioned; the notice says so.

use crate::dispatch::Assignment;
use vigil_core::care::EventKind;

/// Night window start, wall-clock seconds after midnight: 21:00 [D].
pub const DEFAULT_NIGHT_START_S: f32 = 21.0 * 3600.0;
/// Night window end: 07:00 [D] (see `SOURCES`).
pub const DEFAULT_NIGHT_END_S: f32 = 7.0 * 3600.0;
/// A new state must hold this long before it counts, s [D].
pub const DEFAULT_DEBOUNCE_S: f32 = 0.5;
/// The walking aid counts as out of reach beyond this distance from the bed, m [T: 1 m rule].
pub const DEFAULT_AID_REACH_M: f32 = 1.0;
/// Bathroom stays longer than this raise an alert, s [D].
pub const DEFAULT_LONG_BATHROOM_S: f32 = 600.0;
/// The resident is treated as a walking-aid user (the aid rules run) [D].
pub const DEFAULT_USES_WALKING_AID: bool = true;
/// The resident is treated as a wander risk [D].
pub const DEFAULT_WANDER_RISK: bool = true;
/// A bed exit at night calls staff [D].
pub const DEFAULT_BED_EXIT_CALL_AT_NIGHT: bool = true;
/// The door alert is off: there are no exit zones to watch (ledger N-32).
pub const DEFAULT_APARTMENT_DOOR_ALERT: bool = false;
/// At the door this long raises "At a door out of the apartment", s [D].
pub const DEFAULT_EXIT_DWELL_S: f32 = 10.0;
/// The Alert kinds that call staff (every Alarm always does; a bed exit
/// calls at night by `DEFAULT_BED_EXIT_CALL_AT_NIGHT`) [D].
pub const DEFAULT_CALL_STAFF_FOR: [EventKind; 6] = [
    EventKind::SittingOnBedEdge,
    EventKind::LongBathroomStay,
    EventKind::AtApartmentDoor,
    EventKind::LeftApartment,
    EventKind::PendantNotHeard,
    EventKind::PendantLowBattery,
];
/// Who is called: every carer on shift [D].
pub const DEFAULT_ASSIGNMENT: Assignment = Assignment::NotifyAll;
/// An unacknowledged call escalates to the next carer after this long, s [D].
pub const DEFAULT_ESCALATE_AFTER_S: f32 = 120.0;
/// Confirmed in bed this long, with no new alert, closes an Alert-only
/// episode, s [D]. The same for every plan: no care plan sets it.
pub const AUTO_RESOLVE_S: f32 = 60.0;
/// The care plan reference the default plan carries.
pub const DEFAULT_CARE_PLAN_REF: &str = "product defaults: the room node is not provisioned with a care plan";

/// Where each value comes from, by its name above.
pub const SOURCES: [(&str, &str); 15] = [
    (
        "DEFAULT_NIGHT_START_S",
        "[D] 21:00: the product's night window before the defaults table (CareConfig's old default, 21:00 to 07:00), which every simulated room node ran with and the demo home commissioned for all eight residents (vigil-world demo_home.json nightStart).",
    ),
    ("DEFAULT_NIGHT_END_S", "[D] 07:00: see DEFAULT_NIGHT_START_S."),
    ("DEFAULT_DEBOUNCE_S", "[D] 0.5 s: CareConfig's old default; the demo home leaves it to the product (debounceS null)."),
    (
        "DEFAULT_AID_REACH_M",
        "[T] 1.0 m: the 1 m rule (docs/PLAN.md §3, 'aid > 1 m from bed'); the demo home leaves it to the product (aidReachM null).",
    ),
    (
        "DEFAULT_LONG_BATHROOM_S",
        "[D] 600 s (10 min): not quieter than the demo home, which commissions 10 min for every resident (demo_home.json longBathroomMin, from the wing's care plans, ledger A-07). CareConfig's old 20-min default is not used: the defaults must not be quieter than the commissioned demo (engineering review's ruling 2).",
    ),
    (
        "DEFAULT_USES_WALKING_AID",
        "[D] true: the resident is unknown, so treated as an aid user, which turns the aid rules on (walking without the aid is an Alarm); CareConfig's old default.",
    ),
    (
        "DEFAULT_WANDER_RISK",
        "[D] true: the resident's risk is unknown, so treated as at risk (ruling 2). Without exit zones it raises nothing (DEFAULT_APARTMENT_DOOR_ALERT).",
    ),
    (
        "DEFAULT_BED_EXIT_CALL_AT_NIGHT",
        "[D] true: a bed exit inside the night window calls staff, as for the demo home's wander-risk resident (demo_home.json bedExitCallAtNight); the resident's risk is unknown (ruling 2).",
    ),
    (
        "DEFAULT_APARTMENT_DOOR_ALERT",
        "false: the door rule needs the site map's exit zones, which only a Provision brings (CarePlanMsg::commissioned refuses the door alert without them; on a real RCU the zones come with the device-side provisioning fetcher, ledger N-32). The one value quieter than the demo home (apartmentDoorAlert true): a stated gap, an instance of N-32.",
    ),
    ("DEFAULT_EXIT_DWELL_S", "[D] 10 s: the door rule's dwell; the demo home leaves it to the product (exitDwellS null)."),
    (
        "DEFAULT_CALL_STAFF_FOR",
        "[D] every Alert kind the care rules raise into an episode, but AidOutOfReach and BedExit (ruling 2: Alerts call unless a source says otherwise). AidOutOfReach stays out: 'AidOutOfReach stays a silent Alert: staff notified, no sound, no dispatch, never an Alarm' (docs/results/aid_out_of_reach.md). BedExit stays out: it calls inside the night window by DEFAULT_BED_EXIT_CALL_AT_NIGHT, as ruling 2 has it (engineering review, 2026-11-19), not by day. The demo home lists LongBathroomStay only.",
    ),
    (
        "DEFAULT_ASSIGNMENT",
        "[D] NotifyAll: every carer on shift is told. An unprovisioned node has no site map to find the nearest free carer by; the demo home uses NearestFree.",
    ),
    (
        "DEFAULT_ESCALATE_AFTER_S",
        "[D] 120 s: the room node's escalation time before the dispatch policy was applied (EpisodeConfig's old default), and the demo home's (demo_home.json escalateAfterS).",
    ),
    ("AUTO_RESOLVE_S", "[D] 60 s: the episodes' auto-resolve time, the same for every plan (EpisodeConfig's old default)."),
    ("DEFAULT_CARE_PLAN_REF", "There is no care plan: the reference says so."),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// One table: every value named once in `SOURCES`, each with a source.
    #[test]
    fn every_default_has_one_source() {
        let text = include_str!("defaults.rs");
        let consts: Vec<&str> = text
            .lines()
            .filter_map(|l| l.strip_prefix("pub const ").and_then(|r| r.split(':').next()))
            .filter(|n| *n != "SOURCES")
            .collect();
        let named: Vec<&str> = SOURCES.iter().map(|(n, _)| *n).collect();
        assert_eq!(named, consts, "SOURCES names each value once, in order");
        assert!(SOURCES.iter().all(|(_, s)| s.len() > 20), "each has its source");
    }

    /// The defaults call staff for every Alert the rules raise into an
    /// episode but the aid out of reach and the bed exit (which calls at
    /// night by the flag), and the notices never call.
    #[test]
    fn the_defaults_list_every_raised_alert_but_the_aid_and_never_the_notices() {
        assert!(!DEFAULT_CALL_STAFF_FOR.contains(&EventKind::AidOutOfReach));
        assert!(!DEFAULT_CALL_STAFF_FOR.contains(&EventKind::BedExit) && DEFAULT_BED_EXIT_CALL_AT_NIGHT, "a bed exit calls at night, by the flag");
        for k in [EventKind::CareNotProvisioned, EventKind::CareProvisioned, EventKind::RobotSafetyStop] {
            assert!(!DEFAULT_CALL_STAFF_FOR.contains(&k), "{k:?} is a notice, not a call");
        }
        assert!(DEFAULT_LONG_BATHROOM_S > 0.0 && DEFAULT_ESCALATE_AFTER_S > 0.0 && DEFAULT_EXIT_DWELL_S > 0.0);
    }
}
