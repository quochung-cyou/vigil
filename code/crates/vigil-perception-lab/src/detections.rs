//! A visit's detections, cached: each frame's network outputs decoded and
//! placed (`vigil_perception::Perceiver::detections`), once per placement
//! the cache holds, so that any configuration with the same decoding and one
//! of those placements runs its tracking, identity rules and state filter
//! (`Perceiver::perceive_detections`) without the network. A development
//! tool (N-44 and N-50's identity rules, `vigil_perception_eval
//! --n44-dev-detect`, `--n44-dev-replay`); nothing registered is scored from
//! it.
//!
//! One file per visit: a header line (JSON: `Header`), then the frames, each
//! as `encode_frame` writes it. Every number is stored as its little-endian
//! bytes, so a cached frame is the frame the perceiver made, bit for bit.

use vigil_contract::PerceivedPosture;
use vigil_perception::decode::{Decoded, PersonDetection, Region};
use vigil_perception::{FrameDetections, PlacedBy};

/// The file's first bytes, before the header line.
pub const MAGIC: &[u8] = b"VIGIL-DETECTIONS 1\n";

/// What a visit's file was made from, checked when it is read.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Header {
    /// The set (E-F, E-G, ...) and its condition, as its pin names them.
    pub set: String,
    pub condition: String,
    /// The visit's id and its index in the set.
    pub visit: String,
    pub index: usize,
    pub frames: usize,
    /// sha256 of the visit's frames (its slice of the cache's frames.u8).
    pub frames_sha256: String,
    /// sha256 of the whole cache's frames.u8 (the set's pin).
    pub cache_sha256: String,
    /// sha256 of the model the detections came from.
    pub model_sha256: String,
    /// The placements, in the order each frame stores them (`placement_name`).
    pub placements: Vec<String>,
    /// The frames the network ran on, as half-open ranges; None: every
    /// frame. A frame outside them holds no person and the walker, robot and
    /// walker regions of the last frame the network ran on before it (a
    /// long stay's empty room, `--n44-dev-skip`).
    #[serde(default)]
    pub inferred: Option<Vec<[usize; 2]>>,
    /// The decoding every placement shares (`decode_name`); None: the
    /// shipped `DecodeConfig::default()` (and absent from the header line,
    /// so a file made before the field reads as the default's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decode: Option<String>,
}

/// A decoding's name in a header: None for the shipped default, `exclusive
/// keypoints` for the default with exclusive keypoint peaks (N-49's
/// candidate K); any other decoding has no name (a cache does not hold it).
pub fn decode_name(d: &vigil_perception::decode::DecodeConfig) -> Result<Option<String>, String> {
    let default = vigil_perception::decode::DecodeConfig::default();
    if *d == default {
        Ok(None)
    } else if *d == (vigil_perception::decode::DecodeConfig { exclusive_keypoints: true, ..default }) {
        Ok(Some("exclusive keypoints".into()))
    } else {
        Err(format!("decoding {d:?}: no detections cache holds it"))
    }
}

/// One cached frame: the decoded outputs, and per placement of the header
/// each person's position and how it was taken.
#[derive(Clone, Debug, PartialEq)]
pub struct CachedFrame {
    pub decoded: Decoded,
    pub placed: Vec<(Vec<Option<[f32; 2]>>, Vec<PlacedBy>)>,
}

impl CachedFrame {
    /// The detections a perceiver with placement `v` (the header's index) makes.
    pub fn detections(&self, v: usize) -> Option<FrameDetections> {
        let (positions, placed) = self.placed.get(v)?.clone();
        Some(FrameDetections { decoded: self.decoded.clone(), positions, placed })
    }
}

/// A placement's name in a header: `TorsoPlane`, `Joints`, or `Upright` with
/// its stature's f32 bits (exact).
pub fn placement_name(p: vigil_perception::Placement) -> String {
    match p {
        vigil_perception::Placement::Joints => "Joints".into(),
        vigil_perception::Placement::TorsoPlane => "TorsoPlane".into(),
        vigil_perception::Placement::Upright { stature_m } => format!("Upright {:08x}", stature_m.to_bits()),
    }
}

