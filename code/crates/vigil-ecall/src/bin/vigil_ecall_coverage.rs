//! Where in the wing does a pendant alarm get through?
//!
//! usage: vigil_ecall_coverage --full DIR --layout WING --out coverage.json [--md coverage.md]
//!        vigil_ecall_coverage --channel DIR [--cross DIR] --layout WING --out coverage.json [--md coverage.md]
//!        vigil_ecall_coverage --check      self-test on a synthetic two-receiver channel
//!
//! --full DIR scores the four door sets under DIR (link.rs CHANNEL_RUNS, as
//! tools/radio/solve_sets.sh writes them): each run held to WING (Manifest::check_layout),
//! every file to tools/radio/SHA256SUMS and the committed manifests (Channel::load_full),
//! and the worse of the four per cell [D]: both receiver polarisations and both
//! interior-door states, since the pendant's orientation and the en-suite door vary.
//! --channel DIR [--cross DIR] scores one run, or one door set's two polarisations.
//!
//! For every 2.5 cm point inside every apartment room, at three heights
//! (lying on the floor, in bed, standing), the received power at each RCU is
//! P_tx + PG(x) - body loss, from the full-wave channel maps of
//! tools/radio/fdtd869.py. An alarm is delivered when any listening receiver
//! decodes one of the pendant's first 6 attempts (link.rs). Two network
//! designs are compared: each apartment's own RCU only, and every RCU of the
//! site listening for every pendant.
//!
//! Frequency (ledger N-08): a receiver hears a pendant only while their carriers
//! fit its filter (link::attempt_success_at). The 200 000 unit pairs of the World's
//! draw (units::draw_units) are scored uncalibrated and calibrated at year 1 and
//! year 10 (units::calibrated_pair, the product's dock and tracking loop), and
//! every point's delivery is reported over those pairs too (`...WithFrequency`).
//! The power-only fields keep their meaning: delivered when the pair is inside the filter.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use vigil_ecall::calibration::{
    ppm_hz, DEMMAFC0_LSB_HZ, DEMMAFC0_NOISE_LSB, DISCIPLINE_RESIDUAL_PPM, DOCK_FRAMES, FACTORY_ACCURACY_PPM, FRACT_STEP_HZ,
    MAX_STEP_PER_ACK, MAX_TOTAL_STEPS, PAIRING_RX_BW_HZ, TRACK_ALPHA, TRACK_HOLDOFF_S, TRACK_MIN_FRAMES, TRACK_THRESHOLD_HZ,
};
use vigil_ecall::link::{delivery_probability, delivery_probability_at, Channel, FullSet, Manifest, CHANNEL_SUMS};
use vigil_ecall::radio_inputs::{InteriorDoors, Polarisation};
use vigil_ecall::pendant::BURST_ATTEMPTS;
use vigil_ecall::radio::{inside_filter, offset_limit_hz, TxPower, MAX_FREQUENCY_ERROR_HZ, SENSITIVITY_DBM};
use vigil_ecall::units::{ageing_limit_rate_ppm_per_year, calibrated_pair, calibration_rng, draw_units, UnitTerms, YEAR_S};

/// The World's draw, re-run: pairs 0..PAIRS.
const PAIRS: u64 = 200_000;
/// Days of check-ins each calibrated pair is tracked before the year it is scored at:
/// long enough for the loop to correct ageing at least once (year 1: 50 Hz in 14 days of
/// the fastest ageing; year 10: in 53 days) [D].
const TRACK_DAYS: [(f64, f64); 2] = [(1.0, 30.0), (10.0, 60.0)];
/// Days without acknowledgements, and of the receiver without its reference, reported.
const DAYS: [f64; 8] = [1.0, 7.0, 14.0, 30.0, 60.0, 90.0, 180.0, 365.0];
/// The other receivers of the site (for the site network's frequency check) are drawn from
/// a stream of their own per pair [D].
const SITE_SEED: u64 = 0x5173_0008;
const RECEIVERS: usize = 8;

fn arg(name: &str) -> Option<String> {
    let mut it = std::env::args();
    while let Some(a) = it.next() {
        if a == name {
            return it.next();
        }
    }
    None
}

/// An argument as the provenance records it: a path keeps only its last component.
/// What a result depends on is each input's content (its sha256, recorded beside it),
/// not where the tool was built or run, so the record is the same wherever it is
/// regenerated and names no directory of the machine that ran it.
fn recorded(a: &str) -> String {
    if a.contains('/') {
        Path::new(a).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| a.to_string())
    } else {
        a.to_string()
    }
}

/// The command line as the provenance records it (`recorded` on every word).
fn recorded_command(args: impl Iterator<Item = String>) -> String {
    args.map(|a| recorded(&a)).collect::<Vec<_>>().join(" ")
}

fn inside(poly: &[[f64; 2]], x: f64, y: f64) -> bool {
    let mut c = false;
    let n = poly.len();
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = (poly[i][0], poly[i][1]);
        let (xj, yj) = (poly[j][0], poly[j][1]);
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            c = !c;
        }
        j = i;
    }
    c
}

