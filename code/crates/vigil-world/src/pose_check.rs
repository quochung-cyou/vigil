//! The pose check of the N-07 and N-12 decision record: whether a resident's
//! pose is physical (its body goes into no wall and no item), and the
//! en-suite's physical lying poses. Test code: compiled for this crate's
//! tests and under the `n07-record` feature (dev-dependencies only), as
//! `apartment::n07` is. The room camera's coverage (`camera_node` M1 and the
//! bedroom cells), the bedroom strip (tests/bathroom_radar_reach.rs) and the
//! pendant's presses from the en-suite floor (tests/pendant.rs) all take
//! their poses from here.
//!
//! The footprints: standing, the people map's 0.22 m disc about the pelvis;
//! lying, the drawn body's own outline on the floor (`LyingBody`: the posed
//! mesh the renderer draws, every triangle projected onto the floor and
//! rasterised conservatively at `OUTLINE_CELL_M`, so it may reach up to one
//! cell past the true outline). Before N-12's sampler it was the mesh's
//! bounding box, 0.80 × 1.58 m at the quarter turns, which rejected most
//! lying poses beside walls and furniture.
//!
//! What the room camera sees of a pose (`person_pixels`) is M1's measure,
//! the person pixels of the captured image, computed only where they can
//! be: the renderer's class rule (each pixel's majority class over its
//! `SAMPLES_PER_AXIS`² rays' first hits, ties to the nearer) over the pixels
//! the body's bounds project into, the body's mesh hit with the ray moved
//! into its frame. It equals the capture's count
//! (`the_person_pixels_are_the_captures`).

use crate::apartment::Apartment;
use crate::camera_node::{CeilingCamera, Variation};
use crate::footprint::{body_clashes, body_clashes_among, BodyFootprint};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::f32::consts::FRAC_PI_2;
use std::sync::{Arc, Mutex, OnceLock};
use vigil_contract::{LightMode, PersonFrame, Posture, RobotMode, RobotState, WorldFrame};
use vigil_core::state::{PersonState, Role};
use vigil_optics::geometry::{Ray, Shape, V3};
use vigil_optics::scene::{Class, Scene};

/// The lying outline's raster cell, m.
pub const OUTLINE_CELL_M: f32 = 0.01;

/// The people map's body radius (vigil-robot give_way::BODY_RADIUS_M).
pub const STANDING_RADIUS_M: f32 = 0.22;

/// The apartment's room camera as commissioned (apartment 1's sensors).
pub fn room_camera(apt: &Apartment) -> CeilingCamera {
    let mount = crate::radar_link::commissioned_ceiling_radar(&apt.layout).expect("the apartment layout has a bed");
    let sensors = crate::world::apartment_sensors(1, &mount);
    CeilingCamera::new(&apt.layout, &crate::devices::robot_spec(), &sensors, 1, Variation::default()).expect("the room camera")
}

/// One frame with the resident alone at `pos`, the robot docked.
pub fn resident_frame(apt: &Apartment, pos: [f32; 2], yaw: f32, posture: Posture, state: PersonState, support_m: f32) -> WorldFrame {
    let dock = apt.places.robot_dock;
    WorldFrame {
        t: 0.0,
        people: vec![PersonFrame {
            id: "resident-1".into(),
            role: Role::Resident,
            position: pos,
            yaw_rad: yaw,
            support_height_m: support_m,
            posture,
            truth_state: state,
            breath_m: 0.0,
            breath_abdomen_m: 0.0,
            lying_side: Default::default(),
            duvet: Default::default(),
            body: None,
        }],
        robot: RobotState {
            position: [dock.x, dock.y],
            yaw_rad: dock.yaw,
            linear_speed_m_s: 0.0,
            neck_m: 0.7,
            head_pitch_rad: -0.3,
            mode: RobotMode::Docked,
            light: LightMode::Off,
            path: vec![],
            battery_pct: 100.0,
            towing: None,
            shutter_open: false,
            lidar: vec![],
        },
        objects: vec![],
        room_light: 0.0,
        // No door state: the bathroom door's leaf is not drawn, the doorway
        // an open gap (as the coverage was measured; the open leaf's own
        // shadow in the room camera's view is not measured here).
        doors: vec![],
    }
}

