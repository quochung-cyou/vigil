//! Random scenes in the camera's room for training and testing: one
//! resident in any of the perceived postures (uniformly, so rare postures
//! such as being on the floor are as frequent as sleeping), sometimes a
//! carer, the robot and the walking aid placed where they can really be,
//! and the camera installation itself varied (mount, axis, LED, moonlight;
//! with `InstallDraw::Rv1` the real-video plan's spread of ceiling height,
//! attitude and lens).

use rand::Rng;
use rand_chacha::ChaCha8Rng;
use vigil_contract::{
    DoorFrame, Furniture, FurnitureKind, Layout, ObjectFrame, OpeningKind, PerceivedPosture, PersonFrame,
    Posture, RobotState, WorldFrame,
};
use vigil_core::state::{PersonState, Role};
use vigil_world::apartment::Places;
use vigil_world::camera_node::{Spread, Variation};

/// Seat height of the armchair, m [D] (typical high-seat armchair for older people).
pub const ARMCHAIR_SEAT_M: f32 = 0.45;
/// Clearance of a standing or walking person from walls and furniture, m [D].
const BODY_MARGIN_M: f32 = 0.22;
/// Half the length of a person lying on the floor, m.
const LYING_HALF_M: f32 = 0.9;
/// A person lying on the floor is placed clear by these discs (`place`):
/// the pelvis's radius, the feet's distance from the pelvis, and the
/// radius at the head and the feet, m [D].
const LYING_PELVIS_M: f32 = 0.2;
const LYING_FEET_M: f32 = 0.8;
const LYING_ENDS_M: f32 = 0.12;
/// Resident ids drawn per sample and episode (the wing's eight residents):
/// the id chooses the figure, so both resident figures appear [D].
pub const RESIDENT_IDS: u32 = 8;

/// An oriented rectangle on the floor plan.
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub c: [f32; 2],
    pub half: [f32; 2],
    pub yaw: f32,
}

impl Rect {
    pub fn of(f: &Furniture) -> Self {
        Rect {
            c: f.position,
            half: [f.size_m[0] / 2.0, f.size_m[1] / 2.0],
            yaw: f.yaw_rad,
        }
    }
    /// Local coordinates of a world point.
    pub fn local(&self, p: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.yaw.sin_cos();
        let (dx, dy) = (p[0] - self.c[0], p[1] - self.c[1]);
        [c * dx + s * dy, -s * dx + c * dy]
    }
    pub fn world(&self, l: [f32; 2]) -> [f32; 2] {
        let (s, c) = self.yaw.sin_cos();
        [
            self.c[0] + c * l[0] - s * l[1],
            self.c[1] + s * l[0] + c * l[1],
        ]
    }
    pub fn contains(&self, p: [f32; 2], margin: f32) -> bool {
        let l = self.local(p);
        l[0].abs() <= self.half[0] + margin && l[1].abs() <= self.half[1] + margin
    }
}

pub fn point_in_polygon(poly: &[[f32; 2]], p: [f32; 2]) -> bool {
    let mut inside = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
    }
    inside
}

fn edge_distance(poly: &[[f32; 2]], p: [f32; 2]) -> f32 {
    (0..poly.len())
        .map(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len2 = dx * dx + dy * dy;
            let t = if len2 > 0.0 {
                (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            ((a[0] + t * dx - p[0]).powi(2) + (a[1] + t * dy - p[1]).powi(2)).sqrt()
        })
        .fold(f32::INFINITY, f32::min)
}

/// The camera's room and what stands in it.
#[derive(Clone, Debug)]
pub struct Stage {
    pub layout: Layout,
    pub places: Places,
    pub room: Vec<[f32; 2]>,
    pub obstacles: Vec<Rect>,
    pub bed: Rect,
    pub chair: Option<Furniture>,
    pub robot: RobotState,
}

impl Stage {
    /// `room_id`: the room the ceiling camera watches.
    pub fn new(
        layout: Layout,
        places: Places,
        room_id: &str,
        robot: RobotState,
    ) -> Result<Self, String> {
        let room = layout
            .rooms
            .iter()
            .find(|r| r.id == room_id)
            .ok_or_else(|| format!("layout has no room {room_id}"))?
            .polygon
            .clone();
        let in_room: Vec<&Furniture> = layout
            .furniture
            .iter()
            .filter(|f| !f.movable && point_in_polygon(&room, f.position))
            .collect();
        let bed = in_room
            .iter()
            .find(|f| f.kind == FurnitureKind::Bed)
            .map(|f| Rect::of(f))
            .ok_or("no bed in the camera's room")?;
        let chair = in_room
            .iter()
            .find(|f| f.kind == FurnitureKind::Armchair)
            .map(|f| (*f).clone());
        let obstacles = in_room
            .iter()
            .filter(|f| f.kind != FurnitureKind::RobotDock)
            .map(|f| Rect::of(f))
            .collect();
        Ok(Stage {
            layout,
            places,
            room,
            obstacles,
            bed,
            chair,
            robot,
        })
    }

    /// This stage with another furniture arrangement (obstacles and chair from `layout`).
    pub fn for_layout(&self, layout: &Layout) -> Stage {
        Stage {
            obstacles: layout
                .furniture
                .iter()
                .filter(|f| {
                    !f.movable
                        && f.kind != FurnitureKind::RobotDock
                        && point_in_polygon(&self.room, f.position)
                })
                .map(Rect::of)
                .collect(),
            chair: layout
                .furniture
                .iter()
                .find(|f| {
                    f.kind == FurnitureKind::Armchair && point_in_polygon(&self.room, f.position)
                })
                .cloned(),
            layout: layout.clone(),
            ..self.clone()
        }
    }

    /// Clear floor for a body of radius `margin` at `p`.
    pub fn free(&self, p: [f32; 2], margin: f32) -> bool {
        point_in_polygon(&self.room, p)
            && edge_distance(&self.room, p) >= margin
            && self.obstacles.iter().all(|r| !r.contains(p, margin))
    }

    pub fn free_point(&self, rng: &mut ChaCha8Rng, margin: f32) -> [f32; 2] {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in &self.room {
            x0 = x0.min(p[0]);
            y0 = y0.min(p[1]);
            x1 = x1.max(p[0]);
            y1 = y1.max(p[1]);
        }
        for _ in 0..10_000 {
            let p = [rng.gen_range(x0..x1), rng.gen_range(y0..y1)];
            if self.free(p, margin) {
                return p;
            }
        }
        self.places.standing_at_bed
    }

    /// The bed's long side nearest the room (where one sits and stands up): +1 or -1 in bed-local y.
    fn edge_side(&self) -> f32 {
        if self.bed.local(self.places.standing_at_bed)[1] >= 0.0 {
            1.0
        } else {
            -1.0
        }
    }
}

/// Where a body is: pelvis floor position, heading and the height of what it rests on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct At {
    pub pos: [f32; 2],
    pub yaw: f32,
    pub support: f32,
}

pub fn person_frame(
    id: &str,
    role: Role,
    posture: PerceivedPosture,
    at: At,
    breath: f32,
    with_aid: bool,
) -> PersonFrame {
    let At { pos, yaw, support } = at;
    use PerceivedPosture as P;
    let (p, s) = match posture {
        P::LyingInBed => (Posture::Lying, PersonState::LyingInBed),
        P::SittingInBed => (Posture::Sitting, PersonState::SittingInBed),
        P::SittingOnBedEdge => (Posture::Sitting, PersonState::SittingOnBedEdge),
        P::Standing => (Posture::Standing, PersonState::Standing),
        P::Walking if with_aid => (Posture::Walking, PersonState::WalkingWithAid),
        P::Walking => (Posture::Walking, PersonState::Walking),
        P::SittingInChair => (Posture::Sitting, PersonState::SittingInChair),
        P::LyingOnFloor => (Posture::OnFloor, PersonState::LyingOnFloor),
        P::SittingOnFloor => (Posture::Sitting, PersonState::SittingOnFloor),
    };
    PersonFrame {
        id: id.into(),
        role,
        position: pos,
        yaw_rad: yaw,
        support_height_m: support,
        posture: p,
        truth_state: s,
        breath_m: breath,
        breath_abdomen_m: 0.0,
        lying_side: Default::default(),
        duvet: Default::default(),
        body: None,
    }
}

/// A person in `posture` at a place where that posture happens.
pub fn place(
    stage: &Stage,
    rng: &mut ChaCha8Rng,
    id: &str,
    role: Role,
    posture: PerceivedPosture,
    with_aid: bool,
) -> Option<PersonFrame> {
    use PerceivedPosture as P;
    let bed = stage.bed;
    let side = stage.edge_side();
    let m = stage.places.mattress_m;
    let breath = rng.gen_range(-0.004..0.004);
    let jitter = |rng: &mut ChaCha8Rng, a: f32| rng.gen_range(-a..a);
    let (pos, yaw, support) = match posture {
        P::LyingInBed => {
            let l = [rng.gen_range(-0.05..0.3), rng.gen_range(-0.15..0.15)];
            (
                bed.world(l),
                bed.yaw + std::f32::consts::PI + jitter(rng, 0.15),
                m,
            )
        }
        P::SittingInBed => {
            let l = [rng.gen_range(-0.55..-0.3), rng.gen_range(-0.15..0.15)];
            (bed.world(l), bed.yaw + jitter(rng, 0.25), m)
        }
        P::SittingOnBedEdge => {
            let l = [rng.gen_range(-0.45..0.55), side * (bed.half[1] - 0.12)];
            (
                bed.world(l),
                bed.yaw + side * std::f32::consts::FRAC_PI_2 + jitter(rng, 0.3),
                m,
            )
        }
        P::SittingInChair => {
            let c = stage.chair.as_ref()?;
            let face = c.seat_facing_rad();
            let p = [
                c.position[0] + 0.05 * face.cos(),
                c.position[1] + 0.05 * face.sin(),
            ];
            (p, face + jitter(rng, 0.15), ARMCHAIR_SEAT_M)
        }
        P::Standing | P::Walking | P::SittingOnFloor => (
            stage.free_point(rng, BODY_MARGIN_M),
            rng.gen_range(-std::f32::consts::PI..std::f32::consts::PI),
            0.0,
        ),
        P::LyingOnFloor => {
            let mut found = None;
            for _ in 0..200 {
                let p = stage.free_point(rng, LYING_PELVIS_M);
                let yaw: f32 = rng.gen_range(-std::f32::consts::PI..std::f32::consts::PI);
                let (s, c) = yaw.sin_cos();
                let head = [p[0] + c * LYING_HALF_M, p[1] + s * LYING_HALF_M];
                let feet = [p[0] - c * LYING_FEET_M, p[1] - s * LYING_FEET_M];
                if stage.free(head, LYING_ENDS_M) && stage.free(feet, LYING_ENDS_M) {
                    found = Some((p, yaw));
                    break;
                }
            }
            let (p, yaw) = found?;
            (p, yaw, 0.0)
        }
    };
    Some(person_frame(
        id,
        role,
        posture,
        At { pos, yaw, support },
        breath,
        with_aid,
    ))
}

/// One labelled scene: the world frame, each person's true posture, the
/// furniture arrangement and the camera installation.
#[derive(Clone, Debug)]
pub struct Sample {
    pub frame: WorldFrame,
    pub postures: Vec<PerceivedPosture>,
    pub layout: Layout,
    pub variation: Variation,
    /// The bathroom door's leaf was turned to a random angle
    /// (`sample_with_door_random`), not set as the residents set it.
    pub door_random: bool,
    /// Random angles refused because the leaf met someone before one
    /// cleared everyone, and whether none of `DOOR_RANDOM_TRIES` did (the
    /// residents' door then kept).
    pub door_redraws: u32,
    pub door_gave_up: bool,
    /// Scenes refused before this one because the residents' door met
    /// someone (`sample`).
    pub scene_redraws: u32,
    /// How a V2 draw placed the walker (`WalkerDraw::V2`: "rest: NAME",
    /// "rest place: NAME", "free" or "pushed"); None for V1.
    pub walker_draw: Option<String>,
}

