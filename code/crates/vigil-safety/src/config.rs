//! Limits and timings of the safety controller. The integrator builds this
//! from the robot design (vigil-hw `RobotDesign`; vigil-world
//! `robot_body::safety_config`); there is no `Default`, so the controller
//! cannot run on numbers that differ from the design. `DESIGN_DEFAULT` is the
//! default design's configuration written out, for this no_std crate's own
//! tests and the `vigil-safety-link` bring-up tool, which cannot reach
//! vigil-hw; vigil-world's tests/safety_config.rs holds it equal to
//! `safety_config(&RobotDesign::DEFAULT)`, field for field.

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct SafetyConfig {
    /// Control loop rate of the controller firmware [D].
    pub tick_hz: f32,
    /// Speed limits by zone (PLAN §5.4).
    pub v_room: f32,
    pub v_corridor: f32,
    /// Yaw-rate limit [D].
    pub omega_max: f32,
    /// Acceleration, braking and yaw-acceleration limits.
    pub accel: f32,
    pub brake: f32,
    pub alpha: f32,
    /// Overspeed: the measured speed (the wheels' mean) above `factor ×` the
    /// speed limit, or the measured yaw rate (the wheels' difference / 2 ×
    /// `wheel_offset_m`) above `factor × omega_max`, for longer than `time`.
    pub overspeed_factor: f32,
    pub overspeed_time_s: f32,
    /// Heartbeat: a valid motion request must arrive at least this often [D].
    pub heartbeat_timeout_s: f32,
    /// A bumper switch must stay closed this long to count [D].
    pub bumper_debounce_s: f32,
    /// Cliff sensors: slant range to a flat floor, the range increase that
    /// counts as a drop, and how many consecutive samples confirm it.
    pub cliff_floor_range_m: f32,
    pub cliff_trip_m: f32,
    pub cliff_confirm: u8,
    /// The two e-stop contacts may disagree this long before it is a wiring fault [D].
    pub estop_discrepancy_s: f32,
    /// The e-stop's delay relay opens motor power this long after a press,
    /// whatever the controller does (stop category 1 by hardware) [D].
    pub estop_power_delay_s: f32,
    /// Below this speed, at every wheel, the robot counts as stopped [D].
    pub standstill_m_s: f32,
    /// Drive wheel distance from the base centre (half the track, vigil-hw
    /// `wheel_offset`): each wheel's commanded speed is v ∓ ω × this.
    pub wheel_offset_m: f32,
    /// Stop monitoring (safe stop 1 with ramp monitoring): while stopping, a
    /// wheel's measured speed above its commanded ramp by this margin for
    /// this long removes torque at once [D].
    pub stop_monitor_margin_m_s: f32,
    pub stop_monitor_time_s: f32,
    /// Holding brakes: time from coil power on until the brake has released
    /// (datasheet separation time t2), and how long they stay released after
    /// the last motion before the springs are let back on [D].
    pub brake_release_s: f32,
    pub brake_idle_s: f32,
}

/// The default design's configuration, as vigil-world `robot_body::safety_config`
/// builds it from vigil-hw `RobotDesign::DEFAULT` (held equal by vigil-world's
/// tests/safety_config.rs; update both together). Each field's source: a
/// `RobotDesign` field (vigil-hw design.rs) as f32, or a value
/// `safety_config` sets itself.
pub const DESIGN_DEFAULT: SafetyConfig = SafetyConfig {
    tick_hz: 1000.0,                // RobotDesign::safety_tick_hz
    v_room: 0.6,                    // RobotDesign::max_speed_room
    v_corridor: 1.0,                // RobotDesign::max_speed_corridor
    omega_max: 1.5,                 // RobotDesign::max_omega
    accel: 0.6,                     // RobotDesign::max_accel
    brake: 1.0,                     // RobotDesign::max_brake
    alpha: 2.5,                     // RobotDesign::max_alpha
    overspeed_factor: 1.1,          // safety_config
    overspeed_time_s: 0.05,         // safety_config
    heartbeat_timeout_s: 0.15,      // safety_config
    bumper_debounce_s: 0.005,       // RobotDesign::bumper_debounce_s
    cliff_floor_range_m: 0.36769554, // RobotDesign::cliff_floor_range(): cliff_height 0.26 m / cos cliff_tilt_deg 45°
    cliff_trip_m: 0.036769554,      // RobotDesign::cliff_trip_range(): cliff_drop 0.026 m / cos cliff_tilt_deg 45°
    cliff_confirm: 2,               // safety_config
    estop_discrepancy_s: 0.05,      // safety_config
    estop_power_delay_s: 1.5,       // RobotDesign::estop_relay_delay_s
    standstill_m_s: 0.01,           // safety_config
    wheel_offset_m: 0.18,           // RobotDesign::wheel_offset
    stop_monitor_margin_m_s: 0.1,   // safety_config
    stop_monitor_time_s: 0.1,       // safety_config
    brake_release_s: 0.033,         // RobotDesign::brake_release_s
    brake_idle_s: 1.0,              // safety_config
};
