//! The lab's scripts with every move between their steps walked, turned or posed (`Transitions::Moved`, #257): no one
//! and nothing jumps from one step's place to the next's (the jump test, `crate::jumps`).
//!
//! - A posture change moves the pelvis over the change's time, never faster than walking (`change`), as the World's
//!   resident model does (vigil-wing transfer.rs): lying down on the bed and up to its edge, sitting down and
//!   standing up. Her feet stay where they are as she stands up from a seat (`rise`), so she stands where her seated
//!   figure's feet were, not at the lab's fixed place by the bed (`Places::standing_at_bed`).
//! - Turns in place go at the walk's turn rate (`turned`); a walk carrying the walker is walked as the World walks
//!   (vigil-world `Walk`, `walked_path`), so the walker in front of her sweeps round her as she turns.
//! - She takes the walker where it stands: she walks round it to behind it, turns to face its way and steps in to
//!   its grips (`take_walker`); she sits down with it as the World's residents do (vigil-wing aid.rs): she turns with
//!   it in front of the seat, backs up to the seat, lets go and sits, and it stays in front of the seat
//!   (`sit_with_walker`). If she falls with it, it rolls on to its rest no faster than she carries it (`roll`).
//! - A carer who walks with her first walks to their place beside or behind her (`pair_walk`); a carer's other
//!   walks are routed (`route`) round her and the walker.
//!
//! The kinds' stories are the snapped scripts' (`episode`'s, `bathroom_visit_scripted`'s, `fall_with_carer`'s and
//! `kneel_beside`'s), with these moves in between. A part A kind (`episode`) is drawn again whole while a walk has no
//! route, up to `DRAW_TRIES` times.

use super::*;
use vigil_contract::PerceivedPosture as P;
use vigil_nav::geom::wrap;
use vigil_nav::Pose2;
use vigil_world::world::{AID_AT_M, AID_AT_RAD};

/// The seconds a posture change takes, the World's resident model's timings (vigil-world `Script`'s defaults, [D]
/// there, as vigil-wing transfer.rs reads them): from lying in bed to the bed edge and back `to_edge_s`; from sitting
/// (the bed edge, the armchair, the toilet) to standing or walking and back `stand_up_s` (sitting down taken as long
/// as standing up, as transfer.rs takes it); any other change none, so walking speed alone bounds it.
pub fn change_s(from: PersonState, to: PersonState) -> f32 {
    use PersonState::*;
    let s = vigil_world::resident::script::Script::default();
    let up = |x: PersonState| matches!(x, Standing | Walking | WalkingWithAid);
    let seated = |x: PersonState| matches!(x, SittingOnBedEdge | SittingInChair);
    match (from, to) {
        (LyingInBed, SittingOnBedEdge) | (SittingOnBedEdge, LyingInBed) => s.to_edge_s,
        (a, b) if (seated(a) && up(b)) || (up(a) && seated(b)) => s.stand_up_s,
        _ => 0.0,
    }
}

/// The frames after `a` as one changes to `b` (#257): `b`'s posture from the first frame, the pelvis moved from `a`'s
/// place to `b`'s in equal steps and the yaw turned the short way, over the change's time (`change_s`) and never
/// faster than they walk (`WALK_M_S`, a carer `CARER_M_S`); the last frame is `b`. As the World's resident model moves
/// the pelvis (vigil-wing transfer.rs); vigil-body cross-fades the drawn body into the new posture over its first
/// frames, and there is no sit-to-stand clip yet, so the figure takes its new posture early (docs/RESIDENTS.md).
pub fn change(a: &PersonFrame, b: &PersonFrame) -> Vec<PersonFrame> {
    #[cfg(test)]
    if SNAP_CHANGES.with(|s| s.get()) {
        return vec![b.clone()];
    }
    let speed = if b.role == Role::Resident { WALK_M_S } else { CARER_M_S };
    let d = span_m(a.position, b.position);
    let n = frames_in(change_s(a.truth_state, b.truth_state)).max((d / speed * RATE_HZ).ceil() as usize).max(1);
    let turn = wrap(b.yaw_rad - a.yaw_rad);
    (1..=n)
        .map(|k| {
            let mut q = b.clone();
            if k < n {
                let u = k as f32 / n as f32;
                q.position = [a.position[0] + (b.position[0] - a.position[0]) * u, a.position[1] + (b.position[1] - a.position[1]) * u];
                q.yaw_rad = a.yaw_rad + turn * u;
            }
            q
        })
        .collect()
}

