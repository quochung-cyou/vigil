//! The walking aid's floor position from its segmented region, with the
//! walker's real geometry rather than one assumed height.
//!
//! The region's centroid back-projected onto one plane put the aid 0.36 m
//! off at p50 (robotsens-19c's measurement: a ceiling camera sees mostly the
//! walker's upper tubes, far above any single plane). Here:
//! - **Ground contact first**: the region's cells back-projected onto the
//!   floor; a vertical leg's cells fall on a streak running away from the
//!   camera from where the leg stands, so the cells that land nearest the
//!   camera's foot are the near legs' contacts. The walker's centre lies
//!   about half its depth beyond them, away from the camera.
//! - **Then the frame itself**: the reference walker (vigil-hw
//!   `walkers::WALKER`: four legs to the floor, side rails at the top and low,
//!   the front cross bar, the grips) sampled in 3D, projected through the
//!   calibration, and moved about that start until it covers the region's
//!   cells best and least outside them (coarse to fine, position and heading).

use crate::calib::Calibration;
use crate::decode::Region;
use crate::spec::{GRID_W, PAD_TOP, STRIDE};

/// Points along the walker's tubes, its own frame (x forward, z up), m.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkerModel {
    pub points: Vec<[f64; 3]>,
    /// Half its footprint, along and across (leg axes plus the tube), m.
    pub half: [f64; 2],
}

/// Spacing of the model's points along each tube, m [D: about one camera
/// cell at the room's nearest walker positions].
pub const MODEL_STEP_M: f64 = 0.04;

impl WalkerModel {
    /// The walker `w` (vigil-hw `walkers::WALKER` for the reference walker).
    pub fn of(w: &vigil_hw::walkers::Walker) -> Self {
        let (x, y, h) = (w.leg_x(), w.leg_y(), w.h_m);
        let mut points = Vec::new();
        let mut tube = |a: [f64; 3], b: [f64; 3]| {
            let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
            let n = (len / MODEL_STEP_M).ceil().max(1.0) as usize;
            for i in 0..=n {
                let s = i as f64 / n as f64;
                points.push([a[0] + s * (b[0] - a[0]), a[1] + s * (b[1] - a[1]), a[2] + s * (b[2] - a[2])]);
            }
        };
        let top = h - w.rail_drop_m;
        for sx in [-1.0, 1.0] {
            for sy in [-1.0, 1.0] {
                // The legs, floor to the top rail.
                tube([sx * x, sy * y, 0.0], [sx * x, sy * y, top]);
            }
        }
        for sy in [-1.0, 1.0] {
            // Each side frame's top and low rails, rear post to front post.
            tube([-x, sy * y, top], [x, sy * y, top]);
            tube([-x, sy * y, w.low_rail_m], [x, sy * y, w.low_rail_m]);
            // The grip on the rear post's top, running forward.
            tube([-x, sy * y, h], [-x + w.grip_length_m, sy * y, h]);
        }
        // The cross bar between the front legs.
        tube([x, -y, w.cross_bar_m], [x, y, w.cross_bar_m]);
        WalkerModel { points, half: [x + w.tube_r_m, y + w.tube_r_m] }
    }
}

/// A piece of the room's fixed furniture as the site layout places it
/// (vigil-contract `Furniture`): its footprint's centre, its size along its
/// own x and y and its height, and its heading; it stands on the floor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Occluder {
    pub centre: [f32; 2],
    pub size: [f32; 3],
    pub yaw: f32,
}

impl Occluder {
    /// Does the segment from `a` to `b` pass through the box before `b`?
    fn blocks(&self, a: [f64; 3], b: [f64; 3]) -> bool {
        let (s, c) = (self.yaw as f64).sin_cos();
        let local = |p: [f64; 3]| {
            let (dx, dy) = (p[0] - self.centre[0] as f64, p[1] - self.centre[1] as f64);
            [c * dx + s * dy, -s * dx + c * dy, p[2]]
        };
        let (la, lb) = (local(a), local(b));
        let lo = [-self.size[0] as f64 / 2.0, -self.size[1] as f64 / 2.0, 0.0];
        let hi = [self.size[0] as f64 / 2.0, self.size[1] as f64 / 2.0, self.size[2] as f64];
        // Slabs, up to just short of `b` (a point on a box's surface is not hidden by it).
        let (mut t0, mut t1): (f64, f64) = (0.0, 1.0 - 1e-3);
        for k in 0..3 {
            let d = lb[k] - la[k];
            if d.abs() < 1e-12 {
                if la[k] < lo[k] || la[k] > hi[k] {
                    return false;
                }
                continue;
            }
            let (u, v) = ((lo[k] - la[k]) / d, (hi[k] - la[k]) / d);
            t0 = t0.max(u.min(v));
            t1 = t1.min(u.max(v));
            if t0 > t1 {
                return false;
            }
        }
        true
    }
}

/// Grid of the visibility look-up (`Visibility`), m [D: a cell of the camera
/// covers about 5 cm at the room's walker places].
pub const VISIBILITY_RES_M: f64 = 0.04;
pub const VISIBILITY_ZRES_M: f64 = 0.05;

/// Which points the camera sees past the room's fixed furniture: a grid
/// over the furniture's surroundings, floor to the walker's height, each
/// cell's centre tested once against every box (outside it, exactly).
pub struct Visibility {
    lens: [f64; 3],
    occluders: Vec<Occluder>,
    origin: [f64; 2],
    n: [usize; 3],
    seen: Vec<bool>,
}

impl Visibility {
    /// For the camera of `calib` and these boxes, up to `height` m.
    pub fn new(calib: &Calibration, occluders: &[Occluder], height: f64) -> Self {
        let lens = calib.position;
        let mut v = Visibility { lens, occluders: occluders.to_vec(), origin: [0.0; 2], n: [0; 3], seen: Vec::new() };
        if occluders.is_empty() {
            return v;
        }
        // The furniture and the camera's foot, 2 m round [D: where a hidden walker can stand].
        let (mut lo, mut hi) = ([lens[0], lens[1]], [lens[0], lens[1]]);
        for o in occluders {
            let r = (o.size[0] as f64).hypot(o.size[1] as f64) / 2.0;
            lo = [lo[0].min(o.centre[0] as f64 - r), lo[1].min(o.centre[1] as f64 - r)];
            hi = [hi[0].max(o.centre[0] as f64 + r), hi[1].max(o.centre[1] as f64 + r)];
        }
        v.origin = [lo[0] - 2.0, lo[1] - 2.0];
        v.n = [
            ((hi[0] - lo[0] + 4.0) / VISIBILITY_RES_M).ceil() as usize,
            ((hi[1] - lo[1] + 4.0) / VISIBILITY_RES_M).ceil() as usize,
            (height / VISIBILITY_ZRES_M).ceil() as usize + 1,
        ];
        v.seen = vec![true; v.n[0] * v.n[1] * v.n[2]];
        for k in 0..v.n[2] {
            for j in 0..v.n[1] {
                for i in 0..v.n[0] {
                    let p = [
                        v.origin[0] + (i as f64 + 0.5) * VISIBILITY_RES_M,
                        v.origin[1] + (j as f64 + 0.5) * VISIBILITY_RES_M,
                        k as f64 * VISIBILITY_ZRES_M,
                    ];
                    v.seen[(k * v.n[1] + j) * v.n[0] + i] = !v.occluders.iter().any(|o| o.blocks(lens, p));
                }
            }
        }
        v
    }

    /// Does the camera see point `p` past the furniture?
    pub fn sees(&self, p: [f64; 3]) -> bool {
        if self.occluders.is_empty() {
            return true;
        }
        let (fi, fj, fk) = ((p[0] - self.origin[0]) / VISIBILITY_RES_M, (p[1] - self.origin[1]) / VISIBILITY_RES_M, p[2] / VISIBILITY_ZRES_M);
        let inside = fi >= 0.0 && fj >= 0.0 && fk >= 0.0 && (fi as usize) < self.n[0] && (fj as usize) < self.n[1] && (fk.round() as usize) < self.n[2];
        if inside {
            self.seen[((fk.round() as usize) * self.n[1] + fj as usize) * self.n[0] + fi as usize]
        } else {
            !self.occluders.iter().any(|o| o.blocks(self.lens, p))
        }
    }
}

/// The last confident walker estimate, held for less certain ones while
/// nothing near it could have moved the aid (vigil-perception
/// `WalkerConfig::hold`). The walker is the object that moves while partly
/// hidden: the resident walks off with it, or someone the camera misses
/// moves it. The robot could move it only by touching it (it no longer tows
/// the walker). Released when the robot or a person comes near the held
/// place, or when a frame's estimate cannot be there even within both bounds.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct Hold {
    held: Option<vigil_contract::PerceivedObject>,
    /// When the held estimate was seen (`update_seated`), s.
    #[cfg_attr(feature = "sim-checkpoint", serde(default))]
    held_t: f32,
}

/// How near the robot or a person must come to the held aid to release it, and how sure an estimate is held, m.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoldRule {
    pub robot_m: f32,
    pub person_m: f32,
    pub sure_m: f32,
}

impl Hold {
    /// This frame's estimate `now`, the robot's and the people's positions:
    /// what to report, and the hold updated.
    pub fn update(
        &mut self,
        now: Option<vigil_contract::PerceivedObject>,
        robot: Option<[f32; 2]>,
        people: &[[f32; 2]],
        rule: HoldRule,
    ) -> Option<vigil_contract::PerceivedObject> {
        self.update_seated(now, robot, people, &[], rule, 0.0, -1.0)
    }

    /// `update`, at time `t` (s), with the people apart by what they can do
    /// to the aid: `movers` (upright, or on the floor) release the hold as
    /// in `update`; `seated` people (in bed, on its edge, in a chair) can
    /// only slide it within arm's reach, so while one is within `person_m`
    /// the held place stands with its bound grown by `seated_m_s` (m/s) for
    /// every second since it was seen. Negative `seated_m_s`: seated people
    /// release it too (`update`). A resident sitting up on the bed edge 0.4 m
    /// from the walker has not moved it yet; the care rule decides then.
    #[allow(clippy::too_many_arguments)]
    pub fn update_seated(
        &mut self,
        now: Option<vigil_contract::PerceivedObject>,
        robot: Option<[f32; 2]>,
        movers: &[[f32; 2]],
        seated: &[[f32; 2]],
        rule: HoldRule,
        t: f32,
        seated_m_s: f32,
    ) -> Option<vigil_contract::PerceivedObject> {
        let dist = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        let near = |people: &[[f32; 2]], p: [f32; 2]| people.iter().any(|q| dist(*q, p) <= rule.person_m);
        let moved = |p: [f32; 2]| robot.is_some_and(|r| dist(r, p) <= rule.robot_m) || near(movers, p) || (seated_m_s < 0.0 && near(seated, p));
        if self.held.as_ref().and_then(|h| h.position).is_none_or(moved) {
            self.held = None;
        }
        // A seated person within reach: the held place, its bound grown by how far they could have slid it since.
        if let Some(h) = self.held.as_mut() {
            if let (Some(p), Some(b)) = (h.position, h.position_error_m) {
                if seated_m_s >= 0.0 && near(seated, p) {
                    h.position_error_m = Some(b + seated_m_s * (t - self.held_t).max(0.0));
                    self.held_t = t;
                }
            }
        }
        // This frame's estimate cannot be where the held one is, even within
        // both bounds: the aid has moved, by someone the camera did not see
        // near it (people are missed too). The evidence wins over the hold.
        if let (Some(h), Some(o)) = (self.held.as_ref(), now.as_ref()) {
            if let (Some(hp), Some(op), Some(hb), Some(ob)) = (h.position, o.position, h.position_error_m, o.position_error_m) {
                if dist(hp, op) > hb + ob {
                    self.held = None;
                }
            }
        }
        let bound = |o: &vigil_contract::PerceivedObject| o.position_error_m.unwrap_or(f32::INFINITY);
        match (now, self.held.clone()) {
            (Some(o), _) if bound(&o) <= rule.sure_m => {
                self.held = Some(o.clone());
                self.held_t = t;
                Some(o)
            }
            // Less sure than the held one: the held place, this frame's region.
            (Some(o), Some(h)) if bound(&h) < bound(&o) => {
                Some(vigil_contract::PerceivedObject { position: h.position, position_error_m: h.position_error_m, ..o })
            }
            (None, Some(h)) => Some(h),
            (o, _) => o,
        }
    }
}

