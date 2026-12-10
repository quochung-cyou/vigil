//! Held-out episodes for event-level scoring: short stories in the camera's
//! room, frame by frame at the camera rate, with the true fall time known.
//!
//! - "up-and-back": asleep, sits up on the bed edge, stands, walks somewhere
//!   (with or without the aid) and back to bed. No fall.
//! - "chair": walks to the armchair, sits a while, walks back. No fall.
//! - "fall": walks out and ends on the floor (lying or sitting); a carer
//!   comes in through the door and kneels beside them.
//! - "assisted-return": a fall, then the carer helps the resident up, walks
//!   them back to bed (side by side) and leaves.
//! - "carer-visit": the resident sleeps; a carer walks in, stands by the bed
//!   (between the camera and the resident) and walks out. No fall.
//!
//! v2 sets (KINDS_V2) add:
//! - "assisted-return-aid": a fall; the carer helps the resident up and they
//!   walk back with the walker, the carer close beside; the resident sits on
//!   the bed edge with the carer at arm's length, lies down; the carer leaves.
//!
//! The robot stays docked in every episode, and the bathroom door open (no
//! episode of these kinds takes the resident into the bathroom). v2 also had
//! "robot-aid", in which the robot fetched the walker and pushed it to the
//! bedside on its hitch. It was retired when walker delivery by the robot was
//! descoped (2026-11-15, docs/results/walker_delivery_descoped.md).
//!
//! A check-only kind, in no set's kinds: "bathroom-visit" (`bathroom_visit`,
//! the door-leaf check's Part B, docs/results/perception_door_leaf_preregistration.md
//! §3): the resident goes to the en-suite bathroom, sets its door to their
//! habit inside and opens it to come out. The leaf retrain's Part E plays it
//! to a script (`bathroom_visit_scripted`): a longer stay, and someone who
//! comes into the bedroom while the resident is in the bathroom.
//!
//! The G development sets' kinds, in no set's kinds either (module `g`):
//! "fall-with-carer" (`fall_with_carer`: a fall with a carer present or
//! arriving, who kneels beside the resident) and "kneel-by-chair" and
//! "kneel-by-standing" (`kneel_beside`: a carer kneels beside a resident who
//! has not fallen).
//!
//! Every builder takes how its script moves people and the walker between its steps (`Transitions`): as every set
//! rendered or pinned before #257 was built (`Transitions::Snapped`, which these docs describe), or with every move
//! walked, turned or posed (`Transitions::Moved`, module `moved`). The jump test (`crate::jumps`) finds the snapped
//! scripts' jumps and none in the moved ones.

mod moved;
pub use moved::{change, change_s, draw_edge, rise, roll, turned, BACK_UP_M};

/// The jump test's mutant (tests only, this thread): every moved posture change snapped to its last frame
/// (`moved::change`), as the snapped scripts change.
#[cfg(test)]
pub(crate) fn moved_snap_changes(on: bool) {
    moved::SNAP_CHANGES.with(|s| s.set(on));
}

use crate::sampler::{person_frame, place, At, Stage};
use rand::Rng;
use rand_chacha::ChaCha8Rng;
use vigil_contract::door::{LeafFrame, DOOR_OPEN_RAD, DOOR_RATE_RAD_S};
use vigil_contract::{Layout, ObjectFrame, PerceivedPosture, PersonFrame, Room, RoomKind, WorldFrame};
use vigil_core::state::{PersonState, Role};
use vigil_world::camera_node::Variation;

/// Camera frames analysed per second (the room node's perception rate).
pub const RATE_HZ: f32 = 5.0;
/// The validation and the test episode sets: episode k's builder is seeded
/// base + k (vigil_perception_eval `--set val` and `--set test`).
pub const VALIDATION_SEED_BASE: u64 = 5_000;
pub const TEST_SEED_BASE: u64 = 9_000;
/// The fresh test set of the shipped perception, M1 under Part E3's cell
/// (docs/results/perception_m1_test_registration.md): step 5's 70 test
/// episodes seeded from here (`--set test --test-seed-base 20000`), never from
/// `TEST_SEED_BASE`, Part E's sealed test set (its Amendment 6).
pub const M1_TEST_SEED_BASE: u64 = 20_000;
/// The episodes step 5 scores (`--episodes 70`).
pub const M1_TEST_EPISODES: u64 = 70;
/// Walking speed of a resident, m/s [D] (older adults with a walker: 0.4-0.8).
pub const WALK_M_S: f32 = 0.6;
/// Walking speed of a carer, m/s [D].
pub const CARER_M_S: f32 = 1.0;
/// Where a carer enters the bedroom (inside the living-room door).
const STAFF_ENTRY: [f32; 2] = [4.25, 0.95];
/// A carer walking a resident back keeps this close beside them, m [D].
const CARER_SIDE_M: f32 = 0.45;

/// How a script moves people and the walker from one of its steps to the next (#257).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transitions {
    /// Each step puts people and the walker at its own place: they jump between steps (her place on the bed edge to
    /// the lab's standing place, the carer from the kneel point to beside her, the walker from its park into her
    /// hands, her from in front of a seat onto it). Every set rendered or pinned before #257 was built so, and is
    /// rebuilt so, byte for byte.
    Snapped,
    /// Every move between steps walked, turned or posed (module `moved`): no jumps (`crate::jumps`). For new sets.
    Moved,
}

#[derive(Clone, Debug)]
pub struct Episode {
    pub id: String,
    pub kind: &'static str,
    pub layout: Layout,
    pub variation: Variation,
    pub frames: Vec<WorldFrame>,
    /// True posture of the resident per frame (None: out of view).
    pub truth: Vec<Option<PerceivedPosture>>,
    /// Time the resident reached the floor, s.
    pub fall_t: Option<f32>,
}

struct Builder<'a> {
    stage: &'a Stage,
    frames: Vec<WorldFrame>,
    truth: Vec<Option<PerceivedPosture>>,
    walker: ObjectFrame,
    t: f32,
    /// The resident's id in this episode.
    rid: String,
    door: Door,
}

/// The bathroom door's angle in an episode and the angle it turns to, at
/// most `DOOR_RATE_RAD_S` (vigil-contract), as the wing's door turns
/// (vigil-wing door.rs `BathDoor`). It starts open, as every run does.
#[derive(Clone, Copy, Debug)]
struct Door {
    open_rad: f32,
    target_rad: f32,
}

impl Door {
    const OPEN: Door = Door { open_rad: DOOR_OPEN_RAD, target_rad: DOOR_OPEN_RAD };

    fn step(&mut self, dt: f32) {
        let (d, max) = (self.target_rad - self.open_rad, DOOR_RATE_RAD_S * dt);
        self.open_rad = if d.abs() <= max { self.target_rad } else { self.open_rad + max.copysign(d) };
    }
}

impl Builder<'_> {
    fn new<'a>(stage: &'a Stage, rid: &str) -> Builder<'a> {
        Builder {
            stage,
            frames: Vec::new(),
            truth: Vec::new(),
            walker: ObjectFrame { id: "walker".into(), position: stage.places.aid_bedside, yaw_rad: 0.0, moved_by: None },
            t: 0.0,
            rid: rid.into(),
            door: Door::OPEN,
        }
    }

    fn push(&mut self, people: Vec<PersonFrame>, resident: Option<PerceivedPosture>) {
        // The robot at its dock.
        let mut robot = self.stage.robot.clone();
        robot.position = [self.stage.places.robot_dock.x, self.stage.places.robot_dock.y];
        robot.yaw_rad = self.stage.places.robot_dock.yaw;
        robot.towing = None;
        // The door at its angle now (sampler::bath_door, in a layout whose
        // door has a leaf); it stays open in every kind but the bathroom
        // visit. Then it turns for the next frame toward the angle last set.
        let door = crate::sampler::bath_door(&self.stage.layout, &self.rid, false)
            .map(|d| vigil_contract::DoorFrame { open_rad: self.door.open_rad, ..d });
        self.frames.push(WorldFrame {
            t: self.t,
            people,
            robot,
            objects: vec![self.walker.clone()],
            room_light: 0.0,
            // Every other leaf at rest, as the World draws it (sampler::frame_doors).
            doors: crate::sampler::frame_doors(&self.stage.layout, door),
        });
        self.truth.push(resident);
        self.t += 1.0 / RATE_HZ;
        self.door.step(1.0 / RATE_HZ);
    }

    /// The resident in the bathroom, out of the camera's room, for `seconds`:
    /// their true state `InBathroom` and no posture label (out of view).
    fn stay_in_bathroom(&mut self, p: &PersonFrame, seconds: f32) {
        let mut p = p.clone();
        p.truth_state = PersonState::InBathroom;
        for _ in 0..(seconds * RATE_HZ).round() as usize {
            self.push(vec![p.clone()], None);
        }
    }

    /// She leaves the toilet: standing in front of it (`front`) `TOILET_STAND_S` while the bathroom door opens, and
    /// on until it is open.
    fn leave_toilet(&mut self, front: &PersonFrame) {
        self.door.target_rad = DOOR_OPEN_RAD;
        self.stay_in_bathroom(front, TOILET_STAND_S);
        while self.door.open_rad < DOOR_OPEN_RAD {
            self.stay_in_bathroom(front, 1.0 / RATE_HZ);
        }
    }

    /// The resident walks `path` (the World's walk: vigil-world `Walk`, its
    /// turn rate) at the resident's speed, without the aid, starting turned
    /// `yaw`. Each frame in the bathroom (`bath`) has the true state
    /// `InBathroom` and no posture label. Refuses a frame in which the body
    /// (radius `clearance_m`, the route's) would meet the door's leaf at the
    /// door's angle then. Returns the yaw at the end.
    fn walk_route(&mut self, path: Vec<[f32; 2]>, clearance_m: f32, yaw: f32, bath: &Room, leaf: &LeafFrame) -> Result<f32, String> {
        let rid = self.rid.clone();
        let mut w = vigil_world::walk::Walk::new(path, yaw, WALK_M_S);
        for _ in 0..MAX_ROUTE_FRAMES {
            if w.done() {
                return Ok(w.yaw);
            }
            w.step(1.0 / RATE_HZ);
            let gap = leaf.at(self.door.open_rad).distance_to(w.pos);
            if gap < clearance_m {
                return Err(format!("{rid} at ({:.2}, {:.2}), {gap:.2} m from the door's leaf at {:.2} rad: closer than the route's clearance of {clearance_m:.2} m", w.pos[0], w.pos[1], self.door.open_rad));
            }
            let mut p = person_frame(&rid, Role::Resident, PerceivedPosture::Walking, At { pos: w.pos, yaw: w.yaw, support: 0.0 }, 0.0, false);
            let inside = bath.contains(w.pos);
            if inside {
                p.truth_state = PersonState::InBathroom;
            }
            self.push(vec![p], (!inside).then_some(PerceivedPosture::Walking));
        }
        Err(format!("{rid}: the walk did not end within {MAX_ROUTE_FRAMES} frames"))
    }

    fn hold(
        &mut self,
        p: &PersonFrame,
        posture: PerceivedPosture,
        seconds: f32,
        extra: &[PersonFrame],
    ) {
        for _ in 0..(seconds * RATE_HZ).round() as usize {
            let mut people = vec![p.clone()];
            people.extend_from_slice(extra);
            self.push(people, Some(posture));
        }
    }

    /// The resident walks with the walker (in front of them) and a carer half
    /// a metre to the side, as when a carer walks them back to bed.
    fn walk_with_aid_and_carer(&mut self, from: [f32; 2], to: [f32; 2]) {
        let rid = self.rid.clone();
        let d = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
        let yaw = (to[1] - from[1]).atan2(to[0] - from[0]);
        let side = [-yaw.sin() * CARER_SIDE_M, yaw.cos() * CARER_SIDE_M];
        let n = ((d / (WALK_M_S * 0.7)) * RATE_HZ).ceil().max(1.0) as usize;
        for i in 0..n {
            let k = (i + 1) as f32 / n as f32;
            let pos = [
                from[0] + (to[0] - from[0]) * k,
                from[1] + (to[1] - from[1]) * k,
            ];
            let r = person_frame(
                &rid,
                Role::Resident,
                PerceivedPosture::Walking,
                At {
                    pos,
                    yaw,
                    support: 0.0,
                },
                0.0,
                true,
            );
            self.walker.position = [pos[0] + 0.35 * yaw.cos(), pos[1] + 0.35 * yaw.sin()];
            self.walker.yaw_rad = yaw;
            let s = person_frame(
                "staff-1",
                Role::Staff,
                PerceivedPosture::Walking,
                At {
                    pos: [pos[0] + side[0], pos[1] + side[1]],
                    yaw,
                    support: 0.0,
                },
                0.0,
                false,
            );
            self.push(vec![r, s], Some(PerceivedPosture::Walking));
        }
    }

    /// Walk in a straight line; with the aid, the walker moves in front.
    /// A carer walks from `from` to `to` while `still` (the resident) holds a posture.
    fn walk_other(
        &mut self,
        still: &PersonFrame,
        posture: PerceivedPosture,
        from: [f32; 2],
        to: [f32; 2],
    ) -> f32 {
        let d = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
        let yaw = (to[1] - from[1]).atan2(to[0] - from[0]);
        let n = ((d / CARER_M_S) * RATE_HZ).ceil().max(1.0) as usize;
        for i in 0..n {
            let k = (i + 1) as f32 / n as f32;
            let pos = [
                from[0] + (to[0] - from[0]) * k,
                from[1] + (to[1] - from[1]) * k,
            ];
            let s = person_frame(
                "staff-1",
                Role::Staff,
                PerceivedPosture::Walking,
                At {
                    pos,
                    yaw,
                    support: 0.0,
                },
                0.0,
                false,
            );
            self.push(vec![still.clone(), s], Some(posture));
        }
        yaw
    }

    /// The resident walks (no aid) with a carer half a metre to the side.
    fn walk_assisted(&mut self, from: [f32; 2], to: [f32; 2]) {
        let rid = self.rid.clone();
        let d = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
        let yaw = (to[1] - from[1]).atan2(to[0] - from[0]);
        let side = [-yaw.sin() * 0.5, yaw.cos() * 0.5];
        let n = ((d / (WALK_M_S * 0.7)) * RATE_HZ).ceil().max(1.0) as usize;
        for i in 0..n {
            let k = (i + 1) as f32 / n as f32;
            let pos = [
                from[0] + (to[0] - from[0]) * k,
                from[1] + (to[1] - from[1]) * k,
            ];
            let r = person_frame(
                &rid,
                Role::Resident,
                PerceivedPosture::Walking,
                At {
                    pos,
                    yaw,
                    support: 0.0,
                },
                0.0,
                false,
            );
            let s = person_frame(
                "staff-1",
                Role::Staff,
                PerceivedPosture::Walking,
                At {
                    pos: [pos[0] + side[0], pos[1] + side[1]],
                    yaw,
                    support: 0.0,
                },
                0.0,
                false,
            );
            self.push(vec![r, s], Some(PerceivedPosture::Walking));
        }
    }

    fn walk(&mut self, from: [f32; 2], to: [f32; 2], with_aid: bool) -> f32 {
        let rid = self.rid.clone();
        let d = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
        let yaw = (to[1] - from[1]).atan2(to[0] - from[0]);
        let n = ((d / WALK_M_S) * RATE_HZ).ceil().max(1.0) as usize;
        for i in 0..n {
            let k = (i + 1) as f32 / n as f32;
            let pos = [
                from[0] + (to[0] - from[0]) * k,
                from[1] + (to[1] - from[1]) * k,
            ];
            let p = person_frame(
                &rid,
                Role::Resident,
                PerceivedPosture::Walking,
                At {
                    pos,
                    yaw,
                    support: 0.0,
                },
                0.0,
                with_aid,
            );
            if with_aid {
                self.walker.position = [pos[0] + 0.35 * yaw.cos(), pos[1] + 0.35 * yaw.sin()];
                self.walker.yaw_rad = yaw;
            }
            self.push(vec![p], Some(PerceivedPosture::Walking));
        }
        yaw
    }
}

/// A straight walk from `a` to `b` that stays clear of walls and furniture.
fn clear_path(stage: &Stage, a: [f32; 2], b: [f32; 2]) -> bool {
    let d = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    let n = (d / 0.1).ceil() as usize;
    (1..n).all(|i| {
        let k = i as f32 / n as f32;
        stage.free([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k], 0.18)
    })
}

fn destination(stage: &Stage, rng: &mut ChaCha8Rng, from: [f32; 2], margin: f32) -> [f32; 2] {
    for _ in 0..500 {
        let p = stage.free_point(rng, margin);
        let d = ((p[0] - from[0]).powi(2) + (p[1] - from[1]).powi(2)).sqrt();
        if d > 1.0 && clear_path(stage, from, p) {
            return p;
        }
    }
    stage.places.standing_at_bed
}

/// Build one episode of `kind` on `stage` (with `layout` already applied), its steps joined as `transitions` joins
/// them. A snapped episode always builds; a moved one is refused if no draw has a route for every walk.
pub fn episode(stage: &Stage, layout: &Layout, kind: &'static str, id: String, rng: &mut ChaCha8Rng, transitions: Transitions) -> Result<Episode, String> {
    // The resident's id picks their figure (vigil-body character_for).
    let rid = format!("resident-{}", rng.gen_range(1..=crate::sampler::RESIDENT_IDS));
    match transitions {
        Transitions::Snapped => Ok(snapped_episode(stage, layout, kind, id, rng, rid)),
        Transitions::Moved => moved::episode(stage, layout, kind, id, &rid, rng),
    }
}

