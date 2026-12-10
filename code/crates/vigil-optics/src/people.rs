//! People as the rigged humans of `assets/humans` (code/crates/vigil-body):
//! the same files, in the same pose, as the website draws.
//!
//! Each person's recorded `BodyPose` (or, for a single frame with
//! no history, the still pose of their state) is skinned into one triangle
//! mesh per mesh part (body, hair, brows, lashes, eyes, garments, shoes),
//! each with its own BVH and its NIR surface (`scene::Material::Body`). A
//! part's tree structure is built once per character, in its bind pose, and
//! refitted to each frame's pose (`Bvh::Refit`); bounds are exact either way,
//! so the hits equal those of a tree built for the pose (`Bvh::Rebuild`).
//! Parts are skinned in parallel.
//! Alpha-masked parts (hair cards, brows, lashes) are drawn opaque: their
//! texture cut-outs are not sampled [D].
//!
//! Keypoints (the perception labels) are the skeleton's joints in that pose
//! (`vigil_body::pose::KEYPOINT_BONES`).
//!
//! Everyone in the frame is in the scene, wherever they are: the walls hide
//! a person in the bathroom, as they hide anything else. No duvet is modelled.

use crate::geometry::{Shape, V3};
use crate::mesh::{Topology, TriMesh};
use crate::scene::{Class, Material, Object, Prim};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use vigil_body::rig::Lod;
use vigil_contract::PersonFrame;

pub use vigil_body::pose::KEYPOINTS;

fn v3(p: [f64; 3]) -> V3 {
    V3::new(p[0], p[1], p[2])
}

fn posed(p: &PersonFrame) -> vigil_body::Posed<'static> {
    let body = vigil_body::body_of(p);
    vigil_body::evaluate(vigil_body::library(), Lod::Lod0, p, &body)
        .unwrap_or_else(|e| panic!("vigil-optics: person {:?}: {e}", p.id))
}

/// How a person's per-part BVHs are made for a frame. Both give the same
/// intersections (exact bounds either way); they differ in cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bvh {
    /// The character part's tree structure, built once in its bind pose and
    /// refitted to the pose: what `person` uses.
    Refit,
    /// A tree built from scratch for the pose (the reference).
    Rebuild,
}

/// Tree structures by (character figure, part), built on first use.
type TopologyCache = Mutex<HashMap<(usize, usize), Arc<Topology>>>;

fn topology(fig: &'static vigil_body::library::Figure, part: usize) -> Arc<Topology> {
    static CACHE: OnceLock<TopologyCache> = OnceLock::new();
    let key = (fig as *const _ as usize, part);
    let cache = CACHE.get_or_init(Default::default);
    if let Some(t) = cache.lock().expect("topology cache").get(&key) {
        return t.clone();
    }
    // Built outside the lock: a race builds the same tree twice, once kept.
    let p = &fig.asset.parts[part];
    let bind: Vec<V3> = p.positions.iter().map(|x| V3::new(x[0] as f64, x[1] as f64, x[2] as f64)).collect();
    let tris = p.indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
    let t = Arc::new(Topology::build(&bind, tris));
    cache.lock().expect("topology cache").entry(key).or_insert(t).clone()
}

/// The surfaces of one person.
pub fn person(p: &PersonFrame) -> Object {
    person_with(p, Bvh::Refit)
}

/// `person` with an explicit BVH strategy (`vigil_scene_bench` compares them).
pub fn person_with(p: &PersonFrame, bvh: Bvh) -> Object {
    let posed = posed(p);
    let fig: &'static vigil_body::library::Figure = posed.figure;
    let prims = (0..fig.asset.parts.len())
        .into_par_iter()
        .map(|i| {
            let skinned = posed.skin_part(i);
            let positions: Vec<V3> = skinned.positions.into_iter().map(v3).collect();
            let normals: Vec<V3> = skinned.normals.into_iter().map(v3).collect();
            let mesh = match bvh {
                Bvh::Refit => TriMesh::refit(&topology(fig, i), positions, normals),
                Bvh::Rebuild => {
                    let tris = fig.asset.parts[i].indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
                    TriMesh::new(positions, normals, tris)
                }
            };
            Prim::new(Shape::Mesh(Arc::new(mesh)), Material::Body(fig.surfaces[i]))
        })
        .collect();
    Object::new(Class::Person, prims)
}

