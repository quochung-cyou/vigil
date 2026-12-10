//! Dimensions and motion limits of the care robot (docs/PLAN.md §5.4).
//! Metres, kilograms, seconds. Frame: x forward, y left, z up; origin on the
//! floor under the base centre.
//!
//! This is the one source for the robot's geometry: vigil-world builds its
//! `RobotSpec` and body limits from it, the URDF/MJCF/BOM are generated from
//! it, and the website draws the robot from its export (`vigil_robot_files
//! --web-out`). Every number is a design decision [D] unless its doc comment
//! names a datasheet or a computation.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RobotDesign {
    pub base_radius: f64,
    pub base_height: f64,
    pub shell_thickness: f64,
    /// Rise of the domed top above the cylindrical wall [D].
    pub dome_rise: f64,
    pub wheel_radius: f64,
    pub wheel_width: f64,
    /// Lateral distance of each drive wheel from the centre.
    pub wheel_offset: f64,
    pub caster_radius: f64,
    /// Radius of the circle the six ground contacts sit on (hexagon).
    pub contact_radius: f64,
    pub neck_radius: f64,
    pub neck_max: f64,
    pub head_radius: f64,
    pub head_height: f64,
    /// Target total mass; the ballast plate is sized to reach it [D].
    pub total_mass: f64,
    /// Floor friction coefficient for checks [M: to be measured per site].
    pub floor_friction: f64,
    pub lidar_height: f64,
    pub depth_camera_height: f64,
    /// Bumper band: outer radius and its height range above the floor [D].
    pub bumper_radius: f64,
    pub bumper_z0: f64,
    pub bumper_z1: f64,
    /// Inward travel of the compliant band before a bumper switch closes [D].
    pub bumper_pretravel: f64,
    /// Number of independent bumper switch segments around the band [D].
    pub bumper_segments: usize,
    /// Cliff ToF sensors (ST VL53L4CD) on the shell wall, tilted outward so
    /// their floor spots lie ahead of the casters and in front of the wheel tracks [D]: mount radius, height
    /// of the sensor face, tilt from vertical, and azimuths (degrees from +x).
    pub cliff_radius: f64,
    pub cliff_height: f64,
    pub cliff_tilt_deg: f64,
    pub cliff_angles_deg: [f64; 4],
    /// Floor drop that trips the cliff stop [P]: the shallowest step down the robot must
    /// not take, `step_down_limit_m` (a drop that tilts the base past `max_tilt_deg`):
    /// 2·x_c·tan 5° = 26.4 mm, with x_c = `contact_radius` · cos 30° = 150.7 mm, the front
    /// casters' distance ahead of the axle (`caster_positions`), rounded down to the millimetre. The robot works on level or ramped routes only (a
    /// commissioning requirement, DESIGN.md), so an unramped threshold that trips it is a
    /// safe stop; a stair step is far deeper.
    pub cliff_drop: f64,
    /// Steepest the base may tilt in normal driving [D]: 5°, the limit every MuJoCo check
    /// holds it to (a hard stop, a threshold run; hardware/tools/mjcf_check.py
    /// THRESHOLD_TILT_DEG 5.0). A step down that tilts it further is a
    /// fall hazard the cliff stop must prevent (ISO 13482's hazard of falling from steps as
    /// the frame; the standard's text is not indexed).
    pub max_tilt_deg: f64,
    /// Bumper band compliance: how far it can compress before the shell
    /// itself touches [D].
    pub bumper_travel: f64,
    /// Emergency stop button on the dome: angle from +x (degrees) and radius [D].
    pub estop_angle_deg: f64,
    pub estop_radius: f64,
    /// Speed limits (PLAN §5.4 [D]).
    pub max_speed_room: f64,
    pub max_speed_corridor: f64,
    /// Test speeds, not product behaviour [D]: the two slow speeds of the robot-alone threshold,
    /// ramp, step-down and cliff-noise runs (hardware/tools/mjcf_check.py, vigil-world
    /// vigil_cliff_noise), beside `max_speed_room`. Each is kept at its recorded value: vigil-hw
    /// `hitch::dock_speed_m_s` and `hitch::push_speed_m_s` for the default design, the walker
    /// hitch's dock and push speeds, before vigil-hw removed the hitch (walker delivery descoped
    /// 2026-11-15), so the pre-registered rules and the recorded results stay reproducible.
    pub test_speed_creep_m_s: f64,
    pub test_speed_slow_m_s: f64,
    /// Braking deceleration limit (PLAN §5.4 [D]) and the drive's
    /// acceleration and yaw-acceleration limits [D].
    pub max_brake: f64,
    pub max_accel: f64,
    pub max_alpha: f64,
    /// Yaw-rate limit [D].
    pub max_omega: f64,
    /// Reaction time used in the stopping-distance budget (PLAN §5.4 [D]).
    pub reaction_time: f64,
    /// Neck extension rate and head pitch rate of the actuators [D].
    pub neck_rate: f64,
    pub head_rate: f64,
    /// Dock: charging contacts mate when the base is within this distance
    /// and heading of the dock pose [D].
    pub dock_tolerance_m: f64,
    pub dock_tolerance_deg: f64,
    /// Head IR illuminator (ams OSRAM SFH 4715AS, 850 nm) beside the head
    /// camera: the NoIR camera has no light of its own at night, and the
    /// D435 projector leaves the floor near the robot dark [D]. LED count,
    /// downward tilt, drive current during an exposure and strobe duty
    /// (exposure time / frame period) [D].
    pub head_ir_leds: u32,
    pub head_ir_tilt_deg: f64,
    pub head_ir_current_a: f64,
    pub head_ir_duty: f64,
    /// Holding brakes: one spring-applied, power-off brake on each
    /// drive-wheel axle (mayr ROBA-stop-M size 2, Type 891.0, 24 VDC),
    /// released only while the safety controller enables motor power [D].
    /// Numbers from catalogue K.891 (index id mayr-roba-stop-m): nominal
    /// braking torque, DC-side response delay t11 and connection time t1,
    /// separation (release) time t2, coil power at nominal voltage, mass.
    pub brake_torque_nm: f64,
    pub brake_response_s: f64,
    pub brake_connect_s: f64,
    pub brake_release_s: f64,
    pub brake_power_w: f64,
    pub brake_mass_kg: f64,
    /// Holding voltage after release as a fraction of nominal (catalogue:
    /// "the holding voltage may be lower than the nominal voltage, e.g. on
    /// power reduction"); power scales with its square [D, to confirm with mayr].
    pub brake_hold_ratio: f64,
    /// Steepest floor the robot must hold on [D]: a 1:12 wheelchair ramp.
    pub worst_ramp_gradient: f64,
    /// Share of the weight the drive-wheel suspension is set to put on the drive wheels [D]:
    /// the PLAN's 70 % (§5.4). The share the design really has is derived from the springs
    /// (`suspension::nominal_share`); the checks use that, not this.
    pub drive_share_target: f64,
    /// Band the static share must stay in, fixed before the MuJoCo sweep
    /// (hardware/tools/mjcf_check.py, share sensitivity). The lower edge [D from P] is the
    /// quasi-static 13 mm caster climb without crediting the arms' anti-squat (μ 0.5:
    /// tan φ / (tan φ + 2μ) = 0.642, so 0.65). The upper edge, 0.80, is [D], kept as it was
    /// fixed: it came from the front casters keeping load under the walker hitch's push (0.823,
    /// rounded down), which the walker-delivery descope removed (2026-11-15). It stays under the
    /// share at which the robot's own changes of speed lift a caster pair (`suspension::own_loads`,
    /// about 0.92 for gaining speed at `max_accel`; the findings hold it under every row) [P].
    pub drive_share_band: [f64; 2],
    /// Drive-wheel suspension [D] (`suspension`): one trailing swing arm per drive wheel,
    /// pivoting on the lower deck ahead of the axle; the wheel, its holding brake and its
    /// gearmotor ride on the arm, and a catalogue compression spring between the arm and the
    /// upper deck presses the wheel down. Pivot position, robot frame (the axle is at x 0):
    /// as far forward as the front caster housing allows (layout.rs checks it), and as low as
    /// the arm's underside clears the ballast plate at the pivot, since the pivot height over
    /// the arm length is the anti-squat (driving loads the wheels, braking unloads them).
    pub arm_pivot_x: f64,
    pub arm_pivot_z: f64,
    /// Horizontal distance from the pivot back to the spring's axis (its lever) [D].
    pub spring_lever: f64,
    /// Wheel travel from the nominal position to each stop, at the wheel [D]: droop covers the
    /// base pitching over the front casters on a 15 mm step (half of it at the axle) with ±1 mm
    /// caster tolerance and margin; bump the same with the rear casters still down.
    pub wheel_droop_max: f64,
    pub wheel_bump_max: f64,
    /// The spring, one per arm: a catalogue part (`CompressionSpring`, datasheets.rs).
    pub susp_spring: CompressionSpring,
    /// Its length between its seats with the wheel at nominal [D]: chosen so the derived share
    /// is the target. Set at assembly by shimming the upper seat (the free length has ±1.65 mm
    /// tolerance, ±9.7 N of preload).
    pub spring_installed_len: f64,
    /// Damping of each arm's pivot, N·m·s/rad [D, M]: no damper is fitted; the plain bearings
    /// and the tyre's hysteresis, taken as about 0.3 of critical for the arm until measured.
    pub arm_damping: f64,
    /// D435 depth view: upward tilt [D] and the depth field of view of the
    /// D430 module at HD (RealSense D400 datasheet Table 3-11: 87° × 58°).
    pub depth_camera_tilt_deg: f64,
    pub depth_fov_h_deg: f64,
    pub depth_fov_v_deg: f64,
    /// Safety controller loop rate and bumper switch debounce [D].
    pub safety_tick_hz: f64,
    pub bumper_debounce_s: f64,
    /// Margin under the bumper's absorbable contact speed for the cap the
    /// main computer's speed and separation monitoring applies near obstacles [D].
    pub contact_speed_margin: f64,
    /// LiDAR position ahead of the base centre [D]: the neck's fixed tube
    /// stands at the centre, so the LiDAR sits in front of it and the tube
    /// hides a rear sector (layout::lidar_blind_sector_deg), at most
    /// `lidar_blind_max_deg` wide [D].
    pub lidar_x: f64,
    pub lidar_blind_max_deg: f64,
    /// Telescoping neck: overlap of each moving tube in the one below it [D].
    pub neck_overlap: f64,
    /// Drive gearmotor envelope (diameter, length), coaxial with the wheel
    /// inboard of the holding brake: maxon EC-i 40 50 W + GP 42 C 26:1 + ENX 16 EASY, Ø42 × 93.3 mm (maxon GP-42-C.pdf p.441).
    pub motor_diameter: f64,
    pub motor_length: f64,
    /// Holding brake envelope on the wheel axle: outer Ø D1 81 mm, length 39 mm (mayr K.891 size 2, pp.4-5).
    pub brake_diameter: f64,
    pub brake_length: f64,
    /// Caster housing: radius, and its bottom and mounting face above the
    /// floor (Omnitrack OC50: housing Ø75, ball Ø50.8, 77 mm to the
    /// mounting face, ball 17.8 mm below the housing; OC50_2D.pdf).
    pub caster_housing_radius: f64,
    pub caster_housing_bottom: f64,
    pub caster_mount_height: f64,
    /// Electronics bay stand-off above the upper deck [D].
    pub bay_standoff: f64,
    /// Emergency stop body below the dome: envelope Ø (head Ø40) and depth behind the panel 55 mm (Omron A22NE datasheet p.15).
    pub estop_body_diameter: f64,
    pub estop_body_depth: f64,
    /// Height of the amber light ring under the dome edge [D].
    pub ring_z: f64,
    /// Drive gear ratio and encoder counts per motor turn (maxon GP 42 C
    /// 26:1, p.439; 16 EASY 1024 CPT, p.464).
    pub drive_gear_ratio: f64,
    pub encoder_cpt: f64,
    /// Drive motor stall torque (maxon EC-i 40 50 W 24 V, catalogue p.306 motor
    /// data: 423 mNm), the gearhead's maximum efficiency (GP 42 C 2-stage,
    /// p.439: 81 %) and its intermittent output torque (p.439: 11.3 Nm).
    pub motor_stall_torque_nm: f64,
    pub gear_efficiency: f64,
    pub gear_intermittent_nm: f64,
    /// Drive rotor inertia (maxon EC-i 40 50 W 24 V, catalogue p.306 motor data line 16:
    /// 15.5 gcm²) and the gearhead's mass inertia (GP 42 C 26:1, 203119, p.439 line 10:
    /// 9.1 gcm²), kg·m².
    pub motor_rotor_inertia: f64,
    pub gear_mass_inertia: f64,
    /// The drive controller's speed-loop sample, s (maxon EPOS4 Compact 60/20 hardware
    /// reference §2.1, Electrical Rating: "Sampling rate PI speed controller 2.5 kHz (400 µs)").
    pub speed_loop_sample_s: f64,
    /// Safety relay off-delay (Omron G9SE-221-T05 step 1.5 s, accuracy ±10 %, datasheet p.8-9): the robot must be at a standstill from the corridor limit before it opens.
    pub estop_relay_delay_s: f64,
    pub estop_relay_tolerance: f64,
}

