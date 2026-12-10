//! The robot's camera streams of a recording, for the website: the D435
//! depth and silhouette videos, the head camera while its shutter is open,
//! the D435 point cloud, and a provenance manifest.json (crate
//! vigil_world::robot_stream; docs/ROBOT_SENSORS.md).
//!
//!   vigil_robot_stream --recording R.json --perception R_perception.json --out DIR
//!                      [--cloud-every N] [--no-head] [--ffmpeg PATH]
//!   vigil_robot_stream --check DIR [--ffmpeg PATH]   verify a written directory
//!   vigil_robot_stream --walker-error R.json R_perception.json [R2.json R2_perception.json ...]
//!       the room node's walker estimate against the true aid, per recording
//!       and pooled: frames, p50, p95, p99, max (m), wherever the robot is
//!   vigil_robot_stream --aid-reach R.json R_perception.json [...]
//!       the care rules' "aid out of reach" call on what the room node
//!       perceived against the truth: per frame, and at each change to the bed edge
//!   vigil_robot_stream --walker-diff A_perception.json B_perception.json
//!       two perception runs over the same frames (e.g. two renderers or code
//!       versions): frames with the same walker position, and how far apart
//!       the others are
//!   vigil_robot_stream --aid-decisions [--from S] [--to S] [--every S] [--settle S] [--walker-offset DX DY] [--at-bed-edge] R.json R_perception.json [...]
//!       the care rules' "aid out of reach" decision as if the resident sat up
//!       on the bed edge: every S (1 s) after the first S (10 s) of the window,
//!       or at each perceived sit-up (--at-bed-edge); judged on the true aid
//!       (moved by --walker-offset, as vigil_reperceive --move-walker moved
//!       it): false alerts and misses, with no bound and with the stated one
//!   vigil_robot_stream --walker-track [--from S] [--to S] [--frames] [--by-place] R.json R_perception.json [...]
//!       the walker estimate against the true aid in every frame, at rest
//!       and moving apart: error p50/p99, and how often the error is within
//!       the bound the room node stated; --frames prints each frame;
//!       --by-place splits the frames at rest by the aid place the aid truly
//!       stands at. (The walker no longer jumps, #79: the night check of its
//!       moves is vigil-wing's vigil_motion_check.)
//!   vigil_robot_stream --place-bounds --correct parking|bedside|standing|none [...] [--standing-row] [--place-rows-at-rest] --fit R P [...] --held-out R P [...] [--same-scenes R P ...] [--write FILE]
//!       the walker bound at each aid place: the fit nights' p99. What it covers is
//!       reported, never used to set it: on held-out nights that share no frame with
//!       the fit nights (vigil_contract::split), and apart, labelled "(i) same scenes,
//!       fresh sensor noise", on --same-scenes nights that share their world frames.
//!       --correct names the places whose steady error is taken off (the others state
//!       the uncorrected bound); --write the table the installation is provisioned with.
//!       A place (or elsewhere) the fit nights have no frames for has no p99: the tool
//!       refuses, naming it, and writes nothing (vigil_world::place_bounds::fit_rows).
//!       [--gate MIN_CELLS PERSON_GAP_PX] (D-30): a place's row only for the frame's one
//!       walker region of at least MIN_CELLS cells with no reported person's box within
//!       PERSON_GAP_PX of it; every other frame is the elsewhere row's, covered against the
//!       bound the room node states with it (vigil_world::place_bounds::Gate, row_frames,
//!       consistent_row). [--held-out-moved DX DY R P] (repeatable): a held-out recording
//!       re-perceived with its walker drawn moved (vigil_reperceive --move-walker), truth moved alike.
//!       [--standing-row] (D-30's rule 2, K2): a row at the room's standing point too, after the
//!       aid places, with the same radius and fit rule (--correct may then name standing); an
//!       estimate within the radius of more than one place is the nearest one's, an exact tie
//!       the one first in the table (vigil_world::place_bounds::table_places)
//!       [--place-rows-at-rest] (D-30's rule 2, K1): each row's coverage counted on the frames
//!       the room node gives it with a place's row only for a walker at rest, against the bound
//!       it states then (vigil_world::place_bounds::given_row, given_coverage); the fit is the same
//!   vigil_robot_stream --place-frames [--table FILE] [--frames] --split NAME R P [R P ...] [--split ...]
//!       every at-rest frame of runs with no table, by where its raw estimate lies and where
//!       the aid truly stands, against the table's rows (vigil_world::place_frames)
//!   vigil_robot_stream --night-spot-rows --base TABLE --fit R P [R P ...] --write FILE
//!       (D-30's rule 3, candidate N) per fit recording's room, its night spot (where its
//!       walker is truly still, nearest the standing point) and that spot's row, fitted on that
//!       recording alone by the TABLE command's rule; written as TABLE with those rows as each
//!       room's own (vigil_world::place_bounds::night_spot, fit_night_spot, RoomRows). A room
//!       under 50 fit frames there is named and gets no row
//!   vigil_robot_stream --shared-frames --of R [R ...] --against R [R ...]
//!       print only: how many of each --of recording's world frames are an --against
//!       recording's of its apartment, by the TABLE command's split check (vigil_contract::split)

use std::path::PathBuf;
use vigil_world::robot_stream::{self, Options};

/// A file as the printout names it (vigil-provenance's rule for a recorded path): its path in the
/// tree this code was built from, or its last component when it lies outside, never a machine's
/// folders.
fn shown(path: &str) -> String {
    vigil_provenance::recorded_path(path)
}