/// The floor discs (centre, radius) a person is placed clear by, as
/// `place` places them: lying on the floor, the pelvis, the head and the
/// feet; any other posture, the pelvis at `BODY_MARGIN_M`.
pub fn body_discs(p: &PersonFrame) -> Vec<([f32; 2], f32)> {
    if p.truth_state == PersonState::LyingOnFloor {
        let (s, c) = p.yaw_rad.sin_cos();
        let at = |d: f32| [p.position[0] + c * d, p.position[1] + s * d];
        vec![(p.position, LYING_PELVIS_M), (at(LYING_HALF_M), LYING_ENDS_M), (at(-LYING_FEET_M), LYING_ENDS_M)]
    } else {
        vec![(p.position, BODY_MARGIN_M)]
    }
}

/// Whether every door leaf of `doors` (each at its angle; an opening of
/// `layout` without a leaf has none) keeps at least `LEAF_SWEEP_TOL_M`
/// (vigil-world footprint) from every disc of every person in `people`
/// (`body_discs`).
pub fn leaves_clear_people(layout: &Layout, doors: &[DoorFrame], people: &[PersonFrame]) -> bool {
    use vigil_world::footprint::{leaf_rect, LEAF_SWEEP_TOL_M};
    let discs: Vec<([f32; 2], f32)> = people.iter().flat_map(body_discs).collect();
    doors.iter().all(|d| {
        vigil_contract::door::leaf_frame(layout, &d.id).is_none_or(|f| {
            let leaf = leaf_rect(&f.at(d.open_rad));
            discs.iter().all(|&(c, r)| leaf.disc_gap(c, r) >= LEAF_SWEEP_TOL_M)
        })
    })
}

/// The door leaves of a lab frame: every leaf the World draws at rest
/// (vigil-world `world::doors_at_rest`, the World's own: the patio door
/// latched shut, the entry door at its closer's rest), with the bathroom
/// door `bath` (`bath_door`, as the residents set it) handed on top. The
/// lab's scenes are the night's [D: room light 0, the episodes' 02:00
/// clock]; the apartment has no hold-open leaf, so night changes nothing in
/// its layout.
pub fn frame_doors(layout: &Layout, bath: Option<DoorFrame>) -> Vec<DoorFrame> {
    vigil_world::world::doors_at_rest(layout, &bath.into_iter().collect::<Vec<_>>(), LAB_NIGHT)
}

/// The lab's scenes are at night (`frame_doors`).
const LAB_NIGHT: bool = true;

/// What the layouts' own checks find wrong with an arrangement, the same
/// functions the apartment's and the wing's layouts pass (vigil-world
/// `footprint`): items whose footprints overlap one another or go into a
/// wall (`overlapping`), fronts that a wall or another item comes into
/// (`blocked_fronts`), and door leaves whose swing meets an item or a wall
/// (`swept_leaves`). Empty: the arrangement may be used. One with any is
/// refused, never nudged into place.
pub fn arrangement_faults(layout: &Layout) -> Vec<String> {
    let mut out = vigil_world::footprint::overlapping(layout, &[]);
    out.extend(vigil_world::footprint::blocked_fronts(layout));
    out.extend(vigil_world::footprint::swept_leaves(layout, &[]));
    out
}

/// `layout` if it passes the layouts' own checks (`arrangement_faults`),
/// else the refusal naming every fault (`what`: the arrangement).
fn passed(layout: Layout, what: &str) -> Result<Layout, String> {
    let faults = arrangement_faults(&layout);
    if faults.is_empty() {
        Ok(layout)
    } else {
        Err(format!("{what} refused by the layouts' own checks: {}", faults.join("; ")))
    }
}

/// The candidate draws an arrangement made (`scatter_layout`,
/// `jitter_layout`), for the data run's log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Draws {
    /// Candidate places drawn for the items.
    pub drawn: u64,
    /// Candidates that passed the arrangement's own placement rules and were
    /// refused by the layouts' checks (`arrangement_faults`).
    pub refused: u64,
    /// Items left where they stood, every draw for them refused.
    pub kept: u64,
}

impl Draws {
    pub fn add(&mut self, o: &Draws) {
        self.drawn += o.drawn;
        self.refused += o.refused;
        self.kept += o.kept;
    }
}

/// Draws per item before a jittered item is left where it stands [D].
const JITTER_DRAWS: usize = 50;

/// Furniture in the room moved a little (training) [D]: each small item
/// (armchair, floor lamp, plant, nightstand) by up to 0.08 m and 0.12 rad.
/// A draw the layouts' checks refuse (`arrangement_faults`) is drawn again,
/// never nudged; after `JITTER_DRAWS` refused draws the item stays where it
/// stands. The base must pass the checks.
pub fn jitter_layout(base: &Layout, room: &[[f32; 2]], rng: &mut ChaCha8Rng, draws: &mut Draws) -> Result<Layout, String> {
    let mut l = passed(base.clone(), "the base layout")?;
    for i in 0..l.furniture.len() {
        let f = &l.furniture[i];
        let small = matches!(f.kind, FurnitureKind::Armchair | FurnitureKind::FloorLamp | FurnitureKind::Plant | FurnitureKind::Nightstand);
        if f.movable || !small || !point_in_polygon(room, f.position) {
            continue;
        }
        let was = f.clone();
        let mut placed = false;
        for _ in 0..JITTER_DRAWS {
            let mut g = was.clone();
            g.position[0] += rng.gen_range(-0.08..0.08);
            g.position[1] += rng.gen_range(-0.08..0.08);
            g.yaw_rad += rng.gen_range(-0.12..0.12);
            draws.drawn += 1;
            l.furniture[i] = g;
            if arrangement_faults(&l).is_empty() {
                placed = true;
                break;
            }
            draws.refused += 1;
        }
        if !placed {
            l.furniture[i] = was;
            draws.kept += 1;
        }
    }
    Ok(l)
}

/// The camera room's armchair, floor lamp and plant set to `places`
/// (position, and the heading where given); every other item as it stands.
fn arranged(base: &Layout, places: &[(FurnitureKind, [f32; 2], Option<f32>)]) -> Layout {
    let mut l = base.clone();
    let room = base.rooms.iter().find(|r| r.id == crate::stage::CAMERA_ROOM).map(|r| r.polygon.clone()).unwrap_or_default();
    for f in l.furniture.iter_mut().filter(|f| point_in_polygon(&room, f.position)) {
        if let Some((_, at, yaw)) = places.iter().find(|(k, _, _)| *k == f.kind) {
            f.position = *at;
            if let Some(y) = yaw {
                f.yaw_rad = *y;
            }
        }
    }
    l
}

/// The held-out arrangement for the test split: armchair, lamp and plant in
/// other places (never seen in training) [D]: the armchair beside the bed's
/// foot end and below the wardrobe, facing into the room; the lamp beside
/// the wardrobe; the plant in the south-west corner. Re-derived for the
/// en-suite layout B (ledger N-07), where the bed's foot end and the
/// wardrobe's front must be free (vigil-world `footprint`): it was the
/// armchair at (2.65, 3.0) and the lamp at (2.55, 3.75), and it moved every
/// plant, the living room's too. Refused if the layouts' checks find a fault.
pub fn held_out_layout(base: &Layout) -> Result<Layout, String> {
    use FurnitureKind as K;
    let places = [(K::Armchair, [3.25, 3.0], Some(0.0)), (K::FloorLamp, [2.3, 3.75], None), (K::Plant, [0.35, 0.4], None)];
    passed(arranged(base, &places), "held-out arrangement v1")
}

/// The held-out arrangement of the v2 test split, fixed on 2026-11-12 before
/// any v2 model was trained [D]: the armchair against the east wall between
/// the two doors, facing into the room; the lamp by the south wall; the
/// plant beside the wardrobe. The v1 test arrangement (`held_out_layout`)
/// motivated v2's furniture scattering, so v2 is tested on this one instead.
/// Re-derived for layout B (as v1): the plant was at (2.5, 3.8), in the
/// wardrobe's front. Refused if the layouts' checks find a fault.
pub fn held_out_layout_v2(base: &Layout) -> Result<Layout, String> {
    use FurnitureKind as K;
    let places = [(K::Armchair, [3.95, 2.0], Some(std::f32::consts::PI)), (K::FloorLamp, [1.0, 0.3], None), (K::Plant, [2.3, 3.8], None)];
    passed(arranged(base, &places), "held-out arrangement v2")
}

/// Clearance kept between scattered furniture and walls, other furniture,
/// doors and the care zones, m [D].
const SCATTER_CLEAR_M: f32 = 0.1;
/// Doorways kept free of scattered furniture: door centre to footprint, m [D].
const DOOR_CLEAR_M: f32 = 0.9;
/// Clearance from the robot dock: the docked robot's diameter (0.46 m) plus margin [D].
const DOCK_CLEAR_M: f32 = 0.55;

/// Corners of an oriented rectangle grown by `m`.
fn corners(r: &Rect, m: f32) -> [[f32; 2]; 4] {
    let (hx, hy) = (r.half[0] + m, r.half[1] + m);
    [
        r.world([-hx, -hy]),
        r.world([hx, -hy]),
        r.world([hx, hy]),
        r.world([-hx, hy]),
    ]
}

/// Whether two oriented rectangles overlap (separating-axis test).
pub fn rects_overlap(a: &Rect, b: &Rect, margin: f32) -> bool {
    let (ca, cb) = (corners(a, margin), corners(b, 0.0));
    for r in [a, b] {
        for axis in [r.yaw, r.yaw + std::f32::consts::FRAC_PI_2] {
            let (s, c) = axis.sin_cos();
            let proj = |p: &[f32; 2]| p[0] * c + p[1] * s;
            let (amin, amax) = ca
                .iter()
                .map(proj)
                .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
            let (bmin, bmax) = cb
                .iter()
                .map(proj)
                .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
            if amax < bmin || bmax < amin {
                return false;
            }
        }
    }
    true
}

/// Centre points of the doors in the walls of `room`, floor plan.
pub fn room_doors(layout: &Layout, room: &[[f32; 2]]) -> Vec<[f32; 2]> {
    layout
        .openings
        .iter()
        .filter(|o| o.kind == OpeningKind::Door)
        .filter_map(|o| {
            let w = layout.walls.iter().find(|w| w.id == o.wall_id)?;
            let (dx, dy) = (w.b[0] - w.a[0], w.b[1] - w.a[1]);
            let len = (dx * dx + dy * dy).sqrt().max(1e-6);
            let k = (o.offset_m + o.width_m / 2.0) / len;
            let p = [w.a[0] + dx * k, w.a[1] + dy * k];
            (edge_distance(room, p) <= 0.2).then_some(p)
        })
        .collect()
}

