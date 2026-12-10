//! Software-in-the-loop runs of the Vigil nodes (no hardware in the loop; on QNX,
//! QNX SDP 8.0 x86_64 in a QEMU VM).
//!
//!   vigil_hil run --bus local|tcp:HOST:PORT --out RUN.json
//!                 [--recording ../fixtures/recordings/hil/night_bed_exit.json.gz] [--radar-seconds 70]
//!   vigil_hil compare A.json B.json --out REPORT.json [--check]
//!   vigil_hil bench --bus tcp:HOST:PORT [--count 2000] --out BENCH.json
//!   vigil_hil summary --dir docs/results/qnx       (summary.json + a Markdown table)
//!   vigil_hil closed-loop --bus tcp:HOST:PORT --out-dir DIR [--duration 420] [--model M]
//!                 [--model-on-node /data/vigil/vigilnet_int8.onnx] [--check]
//!   vigil_hil compare-recordings A.json[.gz] B.json[.gz] [--out M.json] [--check]
//!                 (two world recordings, each with its X_perception.json[.gz])
//!   vigil_hil standoff --out REPORT.json [--every N] DIR...
//!                 (the fall response's standoff on each DIR's apartment recordings,
//!                 before and after the room node's body axis: vigil_hil::standoff;
//!                 a recording with no perception file beside it is listed, not replayed)
//!   vigil_hil carer-distance [--within R...] [--out REPORT.json] RECORDING
//!                 (per recorded frame with the resident truly on the floor, the nearest
//!                 carer's distance from her and the frames within each radius R, m:
//!                 vigil_hil::carer_distance)
//!
//! `run` drives the identical-IQ radar cases (vigil-sim frames into the ceiling
//! node) and an open-loop resim: the recording's resident (true state), walker
//! and robot poses fed to the care and robot nodes. The same inputs on two
//! systems must give the same outputs. `compare` checks two runs one-for-one
//! (same input file, radar estimates bit-identical, same events and robot
//! modes); with --check it exits 1 unless they agree. It does not compare
//! against the recording's own events: in the world, the care rules see what
//! the camera perceived, not the true state. `closed-loop` compares the world.
//!
//! The resim's default input is the HIL's pinned night (the earlier 420 s
//! showcase night, fixtures::HIL_INPUT); `--recording` takes plain or gzip
//! JSON.

use serde::{Deserialize, Serialize};
use std::process::ExitCode;
use vigil_contract::{fixtures, Recording};
use vigil_hil::compare::{match_events, match_radar, EventMatch, RadarMatch};
use vigil_hil::radar::{default_cases, run_case, RadarRun};
use vigil_hil::resim::{self, ResimRun};
use vigil_hil::stats::{summarize, Summary};
use vigil_nodes::bus::{LocalBus, ProductBus, TcpBus};
use vigil_nodes::msg::{HostRep, HostReq};

#[derive(Serialize, Deserialize)]
struct Run {
    bus: String,
    os: String,
    /// FNV-1a 64 of the JSON of the recording the resim read (inflated if
    /// the file is gzip, so a plain and a gzip copy of a night agree).
    #[serde(default)]
    input_fnv1a64: String,
    /// Dropped gateway links the run survived (reconnected, request resent and run once).
    #[serde(default)]
    reconnects: u64,
    radar: Vec<RadarRun>,
    resim: ResimRun,
}

#[derive(Serialize, Deserialize)]
struct Timing {
    radar_node: Summary,
    radar_ipc: Summary,
    radar_total: Summary,
    care_node: Summary,
    care_ipc: Summary,
    robot_node: Summary,
    robot_ipc: Summary,
    resim_total: Summary,
}

#[derive(Serialize, Deserialize)]
struct Report {
    a: String,
    b: String,
    radar: RadarMatch,
    /// Both runs read the same recording (same FNV-1a 64 of its JSON).
    same_input: bool,
    events_a_vs_b: EventMatch,
    modes_equal: bool,
    /// The care node's alarm episodes (vigil_care::episode) after the replay, A's count.
    #[serde(default)]
    episodes_a: usize,
    #[serde(default)]
    episodes_equal: bool,
    timing_a: Timing,
    timing_b: Timing,
    pass: bool,
}

fn arg(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned()
}

