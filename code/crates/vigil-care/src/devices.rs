//! The room's devices as care alerts: the E-Call pendant's receiver
//! (vigil-ecall) and the two-way audio call (vigil-audio). Each producer
//! converts its own events into a `DeviceEvent`; the care node feeds the
//! alert into the same alarm episodes as the camera's rules, so an E-Call
//! press is acknowledged, attended and resolved by a carer like a fall.
//!
//! Severities [D]:
//! - a press is an Alarm: the resident asked for help; it sounds in the
//!   staff app and only a carer closes it;
//! - a cancel at the pendant is Info: a resident who cancels may still need
//!   help, so the alarm stays open until a carer resolves it;
//! - a pendant not heard, or with a low battery, is an Alert: the resident's
//!   call button may not work, so staff are told, without sound;
//! - heard again, and the audio call opening and closing, are Info: the log
//!   of what happened (the robot's camera shutter events are Info likewise).

use crate::engine::Alert;
use serde::{Deserialize, Serialize};
use vigil_core::care::{EventKind, Severity};
use vigil_core::time::MonoS;

/// One event from a device in the resident's apartment. Times are on the
/// node's monotonic clock, as for `Observation::t`. It goes on the wire as it is
/// (`CareReq::Device`), so there is one definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DeviceEvent {
    ECallPressed { t: MonoS, pendant: u32, rssi_dbm: f32 },
    ECallCancelled { t: MonoS, pendant: u32 },
    PendantNotHeard { t: MonoS, pendant: u32, last_heard_t: MonoS },
    PendantHeardAgain { t: MonoS, pendant: u32 },
    PendantLowBattery { t: MonoS, pendant: u32, volts: f32 },
    /// `purpose` is the caller's reason as staff read it ("emergency", "check-in", ...).
    AudioCallOpened { t: MonoS, caller: String, purpose: String },
    AudioCallClosed { t: MonoS, caller: String, seconds: f32, by: String },
}

impl DeviceEvent {
    pub fn t(&self) -> MonoS {
        match self {
            DeviceEvent::ECallPressed { t, .. }
            | DeviceEvent::ECallCancelled { t, .. }
            | DeviceEvent::PendantNotHeard { t, .. }
            | DeviceEvent::PendantHeardAgain { t, .. }
            | DeviceEvent::PendantLowBattery { t, .. }
            | DeviceEvent::AudioCallOpened { t, .. }
            | DeviceEvent::AudioCallClosed { t, .. } => *t,
        }
    }

