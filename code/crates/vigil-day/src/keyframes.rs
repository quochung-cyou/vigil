//! Change-gated keyframes: a long 10 Hz recording reduced to the frames the
//! website needs to replay it within stated tolerances.
//!
//! The website blends consecutive frames (web/src/data/timeline/interpolate.ts):
//! continuous values are interpolated linearly (headings on the shortest
//! arc, clip times unwrapped), discrete values hold the earlier frame's value.
//! The encoder keeps a frame exactly when dropping it would let that blend
//! leave the tolerance tube of some dropped frame, so replaying the kept
//! frames reproduces every source frame:
//! - every continuous channel (door angles among them) within its tolerance (`Tolerances`), checked
//!   for every dropped frame against the line between the kept frames
//!   around it (the exact tube test of swinging-door compression);
//! - every discrete value exactly: a frame whose discrete signature differs
//!   from the previous frame is kept together with that previous frame, so
//!   a change (and any clip fading in or out) happens over one source step;
//! - no person, object or the robot moves more than `max_step_m`, and no
//!   heading turns more than `max_turn_rad`, between kept frames, so the
//!   website's teleport guard (1 m) and its shortest-arc headings never
//!   misread a gap.
//!
//! LiDAR scans are dropped by default. With `keeping_scans()` every frame
//! that carries a scan is kept exactly, scan included (the site's apartment
//! recordings: the robot's LiDAR layer), and the tube still holds for the
//! frames dropped around it. The encoder is online: push frames as the
//! engine makes them, never holding the run. It is deterministic: equal
//! frames and tolerances give equal keyframes.

use std::f64::consts::PI;
use vigil_contract::{BodyPose, PersonFrame, RobotState, WorldFrame};

/// Tube half-widths per channel kind, and the gap limits [D]: chosen so
/// the replay is indistinguishable at the Day page's scale (an apartment
/// about 8 m across on screen) while still poses cost nothing.
#[derive(Clone, Copy, Debug)]
pub struct Tolerances {
    /// Positions (people, robot, objects) per axis, metres.
    pub position_m: f64,
    /// Headings and head pitch, radians.
    pub angle_rad: f64,
    /// Support heights, neck extension, metres.
    pub height_m: f64,
    /// Clip times, seconds (unwrapped by vigil-body).
    pub clip_time_s: f64,
    /// Clip weights, 0..1.
    pub weight: f64,
    /// Bone override quaternion components.
    pub quat: f64,
    /// Breathing excursions (rib cage, abdomen), metres.
    pub breath_m: f64,
    /// The figure's uniform scale (stature over the character's height).
    pub figure_scale: f64,
    /// Robot speed m/s, battery %, room light 0..1.
    pub speed_m_s: f64,
    pub battery_pct: f64,
    pub light: f64,
    /// Largest move between kept frames, metres (half the web's 1 m teleport guard).
    pub max_step_m: f64,
    /// Largest turn between kept frames, radians (well inside the shortest arc).
    pub max_turn_rad: f64,
}

impl Default for Tolerances {
    fn default() -> Self {
        Tolerances {
            position_m: 0.01,
            angle_rad: 1f64.to_radians(),
            height_m: 0.01,
            clip_time_s: 0.02,
            weight: 0.02,
            // A component change of 0.009 is about 1° of rotation.
            quat: 0.009,
            // Breathing (about 5 mm of chest excursion) is below these: a
            // day played at minutes per second shows no breaths.
            breath_m: 0.01,
            // 0.5 % of stature: about 8 mm for a 1.7 m resident.
            figure_scale: 0.005,
            speed_m_s: 0.05,
            battery_pct: 0.5,
            light: 0.02,
            max_step_m: 0.5,
            max_turn_rad: PI / 2.0,
        }
    }
}

