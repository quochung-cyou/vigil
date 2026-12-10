//! Printing the robot's large round parts on a desktop printer.
//!
//! The bed is a QIDI Max4's (index id "qidi-max4"): an enclosed printer with a heated chamber
//! that lists ASA, PC and TPU 95A. A ring wider than the bed is printed in N arc segments, N the
//! smallest whole number whose segment (with its lap) spans no more than the usable bed:
//! chord = 2·R·sin(α/2) ≤ bed − 2·margin, α = 360°/N + the lap's overlap.
//!
//! Seams go where no cut-out is, and the shell's, skirt's and dome's seams are staggered so no
//! vertical joint runs through the body. The bumper's segments butt at the ends of its four
//! Mayser switch edges (each segment rides its own edge); the light ring's diffuser segments butt
//! too, seated in the shell. The structural ASA segments are joined by a lap: the End edge
//! carries a tongue of half the wall past the seam, the next segment's Start edge the matching
//! rebate, and M3 heat-set inserts (PEM IUT, index id "pem-si") in bosses on the tongue take
//! screws through the outer skin. The joint is sized against the load that tips the robot over
//! its rim (stability), with a factor [D]: the inserts by their pull-out, the tongue by ASA's
//! interlayer (Z) tensile strength (index id "qidi-asa").


#[derive(Clone, Copy, Debug)]
pub struct Printer {
    pub name: &'static str,
    pub datasheet: &'static str,
    pub bed_m: [f64; 3],
    pub chamber_max_c: f64,
}

pub const PRINTER: Printer = Printer { name: "QIDI Max4", datasheet: "qidi-max4", bed_m: [0.390, 0.390, 0.340], chamber_max_c: 65.0 };
/// Kept clear at each bed edge for the brim and the printer's edge tolerance [D].
pub const BED_MARGIN_M: f64 = 0.010;

/// The usable span of the bed's shorter side.
pub fn usable_bed_m() -> f64 {
    PRINTER.bed_m[0].min(PRINTER.bed_m[1]) - 2.0 * BED_MARGIN_M
}

/// The chord a ring segment of outer radius `r` spanning `deg` takes on the bed.
pub fn chord_m(r: f64, deg: f64) -> f64 {
    if deg >= 180.0 {
        2.0 * r
    } else {
        2.0 * r * (deg.to_radians() / 2.0).sin()
    }
}

/// Segments a ring of outer radius `r` needs when each carries `overlap_deg` of lap.
pub fn segments_needed(r: f64, overlap_deg: f64) -> u32 {
    if 2.0 * r <= usable_bed_m() {
        return 1;
    }
    (2..=64).find(|n| chord_m(r, 360.0 / *n as f64 + overlap_deg) <= usable_bed_m()).expect("a ring this size always splits")
}

/// How a ring's segments meet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Joint {
    /// Lap with heat-set inserts (structural ASA).
    Lap,
    /// Butted, each segment held by what it sits on.
    Butt,
}

/// The robot's printed rings: layout id, joint, and fixed seam angles if any (deg).
#[derive(Clone, Copy, Debug)]
pub struct Ring {
    pub id: &'static str,
    pub joint: Joint,
    /// Seams placed by the design rather than searched (the bumper's edge ends).
    pub fixed_seams_deg: Option<&'static [f64]>,
}

pub const RINGS: &[Ring] = &[
    Ring { id: "skirt", joint: Joint::Lap, fixed_seams_deg: None },
    Ring { id: "shell", joint: Joint::Lap, fixed_seams_deg: None },
    Ring { id: "dome", joint: Joint::Lap, fixed_seams_deg: None },
    Ring { id: "ring", joint: Joint::Butt, fixed_seams_deg: None },
    // The four Mayser edges span 0-90°, 90-180°, … (assembly's bumper azimuths).
    Ring { id: "bumper", joint: Joint::Butt, fixed_seams_deg: Some(&[0.0, 90.0, 180.0, 270.0]) },
];

