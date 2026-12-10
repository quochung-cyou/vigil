//! JSON and TypeScript shape of the "what the robot sees" fields: LiDAR
//! scans, the planning map and the radar traces are optional, so older
//! recordings still load and the generated TypeScript says so.

use ts_rs::TS;
use vigil_contract::*;

fn robot(lidar: Vec<u16>) -> RobotState {
    RobotState {
        position: [1.0, 2.0],
        yaw_rad: 0.5,
        linear_speed_m_s: 0.0,
        neck_m: 0.7,
        head_pitch_rad: -0.3,
        mode: RobotMode::Docked,
        light: LightMode::Off,
        path: vec![],
        battery_pct: 90.0,
        towing: None,
        shutter_open: false,
        lidar,
    }
}

#[test]
fn lidar_is_omitted_without_a_scan_and_kept_with_one() {
    let without = serde_json::to_value(robot(vec![])).unwrap();
    assert!(without.get("lidar").is_none(), "{without}");
    let with = serde_json::to_value(robot(vec![1200, 0, 3456])).unwrap();
    assert_eq!(with["lidar"], serde_json::json!([1200, 0, 3456]));
    let back: RobotState = serde_json::from_value(with).unwrap();
    assert_eq!(back.lidar, vec![1200, 0, 3456]);
    let old: RobotState = serde_json::from_value(without).unwrap();
    assert!(old.lidar.is_empty());
}

#[test]
fn typescript_marks_the_new_fields_optional() {
    let robot = RobotState::decl();
    assert!(robot.contains("lidar?: Array<number>"), "{robot}");
    let rec = Recording::decl();
    for field in [
        "lidarSpec?: LidarSpec | null",
        "navMap?: NavMap | null",
        "radarTraces?: Array<RadarTrace>",
    ] {
        assert!(rec.contains(field), "{field} missing in {rec}");
    }
    let spec = LidarSpec::decl();
    assert!(spec.contains("lidarAngleStepDeg: number"), "{spec}");
    assert!(spec.contains("lidarMountHeightM: number"), "{spec}");
    let spectrum = BreathingSpectrum::decl();
    assert!(spectrum.contains("freqHz0: number"), "{spectrum}");
    assert!(spectrum.contains("dfHz: number"), "{spectrum}");
    assert!(TraceSegment::decl().contains("displacementMm: Array<number>"));
}
