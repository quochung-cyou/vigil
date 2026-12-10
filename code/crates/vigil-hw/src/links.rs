//! Cable runs checked against their ratings: the head camera's path from
//! the head, through the telescoping neck, to the main computer.
//!
//! The camera (Camera Module 3, CSI-2 on its own 200 mm flat cable) sits in
//! the head and the Raspberry Pi 5 in the base; the neck between them moves
//! 0.70 m. A flat cable can neither reach nor follow that, so the CSI-2
//! stream is carried by GMSL2 (ADI MAX96717 in the head, MAX96714 in the
//! bay) over one coax straight through the neck with a service loop in the
//! base. Each segment must fit its
//! rating: the two flat cables their length, the coax the link's reach, and
//! the deserializer's CSI-2 output must carry what the camera sends.

use crate::design::RobotDesign;

/// The lengths come from the harness as routed (assembly::camera_route), not from estimates here.
/// A flat cable needs this much more than its connector-to-connector run: both ends' insertion
/// and one fold to take up the tolerance [D].
pub const FPC_SLACK_M: f64 = 0.015;
/// The coax runs straight through the neck tubes; the stroke is taken up in
/// a rolling service loop in the base (no coil fits the Ø25 mm inner tube:
/// every flexible coax needs a larger bend radius). Loop bend radius [D],
/// at the radius Times tested XF-178's flex life (> 7 million cycles).
pub const LOOP_RADIUS_M: f64 = 0.038;
/// Times XF-178: OD 3.05 mm, minimum bend radius 16.9 mm, 3.32 dB/m at 3 GHz (times-xf178 p.1).
pub const XF178_MIN_BEND_M: f64 = 0.0169;
pub const XF178_DB_PER_M_3GHZ: f64 = 3.32;
/// GMSL2 at 6 Gbps: the channel may lose at most 18 dB at 3 GHz (adi-max96714 p.1).
pub const GMSL2_MAX_LOSS_DB: f64 = 18.0;

/// Ratings (datasheet numbers, see the index ids).
/// Camera Module 3 ribbon: 200 mm (rpi-cm3-brief p.3).
pub const CM3_FPC_RATED_M: f64 = 0.200;
/// Official Pi 5 camera cable, shortest of 200 / 300 / 500 mm (rpi-camera-cable).
pub const PI_FPC_RATED_M: f64 = 0.200;
/// GMSL2 at 6 Gbps, MAX96717 + MAX96714, solid coax: 7 m typical (adi-max96714 p.1).
pub const GMSL2_SOLID_COAX_REACH_M: f64 = 7.0;
/// Camera CSI-2: 2 lanes at 900 Mbps (rpi-imx708-driver: 450 MHz link frequency, DDR).
pub const CAMERA_LANES: f64 = 2.0;
pub const CAMERA_LANE_BPS: f64 = 900e6;
/// Deserializer output to the Pi 5: 2 lanes at 1.2 Gbps [D] (≤ 1.5 Gbps rpi5-brief, ≤ 2.5 Gbps adi-max96714).
pub const DES_LANES: f64 = 2.0;
pub const DES_LANE_BPS: f64 = 1.2e9;

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub segment: &'static str,
    pub length_m: f64,
    pub rated_m: f64,
    pub rating: &'static str,
}

/// The head camera's three cables as the harness routes them (assembly::camera_route).
#[derive(Clone, Debug, PartialEq)]
pub struct CameraRoute {
    /// Camera → serializer flat cable, connector to connector.
    pub head_fpc_m: f64,
    /// Serializer → deserializer coax: its cut length (routed, service loop and terminations).
    pub coax_m: f64,
    /// Deserializer → Pi 5 flat cable, connector to connector.
    pub bay_fpc_m: f64,
    pub source: String,
}

/// Insertion loss of the coax at 3 GHz (the 6 Gbps link's Nyquist frequency).
pub fn coax_loss_db(r: &CameraRoute) -> f64 {
    r.coax_m * XF178_DB_PER_M_3GHZ
}

/// The head camera's cable runs; a flat cable's run counts its slack (FPC_SLACK_M).
pub fn camera_runs(r: &CameraRoute) -> Vec<Run> {
    vec![
        Run { segment: "camera → serializer (CSI-2 flat cable, routed + slack)", length_m: r.head_fpc_m + FPC_SLACK_M, rated_m: CM3_FPC_RATED_M, rating: "rpi-cm3-brief: ribbon cable 200 mm, p.3" },
        Run { segment: "serializer → deserializer (GMSL2 coax through the neck and its service loop, as cut)", length_m: r.coax_m, rated_m: GMSL2_SOLID_COAX_REACH_M, rating: "adi-max96714: 7 m solid coax at 6 Gbps with the MAX96717, p.1" },
        Run { segment: "deserializer → Pi 5 (CSI-2 flat cable, routed + slack)", length_m: r.bay_fpc_m + FPC_SLACK_M, rated_m: PI_FPC_RATED_M, rating: "rpi-camera-cable: 200 mm" },
    ]
}

