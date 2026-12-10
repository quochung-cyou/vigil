//! vigil_silhouette: does the IR camera draw the bodies the website draws?
//!
//!   vigil_silhouette --recording ../fixtures/recordings/wing_night_apt-1.json.gz
//!       [--frames 40] [--width 320] [--height 180] [--min-iou 0.9]
//!
//! For evenly spaced frames with people, each person's
//! recorded body (or the still pose of their state, for recordings without
//! poses) is drawn twice through the recording's ceiling camera, alone in an
//! empty scene:
//! - by the IR renderer: a ray per pixel centre against the person's
//!   triangle meshes and BVHs (vigil-optics `people`, what every IR frame,
//!   label and dataset sample uses);
//! - by direct projection: every skinned triangle (vigil-body, the geometry
//!   the website's three.js skinning reproduces to within micrometres, see
//!   web/tools/bodyPoseCheck.test.mjs) projected through the fisheye model
//!   and filled.
//!
//! It reports the intersection over union of the two person masks per frame
//! and overall, and exits 1 if any is below `--min-iou`.
use std::path::PathBuf;
use vigil_contract::fixtures;
use vigil_optics::camera::Fisheye;
use vigil_optics::geometry::{Ray, V3};
use vigil_optics::scene::Scene;

struct Args {
    recording: PathBuf,
    frames: usize,
    width: u32,
    height: u32,
    min_iou: f64,
}

