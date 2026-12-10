//! Input conditioning on the safety controller: switch debouncing, cliff
//! drop confirmation, dual-channel e-stop monitoring, overspeed timing.
//! These run on the MCU on raw pin and sensor readings.

/// A switch that must stay closed for `hold_s` to count as pressed.
#[derive(Clone, Copy, Debug, Default)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Debounce {
    closed_for: f32,
}

impl Debounce {
    pub fn update(&mut self, closed: bool, dt: f32, hold_s: f32) -> bool {
        self.closed_for = if closed { self.closed_for + dt } else { 0.0 };
        self.closed_for >= hold_s - 1e-6
    }
}

/// A cliff ToF channel: a drop is confirmed after `confirm` consecutive
/// samples that are invalid (no target in range) or longer than the floor
/// range plus the trip margin. One good sample clears the count.
#[derive(Clone, Copy, Debug, Default)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct CliffFilter {
    count: u8,
    last_sample: Option<Option<u16>>,
}

impl CliffFilter {
    /// `sample` is the latest ranging result in millimetres (None = invalid
    /// status); `fresh` says whether a new measurement arrived this tick.
    pub fn update(&mut self, sample: Option<u16>, fresh: bool, floor_m: f32, trip_m: f32, confirm: u8) -> bool {
        if fresh {
            let drop = match sample {
                None => true,
                Some(mm) => mm as f32 / 1000.0 > floor_m + trip_m,
            };
            self.count = if drop { self.count.saturating_add(1) } else { 0 };
            self.last_sample = Some(sample);
        }
        self.count >= confirm
    }
}

/// Two normally-closed e-stop contacts. Pressed if either is open; a wiring
/// fault if they disagree for longer than `discrepancy_s`.
#[derive(Clone, Copy, Debug, Default)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct EStopMonitor {
    disagree_for: f32,
}

impl EStopMonitor {
    /// Returns (pressed, wiring_fault).
    pub fn update(&mut self, closed: [bool; 2], dt: f32, discrepancy_s: f32) -> (bool, bool) {
        let pressed = !(closed[0] && closed[1]);
        self.disagree_for = if closed[0] != closed[1] { self.disagree_for + dt } else { 0.0 };
        (pressed, self.disagree_for > discrepancy_s)
    }
}

/// Measured speed above a limit for longer than a time.
#[derive(Clone, Copy, Debug, Default)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct OverspeedTimer {
    above_for: f32,
}

impl OverspeedTimer {
    pub fn update(&mut self, speed: f32, limit: f32, dt: f32, time_s: f32) -> bool {
        self.above_for = if speed.abs() > limit { self.above_for + dt } else { 0.0 };
        self.above_for > time_s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debounce_needs_the_hold_time() {
        let mut d = Debounce::default();
        assert!(!d.update(true, 0.001, 0.005));
        for _ in 0..3 {
            d.update(true, 0.001, 0.005);
        }
        assert!(d.update(true, 0.001, 0.005));
        assert!(!d.update(false, 0.001, 0.005));
    }

    #[test]
    fn cliff_needs_consecutive_samples() {
        let mut c = CliffFilter::default();
        assert!(!c.update(Some(500), true, 0.368, 0.025, 2));
        assert!(!c.update(Some(370), true, 0.368, 0.025, 2));
        assert!(!c.update(None, true, 0.368, 0.025, 2));
        assert!(!c.update(None, false, 0.368, 0.025, 2), "no fresh sample, no change");
        assert!(c.update(Some(420), true, 0.368, 0.025, 2));
    }

    #[test]
    fn estop_discrepancy_is_a_fault() {
        let mut e = EStopMonitor::default();
        assert_eq!(e.update([true, true], 0.001, 0.05), (false, false));
        let mut last = (false, false);
        for _ in 0..60 {
            last = e.update([true, false], 0.001, 0.05);
        }
        assert_eq!(last, (true, true));
    }
}
