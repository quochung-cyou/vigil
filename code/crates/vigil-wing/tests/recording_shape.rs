//! A short home run: every apartment's own recording carries its devices
//! under the apartment's ids, the planning map and the radar traces; the
//! robots are docked, so their LiDARs are off; and a file without the
//! optional parts (an older recording) still loads; the site copy of each
//! recording is its keyframed reduction, as the wing names it.

use vigil_contract::Recording;
use vigil_day::keyframes;
use vigil_wing::{output, WingConfig, WingSim};

#[test]
fn every_apartment_recording_carries_its_own_devices_and_old_files_still_load() {
    let run = WingSim::new(WingConfig { duration_s: 35.0, ..WingConfig::default() }).run();
    assert_eq!(run.apartments.len(), 8);
    // Every wing frame has each apartment's three leaves (the bathroom, entry and
    // patio doors) and the corridor's two fire doors, closed at 02:00 (the night
    // programme), as nobody passes them in the first 35 s.
    assert!(!run.wing.frames.is_empty() && run.wing.frames.iter().all(|f| f.doors.len() == 8 * 3 + 2), "every wing frame has every door leaf");
    for id in vigil_wing::layout::CORRIDOR_DOOR_IDS {
        assert!(run.wing.frames.iter().all(|f| f.doors.iter().filter(|d| d.id == id).map(|d| d.open_rad).collect::<Vec<_>>() == [0.0]), "{id} closed in every wing frame");
    }
    for ((rec, _), info) in run.apartments.iter().zip(&run.wing.apartments) {
        let n = info.number;
        assert!(rec.lidar_spec.is_some(), "{}", info.id);
        // Docked all along: the LiDAR does not spin, no scan is recorded.
        assert!(rec.frames.iter().all(|f| f.robot.lidar.is_empty()), "{}: scans while docked", info.id);
        let map = rec.nav_map.as_ref().expect("nav map");
        assert_eq!(map.decode().unwrap().len(), (map.w * map.h) as usize);
        // The bathroom door's leaf in the layout, and in every frame its angle:
        // open, as every run starts (nobody is in a bathroom in the first 35 s);
        // the entry door at its closer's rest (nobody passes it in the first
        // 35 s): closed, or a walking-aid user's free-swing door left open;
        // the latched patio door closed.
        use vigil_contract::door::{rest_rad, DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
        let leaf = |id: &str| rec.layout.openings.iter().find(|o| o.id == id).and_then(|o| o.leaf.clone());
        assert_eq!(leaf("door-bath").map(|l| l.swings_into), Some("bedroom".into()), "{}", info.id);
        let entry = leaf("door-entry").expect("the entry door's leaf");
        let walker_user = vigil_day::residents::roster()[n as usize - 1].uses_walking_aid;
        assert_eq!(entry.closer, vigil_world::apartment::entry_closer(walker_user), "{}", info.id);
        let entry_rest = rest_rad(&entry, true).unwrap();
        assert!(
            rec.frames.iter().all(|f| {
                let at = |id: &str| f.doors.iter().find(|d| d.id == id).map(|d| d.open_rad);
                f.doors.len() == 3 && at("door-bath") == Some(DOOR_OPEN_RAD) && at("door-entry") == Some(entry_rest) && at("door-patio") == Some(DOOR_CLOSED_RAD)
            }),
            "{}: the bathroom door open, the entry door at rest and the patio door closed in every frame",
            info.id
        );
        // The wing overview's frames carry the same doors, under the wing layout's
        // ids for them (rounded to the milliradian, as every overview angle), and
        // each opening in the wing layout has its leaf; the bathroom door's swings
        // into the apartment's bedroom.
        let wing_id = format!("{}/door-bath", info.id);
        let wing_leaf = run.wing.layout.openings.iter().find(|o| o.id == wing_id).and_then(|o| o.leaf.as_ref());
        assert_eq!(wing_leaf.map(|l| l.swings_into.clone()), Some(format!("{}/bedroom", info.id)));
        for (own, want) in [("door-bath", DOOR_OPEN_RAD), ("door-entry", entry_rest), ("door-patio", DOOR_CLOSED_RAD)] {
            let wing_id = format!("{}/{own}", info.id);
            assert!(run.wing.layout.openings.iter().find(|o| o.id == wing_id).and_then(|o| o.leaf.as_ref()).is_some(), "{wing_id}: no leaf in the wing's layout");
            assert!(
                run.wing.frames.iter().all(|f| {
                    let mine: Vec<f32> = f.doors.iter().filter(|d| d.id == wing_id).map(|d| d.open_rad).collect();
                    mine.len() == 1 && (mine[0] - want).abs() <= 5e-4
                }),
                "{wing_id} in every wing frame, at {want} rad"
            );
        }

        let node = format!("ceiling-node-{n}");
        let robot = format!("robot-{n}");
        let sources: Vec<&str> = rec.radar_traces.iter().map(|t| t.source.as_str()).collect();
        assert_eq!(sources, [node.as_str(), robot.as_str()]);
        let ceiling = &rec.radar_traces[0];
        assert!((ceiling.dt - 0.1).abs() < 1e-6);
        let estimates: Vec<f32> = rec.breathing.iter().filter(|b| b.source == node).map(|b| b.t).collect();
        // The pipeline produced an estimate (its spectrum is in the trace, with
        // the product's own measures), and the recording has a breathing sample
        // for exactly the estimates the product's gate reported (vigil-radar).
        assert!(!ceiling.spectra.is_empty(), "{}: no breathing estimate in 35 s", info.id);
        assert!(ceiling.spectra.iter().all(|s| s.estimate.is_some()), "{}: spectrum without its estimate", info.id);
        let reported: Vec<f32> = ceiling
            .spectra
            .iter()
            .filter(|s| s.estimate.as_ref().is_some_and(|e| e.flag == "ok"))
            .map(|s| s.t)
            .collect();
        assert_eq!(reported, estimates, "a breathing sample for every reported estimate, same times");
        // The night's logs carry the apartment's own breathing estimates.
        let log = run.logs.apartments.iter().find(|l| l.apartment_id == info.id).expect("a log per apartment");
        assert_eq!(log.breathing.iter().filter(|b| b.source == node).count(), estimates.len());
    }
    // The run's summary counts every apartment's estimates (the wing overview carries none).
    let in_recordings: usize = run.apartments.iter().map(|(rec, _)| rec.breathing.len()).sum();
    assert!(run.wing.breathing.is_empty());
    assert!(in_recordings > 0);
    assert_eq!(run.breathing_estimates(), in_recordings);

    // The site copy: the keyframed reduction of each full recording, named by
    // the wing (sha256), replaying every full frame within the tolerances.
    let mut run = run;
    let dir = std::env::temp_dir().join(format!("vigil-wing-shape-{}", std::process::id()));
    let (out, site) = (dir.join("out"), dir.join("site"));
    let written = output::write_run(&mut run, &out, Some(&site)).unwrap();
    let prov = output::Provenance {
        command: "recording_shape test".into(),
        stamp: output::Stamp::Commit("test".into()),
        inputs: Default::default(),
        uncalibrated_aid_places: Vec::new(),
        render_backend: Some(run.cost.camera_backend.into()),
    };
    output::update_manifest(&site, true, &written, &prov).unwrap();
    // The site manifest's entries are the contract's SiteFileEntry (what the day assembler reads).
    let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(site.join("manifest.json")).unwrap()).unwrap();
    let tol = keyframes::Tolerances::default();
    for ((rec, perception), info) in run.apartments.iter().zip(&run.wing.apartments) {
        // The perception site copy is the quantised reduction, frame for frame.
        let pfile = output::perception_file(&rec.meta.id);
        let pjson = output::read_json_bytes(&site.join(format!("{pfile}.gz"))).unwrap();
        assert_eq!(pjson, output::to_json(&output::site_perception(perception)).unwrap(), "{}", info.id);
        let p: vigil_contract::PerceptionRecording = serde_json::from_slice(&pjson).unwrap();
        assert_eq!(p.frames.len(), perception.frames.len());
        let file = output::apartment_file(&run.wing.meta.id, &info.id);
        let site_json = output::read_json_bytes(&site.join(format!("{file}.gz"))).unwrap();
        assert_eq!(info.recording_sha256.as_deref(), Some(output::sha256_hex(&site_json).as_str()), "{}", info.id);
        let entry: vigil_contract::SiteFileEntry =
            serde_json::from_value(manifest["files"][format!("{file}.gz")].clone()).unwrap();
        assert_eq!(Some(entry.sha256.as_str()), info.recording_sha256.as_deref());
        assert_eq!(entry.source_sha256, Some(output::sha256_hex(&std::fs::read(out.join(&file)).unwrap())));
        // It names the renderer that made the run's camera images.
        assert_eq!(entry.render_backend.as_deref(), Some(run.cost.camera_backend), "{}", info.id);
        let reduction = entry.reduction.expect("a reduced site copy names its reduction");
        assert!(reduction.method.starts_with("keyframes") && !reduction.steps.is_empty());
        let kept: Recording = serde_json::from_slice(&site_json).unwrap();
        assert!(kept.frames.len() < rec.frames.len(), "{}: nothing dropped", info.id);
        assert_eq!((kept.frames.first().map(|f| f.t), kept.frames.last().map(|f| f.t)), (rec.frames.first().map(|f| f.t), rec.frames.last().map(|f| f.t)));
        assert!(keyframes::worst_violation(&rec.frames, &kept.frames, &tol) <= 1.0, "{}", info.id);
        assert_eq!(serde_json::from_slice::<Recording>(&std::fs::read(out.join(&file)).unwrap()).unwrap().frames.len(), rec.frames.len(), "the run folder keeps every frame");
    }

    let rec = &run.apartments[0].0;
    let mut v = serde_json::to_value(rec).unwrap();
    let o = v.as_object_mut().unwrap();
    for k in ["lidarSpec", "navMap", "radarTraces"] {
        assert!(o.remove(k).is_some(), "{k} not serialised");
    }
    o["meta"].as_object_mut().unwrap().remove("apartment");
    let old: Recording = serde_json::from_value(v).unwrap();
    assert!(old.lidar_spec.is_none() && old.nav_map.is_none() && old.radar_traces.is_empty());
    assert!(old.meta.apartment.is_none());
}