struct W<'a>(&'a mut Vec<u8>);

impl W<'_> {
    fn u8(&mut self, x: u8) {
        self.0.push(x);
    }
    fn u16(&mut self, x: u16) {
        self.0.extend_from_slice(&x.to_le_bytes());
    }
    fn f32(&mut self, x: f32) {
        self.0.extend_from_slice(&x.to_le_bytes());
    }
    fn count(&mut self, n: usize, what: &str) -> Result<(), String> {
        let n = u16::try_from(n).map_err(|_| format!("{n} {what}: more than a frame record holds"))?;
        self.u16(n);
        Ok(())
    }
    fn region(&mut self, r: &Region) -> Result<(), String> {
        self.count(r.cells.len(), "cells")?;
        for &c in &r.cells {
            self.u16(u16::try_from(c).map_err(|_| format!("cell {c}: beyond the grid"))?);
        }
        r.bbox_px.iter().for_each(|x| self.f32(*x));
        r.centroid_px.iter().for_each(|x| self.f32(*x));
        Ok(())
    }
    fn opt_region(&mut self, r: &Option<Region>) -> Result<(), String> {
        match r {
            None => self.u8(0),
            Some(r) => {
                self.u8(1);
                self.region(r)?;
            }
        }
        Ok(())
    }
}

struct R<'a> {
    b: &'a [u8],
    at: usize,
}

impl R<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let s = self.b.get(self.at..self.at + n).ok_or_else(|| format!("a frame record ends early, at byte {}", self.at))?;
        self.at += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        let s = self.take(2)?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }
    fn f32(&mut self) -> Result<f32, String> {
        let s = self.take(4)?;
        Ok(f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn region(&mut self) -> Result<Region, String> {
        let n = self.u16()? as usize;
        let cells = (0..n).map(|_| self.u16().map(usize::from)).collect::<Result<_, _>>()?;
        let mut bbox_px = [0f32; 4];
        for x in &mut bbox_px {
            *x = self.f32()?;
        }
        let centroid_px = [self.f32()?, self.f32()?];
        Ok(Region { cells, bbox_px, centroid_px })
    }
    fn opt_region(&mut self) -> Result<Option<Region>, String> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.region()?)),
            o => Err(format!("an optional region flagged {o}")),
        }
    }
}

fn placed_tag(p: PlacedBy) -> [u8; 2] {
    match p {
        PlacedBy::Joints => [0, 0],
        PlacedBy::TorsoPlane => [1, 0],
        PlacedBy::Joint(k) => [2, k as u8],
        PlacedBy::Depth => [3, 0],
    }
}

fn placed_of(t: [u8; 2]) -> Result<PlacedBy, String> {
    Ok(match t[0] {
        0 => PlacedBy::Joints,
        1 => PlacedBy::TorsoPlane,
        2 => PlacedBy::Joint(t[1] as usize),
        3 => PlacedBy::Depth,
        o => return Err(format!("a placement tagged {o}")),
    })
}

/// One frame's record, appended to `out`. `placed` holds one entry per
/// placement, each with a position for every person of `decoded`.
pub fn encode_frame(out: &mut Vec<u8>, f: &CachedFrame) -> Result<(), String> {
    let mut w = W(out);
    let d = &f.decoded;
    w.count(d.people.len(), "people")?;
    for p in &d.people {
        w.region(&p.region)?;
        w.u8(p.posture.index() as u8);
        w.f32(p.posture_confidence);
        w.count(p.keypoints.len(), "keypoints")?;
        for k in &p.keypoints {
            k.iter().for_each(|x| w.f32(*x));
        }
    }
    w.opt_region(&d.walker)?;
    w.count(d.walkers.len(), "walker regions")?;
    for r in &d.walkers {
        w.region(r)?;
    }
    w.opt_region(&d.robot)?;
    w.count(f.placed.len(), "placements")?;
    for (positions, by) in &f.placed {
        if positions.len() != d.people.len() || by.len() != d.people.len() {
            return Err(format!("{} people, {} positions and {} placements", d.people.len(), positions.len(), by.len()));
        }
        for (p, b) in positions.iter().zip(by) {
            match p {
                None => w.u8(0),
                Some(q) => {
                    w.u8(1);
                    w.f32(q[0]);
                    w.f32(q[1]);
                }
            }
            let t = placed_tag(*b);
            w.u8(t[0]);
            w.u8(t[1]);
        }
    }
    Ok(())
}

