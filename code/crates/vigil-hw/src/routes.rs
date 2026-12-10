//! The robot's routes: level or ramped. An installation and commissioning requirement on the
//! site, not a capability of the robot: every route it drives (its parking place → each delivery
//! place → the dock) is threshold-free or has a threshold ramped as `ROUTE_RAMP` says, and the
//! robot works only inside the suite, never through the entry door. DESIGN.md's "Routes and the
//! cliff stop" is generated from here, the MJCF carries the ramp as numerics (`route_ramp_*`) for
//! hardware/tools/mjcf_check.py, and the simulation's trials build their ramps from `outline`.

/// UK Approved Document M vol. 2 (2024 amendments), cl. 2.7(e), quoted: the building norm for
/// a dwelling's door threshold.
pub const ADM_THRESHOLD_QUOTE: &str = "the threshold is level or, if a raised threshold is unavoidable, it has a total height of not more than 15mm, a minimum number of upstands and slopes, with any upstands higher than 5mm chamfered or rounded;";
pub const ADM_V2_URL: &str = "https://assets.publishing.service.gov.uk/media/66f6c5eec71e42688b65ee11/ADM__V2_with_2024_amendments.pdf";

/// The cliff ToF's range accuracy beyond 200 mm, as a fraction of the reading [DS st-vl53l4cd,
/// DS13812 Rev 8 §6.4 Table 17, "Typical ranging accuracy with 33 ms timing budget": gray (17 %)
/// target, indoor (no infrared), > 200 mm, "± 4%"; "At least 90% of the ranging values are within
/// the declared ranges", offset, noise and part-to-part dispersion included]. The gray row: a floor
/// commissioning admits (NIR reflectance ≥ 0.16) reflects at least as much, white (88 %) is ± 3 %,
/// and vigil-world's cliff model uses the same row at the same timing budget.
pub const CLIFF_TOF_ACCURACY_FRAC: f64 = 0.04;

/// A ramped threshold: a strip of the threshold's rise, `strip_m` wide, with a straight wedge on
/// each side at 1:`run_per_rise` from an edge `lip_m` high at the floor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RouteRamp {
    /// The requirement's highest ramped rise, m: 0, no ramp. The pre-registered noise check (docs/results/cliff_noise.md;
    /// its rule docs/results/CLIFF_NOISE_PREREG.txt, RULES lines 79-83 and OUTCOMES lines 87-90, which map its result to
    /// this rise) fails, on the drops, the ramps and the worst unit (its outcome (b)), so the rise stays 0 until a
    /// candidate passes it under the same rule.
    pub rise_max_m: f64,
    /// The noise-free rule's rise, m [P: MuJoCo ramp sweep and refinement, the robot alone,
    /// hardware/robot/MUJOCO_CHECKS.md]. The rule, fixed before the value was chosen (the engineering review's,
    /// 2026-11-15): the largest tested rise at which, at every gradient from 1:`run_per_rise` to
    /// 1:`run_per_rise_gentlest`, (1) all 6 runs pass (head-on and at 30°, the dock, push and room speeds) and
    /// (2) the worst cliff excess stays below the trip (`RobotDesign::cliff_trip_range`) less the ToF's accuracy at
    /// that reading (`CLIFF_TOF_ACCURACY_FRAC` × (floor range + excess)); every lower tested rise too.
    pub rise_max_margin_m: f64,
    /// The steepest wedge, run per unit of rise (1:n) [P: the steepest of the trip-margin rule's "gradients that pass
    /// at rise_max" (hardware/tools/mjcf_check.py RAMP_MARGIN_RULE_TEXT, fixed 2026-11-15)].
    pub run_per_rise: f64,
    /// The gentlest wedge the rule was checked at, 1:n [D: the sweep's gentlest; a gentler wedge
    /// can read a larger excess at 30°, so it is not assumed].
    pub run_per_rise_gentlest: f64,
    /// The wedge's edge at the floor, m [D: feathered, 0 mm, the ramps the sweep ran; a lipped
    /// ramp of a passing rise was not run].
    pub lip_m: f64,
    /// The threshold strip between the wedges, m [D: a door saddle; no width is sourced].
    pub strip_m: f64,
    /// Where it comes from.
    pub source: &'static str,
}