pub fn ring(id: &str) -> Option<&'static Ring> {
    RINGS.iter().find(|r| r.id == id)
}

/// Design factor on the joint load [D].
pub const JOINT_FACTOR: f64 = 2.0;
/// Inserts per seam, the screw clearance hole [D: larger than M3, smaller than the IUT pilot Ø3.86].
pub const INSERTS_PER_SEAM: u32 = 2;
pub const SCREW_CLEARANCE_M: f64 = 0.0034;
/// PEM IUTx-M3 (pem-si p.6, p.10): installation hole, minimum depth, knurl Ø, pull-out in ABS.
pub const INSERT_HOLE_M: f64 = 0.00401;
pub const INSERT_DEPTH_M: f64 = 0.0065;
pub const INSERT_OD_M: f64 = 0.00455;
pub const INSERT_PULL_OUT_N: f64 = 730.0;
/// pem-si p.25: boss Ø = 2 × insert Ø.
pub const BOSS_D_M: f64 = 2.0 * INSERT_OD_M;
/// QIDI ASA, tensile breaking strength Z (qidi-asa p.3).
pub const ASA_Z_TENSILE_PA: f64 = 27.87e6;
/// The tongue's edge distance: the boss centre at least one boss Ø from the seam and the tongue's end [D].
pub fn overlap_m() -> f64 {
    2.0 * BOSS_D_M
}

/// One lap seam's sizing against the design load.
#[derive(Clone, Copy, Debug)]
pub struct LapCheck {
    pub load_n: f64,
    pub inserts_n: f64,
    pub tongue_n: f64,
}

/// `wall` the ring's wall, `height` its height, `load` the rim load that tips the robot.
pub fn lap_check(wall: f64, height: f64, load: f64) -> LapCheck {
    LapCheck { load_n: JOINT_FACTOR * load, inserts_n: INSERTS_PER_SEAM as f64 * INSERT_PULL_OUT_N, tongue_n: wall / 2.0 * height * ASA_Z_TENSILE_PA }
}

/// An angular interval (deg, centre and half width) that no seam may cross.
#[derive(Clone, Copy, Debug)]
pub struct Keepout {
    pub centre_deg: f64,
    pub half_deg: f64,
}

fn wrap(a: f64) -> f64 {
    let x = (a + 180.0).rem_euclid(360.0) - 180.0;
    if x <= -180.0 {
        x + 360.0
    } else {
        x
    }
}

/// The clearance (deg) from seams at `start + k·360/n` (each with `lap_deg` of lap beside it) to
/// the keep-outs and to other rings' seams; negative when a seam crosses one.
pub fn seam_clearance_deg(start: f64, n: u32, lap_deg: f64, keep: &[Keepout], other_seams: &[f64]) -> f64 {
    let step = 360.0 / n as f64;
    let mut worst = f64::INFINITY;
    for k in 0..n {
        let s = start + k as f64 * step;
        for o in keep {
            worst = worst.min(wrap(s - o.centre_deg).abs() - o.half_deg - lap_deg);
        }
        for o in other_seams {
            worst = worst.min(wrap(s - o).abs() - lap_deg);
        }
    }
    worst
}

/// Seam sets for a ring, best first: fixed, or every start angle (0.5° steps) that clears the
/// keep-outs, ordered by how far its seams stay from them and from the other rings' seams.
pub fn seam_options(r: &Ring, n: u32, lap_deg: f64, keep: &[Keepout], other_seams: &[f64]) -> Vec<Vec<f64>> {
    if let Some(f) = r.fixed_seams_deg {
        return vec![f.to_vec()];
    }
    if n <= 1 {
        return vec![vec![]];
    }
    let step = 360.0 / n as f64;
    let mut starts: Vec<(f64, f64)> = (0..(step * 2.0) as u32).map(|i| i as f64 * 0.5).map(|s| (s, seam_clearance_deg(s, n, lap_deg, keep, other_seams))).filter(|(s, _)| seam_clearance_deg(*s, n, lap_deg, keep, &[]) > 0.0).collect();
    starts.sort_by(|a, b| b.1.total_cmp(&a.1));
    starts.into_iter().map(|(s, _)| (0..n).map(|k| s + k as f64 * step).collect()).collect()
}

