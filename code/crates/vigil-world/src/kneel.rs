//! Where a carer kneels beside a person on the floor (#254): the one choice of
//! the kneel point and the kneeling pose, for the home's night staff (vigil-wing
//! staff.rs) and the perception lab's scripted carers.
//!
//! - **Beside her chest.** First aid kneels next to the casualty's chest: "Kneel next to their chest and gently
//!   shake their shoulders" (St John Ambulance, How to do the primary survey (DR ABCDE), step 2, Response,
//!   <https://www.sja.org.uk/get-advice/first-aid-advice/how-to/how-to-do-the-primary-survey/>, clinically reviewed
//!   18/09/2026, read 2026-12-04). Her chest is her rig's chest joint (`spine_03`'s head), as the renderer poses her
//!   (`chest_and_axis`). The kneel point is beside it, on either side: on the line through it across her body, or
//!   turned off that line toward her head or her feet by up to `KNEEL_OFF_DEG`'s 45°, as near to it as the rules
//!   allow (`kneel_point`). Off the line, a carer still kneels beside her chest where a wall's end or the bed is
//!   across it, as at a doorway.
//! - **Within reach of her shoulders** ("gently shake their shoulders"). A point is too far once the carer's hands
//!   no longer reach her shoulders kneeling there: on the floor plan, the least distance from the carer's shoulder
//!   joints to hers is more than the carer's own arm (`arm_m`: shoulder to elbow to wrist, the rig's bones). The
//!   height between them is not counted: kneeling, one bends at the waist to reach down to someone on the floor.
//! - **The rules,** on the poses the renderer draws (vigil-optics `mannequin::keypoints`), checked by
//!   `kneel_breaks`:
//!   - the carer's legs and her body, and her legs and the carer's body, keep `BODY_CLEAR_M` apart, in every pose
//!     of hers the caller gives (`bodies_clear_m`);
//!   - every limb of the carer, on the floor plan, keeps `LIMB_MARGIN_M` from the walls between their doors, the
//!     furniture, the door leaves, the walker and the robot (`KneelScene`);
//!   - none of those stands between the point and her chest joint on the floor plan (`KneelScene::between`):
//!     a carer beyond a wall or the bed from her is not beside her, though the reach rule alone might pass;
//!   - the carer faces her chest; if that pose breaks a rule, they are turned off facing her by the first of
//!     `KNEEL_TURNS_DEG` that keeps every rule (`kneel_turned_by`);
//!   - the caller's own test of the point and the carer's yaw there (vigil-wing: a walk there exists, and every
//!     step of it and the turn at its end keep the bodies' clearance).
//! - **The search** (`beside_her_chest`): the nearest point first; at each distance the side nearer the carer
//!   first, and on each side the line across her body first, then each turn off it in `KNEEL_OFF_DEG`'s order. The kneel (`kneel_point`) is within reach of her shoulders. For her to sit up where she lies,
//!   a kneeling carer in the way stands aside (`stand_aside_point`): the same search, standing, clear of her
//!   lying and her sat up.
//! - **No point:** the search says so, with every point tried and what refused it (`NoKneel`). It never falls
//!   back on its own: what the carer does then is the caller's, and the caller records it.
//! - **The perception lab** (vigil-perception-lab `episodes`) keeps its scripts to the same rules from here: the
//!   bodies' clearance (`bodies_clear_m`), the walker's (`keypoints_clear_of_walker`), the kneeling pose
//!   (`kneeling_carer`), its turn (`kneel_turned`) and her axis (`body_axis`). Where a G carer kneels it draws
//!   itself (its `kneel_point`: an angle off her axis at a distance of the set's design), as the G sets' scripts
//!   were pinned; a later set may take its points from `beside_her_chest`.

use std::collections::BTreeMap;
use vigil_contract::{PersonFrame, Posture};
use vigil_core::state::{PersonState, Role};
use vigil_nav::shape::Rect;
use vigil_nav::Pose2;

/// A carer kneeling beside someone: drawn sitting (the contract has no kneeling posture), true state Kneeling,
/// which plays the staff clip `KneelToHelp` (vigil-body rig.rs).
pub const KNEEL_POSE: (Posture, PersonState) = (Posture::Sitting, PersonState::Kneeling);
/// A carer standing beside someone: the staff clip `StandingUpright` (vigil-body rig.rs).
pub const STAND_POSE: (Posture, PersonState) = (Posture::Standing, PersonState::Standing);
/// A carer walking: the staff clip `WalkingBrisk` (vigil-body rig.rs).
pub const WALK_POSE: (Posture, PersonState) = (Posture::Walking, PersonState::Walking);

/// Two people's bones keep at least this far apart: the least 3-D distance between one body's legs
/// (`LEG_SEGMENTS`) and the other's body (`BODY_SEGMENTS`), both ways, in the pose the renderer draws for each
/// (`bodies_clear_m`) [D: about two limbs' half-thicknesses, a thigh's 0.08 m and a forearm's 0.04 m, so bodies
/// this far apart at their bones' centre lines touch at most; the perception lab's Amendment 2, A2.1].
pub const BODY_CLEAR_M: f32 = 0.12;
/// A kneeling carer's yaw, off facing her, degrees: the first of these at which every rule holds (never turned
/// away from her by more than a right angle) [D: the lab's Amendment 2, A2.1].
pub const KNEEL_TURNS_DEG: [f32; 13] = [0.0, 15.0, -15.0, 30.0, -30.0, 45.0, -45.0, 60.0, -60.0, 75.0, -75.0, 90.0, -90.0];
/// How far every limb of a kneeling carer keeps from the walls, the furniture, the walker and the robot on the
/// floor plan, m [D: a thigh's half-thickness, 0.08 m, the larger of the two limb half-thicknesses `BODY_CLEAR_M`
/// is built from: a limb whose centre line keeps this far out of a solid does not reach into it].
pub const LIMB_MARGIN_M: f32 = 0.08;
/// How far outside the walker's footprint (`footprint::aid_rect`) every keypoint of a body keeps on the floor
/// plan, m: the limb margin (`LIMB_MARGIN_M`; a keypoint lies on its bone's centre line). The perception lab's
/// rule on every frame of a G script (its Amendment 2, A2.1.9); the kneeling carer's limbs keep it too
/// (`KneelScene::blocker`).
pub const WALKER_MARGIN_M: f32 = LIMB_MARGIN_M;
/// The kneel points tried out from her chest joint, this far apart, m; the nearest one step out [D: 5 cm, finer
/// than a limb's thickness (twice `LIMB_MARGIN_M`)].
pub const KNEEL_STEP_M: f32 = 0.05;
/// The directions a kneel point is tried in from her chest joint, on each side: the line across her body (0°),
/// then turned off it toward her head (+) or her feet (−), degrees [D: beside her chest is within 45° of across
/// it, the space by her upper body; 15° steps as `KNEEL_TURNS_DEG`'s].
pub const KNEEL_OFF_DEG: [f32; 7] = [0.0, 15.0, -15.0, 30.0, -30.0, 45.0, -45.0];
/// The farthest kneel point tried from her chest joint, m [D: past any arm's reach (`arm_m`) of the rig's
/// figures; the reach rule ends the search before it].
pub const KNEEL_FARTHEST_M: f32 = 1.2;
/// Her chest joint lies at least this far from her pelvis on the floor plan for `body_axis` to read her body's
/// axis from it, m [D].
pub const AXIS_MIN_M: f32 = 0.05;

