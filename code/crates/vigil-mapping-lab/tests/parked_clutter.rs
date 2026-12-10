//! The robot's localiser (vigil-mapping localize, the product's) against
//! two references for the same scans: the 4 cm occupancy grid
//! (`Localizer::on_grid`) and the true surfaces at the scan height
//! (`Localizer::on_surfaces`, what a map's `MapSurfaces` hold at best). The
//! scans are cast by the care-home World's LiDAR model (vigil-world
//! lidar_scene + robot_sensors::moving_scan) and read as the driver
//! delivers them (`LaserScan::from_driver`). The true surfaces come from the
//! scene itself, so these numbers bound what a mapped surface layer can do;
//! a robot's own map adds its SLAM errors (run-2, "against its own map").
//!
//! - Parked beside things the map does not have (the walker, a person, a
//!   moved chair): every scan sees the same scene, so a pull is a bias.
//! - Over the apartment's rooms: the grid's bias is general, the surfaces' is not.
//! - Driving: the heading the grid costs.

use vigil_contract::{FurnitureKind, ObjectFrame, PersonFrame, Posture};
use vigil_core::state::{PersonState, Role};
use vigil_mapping::localize::{Localizer, LocalizerConfig};
use vigil_mapping::{LaserScan, Se2};
use vigil_nav::{Grid, Pose2};
use vigil_sim::lidar::{Footprint, LidarSim, Obstacle, ANGLE_STEP_DEG};
use vigil_world::apartment::{build, Apartment};
use vigil_world::devices::LIDAR_MOUNT_M;
use vigil_world::lidar_scene::LidarScene;
use vigil_world::robot_sensors::moving_scan;

/// Where the care-home night parked the robot after a dispatch (D-22
/// bisect at 4148d64, apartment frame): beside the walker at its start,
/// the armchair just behind.
fn parked() -> Pose2 {
    Pose2 { x: 2.11, y: 1.23, yaw: 112f32.to_radians() }
}

/// What the localiser matches against.
enum Reference<'a> {
    Grid(&'a Grid),
    Surfaces(&'a [[f32; 2]]),
}

fn localizer(reference: &Reference, start: Se2) -> Localizer {
    match reference {
        Reference::Grid(g) => Localizer::on_grid(g, start, LocalizerConfig::default()),
        Reference::Surfaces(s) => Localizer::on_surfaces(s, start, LocalizerConfig::default()).expect("surfaces"),
    }
}

type Mask<'a> = Option<&'a dyn Fn(usize) -> bool>;

/// Mean error of the estimate over `scans` revolutions with the robot
/// standing at `pose` among `obstacles`, the localiser started on the truth:
/// ((x, y) bias m, heading bias °). `mask` drops rays before the localiser
/// sees them.
fn parked_bias(reference: &Reference, obstacles: &[Obstacle], pose: Pose2, mask: Mask, scans: usize) -> ([f64; 2], f64) {
    let truth = Se2::new(pose.x as f64, pose.y as f64, pose.yaw as f64);
    let mut loc = localizer(reference, truth);
    let mut lidar = LidarSim::new(7);
    let (mut sx, mut sy, mut sh) = (0.0, 0.0, 0.0);
    for _ in 0..scans {
        let mut r = moving_scan(&mut lidar, pose, pose, LIDAR_MOUNT_M as f64, obstacles);
        if let Some(m) = mask {
            for (i, v) in r.iter_mut().enumerate() {
                if m(i) {
                    *v = None;
                }
            }
        }
        let p = loc.correct(&LaserScan::from_driver(&r, ANGLE_STEP_DEG as f32));
        sx += p.x - truth.x;
        sy += p.y - truth.y;
        sh += vigil_mapping::geom::wrap(p.th - truth.th);
    }
    let n = scans as f64;
    ([sx / n, sy / n], (sh / n).to_degrees())
}

fn norm(v: [f64; 2]) -> f64 {
    v[0].hypot(v[1])
}

/// Whether `p` lies inside the polygon (even-odd rule).
fn inside(poly: &[[f32; 2]], p: [f32; 2]) -> bool {
    let mut odd = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            odd = !odd;
        }
    }
    odd
}