/// What `frame`'s first person's body goes into (`footprint::body_clashes`):
/// standing, the disc; lying (any other posture on the floor), the drawn
/// body's outline (`LyingBody`). Empty: the pose is physical.
pub fn clashes(_cam: &CeilingCamera, apt: &Apartment, frame: &WorldFrame) -> Vec<String> {
    let p = &frame.people[0];
    match p.posture {
        Posture::Standing | Posture::Walking => body_clashes(&apt.layout, BodyFootprint::Disc(p.position, STANDING_RADIUS_M)),
        _ => {
            let b = posed_body(p.posture, p.truth_state, p.yaw_rad);
            body_clashes(&apt.layout, b.footprint(p.position))
        }
    }
}

/// A posed body at the origin, heading `yaw`: the mesh the renderer draws
/// (vigil-optics `people::person`) and, on the floor, its outline. The body
/// at a pelvis `p` is this one moved by `p` (`the_body_moves_rigidly_with_its_pelvis`).
pub struct PosedBody {
    pub posture: Posture,
    pub yaw: f32,
    /// The mesh as one scene (a ray from the world is moved by −pelvis).
    pub scene: Scene,
    pub bounds: vigil_optics::geometry::Aabb,
    /// The outline: the centres of the `OUTLINE_CELL_M` cells any projected
    /// triangle overlaps, relative to the pelvis.
    pub cells: Vec<[f32; 2]>,
    /// The chest point (vigil-world's torso), relative to the pelvis.
    pub chest: [f32; 3],
}

impl PosedBody {
    /// The outline at pelvis `p` (lying), as `footprint::body_clashes` takes it.
    pub fn footprint(&self, p: [f32; 2]) -> BodyFootprint<'_> {
        BodyFootprint::Cells { cells: &self.cells, at: p, half: OUTLINE_CELL_M / 2.0 }
    }

    /// The outline's area, m².
    pub fn outline_m2(&self) -> f32 {
        self.cells.len() as f32 * OUTLINE_CELL_M * OUTLINE_CELL_M
    }
}

/// The person frame of a body alone at `pos`.
fn person_at(pos: [f32; 2], yaw: f32, posture: Posture, state: PersonState) -> PersonFrame {
    PersonFrame {
        id: "resident-1".into(),
        role: Role::Resident,
        position: pos,
        yaw_rad: yaw,
        support_height_m: 0.0,
        posture,
        truth_state: state,
        breath_m: 0.0,
        breath_abdomen_m: 0.0,
        lying_side: Default::default(),
        duvet: Default::default(),
        body: None,
    }
}

/// Does the triangle `t` (floor plan) overlap the axis-aligned square at
/// `c`, half side `h`? Separating axes: the square's two and the
/// triangle's edge normals (a triangle seen edge-on is its segment).
fn triangle_overlaps_square(t: [[f32; 2]; 3], c: [f32; 2], h: f32) -> bool {
    let sq = [[c[0] - h, c[1] - h], [c[0] + h, c[1] - h], [c[0] + h, c[1] + h], [c[0] - h, c[1] + h]];
    let mut axes = vec![[1.0f32, 0.0], [0.0, 1.0]];
    for k in 0..3 {
        let (a, b) = (t[k], t[(k + 1) % 3]);
        let n = [b[1] - a[1], a[0] - b[0]];
        if n[0].abs() + n[1].abs() > 1e-9 {
            axes.push(n);
        }
    }
    axes.iter().all(|ax| {
        let proj = |p: &[f32; 2]| p[0] * ax[0] + p[1] * ax[1];
        let (t0, t1) = t.iter().map(proj).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let (s0, s1) = sq.iter().map(proj).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        t1 >= s0 && s1 >= t0
    })
}