/// Every frame record of `body`, in order (`encode_frame`'s inverse).
pub fn decode_frames(body: &[u8]) -> Result<Vec<CachedFrame>, String> {
    let mut r = R { b: body, at: 0 };
    let mut frames = Vec::new();
    while r.at < body.len() {
        let n = r.u16()? as usize;
        let mut people = Vec::with_capacity(n);
        for _ in 0..n {
            let region = r.region()?;
            let posture = *PerceivedPosture::ALL.get(r.u8()? as usize).ok_or("a posture beyond the classes")?;
            let posture_confidence = r.f32()?;
            let k = r.u16()? as usize;
            let keypoints = (0..k).map(|_| Ok([r.f32()?, r.f32()?, r.f32()?])).collect::<Result<_, String>>()?;
            people.push(PersonDetection { region, posture, posture_confidence, keypoints });
        }
        let walker = r.opt_region()?;
        let nw = r.u16()? as usize;
        let walkers = (0..nw).map(|_| r.region()).collect::<Result<_, _>>()?;
        let robot = r.opt_region()?;
        let nv = r.u16()? as usize;
        let mut placed = Vec::with_capacity(nv);
        for _ in 0..nv {
            let (mut positions, mut by) = (Vec::with_capacity(n), Vec::with_capacity(n));
            for _ in 0..n {
                positions.push(match r.u8()? {
                    0 => None,
                    1 => Some([r.f32()?, r.f32()?]),
                    o => return Err(format!("a position flagged {o}")),
                });
                by.push(placed_of([r.u8()?, r.u8()?])?);
            }
            placed.push((positions, by));
        }
        frames.push(CachedFrame { decoded: Decoded { people, walker, walkers, robot }, placed });
    }
    Ok(frames)
}

/// A visit's walker fits beside its detections file: per frame, each joined
/// walker region's cells and its full-search fit (`Perceiver::walker_regions`,
/// `walker_full_fit`), for `Perceiver::prime_walker_fits`. The header names
/// the detections file's sha256, so the fits go with that file only.
pub const FITS_MAGIC: &[u8] = b"VIGIL-WALKER-FITS 1\n";

pub type FrameFits = Vec<(Vec<usize>, Option<vigil_perception::walker::WalkerFit>)>;

/// The fits file of a detections file whose bytes have sha256 `det_sha256`.
pub fn fits_bytes(det_sha256: &str, frames: &[FrameFits]) -> Result<Vec<u8>, String> {
    let mut out = FITS_MAGIC.to_vec();
    out.extend_from_slice(serde_json::json!({ "detections": det_sha256, "frames": frames.len() }).to_string().as_bytes());
    out.push(b'\n');
    let mut w = W(&mut out);
    for f in frames {
        w.count(f.len(), "walker regions")?;
        for (cells, fit) in f {
            w.count(cells.len(), "cells")?;
            for &c in cells {
                w.u16(u16::try_from(c).map_err(|_| format!("cell {c}: beyond the grid"))?);
            }
            match fit {
                None => w.u8(0),
                Some(x) => {
                    w.u8(1);
                    [x.centre[0], x.centre[1], x.yaw, x.score, x.spread_m].iter().for_each(|v| w.f32(*v));
                }
            }
        }
    }
    Ok(out)
}

