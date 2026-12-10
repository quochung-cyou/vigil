//! The product's 2-D LiDAR SLAM on a CARMEN log: gate T1 of the onboarding-map
//! evaluation (docs/results/recon_eval_preregistration.md, sections 3 and 4).
//!
//! Usage:
//!   vigil_slam_log run    --log LOG.clf --out DIR [--name NAME] [--half-extent-m 100]
//!   vigil_slam_log export --log LOG.clf --out FILE.jsonl
//!
//! `run` feeds every laser message of the log, in log order, to
//! `vigil_mapping::Slam::process(t, odometry pose, &LaserScan)` with
//! `SlamConfig::default()`, the map extent (`map_half_extent_m`) excepted, then
//! calls `finish()` and writes `Slam::trajectory()` as DIR/NAME.tum (TUM format:
//! `t x y z qx qy qz qw`, z = 0, the yaw as a quaternion about z) and DIR/NAME.json
//! (the config used, keyframes, loop closures, odometry fallbacks, runtime, the
//! log's counts and the de-skew mismatch below).
//!
//! `export` writes the same parsed messages as JSON lines, so the baselines'
//! converter (tools/recon/slam2d/carmen_to_rosbag2.py) and the scorer's odometry
//! (tools/recon/slam2d/relations.py) read the log through this one parser.
//!
//! The map extent is the only change to the config (pre-registration section 3):
//! the product's 16 m holds an apartment, not a university building. It does not
//! reach the trajectory: slam.rs writes the occupancy grid and rebuilds it, but
//! tracking and loop closure match against likelihood fields of keyframe points.
//!
//! # The CARMEN fields, from the official sources
//!
//! The Freiburg SLAM benchmark's software page
//! (ais.informatik.uni-freiburg.de/slamevaluation/software.php, fetched 2026-11-14):
//!
//! > ROBOTLASER1 laser_type start_angle field_of_view angular_resolution maximum_range accuracy
//! > remission_mode num_readings [range_readings] num_remissions [remission values]
//! > laser_pose_x laser_pose_y laser_pose_theta robot_pose_x robot_pose_y robot_pose_theta laser_tv laser_rv
//! > forward_safety_dist side_safty_dist turn_axis timestamp hostname logger_timestamp
//! > FLASER num_readings [range_readings] x y theta odom_x odom_y odom_theta timestamp hostname logger_timestamp
//! > ODOM x y theta tv rv accel timestamp hostname logger_timestamp
//!
//! and its metricEvaluator source (metricEvaluator.tar.gz from that page, logutil.cpp) takes a
//! message's pose from the robot pose and its time from the field after the poses (FLASER: "skip
//! laser pose // read robot pose ... sin >> tp.timestamp"), the ipc timestamp, not the logger's.
//!
//! CARMEN's own log reader (svn.code.sf.net/p/carmen/code/carmen/src/logger/readlog.c, revision
//! 3128) fills in what FLASER does not carry:
//!
//! > laser->config.fov = carmen_laser_guess_fov(laser->num_readings);
//! > laser->config.start_angle = -M_PI / 2.0;
//! > laser->config.angular_resolution = carmen_laser_guess_angle_increment(laser->num_readings);
//! > laser->config.maximum_range = 80.0;
//!
//! with `carmen_laser_guess_fov`: 181 beams π ("180 degrees"), 180 beams "179 degrees (last beam
//! ignored)", 361 π, 360 "179.5 degrees (last beam ignored)", 401 100°, 400 99.75°, otherwise π;
//! and `carmen_laser_guess_angle_increment`: 180/181 beams π/180 ("1 degree"), 360/361 π/360 ("0.5
//! degrees"), 400/401 π/720 ("0.25 degrees"), otherwise fov / (num_beams − 1). Those two are
//! `guess_fov` and `guess_increment` below, branch for branch. readlog.c reads the first FLASER pose
//! as `laser_pose` and the second as `robot_pose`; CARMEN's robot_messages.h (same revision):
//! "laser_pose; /**< Position of the center of the laser **/", "robot_pose; /**< Position of the
//! center of the robot **/", "timestamp; /**< Timestamp when the laser data was recorded (received
//! by the devide driver) **/"; and laser_messages.h: "maximum_range; /**< the maximum valid range
//! of a measurement **/". Beam `i` points at `start_angle + i·angular_resolution` from the laser's
//! heading, counter-clockwise positive, as CARMEN's robot_laser.c projects it: "theta =
//! front_laser.config.start_angle + frontlaser_angular_offset; delta_theta =
//! front_laser.config.angular_resolution; ... obstacle_pt.x = frontlaser_offset +
//! robot_front_laser.range[i] * cos(theta); obstacle_pt.y = frontlaser_side_offset +
//! robot_front_laser.range[i] * sin(theta);" (the loop adds delta_theta per beam). The robot pose of
//! a laser message is the odometry interpolated to the laser's time (robot_laser.c:
//! "msg->robot_pose.x=carmen_robot_odometry[low].x + fraction * (carmen_robot_odometry[high].x -
//! carmen_robot_odometry[low].x)"), and the laser pose that odometry plus the laser's mount offset
//! ("msg->laser_pose.x=msg->robot_pose.x+c*frontlaser_offset-s*frontlaser_side_offset").
//!
//! # The mapping to the product's LaserScan
//!
//! - odometry pose: the laser message's robot pose (odometry at the scan's own time; mit-csail has
//!   no ODOM messages, so this is the one odometry every log has). ODOM messages are parsed,
//!   counted and exported (the scorer's odometry), not fed.
//! - `origin_m`: the laser's position in the robot frame, `robot_pose⁻¹ ⊕ laser_pose`, per message.
//! - `angle0_rad`: `start_angle` plus the laser's heading in the robot frame; `step_rad`: the
//!   angular resolution.
//! - `ranges_mm`: each range in whole millimetres; a range above `maximum_range` (the logs mark no
//!   return with 81.83 or 81.91 m) or not positive becomes 0, the product's "no return". The u16
//!   holds 65.535 m; nothing between that and 80 m occurs in the four logs, and the product uses
//!   nothing beyond `MAX_RANGE_M` (8 m) anyway.
//!
//! # The de-skew mismatch (reported, not corrected)
//!
//! The product de-skews every scan as a C1 revolution: ray `i` of `n` measured at the fraction
//! `vigil_robot::lidar::ray_time_fraction(i, n)` of the motion since the previous scan
//! (slam.rs:206, 376; scan.rs `deskewed_rays`). These SICK scans are one sweep of a fraction of the
//! time between messages, and CARMEN stamps each with one time. Fed as they are, the product moves
//! each point by where it believes the base was at that ray's instant. `run` measures that
//! displacement per point (the product's own `deskewed_points` against `points`) and reports its
//! distribution with the inter-scan time and motion, in the JSON's `deskew` block.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;
use vigil_mapping::geom::wrap;
use vigil_mapping::{LaserScan, Se2, Slam, SlamConfig};

