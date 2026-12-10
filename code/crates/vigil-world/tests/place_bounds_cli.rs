//! `vigil_robot_stream`'s place-bounds commands with and without the standing
//! point's row (D-30's rule 2, K2: `--standing-row`).
//!
//! `--place-bounds`: without the flag the `--correct` names and the refusal
//! are the ones before it, word for word, and `standing` is refused as a
//! place with no row; with it, `standing` is a place the command corrects.
//! `--place-frames`: a table with the row names its rows parking, bedside,
//! standing and elsewhere. These cases stop before any recording is read:
//! the refusals at the names, the accepted names at "no perception files"
//! (none is given), `--place-frames` at its split's missing files, after it
//! printed the table's rows.
//!
//! The TABLE command run through, on synthetic nights only (no recorded
//! night is read; D-30's rule 2 readings, sha256 16bcf11c, "Wiring no test
//! reaches"): `--standing-row` fits and writes the standing point's row and
//! its rule (vigil_world::place_bounds::table_places, rule_text_for), and
//! `--place-rows-at-rest` (K1, the readings' K2.4) counts each row's coverage
//! on the frames the room node gives it, the fit unchanged.

use std::path::{Path, PathBuf};
use std::process::Command;
use vigil_world::place_bounds::{PlaceBounds, AID_PLACE_NAMES, STANDING_PLACE};