/// A fits file read back, refused unless it is the fits of the detections
/// file with sha256 `det_sha256` and holds `frames` frames.
pub fn parse_fits(bytes: &[u8], det_sha256: &str, frames: usize) -> Result<Vec<FrameFits>, String> {
    let rest = bytes.strip_prefix(FITS_MAGIC).ok_or("not a walker fits file")?;
    let nl = rest.iter().position(|&b| b == b'\n').ok_or("no header line")?;
    let h: serde_json::Value = serde_json::from_slice(&rest[..nl]).map_err(|e| format!("the header: {e}"))?;
    if h["detections"] != det_sha256 || h["frames"] != frames {
        return Err(format!("fits of another detections file ({h})"));
    }
    let mut r = R { b: &rest[nl + 1..], at: 0 };
    let mut out = Vec::with_capacity(frames);
    while r.at < r.b.len() {
        let n = r.u16()? as usize;
        let mut f = Vec::with_capacity(n);
        for _ in 0..n {
            let k = r.u16()? as usize;
            let cells = (0..k).map(|_| r.u16().map(usize::from)).collect::<Result<_, _>>()?;
            let fit = match r.u8()? {
                0 => None,
                1 => Some(vigil_perception::walker::WalkerFit { centre: [r.f32()?, r.f32()?], yaw: r.f32()?, score: r.f32()?, spread_m: r.f32()? }),
                o => return Err(format!("a fit flagged {o}")),
            };
            f.push((cells, fit));
        }
        out.push(f);
    }
    if out.len() != frames {
        return Err(format!("{} frames of fits, the detections hold {frames}", out.len()));
    }
    Ok(out)
}

/// A frame mask as half-open ranges of the frames it holds, in order.
pub fn ranges(mask: &[bool]) -> Vec<[usize; 2]> {
    let mut out: Vec<[usize; 2]> = Vec::new();
    for (i, &on) in mask.iter().enumerate() {
        match out.last_mut() {
            Some(r) if on && r[1] == i => r[1] = i + 1,
            _ if on => out.push([i, i + 1]),
            _ => {}
        }
    }
    out
}

/// The frames a long stay's skipping run (`--n44-dev-skip`) puts through the
/// network, of `n`: every frame of `full`; outside it every `every`-th frame
/// (a probe); and every frame within `radius` of a probe that found a person
/// (`found`, the probes' frame numbers).
pub fn skip_mask(n: usize, full: &[[usize; 2]], every: usize, found: &[usize], radius: usize) -> Vec<bool> {
    let mut m = vec![false; n];
    for r in full {
        m[r[0].min(n)..r[1].min(n)].iter_mut().for_each(|x| *x = true);
    }
    for i in (0..n).step_by(every.max(1)) {
        m[i] = true;
    }
    for &p in found {
        m[p.saturating_sub(radius)..(p + radius + 1).min(n)].iter_mut().for_each(|x| *x = true);
    }
    m
}

/// A frame the network did not run on: nobody, and the walker, robot and
/// walker regions of `last` (the last frame it ran on before), each placement
/// with no one in it.
pub fn empty_like(last: &CachedFrame) -> CachedFrame {
    let d = &last.decoded;
    CachedFrame {
        decoded: Decoded { people: Vec::new(), walker: d.walker.clone(), walkers: d.walkers.clone(), robot: d.robot.clone() },
        placed: last.placed.iter().map(|_| (Vec::new(), Vec::new())).collect(),
    }
}

/// A visit's whole file: the magic, the header line, the frames.
pub fn file_bytes(h: &Header, frames: &[CachedFrame]) -> Result<Vec<u8>, String> {
    if frames.len() != h.frames {
        return Err(format!("{}: {} frames, the header says {}", h.visit, frames.len(), h.frames));
    }
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(serde_json::to_string(h).map_err(|e| e.to_string())?.as_bytes());
    out.push(b'\n');
    for f in frames {
        if f.placed.len() != h.placements.len() {
            return Err(format!("{}: a frame with {} placements, the header names {}", h.visit, f.placed.len(), h.placements.len()));
        }
        encode_frame(&mut out, f)?;
    }
    Ok(out)
}