/// (points where `b`'s path to the point's own receiver is lower than `a`'s, points both
/// have), over every height.
fn lower_count(a: &Channel, b: &Channel, pts: &[Point]) -> (usize, usize) {
    let (mut lower, mut n) = (0usize, 0usize);
    for h in 0..a.manifest.heights_m.len() {
        for p in pts {
            let own = |c: &Channel| c.maps.iter().find(|m| m.apartment == p.apt).and_then(|m| m.pg_db(h, p.x, p.y));
            if let (Some(v), Some(x)) = (own(a), own(b)) {
                n += 1;
                lower += usize::from(x < v);
            }
        }
    }
    (lower, n)
}

fn percentile(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if v.is_empty() {
        return f64::NAN;
    }
    v[((p / 100.0) * (v.len() - 1) as f64).round() as usize]
}

fn sha256_hex(path: &Path) -> String {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect()
}

struct Point {
    apt: String,
    room: String,
    x: f64,
    y: f64,
}

fn points(layout: &Value, dx: f64) -> Vec<Point> {
    let mut out = Vec::new();
    for r in layout["rooms"].as_array().unwrap() {
        let id = r["id"].as_str().unwrap();
        let Some((apt, _)) = id.split_once('/') else { continue };
        let poly: Vec<[f64; 2]> = r["polygon"].as_array().unwrap().iter().map(|p| [p[0].as_f64().unwrap(), p[1].as_f64().unwrap()]).collect();
        let (x0, x1) = poly.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p[0]), b.max(p[0])));
        let (y0, y1) = poly.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p[1]), b.max(p[1])));
        let mut y = y0 + dx / 2.0;
        while y < y1 {
            let mut x = x0 + dx / 2.0;
            while x < x1 {
                // Keep 10 cm off the walls: a pendant is worn, not embedded in plaster.
                if inside(&poly, x, y) && inside(&poly, x - 0.1, y) && inside(&poly, x + 0.1, y) && inside(&poly, x, y - 0.1) && inside(&poly, x, y + 0.1) {
                    out.push(Point { apt: apt.to_string(), room: id.to_string(), x, y });
                }
                x += dx;
            }
            y += dx;
        }
    }
    out
}

/// One pair of the draw, scored.
struct PairScore {
    uncal_offset_hz: [f64; 2],
    uncal_tx_hz: [[f64; 2]; 2],
    cal: [vigil_ecall::units::CalibratedPair; 2],
    pendant_rate_ppm_y: [f64; 2],
    receiver_rate_ppm_y: [f64; 2],
    /// For each apartment a the pendant lives in (its own receiver is the pair's), which of
    /// the site's 8 receivers it fits: uncalibrated (year 1), calibrated year 1, year 10.
    site_inside: [[u8; RECEIVERS]; 3],
}

fn score_pair(seed: u64) -> PairScore {
    use rand::{Rng, SeedableRng};
    let (_, u) = draw_units(seed);
    let mut rng = calibration_rng(seed);
    let cal = TRACK_DAYS.map(|(y, d)| calibrated_pair(&u, y, d, &mut rng));
    let years = TRACK_DAYS.map(|(y, _)| y);
    let mut site = rand_chacha::ChaCha8Rng::seed_from_u64(seed ^ SITE_SEED);
    let others: Vec<(UnitTerms, f64)> =
        (0..RECEIVERS).map(|_| (UnitTerms::draw(&mut site), site.gen_range(-DISCIPLINE_RESIDUAL_PPM..=DISCIPLINE_RESIDUAL_PPM))).collect();
    let mut site_inside = [[0u8; RECEIVERS]; 3];
    for a in 0..RECEIVERS {
        for (k, (other, eps)) in others.iter().enumerate() {
            let (uncal_k, cal_k): (f64, [f64; 2]) = if k == a {
                (u.receiver.error_ppm(1.0), [cal[0].receiver_tx_error_hz, cal[1].receiver_tx_error_hz])
            } else {
                (other.error_ppm(1.0), [ppm_hz(eps + other.drift_ppm()); 2])
            };
            let bit = 1u8 << k;
            if inside_filter(ppm_hz(u.pendant.error_ppm(1.0) - uncal_k)) {
                site_inside[0][a] |= bit;
            }
            for i in 0..2 {
                if inside_filter(cal[i].pendant_tx_error_hz - cal_k[i]) {
                    site_inside[1 + i][a] |= bit;
                }
            }
        }
    }
    PairScore {
        uncal_offset_hz: years.map(|y| u.uncalibrated_offset_hz(y)),
        uncal_tx_hz: years.map(|y| [ppm_hz(u.pendant.error_ppm(y)), ppm_hz(u.receiver.error_ppm(y))]),
        cal,
        pendant_rate_ppm_y: years.map(|y| u.pendant.ageing_rate_ppm_per_year(y)),
        receiver_rate_ppm_y: years.map(|y| u.receiver.ageing_rate_ppm_per_year(y)),
        site_inside,
    }
}

