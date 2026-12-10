//! The resident's E-Call pendant through the World (vigil-world `pendant`):
//! a press goes over DEVICES' full-wave channel to the apartment's receiver
//! modem, through the RCU's bridge (vigil-nodes `ecall_modem`) and the
//! receiver (vigil-ecall), to the room node's care rules on the World's bus.
//!
//! Apartment 1 of the wing, at the wing's origin unrotated (vigil-wing
//! `layout::placement(0)`; the fitting checks it against the receiver
//! DEVICES solved). The resident: beside the bed, standing; and lying on the
//! bathroom floor at the toilet approach, the pelvis where a bathroom visit's
//! walk ends (0.6 m in front of the toilet) and the head away from it [D].
//! The en-suite door is the World's leaf as the home hands it at each step
//! (`AptNow::doors`): open square to its wall unless a test closes it; each
//! transmission reads the channel set it selects (`pendant::ensuite_door_state`).
//!
//! Each pair of units is calibrated as ledger N-08 builds it (vigil-ecall
//! `calibration`): factory records, then the dock at pairing before the
//! fitting, then the receiver's tracking from the modem's DEMMAFC0 readings.
//!
//! The link budgets are printed (`--nocapture`); what the tests assert is
//! what the model computes from DEVICES' maps and the datasheet numbers.

use std::f32::consts::FRAC_PI_2;
use std::sync::{Arc, OnceLock};
use vigil_contract::door::{varied_leaf, DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
use vigil_contract::{ChannelSet, DoorFrame, EnsuiteDoor, Layout, PendantLoss, Posture, ResidentInfo, WingApartment};
use vigil_core::care::{EventKind, Severity};
use vigil_core::state::PersonState;
use vigil_ecall::calibration::{ppm_hz, DOCK_FRAMES};
use vigil_ecall::frame::{Ack, Frame, Kind};
use vigil_ecall::pendant::{Action, Pendant, BURST_ATTEMPTS, BURST_GAP_MAX_S, BURST_GAP_MIN_S, GIVE_UP_S, SLOW_RETRY_S};
use vigil_ecall::radio::{inside_filter, offset_limit_hz, TxPower, SENSITIVITY_DBM};
use vigil_ecall::receiver::MISSING_AFTER_S;
use vigil_nav::Pose2;
use vigil_world::breathing::BreathingState;
use vigil_world::pendant::{self, draw_units, Budget, Calibration, EcallChannel, PendantInstall, Units, WornPendant, BODY_LOSS_DB, UNIT_AGE_YEARS};
use vigil_world::resident::body_points::torso;
use vigil_world::world::{AidMove, AptNow, AptSetup, Detail, ResidentNow, World, WorldConfig};

/// The tests' channel, the committed extract of DEVICES' maps (vigil-ecall
/// CHANNEL_EXTRACT), loaded once for every test through the layout guard for
/// the wing (`EcallChannel::extract`: the four door sets' committed manifests
/// must be the runs solved for it).
fn channel() -> Arc<EcallChannel> {
    static C: OnceLock<Arc<EcallChannel>> = OnceLock::new();
    C.get_or_init(|| {
        let (layout, apartments) = wing();
        Arc::new(EcallChannel::extract(&layout, &apartments).unwrap_or_else(|e| panic!("{e}")))
    })
    .clone()
}

fn install(origin: [f32; 2], yaw_rad: f32) -> PendantInstall {
    install_with(channel(), origin, yaw_rad)
}

fn install_with(channel: Arc<EcallChannel>, origin: [f32; 2], yaw_rad: f32) -> PendantInstall {
    PendantInstall { channel, origin, yaw_rad, body_loss_db: BODY_LOSS_DB }
}

/// The World's en-suite leaf (its apartment's varied leaf) at `open_rad`, as the
/// home hands it in `AptNow::doors`.
fn en_suite_leaf(open_rad: f32) -> DoorFrame {
    let layout = vigil_world::apartment::build().layout;
    let leaf = varied_leaf(&layout, "").unwrap().expect("the apartment's en-suite leaf");
    DoorFrame { id: leaf.id.clone(), open_rad }
}

/// The apartment at one step, as the home hands it to the World, the en-suite
/// leaf open square to its wall. The pendant's path reads the resident and
/// that leaf, not `people`, which stays empty here.
fn at(r: ResidentNow<'_>) -> AptNow<'_> {
    AptNow { people: Vec::new(), resident: r, doors: vec![en_suite_leaf(DOOR_OPEN_RAD)] }
}

/// The en-suite door the World takes from `at`'s leaf: open.
fn door_open() -> EnsuiteDoor {
    pendant::ensuite_door_state(&vigil_world::apartment::build().layout, &[en_suite_leaf(DOOR_OPEN_RAD)]).expect("the leaf's angle is handed")
}

/// The wing of today's standard apartment (vigil-wing `layout::build`) and its
/// apartments' placements, as the wing recording gives them (vigil-wing sim.rs):
/// what DEVICES' maps must be solved for (`pendant::check_runs`).
fn wing() -> (Layout, Vec<WingApartment>) {
    let w = vigil_wing::layout::build();
    let apartments = w
        .slots
        .iter()
        .map(|s| {
            serde_json::from_value(serde_json::json!({
                "id": s.id, "number": s.number, "name": format!("Room {}", s.number), "residentId": format!("resident-{}", s.number),
                "robotId": format!("robot-{}", s.number), "ceilingNodeId": format!("ceiling-node-{}", s.number),
                "origin": s.placement.origin, "yawRad": s.placement.yaw, "door": s.places.entry_door, "bed": s.places.in_bed,
                "dock": [s.places.robot_dock.x, s.places.robot_dock.y],
            }))
            .expect("a WingApartment's JSON")
        })
        .collect();
    (w.layout, apartments)
}

fn setup(seed: u64) -> AptSetup {
    let p = vigil_world::apartment::build().places;
    AptSetup {
        number: 1,
        id: "apt-1".into(),
        resident: ResidentInfo {
            id: "resident-1".into(),
            display_name: "Resident 1".into(),
            room: "apt-1/bedroom".into(),
            // Resident 1 walks with an aid in the wing (vigil-day's roster): apartment 1's
            // confirmed floor plan has the entry door's free-swing leaf, which the World's
            // apartment must match (`check_floor_plan`).
            uses_walking_aid: true,
            fall_risk: "high".into(),
        },
        // Resident 1's commissioned values (the demo home's file).
        thresholds: vigil_world::demo_home::home().thresholds("resident-1").unwrap().clone(),
        dispatch: vigil_world::demo_home::home().dispatch_policy.clone(),
        emergency_video: false,
        walker_start: Pose2 { x: p.walker_start[0], y: p.walker_start[1], yaw: 0.0 },
        seed,
        // Apartment 1: the site's origin, unturned (R1: given, never defaulted).
        site_from_apartment: vigil_world::site_frame::Placement::identity(),
    }
}

/// Apartment 1's World at `seed`, the pendant fitted at t = 0.
fn world(seed: u64) -> World {
    let cfg = WorldConfig { detail: Detail::Log, ..WorldConfig::default() };
    let mut w = World::new(&cfg, setup(seed));
    w.fit_pendant(0.0, install([0.0, 0.0], 0.0));
    w
}

/// Seed `seed`'s two units are inside the receive filter uncalibrated, at their age.
fn uncalibrated_inside(seed: u64) -> bool {
    inside_filter(draw_units(seed).1.uncalibrated_offset_hz(UNIT_AGE_YEARS))
}

/// The first seed from 1 whose two units are (or are not) inside the receive filter uncalibrated.
fn seed_with_units_inside(inside: bool) -> u64 {
    (1..).find(|&s| uncalibrated_inside(s) == inside).unwrap()
}

fn person<'a>(b: &'a BreathingState, pos: [f32; 2], yaw: f32, posture: Posture, state: PersonState, support_m: f32, inside: bool) -> ResidentNow<'a> {
    ResidentNow {
        inside,
        pos,
        yaw,
        state,
        aid: AidMove::Rest,
        walk_speed_m_s: 0.6,
        on_floor: posture == Posture::OnFloor,
        torso: torso(pos, yaw, posture, support_m),
        breathing: b,
    }
}