/// A visit's file read back: its header and frames, refused if the magic,
/// the header or the frame count is not right.
pub fn parse_file(bytes: &[u8]) -> Result<(Header, Vec<CachedFrame>), String> {
    let rest = bytes.strip_prefix(MAGIC).ok_or("not a detections file")?;
    let nl = rest.iter().position(|&b| b == b'\n').ok_or("no header line")?;
    let h: Header = serde_json::from_slice(&rest[..nl]).map_err(|e| format!("the header: {e}"))?;
    let frames = decode_frames(&rest[nl + 1..])?;
    if frames.len() != h.frames {
        return Err(format!("{}: {} frames, the header says {}", h.visit, frames.len(), h.frames));
    }
    if frames.iter().any(|f| f.placed.len() != h.placements.len()) {
        return Err(format!("{}: a frame's placements differ from the header's", h.visit));
    }
    Ok((h, frames))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region(cells: Vec<usize>, k: f32) -> Region {
        Region { cells, bbox_px: [k, k + 0.1, k + 7.3, k + 9.9], centroid_px: [k + 3.3, f32::from_bits(0x3f80_0001)] }
    }

    fn frame(people: usize) -> CachedFrame {
        let decoded = Decoded {
            people: (0..people)
                .map(|i| PersonDetection {
                    region: region(vec![i, 3839, 1200 + i], i as f32),
                    posture: PerceivedPosture::ALL[i % PerceivedPosture::ALL.len()],
                    posture_confidence: 0.1 + i as f32 / 7.0,
                    keypoints: (0..14).map(|k| [k as f32 * 1.5, -0.0, f32::MIN_POSITIVE * k as f32]).collect(),
                })
                .collect(),
            walker: (people % 2 == 0).then(|| region(vec![5, 6, 7], 40.0)),
            walkers: (0..people % 3).map(|j| region(vec![j + 9], 50.0 + j as f32)).collect(),
            robot: (people == 1).then(|| region(vec![77], 60.0)),
        };
        let placed = vec![
            ((0..people).map(|i| (i != 1).then_some([i as f32 * 0.37, 1.0 / 3.0])).collect(), (0..people).map(|i| if i == 0 { PlacedBy::TorsoPlane } else { PlacedBy::Joint(8) }).collect()),
            ((0..people).map(|i| Some([i as f32, -2.5])).collect(), (0..people).map(|i| if i == 2 { PlacedBy::Depth } else { PlacedBy::Joints }).collect()),
        ];
        CachedFrame { decoded, placed }
    }

    fn header(frames: usize) -> Header {
        Header {
            set: "E-G".into(),
            condition: "as scripted".into(),
            visit: "eg03".into(),
            index: 3,
            frames,
            frames_sha256: "a".repeat(64),
            cache_sha256: "b".repeat(64),
            model_sha256: "c".repeat(64),
            placements: vec!["TorsoPlane".into(), placement_name(vigil_perception::Placement::Upright { stature_m: 1.6455743 })],
            inferred: Some(vec![[0, 2], [4, 6]]),
            decode: None,
        }
    }

    /// The default decoding leaves the header line as it was before the
    /// field (a file made then reads as the default's); exclusive peaks are
    /// named and read back; any other decoding has no name.
    #[test]
    fn a_header_names_its_decoding_and_the_default_by_none() {
        use vigil_perception::decode::DecodeConfig;
        let h = header(4);
        let line = serde_json::to_string(&h).unwrap();
        assert!(!line.contains("decode"), "{line}");
        let old: Header = serde_json::from_str(&line).unwrap();
        assert_eq!(old.decode, None);
        let k = Header { decode: decode_name(&DecodeConfig { exclusive_keypoints: true, ..DecodeConfig::default() }).unwrap(), ..header(4) };
        assert_eq!(k.decode.as_deref(), Some("exclusive keypoints"));
        let bytes = file_bytes(&k, &[0, 1, 2, 3].map(frame)).unwrap();
        assert_eq!(parse_file(&bytes).unwrap().0, k);
        assert_eq!(decode_name(&DecodeConfig::default()), Ok(None));
        assert!(decode_name(&DecodeConfig { split_family_share: 2.0, ..DecodeConfig::default() }).is_err());
    }

    /// A visit's file reads back as written, bit for bit: every number, an
    /// empty frame, people with and without positions, and each placement.
    #[test]
    fn a_visit_file_reads_back_bit_for_bit() {
        let frames: Vec<CachedFrame> = [0, 1, 2, 3, 0, 4].map(frame).into();
        let h = header(frames.len());
        let bytes = file_bytes(&h, &frames).unwrap();
        let (h2, back) = parse_file(&bytes).unwrap();
        assert_eq!(h2, h);
        assert_eq!(back, frames);
        assert_eq!(back[3].decoded.people[0].region.centroid_px[1].to_bits(), 0x3f80_0001);
        assert_eq!(back[2].detections(1).unwrap().placed, vec![PlacedBy::Joints, PlacedBy::Joints]);
        assert!(back[2].detections(2).is_none(), "no third placement");
        let up = |s: f32| placement_name(vigil_perception::Placement::Upright { stature_m: s });
        assert_ne!(up(1.645_574_3), up(f32::from_bits(1.645_574_3f32.to_bits() + 1)), "the stature's exact bits");
    }

    /// The skipping run's mask: its full ranges, a probe every `every`
    /// frames, and the neighbourhood of each probe that found someone; the
    /// ranges give the mask back; a skipped frame keeps the furniture and
    /// drops the people.
    #[test]
    fn a_skipping_run_probes_and_fills_around_what_it_finds() {
        let m = skip_mask(40, &[[0, 3], [30, 99]], 10, &[20], 2);
        let on: Vec<usize> = (0..40).filter(|&i| m[i]).collect();
        assert_eq!(on, [0, 1, 2, 10, 18, 19, 20, 21, 22, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39]);
        assert_eq!(ranges(&m), vec![[0, 3], [10, 11], [18, 23], [30, 40]]);
        assert_eq!(ranges(&[]), Vec::<[usize; 2]>::new());
        let e = empty_like(&frame(3));
        assert!(e.decoded.people.is_empty() && e.placed.iter().all(|(p, b)| p.is_empty() && b.is_empty()));
        assert_eq!((e.decoded.walker.clone(), e.decoded.robot.clone(), e.decoded.walkers.len()), (frame(3).decoded.walker, frame(3).decoded.robot, frame(3).decoded.walkers.len()));
        let bytes = file_bytes(&header(1), &[e.clone()]).unwrap();
        assert_eq!(parse_file(&bytes).unwrap().1, vec![e], "an empty frame reads back");
    }

    /// A fits file reads back bit for bit, and only beside the detections
    /// file it was made for.
    #[test]
    fn walker_fits_read_back_only_with_their_detections() {
        let fit = vigil_perception::walker::WalkerFit { centre: [1.25, -0.5], yaw: f32::from_bits(0x4049_0fdb), score: 0.0, spread_m: 0.07 };
        let frames: Vec<FrameFits> = vec![vec![], vec![(vec![1, 2, 3839], Some(fit)), (vec![7], None)], vec![(vec![9, 10], Some(fit))]];
        let bytes = fits_bytes("ab", &frames).unwrap();
        assert_eq!(parse_fits(&bytes, "ab", 3).unwrap(), frames);
        assert!(parse_fits(&bytes, "cd", 3).is_err(), "another detections file");
        assert!(parse_fits(&bytes, "ab", 4).is_err(), "another frame count");
        assert!(parse_fits(&bytes[..bytes.len() - 2], "ab", 3).is_err(), "cut short");
    }

    /// A file cut short, with another frame count, or not a detections file
    /// at all, is refused; so is a frame whose placements do not cover its people.
    #[test]
    fn a_damaged_or_mismatched_file_is_refused() {
        let frames: Vec<CachedFrame> = [1, 2].map(frame).into();
        let bytes = file_bytes(&header(2), &frames).unwrap();
        assert!(parse_file(&bytes[..bytes.len() - 3]).is_err(), "cut short");
        assert!(parse_file(&bytes[1..]).is_err(), "no magic");
        assert!(file_bytes(&header(3), &frames).is_err(), "another frame count");
        let mut odd = frame(2);
        odd.placed[0].0.pop();
        assert!(encode_frame(&mut Vec::new(), &odd).is_err(), "a person without a position");
        let mut one = frame(1);
        one.placed.pop();
        assert!(file_bytes(&header(1), &[one]).is_err(), "a frame with fewer placements than the header");
    }
}
