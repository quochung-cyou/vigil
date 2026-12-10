//! N-12: what the room camera does not see of a resident, sampled finely,
//! on the apartment before N-07 (`apartment::n07::pre_n07`), A1 (A1NoSofa)
//! and B (`apartment::build`): the bedroom's cells, and the en-suite's (M1).
//!
//! - Cells: the N-07 coverage grid (0.5 m cells to y 4.0 from the walls'
//!   inner faces, 0.25 m beyond), and 0.25 m cells over the en-suite.
//! - Poses per cell: the pelvis on a `SUB_M` sub-grid inside the cell, at
//!   headings every `heading_step_deg()` (15° unless N12_HEADING_DEG says
//!   otherwise), standing and lying on the floor.
//! - Physical poses only (vigil-world `pose_check`): standing, the people
//!   map's 0.22 m disc; lying, the drawn body's own outline (the posed mesh
//!   projected onto the floor, rasterised conservatively at 1 cm). A pose
//!   whose body goes into a wall or an item is rejected and counted by what
//!   it goes into.
//! - Seen: M1's measure, the person pixels of the room camera's image
//!   (`pose_check::person_pixels`, the capture's own count).
//! - The verdict per cell is the worst case. In the bedroom a cell is
//!   unseen if any physical pose in it is unseen, seen only if all are, and
//!   "no physical pose" if none is. In the en-suite (where M1 wants no one
//!   seen) a cell is seen if any physical pose with the body all in the
//!   en-suite is seen. Poses lying back across its threshold are counted
//!   apart.
//! - Each unseen bedroom cell is printed with one unseen pose, what stands
//!   on the line from the camera to its chest (`footprint::sight_blockers`;
//!   "outside the image" when the chest projects outside it), and its area.
//! - It asserts M1 on B, the apartment as built: no physical pose with the
//!   body all in the en-suite is seen.
//!
//! Release only, at nice 19 (`cargo test --release -p vigil-world --test
//! n12_coverage -- --ignored --nocapture`); it prints its own runtime.
//! Measured 2026-11-15 and again 2026-11-17 at 15° (the three layouts in
//! 661 s on the loaded shared host, in 39 s at load 1), with one result:
//! in the bedroom, on all three, one unseen cell standing ((4.31,
//! 0.81), in the bedroom door's corner) and three lying ((3.81, 0.81),
//! (4.31, 0.81), (4.31, 1.31)), each with no person pixel and the chest
//! outside the image.
//! In the en-suite no lying pose is seen; standing 0.165 m past the
//! doorway's inner face is seen before N-07 (two cells) and on A1 (one), and
//! not on B.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;
use vigil_contract::Posture;
use vigil_core::state::PersonState;
use vigil_nav::shape::Rect;
use vigil_world::apartment::n07::{build_option, pre_n07, EnsuiteOption};
use vigil_world::apartment::{self, Apartment};
use vigil_world::footprint::{named_obstacles, sight_blockers};
use vigil_world::pose_check::{clashes_among, person_pixels, posed_body, room_camera, room_view, PosedBody, RoomView, OUTLINE_CELL_M};

/// The pelvis sub-grid's step inside a cell, m.
const SUB_M: f32 = 0.05;

fn heading_step_deg() -> f32 {
    std::env::var("N12_HEADING_DEG").ok().and_then(|s| s.parse().ok()).unwrap_or(15.0)
}

/// One cell's tally for one posture.
#[derive(Default)]
struct Tally {
    poses: usize,
    physical: usize,
    /// Bedroom: the first unseen physical pose (pelvis, heading). En-suite:
    /// the first seen one with the body all in the en-suite.
    flagged: Option<([f32; 2], f32, usize)>,
    /// En-suite: physical poses lying back across the threshold, and how many are seen.
    across: usize,
    across_seen: usize,
    rejected: BTreeMap<String, usize>,
}