/// The best seam set (see seam_options).
pub fn seams_deg(r: &Ring, n: u32, lap_deg: f64, keep: &[Keepout], other_seams: &[f64]) -> Vec<f64> {
    seam_options(r, n, lap_deg, keep, other_seams).into_iter().next().unwrap_or_default()
}

// ----- the export's segments ----------------------------------------------------

use vigil_contract::{AsmFeature, AsmLap, AsmPart, FeatureKind, LapEnd, LapSide, NumberTag};

fn rot_z(deg: f64, p: [f64; 3]) -> [f64; 3] {
    let (s, c) = deg.to_radians().sin_cos();
    [c * p[0] - s * p[1], s * p[0] + c * p[1], p[2]]
}

/// A feature's azimuth (deg) and half-width (deg) about the part's axis; None for one on the axis.
fn extent_deg(f: &AsmFeature) -> Option<(f64, f64)> {
    let rho = f.pos_m[0].hypot(f.pos_m[1]);
    if rho < 0.001 {
        return None;
    }
    let half = (f.size_m[0].max(f.size_m[1]) / 2.0).atan2(rho).to_degrees();
    Some((f.pos_m[1].atan2(f.pos_m[0]).to_degrees(), half))
}

/// A feature turned into a segment's frame (the segment is yawed by `yaw_deg`).
fn into_segment(f: &AsmFeature, yaw_deg: f64) -> AsmFeature {
    let rpy = match f.rpy_rad {
        None => [0.0, 0.0, -yaw_deg.to_radians()],
        Some([r, p, y]) if r == 0.0 && p == 0.0 => [0.0, 0.0, y - yaw_deg.to_radians()],
        Some(other) => panic!("feature {} on a printed ring has a non-yaw turn {other:?}", f.id),
    };
    AsmFeature { pos_m: rot_z(-yaw_deg, f.pos_m), rpy_rad: Some(rpy), mate: f.mate.map(|m| rot_z(-yaw_deg, m)), ..f.clone() }
}

fn wall_m(p: &AsmPart) -> f64 {
    p.dims.iter().find(|d| d.quantity == "wall").map(|d| d.value_mm / 1000.0).unwrap_or_else(|| panic!("{} has no wall", p.id))
}

/// The turn (rpy) that points a feature's z along the unit vector `a`.
fn rpy_along(a: [f64; 3]) -> [f64; 3] {
    [0.0, a[0].hypot(a[1]).atan2(a[2]), a[1].atan2(a[0])]
}

/// The top of a band cut-out through the whole wall (a 360° window), part frame; else the bottom.
fn band_top(p: &AsmPart) -> f64 {
    p.features.iter().filter(|f| f.kind == FeatureKind::Cutout && extent_deg(f).is_none() && f.size_m[0] > p.size_m[0]).map(|f| f.pos_m[2] + f.size_m[2] / 2.0).fold(-p.size_m[2] / 2.0, f64::max)
}

/// The radius the printed part actually reaches: the dome is a spherical cap (the CAD's dome():
/// base radius w/2, rise h) whose band below its LiDAR window is cut away, so it ends where its
/// outer surface meets the window's top; the other rings reach their envelope.
pub fn printed_radius(p: &AsmPart) -> f64 {
    let (r, h) = (p.size_m[0] / 2.0, p.size_m[2]);
    if p.model != vigil_contract::PartModel::Dome {
        return r;
    }
    let rs = (r * r + h * h) / (2.0 * h);
    let zc = h / 2.0 - rs;
    (rs * rs - (band_top(p) - zc).powi(2)).max(0.0).sqrt().min(r)
}

