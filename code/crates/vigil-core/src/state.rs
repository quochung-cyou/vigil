//! Person states, roles and health outputs.

use crate::time::Nanos;
use serde::{Deserialize, Serialize};

/// What a person is doing. The first fourteen mirror the states an ambient
/// care-monitoring system needs (in bed, seated, upright, on the floor,
/// location). `Walking` (walking without an aid) is separate because it
/// drives its own alarm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum PersonState {
    LyingInBed,
    SittingInBed,
    SittingOnBedEdge,
    SittingInChair,
    SittingInWheelchair,
    Standing,
    WalkingWithAid,
    Walking,
    Kneeling,
    SittingOnFloor,
    LyingOnFloor,
    OutOfView,
    InBathroom,
    InCommonArea,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum Role {
    Resident,
    Staff,
    Visitor,
    Unknown,
}

/// Whether a breathing estimate may be reported, and if not, why.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BreathingFlag {
    /// Reportable.
    #[default]
    Ok,
    /// The breathing modulation is too weak above the noise floor.
    LowSignal,
    /// No dominant breathing peak (irregular breathing, pauses the
    /// amplitude-contrast test did not catch, or noise).
    Irregular,
    /// Body motion inside the analysis window.
    Motion,
    /// The breathing motion collapses inside the analysis window (a breath
    /// pause, or breaths that become very shallow): the ceiling radar's
    /// amplitude-contrast test (vigil-radar `CEILING_MIN_AMPLITUDE_CONTRAST`).
    Pause,
}

impl BreathingFlag {
    /// Every flag, `Ok` first.
    pub const ALL: [BreathingFlag; 5] = [BreathingFlag::Ok, BreathingFlag::LowSignal, BreathingFlag::Irregular, BreathingFlag::Motion, BreathingFlag::Pause];

    /// The flag's name in the records and traces the product writes (the
    /// contract's `SpectrumEstimate::flag`, the lab's records).
    pub fn name(self) -> &'static str {
        match self {
            BreathingFlag::Ok => "ok",
            BreathingFlag::LowSignal => "lowSignal",
            BreathingFlag::Irregular => "irregular",
            BreathingFlag::Motion => "motion",
            BreathingFlag::Pause => "pause",
        }
    }
}

/// A breathing-rate estimate with its quality.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BreathingEstimate {
    pub t: Nanos,
    pub rate_bpm: f32,
    /// Ratio of the spectral peak to the mean power in the breathing band.
    pub quality: f32,
    /// Distance from the sensor to the analysed body surface, metres.
    pub distance_m: f32,
    /// Single-sweep echo SNR at the analysed range, estimated from the IQ
    /// (noise floor from sweep-to-sweep differences), dB.
    #[serde(default)]
    pub echo_snr_db: f32,
    /// Breathing-modulation SNR at the analysed range: slow-time variance of
    /// the frame-mean IQ over the window above its noise floor, dB.
    #[serde(default)]
    pub motion_snr_db: f32,
    /// Whether the product reports this estimate.
    #[serde(default)]
    pub flag: BreathingFlag,
}

impl BreathingEstimate {
    /// The product reports only estimates without a flag.
    pub fn reportable(&self) -> bool {
        self.flag == BreathingFlag::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every flag is in ALL once, with its own name; only Ok is reported.
    #[test]
    fn every_breathing_flag_has_one_name_and_only_ok_is_reported() {
        let names: Vec<&str> = BreathingFlag::ALL.iter().map(|f| f.name()).collect();
        assert_eq!(names, ["ok", "lowSignal", "irregular", "motion", "pause"]);
        for f in BreathingFlag::ALL {
            // A new variant fails to compile here until ALL and this list have it.
            let listed = match f {
                BreathingFlag::Ok | BreathingFlag::LowSignal | BreathingFlag::Irregular | BreathingFlag::Motion | BreathingFlag::Pause => true,
            };
            assert!(listed);
            let e = BreathingEstimate { t: Nanos(0), rate_bpm: 14.0, quality: 5.0, distance_m: 1.6, echo_snr_db: 20.0, motion_snr_db: 20.0, flag: f };
            assert_eq!(e.reportable(), f == BreathingFlag::Ok, "{f:?}");
        }
    }
}
