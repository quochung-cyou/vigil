//! The cliff stop under cliff-ToF noise, as pre-registered (docs/results/CLIFF_NOISE_PREREG.txt, its sha256
//! printed with the results).
//!
//!   vigil_cliff_noise --ramps ../docs/results/cliff_ramp_readings.json --prereg ../docs/results/CLIFF_NOISE_PREREG.txt \
//!       --markdown ../docs/results/cliff_noise.md --json ../docs/results/cliff_noise.json [--n 10000]
//!
//! Drops run in RobotBody, which is planar and runs the real vigil-safety controller:
//! - A record run (cliff readings scripted to the floor, so nothing trips) gives every 33 ms reading's true ranges
//!   and the reading at which a caster or wheel is first over the edge.
//! - One slot run per confirm reading (the readings scripted to confirm there) gives the stop's margin.
//!
//! Ramps come from mjcf_check's 3D runs, `--record-cliff`. The noise is replayed N times per case and variant:
//! - through sensors.rs `CliffSensorModel::reading`, the product path's model;
//! - into vigil-safety `CliffFilter::update` with the controller's confirm count;
//! - with SHA-256 counter-mode draws.
//!
//! Until the first confirm the readings feed only the filter, and a confirm latches the stop, so the replay is exact
//! for this pipeline.

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::process::ExitCode;
use vigil_hw::RobotDesign;
use vigil_nav::{Pose2, VelocityCommand};
use vigil_safety::controller::SafetyState;
use vigil_safety::sensors::CliffFilter;
use vigil_world::robot_body::sensors::{CliffSensorModel, FloorDrop, Surroundings};
use vigil_world::robot_body::{cliff_models, safety_config, BodyLimits, RobotBody};

const DT: f32 = 0.01;
/// The drop's edge ahead of the front-most support point at the start [D] (the prereg).
const RUNUP_M: f32 = 1.0;
/// The braking allowance on the slot run's stop [P]: MuJoCo's suspended hard stop 0.067 m against its 0.065 m closed form.
const BRAKE_ALLOWANCE: f32 = 0.067 / 0.065 - 1.0;
/// t₃'s 95th percentile, to scale it to the same 90 % bound as the normal's 1.645.
const T3_P95: f64 = 2.353;
const Z90: f64 = 1.645;

/// SHA-256 counter mode: four uniforms in (0, 1) per (tag, sample, sensor, reading).
fn uniforms(tag: &str, sample: u64, sensor: u32, reading: u64) -> [f64; 4] {
    let mut h = Sha256::new();
    h.update(b"vigil-cliff-noise|");
    h.update(tag.as_bytes());
    h.update(sample.to_le_bytes());
    h.update(sensor.to_le_bytes());
    h.update(reading.to_le_bytes());
    let d = h.finalize();
    std::array::from_fn(|k| {
        let x = u64::from_le_bytes(d[8 * k..8 * k + 8].try_into().unwrap()) >> 11;
        (x as f64 + 0.5) / (1u64 << 53) as f64
    })
}

/// Four standard normals (two Box-Muller pairs) from one counter.
fn normals(tag: &str, sample: u64, sensor: u32, reading: u64) -> [f64; 4] {
    let u = uniforms(tag, sample, sensor, reading);
    let pair = |a: f64, b: f64| {
        let r = (-2.0 * a.ln()).sqrt();
        let (s, c) = (std::f64::consts::TAU * b).sin_cos();
        (r * c, r * s)
    };
    let (a, b) = pair(u[0], u[1]);
    let (c, d) = pair(u[2], u[3]);
    [a, b, c, d]
}