/// Standing beside the bed where one stands up from it, facing the room (south).
fn beside_bed(b: &BreathingState) -> ResidentNow<'_> {
    let p = vigil_world::apartment::build().places;
    person(b, p.standing_at_bed, -FRAC_PI_2, Posture::Standing, PersonState::Standing, 0.0, true)
}

/// Lying on the bathroom floor at the toilet approach.
fn bathroom_floor(b: &BreathingState) -> ResidentNow<'_> {
    let p = vigil_world::apartment::build().places;
    person(b, p.bathroom_inside, p.toilet_yaw, Posture::OnFloor, PersonState::LyingOnFloor, 0.0, true)
}

fn in_bed(b: &BreathingState) -> ResidentNow<'_> {
    let p = vigil_world::apartment::build().places;
    person(b, p.in_bed, std::f32::consts::PI, Posture::Lying, PersonState::LyingInBed, p.mattress_m, true)
}

/// The walls the straight line from `a` to `b` crosses (the full-wave map
/// counts every wall the wave meets; this only names the direct path's).
fn walls_on_the_line(layout: &Layout, a: [f64; 2], b: [f64; 2]) -> Vec<String> {
    let mut out = Vec::new();
    for w in &layout.walls {
        let (p, q) = ([w.a[0] as f64, w.a[1] as f64], [w.b[0] as f64, w.b[1] as f64]);
        let r = [b[0] - a[0], b[1] - a[1]];
        let s = [q[0] - p[0], q[1] - p[1]];
        let den = r[0] * s[1] - r[1] * s[0];
        if den.abs() < 1e-12 {
            continue;
        }
        let d = [p[0] - a[0], p[1] - a[1]];
        let (t, u) = ((d[0] * s[1] - d[1] * s[0]) / den, (d[0] * r[1] - d[1] * r[0]) / den);
        if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
            let along = u * (s[0].hypot(s[1]));
            let gap = layout.openings.iter().find(|o| o.wall_id == w.id && (o.offset_m as f64..=(o.offset_m + o.width_m) as f64).contains(&along));
            out.push(match gap {
                Some(o) => format!("{} through {} (open)", w.id, o.id),
                None => w.id.clone(),
            });
        }
    }
    out
}