/// The insert stations on a vertical wall's seam at azimuth `phi_deg` and heights `zs` (part
/// frame): each a point on the wall's mid-surface (where the tongue meets the outer skin) and the
/// wall's outward normal there.
fn stations(p: &AsmPart, phi_deg: f64, zs: &[f64]) -> Vec<([f64; 3], [f64; 3])> {
    let (r_out, wall) = (p.size_m[0] / 2.0, wall_m(p));
    zs.iter()
        .map(|z| {
            let u = rot_z(phi_deg, [1.0, 0.0, 0.0]);
            ([(r_out - wall / 2.0) * u[0], (r_out - wall / 2.0) * u[1], *z], u)
        })
        .collect()
}

/// Whether a lap boss on `p` at world azimuth `phi_deg`, part-frame height `z`, stands clear of every
/// layout part but the ring itself (its cylinder and CLEARANCE_M around it, sampled).
fn boss_clear(p: &AsmPart, layout: &[crate::layout::LayoutPart], phi_deg: f64, z: f64) -> bool {
    let wall = wall_m(p);
    let boss_h = INSERT_DEPTH_M - wall / 2.0 + 0.001;
    let r_in = p.size_m[0] / 2.0 - wall;
    let rr = BOSS_D_M / 2.0 + crate::layout::CLEARANCE_M;
    let (u, t) = (rot_z(phi_deg, [1.0, 0.0, 0.0]), rot_z(phi_deg, [0.0, 1.0, 0.0]));
    for s in [0.2, 0.6, 1.0] {
        let r = r_in - (boss_h + crate::layout::CLEARANCE_M) * s;
        for k in 0..8 {
            let a = k as f64 * std::f64::consts::TAU / 8.0;
            let (dt, dz) = (rr * a.cos(), rr * a.sin());
            let q = [p.pos_m[0] + r * u[0] + dt * t[0], p.pos_m[1] + r * u[1] + dt * t[1], p.pos_m[2] + z + dz];
            if layout.iter().any(|l| l.id != p.id && l.contains(q)) {
                return false;
            }
        }
    }
    true
}

/// Insert heights (part frame) clear at every seam (each seam's boss at seam + lap/2): the evenly
/// spread nominal heights, each slid (1 mm steps) to the nearest height that clears, keeping one
/// boss Ø + 2 mm between them. None when a seam set leaves no such heights.
fn insert_heights(p: &AsmPart, layout: &[crate::layout::LayoutPart], seams: &[f64], lap_deg: f64) -> Option<Vec<f64>> {
    let (h, wall) = (p.size_m[2], wall_m(p));
    let (lo, hi) = (band_top(p) + BOSS_D_M / 2.0 + 0.001, h / 2.0 - wall - BOSS_D_M / 2.0);
    let n = INSERTS_PER_SEAM as usize;
    let mut zs: Vec<f64> = Vec::new();
    for k in 0..n {
        let nominal = lo + (hi - lo) * (k as f64 + 0.5) / n as f64;
        let ok = |z: f64| z >= lo && z <= hi && zs.iter().all(|o| (o - z).abs() >= BOSS_D_M + 0.002) && seams.iter().all(|s| boss_clear(p, layout, s + lap_deg / 2.0, z));
        let z = (0..200).flat_map(|i| [nominal + i as f64 * 0.001, nominal - i as f64 * 0.001]).find(|z| ok(*z))?;
        zs.push(z);
    }
    Some(zs)
}

