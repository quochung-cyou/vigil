//! The care home as a site: what every run and every reader shares about
//! the place itself. This is the site config's first part, the name and the
//! timezone; the rest (rooms, devices, commissioning: A-05..A-07, A-26)
//! joins it.

use vigil_contract::RunCalendar;

/// The home (the wing's layout is named "<NAME>, <WING> (simulated)").
pub const NAME: &str = "Vigil care home";
/// The part of the home simulated.
pub const WING: &str = "east wing";
/// [D] No country is chosen yet (PLAN.md §1a), so the home keeps UTC.
pub const TIMEZONE: &str = "UTC";
/// [D] The showcase night's evening: the night the wing recording was first
/// produced (2026-11-12 00:30 UTC), as the cloud's demo dates it; its run
/// starts at 02:00 the next morning, 2026-11-12T02:00.
pub const SHOWCASE_EVENING: &str = "2026-11-11";

/// The layout's name of the simulated wing.
pub fn layout_name() -> String {
    format!("{NAME}, {WING} (simulated)")
}

/// A run at this site starting on the evening `date` ("YYYY-MM-DD").
pub fn calendar(date: &str) -> Result<RunCalendar, String> {
    RunCalendar::new(date, TIMEZONE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_showcase_run_starts_at_two_in_the_morning_after_its_evening() {
        let c = calendar(SHOWCASE_EVENING).unwrap();
        assert_eq!(c.wall_time(2.0 * 3600.0, 0.0).unwrap(), "2026-11-12T02:00:00.000");
        assert_eq!(layout_name(), "Vigil care home, east wing (simulated)");
    }
}
