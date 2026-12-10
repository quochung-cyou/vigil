//! The living room's dining set (its table and dining chairs) is outside the
//! ceiling camera's image at every installation pose the lab draws, so a
//! move of the set changes nothing the camera is asked to see (engineering review,
//! 2026-11-19, with DINING-2's layout row). A later move that brings any of
//! it into view fails here.
//!
//! - The camera: the lab's (`stage::Lab::camera`, vigil-world
//!   `CeilingCamera::new`: the sensor's mount and axis, the installation
//!   variation added and the axis normalised as the camera does).
//! - The poses: the nominal one and the 64 corners of the jitter box the
//!   sampler and the episodes draw from (`Variation::MOUNT_JITTER_M`,
//!   `Variation::AXIS_JITTER`: mount x, y, z and axis x, y, z each at ±).
//! - The geometry: what the renderer draws, vigil-optics
//!   `furniture::furniture` (the boxes `static_scene` puts in every scene
//!   the camera renders, on the CPU and the GPU alike): every vertex of
//!   every box, and every edge sampled at most `EDGE_STEP_M` apart.
//! - In the image: within the lens's field (half its stated diagonal field,
//!   vigil-optics `camera::FOV_DEG`), by the angle off the axis computed
//!   directly, and then projected (`Fisheye::project`) inside the image's
//!   pixel bounds as `CeilingCamera::sees` takes them. A point beyond the
//!   lens's field is out by that rule, whatever the projection, so no
//!   projection past 90° can land outside the bounds by accident.
//!   `CeilingCamera::sees` is not the test: it also asks that nothing
//!   hides the point, and the bedroom's east wall hides the set, so it is
//!   only printed.
//! - The margin: degrees off the axis beyond the image's edge at the
//!   point's azimuth, and pixels beyond the image's bounds (the model's
//!   r = f·θ, extended past the lens's field). The corners suffice only
//!   while the least margin is at least `CORNERS_SUFFICE` times the
//!   jitter's largest effect (the axis's largest turn over the corners plus
//!   the mount's largest change of the nearest point's angle off the axis);
//!   below that the box needs a grid of poses, and the test says so.
//!
//! Run with `--nocapture` for the `DINING-VIEW` lines.

use std::f64::consts::FRAC_PI_2;
use vigil_contract::FurnitureKind;
use vigil_optics::camera::{Fisheye, FOV_DEG};
use vigil_optics::geometry::{Shape, V3};
use vigil_perception_lab::stage::Lab;
use vigil_world::camera_node::Variation;

/// The edges' sampling step, m (the engineering review's: 1 cm or finer).
const EDGE_STEP_M: f64 = 0.01;
/// The least margin, as a multiple of the jitter's largest effect, at which
/// the jitter box's corners stand for the whole box (the engineering review's).
const CORNERS_SUFFICE: f64 = 3.0;

/// Every vertex of a renderer box (`Shape::Box`: centre, half extents along
/// its local axes, local x along heading `yaw`), and every point of its 12
/// edges at most `EDGE_STEP_M` apart.
fn box_points(c: V3, half: V3, yaw: f64) -> Vec<V3> {
    let axes = [V3::heading(yaw) * half.x, V3::heading(yaw + FRAC_PI_2) * half.y, V3::Z * half.z];
    let corner = |s: usize| (0..3).fold(c, |p, i| if s >> i & 1 == 1 { p + axes[i] } else { p - axes[i] });
    let mut out: Vec<V3> = (0..8).map(corner).collect();
    for s in 0..8usize {
        for i in (0..3).filter(|i| s >> i & 1 == 0) {
            let (a, b) = (corner(s), corner(s | 1 << i));
            let n = ((b - a).norm() / EDGE_STEP_M).ceil().max(1.0) as usize;
            out.extend((1..n).map(|k| a + (b - a) * (k as f64 / n as f64)));
        }
    }
    out
}

