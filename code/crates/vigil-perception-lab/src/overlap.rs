//! Whether two sets of camera frames share frames: exactly (the same
//! pixels: an FNV-1a 64-bit hash of the bytes, as vigil-contract's split
//! check hashes a recording's frames), or nearly (the same scene up to the
//! sensor's noise: every BLOCK_PX × BLOCK_PX block's mean within NEAR_DN).
//! For the lab's train / val / test splits and its validation and test
//! episodes: no held-out frame may be one the model was fitted or chosen on.
//! Scoring and development only.

use rayon::prelude::*;
use std::io::Read;
use std::path::{Path, PathBuf};
use vigil_perception::spec::{CAMERA_H, CAMERA_W};

/// Side of a descriptor block, pixels (16 × 9 blocks on the 320 × 180 frame) [D].
pub const BLOCK_PX: usize = 20;
/// Two frames whose block means all agree within this are the same scene, 8-bit
/// levels [D: a 400-pixel block mean carries about 1/20 of a pixel's noise,
/// and a person moving a few centimetres changes the blocks they cover by
/// more; `noise_floor` measures the first on held poses].
pub const NEAR_DN: f32 = 2.0;
const BW: usize = CAMERA_W / BLOCK_PX;
const BH: usize = CAMERA_H / BLOCK_PX;
/// Blocks per descriptor.
pub const BLOCKS: usize = BW * BH;
const FRAME: usize = CAMERA_W * CAMERA_H;

/// FNV-1a, 64 bit.
pub fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// A frame's block means.
pub fn descriptor(frame: &[u8]) -> [f32; BLOCKS] {
    let mut d = [0f32; BLOCKS];
    for y in 0..BH * BLOCK_PX {
        for x in 0..BW * BLOCK_PX {
            d[(y / BLOCK_PX) * BW + x / BLOCK_PX] += frame[y * CAMERA_W + x] as f32;
        }
    }
    let n = (BLOCK_PX * BLOCK_PX) as f32;
    d.map(|v| v / n)
}

/// One set of frames as comparable keys.
pub struct FrameSet {
    pub name: String,
    pub hashes: Vec<u64>,
    pub desc: Vec<[f32; BLOCKS]>,
}

impl FrameSet {
    pub fn from_frames(name: &str, frames: &[&[u8]]) -> Self {
        FrameSet {
            name: name.into(),
            hashes: frames.par_iter().map(|f| fnv1a(f)).collect(),
            desc: frames.par_iter().map(|f| descriptor(f)).collect(),
        }
    }

    /// A file of whole CAMERA_W × CAMERA_H 8-bit frames back to back
    /// (a split's images.u8, an episode set's frames.u8).
    pub fn read(name: &str, path: &Path) -> Result<Self, String> {
        let mut file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let len = file.metadata().map_err(|e| e.to_string())?.len() as usize;
        if len % FRAME != 0 {
            return Err(format!("{}: {len} bytes, not whole {FRAME}-byte frames", path.display()));
        }
        let mut set = FrameSet { name: name.into(), hashes: Vec::new(), desc: Vec::new() };
        const CHUNK: usize = 1024;
        let mut buf = vec![0u8; CHUNK * FRAME];
        let mut left = len / FRAME;
        while left > 0 {
            let k = left.min(CHUNK);
            file.read_exact(&mut buf[..k * FRAME]).map_err(|e| format!("{}: {e}", path.display()))?;
            let frames: Vec<&[u8]> = buf[..k * FRAME].chunks(FRAME).collect();
            let part = FrameSet::from_frames(name, &frames);
            set.hashes.extend(part.hashes);
            set.desc.extend(part.desc);
            left -= k;
        }
        Ok(set)
    }

    pub fn len(&self) -> usize {
        self.hashes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.hashes.is_empty()
    }
}

/// Frames of `held` whose pixels are exactly one of `fit`'s.
pub fn exact_shared(fit: &FrameSet, held: &FrameSet) -> usize {
    let keys: std::collections::HashSet<u64> = fit.hashes.iter().copied().collect();
    held.hashes.iter().filter(|h| keys.contains(h)).count()
}

/// The blocks in decreasing variance over `sets`: comparing the most
/// varying blocks first ends most comparisons after a block or two.
pub fn block_order(sets: &[&FrameSet]) -> Vec<usize> {
    let n: usize = sets.iter().map(|s| s.len()).sum::<usize>().max(1);
    let mut mean = [0f64; BLOCKS];
    let mut sq = [0f64; BLOCKS];
    for s in sets {
        for d in &s.desc {
            for b in 0..BLOCKS {
                mean[b] += d[b] as f64;
                sq[b] += (d[b] as f64).powi(2);
            }
        }
    }
    let var: Vec<f64> = (0..BLOCKS).map(|b| sq[b] / n as f64 - (mean[b] / n as f64).powi(2)).collect();
    let mut order: Vec<usize> = (0..BLOCKS).collect();
    order.sort_by(|a, b| var[*b].total_cmp(&var[*a]));
    order
}