fn print_budget(place: &str, b: &Budget) {
    print_budget_in(&vigil_world::apartment::build().layout, place, b)
}

fn print_budget_in(layout: &Layout, place: &str, b: &Budget) {
    let walls = walls_on_the_line(layout, [b.pendant_m[0], b.pendant_m[1]], [b.receiver_m[0], b.receiver_m[1]]);
    println!(
        "E-Call {place}: pendant {:?} m, receiver {:?} m, {:.2} m; walls on the direct line: {walls:?}; en-suite door {:?}, \
         channel set {:?}; map height {:.2} m; path gain {:.1} dB; TX {:+.0} dBm, body loss {:.0} dB; RX {:.1} dBm vs sensitivity \
         {SENSITIVITY_DBM:.0} dBm: margin {:.1} dB; frame success {:.9}; ack RX {:.1} dBm, ack success {:.9}; the pair's carrier offset \
         {:+.0} Hz, filter holds ±{:.0} Hz",
        b.pendant_m.map(|v| (v * 1000.0).round() / 1000.0),
        b.receiver_m,
        b.distance_m,
        b.ensuite_door,
        b.channel_set,
        b.map_height_m,
        b.path_gain_db,
        pendant::PENDANT_TX.dbm(),
        b.body_loss_db,
        b.rx_dbm,
        b.margin_db,
        b.frame_success,
        b.ack_rx_dbm,
        b.ack_success,
        b.offset_hz,
        b.offset_limit_hz,
    );
    for loss in [0.0, 5.0, 10.0] {
        let rx = pendant::PENDANT_TX.dbm() + b.path_gain_db - loss;
        println!("  body loss {loss:>4.0} dB: RX {rx:.1} dBm, margin {:.1} dB", rx - SENSITIVITY_DBM);
    }
}

/// The pair's carrier offset uncalibrated, on the factory records, as the dock read
/// it, and once docked (ledger N-08).
fn print_calibration(seed: u64, units: &Units, c: &Calibration) {
    println!(
        "E-Call calibration, seed {seed}: uncalibrated {:+.0} Hz (pendant {:+.3} ppm, receiver {:+.3} ppm at {UNIT_AGE_YEARS} y); \
         factory records {:+} / {:+} steps: {:+.1} Hz; the dock read {} frames, {:+.1} Hz, wrote {:+} steps{}; docked {:+.1} Hz",
        units.uncalibrated_offset_hz(UNIT_AGE_YEARS),
        units.pendant.error_ppm(UNIT_AGE_YEARS),
        units.receiver.error_ppm(UNIT_AGE_YEARS),
        c.pendant_factory_steps,
        c.receiver_factory_steps,
        c.factory_offset_hz,
        c.dock.frames,
        c.dock.offset_hz,
        c.dock.correction_steps,
        if c.dock.saturated { " (saturated)" } else { "" },
        c.docked_offset_hz,
    );
}

/// The committed extract comes in only through the layout guard
/// (`EcallChannel::extract`, `pendant::check_extract_runs`): its four door
/// sets' committed manifests are the runs solved for this wing, so the wing
/// takes it; a wing a millimetre off (one wall's end) refuses all four runs,
/// naming both fingerprints. A night's maps come in through the same guard
/// (`pendant::check_runs`; its tests on a synthetic full set are vigil-world's
/// pendant unit tests).
#[test]
fn devices_maps_come_in_only_for_the_wing_they_were_solved_for() {
    let (layout, apartments) = wing();
    assert!(EcallChannel::extract(&layout, &apartments).is_ok());
    let mut moved = layout.clone();
    moved.walls[0].a[0] += 0.001;
    let e = EcallChannel::extract(&moved, &apartments).err().expect("another wing refuses the extract");
    println!("{e}");
    let fingerprint = |doors| vigil_ecall::radio_inputs::RadioInputs::from_layout(&moved, &apartments, doors).fingerprint();
    for want in [
        "the committed extract".to_string(),
        "4 of the 4 runs were not solved for this wing".to_string(),
        format!("but this layout is {}", fingerprint(vigil_ecall::radio_inputs::InteriorDoors::Open)),
        format!("but this layout is {}", fingerprint(vigil_ecall::radio_inputs::InteriorDoors::Closed)),
    ] {
        assert!(e.contains(&want), "{want:?} is not in the refusal: {e}");
    }
}

