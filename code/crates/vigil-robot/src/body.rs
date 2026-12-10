//! Targets for the robot's body actuators and indicators.

use vigil_core::robot::LightMode;

/// Desired neck, head, light and shutter. The actuators move towards these at
/// their own rate limits.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct BodyTargets {
    pub neck_m: f32,
    pub head_pitch_rad: f32,
    pub light: LightMode,
    /// Camera privacy shutter. Opens only in an emergency response, under the
    /// resident's prior consent (docs/PLAN.md §1a, video policy).
    pub shutter_open: bool,
}

impl BodyTargets {
    /// Parked for the night: neck low and quiet, lights off (the ceiling node watches).
    pub fn night_watch() -> Self {
        BodyTargets {
            neck_m: 0.35,
            head_pitch_rad: 0.0,
            light: LightMode::Off,
            shutter_open: false,
        }
    }

    pub fn path_light() -> Self {
        BodyTargets {
            neck_m: 0.55,
            head_pitch_rad: -0.2,
            light: LightMode::AmberPath,
            shutter_open: false,
        }
    }

    pub fn driving() -> Self {
        BodyTargets {
            neck_m: 0.30,
            head_pitch_rad: 0.0,
            light: LightMode::AmberPath,
            shutter_open: false,
        }
    }

    pub fn responding() -> Self {
        BodyTargets {
            neck_m: 0.15,
            head_pitch_rad: -0.6,
            light: LightMode::Talking,
            shutter_open: true,
        }
    }

    /// A video call the resident started: head up to a seated person's eye
    /// line, the talking light, the shutter open [D].
    pub fn video_call() -> Self {
        BodyTargets {
            neck_m: 0.45,
            head_pitch_rad: 0.0,
            light: LightMode::Talking,
            shutter_open: true,
        }
    }

    pub fn alert_driving() -> Self {
        BodyTargets {
            neck_m: 0.30,
            head_pitch_rad: 0.0,
            light: LightMode::Attention,
            shutter_open: false,
        }
    }
}
