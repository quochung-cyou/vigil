//! Run the room node's perception again over a wing night's recorded
//! frames: each camera period's frame rendered by the apartment's ceiling
//! camera as the night did (vigil-world `CeilingCamera`: the same layout,
//! sensors, sensor model and seed), through the room node's perception
//! node (vigil-nodes, product code). The world does not change (the robot
//! moved as it did that night); only what the room node makes of the same
//! frames. Scoring and development use only: a perception change measured
//! on the same frames before and after (`vigil_robot_stream --walker-error`).
//!
//!   vigil_reperceive --recording DIR/wing_night_apt-N.json --out OUT_perception.json
//!                    [--model PATH] [--from S] [--to S] [--walker-cells]
//!                    [--walker-estimator auto|fit|centroid] [--place-bounds FILE]
//!                    [--move-walker DX DY] [--walker-trace]
//!                    [--also-place-bounds FILE OUT ...]
//!                    [--save-outputs FILE | --outputs FILE] [--also-centroid-raw OUT]
//!                    [--join-by-fit] [--place-rows-at-rest]
//!   vigil_reperceive --check         self-test of the walker trace (no model or recording)
//!
//! `--save-outputs FILE` keeps every frame's network outputs (vigil_wing::
//! net_outputs); `--outputs FILE` replays them in place of the render and the
//! inference, for the same recording and model: a post-processing change
//! measured on the very outputs a full run gave, without its cost.
//!
//! Each OUT gets its measured timing beside it (OUT_perception_timing.json,
//! vigil-contract `PerceptionTiming`); OUT itself holds no wall-clock time.
//!
//! The perceiver is started as the room node starts it (vigil-nodes
//! `PerceptionNode::configure`: the model, the calibration, the room, the
//! exits). `--walker-estimator` picks the walker estimate to report (vigil-
//! perception `WalkerEstimator`; centroid alone measures the place bounds),
//! and `--place-bounds` provisions the installation's table as a night does.
//! `--also-place-bounds FILE OUT` adds a perceiver provisioned with another
//! table, fed the same frames' network outputs: two tables compared for one
//! render and inference.
//!
//! `--walker-cells` prints, per frame, the walker's pixels in the render
//! (its class) and the network cells they fall in, beside the walker the
//! network reported (its cells and box): what of the aid the camera could
//! see against what the network marked.
//!
//! `--walker-trace` prints, per frame, every walker region the network
//! marked before any tracking, hold or place (its cells, how many hold the
//! true walker's pixels, the render's class over the rest, where it lies on
//! the walker plane and how far from the truth), beside what the perceiver
//! reported: whether a wrong walker estimate is the network's or the
//! perceiver's.
//!
//! `--config NAME` runs every perceiver with the named configuration
//! (`base_config`); without it, the shipped `PerceptionConfig::default()`
//! (Part E5's R+P since E5.4). `cell` is Part E3's cell; `companion` the
//! cell with the companion rule on (vigil-perception `companion_fix` at the
//! population's stature, Part E4's C1); `placement` the cell with the
//! placement check (`placement_fix`, Part E5's R+P, the shipped default).

use std::path::PathBuf;
use vigil_contract::{FrameTiming, PerceptionRecording, PerceptionTiming, Recording};
use vigil_perception::spec::{PAD_TOP, STRIDE};
use vigil_perception::RoomContext;
use vigil_wing::sim::WingConfig;
use vigil_world::camera_node::{CeilingCamera, Variation};

/// How far a moved walker (`--move-walker`) must stay from other furniture
/// and the walls, m [D: a walker set down beside furniture, not in it].
const MOVE_CLEAR_M: f32 = 0.02;

/// The label of `--also-centroid-raw`'s perceiver among the extra ones.
const RAW_CENTROID: &str = "(the centroid estimate, no table)";