#[cfg(test)]
thread_local! {
    /// The mutant of the tests (`jumps` must catch it): every posture change snapped to its last frame, as the
    /// snapped scripts change.
    pub(crate) static SNAP_CHANGES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The frames after `p` as they turn in place to face `yaw`, at the walk's turn rate (vigil-world
/// `walk::TURN_RATE_RAD_S`, one frame every 1 / `RATE_HZ` s); none if they face it already.
pub fn turned(p: &PersonFrame, yaw: f32) -> Vec<PersonFrame> {
    let step = vigil_world::walk::TURN_RATE_RAD_S / RATE_HZ;
    let mut out = Vec::new();
    let mut y = p.yaw_rad;
    while wrap(yaw - y).abs() > 1e-6 && out.len() < TURN_MAX_FRAMES * 4 {
        let d = wrap(yaw - y);
        y = if d.abs() <= step { yaw } else { y + step.copysign(d) };
        let mut q = p.clone();
        q.yaw_rad = y;
        out.push(q);
    }
    out
}

/// The midpoint of a figure's ankle joints on the floor plan, as rendered (`joints`).
fn ankles(p: &PersonFrame) -> [f32; 2] {
    let j = joints(p);
    [((j[12][0] + j[13][0]) / 2.0) as f32, ((j[12][1] + j[13][1]) / 2.0) as f32]
}

/// Her figure standing up from `seated` (the bed edge, the armchair, the toilet): facing as she sat, its pelvis where
/// her standing figure's ankles fall on her seated figure's [D: the feet stay put as one stands up from a seat; the
/// pelvis comes forward over them], both as rendered (`joints`).
pub fn rise(seated: &PersonFrame) -> PersonFrame {
    let standing = |pos: [f32; 2]| person_frame(&seated.id, seated.role, P::Standing, At { pos, yaw: seated.yaw_rad, support: 0.0 }, 0.0, false);
    let (a, b) = (ankles(seated), ankles(&standing(seated.position)));
    standing([seated.position[0] + a[0] - b[0], seated.position[1] + a[1] - b[1]])
}

/// The walker's poses after `from` as it rolls on to `to` when she lets go of it falling: straight there and turned
/// the short way, no faster than she carries it (vigil-world `v_carry` at `WALK_M_S`, the World's bound for it) nor
/// than the walk's turn rate [D: the World leaves a walker where it was let go; the lab's falls put it at a rest clear
/// of the people by it (`walker_rest`, Amendment 2, A2.2), so it gets there at the most its bound allows]; the last is
/// `to`, none if it is there.
pub fn roll(from: Pose2, to: Pose2) -> Vec<Pose2> {
    let (d, turn) = ((to.x - from.x).hypot(to.y - from.y), wrap(to.yaw - from.yaw));
    if d <= 1e-6 && turn.abs() <= 1e-6 {
        return Vec::new();
    }
    let dt = 1.0 / RATE_HZ;
    let n = ((d / (vigil_world::world::v_carry(WALK_M_S) * dt)).ceil() as usize).max((turn.abs() / (vigil_world::walk::TURN_RATE_RAD_S * dt)).ceil() as usize).max(1);
    (1..=n)
        .map(|k| {
            if k == n {
                return to;
            }
            let u = k as f32 / n as f32;
            Pose2 { x: from.x + (to.x - from.x) * u, y: from.y + (to.y - from.y) * u, yaw: from.yaw + turn * u }
        })
        .collect()
}

/// The frames of a walk along `l` at `speed` as the World walks one (vigil-world `Walk`: toward each next point,
/// turning at its turn rate from `yaw0`, in place while facing more than a right angle away, slowed while turning),
/// each its position and heading, the last at `l`'s end; none of them turns in place standing (`Routed::turn` 0), so
/// a carried walker turns with her.
fn walked_path(l: &[[f32; 2]], speed: f32, yaw0: f32) -> Option<(Vec<([f32; 2], f32)>, usize)> {
    let mut w = vigil_world::walk::Walk::new(l.to_vec(), yaw0, speed);
    let mut out = Vec::new();
    while !w.done() {
        if out.len() >= MAX_ROUTE_FRAMES {
            return None;
        }
        w.step(1.0 / RATE_HZ);
        out.push((w.pos, w.yaw));
    }
    (!out.is_empty()).then_some((out, 0))
}

/// The walker's grip point: where she stands to carry it (`carried`), `WALK_AID_AHEAD_M` behind it facing its way.
fn grip_point(w: Pose2) -> [f32; 2] {
    [w.x - WALK_AID_AHEAD_M * w.yaw.cos(), w.y - WALK_AID_AHEAD_M * w.yaw.sin()]
}

/// The step she takes in to a walker's grips, m [D: the 0.05-m steps behind its grip point tried for where she steps
/// in from, up to 1 m].
const GRIP_STEP_M: f32 = 0.05;

/// Where she steps in to the walker at `w` from: the nearest point behind its grip point on its axis, in `GRIP_STEP_M`
/// steps, on clear floor (`Stage::free`, `KNEEL_FREE_M`) at which every keypoint of her figure standing there facing
/// it keeps `WALKER_MARGIN_M` out of it (`keypoints_clear_of_walker`): the rules let her keypoints into it only while
/// it is in her hands (A2.1.9).
fn step_in_from(c: &Ctx, w: Pose2) -> Option<[f32; 2]> {
    let g = grip_point(w);
    (1..=20).map(|k| k as f32 * GRIP_STEP_M).map(|d| [g[0] - d * w.yaw.cos(), g[1] - d * w.yaw.sin()]).find(|&q| c.stage.free(q, KNEEL_FREE_M) && keypoints_clear_of_walker(&c.her(P::Standing, q, w.yaw, false), w))
}

/// How far in front of where she stands up from a seat she turns with the walker before backing up to it, m [D: the
/// walker's far corners from her pelvis (`WALK_AID_AHEAD_M` and half its length ahead, half its width across,
/// vigil-world `AID_SIZE`), rounded up to the centimetre, so the walker swept round her stays clear of where she
/// sits down from].
pub const BACK_UP_M: f32 = 0.71;

/// Her place on the bed edge, drawn (`place`) until her figure standing up from it (`rise`) is on clear floor
/// (`Stage::free`, `KNEEL_FREE_M`) and every keypoint of it keeps `WALKER_MARGIN_M` out of the walker parked at `w`
/// (`keypoints_clear_of_walker`, A2.1.9; the lab's fixed place by the bed is within 0.08 m of it, #257), up to
/// `PLACE_TRIES` draws: the edge and the standing figure.
pub fn draw_edge(stage: &Stage, rng: &mut ChaCha8Rng, rid: &str, w: Pose2) -> Option<(PersonFrame, PersonFrame)> {
    (0..PLACE_TRIES).find_map(|_| {
        let edge = place(stage, rng, rid, Role::Resident, P::SittingOnBedEdge, false)?;
        let up = rise(&edge);
        (stage.free(up.position, KNEEL_FREE_M) && keypoints_clear_of_walker(&up, w)).then_some((edge, up))
    })
}

/// What a moved build works in: the room, the frame times and her id.
pub(super) struct Ctx<'a> {
    pub stage: &'a Stage,
    pub layout: &'a Layout,
    pub times: &'a [f32],
    pub rid: &'a str,
}

impl Ctx<'_> {
    pub fn her(&self, posture: P, pos: [f32; 2], yaw: f32, aid: bool) -> PersonFrame {
        person_frame(self.rid, Role::Resident, posture, At { pos, yaw, support: 0.0 }, 0.0, aid)
    }

    pub fn staff(&self, posture: P, pos: [f32; 2], yaw: f32) -> PersonFrame {
        person_frame("staff-1", Role::Staff, posture, At { pos, yaw, support: 0.0 }, 0.0, false)
    }
}

/// Who walks with her: nobody, or the carer beside her (this far to the side of the walk's first heading) at this
/// pace.
#[derive(Clone, Copy)]
pub(super) enum Company {
    Alone,
    Carer { side_m: f32, speed: f32 },
}

impl GVisit {
    /// Her frames `ps`, each with true posture `posture`, the carer as on the last frame (standing where they stopped
    /// if they were walking), the walker at `w`.
    fn add(&mut self, ps: Vec<PersonFrame>, posture: P, w: Pose2) {
        let stopped = |p: PersonFrame| if p.truth_state == PersonState::Walking { person_frame(&p.id, p.role, P::Standing, At { pos: p.position, yaw: p.yaw_rad, support: 0.0 }, 0.0, false) } else { p };
        let carer = self.carer.last().cloned().flatten().map(stopped);
        for p in ps {
            self.hold(&p, posture, 1, carer.as_ref(), w);
        }
    }