impl Tolerances {
    /// The values as (name, value, unit) for the day file's provenance.
    pub fn listed(&self) -> Vec<(&'static str, f64, &'static str)> {
        vec![
            ("position", self.position_m, "m"),
            ("heading", self.angle_rad.to_degrees(), "deg"),
            ("height", self.height_m, "m"),
            ("clip time", self.clip_time_s, "s"),
            ("clip weight", self.weight, ""),
            ("bone rotation component", self.quat, ""),
            ("breathing excursion", self.breath_m, "m"),
            ("figure scale", self.figure_scale, ""),
            ("robot speed", self.speed_m_s, "m/s"),
            ("battery", self.battery_pct, "%"),
            ("room light", self.light, ""),
            ("largest move between kept frames", self.max_step_m, "m"),
            ("largest turn between kept frames", self.max_turn_rad.to_degrees(), "deg"),
        ]
    }
}

/// One continuous channel's value and tube half-width. Angles carry their
/// raw value; the encoder measures them on the shortest arc from the anchor.
#[derive(Clone, Copy, Debug)]
struct Sample {
    v: f64,
    tol: f64,
    angle: bool,
}

/// Shortest signed angle from `a` to `b`, (-π, π].
fn arc(a: f64, b: f64) -> f64 {
    let mut d = (b - a) % (2.0 * PI);
    if d > PI {
        d -= 2.0 * PI
    } else if d <= -PI {
        d += 2.0 * PI
    }
    d
}

fn push_body(out: &mut Vec<Sample>, b: &BodyPose, tol: &Tolerances) {
    out.push(Sample { v: b.yaw_rad as f64, tol: tol.angle_rad, angle: true });
    for l in &b.layers {
        out.push(Sample { v: l.time_s as f64, tol: tol.clip_time_s, angle: false });
        out.push(Sample { v: l.weight as f64, tol: tol.weight, angle: false });
    }
    for o in &b.overrides {
        for c in o.rotation {
            out.push(Sample { v: c as f64, tol: tol.quat, angle: false });
        }
    }
    out.push(Sample { v: b.breath_chest_m as f64, tol: tol.breath_m, angle: false });
    out.push(Sample { v: b.breath_abdomen_m as f64, tol: tol.breath_m, angle: false });
    out.push(Sample { v: b.scale as f64, tol: tol.figure_scale, angle: false });
}

fn push_person(out: &mut Vec<Sample>, p: &PersonFrame, tol: &Tolerances) {
    out.push(Sample { v: p.position[0] as f64, tol: tol.position_m, angle: false });
    out.push(Sample { v: p.position[1] as f64, tol: tol.position_m, angle: false });
    out.push(Sample { v: p.yaw_rad as f64, tol: tol.angle_rad, angle: true });
    out.push(Sample { v: p.support_height_m as f64, tol: tol.height_m, angle: false });
    out.push(Sample { v: p.breath_m as f64, tol: tol.breath_m, angle: false });
    if let Some(b) = &p.body {
        push_body(out, b, tol);
    }
}

fn push_robot(out: &mut Vec<Sample>, r: &RobotState, tol: &Tolerances) {
    out.push(Sample { v: r.position[0] as f64, tol: tol.position_m, angle: false });
    out.push(Sample { v: r.position[1] as f64, tol: tol.position_m, angle: false });
    out.push(Sample { v: r.yaw_rad as f64, tol: tol.angle_rad, angle: true });
    out.push(Sample { v: r.linear_speed_m_s as f64, tol: tol.speed_m_s, angle: false });
    out.push(Sample { v: r.neck_m as f64, tol: tol.height_m, angle: false });
    out.push(Sample { v: r.head_pitch_rad as f64, tol: tol.angle_rad, angle: false });
    out.push(Sample { v: r.battery_pct as f64, tol: tol.battery_pct, angle: false });
}