/// The posed body of `posture` (`state`) at heading `yaw`, built once per
/// (posture, heading).
pub fn posed_body(posture: Posture, state: PersonState, yaw: f32) -> Arc<PosedBody> {
    type Cache = Mutex<HashMap<(u8, u32), Arc<PosedBody>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let key = (posture as u8, yaw.to_bits());
    if let Some(b) = CACHE.get_or_init(Default::default).lock().expect("the body cache").get(&key) {
        return b.clone();
    }
    let object = vigil_optics::people::person(&person_at([0.0, 0.0], yaw, posture, state));
    let s = OUTLINE_CELL_M;
    let mut cells: HashSet<(i32, i32)> = HashSet::new();
    for prim in &object.prims {
        let Shape::Mesh(m) = &prim.shape else { continue };
        for t in &m.tris {
            let p = (*t).map(|i| [m.positions[i as usize].x as f32, m.positions[i as usize].y as f32]);
            let (lo, hi) = p.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), q| ([lo[0].min(q[0]), lo[1].min(q[1])], [hi[0].max(q[0]), hi[1].max(q[1])]));
            for i in (lo[0] / s).floor() as i32..=(hi[0] / s).floor() as i32 {
                for j in (lo[1] / s).floor() as i32..=(hi[1] / s).floor() as i32 {
                    let c = [(i as f32 + 0.5) * s, (j as f32 + 0.5) * s];
                    if !cells.contains(&(i, j)) && triangle_overlaps_square(p, c, s / 2.0) {
                        cells.insert((i, j));
                    }
                }
            }
        }
    }
    let mut cells: Vec<[f32; 2]> = cells.into_iter().map(|(i, j)| [(i as f32 + 0.5) * s, (j as f32 + 0.5) * s]).collect();
    cells.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let chest = crate::resident::body_points::torso([0.0, 0.0], yaw, posture, 0.0).chest;
    let body = Arc::new(PosedBody {
        posture,
        yaw,
        bounds: object.bounds,
        scene: Scene { objects: vec![object] },
        cells,
        chest: [chest.x as f32, chest.y as f32, chest.z as f32],
    });
    CACHE.get_or_init(Default::default).lock().expect("the body cache").entry(key).or_insert(body).clone()
}

/// A sample ray that hits nothing (`RoomView::hits`).
const NO_HIT: u8 = u8::MAX;

/// The room camera's image without the resident (the room, its fixed and
/// movable furniture, the docked robot): every pixel's sample rays, their
/// first hit's range and class, traced once.
pub struct RoomView<'a> {
    pub cam: &'a CeilingCamera,
    /// Per pixel (row-major) and sample (`SAMPLES_PER_AXIS`², row-major): the
    /// ray's direction and its first hit (range, class; `MAX_RANGE_M` and
    /// `NO_HIT` when it hits nothing).
    dirs: Vec<V3>,
    hits: Vec<(f64, u8)>,
}

pub fn room_view<'a>(cam: &'a CeilingCamera, apt: &Apartment) -> RoomView<'a> {
    room_view_with_door(cam, apt, None)
}

/// The frame's door state: the bathroom door's leaf at `open_rad`
/// (`vigil_contract::door::leaf_box`, as the renderer draws it), or none
/// (no leaf drawn, the doorway an open gap).
pub fn with_bath_door(mut frame: WorldFrame, open_rad: Option<f32>) -> WorldFrame {
    frame.doors = open_rad.map(|a| vigil_contract::DoorFrame { id: crate::apartment::BATH_DOOR_ID.into(), open_rad: a }).into_iter().collect();
    frame
}

