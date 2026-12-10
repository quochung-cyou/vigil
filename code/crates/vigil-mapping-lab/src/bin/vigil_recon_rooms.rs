//! The product's room segmentation on a 2-D map image (the recon evaluation's
//! S1 rooms, docs/results/recon_eval_preregistration.md §4 S1).
//!
//! Usage:
//!   vigil_recon_rooms --map MAP.pgm --res M --labels OUT.pgm --json OUT.json [--occupied-max V] [--free-min V] [--max-wall-m M]
//!                     [--origin U,V]
//!
//! `--max-wall-m` overrides that one setting of `StructureConfig::default()` for an ungated,
//! tuned diagnostic; the JSON says `"tuned": true` then. `--origin U,V` puts the map origin at
//! the centre of pixel (U, V) (image column and row from the top-left), which must be Free under
//! the grey-level mapping, else the bin exits with an error: Amendment 9's rule, the origin
//! alone moved, the map unchanged. Without it, S1's rule below. The JSON's `mapping.startPixel`
//! and `mapping.originFromFlag` record it.
//!
//! The image becomes the product's `Occupancy` by the pre-registered mapping:
//! at the image's own resolution, one cell per pixel; a pixel of grey level
//! `>= free-min` is Free, `<= occupied-max` Occupied, any other Unknown; the
//! keyframe points are the occupied pixel centres (one keyframe, at the map
//! origin); the map origin is the centre of the free pixel nearest the image
//! centre. The image's rows run down, the map's y up (a turn of the view, not a
//! mirror). Then `structure::extract` with `StructureConfig::default()`.
//!
//! `--labels`: 16-bit PGM in the image's own pixels, `Structure::labels`
//! (the segmentation before the rectangles) read at each pixel's centre
//! through the plan frame: room k is k + 1, no room 0. `--json`: the input's
//! sha256 and mapping counts, the plan rotation, each published room
//! rectangle with its corners in image pixel coordinates (x right, y down,
//! pixel (u, v) spanning [u, u + 1) × [v, v + 1)), the counts of walls, doors
//! and furniture, each door (`doorList`: its centre in image pixel
//! coordinates, width, closed or open, the rooms it connects, its wall line),
//! the extraction's notes and its run time.

use serde_json::json;
use sha2::{Digest, Sha256};
use std::process::ExitCode;
use std::time::Instant;
use vigil_mapping::occupancy::{Cell, Occupancy, L_HIT};
use vigil_mapping::structure::{extract, StructureConfig};
use vigil_mapping::Se2;

/// An 8-bit binary PGM (P5, maxval <= 255): (width, height, row-major samples from the top row).
fn read_pgm8(buf: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    let mut i = 0usize;
    let mut token = || -> Result<String, String> {
        loop {
            match buf.get(i) {
                Some(b'#') => {
                    while i < buf.len() && buf[i] != b'\n' && buf[i] != b'\r' {
                        i += 1
                    }
                }
                Some(c) if c.is_ascii_whitespace() => i += 1,
                Some(_) => break,
                None => return Err("PGM header ends early".into()),
            }
        }
        let s = i;
        while i < buf.len() && !buf[i].is_ascii_whitespace() && buf[i] != b'#' {
            i += 1;
        }
        Ok(String::from_utf8_lossy(&buf[s..i]).into_owned())
    };
    let magic = token()?;
    let num = |t: String| t.parse::<usize>().map_err(|e| format!("PGM header {t:?}: {e}"));
    let (w, h, maxval) = (num(token()?)?, num(token()?)?, num(token()?)?);
    if magic != "P5" || maxval == 0 || maxval > 255 || w == 0 || h == 0 {
        return Err(format!("not an 8-bit binary PGM ({magic} {w}x{h} maxval {maxval})"));
    }
    let start = i + 1; // one whitespace character after maxval
    let data = buf.get(start..start + w * h).ok_or("PGM raster too short")?;
    Ok((w, h, data.to_vec()))
}

/// A 16-bit binary PGM, most significant byte first.
fn pgm16(w: usize, h: usize, v: &[u16]) -> Vec<u8> {
    let mut out = format!("P5\n{w} {h}\n65535\n").into_bytes();
    for s in v {
        out.extend_from_slice(&s.to_be_bytes());
    }
    out
}

/// The product's view of one map image.
struct Mapped {
    occ: Occupancy,
    /// Occupied pixel centres, map frame.
    points: Vec<[f64; 2]>,
    /// The start pixel (u, v), image coordinates.
    start: (usize, usize),
    counts: [usize; 3],
}

