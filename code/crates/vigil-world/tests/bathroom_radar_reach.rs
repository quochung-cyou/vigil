//! M4: is a resident's chest in the en-suite bathroom within reach of a
//! breathing radar? The answer decides whether the radar needs wall loss.
//!
//! Why it is asked: a resident in the bathroom used to be hidden from every
//! sensor by a `visible: false` flag. That shortcut is gone, and the World's
//! radar scene has no walls (radar_link.rs `WorldRadarScene`; world.rs
//! `step_radar` sets `person_present: r.inside`), so a chest in the bathroom
//! now scatters to both breathing radars with no wall loss. This measures
//! whether such an echo can reach either radar's range window, along which
//! straight path (the bathroom door's gap or the wall w-bed-east), and what
//! the wall would take off where the path crosses it.
//!
//! The frame is one apartment's: `apartment::build()` (the en-suite of N-07,
//! placement B) and, for the N-07 record, the apartment before it and the
//! rejected placement A1 (`apartment::n07`). Every apartment of
//! the home is a rigid transform of it (vigil-wing placement.rs: a rotation
//! and a translation, no mirroring), and each World runs its radars in its
//! apartment's frame with its own resident only, so distances, angles and
//! wall crossings are the same in all of them.
//!
//! - Chests come from the World's own torso model
//!   (`resident::body_points::torso`, the points `WorldRadarScene` scatters
//!   from): (a) seated on the toilet, (b) standing at the basin, (c) standing
//!   anywhere and (d) lying on the floor anywhere (a fall: `Posture::OnFloor`,
//!   support 0, as the resident falls; the torso model puts `Lying` at the
//!   same points). (c) and (d) take the pelvis on a 5 cm grid over the
//!   bathroom polygon, at least `BODY_RADIUS_M` from walls and furniture (the
//!   raw map inflated by it, as the wing's people map), at 8 yaws, and keep
//!   a body whose chest is in the bathroom and not inside a wall or fixture.
//! - The ceiling radar sits at its commissioned mount
//!   (`commissioned_ceiling_radar`) with the World's configuration and lens.
//!   The robot's head radar is taken from every place the robot centre can be
//!   in the bedroom (5 cm grid, at least the base radius from walls and
//!   furniture, connected to the dock), posed by
//!   `vigil_optics::rig::head_radar_pose` at the responding neck, facing the
//!   chest and pitched as the mission aims at a person reported there
//!   (`head_radar_view`, clamped to the head's limit), and never closer to
//!   the person's pelvis or chest than the robot's and the person's body
//!   radii (vigil-wing give_way `contact_m`). The head radar measures only
//!   during a fall response with the resident perceived on the floor, aimed
//!   at the room node's reported position (vigil-robot mission.rs
//!   `head_radar_aim`); these are the places it could measure from.
//! - A window's reach: the radar sim (vigil-sim `RadarSim::frame`) spreads an
//!   echo at range R over the range points d as the Gaussian amplitude
//!   exp(−x²/2), x = (d − R)/σ, whose power FWHM is the profile's radial
//!   resolution: σ = FWHM/(2√ln 2) (profile 3: 89 mm, σ = 53.4 mm). The
//!   World's channels drop the terms beyond 8 σ (`RadarChannel::new`), so an
//!   echo enters the window from at most 8 σ beyond its last point. Mirror
//!   paths (the image method) are never shorter than the direct one, so the
//!   direct range bounds every path.
//! - Paths: the straight line from the radar to the chest against every wall
//!   slab of the layout (centre line ± half the thickness) and its door
//!   openings. Through the door gap (door-bath in w-bed-east, x 4.44–4.56 m,
//!   z 0–2.05 m, its span along the wall the layout's opening) nothing is in
//!   the way: the layout has no door leaf (a leaf
//!   would be a separate case). "no wall": the head is already in the
//!   doorway. Through solid wall, the loss below applies.
//!
//! Wall loss where a path crosses solid wall, from Recommendation ITU-R
//! P.2040-4 (09/2025), the edition in force (itu.int/rec/R-REC-P.2040; the
//! official PDF pinned in tools/scene/SHA256SUMS, sha256 f2b73e14…023e3), at
//! the radar's carrier, vigil-core `CARRIER_HZ` (60.5 GHz):
//! - The wall's construction is the layout's (`Wall::construction`, by its
//!   function: docs/RESIDENTS.md, "Wall construction"; a layout with a wall
//!   that states none is refused), built into radio layers by vigil-scene
//!   shell.rs: w-bed-east, 0.12 m, a suite-internal stud partition, is
//!   12.5 mm board | 95 mm air | 12.5 mm board, each board the scene
//!   material `wall_paint_plasterboard`,
//!   whose radio entry is P.2040 class "Plasterboard" (assets/scene
//!   manifest.json, rows read from the PDF by tools/scene/p2040.py).
//! - Table 3, "Examples of material properties", the row covering 60.5 GHz,
//!   verbatim: "Plasterboard 2.73 0 0.0085 0.9395 1-100" (a, b, c, d,
//!   frequency range in GHz), with eq. (57) ε′r = a·f^b and eq. (58) σ = c·f^d,
//!   f in GHz, σ in S/m; eq. (59) ε″r = 17.98σ/f; eq. (10) εrc = ε′r − jε″r.
//!   At 60.5 GHz: ε′r = 2.73, σ = 0.0085·60.5^0.9395 = 0.401 S/m,
//!   ε″r = 0.119.
//! - §2.2.2.1, "General method for a multi-layer slab", eqs. (39)–(42b): the
//!   slab in air (layers 0 and N + 1, permittivity 1, width 0), the Fresnel
//!   coefficients rTE(n), rTM(n) of each interface (40a, 40b) with
//!   γn = k0·√(εrcn − sin²θ0) (41a), the slab reflection Rp(n) from n = N
//!   down to 0 with Rp(N + 1) = 0 (39), and the E-field transmission
//!   coefficient Tp (42b). The one-way loss is −20·log10|Tp|. The N = 1 case
//!   is checked against §2.2.2.2's simplified single-layer method (43a, 43b,
//!   44), and a lossless slab against conservation of energy.
//! - The radar's polarisation: its E-plane vector (vigil-sim `RadarPose`,
//!   E-plane vertical [D]) projected across the ray splits into TE and TM;
//!   each crosses the wall out and back, and the point scatterer returns the
//!   field it gets [D]. The round-trip loss is −20·log10|cos²ψ·T²TE +
//!   sin²ψ·T²TM|, ψ the angle between that field and the TE direction.
//!
//! Asserted, by design: no bathroom torso point (chest or abdomen) of
//! (a)–(d), and no point of the bathroom's floor-to-ceiling volume, is
//! within the ceiling radar's window plus the cutoff; and the World's
//! ceiling channel gives bit-identical frames with any of those bodies in the
//! bathroom and with nobody there (a chest in bed, the control, changes
//! them). The test fails if the layout, the mount or the radar's
//! configuration ever change that. For the head radar only the numbers'
//! consistency is asserted; the numbers are printed:
//! `cargo test --release -p vigil-world --test bathroom_radar_reach -- --nocapture`.
//!
//! Whether the head radar's echoes from the bathroom take the wall's loss (or
//! a door leaf's) is the engineering review's decision. This test adds no loss to
//! the radar and changes no radar code.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::f64::consts::{LN_2, PI};
use std::ops::{Add, Div, Mul, Sub};

use vigil_contract::{Layout, LightMode, Opening, OpeningKind, Posture, RobotMode, RobotState, Room, Wall};
use vigil_core::radar::{ceiling_radar_config, head_radar_config, wavelength_m, RadarConfig, RadarFrame, CARRIER_HZ, CEILING_RADAR_RANGE_M, HEAD_RADAR_RANGE_M};
use vigil_nav::geom::dist;
use vigil_nodes::radar_dsp::RadarDspOut;
use vigil_optics::lens::CameraPose;
use vigil_optics::rig::{head_radar_pose, Mounts};
use vigil_robot::body::BodyTargets;
use vigil_robot::mission::{head_radar_view, HEAD_PITCH_LIMIT_RAD};
use vigil_scene::{Radar, Scene};
use vigil_sim::radar::{Beam, RadarPose};
use vigil_sim::vec3::V3;
use vigil_world::apartment::{self, Apartment, TOILET_SEAT_M};
use vigil_world::breathing::BreathingState;
use vigil_world::radar_link::{ceiling_radar_beam, commissioned_ceiling_radar, room_mirrors, RadarChannel, RadarDspPort, WorldRadarScene};
use vigil_world::resident::body_points::{torso, TorsoPoints};