/// A JSON file, plain or gzip (told by its magic bytes: the fixtures reader), so the
/// published closed-loop recordings (docs/results/qnx, gzipped) compare as they are.
fn read<T: for<'de> Deserialize<'de>>(path: &str) -> Result<T, String> {
    let bytes = fixtures::read_json_bytes(std::path::Path::new(path)).map_err(|e| format!("{path}: {e}"))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{path}: {e}"))
}

/// A world recording's perception file beside it: X.json → X_perception.json, and
/// X.json.gz → X_perception.json.gz.
fn perception_path(recording: &str) -> Option<String> {
    let (stem, ext) = recording
        .strip_suffix(".json.gz")
        .map(|s| (s, ".json.gz"))
        .or_else(|| recording.strip_suffix(".json").map(|s| (s, ".json")))?;
    Some(format!("{stem}_perception{ext}"))
}

fn write<T: Serialize>(path: &str, v: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
    std::fs::write(path, text + "\n").map_err(|e| format!("{path}: {e}"))
}

/// Connect to the gateway. With VIGIL_GATEWAY_KEYS=DIR (written by code/tools/qnx/hil.sh:
/// DIR/host.key, this host's private key, and DIR/gateway.pub, the gateway's pinned public
/// key) the link is Noise IK (vigil-nodes secure.rs); without it, plaintext, which the
/// gateway accepts only on loopback or with --insecure-plaintext (docs/devices/SECURITY.md).
fn connect_gateway(addr: &str) -> std::io::Result<TcpBus> {
    match std::env::var_os("VIGIL_GATEWAY_KEYS") {
        Some(dir) => {
            let dir = std::path::PathBuf::from(dir);
            let host = vigil_nodes::secure::load_private(&dir.join("host.key"))?;
            let gateway = vigil_nodes::secure::unhex(&std::fs::read_to_string(dir.join("gateway.pub"))?)?;
            TcpBus::connect_secure(addr, &host, &gateway)
        }
        None => TcpBus::connect(addr),
    }
}

/// Reconnects a gateway bus survived (vigil-nodes TcpBus: a dropped link is
/// reconnected and the request resent, run once); zero for an in-process bus.
type Reconnects = std::sync::Arc<std::sync::atomic::AtomicU64>;

fn open_bus(spec: &str) -> Result<(Box<dyn ProductBus + Send>, String, Reconnects), String> {
    if spec == "local" {
        return Ok((Box::new(LocalBus::default()), format!("{} (in-process)", std::env::consts::OS), Reconnects::default()));
    }
    let addr = spec.strip_prefix("tcp:").ok_or("--bus local or tcp:HOST:PORT")?;
    let mut probe = connect_gateway(addr).map_err(|e| format!("{addr}: {e}"))?;
    let os = match probe.request(&HostReq::Ping).map_err(|e| e.to_string())? {
        (HostRep::Pong { os }, _) => os,
        (other, _) => return Err(format!("ping: {other:?}")),
    };
    drop(probe);
    let bus = connect_gateway(addr).map_err(|e| format!("{addr}: {e}"))?;
    let reconnects = bus.reconnect_counter();
    Ok((Box::new(bus), os, reconnects))
}

fn reconnects(r: &Reconnects) -> u64 {
    r.load(std::sync::atomic::Ordering::Relaxed)
}

/// FNV-1a 64 of an input's JSON bytes: which input a run read.
fn fnv1a64(bytes: &[u8]) -> String {
    let h = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
    format!("{h:016x}")
}

fn timing(r: &Run) -> Timing {
    let cat = |f: fn(&RadarRun) -> &Vec<u64>| r.radar.iter().flat_map(|c| f(c).iter().copied()).collect::<Vec<_>>();
    Timing {
        radar_node: summarize(&cat(|c| &c.node_ns)),
        radar_ipc: summarize(&cat(|c| &c.ipc_ns)),
        radar_total: summarize(&cat(|c| &c.total_ns)),
        care_node: summarize(&r.resim.care_node_ns),
        care_ipc: summarize(&r.resim.care_ipc_ns),
        robot_node: summarize(&r.resim.robot_node_ns),
        robot_ipc: summarize(&r.resim.robot_ipc_ns),
        resim_total: summarize(&r.resim.total_ns),
    }
}