/// The scripted night of M4 with the solved maps: the en-suite leaf closed
/// during a press, so the press records the door closed and its attempt reads
/// the closed set. It needs the solved four-set (`$VIGIL_ECALL_CHANNEL`, through
/// the layout guard for the wing) and the walker place bounds of #139.
#[test]
#[ignore = "needs VIGIL_ECALL_CHANNEL (the solved four-set) and #139"]
fn a_night_with_the_en_suite_door_closed_during_a_press() {
    let (layout, apartments) = wing();
    let channel = Arc::new(EcallChannel::load_for_night(&layout, &apartments).unwrap_or_else(|e| panic!("{e}")));
    let seed = seed_with_units_inside(true);
    let cfg = WorldConfig { detail: Detail::Log, ..WorldConfig::default() };
    let mut w = World::new(&cfg, setup(seed));
    w.fit_pendant(0.0, install_with(channel, [0.0, 0.0], 0.0));
    let breathing = BreathingState::new(14.0, 0.005);
    let r = beside_bed(&breathing);
    let closed = || AptNow { people: Vec::new(), resident: r, doors: vec![en_suite_leaf(DOOR_CLOSED_RAD)] };
    let mut t = 0.0f32;
    while t < 60.0 {
        t += 0.25;
        assert!(w.step_pendant(t, &at(r)).is_empty(), "t = {t}");
    }
    // The resident's door is shut, then they press.
    w.step_pendant(60.25, &closed());
    w.press_pendant(60.5, &closed());
    let press = &w.pendant_presses()[0];
    assert_eq!((press.ensuite_door, press.channel_set), (EnsuiteDoor::Closed, ChannelSet::Closed), "{press:?}");
    assert_eq!(press.attempts[0].channel_set, Some(ChannelSet::Closed), "{press:?}");
}

/// N-07: presses from the en-suite's floor (`apartment::en_suite`), lying,
/// and beside the bed. The lying poses are physical ones, from the en-suite's
/// pose set (vigil-world `pose_check::en_suite_lying`, a 0.10 m grid at the
/// quarter turns; the body goes into no wall and no item): the one nearest
/// the toilet approach (`bathroom_inside`, where the walk to the WC ends), and the
/// one nearest the curtained shower's centre with the pelvis inside the
/// shower. Printed with the point each replaces. The budgets read the maps
/// solved for this layout, through the layout guard (above).
#[test]
fn presses_from_the_en_suite_floor() {
    use vigil_world::pose_check::{en_suite_lying, room_camera, Lying};
    let breathing = BreathingState::new(14.0, 0.005);
    let a = vigil_world::apartment::build();
    let p = a.places;
    let shower = vigil_world::apartment::en_suite().fittings.shower;
    let centre = [(shower[0] + shower[2]) / 2.0, (shower[1] + shower[3]) / 2.0];
    let poses = en_suite_lying(&room_camera(&a), &a, 0.10);
    let dist = |q: &Lying, t: [f32; 2]| (q.pelvis[0] - t[0]).hypot(q.pelvis[1] - t[1]);
    let nearest = |t: [f32; 2], keep: &dyn Fn(&Lying) -> bool| *poses.inside.iter().filter(|q| keep(q)).min_by(|a, b| dist(a, t).total_cmp(&dist(b, t))).expect("a physical lying pose");
    let in_shower = |q: &Lying| (shower[0]..=shower[2]).contains(&q.pelvis[0]) && (shower[1]..=shower[3]).contains(&q.pelvis[1]);
    let at_wc = nearest(p.bathroom_inside, &|_| true);
    let at_shower = nearest(centre, &in_shower);
    for (what, target, q) in [("the toilet approach", p.bathroom_inside, at_wc), ("the shower's centre", centre, at_shower)] {
        println!(
            "E-Call en-suite pose nearest {what} ({:.2}, {:.2}): the pelvis at ({:.2}, {:.2}), yaw {:+.2}, {:.2} m from it (of {} physical lying poses in the en-suite)",
            target[0],
            target[1],
            q.pelvis[0],
            q.pelvis[1],
            q.yaw,
            dist(&q, target),
            poses.inside.len()
        );
    }
    let w = WornPendant::fit(&setup(seed_with_units_inside(true)), install([0.0, 0.0], 0.0), 0.0).expect("fitted");
    for (place, r) in [
        ("lying near the toilet approach", person(&breathing, at_wc.pelvis, at_wc.yaw, Posture::OnFloor, PersonState::LyingOnFloor, 0.0, true)),
        ("lying in the shower", person(&breathing, at_shower.pelvis, at_shower.yaw, Posture::OnFloor, PersonState::LyingOnFloor, 0.0, true)),
        ("beside the bed", person(&breathing, p.standing_at_bed, -FRAC_PI_2, Posture::Standing, PersonState::Standing, 0.0, true)),
    ] {
        let b = w.budget(&r, door_open()).expect("inside the apartment");
        print_budget_in(&a.layout, place, &b);
        assert!(b.margin_db.is_finite());
    }
}

