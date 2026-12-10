//! The night check's motion rule (#79): what is in an apartment moves only
//! as fast as whatever moves it can, frame to frame. It reads an
//! apartment's own recording at full detail (10 Hz, `--detail full`). The
//! keyframed site copies drop frames; they are held to their replay
//! tolerance instead (vigil-day `keyframes`).
//!
//! The resident's pelvis (`PersonFrame.position`) never moves farther
//! between two frames than their own walking speed allows. Getting up,
//! sitting down and moving in bed are slower than walking: the resident
//! model spreads each over its posture change's time (`resident.rs`,
//! `routine.rs`), so walking speed bounds every one of them, and a pelvis
//! that moves farther has jumped. A fall is faster than walking: from the
//! frame the resident is on the floor, for a fall's duration, the bound is a
//! fall's (`FALL_PELVIS_SPEED_M_S`, `FALL_WINDOW_S`). The resident model
//! enters the floor state as the fall begins (resident.rs), so the window
//! runs forward from it.
//!
//! The walking aid moves only as its recorded mover can move it, and only
//! where that mover could have it, judged from the frame's poses
//! (`walker_faults`): the label chooses the bound, never the verdict.
//!
//! A door's angle turns at most at the door's rate (`door_faults`).
//!
//! Only the plan position is checked: the frames carry the pelvis's (x, y)
//! (`PersonFrame.position`), not its height. `support_height_m` is the
//! surface under it (0 m both walking and on the floor), and the drawn
//! pelvis height is vigil-body's clips' (docs/RESIDENTS.md, known gaps).

use vigil_contract::{AidMover, ObjectFrame, Recording, WorldFrame};
use vigil_core::state::{PersonState, Role};

/// The pelvis's speed bound during a fall, m/s: the upper end of the hip
/// impact velocities predicted for sideways falls from standing height,
/// near a free fall from standing hip height (van den Kroonenberg, Hayes &
/// McMahon 1995, J Biomech Eng 117:309-318, PMID 8618384: "predicted values
/// for hip impact velocity and effective mass ranged from 2.47 to 4.34 m/s").
/// No component of the pelvis's speed exceeds that speed, and measured falls
/// are slower: older adults' real falls in long-term care, vertical pelvis
/// impact velocity 2.14 m/s (SD 0.63) (Choi, Wakeling & Robinovitch 2015,
/// J Biomech 48:911-920, PMID 25769730); young adults' lab falls, peak
/// horizontal velocity averaged over body parts 1.74-2.13 m/s (Shishov et
/// al. 2021, PLoS One, PMC8544843).
pub const FALL_PELVIS_SPEED_M_S: f32 = 4.34;
/// How long after the floor state begins the fall bound applies, seconds:
/// older adults' real falls took 1271 ms (SD 648) from the initiation of
/// imbalance to pelvis impact (Choi 2015); the window is the mean plus two
/// SD [D: the share of falls it covers is not reported].
pub const FALL_WINDOW_S: f32 = 1.271 + 2.0 * 0.648;

fn on_floor(s: PersonState) -> bool {
    matches!(s, PersonState::LyingOnFloor | PersonState::SittingOnFloor)
}

/// Slack per frame, metres [D]. Positions are f32 in an apartment frame
/// under 10 m across, which f32 resolves to about 1 µm; 1 mm is three orders
/// above that and still two orders below the smallest jump #79 found (the
/// pelvis's 0.43 m between the bed edge and the standing point).
pub const POSITION_TOL_M: f32 = 1e-3;

/// One frame-to-frame move beyond what moves it can do.
#[derive(Clone, Debug, PartialEq)]
pub struct MotionFault {
    /// What moved: `pelvis`.
    pub what: &'static str,
    /// The later frame's time, seconds.
    pub t: f32,
    /// How far it moved, metres (a door: radians).
    pub moved_m: f32,
    /// How far it may move over the frames' spacing, metres (a door: radians).
    pub bound_m: f32,
    /// The resident's true state in the two frames.
    pub states: (PersonState, PersonState),
    /// Which rule the move broke, when it is not only its bound.
    pub rule: String,
}

impl MotionFault {
    pub fn line(&self) -> String {
        if self.what.ends_with("footprint") {
            return format!(
                "t {:.1} s: the {} goes {:.3} m into {} (at most {:.3} m; resident {:?})",
                self.t, self.what, self.moved_m, self.rule, self.bound_m, self.states.1
            );
        }
        let rule = if self.rule.is_empty() { String::new() } else { format!(": {}", self.rule) };
        let unit = if self.what == "door" { "rad" } else { "m" };
        format!(
            "t {:.1} s: the {} moves {:.3} {unit} in one frame (at most {:.3} {unit}; resident {:?} -> {:?}){rule}",
            self.t, self.what, self.moved_m, self.bound_m, self.states.0, self.states.1
        )
    }
}

/// How far something moving at `speed_m_s` may move between frames `dt_s`
/// apart: the bound the motion rule holds every frame pair to.
pub fn step_bound_m(speed_m_s: f32, dt_s: f32) -> f32 {
    speed_m_s * dt_s + POSITION_TOL_M
}

/// The resident's pelvis, frame to frame, in the frames that show them (a
/// resident away from the apartment is compared with where they were last
/// seen, over the whole gap): each move at most `walk_speed_m_s` times the
/// frames' spacing (`step_bound_m`), or a fall's speed within
/// `FALL_WINDOW_S` of the frame a fall puts them on the floor.
pub fn pelvis_faults(rec: &Recording, walk_speed_m_s: f32) -> Vec<MotionFault> {
    let track: Vec<(f32, [f32; 2], PersonState)> = rec
        .frames
        .iter()
        .filter_map(|f| f.people.iter().find(|p| p.role == Role::Resident).map(|p| (f.t, p.position, p.truth_state)))
        .collect();
    let mut faults = Vec::new();
    let mut fall_t0: Option<f32> = None;
    for w in track.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        if b.2 == PersonState::LyingOnFloor && !on_floor(a.2) {
            fall_t0 = Some(b.0);
        }
        let falling = fall_t0.is_some_and(|t0| b.0 - t0 <= FALL_WINDOW_S);
        let speed = if falling { FALL_PELVIS_SPEED_M_S.max(walk_speed_m_s) } else { walk_speed_m_s };
        let moved_m = (b.1[0] - a.1[0]).hypot(b.1[1] - a.1[1]);
        let bound_m = step_bound_m(speed, b.0 - a.0);
        if moved_m > bound_m {
            let rule = if falling { "faster than a fall" } else { "faster than they walk" };
            faults.push(MotionFault { what: "pelvis", t: b.0, moved_m, bound_m, states: (a.2, b.2), rule: rule.into() });
        }
    }
    faults
}

/// An untouched walker's recorded pose between two frames, m and rad: the
/// World writes the same f32 values while nothing moves it, so a move over
/// 1 µm (two orders above f32's resolution of positions a few metres from
/// the origin) is a move.
pub const AT_REST_TOL: f32 = 1e-6;