/// The command's exit code, its output and its error output.
fn robot_stream(args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_vigil_robot_stream")).args(args).output().expect("vigil_robot_stream runs");
    (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

/// `--place-bounds` with `args` and no fit or held-out files: the exit code and the error output.
fn place_bounds(args: &[&str]) -> (Option<i32>, String) {
    let all: Vec<&str> = std::iter::once("--place-bounds").chain(args.iter().copied()).chain(["--fit", "--held-out"]).collect();
    let (code, _, err) = robot_stream(&all);
    (code, err)
}

#[test]
fn the_standing_point_is_a_correct_name_only_with_its_row() {
    assert_eq!(place_bounds(&["--correct", "bogus"]), (Some(2), "--correct bogus: parking, bedside or none\n".into()), "without the row: the refusal as before");
    assert_eq!(
        place_bounds(&["--correct", "standing"]),
        (Some(2), "--correct standing: the standing point has a row only with --standing-row\n".into()),
        "without the row, standing is refused"
    );
    assert_eq!(place_bounds(&["--standing-row", "--correct", "bogus"]), (Some(2), "--correct bogus: parking, bedside, standing or none\n".into()), "with the row: standing listed");
    let (code, err) = place_bounds(&["--standing-row", "--correct", "standing", "bedside"]);
    assert_eq!(code, Some(1), "with the row, standing is accepted: {err}");
    assert!(err.starts_with("the perception files come from 0 models"), "with the row, it stops only for want of files: {err}");
    let (code, err) = place_bounds(&["--correct", "parking", "bedside"]);
    assert_eq!(code, Some(1), "without the row, the aid places are accepted as before: {err}");
    assert!(err.starts_with("the perception files come from 0 models"), "without the row, it stops only for want of files: {err}");
}

#[test]
fn place_frames_names_the_standing_row_of_a_table_that_has_it() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("vigil-world-place-bounds-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut t = PlaceBounds::load(&PlaceBounds::path()).expect("the deployed table");
    let header = |t: &PlaceBounds, name: &str| {
        let path = dir.join(name);
        std::fs::write(&path, serde_json::to_vec_pretty(t).unwrap()).unwrap();
        let missing = dir.join("no-such-recording.json");
        let (code, out, err) = robot_stream(&["--place-frames", "--table", path.to_str().unwrap(), "--split", "s", missing.to_str().unwrap(), missing.to_str().unwrap()]);
        assert_eq!(code, Some(1), "{name}: it stops at the missing recording: {err}");
        out.lines().next().unwrap_or_default().to_string()
    };
    let rows = |line: &str| -> Vec<String> {
        let rows = line.split_once(": rows ").map_or("", |x| x.1);
        rows.split("; ").map(|r| r.split(" correction").next().unwrap_or_default().to_string()).collect()
    };
    assert_eq!(rows(&header(&t, "deployed.json")), ["parking", "bedside", "elsewhere"], "the deployed table's rows, as before");
    let mut row = t.places.iter().find(|r| r.name == AID_PLACE_NAMES[1]).expect("the bedside row").clone();
    (row.name, row.at) = (STANDING_PLACE.1.into(), Some(vigil_world::apartment::build().places.standing_at_bed));
    t.places.push(row);
    assert_eq!(rows(&header(&t, "k2.json")), ["parking", "bedside", "standing", "elsewhere"], "a table with the standing row names it");
}

/// Frames the synthetic walker stays at each place, at 5 Hz.
const STAY: usize = 8;

/// Each row of a written table (its places, then elsewhere), as `f` reads it.
fn row_field(t: &serde_json::Value, f: impl Fn(&serde_json::Value) -> serde_json::Value) -> Vec<serde_json::Value> {
    t["places"].as_array().unwrap().iter().chain([&t["elsewhere"]]).map(f).collect()
}

/// A synthetic night in folder `dir` (no recording is read): the standard
/// apartment's layout and ceiling camera, no one in the room, the walker
/// truly at each place of `stays` for `STAY` frames in turn, and a run with
/// no table whose walker estimate is the truth plus a steady (+0.05, −0.02) m
/// and `jitter` m of spread. Written with a manifest.json naming the
/// recording's sha256, as a recorded night's folder is: (recording, perception).
fn synthetic_night(dir: &Path, stays: &[[f32; 2]], jitter: f32) -> [String; 2] {
    synthetic_night_of(dir, stays, jitter, None)
}

/// `synthetic_night` as apartment `number` ("apt-N") of a home run (`RecordingMeta::apartment`),
/// or with no apartment (None), as `synthetic_night` writes it.
fn synthetic_night_of(dir: &Path, stays: &[[f32; 2]], jitter: f32, number: Option<u32>) -> [String; 2] {
    use vigil_contract::*;
    std::fs::create_dir_all(dir).unwrap();
    let apt = vigil_world::apartment::build();
    let mount = vigil_world::radar_link::commissioned_ceiling_radar(&apt.layout).expect("the apartment has a bed");
    let n = stays.len() * STAY;
    let (t, truth) = (|k: usize| k as f32 * 0.2, |k: usize| stays[k / STAY]);
    let robot = vigil_world::world::robot_at_rest(apt.places.robot_dock);
    let walker = |k: usize| ObjectFrame { id: "walker".into(), position: truth(k), yaw_rad: 0.0, moved_by: None };
    let frames = (0..n).map(|k| WorldFrame { t: t(k), people: Vec::new(), robot: robot.clone(), objects: vec![walker(k)], room_light: 0.0, doors: Vec::new() }).collect();
    let meta = RecordingMeta {
        contract_version: CONTRACT_VERSION,
        id: "synthetic".into(),
        title: "place_bounds_cli, synthetic".into(),
        description: String::new(),
        start_clock_s: 0.0,
        calendar: None,
        duration_s: t(n),
        frame_rate_hz: 5.0,
        generator: "place_bounds_cli".into(),
        physics_notes: Vec::new(),
        apartment: number.map(|n| ApartmentRef {
            home_id: "synthetic".into(),
            id: format!("apt-{n}"),
            number: n,
            name: format!("apartment {n}"),
            long_bathroom_s: 0.0,
            wander_risk: false,
            world_seed: None,
        }),
    };
    let rec = Recording {
        meta,
        layout: apt.layout.clone(),
        residents: Vec::new(),
        robot: vigil_world::devices::robot_spec(),
        devices: Vec::new(),
        sensors: vigil_world::devices::sensors(&mount),
        frames,
        events: Vec::new(),
        breathing: Vec::new(),
        lidar_spec: None,
        nav_map: None,
        radar_traces: Vec::new(),
        episodes: Vec::new(),
    };
    let estimate = |k: usize| {
        let (p, d) = (truth(k), jitter * ((k % 4) as f32 - 1.5));
        [p[0] + 0.05 + d, p[1] - 0.02 + d]
    };
    let seen = |k: usize| Some(PerceivedObject { bbox_px: [0.0; 4], area_px: 0, position: Some(estimate(k)), position_error_m: None });
    let spec = PerceptionSpec { model: "synthetic".into(), input_size: [0, 0], rate_hz: 5.0, int8: false, params: 0, macs: 0, classes: Vec::new(), keypoints: Vec::new(), runtime: String::new(), model_sha256: Some("synthetic".into()) };
    let perc = PerceptionRecording {
        recording: "synthetic".into(),
        spec,
        frames: (0..n).map(|k| PerceptionFrame { t: t(k), people: Vec::new(), walker: seen(k), robot: None, resident_state: vigil_core::state::PersonState::OutOfView, resident_confidence: 0.0, truth_state: None }).collect(),
    };
    let k = number.unwrap_or(1);
    let (name, r, p) = (format!("wing_night_apt-{k}.json"), dir.join(format!("wing_night_apt-{k}.json")), dir.join(format!("apt-{k}_perception.json")));
    let bytes = serde_json::to_vec(&rec).unwrap();
    std::fs::write(&r, &bytes).unwrap();
    std::fs::write(&p, serde_json::to_vec(&perc).unwrap()).unwrap();
    let entry = serde_json::json!({ "sha256": vigil_optics::stream::sha256_hex(&bytes), "commit": "synthetic", "command": "place_bounds_cli" });
    std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&serde_json::json!({ "files": { name: entry } })).unwrap()).unwrap();
    [r.to_str().unwrap().into(), p.to_str().unwrap().into()]
}