fn cmd_run(args: &[String]) -> Result<(), String> {
    let spec = arg(args, "--bus").ok_or("--bus local|tcp:HOST:PORT")?;
    let out = arg(args, "--out").ok_or("--out RUN.json")?;
    let rec_path = arg(args, "--recording").unwrap_or_else(|| format!("../{}", fixtures::HIL_INPUT));
    let secs: f64 = arg(args, "--radar-seconds").map(|s| s.parse().map_err(|e| format!("--radar-seconds: {e}"))).transpose()?.unwrap_or(70.0);
    let (mut bus, os, dropped) = open_bus(&spec)?;
    eprintln!("vigil_hil: bus {spec} ({os})");
    let mut radar = Vec::new();
    for case in default_cases() {
        let r = run_case(bus.as_mut(), case, secs).map_err(|e| format!("radar {case:?}: {e}"))?;
        eprintln!("  radar {:>4.0} bpm @ {:.1} m: {} frames, {} estimates", case.rate_bpm, case.distance_m, r.frames, r.estimates.len());
        radar.push(r);
    }
    let bytes = fixtures::read_json_bytes(std::path::Path::new(&rec_path)).map_err(|e| e.to_string())?;
    let rec: Recording = serde_json::from_slice(&bytes).map_err(|e| format!("{rec_path}: {e}"))?;
    let step = rec.lidar_spec.as_ref().map(|s| s.lidar_angle_step_deg).ok_or("recording has no lidarSpec")?;
    // The pinned night names no apartment: it replays as apartment 1's, commissioned from its reply, at the site's origin.
    let (apt, site, reply) = resim::apartment_1();
    let resim = resim::run(bus.as_mut(), &rec, &apt, resim::APARTMENT, &site, &reply, step).map_err(|e| format!("resim: {e}"))?;
    eprintln!("  resim: {} frames, {} events, {} mode changes", resim.frames, resim.events.len(), resim.modes.len());
    write(&out, &Run { bus: spec, os, input_fnv1a64: fnv1a64(&bytes), reconnects: reconnects(&dropped), radar, resim })?;
    eprintln!("wrote {out}");
    Ok(())
}

fn cmd_compare(args: &[String]) -> Result<bool, String> {
    let files: Vec<&String> = args.iter().skip(2).take_while(|a| !a.starts_with("--")).collect();
    let [a_path, b_path] = files[..] else { return Err("compare A.json B.json".into()) };
    let out = arg(args, "--out").ok_or("--out REPORT.json")?;
    let (a, b): (Run, Run) = (read(a_path)?, read(b_path)?);
    let report = Report {
        a: format!("{} ({})", a.bus, a.os),
        b: format!("{} ({})", b.bus, b.os),
        radar: match_radar(&a.radar, &b.radar),
        same_input: !a.input_fnv1a64.is_empty() && a.input_fnv1a64 == b.input_fnv1a64,
        events_a_vs_b: match_events(&a.resim.events, &b.resim.events, 0.0),
        modes_equal: a.resim.modes == b.resim.modes,
        episodes_a: a.resim.episodes.len(),
        episodes_equal: vigil_nodes::msg::EpisodeMsg::same_lifecycles(&a.resim.episodes, &b.resim.episodes),
        timing_a: timing(&a),
        timing_b: timing(&b),
        pass: false,
    };
    let pass = report.same_input
        && report.radar.identical == report.radar.estimates_a
        && report.radar.estimates_a == report.radar.estimates_b
        && report.events_a_vs_b.only_a.is_empty()
        && report.events_a_vs_b.only_b.is_empty()
        && report.modes_equal
        && report.episodes_equal;
    let report = Report { pass, ..report };
    eprintln!(
        "same input: {}; radar: {}/{} estimates identical (max Δ {:.2e} bpm); events A vs B: {} matched, {}+{} unmatched; modes equal: {} ({} changes); \
         episodes equal: {} ({})",
        report.same_input, report.radar.identical, report.radar.estimates_a, report.radar.max_abs_rate_diff_bpm,
        report.events_a_vs_b.matched, report.events_a_vs_b.only_a.len(), report.events_a_vs_b.only_b.len(), report.modes_equal,
        a.resim.modes.len(), report.episodes_equal, report.episodes_a,
    );
    let pass = report.pass;
    write(&out, &report)?;
    eprintln!("wrote {out}: {}", if pass { "PASS" } else { "FAIL" });
    Ok(pass)
}