impl RobotDesign {
    pub const DEFAULT: RobotDesign = RobotDesign {
        base_radius: 0.23,
        base_height: 0.34,
        shell_thickness: 0.004,
        dome_rise: 0.050,
        wheel_radius: 0.08,
        wheel_width: 0.035,
        wheel_offset: 0.18,
        caster_radius: 0.0254,
        contact_radius: 0.174,
        neck_radius: 0.03,
        neck_max: 0.70,
        head_radius: 0.09,
        head_height: 0.18,
        total_mass: 22.0,
        floor_friction: 0.5,
        lidar_height: 0.30,
        depth_camera_height: 0.275,
        bumper_radius: 0.24,
        bumper_z0: 0.04,
        bumper_z1: 0.10,
        bumper_pretravel: 0.002,
        bumper_segments: 4,
        cliff_radius: 0.218,
        cliff_height: 0.26,
        cliff_tilt_deg: 45.0,
        cliff_angles_deg: [25.0, -25.0, 155.0, -155.0],
        cliff_drop: 0.026,
        max_tilt_deg: 5.0,
        bumper_travel: 0.015,
        estop_angle_deg: 180.0,
        estop_radius: 0.12,
        max_speed_room: 0.6,
        // The models print these to 9 decimals ("0.044537180", "0.101518106"); the slow speed is
        // hitch::push_speed_m_s's f64 exactly, which vigil_cliff_noise takes as f32.
        test_speed_creep_m_s: 0.04453718,
        test_speed_slow_m_s: 0.10151810643042905,
        max_speed_corridor: 1.0,
        max_brake: 1.0,
        max_accel: 0.6,
        max_alpha: 2.5,
        max_omega: 1.5,
        reaction_time: 0.1,
        neck_rate: 0.12,
        head_rate: 0.8,
        dock_tolerance_m: 0.03,
        dock_tolerance_deg: 8.0,
        head_ir_leds: 2,
        head_ir_tilt_deg: 30.0,
        head_ir_current_a: 1.0,
        head_ir_duty: 0.10,
        brake_torque_nm: 2.0,
        brake_response_s: 0.006,
        brake_connect_s: 0.010,
        brake_release_s: 0.033,
        brake_power_w: 19.0,
        brake_mass_kg: 0.76,
        brake_hold_ratio: 0.5,
        worst_ramp_gradient: 1.0 / 12.0,
        drive_share_target: 0.70,
        drive_share_band: [0.65, 0.80],
        arm_pivot_x: 0.098,
        arm_pivot_z: 0.054,
        spring_lever: 0.035,
        wheel_droop_max: 0.010,
        wheel_bump_max: 0.010,
        susp_spring: GUTEKUNST_D276,
        spring_installed_len: 0.0534,
        arm_damping: 0.2,
        depth_camera_tilt_deg: 12.0,
        depth_fov_h_deg: 87.0,
        depth_fov_v_deg: 58.0,
        safety_tick_hz: 1000.0,
        bumper_debounce_s: 0.005,
        contact_speed_margin: 0.9,
        lidar_x: 0.135,
        lidar_blind_max_deg: 30.0,
        neck_overlap: 0.04,
        motor_diameter: 0.042,
        motor_length: 0.0933,
        brake_diameter: 0.081,
        brake_length: 0.039,
        caster_housing_radius: 0.0375,
        caster_housing_bottom: 0.0178,
        caster_mount_height: 0.077,
        bay_standoff: 0.050,
        estop_body_diameter: 0.040,
        estop_body_depth: 0.055,
        ring_z: 0.284,
        drive_gear_ratio: 26.0,
        encoder_cpt: 1024.0,
        motor_stall_torque_nm: 0.423,
        gear_efficiency: 0.81,
        gear_intermittent_nm: 11.3,
        motor_rotor_inertia: 15.5e-7,
        gear_mass_inertia: 9.1e-7,
        speed_loop_sample_s: 400e-6,
        estop_relay_delay_s: 1.5,
        estop_relay_tolerance: 0.10,
    };
}

