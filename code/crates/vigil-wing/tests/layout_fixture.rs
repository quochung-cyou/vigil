//! The committed wing layout fixture (fixtures/wing/layout.json) is a
//! generated copy with one source, `vigil_wing::layout::build()`: it must be
//! byte for byte what the generator writes from it now, so a layout change
//! that leaves it stale fails here. Its apartments carry their care places
//! (the demo's commissioning), each apartment's own mission places through
//! the placement that puts it in the wing; a run's recording carries none.
//!
//! Regenerate it (from code/), then re-record it in the fixtures manifest:
//!
//!   cargo run --release -p vigil-wing --bin vigil_wing_record -- --layout-only --out ../fixtures/wing/layout.json
//!   python3 ../tools/fixtures/fixtures.py add fixtures/wing/layout.json --generator … --command … --commit … --note …

use vigil_contract::{fixtures, ApartmentPlaces, Layout, WingApartment, P2};
use vigil_nav::geom::wrap;
use vigil_wing::output::{layout_record_json, LAYOUT_FIXTURE};

const REGENERATE: &str = "(cd code && cargo run --release -p vigil-wing --bin vigil_wing_record -- --layout-only --out ../fixtures/wing/layout.json), then re-record it: python3 tools/fixtures/fixtures.py add fixtures/wing/layout.json …";

/// The committed fixture's bytes.
fn committed() -> Vec<u8> {
    let path = fixtures::path(env!("CARGO_MANIFEST_DIR"), LAYOUT_FIXTURE);
    fixtures::read_json_bytes(&path).unwrap_or_else(|e| panic!("{LAYOUT_FIXTURE}: {e}; generate it: {REGENERATE}"))
}

/// The committed fixture's layout and apartments.
fn committed_record() -> (Layout, Vec<WingApartment>) {
    let v: serde_json::Value = serde_json::from_slice(&committed()).expect("JSON");
    let layout: Layout = serde_json::from_value(v["layout"].clone()).expect("the layout");
    let apartments: Vec<WingApartment> = serde_json::from_value(v["apartments"].clone()).expect("the apartments");
    (layout, apartments)
}

fn places_of(a: &WingApartment) -> &ApartmentPlaces {
    a.places.as_ref().unwrap_or_else(|| panic!("{}: the fixture's apartment has no care places", a.id))
}

#[test]
fn the_committed_wing_layout_fixture_is_the_generators_output() {
    let committed = committed();
    let wing = vigil_wing::layout::build();
    let fresh = layout_record_json(&wing).expect("the layout record");
    if committed != fresh {
        let at = committed.iter().zip(&fresh).position(|(a, b)| a != b).unwrap_or(committed.len().min(fresh.len()));
        panic!(
            "{LAYOUT_FIXTURE} is stale: it differs from the wing's layout record from vigil_wing::layout::build() at byte {at} ({} bytes committed, {} fresh); regenerate it: {REGENERATE}",
            committed.len(),
            fresh.len()
        );
    }
    // It reads back as the wing's layout and apartments, each with its care
    // places: a run's apartments (`Wing::apartments`) and the places only.
    let v: serde_json::Value = serde_json::from_slice(&committed).expect("JSON");
    assert_eq!(v.as_object().map(|o| o.len()), Some(2), "layout and apartments only");
    let (layout, apartments) = committed_record();
    assert_eq!(layout, wing.layout);
    assert_eq!(apartments.len(), 8);
    let run = wing.apartments();
    for (slot, (a, r)) in apartments.iter().zip(&run).enumerate() {
        assert_eq!(a.places, Some(wing.care_places(slot)), "{}", a.id);
        assert_eq!(&WingApartment { places: None, ..a.clone() }, r, "{}: only the care places are added", a.id);
    }
}

