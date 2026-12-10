//! The held (evaluation-only) morphological room step alone (vigil_mapping_lab::morphological:
//! R. Bormann et al., ICRA 2016 §III-A, with ipa_room_segmentation's
//! documented defaults) on a 2-D map image, in the image's own pixels: the
//! implementation check against ipa's compiled morphological segmentation
//! of the same image (tools/recon/structure/morph_check.py).
//!
//! Usage:
//!   vigil_recon_morph --map MAP.pgm --res M --labels OUT.pgm [--json OUT.json] [--free-min V]
//!                     [--area cells|contour] [--connectivity 8|4] [--method morphological|voronoi]
//!
//! `--method voronoi` runs the Voronoi segmentation instead (vigil_mapping_lab::voronoi, the
//! paper's §III-C at ipa's documented defaults; Amendment 9's correctness check against ipa's
//! compiled Voronoi), on the same pixels and binarisation.
//!
//! A pixel of grey level >= `--free-min` (default 250) is accessible and any
//! other inaccessible: ipa's evaluation binarises its test maps so (">= 250
//! free, else 0"). One grid cell per pixel of `--res` metres; the grid's rows
//! are the image's, from the top. `MorphologicalConfig::IPA_DEFAULTS` (ipa's own limits, the
//! check's config, not the product's default); `--area` and `--connectivity` set the
//! readings of its [D] 4 and [D] 2 (morphological.rs) for the check's re-run of those readings,
//! reported beside its verdict. `--labels`: 16-bit PGM (most significant byte
//! first), room k is k + 1, no room 0. `--json`: the input's sha256, each
//! room's erosion step and cells, and the run time.

use serde_json::json;
use sha2::{Digest, Sha256};
use std::process::ExitCode;
use std::time::Instant;
use vigil_mapping_lab::cli::{arg, need};
use vigil_mapping_lab::morphological::{segment, MorphologicalConfig, RegionArea};

/// Width, height and samples of an 8-bit binary PGM ("P5", maxval < 256).
fn parse_pgm(bytes: &[u8]) -> Result<(usize, usize, &[u8]), String> {
    // The header: four fields, each ended by one whitespace byte; '#' starts a comment to the line's end.
    let mut fields: Vec<String> = Vec::new();
    let mut at = 0usize;
    while fields.len() < 4 {
        let c = *bytes.get(at).ok_or("the PGM header is cut short")?;
        at += 1;
        if c == b'#' {
            while at < bytes.len() && bytes[at] != b'\n' {
                at += 1;
            }
        } else if c.is_ascii_whitespace() {
            continue;
        } else {
            let mut f = String::from(c as char);
            while at < bytes.len() && !bytes[at].is_ascii_whitespace() {
                f.push(bytes[at] as char);
                at += 1;
            }
            at += 1; // the whitespace byte that ends the field
            fields.push(f);
        }
    }
    let int = |s: &str| s.parse::<usize>().map_err(|e| format!("PGM header field {s:?}: {e}"));
    let (w, h, maxval) = (int(&fields[1])?, int(&fields[2])?, int(&fields[3])?);
    if fields[0] != "P5" || maxval == 0 || maxval > 255 || w == 0 || h == 0 {
        return Err(format!("not an 8-bit binary PGM: {} {w} x {h}, maxval {maxval}", fields[0]));
    }
    let raster = bytes.get(at..at + w * h).ok_or("the PGM raster is cut short")?;
    Ok((w, h, raster))
}

fn labels_pgm(w: usize, h: usize, labels: &[Option<usize>]) -> Result<Vec<u8>, String> {
    let mut out = format!("P5\n{w} {h}\n65535\n").into_bytes();
    out.reserve(2 * w * h);
    for l in labels {
        let v = match l {
            Some(k) => u16::try_from(k + 1).map_err(|_| "more than 65534 rooms")?,
            None => 0,
        };
        out.extend_from_slice(&v.to_be_bytes());
    }
    Ok(out)
}