/// `episode`, snapped.
fn snapped_episode(stage: &Stage, layout: &Layout, kind: &'static str, id: String, rng: &mut ChaCha8Rng, rid: String) -> Episode {
    let mut b = Builder::new(stage, &rid);
    use PerceivedPosture as P;
    let lying = asleep(&mut b, rng);
    if kind == "carer-visit" {
        // A night check: the carer walks in, stands by the sleeping resident, leaves.
        let near = stage.places.standing_at_bed;
        let face = (lying.position[1] - near[1]).atan2(lying.position[0] - near[0]);
        b.walk_other(&lying, P::LyingInBed, STAFF_ENTRY, near);
        let standing = person_frame(
            "staff-1",
            Role::Staff,
            P::Standing,
            At {
                pos: near,
                yaw: face,
                support: 0.0,
            },
            0.0,
            false,
        );
        b.hold(&lying, P::LyingInBed, rng.gen_range(6.0..12.0), &[standing]);
        b.walk_other(&lying, P::LyingInBed, near, STAFF_ENTRY);
        b.hold(&lying, P::LyingInBed, 5.0, &[]);
        return finish(b, id, kind, layout, rng, None);
    }
    let edge = get_up(&mut b, rng);
    let start = stage.places.standing_at_bed;
    let with_aid = rng.gen_bool(0.5);
    let mut fall_t = None;
    match kind {
        "chair" if stage.chair.is_some() => {
            let chair = place(
                stage,
                rng,
                &rid,
                Role::Resident,
                P::SittingInChair,
                false,
            )
            .expect("chair exists");
            let face = chair.yaw_rad;
            let front = [
                chair.position[0] + 0.55 * face.cos(),
                chair.position[1] + 0.55 * face.sin(),
            ];
            b.walk(start, front, with_aid);
            b.hold(&chair, P::SittingInChair, rng.gen_range(15.0..25.0), &[]);
            b.walk(front, start, with_aid);
            b.hold(&edge, P::SittingOnBedEdge, 4.0, &[]);
            b.hold(&lying, P::LyingInBed, 6.0, &[]);
        }
        "fall" | "assisted-return" | "assisted-return-aid" => {
            let p = destination(stage, rng, start, 0.6);
            let yaw = b.walk(start, p, with_aid);
            let floor = if rng.gen_bool(0.6) {
                P::LyingOnFloor
            } else {
                P::SittingOnFloor
            };
            let down_yaw = if floor == P::LyingOnFloor {
                yaw
            } else {
                yaw + std::f32::consts::PI
            };
            let down = person_frame(
                &rid,
                Role::Resident,
                floor,
                At {
                    pos: p,
                    yaw: down_yaw,
                    support: 0.0,
                },
                0.0,
                false,
            );
            if with_aid {
                // The walker tips away as the resident goes down.
                b.walker.position = [p[0] + 0.6 * yaw.cos(), p[1] + 0.6 * yaw.sin()];
            }
            fall_t = Some(b.t);
            b.hold(&down, floor, 12.0, &[]);
            // A carer comes in and kneels beside the resident.
            let a: f32 = rng.gen_range(0.0..std::f32::consts::TAU);
            let mut beside = [p[0] + 0.6 * a.cos(), p[1] + 0.6 * a.sin()];
            if !stage.free(beside, 0.15) {
                beside = [p[0] - 0.6 * a.cos(), p[1] - 0.6 * a.sin()];
            }
            let d = ((beside[0] - STAFF_ENTRY[0]).powi(2) + (beside[1] - STAFF_ENTRY[1]).powi(2))
                .sqrt();
            let n = ((d / 1.0) * RATE_HZ).ceil().max(1.0) as usize;
            let syaw = (beside[1] - STAFF_ENTRY[1]).atan2(beside[0] - STAFF_ENTRY[0]);
            for i in 0..n {
                let k = (i + 1) as f32 / n as f32;
                let pos = [
                    STAFF_ENTRY[0] + (beside[0] - STAFF_ENTRY[0]) * k,
                    STAFF_ENTRY[1] + (beside[1] - STAFF_ENTRY[1]) * k,
                ];
                let s = person_frame(
                    "staff-1",
                    Role::Staff,
                    P::Walking,
                    At {
                        pos,
                        yaw: syaw,
                        support: 0.0,
                    },
                    0.0,
                    false,
                );
                b.push(vec![down.clone(), s], Some(floor));
            }
            let kneel_yaw = (p[1] - beside[1]).atan2(p[0] - beside[0]);
            let kneel = person_frame(
                "staff-1",
                Role::Staff,
                P::SittingOnFloor,
                At {
                    pos: beside,
                    yaw: kneel_yaw,
                    support: 0.0,
                },
                0.0,
                false,
            );
            b.hold(&down, floor, 10.0, std::slice::from_ref(&kneel));
            if kind == "assisted-return-aid" {
                // The carer helps the resident up; the walker is brought
                // back to them; they walk to bed together, the carer close
                // beside; the resident sits on the edge with the carer at
                // arm's length, then lies down; the carer leaves.
                let up = person_frame(
                    &rid,
                    Role::Resident,
                    P::Standing,
                    At {
                        pos: p,
                        yaw: kneel_yaw,
                        support: 0.0,
                    },
                    0.0,
                    false,
                );
                let helper = person_frame(
                    "staff-1",
                    Role::Staff,
                    P::Standing,
                    At {
                        pos: beside,
                        yaw: kneel_yaw,
                        support: 0.0,
                    },
                    0.0,
                    false,
                );
                b.walker.position = [p[0] + 0.4 * kneel_yaw.cos(), p[1] + 0.4 * kneel_yaw.sin()];
                b.walker.yaw_rad = kneel_yaw;
                b.hold(&up, P::Standing, 2.0, std::slice::from_ref(&helper));
                b.walk_with_aid_and_carer(p, start);
                let close = rng.gen_range(0.35..0.6);
                let by_bed = [start[0] + close, start[1] - 0.1];
                let watcher = person_frame(
                    "staff-1",
                    Role::Staff,
                    P::Standing,
                    At {
                        pos: by_bed,
                        yaw: std::f32::consts::PI,
                        support: 0.0,
                    },
                    0.0,
                    false,
                );
                b.hold(
                    &edge,
                    P::SittingOnBedEdge,
                    rng.gen_range(3.0..6.0),
                    std::slice::from_ref(&watcher),
                );
                b.hold(&lying, P::LyingInBed, 4.0, std::slice::from_ref(&watcher));
                b.walk_other(&lying, P::LyingInBed, by_bed, STAFF_ENTRY);
                b.hold(&lying, P::LyingInBed, 4.0, &[]);
            }
            if kind == "assisted-return" {
                // The carer helps the resident up and walks them back to bed, then leaves.
                let sit = person_frame(
                    &rid,
                    Role::Resident,
                    P::SittingOnFloor,
                    At {
                        pos: p,
                        yaw: kneel_yaw,
                        support: 0.0,
                    },
                    0.0,
                    false,
                );
                b.hold(&sit, P::SittingOnFloor, 3.0, &[kneel]);
                let up = person_frame(
                    &rid,
                    Role::Resident,
                    P::Standing,
                    At {
                        pos: p,
                        yaw: kneel_yaw,
                        support: 0.0,
                    },
                    0.0,
                    false,
                );
                let helper = person_frame(
                    "staff-1",
                    Role::Staff,
                    P::Standing,
                    At {
                        pos: beside,
                        yaw: kneel_yaw,
                        support: 0.0,
                    },
                    0.0,
                    false,
                );
                b.hold(&up, P::Standing, 2.0, std::slice::from_ref(&helper));
                b.walk_assisted(p, start);
                let by_bed = [start[0] + 0.55, start[1] - 0.15];
                let watcher = person_frame(
                    "staff-1",
                    Role::Staff,
                    P::Standing,
                    At {
                        pos: by_bed,
                        yaw: std::f32::consts::PI,
                        support: 0.0,
                    },
                    0.0,
                    false,
                );
                b.hold(&edge, P::SittingOnBedEdge, 4.0, std::slice::from_ref(&watcher));
                b.hold(&lying, P::LyingInBed, 4.0, &[watcher]);
                b.walk_other(&lying, P::LyingInBed, by_bed, STAFF_ENTRY);
                b.hold(&lying, P::LyingInBed, 4.0, &[]);
            }
        }
        _ => {
            let p = destination(stage, rng, start, 0.3);
            b.walk(start, p, with_aid);
            let there = person_frame(
                &rid,
                Role::Resident,
                P::Standing,
                At {
                    pos: p,
                    yaw: 0.0,
                    support: 0.0,
                },
                0.0,
                false,
            );
            b.hold(&there, P::Standing, rng.gen_range(2.0..5.0), &[]);
            b.walk(p, start, with_aid);
            b.hold(&edge, P::SittingOnBedEdge, 4.0, &[]);
            b.hold(&lying, P::LyingInBed, 6.0, &[]);
        }
    }
    finish(b, id, kind, layout, rng, fall_t)
}

/// Asleep in bed a while, as every kind starts: the lying figure.
fn asleep(b: &mut Builder, rng: &mut ChaCha8Rng) -> PersonFrame {
    let lying = place(b.stage, rng, &b.rid.clone(), Role::Resident, PerceivedPosture::LyingInBed, false).expect("bed postures always place");
    b.hold(&lying, PerceivedPosture::LyingInBed, rng.gen_range(8.0..14.0), &[]);
    lying
}

/// Sits up on the bed edge a while, then stands beside the bed for 2 s:
/// the figure on the edge.
fn get_up(b: &mut Builder, rng: &mut ChaCha8Rng) -> PersonFrame {
    let rid = b.rid.clone();
    let edge = place(b.stage, rng, &rid, Role::Resident, PerceivedPosture::SittingOnBedEdge, false).expect("bed postures always place");
    b.hold(&edge, PerceivedPosture::SittingOnBedEdge, rng.gen_range(5.0..9.0), &[]);
    let at = At { pos: b.stage.places.standing_at_bed, yaw: edge.yaw_rad, support: 0.0 };
    let stand = person_frame(&rid, Role::Resident, PerceivedPosture::Standing, at, 0.0, false);
    b.hold(&stand, PerceivedPosture::Standing, 2.0, &[]);
    edge
}

/// The bathroom visit's kind (check-only: in no set's kinds).
pub const BATHROOM_VISIT: &str = "bathroom-visit";
/// How long the resident stays in front of and on the toilet, s [D]: 600
/// frames are enough to test that the bathroom state holds; a stay as long
/// as the long-stay threshold (vigil-care `CareConfig::long_bathroom_s`,
/// 1,200 s) would cost ten times the render (the door-leaf pre-registration §3).
pub const VISIT_STAY_S: f32 = 120.0;
/// Standing in front of the toilet before sitting on it and after getting
/// up, s [D]: the 2 s the lab's residents stand beside the bed (`get_up`).
const TOILET_STAND_S: f32 = 2.0;
/// A walk that has not ended within this many frames is a bug.
const MAX_ROUTE_FRAMES: usize = 10_000;

/// The scripted bathroom visit of resident `resident` (the door-leaf
/// pre-registration's Part B), on `stage` with `layout` applied:
/// - asleep, then up from the bed as every kind (`asleep`, `get_up`);
/// - the walk to the en-suite bathroom along the World's route (vigil-day
///   `grid_search::first_path` on vigil-world's occupancy grid, the clearance
///   ladder `places::PERSON_CLEARANCES_M`), without the aid [D: the lab's
///   walker has no place in the bathroom; Part A has walks with it];
/// - in front of the toilet (`Places::bathroom_inside`), where they set the
///   door to their habit (`sampler::bath_door`, the roster's); then on the
///   toilet; then up in front of it again, where they set the door open and
///   wait until it is, `VISIT_STAY_S` in all;
/// - the walk back along the World's route, onto the bed edge 4 s and lying
///   down 6 s, as "up-and-back" ends.
///
/// The door turns at `DOOR_RATE_RAD_S`. The resident's true state is
/// `InBathroom` on every frame their floor position is in the bathroom (its
/// room polygon), so the truth leaves the camera's room where they do. A
/// visit whose route is missing, or that would bring the body within the
/// route's clearance of the leaf, is refused, never moved.
pub fn bathroom_visit(stage: &Stage, layout: &Layout, resident: &str, id: String, rng: &mut ChaCha8Rng) -> Result<Episode, String> {
    bathroom_visit_scripted(stage, layout, resident, id, rng, &VisitScript::PART_B)
}

/// A scripted bathroom visit (`bathroom_visit_scripted`): how long the
/// resident stays (`VISIT_STAY_S` in the door-leaf check), and who else
/// comes into the bedroom while they are in the bathroom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisitScript {
    pub stay_s: f32,
    pub companion: Option<Companion>,
    /// How its steps are joined (#257).
    pub transitions: Transitions,
}

impl VisitScript {
    /// The door-leaf check's Part B visit.
    pub const PART_B: VisitScript = VisitScript { stay_s: VISIT_STAY_S, companion: None, transitions: Transitions::Snapped };
}

/// Someone who comes into the bedroom during a visit's stay and is there
/// while the resident comes out (the leaf retrain's Part E, E-C and E-D).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Companion {
    pub id: &'static str,
    pub role: Role,
    /// They walk in from the bedroom's entry (`STAFF_ENTRY`) this long after
    /// the stay begins (the resident in front of the toilet), s.
    pub arrive_s: f32,
    /// Where they then are: floor points between these distances of the
    /// bathroom door zone (the product's `RoomContext::dist_to_bathroom_door`), m.
    pub from_door_m: [f32; 2],
    /// They walk to and fro between two such points (`COMPANION_LEG_M`
    /// apart), else stand at one, facing the bathroom.
    pub walks: bool,
}

/// A companion's to-and-fro walk: its two ends this far apart, m [D: a few
/// steps across part of the room].
pub const COMPANION_LEG_M: [f32; 2] = [1.0, 2.0];
/// The grid companion places are drawn from, m [D].
const PLACE_GRID_M: f32 = 0.1;
/// Places tried for a companion before the visit is refused [D].
const PLACE_TRIES: usize = 400;

/// `bathroom_visit` played to `script`: the stay lasts `script.stay_s` (the
/// toilet stands included), and its companion, if any, joins it
/// (`join_companion`). Without one it is `bathroom_visit`, draw for draw. Moved (`script.transitions`), its steps are
/// joined as module `moved` joins them, and its walks go round the parked walker too.
pub fn bathroom_visit_scripted(stage: &Stage, layout: &Layout, resident: &str, id: String, rng: &mut ChaCha8Rng, script: &VisitScript) -> Result<Episode, String> {
    if script.transitions == Transitions::Moved {
        return moved::bathroom_visit(stage, layout, resident, id, rng, script);
    }
    use vigil_day::grid_search::{first_path, ladder};
    use vigil_world::apartment::TOILET_SEAT_M;
    let (bath, leaf, habit) = bathroom_of(layout, resident, &id)?;
    let maps = ladder(&vigil_world::apartment::rasterise(layout), &vigil_day::places::PERSON_CLEARANCES_M);
    let p = stage.places;
    let route = |a: [f32; 2], b: [f32; 2]| first_path(&maps, a, b).ok_or(format!("{id}: no walking route from {a:?} to {b:?} at any clearance"));
    let (to_bath, r_in) = route(p.standing_at_bed, p.bathroom_inside)?;
    let (to_bed, r_out) = route(p.bathroom_inside, p.standing_at_bed)?;
    let mut b = Builder::new(stage, resident);
    let lying = asleep(&mut b, rng);
    let edge = get_up(&mut b, rng);
    b.walk_route(to_bath, r_in, edge.yaw_rad, bath, &leaf).map_err(|e| format!("{id}: {e}"))?;
    use PerceivedPosture as P;
    let front = person_frame(resident, Role::Resident, P::Standing, At { pos: p.bathroom_inside, yaw: p.toilet_yaw, support: 0.0 }, 0.0, false);
    let seated = person_frame(resident, Role::Resident, P::SittingInChair, At { pos: p.toilet_seat, yaw: p.toilet_yaw, support: TOILET_SEAT_M }, 0.0, false);
    let stay_from = b.frames.len();
    b.door.target_rad = habit;
    b.stay_in_bathroom(&front, TOILET_STAND_S);
    b.stay_in_bathroom(&seated, script.stay_s - 2.0 * TOILET_STAND_S);
    b.leave_toilet(&front);
    b.walk_route(to_bed, r_out, p.toilet_yaw, bath, &leaf).map_err(|e| format!("{id}: {e}"))?;
    b.hold(&edge, P::SittingOnBedEdge, 4.0, &[]);
    b.hold(&lying, P::LyingInBed, 6.0, &[]);
    finish_visit(b, stage, layout, &maps, script, stay_from, id, rng)
}

/// The bathroom of `layout` a visit by `resident` goes to: the room, its door's leaf and how far she opens the door
/// by habit (`sampler::bath_door`); refused if the layout has no bathroom or door, or she is not on the roster.
fn bathroom_of<'l>(layout: &'l Layout, resident: &str, id: &str) -> Result<(&'l Room, LeafFrame, f32), String> {
    use vigil_world::apartment::BATH_DOOR_ID;
    let bath = layout.rooms.iter().find(|r| r.kind == RoomKind::Bathroom).ok_or(format!("{id}: the layout has no bathroom"))?;
    let leaf = vigil_contract::door::leaf_frame(layout, BATH_DOOR_ID).ok_or(format!("{id}: the bathroom door has no leaf"))?;
    let habit = crate::sampler::bath_door(layout, resident, true).map(|d| d.open_rad).ok_or(format!("{id}: no door"))?;
    if !vigil_day::residents::roster().iter().any(|p| p.id() == resident) {
        return Err(format!("{id}: {resident} is not on the roster"));
    }
    Ok((bath, leaf, habit))
}

/// A visit's end: its companion, if any, joins it (`join_companion`) `arrive_s` after its stay began (frame
/// `stay_from`), walking in along the World's route on `maps`, and the episode is finished.
#[allow(clippy::too_many_arguments)]
fn finish_visit(mut b: Builder<'_>, stage: &Stage, layout: &Layout, maps: &[(f32, vigil_nav::Grid)], script: &VisitScript, stay_from: usize, id: String, rng: &mut ChaCha8Rng) -> Result<Episode, String> {
    if let Some(c) = &script.companion {
        if c.arrive_s >= script.stay_s {
            return Err(format!("{id}: the companion arrives {} s into a stay of {} s", c.arrive_s, script.stay_s));
        }
        let from = stay_from + (c.arrive_s * RATE_HZ).round() as usize;
        let walk_in = |to: [f32; 2]| vigil_day::grid_search::first_path(maps, STAFF_ENTRY, to).map(|(path, _)| path);
        join_companion(&mut b.frames, stage, layout, &walk_in, c, from, rng).map_err(|e| format!("{id}: {e}"))?;
    }
    Ok(finish(b, id, BATHROOM_VISIT, layout, rng, None))
}

