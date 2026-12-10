//! The residents' walks on the state lattice (#145, N-05; design §5):
//! every walk a resident makes is a lattice plan (vigil-world
//! `gait::WalkPlanner`), walked exactly (`walk::PoseWalk`).
//!
//! - A walk inside an apartment is planned in the standard apartment's own
//!   frame, so all eight apartments and vigil-day plan on one geometry:
//!   between two places from the place's standing pose, the floor plan's
//!   walk (vigil-day `FloorPlan::walk`, planned round the docked robot);
//!   from anywhere else, planned now, round the robot if it is docked
//!   (design Q4) and round the resident's own walker where it stands if
//!   they walk without it.
//! - A walk out of the apartment (to the lounge, and back) is planned on
//!   foot over the wing.
//! - Giving way to the robot (`give_way`) plans the rest of a walk again
//!   round it, from where they stopped (a start a few millimetres into it
//!   is left by the planner's widen-only start escape, `gait::START_ESCAPE`).
//!
//! A walk that cannot be planned fails loudly: there is no straight-line
//! walk, no jump and no silent stop.

use crate::layout::Wing;
use crate::placement::Placement;
use vigil_day::places::{Approach, FloorPlan, Place};
use vigil_nav::lattice::Segment;
use vigil_nav::shape::{Disc, Rect, Shape};
use vigil_nav::Pose2;
use vigil_world::gait::{self, Rates, WalkError, WalkGoal, WalkPlanner};
use vigil_world::walk::PoseWalk;

/// The robot counts as docked within this of its docking pose, m [D: 5 cm,
/// well inside its own docking tolerance's scale and far under any
/// errand's travel].
pub const DOCKED_M: f32 = 0.05;

/// The residents' walk planning for the whole wing.
pub struct PeopleNav {
    /// The standard apartment's places and walks (vigil-day), in its frame.
    pub floor_plan: FloorPlan,
    apartment: WalkPlanner,
    /// The standard apartment's walls' extent (its frame starts at 0, 0).
    span: [f32; 2],
    wing_layout: vigil_contract::Layout,
    wing: Option<WalkPlanner>,
    /// Plans made here (not the floor plan's), and their on-CPU times, s.
    pub plan_cpu_s: Vec<f64>,
}

/// `s` turned into the frame `f` maps it to (a placement's to_local or to_wing).
fn shape_with(s: &Shape, f: impl Fn(Pose2) -> Pose2) -> Shape {
    match s {
        Shape::Disc(d) => {
            let c = f(Pose2 { x: d.c[0], y: d.c[1], yaw: 0.0 });
            Shape::Disc(Disc { c: [c.x, c.y], r: d.r })
        }
        Shape::Rect(r) => {
            let c = f(Pose2 { x: r.c[0], y: r.c[1], yaw: r.yaw });
            Shape::Rect(Rect { c: [c.x, c.y], yaw: c.yaw, half: r.half })
        }
    }
}

/// `seg` with its poses mapped by `f`.
fn segment_with(seg: &Segment, f: impl Fn(Pose2) -> Pose2) -> Segment {
    Segment { from: f(seg.from), to: f(seg.to), ..*seg }
}

impl PeopleNav {
    /// For `wing`, its apartments' walks from `floor_plan` (the standard
    /// apartment's: `FloorPlan::new(&wing.apartment)`).
    pub fn new(wing: &Wing, floor_plan: FloorPlan) -> PeopleNav {
        PeopleNav {
            floor_plan,
            apartment: WalkPlanner::new(&wing.apartment.layout),
            span: wing.span,
            wing_layout: wing.layout.clone(),
            wing: None,
            plan_cpu_s: Vec::new(),
        }
    }

    /// For `wing`, with its standard apartment's floor plan.
    pub fn of(wing: &Wing) -> PeopleNav {
        PeopleNav::new(wing, FloorPlan::new(&wing.apartment))
    }

    /// How a walk to `p` ends in the apartment at `pl`, in the wing's frame.
    pub fn approach(&self, pl: &Placement, p: Place) -> Approach {
        let a = self.floor_plan.approach(p);
        Approach { stand: pl.pose_to_wing(a.stand), walker: pl.pose_to_wing(a.walker), back_up: a.back_up }
    }

    /// The floor plan's walk from `from` to `to` in the apartment at `pl`,
    /// in the wing's frame.
    pub fn route(&self, pl: &Placement, with_walker: bool, from: Place, to: Place) -> Option<Vec<Segment>> {
        self.floor_plan.walk(with_walker, from, to).map(|r| r.segments.iter().map(|s| segment_with(s, |q| pl.pose_to_wing(q))).collect())
    }