/// Where a point lies for camera `cam`: in the image or not, its angle off
/// the axis and the image edge's at its azimuth (rad), and how many pixels
/// beyond the image's bounds it projects.
struct Seen {
    in_image: bool,
    off_axis: f64,
    edge: f64,
    beyond_px: f64,
}

fn seen(cam: &Fisheye, lens_field: f64, p: V3) -> Seen {
    let d = (p - cam.position).normalized();
    let off_axis = cam.field_angle(d);
    let (x, y) = (d.dot(cam.right), d.dot(cam.down));
    let rho = x.hypot(y);
    let edge = (cam.cx / (x / rho).abs()).min(cam.cy / (y / rho).abs()) / cam.f_px;
    let (w, h) = (cam.width as f64, cam.height as f64);
    let (in_bounds, beyond_px) = match cam.project(d) {
        Some((u, v)) => ((0.0..w).contains(&u) && (0.0..h).contains(&v), (-u).max(u - w).max(0.0).hypot((-v).max(v - h).max(0.0))),
        None => (false, f64::INFINITY),
    };
    Seen { in_image: off_axis < lens_field && in_bounds, off_axis, edge, beyond_px }
}

#[test]
fn the_dining_set_is_outside_the_ceiling_cameras_image_at_every_installation_pose() {
    let lab = Lab::world().unwrap();
    let set: Vec<_> = lab.layout.furniture.iter().filter(|f| matches!(f.kind, FurnitureKind::Table | FurnitureKind::DiningChair)).collect();
    assert!(set.iter().any(|f| f.kind == FurnitureKind::Table) && set.iter().any(|f| f.kind == FurnitureKind::DiningChair), "the layout has no dining set");
    let mut points: Vec<(String, V3)> = Vec::new();
    for f in &set {
        for (k, prim) in vigil_optics::furniture::furniture(f, f.position, f.yaw_rad).prims.iter().enumerate() {
            match prim.shape {
                Shape::Box { c, half, yaw } => points.extend(box_points(c, half, yaw).into_iter().map(|p| (format!("{} box {k}", f.id), p))),
                ref other => panic!("{}: the renderer draws a part that is not a box: {other:?}", f.id),
            }
        }
    }
    let (m, a) = (Variation::MOUNT_JITTER_M, Variation::AXIS_JITTER);
    let sign = |c: usize, bit: usize| if c >> bit & 1 == 1 { 1.0 } else { -1.0 };
    let pm = |s: f64| if s > 0.0 { '+' } else { '-' };
    let mut poses: Vec<(String, Variation)> = vec![("nominal".into(), Variation::default())];
    for c in 0..64 {
        let mount = [0, 1, 2].map(|i| sign(c, i) * m[i]);
        let axis = [0, 1, 2].map(|i| sign(c, 3 + i) * a[i]);
        let name = format!("corner mount ({}{}{}) axis ({}{}{})", pm(mount[0]), pm(mount[1]), pm(mount[2]), pm(axis[0]), pm(axis[1]), pm(axis[2]));
        poses.push((name, Variation { mount_offset: mount, axis_offset: axis, ..Variation::default() }));
    }
    let lens_field = (FOV_DEG[2] / 2.0).to_radians();
    let cams: Vec<_> = poses.iter().map(|(_, v)| lab.camera(1, *v).unwrap()).collect();
    let nominal = cams[0].fisheye();
    let corner_field = nominal.cx.hypot(nominal.cy) / nominal.f_px;
    assert!(corner_field <= lens_field, "the image's corner ({:.2}°) lies beyond the lens's field ({:.2}°)", corner_field.to_degrees(), lens_field.to_degrees());
    let (mut least_deg, mut least_px): (Option<(f64, usize, usize, Seen)>, Option<(f64, usize, usize)>) = (None, None);
    let (mut in_image, mut sees) = (Vec::new(), 0usize);
    for (j, cam) in cams.iter().enumerate() {
        for (i, (what, p)) in points.iter().enumerate() {
            let s = seen(cam.fisheye(), lens_field, *p);
            if s.in_image {
                in_image.push(format!("{what} ({:.3}, {:.3}, {:.3}) at {}", p.x, p.y, p.z, poses[j].0));
            }
            sees += usize::from(cam.sees([p.x as f32, p.y as f32], p.z));
            let deg = (s.off_axis - s.edge).to_degrees();
            if least_px.as_ref().is_none_or(|l| s.beyond_px < l.0) {
                least_px = Some((s.beyond_px, i, j));
            }
            if least_deg.as_ref().is_none_or(|l| deg < l.0) {
                least_deg = Some((deg, i, j, s));
            }
        }
    }
    let (deg, i, j, s) = least_deg.unwrap();
    let (px, pi, pj) = least_px.unwrap();
    let at = |i: usize| format!("{} ({:.3}, {:.3}, {:.3})", points[i].0, points[i].1.x, points[i].1.y, points[i].1.z);
    for f in &set {
        println!("DINING-VIEW {} at ({:.3}, {:.3}), yaw {:.4} rad, size {:?} m", f.id, f.position[0], f.position[1], f.yaw_rad, f.size_m);
    }
    println!("DINING-VIEW {} points (box vertices and edges at <= {EDGE_STEP_M} m) x {} poses; the lens's field {:.2} deg off the axis, the image's corner {:.2} deg", points.len(), poses.len(), lens_field.to_degrees(), corner_field.to_degrees());
    println!(
        "DINING-VIEW least margin in degrees: {} at {}: {:.2} deg off the axis, the image's edge at its azimuth {:.2} deg, {deg:.2} deg beyond it ({:.1} px beyond the image)",
        at(i),
        poses[j].0,
        s.off_axis.to_degrees(),
        s.edge.to_degrees(),
        s.beyond_px
    );
    println!("DINING-VIEW least margin in pixels: {} at {}: {px:.1} px beyond the image", at(pi), poses[pj].0);
    // The jitter's largest effect: the axis's turn over the 64 corners, and
    // the mount's change of the nearest point's angle off the axis (the
    // mount corners alone, the axis nominal).
    let turn = |c: &vigil_world::camera_node::CeilingCamera| c.fisheye().axis.dot(nominal.axis).clamp(-1.0, 1.0).acos();
    let axis_turn = cams[1..].iter().map(turn).fold(0.0f64, f64::max);
    let nearest = points[i].1;
    let at_nominal = seen(nominal, lens_field, nearest).off_axis;
    let mount_effect = (0..8)
        .map(|c| lab.camera(1, Variation { mount_offset: [0, 1, 2].map(|k| sign(c, k) * m[k]), ..Variation::default() }).unwrap())
        .map(|cam| (seen(cam.fisheye(), lens_field, nearest).off_axis - at_nominal).abs())
        .fold(0.0f64, f64::max);
    let effect = (axis_turn + mount_effect).to_degrees();
    println!(
        "DINING-VIEW the jitter's largest effect: the axis turns up to {:.3} deg over the 64 corners, the mount moves the nearest point up to {:.3} deg off the axis, together {effect:.3} deg; the least margin is {:.1} times it",
        axis_turn.to_degrees(),
        mount_effect.to_degrees(),
        deg / effect
    );
    println!("DINING-VIEW CeilingCamera::sees (in the image and unoccluded): {sees} of {} point-poses; in the image: {}", points.len() * poses.len(), in_image.len());
    assert!(in_image.is_empty(), "{} point-poses of the dining set are in the ceiling camera's image, e.g. {}", in_image.len(), in_image[0]);
    assert!(deg >= CORNERS_SUFFICE * effect, "the least margin {deg:.2} deg is under {CORNERS_SUFFICE} x the jitter's largest effect {effect:.3} deg: test a grid over the jitter box, not its corners alone");
}