/// Put companion `c` into `frames` from frame `from` to the end: they walk
/// in from `STAFF_ENTRY` along the World's route (vigil-day `first_path`,
/// the clearance ladder) at a carer's pace, then stand at their place, or
/// walk to and fro between two places, at the World's turn rate. The
/// places are drawn (seeded) from the camera room's free points on a
/// `PLACE_GRID_M` grid at `c.from_door_m` from the bathroom door zone, a
/// walk's whole leg among them; the first draw whose frames keep every leaf
/// clear of every body (`sampler::leaves_clear_people`) and the companion
/// two bodies' radii (`places::PERSON_CLEARANCES_M`, its first) from
/// everyone else is kept. With none in `PLACE_TRIES` draws the visit is
/// refused, never moved.
fn join_companion(frames: &mut [WorldFrame], stage: &Stage, layout: &Layout, walk_in: &dyn Fn([f32; 2]) -> Option<Vec<[f32; 2]>>, c: &Companion, from: usize, rng: &mut ChaCha8Rng) -> Result<(), String> {
    use rand::seq::SliceRandom;
    let body = vigil_day::places::PERSON_CLEARANCES_M[0];
    let room = vigil_perception::RoomContext::from_layout(layout, stage.places.standing_at_bed, stage.places.mattress_m);
    let at_range = |q: [f32; 2]| stage.free(q, body) && (c.from_door_m[0]..=c.from_door_m[1]).contains(&room.dist_to_bathroom_door(q));
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for q in &stage.room {
        (x0, y0, x1, y1) = (x0.min(q[0]), y0.min(q[1]), x1.max(q[0]), y1.max(q[1]));
    }
    let (nx, ny) = (((x1 - x0) / PLACE_GRID_M) as usize, ((y1 - y0) / PLACE_GRID_M) as usize);
    let mut places: Vec<[f32; 2]> = (0..=ny).flat_map(|j| (0..=nx).map(move |i| [x0 + i as f32 * PLACE_GRID_M, y0 + j as f32 * PLACE_GRID_M])).filter(|q| at_range(*q)).collect();
    places.shuffle(rng);
    let leg_clear = |a: [f32; 2], b: [f32; 2]| {
        let d = (b[0] - a[0]).hypot(b[1] - a[1]);
        (COMPANION_LEG_M[0]..=COMPANION_LEG_M[1]).contains(&d) && (0..=(d / 0.05).ceil() as usize).all(|i| {
            let k = i as f32 * 0.05 / d.max(1e-6);
            let k = k.min(1.0);
            at_range([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k])
        })
    };
    let face = stage.places.bathroom_inside;
    let n = frames.len().checked_sub(from).filter(|&n| n > 0).ok_or("the companion would arrive after the visit's end")?;
    let mut tries = 0;
    for (i, &a) in places.iter().enumerate() {
        let ends: Vec<Option<[f32; 2]>> = if c.walks { places[i + 1..].iter().copied().filter(|&b| leg_clear(a, b)).take(4).map(Some).collect() } else { vec![None] };
        for end in ends {
            tries += 1;
            if tries > PLACE_TRIES {
                return Err(format!("no place for {} in {PLACE_TRIES} draws", c.id));
            }
            let Some(track) = walk_in(a).map(|path| companion_track(path, c, a, end, face, n)) else { continue };
            let clear = frames[from..].iter().zip(&track).all(|(f, q)| {
                let apart = f.people.iter().all(|o| (o.position[0] - q.position[0]).hypot(o.position[1] - q.position[1]) >= 2.0 * body);
                let mut all = f.people.clone();
                all.push(q.clone());
                apart && crate::sampler::leaves_clear_people(layout, &f.doors, &all)
            });
            if clear {
                for (f, q) in frames[from..].iter_mut().zip(track) {
                    f.people.push(q);
                }
                return Ok(());
            }
        }
    }
    Err(format!("no place for {} among {} drawn", c.id, places.len()))
}

/// A companion's `n` frames: walking `path` in (from `STAFF_ENTRY` to `a`),
/// then standing there facing `face`, or (`end`) walking a to b and back.
fn companion_track(mut path: Vec<[f32; 2]>, c: &Companion, a: [f32; 2], end: Option<[f32; 2]>, face: [f32; 2], n: usize) -> Vec<PersonFrame> {
    // The route ends on the free cell nearest the place; the last step is onto it.
    if path.last() != Some(&a) {
        path.push(a);
    }
    let next = *path.get(1).unwrap_or(&a);
    let yaw0 = (next[1] - path[0][1]).atan2(next[0] - path[0][0]);
    let mut w = vigil_world::walk::Walk::new(path, yaw0, CARER_M_S);
    let mut legs = [a, end.unwrap_or(a)].into_iter().cycle().skip(1);
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let walking = !w.done();
        if walking {
            w.step(1.0 / RATE_HZ);
        } else if end.is_some() {
            let to = legs.next().expect("cycles");
            w = vigil_world::walk::Walk::new(vec![w.pos, to], w.yaw, CARER_M_S);
            w.step(1.0 / RATE_HZ);
        }
        let moving = walking || end.is_some();
        let (posture, yaw) = if moving { (PerceivedPosture::Walking, w.yaw) } else { (PerceivedPosture::Standing, (face[1] - w.pos[1]).atan2(face[0] - w.pos[0])) };
        out.push(person_frame(c.id, c.role, posture, At { pos: w.pos, yaw, support: 0.0 }, 0.0, false));
    }
    out
}

/// G-F's kind (module `g`; the G development plan, code/target-percd/out/g-dev-plan.md, sha256 c2cb6d9c…,
/// its P.1): the resident falls, and a carer present or arriving kneels beside her (`fall_with_carer`).
pub const FALL_WITH_CARER: &str = "fall-with-carer";
/// G-N's kinds: a carer kneels beside a resident who has not fallen, seated in the armchair or standing
/// (`kneel_beside`).
pub const KNEEL_BY_CHAIR: &str = "kneel-by-chair";
pub const KNEEL_BY_STANDING: &str = "kneel-by-standing";

/// Where a carer kneels, from the resident's pelvis (her `PersonFrame::position`, the pelvis on the floor), m.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KneelPlace {
    /// Beside her upper body: at this distance, `KNEEL_ANGLE_DEG` off her body's axis (`body_axis`), on her
    /// left or right (St John Ambulance's primary survey: "Kneel next to their chest").
    Beside(f32),
    /// Behind her along her walking direction, at this distance: the night's geometry (N-64; the night
    /// sim's carer kneels where it stood, escorting behind her, vigil-wing staff.rs).
    Behind(f32),
}

impl KneelPlace {
    pub fn distance_m(&self) -> f32 {
        match *self {
            KneelPlace::Beside(d) | KneelPlace::Behind(d) => d,
        }
    }
}

/// When a carer kneels, this long after the true fall, s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CarerTiming {
    /// Standing at the kneel point (StandingUpright) from at least `PRESENT_BEFORE_S` before the fall.
    Present(f32),
    /// Walking in from `STAFF_ENTRY` at `CARER_M_S`, kneeling on arrival.
    Arrives(f32),
}

impl CarerTiming {
    pub fn kneel_after_s(&self) -> f32 {
        match *self {
            CarerTiming::Present(s) | CarerTiming::Arrives(s) => s,
        }
    }
}

/// One G-F visit's carer: where and when they kneel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CarerFall {
    pub place: KneelPlace,
    pub timing: CarerTiming,
}

/// The angle off her axis at which a carer kneels beside her, drawn uniformly, degrees (the plan's P.1: beside
/// her upper body).
pub const KNEEL_ANGLE_DEG: [f32; 2] = [20.0, 70.0];
/// A present carer stands at the kneel point at least this long before the fall, s (the plan's P.1).
pub const PRESENT_BEFORE_S: f32 = 6.0;
/// A carer kneels this long before the resident sits up, s [D: four `hold_s`; the plan's P.1].
pub const KNEEL_S: f32 = 20.0;
/// A kneel point is free of walls and furniture by this much, m (as the fall kind's `beside`).
pub const KNEEL_FREE_M: f32 = 0.15;
/// Draws of a kneel point (an angle and a side, or for `KneelPlace::Behind` the place of the fall) before a
/// draw is given up (the plan's P.1).
pub const KNEEL_TRIES: usize = 8;
/// Draws of a whole G visit's geometry (her places, the walker's use, the place of the fall and the kneel point)
/// before the visit is refused, each drawn again while her body on the floor is not on clear floor (`floor_free`),
/// the walker finds no rest (`walker_rest`), a walk has no route (`route`) or a frame breaks the rules as rendered
/// (`first_contact`) [D: Amendment 2, A2.1].
pub const DRAW_TRIES: usize = 256;
/// The rules on two bodies and on the walker, and the kneeling carer's turn, are the home's and the lab's one
/// source (vigil-world `kneel`, #254): `BODY_CLEAR_M` 0.12 m between one body's legs (`LEG_SEGMENTS`) and the
/// other's body (`BODY_SEGMENTS`) in space (`bodies_clear_m`, `segment_distance`, on `joints`: the pose the
/// renderer draws, as the lab's labels read it; Amendment 2, A2.1); every keypoint `WALKER_MARGIN_M` 0.08 m
/// outside the walker's footprint on the floor plan (`keypoints_clear_of_walker`, `keypoints_walker_gap_m`;
/// A2.1.9); her body's axis on the floor plan (`body_axis`, `AXIS_MIN_M`); a kneel turned off facing her pelvis
/// by the first of `KNEEL_TURNS_DEG` that keeps `BODY_CLEAR_M` (`kneel_turned`). Where a G carer kneels is drawn
/// here (`kneel_point`), as the G sets' scripts were pinned.
pub use vigil_world::kneel::{
    bodies_clear_m, body_axis, joints, keypoints_clear_of_walker, keypoints_walker_gap_m, kneel_turned, segment_distance, AXIS_MIN_M, BODY_CLEAR_M, BODY_SEGMENTS, KNEEL_TURNS_DEG, LEG_SEGMENTS,
    WALKER_MARGIN_M,
};
use vigil_world::kneel::facing;
/// Every frame's people in the pose the renderer draws for them: tracked over the frames in order (vigil-body
/// `PoseTracker`, its cross-fades and turn rate), their hands on the walker's grips while walking with it, the
/// pose recorded in each `PersonFrame::body`. Every render of the lab's episodes tracks them so
/// (`track_bodies`).
pub fn track_frames(layout: &Layout, frames: &mut [WorldFrame]) {
    let walker_item = layout.furniture.iter().find(|f| f.kind == vigil_contract::FurnitureKind::Walker).cloned();
    let mut tracker = vigil_body::PoseTracker::new();
    for f in frames {
        let walker = f.objects.first().cloned();
        tracker.track_contacts(f.t, &mut f.people, |p| vigil_body::Contacts {
            grips: (p.truth_state == PersonState::WalkingWithAid)
                .then_some(())
                .and(walker_item.as_ref().zip(walker.as_ref()))
                .map(|(w, o)| vigil_optics::furniture::walker_grips(w, o.position, o.yaw_rad).map(|g| [g.x as f32, g.y as f32, g.z as f32])),
        });
    }
}

/// Each episode's frames tracked (`track_frames`), as rendered.
pub fn track_bodies(episodes: &mut [Episode]) {
    for e in episodes {
        track_frames(&e.layout, &mut e.frames);
    }
}

/// The walker's pose in a frame (its first object).
fn walker_pose(f: &WorldFrame) -> Option<vigil_nav::Pose2> {
    f.objects.first().map(|w| vigil_nav::Pose2 { x: w.position[0], y: w.position[1], yaw: w.yaw_rad })
}

/// The frames on which the walker is in her hands: those on which she walks with it (`PersonState::WalkingWithAid`),
/// and those after them on which she stands where she stopped with it and it has not moved. Only then may her
/// keypoints be in its footprint (Amendment 2, A2.1.9).
pub fn walker_in_hand(frames: &[WorldFrame]) -> Vec<bool> {
    let her = |f: &WorldFrame| f.people.iter().find(|p| p.role == Role::Resident).map(|p| (p.position, p.truth_state));
    let mut hand: Vec<bool> = Vec::with_capacity(frames.len());
    for (i, f) in frames.iter().enumerate() {
        let walking = her(f).is_some_and(|(_, s)| s == PersonState::WalkingWithAid);
        let kept = i > 0
            && hand[i - 1]
            && her(f).zip(her(&frames[i - 1])).is_some_and(|((a, _), (b, _))| a == b)
            && walker_pose(f) == walker_pose(&frames[i - 1]);
        hand.push(walking || kept);
    }
    hand
}

/// What a G visit's check found (`first_contact`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Contact {
    /// Two people closer than `BODY_CLEAR_M` (`bodies_clear_m`), their distance, m (A2.1.1).
    Bodies(f32),
    /// A keypoint of the person in this role within `WALKER_MARGIN_M` of the walker's footprint (A2.1.9).
    Walker(Role),
}

/// The first frame of `frames`, tracked from the first as rendered (`track_frames`), that breaks Amendment 2's
/// A2.1.1 or A2.1.9, and what it breaks: two people closer than `BODY_CLEAR_M` (`bodies_clear_m`), or a keypoint of
/// either within `WALKER_MARGIN_M` of the walker's footprint, parked or at rest (`keypoints_clear_of_walker`; hers
/// not while it is in her hands, `walker_in_hand`). None if no frame does.
pub fn first_contact(layout: &Layout, frames: &[WorldFrame]) -> Option<(usize, Contact)> {
    let mut tracked = frames.to_vec();
    track_frames(layout, &mut tracked);
    let hand = walker_in_hand(&tracked);
    tracked.iter().enumerate().find_map(|(i, f)| {
        if let [a, b] = f.people.as_slice() {
            let m = bodies_clear_m(a, b);
            if m < BODY_CLEAR_M {
                return Some((i, Contact::Bodies(m)));
            }
        }
        let w = walker_pose(f)?;
        f.people.iter().find(|p| !(p.role == Role::Resident && hand[i]) && !keypoints_clear_of_walker(p, w)).map(|p| (i, Contact::Walker(p.role)))
    })
}

/// Whether her floor discs (`sampler::body_discs`) all lie on clear floor (`Stage::free`, each at its radius): on
/// the floor, her head and feet no more than her pelvis are in a wall or the furniture (Amendment 2, A2.1).
pub fn floor_free(stage: &Stage, p: &PersonFrame) -> bool {
    crate::sampler::body_discs(p).iter().all(|&(c, r)| stage.free(c, r))
}

/// How far from her pelvis her walker may come to rest when she falls with it, m, nearest first: the lab's fall
/// kind's 0.6 m, then farther [D: Amendment 2, A2.2].
pub const WALKER_REST_M: [f32; 6] = [0.6, 0.8, 1.0, 1.2, 1.4, 1.6];
/// The directions, off her walk, in which her walker may come to rest, degrees, straight on first: it rolls on or
/// goes over to one side [D: Amendment 2, A2.2].
pub const WALKER_REST_TURNS_DEG: [f32; 7] = [0.0, 30.0, -30.0, 60.0, -60.0, 90.0, -90.0];

/// Where her walker comes to rest when she falls with it at p, walking `yaw`: at the first of `WALKER_REST_M`, and
/// at each the first of `WALKER_REST_TURNS_DEG` off her walk (turned that way), at which the room and its furniture
/// clear its footprint (`walker_poses::walker_clear`) and every keypoint of `still` (her on the floor, sitting up and
/// standing; the carer kneeling and standing by her: the walker came to rest, or the carer moved it, out of their
/// places) keeps `WALKER_MARGIN_M` out of it (`keypoints_clear_of_walker`, in each one's still pose); None if none does.
pub fn walker_rest(layout: &Layout, still: &[PersonFrame], p: [f32; 2], yaw: f32) -> Option<vigil_nav::Pose2> {
    WALKER_REST_M
        .iter()
        .flat_map(|d| WALKER_REST_TURNS_DEG.iter().map(move |t| (d, yaw + t.to_radians())))
        .map(|(d, a)| vigil_nav::Pose2 { x: p[0] + d * a.cos(), y: p[1] + d * a.sin(), yaw: a })
        .find(|&w| crate::walker_poses::walker_clear(layout, w) && still.iter().all(|s| keypoints_clear_of_walker(s, w)))
}

/// Turns of the carer's place by the bed round her standing place, degrees (`watch_spot`; Amendment 2, A2.1).
pub const WATCH_TURNS_DEG: [f32; 12] = [0.0, 30.0, -30.0, 60.0, -60.0, 90.0, -90.0, 120.0, -120.0, 150.0, -150.0, 180.0];

/// Where the carer waits while she sits on the bed edge and lies down after a G-F fall (the plan's step 8): the
/// lab's fall kind's place, 0.55 m along and 0.15 m across from `standing_at_bed`, turned round that place by the
/// first of `WATCH_TURNS_DEG` at which it is on clear floor (`Stage::free`, `KNEEL_FREE_M`) and every keypoint of
/// the carer standing there, facing `toward` (her on the bed edge), keeps `WALKER_MARGIN_M` out of the walker's
/// footprint at `walker` (`keypoints_clear_of_walker`). The lab's place is 0.10 m from the walker parked at the
/// bedside. None if no turn is clear.
pub fn watch_spot(stage: &Stage, walker: vigil_nav::Pose2, toward: [f32; 2]) -> Option<[f32; 2]> {
    let s = stage.places.standing_at_bed;
    WATCH_TURNS_DEG
        .iter()
        .map(|t| {
            let (sn, c) = t.to_radians().sin_cos();
            [s[0] + 0.55 * c + 0.15 * sn, s[1] + 0.55 * sn - 0.15 * c]
        })
        .find(|&q| stage.free(q, KNEEL_FREE_M) && keypoints_clear_of_walker(&carer_at(PerceivedPosture::Standing, q, toward), walker))
}