/// `room_view` with the bathroom door's leaf at `open_rad` (`with_bath_door`).
pub fn room_view_with_door<'a>(cam: &'a CeilingCamera, apt: &Apartment, open_rad: Option<f32>) -> RoomView<'a> {
    let mut frame = with_bath_door(resident_frame(apt, [0.0, 0.0], 0.0, Posture::Standing, PersonState::Standing, 0.0), open_rad);
    frame.people.clear();
    let env = cam.frame_scene(&frame);
    let fe = cam.fisheye();
    let n = crate::camera_node::SAMPLES_PER_AXIS;
    let (w, h) = (fe.width as usize, fe.height as usize);
    let mut dirs = Vec::with_capacity(w * h * (n * n) as usize);
    for j in 0..h {
        for i in 0..w {
            for b in 0..n {
                for a in 0..n {
                    dirs.push(fe.ray_dir(i as f64 + (a as f64 + 0.5) / n as f64, j as f64 + (b as f64 + 0.5) / n as f64));
                }
            }
        }
    }
    let threads = std::thread::available_parallelism().map_or(1, |k| k.get());
    let chunk = dirs.len().div_ceil(threads);
    let mut hits = vec![(0.0, 0u8); dirs.len()];
    std::thread::scope(|s| {
        for (d, out) in dirs.chunks(chunk).zip(hits.chunks_mut(chunk)) {
            let env = &env;
            s.spawn(move || {
                for (d, o) in d.iter().zip(out.iter_mut()) {
                    *o = env
                        .intersect(&Ray { o: fe.position, d: *d }, vigil_optics::render::MAX_RANGE_M)
                        .map_or((vigil_optics::render::MAX_RANGE_M, NO_HIT), |e| (e.t, e.class as u8));
                }
            });
        }
    });
    RoomView { cam, dirs, hits }
}

/// M1's measure for `body` at pelvis `p`: the person pixels of the room
/// camera's image, counted over the pixels the body's bounds project into
/// (three pixels more each way), the nearest the chest first; with
/// `first_only`, 1 at the first one (seen) or 0.
pub fn person_pixels(view: &RoomView, body: &PosedBody, p: [f32; 2], first_only: bool) -> usize {
    let fe = view.cam.fisheye();
    let n = crate::camera_node::SAMPLES_PER_AXIS;
    let off = V3::new(p[0] as f64, p[1] as f64, 0.0);
    let (lo, hi) = (body.bounds.lo + off, body.bounds.hi + off);
    let (mut u0, mut u1, mut v0, mut v1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for ix in 0..3 {
        for iy in 0..3 {
            for iz in 0..3 {
                let f = |a: f64, b: f64, k: i32| a + (b - a) * k as f64 / 2.0;
                let q = V3::new(f(lo.x, hi.x, ix), f(lo.y, hi.y, iy), f(lo.z, hi.z, iz));
                if let Some((u, v)) = fe.project(q - fe.position) {
                    (u0, u1, v0, v1) = (u0.min(u), u1.max(u), v0.min(v), v1.max(v));
                }
            }
        }
    }
    if u0 > u1 {
        return 0;
    }
    let (w, h) = (fe.width as i64, fe.height as i64);
    let (i0, i1) = (((u0.floor() as i64) - 3).max(0), ((u1.ceil() as i64) + 3).min(w - 1));
    let (j0, j1) = (((v0.floor() as i64) - 3).max(0), ((v1.ceil() as i64) + 3).min(h - 1));
    if i0 > i1 || j0 > j1 {
        return 0;
    }
    let chest = V3::new(body.chest[0] as f64, body.chest[1] as f64, body.chest[2] as f64) + off;
    let (cu, cv) = fe.project(chest - fe.position).unwrap_or(((u0 + u1) / 2.0, (v0 + v1) / 2.0));
    let mut pixels: Vec<(i64, i64)> = (j0..=j1).flat_map(|j| (i0..=i1).map(move |i| (i, j))).collect();
    pixels.sort_by(|a, b| {
        let d = |q: &(i64, i64)| (q.0 as f64 + 0.5 - cu).powi(2) + (q.1 as f64 + 0.5 - cv).powi(2);
        d(a).total_cmp(&d(b))
    });
    let mut count = 0;
    let nn = (n * n) as usize;
    let origin = fe.position - off;
    for (i, j) in pixels {
        let mut hits = [0u32; Class::ALL.len()];
        let mut range = [0f64; Class::ALL.len()];
        let k0 = (j as usize * fe.width as usize + i as usize) * nn;
        for k in k0..k0 + nn {
            let (t_env, class) = view.hits[k];
            if let Some(h) = body.scene.intersect(&Ray { o: origin, d: view.dirs[k] }, t_env) {
                hits[Class::Person as usize] += 1;
                range[Class::Person as usize] += h.t;
            } else if class == NO_HIT {
                hits[Class::None as usize] += 1;
            } else {
                hits[class as usize] += 1;
                range[class as usize] += t_env;
            }
        }
        // The renderer's rule: the majority class, ties to the nearer surface.
        let best = (0..hits.len())
            .filter(|&c| hits[c] > 0)
            .max_by(|&x, &y| {
                let (rx, ry) = (range[x] / hits[x] as f64, range[y] / hits[y] as f64);
                hits[x].cmp(&hits[y]).then(ry.total_cmp(&rx))
            })
            .unwrap_or(0);
        if best == Class::Person as usize {
            count += 1;
            if first_only {
                return 1;
            }
        }
    }
    count
}

/// What `body_clashes_among` says of the body at pelvis `p` (standing: the
/// disc; lying: the outline), among `obstacles` (`footprint::named_obstacles`).
pub fn clashes_among(obstacles: &[(String, vigil_nav::shape::Rect)], body: &PosedBody, p: [f32; 2]) -> Vec<String> {
    match body.posture {
        Posture::Standing | Posture::Walking => body_clashes_among(obstacles, BodyFootprint::Disc(p, STANDING_RADIUS_M)),
        _ => body_clashes_among(obstacles, body.footprint(p)),
    }
}

/// A physical lying pose: the pelvis and heading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lying {
    pub pelvis: [f32; 2],
    pub yaw: f32,
    /// The body's west edge (it lies back across the en-suite's threshold when
    /// this is west of the room's wall line).
    pub west_x: f32,
}