/// One frame's walker as the network and the perceiver saw it (scoring only):
/// the true walker (the recording's object) and how many of its pixels the
/// render shows; every walker region the network marked, before tracking
/// (its cells, how many of them hold the true walker's pixels, the render's
/// most common class over the rest, its centroid on the walker plane and how
/// far that is from the truth); and what the perceiver reported.
fn trace_walker(
    t: f32,
    truth: Option<[f32; 2]>,
    img: &vigil_optics::render::Image,
    walkers: &[vigil_perception::decode::Region],
    calib: &vigil_perception::calib::Calibration,
    reported: Option<([f32; 2], Option<f32>)>,
) -> String {
    use vigil_optics::scene::Class;
    use vigil_perception::spec::GRID_W;
    // The render's classes over one network cell.
    let classes = |c: usize| {
        let (gx, gy) = (c % GRID_W, c / GRID_W);
        let mut n = [0usize; Class::ALL.len()];
        for dy in 0..STRIDE {
            let Some(j) = (gy * STRIDE + dy).checked_sub(PAD_TOP) else { continue };
            for dx in 0..STRIDE {
                let i = gx * STRIDE + dx;
                if i < img.width && j < img.px.len() / img.width {
                    n[img.px[j * img.width + i].class as usize] += 1;
                }
            }
        }
        n
    };
    let walker_px = img.px.iter().filter(|p| p.class == Class::Walker as u8).count();
    let mut s = format!(
        "t {t:.1} s: true walker at {} ({walker_px} px)",
        truth.map_or("none".into(), |p| format!("({:.2}, {:.2})", p[0], p[1]))
    );
    for (k, r) in walkers.iter().enumerate() {
        let mut on_walker = 0;
        let mut rest = [0usize; Class::ALL.len()];
        for &c in &r.cells {
            let n = classes(c);
            if n[Class::Walker as usize] > 0 {
                on_walker += 1;
            } else {
                for (a, b) in rest.iter_mut().zip(n) {
                    *a += b;
                }
            }
        }
        let other = (0..rest.len()).filter(|&i| rest[i] > 0).max_by_key(|&i| rest[i]).map_or("-".into(), |i| format!("{:?}", Class::ALL[i]));
        let at = calib.plane_point(r.centroid_px[0] as f64, r.centroid_px[1] as f64, vigil_perception::WALKER_Z_M);
        let off = match (at, truth) {
            (Some(a), Some(t)) => format!("{:.2} m from the truth", (a[0] - t[0]).hypot(a[1] - t[1])),
            _ => "-".into(),
        };
        let at = at.map_or("off the plane".into(), |a| format!("({:.2}, {:.2})", a[0], a[1]));
        s += &format!("; region {k}: {} cells, {on_walker} on the walker, else mostly {other}, at {at}, {off}", r.cells.len());
    }
    if walkers.is_empty() {
        s += "; no walker region";
    }
    s += &match reported {
        Some((p, b)) => format!("; reported ({:.2}, {:.2}) {}", p[0], p[1], b.map_or("no bound".into(), |b| format!("± {b:.2} m"))),
        None => "; reported none".into(),
    };
    s
}

/// `--check`: the walker trace on a synthetic frame (no model, no recording).
/// Two 2 × 2-cell walker regions on the network's grid: one over the
/// render's walker pixels, one over floor; the trace counts the first's
/// cells on the walker, names the floor under the second, and prints the
/// reported estimate. Err with what differs.
fn self_check() -> Result<(), String> {
    use vigil_optics::render::{Image, Pixel};
    use vigil_optics::scene::Class;
    use vigil_perception::spec::{GRID_H, GRID_W, SEG_WALKER};
    let (w, h) = (GRID_W * STRIDE, GRID_H * STRIDE - PAD_TOP);
    let px = |class: Class| Pixel { signal_e: 0.0, moon_e: 0.0, range_m: 1.0, class: class as u8 };
    let mut img = Image { width: w, height: h, px: vec![px(Class::Floor); w * h] };
    let mut labels = vec![0u8; GRID_W * GRID_H];
    // Walker region at cells (40..42, 20..22), floor region at (60..62, 20..22).
    for (gx0, on_walker) in [(40usize, true), (60, false)] {
        for gy in 20..22 {
            for gx in gx0..gx0 + 2 {
                labels[gy * GRID_W + gx] = SEG_WALKER as u8;
                if on_walker {
                    for dy in 0..STRIDE {
                        for dx in 0..STRIDE {
                            img.px[(gy * STRIDE + dy - PAD_TOP) * w + gx * STRIDE + dx] = px(Class::Walker);
                        }
                    }
                }
            }
        }
    }
    let regions = vigil_perception::decode::regions(&labels, SEG_WALKER, 1);
    let calib = vigil_perception::calib::Calibration::from_hfov(320, 180, 102.0, [4.38, 0.12, 2.36], [-0.62, 0.55, -0.56]);
    let s = trace_walker(1.0, Some([2.0, 2.0]), &img, &regions, &calib, Some(([2.1, 2.0], Some(0.3))));
    let want = ["(64 px)", "4 cells, 4 on the walker", "4 cells, 0 on the walker, else mostly Floor", "reported (2.10, 2.00) ± 0.30 m"];
    match want.iter().find(|w| !s.contains(**w)) {
        None => Ok(()),
        Some(w) => Err(format!("the trace lacks {w:?}: {s}")),
    }
}