/// The pixel (u, v) in occupancy cell coordinates: x = u, y = h − 1 − v. The map origin is the
/// centre of `origin` when given (`--origin U,V`: Amendment 9's rule, chosen outside), which must
/// be Free; otherwise S1's rule, the free pixel nearest the image centre.
fn map_image(w: usize, h: usize, grey: &[u8], res: f64, free_min: u8, occupied_max: u8, origin: Option<(usize, usize)>) -> Result<Mapped, String> {
    let state = |g: u8| {
        if g >= free_min {
            Cell::Free
        } else if g <= occupied_max {
            Cell::Occupied
        } else {
            Cell::Unknown
        }
    };
    let (u0, v0) = match origin {
        Some((u, v)) => {
            if u >= w || v >= h {
                return Err(format!("--origin {u},{v} lies outside the {w}x{h} image"));
            }
            if state(grey[v * w + u]) != Cell::Free {
                return Err(format!("--origin {u},{v}: the pixel is not Free (grey {})", grey[v * w + u]));
            }
            (u, v)
        }
        None => {
            // The free pixel nearest the image centre (ties: the first in row order).
            let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
            let mut best: Option<(f64, usize, usize)> = None;
            for v in 0..h {
                for u in 0..w {
                    if state(grey[v * w + u]) != Cell::Free {
                        continue;
                    }
                    let d = (u as f64 + 0.5 - cx).powi(2) + (v as f64 + 0.5 - cy).powi(2);
                    if best.is_none_or(|b| d < b.0) {
                        best = Some((d, u, v));
                    }
                }
            }
            let (_, u, v) = best.ok_or("no free pixel in the map")?;
            (u, v)
        }
    };
    let origin = [-(u0 as f64 + 0.5) * res, -((h - 1 - v0) as f64 + 0.5) * res];
    // One cell per pixel exactly (Occupancy::new rounds (max - min) / res up, which a
    // floating-point remainder can turn into one row more).
    let mut occ = Occupancy { origin, res, w, h, logodds: vec![0.0; w * h], first_seen_s: vec![f32::NAN; w * h] };
    let mut points = Vec::new();
    let mut counts = [0usize; 3];
    for y in 0..h {
        for x in 0..w {
            let s = state(grey[(h - 1 - y) * w + x]);
            let i = y * w + x;
            match s {
                Cell::Unknown => counts[0] += 1,
                Cell::Free => {
                    counts[1] += 1;
                    occ.first_seen_s[i] = 0.0;
                    occ.logodds[i] = -2.0 * L_HIT;
                }
                Cell::Occupied => {
                    counts[2] += 1;
                    occ.first_seen_s[i] = 0.0;
                    occ.logodds[i] = 2.0 * L_HIT;
                    points.push(occ.centre_of((x, y)));
                }
            }
        }
    }
    Ok(Mapped { occ, points, start: (u0, v0), counts })
}

fn arg<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(|s| s.as_str())
}