fn parse() -> Result<Args, String> {
    let mut a = Args {
        recording: PathBuf::new(),
        frames: 40,
        width: 320,
        height: 180,
        min_iou: 0.9,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut v = || it.next().ok_or(format!("{k} needs a value"));
        match k.as_str() {
            "--recording" => a.recording = PathBuf::from(v()?),
            "--frames" => a.frames = v()?.parse().map_err(|e| format!("--frames: {e}"))?,
            "--width" => a.width = v()?.parse().map_err(|e| format!("--width: {e}"))?,
            "--height" => a.height = v()?.parse().map_err(|e| format!("--height: {e}"))?,
            "--min-iou" => a.min_iou = v()?.parse().map_err(|e| format!("--min-iou: {e}"))?,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if a.recording.as_os_str().is_empty() {
        return Err("--recording is required".into());
    }
    Ok(a)
}

/// Person pixels the IR renderer sees (rays through pixel centres).
fn ray_mask(cam: &Fisheye, scene: &Scene) -> Vec<bool> {
    let (w, h) = (cam.width as usize, cam.height as usize);
    let mut m = vec![false; w * h];
    for v in 0..h {
        for u in 0..w {
            let d = cam.ray_dir(u as f64 + 0.5, v as f64 + 0.5);
            let ray = Ray { o: cam.position, d };
            m[v * w + u] = scene.intersect(&ray, 50.0).is_some();
        }
    }
    m
}

/// Pixels whose centre lies inside any projected triangle.
fn raster_mask(cam: &Fisheye, tris: &[[V3; 3]]) -> Vec<bool> {
    let (w, h) = (cam.width as usize, cam.height as usize);
    let mut m = vec![false; w * h];
    for t in tris {
        let p: Vec<(f64, f64)> = match t.iter().map(|&x| cam.project(x - cam.position)).collect::<Option<Vec<_>>>() {
            Some(p) => p,
            None => continue,
        };
        let (x0, x1) = (p.iter().map(|q| q.0).fold(f64::INFINITY, f64::min), p.iter().map(|q| q.0).fold(f64::NEG_INFINITY, f64::max));
        let (y0, y1) = (p.iter().map(|q| q.1).fold(f64::INFINITY, f64::min), p.iter().map(|q| q.1).fold(f64::NEG_INFINITY, f64::max));
        let area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1);
        if area.abs() < 1e-12 {
            continue;
        }
        let edge = |a: (f64, f64), b: (f64, f64), x: f64, y: f64| (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
        for v in (y0.floor().max(0.0) as usize)..=(y1.ceil().min(h as f64 - 1.0).max(0.0) as usize) {
            for u in (x0.floor().max(0.0) as usize)..=(x1.ceil().min(w as f64 - 1.0).max(0.0) as usize) {
                let (x, y) = (u as f64 + 0.5, v as f64 + 0.5);
                let (e0, e1, e2) = (edge(p[0], p[1], x, y), edge(p[1], p[2], x, y), edge(p[2], p[0], x, y));
                let inside = (e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0) || (e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0);
                if inside {
                    m[v * w + u] = true;
                }
            }
        }
    }
    m
}

fn run(a: &Args) -> Result<bool, Box<dyn std::error::Error>> {
    let rec = fixtures::read_recording(&a.recording)?;
    let spec = vigil_optics::ceiling_camera_spec(&rec.sensors)?;
    let cam = vigil_optics::ceiling_camera(spec, a.width, a.height);
    let lib = vigil_body::library();
    let with_people: Vec<usize> = (0..rec.frames.len()).filter(|&i| !rec.frames[i].people.is_empty()).collect();
    if with_people.is_empty() {
        return Err("no frame with a person".into());
    }
    let step = (with_people.len() as f64 / a.frames as f64).max(1.0);
    let mut ious = Vec::new();
    let recorded = rec.frames.iter().flat_map(|f| &f.people).any(|p| p.body.is_some());
    println!("{}: {} frames with people; bodies {}", a.recording.display(), with_people.len(), if recorded { "recorded" } else { "from the state (still poses)" });
    println!("{:>8} {:>10} {:>18} {:>8} {:>8} {:>6}", "t s", "person", "state", "ray px", "proj px", "IoU");
    let mut k = 0.0;
    while (k as usize) < with_people.len() {
        let f = &rec.frames[with_people[k as usize]];
        for p in &f.people {
            let body = vigil_body::body_of(p);
            let posed = vigil_body::evaluate(lib, vigil_body::rig::Lod::Lod0, p, &body)?;
            let mut tris = Vec::new();
            for (i, part) in posed.figure.asset.parts.iter().enumerate() {
                let s = posed.skin_part(i);
                let v = |j: u32| {
                    let q = s.positions[j as usize];
                    V3::new(q[0], q[1], q[2])
                };
                tris.extend(part.indices.chunks_exact(3).map(|t| [v(t[0]), v(t[1]), v(t[2])]));
            }
            let scene = Scene {
                objects: vec![vigil_optics::people::person(p)],
            };
            let (ra, rb) = (ray_mask(&cam, &scene), raster_mask(&cam, &tris));
            let inter = ra.iter().zip(&rb).filter(|(x, y)| **x && **y).count();
            let union = ra.iter().zip(&rb).filter(|(x, y)| **x || **y).count();
            let iou = if union == 0 { 1.0 } else { inter as f64 / union as f64 };
            let (na, nb) = (ra.iter().filter(|x| **x).count(), rb.iter().filter(|x| **x).count());
            println!("{:>8.1} {:>10} {:>18} {:>8} {:>8} {:>6.3}", f.t, p.id, format!("{:?}", p.truth_state), na, nb, iou);
            if union > 0 {
                ious.push(iou);
            }
        }
        k += step;
    }
    let min = ious.iter().copied().fold(f64::INFINITY, f64::min);
    let mean = ious.iter().sum::<f64>() / ious.len() as f64;
    println!("silhouettes: {} people-frames at {}×{}, IoU mean {:.4}, min {:.4} (required ≥ {})", ious.len(), a.width, a.height, mean, min, a.min_iou);
    Ok(min >= a.min_iou)
}

fn main() {
    let args = match parse() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("vigil_silhouette: {e}\nusage: vigil_silhouette --recording <file.json[.gz]> [--frames N] [--width W] [--height H] [--min-iou X]");
            std::process::exit(2);
        }
    };
    match run(&args) {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(e) => {
            eprintln!("vigil_silhouette: {e}");
            std::process::exit(1);
        }
    }
}