/// Why a G visit's draws were given up, each counted once (Amendment 2, A2.1.8 and A2.1.9):
/// - `no_point`: no free kneel point (`kneel_point`);
/// - `not_free`: her body on the floor not on clear floor (`floor_free`);
/// - `no_rest`: her walker with no rest clear of the people by it (`walker_rest`);
/// - `no_watch`: no place by the bed clear of the walker (`watch_spot`);
/// - `no_route`: a walk with no route (`route`), by the walk's name and why its straight line fails (at its end or on the way);
/// - `crossed`: a held frame (no one walking) on which the bodies come closer than `BODY_CLEAR_M` as rendered, by the
///   part of the script: before the carer kneels, from the kneel to the end of her standing after it (G-N: to the
///   carer's exit), and after;
/// - `walker`: a held frame on which a keypoint is in the walker's margin as rendered, by whose and their true state;
/// - `on_walks`: a walk's frame on which either is found, as rendered. `route` checks every walk frame as rendered
///   before it is used, so this is 0 unless a walk was not routed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Misses {
    pub no_point: usize,
    pub not_free: usize,
    pub no_rest: usize,
    pub no_watch: usize,
    pub no_route: std::collections::BTreeMap<String, usize>,
    pub crossed: [usize; 3],
    pub walker: std::collections::BTreeMap<String, usize>,
    pub on_walks: usize,
}

impl Misses {
    /// The draws given up.
    pub fn total(&self) -> usize {
        self.no_point + self.not_free + self.no_rest + self.no_watch + self.no_route.values().sum::<usize>() + self.crossed.iter().sum::<usize>() + self.walker.values().sum::<usize>() + self.on_walks
    }

    /// Counts `other` in.
    pub fn add(&mut self, other: &Misses) {
        self.no_point += other.no_point;
        self.not_free += other.not_free;
        self.no_rest += other.no_rest;
        self.no_watch += other.no_watch;
        for (k, n) in &other.no_route {
            *self.no_route.entry(k.clone()).or_default() += n;
        }
        for (a, b) in self.crossed.iter_mut().zip(other.crossed) {
            *a += b;
        }
        for (k, n) in &other.walker {
            *self.walker.entry(k.clone()).or_default() += n;
        }
        self.on_walks += other.on_walks;
    }

    /// "n with no kneel point; … ; m on a walk's frames as rendered".
    pub fn line(&self) -> String {
        let c = self.crossed;
        let each = |m: &std::collections::BTreeMap<String, usize>| if m.is_empty() { "0".to_string() } else { m.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ") };
        format!(
            "{} with no kneel point; {} with her body on the floor in a wall or the furniture; {} with no walker rest; {} with no place by the bed; no route for a walk (why its straight line fails): {}; held frames as rendered: the bodies cross {} / {} / {} (before the kneel / to her standing / after), in the walker: {}; {} on a walk's frames as rendered",
            self.no_point,
            self.not_free,
            self.no_rest,
            self.no_watch,
            each(&self.no_route),
            c[0],
            c[1],
            c[2],
            each(&self.walker),
            self.on_walks
        )
    }
}

/// How a G visit was built (Amendment 2, A2.1.8, A2.1.9, A2.1.10 and A2.4): the draws taken (the last built it) and
/// why the others were given up; its walks, those that go round something through a waypoint (`route`), and those on
/// which the carer followed her single file (`FOLLOW_LAG_M`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draws {
    pub draws: usize,
    pub misses: Misses,
    pub walks: usize,
    pub routed: usize,
    pub followed: usize,
}

/// The axis a kneel point's angle is drawn off: on the floor her body's (`body_axis`), else her facing.
pub fn kneel_axis(p: &PersonFrame) -> Result<[f32; 2], String> {
    if matches!(p.truth_state, PersonState::LyingOnFloor | PersonState::SittingOnFloor) {
        body_axis(p)
    } else {
        Ok([p.yaw_rad.cos(), p.yaw_rad.sin()])
    }
}

/// Frames in `seconds`, as `Builder::hold` counts them.
fn frames_in(seconds: f32) -> usize {
    (seconds * RATE_HZ).round() as usize
}

/// A carer in `posture` at `pos`, facing `toward`.
fn carer_at(posture: PerceivedPosture, pos: [f32; 2], toward: [f32; 2]) -> PersonFrame {
    person_frame("staff-1", Role::Staff, posture, At { pos, yaw: facing(pos, toward), support: 0.0 }, 0.0, false)
}

/// Carer "staff-1" kneeling at `pos`, turned `yaw`: the night's kneel (vigil-world `kneel::kneeling_carer`,
/// `KNEEL_POSE`: `Posture::Sitting`, `PersonState::Kneeling`, which plays the staff clip `KneelToHelp`, vigil-body
/// rig.rs), not a staff frame in SittingOnFloor (the `SittingOnFloor` clip).
pub fn kneeling_carer(pos: [f32; 2], yaw: f32) -> PersonFrame {
    vigil_world::kneel::kneeling_carer("staff-1", pos, yaw)
}

/// A carer kneeling `d` from her pelvis (`her.position`), `KNEEL_ANGLE_DEG` off `axis` on a drawn side, turned by
/// `kneel_turned`; the other side if that one is not free (`KNEEL_FREE_M`) or no turn clears her; a new angle and
/// side up to `KNEEL_TRIES` times.
fn kneel_point(stage: &Stage, rng: &mut ChaCha8Rng, her: &PersonFrame, axis: [f32; 2], d: f32) -> Option<PersonFrame> {
    let (a0, pelvis) = (axis[1].atan2(axis[0]), her.position);
    for _ in 0..KNEEL_TRIES {
        let th = rng.gen_range(KNEEL_ANGLE_DEG[0]..KNEEL_ANGLE_DEG[1]).to_radians();
        let s = if rng.gen_bool(0.5) { 1.0 } else { -1.0 };
        for side in [s, -s] {
            let a = a0 + side * th;
            let q = [pelvis[0] + d * a.cos(), pelvis[1] + d * a.sin()];
            if let Some(k) = stage.free(q, KNEEL_FREE_M).then(|| kneel_turned(q, her)).flatten() {
                return Some(k);
            }
        }
    }
    None
}

/// One draw of a G-F visit's fall: the place p, her walking direction there, her floor posture, her figure on the
/// floor and the kneeling carer.
struct CarerFallDraw {
    p: [f32; 2],
    yaw: f32,
    floor: PerceivedPosture,
    down: PersonFrame,
    kneeler: PersonFrame,
}

/// Where a G-F visit's resident falls and its carer kneels. The fall is the lab's fall kind's: p from
/// `destination` (margin 0.6 m), lying on 60 % of draws and sitting on 40 %, lying along her walk or sitting facing
/// back. `KneelPlace::Beside` draws the kneel point (`kneel_point`) off her body's axis on the floor;
/// `KneelPlace::Behind` puts it behind her along her walk, turned by `kneel_turned`, and if that is not free or
/// clear of her, draws the fall again, up to `KNEEL_TRIES` times.
fn fall_place(stage: &Stage, rng: &mut ChaCha8Rng, rid: &str, start: [f32; 2], place: &KneelPlace) -> Result<CarerFallDraw, String> {
    use PerceivedPosture as P;
    let tries = if matches!(place, KneelPlace::Behind(_)) { KNEEL_TRIES } else { 1 };
    for _ in 0..tries {
        let p = destination(stage, rng, start, 0.6);
        let yaw = facing(start, p);
        let floor = if rng.gen_bool(0.6) { P::LyingOnFloor } else { P::SittingOnFloor };
        let down_yaw = if floor == P::LyingOnFloor { yaw } else { yaw + std::f32::consts::PI };
        let down = person_frame(rid, Role::Resident, floor, At { pos: p, yaw: down_yaw, support: 0.0 }, 0.0, false);
        let kneeler = match *place {
            KneelPlace::Beside(d) => kneel_point(stage, rng, &down, body_axis(&down)?, d),
            KneelPlace::Behind(d) => {
                let q = [p[0] - d * yaw.cos(), p[1] - d * yaw.sin()];
                stage.free(q, KNEEL_FREE_M).then(|| kneel_turned(q, &down)).flatten()
            }
        };
        if let Some(kneeler) = kneeler {
            return Ok(CarerFallDraw { p, yaw, floor, down, kneeler });
        }
    }
    Err(format!("no free kneel point {place:?} clear of her body in {KNEEL_TRIES} draws"))
}

/// In G only, the walker is parked this much farther along the bed (+x) than the lab's `aid_bedside`, m [D: the least
/// of the measured 0.10-m steps (g-diag4) at which her places by the bed clear A2.1.9 as rendered: at the lab's park
/// her arm, standing at `standing_at_bed`, is 0.006-0.045 m from the walker's footprint for every resident, and every
/// walk out of and into that place is within `WALKER_MARGIN_M` of it; 0.20 m farther, only the walks heading into
/// the walker are, and those are routed round it] (Amendment 2, A2.2: a G-only difference from the training sets).
pub const G_PARK_SHIFT_M: f32 = 0.20;

/// The walker parked at the bedside in a G visit: `G_PARK_SHIFT_M` along +x from the lab's `aid_bedside`, square to
/// the room as the lab parks it.
pub fn g_parked(stage: &Stage) -> vigil_nav::Pose2 {
    vigil_nav::Pose2 { x: stage.places.aid_bedside[0] + G_PARK_SHIFT_M, y: stage.places.aid_bedside[1], yaw: 0.0 }
}

/// A walk starts once its walker has turned in place to within this of its first heading, as rendered, degrees [D:
/// so nobody starts a walk facing the old way; vigil-body turns the figure toward the frame's yaw at `TURN_RATE`
/// (`rig::damp_angle`), closing four fifths of the gap each 0.2 s frame, so a half turn takes three frames].
pub const TURN_DONE_DEG: f32 = 5.0;
/// The most frames of a turn in place (`turn_frames`).
const TURN_MAX_FRAMES: usize = 10;

/// The frames one standing in place, rendered facing `yaw` (None: not in the room before, so they come in facing
/// their way), turns toward `heading` at vigil-body's own turn rate (`rig::damp_angle`, `rig::TURN_RATE`, one frame
/// every 1 / `RATE_HZ` s) before the rendered yaw is within `TURN_DONE_DEG` of it.
fn turn_frames(yaw: Option<f32>, heading: f32) -> usize {
    let Some(mut y) = yaw else { return 0 };
    let gap = |y: f32| (heading - y).sin().atan2((heading - y).cos()).abs();
    let mut n = 0;
    while gap(y) > TURN_DONE_DEG.to_radians() && n < TURN_MAX_FRAMES {
        y = vigil_body::rig::damp_angle(y, heading, vigil_body::rig::TURN_RATE, 1.0 / RATE_HZ);
        n += 1;
    }
    n
}

/// Rings round an obstacle on which a walk's waypoints are tried, m outside the walker's footprint or a still
/// person's keypoints on the floor plan [D: a walking body's half-stride and arm swing, about 0.5 m, and a wider
/// ring] (Amendment 2, A2.1.9).
pub const ROUTE_RINGS_M: [f32; 2] = [0.5, 0.8];
/// Clearances of a walk's grid routes (`grid_lines`), m: its line keeps this far out of the walker's footprint and a
/// still person's keypoints on the floor plan [D: from a walking body's half-width as rendered, 0.20 m for the carer
/// and up to 0.24 m for the residents (`walking_reach_m`, the test
/// `a_follower_keeps_the_bodies_depth_and_the_body_rule_behind_her`), rounded up to 0.25 m, in 0.05-0.15 m steps
/// out to `ROUTE_RINGS_M`'s wider ring; the walk as rendered (`walk_check`) decides, so a narrow one only adds a
/// candidate] (Amendment 2, A2.1.9).
pub const ROUTE_CLEARANCES_M: [f32; 7] = [0.25, 0.3, 0.35, 0.4, 0.5, 0.65, 0.8];
/// The cell of the grid a walk's grid routes are searched on, m [D: fine enough for the lab room's narrowest way
/// through, the 0.675 m between the parked walker and the armchair, at every clearance up to 0.4 m].
const ROUTE_GRID_M: f32 = 0.025;
/// Routes a walk tries as rendered, shortest first, before it has no route [D] (Amendment 2, A2.1.9).
pub const ROUTE_TRIES: usize = 400;
/// A route's points keep this far from walls and furniture (`Stage::free`), m, as the lab's walks (`clear_path`).
const ROUTE_FREE_M: f32 = 0.18;
/// A waypoint keeps this far from walls and furniture, m (the sampler's body margin).
const WAYPOINT_FREE_M: f32 = 0.22;
/// Two waypoints this close are one, m.
const WAYPOINT_SAME_M: f32 = 0.05;
/// Near a walk's own ends (places drawn by their own rules) its points are not held to `ROUTE_FREE_M`, m.
const ROUTE_END_M: f32 = 0.3;
/// Frames after a walk on which the walker's next frame (`Mover::then`) is checked too: vigil-body's 0.35 s
/// cross-fade, two frames at 5 Hz, and one more.
const ROUTE_AFTER_FRAMES: usize = 3;
/// The most frames she is held at a place while the carer walks, before the hold is cut to the walk's length [D:
/// 60 s; a G walk takes under 20 s].
const HOLD_MAX_FRAMES: usize = 300;
/// Frame times enough for any G visit [D: 10 min].
const VISIT_MAX_FRAMES: usize = 3000;

/// The floor-plan distance between two points, m.
fn span_m(a: [f32; 2], b: [f32; 2]) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

/// Frame times, as `Builder::push` steps them (from 0 s, by 1 / `RATE_HZ`).
pub(crate) fn frame_times(n: usize) -> Vec<f32> {
    std::iter::successors(Some(0.0f32), |t| Some(t + 1.0 / RATE_HZ)).take(n).collect()
}

/// The frames of a walk along `points` at `speed` m/s, each its position and heading: `ceil(length / speed ×
/// RATE_HZ)` frames (at least one), each at its share of the length and heading along its segment, the last
/// exactly at the end (as `Builder::walk` steps a straight walk).
fn along(points: &[[f32; 2]], speed: f32) -> Vec<([f32; 2], f32)> {
    let segs: Vec<([f32; 2], [f32; 2], f32)> = points.windows(2).map(|w| (w[0], w[1], span_m(w[0], w[1]))).filter(|s| s.2 > 0.0).collect();
    let total: f32 = segs.iter().map(|s| s.2).sum();
    let end = points[points.len() - 1];
    let last_yaw = segs.last().map_or(0.0, |&(a, b, _)| facing(a, b));
    let n = ((total / speed) * RATE_HZ).ceil().max(1.0) as usize;
    (1..=n)
        .map(|k| {
            if k == n {
                return (end, last_yaw);
            }
            let mut s = total * k as f32 / n as f32;
            for &(a, b, l) in &segs {
                if s <= l {
                    let u = s / l;
                    return ([a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u], facing(a, b));
                }
                s -= l;
            }
            (end, last_yaw)
        })
        .collect()
}

/// The walker's pose `WALK_AID_AHEAD_M` ahead of one walking at `pos` heading `yaw`, as `Builder::walk` carries it.
fn carried(pos: [f32; 2], yaw: f32) -> vigil_nav::Pose2 {
    vigil_nav::Pose2 { x: pos[0] + WALK_AID_AHEAD_M * yaw.cos(), y: pos[1] + WALK_AID_AHEAD_M * yaw.sin(), yaw }
}

/// How far ahead of her pelvis the walker goes while she walks with it, m (`Builder::walk`).
const WALK_AID_AHEAD_M: f32 = 0.35;

/// One person's poses as rendered, tracked over their own frames alone. vigil-body's `PoseTracker` keeps each
/// person by id and moves each from their own frames only, so these are the poses `track_frames` gives them over
/// the whole visit, with the walker's grips while she walks with it, as `track_frames` takes them.
#[derive(Clone)]
struct Lane {
    tracker: vigil_body::PoseTracker,
    item: Option<vigil_contract::Furniture>,
    /// The yaw the figure was rendered at on the last frame stepped (None: nobody on it).
    yaw: Option<f32>,
}

impl Lane {
    fn new(layout: &Layout) -> Lane {
        Lane { tracker: vigil_body::PoseTracker::new(), item: layout.furniture.iter().find(|f| f.kind == vigil_contract::FurnitureKind::Walker).cloned(), yaw: None }
    }

    /// The person on the frame at `t` (None: nobody, as while they are out) in the pose drawn for it, the walker at
    /// `w`.
    fn step(&mut self, t: f32, p: Option<&PersonFrame>, w: vigil_nav::Pose2) -> Option<PersonFrame> {
        let mut people: Vec<PersonFrame> = p.into_iter().cloned().collect();
        let item = self.item.as_ref();
        self.tracker.track_contacts(t, &mut people, |q| vigil_body::Contacts {
            grips: (q.truth_state == PersonState::WalkingWithAid)
                .then_some(())
                .and(item)
                .map(|f| vigil_optics::furniture::walker_grips(f, [w.x, w.y], w.yaw).map(|g| [g.x as f32, g.y as f32, g.z as f32])),
        });
        let p = people.pop();
        self.yaw = p.as_ref().and_then(|p| p.body.as_ref()).map(|b| b.yaw_rad);
        p
    }
}

/// One person's frames on a walk: walking at a point heading a way, and standing there facing it (turning in place).
type Gait<'a> = (&'a dyn Fn([f32; 2], f32) -> PersonFrame, &'a dyn Fn([f32; 2], f32) -> PersonFrame);

/// One who walks a routed walk.
struct Mover<'a> {
    /// Their frame walking at a point, heading a way.
    frame: &'a dyn Fn([f32; 2], f32) -> PersonFrame,
    /// Their frame standing at a point, facing a way: as they turn in place before the walk's first step
    /// (`turn_frames`).
    standing: &'a dyn Fn([f32; 2], f32) -> PersonFrame,
    /// Their lane before the walk's first frame (None: they come in on it, as the carer does).
    lane: Option<Lane>,
    /// Whether they carry the walker (`carried`); their keypoints are then not held to it.
    carries: bool,
    /// Their place off the route on the floor plan (the carer beside her on the walk back to bed).
    offset: [f32; 2],
    /// Walking her route this far behind her along it instead, m (`follow_path`; the carer through a gap too
    /// narrow for the two side by side, `FOLLOW_LAG_M`; Amendment 2, A2.1.10).
    lag: Option<f32>,
    /// Their frame held after the walk, checked on its first `ROUTE_AFTER_FRAMES`.
    then: Option<PersonFrame>,
}