fn run(args: &[String]) -> Result<(), String> {
    let need = |n: &str| arg(args, n).ok_or(format!("{n} is required (see the file's usage)"));
    let (map_path, labels_path, json_path) = (need("--map")?, need("--labels")?, need("--json")?);
    let res: f64 = need("--res")?.parse().map_err(|e| format!("--res: {e}"))?;
    let byte = |n: &str, d: u8| arg(args, n).map_or(Ok(d), |s| s.parse::<u8>().map_err(|e| format!("{n}: {e}")));
    let free_min = byte("--free-min", 250)?;
    let occupied_max = byte("--occupied-max", 0)?;
    if occupied_max >= free_min {
        return Err("--occupied-max must lie below --free-min".into());
    }
    let buf = std::fs::read(map_path).map_err(|e| format!("{map_path}: {e}"))?;
    let (w, h, grey) = read_pgm8(&buf)?;
    let origin = match arg(args, "--origin") {
        Some(s) => {
            let bad = || format!("--origin {s:?}: give U,V (image column, row from the top-left)");
            let (a, b) = s.split_once(',').ok_or_else(bad)?;
            Some((a.trim().parse::<usize>().map_err(|_| bad())?, b.trim().parse::<usize>().map_err(|_| bad())?))
        }
        None => None,
    };
    let m = map_image(w, h, &grey, res, free_min, occupied_max, origin)?;
    // StructureConfig::default() unless a diagnostic overrides one setting (--max-wall-m: an
    // ungated, tuned run; the JSON records the configuration used).
    let mut cfg = StructureConfig::default();
    if let Some(v) = arg(args, "--max-wall-m") {
        cfg.max_wall_m = v.parse().map_err(|e| format!("--max-wall-m: {e}"))?;
    }
    let tuned = format!("{cfg:?}") != format!("{:?}", StructureConfig::default());
    let t0 = Instant::now();
    let kfs = [(Se2::IDENTITY, m.points.as_slice())];
    let s = extract(&m.occ, &kfs, &cfg);
    let extract_s = t0.elapsed().as_secs_f64();
    // Labels at each image pixel's centre, through the plan frame.
    let mut out = vec![0u16; w * h];
    for v in 0..h {
        for u in 0..w {
            let p = m.occ.centre_of((u, h - 1 - v));
            let q = s.frame.to_plan(p);
            if let Some((x, y)) = s.raster.cell_of(q) {
                if let Some(k) = s.labels[y * s.raster.w + x] {
                    out[v * w + u] = u16::try_from(k + 1).map_err(|_| "more than 65534 rooms")?;
                }
            }
        }
    }
    std::fs::write(labels_path, pgm16(w, h, &out)).map_err(|e| format!("{labels_path}: {e}"))?;
    let to_image = |p: [f64; 2]| {
        let q = s.frame.to_map(p);
        [(q[0] - m.occ.origin[0]) / res, h as f64 - (q[1] - m.occ.origin[1]) / res]
    };
    let rooms: Vec<_> = s
        .rooms
        .iter()
        .map(|r| {
            let [x0, y0, x1, y1] = r.rect;
            json!({
                "index": r.index, "rectPlan": r.rect, "cells": r.cells, "freeM2": r.free_m2, "sidePoints": r.side_points,
                "cornersImage": [to_image([x0, y0]), to_image([x1, y0]), to_image([x1, y1]), to_image([x0, y1])],
            })
        })
        .collect();
    let door_list: Vec<_> = s
        .doors
        .iter()
        .map(|d| json!({ "centreImage": to_image(d.centre), "widthM": d.width_m, "closed": d.closed, "rooms": d.rooms, "wall": d.wall }))
        .collect();
    let report = json!({
        "format": "vigil-recon-rooms/1",
        "map": map_path,
        "sha256": format!("{:x}", Sha256::digest(&buf)),
        "width": w, "height": h, "resM": res,
        "mapping": {
            "freeMin": free_min, "occupiedMax": occupied_max,
            "unknown": m.counts[0], "free": m.counts[1], "occupied": m.counts[2],
            "startPixel": [m.start.0, m.start.1], "originFromFlag": origin.is_some(), "keyframePoints": m.points.len(),
        },
        "config": format!("{cfg:?}"), "tuned": tuned,
        "planRotationRad": s.frame.rot, "planRotationDeg": s.frame.rot.to_degrees(),
        "rooms": rooms,
        "walls": s.walls.len(), "doors": s.doors.len(), "items": s.items.len(),
        "doorList": door_list,
        "notes": s.notes,
        "extractS": extract_s,
    });
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    std::fs::write(json_path, text).map_err(|e| format!("{json_path}: {e}"))?;
    println!("{map_path}: {} rooms, plan {:.3}°, {:.2} s", s.rooms.len(), s.frame.rot.to_degrees(), extract_s);
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vigil_recon_rooms: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two 1.6 m square rooms side by side behind one-pixel (5 cm) walls, joined by a 0.8 m door.
    fn two_rooms() -> (usize, usize, Vec<u8>) {
        let (w, h) = (70usize, 36usize);
        let mut g = vec![0u8; w * h];
        for v in 2..34 {
            for u in 2..68 {
                g[v * w + u] = 255;
            }
        }
        // The dividing wall at u = 35, with rows 14..30 left open: a 16 px = 0.8 m door.
        for v in 2..34 {
            if !(14..30).contains(&v) {
                g[v * w + 35] = 0;
            }
        }
        // An unknown patch (grey) that is neither free nor occupied.
        g[3 * w + 3] = 128;
        (w, h, g)
    }

    #[test]
    fn pgm_round_trip_and_bad_headers() {
        let (w, h, g) = two_rooms();
        let mut buf = format!("P5\n# comment\n{w} {h}\n255\n").into_bytes();
        buf.extend_from_slice(&g);
        let (w2, h2, g2) = read_pgm8(&buf).unwrap();
        assert_eq!((w2, h2), (w, h));
        assert_eq!(g2, g);
        assert!(read_pgm8(b"P2\n1 1\n255\n\0").is_err());
        assert!(read_pgm8(b"P5\n2 2\n255\n\0").is_err());
        assert!(read_pgm8(b"P5\n1 1\n65535\n\0\0").is_err());
        let p = pgm16(2, 1, &[1, 258]);
        assert_eq!(&p[p.len() - 4..], &[0, 1, 1, 2]);
    }

    #[test]
    fn the_mapping_is_the_preregistered_one() {
        let (w, h, g) = two_rooms();
        let m = map_image(w, h, &g, 0.05, 250, 0, None).unwrap();
        // States: grey 128 unknown, 0 occupied, 255 free; one keyframe point per occupied pixel.
        assert_eq!(m.counts[0], 1);
        assert_eq!(m.counts[2], g.iter().filter(|&&v| v == 0).count());
        assert_eq!(m.points.len(), m.counts[2]);
        // The image centre (35.0, 18.0) is a corner of four free pixels at the same distance:
        // the first in row order is the start, and the map origin is its centre.
        assert_eq!(m.start, (34, 17));
        let c = m.occ.cell_of([0.0, 0.0]).unwrap();
        assert_eq!(c, (34, h - 1 - 17));
        assert!((m.occ.centre_of(c)[0]).abs() < 1e-12 && (m.occ.centre_of(c)[1]).abs() < 1e-12);
        assert_eq!(m.occ.state(c), Cell::Free);
        // Image row 0 is the map's top row: the unknown pixel (3, 3) is cell (3, h - 4).
        assert_eq!(m.occ.state((3, h - 4)), Cell::Unknown);
        assert_eq!(m.occ.state((35, h - 1 - 5)), Cell::Occupied);
        // The test maps' own sizes keep one cell per pixel (lab_ipa: 864 x 768 at 5 cm).
        let (w, h) = (864usize, 768usize);
        let mut g = vec![0u8; w * h];
        g[400 * w + 400] = 255;
        let m = map_image(w, h, &g, 0.05, 250, 0, None).unwrap();
        assert_eq!((m.occ.w, m.occ.h, m.occ.logodds.len()), (w, h, w * h));
        assert_eq!(m.occ.cell_of([0.0, 0.0]), Some((400, h - 1 - 400)));
    }

    #[test]
    fn two_rooms_behind_a_door_get_two_labels() {
        let (w, h, g) = two_rooms();
        let m = map_image(w, h, &g, 0.05, 250, 0, None).unwrap();
        let s = extract(&m.occ, &[(Se2::IDENTITY, m.points.as_slice())], &StructureConfig::default());
        let at = |u: usize, v: usize| {
            let q = s.frame.to_plan(m.occ.centre_of((u, h - 1 - v)));
            s.raster.cell_of(q).and_then(|(x, y)| s.labels[y * s.raster.w + x])
        };
        let (left, right) = (at(15, 18), at(55, 18));
        assert!(left.is_some() && right.is_some(), "{:?}", s.notes);
        assert_ne!(left, right, "{:?}", s.notes);
        assert_eq!(at(0, 0), None);
    }

    /// `--origin U,V` moves only the origin: the same map, the origin at that pixel's centre, as
    /// S1's rule puts its own pick there; a pixel that is not Free (or outside) is refused.
    #[test]
    fn the_origin_flag_moves_only_the_origin() {
        let (w, h, g) = two_rooms();
        let s1 = map_image(w, h, &g, 0.05, 250, 0, None).unwrap();
        let same = map_image(w, h, &g, 0.05, 250, 0, Some(s1.start)).unwrap();
        assert_eq!(same.start, s1.start);
        assert_eq!(same.occ.origin, s1.occ.origin);
        let m = map_image(w, h, &g, 0.05, 250, 0, Some((15, 18))).unwrap();
        assert_eq!(m.start, (15, 18));
        let c = m.occ.cell_of([0.0, 0.0]).unwrap();
        assert_eq!(c, (15, h - 1 - 18));
        assert!(m.occ.centre_of(c)[0].abs() < 1e-12 && m.occ.centre_of(c)[1].abs() < 1e-12);
        // The map itself is unchanged: every state and every keyframe point, up to the shift.
        assert_eq!((m.counts, m.points.len()), (s1.counts, s1.points.len()));
        assert_eq!(m.occ.logodds, s1.occ.logodds);
        let shift = [m.occ.origin[0] - s1.occ.origin[0], m.occ.origin[1] - s1.occ.origin[1]];
        assert!(m.points.iter().zip(&s1.points).all(|(a, b)| (a[0] - b[0] - shift[0]).abs() < 1e-9 && (a[1] - b[1] - shift[1]).abs() < 1e-9));
        assert!(map_image(w, h, &g, 0.05, 250, 0, Some((35, 5))).err().expect("refused").contains("not Free"));
        assert!(map_image(w, h, &g, 0.05, 250, 0, Some((3, 3))).err().expect("refused").contains("not Free"));
        assert!(map_image(w, h, &g, 0.05, 250, 0, Some((w, 0))).err().expect("refused").contains("outside"));
    }
}