/// The walker hitch as the recorded nights had it, for their Hitch frames only. vigil-hw
/// removed the hitch with the walker-delivery descope (2026-11-15), but nights recorded before
/// then still carry walker frames moved by `AidMover::Hitch`, which `mover_holds` and
/// `walker_faults` judge. These are the items of vigil-hw `hitch` those checks called, with the
/// constants and helpers they use, copied with the same values and the same f64 arithmetic in
/// the same order (the walker is vigil-hw `walkers::WALKER`, where its geometry moved), so the
/// checks of recorded nights stay what they were. Recorded data only: no product code reads them, and this is their one copy.
/// They go when phase C's towing-frame count finds no recorded Hitch frame left.
mod recorded_hitch {
    use vigil_hw::walkers::WALKER;

    /// Funnel mouth in the shell front, its width (y) [D].
    const MOUTH_W_M: f64 = 0.110;
    /// Funnel wall angle from the socket axis (plan view) [D].
    const FUNNEL_HALF_ANGLE_DEG: f64 = 30.0;
    /// Seat: the parallel slot that holds the tongue in yaw; its length and the yaw play its
    /// clearance per side gives [D].
    const SEAT_LEN_M: f64 = 0.035;
    const SEAT_YAW_PLAY_DEG: f64 = 5.0;
    /// The tongue's width (y) [D].
    const TONGUE_W_M: f64 = 0.020;
    /// Gap between the bar's front face and the robot's shell when seated [D].
    const GAP_M: f64 = 0.020;
    /// Tube clamp wall on each front leg, and the bar's depth along x [D].
    const CLAMP_WALL_M: f64 = 0.003;
    const BAR_DEPTH_M: f64 = 0.020;
    /// Hall switch TI DRV5032FA (ti-drv5032 §6.6 p.6, §7.3.3 p.15): operate at |B| ≥ BOP (max
    /// 4.8 mT); the element ≤ 0.55 mm below the top of its ≤ 1.12 mm package.
    const HALL_BOP_MAX_T: f64 = 4.8e-3;
    const HALL_ELEMENT_DEPTH_M: f64 = 1.12e-3 - 0.57e-3;
    /// The tongue's magnet: N42 NdFeB disc Ø6 × 3 mm (bunting-ep643), its weakest Br 1.28 T
    /// (arnold-n42), and Arnold's NdFeB length factor 0.995 (arnold-n42).
    const MAGNET_D_M: f64 = 0.006;
    const MAGNET_T_M: f64 = 0.003;
    const MAGNET_BR_MIN_T: f64 = 1.28;
    const NDFEB_LENGTH_FACTOR: f64 = 0.995;
    /// Skins between magnet and sensor [D]: the tongue's tip over the magnet, the air gap, the
    /// carriage end wall over the sensor pocket.
    const TIP_SKIN_M: f64 = 0.0005;
    const AIR_GAP_M: f64 = 0.0002;
    const POCKET_SKIN_M: f64 = 0.001;

    /// Axial field of the tongue's magnet at distance z from its face, T (Arnold's cylinder
    /// equation with the length factor).
    fn magnet_b_t(z: f64, br: f64) -> f64 {
        let le = MAGNET_T_M * NDFEB_LENGTH_FACTOR;
        let d2 = MAGNET_D_M * MAGNET_D_M;
        br * ((z + le) / (4.0 * (z + le) * (z + le) + d2).sqrt() - z / (4.0 * z * z + d2).sqrt())
    }

    /// Distance from the magnet face at which its field falls to `b`, m.
    fn magnet_distance_m(b: f64, br: f64) -> f64 {
        let (mut lo, mut hi) = (0.0, 0.2);
        for _ in 0..80 {
            let mid = (lo + hi) / 2.0;
            if magnet_b_t(mid, br) > b {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (lo + hi) / 2.0
    }

    /// Magnet face to the hall element with the tongue fully seated, m.
    fn seated_gap_m() -> f64 {
        TIP_SKIN_M + AIR_GAP_M + POCKET_SKIN_M + HALL_ELEMENT_DEPTH_M
    }

    /// How far short of full insertion the tongue may still be when the hall switch first reads
    /// seated, in the worst case (weakest magnet, highest operate point): the seated window, m.
    pub fn seated_window_m() -> f64 {
        magnet_distance_m(HALL_BOP_MAX_T, MAGNET_BR_MIN_T) - seated_gap_m()
    }

    /// Seat clearance per side from the yaw play: tan(play) = 2c / L.
    fn seat_clearance_m() -> f64 {
        SEAT_LEN_M * SEAT_YAW_PLAY_DEG.to_radians().tan() / 2.0
    }

    fn seat_width_m() -> f64 {
        TONGUE_W_M + 2.0 * seat_clearance_m()
    }

    /// Funnel depth from the mouth to the seat (plan view).
    fn funnel_depth_m() -> f64 {
        (MOUTH_W_M - seat_width_m()) / 2.0 / FUNNEL_HALF_ANGLE_DEG.to_radians().tan()
    }

    /// How deep the tongue reaches past the mouth plane when seated, m.
    pub fn insertion_m() -> f64 {
        funnel_depth_m() + SEAT_LEN_M
    }

    /// Tongue length beyond the bar's front face.
    fn tongue_len_m() -> f64 {
        GAP_M + insertion_m()
    }

    /// Walker frame: x of the bar's front face on the reference walker, and of the tongue tip
    /// (a yaw error moves the tip by this arm).
    fn bar_front_x() -> f64 {
        WALKER.leg_x() + WALKER.tube_r_m + CLAMP_WALL_M + BAR_DEPTH_M
    }
    fn tongue_tip_x() -> f64 {
        bar_front_x() + tongue_len_m()
    }

    /// Whether a walker whose centre sits `lateral_m` off the socket axis, turned `yaw_rad` from
    /// it, is caught when the robot drives in: the tip enters the mouth, and the seat accepts
    /// the yaw.
    pub fn captures(lateral_m: f64, yaw_rad: f64) -> bool {
        yaw_rad.abs() <= SEAT_YAW_PLAY_DEG.to_radians() && (lateral_m + tongue_tip_x() * yaw_rad.sin()).abs() <= MOUTH_W_M / 2.0 - TONGUE_W_M / 2.0
    }
}

/// The safety controller's push cap the recorded nights were driven under while a walker was
/// bottomed on the hitch, m/s: a recorded literal. It is vigil-hw
/// `hitch::push_speed_m_s(&RobotDesign::DEFAULT) as f32` (the controller's removed `v_push`), the
/// f64 0.10151810643042905 that vigil_safety_check reported as its "Push speed cap" on
/// 4221bc5d's tree (B42-R's run, sc-base.json), whose vigil-hw is the last with the hitch;
/// rounded to f32 as that expression was. Recorded data only, like `recorded_hitch`.
const V_PUSH_M_S: f32 = 0.10151810643042905_f64 as f32;

/// The fastest the robot moved the walker on its hitch in the recorded nights, m/s: the push cap
/// (`V_PUSH_M_S`) plus its sweep as the robot turns (`HITCH_M` at the body's omega_max,
/// vigil-world `hitch_turn_rate`). It was vigil-world's `v_hitch`; recorded data only.
fn v_hitch() -> f32 {
    V_PUSH_M_S + vigil_world::world::HITCH_M * vigil_world::world::hitch_turn_rate()
}

/// The walker in one frame, in the frame's robot axes: `along` its centre
/// ahead of the robot centre, `lat` off the axis, `yaw_err` its heading
/// against the robot's yaw + π (pushed rear first, it faces the robot).
fn hitch_axes(robot: [f32; 2], robot_yaw: f32, w: [f32; 2], w_yaw: f32) -> (f32, f32, f32) {
    let (s, c) = robot_yaw.sin_cos();
    let (dx, dy) = (w[0] - robot[0], w[1] - robot[1]);
    let yaw_err = vigil_nav::geom::wrap(w_yaw - robot_yaw - core::f32::consts::PI);
    (c * dx + s * dy, -s * dx + c * dy, yaw_err)
}

/// Whether a frame's walker is where its recorded mover (`moved_by`) could
/// have it, judged from the frame's poses alone: never from the label.
fn mover_holds(f: &WorldFrame, w: &ObjectFrame) -> Result<(), String> {
    use vigil_world::world::{AID_AT_M, AID_AT_RAD, AID_REACH_M, GRIP_OFFSET_M, HITCH_M};
    let resident = f.people.iter().find(|p| p.role == Role::Resident);
    let d = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]).hypot(b[1] - a[1]);
    match w.moved_by {
        None => Ok(()),
        Some(AidMover::Grip) => {
            let r = resident.ok_or("Grip with no resident in the frame")?;
            let (s, c) = r.yaw_rad.sin_cos();
            let grip = [r.position[0] + GRIP_OFFSET_M * c, r.position[1] + GRIP_OFFSET_M * s];
            let (off, turned) = (d(grip, w.position), vigil_nav::geom::wrap(w.yaw_rad - r.yaw_rad).abs());
            if off > AID_AT_M || turned > AID_AT_RAD {
                return Err(format!("Grip, but {off:.3} m and {turned:.3} rad off the grip pose of the resident's pelvis"));
            }
            Ok(())
        }
        Some(AidMover::Hand) => {
            let r = resident.ok_or("Hand with no resident in the frame")?;
            if !matches!(r.truth_state, PersonState::SittingOnBedEdge | PersonState::SittingInChair) {
                return Err(format!("Hand, but the resident is {:?}, not seated", r.truth_state));
            }
            let far = d(r.position, w.position);
            if far > AID_REACH_M {
                return Err(format!("Hand, but the walker is {far:.2} m from the resident, beyond reach"));
            }
            Ok(())
        }
        Some(AidMover::Carer) => {
            let near = f.people.iter().filter(|p| p.role == Role::Staff).map(|p| d(p.position, w.position)).fold(f32::INFINITY, f32::min);
            if near > AID_REACH_M {
                return Err(format!("Carer, but the nearest carer is {near:.2} m away, beyond reach"));
            }
            Ok(())
        }
        Some(AidMover::Hitch) => {
            let (along, lat, yaw_err) = hitch_axes(f.robot.position, f.robot.yaw_rad, w.position, w.yaw_rad);
            let (insertion, window) = (recorded_hitch::insertion_m() as f32, recorded_hitch::seated_window_m() as f32);
            if along < HITCH_M - AID_AT_M || along > HITCH_M + insertion + AID_AT_M {
                return Err(format!("Hitch, but the walker is {:.3} m along the hitch axis, outside the funnel", along - HITCH_M));
            }
            if !recorded_hitch::captures(lat as f64, yaw_err as f64) {
                return Err(format!("Hitch, but {lat:.3} m off the axis and turned {yaw_err:.3} rad, outside the capture limits"));
            }
            // Seated (within the window short of full insertion) and bottomed: on the axis.
            if along <= HITCH_M + window + AID_AT_M && (lat.abs() > AID_AT_M || yaw_err.abs() > AID_AT_RAD) {
                return Err(format!("Hitch, seated, but {lat:.3} m off the axis and turned {yaw_err:.3} rad"));
            }
            Ok(())
        }
    }
}