/// A catalogue compression spring, every number as its maker's product page states it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompressionSpring {
    pub part: &'static str,
    /// Index id of its product page (datasheets.rs).
    pub datasheet: &'static str,
    pub wire_d: f64,
    pub outer_d: f64,
    pub free_len: f64,
    /// Spring rate, N/m.
    pub rate_n_m: f64,
    /// Largest force and shortest length in dynamic use (the arm works the spring on every bump).
    pub max_dyn_n: f64,
    pub min_dyn_len: f64,
    /// Largest force and shortest length in static use.
    pub max_static_n: f64,
    pub min_static_len: f64,
    /// Largest guide mandrel diameter (the upper seat's spigot).
    pub mandrel_max_d: f64,
    pub mass_kg: f64,
}

/// Gutekunst Federn D-276 (index id gutekunst-d276): EN 10270-1 spring steel, d 2.5, De 22.5,
/// L0 81.5 mm, R 5.852 N/mm, closed and ground ends; dynamic use to 242.866 N at 40 mm.
pub const GUTEKUNST_D276: CompressionSpring = CompressionSpring {
    part: "Gutekunst Federn D-276",
    datasheet: "gutekunst-d276",
    wire_d: 0.0025,
    outer_d: 0.0225,
    free_len: 0.0815,
    rate_n_m: 5852.0,
    max_dyn_n: 242.866,
    min_dyn_len: 0.040,
    max_static_n: 292.61,
    min_static_len: 0.0315,
    mandrel_max_d: 0.0168,
    mass_kg: 0.0255988,
};

