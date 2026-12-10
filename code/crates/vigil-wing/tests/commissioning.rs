//! Commissioning (`vigil_wing_record --commissioning`): the nights that
//! measure the walker place bounds again after an aid place moved
//! (vigil-world `place_bounds`; docs/ROBOT_SENSORS.md, walker place bounds).
//!
//! The table here is the deployed one with its parking row 0.10 m from the
//! layout's parking place: a table measured before a layout moved the place.
//! Without the flag the World refuses it, as ever. With it the home runs on
//! the rows that still hold and the table's elsewhere bound, lists both the
//! layout's place without a row and the dropped row in every apartment, and
//! the run is not publishable: the night check fails it, its run folder's
//! manifest lists the places, and the site folder refuses it.
//!
//! The tables and folders are written under cargo's CARGO_TARGET_TMPDIR.

use std::path::PathBuf;
use vigil_contract::{SiteFileEntry, UncalibratedReason};
use vigil_wing::{apartment, layout, output, plan, story, WingConfig, WingSim};
use vigil_world::place_bounds::{PlaceBounds, AID_PLACE_NAMES};
use vigil_world::World;

/// A fresh scratch folder of this test.
fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("vigil-wing-commissioning-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The deployed table, changed by `edit`, written into a scratch folder.
fn table(name: &str, edit: impl FnOnce(&mut PlaceBounds)) -> PathBuf {
    let mut t = PlaceBounds::load(&PlaceBounds::path()).expect("the deployed table");
    edit(&mut t);
    let path = scratch(name).join("walker_place_bounds.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&t).unwrap()).unwrap();
    path
}

/// The layout's parking place, and the stale table's parking row 0.10 m from it.
fn parking() -> ([f32; 2], [f32; 2]) {
    let p = vigil_world::apartment::build().places.walker_start;
    (p, [p[0] + 0.10, p[1]])
}

/// The deployed table measured at a parking place 0.10 m from the layout's.
fn stale_table(name: &str) -> PathBuf {
    let (_, old) = parking();
    table(name, |t| t.places.iter_mut().find(|r| r.name == AID_PLACE_NAMES[0]).expect("the parking row").at = Some(old))
}

/// Apartment 1's World of the showcase night, on `cfg`.
fn world(cfg: &WingConfig) -> World {
    let wing = layout::build();
    World::new(&cfg.world(), apartment::setup(0, &wing, &plan::tonight()[0], None, cfg.apartment_seed(0)))
}

/// Without --commissioning a stale table is refused, as ever.
#[test]
#[should_panic(expected = "does not hold: measured at aid places")]
fn without_the_flag_a_stale_table_is_refused() {
    world(&WingConfig { place_bounds: stale_table("refused"), ..WingConfig::default() });
}

/// The refusal reads as it did before commissioning existed, word for word.
#[test]
fn the_refusal_without_the_flag_reads_as_before() {
    let cfg = WingConfig { place_bounds: stale_table("refusal-text"), ..WingConfig::default() };
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| world(&cfg))).map(|_| ()).expect_err("a stale table must not run");
    let msg = payload.downcast_ref::<String>().cloned().expect("a formatted panic message");
    let (layout_place, old) = parking();
    let bedside = vigil_world::apartment::build().places.aid_bedside;
    let expected = format!(
        "apt-1: {} does not hold: measured at aid places {:?}, the layout's are {:?}; re-measure it (docs/ROBOT_SENSORS.md, walker place bounds)",
        cfg.place_bounds.display(),
        vec![old, bedside],
        [layout_place, bedside]
    );
    assert_eq!(msg, expected);
}

/// Commissioning never makes a table measured with another model hold.
/// A table with the standing point's row (D-30's rule 2, K2; vigil-world
/// `place_bounds::table_places`): the World holds it to the layout's
/// standing point as well as the aid places (`PlaceBounds::held_places`),
/// so it runs. Its row 0.10 m from the layout's standing point, it is
/// refused, as a stale aid-place row is.
#[test]
fn a_table_with_the_standing_row_runs_held_to_the_standing_point() {
    let standing = vigil_world::apartment::build().places.standing_at_bed;
    let with_row = |name: &str, at: [f32; 2]| {
        table(name, |t| {
            let mut row = t.places.iter().find(|r| r.name == AID_PLACE_NAMES[1]).expect("the bedside row").clone();
            (row.name, row.at) = (vigil_world::place_bounds::STANDING_PLACE.1.into(), Some(at));
            t.places.push(row);
        })
    };
    let at_point = WingConfig { place_bounds: with_row("k2", standing), ..WingConfig::default() };
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| world(&at_point)));
    assert!(ran.is_ok(), "the K2 table runs, held to the standing point");
    let moved = WingConfig { place_bounds: with_row("k2-moved", [standing[0] + 0.10, standing[1]]), ..WingConfig::default() };
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| world(&moved))).map(|_| ()).expect_err("a stale standing row must not run");
    let msg = payload.downcast_ref::<String>().cloned().expect("a formatted panic message");
    assert!(msg.contains("does not hold: measured at aid places"), "the stale standing row refused: {msg}");
}

