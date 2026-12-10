//! Care events produced by the device (alarm rules, robot missions).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum Severity {
    /// Logged only.
    Info,
    /// Staff notified, no sound.
    Alert,
    /// Staff notified with sound; needs acknowledgement.
    Alarm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum EventKind {
    StateChanged,
    SittingOnBedEdge,
    BedExit,
    WalkingWithoutAid,
    AidOutOfReach,
    Fall,
    LongBathroomStay,
    RobotDispatched,
    RobotArrived,
    /// Recorded before the 2026-11-15 descope; nothing produces it. The robot
    /// put the walking aid at the bedside: walker delivery is descoped
    /// (docs/results/walker_delivery_descoped.md); kept so recorded nights,
    /// the HIL's pinned input and the cloud's stored episodes still read.
    RobotBroughtAid,
    RobotBreathingCheck,
    StaffAcknowledged,
    StaffArrived,
    Resolved,
    /// The robot's depth camera checked the person the room node reported on the floor.
    RobotDepthCheck,
    /// The robot's head-camera privacy shutter opened (an emergency with the
    /// resident's prior consent, or a video call the resident started).
    RobotCameraOpened,
    /// The shutter closed again.
    RobotCameraClosed,
    /// At night the resident stood in one of the apartment's exit zones for the care
    /// plan's dwell time (vigil_care::door).
    AtApartmentDoor,
    /// At night the resident's track was lost at a door out of the apartment: they
    /// left through it. An Alarm for a wander risk, else an Alert.
    LeftApartment,
    /// The resident pressed the E-Call pendant (a social alarm call, EN 50134).
    ECall,
    /// The resident cancelled the call at the pendant; the alarm stays open for staff.
    ECallCancelled,
    /// The pendant missed its supervision check-ins: the resident has no working call button.
    PendantNotHeard,
    /// The pendant was heard again after it was reported missing.
    PendantHeardAgain,
    /// The pendant's battery reported low; it needs charging or a new cell.
    PendantLowBattery,
    /// A carer's two-way audio call into the room opened (chime played, amber light on).
    AudioCallOpened,
    /// The audio call closed (microphone off).
    AudioCallClosed,
    /// The robot left a dispatch it did not finish; the reason is in the
    /// message ("staff took over", "resident back in bed", ...).
    RobotStoodDown,
    /// The robot's safety controller stopped it (bumper, cliff, e-stop, a
    /// fault: its Stopping or TorqueOff state) while its mission wanted to
    /// move; said once a stop ("Robot stopped by its safety controller:
    /// <reason>"). The mission asks for no motion while it lasts. During an
    /// alarm episode it is that episode's response; with none open, one
    /// staff notice from the room node, never a resident alarm
    /// (vigil_care::notices).
    RobotSafetyStop,
    /// The room node is not running the resident's commissioned care plan:
    /// from boot it runs the product's default care plan (vigil_care::defaults)
    /// until it is provisioned, and a care plan it refuses leaves it on the
    /// plan it had. A silent notice to staff, never an alarm episode
    /// (vigil_care::notices).
    CareNotProvisioned,
    /// The room node was provisioned with the resident's commissioned care
    /// plan after it had told staff it was not (`CareNotProvisioned`).
    CareProvisioned,
}

/// A carer's action on an alarm episode in the staff app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum StaffActionKind {
    Acknowledge,
    Arrive,
    Resolve,
}

impl StaffActionKind {
    /// The action behind a staff-app event (the staff app records one event per applied action).
    pub fn of_event(kind: EventKind) -> Option<StaffActionKind> {
        match kind {
            EventKind::StaffAcknowledged => Some(StaffActionKind::Acknowledge),
            EventKind::StaffArrived => Some(StaffActionKind::Arrive),
            EventKind::Resolved => Some(StaffActionKind::Resolve),
            _ => None,
        }
    }

    /// The staff-app event an applied action is recorded as.
    pub fn event(self) -> EventKind {
        match self {
            StaffActionKind::Acknowledge => EventKind::StaffAcknowledged,
            StaffActionKind::Arrive => EventKind::StaffArrived,
            StaffActionKind::Resolve => EventKind::Resolved,
        }
    }

    /// Lower case, as in command ids.
    pub fn name(self) -> &'static str {
        match self {
            StaffActionKind::Acknowledge => "acknowledge",
            StaffActionKind::Arrive => "arrive",
            StaffActionKind::Resolve => "resolve",
        }
    }
}