/// A t₃ draw from four normals: z / sqrt(χ²₃ / 3).
fn t3(z: [f64; 4]) -> f64 {
    z[0] / ((z[1] * z[1] + z[2] * z[2] + z[3] * z[3]) / 3.0).sqrt()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Variant {
    V0,
    V1,
    V2,
    S2a,
    S2b,
    V0x15,
    V0t3,
    V1t3,
}

impl Variant {
    const ALL: [Variant; 8] = [Variant::V0, Variant::V1, Variant::V2, Variant::S2a, Variant::S2b, Variant::V0x15, Variant::V0t3, Variant::V1t3];
    fn name(self) -> &'static str {
        match self {
            Variant::V0 => "V0 independent",
            Variant::V1 => "V1 unit offset 50/50",
            Variant::V2 => "V2 all offset",
            Variant::S2a => "S2a worst unit",
            Variant::S2b => "S2b worst unit + noise",
            Variant::V0x15 => "V0 × 1.5 (sensitivity)",
            Variant::V0t3 => "V0 t₃ (sensitivity)",
            Variant::V1t3 => "V1 t₃ (sensitivity)",
        }
    }
    fn gating(self) -> bool {
        matches!(self, Variant::V0 | Variant::V1 | Variant::V2 | Variant::S2a | Variant::S2b)
    }
    /// The draw in σ units. `worst` is the worst unit's sign: −1 for the drops (reads short), +1 for the ramps (long).
    fn draw(self, unit: f64, z: [f64; 4], worst: f64) -> f64 {
        let h = 0.5f64.sqrt();
        match self {
            Variant::V0 => z[0],
            Variant::V1 => h * unit + h * z[0],
            Variant::V2 => unit,
            Variant::S2a => worst * Z90,
            Variant::S2b => worst * Z90 + h * z[0],
            Variant::V0x15 => 1.5 * z[0],
            Variant::V0t3 => Z90 / T3_P95 * t3(z),
            Variant::V1t3 => h * unit + h * Z90 / T3_P95 * t3(z),
        }
    }
}

/// The controller's confirm count, floor range and trip, from the product's own configuration.
struct Trip {
    floor: f32,
    trip: f32,
    confirm: u8,
    rho: f32,
    models: [CliffSensorModel; 4],
}

/// The first reading at which any sensor's CliffFilter confirms, over `ranges` (true slant ranges, m; None: no return).
fn first_confirm(t: &Trip, ranges: &[[Option<f32>; 4]], tag: &str, sample: u64, v: Variant, worst: f64) -> Option<usize> {
    let mut filters = [CliffFilter::default(); 4];
    let unit: [f64; 4] = std::array::from_fn(|i| normals(tag, sample, i as u32, u64::MAX)[0]);
    for (j, r) in ranges.iter().enumerate() {
        let mut hit = false;
        for i in 0..4 {
            let z = normals(tag, sample, i as u32, j as u64);
            let reading = r[i].and_then(|m| t.models[i].reading(m, t.rho, v.draw(unit[i], z, worst) as f32));
            hit |= filters[i].update(reading, true, t.floor, t.trip, t.confirm);
        }
        if hit {
            return Some(j);
        }
    }
    None
}