    /// Her on the last frame.
    fn now(&self) -> &PersonFrame {
        self.her.last().expect("a frame")
    }

    /// She changes to `b` (`change`), true posture `posture`, the carer as they are, the walker where it is.
    pub(super) fn change_to(&mut self, b: &PersonFrame, posture: P) {
        let (ps, w) = (change(self.now(), b), self.walker_now());
        self.add(ps, posture, w);
    }

    /// She turns in place to face `yaw` (`turned`), standing, the carer as they are; carrying the walker, it turns
    /// with her in front (walking with it, `PersonState::WalkingWithAid`).
    pub(super) fn turn_to(&mut self, c: &Ctx, yaw: f32) {
        let now = self.now().clone();
        if now.truth_state == PersonState::WalkingWithAid {
            for p in turned(&now, yaw) {
                let w = carried(p.position, p.yaw_rad);
                self.add(vec![p], P::Walking, w);
            }
        } else {
            let w = self.walker_now();
            self.add(turned(&c.her(P::Standing, now.position, now.yaw_rad, false), yaw), P::Standing, w);
        }
    }
}

/// Her walk to `to` (her frame then `then`), alone or with company (`pair_walk`), carrying the walker or past it
/// where it is; every walk routed (`route`), one carrying it walked as the World walks (`walked_path`).
pub(super) fn walk_to(c: &Ctx, v: &mut GVisit, to: [f32; 2], then: PersonFrame, carries: bool, company: Company, name: &'static str) -> Result<(), Miss> {
    if let Company::Carer { side_m, speed } = company {
        return pair_walk(c, v, to, then, carries, side_m, speed, name);
    }
    let a = v.len();
    let (from, yaw0, w) = (v.now().position, v.now().yaw_rad, v.walker_now());
    let walking = |pos: [f32; 2], yaw: f32| c.her(P::Walking, pos, yaw, carries);
    let standing = |pos: [f32; 2], yaw: f32| c.her(P::Standing, pos, yaw, false);
    let m = Mover { frame: &walking, standing: &standing, lane: Some(v.lane_after(c.layout, c.times, false, a)), carries, offset: [0.0; 2], lag: None, then: Some(then) };
    let scene = Scene { stage: c.stage, layout: c.layout, times: c.times, still: vec![], walker: &v.walker };
    let walked = |_: &[Mover], l: &[[f32; 2]]| walked_path(l, WALK_M_S, yaw0);
    let snapped = |m: &[Mover], l: &[[f32; 2]]| route_path(m, l, WALK_M_S);
    let path_of: PathOf = if carries { &walked } else { &snapped };
    let r = route_with(&scene, &[m], from, to, WALK_M_S, &|_| Some(a), path_of).map_err(|why| Miss::NoRoute(name, why))?;
    v.walk_her(&r, (&walking, &standing), carries, w);
    Ok(())
}

/// Her walk to `to` with the carer beside her (`side_m` to the side of the walk's first heading) or, where the two
/// cannot walk side by side, following her single file `FOLLOW_LAG_M` behind (A2.1.10, as G-F's walk back), at
/// `speed`, the walker carried by her (`walked_path`; the carer then follows her single file all the way) or left
/// where it is. The carer first walks from where they are
/// to their place at the walk's start while she stands (`route`), so they never jump to it (#257), and the pair's
/// walk is checked again from its new first frame (`walk_check`).
#[allow(clippy::too_many_arguments)]
fn pair_walk(c: &Ctx, v: &mut GVisit, to: [f32; 2], her_then: PersonFrame, carries: bool, side_m: f32, speed: f32, name: &'static str) -> Result<(), Miss> {
    let s0 = v.len();
    let (from, yaw0, w) = (v.now().position, v.now().yaw_rad, v.walker_now());
    let first = facing(from, to);
    let side = [-first.sin() * side_m, first.cos() * side_m];
    let her_walking = |pos: [f32; 2], yaw: f32| c.her(P::Walking, pos, yaw, carries);
    let her_standing = |pos: [f32; 2], yaw: f32| c.her(P::Standing, pos, yaw, false);
    let carer_walking = |pos: [f32; 2], yaw: f32| c.staff(P::Walking, pos, yaw);
    let carer_standing = |pos: [f32; 2], yaw: f32| c.staff(P::Standing, pos, yaw);
    let walked = |_: &[Mover], l: &[[f32; 2]]| walked_path(l, speed, yaw0);
    let snapped = |m: &[Mover], l: &[[f32; 2]]| route_path(m, l, speed);
    let path_of: PathOf = if carries { &walked } else { &snapped };
    let pair = |v: &GVisit, at: usize, offset: [f32; 2], lag: Option<f32>| {
        [
            Mover { frame: &her_walking, standing: &her_standing, lane: Some(v.lane_after(c.layout, c.times, false, at)), carries, offset: [0.0; 2], lag: None, then: Some(her_then.clone()) },
            Mover { frame: &carer_walking, standing: &carer_standing, lane: Some(v.lane_after(c.layout, c.times, true, at)), carries: false, offset, lag, then: None },
        ]
    };
    let (r, offset, lag) = {
        let scene = Scene { stage: c.stage, layout: c.layout, times: c.times, still: vec![], walker: &v.walker };
        if carries {
            // Carrying the walker she turns with it as she walks (`walked_path`), and it sweeps the floor beside her
            // where a carer walks abreast (whose place is off the walk's first heading): the carer follows her.
            let r = route_with(&scene, &pair(v, s0, [0.0; 2], Some(FOLLOW_LAG_M)), from, to, speed, &|_| Some(s0), path_of).map_err(|why| Miss::NoRoute(name, why))?;
            (r, [0.0; 2], Some(FOLLOW_LAG_M))
        } else {
            match route_with(&scene, &pair(v, s0, side, None), from, to, speed, &|_| Some(s0), path_of) {
                Ok(r) => (r, side, None),
                Err(why) => match route_with(&scene, &pair(v, s0, [0.0; 2], Some(FOLLOW_LAG_M)), from, to, speed, &|_| Some(s0), path_of) {
                    Ok(r) if free_width_m(&scene, &r.path, r.turn, r.start) < ABREAST_WIDTH_M => (r, [0.0; 2], Some(FOLLOW_LAG_M)),
                    _ => return Err(Miss::NoRoute(name, why)),
                },
            }
        }
    };
    // The carer's own walk to their place at the walk's start, she standing as she is.
    let c0 = pair(v, s0, offset, lag)[1].frames_on(&r.path)[0];
    let here = v.carer.last().cloned().flatten().ok_or(Miss::NoRoute(name, "no carer to walk with her".into()))?;
    let mut start = s0;
    if span_m(here.position, c0.0) > AID_AT_M {
        let (still, posture) = (v.now().clone(), v.truth[s0 - 1]);
        v.hold(&still, posture, HOLD_MAX_FRAMES, None, w);
        let her_t = v.her_tracked(c.layout, c.times);
        let scene = Scene { stage: c.stage, layout: c.layout, times: c.times, still: vec![&her_t], walker: &v.walker };
        let step = Mover { frame: &carer_walking, standing: &carer_standing, lane: Some(v.lane_after(c.layout, c.times, true, s0)), carries: false, offset: [0.0; 2], lag: None, then: Some(carer_standing(c0.0, c0.1)) };
        let rs = route(&scene, &[step], here.position, c0.0, CARER_M_S, &|_| Some(s0)).map_err(|why| Miss::NoRoute("the carer's step to her side", why))?;
        v.truncate(s0 + rs.path.len());
        v.walk_carer(&rs, (&carer_walking, &carer_standing));
        start = v.len();
        let scene = Scene { stage: c.stage, layout: c.layout, times: c.times, still: vec![], walker: &v.walker };
        walk_check(&scene, &pair(v, start, offset, lag), &r.path, r.turn, start).map_err(|(_, why)| Miss::NoRoute(name, format!("after the carer's step: {why}")))?;
    }
    let carer_on = pair(v, start, offset, lag)[1].frames_on(&r.path);
    for (j, (&(q, yaw), &(at, at_yaw))) in r.path.iter().zip(&carer_on).enumerate() {
        let (her, posture, carer) = if j < r.turn { (her_standing(q, yaw), P::Standing, carer_standing(at, at_yaw)) } else { (her_walking(q, yaw), P::Walking, carer_walking(at, at_yaw)) };
        let wj = if carries && j >= r.turn { carried(q, yaw) } else { w };
        v.hold(&her, posture, 1, Some(&carer), wj);
    }
    v.followed += usize::from(lag.is_some());
    v.note_walk(&Routed { start, ..r }, &[Role::Resident, Role::Staff]);
    Ok(())
}

