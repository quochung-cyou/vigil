//! The perception configurations by name, for the scorers' `--config NAME`
//! (docs/results/perception_realvideo_preregistration.md, RV.3 "The
//! configurations' names, fixed now"):
//! - `cell` = `n44_fix_with(H, F7_RETURN_BATHROOM_M)`, Part E3's cell;
//! - `companion` = `companion_fix(H)`, Part E4's C1 (the name STANDOFF's
//!   `vigil_reperceive --companion-rule` gives the same rule);
//! - `placement` = `placement_fix(H)`, Part E5's R+P, the name E5's product
//!   row gives its own default (the cell with the placement check at 1.0 m).
//!
//! A product row that makes another configuration the default adds its name
//! here. `the_shipped_default_has_a_name` fails until it does, so a scorer's
//! output can always name what it ran. Every scorer records the name and the
//! configuration's Debug string (`record`).

use vigil_perception::{companion_fix, n44_fix_with, placement_fix, PerceptionConfig, F7_RETURN_BATHROOM_M, POPULATION_STATURE_M};

/// Every name `by_name` knows, in the order RV.3 lists them, then the names
/// later product rows give their defaults.
pub const NAMES: &[&str] = &["cell", "companion", "placement"];

/// The configuration a name stands for; None for a name RV.3 does not fix.
pub fn by_name(name: &str) -> Option<PerceptionConfig> {
    let h = POPULATION_STATURE_M?;
    match name {
        "cell" => Some(n44_fix_with(h, F7_RETURN_BATHROOM_M)),
        "companion" => Some(companion_fix(h)),
        "placement" => Some(placement_fix(h)),
        _ => None,
    }
}

/// `by_name`, or an error listing the names.
pub fn parse(name: &str) -> Result<PerceptionConfig, String> {
    by_name(name).ok_or_else(|| format!("--config {name}: not a configuration name (one of {})", NAMES.join(", ")))
}

/// The name whose configuration is `PerceptionConfig::default()` at this commit.
pub fn default_name() -> Option<&'static str> {
    NAMES.iter().copied().find(|n| by_name(n) == Some(PerceptionConfig::default()))
}

/// What a scorer's output records of the configuration it ran: its name and its Debug string.
pub fn record(name: &str, config: &PerceptionConfig) -> (String, String) {
    (name.to_string(), format!("{config:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At any commit where a name's constructor is `PerceptionConfig::default()`,
    /// `--config` with that name gives a configuration equal to the default;
    /// and the default always has a name.
    #[test]
    fn the_shipped_default_has_a_name() {
        let name = default_name().expect("PerceptionConfig::default() has no name in configs::NAMES: add it (RV.3)");
        assert_eq!(by_name(name), Some(PerceptionConfig::default()));
        assert_eq!(name, "placement", "at this commit the default is Part E5's R+P (E5.4)");
        let (p, cell) = (by_name("placement").unwrap(), by_name("cell").unwrap());
        assert_eq!(p, PerceptionConfig { joint_check_m: crate::e5::JOINT_CHECK_M, ..cell }, "the cell with P at the value E5.0 registered");
    }

    #[test]
    fn every_name_parses_and_others_do_not() {
        for n in NAMES {
            assert!(parse(n).is_ok(), "{n}");
        }
        assert_ne!(by_name("cell"), by_name("companion"));
        assert_ne!(by_name("cell"), by_name("placement"));
        let e = parse("p0").unwrap_err();
        assert!(e.contains("cell, companion, placement"), "{e}");
        let (n, d) = record("placement", &by_name("placement").unwrap());
        assert_eq!((n.as_str(), d), ("placement", format!("{:?}", PerceptionConfig::default())));
    }
}