const EXPORT_FORMAT: &str = "vigil-slamlog-export/1";
const RUN_FORMAT: &str = "vigil-slamlog-run/1";
/// Map half-extent used when none is given, metres [D: holds each of the four
/// Freiburg buildings, every logged odometry pose and 8 m of range around it
/// (the JSON reports the grid's observed bounds and whether they reach its edge)].
const DEFAULT_HALF_EXTENT_M: f64 = 100.0;

/// One laser message (FLASER or ROBOTLASER1), CARMEN's fields.
#[derive(Clone, Debug, PartialEq)]
struct Laser {
    tag: &'static str,
    /// ipc timestamp, s (the time the relations use).
    t: f64,
    ranges_m: Vec<f64>,
    start_angle_rad: f64,
    fov_rad: f64,
    resolution_rad: f64,
    max_range_m: f64,
    laser_pose: Se2,
    robot_pose: Se2,
}

#[derive(Clone, Debug, PartialEq)]
struct Odom {
    t: f64,
    pose: Se2,
}

#[derive(Clone, Debug, PartialEq)]
enum Msg {
    Laser(Laser),
    Odom(Odom),
    /// Any other line (comments, PARAM, SYNC, RLASER, ...): its first word.
    Other(String),
}

/// carmen_laser_guess_fov (CARMEN readlog.c).
fn guess_fov(n: usize) -> f64 {
    use core::f64::consts::PI;
    match n {
        181 | 361 => PI,
        180 => PI / 180.0 * 179.0,
        360 => PI / 180.0 * 179.5,
        401 => PI / 180.0 * 100.0,
        400 => PI / 100.0 * 99.75,
        _ => PI,
    }
}

/// carmen_laser_guess_angle_increment (CARMEN readlog.c).
fn guess_increment(n: usize) -> f64 {
    use core::f64::consts::PI;
    match n {
        180 | 181 => PI / 180.0,
        360 | 361 => PI / 360.0,
        400 | 401 => PI / 720.0,
        _ => guess_fov(n) / (n as f64 - 1.0),
    }
}

struct Words<'a> {
    it: std::str::SplitWhitespace<'a>,
    tag: &'a str,
}