/// The lap's boss and screw features of one segment (its frame): bosses and inserts on the End
/// tongue, standing inward on its inner face; screw clearance holes through the Start edge's outer skin.
fn lap_features(p: &AsmPart, step_deg: f64, lap_deg: f64, zs: &[f64]) -> Vec<AsmFeature> {
    let wall = wall_m(p);
    let boss_h = INSERT_DEPTH_M - wall / 2.0 + 0.001;
    let src = "print.rs lap [D]: PEM IUTx-M3 hole and depth (pem-si p.6), boss Ø 2 × insert Ø (pem-si p.25)";
    let feat = |kind, id: String, pos, size, depth: Option<f64>, rpy| AsmFeature {
        kind,
        id,
        pos_m: pos,
        size_m: size,
        shape: None,
        depth_m: depth,
        tag: NumberTag::Design,
        source: src.into(),
        rpy_rad: Some(rpy),
        label: None,
        form: None,
        mate: None,
    };
    let at = |m: [f64; 3], n: [f64; 3], s: f64| [m[0] + n[0] * s, m[1] + n[1] * s, m[2] + n[2] * s];
    let mut v = Vec::new();
    let tongue = stations(p, step_deg / 2.0 + lap_deg / 2.0, zs);
    let rebate = stations(p, -step_deg / 2.0 + lap_deg / 2.0, zs);
    for (k, ((m, n), (ms, ns))) in tongue.into_iter().zip(rebate).enumerate() {
        let inward = rpy_along([-n[0], -n[1], -n[2]]);
        // End tongue: the boss on its inner face; the insert hole from the tongue's outer face inward.
        v.push(feat(FeatureKind::Boss, format!("lap_boss_{}", k + 1), at(m, n, -(wall / 2.0 + boss_h / 2.0)), [BOSS_D_M, BOSS_D_M, boss_h], None, inward));
        v.push(feat(FeatureKind::Hole, format!("lap_insert_{}", k + 1), at(m, n, -INSERT_DEPTH_M / 2.0), [INSERT_HOLE_M, INSERT_HOLE_M, INSERT_DEPTH_M], Some(INSERT_DEPTH_M), inward));
        // Start edge: the screw passes the outer skin into the previous segment's tongue.
        v.push(feat(FeatureKind::Hole, format!("lap_screw_{}", k + 1), at(ms, ns, wall / 4.0), [SCREW_CLEARANCE_M, SCREW_CLEARANCE_M, wall / 2.0 + 0.0004], None, rpy_along(ns)));
    }
    v
}