/// She takes hold of the walker where it stands (vigil-wing aid.rs: "they step to it and take hold"): she walks
/// (with her company) round it to the point she steps in from (`step_in_from`), turns to face its way and steps in to
/// its grip point with her hands on its grips (walking with it, `PersonState::WalkingWithAid`), the walker still.
/// Nothing if she stands at its grip point facing its way already.
pub(super) fn take_walker(c: &Ctx, v: &mut GVisit, company: Company, name: &'static str) -> Result<(), Miss> {
    let w = v.walker_now();
    let g = grip_point(w);
    let now = v.now().clone();
    if span_m(now.position, g) <= AID_AT_M && wrap(now.yaw_rad - w.yaw).abs() <= AID_AT_RAD {
        return Ok(());
    }
    let from = step_in_from(c, w).ok_or(Miss::NoRoute(name, "no clear floor behind the walker to step in from".into()))?;
    walk_to(c, v, from, c.her(P::Standing, from, w.yaw, false), false, company, name)?;
    v.turn_to(c, w.yaw);
    let steps: Vec<PersonFrame> = along(&[from, g], WALK_M_S).into_iter().map(|(q, _)| c.her(P::Walking, q, w.yaw, true)).collect();
    v.add(steps, P::Walking, w);
    Ok(())
}

/// She sits down on `seated` (the bed edge or the armchair, true posture `posture`) with the walker in her hands, as
/// the World's residents do (vigil-wing aid.rs): she walks it (with her company) to the point `BACK_UP_M` in front of
/// where she stands up there (`rise`), turns with it to face the seat's way, backs up to there with it in front, lets
/// go and sits (`change`); it stays in front of the seat.
pub(super) fn sit_with_walker(c: &Ctx, v: &mut GVisit, seated: &PersonFrame, posture: P, company: Company, name: &'static str) -> Result<(), Miss> {
    let up = rise(seated).position;
    let yaw = seated.yaw_rad;
    let a = [up[0] + BACK_UP_M * yaw.cos(), up[1] + BACK_UP_M * yaw.sin()];
    if !c.stage.free(a, ROUTE_FREE_M) {
        return Err(Miss::NoRoute(name, "no clear floor to turn on in front of the seat".into()));
    }
    walk_to(c, v, a, c.her(P::Walking, a, yaw, true), true, company, name)?;
    v.turn_to(c, yaw);
    for (q, _) in along(&[a, up], WALK_M_S) {
        v.add(vec![c.her(P::Walking, q, yaw, true)], P::Walking, carried(q, yaw));
    }
    v.change_to(seated, posture);
    Ok(())
}

/// She sits down on `seated` without the walker: she walks (with her company) to where she stands up there (`rise`),
/// turns to face the seat's way and sits (`change`).
pub(super) fn sit_down(c: &Ctx, v: &mut GVisit, seated: &PersonFrame, posture: P, company: Company, name: &'static str) -> Result<(), Miss> {
    let up = rise(seated);
    walk_to(c, v, up.position, up.clone(), false, company, name)?;
    v.turn_to(c, seated.yaw_rad);
    v.change_to(seated, posture);
    Ok(())
}

/// The carer walks from where they are to `to` (their frame then `then`) while she holds as she is, routed round her
/// and the walker (`route`; `lane` None: they come in through `STAFF_ENTRY`).
pub(super) fn carer_walk(c: &Ctx, v: &mut GVisit, from: [f32; 2], to: [f32; 2], then: Option<PersonFrame>, comes_in: bool, name: &'static str) -> Result<(), Miss> {
    let carer_walking = |pos: [f32; 2], yaw: f32| c.staff(P::Walking, pos, yaw);
    let carer_standing = |pos: [f32; 2], yaw: f32| c.staff(P::Standing, pos, yaw);
    let s0 = v.len();
    let (still, posture, w) = (v.now().clone(), v.truth[s0 - 1], v.walker_now());
    v.hold(&still, posture, HOLD_MAX_FRAMES, None, w);
    let her_t = v.her_tracked(c.layout, c.times);
    let scene = Scene { stage: c.stage, layout: c.layout, times: c.times, still: vec![&her_t], walker: &v.walker };
    let lane = (!comes_in).then(|| v.lane_after(c.layout, c.times, true, s0));
    let m = Mover { frame: &carer_walking, standing: &carer_standing, lane, carries: false, offset: [0.0; 2], lag: None, then };
    let r = route(&scene, &[m], from, to, CARER_M_S, &|_| Some(s0)).map_err(|why| Miss::NoRoute(name, why))?;
    v.truncate(s0 + r.path.len());
    v.walk_carer(&r, (&carer_walking, &carer_standing));
    Ok(())
}