/// The World's radar channels skip an echo's terms more than this many
/// envelope widths from a range point (radar_link.rs `RadarChannel::new`
/// sets `envelope_cutoff_sigmas`).
const ENVELOPE_CUTOFF_SIGMAS: f64 = 8.0;
/// A resident's body radius, m: the people map's inflation (vigil-wing
/// give_way::BODY_RADIUS_M; apartment.rs's walking tests).
const BODY_RADIUS_M: f32 = 0.22;
/// Grid step over a room's floor, m.
const GRID_M: f32 = 0.05;
/// Yaws per grid point (every 45°).
const YAWS: usize = 8;
/// Noise seed of the frame comparison (both channels draw the same noise).
const SEED: u64 = 4;
/// ITU-R P.2040-4 eq. (59): ε″r = 17.98·σ/f, f in GHz.
const EPS_IMAG_PER_SIGMA_GHZ: f64 = 17.98;

fn base_radius_m() -> f32 {
    vigil_hw::RobotDesign::DEFAULT.base_radius as f32
}

/// The robot centre's least distance to a person's pelvis or chest: the
/// robot's base radius plus the person's body radius (vigil-wing give_way
/// `contact_m` without a walker).
fn contact_m() -> f32 {
    base_radius_m() + BODY_RADIUS_M
}

/// The radar sim's range envelope width for `cfg`, m: Gaussian amplitude
/// exp(−x²/2), x = (d − R)/σ, with the profile's radial resolution as its
/// power FWHM, so σ = FWHM/(2√ln 2) (vigil-sim `RadarSim::frame`).
fn envelope_sigma_m(cfg: &RadarConfig) -> f64 {
    cfg.profile.radial_resolution_fwhm_m() / (2.0 * LN_2.sqrt())
}

fn last_point_m(cfg: &RadarConfig) -> f64 {
    cfg.point_distance_m(cfg.num_points as usize - 1)
}

fn sim_v3(p: vigil_optics::geometry::V3) -> V3 {
    V3::new(p.x, p.y, p.z)
}

fn xy(p: V3) -> [f32; 2] {
    [p.x as f32, p.y as f32]
}

fn room<'a>(apt: &'a Apartment, id: &str) -> &'a Room {
    apt.layout.rooms.iter().find(|r| r.id == id).unwrap_or_else(|| panic!("the layout has no room {id}"))
}

fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let u = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - u * dx).hypot(p[1] - a[1] - u * dy)
}

/// Distance from `p` to the room's floor polygon, 0 on or inside it (its
/// edges belong to it: a doorway's line is in both rooms).
fn room_distance(r: &Room, p: [f32; 2]) -> f32 {
    let n = r.polygon.len();
    let edge = (0..n).map(|i| segment_distance(p, r.polygon[i], r.polygon[(i + 1) % n])).fold(f32::INFINITY, f32::min);
    if r.contains(p) || edge < 1e-4 {
        0.0
    } else {
        edge
    }
}

fn bounds(r: &Room) -> ([f32; 2], [f32; 2]) {
    r.polygon.iter().fold(([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]), |(lo, hi), v| {
        ([lo[0].min(v[0]), lo[1].min(v[1])], [hi[0].max(v[0]), hi[1].max(v[1])])
    })
}

/// The `GRID_M` lattice over the room's bounding box: (column, row) and the
/// point, for every point on the room's floor.
fn lattice(r: &Room) -> Vec<((usize, usize), [f32; 2])> {
    let (lo, hi) = bounds(r);
    let steps = |a: f32, b: f32| ((b - a) / GRID_M).round() as usize;
    let mut v = Vec::new();
    for i in 0..=steps(lo[0], hi[0]) {
        for j in 0..=steps(lo[1], hi[1]) {
            let p = [lo[0] + i as f32 * GRID_M, lo[1] + j as f32 * GRID_M];
            if room_distance(r, p) == 0.0 {
                v.push(((i, j), p));
            }
        }
    }
    v
}

#[derive(Clone, Copy)]
struct Body {
    pelvis: [f32; 2],
    torso: TorsoPoints,
}

struct ChestSet {
    name: &'static str,
    bodies: Vec<Body>,
}

/// The bathroom bodies (a)–(d) of the module doc.
fn chest_sets(apt: &Apartment) -> Vec<ChestSet> {
    let bath = room(apt, "bathroom");
    let people = apt.map.inflated(BODY_RADIUS_M);
    let grid = |posture: Posture| -> Vec<Body> {
        let mut v = Vec::new();
        for (_, q) in lattice(bath) {
            if !people.free_at(q) {
                continue;
            }
            for k in 0..YAWS {
                let yaw = k as f32 * std::f32::consts::TAU / YAWS as f32;
                let t = torso(q, yaw, posture, 0.0);
                let c = xy(t.chest);
                if room_distance(bath, c) == 0.0 && apt.map.free_at(c) {
                    v.push(Body { pelvis: q, torso: t });
                }
            }
        }
        v
    };
    let p = apt.places;
    let one = |pelvis: [f32; 2], yaw: f32, posture: Posture, support_m: f32| vec![Body { pelvis, torso: torso(pelvis, yaw, posture, support_m) }];
    vec![
        ChestSet { name: "a seated on the toilet", bodies: one(p.toilet_seat, p.toilet_yaw, Posture::Sitting, TOILET_SEAT_M) },
        ChestSet { name: "b standing at the basin", bodies: one(p.basin_front, p.basin_yaw, Posture::Standing, 0.0) },
        ChestSet { name: "c standing anywhere", bodies: grid(Posture::Standing) },
        ChestSet { name: "d lying on the floor", bodies: grid(Posture::OnFloor) },
    ]
}

/// Every place the robot centre can be in the bedroom: the lattice points
/// at least the base radius from walls and fixed furniture (the raw map
/// inflated by it), connected to the dock through such points (4-neighbour).
/// Also returns how many lattice points the bedroom has and how many are free.
fn robot_places(apt: &Apartment) -> (Vec<[f32; 2]>, usize, usize) {
    let bedroom = room(apt, "bedroom");
    let free = apt.map.inflated(base_radius_m());
    let all = lattice(bedroom);
    let ok: BTreeMap<(usize, usize), [f32; 2]> = all.iter().filter(|(_, p)| free.free_at(*p)).copied().collect();
    let dock = [apt.places.robot_dock.x, apt.places.robot_dock.y];
    let start = *ok.keys().min_by(|a, b| dist(ok[a], dock).total_cmp(&dist(ok[b], dock))).expect("free robot places");
    assert!(dist(ok[&start], dock) < GRID_M, "the dock pose {dock:?} is free for the robot");
    let mut seen = BTreeSet::from([start]);
    let mut queue = VecDeque::from([start]);
    while let Some((i, j)) = queue.pop_front() {
        let near = [(i + 1, j), (i.wrapping_sub(1), j), (i, j + 1), (i, j.wrapping_sub(1))];
        for c in near {
            if ok.contains_key(&c) && seen.insert(c) {
                queue.push_back(c);
            }
        }
    }
    (seen.iter().map(|c| ok[c]).collect(), all.len(), ok.len())
}

/// The head radar of a robot at `robot` aiming at a person reported at
/// `target` on the floor: facing it, at the responding neck, pitched as the
/// mission pitches it (`head_radar_view`, clamped to `HEAD_PITCH_LIMIT_RAD`).
fn head_radar_at(m: &Mounts, robot: [f32; 2], target: [f32; 2]) -> CameraPose {
    let neck_m = BodyTargets::responding().neck_m;
    let pitch = head_radar_view(dist(robot, target), neck_m).1.clamp(-HEAD_PITCH_LIMIT_RAD, HEAD_PITCH_LIMIT_RAD);
    let state = RobotState {
        position: robot,
        yaw_rad: (target[1] - robot[1]).atan2(target[0] - robot[0]),
        linear_speed_m_s: 0.0,
        neck_m,
        head_pitch_rad: pitch,
        mode: RobotMode::Responding,
        light: LightMode::Talking,
        path: Vec::new(),
        battery_pct: 100.0,
        towing: None,
        shutter_open: true,
        lidar: Vec::new(),
    };
    head_radar_pose(m, &state)
}