impl Mover<'_> {
    /// Their positions and headings on the frames of `path`: its own, off it by `offset`, or lagging along it
    /// (`follow_path`).
    fn frames_on(&self, path: &[([f32; 2], f32)]) -> Vec<([f32; 2], f32)> {
        match self.lag {
            Some(lag) => follow_path(path, lag),
            None => path.iter().map(|&(q, yaw)| ([q[0] + self.offset[0], q[1] + self.offset[1]], yaw)).collect(),
        }
    }
}

/// How far behind her the carer walks her route where the two cannot walk side by side, pelvis to pelvis along the
/// route, m; at the end the carer stops this far short of her, as they walk at her pace and stop as she does [D: the
/// most her keypoints reach behind her pelvis and the carer's ahead of theirs on a walk at the walk back's pace, as
/// rendered (`walking_reach_m`, measured over every resident and the carer by the test
/// `a_follower_keeps_the_bodies_depth_and_the_body_rule_behind_her`, rounded up to the centimetre), and
/// `BODY_CLEAR_M` between the two] (Amendment 2, A2.1.10).
pub const FOLLOW_LAG_M: f32 = 0.80;
/// The free width across a route that two need to walk side by side, m [D: her width and the carer's walking at
/// that pace as rendered (`walking_reach_m`, across the heading, the same test) and `BODY_CLEAR_M` between them]
/// (Amendment 2, A2.1.10).
pub const ABREAST_WIDTH_M: f32 = 1.01;

/// A follower's positions and headings on the frames of `path` (hers): on each, the point `lag` behind hers along
/// the line her frames walk, at that segment's heading; before the line's start, on its extension back along her
/// first heading. They stand while she turns in place (her frames do not move) and stop when she stops.
fn follow_path(path: &[([f32; 2], f32)], lag: f32) -> Vec<([f32; 2], f32)> {
    let h0 = path[0].1;
    let s = arc_m(path);
    (0..path.len())
        .map(|j| {
            let f = s[j] - lag;
            if f <= 0.0 {
                return ([path[0].0[0] + f * h0.cos(), path[0].0[1] + f * h0.sin()], h0);
            }
            let k = (1..path.len()).find(|&k| s[k] >= f).unwrap_or(path.len() - 1);
            let (a, b) = (path[k - 1].0, path[k].0);
            let u = if s[k] > s[k - 1] { (f - s[k - 1]) / (s[k] - s[k - 1]) } else { 1.0 };
            ([a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u], path[k].1)
        })
        .collect()
}

/// How far along `path` (hers) each of its frames is, m.
fn arc_m(path: &[([f32; 2], f32)]) -> Vec<f32> {
    let mut s = vec![0.0f32; path.len()];
    for j in 1..path.len() {
        s[j] = s[j - 1] + span_m(path[j - 1].0, path[j].0);
    }
    s
}

/// The least free width across `path`'s walking frames (from frame `turn`), the walk starting at frame `s`, m: at each,
/// how far one can go from her position square to her heading on either side, together, before a wall or the furniture
/// (`Stage::free`), the walker's footprint (`scene.walker_at`) or a still person's keypoints (`body_rect`) [D: a 0.01 m
/// step, out to 3 m] (Amendment 2, A2.1.10).
fn free_width_m(scene: &Scene, path: &[([f32; 2], f32)], turn: usize, s: usize) -> f32 {
    let blocked = |q: [f32; 2], i: usize| {
        !scene.stage.free(q, 0.0)
            || vigil_world::footprint::aid_rect(scene.walker_at(i)).disc_gap(q, 0.0) < 0.0
            || scene.still.iter().any(|lane| lane.get(i).and_then(|o| o.as_ref()).is_some_and(|o| body_rect(o).disc_gap(q, 0.0) < 0.0))
    };
    (turn..path.len())
        .map(|j| {
            let (q, yaw) = path[j];
            let reach = |side: f32| {
                let (nx, ny) = (-yaw.sin() * side, yaw.cos() * side);
                (1..=300).map(|k| k as f32 * 0.01).find(|&d| blocked([q[0] + nx * d, q[1] + ny * d], s + j)).unwrap_or(3.0)
            };
            reach(1.0) + reach(-1.0)
        })
        .fold(f32::INFINITY, f32::min)
}

/// What a walk is routed among: the room, the frame times, the people who are not walking (by frame, as rendered)
/// and the walker's pose by frame (its last after the end).
struct Scene<'a> {
    stage: &'a Stage,
    layout: &'a Layout,
    times: &'a [f32],
    still: Vec<&'a [Option<PersonFrame>]>,
    walker: &'a [vigil_nav::Pose2],
}

impl Scene<'_> {
    fn walker_at(&self, i: usize) -> vigil_nav::Pose2 {
        self.walker[i.min(self.walker.len() - 1)]
    }
}

/// A routed walk: its first frame, its frames' positions and headings (each mover's off them by its offset), the
/// first `turn` of them turning in place at its start (standing, the walker not yet taken), and its waypoints.
struct Routed {
    start: usize,
    turn: usize,
    path: Vec<([f32; 2], f32)>,
    waypoints: usize,
}

/// Whether `movers`, turning in place on the first `turn` frames of `path` and walking the rest from frame `s`, then
/// holding their `then` frames, keep Amendment 2's A2.1.1 and A2.1.9 on every frame, as rendered (each tracked on
/// from their lane): every keypoint `WALKER_MARGIN_M` out of the walker's footprint unless they carry it
/// (`keypoints_clear_of_walker`; one turning in place has not taken it yet), and `BODY_CLEAR_M` from each other and
/// from everyone in `scene.still` (`bodies_clear_m`).
#[cfg(test)]
fn walk_ok(scene: &Scene, movers: &[Mover], path: &[([f32; 2], f32)], turn: usize, s: usize) -> bool {
    walk_check(scene, movers, path, turn, s).is_ok()
}

/// Who a frame's person is, in a miss's name: "her" or "the carer", and their true state.
fn who(p: &PersonFrame) -> String {
    format!("{} {:?}", if p.role == Role::Resident { "her" } else { "the carer" }, p.truth_state)
}

/// `walk_ok`, with where the walk first breaks a rule: its frame (counted from its first; its last walking frame
/// `path.len() - 1`, then its `then` frames) and what breaks.
fn walk_check(scene: &Scene, movers: &[Mover], path: &[([f32; 2], f32)], turn: usize, s: usize) -> Result<(), (usize, String)> {
    let n = path.len();
    if s + n + ROUTE_AFTER_FRAMES > scene.times.len() {
        return Err((0, "longer than the visit's frames".into()));
    }
    let mut lanes: Vec<Lane> = movers
        .iter()
        .map(|m| {
            m.lane.clone().unwrap_or_else(|| {
                let mut l = Lane::new(scene.layout);
                if s > 0 {
                    l.step(scene.times[s - 1], None, scene.walker_at(s - 1));
                }
                l
            })
        })
        .collect();
    let on: Vec<Vec<([f32; 2], f32)>> = movers.iter().map(|m| m.frames_on(path)).collect();
    let carrier = movers.iter().position(|m| m.carries);
    for j in 0..n + ROUTE_AFTER_FRAMES {
        let i = s + j;
        let turning = j < turn;
        let w = carrier.filter(|_| !turning).map_or_else(|| scene.walker_at(i), |c| carried(on[c][j.min(n - 1)].0, on[c][j.min(n - 1)].1));
        let mut posed: Vec<PersonFrame> = Vec::new();
        for ((m, lane), on) in movers.iter().zip(lanes.iter_mut()).zip(&on) {
            let (at, yaw) = on[j.min(n - 1)];
            let frame = if turning { Some((m.standing)(at, yaw)) } else if j < n { Some((m.frame)(at, yaw)) } else { m.then.clone() };
            let Some(frame) = frame else { continue };
            let Some(p) = lane.step(scene.times[i], Some(&frame), w) else { return Err((j, "no pose".into())) };
            if (turning || !m.carries) && !keypoints_clear_of_walker(&p, w) {
                return Err((j, format!("{} in the walker", who(&p))));
            }
            posed.push(p);
        }
        if posed.is_empty() {
            break;
        }
        for (a, k) in posed.iter().enumerate() {
            if posed[a + 1..].iter().any(|b| bodies_clear_m(k, b) < BODY_CLEAR_M) {
                return Err((j, "the two walking cross".into()));
            }
            if let Some(o) = scene.still.iter().find_map(|lane| lane.get(i).and_then(|o| o.as_ref()).filter(|o| bodies_clear_m(k, o) < BODY_CLEAR_M)) {
                return Err((j, format!("{} crosses {}", who(k), who(o))));
            }
        }
    }
    Ok(())
}

/// A still body's keypoints on the floor plan as a rectangle along its heading.
fn body_rect(p: &PersonFrame) -> vigil_nav::shape::Rect {
    let (s, c) = p.yaw_rad.sin_cos();
    let (mut u0, mut u1, mut v0, mut v1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for k in joints(p) {
        let (dx, dy) = (k[0] as f32 - p.position[0], k[1] as f32 - p.position[1]);
        let (u, v) = (dx * c + dy * s, -dx * s + dy * c);
        (u0, u1, v0, v1) = (u0.min(u), u1.max(u), v0.min(v), v1.max(v));
    }
    let (cu, cv) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
    vigil_nav::shape::Rect { c: [p.position[0] + cu * c - cv * s, p.position[1] + cu * s + cv * c], yaw: p.yaw_rad, half: [(u1 - u0) / 2.0, (v1 - v0) / 2.0] }
}

/// Waypoints round the rectangle `r`: on each of `ROUTE_RINGS_M`, the corners and side midpoints of `r` grown by
/// the ring, on clear floor (`Stage::free`, `WAYPOINT_FREE_M`).
fn ring_points(stage: &Stage, r: &vigil_nav::shape::Rect) -> Vec<[f32; 2]> {
    let (s, c) = r.yaw.sin_cos();
    let mut out = Vec::new();
    for g in ROUTE_RINGS_M {
        let (hx, hy) = (r.half[0] + g, r.half[1] + g);
        for (u, v) in [(hx, hy), (hx, -hy), (-hx, hy), (-hx, -hy), (hx, 0.0), (-hx, 0.0), (0.0, hy), (0.0, -hy)] {
            let q = [r.c[0] + u * c - v * s, r.c[1] + u * s + v * c];
            if stage.free(q, WAYPOINT_FREE_M) {
                out.push(q);
            }
        }
    }
    out
}

/// Whether every mover's line along `points` (off it by their offset), sampled each 0.1 m, keeps `ROUTE_FREE_M`
/// from walls and furniture (`Stage::free`), except within `ROUTE_END_M` of its own ends.
fn route_free(stage: &Stage, points: &[[f32; 2]], movers: &[Mover]) -> bool {
    let (from, to) = (points[0], points[points.len() - 1]);
    points.windows(2).all(|w| {
        let n = (span_m(w[0], w[1]) / 0.1).ceil().max(1.0) as usize;
        (0..=n).all(|k| {
            let u = k as f32 / n as f32;
            let q = [w[0][0] + (w[1][0] - w[0][0]) * u, w[0][1] + (w[1][1] - w[0][1]) * u];
            span_m(q, from) < ROUTE_END_M || span_m(q, to) < ROUTE_END_M || movers.iter().all(|m| stage.free([q[0] + m.offset[0], q[1] + m.offset[1]], ROUTE_FREE_M))
        })
    })
}

/// Whether each mover walking with her off her own line, beside her (`Mover::offset`) or behind her (`Mover::lag`),
/// keeps clear of walls and furniture (`Stage::free`; Amendment 2, A2.1.6 and A2.1.10):
/// - where it waits, at the walk's start while she turns and at its end, by `KNEEL_FREE_M` (as the kneel point and
///   `watch_spot`): those places are not drawn by their own rules but follow from hers, so `ROUTE_END_M` does not
///   spare them;
/// - a follower, on every frame of `path` (`follow_path`), by `ROUTE_FREE_M`, except where it walks her own line
///   within `ROUTE_END_M` of the walk's ends (as she does, `route_free`); behind her start it is off her line.
fn companions_free(stage: &Stage, movers: &[Mover], path: &[([f32; 2], f32)], from: [f32; 2], to: [f32; 2]) -> bool {
    let s = arc_m(path);
    movers.iter().filter(|m| m.lag.is_some() || m.offset != [0.0; 2]).all(|m| {
        let on = m.frames_on(path);
        let waits = [on[0].0, on[on.len() - 1].0].iter().all(|&q| stage.free(q, KNEEL_FREE_M));
        let near_end = |q: [f32; 2]| span_m(q, from) < ROUTE_END_M || span_m(q, to) < ROUTE_END_M;
        waits && m.lag.is_none_or(|lag| on.iter().zip(&s).all(|(&(q, _), &sj)| (sj > lag && near_end(q)) || stage.free(q, ROUTE_FREE_M)))
    })
}

/// A walk from `from` to `to` at `speed` m/s by `movers` (one, or her and the carer beside her), its first frame
/// `start(n)` for a walk of n frames (None: it cannot start then), routed (Amendment 2, A2.1.9): the straight line
/// if it keeps the rules as rendered (`walk_ok`) and clear of walls and furniture (`route_free`; one walking with her
/// and where they wait, `companions_free`), else the shortest that does through one or two waypoints round the walker
/// (unless carried) and round the people not walking, on `ROUTE_RINGS_M` (`ring_points`), or along a grid route
/// round them and the furniture (`grid_lines`), trying up to `ROUTE_TRIES` as rendered, shortest first. If none does, why its straight line fails. (The other lines are only
/// drawn up once the straight line fails; it is the shortest, so the order is the same.)
fn route(scene: &Scene, movers: &[Mover], from: [f32; 2], to: [f32; 2], speed: f32, start: &dyn Fn(usize) -> Option<usize>) -> Result<Routed, String> {
    route_with(scene, movers, from, to, speed, start, &|m, l| route_path(m, l, speed))
}

/// The frames of a walk along a line by its movers, with how many of them turn in place first: `route_path`, or
/// for a moved walk carrying the walker the World's walk (`moved::walked_path`).
type PathOf<'p> = &'p dyn Fn(&[Mover], &[[f32; 2]]) -> Option<(Vec<([f32; 2], f32)>, usize)>;

/// `route`, each line's frames from `path_of`.
fn route_with(scene: &Scene, movers: &[Mover], from: [f32; 2], to: [f32; 2], speed: f32, start: &dyn Fn(usize) -> Option<usize>, path_of: PathOf) -> Result<Routed, String> {
    let others = || route_lines(scene, movers, from, to, speed, start).into_iter().filter(|l| l.len() > 2);
    let lines = std::iter::once(vec![from, to]).chain(std::iter::once(()).flat_map(|()| others()));
    let mut tried = 0;
    let mut straight = "the straight line in a wall or the furniture".to_string();
    for (c, l) in lines.enumerate() {
        if tried >= ROUTE_TRIES {
            break;
        }
        if !route_free(scene.stage, &l, movers) {
            continue;
        }
        let Some((path, turn)) = path_of(movers, &l) else { continue };
        if !companions_free(scene.stage, movers, &path, from, to) {
            continue;
        }
        let Some(s) = start(path.len()) else {
            if c == 0 {
                straight = "the straight line cannot start in time".into();
            }
            continue;
        };
        tried += 1;
        match walk_check(scene, movers, &path, turn, s) {
            Ok(()) => return Ok(Routed { start: s, turn, path, waypoints: l.len() - 2 }),
            Err((j, what)) if c == 0 => straight = format!("{} {what}", if j + 1 >= path.len() { "at its end:" } else { "on the way:" }),
            Err(_) => {}
        }
    }
    Err(straight)
}

/// The frames of a walk along `l` at `speed`: its movers first turn in place to the heading of the first step (each
/// from their own rendered yaw, `turn_frames`; the slowest sets the frames; a first waypoint within a step puts that
/// step on the next segment), then walk (`along`). With how many frames turn.
fn route_path(movers: &[Mover], l: &[[f32; 2]], speed: f32) -> Option<(Vec<([f32; 2], f32)>, usize)> {
    let steps = along(l, speed);
    let heading = steps.first()?.1;
    let turn = movers.iter().map(|m| turn_frames(m.lane.as_ref().and_then(|x| x.yaw), heading)).max().unwrap_or(0);
    let mut path = vec![(l[0], heading); turn];
    path.extend(steps);
    Some((path, turn))
}

/// `route`'s lines, shortest first: the straight line, then through one waypoint and through two (`ring_points`
/// round the walker, unless carried, and round the people not walking, at the walk's start and end, each once) and
/// the grid lines (`grid_lines`, at the same frames).
fn route_lines(scene: &Scene, movers: &[Mover], from: [f32; 2], to: [f32; 2], speed: f32, start: &dyn Fn(usize) -> Option<usize>) -> Vec<Vec<[f32; 2]>> {
    let n0 = along(&[from, to], speed).len();
    let s0 = start(n0).unwrap_or(0);
    let mut points: Vec<[f32; 2]> = Vec::new();
    for i in [s0, s0 + n0] {
        if !movers.iter().any(|m| m.carries) {
            points.extend(ring_points(scene.stage, &vigil_world::footprint::aid_rect(scene.walker_at(i))));
        }
        for lane in &scene.still {
            if let Some(Some(o)) = lane.get(i) {
                points.extend(ring_points(scene.stage, &body_rect(o)));
            }
        }
    }
    // Each waypoint once: the rings at the window's start and end coincide where nothing moves.
    let points = points.into_iter().fold(Vec::<[f32; 2]>::new(), |mut kept, q| {
        if kept.iter().all(|&k| span_m(k, q) >= WAYPOINT_SAME_M) {
            kept.push(q);
        }
        kept
    });
    let mut lines: Vec<Vec<[f32; 2]>> = vec![vec![from, to]];
    lines.extend(points.iter().map(|&w| vec![from, w, to]));
    for (i, &a) in points.iter().enumerate() {
        lines.extend(points.iter().enumerate().filter(|&(j, _)| j != i).map(|(_, &b)| vec![from, a, b, to]));
    }
    lines.extend(grid_lines(scene, movers, from, to, [s0, s0 + n0]));
    let length = |l: &[[f32; 2]]| l.windows(2).map(|w| span_m(w[0], w[1])).sum::<f32>();
    lines.sort_by(|a, b| length(a).total_cmp(&length(b)));
    lines
}

/// `route`'s grid lines, one for each of `ROUTE_CLEARANCES_M` that has one: the shortest line on a `ROUTE_GRID_M`
/// grid over the room (vigil-nav `plan`, string-pulled by `smooth`) on which every mover (off it by their offset)
/// keeps `ROUTE_FREE_M` and a cell from walls and furniture (`Stage::free`) except within `ROUTE_END_M` of its own
/// ends, and the clearance out of the walker's footprint (unless carried) and out of the rectangles of the people not
/// walking (`body_rect`), each at the frames `at`. Where an end is not clear, the line runs from it to the nearest
/// clear cell. Lines with no waypoint (the straight line, already `route`'s first) are left out.
fn grid_lines(scene: &Scene, movers: &[Mover], from: [f32; 2], to: [f32; 2], at: [usize; 2]) -> Vec<Vec<[f32; 2]>> {
    let stage = scene.stage;
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in &stage.room {
        (lo, hi) = ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]);
    }
    let mut floor = vigil_nav::Grid::new(lo, hi, ROUTE_GRID_M);
    for y in 0..floor.h {
        for x in 0..floor.w {
            let c = floor.centre_of((x, y));
            let end = span_m(c, from) < ROUTE_END_M || span_m(c, to) < ROUTE_END_M;
            if !end && !movers.iter().all(|m| stage.free([c[0] + m.offset[0], c[1] + m.offset[1]], ROUTE_FREE_M + ROUTE_GRID_M)) {
                floor.set((x, y), true);
            }
        }
    }
    let mut rects = Vec::new();
    for i in at {
        if !movers.iter().any(|m| m.carries) {
            rects.push(vigil_world::footprint::aid_rect(scene.walker_at(i)));
        }
        rects.extend(scene.still.iter().filter_map(|lane| lane.get(i).and_then(|o| o.as_ref())).map(body_rect));
    }
    let mut lines = Vec::new();
    for g in ROUTE_CLEARANCES_M {
        let mut map = floor.clone();
        for r in &rects {
            for m in movers {
                map.fill_box([r.c[0] - m.offset[0], r.c[1] - m.offset[1]], [2.0 * (r.half[0] + g), 2.0 * (r.half[1] + g)], r.yaw);
            }
        }
        let Some(raw) = map.nearest_free(from).zip(map.nearest_free(to)).and_then(|(a, b)| vigil_nav::plan(&map, a, b)) else { continue };
        let mut l = vec![from];
        l.extend(vigil_nav::smooth(&map, &raw).into_iter().filter(|&q| span_m(q, from) >= WAYPOINT_SAME_M && span_m(q, to) >= WAYPOINT_SAME_M));
        l.push(to);
        if l.len() > 2 {
            lines.push(l);
        }
    }
    lines
}