/// The camera room's small furniture (armchair, floor lamp, plant) placed
/// anywhere free with any heading, so the model learns those objects and
/// the postures at them, not their places (training only) [D]. Free: inside
/// the room clear of walls, of the other furniture, of the doorways and of
/// the care zones (this search's own margins), and then passing the layouts'
/// checks (`arrangement_faults`): a place they refuse is drawn again, never
/// nudged. An item that finds no place in 200 draws stays where it is. The
/// base must pass the checks.
pub fn scatter_layout(base: &Layout, room: &[[f32; 2]], rng: &mut ChaCha8Rng, draws: &mut Draws) -> Result<Layout, String> {
    let mut l = passed(base.clone(), "the base layout")?;
    let doors = room_doors(base, room);
    let zones: Vec<Rect> = base
        .zones
        .iter()
        .filter(|z| z.polygon.len() >= 3)
        .map(|z| bounding_rect(&z.polygon))
        .collect();
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in room {
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
    }
    let movable: Vec<usize> = (0..l.furniture.len())
        .filter(|&i| {
            let f = &l.furniture[i];
            !f.movable
                && matches!(
                    f.kind,
                    FurnitureKind::Armchair | FurnitureKind::FloorLamp | FurnitureKind::Plant
                )
                && point_in_polygon(room, f.position)
        })
        .collect();
    for &i in &movable {
        let mut placed = false;
        for _ in 0..200 {
            let mut f = l.furniture[i].clone();
            f.position = [rng.gen_range(x0..x1), rng.gen_range(y0..y1)];
            f.yaw_rad = rng.gen_range(-std::f32::consts::PI..std::f32::consts::PI);
            draws.drawn += 1;
            let r = Rect::of(&f);
            let reach = r.half[0].hypot(r.half[1]);
            let inside = corners(&r, SCATTER_CLEAR_M)
                .iter()
                .all(|c| point_in_polygon(room, *c) && edge_distance(room, *c) >= 0.02);
            let clear_of_furniture = l.furniture.iter().enumerate().all(|(j, g)| {
                // The docked robot (Ø 0.46 m) stands in front of its dock.
                let m = if g.kind == FurnitureKind::RobotDock {
                    DOCK_CLEAR_M
                } else {
                    SCATTER_CLEAR_M
                };
                j == i
                    || g.movable
                    || !point_in_polygon(room, g.position)
                    || !rects_overlap(&r, &Rect::of(g), m)
            });
            let clear_of_doors = doors.iter().all(|d| {
                ((d[0] - f.position[0]).powi(2) + (d[1] - f.position[1]).powi(2)).sqrt()
                    >= DOOR_CLEAR_M + reach
            });
            let clear_of_zones = zones.iter().all(|z| !rects_overlap(&r, z, SCATTER_CLEAR_M));
            if !(inside && clear_of_furniture && clear_of_doors && clear_of_zones) {
                continue;
            }
            let was = std::mem::replace(&mut l.furniture[i], f);
            if arrangement_faults(&l).is_empty() {
                placed = true;
                break;
            }
            l.furniture[i] = was;
            draws.refused += 1;
        }
        if !placed {
            draws.kept += 1;
        }
    }
    Ok(l)
}

/// The bathroom door (vigil-world `apartment::BATH_DOOR_ID`) in a frame of
/// `layout`, set as the residents set it (vigil-day `BathDoorHabit`, the
/// roster's): at their own habit while `resident_id` is in the bathroom, and
/// open, square to the wall, while they are not. Every resident opens it
/// fully to come out and nobody closes it behind them, and every run starts
/// with it open (vigil-wing `door`). None in a layout whose door has no leaf:
/// drawn as a gap, as before leaves.
pub fn bath_door(layout: &Layout, resident_id: &str, in_bathroom: bool) -> Option<DoorFrame> {
    use vigil_world::apartment::BATH_DOOR_ID;
    vigil_contract::door::leaf_frame(layout, BATH_DOOR_ID)?;
    let habit = vigil_day::residents::roster().into_iter().find(|p| p.id() == resident_id).map(|p| p.bath_door);
    let open_rad = match habit {
        Some(h) if in_bathroom => h.open_rad(),
        _ => vigil_contract::door::DOOR_OPEN_RAD,
    };
    Some(DoorFrame { id: BATH_DOOR_ID.into(), open_rad })
}

/// Axis-aligned bounding rectangle of a polygon.
fn bounding_rect(poly: &[[f32; 2]]) -> Rect {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in poly {
        x0 = x0.min(p[0]);
        y0 = y0.min(p[1]);
        x1 = x1.max(p[0]);
        y1 = y1.max(p[1]);
    }
    Rect {
        c: [(x0 + x1) / 2.0, (y0 + y1) / 2.0],
        half: [(x1 - x0) / 2.0, (y1 - y0) / 2.0],
        yaw: 0.0,
    }
}

/// Scenes drawn for one sample before it is dropped [D: enough that a drop
/// is rare; each refusal is counted in meta.jsonl, each drop in dataset.json].
pub const SCENE_TRIES: u32 = 64;

/// One scene on `layout` (already jittered or held out) whose door leaves
/// (`frame_doors`: the bathroom door as the residents set it, every other
/// leaf at rest) meet nobody in the room (`leaves_clear_people`). A scene
/// whose leaves meet someone is refused and
/// drawn again whole from the same rng, never nudged: redrawing the scene,
/// not the door, keeps the residents' habits at their shares. A scene
/// clear the first time is the draw it always was. None after
/// `SCENE_TRIES` refusals: the frame is dropped, never kept impossible.
pub fn sample(stage: &Stage, layout: &Layout, rng: &mut ChaCha8Rng) -> Option<Sample> {
    sample_drawn(stage, layout, rng, &WalkerDraw::V1)
}

/// How a training scene places the walking aid (vigil_perception_data `--walker`).
#[derive(Clone, Debug, PartialEq)]
pub enum WalkerDraw {
    /// M1's: beside the bed, at its spot or at a free point, a third each,
    /// any heading, its footprint unchecked; pushed 0.35 m ahead.
    V1,
    /// M2's (docs/results/perception_m2_preregistration.md W.1.2-W.1.3), from
    /// the poses given (vigil_perception_data: `walker_poses::rest_poses` and
    /// the D-30 probe): a pose exactly (2/5), a point of the Bedside habit's
    /// seated slide from in front of the bed to the bedside place (1/10), a
    /// pose's place at any heading (1/4) or a free point at any heading
    /// (1/4); pushed `GRIP_OFFSET_M` ahead. At a bed pose or the armchair the
    /// resident is at the habit's spot in `HABIT_SHARE` of scenes (seated
    /// there, or holding the walker). Every pose clear of every item and
    /// wall, every person but its pusher or holder clear of it, the robot
    /// clear of it, and a third of the carers beside it.
    V2(Vec<crate::walker_poses::RestPose>),
}

/// `sample` with the walker placed by `walker`. A V2 scene that finds no
/// walker pose, person place or robot place clear in its tries is refused
/// and drawn again like one whose door meets someone (`scene_redraws`).
/// With V1 it is `sample` exactly.
pub fn sample_drawn(stage: &Stage, layout: &Layout, rng: &mut ChaCha8Rng, walker: &WalkerDraw) -> Option<Sample> {
    for refused in 0..SCENE_TRIES {
        let s = match walker {
            WalkerDraw::V1 => Some(draw_scene(stage, layout, rng)),
            WalkerDraw::V2(rest) => draw_scene_v2(stage, layout, rng, rest),
        };
        let Some(mut s) = s else { continue };
        if leaves_clear_people(layout, &s.frame.doors, &s.frame.people) {
            s.scene_redraws = refused;
            return Some(s);
        }
    }
    None
}

/// V2's tries for a walker pose clear of everything, and per person or robot
/// for a place clear of the walker, before the scene is refused [D: as
/// `SCENE_TRIES`].
pub const WALKER_TRIES: u32 = 64;
/// A free walker point's clearance of walls and furniture, m [D: the
/// walker's half width (`AID_SIZE` 0.55 m / 2) plus a tube; its footprint is
/// then checked exactly].
pub const FREE_WALKER_MARGIN_M: f32 = 0.30;
/// V2's share of carers drawn beside the walker [D: a third].
pub const CARER_BESIDE_SHARE: f64 = 1.0 / 3.0;
/// V2's share of scenes with the walker at a bed pose or the armchair whose
/// resident is at the habit's own spot (seated where they get up or sit
/// down, or holding the walker) [D: half; the rest keep the uniform posture draw].
pub const HABIT_SHARE: f64 = 0.5;
/// A resident holding the walker stands on floor this clear of walls and
/// furniture, m [D: a standing body's feet, less than `BODY_MARGIN_M`: the
/// bed's standing point is beside the bed by design].
pub const HOLDER_MARGIN_M: f32 = 0.15;
use crate::walker_poses::{REST_BEDSIDE, REST_IN_FRONT, REST_LEFT_BEDSIDE, REST_STANDING_POINT};