fn run(args: &[String]) -> Result<(), String> {
    let (map_path, labels_path) = (need(args, "--map")?, need(args, "--labels")?);
    let res: f64 = need(args, "--res")?.parse().map_err(|e| format!("--res: {e}"))?;
    let free_min: u8 = arg(args, "--free-min").map_or(Ok(250), |s| s.parse().map_err(|e| format!("--free-min: {e}")))?;
    let bytes = std::fs::read(map_path).map_err(|e| format!("{map_path}: {e}"))?;
    let (w, h, grey) = parse_pgm(&bytes)?;
    let accessible: Vec<bool> = grey.iter().map(|&g| g >= free_min).collect();
    let mut cfg = MorphologicalConfig::IPA_DEFAULTS;
    match arg(args, "--area") {
        None | Some("cells") => {}
        Some("contour") => cfg.area = RegionArea::Contour,
        Some(o) => return Err(format!("--area {o:?}: cells or contour")),
    }
    match arg(args, "--connectivity") {
        None | Some("8") => {}
        Some("4") => cfg.eight_connected = false,
        Some(o) => return Err(format!("--connectivity {o:?}: 8 or 4")),
    }
    let t0 = Instant::now();
    let voronoi = match arg(args, "--method") {
        None | Some("morphological") => false,
        Some("voronoi") => true,
        Some(o) => return Err(format!("--method {o:?}: morphological or voronoi")),
    };
    let (s, trace) = if voronoi {
        vigil_mapping_lab::voronoi::segment_traced(&accessible, w, h, res, &vigil_mapping_lab::voronoi::VoronoiConfig::IPA_DEFAULTS)
    } else {
        (segment(&accessible, w, h, res * res, &cfg), Vec::new())
    };
    let run_s = t0.elapsed().as_secs_f64();
    std::fs::write(labels_path, labels_pgm(w, h, &s.labels)?).map_err(|e| format!("{labels_path}: {e}"))?;
    if let Some(json_path) = arg(args, "--json") {
        let rooms: Vec<_> = s
            .rooms
            .iter()
            .map(|r| json!({"step": r.step, "seedCells": r.seed_cells, "cells": r.cells, "first": [r.first.0, r.first.1]}))
            .collect();
        let report = json!({
            "format": "vigil-recon-morph/1",
            "map": map_path, "sha256": format!("{:x}", Sha256::digest(&bytes)),
            "width": w, "height": h, "resM": res, "freeMin": free_min,
            "accessible": accessible.iter().filter(|a| **a).count(),
            "method": if voronoi { "voronoi" } else { "morphological" },
            "config": if voronoi { format!("{:?}", vigil_mapping_lab::voronoi::VoronoiConfig::IPA_DEFAULTS) } else { format!("{cfg:?}") },
            "steps": s.steps, "rooms": rooms, "trace": trace, "runS": run_s,
        });
        let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        std::fs::write(json_path, text).map_err(|e| format!("{json_path}: {e}"))?;
    }
    let what = if voronoi { "critical lines" } else { "erosion steps" };
    println!("{map_path}: {} rooms, {} {what}, {run_s:.2} s", s.rooms.len(), s.steps);
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vigil_recon_morph: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pgm_header_comments_and_errors() {
        let mut buf = b"P5\n# a comment\n3 2\n255\n".to_vec();
        buf.extend_from_slice(&[0, 255, 7, 8, 9, 250]);
        let (w, h, g) = parse_pgm(&buf).unwrap();
        assert_eq!((w, h, g), (3, 2, &[0u8, 255, 7, 8, 9, 250][..]));
        assert!(parse_pgm(b"P2\n1 1\n255\n\0").is_err());
        assert!(parse_pgm(b"P5\n2 2\n255\n\0").is_err());
        assert!(parse_pgm(b"P5\n1 1\n65535\n\0\0").is_err());
        assert!(parse_pgm(b"P5\n1").is_err());
        let p = labels_pgm(3, 1, &[None, Some(0), Some(257)]).unwrap();
        assert_eq!(&p[p.len() - 6..], &[0, 0, 0, 1, 1, 2]);
    }

    #[test]
    fn a_map_image_segments_in_its_own_pixels() {
        // Two 8.3 m × 6 m rooms behind a 0.2 m wall with a 0.8 m door, at 0.1 m
        // per pixel (morphological.rs's own two-room case), drawn as an image.
        let (w, h) = (170usize, 64usize);
        let mut g = vec![0u8; w * h];
        for v in 1..61 {
            for u in 1..169 {
                let wall = (84..86).contains(&u) && !(26..34).contains(&v);
                if !wall {
                    g[v * w + u] = 255;
                }
            }
        }
        g[2 * w + 2] = 249; // below ipa's free level: inaccessible
        let accessible: Vec<bool> = g.iter().map(|&v| v >= 250).collect();
        let s = segment(&accessible, w, h, 0.01, &MorphologicalConfig::IPA_DEFAULTS);
        assert_eq!(s.rooms.len(), 2);
        assert_eq!(s.labels[2 * w + 2], None);
        assert_ne!(s.labels[30 * w + 40], s.labels[30 * w + 130]);
    }
}