/// The 200 000 pairs, on 8 threads.
fn score_pairs() -> Vec<PairScore> {
    let threads = 8u64;
    std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads).map(|t| s.spawn(move || (t * PAIRS / threads..(t + 1) * PAIRS / threads).map(score_pair).collect::<Vec<_>>())).collect();
        hs.into_iter().flat_map(|h| h.join().expect("a scoring thread")).collect()
    })
}

fn share(v: impl Iterator<Item = bool>) -> f64 {
    let (n, k) = v.fold((0usize, 0usize), |(n, k), b| (n + 1, k + b as usize));
    k as f64 / n.max(1) as f64
}

fn dist(mut v: Vec<f64>) -> Value {
    v.sort_by(|a, b| a.total_cmp(b));
    let at = |p: f64| v[((p * (v.len() - 1) as f64).round()) as usize];
    json!({"max": v[v.len() - 1], "p999": at(0.999), "p99": at(0.99), "p50": at(0.5)})
}

/// The draw's frequency report: shares inside the filter, the residual, ETSI, and the
/// failure modes (acknowledgements missed for days; the receiver without its reference).
fn frequency_report(pairs: &[PairScore]) -> Value {
    let limit = offset_limit_hz();
    let pair_drift_max_hz = ppm_hz(2.0 * vigil_hw::radio::budget(&vigil_hw::radio::PHY, &vigil_hw::radio::TCXO).calibrated_ppm);
    let mut years = Vec::new();
    for (i, (y, track)) in TRACK_DAYS.iter().enumerate() {
        let worst_residual = pairs.iter().map(|p| p.cal[i].residual_hz.abs()).fold(0.0, f64::max);
        let rate_max_hz_day = ppm_hz(ageing_limit_rate_ppm_per_year(*y)) / 365.25;
        let missed: Vec<Value> = DAYS
            .iter()
            .map(|&d| {
                let inside = share(pairs.iter().map(|p| inside_filter(p.cal[i].offset_hz + ppm_hz(p.pendant_rate_ppm_y[i] * d / 365.25))));
                json!({"days": d, "pairsInsideFilter": inside})
            })
            .collect();
        let holdover: Vec<Value> = DAYS
            .iter()
            .map(|&d| {
                let shift = |p: &PairScore| ppm_hz(p.receiver_rate_ppm_y[i] * d / 365.25);
                json!({
                    "days": d,
                    "receiversWithinEtsi": share(pairs.iter().map(|p| (p.cal[i].receiver_tx_error_hz + shift(p)).abs() <= MAX_FREQUENCY_ERROR_HZ)),
                    "pendantsWithinEtsi": share(pairs.iter().map(|p| (p.cal[i].pendant_tx_error_hz + shift(p)).abs() <= MAX_FREQUENCY_ERROR_HZ)),
                    // To follow the receiver the pendant moves as far: its total must stay within ±456 steps.
                    "pendantsWithinTheirTotalClamp": share(pairs.iter().map(|p| {
                        (p.cal[i].pendant_steps as f64 + shift(p) / FRACT_STEP_HZ).abs() <= MAX_TOTAL_STEPS as f64
                    })),
                })
            })
            .collect();
        // The worst case, from the bounds: the two units' temperature, load and supply terms at
        // opposite limits, the loop's largest residual in the draw, the fastest ageing at this age.
        let missed_days_worst = (limit - pair_drift_max_hz - worst_residual) / rate_max_hz_day;
        let receiver_worst_hz = ppm_hz(vigil_hw::radio::budget(&vigil_hw::radio::PHY, &vigil_hw::radio::TCXO).calibrated_ppm + DISCIPLINE_RESIDUAL_PPM);
        let pendant_worst_hz = receiver_worst_hz + pair_drift_max_hz / 2.0 + worst_residual;
        years.push(json!({
            "years": y,
            "trackedDays": track,
            "pairsInsideFilterUncalibrated": share(pairs.iter().map(|p| inside_filter(p.uncal_offset_hz[i]))),
            "pairsInsideFilterCalibrated": share(pairs.iter().map(|p| inside_filter(p.cal[i].offset_hz))),
            "pairsInsideFilterEveryCheckInOfTheLastDay": share(pairs.iter().map(|p| p.cal[i].worst_last_day_hz <= limit)),
            "pairsWithACheckInUnheard": share(pairs.iter().map(|p| p.cal[i].unheard > 0)),
            "residualAbsHz": dist(pairs.iter().map(|p| p.cal[i].residual_hz.abs()).collect()),
            "offsetAbsHz": dist(pairs.iter().map(|p| p.cal[i].offset_hz.abs()).collect()),
            "uncalibratedOffsetAbsHz": dist(pairs.iter().map(|p| p.uncal_offset_hz[i].abs()).collect()),
            "receiverResidualAbsPpm": dist(pairs.iter().map(|p| p.cal[i].receiver_residual_ppm.abs()).collect()),
            "correctionsPerPair": dist(pairs.iter().map(|p| p.cal[i].corrections as f64).collect()),
            "dockRoundsMax": pairs.iter().map(|p| p.cal[i].dock_rounds).max(),
            "txErrorWithinEtsi": {
                "pendantUncalibrated": share(pairs.iter().map(|p| p.uncal_tx_hz[i][0].abs() <= MAX_FREQUENCY_ERROR_HZ)),
                "receiverUncalibrated": share(pairs.iter().map(|p| p.uncal_tx_hz[i][1].abs() <= MAX_FREQUENCY_ERROR_HZ)),
                "pendantCalibrated": share(pairs.iter().map(|p| p.cal[i].pendant_tx_error_hz.abs() <= MAX_FREQUENCY_ERROR_HZ)),
                "receiverCalibrated": share(pairs.iter().map(|p| p.cal[i].receiver_tx_error_hz.abs() <= MAX_FREQUENCY_ERROR_HZ)),
            },
            "txErrorAbsHz": {
                "pendantUncalibrated": dist(pairs.iter().map(|p| p.uncal_tx_hz[i][0].abs()).collect()),
                "receiverUncalibrated": dist(pairs.iter().map(|p| p.uncal_tx_hz[i][1].abs()).collect()),
                "pendantCalibrated": dist(pairs.iter().map(|p| p.cal[i].pendant_tx_error_hz.abs()).collect()),
                "receiverCalibrated": dist(pairs.iter().map(|p| p.cal[i].receiver_tx_error_hz.abs()).collect()),
            },
            "ackLoss": {
                "note": "the pendant keeps its last correction and ages from there; the receiver stays disciplined",
                "byDays": missed,
                "worstCaseDaysInsideFilter": missed_days_worst,
            },
            "receiverHoldover": {
                "note": "the receiver keeps its last correction and ages from there; the pendants follow it through their tracking, so the pairs stay inside the filter while each pendant's total stays within its clamp",
                "byDays": holdover,
                "worstCaseDaysWithinEtsiReceiver": (MAX_FREQUENCY_ERROR_HZ - receiver_worst_hz) / rate_max_hz_day,
                "worstCaseDaysWithinEtsiPendant": (MAX_FREQUENCY_ERROR_HZ - pendant_worst_hz) / rate_max_hz_day,
            },
            "fastestAgeingHzPerDay": rate_max_hz_day,
        }));
    }
    json!({
        "pairs": pairs.len(),
        "draw": "vigil_ecall::units::draw_units(0..200000): the World's draw (ChaCha8, seed + 20), each vigil_hw::radio::terms(&TCXO) term uniform within its limit",
        "filterHz": limit,
        "etsiMaxFrequencyErrorHz": MAX_FREQUENCY_ERROR_HZ,
        "assumptions": {
            "factoryAccuracyPpm": FACTORY_ACCURACY_PPM,
            "dockFrames": DOCK_FRAMES,
            "dockRxBwHz": PAIRING_RX_BW_HZ,
            "demmafc0LsbHz": DEMMAFC0_LSB_HZ,
            "demmafc0NoiseLsb": DEMMAFC0_NOISE_LSB,
            "trackAlpha": TRACK_ALPHA,
            "trackMinFrames": TRACK_MIN_FRAMES,
            "trackThresholdHz": TRACK_THRESHOLD_HZ,
            "trackHoldoffS": TRACK_HOLDOFF_S,
            "maxStepPerAck": MAX_STEP_PER_ACK,
            "maxTotalSteps": MAX_TOTAL_STEPS,
            "fractStepHz": FRACT_STEP_HZ,
            "receiverResidualPpm": DISCIPLINE_RESIDUAL_PPM,
            "checkInS": 600.0,
            "yearS": YEAR_S,
            "note": "[D] values: calibration.rs; the loop sees the static terms, the temperature, load and supply terms stay whole in what the filter sees (units.rs)",
        },
        "byYear": years,
    })
}

