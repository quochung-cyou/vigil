//! Device, chip and sensor descriptions shown in the website's device view.
//!
//! Every fact carries its official source (see docs/PLAN.md §15-16 and the
//! chip-lineup research). Processes list the QNX processes each device runs;
//! "(planned)" marks those whose crate does not exist yet.

use vigil_contract::*;

use vigil_hw::RobotDesign;

/// Height of the robot LiDAR scan plane above the floor, metres (vigil-hw design).
pub const LIDAR_MOUNT_M: f32 = RobotDesign::DEFAULT.lidar_height as f32;
/// The LiDAR's position on the base (x forward, y left), m: where its rays leave.
pub use vigil_robot::lidar::mount_xy as lidar_mount_xy;

/// Height of the robot head centre (where the head radar sits) for a neck
/// extension, metres (vigil-hw design).
pub fn robot_head_z(neck_m: f32) -> f32 {
    RobotDesign::DEFAULT.head_z(neck_m as f64) as f32
}

fn procs(list: &[(&str, &str)]) -> Vec<[String; 2]> {
    list.iter()
        .map(|(a, b)| [a.to_string(), b.to_string()])
        .collect()
}

/// A vigil-hw chip record as a device-spec chip (a planned chip leads with its reason).
fn spec(c: &vigil_hw::devices::Chip) -> ChipSpec {
    let mut facts = Vec::new();
    if let vigil_hw::devices::ChipState::Planned { reason } = c.state {
        facts.push(format!("Planned: {reason}"));
    }
    facts.extend(c.facts.iter().map(|f| f.to_string()));
    ChipSpec { role: c.shown_role(), part: c.part.into(), vendor: c.vendor.into(), os: c.os.into(), facts }
}

/// The robot's chips, from its vigil-hw device record.
pub fn robot_compute() -> Vec<ChipSpec> {
    vigil_hw::devices::ROBOT.chips.iter().map(spec).collect()
}

/// The robot spec every recording carries, from the vigil-hw design (the
/// same numbers as the URDF, MJCF and the website's hardware export).
pub fn robot_spec() -> RobotSpec {
    let d = RobotDesign::DEFAULT;
    RobotSpec {
        name: vigil_hw::export::ROBOT_NAME.into(),
        base_diameter_m: (2.0 * d.base_radius) as f32,
        base_height_m: d.base_height as f32,
        neck_min_m: 0.0,
        neck_max_m: d.neck_max as f32,
        head_diameter_m: (2.0 * d.head_radius) as f32,
        head_height_m: d.head_height as f32,
        wheel_diameter_m: (2.0 * d.wheel_radius) as f32,
        max_speed_room_m_s: d.max_speed_room as f32,
        max_speed_corridor_m_s: d.max_speed_corridor as f32,
        mass_kg: d.total_mass as f32,
        compute: robot_compute(),
    }
}

pub fn devices() -> Vec<DeviceSpec> {
    vec![
        DeviceSpec {
            id: vigil_hw::devices::ROOM_NODE.id.into(),
            name: vigil_hw::devices::ROOM_NODE.name.into(),
            kind: Some(vigil_hw::devices::ROOM_NODE.kind),
            // The room node with the ceiling radar unit it reads over its cable: one installed system in a recording.
            chips: vigil_hw::devices::ROOM_NODE.chips.iter().chain(vigil_hw::devices::CEILING_RADAR.device.chips).map(spec).collect(),
            processes: procs(&[
                ("vigil-radar", "breathing pipeline (crate vigil-radar); radar frames arrive by message passing, no resource manager yet"),
                ("vigil-care", "alarm rules (crate vigil-care)"),
                ("vigil-ipc", "QNX message passing between processes (crate vigil-ipc)"),
                ("vigil-camd", "camera capture via QNX sensor framework (planned)"),
                ("vigil-perception", "pose and state model, INT8 in tract on the CPU (served by the ceiling node)"),
                ("vigil-privacy", "silhouette clip renderer (planned)"),
                ("vigil-uplink", "store-and-forward to Vigil Cloud over HTTPS (rustls) at /device/v1 (crate vigil-uplink)"),
                ("vigil-supervisor", "watchdog and restart policy (crate vigil-supervisor)"),
            ]),
        },
        DeviceSpec {
            id: vigil_hw::devices::ROBOT.id.into(),
            name: vigil_hw::devices::ROBOT.name.into(),
            kind: Some(vigil_hw::devices::ROBOT.kind),
            chips: robot_compute(),
            processes: procs(&[
                ("vigil-robot", "mission manager (crate vigil-robot)"),
                ("vigil-nav", "A* planning and pure pursuit (crate vigil-nav)"),
                ("vigil-radar", "head radar breathing check (crate vigil-radar)"),
                ("vigil-ipc", "QNX message passing (crate vigil-ipc)"),
                ("vigil-lidard", "RPLIDAR C1 resource manager on UART (planned)"),
                ("vigil-motord", "motor controllers over CAN-FD (planned)"),
                ("vigil-safety", "link to the TMS570 safety controller (crate vigil-safety)"),
                ("vigil-audio", "two-way audio, mic gated (crate vigil-audio)"),
            ]),
        },
    ]
}

