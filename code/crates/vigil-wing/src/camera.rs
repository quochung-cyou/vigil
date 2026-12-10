//! The room nodes' cameras in the home run.
//!
//! Each apartment's ceiling camera and its perception run inside the
//! apartment engine, behind the apartment's product bus
//! (`vigil_world::World::camera_scene`, `render_cameras`, `camera_frame`;
//! the home renders all apartments in one batch): vigil-optics renders what the IR
//! camera sees (LED and moonlight, camera equation, shot and read noise,
//! auto-exposure, 10-bit ADC, the camera's 8-bit 320 × 180 output) and
//! vigil-perception's INT8 network, decoding, tracking and state filter
//! estimate the resident's state. The care engine gets that estimate only;
//! a perception error stops the run (no fallback to the truth).

use std::path::PathBuf;

/// The INT8 model perception/export.py writes (vigil-world's single definition).
pub fn default_model() -> PathBuf {
    vigil_world::world::default_perception_model()
}