/// The carer holds `p` from frame `from` on (the frames already built).
fn carer_from(v: &mut GVisit, from: usize, p: &PersonFrame) {
    let n = v.len();
    v.set_carer(from..n, p);
}

/// Her on the floor `down` (true posture `floor`) for `n` frames from the fall, the walker rolling on from where it
/// is to `rest` (`roll`), the carer as they are.
fn fall_hold(v: &mut GVisit, down: &PersonFrame, floor: P, n: usize, rest: Pose2) {
    let rolls = roll(v.walker_now(), rest);
    for k in 0..n {
        v.add(vec![down.clone()], floor, *rolls.get(k).unwrap_or(&rest));
    }
}

/// A part A kind (`episode`) with every move walked, turned or posed (`Transitions::Moved`), resident `rid`, the
/// walker parked at the lab's bedside place (`Places::aid_bedside`, square to the room): the snapped kind's story,
/// drawn again whole while a walk has no route, up to `DRAW_TRIES` times.
pub(super) fn episode(stage: &Stage, layout: &Layout, kind: &'static str, id: String, rid: &str, rng: &mut ChaCha8Rng) -> Result<Episode, String> {
    let times = frame_times(VISIT_MAX_FRAMES);
    let c = Ctx { stage, layout, times: &times, rid };
    let parked = Pose2 { x: stage.places.aid_bedside[0], y: stage.places.aid_bedside[1], yaw: 0.0 };
    let mut misses: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for _ in 0..DRAW_TRIES {
        match part_a(&c, kind, parked, rng) {
            Ok((v, fall)) => {
                let b = built(stage, rid, &v);
                let fall_t = fall.map(|i| b.frames[i].t);
                return Ok(finish(b, id, kind, layout, rng, fall_t));
            }
            Err(Miss::NoRoute(walk, why)) => *misses.entry(format!("{walk} ({why})")).or_default() += 1,
            Err(Miss::NoWatch) => *misses.entry("no place by the bed".into()).or_default() += 1,
        }
    }
    Err(format!("{id}: no draw of {kind} in {DRAW_TRIES} has a route for every walk: {misses:?}"))
}

