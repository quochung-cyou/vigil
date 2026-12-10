//! Per-resident alarm settings.

use crate::defaults as d;

/// Settings for one resident. There is no anonymous default: a room node
/// runs a resident's commissioned care plan (vigil-nodes
/// `CarePlanMsg::commissioned`), or before it is provisioned the product's
/// default plan (`product_defaults`, the one sourced table crate::defaults);
/// Part E's evaluation runs the settings it was registered with
/// (`part_e_registered`).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct CareConfig {
    /// Night window in wall-clock seconds after midnight: [start, end).
    /// May wrap past midnight (start > end).
    pub night_start_s: f32,
    pub night_end_s: f32,
    /// A new state must hold this long before it counts [D].
    pub debounce_s: f32,
    /// The walking aid counts as out of reach beyond this distance from the bed [T: 1 m rule].
    pub aid_reach_m: f32,
    /// Bathroom stays longer than this raise an alert [D].
    pub long_bathroom_s: f32,
    /// The resident needs a walking aid (enables the aid rules).
    pub uses_walking_aid: bool,
    /// The apartment's doors out at night (the site map's exit zones); None: no door rule.
    pub door: Option<crate::door::DoorPlan>,
}

impl CareConfig {
    /// The product's default care plan's settings (crate::defaults): what a
    /// room node's rules run on from boot until it is provisioned. No door
    /// rule: the defaults have no exit zones (ledger N-32).
    pub fn product_defaults() -> CareConfig {
        CareConfig {
            night_start_s: d::DEFAULT_NIGHT_START_S,
            night_end_s: d::DEFAULT_NIGHT_END_S,
            debounce_s: d::DEFAULT_DEBOUNCE_S,
            aid_reach_m: d::DEFAULT_AID_REACH_M,
            long_bathroom_s: d::DEFAULT_LONG_BATHROOM_S,
            uses_walking_aid: d::DEFAULT_USES_WALKING_AID,
            door: None,
        }
    }

    /// The care engine's settings Part E's evaluation is registered with:
    /// the leaf-retrain pre-registration (docs/results/perception_leaf_retrain_preregistration.md,
    /// E.3 and E.4 (d): "1,260 s: past `CareConfig::long_bathroom_s` (1,200 s) by a minute"),
    /// scored at P = c41614a42cc688aa64378ea2f36963d16823507b (its Amendment 5). These are
    /// the values the care engine ran with there (the then `CareConfig::default()`): night
    /// 21:00 to 07:00, debounce 0.5 s, aid reach 1.0 m, bathroom 1,200 s, a walking-aid
    /// user, no door rule. They are the evaluation's, not the product's: the labs and
    /// Part E's scorer use them, and E2 keeps them.
    pub fn part_e_registered() -> CareConfig {
        CareConfig {
            night_start_s: 21.0 * 3600.0,
            night_end_s: 7.0 * 3600.0,
            debounce_s: 0.5,
            aid_reach_m: 1.0,
            long_bathroom_s: 1200.0,
            uses_walking_aid: true,
            door: None,
        }
    }

    pub fn is_night(&self, clock_s: f32) -> bool {
        let c = clock_s.rem_euclid(86_400.0);
        if self.night_start_s <= self.night_end_s {
            c >= self.night_start_s && c < self.night_end_s
        } else {
            c >= self.night_start_s || c < self.night_end_s
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_window_wraps_midnight() {
        let c = CareConfig::product_defaults();
        assert!(c.is_night(2.0 * 3600.0));
        assert!(c.is_night(23.0 * 3600.0));
        assert!(!c.is_night(12.0 * 3600.0));
    }

    /// Part E's registered settings are its registration's, whatever the
    /// product's defaults become: they differ in the bathroom check only.
    #[test]
    fn part_e_s_settings_are_its_registration_s_and_differ_from_the_defaults_in_the_bathroom_check_only() {
        let (p, d) = (CareConfig::part_e_registered(), CareConfig::product_defaults());
        assert_eq!(p.long_bathroom_s, 1200.0, "E-E's stays of 1,260 s are a minute past it");
        assert_eq!(CareConfig { long_bathroom_s: p.long_bathroom_s, ..d }, p);
    }
}
