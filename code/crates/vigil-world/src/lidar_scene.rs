//! The apartment as the robot's LiDAR sees it: `vigil_sim::lidar` obstacles
//! built from the layout and the people and objects of a frame.
//!
//! - Walls: boxes along the centre line (layout thickness), split around
//!   openings so that an opening removes only its own vertical span. A door
//!   lets a low scan through; a window sill still blocks it.
//! - Door leaves: each door a frame lists (`WorldFrame::doors`), the box
//!   vigil_contract::door::leaf_box gives at its angle, so a closed door
//!   stops the scan and an open one stands in the room it swings into. A
//!   door the frame does not list stays an empty gap (`obstacles`). Its
//!   reflectivity is the scene manifest's door wood (`door_leaf_reflectivity`).
//! - Furniture: the footprint box from the floor to the item's height. Legged
//!   furniture (tables, chairs) counts as solid [D].
//! - The walker (movable, at its pose in the frame) is what vigil-hw
//!   `walkers::WALKER` is: four leg tubes (the front pair on wheels) and two
//!   low side rails, each at its own height, so a scan plane meets only what
//!   crosses it (`walker_obstacles`).
//! - People: vertical cylinders by posture (dimensions below, reference adult [D]).
//!
//! Reflectivities come from `vigil_sim::lidar::Material` [M].

use crate::devices::LIDAR_MOUNT_M;
use vigil_contract::*;
use vigil_core::state::PersonState;
use vigil_sim::lidar::{
    range_sigma_m, rays_per_scan, Footprint, Material, Obstacle, ANGLE_STEP_DEG, BLIND_RANGE_M,
};

/// Time between scans kept in the recording, seconds (the sensor scans at 10 Hz).
pub const LIDAR_SCAN_INTERVAL_S: f32 = 1.0;

/// Legs/torso cylinder radius of an upright person, metres [D].
const BODY_RADIUS_M: f64 = 0.15;
/// Standing height, metres [D].
const STANDING_HEIGHT_M: f64 = 1.70;
/// Seat to shoulder of a seated person, metres [D].
const SEATED_TORSO_M: f64 = 0.85;
/// Lower legs of a person seated on an edge: cylinder radius and its offset
/// ahead of the pelvis, metres [D].
const SHIN_RADIUS_M: f64 = 0.10;
const SHIN_AHEAD_M: f64 = 0.40;
/// A person lying down: footprint [along the body, across] and depth above
/// the support, metres [D]. The depth matches the chest surface 0.18 m above
/// the support in `resident::body_points` plus clothing.
const LYING_SIZE_M: [f64; 2] = [1.70, 0.40];
const LYING_DEPTH_M: f64 = 0.22;
/// Clothing and bedding.
const PERSON_MATERIAL: Material = Material::Fabric;
const WALL_MATERIAL: Material = Material::White;

/// How to read the recorded scans.
pub fn lidar_spec() -> LidarSpec {
    LidarSpec {
        rays: rays_per_scan() as u32,
        lidar_angle_step_deg: ANGLE_STEP_DEG as f32,
        lidar_mount_height_m: LIDAR_MOUNT_M,
        lidar_mount_x_m: vigil_robot::lidar::mount_xy()[0],
        min_range_m: BLIND_RANGE_M as f32,
        range_sigma_mm: (range_sigma_m() * 1e3) as f32,
        scan_interval_s: LIDAR_SCAN_INTERVAL_S,
    }
}

pub fn furniture_material(kind: FurnitureKind) -> Material {
    use FurnitureKind::*;
    match kind {
        Bed | Armchair | Sofa => Material::Fabric,
        Toilet | Sink => Material::White,
        Nightstand | Wheelchair | Walker | Wardrobe | Table | DiningChair | Plant | FloorLamp
        | RobotDock => Material::DarkFurniture,
    }
}

fn p64(p: P2) -> [f64; 2] {
    [p[0] as f64, p[1] as f64]
}

fn furniture_box(f: &Furniture, position: P2, yaw_rad: f32) -> Obstacle {
    Obstacle {
        footprint: Footprint::Box {
            centre: p64(position),
            size: [f.size_m[0] as f64, f.size_m[1] as f64],
            yaw: yaw_rad as f64,
        },
        z_m: [0.0, f.size_m[2] as f64],
        reflectivity: furniture_material(f.kind).reflectivity(),
    }
}