/// The ramp a threshold on a robot route needs [P from MuJoCo; the wedge geometry is a
/// site-made part, D: no manufacturer's sheet found states a feathered edge].
pub const ROUTE_RAMP: RouteRamp = RouteRamp {
    rise_max_m: 0.0,
    rise_max_margin_m: 0.0064,
    run_per_rise: 12.0,
    run_per_rise_gentlest: 20.0,
    lip_m: 0.0,
    strip_m: 0.050,
    source: "hardware/tools/mjcf_check.py ramp sweep and refinement (pre-registered 2026-11-15, the robot alone), hardware/robot/MUJOCO_CHECKS.md",
};

impl RouteRamp {
    /// One wedge's length for a threshold of `rise_m`, m.
    pub fn wedge_m(&self, rise_m: f64) -> f64 {
        (rise_m - self.lip_m).max(0.0) * self.run_per_rise
    }

    /// The ramped threshold's whole length along the route, m.
    pub fn length_m(&self, rise_m: f64) -> f64 {
        2.0 * self.wedge_m(rise_m) + self.strip_m
    }

    /// The ramped threshold's top outline for a rise (0 to `rise_max_m`): points (u along the
    /// route from the near edge, z above the floor), m; the floor is z = 0 before the first and
    /// after the last point.
    pub fn outline(&self, rise_m: f64) -> [(f64, f64); 4] {
        let w = self.wedge_m(rise_m);
        [(0.0, self.lip_m.min(rise_m)), (w, rise_m), (w + self.strip_m, rise_m), (2.0 * w + self.strip_m, self.lip_m.min(rise_m))]
    }

    /// The wedge's gradient (rise over run).
    pub fn gradient(&self) -> f64 {
        1.0 / self.run_per_rise
    }

    /// The installation requirement, as DESIGN.md, the BOM's open item and PLAN §5.4 state it.
    pub fn requirement(&self) -> String {
        if self.rise_max_m <= 0.0 {
            return "Every threshold on a robot route is removed: no ramp.".to_string();
        }
        if self.run_per_rise == self.run_per_rise_gentlest {
            return format!("Every threshold on a robot route is removed, or ramped by a feathered wedge with no lip, of rise ≤ {:.1} mm at 1:{:.0}.", self.rise_max_m * 1e3, self.run_per_rise);
        }
        format!(
            "Every threshold on a robot route is removed, or ramped by a feathered wedge with no lip, of rise ≤ {:.1} mm at a gradient from 1:{:.0} to 1:{:.0}.",
            self.rise_max_m * 1e3,
            self.run_per_rise,
            self.run_per_rise_gentlest
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The outline climbs at the gradient to the rise, holds it over the strip and comes down
    /// the same way; feathered, it starts and ends on the floor.
    #[test]
    fn the_route_ramp_outline_is_two_wedges_and_a_strip() {
        let r = ROUTE_RAMP;
        // At the limit, or at a 6.4 mm example when the requirement is no ramp (the outline's form is the same).
        let h = if r.rise_max_m > 0.0 { r.rise_max_m } else { 0.0064 };
        let o = r.outline(h);
        assert_eq!(o[0], (0.0, 0.0));
        assert!(((o[1].1 - o[0].1) / (o[1].0 - o[0].0) - r.gradient()).abs() < 1e-12);
        assert!((o[2].0 - o[1].0 - r.strip_m).abs() < 1e-12 && o[1].1 == h && o[2].1 == h);
        assert!((o[3].0 - r.length_m(h)).abs() < 1e-12 && o[3].1 == 0.0);
        // Any rise from 0 to the limit is built from the same gradient.
        for k in 0..=10 {
            let rise = h * k as f64 / 10.0;
            assert!((r.wedge_m(rise) - rise * r.run_per_rise).abs() < 1e-12);
        }
        // AD M's 15 mm is over the robot's limit: the requirement is stricter than the norm.
        assert!(h < 0.015 && ADM_THRESHOLD_QUOTE.contains("15mm"));
        assert!(r.rise_max_m <= r.rise_max_margin_m, "the requirement's rise is never above the noise-free rule's");
        let req = r.requirement();
        assert!(if r.rise_max_m > 0.0 { req.contains(&format!("rise ≤ {:.1} mm at", h * 1e3)) && req.contains(&format!("1:{:.0}", r.run_per_rise)) } else { req.ends_with("no ramp.") }, "{req}");
        assert!(r.run_per_rise <= r.run_per_rise_gentlest && CLIFF_TOF_ACCURACY_FRAC > 0.0);
    }
}