    /// A walk from `start` to `goal` (wing frame) for the resident of the
    /// apartment at `pl`, with their walker on the grips or without, round
    /// `dynamic` (wing frame): inside the apartment on its plan (in its
    /// own frame), else on foot over the wing. The plan's segments in the
    /// wing's frame.
    pub fn plan_walk(&mut self, pl: &Placement, start: Pose2, goal: WalkGoal, with_walker: bool, dynamic: &[Shape]) -> Result<Vec<Segment>, WalkError> {
        let t0 = vigil_world::thread_cpu_time();
        let (a, b) = (pl.pose_to_local(start), pl.pose_to_local(goal.pose));
        let inside = |p: Pose2| p.x >= 0.0 && p.y >= 0.0 && p.x <= self.span[0] && p.y <= self.span[1];
        let segs = if inside(a) && inside(b) {
            let local: Vec<Shape> = dynamic.iter().map(|s| shape_with(s, |q| pl.pose_to_local(q))).collect();
            let plan = self.apartment.plan(a, WalkGoal { pose: b, ..goal }, with_walker, &local)?;
            plan.segments.iter().map(|s| segment_with(s, |q| pl.pose_to_wing(q))).collect()
        } else {
            assert!(!with_walker, "a walk with the walker out of the apartment: none is planned (the residents who leave it walk on foot)");
            let layout = &self.wing_layout;
            let wing = self.wing.get_or_insert_with(|| WalkPlanner::on_foot(layout));
            wing.plan(start, goal, false, dynamic)?.segments
        };
        self.plan_cpu_s.push(vigil_world::thread_cpu_time().saturating_sub(t0).as_secs_f64());
        Ok(segs)
    }
}

/// Who walks, where: the resident's apartment (its placement, and its
/// robot's dock in the wing's frame), what they see now, and their rates
/// with their walker (or on foot, if they use none).
#[derive(Clone, Copy, Debug)]
pub struct Walker<'a> {
    pub who: &'a str,
    pub placement: Placement,
    pub dock: [f32; 2],
    pub uses_aid: bool,
    pub rates: Rates,
    /// The robot's base centre and their walker where they truly are (wing frame).
    pub robot: Option<[f32; 2]>,
    pub walker: Option<Pose2>,
}

impl Walker<'_> {
    /// Their rates on this walk: with the walker, or without it (a walker
    /// user's unaided, `gait::UNAIDED_RATIO`).
    fn rates_for(&self, with_walker: bool) -> Rates {
        if with_walker || !self.uses_aid {
            self.rates
        } else {
            self.rates.unaided()
        }
    }

    /// What a walk keeps out of besides the layout: the robot when it is
    /// docked, or when `round_robot` (a replan round it); their own walker
    /// where it stands when they walk without it.
    fn dynamic(&self, with_walker: bool, round_robot: bool) -> Vec<Shape> {
        let mut out = Vec::new();
        if let Some(rb) = self.robot.filter(|rb| round_robot || vigil_nav::geom::dist(*rb, self.dock) <= DOCKED_M) {
            out.push(gait::robot_disc(rb));
        }
        if !with_walker && self.uses_aid {
            out.extend(self.walker.map(gait::walker_box));
        }
        out
    }
}

/// A resident's walk: where it goes, with or without the walker, at which
/// rates, round the robot where it stood when planned (if it was); and the
/// walk itself.
#[derive(Clone, Debug)]
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Walking {
    pub goal: WalkGoal,
    pub with_walker: bool,
    pub rates: Rates,
    pub round_robot: Option<[f32; 2]>,
    pub walk: PoseWalk,
}

impl Walking {
    /// The walk from `start` to `goal` for `w`: from a place's standing pose
    /// (`from`, with the walker or on foot if they use none) the floor
    /// plan's walk to `to`; from anywhere else planned now. A walk that
    /// cannot be planned fails loudly.
    pub fn start(nav: &mut PeopleNav, w: &Walker, start: Pose2, goal: WalkGoal, places: Option<(Place, Place)>, with_walker: bool) -> Walking {
        let rates = w.rates_for(with_walker);
        let pl = w.placement;
        let at_place = |from: Place| {
            let s = nav.approach(&pl, from).stand;
            vigil_nav::geom::dist([s.x, s.y], [start.x, start.y]) <= vigil_world::world::AID_AT_M && vigil_nav::geom::wrap(s.yaw - start.yaw).abs() <= vigil_world::world::AID_AT_RAD
        };
        let route = places.filter(|&(from, _)| (with_walker || !w.uses_aid) && at_place(from)).and_then(|(from, to)| nav.route(&pl, with_walker, from, to));
        let (segs, round_robot) = match route {
            // Planned round the robot at its dock (vigil-day `FloorPlan`).
            Some(mut segs) => {
                segs[0].from = start;
                (segs, Some(w.dock))
            }
            None => {
                let dynamic = w.dynamic(with_walker, false);
                let round = w.robot.filter(|_| dynamic.iter().any(|s| matches!(s, Shape::Disc(_))));
                (nav.plan_walk(&pl, start, goal, with_walker, &dynamic).unwrap_or_else(|e| panic!("{}: {e}", w.who)), round)
            }
        };
        Walking { goal, with_walker, rates, round_robot, walk: PoseWalk::new(segs, &rates) }
    }