/// The head radar's pose and distance to `b`'s chest from a robot at
/// `robot`, aiming at the chest; None where the robot would overlap the person.
fn head_view(m: &Mounts, robot: [f32; 2], b: &Body) -> Option<(RadarPose, f64)> {
    let c = b.torso.chest;
    if dist(robot, b.pelvis) < contact_m() || dist(robot, xy(c)) < contact_m() {
        return None;
    }
    let pose = head_radar_at(m, robot, xy(c));
    let (p, a) = (sim_v3(pose.position), sim_v3(pose.axis));
    // As world.rs `step_radar` sets the head radar's pose.
    let radar = RadarPose::looking_at(p, p + a);
    Some((radar, (c - p).norm()))
}

/// Off-boresight angle (degrees) of `to` seen from a radar at `pose` with
/// `beam`, and the beam's one-way power gain there over the bare chip's
/// boresight, dB (vigil-sim `RadarPose::pattern_with` × `Beam::gain_ratio`).
fn off_axis(pose: &RadarPose, beam: &Beam, to: V3) -> (f64, f64) {
    let dir = (to - pose.pos).normalized();
    let angle = dir.dot(pose.boresight).clamp(-1.0, 1.0).acos().to_degrees();
    (angle, 10.0 * (pose.pattern_with(dir, beam) * beam.gain_ratio).log10())
}

/// One wall the straight line a→b passes through: where it enters and
/// leaves the wall's slab, and the door its whole passage lies in (None:
/// some of it goes through solid wall).
struct Crossing<'a> {
    wall: &'a Wall,
    from: [f64; 2],
    to: [f64; 2],
    door: Option<&'a Opening>,
}

/// Clip the parameter interval `t` of v(t) = v0 + (v1 − v0)·t to lo ≤ v ≤ hi.
fn clip(t: &mut (f64, f64), v0: f64, v1: f64, lo: f64, hi: f64) {
    let dv = v1 - v0;
    if dv.abs() < 1e-12 {
        if v0 < lo || v0 > hi {
            t.1 = f64::NEG_INFINITY;
        }
        return;
    }
    let (ta, tb) = ((lo - v0) / dv, (hi - v0) / dv);
    t.0 = t.0.max(ta.min(tb));
    t.1 = t.1.min(ta.max(tb));
}

/// The wall's unit direction (a to b) and its length.
fn wall_axis(w: &Wall) -> ([f64; 2], [f64; 2], f64) {
    let (wa, wb) = ([w.a[0] as f64, w.a[1] as f64], [w.b[0] as f64, w.b[1] as f64]);
    let len = (wb[0] - wa[0]).hypot(wb[1] - wa[1]);
    (wa, [(wb[0] - wa[0]) / len, (wb[1] - wa[1]) / len], len)
}

/// Every wall slab of the layout (centre line ± half its thickness, full
/// length) the segment a→b passes through, with the door gap it uses.
fn crossings(layout: &Layout, a: V3, b: V3) -> Vec<Crossing<'_>> {
    let mut out = Vec::new();
    for w in &layout.walls {
        let (wa, u, len) = wall_axis(w);
        let along = |p: V3| (p.x - wa[0]) * u[0] + (p.y - wa[1]) * u[1];
        let across = |p: V3| -(p.x - wa[0]) * u[1] + (p.y - wa[1]) * u[0];
        let half = w.thickness_m as f64 / 2.0;
        let mut t = (0.0, 1.0);
        clip(&mut t, along(a), along(b), 0.0, len);
        clip(&mut t, across(a), across(b), -half, half);
        if t.1 <= t.0 {
            continue;
        }
        let at = |s: f64| a + (b - a) * s;
        let (p0, p1) = (at(t.0), at(t.1));
        let door = layout.openings.iter().filter(|o| o.wall_id == w.id && o.kind == OpeningKind::Door).find(|o| {
            let (s0, s1) = (o.offset_m as f64, (o.offset_m + o.width_m) as f64);
            let (z0, z1) = (o.sill_m as f64, (o.sill_m + o.height_m) as f64);
            [p0, p1].iter().all(|p| (s0..=s1).contains(&along(*p)) && (z0..=z1).contains(&p.z))
        });
        out.push(Crossing { wall: w, from: [p0.x, p0.y], to: [p1.x, p1.y], door });
    }
    out
}

/// The solid walls a path crosses (empty: only door gaps, or no wall).
fn solid<'a>(cs: &'a [Crossing<'a>]) -> impl Iterator<Item = &'a Crossing<'a>> {
    cs.iter().filter(|c| c.door.is_none())
}

/// The path's class: the solid walls it crosses, else the door gaps, else "no wall".
fn via(cs: &[Crossing]) -> String {
    let walls: Vec<&str> = solid(cs).map(|c| c.wall.id.as_str()).collect();
    if !walls.is_empty() {
        return format!("wall {}", walls.join("+"));
    }
    let doors: Vec<&str> = cs.iter().filter_map(|c| c.door.map(|d| d.id.as_str())).collect();
    if doors.is_empty() {
        "no wall".into()
    } else {
        format!("gap {}", doors.join("+"))
    }
}

fn describe(cs: &[Crossing]) -> String {
    if cs.is_empty() {
        return "crosses no wall".into();
    }
    let one = |c: &Crossing| {
        let how = c.door.map_or("SOLID WALL".to_string(), |d| format!("door gap {}", d.id));
        format!("{} from ({:.3}, {:.3}) to ({:.3}, {:.3}): {how}", c.wall.id, c.from[0], c.from[1], c.to[0], c.to[1])
    };
    cs.iter().map(one).collect::<Vec<_>>().join("; ")
}

/// A complex number, for ITU-R P.2040's slab coefficients.
#[derive(Clone, Copy, Debug, PartialEq)]
struct C {
    re: f64,
    im: f64,
}

const fn cx(re: f64, im: f64) -> C {
    C { re, im }
}

const ONE: C = cx(1.0, 0.0);
const ZERO: C = cx(0.0, 0.0);

impl Add for C {
    type Output = C;
    fn add(self, o: C) -> C {
        cx(self.re + o.re, self.im + o.im)
    }
}

impl Sub for C {
    type Output = C;
    fn sub(self, o: C) -> C {
        cx(self.re - o.re, self.im - o.im)
    }
}

impl Mul for C {
    type Output = C;
    fn mul(self, o: C) -> C {
        cx(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
    }
}

impl Mul<f64> for C {
    type Output = C;
    fn mul(self, k: f64) -> C {
        cx(self.re * k, self.im * k)
    }
}

impl Div for C {
    type Output = C;
    fn div(self, o: C) -> C {
        let d = o.re * o.re + o.im * o.im;
        cx((self.re * o.re + self.im * o.im) / d, (self.im * o.re - self.re * o.im) / d)
    }
}

impl C {
    fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }

    fn exp(self) -> C {
        let e = self.re.exp();
        cx(e * self.im.cos(), e * self.im.sin())
    }

    /// The principal square root (non-negative real part).
    fn sqrt(self) -> C {
        let r = self.abs();
        cx(((r + self.re) / 2.0).max(0.0).sqrt(), ((r - self.re) / 2.0).max(0.0).sqrt().copysign(self.im))
    }
}

/// exp(−j·g·d).
fn exp_mj(g: C, d: f64) -> C {
    (cx(0.0, -1.0) * g * d).exp()
}

/// ITU-R P.2040-4 eqs. (57)–(59), (10): the complex relative permittivity
/// εrc = ε′r − j·17.98·σ/f of a material with ε′r and σ (S/m) at f GHz.
fn permittivity(eps_r: f64, sigma_s_m: f64, f_ghz: f64) -> C {
    cx(eps_r, -EPS_IMAG_PER_SIGMA_GHZ * sigma_s_m / f_ghz)
}