/// Base-centre distance at which the mission pauses on the way to a reported
/// fall to take its depth views (vigil-robot `mission::LOOK_RANGE_M`; a
/// vigil-world test keeps the two equal).
pub const LOOK_PAUSE_M: f64 = 1.8;

/// Head-top heights the D435 must see whole, from the floor up, at the look
/// pause [D design envelope]: lying on the floor 0.25 m (the lying person of
/// the vigil-robot depth tests), sitting on the floor 0.90 m (sitting height
/// [D]), seated on a chair 1.35 m (vigil-wing seat 0.45 m + the same sitting
/// height). The sitting height is a design value, not taken from an
/// anthropometric table.
pub const DEPTH_POSTURES_M: [(&str, f64); 3] = [
    ("lying on the floor", 0.25),
    ("sitting on the floor", 0.90),
    ("seated on a chair", 1.35),
];

impl Default for RobotDesign {
    fn default() -> Self {
        RobotDesign::DEFAULT
    }
}

impl RobotDesign {
    /// Ground contacts in angular order (the support polygon): casters at
    /// 30°, 150°, 210°, 330° on `contact_radius`, drive wheels at
    /// (0, ±`wheel_offset`).
    pub fn contacts(&self) -> Vec<[f64; 2]> {
        let c = self.caster_positions();
        vec![c[0], [0.0, self.wheel_offset], c[1], c[2], [0.0, -self.wheel_offset], c[3]]
    }