impl<'a> Words<'a> {
    fn next(&mut self, what: &str) -> Result<&'a str, String> {
        self.it.next().ok_or_else(|| format!("{}: line ends before {what}", self.tag))
    }
    fn f(&mut self, what: &str) -> Result<f64, String> {
        let w = self.next(what)?;
        w.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("{}: {what} is not a number: {w:?}", self.tag))
    }
    fn n(&mut self, what: &str) -> Result<usize, String> {
        let w = self.next(what)?;
        w.parse::<usize>().map_err(|_| format!("{}: {what} is not a count: {w:?}", self.tag))
    }
    fn pose(&mut self, what: &str) -> Result<Se2, String> {
        Ok(Se2::new(self.f(what)?, self.f(what)?, self.f(what)?))
    }
    fn many(&mut self, k: usize, what: &str) -> Result<Vec<f64>, String> {
        (0..k).map(|_| self.f(what)).collect()
    }
    /// The trailer every message ends with: ipc timestamp, hostname, logger timestamp.
    fn stamp(&mut self) -> Result<f64, String> {
        let t = self.f("timestamp")?;
        self.next("hostname")?;
        self.f("logger_timestamp")?;
        Ok(t)
    }
}

/// One line of a CARMEN log.
fn parse_line(line: &str) -> Result<Option<Msg>, String> {
    let mut it = line.split_whitespace();
    let Some(tag) = it.next() else { return Ok(None) };
    let mut w = Words { it, tag };
    Ok(Some(match tag {
        "FLASER" => {
            let n = w.n("num_readings")?;
            let ranges_m = w.many(n, "range")?;
            let laser_pose = w.pose("laser pose")?;
            let robot_pose = w.pose("odometry pose")?;
            let t = w.stamp()?;
            Msg::Laser(Laser {
                tag: "FLASER",
                t,
                ranges_m,
                start_angle_rad: -core::f64::consts::FRAC_PI_2,
                fov_rad: guess_fov(n),
                resolution_rad: guess_increment(n),
                max_range_m: 80.0,
                laser_pose,
                robot_pose,
            })
        }
        "ROBOTLASER1" => {
            w.n("laser_type")?;
            let start_angle_rad = w.f("start_angle")?;
            let fov_rad = w.f("field_of_view")?;
            let resolution_rad = w.f("angular_resolution")?;
            let max_range_m = w.f("maximum_range")?;
            w.f("accuracy")?;
            w.n("remission_mode")?;
            let n = w.n("num_readings")?;
            let ranges_m = w.many(n, "range")?;
            let k = w.n("num_remissions")?;
            w.many(k, "remission")?;
            let laser_pose = w.pose("laser pose")?;
            let robot_pose = w.pose("robot pose")?;
            w.many(5, "tv rv forward_safety_dist side_safety_dist turn_axis")?;
            let t = w.stamp()?;
            Msg::Laser(Laser { tag: "ROBOTLASER1", t, ranges_m, start_angle_rad, fov_rad, resolution_rad, max_range_m, laser_pose, robot_pose })
        }
        "ODOM" => {
            let pose = w.pose("pose")?;
            w.many(3, "tv rv accel")?;
            let t = w.stamp()?;
            Msg::Odom(Odom { t, pose })
        }
        other => return Ok(Some(Msg::Other(other.chars().take(32).collect()))),
    }))
}

/// A whole log: its laser messages (ROBOTLASER1 if it has any, else FLASER;
/// the other kind is counted, not used), its ODOM messages, every tag counted.
struct Log {
    lasers: Vec<Laser>,
    odoms: Vec<Odom>,
    counts: BTreeMap<String, usize>,
    sha256: String,
}

fn read_log(path: &Path) -> Result<Log, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let (mut flaser, mut robotlaser, mut odoms) = (Vec::new(), Vec::new(), Vec::new());
    let mut counts = BTreeMap::new();
    for (i, line) in text.lines().enumerate() {
        let m = parse_line(line).map_err(|e| format!("{}:{}: {e}", path.display(), i + 1))?;
        let tag = match m {
            None => continue,
            Some(Msg::Laser(l)) => {
                let tag = l.tag.to_string();
                if l.tag == "FLASER" { flaser.push(l) } else { robotlaser.push(l) }
                tag
            }
            Some(Msg::Odom(o)) => {
                odoms.push(o);
                "ODOM".into()
            }
            Some(Msg::Other(t)) => t,
        };
        *counts.entry(tag).or_insert(0) += 1;
    }
    let lasers = if robotlaser.is_empty() { flaser } else { robotlaser };
    if lasers.is_empty() {
        return Err(format!("{}: no FLASER or ROBOTLASER1 message", path.display()));
    }
    Ok(Log { lasers, odoms, counts, sha256: vigil_mapping_lab::replay::sha256_hex(&bytes) })
}

/// The laser's pose in the robot frame (its mount): `robot_pose⁻¹ ⊕ laser_pose`.
fn mount(l: &Laser) -> Se2 {
    l.robot_pose.between(&l.laser_pose)
}

/// A laser message as the product's LaserScan (module docs: the mapping).
fn to_scan(l: &Laser) -> LaserScan {
    let m = mount(l);
    LaserScan {
        ranges_mm: l
            .ranges_m
            .iter()
            .map(|&r| if r > 0.0 && r <= l.max_range_m { (r * 1000.0).round().clamp(1.0, u16::MAX as f64) as u16 } else { 0 })
            .collect(),
        angle0_rad: l.start_angle_rad + m.th,
        step_rad: l.resolution_rad,
        origin_m: [m.x, m.y],
    }
}

