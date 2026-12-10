//! The jump test (#257): frame to frame, nothing in a lab episode moves farther than what moves it can, as
//! rendered (the frames tracked as every render tracks them, `episodes::track_frames`). It is the World's motion
//! rule (vigil-wing motion.rs, #79, the night check's), held on the lab's scripts:
//! - a person's pelvis (`PersonFrame::position`, the figure's place on the floor plan) moves at most their walking
//!   speed times the frames' spacing, and the World's tolerance of a position (`AID_AT_M`): the resident's
//!   `episodes::WALK_M_S`, anyone else's `episodes::CARER_M_S`. Getting up, sitting down, lying down and moving in
//!   bed are slower than walking (`episodes::Transitions::Moved` spreads each over its posture change's time, as the
//!   World's resident model does, vigil-wing transfer.rs), so walking speed bounds them all. A fall is faster: from
//!   the frame someone is on the floor, for a fall's duration, the bound is a fall's (`FALL_PELVIS_SPEED_M_S`,
//!   `FALL_WINDOW_S`, the night check's). A person who comes in (or comes back) is not compared with where they were;
//! - every keypoint of the body as rendered (`episodes::joints`, vigil-optics `mannequin::keypoints`) moves at most
//!   `KEYPOINT_STEP_M` about the pelvis, the most vigil-body's own tracker moves one so on the lab's motions
//!   (`keypoint_step_m`), and as far as the pelvis may move besides;
//! - the walker moves at most as fast as she carries it (vigil-world `v_carry` at `episodes::WALK_M_S`, the bound
//!   the World's clamp and the night check use) and turns at most at the walk's turn rate (vigil-world
//!   `walk::TURN_RATE_RAD_S`, which bounds a carried walker's sweep), each with the World's tolerance of a pose
//!   (`AID_AT_M`, `AID_AT_RAD`).
//!
//! Every set rendered or pinned before #257 was built with `episodes::Transitions::Snapped`, whose scripts jump
//! between their steps (Amendment 2 of the G plan, A2.5); `Transitions::Moved` builds every kind with none.

use crate::episodes::{joints, track_frames, Episode, CARER_M_S, WALK_M_S};
use vigil_contract::{Layout, PersonFrame, WorldFrame};
use vigil_core::state::{PersonState, Role};
use vigil_world::world::{v_carry, AID_AT_M, AID_AT_RAD};

/// The most one keypoint of a body moves about its pelvis between two frames as rendered, m [D: the most vigil-body's
/// tracker moves any keypoint of any figure the lab draws so in one frame at the camera rate on the motions the lab's
/// scripts play (`keypoint_step_m`: a cross-fade from any of the lab's postures to any other, each on the support it
/// rests on and turned any way; a half turn in place at the tracker's turn rate; walking at the carer's pace),
/// rounded up to the centimetre; the test `the_keypoint_step_is_the_trackers_own_fastest` measures it].
pub const KEYPOINT_STEP_M: f32 = 1.82;

/// The pelvis's speed bound during a fall, m/s, and how long after someone reaches the floor it applies, s: the night
/// check's (vigil-wing motion.rs `FALL_PELVIS_SPEED_M_S` and `FALL_WINDOW_S`, with their sources there: van den
/// Kroonenberg, Hayes & McMahon 1995, PMID 8618384; Choi, Wakeling & Robinovitch 2015, PMID 25769730). vigil-wing
/// depends on this crate, so they are stated here and held equal to the night check's by vigil-wing's test
/// `the_lab_jump_test_holds_a_fall_to_the_night_checks_bound`.
pub const FALL_PELVIS_SPEED_M_S: f32 = 4.34;
pub const FALL_WINDOW_S: f32 = 1.271 + 2.0 * 0.648;

/// One move between two frames beyond what moves it can.
#[derive(Clone, Debug, PartialEq)]
pub struct Jump {
    /// The later frame's index and time, s.
    pub frame: usize,
    pub t: f32,
    /// What moved: "resident-1's pelvis", "staff-1's left_wrist", "the walker", "the walker's heading".
    pub what: String,
    /// How far it moved, m (the heading: rad), and how far it may move between the two frames.
    pub moved: f32,
    pub bound: f32,
}