    /// The four caster contacts: 30°, 150°, 210°, 330° on `contact_radius`
    /// (inside the shell skirt with their housings, layout.rs checks it).
    pub fn caster_positions(&self) -> Vec<[f64; 2]> {
        [30.0f64, 150.0, 210.0, 330.0]
            .iter()
            .map(|a| {
                let r = a.to_radians();
                [self.contact_radius * r.cos(), self.contact_radius * r.sin()]
            })
            .collect()
    }

    /// Height of the head centre for a neck extension.
    pub fn head_z(&self, neck: f64) -> f64 {
        self.base_height + neck.clamp(0.0, self.neck_max) + self.head_height / 2.0
    }

    /// Top of the head for a neck extension (overall height).
    pub fn overall_height(&self, neck: f64) -> f64 {
        self.head_z(neck) + self.head_height / 2.0
    }

    /// Cliff sensor positions on the floor plan, robot frame.
    pub fn cliff_positions(&self) -> [[f64; 2]; 4] {
        self.cliff_angles_deg.map(|a| {
            let r = a.to_radians();
            [self.cliff_radius * r.cos(), self.cliff_radius * r.sin()]
        })
    }

    /// Where each cliff sensor's beam meets a flat floor, robot frame.
    pub fn cliff_spots(&self) -> [[f64; 2]; 4] {
        let reach = self.cliff_radius + self.cliff_height * self.cliff_tilt_deg.to_radians().tan();
        self.cliff_angles_deg.map(|a| {
            let r = a.to_radians();
            [reach * r.cos(), reach * r.sin()]
        })
    }

