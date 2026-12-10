//! The demo home's commissioned care values: the site's dispatch policy and
//! each resident's alarm thresholds, in one committed file
//! (`demo_home.json` beside this crate's manifest; vigil_contract
//! `HomeCommissioning`). Every simulated room node is provisioned from it
//! through the product's mapping (vigil_nodes `CarePlanMsg::commissioned`,
//! `World::with_bus`), and the cloud's Demo tenant is commissioned with the
//! same file through the commissioning API (vigil_cloud::demo::seed). There
//! is no other copy of these values in the simulation.

use crate::apartment::Apartment;
use std::path::PathBuf;
use std::sync::OnceLock;
use vigil_contract::HomeCommissioning;
use vigil_nodes::msg::CarePlanMsg;

/// The file, repository-relative (how manifests name it as an input).
pub const REPO_PATH: &str = "code/crates/vigil-world/demo_home.json";

/// The file on this machine.
pub fn path() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/demo_home.json"))
}

/// The file, parsed: every value's field has its source in `sources`.
pub fn load() -> Result<HomeCommissioning, String> {
    let p = path();
    let bytes = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let home: HomeCommissioning = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", p.display()))?;
    let unsourced = home.unsourced();
    if !unsourced.is_empty() {
        return Err(format!("{}: no source for {}", p.display(), unsourced.join(", ")));
    }
    Ok(home)
}

/// The demo home, loaded once. A broken committed file stops the run.
pub fn home() -> &'static HomeCommissioning {
    static HOME: OnceLock<HomeCommissioning> = OnceLock::new();
    HOME.get_or_init(|| load().unwrap_or_else(|e| panic!("the demo home's commissioning: {e}")))
}

/// The care plan resident `resident_id`'s room node would run in the demo
/// home, in the apartment's own frame: their alarm thresholds and the home's
/// dispatch policy through the product's mapping, with their walking aid and
/// `apt`'s layout exit zones. For the paths that need it without a room
/// node, on apartment-frame truth (vigil-wing exit_strips.rs's scoring-only
/// replays, and `care_config`'s readers); a World provisions its room node
/// from its confirmed map instead (crate::world::care_plan).
pub fn care_plan(resident_id: &str, uses_walking_aid: bool, apt: &Apartment) -> Result<CarePlanMsg, String> {
    let home = home();
    CarePlanMsg::commissioned(home.thresholds(resident_id)?, &home.dispatch_policy, uses_walking_aid, crate::world::exit_zone_polygons(apt))
        .map_err(|e| format!("{resident_id}: {e}"))
}