/// A body's segments as pairs of its keypoints (vigil-body `KEYPOINTS` order: 0 head, 1 neck, 2-3 shoulders,
/// 4-5 elbows, 6-7 wrists, 8-9 hips, 10-11 knees, 12-13 ankles): head to neck, neck to each shoulder and hip,
/// the arms, hip to hip, the legs.
pub const BODY_SEGMENTS: [(usize, usize); 14] = [(0, 1), (1, 2), (1, 3), (2, 4), (4, 6), (3, 5), (5, 7), (1, 8), (1, 9), (8, 9), (8, 10), (10, 12), (9, 11), (11, 13)];
/// The legs' segments: hip to hip, hip to knee, knee to ankle.
pub const LEG_SEGMENTS: [(usize, usize); 5] = [(8, 9), (8, 10), (10, 12), (9, 11), (11, 13)];

/// The least distance between segments p1q1 and p2q2 in space (Ericson, Real-Time Collision Detection, 5.1.9).
pub fn segment_distance(p1: [f64; 3], q1: [f64; 3], p2: [f64; 3], q2: [f64; 3]) -> f64 {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (d1, d2, r) = (sub(q1, p1), sub(q2, p2), sub(p1, p2));
    let (a, e, f) = (dot(d1, d1), dot(d2, d2), dot(d2, r));
    const EPS: f64 = 1e-12;
    let (s, t) = if a <= EPS && e <= EPS {
        (0.0, 0.0)
    } else if a <= EPS {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = dot(d1, r);
        if e <= EPS {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = dot(d1, d2);
            let denom = a * e - b * b;
            let s = if denom > EPS { ((b * f - c * e) / denom).clamp(0.0, 1.0) } else { 0.0 };
            let t = (b * s + f) / e;
            if t < 0.0 {
                ((-c / a).clamp(0.0, 1.0), 0.0)
            } else if t > 1.0 {
                (((b - c) / a).clamp(0.0, 1.0), 1.0)
            } else {
                (s, t)
            }
        }
    };
    let c1 = [p1[0] + d1[0] * s, p1[1] + d1[1] * s, p1[2] + d1[2] * s];
    let c2 = [p2[0] + d2[0] * t, p2[1] + d2[1] * t, p2[2] + d2[2] * t];
    let d = sub(c1, c2);
    dot(d, d).sqrt()
}

/// A person's keypoints in space, in the pose the renderer draws for the frame (vigil-optics
/// `mannequin::keypoints`).
pub fn joints(p: &PersonFrame) -> [[f64; 3]; 14] {
    vigil_optics::mannequin::keypoints(p).map(|v| [v.x, v.y, v.z])
}

/// The least 3-D distance between `a`'s legs and `b`'s body, and `b`'s legs and `a`'s body, m.
pub fn bodies_clear_m(a: &PersonFrame, b: &PersonFrame) -> f32 {
    joints_clear_m(&joints(a), &joints(b))
}

/// `bodies_clear_m` on two bodies' keypoints.
pub fn joints_clear_m(ja: &[[f64; 3]; 14], jb: &[[f64; 3]; 14]) -> f32 {
    let legs_to = |l: &[[f64; 3]; 14], o: &[[f64; 3]; 14]| {
        LEG_SEGMENTS.iter().flat_map(|&(i, j)| BODY_SEGMENTS.iter().map(move |&(k, m)| segment_distance(l[i], l[j], o[k], o[m]))).fold(f64::INFINITY, f64::min)
    };
    legs_to(ja, jb).min(legs_to(jb, ja)) as f32
}

/// Whether every keypoint `j` lies at least `margin` outside `r` on the floor plan.
fn keypoints_clear(j: &[[f64; 3]; 14], r: &Rect, margin: f32) -> bool {
    j.iter().all(|k| r.disc_gap([k[0] as f32, k[1] as f32], margin) >= 0.0)
}

/// Whether every keypoint of `p` (`joints`, knees and ankles among them, in the pose drawn for its frame) lies at
/// least `WALKER_MARGIN_M` outside the walker's footprint at `w` on the floor plan.
pub fn keypoints_clear_of_walker(p: &PersonFrame, w: Pose2) -> bool {
    keypoints_clear(&joints(p), &crate::footprint::aid_rect(w), WALKER_MARGIN_M)
}

/// The least floor-plan distance from any keypoint of `p` (`joints`) to the walker's footprint at `w`, m: negative
/// inside it.
pub fn keypoints_walker_gap_m(p: &PersonFrame, w: Pose2) -> f32 {
    let rect = crate::footprint::aid_rect(w);
    joints(p).iter().map(|k| rect.disc_gap([k[0] as f32, k[1] as f32], 0.0)).fold(f32::INFINITY, f32::min)
}

/// A carer `id` kneeling at `pos`, turned `yaw` (`KNEEL_POSE`).
pub fn kneeling_carer(id: &str, pos: [f32; 2], yaw: f32) -> PersonFrame {
    carer_in(id, KNEEL_POSE, pos, yaw)
}

