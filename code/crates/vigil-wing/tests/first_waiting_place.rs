//! The robot first waits where `vigil_world::world::first_waiting_place`
//! says (B45; engineering review, 2026-11-20): in each of tonight's 8 apartments,
//! installed as the home installs them (vigil-wing `apartment::setup`), a
//! stepped World's robot, sent to a fall and stood down when a carer has the
//! resident up, first waits at that place. vigil-day's scripted day puts the
//! robot's companion rounds there (vigil-day robot.rs `wait_point`).
//!
//! As in tests/fall_response_detail.rs, the room node's camera output is
//! scripted (`World::perceive_scripted`) and everything else runs as in a
//! night. The World is a commissioning one (`WorldConfig::commissioning`):
//! the robot's setup (`world::robot_setup`) does not read the walker
//! place bounds, which every other World refuses before phase C's re-measure
//! (#139).

use vigil_contract::{PersonFrame, Posture, RobotMode};
use vigil_core::care::StaffActionKind;
use vigil_core::state::{PersonState, Role};
use vigil_nodes::msg::CommandOutcome;
use vigil_wing::{apartment, layout, plan, sim::WingConfig};
use vigil_world::apartment::Places;
use vigil_world::breathing::BreathingState;
use vigil_world::resident::body_points;
use vigil_world::world::{commissioning_reply, first_waiting_place, Detail};
use vigil_world::{AidMove, AptNow, ResidentNow, World};

/// When the resident is on the floor, s.
const FALLS_AT_S: f32 = 1.0;
/// Where apt-1's resident lay on the floor on the showcase night, and her yaw
/// (as tests/fall_response_detail.rs): a floor spot the robot reaches from its dock.
const FELL_AT: ([f32; 2], f32) = ([3.613, 2.560], -1.212);
/// When the carer is with her and has her up, s [D]: after the room node's
/// Fall alarm, while the robot is still on its way.
const UP_AT_S: f32 = 6.0;
/// How long the robot may take to reach its waiting place, s [D].
const LIMIT_S: f32 = 120.0;
/// How long it must stay Waiting there before its position is read, s [D].
const SETTLE_S: f32 = 2.0;

/// The resident's scripted truth at `t`: in bed, then on the floor, then up
/// standing by the bed (away from the robot's waiting places, so she is in no
/// route to them), the carer with her.
fn body(p: &Places, t: f32) -> ([f32; 2], f32, Posture, PersonState, f32, bool) {
    if t < FALLS_AT_S {
        (p.in_bed, 0.0, Posture::Lying, PersonState::LyingInBed, p.mattress_m, false)
    } else if t < UP_AT_S {
        (FELL_AT.0, FELL_AT.1, Posture::OnFloor, PersonState::LyingOnFloor, 0.0, true)
    } else {
        (p.standing_at_bed, 0.0, Posture::Standing, PersonState::Standing, 0.0, false)
    }
}