fn cmd_bench(args: &[String]) -> Result<(), String> {
    let spec = arg(args, "--bus").ok_or("--bus tcp:HOST:PORT")?;
    let out = arg(args, "--out").ok_or("--out BENCH.json")?;
    let count: u32 = arg(args, "--count").map(|s| s.parse().map_err(|e| format!("--count: {e}"))).transpose()?.unwrap_or(2000);
    let addr = spec.strip_prefix("tcp:").ok_or("bench needs --bus tcp:HOST:PORT")?;
    let mut bus = connect_gateway(addr).map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    for payload in [16u32, 1024, 16 * 1024] {
        match bus.request(&HostReq::IpcBench { payload, count }).map_err(|e| e.to_string())? {
            (HostRep::IpcBench { results }, _) => {
                for (node, rt) in results {
                    let s = summarize(&rt);
                    eprintln!("  MsgSend→MsgReply {node:<16} {payload:>6} B: p50 {:.1} µs, p99 {:.1} µs", s.p50_us, s.p99_us);
                    rows.push(serde_json::json!({ "node": node, "payloadBytes": payload, "roundTrip": s }));
                }
            }
            (other, _) => return Err(format!("bench: {other:?}")),
        }
    }
    write(&out, &serde_json::json!({ "count": count, "results": rows }))
}

/// One summary of a results directory (written by code/tools/qnx/hil.sh) for
/// the website (summary.json) and docs (a Markdown table on stdout).
fn cmd_summary(args: &[String]) -> Result<(), String> {
    let dir = arg(args, "--dir").ok_or("--dir docs/results/qnx")?;
    let qnx: Run = read(&format!("{dir}/qnx_run.json"))?;
    let linux: Run = read(&format!("{dir}/linux_run.json"))?;
    let report: serde_json::Value = read(&format!("{dir}/compare.json"))?;
    let bench: serde_json::Value = read(&format!("{dir}/bench.json"))?;
    let closed: Option<serde_json::Value> = read(&format!("{dir}/closed_loop_report.json")).ok();
    let (tq, tl) = (timing(&qnx), timing(&linux));
    let summary = serde_json::json!({
        "qnx": { "os": qnx.os, "timing": tq },
        "linux": { "os": linux.os, "timing": tl },
        "openLoop": {
            "pass": report["pass"],
            "sameInput": report["same_input"],
            "radarIdentical": report["radar"]["identical"], "radarEstimates": report["radar"]["estimates_a"],
            "eventsIdentical": report["events_a_vs_b"]["matched"],
            "eventsUnmatched": report["events_a_vs_b"]["only_a"].as_array().map_or(0, Vec::len)
                + report["events_a_vs_b"]["only_b"].as_array().map_or(0, Vec::len),
            "modesEqual": report["modes_equal"],
            "modeChanges": qnx.resim.modes.len(),
        },
        "messagePassing": bench["results"],
        "closedLoop": closed,
        "notes": [
            "QNX SDP 8.0 in QEMU with TCG emulation (no KVM on this host): behaviour is exact, timing is not target-hardware timing.",
            "ipc = MsgSend→MsgReply round trip measured in the gateway, including the node's handler; node = time inside the handler.",
        ],
    });
    write(&format!("{dir}/summary.json"), &summary)?;
    // "–" where a run has no samples (an in-process run has no message passing).
    let cell = |s: &Summary, v: f64| if s.n == 0 { "–".to_string() } else { format!("{v:.0}") };
    let row = |name: &str, q: &Summary, l: &Summary| {
        format!("| {name} | {} | {} | {} | {} |", cell(q, q.p50_us), cell(q, q.p99_us), cell(l, l.p50_us), cell(l, l.p99_us))
    };
    println!("| per call, µs | QNX p50 | QNX p99 | Linux p50 | Linux p99 |");
    println!("|---|---|---|---|---|");
    println!("{}", row("radar DSP in node", &tq.radar_node, &tl.radar_node));
    println!("{}", row("radar MsgSend round trip", &tq.radar_ipc, &tl.radar_ipc));
    println!("{}", row("care rules in node", &tq.care_node, &tl.care_node));
    println!("{}", row("care MsgSend round trip", &tq.care_ipc, &tl.care_ipc));
    println!("{}", row("mission tick in node", &tq.robot_node, &tl.robot_node));
    println!("{}", row("mission MsgSend round trip", &tq.robot_ipc, &tl.robot_ipc));
    eprintln!("wrote {dir}/summary.json");
    Ok(())
}

