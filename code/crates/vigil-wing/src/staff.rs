//! The night staff [D]: two care workers at the nurse station who take the
//! calls the wing's room nodes raise. Which alerts call them, and who is
//! called, is the product's decision on the home's commissioned dispatch
//! policy (vigil_care::dispatch; the demo home's file, vigil_world::demo_home):
//! the staff take each call from the room node's episode record
//! (`vigil_world::World::take_calls`). A call goes to the nearest free worker
//! (`NearestFree`) or to the first free one to acknowledge (`NotifyAll`), or
//! waits in a queue. Timings reuse vigil-world's staff model
//! (acknowledge on the staff app, prepare, walk at 1.1 m/s); the walk itself
//! is a planned path through the wing. With the resident they help a fallen
//! person up after the post-fall checks (NICE QS86), check a long bathroom
//! stay (opening the bathroom door fully at it, door.rs), or walk a
//! wanderer back, escorting along the resident's own path until the
//! resident is back in bed.
//!
//! What they do in the staff app are commands on the alarm episode the call
//! was raised for (its key, as the room node announced it); the room node
//! applies or refuses them (vigil_care::episode).
//!
//! A carer who sees their resident on the floor walks to a kneel point
//! beside her chest and kneels there (#254): "Kneel next to their chest"
//! (St John Ambulance, the primary survey's step 2; vigil-world `kneel`, the
//! one choice of the point and the pose). The walk goes round her body, the
//! walkers and the robots, and every step of it as drawn keeps the bodies
//! apart (`approach`, `too_near_on_the_walk`); the post-fall checks start once
//! they kneel. With no free point the call records that (`KneelRecord::
//! fallback`), they kneel where they stand, and the night's check fails
//! (story.rs `CARER_KNEEL`). The checks done, a carer in the way of her
//! sitting up where she lies first stands aside to a free point beside her
//! chest, clear of her lying and sat up (`make_room`, `SitUpRecord`;
//! `kneel::stand_aside_point`), and she sits up once they have; with no such
//! point the call records that too (`SitUpRecord::fallback`), they stay, and
//! the night's check fails.

use crate::layout::Wing;
use crate::plan::{carer_post_fall_checks, CarerError};
use crate::resident::{ResidentCtx, WingResident};
use std::collections::VecDeque;
use vigil_contract::{Assignment, PersonFrame};
use vigil_core::care::{EventKind, PostFallChecks, StaffActionKind};
use vigil_nav::geom::dist;
use vigil_nav::{plan, smooth, Grid, Pose2};
use vigil_nodes::msg::EpisodeKeyMsg;
use vigil_world::kneel::{self, KneelScene};
use vigil_world::staff::StaffTiming;
use vigil_world::walk::Walk;
use vigil_world::StaffCall;

/// Distance at which a walking staff member has reached a moving resident, metres.
const REACH_M: f32 = 1.0;
/// Re-plan towards a moving resident this often, seconds.
const REPLAN_S: f32 = 2.0;
/// Escort distance behind the resident, metres.
const ESCORT_BEHIND_M: f32 = 0.9;
/// Kneeling beside a fallen resident for the post-fall checks before moving
/// them, s [D: the duration]. The checks: "Do not move the resident before
/// checking for pain, loss of sensation (feeling), loss of movement in arms
/// and/or legs, and observe for swelling, visible injury and deformity"
/// (Care Inspectorate & NHS Scotland, Managing Falls and Fractures in Care
/// Homes for Older People, 2016, p. 79); the hospital equivalent is NICE
/// QS86 statement 4 (docs/RESIDENTS.md).
pub const POST_FALL_CHECKS_S: f32 = 60.0;
/// The last of a walk to a kneel point, from the people map's nearest free
/// cell to the point itself, at most this long, m [D: under half a stride;
/// the people map grows the walls and furniture by a standing body's
/// `BODY_RADIUS_M`, and a body kneeling, folded over its knees, may kneel
/// nearer them than that].
pub const KNEEL_STEP_IN_M: f32 = 0.30;
/// How many kneel points a carer chooses for one fall at most [D]: on
/// arriving at one they check it again (a robot may have driven into it on
/// the way) and choose again from where they stand.
pub const KNEEL_CHOICES: usize = 3;

/// Where a carer knelt for a fall (#254), wing frame: the point beside her
/// chest they chose (`vigil_world::kneel::kneel_point`) and walked to, or,
/// with no free point, that they knelt where they stood, and why.
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct KneelRecord {
    /// When they chose it, s.
    pub t: f32,
    pub staff: String,
    pub resident: String,
    /// Where the carer stood when they chose it.
    pub from: [f32; 2],
    /// Their yaw there.
    pub from_yaw: f32,
    /// The kneeling carer's pelvis and yaw.
    pub at: [f32; 2],
    pub yaw: f32,
    /// Her chest joint (none if her pose could not be read).
    pub chest: Option<[f32; 2]>,
    /// The point's distance from her chest, m, its side (+1 left of her
    /// body's axis, −1 right), its direction off the line across her body
    /// (+ toward her head; `kneel::KNEEL_OFF_DEG`) and the turn off facing her
    /// chest, degrees.
    pub out_m: f32,
    pub side: f32,
    pub off_deg: f32,
    pub turn_deg: f32,
    /// The least clearance between the bodies there over her poses, m (`kneel::bodies_clear_m`).
    pub clear_m: f32,
    /// The walk there, m.
    pub walk_m: f32,
    /// When they knelt there, s; None while walking there, or if they chose again before.
    pub knelt_t: Option<f32>,
    /// Given up on arriving there, and why (they chose again from where they stood).
    pub given_up: Option<String>,
    /// No free point: the refusals (`kneel::NoKneel::line`); they knelt where they stood.
    pub fallback: Option<String>,
    /// The checks done, how the carer made room for her to sit up where she lay.
    pub sit_up: Option<SitUpRecord>,
}

/// How a kneeling carer made room for the resident to sit up where she lay
/// (#254), wing frame.
#[derive(Clone, Debug, PartialEq)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct SitUpRecord {
    /// When the checks were done and the carer chose, s.
    pub t: f32,
    /// Where they stood aside and their yaw there; None: they stayed
    /// kneeling, clear of her sat up kneeling and standing.
    pub aside: Option<([f32; 2], f32)>,
    /// That point's distance from her chest, m, its side and direction (as
    /// `KneelRecord`'s), and the turn off facing her chest, degrees; the least
    /// clearance between the bodies over her two poses, m; the walk there, m.
    pub out_m: f32,
    pub side: f32,
    pub off_deg: f32,
    pub turn_deg: f32,
    pub clear_m: f32,
    pub walk_m: f32,
    /// When she could sit up: they were out of her way, s.
    pub room_t: Option<f32>,
    /// No point to stand aside at: the refusals (`kneel::NoKneel::line`);
    /// she sat up with the carer where they knelt.
    pub fallback: Option<String>,
}

/// Where a point beside her chest is, for the run's output: "0.40 m out on
/// her right" and, off the line across her body, ", 30° toward her feet".
fn beside_line(out_m: f32, side: f32, off_deg: f32) -> String {
    let off = match off_deg {
        o if o > 0.0 => format!(", {o:.0}° toward her head"),
        o if o < 0.0 => format!(", {:.0}° toward her feet", -o),
        _ => String::new(),
    };
    format!("{out_m:.2} m out on her {}{off}", if side > 0.0 { "left" } else { "right" })
}

impl SitUpRecord {
    /// One line for the run's output.
    pub fn line(&self) -> String {
        let when = self.room_t.map_or("never got there".to_string(), |r| format!("there at {r:.1} s"));
        match (&self.fallback, self.aside) {
            (Some(why), _) => format!("{:.1} s: no room made for her to sit up, bodies {:.3} m apart: {why}", self.t, self.clear_m),
            (None, None) => format!("{:.1} s: stayed kneeling, clear of her sitting up by {:.3} m", self.t, self.clear_m),
            (None, Some(_)) => format!(
                "{:.1} s: stood aside for her to sit up, {}, turned {:.0}°, bodies {:.3} m apart, walked {:.2} m, {when}",
                self.t,
                beside_line(self.out_m, self.side, self.off_deg),
                self.turn_deg,
                self.clear_m,
                self.walk_m
            ),
        }
    }
}

impl KneelRecord {
    /// One line for the run's output (with how they made room for her to sit up, if they did).
    pub fn line(&self) -> String {
        let kneel = self.kneel_line();
        match &self.sit_up {
            Some(s) => format!("{kneel}; then {}", s.line()),
            None => kneel,
        }
    }

    fn kneel_line(&self) -> String {
        let when = self.knelt_t.map_or("never knelt there".to_string(), |k| format!("kneeling from {k:.1} s"));
        match &self.fallback {
            Some(why) => format!(
                "{:.1} s: {} knelt where they stood, {:.2} m from {}'s chest, bodies {:.3} m apart: {why}",
                self.t,
                self.staff,
                self.out_m,
                self.resident,
                self.clear_m
            ),
            None => format!(
                "{:.1} s: {} beside {}'s chest, {}, turned {:.0}° off facing it, bodies {:.3} m apart, walked {:.2} m, {when}",
                self.t,
                self.staff,
                self.resident,
                beside_line(self.out_m, self.side, self.off_deg),
                self.turn_deg,
                self.clear_m,
                self.walk_m
            ),
        }
    }
}

/// The night staff [D]: 2 for 8 residents (one call each at a time).
pub fn night_team() -> Vec<(String, String, String)> {
    vec![
        ("staff-1".into(), "Mai".into(), "Night care worker".into()),
        ("staff-2".into(), "Jonas".into(), "Night care worker".into()),
    ]
}

#[derive(Clone, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Call {
    pub slot: usize,
    pub resident: usize,
    /// The alert that called (the episode record's call).
    pub reason: EventKind,
    /// The alarm episode the call was raised for (its key on the room node).
    pub episode: EpisodeKeyMsg,
    /// Who is called (the home's policy, as the episode recorded it).
    pub assignment: Assignment,
    /// The room node raised a Fall for the call's episode (the alarm a carer resolves).
    pub fall_alarm: bool,
    /// When the carer with the resident first saw them on the floor.
    pub seen_down_t: Option<f32>,
    /// When the carer knelt beside them on the floor (#254: at their kneel
    /// point, `kneels`, after the walk there): the post-fall checks (NICE
    /// QS86) start then, whatever the room node raised.
    pub checks_from: Option<f32>,
    /// Where the carer knelt for each fall they saw on this call, in order (#254).
    pub kneels: Vec<KneelRecord>,
    /// The carer has seen the resident on the floor since they were last up,
    /// and chose where to kneel for it.
    pub down_seen: bool,
    /// The carer is at their kneel point: they kneel there while the
    /// resident is on the floor (not where they set the walker down, #79).
    pub at_kneel: bool,
    /// The checks done, the carer is out of the way of her sitting up where
    /// she lies: kneeling clear of it, or stood aside (`KneelRecord::sit_up`).
    /// She is helped up only then.
    pub room_made: bool,
    /// The plan's scripted carer error on this call [D], and whether it was made.
    pub carer_error: Option<CarerError>,
    pub carer_error_made: bool,
    pub alerted_t: f32,
    pub staff: Option<usize>,
    pub acknowledged_t: Option<f32>,
    pub arrived_t: Option<f32>,
    pub left_t: Option<f32>,
    pub walk_m: f32,
}

impl Call {
    pub fn open(&self) -> bool {
        self.left_t.is_none()
    }
}

/// The plan's scripted carer error [D] is due on call `c` at `t`: the room
/// node raised a Fall for it, it is not made yet, and `after_fall_s` has
/// passed since the carer with the resident saw them on the floor
/// (`seen_down_t`: the fall itself when the carer was already there, as a
/// carer called by WalkingWithoutAid is; the arrival when they came after it).
fn scripted_resolve_due(c: &Call, t: f32) -> bool {
    match (c.carer_error, c.carer_error_made, c.fall_alarm, c.seen_down_t) {
        (Some(CarerError::ResolvesBeforeChecks { after_fall_s }), false, true, Some(seen)) => t - seen >= after_fall_s,
        _ => false,
    }
}

#[derive(Clone, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
enum Phase {
    AtStation,
    Acknowledging {
        call: usize,
        until: f32,
    },
    Preparing {
        call: usize,
        until: f32,
    },
    Going {
        call: usize,
        walk: Walk,
        replan_at: f32,
    },
    WithResident {
        call: usize,
        since: f32,
    },
    /// Seen the resident on the floor: walking to the kneel point beside
    /// her chest (`walk`; the call's last `kneels` record), then turning to
    /// its `yaw`. Then they kneel (`WithResident`, `Call::at_kneel`).
    ToKneel {
        call: usize,
        walk: Walk,
        yaw: f32,
    },
    /// The checks done, kneeling in the way of her sitting up: stood up and
    /// walking to the point beside her chest where, standing, they are clear
    /// of her lying and sat up (`walk`; the last kneel's `sit_up`), then
    /// turning to its `yaw`. Then she is helped up (`Call::room_made`).
    StandingAside {
        call: usize,
        walk: Walk,
        yaw: f32,
    },
    Escorting {
        call: usize,
    },
    /// After the post-fall checks, the resident's walker out of their reach:
    /// fetching it and setting it down in front of them (#79).
    FetchingAid {
        call: usize,
        stage: Fetch,
    },
    Returning(Walk),
}

/// The carer's handover of the walker.
#[derive(Clone, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
enum Fetch {
    /// Walking to its front, where it is taken by its frame.
    ToAid(Walk),
    /// At it, turning to face it.
    FaceAid,
    /// Carrying it, its centre `GRIP_OFFSET_M` ahead, toward the spot in
    /// front of it where it ends at the resident's grip pose.
    Carry(Walk),
    /// There, turning to face the resident: then it is set down.
    FaceResident,
}