fn mover_speed_m_s(m: Option<AidMover>, walk_speed_m_s: f32) -> f32 {
    use vigil_world::world::{v_carry, v_staff_carry};
    match m {
        None => 0.0,
        Some(AidMover::Grip | AidMover::Hand) => v_carry(walk_speed_m_s),
        Some(AidMover::Carer) => v_staff_carry(),
        Some(AidMover::Hitch) => v_hitch(),
    }
}

fn mover_turn_rad_s(m: Option<AidMover>) -> f32 {
    match m {
        None => 0.0,
        Some(AidMover::Grip | AidMover::Hand | AidMover::Carer) => vigil_world::walk::TURN_RATE_RAD_S,
        Some(AidMover::Hitch) => vigil_world::world::hitch_turn_rate(),
    }
}

/// The walking aid, frame to frame (#79). Each frame's mover (`moved_by`,
/// what moved it at the frame's tick) chooses the bound only; whether that
/// mover could move it is judged from the frame's poses (`mover_holds`):
/// - each pair moves it at most the faster of its two frames' movers allows
///   (`v_carry` of the apartment's own resident for Grip and Hand,
///   `v_staff_carry` for a carer, `v_hitch` on the hitch), and turns it at
///   most their turn rate; a pair whose frames both have no mover moves it
///   not at all (`AT_REST_TOL`);
/// - on the hitch, insertion only goes in: between two Hitch frames, `along`
///   and the sizes of `lat` and `yaw_err` never grow, and once bottomed at
///   `HITCH_M` it stays at the hitch pose until the coupling ends;
/// - a coupling starts only from a capture: the frame before the first
///   Hitch frame has no mover, and its walker is within the capture limits
///   of that frame's robot pose, at most one interval's drive (the room
///   speed limit) short of the funnel's mouth;
/// - while it is on the hitch, the robot's base moves at most the safety
///   controller's caps of the recorded nights (the push cap, `V_PUSH_M_S`,
///   bottomed, else the room limit; `omega_max`). The controller no longer
///   has a push cap (its hitch inputs are removed); the recorded nights were
///   driven under it.
pub fn walker_faults(rec: &Recording, walk_speed_m_s: f32) -> Vec<MotionFault> {
    use vigil_world::world::{AID_AT_M, AID_AT_RAD, HITCH_M};
    let safety = vigil_world::robot_body::safety_config(&vigil_hw::RobotDesign::DEFAULT);
    let v_push = V_PUSH_M_S;
    let insertion = recorded_hitch::insertion_m() as f32;
    let resident_state = |f: &WorldFrame| f.people.iter().find(|p| p.role == Role::Resident).map_or(PersonState::OutOfView, |p| p.truth_state);
    let frames: Vec<(&WorldFrame, &ObjectFrame)> =
        rec.frames.iter().filter_map(|f| f.objects.iter().find(|o| o.id == "walker").map(|w| (f, w))).collect();
    let mut faults = Vec::new();
    let mut fault = |f1: &WorldFrame, moved_m: f32, bound_m: f32, states, rule: String| {
        faults.push(MotionFault { what: "walker", t: f1.t, moved_m, bound_m, states, rule });
    };
    if let Some((f, w)) = frames.first() {
        if let Err(e) = mover_holds(f, w) {
            fault(f, 0.0, 0.0, (resident_state(f), resident_state(f)), e);
        }
    }
    for pair in frames.windows(2) {
        let ((f0, w0), (f1, w1)) = (pair[0], pair[1]);
        let states = (resident_state(f0), resident_state(f1));
        let dt = f1.t - f0.t;
        let moved_m = (w1.position[0] - w0.position[0]).hypot(w1.position[1] - w0.position[1]);
        let turned = vigil_nav::geom::wrap(w1.yaw_rad - w0.yaw_rad).abs();
        let (m0, m1) = (w0.moved_by, w1.moved_by);
        if let Err(e) = mover_holds(f1, w1) {
            fault(f1, moved_m, 0.0, states, e);
        }
        // The bound: the faster mover of the two frames, or none at all.
        let at_rest = m0.is_none() && m1.is_none();
        let (bound_m, turn_bound) = if at_rest {
            (AT_REST_TOL, AT_REST_TOL)
        } else {
            let v = mover_speed_m_s(m0, walk_speed_m_s).max(mover_speed_m_s(m1, walk_speed_m_s));
            (step_bound_m(v, dt), mover_turn_rad_s(m0).max(mover_turn_rad_s(m1)) * dt + AID_AT_RAD)
        };
        if moved_m > bound_m {
            let rule = if at_rest { "moved with nothing moving it".to_string() } else { format!("faster than its mover ({m0:?} -> {m1:?})") };
            fault(f1, moved_m, bound_m, states, rule);
        }
        if turned > turn_bound {
            fault(f1, moved_m, bound_m, states, format!("turned {turned:.4} rad in one frame, over {turn_bound:.4} rad ({m0:?} -> {m1:?})"));
        }
        let hitch = |f: &WorldFrame, w: &ObjectFrame| hitch_axes(f.robot.position, f.robot.yaw_rad, w.position, w.yaw_rad);
        if m1 == Some(AidMover::Hitch) {
            let (a1, l1, y1) = hitch(f1, w1);
            if m0 == Some(AidMover::Hitch) {
                // Insertion only goes in, and a bottomed walker stays at the pose.
                let (a0, l0, y0) = hitch(f0, w0);
                if a1 > a0 + AID_AT_M || l1.abs() > l0.abs() + AID_AT_M || y1.abs() > y0.abs() + AID_AT_RAD {
                    fault(f1, moved_m, bound_m, states, format!("on the hitch it came back out: along {a0:.3} -> {a1:.3} m, lat {l0:.3} -> {l1:.3} m, yaw {y0:.3} -> {y1:.3} rad"));
                }
                if a0 <= HITCH_M + AID_AT_M && (a1 - HITCH_M).abs() > AID_AT_M {
                    fault(f1, moved_m, bound_m, states, format!("bottomed on the hitch, then {:.3} m along it", a1 - HITCH_M));
                }
            } else {
                // A coupling starts only from a capture.
                let (a0, l0, y0) = hitch(f0, w0);
                let mouth = HITCH_M + insertion + safety.v_room * dt + AID_AT_M;
                if m0.is_some() {
                    fault(f1, moved_m, bound_m, states, format!("the coupling starts from {m0:?}, not from rest"));
                } else if a0 > mouth || a0 < HITCH_M - AID_AT_M || !recorded_hitch::captures(l0 as f64, y0 as f64) {
                    fault(f1, moved_m, bound_m, states, format!("the coupling starts from outside the capture limits ({:.3} m along, {l0:.3} m off, {y0:.3} rad)", a0 - HITCH_M));
                }
            }
        }
        if m0 == Some(AidMover::Hitch) || m1 == Some(AidMover::Hitch) {
            // The robot's base, held to the safety controller's caps.
            let bottomed = |f: &WorldFrame, w: &ObjectFrame| hitch(f, w).0 <= HITCH_M + AID_AT_M;
            let v_base = if bottomed(f0, w0) && bottomed(f1, w1) { v_push } else { safety.v_room };
            let base_m = (f1.robot.position[0] - f0.robot.position[0]).hypot(f1.robot.position[1] - f0.robot.position[1]);
            let base_turn = vigil_nav::geom::wrap(f1.robot.yaw_rad - f0.robot.yaw_rad).abs();
            if base_m > step_bound_m(v_base, dt) || base_turn > safety.omega_max * dt + AID_AT_RAD {
                fault(f1, moved_m, bound_m, states, format!("the robot's base moves {base_m:.3} m and turns {base_turn:.3} rad in one frame, over its caps"));
            }
        }
    }
    faults
}