impl Jump {
    pub fn line(&self) -> String {
        let unit = if self.what.ends_with("heading") { "rad" } else { "m" };
        format!("frame {} ({:.1} s): {} moves {:.3} {unit} (at most {:.3} {unit})", self.frame, self.t, self.what, self.moved, self.bound)
    }
}

fn on_floor(s: PersonState) -> bool {
    matches!(s, PersonState::LyingOnFloor | PersonState::SittingOnFloor)
}

/// How far someone in `role` may move their pelvis between frames `dt` s apart, m: walking, or `falling` (within
/// `FALL_WINDOW_S` of reaching the floor) as fast as a fall.
pub fn pelvis_bound_m(role: Role, dt: f32, falling: bool) -> f32 {
    let walk = if role == Role::Resident { WALK_M_S } else { CARER_M_S };
    let speed = if falling { FALL_PELVIS_SPEED_M_S.max(walk) } else { walk };
    speed * dt + AID_AT_M
}

/// How far the walker may move between frames `dt` s apart, m, and turn, rad.
pub fn walker_bound(dt: f32) -> (f32, f32) {
    (v_carry(WALK_M_S) * dt + AID_AT_M, vigil_world::walk::TURN_RATE_RAD_S * dt + AID_AT_RAD)
}

/// A keypoint's place about the pelvis on the floor (`PersonFrame::position` at the floor's height).
fn about_pelvis(k: [f64; 3], p: &PersonFrame) -> [f64; 3] {
    [k[0] - p.position[0] as f64, k[1] - p.position[1] as f64, k[2]]
}