/// A carer's grip pose of the walker they carry: its centre
/// `GRIP_OFFSET_M` ahead of them, its grips toward them.
fn carried_pose(pos: [f32; 2], yaw: f32) -> vigil_nav::Pose2 {
    let g = crate::aid::grip_pose(pos, yaw);
    vigil_nav::Pose2 { yaw: vigil_nav::geom::wrap(yaw + core::f32::consts::PI), ..g }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct StaffMember {
    pub id: String,
    pub name: String,
    pub title: String,
    pub station: [f32; 2],
    pub pos: [f32; 2],
    pub yaw: f32,
    pub walking: bool,
    phase: Phase,
    /// Kneeling beside their resident, set each step (`StaffTeam::step`).
    kneels: bool,
}

impl StaffMember {
    /// A carer kneels only beside a resident who is truly on the floor, at
    /// their kneel point beside her chest (#254): for the post-fall checks
    /// and while the resident gets up from the floor. With a resident who is
    /// not on the floor (a bed exit, a long bathroom stay, a walk without
    /// the aid) they stand beside them or at the bathroom door, and after
    /// setting the walker down in front of her they stand there [D].
    pub fn kneeling(&self) -> bool {
        self.kneels
    }
}

/// Whether a carer in `phase` kneels: with their resident, at their kneel
/// point beside her chest (#254, `Call::at_kneel`), and the resident truly
/// on the floor.
fn kneels_in(phase: &Phase, calls: &[Call], residents: &[WingResident]) -> bool {
    match phase {
        Phase::WithResident { call, .. } => calls[*call].at_kneel && residents[calls[*call].resident].on_floor(),
        _ => false,
    }
}

/// A carer's command in the staff app, for the room node of apartment `slot`.
#[derive(Clone, Debug, PartialEq)]
pub struct StaffCommandOut {
    pub slot: usize,
    pub episode: EpisodeKeyMsg,
    pub action: StaffActionKind,
    /// The carer's staff id.
    pub by: String,
    /// With a fall's resolution: the checks the carer recorded.
    pub post_fall: Option<PostFallChecks>,
    /// The staff-app event's message, once applied.
    pub message: String,
    /// The plan's scripted carer error [D]: the node is to refuse it.
    pub scripted_error: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct StaffTeam {
    pub members: Vec<StaffMember>,
    pub calls: Vec<Call>,
    queue: VecDeque<usize>,
    timing: StaffTiming,
}

fn walk_between(map: &Grid, from: [f32; 2], to: [f32; 2], yaw: f32, speed: f32) -> (Walk, f32) {
    let start = map.nearest_free(from).unwrap_or(from);
    let goal = map.nearest_free(to).unwrap_or(to);
    let raw = plan(map, start, goal).unwrap_or_else(|| vec![start, start]);
    let mut p = smooth(map, &raw);
    p[0] = from;
    let len = p.windows(2).map(|w| dist(w[0], w[1])).sum();
    (Walk::new(p, yaw, speed), len)
}

/// The free cells of `g` a route from `start` reaches, by index (`y * w + x`):
/// breadth-first over the four side neighbours. vigil-nav's `plan` moves
/// diagonally only between two free side neighbours, so it reaches these and
/// no others.
fn reachable(g: &Grid, start: [f32; 2]) -> Vec<bool> {
    let mut seen = vec![false; g.w * g.h];
    let Some(s) = g.cell_of(start).filter(|&c| !g.occupied(c)) else {
        return seen;
    };
    seen[s.1 * g.w + s.0] = true;
    let mut open = VecDeque::from([s]);
    while let Some((x, y)) = open.pop_front() {
        for (dx, dy) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (x as isize + dx, y as isize + dy);
            if nx < 0 || ny < 0 || nx as usize >= g.w || ny as usize >= g.h {
                continue;
            }
            let c = (nx as usize, ny as usize);
            let i = c.1 * g.w + c.0;
            if !seen[i] && !g.occupied(c) {
                seen[i] = true;
                open.push_back(c);
            }
        }
    }
    seen
}

/// The free cells of `g` whose centres lie within `r` of `p`.
fn near_cells(g: &Grid, p: [f32; 2], r: f32) -> Vec<(usize, usize)> {
    let n = (r / g.res).ceil() as isize + 1;
    let Some((cx, cy)) = g.cell_of(p) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for dy in -n..=n {
        for dx in -n..=n {
            let (x, y) = (cx as isize + dx, cy as isize + dy);
            if x < 0 || y < 0 || x as usize >= g.w || y as usize >= g.h {
                continue;
            }
            let c = (x as usize, y as usize);
            if !g.occupied(c) && dist(g.centre_of(c), p) <= r {
                out.push(c);
            }
        }
    }
    out
}

/// The most walks `approach` steps through as drawn for one point, the
/// shortest steps out and in first [D: bounds the work for each point; the
/// nearest 8 starts by 8 ends of the 0.04 m people map].
pub const WALKS_TRIED: usize = 64;

/// A carer's walk from `from` (turned `from.yaw`) to kneel point `to` (to be
/// turned `to.yaw` there), and its length, m: planned on the people map
/// `map` with her body in every pose of `her` (each bone of
/// `kneel::BODY_SEGMENTS`), every walker and every robot of `scene` marked
/// taken, each grown by a walking body's `BODY_RADIUS_M` (`people_map`). It
/// starts where they are or, standing inside that (as beside her), with a
/// step out to a free cell; it ends at a free cell that a route reaches
/// (`reachable`), with a step straight in to the point. Neither step crosses
/// her bones on the floor plan or anything in `scene`
/// (`kneel::KneelScene::between`). The step in is at most `KNEEL_STEP_IN_M`,
/// and so is the step out where a free cell that near has a clean step.
/// Of those, the first walk (shortest steps out and in together, at most
/// `WALKS_TRIED`) that as drawn keeps the bodies apart
/// (`too_near_on_the_walk`). Refused, and why, if there is none. No walk
/// (length 0, only the turn) if they are at the point already.
pub fn approach(map: &Grid, id: &str, from: Pose2, to: Pose2, her: &[PersonFrame], scene: &KneelScene, speed: f32) -> Result<(Walk, f32), String> {
    let (f, q) = ([from.x, from.y], [to.x, to.y]);
    let drawn = |w: Walk, len: f32| match too_near_on_the_walk(&w, id, to.yaw, her) {
        Some(why) => Err(why),
        None => Ok((w, len)),
    };
    // Already there (standing aside where they knelt, only turned): no walk.
    if dist(f, q) < 1e-3 {
        return drawn(Walk::new(vec![q], from.yaw, speed), 0.0);
    }
    let g = people_map(map, her, scene);
    // A step out of or into her grown body crosses none of her bones on the floor plan and nothing of the scene.
    let bones: Vec<([f64; 3], [f64; 3])> = her
        .iter()
        .flat_map(|h| {
            let j = kneel::joints(h).map(|k| [k[0], k[1], 0.0]);
            kneel::BODY_SEGMENTS.map(|(a, b)| (j[a], j[b]))
        })
        .collect();
    let flat = |p: [f32; 2]| [p[0] as f64, p[1] as f64, 0.0];
    let clean_step = |a: [f32; 2], b: [f32; 2]| bones.iter().all(|&(s, e)| kneel::segment_distance(flat(a), flat(b), s, e) > 0.0) && scene.between(a, b).is_none();
    // From where they are, or (kneeling beside her, inside her grown body) free floor a clean step away within
    // `KNEEL_STEP_IN_M`, else the nearest free floor if the step there is clean.
    let mut starts: Vec<[f32; 2]> = if g.free_at(f) {
        vec![f]
    } else {
        near_cells(&g, f, KNEEL_STEP_IN_M).into_iter().map(|c| g.centre_of(c)).filter(|&c| clean_step(f, c)).collect()
    };
    if starts.is_empty() {
        starts.extend(g.nearest_free(f).filter(|&c| clean_step(f, c)));
    }
    if starts.is_empty() {
        return Err("no free floor a clean step from where they are".into());
    }
    let ends: Vec<[f32; 2]> = near_cells(&g, q, KNEEL_STEP_IN_M).into_iter().map(|c| g.centre_of(c)).filter(|&c| clean_step(c, q)).collect();
    let mut pairs: Vec<([f32; 2], [f32; 2])> = starts.iter().flat_map(|&s| ends.iter().map(move |&e| (s, e))).collect();
    pairs.sort_by(|a, b| (dist(f, a.0) + dist(a.1, q)).total_cmp(&(dist(f, b.0) + dist(b.1, q))));
    // Each start's reachable floor, once for each part of the map they lie in.
    let mut reaches: Vec<Vec<bool>> = Vec::new();
    let at = |p: [f32; 2]| g.cell_of(p).map(|c| c.1 * g.w + c.0);
    let (mut tried, mut why) = (0, None);
    for (s, e) in pairs {
        let (Some(si), Some(ei)) = (at(s), at(e)) else { continue };
        let k = match reaches.iter().position(|r| r[si]) {
            Some(k) => k,
            None => {
                reaches.push(reachable(&g, s));
                reaches.len() - 1
            }
        };
        if !reaches[k][ei] {
            continue;
        }
        let Some(raw) = plan(&g, s, e) else { continue };
        let mut p = smooth(&g, &raw);
        if p.is_empty() {
            p.push(s);
        }
        p[0] = f;
        if p.last().is_some_and(|l| dist(*l, q) > 0.0) {
            p.push(q);
        }
        if p.len() == 1 {
            p.push(q);
        }
        let len = p.windows(2).map(|w| dist(w[0], w[1])).sum();
        match drawn(Walk::new(p, from.yaw, speed), len) {
            Ok(w) => return Ok(w),
            Err(x) => {
                why.get_or_insert(x);
            }
        }
        tried += 1;
        if tried == WALKS_TRIED {
            break;
        }
    }
    Err(why.unwrap_or(format!("no floor a route reaches within {KNEEL_STEP_IN_M} m of the point")))
}

/// The wing sim's step, s (`WingConfig::dt`): `approach` steps a walk as the
/// sim steps the carer along it.
const WALK_STEP_S: f32 = 0.01;

/// Carer `id` and her poses, for the bodies' rule on the carer passing
/// (`NearHer::too_near`): each pose's keypoints, where she stands and her reach on the floor plan
/// from there, and the carer's reach walking or standing.
struct NearHer {
    id: String,
    hers: Vec<([f32; 2], f32, [[f64; 3]; 14])>,
    mine: f32,
}

impl NearHer {
    fn of(id: &str, her: &[PersonFrame]) -> NearHer {
        // Each body's reach on the floor plan from where it stands: no bone of it lies farther out.
        let reach_of = |j: &[[f64; 3]; 14], at: [f32; 2]| j.iter().map(|k| (k[0] - at[0] as f64).hypot(k[1] - at[1] as f64) as f32).fold(0.0, f32::max);
        let hers = her.iter().map(|h| (h.position, kneel::joints(h))).map(|(at, j)| (at, reach_of(&j, at), j)).collect();
        let mine = [kneel::WALK_POSE, kneel::STAND_POSE].map(|p| reach_of(&kneel::joints(&kneel::carer_in(id, p, [0.0, 0.0], 0.0)), [0.0, 0.0])).into_iter().fold(0.0, f32::max);
        NearHer { id: id.into(), hers, mine }
    }

    /// Whether a carer in `pose` at `pos`, turned `yaw`, comes nearer a pose
    /// of hers than `kneel::BODY_CLEAR_M` (`kneel::bodies_clear_m`). Two
    /// bodies farther apart than both reaches and the clearance keep the rule;
    /// only the others are posed.
    fn too_near(&self, pose: (vigil_contract::Posture, vigil_core::state::PersonState), pos: [f32; 2], yaw: f32) -> bool {
        let mut c = None;
        self.hers.iter().any(|(at, r, jh)| dist(pos, *at) - r - self.mine < kneel::BODY_CLEAR_M && kneel::joints_clear_m(c.get_or_insert_with(|| kneel::joints(&kneel::carer_in(&self.id, pose, pos, yaw))), jh) < kneel::BODY_CLEAR_M)
    }
}

/// Carer `walk` as the sim draws it (`StaffTeam::step` in `Phase::ToKneel`
/// and `Phase::StandingAside`, at `WALK_STEP_S`): standing at its start, then
/// each step walking (`kneel::WALK_POSE`), then standing (`kneel::STAND_POSE`)
/// and turning in place to `to_yaw` at the walk's turn rate, to the last step
/// of the turn (there they kneel, and stand up again later; or they stand
/// there). Where one of those comes nearer a pose of
/// `her` than `kneel::BODY_CLEAR_M` (`kneel::bodies_clear_m`): why. None if
/// none does.
fn too_near_on_the_walk(walk: &Walk, id: &str, to_yaw: f32, her: &[PersonFrame]) -> Option<String> {
    let her = NearHer::of(id, her);
    let near = |pose, pos, yaw| her.too_near(pose, pos, yaw);
    let mut w = walk.clone();
    if near(kneel::STAND_POSE, w.pos, w.yaw) {
        return Some("standing up where they are, too near her body".into());
    }
    while !w.done() {
        w.step(WALK_STEP_S);
        if near(kneel::WALK_POSE, w.pos, w.yaw) {
            return Some("walking there, too near her body".into());
        }
    }
    let mut yaw = w.yaw;
    loop {
        yaw = crate::aid::turn_toward(yaw, to_yaw, vigil_world::walk::TURN_RATE_RAD_S * WALK_STEP_S);
        if near(kneel::STAND_POSE, w.pos, yaw) {
            return Some(if yaw == to_yaw { "standing there, too near her body" } else { "turning there, too near her body" }.into());
        }
        if yaw == to_yaw {
            return None;
        }
    }
}

/// `approach`'s people map: `map` with her body in every pose of `her`, every
/// walker and every robot of `scene` marked taken, each grown by a walking
/// body's `BODY_RADIUS_M`.
fn people_map(map: &Grid, her: &[PersonFrame], scene: &KneelScene) -> Grid {
    use vigil_world::world::AID_SIZE;
    let body = crate::give_way::BODY_RADIUS_M;
    let mut g = map.clone();
    for h in her {
        let j = kneel::joints(h).map(|k| [k[0] as f32, k[1] as f32]);
        for &(a, b) in &kneel::BODY_SEGMENTS {
            g.fill_segment(j[a], j[b], 2.0 * body);
        }
        // Each joint as a square round it: a bone's box has square ends at its joints.
        for k in j {
            g.fill_box(k, [2.0 * body, 2.0 * body], 0.0);
        }
    }
    for w in &scene.walkers {
        g.fill_box([w.x, w.y], [AID_SIZE[0] + 2.0 * body, AID_SIZE[1] + 2.0 * body], w.yaw);
    }
    for &c in &scene.robots {
        let side = 2.0 * (kneel::robot_radius_m() + body);
        g.fill_box(c, [side, side], 0.0);
    }
    g
}

/// How far from a fallen resident's pelvis the things a carer kneeling by
/// them keeps clear of are looked for, m [D: past the farthest kneel point
/// from her chest, `kneel::KNEEL_FARTHEST_M`, her chest's distance from her
/// pelvis and a body's half-length].
pub const KNEEL_SCENE_M: f32 = 3.0;

/// What a carer kneeling near `at` keeps clear of (`kneel::KneelScene`),
/// wing frame, within `KNEEL_SCENE_M`: the wing's walls between their doors
/// and its furniture (`obstacles`, vigil-world `footprint::named_obstacles`
/// of the wing's layout), every door leaf of `doors` at its angle, and the
/// walkers and robots of the home where they are now.
pub fn kneel_scene(wing: &Wing, obstacles: &[(String, vigil_nav::shape::Rect)], doors: &[vigil_contract::DoorFrame], walkers: &[vigil_nav::Pose2], robots: &[[f32; 2]], at: [f32; 2]) -> KneelScene {
    let near = |r: &vigil_nav::shape::Rect| dist(r.c, at) - r.reach() <= KNEEL_SCENE_M;
    let mut out: Vec<(String, vigil_nav::shape::Rect)> = obstacles.iter().filter(|(_, r)| near(r)).cloned().collect();
    out.extend(doors.iter().filter_map(|d| {
        let leaf = vigil_contract::door::leaf_frame(&wing.layout, &d.id)?.at(d.open_rad);
        let r = vigil_world::footprint::leaf_rect(&leaf);
        near(&r).then(|| (d.id.clone(), r))
    }));
    KneelScene {
        obstacles: out,
        walkers: walkers.iter().copied().filter(|&w| near(&vigil_world::footprint::aid_rect(w))).collect(),
        robots: robots.iter().copied().filter(|&c| dist(c, at) - kneel::robot_radius_m() <= KNEEL_SCENE_M).collect(),
    }
}

impl StaffTeam {
    pub fn new(wing: &Wing) -> Self {
        let members = night_team()
            .into_iter()
            .enumerate()
            .map(|(i, (id, name, title))| {
                let station = [
                    wing.nurse_station[0] - 0.8 + 1.6 * i as f32,
                    wing.nurse_station[1] + 0.6,
                ];
                StaffMember {
                    id,
                    name,
                    title,
                    station,
                    pos: station,
                    yaw: -core::f32::consts::FRAC_PI_2,
                    walking: false,
                    phase: Phase::AtStation,
                    kneels: false,
                }
            })
            .collect();
        StaffTeam {
            members,
            calls: Vec::new(),
            queue: VecDeque::new(),
            timing: StaffTiming::default(),
        }
    }

    /// Take a call an apartment's alarm episode made (its record's call),
    /// unless one is already open there (then a fall joins it: its
    /// resolution needs the checks).
    pub fn call(&mut self, t: f32, slot: usize, resident: usize, call: StaffCall, carer_error: Option<CarerError>) {
        if let Some(c) = self.calls.iter_mut().find(|c| c.slot == slot && c.open()) {
            c.fall_alarm |= call.fell;
            return;
        }
        self.calls.push(Call {
            slot,
            resident,
            reason: call.call.kind,
            episode: call.episode,
            assignment: call.call.assignment,
            fall_alarm: call.fell,
            seen_down_t: None,
            checks_from: None,
            kneels: Vec::new(),
            down_seen: false,
            at_kneel: false,
            room_made: false,
            carer_error,
            carer_error_made: false,
            alerted_t: t,
            staff: None,
            acknowledged_t: None,
            arrived_t: None,
            left_t: None,
            walk_m: 0.0,
        });
        self.queue.push_back(self.calls.len() - 1);
    }

    fn free(m: &StaffMember) -> bool {
        matches!(m.phase, Phase::AtStation | Phase::Returning(_))
    }

    fn free_member_nearest(&self, to: [f32; 2]) -> Option<usize> {
        self.members
            .iter()
            .enumerate()
            .filter(|(_, m)| Self::free(m))
            .min_by(|a, b| dist(a.1.pos, to).total_cmp(&dist(b.1.pos, to)))
            .map(|(i, _)| i)
    }

    /// Who takes a call when every carer is notified: the first free one to
    /// acknowledge. Every carer acknowledges after the same delay [D:
    /// StaffTiming], so it is the first free one in the team's order.
    fn free_member_first(&self) -> Option<usize> {
        self.members.iter().position(Self::free)
    }

    /// The free carer a call goes to, by the policy's assignment.
    fn assignee(&self, call: usize, target: [f32; 2]) -> Option<usize> {
        match self.calls[call].assignment {
            Assignment::NearestFree => self.free_member_nearest(target),
            Assignment::NotifyAll => self.free_member_first(),
        }
    }

    /// The open call for a resident, if a staff member holds it.
    /// A carer carrying apartment `slot`'s walker: their pelvis and where
    /// their hands hold it this step (wing frame).
    pub fn carrying(&self, slot: usize) -> Option<([f32; 2], vigil_nav::Pose2)> {
        self.members.iter().find_map(|m| match &m.phase {
            Phase::FetchingAid { call, stage: Fetch::Carry(_) | Fetch::FaceResident } if self.calls[*call].slot == slot => {
                Some((m.pos, carried_pose(m.pos, m.yaw)))
            }
            _ => None,
        })
    }

    fn active_call_for(&self, resident: usize) -> Option<(usize, &StaffMember)> {
        self.members.iter().find_map(|m| {
            let call = match m.phase {
                Phase::WithResident { call, .. } | Phase::ToKneel { call, .. } | Phase::StandingAside { call, .. } | Phase::Escorting { call } | Phase::FetchingAid { call, .. } => call,
                _ => return None,
            };
            (self.calls[call].resident == resident).then_some((call, m))
        })
    }

    /// What the staff mean for a resident this step.
    pub fn ctx_for(&self, t: f32, resident: usize) -> ResidentCtx {
        let mut ctx = ResidentCtx::default();
        if let Some((call, m)) = self.active_call_for(resident) {
            let c = &self.calls[call];
            match m.phase {
                Phase::WithResident { .. } | Phase::ToKneel { .. } | Phase::StandingAside { .. } | Phase::FetchingAid { .. } => {
                    // A fallen resident is helped up once the post-fall checks are done.
                    ctx.staff_helping = c.room_made && c.checks_from.is_some_and(|f| t - f >= POST_FALL_CHECKS_S);
                    ctx.staff_at_bathroom = c.reason == EventKind::LongBathroomStay;
                    ctx.staff_escorting = c.reason == EventKind::BedExit;
                }
                Phase::Escorting { .. } => {
                    ctx.staff_escorting = true;
                }
                _ => {}
            }
        }
        ctx
    }

    /// A carer answering a long bathroom stay in apartment `slot` has
    /// arrived at its bathroom door (`bathroom_door`) and opens the door
    /// fully (door.rs), whatever the resident left it at, while they are there.
    pub fn opens_bath_door(&self, slot: usize) -> bool {
        self.members.iter().any(|m| match m.phase {
            Phase::WithResident { call, .. } => {
                let c = &self.calls[call];
                c.slot == slot && c.reason == EventKind::LongBathroomStay
            }
            _ => false,
        })
    }

    /// Staff physically inside an apartment.
    pub fn present_in(&self, wing: &Wing, slot: usize) -> bool {
        self.members
            .iter()
            .any(|m| wing.slot_at(m.pos) == Some(slot))
    }

    fn target_of(&self, call: usize, residents: &[WingResident], wing: &Wing) -> [f32; 2] {
        let c = &self.calls[call];
        let r = &residents[c.resident];
        match c.reason {
            // Clear of the door's swing first (`bathroom_wait_point`).
            EventKind::LongBathroomStay => bathroom_door_wait(wing, c.slot),
            _ => r.pos,
        }
    }

    /// `walkers`: each apartment's walker as the residents see it (wing
    /// frame; the home's are always there, `Apt::walker_seen`; None: no
    /// walker, which no carer fetches), for a carer's handover.
    /// `bath_doors`: each apartment's bathroom door angle now (door.rs).
    /// `kneel_scene(resident, at)`: what a carer kneeling near `at` beside
    /// that resident keeps clear of now (`kneel_scene`), asked only when a
    /// carer chooses or reaches a kneel point.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        t: f32,
        dt: f32,
        residents: &[WingResident],
        walkers: &[Option<vigil_nav::Pose2>],
        bath_doors: &[f32],
        kneel_scene: &dyn Fn(usize, [f32; 2]) -> KneelScene,
        wing: &Wing,
        map: &Grid,
    ) -> Vec<StaffCommandOut> {
        let mut events = Vec::new();
        // Assign queued calls to free staff, by the policy's assignment.
        while let Some(&call) = self.queue.front() {
            let target = self.target_of(call, residents, wing);
            let Some(m) = self.assignee(call, target) else {
                break;
            };
            self.queue.pop_front();
            self.calls[call].staff = Some(m);
            self.members[m].phase = Phase::Acknowledging {
                call,
                until: t + self.timing.ack_delay_s,
            };
            self.members[m].walking = false;
        }
        for i in 0..self.members.len() {
            let phase = std::mem::replace(&mut self.members[i].phase, Phase::AtStation);
            let next = self.step_member(i, phase, t, dt, residents, walkers, bath_doors, kneel_scene, wing, map, &mut events);
            self.members[i].kneels = kneels_in(&next, &self.calls, residents);
            self.members[i].phase = next;
        }
        events
    }

    #[allow(clippy::too_many_arguments)]
    fn step_member(
        &mut self,
        i: usize,
        phase: Phase,
        t: f32,
        dt: f32,
        residents: &[WingResident],
        walkers: &[Option<vigil_nav::Pose2>],
        bath_doors: &[f32],
        kneel_scene: &dyn Fn(usize, [f32; 2]) -> KneelScene,
        wing: &Wing,
        map: &Grid,
        events: &mut Vec<StaffCommandOut>,
    ) -> Phase {
        let speed = self.timing.walk_speed_m_s;
        match phase {
            Phase::AtStation => {
                self.members[i].walking = false;
                Phase::AtStation
            }
            Phase::Acknowledging { call, until } => {
                if t < until {
                    return Phase::Acknowledging { call, until };
                }
                self.calls[call].acknowledged_t = Some(t);
                let msg = format!("{} acknowledged the call", self.members[i].name);
                events.push(self.command(i, call, StaffActionKind::Acknowledge, None, msg, false));
                Phase::Preparing {
                    call,
                    until: t + self.timing.prepare_s,
                }
            }
            Phase::Preparing { call, until } => {
                if t < until {
                    return Phase::Preparing { call, until };
                }
                let target = self.target_of(call, residents, wing);
                let m = &self.members[i];
                let (walk, len) = walk_between(map, m.pos, target, m.yaw, speed);
                self.calls[call].walk_m += len;
                Phase::Going {
                    call,
                    walk,
                    replan_at: t + REPLAN_S,
                }
            }
            Phase::Going {
                call,
                mut walk,
                replan_at,
            } => {
                // To her on the floor, they stop short of a step that would take them nearer her body than
                // `kneel::BODY_CLEAR_M` (#254): from there they walk to the kneel point.
                let r = &residents[self.calls[call].resident];
                let mut next = walk.clone();
                next.step(dt);
                let into_her = r.on_floor() && NearHer::of(&self.members[i].id, &[crate::posture::resident_frame(r)]).too_near(kneel::WALK_POSE, next.pos, next.yaw);
                if !into_her {
                    walk = next;
                }
                let target = self.target_of(call, residents, wing);
                let m = &mut self.members[i];
                m.pos = walk.pos;
                m.yaw = walk.yaw;
                m.walking = true;
                // At the bathroom door, only at the waiting point itself: short of
                // it they could stand in the door's swing.
                let to_door = self.calls[call].reason == EventKind::LongBathroomStay;
                let reached = into_her || walk.done() || (!to_door && dist(m.pos, target) <= REACH_M);
                if reached {
                    m.walking = false;
                    let msg = format!("{} with the resident", m.name);
                    self.calls[call].arrived_t = Some(t);
                    events.push(self.command(i, call, StaffActionKind::Arrive, None, msg, false));
                    return Phase::WithResident { call, since: t };
                }
                if t >= replan_at {
                    // The resident may have moved (a wanderer): head for where they are now.
                    let (w, _) = walk_between(map, m.pos, target, m.yaw, speed);
                    return Phase::Going {
                        call,
                        walk: w,
                        replan_at: t + REPLAN_S,
                    };
                }
                Phase::Going {
                    call,
                    walk,
                    replan_at,
                }
            }
            Phase::WithResident { call, since } => {
                let r = &residents[self.calls[call].resident];
                // A carer in the room sees a fall, whatever the call was for or the
                // room node raised: they go to kneel beside her chest (#254), and the
                // post-fall checks (NICE QS86) start once they kneel there.
                if !r.on_floor() {
                    let c = &mut self.calls[call];
                    (c.down_seen, c.at_kneel, c.room_made) = (false, false, false);
                } else if !self.calls[call].down_seen {
                    self.calls[call].down_seen = true;
                    self.calls[call].seen_down_t.get_or_insert(t);
                    if let Some(to_kneel) = self.go_kneel(i, call, t, r, kneel_scene, map) {
                        return to_kneel;
                    }
                }
                // The plan's scripted carer error [D]: Resolve the fall alarm
                // before the post-fall checks (there is one only if the node raised it).
                if scripted_resolve_due(&self.calls[call], t) {
                    self.calls[call].carer_error_made = true;
                    let msg = format!("{} tried to resolve the call before the post-fall checks", self.members[i].name);
                    events.push(self.command(i, call, StaffActionKind::Resolve, None, msg, true));
                }
                if r.walking_back_to_bed() {
                    return Phase::Escorting { call };
                }
                if r.in_bed() {
                    return self.resolve(i, call, t, wing, map, events);
                }
                // At the bathroom door for a long stay: they have opened it
                // (`opens_bath_door`) from clear of its swing; once it is open
                // they step in to the check point in front of the doorway.
                let c = &self.calls[call];
                if c.reason == EventKind::LongBathroomStay && bath_doors.get(c.slot).is_some_and(|a| *a >= vigil_contract::door::DOOR_OPEN_RAD) {
                    let to = bathroom_door(wing, c.slot);
                    let m = &mut self.members[i];
                    let d = dist(m.pos, to);
                    if d > 0.0 {
                        let step = (speed * dt).min(d);
                        m.yaw = (to[1] - m.pos[1]).atan2(to[0] - m.pos[0]);
                        m.pos = if step >= d { to } else { [m.pos[0] + (to[0] - m.pos[0]) / d * step, m.pos[1] + (to[1] - m.pos[1]) / d * step] };
                    }
                    m.walking = d > 0.0;
                }
                // The checks done: first out of the way of her sitting up where she lies (#254).
                let checked = self.calls[call].checks_from.is_some_and(|f| t - f >= POST_FALL_CHECKS_S);
                if checked && r.on_floor() && !self.calls[call].room_made {
                    if let Some(aside) = self.make_room(i, call, t, r, kneel_scene, map) {
                        return aside;
                    }
                }
                // Then, a walker user's walker out of their reach: the carer
                // fetches it before helping them up (#79).
                let walker = walkers[self.calls[call].resident];
                let room = self.calls[call].room_made;
                if let Some(w) = walker.filter(|w| checked && room && r.on_floor() && r.plan.profile.uses_walking_aid && !crate::aid::within_reach(*w, r.pos)) {
                    let m = &self.members[i];
                    let front = crate::aid::grip_pose([w.x, w.y], w.yaw);
                    let (walk, len) = walk_between(map, m.pos, [front.x, front.y], m.yaw, speed);
                    self.calls[call].walk_m += len;
                    // They stand where they set the walker down: no second kneel for this fall.
                    self.calls[call].at_kneel = false;
                    return Phase::FetchingAid { call, stage: Fetch::ToAid(walk) };
                }
                Phase::WithResident { call, since }
            }
            Phase::ToKneel { call, mut walk, yaw } => {
                let r = &residents[self.calls[call].resident];
                let m = &mut self.members[i];
                // Up again without them (not on the scripted nights): with her, standing.
                if !r.on_floor() {
                    m.walking = false;
                    self.calls[call].down_seen = false;
                    return Phase::WithResident { call, since: t };
                }
                if !walk.done() {
                    walk.step(dt);
                    (m.pos, m.yaw, m.walking) = (walk.pos, walk.yaw, true);
                    return Phase::ToKneel { call, walk, yaw };
                }
                // There: turning in place to the kneel's yaw, at the walk's turn rate.
                m.walking = false;
                m.yaw = crate::aid::turn_toward(m.yaw, yaw, vigil_world::walk::TURN_RATE_RAD_S * dt);
                if m.yaw != yaw {
                    return Phase::ToKneel { call, walk, yaw };
                }
                // The point checked again as they kneel: a robot may have driven into it on the way.
                let kneeling = kneel::kneeling_carer(&m.id, m.pos, m.yaw);
                let scene = kneel_scene(self.calls[call].resident, r.pos);
                let her = [crate::posture::resident_frame(r)];
                if let Err(why) = kneel::kneel_breaks(&kneeling, &her, &scene) {
                    if let Some(k) = self.calls[call].kneels.last_mut() {
                        k.given_up = Some(format!("on arriving, {why} in the way"));
                    }
                    return self.go_kneel(i, call, t, r, kneel_scene, map).unwrap_or(Phase::WithResident { call, since: t });
                }
                let c = &mut self.calls[call];
                if let Some(k) = c.kneels.last_mut() {
                    k.knelt_t = Some(t);
                }
                c.at_kneel = true;
                c.checks_from.get_or_insert(t);
                Phase::WithResident { call, since: t }
            }
            Phase::StandingAside { call, mut walk, yaw } => {
                let r = &residents[self.calls[call].resident];
                let m = &mut self.members[i];
                if !r.on_floor() {
                    m.walking = false;
                    return Phase::WithResident { call, since: t };
                }
                if !walk.done() {
                    walk.step(dt);
                    (m.pos, m.yaw, m.walking) = (walk.pos, walk.yaw, true);
                    return Phase::StandingAside { call, walk, yaw };
                }
                m.walking = false;
                m.yaw = crate::aid::turn_toward(m.yaw, yaw, vigil_world::walk::TURN_RATE_RAD_S * dt);
                if m.yaw != yaw {
                    return Phase::StandingAside { call, walk, yaw };
                }
                // There: she may sit up.
                let c = &mut self.calls[call];
                c.room_made = true;
                if let Some(s) = c.kneels.last_mut().and_then(|k| k.sit_up.as_mut()) {
                    s.room_t = Some(t);
                }
                Phase::WithResident { call, since: t }
            }
            Phase::FetchingAid { call, stage } => self.fetch(i, call, stage, t, dt, residents, walkers, map),
            Phase::Escorting { call } => {
                let r = &residents[self.calls[call].resident];
                if r.in_bed() {
                    return self.resolve(i, call, t, wing, map, events);
                }
                // A fall on the way: the carer stays with them for the checks.
                if r.on_floor() {
                    return Phase::WithResident { call, since: t };
                }
                let m = &mut self.members[i];
                if let Some(p) = r.trail_point(ESCORT_BEHIND_M) {
                    let d = dist(m.pos, p);
                    if d > 1e-3 {
                        // Towards a point on the resident's own (collision-free) path, at walking speed.
                        let step = (speed * dt).min(d);
                        let dir = [(p[0] - m.pos[0]) / d, (p[1] - m.pos[1]) / d];
                        m.pos = [m.pos[0] + dir[0] * step, m.pos[1] + dir[1] * step];
                        m.yaw = dir[1].atan2(dir[0]);
                    }
                    m.walking = d > 0.02;
                }
                Phase::Escorting { call }
            }
            Phase::Returning(mut walk) => {
                walk.step(dt);
                let m = &mut self.members[i];
                m.pos = walk.pos;
                m.yaw = walk.yaw;
                m.walking = !walk.done();
                if walk.done() {
                    Phase::AtStation
                } else {
                    Phase::Returning(walk)
                }
            }
        }
    }

    /// Carer `i` has seen call `call`'s resident `r` on the floor: where
    /// they kneel (`kneel::kneel_point`: beside her chest, from where they
    /// stand, clear of `kneel_scene(resident, her pelvis)`, reached by
    /// `approach`), recorded on the call (`Call::kneels`); the walk there.
    /// None: no free point, or `KNEEL_CHOICES` chosen already for this fall.
    /// That is recorded as the fallback (`KneelRecord::fallback`), and they
    /// kneel where they stand, facing her chest, the checks from now.
    fn go_kneel(&mut self, i: usize, call: usize, t: f32, r: &WingResident, kneel_scene: &dyn Fn(usize, [f32; 2]) -> KneelScene, map: &Grid) -> Option<Phase> {
        let her = [crate::posture::resident_frame(r)];
        let scene = kneel_scene(self.calls[call].resident, r.pos);
        let speed = self.timing.walk_speed_m_s;
        let (id, from, yaw) = (self.members[i].id.clone(), self.members[i].pos, self.members[i].yaw);
        let chosen_for_this_fall = self.calls[call].kneels.iter().rev().take_while(|k| k.knelt_t.is_none() && k.fallback.is_none()).count();
        let mut walk = None;
        let chosen = if chosen_for_this_fall >= KNEEL_CHOICES {
            Err(format!("{KNEEL_CHOICES} kneel points chosen for this fall, each given up on arriving"))
        } else {
            kneel::kneel_point(&id, &her, from, &scene, |q, to_yaw| {
                let a = approach(map, &id, Pose2 { x: from[0], y: from[1], yaw }, Pose2 { x: q[0], y: q[1], yaw: to_yaw }, &her, &scene, speed);
                let ok = a.as_ref().map(|_| ()).map_err(String::clone);
                walk = a.ok();
                ok
            })
            .map_err(|no| no.line())
        };
        let mut rec = KneelRecord {
            t,
            staff: id.clone(),
            resident: r.id.clone(),
            from,
            from_yaw: yaw,
            at: from,
            yaw,
            chest: None,
            out_m: 0.0,
            side: 0.0,
            off_deg: 0.0,
            turn_deg: 0.0,
            clear_m: 0.0,
            walk_m: 0.0,
            knelt_t: None,
            given_up: None,
            fallback: None,
            sit_up: None,
        };
        match (chosen, walk) {
            (Ok(k), Some((w, len))) => {
                rec = KneelRecord { at: k.carer.position, yaw: k.carer.yaw_rad, chest: Some(k.chest), out_m: k.out_m, side: k.side, off_deg: k.off_deg, turn_deg: k.turn_deg, clear_m: k.clear_m, walk_m: len, ..rec };
                self.calls[call].walk_m += len;
                self.calls[call].kneels.push(rec);
                Some(Phase::ToKneel { call, walk: w, yaw: k.carer.yaw_rad })
            }
            (chosen, _) => {
                // No free point: kneel where they stand, facing her chest (her pelvis if her pose cannot be read).
                let chest = her.first().and_then(|h| kneel::chest_and_axis(h).ok()).map(|(c, _)| c);
                let face = kneel::facing(from, chest.unwrap_or(r.pos));
                let here = kneel::kneeling_carer(&id, from, face);
                let clear_m = her.iter().map(|h| kneel::bodies_clear_m(&here, h)).fold(f32::INFINITY, f32::min);
                let why = chosen.err().unwrap_or_else(|| "no walk there".into());
                rec = KneelRecord { yaw: face, chest, out_m: dist(from, chest.unwrap_or(r.pos)), clear_m, knelt_t: Some(t), fallback: Some(why), ..rec };
                self.calls[call].kneels.push(rec);
                self.members[i].yaw = face;
                self.members[i].walking = false;
                let c = &mut self.calls[call];
                c.at_kneel = true;
                c.checks_from.get_or_insert(t);
                None
            }
        }
    }

    /// The checks done, carer `i` makes room for call `call`'s resident `r`
    /// to sit up where she lies (`resident::sat_up_from_floor`): if, kneeling
    /// where they are and standing there, they keep every rule with her lying
    /// and sat up (`kneel::kneel_breaks`), they stay; else they stand and walk
    /// to the nearest point beside her chest where, standing, they keep every
    /// rule with her lying and sat up (`kneel::stand_aside_point`, reached by
    /// `approach` round her lying, as she lies while they walk): the returned
    /// phase. Recorded on the call's last kneel
    /// (`KneelRecord::sit_up`). No such point: recorded as the fallback, and
    /// she sits up with them where they are. Not lying: nothing to make room for.
    fn make_room(&mut self, i: usize, call: usize, t: f32, r: &WingResident, kneel_scene: &dyn Fn(usize, [f32; 2]) -> KneelScene, map: &Grid) -> Option<Phase> {
        let Some(up) = crate::posture::sat_up_pose(r) else {
            self.calls[call].room_made = true;
            return None;
        };
        let both = [crate::posture::resident_frame(r), up];
        let scene = kneel_scene(self.calls[call].resident, r.pos);
        let speed = self.timing.walk_speed_m_s;
        let (id, from, yaw) = (self.members[i].id.clone(), self.members[i].pos, self.members[i].yaw);
        let stay = [kneel::KNEEL_POSE, kneel::STAND_POSE].map(|p| kneel::kneel_breaks(&kneel::carer_in(&id, p, from, yaw), &both, &scene));
        let mut rec = SitUpRecord { t, aside: None, out_m: 0.0, side: 0.0, off_deg: 0.0, turn_deg: 0.0, clear_m: 0.0, walk_m: 0.0, room_t: None, fallback: None };
        let mut phase = None;
        if let [Ok(a), Ok(b)] = &stay {
            rec = SitUpRecord { clear_m: a.min(*b), room_t: Some(t), ..rec };
        } else {
            let mut walk = None;
            let chosen = kneel::stand_aside_point(&id, &both, from, &scene, |q, to_yaw| {
                let a = approach(map, &id, Pose2 { x: from[0], y: from[1], yaw }, Pose2 { x: q[0], y: q[1], yaw: to_yaw }, &both[..1], &scene, speed);
                let ok = a.as_ref().map(|_| ()).map_err(String::clone);
                walk = a.ok();
                ok
            });
            match (chosen, walk) {
                (Ok(k), Some((w, len))) => {
                    rec = SitUpRecord { aside: Some((k.carer.position, k.carer.yaw_rad)), out_m: k.out_m, side: k.side, off_deg: k.off_deg, turn_deg: k.turn_deg, clear_m: k.clear_m, walk_m: len, ..rec };
                    self.calls[call].walk_m += len;
                    phase = Some(Phase::StandingAside { call, walk: w, yaw: k.carer.yaw_rad });
                }
                (chosen, _) => {
                    let here = kneel::kneeling_carer(&id, from, yaw);
                    let why = chosen.err().map_or_else(|| "no walk there".to_string(), |no| no.line());
                    rec = SitUpRecord { clear_m: kneel::bodies_clear_m(&here, &both[1]), room_t: Some(t), fallback: Some(why), ..rec };
                }
            }
        }
        let c = &mut self.calls[call];
        if let Some(k) = c.kneels.last_mut() {
            k.sit_up = Some(rec);
        }
        // Standing aside they stand from now; staying, they kneel on.
        c.at_kneel &= phase.is_none();
        c.room_made = phase.is_none();
        phase
    }

    /// One step of the walker's handover: to its front, facing it, carrying
    /// it to the spot `GRIP_OFFSET_M` beyond the resident's grip pose, and
    /// turned to face them, so it ends on their grip pose with its grips
    /// toward them. Then it is set down and the carer helps them up.
    #[allow(clippy::too_many_arguments)]
    fn fetch(
        &mut self,
        i: usize,
        call: usize,
        stage: Fetch,
        t: f32,
        dt: f32,
        residents: &[WingResident],
        walkers: &[Option<vigil_nav::Pose2>],
        map: &Grid,
    ) -> Phase {
        use crate::aid;
        let speed = self.timing.walk_speed_m_s;
        let turn = vigil_world::walk::TURN_RATE_RAD_S * dt;
        let r = &residents[self.calls[call].resident];
        // A fetch starts only on a walker in view (`step`), and it stays in
        // view: nothing else holds it since the walker errand's descope
        // (2026-11-15; `Apt::walker_seen`).
        let w = walkers[self.calls[call].resident].expect("a fetch starts only from a walker in view (walker_seen is always Some)");
        // The walker ends on the resident's grip pose; the carer holds it from beyond.
        let target = aid::grip_pose(r.pos, r.yaw);
        let beyond = aid::grip_pose([target.x, target.y], r.yaw);
        let spot = [beyond.x, beyond.y];
        let facing_them = vigil_nav::geom::wrap(r.yaw + core::f32::consts::PI);
        // Straight toward `to` at walking speed (the last few centimetres of a planned walk).
        let step_to = |pos: [f32; 2], to: [f32; 2]| {
            let d = dist(pos, to);
            if d <= speed * dt { to } else { [pos[0] + (to[0] - pos[0]) / d * speed * dt, pos[1] + (to[1] - pos[1]) / d * speed * dt] }
        };
        let m = &mut self.members[i];
        // The handover ends once they are up without it (their own wait for it ran out).
        if !r.on_floor() {
            m.walking = false;
            return Phase::WithResident { call, since: t };
        }
        let stage = match stage {
            Fetch::ToAid(mut walk) => {
                walk.step(dt);
                (m.pos, m.yaw, m.walking) = (walk.pos, walk.yaw, !walk.done());
                if walk.done() { Fetch::FaceAid } else { Fetch::ToAid(walk) }
            }
            // Close in to its front and face it.
            Fetch::FaceAid => {
                let front = aid::grip_pose([w.x, w.y], w.yaw);
                let close = dist(m.pos, [w.x, w.y]) <= vigil_world::world::GRIP_OFFSET_M + vigil_world::world::AID_AT_M;
                if !close {
                    m.pos = step_to(m.pos, [front.x, front.y]);
                    m.walking = true;
                    Fetch::FaceAid
                } else {
                    m.walking = false;
                    let face = (w.y - m.pos[1]).atan2(w.x - m.pos[0]);
                    m.yaw = aid::turn_toward(m.yaw, face, turn);
                    if m.yaw == face {
                        let (walk, len) = walk_between(map, m.pos, spot, m.yaw, speed);
                        self.calls[call].walk_m += len;
                        Fetch::Carry(walk)
                    } else {
                        Fetch::FaceAid
                    }
                }
            }
            Fetch::Carry(mut walk) => {
                walk.step(dt);
                (m.pos, m.yaw, m.walking) = (walk.pos, walk.yaw, !walk.done());
                if walk.done() { Fetch::FaceResident } else { Fetch::Carry(walk) }
            }
            Fetch::FaceResident => {
                m.pos = step_to(m.pos, spot);
                m.walking = dist(m.pos, spot) > 0.0;
                m.yaw = aid::turn_toward(m.yaw, facing_them, turn);
                if m.pos == spot && m.yaw == facing_them && aid::at(w, target) {
                    m.walking = false;
                    return Phase::WithResident { call, since: t };
                }
                Fetch::FaceResident
            }
        };
        Phase::FetchingAid { call, stage }
    }

    fn resolve(
        &mut self,
        i: usize,
        call: usize,
        t: f32,
        _wing: &Wing,
        map: &Grid,
        events: &mut Vec<StaffCommandOut>,
    ) -> Phase {
        self.calls[call].left_t = Some(t);
        let c = &self.calls[call];
        let (post_fall, msg) = if c.fall_alarm || c.checks_from.is_some() {
            (Some(carer_post_fall_checks()), "Post-fall checks recorded; resident back in bed; staff leaving")
        } else {
            (None, "Resident back in bed; staff leaving")
        };
        events.push(self.command(i, call, StaffActionKind::Resolve, post_fall, msg.into(), false));
        let m = &self.members[i];
        let (walk, _) = walk_between(map, m.pos, m.station, m.yaw, self.timing.walk_speed_m_s);
        Phase::Returning(walk)
    }

    /// Member `i`'s command on `call`'s episode.
    fn command(
        &self,
        i: usize,
        call: usize,
        action: StaffActionKind,
        post_fall: Option<PostFallChecks>,
        message: String,
        scripted_error: bool,
    ) -> StaffCommandOut {
        let c = &self.calls[call];
        StaffCommandOut {
            slot: c.slot,
            episode: c.episode,
            action,
            by: self.members[i].id.clone(),
            post_fall,
            message,
            scripted_error,
        }
    }
}