fn walker_at(apt: &Apartment, position: [f32; 2]) -> ObjectFrame {
    let w = apt.layout.furniture.iter().find(|f| f.kind == FurnitureKind::Walker).expect("the apartment has a walker");
    ObjectFrame { id: w.id.clone(), position, yaw_rad: w.yaw_rad, moved_by: None }
}

fn standing(position: [f32; 2]) -> PersonFrame {
    PersonFrame {
        id: "visitor".into(),
        role: Role::Visitor,
        position,
        yaw_rad: 0.0,
        support_height_m: 0.0,
        posture: Posture::Standing,
        truth_state: PersonState::Standing,
        breath_m: 0.0,
        breath_abdomen_m: 0.0,
        lying_side: Default::default(),
        duvet: Default::default(),
        body: None,
    }
}

/// The true surfaces: every obstacle the scan plane crosses, its outline
/// every centimetre (the scene the LiDAR is cast in, so exact by construction).
fn true_surfaces(obstacles: &[Obstacle]) -> Vec<[f32; 2]> {
    let mut out = Vec::new();
    for o in obstacles.iter().filter(|o| o.crosses(LIDAR_MOUNT_M as f64)) {
        match o.footprint {
            Footprint::Box { centre, size, yaw } => {
                let (s, c) = yaw.sin_cos();
                let (hx, hy) = (size[0] / 2.0, size[1] / 2.0);
                let corners = [[-hx, -hy], [hx, -hy], [hx, hy], [-hx, hy]];
                for k in 0..4 {
                    let (a, b) = (corners[k], corners[(k + 1) % 4]);
                    let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / 0.01).ceil().max(1.0) as usize;
                    for i in 0..n {
                        let t = i as f64 / n as f64;
                        let (lx, ly) = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
                        out.push([(centre[0] + c * lx - s * ly) as f32, (centre[1] + s * lx + c * ly) as f32]);
                    }
                }
            }
            Footprint::Circle { centre, radius } => {
                let n = (2.0 * core::f64::consts::PI * radius / 0.01).ceil().max(8.0) as usize;
                for i in 0..n {
                    let a = 2.0 * core::f64::consts::PI * i as f64 / n as f64;
                    out.push([(centre[0] + radius * a.cos()) as f32, (centre[1] + radius * a.sin()) as f32]);
                }
            }
        }
    }
    out
}

/// Parked beside the walker (its legs and rails in view, 27 returns at
/// HEAD 4d76b4e, vigil_hw::hitch; the armchair 5 cm
/// off the bumper behind), a person half a metre to the left, the armchair
/// moved 0.5 m: on the true surfaces, refining on the inliers, the estimate
/// stays within 4 mm (measured 0.2–2.6 mm). The same scans on the 4 cm grid
/// are printed beside them (about 1 cm in every case: the grid's own bias).
#[test]
fn parked_beside_unmapped_things_the_estimate_stays_on_the_truth() {
    let apt = build();
    let pose = parked();
    let scene = LidarScene::new(&apt.layout);
    let clear = scene.obstacles(&[], &[]);
    let walker = scene.obstacles(&[], &[walker_at(&apt, apt.places.walker_start)]);
    // The walker's own returns, found by casting both scenes with the same
    // noise: rays that come back more than 5 cm shorter hit the walker.
    let (mut a, mut b) = (LidarSim::new(7), LidarSim::new(7));
    let r_clear = moving_scan(&mut a, pose, pose, LIDAR_MOUNT_M as f64, &clear);
    let r_walker = moving_scan(&mut b, pose, pose, LIDAR_MOUNT_M as f64, &walker);
    let on_walker: Vec<bool> = r_clear
        .iter()
        .zip(&r_walker)
        .map(|(c, w)| match (c, w) {
            (Some(c), Some(w)) => w + 0.05 < *c,
            (None, Some(_)) => true,
            _ => false,
        })
        .collect();
    let n_walker = on_walker.iter().filter(|w| **w).count();
    assert!(n_walker > 15, "the walker is in view ({n_walker} returns)");
    let walker_returns_removed = |i: usize| on_walker[i];
    let left = pose.yaw + core::f32::consts::FRAC_PI_2;
    let person = scene.obstacles(&[standing([pose.x + 0.5 * left.cos(), pose.y + 0.5 * left.sin()])], &[]);
    let mut moved = apt.layout.clone();
    moved.furniture.iter_mut().find(|f| f.id == "armchair").expect("armchair").position[0] += 0.5;
    let chair_moved = LidarScene::new(&moved).obstacles(&[], &[]);
    let surfaces = true_surfaces(&clear);

    // (case, scene, mask, bound on the true surfaces, m)
    let cases: [(&str, &[Obstacle], Mask, f64); 5] = [
        ("clear", &clear, None, 0.001),
        ("walker beside", &walker, None, 0.004),
        ("walker, its returns removed", &walker, Some(&walker_returns_removed), 0.002),
        ("person beside", &person, None, 0.004),
        ("armchair moved 0.5 m", &chair_moved, None, 0.003),
    ];
    for (name, obs, mask, bound) in cases {
        let (s, sh) = parked_bias(&Reference::Surfaces(&surfaces), obs, pose, mask, 30);
        let (g, gh) = parked_bias(&Reference::Grid(&apt.map), obs, pose, mask, 30);
        eprintln!("{name:>28}: surfaces {:.4} m {:+.3}°; 4 cm grid {:.4} m {:+.3}°", norm(s), sh, norm(g), gh);
        assert!(norm(s) < bound, "{name}: {:.4} m on the true surfaces", norm(s));
        assert!(sh.abs() < 0.15, "{name}: heading {sh}°");
    }
}