fn print_match(m: &vigil_hil::closed_loop::ClosedLoopMatch) {
    let at = |t: Option<f32>| t.map_or("never".to_string(), |t| format!("{t:.2} s"));
    eprintln!(
        "events {}/{} equal; breathing {}/{} identical (max Δ {:.2e} bpm); robot max Δ {:.2e} m over {} frames (first > 1 mm: {}); \
         perceived states {} mismatches over {} frames (first output difference: {})",
        m.events_equal, m.events_a, m.breathing_identical, m.breathing_a, m.breathing_max_abs_diff_bpm,
        m.robot_max_position_diff_m, m.frames_compared, at(m.first_robot_divergence_t),
        m.perceived_state_mismatches, m.perception_frames, at(m.first_perception_divergence_t)
    );
    eprintln!("alarm episodes {} vs {}: {}", m.episodes_a, m.episodes_b, if m.episodes_equal { "equal" } else { "DIFFERENT" });
    eprintln!("room-node insights: {}", if m.insights_equal { "equal" } else { "DIFFERENT" });
    for line in &m.event_mismatches {
        eprintln!("  event mismatch {line}");
    }
}

/// Two recordings of the world (vigil_record or closed-loop output: X.json and
/// X_perception.json each) compared as the closed loop compares its runs.
fn cmd_compare_recordings(args: &[String]) -> Result<bool, String> {
    use vigil_hil::closed_loop::{compare, ClosedLoopRun};
    let files: Vec<&String> = args.iter().skip(2).take_while(|a| !a.starts_with("--")).collect();
    let [a_path, b_path] = files[..] else { return Err("compare-recordings A.json B.json".into()) };
    let load = |p: &str| -> Result<ClosedLoopRun, String> {
        let perception = perception_path(p).ok_or("recordings end in .json or .json.gz")?;
        Ok(ClosedLoopRun { recording: read(p)?, perception: read(&perception)?, perception_timing: None, insights: None, wall_s: 0.0 })
    };
    let m = compare(&load(a_path)?, &load(b_path)?);
    print_match(&m);
    if let Some(out) = arg(args, "--out") {
        write(&out, &m)?;
    }
    eprintln!("recordings: {}", if m.pass { "SAME" } else { "DIFFERENT" });
    Ok(m.pass)
}