/// One layer of a slab: its complex relative permittivity and width, m.
#[derive(Clone, Copy, Debug)]
struct Ply {
    eps: C,
    d_m: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pol {
    Te,
    Tm,
}

/// ITU-R P.2040-4 §2.2.2.1, general method for a multi-layer slab: the
/// E-field reflection and transmission coefficients (R, T) of `plies` in air
/// (layers 0 and N + 1, permittivity 1, width 0) for a plane wave of
/// free-space wavelength `lambda_m` at incidence `theta0` rad.
fn slab(plies: &[Ply], lambda_m: f64, theta0: f64, pol: Pol) -> (C, C) {
    let k0 = 2.0 * PI / lambda_m;
    let s2 = cx(theta0.sin().powi(2), 0.0);
    let air = Ply { eps: ONE, d_m: 0.0 };
    let layers: Vec<Ply> = std::iter::once(air).chain(plies.iter().copied()).chain(std::iter::once(air)).collect();
    // (41a) γn = kn·cos θn = k0·√(εrcn − sin²θ0), so √εrcn·cos θn = γn/k0.
    let gamma: Vec<C> = layers.iter().map(|l| (l.eps - s2).sqrt() * k0).collect();
    let root: Vec<C> = layers.iter().map(|l| l.eps.sqrt()).collect();
    let cos: Vec<C> = gamma.iter().zip(&root).map(|(g, r)| *g / (*r * k0)).collect();
    let big_n = plies.len();
    // (40a), (40b): the Fresnel coefficient of interface n (layer n to n + 1).
    let r: Vec<C> = (0..=big_n)
        .map(|n| {
            let (p, q) = match pol {
                Pol::Te => (root[n] * cos[n], root[n + 1] * cos[n + 1]),
                Pol::Tm => (root[n + 1] * cos[n], root[n] * cos[n + 1]),
            };
            (p - q) / (p + q)
        })
        .collect();
    // exp(−2j·γn+1·dn+1) of interface n.
    let back: Vec<C> = (0..=big_n).map(|n| exp_mj(gamma[n + 1], 2.0 * layers[n + 1].d_m)).collect();
    // (39), for n = N down to 0, with Rp(N + 1) = 0.
    let mut big_r = vec![ZERO; big_n + 2];
    for n in (0..=big_n).rev() {
        big_r[n] = (r[n] + big_r[n + 1] * back[n]) / (ONE + r[n] * big_r[n + 1] * back[n]);
    }
    // (42b).
    let t = (0..=big_n).fold(ONE, |t, n| t * (exp_mj(gamma[n], layers[n].d_m) * (ONE + r[n])) / (ONE + r[n] * big_r[n + 1] * back[n]));
    // (42a).
    (big_r[0], t)
}

/// ITU-R P.2040-4 §2.2.2.2, simplified method for a single-layer slab, eqs.
/// (43a), (43b), (44) with R′ from (37a), (37b): the check of `slab` at N = 1.
fn single_layer_slab(eps: C, d_m: f64, lambda_m: f64, theta0: f64, pol: Pol) -> (C, C) {
    let (cos, s2) = (theta0.cos(), theta0.sin().powi(2));
    let g = (eps - cx(s2, 0.0)).sqrt();
    let rp = match pol {
        Pol::Te => (cx(cos, 0.0) - g) / (cx(cos, 0.0) + g),
        Pol::Tm => (eps * cos - g) / (eps * cos + g),
    };
    let q = g * (2.0 * PI * d_m / lambda_m);
    let (e1, e2, r2) = (exp_mj(q, 1.0), exp_mj(q, 2.0), rp * rp);
    ((rp * (ONE - e2)) / (ONE - r2 * e2), ((ONE - r2) * e1) / (ONE - r2 * e2))
}

/// A wall's construction as the scene builds it, at the radar's carrier.
struct Construction {
    plies: Vec<Ply>,
    what: String,
}

/// Every wall's construction (the layout's `construction`, refused unless
/// every wall states one that fits it: vigil-contract `check_constructions`)
/// as the scene builds it (vigil-scene `shell`: its radio layers, each
/// material's ITU-R P.2040-4 Table 3 row covering `f_ghz` from the scene
/// manifest, whose class is the construction's material).
fn constructions(scene: &Scene, layout: &Layout, f_ghz: f64) -> Result<BTreeMap<String, Construction>, String> {
    vigil_contract::check_constructions(layout)?;
    let parts = vigil_scene::shell::shell(layout, |m| scene.material(m).and_then(|x| x.layer_m.as_ref()).map_or(0.0, |v| v.value))?;
    let mut out = BTreeMap::new();
    for w in &layout.walls {
        let id = format!("wall/{}/left", w.id);
        let part = parts.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("the scene shell has no {id}"));
        let stated = format!("{:?}", w.construction.expect("checked").material);
        let (mut plies, mut what) = (Vec::new(), Vec::new());
        for l in &part.layers {
            let mm = 1e3 * l.thickness_m;
            match &l.material {
                None => {
                    plies.push(Ply { eps: ONE, d_m: l.thickness_m });
                    what.push(format!("{mm:.1} mm air"));
                }
                Some(m) => {
                    let radar = scene.material(m).unwrap_or_else(|| panic!("{id}: material {m} not in the scene manifest")).radar();
                    let Radar::P2040 { class, .. } = &radar else { panic!("{id}: {m} has no ITU-R P.2040 row") };
                    if *class != stated {
                        return Err(format!("{}: a {m} layer of P.2040 class {class} in a wall of {stated}", w.id));
                    }
                    let (eps_r, sigma) = radar.at(f_ghz).unwrap_or_else(|| panic!("{m}: no P.2040 row covers {f_ghz} GHz"));
                    let eps = permittivity(eps_r, sigma, f_ghz);
                    plies.push(Ply { eps, d_m: l.thickness_m });
                    what.push(format!("{mm:.1} mm {m} (P.2040 {class}: eps' {eps_r:.3}, sigma {sigma:.4} S/m, eps'' {:.4})", -eps.im));
                }
            }
        }
        out.insert(w.id.clone(), Construction { plies, what: what.join(" | ") });
    }
    Ok(out)
}

/// One crossing's loss: incidence angle, one-way TE and TM, and the round trip.
#[derive(Clone, Copy, Debug)]
struct WallLoss {
    theta_deg: f64,
    te_db: f64,
    tm_db: f64,
    round_trip_db: f64,
}

/// The loss of `wall` (construction `plies`) on the ray from `radar` to
/// `to`: one-way for TE and TM (−20·log10|T|), and the round trip of the
/// radar's own polarisation (the module doc).
fn wall_loss(plies: &[Ply], wall: &Wall, radar: &RadarPose, to: V3) -> WallLoss {
    let (_, u, _) = wall_axis(wall);
    let normal = V3::new(-u[1], u[0], 0.0);
    let dir = (to - radar.pos).normalized();
    let theta = dir.dot(normal).abs().min(1.0).acos();
    let lambda = wavelength_m();
    let (_, t_te) = slab(plies, lambda, theta, Pol::Te);
    let (_, t_tm) = slab(plies, lambda, theta, Pol::Tm);
    let field = radar.e_plane - dir * radar.e_plane.dot(dir);
    let te_dir = dir.cross(normal);
    let cos_psi = if te_dir.norm() < 1e-9 || field.norm() < 1e-9 { 1.0 } else { field.normalized().dot(te_dir.normalized()) };
    let w_te = cos_psi * cos_psi;
    let round_trip = t_te * t_te * w_te + t_tm * t_tm * (1.0 - w_te);
    let db = |x: f64| -20.0 * x.log10();
    WallLoss { theta_deg: theta.to_degrees(), te_db: db(t_te.abs()), tm_db: db(t_tm.abs()), round_trip_db: db(round_trip.abs()) }
}

/// The path from `radar` to `to`: its class and, through solid wall, the
/// losses of every wall it crosses (summed in dB; the angle is the last wall's).
fn path(layout: &Layout, walls: &BTreeMap<String, Construction>, radar: &RadarPose, to: V3) -> (String, Option<WallLoss>, String) {
    let cs = crossings(layout, radar.pos, to);
    let loss = solid(&cs).map(|c| wall_loss(&walls[&c.wall.id].plies, c.wall, radar, to)).reduce(|a, b| WallLoss {
        theta_deg: b.theta_deg,
        te_db: a.te_db + b.te_db,
        tm_db: a.tm_db + b.tm_db,
        round_trip_db: a.round_trip_db + b.round_trip_db,
    });
    (via(&cs), loss, describe(&cs))
}

/// A radar's frames as its pipeline would get them.
#[derive(Default)]
struct Capture(Vec<RadarFrame>);

impl RadarDspPort for Capture {
    fn configure(&mut self, _cfg: RadarConfig) {}
    fn push(&mut self, frame: RadarFrame) -> RadarDspOut {
        self.0.push(frame);
        RadarDspOut::default()
    }
}

/// The World's ceiling channel (its configuration, lens, mount, the room's
/// mirrors, the World's cutoff) for this layout.
fn ceiling_channel(layout: &Layout, cfg: &RadarConfig, pose: RadarPose) -> RadarChannel {
    let mut ch = RadarChannel::new("m4-ceiling", cfg.clone(), ceiling_radar_beam(), pose, SEED);
    ch.set_mirrors(room_mirrors(layout));
    ch
}