/// Over the apartment's rooms (0.5 m lattice, 0.35 m clear of every surface,
/// two headings), clear scene: on the true surfaces the parked bias stays
/// under 2 mm at the median and 3 mm at the 90th percentile; the 4 cm grid's
/// is printed beside (about 1 cm at the median).
#[test]
fn over_the_rooms_the_surfaces_carry_no_bias() {
    let apt = build();
    let clear = LidarScene::new(&apt.layout).obstacles(&[], &[]);
    let surfaces = true_surfaces(&clear);
    let clearance = apt.map.inflated(0.35);
    let mut rows: Vec<(f64, f64)> = Vec::new();
    for ix in 0..18 {
        for iy in 0..9 {
            let p = [0.25 + 0.5 * ix as f32, 0.25 + 0.5 * iy as f32];
            let in_a_room = apt.layout.rooms.iter().any(|r| inside(&r.polygon, p));
            if !in_a_room || clearance.cell_of(p).is_none_or(|c| clearance.occupied(c)) {
                continue;
            }
            for yaw in [0.3f32, 1.9] {
                let pose = Pose2 { x: p[0], y: p[1], yaw };
                let s = norm(parked_bias(&Reference::Surfaces(&surfaces), &clear, pose, None, 10).0);
                let g = norm(parked_bias(&Reference::Grid(&apt.map), &clear, pose, None, 10).0);
                rows.push((s, g));
            }
        }
    }
    let pct = |mut v: Vec<f64>, q: f64| {
        v.sort_by(|a, b| a.total_cmp(b));
        v[((v.len() - 1) as f64 * q).round() as usize]
    };
    let s: Vec<f64> = rows.iter().map(|r| r.0).collect();
    let g: Vec<f64> = rows.iter().map(|r| r.1).collect();
    let (s50, s90, g50, g90) = (pct(s.clone(), 0.5), pct(s, 0.9), pct(g.clone(), 0.5), pct(g, 0.9));
    eprintln!("{} poses: surfaces median {s50:.4} p90 {s90:.4} m; 4 cm grid median {g50:.4} p90 {g90:.4} m", rows.len());
    assert!(rows.len() > 50, "{} poses", rows.len());
    assert!(s50 < 0.002 && s90 < 0.003, "surfaces: median {s50} p90 {s90}");
}