/// The TABLE command through, with `--standing-row` and with and without
/// `--place-rows-at-rest`, on two synthetic nights (fit, and same scenes),
/// the walker at rest at the parking place, the bedside place, the standing
/// point and elsewhere, 8 frames each (7 at rest: each stay's first frame is
/// the move). With the row, the table writes the standing point's row at the
/// layout's standing point, corrected, fitted on its 7 frames, and the rule
/// with the standing point's sentence. K1's count leaves the fit as it is and
/// gives a place's row only to a walker at rest by the run's track: of each
/// place's 7 same-scene frames, the 4 whose window still holds the previous
/// stay go elsewhere (3 + 3 + 3 + 7 + 12). Both tables' rules are
/// `rule_text_for`'s.
#[test]
fn the_table_command_writes_the_standing_row_and_counts_k1_s_coverage() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("vigil-world-place-bounds-cli-table-{}", std::process::id()));
    let p = vigil_world::apartment::build().places;
    let away = p.entry_door;
    for place in [p.walker_start, p.aid_bedside, p.standing_at_bed] {
        assert!((away[0] - place[0]).hypot(away[1] - place[1]) > vigil_perception::AID_PLACE_NEAR_M, "the elsewhere stay is at no place");
    }
    let stays = [p.walker_start, p.aid_bedside, p.standing_at_bed, away];
    let fit = synthetic_night(&dir.join("fit"), &stays, 0.01);
    let same = synthetic_night(&dir.join("same"), &stays, 0.02);
    let table = |name: &str, k1: bool| -> (String, serde_json::Value) {
        let out = dir.join(name);
        let mut args: Vec<&str> = vec!["--place-bounds", "--standing-row"];
        if k1 {
            args.push("--place-rows-at-rest");
        }
        args.extend(["--correct", "parking", "bedside", "standing", "--fit", fit[0].as_str(), fit[1].as_str(), "--held-out", "--same-scenes", same[0].as_str(), same[1].as_str(), "--write", out.to_str().unwrap()]);
        let (code, stdout, err) = robot_stream(&args);
        assert_eq!(code, Some(0), "{name}: {err}");
        let t: serde_json::Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
        // The command as a record keeps it (vigil-provenance): the files by their path in the
        // tree, or their last component outside it, never this machine's folders.
        let recorded = vigil_provenance::recorded_command(std::iter::once("vigil_robot_stream").chain(args.iter().copied()).map(String::from));
        assert_eq!(t["generator"], recorded, "{name}");
        assert!(!recorded.contains(dir.to_str().unwrap()), "{name}: {recorded}");
        (stdout, t)
    };
    let (_, plain) = table("k2.json", false);
    assert_eq!(row_field(&plain, |r| r["name"].clone()), ["the walker's parking place", "the bedside place", "the standing point", "elsewhere"], "the standing point's row, after the aid places");
    let standing = &plain["places"][2];
    assert_eq!(serde_json::from_value::<[f32; 2]>(standing["at"].clone()).unwrap(), p.standing_at_bed, "at the layout's standing point");
    assert!(standing["correctionM"].is_array(), "--correct standing corrects it: {standing}");
    assert_eq!(row_field(&plain, |r| r["fitFrames"].clone()), [7, 7, 7, 7], "each row fitted on its 7 frames at rest");
    assert_eq!(row_field(&plain, |r| r["sameScenes"]["frames"].clone()), [7, 7, 7, 7], "without K1's count: by each frame's evidence");
    let corrected = ["parking", "bedside", "standing"];
    assert_eq!(plain["rule"], vigil_world::place_bounds::rule_text_for(&corrected, None, true, false), "the rule of a table with the standing row");
    let (stdout, k1) = table("k1-k2.json", true);
    for key in ["name", "at", "correctionM", "boundM", "fitFrames", "fitP99M"] {
        assert_eq!(row_field(&k1, |r| r[key].clone()), row_field(&plain, |r| r[key].clone()), "K1's count leaves the fit's {key}");
    }
    assert_eq!(row_field(&k1, |r| r["sameScenes"]["frames"].clone()), [3, 3, 3, 19], "K1: a place's row only for a walker at rest");
    assert_eq!(k1["rule"], vigil_world::place_bounds::rule_text_for(&corrected, None, true, true), "the rule says how the coverage is counted");
    let line = "  rows at rest, the standing point: the frames the room node gives it, against the bound it states (K1's rest test, covering bounds): fit nights 3 frames";
    assert!(stdout.lines().any(|l| l.starts_with(line)), "the K1 count's line: {stdout}");
}