/// The farthest the walker's centre can lie from `est` (a floor point, m)
/// when some pixel of the image box `bbox_px` ([x0, y0, x1, y1], camera
/// pixels) shows a part of the walker: the ray through that pixel meets the
/// part between the floor and the walker's top (`top_m`), so on the floor
/// plan the part lies on the ray's trace between those two heights, and the
/// centre within `reach_m` of the part (the footprint's half diagonal: no
/// part of the walker is farther from its centre). The farthest trace point
/// from `est` over the box's edge at both heights, plus `reach_m`, m. (A
/// fixed height for the whole region, as the centroid on `WALKER_Z_M` takes
/// it, is off by the part's own height: a leg's foot alone lands 0.55 m
/// toward the camera, a top rail alone 0.6–0.8 m away from it.) The box's
/// edge is walked every `FRAGMENT_EDGE_STEP_PX`: the lens maps a straight
/// edge to a slightly curved trace, and between samples the trace bends by
/// far less than a millimetre over these few pixels. None if a ray misses
/// the floor or the top's plane.
pub fn fragment_bound_m(calib: &Calibration, bbox_px: [f32; 4], est: [f32; 2], top_m: f64, reach_m: f64) -> Option<f32> {
    let [x0, y0, x1, y1] = bbox_px.map(f64::from);
    let steps = |a: f64, b: f64| ((b - a) / FRAGMENT_EDGE_STEP_PX).ceil().max(1.0) as usize;
    let (nx, ny) = (steps(x0, x1), steps(y0, y1));
    let mut edge = Vec::with_capacity(2 * (nx + ny) + 4);
    for i in 0..=nx {
        let u = x0 + (x1 - x0) * i as f64 / nx as f64;
        edge.push((u, y0));
        edge.push((u, y1));
    }
    for j in 0..=ny {
        let v = y0 + (y1 - y0) * j as f64 / ny as f64;
        edge.push((x0, v));
        edge.push((x1, v));
    }
    let mut far = 0.0f64;
    for (u, v) in edge {
        for z in [0.0, top_m] {
            let p = calib.plane_point(u, v, z)?;
            far = far.max((p[0] as f64 - est[0] as f64).hypot(p[1] as f64 - est[1] as f64));
        }
    }
    Some((far + reach_m) as f32)
}

/// How finely `fragment_bound_m` walks a box's edge, px [D: half a camera
/// cell; a region's box is whole cells].
pub const FRAGMENT_EDGE_STEP_PX: f64 = 2.0;

impl WalkerModel {
    /// The farthest any of the walker's points lies from its centre on the
    /// floor plan, m: the footprint's half diagonal (`fragment_bound_m`'s reach).
    pub fn reach_m(&self) -> f64 {
        self.half[0].hypot(self.half[1])
    }
}

/// A marked cell farther than this from the projected frame counts as this
/// far, px [D: one and a half cells; a stray cell does not pull the fit].
pub const FIT_CAP_PX: f64 = 6.0;

/// The fit's result: the walker's centre on the floor and its heading, and
/// how well the projected frame matches the region (minus the mean capped
/// distance of the region's cells from the frame, px; 0 is a perfect fit).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct WalkerFit {
    pub centre: [f32; 2],
    pub yaw: f32,
    pub score: f32,
    /// The farthest a coarse pose lies from the fit while scoring within
    /// `FIT_AMBIGUITY_PX` of the coarse best, m: how well the marks fix the
    /// walker's place (a few cells leave many poses that fit them). The
    /// search follows such poses until none is on its edge (or the guard,
    /// `FIT_GUARD_HALF_DIAGONALS`, past which it counts at least that far).
    pub spread_m: f32,
}

impl WalkerFit {
    /// The bound on the fit's position error, m (`position_error_m`): the
    /// spread of the poses that fit as well, plus one coarse step (they are
    /// sampled on that grid, so their edge lies up to a step beyond the
    /// outermost one found).
    pub fn bound_m(&self) -> f32 {
        self.spread_m + COARSE_STEP_M as f32
    }
}

/// Coarse poses scoring within this of the coarse best count as fitting
/// the marks as well, px [D: an eighth of a camera cell on average].
pub const FIT_AMBIGUITY_PX: f64 = 0.5;

/// The coarse search's grid, m, its window about each start, in steps, and
/// its heading step, deg [D: the walker's 25 mm legs are about a camera cell
/// at the far wall; the window covers the footprint's half diagonal].
pub const COARSE_STEP_M: f64 = 0.05;
pub const COARSE_HALF_STEPS: i32 = 6;
pub const COARSE_YAW_STEP_DEG: f64 = 15.0;

/// Fitting poses are followed out to this many of the footprint's half
/// diagonals from the region's ground contact [D: three; no frame there
/// passes by the contact]. Reaching it, the fit states at least that far.
pub const FIT_GUARD_HALF_DIAGONALS: f64 = 3.0;

/// Image point of cell `c`'s centre.
fn centre_px(c: usize) -> (f64, f64) {
    let (x, y) = (c % GRID_W, c / GRID_W);
    ((x as f64 + 0.5) * STRIDE as f64, (y as f64 + 0.5) * STRIDE as f64 - PAD_TOP as f64)
}

/// Where the walker's near legs stand: the region's cells back-projected
/// onto the floor, the ones nearest the camera's foot (within 5 cm of the
/// nearest), averaged; and the unit direction away from the camera there.
pub fn ground_contact(region: &Region, calib: &Calibration) -> Option<([f64; 2], [f64; 2])> {
    let foot = [calib.position[0], calib.position[1]];
    let floor: Vec<([f64; 2], f64)> = region
        .cells
        .iter()
        .filter_map(|&c| {
            let (u, v) = centre_px(c);
            let p = calib.plane_point(u, v, 0.0)?;
            let p = [p[0] as f64, p[1] as f64];
            Some((p, (p[0] - foot[0]).hypot(p[1] - foot[1])))
        })
        .collect();
    let nearest = floor.iter().map(|f| f.1).fold(f64::INFINITY, f64::min);
    let near: Vec<[f64; 2]> = floor.iter().filter(|f| f.1 <= nearest + 0.05).map(|f| f.0).collect();
    if near.is_empty() {
        return None;
    }
    let n = near.len() as f64;
    let c = [near.iter().map(|p| p[0]).sum::<f64>() / n, near.iter().map(|p| p[1]).sum::<f64>() / n];
    let r = (c[0] - foot[0]).hypot(c[1] - foot[1]).max(1e-9);
    Some((c, [(c[0] - foot[0]) / r, (c[1] - foot[1]) / r]))
}

/// The walkers among the network's walker regions: it often splits one
/// walker's thin frame into pieces (three regions of 17, 7 and 4 cells for
/// one parked walker on the wing-r19c night, apt-1). Regions whose ground
/// contacts lie within the footprint's diagonal of a larger one's are that
/// walker's; each walker's cells together, largest first.
pub fn join(regions: &[Region], calib: &Calibration, model: &WalkerModel) -> Vec<Region> {
    let reach = 2.0 * model.half[0].hypot(model.half[1]);
    let mut order: Vec<&Region> = regions.iter().collect();
    order.sort_by_key(|r| std::cmp::Reverse(r.cells.len()));
    let mut walkers: Vec<([f64; 2], Vec<usize>)> = Vec::new();
    for r in order {
        let Some((c, _)) = ground_contact(r, calib) else { continue };
        match walkers.iter_mut().find(|w| (w.0[0] - c[0]).hypot(w.0[1] - c[1]) <= reach) {
            Some(w) => w.1.extend_from_slice(&r.cells),
            None => walkers.push((c, r.cells.clone())),
        }
    }
    let mut out: Vec<Region> = walkers.into_iter().map(|w| Region::new(w.1)).collect();
    out.sort_by_key(|r| std::cmp::Reverse(r.cells.len()));
    out
}

/// Pieces `join`'s ground-contact rule left apart are still one walker when
/// one pose of the reference walker puts its frame over each of them: the
/// full search on their cells together (`fit`), and each piece's mean capped
/// distance from that pose's projected frame (`PoseScore`) within
/// `JOIN_PIECE_PX`. The contact rule takes a piece's nearest cells for the
/// feet of its near legs; a piece without feet (a top rail, the low rail, a
/// leg's upper half) puts its contact far toward the camera, so the parked
/// walker of the wing's apt-3 reads as two regions 0.70 m apart in every frame
/// (4 network regions, every cell on the walker). Pieces whose centroids on
/// `JOIN_PLANE_Z_M` lie farther apart than `JOIN_REACH_HALF_DIAGONALS` of the
/// footprint's half diagonal are never tried. Largest first, as `join`.
pub fn join_pieces(regions: &[Region], calib: &Calibration, model: &WalkerModel, vis: &Visibility) -> Vec<Region> {
    join_pieces_with(regions, calib, model, |a, b| one_walker(a, b, calib, model, vis))
}

/// `join_pieces` with its pair decision given (`decide`: whether two pieces
/// are one walker, `one_walker` or a memo of it).
pub fn join_pieces_with(regions: &[Region], calib: &Calibration, model: &WalkerModel, mut decide: impl FnMut(&Region, &Region) -> bool) -> Vec<Region> {
    let mut out = join(regions, calib, model);
    let reach = JOIN_REACH_HALF_DIAGONALS * model.reach_m();
    let plane = |r: &Region| calib.plane_point(r.centroid_px[0] as f64, r.centroid_px[1] as f64, JOIN_PLANE_Z_M);
    loop {
        let mut merged = None;
        'pairs: for i in 0..out.len() {
            for j in i + 1..out.len() {
                let (Some(a), Some(b)) = (plane(&out[i]), plane(&out[j])) else { continue };
                if ((a[0] - b[0]) as f64).hypot((b[1] - a[1]) as f64) > reach {
                    continue;
                }
                if decide(&out[i], &out[j]) {
                    merged = Some((i, j));
                    break 'pairs;
                }
            }
        }
        let Some((i, j)) = merged else { break };
        let b = out.remove(j);
        let mut cells = std::mem::take(&mut out[i].cells);
        cells.extend_from_slice(&b.cells);
        out[i] = Region::new(cells);
        out.sort_by_key(|r| std::cmp::Reverse(r.cells.len()));
    }
    out
}

/// Whether one pose of the walker explains both pieces (`join_pieces`).
pub fn one_walker(a: &Region, b: &Region, calib: &Calibration, model: &WalkerModel, vis: &Visibility) -> bool {
    let mut cells = a.cells.clone();
    cells.extend_from_slice(&b.cells);
    let Some(f) = fit(&Region::new(cells), calib, model, vis) else { return false };
    let piece = |r: &Region| -PoseScore::new(r, model, calib, vis, Nearest::Near).score([f.centre[0] as f64, f.centre[1] as f64], f.yaw as f64);
    piece(a) <= JOIN_PIECE_PX && piece(b) <= JOIN_PIECE_PX
}

/// A piece lies on a pose's frame when its cells are within this of the
/// projected frame on average, px [D: a cell's centre lies up to 2.8 px (half
/// a cell's diagonal) from a tube that crosses its corner, and a projected
/// point up to half the model's 4 cm step (about 1.5 px at the room's far
/// side) from the next; a piece of another object, off the frame, counts
/// `FIT_CAP_PX` (6 px) for each cell].
pub const JOIN_PIECE_PX: f64 = 4.5;
/// `join_pieces` tries pieces whose centroids on this plane, m, lie within
/// this many of the footprint's half diagonals [D: a piece's height moves its
/// centroid on the 0.45 m plane by up to about 0.6 m either way, so two
/// pieces of one walker can lie 0.8 m + 2 × 0.6 m apart there: five half
/// diagonals, 2.0 m].
pub const JOIN_PLANE_Z_M: f64 = 0.45;
pub const JOIN_REACH_HALF_DIAGONALS: f64 = 5.0;

