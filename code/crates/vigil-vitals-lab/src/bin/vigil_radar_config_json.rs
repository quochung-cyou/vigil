//! The ceiling radar's configuration as the product uses it, for the website
//! (replaces parsing Rust source in tools/web_evidence/sync.py; ledger D-19).
//!
//!   vigil_radar_config_json --out ../web/public/radar/ceiling_radar.json
//!   vigil_radar_config_json --check     (prints to stdout)
//!
//! Values come from vigil_core::radar (ceiling_radar_config, the
//! profile tables), vigil_sim::radar::Beam (the lens aperture model) and
//! vigil_sim::radar_mount (the commissioned mount over the night apartment's bed).

use std::path::PathBuf;
use vigil_core::radar::{ceiling_radar_config, wavelength_m, RadarConfig, CARRIER_HZ, POINT_SPACING_M};
use vigil_sim::radar_mount::{above_bed, nominal_chest_from_head_end_m};
use vigil_vitals_lab::provenance::Provenance;
use vigil_vitals_lab::scene::{Antenna, BED, CEILING_M};

/// The antenna the coverage study chose (docs/results/radar_vitals.md).
pub const CEILING_ANTENNA: Antenna = Antenna::Lens { diameter_mm: 20 };

/// Chest SNR on the beam axis against distance (radar equation, vigil-sim
/// `RadarSim::snr_linear`): the commissioned unit, mid-range materials [M],
/// under the duvet, every 5 cm over the configured range. The website plots
/// it under the estimates' SNR (ledger D-18, visual audit item 18).
fn snr_curve(cfg: &RadarConfig) -> Vec<serde_json::Value> {
    use vigil_sim::radar::{RadarPose, RadarSim, Scatterer};
    let mat = vigil_vitals_lab::scene::Materials::MID;
    let mount = above_bed(&BED, CEILING_M);
    let mut sim = RadarSim::new(cfg.clone(), RadarPose::looking_at(mount.pos, mount.aim), 1);
    sim.beam = CEILING_ANTENNA.beam();
    let axis = (mount.aim - mount.pos).normalized();
    let (r0, r1) = (cfg.point_distance_m(0), cfg.point_distance_m(cfg.num_points as usize - 1));
    let n = ((r1 - r0) / 0.05).round() as usize;
    (0..=n)
        .map(|i| {
            let d = r0 + (r1 - r0) * i as f64 / n as f64;
            let s = Scatterer { pos: mount.pos + axis * d, rcs_m2: mat.patch_rcs_m2, reflectivity: mat.reflectivity, path_loss: mat.duvet_two_way };
            serde_json::json!({ "distanceM": d, "snrDb": 10.0 * sim.snr_linear(&s).max(1e-12).log10() })
        })
        .collect()
}

fn json() -> serde_json::Value {
    let cfg = ceiling_radar_config();
    let beam = CEILING_ANTENNA.beam();
    let mount = above_bed(&BED, CEILING_M);
    let curve = snr_curve(&cfg);
    let (lens_d, label) = match CEILING_ANTENNA {
        Antenna::Bare => (None, "bare A121".to_string()),
        Antenna::Lens { diameter_mm } => (Some(diameter_mm as f64 / 1000.0), CEILING_ANTENNA.label()),
    };
    serde_json::json!({
        "generator": "vigil-vitals-lab vigil_radar_config_json",
        "provenance": Provenance::here("vigil-vitals-lab vigil_radar_config_json", vec![]),
        // The room node processes this radar's frames; the unit hangs above the bed on its cable.
        "device": "ceiling-node-1",
        "speedOfLightMS": vigil_core::SPEED_OF_LIGHT,
        "carrierHz": CARRIER_HZ,
        "wavelengthM": wavelength_m(),
        "pointSpacingM": POINT_SPACING_M,
        "rangeM": [cfg.point_distance_m(0), cfg.point_distance_m(cfg.num_points as usize - 1)],
        "config": {
            "profile": format!("{:?}", cfg.profile),
            "hwaas": cfg.hwaas,
            "startPoint": cfg.start_point,
            "numPoints": cfg.num_points,
            "stepLength": cfg.step_length,
            "sweepsPerFrame": cfg.sweeps_per_frame,
            "sweepRateHz": cfg.sweep_rate_hz,
            "frameRateHz": cfg.frame_rate_hz,
        },
        "radialResolutionFwhmM": cfg.profile.radial_resolution_fwhm_m(),
        // The website's loader (web/src/data/radar/ceilingRadar.ts) reads `lens`.
        "lens": {
            "diameterM": lens_d,
            "apertureEfficiency": if lens_d.is_some() { Some(0.5) } else { None },
            "hpbwDeg": beam.hpbw_e_deg.min(beam.hpbw_h_deg),
        },
        "antenna": {
            "label": label,
            "lensDiameterM": lens_d,
            "apertureEfficiency": if lens_d.is_some() { Some(0.5) } else { None },
            "hpbwDeg": beam.hpbw_e_deg.min(beam.hpbw_h_deg),
            "gainOverBareDb": 10.0 * beam.gain_ratio.log10(),
        },
        "snrCurve": {
            "what": "chest SNR on the beam axis, radar equation, mid-range materials [M], under the duvet",
            "points": curve,
        },
        "mount": {
            "rule": format!("above the bed's long axis, {:.3} m from the head end (nominal supine chest), looking down", nominal_chest_from_head_end_m()),
            "position": [mount.pos.x, mount.pos.y, mount.pos.z],
            "aim": [mount.aim.x, mount.aim.y, mount.aim.z],
        },
    })
}

fn main() {
    let v: Vec<String> = std::env::args().skip(1).collect();
    if v.iter().any(|a| a == "--check") {
        let j = json();
        assert_eq!(j["config"]["numPoints"], 39);
        assert_eq!(j["config"]["sweepRateHz"], 650.0, "the ceiling's sweep rate (ledger D-29)");
        println!("{}", serde_json::to_string_pretty(&j).unwrap());
        return;
    }
    let out = v.iter().position(|a| a == "--out").map(|i| PathBuf::from(&v[i + 1])).expect("--out PATH");
    std::fs::write(&out, serde_json::to_string_pretty(&json()).unwrap() + "\n").unwrap();
    println!("wrote {}", out.display());
}