#[test]
fn a_press_beside_the_bed_reaches_the_care_rules_through_the_bridge() {
    let seed = seed_with_units_inside(true);
    let mut w = world(seed);
    let breathing = BreathingState::new(14.0, 0.005);
    let r = beside_bed(&breathing);
    let b = w.pendant().unwrap().budget(&r, door_open()).unwrap();
    print_budget("beside the bed", &b);
    print_calibration(seed, &draw_units(seed).1, w.pendant().unwrap().calibration().unwrap());
    assert!(b.inside_filter(), "seed {seed}'s units are inside the filter");
    // DEVICES' map: -40.7 dB over 3.66 m in the bedroom, no wall between.
    assert!((b.path_gain_db + 40.7).abs() < 0.05, "path gain {}", b.path_gain_db);
    assert_eq!((b.frame_success, b.ack_success), (1.0, 1.0), "the model gives no bit error at {:.1} dBm", b.rx_dbm);

    let alerts = w.press_pendant(10.0, &at(r));
    assert_eq!(alerts.iter().map(|a| (a.kind, a.severity)).collect::<Vec<_>>(), [(EventKind::ECall, Severity::Alarm)]);
    assert!(alerts[0].message.contains(&format!("{:08X}", pendant::pendant_id(1))), "{}", alerts[0].message);
    let node = w.setup().node_id();
    assert!(w.events().iter().any(|e| e.kind == EventKind::ECall && e.source == node), "recorded as the room node's");
    let episodes = w.episodes();
    assert_eq!(episodes.len(), 1);
    assert_eq!(episodes[0].headlines[0].kind, EventKind::ECall);
    assert!(w.episode_key().is_some(), "the staff app's commands can name the E-Call episode");

    // The first transmission is heard and acknowledged: no retry follows.
    let after = w.step_pendant(70.0, &at(r));
    assert!(after.is_empty(), "{after:?}");
    let press = &w.pendant_presses()[0];
    assert_eq!(press.attempts.len(), 1, "{press:?}");
    assert_eq!((press.attempts[0].lost, press.attempts[0].acked), (None, true));
    assert!(press.heard_t.unwrap() > 10.0 && press.heard_t.unwrap() < 10.05, "{press:?}");
    assert!(press.acked_t.unwrap() < 10.0 + 0.030 + 0.0208, "the ack is inside the pendant's 30 ms listen: {press:?}");
    assert_eq!(press.gave_up_t, None);
}

#[test]
fn a_press_from_the_bathroom_floor_at_the_toilet_approach() {
    let seed = seed_with_units_inside(true);
    let mut w = world(seed);
    let breathing = BreathingState::new(14.0, 0.005);
    let r = bathroom_floor(&breathing);
    let b = w.pendant().unwrap().budget(&r, door_open()).unwrap();
    print_budget("on the bathroom floor at the toilet approach", &b);
    assert!(b.inside_filter(), "seed {seed}'s units are inside the filter");
    // What DEVICES' map gives here (the chest 0.18 m up, read at the 0.15 m map):
    // -43.9 dB, the bedroom's east wall and the bathroom's south wall on the direct
    // line, so -43.9 dBm with 10 dB of body loss, 74.1 dB over the sensitivity, where
    // the model has no bit error.
    assert_eq!(b.map_height_m, 0.15);
    assert!((b.path_gain_db + 43.9).abs() < 0.05, "path gain {}", b.path_gain_db);
    assert!((b.rx_dbm - (pendant::PENDANT_TX.dbm() + b.path_gain_db - BODY_LOSS_DB)).abs() < 1e-9);
    assert_eq!((b.frame_success, b.ack_success), (1.0, 1.0));

    // So the press is heard and acknowledged on its first transmission.
    let alerts = w.press_pendant(100.0, &at(r));
    let press = w.pendant_presses()[0].clone();
    println!("E-Call bathroom floor press: {press:?}");
    assert_eq!(alerts.iter().map(|a| (a.kind, a.severity)).collect::<Vec<_>>(), [(EventKind::ECall, Severity::Alarm)]);
    assert_eq!(press.attempts.len(), 1);
    assert_eq!((press.attempts[0].lost, press.attempts[0].acked), (None, true));
    assert!(press.heard_t.is_some() && press.acked_t.is_some());
}

/// A pair outside the receive filter uncalibrated (the first such seed from 1)
/// is read at the dock through its wide filter and corrected there (ledger
/// N-08), so a press beside the bed is heard and acknowledged on its first
/// transmission.
#[test]
fn a_pair_outside_the_filter_uncalibrated_is_heard_after_the_dock() {
    let seed = seed_with_units_inside(false);
    let (_, units) = draw_units(seed);
    let mut w = world(seed);
    let breathing = BreathingState::new(14.0, 0.005);
    let r = beside_bed(&breathing);
    let c = *w.pendant().unwrap().calibration().expect("calibrated at the fitting");
    print_calibration(seed, &units, &c);
    let uncalibrated = units.uncalibrated_offset_hz(UNIT_AGE_YEARS);
    assert!(!inside_filter(uncalibrated), "seed {seed}: {uncalibrated:.0} Hz uncalibrated");
    // The dock read the factory records' offset through the wide filter, and its correction brought the pair in.
    assert_eq!((c.dock.frames, c.dock.saturated), (DOCK_FRAMES, false), "{c:?}");
    assert!((c.dock.offset_hz - c.factory_offset_hz).abs() < 40.0 && c.docked_offset_hz.abs() < 40.0, "{c:?}");
    let b = w.pendant().unwrap().budget(&r, door_open()).unwrap();
    print_budget("beside the bed, a pair outside the filter uncalibrated", &b);
    assert!(b.inside_filter() && b.margin_db > 40.0, "seed {seed}: {b:?}");

    let alerts = w.press_pendant(10.0, &at(r));
    assert_eq!(alerts.iter().map(|a| (a.kind, a.severity)).collect::<Vec<_>>(), [(EventKind::ECall, Severity::Alarm)]);
    let press = &w.pendant_presses()[0];
    assert_eq!(press.attempts.len(), 1, "{press:?}");
    assert_eq!((press.attempts[0].lost, press.attempts[0].acked), (None, true));
}