/// Every continuous channel of a frame, in a fixed order for a fixed signature.
fn samples(f: &WorldFrame, tol: &Tolerances) -> Vec<Sample> {
    let mut out = Vec::with_capacity(64);
    for p in &f.people {
        push_person(&mut out, p, tol);
    }
    push_robot(&mut out, &f.robot, tol);
    for o in &f.objects {
        out.push(Sample { v: o.position[0] as f64, tol: tol.position_m, angle: false });
        out.push(Sample { v: o.position[1] as f64, tol: tol.position_m, angle: false });
        out.push(Sample { v: o.yaw_rad as f64, tol: tol.angle_rad, angle: true });
    }
    // A door's opening angle, 0..π/2: a heading's tolerance, blended linearly (it never wraps).
    for d in &f.doors {
        out.push(Sample { v: d.open_rad as f64, tol: tol.angle_rad, angle: false });
    }
    out.push(Sample { v: f.room_light as f64, tol: tol.light, angle: false });
    out
}

/// Everything the website holds rather than blends, as one comparable value.
fn signature(f: &WorldFrame) -> String {
    let mut s = String::with_capacity(256);
    for p in &f.people {
        s.push_str(&format!("{}|{:?}|{:?}|{:?};", p.id, p.role, p.posture, p.truth_state));
        if let Some(b) = &p.body {
            s.push_str(&b.character);
            for l in &b.layers {
                s.push(',');
                s.push_str(&l.clip);
            }
            for o in &b.overrides {
                s.push('/');
                s.push_str(&o.bone);
            }
        }
        s.push('#');
    }
    let r = &f.robot;
    s.push_str(&format!("{:?}|{:?}|{:?}|{}|", r.mode, r.light, r.towing, r.shutter_open));
    for q in &r.path {
        s.push_str(&format!("{:.3},{:.3};", q[0], q[1]));
    }
    for o in &f.objects {
        s.push('@');
        s.push_str(&o.id);
    }
    for d in &f.doors {
        s.push('%');
        s.push_str(&d.id);
    }
    s
}

/// Planar positions of every moving thing, for the gap limit.
fn positions(f: &WorldFrame) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = f.people.iter().map(|p| [p.position[0] as f64, p.position[1] as f64]).collect();
    out.push([f.robot.position[0] as f64, f.robot.position[1] as f64]);
    out.extend(f.objects.iter().map(|o| [o.position[0] as f64, o.position[1] as f64]));
    out
}

/// The frame as stored: without its LiDAR scan unless scans are kept.
fn stored(f: &WorldFrame, keep_scans: bool) -> WorldFrame {
    let mut f = f.clone();
    if !keep_scans {
        f.robot.lidar.clear();
    }
    f
}

/// Allowed slope range of one channel since the anchor.
#[derive(Clone, Copy, Debug)]
struct Door {
    lo: f64,
    hi: f64,
}

/// Online keyframe encoder (see the module comment).
pub struct KeyframeEncoder {
    tol: Tolerances,
    kept: Vec<WorldFrame>,
    /// The last kept frame, its time, channels, signature and positions.
    anchor: Option<(f64, Vec<Sample>, String, Vec<[f64; 2]>)>,
    /// Slope limits from the frames dropped since the anchor.
    doors: Vec<Door>,
    /// The previous source frame (the last acceptable segment end).
    prev: Option<(WorldFrame, Vec<Sample>, String)>,
    pushed: u64,
    /// Keep every frame carrying a LiDAR scan, scan included.
    keep_scans: bool,
}

impl KeyframeEncoder {
    pub fn new(tol: Tolerances) -> Self {
        KeyframeEncoder {
            tol,
            kept: Vec::new(),
            anchor: None,
            doors: Vec::new(),
            prev: None,
            pushed: 0,
            keep_scans: false,
        }
    }

    /// Keep every frame that carries a LiDAR scan exactly, with its scan.
    pub fn keeping_scans(mut self) -> Self {
        self.keep_scans = true;
        self
    }

    pub fn tolerances(&self) -> &Tolerances {
        &self.tol
    }