/// How far short of contact a walking resident must stay from a parked
/// robot, m [D]: 5 cm before they would have to stop (the exact gap the
/// give-way rule stops at, `give_way::gap_m`).
pub const PARKED_MARGIN_M: f32 = 0.05;

/// Whether a robot mode is parked where it is: waiting, or idling beside the
/// bed after a delivery (the joint night's apt-1); not docked (the
/// dock's place is commissioning's) and not on an errand. The robot's
/// mission no longer produces AtBedside since the walker errand's code was
/// removed (descoped 2026-11-15; nights recorded before still hold it), so
/// on new nights this is Waiting only. A robot its safety controller holds keeps its phase's
/// mode: RobotState records no safety-controller state (ledger N-41).
fn parked(mode: vigil_core::robot::RobotMode) -> bool {
    use vigil_core::robot::RobotMode::*;
    matches!(mode, Waiting | AtBedside)
}

/// A robot parked in a walking resident's way (#79, the joint night's apt-1):
/// in any frame where the robot is parked (`parked`) and the resident walks,
/// the exact gap between the robot's base and what leads them (the walker's
/// footprint where the frame has it when it says Grip, else their body) stays
/// above `PARKED_MARGIN_M`: the give-way rule's own geometry
/// (`give_way::walker_gap_m`, `body_gap_m`). A robot that parks on a
/// resident's route is the product's own failure, whatever the world does.
pub fn parked_robot_faults(rec: &Recording) -> Vec<MotionFault> {
    use crate::give_way::{body_gap_m, walker_gap_m};
    let mut faults = Vec::new();
    for f in &rec.frames {
        let Some(r) = f.people.iter().find(|p| p.role == Role::Resident) else { continue };
        if !parked(f.robot.mode) || !matches!(r.truth_state, PersonState::Walking | PersonState::WalkingWithAid) {
            continue;
        }
        let walker = f.objects.iter().find(|o| o.id == "walker").filter(|w| w.moved_by == Some(AidMover::Grip));
        let gap = match walker {
            Some(w) => walker_gap_m(vigil_nav::Pose2 { x: w.position[0], y: w.position[1], yaw: w.yaw_rad }, f.robot.position),
            None => body_gap_m(r.position, f.robot.position),
        };
        if gap <= PARKED_MARGIN_M {
            faults.push(MotionFault {
                what: "robot",
                t: f.t,
                moved_m: 0.0,
                bound_m: 0.0,
                states: (r.truth_state, r.truth_state),
                rule: format!("parked ({:?}) in the resident's way: {gap:.2} m from them, within {PARKED_MARGIN_M:.2} m", f.robot.mode),
            });
        }
    }
    faults
}

/// Slack per frame for a door's angle, rad [D]: f32 angles under π/2
/// resolve to about 1e-7 rad, and 1e-6 is an order above that. It covers
/// the angles only: the f32 frame times have their own allowance in
/// `door_faults`, which grows with t.
pub const DOOR_ANGLE_TOL_RAD: f32 = 1e-6;

