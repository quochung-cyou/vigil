//! Main-computer side of the link. This is the robot node's driver for the
//! safety controller. Each control period it turns the mission's velocity
//! command into a motion request, which is also the heartbeat. From the
//! controller's status it decides when to ask for a reset:
//!
//! - at boot;
//! - automatically, `AUTO_RESET_AFTER_S` after a stop whose cause has
//!   cleared: bumper released, floor back in view, heartbeat restored, neck
//!   clutch re-engaged;
//! - only after an operator reset for the e-stop, an e-stop wiring fault or
//!   overspeed, which point at a person's decision or a hardware fault.

use crate::controller::StopReason;
use crate::link::{MotionRequest, Status, Zone};

/// Hold time after a stop's cause clears before asking to reset [D].
pub const AUTO_RESET_AFTER_S: f32 = 2.0;

/// The stop reason a status frame's code names (`StopReason::code`); 8, the
/// removed walker hitch's overforce stop, names none.
pub fn reason_of(code: u8) -> Option<StopReason> {
    Some(match code {
        1 => StopReason::EStop,
        2 => StopReason::EStopWiring,
        3 => StopReason::Bumper,
        4 => StopReason::Cliff,
        5 => StopReason::Clutch,
        6 => StopReason::Overspeed,
        7 => StopReason::Heartbeat,
        _ => return None,
    })
}

pub fn needs_operator(r: StopReason) -> bool {
    matches!(r, StopReason::EStop | StopReason::EStopWiring | StopReason::Overspeed)
}

#[derive(Clone, Debug, Default)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct MainLink {
    seq: u8,
    booted: bool,
    clear_for: f32,
    last: Option<Status>,
    /// Set by staff (robot app) to clear an operator-reset stop.
    pub operator_reset: bool,
}

impl MainLink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn last_status(&self) -> Option<&Status> {
        self.last.as_ref()
    }

    pub fn on_status(&mut self, s: Status) {
        self.last = Some(s);
    }

    /// The request for this control period.
    pub fn request(&mut self, v_m_s: f32, omega_rad_s: f32, zone: Zone, dt: f32) -> MotionRequest {
        self.seq = self.seq.wrapping_add(1);
        let mut reset = !self.booted;
        self.booted = true;
        if let Some(s) = self.last {
            let stopped = s.state == 3; // TorqueOff
            let cleared = s.bumper == 0 && s.cliff == 0 && !s.estop_pressed;
            self.clear_for = if stopped && cleared { self.clear_for + dt } else { 0.0 };
            if stopped && cleared {
                match reason_of(s.reason) {
                    Some(r) if needs_operator(r) => {
                        if self.operator_reset {
                            reset = true;
                            self.operator_reset = false;
                        }
                    }
                    Some(_) => reset |= self.clear_for >= AUTO_RESET_AFTER_S,
                    None => {}
                }
            }
        }
        MotionRequest { seq: self.seq, v_m_s, omega_rad_s, zone, reset }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(state: u8, reason: u8, bumper: u8) -> Status {
        Status { seq: 0, state, reason, faults: 0, torque: false, motor_power: true, estop_pressed: false, brake_released: false, v_m_s: 0.0, omega_rad_s: 0.0, bumper, cliff: 0, crc_errors: 0 }
    }

    #[test]
    fn resets_at_boot_then_waits_for_the_cause_to_clear() {
        let mut m = MainLink::new();
        assert!(m.request(0.0, 0.0, Zone::Room, 0.05).reset);
        m.on_status(status(3, 3, 1));
        assert!(!m.request(0.0, 0.0, Zone::Room, 0.05).reset, "bumper still pressed");
        m.on_status(status(3, 3, 0));
        let mut resets = 0;
        for _ in 0..41 {
            if m.request(0.0, 0.0, Zone::Room, 0.05).reset {
                resets += 1;
            }
        }
        assert_eq!(resets, 1, "one reset after 2 s clear");
    }

    #[test]
    fn estop_needs_the_operator() {
        let mut m = MainLink::new();
        m.request(0.0, 0.0, Zone::Room, 0.05);
        m.on_status(status(3, 1, 0));
        for _ in 0..100 {
            assert!(!m.request(0.0, 0.0, Zone::Room, 0.05).reset);
        }
        m.operator_reset = true;
        assert!(m.request(0.0, 0.0, Zone::Room, 0.05).reset);
    }

    #[test]
    fn every_stop_reason_keeps_its_code_and_code_8_names_none() {
        // Code 8 was the walker hitch's overforce stop: it stays unassigned.
        use StopReason::*;
        for (r, code) in [(EStop, 1), (EStopWiring, 2), (Bumper, 3), (Cliff, 4), (Clutch, 5), (Overspeed, 6), (Heartbeat, 7)] {
            assert_eq!(r.code(), code, "{r:?}");
            assert_eq!(reason_of(code), Some(r));
        }
        assert_eq!(reason_of(8), None);
        // A stop with code 8 (an older peer's walker stop) is never reset
        // automatically: the driver does not know its cause.
        let mut m = MainLink::new();
        m.request(0.0, 0.0, Zone::Room, 0.05);
        m.on_status(status(3, 8, 0));
        for _ in 0..100 {
            assert!(!m.request(0.0, 0.0, Zone::Room, 0.05).reset);
        }
    }
}