    /// The care alert this event raises (Info events are logged, not episodes).
    pub fn alert(&self) -> Alert {
        let (kind, severity, message) = match self {
            DeviceEvent::ECallPressed { pendant, rssi_dbm, .. } => (
                EventKind::ECall,
                Severity::Alarm,
                format!("E-Call: the resident pressed the pendant ({pendant:08X}, received at {rssi_dbm:.0} dBm)"),
            ),
            DeviceEvent::ECallCancelled { pendant, .. } => (
                EventKind::ECallCancelled,
                Severity::Info,
                format!("E-Call cancelled at the pendant ({pendant:08X}); the alarm stays open until a carer resolves it"),
            ),
            DeviceEvent::PendantNotHeard { t, pendant, last_heard_t } => (
                EventKind::PendantNotHeard,
                Severity::Alert,
                format!(
                    "Pendant {pendant:08X} not heard for {:.0} s: the resident's call button may not work",
                    *t - *last_heard_t
                ),
            ),
            DeviceEvent::PendantHeardAgain { pendant, .. } => {
                (EventKind::PendantHeardAgain, Severity::Info, format!("Pendant {pendant:08X} heard again"))
            }
            DeviceEvent::PendantLowBattery { pendant, volts, .. } => (
                EventKind::PendantLowBattery,
                Severity::Alert,
                format!("Pendant {pendant:08X} battery low ({volts:.2} V): charge it or fit a new cell"),
            ),
            DeviceEvent::AudioCallOpened { caller, purpose, .. } => {
                (EventKind::AudioCallOpened, Severity::Info, format!("Two-way audio open: {caller}, {purpose}"))
            }
            DeviceEvent::AudioCallClosed { caller, seconds, by, .. } => (
                EventKind::AudioCallClosed,
                Severity::Info,
                format!("Two-way audio with {caller} closed after {seconds:.0} s (hung up by {by})"),
            ),
        };
        Alert { t: self.t(), kind, severity, message, state: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch::{Assignment, DispatchPolicy};
    use crate::episode::{Boot, EpisodeConfig, Episodes, Outcome, Resolution, StaffCommand};
    use vigil_core::care::StaffActionKind;

    const BOOT: Boot = Boot { counter: 1, nonce: 0x5eed_0000_0000_0001 };

    /// A policy that lists no kind: only Alarms call staff.
    fn cfg() -> EpisodeConfig {
        EpisodeConfig::new(DispatchPolicy { call_staff_for: Vec::new(), assignment: Assignment::NearestFree, escalate_after_s: 120.0 }, false)
    }

    #[test]
    fn a_press_opens_an_alarm_episode_that_only_a_carer_closes() {
        let mut ep = Episodes::new(cfg(), BOOT);
        let press = DeviceEvent::ECallPressed { t: MonoS::new(10.0), pendant: 0x5EED_0001, rssi_dbm: -61.0 }.alert();
        assert_eq!((press.kind, press.severity), (EventKind::ECall, Severity::Alarm));
        ep.on_alert(&press, true);
        let open = ep.open().expect("the press opens an episode");
        assert_eq!(open.headline().kind, EventKind::ECall);
        // The resident cancels at the pendant: logged, the episode stays open.
        let cancel = DeviceEvent::ECallCancelled { t: MonoS::new(12.0), pendant: 0x5EED_0001 }.alert();
        assert_eq!(cancel.severity, Severity::Info);
        assert!(ep.on_alert(&cancel, true).is_empty());
        assert!(ep.open().is_some());
        let key = ep.open().unwrap().key();
        for (t, action) in [(40.0, StaffActionKind::Acknowledge), (90.0, StaffActionKind::Arrive), (95.0, StaffActionKind::Resolve)] {
            let cmd = StaffCommand { t: MonoS::new(t), episode: key, action, post_fall: None, by: Some("carer-2".into()), command_id: None };
            assert!(matches!(ep.on_staff(&cmd), Outcome::Applied(_)), "{action:?}");
        }
        assert!(ep.open().is_none());
        assert_eq!(ep.all()[0].resolution, Some(Resolution::Staff));
    }

    #[test]
    fn a_silent_pendant_tells_staff_without_sound_and_audio_calls_are_logged() {
        let missing = DeviceEvent::PendantNotHeard { t: MonoS::new(3700.0), pendant: 7, last_heard_t: MonoS::new(100.0) }.alert();
        assert_eq!((missing.kind, missing.severity), (EventKind::PendantNotHeard, Severity::Alert));
        assert!(missing.message.contains("3600 s"), "{}", missing.message);
        let low = DeviceEvent::PendantLowBattery { t: MonoS::new(1.0), pendant: 7, volts: 2.31 }.alert();
        assert_eq!((low.kind, low.severity), (EventKind::PendantLowBattery, Severity::Alert));
        for e in [
            DeviceEvent::PendantHeardAgain { t: MonoS::new(1.0), pendant: 7 },
            DeviceEvent::AudioCallOpened { t: MonoS::new(1.0), caller: "carer-2".into(), purpose: "check-in".into() },
            DeviceEvent::AudioCallClosed { t: MonoS::new(61.0), caller: "carer-2".into(), seconds: 60.0, by: "carer-2".into() },
        ] {
            let a = e.alert();
            assert_eq!(a.severity, Severity::Info, "{:?}", a.kind);
            assert_eq!(a.t, e.t());
            assert!(Episodes::new(cfg(), BOOT).on_alert(&a, true).is_empty(), "{:?} opened an episode", a.kind);
        }
    }
}