fn dist3(a: [f64; 3], b: [f64; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() as f32
}

/// Every jump in `frames` (in `layout`), tracked from the first as rendered (`track_frames`), in frame order.
pub fn jumps(layout: &Layout, frames: &[WorldFrame]) -> Vec<Jump> {
    let mut tracked = frames.to_vec();
    track_frames(layout, &mut tracked);
    let mut out = Vec::new();
    // When each person last reached the floor, s.
    let mut floor_t: std::collections::BTreeMap<String, f32> = std::collections::BTreeMap::new();
    for (i, w) in tracked.windows(2).enumerate() {
        let (a, b) = (&w[0], &w[1]);
        let (i, dt) = (i + 1, b.t - a.t);
        let mut add = |what: String, moved: f32, bound: f32| {
            if moved > bound {
                out.push(Jump { frame: i, t: b.t, what, moved, bound });
            }
        };
        for p in &b.people {
            let Some(q) = a.people.iter().find(|q| q.id == p.id) else { continue };
            if on_floor(p.truth_state) && !on_floor(q.truth_state) {
                floor_t.insert(p.id.clone(), b.t);
            }
            let falling = floor_t.get(&p.id).is_some_and(|&t0| b.t - t0 <= FALL_WINDOW_S);
            let pelvis = pelvis_bound_m(p.role, dt, falling);
            add(format!("{}'s pelvis", p.id), (p.position[0] - q.position[0]).hypot(p.position[1] - q.position[1]), pelvis);
            let (jp, jq) = (joints(p), joints(q));
            for (k, name) in vigil_body::KEYPOINTS.iter().enumerate() {
                add(format!("{}'s {name}", p.id), dist3(about_pelvis(jp[k], p), about_pelvis(jq[k], q)), KEYPOINT_STEP_M + pelvis);
            }
        }
        if let (Some(u), Some(v)) = (a.objects.first(), b.objects.first()) {
            let (step, turn) = walker_bound(dt);
            add("the walker".into(), (v.position[0] - u.position[0]).hypot(v.position[1] - u.position[1]), step);
            let d = v.yaw_rad - u.yaw_rad;
            add("the walker's heading".into(), d.sin().atan2(d.cos()).abs(), turn);
        }
    }
    out
}

/// `jumps` of an episode.
pub fn episode_jumps(e: &Episode) -> Vec<Jump> {
    jumps(&e.layout, &e.frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::episodes::{frame_times, RATE_HZ};
    use crate::sampler::{person_frame, At};
    use vigil_contract::{ObjectFrame, PerceivedPosture as P};

    /// One frame with `people` and the walker far away.
    fn frame(t: f32, people: Vec<PersonFrame>, stage: &crate::sampler::Stage) -> WorldFrame {
        let mut robot = stage.robot.clone();
        robot.position = [stage.places.robot_dock.x, stage.places.robot_dock.y];
        WorldFrame { t, people, robot, objects: vec![ObjectFrame { id: "walker".into(), position: [20.0, 20.0], yaw_rad: 0.0, moved_by: None }], room_light: 0.0, doors: vec![] }
    }

    /// The most any keypoint moves about the pelvis between two frames as rendered over `people` (one per frame,
    /// tracked).
    fn fastest_keypoint_m(layout: &Layout, stage: &crate::sampler::Stage, people: &[PersonFrame]) -> f32 {
        let times = frame_times(people.len());
        let mut tracked: Vec<WorldFrame> = people.iter().zip(&times).map(|(p, &t)| frame(t, vec![p.clone()], stage)).collect();
        track_frames(layout, &mut tracked);
        tracked
            .windows(2)
            .map(|w| {
                let (p, q) = (&w[0].people[0], &w[1].people[0]);
                let (a, b) = (joints(p), joints(q));
                (0..14).map(|k| dist3(about_pelvis(a[k], p), about_pelvis(b[k], q))).fold(0.0, f32::max)
            })
            .fold(0.0, f32::max)
    }

    /// The most vigil-body's tracker moves one keypoint about the pelvis in a frame on the lab's motions, over every
    /// figure the lab draws (the residents' ids and the carers'): [a cross-fade from any of the lab's postures to any
    /// other in place, each on its support, turned by 0, ±90 or 180 degrees; a half turn in place; walking at the
    /// carer's pace], m.
    fn keypoint_step_m() -> [f32; 3] {
        let lab = crate::stage::Lab::world().unwrap();
        let (layout, stage) = (&lab.layout, &lab.stage);
        let m = stage.places.mattress_m;
        // The postures the lab's scripts hold, each with the support it rests on.
        let postures = [
            (P::LyingInBed, m),
            (P::SittingOnBedEdge, m),
            (P::Standing, 0.0),
            (P::Walking, 0.0),
            (P::SittingInChair, crate::sampler::ARMCHAIR_SEAT_M),
            (P::SittingInChair, vigil_world::apartment::TOILET_SEAT_M),
            (P::SittingOnFloor, 0.0),
            (P::LyingOnFloor, 0.0),
        ];
        let ids: Vec<(String, Role)> = (1..=crate::sampler::RESIDENT_IDS).map(|n| (format!("resident-{n}"), Role::Resident)).chain((1..=4).map(|n| (format!("staff-{n}"), Role::Staff))).collect();
        let n = |s: f32| (s * RATE_HZ).round() as usize;
        let mut out = [0.0f32; 3];
        for (id, role) in &ids {
            let at = |pos: [f32; 2], yaw: f32, support: f32| At { pos, yaw, support };
            let pf = |posture: P, a: At, aid: bool| person_frame(id, *role, posture, a, 0.0, aid);
            for turn in [0.0, std::f32::consts::FRAC_PI_2, -std::f32::consts::FRAC_PI_2, std::f32::consts::PI - 1e-3] {
                let mut kinds: Vec<(PersonFrame, PersonFrame)> = postures.iter().map(|&(p, s)| (pf(p, at([2.0, 2.0], 0.4, s), false), pf(p, at([2.0, 2.0], 0.4 + turn, s), false))).collect();
                kinds.push((pf(P::Walking, at([2.0, 2.0], 0.4, 0.0), true), pf(P::Walking, at([2.0, 2.0], 0.4 + turn, 0.0), true)));
                if *role == Role::Staff {
                    let mut k = (crate::episodes::kneeling_carer([2.0, 2.0], 0.4), crate::episodes::kneeling_carer([2.0, 2.0], 0.4 + turn));
                    (k.0.id, k.1.id) = (id.clone(), id.clone());
                    kinds.push(k);
                }
                for (a, _) in &kinds {
                    for (_, b) in &kinds {
                        let seq: Vec<PersonFrame> = std::iter::repeat_n(a.clone(), n(2.0)).chain(std::iter::repeat_n(b.clone(), n(2.0))).collect();
                        out[0] = out[0].max(fastest_keypoint_m(layout, stage, &seq));
                    }
                }
            }
            let stand = |yaw: f32| pf(P::Standing, at([2.0, 2.0], yaw, 0.0), false);
            let seq: Vec<PersonFrame> = std::iter::repeat_n(stand(0.4), n(2.0)).chain(std::iter::repeat_n(stand(0.4 + std::f32::consts::PI - 1e-3), n(2.0))).collect();
            out[1] = out[1].max(fastest_keypoint_m(layout, stage, &seq));
            let seq: Vec<PersonFrame> = (0..n(14.0)).map(|k| if k < n(2.0) { stand(0.0) } else { pf(P::Walking, at([2.0 + CARER_M_S * (k - n(2.0) + 1) as f32 / RATE_HZ, 2.0], 0.0, 0.0), false) }).collect();
            out[2] = out[2].max(fastest_keypoint_m(layout, stage, &seq));
        }
        out
    }

    /// `KEYPOINT_STEP_M` is measured, not chosen: the most vigil-body's tracker moves a keypoint about the pelvis in
    /// one frame on the lab's motions (`keypoint_step_m`), rounded up to the centimetre.
    #[test]
    fn the_keypoint_step_is_the_trackers_own_fastest() {
        let [fade, turn, walk] = keypoint_step_m();
        let bound = (fade.max(turn).max(walk) * 100.0).ceil() / 100.0;
        println!("keypoint steps about the pelvis: cross-fades {fade:.3} m, half turn {turn:.3} m, walking {walk:.3} m; the bound {bound} m");
        assert_eq!(KEYPOINT_STEP_M, bound);
    }

    /// The bounds as the night check holds them: walking, a fall within its window, the walker carried.
    #[test]
    fn the_bounds_are_the_worlds() {
        let dt = 1.0 / RATE_HZ;
        assert_eq!(pelvis_bound_m(Role::Resident, dt, false), WALK_M_S * dt + AID_AT_M);
        assert_eq!(pelvis_bound_m(Role::Staff, dt, false), CARER_M_S * dt + AID_AT_M);
        assert_eq!(pelvis_bound_m(Role::Resident, dt, true), FALL_PELVIS_SPEED_M_S * dt + AID_AT_M);
        let (step, turn) = walker_bound(dt);
        assert!((step - ((WALK_M_S + vigil_world::world::GRIP_OFFSET_M * vigil_world::walk::TURN_RATE_RAD_S) * dt + AID_AT_M)).abs() < 1e-6, "{step}");
        assert_eq!(turn, vigil_world::walk::TURN_RATE_RAD_S * dt + AID_AT_RAD);
    }

    /// A pelvis jump is found where it is; a fall's speed passes in the fall's window only; someone who comes in is
    /// not compared with nobody.
    #[test]
    fn a_jump_is_found_and_a_fall_or_an_entry_is_not_one() {
        let lab = crate::stage::Lab::world().unwrap();
        let (layout, stage) = (&lab.layout, &lab.stage);
        let her = |x: f32, posture: P| person_frame("resident-1", Role::Resident, posture, At { pos: [x, 1.5], yaw: 0.0, support: 0.0 }, 0.0, false);
        let times = frame_times(40);
        let build = |xs: &[(f32, P)]| -> Vec<WorldFrame> { xs.iter().zip(&times).map(|(&(x, p), &t)| frame(t, vec![her(x, p)], stage)).collect() };
        // Standing still, then 0.5 m in one frame: one pelvis jump, at frame 10.
        let mut xs: Vec<(f32, P)> = vec![(1.0, P::Standing); 10];
        xs.extend(vec![(1.5, P::Standing); 10]);
        let js: Vec<Jump> = jumps(layout, &build(&xs)).into_iter().filter(|j| j.what.ends_with("pelvis")).collect();
        assert_eq!(js.len(), 1, "{js:?}");
        assert_eq!(js[0].frame, 10);
        // Into the floor 0.5 m away: a fall's speed, in its window; then 0.5 m on the floor long after: a jump.
        let mut xs: Vec<(f32, P)> = vec![(1.0, P::Standing); 10];
        xs.extend(vec![(1.5, P::LyingOnFloor); 20]);
        xs.extend(vec![(2.0, P::LyingOnFloor); 10]);
        let js: Vec<Jump> = jumps(layout, &build(&xs)).into_iter().filter(|j| j.what.ends_with("pelvis")).collect();
        assert_eq!(js.iter().map(|j| j.frame).collect::<Vec<_>>(), vec![30], "{js:?}");
        // A carer who comes in mid-way is not compared with nobody.
        let mut frames = build(&vec![(1.0, P::Standing); 20]);
        for f in &mut frames[10..] {
            f.people.push(person_frame("staff-1", Role::Staff, P::Standing, At { pos: [3.0, 1.0], yaw: 0.0, support: 0.0 }, 0.0, false));
        }
        assert_eq!(jumps(layout, &frames), vec![]);
    }

    use crate::episodes::{bathroom_visit_scripted, episode, Transitions, VisitScript, KINDS_V2, VISIT_STAY_S};
    use rand::SeedableRng;
    use rand_chacha::ChaCha8Rng;

    /// A set of every kind built `transitions`: the part A kinds (`KINDS_V2`, `seeds` seeds each, on the lab's
    /// layout and the held-out one), the bathroom visit of every resident on both (Part B's, and E2-F's with its
    /// carer coming in), and the first `seeds` visits of G-F and G-N. Every build that fails, by name and why.
    fn every_kind(transitions: Transitions, seeds: u64) -> (Vec<Episode>, Vec<String>) {
        let lab = crate::stage::Lab::world().unwrap();
        let held = crate::sampler::held_out_layout(&lab.layout).unwrap();
        let (mut out, mut failed) = (Vec::new(), Vec::new());
        let mut keep = |name: String, e: Result<Episode, String>| match e {
            Ok(e) => out.push(e),
            Err(why) => failed.push(format!("{name}: {why}")),
        };
        for (k, kind) in KINDS_V2.iter().enumerate() {
            for s in 0..seeds {
                for (a, layout) in [&lab.layout, &held].into_iter().enumerate() {
                    let mut rng = ChaCha8Rng::seed_from_u64(30_000 + 100 * k as u64 + 2 * s + a as u64);
                    let stage = lab.stage.for_layout(layout);
                    let id = format!("{kind}-{s}-{a}");
                    keep(id.clone(), episode(&stage, layout, kind, id, &mut rng, transitions));
                }
            }
        }
        for n in 1..=crate::sampler::RESIDENT_IDS {
            for (a, layout) in [&lab.layout, &held].into_iter().enumerate() {
                let stage = lab.stage.for_layout(layout);
                for (j, script) in [VisitScript { stay_s: VISIT_STAY_S, companion: None, transitions }, VisitScript { stay_s: crate::e2::EF_STAY_S, companion: Some(crate::e2::EF_CARER), transitions }].iter().enumerate() {
                    let mut rng = ChaCha8Rng::seed_from_u64(31_000 + 10 * n as u64 + 2 * j as u64 + a as u64);
                    let id = format!("visit-{n}-{a}-{j}");
                    keep(id.clone(), bathroom_visit_scripted(&stage, layout, &format!("resident-{n}"), id, &mut rng, script));
                }
            }
        }
        for set in crate::g::GSet::ALL {
            for k in 0..seeds as usize {
                let built = set.visit_draws_as(&lab, &held, k, transitions);
                if let Ok((_, d)) = &built {
                    println!("{set:?} visit {k} built {transitions:?} in {} draws", d.draws);
                }
                keep(format!("{set:?} visit {k}"), built.map(|d| d.0));
            }
        }
        (out, failed)
    }

    /// #257: on every frame of every kind built moved, nothing jumps (`jumps`), and the G visits keep Amendment 2's
    /// rules as rendered (`first_contact`).
    #[test]
    fn nothing_jumps_on_any_frame_of_any_kind_built_moved() {
        let (eps, failed) = every_kind(Transitions::Moved, 4);
        let mut bad = Vec::new();
        let mut frames = 0;
        for e in &eps {
            frames += e.frames.len();
            bad.extend(episode_jumps(e).iter().map(|j| format!("{} ({}): {}", e.id, e.kind, j.line())));
            if e.kind == crate::episodes::FALL_WITH_CARER || e.kind.starts_with("kneel-by") {
                bad.extend(crate::episodes::first_contact(&e.layout, &e.frames).map(|c| format!("{} ({}): first contact {c:?}", e.id, e.kind)));
            }
        }
        println!("{} episodes, {frames} frames built moved: {} jumps; {} builds failed", eps.len(), bad.len(), failed.len());
        assert!(failed.is_empty(), "{} builds failed:\n{}", failed.len(), failed.join("\n"));
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    /// The snapped scripts jump, kind by kind (#257's list): the jump test finds a jump in every kind but the carer's
    /// night check, which has none.
    #[test]
    fn every_snapped_kind_but_the_night_check_jumps() {
        let (eps, failed) = every_kind(Transitions::Snapped, 4);
        assert_eq!(failed, Vec::<String>::new());
        for e in &eps {
            let js = episode_jumps(e);
            if e.kind == "carer-visit" {
                assert_eq!(js, vec![], "{}", e.id);
            } else {
                assert!(js.iter().any(|j| j.what.ends_with("pelvis")), "{} ({}): no pelvis jump", e.id, e.kind);
            }
        }
    }

    /// The mutant: moved builds with every posture change snapped to its last frame (`episodes::moved`'s
    /// `SNAP_CHANGES`, as the snapped scripts change) put the jumps back, and the jump test catches them: the first
    /// is her pelvis as she sits up onto the bed edge.
    #[test]
    fn a_snapped_posture_change_is_caught() {
        let lab = crate::stage::Lab::world().unwrap();
        crate::episodes::moved_snap_changes(true);
        let mut rng = ChaCha8Rng::seed_from_u64(30_100);
        let e = episode(&lab.stage, &lab.layout, "up-and-back", "mutant".into(), &mut rng, Transitions::Moved);
        let mut rng = ChaCha8Rng::seed_from_u64(31_010);
        let v = bathroom_visit_scripted(&lab.stage, &lab.layout, "resident-1", "mutant-visit".into(), &mut rng, &VisitScript { stay_s: VISIT_STAY_S, companion: None, transitions: Transitions::Moved });
        crate::episodes::moved_snap_changes(false);
        for e in [e.unwrap(), v.unwrap()] {
            let js = episode_jumps(&e);
            let first = js.first().unwrap_or_else(|| panic!("{}: the mutant was not caught", e.id));
            assert!(first.what.ends_with("pelvis"), "{}: {}", e.id, first.line());
            assert_eq!(e.truth[first.frame], Some(P::SittingOnBedEdge), "{}: {}", e.id, first.line());
        }
    }

    /// What the moved G builds cost against the snapped ones (a measurement, no assertion): each of the first
    /// `VIGIL_G_SLOTS` (default 16) G-F and G-N visits built both ways, its draws and why the others were given up.
    #[test]
    #[ignore = "a measurement: cargo test --release -p vigil-perception-lab --lib jumps::tests::the_moved_g_draws_against_the_snapped -- --ignored --nocapture"]
    fn the_moved_g_draws_against_the_snapped() {
        let lab = crate::stage::Lab::world().unwrap();
        let held = crate::sampler::held_out_layout(&lab.layout).unwrap();
        let slots: usize = std::env::var("VIGIL_G_SLOTS").ok().and_then(|s| s.parse().ok()).unwrap_or(16);
        for set in crate::g::GSet::ALL {
            for k in 0..slots.min(set.len()) {
                for t in [Transitions::Snapped, Transitions::Moved] {
                    match set.visit_draws_as(&lab, &held, k, t) {
                        Ok((_, d)) => println!("{set:?} {k} {t:?}: built in {} draws; given up: {:?}", d.draws, d.misses),
                        Err(why) => println!("{set:?} {k} {t:?}: refused: {why}"),
                    }
                }
            }
        }
    }
}