/// The protocol's retries in the World: a press with no link (the wearer out
/// of the apartment, where the World has no position for them) is sent in a
/// burst at 0.5-1.5 s, then every 30 s, and given up after 10 min; nothing
/// reaches the care rules.
#[test]
fn a_press_with_no_link_is_retried_and_given_up() {
    let seed = seed_with_units_inside(true);
    let mut w = world(seed);
    let breathing = BreathingState::new(14.0, 0.005);
    let r = ResidentNow { inside: false, ..beside_bed(&breathing) };

    let mut alerts = w.press_pendant(10.0, &at(r));
    let mut t = 10.0;
    while t < 10.0 + GIVE_UP_S as f32 + 60.0 {
        t += 0.25;
        alerts.extend(w.step_pendant(t, &at(r)));
    }
    assert!(alerts.is_empty(), "nothing reached the care rules: {alerts:?}");
    assert!(w.episodes().is_empty());
    let press = &w.pendant_presses()[0];
    assert!(press.attempts.iter().all(|a| a.lost == Some(PendantLoss::OutOfApartment) && !a.acked && a.rx_dbm.is_none()), "{press:?}");
    assert_eq!((press.heard_t, press.acked_t), (None, None));
    // The protocol's retries: the burst at 0.5-1.5 s, then every 30 s, until it gives up after 10 min.
    let ts: Vec<f64> = press.attempts.iter().map(|a| a.t as f64).collect();
    for (k, g) in ts.windows(2).map(|w| w[1] - w[0]).enumerate() {
        if k + 1 < BURST_ATTEMPTS as usize {
            assert!((BURST_GAP_MIN_S - 1e-3..BURST_GAP_MAX_S).contains(&g), "burst gap {k}: {g}");
        } else {
            assert!((g - SLOW_RETRY_S).abs() < 1e-3, "slow gap {k}: {g}");
        }
    }
    let gave_up = press.gave_up_t.expect("the pendant gives up") as f64;
    assert!(gave_up - press.t as f64 > GIVE_UP_S && gave_up - ts[ts.len() - 1] < SLOW_RETRY_S + 1e-3, "{press:?}");
    println!("  {} transmissions, gave up at {gave_up:.1} s", ts.len());
}

#[test]
fn the_frames_on_air_are_vigil_ecalls_own() {
    let seed = seed_with_units_inside(true);
    let mut w = world(seed);
    let breathing = BreathingState::new(14.0, 0.005);
    w.press_pendant(10.0, &at(beside_bed(&breathing)));
    // In bed, past the next check-in (10 min after the acknowledgement).
    let r = in_bed(&breathing);
    let mut t = 10.0;
    while t < 700.0 {
        t += 1.0;
        assert!(w.step_pendant(t, &at(r)).is_empty());
    }
    let p = w.pendant().unwrap();
    let key = p.pairing().key;
    let air = p.on_air();
    // The dock's check-ins before the fitting, then the night's.
    let (dock, night) = air.split_at(air.iter().position(|a| a.t >= 0.0).unwrap());
    assert!(dock.len() == DOCK_FRAMES && dock.iter().all(|a| a.frame.kind == Kind::Supervision), "{dock:?}");
    assert_eq!(night.iter().map(|a| a.frame.kind).collect::<Vec<_>>(), [Kind::Alarm, Kind::Supervision]);
    for a in air {
        assert_eq!(a.bytes, a.frame.encode(&key), "vigil-ecall's encoder");
        assert_eq!(Frame::decode(&a.bytes, &key), Ok(a.frame));
    }
    // vigil-ecall's own pendant, factory-new from the dock's start, checking in on it,
    // pressed at the same time and acknowledged: the same frames at the same times.
    let transmitted = |acts: Vec<Action>| acts.into_iter().find_map(|a| if let Action::Transmit(f) = a { Some(f) } else { None }).unwrap();
    let mut own = Pendant::new(p.pairing().pendant, TxPower::Dbm10, 0, p.paired_from_t());
    for a in dock {
        let t = own.next_wake();
        let f = transmitted(own.tick(t));
        assert_eq!((f.encode(&key), t), (a.bytes.clone(), a.t));
        own.on_ack(&Ack::plain(f.pendant, f.counter));
    }
    let first = transmitted(own.press(10.0));
    assert_eq!(first.encode(&key), night[0].bytes);
    own.acked(first.counter);
    let t_check = own.next_wake();
    let check = transmitted(own.tick(t_check));
    assert_eq!((check.encode(&key), t_check), (night[1].bytes.clone(), night[1].t));
}

