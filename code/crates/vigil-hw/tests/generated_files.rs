//! The generated URDF and MJCF must be well-formed and carry the design's mass.

use vigil_hw::{mjcf, urdf, MassModel, RobotDesign};

#[test]
fn urdf_is_well_formed_with_expected_links_and_mass() {
    let d = RobotDesign::default();
    let xml = urdf::write(&d);
    let doc = roxmltree::Document::parse(&xml).expect("valid XML");
    let links: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_tag_name("link"))
        .filter_map(|n| n.attribute("name"))
        .collect();
    for l in [
        "base_link",
        "left_wheel",
        "right_wheel",
        "neck_link",
        "head_link",
        "lidar_link",
        "head_radar_link",
    ] {
        assert!(links.contains(&l), "missing link {l}");
    }
    let mass: f64 = doc
        .descendants()
        .filter(|n| n.has_tag_name("mass"))
        .filter_map(|n| n.attribute("value")?.parse::<f64>().ok())
        .sum();
    assert!(
        (mass - MassModel::new(&d, 0.0).total()).abs() < 1e-3,
        "URDF mass {mass}"
    );
    let prismatic = doc
        .descendants()
        .find(|n| n.attribute("name") == Some("neck_joint"))
        .unwrap();
    assert_eq!(prismatic.attribute("type"), Some("prismatic"));
}

#[test]
fn mjcf_is_well_formed_with_actuators_and_mass() {
    let d = RobotDesign::default();
    let xml = mjcf::write(&d);
    let doc = roxmltree::Document::parse(&xml).expect("valid XML");
    let mass: f64 = doc
        .descendants()
        .filter(|n| n.has_tag_name("inertial"))
        .filter_map(|n| n.attribute("mass")?.parse::<f64>().ok())
        .sum();
    assert!((mass - d.total_mass).abs() < 1e-3, "MJCF mass {mass}");
    let actuators = doc
        .descendants()
        .filter(|n| n.has_tag_name("general") || n.has_tag_name("position"))
        .count();
    assert_eq!(actuators, 4);
}