#[test]
#[should_panic(expected = "does not hold: measured with model 0000")]
fn commissioning_still_refuses_a_table_from_another_model() {
    let other = table("model", |t| t.model_sha256 = "0".repeat(64));
    world(&WingConfig { place_bounds: other, commissioning: true, ..WingConfig::default() });
}

/// The run on a stale table with --commissioning: it runs, lists every
/// apartment's uncalibrated places, fails the night check with its line,
/// writes its run folder with the places in every manifest entry, and is
/// refused by the site folder before anything is written there.
#[test]
fn a_commissioning_run_on_a_stale_table_runs_lists_its_places_and_is_not_publishable() {
    let (layout_place, old) = parking();
    let cfg = WingConfig { duration_s: 1.0, place_bounds: stale_table("run"), commissioning: true, ..WingConfig::default() };
    let sim = WingSim::new(cfg);
    let plans = sim.plans.clone();
    let mut run = sim.run();
    assert_eq!(run.wing.apartments.len(), 8);
    // Per apartment: the layout's place without a row, then the dropped row.
    let listed: Vec<(&str, &str, [f32; 2], UncalibratedReason)> =
        run.uncalibrated_aid_places.iter().map(|u| (u.apartment_id.as_str(), u.place.as_str(), u.at, u.reason)).collect();
    let expected: Vec<(&str, &str, [f32; 2], UncalibratedReason)> = run
        .wing
        .apartments
        .iter()
        .flat_map(|a| {
            [
                (a.id.as_str(), AID_PLACE_NAMES[0], layout_place, UncalibratedReason::NoRow),
                (a.id.as_str(), AID_PLACE_NAMES[0], old, UncalibratedReason::RowDropped),
            ]
        })
        .collect();
    assert_eq!(listed, expected);

    // The night check fails it with the line, and the acceptance records it.
    let failures = story::check(&run.wing, &run.logs, &plans, &[], &run.uncalibrated_aid_places, &run.kneels);
    let line = &failures.iter().find(|f| f.key == story::COMMISSIONING).expect("the commissioning failure").message;
    assert!(line.starts_with("commissioning run: uncalibrated aid places the walker's parking place at ") && line.ends_with("; not publishable"), "{line}");
    assert!(run.wing.apartments.iter().all(|a| line.contains(&a.id)), "{line}");
    let (blocking, _) = story::split_known(&failures);
    assert!(blocking.iter().any(|f| f.key == story::COMMISSIONING));
    let acceptance = story::acceptance(&run.wing, &failures);
    assert!(!acceptance.passed && acceptance.failures.contains(line));
    // The same run without uncalibrated places has no such failure.
    assert!(story::check(&run.wing, &run.logs, &plans, &[], &[], &[]).iter().all(|f| f.key != story::COMMISSIONING));

    // The site folder refuses it before anything is written, run folder included.
    let dir = scratch("run");
    let (out, site) = (dir.join("out"), dir.join("site"));
    let err = output::write_run(&mut run, &out, Some(&site)).unwrap_err();
    assert!(err.ends_with(line.as_str()), "{err}");
    assert!(!site.exists() && !out.exists());

    // The run folder: written, every manifest entry listing the places.
    let written = output::write_run(&mut run, &out, None).unwrap();
    let prov = output::Provenance {
        command: "commissioning test".into(),
        stamp: output::Stamp::Commit("test".into()),
        inputs: Default::default(),
        uncalibrated_aid_places: run.uncalibrated_aid_places.clone(),
        render_backend: None,
    };
    output::update_manifest(&out, false, &written, &prov).unwrap();
    let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(out.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(written.len(), 3 * 8 + 2, "every apartment's recording, perception and perception timing, the logs, the wing");
    for w in &written {
        let entry: SiteFileEntry = serde_json::from_value(manifest["files"][&w.file].clone()).unwrap();
        assert_eq!(entry.uncalibrated_aid_places, run.uncalibrated_aid_places, "{}", w.file);
        assert_eq!(entry.publish_refusal().as_deref(), Some(line.as_str()), "{}", w.file);
    }
    assert_eq!(manifest["files"][&written[0].file]["uncalibratedAidPlaces"][0]["reason"], "place moved: no row");
    // Nor can its entries be merged into a site folder afterwards.
    assert!(output::update_manifest(&site, true, &written, &prov).is_err());
    assert!(!site.exists());
}