    /// Source frames pushed so far.
    pub fn pushed(&self) -> u64 {
        self.pushed
    }

    fn keep(&mut self, f: &WorldFrame, s: Vec<Sample>, sig: String) {
        let pos = positions(f);
        self.anchor = Some((f.t as f64, s, sig, pos));
        self.doors.clear();
        self.kept.push(stored(f, self.keep_scans));
    }

    /// Whether the line from the anchor to `(t, s)` stays inside every
    /// dropped frame's tube, and the gap limits hold.
    fn acceptable(&self, t: f64, s: &[Sample], f: &WorldFrame) -> bool {
        let Some((t0, a, _, apos)) = &self.anchor else { return true };
        let dt = t - t0;
        if dt <= 0.0 {
            return true;
        }
        for (i, (x, x0)) in s.iter().zip(a.iter()).enumerate() {
            let d = if x.angle { arc(x0.v, x.v) } else { x.v - x0.v };
            if x.angle && d.abs() > self.tol.max_turn_rad {
                return false;
            }
            let slope = d / dt;
            if let Some(door) = self.doors.get(i) {
                if slope < door.lo || slope > door.hi {
                    return false;
                }
            }
        }
        positions(f).iter().zip(apos.iter()).all(|(p, q)| (p[0] - q[0]).hypot(p[1] - q[1]) <= self.tol.max_step_m)
    }

    /// Narrow the doors with a frame that is now dropped (an interior point).
    fn narrow(&mut self, t: f64, s: &[Sample]) {
        let Some((t0, a, _, _)) = &self.anchor else { return };
        let dt = t - t0;
        if dt <= 0.0 {
            return;
        }
        if self.doors.len() != s.len() {
            self.doors = vec![Door { lo: f64::NEG_INFINITY, hi: f64::INFINITY }; s.len()];
        }
        for (i, (x, x0)) in s.iter().zip(a.iter()).enumerate() {
            let d = if x.angle { arc(x0.v, x.v) } else { x.v - x0.v };
            let door = &mut self.doors[i];
            door.lo = door.lo.max((d - x.tol) / dt);
            door.hi = door.hi.min((d + x.tol) / dt);
        }
    }

    pub fn push(&mut self, f: &WorldFrame) {
        self.pushed += 1;
        let t = f.t as f64;
        let s = samples(f, &self.tol);
        let sig = signature(f);
        if self.anchor.is_none() {
            self.keep(f, s.clone(), sig.clone());
            self.prev = Some((f.clone(), s, sig));
            return;
        }
        // A discrete change: keep the frame before it (if dropped so far) and this one.
        let changed = self.prev.as_ref().map(|(_, _, ps)| *ps != sig).unwrap_or(false);
        if changed {
            if let Some((pf, ps, psig)) = self.prev.take() {
                if self.kept.last().map(|k| k.t) != Some(pf.t) {
                    self.keep(&pf, ps, psig);
                }
            }
            self.keep(f, s.clone(), sig.clone());
            self.prev = Some((f.clone(), s, sig));
            return;
        }
        // If this frame ends the segment, the previous frame is an interior
        // (dropped) point: its tube narrows the doors before the test.
        let prev = self.prev.take();
        if let Some((pf, ps, _)) = &prev {
            if self.kept.last().map(|k| k.t) != Some(pf.t) {
                self.narrow(pf.t as f64, ps);
            }
        }
        if self.keep_scans && !f.robot.lidar.is_empty() {
            // A scan frame is kept; the segment ending at it must still hold
            // the tube, else the previous frame ends the one before.
            if !self.acceptable(t, &s, f) {
                if let Some((pf, ps, psig)) = prev {
                    if self.kept.last().map(|k| k.t) != Some(pf.t) {
                        self.keep(&pf, ps, psig);
                    }
                }
            }
            self.keep(f, s.clone(), sig.clone());
            self.prev = Some((f.clone(), s, sig));
            return;
        }
        if !self.acceptable(t, &s, f) {
            // The previous frame was the last acceptable end of this segment.
            if let Some((pf, ps, psig)) = prev {
                if self.kept.last().map(|k| k.t) != Some(pf.t) {
                    self.keep(&pf, ps, psig);
                }
            }
            if !self.acceptable(t, &s, f) {
                // Even one step from the new anchor is too far: keep this frame too.
                self.keep(f, s.clone(), sig.clone());
            }
        }
        self.prev = Some((f.clone(), s, sig));
    }