/// The fall response's standoff replayed on recorded nights (vigil_hil::standoff):
/// every apartment recording in each DIR, with its perception file beside it.
fn cmd_standoff(args: &[String]) -> Result<(), String> {
    use vigil_hil::standoff::{apartment_recordings, night};
    let out = arg(args, "--out").ok_or("--out REPORT.json")?;
    let every: usize = arg(args, "--every").map(|s| s.parse().map_err(|e| format!("--every: {e}"))).transpose()?.unwrap_or(1);
    // Every argument after the subcommand that is not a flag or its value.
    let mut dirs: Vec<&String> = Vec::new();
    let mut k = 2;
    while k < args.len() {
        if ["--out", "--every"].contains(&args[k].as_str()) {
            k += 2;
        } else {
            dirs.push(&args[k]);
            k += 1;
        }
    }
    if dirs.is_empty() {
        return Err("standoff --out REPORT.json [--every N] DIR...".into());
    }
    let mut nights = Vec::new();
    // Apartment recordings with no perception file beside them (fixtures/recordings keeps
    // only apartment 1's): listed, not replayed.
    let mut unpaired = Vec::new();
    for dir in &dirs {
        for path in apartment_recordings(std::path::Path::new(dir.as_str())).map_err(|e| format!("{dir}: {e}"))? {
            let p = path.display().to_string();
            let perception = perception_path(&p).ok_or("recordings end in .json or .json.gz")?;
            if !std::path::Path::new(&perception).exists() {
                eprintln!("{p}: no perception file beside it ({perception}): not replayed");
                unpaired.push(p);
                continue;
            }
            let n = night(&read(&p)?, &read(&perception)?, every).map_err(|e| format!("{p}: {e}"))?;
            eprintln!("{p}: {} floor frames, {} dispatches", n.floor_frames, n.dispatches);
            nights.push((dir.to_string(), n));
        }
    }
    println!("| run | apartment | recorded: set off, share notes | floor frames | dispatches | none: notes | room node: axis, notes | as if lying: axis, notes | true axis: axis, notes |");
    println!("|---|---|---|---|---|---|---|---|---|");
    for (dir, n) in &nights {
        let v = |k: usize| n.variants.get(k).map_or("-".to_string(), |t| format!("{}, {}", t.with_axis, t.share_notes));
        let none = n.variants.first().map_or("-".to_string(), |t| t.share_notes.to_string());
        println!("| {dir} | {} | {}, {} | {} | {} | {none} | {} | {} | {} |", n.apartment, n.recorded_set_off, n.recorded_share_notes, n.floor_frames, n.dispatches, v(1), v(2), v(3));
    }
    // Per night and head source: the planned standoffs (least, median, most).
    let three = |x: Option<[f32; 3]>, d: usize| x.map_or("-".to_string(), |x| format!("{:.d$} / {:.d$} / {:.d$}", x[0], x[1], x[2]));
    println!();
    println!("| run | apartment | head | dispatches | set off | with axis | share notes | cannot reach | share | chest as planned (m) | true chest (m) |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|");
    for (dir, n) in &nights {
        for t in &n.variants {
            let share = three(t.share_min.zip(t.share_median).zip(t.share_max).map(|((a, b), c)| [a, b, c]), 3);
            println!("| {dir} | {} | {:?} | {} | {} | {} | {} | {} | {share} | {} | {} |", n.apartment, t.head, t.dispatches, t.set_off, t.with_axis, t.share_notes, t.cannot_reach, three(t.chest_m, 2), three(t.true_chest_m, 2));
        }
    }
    if !unpaired.is_empty() {
        println!();
        println!("Not replayed (no perception file beside them): {}", unpaired.join(", "));
    }
    write(&out, &serde_json::json!({ "every": every, "dirs": dirs, "nights": nights, "notReplayed": unpaired }))
}

const CARER_DISTANCE_USAGE: &str = "carer-distance [--within R...] [--out REPORT.json] RECORDING";

/// A radius as given (printed so) and its value, m.
type Radius = (String, f32);

/// `carer-distance`'s recording, its radii (every number after `--within`, m, each above
/// zero) and `--out`.
fn carer_distance_args(args: &[String]) -> Result<(String, Vec<Radius>, Option<String>), String> {
    let (mut recording, mut radii, mut out) = (None, Vec::new(), None);
    let mut k = 2;
    while k < args.len() {
        match args[k].as_str() {
            "--out" => {
                out = Some(args.get(k + 1).ok_or(CARER_DISTANCE_USAGE)?.clone());
                k += 2;
            }
            "--within" => {
                let given = radii.len();
                k += 1;
                while let Some(r) = args.get(k).and_then(|a| a.parse::<f32>().ok()) {
                    if !(r.is_finite() && r > 0.0) {
                        return Err(format!("--within {}: a radius is a number of metres above zero", args[k]));
                    }
                    radii.push((args[k].clone(), r));
                    k += 1;
                }
                if radii.len() == given {
                    return Err(format!("--within needs a radius ({CARER_DISTANCE_USAGE})"));
                }
            }
            a if a.starts_with("--") => return Err(format!("unknown flag {a} ({CARER_DISTANCE_USAGE})")),
            a => {
                if recording.replace(a.to_string()).is_some() {
                    return Err(format!("one recording ({CARER_DISTANCE_USAGE})"));
                }
                k += 1;
            }
        }
    }
    Ok((recording.ok_or(CARER_DISTANCE_USAGE)?, radii, out))
}