/// The cells: (centre, side).
fn bedroom_cells(apt: &Apartment) -> Vec<([f32; 2], f32)> {
    let bed = apt.layout.rooms.iter().find(|r| r.id == "bedroom").expect("the bedroom");
    let (x1, y1) = (bed.polygon.iter().map(|q| q[0]).fold(f32::MIN, f32::max) - 0.06, bed.polygon.iter().map(|q| q[1]).fold(f32::MIN, f32::max) - 0.06);
    let mut cells = Vec::new();
    for (ya, yb, step) in [(0.06f32, 4.0f32.min(y1), 0.5f32), (4.0, y1, 0.25)] {
        let mut y = ya + step / 2.0;
        while y < yb {
            let mut x = 0.06 + step / 2.0;
            while x < x1 {
                cells.push(([x, y], step));
                x += step;
            }
            y += step;
        }
    }
    cells
}

fn en_suite_bounds(apt: &Apartment) -> [f32; 4] {
    let bath = apt.layout.rooms.iter().find(|r| r.id == "bathroom").expect("the en-suite");
    let xs = bath.polygon.iter().map(|q| q[0]);
    let ys = bath.polygon.iter().map(|q| q[1]);
    [xs.clone().fold(f32::MAX, f32::min), ys.clone().fold(f32::MAX, f32::min), xs.fold(f32::MIN, f32::max), ys.fold(f32::MIN, f32::max)]
}

fn en_suite_cells(apt: &Apartment) -> Vec<([f32; 2], f32)> {
    let [x0, y0, x1, y1] = en_suite_bounds(apt);
    let step = 0.25f32;
    let mut cells = Vec::new();
    let mut y = y0 + step / 2.0;
    while y < y1 {
        let mut x = x0 + step / 2.0;
        while x < x1 {
            cells.push(([x, y], step));
            x += step;
        }
        y += step;
    }
    cells
}