/// One draw of a part A kind: its frames and the frame she reaches the floor on.
fn part_a(c: &Ctx, kind: &'static str, parked: Pose2, rng: &mut ChaCha8Rng) -> Result<(GVisit, Option<usize>), Miss> {
    let stage = c.stage;
    let mut v = GVisit::default();
    let lying = place(stage, rng, c.rid, Role::Resident, P::LyingInBed, false).expect("bed postures always place");
    v.hold(&lying, P::LyingInBed, frames_in(rng.gen_range(8.0..14.0)), None, parked);
    if kind == "carer-visit" {
        // A night check: the carer walks in, stands by the sleeping resident, leaves. They stand where G-F's carer
        // waits by the bed, clear of the parked walker (`watch_spot`): the snapped kind's place, the lab's place by
        // the bed, is 0.25 m from it, and no walk to it keeps the carer out of it.
        let near = watch_spot(stage, parked, lying.position).ok_or(Miss::NoWatch)?;
        let standing = c.staff(P::Standing, near, facing(near, lying.position));
        carer_walk(c, &mut v, STAFF_ENTRY, near, Some(standing.clone()), true, "the carer's walk in")?;
        let s = v.len();
        v.hold(&lying, P::LyingInBed, frames_in(rng.gen_range(6.0..12.0)), None, parked);
        carer_from(&mut v, s, &standing);
        carer_walk(c, &mut v, near, STAFF_ENTRY, None, false, "the carer's walk out")?;
        v.hold(&lying, P::LyingInBed, frames_in(5.0), None, parked);
        return Ok((v, None));
    }
    // Up to the bed edge a while, and standing up from it 2 s, clear of the parked walker.
    let (edge, up) = draw_edge(stage, rng, c.rid, parked).ok_or(Miss::NoRoute("her place on the bed edge", "no standing place clear of the walker".into()))?;
    v.change_to(&edge, P::SittingOnBedEdge);
    v.hold(&edge, P::SittingOnBedEdge, frames_in(rng.gen_range(5.0..9.0)), None, parked);
    v.change_to(&up, P::Standing);
    v.hold(&up, P::Standing, frames_in(2.0), None, parked);
    let start = up.position;
    let with_aid = rng.gen_bool(0.5);
    let mut fall = None;
    let alone = Company::Alone;
    if with_aid {
        take_walker(c, &mut v, alone, "her step to the walker")?;
    }
    match kind {
        "chair" if stage.chair.is_some() => {
            let chair = place(stage, rng, c.rid, Role::Resident, P::SittingInChair, false).expect("chair exists");
            if with_aid {
                sit_with_walker(c, &mut v, &chair, P::SittingInChair, alone, "her walk to the chair")?;
            } else {
                sit_down(c, &mut v, &chair, P::SittingInChair, alone, "her walk to the chair")?;
            }
            v.hold(&chair, P::SittingInChair, frames_in(rng.gen_range(15.0..25.0)), None, v.walker_now());
            v.change_to(&rise(&chair), P::Standing);
            if with_aid {
                take_walker(c, &mut v, alone, "her hold on the walker")?;
                sit_with_walker(c, &mut v, &edge, P::SittingOnBedEdge, alone, "her walk back")?;
            } else {
                sit_down(c, &mut v, &edge, P::SittingOnBedEdge, alone, "her walk back")?;
            }
            v.hold(&edge, P::SittingOnBedEdge, frames_in(4.0), None, v.walker_now());
            v.change_to(&lying, P::LyingInBed);
            v.hold(&lying, P::LyingInBed, frames_in(6.0), None, v.walker_now());
        }
        "fall" | "assisted-return" | "assisted-return-aid" => {
            let p = destination(stage, rng, start, 0.6);
            let floor = if rng.gen_bool(0.6) { P::LyingOnFloor } else { P::SittingOnFloor };
            let yaw = facing(start, p);
            let down = c.her(floor, p, if floor == P::LyingOnFloor { yaw } else { yaw + std::f32::consts::PI }, false);
            walk_to(c, &mut v, p, down.clone(), with_aid, alone, "her walk out")?;
            let yaw = v.now().yaw_rad;
            let down = c.her(floor, p, if floor == P::LyingOnFloor { yaw } else { yaw + std::f32::consts::PI }, false);
            // A carer comes in and kneels beside her, at the snapped kind's 0.6 m from her pelvis, the point drawn as
            // G's are (`kneel_point`: off her body's axis, free, the bodies `BODY_CLEAR_M` apart; the snapped kind's
            // point at any angle is often in her body, so no walk to it goes round her).
            let axis = kneel_axis(&down).map_err(|why| Miss::NoRoute("her body's axis", why))?;
            let kneel = kneel_point(stage, rng, &down, axis, 0.6).ok_or(Miss::NoRoute("the carer's kneel point", format!("none free and clear of her in {KNEEL_TRIES} draws")))?;
            let beside = kneel.position;
            let kneel_yaw = facing(beside, p);
            let helper = c.staff(P::Standing, beside, kneel_yaw);
            let up_there = c.her(P::Standing, p, kneel_yaw, false);
            let sit = c.her(P::SittingOnFloor, p, kneel_yaw, false);
            let rest = if with_aid {
                walker_rest(c.layout, &[down.clone(), sit.clone(), up_there.clone(), kneel.clone(), helper.clone()], p, yaw).ok_or(Miss::NoRoute("the walker's rest", "no rest clear of the people by it".into()))?
            } else {
                v.walker_now()
            };
            fall = Some(v.len());
            fall_hold(&mut v, &down, floor, frames_in(12.0), rest);
            carer_walk(c, &mut v, STAFF_ENTRY, beside, Some(kneel.clone()), true, "the carer's walk in")?;
            let k0 = v.len();
            v.hold(&down, floor, frames_in(10.0), None, rest);
            carer_from(&mut v, k0, &kneel);
            if kind != "fall" {
                // The carer helps her up (in "assisted-return" she sits up first) and walks her back to bed, then leaves.
                let aid = kind == "assisted-return-aid";
                if !aid {
                    v.add(vec![sit.clone(); frames_in(3.0)], P::SittingOnFloor, rest);
                }
                let s = v.len();
                v.add(vec![up_there.clone(); frames_in(2.0)], P::Standing, rest);
                carer_from(&mut v, s, &helper);
                let with = Company::Carer { side_m: if aid { CARER_SIDE_M } else { 0.5 }, speed: WALK_M_S * 0.7 };
                let close = if aid { rng.gen_range(0.35..0.6) } else { 0.55 };
                if aid {
                    // They go to the walker; she takes hold of it and walks back with it, the carer close beside.
                    take_walker(c, &mut v, with, "their walk to the walker")?;
                    sit_with_walker(c, &mut v, &edge, P::SittingOnBedEdge, with, "the walk back to bed")?;
                } else {
                    sit_down(c, &mut v, &edge, P::SittingOnBedEdge, with, "the walk back to bed")?;
                }
                // The carer steps to their place by the bed while she sits on its edge.
                let by_bed = watch_by(stage, start, [close, if aid { -0.1 } else { -0.15 }], v.walker_now(), edge.position).ok_or(Miss::NoWatch)?;
                let watcher = c.staff(P::Standing, by_bed, facing(by_bed, edge.position));
                let here = v.carer.last().cloned().flatten().expect("the carer walked her back").position;
                carer_walk(c, &mut v, here, by_bed, Some(watcher.clone()), false, "the carer's step to the bed")?;
                let s = v.len();
                v.hold(&edge, P::SittingOnBedEdge, frames_in(if aid { rng.gen_range(3.0..6.0) } else { 4.0 }), None, v.walker_now());
                carer_from(&mut v, s, &watcher);
                v.change_to(&lying, P::LyingInBed);
                let s = v.len();
                v.hold(&lying, P::LyingInBed, frames_in(4.0), None, v.walker_now());
                carer_from(&mut v, s, &watcher);
                carer_walk(c, &mut v, by_bed, STAFF_ENTRY, None, false, "the carer's walk out")?;
                v.hold(&lying, P::LyingInBed, frames_in(4.0), None, v.walker_now());
            }
        }
        _ => {
            let p = destination(stage, rng, start, 0.3);
            let there = c.her(if with_aid { P::Walking } else { P::Standing }, p, 0.0, with_aid);
            walk_to(c, &mut v, p, there, with_aid, alone, "her walk out")?;
            let stay = frames_in(rng.gen_range(2.0..5.0));
            if with_aid {
                // She stands there with the walker in her hands.
                let now = v.now().clone();
                let still = c.her(P::Standing, now.position, now.yaw_rad, false);
                v.add(vec![still; stay], P::Standing, v.walker_now());
                let back = c.her(P::Walking, now.position, now.yaw_rad, true);
                v.add(vec![back], P::Walking, v.walker_now());
                sit_with_walker(c, &mut v, &edge, P::SittingOnBedEdge, alone, "her walk back")?;
            } else {
                v.turn_to(c, 0.0);
                let now = v.now().clone();
                v.add(vec![now; stay], P::Standing, v.walker_now());
                sit_down(c, &mut v, &edge, P::SittingOnBedEdge, alone, "her walk back")?;
            }
            v.hold(&edge, P::SittingOnBedEdge, frames_in(4.0), None, v.walker_now());
            v.change_to(&lying, P::LyingInBed);
            v.hold(&lying, P::LyingInBed, frames_in(6.0), None, v.walker_now());
        }
    }
    Ok((v, fall))
}

/// Where the carer waits by the bed while she sits on its edge and lies down (part A's kinds): `off` along and across
/// the room from where she stands up there (`at`, the snapped kinds' offsets from the lab's place by the bed), turned
/// round it by the first of `WATCH_TURNS_DEG` at which it is on clear floor (`Stage::free`, `KNEEL_FREE_M`) and every
/// keypoint of the carer standing there facing `toward` (her on the edge) keeps `WALKER_MARGIN_M` out of the walker at
/// `w` (`keypoints_clear_of_walker`), as `watch_spot` turns the G visits' place. None if no turn is clear.
fn watch_by(stage: &Stage, at: [f32; 2], off: [f32; 2], w: Pose2, toward: [f32; 2]) -> Option<[f32; 2]> {
    WATCH_TURNS_DEG
        .iter()
        .map(|t| {
            let (sn, cs) = t.to_radians().sin_cos();
            [at[0] + off[0] * cs - off[1] * sn, at[1] + off[0] * sn + off[1] * cs]
        })
        .find(|&q| stage.free(q, KNEEL_FREE_M) && keypoints_clear_of_walker(&carer_at(P::Standing, q, toward), w))
}