/// How near a carer was to the resident while she was on the floor, by the recording's truth
/// (vigil_hil::carer_distance): one row per state the nearest carer was in, then all of them.
fn cmd_carer_distance(args: &[String]) -> Result<(), String> {
    use vigil_hil::carer_distance::{floor_frames, FloorFrame};
    let (path, radii, out) = carer_distance_args(args)?;
    let c = floor_frames(&read(&path)?)?;
    let span = c.frames.first().zip(c.frames.last()).map_or(String::new(), |(a, b)| format!(" (t {:.1} to {:.1} s)", a.t, b.t));
    println!("{}: {} on the floor in {} recorded frames{span}, a carer in {} of them", c.recording, c.resident, c.frames.len(), c.with_carer());
    let mut states = Vec::new();
    for s in c.frames.iter().filter_map(|f| f.carer_state) {
        if !states.contains(&s) {
            states.push(s);
        }
    }
    let row = |label: String, fs: Vec<&FloorFrame>| {
        let three = vigil_hil::standoff::spread(fs.iter().filter_map(|f| f.nearest_m).collect()).map_or("-".to_string(), |x| format!("{:.2} / {:.2} / {:.2}", x[0], x[1], x[2]));
        let within: String = radii.iter().map(|&(_, r)| format!(" {} |", fs.iter().filter(|f| f.within(r)).count())).collect();
        println!("| {label} | {} | {three} |{within}", fs.len());
    };
    println!();
    println!("| nearest carer | frames | distance (m): least / median / most |{}", radii.iter().map(|(given, _)| format!(" within {given} m |")).collect::<String>());
    println!("|---|---|---|{}", "---|".repeat(radii.len()));
    for s in &states {
        row(format!("{s:?}"), c.frames.iter().filter(|f| f.carer_state == Some(*s)).collect());
    }
    row("any".into(), c.frames.iter().filter(|f| f.carer.is_some()).collect());
    row("none in the frame".into(), c.frames.iter().filter(|f| f.carer.is_none()).collect());
    if let Some(out) = out {
        // Each radius as the number given (an f32 would widen 1.4 to 1.399999976158142).
        let within: Vec<_> = radii.iter().map(|(given, r)| serde_json::json!({ "m": given.parse::<f64>().ok(), "frames": c.within(*r) })).collect();
        write(&out, &serde_json::json!({ "recording": path, "floorFrames": c.frames.len(), "withCarer": c.with_carer(), "within": within, "carerDistance": c }))?;
        eprintln!("wrote {out}");
    }
    Ok(())
}