/// Every pose of `cells` with `bodies` (one per heading), tallied per cell;
/// `en_suite`: the en-suite's wall line x0 (the M1 count), else the bedroom's.
fn tally(view: &RoomView, obstacles: &[(String, Rect)], bodies: &[Arc<PosedBody>], cells: &[([f32; 2], f32)], en_suite: Option<f32>) -> Vec<Tally> {
    let threads = std::thread::available_parallelism().map_or(1, |k| k.get());
    let chunk = cells.len().div_ceil(threads).max(1);
    let mut out: Vec<Tally> = (0..cells.len()).map(|_| Tally::default()).collect();
    std::thread::scope(|s| {
        for (cs, ts) in cells.chunks(chunk).zip(out.chunks_mut(chunk)) {
            s.spawn(move || {
                for (&(c, side), t) in cs.iter().zip(ts.iter_mut()) {
                    let k = (side / SUB_M).round() as usize;
                    for a in 0..k {
                        for b in 0..k {
                            let p = [c[0] - side / 2.0 + SUB_M / 2.0 + a as f32 * SUB_M, c[1] - side / 2.0 + SUB_M / 2.0 + b as f32 * SUB_M];
                            for (hk, body) in bodies.iter().enumerate() {
                                t.poses += 1;
                                let clash = clashes_among(obstacles, body, p);
                                if !clash.is_empty() {
                                    *t.rejected.entry(clash.join(" + ")).or_default() += 1;
                                    continue;
                                }
                                t.physical += 1;
                                match en_suite {
                                    None => {
                                        if t.flagged.is_none() && person_pixels(view, body, p, true) == 0 {
                                            t.flagged = Some((p, body.yaw, hk));
                                        }
                                    }
                                    Some(x0) => {
                                        let west = match body.posture {
                                            Posture::Standing => p[0] - vigil_world::pose_check::STANDING_RADIUS_M,
                                            _ => p[0] + body.cells.iter().map(|q| q[0]).fold(f32::MAX, f32::min) - OUTLINE_CELL_M / 2.0,
                                        };
                                        let seen = person_pixels(view, body, p, true) > 0;
                                        if west < x0 {
                                            t.across += 1;
                                            t.across_seen += usize::from(seen);
                                        } else if seen && t.flagged.is_none() {
                                            t.flagged = Some((p, body.yaw, hk));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            });
        }
    });
    out
}

#[test]
#[ignore = "N-12's sampler, release only: cargo test --release -p vigil-world --test n12_coverage -- --ignored --nocapture"]
fn n_12_what_the_room_camera_does_not_see_sampled_finely() {
    let start = Instant::now();
    let step = heading_step_deg();
    let headings: Vec<f32> = (0..(360.0 / step).round() as usize).map(|k| vigil_nav::geom::wrap((k as f32 * step).to_radians())).collect();
    println!("N-12 sampler: pelvis every {SUB_M} m inside each cell, headings every {step}° ({}), lying outline at {OUTLINE_CELL_M} m", headings.len());
    let postures = [("standing", Posture::Standing, PersonState::Standing), ("lying", Posture::OnFloor, PersonState::LyingOnFloor)];
    for (_, posture, state) in postures {
        let b = posed_body(posture, state, 0.0);
        if posture == Posture::OnFloor {
            println!("N-12 sampler: the lying outline {:.3} m2 (its bounding box {:.2} x {:.2} m)", b.outline_m2(), b.bounds.hi.x - b.bounds.lo.x, b.bounds.hi.y - b.bounds.lo.y);
        }
    }
    let mut seen_in_en_suite = Vec::new();
    for (name, apt) in [("before N-07".to_string(), pre_n07()), ("A1NoSofa".into(), build_option(EnsuiteOption::A1NoSofa)), ("B".into(), apartment::build())] {
        let t0 = Instant::now();
        let cam = room_camera(&apt);
        let view = room_view(&cam, &apt);
        let obstacles = named_obstacles(&apt.layout);
        let fe = cam.fisheye();
        for (pname, posture, state) in postures {
            let bodies: Vec<Arc<PosedBody>> = headings.iter().map(|&y| posed_body(posture, state, y)).collect();
            // The bedroom.
            let cells = bedroom_cells(&apt);
            let tallies = tally(&view, &obstacles, &bodies, &cells, None);
            let (mut seen, mut unseen, mut none, mut area) = (0, 0, 0, 0.0f32);
            let mut rejected: BTreeMap<String, usize> = BTreeMap::new();
            let mut per_cell: Vec<usize> = Vec::new();
            let mut rows = Vec::new();
            for (&(c, side), t) in cells.iter().zip(&tallies) {
                for (k, n) in &t.rejected {
                    *rejected.entry(k.clone()).or_default() += n;
                }
                if t.physical == 0 {
                    none += 1;
                    continue;
                }
                per_cell.push(t.physical);
                let Some((p, yaw, hk)) = t.flagged else {
                    seen += 1;
                    continue;
                };
                unseen += 1;
                area += side * side;
                let body = &bodies[hk];
                let chest = [p[0] + body.chest[0], p[1] + body.chest[1], body.chest[2]];
                let c3 = fe.position;
                let inside = fe
                    .project(vigil_optics::geometry::V3::new(chest[0] as f64, chest[1] as f64, chest[2] as f64) - c3)
                    .is_some_and(|(u, v)| (0.0..fe.width as f64).contains(&u) && (0.0..fe.height as f64).contains(&v));
                let on_line = sight_blockers(&apt.layout, [c3.x as f32, c3.y as f32, c3.z as f32], chest);
                rows.push(format!(
                    "N-12 {name}, {pname}: unseen cell ({:.3}, {:.3}), {side} m = {:.4} m2, {} physical poses; e.g. the pelvis at ({:.3}, {:.3}), heading {:.0}°; {}",
                    c[0],
                    c[1],
                    side * side,
                    t.physical,
                    p[0],
                    p[1],
                    yaw.to_degrees(),
                    if !inside {
                        "the chest outside the image".to_string()
                    } else if on_line.is_empty() {
                        "nothing of the layout on the line to the chest (hidden by the body itself or by an item's own shape)".to_string()
                    } else {
                        format!("on the line to the chest: {}", on_line.join(", "))
                    }
                ));
            }
            per_cell.sort_unstable();
            let poses: usize = tallies.iter().map(|t| t.poses).sum();
            let physical: usize = tallies.iter().map(|t| t.physical).sum();
            let mut top: Vec<(usize, String)> = rejected.into_iter().map(|(k, n)| (n, k)).collect();
            top.sort_by(|a, b| b.0.cmp(&a.0));
            println!(
                "N-12 {name}, {pname}, bedroom: {} cells: {seen} seen, {unseen} unseen ({area:.4} m2), {none} with no physical pose; {poses} poses, {physical} physical, {} rejected (most: {}); physical poses per cell min {}, median {}, max {}",
                cells.len(),
                poses - physical,
                top.iter().take(6).map(|(n, k)| format!("{n} into {k}")).collect::<Vec<_>>().join(", "),
                per_cell.first().copied().unwrap_or(0),
                per_cell.get(per_cell.len() / 2).copied().unwrap_or(0),
                per_cell.last().copied().unwrap_or(0)
            );
            for r in rows {
                println!("{r}");
            }
            // The en-suite (M1).
            let cells = en_suite_cells(&apt);
            let x0 = en_suite_bounds(&apt)[0];
            let tallies = tally(&view, &obstacles, &bodies, &cells, Some(x0));
            let poses: usize = tallies.iter().map(|t| t.poses).sum();
            let physical: usize = tallies.iter().map(|t| t.physical).sum();
            let across: usize = tallies.iter().map(|t| t.across).sum();
            let across_seen: usize = tallies.iter().map(|t| t.across_seen).sum();
            let none = tallies.iter().filter(|t| t.physical == t.across).count();
            let flagged: Vec<String> = cells
                .iter()
                .zip(&tallies)
                .filter_map(|(&(c, _), t)| t.flagged.map(|(p, yaw, _)| format!("cell ({:.3}, {:.3}): pelvis ({:.3}, {:.3}), heading {:.0}°", c[0], c[1], p[0], p[1], yaw.to_degrees())))
                .collect();
            println!(
                "N-12 {name}, {pname}, en-suite (M1): {} cells, {} with a seen pose, {none} with no physical pose all inside; {poses} poses, {} physical with the body all in the en-suite, {across} lying or standing back across the threshold ({across_seen} of them seen)",
                cells.len(),
                flagged.len(),
                physical - across
            );
            for f in &flagged {
                println!("N-12 {name}, {pname}, en-suite: seen, {f}");
            }
            // M1 holds for the apartment as built (B); the record's layouts are printed.
            if name == "B" {
                seen_in_en_suite.extend(flagged.into_iter().map(|f| format!("{name}, {pname}: {f}")));
            }
        }
        println!("N-12 {name}: {:.0} s", t0.elapsed().as_secs_f64());
    }
    println!("N-12 sampler: {:.0} s in all", start.elapsed().as_secs_f64());
    assert!(seen_in_en_suite.is_empty(), "the room camera sees into the en-suite: {seen_in_en_suite:?}");
}

/// N-12 by the bathroom door, on B: the bedroom cells within 1.5 m of the
/// door (those meeting x 2.9–4.44, y 2.9–4.66) with the door's leaf drawn
/// (the frames carry the door state, so the renderer draws
/// `vigil_contract::door::leaf_box`) open (π/2), ajar (π/6, vigil-day
/// `BathDoorHabit::AJAR_RAD`) and closed, and with no door state (no leaf,
/// the coverage above). The fine sampler's poses (`tally`), physical against
/// the layout and the leaf at that angle too, so no body goes through the
/// leaf. A cell's verdict is the worst over the three leaf states. Printed:
/// every cell unseen at some state, with the state and the pose. Asserts
/// nothing; a cell that newly fails is an N-12 addition. Measured
/// 2026-11-15 at 15° (393 s on the shared host): no cell unseen at any
/// state, standing or lying.
#[test]
#[ignore = "N-12's sampler by the door, release only: cargo test --release -p vigil-world --test n12_coverage -- --ignored --nocapture"]
fn n_12_the_bedroom_by_the_bathroom_door_with_its_leaf_open_ajar_and_closed() {
    use vigil_contract::door::{leaf_box, DOOR_CLOSED_RAD, DOOR_OPEN_RAD};
    let start = Instant::now();
    let step = heading_step_deg();
    let headings: Vec<f32> = (0..(360.0 / step).round() as usize).map(|k| vigil_nav::geom::wrap((k as f32 * step).to_radians())).collect();
    let apt = apartment::build();
    let cam = room_camera(&apt);
    let region = [2.9f32, 2.9, 4.44, 4.66];
    let cells: Vec<([f32; 2], f32)> = bedroom_cells(&apt)
        .into_iter()
        .filter(|&(c, s)| c[0] + s / 2.0 > region[0] && c[0] - s / 2.0 < region[2] && c[1] + s / 2.0 > region[1] && c[1] - s / 2.0 < region[3])
        .collect();
    println!("N-12 by the door: {} cells meeting x {}-{}, y {}-{}; headings every {step}°", cells.len(), region[0], region[2], region[1], region[3]);
    let states: [(&str, Option<f32>); 4] = [("no door state", None), ("open", Some(DOOR_OPEN_RAD)), ("ajar", Some(std::f32::consts::FRAC_PI_6)), ("closed", Some(DOOR_CLOSED_RAD))];
    // Per cell and posture: the first leaf state (of the three) at which it is unseen, and the pose.
    let mut worst: BTreeMap<(usize, &str), Vec<(String, [f32; 2], f32)>> = BTreeMap::new();
    let fe = cam.fisheye();
    for (state, a) in states {
        let view = vigil_world::pose_check::room_view_with_door(&cam, &apt, a);
        let mut obstacles = named_obstacles(&apt.layout);
        if let Some(a) = a {
            let b = leaf_box(&apt.layout, apartment::BATH_DOOR_ID, a).expect("the bathroom door's leaf");
            obstacles.push(("the door's leaf".into(), Rect { c: b.centre, yaw: b.yaw_rad, half: [b.size_m[0] / 2.0, b.size_m[1] / 2.0] }));
        }
        for (pname, posture, st) in [("standing", Posture::Standing, PersonState::Standing), ("lying", Posture::OnFloor, PersonState::LyingOnFloor)] {
            let bodies: Vec<Arc<PosedBody>> = headings.iter().map(|&y| posed_body(posture, st, y)).collect();
            let tallies = tally(&view, &obstacles, &bodies, &cells, None);
            let physical: usize = tallies.iter().map(|t| t.physical).sum();
            let by_leaf: usize = tallies.iter().map(|t| t.rejected.iter().filter(|(k, _)| k.contains("the door's leaf")).map(|(_, n)| n).sum::<usize>()).sum();
            let none = tallies.iter().filter(|t| t.physical == 0).count();
            let mut unseen = Vec::new();
            for (i, ((c, side), t)) in cells.iter().zip(&tallies).enumerate() {
                if let Some((p, yaw, hk)) = t.flagged {
                    let body = &bodies[hk];
                    let chest = [p[0] + body.chest[0], p[1] + body.chest[1], body.chest[2]];
                    let on_line = sight_blockers(&apt.layout, [fe.position.x as f32, fe.position.y as f32, fe.position.z as f32], chest);
                    unseen.push(format!(
                        "({:.3}, {:.3}) {side} m: the pelvis at ({:.3}, {:.3}), heading {:.0}° ({} physical; on the line to the chest: {})",
                        c[0],
                        c[1],
                        p[0],
                        p[1],
                        yaw.to_degrees(),
                        t.physical,
                        if on_line.is_empty() { "nothing of the layout".to_string() } else { on_line.join(", ") }
                    ));
                    if a.is_some() {
                        worst.entry((i, pname)).or_default().push((state.to_string(), p, yaw));
                    }
                }
            }
            println!(
                "N-12 by the door, {state}, {pname}: {} cells, {} unseen, {none} with no physical pose; {physical} physical poses ({by_leaf} rejected for going into the leaf){}",
                cells.len(),
                unseen.len(),
                if unseen.is_empty() { String::new() } else { format!("; unseen: {}", unseen.join("; ")) }
            );
        }
    }
    let rows: Vec<String> = worst
        .iter()
        .map(|((i, pname), at)| {
            let (c, side) = cells[*i];
            format!("({:.3}, {:.3}) {side} m = {:.4} m2, {pname}: unseen {}", c[0], c[1], side * side, at.iter().map(|(s, p, y)| format!("{s} (pelvis ({:.3}, {:.3}), heading {:.0}°)", p[0], p[1], y.to_degrees())).collect::<Vec<_>>().join(", "))
        })
        .collect();
    println!("N-12 by the door, the worst over the leaf's three states: {} unseen cell rows{}", rows.len(), if rows.is_empty() { String::new() } else { format!(": {}", rows.join("; ")) });
    println!("N-12 by the door: {:.0} s", start.elapsed().as_secs_f64());
}
