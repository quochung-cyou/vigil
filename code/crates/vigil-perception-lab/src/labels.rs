//! Ground-truth labels of a rendered frame, per camera pixel:
//! - segmentation class (from the renderer's per-pixel surface class),
//! - posture of the person a person pixel belongs to (the pixel's surface
//!   point, from its ray and range, assigned to the nearest person's joints),
//! - the person (index in the frame) a person pixel belongs to, by the same
//!   nearest-skeleton assignment,
//! - metric depth: the renderer's exact range along the pixel's ray, mm,
//! - each person's 14 joints projected through the camera's true pose, with
//!   visibility (2 seen, 1 occluded but in the image, 0 outside).

use crate::sampler::Rect;
use vigil_contract::{FurnitureKind, Layout, PerceivedPosture, PersonFrame};
use vigil_optics::camera::Fisheye;
use vigil_optics::geometry::V3;
use vigil_optics::mannequin;
use vigil_optics::render::Image;
use vigil_optics::scene::Class;
use vigil_perception::spec::{
    SEG_BACKGROUND, SEG_BED, SEG_CHAIR, SEG_FURNITURE, SEG_PERSON, SEG_ROBOT, SEG_WALKER, SEG_WALL,
};

/// Posture label of pixels that are not a person.
pub const NO_POSTURE: u8 = 255;
/// A joint is visible if the surface seen at its pixel is within this of the joint, m [D].
const VISIBLE_M: f64 = 0.15;
/// Most people labelled per frame.
pub const MAX_PEOPLE: usize = 3;

pub fn seg_class(c: u8) -> u8 {
    const FURNITURE: usize = 2;
    let class = Class::ALL.get(c as usize).copied().unwrap_or(Class::None);
    (match class {
        Class::None | Class::Floor | Class::Wall => SEG_BACKGROUND,
        Class::Bed => SEG_BED,
        Class::Furniture => FURNITURE,
        Class::Person => SEG_PERSON,
        Class::Robot => SEG_ROBOT,
        Class::Walker => SEG_WALKER,
    }) as u8
}

pub struct Labels {
    pub seg: Vec<u8>,
    pub posture: Vec<u8>,
    /// Index (into the frame's people) of the person a person pixel belongs
    /// to, NO_INSTANCE elsewhere.
    pub instance: Vec<u8>,
    /// Metric depth: range from the lens along the pixel's ray to the surface
    /// it sees, millimetres (the renderer's exact range); 0 where nothing is hit.
    pub depth_mm: Vec<u16>,
    /// [person][joint] = [u, v, visibility]; absent people are all zero.
    pub keypoints: [[[f32; 3]; 14]; MAX_PEOPLE],
}

/// Instance label of pixels that are not a person.
pub const NO_INSTANCE: u8 = 255;
/// Ranges beyond this are not a surface in the room (no hit), m.
const MAX_DEPTH_M: f32 = 30.0;

/// The renderer's range of a pixel as a depth label, mm (0: no surface).
pub fn depth_label_mm(range_m: f32, class: u8) -> u16 {
    let none = Class::ALL.get(class as usize).copied().unwrap_or(Class::None) == Class::None;
    if none || !range_m.is_finite() || range_m <= 0.0 || range_m > MAX_DEPTH_M {
        0
    } else {
        (range_m * 1000.0).round().clamp(1.0, u16::MAX as f32) as u16
    }
}

/// A chair's box takes points this far outside its footprint and top, m [D]
/// (the renderer's furniture meshes stay inside their layout boxes).
const CHAIR_MARGIN_M: f32 = 0.05;

/// The v2 class of a rendered pixel (spec::SEG_CLASSES_V2): floor and wall
/// apart, and furniture pixels whose surface point lies in a chair's box
/// (layout footprint and height) are chairs. No surface (through a window)
/// counts as wall [D].
pub fn seg_class_v2(c: u8, p: V3, layout: &Layout) -> u8 {
    let class = Class::ALL.get(c as usize).copied().unwrap_or(Class::None);
    (match class {
        Class::None | Class::Wall => SEG_WALL,
        Class::Floor => SEG_BACKGROUND,
        Class::Bed => SEG_BED,
        Class::Person => SEG_PERSON,
        Class::Robot => SEG_ROBOT,
        Class::Walker => SEG_WALKER,
        Class::Furniture => {
            let in_chair = layout.furniture.iter().any(|f| {
                matches!(f.kind, FurnitureKind::Armchair | FurnitureKind::DiningChair)
                    && p.z as f32 <= f.size_m[2] + CHAIR_MARGIN_M
                    && {
                        let r = Rect::of(f);
                        let l = r.local([p.x as f32, p.y as f32]);
                        l[0].abs() <= r.half[0] + CHAIR_MARGIN_M
                            && l[1].abs() <= r.half[1] + CHAIR_MARGIN_M
                    }
            });
            if in_chair {
                SEG_CHAIR
            } else {
                SEG_FURNITURE
            }
        }
    }) as u8
}

/// Labels with v1's six segmentation classes.
pub fn labels(img: &Image, cam: &Fisheye, people: &[(PersonFrame, PerceivedPosture)]) -> Labels {
    labels_with(img, cam, people, None)
}