/// The first frame of a fresh ceiling channel with `body` in the scene (None: nobody).
fn ceiling_frame(layout: &Layout, cfg: &RadarConfig, pose: RadarPose, body: Option<&Body>, breathing: &BreathingState) -> RadarFrame {
    let mut ch = ceiling_channel(layout, cfg, pose);
    let scene = WorldRadarScene {
        torso: body.map_or(torso([0.0, 0.0], 0.0, Posture::Standing, 0.0), |b| b.torso),
        breathing,
        t_ref: 0.0,
        cover_loss: 1.0,
        fixed: Vec::new(),
        person_present: body.is_some(),
    };
    let mut cap = Capture::default();
    ch.step(0.0, &scene, &mut cap);
    cap.0.pop().expect("a frame at t = 0")
}

/// One row of the printed table.
#[derive(Clone)]
struct Row {
    radar: &'static str,
    set: String,
    via: String,
    n: usize,
    min_m: f64,
    max_m: f64,
    last_m: f64,
    sigma_m: f64,
    off_deg: f64,
    gain_db: f64,
    snr_db: f64,
    loss: Option<WallLoss>,
    /// Head radar: shares of robot places with some chest at 0.3–2.0 m, and
    /// with one there along a path through door gaps only; the least
    /// distance from the robot place nearest the bathroom.
    head: Option<(f64, f64, f64)>,
}

fn print_rows(rows: &[Row]) {
    println!(
        "{:<7} {:<26} {:<16} {:>5} {:>6} {:>6} {:>8} {:>8} {:>7} {:>8} {:>7} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>9}",
        "radar",
        "set",
        "via",
        "n",
        "min_m",
        "max_m",
        "margin_m",
        "margin_s",
        "off_deg",
        "gain_dB",
        "snr_dB",
        "inc_dg",
        "TE_dB",
        "TM_dB",
        "rt_dB",
        "reach%",
        "door%",
        "nearest_m"
    );
    for r in rows {
        let margin = r.min_m - r.last_m;
        let loss = r.loss.map_or(format!("{:>6} {:>6} {:>6} {:>6}", "-", "-", "-", "-"), |l| {
            format!("{:>6.1} {:>6.2} {:>6.2} {:>6.2}", l.theta_deg, l.te_db, l.tm_db, l.round_trip_db)
        });
        let head = r.head.map_or(format!("{:>6} {:>6} {:>9}", "-", "-", "-"), |(reach, door, near)| {
            format!("{:>6.1} {:>6.1} {:>9.3}", 100.0 * reach, 100.0 * door, near)
        });
        println!(
            "{:<7} {:<26} {:<16} {:>5} {:>6.3} {:>6.3} {:>+8.3} {:>+8.2} {:>7.1} {:>8.1} {:>7.1} {loss} {head}",
            r.radar,
            r.set,
            r.via,
            r.n,
            r.min_m,
            r.max_m,
            margin,
            margin / r.sigma_m,
            r.off_deg,
            r.gain_db,
            r.snr_db
        );
    }
}

/// The nearest robot-place/chest pair of one kind of path.
struct Best {
    d: f64,
    robot: [f32; 2],
    body: usize,
    radar: Option<RadarPose>,
}

impl Best {
    fn new() -> Self {
        Best { d: f64::INFINITY, robot: [0.0; 2], body: 0, radar: None }
    }

    fn offer(&mut self, d: f64, robot: [f32; 2], body: usize, radar: RadarPose) {
        if d < self.d {
            (self.d, self.robot, self.body, self.radar) = (d, robot, body, Some(radar));
        }
    }
}

/// The wall-crossing check: through the bathroom door's gap, through the
/// solid wall between the two bedroom doors, over the door's head, and
/// grazing its jamb.
#[test]
fn wall_crossings_tell_a_door_gap_from_solid_wall() {
    let mut layouts = vec![("B".to_string(), apartment::build().layout), ("before N-07".to_string(), apartment::n07::pre_n07().layout)];
    layouts.extend([apartment::n07::EnsuiteOption::A1NoSofa].map(|o| (format!("{o:?}"), apartment::n07::build_option(o).layout)));
    for (name, layout) in &layouts {
        let path = |a: [f64; 3], b: [f64; 3]| {
            let cs = crossings(layout, V3::new(a[0], a[1], a[2]), V3::new(b[0], b[1], b[2]));
            cs.iter().map(|c| (c.wall.id.clone(), c.door.map(|d| d.id.clone()), c.from, c.to)).collect::<Vec<_>>()
        };
        // The bathroom door's gap in w-bed-east, from the layout.
        let door = layout.openings.iter().find(|o| o.id == "door-bath").expect("the bathroom door");
        let (y0, mid) = (door.offset_m as f64, (door.offset_m + door.width_m / 2.0) as f64);
        // Into the bathroom from the bedroom's side: just past the wall's inner face (x 4.56 + 0.04).
        let gap = path([4.0, mid, 1.0], [4.6, mid, 1.0]);
        assert!(gap.len() == 1 && gap[0].0 == "w-bed-east" && gap[0].1.as_deref() == Some("door-bath"), "{name}: {gap:?}");
        assert!((gap[0].2[0] - 4.44).abs() < 1e-6 && (gap[0].3[0] - 4.56).abs() < 1e-6, "{name}: {gap:?}");
        for (what, a, b) in [
            // Between the two doors, 0.2 m south of the bathroom door.
            ("between the doors", [4.0, y0 - 0.2, 1.0], [4.6, y0 - 0.2, 1.0]),
            ("over the door's head", [4.0, mid, 2.2], [4.6, mid, 2.2]),
            ("grazing the jamb", [4.0, y0 - 0.05, 1.0], [4.6, y0 + 0.01, 1.0]),
        ] {
            let cs = path(a, b);
            assert!(cs.len() == 1 && cs[0].0 == "w-bed-east" && cs[0].1.is_none(), "{name}, {what}: {cs:?}");
        }
        assert!(path([1.0, 1.0, 1.0], [3.0, 3.0, 1.0]).is_empty(), "{name}: inside the bedroom");
    }
}

/// The slab method itself: at N = 1 it is §2.2.2.2's simplified method;
/// a lossless slab conserves energy (|R|² + |T|² = 1, air both sides); a
/// lossless half-wave layer at normal incidence is transparent; air is.
#[test]
fn p2040_slab_method_checks() {
    let lambda = wavelength_m();
    let f_ghz = CARRIER_HZ / 1e9;
    let close = |a: C, b: C| (a - b).abs() < 1e-12;
    // Table 3: concrete 5.24, 0, 0.0462, 0.7822 (1-100 GHz) at 1 GHz; plasterboard at the carrier.
    let concrete_1ghz = permittivity(5.24, 0.0462, 1.0);
    let board = permittivity(2.73, 0.0085 * f_ghz.powf(0.9395), f_ghz);
    for (eps, d_m, lam) in [(concrete_1ghz, 0.2, vigil_core::SPEED_OF_LIGHT / 1e9), (board, 0.0125, lambda)] {
        for deg in [0.0, 20.0, 45.0, 70.0, 85.0] {
            for pol in [Pol::Te, Pol::Tm] {
                let theta = f64::to_radians(deg);
                let (r, t) = slab(&[Ply { eps, d_m }], lam, theta, pol);
                let (r1, t1) = single_layer_slab(eps, d_m, lam, theta, pol);
                assert!(close(r, r1) && close(t, t1), "{pol:?} {deg} deg: {r:?} {t:?} vs {r1:?} {t1:?}");
            }
        }
    }
    let lossless = [Ply { eps: cx(2.73, 0.0), d_m: 0.0125 }, Ply { eps: ONE, d_m: 0.095 }, Ply { eps: cx(2.73, 0.0), d_m: 0.0125 }];
    for deg in [0.0, 30.0, 60.0, 80.0] {
        for pol in [Pol::Te, Pol::Tm] {
            let (r, t) = slab(&lossless, lambda, f64::to_radians(deg), pol);
            assert!((r.abs().powi(2) + t.abs().powi(2) - 1.0).abs() < 1e-12, "{pol:?} {deg} deg: |R|^2 + |T|^2");
        }
    }
    let half_wave = Ply { eps: cx(4.0, 0.0), d_m: lambda / (2.0 * 2.0) };
    assert!((slab(&[half_wave], lambda, 0.0, Pol::Te).1.abs() - 1.0).abs() < 1e-12);
    assert!((slab(&[Ply { eps: ONE, d_m: 0.1 }], lambda, 0.3, Pol::Tm).1.abs() - 1.0).abs() < 1e-12);
    // A lossy board passes less than it would lossless.
    assert!(slab(&[Ply { eps: board, d_m: 0.0125 }], lambda, 0.0, Pol::Te).1.abs() < 1.0);
}