/// G-F's frames (`super::fall_frames`, the plan's P.1, its script's steps 1-8) with every move walked, turned or
/// posed: she stands up from the bed edge to `up` (`rise`) and stands 2 s; walking with the walker, she takes it from
/// its park (`take_walker`) and carries it to p as the World walks (`walked_path`); as she falls it rolls on to its
/// rest (`roll`); the carer walks to her side before they walk back (`pair_walk`); she sits down on the bed edge and
/// lies down (`change`). The times, the carer's places and every route's rules are the snapped script's.
pub(super) fn fall_frames(stage: &Stage, layout: &Layout, times: &[f32], rid: &str, script: &CarerFall, d: &FallDraw, up: &PersonFrame) -> Result<FallFrames, Miss> {
    let c = Ctx { stage, layout, times, rid };
    let parked = g_parked(stage);
    let kp = d.kneeler.position;
    let mut v = GVisit::default();
    v.hold(&d.edge, P::SittingOnBedEdge, frames_in(3.0), None, parked);
    v.change_to(up, P::Standing);
    v.hold(up, P::Standing, frames_in(2.0), None, parked);
    if d.with_aid {
        take_walker(&c, &mut v, Company::Alone, "her step to the walker")?;
    }
    walk_to(&c, &mut v, d.p, c.her(P::Standing, d.p, d.yaw, false), d.with_aid, Company::Alone, "her walk to p")?;
    let there = c.her(P::Standing, d.p, v.now().yaw_rad, false);
    let held = v.walker_now();
    let at_rest = d.rest.unwrap_or(held);
    let delay = frames_in(script.timing.kneel_after_s());
    let standing_by = c.staff(P::Standing, kp, facing(kp, d.p));
    let (fall, kneel);
    if matches!(script.timing, CarerTiming::Present(_)) {
        // She stands at p while the carer walks in and stands by her `PRESENT_BEFORE_S`.
        v.hold(&there, P::Standing, 1, None, held);
        carer_walk(&c, &mut v, STAFF_ENTRY, kp, Some(standing_by.clone()), true, "the carer's walk in")?;
        let by = v.len();
        v.hold(&there, P::Standing, frames_in(PRESENT_BEFORE_S), None, held);
        carer_from(&mut v, by, &standing_by);
        fall = v.len();
        kneel = fall + delay;
        fall_hold(&mut v, &d.down, d.floor, delay + frames_in(KNEEL_S), at_rest);
    } else {
        // She stands at p 2 s and falls; the carer walks in to kneel on arrival.
        v.hold(&there, P::Standing, frames_in(2.0), None, held);
        fall = v.len();
        kneel = fall + delay;
        fall_hold(&mut v, &d.down, d.floor, delay + frames_in(KNEEL_S), at_rest);
        carer_arrives_to_kneel(stage, layout, times, &mut v, &d.kneeler, kneel)?;
    }
    let stood = help_up(&mut v, d, kneel, at_rest);
    // They walk back to the bed, the carer beside her or following her single file (A2.1.10), and she sits down.
    sit_down(&c, &mut v, &d.edge, P::SittingOnBedEdge, Company::Carer { side_m: 0.5, speed: WALK_M_S * 0.7 }, "the walk back to bed")?;
    // The carer steps to their place by the bed, clear of the walker (`watch_spot`).
    let by_bed = watch_spot(stage, at_rest, d.edge.position).ok_or(Miss::NoWatch)?;
    let watcher = c.staff(P::Standing, by_bed, facing(by_bed, d.edge.position));
    let here = v.carer.last().cloned().flatten().ok_or(Miss::NoWatch)?.position;
    carer_walk(&c, &mut v, here, by_bed, Some(watcher.clone()), false, "the carer's step to the bed")?;
    let s = v.len();
    v.hold(&d.edge, P::SittingOnBedEdge, frames_in(4.0), None, at_rest);
    carer_from(&mut v, s, &watcher);
    v.change_to(&d.lying, P::LyingInBed);
    let s = v.len();
    v.hold(&d.lying, P::LyingInBed, frames_in(4.0), None, at_rest);
    carer_from(&mut v, s, &watcher);
    // The carer leaves; 3 s follow alone.
    carer_walk(&c, &mut v, by_bed, STAFF_ENTRY, None, false, "the carer's walk out")?;
    v.hold(&d.lying, P::LyingInBed, frames_in(3.0), None, at_rest);
    Ok(FallFrames { v, fall, kneel, stood })
}

/// G-N's frames (`super::kneel_frames`) with every move walked, turned or posed: she stands up from the bed edge
/// (`bed`: the edge, her standing figure up from it, `rise`, and her in bed) and stands 2 s; she walks to the
/// armchair and sits down on it (`sit_down`), or walks to her place and turns there; the carer walks in, kneels,
/// stands and walks out as the snapped script's; she stays, gets up from the chair, walks back and sits down on the
/// bed edge, and lies down (`change`).
#[allow(clippy::too_many_arguments)]
pub(super) fn kneel_frames(stage: &Stage, layout: &Layout, times: &[f32], rid: &str, parked: Pose2, bed: [&PersonFrame; 3], her: &PersonFrame, posture: P, stays_s: f32, kneeler: &PersonFrame) -> Result<KneelFrames, Miss> {
    let c = Ctx { stage, layout, times, rid };
    let [edge, up, lying] = bed;
    let kp = kneeler.position;
    let mut v = GVisit::default();
    v.hold(edge, P::SittingOnBedEdge, frames_in(3.0), None, parked);
    v.change_to(up, P::Standing);
    v.hold(up, P::Standing, frames_in(2.0), None, parked);
    // Her walk there, past the parked walker.
    if posture == P::SittingInChair {
        sit_down(&c, &mut v, her, posture, Company::Alone, "her walk there")?;
    } else {
        walk_to(&c, &mut v, her.position, her.clone(), false, Company::Alone, "her walk there")?;
        v.turn_to(&c, her.yaw_rad);
    }
    // The carer walks in and kneels.
    carer_walk(&c, &mut v, STAFF_ENTRY, kp, Some(kneeler.clone()), true, "the carer's walk in")?;
    let kneel = v.len();
    v.hold(her, posture, frames_in(KNEEL_S), Some(kneeler), parked);
    v.hold(her, posture, frames_in(1.0), Some(&carer_at(P::Standing, kp, her.position)), parked);
    // The carer walks out.
    carer_walk(&c, &mut v, kp, STAFF_ENTRY, None, false, "the carer's walk out")?;
    let left = v.len();
    // She stays, gets up, walks back past the parked walker, sits down on the bed edge and lies down.
    v.hold(her, posture, frames_in(stays_s), None, parked);
    if posture == P::SittingInChair {
        v.change_to(&rise(her), P::Standing);
    }
    sit_down(&c, &mut v, edge, P::SittingOnBedEdge, Company::Alone, "her walk back")?;
    v.hold(edge, P::SittingOnBedEdge, frames_in(4.0), None, parked);
    v.change_to(lying, P::LyingInBed);
    v.hold(lying, P::LyingInBed, frames_in(4.0), None, parked);
    Ok(KneelFrames { v, kneel, left })
}