/// Labels; with `v2_layout` the segmentation uses v2's eight classes
/// (seg_class_v2, chairs found in that furniture arrangement).
pub fn labels_with(
    img: &Image,
    cam: &Fisheye,
    people: &[(PersonFrame, PerceivedPosture)],
    v2_layout: Option<&Layout>,
) -> Labels {
    let joints: Vec<[V3; 14]> = people.iter().map(|(p, _)| mannequin::keypoints(p)).collect();
    let n = img.width * img.height;
    let mut seg = vec![0u8; n];
    let mut posture = vec![NO_POSTURE; n];
    let mut instance = vec![NO_INSTANCE; n];
    let mut depth_mm = vec![0u16; n];
    for j in 0..img.height {
        for i in 0..img.width {
            let k = j * img.width + i;
            let px = img.px[k];
            let p = cam.position + cam.ray_dir(i as f64 + 0.5, j as f64 + 0.5) * px.range_m as f64;
            seg[k] = match v2_layout {
                Some(layout) => seg_class_v2(px.class, p, layout),
                None => seg_class(px.class),
            };
            depth_mm[k] = depth_label_mm(px.range_m, px.class);
            if seg[k] as usize == SEG_PERSON && !people.is_empty() {
                let best = joints
                    .iter()
                    .enumerate()
                    .map(|(pi, js)| (pi, segment_distance(js, p)))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(pi, _)| pi)
                    .unwrap_or(0);
                posture[k] = people[best].1.index() as u8;
                instance[k] = best.min(NO_INSTANCE as usize - 1) as u8;
            }
        }
    }
    let mut keypoints = [[[0f32; 3]; 14]; MAX_PEOPLE];
    for (pi, js) in joints.iter().enumerate().take(MAX_PEOPLE) {
        for (ji, &q) in js.iter().enumerate() {
            let Some((u, v)) = cam.project(q - cam.position) else {
                continue;
            };
            if u < 0.0 || v < 0.0 || u >= img.width as f64 || v >= img.height as f64 {
                continue;
            }
            let k = v as usize * img.width + u as usize;
            let seen = img.px[k];
            let dist = (q - cam.position).norm();
            let visible = seg_class(seen.class) as usize == SEG_PERSON
                && (seen.range_m as f64 - dist).abs() <= VISIBLE_M;
            keypoints[pi][ji] = [u as f32, v as f32, if visible { 2.0 } else { 1.0 }];
        }
    }
    Labels {
        seg,
        posture,
        instance,
        depth_mm,
        keypoints,
    }
}

/// Distance from a point to a person's skeleton (head-neck, limbs, trunk).
fn segment_distance(j: &[V3; 14], p: V3) -> f64 {
    const BONES: [(usize, usize); 13] = [
        (0, 1),
        (1, 2),
        (1, 3),
        (2, 4),
        (4, 6),
        (3, 5),
        (5, 7),
        (2, 8),
        (3, 9),
        (8, 10),
        (10, 12),
        (9, 11),
        (11, 13),
    ];
    BONES
        .iter()
        .map(|&(a, b)| {
            let (a, b) = (j[a], j[b]);
            let ab = b - a;
            let t = ((p - a).dot(ab) / ab.dot(ab).max(1e-12)).clamp(0.0, 1.0);
            (a + ab * t - p).norm()
        })
        .fold(f64::INFINITY, f64::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulator_classes_map_to_model_classes() {
        assert_eq!(seg_class(Class::Floor as u8) as usize, SEG_BACKGROUND);
        assert_eq!(seg_class(Class::Person as u8) as usize, SEG_PERSON);
        assert_eq!(seg_class(Class::Walker as u8) as usize, SEG_WALKER);
        assert_eq!(seg_class(Class::Robot as u8) as usize, SEG_ROBOT);
        assert_eq!(seg_class(Class::Bed as u8) as usize, SEG_BED);
        assert_eq!(seg_class(Class::Furniture as u8), 2);
    }

    #[test]
    fn v2_classes_split_floor_wall_and_chairs() {
        let layout = vigil_world::apartment::build().layout;
        let chair = layout
            .furniture
            .iter()
            .find(|f| f.kind == FurnitureKind::Armchair)
            .unwrap();
        let wardrobe = layout
            .furniture
            .iter()
            .find(|f| f.kind == FurnitureKind::Wardrobe)
            .unwrap();
        let at = |f: &vigil_contract::Furniture, z: f64| {
            V3::new(f.position[0] as f64, f.position[1] as f64, z)
        };
        let furn = Class::Furniture as u8;
        assert_eq!(seg_class_v2(furn, at(chair, 0.5), &layout) as usize, SEG_CHAIR);
        assert_eq!(seg_class_v2(furn, at(wardrobe, 1.0), &layout) as usize, SEG_FURNITURE);
        assert_eq!(seg_class_v2(Class::Floor as u8, at(chair, 0.0), &layout) as usize, SEG_BACKGROUND);
        assert_eq!(seg_class_v2(Class::Wall as u8, at(chair, 2.0), &layout) as usize, SEG_WALL);
        assert_eq!(seg_class_v2(Class::Person as u8, at(chair, 0.5), &layout) as usize, SEG_PERSON);
        // v2 classes fold back into v1's.
        for c in Class::ALL {
            let v2 = seg_class_v2(c as u8, at(chair, 0.5), &layout);
            assert_eq!(vigil_perception::spec::v1_class(v2), seg_class(c as u8), "{c:?}");
        }
    }

    #[test]
    fn depth_labels_are_millimetres_and_zero_without_a_surface() {
        assert_eq!(depth_label_mm(2.3456, Class::Floor as u8), 2346);
        assert_eq!(depth_label_mm(2.0, Class::None as u8), 0);
        assert_eq!(depth_label_mm(f32::INFINITY, Class::Wall as u8), 0);
        assert_eq!(depth_label_mm(0.0, Class::Wall as u8), 0);
    }
}