/// The walker's pose that best fits `region` (see the module), starting
/// half its depth beyond the ground contact.
pub fn fit(region: &Region, calib: &Calibration, model: &WalkerModel, vis: &Visibility) -> Option<WalkerFit> {
    full_search(region, calib, model, vis, Nearest::Near)
}

/// `fit` with the pose score's exhaustive nearest-point search, as `fit`
/// scored before the near search (`Nearest`): every marked cell against
/// every projected point. Its result is `fit`'s, bit for bit; it is kept
/// only to measure `fit` against (`vigil_realdata --latency`), scoring and
/// development use only.
pub fn fit_exhaustive(region: &Region, calib: &Calibration, model: &WalkerModel, vis: &Visibility) -> Option<WalkerFit> {
    full_search(region, calib, model, vis, Nearest::Exhaustive)
}

/// The full search of `fit`, its poses scored with the nearest-point search `nearest`.
fn full_search(region: &Region, calib: &Calibration, model: &WalkerModel, vis: &Visibility, nearest: Nearest) -> Option<WalkerFit> {
    let (contact, away) = ground_contact(region, calib)?;
    // The network marks only part of a walker (on the wing-r19c night, apt-1:
    // two near legs and a piece of rail, 24 cells, of the 78 the frame
    // covers): the frame must pass by every cell it marked, while what it
    // left out says little. Score: minus the mean distance from each marked
    // cell's centre to the nearest point of the projected frame, each capped.
    let mut pose = PoseScore::new(region, model, calib, vis, nearest);
    let mut score = |c: [f64; 2], yaw: f64| pose.score(c, yaw);
    // From the near legs' contact the centre lies away from the camera by
    // between the footprint's half width (seen face on) and its half
    // diagonal (seen corner on): start between them, the search covers both.
    let reach = 0.5 * (model.half[0].min(model.half[1]) + model.half[0].hypot(model.half[1]));
    // A second start that does not rest on the near legs being seen (furniture
    // can hide them, and then the nearest cells are some other part): the
    // region's centroid at the frame's own mid-height (the walker's geometry).
    let mut starts = vec![[contact[0] + away[0] * reach, contact[1] + away[1] * reach]];
    let mid = model.points.iter().map(|p| p[2]).fold(0.0, f64::max) / 2.0;
    if let Some(p) = calib.plane_point(region.centroid_px[0] as f64, region.centroid_px[1] as f64, mid) {
        starts.push([p[0] as f64, p[1] as f64]);
    }
    // Coarse: a grid anchored at the first start, each node at every heading
    // over a half turn (front and back differ only in the cross bar and the
    // grips, the centre is the same either way, and the heading is not
    // reported), keeping its best. First a window about each start, then the
    // poses that fit as well as the best are followed out until none lies on
    // the searched area's edge: their spread is then measured, not cut off.
    let origin = starts[0];
    let node_at = |k: (i32, i32)| [origin[0] + k.0 as f64 * COARSE_STEP_M, origin[1] + k.1 as f64 * COARSE_STEP_M];
    let headings = (180.0 / COARSE_YAW_STEP_DEG).round() as i32;
    let mut eval = |c: [f64; 2]| -> (f64, f64) {
        (0..headings)
            .map(|l| (l as f64 * COARSE_YAW_STEP_DEG).to_radians())
            .map(|yaw| (score(c, yaw), yaw))
            .fold((f64::NEG_INFINITY, 0.0), |a, b| if b.0 > a.0 { b } else { a })
    };
    let mut nodes: std::collections::BTreeMap<(i32, i32), (f64, f64)> = std::collections::BTreeMap::new();
    for s in &starts {
        let k0 = (((s[0] - origin[0]) / COARSE_STEP_M).round() as i32, ((s[1] - origin[1]) / COARSE_STEP_M).round() as i32);
        for i in -COARSE_HALF_STEPS..=COARSE_HALF_STEPS {
            for j in -COARSE_HALF_STEPS..=COARSE_HALF_STEPS {
                let k = (k0.0 + i, k0.1 + j);
                if !nodes.contains_key(&k) {
                    nodes.insert(k, eval(node_at(k)));
                }
            }
        }
    }
    let guard = FIT_GUARD_HALF_DIAGONALS * model.half[0].hypot(model.half[1]);
    let mut guarded = false;
    loop {
        let top = nodes.values().map(|v| v.0).fold(f64::NEG_INFINITY, f64::max);
        let mut todo = std::collections::BTreeSet::new();
        for (k, v) in &nodes {
            if v.0 >= top - FIT_AMBIGUITY_PX {
                for (di, dj) in [(-1, -1), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1)] {
                    let n = (k.0 + di, k.1 + dj);
                    if !nodes.contains_key(&n) {
                        let c = node_at(n);
                        if (c[0] - contact[0]).hypot(c[1] - contact[1]) <= guard {
                            todo.insert(n);
                        } else {
                            guarded = true;
                        }
                    }
                }
            }
        }
        if todo.is_empty() {
            break;
        }
        for k in todo {
            nodes.insert(k, eval(node_at(k)));
        }
    }
    let coarse_best = nodes.values().map(|v| v.0).fold(f64::NEG_INFINITY, f64::max);
    let Some((k, &(_, yaw))) = nodes.iter().find(|(_, v)| v.0 == coarse_best) else { return None };
    let mut best = (node_at(*k), yaw, coarse_best);
    // Then fine: (half window m, step m, half heading window deg, step deg).
    for &(win, step, ywin, ystep) in &FINE_ROUNDS {
        let n = (win / step as f64).round() as i32;
        let m = (ywin / ystep as f64).round() as i32;
        best = fine_round(&mut score, best.0, best.1, n, step, m, ystep).0;
    }
    // How far apart poses lie that explain the marks about as well as the
    // coarse best: the fit's own uncertainty (few cells leave many). Fitting
    // poses stopped by the guard go on past it: at least that far.
    let mut spread = nodes
        .iter()
        .filter(|(_, v)| v.0 >= coarse_best - FIT_AMBIGUITY_PX)
        .map(|(k, _)| {
            let c = node_at(*k);
            (c[0] - best.0[0]).hypot(c[1] - best.0[1])
        })
        .fold(0.0, f64::max);
    if guarded {
        spread = spread.max(guard + (best.0[0] - contact[0]).hypot(best.0[1] - contact[1]));
    }
    best.2.is_finite().then(|| WalkerFit {
        centre: [best.0[0] as f32, best.0[1] as f32],
        yaw: best.1.rem_euclid(std::f64::consts::TAU) as f32,
        score: best.2 as f32,
        spread_m: spread as f32,
    })
}

/// The full search's fine rounds: (half window m, step m, half heading window deg, step deg).
const FINE_ROUNDS: [(f64, f64, f64, f64); 2] = [(0.06, 0.02, 15.0, 5.0), (0.02, 0.005, 5.0, 1.0)];

/// How the pose score finds each marked cell's nearest projected point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Nearest {
    /// Only the points within the cap of the cell, and `NEAR_MARGIN_PX`
    /// more (`Marks`): the fit's search.
    Near,
    /// Every projected point (`fit_exhaustive`).
    Exhaustive,
}

/// The near search's margin beyond the cap, px [D: a quarter of a cell,
/// against rounding: a point within the cap of a cell's centre lies within
/// the cap plus this of it, whatever the floating-point error of the cell
/// look-up].
const NEAR_MARGIN_PX: f64 = 1.0;

/// No marked cell at this place of the look-up (`Marks::slot_at`).
const NO_SLOT: u32 = u32::MAX;

/// A region's marked cells laid out for the near search. Each cell's capped
/// distance is the least of the cap and the cell's distances to the
/// projected points, so a point farther than the cap from the cell leaves it
/// as it is: holding each point only against the cells within the cap of it
/// gives every cell the same least distance, bit for bit, as holding it
/// against all of them (the minimum does not depend on the order it is
/// taken in), and the cells are then summed in the region's order as before.
struct Marks {
    /// The distinct marked cells' centres, px, by slot.
    centres: Vec<(f64, f64)>,
    /// Each of the region's cells' slot, in the region's order (the score
    /// sums in that order; a cell listed twice counts twice, as before).
    order: Vec<u32>,
    /// The marked cells' bounds on the grid, inclusive: columns and rows.
    cols: (usize, usize),
    rows: (usize, usize),
    /// The slot of each grid cell within the bounds (row-major, `width`
    /// columns), or `NO_SLOT`.
    slot_at: Vec<u32>,
    width: usize,
}

impl Marks {
    fn of(region: &Region) -> Self {
        let at = |c: usize| (c % GRID_W, c / GRID_W);
        let (mut cols, mut rows) = ((usize::MAX, 0), (usize::MAX, 0));
        for &c in &region.cells {
            let (x, y) = at(c);
            cols = (cols.0.min(x), cols.1.max(x));
            rows = (rows.0.min(y), rows.1.max(y));
        }
        let width = (cols.1 + 1).saturating_sub(cols.0);
        let mut slot_at = vec![NO_SLOT; width * (rows.1 + 1).saturating_sub(rows.0)];
        let (mut centres, mut order) = (Vec::new(), Vec::with_capacity(region.cells.len()));
        for &c in &region.cells {
            let (x, y) = at(c);
            let k = &mut slot_at[(y - rows.0) * width + (x - cols.0)];
            if *k == NO_SLOT {
                *k = centres.len() as u32;
                centres.push(centre_px(c));
            }
            order.push(*k);
        }
        Marks { centres, order, cols, rows, slot_at, width }
    }

    /// Minus the mean capped distance of the marked cells from the points
    /// `projected` (`nearest` is scratch); minus infinity when the frame had
    /// no point in the image at all (`any` false). The points the screen
    /// left out (`Screen`) lie beyond the reach of every cell, so with none
    /// left every cell counts the cap.
    fn score(&self, projected: &[(f64, f64)], any: bool, nearest: &mut Vec<f64>) -> f64 {
        if !any {
            return f64::NEG_INFINITY;
        }
        let cap2 = FIT_CAP_PX * FIT_CAP_PX;
        nearest.clear();
        nearest.resize(self.centres.len(), cap2);
        let (s, pad, reach, width) = (STRIDE as f64, PAD_TOP as f64, FIT_CAP_PX + NEAR_MARGIN_PX, self.width);
        for &(pu, pv) in projected {
            // The cells whose centre, ((x + 0.5) · STRIDE, (y + 0.5) · STRIDE − PAD_TOP),
            // lies within `reach` of the point on each axis, among the marked cells' bounds.
            let (Some((x0, x1)), Some((y0, y1))) =
                (span((pu - reach) / s - 0.5, (pu + reach) / s - 0.5, self.cols), span((pv + pad - reach) / s - 0.5, (pv + pad + reach) / s - 0.5, self.rows))
            else {
                continue;
            };
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let k = self.slot_at[(y - self.rows.0) * width + (x - self.cols.0)];
                    if k != NO_SLOT {
                        let (u, v) = self.centres[k as usize];
                        let d = &mut nearest[k as usize];
                        *d = d.min((pu - u).powi(2) + (pv - v).powi(2));
                    }
                }
            }
        }
        let total: f64 = self.order.iter().map(|&k| nearest[k as usize].sqrt()).sum();
        -total / self.order.len() as f64
    }
}