    /// Slant range from a cliff sensor to a flat floor.
    pub fn cliff_floor_range(&self) -> f64 {
        self.cliff_height / self.cliff_tilt_deg.to_radians().cos()
    }

    /// Distance from the forward cliff spots to the front caster contacts
    /// along +x: how far ahead of the first wheel a drop is seen.
    pub fn cliff_look_ahead(&self) -> f64 {
        let spot = self.cliff_spots().iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
        let caster = self.caster_positions().iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
        spot - caster
    }

    /// Centre angle (radians, from +x) of bumper segment `i`; segment 0 is
    /// centred on the front-left quadrant boundary order: front-left,
    /// rear-left, rear-right, front-right for four segments.
    pub fn bumper_segment_of(&self, angle: f64) -> usize {
        let n = self.bumper_segments as f64;
        let a = angle.rem_euclid(std::f64::consts::TAU);
        ((a / std::f64::consts::TAU * n).floor() as usize).min(self.bumper_segments - 1)
    }

    /// The shallowest step down that tilts the base past `max_tilt_deg` [P]: the front casters
    /// roll off the edge while the rear casters stay on the upper floor, and the base, set by
    /// its four casters (the drive wheels follow on their springs), pitches by atan(d / 2·x_c)
    /// with x_c the casters' distance ahead of the axle; so d = 2·x_c·tan(max tilt).
    pub fn step_down_limit_m(&self) -> f64 {
        2.0 * self.caster_positions()[0][0] * self.max_tilt_deg.to_radians().tan()
    }

    /// Range increase on the cliff sensors that a `cliff_drop` step produces.
    pub fn cliff_trip_range(&self) -> f64 {
        self.cliff_drop / self.cliff_tilt_deg.to_radians().cos()
    }

    /// Band travel left once a bumper switch has closed (the pretravel is
    /// used up before the controller knows of the contact).
    pub fn bumper_usable_travel(&self) -> f64 {
        self.bumper_travel - self.bumper_pretravel
    }

    /// Highest contact speed from which the bumper band absorbs the whole
    /// stop: after the switch closes, the remaining travel covers the
    /// debounce + one controller tick at that speed plus braking at the
    /// limit: v·t_d + v²/(2a) = travel − pretravel.
    pub fn contact_absorb_speed(&self) -> f64 {
        let td = self.bumper_debounce_s + 1.0 / self.safety_tick_hz;
        let a = self.max_brake;
        a * (-td + (td * td + 2.0 * self.bumper_usable_travel() / a).sqrt())
    }

    /// Speed cap near obstacles for the main computer's speed and separation
    /// monitoring: the absorbable contact speed times the design margin.
    pub fn contact_safe_speed_m_s(&self) -> f64 {
        self.contact_absorb_speed() * self.contact_speed_margin
    }

    /// The D435 mount on the base, robot frame.
    pub fn depth_camera_mount(&self) -> [f64; 3] {
        [self.base_radius - 0.03, 0.0, self.depth_camera_height]
    }

    /// The LiDAR's scan origin (its laser plane on its axis), robot frame.
    pub fn lidar_mount(&self) -> [f64; 3] {
        [self.lidar_x, 0.0, self.lidar_height]
    }

    /// The head camera (URDF head_camera_link) in the head frame: on the
    /// head's front face at half its height.
    pub fn head_camera_mount(&self) -> [f64; 3] {
        [self.head_radius, 0.0, self.head_height / 2.0]
    }

    /// Height of the top and bottom edges of the depth view at a distance
    /// from the base centre along the camera axis's heading.
    pub fn depth_view_edges(&self, centre_dist: f64) -> [f64; 2] {
        let d = (centre_dist - self.depth_camera_mount()[0]).max(0.0);
        let half = (self.depth_fov_v_deg / 2.0).to_radians();
        let tilt = self.depth_camera_tilt_deg.to_radians();
        let z = self.depth_camera_height;
        [z + d * (half + tilt).tan(), z - d * (half - tilt).tan()]
    }