/// The apartment's surfaces as a map stores them (`surfaces::from_keyframes`:
/// 2 cm cells, 5 mm quanta, base64 pairs) fit the SiteMap cap with half of it
/// to spare. A real run scatters each wall over a few cells' depth (range
/// noise, pose error): the mapping-6 runs gave 7 956 (wing-4) and 8 138
/// (night) points against this outline's ~4 500, so allow three times the
/// outline, plus the rest of a site map (about 20 KB today). Pretty-printing
/// (vigil_map_run writes the map that way) must not grow them.
#[test]
fn surfaces_fit_the_sitemap_cap() {
    let apt = build();
    let outline: Vec<[f64; 2]> = true_surfaces(&LidarScene::new(&apt.layout).obstacles(&[], &[])).iter().map(|p| [p[0] as f64, p[1] as f64]).collect();
    let s = vigil_mapping::surfaces::from_keyframes(&[(Se2::IDENTITY, outline.as_slice())]);
    let json = serde_json::to_string(&s).expect("json").len();
    let pretty = serde_json::to_string_pretty(&s).expect("json").len();
    let worst = 3 * pretty + 20 * 1024;
    eprintln!("{} surface points, {json} bytes as JSON ({pretty} pretty); worst case {worst} of {}", s.count, vigil_contract::MAX_SITEMAP_BYTES);
    assert!(pretty < json + 200, "pretty-printing grew the surfaces: {json} → {pretty}");
    assert!(worst < vigil_contract::MAX_SITEMAP_BYTES / 2, "{worst} bytes");
}

/// Driving the bedroom (east 1.5 m at 0.3 m/s, a quarter turn at 1 rad/s,
/// north 0.9 m, a half turn, back) with exact odometry, so the localiser's
/// error is the reference's alone: heading and position RMSE on the true
/// surfaces against the 4 cm grid.
#[test]
fn driving_the_heading_error_is_the_grids() {
    let apt = build();
    let clear = LidarScene::new(&apt.layout).obstacles(&[], &[]);
    let surfaces = true_surfaces(&clear);
    // (v m/s, ω rad/s, seconds)
    let legs = [(0.3, 0.0, 5.0), (0.0, 1.0, std::f64::consts::FRAC_PI_2), (0.3, 0.0, 3.0), (0.0, 1.0, std::f64::consts::PI), (0.3, 0.0, 3.0)];
    let start = Pose2 { x: 2.0, y: 1.6, yaw: 0.0 };
    let run = |reference: Reference| -> (f64, f64) {
        let s0 = Se2::new(start.x as f64, start.y as f64, start.yaw as f64);
        let mut loc = localizer(&reference, s0);
        loc.predict(s0);
        let mut lidar = LidarSim::new(3);
        let (mut truth, mut last_scan) = (s0, s0);
        let (mut e2, mut h2, mut n) = (0.0, 0.0, 0usize);
        let dt = 0.01;
        let mut step = 0usize;
        for (v, w, secs) in legs {
            for _ in 0..(secs / dt).round() as usize {
                truth = truth.compose(&Se2::new(v * dt, 0.0, w * dt));
                step += 1;
                if step % 10 == 0 {
                    loc.predict(truth);
                    let p = |s: Se2| Pose2 { x: s.x as f32, y: s.y as f32, yaw: s.th as f32 };
                    let r = moving_scan(&mut lidar, p(last_scan), p(truth), LIDAR_MOUNT_M as f64, &clear);
                    let est = loc.correct_moving(&LaserScan::from_driver(&r, ANGLE_STEP_DEG as f32), truth.between(&last_scan), vigil_mapping::scan::c1_ray_fraction);
                    last_scan = truth;
                    e2 += est.dist(&truth).powi(2);
                    h2 += vigil_mapping::geom::wrap(est.th - truth.th).powi(2);
                    n += 1;
                }
            }
        }
        ((e2 / n as f64).sqrt(), (h2 / n as f64).sqrt().to_degrees())
    };
    let (se, sh) = run(Reference::Surfaces(&surfaces));
    let (ge, gh) = run(Reference::Grid(&apt.map));
    eprintln!("driving: surfaces RMSE {se:.4} m, heading {sh:.3}°; 4 cm grid RMSE {ge:.4} m, heading {gh:.3}°");
    assert!(se < 0.005 && sh < 0.2, "surfaces: {se} m, {sh}°");
}