#[test]
fn the_pendant_is_deterministic_per_seed() {
    let seed = seed_with_units_inside(true);
    let run = |seed: u64| {
        let mut w = world(seed);
        let breathing = BreathingState::new(14.0, 0.005);
        let r = bathroom_floor(&breathing);
        w.press_pendant(5.0, &at(r));
        w.step_pendant(60.0, &at(r));
        let p = w.pendant().unwrap();
        (p.pairing().clone(), p.units(), p.on_air().to_vec(), w.pendant_presses().to_vec(), p.calibration().copied())
    };
    let (a, b) = (run(seed), run(seed));
    assert_eq!(a, b);
    let c = run(seed + 1);
    assert_ne!(a.0.key, c.0.key);
    assert_ne!(a.1, c.1);
    assert_eq!(draw_units(seed), draw_units(seed));
}

/// The share of (pendant, receiver) pairs inside the receive filter
/// uncalibrated, drawn as the World draws its units (vigil-ecall
/// `units::draw_units`); and the PHY vigil-ecall's link model and
/// vigil_hw::radio state agree. Without the maps.
#[test]
fn the_share_of_unit_pairs_inside_the_receive_filter() {
    let n = 200_000u64;
    let offset = |s: u64| draw_units(s).1.uncalibrated_offset_hz(UNIT_AGE_YEARS);
    let inside = (0..n).filter(|&s| inside_filter(offset(s))).count();
    let share = inside as f64 / n as f64;
    let drift_only = (0..n)
        .filter(|&s| {
            let (_, u) = draw_units(s);
            inside_filter(ppm_hz(u.pendant.drift_ppm() - u.receiver.drift_ppm()))
        })
        .count();
    let worst = (0..n).map(|s| offset(s).abs()).fold(0.0, f64::max);
    println!(
        "E-Call units: {:.2} % of {n} pairs inside the filter uncalibrated (±{:.0} Hz = ±{:.3} ppm between the two); \
         {:.2} % if only the temperature, load and supply terms were left; largest |offset| {worst:.0} Hz",
        100.0 * share,
        offset_limit_hz(),
        offset_limit_hz() / vigil_hw::radio::PHY.carrier_hz * 1e6,
        100.0 * drift_only as f64 / n as f64
    );
    assert!(share > 0.0 && share < 1.0, "without the per-unit calibration the budget does not close: {share}");
    // vigil_hw's budget: temperature, load and supply alone (±0.7 ppm) fit the ±0.777 ppm each.
    assert_eq!(drift_only as u64, n);
    // One PHY: what vigil-ecall's link model runs on is vigil_hw's.
    let phy = vigil_hw::radio::PHY;
    assert_eq!((phy.bit_rate_hz, phy.deviation_hz, phy.carrier_hz), (vigil_ecall::radio::BIT_RATE, vigil_ecall::radio::DEVIATION_HZ, vigil_ecall::radio::CENTRE_HZ));
    assert_eq!(phy.signal_bw_hz(), vigil_ecall::radio::carson_bandwidth_hz());
    assert!((offset_limit_hz() / phy.carrier_hz * 1e6 - 2.0 * phy.allowed_ppm()).abs() < 1e-12);
}

/// Through the World's own fitting (the factory records, then the dock, ledger
/// N-08), every pair of the first 2000 seeds is inside the receive filter once
/// docked; how many the factory records alone would hold is printed.
#[test]
fn every_pair_is_inside_the_filter_once_docked() {
    let fitted = 2_000u64;
    let (mut factory_inside, mut worst_factory, mut worst_docked) = (0usize, 0.0f64, 0.0f64);
    for s in 0..fitted {
        let w = WornPendant::fit(&setup(s), install([0.0, 0.0], 0.0), 0.0).unwrap_or_else(|e| panic!("seed {s}: {e}"));
        let c = w.calibration().unwrap();
        factory_inside += inside_filter(c.factory_offset_hz) as usize;
        worst_factory = worst_factory.max(c.factory_offset_hz.abs());
        worst_docked = worst_docked.max(c.docked_offset_hz.abs());
    }
    println!(
        "E-Call fitting, {fitted} pairs: {:.2} % inside the filter on the factory records alone (largest |offset| {worst_factory:.0} Hz); \
         once docked the largest |offset| is {worst_docked:.1} Hz",
        100.0 * factory_inside as f64 / fitted as f64,
    );
    assert!(inside_filter(worst_docked), "every docked pair is inside the filter: the largest is {worst_docked:.1} Hz");
}

