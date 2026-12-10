//! Night clock and analysis window.
//!
//! A night is named by the date of its evening. Its clock is seconds after
//! local midnight at the start of that date, so it runs past 86 400 after
//! midnight (02:00 the next morning is 93 600). Epochs are 30 s, the
//! scoring epoch of polysomnography and of the non-contact biomotion sleep
//! scoring this crate follows (de Chazal et al. 2011, see crate::evidence).

/// Scoring epoch, seconds.
pub const EPOCH_S: f64 = 30.0;

/// Seconds in a day.
pub const DAY_S: f64 = 86_400.0;

/// The part of the clock a night's analysis covers: [start_s, end_s).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct NightWindow {
    pub start_s: f64,
    pub end_s: f64,
}

impl Default for NightWindow {
    /// 18:00 to 12:00 the next day [D]: it holds the routine's bedtimes
    /// (21:30-22:30) and morning wake-ups (06:30-07:15, vigil-day's
    /// schedule) with hours to spare either side, so a late night or a late
    /// rise stays in one night.
    fn default() -> Self {
        NightWindow {
            start_s: 18.0 * 3600.0,
            end_s: DAY_S + 12.0 * 3600.0,
        }
    }
}

impl NightWindow {
    pub fn epochs(&self) -> usize {
        ((self.end_s - self.start_s) / EPOCH_S).round() as usize
    }

    /// Index of the epoch holding `clock_s` (may be outside 0..epochs()).
    pub fn epoch_index(&self, clock_s: f64) -> i64 {
        ((clock_s - self.start_s) / EPOCH_S).floor() as i64
    }

    /// Night clock at the start of epoch `i`.
    pub fn epoch_start_s(&self, i: usize) -> f64 {
        self.start_s + i as f64 * EPOCH_S
    }

    pub fn contains(&self, clock_s: f64) -> bool {
        clock_s >= self.start_s && clock_s < self.end_s
    }
}

/// "HH:MM" of a night-clock time (the hour wraps past midnight).
pub fn hhmm(clock_s: f64) -> String {
    let m = (clock_s / 60.0).round() as i64;
    format!("{:02}:{:02}", (m / 60).rem_euclid(24), m.rem_euclid(60))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_spans_the_night_in_whole_epochs() {
        let w = NightWindow::default();
        assert_eq!(w.epochs(), 18 * 3600 / 30);
        assert_eq!(w.epoch_index(w.start_s), 0);
        assert_eq!(w.epoch_index(w.start_s + 29.9), 0);
        assert_eq!(w.epoch_index(w.start_s + 30.0), 1);
        assert_eq!(w.epoch_index(w.start_s - 1.0), -1);
        assert!(w.contains(DAY_S + 2.0 * 3600.0));
    }

    #[test]
    fn clock_wraps_past_midnight() {
        assert_eq!(hhmm(22.0 * 3600.0), "22:00");
        assert_eq!(hhmm(DAY_S + 6.0 * 3600.0 + 48.0 * 60.0), "06:48");
    }
}