/// The ceiling breathing radar's spec at its commissioned mount (above the
/// bed, from the bed alone: vigil_sim::radar_mount, crate::radar_link).
fn ceiling_radar_spec(mount: &vigil_sim::radar_mount::CeilingRadarMount) -> SensorSpec {
    let beam = crate::radar_link::ceiling_radar_beam();
    let d = mount.aim - mount.pos;
    let hpbw = beam.hpbw_e_deg.min(beam.hpbw_h_deg);
    SensorSpec {
        id: "ceiling-radar".into(),
        kind: SensorKind::Radar60GHz,
        device: "ceiling-node-1".into(),
        part: "Acconeer A121 + 20 mm lens, ceiling unit above the bed, cabled to the room node".into(),
        mount: [mount.pos.x as f32, mount.pos.y as f32, mount.pos.z as f32],
        axis: normalise([d.x as f32, d.y as f32, d.z as f32]),
        fov_deg: [hpbw as f32, hpbw as f32],
        range_m: 2.6,
        facts: vec![
            format!(
                "Lens beam 58.4°·λ/D = {hpbw:.1}°, {:+.1} dB one-way over the bare chip (aperture model, efficiency 0.5)",
                10.0 * beam.gain_ratio.log10()
            ),
            "Lens chosen for the best 5th-percentile chest SNR over lying positions (docs/results/radar_vitals.md)".into(),
        ],
    }
}

pub fn sensors(ceiling_radar: &vigil_sim::radar_mount::CeilingRadarMount) -> Vec<SensorSpec> {
    let mut v = vec![
        SensorSpec {
            id: "ceiling-camera".into(),
            kind: SensorKind::CeilingCamera,
            device: "ceiling-node-1".into(),
            part: "Camera Module 3 Wide NoIR (IMX708)".into(),
            mount: vigil_hw::room::INSTALL.camera_mount.map(|v| v as f32),
            axis: normalise(vigil_hw::room::INSTALL.camera_axis.map(|v| v as f32)),
            fov_deg: [102.0, 67.0],
            range_m: 7.0,
            facts: vec!["4608x2592, 1.4 µm, 120° diagonal, no IR-cut (raspberrypi.com CM3 brief)".into()],
        },
        ceiling_radar_spec(ceiling_radar),
        SensorSpec {
            id: "robot-radar".into(),
            kind: SensorKind::Radar60GHz,
            device: "robot".into(),
            part: "Acconeer A121 (bare)".into(),
            // Head centre at full neck extension; the world moves it with the neck (robot_head_z).
            mount: [0.0, 0.0, robot_head_z(RobotDesign::DEFAULT.neck_max as f32)],
            axis: [1.0, 0.0, 0.0],
            fov_deg: [65.0, 53.0],
            range_m: 2.0,
            facts: vec!["HPBW 65° H / 53° E (A121 datasheet Table 8)".into()],
        },
        SensorSpec {
            id: "robot-lidar".into(),
            kind: SensorKind::Lidar,
            device: "robot".into(),
            part: "Slamtec RPLIDAR C1".into(),
            // Ahead of the neck's fixed tube, which hides a rear sector (vigil-hw layout).
            mount: [RobotDesign::DEFAULT.lidar_x as f32, 0.0, LIDAR_MOUNT_M],
            axis: [1.0, 0.0, 0.0],
            fov_deg: [(360.0 - vigil_hw::layout::lidar_blind_sector_deg(&RobotDesign::DEFAULT).1) as f32, 0.0],
            range_m: 12.0,
            facts: vec![
                "0.05-12 m, 10 Hz, 0.72°, 905 nm Class 1 (Slamtec C1 datasheet)".into(),
                format!(
                    "Rear {:.1}° blind sector behind the neck tube (vigil_hw::layout::lidar_blind_sector_deg)",
                    vigil_hw::layout::lidar_blind_sector_deg(&RobotDesign::DEFAULT).1
                ),
            ],
        },
        SensorSpec {
            id: "robot-depth".into(),
            kind: SensorKind::DepthCamera,
            device: "robot".into(),
            part: "Intel RealSense D435".into(),
            mount: RobotDesign::DEFAULT.depth_camera_mount().map(|v| v as f32),
            // Tilted up by the design's depth_camera_tilt_deg (DESIGN.md › Sensing near the robot).
            axis: {
                let t = RobotDesign::DEFAULT.depth_camera_tilt_deg.to_radians();
                [t.cos() as f32, 0.0, t.sin() as f32]
            },
            fov_deg: [87.0, 58.0],
            range_m: 4.0,
            facts: vec![
                "Depth FOV 87° × 58° (HD, at 2 m), 50 mm baseline, Min-Z 105 mm at 424 × 240 (RealSense D400 datasheet, Mar 2026)".into(),
                "850 nm VCSEL projector 90° × 63°, 150 mW default (same datasheet, Tables 3-17, 4-15)".into(),
                "Tested in the QNX 8.0 quick-start image (qnx.com docs)".into(),
            ],
        },
    ];
    let head = robot_head_camera(&v);
    v.push(head);
    v
}