/// One V2 scene (`WalkerDraw::V2`), unchecked against the doors (`sample_drawn` checks them).
fn draw_scene_v2(stage: &Stage, layout: &Layout, rng: &mut ChaCha8Rng, rest: &[crate::walker_poses::RestPose]) -> Option<Sample> {
    use crate::walker_poses::{clears_walker, walker_clear, CARER_RANGE_M};
    use std::f32::consts::{PI, TAU};
    use vigil_nav::Pose2;
    use vigil_world::world::GRIP_OFFSET_M;
    let stage = stage.for_layout(layout);
    let named = |n: &str| rest.iter().find(|r| r.name == n).map(|r| r.pose);
    // The Bedside habit's seated slide, from in front of the bed to the bedside place (vigil-wing routine.rs).
    let slide = named(REST_IN_FRONT).zip(named(REST_BEDSIDE));
    // The kind is drawn once, then its pose drawn again within the kind until it
    // clears everything: the shares are the kinds', whatever their refusals.
    let u: f64 = rng.gen();
    let kind = if rest.is_empty() {
        3
    } else if u < 0.4 {
        0
    } else if u < 0.5 && slide.is_some() {
        1
    } else if u < 0.75 {
        2
    } else {
        3
    };
    // One pose, or one pose's place, per scene: its heading is what is drawn again.
    let r = (!rest.is_empty()).then(|| &rest[rng.gen_range(0..rest.len())]);
    let mut found = None;
    for _ in 0..WALKER_TRIES {
        let (pose, draw) = match kind {
            0 => {
                let r = r.expect("a pose");
                (r.pose, format!("rest: {}", r.name))
            }
            1 => {
                let (a, b) = slide.expect("the slide's two poses");
                let f: f32 = rng.gen();
                let turn = vigil_nav::geom::wrap(b.yaw - a.yaw);
                (Pose2 { x: a.x + f * (b.x - a.x), y: a.y + f * (b.y - a.y), yaw: vigil_nav::geom::wrap(a.yaw + f * turn) }, "slide".to_string())
            }
            2 => {
                let r = r.expect("a pose");
                (Pose2 { yaw: rng.gen_range(-PI..PI), ..r.pose }, format!("rest place: {}", r.name))
            }
            _ => {
                let p = stage.free_point(rng, FREE_WALKER_MARGIN_M);
                (Pose2 { x: p[0], y: p[1], yaw: rng.gen_range(-PI..PI) }, "free".to_string())
            }
        };
        if walker_clear(layout, pose) {
            found = Some((pose, draw));
            break;
        }
    }
    let (mut pose, mut draw) = found?;
    let resident_id = format!("resident-{}", rng.gen_range(1..=RESIDENT_IDS));
    let mut people = Vec::new();
    let mut postures = Vec::new();
    // The resident at the habit's own spot, in HABIT_SHARE of the scenes whose
    // walker is at a bed pose or at the armchair: seated where they get up
    // or sit down (the bed's edge at its standing point, facing away from the
    // bed; the armchair), or standing at the walker's grip point facing its
    // way, hands on its grips (taking hold, or just let go). The holder is
    // the one person allowed inside its footprint's reach.
    let bed_pose = draw == "slide" || [REST_IN_FRONT, REST_BEDSIDE, REST_LEFT_BEDSIDE, REST_STANDING_POINT].iter().any(|n| draw == format!("rest: {n}"));
    let chair_pose = draw.starts_with("rest: let go at the Armchair");
    let mut holder = None;
    if (bed_pose || chair_pose) && rng.gen_bool(HABIT_SHARE) {
        let hold = rng.gen_bool(0.5);
        let p = if hold {
            let (s, c) = pose.yaw.sin_cos();
            let at = [pose.x - GRIP_OFFSET_M * c, pose.y - GRIP_OFFSET_M * s];
            stage.free(at, HOLDER_MARGIN_M).then(|| {
                person_frame(&resident_id, Role::Resident, PerceivedPosture::Standing, At { pos: at, yaw: pose.yaw, support: 0.0 }, rng.gen_range(-0.004..0.004), false)
            })
        } else if bed_pose {
            let seat = person_frame(
                &resident_id,
                Role::Resident,
                PerceivedPosture::SittingOnBedEdge,
                At { pos: stage.places.bed_edge, yaw: -std::f32::consts::FRAC_PI_2, support: stage.places.mattress_m },
                rng.gen_range(-0.004..0.004),
                false,
            );
            clears_walker(&seat, pose).then_some(seat)
        } else {
            (0..WALKER_TRIES)
                .filter_map(|_| place(&stage, rng, &resident_id, Role::Resident, PerceivedPosture::SittingInChair, false))
                .find(|p| clears_walker(p, pose))
        };
        if let Some(p) = p {
            postures.push(if hold { PerceivedPosture::Standing } else if bed_pose { PerceivedPosture::SittingOnBedEdge } else { PerceivedPosture::SittingInChair });
            draw = format!("{draw}; resident {}", if hold { "holding it" } else { "seated at it" });
            holder = hold.then_some(0usize);
            people.push(p);
        }
    }
    if people.is_empty() && rng.gen_bool(0.9) {
        let posture = PerceivedPosture::ALL[rng.gen_range(0..PerceivedPosture::ALL.len())];
        let with_aid = posture == PerceivedPosture::Walking && rng.gen_bool(0.5);
        // No armchair in the room: no resident in it, as V1.
        let seatless = posture == PerceivedPosture::SittingInChair && stage.chair.is_none();
        if !seatless {
            let mut got = None;
            for _ in 0..WALKER_TRIES {
                let Some(p) = place(&stage, rng, &resident_id, Role::Resident, posture, with_aid) else { continue };
                if with_aid {
                    let (s, c) = p.yaw_rad.sin_cos();
                    let w = Pose2 { x: p.position[0] + GRIP_OFFSET_M * c, y: p.position[1] + GRIP_OFFSET_M * s, yaw: p.yaw_rad };
                    if walker_clear(layout, w) {
                        got = Some((p, Some(w)));
                        break;
                    }
                } else if clears_walker(&p, pose) {
                    got = Some((p, None));
                    break;
                }
            }
            let (p, pushed) = got?;
            if let Some(w) = pushed {
                pose = w;
                draw = "pushed".into();
            }
            people.push(p);
            postures.push(posture);
        }
    }
    if rng.gen_bool(0.3) {
        let kneel = people
            .first()
            .is_some_and(|r| matches!(r.posture, Posture::OnFloor))
            && rng.gen_bool(0.5);
        let posture = if kneel {
            PerceivedPosture::SittingOnFloor
        } else if rng.gen_bool(0.5) {
            PerceivedPosture::Walking
        } else {
            PerceivedPosture::Standing
        };
        let beside = !kneel && rng.gen_bool(CARER_BESIDE_SHARE);
        let mut got = None;
        for _ in 0..WALKER_TRIES {
            let s = if beside {
                let a: f32 = rng.gen_range(0.0..TAU);
                let d = rng.gen_range(CARER_RANGE_M.0..CARER_RANGE_M.1);
                let at = [pose.x + d * a.cos(), pose.y + d * a.sin()];
                let facing = (pose.y - at[1]).atan2(pose.x - at[0]);
                let s = person_frame("staff-1", Role::Staff, posture, At { pos: at, yaw: facing, support: 0.0 }, rng.gen_range(-0.004..0.004), false);
                let apart = people.iter().all(|r: &PersonFrame| (r.position[0] - at[0]).hypot(r.position[1] - at[1]) > 2.0 * BODY_MARGIN_M);
                if !(stage.free(at, BODY_MARGIN_M) && apart) {
                    continue;
                }
                s
            } else {
                let Some(mut s) = place(&stage, rng, "staff-1", Role::Staff, posture, false) else { continue };
                if kneel {
                    let r = people[0].position;
                    let a: f32 = rng.gen_range(0.0..TAU);
                    let p = [r[0] + 0.55 * a.cos(), r[1] + 0.55 * a.sin()];
                    if stage.free(p, 0.15) {
                        s.position = p;
                        s.yaw_rad = (r[1] - p[1]).atan2(r[0] - p[0]);
                    }
                }
                s
            };
            if clears_walker(&s, pose) {
                got = Some(s);
                break;
            }
        }
        people.push(got?);
        postures.push(posture);
    }
    let robot_r = vigil_world::devices::robot_spec().base_diameter_m / 2.0;
    let mut robot = stage.robot.clone();
    let mut clear = false;
    for _ in 0..WALKER_TRIES {
        match rng.gen_range(0..3) {
            0 => {
                robot.position = [stage.places.robot_dock.x, stage.places.robot_dock.y];
                robot.yaw_rad = stage.places.robot_dock.yaw;
            }
            _ => {
                robot.position = stage.free_point(rng, 0.3);
                robot.yaw_rad = rng.gen_range(-PI..PI);
            }
        }
        if vigil_world::footprint::aid_disc_gap(pose, robot.position, robot_r) >= 0.0 {
            clear = true;
            break;
        }
    }
    if !clear {
        return None;
    }
    robot.towing = None;
    let walker_item = layout.furniture.iter().find(|f| f.kind == FurnitureKind::Walker).cloned();
    for (i, p) in people.iter_mut().enumerate() {
        let grips = (p.truth_state == PersonState::WalkingWithAid || holder == Some(i))
            .then_some(walker_item.as_ref())
            .flatten()
            .map(|w| vigil_optics::furniture::walker_grips(w, [pose.x, pose.y], pose.yaw).map(|g| [g.x as f32, g.y as f32, g.z as f32]));
        let phase: f32 = rng.gen();
        p.body = Some(vigil_body::still_contacts(p, phase, &vigil_body::Contacts { grips }));
    }
    let variation = Variation::draw(rng);
    let in_bathroom = !people.iter().any(|p| p.role == Role::Resident);
    Some(Sample {
        frame: WorldFrame {
            t: 0.0,
            people,
            robot,
            objects: vec![ObjectFrame { id: "walker".into(), position: [pose.x, pose.y], yaw_rad: pose.yaw, moved_by: None }],
            room_light: 0.0,
            doors: frame_doors(layout, bath_door(layout, &resident_id, in_bathroom)),
        },
        postures,
        layout: layout.clone(),
        variation,
        door_random: false,
        door_redraws: 0,
        door_gave_up: false,
        scene_redraws: 0,
        walker_draw: Some(draw),
    })
}

/// Draw one scene on `layout`, its door as the residents set it, unchecked
/// against the people (`sample` checks it).
fn draw_scene(stage: &Stage, layout: &Layout, rng: &mut ChaCha8Rng) -> Sample {
    let stage = stage.for_layout(layout);
    let mut people = Vec::new();
    let mut postures = Vec::new();
    let mut walker = ObjectFrame {
        id: "walker".into(),
        position: stage.places.aid_bedside,
        yaw_rad: 0.0,
        moved_by: None,
    };
    // Walker somewhere it is left: beside the bed, at its usual spot, or anywhere free.
    match rng.gen_range(0..3) {
        0 => walker.position = stage.places.aid_bedside,
        1 => walker.position = stage.places.walker_start,
        _ => walker.position = stage.free_point(rng, 0.35),
    }
    walker.yaw_rad = rng.gen_range(-std::f32::consts::PI..std::f32::consts::PI);
    // The resident's id picks their figure (vigil-body character_for: female
    // or male by id), so residents vary over the dataset as over the wing.
    let resident_id = format!("resident-{}", rng.gen_range(1..=RESIDENT_IDS));
    if rng.gen_bool(0.9) {
        let posture = PerceivedPosture::ALL[rng.gen_range(0..PerceivedPosture::ALL.len())];
        let with_aid = posture == PerceivedPosture::Walking && rng.gen_bool(0.5);
        if let Some(p) = place(&stage, rng, &resident_id, Role::Resident, posture, with_aid) {
            if with_aid {
                let (s, c) = p.yaw_rad.sin_cos();
                walker.position = [p.position[0] + 0.35 * c, p.position[1] + 0.35 * s];
                walker.yaw_rad = p.yaw_rad;
            }
            people.push(p);
            postures.push(posture);
        }
    }
    if rng.gen_bool(0.3) {
        let kneel = people
            .first()
            .is_some_and(|r| matches!(r.posture, Posture::OnFloor))
            && rng.gen_bool(0.5);
        let posture = if kneel {
            PerceivedPosture::SittingOnFloor
        } else if rng.gen_bool(0.5) {
            PerceivedPosture::Walking
        } else {
            PerceivedPosture::Standing
        };
        if let Some(mut s) = place(&stage, rng, "staff-1", Role::Staff, posture, false) {
            if kneel {
                let r = people[0].position;
                let a: f32 = rng.gen_range(0.0..std::f32::consts::TAU);
                let p = [r[0] + 0.55 * a.cos(), r[1] + 0.55 * a.sin()];
                if stage.free(p, 0.15) {
                    s.position = p;
                    s.yaw_rad = (r[1] - p[1]).atan2(r[0] - p[0]);
                }
            }
            people.push(s);
            postures.push(posture);
        }
    }
    let mut robot = stage.robot.clone();
    match rng.gen_range(0..3) {
        0 => {
            robot.position = [stage.places.robot_dock.x, stage.places.robot_dock.y];
            robot.yaw_rad = stage.places.robot_dock.yaw;
        }
        _ => {
            robot.position = stage.free_point(rng, 0.3);
            robot.yaw_rad = rng.gen_range(-std::f32::consts::PI..std::f32::consts::PI);
        }
    }
    robot.towing = None;
    // Each body as drawn (BODY's handoff): the state's clip at a random
    // phase, seated legs on the seat, hands on the walker grips while pushing it.
    let walker_item = layout
        .furniture
        .iter()
        .find(|f| f.kind == FurnitureKind::Walker)
        .cloned();
    for p in people.iter_mut() {
        let grips = (p.truth_state == PersonState::WalkingWithAid)
            .then_some(walker_item.as_ref())
            .flatten()
            .map(|w| {
                vigil_optics::furniture::walker_grips(w, walker.position, walker.yaw_rad)
                    .map(|g| [g.x as f32, g.y as f32, g.z as f32])
            });
        let phase: f32 = rng.gen();
        p.body = Some(vigil_body::still_contacts(p, phase, &vigil_body::Contacts { grips }));
    }
    let variation = Variation::draw(rng);
    // A scene without the resident in the room is one with them in the
    // en-suite bathroom [D]: its door is at their habit then.
    let in_bathroom = !people.iter().any(|p| p.role == Role::Resident);
    Sample {
        frame: WorldFrame {
            t: 0.0,
            people,
            robot,
            objects: vec![walker],
            room_light: 0.0,
            doors: frame_doors(layout, bath_door(layout, &resident_id, in_bathroom)),
        },
        postures,
        layout: layout.clone(),
        variation,
        door_random: false,
        door_redraws: 0,
        door_gave_up: false,
        scene_redraws: 0,
        walker_draw: None,
    }
}

