//! The walking aid where the product meets it in the camera's room, in the
//! World's apartment's own frame, and the scenes drawn around it to measure
//! a model on those poses (`vigil_walker_poses`) and to train one on them
//! (M2's data, PERCEPTION-W).
//!
//! ROBOTSENS-D30 (2026-11-28) found that M1 marks no walker cell at three
//! poses the residents leave it in, the whole walker in view. The rest poses
//! here are the wing's own (vigil-wing layout.rs `aid_poses`, aid.rs
//! `bed_place`), taken in the apartment's frame:
//! - parked by the armchair (`Places::walker_start`, `AID_PARKED_YAW`);
//! - in front of the bed: the grip pose of the bed's standing point, facing
//!   away from the bed (`GRIP_OFFSET_M` along −π/2, the edge's heading);
//! - at the bedside (`Places::aid_bedside`, `aid_bedside_yaw`);
//! - left at the bedside by a scripted night (heading 0);
//! - let go at each seat of the camera's room (vigil-day
//!   `FloorPlan::approach`, the walker's pose there).
//!
//! vigil-wing's test `the_perception_labs_rest_poses_are_the_wings` holds
//! this list equal to the wing's, apartment by apartment.

use crate::sampler::{self, point_in_polygon, Sample, Stage};
use rand::Rng;
use rand_chacha::ChaCha8Rng;
use vigil_contract::{FurnitureKind, Layout, ObjectFrame, PerceivedPosture, PersonFrame, WorldFrame};
use vigil_core::state::{PersonState, Role};
use vigil_nav::Pose2;
use vigil_world::apartment::Apartment;
use vigil_world::camera_node::Variation;

/// One place and heading the walker is left at.
#[derive(Clone, Debug, PartialEq)]
pub struct RestPose {
    pub name: String,
    pub pose: Pose2,
}

/// The rest poses' names (vigil-wing layout.rs `aid_poses`' own words).
pub const REST_PARKED: &str = "parked";
pub const REST_IN_FRONT: &str = "in front of the bed";
pub const REST_BEDSIDE: &str = "at the bedside";
pub const REST_LEFT_BEDSIDE: &str = "left at the bedside";
/// ROBOTSENS-D30's probe: its walker moved onto the bed's standing point.
pub const REST_STANDING_POINT: &str = "standing point (D-30 probe)";

/// The walker's rest poses in the camera's room `room` of `apt` (module notes).
pub fn rest_poses(apt: &Apartment, room: &[[f32; 2]]) -> Vec<RestPose> {
    use vigil_world::world::{aid_bedside_yaw, AID_PARKED_YAW, GRIP_OFFSET_M};
    let p = &apt.places;
    let edge = -std::f32::consts::FRAC_PI_2;
    let at = |name: &str, x: f32, y: f32, yaw: f32| RestPose { name: name.into(), pose: Pose2 { x, y, yaw } };
    let mut out = vec![
        at(REST_PARKED, p.walker_start[0], p.walker_start[1], AID_PARKED_YAW),
        at(
            REST_IN_FRONT,
            p.standing_at_bed[0] + GRIP_OFFSET_M * edge.cos(),
            p.standing_at_bed[1] + GRIP_OFFSET_M * edge.sin(),
            edge,
        ),
        at(REST_BEDSIDE, p.aid_bedside[0], p.aid_bedside[1], aid_bedside_yaw(p)),
        at(REST_LEFT_BEDSIDE, p.aid_bedside[0], p.aid_bedside[1], 0.0),
    ];
    let fp = vigil_day::places::FloorPlan::new(apt);
    for place in seats() {
        let w = fp.approach(place).walker;
        if point_in_polygon(room, [w.x, w.y]) {
            out.push(RestPose { name: format!("let go at the {place:?}"), pose: w });
        }
    }
    out
}

/// The seats a walker user is sat on other than the bed's edge (vigil-wing
/// `routine::is_seated_at` with `RoutinePlaces::seat_approach`): each chair
/// and the toilet.
pub fn seats() -> [vigil_day::places::Place; 4] {
    use vigil_day::places::Place;
    [Place::Bathroom, Place::Armchair, Place::Sofa, Place::DiningChair]
}