/// M4 takes every wall's build-up from its construction: in each layout it
/// runs on, a wall's plies are its construction's (one concrete layer of its
/// thickness, or board | air | board), and a layout with a wall that states
/// none is refused by that wall's id.
#[test]
fn m4_reads_each_wall_from_its_construction_and_refuses_a_wall_without_one() {
    use vigil_contract::P2040Material;
    let f_ghz = CARRIER_HZ / 1e9;
    let concrete = permittivity(5.24, 0.0462 * f_ghz.powf(0.7822), f_ghz);
    let board = permittivity(2.73, 0.0085 * f_ghz.powf(0.9395), f_ghz);
    let layouts = [
        ("B", apartment::build()),
        ("A1NoSofa", apartment::n07::build_option(apartment::n07::EnsuiteOption::A1NoSofa)),
        ("before N-07", apartment::n07::pre_n07()),
    ];
    for (name, apt) in &layouts {
        let walls = constructions(Scene::shared(), &apt.layout, f_ghz).unwrap_or_else(|e| panic!("{name}: {e}"));
        for w in &apt.layout.walls {
            let c = w.construction.unwrap();
            let (t, b) = (w.thickness_m as f64, c.layer_thickness_m as f64);
            let want = match c.material {
                P2040Material::Concrete => vec![(concrete, b)],
                P2040Material::Plasterboard => vec![(board, b), (ONE, t - 2.0 * b), (board, b)],
            };
            let got = &walls[&w.id];
            assert_eq!(got.plies.len(), want.len(), "{name} {}: {}", w.id, got.what);
            for (p, (eps, d)) in got.plies.iter().zip(want) {
                assert!((p.eps - eps).abs() < 1e-9 && (p.d_m - d).abs() < 1e-12, "{name} {}: {}", w.id, got.what);
            }
        }
    }
    let mut l = apartment::build().layout;
    l.walls.iter_mut().find(|w| w.id == "w-bath-duct").unwrap().construction = None;
    let err = constructions(Scene::shared(), &l, f_ghz).err().expect("refused");
    assert!(err.contains("w-bath-duct states no construction") && !err.contains("w-bed-east"), "{err}");
}

#[test]
fn bathroom_chests_against_both_breathing_radars() {
    m4(&apartment::build(), "B");
}

/// M4 on the N-07 record's layouts (`apartment::n07`): the rejected
/// placement A1 (the living room's sofa makes no difference to the
/// bathroom, so its no-sofa variant stands for both) and the apartment
/// before N-07.
#[test]
fn the_en_suite_chests_against_both_breathing_radars_on_the_n_07_record() {
    m4(&apartment::n07::build_option(apartment::n07::EnsuiteOption::A1NoSofa), "A1NoSofa");
    m4(&apartment::n07::pre_n07(), "before N-07");
}