    /// The kept frames, ending with the last source frame.
    pub fn finish(mut self) -> Vec<WorldFrame> {
        if let Some((pf, _, _)) = self.prev.take() {
            if self.kept.last().map(|k| k.t) != Some(pf.t) {
                self.kept.push(stored(&pf, self.keep_scans));
            }
        }
        self.kept
    }
}

/// Keyframes of a whole frame list.
pub fn encode(frames: &[WorldFrame], tol: Tolerances) -> Vec<WorldFrame> {
    let mut e = KeyframeEncoder::new(tol);
    for f in frames {
        e.push(f);
    }
    e.finish()
}

/// The website's blend of two frames at `t` for the channels the encoder
/// checks (shortest-arc headings, linear otherwise), and the largest tube
/// violation over all source frames: the check the tests and `--check` run.
pub fn worst_violation(source: &[WorldFrame], kept: &[WorldFrame], tol: &Tolerances) -> f64 {
    let mut worst: f64 = 0.0;
    let mut k = 0usize;
    for f in source {
        while k + 1 < kept.len() && kept[k + 1].t <= f.t {
            k += 1;
        }
        let a = &kept[k];
        let Some(b) = kept.get(k + 1) else {
            continue;
        };
        if f.t == a.t {
            continue;
        }
        if signature(f) != signature(a) {
            // A dropped frame whose discrete values differ from the held ones.
            return f64::INFINITY;
        }
        let (sa, sb, sf) = (samples(a, tol), samples(b, tol), samples(f, tol));
        if sa.len() != sf.len() || sb.len() != sf.len() {
            return f64::INFINITY;
        }
        let alpha = ((f.t - a.t) / (b.t - a.t)) as f64;
        for ((x0, x1), x) in sa.iter().zip(sb.iter()).zip(sf.iter()) {
            let blended_err = if x.angle {
                arc(x0.v + arc(x0.v, x1.v) * alpha, x.v)
            } else {
                x.v - (x0.v + (x1.v - x0.v) * alpha)
            };
            worst = worst.max(blended_err.abs() / x.tol);
        }
    }
    worst
}

#[cfg(test)]
mod tests {
    use super::*;
    use vigil_contract::{LightMode, Posture, RobotMode};
    use vigil_core::state::{PersonState, Role};

    fn robot(x: f32) -> RobotState {
        RobotState {
            position: [x, 1.0],
            yaw_rad: 0.0,
            linear_speed_m_s: 0.0,
            neck_m: 0.0,
            head_pitch_rad: 0.0,
            mode: RobotMode::Docked,
            light: LightMode::Off,
            path: vec![],
            battery_pct: 90.0,
            towing: None,
            shutter_open: false,
            lidar: vec![1, 2, 3],
        }
    }

    fn person(x: f32, posture: Posture, state: PersonState) -> PersonFrame {
        PersonFrame {
            id: "resident-1".into(),
            role: Role::Resident,
            position: [x, 2.0],
            yaw_rad: 3.1,
            support_height_m: 0.5,
            posture,
            truth_state: state,
            breath_m: 0.0,
            breath_abdomen_m: 0.0,
            lying_side: Default::default(),
            duvet: Default::default(),
            body: None,
        }
    }