/// Probe poses that are not rest poses: ROBOTSENS-D30's walker moved onto
/// the bed's standing point, heading 0.
pub fn probe_poses(apt: &Apartment) -> Vec<RestPose> {
    let s = apt.places.standing_at_bed;
    vec![RestPose { name: REST_STANDING_POINT.into(), pose: Pose2 { x: s[0], y: s[1], yaw: 0.0 } }]
}

/// Whether the walker at `pose` clears every item and wall of `layout`
/// (vigil-world `footprint::overlapping`, the wing's own check, with the
/// layout's own findings, if any, set aside).
pub fn walker_clear(layout: &Layout, pose: Pose2) -> bool {
    let base = vigil_world::footprint::overlapping(layout, &[]).len();
    vigil_world::footprint::overlapping(layout, &[("w".into(), pose)]).len() == base
}

/// Who is in the camera's room with the walker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Company {
    /// The resident lying in bed (the night at rest).
    InBed,
    /// The resident sitting on the bed's edge (getting up, going to bed).
    OnEdge,
    /// The resident in the armchair.
    InChair,
    /// Nobody: the resident in the en-suite bathroom.
    Away,
    /// The resident in bed and a carer standing beside the walker.
    CarerBeside,
    /// The resident standing at the walker's grip point, facing its way,
    /// hands on its grips: taking hold of it, or just let go.
    Holding,
}

impl Company {
    pub const ALL: [Company; 6] = [Company::InBed, Company::OnEdge, Company::InChair, Company::Away, Company::CarerBeside, Company::Holding];

    pub fn name(self) -> &'static str {
        match self {
            Company::InBed => "resident in bed",
            Company::OnEdge => "resident on the bed's edge",
            Company::InChair => "resident in the armchair",
            Company::Away => "nobody in the room",
            Company::CarerBeside => "resident in bed, carer beside the walker",
            Company::Holding => "resident holding it",
        }
    }
}

/// Where one stands holding the walker at `w` (vigil-wing aid.rs `grip_point`):
/// `GRIP_OFFSET_M` behind its centre, facing its way.
pub fn grip_point(w: Pose2) -> ([f32; 2], f32) {
    let (s, c) = w.yaw.sin_cos();
    let g = vigil_world::world::GRIP_OFFSET_M;
    ([w.x - g * c, w.y - g * s], w.yaw)
}

/// A holder stands on floor this clear of walls and furniture, m (as the sampler's V2 holder).
pub const HOLDER_MARGIN_M: f32 = crate::sampler::HOLDER_MARGIN_M;

/// Draws per person before a scene is given up [D: as `sampler::SCENE_TRIES`].
pub const PERSON_TRIES: u32 = 64;
/// A carer beside the walker stands this far from its centre, m [D: within
/// arm's reach of it, clear of its footprint (`AID_SIZE` 0.60 × 0.55 m)].
pub const CARER_RANGE_M: (f32, f32) = (0.45, 0.70);

/// Whether a person's floor discs (`sampler::body_discs`) clear the walker's footprint at `w`.
pub fn clears_walker(p: &PersonFrame, w: Pose2) -> bool {
    sampler::body_discs(p).iter().all(|(c, r)| vigil_world::footprint::aid_disc_gap(w, *c, *r) >= 0.0)
}

/// One scene with the walker at `pose` and `company` in the camera's room:
/// the resident placed by the sampler's own rule for the posture
/// (`sampler::place`), drawn again while their discs meet the walker; a
/// carer standing beside the walker, facing it; the robot on its dock; the
/// doors at rest with the residents' bathroom door (`sampler::frame_doors`);
/// each body as drawn (vigil-body `still_contacts`); the installation
/// nominal (`Variation::default`, as the wing's nights) or drawn. None when
/// a person finds no place clear of the walker in `PERSON_TRIES` draws
/// (`scene_or_refusal` says which rule refused it).
pub fn scene(stage: &Stage, layout: &Layout, pose: Pose2, company: Company, drawn_variation: bool, rng: &mut ChaCha8Rng) -> Option<Sample> {
    scene_or_refusal(stage, layout, pose, company, drawn_variation, rng).ok()
}