/// The care rules' settings resident `resident_id`'s room node would run in
/// `apt`, in the apartment's own frame (`care_plan`): what a simulator path reads
/// that needs them without a room node (the robot stream's aid decisions, the
/// day's night window). Never the product's boot defaults, never Part E's
/// registered settings.
pub fn care_config(resident_id: &str, uses_walking_aid: bool, apt: &Apartment) -> vigil_care::CareConfig {
    care_plan(resident_id, uses_walking_aid, apt).unwrap_or_else(|e| panic!("the demo home's care plan: {e}")).config()
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::{Assignment, EventKind};

    #[test]
    fn the_file_sources_every_value_and_maps_through_the_product_for_every_resident() {
        let home = load().unwrap();
        let ids: Vec<&str> = home.residents.iter().map(|r| r.resident_id.as_str()).collect();
        assert_eq!(ids, (1..=8).map(|n| format!("resident-{n}")).collect::<Vec<_>>(), "the roster's eight residents, in order");
        assert!(home.unsourced().is_empty());
        let apt = crate::apartment::build();
        for r in &home.residents {
            let plan = care_plan(&r.resident_id, true, &apt).unwrap();
            assert!(plan.config().door.is_some(), "{}: the door rule, as every room node had it", r.resident_id);
            assert_eq!(plan.long_bathroom_s, 600.0, "{}", r.resident_id);
        }
        assert!(care_plan("resident-9", true, &apt).is_err(), "no plan for a resident the home does not hold");
    }

    #[test]
    fn the_demo_policy_is_the_simulation_s_old_rule_and_the_bed_exit_flag_is_the_wander_risk_resident_s() {
        let home = load().unwrap();
        let p = &home.dispatch_policy;
        assert_eq!(p.call_staff_for, vec![EventKind::LongBathroomStay]);
        assert_eq!((p.assignment, p.escalate_after_s), (Assignment::NearestFree, 120.0));
        for k in [EventKind::AidOutOfReach, EventKind::SittingOnBedEdge, EventKind::WalkingWithoutAid, EventKind::BedExit] {
            assert!(!p.call_staff_for.contains(&k), "{k:?} is not on the demo home's list");
        }
        let flagged: Vec<&str> =
            home.residents.iter().filter(|r| r.alarm_thresholds.bed_exit_call_at_night).map(|r| r.resident_id.as_str()).collect();
        let wander: Vec<&str> = home.residents.iter().filter(|r| r.alarm_thresholds.wander_risk).map(|r| r.resident_id.as_str()).collect();
        assert_eq!(flagged, vec!["resident-6"]);
        assert_eq!(flagged, wander, "the flag is set for the wander-risk resident only");
        assert!(home.sources["alarmThresholds.bedExitCallAtNight"].contains("wander-risk resident"), "and the file says so");
    }

    /// The engineering review's ruling 2 and Q4: the product's default care plan (what a
    /// room node runs before it is provisioned) is not quieter than the demo
    /// home's commissioned plans, field by field, for every resident; the one
    /// field that is (the door alert, which needs the site map's exit zones)
    /// has its cited source. The table is printed: field, the demo home's
    /// values, the default, the comparison, the default's source.
    #[test]
    fn the_product_defaults_are_not_quieter_than_the_demo_home_field_by_field() {
        use vigil_care::defaults::{self as d, SOURCES};
        let home = load().unwrap();
        let apt = crate::apartment::build();
        let def = CarePlanMsg::product_defaults();
        let demo: Vec<CarePlanMsg> = home.residents.iter().map(|r| care_plan(&r.resident_id, true, &apt).unwrap()).collect();
        let source = |name: &str| SOURCES.iter().find(|(n, _)| *n == name).map(|(_, s)| *s).unwrap_or_else(|| panic!("{name} has no source"));
        let all = |f: &dyn Fn(&CarePlanMsg) -> bool| demo.iter().all(f);
        let values = |f: &dyn Fn(&CarePlanMsg) -> String| {
            let mut v: Vec<String> = demo.iter().map(f).collect();
            v.dedup();
            v.join(" / ")
        };
        let (dc, de) = (def.config(), def.episodes());
        let night = |p: &CarePlanMsg| {
            // The defaults' night holds every second of the resident's night.
            let c = p.config();
            (0..86_400).step_by(60).all(|s| !c.is_night(s as f32) || dc.is_night(s as f32))
        };
        let rows: Vec<(&str, String, String, bool, &str)> = vec![
            ("night window", values(&|p| format!("{}-{}", p.night_start_s, p.night_end_s)), format!("{}-{}", def.night_start_s, def.night_end_s), all(&night), "DEFAULT_NIGHT_START_S"),
            ("debounce, s", values(&|p| p.debounce_s.to_string()), def.debounce_s.to_string(), all(&|p| def.debounce_s <= p.debounce_s), "DEFAULT_DEBOUNCE_S"),
            ("aid reach, m", values(&|p| p.aid_reach_m.to_string()), def.aid_reach_m.to_string(), all(&|p| def.aid_reach_m <= p.aid_reach_m), "DEFAULT_AID_REACH_M"),
            ("bathroom, s", values(&|p| p.long_bathroom_s.to_string()), def.long_bathroom_s.to_string(), all(&|p| def.long_bathroom_s <= p.long_bathroom_s), "DEFAULT_LONG_BATHROOM_S"),
            ("walking aid", "the resident's".into(), def.uses_walking_aid.to_string(), def.uses_walking_aid, "DEFAULT_USES_WALKING_AID"),
            ("wander risk", values(&|p| p.wander_risk.to_string()), def.wander_risk.to_string(), all(&|p| def.wander_risk >= p.wander_risk), "DEFAULT_WANDER_RISK"),
            ("bed exit at night calls", values(&|p| p.bed_exit_call_at_night.to_string()), def.bed_exit_call_at_night.to_string(), all(&|p| def.bed_exit_call_at_night >= p.bed_exit_call_at_night), "DEFAULT_BED_EXIT_CALL_AT_NIGHT"),
            ("exit dwell, s", values(&|p| p.exit_dwell_s.to_string()), def.exit_dwell_s.to_string(), all(&|p| def.exit_dwell_s <= p.exit_dwell_s), "DEFAULT_EXIT_DWELL_S"),
            ("call staff for", values(&|p| format!("{:?}", p.dispatch.call_staff_for)), format!("{:?}", def.dispatch.call_staff_for), all(&|p| p.dispatch.call_staff_for.iter().all(|k| def.dispatch.call_staff_for.contains(k))), "DEFAULT_CALL_STAFF_FOR"),
            ("assignment", values(&|p| format!("{:?}", p.dispatch.assignment)), format!("{:?}", def.dispatch.assignment), def.dispatch.assignment == vigil_contract::Assignment::NotifyAll, "DEFAULT_ASSIGNMENT"),
            ("escalation, s", values(&|p| p.dispatch.escalate_after_s.to_string()), def.dispatch.escalate_after_s.to_string(), all(&|p| def.dispatch.escalate_after_s <= p.dispatch.escalate_after_s), "DEFAULT_ESCALATE_AFTER_S"),
            ("auto-resolve, s", values(&|p| p.episodes().auto_resolve_s.to_string()), de.auto_resolve_s.to_string(), all(&|p| de.auto_resolve_s == p.episodes().auto_resolve_s), "AUTO_RESOLVE_S"),
            ("door alert", values(&|p| (!p.exit_zones.is_empty()).to_string()), (!def.exit_zones.is_empty()).to_string(), false, "DEFAULT_APARTMENT_DOOR_ALERT"),
        ];
        let mut quieter = Vec::new();
        for (field, demo, default, not_quieter, name) in &rows {
            println!("{field} | demo {demo} | default {default} | {} | {name}: {}", if *not_quieter { "not quieter" } else { "QUIETER" }, source(name));
            if !not_quieter {
                quieter.push(*field);
            }
        }
        assert_eq!(quieter, ["door alert"], "only the door alert is quieter than the demo");
        assert!(source("DEFAULT_APARTMENT_DOOR_ALERT").contains("N-32") && !d::DEFAULT_APARTMENT_DOOR_ALERT, "with its cited source");
        assert!(dc.door.is_none() && demo.iter().all(|p| p.config().door.is_some()));
    }
}