/// A carer `id` in `pose` (posture, true state) at `pos`, turned `yaw`.
pub fn carer_in(id: &str, pose: (Posture, PersonState), pos: [f32; 2], yaw: f32) -> PersonFrame {
    PersonFrame {
        id: id.into(),
        role: Role::Staff,
        position: pos,
        yaw_rad: yaw,
        support_height_m: 0.0,
        posture: pose.0,
        truth_state: pose.1,
        breath_m: 0.0,
        breath_abdomen_m: 0.0,
        lying_side: Default::default(),
        duvet: Default::default(),
        body: None,
    }
}

/// The yaw that faces `toward` from `pos`.
pub fn facing(pos: [f32; 2], toward: [f32; 2]) -> f32 {
    (toward[1] - pos[1]).atan2(toward[0] - pos[0])
}

/// Carer `id` kneeling at `q`, facing `toward` turned by the first of `KNEEL_TURNS_DEG` at which they keep
/// `BODY_CLEAR_M` from every pose of `her` (`bodies_clear_m`) and `ok` holds; with that turn, degrees. None if
/// no turn does.
pub fn kneel_turned_by(id: &str, q: [f32; 2], toward: [f32; 2], her: &[PersonFrame], ok: impl Fn(&PersonFrame) -> bool) -> Option<(PersonFrame, f32)> {
    let face = facing(q, toward);
    KNEEL_TURNS_DEG
        .iter()
        .map(|&t| (kneeling_carer(id, q, face + t.to_radians()), t))
        .find(|(k, _)| her.iter().all(|h| bodies_clear_m(k, h) >= BODY_CLEAR_M) && ok(k))
}

/// The lab's kneel at a drawn point: carer "staff-1" kneeling at `q`, facing her pelvis (`her.position`), turned
/// as `kneel_turned_by` turns, with no other rule (the lab checks its floor itself). None if no turn clears her.
pub fn kneel_turned(q: [f32; 2], her: &PersonFrame) -> Option<PersonFrame> {
    kneel_turned_by("staff-1", q, her.position, std::slice::from_ref(her), |_| true).map(|(k, _)| k)
}

/// Her chest joint (the rig's `spine_03` head) on the floor plan, and her body's axis there, a unit vector, in
/// the pose the renderer draws for her (vigil-body's still pose of her state when the frame has none):
/// - from her pelvis (`position`) to her chest joint;
/// - where that joint lies within `AXIS_MIN_M` of her pelvis on the plan (seated upright on the floor, the chest
///   above the pelvis), from the midpoint of her ankle joints (the `foot_l` and `foot_r` heads) to her pelvis:
///   away from her legs, as the chest lies from the pelvis lying down.
///
/// Refused if neither is `AXIS_MIN_M` long.
pub fn chest_and_axis(p: &PersonFrame) -> Result<([f32; 2], [f32; 2]), String> {
    let body = vigil_body::body_of(p);
    let posed = vigil_body::evaluate(vigil_body::library(), vigil_body::rig::Lod::Lod0, p, &body).map_err(|e| format!("{}: {e:?}", p.id))?;
    let joint = |b: &str| posed.bone_head(b).ok_or(format!("{}: no joint {b}", p.id));
    let unit = |d: [f32; 2]| {
        let n = d[0].hypot(d[1]);
        (n >= AXIS_MIN_M).then(|| [d[0] / n, d[1] / n])
    };
    let c = joint("spine_03")?;
    let chest = [c[0], c[1]];
    if let Some(u) = unit([c[0] - p.position[0], c[1] - p.position[1]]) {
        return Ok((chest, u));
    }
    let (l, r) = (joint("foot_l")?, joint("foot_r")?);
    let m = [(l[0] + r[0]) / 2.0, (l[1] + r[1]) / 2.0];
    let u = unit([p.position[0] - m[0], p.position[1] - m[1]])
        .ok_or(format!("{} in {:?}: neither the chest joint nor the ankles lie {AXIS_MIN_M} m from the pelvis on the floor plan", p.id, p.truth_state))?;
    Ok((chest, u))
}

/// Her body's axis on the floor plan (`chest_and_axis`).
pub fn body_axis(p: &PersonFrame) -> Result<[f32; 2], String> {
    chest_and_axis(p).map(|(_, u)| u)
}

/// A body's arm, shoulder to elbow to wrist, m: the longer of its two (the rig's bones, the same in every pose).
pub fn arm_m(j: &[[f64; 3]; 14]) -> f32 {
    let d = |a: usize, b: usize| ((j[a][0] - j[b][0]).powi(2) + (j[a][1] - j[b][1]).powi(2) + (j[a][2] - j[b][2]).powi(2)).sqrt();
    (d(2, 4) + d(4, 6)).max(d(3, 5) + d(5, 7)) as f32
}

/// The least distance on the floor plan from `a`'s shoulder joints to `b`'s, m (the reach rule: the height
/// between them is not counted, one bends at the waist to reach down).
pub fn shoulders_m(a: &[[f64; 3]; 14], b: &[[f64; 3]; 14]) -> f32 {
    let d = |p: [f64; 3], q: [f64; 3]| (p[0] - q[0]).hypot(p[1] - q[1]);
    [2, 3].iter().flat_map(|&i| [2, 3].iter().map(move |&k| d(a[i], b[k]))).fold(f64::INFINITY, f64::min) as f32
}

/// What a kneeling carer keeps clear of on the floor plan, in the frame the people are in: the walls between
/// their doors and the furniture by name (vigil-world `footprint::named_obstacles`, and any door leaf at its
/// angle), the walkers, and the robots' bases (discs of their radius, vigil-hw).
#[derive(Clone, Debug, Default)]
pub struct KneelScene {
    pub obstacles: Vec<(String, Rect)>,
    pub walkers: Vec<Pose2>,
    pub robots: Vec<[f32; 2]>,
}

/// The robot's base radius, m (vigil-hw `RobotDesign`).
pub fn robot_radius_m() -> f32 {
    vigil_hw::RobotDesign::DEFAULT.base_radius as f32
}

