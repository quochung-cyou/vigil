//! Two-way audio calls between a room and a carer (or family), with the
//! consent rules of the product.
//!
//! Rules [D] (docs/devices/AUDIO.md; PLAN section 9, privacy by design):
//! - **Emergency**: a carer responding to an open alarm for this apartment
//!   (fall, E-Call press) opens audio at once. Asking a person on the floor to
//!   accept first would defeat the purpose.
//! - **Resident call**: a call the resident started (the pendant press that
//!   raised the E-Call) opens at once to the responding carer.
//! - **Check-in**: a carer calling without an open alarm rings. The resident
//!   accepts (pendant press or the robot's screen) or the call ends after 30 s.
//! - **Family**: only when the care plan records the resident's consent to
//!   family calls. The resident accepts every call. Not between 21:00 and
//!   07:00 (the care plan's night).
//! - The microphone is live only while a call is open, and the room shows it:
//!   a chime at the start and the amber light on for the whole call (a
//!   `MicIndicator` the node must drive).
//! - Nothing is recorded: frames are relayed, never stored.
//! - Every open, refusal and close goes to the audit log, with who, why and how long.

use serde::{Deserialize, Serialize};

pub const RING_TIMEOUT_S: f64 = 30.0;
pub const MAX_CALL_S: f64 = 30.0 * 60.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Purpose {
    Emergency,
    ResidentCall,
    CheckIn,
    Family,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CallRequest {
    pub caller: String,
    pub purpose: Purpose,
    pub t: f64,
    /// Seconds after local midnight (the care plan's night is 21:00-07:00).
    pub local_time_s: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CarePlanConsent {
    pub family_calls: bool,
    pub night_start_s: f64,
    pub night_end_s: f64,
}

impl Default for CarePlanConsent {
    fn default() -> Self {
        CarePlanConsent { family_calls: false, night_start_s: 21.0 * 3600.0, night_end_s: 7.0 * 3600.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum State {
    Idle,
    Ringing { req: CallRequest },
    Open { req: CallRequest, since: f64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AuditEntry {
    Opened { caller: String, purpose: Purpose, t: f64, accepted_by_resident: bool },
    Refused { caller: String, purpose: Purpose, t: f64, reason: String },
    Closed { caller: String, purpose: Purpose, t: f64, seconds: f64, by: String },
}

impl Purpose {
    /// As staff read it in the event log.
    pub fn label(self) -> &'static str {
        match self {
            Purpose::Emergency => "emergency",
            Purpose::ResidentCall => "the resident's call",
            Purpose::CheckIn => "check-in",
            Purpose::Family => "family call",
        }
    }
}

impl AuditEntry {
    /// The audit entry as a care event (vigil_care::DeviceEvent). A refusal is
    /// the caller's own reply, not an event of the apartment. The session's f64
    /// seconds go to the care rules as they are (the node's monotonic clock).
    pub fn device_event(&self) -> Option<vigil_care::DeviceEvent> {
        use vigil_care::{DeviceEvent as D, MonoS};
        match self {
            AuditEntry::Opened { caller, purpose, t, .. } => {
                Some(D::AudioCallOpened { t: MonoS::new(*t), caller: caller.clone(), purpose: purpose.label().into() })
            }
            AuditEntry::Closed { caller, t, seconds, by, .. } => Some(D::AudioCallClosed {
                t: MonoS::new(*t),
                caller: caller.clone(),
                seconds: *seconds as f32,
                by: by.clone(),
            }),
            AuditEntry::Refused { .. } => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MicIndicator {
    Off,
    /// Chime played, amber light on.
    Live,
}

pub struct Session {
    pub state: State,
    pub consent: CarePlanConsent,
    pub audit: Vec<AuditEntry>,
}

fn is_night(c: &CarePlanConsent, s: f64) -> bool {
    let s = s.rem_euclid(86_400.0);
    if c.night_start_s > c.night_end_s {
        s >= c.night_start_s || s < c.night_end_s
    } else {
        s >= c.night_start_s && s < c.night_end_s
    }
}

impl Session {
    pub fn new(consent: CarePlanConsent) -> Session {
        Session { state: State::Idle, consent, audit: Vec::new() }
    }

    pub fn mic(&self) -> MicIndicator {
        match self.state {
            State::Open { .. } => MicIndicator::Live,
            _ => MicIndicator::Off,
        }
    }

    /// A call request. `alarm_open` is whether the care engine has an open alarm for this apartment.
    pub fn request(&mut self, req: CallRequest, alarm_open: bool) -> Result<MicIndicator, String> {
        if !matches!(self.state, State::Idle) {
            return self.refuse(req, "a call is already in progress");
        }
        match req.purpose {
            Purpose::Emergency if !alarm_open => self.refuse(req, "no open alarm for this apartment: use a check-in call"),
            Purpose::Emergency | Purpose::ResidentCall => {
                self.audit.push(AuditEntry::Opened { caller: req.caller.clone(), purpose: req.purpose, t: req.t, accepted_by_resident: false });
                let since = req.t;
                self.state = State::Open { req, since };
                Ok(MicIndicator::Live)
            }
            Purpose::Family if !self.consent.family_calls => self.refuse(req, "the care plan records no consent to family calls"),
            Purpose::Family if is_night(&self.consent, req.local_time_s) => self.refuse(req, "family calls are not put through at night"),
            Purpose::CheckIn | Purpose::Family => {
                self.state = State::Ringing { req };
                Ok(MicIndicator::Off)
            }
        }
    }

    fn refuse(&mut self, req: CallRequest, reason: &str) -> Result<MicIndicator, String> {
        self.audit.push(AuditEntry::Refused { caller: req.caller, purpose: req.purpose, t: req.t, reason: reason.into() });
        Err(reason.into())
    }

    /// The resident accepted a ringing call.
    pub fn accept(&mut self, t: f64) -> Result<MicIndicator, String> {
        match std::mem::replace(&mut self.state, State::Idle) {
            State::Ringing { req } => {
                self.audit.push(AuditEntry::Opened { caller: req.caller.clone(), purpose: req.purpose, t, accepted_by_resident: true });
                self.state = State::Open { req, since: t };
                Ok(MicIndicator::Live)
            }
            other => {
                self.state = other;
                Err("no call is ringing".into())
            }
        }
    }

    pub fn hang_up(&mut self, t: f64, by: &str) {
        match std::mem::replace(&mut self.state, State::Idle) {
            State::Open { req, since } => {
                self.audit.push(AuditEntry::Closed { caller: req.caller, purpose: req.purpose, t, seconds: t - since, by: by.into() })
            }
            State::Ringing { req } => self.audit.push(AuditEntry::Refused { caller: req.caller, purpose: req.purpose, t, reason: format!("ended by {by} before it was accepted") }),
            State::Idle => {}
        }
    }

    /// Timeouts: an unanswered ring, an over-long call.
    pub fn tick(&mut self, t: f64) {
        match &self.state {
            State::Ringing { req } if t - req.t > RING_TIMEOUT_S => self.hang_up(t, "no answer"),
            State::Open { since, .. } if t - since > MAX_CALL_S => self.hang_up(t, "time limit"),
            _ => {}
        }
    }

    /// Whether audio frames may flow now.
    pub fn may_stream(&self) -> bool {
        matches!(self.state, State::Open { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(p: Purpose, t: f64, local: f64) -> CallRequest {
        CallRequest { caller: "staff-1".into(), purpose: p, t, local_time_s: local }
    }

    #[test]
    fn an_emergency_opens_at_once_only_with_an_open_alarm() {
        let mut s = Session::new(CarePlanConsent::default());
        assert!(s.request(req(Purpose::Emergency, 0.0, 7800.0), false).is_err());
        assert_eq!(s.request(req(Purpose::Emergency, 1.0, 7800.0), true), Ok(MicIndicator::Live));
        assert!(s.may_stream());
        s.hang_up(61.0, "staff-1");
        assert!(matches!(s.audit.last(), Some(AuditEntry::Closed { seconds, .. }) if (*seconds - 60.0).abs() < 1e-9));
        assert_eq!(s.mic(), MicIndicator::Off);
    }

    #[test]
    fn a_check_in_needs_the_residents_answer_and_rings_out() {
        let mut s = Session::new(CarePlanConsent::default());
        assert_eq!(s.request(req(Purpose::CheckIn, 0.0, 40_000.0), false), Ok(MicIndicator::Off));
        assert!(!s.may_stream(), "no audio while ringing");
        s.tick(31.0);
        assert!(matches!(s.state, State::Idle));
        s.request(req(Purpose::CheckIn, 40.0, 40_000.0), false).unwrap();
        assert_eq!(s.accept(45.0), Ok(MicIndicator::Live));
    }

    #[test]
    fn family_calls_need_consent_and_not_at_night() {
        let mut s = Session::new(CarePlanConsent::default());
        assert!(s.request(req(Purpose::Family, 0.0, 50_000.0), false).is_err());
        let mut s = Session::new(CarePlanConsent { family_calls: true, ..CarePlanConsent::default() });
        assert!(s.request(req(Purpose::Family, 0.0, 2.0 * 3600.0), false).is_err(), "02:00 is night");
        assert!(s.request(req(Purpose::Family, 0.0, 15.0 * 3600.0), false).is_ok());
    }
}