/// One ulp of `x` in f32: the gap from |x| to the next f32 above it, 2^-16
/// for |x| in [128, 256), 2^-7 in [65536, 131072). An f32 frame time is
/// within half an ulp of the run's time it stands for (its step count
/// times dt).
fn ulp(x: f32) -> f32 {
    let a = x.abs();
    a.next_up() - a
}

/// A door turns at most at its rate (door.rs `DOOR_RATE_RAD_S`): between two
/// frames, every door both list turns at most the rate times their spacing
/// and one ulp of each frame's time, plus `DOOR_ANGLE_TOL_RAD`. A door's
/// angle never jumps, whoever moves it.
///
/// The ulp term is there because the frame times are f32 too
/// (`WorldFrame::t`), and they resolve far more coarsely than the angles:
/// to 2^-16 s (1.5e-5 s) for t in [128, 256) s and to 2^-15 s in [256, 512) s.
/// Two frames 0.1 s apart can read up to an ulp less than that apart, so the
/// rate times their spacing falls short of what a door at exactly its rate
/// turns by up to 1.6e-5 rad, then 3.2e-5 rad, far more than the angles'
/// 1e-6. This allowance grows with t: at t ≈ 1e5 s (one ulp is 2^-7 s for t
/// in [65536, 131072) s) it is about 0.016 rad a frame (2 × 2^-7 s ×
/// 1.0472 rad/s), a sixth of the 0.105 rad a door turns in a 0.1 s frame,
/// so there a door up to about 17 % over its rate can pass. The real fix is
/// frame times in f64 (row #78).
pub fn door_faults(rec: &Recording) -> Vec<MotionFault> {
    let rate = crate::door::DOOR_RATE_RAD_S;
    let states = |f: &WorldFrame| f.people.iter().find(|p| p.role == Role::Resident).map_or(PersonState::OutOfView, |p| p.truth_state);
    let mut faults = Vec::new();
    for pair in rec.frames.windows(2) {
        let (f0, f1) = (&pair[0], &pair[1]);
        for d1 in &f1.doors {
            let Some(d0) = f0.doors.iter().find(|d| d.id == d1.id) else { continue };
            let turned = (d1.open_rad - d0.open_rad).abs();
            let bound = rate * (f1.t - f0.t) + rate * (ulp(f0.t) + ulp(f1.t)) + DOOR_ANGLE_TOL_RAD;
            if turned > bound {
                faults.push(MotionFault {
                    what: "door",
                    t: f1.t,
                    moved_m: turned,
                    bound_m: bound,
                    states: (states(f0), states(f1)),
                    rule: format!("{} turns faster than a door: {turned:.3} rad, at most {bound:.3} rad", d1.id),
                });
            }
        }
    }
    faults
}

/// How far the walker's box or a walking resident's body may go into the
/// layout's walls and furniture, m [D: design #145 §6, 1 cm: the walks are
/// planned 1 µm clear, the rest is f32 rounding and the walker following
/// its grip pose a step behind].
pub const FOOTPRINT_DEPTH_M: f32 = 0.01;

/// The N-05 audit, made permanent (#145, design §5): in every frame, the
/// walking aid's footprint (`AID_SIZE` at its pose) while the resident
/// handles it (on their grips, slid by hand, or where they let it go), and
/// the resident's body (a disc of `gait::BODY_RADIUS_M` about the pelvis)
/// while they walk, go at most `FOOTPRINT_DEPTH_M` into `layout`'s walls
/// between their doors and its furniture (vigil-world `footprint::obstacles`,
/// exact). One fault per run of frames, its deepest. Not judged: the walker
/// from when a carer or the robot moves it until the resident takes it
/// again (a carer's walk is not planned with it, design §8.9; the robot's
/// towing is descoped, #167).
pub fn footprint_faults(rec: &Recording, layout: &vigil_contract::Layout) -> Vec<MotionFault> {
    let obstacles = vigil_world::footprint::obstacles(layout);
    let deepest = |gap: &dyn Fn(&vigil_nav::shape::Rect) -> f32| {
        obstacles.iter().map(|o| (-gap(o), o)).fold((f32::NEG_INFINITY, None), |a, (d, o)| if d > a.0 { (d, Some(o)) } else { a })
    };
    let mut faults: Vec<MotionFault> = Vec::new();
    // Per kind, whether the last frame was a fault (a run goes on).
    let mut running = [false, false];
    let mut theirs = true;
    for f in &rec.frames {
        let resident = f.people.iter().find(|p| p.role == Role::Resident);
        let state = resident.map_or(PersonState::OutOfView, |p| p.truth_state);
        let walker = f.objects.iter().find(|o| o.id == "walker");
        if let Some(w) = walker {
            match w.moved_by {
                Some(AidMover::Grip | AidMover::Hand) => theirs = true,
                Some(AidMover::Carer | AidMover::Hitch) => theirs = false,
                None => {}
            }
        }
        let rect = |p: [f32; 2], yaw: f32| vigil_world::footprint::aid_rect(vigil_nav::Pose2 { x: p[0], y: p[1], yaw });
        let checks: [Option<(f32, Option<&vigil_nav::shape::Rect>)>; 2] = [
            walker.filter(|_| theirs).map(|w| deepest(&|o| rect(w.position, w.yaw_rad).gap(o))),
            resident.filter(|p| matches!(p.truth_state, PersonState::Walking | PersonState::WalkingWithAid)).map(|p| deepest(&|o| o.disc_gap(p.position, vigil_world::gait::BODY_RADIUS_M))),
        ];
        for (k, check) in checks.into_iter().enumerate() {
            let Some((depth, Some(o))) = check.filter(|c| c.0 > FOOTPRINT_DEPTH_M) else {
                running[k] = false;
                continue;
            };
            let what = ["walker footprint", "body footprint"][k];
            let rule = format!("the box at ({:.2}, {:.2}) {:.2} x {:.2} m", o.c[0], o.c[1], 2.0 * o.half[0], 2.0 * o.half[1]);
            let fault = MotionFault { what, t: f.t, moved_m: depth, bound_m: FOOTPRINT_DEPTH_M, states: (state, state), rule };
            match faults.iter_mut().rev().find(|m| m.what == what).filter(|_| running[k]) {
                Some(last) if last.moved_m >= depth => {}
                Some(last) => *last = fault,
                None => faults.push(fault),
            }
            running[k] = true;
        }
    }
    faults
}