impl Builder<'_> {
    /// Her frames `ps`, true posture `posture` in the camera's room; in the bathroom (`bath`) their true state
    /// `InBathroom` and no posture label, as `walk_route` labels them.
    fn add(&mut self, ps: Vec<PersonFrame>, posture: P, bath: &Room) {
        for mut p in ps {
            let inside = bath.contains(p.position);
            if inside {
                p.truth_state = PersonState::InBathroom;
            }
            self.push(vec![p], (!inside).then_some(posture));
        }
    }
}

/// `bathroom_visit_scripted` with every move walked, turned or posed: she sits up onto the bed edge, stands up from
/// it (`rise`, her place on the edge drawn until she stands clear of the walker parked at the bedside, `draw_edge`)
/// and walks from there along the World's route, on an occupancy grid that holds the parked walker too, so it goes
/// round it; she turns to the toilet, sits down on it and stands up from it in front of it (`change`); she walks back
/// to where she stood up, turns, sits down on the bed edge and lies down. The times, the door and the companion are
/// the snapped visit's; the seated stay is shorter by the two changes' time, so the stay is as long.
pub(super) fn bathroom_visit(stage: &Stage, layout: &Layout, resident: &str, id: String, rng: &mut ChaCha8Rng, script: &VisitScript) -> Result<Episode, String> {
    use vigil_day::grid_search::{first_path, ladder};
    use vigil_world::apartment::TOILET_SEAT_M;
    let (bath, leaf, habit) = bathroom_of(layout, resident, &id)?;
    let p = stage.places;
    let parked = Pose2 { x: p.aid_bedside[0], y: p.aid_bedside[1], yaw: 0.0 };
    let mut grid = vigil_world::apartment::rasterise(layout);
    let r = vigil_world::footprint::aid_rect(parked);
    grid.fill_box(r.c, [2.0 * r.half[0], 2.0 * r.half[1]], r.yaw);
    let maps = ladder(&grid, &vigil_day::places::PERSON_CLEARANCES_M);
    // The World's route, ending exactly at the place (its last point is the free cell nearest it).
    let route = |a: [f32; 2], b: [f32; 2]| {
        first_path(&maps, a, b)
            .map(|(mut path, r)| {
                if path.last() != Some(&b) {
                    path.push(b);
                }
                (path, r)
            })
            .ok_or(format!("{id}: no walking route from {a:?} to {b:?} at any clearance"))
    };
    let her = |posture: P, pos: [f32; 2], yaw: f32, support: f32| person_frame(resident, Role::Resident, posture, At { pos, yaw, support }, 0.0, false);
    let mut b = Builder::new(stage, resident);
    let lying = asleep(&mut b, rng);
    let (edge, up) = draw_edge(stage, rng, resident, parked).ok_or(format!("{id}: no place on the bed edge to stand up from clear of the walker"))?;
    b.add(change(&lying, &edge), P::SittingOnBedEdge, bath);
    b.hold(&edge, P::SittingOnBedEdge, rng.gen_range(5.0..9.0), &[]);
    b.add(change(&edge, &up), P::Standing, bath);
    b.hold(&up, P::Standing, 2.0, &[]);
    let (to_bath, r_in) = route(up.position, p.bathroom_inside)?;
    let yaw = b.walk_route(to_bath, r_in, up.yaw_rad, bath, &leaf).map_err(|e| format!("{id}: {e}"))?;
    let front = her(P::Standing, p.bathroom_inside, p.toilet_yaw, 0.0);
    let seated = her(P::SittingInChair, p.toilet_seat, p.toilet_yaw, TOILET_SEAT_M);
    b.add(turned(&her(P::Standing, p.bathroom_inside, yaw, 0.0), p.toilet_yaw), P::Standing, bath);
    let (sit, stand) = (change(&front, &seated), change(&seated, &front));
    let seated_s = script.stay_s - 2.0 * TOILET_STAND_S - (sit.len() + stand.len()) as f32 / RATE_HZ;
    if seated_s < 0.0 {
        return Err(format!("{id}: a stay of {} s is shorter than standing in front of the toilet and sitting down and up", script.stay_s));
    }
    let stay_from = b.frames.len();
    b.door.target_rad = habit;
    b.stay_in_bathroom(&front, TOILET_STAND_S);
    b.add(sit, P::SittingInChair, bath);
    b.stay_in_bathroom(&seated, seated_s);
    b.add(stand, P::Standing, bath);
    b.leave_toilet(&front);
    let (to_bed, r_out) = route(p.bathroom_inside, up.position)?;
    let yaw = b.walk_route(to_bed, r_out, p.toilet_yaw, bath, &leaf).map_err(|e| format!("{id}: {e}"))?;
    let back = her(P::Standing, up.position, yaw, 0.0);
    let turn = turned(&back, edge.yaw_rad);
    let last = turn.last().cloned().unwrap_or(back);
    b.add(turn, P::Standing, bath);
    b.add(change(&last, &edge), P::SittingOnBedEdge, bath);
    b.hold(&edge, P::SittingOnBedEdge, 4.0, &[]);
    b.add(change(&edge, &lying), P::LyingInBed, bath);
    b.hold(&lying, P::LyingInBed, 6.0, &[]);
    finish_visit(b, stage, layout, &maps, script, stay_from, id, rng)
}