/// The frames a G visit is built of, by frame: her, her true posture, the carer (None while out) and the walker's
/// pose; the frames of each walk and how many went round something through a waypoint.
#[derive(Default)]
struct GVisit {
    her: Vec<PersonFrame>,
    truth: Vec<PerceivedPosture>,
    carer: Vec<Option<PersonFrame>>,
    walker: Vec<vigil_nav::Pose2>,
    /// Each walk's frames and who walks it.
    walks: Vec<(std::ops::Range<usize>, &'static [Role])>,
    routed: usize,
    /// Walks on which the carer followed her single file (`FOLLOW_LAG_M`; Amendment 2, A2.1.10).
    followed: usize,
}

impl GVisit {
    fn len(&self) -> usize {
        self.her.len()
    }

    /// The walker's pose on the last frame.
    fn walker_now(&self) -> vigil_nav::Pose2 {
        self.walker[self.walker.len() - 1]
    }

    /// Her in `p` (true posture `posture`) for `n` frames, with `carer`, the walker at `w`.
    fn hold(&mut self, p: &PersonFrame, posture: PerceivedPosture, n: usize, carer: Option<&PersonFrame>, w: vigil_nav::Pose2) {
        for _ in 0..n {
            self.her.push(p.clone());
            self.truth.push(posture);
            self.carer.push(carer.cloned());
            self.walker.push(w);
        }
    }

    /// The carer in `c` on frames `range` (already built).
    fn set_carer(&mut self, range: std::ops::Range<usize>, c: &PersonFrame) {
        for f in &mut self.carer[range] {
            *f = Some(c.clone());
        }
    }

    /// The first `n` frames only.
    fn truncate(&mut self, n: usize) {
        self.her.truncate(n);
        self.truth.truncate(n);
        self.carer.truncate(n);
        self.walker.truncate(n);
    }

    fn note_walk(&mut self, r: &Routed, who: &'static [Role]) {
        self.walks.push((r.start..r.start + r.path.len(), who));
        self.routed += usize::from(r.waypoints > 0);
    }

    /// Her walk `r` (frames `walking`), added at the end; the walker carried (`carried`) or left at `w`.
    fn walk_her(&mut self, r: &Routed, her: Gait, carries: bool, w: vigil_nav::Pose2) {
        for (j, &(q, yaw)) in r.path.iter().enumerate() {
            if j < r.turn {
                self.hold(&(her.1)(q, yaw), PerceivedPosture::Standing, 1, None, w);
            } else {
                self.hold(&(her.0)(q, yaw), PerceivedPosture::Walking, 1, None, if carries { carried(q, yaw) } else { w });
            }
        }
        self.note_walk(r, &[Role::Resident]);
    }

    /// Her walk `r` with the carer `side` off it, added at the end, the walker at `w`.
    fn walk_pair(&mut self, r: &Routed, her: Gait, carer: Gait, carer_on: &[([f32; 2], f32)], w: vigil_nav::Pose2) {
        for (j, (&(q, yaw), &(at, at_yaw))) in r.path.iter().zip(carer_on).enumerate() {
            if j < r.turn {
                self.hold(&(her.1)(q, yaw), PerceivedPosture::Standing, 1, Some(&(carer.1)(at, at_yaw)), w);
            } else {
                self.hold(&(her.0)(q, yaw), PerceivedPosture::Walking, 1, Some(&(carer.0)(at, at_yaw)), w);
            }
        }
        self.note_walk(r, &[Role::Resident, Role::Staff]);
    }

    /// The carer's walk `r` on frames already built.
    fn walk_carer(&mut self, r: &Routed, carer: Gait) {
        for (j, &(q, yaw)) in r.path.iter().enumerate() {
            self.carer[r.start + j] = Some(if j < r.turn { (carer.1)(q, yaw) } else { (carer.0)(q, yaw) });
        }
        self.note_walk(r, &[Role::Staff]);
    }

    /// A lane (her or the carer's) tracked over the first `n` frames.
    fn lane_after(&self, layout: &Layout, times: &[f32], carer: bool, n: usize) -> Lane {
        let mut l = Lane::new(layout);
        for i in 0..n {
            l.step(times[i], if carer { self.carer[i].as_ref() } else { Some(&self.her[i]) }, self.walker[i]);
        }
        l
    }

    /// Her lane as rendered, every frame.
    fn her_tracked(&self, layout: &Layout, times: &[f32]) -> Vec<Option<PersonFrame>> {
        let mut l = Lane::new(layout);
        (0..self.len()).map(|i| l.step(times[i], Some(&self.her[i]), self.walker[i])).collect()
    }
}

/// Why one draw of a G visit was given up before its final check.
enum Miss {
    NoRoute(&'static str, String),
    NoWatch,
}

/// One G-F draw: her places in bed and on its edge, whether she walks with the walker, the place of the fall and its
/// figures (`fall_place`), the walker's rest.
struct FallDraw {
    lying: PersonFrame,
    edge: PersonFrame,
    with_aid: bool,
    p: [f32; 2],
    yaw: f32,
    floor: PerceivedPosture,
    down: PersonFrame,
    kneeler: PersonFrame,
    sit: PersonFrame,
    up: PersonFrame,
    helper: PersonFrame,
    rest: Option<vigil_nav::Pose2>,
}

/// A G-F draw's frames before its final check: the fall, the kneel, and the end of her standing after it.
struct FallFrames {
    v: GVisit,
    fall: usize,
    kneel: usize,
    stood: usize,
}

/// The frames of G-F draw `d` (the plan's P.1, its script's steps 1-8, as Amendment 2 builds them), every walk
/// routed (`route`).
fn fall_frames(stage: &Stage, layout: &Layout, times: &[f32], rid: &str, script: &CarerFall, d: &FallDraw) -> Result<FallFrames, Miss> {
    use PerceivedPosture as P;
    let start = stage.places.standing_at_bed;
    let parked = g_parked(stage);
    let kp = d.kneeler.position;
    let staff = |posture: P, pos: [f32; 2], yaw: f32| person_frame("staff-1", Role::Staff, posture, At { pos, yaw, support: 0.0 }, 0.0, false);
    let carer_walking = |pos: [f32; 2], yaw: f32| staff(P::Walking, pos, yaw);
    let carer_standing = |pos: [f32; 2], yaw: f32| staff(P::Standing, pos, yaw);
    let her_standing = |pos: [f32; 2], yaw: f32| person_frame(rid, Role::Resident, P::Standing, At { pos, yaw, support: 0.0 }, 0.0, false);
    let mut v = GVisit::default();
    // On the bed edge 3 s, standing beside the bed 2 s.
    let stand = person_frame(rid, Role::Resident, P::Standing, At { pos: start, yaw: d.edge.yaw_rad, support: 0.0 }, 0.0, false);
    v.hold(&d.edge, P::SittingOnBedEdge, frames_in(3.0), None, parked);
    v.hold(&stand, P::Standing, frames_in(2.0), None, parked);
    // Her walk to p, with the walker or past it.
    let walking = |pos: [f32; 2], yaw: f32| person_frame(rid, Role::Resident, P::Walking, At { pos, yaw, support: 0.0 }, 0.0, d.with_aid);
    let there = person_frame(rid, Role::Resident, P::Standing, At { pos: d.p, yaw: d.yaw, support: 0.0 }, 0.0, false);
    let a = v.len();
    let her_walk = Mover { frame: &walking, standing: &her_standing, lane: Some(v.lane_after(layout, times, false, a)), carries: d.with_aid, offset: [0.0; 2], lag: None, then: Some(there.clone()) };
    let scene = Scene { stage, layout, times, still: vec![], walker: &v.walker };
    let r = route(&scene, &[her_walk], start, d.p, WALK_M_S, &|_| Some(a)).map_err(|why| Miss::NoRoute("her walk to p", why))?;
    v.walk_her(&r, (&walking, &her_standing), d.with_aid, parked);
    let held = v.walker_now();
    let at_rest = d.rest.unwrap_or(held);
    let delay = frames_in(script.timing.kneel_after_s());
    let standing_by = staff(P::Standing, kp, facing(kp, d.p));
    let fall;
    let kneel;
    if matches!(script.timing, CarerTiming::Present(_)) {
        // She stands at p while the carer walks in and stands by her `PRESENT_BEFORE_S`.
        let arrived = v.len();
        v.hold(&there, P::Standing, HOLD_MAX_FRAMES, None, held);
        let her_t = v.her_tracked(layout, times);
        let scene = Scene { stage, layout, times, still: vec![&her_t], walker: &v.walker };
        let walk_in = Mover { frame: &carer_walking, standing: &carer_standing, lane: Some(v.lane_after(layout, times, true, arrived)), carries: false, offset: [0.0; 2], lag: None, then: Some(standing_by.clone()) };
        let r = route(&scene, &[walk_in], STAFF_ENTRY, kp, CARER_M_S, &|_| Some(arrived)).map_err(|why| Miss::NoRoute("the carer's walk in", why))?;
        let by = arrived + r.path.len();
        v.truncate(by + frames_in(PRESENT_BEFORE_S));
        v.walk_carer(&r, (&carer_walking, &carer_standing));
        v.set_carer(by..v.len(), &standing_by);
        fall = v.len();
        kneel = fall + delay;
        v.hold(&d.down, d.floor, delay + frames_in(KNEEL_S), None, at_rest);
        v.set_carer(fall..kneel, &standing_by);
    } else {
        // She stands at p 2 s and falls; the carer walks in to kneel on arrival.
        v.hold(&there, P::Standing, frames_in(2.0), None, held);
        fall = v.len();
        kneel = fall + delay;
        v.hold(&d.down, d.floor, delay + frames_in(KNEEL_S), None, at_rest);
        carer_arrives_to_kneel(stage, layout, times, &mut v, &d.kneeler, kneel)?;
    }
    let stood = help_up(&mut v, d, kneel, at_rest);
    // They walk back to the bed, the carer beside her, the walker left where it is. Where the two cannot walk side by
    // side (no route for them so, and the route she walks has less free width than `ABREAST_WIDTH_M`), the carer
    // follows her single file, `FOLLOW_LAG_M` behind (A2.1.10). Either way the carer waits, at the walk's start and
    // end, on clear floor (`companions_free`; A2.1.6); if no route keeps that, the draw is drawn again whole.
    let back = facing(d.p, start);
    let side = [-back.sin() * 0.5, back.cos() * 0.5];
    let her_back = |pos: [f32; 2], yaw: f32| person_frame(rid, Role::Resident, P::Walking, At { pos, yaw, support: 0.0 }, 0.0, false);
    let walk_back = |offset: [f32; 2], lag: Option<f32>| {
        [
            Mover { frame: &her_back, standing: &her_standing, lane: Some(v.lane_after(layout, times, false, stood)), carries: false, offset: [0.0; 2], lag: None, then: Some(d.edge.clone()) },
            Mover { frame: &carer_walking, standing: &carer_standing, lane: Some(v.lane_after(layout, times, true, stood)), carries: false, offset, lag, then: None },
        ]
    };
    let scene = Scene { stage, layout, times, still: vec![], walker: &v.walker };
    let abreast = walk_back(side, None);
    let (r, pair, single) = match route(&scene, &abreast, d.p, start, WALK_M_S * 0.7, &|_| Some(stood)) {
        Ok(r) => (r, abreast, false),
        Err(why) => {
            let single = walk_back([0.0; 2], Some(FOLLOW_LAG_M));
            match route(&scene, &single, d.p, start, WALK_M_S * 0.7, &|_| Some(stood)) {
                Ok(r) if free_width_m(&scene, &r.path, r.turn, r.start) < ABREAST_WIDTH_M => (r, single, true),
                _ => return Err(Miss::NoRoute("the walk back to bed", why)),
            }
        }
    };
    let carer_on = pair[1].frames_on(&r.path);
    v.followed += usize::from(single);
    v.walk_pair(&r, (&her_back, &her_standing), (&carer_walking, &carer_standing), &carer_on, at_rest);
    // The carer steps from beside or behind her to their place by the bed while she sits on its edge.
    let by_bed = watch_spot(stage, at_rest, d.edge.position).ok_or(Miss::NoWatch)?;
    let watcher = staff(P::Standing, by_bed, facing(by_bed, d.edge.position));
    let beside = carer_on[carer_on.len() - 1].0;
    let b0 = v.len();
    v.hold(&d.edge, P::SittingOnBedEdge, HOLD_MAX_FRAMES, None, at_rest);
    let her_t = v.her_tracked(layout, times);
    let scene = Scene { stage, layout, times, still: vec![&her_t], walker: &v.walker };
    let step = Mover { frame: &carer_walking, standing: &carer_standing, lane: Some(v.lane_after(layout, times, true, b0)), carries: false, offset: [0.0; 2], lag: None, then: Some(watcher.clone()) };
    let r = route(&scene, &[step], beside, by_bed, CARER_M_S, &|_| Some(b0)).map_err(|why| Miss::NoRoute("the carer's step to the bed", why))?;
    v.truncate(b0 + r.path.len());
    v.walk_carer(&r, (&carer_walking, &carer_standing));
    v.hold(&d.edge, P::SittingOnBedEdge, frames_in(4.0), Some(&watcher), at_rest);
    v.hold(&d.lying, P::LyingInBed, frames_in(4.0), Some(&watcher), at_rest);
    // The carer leaves; 3 s follow alone.
    let o0 = v.len();
    v.hold(&d.lying, P::LyingInBed, HOLD_MAX_FRAMES, None, at_rest);
    let her_t = v.her_tracked(layout, times);
    let scene = Scene { stage, layout, times, still: vec![&her_t], walker: &v.walker };
    let out = Mover { frame: &carer_walking, standing: &carer_standing, lane: Some(v.lane_after(layout, times, true, o0)), carries: false, offset: [0.0; 2], lag: None, then: None };
    let r = route(&scene, &[out], by_bed, STAFF_ENTRY, CARER_M_S, &|_| Some(o0)).map_err(|why| Miss::NoRoute("the carer's walk out", why))?;
    v.truncate(o0 + r.path.len());
    v.walk_carer(&r, (&carer_walking, &carer_standing));
    v.hold(&d.lying, P::LyingInBed, frames_in(3.0), None, at_rest);
    Ok(FallFrames { v, fall, kneel, stood })
}

/// G-F's help up after the kneel on frame `kneel`: the carer kneels `KNEEL_S`; she sits up 3 s with the carer
/// kneeling; the carer stands 1 s while she sits; she stands 2 s; the walker at `at_rest`. The frame after, where
/// she has stood.
fn help_up(v: &mut GVisit, d: &FallDraw, kneel: usize, at_rest: vigil_nav::Pose2) -> usize {
    use PerceivedPosture as P;
    v.set_carer(kneel..kneel + frames_in(KNEEL_S), &d.kneeler);
    v.hold(&d.sit, P::SittingOnFloor, frames_in(3.0), Some(&d.kneeler), at_rest);
    v.hold(&d.sit, P::SittingOnFloor, frames_in(1.0), Some(&d.helper), at_rest);
    v.hold(&d.up, P::Standing, frames_in(2.0), Some(&d.helper), at_rest);
    v.len()
}

/// A G-F carer who arrives: they walk in from `STAFF_ENTRY` to `kneeler` (their kneel), routed round her as tracked
/// and the walker (`route`), timed to reach it on frame `kneel` of `v`'s frames already built.
fn carer_arrives_to_kneel(stage: &Stage, layout: &Layout, times: &[f32], v: &mut GVisit, kneeler: &PersonFrame, kneel: usize) -> Result<(), Miss> {
    let staff = |posture: PerceivedPosture, pos: [f32; 2], yaw: f32| person_frame("staff-1", Role::Staff, posture, At { pos, yaw, support: 0.0 }, 0.0, false);
    let carer_walking = |pos: [f32; 2], yaw: f32| staff(PerceivedPosture::Walking, pos, yaw);
    let carer_standing = |pos: [f32; 2], yaw: f32| staff(PerceivedPosture::Standing, pos, yaw);
    let her_t = v.her_tracked(layout, times);
    let scene = Scene { stage, layout, times, still: vec![&her_t], walker: &v.walker };
    let walk_in = Mover { frame: &carer_walking, standing: &carer_standing, lane: None, carries: false, offset: [0.0; 2], lag: None, then: Some(kneeler.clone()) };
    let r = route(&scene, &[walk_in], STAFF_ENTRY, kneeler.position, CARER_M_S, &|n| kneel.checked_sub(n).filter(|&s| s > 0)).map_err(|why| Miss::NoRoute("the carer's walk in", why))?;
    v.walk_carer(&r, (&carer_walking, &carer_standing));
    Ok(())
}

/// `v`'s frames (`Builder::push`), the walker in each.
fn built<'a>(stage: &'a Stage, resident: &str, v: &GVisit) -> Builder<'a> {
    let mut b = Builder::new(stage, resident);
    for i in 0..v.len() {
        let w = v.walker[i];
        b.walker.position = [w.x, w.y];
        b.walker.yaw_rad = w.yaw;
        let mut people = vec![v.her[i].clone()];
        people.extend(v.carer[i].clone());
        b.push(people, Some(v.truth[i]));
    }
    b
}