/// Rays per real ray in the diagnostic's padded scan [D: the de-skew left in is at most 1/20
/// of the motion between scans].
const INSTANT_PAD: usize = 20;

/// DIAGNOSTIC ONLY, not the pre-registered input (`run --diagnostic-instant-scans`): the same
/// returns placed where the product's C1 timing reads them as measured at the end of the
/// revolution, i.e. at the scan's own instant. `ray_time_fraction(i, n)` is `(n − i)/n` for
/// i ≥ 1, so ray i + 1 of a scan padded with no-return rays to `INSTANT_PAD`·m rays is read at
/// a fraction of at least 1 − 1/INSTANT_PAD; ray 0 (fraction 0) is a no return. The points are
/// unchanged (each return keeps its angle, to rounding, and its range), so the difference between this run and
/// the gated one is what the C1 de-skew does to these scans.
fn to_instant_scan(l: &Laser) -> LaserScan {
    let s = to_scan(l);
    let m = s.ranges_mm.len();
    let mut ranges_mm = vec![0u16; INSTANT_PAD * m];
    ranges_mm[1..=m].copy_from_slice(&s.ranges_mm);
    LaserScan { ranges_mm, angle0_rad: s.angle0_rad - s.step_rad, ..s }
}

fn pose3(p: &Se2) -> [f64; 3] {
    [p.x, p.y, p.th]
}