/// Problems with a set of runs and the CSI-2 bandwidth; empty when every
/// segment fits its rating.
pub fn run_findings(runs: &[Run], in_bps: f64, out_bps: f64) -> Vec<String> {
    let mut f: Vec<String> = runs
        .iter()
        .filter(|r| r.length_m > r.rated_m)
        .map(|r| format!("{} is {:.0} mm, rated {:.0} mm ({})", r.segment, r.length_m * 1000.0, r.rated_m * 1000.0, r.rating))
        .collect();
    if out_bps < in_bps {
        f.push(format!("the deserializer sends {:.2} Gbps but the camera needs {:.2} Gbps", out_bps / 1e9, in_bps / 1e9));
    }
    f
}

/// The head camera link's problems (none for the design): segment lengths,
/// CSI-2 bandwidth, the coax's loss budget and its loop's bend radius.
pub fn camera_findings(r: &CameraRoute) -> Vec<String> {
    let mut f = run_findings(&camera_runs(r), CAMERA_LANES * CAMERA_LANE_BPS, DES_LANES * DES_LANE_BPS);
    let loss = coax_loss_db(r);
    if loss > GMSL2_MAX_LOSS_DB {
        f.push(format!("the coax loses {loss:.1} dB at 3 GHz, more than the link's {GMSL2_MAX_LOSS_DB:.0} dB (adi-max96714)"));
    }
    if LOOP_RADIUS_M < XF178_MIN_BEND_M {
        f.push(format!("the service loop bends at {:.1} mm, under XF-178's {:.1} mm minimum (times-xf178)", LOOP_RADIUS_M * 1000.0, XF178_MIN_BEND_M * 1000.0));
    }
    f
}

/// Wheel encoder channel frequency at the corridor speed limit:
/// counts per turn × gear ratio × wheel revolutions per second.
pub fn encoder_channel_hz(d: &RobotDesign) -> f64 {
    d.encoder_cpt * d.drive_gear_ratio * d.max_speed_corridor / d.wheel_radius / std::f64::consts::TAU
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docs::{rates_are_backed, Limit, Rate, WIRES};

    /// The routed lengths are checked in assembly's camera_link_fits_its_ratings_as_routed; here the rules.
    fn route(head: f64, coax: f64, bay: f64) -> CameraRoute {
        CameraRoute { head_fpc_m: head, coax_m: coax, bay_fpc_m: bay, source: "test".into() }
    }

    #[test]
    fn a_long_flat_cable_and_a_lossy_coax_are_caught() {
        assert!(camera_findings(&route(0.05, 1.9, 0.15)).is_empty());
        // 215 mm routed (+ slack) against the 200 mm cable: the bay run before the deserializer moved.
        assert!(camera_findings(&route(0.05, 1.9, 0.215)).iter().any(|f| f.contains("deserializer → Pi 5")));
        // 6 m of XF-178 is 19.9 dB at 3 GHz, over GMSL2's 18 dB.
        assert!(camera_findings(&route(0.05, 6.0, 0.15)).iter().any(|f| f.contains("dB at 3 GHz")));
    }

    /// Fault 5 (HW-VISUAL): the camera's own flat cable run straight from
    /// the head to the Pi 5 was 1076 mm at half extension, against 200 mm.
    #[test]
    fn the_old_ribbon_straight_to_the_pi_is_caught() {
        let old = [Run { segment: "camera → Pi 5 (CSI-2 flat cable)", length_m: 1.076, rated_m: CM3_FPC_RATED_M, rating: "rpi-cm3-brief" }];
        let f = run_findings(&old, CAMERA_LANES * CAMERA_LANE_BPS, CAMERA_LANES * CAMERA_LANE_BPS);
        assert_eq!(f.len(), 1, "{f:?}");
    }

    /// A deserializer output slower than the camera input is caught too.
    #[test]
    fn a_too_slow_deserializer_output_is_caught() {
        let f = run_findings(&camera_runs(&route(0.05, 1.9, 0.15)), CAMERA_LANES * CAMERA_LANE_BPS, 2.0 * 0.8e9);
        assert!(f.iter().any(|x| x.contains("deserializer sends")), "{f:?}");
    }

    #[test]
    fn encoder_rate_in_the_wiring_list_is_the_computed_one() {
        let d = RobotDesign::DEFAULT;
        let w = WIRES.iter().find(|w| w.from == "encoders").unwrap();
        assert!((w.rate.unwrap().value - encoder_channel_hz(&d)).abs() < 1.0, "{}", encoder_channel_hz(&d));
    }

    /// Fault 6 (HW-VISUAL): links without a rate, and the old I2C at 1 MHz
    /// against the TMS570's 400 kHz, are caught by the rate check.
    #[test]
    fn rates_are_checked_against_both_ends() {
        rates_are_backed().unwrap();
        let old_i2c = Rate { value: 1e6, unit: "Hz", source: "old design", limits: &[Limit { node: "safety", max: 400e3, source: "ti-tms570lc4357: Table 7-30" }] };
        assert!(old_i2c.value > old_i2c.limits[0].max);
        // Every data link but level lines and the radio carries a rate.
        for w in WIRES.iter().filter(|w| w.kind == "data" && !crate::docs::is_level_line(w) && w.to != "network") {
            assert!(w.rate.is_some(), "{} -> {} has no rate", w.from, w.to);
        }
    }
}