    /// One step, giving way to the robot (`give_way`): stopped by it, the
    /// rest of the walk planned again round it from where they stand.
    /// `holding`: the walker on their grips now.
    pub fn step(&mut self, give_way: &mut crate::give_way::GiveWay, nav: &mut PeopleNav, w: &Walker, holding: bool, t: f32, dt: f32) {
        let (goal, with_walker, rates) = (self.goal, self.with_walker, self.rates);
        let dynamic = |rb: [f32; 2]| Walker { robot: Some(rb), ..*w }.dynamic(with_walker, true);
        let pl = w.placement;
        let replanned = give_way.step(&mut self.walk, holding, w.robot, self.round_robot, t, dt, |from, rb| {
            nav.plan_walk(&pl, from, goal, with_walker, &dynamic(rb)).ok().map(|segs| PoseWalk::new(segs, &rates))
        });
        if replanned {
            self.round_robot = w.robot;
        }
    }
}

/// The pass rule of the walks (design #145 §6), for the tests: at every
/// step, how far the walker's box (wherever it is: held, slid, let go) and
/// the body's disc (walking, or standing between moves) go into the
/// layout's walls between their doors and its furniture (vigil-world
/// `footprint::obstacles`, exact), and the gap between the walker and the
/// robot's base.
#[cfg(test)]
pub(crate) mod pass_rule {
    use crate::resident::WingResident;
    use vigil_contract::Posture;
    use vigil_nav::shape::Rect;
    use vigil_nav::Pose2;

    /// At most this far into anything, m (the night check's, `motion`).
    pub const DEPTH_M: f32 = crate::motion::FOOTPRINT_DEPTH_M;
    /// The walker and the robot's base at least this far apart, m (design §6: f32 rounding).
    pub const ROBOT_GAP_M: f32 = -1e-5;

    /// The deepest of one kind so far: how deep, and where.
    #[derive(Clone, Debug, Default)]
    pub struct Deepest {
        pub depth_m: f32,
        pub at: String,
        /// Steps deeper than `DEPTH_M`.
        pub over: usize,
    }

    impl Deepest {
        fn see(&mut self, depth_m: f32, at: impl FnOnce() -> String) {
            if depth_m > DEPTH_M {
                self.over += 1;
            }
            if depth_m > self.depth_m {
                self.depth_m = depth_m;
                self.at = at();
            }
        }
    }

    /// The audit of a run of steps among `obs`.
    pub struct Audit {
        obs: Vec<Rect>,
        pub walker: Deepest,
        pub body: Deepest,
        /// The least walker–robot gap, and where.
        pub robot_gap_m: f32,
        pub robot_at: String,
        pub steps: usize,
    }

    impl Audit {
        /// Against every obstacle of `layout` (vigil-world `footprint::obstacles`).
        pub fn of(layout: &vigil_contract::Layout) -> Audit {
            Audit { obs: vigil_world::footprint::obstacles(layout), walker: Deepest::default(), body: Deepest::default(), robot_gap_m: f32::INFINITY, robot_at: String::new(), steps: 0 }
        }

        fn depth(&self, gap: impl Fn(&Rect) -> f32) -> (f32, Option<Rect>) {
            self.obs.iter().map(|o| (-gap(o), o)).fold((f32::NEG_INFINITY, None), |a, (d, o)| if d > a.0 { (d, Some(*o)) } else { a })
        }