/// The robot's head camera: the ceiling node's Camera Module 3 Wide NoIR on
/// URDF head_camera_link (head radius ahead, half the head height up, on the
/// head), at full neck extension like the head radar; the world moves it with
/// the neck and pitch (vigil-optics rig). The head has no illuminator: at
/// night only the D435's projector lights what it sees, so its range is the
/// D435's.
fn robot_head_camera(sensors: &[SensorSpec]) -> SensorSpec {
    let d = RobotDesign::DEFAULT;
    let depth = sensors.iter().find(|s| s.id == "robot-depth").expect("the robot's D435");
    SensorSpec {
        id: "robot-head-camera".into(),
        kind: SensorKind::RobotCamera,
        device: "robot".into(),
        part: "Camera Module 3 Wide NoIR (IMX708)".into(),
        mount: [d.head_radius as f32, 0.0, d.head_z(d.neck_max) as f32],
        axis: [1.0, 0.0, 0.0],
        fov_deg: [vigil_optics::camera::FOV_DEG[0] as f32, vigil_optics::camera::FOV_DEG[1] as f32],
        range_m: depth.range_m,
        facts: vec![
            "4608x2592, 1.4 µm, 102° H × 67° V, no IR-cut (raspberrypi.com CM3 brief)".into(),
            "GMSL2 link: MAX96717 serializer in the head, coax through the neck, MAX96714 deserializer in the bay, CSI-2 to the Pi 5 (HARDWARE layout)".into(),
            "Behind a privacy shutter: open only in an emergency with the resident's consent, or in a call they started (docs/ROBOT_SENSORS.md)".into(),
        ],
    }
}

fn normalise(v: P3) -> P3 {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / n, v[1] / n, v[2] / n]
}

#[cfg(test)]
mod hardware_source_tests {
    use super::*;

    /// vigil-hw's room-node installation agrees with the apartment: the unit
    /// sits where the bedroom's east and south walls meet, under the ceiling,
    /// the door view is just inside the bedroom door, the bed view over the bed.
    /// MAPPING's design axes come from vigil-hw: the camera basis vigil-hw
    /// publishes is the image frame the renderer draws the recorded camera with.
    #[test]
    fn the_room_node_camera_basis_is_the_rendered_image_frame() {
        let mount = crate::radar_link::commissioned_ceiling_radar(&crate::apartment::build().layout).expect("commissioned");
        let ss = sensors(&mount);
        let spec = vigil_optics::ceiling_camera_spec(&ss).unwrap();
        let cam = vigil_optics::ceiling_camera(spec, 1152, 648);
        let b = vigil_hw::room::camera_basis(&vigil_hw::room::INSTALL);
        let close = |v: [f64; 3], w: vigil_optics::geometry::V3| (v[0] - w.x).abs() < 1e-6 && (v[1] - w.y).abs() < 1e-6 && (v[2] - w.z).abs() < 1e-6;
        assert!(close(b.axis, cam.axis), "axis {:?} vs {:?}", b.axis, cam.axis);
        assert!(close(b.right, cam.right), "right {:?} vs {:?}", b.right, cam.right);
        assert!(close(b.down, cam.down), "down {:?} vs {:?}", b.down, cam.down);
    }