/// The robot's parts with each printed ring wider than the bed replaced by its segments: ids
/// `<ring>_1` …, sweep_deg = 360°/N, yawed to each segment's centre; seams placed by `seams_deg`
/// (staggered in RINGS order); features moved into the segment that holds them; laps and their
/// inserts on the Lap rings, their bosses clear of the `layout` parts (seams and insert heights
/// chosen so); masses shared by N. `rim_load_n` sizes the laps (lap_check).
pub fn segment_rings(parts: Vec<AsmPart>, layout: &[crate::layout::LayoutPart], rim_load_n: f64) -> Vec<AsmPart> {
    let mut placed: Vec<f64> = Vec::new();
    let mut seams_of: Vec<(&str, Vec<f64>, u32, f64, Vec<f64>)> = Vec::new();
    for r in RINGS {
        let Some(p) = parts.iter().find(|p| p.id == r.id) else { continue };
        let r_print = printed_radius(p);
        let lap_deg = if r.joint == Joint::Lap { (overlap_m() / r_print).to_degrees() } else { 0.0 };
        let n = match r.fixed_seams_deg {
            Some(f) => f.len() as u32,
            None => segments_needed(r_print, lap_deg),
        };
        let keep: Vec<Keepout> = p.features.iter().filter_map(extent_deg).map(|(c, h)| Keepout { centre_deg: c, half_deg: h }).collect();
        let options = seam_options(r, n, lap_deg, &keep, &placed);
        assert!(!options.is_empty(), "{}: every seam set crosses a cut-out", r.id);
        let (s, zs) = if r.joint == Joint::Lap && n > 1 {
            let c = lap_check(wall_m(p), p.size_m[2], rim_load_n);
            assert!(c.inserts_n >= c.load_n && c.tongue_n >= c.load_n, "{}: the lap does not carry {:.0} N ({c:?})", r.id, c.load_n);
            options
                .into_iter()
                .find_map(|s| insert_heights(p, layout, &s, lap_deg).map(|zs| (s, zs)))
                .unwrap_or_else(|| panic!("{}: no seam set leaves its lap bosses clear of the parts inside", r.id))
        } else {
            (options.into_iter().next().unwrap(), vec![])
        };
        placed.extend(s.iter().copied());
        seams_of.push((r.id, s, n, lap_deg, zs));
    }
    let mut out = Vec::new();
    for p in parts {
        let Some((_, seams, n, lap_deg, zs)) = seams_of.iter().find(|s| s.0 == p.id).cloned() else {
            out.push(p);
            continue;
        };
        if n <= 1 {
            out.push(p);
            continue;
        }
        let step = 360.0 / n as f64;
        let lap = ring(&p.id).unwrap().joint == Joint::Lap;
        for (k, s) in seams.iter().enumerate() {
            let centre = s + step / 2.0;
            let mut features: Vec<AsmFeature> = p
                .features
                .iter()
                .filter(|f| match extent_deg(f) {
                    None => true,
                    Some((a, _)) => wrap(a - centre).abs() <= step / 2.0,
                })
                .map(|f| into_segment(f, centre))
                .collect();
            let mut joints = Vec::new();
            if lap {
                let wall = wall_m(&p);
                let source = format!(
                    "print.rs: {} mm overlap (2 × boss Ø, pem-si p.25) at half the {:.0} mm wall; {} × PEM IUTx-M3 per seam ({:.0} N pull-out in ABS, pem-si p.10) for {:.1} × the {:.0} N rim load that tips the robot [D]",
                    overlap_m() * 1000.0,
                    wall * 1000.0,
                    INSERTS_PER_SEAM,
                    INSERT_PULL_OUT_N,
                    JOINT_FACTOR,
                    rim_load_n
                );
                for end in [LapEnd::Start, LapEnd::End] {
                    joints.push(AsmLap { end, overlap_deg: lap_deg, depth_fraction: 0.5, side: LapSide::Inner, wall_m: wall, tag: NumberTag::Design, source: source.clone() });
                }
                features.extend(lap_features(&p, step, lap_deg, &zs));
            }
            out.push(AsmPart {
                id: format!("{}_{}", p.id, k + 1),
                label: format!("{}, segment {} of {n}", p.label, k + 1),
                rpy_rad: [p.rpy_rad[0], p.rpy_rad[1], p.rpy_rad[2] + centre.to_radians()],
                sweep_deg: Some(step),
                joints,
                features,
                mass_kg: p.mass_kg.map(|m| m / n as f64),
                ..p.clone()
            });
        }
    }
    out
}

/// A lap boss as a cylinder in the robot's frame (for the harness router's obstacles).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BossCylinder {
    pub centre_m: [f64; 3],
    /// Unit axis, pointing inward from the wall.
    pub axis: [f64; 3],
    pub radius_m: f64,
    pub length_m: f64,
}

/// The load the laps are sized for: the larger rim load that tips the robot, neck in or out (stability).
pub fn rim_load_n(d: &crate::design::RobotDesign) -> f64 {
    [0.0, d.neck_max].iter().map(|n| crate::stability::analyse(d, *n).rim_tip_load_n).filter(|x| x.is_finite()).fold(0.0, f64::max)
}

/// The design's lap bosses in the robot's frame at neck extension `neck`, before any routing (the
/// harness router's obstacles): the rings segmented as the export segments them.
pub fn design_lap_bosses(d: &crate::design::RobotDesign, neck: f64) -> Vec<BossCylinder> {
    let layout = crate::layout::parts(d, neck);
    lap_bosses(&segment_rings(crate::asm::robot_parts(d, neck), &layout, rim_load_n(d)))
}