impl KneelScene {
    /// The first thing a body with keypoints `j` comes within `LIMB_MARGIN_M` of on the floor plan, by name ("the
    /// walker", "the robot", or an obstacle's): every keypoint (`keypoints_clear`, the walker's rule) and each
    /// segment of `BODY_SEGMENTS` as a capsule of that radius (a thick segment and a disc at each end; a
    /// rectangle's gap by separating axes is never more than its distance, so a capsule found clear is clear).
    /// None: clear of everything.
    pub fn blocker(&self, j: &[[f64; 3]; 14]) -> Option<String> {
        let plan = |k: usize| [j[k][0] as f32, j[k][1] as f32];
        let m = LIMB_MARGIN_M;
        let into = |r: &Rect| !keypoints_clear(j, r, m) || BODY_SEGMENTS.iter().any(|&(a, b)| Rect::segment(plan(a), plan(b), 2.0 * m).gap(r) < 0.0);
        if self.walkers.iter().any(|&w| into(&crate::footprint::aid_rect(w))) {
            return Some("the walker".into());
        }
        if self.robots.iter().any(|&c| BODY_SEGMENTS.iter().any(|&(a, b)| vigil_nav::geom::segment_distance(c, plan(a), plan(b)) < robot_radius_m() + m)) {
            return Some("the robot".into());
        }
        self.obstacles.iter().find(|(_, r)| into(r)).map(|(n, _)| n.clone())
    }

    /// The first thing that stands between floor points `a` and `b`, by name as `blocker` names it: the walker,
    /// the robot or an obstacle the line from `a` to `b` crosses on the floor plan. None: nothing between.
    pub fn between(&self, a: [f32; 2], b: [f32; 2]) -> Option<String> {
        let line = Rect::segment(a, b, 0.0);
        if self.walkers.iter().any(|&w| line.gap(&crate::footprint::aid_rect(w)) < 0.0) {
            return Some("the walker".into());
        }
        if self.robots.iter().any(|&c| vigil_nav::geom::segment_distance(c, a, b) < robot_radius_m()) {
            return Some("the robot".into());
        }
        self.obstacles.iter().find(|(_, r)| line.gap(r) < 0.0).map(|(n, _)| n.clone())
    }
}

/// Where a carer kneels (`kneel_point`).
#[derive(Clone, Debug, PartialEq)]
pub struct Kneel {
    /// The carer kneeling there, in the pose the renderer draws.
    pub carer: PersonFrame,
    /// Her chest joint on the floor plan.
    pub chest: [f32; 2],
    /// The point's distance from her chest joint, m, its side: +1 to her body axis's left (counter-clockwise),
    /// −1 to its right, and its direction off the line across her body, degrees (one of `KNEEL_OFF_DEG`; + toward
    /// her head).
    pub out_m: f32,
    pub side: f32,
    pub off_deg: f32,
    /// The turn off facing her chest, degrees (one of `KNEEL_TURNS_DEG`).
    pub turn_deg: f32,
    /// The least of `bodies_clear_m` over her poses there, m.
    pub clear_m: f32,
    /// The points tried before it, each with what refused it (as `NoKneel::points`): the search's order.
    pub before: Vec<Refused>,
}

/// A point the search refused: its distance from her chest joint, m, its side and direction (as `Kneel`'s), and
/// what refused it.
#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    pub out_m: f32,
    pub side: f32,
    pub off_deg: f32,
    pub why: String,
}

/// No point beside her chest keeps every rule (`kneel_point`): the points tried and, for each, what refused its
/// last turn, counted by name ("her body (LyingOnFloor)", naming the pose of hers it came within `BODY_CLEAR_M`
/// of, "out of reach of her shoulders", "the walker", "the robot", an obstacle's id, any of those three "between
/// them", or the caller's reason).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoKneel {
    pub tried: usize,
    pub refused: BTreeMap<String, usize>,
    /// Each point tried, in order, and what refused it.
    pub points: Vec<Refused>,
    /// Her pose could not be read (`chest_and_axis`).
    pub pose: Option<String>,
}

impl NoKneel {
    fn refuse(&mut self, p: &Tried, why: String) {
        self.tried += 1;
        *self.refused.entry(why.clone()).or_default() += 1;
        self.points.push(Refused { out_m: p.out_m, side: p.side, off_deg: p.off_deg, why });
    }

    /// "no point beside her chest in N tried: n her body (LyingOnFloor), m the walker, …".
    pub fn line(&self) -> String {
        if let Some(e) = &self.pose {
            return format!("no point beside her chest: her pose: {e}");
        }
        let why: Vec<String> = self.refused.iter().map(|(k, n)| format!("{n} {k}")).collect();
        format!("no point beside her chest in {} tried: {}", self.tried, why.join(", "))
    }
}

/// What a carer posed as `k` breaks first, as `beside_her_chest` checks a point: something in `scene` between
/// them and the chest joint of her first pose ("the walker between them", `KneelScene::between`), then
/// `BODY_CLEAR_M` from a pose of `her` ("her body (LyingOnFloor)", naming the pose), then a limb's
/// `LIMB_MARGIN_M` from `scene` (`KneelScene::blocker`). Ok: the least of `bodies_clear_m` over her poses, m.
pub fn kneel_breaks(k: &PersonFrame, her: &[PersonFrame], scene: &KneelScene) -> Result<f32, String> {
    let Some(first) = her.first() else {
        return Err("no pose of hers given".into());
    };
    let (chest, _) = chest_and_axis(first).map_err(|e| format!("her pose: {e}"))?;
    if let Some(b) = scene.between(k.position, chest) {
        return Err(format!("{b} between them"));
    }
    let hers: Vec<(PersonState, [[f64; 3]; 14])> = her.iter().map(|h| (h.truth_state, joints(h))).collect();
    breaks_j(&joints(k), &hers, scene)
}

/// `kneel_breaks` on keypoints.
fn breaks_j(jk: &[[f64; 3]; 14], hers: &[(PersonState, [[f64; 3]; 14])], scene: &KneelScene) -> Result<f32, String> {
    let mut least = f32::INFINITY;
    for (state, jh) in hers {
        let c = joints_clear_m(jk, jh);
        if c < BODY_CLEAR_M {
            return Err(format!("her body ({state:?})"));
        }
        least = least.min(c);
    }
    match scene.blocker(jk) {
        Some(b) => Err(b),
        None => Ok(least),
    }
}