/// Clopper-Pearson one-sided 95 % upper bound on a rate with `x` events in `n` trials.
fn cp_upper(x: u64, n: u64) -> f64 {
    let cdf = |p: f64| -> f64 {
        // P(X ≤ x) for Binomial(n, p), summed in logs.
        let (ln_p, ln_q) = (p.ln(), (1.0 - p).ln());
        let mut ln_c = 0.0f64;
        let mut s = 0.0;
        for k in 0..=x {
            if k > 0 {
                ln_c += ((n - k + 1) as f64).ln() - (k as f64).ln();
            }
            s += (ln_c + k as f64 * ln_p + (n - k) as f64 * ln_q).exp();
        }
        s
    };
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        if cdf(mid) > 0.05 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

struct DropCase {
    depth_m: f32,
    v: f32,
    approach_deg: f32,
    name: String,
}

/// The drop scene: a half-plane `RUNUP_M` ahead of the front-most support point, its normal at the approach angle.
fn drop_scene(d: &RobotDesign, c: &DropCase) -> (Surroundings, [f32; 2], f32) {
    let a = c.approach_deg.to_radians();
    let n = [a.cos(), a.sin()];
    let lead = supports(d, &Pose2 { x: 0.0, y: 0.0, yaw: 0.0 }).iter().map(|p| p[0] * n[0] + p[1] * n[1]).fold(f32::NEG_INFINITY, f32::max);
    let e = lead + RUNUP_M;
    let t = [-n[1], n[0]];
    let far = 20.0;
    let corner = |s: f32, w: f32| [n[0] * s + t[0] * w, n[1] * s + t[1] * w];
    let polygon = vec![corner(e, -far), corner(e + far, -far), corner(e + far, far), corner(e, far)];
    (Surroundings { drops: vec![FloorDrop { polygon, depth_m: c.depth_m }], ..Default::default() }, n, e)
}

/// The caster balls' support points and the drive wheels' contacts, world frame.
fn supports(d: &RobotDesign, p: &Pose2) -> Vec<[f32; 2]> {
    let (s, c) = p.yaw.sin_cos();
    let mut pts: Vec<[f64; 2]> = d.caster_positions().to_vec();
    pts.push([0.0, d.wheel_offset]);
    pts.push([0.0, -d.wheel_offset]);
    pts.iter().map(|q| [p.x + q[0] as f32 * c - q[1] as f32 * s, p.y + q[0] as f32 * s + q[1] as f32 * c]).collect()
}

/// A booted body at the origin facing +x, at rest, in `env`.
fn body(env: &Surroundings, script: Vec<[Option<u16>; 4]>, record: bool) -> RobotBody {
    let mut b = RobotBody::new(Pose2 { x: 0.0, y: 0.0, yaw: 0.0 }, BodyLimits::default());
    b.surroundings = env.clone();
    b.cliff_script = Some(script);
    b.cliff_record = if record { Some(Vec::new()) } else { None };
    b.step(VelocityCommand { v: 0.0, omega: 0.0 }, 0.0, 0.0, DT);
    b
}

struct DropRecord {
    /// True ranges per reading, and the reading at which a caster or wheel is first over the edge.
    ranges: Vec<[Option<f32>; 4]>,
    poses: Vec<Pose2>,
    k_edge: usize,
}

fn record_drop(d: &RobotDesign, c: &DropCase, env: &Surroundings, floor_mm: u16) -> DropRecord {
    let mut b = body(env, vec![[Some(floor_mm); 4]], true);
    let seconds = RUNUP_M / c.v + c.v / d.max_accel as f32 + 2.0;
    for _ in 0..(seconds / DT).round() as usize {
        b.step(VelocityCommand { v: c.v, omega: 0.0 }, b.neck_m, b.head_pitch, DT);
    }
    let log = b.cliff_record.take().unwrap_or_default();
    let k_edge = log.iter().position(|(p, _)| supports(d, p).iter().any(|q| env.floor_drop(*q) > 0.0)).unwrap_or(log.len());
    DropRecord { ranges: log.iter().map(|(_, r)| r.map(Some)).collect(), poses: log.iter().map(|(p, _)| *p).collect(), k_edge }
}

/// The stop from a confirm at reading `k`: (the leading support point's margin to the edge at rest, the bumper's, the
/// braking distance from the confirm), m.
fn slot_run(d: &RobotDesign, c: &DropCase, env: &Surroundings, n: [f32; 2], e: f32, floor_mm: u16, k: usize, at_confirm: Pose2) -> (f32, f32, f32) {
    let mut script = vec![[Some(floor_mm); 4]; k.saturating_sub(1)];
    script.push([None; 4]);
    let mut b = body(env, script, false);
    for _ in 0..((RUNUP_M / c.v + c.v / d.max_accel as f32 + 6.0) / DT).round() as usize {
        b.step(VelocityCommand { v: c.v, omega: 0.0 }, b.neck_m, b.head_pitch, DT);
        if matches!(b.safety_state(), SafetyState::TorqueOff(_)) && b.v.abs() < 1e-4 {
            break;
        }
    }
    let lead = supports(d, &b.pose).iter().map(|p| e - (p[0] * n[0] + p[1] * n[1])).fold(f32::INFINITY, f32::min);
    let bumper = e - (b.pose.x * n[0] + b.pose.y * n[1]) - d.bumper_radius as f32;
    let braking = (b.pose.x - at_confirm.x) * n[0] + (b.pose.y - at_confirm.y) * n[1];
    (lead, bumper, braking)
}

struct Row {
    case: String,
    variant: Variant,
    n: u64,
    misses: u64,
    bound: f64,
    min_margin: f32,
    min_margin_adj: f32,
    min_bumper: f32,
    slots: (usize, usize, usize),
    k_edge: usize,
}

fn read_ramps(path: &Path) -> Result<Vec<(String, Vec<[Option<f32>; 4]>)>, String> {
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in v["records"].as_array().ok_or("no records")? {
        let label = r["label"].as_str().unwrap_or("?").to_string();
        let readings = r["readings"].as_array().ok_or("no readings")?.iter().map(|x| std::array::from_fn(|i| x[i].as_f64().map(|m| m as f32))).collect();
        out.push((label, readings));
    }
    Ok(out)
}

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let n: u64 = arg(&args, "--n").and_then(|s| s.parse().ok()).unwrap_or(10_000);
    let d = RobotDesign::DEFAULT;
    let cfg = safety_config(&d);
    let rho = RobotBody::new(Pose2 { x: 0.0, y: 0.0, yaw: 0.0 }, BodyLimits::default()).floor_reflectance;
    let t = Trip { floor: cfg.cliff_floor_range_m, trip: cfg.cliff_trip_m, confirm: cfg.cliff_confirm, rho, models: cliff_models(&d) };
    let floor_mm = (t.floor * 1000.0).round() as u16;
    let prereg_sha = arg(&args, "--prereg").map(|p| std::fs::read(p).map(|b| format!("{:x}", Sha256::digest(&b))).unwrap_or_else(|e| format!("unreadable: {e}"))).unwrap_or_else(|| "not given".into());

    // Drops.
    // The slow test speed (RobotDesign::test_speed_slow_m_s, the descoped hitch's push speed kept at its recorded value):
    // part of N-31's recorded evidence.
    let slow = d.test_speed_slow_m_s as f32;
    let mut cases = Vec::new();
    for (depth, dname) in [(0.030f32, "30 mm drop".to_string()), (d.step_down_limit_m() as f32, format!("{:.1} mm, the 5° step-down", d.step_down_limit_m() * 1e3))] {
        for (v, vname) in [(d.max_speed_room as f32, "room"), (slow, "slow")] {
            for a in [0.0f32, 30.0] {
                cases.push(DropCase { depth_m: depth, v, approach_deg: a, name: format!("{dname} | {vname} {v:.3} m/s | {a:.0}°") });
            }
        }
    }
    let mut drop_rows = Vec::new();
    for c in &cases {
        let (env, nrm, e) = drop_scene(&d, c);
        let rec = record_drop(&d, c, &env, floor_mm);
        // The readings up to the one at which a caster or wheel is first over the edge: a confirm after it is a miss
        // (the prereg); one at it has its stop over the edge, a miss by its margin.
        let window = &rec.ranges[..(rec.k_edge + 1).min(rec.ranges.len())];
        let mut slots: HashMap<usize, (f32, f32, f32)> = HashMap::new();
        for v in Variant::ALL {
            let tag = format!("drop|{}|{:?}", c.name, v);
            let mut misses = 0u64;
            let (mut min_m, mut min_adj, mut min_b) = (f32::INFINITY, f32::INFINITY, f32::INFINITY);
            let mut ks = Vec::new();
            for s in 0..n {
                match first_confirm(&t, window, &tag, s, v, -1.0) {
                    Some(k) if k <= rec.k_edge => {
                        let (m, b, br) = *slots.entry(k).or_insert_with(|| slot_run(&d, c, &env, nrm, e, floor_mm, k, rec.poses[k]));
                        if m <= 0.0 {
                            misses += 1;
                        }
                        min_m = min_m.min(m);
                        min_adj = min_adj.min(m - BRAKE_ALLOWANCE * br);
                        min_b = min_b.min(b);
                        ks.push(k);
                    }
                    _ => misses += 1,
                }
            }
            ks.sort_unstable();
            let q = |f: f64| ks.get(((ks.len() as f64 - 1.0) * f).round() as usize).copied().unwrap_or(0);
            drop_rows.push(Row { case: c.name.clone(), variant: v, n, misses, bound: cp_upper(misses, n), min_margin: min_m, min_margin_adj: min_adj, min_bumper: min_b, slots: (q(0.0), q(0.5), q(1.0)), k_edge: rec.k_edge });
            eprintln!("drop {} {}: {} misses of {n}", c.name, v.name(), misses);
        }
    }

    // Ramps.
    let mut ramp_rows = Vec::new();
    if let Some(p) = arg(&args, "--ramps") {
        match read_ramps(Path::new(p)) {
            Ok(recs) => {
                for (label, readings) in &recs {
                    for v in Variant::ALL {
                        let tag = format!("ramp|{label}|{v:?}");
                        let stops = (0..n).filter(|&s| first_confirm(&t, readings, &tag, s, v, 1.0).is_some()).count() as u64;
                        ramp_rows.push((label.clone(), v, stops, cp_upper(stops, n)));
                        eprintln!("ramp {label} {}: {stops} false stops of {n}", v.name());
                    }
                }
            }
            Err(e) => {
                eprintln!("ramps: {e}");
                return ExitCode::FAILURE;
            }
        }
    }

    let drop_ok = drop_rows.iter().filter(|r| r.variant.gating()).all(|r| r.misses == 0 && r.bound <= 0.01);
    let ramp_ok = !ramp_rows.is_empty() && ramp_rows.iter().filter(|r| r.1.gating()).all(|r| r.3 <= 1e-3);
    let s2_ok = drop_rows.iter().filter(|r| matches!(r.variant, Variant::S2a | Variant::S2b)).all(|r| r.misses == 0)
        && ramp_rows.iter().filter(|r| matches!(r.1, Variant::S2a | Variant::S2b)).all(|r| r.3 <= 1e-3);

    // The reaction chain the closed form's reaction_time stands for [P].
    let period = vigil_world::robot_body::sensors::CLIFF_PERIOD_S as f64;
    let chain = period * cfg.cliff_confirm as f64 + 1.0 / cfg.tick_hz as f64 + 400e-6;

    let mut md = String::new();
    md.push_str("# Care robot: the cliff stop under ToF noise\n\n");
    md.push_str(&format!("Generated by `vigil_cliff_noise` (crate vigil-world) as pre-registered in docs/results/CLIFF_NOISE_PREREG.txt (sha256 `{prereg_sha}`). N = {n} samples per case and variant; the trip {:.1} mm over the {:.1} mm floor range, confirmed by {} consecutive readings (vigil-safety CliffFilter); the floor's NIR reflectance {:.2}.\n\n", t.trip * 1000.0, t.floor * 1000.0, t.confirm, t.rho));
    md.push_str("## Drops (RobotBody, the real controller)\n\nA miss: no confirm before a caster or wheel is over the edge, or a stop that ends over it. Margins: the leading caster or wheel support point at rest to the edge (and less a 3 % braking allowance), and the bumper's front.\n\n");
    md.push_str("| case | variant | misses | 95 % upper bound | smallest margin (with allowance) | bumper | confirm reading: first / median / last (edge at) |\n|---|---|---|---|---|---|---|\n");
    for r in &drop_rows {
        md.push_str(&format!("| {} | {} | {} of {} | {:.1e} | {:.0} mm ({:.0} mm) | {:.0} mm | {} / {} / {} ({}) |\n", r.case, r.variant.name(), r.misses, r.n, r.bound, r.min_margin * 1000.0, r.min_margin_adj * 1000.0, r.min_bumper * 1000.0, r.slots.0, r.slots.1, r.slots.2, r.k_edge));
    }
    md.push_str("\n## Ramps (3D MuJoCo true ranges, replayed)\n\nA false stop: any confirm during the crossing.\n\n| crossing | variant | false stops | 95 % upper bound |\n|---|---|---|---|\n");
    for (label, v, stops, bound) in &ramp_rows {
        md.push_str(&format!("| {label} | {} | {stops} of {n} | {bound:.1e} |\n", v.name()));
    }
    md.push_str(&format!("\n## Verdict\n\n- Drops, gating variants (V0, V1, V2, S2a, S2b): {}.\n- Ramps, gating variants: {}.\n- The worst unit (S2): {}.\n- Outcome: {}.\n", if drop_ok { "pass" } else { "FAIL" }, if ramp_ok { "pass" } else { "FAIL" }, if s2_ok { "pass" } else { "FAIL (a finding)" }, if drop_ok && ramp_ok { "(a) the cliff patch lands as is" } else { "(b) a cliff-sensing design finding" }));
    md.push_str(&format!("\n## The reaction chain\n\n`RobotDesign::reaction_time` is {:.3} s, never derived. The product's chain: {:.0} ms per reading × {} readings to confirm + the controller's {:.0} ms tick + the drive's 0.4 ms speed loop = {:.0} ms from the drop's first reading. The slot runs measure the stop itself.\n", d.reaction_time, period * 1000.0, cfg.cliff_confirm, 1000.0 / cfg.tick_hz, chain * 1000.0));
    if let Some(p) = arg(&args, "--markdown") {
        if let Err(e) = std::fs::write(p, &md) {
            eprintln!("{p}: {e}");
            return ExitCode::FAILURE;
        }
    }
    if let Some(p) = arg(&args, "--json") {
        let j = serde_json::json!({
            "prereg_sha256": prereg_sha, "n": n, "trip_m": t.trip, "floor_m": t.floor, "confirm": t.confirm,
            "drops": drop_rows.iter().map(|r| serde_json::json!({"case": r.case, "variant": r.variant.name(), "misses": r.misses, "bound": r.bound,
                "min_margin_m": r.min_margin, "min_margin_allowance_m": r.min_margin_adj, "min_bumper_m": r.min_bumper, "k_edge": r.k_edge})).collect::<Vec<_>>(),
            "ramps": ramp_rows.iter().map(|(l, v, s, b)| serde_json::json!({"crossing": l, "variant": v.name(), "false_stops": s, "bound": b})).collect::<Vec<_>>(),
            "drops_pass": drop_ok, "ramps_pass": ramp_ok, "worst_unit_pass": s2_ok,
        });
        if let Err(e) = std::fs::write(p, serde_json::to_string_pretty(&j).unwrap() + "\n") {
            eprintln!("{p}: {e}");
            return ExitCode::FAILURE;
        }
    }
    print!("{md}");
    if drop_ok && ramp_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bound_and_the_draws_are_what_they_say() {
        assert!((cp_upper(0, 299) - 0.00997).abs() < 1e-4);
        assert!((cp_upper(0, 10_000) - (1.0 - 0.05f64.powf(1e-4))).abs() < 1e-7);
        let z: Vec<f64> = (0..20_000).map(|s| normals("test", s, 0, 0)[0]).collect();
        let mean = z.iter().sum::<f64>() / z.len() as f64;
        let var = z.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / z.len() as f64;
        assert!(mean.abs() < 0.03 && (var - 1.0).abs() < 0.05, "{mean} {var}");
        // t₃ scaled to the 90 % bound: about 10 % of its draws lie beyond ±1.645.
        let out = (0..20_000).filter(|&s| (Z90 / T3_P95 * t3(normals("t3", s, 0, 0))).abs() > Z90).count() as f64 / 20_000.0;
        assert!((out - 0.10).abs() < 0.015, "{out}");
    }
}