/// Slot `slot`'s World stepped until its robot has waited `SETTLE_S`: the
/// apartment's id, the robot's position then, and `first_waiting_place` of
/// the World's own apartment.
fn first_wait(slot: usize) -> (String, [f32; 2], [f32; 2], f32) {
    let c = WingConfig { detail: Detail::Log, commissioning: true, ..WingConfig::default() };
    let (wing, plans) = (layout::build(), plan::tonight());
    let setup = apartment::setup(slot, &wing, &plans[slot], None, c.apartment_seed(slot));
    let id = setup.id.clone();
    let mut world = World::new(&c.world(), setup);
    let expected = first_waiting_place(world.apartment(), world.site_frame(), &commissioning_reply(&c.world(), &id)).unwrap_or_else(|| panic!("{id}: no waiting place"));
    let res = world.apartment().map.res;
    let p = world.apartment().places;
    let mut breathing = BreathingState::new(14.0, 0.005);
    let every = |period: f32| (period / c.dt).round().max(1.0) as usize;
    let (n_cam, n_care, n_ctrl) = (every(c.camera_dt), every(c.care_dt), every(c.control_dt));
    let mut carer_arrived = false;
    let mut waiting_since: Option<f32> = None;
    for i in 0..((LIMIT_S / c.dt) as usize) {
        let t = i as f32 * c.dt;
        breathing.step(t as f64, c.dt as f64);
        let (pos, yaw, posture, state, support_m, on_floor) = body(&p, t);
        if t >= UP_AT_S && !carer_arrived {
            let key = world.episode_key().unwrap_or_else(|| panic!("{id}: no alarm episode for the fall at {t:.2} s"));
            let (_, outcome) = world.staff_command(t, key, StaffActionKind::Arrive, "staff-1", None, "with the resident");
            assert_eq!(outcome, CommandOutcome::Applied, "{id}: the carer's arrival");
            carer_arrived = true;
        }
        let frame = PersonFrame {
            id: "resident".into(),
            role: Role::Resident,
            position: pos,
            yaw_rad: yaw,
            support_height_m: support_m,
            posture,
            truth_state: state,
            breath_m: breathing.chest_m(0.0) as f32,
            breath_abdomen_m: breathing.abdomen_m(0.0) as f32,
            body: None,
            lying_side: Default::default(),
            duvet: Default::default(),
        };
        let now = AptNow {
            people: vec![frame],
            resident: ResidentNow {
                inside: true,
                pos,
                yaw,
                state,
                aid: AidMove::Rest,
                walk_speed_m_s: plans[slot].profile.walk_speed_m_s,
                on_floor,
                torso: body_points::torso(pos, yaw, posture, support_m),
                breathing: &breathing,
            },
            doors: vec![vigil_wing::door::BathDoor::new().frame()],
        };
        if i % n_cam == 0 {
            let (w, _) = world.walker();
            let aid_m = (w[0] - pos[0]).hypot(w[1] - pos[1]);
            world.perceive_scripted(t, state, pos, w, 0.0, aid_m);
        }
        if i % n_care == 0 {
            world.step_care(t);
        }
        if i % n_ctrl == 0 {
            world.step_mission(i as u64, &now);
        }
        world.step_physics(i as u64, &now);
        match (world.robot_now().mode, waiting_since) {
            (RobotMode::Waiting, None) if carer_arrived => waiting_since = Some(t),
            (RobotMode::Waiting, Some(since)) if t - since >= SETTLE_S => {
                let at = world.robot_pose();
                return (id, [at.x, at.y], expected, res);
            }
            (RobotMode::Waiting, Some(_)) => {}
            (_, Some(since)) => panic!("{id}: the robot left its waiting place {:.2} s after reaching it", t - since),
            _ => {}
        }
    }
    panic!("{id}: the robot was not waiting within {LIMIT_S} s; its modes: {:?}", world.robot_modes());
}

/// The tolerance, 0.06 + 0.028 m: where the navigator stops is within its
/// goal tolerance of its path's end (vigil-nav `PursuitConfig::goal_tolerance_m`,
/// 0.06 m), and its planner may move the goal to the centre of its free cell
/// (vigil-robot `Navigator::go_to`), at most half a cell's diagonal (0.04 m
/// cells: 0.028 m). The place itself is the same computation, not a tolerance:
/// the World's robot node and `first_waiting_place` get the same
/// `world::robot_setup` and the apartment's reply. A pose is compared because it is what the robot does.
#[test]
fn every_apartment_s_robot_first_waits_at_first_waiting_place() {
    let goal_tol = vigil_nav::PursuitConfig::default().goal_tolerance_m;
    for slot in 0..plan::tonight().len() {
        let (id, at, expected, res) = first_wait(slot);
        let tol = goal_tol + res * std::f32::consts::SQRT_2 / 2.0;
        let off = (at[0] - expected[0]).hypot(at[1] - expected[1]);
        eprintln!("{id}: waits at ({:.3}, {:.3}); first_waiting_place ({:.3}, {:.3}); {off:.3} m off, tolerance {tol:.3} m", at[0], at[1], expected[0], expected[1]);
        assert!(off <= tol, "{id}: the robot waits {off:.3} m from first_waiting_place, over {tol:.3} m");
    }
}