/// M4 on one apartment layout `apt` (`name` in what it prints).
fn m4(apt: &Apartment, name: &str) {
    let layout = &apt.layout;
    let bath = room(&apt, "bathroom");
    let sets = chest_sets(&apt);
    for s in &sets {
        assert!(!s.bodies.is_empty(), "{}: no body", s.name);
        for b in &s.bodies {
            assert!(room_distance(bath, xy(b.torso.chest)) == 0.0, "{}: chest {:?} outside the bathroom", s.name, b.torso.chest);
        }
    }
    let mut breathing = BreathingState::new(15.0, 0.005);
    breathing.step(0.0, 0.01);

    // Every wall's construction at the carrier, from the scene; the
    // partition w-bed-east is the build-up quoted in the module doc.
    let f_ghz = CARRIER_HZ / 1e9;
    let walls = constructions(Scene::shared(), layout, f_ghz).unwrap_or_else(|e| panic!("{name}: {e}"));
    let bed_east = &walls["w-bed-east"];
    let board = permittivity(2.73, 0.0085 * f_ghz.powf(0.9395), f_ghz);
    let quoted = [(board, 0.0125), (ONE, 0.095), (board, 0.0125)];
    assert_eq!(bed_east.plies.len(), quoted.len(), "w-bed-east: {}", bed_east.what);
    for (p, (eps, d)) in bed_east.plies.iter().zip(quoted) {
        // 1e-6 m: the layout's thickness is an f32.
        assert!((p.eps - eps).abs() < 1e-9 && (p.d_m - d).abs() < 1e-6, "w-bed-east is no longer the quoted build-up: {}", bed_east.what);
    }

    // The ceiling radar, as the World installs and configures it.
    let mount = commissioned_ceiling_radar(layout).expect("the apartment has a bed");
    let c_pose = RadarPose::looking_at(mount.pos, mount.aim);
    let c_beam = ceiling_radar_beam();
    // vigil-core `ceiling_radar_config`, the one configuration the World
    // configures the ceiling radar with (the breathing defaults over
    // `CEILING_RADAR_RANGE_M` at `CEILING_SWEEP_RATE_HZ`); the range's end is
    // the published spec's (devices.rs `ceiling-radar`).
    let c_cfg = ceiling_radar_config();
    let spec = vigil_world::devices::sensors(&mount).into_iter().find(|s| s.id == "ceiling-radar").expect("the ceiling radar's spec");
    assert!((spec.range_m as f64 - CEILING_RADAR_RANGE_M.1).abs() < 1e-6, "the ceiling radar's published range is {} m", spec.range_m);
    let c_sigma = envelope_sigma_m(&c_cfg);
    let c_last = last_point_m(&c_cfg);
    let c_reach = c_last + ENVELOPE_CUTOFF_SIGMAS * c_sigma;
    let c_snr = ceiling_channel(layout, &c_cfg, c_pose);

    // The head radar, from where the robot can be in the bedroom.
    let h_cfg = head_radar_config();
    assert_eq!(h_cfg.profile, c_cfg.profile, "one envelope width for both radars below");
    let h_sigma = envelope_sigma_m(&h_cfg);
    let h_last = last_point_m(&h_cfg);
    let h_beam = Beam::on_chip();
    let mounts = Mounts::default();
    let (robots, lattice_n, free_n) = robot_places(&apt);
    let (near, far) = HEAD_RADAR_RANGE_M;
    let head_snr = |radar: RadarPose, chest: V3| RadarChannel::new("m4-head", h_cfg.clone(), h_beam, radar, SEED).snr_db(chest, 1.0);

    println!("M4 [{name}] bathroom chests vs the breathing radars (apartment frame; every apartment is a rigid transform of it)");
    println!(
        "envelope: profile {:?}, power FWHM {:.3} m, sigma = FWHM/(2 sqrt ln2) = {:.4} m (vigil-sim RadarSim::frame); cutoff {ENVELOPE_CUTOFF_SIGMAS} sigma = {:.4} m (RadarChannel::new)",
        c_cfg.profile,
        c_cfg.profile.radial_resolution_fwhm_m(),
        c_sigma,
        ENVELOPE_CUTOFF_SIGMAS * c_sigma
    );
    println!(
        "ceiling radar at ({:.3}, {:.3}, {:.3}) aimed at ({:.3}, {:.3}, {:.3}); window {:.3}-{:.3} m ({} points), + cutoff {:.3} m",
        mount.pos.x,
        mount.pos.y,
        mount.pos.z,
        mount.aim.x,
        mount.aim.y,
        mount.aim.z,
        c_cfg.point_distance_m(0),
        c_last,
        c_cfg.num_points,
        c_reach
    );
    println!(
        "head radar: window {:.3}-{:.3} m ({} points), + cutoff {:.3} m; responding neck {:.2} m; robot places: {} of {} bedroom grid points ({} free at base radius {:.2} m; those not connected to the dock dropped)",
        h_cfg.point_distance_m(0),
        h_last,
        h_cfg.num_points,
        h_last + ENVELOPE_CUTOFF_SIGMAS * h_sigma,
        BodyTargets::responding().neck_m,
        robots.len(),
        lattice_n,
        free_n,
        base_radius_m()
    );
    println!(
        "wall w-bed-east at {f_ghz} GHz (vigil-core CARRIER_HZ; ITU-R P.2040-4 Table 3, scene manifest; vigil-scene shell build-up): {}",
        bed_east.what
    );

    // The robot place nearest the bathroom (ties: nearest the basin chest).
    let basin = sets[1].bodies[0];
    let to_basin = |r: [f32; 2]| head_view(&mounts, r, &basin).map_or(f64::INFINITY, |v| v.1);
    let nearest = *robots
        .iter()
        .min_by(|a, b| room_distance(bath, **a).total_cmp(&room_distance(bath, **b)).then(to_basin(**a).total_cmp(&to_basin(**b))))
        .expect("robot places");

    let mut rows = Vec::new();
    let mut details = Vec::new();
    // Ceiling radar: (a)-(d) against its window plus the cutoff.
    for s in &sets {
        let d = |p: V3| (p - mount.pos).norm();
        let (ci, chest) = s.bodies.iter().map(|b| b.torso.chest).enumerate().min_by(|a, b| d(a.1).total_cmp(&d(b.1))).unwrap();
        let min_m = d(chest);
        let max_m = s.bodies.iter().map(|b| d(b.torso.chest)).fold(0.0, f64::max);
        let abdomen_m = s.bodies.iter().map(|b| d(b.torso.abdomen)).fold(f64::INFINITY, f64::min);
        for (what, m) in [("chest", min_m), ("abdomen", abdomen_m)] {
            assert!(m > c_reach, "ceiling radar: a bathroom {what} ({}) is {m:.3} m away, within the window plus the cutoff ({c_reach:.3} m)", s.name);
        }
        let (off_deg, gain_db) = off_axis(&c_pose, &c_beam, chest);
        let (via, loss, how) = path(layout, &walls, &c_pose, chest);
        rows.push(Row {
            radar: "ceiling",
            set: s.name.into(),
            via,
            n: s.bodies.len(),
            min_m,
            max_m,
            last_m: c_last,
            sigma_m: c_sigma,
            off_deg,
            gain_db,
            snr_db: c_snr.snr_db(chest, 1.0),
            loss,
            head: None,
        });
        let b = s.bodies[ci];
        details.push(format!(
            "ceiling {}: nearest chest ({:.3}, {:.3}, {:.3}) (pelvis ({:.2}, {:.2})), nearest abdomen {abdomen_m:.3} m; path: {how}",
            s.name, chest.x, chest.y, chest.z, b.pelvis[0], b.pelvis[1]
        ));
    }
    // The bathroom's whole volume, floor to ceiling: no torso point anywhere
    // in it (a posture change, any body) is in reach.
    let (lo, hi) = bounds(bath);
    let box_near = V3::new(
        mount.pos.x.clamp(lo[0] as f64, hi[0] as f64),
        mount.pos.y.clamp(lo[1] as f64, hi[1] as f64),
        mount.pos.z.clamp(0.0, layout.ceiling_height_m as f64),
    );
    let box_m = (box_near - mount.pos).norm();
    assert!(box_m > c_reach, "ceiling radar: the bathroom's nearest point is {box_m:.3} m away, within {c_reach:.3} m");
    details.push(format!(
        "ceiling: nearest point of the bathroom's floor-to-ceiling volume ({:.3}, {:.3}, {:.3}) at {box_m:.3} m: {:+.3} m = {:+.2} sigma beyond the window, {:+.2} sigma beyond the cutoff",
        box_near.x,
        box_near.y,
        box_near.z,
        box_m - c_last,
        (box_m - c_last) / c_sigma,
        (box_m - c_reach) / c_sigma
    ));
    // The World's ceiling channel: frames with any bathroom body are the
    // frames with nobody, bit for bit; a chest in bed (the control) is seen.
    let empty = ceiling_frame(layout, &c_cfg, c_pose, None, &breathing);
    let mut compared = 0;
    for s in &sets {
        for b in &s.bodies {
            let f = ceiling_frame(layout, &c_cfg, c_pose, Some(b), &breathing);
            assert!(f.iq == empty.iq, "ceiling radar: a body {} at pelvis {:?} changes its frame", s.name, b.pelvis);
            compared += 1;
        }
    }
    let p = apt.places;
    let in_bed = Body { pelvis: p.in_bed, torso: torso(p.in_bed, std::f32::consts::PI, Posture::Lying, p.mattress_m) };
    let control = ceiling_frame(layout, &c_cfg, c_pose, Some(&in_bed), &breathing);
    assert!(control.iq != empty.iq, "control: the ceiling radar's frame must change with a chest in bed");
    details.push(format!("ceiling: {compared} bathroom bodies, every frame bit-identical to the empty room's (control: a chest in bed changes it)"));

    // Head radar: every robot place against each set, the nearest pair by
    // the door gap (or no wall) and through solid wall.
    let mut overall: Option<Row> = None;
    for s in &sets {
        let (mut gap, mut wall) = (Best::new(), Best::new());
        let (mut reach, mut door, mut max_m) = (0usize, 0usize, 0.0f64);
        for &r in &robots {
            let (mut any, mut clear) = (false, false);
            for (bi, b) in s.bodies.iter().enumerate() {
                let Some((radar, d)) = head_view(&mounts, r, b) else { continue };
                max_m = max_m.max(d);
                let in_range = (near..=far).contains(&d);
                any |= in_range;
                // The path decides nothing here: farther than both nearest
                // pairs, and out of range or this place already clear.
                if d >= gap.d && d >= wall.d && (clear || !in_range) {
                    continue;
                }
                if solid(&crossings(layout, radar.pos, b.torso.chest)).next().is_some() {
                    wall.offer(d, r, bi, radar);
                } else {
                    gap.offer(d, r, bi, radar);
                    clear |= in_range;
                }
            }
            reach += any as usize;
            door += clear as usize;
        }
        let from_nearest = s.bodies.iter().filter_map(|b| head_view(&mounts, nearest, b).map(|v| v.1)).fold(f64::INFINITY, f64::min);
        // The same as areas of the bedroom's floor: each robot place stands
        // for one GRID_M cell of it (the bedroom polygon's lattice, free at
        // the base radius, connected to the dock).
        let cell = (GRID_M * GRID_M) as f64;
        details.push(format!(
            "head {}: robot places with some chest in range {reach} = {:.2} m2, through door gaps only {door} = {:.2} m2, of {} places = {:.2} m2 of bedroom floor ({:.0} mm cells)",
            s.name,
            reach as f64 * cell,
            door as f64 * cell,
            robots.len(),
            robots.len() as f64 * cell,
            GRID_M * 1000.0
        ));
        // Consistency only: the grid's least distance is no more than the
        // nearest place's; a path through door gaps only is a path in range.
        let least = gap.d.min(wall.d);
        assert!(least <= from_nearest, "{}: grid min {least} above the nearest place's {from_nearest}", s.name);
        assert!(door <= reach && reach <= robots.len(), "{}: inconsistent counts", s.name);
        let mut set_rows = Vec::new();
        for (kind, best) in [("door gap", &gap), ("wall", &wall)] {
            let Some(radar) = best.radar else {
                details.push(format!("head {}: no robot place reaches it {kind}", s.name));
                continue;
            };
            assert!(best.d <= max_m);
            let chest = s.bodies[best.body].torso.chest;
            assert!(((chest - radar.pos).norm() - best.d).abs() < 1e-9);
            let (off_deg, gain_db) = off_axis(&radar, &h_beam, chest);
            let (via, loss, how) = path(layout, &walls, &radar, chest);
            assert_eq!(loss.is_some(), kind == "wall", "{}: {via}", s.name);
            let snr_db = head_snr(radar, chest);
            let mark = if best.d == least { " *" } else { "" };
            set_rows.push(Row {
                radar: "head",
                set: format!("{}{mark}", s.name),
                via,
                n: s.bodies.len(),
                min_m: best.d,
                max_m,
                last_m: h_last,
                sigma_m: h_sigma,
                off_deg,
                gain_db,
                snr_db,
                loss,
                head: Some((reach as f64 / robots.len() as f64, door as f64 / robots.len() as f64, from_nearest)),
            });
            let after = loss.map_or(String::new(), |l| format!("; SNR {snr_db:.1} dB less the round trip {:.2} dB = {:.1} dB", l.round_trip_db, snr_db - l.round_trip_db));
            details.push(format!(
                "head {} nearest {kind}: robot ({:.2}, {:.2}), radar ({:.3}, {:.3}, {:.3}), chest ({:.3}, {:.3}, {:.3}) at {:.3} m; path: {how}{after}",
                s.name, best.robot[0], best.robot[1], radar.pos.x, radar.pos.y, radar.pos.z, chest.x, chest.y, chest.z, best.d
            ));
        }
        if let Some(best) = set_rows.iter().find(|r| r.set.ends_with('*')) {
            if overall.as_ref().is_none_or(|o| best.min_m < o.min_m) {
                overall = Some(Row { set: format!("overall nearest (= {})", s.name.split(' ').next().unwrap_or("?")), ..best.clone() });
            }
        }
        rows.extend(set_rows);
    }
    rows.extend(overall);

    // The robot place nearest the bathroom, to the basin chest.
    let (b_radar, b_d) = head_view(&mounts, nearest, &basin).expect("the nearest place is clear of the person at the basin");
    let (b_off, b_gain) = off_axis(&b_radar, &h_beam, basin.torso.chest);
    let b_snr = head_snr(b_radar, basin.torso.chest);
    let (b_via, b_loss, b_how) = path(layout, &walls, &b_radar, basin.torso.chest);
    // The planner's own map (the Navigator's radius): can the robot drive into the bathroom at all?
    let planning = vigil_world::nav_map::robot_planning_grid(&apt.map);
    let goal = planning.nearest_free(p.bathroom_inside).expect("a free cell near the bathroom's approach");
    let into_bath = room_distance(bath, goal) == 0.0 && vigil_nav::plan(&planning, [p.robot_dock.x, p.robot_dock.y], goal).is_some();

    print_rows(&rows);
    println!("(min_m, max_m: nearest and farthest chest, the head's over every robot place; margin_m, margin_s: min_m minus the window's last point, m and envelope sigmas; off_deg, gain_dB, snr_dB at the nearest chest, snr_dB with no wall loss, floored at -120)");
    println!("(via: the straight path's solid walls, else its door gaps, else no wall; inc_dg, TE_dB, TM_dB: incidence and one-way ITU-R P.2040-4 loss through solid wall, rt_dB the round trip of the radar's polarisation)");
    println!("(head: two rows per set, the nearest pair through a door gap or no wall and through solid wall, * the nearer; reach% = robot places with some chest at {near}-{far} m; door% = with one there along a path through door gaps only; nearest_m = least distance from the place nearest the bathroom)");
    for d in &details {
        println!("{d}");
    }
    let b_after = b_loss.map_or(String::new(), |l| format!(", wall round trip {:.2} dB", l.round_trip_db));
    println!(
        "head, robot place nearest the bathroom ({:.2}, {:.2}), {:.3} m from its polygon: to the basin chest ({:.3}, {:.3}, {:.3}) from radar ({:.3}, {:.3}, {:.3}) {b_d:.3} m ({:+.2} sigma vs the last point), off-boresight {b_off:.1} deg, gain {b_gain:.1} dB, SNR {b_snr:.1} dB; via {b_via}{b_after}; path: {b_how}",
        nearest[0],
        nearest[1],
        room_distance(bath, nearest),
        basin.torso.chest.x,
        basin.torso.chest.y,
        basin.torso.chest.z,
        b_radar.pos.x,
        b_radar.pos.y,
        b_radar.pos.z,
        (b_d - h_last) / h_sigma
    );
    println!(
        "robot planning grid (radius {:.2} m): a path from the dock into the bathroom (to {:?}): {}",
        vigil_world::nav_map::ROBOT_PLANNING_RADIUS_M,
        goal,
        if into_bath { "yes" } else { "no" }
    );
}