/// The parsed log as JSON lines: a header, then every laser and ODOM message in log order.
fn export(log: &Log, path: &Path, out: &Path) -> Result<(), String> {
    let f = std::fs::File::create(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut w = std::io::BufWriter::new(f);
    let header = json!({
        "kind": "header", "format": EXPORT_FORMAT, "log": path.display().to_string(), "sha256": log.sha256,
        "laser_tag": log.lasers[0].tag, "counts": log.counts,
        "fields": "laser: t (ipc timestamp, s), angle_min, angle_increment, fov (rad), range_max (m), ranges (m, as logged), \
                   robot (odometry pose x y theta), laser (laser pose), laser_in_base (robot_pose^-1 + laser_pose); odom: t, pose",
    });
    let mut lines = vec![header];
    // Both in one time-ordered stream, as the log holds them (a stable merge keeps log order on ties).
    let (mut i, mut j) = (0, 0);
    while i < log.lasers.len() || j < log.odoms.len() {
        let take_laser = j >= log.odoms.len() || (i < log.lasers.len() && log.lasers[i].t <= log.odoms[j].t);
        if take_laser {
            let l = &log.lasers[i];
            lines.push(json!({
                "kind": "laser", "tag": l.tag, "t": l.t, "angle_min": l.start_angle_rad + mount(l).th, "angle_increment": l.resolution_rad,
                "fov": l.fov_rad, "range_max": l.max_range_m, "ranges": l.ranges_m,
                "robot": pose3(&l.robot_pose), "laser": pose3(&l.laser_pose), "laser_in_base": pose3(&mount(l)),
            }));
            i += 1;
        } else {
            let o = &log.odoms[j];
            lines.push(json!({"kind": "odom", "t": o.t, "pose": pose3(&o.pose)}));
            j += 1;
        }
    }
    for v in lines {
        writeln!(w, "{v}").map_err(|e| e.to_string())?;
    }
    w.flush().map_err(|e| e.to_string())
}

/// CPU time of this thread, s (/proc/thread-self/schedstat: "time spent on the cpu", ns).
fn thread_cpu_s() -> Option<f64> {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    s.split_whitespace().next()?.parse::<f64>().ok().map(|ns| ns * 1e-9)
}

/// Quantiles of a sample (nearest rank), with its mean and maximum.
fn summary(v: &mut [f64]) -> Value {
    if v.is_empty() {
        return json!(null);
    }
    v.sort_by(f64::total_cmp);
    let q = |p: f64| v[((p * v.len() as f64).ceil() as usize).clamp(1, v.len()) - 1];
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    json!({"n": v.len(), "mean": mean, "p50": q(0.5), "p95": q(0.95), "p99": q(0.99), "max": v[v.len() - 1]})
}

fn config_json(c: &SlamConfig) -> Value {
    json!({
        "keyframe_dist_m": c.keyframe_dist_m, "keyframe_angle_rad": c.keyframe_angle_rad, "local_keyframes": c.local_keyframes,
        "point_spacing_m": c.point_spacing_m, "track_window": {"xy_m": c.track_window.xy_m, "th_rad": c.track_window.th_rad},
        "track_min_quality": c.track_min_quality, "loop_radius_m": c.loop_radius_m, "loop_min_gap": c.loop_min_gap,
        "loop_window": {"xy_m": c.loop_window.xy_m, "th_rad": c.loop_window.th_rad}, "loop_min_quality": c.loop_min_quality,
        "loop_min_inliers": c.loop_min_inliers, "loop_min_travel_m": c.loop_min_travel_m, "rebuild_every_s": c.rebuild_every_s,
        "rebuild_stride": c.rebuild_stride, "map_res_m": c.map_res_m, "map_half_extent_m": c.map_half_extent_m,
        "min_sigma_xy_m": c.min_sigma_xy_m, "min_sigma_th_rad": c.min_sigma_th_rad,
    })
}

/// TUM trajectory text: `t x y 0 0 0 sin(θ/2) cos(θ/2)` per pose.
fn tum(traj: &[(f64, Se2)]) -> String {
    traj.iter()
        .map(|(t, p)| format!("{t:.6} {:.9} {:.9} 0 0 0 {:.12} {:.12}\n", p.x, p.y, (0.5 * p.th).sin(), (0.5 * p.th).cos()))
        .collect()
}

/// The de-skew mismatch (module docs): how far the product's C1 de-skew moves each return of
/// these scans, with the time and odometry between scans it spreads them over.
fn deskew_report(lasers: &[Laser], scans: &[LaserScan]) -> Value {
    let (mut disp, mut scan_mean, mut scan_max, mut dts, mut steps_m, mut steps_rad) = (vec![], vec![], vec![], vec![], vec![], vec![]);
    let mut backwards = 0usize;
    for (k, (l, scan)) in lasers.iter().zip(scans).enumerate().skip(1) {
        let p = &lasers[k - 1];
        // The motion the product spreads this scan over (slam.rs: odometry since the previous scan).
        let start_in_end = l.robot_pose.between(&p.robot_pose);
        let d: Vec<f64> = scan
            .deskewed_points(start_in_end, vigil_mapping::scan::c1_ray_fraction)
            .iter()
            .zip(scan.points())
            .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
            .collect();
        if !d.is_empty() {
            scan_mean.push(d.iter().sum::<f64>() / d.len() as f64);
            scan_max.push(d.iter().copied().fold(0.0, f64::max));
        }
        disp.extend(d);
        dts.push(l.t - p.t);
        backwards += usize::from(l.t < p.t);
        steps_m.push(p.robot_pose.dist(&l.robot_pose));
        steps_rad.push(wrap(l.robot_pose.th - p.robot_pose.th).abs());
    }
    json!({
        "what": "per point: |deskewed_points(odometry since the previous scan, c1_ray_fraction) - points()|, m: how far the product's C1 de-skew moves each return of these scans",
        "point_displacement_m": summary(&mut disp),
        "scan_mean_displacement_m": summary(&mut scan_mean),
        "scan_max_displacement_m": summary(&mut scan_max),
        "inter_scan_dt_s": summary(&mut dts),
        "inter_scan_odometry_step_m": summary(&mut steps_m),
        "inter_scan_odometry_turn_rad": summary(&mut steps_rad),
        "timestamps_going_back": backwards,
    })
}

fn run(log: &Log, path: &Path, out: &Path, name: &str, half_extent_m: f64, instant: bool) -> Result<(), String> {
    let cfg = SlamConfig { map_half_extent_m: half_extent_m, ..SlamConfig::default() };
    let changed = json!({"map_half_extent_m": {"default": SlamConfig::default().map_half_extent_m, "used": half_extent_m}});
    let scans: Vec<LaserScan> = log.lasers.iter().map(if instant { to_instant_scan } else { to_scan }).collect();
    let deskew = deskew_report(&log.lasers, &scans);
    let input = if instant {
        json!({"scans": "DIAGNOSTIC, not the pre-registered input: each scan padded so the product's C1 de-skew reads every return at its own instant (to_instant_scan)", "pad": INSTANT_PAD})
    } else {
        json!({"scans": "as logged (pre-registration section 3): the product's C1 de-skew applied to them as it is"})
    };
    let mut slam = Slam::new(cfg.clone());
    let (cpu0, wall) = (thread_cpu_s(), Instant::now());
    let mut last_report = Instant::now();
    for (k, (l, scan)) in log.lasers.iter().zip(&scans).enumerate() {
        slam.process(l.t, l.robot_pose, scan);
        // Progress to stderr every minute (a building log runs for hours on a shared machine).
        if last_report.elapsed().as_secs() >= 60 {
            last_report = Instant::now();
            let cpu = thread_cpu_s().zip(cpu0).map_or(f64::NAN, |(b, a)| b - a);
            eprintln!("{name}: scan {}/{}, {} keyframes, {} loop closures, {cpu:.0} s cpu, {:.0} s wall", k + 1, scans.len(), slam.keyframes.len(), slam.loops.len(), wall.elapsed().as_secs_f64());
        }
    }
    eprintln!("{name}: all {} scans processed; final optimisation over {} keyframes", scans.len(), slam.keyframes.len());
    let process_s = wall.elapsed().as_secs_f64();
    slam.finish();
    let total_s = wall.elapsed().as_secs_f64();
    let cpu_s = thread_cpu_s().zip(cpu0).map(|(b, a)| b - a);
    let traj = slam.trajectory();
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let tum_path = out.join(format!("{name}.tum"));
    std::fs::write(&tum_path, tum(&traj)).map_err(|e| format!("{}: {e}", tum_path.display()))?;
    let occ = &slam.occupancy;
    let bounds = occ.observed_bounds().map(|b| {
        let (lo, hi) = (occ.centre_of((b[0], b[1])), occ.centre_of((b[2] - 1, b[3] - 1)));
        json!({"min_m": lo, "max_m": hi, "touches_edge": b[0] == 0 || b[1] == 0 || b[2] >= occ.w || b[3] >= occ.h})
    });
    let mounts: Vec<[f64; 3]> = log.lasers.iter().map(|l| pose3(&mount(l))).collect();
    let mount_range: Vec<[f64; 2]> = (0..3).map(|k| mounts.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |a, m| [a[0].min(m[k]), a[1].max(m[k])])).collect();
    let (code, code_inputs) = vigil_mapping_lab::provenance::code_state();
    let first = &log.lasers[0];
    let report = json!({
        "format": RUN_FORMAT,
        "name": name,
        "log": {"path": path.display().to_string(), "sha256": log.sha256, "counts": log.counts, "laser_tag": first.tag,
                "beams": first.ranges_m.len(), "start_angle_rad": first.start_angle_rad, "fov_rad": first.fov_rad,
                "resolution_rad": first.resolution_rad, "max_range_m": first.max_range_m,
                "laser_in_base_min_max": {"x": mount_range[0], "y": mount_range[1], "th": mount_range[2]}},
        "code": {"commit": code, "inputs": code_inputs},
        "config": config_json(&cfg),
        "config_changed_from_default": changed,
        "input": input,
        "scans": slam.stats.scans,
        "keyframes": slam.keyframes.len(),
        "odometry_fallbacks": slam.stats.odometry_fallbacks,
        "loop_tries": slam.stats.loop_tries,
        "loop_closures": slam.loops.iter().map(|c| json!({"from_kf": c.from_kf, "to_kf": c.to_kf, "t": c.t, "quality": c.quality, "correction_m": c.correction_m})).collect::<Vec<_>>(),
        "trajectory": {"file": tum_path.file_name().map(|f| f.to_string_lossy().to_string()), "poses": traj.len(), "frame": "robot base (the CARMEN robot pose), map frame = the first scan's pose"},
        "runtime": {"process_wall_s": process_s, "with_finish_wall_s": total_s, "thread_cpu_s": cpu_s, "log_duration_s": log.lasers.last().map(|l| l.t - first.t)},
        "occupancy_bounds": bounds,
        "deskew": deskew,
    });
    let json_path = out.join(format!("{name}.json"));
    std::fs::write(&json_path, serde_json::to_string_pretty(&report).expect("serialises") + "\n").map_err(|e| format!("{}: {e}", json_path.display()))?;
    eprintln!(
        "{name}: {} scans, {} keyframes, {} loop closures, {} odometry fallbacks, {:.1} s; wrote {} and {}",
        slam.stats.scans,
        slam.keyframes.len(),
        slam.loops.len(),
        slam.stats.odometry_fallbacks,
        total_s,
        tum_path.display(),
        json_path.display()
    );
    Ok(())
}

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let usage = "usage: vigil_slam_log run --log LOG.clf --out DIR [--name NAME] [--half-extent-m M] [--diagnostic-instant-scans] | export --log LOG.clf --out FILE.jsonl";
    let (Some(cmd), Some(log_path), Some(out)) = (args.get(1).map(|s| s.as_str()), arg(&args, "--log"), arg(&args, "--out")) else {
        eprintln!("{usage}");
        return ExitCode::FAILURE;
    };
    let log_path = PathBuf::from(log_path);
    let log = match read_log(&log_path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let result = match cmd {
        "export" => export(&log, &log_path, Path::new(out)),
        "run" => {
            let stem = log_path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "log".into());
            let name = arg(&args, "--name").map(str::to_string).unwrap_or(stem);
            let instant = args.iter().any(|a| a == "--diagnostic-instant-scans");
            match arg(&args, "--half-extent-m").map(|s| s.parse::<f64>()) {
                None => run(&log, &log_path, Path::new(out), &name, DEFAULT_HALF_EXTENT_M, instant),
                Some(Ok(m)) if m > 0.0 => run(&log, &log_path, Path::new(out), &name, m, instant),
                Some(_) => Err("--half-extent-m: give a positive number of metres".into()),
            }
        }
        _ => Err(usage.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f64::consts::{FRAC_PI_2, PI};

    fn laser(line: &str) -> Laser {
        match parse_line(line) {
            Ok(Some(Msg::Laser(l))) => l,
            other => panic!("not a laser message: {other:?}"),
        }
    }

    /// A FLASER line: readings, then the laser pose, then the odometry (robot) pose, then the ipc
    /// timestamp, host and logger timestamp; the time is the ipc timestamp, and a beam count
    /// outside CARMEN's table gets fov π over n − 1 steps from −π/2.
    #[test]
    fn flaser_fields_in_order() {
        let l = laser("FLASER 3 1.5 2.25 81.91 1.04 2.0 0.5 1.0 2.0 0.5 976052857.337530 nohost 0.000246");
        assert_eq!(l.tag, "FLASER");
        assert_eq!(l.ranges_m, vec![1.5, 2.25, 81.91]);
        assert_eq!(l.laser_pose, Se2::new(1.04, 2.0, 0.5));
        assert_eq!(l.robot_pose, Se2::new(1.0, 2.0, 0.5));
        assert_eq!(l.t, 976052857.337530);
        assert_eq!((l.start_angle_rad, l.fov_rad, l.max_range_m), (-FRAC_PI_2, PI, 80.0));
        assert!((l.resolution_rad - FRAC_PI_2).abs() < 1e-15);
    }

    /// CARMEN's table for the SICK beam counts: 180 beams 1° over 179°, 181 1° over 180°, 360
    /// 0.5° over 179.5°, 361 0.5° over 180°, 401 0.25° over 100°.
    #[test]
    fn carmen_beam_tables() {
        let deg = |r: f64| r.to_degrees();
        for (n, fov, inc) in [(180, 179.0, 1.0), (181, 180.0, 1.0), (360, 179.5, 0.5), (361, 180.0, 0.5), (401, 100.0, 0.25), (400, 99.75 * 1.8, 0.25)] {
            assert!((deg(guess_fov(n)) - fov).abs() < 1e-9, "{n}: fov {}", deg(guess_fov(n)));
            assert!((deg(guess_increment(n)) - inc).abs() < 1e-12, "{n}: increment {}", deg(guess_increment(n)));
        }
        let line = format!("FLASER 180 {} 0 0 0 0 0 0 70.2899 nohost 0.1102", vec!["1.0"; 180].join(" "));
        let l = laser(&line);
        assert_eq!(l.ranges_m.len(), 180);
        assert!((l.resolution_rad - PI / 180.0).abs() < 1e-15);
    }

    /// ROBOTLASER1 carries its own config, remissions after the ranges, and five fields between the
    /// robot pose and the timestamp.
    #[test]
    fn robotlaser1_fields_in_order() {
        let l = laser("ROBOTLASER1 0 -1.5708 3.1416 0.0174533 81.9 0.01 0 2 3.5 4.0 2 0.1 0.2 5.0 6.0 0.25 5.1 6.0 0.25 0.3 0.1 0.5 0.2 0.0 1134864629.895182 b21 0.086295");
        assert_eq!(l.tag, "ROBOTLASER1");
        assert_eq!((l.start_angle_rad, l.fov_rad, l.resolution_rad, l.max_range_m), (-1.5708, 3.1416, 0.0174533, 81.9));
        assert_eq!(l.ranges_m, vec![3.5, 4.0]);
        assert_eq!(l.laser_pose, Se2::new(5.0, 6.0, 0.25));
        assert_eq!(l.robot_pose, Se2::new(5.1, 6.0, 0.25));
        assert_eq!(l.t, 1134864629.895182);
    }

    #[test]
    fn odom_other_and_malformed_lines() {
        assert_eq!(
            parse_line("ODOM -0.000602 0.012727 -1.570796 0.1 0.0 0.0 70.309700 nohost 0.130001"),
            Ok(Some(Msg::Odom(Odom { t: 70.3097, pose: Se2::new(-0.000602, 0.012727, -1.570796) })))
        );
        assert_eq!(parse_line("# ODOM x y theta tv rv accel"), Ok(Some(Msg::Other("#".into()))));
        assert_eq!(parse_line("PARAM robot_frontlaser_offset -0.04 1071078718.462495 merci 1071078718.462494"), Ok(Some(Msg::Other("PARAM".into()))));
        assert_eq!(parse_line("   "), Ok(None));
        // A count larger than the readings given, and a reading that is not a number.
        assert!(parse_line("FLASER 4 1.0 2.0 3.0 0 0 0 0 0 0 1.0 h 1.0").is_err());
        assert!(parse_line("FLASER 2 1.0 nan 0 0 0 0 0 0 1.0 h 1.0").is_err());
        assert!(parse_line("ODOM 1 2 3 0 0 0").is_err());
    }

    /// The product's scan: millimetres, no return above the maximum range, rays from the laser's
    /// mount in the robot frame. fr079's laser sits 4 cm behind the robot centre
    /// (robot_frontlaser_offset −0.04): with the robot heading −3.12 rad its laser pose is 4 cm
    /// further along +x in the world, and the mount comes out as (−0.04, 0) in the robot frame.
    #[test]
    fn scan_mapping() {
        let l = laser("FLASER 3 1.2344 81.91 0.0 -2.994295 8.292039 -3.120965 -3.034287 8.291214 -3.120965 1211.520329 magnum 0.015885");
        let s = to_scan(&l);
        assert_eq!(s.ranges_mm, vec![1234, 0, 0]);
        assert!((s.origin_m[0] + 0.04).abs() < 1e-5 && s.origin_m[1].abs() < 1e-5, "{:?}", s.origin_m);
        assert!((s.angle0_rad + FRAC_PI_2).abs() < 1e-12 && (s.step_rad - FRAC_PI_2).abs() < 1e-12);
        // The one valid return: 1.234 m along −90° from the laser, so behind the mount on the right.
        let p = s.points();
        assert!(p.len() == 1 && (p[0][0] - s.origin_m[0]).abs() < 1e-9 && (p[0][1] - (s.origin_m[1] - 1.234)).abs() < 1e-9, "{p:?}");
    }

    /// The diagnostic scan holds the same returns; the product's C1 de-skew moves them by at most
    /// 1/INSTANT_PAD of the motion, where it moves the as-logged scan's first ray by all of it.
    #[test]
    fn instant_scans_keep_the_points_and_escape_the_deskew() {
        let line = format!("FLASER 180 {} 0 0 0 0 0 0 70.2899 nohost 0.1102", vec!["3.0"; 180].join(" "));
        let l = laser(&line);
        let (s, d) = (to_scan(&l), to_instant_scan(&l));
        assert_eq!(d.ranges_mm.len(), INSTANT_PAD * 180);
        // The same returns, to the rounding of angle0 + i·step (a ray's angle sums differently).
        let (ps, pd) = (s.points(), d.points());
        assert_eq!(ps.len(), pd.len());
        assert!(ps.iter().zip(&pd).all(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-12));
        let motion = Se2::new(-0.2, 0.0, -0.1);
        let worst = |sc: &LaserScan| {
            sc.deskewed_points(motion, vigil_mapping::scan::c1_ray_fraction).iter().zip(sc.points()).map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1])).fold(0.0, f64::max)
        };
        // At 3 m a turn of 0.1 rad moves a point 0.3 m: up to 0.5 m in all.
        assert!(worst(&d) <= (0.2 + 3.0 * 0.1) / INSTANT_PAD as f64 + 1e-9, "{}", worst(&d));
        assert!(worst(&s) > 0.4, "{}", worst(&s));
    }

    /// A log takes ROBOTLASER1 when it has it, FLASER otherwise, and counts every tag.
    #[test]
    fn log_picks_one_laser_kind_and_counts_tags() {
        let dir = std::env::temp_dir().join(format!("vigil_slam_log_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.clf");
        let fl = "FLASER 2 1.0 1.0 0 0 0 0 0 0 10.0 h 0.0";
        let rl = "ROBOTLASER1 0 -1.5708 3.1416 3.1416 80 0.01 0 2 1.0 1.0 0 0 0 0 0 0 0 0 0 0 0 0 10.0 h 0.0";
        std::fs::write(&p, format!("# c\n{fl}\nODOM 0 0 0 0 0 0 10.05 h 0.05\n{rl}\n")).unwrap();
        let log = read_log(&p).unwrap();
        assert_eq!(log.lasers.len(), 1);
        assert_eq!(log.lasers[0].tag, "ROBOTLASER1");
        assert_eq!(log.odoms.len(), 1);
        assert_eq!(log.counts.get("FLASER"), Some(&1));
        assert_eq!(log.counts.get("#"), Some(&1));
        std::fs::write(&p, format!("{fl}\n")).unwrap();
        assert_eq!(read_log(&p).unwrap().lasers[0].tag, "FLASER");
        let out = dir.join("t.jsonl");
        export(&read_log(&p).unwrap(), &p, &out).unwrap();
        let lines: Vec<Value> = std::fs::read_to_string(&out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["format"], EXPORT_FORMAT);
        assert_eq!(lines[1]["ranges"], json!([1.0, 1.0]));
        std::fs::write(&p, "ODOM 0 0 0 0 0 0 10.05 h 0.05\n").unwrap();
        assert!(read_log(&p).is_err());
    }

    #[test]
    fn tum_lines_carry_the_heading() {
        let s = tum(&[(70.2899, Se2::new(1.0, -2.0, FRAC_PI_2))]);
        let v: Vec<f64> = s.split_whitespace().map(|w| w.parse().unwrap()).collect();
        assert_eq!(v.len(), 8);
        assert_eq!((v[0], v[1], v[2], v[3]), (70.2899, 1.0, -2.0, 0.0));
        assert!((2.0 * v[6].atan2(v[7]) - FRAC_PI_2).abs() < 1e-9);
    }
}