/// The screen's margins: half a pixel beyond the near search's reach [D:
/// against the image's rounding, far below a pixel], and an angle the band
/// and the sector are widened by, rad [D: against the rounding of the
/// screen's own arithmetic and of `Calibration::project`'s, far below a
/// pixel at any radius]. Within `SCREEN_BAND_EDGE_RAD` of the axis or of its
/// opposite the cosine is too flat for the band's edge there to be told
/// apart from its rounding, so the band has no edge there; and the widened
/// bounds must lie at least `SCREEN_SECTOR_MIN_PX` from the image centre for
/// a sector [D: nearer, the bounds' directions are left untested].
const SCREEN_MARGIN_PX: f64 = 0.5;
const SCREEN_TURN_RAD: f64 = 1e-6;
const SCREEN_BAND_EDGE_RAD: f64 = 1e-3;
const SCREEN_SECTOR_MIN_PX: f64 = 1.0;

/// Which points of the walker's frame can have their image within the near
/// search's reach of a marked cell, told cheaply from the point's direction
/// from the lens, before the visibility test and the projection
/// (`Calibration::project`, with its square root, division and arc-cosine).
/// The marked cells' bounds, widened by the reach and `SCREEN_MARGIN_PX`, are
/// seen from the image centre as a band of radii, that is of angles off the
/// axis (r = f·θ, so a band of θ's cosine), and, when the centre lies outside
/// them, as a sector of directions across the image (the image point lies
/// from the centre the way the direction points along image right and image
/// down). Both are tested on the direction unnormalised, squared against the
/// band's cosines and by the signs of cross products. A point outside the band
/// or the sector has its image outside the bounds, farther than the reach
/// from every marked cell, so it lowers no cell's distance: the score is the
/// same without it. Every test is widened by `SCREEN_TURN_RAD`, and a test
/// that cannot be decided (a NaN) keeps the point.
struct Screen {
    /// The cosine of a kept point's angle off the axis lies in [`cos_min`, `cos_max`].
    cos_min: f64,
    cos_max: f64,
    /// The sector's two edges, unit vectors across the image, turned outwards:
    /// a kept point lies counter-clockwise of the first and clockwise of the
    /// second (in the image's right, down frame).
    sector: Option<([f64; 2], [f64; 2])>,
}

impl Screen {
    /// The screen of the cells `marks` for the camera `calib`; one that keeps
    /// every point for a region with no cell.
    fn of(marks: &Marks, calib: &Calibration) -> Self {
        let keep_all = Screen { cos_min: f64::NEG_INFINITY, cos_max: f64::INFINITY, sector: None };
        if marks.centres.is_empty() {
            return keep_all;
        }
        let m = FIT_CAP_PX + NEAR_MARGIN_PX + SCREEN_MARGIN_PX;
        let (mut u, mut v) = ((f64::INFINITY, f64::NEG_INFINITY), (f64::INFINITY, f64::NEG_INFINITY));
        for &(cu, cv) in &marks.centres {
            u = (u.0.min(cu), u.1.max(cu));
            v = (v.0.min(cv), v.1.max(cv));
        }
        // The widened bounds about the image centre.
        let (u, v) = ((u.0 - m - calib.cx, u.1 + m - calib.cx), (v.0 - m - calib.cy, v.1 + m - calib.cy));
        let nearest = |(lo, hi): (f64, f64)| if lo > 0.0 { lo } else if hi < 0.0 { -hi } else { 0.0 };
        let (r_lo, r_hi) = (nearest(u).hypot(nearest(v)), u.0.abs().max(u.1.abs()).hypot(v.0.abs().max(v.1.abs())));
        let (t_lo, t_hi) = (r_lo / calib.f_px - SCREEN_TURN_RAD, r_hi / calib.f_px + SCREEN_TURN_RAD);
        let edge = |t: f64| t > SCREEN_BAND_EDGE_RAD && t < std::f64::consts::PI - SCREEN_BAND_EDGE_RAD;
        let cos_max = if edge(t_lo) { t_lo.cos() } else { f64::INFINITY };
        let cos_min = if edge(t_hi) { t_hi.cos() } else { f64::NEG_INFINITY };
        let sector = (r_lo >= SCREEN_SECTOR_MIN_PX).then(|| {
            // The corners' directions about the bounds' centre's: their least and greatest.
            let mid = [(u.0 + u.1) / 2.0, (v.0 + v.1) / 2.0];
            let angle = |k: [f64; 2]| (mid[0] * k[1] - mid[1] * k[0]).atan2(mid[0] * k[0] + mid[1] * k[1]);
            let corners = [[u.0, v.0], [u.0, v.1], [u.1, v.0], [u.1, v.1]];
            let by = |a: &[f64; 2], b: &[f64; 2]| angle(*a).total_cmp(&angle(*b));
            let (first, last) = (corners.into_iter().min_by(by).expect("four corners"), corners.into_iter().max_by(by).expect("four corners"));
            let turn = |k: [f64; 2], a: f64| {
                let (n, (s, c)) = (k[0].hypot(k[1]), a.sin_cos());
                [(k[0] * c - k[1] * s) / n, (k[0] * s + k[1] * c) / n]
            };
            (angle(last) - angle(first) < 3.0).then(|| (turn(first, -SCREEN_TURN_RAD), turn(last, SCREEN_TURN_RAD)))
        });
        Screen { cos_min, cos_max, sector: sector.flatten() }
    }

    /// Is the image of world point `w` through `calib` sure to lie outside the bounds?
    fn leaves_out(&self, calib: &Calibration, w: [f64; 3]) -> bool {
        let p = calib.position;
        let d = [w[0] - p[0], w[1] - p[1], w[2] - p[2]];
        let dot = |e: [f64; 3]| d[0] * e[0] + d[1] * e[1] + d[2] * e[2];
        let (a, x, y, n2) = (dot(calib.axis), dot(calib.right), dot(calib.down), dot(d));
        // Near the axis the image point is the centre (`Calibration::project`), whatever the direction.
        if !(x * x + y * y >= 1e-28 * n2) {
            return false;
        }
        // θ's cosine, a / √n2, above or below `c`, squared.
        let above = |c: f64| if c >= 0.0 { a > 0.0 && a * a > c * c * n2 } else { a >= 0.0 || a * a < c * c * n2 };
        let below = |c: f64| if c <= 0.0 { a < 0.0 && a * a > c * c * n2 } else { a <= 0.0 || a * a < c * c * n2 };
        let cross = |e: [f64; 2], f: [f64; 2]| e[0] * f[1] - e[1] * f[0];
        (self.cos_max.is_finite() && above(self.cos_max))
            || (self.cos_min.is_finite() && below(self.cos_min))
            || self.sector.is_some_and(|(first, last)| cross(first, [x, y]) < 0.0 || cross([x, y], last) < 0.0)
    }
}

/// The whole numbers from `lo` up to `hi` (rounded in) within `bounds`
/// (inclusive), if there is one.
fn span(lo: f64, hi: f64, bounds: (usize, usize)) -> Option<(usize, usize)> {
    let (lo, hi) = (lo.ceil().max(bounds.0 as f64), hi.floor().min(bounds.1 as f64));
    (lo <= hi).then_some((lo as usize, hi as usize))
}

/// Minus the mean capped distance of the cells `marked` from the points
/// `projected`, every cell against every point (`Nearest::Exhaustive`).
fn exhaustive_score(marked: &[(f64, f64)], projected: &[(f64, f64)]) -> f64 {
    if projected.is_empty() {
        return f64::NEG_INFINITY;
    }
    let cap2 = FIT_CAP_PX * FIT_CAP_PX;
    let total: f64 = marked
        .iter()
        .map(|&(u, v)| projected.iter().map(|&(pu, pv)| (pu - u).powi(2) + (pv - v).powi(2)).fold(cap2, f64::min).sqrt())
        .sum();
    -total / marked.len() as f64
}

/// The fit's score of the walker at centre `c`, heading `yaw` (`score`):
/// minus the mean distance from each marked cell's centre to the nearest
/// point of the projected frame, each capped at `FIT_CAP_PX`; one region's,
/// with its scratch.
struct PoseScore<'a> {
    model: &'a WalkerModel,
    calib: &'a Calibration,
    vis: &'a Visibility,
    nearest: Nearest,
    marks: Marks,
    screen: Screen,
    /// The marked cells' centres in the region's order (`Nearest::Exhaustive`).
    marked: Vec<(f64, f64)>,
    projected: Vec<(f64, f64)>,
    least: Vec<f64>,
}

impl<'a> PoseScore<'a> {
    fn new(region: &Region, model: &'a WalkerModel, calib: &'a Calibration, vis: &'a Visibility, nearest: Nearest) -> Self {
        let marked = match nearest {
            Nearest::Near => Vec::new(),
            Nearest::Exhaustive => region.cells.iter().map(|&c| centre_px(c)).collect(),
        };
        let marks = Marks::of(region);
        let screen = Screen::of(&marks, calib);
        PoseScore { model, calib, vis, nearest, marks, screen, marked, projected: Vec::with_capacity(model.points.len()), least: Vec::new() }
    }

    fn score(&mut self, c: [f64; 2], yaw: f64) -> f64 {
        let (s, co) = yaw.sin_cos();
        let (model, vis, calib) = (self.model, self.vis, self.calib);
        let frame = model.points.iter().map(|p| [c[0] + co * p[0] - s * p[1], c[1] + s * p[0] + co * p[1], p[2]]);
        self.projected.clear();
        match self.nearest {
            Nearest::Near => {
                // Each point the camera sees and the screen keeps: its image. And whether
                // any point the camera sees has an image at all: a point the screen
                // leaves out is asked only until one has.
                let mut any = false;
                for w in frame {
                    if self.screen.leaves_out(calib, w) {
                        any = any || (vis.sees(w) && calib.project(w).is_some());
                    } else if let Some(px) = vis.sees(w).then(|| calib.project(w)).flatten() {
                        any = true;
                        self.projected.push(px);
                    }
                }
                self.marks.score(&self.projected, any, &mut self.least)
            }
            Nearest::Exhaustive => {
                self.projected.extend(frame.filter(|w| vis.sees(*w)).filter_map(|w| calib.project(w)));
                exhaustive_score(&self.marked, &self.projected)
            }
        }
    }
}

/// One fine round about (`c0`, `y0`): every centre ±`n` steps of `step` m on
/// each axis at every heading ±`m` steps of `ystep` deg, keeping the first
/// best. Also whether the best lies on the window's edge (a centre at ±`n`
/// steps on either axis, or a heading at ±`m` steps), so that the optimum
/// may lie beyond it.
fn fine_round(score: &mut impl FnMut([f64; 2], f64) -> f64, c0: [f64; 2], y0: f64, n: i32, step: f64, m: i32, ystep: f64) -> (([f64; 2], f64, f64), bool) {
    let mut round_best = (c0, y0, f64::NEG_INFINITY);
    let mut at = (0, 0, 0);
    for i in -n..=n {
        for j in -n..=n {
            for l in -m..=m {
                let c = [c0[0] + i as f64 * step, c0[1] + j as f64 * step];
                let yaw = y0 + (l as f64 * ystep).to_radians();
                let sc = score(c, yaw);
                if sc > round_best.2 {
                    round_best = (c, yaw, sc);
                    at = (i, j, l);
                }
            }
        }
    }
    (round_best, at.0.abs() == n || at.1.abs() == n || at.2.abs() == m)
}

/// Where the full search's coarse grid is anchored for `region`: half the
/// walker's depth beyond its ground contact, away from the camera (`fit`'s
/// first start).
pub fn search_start(region: &Region, calib: &Calibration, model: &WalkerModel) -> Option<[f64; 2]> {
    let (contact, away) = ground_contact(region, calib)?;
    let reach = 0.5 * (model.half[0].min(model.half[1]) + model.half[0].hypot(model.half[1]));
    Some([contact[0] + away[0] * reach, contact[1] + away[1] * reach])
}

// The warm start, as pre-registered in
// docs/results/perception_walker_warmstart_preregistration.md §2 (581c42b0).