/// This run's command as a table or a manifest records it: `vigil_robot_stream` and its arguments
/// by the same rule (vigil-provenance `recorded_command`), whatever the binary's file is called.
fn recorded(args: &[String]) -> String {
    vigil_provenance::recorded_command(std::iter::once("vigil_robot_stream".to_string()).chain(args[1..].iter().cloned()))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|a| a == "--aid-decisions") {
        let mut rest = &args[2..];
        let (mut from, mut to, mut every, mut settle, mut offset, mut at_bed_edge) = (f32::NEG_INFINITY, f32::INFINITY, 1.0f32, 10.0f32, [0.0f32; 2], false);
        loop {
            let num = |k: usize| rest.get(k).and_then(|v| v.parse::<f32>().ok()).expect("a number");
            match rest.first().map(String::as_str) {
                Some("--from") => from = num(1),
                Some("--to") => to = num(1),
                Some("--every") => every = num(1),
                Some("--settle") => settle = num(1),
                Some("--walker-offset") => {
                    offset = [num(1), num(2)];
                    rest = &rest[3..];
                    continue;
                }
                Some("--at-bed-edge") => {
                    at_bed_edge = true;
                    rest = &rest[1..];
                    continue;
                }
                _ => break,
            }
            rest = &rest[2..];
        }
        if rest.is_empty() || rest.len() % 2 != 0 {
            eprintln!("--aid-decisions takes recording and perception files in pairs");
            std::process::exit(2);
        }
        let cfg = vigil_world::demo_home::care_config("resident-1", true, &vigil_world::apartment::build());
        let stand = vigil_world::apartment::build().places.standing_at_bed;
        let line = |what: &str, s: (usize, usize, usize, usize)| {
            format!("{what}: within reach {} (false alerts {}), out of reach {} (misses {})", s.0, s.1, s.2, s.3)
        };
        let mut all = Vec::new();
        for pair in rest.chunks(2) {
            let (rec, perc) = robot_stream::read_recording_pair(&PathBuf::from(&pair[0]), &PathBuf::from(&pair[1])).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1)
            });
            let in_window: Vec<f32> = perc.frames.iter().map(|f| f.t).filter(|t| *t >= from && *t <= to).collect();
            let times: Vec<f32> = if at_bed_edge {
                use vigil_core::state::PersonState as S;
                perc.frames
                    .windows(2)
                    .filter(|w| w[1].t >= from && w[1].t <= to && w[1].resident_state == S::SittingOnBedEdge && matches!(w[0].resident_state, S::LyingInBed | S::SittingInBed))
                    .map(|w| w[1].t)
                    .collect()
            } else {
                let start = in_window.first().copied().unwrap_or(0.0) + settle;
                let end = in_window.last().copied().unwrap_or(0.0);
                (0..).map(|k| start + k as f32 * every).take_while(|t| *t <= end).collect()
            };
            let d = robot_stream::aid_decisions(&rec, &perc, stand, offset, &times);
            for x in &d {
                println!(
                    "  {} t {:.1} s: truly {:.2} m; perceived {}",
                    shown(&pair[1]),
                    x.t,
                    x.true_m,
                    x.est_m.map_or("no estimate".to_string(), |e| format!("{e:.2} m {}", x.bound_m.map_or("no bound".to_string(), |b| format!("± {b:.2} m"))))
                );
            }
            println!("{}: {}; {}", shown(&pair[1]), line("no bound", robot_stream::aid_decision_score(&cfg, &d, false)), line("stated bound", robot_stream::aid_decision_score(&cfg, &d, true)));
            all.extend(d);
        }
        println!("pooled: {}; {}", line("no bound", robot_stream::aid_decision_score(&cfg, &all, false)), line("stated bound", robot_stream::aid_decision_score(&cfg, &all, true)));
        return;
    }
    if args.get(1).is_some_and(|a| a == "--walker-track") {
        let mut rest = &args[2..];
        let (mut from, mut to, mut frames, mut by_place) = (f32::NEG_INFINITY, f32::INFINITY, false, false);
        loop {
            match rest.first().map(String::as_str) {
                Some("--from") => from = rest.get(1).and_then(|v| v.parse().ok()).expect("--from: seconds"),
                Some("--to") => to = rest.get(1).and_then(|v| v.parse().ok()).expect("--to: seconds"),
                Some("--frames") => {
                    frames = true;
                    rest = &rest[1..];
                    continue;
                }
                Some("--by-place") => {
                    by_place = true;
                    rest = &rest[1..];
                    continue;
                }
                _ => break,
            }
            rest = &rest[2..];
        }
        if rest.is_empty() || rest.len() % 2 != 0 {
            eprintln!("--walker-track takes recording and perception files in pairs");
            std::process::exit(2);
        }
        let summary = |w: &[robot_stream::WalkerTrack]| {
            let e: Vec<f32> = w.iter().map(|x| x.error_m).collect();
            let q = |p| robot_stream::quantile(&e, p).unwrap_or(f32::NAN);
            let (within, stated, none) = robot_stream::bound_coverage(w);
            format!(
                "{} frames, error p50 {:.3}, p99 {:.3}, max {:.3} m; within the stated bound {within} of {stated} ({:.1} %), {none} without one",
                w.len(),
                q(0.5),
                q(0.99),
                q(1.0),
                100.0 * within as f64 / stated.max(1) as f64
            )
        };
        let mut all = Vec::new();
        for pair in rest.chunks(2) {
            let (rec, perc) = robot_stream::read_recording_pair(&PathBuf::from(&pair[0]), &PathBuf::from(&pair[1])).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1)
            });
            let track: Vec<_> = robot_stream::walker_track(&rec, &perc).into_iter().filter(|w| w.t >= from && w.t <= to).collect();
            if frames {
                for w in &track {
                    println!(
                        "t {:.1} s: aid ({:.2}, {:.2}){} robot {:.2} m; estimate ({:.2}, {:.2}), error {:.3} m, bound {}",
                        w.t,
                        w.aid[0],
                        w.aid[1],
                        if w.moving { " moving," } else { "," },
                        w.robot_m,
                        w.estimate[0],
                        w.estimate[1],
                        w.error_m,
                        w.bound_m.map_or("none".into(), |b| format!("{b:.3} m"))
                    );
                }
            }
            let (moving, still): (Vec<_>, Vec<_>) = track.iter().copied().partition(|w| w.moving);
            println!("{}: at rest {}; moving {}", shown(&pair[0]), summary(&still), summary(&moving));
            all.extend(track);
        }
        let (moving, still): (Vec<_>, Vec<_>) = all.iter().copied().partition(|w| w.moving);
        println!("pooled: at rest {}; moving {}", summary(&still), summary(&moving));
        if by_place {
            // At rest, by where the aid truly is: within AID_PLACE_NEAR_M of one of the
            // installation's aid places, else elsewhere.
            let p = vigil_world::apartment::build().places;
            let places = vigil_world::place_bounds::aid_places(&p);
            let near = vigil_perception::AID_PLACE_NEAR_M;
            let [parking, bedside] = vigil_world::place_bounds::AID_PLACE_NAMES;
            for (k, name) in [parking, bedside, "elsewhere"].iter().enumerate() {
                let at = |w: &&robot_stream::WalkerTrack| places.iter().position(|q| (q[0] - w.aid[0]).hypot(q[1] - w.aid[1]) <= near).unwrap_or(2) == k;
                let group: Vec<_> = still.iter().filter(at).copied().collect();
                println!("pooled at rest, {name}: {}", summary(&group));
            }
        }
        return;
    }
    if args.get(1).is_some_and(|a| a == "--place-frames") {
        place_frames(&args[2..]);
        return;
    }
    if args.get(1).is_some_and(|a| a == "--walker-diff") {
        let (Some(a), Some(b)) = (args.get(2), args.get(3)) else {
            eprintln!("--walker-diff A_perception.json B_perception.json");
            std::process::exit(2)
        };
        let read = |p: &String| {
            robot_stream::read_perception(&PathBuf::from(p)).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1)
            })
        };
        let (pa, pb) = (read(a), read(b));
        if pa.spec.model_sha256 != pb.spec.model_sha256 {
            println!("note: the two runs used different models ({:?} and {:?})", pa.spec.model_sha256, pb.spec.model_sha256);
        }
        let d = robot_stream::walker_diff(&robot_stream::walker_positions(&pa), &robot_stream::walker_positions(&pb));
        let q = |p| robot_stream::quantile(&d.apart_m, p).unwrap_or(0.0);
        println!(
            "{} frames in both: {} identical, {} apart (p50 {:.3}, p99 {:.3}, max {:.3} m), {} with a walker in one run only, {} in neither",
            d.frames,
            d.identical,
            d.apart_m.len(),
            q(0.5),
            q(0.99),
            q(1.0),
            d.one_only,
            d.neither
        );
        return;
    }
    if args.get(1).is_some_and(|a| a == "--walker-error") {
        // Every frame with the aid at rest, wherever the robot is: the robot
        // plans on the room node's estimate everywhere.
        let files = &args[2..];
        if files.is_empty() || files.len() % 2 != 0 {
            eprintln!("--walker-error takes recording and perception files in pairs");
            std::process::exit(2);
        }
        // The error's size by quantile, and its mean vector (a bias, if any).
        let stats = |e: &[[f32; 2]]| {
            let v: Vec<f32> = e.iter().map(|d| d[0].hypot(d[1])).collect();
            let q = |p| robot_stream::quantile(&v, p).unwrap_or(f32::NAN);
            let n = e.len().max(1) as f32;
            let mean = [e.iter().map(|d| d[0]).sum::<f32>() / n, e.iter().map(|d| d[1]).sum::<f32>() / n];
            format!(
                "{} frames, p50 {:.3}, p95 {:.3}, p99 {:.3}, max {:.3} m, mean ({:+.3}, {:+.3}) m",
                v.len(),
                q(0.5),
                q(0.95),
                q(0.99),
                q(1.0),
                mean[0],
                mean[1]
            )
        };
        println!("frames: an estimate, the true aid at rest");
        let (mut all, mut with_estimate) = (Vec::new(), 0);
        for pair in files.chunks(2) {
            let (rec, perc) = robot_stream::read_recording_pair(&PathBuf::from(&pair[0]), &PathBuf::from(&pair[1]))
                .unwrap_or_else(|e| {
                    eprintln!("{e}");
                    std::process::exit(1)
                });
            let (e, n) = robot_stream::walker_estimate_errors(&rec, &perc);
            println!("{}: {} (of {n} with an estimate)", shown(&pair[0]), stats(&e));
            all.extend(e);
            with_estimate += n;
        }
        println!("pooled: {} (of {with_estimate} with an estimate)", stats(&all));
        return;
    }
    if args.get(1).is_some_and(|a| a == "--night-spot-rows") {
        night_spot_rows(&args);
        return;
    }
    if args.get(1).is_some_and(|a| a == "--shared-frames") {
        shared_frames(&args);
        return;
    }
    if args.get(1).is_some_and(|a| a == "--place-bounds") {
        // The room node's walker error at each of the installation's aid places,
        // fitted on one set of nights; what the fit's bound covers is reported on
        // held-out nights and, apart, on same-scene nights.
        let (Some(fit), Some(held)) = (args.iter().position(|a| a == "--fit"), args.iter().position(|a| a == "--held-out")) else {
            eprintln!("--place-bounds --correct parking|bedside|standing|none [...] [--standing-row] [--place-rows-at-rest] --fit R P [R P ...] --held-out R P [R P ...] [--same-scenes R P ...] [--write FILE]");
            std::process::exit(2)
        };
        // `--standing-row` (D-30's rule 2, K2): a row at the room's standing point too, after the
        // aid places, fitted by the same rule (vigil_world::place_bounds::table_places).
        let standing = args.iter().any(|a| a == "--standing-row");
        // `--place-rows-at-rest` (D-30's rule 2, K1): each row's coverage is counted on the frames
        // the room node gives it with a place's row only for a walker at rest (vigil-perception
        // `WalkerConfig::place_rows_at_rest`; vigil_world::place_bounds::given_row). The fit is the same.
        let rows_at_rest = args.iter().any(|a| a == "--place-rows-at-rest");
        // `--write FILE`: the table the installation is provisioned with (vigil_world::place_bounds).
        let write = args.iter().position(|a| a == "--write").and_then(|i| args.get(i + 1)).cloned();
        let end = |from: usize| args[from..].iter().position(|a| a.starts_with("--")).map_or(args.len(), |k| from + k);
        let (fit_files, held_plain) = (&args[fit + 1..end(fit + 1)], &args[held + 1..end(held + 1)]);
        // `--held-out-moved DX DY R P` (repeatable): a held-out recording re-perceived with its
        // walker drawn moved by (DX, DY) m (vigil_reperceive --move-walker), its truth moved alike.
        let moved_held: Vec<([f32; 2], [String; 2])> = args
            .iter()
            .enumerate()
            .filter(|(_, a)| a.as_str() == "--held-out-moved")
            .map(|(i, _)| {
                let v = |k: usize| args.get(i + k).cloned().unwrap_or_default();
                let n = |k: usize| v(k).parse::<f32>().unwrap_or_else(|_| {
                    eprintln!("--held-out-moved DX DY RECORDING PERCEPTION");
                    std::process::exit(2)
                });
                ([n(1), n(2)], [v(3), v(4)])
            })
            .collect();
        // Every held-out recording, moved or not: what the split check and the table's list take.
        let held_all: Vec<String> = held_plain.iter().cloned().chain(moved_held.iter().flat_map(|(_, p)| p.clone())).collect();
        let held_files = &held_all[..];
        // `--same-scenes R P ...`: nights of the fit nights' scenes with fresh sensor
        // noise (the scripted night with another seed). They share world frames with
        // the fit nights, so they are reported apart, labelled, and never set a bound.
        let same_files: &[String] = args.iter().position(|a| a == "--same-scenes").map_or(&[], |s| &args[s + 1..end(s + 1)]);
        // `--correct parking|bedside ...`: the places whose steady error is taken off; the
        // others state the uncorrected bound. Required, so the choice is always explicit.
        let corrected: Vec<String> = match args.iter().position(|a| a == "--correct") {
            Some(i) => args[i + 1..end(i + 1)].iter().filter(|a| a.as_str() != "none").cloned().collect(),
            None => {
                eprintln!("--place-bounds needs --correct with the places to correct (parking, bedside) or none");
                std::process::exit(2)
            }
        };
        // The `--correct` names of the table's place rows, in their order.
        let place_keys = vigil_world::place_bounds::table_keys(standing);
        if let Some(bad) = corrected.iter().find(|c| !place_keys.contains(&c.as_str())) {
            if !standing && bad == vigil_world::place_bounds::STANDING_PLACE.0 {
                eprintln!("--correct {bad}: the standing point has a row only with --standing-row");
            } else {
                eprintln!("--correct {bad}: {} or none", place_keys.join(", "));
            }
            std::process::exit(2);
        }
        // Out of sample, frame by frame (vigil-contract `split`): no held-out
        // frame may be one of the fitted ones. Nights of the same seeded
        // scenario are frame-identical until an errand makes them differ, so a
        // 300 s night can be the prefix of a fitted 600 s one.
        let keys = |files: &[String]| -> Vec<(String, vigil_contract::split::FrameKeys)> {
            files
                .iter()
                .step_by(2)
                .map(|f| {
                    let rec = robot_stream::read_recording(&PathBuf::from(f)).unwrap_or_else(|e| {
                        eprintln!("{e}");
                        std::process::exit(1)
                    });
                    (f.clone(), vigil_contract::split::FrameKeys::of(&rec))
                })
                .collect()
        };
        let (fit_keys, held_keys, same_keys) = (keys(fit_files), keys(held_files), keys(same_files));
        let shared_with_fit = |files: &[(String, vigil_contract::split::FrameKeys)]| -> Vec<String> {
            let mut shared = Vec::new();
            for (h, hk) in files {
                for (f, fk) in &fit_keys {
                    let n = vigil_contract::split::shared_frames(fk, hk);
                    if n > 0 {
                        shared.push(format!("{h}: {n} of its {} frames are {f}'s", hk.frames));
                    }
                }
            }
            shared
        };
        let shared = shared_with_fit(&held_keys);
        if !shared.is_empty() {
            eprintln!("held-out frames that are fitted frames (the split is not out of sample; nights of the same scenes go in --same-scenes):\n  {}", shared.join("\n  "));
            std::process::exit(1);
        }
        let same_shared = shared_with_fit(&same_keys);
        if !same_files.is_empty() {
            println!("(i) same scenes, fresh sensor noise: {} files, sharing world frames with the fit nights:\n  {}", same_files.len() / 2, if same_shared.is_empty() { "none".to_string() } else { same_shared.join("\n  ") });
        }
        let nights = |files: &[String]| -> Vec<vigil_world::place_bounds::NightRef> {
            files
                .iter()
                .step_by(2)
                .map(|f| vigil_world::place_bounds::NightRef::of(&PathBuf::from(f)))
                .collect::<Result<_, _>>()
                .unwrap_or_else(|e| {
                    eprintln!("{e}");
                    std::process::exit(1)
                })
        };
        let (fit_nights, held_nights, same_nights) = (nights(fit_files), nights(held_files), nights(same_files));
        let p = vigil_world::apartment::build().places;
        // The rows' names are the ones a commissioning run lists its places by; `place_keys`
        // holds their `--correct` names, in the same order.
        let places: Vec<(&str, [f32; 2])> = vigil_world::place_bounds::table_places(&p, standing).into_iter().map(|(_, name, at)| (name, at)).collect();
        let at: Vec<[f32; 2]> = places.iter().map(|x| x.1).collect();
        let near = vigil_perception::AID_PLACE_NEAR_M;
        let mut models = std::collections::BTreeSet::new();
        // Every at-rest frame's error by place, and those of the frames with
        // the resident getting up beside the aid (the care rule's moment).
        // `--gate MIN_CELLS PERSON_GAP_PX` (D-30): a place's row only for the walker as the
        // commissioning saw it there (vigil_world::place_bounds::Gate); every other frame is the
        // elsewhere row's, and its coverage is against the bound the room node states with it.
        let gate = args.iter().position(|a| a == "--gate").map(|i| {
            let n = |k: usize| args.get(i + k).and_then(|v| v.parse::<f32>().ok()).unwrap_or_else(|| {
                eprintln!("--gate MIN_CELLS PERSON_GAP_PX");
                std::process::exit(2)
            });
            vigil_world::place_bounds::Gate { min_cells: n(1) as usize, person_gap_px: n(2) }
        });
        let mut frames_of = |files: &[String], moved: [f32; 2]| -> Vec<vigil_world::place_bounds::RowFrame> {
            let mut all = Vec::new();
            for pair in files.chunks(2) {
                let (rec, perc) = robot_stream::read_recording_pair(&PathBuf::from(&pair[0]), &PathBuf::from(&pair[1])).unwrap_or_else(|e| {
                    eprintln!("{e}");
                    std::process::exit(1)
                });
                models.insert(perc.spec.model_sha256.clone());
                all.extend(vigil_world::place_bounds::row_frames(&rec, &perc, &at, near, gate, moved).unwrap_or_else(|e| {
                    eprintln!("{}: {e}", pair[0]);
                    std::process::exit(1)
                }));
            }
            all
        };
        let (fr, sr) = (frames_of(fit_files, [0.0, 0.0]), frames_of(same_files, [0.0, 0.0]));
        let mut hr = frames_of(held_plain, [0.0, 0.0]);
        for (d, pair) in &moved_held {
            hr.extend(frames_of(pair, *d));
        }
        // Each row's error vectors by the row the frames' evidence takes them to (all, and
        // those with the resident getting up beside the aid): what sets the rows.
        let by_row = |v: &[vigil_world::place_bounds::RowFrame]| (vigil_world::place_bounds::errors_by_row(v, places.len(), false), vigil_world::place_bounds::errors_by_row(v, places.len(), true));
        let (f, h, s) = (by_row(&fr), by_row(&hr), by_row(&sr));
        if models.len() != 1 {
            eprintln!("the perception files come from {} models ({models:?}): measure one model at a time", models.len());
            std::process::exit(1);
        }
        // The rows: the places, then elsewhere. A place named in `--correct` is corrected.
        let corrected_keys: Vec<&str> = corrected.iter().map(String::as_str).collect();
        let rows = vigil_world::place_bounds::rows_to_fit(&places, &place_keys, &corrected_keys, &f, &h, &s);
        // A row without fit frames has no bound: refused, by name, before anything is written.
        let mut table = vigil_world::place_bounds::fit_rows(&rows).unwrap_or_else(|e| {
            eprintln!("--place-bounds: {e}{}", write.as_ref().map_or(String::new(), |out| format!("; {out} not written")));
            std::process::exit(1)
        });
        if gate.is_some() || rows_at_rest {
            // Gated, the room node gives a place's row only to a frame whose corrected estimate
            // lies within the row's bound of the place (vigil_world::place_bounds::consistent_row),
            // and states with every other frame the farther of the elsewhere bound and its
            // fragment bound. With `--place-rows-at-rest` (K1) it gives a place's row only to a
            // walker at rest, and ungated it states with every other frame the elsewhere bound,
            // widened over the other regions when there are several (given_row, given_coverage).
            // What each row covers is measured on the frames the room node gives it, against the
            // bound it states then; that never sets a bound (the fit's p99).
            let (k, gated) = (places.len(), gate.is_some());
            let room: Vec<[f32; 5]> = table[..k].iter().map(|p| {
                let (a, c) = (p.at.expect("a place row"), p.correction_m.unwrap_or([0.0, 0.0]));
                [a[0], a[1], p.bound_m, c[0], c[1]]
            }).collect();
            let cover = |v: &[vigil_world::place_bounds::RowFrame], row: usize, up: bool, t: &vigil_world::place_bounds::PlaceBound| {
                let given: Vec<&vigil_world::place_bounds::RowFrame> =
                    v.iter().filter(|x| (!up || x.up) && vigil_world::place_bounds::given_row(x, &room, gated, rows_at_rest) == row).collect();
                vigil_world::place_bounds::given_coverage(&given, t.correction_m.unwrap_or([0.0, 0.0]), t.bound_m, row == k, gated)
            };
            let how = match (gated, rows_at_rest) {
                (true, false) => "gated",
                (true, true) => "gated, rows at rest",
                (false, _) => "rows at rest",
            };
            let why = match (gated, rows_at_rest) {
                (true, false) => "place check, fragment bounds",
                (true, true) => "place check, fragment bounds, K1's rest test",
                (false, _) => "K1's rest test, covering bounds",
            };
            for row in 0..=k {
                let t = table[row].clone();
                let fit_given = cover(&fr, row, false, &t);
                let r = &mut table[row];
                r.held_out = cover(&hr, row, false, &t);
                r.same_scenes = cover(&sr, row, false, &t);
                r.getting_up_fit = cover(&fr, row, true, &t);
                r.getting_up_held_out = cover(&hr, row, true, &t);
                r.getting_up_same_scenes = cover(&sr, row, true, &t);
                println!("  {how}, {}: the frames the room node gives it, against the bound it states ({why}): fit nights {}", t.name, fit_given.describe());
            }
        }
        println!(
            "walker error by where the estimate lies (within {near} m of a place); bound = the fit nights' p99, fitted on {} files; covered on {} held-out files and, apart, {} same-scene files:",
            fit_files.len() / 2,
            held_files.len() / 2,
            same_files.len() / 2
        );
        for (row, r) in table.iter().zip(&rows) {
            let (name, bound, c) = (&row.name, row.bound_m, row.correction_m.unwrap_or([0.0, 0.0]));
            let raw_fit_p99 = robot_stream::quantile(&robot_stream::residuals(r.fit, [0.0, 0.0]), 0.99).expect("fit_rows fits only rows with fit frames");
            println!(
                "  {name}: correction ({:+.3}, {:+.3}) m (uncorrected fit p99 {raw_fit_p99:.3} m); bound {bound:.3} m = the fit's p99 over {} frames; held out: {}; (i) same scenes, fresh sensor noise: {}",
                c[0],
                c[1],
                row.fit_frames,
                row.held_out.describe(),
                row.same_scenes.describe()
            );
            println!(
                "    where the care rule decides (the resident getting up beside it): fit {}; held out {}; (i) same scenes {}",
                row.getting_up_fit.describe(),
                row.getting_up_held_out.describe(),
                row.getting_up_same_scenes.describe()
            );
        }
        if let Some(out) = write {
            let elsewhere = table.pop().expect("the elsewhere row");
            let t = vigil_world::place_bounds::PlaceBounds {
                about: "A commissioning calibration of the room node's centroid walker estimate at the installation's aid places: per place, its steady error (the correction the room node takes off an estimate whose raw position lies there) and the bound it states with the corrected estimate; elsewhere a bound only. A real installation measures it per place with the walker placed there, and again whenever the camera moves. This one is measured on simulated nights with this perception model and the standard apartment's layout. Every split shares that apartment's layout and furniture and each resident's body (fixed by the resident id), so none covers other rooms or other bodies. The held-out nights (routine windows) share no frame with the fit nights (vigil_contract::split) and vary the routine and where the walker is left. The same-scene nights (the scripted night with other seeds) share the fit nights' world frames and vary the sensor noise only. A bound covers 99 % on the fit nights; what it covers on the other two splits is in each row and may be far less.".into(),
                model_sha256: models.into_iter().next().flatten().expect("the perception files state their model's sha256"),
                places: table,
                elsewhere,
                fit_nights,
                held_out_nights: held_nights,
                same_scenes_nights: same_nights,
                rule: vigil_world::place_bounds::rule_text_for(&corrected_keys, gate, standing, rows_at_rest),
                generator: recorded(&args),
                gate,
                rooms: Vec::new(),
            };
            std::fs::write(&out, serde_json::to_vec_pretty(&t).expect("json")).unwrap_or_else(|e| {
                eprintln!("{out}: {e}");
                std::process::exit(1)
            });
            println!("wrote {}", shown(&out));
        }
        return;
    }
    if args.get(1).is_some_and(|a| a == "--aid-reach") {
        let files = &args[2..];
        if files.is_empty() || files.len() % 2 != 0 {
            eprintln!("--aid-reach takes recording and perception files in pairs");
            std::process::exit(2);
        }
        let cfg = vigil_world::demo_home::care_config("resident-1", true, &vigil_world::apartment::build());
        let reach = cfg.aid_reach_m;
        let stand = vigil_world::apartment::build().places.standing_at_bed;
        println!("aid out of reach: farther than {reach} m from the standing point at the bed {stand:?} (vigil-care CareConfig::aid_reach_m); perceived, as the care rule decides it with the stated bound (rules::aid_may_be_out_of_reach)");
        for pair in files.chunks(2) {
            let (rec, perc) = robot_stream::read_recording_pair(&PathBuf::from(&pair[0]), &PathBuf::from(&pair[1]))
                .unwrap_or_else(|e| {
                    eprintln!("{e}");
                    std::process::exit(1)
                });
            let s = robot_stream::aid_reach_decisions(&rec, &perc, stand, &cfg);
            let pct = 100.0 * s.agree as f64 / s.frames.max(1) as f64;
            println!("{}: the call agrees with the truth in {}/{} frames with an estimate ({pct:.1} %)", shown(&pair[1]), s.agree, s.frames);
            for (t, est, bound, truth) in &s.at_bed_edge {
                let call = |out: bool| if out { "out of reach" } else { "within reach" };
                let est = est.map_or("no estimate".to_string(), |d| {
                    let b = bound.map_or("no bound".to_string(), |b| format!("± {b:.2} m"));
                    format!("{d:.2} m {b}, {}", call(vigil_care::rules::aid_may_be_out_of_reach(&cfg, d, *bound)))
                });
                println!("  on the bed edge at {t:.1} s: perceived {est}; truly {truth:.2} m, {}", call(*truth > reach));
            }
        }
        return;
    }
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let ffmpeg = PathBuf::from(value("--ffmpeg").unwrap_or_else(|| vigil_optics::stream::encode::default_ffmpeg().into()));
    if let Some(dir) = value("--check") {
        match robot_stream::check(&PathBuf::from(&dir), &ffmpeg) {
            Ok(p) if p.is_empty() => println!("check: OK ({dir})"),
            Ok(p) => {
                for x in &p {
                    eprintln!("problem: {x}");
                }
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("check: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    let need = |flag: &str| {
        value(flag).unwrap_or_else(|| {
            eprintln!("{flag} is required (see the header of vigil_robot_stream.rs)");
            std::process::exit(2)
        })
    };
    let repo = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.."));
    let o = Options {
        recording: PathBuf::from(need("--recording")),
        perception: PathBuf::from(need("--perception")),
        out: PathBuf::from(need("--out")),
        ffmpeg,
        cloud_every: value("--cloud-every").map_or(2, |v| v.parse().expect("--cloud-every: a whole number")),
        head: !args.iter().any(|a| a == "--no-head"),
        repo,
        command: recorded(&args),
    };
    let t0 = std::time::Instant::now();
    match robot_stream::run(&o) {
        Ok(s) => {
            println!(
                "robot streams of {}: {} depth frames (mean fill {:.3}, person seen in {}), {} head frames, {} cloud frames / {} points, {:.1} s",
                shown(&o.recording.display().to_string()),
                s.depth_frames,
                s.mean_fill,
                s.person_frames,
                s.head_frames,
                s.cloud_frames,
                s.cloud_points,
                t0.elapsed().as_secs_f64()
            );
            // Scoring only: the mission's gated fall views against the simulator's truth.
            let decisive = s.fall_views.iter().filter(|v| v.on_floor.is_some()).count();
            let right = s.fall_views.iter().filter(|v| v.on_floor == Some(v.truth_on_floor)).count();
            println!(
                "fall views in responses: {} gated, {} with the person seen, {} decisive, {} decisive and right",
                s.fall_views.len(),
                s.fall_views.iter().filter(|v| v.person_seen).count(),
                decisive,
                right
            );
            for v in &s.fall_views {
                println!(
                    "  t {:7.1} s  range {:.2} m  seen {}  on floor {:?}  top {:.2} m  truth on floor {}",
                    v.t, v.range_m, v.person_seen, v.on_floor, v.top_m, v.truth_on_floor
                );
            }
            match s.first_verdict() {
                Some((floor, n, truth)) => println!("first verdict: on the floor {floor} from {n} frames; truth on the floor {truth}"),
                None => println!("first verdict: none (fewer than the mission's decisive frames)"),
            }
        }
        Err(e) => {
            eprintln!("vigil_robot_stream: {e}");
            std::process::exit(1);
        }
    }
}

/// `--place-frames [--table FILE] [--frames] --split NAME R P [R P ...] [--split NAME ...]`:
/// every at-rest frame as `--place-bounds` counts it (vigil_world::place_frames), grouped by
/// the aid place its raw estimate lies at and the one the aid truly stands at, against the
/// table's row for the estimate's place (default: the deployed table): per split, pooled and
/// per recording; `--frames` adds one tab-separated line per frame.
fn place_frames(args: &[String]) {
    use vigil_world::place_frames as pf;
    let table = args.iter().position(|a| a == "--table").and_then(|i| args.get(i + 1)).map(PathBuf::from).unwrap_or_else(vigil_world::place_bounds::PlaceBounds::path);
    let show_frames = args.iter().any(|a| a == "--frames");
    let t = vigil_world::place_bounds::PlaceBounds::load(&table).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    });
    let places: Vec<[f32; 2]> = t.places.iter().filter_map(|p| p.at).collect();
    // A table with the standing point's row (D-30's rule 2, K2) names it after the aid places.
    let mut names: Vec<&str> = vigil_world::place_bounds::table_keys(t.has_standing_row());
    names.truncate(places.len());
    names.push("elsewhere");
    let truth_names: Vec<&str> = names.iter().map(|n| if *n == "elsewhere" { "away" } else { n }).collect();
    let rows = pf::table_rows(&t);
    // The splits, in order: each `--split NAME` followed by its recording and perception files.
    let mut splits: Vec<(String, Vec<String>)> = Vec::new();
    let mut k = 0;
    while k < args.len() {
        if args[k] == "--split" {
            let Some(name) = args.get(k + 1) else {
                eprintln!("--split needs a name");
                std::process::exit(2)
            };
            let files: Vec<String> = args[k + 2..].iter().take_while(|a| !a.starts_with("--")).cloned().collect();
            if files.is_empty() || files.len() % 2 != 0 {
                eprintln!("--split {name}: recording and perception files in pairs");
                std::process::exit(2);
            }
            k += 2 + files.len();
            splits.push((name.clone(), files));
        } else {
            k += 1;
        }
    }
    if splits.is_empty() {
        eprintln!("--place-frames [--table FILE] [--frames] --split NAME R P [R P ...] [--split NAME ...]");
        std::process::exit(2);
    }
    println!(
        "table {} (model {}): rows {}",
        shown(&table.display().to_string()),
        t.model_sha256,
        names.iter().zip(&rows).map(|(n, r)| format!("{n} correction ({:+.3}, {:+.3}) bound {:.3} m", r.0[0], r.0[1], r.1)).collect::<Vec<_>>().join("; ")
    );
    if show_frames {
        println!("{}", pf::FRAME_HEADER);
    }
    let label = |(e, tr): (usize, usize)| format!("estimate at {}, truly {}", names[e], truth_names[tr]);
    for (split, files) in &splits {
        let mut all = Vec::new();
        let mut per_recording = Vec::new();
        for pair in files.chunks(2) {
            let (rec, perc) = robot_stream::read_recording_pair(&PathBuf::from(&pair[0]), &PathBuf::from(&pair[1])).unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(1)
            });
            let frames = pf::place_frames(&rec, &perc, &places, vigil_perception::AID_PLACE_NEAR_M);
            let name = PathBuf::from(&pair[1]).file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
            if show_frames {
                for f in &frames {
                    println!("{}", pf::frame_line(split, &name, f, rows[f.est_place], &names));
                }
            }
            per_recording.push((name, frames.clone()));
            all.extend(frames);
        }
        for (place, row) in rows.iter().enumerate() {
            let at: Vec<&pf::PlaceFrame> = all.iter().filter(|f| f.est_place == place).collect();
            println!("{split}, estimate at {}: {}", names[place], pf::group_stats(&at, *row).describe(row.1));
            for (key, g) in pf::groups(&all).into_iter().filter(|(key, _)| key.0 == place) {
                println!("  {split}, {}: {}", label(key), pf::group_stats(&g, *row).describe(row.1));
                for (name, frames) in &per_recording {
                    let own: Vec<&pf::PlaceFrame> = frames.iter().filter(|f| (f.est_place, f.true_place) == key).collect();
                    if !own.is_empty() {
                        let up = own.iter().filter(|f| f.up_beside).count();
                        println!("    {name}: {} ({up} with the resident up beside)", pf::group_stats(&own, *row).describe(row.1));
                    }
                }
            }
        }
    }
}

