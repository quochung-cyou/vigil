//! Care staff timings [D], shared by the home's night staff model
//! (vigil-wing): acknowledging a call in the staff app, getting ready, and
//! the walking speed through the building.

#[derive(Clone, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct StaffTiming {
    pub ack_delay_s: f32,
    pub arrival_delay_s: f32,
    pub walk_speed_m_s: f32,
    pub prepare_s: f32,
}

impl Default for StaffTiming {
    fn default() -> Self {
        StaffTiming {
            ack_delay_s: 18.0,
            arrival_delay_s: 45.0,
            walk_speed_m_s: 1.1,
            prepare_s: 6.0,
        }
    }
}

/// The measured response these timings are compressed against, s: call
/// lights in 4 US skilled nursing homes (201 calls, call to entering the
/// room) were answered in 9 min on average, about half after the homes'
/// 5-min standard (Ali & Li, J Med Internet Res 2020;22(3):e16252,
/// doi:10.2196/16252, PMC7148550). The paper gives no distribution, and it
/// measures call lights, not fall or bed-exit alarms (audit C-09).
pub const MEASURED_CALL_LIGHT_MEAN_S: f32 = 540.0;

/// What the website shows beside every staff response time these timings
/// produce (audit C-09): this short form under the number, [`TIMING_NOTE`]
/// on hover. It goes with the timings: measured timings need a new note.
pub const TIMING_NOTE_SHORT: &str = "simulated carer, demonstration timing";
/// The full note behind [`TIMING_NOTE_SHORT`].
pub const TIMING_NOTE: &str = "Simulated carers, on a demonstration timing shorter than measured \
responses: in four US nursing homes, call lights were answered in 9 min on average (Ali & Li, \
J Med Internet Res 2020;22(3):e16252, doi:10.2196/16252).";

#[cfg(test)]
mod tests {
    use super::*;

    /// The note for the website, next to the TS bindings, written by the
    /// same `cargo test` that writes them (as vigil_contract's wall-clock cases).
    #[test]
    fn write_the_timing_note_for_the_web() {
        let Ok(dir) = std::env::var("TS_RS_EXPORT_DIR") else {
            panic!("TS_RS_EXPORT_DIR is set by code/.cargo/config.toml");
        };
        let note = serde_json::json!({
            "short": TIMING_NOTE_SHORT,
            "full": TIMING_NOTE,
            "measuredMeanS": MEASURED_CALL_LIGHT_MEAN_S,
        });
        let path = std::path::Path::new(&dir).join("staffTimingNote.json");
        let json = serde_json::to_string_pretty(&note).unwrap() + "\n";
        std::fs::write(&path, json).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    }

    /// The note states the measured mean it is compressed against.
    #[test]
    fn the_note_states_the_measured_mean() {
        let min = MEASURED_CALL_LIGHT_MEAN_S / 60.0;
        assert_eq!(min, 9.0);
        assert!(TIMING_NOTE.contains(&format!("{min} min on average")), "{TIMING_NOTE}");
        assert!(TIMING_NOTE.contains("doi:10.2196/16252"));
    }
}