    /// Nearest distance from the base centre at which something at height
    /// `h` is inside the depth view (above the camera: the top edge; below:
    /// the bottom edge).
    pub fn depth_visible_from(&self, h: f64) -> f64 {
        let half = (self.depth_fov_v_deg / 2.0).to_radians();
        let tilt = self.depth_camera_tilt_deg.to_radians();
        let z = self.depth_camera_height;
        let x0 = self.depth_camera_mount()[0];
        if h >= z {
            x0 + (h - z) / (half + tilt).tan()
        } else {
            x0 + (z - h) / (half - tilt).tan()
        }
    }

    /// Nearest distance from the base centre at which a person from the
    /// floor up to `head_top` is whole in the depth view (floor contact and
    /// head both inside it).
    pub fn depth_whole_from(&self, head_top: f64) -> f64 {
        self.depth_visible_from(head_top).max(self.depth_visible_from(0.0))
    }

    /// Most torque a drive puts on its wheel, N·m [P]: the motor's stall
    /// torque through the gearhead at its best efficiency, capped by the
    /// gearhead's intermittent rating (8.9 N·m; the EPOS4's current limit is
    /// configured at or below the motor's, so it does not raise it).
    pub fn wheel_torque_max_nm(&self) -> f64 {
        (self.motor_stall_torque_nm * self.drive_gear_ratio * self.gear_efficiency).min(self.gear_intermittent_nm)
    }

    /// The drive's inertia as the wheel feels it, kg·m² [P]: the rotor's and the gearhead's
    /// inertia times the ratio squared (the wheel turns 1/26 as fast). maxon's tables give a
    /// gearhead's mass inertia without saying at which shaft; it is taken at the input, as the
    /// rotor's [D]. The encoder's code wheel (≤ 0.09 gcm², EN 21 p.464) is left out: under 0.4 %.
    pub fn drive_armature_kgm2(&self) -> f64 {
        (self.motor_rotor_inertia + self.gear_mass_inertia) * self.drive_gear_ratio * self.drive_gear_ratio
    }

    /// Deceleration the two holding brakes give on their own (wheel-axle brakes).
    pub fn brake_decel(&self) -> f64 {
        2.0 * self.brake_torque_nm / (self.wheel_radius * self.total_mass)
    }

    /// Torque each wheel brake must hold to keep the robot still on the
    /// steepest ramp: m·g·sin(atan(gradient))·r / 2.
    pub fn ramp_holding_torque(&self) -> f64 {
        let theta = self.worst_ramp_gradient.atan();
        self.total_mass * 9.81 * theta.sin() * self.wheel_radius / 2.0
    }

    /// Highest deceleration the drive wheels can transmit without skidding [P]: μ·g times the
    /// springs' share, less what the arms' anti-lift takes off the wheels under braking
    /// (`suspension::braking_decel_limit`).
    pub fn traction_decel_limit(&self) -> f64 {
        crate::suspension::braking_decel_limit(self)
    }

    /// Coil power of one brake while released, at the reduced holding voltage.
    pub fn brake_hold_power_w(&self) -> f64 {
        self.brake_power_w * self.brake_hold_ratio * self.brake_hold_ratio
    }