fn main() {
    if std::env::args().any(|a| a == "--check") {
        // Two receivers, one 6 dB below sensitivity and one comfortable: only the site network delivers.
        let weak = delivery_probability(&[SENSITIVITY_DBM - 6.0], BURST_ATTEMPTS);
        let site = delivery_probability(&[SENSITIVITY_DBM - 6.0, SENSITIVITY_DBM + 10.0], BURST_ATTEMPTS);
        // The frequency check: a comfortable receiver 2 ppm off hears nothing.
        let off = delivery_probability_at(&[(SENSITIVITY_DBM + 40.0, ppm_hz(2.0))], BURST_ATTEMPTS);
        let on = delivery_probability_at(&[(SENSITIVITY_DBM + 40.0, ppm_hz(0.5))], BURST_ATTEMPTS);
        let poly = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let ok = weak < 0.01 && site > 0.9999 && off == 0.0 && on > 0.9999 && inside(&poly, 0.5, 0.5) && !inside(&poly, 1.5, 0.5);
        println!("check: {}", if ok { "OK" } else { "FAIL" });
        std::process::exit(if ok { 0 } else { 1 });
    }
    let layout_path = arg("--layout").expect("--layout FILE");
    let out = arg("--out").expect("--out FILE");
    // The layout must be the one the maps were solved on (each run's manifest records it).
    let layout_bytes = std::fs::read(&layout_path).unwrap_or_else(|e| panic!("{layout_path}: {e}"));
    let rec: Value = serde_json::from_slice(&vigil_contract::fixtures::read_json_bytes(Path::new(&layout_path)).unwrap_or_else(|e| panic!("{e}"))).unwrap();
    let pairs = score_pairs();
    // Over the draw: the share of pairs whose own receiver fits, and per (apartment, receivers
    // with the power) the share where at least one of them fits, for each calibration case.
    let own_share: [f64; 3] = std::array::from_fn(|c| share(pairs.iter().map(|p| p.site_inside[c][0] & 1 != 0)));
    let mut site_share: BTreeMap<(usize, usize, u8), f64> = BTreeMap::new();
    let full_dir = arg("--full");
    let cross_dir = arg("--cross");
    let (mut ch, pts, cross_lower, closed_lower, inputs, polarisation);
    if let Some(base) = &full_dir {
        // The four door sets (link.rs CHANNEL_RUNS), each run held to the layout, then every
        // file to this checkout's SHA256SUMS and committed manifests (Channel::load_full).
        let full = FullSet::under(Path::new(base));
        let sets = Channel::load_full(&full, |f| {
            for r in &f.runs {
                let p = r.dir.join("manifest.json");
                let m: Manifest = serde_json::from_slice(&std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?)
                    .map_err(|e| format!("{}: {e}", p.display()))?;
                m.check_layout(&layout_bytes).map_err(|e| format!("{layout_path}: {e} ({}/manifest.json)", r.run.dir))?;
            }
            Ok(())
        })
        .unwrap_or_else(|e| {
            eprintln!("vigil_ecall_coverage: {e}");
            std::process::exit(1)
        });
        pts = points(&rec["layout"], sets.open.manifest.dx_m);
        let run = |doors, pol| Channel::load(&full.run(doors, pol).dir).unwrap_or_else(|e| panic!("{e}"));
        let mut cross = (0usize, 0usize);
        for doors in [InteriorDoors::Open, InteriorDoors::Closed] {
            let (l, n) = lower_count(&run(doors, Polarisation::Vertical), &run(doors, Polarisation::CrossPolar), &pts);
            cross = (cross.0 + l, cross.1 + n);
        }
        cross_lower = Some(cross.0 as f64 / cross.1.max(1) as f64);
        let (l, n) = lower_count(&sets.open, &sets.closed, &pts);
        closed_lower = Some(l as f64 / n.max(1) as f64);
        ch = sets.per_cell_worse().unwrap_or_else(|e| panic!("{e}"));
        let runs: Vec<Value> = full
            .runs
            .iter()
            .map(|r| json!({"set": r.run.dir, "interiorDoors": r.run.doors.as_str(), "manifest": r.run.committed, "sha256": sha256_hex(&r.committed)}))
            .collect();
        inputs = json!({
            "fullSet": {"sums": CHANNEL_SUMS, "sumsSha256": sha256_hex(&full.sums), "runs": runs},
            "layout": {"path": recorded(&layout_path), "sha256": sha256_hex(Path::new(&layout_path))},
        });
        polarisation = "the worse of the receiver's vertical and cross-polar (0.707, 0.707, 0) dipole, and of the interior doors open and closed, per cell";
    } else {
        let channel_dir = arg("--channel").expect("--channel DIR (or --full DIR)");
        ch = Channel::load(Path::new(&channel_dir)).unwrap_or_else(|e| panic!("{e}"));
        let mut manifests = vec![(channel_dir.clone(), ch.manifest.clone())];
        if let Some(d) = &cross_dir {
            let p = Path::new(d).join("manifest.json");
            let m: Manifest = serde_json::from_slice(&std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display())))
                .unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            manifests.push((d.clone(), m));
        }
        for (dir, m) in &manifests {
            if let Err(e) = m.check_layout(&layout_bytes) {
                eprintln!("vigil_ecall_coverage: {layout_path}: {e} ({dir}/manifest.json)");
                std::process::exit(1);
            }
        }
        pts = points(&rec["layout"], ch.manifest.dx_m);
        // The receiver's cross-polar maps (fdtd869.py --source-axis): the worse of the two per cell.
        cross_lower = cross_dir.as_ref().map(|dir| {
            let cross = Channel::load(Path::new(dir)).unwrap_or_else(|e| panic!("{e}"));
            let (l, n) = lower_count(&ch, &cross, &pts);
            ch.worse_of(&cross).unwrap_or_else(|e| panic!("{e}"));
            l as f64 / n.max(1) as f64
        });
        closed_lower = None;
        inputs = json!({
            "channelManifest": {"path": format!("{}/manifest.json", recorded(&channel_dir)), "sha256": sha256_hex(&Path::new(&channel_dir).join("manifest.json"))},
            "crossPolarManifest": cross_dir.as_ref().map(|d| json!({"path": format!("{}/manifest.json", recorded(d)), "sha256": sha256_hex(&Path::new(d).join("manifest.json"))})),
            "layout": {"path": recorded(&layout_path), "sha256": sha256_hex(Path::new(&layout_path))},
        });
        polarisation = if cross_dir.is_some() { "the worse of the receiver's vertical and cross-polar (0.707, 0.707, 0) dipole, per cell" } else { "the receiver's vertical dipole" };
    }
    let powers = [TxPower::Dbm10, TxPower::Dbm14];
    let body = [0.0, 5.0, 10.0];
    assert_eq!(ch.maps.len(), RECEIVERS, "one receiver per apartment");
    let apt_index: Vec<usize> = pts.iter().map(|p| ch.maps.iter().position(|m| m.apartment == p.apt).expect("a receiver per apartment")).collect();
    let mut scenarios = Vec::new();
    for (h, height) in ch.manifest.heights_m.iter().enumerate() {
        // Path gains per point: own receiver and all receivers.
        let mut own_pg = Vec::with_capacity(pts.len());
        let mut all_pg: Vec<Vec<f64>> = Vec::with_capacity(pts.len());
        for p in &pts {
            let mut all = Vec::with_capacity(ch.maps.len());
            let mut own = f64::NEG_INFINITY;
            for m in &ch.maps {
                let g = m.pg_db(h, p.x, p.y).unwrap_or(f64::NEG_INFINITY);
                if m.apartment == p.apt {
                    own = g;
                }
                all.push(g);
            }
            own_pg.push(own);
            all_pg.push(all);
        }
        for &pw in &powers {
            for &bl in &body {
                let mut covered_own = 0usize;
                let mut covered_site = 0usize;
                let mut own_rx: Vec<f64> = Vec::with_capacity(pts.len());
                let mut best_rx: Vec<f64> = Vec::with_capacity(pts.len());
                let mut worst: Vec<(f64, usize)> = Vec::new();
                // Over the draw's pairs, for uncalibrated, calibrated year 1 and year 10.
                let mut own_freq = [0.0f64; 3];
                let mut site_freq = [0.0f64; 3];
                for (i, _p) in pts.iter().enumerate() {
                    let o = pw.dbm() + own_pg[i] - bl;
                    let all: Vec<f64> = all_pg[i].iter().map(|g| pw.dbm() + g - bl).collect();
                    let best = all.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                    own_rx.push(o);
                    best_rx.push(best);
                    // The frequency check: a pair inside the filter is the power-only case, one
                    // outside is never heard (delivery_probability_at), so over the pairs the
                    // point is delivered by the share whose own receiver fits.
                    if delivery_probability_at(&[(o, 0.0)], BURST_ATTEMPTS) >= 0.999 {
                        covered_own += 1;
                        for c in 0..3 {
                            own_freq[c] += own_share[c];
                        }
                    }
                    if delivery_probability(&all, BURST_ATTEMPTS) >= 0.999 {
                        covered_site += 1;
                    } else {
                        worst.push((best, i));
                    }
                    // The site network with frequency: the receivers that alone deliver here, and
                    // the share of pairs that fit at least one of them [D: a point that only the
                    // receivers together deliver counts as not delivered].
                    let mask = all.iter().enumerate().filter(|(_, &rx)| delivery_probability(&[rx], BURST_ATTEMPTS) >= 0.999).fold(0u8, |m, (k, _)| m | 1 << k);
                    for c in 0..3 {
                        site_freq[c] += *site_share
                            .entry((c, apt_index[i], mask))
                            .or_insert_with(|| share(pairs.iter().map(|p| p.site_inside[c][apt_index[i]] & mask != 0)));
                    }
                }
                worst.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                let n = pts.len() as f64;
                let by_case = |v: [f64; 3]| json!({"uncalibrated": v[0] / n, "calibratedYear1": v[1] / n, "calibratedYear10": v[2] / n});
                scenarios.push(json!({
                    "heightM": height,
                    "txDbm": pw.dbm(),
                    "bodyLossDb": bl,
                    "points": pts.len(),
                    "deliveredOwnRcuFraction": covered_own as f64 / n,
                    "deliveredSiteNetworkFraction": covered_site as f64 / n,
                    "deliveredOwnRcuWithFrequency": by_case(own_freq),
                    "deliveredSiteNetworkWithFrequency": by_case(site_freq),
                    "ownRcuRxDbm": {"p1": percentile(&mut own_rx.clone(), 1.0), "p5": percentile(&mut own_rx.clone(), 5.0), "p50": percentile(&mut own_rx, 50.0)},
                    "bestRcuRxDbm": {"p1": percentile(&mut best_rx.clone(), 1.0), "p5": percentile(&mut best_rx.clone(), 5.0), "p50": percentile(&mut best_rx, 50.0)},
                    "undeliveredSiteNetwork": worst.iter().take(5).map(|(rx, i)| json!({"room": pts[*i].room, "x": pts[*i].x, "y": pts[*i].y, "bestRxDbm": rx})).collect::<Vec<_>>(),
                }));
            }
        }
    }
    let report = json!({
        "tool": "vigil_ecall_coverage",
        "command": recorded_command(std::env::args()),
        "inputs": inputs,
        "polarisation": polarisation,
        "crossPolarLowerFraction": cross_lower,
        "crossPolarLowerNote": "share of (point, height) pairs where the path to the point's own receiver is lower for the cross-polar dipole",
        "closedDoorsLowerFraction": closed_lower,
        "closedDoorsLowerNote": "with the four door sets: share of (point, height) pairs where the path to the point's own receiver (the worse polarisation) is lower with the interior doors closed than open",
        "receivers": ch.maps.iter().map(|m| json!({"apartment": m.apartment, "positionM": m.position_m, "convergenceMedianDb": m.convergence_db, "sha256": m.sha256})).collect::<Vec<_>>(),
        "sensitivityDbm": SENSITIVITY_DBM,
        "attempts": BURST_ATTEMPTS,
        "criterion": "delivery probability within the first 6 attempts >= 0.999",
        "bodyLossNote": "body-worn antenna loss is a swept parameter [D]; it is not yet computed full-wave",
        "frequencyNote": "deliveredOwnRcuFraction and deliveredSiteNetworkFraction assume the pair inside the receive filter; the ...WithFrequency fields average over the draw's pairs (frequency)",
        "frequency": frequency_report(&pairs),
        "scenarios": scenarios,
    });
    if let Some(dir) = Path::new(&out).parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(&out, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    if let Some(md) = arg("--md") {
        let mut m = String::from("# E-Call reachability over the wing\n\nGenerated by `vigil_ecall_coverage` from the full-wave channel maps (`tools/radio/fdtd869.py`, ITU-R P.2040-4 walls, 869.225 MHz) and the layout. Do not edit by hand.\n\n");
        m.push_str(&format!(
            "Criterion: {}. Receivers: {} (one per apartment, at the room node's ceiling mount). Points: every 2.5 cm of every apartment room, 10 cm off the walls. Receiver polarisation: {}.\n\n",
            report["criterion"].as_str().unwrap(),
            ch.maps.len(),
            report["polarisation"].as_str().unwrap()
        ));
        if let Some(f) = cross_lower {
            m.push_str(&format!(
                "The cross-polar path to a point's own receiver is the lower one at {:.1} % of the scored (point, height) pairs; the table uses the lower one everywhere.\n\n",
                100.0 * f
            ));
        }
        if let Some(f) = closed_lower {
            m.push_str(&format!(
                "With the interior doors (each apartment's en-suite door) closed the path to a point's own receiver is lower than with them open at {:.1} % of the scored (point, height) pairs; the table uses the lower of the two door states everywhere.\n\n",
                100.0 * f
            ));
        }
        m.push_str("| height | TX | body loss | delivered, own RCU only | delivered, any RCU on the site network | own RCU RX p1 (dBm) | best RCU RX p1 (dBm) |\n|---|---|---|---|---|---|---|\n");
        for s in report["scenarios"].as_array().unwrap() {
            m.push_str(&format!(
                "| {:.2} m | {:+.0} dBm | {:.0} dB | {:.2} % | {:.2} % | {:.1} | {:.1} |\n",
                s["heightM"].as_f64().unwrap(),
                s["txDbm"].as_f64().unwrap(),
                s["bodyLossDb"].as_f64().unwrap(),
                100.0 * s["deliveredOwnRcuFraction"].as_f64().unwrap(),
                100.0 * s["deliveredSiteNetworkFraction"].as_f64().unwrap(),
                s["ownRcuRxDbm"]["p1"].as_f64().unwrap(),
                s["bestRcuRxDbm"]["p1"].as_f64().unwrap(),
            ));
        }
        m.push_str(&format!(
            "\nSensitivity {} dBm (CC1312R narrowband, BER 1e-2). Body-worn antenna loss is a swept parameter; it is not yet computed full-wave. Heights: 0.15 m lying on the floor, 0.6 m in bed or seated, 1.2 m standing.\n",
            SENSITIVITY_DBM
        ));
        // The frequency check (ledger N-08).
        let f = &report["frequency"];
        let pc = |v: &Value| format!("{:.2} %", 100.0 * v.as_f64().unwrap());
        let hz = |v: &Value| format!("{:.0}", v.as_f64().unwrap());
        m.push_str(&format!(
            "\n## Frequency: pendant and receiver carriers\n\nThe table above assumes the pair's carriers fit the receive filter (|Δf| ≤ {:.0} Hz, TI SWRA682 eq. 2). {} pairs of the World's unit draw (each Epson TG2016SMN term uniform within its datasheet limit), scored without and with the per-unit calibration (`vigil_ecall::calibration`: factory record, dock with the wide filter, tracking in the acknowledgements, the receiver disciplined to the RCU's clock). EN 300 220-3-1 §4.2.6.2 allows ±{:.0} Hz per transmitter.\n\n",
            f["filterHz"].as_f64().unwrap(),
            f["pairs"],
            f["etsiMaxFrequencyErrorHz"].as_f64().unwrap()
        ));
        m.push_str("| age | pairs inside the filter, uncalibrated | calibrated | every check-in of the last day | residual \\|Hz\\| p50 / p99.9 / max | pendants within ETSI, uncal. / cal. | receivers within ETSI, uncal. / cal. |\n|---|---|---|---|---|---|---|\n");
        for y in f["byYear"].as_array().unwrap() {
            let r = &y["residualAbsHz"];
            let e = &y["txErrorWithinEtsi"];
            m.push_str(&format!(
                "| {} y | {} | {} | {} | {} / {} / {} | {} / {} | {} / {} |\n",
                y["years"],
                pc(&y["pairsInsideFilterUncalibrated"]),
                pc(&y["pairsInsideFilterCalibrated"]),
                pc(&y["pairsInsideFilterEveryCheckInOfTheLastDay"]),
                hz(&r["p50"]),
                hz(&r["p999"]),
                hz(&r["max"]),
                pc(&e["pendantUncalibrated"]),
                pc(&e["pendantCalibrated"]),
                pc(&e["receiverUncalibrated"]),
                pc(&e["receiverCalibrated"]),
            ));
        }
        m.push_str("\n| age | acks missed: days the worst pair stays inside | pairs inside after 30 / 90 / 365 days | receiver without its reference: days within ETSI, worst receiver / pendant |\n|---|---|---|---|\n");
        for y in f["byYear"].as_array().unwrap() {
            let by = y["ackLoss"]["byDays"].as_array().unwrap();
            let at = |d: f64| by.iter().find(|x| x["days"].as_f64() == Some(d)).map(|x| pc(&x["pairsInsideFilter"])).unwrap_or_default();
            m.push_str(&format!(
                "| {} y | {:.1} | {} / {} / {} | {:.0} / {:.0} |\n",
                y["years"],
                y["ackLoss"]["worstCaseDaysInsideFilter"].as_f64().unwrap(),
                at(30.0),
                at(90.0),
                at(365.0),
                y["receiverHoldover"]["worstCaseDaysWithinEtsiReceiver"].as_f64().unwrap(),
                y["receiverHoldover"]["worstCaseDaysWithinEtsiPendant"].as_f64().unwrap(),
            ));
        }
        m.push_str("\nDelivered over the draw (the frequency check on every point, +10 dBm, 10 dB body loss):\n\n| height | own RCU: uncalibrated / calibrated y1 / y10 | site network: uncalibrated / calibrated y1 / y10 |\n|---|---|---|\n");
        for s in report["scenarios"].as_array().unwrap().iter().filter(|s| s["txDbm"].as_f64() == Some(10.0) && s["bodyLossDb"].as_f64() == Some(10.0)) {
            let (o, w) = (&s["deliveredOwnRcuWithFrequency"], &s["deliveredSiteNetworkWithFrequency"]);
            m.push_str(&format!(
                "| {:.2} m | {} / {} / {} | {} / {} / {} |\n",
                s["heightM"].as_f64().unwrap(),
                pc(&o["uncalibrated"]),
                pc(&o["calibratedYear1"]),
                pc(&o["calibratedYear10"]),
                pc(&w["uncalibrated"]),
                pc(&w["calibratedYear1"]),
                pc(&w["calibratedYear10"]),
            ));
        }
        m.push_str("\nNothing here has run on a radio: the readout's register, sign and noise, the wide filter and the modem clock's source are bench items (docs/devices/ECALL.md).\n");
        std::fs::write(&md, m).unwrap();
    }
    println!("wrote {out}: {} points × {} heights", pts.len(), ch.manifest.heights_m.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_provenance_names_no_directory_of_the_machine_that_ran_it() {
        let args = ["/srv/someone/build/release/vigil_ecall_coverage", "--channel", "../../out/radio", "--cross", "out/radio-h/", "--layout", "/tmp/x/wing_night-e0d0911.json", "--out", "docs/devices/ecall_coverage.json", "--md", "docs/devices/ecall_coverage.md"];
        assert_eq!(
            recorded_command(args.iter().map(|a| a.to_string())),
            "vigil_ecall_coverage --channel radio --cross radio-h --layout wing_night-e0d0911.json --out ecall_coverage.json --md ecall_coverage.md"
        );
        assert_eq!(recorded("radio"), "radio");
        assert_eq!(recorded("--channel"), "--channel");
    }
}