/// Why `scene` found no place for a scene's people. Each is a refusal, never
/// a nudge; the margins are reported, not used.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// The holder's grip point is not free by `HOLDER_MARGIN_M`; its clearance (`clearance`), m.
    GripNotFree { grip: [f32; 2], clearance_m: f32 },
    /// No draw of the resident in `PERSON_TRIES` clears the walker: how many
    /// draws placed them at all (`sampler::place`), and the largest of those
    /// draws' least gaps between their floor discs and the walker's
    /// footprint (negative: inside it), m.
    ResidentNotClear { posture: PerceivedPosture, placed: u32, best_gap_m: Option<f32> },
    /// No carer spot beside the walker in `PERSON_TRIES` draws is free by
    /// 0.22 m, clear of the walker and 0.5 m from the resident; the largest
    /// clearance (`clearance`) of the spots drawn, m.
    CarerNotPlaced { best_spot_clearance_m: f32 },
    /// A door leaf at its frame angle meets someone (`sampler::leaves_clear_people`).
    LeafMeetsPeople,
}

impl Refusal {
    pub fn rule(&self) -> &'static str {
        match self {
            Refusal::GripNotFree { .. } => "the holder's grip point not free",
            Refusal::ResidentNotClear { .. } => "no resident draw clear of the walker",
            Refusal::CarerNotPlaced { .. } => "no carer spot beside the walker",
            Refusal::LeafMeetsPeople => "a door leaf meets someone",
        }
    }
}

/// `clearance` searches margins up to this, m.
pub const CLEARANCE_MAX_M: f32 = 3.0;

/// The largest margin at which `stage.free(p, margin)` holds, to 1 mm and at
/// most `CLEARANCE_MAX_M`; 0 when `p` is not free at all (outside the room,
/// or inside an obstacle).
pub fn clearance(stage: &Stage, p: [f32; 2]) -> f32 {
    if !stage.free(p, 0.0) {
        return 0.0;
    }
    if stage.free(p, CLEARANCE_MAX_M) {
        return CLEARANCE_MAX_M;
    }
    let (mut lo, mut hi) = (0.0f32, CLEARANCE_MAX_M);
    while hi - lo > 0.001 {
        let m = 0.5 * (lo + hi);
        if stage.free(p, m) {
            lo = m;
        } else {
            hi = m;
        }
    }
    lo
}

/// The least gap between a person's floor discs and the walker's footprint at `w`, m (negative: inside it).
pub fn walker_gap(p: &PersonFrame, w: Pose2) -> f32 {
    sampler::body_discs(p).iter().map(|(c, r)| vigil_world::footprint::aid_disc_gap(w, *c, *r)).fold(f32::INFINITY, f32::min)
}