/// World positions of the person's joints (`KEYPOINTS` order) in the same
/// pose `person` draws: ground truth for keypoint models.
pub fn keypoints(p: &PersonFrame) -> [V3; 14] {
    posed(p).keypoints().map(|j| V3::new(j[0] as f64, j[1] as f64, j[2] as f64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Ray;
    use crate::scene::Scene;
    use vigil_contract::Posture;
    use vigil_core::state::{PersonState, Role};

    fn frame(state: PersonState, support: f32) -> PersonFrame {
        PersonFrame {
            id: "p".into(),
            role: Role::Resident,
            position: [0.0, 0.0],
            yaw_rad: 0.0,
            support_height_m: support,
            posture: Posture::Standing,
            truth_state: state,
            breath_m: 0.0,
            breath_abdomen_m: 0.0,
            lying_side: Default::default(),
            duvet: Default::default(),
            body: None,
        }
    }

    #[test]
    fn a_standing_person_is_hit_from_above_and_the_side() {
        let p = frame(PersonState::Standing, 0.0);
        let s = Scene {
            objects: vec![person(&p)],
        };
        // Straight down onto the head (over the head keypoint).
        let head = keypoints(&p)[0];
        let down = Ray {
            o: V3::new(head.x, head.y, 3.0),
            d: V3::new(0.0, 0.0, -1.0),
        };
        let h = s.intersect(&down, 10.0).expect("head from above");
        assert!(h.p.z > head.z && h.p.z < 1.75, "head top at {} (centre {})", h.p.z, head.z);
        assert_eq!(h.class, Class::Person);
        // Horizontally at chest height from the side.
        let side = Ray {
            o: V3::new(0.0, -3.0, 1.2),
            d: V3::new(0.0, 1.0, 0.0),
        };
        let h = s.intersect(&side, 10.0).expect("chest from the side");
        assert!(h.p.y > -0.3 && h.p.y < 0.0, "chest side at {}", h.p.y);
        // Above the head: nothing.
        let over = Ray {
            o: V3::new(0.0, -3.0, 1.95),
            d: V3::new(0.0, 1.0, 0.0),
        };
        assert!(s.intersect(&over, 10.0).is_none());
    }

    /// The refitted bind-pose trees and trees built for the pose give the same
    /// nearest hit for every ray, in poses far from the bind pose.
    #[test]
    fn refitted_and_rebuilt_trees_see_the_same_person() {
        for (state, support) in [
            (PersonState::LyingInBed, 0.55),
            (PersonState::LyingOnFloor, 0.0),
            (PersonState::SittingOnBedEdge, 0.55),
            (PersonState::Walking, 0.0),
        ] {
            let p = frame(state, support);
            let a = Scene {
                objects: vec![person_with(&p, Bvh::Refit)],
            };
            let b = Scene {
                objects: vec![person_with(&p, Bvh::Rebuild)],
            };
            let bounds = a.objects[0].bounds;
            let c = (bounds.lo + bounds.hi) * 0.5;
            let mut hits = 0;
            for i in 0..2000 {
                let t = i as f64 * 0.618_033_988_75;
                let o = c + V3::new(2.5 * t.cos(), 2.5 * t.sin(), 1.5 + 0.8 * (t * 0.37).sin());
                let target = c + V3::new(0.4 * (t * 1.3).sin(), 0.4 * (t * 0.7).cos(), 0.3 * (t * 2.1).sin());
                let ray = Ray {
                    o,
                    d: (target - o).normalized(),
                };
                let ha = a.intersect(&ray, 10.0).map(|h| (h.p.x, h.p.y, h.p.z));
                let hb = b.intersect(&ray, 10.0).map(|h| (h.p.x, h.p.y, h.p.z));
                assert_eq!(ha, hb, "{state:?} ray {i}");
                hits += ha.is_some() as usize;
            }
            assert!(hits > 200, "{state:?}: only {hits} rays hit the person");
        }
    }

    #[test]
    fn keypoints_lie_inside_the_body_extent() {
        let p = frame(PersonState::LyingInBed, 0.55);
        let o = person(&p);
        for k in keypoints(&p) {
            assert!(k.x >= o.bounds.lo.x - 0.05 && k.x <= o.bounds.hi.x + 0.05, "{k:?} outside {:?}", o.bounds);
            assert!(k.z >= 0.5 && k.z <= o.bounds.hi.z + 0.05, "{k:?}");
        }
    }
}