/// How a data frame's camera is installed (vigil_perception_data `--install`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallDraw {
    /// Today's: the sample's `Variation` alone (mount, axis, LED, moon).
    V1,
    /// The real-video plan's (docs/results/perception_realvideo_preregistration.md
    /// RV-A): today's in `1 - SPREAD_SHARE` of frames, the spread
    /// (`draw_spread`) in the rest.
    Rv1,
}

/// RV-A's spread share [D: "The product's share, half the frames"].
pub const SPREAD_SHARE: f64 = 0.5;
/// H, m: 2.30 from the Nationally Described Space Standard (DCLG, March
/// 2015, §10(i): "the minimum floor to ceiling height is 2.3m for at least
/// 75% of the Gross Internal Area"); 2.70 [D, final: the product's
/// supported range, 0.30 m above the World's 2.40 m room] (RV-A).
pub const SPREAD_CEILING_M: [f64; 2] = [2.30, 2.70];
/// Pitch and yaw on the nominal axis, each uniform in ± this, degrees [D,
/// final: the housing's seat against walls out of square or plumb, about
/// three times today's ±0.02 per axis component] (RV-A).
pub const SPREAD_TURN_DEG: f64 = 3.0;
/// The image roll, uniform in ± this, degrees [D, final: two thirds of the
/// pitch and yaw spread, a corner housing being held by both walls] (RV-A).
pub const SPREAD_ROLL_DEG: f64 = 2.0;
/// The focal length's scale [D, final: the unit-to-unit focal tolerance is
/// not published] (RV-A). The lens weight w is uniform on [0, 1] (RV-A).
pub const SPREAD_FOCAL_SCALE: [f64; 2] = [0.97, 1.03];

impl InstallDraw {
    pub fn parse(s: &str) -> Result<InstallDraw, String> {
        match s {
            "v1" => Ok(InstallDraw::V1),
            "rv1" => Ok(InstallDraw::Rv1),
            o => Err(format!("--install {o}: use v1 or rv1")),
        }
    }

    /// A frame's spread, drawn from its rng after its whole sample
    /// (`sample_with_door_random_drawn`), so every draw the sample makes,
    /// its `Variation` included, is the same under either: V1 draws nothing
    /// and gives None (today's install); Rv1 draws whether the frame is
    /// spread (`SPREAD_SHARE`), then, if it is, the spread (`draw_spread`).
    pub fn draw(self, rng: &mut ChaCha8Rng) -> Option<Spread> {
        match self {
            InstallDraw::V1 => None,
            InstallDraw::Rv1 => rng.gen_bool(SPREAD_SHARE).then(|| draw_spread(rng)),
        }
    }
}

/// One spread install (RV-A), drawn from `rng` in this order, each uniform:
/// H (`SPREAD_CEILING_M`, to the layout's f32), pitch and yaw
/// (±`SPREAD_TURN_DEG`), roll (±`SPREAD_ROLL_DEG`), the lens weight w on
/// [0, 1], the focal scale (`SPREAD_FOCAL_SCALE`).
pub fn draw_spread(rng: &mut ChaCha8Rng) -> Spread {
    let (h, t, r, s) = (SPREAD_CEILING_M, SPREAD_TURN_DEG, SPREAD_ROLL_DEG, SPREAD_FOCAL_SCALE);
    Spread {
        ceiling_m: rng.gen_range(h[0]..h[1]) as f32,
        pitch_deg: rng.gen_range(-t..t),
        yaw_deg: rng.gen_range(-t..t),
        roll_deg: rng.gen_range(-r..r),
        kb_weight: rng.gen_range(0.0..1.0),
        focal_scale: rng.gen_range(s[0]..s[1]),
    }
}

/// A frame's install draw, its meta.jsonl field `install` (RV-A: "its kind
/// (nominal or spread), H, pitch, yaw, roll, w and the focal scale").
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InstallMeta {
    /// "nominal" or "spread".
    pub kind: InstallKind,
    /// H, m.
    pub ceiling_m: f32,
    /// Degrees.
    pub pitch_deg: f64,
    pub yaw_deg: f64,
    pub roll_deg: f64,
    /// w.
    pub kb_weight: f64,
    pub focal_scale: f64,
}

/// An install kind's name (`InstallMeta::kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallKind {
    Nominal,
    Spread,
}

/// A frame's install draw (`InstallDraw::draw`) as written to meta.jsonl.
/// A nominal frame's values are today's nominal ones (`CEILING_M`, no turn
/// or roll, the equidistant lens at scale 1); its mount and axis errors are
/// its `Variation`'s, as in a v1 frame.
pub fn install_meta(spread: Option<&Spread>) -> InstallMeta {
    let (kind, s) = match spread {
        Some(s) => (InstallKind::Spread, *s),
        None => (
            InstallKind::Nominal,
            Spread { ceiling_m: vigil_world::apartment::CEILING_M, pitch_deg: 0.0, yaw_deg: 0.0, roll_deg: 0.0, kb_weight: 0.0, focal_scale: 1.0 },
        ),
    };
    InstallMeta { kind, ceiling_m: s.ceiling_m, pitch_deg: s.pitch_deg, yaw_deg: s.yaw_deg, roll_deg: s.roll_deg, kb_weight: s.kb_weight, focal_scale: s.focal_scale }
}

/// The install draw's shares and ranges over a split's meta.jsonl (RV.1.5's
/// audit: "the install draw's shares and ranges from meta.jsonl,
/// reported"), one line; None when no row has an `install` field (a v1
/// dataset). An error names a row without it among rows with it, a spread
/// value outside its range, or a nominal row with other than the nominal
/// values.
pub fn install_audit(meta_jsonl: &str) -> Result<Option<String>, String> {
    #[derive(serde::Deserialize)]
    struct Row {
        install: Option<InstallMeta>,
    }
    let rows: Vec<Option<InstallMeta>> = meta_jsonl
        .lines()
        .enumerate()
        .map(|(i, l)| serde_json::from_str::<Row>(l).map(|r| r.install).map_err(|e| format!("meta.jsonl row {i}: {e}")))
        .collect::<Result<_, _>>()?;
    let with = rows.iter().flatten().count();
    if with == 0 {
        return Ok(None);
    }
    let (h, t, r, s) = (SPREAD_CEILING_M, SPREAD_TURN_DEG, SPREAD_ROLL_DEG, SPREAD_FOCAL_SCALE);
    // H is a layout height (f32): its bounds as f32, which a draw rounded to f32 may reach.
    let ranges = [[h[0] as f32 as f64, h[1] as f32 as f64], [-t, t], [-t, t], [-r, r], [0.0, 1.0], s];
    const NAMES: [&str; 6] = ["ceiling_m", "pitch_deg", "yaw_deg", "roll_deg", "kb_weight", "focal_scale"];
    let (mut spread, mut lo, mut hi) = (0usize, [f64::INFINITY; 6], [f64::NEG_INFINITY; 6]);
    for (i, row) in rows.iter().enumerate() {
        let d = row.ok_or(format!("meta.jsonl row {i} has no install draw, {with} rows have one"))?;
        if d.kind == InstallKind::Nominal {
            if d != install_meta(None) {
                return Err(format!("meta.jsonl row {i}: a nominal install with other values: {d:?}"));
            }
            continue;
        }
        spread += 1;
        let values = [d.ceiling_m as f64, d.pitch_deg, d.yaw_deg, d.roll_deg, d.kb_weight, d.focal_scale];
        for (k, v) in values.into_iter().enumerate() {
            if !(ranges[k][0] <= v && v <= ranges[k][1]) {
                return Err(format!("meta.jsonl row {i}: install {} {v} outside [{}, {}]", NAMES[k], ranges[k][0], ranges[k][1]));
            }
            (lo[k], hi[k]) = (lo[k].min(v), hi[k].max(v));
        }
    }
    let n = rows.len();
    let spans: Vec<String> = (0..6).filter(|_| spread > 0).map(|k| format!("{} {:.4} to {:.4}", NAMES[k], lo[k], hi[k])).collect();
    Ok(Some(format!(
        "install rv1: {spread} of {n} frames spread ({:.1} %), {} nominal{}{}",
        100.0 * spread as f64 / n as f64,
        n - spread,
        if spans.is_empty() { "" } else { "; spread " },
        spans.join(", ")
    )))
}

/// Random angles tried for a turned leaf before the residents' door is
/// kept [D: enough that a give-up is rare; each is counted in meta.jsonl].
pub const DOOR_RANDOM_TRIES: u32 = 64;

/// `sample`, then, in a share `door_random` of draws, the bathroom door's
/// leaf turned to an angle uniform on [0, π/2] given that it meets nobody
/// in the room [D]. The share and the angle are the leaf retrain's
/// (docs/results/perception_leaf_retrain_preregistration.md §2.1 and its
/// Amendment 1): B27a's door puts a leaf that is not open only in scenes
/// without the resident. An angle whose leaf meets a person
/// (`leaves_clear_people`, with the frame's other leaves) is refused and drawn again from the same rng,
/// never nudged; after `DOOR_RANDOM_TRIES` refusals the residents' door is
/// kept. With a share of 0 it is `sample` exactly: it draws nothing more.
/// None where `sample` drops the frame.
pub fn sample_with_door_random(stage: &Stage, layout: &Layout, rng: &mut ChaCha8Rng, door_random: f64) -> Option<Sample> {
    sample_with_door_random_drawn(stage, layout, rng, door_random, &WalkerDraw::V1)
}

/// `sample_with_door_random` with the walker placed by `walker` (`sample_drawn`).
pub fn sample_with_door_random_drawn(stage: &Stage, layout: &Layout, rng: &mut ChaCha8Rng, door_random: f64, walker: &WalkerDraw) -> Option<Sample> {
    let mut s = sample_drawn(stage, layout, rng, walker)?;
    if door_random > 0.0 && rng.gen_bool(door_random) {
        let Some(i) = s.frame.doors.iter().position(|d| d.id == vigil_world::apartment::BATH_DOOR_ID) else { return Some(s) };
        for _ in 0..DOOR_RANDOM_TRIES {
            let a = rng.gen_range(vigil_contract::door::DOOR_CLOSED_RAD..=vigil_contract::door::DOOR_OPEN_RAD);
            let mut turned = s.frame.doors.clone();
            turned[i].open_rad = a;
            if leaves_clear_people(layout, &turned, &s.frame.people) {
                s.frame.doors[i].open_rad = a;
                s.door_random = true;
                return Some(s);
            }
            s.door_redraws += 1;
        }
        s.door_gave_up = true;
    }
    Some(s)
}