/// Refuse `--night-spot-rows`: why, and that `write` is not written.
fn refuse_night_spot_rows(why: &str, write: &str) -> ! {
    eprintln!("--night-spot-rows: {why}; {write} not written");
    std::process::exit(1)
}

/// `--night-spot-rows --base TABLE --fit R P [R P ...] --write FILE` (D-30's rule 3, candidate N):
/// for each fit recording's apartment, its night spot and that spot's row, fitted on that
/// recording alone by the TABLE command's rule (vigil_world::place_bounds::night_spot,
/// fit_night_spot), written as the base table with those rows as each room's own
/// (`PlaceBounds::rooms`). The base must hold for the files' model and the layout's aid places,
/// and have no room rows, gate or standing point's row. A room with no frame at a night spot,
/// or under `NIGHT_SPOT_MIN_FIT_FRAMES` fit frames there, is named and gets no row.
fn night_spot_rows(args: &[String]) {
    use vigil_world::place_bounds as pb;
    let end = |from: usize| args[from..].iter().position(|a| a.starts_with("--")).map_or(args.len(), |k| from + k);
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).filter(|v| !v.starts_with("--")).cloned();
    let (Some(base_path), Some(fit), Some(write)) = (value("--base"), args.iter().position(|a| a == "--fit"), value("--write")) else {
        eprintln!("--night-spot-rows --base TABLE --fit R P [R P ...] --write FILE");
        std::process::exit(2)
    };
    let fit_files = &args[fit + 1..end(fit + 1)];
    if fit_files.is_empty() || fit_files.len() % 2 != 0 {
        eprintln!("--night-spot-rows: --fit takes recording and perception files in pairs");
        std::process::exit(2);
    }
    let base = pb::PlaceBounds::load(&PathBuf::from(&base_path)).unwrap_or_else(|e| refuse_night_spot_rows(&e, &write));
    // N is the base table (BASELINE's) with rows for some rooms added, and nothing else changed.
    if !base.rooms.is_empty() {
        refuse_night_spot_rows(&format!("{base_path} already has rows for rooms"), &write);
    }
    if base.gate.is_some() {
        refuse_night_spot_rows(&format!("{base_path} has a gate; N's base has none"), &write);
    }
    if base.has_standing_row() {
        refuse_night_spot_rows(&format!("{base_path} has the standing point's row (K2); N's base has none"), &write);
    }
    let p = vigil_world::apartment::build().places;
    let aid = pb::aid_places(&p);
    let shared: Vec<[f32; 2]> = base.places.iter().filter_map(|r| r.at).collect();
    let generator = recorded(args);
    let (mut rooms, mut seen): (Vec<pb::RoomRows>, Vec<String>) = (Vec::new(), Vec::new());
    println!("night-spot rows (D-30's rule 3, N), each fitted on its room's recording alone, added to {base_path}:");
    for pair in fit_files.chunks(2) {
        let (rec, perc) = robot_stream::read_recording_pair(&PathBuf::from(&pair[0]), &PathBuf::from(&pair[1])).unwrap_or_else(|e| refuse_night_spot_rows(&e, &write));
        let Some(model) = perc.spec.model_sha256.clone() else {
            refuse_night_spot_rows(&format!("{}: the perception file states no model", pair[1]), &write)
        };
        let problems = base.check(&model, &aid);
        if !problems.is_empty() {
            refuse_night_spot_rows(&format!("{base_path} does not hold for {}: {}", pair[1], problems.join("; ")), &write);
        }
        let Some(id) = rec.meta.apartment.as_ref().map(|a| a.id.clone()) else {
            refuse_night_spot_rows(&format!("{}: not a wing apartment recording (no meta.apartment)", pair[0]), &write)
        };
        if seen.contains(&id) {
            refuse_night_spot_rows(&format!("{}: a second fit recording for {id}", pair[0]), &write);
        }
        seen.push(id.clone());
        let night = pb::NightRef::of(&PathBuf::from(&pair[0])).unwrap_or_else(|e| refuse_night_spot_rows(&e, &write));
        let truth = pb::walker_truth(&rec, &perc);
        let Some((spot, still)) = pb::night_spot(&truth, &aid, p.standing_at_bed) else {
            println!("  {id}: no night-spot row: no frame with the walker truly still nearest the standing point");
            continue;
        };
        // Of the frames that set the spot, those with a walker estimate.
        let seen_still = pb::still_through_window(&truth)
            .iter()
            .zip(&truth)
            .zip(&perc.frames)
            .filter(|((s, t), f)| **s && t.is_some_and(|at| pb::nearest_is_standing(at, &aid, p.standing_at_bed)) && f.walker.as_ref().and_then(|w| w.position).is_some())
            .count();
        let places: Vec<[f32; 2]> = shared.iter().copied().chain([spot]).collect();
        let frames = pb::row_frames(&rec, &perc, &places, vigil_perception::AID_PLACE_NEAR_M, None, [0.0, 0.0]).unwrap_or_else(|e| refuse_night_spot_rows(&format!("{}: {e}", pair[0]), &write));
        let at = format!("({:.3}, {:.3}) m, the mean of {still} frames with the walker truly still there ({seen_still} with an estimate)", spot[0], spot[1]);
        match pb::fit_night_spot(spot, &frames, shared.len()) {
            Err(e) => println!("  {id}: no night-spot row: spot {at}: {e}"),
            Ok(row) => {
                let by_row = pb::errors_by_row(&frames, places.len(), false);
                let raw_p99 = robot_stream::quantile(&robot_stream::residuals(&by_row[shared.len()], [0.0, 0.0]), 0.99).expect("a fitted row has fit frames");
                let c = row.correction_m.unwrap_or([0.0, 0.0]);
                println!(
                    "  {id}: night spot {at}; correction ({:+.3}, {:+.3}) m (uncorrected fit p99 {raw_p99:.3} m); bound {:.3} m = the fit's p99 over {} frames; where the care rule decides (the resident getting up beside it): {}",
                    c[0],
                    c[1],
                    row.bound_m,
                    row.fit_frames,
                    row.getting_up_fit.describe()
                );
                rooms.push(pb::RoomRows { apartment_id: id, places: vec![row], fit_nights: vec![night], rule: pb::night_spot_rule(), generator: generator.clone() });
            }
        }
    }
    let mut t = base;
    t.rooms = rooms;
    std::fs::write(&write, serde_json::to_vec_pretty(&t).expect("json")).unwrap_or_else(|e| {
        eprintln!("{write}: {e}");
        std::process::exit(1)
    });
    println!("wrote {write}: {} of {} rooms with a night-spot row", t.rooms.len(), seen.len());
}