/// The en-suite's lying poses: the pelvis on a `step` grid over the
/// en-suite (its room's polygon's bounds), at the four quarter turns.
#[derive(Debug, Default)]
pub struct EnSuiteLying {
    pub tried: usize,
    /// The bounds the grid covers, [x0, y0, x1, y1].
    pub over: [f32; 4],
    /// Physical, the body all in the en-suite (east of its wall line x0).
    pub inside: Vec<Lying>,
    /// Physical, lying back across the threshold onto the bedroom's floor.
    pub across: Vec<Lying>,
    /// The rejected ones, by what the body goes into.
    pub rejected: BTreeMap<String, usize>,
}

pub fn en_suite_lying(_cam: &CeilingCamera, apt: &Apartment, step: f32) -> EnSuiteLying {
    let bath = apt.layout.rooms.iter().find(|r| r.id == "bathroom").expect("the en-suite");
    let lo = [bath.polygon.iter().map(|q| q[0]).fold(f32::MAX, f32::min), bath.polygon.iter().map(|q| q[1]).fold(f32::MAX, f32::min)];
    let hi = [bath.polygon.iter().map(|q| q[0]).fold(f32::MIN, f32::max), bath.polygon.iter().map(|q| q[1]).fold(f32::MIN, f32::max)];
    let mut out = EnSuiteLying { over: [lo[0], lo[1], hi[0], hi[1]], ..Default::default() };
    let obstacles = crate::footprint::named_obstacles(&apt.layout);
    let mut y = lo[1] + step / 2.0;
    while y < hi[1] {
        let mut x = lo[0] + step / 2.0;
        while x < hi[0] {
            for k in 0..4 {
                let yaw = vigil_nav::geom::wrap(k as f32 * FRAC_PI_2);
                out.tried += 1;
                let body = posed_body(Posture::OnFloor, PersonState::LyingOnFloor, yaw);
                let c = clashes_among(&obstacles, &body, [x, y]);
                if !c.is_empty() {
                    *out.rejected.entry(c.join(" + ")).or_default() += 1;
                    continue;
                }
                let west_x = x + body.cells.iter().map(|c| c[0]).fold(f32::MAX, f32::min) - OUTLINE_CELL_M / 2.0;
                let pose = Lying { pelvis: [x, y], yaw, west_x };
                if west_x >= lo[0] {
                    out.inside.push(pose);
                } else {
                    out.across.push(pose);
                }
            }
            x += step;
        }
        y += step;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_4, PI};

    /// The body at a pelvis is the body at the origin moved there: every
    /// vertex of every mesh part, lying and standing, at three headings.
    #[test]
    fn the_body_moves_rigidly_with_its_pelvis() {
        for (posture, state) in [(Posture::OnFloor, PersonState::LyingOnFloor), (Posture::Standing, PersonState::Standing)] {
            for yaw in [0.0f32, 0.7, 2.3] {
                let at0 = posed_body(posture, state, yaw);
                for p in [[1.3f32, 2.1], [3.7, 0.9]] {
                    let moved = vigil_optics::people::person(&person_at(p, yaw, posture, state));
                    let mut worst = 0.0f64;
                    for (a, b) in at0.scene.objects[0].prims.iter().zip(&moved.prims) {
                        let (Shape::Mesh(a), Shape::Mesh(b)) = (&a.shape, &b.shape) else { continue };
                        assert_eq!(a.positions.len(), b.positions.len());
                        for (u, v) in a.positions.iter().zip(&b.positions) {
                            worst = worst.max((u.x + p[0] as f64 - v.x).abs()).max((u.y + p[1] as f64 - v.y).abs()).max((u.z - v.z).abs());
                        }
                    }
                    assert!(worst < 1e-4, "{posture:?} at {p:?}, yaw {yaw}: {worst} m");
                }
            }
        }
    }

    /// The lying outline against its bounding box, at a quarter turn and at
    /// 45°: printed (`--nocapture`); the outline lies inside the box.
    #[test]
    fn the_lying_outline_against_its_bounding_box() {
        for yaw in [0.0f32, FRAC_PI_4] {
            let b = posed_body(Posture::OnFloor, PersonState::LyingOnFloor, yaw);
            let (w, d) = ((b.bounds.hi.x - b.bounds.lo.x) as f32, (b.bounds.hi.y - b.bounds.lo.y) as f32);
            println!("lying, yaw {yaw:.3}: outline {:.3} m2 ({} cells of {OUTLINE_CELL_M} m), its box {w:.2} x {d:.2} m = {:.3} m2", b.outline_m2(), b.cells.len(), w * d);
            let h = OUTLINE_CELL_M as f64;
            assert!(b.cells.iter().all(|c| (c[0] as f64) > b.bounds.lo.x - h && (c[0] as f64) < b.bounds.hi.x + h && (c[1] as f64) > b.bounds.lo.y - h && (c[1] as f64) < b.bounds.hi.y + h));
            assert!(b.outline_m2() < w * d);
        }
    }

    /// `person_pixels` is M1's count: the person pixels of the captured
    /// image, pose by pose (lying and standing, in the open, by the walls
    /// and furniture, in the en-suite and across its threshold, at headings
    /// off the quarter turns), on B; and with `first_only` it says whether
    /// there is one.
    #[test]
    fn the_person_pixels_are_the_captures() {
        let apt = crate::apartment::build();
        let cam = room_camera(&apt);
        let view = room_view(&cam, &apt);
        let lying = (Posture::OnFloor, PersonState::LyingOnFloor);
        let standing = (Posture::Standing, PersonState::Standing);
        for (p, yaw, (posture, state)) in [
            ([2.0f32, 1.5], 0.0f32, lying),
            ([0.5, 4.2], FRAC_PI_4, lying),
            ([3.9, 0.6], FRAC_PI_2, lying),
            ([1.2, 3.9], 5.0 * PI / 12.0, lying),
            ([2.6, 4.45], -FRAC_PI_2, lying),
            ([5.6, 3.3], PI, lying),
            ([6.4, 4.0], FRAC_PI_2, lying),
            ([4.3, 4.0], 0.0, lying),
            ([1.0, 0.8], 1.0, standing),
            ([3.0, 3.85], 2.0, standing),
            ([5.4, 2.9], 0.3, standing),
        ] {
            let body = posed_body(posture, state, yaw);
            let fast = person_pixels(&view, &body, p, false);
            let first = person_pixels(&view, &body, p, true);
            let captured = cam.capture(&resident_frame(&apt, p, yaw, posture, state, 0.0), 0).image.px.iter().filter(|q| q.class == Class::Person as u8).count();
            println!("person pixels, {posture:?} at ({:.2}, {:.2}), yaw {yaw:+.3}: {fast} (capture {captured}), first-only {first}", p[0], p[1]);
            assert_eq!(fast, captured, "{posture:?} at {p:?}, yaw {yaw}");
            assert_eq!(first, usize::from(captured > 0));
        }
    }
}