    #[test]
    fn the_room_node_install_matches_the_apartment() {
        let a = crate::apartment::build();
        let i = vigil_hw::room::INSTALL;
        let wall = |id: &str| a.layout.walls.iter().find(|w| w.id == id).unwrap().clone();
        let (east, south) = (wall("w-bed-east"), wall("w-south"));
        assert!((east.a[0] as f64 - i.corner_xy[0]).abs() < 1e-6 && (east.b[0] as f64 - i.corner_xy[0]).abs() < 1e-6);
        assert!((south.a[1] as f64 - i.corner_xy[1]).abs() < 1e-6);
        assert!((a.layout.ceiling_height_m as f64 - i.ceiling_z).abs() < 1e-6);
        let door = a.layout.openings.iter().find(|o| o.id == "door-living").unwrap();
        let y = i.door_view[1] as f32;
        assert!(y >= east.a[1] + door.offset_m && y <= east.a[1] + door.offset_m + door.width_m, "door view off the door");
        assert!(i.door_view[0] < i.corner_xy[0], "door view inside the bedroom");
        let bed = a.layout.furniture.iter().find(|f| f.id == "bed").unwrap();
        let (dx, dy) = (i.bed_view[0] as f32 - bed.position[0], i.bed_view[1] as f32 - bed.position[1]);
        let (c, s) = (bed.yaw_rad.cos(), bed.yaw_rad.sin());
        let (lx, ly) = (c * dx + s * dy, -s * dx + c * dy);
        assert!(lx.abs() <= bed.size_m[0] / 2.0 && ly.abs() <= bed.size_m[1] / 2.0, "bed view off the bed");
    }

    /// The robot every recording carries is the vigil-hw design: no number
    /// here may be typed by hand again (audit M-14).
    #[test]
    fn robot_spec_and_robot_sensors_equal_the_design() {
        let d = RobotDesign::DEFAULT;
        let s = robot_spec();
        let eq = |a: f32, b: f64| (a as f64 - b).abs() < 1e-6;
        assert!(eq(s.base_diameter_m, 2.0 * d.base_radius));
        assert!(eq(s.base_height_m, d.base_height));
        assert!(eq(s.neck_max_m, d.neck_max));
        assert!(eq(s.head_diameter_m, 2.0 * d.head_radius));
        assert!(eq(s.head_height_m, d.head_height));
        assert!(eq(s.wheel_diameter_m, 2.0 * d.wheel_radius));
        assert!(eq(s.max_speed_room_m_s, d.max_speed_room));
        assert!(eq(s.max_speed_corridor_m_s, d.max_speed_corridor));
        assert!(eq(s.mass_kg, d.total_mass));
        let mount = crate::radar_link::commissioned_ceiling_radar(&crate::apartment::build().layout)
            .expect("the standard apartment commissions its ceiling radar");
        let sensors = sensors(&mount);
        let by = |id: &str| sensors.iter().find(|x| x.id == id).unwrap().mount;
        assert!(eq(by("robot-lidar")[2], d.lidar_height));
        assert!(eq(by("robot-lidar")[0], d.lidar_x));
        let lidar = sensors.iter().find(|x| x.id == "robot-lidar").unwrap();
        assert!((lidar.fov_deg[0] as f64 - (360.0 - vigil_hw::layout::lidar_blind_sector_deg(&d).1)).abs() < 1e-3);
        assert!(eq(by("robot-radar")[2], d.head_z(d.neck_max)));
        assert!(eq(by("robot-depth")[2], d.depth_camera_height));
        let depth = sensors.iter().find(|x| x.id == "robot-depth").unwrap();
        let pitch = (depth.axis[2] as f64).atan2(depth.axis[0] as f64).to_degrees();
        assert!((pitch - d.depth_camera_tilt_deg).abs() < 1e-4, "D435 axis pitch {pitch}°");
    }

    /// The look pause the D435 mount was decided for is the mission's.
    #[test]
    fn look_pause_is_the_missions() {
        assert!((vigil_robot::mission::LOOK_RANGE_M as f64 - vigil_hw::design::LOOK_PAUSE_M).abs() < 1e-6);
    }
}