/// The reference walker (vigil-hw `walkers::WALKER`) at `position`, turned
/// `yaw_rad`: its four legs as vertical tubes (the front pair, +x, standing on
/// the wheels' tops) and its two low side rails as tubes between the legs at
/// their height.
fn walker_obstacles(position: P2, yaw_rad: f32) -> Vec<Obstacle> {
    let w = vigil_hw::walkers::WALKER;
    let (x, y, r) = (w.leg_x(), w.leg_y(), w.tube_r_m);
    let (s, c) = (yaw_rad as f64).sin_cos();
    let at = |p: [f64; 2]| [position[0] as f64 + c * p[0] - s * p[1], position[1] as f64 + s * p[0] + c * p[1]];
    let reflectivity = furniture_material(FurnitureKind::Walker).reflectivity();
    let mut v: Vec<Obstacle> = [[x, y], [x, -y], [-x, y], [-x, -y]]
        .iter()
        .map(|l| Obstacle {
            footprint: Footprint::Circle { centre: at(*l), radius: r },
            z_m: [if l[0] > 0.0 { w.wheel_top() } else { 0.0 }, w.h_m],
            reflectivity,
        })
        .collect();
    v.extend([y, -y].iter().map(|side| Obstacle {
        footprint: Footprint::Box { centre: at([0.0, *side]), size: [2.0 * x, 2.0 * r], yaw: yaw_rad as f64 },
        z_m: [w.low_rail_m - r, w.low_rail_m + r],
        reflectivity,
    }));
    v
}

/// Wall pieces: full height outside openings, and below the sill and above
/// the head of each opening.
fn wall_pieces(w: &Wall, openings: &[Opening]) -> Vec<Obstacle> {
    let (a, b) = (p64(w.a), p64(w.b));
    let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    let dir = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    let yaw = dir[1].atan2(dir[0]);
    let top = w.height_m as f64;
    let piece = |s0: f64, s1: f64, z0: f64, z1: f64| {
        let mid = (s0 + s1) / 2.0;
        Obstacle {
            footprint: Footprint::Box {
                centre: [a[0] + dir[0] * mid, a[1] + dir[1] * mid],
                size: [s1 - s0, w.thickness_m as f64],
                yaw,
            },
            z_m: [z0, z1],
            reflectivity: WALL_MATERIAL.reflectivity(),
        }
    };
    let mut cuts: Vec<&Opening> = openings.iter().filter(|o| o.wall_id == w.id).collect();
    cuts.sort_by(|x, y| x.offset_m.total_cmp(&y.offset_m));
    let mut out = Vec::new();
    let mut s = 0.0;
    for o in cuts {
        let (c0, c1) = (o.offset_m as f64, (o.offset_m + o.width_m) as f64);
        let (sill, head) = (o.sill_m as f64, (o.sill_m + o.height_m) as f64);
        if c0 > s {
            out.push(piece(s, c0, 0.0, top));
        }
        if sill > 0.0 {
            out.push(piece(c0, c1, 0.0, sill));
        }
        if head < top {
            out.push(piece(c0, c1, head, top));
        }
        s = s.max(c1);
    }
    if len > s {
        out.push(piece(s, len, 0.0, top));
    }
    out
}

fn cylinder(centre: [f64; 2], radius: f64, z_m: [f64; 2]) -> Obstacle {
    Obstacle {
        footprint: Footprint::Circle { centre, radius },
        z_m,
        reflectivity: PERSON_MATERIAL.reflectivity(),
    }
}