/// Whether two descriptors agree within `tol` in every block (in `order`).
fn near(a: &[f32; BLOCKS], b: &[f32; BLOCKS], order: &[usize], tol: f32) -> bool {
    order.iter().all(|&k| (a[k] - b[k]).abs() <= tol)
}

/// Frames of `held` with a frame of `fit` the same scene within `tol`, and
/// the first few (held index, fit index) pairs.
pub fn near_shared(fit: &FrameSet, held: &FrameSet, order: &[usize], tol: f32) -> (usize, Vec<(usize, usize)>) {
    let hits: Vec<(usize, usize)> = held
        .desc
        .par_iter()
        .enumerate()
        .filter_map(|(i, d)| fit.desc.iter().position(|e| near(e, d, order, tol)).map(|j| (i, j)))
        .collect();
    (hits.len(), hits.into_iter().take(5).collect())
}

/// The tolerances a held-out set is checked at, 8-bit levels: `NEAR_DN` and
/// two looser, as `vigil_perception_data --overlap` reports them (the
/// real-video plan's RV.2.3: "exact, and within 2, 4 and 8 grey levels").
pub const TOLERANCES_DN: [f32; 3] = [NEAR_DN, 2.0 * NEAR_DN, 4.0 * NEAR_DN];

/// One held-out set against one fit set.
#[derive(Clone, Debug, PartialEq)]
pub struct Shared {
    /// Held frames with exactly a fit frame's pixels (`exact_shared`).
    pub exact: usize,
    /// At each of `TOLERANCES_DN`: the held frames within it of a fit frame,
    /// and the first few (held index, fit index) pairs (`near_shared`).
    pub within: [(usize, Vec<(usize, usize)>); 3],
}

/// `held` against `fit` at every tolerance the check reports.
pub fn shared(fit: &FrameSet, held: &FrameSet, order: &[usize]) -> Shared {
    Shared { exact: exact_shared(fit, held), within: TOLERANCES_DN.map(|t| near_shared(fit, held, order, t)) }
}

/// One `NAME=FILE` argument (vigil_perception_data `--held`, `--fit`).
pub fn named_file(arg: &str) -> Result<(String, PathBuf), String> {
    match arg.split_once('=') {
        Some((n, f)) if !n.is_empty() && !f.is_empty() => Ok((n.to_string(), PathBuf::from(f))),
        _ => Err(format!("{arg}: give NAME=FILE")),
    }
}

/// The real-video plan's overlap proof (RV.2.3): every held-out set against
/// every set fitted or chosen on, at every tolerance (`shared`), as (held
/// name, fit name, what they share), held sets in order, each against the
/// fit sets in order. An error if two sets share a name.
pub fn proof(fit: &[FrameSet], held: &[FrameSet]) -> Result<Vec<(String, String, Shared)>, String> {
    let mut names: Vec<&str> = fit.iter().chain(held).map(|s| s.name.as_str()).collect();
    names.sort_unstable();
    if let Some(w) = names.windows(2).find(|w| w[0] == w[1]) {
        return Err(format!("two sets are named {}", w[0]));
    }
    let order = block_order(&fit.iter().chain(held).collect::<Vec<_>>());
    Ok(held.iter().flat_map(|h| fit.iter().map(|f| (h.name.clone(), f.name.clone(), shared(f, h, &order)))).collect())
}

/// Held-out frames within the widest tolerance of a frame fitted or chosen
/// on (exact ones among them), summed over the pairs of sets. Any is a fail:
/// "If any held-out frame is within 8 levels of a frame fitted or chosen on,
/// nothing is scored" (RV.2.3).
pub fn proof_leaks(pairs: &[(String, String, Shared)]) -> usize {
    pairs.iter().map(|(_, _, s)| s.exact.max(s.within[TOLERANCES_DN.len() - 1].0)).sum()
}