/// Where carer `id`, at `from`, kneels beside her on the floor (`beside_her_chest` in `KNEEL_POSE`, within reach
/// of her shoulders).
pub fn kneel_point(id: &str, her: &[PersonFrame], from: [f32; 2], scene: &KneelScene, reach: impl FnMut([f32; 2], f32) -> Result<(), String>) -> Result<Kneel, NoKneel> {
    beside_her_chest(id, KNEEL_POSE, true, her, from, scene, reach)
}

/// Where carer `id`, kneeling at `from`, stands out of the way of every pose in `her` (`beside_her_chest` in
/// `STAND_POSE`, out to `KNEEL_FARTHEST_M`): for her to sit up where she lies.
pub fn stand_aside_point(id: &str, her: &[PersonFrame], from: [f32; 2], scene: &KneelScene, reach: impl FnMut([f32; 2], f32) -> Result<(), String>) -> Result<Kneel, NoKneel> {
    beside_her_chest(id, STAND_POSE, false, her, from, scene, reach)
}

/// A point `beside_her_chest` tries: its distance out from her chest joint, m, its side and direction (as
/// `Kneel`'s), the point, and whether the carer there, facing her chest, reaches her shoulders (always, with no
/// reach rule).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tried {
    pub out_m: f32,
    pub side: f32,
    pub off_deg: f32,
    pub at: [f32; 2],
    pub in_reach: bool,
}

/// Every point `beside_her_chest` tries, in its order, for carer `id` in `pose` at `from` (her chest joint and
/// axis from `her`): from `KNEEL_STEP_M` out from her chest joint in steps of it to `KNEEL_FARTHEST_M`, nearest
/// first; at each distance the side nearer `from` first (by the points on the line across her body); on each
/// side each direction of `KNEEL_OFF_DEG` in its order, off the line across her body toward her head (+) or her
/// feet (−). With `within_reach`, up to the first distance where at no point the carer's shoulders, facing her
/// chest, are within their arm (`arm_m`) of hers (`shoulders_m`). Her chest joint and the points, or why her pose
/// cannot be read.
pub fn search_order(id: &str, pose: (Posture, PersonState), within_reach: bool, her: &PersonFrame, from: [f32; 2]) -> Result<([f32; 2], Vec<Tried>), String> {
    let (chest, u) = chest_and_axis(her)?;
    let hers = joints(her);
    let at = |side: f32, off_deg: f32, d: f32| {
        let (s, c) = off_deg.to_radians().sin_cos();
        // Across her body on `side`, turned toward her head (along u) by the offset.
        let dir = [-side * u[1] * c + u[0] * s, side * u[0] * c + u[1] * s];
        [chest[0] + d * dir[0], chest[1] + d * dir[1]]
    };
    let mut out = Vec::new();
    for k in 1..=(KNEEL_FARTHEST_M / KNEEL_STEP_M).round() as usize {
        let d = KNEEL_STEP_M * k as f32;
        let near = if vigil_nav::geom::dist(at(1.0, 0.0, d), from) <= vigil_nav::geom::dist(at(-1.0, 0.0, d), from) { 1.0 } else { -1.0 };
        let mut in_reach_here = false;
        for side in [near, -near] {
            for off_deg in KNEEL_OFF_DEG {
                let q = at(side, off_deg, d);
                // The reach rule, facing her chest: the bones' lengths do not turn with the carer.
                let facing_her = joints(&carer_in(id, pose, q, facing(q, chest)));
                let in_reach = !within_reach || shoulders_m(&facing_her, &hers) <= arm_m(&facing_her);
                in_reach_here |= in_reach;
                out.push(Tried { out_m: d, side, off_deg, at: q, in_reach });
            }
        }
        if !in_reach_here {
            break;
        }
    }
    Ok((chest, out))
}