/// A person's shapes by posture.
pub fn person_obstacles(p: &PersonFrame) -> Vec<Obstacle> {
    let pos = p64(p.position);
    let yaw = p.yaw_rad as f64;
    let support = p.support_height_m as f64;
    match p.posture {
        Posture::Standing | Posture::Walking => {
            vec![cylinder(pos, BODY_RADIUS_M, [0.0, STANDING_HEIGHT_M])]
        }
        Posture::Sitting => {
            let mut v = vec![cylinder(
                pos,
                BODY_RADIUS_M,
                [support, support + SEATED_TORSO_M],
            )];
            // Seated on an edge (bed edge, chair): the lower legs hang to the floor.
            if support > 0.0 && p.truth_state != PersonState::SittingInBed {
                let shins = [
                    pos[0] + SHIN_AHEAD_M * yaw.cos(),
                    pos[1] + SHIN_AHEAD_M * yaw.sin(),
                ];
                v.push(cylinder(shins, SHIN_RADIUS_M, [0.0, support]));
            }
            v
        }
        Posture::Lying | Posture::OnFloor => vec![Obstacle {
            footprint: Footprint::Box {
                centre: pos,
                size: LYING_SIZE_M,
                yaw,
            },
            z_m: [support, support + LYING_DEPTH_M],
            reflectivity: PERSON_MATERIAL.reflectivity(),
        }],
    }
}

/// A door leaf's reflectivity: the scene manifest's door leaf material
/// (vigil_contract::door::DOOR_LEAF_MATERIAL), the one the IR renderer
/// draws it in (vigil-optics `scene::door_leaf`). Its albedo there is the
/// pine spectrum weighted at 850 nm; it stands in at the C1's 905 nm [D: the
/// manifest has no 905 nm value, and no spectrum is in the tree to give one].
pub fn door_leaf_reflectivity() -> f64 {
    vigil_optics::scene::scene_material(vigil_contract::door::DOOR_LEAF_MATERIAL).reflectance()
}

/// A door leaf at its frame angle (vigil_contract::door::leaf_box), from
/// the floor of its opening to its head.
fn leaf_obstacle(b: &vigil_contract::door::LeafBox) -> Obstacle {
    Obstacle {
        footprint: Footprint::Box {
            centre: p64(b.centre),
            size: [b.size_m[0] as f64, b.size_m[1] as f64],
            yaw: b.yaw_rad as f64,
        },
        z_m: [b.z_m[0] as f64, b.z_m[1] as f64],
        reflectivity: door_leaf_reflectivity(),
    }
}

/// The static part of the scene, built once; frames add people, objects
/// and door leaves.
pub struct LidarScene {
    fixed: Vec<Obstacle>,
    movable: Vec<Furniture>,
    /// Where the door leaves hang (`leaf_obstacle` places them per frame).
    layout: Layout,
}

impl LidarScene {
    pub fn new(layout: &Layout) -> Self {
        let mut fixed: Vec<Obstacle> = layout
            .walls
            .iter()
            .flat_map(|w| wall_pieces(w, &layout.openings))
            .collect();
        // The walker moves and is placed per frame; every other item stays put.
        let (movable, still): (Vec<&Furniture>, Vec<&Furniture>) = layout
            .furniture
            .iter()
            .partition(|f| f.kind == FurnitureKind::Walker);
        fixed.extend(
            still
                .iter()
                .map(|f| furniture_box(f, f.position, f.yaw_rad)),
        );
        LidarScene {
            fixed,
            movable: movable.into_iter().cloned().collect(),
            layout: layout.clone(),
        }
    }

    /// `obstacles_with_doors` with no door state: every opening an empty gap.
    pub fn obstacles(&self, people: &[PersonFrame], objects: &[ObjectFrame]) -> Vec<Obstacle> {
        self.obstacles_with_doors(people, objects, &[])
    }