/// A warm start needs the last fit at most this old, s [D: 5 frames at 5 Hz].
pub const WARM_MAX_AGE_S: f32 = 1.0;
/// ... and the region's search start within this of the last fit's start, m [D: two coarse steps].
pub const WARM_START_M: f64 = 0.10;
/// ... and fewer than this many frames since the last full search [D: 5 s at 5 Hz].
pub const WARM_FULL_EVERY_FRAMES: f32 = 25.0;
/// The warm search's first round: half window, m [D: the 0.10 m bound plus
/// 0.05 m], at the full search's first fine step; half heading window, deg [D].
pub const WARM_HALF_WINDOW_M: f64 = 0.15;
pub const WARM_HALF_YAW_DEG: f64 = 30.0;

/// The walker track's last fit, which the perceiver keeps for the warm start.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub struct LastFit {
    /// The fit's centre and heading (the search's own, not wrapped), and its score.
    pub centre: [f64; 2],
    pub yaw: f64,
    pub score: f64,
    /// The frame's time, s.
    pub t: f32,
    /// The region's search start (`search_start`).
    pub start: [f64; 2],
    /// The last full search's time, centre and spread: a warm fit's spread
    /// is that spread plus how far the centre has moved since.
    pub full_t: f32,
    pub full_centre: [f64; 2],
    pub full_spread_m: f64,
}

/// Which way a fit went: the warm search, or the full search and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "sim-checkpoint", derive(serde::Serialize, serde::Deserialize))]
pub enum FitPath {
    Warm,
    /// No last fit for the track (or the region is not the track's).
    FullNoLast,
    /// The last fit is older than `WARM_MAX_AGE_S`.
    FullStale,
    /// The region's start moved more than `WARM_START_M` from the last fit's.
    FullMoved,
    /// `WARM_FULL_EVERY_FRAMES` or more frames since the last full search.
    FullDue,
    /// The warm search's first round ended on its window's edge.
    FullEdge,
    /// The warm best scored more than `FIT_AMBIGUITY_PX` below the last fit.
    FullScore,
}

impl FitPath {
    pub const ALL: [FitPath; 7] = [
        FitPath::Warm,
        FitPath::FullNoLast,
        FitPath::FullStale,
        FitPath::FullMoved,
        FitPath::FullDue,
        FitPath::FullEdge,
        FitPath::FullScore,
    ];
}