/// Every lap boss of the segmented parts (segment_rings' output), in the robot's frame.
pub fn lap_bosses(parts: &[AsmPart]) -> Vec<BossCylinder> {
    let mut out = Vec::new();
    for p in parts.iter().filter(|p| !p.joints.is_empty()) {
        let yaw = p.rpy_rad[2].to_degrees();
        for f in p.features.iter().filter(|f| f.kind == FeatureKind::Boss) {
            let [_, pitch, fy] = f.rpy_rad.unwrap_or([0.0; 3]);
            let local = [pitch.sin() * fy.cos(), pitch.sin() * fy.sin(), pitch.cos()];
            let c = rot_z(yaw, f.pos_m);
            out.push(BossCylinder { centre_m: [p.pos_m[0] + c[0], p.pos_m[1] + c[1], p.pos_m[2] + c[2]], axis: rot_z(yaw, local), radius_m: f.size_m[0] / 2.0, length_m: f.size_m[2] });
        }
    }
    out
}

/// The segment of a split ring a point (part-local x, y about the ring's axis) falls in.
pub fn segment_at(parts: &[AsmPart], ring_id: &str, x: f64, y: f64) -> Option<String> {
    let a = y.atan2(x).to_degrees();
    parts
        .iter()
        .filter(|p| p.id.strip_prefix(ring_id).is_some_and(|s| s.starts_with('_')))
        .find(|p| p.sweep_deg.is_some_and(|w| wrap(a - p.rpy_rad[2].to_degrees()).abs() <= w / 2.0 + 1e-9))
        .map(|p| p.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_max4_needs_four_segments_for_the_rings() {
        let lap = overlap_m();
        for r in [0.219, 0.223, 0.230, 0.240] {
            let n = segments_needed(r, (lap / r).to_degrees());
            assert_eq!(n, 4, "r {r}");
            assert!(chord_m(r, 90.0 + (lap / r).to_degrees()) <= usable_bed_m());
        }
        // A bed that takes the whole ring prints it in one piece.
        assert_eq!(segments_needed(0.150, 5.0), 1);
    }

    #[test]
    fn a_lap_carries_the_tip_load() {
        let c = lap_check(0.004, 0.190, 410.0);
        assert!(c.inserts_n >= c.load_n && c.tongue_n >= c.load_n, "{c:?}");
        // One insert per seam would not.
        assert!(INSERT_PULL_OUT_N < c.load_n);
    }

    #[test]
    fn seams_avoid_a_cut_out_and_each_other() {
        let keep = [Keepout { centre_deg: 0.0, half_deg: 14.0 }];
        let s = seams_deg(&RINGS[1], 4, 2.5, &keep, &[45.0, 135.0, 225.0, 315.0]);
        assert_eq!(s.len(), 4);
        assert!(seam_clearance_deg(s[0], 4, 2.5, &keep, &[45.0, 135.0, 225.0, 315.0]) > 0.0, "{s:?}");
        // A seam on the cut-out is caught.
        assert!(seam_clearance_deg(0.0, 4, 2.5, &keep, &[]) < 0.0);
    }

    /// The exported bosses stand on their ring's inner wall, point inward, and clear the layout parts.
    #[test]
    fn the_robot_lap_bosses_stand_inward_on_their_walls() {
        let d = crate::design::RobotDesign::DEFAULT;
        let (r, _) = crate::assembly::robot(&d);
        let bosses = lap_bosses(&r.parts);
        let laps = r.parts.iter().filter(|p| !p.joints.is_empty()).count();
        assert_eq!(bosses.len(), laps * INSERTS_PER_SEAM as usize);
        for b in &bosses {
            let rho = b.centre_m[0].hypot(b.centre_m[1]);
            let radial = [b.centre_m[0] / rho, b.centre_m[1] / rho, 0.0];
            let dot = b.axis[0] * radial[0] + b.axis[1] * radial[1] + b.axis[2] * radial[2];
            assert!(dot < -0.999, "a boss at {:?} does not point inward ({dot})", b.centre_m);
        }
    }

    #[test]
    fn the_cited_documents_are_indexed() {
        for id in [PRINTER.datasheet, "pem-si", "qidi-asa"] {
            assert!(crate::datasheets::find(id).is_some(), "{id}");
        }
    }
}