    /// 60 s still in bed, a 10 s walk at 0.5 m/s, 60 s still again, at 10 Hz.
    fn scene() -> Vec<WorldFrame> {
        let mut out = Vec::new();
        for i in 0..1300 {
            let t = i as f32 * 0.1;
            let (x, posture, state) = if t < 60.0 {
                (1.0, Posture::Lying, PersonState::LyingInBed)
            } else if t < 70.0 {
                (1.0 + (t - 60.0) * 0.5, Posture::Walking, PersonState::Walking)
            } else {
                (6.0, Posture::Standing, PersonState::Standing)
            };
            let mut p = person(x, posture, state);
            p.breath_m = 0.004 * (t * 1.5).sin();
            out.push(WorldFrame { t, people: vec![p], robot: robot(0.5), objects: vec![], room_light: 0.0, doors: vec![] });
        }
        out
    }

    #[test]
    fn keeps_few_frames_and_replays_within_tolerance() {
        let src = scene();
        let tol = Tolerances::default();
        let kept = encode(&src, tol);
        assert!(kept.len() < 60, "{} kept of {}", kept.len(), src.len());
        assert_eq!(kept.first().unwrap().t, 0.0);
        assert_eq!(kept.last().unwrap().t, src.last().unwrap().t);
        let worst = worst_violation(&src, &kept, &tol);
        assert!(worst <= 1.0 + 1e-6, "worst tube violation {worst}");
        assert!(kept.iter().all(|f| f.robot.lidar.is_empty()), "scans dropped");
    }

    /// The scene with the robot driving out between 80 s and 100 s, scanning
    /// every 10th frame (1 Hz) while out and never while docked.
    fn scene_with_scans() -> Vec<WorldFrame> {
        scene()
            .into_iter()
            .enumerate()
            .map(|(i, mut f)| {
                let out = (80.0..100.0).contains(&f.t);
                f.robot.position[0] = if out { 0.5 + (f.t - 80.0) * 0.1 } else { 0.5 };
                f.robot.lidar = if out && i % 10 == 0 { vec![7, 8, i as u16] } else { vec![] };
                f
            })
            .collect()
    }

    #[test]
    fn keeping_scans_keeps_every_scan_frame_exactly_and_the_tube() {
        let src = scene_with_scans();
        let tol = Tolerances::default();
        let mut e = KeyframeEncoder::new(tol).keeping_scans();
        for f in &src {
            e.push(f);
        }
        let kept = e.finish();
        let scans: Vec<&WorldFrame> = src.iter().filter(|f| !f.robot.lidar.is_empty()).collect();
        assert_eq!(scans.len(), 20);
        for s in &scans {
            let k = kept.iter().find(|k| k.t == s.t).unwrap_or_else(|| panic!("scan frame {} dropped", s.t));
            assert_eq!(k.robot.lidar, s.robot.lidar, "scan at {}", s.t);
        }
        assert!(worst_violation(&src, &kept, &tol) <= 1.0 + 1e-6);
        // Still far fewer frames than the source; without the option, no scan survives.
        assert!(kept.len() < src.len() / 3, "{} kept of {}", kept.len(), src.len());
        assert!(encode(&src, tol).iter().all(|f| f.robot.lidar.is_empty()));
    }