/// The walker's pose for `region` at time `t`, by the warm start when its
/// conditions hold against `last` (frames counted at `rate_hz`), else by the
/// full search (`fit`), with the record to keep for the next frame and the
/// path taken. With `last` None this is `fit` exactly.
pub fn fit_with(
    region: &Region,
    calib: &Calibration,
    model: &WalkerModel,
    vis: &Visibility,
    t: f32,
    rate_hz: f32,
    last: Option<&LastFit>,
) -> Option<(WalkerFit, LastFit, FitPath)> {
    let start = search_start(region, calib, model)?;
    let warm = match last {
        None => Err(FitPath::FullNoLast),
        Some(l) if t - l.t > WARM_MAX_AGE_S => Err(FitPath::FullStale),
        Some(l) if (start[0] - l.start[0]).hypot(start[1] - l.start[1]) > WARM_START_M => Err(FitPath::FullMoved),
        Some(l) if (t - l.full_t) * rate_hz >= WARM_FULL_EVERY_FRAMES - 1e-3 => Err(FitPath::FullDue),
        Some(l) => Ok(l),
    };
    let path = match warm {
        Ok(l) => {
            let mut pose = PoseScore::new(region, model, calib, vis, Nearest::Near);
            let mut score = |c: [f64; 2], yaw: f64| pose.score(c, yaw);
            let first_step = FINE_ROUNDS[0].1;
            let n = (WARM_HALF_WINDOW_M / first_step).ceil() as i32;
            let m = (WARM_HALF_YAW_DEG / FINE_ROUNDS[0].3).round() as i32;
            let (first, edge) = fine_round(&mut score, l.centre, l.yaw, n, first_step, m, FINE_ROUNDS[0].3);
            let (win, step, ywin, ystep) = FINE_ROUNDS[1];
            let best = fine_round(&mut score, first.0, first.1, (win / step).round() as i32, step, (ywin / ystep).round() as i32, ystep).0;
            if edge {
                FitPath::FullEdge
            } else if !best.2.is_finite() || best.2 < l.score - FIT_AMBIGUITY_PX {
                FitPath::FullScore
            } else {
                let spread = l.full_spread_m + (best.0[0] - l.full_centre[0]).hypot(best.0[1] - l.full_centre[1]);
                let f = WalkerFit {
                    centre: [best.0[0] as f32, best.0[1] as f32],
                    yaw: best.1.rem_euclid(std::f64::consts::TAU) as f32,
                    score: best.2 as f32,
                    spread_m: spread as f32,
                };
                let keep = LastFit { centre: best.0, yaw: best.1, score: best.2, t, start, ..*l };
                return Some((f, keep, FitPath::Warm));
            }
        }
        Err(p) => p,
    };
    let f = fit(region, calib, model, vis)?;
    let centre = [f.centre[0] as f64, f.centre[1] as f64];
    let keep = LastFit {
        centre,
        yaw: f.yaw as f64,
        score: f.score as f64,
        t,
        start,
        full_t: t,
        full_centre: centre,
        full_spread_m: f.spread_m as f64,
    };
    Some((f, keep, path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{CAMERA_H, CAMERA_W, GRID_H};

    /// The room node's camera as installed (vigil-hw `room::INSTALL`, 102° across).
    fn camera() -> Calibration {
        let i = vigil_hw::room::INSTALL;
        Calibration::from_hfov(CAMERA_W as u32, CAMERA_H as u32, 102.0, i.camera_mount, i.camera_axis)
    }

    /// The cells the points of `model` that `keep` selects cover with the walker at `pose`.
    fn cells_of(model: &WalkerModel, pose: ([f64; 2], f64), keep: impl Fn(&[f64; 3]) -> bool) -> Vec<usize> {
        let calib = camera();
        let (s, c) = pose.1.sin_cos();
        let mut cells: Vec<usize> = model
            .points
            .iter()
            .filter(|p| keep(p))
            .filter_map(|p| calib.project([pose.0[0] + c * p[0] - s * p[1], pose.0[1] + s * p[0] + c * p[1], p[2]]))
            .filter_map(|(u, v)| {
                let (x, y) = (u / STRIDE as f64, (v + PAD_TOP as f64) / STRIDE as f64);
                (x >= 0.0 && y >= 0.0 && (x as usize) < GRID_W && (y as usize) < GRID_H).then(|| y as usize * GRID_W + x as usize)
            })
            .collect();
        cells.sort_unstable();
        cells.dedup();
        cells
    }

    /// What the network marked of apt-1's parked walker on the wing-r19c
    /// night: its two front legs and the south low rail, nothing of the rest.
    fn partial(model: &WalkerModel) -> impl Fn(&[f64; 3]) -> bool + '_ {
        let w = vigil_hw::walkers::WALKER;
        move |p: &[f64; 3]| {
            let front_leg = p[0] > w.leg_x() - 1e-6 && p[1].abs() > w.leg_y() - 1e-6;
            let low_rail = (p[2] - w.low_rail_m).abs() < 1e-6 && p[1] < 0.0;
            let _ = model;
            front_leg || low_rail
        }
    }

    /// The network's marks cover a third of the frame: the real frame
    /// passing by every marked cell puts the centre within 3 cm, where the
    /// region's centroid on a 0.45 m plane was 0.36 m off.
    #[test]
    fn the_walker_is_found_from_the_part_the_network_marked() {
        let model = WalkerModel::of(&vigil_hw::walkers::WALKER);
        let truth = ([2.85, 1.15], 0.0);
        let region = Region::new(cells_of(&model, truth, partial(&model)));
        let f = fit(&region, &camera(), &model, &Visibility::new(&camera(), &[], 0.9)).expect("a fit");
        let e = (f.centre[0] as f64 - truth.0[0]).hypot(f.centre[1] as f64 - truth.0[1]);
        assert!(e < 0.03, "{f:?}: {e:.3} m off");
        // The same walker turned 30°, and moved nearer the camera.
        let turned = ([3.4, 0.9], 30f64.to_radians());
        let region = Region::new(cells_of(&model, turned, partial(&model)));
        let f = fit(&region, &camera(), &model, &Visibility::new(&camera(), &[], 0.9)).expect("a fit");
        let e = (f.centre[0] as f64 - turned.0[0]).hypot(f.centre[1] as f64 - turned.0[1]);
        assert!(e < 0.03, "{f:?}: {e:.3} m off");
    }

    /// apt-1's armchair (0.8 m square, centre 2.2, 0.55) stands with its
    /// corner a few centimetres from the parked walker. If the network takes
    /// that corner's edge for walker too, joined into the walker's cells,
    /// the capped distance keeps the frame on the walker: within 5 cm.
    #[test]
    fn an_armchair_corner_taken_for_walker_does_not_move_it() {
        let model = WalkerModel::of(&vigil_hw::walkers::WALKER);
        let truth = ([2.85, 1.15], 0.0);
        let mut cells = cells_of(&model, truth, partial(&model));
        let edge = WalkerModel { points: (0..=19).map(|i| [0.0, 0.0, i as f64 * 0.05]).collect(), half: [0.0, 0.0] };
        cells.extend(cells_of(&edge, ([2.6, 0.95], 0.0), |_| true));
        cells.sort_unstable();
        cells.dedup();
        let f = fit(&Region::new(cells), &camera(), &model, &Visibility::new(&camera(), &[], 0.9)).expect("a fit");
        let e = (f.centre[0] as f64 - truth.0[0]).hypot(f.centre[1] as f64 - truth.0[1]);
        assert!(e < 0.05, "{f:?}: {e:.3} m off");
    }

    /// A piece of fixed furniture between the camera and the walker hides its
    /// lower near side; the network marks only what is left. Scoring only the
    /// points the camera sees (`Visibility`) finds the walker within 3 cm.
    #[test]
    fn furniture_in_front_hides_part_and_the_fit_scores_the_rest() {
        let model = WalkerModel::of(&vigil_hw::walkers::WALKER);
        let truth = ([2.85, 1.15], 0.0);
        let boxes = [Occluder { centre: [3.35, 0.8], size: [0.5, 0.5, 0.6], yaw: 0.0 }];
        let vis = Visibility::new(&camera(), &boxes, vigil_hw::walkers::WALKER.h_m);
        let at = |p: &[f64; 3]| [truth.0[0] + p[0], truth.0[1] + p[1], p[2]];
        let hidden = model.points.iter().filter(|p| !vis.sees(at(p))).count();
        assert!(hidden * 10 >= model.points.len(), "the box hides only {hidden} of {} points", model.points.len());
        let region = Region::new(cells_of(&model, truth, |p| vis.sees(at(p))));
        let f = fit(&region, &camera(), &model, &vis).expect("a fit");
        let e = (f.centre[0] as f64 - truth.0[0]).hypot(f.centre[1] as f64 - truth.0[1]);
        assert!(e < 0.03, "{f:?}: {e:.3} m off");
    }

    /// One walker the network marked: where it stands and its heading (deg),
    /// how it was seen, its cells (at least 3), and whether it stands behind
    /// the furniture of `room_cases`.
    struct Case {
        at: [f64; 2],
        deg: f64,
        name: &'static str,
        cells: Vec<usize>,
        behind: bool,
    }

    /// Walkers across the room, turned, seen whole, as the network marked
    /// apt-1's (`partial`), down to one front leg, and behind furniture; with
    /// the camera's visibility in the open and behind that furniture.
    fn room_cases(model: &WalkerModel) -> (Vec<Case>, Visibility, Visibility) {
        let w = vigil_hw::walkers::WALKER;
        let calib = camera();
        let boxes = [Occluder { centre: [3.35, 0.8], size: [0.5, 0.5, 0.6], yaw: 0.0 }];
        let open = Visibility::new(&calib, &[], w.h_m);
        let behind = Visibility::new(&calib, &boxes, w.h_m);
        let mut cases = Vec::new();
        for at in [[2.85, 1.15], [3.4, 0.9], [1.85, 1.9], [2.3, 2.4], [1.4, 1.0], [3.6, 2.1]] {
            for deg in [0.0f64, 30.0, 90.0, 135.0] {
                let pose = (at, deg.to_radians());
                let (s, c) = pose.1.sin_cos();
                let world = |p: &[f64; 3]| [at[0] + c * p[0] - s * p[1], at[1] + s * p[0] + c * p[1], p[2]];
                let one_leg = |p: &[f64; 3]| p[0] > w.leg_x() - 1e-6 && p[1] > w.leg_y() - 1e-6;
                for (name, cells, is_behind) in [
                    ("whole", cells_of(model, pose, |p| open.sees(world(p))), false),
                    ("partial", cells_of(model, pose, partial(model)), false),
                    ("one leg", cells_of(model, pose, one_leg), false),
                    ("behind", cells_of(model, pose, |p| behind.sees(world(p))), true),
                ] {
                    if cells.len() >= 3 {
                        cases.push(Case { at, deg, name, cells, behind: is_behind });
                    }
                }
            }
        }
        (cases, open, behind)
    }

    /// The fit's bound never under-states its error: walkers across the
    /// room, turned, seen whole, as the network marked apt-1's (`partial`),
    /// down to one front leg, and behind furniture (`room_cases`).
    #[test]
    fn the_fit_bound_never_under_states_the_error() {
        let model = WalkerModel::of(&vigil_hw::walkers::WALKER);
        let calib = camera();
        let (cases, open, behind) = room_cases(&model);
        let mut rows = Vec::new();
        for Case { at, deg, name, cells, behind: is_behind } in cases {
            let n = cells.len();
            let Some(f) = fit(&Region::new(cells), &calib, &model, if is_behind { &behind } else { &open }) else { continue };
            let e = (f.centre[0] as f64 - at[0]).hypot(f.centre[1] as f64 - at[1]);
            rows.push((at, deg, name, n, e, f.bound_m() as f64, f.spread_m as f64));
        }
        assert!(rows.len() >= 60, "only {} fits", rows.len());
        let under: Vec<_> = rows.iter().filter(|r| r.4 > r.5).collect();
        let table: String = rows.iter().map(|r| format!("{:?} {:>4}° {:<8} {:>3} cells: error {:.3} spread {:.3} bound {:.3}\n", r.0, r.1, r.2, r.3, r.4, r.6, r.5)).collect();
        println!("{table}");
        assert!(under.is_empty(), "{} of {} fits under-state:\n{table}", under.len(), rows.len());
    }

    /// A fit's every field as bits: equal means the same output, bit for bit.
    fn bits(f: Option<WalkerFit>) -> Option<[u32; 5]> {
        f.map(|f| [f.centre[0].to_bits(), f.centre[1].to_bits(), f.yaw.to_bits(), f.score.to_bits(), f.spread_m.to_bits()])
    }

    /// The near search scores every pose as the exhaustive one does, bit for
    /// bit (`Marks`): every region of `room_cases`, then a region of cells
    /// strewn over the image with one listed twice and one below the grid's
    /// last row, each scored at poses about its walker and far from it,
    /// turned, and with every point of the frame hidden (no point: minus
    /// infinity).
    #[test]
    fn the_near_score_is_the_exhaustive_score_bit_for_bit() {
        let model = WalkerModel::of(&vigil_hw::walkers::WALKER);
        let calib = camera();
        let (cases, open, behind) = room_cases(&model);
        let wall = [Occluder { centre: [2.5, 1.5], size: [8.0, 8.0, 2.0], yaw: 0.0 }];
        let hidden = Visibility::new(&calib, &wall, vigil_hw::walkers::WALKER.h_m);
        let mut strewn: Vec<usize> = (0..40).map(|k| (k * 997 + 13) % (GRID_W * GRID_H)).collect();
        strewn.push(strewn[7]);
        strewn.push(GRID_W * GRID_H + 5);
        let mut regions: Vec<(Vec<usize>, [f64; 2], &Visibility)> =
            cases.into_iter().map(|c| (c.cells, c.at, if c.behind { &behind } else { &open })).collect();
        regions.push((strewn.clone(), [2.5, 1.5], &open));
        regions.push((strewn, [2.5, 1.5], &hidden));
        // About the walker, and far from it (where the screen leaves every point out).
        let mut offsets: Vec<[f64; 2]> = (-3..=3).flat_map(|i| (-3..=3).map(move |j| [0.13 * i as f64, 0.11 * j as f64])).collect();
        offsets.extend([[1.6, 0.0], [-1.6, 0.0], [0.0, 1.4], [0.0, -1.4]]);
        let (mut poses, mut finite, mut empty, mut capped) = (0, 0, 0, 0);
        for (cells, at, vis) in &regions {
            let region = Region::new(cells.clone());
            let mut near = PoseScore::new(&region, &model, &calib, vis, Nearest::Near);
            let mut all = PoseScore::new(&region, &model, &calib, vis, Nearest::Exhaustive);
            for o in &offsets {
                for deg in [0.0f64, 40.0, 95.0, 160.0] {
                    let c = [at[0] + o[0], at[1] + o[1]];
                    let (a, b) = (near.score(c, deg.to_radians()), all.score(c, deg.to_radians()));
                    assert_eq!(a.to_bits(), b.to_bits(), "{cells:?} at {c:?}, {deg}°: near {a}, exhaustive {b}");
                    poses += 1;
                    finite += a.is_finite() as usize;
                    empty += (a == f64::NEG_INFINITY) as usize;
                    capped += (a == -FIT_CAP_PX) as usize;
                }
            }
        }
        assert!(
            regions.len() >= 62 && finite >= 10_000 && empty >= offsets.len() * 4 && capped >= 100,
            "{} regions, {poses} poses, {finite} scored, {empty} with no point, {capped} with every cell at the cap",
            regions.len()
        );
    }

    /// The screen leaves out only points whose image lies beyond the near
    /// search's reach of every marked cell, over points across the room from
    /// the floor to above the walker's height, for every region of
    /// `room_cases`; and it does leave many out, by the band and by the sector.
    #[test]
    fn the_screen_leaves_out_only_points_beyond_the_reach_of_every_cell() {
        let model = WalkerModel::of(&vigil_hw::walkers::WALKER);
        let calib = camera();
        let (cases, _, _) = room_cases(&model);
        let reach = FIT_CAP_PX + NEAR_MARGIN_PX;
        let (mut out, mut kept, mut sectors) = (0usize, 0usize, 0usize);
        for c in &cases {
            let marks = Marks::of(&Region::new(c.cells.clone()));
            let screen = Screen::of(&marks, &calib);
            sectors += screen.sector.is_some() as usize;
            for i in 0..60 {
                for j in 0..45 {
                    for k in 0..5 {
                        let w = [0.1 * i as f64 - 0.5, 0.1 * j as f64 - 0.5, 0.25 * k as f64];
                        if !screen.leaves_out(&calib, w) {
                            kept += 1;
                            continue;
                        }
                        out += 1;
                        if let Some((u, v)) = calib.project(w) {
                            let near = marks.centres.iter().map(|&(cu, cv)| (u - cu).abs().max((v - cv).abs())).fold(f64::INFINITY, f64::min);
                            assert!(near > reach, "{:?} {}° {}: {w:?} left out at ({u}, {v}), {near} px from a cell", c.at, c.deg, c.name);
                        }
                    }
                }
            }
        }
        assert!(sectors * 2 >= cases.len() && out > kept, "{} regions, {sectors} with a sector: {out} points left out, {kept} kept", cases.len());
    }

    /// The fit itself is therefore the same as with the exhaustive search
    /// (`fit_exhaustive`), field for field, bit for bit, over a spread of
    /// `room_cases`.
    #[test]
    fn the_fit_is_the_exhaustive_fit_bit_for_bit() {
        let model = WalkerModel::of(&vigil_hw::walkers::WALKER);
        let calib = camera();
        let (cases, open, behind) = room_cases(&model);
        let mut n = 0;
        for c in cases.iter().step_by(5) {
            let (region, vis) = (Region::new(c.cells.clone()), if c.behind { &behind } else { &open });
            let (a, b) = (fit(&region, &calib, &model, vis), fit_exhaustive(&region, &calib, &model, vis));
            assert_eq!(bits(a), bits(b), "{:?} {}° {}: {a:?} against {b:?}", c.at, c.deg, c.name);
            n += a.is_some() as usize;
        }
        assert!(n >= 12, "only {n} fits");
    }

    /// The fragment bound never under-states the centroid's error: a walker
    /// at 6 places and 4 headings, seen only as one part (each leg's foot,
    /// each leg whole, each top rail, each grip, the cross bar), or whole.
    /// Each part's cells, their region's centroid on `WALKER_Z_M` (the
    /// centroid estimate), and the bound from the region's box: the error
    /// is within it every time. A part alone is off by up to 0.6 m and more.
    #[test]
    fn the_fragment_bound_never_under_states_the_centroids_error() {
        let model = WalkerModel::of(&vigil_hw::walkers::WALKER);
        let w = vigil_hw::walkers::WALKER;
        let calib = camera();
        let top = w.h_m + w.grip_r_m;
        let (lx, ly) = (w.leg_x(), w.leg_y());
        type Part = Box<dyn Fn(&[f64; 3]) -> bool>;
        let mut parts: Vec<(String, Part)> = Vec::new();
        for sx in [-1.0, 1.0] {
            for sy in [-1.0, 1.0] {
                let leg = move |p: &[f64; 3]| (p[0] - sx * lx).abs() < 1e-6 && (p[1] - sy * ly).abs() < 1e-6;
                parts.push((format!("foot {sx:+} {sy:+}"), Box::new(move |p| leg(p) && p[2] <= 0.2)));
                parts.push((format!("leg {sx:+} {sy:+}"), Box::new(leg)));
            }
        }
        for sy in [-1.0, 1.0] {
            let rail_z = w.h_m - w.rail_drop_m;
            parts.push((format!("top rail {sy:+}"), Box::new(move |p| (p[1] - sy * ly).abs() < 1e-6 && (p[2] - rail_z).abs() < 1e-6)));
            parts.push((format!("grip {sy:+}"), Box::new(move |p| (p[1] - sy * ly).abs() < 1e-6 && (p[2] - w.h_m).abs() < 1e-6)));
        }
        parts.push(("cross bar".into(), Box::new(move |p| (p[2] - w.cross_bar_m).abs() < 1e-6 && (p[0] - lx).abs() < 1e-6)));
        parts.push(("whole".into(), Box::new(|_| true)));
        let (mut rows, mut worst) = (0, 0.0f64);
        for at in [[2.95, 1.15], [3.4, 0.9], [1.85, 1.9], [1.3, 1.95], [1.3, 1.55], [3.6, 2.1]] {
            for deg in [0.0f64, -5.2, 90.0, 135.0] {
                for (name, keep) in &parts {
                    let cells = cells_of(&model, (at, deg.to_radians()), keep);
                    if cells.is_empty() {
                        continue;
                    }
                    let r = Region::new(cells);
                    let est = calib.plane_point(r.centroid_px[0] as f64, r.centroid_px[1] as f64, crate::WALKER_Z_M).expect("on the plane");
                    let e = (est[0] as f64 - at[0]).hypot(est[1] as f64 - at[1]);
                    let b = fragment_bound_m(&calib, r.bbox_px, est, top, model.reach_m()).expect("a bound") as f64;
                    assert!(e <= b, "{at:?} {deg}° {name}: error {e:.3} m, bound {b:.3} m");
                    rows += 1;
                    worst = worst.max(e);
                }
            }
        }
        assert!(rows >= 300, "only {rows} parts in view");
        assert!(worst > 0.6, "no part alone was off by more than {worst:.3} m: the test would not catch a bound that ignores the height");
    }

    /// The four fits that once stated less than their error: one front leg
    /// seen, the walker turned 135°. Every pose that puts a tube over the
    /// leg fits about as well, a set wider than the search window; the
    /// search follows them out, so the bound covers the error.
    #[test]
    fn one_leg_at_135_degrees_states_its_whole_ambiguity() {
        let model = WalkerModel::of(&vigil_hw::walkers::WALKER);
        let w = vigil_hw::walkers::WALKER;
        let calib = camera();
        let open = Visibility::new(&calib, &[], w.h_m);
        // Before the poses were followed out: error against bound, m.
        for (at, was) in [([2.85, 1.15], (0.513, 0.491)), ([1.85, 1.9], (0.714, 0.687)), ([2.3, 2.4], (0.661, 0.620)), ([1.4, 1.0], (0.690, 0.671))] {
            let pose = (at, 135f64.to_radians());
            let cells = cells_of(&model, pose, |p: &[f64; 3]| p[0] > w.leg_x() - 1e-6 && p[1] > w.leg_y() - 1e-6);
            let f = fit(&Region::new(cells), &calib, &model, &open).expect("a fit");
            let e = (f.centre[0] as f64 - at[0]).hypot(f.centre[1] as f64 - at[1]);
            assert!(e <= f.bound_m() as f64, "{at:?}: error {e:.3} m, bound {:.3} m (was {was:?})", f.bound_m());
        }
    }

    fn aid(at: [f32; 2], bound_m: f32) -> vigil_contract::PerceivedObject {
        vigil_contract::PerceivedObject { bbox_px: [0.0; 4], area_px: 16, position: Some(at), position_error_m: Some(bound_m) }
    }

    /// The perceiver's own rule (`Perceiver::track_walker`).
    fn rule() -> HoldRule {
        HoldRule { robot_m: crate::robot_hides_aid_m(), person_m: crate::WITH_AID_M, sure_m: crate::WALKER_HOLD_BOUND_M }
    }

    /// A confident fit, then frames with only a few cells (a wide bound):
    /// with nothing near, the confident place stands, for the frame's region.
    #[test]
    fn a_confident_place_stands_while_nothing_is_near() {
        let mut h = Hold::default();
        assert_eq!(h.update(Some(aid([2.85, 1.15], 0.03)), None, &[], rule()).and_then(|o| o.position), Some([2.85, 1.15]));
        let out = h.update(Some(aid([2.6, 1.5], 0.5)), Some([0.45, 1.7]), &[[1.3, 2.4]], rule()).expect("an aid");
        assert_eq!((out.position, out.position_error_m), (Some([2.85, 1.15]), Some(0.03)));
        // No region at all this frame: still the held place.
        assert_eq!(h.update(None, None, &[], rule()).and_then(|o| o.position), Some([2.85, 1.15]));
    }

    /// The robot's bumper reaches the walker's front face while the network
    /// sees only a few cells of the walker: within `robot_hides_aid_m()` of the
    /// held place the robot could be touching it, so the hold is released and
    /// the aid is reported where this frame puts it, with its own bound.
    #[test]
    fn a_walker_the_robot_touches_is_not_held() {
        let mut h = Hold::default();
        h.update(Some(aid([2.85, 1.15], 0.03)), None, &[], rule());
        let out = h.update(Some(aid([2.4, 1.4], 0.5)), Some([3.42, 1.15]), &[], rule()).expect("an aid");
        assert_eq!((out.position, out.position_error_m), (Some([2.4, 1.4]), Some(0.5)));
        // Released for good: the robot gone again, the frame's estimate still stands.
        let out = h.update(Some(aid([2.0, 1.7], 0.5)), None, &[], rule()).expect("an aid");
        assert_eq!(out.position, Some([2.0, 1.7]));
    }

    /// The robot passing just beyond `robot_hides_aid_m()` of the held place
    /// cannot be touching the walker, even with the held place 0.15 m off:
    /// the hold stands for a less sure frame.
    #[test]
    fn a_walker_the_robot_passes_clear_of_stays_held() {
        let mut h = Hold::default();
        h.update(Some(aid([2.85, 1.15], 0.03)), None, &[], rule());
        let clear = [2.85 + crate::robot_hides_aid_m() + 0.01, 1.15];
        let out = h.update(Some(aid([2.7, 1.3], 0.5)), Some(clear), &[], rule()).expect("an aid");
        assert_eq!((out.position, out.position_error_m), (Some([2.85, 1.15]), Some(0.03)));
    }

    /// Someone the camera did not see near it moved the walker: this frame's
    /// estimate, unsure as it is, cannot be at the held place even within
    /// both bounds, so the hold gives way to it. One that could be there
    /// (within the bounds) leaves the hold standing.
    #[test]
    fn a_walker_seen_elsewhere_is_not_held() {
        let mut h = Hold::default();
        h.update(Some(aid([2.85, 1.15], 0.113)), None, &[], rule());
        let near = h.update(Some(aid([3.1, 1.6], 0.5)), None, &[], rule()).expect("an aid");
        assert_eq!(near.position, Some([2.85, 1.15]), "within 0.613 m of the held place: held");
        let out = h.update(Some(aid([3.24, 2.42], 0.5)), None, &[], rule()).expect("an aid");
        assert_eq!((out.position, out.position_error_m), (Some([3.24, 2.42]), Some(0.5)));
    }

    /// The resident takes the walker and walks off with it: a person within
    /// reach of the held place releases it, and the aid goes with them.
    #[test]
    fn a_walker_the_resident_walks_off_with_is_not_held() {
        let mut h = Hold::default();
        h.update(Some(aid([1.85, 1.9], 0.03)), None, &[], rule());
        let out = h.update(Some(aid([2.3, 1.6], 0.5)), None, &[[1.5, 1.95]], rule()).expect("an aid");
        assert_eq!(out.position, Some([2.3, 1.6]));
        assert_eq!(h.update(None, None, &[], rule()), None, "nothing held after release");
    }

    /// A resident sitting up on the bed edge 0.4 m from the walker held at its
    /// bedside place (`update_seated`): the place stands, its bound grown by
    /// the slide speed for each second since it was seen (0.03 m + 0.2 m/s ×
    /// 1.0 s), against a fragment's wide bound; a sure frame resets it; the
    /// same resident standing releases it, as anyone does with the rule off.
    #[test]
    fn a_seated_person_near_the_held_walker_grows_its_bound_instead_of_releasing_it() {
        let mut h = Hold::default();
        let seat = [[1.55, 2.15]];
        h.update_seated(Some(aid([1.85, 1.9], 0.03)), None, &[], &seat, rule(), 10.0, 0.2);
        let out = h.update_seated(Some(aid([2.3, 1.7], 0.7)), None, &[], &seat, rule(), 11.0, 0.2).expect("an aid");
        assert_eq!(out.position, Some([1.85, 1.9]));
        assert!((out.position_error_m.unwrap() - (0.03 + 0.2)).abs() < 1e-6, "{out:?}");
        let out = h.update_seated(None, None, &[], &seat, rule(), 11.5, 0.2).expect("still held");
        assert!((out.position_error_m.unwrap() - (0.03 + 0.2 * 1.5)).abs() < 1e-6, "{out:?}");
        let out = h.update_seated(Some(aid([1.86, 1.9], 0.04)), None, &[], &seat, rule(), 12.0, 0.2).expect("a sure frame");
        assert_eq!(out.position_error_m, Some(0.04));
        let out = h.update_seated(Some(aid([2.3, 1.7], 0.7)), None, &seat, &[], rule(), 12.2, 0.2).expect("an aid");
        assert_eq!(out.position, Some([2.3, 1.7]), "standing, the resident releases it");
        let mut off = Hold::default();
        off.update_seated(Some(aid([1.85, 1.9], 0.03)), None, &[], &seat, rule(), 10.0, -1.0);
        let out = off.update_seated(Some(aid([2.3, 1.7], 0.7)), None, &[], &seat, rule(), 11.0, -1.0).expect("an aid");
        assert_eq!(out.position, Some([2.3, 1.7]), "off: a seated person releases it too");
    }

    /// The network split one walker into pieces (one per leg here) and saw a
    /// small blob 1.5 m away: the pieces are joined into one walker, largest
    /// first, and the blob stays apart.
    #[test]
    fn pieces_of_one_walker_are_joined() {
        let model = WalkerModel::of(&vigil_hw::walkers::WALKER);
        let w = vigil_hw::walkers::WALKER;
        let truth = ([2.85, 1.15], 0.0);
        let leg = |sy: f64| cells_of(&model, truth, move |p: &[f64; 3]| p[0] > w.leg_x() - 1e-6 && (p[1] * sy) > w.leg_y() - 1e-6);
        let blob = cells_of(&model, ([1.35, 1.15], 0.0), |p: &[f64; 3]| p[0] > w.leg_x() - 1e-6 && p[1] > w.leg_y() - 1e-6 && p[2] < 0.2);
        let regions = [Region::new(leg(1.0)), Region::new(leg(-1.0)), Region::new(blob.clone())];
        let joined = join(&regions, &camera(), &model);
        assert_eq!(joined.len(), 2, "{:?}", joined.iter().map(|r| r.cells.len()).collect::<Vec<_>>());
        assert_eq!(joined[0].cells.len(), regions[0].cells.len() + regions[1].cells.len());
        assert_eq!(joined[1].cells.len(), blob.len());
    }

    /// The walker split into its parts, each its own region (each leg, each
    /// top rail, each low rail, each grip, the cross bar; a cell two parts
    /// share goes to the first), as the network splits it: `join_pieces`
    /// gives one region, all its cells, at every place the product puts the
    /// walker (parking, the bedside place, in front of the bed, the standing
    /// point, two elsewhere) and every heading the product meets there and a
    /// turned one. `join` alone leaves some of these apart.
    #[test]
    fn one_walker_in_parts_joins_into_one_region_at_every_product_pose() {
        let model = WalkerModel::of(&vigil_hw::walkers::WALKER);
        let w = vigil_hw::walkers::WALKER;
        let (calib, vis) = (camera(), Visibility::new(&camera(), &[], w.h_m));
        let (lx, ly, rail_z) = (w.leg_x(), w.leg_y(), w.h_m - w.rail_drop_m);
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        type Part = Box<dyn Fn(&[f64; 3]) -> bool>;
        let mut parts: Vec<Part> = Vec::new();
        for sx in [-1.0, 1.0] {
            for sy in [-1.0, 1.0] {
                parts.push(Box::new(move |p: &[f64; 3]| near(p[0], sx * lx) && near(p[1], sy * ly) && p[2] <= rail_z + 1e-6));
            }
        }
        for sy in [-1.0, 1.0] {
            parts.push(Box::new(move |p: &[f64; 3]| near(p[1], sy * ly) && near(p[2], rail_z)));
            parts.push(Box::new(move |p: &[f64; 3]| near(p[1], sy * ly) && near(p[2], w.low_rail_m)));
            parts.push(Box::new(move |p: &[f64; 3]| near(p[1], sy * ly) && near(p[2], w.h_m)));
        }
        parts.push(Box::new(move |p: &[f64; 3]| near(p[0], lx) && near(p[2], w.cross_bar_m)));
        let poses: [([f64; 2], &[f64]); 6] = [
            ([2.95, 1.15], &[0.0, 30.0]),
            ([1.85, 1.9], &[0.0, -5.2, 30.0]),
            ([1.3, 1.55], &[-90.0, 0.0]),
            ([1.3, 1.95], &[0.0, 90.0]),
            ([3.4, 0.9], &[0.0, 135.0]),
            ([2.3, 2.4], &[45.0]),
        ];
        let mut contact_apart = 0;
        for (at, headings) in poses {
            for &deg in headings {
                let pose = (at, deg.to_radians());
                let mut taken = std::collections::BTreeSet::new();
                let regions: Vec<Region> = parts
                    .iter()
                    .filter_map(|keep| {
                        let cells: Vec<usize> = cells_of(&model, pose, keep).into_iter().filter(|c| taken.insert(*c)).collect();
                        (!cells.is_empty()).then(|| Region::new(cells))
                    })
                    .collect();
                let all: usize = regions.iter().map(|r| r.cells.len()).sum();
                contact_apart += usize::from(join(&regions, &calib, &model).len() > 1);
                let joined = join_pieces(&regions, &calib, &model, &vis);
                assert_eq!(joined.len(), 1, "{at:?} {deg}°: {} parts gave {:?}", regions.len(), joined.iter().map(|r| r.cells.len()).collect::<Vec<_>>());
                assert_eq!(joined[0].cells.len(), all);
            }
        }
        assert!(contact_apart > 0, "the ground-contact join alone already joins every pose: the test would not show the fix");
    }

    /// Two walkers stay two, and a walker and a chair stay apart: two walkers
    /// at the parking and the bedside place (whole, and as the network marked
    /// apt-1's walker), two side by side 0.9 m apart, and the parked walker
    /// with a dining chair (0.45 m square, 0.9 m high, its legs and seat
    /// edges) 1.0 m from it. The contact rule's own case (a leg's foot 1.5 m
    /// off, `pieces_of_one_walker_are_joined`) stays apart too.
    #[test]
    fn two_walkers_or_a_walker_and_a_chair_never_join() {
        let model = WalkerModel::of(&vigil_hw::walkers::WALKER);
        let w = vigil_hw::walkers::WALKER;
        let (calib, vis) = (camera(), Visibility::new(&camera(), &[], w.h_m));
        let whole = |at: [f64; 2], deg: f64| cells_of(&model, (at, deg.to_radians()), |_| true);
        let marked = |at: [f64; 2], deg: f64| cells_of(&model, (at, deg.to_radians()), partial(&model));
        let chair = {
            let (h, s) = (0.9, 0.225);
            let mut points = Vec::new();
            for (sx, sy) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
                points.extend((0..=18).map(|i| [sx * s, sy * s, i as f64 * h / 18.0]));
                points.extend((0..=9).map(|i| [sx * s, -s + 2.0 * s * i as f64 / 9.0, 0.45]));
            }
            WalkerModel { points, half: [s, s] }
        };
        let cases: Vec<(&str, Vec<usize>, Vec<usize>)> = vec![
            ("parking and bedside, whole", whole([2.95, 1.15], 0.0), whole([1.85, 1.9], 0.0)),
            ("parking and bedside, as marked", marked([2.95, 1.15], 0.0), marked([1.85, 1.9], 0.0)),
            ("side by side, 0.9 m", whole([3.2, 1.2], 0.0), whole([3.2, 2.1], 0.0)),
            ("walker and a chair 1.0 m off", whole([2.95, 1.15], 0.0), cells_of(&chair, ([2.95, 2.15], 0.0), |_| true)),
            ("walker and a foot 1.5 m off", whole([2.85, 1.15], 0.0), cells_of(&model, ([1.35, 1.15], 0.0), |p: &[f64; 3]| p[0] > w.leg_x() - 1e-6 && p[1] > w.leg_y() - 1e-6 && p[2] < 0.2)),
        ];
        for (name, a, b) in cases {
            let b: Vec<usize> = b.into_iter().filter(|c| !a.contains(c)).collect();
            let regions = [Region::new(a), Region::new(b)];
            let joined = join_pieces(&regions, &calib, &model, &vis);
            assert_eq!(joined.len(), 2, "{name}: joined into {:?}", joined.iter().map(|r| r.cells.len()).collect::<Vec<_>>());
        }
    }

    /// The warm start (pre-registration 581c42b0 §2): without a last fit it is
    /// the full search exactly; on the next frame of a parked walker it takes
    /// the warm path and lands where the full search does; each of its
    /// conditions and fallbacks sends it back to the full search.
    #[test]
    fn the_warm_start_follows_its_registered_rule() {
        let model = WalkerModel::of(&vigil_hw::walkers::WALKER);
        let (calib, vis) = (camera(), Visibility::new(&camera(), &[], 0.9));
        let truth = ([2.85, 1.15], 0.0);
        let region = Region::new(cells_of(&model, truth, partial(&model)));
        let full = fit(&region, &calib, &model, &vis).expect("a fit");
        let (f0, last, path) = fit_with(&region, &calib, &model, &vis, 10.0, 5.0, None).expect("a fit");
        assert_eq!((f0, path), (full, FitPath::FullNoLast), "no last fit: the full search, exactly");
        assert_eq!((last.full_t, last.t), (10.0, 10.0));
        assert_eq!(last.start, search_start(&region, &calib, &model).unwrap());

        // The next frame, the same marks: the warm path, and the same place.
        let (fw, warm, path) = fit_with(&region, &calib, &model, &vis, 10.2, 5.0, Some(&last)).expect("a fit");
        assert_eq!(path, FitPath::Warm);
        let d = (fw.centre[0] - full.centre[0]).hypot(fw.centre[1] - full.centre[1]);
        assert!(d < 0.01, "warm {fw:?} against full {full:?}: {d:.3} m");
        assert!(fw.score >= full.score - FIT_AMBIGUITY_PX as f32);
        // Its bound: the full search's spread plus how far the centre moved since it.
        let moved = (warm.centre[0] - last.full_centre[0]).hypot(warm.centre[1] - last.full_centre[1]);
        assert!((fw.spread_m as f64 - (full.spread_m as f64 + moved)).abs() < 1e-5);
        assert_eq!((warm.full_t, warm.full_spread_m), (last.full_t, last.full_spread_m), "a warm fit keeps the full search's record");

        // The conditions: too old, moved too far, and a full search due.
        let path_of = |r: &Region, t: f32, l: &LastFit| fit_with(r, &calib, &model, &vis, t, 5.0, Some(l)).unwrap().2;
        assert_eq!(path_of(&region, 11.3, &last), FitPath::FullStale);
        let moved_region = Region::new(cells_of(&model, ([3.25, 1.15], 0.0), partial(&model)));
        assert_eq!(path_of(&moved_region, 10.2, &last), FitPath::FullMoved);
        let due = LastFit { full_t: 10.2 - 5.0, ..last };
        assert_eq!(path_of(&region, 10.2, &due), FitPath::FullDue);
        let not_due = LastFit { full_t: 10.2 - 4.8, ..last };
        assert_eq!(path_of(&region, 10.2, &not_due), FitPath::Warm, "24 frames since the full search: still warm");

        // The fallbacks: a last pose just beyond the first round's ±0.16 m, so
        // that it ends on its edge, and a last score the marks no longer reach.
        // Either way the full search's result stands.
        let off = LastFit { centre: [last.centre[0] + 0.2, last.centre[1]], ..last };
        let (fe, _, path) = fit_with(&region, &calib, &model, &vis, 10.2, 5.0, Some(&off)).unwrap();
        assert_eq!((path, fe), (FitPath::FullEdge, full), "the edge falls back to the full search's result");
        let proud = LastFit { score: last.score + 1.0, ..last };
        assert_eq!(path_of(&region, 10.2, &proud), FitPath::FullScore);
    }

    /// The room's camera and furniture as a perceiver set up in another frame
    /// is given them: the room's own frame placed by `f`.
    fn in_setup(f: &crate::RoomFrame, cam: &Calibration, boxes: &[Occluder]) -> (Calibration, Vec<Occluder>) {
        let (s, c) = f.yaw_rad.sin_cos();
        let dir = |v: [f64; 3]| [c * v[0] - s * v[1], s * v[0] + c * v[1], v[2]];
        let p = f.to_setup([cam.position[0], cam.position[1]]);
        let cam = Calibration { position: [p[0], p[1], cam.position[2]], axis: dir(cam.axis), right: dir(cam.right), down: dir(cam.down), ..*cam };
        let boxes = boxes
            .iter()
            .map(|o| {
                let q = f.to_setup([o.centre[0] as f64, o.centre[1] as f64]);
                Occluder { centre: [q[0] as f32, q[1] as f32], size: o.size, yaw: (o.yaw as f64 + f.yaw_rad) as f32 }
            })
            .collect();
        (cam, boxes)
    }

    /// N-55: the fit depends on the frame it is given (its coarse headings over
    /// a half turn from 0, its visibility lattice from the furniture's low
    /// corner: given a frame turned by π, in the attribution test, the same walker's fitted centre moved up to 0.554 m (one leg marked, no furniture; ledger N-55)),
    /// so a perceiver set up in another frame fits in the room's own
    /// (`RoomFrame`). Through it, the fit is the room frame's in any frame: a
    /// half turn about apt-5's origin and three other placements; six walker
    /// poses, each marked whole, as apt-1's network marked it and down to one
    /// leg; with and without furniture. The centre, mapped out and back, and
    /// the spread within 1e-5 m, the heading within 1e-5 rad.
    #[test]
    fn the_fit_through_the_room_frame_is_the_same_in_any_frame() {
        use crate::RoomFrame;
        let model = WalkerModel::of(&vigil_hw::walkers::WALKER);
        let w = vigil_hw::walkers::WALKER;
        let cam = camera();
        let frames = [
            RoomFrame::new([19.4, 4.72], std::f64::consts::PI).unwrap(),
            RoomFrame::new([5.0, -2.0], 0.3).unwrap(),
            RoomFrame::new([-3.0, 11.0], 1.7).unwrap(),
            RoomFrame::new([40.0, 7.0], -2.2).unwrap(),
        ];
        let furniture = [
            Occluder { centre: [2.2, 0.55], size: [0.8, 0.8, 0.9], yaw: 0.0 },
            Occluder { centre: [3.35, 0.8], size: [0.5, 0.5, 0.6], yaw: 0.0 },
            Occluder { centre: [1.15, 2.75], size: [0.9, 2.0, 0.5], yaw: 0.0 },
        ];
        let whole = |_: &[f64; 3]| true;
        let part = partial(&model);
        let one_leg = move |p: &[f64; 3]| p[0] > w.leg_x() - 1e-6 && p[1] > w.leg_y() - 1e-6;
        let marks: [&dyn Fn(&[f64; 3]) -> bool; 3] = [&whole, &part, &one_leg];
        let poses: [([f64; 2], f64); 6] = [
            ([2.95, 1.15], 0.0),
            ([2.85, 1.15], 0.0),
            ([1.85, 1.9], 90f64.to_radians()),
            ([3.4, 0.9], 30f64.to_radians()),
            ([1.0, 2.1], 0.0),
            ([1.0, 2.1], 200f64.to_radians()),
        ];
        let mut checked = 0;
        for boxes in [&[][..], &furniture[..]] {
            let own = Visibility::new(&cam, boxes, w.h_m);
            for f in &frames {
                let (setup_cam, setup_boxes) = in_setup(f, &cam, boxes);
                // As the perceiver does it (`Perceiver::set_room_frame`).
                let room_cam = f.calibration_in_room(&setup_cam);
                let room_boxes: Vec<Occluder> = setup_boxes.iter().map(|o| f.occluder_in_room(o)).collect();
                let vis = Visibility::new(&room_cam, &room_boxes, w.h_m);
                for keep in marks {
                    for &(c, yaw) in &poses {
                        let region = Region::new(cells_of(&model, (c, yaw), keep));
                        let (Some(a), Some(b)) = (fit(&region, &cam, &model, &own), fit(&region, &room_cam, &model, &vis)) else {
                            panic!("{f:?}: no fit at {c:?}");
                        };
                        let out = f.centre_to_setup(b.centre);
                        let back = f.to_room([out[0] as f64, out[1] as f64]);
                        let off = (back[0] - a.centre[0] as f64).hypot(back[1] - a.centre[1] as f64);
                        let turn = (b.yaw as f64 - a.yaw as f64).abs();
                        let spread = (b.spread_m as f64 - a.spread_m as f64).abs();
                        assert!(off <= 1e-5 && turn <= 1e-5 && spread <= 1e-5, "{f:?}, walker at {c:?} {yaw}: {off:e} m, {turn:e} rad, spread {spread:e} m");
                        checked += 1;
                    }
                }
            }
        }
        assert_eq!(checked, 2 * 4 * 3 * 6);
    }
}
