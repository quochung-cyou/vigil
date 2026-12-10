//! Collects frames, events and vitals into a contract `Recording`.

use vigil_contract::*;
use vigil_core::care::{EventKind, Severity};
use vigil_core::state::PersonState;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Recorder {
    /// The resident the events refer to.
    pub resident_id: String,
    pub frames: Vec<WorldFrame>,
    pub events: Vec<CareEvent>,
    pub breathing: Vec<BreathingSample>,
}

impl Recorder {
    pub fn event(
        &mut self,
        t: f32,
        kind: EventKind,
        severity: Severity,
        source: &str,
        message: &str,
        state: Option<PersonState>,
    ) {
        self.events.push(CareEvent {
            t,
            kind,
            severity,
            resident_id: self.resident_id.clone(),
            source: source.into(),
            message: message.into(),
            state,
        });
    }

    pub fn finish(
        self,
        meta: RecordingMeta,
        layout: Layout,
        residents: Vec<ResidentInfo>,
        robot: RobotSpec,
        devices: Vec<DeviceSpec>,
        sensors: Vec<SensorSpec>,
    ) -> Recording {
        Recording {
            meta,
            layout,
            residents,
            robot,
            devices,
            sensors,
            frames: self.frames,
            events: self.events,
            breathing: self.breathing,
            lidar_spec: None,
            nav_map: None,
            radar_traces: Vec::new(),
            episodes: Vec::new(),
        }
    }
}

/// The LiDAR note, from the model's own constants.
fn lidar_note() -> String {
    use vigil_sim::lidar::*;
    format!(
        "LiDAR: Slamtec RPLIDAR C1 by geometric ray casting (features far larger than the 905 nm wavelength) in the {:.2} m scan plane: {} rays of {}°; walls with door gaps, furniture boxes taller than the plane, the walker at its pose, people by posture as cylinders (a person lying on the floor stays below the plane). Maximum range from the power law through the datasheet points ({:.0} % → {:.0} m, {:.0} % → {:.0} m) with Lambertian incidence; Gaussian range noise σ = {:.0} mm (datasheet ±{:.0} mm as {:.0}σ). The LiDAR spins while the robot is out of its dock; one scan every {} s is recorded. Navigation plans on the apartment's site map, not on the scans.",
        crate::devices::LIDAR_MOUNT_M,
        rays_per_scan(),
        ANGLE_STEP_DEG,
        WHITE_TARGET.reflectivity * 100.0,
        WHITE_TARGET.range_m,
        BLACK_TARGET.reflectivity * 100.0,
        BLACK_TARGET.range_m,
        range_sigma_m() * 1e3,
        ACCURACY_M * 1e3,
        ACCURACY_SIGMAS,
        crate::lidar_scene::LIDAR_SCAN_INTERVAL_S,
    )
}

/// What each part of this recording actually solves (shown on the physics page).
pub fn physics_notes() -> Vec<String> {
    let mut notes: Vec<String> = [
        "Radar: A121 60 GHz pulsed-coherent signal model per sweep - two-way carrier phase -4πR/λ, Acconeer radar-loop-gain equation with datasheet RLG, Gaussian wavelet with the datasheet radial resolution, datasheet beam widths (ceiling unit: 20 mm lens aperture model), image-method floor and wall mirrors, thermal noise. Breathing rates come from the product's vigil-radar pipeline, compared with the exact number of simulated breaths in each window.",
        "Robot: planar unicycle kinematics with acceleration and actuator rate limits; missions by the product's vigil-robot; planning and control by vigil-nav (A*, line-of-sight smoothing, pure pursuit) on the occupancy grid the product makes of the apartment's confirmed floor plan (vigil-mapping floor_plan::grid, from its commissioning message), driving on its own localisation from its commissioned dock.",
        "Alarms: the product's vigil-care rules with 0.5 s debouncing and a night window.",
        "Residents and staff: behaviour models: each resident's night plan (postures and timings, a sideways fall), walking on planned paths through the building at the resident's gait speed, and the night staff answering the calls. Breathing is vigil-sim's breath-by-breath respiration model (each breath's period, depth and events, set by what the behaviour model says the person is doing) with a heartbeat.",
        "Perception: the alarm rules and the robot get only what the room node's camera perception reported: the radiometric IR render of the ceiling camera (vigil-optics) analysed by the INT8 VigilNet model through tract (vigil-perception). The true states are recorded beside the estimates for scoring only.",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    notes.insert(2, lidar_note());
    notes
}