/// How far `fp` is clear of `other`: the largest margin, to 1 mm and at
/// most 2 m, by which `fp` can grow (vigil-perception-lab `rects_overlap`)
/// without meeting it; 0 if they overlap.
fn clearance(fp: &vigil_perception_lab::sampler::Rect, other: &vigil_perception_lab::sampler::Rect) -> f32 {
    use vigil_perception_lab::sampler::rects_overlap;
    let (mut lo, mut hi) = (0.0f32, 2.0f32);
    if rects_overlap(fp, other, lo) {
        return 0.0;
    }
    if !rects_overlap(fp, other, hi) {
        return hi;
    }
    while hi - lo > 1e-3 {
        let mid = (lo + hi) / 2.0;
        if rects_overlap(fp, other, mid) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    lo
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--check") {
        match self_check() {
            Ok(()) => {
                println!("vigil_reperceive --check: ok");
                return;
            }
            Err(e) => {
                eprintln!("vigil_reperceive --check: {e}");
                std::process::exit(1);
            }
        }
    }
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let need = |flag: &str| {
        value(flag).unwrap_or_else(|| {
            eprintln!("{flag} is required (see the header of vigil_reperceive.rs)");
            std::process::exit(2)
        })
    };
    let fail = |e: String| -> ! {
        eprintln!("vigil_reperceive: {e}");
        std::process::exit(1)
    };
    let walker_cells = args.iter().any(|a| a == "--walker-cells");
    let walker_trace = args.iter().any(|a| a == "--walker-trace");
    let recording = PathBuf::from(need("--recording"));
    let out = PathBuf::from(need("--out"));
    let cfg = WingConfig::default();
    let model = value("--model").map(PathBuf::from).unwrap_or_else(|| cfg.perception_model.clone());
    let (from, to) = (
        value("--from").map_or(0.0, |v| v.parse::<f32>().expect("--from: seconds")),
        value("--to").map_or(f32::INFINITY, |v| v.parse::<f32>().expect("--to: seconds")),
    );
    let bytes = std::fs::read(&recording).unwrap_or_else(|e| fail(format!("{}: {e}", recording.display())));
    let rec: Recording = serde_json::from_slice(&bytes).unwrap_or_else(|e| fail(format!("{}: {e}", recording.display())));
    // The night's camera seed (vigil-world World::with_bus: the apartment World's seed + 3): as
    // the recording states it, else (recordings made before it did) the default wing's seed for
    // the apartment's number.
    let apt = rec.meta.apartment.as_ref().unwrap_or_else(|| fail("not a wing apartment recording: no meta.apartment".into()));
    let world_seed = apt.world_seed.unwrap_or_else(|| cfg.apartment_seed(apt.number as usize - 1));
    let seed = world_seed + 3;
    let camera = CeilingCamera::new(&rec.layout, &rec.robot, &rec.sensors, seed, Variation::default()).unwrap_or_else(|e| fail(e));
    let p = vigil_world::apartment::build().places;
    let unprovisioned = RoomContext::from_layout(&rec.layout, p.standing_at_bed, p.mattress_m);
    // `--place-bounds FILE`: the installation's measured bounds (vigil_world::place_bounds), as a night
    // provisions them: the recording's apartment gets its own rows too (D-30's rule 3, N), held to it.
    let provision = |table: &str| {
        let t = vigil_world::place_bounds::PlaceBounds::load(std::path::Path::new(table)).unwrap_or_else(|e| fail(e));
        provisioned(&unprovisioned, &t, &apt.id, &p).unwrap_or_else(|e| fail(format!("{table}: {e}")))
    };
    let room = value("--place-bounds").map_or_else(|| unprovisioned.clone(), |t| provision(&t));
    // `--also-place-bounds FILE OUT` (repeatable): one more perceiver, provisioned with FILE,
    // fed the same network outputs frame by frame, written to OUT. Its frames are what a run
    // of its own with `--place-bounds FILE` gives (`Perceiver::perceive` is the model's run,
    // then `perceive_outputs`); only its timing differs, the inference being shared. It saves
    // the render and the inference.
    let mut also: Vec<(String, PathBuf)> = args
        .iter()
        .enumerate()
        .filter(|(_, a)| a.as_str() == "--also-place-bounds")
        .map(|(i, _)| match (args.get(i + 1), args.get(i + 2)) {
            (Some(t), Some(o)) if !t.starts_with("--") && !o.starts_with("--") => (t.clone(), PathBuf::from(o)),
            _ => fail("--also-place-bounds FILE OUT".into()),
        })
        .collect();
    // `--also-centroid-raw OUT`: one more perceiver, the centroid estimate alone and no table
    // (what `vigil_robot_stream --place-bounds` measures a table on), fed the same frames'
    // network outputs, written to OUT: a table's measuring run from the same render.
    if let Some(i) = args.iter().position(|a| a == "--also-centroid-raw") {
        match args.get(i + 1) {
            Some(o) if !o.starts_with("--") => also.push((RAW_CENTROID.into(), PathBuf::from(o))),
            _ => fail("--also-centroid-raw OUT".into()),
        }
    }
    // The room node's perceiver as its node starts it (vigil-nodes PerceptionNode::configure:
    // load, then the exits), in the configuration the flags give (`perception_config`).
    let pcfg = perception_config(&args).unwrap_or_else(|e| fail(e));
    let net = vigil_perception::Model::load(&model).unwrap_or_else(|e| fail(e));
    let info = vigil_perception::ModelInfo::for_model(&model).unwrap_or_else(|e| fail(e));
    let mut node = in_the_recordings_frame(vigil_perception::Perceiver::with_config(net, info, camera.calibration(), room, pcfg));
    node.set_exits(vigil_perception::room_exits(&rec.layout, p.standing_at_bed));
    let spec = node.spec();
    type Frames = (Vec<vigil_contract::PerceptionFrame>, Vec<FrameTiming>);
    let mut extra: Vec<(vigil_perception::Perceiver, PathBuf, Frames)> = also
        .iter()
        .map(|(table, out)| {
            let net = vigil_perception::Model::load(&model).unwrap_or_else(|e| fail(e));
            let info = vigil_perception::ModelInfo::for_model(&model).unwrap_or_else(|e| fail(e));
            let (room, cfg) = if table == RAW_CENTROID {
                let mut c = pcfg;
                c.walker.estimator = vigil_perception::WalkerEstimator::Centroid;
                (unprovisioned.clone(), c)
            } else {
                (provision(table), pcfg)
            };
            let mut n = in_the_recordings_frame(vigil_perception::Perceiver::with_config(net, info, camera.calibration(), room, cfg));
            n.set_exits(vigil_perception::room_exits(&rec.layout, p.standing_at_bed));
            (n, out.clone(), (Vec::new(), Vec::new()))
        })
        .collect();
    // The camera's frames: every `camera_dt` of the night (the recording keeps `apt_frame_dt`).
    let every = (cfg.camera_dt / cfg.apt_frame_dt).round().max(1.0) as usize;
    // `--move-walker DX DY`: the walker's recorded pose moved by (DX, DY) m in
    // every frame rendered: a perception test with a moved pose in the same
    // scene, not a simulated night. Refused unless the moved footprint (the
    // reference walker's, vigil-hw `walkers::WALKER`) is clear of every other
    // piece of the layout's furniture and of the walls by `MOVE_CLEAR_M`.
    let moved = args.iter().position(|a| a == "--move-walker").map(|i| {
        let n = |k: usize| args.get(i + k).and_then(|v| v.parse::<f32>().ok()).unwrap_or_else(|| fail("--move-walker DX DY: metres".into()));
        [n(1), n(2)]
    });
    if let Some(d) = moved {
        use vigil_perception_lab::sampler::Rect;
        let half = vigil_perception::walker::WalkerModel::of(&vigil_hw::walkers::WALKER).half;
        // Everything the moved walker must stay clear of: the other furniture and the walls.
        let mut others: Vec<(String, Rect)> = rec.layout.furniture.iter().filter(|f| f.kind != vigil_contract::FurnitureKind::Walker).map(|f| (format!("{} ({:?})", f.id, f.kind), Rect::of(f))).collect();
        others.extend(rec.layout.walls.iter().map(|w| {
            let (dx, dy) = (w.b[0] - w.a[0], w.b[1] - w.a[1]);
            (format!("wall {}", w.id), Rect { c: [(w.a[0] + w.b[0]) / 2.0, (w.a[1] + w.b[1]) / 2.0], half: [dx.hypot(dy) / 2.0, w.thickness_m / 2.0], yaw: dy.atan2(dx) })
        }));
        let mut poses: Vec<([f32; 2], f32)> = rec.frames.iter().filter(|f| f.t >= from && f.t <= to).filter_map(|f| f.objects.iter().find(|o| o.id == "walker").map(|o| (o.position, o.yaw_rad))).collect();
        poses.dedup();
        for (p, yaw) in &poses {
            let at = [p[0] + d[0], p[1] + d[1]];
            let footprint = Rect { c: at, half: [half[0] as f32, half[1] as f32], yaw: *yaw };
            let (gap, nearest) = others.iter().map(|(name, r)| (clearance(&footprint, r), name)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or_else(|| fail("the layout has no furniture or walls".into()));
            if gap < MOVE_CLEAR_M {
                fail(format!("{}: --move-walker {} {}: the walker at ({:.2}, {:.2}) is {gap:.3} m from {nearest}, under {MOVE_CLEAR_M} m", recording.display(), d[0], d[1], at[0], at[1]));
            }
            println!("{}: walker moved by ({:+.3}, {:+.3}) m to ({:.2}, {:.2}): {gap:.3} m clear of the nearest, {nearest} (at least {MOVE_CLEAR_M} m)", recording.display(), d[0], d[1], at[0], at[1]);
        }
    }
    // `--save-outputs FILE`: every frame's network outputs, kept for `--outputs FILE`
    // (vigil_wing::net_outputs). `--outputs FILE`: those outputs replace the render and the
    // inference, frame for frame (the same model, refused otherwise); the walker trace, the
    // walker cells and a moved walker need the render, so they are refused with it.
    let model_sha = vigil_optics::stream::sha256_hex(&std::fs::read(&model).unwrap_or_else(|e| fail(format!("{}: {e}", model.display()))));
    let header = vigil_wing::net_outputs::Header { model_sha256: model_sha.clone(), recording: rec.meta.id.clone() };
    let mut save = value("--save-outputs").map(|p| {
        let file = std::fs::File::create(&p).unwrap_or_else(|e| fail(format!("{p}: {e}")));
        vigil_wing::net_outputs::Writer::new(std::io::BufWriter::with_capacity(1 << 22, file), &header).unwrap_or_else(|e| fail(format!("{p}: {e}")))
    });
    let mut replay = value("--outputs").map(|p| {
        if walker_trace || walker_cells || moved.is_some() {
            fail("--outputs replays the network outputs: --walker-trace, --walker-cells and --move-walker need the render".into());
        }
        let file = std::fs::File::open(&p).unwrap_or_else(|e| fail(format!("{p}: {e}")));
        let r = vigil_wing::net_outputs::Reader::new(std::io::BufReader::with_capacity(1 << 22, file)).unwrap_or_else(|e| fail(format!("{p}: {e}")));
        if r.header != header {
            fail(format!("{p}: made with {:?}, this run is {header:?}", r.header));
        }
        r
    });
    let mut frames = Vec::new();
    let mut timing = Vec::new();
    let t0 = std::time::Instant::now();
    for (index, f) in rec.frames.iter().step_by(every).enumerate() {
        if f.t < from || f.t > to {
            continue;
        }
        if let Some(r) = replay.as_mut() {
            let out = r.frame_at(f.t).unwrap_or_else(|e| fail(e));
            let start = std::time::Instant::now();
            let frame = node.perceive_outputs(f.t, &out);
            timing.push(FrameTiming { t: frame.t, latency_ms: start.elapsed().as_secs_f32() * 1000.0 });
            for (n, _, (frames, timing)) in extra.iter_mut() {
                let own = std::time::Instant::now();
                let g = n.perceive_outputs(f.t, &out);
                timing.push(FrameTiming { t: g.t, latency_ms: own.elapsed().as_secs_f32() * 1000.0 });
                frames.push(g);
            }
            frames.push(frame);
            continue;
        }
        let shifted;
        let f = match moved {
            Some(d) => {
                let mut g = f.clone();
                for o in g.objects.iter_mut().filter(|o| o.id == "walker") {
                    o.position = [o.position[0] + d[0], o.position[1] + d[1]];
                }
                shifted = g;
                &shifted
            }
            None => f,
        };
        let capture = camera.capture(f, index as u32);
        let (frame, latency_ms) = if walker_trace || !extra.is_empty() || save.is_some() {
            // The same inference the perceiver would run, once, for the trace and every perceiver.
            let start = std::time::Instant::now();
            let out = node.model().run(&capture.pixels).unwrap_or_else(|e| fail(format!("t = {:.1} s: {e}", f.t)));
            let run_ms = start.elapsed().as_secs_f32() * 1000.0;
            let frame = node.perceive_outputs(f.t, &out);
            let latency_ms = start.elapsed().as_secs_f32() * 1000.0;
            if let Some(s) = save.as_mut() {
                s.frame(f.t, &out).unwrap_or_else(|e| fail(format!("--save-outputs: {e}")));
            }
            for (n, _, (frames, timing)) in extra.iter_mut() {
                let own = std::time::Instant::now();
                let g = n.perceive_outputs(f.t, &out);
                timing.push(FrameTiming { t: g.t, latency_ms: run_ms + own.elapsed().as_secs_f32() * 1000.0 });
                frames.push(g);
            }
            if walker_trace {
                let dec = vigil_perception::decode::decode_with(&out, &node.config().decode);
                let truth = f.objects.iter().find(|o| o.id == "walker").map(|o| o.position);
                let reported = frame.walker.as_ref().and_then(|w| w.position.map(|p| (p, w.position_error_m)));
                println!("{}", trace_walker(f.t, truth, &capture.image, &dec.walkers, node.calibration(), reported));
            }
            (frame, latency_ms)
        } else {
            node.perceive_timed(&vigil_perception::IrFrame { t: f.t, pixels: &capture.pixels }).unwrap_or_else(|e| fail(format!("t = {:.1} s: {e}", f.t)))
        };
        timing.push(FrameTiming { t: frame.t, latency_ms });
        if walker_cells {
            // Scoring only: the walker's pixels in the render (its class), on the network's cell grid.
            let img = &capture.image;
            let mut cells = std::collections::BTreeSet::new();
            let mut pixels = 0usize;
            for (k, px) in img.px.iter().enumerate() {
                if px.class == vigil_optics::scene::Class::Walker as u8 {
                    pixels += 1;
                    let (i, j) = (k % img.width, k / img.width);
                    cells.insert(((j + PAD_TOP) / STRIDE, i / STRIDE));
                }
            }
            let net = frame.walker.as_ref().map(|w| (w.area_px as usize / (STRIDE * STRIDE), w.bbox_px));
            println!("t {:.1} s: walker truly {pixels} px in {} cells; the network's walker {net:?}", f.t, cells.len());
        }
        frames.push(frame);
    }
    let n = frames.len();
    if let Some(s) = save {
        s.finish().unwrap_or_else(|e| fail(format!("--save-outputs: {e}")));
    }
    // The perception to OUT, its measured timing beside it (output::timing_beside).
    let write = |out: &PathBuf, spec: vigil_contract::PerceptionSpec, (frames, timing): Frames| {
        let id = rec.meta.id.clone();
        let json = |path: &PathBuf, bytes: Result<Vec<u8>, serde_json::Error>| {
            std::fs::write(path, bytes.unwrap_or_else(|e| fail(e.to_string()))).unwrap_or_else(|e| fail(format!("{}: {e}", path.display())))
        };
        json(out, serde_json::to_vec(&PerceptionRecording { recording: id.clone(), spec, frames }));
        json(&vigil_wing::output::timing_beside(out), serde_json::to_vec(&PerceptionTiming { recording: id, frames: timing }));
    };
    write(&out, spec, (frames, timing));
    println!("{}: {n} camera frames through {} in {:.1} s -> {}", recording.display(), model.display(), t0.elapsed().as_secs_f64(), out.display());
    for ((n, out, frames), (table, _)) in extra.into_iter().zip(&also) {
        let k = frames.0.len();
        write(&out, n.spec(), frames);
        println!("{}: the same {k} frames' network outputs, provisioned with {table} -> {}", recording.display(), out.display());
    }
}

/// A perceiver for the recording's frames: the recording is in the
/// apartment's own frame, where its walker place bounds were measured, so
/// its room frame is the identity (vigil-perception `set_room_frame`, ledger
/// N-55).
fn in_the_recordings_frame(mut p: vigil_perception::Perceiver) -> vigil_perception::Perceiver {
    p.set_room_frame(vigil_perception::RoomFrame::IDENTITY);
    p
}

/// `unprovisioned` provisioned with `table` for apartment `apartment_id` of layout places `p`, as
/// a night provisions its room node (vigil-world `World`, no commissioning): the shared rows, the
/// apartment's own rows after them (`PlaceBounds::for_room`), the elsewhere bound and the gate.
/// Err: a row of the apartment's own that is not held to its room (`PlaceBounds::hold_rooms`),
/// which a night refuses too.
fn provisioned(unprovisioned: &RoomContext, table: &vigil_world::place_bounds::PlaceBounds, apartment_id: &str, p: &vigil_world::apartment::Places) -> Result<RoomContext, String> {
    let (held, dropped) = table.hold_rooms(apartment_id, &vigil_world::place_bounds::aid_places(p), p.standing_at_bed);
    if !dropped.is_empty() {
        let at: Vec<String> = dropped.iter().map(|u| format!("{} at {:?}", u.place, u.at)).collect();
        return Err(format!("its rows for {apartment_id} at {} are not nearest the room's standing point", at.join(", ")));
    }
    let mut room = unprovisioned.clone();
    (room.aid_place_bounds, room.aid_elsewhere_bound_m) = held.for_room(apartment_id);
    room.aid_place_gate = held.room_gate();
    Ok(room)
}

/// The configurations `--config` names, in the order the refusal lists them.
const CONFIGS: [&str; 3] = ["cell", "companion", "placement"];

/// The perception configuration `--config NAME` names (none: the shipped
/// `PerceptionConfig::default()`, Part E5's R+P since E5.4), each at the
/// pinned population stature `POPULATION_STATURE_M`:
/// - `cell`: Part E3's cell (vigil-perception `n44_fix_with` with F7's reach);
/// - `companion`: the cell with the companion rule on (`companion_fix`, Part E4's C1);
/// - `placement`: the cell with the placement check (`placement_fix`, Part E5's R+P).
/// Any other name is refused with the list (`CONFIGS`).
fn base_config(name: Option<&str>) -> Result<vigil_perception::PerceptionConfig, String> {
    let Some(name) = name else { return Ok(vigil_perception::PerceptionConfig::default()) };
    let h = || vigil_perception::POPULATION_STATURE_M.ok_or_else(|| format!("--config {name}: the population stature is not pinned"));
    match name {
        "cell" => Ok(vigil_perception::n44_fix_with(h()?, vigil_perception::F7_RETURN_BATHROOM_M)),
        "companion" => Ok(vigil_perception::companion_fix(h()?)),
        "placement" => Ok(vigil_perception::placement_fix(h()?)),
        o => Err(format!("--config {o}: no such configuration; one of {}", CONFIGS.join(", "))),
    }
}

/// Every perceiver's configuration from the command line `args`: `--config NAME`
/// (`base_config`, default the shipped default), with `--walker-estimator auto|fit|centroid`
/// (default auto) and the walker rules' flags below.
fn perception_config(args: &[String]) -> Result<vigil_perception::PerceptionConfig, String> {
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let mut pcfg = base_config(value("--config").as_deref())?;
    pcfg.walker.estimator = match value("--walker-estimator").as_deref() {
        None | Some("auto") => vigil_perception::WalkerEstimator::Auto,
        Some("fit") => vigil_perception::WalkerEstimator::Fit,
        Some("centroid") => vigil_perception::WalkerEstimator::Centroid,
        Some(o) => return Err(format!("--walker-estimator {o}: auto, fit or centroid")),
    };
    // `--join-by-fit`: join the walker's pieces when one pose explains them all
    // (vigil-perception `WalkerConfig::join_by_fit`, `walker::join_pieces`).
    pcfg.walker.join_by_fit = args.iter().any(|a| a == "--join-by-fit");
    // `--hold-seated M_S`: a seated person near the held walker grows its bound by M_S m/s
    // instead of releasing it (vigil-perception `WalkerConfig::hold_seated_m_s`).
    if let Some(v) = value("--hold-seated") {
        pcfg.walker.hold_seated_m_s = v.parse().map_err(|_| format!("--hold-seated {v}: m/s"))?;
    }
    // `--place-rows-at-rest`: a place's row only while the tracked walker is at rest (D-30's
    // rule 2, K1: vigil-perception `WalkerConfig::place_rows_at_rest`).
    pcfg.walker.place_rows_at_rest = args.iter().any(|a| a == "--place-rows-at-rest");
    Ok(pcfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_perception_lab::sampler::Rect;

    /// The tool's perceiver locates the walker in the recording's own frame,
    /// the apartment's (N-55): its room frame is the identity.
    #[test]
    fn the_perceiver_of_a_recording_is_in_the_apartments_own_frame() {
        let p = in_the_recordings_frame(vigil_wing::test_support::apartment_perceiver());
        assert_eq!(p.room_frame(), vigil_perception::RoomFrame::IDENTITY);
    }

    /// The walker trace's self-test (`--check`) passes.
    #[test]
    fn the_walker_trace_tells_walker_cells_from_floor() {
        self_check().unwrap();
    }

    /// Two boxes 0.10 m apart are 0.10 m clear (to 1 mm), touching or
    /// overlapping ones 0, and ones farther than 2 m apart stop at 2 m.
    #[test]
    fn the_clearance_is_the_gap_to_the_nearest_box() {
        let a = Rect { c: [0.0, 0.0], half: [0.3, 0.2], yaw: 0.0 };
        let b = |x: f32| Rect { c: [x, 0.0], half: [0.5, 0.5], yaw: 0.0 };
        assert!((clearance(&a, &b(0.9)) - 0.10).abs() <= 1e-3, "{}", clearance(&a, &b(0.9)));
        assert_eq!(clearance(&a, &b(0.6)), 0.0);
        assert_eq!(clearance(&a, &b(5.0)), 2.0);
    }

    /// `--config`: no flag is the shipped `PerceptionConfig::default()`, which
    /// is `placement` (Part E5's R+P); `cell` is Part E3's cell; `companion` is
    /// `companion_fix` at the population's stature (the cell with the
    /// companion rule at C1's values and nothing else changed); and an
    /// unknown name is refused with the names.
    #[test]
    fn the_config_flag_names_the_cell_and_the_companion_rule() {
        use vigil_perception::{CompanionRule, IdentityConfig, PerceptionConfig, COMPANION_RULE, POPULATION_STATURE_M};
        let h = POPULATION_STATURE_M.unwrap();
        assert_eq!(base_config(None), Ok(PerceptionConfig::default()));
        assert_eq!(base_config(Some("placement")), Ok(PerceptionConfig::default()));
        assert_eq!(base_config(Some("cell")), Ok(vigil_perception::n44_fix_with(h, vigil_perception::F7_RETURN_BATHROOM_M)));
        let c = base_config(Some("companion")).unwrap();
        assert_eq!(c, vigil_perception::companion_fix(h));
        assert_eq!(c.identity.companion, COMPANION_RULE);
        assert_eq!(Ok(PerceptionConfig { identity: IdentityConfig { companion: CompanionRule::OFF, ..c.identity }, ..c }), base_config(Some("cell")));
        let refused = base_config(Some("c1")).unwrap_err();
        assert!(refused.contains("c1") && CONFIGS.iter().all(|n| refused.contains(n)), "{refused}");
    }

    /// `--place-rows-at-rest` (D-30's rule 2, K1) turns on
    /// `WalkerConfig::place_rows_at_rest` and nothing else, wherever it stands
    /// among the other flags; without it, K1 is off, as the shipped default is.
    #[test]
    fn the_place_rows_at_rest_flag_turns_k1_on_and_nothing_else() {
        use vigil_perception::{PerceptionConfig, WalkerConfig};
        let args = |more: &[&str]| -> Vec<String> { ["vigil_reperceive", "--recording", "r.json", "--out", "o.json"].iter().chain(more).map(|a| a.to_string()).collect() };
        let off = perception_config(&args(&[])).unwrap();
        assert!(!off.walker.place_rows_at_rest, "without the flag, K1 off");
        assert!(!PerceptionConfig::default().walker.place_rows_at_rest, "the shipped default has K1 off");
        let on = perception_config(&args(&["--place-rows-at-rest"])).unwrap();
        assert_eq!(on, PerceptionConfig { walker: WalkerConfig { place_rows_at_rest: true, ..off.walker }, ..off }, "the flag sets K1's field alone");
        let among = perception_config(&args(&["--join-by-fit", "--place-rows-at-rest", "--walker-estimator", "centroid"])).unwrap();
        assert!(among.walker.place_rows_at_rest && among.walker.join_by_fit, "among other flags");
        assert_eq!(among.walker.estimator, vigil_perception::WalkerEstimator::Centroid);
        assert!(!perception_config(&args(&["--join-by-fit"])).unwrap().walker.place_rows_at_rest, "another flag leaves K1 off");
        assert_eq!(perception_config(&args(&["--walker-estimator", "x"])), Err("--walker-estimator x: auto, fit or centroid".into()));
    }

    /// `--place-bounds` (D-30's rule 3, N off by default): the deployed table, which has no
    /// room rows, provisions every apartment's room node exactly as before this row (the
    /// shared rows as `for_room` gave them, the elsewhere bound and the gate), so the
    /// perceiver, and with it every output byte, is unchanged. A table with apt-1's own
    /// night-spot row gives it to apt-1 alone, after the shared rows; every other room is
    /// provisioned as by the deployed table. A room row not nearest the standing point is
    /// refused for its room, as a night refuses it, and changes nothing for the others.
    #[test]
    fn a_table_s_room_rows_go_to_their_room_alone_and_none_change_nothing() {
        use vigil_world::place_bounds::{PlaceBounds, RoomRows, NIGHT_SPOT};
        let apt = vigil_world::apartment::build();
        let p = apt.places;
        let unprovisioned = RoomContext::from_layout(&apt.layout, p.standing_at_bed, p.mattress_m);
        let deployed = PlaceBounds::load(&PlaceBounds::path()).expect("the deployed table");
        assert!(deployed.rooms.is_empty(), "the deployed table has no room rows");
        // The provisioning before this row: `for_room`'s body as it was, the shared rows alone.
        let before = |t: &PlaceBounds| {
            let mut room = unprovisioned.clone();
            room.aid_place_bounds = t
                .places
                .iter()
                .filter_map(|r| {
                    let c = r.correction_m.unwrap_or([0.0, 0.0]);
                    r.at.map(|a| [a[0], a[1], r.bound_m, c[0], c[1]])
                })
                .collect();
            room.aid_elsewhere_bound_m = Some(t.elsewhere.bound_m);
            room.aid_place_gate = t.room_gate();
            room
        };
        let ids: Vec<String> = (1..=8).map(|n| format!("apt-{n}")).collect();
        for id in &ids {
            assert_eq!(provisioned(&unprovisioned, &deployed, id, &p), Ok(before(&deployed)), "{id}: as before");
        }
        let spot = [p.standing_at_bed[0], p.standing_at_bed[1] - 0.40];
        let mut row = deployed.places[0].clone();
        (row.name, row.at, row.correction_m, row.bound_m) = (NIGHT_SPOT.1.into(), Some(spot), Some([-0.1, -0.2]), 0.05);
        let with = |row: &vigil_world::place_bounds::PlaceBound| {
            let mut t = deployed.clone();
            t.rooms.push(RoomRows { apartment_id: "apt-1".into(), places: vec![row.clone()], fit_nights: Vec::new(), rule: String::new(), generator: String::new() });
            t
        };
        let n = with(&row);
        let mut own = before(&deployed);
        own.aid_place_bounds.push([spot[0], spot[1], 0.05, -0.1, -0.2]);
        assert_eq!(provisioned(&unprovisioned, &n, "apt-1", &p), Ok(own), "apt-1: the shared rows, then its own");
        for id in &ids[1..] {
            assert_eq!(provisioned(&unprovisioned, &n, id, &p), Ok(before(&deployed)), "{id}: another room's row is not given");
        }
        let mut stale = row.clone();
        stale.at = Some(p.aid_bedside);
        let s = with(&stale);
        let err = provisioned(&unprovisioned, &s, "apt-1", &p).unwrap_err();
        assert!(err.contains("apt-1") && err.contains(NIGHT_SPOT.1), "{err}");
        assert_eq!(provisioned(&unprovisioned, &s, "apt-2", &p), Ok(before(&deployed)), "apt-2 is provisioned as before");
    }
}