    #[test]
    fn equal_input_gives_equal_keyframes() {
        let src = scene_with_scans();
        let a = serde_json::to_vec(&encode(&src, Tolerances::default())).unwrap();
        let b = serde_json::to_vec(&encode(&src, Tolerances::default())).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn keeps_both_sides_of_every_discrete_change() {
        let src = scene();
        let kept = encode(&src, Tolerances::default());
        for w in src.windows(2) {
            if signature(&w[0]) != signature(&w[1]) {
                assert!(kept.iter().any(|k| k.t == w[0].t), "before the change at {}", w[1].t);
                assert!(kept.iter().any(|k| k.t == w[1].t), "the change at {}", w[1].t);
            }
        }
    }

    #[test]
    fn never_moves_further_than_the_gap_limit_between_kept_frames() {
        let src = scene();
        let tol = Tolerances::default();
        let kept = encode(&src, tol);
        for w in kept.windows(2) {
            let d = (w[1].people[0].position[0] - w[0].people[0].position[0]).abs() as f64;
            assert!(d <= tol.max_step_m + 1e-6, "{d} m between {} and {}", w[0].t, w[1].t);
        }
    }

    /// Apartment 1's night as the home run recorded it (10 Hz engine frames,
    /// fixtures::APARTMENT_NIGHT): every frame replays within tolerance, and
    /// still stretches cost almost nothing.
    #[test]
    fn the_apartment_night_replays_within_tolerance() {
        use vigil_contract::fixtures;
        let path = fixtures::path(env!("CARGO_MANIFEST_DIR"), fixtures::APARTMENT_NIGHT);
        let rec = fixtures::read_recording(&path).unwrap_or_else(|e| panic!("{e}: the committed night fixture"));
        let tol = Tolerances::default();
        let kept = encode(&rec.frames, tol);
        let worst = worst_violation(&rec.frames, &kept, &tol);
        assert!(worst <= 1.0 + 1e-6, "worst tube violation {worst}");
        assert_eq!(kept.first().map(|f| f.t), rec.frames.first().map(|f| f.t));
        assert_eq!(kept.last().map(|f| f.t), rec.frames.last().map(|f| f.t));
        assert!(kept.len() < rec.frames.len(), "{} of {} kept", kept.len(), rec.frames.len());
        eprintln!("{}: {} keyframes of {} frames", rec.meta.id, kept.len(), rec.frames.len());
    }

    /// The scene with the bathroom door open, closing over 1.5 s from 20 s
    /// and opening again from 40 s: the door's swing is kept within the
    /// angle tolerance, and while it stands still it costs no frames.
    #[test]
    fn a_door_swing_replays_within_tolerance() {
        let swing = |t: f32| {
            let rate = core::f32::consts::FRAC_PI_2 / 1.5;
            let open = core::f32::consts::FRAC_PI_2;
            (open - rate * (t - 20.0).clamp(0.0, 1.5) + rate * (t - 40.0).clamp(0.0, 1.5)).clamp(0.0, open)
        };
        let with_door: Vec<WorldFrame> = scene()
            .into_iter()
            .map(|mut f| {
                f.doors = vec![vigil_contract::DoorFrame { id: "door-bath".into(), open_rad: swing(f.t) }];
                f
            })
            .collect();
        let tol = Tolerances::default();
        let kept = encode(&with_door, tol);
        assert!(worst_violation(&with_door, &kept, &tol) <= 1.0 + 1e-6);
        let without = encode(&scene(), tol).len();
        assert!(kept.len() > without && kept.len() < without + 20, "{} kept, {without} without the door", kept.len());
        assert!(kept.iter().any(|f| f.doors[0].open_rad < 1e-3), "the closed door is kept");
    }

    #[test]
    fn headings_cross_the_seam_on_the_shortest_arc() {
        let mut src = Vec::new();
        for i in 0..200 {
            let t = i as f32 * 0.1;
            let mut p = person(1.0, Posture::Standing, PersonState::Standing);
            // Turning slowly through ±π.
            p.yaw_rad = (3.0 + 0.01 * i as f32 + std::f32::consts::PI) % (2.0 * std::f32::consts::PI) - std::f32::consts::PI;
            src.push(WorldFrame { t, people: vec![p], robot: robot(0.5), objects: vec![], room_light: 0.0, doors: vec![] });
        }
        let tol = Tolerances::default();
        let kept = encode(&src, tol);
        assert!(worst_violation(&src, &kept, &tol) <= 1.0 + 1e-6);
        assert!(kept.len() < 20, "{}", kept.len());
    }
}