/// A final check's finding counted as a miss: on a walk's frames (`on_walks`; the bodies crossing, or one who walks
/// it in the walker, which the walk's own check, `walk_check`, would have routed round), else by what and where (one
/// who does not walk, in the walker while another walks, counts as held).
fn count_contact(misses: &mut Misses, v: &GVisit, i: usize, c: Contact, kneel: usize, end: usize) {
    let walking = |role: Option<Role>| v.walks.iter().any(|(r, who)| r.contains(&i) && role.is_none_or(|x| who.contains(&x)));
    if walking(match c {
        Contact::Bodies(_) => None,
        Contact::Walker(role) => Some(role),
    }) {
        misses.on_walks += 1;
    } else if let Contact::Bodies(_) = c {
        misses.crossed[if i < kneel { 0 } else if i < end { 1 } else { 2 }] += 1;
    } else {
        let p = if matches!(c, Contact::Walker(Role::Resident)) { Some(&v.her[i]) } else { v.carer[i].as_ref() };
        *misses.walker.entry(p.map_or_else(|| "nobody".to_string(), who)).or_default() += 1;
    }
}

/// A G-F visit (the plan's P.1, its script's steps 1-8, as Amendment 2 builds them), resident `resident` on `stage`
/// with `layout`:
/// - on the bed edge 3 s (the bed rule's identity), standing beside the bed 2 s;
/// - she walks to p (with the walker on half the draws, as the fall kind draws it) and stands there: 2 s, or for
///   a present carer (`CarerTiming::Present`) while the carer walks in from `STAFF_ENTRY` to the kneel point and
///   then `PRESENT_BEFORE_S` more, the carer standing there facing her;
/// - she falls at p (`fall_place`); the walker comes to rest clear of the people by it (`walker_rest`); an arriving
///   carer (`CarerTiming::Arrives`) walks in to arrive as they kneel; the carer kneels (`kneel_turned`) the timing's
///   seconds after the fall;
/// - the carer kneels `KNEEL_S`; she sits up (SittingOnFloor, her back to the carer) 3 s with the carer kneeling;
///   the carer stands 1 s while she sits; she stands 2 s with the carer beside her (the first frame: her true
///   rise);
/// - they walk back to the bed, the carer beside her, or following her single file where the two cannot walk side
///   by side (A2.1.10); she sits on the edge while the carer steps to their place by
///   the bed, clear of the walker (`watch_spot`); she sits 4 s and lies down 4 s with the carer standing there; the
///   carer leaves, and 3 s follow alone.
///
/// Every walk is routed (`route`): straight where that keeps A2.1.1 and A2.1.9 as rendered, else round the walker
/// and the other person through waypoints. A draw whose figure on the floor is not on clear floor (`floor_free`),
/// whose walker finds no rest, with no place by the bed, a walk with no route, or a frame that breaks A2.1.1 or
/// A2.1.9 as rendered (`first_contact`) is drawn again whole (her places in bed and on its edge, the walker, the
/// place of the fall and the kneel point), up to `DRAW_TRIES` times (Amendment 2, A2.1 and A2.2). Returned with how
/// it was built (`Draws`). Moved (`transitions`), its steps are joined as module `moved` joins them (`moved::fall_frames`):
/// her place on the bed edge is drawn until she stands up from it clear of the walker (`draw_edge`), and the fall's
/// place is drawn as the snapped script draws it (from the lab's place by the bed), though her walk there starts where she
/// stands.
pub fn fall_with_carer(stage: &Stage, layout: &Layout, resident: &str, id: String, rng: &mut ChaCha8Rng, script: &CarerFall, transitions: Transitions) -> Result<(Episode, Draws), String> {
    use PerceivedPosture as P;
    let rid = resident.to_string();
    let start = stage.places.standing_at_bed;
    let times = frame_times(VISIT_MAX_FRAMES);
    let mut misses = Misses::default();
    for draw in 1..=DRAW_TRIES {
        let lying = place(stage, rng, &rid, Role::Resident, P::LyingInBed, false).ok_or(format!("{id}: no place in bed"))?;
        let (edge, up) = match transitions {
            Transitions::Snapped => (place(stage, rng, &rid, Role::Resident, P::SittingOnBedEdge, false).ok_or(format!("{id}: no place on the bed edge"))?, None),
            Transitions::Moved => draw_edge(stage, rng, &rid, g_parked(stage)).map(|(e, u)| (e, Some(u))).ok_or(format!("{id}: no place on the bed edge to stand up from clear of the walker"))?,
        };
        let with_aid = rng.gen_bool(0.5);
        let Ok(CarerFallDraw { p, yaw, floor, down, kneeler }) = fall_place(stage, rng, &rid, start, &script.place) else {
            misses.no_point += 1;
            continue;
        };
        if !floor_free(stage, &down) {
            misses.not_free += 1;
            continue;
        }
        let kp = kneeler.position;
        let away = facing(kp, p);
        let sit = person_frame(&rid, Role::Resident, P::SittingOnFloor, At { pos: p, yaw: away, support: 0.0 }, 0.0, false);
        let up_there = person_frame(&rid, Role::Resident, P::Standing, At { pos: p, yaw: away, support: 0.0 }, 0.0, false);
        let helper = carer_at(P::Standing, kp, p);
        let rest = match with_aid.then(|| walker_rest(layout, &[down.clone(), sit.clone(), up_there.clone(), kneeler.clone(), helper.clone()], p, yaw)) {
            Some(None) => {
                misses.no_rest += 1;
                continue;
            }
            r => r.flatten(),
        };
        let d = FallDraw { lying, edge, with_aid, p, yaw, floor, down, kneeler, sit, up: up_there, helper, rest };
        let frames = match &up {
            None => fall_frames(stage, layout, &times, &rid, script, &d),
            Some(u) => moved::fall_frames(stage, layout, &times, &rid, script, &d, u),
        };
        let f = match frames {
            Ok(f) => f,
            Err(Miss::NoRoute(walk, why)) => {
                *misses.no_route.entry(format!("{walk} ({why})")).or_default() += 1;
                continue;
            }
            Err(Miss::NoWatch) => {
                misses.no_watch += 1;
                continue;
            }
        };
        let b = built(stage, resident, &f.v);
        if let Some((i, c)) = first_contact(layout, &b.frames) {
            count_contact(&mut misses, &f.v, i, c, f.kneel, f.stood);
            continue;
        }
        let fall_t = b.frames[f.fall].t;
        let draws = Draws { draws: draw, misses, walks: f.v.walks.len(), routed: f.v.routed, followed: f.v.followed };
        return Ok((finish(b, id, FALL_WITH_CARER, layout, rng, Some(fall_t)), draws));
    }
    Err(format!("{id}: no draw in {DRAW_TRIES} keeps Amendment 2's rules: {}", misses.line()))
}

/// The frames of a G-N draw, before its final check: the visit, the carer's kneel and exit.
struct KneelFrames {
    v: GVisit,
    kneel: usize,
    left: usize,
}

/// A G-N visit (the plan's P.1, as Amendment 2 builds it), `kind` `KNEEL_BY_CHAIR` or `KNEEL_BY_STANDING`, the
/// carer kneeling `d` from her pelvis, in front of her and to one side (`kneel_point` off her facing):
/// - on the bed edge 3 s, standing beside the bed 2 s;
/// - she walks to the armchair and sits (the chair kind's place), or walks to a `destination` (margin 0.6 m) and
///   stands; without the walker, which stays parked at the bedside (Amendment 2, A2.2: held in front of her or left
///   in front of the chair, it fills the place a carer kneels in);
/// - the carer walks in from `STAFF_ENTRY`, kneels `KNEEL_S` (`kneel_turned`), stands 1 s and walks out;
/// - she stays 4 s more seated, or 2 s standing; walks back; on the bed edge 4 s; lies down 4 s.
///
/// Every walk is routed (`route`). A draw with no kneel point, a walk with no route, or a frame that breaks A2.1.1
/// or A2.1.9 as rendered (`first_contact`) is drawn again whole (her places in bed, on its edge and while the carer
/// kneels, and the kneel point), up to `DRAW_TRIES` times (Amendment 2, A2.1). Returned with how it was built
/// (`Draws`). Moved (`transitions`), its steps are joined as module `moved` joins them (`moved::kneel_frames`): her
/// place on the bed edge is drawn until she stands up from it clear of the walker (`draw_edge`), and her walk out
/// starts where she stands (her place there drawn as the snapped script draws it).
pub fn kneel_beside(stage: &Stage, layout: &Layout, resident: &str, id: String, rng: &mut ChaCha8Rng, kind: &'static str, d: f32, transitions: Transitions) -> Result<(Episode, Draws), String> {
    use PerceivedPosture as P;
    let rid = resident.to_string();
    let start = stage.places.standing_at_bed;
    let parked = g_parked(stage);
    let times = frame_times(VISIT_MAX_FRAMES);
    let mut misses = Misses::default();
    for draw in 1..=DRAW_TRIES {
        let lying = place(stage, rng, &rid, Role::Resident, P::LyingInBed, false).ok_or(format!("{id}: no place in bed"))?;
        let (edge, stand) = match transitions {
            Transitions::Snapped => {
                let edge = place(stage, rng, &rid, Role::Resident, P::SittingOnBedEdge, false).ok_or(format!("{id}: no place on the bed edge"))?;
                let stand = person_frame(&rid, Role::Resident, P::Standing, At { pos: start, yaw: edge.yaw_rad, support: 0.0 }, 0.0, false);
                (edge, stand)
            }
            Transitions::Moved => draw_edge(stage, rng, &rid, parked).ok_or(format!("{id}: no place on the bed edge to stand up from clear of the walker"))?,
        };
        // Her figure while the carer kneels, the posture it holds, where her walk ends, and how long she stays.
        let (her, posture, to, stays_s) = match kind {
            KNEEL_BY_CHAIR => {
                let chair = place(stage, rng, &rid, Role::Resident, P::SittingInChair, false).ok_or(format!("{id}: the layout has no armchair"))?;
                let face = chair.yaw_rad;
                let front = [chair.position[0] + 0.55 * face.cos(), chair.position[1] + 0.55 * face.sin()];
                (chair, P::SittingInChair, front, 4.0)
            }
            KNEEL_BY_STANDING => {
                let p = destination(stage, rng, start, 0.6);
                let there = person_frame(&rid, Role::Resident, P::Standing, At { pos: p, yaw: facing(start, p), support: 0.0 }, 0.0, false);
                (there, P::Standing, p, 2.0)
            }
            k => return Err(format!("{id}: {k} is not a G-N kind")),
        };
        let Some(kneeler) = kneel_point(stage, rng, &her, kneel_axis(&her)?, d) else {
            misses.no_point += 1;
            continue;
        };
        let frames = match transitions {
            Transitions::Snapped => kneel_frames(stage, layout, &times, &rid, parked, [&edge, &stand, &lying], &her, posture, to, stays_s, &kneeler),
            Transitions::Moved => moved::kneel_frames(stage, layout, &times, &rid, parked, [&edge, &stand, &lying], &her, posture, stays_s, &kneeler),
        };
        let f = match frames {
            Ok(f) => f,
            Err(Miss::NoRoute(walk, why)) => {
                *misses.no_route.entry(format!("{walk} ({why})")).or_default() += 1;
                continue;
            }
            Err(Miss::NoWatch) => {
                misses.no_watch += 1;
                continue;
            }
        };
        let b = built(stage, resident, &f.v);
        if let Some((i, c)) = first_contact(layout, &b.frames) {
            count_contact(&mut misses, &f.v, i, c, f.kneel, f.left);
            continue;
        }
        let draws = Draws { draws: draw, misses, walks: f.v.walks.len(), routed: f.v.routed, followed: f.v.followed };
        return Ok((finish(b, id, kind, layout, rng, None), draws));
    }
    Err(format!("{id}: no draw in {DRAW_TRIES} keeps Amendment 2's rules: {}", misses.line()))
}

/// The frames of a G-N draw: her on the bed edge, standing by it and in bed (`bed`), her figure while the carer
/// kneels (`her`, holding `posture`), where her walk there ends (`to`), how long she stays after the carer leaves,
/// and the kneeling carer; every walk routed (`route`).
#[allow(clippy::too_many_arguments)]
fn kneel_frames(stage: &Stage, layout: &Layout, times: &[f32], rid: &str, parked: vigil_nav::Pose2, bed: [&PersonFrame; 3], her: &PersonFrame, posture: PerceivedPosture, to: [f32; 2], stays_s: f32, kneeler: &PersonFrame) -> Result<KneelFrames, Miss> {
    use PerceivedPosture as P;
    let [edge, stand, lying] = bed;
    let start = stage.places.standing_at_bed;
    let kp = kneeler.position;
    let carer_walking = |pos: [f32; 2], yaw: f32| person_frame("staff-1", Role::Staff, P::Walking, At { pos, yaw, support: 0.0 }, 0.0, false);
    let walking = |pos: [f32; 2], yaw: f32| person_frame(rid, Role::Resident, P::Walking, At { pos, yaw, support: 0.0 }, 0.0, false);
    let carer_standing = |pos: [f32; 2], yaw: f32| person_frame("staff-1", Role::Staff, P::Standing, At { pos, yaw, support: 0.0 }, 0.0, false);
    let her_standing = |pos: [f32; 2], yaw: f32| person_frame(rid, Role::Resident, P::Standing, At { pos, yaw, support: 0.0 }, 0.0, false);
    let mut v = GVisit::default();
    v.hold(edge, P::SittingOnBedEdge, frames_in(3.0), None, parked);
    v.hold(stand, P::Standing, frames_in(2.0), None, parked);
    // Her walk there, past the parked walker.
    let a = v.len();
    let there = Mover { frame: &walking, standing: &her_standing, lane: Some(v.lane_after(layout, times, false, a)), carries: false, offset: [0.0; 2], lag: None, then: Some(her.clone()) };
    let scene = Scene { stage, layout, times, still: vec![], walker: &v.walker };
    let r = route(&scene, &[there], start, to, WALK_M_S, &|_| Some(a)).map_err(|why| Miss::NoRoute("her walk there", why))?;
    v.walk_her(&r, (&walking, &her_standing), false, parked);
    // The carer walks in and kneels.
    let entry = v.len();
    v.hold(her, posture, HOLD_MAX_FRAMES, None, parked);
    let her_t = v.her_tracked(layout, times);
    let scene = Scene { stage, layout, times, still: vec![&her_t], walker: &v.walker };
    let walk_in = Mover { frame: &carer_walking, standing: &carer_standing, lane: Some(v.lane_after(layout, times, true, entry)), carries: false, offset: [0.0; 2], lag: None, then: Some(kneeler.clone()) };
    let r = route(&scene, &[walk_in], STAFF_ENTRY, kp, CARER_M_S, &|_| Some(entry)).map_err(|why| Miss::NoRoute("the carer's walk in", why))?;
    v.truncate(entry + r.path.len());
    v.walk_carer(&r, (&carer_walking, &carer_standing));
    let kneel = v.len();
    v.hold(her, posture, frames_in(KNEEL_S), Some(kneeler), parked);
    v.hold(her, posture, frames_in(1.0), Some(&carer_at(P::Standing, kp, her.position)), parked);
    // The carer walks out.
    let o0 = v.len();
    v.hold(her, posture, HOLD_MAX_FRAMES, None, parked);
    let her_t = v.her_tracked(layout, times);
    let scene = Scene { stage, layout, times, still: vec![&her_t], walker: &v.walker };
    let out = Mover { frame: &carer_walking, standing: &carer_standing, lane: Some(v.lane_after(layout, times, true, o0)), carries: false, offset: [0.0; 2], lag: None, then: None };
    let r = route(&scene, &[out], kp, STAFF_ENTRY, CARER_M_S, &|_| Some(o0)).map_err(|why| Miss::NoRoute("the carer's walk out", why))?;
    v.truncate(o0 + r.path.len());
    v.walk_carer(&r, (&carer_walking, &carer_standing));
    let left = v.len();
    // She stays, walks back past the parked walker, sits on the bed edge and lies down.
    v.hold(her, posture, frames_in(stays_s), None, parked);
    let b0 = v.len();
    let back = Mover { frame: &walking, standing: &her_standing, lane: Some(v.lane_after(layout, times, false, b0)), carries: false, offset: [0.0; 2], lag: None, then: Some(edge.clone()) };
    let scene = Scene { stage, layout, times, still: vec![], walker: &v.walker };
    let r = route(&scene, &[back], to, start, WALK_M_S, &|_| Some(b0)).map_err(|why| Miss::NoRoute("her walk back", why))?;
    v.walk_her(&r, (&walking, &her_standing), false, parked);
    v.hold(edge, P::SittingOnBedEdge, frames_in(4.0), None, parked);
    v.hold(lying, P::LyingInBed, frames_in(4.0), None, parked);
    Ok(KneelFrames { v, kneel, left })
}