/// The whole world in closed loop, product in-process and in the node processes; compare.
fn cmd_closed_loop(args: &[String]) -> Result<bool, String> {
    use vigil_hil::closed_loop;
    let spec = arg(args, "--bus").ok_or("--bus tcp:HOST:PORT")?;
    let addr = spec.strip_prefix("tcp:").ok_or("closed-loop needs --bus tcp:HOST:PORT")?.to_string();
    let out_dir = arg(args, "--out-dir").ok_or("--out-dir DIR")?;
    let duration: f32 = arg(args, "--duration").map(|s| s.parse().map_err(|e| format!("--duration: {e}"))).transpose()?.unwrap_or(420.0);
    // The apartment whose product runs on the nodes (1-based, as the home numbers them).
    let apartment: usize = arg(args, "--apartment").map(|s| s.parse().map_err(|e| format!("--apartment: {e}"))).transpose()?.unwrap_or(1);
    let slot = apartment.checked_sub(1).ok_or("--apartment is 1-based")?;
    let mut cfg = vigil_wing::WingConfig { duration_s: duration, ..vigil_wing::WingConfig::default() };
    if let Some(m) = arg(args, "--model") {
        cfg.perception_model = m.into();
    }
    let node_model = arg(args, "--model-on-node");
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("{out_dir}: {e}"))?;
    eprintln!("closed loop, {duration} s of the home: apartment {apartment}'s product in-process");
    let local = closed_loop::run(Box::new(LocalBus::default()), cfg.clone(), slot);
    eprintln!("  {} events in {:.1} s wall", local.recording.events.len(), local.wall_s);
    let (bus, os, dropped) = open_bus(&spec)?;
    eprintln!("closed loop, {duration} s of the home: apartment {apartment}'s product in the node processes ({os}) via {addr}");
    let remote_cfg = vigil_wing::WingConfig { perception_model_on_node: node_model.map(Into::into), ..cfg };
    let remote = closed_loop::run(bus, remote_cfg, slot);
    eprintln!("  {} events in {:.1} s wall", remote.recording.events.len(), remote.wall_s);
    for (name, r) in [("local", &local), ("qnx", &remote)] {
        write(&format!("{out_dir}/closed_loop_{name}.json"), &r.recording)?;
        write(&format!("{out_dir}/closed_loop_{name}_perception.json"), &r.perception)?;
        // Its measured timing beside it: on the nodes' bus, the node's own inference times.
        if let Some(timing) = &r.perception_timing {
            write(&format!("{out_dir}/closed_loop_{name}_perception_timing.json"), timing)?;
        }
    }
    let m = closed_loop::compare(&local, &remote);
    print_match(&m);
    let report = serde_json::json!({
        "durationS": duration, "nodesOs": os, "reconnects": reconnects(&dropped), "localWallS": local.wall_s, "qnxWallS": remote.wall_s, "match": m,
    });
    write(&format!("{out_dir}/closed_loop_report.json"), &report)?;
    eprintln!("closed loop: {}", if m.pass { "PASS" } else { "FAIL" });
    Ok(m.pass)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let result = match args.get(1).map(String::as_str) {
        Some("summary") => cmd_summary(&args).map(|_| true),
        Some("closed-loop") => cmd_closed_loop(&args).map(|pass| pass || !args.iter().any(|a| a == "--check")),
        Some("compare-recordings") => cmd_compare_recordings(&args).map(|same| same || !args.iter().any(|a| a == "--check")),
        Some("run") => cmd_run(&args).map(|_| true),
        Some("compare") => cmd_compare(&args).map(|pass| pass || !args.iter().any(|a| a == "--check")),
        Some("bench") => cmd_bench(&args).map(|_| true),
        Some("standoff") => cmd_standoff(&args).map(|_| true),
        Some("carer-distance") => cmd_carer_distance(&args).map(|_| true),
        _ => Err("usage: vigil_hil run|compare|bench … (see the file header)".into()),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("vigil_hil: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pinned gzip input hashes as the published QNX and Linux runs'
    /// input (docs/results/qnx, made from the plain JSON of the same night),
    /// so runs from the fixture compare equal to them.
    #[test]
    fn the_pinned_input_is_the_published_runs_input() {
        let root = fixtures::repo_root(env!("CARGO_MANIFEST_DIR"));
        let json = fixtures::read_json_bytes(&fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::HIL_INPUT)).unwrap();
        for name in ["qnx_run.json", "linux_run.json"] {
            let run: Run = read(&root.join("docs/results/qnx").join(name).display().to_string()).unwrap();
            assert_eq!(fnv1a64(&json), run.input_fnv1a64, "{name}");
        }
    }

    /// compare-recordings reads gzipped recordings as they are published, each
    /// with the perception file of the same form beside it.
    #[test]
    fn recordings_compare_plain_or_gzipped() {
        assert_eq!(perception_path("d/closed_loop_qnx.json").as_deref(), Some("d/closed_loop_qnx_perception.json"));
        assert_eq!(perception_path("d/closed_loop_qnx.json.gz").as_deref(), Some("d/closed_loop_qnx_perception.json.gz"));
        assert_eq!(perception_path("d/closed_loop_qnx.txt"), None);
        // The HIL's own input is gzip: read gives its JSON, as the fixtures reader does.
        let gz = fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::HIL_INPUT);
        let plain: serde_json::Value = serde_json::from_slice(&fixtures::read_json_bytes(&gz).unwrap()).unwrap();
        assert_eq!(read::<serde_json::Value>(&gz.display().to_string()).unwrap(), plain);
    }

    /// carer-distance takes one recording, every number after `--within` as a radius
    /// (above zero, kept as given for the table) and `--out`, in any order.
    #[test]
    fn carer_distance_takes_one_recording_its_radii_and_an_output() {
        let args = |rest: &str| carer_distance_args(&["vigil_hil", "carer-distance"].iter().copied().chain(rest.split_whitespace()).map(String::from).collect::<Vec<_>>());
        let r = |given: &str, m: f32| (given.to_string(), m);
        assert_eq!(args("--within 1.4 1.0 r.json.gz"), Ok(("r.json.gz".into(), vec![r("1.4", 1.4), r("1.0", 1.0)], None)));
        assert_eq!(args("r.json --out o.json --within 2"), Ok(("r.json".into(), vec![r("2", 2.0)], Some("o.json".into()))));
        assert_eq!(args("r.json"), Ok(("r.json".into(), vec![], None)));
        for bad in ["", "--within r.json", "--within 0 r.json", "--within -1 r.json", "--within nan r.json", "a.json b.json", "r.json --out", "r.json --every 5"] {
            assert!(args(bad).is_err(), "{bad:?}");
        }
    }
}