/// The night-spot command (D-30's rule 3, N: `--night-spot-rows`) through, on synthetic
/// nights only, one per room, each its own folder: apt-1's walker stands 0.40 m in front of
/// the standing point for 64 frames (63 at rest, all fit frames; 59 still through the
/// window), apt-2's there for 48 (47 fit frames, under 50: no row, named), apt-3's at the
/// parking and bedside places only (no night spot, named). The table written is the base,
/// unchanged, with apt-1's row as its own: at the spot, corrected, fitted on its 63 frames, its
/// night and the rule recorded. The room node of apt-1 gets it after the shared rows; every
/// other room gets the shared rows alone. A base with room rows, and a second recording for one
/// room, are refused and nothing is written.
#[test]
fn the_night_spot_command_fits_each_room_s_spot_and_adds_it_to_the_base() {
    use vigil_world::place_bounds::{night_spot_rule, NIGHT_SPOT};
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("vigil-world-place-bounds-cli-night-spot-{}", std::process::id()));
    let p = vigil_world::apartment::build().places;
    let spot = [p.standing_at_bed[0], p.standing_at_bed[1] - 0.40];
    let apt1 = synthetic_night_of(&dir.join("a1"), &[spot; 8], 0.01, Some(1));
    let apt2 = synthetic_night_of(&dir.join("a2"), &[spot; 6], 0.01, Some(2));
    let apt3 = synthetic_night_of(&dir.join("a3"), &[p.walker_start, p.aid_bedside, p.walker_start, p.aid_bedside], 0.01, Some(3));
    // The base: the deployed table, as if measured with the synthetic nights' model.
    let mut base = PlaceBounds::load(&PlaceBounds::path()).expect("the deployed table");
    base.model_sha256 = "synthetic".into();
    let base_path = dir.join("base.json");
    std::fs::write(&base_path, serde_json::to_vec_pretty(&base).unwrap()).unwrap();
    let out = dir.join("n.json");
    let args: Vec<&str> = vec![
        "--night-spot-rows", "--base", base_path.to_str().unwrap(), "--fit",
        apt1[0].as_str(), apt1[1].as_str(), apt2[0].as_str(), apt2[1].as_str(), apt3[0].as_str(), apt3[1].as_str(),
        "--write", out.to_str().unwrap(),
    ];
    let (code, stdout, err) = robot_stream(&args);
    assert_eq!(code, Some(0), "{err}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines[1].starts_with("  apt-1: night spot (1.300, 1.550) m, the mean of 59 frames with the walker truly still there (59 with an estimate); correction ("), "{stdout}");
    assert!(lines[1].contains("over 63 frames"), "{stdout}");
    assert_eq!(lines[2], "  apt-2: no night-spot row: spot (1.300, 1.550) m, the mean of 43 frames with the walker truly still there (43 with an estimate): 47 fit frames at the night spot, under 50");
    assert_eq!(lines[3], "  apt-3: no night-spot row: no frame with the walker truly still nearest the standing point");
    assert_eq!(lines[4], format!("wrote {}: 1 of 3 rooms with a night-spot row", out.display()));
    let n = PlaceBounds::load(&out).expect("the table written loads");
    let mut shared = n.clone();
    shared.rooms.clear();
    assert_eq!(shared, base, "the base, unchanged");
    assert_eq!(n.rooms.len(), 1);
    let room = &n.rooms[0];
    assert_eq!(room.apartment_id, "apt-1");
    assert_eq!((room.rule.as_str(), room.generator.clone()), (night_spot_rule().as_str(), vigil_provenance::recorded_command(std::iter::once("vigil_robot_stream").chain(args.iter().copied()).map(String::from))));
    assert!(!room.generator.contains(dir.to_str().unwrap()), "the generator names no folder of this machine: {}", room.generator);
    assert_eq!(room.fit_nights.iter().map(|f| f.recording.as_str()).collect::<Vec<_>>(), ["wing_night_apt-1.json"]);
    let row = &room.places[..];
    assert_eq!(row.len(), 1);
    let row = &row[0];
    assert_eq!((row.name.as_str(), row.at, row.fit_frames, row.held_out.frames, row.same_scenes.frames), (NIGHT_SPOT.1, Some(spot), 63, 0, 0));
    let c = row.correction_m.expect("corrected");
    assert!((c[0] - 0.05).abs() <= 0.015 && (c[1] + 0.02).abs() <= 0.015, "the steady error: {c:?}");
    assert!(row.bound_m > 0.0 && row.bound_m <= 0.03, "the p99 of what the correction leaves: {}", row.bound_m);
    let (shared_rows, elsewhere) = base.for_room("apt-1");
    let (rows, e) = n.for_room("apt-1");
    assert_eq!((rows[..shared_rows.len()].to_vec(), e), (shared_rows.clone(), elsewhere), "the shared rows first");
    assert_eq!(rows[shared_rows.len()..], [[spot[0], spot[1], row.bound_m, c[0], c[1]]], "then apt-1's own");
    for id in ["apt-2", "apt-3", "apt-8"] {
        assert_eq!(n.for_room(id), base.for_room(id), "{id}: the shared rows alone");
    }
    // Refusals: nothing written.
    let again = dir.join("again.json");
    let refused = |base: &Path, fit: &[&str]| {
        let mut a: Vec<&str> = vec!["--night-spot-rows", "--base", base.to_str().unwrap(), "--fit"];
        a.extend(fit);
        a.extend(["--write", again.to_str().unwrap()]);
        let (code, _, err) = robot_stream(&a);
        assert_eq!(code, Some(1), "{err}");
        assert!(!again.exists(), "nothing written");
        err
    };
    let err = refused(&out, &[apt1[0].as_str(), apt1[1].as_str()]);
    assert_eq!(err, format!("--night-spot-rows: {} already has rows for rooms; {} not written\n", out.display(), again.display()));
    let err = refused(&base_path, &[apt1[0].as_str(), apt1[1].as_str(), apt1[0].as_str(), apt1[1].as_str()]);
    assert_eq!(err, format!("--night-spot-rows: {}: a second fit recording for apt-1; {} not written\n", apt1[0], again.display()));
}

/// The overlap print (D-30's rule 3, section 4: `--shared-frames`), on synthetic nights: a
/// night of apt-1 whose first 32 world frames are another apt-1 night's shares those 32, and
/// a night of apt-2 is compared with no apt-1 night (the TABLE command's split check counts
/// no frame of another apartment).
#[test]
fn the_overlap_print_counts_each_night_s_frames_shared_with_its_own_apartment_s() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("vigil-world-place-bounds-cli-shared-{}", std::process::id()));
    let p = vigil_world::apartment::build().places;
    let long = synthetic_night_of(&dir.join("long"), &[p.walker_start; 8], 0.01, Some(1));
    let short = synthetic_night_of(&dir.join("short"), &[p.walker_start; 4], 0.02, Some(1));
    let other = synthetic_night_of(&dir.join("other"), &[p.walker_start; 6], 0.01, Some(2));
    let (code, stdout, err) = robot_stream(&["--shared-frames", "--of", long[0].as_str(), other[0].as_str(), "--against", short[0].as_str()]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        stdout,
        format!("{} (apartment 1): 32 of its 64 frames are {}'s (32 frames)\n{} (apartment 2, 48 frames): no --against recording of its apartment\n", long[0], short[0], other[0])
    );
    let (code, _, err) = robot_stream(&["--shared-frames", "--of", long[0].as_str()]);
    assert_eq!((code, err.as_str()), (Some(2), "--shared-frames --of R [R ...] --against R [R ...]\n"));
}