/// One data frame's draw (vigil_perception_data): `sample_with_door_random_drawn`,
/// then the frame's install from the same rng (`InstallDraw::draw`). With
/// V1 it is that sample exactly and no spread; with Rv1 the same sample and
/// the spread drawn after it. None where the sample drops the frame.
pub fn sample_installed(stage: &Stage, layout: &Layout, rng: &mut ChaCha8Rng, door_random: f64, walker: &WalkerDraw, install: InstallDraw) -> Option<(Sample, Option<Spread>)> {
    let s = sample_with_door_random_drawn(stage, layout, rng, door_random, walker)?;
    Some((s, install.draw(rng)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    fn bedroom() -> (Layout, Vec<[f32; 2]>) {
        let layout = vigil_world::apartment::build().layout;
        let room = layout
            .rooms
            .iter()
            .find(|r| r.id == "bedroom")
            .expect("bedroom")
            .polygon
            .clone();
        (layout, room)
    }

    fn in_room<'a>(l: &'a Layout, room: &[[f32; 2]]) -> Vec<&'a Furniture> {
        l.furniture
            .iter()
            .filter(|f| !f.movable && point_in_polygon(room, f.position))
            .collect()
    }

    #[test]
    fn oriented_rectangles_overlap_only_when_they_touch() {
        let a = Rect {
            c: [0.0, 0.0],
            half: [0.5, 0.5],
            yaw: 0.0,
        };
        let near = Rect {
            c: [0.9, 0.0],
            half: [0.5, 0.5],
            yaw: 0.0,
        };
        let far = Rect {
            c: [1.2, 0.0],
            half: [0.5, 0.5],
            yaw: 0.0,
        };
        let turned = Rect {
            c: [1.15, 0.0],
            half: [0.5, 0.5],
            yaw: std::f32::consts::FRAC_PI_4,
        };
        assert!(rects_overlap(&a, &near, 0.0));
        assert!(!rects_overlap(&a, &far, 0.0));
        assert!(rects_overlap(&a, &far, 0.25));
        // A diamond reaches 0.707 from its centre: 1.15 - 0.707 < 0.5.
        assert!(rects_overlap(&a, &turned, 0.0));
    }

    /// Every lab arrangement passes the layouts' own checks
    /// (`arrangement_faults`, vigil-world `footprint`: overlaps, fronts and
    /// the door leaf's swing) on layout B: the base,
    /// both held-out arrangements (with the walker parked, and at the bedside
    /// where the episodes start it), and 1,000 seeded draws each of the
    /// training scatter and jitter. Each draw also moves something.
    #[test]
    fn every_lab_arrangement_passes_the_layouts_own_checks() {
        let (base, room) = bedroom();
        let bedside = vigil_world::apartment::build().places.aid_bedside;
        assert_eq!(arrangement_faults(&base), Vec::<String>::new(), "layout B");
        for l in [held_out_layout(&base), held_out_layout_v2(&base)] {
            let mut l = l.unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(arrangement_faults(&l), Vec::<String>::new());
            let w = l.furniture.iter_mut().find(|f| f.kind == FurnitureKind::Walker).expect("a walker");
            (w.position, w.yaw_rad) = (bedside, 0.0);
            assert_eq!(arrangement_faults(&l), Vec::<String>::new(), "the walker at the bedside");
        }
        let (mut s, mut j) = (Draws::default(), Draws::default());
        for seed in 0..1000u64 {
            let mut rng = ChaCha8Rng::seed_from_u64(seed);
            for l in [scatter_layout(&base, &room, &mut rng, &mut s), jitter_layout(&base, &room, &mut rng, &mut j)] {
                let l = l.unwrap_or_else(|e| panic!("seed {seed}: {e}"));
                assert_eq!(arrangement_faults(&l), Vec::<String>::new(), "seed {seed}");
            }
        }
        assert!(s.drawn > 0 && j.drawn > 0 && s.kept < 1000 && j.kept < 1000, "{s:?} {j:?}");
    }

    /// A fixed arrangement with a fault is refused, naming it, not moved;
    /// a draw from a base with a fault is refused before anything is drawn.
    #[test]
    fn an_arrangement_with_a_fault_is_refused_not_nudged() {
        let (mut base, room) = bedroom();
        let wardrobe = base.furniture.iter().find(|f| f.kind == FurnitureKind::Wardrobe).unwrap().position;
        // The bed's foot end where v1's armchair goes: the armchair would stand in it.
        let bed = base.furniture.iter_mut().find(|f| f.kind == FurnitureKind::Bed).unwrap();
        bed.position[0] += 0.8;
        let e = held_out_layout(&base).expect_err("v1 into the moved bed");
        assert!(e.contains("held-out arrangement v1 refused") && e.contains("armchair"), "{e}");
        let mut draws = Draws::default();
        let (base, _) = bedroom();
        let mut into = base.clone();
        into.furniture.iter_mut().find(|f| f.kind == FurnitureKind::Plant && point_in_polygon(&room, f.position)).unwrap().position = wardrobe;
        let e = scatter_layout(&into, &room, &mut ChaCha8Rng::seed_from_u64(1), &mut draws).expect_err("a base with a fault");
        assert!(e.starts_with("the base layout refused") && e.contains("wardrobe and plant"), "{e}");
        assert!(jitter_layout(&into, &room, &mut ChaCha8Rng::seed_from_u64(1), &mut draws).is_err());
        assert_eq!(draws, Draws::default(), "nothing drawn");
    }


    /// The random door share:
    /// - at 0 a draw is `sample`'s, byte for byte;
    /// - at 1, over 3,000 seeds, every turned leaf clears every person
    ///   (`leaves_clear_people`), the angles spread over [0, π/2] with the
    ///   resident in the room too, and the first angles that met someone
    ///   are counted (printed: Part R Amendment 1's measure);
    /// - at 1/3 about a third of draws are turned.
    #[test]
    fn the_door_random_share_turns_the_leaf_whoever_is_in_the_room_and_clear_of_them() {
        use vigil_contract::door::DOOR_OPEN_RAD;
        let lab = crate::stage::Lab::world().unwrap();
        let draw = |seed: u64, share: f64| sample_with_door_random(&lab.stage, &lab.layout, &mut ChaCha8Rng::seed_from_u64(seed), share).expect("no scene dropped");
        for seed in 0..20 {
            let plain = sample(&lab.stage, &lab.layout, &mut ChaCha8Rng::seed_from_u64(seed)).unwrap();
            let none = draw(seed, 0.0);
            assert_eq!(serde_json::to_string(&none.frame).unwrap(), serde_json::to_string(&plain.frame).unwrap(), "seed {seed}");
            assert!(!none.door_random && none.door_redraws == 0 && !none.door_gave_up);
        }
        let all: Vec<Sample> = (0..3000).map(|seed| draw(seed, 1.0)).collect();
        let turned: Vec<&Sample> = all.iter().filter(|s| s.door_random).collect();
        assert!(turned.iter().all(|s| leaves_clear_people(&lab.layout, &s.frame.doors, &s.frame.people)), "a turned leaf meets someone");
        let (met, redraws, gave_up) = (
            all.iter().filter(|s| s.door_redraws > 0 || s.door_gave_up).count(),
            all.iter().map(|s| s.door_redraws).sum::<u32>(),
            all.iter().filter(|s| s.door_gave_up).count(),
        );
        eprintln!("door-random at 1 over 3,000 seeds: the first angle met someone in {met}; {redraws} redraws in all; {gave_up} gave up");
        assert!(gave_up * 100 < all.len(), "{gave_up} of {} gave up", all.len());
        let angles: Vec<f32> = turned.iter().map(|s| s.frame.doors[0].open_rad).collect();
        assert!(angles.iter().all(|a| (0.0..=DOOR_OPEN_RAD).contains(a)));
        let (lo, hi) = (angles.iter().copied().fold(f32::INFINITY, f32::min), angles.iter().copied().fold(0.0f32, f32::max));
        assert!(lo < 0.1 && hi > DOOR_OPEN_RAD - 0.1, "{lo}..{hi}");
        let with_resident = turned.iter().filter(|s| s.frame.people.iter().any(|p| p.role == Role::Resident)).count();
        assert!(with_resident * 4 > turned.len() * 3, "the resident is in the room in {with_resident} of {}", turned.len());
        let third = (0..3000).filter(|&seed| draw(seed, 1.0 / 3.0).door_random).count();
        assert!((900..1100).contains(&third), "{third} of 3000 turned");
    }

    /// The residents' door never meets a person: over 3,000 seeds no
    /// sample's door, as the residents set it, meets anyone; every scene
    /// whose first draw was clear is that draw, byte for byte; the scenes
    /// that met someone are drawn again whole (printed: Part R Amendment 2's
    /// measure), and none is dropped.
    #[test]
    fn a_scene_whose_door_meets_someone_is_drawn_again_whole() {
        let lab = crate::stage::Lab::world().unwrap();
        let (mut changed, mut refused) = (0, 0);
        for seed in 0..3000u64 {
            let first = draw_scene(&lab.stage, &lab.layout, &mut ChaCha8Rng::seed_from_u64(seed));
            let s = sample(&lab.stage, &lab.layout, &mut ChaCha8Rng::seed_from_u64(seed)).expect("no scene dropped");
            assert!(leaves_clear_people(&lab.layout, &s.frame.doors, &s.frame.people), "seed {seed}: a leaf meets someone");
            assert_eq!(s.frame.doors[1..], frame_doors(&lab.layout, None)[..], "seed {seed}: every other leaf at rest, as the World draws it");
            if leaves_clear_people(&lab.layout, &first.frame.doors, &first.frame.people) {
                assert_eq!(serde_json::to_string(&s.frame).unwrap(), serde_json::to_string(&first.frame).unwrap(), "seed {seed}: a clear scene changed");
                assert_eq!(s.scene_redraws, 0);
            } else {
                changed += 1;
                refused += s.scene_redraws;
                assert!(s.scene_redraws > 0);
            }
        }
        eprintln!("the residents' door over 3,000 seeds: {changed} scenes met someone and were drawn again ({refused} scenes refused in all), none dropped");
        assert!(changed > 0 && changed * 20 < 3000, "{changed}");
    }

    /// The discs a person is placed by: a pelvis disc upright, three discs
    /// lying on the floor; a leaf through one meets them, one beside them
    /// clears them.
    #[test]
    fn a_leaf_through_a_person_meets_them() {
        let lab = crate::stage::Lab::world().unwrap();
        let frame = vigil_contract::door::leaf_frame(&lab.layout, vigil_world::apartment::BATH_DOOR_ID).unwrap();
        let open = frame.at(DOOR_OPEN_RAD_FOR_TEST);
        let mut p = person_frame("resident-1", Role::Resident, PerceivedPosture::Standing, At { pos: open.centre, yaw: 0.0, support: 0.0 }, 0.0, false);
        assert_eq!(body_discs(&p).len(), 1);
        let doors = frame_doors(&lab.layout, Some(DoorFrame { id: vigil_world::apartment::BATH_DOOR_ID.into(), open_rad: DOOR_OPEN_RAD_FOR_TEST }));
        assert!(!leaves_clear_people(&lab.layout, &doors, std::slice::from_ref(&p)));
        p.position = [open.centre[0] - 1.5, open.centre[1] - 1.5];
        assert!(leaves_clear_people(&lab.layout, &doors, std::slice::from_ref(&p)));
        // The leaves at rest stand in their walls: no one placed clear of the walls meets them.
        let rest = frame_doors(&lab.layout, None);
        assert!(!rest.is_empty() && rest.iter().all(|d| d.id != vigil_world::apartment::BATH_DOOR_ID));
        for d in &rest {
            let f = vigil_contract::door::leaf_frame(&lab.layout, &d.id).unwrap();
            let by = person_frame("staff-1", Role::Staff, PerceivedPosture::Standing, At { pos: f.point(f.width_m / 2.0, BODY_MARGIN_M + 0.01), yaw: 0.0, support: 0.0 }, 0.0, false);
            assert!(leaves_clear_people(&lab.layout, std::slice::from_ref(d), std::slice::from_ref(&by)), "{} at rest", d.id);
        }
        let lying = person_frame("resident-1", Role::Resident, PerceivedPosture::LyingOnFloor, At { pos: [1.0, 1.0], yaw: 0.0, support: 0.0 }, 0.0, false);
        assert_eq!(body_discs(&lying).len(), 3);
    }

    const DOOR_OPEN_RAD_FOR_TEST: f32 = vigil_contract::door::DOOR_OPEN_RAD;

    /// The bathroom door as the residents set it (`bath_door`): each
    /// resident's own habit while in the bathroom, open while not; none in
    /// a layout whose door has no leaf. Every sample on layout B carries it.
    #[test]
    fn the_bathroom_door_follows_the_residents_habits() {
        use vigil_contract::door::DOOR_OPEN_RAD;
        let (base, _) = bedroom();
        let roster = vigil_day::residents::roster();
        assert_eq!(roster.len() as u32, RESIDENT_IDS, "every resident the sampler draws has a habit");
        for p in &roster {
            let inside = bath_door(&base, &p.id(), true).expect("layout B's door has a leaf");
            assert_eq!((inside.id.as_str(), inside.open_rad), (vigil_world::apartment::BATH_DOOR_ID, p.bath_door.open_rad()), "{}", p.id());
            assert_eq!(bath_door(&base, &p.id(), false).map(|d| d.open_rad), Some(DOOR_OPEN_RAD), "{}", p.id());
        }
        let mut gap = base.clone();
        gap.openings.iter_mut().for_each(|o| o.leaf = None);
        assert_eq!(bath_door(&gap, "resident-2", true), None);
        let stage = Stage::new(base.clone(), vigil_world::apartment::build().places, crate::stage::CAMERA_ROOM, vigil_world::world::robot_at_rest(vigil_world::apartment::build().places.robot_dock)).unwrap();
        let mut rng = ChaCha8Rng::seed_from_u64(3);
        for _ in 0..50 {
            let s = sample(&stage, &base, &mut rng).expect("no scene dropped");
            assert_eq!(s.frame.doors[0].id, vigil_world::apartment::BATH_DOOR_ID);
            assert_eq!(s.frame.doors[1..], frame_doors(&base, None)[..], "every other leaf at rest");
            let resident = s.frame.people.iter().find(|p| p.role == vigil_core::state::Role::Resident);
            if resident.is_some() {
                assert_eq!(s.frame.doors[0].open_rad, DOOR_OPEN_RAD);
            }
        }
    }

    /// The leaf is drawn in the lab's frames: one scene captured with the
    /// door open, with it closed and without any door state gives three
    /// different images.
    #[test]
    fn the_bathroom_door_leaf_is_drawn_in_the_labs_frames() {
        use vigil_contract::door::{DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
        let lab = crate::stage::Lab::world().unwrap();
        let s = sample(&lab.stage, &lab.layout, &mut ChaCha8Rng::seed_from_u64(9)).unwrap();
        let shot = |doors: Vec<DoorFrame>| {
            let mut t = s.clone();
            t.frame.doors = doors;
            lab.capture(&t, 1, 0).unwrap().0.pixels
        };
        let door = |open_rad| vec![DoorFrame { id: vigil_world::apartment::BATH_DOOR_ID.into(), open_rad }];
        let (open, closed, none) = (shot(door(DOOR_OPEN_RAD)), shot(door(DOOR_CLOSED_RAD)), shot(vec![]));
        assert!(open != none && closed != none && open != closed, "the leaf changes nothing in the image");
    }

    /// The bedroom's three doors: to the living room and to the en-suite on
    /// its east wall (x 4.5), and the patio door on its west wall (x 0,
    /// vigil-world `apartment::PATIO_Y_M`), whose doorway the scatter keeps
    /// clear too.
    #[test]
    fn the_bedroom_has_its_three_doors() {
        let (layout, room) = bedroom();
        let doors = room_doors(&layout, &room);
        assert_eq!(doors.len(), 3, "{doors:?}");
        assert_eq!(doors.iter().filter(|d| (d[0] - 4.5).abs() < 0.2).count(), 2, "{doors:?}");
        let [y0, y1] = vigil_world::apartment::PATIO_Y_M;
        assert!(doors.iter().any(|d| d[0].abs() < 0.2 && (d[1] - (y0 + y1) / 2.0).abs() < 0.01), "{doors:?}");
    }

    #[test]
    fn scattered_furniture_stays_free_and_moves() {
        let (base, room) = bedroom();
        let mut moved = 0;
        for seed in 0..50 {
            let mut rng = ChaCha8Rng::seed_from_u64(seed);
            let l = scatter_layout(&base, &room, &mut rng, &mut Draws::default()).unwrap();
            let items = in_room(&l, &room);
            for (i, a) in items.iter().enumerate() {
                for b in items.iter().skip(i + 1) {
                    assert!(
                        !rects_overlap(&Rect::of(a), &Rect::of(b), 0.0),
                        "seed {seed}: {} overlaps {}",
                        a.id,
                        b.id
                    );
                }
            }
            let chair = |l: &Layout| {
                l.furniture
                    .iter()
                    .find(|f| f.kind == FurnitureKind::Armchair)
                    .map(|f| f.position)
            };
            if chair(&l) != chair(&base) {
                moved += 1;
            }
        }
        assert!(moved >= 45, "the armchair moved in {moved}/50 arrangements");
    }

    #[test]
    fn scattering_is_reproducible() {
        let (base, room) = bedroom();
        let a = scatter_layout(&base, &room, &mut ChaCha8Rng::seed_from_u64(7), &mut Draws::default()).unwrap();
        let b = scatter_layout(&base, &room, &mut ChaCha8Rng::seed_from_u64(7), &mut Draws::default()).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn the_v2_test_arrangement_is_free() {
        let (base, room) = bedroom();
        let l = held_out_layout_v2(&base).unwrap();
        let items = in_room(&l, &room);
        for (i, a) in items.iter().enumerate() {
            for b in items.iter().skip(i + 1) {
                assert!(
                    !rects_overlap(&Rect::of(a), &Rect::of(b), 0.0),
                    "{} overlaps {}",
                    a.id,
                    b.id
                );
            }
            for c in corners(&Rect::of(a), 0.0) {
                assert!(point_in_polygon(&room, c), "{} leaves the room", a.id);
            }
        }
    }

    /// M2's walker draw (V2, the M2 registration's W.1.2-W.1.3) over 800
    /// jittered and 200 held-out-v2 scenes, of those not pushed: about 2/5
    /// exactly on a given pose, 1/10 on the Bedside habit's slide (on the
    /// segment from in front of the bed to the bedside place, its heading
    /// between theirs), 1/4 at a pose's place at another heading and 1/4
    /// free; about `HABIT_SHARE` of the bed and armchair scenes with the
    /// resident at the habit's spot (seated at the bed's edge facing away
    /// from it, or holding the walker from its grip point); every walker
    /// clear of every item and wall; everyone but its pusher or holder clear
    /// of it, both `GRIP_OFFSET_M` behind it facing its way; the robot clear
    /// of it; and about a third of the carers beside it (within
    /// `CARER_RANGE_M`, facing it). V1 through `sample_with_door_random_drawn`
    /// is `sample_with_door_random`.
    #[test]
    fn the_v2_walker_draw_keeps_its_shares_and_clears_everything() {
        use crate::walker_poses::{clears_walker, probe_poses, rest_poses, walker_clear, CARER_RANGE_M};
        use std::collections::BTreeMap;
        use vigil_nav::Pose2;
        let lab = crate::stage::Lab::world().unwrap();
        let apt = vigil_world::apartment::build();
        let mut rest = rest_poses(&apt, &lab.stage.room);
        rest.extend(probe_poses(&apt));
        let named = |n: &str| rest.iter().find(|r| r.name == n).unwrap().pose;
        let (a, b) = (named(REST_IN_FRONT), named(REST_BEDSIDE));
        let draw = WalkerDraw::V2(rest.clone());
        let robot_r = vigil_world::devices::robot_spec().base_diameter_m / 2.0;
        let g = vigil_world::world::GRIP_OFFSET_M;
        let held = held_out_layout_v2(&lab.layout).unwrap();
        let (mut drawn, mut kinds, mut carers, mut beside) = (0, BTreeMap::<String, usize>::new(), 0, 0);
        let (mut habit_scenes, mut at_habit) = (0, 0);
        for seed in 0..1000u64 {
            let mut rng = ChaCha8Rng::seed_from_u64(seed);
            let layout = if seed < 800 { jitter_layout(&lab.layout, &lab.stage.room, &mut rng, &mut Draws::default()).unwrap() } else { held.clone() };
            let Some(s) = sample_with_door_random_drawn(&lab.stage, &layout, &mut rng, 1.0 / 3.0, &draw) else { continue };
            drawn += 1;
            let w = &s.frame.objects[0];
            let pose = Pose2 { x: w.position[0], y: w.position[1], yaw: w.yaw_rad };
            let full = s.walker_draw.clone().expect("a V2 draw is named");
            let (kind, company) = full.split_once("; ").map_or((full.as_str(), None), |(k, c)| (k, Some(c)));
            assert!(walker_clear(&layout, pose), "seed {seed}: {full} at {pose:?} meets an item or a wall");
            if let Some(name) = kind.strip_prefix("rest: ") {
                assert_eq!(named(name), pose, "{full}");
            }
            if let Some(name) = kind.strip_prefix("rest place: ") {
                let r = named(name);
                assert_eq!((r.x, r.y), (pose.x, pose.y), "{full}");
            }
            if kind == "slide" {
                let cross = (b.x - a.x) * (pose.y - a.y) - (b.y - a.y) * (pose.x - a.x);
                let along = ((pose.x - a.x) * (b.x - a.x) + (pose.y - a.y) * (b.y - a.y)) / ((b.x - a.x).powi(2) + (b.y - a.y).powi(2));
                assert!(cross.abs() < 1e-4 && (-1e-4..=1.0 + 1e-4).contains(&along), "{pose:?} off the slide");
                assert!((pose.yaw - (a.yaw + along * vigil_nav::geom::wrap(b.yaw - a.yaw))).abs() < 1e-3, "{pose:?}");
            }
            let eligible = kind == "slide" || [REST_IN_FRONT, REST_BEDSIDE, REST_LEFT_BEDSIDE, REST_STANDING_POINT, "let go at the Armchair"].iter().any(|n| kind == format!("rest: {n}"));
            habit_scenes += usize::from(eligible);
            at_habit += usize::from(company.is_some());
            assert!(company.is_none() || eligible, "{full}");
            for (i, p) in s.frame.people.iter().enumerate() {
                let behind = {
                    let (sn, c) = pose.yaw.sin_cos();
                    (p.position[0] + g * c - pose.x).abs() < 1e-5 && (p.position[1] + g * sn - pose.y).abs() < 1e-5 && p.yaw_rad == pose.yaw
                };
                if p.truth_state == PersonState::WalkingWithAid {
                    assert_eq!(kind, "pushed");
                    assert!(behind, "the pusher is not behind the walker");
                } else if i == 0 && company == Some("resident holding it") {
                    assert!(behind && p.truth_state == PersonState::Standing, "the holder: {p:?}");
                } else {
                    assert!(clears_walker(p, pose), "seed {seed}: {} meets the walker ({full})", p.id);
                }
                if i == 0 && company == Some("resident seated at it") && kind != "rest: let go at the Armchair" {
                    assert_eq!((p.position, p.truth_state), (lab.stage.places.bed_edge, PersonState::SittingOnBedEdge));
                }
                if p.role == Role::Staff {
                    carers += 1;
                    let d = (p.position[0] - pose.x).hypot(p.position[1] - pose.y);
                    let facing = (pose.y - p.position[1]).atan2(pose.x - p.position[0]);
                    beside += usize::from((CARER_RANGE_M.0..CARER_RANGE_M.1).contains(&d) && (p.yaw_rad - facing).abs() < 1e-4);
                }
            }
            assert!(vigil_world::footprint::aid_disc_gap(pose, s.frame.robot.position, robot_r) >= 0.0, "seed {seed}: the robot meets the walker");
            *kinds.entry(kind.split(':').next().unwrap().to_string()).or_default() += 1;
        }
        eprintln!("V2 over 1,000 scenes: {drawn} drawn, {kinds:?}; {beside} of {carers} carers beside the walker; {at_habit} of {habit_scenes} bed and armchair scenes with the resident at the habit");
        assert!(drawn >= 990, "{drawn} of 1000 drawn");
        let n = |k: &str| kinds.get(k).copied().unwrap_or(0) as f64;
        let placed = drawn as f64 - n("pushed");
        assert!((n("rest") / placed - 0.4).abs() < 0.06, "{kinds:?}");
        assert!((n("slide") / placed - 0.1).abs() < 0.04, "{kinds:?}");
        assert!((n("rest place") / placed - 0.25).abs() < 0.06, "{kinds:?}");
        assert!((n("free") / placed - 0.25).abs() < 0.06, "{kinds:?}");
        assert!(n("pushed") > 0.0, "{kinds:?}");
        assert!(beside * 6 > carers && beside * 2 < carers, "{beside} of {carers} carers beside the walker");
        assert!(at_habit * 4 > habit_scenes && at_habit * 3 < habit_scenes * 2, "{at_habit} of {habit_scenes} at the habit");
        // V1 through the new entry point is the old draw.
        for seed in 0..10 {
            let a = sample_with_door_random(&lab.stage, &lab.layout, &mut ChaCha8Rng::seed_from_u64(seed), 1.0 / 3.0).unwrap();
            let b = sample_with_door_random_drawn(&lab.stage, &lab.layout, &mut ChaCha8Rng::seed_from_u64(seed), 1.0 / 3.0, &WalkerDraw::V1).unwrap();
            assert_eq!(serde_json::to_string(&a.frame).unwrap(), serde_json::to_string(&b.frame).unwrap());
            assert_eq!(b.walker_draw, None);
        }
    }

    fn variation_bits(v: &Variation) -> ([u64; 3], [u64; 3], u64, bool) {
        (v.mount_offset.map(f64::to_bits), v.axis_offset.map(f64::to_bits), v.led_scale.to_bits(), v.moon)
    }

    /// A frame's draw under `install` and today's, from one seed: the two
    /// samples (both or neither), the spread, and the rng's next value after each.
    fn both_draws(lab: &crate::stage::Lab, seed: u64, install: InstallDraw) -> (Option<Sample>, Option<(Sample, Option<Spread>)>, u64, u64) {
        let (mut a, mut b) = (ChaCha8Rng::seed_from_u64(seed), ChaCha8Rng::seed_from_u64(seed));
        let today = sample_with_door_random_drawn(&lab.stage, &lab.layout, &mut a, 1.0 / 3.0, &WalkerDraw::V1);
        let drawn = sample_installed(&lab.stage, &lab.layout, &mut b, 1.0 / 3.0, &WalkerDraw::V1, install);
        (today, drawn, a.gen(), b.gen())
    }

    /// RV-A: "With `--install v1` the sampler draws today's installs bit for
    /// bit". Each frame's draw through `sample_installed` with V1 is today's
    /// sample (its scene and its `Variation`, bit for bit), with no spread,
    /// and it leaves the frame's rng where today's draw leaves it.
    #[test]
    fn install_v1_draws_todays_installs_bit_for_bit() {
        let lab = crate::stage::Lab::world().unwrap();
        for seed in 0..100u64 {
            let (today, v1, next_today, next_v1) = both_draws(&lab, seed, InstallDraw::V1);
            match (today, v1) {
                (None, None) => {}
                (Some(t), Some((s, spread))) => {
                    assert_eq!(spread, None, "seed {seed}");
                    assert_eq!(variation_bits(&s.variation), variation_bits(&t.variation), "seed {seed}");
                    assert_eq!(format!("{s:?}"), format!("{t:?}"), "seed {seed}");
                }
                _ => panic!("seed {seed}: one draw dropped the frame, the other did not"),
            }
            assert_eq!(next_v1, next_today, "seed {seed}: v1 drew more than today");
        }
    }

    /// `--install rv1` keeps every draw v1 makes (the scene and its
    /// `Variation`, so a nominal rv1 frame is the v1 frame) and draws the
    /// spread after it. Over 400 draws: half spread (within four standard
    /// deviations), every value inside RV-A's range, each range reached to
    /// within a tenth of both ends.
    #[test]
    fn install_rv1_spreads_half_the_frames_over_rv_as_ranges() {
        let lab = crate::stage::Lab::world().unwrap();
        for seed in 0..20u64 {
            let (today, rv1, _, _) = both_draws(&lab, seed, InstallDraw::Rv1);
            assert_eq!(format!("{today:?}"), format!("{:?}", rv1.map(|(s, _)| s)), "seed {seed}");
        }
        let spread: Vec<Spread> = (0..400u64).filter_map(|seed| InstallDraw::Rv1.draw(&mut ChaCha8Rng::seed_from_u64(seed))).collect();
        assert!(spread.len().abs_diff(200) <= 40, "{} of 400 frames spread", spread.len());
        let (h, t, r, s) = (SPREAD_CEILING_M, SPREAD_TURN_DEG, SPREAD_ROLL_DEG, SPREAD_FOCAL_SCALE);
        assert_eq!((h, t, r, s, SPREAD_SHARE), ([2.30, 2.70], 3.0, 2.0, [0.97, 1.03], 0.5), "RV-A's numbers");
        let fields: [(&str, fn(&Spread) -> f64, [f64; 2]); 6] = [
            ("ceiling_m", |x| x.ceiling_m as f64, [h[0] as f32 as f64, h[1] as f32 as f64]),
            ("pitch_deg", |x| x.pitch_deg, [-t, t]),
            ("yaw_deg", |x| x.yaw_deg, [-t, t]),
            ("roll_deg", |x| x.roll_deg, [-r, r]),
            ("kb_weight", |x| x.kb_weight, [0.0, 1.0]),
            ("focal_scale", |x| x.focal_scale, s),
        ];
        for (name, get, [lo, hi]) in fields {
            let v: Vec<f64> = spread.iter().map(get).collect();
            let (min, max) = (v.iter().copied().fold(f64::INFINITY, f64::min), v.iter().copied().fold(f64::NEG_INFINITY, f64::max));
            let tenth = (hi - lo) / 10.0;
            assert!(lo <= min && max <= hi && min < lo + tenth && max > hi - tenth, "{name}: {min} to {max} against [{lo}, {hi}]");
        }
        assert_eq!((InstallDraw::parse("v1"), InstallDraw::parse("rv1")), (Ok(InstallDraw::V1), Ok(InstallDraw::Rv1)));
        assert!(InstallDraw::parse("v2").is_err());
    }

    /// The install draw in meta.jsonl and its audit (RV.1.5): a nominal
    /// frame writes the nominal values and a spread frame its own, read back
    /// exactly; the audit reports the shares and ranges of rows written as the
    /// data tool writes them (a struct with an optional `install`), nothing
    /// for a v1 split, and refuses a split with and without the field, a
    /// value out of range and a nominal row with other values.
    #[test]
    fn the_install_draw_is_written_and_audited() {
        #[derive(serde::Serialize, serde::Deserialize)]
        struct Row {
            i: usize,
            #[serde(skip_serializing_if = "Option::is_none")]
            install: Option<InstallMeta>,
        }
        let lines = |ms: &[Option<InstallMeta>]| ms.iter().map(|m| serde_json::to_string(&Row { i: 0, install: *m }).unwrap()).collect::<Vec<_>>().join("\n");
        let nominal = install_meta(None);
        assert_eq!(nominal, InstallMeta { kind: InstallKind::Nominal, ceiling_m: 2.4, pitch_deg: 0.0, yaw_deg: 0.0, roll_deg: 0.0, kb_weight: 0.0, focal_scale: 1.0 });
        let sp = install_meta(Some(&draw_spread(&mut ChaCha8Rng::seed_from_u64(3))));
        let text = lines(&[Some(nominal), Some(sp), Some(nominal)]);
        assert!(text.starts_with(r#"{"i":0,"install":{"kind":"nominal","ceiling_m":2.4,"#), "{text}");
        let back: Row = serde_json::from_str(text.lines().nth(1).unwrap()).unwrap();
        assert_eq!(back.install, Some(sp));
        let line = install_audit(&text).unwrap().expect("an rv1 split");
        assert!(line.starts_with("install rv1: 1 of 3 frames spread (33.3 %), 2 nominal; spread ceiling_m "), "{line}");
        assert_eq!(install_audit(&lines(&[None, None])).unwrap(), None);
        let e = install_audit(&lines(&[Some(nominal), None])).unwrap_err();
        assert!(e.contains("row 1 has no install draw"), "{e}");
        let e = install_audit(&lines(&[Some(InstallMeta { pitch_deg: 3.5, ..sp })])).unwrap_err();
        assert!(e.contains("install pitch_deg 3.5 outside [-3, 3]"), "{e}");
        let e = install_audit(&lines(&[Some(InstallMeta { kb_weight: 0.5, ..nominal })])).unwrap_err();
        assert!(e.contains("a nominal install with other values"), "{e}");
    }

    /// A spread frame is rendered and labelled by the unit drawn (RV-A:
    /// "labels come from the renderer's drawn camera"): its image is not the
    /// nominal unit's, and its keypoint labels are the drawn camera's
    /// projections of the joints, at least one of them a pixel or more from
    /// the nominal camera's.
    #[test]
    fn a_spread_frame_is_rendered_and_labelled_by_the_unit_drawn() {
        use vigil_world::camera_node::CeilingCamera;
        let lab = crate::stage::Lab::world().unwrap();
        let s = (0..50u64).filter_map(|seed| sample(&lab.stage, &lab.layout, &mut ChaCha8Rng::seed_from_u64(seed))).find(|s| !s.frame.people.is_empty()).expect("a scene with someone in it");
        let sp = Spread { ceiling_m: 2.65, pitch_deg: -2.0, yaw_deg: 2.5, roll_deg: 1.5, kb_weight: 0.8, focal_scale: 1.02 };
        let (cap, labels) = lab.capture_installed(&s, Some(&sp), 1, 0).unwrap();
        assert_ne!(cap.pixels, lab.capture(&s, 1, 0).unwrap().0.pixels, "the spread unit renders the nominal image");
        let drawn = CeilingCamera::installed(&lab.layout, &lab.robot, &lab.sensors, 1, s.variation, Some(&sp)).unwrap();
        let nominal = lab.camera(1, s.variation).unwrap();
        let (d, n) = (drawn.fisheye(), nominal.fisheye());
        let (mut labelled, mut moved) = (0, 0);
        for (j, q) in vigil_optics::mannequin::keypoints(&s.frame.people[0]).iter().enumerate() {
            let k = labels.keypoints[0][j];
            if k[2] == 0.0 {
                continue;
            }
            let (u, v) = d.project(*q - d.position).unwrap();
            assert!((k[0] as f64 - u).abs() < 1e-3 && (k[1] as f64 - v).abs() < 1e-3, "joint {j}: label {k:?}, drawn camera ({u}, {v})");
            let (nu, nv) = n.project(*q - n.position).unwrap();
            labelled += 1;
            moved += usize::from((nu - u).hypot(nv - v) >= 1.0);
        }
        assert!(labelled > 0 && moved > 0, "{labelled} joints labelled, {moved} a pixel from the nominal camera's");
    }
}