    /// All obstacles for one frame: fixed ones, movable objects at their
    /// frame pose (matched by id), each door leaf `doors` lists at its angle,
    /// and every person in the frame: the walls among the fixed ones stop
    /// the rays to anyone behind them.
    pub fn obstacles_with_doors(&self, people: &[PersonFrame], objects: &[ObjectFrame], doors: &[DoorFrame]) -> Vec<Obstacle> {
        let mut v = self.fixed.clone();
        v.extend(
            doors
                .iter()
                .filter_map(|d| vigil_contract::door::leaf_box(&self.layout, &d.id, d.open_rad))
                .map(|b| leaf_obstacle(&b)),
        );
        for o in objects {
            if let Some(f) = self.movable.iter().find(|f| f.id == o.id) {
                if f.kind == FurnitureKind::Walker {
                    v.extend(walker_obstacles(o.position, o.yaw_rad));
                } else {
                    v.push(furniture_box(f, o.position, o.yaw_rad));
                }
            }
        }
        for p in people {
            v.extend(person_obstacles(p));
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apartment;
    use vigil_sim::lidar::{first_hit, LidarSim};

    const SCAN_Z: f64 = 0.30;

    fn in_plane(obs: &[Obstacle]) -> Vec<&Obstacle> {
        obs.iter().filter(|o| o.crosses(SCAN_Z)).collect()
    }

    /// From the bedroom, a ray through the living-room door crosses the living
    /// room (and may leave through the entry door, which lines up with it); one
    /// beside the door stops at the bedroom wall.
    #[test]
    fn bedroom_door_is_a_gap_and_window_sill_blocks() {
        let apt = apartment::build();
        let scene = LidarScene::new(&apt.layout);
        let obs = scene.obstacles(&[], &[]);
        let refs = in_plane(&obs);
        // Door "door-living": wall x = 4.5, y from 0.5 to 1.4.
        let through = first_hit([4.2, 0.95], 0.0, &refs);
        assert!(
            through.as_ref().is_none_or(|h| h.range_m > 2.0),
            "through the door: {through:?}"
        );
        let beside = first_hit([4.2, 1.8], 0.0, &refs).unwrap();
        assert!((beside.range_m - (0.3 - 0.06)).abs() < 1e-6, "{beside:?}");
        // Window "win-bedroom" in the west wall (y 1.55-2.20): the sill blocks at 0.30 m.
        let sill = first_hit([0.5, 1.875], core::f64::consts::PI, &refs).unwrap();
        assert!((sill.range_m - (0.5 - 0.06)).abs() < 1e-6, "{sill:?}");
        // The latched patio door (y 0.40-1.30) is wall to the LiDAR even with no
        // leaf in the frame: its opening is a doorway, but `obstacles` lists no
        // leaf, so a ray through it leaves the room; with the World's doors
        // (its leaf closed at rest) it stops on the leaf.
        let gap = first_hit([0.5, 0.85], core::f64::consts::PI, &refs);
        assert!(gap.as_ref().is_none_or(|h| h.range_m > 0.6), "an open doorway without the leaf: {gap:?}");
        let closed = scene.obstacles_with_doors(&[], &[], &crate::world::doors_at_rest(&apt.layout, &[], false));
        let leaf = first_hit([0.5, 0.85], core::f64::consts::PI, &in_plane(&closed)).expect("the closed patio leaf");
        assert!((leaf.range_m - (0.5 + 0.02)).abs() < 1e-5, "the leaf's room face at x -0.02: {leaf:?}");
    }

    /// The bathroom door from the bedroom: a ray through the doorway's middle
    /// (the en-suite's door, y 3.62–4.47) crosses the en-suite to its east
    /// wall (inner face x 7.06; at that height nothing else stands in the
    /// way: the shower is floor, its seat folded) while the frame lists no
    /// door and while the door stands open; closed, its leaf stops the ray
    /// on the bedroom face (x 4.44), as leaf_box places it.
    #[test]
    fn a_closed_bathroom_door_stops_a_ray_through_the_doorway() {
        use vigil_contract::door::{leaf_box, DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
        let apt = apartment::build();
        let scene = LidarScene::new(&apt.layout);
        let door = |a: f32| vec![DoorFrame { id: apartment::BATH_DOOR_ID.into(), open_rad: a }];
        let opening = apt.layout.openings.iter().find(|o| o.id == apartment::BATH_DOOR_ID).expect("the bathroom door");
        let from = [4.2f64, (opening.offset_m + opening.width_m / 2.0) as f64];
        let range = |doors: &[DoorFrame]| first_hit(from, 0.0, &in_plane(&scene.obstacles_with_doors(&[], &[], doors))).map(|h| h.range_m);
        let east_face = apartment::en_suite().fittings.clear[2];
        assert!((east_face - 7.06).abs() < 1e-5, "{east_face}");
        let far = east_face as f64 - from[0];
        for (what, r) in [("no door state", range(&[])), ("open", range(&door(DOOR_OPEN_RAD)))] {
            assert!(r.is_some_and(|r| (r - far).abs() < 1e-5), "{what}: {r:?}");
        }
        let face = leaf_box(&apt.layout, apartment::BATH_DOOR_ID, DOOR_CLOSED_RAD).unwrap().hinge[0] as f64;
        let closed = range(&door(DOOR_CLOSED_RAD)).expect("closed, the ray meets the leaf");
        assert!((closed - (face - from[0])).abs() < 1e-5 && (face - 4.44).abs() < 1e-6, "{closed} m, the face at {face}");
        assert_eq!(scene.obstacles(&[], &[]).len(), scene.obstacles_with_doors(&[], &[], &[]).len());
        // It returns the scene manifest's door wood, the renderer's material.
        let hit = first_hit(from, 0.0, &in_plane(&scene.obstacles_with_doors(&[], &[], &door(DOOR_CLOSED_RAD)))).unwrap();
        let wood = vigil_scene_door_wood_nir850();
        assert_eq!((hit.reflectivity, door_leaf_reflectivity()), (wood, wood));
    }

    /// The scene manifest's door wood albedo, read from the manifest itself.
    fn vigil_scene_door_wood_nir850() -> f64 {
        vigil_scene::Scene::shared().manifest.materials["door_wood"].nir850.value
    }

    #[test]
    fn standing_person_is_seen_and_person_on_floor_is_below_the_plane() {
        let mut p = PersonFrame {
            id: "r".into(),
            role: vigil_core::state::Role::Resident,
            position: [2.0, 0.0],
            yaw_rad: 0.0,
            support_height_m: 0.0,
            posture: Posture::Standing,
            truth_state: PersonState::Standing,
            breath_m: 0.0,
            breath_abdomen_m: 0.0,
            lying_side: Default::default(),
            duvet: Default::default(),
            body: None,
        };
        let obs = person_obstacles(&p);
        let h = first_hit([0.0, 0.0], 0.0, &in_plane(&obs)).unwrap();
        assert!((h.range_m - (2.0 - BODY_RADIUS_M)).abs() < 1e-6);
        p.posture = Posture::OnFloor;
        p.truth_state = PersonState::LyingOnFloor;
        assert!(in_plane(&person_obstacles(&p)).is_empty());
    }

    #[test]
    fn walker_is_placed_at_its_frame_pose() {
        let apt = apartment::build();
        let scene = LidarScene::new(&apt.layout);
        let walker = ObjectFrame {
            id: "walker".into(),
            position: [2.0, 1.0],
            yaw_rad: 0.0,
            moved_by: None,
        };
        let mut lidar = LidarSim::new(1);
        let obs = scene.obstacles(&[], &[walker]);
        let w = vigil_hw::walkers::WALKER;
        // A ray at a leg meets it: the near-left leg's surface, 0.7 m out.
        let r = lidar.scan([1.0, 1.0 + w.leg_y()], 0.0, SCAN_Z, &obs)[0].unwrap();
        assert!((r - (1.0 - w.leg_x() - w.tube_r_m)).abs() < 0.05, "{r}");
        // A ray along the walker's axis passes between its legs and rails.
        let r = lidar.scan([1.0, 1.0], 0.0, SCAN_Z, &obs)[0];
        assert!(r.is_none_or(|r| r > 1.0 + w.leg_x() + 0.05), "{r:?}");
    }

    /// At the C1's scan height (0.30 m) the walker's low rails are in the
    /// beam (vigil-hw: the reference walker's rail height); just above, only
    /// the legs.
    #[test]
    fn the_scan_plane_meets_the_walkers_low_rails_only_at_their_height() {
        let w = vigil_hw::walkers::WALKER;
        let rails = |z: f64| walker_obstacles([0.0, 0.0], 0.0).iter().filter(|o| matches!(o.footprint, Footprint::Box { .. }) && o.crosses(z)).count();
        assert_eq!(rails(w.low_rail_m), 2);
        assert_eq!(rails(w.low_rail_m + 2.0 * w.tube_r_m), 0);
        assert_eq!(walker_obstacles([0.0, 0.0], 0.0).iter().filter(|o| o.crosses(SCAN_Z)).count(), 6);
    }
}