/// An alarm episode's key on its room node (vigil_care::episode); with the
/// node's serial, unique for good. The one definition: the care rules, the
/// node bus and the cloud's signed commands share it and its encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct EpisodeKey {
    /// The node's boot counter when the episode opened (persisted, for order).
    pub boot: u32,
    /// That boot's random nonce (for uniqueness), 16 hex digits on the wire.
    #[serde(with = "crate::hex_u64")]
    #[cfg_attr(feature = "ts", ts(type = "string"))]
    pub nonce: u64,
    /// The episode's id in that boot, from 1 in opening order.
    pub id: u32,
}

/// How the resident was moved after the checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum MoveMethod {
    /// Got up unaided once the checks found nothing.
    Unaided,
    /// Helped up by staff (no signs of fracture or spinal injury).
    StaffAssisted,
    /// Mechanical lifting aid (hoist, inflatable lifting cushion).
    LiftingEquipment,
    /// Flat lifting / scoop by emergency services.
    FlatLifting,
    /// Not moved until medical help arrived.
    NotMoved,
}

/// The post-fall checks, after NICE quality standard QS86 (Falls in older
/// people, 2015, updated 2017), statements 4–6: check for signs or
/// symptoms of fracture and potential spinal injury before moving the
/// person (4); if present, move them with safe manual handling methods (5);
/// a medical examination follows (6). QS86 states them for hospital
/// inpatients; applying them to residential care is a design decision [D].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct PostFallChecks {
    /// Statement 4, checked before moving: signs or symptoms of fracture.
    pub fracture_signs: bool,
    /// Statement 4, checked before moving: potential for spinal injury.
    pub spinal_injury_signs: bool,
    /// Statement 5: with either sign, only lifting equipment, flat lifting or not moving.
    pub moved: MoveMethod,
    /// Statement 6: who examines the resident (GP, nurse, paramedic) — requested or done.
    pub medical_examination_by: String,
    /// Was the head hit, as far as staff could tell.
    pub head_injury_suspected: bool,
}

impl PostFallChecks {
    /// QS86 statement 5, unmet.
    pub const MOVED_WITH_SIGNS: &'static str =
        "with signs of fracture or spinal injury the resident is moved only with lifting equipment, flat lifting, or not at all (QS86 statement 5)";
    /// QS86 statement 6, unmet.
    pub const NO_EXAMINER: &'static str = "name who examines the resident (QS86 statement 6)";
    /// A fall resolved without the checks.
    pub const MISSING: &'static str = "a fall is resolved with the post-fall checks (NICE QS86 statements 4-6)";

    /// What keeps these checks from being complete, in statement order
    /// (empty: complete). The one rule: the room node refuses a fall's
    /// resolution on it (vigil_care::episode); the cloud and the staff
    /// app's form show the same reasons.
    pub fn problems(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        let signs = self.fracture_signs || self.spinal_injury_signs;
        let safe = matches!(self.moved, MoveMethod::LiftingEquipment | MoveMethod::FlatLifting | MoveMethod::NotMoved);
        if signs && !safe {
            out.push(Self::MOVED_WITH_SIGNS);
        }
        if self.medical_examination_by.trim().is_empty() {
            out.push(Self::NO_EXAMINER);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checks(fracture: bool, moved: MoveMethod, by: &str) -> PostFallChecks {
        PostFallChecks {
            fracture_signs: fracture,
            spinal_injury_signs: false,
            moved,
            medical_examination_by: by.into(),
            head_injury_suspected: false,
        }
    }

    #[test]
    fn post_fall_checks_follow_qs86_statements_5_and_6() {
        assert!(checks(false, MoveMethod::StaffAssisted, "GP").problems().is_empty());
        assert!(checks(true, MoveMethod::LiftingEquipment, "Paramedic").problems().is_empty());
        assert_eq!(checks(true, MoveMethod::StaffAssisted, "GP").problems(), vec![PostFallChecks::MOVED_WITH_SIGNS]);
        assert_eq!(
            checks(true, MoveMethod::Unaided, "  ").problems(),
            vec![PostFallChecks::MOVED_WITH_SIGNS, PostFallChecks::NO_EXAMINER]
        );
    }

    #[test]
    fn an_episode_key_carries_its_nonce_as_16_hex_digits() {
        let k = EpisodeKey { boot: 3, nonce: u64::MAX - 1, id: 2 };
        let json = serde_json::to_string(&k).unwrap();
        assert_eq!(json, r#"{"boot":3,"nonce":"fffffffffffffffe","id":2}"#);
        assert_eq!(serde_json::from_str::<EpisodeKey>(&json).unwrap(), k);
    }

    #[test]
    fn every_applied_staff_action_has_its_event_and_back() {
        for a in [StaffActionKind::Acknowledge, StaffActionKind::Arrive, StaffActionKind::Resolve] {
            assert_eq!(StaffActionKind::of_event(a.event()), Some(a));
        }
    }
}