/// How far a carer opening the bathroom door keeps their body outside the
/// circle its leaf sweeps, m [D].
pub const DOOR_SWEEP_CLEARANCE_M: f32 = 0.10;
/// The bathroom check point's distance into the room the door swings into,
/// from the doorway's middle on the wall's centre line, m [D] (where staff
/// stood before the door had a leaf).
pub const CHECK_FROM_DOORWAY_M: f32 = 0.5;

/// The apartment's bathroom door, without its angle (vigil_contract::door).
fn bath_door(layout: &vigil_contract::Layout) -> vigil_contract::door::LeafFrame {
    vigil_contract::door::leaf_frame(layout, vigil_world::apartment::BATH_DOOR_ID).expect("the apartment's bathroom door has a leaf")
}

/// Where staff stand to check the bathroom once its door is open (the
/// apartment's frame): `CHECK_FROM_DOORWAY_M` in front of the doorway's
/// middle, in the room its leaf swings into.
pub fn bathroom_check_point(layout: &vigil_contract::Layout) -> [f32; 2] {
    let f = bath_door(layout);
    f.point(f.width_m / 2.0, CHECK_FROM_DOORWAY_M - f.half_wall_m)
}

/// Where staff wait while they open the bathroom door (the apartment's
/// frame): on its latch side, beyond the latch jamb along the wall, their
/// body (`BODY_RADIUS_M`) outside the circle the leaf sweeps about its hinge
/// by `DOOR_SWEEP_CLEARANCE_M`, and as far off the wall's face. Every part of
/// the leaf, at any angle, is within its sweep radius of the hinge, so the
/// leaf never meets them there.
pub fn bathroom_wait_point(layout: &vigil_contract::Layout) -> [f32; 2] {
    let f = bath_door(layout);
    let off = crate::give_way::BODY_RADIUS_M + DOOR_SWEEP_CLEARANCE_M;
    f.point(f.sweep_radius_m() + off, off)
}