/// The resident number of an apartment recording (`apt-N`), for its roster profile.
pub fn apartment_number(rec: &Recording) -> Option<u32> {
    let id = rec.meta.apartment.as_ref().map_or(rec.meta.id.as_str(), |a| a.id.as_str());
    id.strip_prefix("apt-")?.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::fixtures;

    /// The committed apartment night (apt-1), its frames replaced by `track`:
    /// the first frame as the template, its resident moved and restated.
    fn recording(track: &[(f32, [f32; 2], PersonState)]) -> Recording {
        let mut rec = fixtures::read_recording(&fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::APARTMENT_NIGHT)).unwrap();
        let template = rec.frames[0].clone();
        rec.frames = track
            .iter()
            .map(|&(t, position, truth_state)| {
                let mut f = template.clone();
                f.t = t;
                let r = f.people.iter_mut().find(|p| p.role == Role::Resident).expect("the fixture's resident");
                r.position = position;
                r.truth_state = truth_state;
                f
            })
            .collect();
        rec
    }

    #[test]
    fn a_walk_at_walking_speed_passes_and_a_jump_is_found() {
        use PersonState::*;
        // 0.30 m/s at 10 Hz: 0.03 m a frame, then the 0.43 m from the bed edge.
        let rec = recording(&[
            (0.0, [1.30, 2.38], SittingOnBedEdge),
            (0.1, [1.30, 1.95], Standing),
            (0.2, [1.30, 1.92], WalkingWithAid),
            (0.3, [1.30, 1.89], WalkingWithAid),
        ]);
        let found = pelvis_faults(&rec, 0.30);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].states, (SittingOnBedEdge, Standing));
        assert!((found[0].moved_m - 0.43).abs() < 1e-4);
        assert!((found[0].bound_m - (0.03 + POSITION_TOL_M)).abs() < 1e-6);
    }

    #[test]
    fn a_gap_scales_the_bound_and_rounding_is_not_a_fault() {
        use PersonState::*;
        // Away for 10 s and back 2.9 m on at 0.30 m/s; then a 0.5 mm f32-level wobble.
        let rec = recording(&[(0.0, [1.0, 1.0], Walking), (10.0, [3.9, 1.0], Walking), (10.1, [3.9005, 1.0], Standing)]);
        assert_eq!(pelvis_faults(&rec, 0.30), vec![]);
    }

    #[test]
    fn a_fall_gets_a_falls_bound_for_a_falls_duration_only() {
        use PersonState::*;
        // 0.30 m in one frame (3 m/s): a fall's speed, not a walker's.
        let fall = |t1: f32| {
            recording(&[
                (0.0, [2.0, 2.0], WalkingWithAid),
                (0.1, [2.3, 2.0], LyingOnFloor),
                (t1, [2.3, 2.0], LyingOnFloor),
                (t1 + 0.1, [2.6, 2.0], LyingOnFloor),
            ])
        };
        // In the fall's first second both moves pass; long after it the second fails.
        assert_eq!(pelvis_faults(&fall(0.9), 0.30), vec![]);
        let late = pelvis_faults(&fall(FALL_WINDOW_S + 1.0), 0.30);
        assert_eq!(late.len(), 1, "{late:?}");
        assert!((late[0].bound_m - step_bound_m(0.30, 0.1)).abs() < 1e-6);
        // Faster than any fall from standing, even in the window: a jump.
        let jump = recording(&[(0.0, [2.0, 2.0], WalkingWithAid), (0.1, [2.5, 2.0], LyingOnFloor)]);
        assert_eq!(pelvis_faults(&jump, 0.30).len(), 1);
    }

    /// One frame of a walker test: the resident's pelvis, yaw and state; the
    /// walker's pose and recorded mover; the robot's base; a carer, if any.
    #[derive(Clone)]
    struct W {
        t: f32,
        pelvis: [f32; 2],
        yaw: f32,
        state: PersonState,
        walker: ([f32; 2], f32),
        mover: Option<AidMover>,
        robot: ([f32; 2], f32),
        carer: Option<[f32; 2]>,
    }

    fn walker_recording(frames: &[W]) -> Recording {
        let mut rec = recording(&[]);
        let template = fixtures::read_recording(&fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::APARTMENT_NIGHT)).unwrap().frames[0].clone();
        rec.frames = frames
            .iter()
            .map(|w| {
                let mut f = template.clone();
                f.t = w.t;
                let r = f.people.iter_mut().find(|p| p.role == Role::Resident).expect("the fixture's resident");
                (r.position, r.yaw_rad, r.truth_state) = (w.pelvis, w.yaw, w.state);
                let mut staff = r.clone();
                f.people.retain(|p| p.role == Role::Resident);
                if let Some(c) = w.carer {
                    (staff.role, staff.position) = (Role::Staff, c);
                    f.people.push(staff);
                }
                (f.robot.position, f.robot.yaw_rad) = w.robot;
                f.objects = vec![ObjectFrame { id: "walker".into(), position: w.walker.0, yaw_rad: w.walker.1, moved_by: w.mover }];
                f
            })
            .collect();
        rec
    }

    const DOCK: ([f32; 2], f32) = ([0.45, 1.70], core::f32::consts::FRAC_PI_2);

    /// Walking east at 0.30 m/s, the walker on its grips 0.4 m ahead.
    fn carried(t: f32, x: f32, mover: Option<AidMover>) -> W {
        W { t, pelvis: [x, 2.0], yaw: 0.0, state: PersonState::WalkingWithAid, walker: ([x + 0.4, 2.0], 0.0), mover, robot: DOCK, carer: None }
    }

    #[test]
    fn a_carried_walk_and_a_rest_pass() {
        let mut frames: Vec<W> = (0..5).map(|k| carried(k as f32 * 0.1, 1.0 + 0.03 * k as f32, Some(AidMover::Grip))).collect();
        // Let go at 0.4 s, then at rest.
        frames.push(W { mover: None, ..carried(0.5, 1.12, None) });
        // Sitting back, the walker stays where it was let go.
        frames.push(W { mover: None, state: PersonState::SittingInChair, walker: ([1.52, 2.0], 0.0), ..carried(0.6, 1.10, None) });
        assert_eq!(walker_faults(&walker_recording(&frames), 0.30), vec![]);
    }

    #[test]
    fn a_carer_label_with_no_carer_near_fails() {
        // The walker jumps 0.15 m in a frame, a carer's pace, but no carer is in reach.
        let rest = W { mover: None, state: PersonState::SittingOnFloor, ..carried(0.0, 1.0, None) };
        let jump = W { walker: ([1.55, 2.0], 0.0), mover: Some(AidMover::Carer), carer: Some([4.0, 3.0]), ..carried(0.1, 1.0, None) };
        let found = walker_faults(&walker_recording(&[rest, jump]), 0.30);
        assert!(found.iter().any(|f| f.rule.contains("nearest carer")), "{found:?}");
        // With the carer at the walker's front, the same move is a carry.
        let rest = W { mover: None, state: PersonState::SittingOnFloor, ..carried(0.0, 1.0, None) };
        let carry = W { walker: ([1.55, 2.0], 0.0), mover: Some(AidMover::Carer), carer: Some([1.95, 2.0]), ..carried(0.1, 1.0, None) };
        assert_eq!(walker_faults(&walker_recording(&[rest, carry]), 0.30), vec![]);
    }

    #[test]
    fn a_grip_label_off_the_grip_pose_fails() {
        let on = carried(0.0, 1.0, Some(AidMover::Grip));
        let off = W { walker: ([1.43, 2.05], 0.0), ..carried(0.1, 1.03, Some(AidMover::Grip)) };
        let found = walker_faults(&walker_recording(&[on, off]), 0.30);
        assert!(found.iter().any(|f| f.rule.contains("off the grip pose")), "{found:?}");
    }

    #[test]
    fn a_walker_that_moves_with_nothing_moving_it_fails() {
        let a = W { mover: None, ..carried(0.0, 1.0, None) };
        let b = W { mover: None, walker: ([1.41, 2.0], 0.0), ..carried(0.1, 1.0, None) };
        let found = walker_faults(&walker_recording(&[a, b]), 0.30);
        assert!(found.iter().any(|f| f.rule.contains("nothing moving it")), "{found:?}");
    }

    /// N-05's night-check rule on the standard apartment: a walk in the
    /// open with the walker on its grips is clean; three frames with the
    /// walker on its grips in the bed are one fault, its deepest; a walking
    /// body in the bed is one more; a walker a carer carried into the bed,
    /// and left there, is not the resident's walk and is not judged.
    #[test]
    fn the_walker_or_a_walking_body_in_the_furniture_is_one_fault_per_run() {
        let layout = vigil_world::apartment::build().layout;
        let open: Vec<W> = (0..10).map(|k| carried(k as f32 * 0.1, 2.4 + 0.03 * k as f32, Some(AidMover::Grip))).map(|w| W { pelvis: [w.pelvis[0], 1.6], walker: ([w.walker.0[0], 1.6], 0.0), ..w }).collect();
        assert!(footprint_faults(&walker_recording(&open), &layout).is_empty());
        // The bed spans x 0.125-2.175, y 2.275-3.225.
        let in_bed = |t: f32, y: f32, mover| W { t, pelvis: [1.0, y - 0.4], yaw: 0.0, state: PersonState::Standing, walker: ([1.0, y], 0.0), mover, robot: DOCK, carer: None };
        let mut frames = open.clone();
        frames.extend([in_bed(1.0, 2.40, Some(AidMover::Grip)), in_bed(1.1, 2.55, Some(AidMover::Grip)), in_bed(1.2, 2.45, Some(AidMover::Grip))]);
        frames.push(W { state: PersonState::Walking, pelvis: [1.0, 2.7], walker: ([1.0, 1.6], 0.0), ..in_bed(1.3, 2.0, None) });
        let found = footprint_faults(&walker_recording(&frames), &layout);
        assert_eq!(found.iter().map(|f| f.what).collect::<Vec<_>>(), vec!["walker footprint", "body footprint"], "{found:?}");
        assert!((found[0].moved_m - (2.55 + 0.275 - 2.275)).abs() < 1e-4 && found[0].t == 1.1, "{:?}", found[0]);
        // 0.425 m inside the bed's nearest side, and the body's 0.22 m.
        assert!((found[1].moved_m - 0.645).abs() < 1e-4, "{:?}", found[1]);
        assert!(found[0].line().contains("goes 0.550 m into the box at (1.15, 2.75) 2.05 x 0.95 m"), "{}", found[0].line());
        let mut carried_in = open;
        carried_in.extend([in_bed(1.0, 2.5, Some(AidMover::Carer)), in_bed(1.1, 2.5, None)]);
        assert!(footprint_faults(&walker_recording(&carried_in), &layout).is_empty());
    }

    /// The robot at x facing +x, the walker `along` ahead of its centre, `lat` off, turned `yaw_err`.
    fn hitched(t: f32, robot_x: f32, along: f32, lat: f32, yaw_err: f32, mover: Option<AidMover>) -> W {
        let walker = ([robot_x + along, 1.0 + lat], core::f32::consts::PI + yaw_err);
        W { t, pelvis: [1.3, 2.38], yaw: 0.0, state: PersonState::SittingOnBedEdge, walker, mover, robot: ([robot_x, 1.0], 0.0), carer: None }
    }

    /// The recorded hitch is vigil-hw's as the nights were recorded with it: the insertion and
    /// the seated window as vigil-hw's hitch check printed them (`insertion 0.1103`, `seated
    /// window 0.0114`, on B42's tree, the last with the hitch), the capture band 45 mm a side at
    /// zero yaw (the mouth's half width less the tongue's) within the seat's 5° yaw play, and the
    /// push cap vigil_safety_check's "Push speed cap (walker on the hitch)" limit row, the f32 it
    /// held (0.10151810944080353).
    #[test]
    fn the_recorded_hitch_is_the_one_the_nights_were_recorded_with() {
        assert_eq!(format!("{:.4} {:.4}", recorded_hitch::insertion_m(), recorded_hitch::seated_window_m()), "0.1103 0.0114");
        assert!(recorded_hitch::captures(0.0, 0.0) && recorded_hitch::captures(0.0449, 0.0) && !recorded_hitch::captures(0.0451, 0.0));
        let play = 5f64.to_radians();
        assert!(recorded_hitch::captures(0.0, play * 0.99) && !recorded_hitch::captures(0.0, play * 1.01));
        assert_eq!(V_PUSH_M_S as f64, 0.10151810944080353);
    }

    #[test]
    fn a_hitch_insertion_that_only_goes_in_passes() {
        use vigil_world::world::HITCH_M;
        let entry = recorded_hitch::insertion_m() as f32;
        let (lat0, yaw0) = (0.01, 0.02);
        let mut frames = vec![hitched(0.0, 1.0, HITCH_M + entry, lat0, yaw0, None)];
        // The robot drives 0.01 m a frame; the funnel takes the offset out as it inserts.
        for k in 1..=5 {
            let left = 1.0 - k as f32 / 5.0;
            let x = 1.0 + 0.01 * k as f32;
            let along = HITCH_M + entry * left;
            frames.push(hitched(0.1 * k as f32, x, along, lat0 * left, yaw0 * left, Some(AidMover::Hitch)));
        }
        let found = walker_faults(&walker_recording(&frames), 0.30);
        assert_eq!(found, vec![], "{}", found.iter().map(|f| f.line()).collect::<Vec<_>>().join("\n"));
    }

    #[test]
    fn a_hitch_label_outside_the_funnel_fails() {
        use vigil_world::world::HITCH_M;
        // Labelled Hitch with the walker a metre to the robot's side.
        let a = hitched(0.0, 1.0, HITCH_M + 0.05, 0.0, 0.0, None);
        let b = hitched(0.1, 1.0, HITCH_M + 0.05, 1.0, 0.0, Some(AidMover::Hitch));
        let found = walker_faults(&walker_recording(&[a, b]), 0.30);
        assert!(found.iter().any(|f| f.rule.contains("outside the capture limits") || f.rule.contains("outside the funnel")), "{found:?}");
    }

    #[test]
    fn on_the_hitch_insertion_never_comes_back_out_and_couplings_start_from_rest() {
        use vigil_world::world::HITCH_M;
        let entry = recorded_hitch::insertion_m() as f32;
        let a = hitched(0.0, 1.0, HITCH_M + entry * 0.5, 0.0, 0.0, Some(AidMover::Hitch));
        let b = hitched(0.1, 1.0, HITCH_M + entry * 0.8, 0.0, 0.0, Some(AidMover::Hitch));
        let found = walker_faults(&walker_recording(&[a, b]), 0.30);
        assert!(found.iter().any(|f| f.rule.contains("came back out")), "{found:?}");
        // From the resident's hands straight onto the hitch: not from rest.
        let a = hitched(0.0, 1.0, HITCH_M + entry, 0.0, 0.0, Some(AidMover::Grip));
        let b = hitched(0.1, 1.0, HITCH_M + entry * 0.9, 0.0, 0.0, Some(AidMover::Hitch));
        let found = walker_faults(&walker_recording(&[a, b]), 0.30);
        assert!(found.iter().any(|f| f.rule.contains("not from rest")), "{found:?}");
    }

    #[test]
    fn a_robot_parked_in_a_walking_residents_way_is_a_fault() {
        use vigil_core::robot::RobotMode;
        // The joint night's apt-1: the robot waiting at (2.53, 1.83), the walker heading into it.
        let mut close = walker_recording(&[W { robot: ([2.53, 1.83], core::f32::consts::PI), ..carried(0.0, 1.55, Some(AidMover::Grip)) }]);
        close.frames[0].robot.mode = RobotMode::Waiting;
        close.frames[0].objects[0].position = [2.0, 1.85];
        let found = parked_robot_faults(&close);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].rule.contains("in the resident's way"));
        // The same frame with the robot on an errand, or clear of them: no fault.
        let mut errand = close.clone();
        errand.frames[0].robot.mode = RobotMode::Navigating;
        assert_eq!(parked_robot_faults(&errand), vec![]);
        let mut clear = close.clone();
        clear.frames[0].robot.position = [3.6, 1.2];
        assert_eq!(parked_robot_faults(&clear), vec![]);
    }

    #[test]
    fn the_apartment_number_comes_from_the_recording_id() {
        assert_eq!(apartment_number(&recording(&[])), Some(1));
    }

    /// The fixture's resident still, its frames given the bathroom door at
    /// `angles` (10 Hz) from `start_s`, each frame stamped as the world
    /// stamps it (vigil-world `World::tick_time`: its physics step count
    /// times dt = 0.01 s, in f32).
    fn door_recording(start_s: f32, angles: &[f32]) -> Recording {
        let first_step = (start_s / 0.01).round() as u32;
        let track: Vec<(f32, [f32; 2], PersonState)> =
            (0..angles.len() as u32).map(|i| ((first_step + 10 * i) as f32 * 0.01, [1.15, 2.75], PersonState::LyingInBed)).collect();
        let mut rec = recording(&track);
        for (f, a) in rec.frames.iter_mut().zip(angles) {
            f.doors = vec![vigil_contract::DoorFrame { id: "door-bath".into(), open_rad: *a }];
        }
        rec
    }

    /// The door rule: the BathDoor closing at its rate and standing still
    /// pass; a door that jumps (here open to closed in one frame), or turns
    /// even a hair faster than the rate, is a fault; a frame without the door
    /// is not compared.
    #[test]
    fn a_door_at_its_rate_passes_and_a_door_that_jumps_is_found() {
        use crate::door::{BathDoor, DOOR_RATE_RAD_S};
        let mut door = BathDoor::new();
        let mut angles = vec![door.open_rad()];
        for _ in 0..30 {
            door.step(Some(0.0), false, 0.1);
            angles.push(door.open_rad());
        }
        assert_eq!(*angles.last().unwrap(), 0.0, "closed within the 3 s");
        assert!(door_faults(&door_recording(0.0, &angles)).is_empty());
        let jump = door_faults(&door_recording(0.0, &[core::f32::consts::FRAC_PI_2, core::f32::consts::FRAC_PI_2, 0.0]));
        assert_eq!(jump.len(), 1, "{jump:?}");
        assert!((jump[0].t - 0.2).abs() < 1e-6 && jump[0].what == "door" && jump[0].line().contains("rad"), "{}", jump[0].line());
        let fast = door_faults(&door_recording(0.0, &[1.0, 1.0 - DOOR_RATE_RAD_S * 0.1 - 1e-3]));
        assert_eq!(fast.len(), 1, "a hair over the rate");
        let mut gap = door_recording(0.0, &[1.5, 0.0, 0.0]);
        gap.frames[1].doors.clear();
        assert!(door_faults(&gap).is_empty(), "only frames that both list the door are compared");
    }

    /// Where the wing's night check flagged a door at its rate: apt-4's
    /// bathroom door from 133.4 s and apt-6's entry door from 327 s. There
    /// an f32 frame time resolves to 2^-16 s and 2^-15 s, so two frames
    /// 0.1 s apart can read 0.09999 s and 0.09998 s apart.
    const LATE_STARTS_S: [f32; 2] = [133.4, 327.0];

    /// The BathDoor closing from open at its rate, as the wing steps it
    /// (0.01 s steps), one angle per 0.1 s frame for 2 s.
    fn closing_at_its_rate() -> Vec<f32> {
        use crate::door::BathDoor;
        let mut door = BathDoor::new();
        let mut angles = vec![door.open_rad()];
        for _ in 0..20 {
            for _ in 0..10 {
                door.step(Some(0.0), false, 0.01);
            }
            angles.push(door.open_rad());
        }
        assert_eq!(*angles.last().unwrap(), 0.0, "closed within the 2 s");
        angles
    }

    /// A door at exactly its rate passes at the late frame times, where the
    /// frames' f32 stamps read some of them under 0.1 s apart.
    #[test]
    fn a_door_at_its_rate_passes_at_late_frame_times() {
        for start_s in LATE_STARTS_S {
            let rec = door_recording(start_s, &closing_at_its_rate());
            assert!(rec.frames.windows(2).any(|w| w[1].t - w[0].t < 0.1 - 1e-6), "at {start_s} s no frames read under 0.1 s apart");
            let found = door_faults(&rec);
            assert!(found.is_empty(), "at {start_s} s:\n{}", found.iter().map(|f| f.line()).collect::<Vec<_>>().join("\n"));
        }
    }

    /// At the same late frame times, a door 1e-3 rad over its rate in every
    /// frame is still found in every frame.
    #[test]
    fn a_door_a_hair_over_its_rate_is_found_at_late_frame_times() {
        use crate::door::DOOR_RATE_RAD_S;
        let angles: Vec<f32> = (0..15).map(|i| core::f32::consts::FRAC_PI_2 - (DOOR_RATE_RAD_S * 0.1 + 1e-3) * i as f32).collect();
        for start_s in LATE_STARTS_S {
            let fast = door_faults(&door_recording(start_s, &angles));
            assert_eq!(fast.len(), angles.len() - 1, "at {start_s} s: {fast:?}");
        }
    }

    /// At a day's frame times (t ≈ 86,400 s, an f32 time resolves to 2^-7 s)
    /// a door at 1.5 times its rate is still found in every frame, and one at
    /// its rate passes.
    #[test]
    fn a_door_at_one_and_a_half_times_its_rate_is_found_at_a_days_frame_times() {
        use crate::door::DOOR_RATE_RAD_S;
        let fast: Vec<f32> = (0..10).map(|i| core::f32::consts::FRAC_PI_2 - 1.5 * DOOR_RATE_RAD_S * 0.1 * i as f32).collect();
        let found = door_faults(&door_recording(86_400.0, &fast));
        assert_eq!(found.len(), fast.len() - 1, "{found:?}");
        let found = door_faults(&door_recording(86_400.0, &closing_at_its_rate()));
        assert!(found.is_empty(), "{}", found.iter().map(|f| f.line()).collect::<Vec<_>>().join("\n"));
    }
}