/// The episode with its own camera installation variation.
fn finish(
    b: Builder,
    id: String,
    kind: &'static str,
    layout: &Layout,
    rng: &mut ChaCha8Rng,
    fall_t: Option<f32>,
) -> Episode {
    let variation = Variation::draw(rng);
    Episode {
        id,
        kind,
        layout: layout.clone(),
        variation,
        frames: b.frames,
        truth: b.truth,
        fall_t,
    }
}

/// Episode kinds, in the order sets cycle through them.
pub const KINDS: [&str; 5] = [
    "fall",
    "up-and-back",
    "carer-visit",
    "assisted-return",
    "chair",
];

/// The v2 sets: v1's kinds plus the one that reproduces an identity failure
/// seen on the care-home night (a carer walking the resident back with the
/// walker and standing close at the bed edge). The other such kind, the
/// robot driving past the resident with the walker on its hitch, was retired
/// with walker delivery (see the module).
pub const KINDS_V2: [&str; 6] = [
    "fall",
    "up-and-back",
    "carer-visit",
    "assisted-return",
    "chair",
    "assisted-return-aid",
];

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    /// Every frame of every v2 kind carries the bathroom door, open, square
    /// to the wall: no episode takes the resident into the bathroom.
    #[test]
    fn every_episode_frame_carries_the_open_bathroom_door() {
        let lab = crate::stage::Lab::world().unwrap();
        for (k, kind) in KINDS_V2.iter().enumerate() {
            let mut rng = ChaCha8Rng::seed_from_u64(5000 + k as u64);
            let e = episode(&lab.stage, &lab.layout, kind, format!("ep{k:02}"), &mut rng, Transitions::Snapped).unwrap();
            assert!(!e.frames.is_empty(), "{kind}");
            let rest = crate::sampler::frame_doors(&lab.layout, None);
            assert!(!rest.is_empty(), "the layout's other leaves at rest");
            for f in &e.frames {
                assert_eq!((f.doors[0].id.as_str(), f.doors[0].open_rad), (vigil_world::apartment::BATH_DOOR_ID, vigil_contract::door::DOOR_OPEN_RAD), "{kind}");
                assert_eq!(f.doors[1..], rest[..], "{kind} at {} s: every other leaf at rest, as the World draws it", f.t);
                assert!(crate::sampler::leaves_clear_people(&lab.layout, &f.doors, &f.people), "{kind} at {} s: a leaf meets someone", f.t);
            }
        }
    }

    /// Each resident's visit: one stretch in the bathroom (true state
    /// `InBathroom`, no posture label) of at least `VISIT_STAY_S`; the door
    /// open whenever they are out of it, at their habit while they sit, open
    /// again before they come out, and never turning faster than
    /// `DOOR_RATE_RAD_S`.
    #[test]
    fn a_bathroom_visit_sets_the_door_to_the_habit_inside_and_opens_it_to_come_out() {
        let lab = crate::stage::Lab::world().unwrap();
        let step = DOOR_RATE_RAD_S / RATE_HZ + 1e-6;
        for n in 1..=crate::sampler::RESIDENT_IDS {
            let rid = format!("resident-{n}");
            let habit = crate::sampler::bath_door(&lab.layout, &rid, true).unwrap().open_rad;
            let mut rng = ChaCha8Rng::seed_from_u64(7000 + n as u64);
            let e = bathroom_visit(&lab.stage, &lab.layout, &rid, format!("visit{n}"), &mut rng).unwrap();
            assert_eq!((e.kind, e.fall_t), (BATHROOM_VISIT, None));
            let inside: Vec<bool> = e
                .frames
                .iter()
                .map(|f| {
                    let r: Vec<&PersonFrame> = f.people.iter().filter(|p| p.role == Role::Resident).collect();
                    assert_eq!(r.len(), 1, "{rid} at {} s", f.t);
                    r[0].truth_state == PersonState::InBathroom
                })
                .collect();
            let runs = inside.windows(2).filter(|w| w[1] && !w[0]).count() + usize::from(inside[0]);
            assert_eq!(runs, 1, "{rid}: one stay in the bathroom");
            let stay = inside.iter().filter(|&&i| i).count();
            assert!(stay as f32 >= VISIT_STAY_S * RATE_HZ, "{rid}: {stay} frames inside");
            for (k, (f, &i)) in e.frames.iter().zip(&inside).enumerate() {
                assert_eq!(e.truth[k].is_none(), i, "{rid} at {} s: no label exactly while inside", f.t);
                let a = f.doors[0].open_rad;
                if !i {
                    assert_eq!(a, DOOR_OPEN_RAD, "{rid} at {} s: open while they are out", f.t);
                }
                if k > 0 {
                    assert!((a - e.frames[k - 1].doors[0].open_rad).abs() <= step, "{rid} at {} s: the door jumped", f.t);
                }
            }
            let angles: Vec<f32> = e.frames.iter().zip(&inside).filter(|(_, &i)| i).map(|(f, _)| f.doors[0].open_rad).collect();
            assert_eq!(angles.iter().copied().fold(f32::INFINITY, f32::min), habit, "{rid}: at the habit inside");
            assert_eq!(*angles.last().unwrap(), DOOR_OPEN_RAD, "{rid}: open before coming out");
        }
    }

    /// The fresh test set's seeds (M1_TEST_SEED_BASE + k) are clear of every
    /// seed range the registration lists: Part E2's test of disjoint ranges
    /// (`e2::seed_ranges`: Part E's sets and its sealed test set, E2's sets and
    /// smokes, validation, the door-leaf check, the smoke, training and the
    /// diagnosis bases), Part E3's two sets, N-44 cycle 2's development bases
    /// (18000-18999) and the v2 dataset's split seeds (11000-11002).
    #[test]
    fn the_m1_test_seeds_are_clear_of_every_earlier_range() {
        let ours = M1_TEST_SEED_BASE..M1_TEST_SEED_BASE + M1_TEST_EPISODES;
        let mut earlier = crate::e2::seed_ranges();
        assert!(earlier.iter().any(|(_, r)| *r == (TEST_SEED_BASE..TEST_SEED_BASE + 70)), "Part E's sealed test set is among them");
        for s in crate::e3::E3Set::ALL {
            earlier.push((s.name().to_string(), s.seed_base()..s.seed_base() + s.len() as u64));
        }
        earlier.push(("N-44 cycle 2's development sets".into(), 18_000..19_000));
        earlier.push(("the v2 dataset's split seeds".into(), 11_000..11_003));
        for (name, r) in &earlier {
            assert!(ours.end <= r.start || r.end <= ours.start, "{ours:?} and {name} {r:?} overlap");
        }
    }

    /// `along` steps a walk as `Builder::walk` does: a straight walk's frames are `Builder::walk`'s, to the
    /// float; a bent one's length is its segments', its last frame its end.
    #[test]
    fn a_routed_walk_is_stepped_as_the_lab_walks() {
        let (a, b) = ([1.0, 1.0], [2.2, 1.9]);
        let path = along(&[a, b], WALK_M_S);
        let lab = crate::stage::Lab::world().unwrap();
        let mut w = Builder::new(&lab.stage, "resident-1");
        w.walk(a, b, false);
        assert_eq!(path.len(), w.frames.len());
        for ((q, yaw), f) in path.iter().zip(&w.frames) {
            assert!(span_m(*q, f.people[0].position) < 1e-5 && (yaw - f.people[0].yaw_rad).abs() < 1e-6);
        }
        let bent = along(&[a, [1.0, 2.0], b], 1.0);
        assert_eq!(bent.len(), ((1.0 + span_m([1.0, 2.0], b)) * RATE_HZ).ceil() as usize);
        assert_eq!(bent[bent.len() - 1].0, b);
        assert_eq!(frame_times(4), w.frames[..4].iter().map(|f| f.t).collect::<Vec<_>>(), "Builder::push's times");
    }

    /// A walk whose straight line takes her through the walker parked across it goes round it (Amendment 2,
    /// A2.1.9): wherever the straight walk, as rendered, puts a keypoint in the walker's margin, `route` gives a walk
    /// through a waypoint, and on every frame of it, tracked from her standing at its start, every keypoint keeps
    /// `WALKER_MARGIN_M` out.
    #[test]
    fn a_walk_through_the_walker_goes_round_it() {
        use PerceivedPosture as P;
        let lab = crate::stage::Lab::world().unwrap();
        let (stage, layout) = (&lab.stage, &lab.layout);
        let times = frame_times(400);
        let walking = |pos: [f32; 2], yaw: f32| person_frame("resident-1", Role::Resident, P::Walking, At { pos, yaw, support: 0.0 }, 0.0, false);
        let her_standing = |pos: [f32; 2], yaw: f32| person_frame("resident-1", Role::Resident, P::Standing, At { pos, yaw, support: 0.0 }, 0.0, false);
        let mut went_round = 0;
        for step in 0..24 {
            let a = (step as f32 * 15.0).to_radians();
            let (from, to) = ([1.3, 1.95], [1.3 + 2.0 * a.cos(), 1.95 + 2.0 * a.sin()]);
            if !stage.free(to, 0.3) {
                continue;
            }
            let mid = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
            let walker = vec![vigil_nav::Pose2 { x: mid[0], y: mid[1], yaw: a + std::f32::consts::FRAC_PI_2 }; times.len()];
            let mut lane = Lane::new(layout);
            let stand = person_frame("resident-1", Role::Resident, P::Standing, At { pos: from, yaw: a, support: 0.0 }, 0.0, false);
            for &t in &times[..10] {
                lane.step(t, Some(&stand), walker[0]);
            }
            let scene = Scene { stage, layout, times: &times, still: vec![], walker: &walker };
            let mover = || Mover { frame: &walking, standing: &her_standing, lane: Some(lane.clone()), carries: false, offset: [0.0; 2], lag: None, then: None };
            assert!(!walk_ok(&scene, &[mover()], &along(&[from, to], WALK_M_S), 0, 10), "the straight walk crosses the walker at {step}");
            let Ok(r) = route(&scene, &[mover()], from, to, WALK_M_S, &|_| Some(10)) else { continue };
            assert!(r.waypoints > 0 && r.start == 10, "{step}");
            let heading = r.path[0].1;
            assert_eq!(r.turn, turn_frames(lane.yaw, heading), "{step}: she turns in place to the first heading");
            let mut l = lane.clone();
            for (j, &(q, yaw)) in r.path.iter().enumerate() {
                let p = l.step(times[10 + j], Some(&if j < r.turn { her_standing(q, yaw) } else { walking(q, yaw) }), walker[0]).unwrap();
                assert!(keypoints_clear_of_walker(&p, walker[0]), "{step}: frame {j} in the walker");
                if j == r.turn {
                    let off = (heading - p.body.as_ref().unwrap().yaw_rad).sin().atan2((heading - p.body.as_ref().unwrap().yaw_rad).cos()).abs();
                    assert!(off <= TURN_DONE_DEG.to_radians(), "{step}: her first step is {:.1}° off its heading", off.to_degrees());
                }
            }
            went_round += 1;
        }
        assert!(went_round > 0, "no walk went round the walker");
    }

    /// Nobody starts a walk facing the old way: `turn_frames` turns in place, at vigil-body's own rate, until the
    /// rendered yaw is within `TURN_DONE_DEG` of the first heading; none for one already facing it, or not in the
    /// room before; a half turn takes three frames.
    #[test]
    fn a_walk_starts_with_a_turn_in_place_at_the_trackers_rate() {
        use PerceivedPosture as P;
        assert_eq!(turn_frames(None, 1.0), 0);
        assert_eq!(turn_frames(Some(1.0), 1.0 + 0.5 * TURN_DONE_DEG.to_radians()), 0);
        assert_eq!(turn_frames(Some(0.0), std::f32::consts::PI), 3);
        let lab = crate::stage::Lab::world().unwrap();
        let times = frame_times(40);
        for k in 0..12 {
            let (yaw0, heading) = (0.3, 0.3 + (k as f32 * 30.0 - 165.0).to_radians());
            let mut l = Lane::new(&lab.layout);
            let stand = |yaw: f32| person_frame("resident-1", Role::Resident, P::Standing, At { pos: [1.0, 1.0], yaw, support: 0.0 }, 0.0, false);
            for &t in &times[..10] {
                l.step(t, Some(&stand(yaw0)), vigil_nav::Pose2 { x: 3.0, y: 3.0, yaw: 0.0 });
            }
            let n = turn_frames(l.yaw, heading);
            for &t in &times[10..10 + n] {
                l.step(t, Some(&stand(heading)), vigil_nav::Pose2 { x: 3.0, y: 3.0, yaw: 0.0 });
            }
            let off = (heading - l.yaw.unwrap()).sin().atan2((heading - l.yaw.unwrap()).cos()).abs();
            assert!(off <= TURN_DONE_DEG.to_radians() + 1e-4, "a {:.0}° turn ends {:.2}° off after {n} frames", (heading - yaw0).to_degrees(), off.to_degrees());
        }
    }

    /// The most a walking figure's keypoints (`joints`) reach on the floor plan from its pelvis, [ahead, behind, to
    /// its left, to its right] along and across its heading, m: tracked as rendered (`Lane`), standing 2 s, then
    /// over 12 s of a straight walk at `speed`, the cross-fade into it included.
    fn walking_reach_m(layout: &Layout, id: &str, role: Role, speed: f32) -> [f32; 4] {
        use PerceivedPosture as P;
        let away = vigil_nav::Pose2 { x: 20.0, y: 20.0, yaw: 0.0 };
        let mut lane = Lane::new(layout);
        let mut reach = [0.0f32; 4];
        for (k, &t) in frame_times(70).iter().enumerate() {
            let (posture, x) = if k < 10 { (P::Standing, 0.0) } else { (P::Walking, speed * (k - 9) as f32 / RATE_HZ) };
            let p = lane.step(t, Some(&person_frame(id, role, posture, At { pos: [x, 0.0], yaw: 0.0, support: 0.0 }, 0.0, false)), away).expect("a pose");
            if k < 10 {
                continue;
            }
            for j in joints(&p) {
                let (u, v) = (j[0] as f32 - p.position[0], j[1] as f32 - p.position[1]);
                reach = [reach[0].max(u), reach[1].max(-u), reach[2].max(v), reach[3].max(-v)];
            }
        }
        reach
    }

    /// A2.1.10's two figures are measured, not chosen: `FOLLOW_LAG_M` is the most any resident's keypoints reach
    /// behind her pelvis and the carer's ahead of theirs, walking at the walk back's pace as rendered, and
    /// `BODY_CLEAR_M`; `ABREAST_WIDTH_M` is the widest resident's width and the carer's, and `BODY_CLEAR_M`; each
    /// rounded up to the centimetre.
    #[test]
    fn a_follower_keeps_the_bodies_depth_and_the_body_rule_behind_her() {
        let lab = crate::stage::Lab::world().unwrap();
        let speed = WALK_M_S * 0.7;
        let hers: Vec<[f32; 4]> = (1..=crate::sampler::RESIDENT_IDS).map(|n| walking_reach_m(&lab.layout, &format!("resident-{n}"), Role::Resident, speed)).collect();
        let carer = walking_reach_m(&lab.layout, "staff-1", Role::Staff, speed);
        let behind = hers.iter().map(|r| r[1]).fold(0.0, f32::max);
        let width = hers.iter().map(|r| r[2] + r[3]).fold(0.0, f32::max);
        let cm = |x: f32| (x * 100.0).ceil() / 100.0;
        let (lag, abreast) = (behind + carer[0] + BODY_CLEAR_M, width + carer[2] + carer[3] + BODY_CLEAR_M);
        println!("her reach (ahead, behind, left, right) by resident {hers:?}; the carer's {carer:?}; the lag {lag} m, abreast {abreast} m");
        assert_eq!((FOLLOW_LAG_M, ABREAST_WIDTH_M), (cm(lag), cm(abreast)));
    }

    /// A follower walks her route `lag` behind her along it (`follow_path`): standing behind her start on her first
    /// heading while she turns in place, on her line after it, stopping `lag` short of her end, round a corner too.
    /// The free width a walk has (`free_width_m`): the lab's gap between the parked walker and the armchair, 0.675 m,
    /// is narrower than `ABREAST_WIDTH_M`; the open floor east of the bed is not.
    #[test]
    fn a_follower_walks_her_route_behind_her() {
        let l = [[0.0f32, 0.0], [1.0, 0.0], [1.0, 1.0]];
        let mut path = vec![(l[0], 0.0f32); 2];
        path.extend(along(&l, 0.42));
        let f = follow_path(&path, 0.5);
        assert_eq!(f.len(), path.len());
        assert!(f[..2].iter().all(|&(q, yaw)| span_m(q, [-0.5, 0.0]) < 1e-5 && yaw == 0.0), "{:?}", &f[..2]);
        let on_line = |q: [f32; 2]| (q[1].abs() < 1e-4 && (-0.5..=1.0).contains(&q[0])) || ((q[0] - 1.0).abs() < 1e-4 && (0.0..=1.0).contains(&q[1]));
        assert!(f.iter().all(|&(q, _)| on_line(q)), "{f:?}");
        assert!(span_m(f[f.len() - 1].0, [1.0, 0.5]) < 1e-4, "{:?}", f[f.len() - 1]);
        let arc = |q: [f32; 2]| if q[1].abs() < 1e-4 { q[0] } else { 1.0 + q[1] };
        for (&(h, _), &(c, _)) in path.iter().zip(&f).skip(2) {
            assert!((arc(h) - arc(c) - 0.5).abs() < 1e-4, "her at {h:?}, the follower at {c:?}");
        }
        let lab = crate::stage::Lab::world().unwrap();
        let walker = vec![g_parked(&lab.stage); 20];
        let times = frame_times(20);
        let scene = Scene { stage: &lab.stage, layout: &lab.layout, times: &times, still: vec![], walker: &walker };
        let gap = free_width_m(&scene, &along(&[[1.9, 1.29], [2.5, 1.29]], 0.42), 0, 0);
        assert!((gap - 0.675).abs() <= 0.02 && gap < ABREAST_WIDTH_M, "{gap}");
        let open = free_width_m(&scene, &along(&[[3.0, 2.0], [3.6, 2.0]], 0.42), 0, 0);
        assert!(open >= ABREAST_WIDTH_M, "{open}");
    }
}