        /// One step of resident `r` with the walker at `w` and the robot at
        /// `robot`; `label` says where (only made for a new deepest).
        pub fn step(&mut self, label: &dyn Fn() -> String, r: &WingResident, w: Option<Pose2>, robot: Option<[f32; 2]>) {
            self.steps += 1;
            let what = |o: Option<Rect>| o.map_or(String::new(), |o| format!("the box at ({:.2}, {:.2}) {:.2} x {:.2} m", o.c[0], o.c[1], 2.0 * o.half[0], 2.0 * o.half[1]));
            if let Some(w) = w {
                let rect = vigil_world::footprint::aid_rect(w);
                let (d, o) = self.depth(|o| rect.gap(o));
                self.walker.see(d, || format!("{}: the walker {d:.4} m into {} ({:?}, {:?})", label(), what(o), r.state, r.hands));
                if let Some(rb) = robot {
                    let gap = crate::give_way::walker_gap_m(w, rb);
                    if gap < self.robot_gap_m {
                        self.robot_gap_m = gap;
                        self.robot_at = format!("{}: {:?}", label(), r.state);
                    }
                }
            }
            if r.posture == Posture::Walking || (r.posture == Posture::Standing && !r.in_transfer()) {
                let (d, o) = self.depth(|o| o.disc_gap(r.pos, crate::give_way::BODY_RADIUS_M));
                self.body.see(d, || format!("{}: the body {d:.4} m into {} ({:?})", label(), what(o), r.state));
            }
        }

        /// What broke the pass rule (empty: nothing).
        pub fn faults(&self) -> Vec<String> {
            let mut v = Vec::new();
            for (what, d) in [("walker", &self.walker), ("body", &self.body)] {
                if d.over > 0 {
                    v.push(format!("the {what}: {} steps over {DEPTH_M} m in, deepest {}", d.over, d.at));
                }
            }
            if self.robot_gap_m < ROBOT_GAP_M {
                v.push(format!("the walker {:.5} m into the robot: {}", -self.robot_gap_m, self.robot_at));
            }
            v
        }

        pub fn line(&self) -> String {
            format!(
                "{} steps; the walker at most {:.4} m into anything ({}), the body {:.4} m ({}); the walker at least {:.4} m from the robot",
                self.steps, self.walker.depth_m, self.walker.at, self.body.depth_m, self.body.at, self.robot_gap_m
            )
        }
    }

    mod tests {
        use super::*;

        /// The rule's body exemption is by phase, not by item: the body is
        /// judged walking, and standing with no transfer under way
        /// (`WingResident::in_transfer`: the pelvis moving between a seat and
        /// its standing pose), against every item. Seated on the toilet, the
        /// pelvis on its seat, the body is not judged; at the same pelvis
        /// walking, or standing between moves, it fails on the toilet; walking
        /// into another item (the bed) fails on it. The walker's box is
        /// judged seated too.
        #[test]
        fn the_body_is_judged_against_every_item_walking_or_standing_and_not_seated() {
            use vigil_world::footprint::furniture_rect;
            let wing = crate::layout::build();
            let s = &wing.slots[0];
            let plan = crate::plan::tonight().into_iter().next().expect("a night");
            let mut r = WingResident::new("r", 0, plan, s.places, s.placement, wing.lounge);
            let item = |id: &str| furniture_rect(wing.layout.furniture.iter().find(|f| f.id == format!("{}/{id}", s.id)).expect("an item"));
            let text = |o: Rect| format!("the box at ({:.2}, {:.2}) {:.2} x {:.2} m", o.c[0], o.c[1], 2.0 * o.half[0], 2.0 * o.half[1]);
            let audit = |r: &WingResident, w: Option<Pose2>| {
                let mut a = Audit::of(&wing.layout);
                a.step(&|| String::from("here"), r, w, None);
                a
            };
            assert!(!r.in_transfer());
            (r.pos, r.posture) = (s.places.toilet_seat, Posture::Sitting);
            let seated = audit(&r, None);
            assert_eq!((seated.body.over, seated.body.depth_m), (0, 0.0), "seated: the body is not judged");
            for posture in [Posture::Walking, Posture::Standing] {
                r.posture = posture;
                let a = audit(&r, None);
                assert!(a.body.over == 1 && a.body.at.contains(&text(item("toilet"))), "{posture:?} over the toilet's seat: {}", a.body.at);
            }
            let bed = item("bed");
            (r.pos, r.posture) = (bed.c, Posture::Walking);
            let a = audit(&r, None);
            assert!(a.body.over == 1 && a.body.at.contains(&text(bed)), "walking into the bed: {}", a.body.at);
            r.posture = Posture::Sitting;
            let a = audit(&r, Some(Pose2 { x: bed.c[0], y: bed.c[1], yaw: 0.0 }));
            assert!(a.walker.over == 1 && a.body.over == 0, "seated, the walker in the bed: {}", a.walker.at);
        }
    }
}