/// Where carer `id`, at `from`, in `pose`, goes beside her on the floor: the first point of `search_order`
/// (`her[0]`, the pose she is in now) within reach where the carer faces her chest, or is turned by the first of
/// `KNEEL_TURNS_DEG` at which every rule holds (`kneel_breaks`):
/// - they keep `BODY_CLEAR_M` from every pose in `her` (those she takes while the carer is there);
/// - every limb keeps `LIMB_MARGIN_M` from everything in `scene`;
///
/// where nothing in `scene` stands between the point and her chest joint (`KneelScene::between`: a carer
/// beyond a wall, the bed or the walker from her is not beside her), and `reach(point, yaw)` is Ok (the caller's
/// own test of the point and the carer's yaw there, e.g. a walk there; its Err is the point's reason). A point no
/// turn clears is refused for what the facing pose breaks.
pub fn beside_her_chest(
    id: &str,
    pose: (Posture, PersonState),
    within_reach: bool,
    her: &[PersonFrame],
    from: [f32; 2],
    scene: &KneelScene,
    mut reach: impl FnMut([f32; 2], f32) -> Result<(), String>,
) -> Result<Kneel, NoKneel> {
    let mut no = NoKneel::default();
    let Some(now) = her.first() else {
        no.pose = Some("no pose given".into());
        return Err(no);
    };
    let (chest, points) = search_order(id, pose, within_reach, now, from).map_err(|e| NoKneel { pose: Some(e), ..NoKneel::default() })?;
    let hers: Vec<(PersonState, [[f64; 3]; 14])> = her.iter().map(|h| (h.truth_state, joints(h))).collect();
    for p in points {
        let q = p.at;
        if !p.in_reach {
            no.refuse(&p, "out of reach of her shoulders".into());
            continue;
        }
        if let Some(b) = scene.between(q, chest) {
            no.refuse(&p, format!("{b} between them"));
            continue;
        }
        let mut facing_why = None;
        let found = KNEEL_TURNS_DEG.iter().find_map(|&t| {
            let c = carer_in(id, pose, q, facing(q, chest) + t.to_radians());
            match breaks_j(&joints(&c), &hers, scene) {
                Ok(clear) => Some((c, t, clear)),
                Err(why) => {
                    facing_why.get_or_insert(why);
                    None
                }
            }
        });
        let Some((carer, turn_deg, clear_m)) = found else {
            no.refuse(&p, facing_why.unwrap_or_default());
            continue;
        };
        if let Err(why) = reach(q, carer.yaw_rad) {
            no.refuse(&p, why);
            continue;
        }
        return Ok(Kneel { carer, chest, out_m: p.out_m, side: p.side, off_deg: p.off_deg, turn_deg, clear_m, before: no.points });
    }
    Err(no)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lying(pos: [f32; 2], yaw: f32) -> PersonFrame {
        PersonFrame {
            id: "resident-1".into(),
            role: Role::Resident,
            position: pos,
            yaw_rad: yaw,
            support_height_m: 0.0,
            posture: Posture::OnFloor,
            truth_state: PersonState::LyingOnFloor,
            breath_m: 0.0,
            breath_abdomen_m: 0.0,
            lying_side: Default::default(),
            duvet: Default::default(),
            body: None,
        }
    }

    fn sitting_up(p: &PersonFrame) -> PersonFrame {
        PersonFrame { posture: Posture::Sitting, truth_state: PersonState::SittingOnFloor, yaw_rad: p.yaw_rad - std::f32::consts::FRAC_PI_2, ..p.clone() }
    }

    /// The search order (`search_order`) at her in the open: from 0.05 m out in 0.05 m steps; at each distance
    /// the side nearer the carer first, and on each side the line across her body through her chest joint, then
    /// each direction of `KNEEL_OFF_DEG` off it (+ toward her head); within reach, it stops at the first distance
    /// with no point in reach.
    #[test]
    fn the_search_goes_out_from_her_chest_the_near_side_first() {
        let her = lying([0.0, 0.0], 0.0);
        let (chest, u) = chest_and_axis(&her).unwrap();
        let (c, order) = search_order("staff-1", KNEEL_POSE, true, &her, [0.0, -2.0]).unwrap();
        assert_eq!(c, chest);
        let per = 2 * KNEEL_OFF_DEG.len();
        for (i, p) in order.iter().enumerate() {
            assert!((p.out_m - KNEEL_STEP_M * (i / per + 1) as f32).abs() < 1e-5);
            assert_eq!(p.side, if i % per < KNEEL_OFF_DEG.len() { -1.0 } else { 1.0 }, "from below her: her right first");
            assert_eq!(p.off_deg, KNEEL_OFF_DEG[i % KNEEL_OFF_DEG.len()]);
            let d = [p.at[0] - chest[0], p.at[1] - chest[1]];
            // Along her axis (toward her head) the sine of the direction's turn, across it on its side the cosine.
            let (along, across) = ((d[0] * u[0] + d[1] * u[1]) / p.out_m, p.side * (d[1] * u[0] - d[0] * u[1]) / p.out_m);
            let (s, c) = p.off_deg.to_radians().sin_cos();
            assert!((along - s).abs() < 1e-4 && (across - c).abs() < 1e-4 && (d[0].hypot(d[1]) - p.out_m).abs() < 1e-5, "{p:?}");
        }
        let last = &order[order.len() - per..];
        assert!(last.iter().all(|p| !p.in_reach) && order[..order.len() - per].chunks(per).all(|c| c.iter().any(|p| p.in_reach)));
        let (_, all) = search_order("staff-1", STAND_POSE, false, &her, [0.0, -2.0]).unwrap();
        assert_eq!(all.len(), per * (KNEEL_FARTHEST_M / KNEEL_STEP_M).round() as usize);
        println!("within reach to {:.2} m out", order[order.len() - per - 1].out_m);
    }

    /// Every rule at the point chosen, checked apart from `beside_her_chest`: a point of the search in reach that
    /// the caller's test (`walk_ok`) passes, the first turn that keeps every rule (so a turn only where facing her
    /// breaks one), and every point before it in the search refused.
    fn holds_every_rule(k: &Kneel, pose: (Posture, PersonState), within_reach: bool, her: &[PersonFrame], from: [f32; 2], scene: &KneelScene, walk_ok: &dyn Fn([f32; 2]) -> bool) {
        let (chest, order) = search_order("staff-1", pose, within_reach, &her[0], from).unwrap();
        let first_turn = |q: [f32; 2]| KNEEL_TURNS_DEG.iter().copied().find(|&t| kneel_breaks(&carer_in("staff-1", pose, q, facing(q, chest) + t.to_radians()), her, scene).is_ok());
        let i = order.iter().position(|p| (p.out_m - k.out_m).abs() < 1e-4 && p.side == k.side && p.off_deg == k.off_deg).expect("a point of the search");
        let q = order[i].at;
        assert!(vigil_nav::geom::dist(q, k.carer.position) < 1e-5 && order[i].in_reach, "{k:?}");
        assert_eq!(first_turn(q), Some(k.turn_deg), "the first turn that keeps every rule");
        if k.turn_deg != 0.0 {
            assert!(kneel_breaks(&carer_in("staff-1", pose, q, facing(q, chest)), her, scene).is_err(), "turned only where facing her breaks a rule");
        }
        assert!(k.clear_m >= BODY_CLEAR_M && scene.blocker(&joints(&k.carer)).is_none() && scene.between(q, chest).is_none() && walk_ok(q));
        for p in &order[..i] {
            assert!(!p.in_reach || scene.between(p.at, chest).is_some() || first_turn(p.at).is_none() || !walk_ok(p.at), "{:?} comes before {q:?} and keeps every rule", p.at);
        }
        assert_eq!(k.before.len(), i);
    }

    /// The segment distance: crossing, parallel, skew and end-to-end segments, and a point (a zero-length one).
    /// (Moved here with the function from the perception lab's g.rs, #254.)
    #[test]
    fn the_segment_distance_is_the_least_between_two_segments() {
        use segment_distance as d;
        let close = |a: f64, b: f64| (a - b).abs() < 1e-12;
        assert!(close(d([0., 0., 0.], [2., 0., 0.], [1., -1., 0.], [1., 1., 0.]), 0.0), "crossing");
        assert!(close(d([0., 0., 0.], [2., 0., 0.], [0., 0.3, 0.], [2., 0.3, 0.]), 0.3), "parallel");
        assert!(close(d([0., 0., 0.], [2., 0., 0.], [1., -1., 0.5], [1., 1., 0.5]), 0.5), "skew, one above the other");
        assert!(close(d([0., 0., 0.], [1., 0., 0.], [2., 0., 0.], [3., 0., 0.]), 1.0), "end to end on one line");
        assert!(close(d([0., 0., 0.], [0., 0., 0.], [3., 4., 0.], [3., 4., 0.]), 5.0), "two points");
        assert!(close(d([0., 0., 0.], [2., 0., 0.], [1., 2., 0.], [1., 2., 0.]), 2.0), "a point over a segment");
        assert!(close(d([0., 0., 0.], [1., 0., 0.], [2., 1., 0.], [3., 1., 0.]), 2f64.sqrt()), "nearest at the ends");
    }

    /// The walker's rule: the walker brought in towards her 1 cm at a time, her body is clear of it while its least
    /// keypoint gap (`keypoints_walker_gap_m`) is `WALKER_MARGIN_M` or more, and not once it is less, though still
    /// outside the footprint; on her chest the gap is negative.
    #[test]
    fn the_walker_rule_reads_every_keypoint() {
        let her = lying([0.0, 0.0], 0.0);
        let (mut within_margin, mut clear) = (0, 0);
        for i in 0..=200 {
            let w = Pose2 { x: 0.0, y: 2.0 - 0.01 * i as f32, yaw: 0.0 };
            let gap = keypoints_walker_gap_m(&her, w);
            assert_eq!(keypoints_clear_of_walker(&her, w), gap >= WALKER_MARGIN_M, "walker at y {}: gap {gap}", w.y);
            within_margin += usize::from(gap > 0.0 && gap < WALKER_MARGIN_M);
            clear += usize::from(gap >= WALKER_MARGIN_M);
        }
        assert!(clear > 0 && within_margin > 0, "{clear} clear, {within_margin} within the margin");
        let (chest, _) = chest_and_axis(&her).unwrap();
        assert!(keypoints_walker_gap_m(&her, Pose2 { x: chest[0], y: chest[1], yaw: 0.0 }) < 0.0);
    }

    /// A resident lying in the open (the `LyingOnFloor` clip: on her left side, her arms and knees in front of
    /// her, to her body axis's right): from either side and from beyond her head, the carer kneels at the first
    /// point of the search that keeps every rule (`holds_every_rule`). Printed (`--nocapture`): each kneel, the
    /// reach there and the points refused before it.
    #[test]
    fn in_the_open_the_carer_kneels_at_the_nearest_point_beside_her_chest_that_keeps_every_rule() {
        let her = lying([0.0, 0.0], 0.0);
        let (chest, u) = chest_and_axis(&her).unwrap();
        assert!(chest[0] > 0.1 && chest[1].abs() < 0.1 && u[0] > 0.99, "her chest along her yaw from her pelvis: {chest:?} {u:?}");
        for from in [[0.5, 2.0], [0.5, -2.0], [2.0, 0.2]] {
            let k = kneel_point("staff-1", std::slice::from_ref(&her), from, &KneelScene::default(), |_, _| Ok(())).unwrap();
            let jc = joints(&k.carer);
            println!(
                "from {from:?}: {:.2} m out on side {}, turned {}, clear {:.3} m, shoulders {:.2} m apart, arm {:.2} m; before: {:?}",
                k.out_m,
                k.side,
                k.turn_deg,
                k.clear_m,
                shoulders_m(&jc, &joints(&her)),
                arm_m(&jc),
                k.before
            );
            holds_every_rule(&k, KNEEL_POSE, true, std::slice::from_ref(&her), from, &KneelScene::default(), &|_| true);
        }
    }

    /// For her to sit up where she lies: from a kneel on her front, the carer stands aside at the first point of
    /// the search where, standing, they keep every rule with her lying and her sat up (`holds_every_rule`).
    /// Printed (`--nocapture`): the kneel and the point stood at.
    #[test]
    fn the_carer_stands_aside_for_her_to_sit_up_at_the_nearest_point_clear_of_both_her_poses() {
        let her = lying([0.0, 0.0], 0.0);
        let both = [her.clone(), sitting_up(&her)];
        let k = kneel_point("staff-1", std::slice::from_ref(&her), [0.5, -2.0], &KneelScene::default(), |_, _| Ok(())).unwrap();
        let aside = stand_aside_point("staff-1", &both, k.carer.position, &KneelScene::default(), |_, _| Ok(())).unwrap();
        println!("kneeling {:.2} m out on side {}; stands aside {:.2} m out on side {}, turned {}, clear {:.3} m", k.out_m, k.side, aside.out_m, aside.side, aside.turn_deg, aside.clear_m);
        holds_every_rule(&aside, STAND_POSE, false, &both, k.carer.position, &KneelScene::default(), &|_| true);
        assert_eq!(aside.carer.truth_state, PersonState::Standing);
    }

    /// A wall, the walker or the robot where the carer would kneel in the open: they kneel elsewhere, by every
    /// rule (`holds_every_rule`). Walls at her on both sides: no point, said with what refused each one tried
    /// (the points beyond a wall, though within reach of her shoulders across it, for the wall between them);
    /// the caller's refusal is counted by its reason.
    #[test]
    fn a_blocked_point_sends_the_carer_to_the_next_and_no_free_point_is_said() {
        let her = lying([0.0, 0.0], 0.0);
        let poses = std::slice::from_ref(&her);
        let from = [0.0, 2.0];
        let open = kneel_point("staff-1", poses, from, &KneelScene::default(), |_, _| Ok(())).unwrap();
        let q = open.carer.position;
        let wall_at = |y: f32| ("wall".to_string(), Rect { c: [0.0, y], yaw: 0.0, half: [3.0, 0.05] });
        for scene in [
            KneelScene { obstacles: vec![wall_at(q[1] + open.side * 0.15)], ..Default::default() },
            KneelScene { walkers: vec![Pose2 { x: q[0], y: q[1] + open.side * 0.2, yaw: 0.0 }], ..Default::default() },
            KneelScene { robots: vec![[q[0], q[1] + open.side * 0.25]], ..Default::default() },
        ] {
            assert!(scene.blocker(&joints(&open.carer)).is_some(), "the open kneel is blocked");
            let k = kneel_point("staff-1", poses, from, &scene, |_, _| Ok(())).unwrap_or_else(|no| panic!("{}", no.line()));
            holds_every_rule(&k, KNEEL_POSE, true, poses, from, &scene, &|_| true);
        }
        let boxed = KneelScene { obstacles: vec![wall_at(0.25), wall_at(-0.25)], ..Default::default() };
        let no = kneel_point("staff-1", poses, from, &boxed, |_, _| Ok(())).unwrap_err();
        assert!(no.tried > 0 && no.refused.values().sum::<usize>() == no.tried && no.points.len() == no.tried, "{no:?}");
        assert!(no.refused.keys().all(|k| k == "wall" || k == "wall between them" || k.starts_with("her body (") || k == "out of reach of her shoulders"), "{}", no.line());
        assert!(no.refused.contains_key("wall") && no.refused.contains_key("wall between them"), "{}", no.line());
        assert!(no.line().starts_with("no point beside her chest in "), "{}", no.line());
        let no = kneel_point("staff-1", poses, from, &KneelScene::default(), |_, _| Err("no walk there".into())).unwrap_err();
        assert!(no.refused.get("no walk there").is_some_and(|&n| n > 0), "{}", no.line());
    }

    /// At a doorway, as apt-3's bathroom door on the test nights: she lies with her chest in the opening, on the
    /// jamb's centre line, 3 cm past the wall's end, the wall at 45° to her body, toward her head on her right; her
    /// left (through the doorway) out of the carer's way (the caller refuses it, as a walk through her). The line
    /// across her body on her right crosses the wall's end, so nothing on it is beside her; turned off it toward
    /// her feet, the carer kneels beside her chest by every rule (`holds_every_rule`: every point before it, the
    /// line's among them, refused). Printed (`--nocapture`): the point.
    #[test]
    fn at_a_wall_end_by_her_chest_the_carer_kneels_off_the_line_across_her_body() {
        let her = lying([0.0, 0.0], 0.0);
        let poses = std::slice::from_ref(&her);
        let (chest, _) = chest_and_axis(&her).unwrap();
        let w = [std::f32::consts::FRAC_1_SQRT_2, -std::f32::consts::FRAC_1_SQRT_2];
        let c = [chest[0] + 1.03 * w[0], chest[1] + 1.03 * w[1]];
        let scene = KneelScene { obstacles: vec![("jamb".into(), Rect { c, yaw: -std::f32::consts::FRAC_PI_4, half: [1.0, 0.06] })], ..Default::default() };
        let from = [chest[0] + 0.4, chest[1] - 0.8];
        let left_refused = |q: [f32; 2]| if q[1] > chest[1] { Err("no walk there".to_string()) } else { Ok(()) };
        let k = kneel_point("staff-1", poses, from, &scene, |q, _| left_refused(q)).unwrap_or_else(|no| panic!("{}", no.line()));
        println!("{:.2} m out on side {}, {}° off the line across her body, turned {}, clear {:.3} m", k.out_m, k.side, k.off_deg, k.turn_deg, k.clear_m);
        assert!(k.side == -1.0 && k.off_deg < 0.0, "on her right, toward her feet: {k:?}");
        assert!(k.before.iter().any(|p| p.side == -1.0 && p.off_deg == 0.0 && p.why == "jamb between them"), "{:?}", k.before);
        holds_every_rule(&k, KNEEL_POSE, true, poses, from, &scene, &|q| left_refused(q).is_ok());
    }

    /// Facing her chest breaks a rule where a turn keeps them all: on her back, the first point out across her
    /// body where the carer kneeling there faces her clear of her body, with a wall just behind that kneel's
    /// farthest-back limb; `kneel_turned_by` turns the carer by the first turn the wall and her body allow, and
    /// the turned kneel keeps every rule. Printed (`--nocapture`): the point and the turn.
    #[test]
    fn a_facing_pose_that_breaks_a_rule_is_turned_off_facing_her() {
        let her = lying([0.0, 0.0], 0.0);
        let poses = [her.clone()];
        let (chest, _) = chest_and_axis(&her).unwrap();
        let q = search_order("staff-1", KNEEL_POSE, true, &her, [0.0, 2.0])
            .unwrap()
            .1
            .into_iter()
            .find(|p| p.side == 1.0 && p.off_deg == 0.0 && p.in_reach && kneel_breaks(&kneeling_carer("staff-1", p.at, facing(p.at, chest)), &poses, &KneelScene::default()).is_ok())
            .expect("a point on her back where the facing kneel clears her")
            .at;
        let jf = joints(&kneeling_carer("staff-1", q, facing(q, chest)));
        let back = jf.iter().map(|j| j[1] as f32).fold(f32::NEG_INFINITY, f32::max);
        let wall = KneelScene { obstacles: vec![("wall".into(), Rect { c: [0.0, back + LIMB_MARGIN_M + 0.04], yaw: 0.0, half: [3.0, 0.05] })], ..Default::default() };
        assert_eq!(kneel_breaks(&kneeling_carer("staff-1", q, facing(q, chest)), &poses, &wall), Err("wall".into()), "the facing kneel reaches the wall");
        let (k, t) = kneel_turned_by("staff-1", q, chest, &poses, |k| wall.blocker(&joints(k)).is_none()).expect("a turn clears the wall and her body");
        println!("at {q:?}, the back of the facing kneel at y {back:.2}: turned {t}");
        assert!(t != 0.0);
        let first = KNEEL_TURNS_DEG.iter().copied().find(|&d| kneel_breaks(&kneeling_carer("staff-1", q, facing(q, chest) + d.to_radians()), &poses, &wall).is_ok());
        assert_eq!(Some(t), first, "the first turn that keeps every rule");
        assert!(kneel_breaks(&k, &poses, &wall).is_ok());
        // The lab's kneel at a drawn point faces her pelvis when that clears her.
        let far = kneel_turned([0.0, 1.5], &her).expect("1.5 m off her side");
        assert!((far.yaw_rad - facing([0.0, 1.5], her.position)).abs() < 1e-6);
        assert!(kneel_turned(her.position, &her).is_none(), "on her pelvis no turn clears her");
    }
}