/// `bathroom_check_point` in apartment `slot`, in wing coordinates.
pub fn bathroom_door(wing: &Wing, slot: usize) -> [f32; 2] {
    wing.slots[slot].placement.to_wing(bathroom_check_point(&wing.apartment.layout))
}

/// `bathroom_wait_point` in apartment `slot`, in wing coordinates.
pub fn bathroom_door_wait(wing: &Wing, slot: usize) -> [f32; 2] {
    wing.slots[slot].placement.to_wing(bathroom_wait_point(&wing.apartment.layout))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout;

    use vigil_core::care::Severity;
    use vigil_nodes::msg::EpisodeCallMsg;

    /// A call an episode made, as `World::take_calls` hands it over.
    fn staff_call(kind: EventKind, episode: EpisodeKeyMsg, fell: bool, assignment: Assignment) -> StaffCall {
        StaffCall { episode, call: EpisodeCallMsg { t: vigil_nodes::msg::MonoS::new(1.0), kind, assignment }, fell }
    }

    const T: bool = true;
    const F: bool = false;

    /// What the simulated staff answered before the home's policy was
    /// applied, written out (the rule was vigil-wing staff.rs `needs_staff`,
    /// deleted with N-24: every Alarm, every long bathroom stay, and a bed
    /// exit of a resident with a wander risk, with no night condition). Per
    /// kind, per severity [Info, Alert, Alarm], the four residents and times
    /// [plain by day, plain at night, wander-risk by day, wander-risk at night].
    ///
    /// The third column is the product's default care plan (vigil_care::defaults,
    /// what an unprovisioned room node runs), per severity [by day, at night]:
    /// its one resident is unknown, so treated as at risk (the bed-exit flag set).
    /// `CALLS`: an Alert or an Alarm calls staff, day and night; `ALARMS`: only
    /// an Alarm does; the bed exit's own row: an Alert calls at night only (the
    /// bed-exit flag), an Alarm always. The engineering review's ruling 2: the defaults are not quieter than
    /// the commissioned demo (`the_product_defaults_call_staff_wherever_the_demo_policy_does`).
    const OLD_RULE: [(EventKind, [[bool; 4]; 3], [[bool; 2]; 3]); 30] = {
        use EventKind as K;
        [
            (K::StateChanged, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::SittingOnBedEdge, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], CALLS),
            (K::BedExit, [[F, F, T, T], [F, F, T, T], [T, T, T, T]], [[F, F], [F, T], [T, T]]),
            (K::WalkingWithoutAid, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::AidOutOfReach, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::Fall, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::LongBathroomStay, [[T, T, T, T], [T, T, T, T], [T, T, T, T]], CALLS),
            (K::RobotDispatched, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::RobotArrived, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::RobotBroughtAid, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::RobotBreathingCheck, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::StaffAcknowledged, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::StaffArrived, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::Resolved, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::RobotDepthCheck, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::RobotCameraOpened, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::RobotCameraClosed, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::AtApartmentDoor, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], CALLS),
            (K::LeftApartment, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], CALLS),
            (K::ECall, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::ECallCancelled, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::PendantNotHeard, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], CALLS),
            (K::PendantHeardAgain, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::PendantLowBattery, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], CALLS),
            (K::AudioCallOpened, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::AudioCallClosed, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::RobotStoodDown, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::RobotSafetyStop, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::CareNotProvisioned, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
            (K::CareProvisioned, [[F, F, F, F], [F, F, F, F], [T, T, T, T]], ALARMS),
        ]
    };
    /// The defaults column's two rows: an Alert or an Alarm calls, day and night.
    const CALLS: [[bool; 2]; 3] = [[F, F], [T, T], [T, T]];
    /// Only an Alarm calls.
    const ALARMS: [[bool; 2]; 3] = [[F, F], [F, F], [T, T]];

    /// Every kind is in the table: this match stops compiling when one is added.
    fn listed(k: EventKind) -> bool {
        use EventKind as K;
        match k {
            K::StateChanged | K::SittingOnBedEdge | K::BedExit | K::WalkingWithoutAid | K::AidOutOfReach | K::Fall | K::LongBathroomStay => true,
            K::RobotDispatched | K::RobotArrived | K::RobotBroughtAid | K::RobotBreathingCheck | K::RobotDepthCheck => true,
            K::RobotCameraOpened | K::RobotCameraClosed | K::RobotStoodDown | K::RobotSafetyStop => true,
            K::StaffAcknowledged | K::StaffArrived | K::Resolved => true,
            K::AtApartmentDoor | K::LeftApartment => true,
            K::ECall | K::ECallCancelled | K::PendantNotHeard | K::PendantHeardAgain | K::PendantLowBattery => true,
            K::AudioCallOpened | K::AudioCallClosed => true,
            K::CareNotProvisioned | K::CareProvisioned => true,
        }
    }

    /// Where the demo policy is meant to differ from the old rule, each
    /// (kind, severity, wander-risk resident, night):
    /// - a wander-risk resident's bed exit by day no longer calls: the
    ///   per-resident flag is for the bed exit at night, as the old rule's
    ///   own doc and the ledger described it ("a night-time bed exit"); the
    ///   old code had no night condition, and the care rules raise BedExit by
    ///   day too (vigil_care rules.rs: from in bed to standing or walking, at
    ///   any hour);
    /// - Info never calls (it is logged only, and opens no episode): the old
    ///   rule called on an Info long bathroom stay or a wander-risk
    ///   resident's Info bed exit, which the care rules never raise (both are
    ///   Alerts), so nothing reachable changes.
    const INTENDED: [(EventKind, Severity, bool, bool); 7] = [
        (EventKind::BedExit, Severity::Info, true, false),
        (EventKind::BedExit, Severity::Info, true, true),
        (EventKind::BedExit, Severity::Alert, true, false),
        (EventKind::LongBathroomStay, Severity::Info, false, false),
        (EventKind::LongBathroomStay, Severity::Info, false, true),
        (EventKind::LongBathroomStay, Severity::Info, true, false),
        (EventKind::LongBathroomStay, Severity::Info, true, true),
    ];

    #[test]
    fn the_demo_policy_calls_staff_as_the_old_rule_did_for_every_kind_severity_resident_and_time_but_the_intended_differences() {
        let home = vigil_world::demo_home::home();
        let policy = demo_policy();
        // The table's two residents are the demo home's: the flag is set exactly where the wander risk is.
        for r in &home.residents {
            assert_eq!(r.alarm_thresholds.bed_exit_call_at_night, r.alarm_thresholds.wander_risk, "{}", r.resident_id);
        }
        assert!(OLD_RULE.iter().all(|(k, _, _)| listed(*k)));
        let mut kinds: Vec<_> = OLD_RULE.iter().map(|(k, _, _)| format!("{k:?}")).collect();
        kinds.dedup();
        assert_eq!(kinds.len(), 30, "every kind once");
        let mut differences = Vec::new();
        for (kind, by_severity, _) in OLD_RULE {
            for (s, severity) in [Severity::Info, Severity::Alert, Severity::Alarm].into_iter().enumerate() {
                for (c, (flagged, night)) in [(false, false), (false, true), (true, false), (true, true)].into_iter().enumerate() {
                    let resident = vigil_care::ResidentAt { bed_exit_call_at_night: flagged, night };
                    let now = vigil_care::calls_staff(&policy, kind, severity, resident);
                    if now != by_severity[s][c] {
                        differences.push((kind, severity, flagged, night));
                    }
                }
            }
        }
        assert_eq!(differences, INTENDED.to_vec(), "the demo policy differs from the old rule only where intended");
        assert!(INTENDED.iter().all(|&(k, s, f, n)| !vigil_care::calls_staff(&policy, k, s, vigil_care::ResidentAt { bed_exit_call_at_night: f, night: n })));
    }

    /// The demo home's policy as the room nodes run it: through the product's mapping.
    fn demo_policy() -> vigil_care::DispatchPolicy {
        let home = vigil_world::demo_home::home();
        let zones = vigil_world::world::exit_zone_polygons(&vigil_world::apartment::build());
        let plan = vigil_nodes::msg::CarePlanMsg::commissioned(home.thresholds("resident-6").unwrap(), &home.dispatch_policy, false, zones);
        plan.unwrap().dispatch_policy()
    }

    /// The engineering review's ruling 2: the product's default care plan (what an
    /// unprovisioned room node runs) calls staff wherever the demo home's
    /// commissioned policy does, for every kind, severity, resident and time;
    /// and it does what the table's defaults column says.
    #[test]
    fn the_product_defaults_call_staff_wherever_the_demo_policy_does() {
        let demo = demo_policy();
        let defaults = vigil_nodes::msg::CarePlanMsg::product_defaults();
        let (policy, flag) = (defaults.dispatch_policy(), defaults.bed_exit_call_at_night);
        let mut louder = 0;
        for (kind, _, by_severity) in OLD_RULE {
            for (s, severity) in [Severity::Info, Severity::Alert, Severity::Alarm].into_iter().enumerate() {
                for (c, night) in [false, true].into_iter().enumerate() {
                    let d = vigil_care::calls_staff(&policy, kind, severity, vigil_care::ResidentAt { bed_exit_call_at_night: flag, night });
                    assert_eq!(d, by_severity[s][c], "{kind:?} {severity:?}, night {night}: the defaults column");
                    for flagged in [false, true] {
                        let by_demo = vigil_care::calls_staff(&demo, kind, severity, vigil_care::ResidentAt { bed_exit_call_at_night: flagged, night });
                        assert!(d || !by_demo, "{kind:?} {severity:?}, night {night}: the demo calls and the defaults do not");
                        louder += usize::from(d && !by_demo);
                    }
                }
            }
        }
        // More calls on an unprovisioned node (the trade, vigil_care::defaults): the five listed
        // Alerts the demo does not list (bed edge, door, left the apartment, pendant not heard,
        // pendant battery), day and night, for both demo residents (5 x 2 x 2), and the bed exit
        // at night for the resident the demo does not flag (1).
        assert_eq!(louder, 21);
    }

    #[test]
    fn a_call_to_every_carer_goes_to_the_first_free_one_and_the_nearest_free_one_otherwise() {
        let w = layout::build();
        let ep = EpisodeKeyMsg { boot: 2, nonce: 0x5eed, id: 1 };
        for (assignment, want) in [(Assignment::NotifyAll, 0), (Assignment::NearestFree, 1)] {
            let mut team = StaffTeam::new(&w);
            // The second carer stands at the door of the last apartment, the first at the station.
            let last = w.slots.len() - 1;
            team.members[1].pos = bathroom_door(&w, last);
            team.call(1.0, last, last, staff_call(EventKind::LongBathroomStay, ep, false, assignment), None);
            // A long stay's carer goes to the bathroom door.
            assert_eq!(team.assignee(0, bathroom_door(&w, last)), Some(want), "{assignment:?}");
        }
    }

    #[test]
    fn the_bathroom_check_point_is_free_and_in_the_bedroom() {
        let w = layout::build();
        let map = w.map.inflated(0.22);
        for (i, s) in w.slots.iter().enumerate() {
            let p = bathroom_door(&w, i);
            assert_eq!(w.slot_at(p), Some(i), "{} {p:?}", s.id);
            assert!(
                map.nearest_free(p).is_some_and(|q| dist(p, q) < 0.3),
                "{} {p:?} blocked",
                s.id
            );
        }
    }

    #[test]
    fn a_second_call_for_the_same_apartment_is_merged_and_a_fall_joining_it_needs_the_checks() {
        let w = layout::build();
        let mut team = StaffTeam::new(&w);
        let ep = EpisodeKeyMsg { boot: 2, nonce: 0x5eed, id: 1 };
        team.call(1.0, 0, 0, staff_call(EventKind::BedExit, ep, false, Assignment::NearestFree), None);
        assert!(!team.calls[0].fall_alarm);
        team.call(2.0, 0, 0, staff_call(EventKind::BedExit, ep, true, Assignment::NearestFree), None);
        assert_eq!(team.calls.len(), 1);
        assert!(team.calls[0].fall_alarm, "its resolution carries the post-fall checks");
    }

    #[test]
    fn a_carer_with_the_resident_helps_them_up_after_the_checks_whatever_the_call_was_for() {
        let w = layout::build();
        let mut team = StaffTeam::new(&w);
        let ep = EpisodeKeyMsg { boot: 2, nonce: 0x5eed, id: 1 };
        // Called for walking without the aid; with the resident from 187 s.
        team.call(138.9, 0, 0, staff_call(EventKind::WalkingWithoutAid, ep, false, Assignment::NearestFree), None);
        team.members[0].phase = Phase::WithResident { call: 0, since: 187.1 };
        assert!(!team.ctx_for(200.0, 0).staff_helping, "no fall seen: nothing to help up");
        // The carer kneels beside her at 188.5 s: the checks run from then.
        team.calls[0].checks_from = Some(188.5);
        assert!(!team.ctx_for(188.5 + POST_FALL_CHECKS_S - 0.1, 0).staff_helping, "the checks first");
        assert!(!team.ctx_for(188.5 + POST_FALL_CHECKS_S, 0).staff_helping, "then room for her to sit up");
        team.calls[0].room_made = true;
        assert!(team.ctx_for(188.5 + POST_FALL_CHECKS_S, 0).staff_helping);
        assert!(!team.calls[0].fall_alarm, "the room node raised no fall: no scripted error to make");
    }

    /// The scripted carer error counts from the fall the carer sees: a carer
    /// already with the resident (called by WalkingWithoutAid) taps Resolve
    /// `after_fall_s` after she falls, once the room node's Fall has joined
    /// the call; never before the fall however long after arriving, and once.
    #[test]
    fn the_scripted_early_resolve_counts_from_the_fall_the_carer_sees() {
        use crate::plan::PREMATURE_RESOLVE_AFTER_S as AFTER_S;
        let w = layout::build();
        let mut team = StaffTeam::new(&w);
        let ep = EpisodeKeyMsg { boot: 2, nonce: 0x5eed, id: 1 };
        let error = Some(CarerError::ResolvesBeforeChecks { after_fall_s: AFTER_S });
        team.call(138.9, 0, 0, staff_call(EventKind::WalkingWithoutAid, ep, false, Assignment::NearestFree), error);
        // With the resident from 187.1 s, no fall yet: never due.
        team.members[0].phase = Phase::WithResident { call: 0, since: 187.1 };
        assert!(!scripted_resolve_due(&team.calls[0], 187.1 + 100.0));
        // She falls at 250.0 s, seen by the carer there; not due before the room node's Fall joins the call.
        team.calls[0].seen_down_t = Some(250.0);
        assert!(!scripted_resolve_due(&team.calls[0], 260.0), "no Fall raised on the call yet");
        team.call(251.2, 0, 0, staff_call(EventKind::WalkingWithoutAid, ep, true, Assignment::NearestFree), None);
        assert!(team.calls[0].fall_alarm && team.calls.len() == 1, "the Fall joins the open call");
        assert!(!scripted_resolve_due(&team.calls[0], 250.0 + AFTER_S - 0.01));
        assert!(scripted_resolve_due(&team.calls[0], 250.0 + AFTER_S));
        team.calls[0].carer_error_made = true;
        assert!(!scripted_resolve_due(&team.calls[0], 300.0), "made once");
    }

    /// Resident 1 of tonight's plan in apartment 1, in bed, her walker (the
    /// test's stand-in for the World's, `aid::TestWalker`) at her bed place;
    /// and the people map (the wing's map grown by the body's 0.22 m).
    fn resident_1_by_her_bed(w: &Wing) -> (Grid, WingResident, crate::aid::TestWalker) {
        let map = w.map.inflated(0.22);
        let plan = crate::plan::tonight().into_iter().find(|p| p.profile.number == 1).unwrap();
        let s = &w.slots[0];
        let r = WingResident::new("resident-1", 0, plan, s.places, s.placement, w.lounge);
        let walker = crate::aid::TestWalker::at(r.bed_place().unwrap());
        (map, r, walker)
    }

    /// What a carer kneeling in the wing keeps clear of in these tests: its
    /// walls and furniture, every apartment's door leaves at rest with its
    /// bathroom door open (as every run starts, `ResidentCtx::default`), and
    /// `walkers` and `robots` (wing frame).
    fn test_scene(w: &Wing, walkers: &[vigil_nav::Pose2], robots: &[[f32; 2]], at: [f32; 2]) -> KneelScene {
        let open = vigil_contract::DoorFrame { id: vigil_world::apartment::BATH_DOOR_ID.into(), open_rad: vigil_contract::door::DOOR_OPEN_RAD };
        let doors: Vec<vigil_contract::DoorFrame> = w
            .slots
            .iter()
            .flat_map(|s| vigil_world::world::doors_at_rest(&w.apartment.layout, std::slice::from_ref(&open), true).into_iter().map(move |d| vigil_contract::DoorFrame { id: format!("{}/{}", s.id, d.id), ..d }))
            .collect();
        kneel_scene(w, &vigil_world::footprint::named_obstacles(&w.layout), &doors, walkers, robots, at)
    }

    /// One fall of the every-fall test's nights, where both its tests go on from: resident
    /// 1's scripted night (`night`) for `profile` in their own apartment, the walker at its
    /// start, the robot docked, stepped by `dt` until she is on the floor at `t`.
    struct Fallen {
        slot: usize,
        id: String,
        r: WingResident,
        walker: crate::aid::TestWalker,
        robot: [f32; 2],
        t: f32,
    }

    fn fallen(w: &Wing, night: &crate::plan::NightPlan, profile: vigil_day::residents::Profile, nav: &mut crate::walks::PeopleNav, dt: f32) -> Fallen {
        let slot = profile.number as usize - 1;
        let s = &w.slots[slot];
        let id = profile.id();
        let plan = crate::plan::NightPlan { profile, ..night.clone() };
        let mut r = WingResident::new(&id, slot, plan, s.places, s.placement, w.lounge);
        let start = s.placement.to_wing(w.apartment.places.walker_start);
        let mut walker = crate::aid::TestWalker::at(vigil_nav::Pose2 { x: start[0], y: start[1], yaw: s.placement.yaw_to_wing(0.0) });
        let dock = w.apartment.places.robot_dock;
        let robot = s.placement.to_wing([dock.x, dock.y]);
        let mut t = 0.0;
        while !r.on_floor() {
            r.step(t, dt, ResidentCtx { walker: Some(walker.w), robot: Some(robot), ..Default::default() }, nav);
            walker.step(r.hands, r.pos, r.yaw, r.walk_speed_m_s(), dt);
            t += dt;
            assert!(t < 900.0, "{id} falls");
        }
        Fallen { slot, id, r, walker, robot, t }
    }

    /// Bathroom work item 0: a carer with the resident kneels only while the
    /// resident is truly on the floor, and only at their kneel point beside
    /// her chest (#254). Here resident 1's night: with her on the bed edge the
    /// carer stands; after her fall, walks to the kneel point (standing) and
    /// kneels there; once she is up from the floor, stands.
    #[test]
    fn a_carer_kneels_only_beside_a_resident_on_the_floor() {
        let w = layout::build();
        let (map, mut r, mut walker) = resident_1_by_her_bed(&w);
        let mut nav = crate::walks::PeopleNav::of(&w);
        let (dt, mut t) = (0.01, 0.0);
        let mut advance = |r: &mut WingResident, t: &mut f32, until: &dyn Fn(&WingResident) -> bool| {
            while !until(r) {
                // Helped up once on the floor (the checks are not this test's).
                let ctx = ResidentCtx { walker: Some(walker.w), staff_helping: r.on_floor(), ..Default::default() };
                r.step(*t, dt, ctx, &mut nav);
                walker.step(r.hands, r.pos, r.yaw, r.walk_speed_m_s(), dt);
                *t += dt;
                assert!(*t < 600.0, "resident 1's night reaches the state");
            }
        };
        let mut team = StaffTeam::new(&w);
        team.call(0.0, 0, 0, staff_call(EventKind::BedExit, EpisodeKeyMsg { boot: 2, nonce: 0x5eed, id: 1 }, false, Assignment::NearestFree), None);
        team.queue.clear();
        team.calls[0].staff = Some(0);
        let scene = |_: usize, at: [f32; 2]| test_scene(&w, &[], &[], at);
        let step = |team: &mut StaffTeam, r: &WingResident, t: f32| {
            team.step(t, dt, std::slice::from_ref(r), &[None], &[vigil_contract::door::DOOR_OPEN_RAD], &scene, &w, &map);
            team.members[0].kneeling()
        };
        let with_her = |team: &mut StaffTeam, r: &WingResident, t: f32| {
            team.members[0].pos = [r.pos[0] + 0.5, r.pos[1]];
            team.members[0].phase = Phase::WithResident { call: 0, since: t };
            step(team, r, t)
        };
        advance(&mut r, &mut t, &|r| r.state == vigil_core::state::PersonState::SittingOnBedEdge);
        assert!(!with_her(&mut team, &r, t), "beside her on the bed edge, the carer stands");
        advance(&mut r, &mut t, &|r| r.on_floor());
        assert!(!with_her(&mut team, &r, t), "seeing her on the floor, the carer walks to the kneel point first");
        while !step(&mut team, &r, t) {
            assert!(matches!(team.members[0].phase, Phase::ToKneel { .. }), "on the way to the kneel point");
            assert!(team.calls[0].checks_from.is_none(), "the checks start at the kneel");
            t += dt;
            assert!(t < 600.0, "the carer kneels");
        }
        let k = team.calls[0].kneels.last().expect("a kneel record");
        assert!(k.fallback.is_none() && dist(team.members[0].pos, k.at) < 1e-5, "{}", k.line());
        assert_eq!(team.calls[0].checks_from, Some(t), "the checks from the kneel");
        advance(&mut r, &mut t, &|r| !r.on_floor());
        assert!(!with_her(&mut team, &r, t), "once she is up, the carer stands");
    }

    /// #254: every fall in the test nights. Resident 1's scripted night (her
    /// bathroom visit, the walker out of reach, and the fall on the walk
    /// back) for each resident of the roster in their own apartment, the
    /// robot docked, the carer called from the nurse station by the fall's
    /// alarm as the night calls them (`StaffTeam::call`, the nearest free
    /// one), until she is up. Every rule, checked apart from the code that
    /// chose (`first_by_every_rule`):
    /// - the kneel: a point was chosen and the carer kneels at
    ///   it, in its yaw: the first point of `kneel::search_order` within reach
    ///   where a turn (the first of `KNEEL_TURNS_DEG` that does) keeps her
    ///   lying body `BODY_CLEAR_M` away and every limb `LIMB_MARGIN_M` from
    ///   the walls, the furniture, the door leaves, the walker and the robot,
    ///   with none of those between the point and her chest
    ///   (`kneel::kneel_breaks`), and a walk there (`approach`);
    /// - on the walk there, the carer's pelvis keeps out of her body grown by
    ///   a walking body, but for the start and the last step in (to within a
    ///   cell of the people map);
    /// - the checks run from the kneel. Then the carer makes room for her to
    ///   sit up: they stay only if, kneeling and standing there, they keep
    ///   every rule with her lying and sat up; else they stand aside at the
    ///   first point of the search, standing and with no reach rule, that
    ///   keeps every rule with her lying and sat up, with a walk there round
    ///   her lying (she sits up once they are there). She is
    ///   helped up when both are done, not before;
    /// - every step she is on the floor with the carer within 2 m, before
    ///   any walker fetch, the bodies keep `BODY_CLEAR_M`: walking, turning
    ///   and standing up as much as in the poses held beside her (kneeling at
    ///   the point, or standing where they stood aside, in its yaw); in those
    ///   the carer's limbs keep clear of the scene too. On the walk in too,
    ///   before they see her (`Phase::Going`: they stop short of her body);
    /// - no point chosen (the fallback) only where her body lies in a wall,
    ///   the furniture or a door leaf (ledger N-68: the wing's falls are not
    ///   yet checked against them)
    ///   and the test's own search finds none either; the record says so with
    ///   every refusal. Never on resident 1's own night, the showcase night's
    ///   one fall.
    ///
    /// Printed (`--nocapture`): each fall's kneel and sit-up line, the least
    /// clearance on the walk there, and the least body clearance over the
    /// held poses, over the moves near her (walking, turning in place, rising
    /// from the kneel), and over the steps from the fetch on.
    #[test]
    fn every_fall_in_the_test_nights_kneels_beside_her_chest_by_every_rule() {
        use vigil_world::kneel::{bodies_clear_m, carer_in, facing, joints, kneel_breaks, kneel_point, search_order, BODY_CLEAR_M, BODY_SEGMENTS, KNEEL_POSE, KNEEL_TURNS_DEG, STAND_POSE, WALK_POSE};
        let w = layout::build();
        let map = w.map.inflated(crate::give_way::BODY_RADIUS_M);
        let mut nav = crate::walks::PeopleNav::of(&w);
        let dt = 0.01;
        let w_ref = &w;
        let night = crate::plan::tonight().into_iter().find(|p| p.profile.number == 1).unwrap();
        assert!(night.aid_out_of_reach && matches!(night.kind, crate::plan::NightKind::Bathroom { fall_after_m: Some(_), .. }));
        let speed = StaffTeam::new(&w).timing.walk_speed_m_s;
        // The first point of the search where a turn keeps every rule and a walk from `from` (and its yaw) gets
        // there, round her first pose (the one she lies in while they walk): the point and the turn.
        let first_by_every_rule = |id: &str, pose: (vigil_contract::Posture, vigil_core::state::PersonState), within_reach: bool, her: &[PersonFrame], from: Pose2, scene: &KneelScene| -> Option<([f32; 2], f32)> {
            let (chest, order) = search_order(id, pose, within_reach, &her[0], [from.x, from.y]).unwrap();
            order.iter().filter(|p| p.in_reach).find_map(|p| {
                let turn = KNEEL_TURNS_DEG.iter().copied().find(|&t| kneel_breaks(&carer_in(id, pose, p.at, facing(p.at, chest) + t.to_radians()), her, scene).is_ok())?;
                approach(&map, id, from, Pose2 { x: p.at[0], y: p.at[1], yaw: facing(p.at, chest) + turn.to_radians() }, &her[..1], scene, speed).ok()?;
                Some((p.at, turn))
            })
        };
        let (mut falls, mut fell_back) = (0, Vec::<String>::new());
        'fall: for profile in vigil_day::residents::roster() {
            let Fallen { slot, id, mut r, mut walker, robot, mut t } = fallen(&w, &night, profile, &mut nav, dt);
            let s = &w.slots[slot];
            falls += 1;
            // Each obstacle her body lies in as she fell (resident.rs: where she was on her walk back, turned a
            // right angle, unchecked against the walls): her keypoints' least gap to it is negative.
            let fell_in: Vec<String> = {
                let jh = joints(&crate::posture::resident_frame(&r));
                let gap = |rect: &vigil_nav::shape::Rect| jh.iter().map(|k| rect.disc_gap([k[0] as f32, k[1] as f32], 0.0)).fold(f32::INFINITY, f32::min);
                test_scene(&w, &[walker.w], &[robot], r.pos).obstacles.iter().filter(|(_, rect)| gap(rect) < 0.0).map(|(n, rect)| format!("{n}, {:.3} m into it", -gap(rect))).collect()
            };
            println!("{id} in {}: fell at {t:.2} s, her pelvis ({:.4}, {:.4}), yaw {:.4} rad, her body in {fell_in:?}", s.id, r.pos[0], r.pos[1], r.yaw);
            let mut team = StaffTeam::new(&w);
            team.call(t, slot, 0, staff_call(EventKind::Fall, EpisodeKeyMsg { boot: 2, nonce: 0x5eed, id: 1 }, true, Assignment::NearestFree), None);
            let [mut on_way, mut still, mut walking, mut after_fetch, mut going_in] = [f32::INFINITY; 5];
            let mut walking_at = String::new();
            let (mut knelt, mut room, mut helped, mut walk_from, mut fetched) = (None::<f32>, None::<f32>, None::<f32>, None::<[f32; 2]>, false);
            let her_bones = |r: &WingResident| {
                let j = joints(&crate::posture::resident_frame(r));
                BODY_SEGMENTS.map(|(a, b)| ([j[a][0] as f32, j[a][1] as f32], [j[b][0] as f32, j[b][1] as f32]))
            };
            while r.on_floor() {
                let walker_now = walker.w;
                let scene = move |_: usize, at: [f32; 2]| test_scene(w_ref, &[walker_now], &[robot], at);
                let ctx = ResidentCtx { walker: Some(walker.w), robot: Some(robot), ..team.ctx_for(t, 0) };
                if ctx.staff_helping && helped.is_none() {
                    let (k, rm) = (knelt.expect("helped up only after the kneel"), room.expect("helped up only once room is made"));
                    assert!((t - rm.max(k + POST_FALL_CHECKS_S)).abs() <= 1.5 * dt, "{id}: helped up at {t:.2} s, knelt at {k:.2} s, room at {rm:.2} s");
                    helped = Some(t);
                }
                r.step(t, dt, ctx, &mut nav);
                walker.step(r.hands, r.pos, r.yaw, r.walk_speed_m_s(), dt);
                team.step(t, dt, std::slice::from_ref(&r), &[Some(walker.w)], &[vigil_contract::door::DOOR_OPEN_RAD], &scene, &w, &map);
                let m = &team.members[team.calls[0].staff.expect("the call has a carer")];
                let call = &team.calls[0];
                fetched |= matches!(m.phase, Phase::FetchingAid { .. });
                if let (Phase::ToKneel { .. }, Some(k)) = (&m.phase, call.kneels.last()) {
                    // On the way: out of her body grown by a walking body, but for the start (to the
                    // people map's free cell nearest where they stood) and the step in.
                    let from = *walk_from.get_or_insert(m.pos);
                    if dist(m.pos, from) > crate::give_way::BODY_RADIUS_M && dist(m.pos, k.at) > KNEEL_STEP_IN_M {
                        on_way = on_way.min(her_bones(&r).iter().map(|&(a, b)| vigil_nav::geom::segment_distance(m.pos, a, b)).fold(f32::INFINITY, f32::min));
                    }
                }
                let (carer_now, her_now) = (crate::posture::staff_frame(m), crate::posture::resident_frame(&r));
                if m.kneeling() && knelt.is_none() {
                    knelt = Some(t);
                    let k = call.kneels.last().expect("a kneel record").clone();
                    let (her, now) = ([her_now.clone()], scene(0, r.pos));
                    let start = Pose2 { x: k.from[0], y: k.from[1], yaw: k.from_yaw };
                    if k.fallback.is_some() {
                        let no = kneel_point(&m.id, &her, k.from, &now, |q, y| approach(&map, &m.id, start, Pose2 { x: q[0], y: q[1], yaw: y }, &her, &now, speed).map(|_| ())).err();
                        let inside = &fell_in;
                        let chest = vigil_world::kneel::chest_and_axis(&her_now).map(|c| c.0);
                        let walking_there = bodies_clear_m(&carer_in(&m.id, WALK_POSE, k.from, k.from_yaw), &her_now);
                        let why = format!("{id} in {}: {}\nfrom {:?} (walking there {walking_there:.3} m from her), her pelvis {:?} yaw {:.2}, chest {chest:?}, her body in {inside:?}: {:?}", s.id, k.line(), k.from, r.pos, r.yaw, no.map(|n| n.points));
                        // A fallback only where her body lies in a wall, the furniture or a door leaf (N-68), and no
                        // point keeps every rule by the test's own search; recorded with its reasons.
                        assert!(!inside.is_empty() && first_by_every_rule(&m.id, KNEEL_POSE, true, &her, start, &now).is_none(), "{why}");
                        assert!(k.fallback.as_ref().is_some_and(|f| f.starts_with("no point beside her chest in ")), "{why}");
                        println!("{id} in {}: {}; her body in {inside:?}: no point keeps every rule (a fallback, recorded)", s.id, k.line());
                        fell_back.push(id.clone());
                        continue 'fall;
                    }
                    assert!(dist(m.pos, k.at) < 1e-5 && (m.yaw - k.yaw).abs() < 1e-5, "{id}: kneels at the point, in its yaw");
                    assert_eq!((k.knelt_t, call.checks_from), (Some(t), Some(t)), "{id}: the checks from the kneel");
                    let (q, turn) = first_by_every_rule(&m.id, KNEEL_POSE, true, &her, start, &now).expect("a kneel point by every rule");
                    assert!(dist(q, k.at) < 1e-5 && turn == k.turn_deg, "{id}: the first point by every rule is {q:?} turned {turn}: {}", k.line());
                    assert!(on_way >= crate::give_way::BODY_RADIUS_M - map.res, "{id}: {on_way:.3} m from her bones on the way");
                }
                if call.room_made && room.is_none() {
                    room = Some(t);
                    let k = call.kneels.last().expect("a kneel record");
                    let su = k.sit_up.clone().expect("how room was made");
                    assert!(su.fallback.is_none(), "{id} in {}: {}", s.id, k.line());
                    let both = [her_now.clone(), crate::posture::sat_up_pose(&r).expect("lying until helped up")];
                    let now = scene(0, r.pos);
                    match su.aside {
                        None => {
                            for p in [KNEEL_POSE, STAND_POSE] {
                                assert!(kneel_breaks(&carer_in(&m.id, p, m.pos, m.yaw), &both, &now).is_ok(), "{id}: stays, clear of her lying and sat up {p:?}");
                            }
                        }
                        Some((at, yaw)) => {
                            assert!(dist(m.pos, at) < 1e-5 && (m.yaw - yaw).abs() < 1e-5 && !m.kneeling(), "{id}: standing aside there, in its yaw");
                            let (q, turn) = first_by_every_rule(&m.id, STAND_POSE, false, &both, Pose2 { x: k.at[0], y: k.at[1], yaw: k.yaw }, &now).expect("a point to stand aside at by every rule");
                            assert!(dist(q, at) < 1e-5 && turn == su.turn_deg, "{id}: the first point by every rule is {q:?} turned {turn}: {}", k.line());
                        }
                    }
                }
                if r.on_floor() && dist(m.pos, r.pos) < 2.0 {
                    let c = bodies_clear_m(&carer_now, &her_now);
                    // A pose held beside her: kneeling at the point, or standing where they stood aside, in its yaw.
                    let aside = call.kneels.last().and_then(|k| k.sit_up.as_ref()).and_then(|s| s.aside);
                    let held = m.kneeling() || (call.room_made && !m.walking && aside.is_some_and(|(at, yaw)| dist(m.pos, at) < 1e-5 && (m.yaw - yaw).abs() < 1e-5));
                    if fetched {
                        after_fetch = after_fetch.min(c);
                    } else if held {
                        still = still.min(c);
                        assert!(c >= BODY_CLEAR_M, "{id} at {t:.2} s: the carer {:?} {c:.3} m from her {:?}", carer_now.truth_state, her_now.truth_state);
                        assert_eq!(scene(0, r.pos).blocker(&joints(&carer_now)), None, "{id} at {t:.2} s: the carer {:?}", carer_now.truth_state);
                    } else if matches!(m.phase, Phase::Going { .. }) {
                        // The walk in, before they see her: they stop short of her body.
                        assert!(c >= BODY_CLEAR_M, "{id}: {c:.3} m apart at {t:.2} s on the walk in");
                        going_in = going_in.min(c);
                    } else {
                        // Moving near her (walking, turning in place, standing up from the kneel): the bodies'
                        // rule too, as `approach` checked the walk.
                        let doing = match m.phase {
                            Phase::ToKneel { .. } => "to the kneel",
                            Phase::StandingAside { .. } => "standing aside",
                            Phase::WithResident { .. } => "with her",
                            _ => "on the way",
                        };
                        let here = format!("at {t:.2} s, {doing}, the carer {:?}, she {:?}", carer_now.truth_state, her_now.truth_state);
                        assert!(c >= BODY_CLEAR_M, "{id}: {c:.3} m apart {here}");
                        if c < walking {
                            (walking, walking_at) = (c, here);
                        }
                    }
                }
                t += dt;
                assert!(t < 1800.0, "{id}: helped up");
            }
            assert!(helped.is_some(), "{id}: up from the floor only when helped");
            let k = team.calls[0].kneels.last().unwrap();
            println!(
                "{id} in {}: {}; on the walk there at least {on_way:.3} m from her bones; bodies at least {still:.3} m apart in the poses held, {walking:.3} m moving near her ({walking_at}), {after_fetch:.3} m from the fetch on; {going_in:.3} m on the walk in before they saw her",
                s.id,
                k.line()
            );
        }
        assert_eq!(falls, 8, "one fall per resident");
        println!("{} of {falls} falls with no point beside her chest, each with her body in a wall or the furniture: {fell_back:?}", fell_back.len());
        assert!(!fell_back.iter().any(|f| f == "resident-1"), "resident 1's own night (the showcase night's one fall) kneels beside her chest");
    }

    /// #254's state in a checkpoint (checkpoint.rs `FORMAT_VERSION` 3). The team is taken
    /// at the first step its carer walks to the kneel point (`Phase::ToKneel`), and at the
    /// first step they stand aside for her to sit up (`Phase::StandingAside`), encoded as a
    /// checkpoint encodes it (postcard). It decodes and encodes to the same bytes. Then,
    /// given what the team is given, it steps as the team it was taken from: the same
    /// commands and the same bytes every step until she is up. Resident 1's scripted night
    /// in each resident's apartment (the every-fall test's nights). The resume test
    /// (tests/checkpoint_resume.rs) stops a whole run only before the night's first fall.
    #[test]
    fn a_team_taken_on_the_way_to_the_kneel_or_standing_aside_steps_as_the_one_not_taken() {
        let w = layout::build();
        let map = w.map.inflated(crate::give_way::BODY_RADIUS_M);
        let mut nav = crate::walks::PeopleNav::of(&w);
        let dt = 0.01;
        let w_ref = &w;
        let night = crate::plan::tonight().into_iter().find(|p| p.profile.number == 1).unwrap();
        let bytes = |team: &StaffTeam| postcard::to_allocvec(team).expect("a team encodes");
        let doors = [vigil_contract::door::DOOR_OPEN_RAD];
        let mut taken: Vec<String> = Vec::new();
        for profile in vigil_day::residents::roster() {
            let Fallen { slot, id, mut r, mut walker, robot, mut t } = fallen(&w, &night, profile, &mut nav, dt);
            let mut team = StaffTeam::new(&w);
            team.call(t, slot, 0, staff_call(EventKind::Fall, EpisodeKeyMsg { boot: 2, nonce: 0x5eed, id: 1 }, true, Assignment::NearestFree), None);
            let mut copies: Vec<(&str, f32, StaffTeam)> = Vec::new();
            while r.on_floor() {
                let walker_now = walker.w;
                let scene = move |_: usize, at: [f32; 2]| test_scene(w_ref, &[walker_now], &[robot], at);
                let ctx = ResidentCtx { walker: Some(walker.w), robot: Some(robot), ..team.ctx_for(t, 0) };
                r.step(t, dt, ctx, &mut nav);
                walker.step(r.hands, r.pos, r.yaw, r.walk_speed_m_s(), dt);
                let commands = team.step(t, dt, std::slice::from_ref(&r), &[Some(walker.w)], &doors, &scene, &w, &map);
                let now = bytes(&team);
                for (phase, from, c) in copies.iter_mut() {
                    let theirs = c.step(t, dt, std::slice::from_ref(&r), &[Some(walker.w)], &doors, &scene, &w, &map);
                    assert_eq!(theirs, commands, "{id} at {t:.2} s: the team taken at {from:.2} s ({phase}) commands otherwise");
                    assert!(bytes(c) == now, "{id} at {t:.2} s: the team taken at {from:.2} s ({phase}) steps otherwise");
                }
                let m = &team.members[team.calls[0].staff.expect("the call has a carer")];
                let phase = match m.phase {
                    Phase::ToKneel { .. } => "to the kneel",
                    Phase::StandingAside { .. } => "standing aside",
                    _ => "",
                };
                if !phase.is_empty() && !copies.iter().any(|c| c.0 == phase) {
                    let decoded: StaffTeam = postcard::from_bytes(&now).expect("a team decodes");
                    assert!(bytes(&decoded) == now, "{id} at {t:.2} s ({phase}): decoded, then encoded: other bytes");
                    copies.push((phase, t, decoded));
                    taken.push(format!("{id} at {t:.2} s, {phase}"));
                }
                t += dt;
                assert!(t < 1800.0, "{id}: helped up");
            }
        }
        println!("taken: {taken:?}");
        for phase in ["to the kneel", "standing aside"] {
            assert!(taken.iter().any(|x| x.ends_with(phase)), "a team taken {phase}: {taken:?}");
        }
    }

    /// The bathroom door's two carer points follow its geometry (hinge
    /// jamb, width, swing side; vigil_contract::door::leaf_frame), at the
    /// layout's door (the en-suite's, `apartment::ensuite`: y 3.62–4.47). At
    /// the waiting point, a carer's body disc (`BODY_RADIUS_M`) keeps clear of
    /// the leaf at every angle, by at least `DOOR_SWEEP_CLEARANCE_M`; at the
    /// check point, it keeps clear of the open leaf. The waiting point is on
    /// the people map's free floor in every apartment. The exact disc-to-box
    /// distance is `LeafBox::distance_to` (vigil-nav has no shape test).
    /// Printed (`--nocapture`): the least clearance at the waiting point.
    #[test]
    fn the_carers_door_points_keep_clear_of_the_leaf_at_the_layouts_door() {
        use crate::give_way::BODY_RADIUS_M;
        use vigil_contract::door::{leaf_box, DOOR_OPEN_RAD};
        use vigil_world::apartment::BATH_DOOR_ID;
        let w = layout::build();
        let lay = &w.apartment.layout;
        let door = lay.openings.iter().find(|o| o.id == BATH_DOOR_ID).expect("the bathroom door");
        let (offset, width) = (door.offset_m, door.width_m);
        let (wait, check) = (bathroom_wait_point(lay), bathroom_check_point(lay));
        let (latch_y, hinge_y) = (offset, offset + width);
        assert!(wait[1] < latch_y && wait[0] < 4.44, "past the latch jamb in the bedroom, {wait:?}");
        assert!((check[1] - (offset + width / 2.0)).abs() < 1e-5 && (check[0] - 4.0).abs() < 1e-5, "{check:?}");
        let mut least = f32::INFINITY;
        for k in 0..=90 {
            let leaf = leaf_box(lay, BATH_DOOR_ID, DOOR_OPEN_RAD * k as f32 / 90.0).unwrap();
            let gap = leaf.distance_to(wait) - BODY_RADIUS_M;
            least = least.min(gap);
            assert!(gap >= DOOR_SWEEP_CLEARANCE_M - 1e-5, "{k}°: {gap:.3} m clear at the waiting point");
            assert!((leaf.hinge[1] - hinge_y).abs() < 1e-5);
        }
        println!("the bathroom door at y {offset:.2}-{hinge_y:.2}: waiting point ({:.2}, {:.2}), at least {least:.3} m clear of the leaf; check point ({:.2}, {:.2})", wait[0], wait[1], check[0], check[1]);
        let open = leaf_box(lay, BATH_DOOR_ID, DOOR_OPEN_RAD).unwrap();
        assert!(open.distance_to(check) >= BODY_RADIUS_M, "the check point in the open leaf");
        let map = w.map.inflated(BODY_RADIUS_M);
        for i in 0..w.slots.len() {
            let p = bathroom_door_wait(&w, i);
            assert_eq!(w.slot_at(p), Some(i));
            assert!(map.nearest_free(p).is_some_and(|q| dist(p, q) < 0.05), "apartment {i}: the waiting point {p:?} is blocked");
        }
    }

    /// A carer answering a long bathroom stay opens the closed bathroom door
    /// fully on arriving at it (door.rs), at the door's rate. The scripted
    /// long stay with resident 2's habit (closed): once she is in, the door
    /// closes, and stays closed until the carer arrives; it is open within
    /// the door's 1.5 s after that, and she comes out only through it. The
    /// carer waits clear of the door's swing while it opens, then steps in to
    /// the check point: at every step the leaf, at its angle then, keeps
    /// clear of the carer's body disc (`LeafBox::distance_to`).
    #[test]
    fn a_carer_answering_a_long_bathroom_stay_opens_the_closed_door_on_arrival() {
        use crate::door::{BathDoor, DOOR_RATE_RAD_S};
        use crate::give_way::BODY_RADIUS_M;
        use crate::plan::{tonight, NightKind};
        use vigil_contract::door::{leaf_box, DOOR_CLOSED_RAD};
        let w = layout::build();
        let map = w.map.inflated(0.22);
        let mut nav = crate::walks::PeopleNav::of(&w);
        let mut plan = tonight().into_iter().find(|p| p.kind == NightKind::LongBathroom).unwrap();
        plan.profile = vigil_day::residents::roster()[1].clone();
        assert_eq!(plan.profile.bath_door, vigil_day::residents::BathDoorHabit::Closed);
        let s = &w.slots[0];
        let mut r = WingResident::new("resident-2", 0, plan, s.places, s.placement, w.lounge);
        let mut team = StaffTeam::new(&w);
        let mut door = BathDoor::new();
        let (dt, mut t) = (0.01f32, 0.0f32);
        let (mut called, mut arrived, mut opened, mut was_inside) = (false, None::<f32>, None::<f32>, false);
        let (mut closest, mut stepped_in) = (f32::INFINITY, false);
        // Until she is back in bed after the visit.
        while !(called && r.in_bed()) {
            let ctx = ResidentCtx { bath_door_rad: door.open_rad(), ..team.ctx_for(t, 0) };
            r.step(t, dt, ctx, &mut nav);
            team.step(t, dt, std::slice::from_ref(&r), &[None], &[door.open_rad()], &|_, at| test_scene(&w, &[], &[], at), &w, &map);
            let before = door.open_rad();
            door.step(r.bath_door_set, team.opens_bath_door(0), dt);
            assert!((door.open_rad() - before).abs() <= DOOR_RATE_RAD_S * dt + 1e-6, "{t:.2} s");
            if team.opens_bath_door(0) {
                let leaf = leaf_box(&w.apartment.layout, vigil_world::apartment::BATH_DOOR_ID, door.open_rad()).unwrap();
                let carer = s.placement.to_local(team.members.iter().find(|m| matches!(m.phase, Phase::WithResident { .. })).unwrap().pos);
                let gap = leaf.distance_to(carer) - BODY_RADIUS_M;
                assert!(gap >= 0.0, "{t:.2} s: the leaf at {:.2} rad is {gap:.3} m into the carer at {carer:?}", door.open_rad());
                closest = closest.min(gap);
                stepped_in |= dist(carer, bathroom_check_point(&w.apartment.layout)) < 1e-4;
            }
            // The room node's long-stay call, here as soon as she sits behind the closed door.
            if !called && r.in_bathroom_waiting() && door.open_rad() == DOOR_CLOSED_RAD {
                team.call(t, 0, 0, staff_call(EventKind::LongBathroomStay, EpisodeKeyMsg { boot: 2, nonce: 0x5eed, id: 1 }, false, Assignment::NearestFree), None);
                called = true;
            }
            if team.opens_bath_door(0) && arrived.is_none() {
                assert_eq!(before, DOOR_CLOSED_RAD, "closed when the carer arrives");
                arrived = Some(t);
            }
            if called && arrived.is_none() {
                assert_eq!(door.open_rad(), DOOR_CLOSED_RAD, "{t:.2} s: closed until the carer comes");
            }
            if arrived.is_some() && opened.is_none() && door.is_open() {
                opened = Some(t);
            }
            let inside = r.in_bathroom();
            if was_inside && !inside {
                assert!(door.is_open(), "{t:.2} s: out through a door at {} rad", door.open_rad());
            }
            was_inside = inside;
            t += dt;
            assert!(t < 1200.0, "back in bed: {:?} at {:?}", r.state, r.pos);
        }
        let (arrived, opened) = (arrived.expect("the carer arrived"), opened.expect("the door opened"));
        assert!(opened - arrived <= 1.5 + 2.0 * dt, "open {:.2} s after the carer arrived", opened - arrived);
        assert!(stepped_in, "the carer stepped in to the check point once the door was open");
        eprintln!("the leaf came within {closest:.3} m of the carer's body");
    }

    /// #79: after the post-fall checks, the walker out of the fallen
    /// resident's reach, the carer fetches it and sets it down on the
    /// resident's grip pose, carrying it only within reach and at most
    /// `v_staff_carry`; the resident then stands, takes hold and walks back
    /// to bed with it. (The walker here is the test's stand-in for the
    /// World's, `aid::TestWalker`, and the carer's carry the same bounded step.)
    #[test]
    fn a_carer_brings_the_walker_to_a_fallen_resident_out_of_reach_of_it() {
        use crate::aid::{self, TestWalker};
        use vigil_world::world::{v_staff_carry, AID_REACH_M};
        let w = layout::build();
        let s = &w.slots[0];
        let (map, mut r, mut walker) = resident_1_by_her_bed(&w);
        let mut nav = crate::walks::PeopleNav::of(&w);
        let dt = 0.01;
        let mut t = 0.0;
        // Resident 1's night: up with the walker, to the bathroom, the fall on the way back.
        while !r.on_floor() {
            r.step(t, dt, ResidentCtx { walker: Some(walker.w), ..Default::default() }, &mut nav);
            walker.step(r.hands, r.pos, r.yaw, r.walk_speed_m_s(), dt);
            t += dt;
            assert!(t < 600.0, "resident 1's night falls");
        }
        // The walker out of their reach: by the armchair, where it is parked in the site map.
        let far = s.placement.to_wing(w.apartment.places.walker_start);
        walker = TestWalker::at(vigil_nav::Pose2 { x: far[0], y: far[1], yaw: s.placement.yaw_to_wing(0.0) });
        assert!(!aid::within_reach(walker.w, r.pos), "out of reach");
        // A carer with them, the post-fall checks done.
        let mut team = StaffTeam::new(&w);
        team.call(t, 0, 0, staff_call(EventKind::Fall, EpisodeKeyMsg { boot: 2, nonce: 0x5eed, id: 1 }, true, Assignment::NearestFree), None);
        team.queue.clear();
        team.calls[0].staff = Some(0);
        team.calls[0].checks_from = Some(t - POST_FALL_CHECKS_S);
        team.members[0].pos = [r.pos[0] + 0.5, r.pos[1]];
        team.members[0].phase = Phase::WithResident { call: 0, since: t };
        let (mut carried, mut prev_grip) = (false, None::<vigil_nav::Pose2>);
        let residents = std::slice::from_mut(&mut r);
        for _ in 0..(300.0 / dt) as usize {
            let walkers = [Some(walker.w)];
            let ctx = ResidentCtx { walker: walkers[0], ..team.ctx_for(t, 0) };
            residents[0].step(t, dt, ctx, &mut nav);
            team.step(t, dt, residents, &walkers, &[vigil_contract::door::DOOR_OPEN_RAD], &|_, at| test_scene(&w, &[walker.w], &[], at), &w, &map);
            match team.carrying(0) {
                Some((carer, grip)) => {
                    carried = true;
                    assert!(vigil_nav::geom::dist(carer, [walker.w.x, walker.w.y]) <= AID_REACH_M, "{t:.2} s: carried from beyond reach");
                    if let Some(g) = prev_grip {
                        let moved = (grip.x - g.x).hypot(grip.y - g.y);
                        assert!(moved <= v_staff_carry() * dt + 1e-5, "{t:.2} s: the carer's hands move {moved:.4} m in a step");
                    }
                    prev_grip = Some(grip);
                    let (dx, dy) = (grip.x - walker.w.x, grip.y - walker.w.y);
                    let (d, step) = (dx.hypot(dy), v_staff_carry() * dt);
                    (walker.w.x, walker.w.y) = if d <= step { (grip.x, grip.y) } else { (walker.w.x + dx / d * step, walker.w.y + dy / d * step) };
                    walker.w.yaw = aid::turn_toward(walker.w.yaw, grip.yaw, vigil_world::walk::TURN_RATE_RAD_S * dt);
                }
                None => {
                    prev_grip = None;
                    let r = &residents[0];
                    walker.step(r.hands, r.pos, r.yaw, r.walk_speed_m_s(), dt);
                }
            }
            t += dt;
            if residents[0].in_bed() {
                break;
            }
        }
        let r = &residents[0];
        assert!(carried, "the carer carried it");
        assert!(r.in_bed(), "back in bed: {:?}", r.state);
        let after_fall = r.transitions.iter().skip_while(|(_, s)| *s != vigil_core::state::PersonState::LyingOnFloor);
        assert!(after_fall.into_iter().any(|(_, s)| *s == vigil_core::state::PersonState::WalkingWithAid), "walked back with it");
    }
}