/// `scene`, or the rule that refused it: the same draws, in the same order.
pub fn scene_or_refusal(stage: &Stage, layout: &Layout, pose: Pose2, company: Company, drawn_variation: bool, rng: &mut ChaCha8Rng) -> Result<Sample, Refusal> {
    let stage = stage.for_layout(layout);
    let resident_id = format!("resident-{}", rng.gen_range(1..=sampler::RESIDENT_IDS));
    let mut people = Vec::new();
    let mut postures = Vec::new();
    let resident = match company {
        Company::InBed | Company::CarerBeside => Some(PerceivedPosture::LyingInBed),
        Company::OnEdge => Some(PerceivedPosture::SittingOnBedEdge),
        Company::InChair => Some(PerceivedPosture::SittingInChair),
        Company::Away | Company::Holding => None,
    };
    let mut grips = None;
    if company == Company::Holding {
        let (at, yaw) = grip_point(pose);
        if !stage.free(at, HOLDER_MARGIN_M) {
            return Err(Refusal::GripNotFree { grip: at, clearance_m: clearance(&stage, at) });
        }
        people.push(sampler::person_frame(&resident_id, Role::Resident, PerceivedPosture::Standing, sampler::At { pos: at, yaw, support: 0.0 }, rng.gen_range(-0.004..0.004), false));
        postures.push(PerceivedPosture::Standing);
        grips = layout.furniture.iter().find(|f| f.kind == FurnitureKind::Walker).map(|w| {
            vigil_optics::furniture::walker_grips(w, [pose.x, pose.y], pose.yaw).map(|g| [g.x as f32, g.y as f32, g.z as f32])
        });
    }
    if let Some(posture) = resident {
        // PERSON_TRIES draws, the first that clears the walker kept (the
        // margins only recorded for a refusal).
        let (mut got, mut placed, mut best_gap) = (None, 0u32, None::<f32>);
        for _ in 0..PERSON_TRIES {
            let Some(p) = sampler::place(&stage, rng, &resident_id, Role::Resident, posture, false) else { continue };
            placed += 1;
            if clears_walker(&p, pose) {
                got = Some(p);
                break;
            }
            let g = walker_gap(&p, pose);
            best_gap = Some(best_gap.map_or(g, |b| b.max(g)));
        }
        let p = got.ok_or(Refusal::ResidentNotClear { posture, placed, best_gap_m: best_gap })?;
        people.push(p);
        postures.push(posture);
    }
    if company == Company::CarerBeside {
        let (mut found, mut best_spot) = (None, 0.0f32);
        for _ in 0..PERSON_TRIES {
            let a: f32 = rng.gen_range(0.0..std::f32::consts::TAU);
            let d = rng.gen_range(CARER_RANGE_M.0..CARER_RANGE_M.1);
            let at = [pose.x + d * a.cos(), pose.y + d * a.sin()];
            let facing = (pose.y - at[1]).atan2(pose.x - at[0]);
            let s = sampler::person_frame(
                "staff-1",
                Role::Staff,
                PerceivedPosture::Standing,
                sampler::At { pos: at, yaw: facing, support: 0.0 },
                rng.gen_range(-0.004..0.004),
                false,
            );
            if stage.free(at, 0.22) && clears_walker(&s, pose) && people.iter().all(|r: &PersonFrame| (r.position[0] - at[0]).hypot(r.position[1] - at[1]) > 0.5) {
                found = Some(s);
                break;
            }
            best_spot = best_spot.max(clearance(&stage, at));
        }
        people.push(found.ok_or(Refusal::CarerNotPlaced { best_spot_clearance_m: best_spot })?);
        postures.push(PerceivedPosture::Standing);
    }
    let mut robot = stage.robot.clone();
    robot.position = [stage.places.robot_dock.x, stage.places.robot_dock.y];
    robot.yaw_rad = stage.places.robot_dock.yaw;
    robot.towing = None;
    for (i, p) in people.iter_mut().enumerate() {
        let phase: f32 = rng.gen();
        let grips = if i == 0 { grips } else { None };
        p.body = Some(vigil_body::still_contacts(p, phase, &vigil_body::Contacts { grips }));
    }
    let variation = if drawn_variation { Variation::draw(rng) } else { Variation::default() };
    let in_bathroom = !people.iter().any(|p| p.role == Role::Resident);
    let doors = sampler::frame_doors(layout, sampler::bath_door(layout, &resident_id, in_bathroom));
    if !sampler::leaves_clear_people(layout, &doors, &people) {
        return Err(Refusal::LeafMeetsPeople);
    }
    Ok(Sample {
        frame: WorldFrame {
            t: 0.0,
            people,
            robot,
            objects: vec![ObjectFrame { id: walker_id(layout), position: [pose.x, pose.y], yaw_rad: pose.yaw, moved_by: None }],
            room_light: 0.0,
            doors,
        },
        postures,
        layout: layout.clone(),
        variation,
        door_random: false,
        door_redraws: 0,
        door_gave_up: false,
        scene_redraws: 0,
        walker_draw: None,
    })
}