/// N-07, placement B, check (b): the room camera and the ceiling radar over
/// B's new bedroom strip (y 4.0–4.72, the bedroom's whole width), beside the
/// same poses over the rest of the bedroom. A pose: the pelvis at a cell's
/// centre, standing (yaw 0) and lying on the floor (yaw 0 and pi/2), physical
/// poses only (vigil-world `pose_check`; the rejected ones are counted by
/// what the body goes into). Measured as the product
/// measures them: the camera by M1's person pixels (`CeilingCamera::capture`,
/// > 0 is seen); the ceiling radar by its window (the chest within the
/// window's last point plus the channel's cutoff, as M4) and the World's
/// ceiling channel's SNR at the chest (`RadarChannel::snr_db`, the measure
/// the vitals coverage study took over lying positions). The strip on a
/// 0.25 m grid, the rest of the bedroom on 0.5 m. A camera-blind cell in
/// the strip (no pose seen) is printed with its area. Printed
/// (`--nocapture`); it asserts the control (cells seen elsewhere).
#[test]
fn n_07_b_the_new_bedroom_strip_against_the_room_camera_and_the_ceiling_radar() {
    use vigil_core::state::PersonState;
    use vigil_world::footprint::sight_blockers;
    use vigil_world::pose_check::{clashes, resident_frame, room_camera};
    let apt = apartment::build();
    let mount = commissioned_ceiling_radar(&apt.layout).expect("the apartment has a bed");
    let cam = room_camera(&apt);
    // The World's ceiling radar configuration (vigil-core `ceiling_radar_config`).
    let c_cfg = ceiling_radar_config();
    let c_pose = RadarPose::looking_at(mount.pos, mount.aim);
    let c_reach = last_point_m(&c_cfg) + ENVELOPE_CUTOFF_SIGMAS * envelope_sigma_m(&c_cfg);
    let ch = ceiling_channel(&apt.layout, &c_cfg, c_pose);
    let (lo, hi) = bounds(room(&apt, "bedroom"));
    let (x0, x1) = (lo[0] + 0.06, hi[0] - 0.06);
    let strip_y0 = 4.0f32;
    let cells = |y0: f32, y1: f32, step: f32| {
        let mut v = Vec::new();
        let mut y = y0 + step / 2.0;
        while y < y1 {
            let mut x = x0 + step / 2.0;
            while x < x1 {
                v.push([x, y]);
                x += step;
            }
            y += step;
        }
        v
    };
    let poses = [("standing", Posture::Standing, PersonState::Standing, 0.0f32), ("lying, yaw 0", Posture::OnFloor, PersonState::LyingOnFloor, 0.0), ("lying, yaw pi/2", Posture::OnFloor, PersonState::LyingOnFloor, std::f32::consts::FRAC_PI_2)];
    let mut seen_elsewhere = 0usize;
    for (region, pts, step) in [("the new strip y 4.0-4.72", cells(strip_y0, hi[1] - 0.06, 0.25), 0.25f32), ("the rest of the bedroom y 0-4.0", cells(lo[1] + 0.06, strip_y0, 0.5), 0.5)] {
        let mut blind = Vec::new();
        for (name, posture, state, yaw) in poses {
            let (mut valid, mut seen, mut in_reach, mut snrs) = (0usize, 0usize, 0usize, Vec::new());
            let mut rejected: BTreeMap<String, usize> = BTreeMap::new();
            for &q in &pts {
                let frame = resident_frame(&apt, q, yaw, posture, state, 0.0);
                // Physical poses only: the standing disc, the lying body's footprint.
                let clashes = clashes(&cam, &apt, &frame);
                if !clashes.is_empty() {
                    *rejected.entry(clashes.join(" + ")).or_default() += 1;
                    continue;
                }
                valid += 1;
                let n = cam.capture(&frame, 0).image.px.iter().filter(|p| p.class == vigil_optics::scene::Class::Person as u8).count();
                if n > 0 {
                    seen += 1;
                } else {
                    let c = cam.fisheye().position;
                    let chest = torso(q, yaw, posture, 0.0).chest;
                    let on_line = sight_blockers(&apt.layout, [c.x as f32, c.y as f32, c.z as f32], [chest.x as f32, chest.y as f32, chest.z as f32]);
                    blind.push(format!(
                        "{region}, {name}: unseen at ({:.2}, {:.2}), a {step} m cell = {:.4} m2; on the line to the chest: {}",
                        q[0],
                        q[1],
                        step * step,
                        if on_line.is_empty() { "nothing (outside the image)".to_string() } else { on_line.join(", ") }
                    ));
                }
                let chest = torso(q, yaw, posture, 0.0).chest;
                in_reach += usize::from((chest - mount.pos).norm() <= c_reach);
                snrs.push(ch.snr_db(chest, 1.0));
            }
            snrs.sort_by(f64::total_cmp);
            let pct = |k: usize| snrs.get(k).copied().unwrap_or(f64::NAN);
            let why: Vec<String> = rejected.iter().map(|(k, n)| format!("{n} into {k}")).collect();
            println!(
                "coverage B, {region}, {name}: {} cells, {} rejected as unphysical ({}); {valid} physical ({:.2} m2 at {step} m): room camera sees {seen}; ceiling radar window (+cutoff {c_reach:.3} m) holds {in_reach}; channel SNR min {:.1}, median {:.1}, max {:.1} dB",
                pts.len(),
                pts.len() - valid,
                if why.is_empty() { "none".into() } else { why.join(", ") },
                valid as f32 * step * step,
                pct(0),
                pct(snrs.len() / 2),
                pct(snrs.len().saturating_sub(1))
            );
            if !region.starts_with("the new") {
                seen_elsewhere += seen;
            }
        }
        for b in &blind {
            println!("coverage B, camera-blind: {b}");
        }
    }
    assert!(seen_elsewhere > 0, "the control: the room camera sees someone in the bedroom");
}