/// The largest block difference between consecutive frames of a set,
/// sorted: in an episode set, where poses are held for seconds, the low end
/// is two noisy captures of one scene (the sensor's noise floor).
pub fn consecutive_differences(set: &FrameSet) -> Vec<f32> {
    let mut v: Vec<f32> = set
        .desc
        .windows(2)
        .map(|w| (0..BLOCKS).map(|k| (w[0][k] - w[1][k]).abs()).fold(0.0, f32::max))
        .collect();
    v.sort_by(|a, b| a.total_cmp(b));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(seed: u8, person_x: usize) -> Vec<u8> {
        let mut f = vec![0u8; FRAME];
        for (i, p) in f.iter_mut().enumerate() {
            // A fixed room, a little per-pixel noise, and a bright "person" box.
            let (x, y) = (i % CAMERA_W, i / CAMERA_W);
            let noise = (((i as u32) ^ (seed as u32).wrapping_mul(0x9e37_79b9)).wrapping_mul(2_654_435_761) >> 29) as u8;
            *p = 60 + (y / 30) as u8 * 5 + noise;
            if (person_x..person_x + 30).contains(&x) && (60..120).contains(&y) {
                *p = 200;
            }
        }
        f
    }

    #[test]
    fn exact_near_and_different_frames() {
        let a = [frame(1, 100), frame(1, 200)];
        let b = [frame(1, 100), frame(2, 100), frame(2, 140)];
        let fit = FrameSet::from_frames("fit", &a.iter().map(|f| f.as_slice()).collect::<Vec<_>>());
        let held = FrameSet::from_frames("held", &b.iter().map(|f| f.as_slice()).collect::<Vec<_>>());
        // The first held frame is the same pixels; the second the same scene with other noise.
        assert_eq!(exact_shared(&fit, &held), 1);
        let order = block_order(&[&fit, &held]);
        assert_eq!(order.len(), BLOCKS);
        let (n, pairs) = near_shared(&fit, &held, &order, NEAR_DN);
        assert_eq!(n, 2, "{pairs:?}");
        assert_eq!(pairs, vec![(0, 0), (1, 0)]);
        // The person 40 px over is another scene.
        assert!(!near(&fit.desc[0], &held.desc[2], &order, NEAR_DN));
        let c = consecutive_differences(&held);
        assert!(c[0] <= NEAR_DN && c[1] > NEAR_DN, "{c:?}");
        // At every tolerance: the exact frame and the noisy one at 2 levels and above.
        let s = shared(&fit, &held, &order);
        assert_eq!(TOLERANCES_DN, [2.0, 4.0, 8.0]);
        assert_eq!(s.exact, 1);
        assert_eq!(s.within.iter().map(|w| w.0).collect::<Vec<_>>(), [2, 2, 2]);
        assert_eq!(s.within[0], near_shared(&fit, &held, &order, NEAR_DN));
    }

    fn set(name: &str, frames: &[Vec<u8>]) -> FrameSet {
        FrameSet::from_frames(name, &frames.iter().map(|f| f.as_slice()).collect::<Vec<_>>())
    }

    fn brighter(f: &[u8], by: u8) -> Vec<u8> {
        f.iter().map(|p| p + by).collect()
    }

    /// RV.2.3's proof: each held-out set against each fit set, held sets
    /// first; a held frame counts at the tolerances it is within (the same
    /// pixels, other noise, 3 and 6 levels brighter); any frame within the
    /// widest fails; another scene counts nowhere; two sets with one name
    /// are refused.
    #[test]
    fn the_proof_counts_every_tolerance_and_fails_within_the_widest() {
        let a = set("A", &[frame(1, 100), frame(1, 200)]);
        let b = set("B", &[frame(5, 10)]);
        let h = set("H", &[frame(1, 100), frame(2, 100), brighter(&frame(1, 200), 3), brighter(&frame(1, 200), 6), frame(1, 260)]);
        let pairs = proof(&[a, b], &[h]).unwrap();
        let names: Vec<(&str, &str)> = pairs.iter().map(|(h, f, _)| (h.as_str(), f.as_str())).collect();
        assert_eq!(names, [("H", "A"), ("H", "B")]);
        let (s, t) = (&pairs[0].2, &pairs[1].2);
        assert_eq!((s.exact, s.within.iter().map(|w| w.0).collect::<Vec<_>>()), (1, vec![2, 3, 4]));
        assert_eq!(s.within[2].1, vec![(0, 0), (1, 0), (2, 1), (3, 1)]);
        assert_eq!((t.exact, t.within.iter().map(|w| w.0).collect::<Vec<_>>()), (0, vec![0, 0, 0]));
        assert_eq!(proof_leaks(&pairs), 4);
        let clean = proof(&[set("A", &[frame(1, 100)])], &[set("G", &[frame(1, 260)])]).unwrap();
        assert_eq!(proof_leaks(&clean), 0);
        let e = proof(&[set("A", &[frame(1, 100)])], &[set("A", &[frame(1, 260)])]).err().unwrap();
        assert_eq!(e, "two sets are named A");
        assert_eq!(named_file("R-NA=/x/frames.u8").unwrap(), ("R-NA".to_string(), PathBuf::from("/x/frames.u8")));
        assert!(named_file("R-NA").is_err() && named_file("=f").is_err() && named_file("n=").is_err());
    }

    #[test]
    fn reads_whole_frames_only() {
        let dir = std::env::temp_dir().join(format!("vigil-overlap-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("frames.u8");
        let mut bytes = frame(1, 100);
        bytes.extend(frame(3, 10));
        std::fs::write(&p, &bytes).unwrap();
        let s = FrameSet::read("x", &p).unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s.hashes[0], fnv1a(&frame(1, 100)));
        std::fs::write(&p, &bytes[..FRAME + 7]).unwrap();
        assert!(FrameSet::read("x", &p).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