/// The layout's walker item id (the frame's object must carry it to be drawn there).
pub fn walker_id(layout: &Layout) -> String {
    layout.furniture.iter().find(|f| f.kind == FurnitureKind::Walker).map_or("walker".into(), |f| f.id.clone())
}

/// Whether a scene's resident is the one state `company` asks for (scoring: the truth of the scene).
pub fn resident_state(company: Company) -> Option<PersonState> {
    match company {
        Company::InBed | Company::CarerBeside => Some(PersonState::LyingInBed),
        Company::OnEdge => Some(PersonState::SittingOnBedEdge),
        Company::InChair => Some(PersonState::SittingInChair),
        Company::Away => None,
        Company::Holding => Some(PersonState::Standing),
    }
}

/// The Bedside habit's seated slide from in front of the bed to the bedside
/// place (vigil-wing routine.rs, aid.rs `SEATED_SLIDE_M_S`), a fraction `f`
/// of the way: its centre along the segment, its heading turned in
/// proportion. None without both poses in `poses`.
pub fn slide_pose(poses: &[RestPose], f: f32) -> Option<Pose2> {
    let named = |n: &str| poses.iter().find(|r| r.name == n).map(|r| r.pose);
    let (a, b) = named(REST_IN_FRONT).zip(named(REST_BEDSIDE))?;
    let turn = vigil_nav::geom::wrap(b.yaw - a.yaw);
    Some(Pose2 { x: a.x + f * (b.x - a.x), y: a.y + f * (b.y - a.y), yaw: vigil_nav::geom::wrap(a.yaw + f * turn) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    /// The rest poses are the ones ROBOTSENS-D30 measured (its finding's
    /// numbers, to the centimetre and 0.01 rad), each clear of every item
    /// and wall, and the armchair's let-go pose is in the camera's room.
    #[test]
    fn the_rest_poses_are_d30s_and_clear_of_everything() {
        let lab = crate::stage::Lab::world().unwrap();
        let apt = vigil_world::apartment::build();
        let poses = rest_poses(&apt, &lab.stage.room);
        let find = |n: &str| poses.iter().find(|p| p.name == n).unwrap_or_else(|| panic!("{n}: {poses:#?}")).pose;
        let near = |p: Pose2, x: f32, y: f32, yaw: f32| (p.x - x).abs() < 0.01 && (p.y - y).abs() < 0.01 && (p.yaw - yaw).abs() < 0.01;
        assert!(near(find("at the bedside"), 1.85, 1.90, -0.09), "{:?}", find("at the bedside"));
        assert!(near(find("in front of the bed"), 1.30, 1.55, -std::f32::consts::FRAC_PI_2), "{:?}", find("in front of the bed"));
        assert!(near(find("left at the bedside"), 1.85, 1.90, 0.0));
        let parked = find("parked");
        assert!(near(parked, 2.95, 1.15, vigil_world::world::AID_PARKED_YAW));
        assert!(poses.iter().any(|p| p.name == "let go at the Armchair"), "{poses:#?}");
        for p in poses.iter().chain(&probe_poses(&apt)) {
            assert!(walker_clear(&lab.layout, p.pose), "{} overlaps: {:?}", p.name, vigil_world::footprint::overlapping(&lab.layout, &[(p.name.clone(), p.pose)]));
        }
        let s = probe_poses(&apt)[0].pose;
        assert!(near(s, 1.30, 1.95, 0.0), "{s:?}");
    }

    /// A walker turned into the bed is refused by the clearance check.
    #[test]
    fn a_walker_turned_into_the_bed_is_not_clear() {
        let lab = crate::stage::Lab::world().unwrap();
        let apt = vigil_world::apartment::build();
        let b = apt.places.aid_bedside;
        let turned = (0..72).map(|k| Pose2 { x: b[0], y: b[1], yaw: (k as f32 * 5.0).to_radians() }).filter(|p| !walker_clear(&lab.layout, *p)).count();
        assert!(turned > 0, "every heading at the bedside clears the bed");
    }

    /// Every company's scene has the people it names, each clear of the
    /// walker; the carer stands within CARER_RANGE_M of it, facing it; the
    /// robot is docked; the walker is the frame's one object at the pose.
    #[test]
    fn each_company_puts_its_people_clear_of_the_walker() {
        let lab = crate::stage::Lab::world().unwrap();
        let apt = vigil_world::apartment::build();
        let poses = rest_poses(&apt, &lab.stage.room);
        let mut rng = ChaCha8Rng::seed_from_u64(1);
        for p in &poses {
            for c in Company::ALL {
                let Some(s) = scene(&lab.stage, &lab.layout, p.pose, c, false, &mut rng) else { continue };
                let residents: Vec<_> = s.frame.people.iter().filter(|q| q.role == Role::Resident).collect();
                assert_eq!(residents.len(), usize::from(c != Company::Away), "{} / {}", p.name, c.name());
                assert_eq!(residents.first().map(|r| r.truth_state), resident_state(c));
                for (i, q) in s.frame.people.iter().enumerate() {
                    if c == Company::Holding && i == 0 {
                        let (at, yaw) = grip_point(p.pose);
                        assert_eq!((q.position, q.yaw_rad, q.truth_state), (at, yaw, PersonState::Standing), "{}: the holder", p.name);
                        continue;
                    }
                    assert!(clears_walker(q, p.pose), "{} / {}: {} meets the walker", p.name, c.name(), q.id);
                }
                if c == Company::CarerBeside {
                    let carer = s.frame.people.iter().find(|q| q.role == Role::Staff).unwrap();
                    let d = (carer.position[0] - p.pose.x).hypot(carer.position[1] - p.pose.y);
                    assert!((CARER_RANGE_M.0..CARER_RANGE_M.1).contains(&d), "{d}");
                }
                assert_eq!(s.frame.robot.position, [lab.stage.places.robot_dock.x, lab.stage.places.robot_dock.y]);
                assert_eq!(s.frame.objects.len(), 1);
                assert_eq!((s.frame.objects[0].position, s.frame.objects[0].yaw_rad), ([p.pose.x, p.pose.y], p.pose.yaw));
                assert_eq!(s.variation, Variation::default());
            }
        }
        // The bedside with the resident in bed, the night D-30 measured, is drawn.
        let b = poses.iter().find(|p| p.name == "at the bedside").unwrap().pose;
        assert!(scene(&lab.stage, &lab.layout, b, Company::InBed, false, &mut rng).is_some());
        // And the resident holding it in front of the bed: at the bed's standing point, its grip point.
        let f = poses.iter().find(|p| p.name == REST_IN_FRONT).unwrap().pose;
        let s = scene(&lab.stage, &lab.layout, f, Company::Holding, false, &mut rng).expect("held in front of the bed");
        let sp = apt.places.standing_at_bed;
        assert!((s.frame.people[0].position[0] - sp[0]).abs() < 1e-5 && (s.frame.people[0].position[1] - sp[1]).abs() < 1e-5);
    }

    /// The slide runs from in front of the bed (0) to the bedside place (1),
    /// its heading turned in proportion; the fractions whose footprint meets
    /// an item or a wall are printed (the sampler and the tool refuse them).
    #[test]
    fn the_bedside_slide_runs_between_the_two_habits() {
        let lab = crate::stage::Lab::world().unwrap();
        let apt = vigil_world::apartment::build();
        let poses = rest_poses(&apt, &lab.stage.room);
        let find = |n: &str| poses.iter().find(|p| p.name == n).unwrap().pose;
        assert_eq!(slide_pose(&poses, 0.0).unwrap(), find(REST_IN_FRONT));
        let end = slide_pose(&poses, 1.0).unwrap();
        let b = find(REST_BEDSIDE);
        assert!((end.x - b.x).abs() < 1e-5 && (end.y - b.y).abs() < 1e-5 && (end.yaw - b.yaw).abs() < 1e-5, "{end:?}");
        let blocked: Vec<f32> = (0..=20).map(|k| k as f32 / 20.0).filter(|&f| !walker_clear(&lab.layout, slide_pose(&poses, f).unwrap())).collect();
        eprintln!("slide fractions meeting an item or a wall: {blocked:?}");
        assert!(slide_pose(&[], 0.5).is_none());
    }

    /// `scene` is `scene_or_refusal` made an Option, draw for draw: on the
    /// same seeds both give the same scene or both refuse, and the rng is
    /// left in the same state. A holder whose grip point lies outside the room
    /// is refused by the grip rule, with that point's clearance 0; a refusal
    /// names its rule. `clearance` is 0 outside the room, grows away from the
    /// walls, holds `Stage::free` at the margin it returns and fails it 2 mm
    /// past, and `walker_gap` is negative exactly where `clears_walker` fails.
    #[test]
    fn a_refused_scene_names_its_rule_and_scene_is_unchanged() {
        let lab = crate::stage::Lab::world().unwrap();
        let apt = vigil_world::apartment::build();
        let mut places = rest_poses(&apt, &lab.stage.room);
        places.extend(probe_poses(&apt));
        let mut draws = 0;
        for (k, p) in places.iter().enumerate() {
            for (ci, c) in Company::ALL.into_iter().enumerate() {
                let seed = 1000 + (k * 10 + ci) as u64;
                let (mut r1, mut r2) = (ChaCha8Rng::seed_from_u64(seed), ChaCha8Rng::seed_from_u64(seed));
                let a = scene(&lab.stage, &lab.layout, p.pose, c, false, &mut r1);
                let b = scene_or_refusal(&lab.stage, &lab.layout, p.pose, c, false, &mut r2);
                assert_eq!(a.as_ref().map(|s| &s.frame), b.as_ref().ok().map(|s| &s.frame), "{} / {}", p.name, c.name());
                assert_eq!(r1.gen::<u64>(), r2.gen::<u64>(), "{} / {}: the rng moved apart", p.name, c.name());
                draws += 1;
            }
        }
        assert_eq!(draws, places.len() * Company::ALL.len());
        // A walker against the room's edge, facing into the room: its grip point is outside.
        let room = &lab.stage.room;
        let (x0, y0) = room.iter().fold((f32::MAX, f32::MAX), |m, q| (m.0.min(q[0]), m.1.min(q[1])));
        let w = Pose2 { x: x0 + 0.05, y: y0 + 1.5, yaw: 0.0 };
        let mut rng = ChaCha8Rng::seed_from_u64(7);
        match scene_or_refusal(&lab.stage, &lab.layout, w, Company::Holding, false, &mut rng) {
            Err(r @ Refusal::GripNotFree { clearance_m, .. }) => {
                assert_eq!(clearance_m, 0.0);
                assert_eq!(r.rule(), "the holder's grip point not free");
            }
            other => panic!("not refused by the grip rule: {:?}", other.map(|s| s.frame.people.len())),
        }
        // clearance: 0 outside, the margin Stage::free holds at, and not 2 mm beyond.
        assert_eq!(clearance(&lab.stage, [x0 - 1.0, y0 - 1.0]), 0.0);
        let mid = lab.stage.places.standing_at_bed;
        let m = clearance(&lab.stage, mid);
        assert!(m > 0.0 && lab.stage.free(mid, m) && (m >= CLEARANCE_MAX_M || !lab.stage.free(mid, m + 0.002)), "{m}");
        // walker_gap's sign is clears_walker.
        let s = scene(&lab.stage, &lab.layout, places[0].pose, Company::InBed, false, &mut ChaCha8Rng::seed_from_u64(3)).expect("a scene");
        let q = &s.frame.people[0];
        assert!(walker_gap(q, places[0].pose) >= 0.0 && clears_walker(q, places[0].pose));
        let on = Pose2 { x: q.position[0], y: q.position[1], yaw: 0.0 };
        assert!(walker_gap(q, on) < 0.0 && !clears_walker(q, on));
    }
}