    /// Stopping distance from `v` with the reaction time and the braking limit.
    pub fn stopping_distance(&self, v: f64) -> f64 {
        v * self.reaction_time + v * v / (2.0 * self.max_brake)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_height_range_matches_design_summary() {
        let d = RobotDesign::DEFAULT;
        assert!((d.overall_height(0.0) - 0.52).abs() < 1e-9);
        assert!((d.overall_height(d.neck_max) - 1.22).abs() < 1e-9);
    }

    /// The drive's inertia comes from the indexed maxon lines (gcm² = 1e-7 kg·m²): the rotor's
    /// 15.5 and the 26:1 gearhead's 9.1, through 26² at the wheel, 1.5 × the wheel's own.
    #[test]
    fn drive_inertia_is_the_indexed_maxon_numbers() {
        let d = RobotDesign::DEFAULT;
        let quoted = |id: &str, q: &str, tail: &str| -> f64 {
            let n = crate::datasheets::find(id).unwrap().numbers.iter().find(|n| n.quantity == q).unwrap();
            n.value.split(tail).next().unwrap().split_whitespace().last().unwrap().parse::<f64>().unwrap()
        };
        assert!((quoted("maxon-eci40", "rotor inertia", " (both") * 1e-7 - d.motor_rotor_inertia).abs() < 1e-15);
        assert!((quoted("maxon-gp42c", "mass inertia", " for 26") * 1e-7 - d.gear_mass_inertia).abs() < 1e-15);
        assert!((d.drive_armature_kgm2() - 24.6e-7 * 676.0).abs() < 1e-12);
    }

    /// The cliff trip is the 5° step down, rounded down to the millimetre: 26 mm, a 36.8 mm range
    /// increase on the 45° beams (it was 30 mm, 42.4 mm).
    #[test]
    fn the_cliff_trip_is_the_step_down_the_robot_must_not_take() {
        let d = RobotDesign::DEFAULT;
        let limit = d.step_down_limit_m();
        assert!((limit - 0.0263).abs() < 0.0001, "{limit}");
        assert!(d.cliff_drop <= limit && limit - d.cliff_drop < 0.001, "{} vs {limit}", d.cliff_drop);
        assert!((d.cliff_trip_range() - 0.0368).abs() < 0.0001, "{}", d.cliff_trip_range());
    }

    #[test]
    fn stopping_from_corridor_speed_matches_plan() {
        // PLAN §5.4: 0.1 s reaction + v²/2a = 0.6 m from 1.0 m/s.
        let d = RobotDesign::DEFAULT;
        assert!((d.stopping_distance(1.0) - 0.6).abs() < 1e-9);
    }

    #[test]
    fn bumper_segments_cover_the_circle() {
        let d = RobotDesign::DEFAULT;
        let mut seen = [false; 4];
        for k in 0..360 {
            seen[d.bumper_segment_of((k as f64).to_radians())] = true;
        }
        assert!(seen.iter().all(|&s| s));
    }

    #[test]
    fn cliff_sensors_sit_inside_the_base_and_see_ahead_of_the_casters() {
        let d = RobotDesign::DEFAULT;
        for p in d.cliff_positions() {
            assert!(p[0].hypot(p[1]) < d.base_radius);
        }
        assert!(d.cliff_look_ahead() > 0.15, "{}", d.cliff_look_ahead());
        // VL53L4CD ranges from 1 mm (DS13812 §6.2); the floor must be in its accurate band.
        // Gray 17 % target: 450 mm at 90 % detection (DS13812 Table 16); keep the floor well inside it.
        assert!(d.cliff_floor_range() > 0.1 && d.cliff_floor_range() < 0.40);
        // The forward spots must cover the drive-wheel tracks.
        assert!(d.cliff_spots()[0][1] >= d.wheel_offset - 0.01, "{:?}", d.cliff_spots());
    }

    #[test]
    fn contact_safe_speed_is_under_what_the_bumper_absorbs() {
        let d = RobotDesign::DEFAULT;
        let (v, cap) = (d.contact_absorb_speed(), d.contact_safe_speed_m_s());
        // The stop fits the band: pretravel, then debounce + one tick at v, then braking at the limit.
        let td = d.bumper_debounce_s + 1.0 / d.safety_tick_hz;
        assert!((d.bumper_pretravel + v * td + v * v / (2.0 * d.max_brake) - d.bumper_travel).abs() < 1e-12);
        assert!(cap <= v && (cap - 0.140).abs() < 0.001, "absorb {v}, cap {cap}");
    }

    #[test]
    fn tilted_depth_view_sees_every_posture_whole_at_the_look_pause() {
        let d = RobotDesign::DEFAULT;
        let level = RobotDesign { depth_camera_tilt_deg: 0.0, ..d };
        for (name, h) in DEPTH_POSTURES_M {
            assert!(d.depth_whole_from(h) <= LOOK_PAUSE_M, "{name}: {}", d.depth_whole_from(h));
        }
        // The level mount loses the seated head at the look pause; the tilt is why.
        assert!(level.depth_whole_from(1.35) > LOOK_PAUSE_M);
        // The edges and the visible-from distances agree.
        let x = d.depth_visible_from(0.9);
        assert!((d.depth_view_edges(x)[0] - 0.9).abs() < 1e-9);
        let x = d.depth_visible_from(0.0);
        assert!(d.depth_view_edges(x)[1].abs() < 1e-9);
    }
}
