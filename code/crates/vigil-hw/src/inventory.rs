//! The designed components (docs/PLAN.md §16, hardware/robot/BOM.md, the
//! ceiling node) and the repository paths that implement them. The build
//! state is not typed by hand: the export checks which paths exist.
//!
//! - built: a product-code path exists;
//! - simulated: only a simulation path exists;
//! - planned: neither.

#[derive(Clone, Copy, Debug)]
pub struct Component {
    pub component: &'static str,
    pub device: &'static str,
    pub design_ref: &'static str,
    /// Product code (runs on the device or its node process).
    pub product: &'static [&'static str],
    /// Simulation of the part's physics or behaviour.
    pub sim: &'static [&'static str],
}

pub const COMPONENTS: &[Component] = &[
    Component { component: "Ceiling camera (Camera Module 3 Wide NoIR)", device: "ceiling node", design_ref: "PLAN §16", product: &["code/crates/vigil-perception"], sim: &["code/crates/vigil-optics"] },
    Component { component: "IR illuminators (4× SFH 4715AS) + /dev/irled driver", device: "ceiling node", design_ref: "PLAN §16", product: &["code/drivers/irled"], sim: &["code/crates/vigil-optics/src/sources.rs"] },
    Component { component: "Ceiling radar (A121 + 20 mm lens, XM125)", device: "ceiling node", design_ref: "PLAN §16", product: &["code/crates/vigil-radar"], sim: &["code/crates/vigil-sim"] },
    Component { component: "Ceiling mic + speaker (ReSpeaker)", device: "ceiling node", design_ref: "PLAN §16, §5.1", product: &["code/crates/vigil-audio"], sim: &[] },
    Component { component: "Ceiling compute board (Pi 5 / TDA4VM)", device: "ceiling node", design_ref: "PLAN §16", product: &[], sim: &[] },
    Component { component: "Room Compute Unit (switch, PoE, sub-GHz receiver, nurse-call relay, TPM)", device: "room", design_ref: "PLAN §5.2", product: &["code/crates/vigil-rcu"], sim: &[] },
    Component { component: "E-Call pendant + receiver (2× CC1312R)", device: "resident", design_ref: "PLAN §16, §5.3", product: &["code/crates/vigil-pendant"], sim: &[] },
    Component { component: "Robot main computer (Pi 5 / TDA4VH)", device: "robot", design_ref: "BOM: main computer", product: &[], sim: &[] },
    Component { component: "Safety controller (TMS570LC4357)", device: "robot", design_ref: "BOM: safety controller; WIRING", product: &["code/crates/vigil-safety"], sim: &["code/crates/vigil-world/src/robot_body.rs"] },
    Component { component: "LiDAR (RPLIDAR C1)", device: "robot", design_ref: "BOM: LiDAR", product: &["code/crates/vigil-robot/src/separation.rs"], sim: &["code/crates/vigil-world/src/lidar_scene.rs"] },
    Component { component: "Depth camera (RealSense D435)", device: "robot", design_ref: "BOM: depth camera", product: &["code/crates/vigil-robot/src/depth.rs"], sim: &["code/crates/vigil-optics/src/depth.rs"] },
    Component { component: "Head radar (A121)", device: "robot", design_ref: "BOM: head radar", product: &["code/crates/vigil-radar"], sim: &["code/crates/vigil-sim"] },
    Component { component: "Head IR illuminator (2× SFH 4715AS) + strobe driver", device: "robot", design_ref: "BOM: head IR illuminator", product: &["code/drivers/irled"], sim: &[] },
    Component { component: "Head camera (Camera Module 3 Wide NoIR)", device: "robot", design_ref: "BOM: head camera", product: &["code/crates/vigil-robot/src/head_camera.rs"], sim: &["code/crates/vigil-world/src/robot_sensors.rs"] },
    Component { component: "Mic array + speaker (ReSpeaker v3), two-way audio", device: "robot", design_ref: "BOM: mic array", product: &["code/crates/vigil-audio"], sim: &[] },
    Component { component: "Holding brakes (2× ROBA-stop-M size 2)", device: "robot", design_ref: "BOM: holding brakes", product: &["code/crates/vigil-safety/src/controller.rs"], sim: &["code/crates/vigil-world/src/robot_body.rs"] },
    Component { component: "Drive motors, drivers and encoders", device: "robot", design_ref: "BOM: drive motors", product: &["code/crates/vigil-motord"], sim: &["code/crates/vigil-world/src/robot_body.rs"] },
    Component { component: "Battery packs, BMS and dock charging", device: "robot", design_ref: "BOM: battery", product: &[], sim: &["code/crates/vigil-world/src/robot_body.rs", "code/crates/vigil-hw/src/battery.rs", "code/crates/vigil-hw/src/charge.rs", "hardware/robot/dock.mjcf.xml"] },
    Component { component: "Bumper and cliff sensors", device: "robot", design_ref: "BOM: bumper and cliff sensors", product: &["code/crates/vigil-safety/src/sensors.rs"], sim: &["code/crates/vigil-world/src/robot_body.rs"] },
    Component { component: "Emergency stop", device: "robot", design_ref: "BOM: emergency stop", product: &["code/crates/vigil-safety/src/controller.rs"], sim: &["code/crates/vigil-world/src/robot_body.rs"] },
    Component { component: "Telescoping neck + clutch switch", device: "robot", design_ref: "DESIGN.md; PLAN §5.4", product: &["code/crates/vigil-robot/src/body.rs", "code/crates/vigil-safety/src/controller.rs"], sim: &["code/crates/vigil-world/src/robot_body.rs"] },
    Component { component: "Amber light ring", device: "robot", design_ref: "BOM: amber light ring", product: &["code/crates/vigil-robot/src/body.rs"], sim: &[] },
    Component { component: "Privacy shutter", device: "robot", design_ref: "WIRING; PLAN §5.4", product: &["code/crates/vigil-robot/src/body.rs"], sim: &[] },
    Component { component: "Localisation (scan matching + odometry)", device: "robot", design_ref: "PLAN §5.4, §16", product: &["code/crates/vigil-mapping"], sim: &["code/crates/vigil-world/src/lidar_scene.rs"] },
    Component { component: "IMU", device: "robot", design_ref: "PLAN §5.4", product: &[], sim: &[] },
    Component { component: "8\" screen and LED eyes", device: "robot", design_ref: "PLAN §5.4", product: &[], sim: &[] },
    Component { component: "Wi-Fi uplink (HTTPS with rustls to /device/v1)", device: "robot, ceiling node", design_ref: "WIRING; devices", product: &["code/crates/vigil-uplink", "code/crates/vigil-cloud"], sim: &[] },
    Component { component: "Supervisor / watchdog process", device: "all nodes", design_ref: "PLAN §16", product: &["code/crates/vigil-supervisor"], sim: &[] },
    Component { component: "Staff app", device: "staff phones", design_ref: "PLAN §2-3", product: &["web/src/pages/staff"], sim: &[] },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique() {
        for (i, a) in COMPONENTS.iter().enumerate() {
            assert!(COMPONENTS[i + 1..].iter().all(|b| b.component != a.component), "{}", a.component);
        }
    }
}