/// (a) Every apartment's care places in the fixture are its World's mission
/// places (vigil-world `world::mission_places` of the apartment its World
/// builds for its resident, `apartment::build_for`) through the placement
/// that puts the apartment in the wing (`layout::placement`), to 1e-6 m and
/// 1e-6 rad; that placement is the fixture's own origin and yaw.
#[test]
fn the_fixtures_care_places_are_each_apartments_mission_places_through_its_placement() {
    const M: f32 = 1e-6;
    const RAD: f32 = 1e-6;
    let (_, apartments) = committed_record();
    let roster = vigil_day::residents::roster();
    assert_eq!(apartments.len(), 8);
    let near = |what: &str, id: &str, got: P2, want: P2| {
        let d = (got[0] - want[0]).abs().max((got[1] - want[1]).abs());
        assert!(d <= M, "{id} {what}: the fixture's {got:?} vs {want:?} through the placement, {d:e} m apart");
    };
    let turned = |what: &str, id: &str, got: f32, want: f32| {
        let d = wrap(got - want).abs();
        assert!(d <= RAD, "{id} {what}: the fixture's {got} vs {want} rad through the placement, {d:e} rad apart");
    };
    for (i, a) in apartments.iter().enumerate() {
        let pl = vigil_wing::layout::placement(i);
        near("origin", &a.id, a.origin, pl.origin);
        turned("yaw", &a.id, a.yaw_rad, pl.yaw);
        let own = vigil_world::apartment::build_for(roster[i].uses_walking_aid);
        let m = vigil_world::world::mission_places(&own);
        let p = places_of(a);
        let dock = pl.pose_to_wing(m.dock);
        near("dock", &a.id, [p.dock[0], p.dock[1]], [dock.x, dock.y]);
        turned("dock heading", &a.id, p.dock[2], dock.yaw);
        near("wait point", &a.id, p.wait_point, pl.to_wing(m.wait_point));
        near("aid bedside", &a.id, p.aid_bedside, pl.to_wing(own.places.aid_bedside));
        near("stand-up point", &a.id, p.stand_up, pl.to_wing(m.stand_up));
        turned("aid parked heading", &a.id, p.aid_parked_yaw, pl.yaw_to_wing(m.aid_parked_yaw));
    }
}

fn seg_dist(p: P2, a: P2, b: P2) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (qx, qy) = (a[0] + t * dx, a[1] + t * dy);
    ((p[0] - qx).powi(2) + (p[1] - qy).powi(2)).sqrt()
}

/// (b) Every care place lies inside a room of its apartment's floor plan
/// (the wing layout's rooms with the apartment's id as prefix, as the cloud's
/// demo cuts it, vigil-cloud `demo::floor_plan`), and the dock inside one or
/// within the robot's radius of a room's boundary: the rule the cloud checks
/// commissioned places with. The radius is the robot's base radius
/// (vigil-hw, `mission::robot_extent`), the smallest the robot has, so
/// the places pass the rule with any larger one.
#[test]
fn every_care_place_in_the_fixture_lies_in_a_room_of_its_apartment() {
    let (layout, apartments) = committed_record();
    let radius = vigil_robot::mission::robot_extent().0 as f32;
    for a in &apartments {
        let prefix = format!("{}/", a.id);
        let rooms: Vec<_> = layout.rooms.iter().filter(|r| r.id.starts_with(&prefix)).collect();
        assert!(!rooms.is_empty(), "{}: no rooms in the fixture's layout", a.id);
        let room_of = |p: P2| rooms.iter().find(|r| r.contains(p)).map(|r| r.id.as_str());
        let to_edge = |p: P2| {
            rooms
                .iter()
                .flat_map(|r| (0..r.polygon.len()).map(move |k| seg_dist(p, r.polygon[k], r.polygon[(k + 1) % r.polygon.len()])))
                .fold(f32::INFINITY, f32::min)
        };
        let p = places_of(a);
        for (what, at) in [("wait point", p.wait_point), ("aid bedside", p.aid_bedside), ("stand-up point", p.stand_up)] {
            let room = room_of(at).unwrap_or_else(|| panic!("{} {what} {at:?} lies in none of its rooms", a.id));
            eprintln!("{} {what} {at:?}: in {room}, {:.3} m from its rooms' nearest boundary", a.id, to_edge(at));
        }
        let dock = [p.dock[0], p.dock[1]];
        let (room, edge) = (room_of(dock), to_edge(dock));
        assert!(
            room.is_some() || edge <= radius,
            "{} dock {dock:?} lies in none of its rooms and {edge:.3} m from their boundary, beyond the robot's {radius} m",
            a.id
        );
        eprintln!("{} dock {dock:?}: in {}, {edge:.3} m from its rooms' nearest boundary (the robot's radius {radius} m)", a.id, room.unwrap_or("no room"));
    }
}

/// (c) A run's recording carries no care places: its apartments are
/// `Wing::apartments` (sim.rs), which leave them out, so they are absent
/// from its JSON; only the layout record fills them.
#[test]
fn a_runs_apartments_carry_no_care_places() {
    let wing = vigil_wing::layout::build();
    let run = wing.apartments();
    assert_eq!(run.len(), 8);
    for a in &run {
        assert!(a.places.is_none(), "{}", a.id);
        let v = serde_json::to_value(a).expect("JSON");
        assert!(v.get("places").is_none(), "{}: {v}", a.id);
    }
}