/// The receiver tracks the worn pendant from the modem's DEMMAFC0 reading of
/// every check-in it hears (`OffsetTracker` in `EcallService`, ledger N-08):
/// two hours in bed after a fitting, every check-in heard, the pair inside the
/// filter, and, while no correction has been sent, the receiver's estimate
/// within one DEMMAFC0 step (37.5 Hz) of the pair's true offset.
#[test]
fn the_receiver_tracks_the_worn_pendant_from_the_modems_readings() {
    let seed = seed_with_units_inside(false);
    let mut w = world(seed);
    let breathing = BreathingState::new(14.0, 0.005);
    let r = in_bed(&breathing);
    let docked = w.pendant().unwrap().carrier_correction();
    let mut t = 0.0f32;
    while t < 7200.0 {
        t += 1.0;
        assert!(w.step_pendant(t, &at(r)).is_empty(), "t = {t}");
    }
    let p = w.pendant().unwrap();
    let tracker = p.tracker().expect("the receiver tracks the pendant");
    let truth = p.offset_hz();
    let night: Vec<_> = p.on_air().iter().filter(|a| a.t >= 0.0).collect();
    println!(
        "E-Call tracking, seed {seed}: {} check-ins in 2 h; the receiver's estimate {:?} (Hz, frames), the pair's offset {truth:+.1} Hz; \
         {} corrections sent; the pendant's correction {docked:+} -> {:+} steps",
        night.len(),
        tracker.estimate(),
        tracker.corrections,
        p.carrier_correction()
    );
    assert!(inside_filter(truth) && p.radio().rx_bw == 0, "the pair is inside the PHY's own filter: {truth:.1} Hz");
    if tracker.corrections == 0 {
        let (estimate, frames) = tracker.estimate().expect("readings of every check-in");
        assert_eq!(frames as usize, night.len(), "every check-in was heard and read");
        assert!((estimate - truth).abs() < 37.5, "estimate {estimate:.1} Hz, offset {truth:.1} Hz");
        assert_eq!(p.carrier_correction(), docked);
    }
}

#[test]
fn check_ins_keep_the_receiver_quiet_until_the_wearer_leaves_the_apartment() {
    let seed = seed_with_units_inside(true);
    let mut w = world(seed);
    let breathing = BreathingState::new(14.0, 0.005);
    let (home, away) = (in_bed(&breathing), ResidentNow { inside: false, ..in_bed(&breathing) });
    let mut t = 0.0f32;
    while t < 2400.0 {
        t += 1.0;
        assert!(w.step_pendant(t, &at(home)).is_empty(), "t = {t}");
    }
    let mut alerts = Vec::new();
    while t < 2400.0 + MISSING_AFTER_S as f32 + 30.0 {
        t += 1.0;
        alerts.extend(w.step_pendant(t, &at(away)));
    }
    // Out of the apartment the World has no link for the check-ins, so the receiver reports the pendant silent.
    assert_eq!(alerts.iter().map(|a| (a.kind, a.severity)).collect::<Vec<_>>(), [(EventKind::PendantNotHeard, Severity::Alert)]);
    assert!(w.pendant().unwrap().on_air().iter().all(|a| a.frame.kind == Kind::Supervision));
}

#[test]
fn a_placement_that_moves_the_receiver_is_refused() {
    // Apartment 1's pendant installed with apartment 2's placement (one apartment north).
    let e = WornPendant::fit(&setup(1), install([0.0, 4.2], 0.0), 0.0).err().expect("refused");
    assert!(e.contains("receiver antenna"), "{e}");
    assert!(WornPendant::fit(&setup(1), install([0.0, 0.0], 0.0), 0.0).is_ok());
}

/// The simulator's checkpoint: a World restored with a press in flight (no link,
/// so it waits for its acknowledgement on the retry clock) goes on as the
/// original: the same alerts from the same steps, and the same state bytes
/// every step through the burst, the slow retries and the give-up. Between
/// two calls its events queue for the care rules is empty, and a checkpoint
/// carries whatever it holds.
#[test]
fn a_world_restored_mid_press_goes_on_as_the_original() {
    let seed = seed_with_units_inside(true);
    let mut a = world(seed);
    let breathing = BreathingState::new(14.0, 0.005);
    let r = ResidentNow { inside: false, ..beside_bed(&breathing) };
    a.press_pendant(10.0, &at(r));
    a.step_pendant(10.75, &at(r));
    assert!(a.liveness().unwrap().pendant_in_flight, "the press waits for its acknowledgement");
    let state = a.export_state().unwrap();
    let mut b = world(seed);
    b.import_state(state.clone()).unwrap();
    let bytes = |w: &mut World| postcard::to_allocvec(&w.export_state().unwrap()).unwrap();
    assert_eq!(bytes(&mut b), postcard::to_allocvec(&state).unwrap(), "restored, then exported: the same bytes");
    let mut t = 10.75;
    while t < 10.0 + GIVE_UP_S as f32 + 60.0 {
        t += 0.25;
        assert_eq!(a.step_pendant(t, &at(r)), b.step_pendant(t, &at(r)), "t = {t} s");
        assert_eq!(bytes(&mut a), bytes(&mut b), "t = {t} s");
    }
    assert_eq!(a.pendant_presses(), b.pendant_presses());
}