/// `--shared-frames --of R [R ...] --against R [R ...]` (print only; D-30's rule 3, section 4):
/// for each `--of` recording, how many of its world frames are each `--against` recording's of
/// the same apartment, by the TABLE command's own split check (vigil_contract::split::
/// shared_frames, which counts no frame of another apartment).
fn shared_frames(args: &[String]) {
    let end = |from: usize| args[from..].iter().position(|a| a.starts_with("--")).map_or(args.len(), |k| from + k);
    let files = |flag: &str| args.iter().position(|a| a == flag).map(|i| &args[i + 1..end(i + 1)]).filter(|f| !f.is_empty());
    let (Some(of), Some(against)) = (files("--of"), files("--against")) else {
        eprintln!("--shared-frames --of R [R ...] --against R [R ...]");
        std::process::exit(2)
    };
    let keys = |files: &[String]| -> Vec<(String, vigil_contract::split::FrameKeys)> {
        files
            .iter()
            .map(|f| {
                let rec = robot_stream::read_recording(&PathBuf::from(f)).unwrap_or_else(|e| {
                    eprintln!("{e}");
                    std::process::exit(1)
                });
                (f.clone(), vigil_contract::split::FrameKeys::of(&rec))
            })
            .collect()
    };
    let (of, against) = (keys(of), keys(against));
    let apartment = |k: &vigil_contract::split::FrameKeys| k.apartment.map_or("none".to_string(), |n| n.to_string());
    for (f, fk) in &of {
        let same: Vec<&(String, vigil_contract::split::FrameKeys)> = against.iter().filter(|(_, gk)| gk.apartment == fk.apartment).collect();
        if same.is_empty() {
            println!("{f} (apartment {}, {} frames): no --against recording of its apartment", apartment(fk), fk.frames);
        }
        for (g, gk) in same {
            let n = vigil_contract::split::shared_frames(gk, fk);
            println!("{f} (apartment {}): {n} of its {} frames are {g}'s ({} frames)", apartment(fk), fk.frames, gk.frames);
        }
    }
}
